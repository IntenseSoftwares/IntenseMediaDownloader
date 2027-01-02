//! Art & illustration gallery recognizer and paginated resolver (Pixiv).
//!
//! Security & design guarantees:
//! - Clean-room Rust implementation integrated into the Universal Downloader pipeline.
//! - Zero hardcoded credentials, sample personal URLs, cookies, or tokens.
//! - Never asks for or accepts raw account passwords; uses optional user-managed
//!   encrypted session cookies (`CookieManager`, DPAPI on Windows) when the user
//!   chooses to connect their own account for authorized access.
//! - Never sends session cookies to image CDNs (`i.pximg.net`).
//! - Never bypasses private works, paid content, age restrictions, login walls, or rate limits.
//! - Preserves true original file extensions and MIME types (never blindly saves as `.png`).
//! - Uses sanitized, path-traversal-safe filenames (`{title}_{id}_p{page}.{ext}`).

use crate::constants::BROWSER_USER_AGENT;
use crate::cookies::CookieManager;
use crate::direct_dl::sanitize_download_filename;
use crate::file_detect::{category_for_format, mime_for_format};
use crate::social::providers::parse_retry_after_secs;
use crate::universal_resolver::{build_safe_http_client, validate_url_safety, DiscoveredResource};
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::header::{COOKIE, REFERER, RETRY_AFTER};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

static PIXIV_ARTWORK_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/(?:en/)?artworks/(\d{1,15})/?$").unwrap());
static PIXIV_USER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^/(?:en/)?users/(\d{1,15})(?:/(artworks|illustrations|manga))?/?$").unwrap()
});

type ParsedWorkPages = (
    Option<String>,
    Option<String>,
    Vec<DiscoveredResource>,
    Vec<String>,
);
type PageUrlRow = (String, Option<u32>, Option<u32>, Option<String>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtGalleryTargetKind {
    SingleWork,
    ArtistGallery,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtGalleryTarget {
    pub provider: String, // "pixiv"
    pub kind: ArtGalleryTargetKind,
    pub id: String,
    pub canonical_url: String,
    pub sub_tab: Option<String>, // "artworks" | "illustrations" | "manga"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtGalleryResolveOutput {
    pub target: ArtGalleryTarget,
    pub title: Option<String>,
    pub creator: Option<String>,
    pub resources: Vec<DiscoveredResource>,
    pub next_cursor: Option<String>,
    pub exhausted: bool,
    pub known_total: Option<usize>,
    pub used_auth_session: bool,
    pub auth_status: String, // "anonymous_public" | "authenticated" | "auth_required" | "auth_expired"
    pub skipped_count: usize,
    pub duplicate_count: usize,
    pub error: Option<String>,
    pub warnings: Vec<String>,
}

/// Returns true strictly for verified Pixiv CDN hosts that require `Referer: https://www.pixiv.net/`.
/// Never attaches session cookies to these hosts.
pub fn is_pximg_cdn_host(url_str: &str) -> bool {
    let Ok(u) = Url::parse(url_str.trim()) else {
        return false;
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    host == "i.pximg.net" || host == "s.pximg.net" || host.ends_with(".pximg.net")
}

/// Recognize Pixiv single-artwork and artist/user gallery URLs (never embeds personal sample links).
pub fn parse_pixiv_url(raw_url: &str) -> Option<ArtGalleryTarget> {
    let trimmed = raw_url.trim().trim_matches('"');
    let parsed = Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "pixiv.net" && host != "www.pixiv.net" {
        return None;
    }
    let path = parsed.path();

    if let Some(caps) = PIXIV_ARTWORK_RE.captures(path) {
        let id = caps.get(1)?.as_str().to_string();
        return Some(ArtGalleryTarget {
            provider: "pixiv".to_string(),
            kind: ArtGalleryTargetKind::SingleWork,
            canonical_url: format!("https://www.pixiv.net/artworks/{id}"),
            id,
            sub_tab: None,
        });
    }

    if let Some(caps) = PIXIV_USER_RE.captures(path) {
        let id = caps.get(1)?.as_str().to_string();
        let tab = caps.get(2).map(|m| m.as_str().to_ascii_lowercase());
        let suffix = match tab.as_deref() {
            Some("illustrations") => "/illustrations",
            Some("manga") => "/manga",
            Some("artworks") => "/artworks",
            _ => "/artworks",
        };
        return Some(ArtGalleryTarget {
            provider: "pixiv".to_string(),
            kind: ArtGalleryTargetKind::ArtistGallery,
            canonical_url: format!("https://www.pixiv.net/users/{id}{suffix}"),
            id,
            sub_tab: tab,
        });
    }

    // Legacy `member_illust.php` query-string URLs
    if path.eq_ignore_ascii_case("/member_illust.php") {
        let mut illust_id = None;
        let mut user_id = None;
        for (k, v) in parsed.query_pairs() {
            if k == "illust_id" && v.chars().all(|c| c.is_ascii_digit()) && !v.is_empty() {
                illust_id = Some(v.to_string());
            } else if k == "id" && v.chars().all(|c| c.is_ascii_digit()) && !v.is_empty() {
                user_id = Some(v.to_string());
            }
        }
        if let Some(id) = illust_id {
            return Some(ArtGalleryTarget {
                provider: "pixiv".to_string(),
                kind: ArtGalleryTargetKind::SingleWork,
                canonical_url: format!("https://www.pixiv.net/artworks/{id}"),
                id,
                sub_tab: None,
            });
        }
        if let Some(uid) = user_id {
            return Some(ArtGalleryTarget {
                provider: "pixiv".to_string(),
                kind: ArtGalleryTargetKind::ArtistGallery,
                canonical_url: format!("https://www.pixiv.net/users/{uid}/artworks"),
                id: uid,
                sub_tab: Some("artworks".to_string()),
            });
        }
    }

    None
}

/// Infer the true image/animation extension from a remote asset URL without blindly forcing `.png`.
pub fn infer_artwork_extension(raw_url: &str) -> String {
    if let Ok(u) = Url::parse(raw_url) {
        if let Some(ext) = u
            .path()
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
        {
            let norm = if ext == "jpeg" { "jpg" } else { ext.as_str() };
            if matches!(
                norm,
                "jpg" | "png" | "webp" | "gif" | "avif" | "zip" | "mp4"
            ) {
                return norm.to_string();
            }
        }
    }
    "jpg".to_string()
}

/// Build a collision-resistant, path-traversal-safe artwork filename containing sanitized title,
/// illustration ID, and 1-based page number while preserving the genuine extension.
pub fn build_artwork_filename(
    title: Option<&str>,
    illust_id: &str,
    page_1based: usize,
    total_pages: usize,
    ext: &str,
) -> String {
    let clean_ext = ext.trim_start_matches('.').to_ascii_lowercase();
    let safe_id: String = illust_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    let id_part = if safe_id.is_empty() { "work" } else { &safe_id };
    let safe_title = title
        .map(|t| {
            t.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_")
                .trim()
                .chars()
                .take(64)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty());
    let base = if let Some(t) = safe_title {
        if total_pages > 1 {
            format!("{t}_{id_part}_p{page_1based:02}")
        } else {
            format!("{t}_{id_part}_p01")
        }
    } else {
        format!("{id_part}_p{page_1based:02}")
    };
    sanitize_download_filename(
        &base,
        id_part,
        Some(if clean_ext.is_empty() {
            "jpg"
        } else {
            &clean_ext
        }),
    )
}

fn parse_work_pages_json(
    illust_json: &Value,
    pages_json: Option<&Value>,
    target_id: &str,
    canonical_url: &str,
    allow_local_network: bool,
) -> Result<ParsedWorkPages, String> {
    let body = illust_json.get("body").unwrap_or(illust_json);
    let title = body
        .get("illustTitle")
        .or_else(|| body.get("title"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let creator = body
        .get("userName")
        .or_else(|| body.get("user_name"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let upload_date = body
        .get("uploadDate")
        .or_else(|| body.get("createDate"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let default_w = body.get("width").and_then(|v| v.as_u64()).map(|v| v as u32);
    let default_h = body
        .get("height")
        .and_then(|v| v.as_u64())
        .map(|v| v as u32);
    let page_count = body.get("pageCount").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
    let x_restrict = body.get("xRestrict").and_then(|v| v.as_u64()).unwrap_or(0);
    let mut warnings = Vec::new();
    let mut urls: Vec<PageUrlRow> = Vec::new();

    if let Some(p_val) = pages_json {
        let p_body = p_val.get("body").unwrap_or(p_val);
        if let Some(arr) = p_body.as_array() {
            for entry in arr {
                let u = entry
                    .get("urls")
                    .and_then(|us| us.get("original").or_else(|| us.get("regular")))
                    .and_then(|v| v.as_str());
                let thumb = entry
                    .get("urls")
                    .and_then(|us| us.get("thumb_mini").or_else(|| us.get("small")))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if let Some(raw_u) = u {
                    let w = entry
                        .get("width")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as u32)
                        .or(default_w);
                    let h = entry
                        .get("height")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as u32)
                        .or(default_h);
                    urls.push((raw_u.to_string(), w, h, thumb));
                }
            }
        }
    }

    if urls.is_empty() {
        // Fallback to single-page `urls.original` in the detail payload
        if let Some(orig) = body
            .get("urls")
            .and_then(|us| us.get("original").or_else(|| us.get("regular")))
            .and_then(|v| v.as_str())
        {
            let thumb = body
                .get("urls")
                .and_then(|us| us.get("thumb").or_else(|| us.get("mini")))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            urls.push((orig.to_string(), default_w, default_h, thumb));
            if page_count > 1 {
                warnings.push(format!(
                    "Artwork {target_id} reports {page_count} pages, but full page list was not returned (connect an authorized session to enumerate remaining pages)."
                ));
            }
        }
    }

    if urls.is_empty() {
        if x_restrict > 0 {
            return Err(
                "Artwork is age-restricted and requires an authorized account session.".to_string(),
            );
        }
        return Err("No accessible original-resolution artwork URLs were returned.".to_string());
    }

    let total = urls.len();
    let album_folder = creator
        .as_deref()
        .map(|c| sanitize_download_filename(c, "artist", None));
    let mut resources = Vec::with_capacity(total);
    for (idx, (raw_u, w, h, _thumb)) in urls.into_iter().enumerate() {
        if validate_url_safety(&raw_u, allow_local_network).is_err() {
            warnings.push(format!("Skipped unsafe asset URL on page {}.", idx + 1));
            continue;
        }
        let ext = infer_artwork_extension(&raw_u);
        let filename = build_artwork_filename(title.as_deref(), target_id, idx + 1, total, &ext);
        let cat = category_for_format(&ext);
        let mime = mime_for_format(&ext).to_string();
        let label = match &title {
            Some(t) if total > 1 => format!("{t} (p{}/{total})", idx + 1),
            Some(t) => t.clone(),
            None if total > 1 => format!("Artwork {target_id} (p{}/{total})", idx + 1),
            None => format!("Artwork {target_id}"),
        };
        resources.push(DiscoveredResource {
            url: raw_u.clone(),
            label,
            filename,
            category: cat,
            format_hint: Some(ext),
            mime_hint: Some(mime),
            source_tag: "pixiv_original".to_string(),
            is_direct_download: true,
            selected: true,
            size_bytes: None,
            width: w,
            height: h,
            duration_seconds: None,
            published_at: upload_date.clone(),
            album_or_folder: album_folder.clone(),
            dedupe_key: Some(format!("pixiv:{target_id}:p{}", idx + 1)),
            page_index: Some(idx + 1),
            source_permalink: Some(canonical_url.to_string()),
        });
    }

    Ok((title, creator, resources, warnings))
}

/// Resolve a Pixiv single artwork or paginated artist gallery against `base_origin`
/// (defaults to `https://www.pixiv.net`; unit tests supply a local mock server).
#[allow(clippy::too_many_arguments)]
pub async fn resolve_pixiv_target_with_origin(
    target: &ArtGalleryTarget,
    base_origin: &str,
    cursor: Option<&str>,
    max_items: usize,
    timeout_secs: u64,
    allow_local_network: bool,
    cookies: Option<&CookieManager>,
    cancel_flag: Option<Arc<AtomicBool>>,
) -> ArtGalleryResolveOutput {
    let client = build_safe_http_client(timeout_secs, allow_local_network);
    let cookie_hdr = cookies.and_then(|cm| cm.build_cookie_header_for_host(None, "www.pixiv.net"));
    let used_auth = cookie_hdr.is_some();

    let fetch_json = |url: String| {
        let cli = client.clone();
        let ch = cookie_hdr.clone();
        let referer = format!("{}/", base_origin.trim_end_matches('/'));
        async move {
            let mut req = cli
                .get(&url)
                .header("User-Agent", BROWSER_USER_AGENT)
                .header("Accept", "application/json")
                .header(REFERER, referer);
            if let Some(ref c) = ch {
                req = req.header(COOKIE, c);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| (0u16, format!("Network error contacting art gallery: {e}")))?;
            let status = resp.status().as_u16();
            if status == 429 {
                let retry_s = resp
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_retry_after_secs)
                    .unwrap_or(60);
                return Err((
                    429u16,
                    format!(
                        "Rate limited by Pixiv (HTTP 429). Wait about {retry_s}s and retry. Do not rotate accounts to bypass rate limits."
                    ),
                ));
            }
            if status == 401 || status == 403 {
                return Err((
                    status,
                    if used_auth {
                        format!("Pixiv rejected the session or access is restricted (HTTP {status}). Verify or refresh your session.")
                    } else {
                        format!("Pixiv requires an authorized session for this content (HTTP {status}). Import your browser cookies securely to access authorized works.")
                    },
                ));
            }
            if status == 404 {
                return Err((404u16, "Work or artist not found (HTTP 404).".to_string()));
            }
            if !resp.status().is_success() {
                return Err((status, format!("Pixiv returned HTTP {status}.")));
            }
            let json = resp
                .json::<Value>()
                .await
                .map_err(|e| (status, format!("Malformed JSON response: {e}")))?;
            if json.get("error").and_then(|v| v.as_bool()) == Some(true) {
                let msg = json
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Gallery API reported an error.");
                return Err((status, msg.to_string()));
            }
            Ok(json)
        }
    };

    let base = base_origin.trim_end_matches('/');
    let auth_status_ok = if used_auth {
        "authenticated"
    } else {
        "anonymous_public"
    };

    match target.kind {
        ArtGalleryTargetKind::SingleWork => {
            let detail_url = format!("{base}/ajax/illust/{}", target.id);
            let detail = match fetch_json(detail_url).await {
                Ok(v) => v,
                Err((code, msg)) => {
                    return ArtGalleryResolveOutput {
                        target: target.clone(),
                        title: None,
                        creator: None,
                        resources: Vec::new(),
                        next_cursor: None,
                        exhausted: true,
                        known_total: Some(0),
                        used_auth_session: used_auth,
                        auth_status: if code == 401 || code == 403 {
                            if used_auth {
                                "auth_expired"
                            } else {
                                "auth_required"
                            }
                        } else {
                            auth_status_ok
                        }
                        .to_string(),
                        skipped_count: 0,
                        duplicate_count: 0,
                        error: Some(msg),
                        warnings: Vec::new(),
                    };
                }
            };
            let pages_url = format!("{base}/ajax/illust/{}/pages", target.id);
            let pages = fetch_json(pages_url).await.ok();
            match parse_work_pages_json(
                &detail,
                pages.as_ref(),
                &target.id,
                &target.canonical_url,
                allow_local_network,
            ) {
                Ok((title, creator, resources, warnings)) => {
                    let count = resources.len();
                    ArtGalleryResolveOutput {
                        target: target.clone(),
                        title,
                        creator,
                        resources,
                        next_cursor: None,
                        exhausted: true,
                        known_total: Some(count),
                        used_auth_session: used_auth,
                        auth_status: auth_status_ok.to_string(),
                        skipped_count: 0,
                        duplicate_count: 0,
                        error: None,
                        warnings,
                    }
                }
                Err(msg) => ArtGalleryResolveOutput {
                    target: target.clone(),
                    title: None,
                    creator: None,
                    resources: Vec::new(),
                    next_cursor: None,
                    exhausted: true,
                    known_total: Some(0),
                    used_auth_session: used_auth,
                    auth_status: if msg.contains("authorized") {
                        "auth_required"
                    } else {
                        auth_status_ok
                    }
                    .to_string(),
                    skipped_count: 0,
                    duplicate_count: 0,
                    error: Some(msg),
                    warnings: Vec::new(),
                },
            }
        }
        ArtGalleryTargetKind::ArtistGallery => {
            let start_offset = cursor
                .and_then(|c| c.strip_prefix("offset:").or(Some(c)))
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let profile_all_url = format!("{base}/ajax/user/{}/profile/all", target.id);
            let profile_json = match fetch_json(profile_all_url).await {
                Ok(v) => v,
                Err((code, msg)) => {
                    return ArtGalleryResolveOutput {
                        target: target.clone(),
                        title: None,
                        creator: None,
                        resources: Vec::new(),
                        next_cursor: cursor.map(str::to_string),
                        exhausted: code == 404,
                        known_total: None,
                        used_auth_session: used_auth,
                        auth_status: if code == 401 || code == 403 {
                            if used_auth {
                                "auth_expired"
                            } else {
                                "auth_required"
                            }
                        } else {
                            auth_status_ok
                        }
                        .to_string(),
                        skipped_count: 0,
                        duplicate_count: 0,
                        error: Some(msg),
                        warnings: Vec::new(),
                    };
                }
            };

            let body = profile_json.get("body").unwrap_or(&profile_json);
            let mut work_ids: Vec<String> = Vec::new();
            let include_illusts = target.sub_tab.as_deref() != Some("manga");
            let include_manga = matches!(
                target.sub_tab.as_deref(),
                Some("manga") | Some("artworks") | None
            );
            if include_illusts {
                if let Some(map) = body.get("illusts").and_then(|v| v.as_object()) {
                    work_ids.extend(map.keys().cloned());
                }
            }
            if include_manga {
                if let Some(map) = body.get("manga").and_then(|v| v.as_object()) {
                    work_ids.extend(map.keys().cloned());
                }
            }
            // Numeric descending order (newest works first, deterministic!)
            work_ids.sort_by(|a, b| {
                b.parse::<u64>()
                    .unwrap_or(0)
                    .cmp(&a.parse::<u64>().unwrap_or(0))
                    .then_with(|| b.cmp(a))
            });
            work_ids.dedup();
            let total_works = work_ids.len();
            let safe_cap = max_items.clamp(1, 5000);
            let mut resources = Vec::new();
            let mut seen_keys = HashSet::new();
            let mut warnings = Vec::new();
            let mut skipped_count = 0usize;
            let mut duplicate_count = 0usize;
            let mut creator_name: Option<String> = None;
            let mut partial_err: Option<String> = None;
            let mut next_offset = start_offset;
            let mut cancelled = false;

            for wid in work_ids.iter().skip(start_offset) {
                if cancel_flag
                    .as_ref()
                    .is_some_and(|f| f.load(Ordering::SeqCst))
                {
                    cancelled = true;
                    warnings.push(
                        "Discovery cancelled by user. Continue later from saved offset."
                            .to_string(),
                    );
                    break;
                }
                if resources.len() >= safe_cap {
                    break;
                }
                // Respectful pacing between artwork detail requests
                if next_offset > start_offset {
                    tokio::time::sleep(Duration::from_millis(if allow_local_network {
                        10
                    } else {
                        350
                    }))
                    .await;
                }
                let detail_url = format!("{base}/ajax/illust/{wid}");
                let detail = match fetch_json(detail_url).await {
                    Ok(v) => v,
                    Err((429, msg)) => {
                        partial_err = Some(msg);
                        break;
                    }
                    Err((_, msg)) => {
                        skipped_count += 1;
                        warnings.push(format!("Skipped work {wid}: {msg}"));
                        next_offset += 1;
                        continue;
                    }
                };
                let pages_url = format!("{base}/ajax/illust/{wid}/pages");
                let pages = fetch_json(pages_url).await.ok();
                let permalink = format!("https://www.pixiv.net/artworks/{wid}");
                match parse_work_pages_json(
                    &detail,
                    pages.as_ref(),
                    wid,
                    &permalink,
                    allow_local_network,
                ) {
                    Ok((_, creator, work_res, w_warns)) => {
                        if creator_name.is_none() {
                            creator_name = creator;
                        }
                        warnings.extend(w_warns);
                        for r in work_res {
                            let dk = r.dedupe_key.clone().unwrap_or_else(|| r.url.clone());
                            if seen_keys.insert(dk) {
                                resources.push(r);
                            } else {
                                duplicate_count += 1;
                            }
                        }
                    }
                    Err(msg) => {
                        skipped_count += 1;
                        warnings.push(format!("Skipped work {wid}: {msg}"));
                    }
                }
                next_offset += 1;
            }

            let exhausted = !cancelled && partial_err.is_none() && next_offset >= total_works;
            let next_cursor = (!exhausted).then(|| format!("offset:{next_offset}"));
            let title = creator_name
                .as_deref()
                .map(|c| format!("{c} — Pixiv Gallery"))
                .or_else(|| Some(format!("Pixiv Artist {}", target.id)));
            ArtGalleryResolveOutput {
                target: target.clone(),
                title,
                creator: creator_name,
                resources,
                next_cursor,
                exhausted,
                known_total: Some(total_works),
                used_auth_session: used_auth,
                auth_status: auth_status_ok.to_string(),
                skipped_count,
                duplicate_count,
                error: partial_err,
                warnings,
            }
        }
    }
}

pub async fn resolve_pixiv_target(
    target: &ArtGalleryTarget,
    cursor: Option<&str>,
    max_items: usize,
    timeout_secs: u64,
    allow_local_network: bool,
    cookies: Option<&CookieManager>,
    cancel_flag: Option<Arc<AtomicBool>>,
) -> ArtGalleryResolveOutput {
    resolve_pixiv_target_with_origin(
        target,
        "https://www.pixiv.net",
        cursor,
        max_items,
        timeout_secs,
        allow_local_network,
        cookies,
        cancel_flag,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn recognizes_single_and_artist_pixiv_urls_and_sanitizes_filenames() {
        let single = parse_pixiv_url("https://www.pixiv.net/en/artworks/12345678").unwrap();
        assert_eq!(single.kind, ArtGalleryTargetKind::SingleWork);
        assert_eq!(single.id, "12345678");

        let legacy = parse_pixiv_url(
            "https://www.pixiv.net/member_illust.php?mode=medium&illust_id=87654321",
        )
        .unwrap();
        assert_eq!(legacy.kind, ArtGalleryTargetKind::SingleWork);
        assert_eq!(legacy.id, "87654321");

        let artist = parse_pixiv_url("https://www.pixiv.net/users/424242/illustrations").unwrap();
        assert_eq!(artist.kind, ArtGalleryTargetKind::ArtistGallery);
        assert_eq!(artist.id, "424242");
        assert_eq!(artist.sub_tab.as_deref(), Some("illustrations"));

        assert!(parse_pixiv_url("https://example.org/artworks/12345").is_none());
        assert!(is_pximg_cdn_host(
            "https://i.pximg.net/img-original/img/123_p0.jpg"
        ));
        assert!(!is_pximg_cdn_host(
            "https://evil.example.org/pximg.net/a.jpg"
        ));

        assert_eq!(
            infer_artwork_extension("https://i.pximg.net/a/123_p0.jpg"),
            "jpg"
        );
        assert_eq!(
            infer_artwork_extension("https://i.pximg.net/a/123_p1.png"),
            "png"
        );
        assert_eq!(
            infer_artwork_extension("https://i.pximg.net/a/123_p2.webp"),
            "webp"
        );

        let fn1 = build_artwork_filename(Some("../sunset/sky:1"), "12345", 2, 3, "jpg");
        assert!(!fn1.contains(".."));
        assert!(!fn1.contains('/'));
        assert!(!fn1.contains('\\'));
        assert!(fn1.ends_with(".jpg"));
        assert!(fn1.contains("12345_p02"));
    }

    #[tokio::test]
    async fn resolves_multipage_work_artist_pagination_cancel_and_errors() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let origin = format!("http://{addr}");
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .unwrap_or("")
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/");
                    let (status, extra_hdr, body) = match path {
                        "/ajax/illust/1001" => (
                            "200 OK",
                            "",
                            r#"{"error":false,"body":{"illustTitle":"Starlight","userName":"ArtistA","pageCount":2,"width":1200,"height":1600,"uploadDate":"2026-06-01T00:00:00Z","urls":{"original":"https://i.pximg.net/img-original/1001_p0.jpg"}}}"#,
                        ),
                        "/ajax/illust/1001/pages" => (
                            "200 OK",
                            "",
                            r#"{"error":false,"body":[{"urls":{"original":"https://i.pximg.net/img-original/1001_p0.jpg"},"width":1200,"height":1600},{"urls":{"original":"https://i.pximg.net/img-original/1001_p1.png"},"width":1200,"height":1600}]}"#,
                        ),
                        "/ajax/illust/1002" => (
                            "200 OK",
                            "",
                            r#"{"error":false,"body":{"illustTitle":"Dawn","userName":"ArtistA","pageCount":1,"width":1920,"height":1080,"urls":{"original":"https://i.pximg.net/img-original/1002_p0.webp"}}}"#,
                        ),
                        "/ajax/illust/1002/pages" => (
                            "200 OK",
                            "",
                            r#"{"error":false,"body":[{"urls":{"original":"https://i.pximg.net/img-original/1002_p0.webp"},"width":1920,"height":1080}]}"#,
                        ),
                        "/ajax/user/55/profile/all" => (
                            "200 OK",
                            "",
                            r#"{"error":false,"body":{"illusts":{"1001":null,"1002":null},"manga":{}}}"#,
                        ),
                        "/ajax/illust/9999" => (
                            "429 Too Many Requests",
                            "Retry-After: 12\r\n",
                            r#"{"error":true}"#,
                        ),
                        "/ajax/illust/8888" => ("403 Forbidden", "", r#"{"error":true}"#),
                        _ => ("404 Not Found", "", r#"{"error":true}"#),
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra_hdr}Content-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        // Multi-page artwork preserves distinct JPG and PNG extensions.
        let single_t = parse_pixiv_url("https://www.pixiv.net/artworks/1001").unwrap();
        let single_res =
            resolve_pixiv_target_with_origin(&single_t, &origin, None, 10, 10, true, None, None)
                .await;
        assert!(single_res.error.is_none());
        assert_eq!(single_res.resources.len(), 2);
        assert_eq!(single_res.resources[0].format_hint.as_deref(), Some("jpg"));
        assert!(single_res.resources[0].filename.ends_with(".jpg"));
        assert_eq!(single_res.resources[1].format_hint.as_deref(), Some("png"));
        assert!(single_res.resources[1].filename.ends_with(".png"));

        // Artist gallery paginated enumeration + continuation cursor.
        let artist_t = parse_pixiv_url("https://www.pixiv.net/users/55/illustrations").unwrap();
        let page1 =
            resolve_pixiv_target_with_origin(&artist_t, &origin, None, 1, 10, true, None, None)
                .await;
        assert_eq!(page1.resources.len(), 1);
        assert!(!page1.exhausted);
        assert_eq!(page1.next_cursor.as_deref(), Some("offset:1"));
        assert_eq!(page1.resources[0].format_hint.as_deref(), Some("webp"));

        let page2 = resolve_pixiv_target_with_origin(
            &artist_t,
            &origin,
            page1.next_cursor.as_deref(),
            5,
            10,
            true,
            None,
            None,
        )
        .await;
        assert_eq!(page2.resources.len(), 2);
        assert!(page2.exhausted);

        // Cancellation stops before fetching works.
        let flag = Arc::new(AtomicBool::new(true));
        let cancelled = resolve_pixiv_target_with_origin(
            &artist_t,
            &origin,
            None,
            10,
            10,
            true,
            None,
            Some(flag),
        )
        .await;
        assert!(cancelled.resources.is_empty());
        assert!(!cancelled.exhausted);

        // 429 & 403 return clear reasons without fake success.
        let t429 = parse_pixiv_url("https://www.pixiv.net/artworks/9999").unwrap();
        let r429 =
            resolve_pixiv_target_with_origin(&t429, &origin, None, 5, 10, true, None, None).await;
        assert!(r429.error.unwrap().contains("429"));

        let t403 = parse_pixiv_url("https://www.pixiv.net/artworks/8888").unwrap();
        let r403 =
            resolve_pixiv_target_with_origin(&t403, &origin, None, 5, 10, true, None, None).await;
        assert_eq!(r403.auth_status, "auth_required");
    }
}
