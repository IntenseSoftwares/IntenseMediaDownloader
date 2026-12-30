//! Public-first provider adapters for Instagram, Threads, and Facebook.
//!
//! Rules enforced here:
//! - ALWAYS attempt anonymous public access FIRST — never send Meta cookies unless
//!   anonymous resolution genuinely hit an auth wall AND the user explicitly opted in.
//! - NO Googlebot/crawler impersonation.
//! - NO undocumented private GraphQL login-wall bypasses.
//! - NO unofficial yt-dlp Threads plugin.
//! - NEVER invoke yt-dlp's Instagram profile extractor.
//! - Respect per-host concurrency, request pacing, and HTTP 429 backoff.

use crate::constants::BROWSER_USER_AGENT;
use crate::cookies::CookieManager;
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::logging::ActivityBus;
use crate::settings::AppSettings;
use crate::social::html_parser::{
    classify_response_error, infer_format_from_url_or_mime, parse_public_social_html,
};
use crate::social::oembed::{MetaOEmbedClient, OEmbedError};
use crate::social::url::parse_social_url;
use crate::social::{
    SocialContentType, SocialDetectedUrl, SocialErrorKind, SocialJobStatus, SocialMediaAsset,
    SocialMediaVariant, SocialPlatform, SocialPostPreview,
};
use crate::universal_resolver::validate_url_safety;
use crate::ytdlp::{MediaExtractor, YtDlpProcessEngine};
use reqwest::header::{COOKIE, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, Semaphore};

const MAX_PUBLIC_HTML_BYTES: usize = 6 * 1024 * 1024;

#[derive(Clone)]
pub struct SocialHostLimiter {
    last_hit: Arc<Mutex<HashMap<String, Instant>>>,
    host_sems: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
}

impl SocialHostLimiter {
    pub fn new() -> Self {
        Self {
            last_hit: Arc::new(Mutex::new(HashMap::new())),
            host_sems: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn acquire(&self, host: &str, min_interval_ms: u64, max_concurrency: usize) -> tokio::sync::OwnedSemaphorePermit {
        let h = host.to_lowercase();
        let sem = {
            let mut map = self.host_sems.lock().await;
            map.entry(h.clone())
                .or_insert_with(|| Arc::new(Semaphore::new(max_concurrency.clamp(1, 4))))
                .clone()
        };
        let permit = sem.acquire_owned().await.expect("host semaphore open");
        let wait_dur = {
            let mut map = self.last_hit.lock().await;
            let now = Instant::now();
            let interval = Duration::from_millis(min_interval_ms.clamp(300, 10_000));
            if let Some(prev) = map.get(&h) {
                let elapsed = now.duration_since(*prev);
                if elapsed < interval {
                    let wait = interval - elapsed;
                    map.insert(h, now + wait);
                    Some(wait)
                } else {
                    map.insert(h, now);
                    None
                }
            } else {
                map.insert(h, now);
                None
            }
        };
        if let Some(d) = wait_dur {
            tokio::time::sleep(d).await;
        }
        permit
    }
}

impl Default for SocialHostLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub struct SocialProviderContext {
    pub db: Database,
    pub deps: DependencyManager,
    pub cookies: CookieManager,
    pub logs: ActivityBus,
    pub oembed: MetaOEmbedClient,
    pub limiter: SocialHostLimiter,
}

impl SocialProviderContext {
    pub fn new(db: Database, deps: DependencyManager, cookies: CookieManager, logs: ActivityBus) -> Self {
        let oembed = MetaOEmbedClient::new(db.clone(), 15);
        Self {
            db,
            deps,
            cookies,
            logs,
            oembed,
            limiter: SocialHostLimiter::new(),
        }
    }

    fn build_http_client(&self, timeout_secs: u64, allow_local: bool) -> reqwest::Client {
        let policy = Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("Too many HTTP redirects (limit: 10).");
            }
            if let Err(msg) = validate_url_safety(attempt.url().as_str(), allow_local) {
                return attempt.error(msg);
            }
            attempt.follow()
        });
        reqwest::Client::builder()
            .user_agent(BROWSER_USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.clamp(10, 60)))
            .redirect(policy)
            .build()
            .unwrap_or_default()
    }

    pub async fn resolve_detected(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
        force_refresh: bool,
        allow_authenticated_retry: bool,
    ) -> SocialPostPreview {
        let mut preview = self
            .resolve_attempt(detected, settings, force_refresh, false)
            .await;

        // Only retry with optional user-consented session when:
        //   1. Anonymous resolution genuinely returned an authentication error (NEVER 429 or parser miss!),
        //   2. Authenticated retry is explicitly permitted,
        //   3. User opted in via Settings (`social_auth_enabled`), AND
        //   4. User has a stored profile containing matching social cookies.
        let can_retry_auth = preview.error_kind.requires_auth()
            && allow_authenticated_retry
            && settings.social_auth_enabled
            && self
                .cookies
                .profile_has_social_cookies(settings.active_social_cookie_profile_id.as_deref());

        if can_retry_auth {
            self.logs.info(
                "social",
                format!(
                    "Anonymous public access required login for {} {}; retrying with user-authorized session.",
                    detected.platform.display_name(),
                    detected.post_id
                ),
                "",
                None,
            );
            let auth_preview = self
                .resolve_attempt(detected, settings, true, true)
                .await;
            if auth_preview.media_downloadable || !auth_preview.assets.is_empty() {
                preview = auth_preview;
            } else {
                // Keep honest status/warnings from auth attempt too
                preview.warnings.push(
                    "Authorized session retry did not grant access to downloadable media (account may not be authorized or session may have expired)."
                        .into(),
                );
            }
        }

        // Persist metadata-only preview cache (NEVER persisting expiring signed CDN URLs!)
        if settings.social_preview_cache_enabled
            && !preview.used_authenticated_session
            && preview.status != SocialJobStatus::AwaitingAuthorization
            && preview.error_kind != SocialErrorKind::RateLimited
        {
            let cache_key = format!(
                "social_preview:{}:{}",
                detected.platform.as_str(),
                detected.post_id
            );
            let sanitized = preview.stripped_for_cache();
            if let Ok(json) = serde_json::to_string(&sanitized) {
                let _ = self.db.save_social_preview_cache(
                    &cache_key,
                    detected.platform.as_str(),
                    Some(&detected.post_id),
                    &preview.permalink,
                    &json,
                    settings.social_preview_cache_ttl_minutes,
                );
            }
        }

        preview
    }

    async fn resolve_attempt(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
        force_refresh: bool,
        use_auth: bool,
    ) -> SocialPostPreview {
        let mut preview = SocialPostPreview {
            platform: detected.platform,
            content_type: detected.content_type,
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
            resolution_method: "public_page".to_string(),
            used_authenticated_session: use_auth,
            status: SocialJobStatus::Resolving,
            error_kind: SocialErrorKind::None,
            error_message: None,
            warnings: Vec::new(),
            media_downloadable: false,
            from_cache: false,
            resolved_at: crate::models::utc_now_iso(),
        };

        // Honest early handling for unsupported anonymous types (Instagram stories/profiles)
        if let Some(ref reason) = detected.unsupported_reason {
            if !use_auth {
                preview.warnings.push(reason.clone());
                if detected.content_type == SocialContentType::Story {
                    preview.status = SocialJobStatus::AwaitingAuthorization;
                    preview.error_kind = SocialErrorKind::AuthorizedFollowerRequired;
                    preview.error_message = Some(reason.clone());
                    return preview;
                }
            }
        }

        // Check SQLite metadata-only preview cache only when not forcing refresh (note: cached entries have media_url stripped!)
        let cache_key = format!(
            "social_preview:{}:{}",
            detected.platform.as_str(),
            detected.post_id
        );
        let cached_meta: Option<SocialPostPreview> =
            if settings.social_preview_cache_enabled && !force_refresh && !use_auth {
                self.db
                    .get_social_preview_cache(&cache_key)
                    .and_then(|(json, _)| serde_json::from_str::<SocialPostPreview>(&json).ok())
            } else {
                None
            };

        if let Some(ref cm) = cached_meta {
            preview.author_name = cm.author_name.clone();
            preview.username = preview.username.clone().or_else(|| cm.username.clone());
            preview.caption = cm.caption.clone();
            preview.published_at = cm.published_at.clone();
            preview.thumbnail_url = cm.thumbnail_url.clone();
            preview.oembed_available = cm.oembed_available;
            preview.oembed_provider_url = cm.oembed_provider_url.clone();
        }

        // Step 1: Anonymous (or opted-in auth) public webpage fetch + structured data parsing
        let mut page_error_kind = SocialErrorKind::None;
        let mut page_error_msg: Option<String> = None;

        if settings.social_public_resolution_enabled {
            match self
                .fetch_public_html(&detected.normalized_url, settings, use_auth)
                .await
            {
                Ok((code, final_url, html)) => {
                    // If a short/share link redirected to a canonical URL, adopt it!
                    if let Some(canon) = parse_social_url(&final_url) {
                        preview.permalink = canon.normalized_url;
                        if canon.post_id != preview.post_id && detected.is_short_link {
                            preview.post_id = canon.post_id;
                        }
                        if preview.username.is_none() {
                            preview.username = canon.username;
                        }
                        if preview.content_type == SocialContentType::Post {
                            preview.content_type = canon.content_type;
                        }
                    } else if final_url.starts_with("https://") {
                        preview.permalink = final_url.clone();
                    }

                    if (200..300).contains(&code) {
                        let parsed = parse_public_social_html(
                            &html,
                            detected.platform,
                            &preview.post_id,
                            &final_url,
                        );
                        if preview.author_name.is_none() {
                            preview.author_name = parsed.author_name;
                        }
                        if preview.username.is_none() {
                            preview.username = parsed.username;
                        }
                        preview.profile_image_url = parsed.profile_image_url;
                        if preview.caption.is_none() {
                            preview.caption = parsed.caption;
                        }
                        if preview.published_at.is_none() {
                            preview.published_at = parsed.published_at;
                        }
                        if preview.thumbnail_url.is_none() {
                            preview.thumbnail_url = parsed.thumbnail_url;
                        }
                        if let Some(ct) = parsed.content_type_hint {
                            if !matches!(
                                preview.content_type,
                                SocialContentType::Reel | SocialContentType::Album
                            ) {
                                preview.content_type = ct;
                            }
                        }
                        preview.reported_media_count = parsed.reported_media_count;
                        preview.warnings.extend(parsed.warnings);

                        if !parsed.assets.is_empty() {
                            preview.assets = parsed.assets;
                            preview.media_downloadable =
                                preview.assets.iter().any(|a| a.downloadable);
                            preview.resolution_method = if use_auth {
                                "authenticated_page".to_string()
                            } else {
                                "public_page".to_string()
                            };
                        } else {
                            // No downloadable media found in public HTML — classify honestly!
                            let kind =
                                classify_response_error(code, &final_url, &html, detected.platform);
                            page_error_kind = kind;
                            page_error_msg = Some(default_error_message(kind, detected.platform));
                        }
                    } else {
                        let kind =
                            classify_response_error(code, &final_url, &html, detected.platform);
                        page_error_kind = kind;
                        page_error_msg = Some(default_error_message(kind, detected.platform));
                    }
                }
                Err((kind, msg)) => {
                    page_error_kind = kind;
                    page_error_msg = Some(msg);
                }
            }
        }

        // Step 2: Supported yt-dlp extraction for Instagram & Facebook videos/Reels/posts
        // NEVER for Threads (no unofficial Threads plugin!) and NEVER for Instagram profiles!
        let allow_ytdlp = match detected.platform {
            SocialPlatform::Instagram => {
                !detected.is_profile_url
                    && detected.content_type != SocialContentType::Story
                    && (preview.assets.is_empty()
                        || preview.assets.iter().all(|a| a.media_type == "image")
                        || matches!(
                            preview.content_type,
                            SocialContentType::Reel | SocialContentType::Video
                        ))
            }
            SocialPlatform::Facebook => {
                !detected.is_profile_url
                    && detected.content_type != SocialContentType::Image
                    && (preview.assets.is_empty()
                        || matches!(
                            preview.content_type,
                            SocialContentType::Reel | SocialContentType::Video
                        ))
            }
            SocialPlatform::Threads => false,
        };

        // Never hammer yt-dlp if we already received HTTP 429 rate limiting or anti-bot challenge!
        let should_try_ytdlp = allow_ytdlp
            && !matches!(
                page_error_kind,
                SocialErrorKind::RateLimited
                    | SocialErrorKind::ChallengeOrAntiBot
                    | SocialErrorKind::DeletedOrNotFound
            );

        if should_try_ytdlp {
            if let Ok(yt_assets) = self
                .probe_with_ytdlp(&preview.permalink, &preview.post_id, settings, use_auth)
                .await
            {
                let (meta_author, meta_caption, meta_thumb, meta_date, assets) = yt_assets;
                if preview.author_name.is_none() {
                    preview.author_name = meta_author;
                }
                if preview.caption.is_none() {
                    preview.caption = meta_caption;
                }
                if preview.thumbnail_url.is_none() {
                    preview.thumbnail_url = meta_thumb;
                }
                if preview.published_at.is_none() {
                    preview.published_at = meta_date;
                }
                if !assets.is_empty() {
                    // Prefer yt-dlp multi-format video/carousel assets when HTML missed them or had only poster images
                    let html_had_only_poster = preview.assets.len() == 1
                        && preview.assets[0].media_type == "image"
                        && assets.iter().any(|a| a.media_type == "video");
                    if preview.assets.is_empty()
                        || html_had_only_poster
                        || assets.len() > preview.assets.len()
                    {
                        preview.assets = assets;
                        preview.media_downloadable = true;
                        preview.resolution_method = if use_auth {
                            "ytdlp_authenticated".to_string()
                        } else {
                            "ytdlp_public".to_string()
                        };
                        page_error_kind = SocialErrorKind::None;
                        page_error_msg = None;
                    }
                }
            }
        }

        // Step 3: Official Meta tokenless oEmbed API (June 15, 2026) for preview/metadata assistance.
        // Never treated as a direct media download URL!
        if settings.social_oembed_enabled
            && !matches!(
                detected.content_type,
                SocialContentType::Story | SocialContentType::Highlight
            )
            && page_error_kind != SocialErrorKind::RateLimited
        {
            match self
                .oembed
                .fetch(
                    detected.platform,
                    preview.content_type,
                    &preview.permalink,
                    Some(&preview.post_id),
                    settings.social_preview_cache_enabled,
                    settings.social_preview_cache_ttl_minutes,
                    settings.social_oembed_max_per_hour,
                    force_refresh,
                )
                .await
            {
                Ok(oe) => {
                    preview.oembed_available = true;
                    preview.oembed_provider_url = oe.provider_url;
                    if preview.caption.is_none() {
                        preview.caption = oe.text_excerpt;
                    }
                    // Strictly optional legacy fields (never assumed present!)
                    if preview.author_name.is_none() {
                        preview.author_name = oe.author_name;
                    }
                    if preview.thumbnail_url.is_none() {
                        preview.thumbnail_url = oe.thumbnail_url;
                    }
                    if preview.assets.is_empty() && page_error_kind.requires_auth() {
                        // oEmbed succeeded publicly, so content IS public — do NOT falsely prompt for login!
                        page_error_kind = SocialErrorKind::MediaUnavailable;
                        page_error_msg = Some(
                            "Public preview metadata is available via official Meta oEmbed, but the original downloadable media file is not exposed through supported public methods."
                                .into(),
                        );
                    }
                    if preview.assets.is_empty() && preview.resolution_method == "public_page" {
                        preview.resolution_method = "oembed_preview".to_string();
                    }
                }
                Err(OEmbedError::RateLimited(msg)) => {
                    preview.warnings.push(msg);
                }
                Err(OEmbedError::NotFound(_)) => {
                    if preview.assets.is_empty() && page_error_kind == SocialErrorKind::ParserFailure {
                        page_error_kind = SocialErrorKind::DeletedOrNotFound;
                        page_error_msg = Some(default_error_message(
                            SocialErrorKind::DeletedOrNotFound,
                            detected.platform,
                        ));
                    }
                }
                Err(OEmbedError::NotPublicOrAuthRequired(_)) => {
                    // Only reinforces auth requirement if public HTML also failed with auth evidence
                }
                Err(OEmbedError::Unavailable(msg)) => {
                    self.logs.debug("social", "oEmbed unavailable", msg, None);
                }
            }
        }

        // Report partial carousel honesty
        if let Some(reported) = preview.reported_media_count {
            if reported > preview.assets.len() && !preview.assets.is_empty() {
                preview.warnings.push(format!(
                    "Resolved {} of {} carousel items publicly; the remaining item(s) were not exposed anonymously.",
                    preview.assets.len(),
                    reported
                ));
            }
        }
        if preview.assets.len() > 1 {
            preview.content_type = if preview.platform == SocialPlatform::Facebook {
                SocialContentType::Album
            } else {
                SocialContentType::Carousel
            };
        }
        if detected.is_profile_url && preview.assets.is_empty() {
            preview.warnings.push(
                "Bulk profile crawling is intentionally limited without authorized access. Paste specific post, Reel, photo, or video links for reliable resolution."
                    .into(),
            );
        }
        if preview.platform == SocialPlatform::Threads
            && preview.assets.is_empty()
            && !page_error_kind.requires_auth()
            && page_error_kind != SocialErrorKind::DeletedOrNotFound
            && page_error_kind != SocialErrorKind::RateLimited
        {
            preview.warnings.push(
                "Threads does not always expose direct downloadable original media URLs to anonymous standard webpage requests. IMD does not impersonate crawlers or use unofficial login-wall bypasses."
                    .into(),
            );
        }

        // Final status classification
        if !preview.assets.is_empty() && preview.media_downloadable {
            preview.status = SocialJobStatus::PreviewReady;
            preview.error_kind = SocialErrorKind::None;
            preview.error_message = None;
        } else if page_error_kind.requires_auth() {
            preview.status = SocialJobStatus::AwaitingAuthorization;
            preview.error_kind = page_error_kind;
            preview.error_message = page_error_msg;
        } else if preview.oembed_available || preview.caption.is_some() || preview.thumbnail_url.is_some() {
            preview.status = SocialJobStatus::PreviewReady;
            preview.error_kind = SocialErrorKind::MediaUnavailable;
            preview.error_message = Some(
                "Public post preview is accessible, but downloadable original media files could not be retrieved through supported public methods."
                    .into(),
            );
        } else {
            preview.status = SocialJobStatus::Failed;
            preview.error_kind = if page_error_kind == SocialErrorKind::None {
                SocialErrorKind::ParserFailure
            } else {
                page_error_kind
            };
            preview.error_message = page_error_msg.or_else(|| {
                Some(default_error_message(preview.error_kind, detected.platform))
            });
        }

        preview
    }

    async fn fetch_public_html(
        &self,
        url: &str,
        settings: &AppSettings,
        use_auth: bool,
    ) -> Result<(u16, String, String), (SocialErrorKind, String)> {
        let parsed = validate_url_safety(url, settings.universal_allow_local_network)
            .map_err(|e| (SocialErrorKind::UnsupportedContent, e))?;
        let host = parsed.host_str().unwrap_or("meta").to_string();
        let _permit = self
            .limiter
            .acquire(
                &host,
                settings.social_min_request_interval_ms,
                settings.social_concurrency,
            )
            .await;

        let client = self.build_http_client(
            settings.network_timeout_seconds,
            settings.universal_allow_local_network,
        );

        let max_attempts = 1 + settings.social_max_retries.min(3);
        let mut last_err = (
            SocialErrorKind::NetworkError,
            "Failed to fetch public page.".to_string(),
        );

        for attempt in 1..=max_attempts {
            let mut req = client
                .get(url)
                .header(
                    "Accept",
                    "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
                )
                .header("Accept-Language", "en-US,en;q=0.9");
            if use_auth {
                if let Some(cookie_hdr) = self.cookies.build_cookie_header_for_host(
                    settings.active_social_cookie_profile_id.as_deref(),
                    &host,
                ) {
                    req = req.header(COOKIE, cookie_hdr);
                }
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = (
                        SocialErrorKind::NetworkError,
                        format!("Network error contacting {host}: {e}"),
                    );
                    if attempt < max_attempts {
                        tokio::time::sleep(Duration::from_secs(attempt as u64 * 2)).await;
                        continue;
                    }
                    return Err(last_err);
                }
            };

            let status = resp.status().as_u16();
            let final_url = resp.url().to_string();

            if status == 429 {
                let wait_secs = resp
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(attempt as u64 * 3)
                    .min(15);
                last_err = (
                    SocialErrorKind::RateLimited,
                    format!("{host} returned HTTP 429 (rate limited). Please wait and retry."),
                );
                if attempt < max_attempts {
                    tokio::time::sleep(Duration::from_secs(wait_secs)).await;
                    continue;
                }
                return Err(last_err);
            }

            if status >= 500 && attempt < max_attempts {
                last_err = (
                    SocialErrorKind::NetworkError,
                    format!("{host} returned HTTP {status}."),
                );
                tokio::time::sleep(Duration::from_secs(attempt as u64 * 2)).await;
                continue;
            }

            let bytes = resp.bytes().await.unwrap_or_default();
            let slice = if bytes.len() > MAX_PUBLIC_HTML_BYTES {
                &bytes[..MAX_PUBLIC_HTML_BYTES]
            } else {
                &bytes
            };
            let html = String::from_utf8_lossy(slice).to_string();
            return Ok((status, final_url, html));
        }

        Err(last_err)
    }

    async fn probe_with_ytdlp(
        &self,
        permalink: &str,
        post_id: &str,
        settings: &AppSettings,
        use_auth: bool,
    ) -> Result<(Option<String>, Option<String>, Option<String>, Option<String>, Vec<SocialMediaAsset>), String> {
        let tools = self.deps.resolve_all_paths(settings);
        if tools.ytdlp.is_none() {
            return Err("yt-dlp not installed".to_string());
        }
        let eph = if use_auth {
            self.cookies
                .materialize_ephemeral(settings.active_social_cookie_profile_id.as_deref())
        } else {
            None
        };
        let proxy = (!settings.proxy_url.trim().is_empty()).then_some(settings.proxy_url.clone());
        let engine = YtDlpProcessEngine::new(tools, settings.network_timeout_seconds, None, proxy)
            .with_ephemeral_cookie(eph);

        let info = engine.inspect_url(permalink, false).await?;
        Ok(parse_ytdlp_social_json(&info, post_id))
    }
}

pub fn parse_ytdlp_social_json(
    info: &Value,
    post_id: &str,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Vec<SocialMediaAsset>,
) {
    let author = info
        .get("uploader")
        .or_else(|| info.get("channel"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let caption = info
        .get("description")
        .or_else(|| info.get("title"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let thumb = info
        .get("thumbnail")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let date = info
        .get("upload_date")
        .and_then(|v| v.as_str())
        .map(|d| {
            if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
                format!("{}-{}-{}", &d[0..4], &d[4..6], &d[6..8])
            } else {
                d.to_string()
            }
        });

    let mut assets = Vec::new();
    let entries: Vec<&Value> = if let Some(arr) = info.get("entries").and_then(|e| e.as_array()) {
        arr.iter().collect()
    } else {
        vec![info]
    };

    for (idx_0, entry) in entries.iter().enumerate() {
        let idx = idx_0 + 1;
        let id = entry
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{post_id}_{idx}"));
        let ext = entry
            .get("ext")
            .and_then(|v| v.as_str())
            .unwrap_or("mp4")
            .to_lowercase();
        let is_img = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "avif" | "gif");
        let media_type = if is_img { "image" } else { "video" };
        let w = entry.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
        let h = entry.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
        let dur = entry.get("duration").and_then(|v| v.as_f64());
        let et_thumb = entry
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| thumb.clone());
        let fsize = entry
            .get("filesize")
            .or_else(|| entry.get("filesize_approx"))
            .and_then(|v| v.as_u64());

        let mut variants = Vec::new();
        if let Some(fmts) = entry.get("formats").and_then(|f| f.as_array()) {
            let mut seen_res = std::collections::HashSet::new();
            for f in fmts.iter().rev() {
                let Some(fid) = f.get("format_id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let fw = f.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
                let fh = f.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
                let fext = f
                    .get("ext")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&ext)
                    .to_lowercase();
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
                if vcodec.is_none() && !is_img {
                    continue;
                }
                let res_lbl = match (fw, fh) {
                    (Some(rw), Some(rh)) => format!("{rw}×{rh} ({})", fext.to_uppercase()),
                    _ => format!("{} ({})", fid, fext.to_uppercase()),
                };
                if !seen_res.insert(res_lbl.clone()) {
                    continue;
                }
                let direct_url = f
                    .get("url")
                    .and_then(|v| v.as_str())
                    .filter(|u| u.starts_with("http"))
                    .map(str::to_string);
                variants.push(SocialMediaVariant {
                    variant_id: format!("yt_{fid}"),
                    label: res_lbl,
                    url: direct_url,
                    format: Some(fext),
                    width: fw,
                    height: fh,
                    bitrate_kbps: f.get("tbr").and_then(|v| v.as_f64()),
                    filesize_bytes: f
                        .get("filesize")
                        .or_else(|| f.get("filesize_approx"))
                        .and_then(|v| v.as_u64()),
                    has_audio: Some(acodec.is_some()),
                    video_codec: vcodec,
                    audio_codec: acodec,
                    is_ytdlp_format: true,
                    ytdlp_format_id: Some(fid.to_string()),
                });
                if variants.len() >= 8 {
                    break;
                }
            }
        }
        let direct_entry_url = entry
            .get("url")
            .and_then(|v| v.as_str())
            .filter(|u| u.starts_with("http"))
            .map(str::to_string);
        if variants.is_empty() {
            variants.push(SocialMediaVariant {
                variant_id: "yt_best".into(),
                label: match (w, h) {
                    (Some(rw), Some(rh)) => format!("{rw}×{rh} ({})", ext.to_uppercase()),
                    _ => format!("Best ({})", ext.to_uppercase()),
                },
                url: direct_entry_url.clone(),
                format: Some(ext.clone()),
                width: w,
                height: h,
                bitrate_kbps: None,
                filesize_bytes: fsize,
                has_audio: None,
                video_codec: None,
                audio_codec: None,
                is_ytdlp_format: true,
                ytdlp_format_id: Some("bestvideo+bestaudio/best".to_string()),
            });
        }

        let norm_fmt = infer_format_from_url_or_mime("", None, if ext == "jpeg" { "jpg" } else { &ext });
        assets.push(SocialMediaAsset {
            index: idx,
            asset_id: id,
            media_type: media_type.to_string(),
            thumbnail_url: et_thumb,
            media_url: direct_entry_url,
            width: w,
            height: h,
            duration_seconds: dur,
            resolution_label: match (w, h) {
                (Some(rw), Some(rh)) => Some(format!("{rw}×{rh}")),
                _ => None,
            },
            filesize_bytes: fsize,
            original_format: norm_fmt.clone(),
            filename_hint: format!("{idx:02}_{media_type}.{norm_fmt}"),
            variants,
            downloadable: true,
            unavailable_reason: None,
        });
    }

    (author, caption, thumb, date, assets)
}

fn default_error_message(kind: SocialErrorKind, platform: SocialPlatform) -> String {
    let pname = platform.display_name();
    match kind {
        SocialErrorKind::LoginRequired => {
            format!("This content requires a platform login. Open {pname} in your browser, sign in with your own account, then retry.")
        }
        SocialErrorKind::PrivateContent => {
            format!("This {pname} content is private. Only authorized followers can access it.")
        }
        SocialErrorKind::AuthorizedFollowerRequired => {
            format!("This {pname} content requires an authorized account to view.")
        }
        SocialErrorKind::DeletedOrNotFound => {
            format!("This {pname} post was deleted or could not be found.")
        }
        SocialErrorKind::RateLimited => {
            format!("{pname} temporarily rate-limited this request (HTTP 429). Wait a moment and retry — login is NOT required.")
        }
        SocialErrorKind::GeoRestricted => {
            format!("This {pname} content is geographically restricted in your region.")
        }
        SocialErrorKind::ChallengeOrAntiBot => {
            format!("{pname} presented an anti-bot or CAPTCHA challenge. IMD will not bypass access checks — open the post in your browser instead.")
        }
        SocialErrorKind::UnsupportedContent => {
            format!("This {pname} URL or content type is not supported.")
        }
        SocialErrorKind::NetworkError => {
            format!("A temporary network error occurred while contacting {pname}. Check your connection and retry.")
        }
        SocialErrorKind::MediaUnavailable => {
            format!("A public preview was found, but original downloadable media could not be retrieved from {pname} through supported public methods.")
        }
        SocialErrorKind::ParserFailure | SocialErrorKind::None => {
            format!("{pname} returned a public page whose media structure could not be parsed cleanly. This is NOT a login requirement — try retrying or updating yt-dlp.")
        }
    }
}
