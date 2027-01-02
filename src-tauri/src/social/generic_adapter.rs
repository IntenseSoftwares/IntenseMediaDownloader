//! Generic adapter for compatible public media pages and paginated galleries.
//!
//! Uses only the existing Rust HTTP (`reqwest`) and HTML (`scraper`) stack — no Selenium,
//! ChromeDriver, or external browser install required.
//!
//! Security & compliance guarantees:
//! - Strictly rejects private/loopback/SSRF targets via `validate_url_safety`.
//! - Never bypasses login walls, CAPTCHAs, DRM, or rate limits.
//! - Uses bounded HTML size, bounded pagination, per-host cooldown, deduplication, and
//!   persisted SQLite cursors for safe resume.
//! - Contains zero hardcoded third-party adult/niche domain names.

use crate::constants::USER_AGENT;
use crate::db::Database;
use crate::models::utc_now_iso;
use crate::settings::AppSettings;
use crate::social::adapter::{AdapterCapabilities, EnumerationPageResult, MediaPageAdapter};
use crate::social::providers::SocialHostLimiter;
use crate::social::{
    SocialContentType, SocialDetectedUrl, SocialErrorKind, SocialJobStatus, SocialMediaAsset,
    SocialMediaVariant, SocialPlatform, SocialPostPreview, SocialResolutionState,
};
use crate::universal_resolver::{build_safe_http_client, validate_url_safety};
use async_trait::async_trait;
use futures_util::StreamExt;
use scraper::{Html, Selector};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::time::Duration;
use url::Url;

const MAX_HTML_BYTES: usize = 6 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ParsedGenericPage {
    pub title: Option<String>,
    pub media_assets: Vec<SocialMediaAsset>,
    pub next_page_url: Option<String>,
    pub detail_links: Vec<String>,
    pub warnings: Vec<String>,
}

fn short_hash(input: &str) -> String {
    let mut h = Sha256::new();
    h.update(input.as_bytes());
    hex::encode(&h.finalize()[..6])
}

/// Pick the highest-width candidate from an HTML `srcset` attribute.
pub fn best_from_srcset(srcset: &str) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    for part in srcset.split(',') {
        let tokens: Vec<&str> = part.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        let url = tokens[0].trim();
        if url.is_empty() {
            continue;
        }
        let score = if let Some(desc) = tokens.get(1) {
            if let Some(w) = desc.strip_suffix('w') {
                w.parse::<u32>().unwrap_or(1)
            } else if let Some(x) = desc.strip_suffix('x') {
                (x.parse::<f32>().unwrap_or(1.0) * 1000.0) as u32
            } else {
                1
            }
        } else {
            1
        };
        if best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, url.to_string()));
        }
    }
    best.map(|(_, u)| u)
}

fn infer_media_type_and_ext(url: &Url, tag_hint: &str) -> Option<(&'static str, &'static str)> {
    let path = url.path().to_ascii_lowercase();
    for (ext, mtype) in [
        (".jpg", "image"),
        (".jpeg", "image"),
        (".png", "image"),
        (".webp", "image"),
        (".gif", "image"),
        (".avif", "image"),
        (".mp4", "video"),
        (".webm", "video"),
        (".mov", "video"),
        (".m4v", "video"),
    ] {
        if path.ends_with(ext) {
            let norm_ext = if ext == ".jpeg" {
                "jpg"
            } else {
                ext.trim_start_matches('.')
            };
            return Some((mtype, norm_ext));
        }
    }
    match tag_hint {
        "video" | "og:video" => Some(("video", "mp4")),
        "img" | "og:image" => Some(("image", "jpg")),
        _ => None,
    }
}

fn is_ignored_asset_url(u: &Url) -> bool {
    let h = u.host_str().unwrap_or("").to_ascii_lowercase();
    let p = u.path().to_ascii_lowercase();
    // Never treat X profile chrome, avatars, banners, emojis, or verification icons as downloadable media.
    if h == "abs.twimg.com"
        || h.ends_with(".abs.twimg.com")
        || p.contains("/profile_images/")
        || p.contains("/profile_banners/")
        || p.contains("/default_profile_images/")
        || p.contains("/sticky/default_profile_images/")
        || p.contains("/hashflags/")
        || p.contains("/twemoji/")
        || p.contains("/emoji/")
    {
        return true;
    }
    p.contains("favicon")
        || p.contains("sprite")
        || p.contains("pixel")
        || p.contains("spacer")
        || p.contains("logo")
        || p.ends_with(".svg")
        || p.ends_with(".css")
        || p.ends_with(".js")
}

/// Extract normalized public media assets, pagination link, and gallery detail links from HTML.
pub fn extract_generic_media_page(
    html: &str,
    base_url: &str,
    allow_local_network: bool,
    max_items: usize,
) -> ParsedGenericPage {
    let doc = Html::parse_document(html);
    let base = Url::parse(base_url).ok();
    let title_sel = Selector::parse("title").unwrap();
    let mut title = doc
        .select(&title_sel)
        .next()
        .map(|el| el.text().collect::<String>().trim().to_string())
        .filter(|s| !s.is_empty());

    let mut seen_urls = HashSet::new();
    let mut media_assets: Vec<SocialMediaAsset> = Vec::new();
    let mut detail_links: Vec<String> = Vec::new();
    let mut seen_details = HashSet::new();
    let mut warnings = Vec::new();

    let resolve_url = |raw: &str| -> Option<Url> {
        let cleaned = raw.trim();
        if cleaned.is_empty()
            || cleaned.starts_with('#')
            || cleaned.starts_with("data:")
            || cleaned.starts_with("blob:")
            || cleaned.starts_with("javascript:")
        {
            return None;
        }
        let u = match &base {
            Some(b) => b.join(cleaned).ok()?,
            None => Url::parse(cleaned).ok()?,
        };
        if validate_url_safety(u.as_str(), allow_local_network).is_err() {
            return None;
        }
        Some(u)
    };

    let mut push_asset = |resolved: Url, tag_hint: &str, alt: Option<String>, thumb: Option<String>| {
        if media_assets.len() >= max_items {
            return;
        }
        if is_ignored_asset_url(&resolved) {
            return;
        }
        let Some((mtype, ext)) = infer_media_type_and_ext(&resolved, tag_hint) else {
            return;
        };
        let full = resolved.to_string();
        if !seen_urls.insert(full.clone()) {
            return;
        }
        let idx = media_assets.len() + 1;
        let aid = short_hash(&full);
        let raw_stem = resolved
            .path_segments()
            .and_then(|mut s| s.next_back())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("media_{idx}.{ext}"));
        let filename_hint = crate::direct_dl::sanitize_download_filename(
            &raw_stem,
            &format!("media_{idx}"),
            Some(ext),
        );
        media_assets.push(SocialMediaAsset {
            index: idx,
            asset_id: aid,
            media_type: mtype.to_string(),
            thumbnail_url: thumb.or_else(|| (mtype == "image").then(|| full.clone())),
            media_url: Some(full.clone()),
            width: None,
            height: None,
            duration_seconds: None,
            resolution_label: alt.filter(|a| !a.trim().is_empty()).map(|a| a.chars().take(48).collect()),
            filesize_bytes: None,
            original_format: ext.to_string(),
            filename_hint,
            variants: vec![SocialMediaVariant {
                variant_id: "original".to_string(),
                label: "Original quality".to_string(),
                url: Some(full),
                format: Some(ext.to_string()),
                width: None,
                height: None,
                bitrate_kbps: None,
                filesize_bytes: None,
                has_audio: (mtype == "video").then_some(true),
                video_codec: None,
                audio_codec: None,
                is_ytdlp_format: false,
                ytdlp_format_id: None,
            }],
            downloadable: true,
            validated: false,
            content_type_header: None,
            is_poster_only: false,
            unavailable_reason: None,
            media_kind: Some(mtype.to_string()),
            source_relation: None,
            status_id: None,
            post_permalink: None,
            author_handle: None,
            published_at: None,
        });
    };

    // 1. OpenGraph / Twitter Card metadata
    let meta_sel = Selector::parse("meta[property], meta[name]").unwrap();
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
            "og:title" if title.is_none() => {
                let t = content.trim();
                if !t.is_empty() {
                    title = Some(t.to_string());
                }
            }
            "og:video" | "og:video:secure_url" => {
                if let Some(u) = resolve_url(content) {
                    push_asset(u, "og:video", None, None);
                }
            }
            "og:image" | "twitter:image" => {
                if let Some(u) = resolve_url(content) {
                    push_asset(u, "og:image", None, None);
                }
            }
            _ => {}
        }
    }

    // 2. JSON-LD ImageObject / VideoObject
    let ld_sel = Selector::parse("script[type='application/ld+json']").unwrap();
    for el in doc.select(&ld_sel) {
        let text = el.text().collect::<String>();
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
            extract_json_ld_media(&val, &resolve_url, &mut |u, hint| {
                push_asset(u, hint, None, None);
            });
        }
    }

    // 3. <video> / <source>
    let vid_sel = Selector::parse("video").unwrap();
    for el in doc.select(&vid_sel) {
        let poster = el.value().attr("poster").and_then(resolve_url).map(|u| u.to_string());
        if let Some(src) = el.value().attr("src") {
            if let Some(u) = resolve_url(src) {
                push_asset(u, "video", None, poster.clone());
            }
        }
        let src_sel = Selector::parse("source[src]").unwrap();
        for s in el.select(&src_sel) {
            if let Some(src) = s.value().attr("src") {
                if let Some(u) = resolve_url(src) {
                    push_asset(u, "video", None, poster.clone());
                }
            }
        }
    }

    // 4. <a> direct media links + pagination rel="next" + gallery detail candidates
    let mut next_page_url: Option<String> = None;
    let link_next_sel = Selector::parse("link[rel='next'][href], a[rel='next'][href]").unwrap();
    if let Some(el) = doc.select(&link_next_sel).next() {
        if let Some(href) = el.value().attr("href") {
            if let Some(u) = resolve_url(href) {
                next_page_url = Some(u.to_string());
            }
        }
    }

    let a_sel = Selector::parse("a[href]").unwrap();
    for el in doc.select(&a_sel) {
        let Some(href) = el.value().attr("href") else {
            continue;
        };
        let Some(u) = resolve_url(href) else {
            continue;
        };
        if infer_media_type_and_ext(&u, "").is_some() {
            let txt = el.text().collect::<String>();
            push_asset(u, "a", (!txt.trim().is_empty()).then_some(txt), None);
            continue;
        }
        if next_page_url.is_none() {
            let label = el.text().collect::<String>().trim().to_ascii_lowercase();
            let path_q = format!("{}?{}", u.path(), u.query().unwrap_or("")).to_ascii_lowercase();
            if matches!(label.as_str(), "next" | "next page" | "next ›" | "›" | "»")
                && (path_q.contains("page=") || path_q.contains("/page/"))
            {
                next_page_url = Some(u.to_string());
                continue;
            }
        }
        if let Some(ref b) = base {
            if u.host_str() == b.host_str()
                && u.as_str() != b.as_str()
                && (el.select(&Selector::parse("img").unwrap()).next().is_some())
                && detail_links.len() < 120
                && seen_details.insert(u.to_string())
            {
                detail_links.push(u.to_string());
            }
        }
    }

    // 5. <img> including lazy-load attributes & highest-res srcset
    let img_sel = Selector::parse("img").unwrap();
    for el in doc.select(&img_sel) {
        let w = el
            .value()
            .attr("width")
            .and_then(|v| v.trim_end_matches("px").parse::<u32>().ok());
        let h = el
            .value()
            .attr("height")
            .and_then(|v| v.trim_end_matches("px").parse::<u32>().ok());
        if w.is_some_and(|x| x <= 32) || h.is_some_and(|y| y <= 32) {
            continue;
        }
        let alt = el.value().attr("alt").map(str::to_string);
        let chosen = el
            .value()
            .attr("data-srcset")
            .or_else(|| el.value().attr("srcset"))
            .and_then(best_from_srcset)
            .or_else(|| {
                el.value()
                    .attr("data-original")
                    .or_else(|| el.value().attr("data-full-src"))
                    .or_else(|| el.value().attr("data-lazy-src"))
                    .or_else(|| el.value().attr("data-src"))
                    .or_else(|| el.value().attr("src"))
                    .map(str::to_string)
            });
        if let Some(src) = chosen {
            if let Some(u) = resolve_url(&src) {
                push_asset(u, "img", alt, None);
            }
        }
    }

    if media_assets.is_empty() && !detail_links.is_empty() {
        warnings.push(format!(
            "Found {} linked gallery page(s). Open individual items or use paginated collection mode.",
            detail_links.len()
        ));
    } else if media_assets.is_empty() {
        warnings.push(
            "No publicly downloadable media elements found on this page. JavaScript-rendered pages may require browser-assisted mode."
                .to_string(),
        );
    }

    ParsedGenericPage {
        title,
        media_assets,
        next_page_url,
        detail_links,
        warnings,
    }
}

fn extract_json_ld_media(
    val: &serde_json::Value,
    resolve_url: &dyn Fn(&str) -> Option<Url>,
    push: &mut dyn FnMut(Url, &str),
) {
    match val {
        serde_json::Value::Array(arr) => {
            for item in arr {
                extract_json_ld_media(item, resolve_url, push);
            }
        }
        serde_json::Value::Object(map) => {
            let ty = map
                .get("@type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ty.contains("videoobject") {
                if let Some(u) = map
                    .get("contentUrl")
                    .and_then(|v| v.as_str())
                    .and_then(resolve_url)
                {
                    push(u, "video");
                }
            } else if ty.contains("imageobject") {
                if let Some(u) = map
                    .get("contentUrl")
                    .or_else(|| map.get("url"))
                    .and_then(|v| v.as_str())
                    .and_then(resolve_url)
                {
                    push(u, "img");
                }
            }
            for v in map.values() {
                if v.is_object() || v.is_array() {
                    extract_json_ld_media(v, resolve_url, push);
                }
            }
        }
        _ => {}
    }
}

pub fn recognize_generic_public_page(url: &str) -> Option<SocialDetectedUrl> {
    let parsed = validate_url_safety(url, false).ok()?;
    let host = parsed.host_str()?.to_string();
    let id = short_hash(parsed.as_str());
    Some(SocialDetectedUrl {
        raw_url: url.trim().to_string(),
        normalized_url: parsed.to_string(),
        platform: SocialPlatform::GenericWeb,
        content_type: SocialContentType::Album,
        post_id: id,
        username: Some(host),
        is_short_link: false,
        is_profile_url: false,
        unsupported_reason: None,
    })
}

pub struct GenericMediaPageAdapter {
    db: Database,
    limiter: SocialHostLimiter,
}

impl GenericMediaPageAdapter {
    pub fn new(db: Database, limiter: SocialHostLimiter) -> Self {
        Self { db, limiter }
    }

    async fn fetch_html(
        &self,
        url: &str,
        settings: &AppSettings,
    ) -> Result<(String, String), (SocialErrorKind, String)> {
        let parsed = validate_url_safety(url, settings.universal_allow_local_network)
            .map_err(|e| (SocialErrorKind::UnsupportedContent, e))?;
        let host = parsed.host_str().unwrap_or("web").to_ascii_lowercase();
        if let Some(wait) = self.limiter.remaining_cooldown(&host).await {
            return Err((
                SocialErrorKind::RateLimited,
                format!("Host cooldown active — retry in {}s.", wait.as_secs().max(1)),
            ));
        }
        let _ = self
            .limiter
            .acquire(
                &host,
                settings.generic_page_host_cooldown_ms,
                settings.generic_page_concurrency,
            )
            .await;

        let client = build_safe_http_client(
            settings.network_timeout_seconds,
            settings.universal_allow_local_network,
        );
        let started = std::time::Instant::now();
        let resp = match client
            .get(parsed.as_str())
            .header("User-Agent", USER_AGENT)
            .header("Accept", "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8")
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                self.limiter.record_throttle(&host, false).await;
                return Err((SocialErrorKind::NetworkError, format!("Failed fetching page: {e}")));
            }
        };

        let code = resp.status().as_u16();
        if code == 429 {
            let wait_secs = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(crate::social::providers::parse_retry_after_secs)
                .unwrap_or(60);
            self.limiter
                .set_cooldown(&host, Duration::from_secs(wait_secs))
                .await;
            return Err((
                SocialErrorKind::RateLimited,
                format!("This site returned HTTP 429 (rate limited). Retry after ~{wait_secs}s."),
            ));
        }
        if code >= 500 {
            self.limiter.record_throttle(&host, false).await;
        } else if resp.status().is_success() {
            self.limiter.record_success(&host, started.elapsed()).await;
        }
        if code == 401 || code == 403 {
            return Err((
                SocialErrorKind::LoginRequired,
                format!("Access restricted (HTTP {code}). Private or login-protected pages are not bypassed."),
            ));
        }
        if code == 404 || code == 410 {
            return Err((
                SocialErrorKind::DeletedOrNotFound,
                format!("Page not found (HTTP {code})."),
            ));
        }
        if !resp.status().is_success() {
            return Err((
                SocialErrorKind::MediaUnavailable,
                format!("Server returned HTTP {code}."),
            ));
        }
        let final_url = resp.url().to_string();
        let mut bytes = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(Ok(chunk)) = stream.next().await {
            if bytes.len() + chunk.len() > MAX_HTML_BYTES {
                let take = MAX_HTML_BYTES - bytes.len();
                bytes.extend_from_slice(&chunk[..take]);
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((final_url, String::from_utf8_lossy(&bytes).into_owned()))
    }
}

#[async_trait]
impl MediaPageAdapter for GenericMediaPageAdapter {
    fn id(&self) -> &'static str {
        "generic_web"
    }

    fn platform(&self) -> SocialPlatform {
        SocialPlatform::GenericWeb
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            single_item: true,
            profile_or_gallery_batch: true,
            pagination: true,
            refresh_expired_url: true,
            supports_authenticated_session: false,
            supports_browser_assisted_fallback: true,
        }
    }

    fn recognize(&self, url: &str) -> Option<SocialDetectedUrl> {
        recognize_generic_public_page(url)
    }

    async fn resolve(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
        _use_auth: bool,
    ) -> SocialPostPreview {
        match self.fetch_html(&detected.normalized_url, settings).await {
            Ok((final_url, html)) => {
                let parsed = extract_generic_media_page(
                    &html,
                    &final_url,
                    settings.universal_allow_local_network,
                    settings.generic_page_max_items,
                );
                let downloadable = !parsed.media_assets.is_empty();
                let thumb = parsed
                    .media_assets
                    .first()
                    .and_then(|a| a.thumbnail_url.clone().or_else(|| a.media_url.clone()));
                SocialPostPreview {
                    platform: SocialPlatform::GenericWeb,
                    content_type: if parsed.media_assets.len() > 1 {
                        SocialContentType::Album
                    } else if parsed
                        .media_assets
                        .first()
                        .is_some_and(|a| a.media_type == "video")
                    {
                        SocialContentType::Video
                    } else {
                        SocialContentType::Image
                    },
                    post_id: detected.post_id.clone(),
                    original_url: detected.raw_url.clone(),
                    permalink: final_url,
                    author_name: parsed.title.clone(),
                    username: detected.username.clone(),
                    profile_image_url: None,
                    caption: parsed.title,
                    published_at: None,
                    thumbnail_url: thumb,
                    reported_media_count: Some(parsed.media_assets.len()),
                    assets: parsed.media_assets,
                    oembed_provider_url: None,
                    oembed_available: false,
                    resolution_method: "generic_public_html".to_string(),
                    used_authenticated_session: false,
                    status: if downloadable {
                        SocialJobStatus::PreviewReady
                    } else {
                        SocialJobStatus::Failed
                    },
                    resolution_state: if downloadable {
                        SocialResolutionState::DownloadReady
                    } else {
                        SocialResolutionState::MediaUnavailable
                    },
                    media_validated: false,
                    error_kind: if downloadable {
                        SocialErrorKind::None
                    } else {
                        SocialErrorKind::MediaUnavailable
                    },
                    error_message: (!downloadable).then(|| {
                        "No publicly downloadable media found on this page.".to_string()
                    }),
                    warnings: parsed.warnings,
                    media_downloadable: downloadable,
                    from_cache: false,
                    resolved_at: utc_now_iso(),
                }
            }
            Err((kind, msg)) => SocialPostPreview {
                platform: SocialPlatform::GenericWeb,
                content_type: SocialContentType::Album,
                post_id: detected.post_id.clone(),
                original_url: detected.raw_url.clone(),
                permalink: detected.normalized_url.clone(),
                author_name: None,
                username: detected.username.clone(),
                profile_image_url: None,
                caption: None,
                published_at: None,
                thumbnail_url: None,
                reported_media_count: None,
                assets: Vec::new(),
                oembed_provider_url: None,
                oembed_available: false,
                resolution_method: "generic_public_html".to_string(),
                used_authenticated_session: false,
                status: SocialJobStatus::Failed,
                resolution_state: if kind == SocialErrorKind::RateLimited {
                    SocialResolutionState::RateLimited
                } else {
                    SocialResolutionState::MediaUnavailable
                },
                media_validated: false,
                error_kind: kind,
                error_message: Some(msg),
                warnings: Vec::new(),
                media_downloadable: false,
                from_cache: false,
                resolved_at: utc_now_iso(),
            },
        }
    }

    async fn enumerate(
        &self,
        detected: &SocialDetectedUrl,
        cursor: Option<&str>,
        max_items: usize,
        settings: &AppSettings,
        _use_auth: bool,
    ) -> EnumerationPageResult {
        let cursor_key = format!("generic_web:{}", detected.post_id);
        let mut current_url = cursor
            .map(str::to_string)
            .or_else(|| {
                self.db
                    .get_discovery_cursor(&cursor_key)
                    .and_then(|(c, _, done)| (!done).then_some(c).flatten())
            })
            .unwrap_or_else(|| detected.normalized_url.clone());

        let mut seen_pages = HashSet::new();
        let mut seen_assets = HashSet::new();
        let mut seen_ids: Vec<String> = Vec::new();
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        let mut partial_error = None;
        let max_pages = settings.generic_page_max_pages.clamp(1, 500);
        let mut total_assets = 0usize;
        let mut stale_pages = 0usize;
        let mut exhausted = false;

        for page_idx in 0..max_pages {
            if !seen_pages.insert(current_url.clone()) || total_assets >= max_items {
                exhausted = true;
                break;
            }
            let (final_url, html) = match self.fetch_html(&current_url, settings).await {
                Ok(pair) => pair,
                Err((_, msg)) => {
                    partial_error = Some(msg);
                    break;
                }
            };
            let parsed = extract_generic_media_page(
                &html,
                &final_url,
                settings.universal_allow_local_network,
                max_items.saturating_sub(total_assets),
            );
            let fresh_assets: Vec<SocialMediaAsset> = parsed
                .media_assets
                .into_iter()
                .filter(|a| {
                    a.media_url
                        .as_deref()
                        .is_some_and(|u| seen_assets.insert(u.to_string()))
                })
                .collect();

            if fresh_assets.is_empty() {
                stale_pages += 1;
                if stale_pages >= 2 {
                    exhausted = true;
                    break;
                }
            } else {
                stale_pages = 0;
                for a in &fresh_assets {
                    seen_ids.push(a.asset_id.clone());
                }
                total_assets += fresh_assets.len();
                let thumb = fresh_assets
                    .first()
                    .and_then(|a| a.thumbnail_url.clone().or_else(|| a.media_url.clone()));
                items.push(SocialPostPreview {
                    platform: SocialPlatform::GenericWeb,
                    content_type: SocialContentType::Album,
                    post_id: format!("{}_p{}", detected.post_id, page_idx + 1),
                    original_url: final_url.clone(),
                    permalink: final_url,
                    author_name: parsed.title.clone(),
                    username: detected.username.clone(),
                    profile_image_url: None,
                    caption: parsed.title,
                    published_at: None,
                    thumbnail_url: thumb,
                    reported_media_count: Some(fresh_assets.len()),
                    assets: fresh_assets,
                    oembed_provider_url: None,
                    oembed_available: false,
                    resolution_method: "generic_public_html_paginated".to_string(),
                    used_authenticated_session: false,
                    status: SocialJobStatus::PreviewReady,
                    resolution_state: SocialResolutionState::DownloadReady,
                    media_validated: false,
                    error_kind: SocialErrorKind::None,
                    error_message: None,
                    warnings: parsed.warnings,
                    media_downloadable: true,
                    from_cache: false,
                    resolved_at: utc_now_iso(),
                });
            }

            let Some(next) = parsed.next_page_url else {
                exhausted = true;
                break;
            };
            let _ = self.db.save_discovery_cursor(
                &cursor_key,
                "generic_web",
                &detected.normalized_url,
                Some(&next),
                &seen_ids,
                false,
            );
            current_url = next;
        }

        if exhausted && partial_error.is_none() {
            let _ = self.db.save_discovery_cursor(
                &cursor_key,
                "generic_web",
                &detected.normalized_url,
                None,
                &seen_ids,
                true,
            );
        } else if total_assets >= max_items {
            warnings.push(format!("Stopped at configured max item limit ({max_items})."));
        }

        EnumerationPageResult {
            items,
            next_cursor: (!exhausted).then_some(current_url),
            exhausted,
            known_total: exhausted.then_some(total_assets),
            partial_error,
            warnings,
            pages_fetched: seen_pages.len(),
            items_discovered: total_assets,
            skipped_count: 0,
            duplicate_count: 0,
            posts_scanned: seen_pages.len(),
            unique_media_count: total_assets,
            cap_reached: total_assets >= max_items && !exhausted,
            mode: Some("generic_paginated".to_string()),
            used_profile_id: None,
            used_profile_label: None,
            profile_attempts: Vec::new(),
            status_reason: None,
            error_kind: None,
            progress_phase: Some(if exhausted { "complete" } else { "partial" }.to_string()),
            diagnostics: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_relative_lazy_srcset_og_and_pagination_links() {
        let html = r#"
            <html>
              <head>
                <title>Sample Gallery</title>
                <meta property="og:image" content="/covers/hero.jpg" />
                <link rel="next" href="?page=2" />
              </head>
              <body>
                <img data-srcset="/img/small.jpg 400w, /img/full.jpg 1920w" alt="Mountain" />
                <img data-lazy-src="/img/lazy.png" width="800" height="600" />
                <video poster="/img/p.jpg"><source src="/vid/clip.mp4" /></video>
                <img src="/img/pixel.gif" width="1" height="1" />
                <a href="/files/photo.webp">Download</a>
              </body>
            </html>
        "#;
        let res = extract_generic_media_page(html, "https://example.org/gallery/1", false, 50);
        assert_eq!(res.title.as_deref(), Some("Sample Gallery"));
        assert_eq!(res.next_page_url.as_deref(), Some("https://example.org/gallery/1?page=2"));
        let urls: Vec<&str> = res
            .media_assets
            .iter()
            .filter_map(|a| a.media_url.as_deref())
            .collect();
        assert!(urls.contains(&"https://example.org/covers/hero.jpg"));
        assert!(urls.contains(&"https://example.org/img/full.jpg"));
        assert!(urls.contains(&"https://example.org/img/lazy.png"));
        assert!(urls.contains(&"https://example.org/vid/clip.mp4"));
        assert!(urls.contains(&"https://example.org/files/photo.webp"));
        assert!(!urls.iter().any(|u| u.contains("pixel.gif")));
    }

    #[test]
    fn blocks_ssrf_private_and_loopback_urls() {
        assert!(recognize_generic_public_page("http://127.0.0.1/gallery").is_none());
        assert!(recognize_generic_public_page("http://localhost:8080/").is_none());
        assert!(recognize_generic_public_page("http://192.168.1.5/pics").is_none());
        assert!(recognize_generic_public_page("https://example.org/gallery").is_some());
    }

    #[test]
    fn ignores_x_profile_avatars_banners_and_chrome_assets() {
        let html = r#"
            <html>
              <head>
                <title>Example Profile</title>
                <meta property="og:image" content="https://pbs.twimg.com/profile_images/123456/avatar_400x400.jpg" />
              </head>
              <body>
                <img src="https://pbs.twimg.com/profile_images/123456/avatar_400x400.jpg" width="400" height="400" />
                <img src="https://pbs.twimg.com/profile_banners/123456/1700000000/1500x500" width="1500" height="500" />
                <img src="https://abs.twimg.com/sticky/default_profile_images/default_profile_400x400.png" width="400" height="400" />
                <img src="https://abs.twimg.com/emoji/v2/svg/1f680.svg" width="72" height="72" />
                <img src="https://abs.twimg.com/hashflags/test/test.png" width="64" height="64" />
                <img src="https://pbs.twimg.com/media/RealPhotoABC.jpg" width="1200" height="800" />
              </body>
            </html>
        "#;
        let res = extract_generic_media_page(html, "https://example.org/page", false, 50);
        let urls: Vec<&str> = res
            .media_assets
            .iter()
            .filter_map(|a| a.media_url.as_deref())
            .collect();
        assert_eq!(urls, vec!["https://pbs.twimg.com/media/RealPhotoABC.jpg"]);
    }
}
