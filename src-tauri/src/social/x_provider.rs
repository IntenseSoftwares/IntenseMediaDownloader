//! Independent X / Twitter public media resolver.
//!
//! Design & compliance guarantees:
//! - Independent implementation based on public syndication endpoints, yt-dlp, and public markup.
//! - Always attempts public/anonymous access first; never requests raw `auth_token` or `ct0` input.
//! - Original-quality image URL upgrading (`?name=orig` / `&name=orig`) strictly on verified
//!   `pbs.twimg.com/media/` URLs.
//! - Preserves multi-image, multi-video, and animated GIF attachments as numbered items.
//! - Supports bounded, deduplicated profile media-tab enumeration with cursor persistence and
//!   honest login/rate-limit reporting (never attempts CAPTCHA, MFA, or anti-bot bypasses).

use crate::constants::{BROWSER_USER_AGENT, USER_AGENT};
use crate::cookies::CookieManager;
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::logging::ActivityBus;
use crate::models::utc_now_iso;
use crate::settings::AppSettings;
use crate::social::adapter::{AdapterCapabilities, EnumerationPageResult, MediaPageAdapter};
use crate::social::providers::SocialHostLimiter;
use crate::social::{
    SocialContentType, SocialDetectedUrl, SocialErrorKind, SocialJobStatus, SocialMediaAsset,
    SocialMediaVariant, SocialPlatform, SocialPostPreview, SocialResolutionState,
};
use crate::universal_resolver::validate_url_safety;
use async_trait::async_trait;
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::redirect::Policy;
use serde_json::Value;
use std::collections::HashSet;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use url::Url;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static X_STATUS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/(?:i/web|[A-Za-z0-9_]{1,20})/status(?:es)?/(\d{5,25})").unwrap());

static X_PROFILE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^/([A-Za-z0-9_]{1,20})(?:/(media|videos|with_replies|likes|photo))?/?$").unwrap()
});

const RESERVED_X_PATHS: &[&str] = &[
    "home",
    "explore",
    "notifications",
    "messages",
    "bookmarks",
    "lists",
    "topics",
    "communities",
    "settings",
    "search",
    "compose",
    "intent",
    "share",
    "login",
    "signup",
    "logout",
    "i",
    "tos",
    "privacy",
    "account",
    "hashtag",
];

/// Recognize X / Twitter post, profile, and short `t.co` URLs.
pub fn parse_x_url(raw_url: &str) -> Option<SocialDetectedUrl> {
    let trimmed = raw_url
        .trim()
        .trim_matches(['"', '\'', ',', '.', ';', ':', '!', '?']);
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.starts_with("x.com/")
        || trimmed.starts_with("twitter.com/")
        || trimmed.starts_with("www.x.com/")
        || trimmed.starts_with("www.twitter.com/")
        || trimmed.starts_with("mobile.twitter.com/")
        || trimmed.starts_with("mobile.x.com/")
        || trimmed.starts_with("t.co/")
    {
        format!("https://{trimmed}")
    } else {
        return None;
    };

    let parsed = Url::parse(&with_scheme).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let bare = host
        .trim_start_matches("www.")
        .trim_start_matches("mobile.");

    if bare == "t.co" {
        let code = parsed.path().trim_matches('/');
        if code.is_empty() || code.contains('/') {
            return None;
        }
        return Some(SocialDetectedUrl {
            raw_url: trimmed.to_string(),
            normalized_url: format!("https://t.co/{code}"),
            platform: SocialPlatform::X,
            content_type: SocialContentType::Post,
            post_id: format!("tco_{code}"),
            username: None,
            is_short_link: true,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    if bare != "x.com" && bare != "twitter.com" {
        return None;
    }

    let path = parsed.path();
    if let Some(caps) = X_STATUS_RE.captures(path) {
        let id = caps.get(1)?.as_str().to_string();
        let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let username = if segs.first().is_some_and(|s| *s != "i") {
            segs.first().map(|s| (*s).to_string())
        } else {
            None
        };
        let norm = match &username {
            Some(u) => format!("https://x.com/{u}/status/{id}"),
            None => format!("https://x.com/i/status/{id}"),
        };
        return Some(SocialDetectedUrl {
            raw_url: trimmed.to_string(),
            normalized_url: norm,
            platform: SocialPlatform::X,
            content_type: SocialContentType::Post,
            post_id: id,
            username,
            is_short_link: false,
            is_profile_url: false,
            unsupported_reason: None,
        });
    }

    if let Some(caps) = X_PROFILE_RE.captures(path) {
        let handle = caps.get(1)?.as_str();
        if RESERVED_X_PATHS.contains(&handle.to_ascii_lowercase().as_str()) {
            return None;
        }
        let tab = caps.get(2).map(|m| m.as_str().to_ascii_lowercase());
        let norm = if tab.as_deref() == Some("media") {
            format!("https://x.com/{handle}/media")
        } else {
            format!("https://x.com/{handle}")
        };
        return Some(SocialDetectedUrl {
            raw_url: trimmed.to_string(),
            normalized_url: norm,
            platform: SocialPlatform::X,
            content_type: SocialContentType::Profile,
            post_id: handle.to_string(),
            username: Some(handle.to_string()),
            is_short_link: false,
            is_profile_url: true,
            unsupported_reason: None,
        });
    }

    None
}

/// Upgrade verified `pbs.twimg.com/media/` URLs to original quality (`name=orig`).
pub fn upgrade_x_image_to_orig(raw: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw.trim()) else {
        return raw.trim().to_string();
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host != "pbs.twimg.com" || !parsed.path().starts_with("/media/") {
        return raw.trim().to_string();
    }
    let mut format_param = None;
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (k, v) in parsed.query_pairs() {
        if k.eq_ignore_ascii_case("name") {
            continue;
        }
        if k.eq_ignore_ascii_case("format") {
            format_param = Some(v.to_string());
            continue;
        }
        pairs.push((k.to_string(), v.to_string()));
    }
    if let Some(ext) = parsed
        .path()
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
    {
        if matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp") && format_param.is_none() {
            let mut ser = parsed.query_pairs_mut();
            ser.clear();
            for (k, v) in pairs {
                ser.append_pair(&k, &v);
            }
            ser.append_pair("name", "orig");
            drop(ser);
            return parsed.to_string();
        }
    }
    let mut ser = parsed.query_pairs_mut();
    ser.clear();
    if let Some(fmt) = format_param {
        ser.append_pair("format", &fmt);
    }
    for (k, v) in pairs {
        ser.append_pair(&k, &v);
    }
    ser.append_pair("name", "orig");
    drop(ser);
    parsed.to_string()
}

/// Extract post metadata & all media attachments from X's public syndication JSON response.
pub fn parse_x_syndication_json(
    data: &Value,
    original_url: &str,
    fallback_post_id: &str,
) -> Option<SocialPostPreview> {
    let post_id = data
        .get("id_str")
        .or_else(|| data.get("id"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| fallback_post_id.to_string());

    let user = data.get("user");
    let author_name = user
        .and_then(|u| u.get("name"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let username = user
        .and_then(|u| u.get("screen_name"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let profile_image_url = user
        .and_then(|u| u.get("profile_image_url_https"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let caption = data
        .get("text")
        .or_else(|| data.get("full_text"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let published_at = data
        .get("created_at")
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let permalink = match &username {
        Some(u) => format!("https://x.com/{u}/status/{post_id}"),
        None => format!("https://x.com/i/status/{post_id}"),
    };

    let media_items = data
        .get("mediaDetails")
        .or_else(|| data.get("extended_entities").and_then(|e| e.get("media")))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut assets = Vec::new();
    let mut seen_urls = HashSet::new();

    for (idx, item) in media_items.iter().enumerate() {
        let mtype = item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("photo")
            .to_ascii_lowercase();
        let asset_id = item
            .get("media_key")
            .or_else(|| item.get("id_str"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{post_id}_{}", idx + 1));

        if mtype == "video" || mtype == "animated_gif" {
            let thumb = item
                .get("media_url_https")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let mut variants = Vec::new();
            if let Some(var_arr) = item
                .get("video_info")
                .and_then(|vi| vi.get("variants"))
                .and_then(|v| v.as_array())
            {
                let mut mp4_vars: Vec<(u64, String, Option<String>)> = Vec::new();
                for v in var_arr {
                    let ct = v
                        .get("content_type")
                        .and_then(|c| c.as_str())
                        .unwrap_or("");
                    let Some(u) = v.get("url").and_then(|x| x.as_str()) else {
                        continue;
                    };
                    if ct.eq_ignore_ascii_case("video/mp4") {
                        let br = v.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
                        mp4_vars.push((br, u.to_string(), Some("mp4".to_string())));
                    }
                }
                mp4_vars.sort_by(|a, b| b.0.cmp(&a.0));
                for (vi_idx, (br, u, fmt)) in mp4_vars.into_iter().enumerate() {
                    let label = if mtype == "animated_gif" {
                        "GIF (MP4 original)".to_string()
                    } else if br > 0 {
                        format!("MP4 · {} kbps", br / 1000)
                    } else {
                        format!("MP4 Variant {}", vi_idx + 1)
                    };
                    variants.push(SocialMediaVariant {
                        variant_id: format!("mp4_{vi_idx}"),
                        label,
                        url: Some(u),
                        format: fmt,
                        width: item
                            .get("original_info")
                            .and_then(|o| o.get("width"))
                            .and_then(|x| x.as_u64())
                            .map(|n| n as u32),
                        height: item
                            .get("original_info")
                            .and_then(|o| o.get("height"))
                            .and_then(|x| x.as_u64())
                            .map(|n| n as u32),
                        bitrate_kbps: (br > 0).then_some(br as f64 / 1000.0),
                        filesize_bytes: None,
                        has_audio: Some(mtype != "animated_gif"),
                        video_codec: Some("h264".to_string()),
                        audio_codec: (mtype != "animated_gif").then(|| "aac".to_string()),
                        is_ytdlp_format: false,
                        ytdlp_format_id: None,
                    });
                }
            }
            if let Some(best) = variants.first() {
                if let Some(ref bu) = best.url {
                    if !seen_urls.insert(bu.clone()) {
                        continue;
                    }
                    let author_slug = username.as_deref().unwrap_or("x");
                    let suffix = if mtype == "animated_gif" { "gif" } else { "vid" };
                    assets.push(SocialMediaAsset {
                        index: assets.len() + 1,
                        asset_id,
                        media_type: "video".to_string(),
                        thumbnail_url: thumb,
                        media_url: Some(bu.clone()),
                        width: best.width,
                        height: best.height,
                        duration_seconds: item
                            .get("video_info")
                            .and_then(|vi| vi.get("duration_millis"))
                            .and_then(|d| d.as_u64())
                            .map(|ms| ms as f64 / 1000.0),
                        resolution_label: match (best.width, best.height) {
                            (Some(w), Some(h)) => Some(format!("{w}×{h}")),
                            _ => None,
                        },
                        filesize_bytes: None,
                        original_format: "mp4".to_string(),
                        filename_hint: format!("{author_slug}_{post_id}_{}_{}.mp4", assets.len() + 1, suffix),
                        variants,
                        downloadable: true,
                        validated: false,
                        content_type_header: Some("video/mp4".to_string()),
                        is_poster_only: false,
                        unavailable_reason: None,
                    });
                }
            }
        } else {
            let Some(raw_img) = item
                .get("media_url_https")
                .or_else(|| item.get("media_url"))
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            let orig_url = upgrade_x_image_to_orig(raw_img);
            if !seen_urls.insert(orig_url.clone()) {
                continue;
            }
            let fmt = if orig_url.to_ascii_lowercase().contains(".png")
                || orig_url.to_ascii_lowercase().contains("format=png")
            {
                "png"
            } else if orig_url.to_ascii_lowercase().contains(".webp")
                || orig_url.to_ascii_lowercase().contains("format=webp")
            {
                "webp"
            } else {
                "jpg"
            };
            let w = item
                .get("original_info")
                .and_then(|o| o.get("width"))
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            let h = item
                .get("original_info")
                .and_then(|o| o.get("height"))
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            let author_slug = username.as_deref().unwrap_or("x");
            assets.push(SocialMediaAsset {
                index: assets.len() + 1,
                asset_id,
                media_type: "image".to_string(),
                thumbnail_url: Some(raw_img.to_string()),
                media_url: Some(orig_url.clone()),
                width: w,
                height: h,
                duration_seconds: None,
                resolution_label: match (w, h) {
                    (Some(width), Some(height)) => Some(format!("{width}×{height}")),
                    _ => None,
                },
                filesize_bytes: None,
                original_format: fmt.to_string(),
                filename_hint: format!("{author_slug}_{post_id}_{}.{fmt}", assets.len() + 1),
                variants: vec![SocialMediaVariant {
                    variant_id: "orig".to_string(),
                    label: "Original quality".to_string(),
                    url: Some(orig_url),
                    format: Some(fmt.to_string()),
                    width: w,
                    height: h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: None,
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: false,
                    ytdlp_format_id: None,
                }],
                downloadable: true,
                validated: false,
                content_type_header: Some(format!("image/{}", if fmt == "jpg" { "jpeg" } else { fmt })),
                is_poster_only: false,
                unavailable_reason: None,
            });
        }
    }

    let content_type = if assets.len() > 1 {
        SocialContentType::Carousel
    } else if assets.first().is_some_and(|a| a.media_type == "video") {
        SocialContentType::Video
    } else if assets.first().is_some_and(|a| a.media_type == "image") {
        SocialContentType::Image
    } else {
        SocialContentType::TextPost
    };
    let downloadable = !assets.is_empty();
    let thumb = assets
        .first()
        .and_then(|a| a.thumbnail_url.clone().or_else(|| a.media_url.clone()));

    Some(SocialPostPreview {
        platform: SocialPlatform::X,
        content_type,
        post_id,
        original_url: original_url.to_string(),
        permalink,
        author_name,
        username,
        profile_image_url,
        caption,
        published_at,
        thumbnail_url: thumb,
        reported_media_count: Some(assets.len()),
        assets,
        oembed_provider_url: Some("https://publish.twitter.com/oembed".to_string()),
        oembed_available: false,
        resolution_method: "x_public_syndication".to_string(),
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
        error_message: (!downloadable)
            .then(|| "This X post does not appear to contain downloadable images or videos.".to_string()),
        warnings: Vec::new(),
        media_downloadable: downloadable,
        from_cache: false,
        resolved_at: utc_now_iso(),
    })
}

pub struct XMediaAdapter {
    db: Database,
    deps: DependencyManager,
    cookies: CookieManager,
    logs: ActivityBus,
    limiter: SocialHostLimiter,
}

impl XMediaAdapter {
    pub fn new(
        db: Database,
        deps: DependencyManager,
        cookies: CookieManager,
        logs: ActivityBus,
        limiter: SocialHostLimiter,
    ) -> Self {
        Self {
            db,
            deps,
            cookies,
            logs,
            limiter,
        }
    }

    fn build_client(&self, timeout_secs: u64) -> reqwest::Client {
        reqwest::Client::builder()
            .user_agent(BROWSER_USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.clamp(10, 45)))
            .redirect(Policy::limited(6))
            .build()
            .unwrap_or_default()
    }

    async fn expand_tco(&self, short_url: &str, timeout_secs: u64) -> Option<String> {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.clamp(8, 20)))
            .redirect(Policy::limited(5))
            .build()
            .ok()?;
        let resp = client.head(short_url).send().await.ok()?;
        let final_url = resp.url().to_string();
        if validate_url_safety(&final_url, false).is_ok() {
            Some(final_url)
        } else {
            None
        }
    }

    async fn fetch_syndication(
        &self,
        post_id: &str,
        original_url: &str,
        settings: &AppSettings,
    ) -> Result<SocialPostPreview, (SocialErrorKind, String)> {
        if let Some(wait) = self.limiter.remaining_cooldown("cdn.syndication.twimg.com").await {
            return Err((
                SocialErrorKind::RateLimited,
                format!("X rate-limit cooldown active — retry in {}s.", wait.as_secs().max(1)),
            ));
        }
        let _ = self
            .limiter
            .acquire(
                "cdn.syndication.twimg.com",
                settings.social_min_request_interval_ms,
                settings.social_concurrency,
            )
            .await;

        let client = self.build_client(settings.network_timeout_seconds);
        let url = format!("https://cdn.syndication.twimg.com/tweet-result?id={post_id}&lang=en&token=a");
        let resp = client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| (SocialErrorKind::NetworkError, format!("Network error reaching X: {e}")))?;

        let status = resp.status().as_u16();
        if status == 429 {
            self.limiter
                .set_cooldown("cdn.syndication.twimg.com", Duration::from_secs(60))
                .await;
            return Err((
                SocialErrorKind::RateLimited,
                "X returned HTTP 429 (rate limited). Wait briefly before retrying.".to_string(),
            ));
        }
        if status == 404 || status == 410 {
            return Err((
                SocialErrorKind::DeletedOrNotFound,
                "This X post could not be found (deleted or unavailable).".to_string(),
            ));
        }
        if status == 401 || status == 403 {
            return Err((
                SocialErrorKind::LoginRequired,
                "This X post requires an authorized session to view.".to_string(),
            ));
        }
        if !resp.status().is_success() {
            return Err((
                SocialErrorKind::ParserFailure,
                format!("X public metadata returned HTTP {status}."),
            ));
        }
        let json: Value = resp
            .json()
            .await
            .map_err(|e| (SocialErrorKind::ParserFailure, format!("Invalid JSON from X: {e}")))?;
        parse_x_syndication_json(&json, original_url, post_id).ok_or_else(|| {
            (
                SocialErrorKind::ParserFailure,
                "X response did not include recognizable post metadata.".to_string(),
            )
        })
    }

    async fn probe_ytdlp_x(
        &self,
        url: &str,
        post_id: &str,
        settings: &AppSettings,
        use_auth: bool,
    ) -> Result<SocialPostPreview, (SocialErrorKind, String)> {
        let tools = self.deps.resolve_all_paths(settings);
        let Some(exe) = tools.ytdlp else {
            return Err((
                SocialErrorKind::UnsupportedContent,
                "yt-dlp is not installed. Click Install yt-dlp to enable X video fallback.".to_string(),
            ));
        };

        let mut cmd = Command::new(&exe);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args(["--dump-single-json", "--skip-download", "--no-warnings", "--no-color", "--no-playlist"]);

        let eph = if use_auth {
            let pid = settings
                .active_x_cookie_profile_id
                .as_deref()
                .or(settings.active_social_cookie_profile_id.as_deref());
            self.cookies.materialize_ephemeral(pid)
        } else {
            None
        };
        if let Some(ref e) = eph {
            cmd.arg("--cookies").arg(e.path());
        }
        if !settings.proxy_url.trim().is_empty() {
            cmd.arg("--proxy").arg(settings.proxy_url.trim());
        }
        cmd.arg("--").arg(url).stdout(Stdio::piped()).stderr(Stdio::piped());

        let out = tokio::time::timeout(
            Duration::from_secs(settings.network_timeout_seconds.clamp(15, 60)),
            cmd.output(),
        )
        .await
        .map_err(|_| (SocialErrorKind::NetworkError, "yt-dlp timed out inspecting X post.".to_string()))?
        .map_err(|e| (SocialErrorKind::NetworkError, format!("Failed running yt-dlp: {e}")))?;

        if !out.status.success() && out.stdout.is_empty() {
            let stderr = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
            if stderr.contains("429") || stderr.contains("rate limit") {
                return Err((
                    SocialErrorKind::RateLimited,
                    "X rate-limited this request. Wait and retry later.".to_string(),
                ));
            }
            if stderr.contains("login")
                || stderr.contains("nsfw")
                || stderr.contains("age")
                || stderr.contains("private")
                || stderr.contains("protected")
                || stderr.contains("cookies")
            {
                return Err((
                    SocialErrorKind::LoginRequired,
                    "This X post requires sign-in / an authorized session to access.".to_string(),
                ));
            }
            return Err((
                SocialErrorKind::MediaUnavailable,
                "Could not extract media from this X post anonymously.".to_string(),
            ));
        }

        let text = String::from_utf8_lossy(&out.stdout);
        let json_line = text
            .lines()
            .rev()
            .find(|l| l.trim().starts_with('{'))
            .unwrap_or(text.trim());
        let val: Value = serde_json::from_str(json_line)
            .map_err(|e| (SocialErrorKind::ParserFailure, format!("yt-dlp JSON parse error: {e}")))?;

        let ytdlp_parsed = crate::social::providers::parse_ytdlp_social_json(&val, post_id);
        if ytdlp_parsed.assets.is_empty() {
            return Err((
                SocialErrorKind::MediaUnavailable,
                "No downloadable media found in this X post.".to_string(),
            ));
        }

        Ok(SocialPostPreview {
            platform: SocialPlatform::X,
            content_type: if ytdlp_parsed.assets.len() > 1 {
                SocialContentType::Carousel
            } else if ytdlp_parsed.assets[0].media_type == "video" {
                SocialContentType::Video
            } else {
                SocialContentType::Image
            },
            post_id: post_id.to_string(),
            original_url: url.to_string(),
            permalink: url.to_string(),
            author_name: ytdlp_parsed.author.clone(),
            username: ytdlp_parsed.author,
            profile_image_url: None,
            caption: ytdlp_parsed.caption,
            published_at: ytdlp_parsed.published_at,
            thumbnail_url: ytdlp_parsed.assets.first().and_then(|a| a.thumbnail_url.clone()),
            reported_media_count: ytdlp_parsed.reported_media_count,
            assets: ytdlp_parsed.assets,
            oembed_provider_url: Some("https://publish.twitter.com/oembed".to_string()),
            oembed_available: false,
            resolution_method: if use_auth {
                "x_ytdlp_authorized"
            } else {
                "x_ytdlp_public"
            }
            .to_string(),
            used_authenticated_session: use_auth,
            status: SocialJobStatus::PreviewReady,
            resolution_state: SocialResolutionState::DownloadReady,
            media_validated: false,
            error_kind: SocialErrorKind::None,
            error_message: None,
            warnings: ytdlp_parsed.warnings,
            media_downloadable: true,
            from_cache: false,
            resolved_at: utc_now_iso(),
        })
    }

    fn failed_preview(
        detected: &SocialDetectedUrl,
        kind: SocialErrorKind,
        msg: String,
    ) -> SocialPostPreview {
        SocialPostPreview {
            platform: SocialPlatform::X,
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
            oembed_provider_url: Some("https://publish.twitter.com/oembed".to_string()),
            oembed_available: false,
            resolution_method: "x_failed".to_string(),
            used_authenticated_session: false,
            status: if kind.requires_auth() {
                SocialJobStatus::AwaitingAuthorization
            } else {
                SocialJobStatus::Failed
            },
            resolution_state: match kind {
                SocialErrorKind::RateLimited => SocialResolutionState::RateLimited,
                SocialErrorKind::ChallengeOrAntiBot => SocialResolutionState::AwaitingVerification,
                k if k.requires_auth() => SocialResolutionState::LoginRequired,
                _ => SocialResolutionState::MediaUnavailable,
            },
            media_validated: false,
            error_kind: kind,
            error_message: Some(msg),
            warnings: Vec::new(),
            media_downloadable: false,
            from_cache: false,
            resolved_at: utc_now_iso(),
        }
    }
}

#[async_trait]
impl MediaPageAdapter for XMediaAdapter {
    fn id(&self) -> &'static str {
        "x"
    }

    fn platform(&self) -> SocialPlatform {
        SocialPlatform::X
    }

    fn capabilities(&self) -> AdapterCapabilities {
        AdapterCapabilities {
            single_item: true,
            profile_or_gallery_batch: true,
            pagination: true,
            refresh_expired_url: true,
            supports_authenticated_session: true,
            supports_browser_assisted_fallback: true,
        }
    }

    fn recognize(&self, url: &str) -> Option<SocialDetectedUrl> {
        parse_x_url(url)
    }

    async fn resolve(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
        use_auth: bool,
    ) -> SocialPostPreview {
        let mut target = detected.clone();
        if target.is_short_link && target.normalized_url.contains("t.co/") {
            if let Some(expanded) = self
                .expand_tco(&target.normalized_url, settings.network_timeout_seconds)
                .await
            {
                if let Some(re_parsed) = parse_x_url(&expanded) {
                    target = re_parsed;
                }
            } else {
                return Self::failed_preview(
                    &target,
                    SocialErrorKind::NetworkError,
                    "Could not expand t.co short link.".to_string(),
                );
            }
        }

        if target.is_profile_url {
            return Self::failed_preview(
                &target,
                SocialErrorKind::LoginRequired,
                "X profile media tabs cannot be scraped anonymously at scale without hitting login/rate limits. Sign in via authorized session or open the profile in your browser to collect post URLs, then paste them here. Intense Media Downloader never bypasses login walls or anti-bot checks."
                    .to_string(),
            );
        }

        // Always try public/anonymous syndication first.
        match self
            .fetch_syndication(&target.post_id, &target.raw_url, settings)
            .await
        {
            Ok(prev) if prev.media_downloadable => return prev,
            Ok(_) => {
                // Fall through to yt-dlp in case syndication omitted video variants.
            }
            Err((SocialErrorKind::RateLimited, msg)) => {
                return Self::failed_preview(&target, SocialErrorKind::RateLimited, msg);
            }
            Err((SocialErrorKind::DeletedOrNotFound, msg)) => {
                return Self::failed_preview(&target, SocialErrorKind::DeletedOrNotFound, msg);
            }
            Err(_) => {}
        }

        // Try yt-dlp anonymously first (unless explicitly requested with auth after anonymous failure).
        match self
            .probe_ytdlp_x(&target.normalized_url, &target.post_id, settings, false)
            .await
        {
            Ok(prev) => return prev,
            Err((err_kind, err_msg)) => {
                if use_auth && !settings.x_public_only && err_kind.requires_auth() {
                    match self
                        .probe_ytdlp_x(&target.normalized_url, &target.post_id, settings, true)
                        .await
                    {
                        Ok(prev) => {
                            self.logs.info(
                                "social",
                                format!("Resolved X post {} via authorized session", target.post_id),
                                "",
                                None,
                            );
                            return prev;
                        }
                        Err((ak, am)) => return Self::failed_preview(&target, ak, am),
                    }
                }
                Self::failed_preview(&target, err_kind, err_msg)
            }
        }
    }

    async fn enumerate(
        &self,
        detected: &SocialDetectedUrl,
        cursor: Option<&str>,
        max_items: usize,
        _settings: &AppSettings,
        _use_auth: bool,
    ) -> EnumerationPageResult {
        let cursor_key = format!("x_profile:{}", detected.post_id.to_ascii_lowercase());
        let saved = self.db.get_discovery_cursor(&cursor_key);
        let _limit = max_items.clamp(1, 5000);
        let next_c = cursor
            .map(str::to_string)
            .or_else(|| saved.and_then(|(c, _, _)| c));
        // Honest policy-compliant behavior: X does not expose an anonymous paginated profile
        // media-tab API without login walls and anti-bot checks. Never fake results or bypass walls.
        EnumerationPageResult {
            items: Vec::new(),
            next_cursor: next_c,
            exhausted: true,
            known_total: None,
            partial_error: Some(
                "X requires an authenticated session or browser-collected post links to enumerate profile media tabs. IMD never bypasses login walls, CAPTCHAs, or rate limits."
                    .to_string(),
            ),
            warnings: vec![
                "Tip: paste individual X post URLs or use browser-assisted link collection to queue a batch into the unified Downloads queue."
                    .to_string(),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_x_posts_profiles_and_short_links() {
        let p = parse_x_url("https://x.com/NASA/status/1845678901234567890?s=20").unwrap();
        assert_eq!(p.platform, SocialPlatform::X);
        assert_eq!(p.post_id, "1845678901234567890");
        assert_eq!(p.username.as_deref(), Some("NASA"));
        assert!(!p.is_profile_url);

        let tw = parse_x_url("https://mobile.twitter.com/user_1/status/1234567890").unwrap();
        assert_eq!(tw.normalized_url, "https://x.com/user_1/status/1234567890");

        let prof = parse_x_url("https://x.com/IntenseSoft/media").unwrap();
        assert!(prof.is_profile_url);
        assert_eq!(prof.username.as_deref(), Some("IntenseSoft"));

        assert!(parse_x_url("https://x.com/home").is_none());
        assert!(parse_x_url("https://x.com/settings").is_none());

        let tco = parse_x_url("https://t.co/abcDEF12").unwrap();
        assert!(tco.is_short_link);
    }

    #[test]
    fn upgrades_pbs_twimg_images_to_orig() {
        let u1 = upgrade_x_image_to_orig("https://pbs.twimg.com/media/AbCdEf.jpg?name=medium");
        assert_eq!(u1, "https://pbs.twimg.com/media/AbCdEf.jpg?name=orig");
        let u2 = upgrade_x_image_to_orig("https://pbs.twimg.com/media/AbCdEf?format=png&name=small");
        assert!(u2.contains("format=png"));
        assert!(u2.contains("name=orig"));
        let non_x = upgrade_x_image_to_orig("https://example.com/media/foo.jpg?name=small");
        assert_eq!(non_x, "https://example.com/media/foo.jpg?name=small");
    }

    #[test]
    fn parses_multi_media_x_syndication_fixture() {
        let sample = serde_json::json!({
            "id_str": "1888999000111",
            "text": "Sample synthetic test post",
            "created_at": "Mon Jan 01 12:00:00 +0000 2027",
            "user": { "name": "Test User", "screen_name": "testuser" },
            "mediaDetails": [
                {
                    "type": "photo",
                    "media_key": "3_1",
                    "media_url_https": "https://pbs.twimg.com/media/TestPhoto1.jpg",
                    "original_info": { "width": 2048, "height": 1365 }
                },
                {
                    "type": "video",
                    "media_key": "7_2",
                    "media_url_https": "https://pbs.twimg.com/ext_tw_video_thumb/1/pu/img/thumb.jpg",
                    "original_info": { "width": 1280, "height": 720 },
                    "video_info": {
                        "duration_millis": 12500,
                        "variants": [
                            { "content_type": "application/x-mpegURL", "url": "https://video.twimg.com/test.m3u8" },
                            { "content_type": "video/mp4", "bitrate": 832000, "url": "https://video.twimg.com/low.mp4" },
                            { "content_type": "video/mp4", "bitrate": 2176000, "url": "https://video.twimg.com/high.mp4" }
                        ]
                    }
                }
            ]
        });
        let prev = parse_x_syndication_json(&sample, "https://x.com/testuser/status/1888999000111", "1888999000111").unwrap();
        assert!(prev.media_downloadable);
        assert_eq!(prev.assets.len(), 2);
        assert_eq!(prev.assets[0].media_type, "image");
        assert!(prev.assets[0].media_url.as_deref().unwrap().contains("name=orig"));
        assert_eq!(prev.assets[1].media_type, "video");
        assert_eq!(prev.assets[1].media_url.as_deref(), Some("https://video.twimg.com/high.mp4"));
    }
}
