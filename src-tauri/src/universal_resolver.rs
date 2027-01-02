//! Universal URL resolution pipeline:
//!   1. Specialized provider detection (Spotify, YouTube, YouTube Music) -> delegates cleanly.
//!   2. SSRF & private-network safety guard (blocks localhost/RFC1918/link-local unless opted in).
//!   3. Direct HTTP/HTTPS resource inspection (HEAD -> Range probe + magic bytes for extensionless URLs).
//!   4. HLS/M3U8 playlist detection (reuses `direct_dl::parse_m3u8_manifest`).
//!   5. Ordinary webpage HTML resource discovery (scraper DOM parser, relative URL resolution).
//!   6. Generic yt-dlp extractor probe for supported media webpages.
//!   7. Clear unsupported URL reporting (never loops or bypasses DRM/auth/paywalls).

use crate::constants::USER_AGENT;
use crate::deps::ToolPaths;
use crate::direct_dl::{parse_content_disposition_filename, parse_m3u8_manifest, sanitize_download_filename};
use crate::file_detect::{
    category_for_format, detect_remote_format, display_name_for_format, extract_compound_extension,
    mime_for_format, DetectedFormat, FileCategory,
};
use crate::models::{DownloadMode, HlsVariant, ParsedInput};
use crate::url_parser::parse_input;
use reqwest::header::{ACCEPT_RANGES, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE, RANGE};
use reqwest::redirect::Policy;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::IpAddr;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use url::Url;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_WEBPAGE_HTML_BYTES: usize = 8 * 1024 * 1024;
const MAX_DISCOVERED_RESOURCES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredResource {
    pub url: String,
    pub label: String,
    pub filename: String,
    pub category: FileCategory,
    pub format_hint: Option<String>,
    pub mime_hint: Option<String>,
    pub source_tag: String, // "a[download]" | "a[href]" | "video" | "audio" | "source" | "img" | "json-ld" | "og:video" | "pixiv_original"
    pub is_direct_download: bool,
    pub selected: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_or_folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_index: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_permalink: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalInspectResult {
    pub input_url: String,
    pub final_url: String,
    /// "specialized" | "direct" | "hls_master" | "hls_media" | "webpage" | "art_gallery" | "generic_media" | "unsupported"
    pub kind: String,
    pub specialized: Option<ParsedInput>,
    pub title: Option<String>,
    pub filename: String,
    pub detected: Option<DetectedFormat>,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub accepts_ranges: bool,
    pub is_live: bool,
    pub is_encrypted: bool,
    pub variants: Vec<HlsVariant>,
    pub resources: Vec<DiscoveredResource>,
    pub extractor_name: Option<String>,
    pub extractor_formats_note: Option<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    #[serde(default = "default_true")]
    pub exhausted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_total: Option<usize>,
    #[serde(default)]
    pub used_auth_session: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_status: Option<String>,
    #[serde(default)]
    pub skipped_count: usize,
    #[serde(default)]
    pub duplicate_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Validates HTTP/HTTPS URL and checks SSRF/private-network rules.
pub fn validate_url_safety(raw_url: &str, allow_local_network: bool) -> Result<Url, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|e| format!("Invalid URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only http:// and https:// URLs are supported.".to_string());
    }
    if allow_local_network {
        return Ok(parsed);
    }
    let Some(host) = parsed.host_str() else {
        return Err("URL is missing a hostname.".to_string());
    };
    let hlow = host.trim_matches(['[', ']']).to_lowercase();
    if hlow == "localhost"
        || hlow.ends_with(".localhost")
        || hlow.ends_with(".local")
        || hlow.ends_with(".internal")
        || hlow == "metadata.google.internal"
    {
        return Err(
            "Blocked local/private network address for safety. Enable 'Allow local network URLs' in Settings → Universal Downloader if you intend to access your own local server."
                .to_string(),
        );
    }
    if let Ok(ip) = hlow.parse::<IpAddr>() {
        if is_private_or_restricted_ip(ip) {
            return Err(
                "Blocked private, loopback, or link-local IP address for safety. Enable 'Allow local network URLs' in Settings → Universal Downloader if you intend to access your own local network."
                    .to_string(),
            );
        }
    }
    Ok(parsed)
}

fn is_private_or_restricted_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                // CGNAT 100.64.0.0/10
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local fc00::/7 or link-local fe80::/10
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
                || v6.to_ipv4_mapped().is_some_and(|m| is_private_or_restricted_ip(IpAddr::V4(m)))
        }
    }
}

pub fn build_safe_http_client(timeout_secs: u64, allow_local_network: bool) -> reqwest::Client {
    let policy = Policy::custom(move |attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("Too many HTTP redirects (limit: 10).");
        }
        let target = attempt.url().as_str();
        if let Err(msg) = validate_url_safety(target, allow_local_network) {
            return attempt.error(msg);
        }
        attempt.follow()
    });
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(timeout_secs.max(10)))
        .redirect(policy)
        .build()
        .unwrap_or_default()
}

/// Extract downloadable media/document/archive/image links from untrusted HTML using `scraper`.
pub fn extract_webpage_resources(
    html_text: &str,
    base_url: &str,
    allow_local_network: bool,
) -> (Option<String>, Vec<DiscoveredResource>) {
    let doc = Html::parse_document(html_text);
    let title_sel = Selector::parse("title").unwrap();
    let page_title = doc
        .select(&title_sel)
        .next()
        .map(|el| el.text().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty());

    let base = Url::parse(base_url).ok();
    let mut seen = HashSet::new();
    let mut resources = Vec::new();

    let mut push_resource = |raw_ref: &str,
                             source_tag: &str,
                             label_hint: Option<String>,
                             is_download_attr: bool,
                             type_attr: Option<String>| {
        if resources.len() >= MAX_DISCOVERED_RESOURCES {
            return;
        }
        let cleaned = raw_ref.trim();
        if cleaned.is_empty()
            || cleaned.starts_with('#')
            || cleaned.to_lowercase().starts_with("javascript:")
            || cleaned.to_lowercase().starts_with("mailto:")
            || cleaned.to_lowercase().starts_with("tel:")
            || cleaned.to_lowercase().starts_with("data:")
            || cleaned.to_lowercase().starts_with("blob:")
        {
            return;
        }
        let resolved = if let Some(ref b) = base {
            match b.join(cleaned) {
                Ok(u) => u,
                Err(_) => return,
            }
        } else {
            match Url::parse(cleaned) {
                Ok(u) => u,
                Err(_) => return,
            }
        };
        if validate_url_safety(resolved.as_str(), allow_local_network).is_err() {
            return;
        }
        let full_url = resolved.to_string();
        if !seen.insert(full_url.clone()) {
            return;
        }

        // Ignore obvious non-download web assets (scripts, stylesheets, tracking pixels, favicons).
        let path_low = resolved.path().to_lowercase();
        if !is_download_attr
            && (path_low.ends_with(".js")
                || path_low.ends_with(".mjs")
                || path_low.ends_with(".css")
                || path_low.ends_with(".map")
                || path_low.contains("favicon")
                || path_low.contains("apple-touch-icon")
                || path_low.contains("spacer.gif")
                || path_low.contains("pixel.gif")
                || path_low.contains("tracking"))
        {
            return;
        }

        let ext_hint = extract_compound_extension(resolved.path());
        let mime_from_type = type_attr
            .as_deref()
            .and_then(crate::file_detect::mime_to_format);
        let format_hint = ext_hint.clone().or(mime_from_type);
        let category = format_hint
            .as_deref()
            .map(category_for_format)
            .unwrap_or(match source_tag {
                "img" => FileCategory::Image,
                "video" => FileCategory::Video,
                "audio" => FileCategory::Audio,
                _ => FileCategory::Other,
            });

        // For ordinary <a href>, only keep links that look like actual downloadable files OR carry `download`.
        if source_tag == "a[href]" && !is_download_attr {
            let is_known_file = format_hint.as_deref().is_some_and(|f| {
                !matches!(f, "html" | "htm" | "php" | "asp" | "aspx" | "jsp" | "cgi")
            });
            if !is_known_file {
                return;
            }
        }

        // Keep explicit downloadable/media elements; skip tiny/ambiguous img placeholders when obvious.
        let url_stem = resolved
            .path_segments()
            .and_then(|mut s| s.next_back())
            .filter(|s| !s.is_empty())
            .unwrap_or("resource");
        let filename = sanitize_download_filename(
            url_stem,
            "resource",
            format_hint
                .as_deref()
                .filter(|f| *f != "bin" && !url_stem.to_lowercase().ends_with(f)),
        );
        let mime_hint = type_attr.or_else(|| {
            format_hint
                .as_deref()
                .map(|f| mime_for_format(f).to_string())
        });
        let label = label_hint
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.len() <= 120)
            .unwrap_or_else(|| filename.clone());

        resources.push(DiscoveredResource {
            url: full_url.clone(),
            label,
            filename,
            category,
            format_hint,
            mime_hint,
            source_tag: source_tag.to_string(),
            is_direct_download: is_download_attr || matches!(source_tag, "video" | "audio" | "source" | "a[download]" | "json-ld" | "og:video" | "og:audio"),
            selected: is_download_attr
                || matches!(
                    category,
                    FileCategory::Video
                        | FileCategory::Audio
                        | FileCategory::Document
                        | FileCategory::Archive
                ),
            size_bytes: None,
            width: None,
            height: None,
            duration_seconds: None,
            published_at: None,
            album_or_folder: page_title.clone(),
            dedupe_key: Some(full_url),
            page_index: None,
            source_permalink: Some(base_url.to_string()),
        });
    };

    // 1. Explicit <a download> and direct file <a href> links
    let a_sel = Selector::parse("a[href]").unwrap();
    for el in doc.select(&a_sel) {
        let Some(href) = el.value().attr("href") else {
            continue;
        };
        let has_dl = el.value().attr("download").is_some();
        let text = el.text().collect::<String>();
        let dl_name = el
            .value()
            .attr("download")
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        push_resource(
            href,
            if has_dl { "a[download]" } else { "a[href]" },
            dl_name.or(Some(text)),
            has_dl,
            el.value().attr("type").map(str::to_string),
        );
    }

    // 2. <video>, <audio>, and <source>
    for (sel_str, tag) in [
        ("video[src]", "video"),
        ("audio[src]", "audio"),
        ("video source[src], audio source[src], source[src]", "source"),
    ] {
        let sel = Selector::parse(sel_str).unwrap();
        for el in doc.select(&sel) {
            if let Some(src) = el.value().attr("src") {
                push_resource(
                    src,
                    tag,
                    el.value().attr("title").map(str::to_string),
                    false,
                    el.value().attr("type").map(str::to_string),
                );
            }
        }
    }

    // 3. <img> (filtering out 1x1 tracking pixels)
    let img_sel = Selector::parse("img[src]").unwrap();
    for el in doc.select(&img_sel) {
        let w = el
            .value()
            .attr("width")
            .and_then(|v| v.trim_end_matches("px").parse::<u32>().ok());
        let h = el
            .value()
            .attr("height")
            .and_then(|v| v.trim_end_matches("px").parse::<u32>().ok());
        if w.is_some_and(|x| x <= 2) || h.is_some_and(|y| y <= 2) {
            continue;
        }
        if let Some(src) = el.value().attr("src") {
            let alt = el.value().attr("alt").map(str::to_string);
            push_resource(src, "img", alt, false, None);
        }
    }

    // 4. OpenGraph / Twitter Card video & audio metadata
    if let Ok(meta_sel) = Selector::parse("meta[property], meta[name]") {
        for el in doc.select(&meta_sel) {
            let prop = el
                .value()
                .attr("property")
                .or_else(|| el.value().attr("name"))
                .unwrap_or("")
                .to_ascii_lowercase();
            let Some(content) = el.value().attr("content") else {
                continue;
            };
            match prop.as_str() {
                "og:video" | "og:video:secure_url" | "og:video:url" => {
                    push_resource(content, "og:video", None, false, Some("video/mp4".to_string()));
                }
                "og:audio" | "og:audio:secure_url" | "og:audio:url" => {
                    push_resource(content, "og:audio", None, false, Some("audio/mpeg".to_string()));
                }
                _ => {}
            }
        }
    }

    // 5. JSON-LD VideoObject / AudioObject / ImageObject / MediaObject / ItemList
    let mut ld_items = Vec::new();
    if let Ok(ld_sel) = Selector::parse("script[type='application/ld+json']") {
        for el in doc.select(&ld_sel) {
            let text = el.text().collect::<String>();
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                extract_json_ld_resources(&val, &mut |url_str, tag, label, mime, sz, w, h, dur, date| {
                    ld_items.push((
                        url_str.to_string(),
                        tag.to_string(),
                        label,
                        mime,
                        sz,
                        w,
                        h,
                        dur,
                        date,
                    ));
                });
            }
        }
    }
    for (url_str, tag, label, mime, _sz, _w, _h, _dur, _date) in &ld_items {
        push_resource(url_str, tag, label.clone(), false, mime.clone());
    }
    drop(push_resource);
    for (url_str, _tag, _label, _mime, sz, w, h, dur, date) in ld_items {
        if let Ok(resolved) = base
            .as_ref()
            .map(|b| b.join(&url_str))
            .unwrap_or_else(|| Url::parse(&url_str))
        {
            let full = resolved.to_string();
            if let Some(entry) = resources.iter_mut().find(|r| r.url == full) {
                if entry.size_bytes.is_none() {
                    entry.size_bytes = sz;
                }
                if entry.width.is_none() {
                    entry.width = w;
                }
                if entry.height.is_none() {
                    entry.height = h;
                }
                if entry.duration_seconds.is_none() {
                    entry.duration_seconds = dur;
                }
                if entry.published_at.is_none() {
                    entry.published_at = date;
                }
            }
        }
    }

    (page_title, resources)
}

#[allow(clippy::type_complexity)]
fn extract_json_ld_resources(
    val: &serde_json::Value,
    push: &mut dyn FnMut(&str, &str, Option<String>, Option<String>, Option<u64>, Option<u32>, Option<u32>, Option<f64>, Option<String>),
) {
    match val {
        serde_json::Value::Array(arr) => {
            for item in arr {
                extract_json_ld_resources(item, push);
            }
        }
        serde_json::Value::Object(map) => {
            let ty = map.get("@type").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
            let name = map.get("name").and_then(|v| v.as_str()).map(str::to_string);
            let enc = map.get("encodingFormat").and_then(|v| v.as_str()).map(str::to_string);
            let sz = map.get("contentSize").and_then(|v| {
                v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            });
            let w = map.get("width").and_then(|v| v.as_u64()).map(|v| v as u32);
            let h = map.get("height").and_then(|v| v.as_u64()).map(|v| v as u32);
            let date = map.get("uploadDate").or_else(|| map.get("datePublished")).and_then(|v| v.as_str()).map(str::to_string);
            let dur = map.get("duration").and_then(|v| v.as_str()).and_then(parse_iso_duration_secs);
            if ty.contains("videoobject") || ty.contains("audioobject") || ty.contains("imageobject") || ty.contains("mediaobject") {
                if let Some(u) = map.get("contentUrl").or_else(|| map.get("url")).and_then(|v| v.as_str()) {
                    let tag = if ty.contains("video") {
                        "video"
                    } else if ty.contains("audio") {
                        "audio"
                    } else {
                        "img"
                    };
                    push(u, tag, name, enc, sz, w, h, dur, date);
                }
            }
            for v in map.values() {
                if v.is_object() || v.is_array() {
                    extract_json_ld_resources(v, push);
                }
            }
        }
        _ => {}
    }
}

fn parse_iso_duration_secs(raw: &str) -> Option<f64> {
    let s = raw.trim().to_ascii_uppercase();
    let rest = s.strip_prefix("PT")?;
    let mut num = String::new();
    let mut total = 0.0f64;
    let mut saw_any = false;
    for ch in rest.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            num.push(ch);
        } else {
            let val = num.parse::<f64>().ok()?;
            num.clear();
            saw_any = true;
            match ch {
                'H' => total += val * 3600.0,
                'M' => total += val * 60.0,
                'S' => total += val,
                _ => return None,
            }
        }
    }
    saw_any.then_some(total)
}

/// Full universal URL classification pipeline.
pub async fn inspect_universal_url(
    raw_url: &str,
    tools: &ToolPaths,
    timeout_secs: u64,
    allow_local_network: bool,
) -> Result<UniversalInspectResult, String> {
    let trimmed = raw_url.trim().trim_matches('"');
    if trimmed.is_empty() {
        return Err("Enter a URL to inspect.".to_string());
    }

    // Step 1: Detect specialized providers (Spotify, YouTube, YouTube Music) and preserve their routing.
    let parsed_special = parse_input(trimmed, DownloadMode::Audio);
    if matches!(
        parsed_special.provider.as_str(),
        "spotify" | "youtube" | "youtube_music"
    ) && parsed_special.is_valid
    {
        let label = match parsed_special.provider.as_str() {
            "spotify" => "Spotify",
            "youtube_music" => "YouTube Music",
            _ => "YouTube",
        };
        return Ok(UniversalInspectResult {
            input_url: trimmed.to_string(),
            final_url: parsed_special
                .canonical_url
                .clone()
                .unwrap_or_else(|| trimmed.to_string()),
            kind: "specialized".to_string(),
            specialized: Some(parsed_special),
            title: Some(format!("{label} link (specialized pipeline)")),
            filename: String::new(),
            detected: None,
            content_type: None,
            content_length: None,
            accepts_ranges: false,
            is_live: false,
            is_encrypted: false,
            variants: Vec::new(),
            resources: Vec::new(),
            extractor_name: Some(label.to_string()),
            extractor_formats_note: Some(
                "This link uses Intense Media Downloader's specialized Dashboard pipeline to preserve Art Tracks, playlist order, metadata, and square artwork."
                    .to_string(),
            ),
            error: None,
            warnings: Vec::new(),
            next_cursor: None,
            exhausted: true,
            known_total: None,
            used_auth_session: false,
            auth_status: None,
            skipped_count: 0,
            duplicate_count: 0,
            creator: None,
        });
    }

    // Step 2: Validate scheme and SSRF/private-network rules.
    let initial_url = validate_url_safety(trimmed, allow_local_network)?;
    let client = build_safe_http_client(timeout_secs, allow_local_network);

    // Step 3: Check for HLS/M3U8 extension shortcut first.
    if initial_url.path().to_lowercase().ends_with(".m3u8")
        || initial_url.path().to_lowercase().ends_with(".m3u")
    {
        let resp = client
            .get(initial_url.as_str())
            .send()
            .await
            .map_err(|e| format!("Failed fetching HLS playlist: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Server returned HTTP {}.", resp.status().as_u16()));
        }
        let final_url = resp.url().to_string();
        let text = resp.text().await.map_err(|e| e.to_string())?;
        let hls = parse_m3u8_manifest(&text, &final_url)?;
        let det = DetectedFormat {
            format: if hls.kind == "encrypted_unsupported" {
                "m3u8".into()
            } else {
                "mp4".into()
            },
            category: FileCategory::Video,
            mime: "application/vnd.apple.mpegurl".into(),
            display_name: "HLS Stream (M3U8)".into(),
            detected_by: "signature".into(),
            extension_mismatch: false,
            declared_extension: Some("m3u8".into()),
            is_animated: false,
            notes: hls.warnings.clone(),
        };
        return Ok(UniversalInspectResult {
            input_url: trimmed.to_string(),
            final_url,
            kind: hls.kind,
            specialized: None,
            title: Some(hls.filename.clone()),
            filename: hls.filename,
            detected: Some(det),
            content_type: hls.content_type,
            content_length: None,
            accepts_ranges: false,
            is_live: hls.is_live,
            is_encrypted: hls.is_encrypted,
            variants: hls.variants,
            resources: Vec::new(),
            extractor_name: Some("HLS / FFmpeg".into()),
            extractor_formats_note: None,
            error: hls.error,
            warnings: hls.warnings,
            next_cursor: None,
            exhausted: true,
            known_total: None,
            used_auth_session: false,
            auth_status: None,
            skipped_count: 0,
            duplicate_count: 0,
            creator: None,
        });
    }

    // Step 4: Probe HTTP resource using GET Range 0-4095 so we get real magic bytes even without extensions.
    // Fallback to plain GET (read only first 4KB, never buffer large binary bodies into memory) if Range fails.
    let probe_resp = match client
        .get(initial_url.as_str())
        .header(RANGE, "bytes=0-4095")
        .send()
        .await
    {
        Ok(r) if r.status().is_success() || r.status().as_u16() == 206 => r,
        Ok(r) if r.status().as_u16() == 416 || r.status().as_u16() == 405 => client
            .get(initial_url.as_str())
            .send()
            .await
            .map_err(|e| format!("Failed reaching URL: {e}"))?,
        Ok(r) => {
            let code = r.status().as_u16();
            // Even when HTTP probe fails (e.g., 403/405 for bot-protected page), try yt-dlp only if not 401/404.
            if matches!(code, 401 | 404 | 410) {
                return Err(format!("Server returned HTTP {code} for this URL."));
            }
            if let Some(yt) = try_ytdlp_generic_inspect(initial_url.as_str(), tools, timeout_secs).await {
                return Ok(yt);
            }
            return Err(format!("Server returned HTTP {code} for this URL."));
        }
        Err(e) => {
            return Err(format!("Failed reaching URL: {e}"));
        }
    };

    let status = probe_resp.status();
    if !status.is_success() && status.as_u16() != 206 {
        return Err(format!("Server returned HTTP {}.", status.as_u16()));
    }

    let final_url = probe_resp.url().to_string();
    let headers = probe_resp.headers().clone();
    let content_type = headers
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or(s).trim().to_lowercase());
    let content_length = if status.as_u16() == 206 {
        headers
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(|cr| cr.rsplit('/').next())
            .and_then(|tot| tot.trim().parse::<u64>().ok())
    } else {
        headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
    };
    let accepts_ranges = status.as_u16() == 206
        || headers
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_lowercase().contains("bytes"));
    let cd_name = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition_filename);

    // Read up to 4096 bytes for magic-signature sniffing
    let mut head_bytes = Vec::with_capacity(4096);
    {
        use futures_util::StreamExt;
        let mut stream = probe_resp.bytes_stream();
        while let Some(Ok(chunk)) = stream.next().await {
            let take = (4096 - head_bytes.len()).min(chunk.len());
            head_bytes.extend_from_slice(&chunk[..take]);
            if head_bytes.len() >= 4096 {
                break;
            }
        }
    }

    // Check if the response is actually an HLS playlist without `.m3u8` extension
    let head_str = String::from_utf8_lossy(&head_bytes);
    let is_hls_ct = content_type
        .as_deref()
        .is_some_and(|ct| ct.contains("mpegurl"));
    if is_hls_ct || head_str.trim_start_matches('\u{feff}').trim_start().starts_with("#EXTM3U") {
        let full = client
            .get(&final_url)
            .send()
            .await
            .map_err(|e| format!("Failed reading HLS playlist: {e}"))?
            .text()
            .await
            .map_err(|e| e.to_string())?;
        let hls = parse_m3u8_manifest(&full, &final_url)?;
        return Ok(UniversalInspectResult {
            input_url: trimmed.to_string(),
            final_url,
            kind: hls.kind,
            specialized: None,
            title: Some(hls.filename.clone()),
            filename: hls.filename,
            detected: Some(DetectedFormat {
                format: "mp4".into(),
                category: FileCategory::Video,
                mime: "application/vnd.apple.mpegurl".into(),
                display_name: "HLS Stream (M3U8)".into(),
                detected_by: "signature".into(),
                extension_mismatch: false,
                declared_extension: Some("m3u8".into()),
                is_animated: false,
                notes: hls.warnings.clone(),
            }),
            content_type,
            content_length: None,
            accepts_ranges: false,
            is_live: hls.is_live,
            is_encrypted: hls.is_encrypted,
            variants: hls.variants,
            resources: Vec::new(),
            extractor_name: Some("HLS / FFmpeg".into()),
            extractor_formats_note: None,
            error: hls.error,
            warnings: hls.warnings,
            next_cursor: None,
            exhausted: true,
            known_total: None,
            used_auth_session: false,
            auth_status: None,
            skipped_count: 0,
            duplicate_count: 0,
            creator: None,
        });
    }

    let url_name = Url::parse(&final_url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.next_back().map(str::to_string))
        })
        .filter(|s| !s.is_empty());

    let raw_hint = cd_name.as_deref().or(url_name.as_deref());
    let detected = detect_remote_format(raw_hint, content_type.as_deref(), Some(&head_bytes));
    let is_attachment = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_lowercase().contains("attachment"));

    // Step 5: Ordinary HTML webpage inspection (not an explicit attachment download)
    let is_html_page = !is_attachment
        && (content_type
            .as_deref()
            .is_some_and(|ct| ct == "text/html" || ct == "application/xhtml+xml")
            || detected.format == "html");

    if is_html_page {
        // First check if yt-dlp has a dedicated/supported generic extractor for known media sites
        // (we skip calling yt-dlp needlessly on plain HTML docs if it's obviously a simple page,
        // wait: check HTML first so ordinary download pages are super fast!).
        let full_resp = client
            .get(&final_url)
            .send()
            .await
            .map_err(|e| format!("Failed reading webpage: {e}"))?;
        let mut html_bytes = Vec::new();
        {
            use futures_util::StreamExt;
            let mut stream = full_resp.bytes_stream();
            while let Some(Ok(chunk)) = stream.next().await {
                if html_bytes.len() + chunk.len() > MAX_WEBPAGE_HTML_BYTES {
                    let take = MAX_WEBPAGE_HTML_BYTES - html_bytes.len();
                    html_bytes.extend_from_slice(&chunk[..take]);
                    break;
                }
                html_bytes.extend_from_slice(&chunk);
            }
        }
        let html_text = String::from_utf8_lossy(&html_bytes);
        let (title, resources) =
            extract_webpage_resources(&html_text, &final_url, allow_local_network);

        // If the webpage has no obvious direct download links/video/audio, probe generic yt-dlp extractor once.
        let has_media_or_dl = resources.iter().any(|r| {
            r.is_direct_download
                || matches!(
                    r.category,
                    FileCategory::Video | FileCategory::Audio | FileCategory::Document | FileCategory::Archive
                )
        });
        if !has_media_or_dl {
            if let Some(yt) = try_ytdlp_generic_inspect(&final_url, tools, timeout_secs).await {
                return Ok(yt);
            }
        }

        let mut warnings = Vec::new();
        if resources.is_empty() {
            warnings.push(
                "This URL is an HTML webpage with no direct downloadable files or supported media extractor found."
                    .to_string(),
            );
        } else {
            warnings.push(format!(
                "Found {} resource(s) on this webpage. Select the items you want to download.",
                resources.len()
            ));
        }

        let fallback_filename = sanitize_download_filename(
            raw_hint.unwrap_or("page"),
            "page",
            Some("html"),
        );

        let next_page = {
            let doc = Html::parse_document(&html_text);
            Selector::parse("link[rel='next'][href], a[rel='next'][href]")
                .ok()
                .and_then(|sel| doc.select(&sel).next())
                .and_then(|el| el.value().attr("href"))
                .and_then(|href| Url::parse(&final_url).ok().and_then(|b| b.join(href).ok()))
                .filter(|u| validate_url_safety(u.as_str(), allow_local_network).is_ok())
                .map(|u| u.to_string())
        };
        let count_now = resources.len();
        return Ok(UniversalInspectResult {
            input_url: trimmed.to_string(),
            final_url,
            kind: "webpage".to_string(),
            specialized: None,
            title,
            filename: fallback_filename,
            detected: Some(detected),
            content_type,
            content_length,
            accepts_ranges: false,
            is_live: false,
            is_encrypted: false,
            variants: Vec::new(),
            resources,
            extractor_name: None,
            extractor_formats_note: None,
            error: None,
            warnings,
            next_cursor: next_page.clone(),
            exhausted: next_page.is_none(),
            known_total: if next_page.is_none() { Some(count_now) } else { None },
            used_auth_session: false,
            auth_status: Some("anonymous_public".to_string()),
            skipped_count: 0,
            duplicate_count: 0,
            creator: None,
        });
    }

    // Step 6: Direct downloadable file (extensionless or with extension!)
    let default_ext = (detected.format != "bin").then_some(detected.format.as_str());
    let filename = sanitize_download_filename(
        raw_hint.unwrap_or("download"),
        "download",
        default_ext,
    );
    let warnings = detected.notes.clone();

    Ok(UniversalInspectResult {
        input_url: trimmed.to_string(),
        final_url,
        kind: "direct".to_string(),
        specialized: None,
        title: Some(filename.clone()),
        filename,
        detected: Some(detected),
        content_type,
        content_length,
        accepts_ranges,
        is_live: false,
        is_encrypted: false,
        variants: Vec::new(),
        resources: Vec::new(),
        extractor_name: None,
        extractor_formats_note: None,
        error: None,
        warnings,
        next_cursor: None,
        exhausted: true,
        known_total: Some(1),
        used_auth_session: false,
        auth_status: None,
        skipped_count: 0,
        duplicate_count: 0,
        creator: None,
    })
}

async fn try_ytdlp_generic_inspect(
    url: &str,
    tools: &ToolPaths,
    timeout_secs: u64,
) -> Option<UniversalInspectResult> {
    let exe = tools.ytdlp.as_ref()?;
    if !exe.is_file() {
        return None;
    }
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args([
        "--dump-single-json",
        "--skip-download",
        "--no-warnings",
        "--no-playlist",
        "--socket-timeout",
    ])
    .arg(timeout_secs.min(20).to_string())
    .arg(url)
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let out = tokio::time::timeout(Duration::from_secs(timeout_secs.min(25)), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let extractor = json
        .get("extractor_key")
        .or_else(|| json.get("extractor"))
        .and_then(|v| v.as_str())
        .unwrap_or("generic");
    // Ignore yt-dlp's pure generic fallback if it only matched a bare file without media info
    if extractor.eq_ignore_ascii_case("generic") && json.get("formats").and_then(|f| f.as_array()).is_none_or(|a| a.is_empty()) {
        return None;
    }
    let title = json
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Media")
        .to_string();
    let ext = json
        .get("ext")
        .and_then(|v| v.as_str())
        .unwrap_or("mp4")
        .to_lowercase();
    let is_live = json
        .get("is_live")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let filename = sanitize_download_filename(&title, "media", Some(&ext));
    let fmt = crate::file_detect::normalize_format_id(&ext);
    let category = category_for_format(&fmt);
    let detected = DetectedFormat {
        format: fmt.clone(),
        category,
        mime: mime_for_format(&fmt).to_string(),
        display_name: display_name_for_format(&fmt),
        detected_by: "yt-dlp".into(),
        extension_mismatch: false,
        declared_extension: Some(fmt),
        is_animated: false,
        notes: Vec::new(),
    };
    let formats_count = json
        .get("formats")
        .and_then(|f| f.as_array())
        .map(|a| a.len())
        .unwrap_or(0);

    Some(UniversalInspectResult {
        input_url: url.to_string(),
        final_url: json
            .get("webpage_url")
            .and_then(|v| v.as_str())
            .unwrap_or(url)
            .to_string(),
        kind: "generic_media".to_string(),
        specialized: None,
        title: Some(title),
        filename,
        detected: Some(detected),
        content_type: None,
        content_length: json
            .get("filesize")
            .or_else(|| json.get("filesize_approx"))
            .and_then(|v| v.as_u64()),
        accepts_ranges: false,
        is_live,
        is_encrypted: false,
        variants: Vec::new(),
        resources: Vec::new(),
        extractor_name: Some(format!("yt-dlp ({extractor})")),
        extractor_formats_note: Some(format!(
            "Detected via yt-dlp '{extractor}' extractor ({formats_count} stream format(s))."
        )),
        error: None,
        warnings: Vec::new(),
        next_cursor: None,
        exhausted: true,
        known_total: Some(1),
        used_auth_session: false,
        auth_status: None,
        skipped_count: 0,
        duplicate_count: 0,
        creator: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn blocks_ssrf_private_and_loopback_by_default() {
        assert!(validate_url_safety("http://localhost:8080/secret", false).is_err());
        assert!(validate_url_safety("http://127.0.0.1/admin", false).is_err());
        assert!(validate_url_safety("http://10.0.0.5/file", false).is_err());
        assert!(validate_url_safety("http://192.168.1.1/status", false).is_err());
        assert!(validate_url_safety("http://169.254.169.254/latest/meta-data/", false).is_err());
        assert!(validate_url_safety("file:///etc/passwd", false).is_err());
        assert!(validate_url_safety("http://[::1]/secret", false).is_err());
        assert!(validate_url_safety("https://example.org/photo.png", false).is_ok());
        assert!(validate_url_safety("http://127.0.0.1:8080/test", true).is_ok());
    }

    #[test]
    fn extracts_webpage_resources_and_filters_noise() {
        let html = r#"
        <html><head><title>Downloads Page</title><script src="/app.js"></script></head>
        <body>
          <a href="/files/manual.pdf" download>Download Manual</a>
          <a href="archives/kit.tar.gz">Kit Archive</a>
          <a href="/about">About Us</a>
          <video src="/media/demo.mp4"></video>
          <audio><source src="/audio/clip.flac" type="audio/flac"></audio>
          <img src="/img/banner.webp" alt="Banner" width="800" height="400">
          <img src="/tracking/pixel.gif" width="1" height="1">
          <a href="javascript:alert(1)">Bad</a>
          <a href="http://127.0.0.1/internal.zip">SSRF</a>
        </body></html>"#;
        let (title, res) =
            extract_webpage_resources(html, "https://example.org/docs/index.html", false);
        assert_eq!(title.as_deref(), Some("Downloads Page"));
        let urls: Vec<&str> = res.iter().map(|r| r.url.as_str()).collect();
        assert!(urls.contains(&"https://example.org/files/manual.pdf"));
        assert!(urls.contains(&"https://example.org/docs/archives/kit.tar.gz"));
        assert!(urls.contains(&"https://example.org/media/demo.mp4"));
        assert!(urls.contains(&"https://example.org/audio/clip.flac"));
        assert!(urls.contains(&"https://example.org/img/banner.webp"));
        assert!(!urls.iter().any(|u| u.contains("app.js")));
        assert!(!urls.iter().any(|u| u.contains("/about")));
        assert!(!urls.iter().any(|u| u.contains("pixel.gif")));
        assert!(!urls.iter().any(|u| u.contains("127.0.0.1")));
    }

    #[test]
    fn extracts_json_ld_media_metadata_and_relative_mp4_links() {
        let html = r#"
        <html><head><title>Video Archive</title>
          <meta property="og:audio" content="/audio/theme.mp3" />
          <script type="application/ld+json">
          {
            "@type": "VideoObject",
            "name": "Demo Clip",
            "contentUrl": "/videos/demo_ld.mp4",
            "contentSize": "5242880",
            "width": 1920,
            "height": 1080,
            "duration": "PT1M30S",
            "uploadDate": "2026-08-12"
          }
          </script>
        </head><body>
          <a href="clips/part2.mp4">Part 2</a>
        </body></html>"#;
        let (_title, res) = extract_webpage_resources(html, "https://example.org/gallery/", false);
        let ld = res.iter().find(|r| r.url.ends_with("/videos/demo_ld.mp4")).unwrap();
        assert_eq!(ld.size_bytes, Some(5_242_880));
        assert_eq!(ld.width, Some(1920));
        assert_eq!(ld.height, Some(1080));
        assert_eq!(ld.duration_seconds, Some(90.0));
        assert_eq!(ld.published_at.as_deref(), Some("2026-08-12"));
        assert!(res.iter().any(|r| r.url.ends_with("/audio/theme.mp3")));
        assert!(res.iter().any(|r| r.url.ends_with("/gallery/clips/part2.mp4")));
    }

    #[tokio::test]
    async fn inspects_specialized_extensionless_redirect_and_webpage() {
        let tools = ToolPaths {
            ytdlp: None,
            deno: None,
            ffmpeg: None,
            ffprobe: None,
        };
        // Specialized routing check
        let sp = inspect_universal_url(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            &tools,
            10,
            false,
        )
        .await
        .unwrap();
        assert_eq!(sp.kind, "specialized");
        assert_eq!(sp.specialized.unwrap().provider, "spotify");

        let ytm = inspect_universal_url(
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
            &tools,
            10,
            false,
        )
        .await
        .unwrap();
        assert_eq!(ytm.kind, "specialized");

        // Local mock server for extensionless PNG, redirect, and HTML page discovery
        let png_bytes = vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R', 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xDE,
        ];
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let p_clone = png_bytes.clone();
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
                    let line = req.lines().next().unwrap_or("");
                    if line.contains("/go-photo") {
                        let resp = "HTTP/1.1 302 Found\r\nLocation: /photo\r\nContent-Length: 0\r\n\r\n";
                        let _ = sock.write_all(resp.as_bytes()).await;
                    } else if line.contains("/photo") {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
                            data.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.write_all(&data).await;
                    } else if line.contains("/page") {
                        let body = "<html><title>Gallery</title><body><a href='/photo' download>Pic</a></body></html>";
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    }
                });
            }
        });

        let extless = inspect_universal_url(&format!("http://{addr}/go-photo"), &tools, 10, true)
            .await
            .unwrap();
        assert_eq!(extless.kind, "direct");
        assert_eq!(extless.detected.as_ref().unwrap().format, "png");
        assert!(extless.filename.ends_with(".png"));

        let page = inspect_universal_url(&format!("http://{addr}/page"), &tools, 10, true)
            .await
            .unwrap();
        assert_eq!(page.kind, "webpage");
        assert_eq!(page.resources.len(), 1);
        assert!(page.resources[0].url.ends_with("/photo"));
    }
}
