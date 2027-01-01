//! General-purpose M3U8 / HLS & Direct HTTP streamed download manager.
//! - Streamed direct downloads with redirects, Content-Disposition filenames, path-traversal
//!   protection, Range resume, retry backoff, pause/cancel, and size verification.
//! - HLS master & media playlist parsing with variant selection, audio/subtitle rendition discovery,
//!   VOD vs Live detection, and honest encryption/DRM refusal (never bypasses DRM/access controls).
//! - Orchestrates FFmpeg for HLS segment downloading & remuxing with real progress parsing.

use crate::constants::USER_AGENT;
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::logging::ActivityBus;
use crate::models::{
    new_id, utc_now_iso, DirectDownloadJob, DirectDownloadStatus, DirectInspectResult, HlsVariant,
};
use crate::paths::make_unique_path;
use crate::settings::AppSettings;
use crate::text::sanitize_filename_component;
use crate::ytdlp::ControlSignal;
use futures_util::StreamExt;
use reqwest::header::{ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, RANGE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{watch, RwLock};
use url::Url;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type DirectEmitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

/// Sanitize a server-provided or URL-derived filename, stripping all directory traversal components.
pub fn sanitize_download_filename(
    raw: &str,
    fallback_stem: &str,
    default_ext: Option<&str>,
) -> String {
    let normalized = raw.replace('\\', "/");
    let base = normalized
        .rsplit('/')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches('"')
        .trim_matches('\'');

    let (stem_raw, ext_raw) = if let Some((s, e)) = base.rsplit_once('.') {
        if !s.is_empty()
            && !e.is_empty()
            && e.len() <= 10
            && e.chars().all(|c| c.is_ascii_alphanumeric())
        {
            (s, Some(e.to_lowercase()))
        } else {
            (base, None)
        }
    } else {
        (base, None)
    };

    let stem = sanitize_filename_component(&stem_raw.replace("..", ""), fallback_stem, 140);
    let ext = ext_raw.or_else(|| default_ext.map(|e| e.trim_start_matches('.').to_lowercase()));
    match ext {
        Some(e) if !e.is_empty() => format!("{stem}.{e}"),
        _ => stem,
    }
}

/// Extract filename from HTTP `Content-Disposition` header (supports RFC 5987 `filename*=` and `filename=`).
pub fn parse_content_disposition_filename(header_val: &str) -> Option<String> {
    for part in header_val.split(';').map(str::trim) {
        let low = part.to_lowercase();
        if let Some(rest) = low.strip_prefix("filename*=") {
            let orig_rest = &part["filename*=".len()..];
            let encoded = orig_rest
                .split("''")
                .nth(1)
                .unwrap_or(rest)
                .trim_matches('"');
            if let Ok(decoded) = url::form_urlencoded::parse(format!("f={encoded}").as_bytes())
                .find(|(k, _)| k == "f")
                .map(|(_, v)| v.into_owned())
                .ok_or(())
            {
                let trimmed = decoded.trim().to_string();
                if !trimmed.is_empty() {
                    return Some(trimmed);
                }
            }
        } else if low.starts_with("filename=") {
            let orig = part["filename=".len()..]
                .trim()
                .trim_matches('"')
                .trim_matches('\'');
            if !orig.is_empty() {
                return Some(orig.to_string());
            }
        }
    }
    None
}

/// Parse an HLS M3U8 manifest (master or media) into structured variants, renditions, duration, live/DRM status.
pub fn parse_m3u8_manifest(
    manifest_text: &str,
    base_url: &str,
) -> Result<DirectInspectResult, String> {
    let trimmed = manifest_text.trim_start_matches('\u{feff}').trim();
    if !trimmed.starts_with("#EXTM3U") {
        return Err("Invalid M3U8 manifest: missing #EXTM3U header.".to_string());
    }
    let base = Url::parse(base_url).ok();
    let resolve_ref = |r: &str| -> String {
        let clean = r.trim();
        if clean.starts_with("http://") || clean.starts_with("https://") {
            return clean.to_string();
        }
        if let Some(ref b) = base {
            if let Ok(joined) = b.join(clean) {
                return joined.to_string();
            }
        }
        clean.to_string()
    };

    let mut is_master = false;
    let mut is_live = true;
    let mut is_encrypted = false;
    let mut encryption_note: Option<String> = None;
    let mut variants: Vec<HlsVariant> = Vec::new();
    let mut audio_renditions: Vec<String> = Vec::new();
    let mut subtitle_renditions: Vec<String> = Vec::new();
    let mut total_duration = 0.0f64;
    let mut segment_count = 0usize;
    let mut pending_stream_attrs: Option<HashMap<String, String>> = None;

    for raw_line in trimmed.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(attrs_raw) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            is_master = true;
            pending_stream_attrs = Some(parse_hls_attrs(attrs_raw));
            continue;
        }
        if let Some(attrs_raw) = line.strip_prefix("#EXT-X-MEDIA:") {
            let attrs = parse_hls_attrs(attrs_raw);
            let mtype = attrs
                .get("TYPE")
                .map(|s| s.to_uppercase())
                .unwrap_or_default();
            let name = attrs
                .get("NAME")
                .or_else(|| attrs.get("LANGUAGE"))
                .cloned()
                .unwrap_or_else(|| "Track".into());
            let lang = attrs.get("LANGUAGE").cloned().unwrap_or_default();
            let label = if !lang.is_empty() && !name.to_lowercase().contains(&lang.to_lowercase()) {
                format!("{name} ({lang})")
            } else {
                name
            };
            if mtype == "AUDIO" {
                audio_renditions.push(label);
            } else if mtype == "SUBTITLES" {
                subtitle_renditions.push(label);
            }
            continue;
        }
        if let Some(attrs_raw) = line.strip_prefix("#EXT-X-KEY:") {
            let attrs = parse_hls_attrs(attrs_raw);
            let method = attrs
                .get("METHOD")
                .map(|s| s.to_uppercase())
                .unwrap_or_else(|| "NONE".to_string());
            let keyformat = attrs
                .get("KEYFORMAT")
                .map(|s| s.to_lowercase())
                .unwrap_or_default();
            if method != "NONE" {
                is_encrypted = true;
                if method.contains("SAMPLE-AES")
                    || keyformat.contains("widevine")
                    || keyformat.contains("playready")
                    || keyformat.contains("streamingkeydelivery")
                    || keyformat.contains("fairplay")
                {
                    encryption_note = Some(format!(
                        "DRM/protected stream detected ({method}{}). Intense Media Downloader does not bypass DRM or copy-protection.",
                        if keyformat.is_empty() { String::new() } else { format!(", {keyformat}") }
                    ));
                } else {
                    encryption_note = Some(format!(
                        "Encrypted HLS stream ({method}). Only authorized unencrypted or user-accessible streams are supported; DRM/protected keys are never bypassed."
                    ));
                }
            }
            continue;
        }
        if line.starts_with("#EXT-X-ENDLIST") {
            is_live = false;
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let dur_str = rest.split(',').next().unwrap_or("").trim();
            if let Ok(d) = dur_str.parse::<f64>() {
                if d.is_finite() && d > 0.0 {
                    total_duration += d;
                }
            }
            segment_count += 1;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }

        // Non-comment URI line
        if let Some(attrs) = pending_stream_attrs.take() {
            let res = attrs.get("RESOLUTION").cloned();
            let (width, height) = res
                .as_deref()
                .and_then(|r| r.split_once('x'))
                .map(|(w, h)| (w.parse::<u32>().ok(), h.parse::<u32>().ok()))
                .unwrap_or((None, None));
            let bandwidth = attrs
                .get("BANDWIDTH")
                .or_else(|| attrs.get("AVERAGE-BANDWIDTH"))
                .and_then(|b| b.parse::<u64>().ok());
            let codecs = attrs.get("CODECS").cloned();
            let frame_rate = attrs.get("FRAME-RATE").and_then(|f| f.parse::<f64>().ok());
            let audio_group = attrs.get("AUDIO").cloned();
            let bw_label = bandwidth
                .map(|b| {
                    if b >= 1_000_000 {
                        format!("{:.1} Mbps", b as f64 / 1_000_000.0)
                    } else {
                        format!("{} kbps", b / 1000)
                    }
                })
                .unwrap_or_default();
            let res_label = match (height, res.as_deref()) {
                (Some(h), _) => format!("{h}p"),
                (None, Some(r)) => r.to_string(),
                _ => "Stream".to_string(),
            };
            let label = [
                Some(res_label),
                (!bw_label.is_empty()).then_some(bw_label),
                frame_rate.map(|f| format!("{}fps", f.round() as u32)),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");

            variants.push(HlsVariant {
                index: variants.len(),
                url: resolve_ref(line),
                resolution: res,
                width,
                height,
                bandwidth,
                codecs,
                frame_rate,
                audio_group,
                label,
            });
        }
    }

    if is_master {
        if variants.is_empty() {
            return Err(
                "Master M3U8 playlist declared stream tags but contained no playable variants."
                    .to_string(),
            );
        }
        // Sort highest resolution & bandwidth first
        variants.sort_by(|a, b| {
            b.height
                .unwrap_or(0)
                .cmp(&a.height.unwrap_or(0))
                .then_with(|| b.bandwidth.unwrap_or(0).cmp(&a.bandwidth.unwrap_or(0)))
        });
        for (idx, v) in variants.iter_mut().enumerate() {
            v.index = idx;
        }
        is_live = false; // Master playlist itself doesn't carry #EXT-X-ENDLIST
    } else if segment_count == 0 {
        return Err("M3U8 playlist contains no media segments or variant streams.".to_string());
    }

    let mut warnings = Vec::new();
    if is_live && !is_master {
        warnings.push("This appears to be a live HLS playlist. Live streams have no fixed end — click Cancel/Stop when you want to finalize the recording.".into());
    }
    if let Some(ref note) = encryption_note {
        warnings.push(note.clone());
    }

    let stem = base
        .as_ref()
        .and_then(|u| u.path_segments())
        .and_then(|mut s| s.next_back())
        .and_then(|n| n.strip_suffix(".m3u8").or_else(|| n.strip_suffix(".m3u")))
        .filter(|s| !s.is_empty())
        .unwrap_or("stream");
    let filename = sanitize_download_filename(stem, "stream", Some("mp4"));

    let is_drm = encryption_note
        .as_deref()
        .is_some_and(|n| n.starts_with("DRM/protected"));

    Ok(DirectInspectResult {
        url: base_url.to_string(),
        final_url: base_url.to_string(),
        kind: if is_drm {
            "encrypted_unsupported".to_string()
        } else if is_master {
            "hls_master".to_string()
        } else {
            "hls_media".to_string()
        },
        filename,
        content_type: Some("application/vnd.apple.mpegurl".to_string()),
        content_length: None,
        accepts_ranges: false,
        is_live: is_live && !is_master,
        is_encrypted,
        encryption_note,
        total_duration_seconds: (total_duration > 0.0).then_some(total_duration),
        variants,
        audio_renditions,
        subtitle_renditions,
        error: is_drm.then(|| {
            "This stream uses DRM/protected encryption and cannot be downloaded.".to_string()
        }),
        warnings,
    })
}

fn parse_hls_attrs(raw: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut parts = Vec::new();
    for ch in raw.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                cur.push(ch);
            }
            ',' if !in_quotes => {
                parts.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            map.insert(
                k.trim().to_uppercase(),
                v.trim().trim_matches('"').to_string(),
            );
        }
    }
    map
}

fn looks_like_m3u8_url(url: &str) -> bool {
    let low = url.to_lowercase();
    let path = Url::parse(url)
        .ok()
        .map(|u| u.path().to_lowercase())
        .unwrap_or(low);
    path.ends_with(".m3u8") || path.ends_with(".m3u")
}

fn looks_like_hls_content_type(ct: &str) -> bool {
    let low = ct.to_lowercase();
    low.contains("mpegurl") || low.contains("vnd.apple.mpegurl") || low.contains("x-mpegurl")
}

fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec <= 0.0 || !bytes_per_sec.is_finite() {
        return String::new();
    }
    if bytes_per_sec >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_sec / (1024.0 * 1024.0))
    } else if bytes_per_sec >= 1024.0 {
        format!("{:.0} KB/s", bytes_per_sec / 1024.0)
    } else {
        format!("{:.0} B/s", bytes_per_sec)
    }
}

fn format_eta(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    let total = seconds.round() as u64;
    let (h, rem) = (total / 3600, total % 3600);
    let (m, s) = (rem / 60, rem % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

#[derive(Clone)]
pub struct DirectDownloadService {
    pub db: Database,
    pub deps: DependencyManager,
    pub logs: ActivityBus,
    client: reqwest::Client,
    controls: Arc<RwLock<HashMap<String, watch::Sender<ControlSignal>>>>,
    emitter: Arc<std::sync::RwLock<Option<DirectEmitter>>>,
    transfer_meter: Arc<std::sync::RwLock<Option<crate::telemetry::AppTransferMeter>>>,
}

impl DirectDownloadService {
    pub fn new(db: Database, deps: DependencyManager, logs: ActivityBus) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .redirect(reqwest::redirect::Policy::limited(10))
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap_or_default();
        Self {
            db,
            deps,
            logs,
            client,
            controls: Arc::new(RwLock::new(HashMap::new())),
            emitter: Arc::new(std::sync::RwLock::new(None)),
            transfer_meter: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    pub fn attach_transfer_meter(&self, meter: crate::telemetry::AppTransferMeter) {
        if let Ok(mut g) = self.transfer_meter.write() {
            *g = Some(meter);
        }
    }

    fn meter(&self) -> Option<crate::telemetry::AppTransferMeter> {
        self.transfer_meter.read().ok().and_then(|g| g.clone())
    }

    pub fn set_emitter(&self, emitter: DirectEmitter) {
        if let Ok(mut g) = self.emitter.write() {
            *g = Some(emitter);
        }
    }

    fn emit(&self, event: &str, job: &DirectDownloadJob) {
        let _ = self.db.save_direct_download(job);
        if let Ok(g) = self.emitter.read() {
            if let Some(ref e) = *g {
                if let Ok(v) = serde_json::to_value(job) {
                    e(event, v);
                }
            }
        }
    }

    pub async fn inspect(&self, raw_url: &str) -> Result<DirectInspectResult, String> {
        let trimmed = raw_url.trim().trim_matches('"');
        if trimmed.is_empty() {
            return Err("URL is empty.".to_string());
        }

        // Local .m3u / .m3u8 file inspection
        let local_path = Path::new(trimmed);
        if local_path.is_file() {
            let ext = local_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase();
            if matches!(ext.as_str(), "m3u8" | "m3u") {
                let text = std::fs::read_to_string(local_path).map_err(|e| e.to_string())?;
                return parse_m3u8_manifest(
                    &text,
                    &format!("file:///{}", trimmed.replace('\\', "/")),
                );
            }
            return Err("Only local .m3u/.m3u8 playlists can be inspected here.".to_string());
        }

        let parsed = Url::parse(trimmed).map_err(|e| format!("Invalid URL: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(
                "Only http:// and https:// URLs (or local .m3u8 files) are supported.".to_string(),
            );
        }

        // Fast-path for HLS URLs: GET manifest directly
        if looks_like_m3u8_url(trimmed) {
            let resp = self
                .client
                .get(trimmed)
                .send()
                .await
                .map_err(|e| format!("Failed fetching M3U8 playlist: {e}"))?;
            let status = resp.status().as_u16();
            if !resp.status().is_success() {
                return Err(format!("Server returned HTTP {status} for M3U8 playlist."));
            }
            let final_url = resp.url().to_string();
            let text = resp.text().await.map_err(|e| e.to_string())?;
            let mut info = parse_m3u8_manifest(&text, &final_url)?;
            info.url = trimmed.to_string();
            return Ok(info);
        }

        // Probe direct resource with HEAD first; fallback to GET Range 0-0 when HEAD is disallowed
        let probe_resp = match self.client.head(trimmed).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => self
                .client
                .get(trimmed)
                .header(RANGE, "bytes=0-1023")
                .send()
                .await
                .map_err(|e| format!("Failed reaching URL: {e}"))?,
        };
        let status = probe_resp.status();
        if !status.is_success() && status.as_u16() != 206 {
            return Err(format!(
                "Server returned HTTP {} for this URL.",
                status.as_u16()
            ));
        }

        let final_url = probe_resp.url().to_string();
        let headers = probe_resp.headers().clone();
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or(s).trim().to_lowercase());
        let content_length = headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|_| status.as_u16() != 206);
        let accepts_ranges = headers
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_lowercase().contains("bytes"))
            || status.as_u16() == 206;

        // Check if server returned an HLS playlist without `.m3u8` extension
        if content_type
            .as_deref()
            .is_some_and(looks_like_hls_content_type)
        {
            let full = self
                .client
                .get(&final_url)
                .send()
                .await
                .map_err(|e| e.to_string())?
                .text()
                .await
                .map_err(|e| e.to_string())?;
            let mut info = parse_m3u8_manifest(&full, &final_url)?;
            info.url = trimmed.to_string();
            return Ok(info);
        }

        // Filename from Content-Disposition -> URL path -> fallback
        let cd_name = headers
            .get(CONTENT_DISPOSITION)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_disposition_filename);
        let url_name = Url::parse(&final_url)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut segs| segs.next_back().map(str::to_string))
            })
            .filter(|s| !s.is_empty());
        let raw_name = cd_name
            .or(url_name)
            .unwrap_or_else(|| "download".to_string());
        let default_ext = content_type.as_deref().and_then(mime_to_ext);
        let filename = sanitize_download_filename(&raw_name, "download", default_ext);

        let is_html = content_type.as_deref() == Some("text/html")
            && !filename.to_lowercase().ends_with(".html")
            && !filename.to_lowercase().ends_with(".htm");
        let mut warnings = Vec::new();
        if is_html {
            warnings.push(
                "This URL points to an HTML web page rather than a direct media or file download. Downloading it will save the HTML document."
                    .to_string(),
            );
        }

        Ok(DirectInspectResult {
            url: trimmed.to_string(),
            final_url,
            kind: "direct".to_string(),
            filename,
            content_type,
            content_length,
            accepts_ranges,
            is_live: false,
            is_encrypted: false,
            encryption_note: None,
            total_duration_seconds: None,
            variants: Vec::new(),
            audio_renditions: Vec::new(),
            subtitle_renditions: Vec::new(),
            error: None,
            warnings,
        })
    }

    pub async fn enqueue(
        &self,
        url: String,
        destination_dir: String,
        variant_index: Option<usize>,
        filename_override: Option<String>,
        settings: AppSettings,
    ) -> Result<DirectDownloadJob, String> {
        let info = self.inspect(&url).await?;
        if info.kind == "encrypted_unsupported" {
            return Err(info.error.unwrap_or_else(|| {
                "DRM/protected encrypted stream is not supported.".to_string()
            }));
        }
        let is_hls = info.kind == "hls_master" || info.kind == "hls_media";
        let chosen_variant = if is_hls && !info.variants.is_empty() {
            variant_index
                .and_then(|idx| info.variants.iter().find(|v| v.index == idx))
                .or_else(|| info.variants.first())
                .cloned()
        } else {
            None
        };
        let filename = match filename_override
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        {
            Some(custom) => sanitize_download_filename(
                &custom,
                "download",
                if is_hls { Some("mp4") } else { None },
            ),
            None => info.filename.clone(),
        };
        let now = utc_now_iso();
        let job = DirectDownloadJob {
            id: new_id("dl"),
            url: info.url.clone(),
            final_url: chosen_variant
                .as_ref()
                .map(|v| v.url.clone())
                .unwrap_or(info.final_url.clone()),
            kind: if is_hls {
                "hls".to_string()
            } else {
                "direct".to_string()
            },
            filename,
            destination_dir,
            output_path: None,
            temp_path: None,
            content_type: info.content_type,
            total_bytes: info.content_length,
            downloaded_bytes: 0,
            accepts_ranges: info.accepts_ranges,
            variant_index: chosen_variant.as_ref().map(|v| v.index),
            variant_label: chosen_variant.as_ref().map(|v| v.label.clone()),
            is_live: info.is_live,
            progress_percent: 0.0,
            speed_text: String::new(),
            eta_text: String::new(),
            status: DirectDownloadStatus::Pending,
            error_message: None,
            retries_used: 0,
            created_at: now.clone(),
            updated_at: now,
        };
        self.emit("direct-job-updated", &job);

        let svc = self.clone();
        let j_bg = job.clone();
        let total_dur = info.total_duration_seconds;
        tokio::spawn(async move {
            svc.execute_job(j_bg, settings, total_dur).await;
        });
        Ok(job)
    }

    pub async fn pause_or_cancel(&self, id: &str, pause: bool) {
        if let Some(tx) = self.controls.read().await.get(id) {
            let _ = tx.send(if pause {
                ControlSignal::Paused
            } else {
                ControlSignal::Cancelled
            });
        }
    }

    pub async fn pause_all(&self) {
        let ctrls = self.controls.read().await;
        for tx in ctrls.values() {
            let _ = tx.send(ControlSignal::Paused);
        }
    }

    pub fn reconcile_on_startup(&self) -> Result<usize, String> {
        self.db.reconcile_interrupted_direct_downloads()
    }

    pub async fn retry(
        &self,
        id: &str,
        settings: AppSettings,
    ) -> Result<DirectDownloadJob, String> {
        if self.controls.read().await.contains_key(id) {
            return Err("Download is already active.".to_string());
        }
        let mut job = self
            .db
            .get_direct_download(id)
            .ok_or_else(|| "Download record not found.".to_string())?;
        let was_paused = job.status == DirectDownloadStatus::Paused;
        job.status = if was_paused {
            DirectDownloadStatus::Paused
        } else {
            DirectDownloadStatus::Pending
        };
        job.error_message = None;
        job.updated_at = utc_now_iso();
        let _ = self.db.save_direct_download(&job);
        let svc = self.clone();
        let j_bg = job.clone();
        tokio::spawn(async move {
            svc.execute_job(j_bg, settings, None).await;
        });
        Ok(job)
    }

    pub async fn remove_bulk(&self, ids: Vec<String>) -> Result<usize, String> {
        let active: std::collections::HashSet<String> =
            self.controls.read().await.keys().cloned().collect();
        let safe: Vec<String> = ids.into_iter().filter(|id| !active.contains(id)).collect();
        self.db.delete_direct_downloads_bulk(&safe)
    }

    pub async fn clear_history(&self) -> Result<usize, String> {
        self.db
            .clear_direct_downloads_by_status(&["completed", "failed", "cancelled"])
    }

    async fn execute_job(
        &self,
        mut job: DirectDownloadJob,
        settings: AppSettings,
        hls_duration_secs: Option<f64>,
    ) {
        let (tx, rx) = watch::channel(ControlSignal::Running);
        {
            self.controls.write().await.insert(job.id.clone(), tx);
        }
        let dest_dir = PathBuf::from(&job.destination_dir);
        let _ = std::fs::create_dir_all(&dest_dir);
        let mut target_path = dest_dir.join(&job.filename);
        let resuming_existing_part = job.temp_path.as_deref().is_some_and(|tp| {
            Path::new(tp).is_file() && tp == format!("{}.part", target_path.to_string_lossy())
        });
        if target_path.exists()
            && job.status != DirectDownloadStatus::Paused
            && !resuming_existing_part
        {
            target_path = make_unique_path(&target_path);
            job.filename = target_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(&job.filename)
                .to_string();
        }

        job.status = DirectDownloadStatus::Downloading;
        job.updated_at = utc_now_iso();
        self.emit("direct-job-updated", &job);

        let result = if job.kind == "hls" {
            self.download_hls_ffmpeg(
                &mut job,
                &target_path,
                &settings,
                hls_duration_secs,
                rx.clone(),
            )
            .await
        } else {
            self.download_http_streamed(&mut job, &target_path, &settings, rx.clone())
                .await
        };

        self.controls.write().await.remove(&job.id);
        match result {
            Ok(final_path) => {
                job.output_path = Some(final_path.to_string_lossy().to_string());
                job.status = DirectDownloadStatus::Completed;
                job.progress_percent = 100.0;
                job.speed_text.clear();
                job.eta_text.clear();
                job.error_message = None;
                self.logs.info(
                    "direct",
                    format!("Completed direct download '{}'", job.filename),
                    "",
                    Some(job.id.clone()),
                );
            }
            Err(r) if r == "__PAUSED__" => {
                job.status = DirectDownloadStatus::Paused;
                job.speed_text.clear();
                job.eta_text.clear();
            }
            Err(r) if r == "__CANCELLED__" => {
                job.status = DirectDownloadStatus::Cancelled;
                job.speed_text.clear();
                job.eta_text.clear();
                if let Some(ref tp) = job.temp_path {
                    let _ = std::fs::remove_file(tp);
                }
            }
            Err(e) => {
                job.status = DirectDownloadStatus::Failed;
                job.speed_text.clear();
                job.eta_text.clear();
                job.error_message = Some(e.clone());
                self.logs.error(
                    "direct",
                    format!("Direct download failed '{}'", job.filename),
                    e,
                    Some(job.id.clone()),
                );
            }
        }
        job.updated_at = utc_now_iso();
        self.emit("direct-job-updated", &job);
    }

    async fn download_http_streamed(
        &self,
        job: &mut DirectDownloadJob,
        target_path: &Path,
        settings: &AppSettings,
        mut control: watch::Receiver<ControlSignal>,
    ) -> Result<PathBuf, String> {
        let part_path = PathBuf::from(format!("{}.part", target_path.to_string_lossy()));
        job.temp_path = Some(part_path.to_string_lossy().to_string());
        let max_attempts = 1 + settings.max_retries;
        let mut last_err = String::new();

        for attempt in 1..=max_attempts {
            if matches!(*control.borrow(), ControlSignal::Paused) {
                return Err("__PAUSED__".into());
            }
            if matches!(*control.borrow(), ControlSignal::Cancelled) {
                return Err("__CANCELLED__".into());
            }
            job.retries_used = attempt - 1;

            let existing_len = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            let mut req = self.client.get(&job.final_url);
            if existing_len > 0 && job.accepts_ranges {
                req = req.header(RANGE, format!("bytes={existing_len}-"));
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = format!("Request error: {e}");
                    if attempt < max_attempts {
                        tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                        continue;
                    }
                    break;
                }
            };
            let code = resp.status().as_u16();
            if !(code == 200 || code == 206) {
                last_err = format!("Server returned HTTP {code}");
                if code >= 500 && attempt < max_attempts {
                    tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                    continue;
                }
                break;
            }

            let resuming = code == 206 && existing_len > 0;
            let content_len = resp
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(cl) = content_len {
                job.total_bytes = Some(if resuming { existing_len + cl } else { cl });
            }

            let mut file = if resuming {
                tokio::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&part_path)
                    .await
                    .map_err(|e| e.to_string())?
            } else {
                tokio::fs::File::create(&part_path)
                    .await
                    .map_err(|e| e.to_string())?
            };
            let _tx_guard = self.meter().map(|m| m.begin_transfer());
            let mut downloaded = if resuming { existing_len } else { 0 };
            let start = Instant::now();
            let mut last_emit = Instant::now();
            let mut stream = resp.bytes_stream();
            let mut failed_mid = false;

            loop {
                tokio::select! {
                    changed = control.changed() => {
                        if changed.is_ok() {
                            let sig = control.borrow().clone();
                            match sig {
                                ControlSignal::Paused => {
                                    let _ = file.flush().await;
                                    return Err("__PAUSED__".into());
                                }
                                ControlSignal::Cancelled => {
                                    drop(file);
                                    return Err("__CANCELLED__".into());
                                }
                                ControlSignal::Running => {}
                            }
                        }
                    }
                    chunk = stream.next() => {
                        match chunk {
                            Some(Ok(bytes)) => {
                                file.write_all(&bytes).await.map_err(|e| e.to_string())?;
                                let n = bytes.len() as u64;
                                downloaded += n;
                                if let Some(m) = self.meter() {
                                    m.add_download_bytes(n);
                                }
                                if last_emit.elapsed() >= Duration::from_millis(200) {
                                    let elapsed = start.elapsed().as_secs_f64().max(0.05);
                                    let bps = ((downloaded - if resuming { existing_len } else { 0 }) as f64) / elapsed;
                                    job.downloaded_bytes = downloaded;
                                    job.speed_text = format_speed(bps);
                                    if let Some(tot) = job.total_bytes.filter(|&t| t > 0) {
                                        job.progress_percent = (downloaded as f64 / tot as f64 * 100.0).clamp(0.0, 99.9);
                                        if bps > 0.0 && tot > downloaded {
                                            job.eta_text = format_eta((tot - downloaded) as f64 / bps);
                                        }
                                    }
                                    job.updated_at = utc_now_iso();
                                    self.emit("direct-job-updated", job);
                                    last_emit = Instant::now();
                                }
                            }
                            Some(Err(e)) => {
                                last_err = format!("Stream interrupted: {e}");
                                failed_mid = true;
                                break;
                            }
                            None => break,
                        }
                    }
                }
            }
            let _ = file.flush().await;
            drop(file);

            if failed_mid {
                if attempt < max_attempts {
                    tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                    continue;
                }
                break;
            }

            // Verify completed size
            if let Some(expected) = job.total_bytes {
                if downloaded < expected {
                    last_err =
                        format!("Incomplete download: got {downloaded} of {expected} bytes.");
                    if attempt < max_attempts {
                        continue;
                    }
                    return Err(last_err);
                }
            }
            if std::fs::rename(&part_path, target_path).is_err() {
                std::fs::copy(&part_path, target_path).map_err(|e| e.to_string())?;
                let _ = std::fs::remove_file(&part_path);
            }
            job.downloaded_bytes = downloaded;
            job.temp_path = None;
            return Ok(target_path.to_path_buf());
        }
        Err(if last_err.is_empty() {
            "Download failed.".to_string()
        } else {
            last_err
        })
    }

    async fn download_hls_ffmpeg(
        &self,
        job: &mut DirectDownloadJob,
        target_path: &Path,
        settings: &AppSettings,
        total_duration_secs: Option<f64>,
        mut control: watch::Receiver<ControlSignal>,
    ) -> Result<PathBuf, String> {
        let tools = self.deps.resolve_all_paths(settings);
        let ffmpeg = tools
            .ffmpeg
            .ok_or_else(|| "FFmpeg not found. Install it in Settings → Dependencies to download M3U8/HLS streams.".to_string())?;

        let mut cmd = Command::new(ffmpeg);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "warning",
            "-y",
            "-progress",
            "pipe:1",
            "-i",
            &job.final_url,
            "-c",
            "copy",
        ]);
        let ext = target_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp4")
            .to_lowercase();
        if ext == "mp4" || ext == "m4a" {
            cmd.args(["-bsf:a", "aac_adtstoasc", "-movflags", "+faststart"]);
        }
        cmd.arg(target_path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning FFmpeg for HLS download: {e}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let err_buf = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let eb = err_buf.clone();
        let err_task = tokio::spawn(async move {
            if let Some(se) = stderr {
                let mut lines = BufReader::new(se).lines();
                while let Ok(Some(l)) = lines.next_line().await {
                    let mut g = eb.lock().await;
                    if g.len() > 20 {
                        g.remove(0);
                    }
                    g.push(l);
                }
            }
        });

        let svc = self.clone();
        let snap = Arc::new(tokio::sync::Mutex::new(job.clone()));
        let snap_cb = snap.clone();
        let prog_task = tokio::spawn(async move {
            if let Some(so) = stdout {
                let mut lines = BufReader::new(so).lines();
                let mut cur_bytes = 0u64;
                let mut cur_time_us = 0u64;
                let mut cur_speed = String::new();
                let mut last_emit = Instant::now() - Duration::from_secs(1);
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(v) = line.strip_prefix("total_size=") {
                        cur_bytes = v.trim().parse::<u64>().unwrap_or(cur_bytes);
                    } else if let Some(v) = line.strip_prefix("out_time_us=") {
                        cur_time_us = v.trim().parse::<u64>().unwrap_or(cur_time_us);
                    } else if let Some(v) = line.strip_prefix("speed=") {
                        let s = v.trim();
                        if s != "N/A" {
                            cur_speed = s.to_string();
                        }
                    } else if line.starts_with("progress=") {
                        let is_end = line.trim() == "progress=end";
                        if !is_end && last_emit.elapsed() < Duration::from_millis(200) {
                            continue;
                        }
                        last_emit = Instant::now();
                        let mut g = snap_cb.lock().await;
                        g.downloaded_bytes = cur_bytes;
                        g.speed_text = cur_speed.clone();
                        if let Some(dur) = total_duration_secs.filter(|&d| d > 0.0) {
                            let secs = cur_time_us as f64 / 1_000_000.0;
                            g.progress_percent = (secs / dur * 100.0).clamp(0.0, 99.9);
                            if secs > 0.5 {
                                let ratio = dur / secs - 1.0;
                                if ratio > 0.0 {
                                    g.eta_text =
                                        format_eta(secs * ratio * 0.25 + (dur - secs).max(0.0));
                                }
                            }
                        }
                        g.updated_at = utc_now_iso();
                        svc.emit("direct-job-updated", &g);
                    }
                }
            }
        });

        let status = loop {
            tokio::select! {
                res = child.wait() => break res.map_err(|e| e.to_string())?,
                changed = control.changed() => {
                    if changed.is_ok() {
                        let sig = control.borrow().clone();
                        match sig {
                            ControlSignal::Paused => {
                                let _ = child.kill().await;
                                let _ = child.wait().await;
                                let _ = err_task.await;
                                let _ = prog_task.await;
                                return Err("__PAUSED__".into());
                            }
                            ControlSignal::Cancelled => {
                                let _ = child.kill().await;
                                let _ = child.wait().await;
                                let _ = err_task.await;
                                let _ = prog_task.await;
                                return Err("__CANCELLED__".into());
                            }
                            ControlSignal::Running => {}
                        }
                    }
                }
            }
        };
        let _ = err_task.await;
        let _ = prog_task.await;
        if let Ok(g) = snap.try_lock() {
            job.downloaded_bytes = g.downloaded_bytes;
        }
        if !status.success() || !target_path.is_file() {
            let errs = err_buf.lock().await;
            return Err(if errs.is_empty() {
                format!("FFmpeg HLS download failed (exit {:?}).", status.code())
            } else {
                errs.join(" | ")
            });
        }
        Ok(target_path.to_path_buf())
    }
}

fn mime_to_ext(mime: &str) -> Option<&'static str> {
    match mime {
        "video/mp4" => Some("mp4"),
        "video/x-matroska" => Some("mkv"),
        "video/webm" => Some("webm"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" | "audio/x-m4a" => Some("m4a"),
        "audio/wav" | "audio/x-wav" => Some("wav"),
        "audio/flac" => Some("flac"),
        "application/zip" => Some("zip"),
        "application/x-7z-compressed" => Some("7z"),
        "application/vnd.rar" | "application/x-rar-compressed" => Some("rar"),
        "application/pdf" => Some("pdf"),
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/webp" => Some("webp"),
        "text/html" => Some("html"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn sanitizes_filenames_and_prevents_path_traversal() {
        assert_eq!(
            sanitize_download_filename("../../etc/passwd.txt", "file", None),
            "passwd.txt"
        );
        assert_eq!(
            sanitize_download_filename("..\\..\\windows\\CON.mp4", "file", None),
            "_CON.mp4"
        );
        assert_eq!(
            parse_content_disposition_filename(r#"attachment; filename="my track.mp3""#).as_deref(),
            Some("my track.mp3")
        );
    }

    #[test]
    fn parses_hls_master_media_live_drm_and_invalid_manifests() {
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,NAME=\"English\",LANGUAGE=\"en\"\n#EXT-X-MEDIA:TYPE=SUBTITLES,NAME=\"English\",LANGUAGE=\"en\"\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360,FRAME-RATE=30\nlow/index.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=2800000,RESOLUTION=1280x720,FRAME-RATE=60\nhigh/index.m3u8\n";
        let res = parse_m3u8_manifest(master, "https://example.org/video/master.m3u8").unwrap();
        assert_eq!(res.kind, "hls_master");
        assert_eq!(res.variants.len(), 2);
        assert_eq!(res.variants[0].height, Some(720));
        assert_eq!(
            res.variants[0].url,
            "https://example.org/video/high/index.m3u8"
        );
        assert_eq!(res.audio_renditions.len(), 1);
        assert_eq!(res.subtitle_renditions.len(), 1);

        let vod = "#EXTM3U\n#EXTINF:6.0,\nseg0.ts\n#EXTINF:4.5,\nseg1.ts\n#EXT-X-ENDLIST\n";
        let vod_res = parse_m3u8_manifest(vod, "https://example.org/vod.m3u8").unwrap();
        assert_eq!(vod_res.kind, "hls_media");
        assert!(!vod_res.is_live);
        assert_eq!(vod_res.total_duration_seconds, Some(10.5));

        let live = "#EXTM3U\n#EXTINF:4.0,\nseg10.ts\n";
        let live_res = parse_m3u8_manifest(live, "https://example.org/live.m3u8").unwrap();
        assert!(live_res.is_live);
        assert!(!live_res.warnings.is_empty());

        let drm = "#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXTINF:4.0,\nseg.ts\n#EXT-X-ENDLIST\n";
        let drm_res = parse_m3u8_manifest(drm, "https://example.org/drm.m3u8").unwrap();
        assert_eq!(drm_res.kind, "encrypted_unsupported");
        assert!(drm_res.is_encrypted);
        assert!(drm_res.error.is_some());

        assert!(parse_m3u8_manifest(
            "<html>not a playlist</html>",
            "https://example.org/bad.m3u8"
        )
        .is_err());
    }

    #[tokio::test]
    async fn downloads_direct_file_with_redirect_and_range_resume() {
        let payload = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-TEST-DATA".to_vec();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let p_clone = payload.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let data = p_clone.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("");
                    if first_line.contains("/redir") {
                        let resp = "HTTP/1.1 302 Found\r\nLocation: /file.bin\r\nContent-Length: 0\r\n\r\n";
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if first_line.contains("/fail") {
                        let resp =
                            "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n";
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if let Some(range_line) = req
                        .lines()
                        .find(|l| l.to_lowercase().starts_with("range: bytes="))
                    {
                        let start_str = range_line
                            .split('=')
                            .nth(1)
                            .unwrap_or("0")
                            .split('-')
                            .next()
                            .unwrap_or("0");
                        let start: usize = start_str.trim().parse().unwrap_or(0);
                        let slice = &data[start.min(data.len())..];
                        let resp = format!(
                            "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\n\r\n",
                            slice.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        if !first_line.starts_with("HEAD") {
                            let _ = sock.write_all(slice).await;
                        }
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\n\r\n",
                            data.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        if !first_line.starts_with("HEAD") {
                            let _ = sock.write_all(&data).await;
                        }
                    }
                });
            }
        });

        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("t.db"))).unwrap();
        let deps = DependencyManager::new(db.clone());
        let svc = DirectDownloadService::new(db, deps, ActivityBus::new());
        let settings = AppSettings::default();

        // Test redirect inspection
        let inspected = svc.inspect(&format!("http://{addr}/redir")).await.unwrap();
        assert_eq!(inspected.kind, "direct");
        assert!(inspected.final_url.ends_with("/file.bin"));
        assert!(inspected.accepts_ranges);

        // Test failed server error
        assert!(svc.inspect(&format!("http://{addr}/fail")).await.is_err());

        // Test Range resume from partial .part file
        let target = tmp.path().join("file.bin");
        let part = tmp.path().join("file.bin.part");
        std::fs::write(&part, &payload[..10]).unwrap();
        let mut job = DirectDownloadJob {
            id: "dl_test".into(),
            url: format!("http://{addr}/file.bin"),
            final_url: format!("http://{addr}/file.bin"),
            kind: "direct".into(),
            filename: "file.bin".into(),
            destination_dir: tmp.path().to_string_lossy().to_string(),
            output_path: None,
            temp_path: None,
            content_type: Some("application/octet-stream".into()),
            total_bytes: Some(payload.len() as u64),
            downloaded_bytes: 10,
            accepts_ranges: true,
            variant_index: None,
            variant_label: None,
            is_live: false,
            progress_percent: 0.0,
            speed_text: String::new(),
            eta_text: String::new(),
            status: DirectDownloadStatus::Downloading,
            error_message: None,
            retries_used: 0,
            created_at: utc_now_iso(),
            updated_at: utc_now_iso(),
        };
        let (_tx, rx) = watch::channel(ControlSignal::Running);
        let out = svc
            .download_http_streamed(&mut job, &target, &settings, rx)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), payload);
    }
}
