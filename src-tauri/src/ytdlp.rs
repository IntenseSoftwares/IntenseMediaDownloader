//! Isolated standalone `yt-dlp.exe` process engine behind the `MediaExtractor` trait.
//! Never builds shell command strings; passes strictly escaped OS argument arrays.
//! Supports JSON metadata, format discovery, flat playlists, structured progress templates,
//! pause (keeping .part files), clean cancellation, and Spotify cookie blocking.

use crate::constants::LOSSLESS_FORMATS;
use crate::deps::ToolPaths;
use crate::models::{MatchCandidate, QualityMode, VideoFormatOption};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    pub percent: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_text: String,
    pub eta_text: String,
    pub status: String,
    pub filename: Option<String>,
}

#[derive(Debug, Clone)]
pub enum ControlSignal {
    Running,
    Paused,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct VideoDownloadRequest {
    pub url: String,
    pub output_template: String,
    pub format_id: Option<String>,
    pub resolution: String, // "best" | "2160" | "1440" | "1080" | "720" | "480" | "360"
    pub container: String,  // "mp4" | "mkv" | "webm"
    pub codec_pref: String, // "auto" | "h264" | "vp9" | "av1"
    pub audio_pref: String, // "best" | "m4a" | "opus"
    pub merge_no_reencode: bool,
    pub embed_thumbnail: bool,
    pub resume_partial: bool,
}

#[async_trait]
pub trait MediaExtractor: Send + Sync {
    async fn inspect_url(&self, url: &str, flat_playlist: bool) -> Result<Value, String>;
    async fn search_yt(&self, query: &str, limit: usize) -> Result<Vec<MatchCandidate>, String>;
    #[allow(clippy::too_many_arguments)]
    async fn download_audio(
        &self,
        url: &str,
        temp_dir: &Path,
        file_stem: &str,
        quality_mode: QualityMode,
        resume_partial: bool,
        control: watch::Receiver<ControlSignal>,
        on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
    ) -> Result<PathBuf, String>;
    async fn download_video(
        &self,
        req: VideoDownloadRequest,
        control: watch::Receiver<ControlSignal>,
        on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
    ) -> Result<Option<PathBuf>, String>;
}

#[derive(Clone)]
pub struct YtDlpProcessEngine {
    pub tools: ToolPaths,
    pub timeout_secs: u64,
    pub cookiefile: Option<PathBuf>,
    pub proxy_url: Option<String>,
    /// Keeps DPAPI-decrypted temporary cookie files alive only for the duration of this engine.
    pub ephemeral_cookie: Option<Arc<crate::cookies::EphemeralCookieFile>>,
}

impl YtDlpProcessEngine {
    pub fn new(
        tools: ToolPaths,
        timeout_secs: u64,
        cookiefile: Option<PathBuf>,
        proxy_url: Option<String>,
    ) -> Self {
        Self {
            tools,
            timeout_secs: timeout_secs.max(10),
            cookiefile,
            proxy_url: proxy_url.filter(|s| !s.trim().is_empty()),
            ephemeral_cookie: None,
        }
    }

    pub fn with_ephemeral_cookie(
        mut self,
        eph: Option<crate::cookies::EphemeralCookieFile>,
    ) -> Self {
        if let Some(e) = eph {
            self.cookiefile = Some(e.path().to_path_buf());
            self.ephemeral_cookie = Some(Arc::new(e));
        }
        self
    }

    fn require_ytdlp(&self) -> Result<&PathBuf, String> {
        self.tools.ytdlp.as_ref().ok_or_else(|| {
            "yt-dlp executable not found. Open Settings → Dependencies and click Install."
                .to_string()
        })
    }

    fn base_args(&self, url_guard: &str, allow_cookies: bool) -> Vec<String> {
        let mut args = vec![
            "--no-warnings".to_string(),
            "--no-color".to_string(),
            "--socket-timeout".to_string(),
            self.timeout_secs.to_string(),
        ];
        if let Some(ref deno) = self.tools.deno {
            if deno.is_file() {
                args.push("--js-runtimes".to_string());
                args.push(format!("deno:{}", deno.to_string_lossy()));
            }
        }
        if let Some(ref ff) = self.tools.ffmpeg {
            if let Some(dir) = ff.parent() {
                args.push("--ffmpeg-location".to_string());
                args.push(dir.to_string_lossy().to_string());
            }
        }
        // Strict architectural rule: NEVER send cookies to Spotify hosts!
        if allow_cookies && !url_guard.to_lowercase().contains("spotify.com") {
            if let Some(ref cf) = self.cookiefile {
                if cf.is_file() {
                    args.push("--cookies".to_string());
                    args.push(cf.to_string_lossy().to_string());
                }
            }
        }
        if let Some(ref proxy) = self.proxy_url {
            args.push("--proxy".to_string());
            args.push(proxy.clone());
        }
        args
    }
}

#[async_trait]
impl MediaExtractor for YtDlpProcessEngine {
    async fn inspect_url(&self, url: &str, flat_playlist: bool) -> Result<Value, String> {
        let exe = self.require_ytdlp()?;
        let mut args = self.base_args(url, true);
        args.push("--dump-single-json".to_string());
        args.push("--skip-download".to_string());
        if flat_playlist {
            args.push("--flat-playlist".to_string());
            args.push("--ignore-errors".to_string());
        } else {
            args.push("--no-playlist".to_string());
        }
        args.push("--".to_string());
        args.push(url.to_string());

        let mut cmd = Command::new(exe);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let out = tokio::time::timeout(
            std::time::Duration::from_secs(self.timeout_secs + 45),
            cmd.output(),
        )
        .await
        .map_err(|_| format!("yt-dlp metadata inspection timed out for {url}"))?
        .map_err(|e| format!("Failed to spawn yt-dlp: {e}"))?;

        if !out.status.success() && out.stdout.is_empty() {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("yt-dlp error: {err}"));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        // Pick the last non-empty JSON line in case yt-dlp emits warnings/noise before JSON
        let json_line = text
            .lines()
            .rev()
            .find(|l| l.trim().starts_with('{'))
            .unwrap_or(text.trim());
        serde_json::from_str::<Value>(json_line)
            .map_err(|e| format!("Failed to parse yt-dlp JSON output: {e}"))
    }

    async fn search_yt(&self, query: &str, limit: usize) -> Result<Vec<MatchCandidate>, String> {
        let expr = format!("ytsearch{}:{query}", limit.clamp(1, 15));
        let val = self.inspect_url(&expr, false).await?;
        let entries = val
            .get("entries")
            .and_then(|e| e.as_array())
            .cloned()
            .unwrap_or_default();
        Ok(entries
            .iter()
            .filter_map(|e| info_json_to_candidate(e, "ytsearch"))
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_audio(
        &self,
        url: &str,
        temp_dir: &Path,
        file_stem: &str,
        quality_mode: QualityMode,
        resume_partial: bool,
        control: watch::Receiver<ControlSignal>,
        on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
    ) -> Result<PathBuf, String> {
        let exe = self.require_ytdlp()?;
        std::fs::create_dir_all(temp_dir).map_err(|e| e.to_string())?;

        let args = build_download_audio_args(
            self.base_args(url, true),
            url,
            temp_dir,
            file_stem,
            quality_mode,
            resume_partial,
        );

        let captured = run_ytdlp_with_control(exe, &args, control, on_progress).await?;
        if let Some(p) = captured.filter(|p| p.is_file()) {
            return Ok(p);
        }
        find_matching_temp(temp_dir, file_stem)
            .ok_or_else(|| format!("Downloaded audio file not found in {}", temp_dir.display()))
    }

    async fn download_video(
        &self,
        req: VideoDownloadRequest,
        control: watch::Receiver<ControlSignal>,
        on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
    ) -> Result<Option<PathBuf>, String> {
        let exe = self.require_ytdlp()?;
        let fmt_expr = build_video_format_selector(&req);

        let mut args = self.base_args(&req.url, true);
        args.extend([
            "--no-playlist".to_string(),
            "-f".to_string(),
            fmt_expr,
            "--merge-output-format".to_string(),
            req.container.clone(),
            "-o".to_string(),
            req.output_template.clone(),
            "--windows-filenames".to_string(),
            "--newline".to_string(),
            "--progress-template".to_string(),
            "download:IMD_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.status)s".to_string(),
            "--print".to_string(),
            "after_move:IMD_FILE|%(filepath)s".to_string(),
            "--add-metadata".to_string(),
        ]);
        if req.embed_thumbnail {
            args.push("--embed-thumbnail".to_string());
        }
        if req.resume_partial {
            args.push("--continue".to_string());
        } else {
            args.push("--no-continue".to_string());
        }
        args.push("--".to_string());
        args.push(req.url.clone());

        run_ytdlp_with_control(exe, &args, control, on_progress).await
    }
}

pub fn build_download_audio_args(
    mut args: Vec<String>,
    url: &str,
    temp_dir: &Path,
    file_stem: &str,
    quality_mode: QualityMode,
    resume_partial: bool,
) -> Vec<String> {
    let outtmpl = temp_dir.join(format!("{file_stem}.%(ext)s"));
    let fmt_expr = if quality_mode == QualityMode::PreferLossless {
        "bestaudio[acodec~='^(flac|alac|wav|pcm)']/bestaudio/best"
    } else {
        "bestaudio/best"
    };
    args.extend([
        "--no-playlist".to_string(),
        "-f".to_string(),
        fmt_expr.to_string(),
        "-o".to_string(),
        outtmpl.to_string_lossy().to_string(),
        "--newline".to_string(),
        "--progress-template".to_string(),
        "download:IMD_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.status)s".to_string(),
        "--print".to_string(),
        "after_move:IMD_FILE|%(filepath)s".to_string(),
    ]);
    if resume_partial {
        args.push("--continue".to_string());
    } else {
        args.push("--no-continue".to_string());
        args.push("--force-overwrites".to_string());
    }
    args.push("--".to_string());
    args.push(url.to_string());
    args
}

pub fn build_video_format_selector(req: &VideoDownloadRequest) -> String {
    if let Some(ref fid) = req.format_id.as_deref().filter(|s| !s.trim().is_empty()) {
        // If user chose a video-only format ID, merge with best audio automatically!
        return format!("{fid}+bestaudio/{fid}/best");
    }
    let res_filter = match req.resolution.as_str() {
        "2160" | "1440" | "1080" | "720" | "480" | "360" => format!("[height<={}]", req.resolution),
        _ => String::new(),
    };
    let codec_filter = match req.codec_pref.as_str() {
        "h264" => "[vcodec^=avc]",
        "vp9" => "[vcodec^=vp9]",
        "av1" => "[vcodec^=av01]",
        _ => "",
    };
    let audio_filter = match req.audio_pref.as_str() {
        "m4a" => "bestaudio[ext=m4a]/bestaudio",
        "opus" => "bestaudio[ext=webm]/bestaudio",
        _ => "bestaudio",
    };

    if req.container == "mp4" && req.codec_pref == "auto" {
        format!(
            "bestvideo{res_filter}[ext=mp4]+bestaudio[ext=m4a]/bestvideo{res_filter}+{audio_filter}/best{res_filter}/best"
        )
    } else if !codec_filter.is_empty() {
        format!(
            "bestvideo{res_filter}{codec_filter}+{audio_filter}/bestvideo{res_filter}+{audio_filter}/best{res_filter}/best"
        )
    } else {
        format!("bestvideo{res_filter}+{audio_filter}/best{res_filter}/best")
    }
}

async fn run_ytdlp_with_control(
    exe: &Path,
    args: &[String],
    mut control: watch::Receiver<ControlSignal>,
    on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
) -> Result<Option<PathBuf>, String> {
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn yt-dlp: {e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let last_stderr = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
    let stderr_buf = last_stderr.clone();
    let err_task = tokio::spawn(async move {
        if let Some(se) = stderr {
            let mut lines = BufReader::new(se).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut g = stderr_buf.lock().await;
                if g.len() > 25 {
                    g.remove(0);
                }
                g.push(line);
            }
        }
    });

    let mut final_file: Option<PathBuf> = None;
    let out_task = tokio::spawn({
        let on_progress = on_progress.clone();
        async move {
            let mut captured = None;
            if let Some(so) = stdout {
                let mut lines = BufReader::new(so).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let trimmed = line.trim();
                    if let Some(rest) = trimmed.strip_prefix("IMD_PROG|") {
                        let parts: Vec<&str> = rest.split('|').collect();
                        if parts.len() >= 6 {
                            let dl = parts[0].parse::<f64>().unwrap_or(0.0);
                            let tot = parts[1]
                                .parse::<f64>()
                                .ok()
                                .or_else(|| parts[2].parse::<f64>().ok())
                                .unwrap_or(0.0);
                            let pct = if tot > 0.0 {
                                (dl / tot * 100.0).clamp(0.0, 100.0)
                            } else {
                                0.0
                            };
                            on_progress(ProgressUpdate {
                                percent: pct,
                                downloaded_bytes: dl.max(0.0) as u64,
                                total_bytes: (tot > 0.0).then_some(tot as u64),
                                speed_text: clean_na(parts[3]),
                                eta_text: clean_na(parts[4]),
                                status: clean_na(parts[5]),
                                filename: None,
                            });
                        }
                    } else if let Some(fp) = trimmed.strip_prefix("IMD_FILE|") {
                        let p = PathBuf::from(fp.trim());
                        if !fp.trim().is_empty() {
                            captured = Some(p);
                        }
                    }
                }
            }
            captured
        }
    });

    let status = loop {
        tokio::select! {
            res = child.wait() => {
                break res.map_err(|e| format!("Failed waiting for yt-dlp: {e}"))?;
            }
            changed = control.changed() => {
                if changed.is_ok() {
                    let sig = control.borrow().clone();
                    match sig {
                        ControlSignal::Paused => {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            let _ = err_task.await;
                            let _ = out_task.await;
                            return Err("__PAUSED__".to_string());
                        }
                        ControlSignal::Cancelled => {
                            let _ = child.kill().await;
                            let _ = child.wait().await;
                            let _ = err_task.await;
                            let _ = out_task.await;
                            return Err("__CANCELLED__".to_string());
                        }
                        ControlSignal::Running => {}
                    }
                }
            }
        }
    };

    let _ = err_task.await;
    if let Ok(fp) = out_task.await {
        final_file = fp;
    }

    if !status.success() {
        let errs = last_stderr.lock().await;
        let tail = errs.join(" | ");
        return Err(if tail.is_empty() {
            format!("yt-dlp exited with code {:?}", status.code())
        } else {
            tail
        });
    }
    Ok(final_file)
}

fn clean_na(s: &str) -> String {
    let t = s.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("NA") || t.eq_ignore_ascii_case("none") {
        String::new()
    } else {
        t.to_string()
    }
}

fn find_matching_temp(dir: &Path, stem: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            p.file_stem().and_then(|s| s.to_str()) == Some(stem)
                && !matches!(ext, "part" | "ytdl" | "temp")
        })
        .max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
}

/// Source-only metadata extracted for explicit Audio-mode Direct Download.
/// Intentionally excludes URL fields (`webpage_url`, `original_url`, `canonical_url`) so the
/// exact user-submitted URL can never be overwritten by metadata inspection.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DirectSourceMetadata {
    pub title: Option<String>,
    pub thumbnail_url: Option<String>,
    pub duration_seconds: Option<f64>,
    /// Display-only uploader/channel name when genuinely supplied by the source.
    pub uploader: Option<String>,
    /// Explicit artist credit only when supplied directly as `artist` (never inferred from uploader).
    pub artist: Option<String>,
}

fn is_valid_thumbnail_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 {
        return false;
    }
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        return false;
    }
    let low_path = parsed.path().to_ascii_lowercase();
    !low_path.ends_with(".mhtml") && !low_path.ends_with(".html") && !low_path.ends_with(".htm")
}

/// Select the best valid thumbnail URL from yt-dlp's `thumbnails[]` and `thumbnail` fields
/// using real reported pixel dimensions and format preference without substituting catalogue art.
pub fn select_best_source_thumbnail(info: &Value) -> Option<String> {
    type ThumbCandidate = ((u8, u64, u8, i64, usize), String);
    let mut best_sized: Option<ThumbCandidate> = None;
    let mut first_unsized: Option<String> = None;

    if let Some(arr) = info.get("thumbnails").and_then(|v| v.as_array()) {
        for (idx, item) in arr.iter().enumerate() {
            let Some(url) = item.get("url").and_then(|v| v.as_str()).map(str::trim) else {
                continue;
            };
            if !is_valid_thumbnail_http_url(url) {
                continue;
            }
            let width = item.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
            let height = item.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
            if width > 0 && height > 0 {
                let area = width.saturating_mul(height);
                let meets_min = u8::from(width >= 64 && height >= 64);
                let low = url.to_ascii_lowercase();
                let is_direct_embed_fmt = u8::from(
                    low.contains(".jpg") || low.contains(".jpeg") || low.contains(".png"),
                );
                let pref = item
                    .get("preference")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let score = (meets_min, area, is_direct_embed_fmt, pref, idx);
                if best_sized.as_ref().is_none_or(|(s, _)| score > *s) {
                    best_sized = Some((score, url.to_string()));
                }
            } else if first_unsized.is_none() {
                first_unsized = Some(url.to_string());
            }
        }
    }

    if let Some((_, url)) = best_sized {
        return Some(url);
    }
    if let Some(top) = info.get("thumbnail").and_then(|v| v.as_str()).map(str::trim) {
        if is_valid_thumbnail_http_url(top) {
            return Some(top.to_string());
        }
    }
    first_unsized
}

/// Extract descriptive metadata only (`title`, `thumbnail`, `duration`, optional `uploader`/`artist`)
/// from a yt-dlp single-item JSON payload without altering the download source URL.
pub fn extract_direct_source_metadata(info: &Value) -> DirectSourceMetadata {
    let clean_opt = |v: Option<&Value>| -> Option<String> {
        v.and_then(|x| x.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let title = clean_opt(info.get("title"));
    let thumbnail_url = select_best_source_thumbnail(info);
    let duration_seconds = info
        .get("duration")
        .and_then(|v| v.as_f64())
        .filter(|d| d.is_finite() && *d > 0.0);
    let uploader = clean_opt(info.get("uploader")).or_else(|| clean_opt(info.get("channel")));
    let artist = clean_opt(info.get("artist"));
    DirectSourceMetadata {
        title,
        thumbnail_url,
        duration_seconds,
        uploader,
        artist,
    }
}

pub fn info_json_to_candidate(entry: &Value, provider: &str) -> Option<MatchCandidate> {
    let mut url = entry
        .get("webpage_url")
        .or_else(|| entry.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if url.is_empty() {
        let id = entry.get("id").and_then(|v| v.as_str())?;
        url = format!("https://www.youtube.com/watch?v={id}");
    } else if !url.starts_with("http") && url.len() == 11 {
        url = format!("https://www.youtube.com/watch?v={url}");
    }

    let formats = entry
        .get("formats")
        .and_then(|f| f.as_array())
        .cloned()
        .unwrap_or_default();
    let best_audio = formats
        .iter()
        .filter(|f| {
            let ac = f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none");
            let vc = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
            ac != "none" && vc == "none"
        })
        .max_by(|a, b| {
            let ab = a
                .get("abr")
                .or_else(|| a.get("tbr"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let bb = b
                .get("abr")
                .or_else(|| b.get("tbr"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            ab.total_cmp(&bb)
        });

    let codec = best_audio
        .and_then(|f| f.get("acodec"))
        .or_else(|| entry.get("acodec"))
        .and_then(|v| v.as_str())
        .filter(|s| *s != "none")
        .map(|s| s.to_lowercase());
    let is_lossless = codec
        .as_deref()
        .is_some_and(|c| LOSSLESS_FORMATS.iter().any(|lf| c.starts_with(lf)));

    Some(MatchCandidate {
        url,
        title: entry
            .get("track")
            .or_else(|| entry.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        uploader: entry
            .get("uploader")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        channel: entry
            .get("channel")
            .or_else(|| entry.get("uploader"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string(),
        duration_seconds: entry.get("duration").and_then(|v| v.as_f64()),
        album: entry
            .get("album")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        artist: entry
            .get("artist")
            .or_else(|| entry.get("creator"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
        release_year: entry
            .get("release_year")
            .and_then(|v| v.as_i64())
            .map(|y| y as i32),
        license: entry
            .get("license")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        provider: provider.to_string(),
        thumbnail_url: entry
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        source_bitrate_kbps: best_audio
            .and_then(|f| f.get("abr"))
            .or_else(|| entry.get("abr"))
            .and_then(|v| v.as_f64()),
        source_sample_rate: best_audio
            .and_then(|f| f.get("asr"))
            .or_else(|| entry.get("asr"))
            .and_then(|v| v.as_u64())
            .map(|n| n as u32),
        source_codec: codec,
        source_is_lossless: is_lossless,
        ..Default::default()
    })
}

pub fn extract_video_formats(info: &Value) -> Vec<VideoFormatOption> {
    let Some(arr) = info.get("formats").and_then(|f| f.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in arr {
        let Some(fid) = f.get("format_id").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(ext) = f.get("ext").and_then(|v| v.as_str()) else {
            continue;
        };
        if ext == "mhtml" {
            continue;
        }
        let vcodec = f
            .get("vcodec")
            .and_then(|v| v.as_str())
            .filter(|s| *s != "none")
            .map(str::to_string);
        let acodec = f
            .get("acodec")
            .and_then(|v| v.as_str())
            .filter(|s| *s != "none")
            .map(str::to_string);
        if vcodec.is_none() && acodec.is_none() {
            continue;
        }
        let width = f.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
        let height = f.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
        let is_video_only = vcodec.is_some() && acodec.is_none();
        let is_audio_only = acodec.is_some() && vcodec.is_none();
        let resolution = match (width, height) {
            (Some(_), Some(h)) => format!("{h}p"),
            _ if is_audio_only => "audio only".to_string(),
            _ => f
                .get("resolution")
                .and_then(|v| v.as_str())
                .unwrap_or("unknown")
                .to_string(),
        };
        out.push(VideoFormatOption {
            format_id: fid.to_string(),
            ext: ext.to_string(),
            resolution,
            width,
            height,
            fps: f.get("fps").and_then(|v| v.as_f64()),
            vcodec,
            acodec,
            abr_kbps: f.get("abr").and_then(|v| v.as_f64()),
            tbr_kbps: f.get("tbr").and_then(|v| v.as_f64()),
            filesize_bytes: f
                .get("filesize")
                .or_else(|| f.get("filesize_approx"))
                .and_then(|v| v.as_u64()),
            note: f
                .get("format_note")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            is_video_only,
            is_audio_only,
            requires_merge: is_video_only,
        });
    }
    out.sort_by(|a, b| {
        b.height
            .unwrap_or(0)
            .cmp(&a.height.unwrap_or(0))
            .then_with(|| {
                b.tbr_kbps
                    .unwrap_or(0.0)
                    .total_cmp(&a.tbr_kbps.unwrap_or(0.0))
            })
    });
    out
}

/// Extract best direct video stream URL + HTTP headers for FFmpeg first-frame cover extraction.
pub fn pick_best_frame_stream(
    info: &Value,
    max_height: u32,
) -> Option<(String, HashMap<String, String>)> {
    let formats = info.get("formats")?.as_array()?;
    let global_headers: HashMap<String, String> = info
        .get("http_headers")
        .and_then(|h| h.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default();

    let candidates: Vec<&Value> = formats
        .iter()
        .filter(|f| {
            f.get("url").and_then(|v| v.as_str()).is_some()
                && f.get("vcodec")
                    .and_then(|v| v.as_str())
                    .is_some_and(|vc| vc != "none")
        })
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let in_range: Vec<&Value> = candidates
        .iter()
        .copied()
        .filter(|f| {
            f.get("height")
                .and_then(|v| v.as_u64())
                .is_none_or(|h| h <= max_height as u64)
        })
        .collect();
    let pool = if in_range.is_empty() {
        candidates
    } else {
        in_range
    };
    let best = pool.into_iter().max_by_key(|f| {
        (
            f.get("height").and_then(|v| v.as_u64()).unwrap_or(0),
            f.get("tbr").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64,
        )
    })?;
    let stream_url = best.get("url")?.as_str()?.to_string();
    let headers = best
        .get("http_headers")
        .and_then(|h| h.as_object())
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or(global_headers);
    Some((stream_url, headers))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_clean_video_format_selectors() {
        let req = VideoDownloadRequest {
            url: "https://www.youtube.com/watch?v=abc".into(),
            output_template: "out.%(ext)s".into(),
            format_id: None,
            resolution: "1080".into(),
            container: "mp4".into(),
            codec_pref: "auto".into(),
            audio_pref: "m4a".into(),
            merge_no_reencode: true,
            embed_thumbnail: false,
            resume_partial: true,
        };
        let sel = build_video_format_selector(&req);
        assert!(sel.contains("[height<=1080]"));
        assert!(sel.contains("bestaudio[ext=m4a]"));

        let req_explicit = VideoDownloadRequest {
            format_id: Some("137".into()),
            ..req
        };
        assert_eq!(
            build_video_format_selector(&req_explicit),
            "137+bestaudio/137/best"
        );
    }

    #[test]
    fn download_audio_args_preserve_exact_url_without_duration_limits() {
        let exact_url = "https://www.youtube.com/watch?v=AbCdEf12345&t=42&si=KeepMe99";
        let args = build_download_audio_args(
            vec!["--no-warnings".into()],
            exact_url,
            Path::new("C:/tmp"),
            "job_direct",
            QualityMode::BestAvailable,
            true,
        );
        assert!(args.contains(&"--no-playlist".to_string()));
        assert!(args.contains(&"bestaudio/best".to_string()));
        assert!(args.contains(&"--continue".to_string()));
        assert!(!args.iter().any(|a| a.contains("download-sections")));
        assert!(!args.iter().any(|a| a.contains("max-filesize")));
        let sep_idx = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(args.get(sep_idx + 1).map(String::as_str), Some(exact_url));
    }

    #[test]
    fn extract_direct_source_metadata_picks_best_thumb_and_ignores_rewritten_urls() {
        let info = serde_json::json!({
            "title": "Exact Video Title: Live Session #4 (Full 19 min)",
            "track": "Different Catalogue Track Name",
            "webpage_url": "https://music.youtube.com/watch?v=REWRITTEN",
            "original_url": "https://www.youtube.com/watch?v=OTHER",
            "canonical_url": "https://www.youtube.com/watch?v=CANON",
            "duration": 1142.5,
            "uploader": "Independent Creator",
            "thumbnail": "https://i.ytimg.com/vi/AbCdEf12345/hqdefault.jpg",
            "thumbnails": [
                { "url": "https://i.ytimg.com/vi/AbCdEf12345/default.jpg", "width": 120, "height": 90, "preference": -3 },
                { "url": "https://i.ytimg.com/vi/AbCdEf12345/maxresdefault.webp", "width": 1280, "height": 720, "preference": 0 },
                { "url": "https://i.ytimg.com/vi/AbCdEf12345/maxresdefault.jpg", "width": 1280, "height": 720, "preference": 0 },
                { "url": "https://user:pass@example.com/huge.jpg", "width": 4000, "height": 3000, "preference": 10 }
            ]
        });
        let meta = extract_direct_source_metadata(&info);
        assert_eq!(
            meta.title.as_deref(),
            Some("Exact Video Title: Live Session #4 (Full 19 min)")
        );
        assert_eq!(
            meta.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/AbCdEf12345/maxresdefault.jpg")
        );
        assert_eq!(meta.duration_seconds, Some(1142.5));
        assert_eq!(meta.uploader.as_deref(), Some("Independent Creator"));
        assert!(meta.artist.is_none());

        // Fallback to top-level thumbnail when thumbnails[] only has invalid/unsized items.
        let fallback_info = serde_json::json!({
            "title": "Simple Source",
            "thumbnail": "https://example.com/cover.png",
            "thumbnails": [{ "url": "ftp://invalid.example.com/pic.jpg" }]
        });
        let fb = extract_direct_source_metadata(&fallback_info);
        assert_eq!(fb.thumbnail_url.as_deref(), Some("https://example.com/cover.png"));
    }
}
