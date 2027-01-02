//! Independent X / Twitter media resolver and bounded account enumerator.
//!
//! Design & compliance guarantees:
//! - Clean-room independent Rust implementation using the existing `reqwest`, `serde_json`, and
//!   `yt-dlp` stack (no Selenium/ChromeDriver requirement; no GPL code copied).
//! - Zero hardcoded user tokens, cookies, bearer tokens, or GraphQL query IDs committed to source.
//!   When a user imports their own authorized X cookie profile, runtime discovery resolves active
//!   web client metadata in memory only (never logged, never persisted).
//! - Always attempts public/anonymous access first when permitted; rotates across enabled,
//!   domain-scoped X cookie profiles ONLY on confirmed session expiry/rejection (never on HTTP 429,
//!   CAPTCHAs, MFA, verification challenges, network outages, or generic 403s).
//! - Strictly filters profile avatars, banners, emojis, and UI chrome out of downloadable assets.
//! - Original-quality image URL upgrading (`name=orig`) strictly on verified `pbs.twimg.com/media/`.
//! - Never persists expiring signed media CDN URLs or raw cookie values in SQLite or logs.
//! - Never sends X session cookies to `pbs.twimg.com` or `video.twimg.com` media CDNs.

use crate::constants::{BROWSER_USER_AGENT, USER_AGENT};
use crate::cookies::{should_rotate_cookie_profile, CookieManager};
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::logging::{redact_secrets, ActivityBus};
use crate::models::{utc_now_iso, CookieProfile};
use crate::settings::AppSettings;
use crate::social::adapter::{
    AdapterCapabilities, EnumerationPageResult, MediaPageAdapter, ProfileAttemptSummary,
};
use crate::social::providers::{parse_retry_after_secs, SocialHostLimiter};
use crate::social::{
    SocialContentType, SocialDetectedUrl, SocialErrorKind, SocialJobStatus, SocialMediaAsset,
    SocialMediaVariant, SocialPlatform, SocialPostPreview, SocialResolutionState,
};
use crate::universal_resolver::validate_url_safety;
use async_trait::async_trait;
use once_cell::sync::Lazy;
use regex::Regex;
use reqwest::header::{AUTHORIZATION, COOKIE, RETRY_AFTER};
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use url::Url;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MAX_JS_BUNDLE_BYTES: usize = 12 * 1024 * 1024;
const MAX_HTML_BYTES: usize = 6 * 1024 * 1024;
const MAX_ENUM_PAGES_HARD_CAP: usize = 200;

static X_STATUS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^/(?:i/web|[A-Za-z0-9_]{1,20})/status(?:es)?/(\d{5,25})").unwrap());

static X_PROFILE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^/([A-Za-z0-9_]{1,20})(?:/(media|videos|with_replies|likes|photo))?/?$").unwrap()
});

static MAIN_JS_URL_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r#"https://abs\.twimg\.com/responsive-web/client-web(?:-[A-Za-z0-9]+)?/main\.[A-Za-z0-9]+\.js"#).unwrap()
});

static GQL_OP_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"queryId:"([A-Za-z0-9_-]{10,48})",operationName:"(UserByScreenName|UserMedia|UserTweets|UserTweetsAndReplies)""#,
    )
    .unwrap()
});

static WEB_CLIENT_TOKEN_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"AAAAAAAAAAAAAAAAAAAAA[A-Za-z0-9%+/=_-]{40,140}"#).unwrap());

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum XDiscoveryMode {
    #[default]
    AllPostsAndReposts,
    MediaTabOnly,
    SinglePost,
}

impl XDiscoveryMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::AllPostsAndReposts => "all_posts_and_reposts",
            Self::MediaTabOnly => "media_tab_only",
            Self::SinglePost => "single_post",
        }
    }

    pub fn from_input(raw: Option<&str>, normalized_url: &str, is_profile: bool) -> Self {
        if !is_profile {
            return Self::SinglePost;
        }
        match raw.unwrap_or("").trim().to_ascii_lowercase().as_str() {
            "media_tab_only" | "media" => Self::MediaTabOnly,
            "all_posts_and_reposts" | "timeline" | "all" => Self::AllPostsAndReposts,
            "single_post" => Self::SinglePost,
            _ => {
                if normalized_url.to_ascii_lowercase().ends_with("/media") {
                    Self::MediaTabOnly
                } else {
                    Self::AllPostsAndReposts
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum XMediaFilter {
    #[default]
    All,
    Images,
    Videos,
    Gifs,
}

impl XMediaFilter {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Images => "images",
            Self::Videos => "videos",
            Self::Gifs => "gifs",
        }
    }

    pub fn from_str_opt(raw: Option<&str>) -> Self {
        match raw.unwrap_or("all").trim().to_ascii_lowercase().as_str() {
            "images" | "image" | "photos" => Self::Images,
            "videos" | "video" => Self::Videos,
            "gifs" | "gif" => Self::Gifs,
            _ => Self::All,
        }
    }

    pub fn matches_kind(&self, kind: &str) -> bool {
        match self {
            Self::All => true,
            Self::Images => kind == "image",
            Self::Videos => kind == "video",
            Self::Gifs => kind == "gif",
        }
    }
}

#[derive(Clone, Default)]
pub struct XEnumerateOptions {
    pub mode: XDiscoveryMode,
    pub media_filter: XMediaFilter,
    pub include_replies: bool,
    pub include_quotes: bool,
    pub max_items: usize,
    pub resume_from_saved: bool,
    pub cursor_override: Option<String>,
    pub cancel_flag: Option<Arc<AtomicBool>>,
    pub progress_cb: Option<Arc<dyn Fn(XDiscoveryProgress) + Send + Sync>>,
}

impl std::fmt::Debug for XEnumerateOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("XEnumerateOptions")
            .field("mode", &self.mode)
            .field("media_filter", &self.media_filter)
            .field("include_replies", &self.include_replies)
            .field("include_quotes", &self.include_quotes)
            .field("max_items", &self.max_items)
            .field("resume_from_saved", &self.resume_from_saved)
            .field("cursor_override", &self.cursor_override.as_deref())
            .field("has_cancel_flag", &self.cancel_flag.is_some())
            .field("has_progress_cb", &self.progress_cb.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XDiscoveryProgress {
    pub handle: String,
    pub mode: String,
    pub phase: String,
    pub pages_fetched: usize,
    pub posts_scanned: usize,
    pub items_discovered: usize,
    pub skipped_count: usize,
    pub message: String,
}

#[derive(Debug, Clone)]
struct RuntimeXClientMeta {
    client_auth_header: String,
    op_user_by_screen_name: String,
    op_user_media: Option<String>,
    op_user_tweets: Option<String>,
    op_user_tweets_and_replies: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedXTimelinePage {
    pub posts: Vec<SocialPostPreview>,
    pub next_cursor: Option<String>,
    pub posts_scanned: usize,
    pub skipped_count: usize,
    pub warnings: Vec<String>,
    pub error: Option<(SocialErrorKind, Option<u16>, String)>,
}

/// Returns true for profile avatars, banners, emojis, verification badges, and X UI chrome.
/// Never include these as downloadable post media unless explicitly requested by a separate avatar action.
pub fn is_x_avatar_or_chrome_url(raw: &str) -> bool {
    let low = raw.trim().to_ascii_lowercase();
    if low.is_empty() {
        return true;
    }
    if let Ok(u) = Url::parse(&low) {
        let host = u.host_str().unwrap_or("");
        let path = u.path();
        if host == "abs.twimg.com" || host.ends_with(".abs.twimg.com") {
            return true;
        }
        if path.contains("/profile_images/")
            || path.contains("/profile_banners/")
            || path.contains("/default_profile_images/")
            || path.contains("/sticky/default_profile_images/")
            || path.contains("/profile_image")
            || path.contains("/hashflags/")
            || path.contains("/twemoji/")
            || path.contains("/emoji/")
            || path.contains("favicon")
            || path.contains("/verified")
            || path.contains("verification_badge")
        {
            return true;
        }
        if path.ends_with(".svg") || path.ends_with(".ico") {
            return true;
        }
    }
    low.contains("/profile_images/")
        || low.contains("/profile_banners/")
        || low.contains("/default_profile_images/")
        || low.contains("abs.twimg.com/")
}

/// Recognize X / Twitter post, profile, `/media`, and short `t.co` URLs.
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
        let norm = match tab.as_deref() {
            Some("media") => format!("https://x.com/{handle}/media"),
            Some("with_replies") => format!("https://x.com/{handle}/with_replies"),
            Some("videos") => format!("https://x.com/{handle}/media"),
            _ => format!("https://x.com/{handle}"),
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

/// Canonical media identity stripping transient `?name=` size selectors while keeping distinct attachments separate.
fn canonical_media_identity(url: &str) -> String {
    let Ok(mut u) = Url::parse(url.trim()) else {
        return url.trim().to_string();
    };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let kept: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("name") && !k.eq_ignore_ascii_case("tag"))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    if host == "pbs.twimg.com" {
        u.set_query(None);
        if !kept.is_empty() {
            let mut ser = u.query_pairs_mut();
            for (k, v) in kept {
                ser.append_pair(&k, &v);
            }
        }
    }
    u.to_string()
}

/// Builds a safe, opaque discovery cursor key using random profile ID (never raw cookies or token hashes).
pub fn build_x_cursor_key(
    handle: &str,
    mode: XDiscoveryMode,
    include_replies: bool,
    filter: XMediaFilter,
    opaque_profile_id: Option<&str>,
) -> String {
    let pid = opaque_profile_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('=') && !s.contains(';'))
        .unwrap_or("anon");
    format!(
        "x_profile:{}:{}:{}:{}:{}",
        handle.trim().to_ascii_lowercase(),
        mode.as_str(),
        if include_replies {
            "replies"
        } else {
            "noreplies"
        },
        filter.as_str(),
        pid
    )
}

struct TweetMediaCtx<'a> {
    post_id: &'a str,
    author_handle: Option<&'a str>,
    published_at: Option<&'a str>,
    permalink: &'a str,
    source_relation: &'a str,
    media_filter: XMediaFilter,
}

fn extract_media_items_from_tweet(
    media_items: &[Value],
    ctx: &TweetMediaCtx<'_>,
    seen_identities: &mut HashSet<String>,
) -> Vec<SocialMediaAsset> {
    let post_id = ctx.post_id;
    let author_handle = ctx.author_handle;
    let published_at = ctx.published_at;
    let permalink = ctx.permalink;
    let source_relation = ctx.source_relation;
    let media_filter = ctx.media_filter;
    let mut assets = Vec::new();
    let author_slug = author_handle.unwrap_or("x");

    for (idx, item) in media_items.iter().enumerate() {
        let mtype = item
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("photo")
            .to_ascii_lowercase();
        let media_key = item
            .get("media_key")
            .or_else(|| item.get("id_str"))
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .unwrap_or_else(|| format!("{post_id}_{}", idx + 1));

        let dedup_key = format!("x:{post_id}:{media_key}");

        if mtype == "video" || mtype == "animated_gif" {
            let media_kind = if mtype == "animated_gif" {
                "gif"
            } else {
                "video"
            };
            if !media_filter.matches_kind(media_kind) {
                continue;
            }
            let thumb = item
                .get("media_url_https")
                .or_else(|| item.get("media_url"))
                .and_then(|v| v.as_str())
                .filter(|u| !is_x_avatar_or_chrome_url(u))
                .map(str::to_string);
            let mut variants = Vec::new();
            let orig_w = item
                .get("original_info")
                .and_then(|o| o.get("width"))
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            let orig_h = item
                .get("original_info")
                .and_then(|o| o.get("height"))
                .and_then(|x| x.as_u64())
                .map(|n| n as u32);
            if let Some(var_arr) = item
                .get("video_info")
                .and_then(|vi| vi.get("variants"))
                .and_then(|v| v.as_array())
            {
                let mut mp4_vars: Vec<(u64, String, Option<String>)> = Vec::new();
                for v in var_arr {
                    let ct = v.get("content_type").and_then(|c| c.as_str()).unwrap_or("");
                    let Some(u) = v.get("url").and_then(|x| x.as_str()) else {
                        continue;
                    };
                    if is_x_avatar_or_chrome_url(u) {
                        continue;
                    }
                    if ct.eq_ignore_ascii_case("video/mp4") {
                        let br = v.get("bitrate").and_then(|b| b.as_u64()).unwrap_or(0);
                        mp4_vars.push((br, u.to_string(), Some("mp4".to_string())));
                    }
                }
                mp4_vars.sort_by_key(|a| std::cmp::Reverse(a.0));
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
                        width: orig_w,
                        height: orig_h,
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
                    let url_id = canonical_media_identity(bu);
                    if !seen_identities.insert(dedup_key.clone()) || !seen_identities.insert(url_id)
                    {
                        continue;
                    }
                    let suffix = if mtype == "animated_gif" {
                        "gif"
                    } else {
                        "vid"
                    };
                    let next_idx = assets.len() + 1;
                    assets.push(SocialMediaAsset {
                        index: next_idx,
                        asset_id: media_key,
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
                        filename_hint: format!("{author_slug}_{post_id}_{next_idx}_{suffix}.mp4"),
                        variants,
                        downloadable: true,
                        validated: false,
                        content_type_header: Some("video/mp4".to_string()),
                        is_poster_only: false,
                        unavailable_reason: None,
                        media_kind: Some(media_kind.to_string()),
                        source_relation: Some(source_relation.to_string()),
                        status_id: Some(post_id.to_string()),
                        post_permalink: Some(permalink.to_string()),
                        author_handle: author_handle.map(str::to_string),
                        published_at: published_at.map(str::to_string),
                    });
                }
            }
        } else {
            if !media_filter.matches_kind("image") {
                continue;
            }
            let Some(raw_img) = item
                .get("media_url_https")
                .or_else(|| item.get("media_url"))
                .and_then(|v| v.as_str())
            else {
                continue;
            };
            if is_x_avatar_or_chrome_url(raw_img) {
                continue;
            }
            let orig_url = upgrade_x_image_to_orig(raw_img);
            let url_id = canonical_media_identity(&orig_url);
            if !seen_identities.insert(dedup_key.clone()) || !seen_identities.insert(url_id) {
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
            let next_idx = assets.len() + 1;
            assets.push(SocialMediaAsset {
                index: next_idx,
                asset_id: media_key,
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
                filename_hint: format!("{author_slug}_{post_id}_{next_idx}.{fmt}"),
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
                content_type_header: Some(format!(
                    "image/{}",
                    if fmt == "jpg" { "jpeg" } else { fmt }
                )),
                is_poster_only: false,
                unavailable_reason: None,
                media_kind: Some("image".to_string()),
                source_relation: Some(source_relation.to_string()),
                status_id: Some(post_id.to_string()),
                post_permalink: Some(permalink.to_string()),
                author_handle: author_handle.map(str::to_string),
                published_at: published_at.map(str::to_string),
            });
        }
    }
    assets
}

fn unwrap_tweet_node(mut node: &Value) -> Option<&Value> {
    for _ in 0..4 {
        let ty = node
            .get("__typename")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if ty == "TweetTombstone" || ty == "TweetUnavailable" {
            return None;
        }
        if ty == "TweetWithVisibilityResults" {
            if let Some(inner) = node.get("tweet") {
                node = inner;
                continue;
            }
            return None;
        }
        if let Some(inner) = node.get("result") {
            node = inner;
            continue;
        }
        break;
    }
    if node.get("legacy").is_some() || node.get("id_str").is_some() || node.get("rest_id").is_some()
    {
        Some(node)
    } else {
        None
    }
}

fn tweet_user_info(node: &Value) -> (Option<String>, Option<String>, Option<String>) {
    let legacy_user = node.get("user");
    let gql_user = node
        .get("core")
        .and_then(|c| c.get("user_results"))
        .and_then(|u| u.get("result"));
    let u_legacy = gql_user.and_then(|u| u.get("legacy")).or(legacy_user);
    let name = u_legacy
        .and_then(|u| u.get("name"))
        .or_else(|| {
            gql_user
                .and_then(|u| u.get("core"))
                .and_then(|c| c.get("name"))
        })
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let screen_name = u_legacy
        .and_then(|u| u.get("screen_name"))
        .or_else(|| {
            gql_user
                .and_then(|u| u.get("core"))
                .and_then(|c| c.get("screen_name"))
        })
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let avatar = u_legacy
        .and_then(|u| u.get("profile_image_url_https"))
        .or_else(|| {
            gql_user
                .and_then(|u| u.get("avatar"))
                .and_then(|a| a.get("image_url"))
        })
        .and_then(|v| v.as_str())
        .map(str::to_string);
    (name, screen_name, avatar)
}

fn tweet_media_array(node: &Value) -> Vec<Value> {
    if let Some(arr) = node.get("mediaDetails").and_then(|v| v.as_array()) {
        return arr.clone();
    }
    if let Some(arr) = node
        .get("extended_entities")
        .and_then(|e| e.get("media"))
        .and_then(|v| v.as_array())
    {
        return arr.clone();
    }
    if let Some(arr) = node
        .get("legacy")
        .and_then(|l| l.get("extended_entities"))
        .and_then(|e| e.get("media"))
        .and_then(|v| v.as_array())
    {
        return arr.clone();
    }
    Vec::new()
}

fn tweet_id_of(node: &Value, fallback: &str) -> String {
    node.get("rest_id")
        .or_else(|| node.get("id_str"))
        .or_else(|| node.get("legacy").and_then(|l| l.get("id_str")))
        .or_else(|| node.get("id"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| fallback.to_string())
}

struct TweetParseCtx<'a> {
    original_url: &'a str,
    fallback_post_id: &'a str,
    include_quotes: bool,
    media_filter: XMediaFilter,
    resolution_method: &'a str,
    used_auth: bool,
    force_relation: Option<&'a str>,
}

fn parse_single_tweet_node(
    raw_node: &Value,
    ctx: &TweetParseCtx<'_>,
    seen_identities: &mut HashSet<String>,
) -> Option<SocialPostPreview> {
    let original_url = ctx.original_url;
    let fallback_post_id = ctx.fallback_post_id;
    let include_quotes = ctx.include_quotes;
    let media_filter = ctx.media_filter;
    let resolution_method = ctx.resolution_method;
    let used_auth = ctx.used_auth;
    let force_relation = ctx.force_relation;
    let node = unwrap_tweet_node(raw_node)?;
    let legacy = node.get("legacy").unwrap_or(node);

    // Detect repost wrapper and inspect the embedded original tweet.
    if let Some(rt_raw) = legacy
        .get("retweeted_status_result")
        .or_else(|| node.get("retweeted_status"))
    {
        if let Some(rt_node) = unwrap_tweet_node(rt_raw) {
            let rt_ctx = TweetParseCtx {
                original_url,
                fallback_post_id,
                include_quotes,
                media_filter,
                resolution_method,
                used_auth,
                force_relation: Some("repost"),
            };
            return parse_single_tweet_node(rt_node, &rt_ctx, seen_identities);
        }
        return None;
    }

    let post_id = tweet_id_of(node, fallback_post_id);
    let (author_name, username, profile_image_url) = tweet_user_info(node);
    let caption = legacy
        .get("full_text")
        .or_else(|| legacy.get("text"))
        .or_else(|| node.get("text"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let published_at = legacy
        .get("created_at")
        .or_else(|| node.get("created_at"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let is_reply = legacy
        .get("in_reply_to_status_id_str")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.is_empty());
    let has_quote = node
        .get("quoted_status_result")
        .or_else(|| node.get("quoted_tweet"))
        .is_some();

    let relation = force_relation.unwrap_or(if is_reply {
        "reply"
    } else if has_quote {
        "quote"
    } else {
        "original"
    });

    let permalink = match &username {
        Some(u) => format!("https://x.com/{u}/status/{post_id}"),
        None => format!("https://x.com/i/status/{post_id}"),
    };

    let own_media = tweet_media_array(node);
    let own_ctx = TweetMediaCtx {
        post_id: &post_id,
        author_handle: username.as_deref(),
        published_at: published_at.as_deref(),
        permalink: &permalink,
        source_relation: relation,
        media_filter,
    };
    let mut assets = extract_media_items_from_tweet(&own_media, &own_ctx, seen_identities);

    // For quote posts, inspect the quoted post's attachments too without double-counting identical media.
    if include_quotes {
        if let Some(qt_raw) = node
            .get("quoted_status_result")
            .or_else(|| node.get("quoted_tweet"))
        {
            if let Some(qt_node) = unwrap_tweet_node(qt_raw) {
                let qt_id = tweet_id_of(qt_node, &format!("{post_id}_q"));
                let (_, qt_user, _) = tweet_user_info(qt_node);
                let qt_legacy = qt_node.get("legacy").unwrap_or(qt_node);
                let qt_pub = qt_legacy
                    .get("created_at")
                    .or_else(|| qt_node.get("created_at"))
                    .and_then(|v| v.as_str());
                let qt_perm = match &qt_user {
                    Some(u) => format!("https://x.com/{u}/status/{qt_id}"),
                    None => format!("https://x.com/i/status/{qt_id}"),
                };
                let qt_media = tweet_media_array(qt_node);
                let qt_ctx = TweetMediaCtx {
                    post_id: &qt_id,
                    author_handle: qt_user.as_deref(),
                    published_at: qt_pub,
                    permalink: &qt_perm,
                    source_relation: "quote",
                    media_filter,
                };
                let mut qt_assets =
                    extract_media_items_from_tweet(&qt_media, &qt_ctx, seen_identities);
                let base_idx = assets.len();
                for (i, a) in qt_assets.iter_mut().enumerate() {
                    a.index = base_idx + i + 1;
                }
                assets.extend(qt_assets);
            }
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
        original_url: if original_url.is_empty() {
            permalink.clone()
        } else {
            original_url.to_string()
        },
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
        resolution_method: resolution_method.to_string(),
        used_authenticated_session: used_auth,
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
            "This X post does not appear to contain downloadable images, videos, or GIFs."
                .to_string()
        }),
        warnings: Vec::new(),
        media_downloadable: downloadable,
        from_cache: false,
        resolved_at: utc_now_iso(),
    })
}

/// Extract post metadata & all media attachments from X's public syndication JSON response.
pub fn parse_x_syndication_json(
    data: &Value,
    original_url: &str,
    fallback_post_id: &str,
) -> Option<SocialPostPreview> {
    let mut seen = HashSet::new();
    let ctx = TweetParseCtx {
        original_url,
        fallback_post_id,
        include_quotes: true,
        media_filter: XMediaFilter::All,
        resolution_method: "x_public_syndication",
        used_auth: false,
        force_relation: None,
    };
    parse_single_tweet_node(data, &ctx, &mut seen)
}

/// Inspect GraphQL JSON `errors` array and map known X error codes truthfully.
pub fn classify_x_graphql_errors(data: &Value) -> Option<(SocialErrorKind, Option<u16>, String)> {
    let errs = data.get("errors")?.as_array()?;
    if errs.is_empty() {
        return None;
    }
    for err in errs {
        let code = err.get("code").and_then(|v| v.as_u64()).unwrap_or(0);
        let msg = redact_secrets(
            err.get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Unknown X API error"),
        );
        match code {
            88 => {
                return Some((
                    SocialErrorKind::RateLimited,
                    Some(429),
                    "X rate limit reached (code 88). Wait for the cooldown before retrying."
                        .to_string(),
                ));
            }
            32 | 89 | 215 | 239 => {
                return Some((
                    SocialErrorKind::LoginRequired,
                    Some(401),
                    format!("X rejected this session as invalid or expired (code {code})."),
                ));
            }
            326 | 349 => {
                return Some((
                    SocialErrorKind::ChallengeOrAntiBot,
                    Some(403),
                    "X requires account verification in your browser (code 326). Complete verification and retry.".to_string(),
                ));
            }
            50 | 63 => {
                return Some((
                    SocialErrorKind::DeletedOrNotFound,
                    Some(404),
                    format!("X account or post is unavailable (code {code}): {msg}"),
                ));
            }
            _ => {}
        }
    }
    // If `data` is completely missing or null alongside errors, surface the sanitized first error.
    let has_data = data.get("data").is_some_and(|d| !d.is_null());
    if !has_data {
        let first_msg = errs[0]
            .get("message")
            .and_then(|v| v.as_str())
            .map(redact_secrets)
            .unwrap_or_else(|| "X returned an error response.".to_string());
        return Some((SocialErrorKind::ParserFailure, None, first_msg));
    }
    None
}

type XUserLookupResult =
    Result<(String, Option<String>, bool), (SocialErrorKind, Option<u16>, String)>;

/// Parses `UserByScreenName` GraphQL response into `(rest_id, screen_name, protected)`.
pub fn parse_x_user_by_screen_name_json(val: &Value) -> XUserLookupResult {
    if let Some(err) = classify_x_graphql_errors(val) {
        if val.pointer("/data/user/result").is_none() {
            return Err(err);
        }
    }
    let Some(result) = val.pointer("/data/user/result") else {
        return Err((
            SocialErrorKind::DeletedOrNotFound,
            Some(404),
            "Could not find this X account.".to_string(),
        ));
    };
    let ty = result
        .get("__typename")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if ty == "UserUnavailable" {
        let reason = result
            .get("reason")
            .or_else(|| result.get("message"))
            .and_then(|v| v.as_str())
            .unwrap_or("Account is unavailable or suspended.");
        return Err((
            SocialErrorKind::DeletedOrNotFound,
            Some(404),
            format!("X account unavailable: {}", redact_secrets(reason)),
        ));
    }
    let rest_id = result
        .get("rest_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            (
                SocialErrorKind::ParserFailure,
                None,
                "X account metadata did not include a user ID.".to_string(),
            )
        })?
        .to_string();
    let legacy = result.get("legacy");
    let screen_name = legacy
        .and_then(|l| l.get("screen_name"))
        .or_else(|| result.get("core").and_then(|c| c.get("screen_name")))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let protected = legacy
        .and_then(|l| l.get("protected"))
        .or_else(|| result.get("privacy").and_then(|p| p.get("protected")))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    Ok((rest_id, screen_name, protected))
}

fn collect_tweet_items_from_entry(
    entry: &Value,
    out_tweets: &mut Vec<Value>,
    next_cursor: &mut Option<String>,
) {
    let entry_id = entry.get("entryId").and_then(|v| v.as_str()).unwrap_or("");
    let content = entry.get("content").unwrap_or(entry);
    let ctype = content
        .get("entryType")
        .or_else(|| content.get("__typename"))
        .and_then(|v| v.as_str())
        .unwrap_or("");

    // Bottom pagination cursor
    if ctype == "TimelineTimelineCursor" || entry_id.starts_with("cursor-bottom-") {
        let cur_type = content
            .get("cursorType")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if cur_type.eq_ignore_ascii_case("bottom") || entry_id.starts_with("cursor-bottom-") {
            if let Some(val) = content
                .get("value")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                *next_cursor = Some(val.to_string());
            }
        }
        return;
    }

    // Single tweet item
    if let Some(tr) = content
        .get("itemContent")
        .and_then(|ic| ic.get("tweet_results"))
    {
        out_tweets.push(tr.clone());
        return;
    }
    if let Some(tr) = content.get("tweet_results") {
        out_tweets.push(tr.clone());
        return;
    }

    // Grid / conversation module items (`profile_grid` / `MediaGrid` / `TimelineTimelineModule`)
    if let Some(items) = content.get("items").and_then(|v| v.as_array()) {
        for sub in items {
            let item = sub.get("item").unwrap_or(sub);
            if let Some(tr) = item
                .get("itemContent")
                .and_then(|ic| ic.get("tweet_results"))
            {
                out_tweets.push(tr.clone());
            }
        }
    }
}

pub struct XTimelineParseOpts<'a> {
    pub mode: XDiscoveryMode,
    pub include_replies: bool,
    pub include_quotes: bool,
    pub media_filter: XMediaFilter,
    pub resolution_method: &'a str,
    pub used_auth: bool,
}

/// Parses an X GraphQL timeline page (`UserMedia`, `UserTweets`, or `UserTweetsAndReplies`).
/// Preserves chronological page order, filters out avatars/banners/UI chrome, skips deleted/protected
/// entries cleanly, deduplicates by canonical media identity, and extracts the `Bottom` cursor.
pub fn parse_x_timeline_page_json(
    val: &Value,
    opts: &XTimelineParseOpts<'_>,
    seen_identities: &mut HashSet<String>,
) -> ParsedXTimelinePage {
    let mode = opts.mode;
    let include_replies = opts.include_replies;
    let include_quotes = opts.include_quotes;
    let media_filter = opts.media_filter;
    let resolution_method = opts.resolution_method;
    let used_auth = opts.used_auth;
    let api_err = classify_x_graphql_errors(val);
    let instructions = val
        .pointer("/data/user/result/timeline/timeline/instructions")
        .or_else(|| val.pointer("/data/user/result/timeline_v2/timeline/instructions"))
        .and_then(|v| v.as_array());

    let Some(instructions) = instructions else {
        let err = api_err.unwrap_or_else(|| {
            (
                SocialErrorKind::ParserFailure,
                None,
                "X timeline response did not contain recognizable timeline instructions."
                    .to_string(),
            )
        });
        return ParsedXTimelinePage {
            posts: Vec::new(),
            next_cursor: None,
            posts_scanned: 0,
            skipped_count: 0,
            warnings: Vec::new(),
            error: Some(err),
        };
    };

    let mut raw_tweets = Vec::new();
    let mut next_cursor = None;

    for inst in instructions {
        let itype = inst.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(entries) = inst.get("entries").and_then(|v| v.as_array()) {
            for e in entries {
                collect_tweet_items_from_entry(e, &mut raw_tweets, &mut next_cursor);
            }
        } else if itype == "TimelineAddToModule" {
            if let Some(items) = inst.get("moduleItems").and_then(|v| v.as_array()) {
                for sub in items {
                    let item = sub.get("item").unwrap_or(sub);
                    if let Some(tr) = item
                        .get("itemContent")
                        .and_then(|ic| ic.get("tweet_results"))
                    {
                        raw_tweets.push(tr.clone());
                    }
                }
            }
        }
    }

    let mut posts = Vec::new();
    let mut skipped_count = 0usize;
    let mut warnings = Vec::new();
    let posts_scanned = raw_tweets.len();

    for raw_tr in raw_tweets {
        let Some(node) = unwrap_tweet_node(&raw_tr) else {
            skipped_count += 1;
            continue;
        };
        let legacy = node.get("legacy").unwrap_or(node);
        let is_reply = legacy
            .get("in_reply_to_status_id_str")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.is_empty());
        if mode == XDiscoveryMode::AllPostsAndReposts && is_reply && !include_replies {
            continue;
        }
        let pid = tweet_id_of(node, "unknown");
        if pid == "unknown" {
            skipped_count += 1;
            continue;
        }
        let tctx = TweetParseCtx {
            original_url: "",
            fallback_post_id: &pid,
            include_quotes,
            media_filter,
            resolution_method,
            used_auth,
            force_relation: None,
        };
        if let Some(prev) = parse_single_tweet_node(node, &tctx, seen_identities) {
            if prev.media_downloadable && !prev.assets.is_empty() {
                posts.push(prev);
            }
        } else {
            skipped_count += 1;
        }
    }

    if skipped_count > 0 {
        warnings.push(format!(
            "Skipped {skipped_count} deleted, protected, or unavailable X post(s) while continuing enumeration."
        ));
    }

    let error = api_err.filter(|_| posts.is_empty() && next_cursor.is_none());
    ParsedXTimelinePage {
        posts,
        next_cursor,
        posts_scanned,
        skipped_count,
        warnings,
        error,
    }
}

fn default_user_features_json() -> String {
    serde_json::json!({
        "rweb_tipjar_consumption_enabled": true,
        "responsive_web_graphql_exclude_directive_enabled": true,
        "verified_phone_label_enabled": false,
        "creator_subscriptions_tweet_preview_api_enabled": true,
        "responsive_web_graphql_timeline_navigation_enabled": true,
        "responsive_web_graphql_skip_user_profile_image_extensions_enabled": false,
        "communities_web_enable_tweet_community_results_fetch": true,
        "c9s_tweet_anatomy_moderator_badge_enabled": true,
        "articles_preview_enabled": true,
        "responsive_web_edit_tweet_api_enabled": true,
        "graphql_is_translatable_rweb_tweet_is_translatable_enabled": true,
        "view_counts_everywhere_api_enabled": true,
        "longform_notetweets_consumption_enabled": true,
        "responsive_web_twitter_article_tweet_consumption_enabled": true,
        "tweet_awards_web_tipping_enabled": false,
        "creator_subscriptions_quote_tweet_preview_enabled": false,
        "freedom_of_speech_not_reach_fetch_enabled": true,
        "standardized_nudges_misinfo": true,
        "tweet_with_visibility_results_prefer_gql_limited_actions_policy_enabled": true,
        "rweb_video_timestamps_enabled": true,
        "longform_notetweets_rich_text_read_enabled": true,
        "longform_notetweets_inline_media_enabled": true,
        "responsive_web_enhance_cards_enabled": false
    })
    .to_string()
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
        if let Some(wait) = self
            .limiter
            .remaining_cooldown("cdn.syndication.twimg.com")
            .await
        {
            return Err((
                SocialErrorKind::RateLimited,
                format!(
                    "X rate-limit cooldown active — retry in {}s.",
                    wait.as_secs().max(1)
                ),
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
        let url =
            format!("https://cdn.syndication.twimg.com/tweet-result?id={post_id}&lang=en&token=a");
        let resp = client
            .get(&url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| {
                (
                    SocialErrorKind::NetworkError,
                    format!("Network error reaching X: {e}"),
                )
            })?;

        let status = resp.status().as_u16();
        if status == 429 {
            let secs = resp
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_retry_after_secs)
                .unwrap_or(60);
            self.limiter
                .set_cooldown("cdn.syndication.twimg.com", Duration::from_secs(secs))
                .await;
            return Err((
                SocialErrorKind::RateLimited,
                format!("X returned HTTP 429 (rate limited). Retry after {secs}s."),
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
        let json: Value = resp.json().await.map_err(|e| {
            (
                SocialErrorKind::ParserFailure,
                format!("Invalid JSON from X: {e}"),
            )
        })?;
        parse_x_syndication_json(&json, original_url, post_id).ok_or_else(|| {
            (
                SocialErrorKind::ParserFailure,
                "X response did not include recognizable post metadata.".to_string(),
            )
        })
    }

    /// Discovers X's active web client public authorization header & GraphQL operation IDs
    /// dynamically in memory at runtime (zero hardcoded tokens or query IDs in source control).
    async fn discover_runtime_client_meta(
        &self,
        client: &reqwest::Client,
        profile_url: &str,
        cookie_hdr: &str,
        settings: &AppSettings,
    ) -> Result<RuntimeXClientMeta, (SocialErrorKind, Option<u16>, String)> {
        let resp = client
            .get(profile_url)
            .header(COOKIE, cookie_hdr)
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .send()
            .await
            .map_err(|e| {
                (
                    SocialErrorKind::NetworkError,
                    None,
                    format!("Network error loading X profile page: {e}"),
                )
            })?;
        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        if status == 429 {
            let secs = resp
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_retry_after_secs)
                .unwrap_or(60);
            self.limiter
                .set_cooldown("x.com", Duration::from_secs(secs))
                .await;
            return Err((
                SocialErrorKind::RateLimited,
                Some(429),
                format!("X rate-limited profile access (HTTP 429). Retry after {secs}s."),
            ));
        }
        if final_url.contains("/account/access") || final_url.contains("/account/locked") {
            return Err((
                SocialErrorKind::ChallengeOrAntiBot,
                Some(status),
                "X requires account verification in your browser before accessing this profile."
                    .to_string(),
            ));
        }
        if final_url.contains("/i/flow/login") || final_url.contains("/login") || status == 401 {
            return Err((
                SocialErrorKind::LoginRequired,
                Some(401),
                "X session is expired or logged out — redirected to sign-in.".to_string(),
            ));
        }
        if status == 403 {
            return Err((
                SocialErrorKind::PrivateContent,
                Some(403),
                "X returned HTTP 403 loading the profile page (access restricted).".to_string(),
            ));
        }
        if !resp.status().is_success() {
            return Err((
                SocialErrorKind::ParserFailure,
                Some(status),
                format!("X returned HTTP {status} loading the profile page."),
            ));
        }
        let html_bytes = resp.bytes().await.map_err(|e| {
            (
                SocialErrorKind::NetworkError,
                None,
                format!("Failed reading X page: {e}"),
            )
        })?;
        let html = String::from_utf8_lossy(&html_bytes[..html_bytes.len().min(MAX_HTML_BYTES)]);
        let Some(js_url) = MAIN_JS_URL_RE.find(&html).map(|m| m.as_str().to_string()) else {
            return Err((
                SocialErrorKind::ParserFailure,
                None,
                "Could not locate X web client script metadata for dynamic GraphQL discovery."
                    .to_string(),
            ));
        };
        let _ = self
            .limiter
            .acquire(
                "abs.twimg.com",
                settings.social_min_request_interval_ms.min(600),
                2,
            )
            .await;
        let js_resp = client.get(&js_url).send().await.map_err(|e| {
            (
                SocialErrorKind::NetworkError,
                None,
                format!("Failed fetching X client bundle: {e}"),
            )
        })?;
        if !js_resp.status().is_success() {
            return Err((
                SocialErrorKind::ParserFailure,
                Some(js_resp.status().as_u16()),
                format!(
                    "X client bundle returned HTTP {}.",
                    js_resp.status().as_u16()
                ),
            ));
        }
        let js_bytes = js_resp.bytes().await.map_err(|e| {
            (
                SocialErrorKind::NetworkError,
                None,
                format!("Failed reading X bundle: {e}"),
            )
        })?;
        let js = String::from_utf8_lossy(&js_bytes[..js_bytes.len().min(MAX_JS_BUNDLE_BYTES)]);

        let Some(tok) = WEB_CLIENT_TOKEN_RE
            .find(&js)
            .map(|m| m.as_str().to_string())
        else {
            return Err((
                SocialErrorKind::ParserFailure,
                None,
                "Could not discover X public web client header at runtime.".to_string(),
            ));
        };
        let mut ops: HashMap<String, String> = HashMap::new();
        for caps in GQL_OP_RE.captures_iter(&js) {
            ops.insert(caps[2].to_string(), caps[1].to_string());
        }
        let Some(op_user) = ops.remove("UserByScreenName") else {
            return Err((
                SocialErrorKind::ParserFailure,
                None,
                "X web bundle did not expose the UserByScreenName operation ID.".to_string(),
            ));
        };
        Ok(RuntimeXClientMeta {
            client_auth_header: format!("Bearer {tok}"),
            op_user_by_screen_name: op_user,
            op_user_media: ops.remove("UserMedia"),
            op_user_tweets: ops.remove("UserTweets"),
            op_user_tweets_and_replies: ops.remove("UserTweetsAndReplies"),
        })
    }

    async fn fetch_graphql_get(
        &self,
        client: &reqwest::Client,
        meta: &RuntimeXClientMeta,
        cookie_hdr: &str,
        ct0: &str,
        url: &str,
        settings: &AppSettings,
    ) -> Result<Value, (SocialErrorKind, Option<u16>, String)> {
        if let Some(wait) = self.limiter.remaining_cooldown("x.com").await {
            return Err((
                SocialErrorKind::RateLimited,
                Some(429),
                format!(
                    "X rate-limit cooldown active — retry in {}s.",
                    wait.as_secs().max(1)
                ),
            ));
        }
        let _ = self
            .limiter
            .acquire(
                "x.com",
                settings.social_min_request_interval_ms,
                settings.social_concurrency.min(2),
            )
            .await;

        let mut req = client
            .get(url)
            .header(AUTHORIZATION, &meta.client_auth_header)
            .header(COOKIE, cookie_hdr)
            .header("x-twitter-active-user", "yes")
            .header("x-twitter-auth-type", "OAuth2Session")
            .header("x-twitter-client-language", "en")
            .header("Referer", "https://x.com/")
            .header("Accept", "application/json");
        if !ct0.is_empty() {
            req = req.header("x-csrf-token", ct0);
        }

        let resp = req.send().await.map_err(|e| {
            (
                SocialErrorKind::NetworkError,
                None,
                format!("Network error querying X: {e}"),
            )
        })?;
        let status = resp.status().as_u16();
        if status == 429 {
            let secs = resp
                .headers()
                .get("x-rate-limit-reset")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<i64>().ok())
                .map(|reset_ts| {
                    let now = chrono::Utc::now().timestamp();
                    (reset_ts - now).clamp(15, 300) as u64
                })
                .or_else(|| {
                    resp.headers()
                        .get(RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(parse_retry_after_secs)
                })
                .unwrap_or(90);
            self.limiter
                .set_cooldown("x.com", Duration::from_secs(secs))
                .await;
            return Err((
                SocialErrorKind::RateLimited,
                Some(429),
                format!("X rate limit reached (HTTP 429). Wait {secs}s before continuing."),
            ));
        }
        if status == 401 {
            return Err((
                SocialErrorKind::LoginRequired,
                Some(401),
                "X rejected this session as unauthorized or expired (HTTP 401).".to_string(),
            ));
        }
        if status == 403 {
            let body = resp.text().await.unwrap_or_default();
            let low = body.to_ascii_lowercase();
            if low.contains("code\":326") || low.contains("locked") || low.contains("verification")
            {
                return Err((
                    SocialErrorKind::ChallengeOrAntiBot,
                    Some(403),
                    "X requires verification in your browser before continuing.".to_string(),
                ));
            }
            if low.contains("could not authenticate")
                || low.contains("expired")
                || low.contains("code\":32")
                || low.contains("code\":89")
            {
                return Err((
                    SocialErrorKind::LoginRequired,
                    Some(403),
                    "X rejected this session as expired or invalid (HTTP 403).".to_string(),
                ));
            }
            return Err((
                SocialErrorKind::PrivateContent,
                Some(403),
                "X returned HTTP 403 (forbidden or access restricted). Automatic session rotation was skipped."
                    .to_string(),
            ));
        }
        if !resp.status().is_success() {
            return Err((
                SocialErrorKind::ParserFailure,
                Some(status),
                format!("X GraphQL returned HTTP {status}."),
            ));
        }
        resp.json::<Value>().await.map_err(|e| {
            (
                SocialErrorKind::ParserFailure,
                None,
                format!("Malformed JSON from X: {e}"),
            )
        })
    }

    async fn enumerate_with_profile_graphql(
        &self,
        handle: &str,
        detected: &SocialDetectedUrl,
        profile: &CookieProfile,
        opts: &XEnumerateOptions,
        settings: &AppSettings,
    ) -> EnumerationPageResult {
        let emit_prog =
            |phase: &str, pages: usize, scanned: usize, disc: usize, skip: usize, msg: String| {
                if let Some(ref cb) = opts.progress_cb {
                    cb(XDiscoveryProgress {
                        handle: handle.to_string(),
                        mode: opts.mode.as_str().to_string(),
                        phase: phase.to_string(),
                        pages_fetched: pages,
                        posts_scanned: scanned,
                        items_discovered: disc,
                        skipped_count: skip,
                        message: msg,
                    });
                }
            };

        let Some(cookie_hdr) = self
            .cookies
            .build_cookie_header_for_host(Some(&profile.profile_id), "x.com")
        else {
            return EnumerationPageResult {
                items: Vec::new(),
                next_cursor: None,
                exhausted: true,
                known_total: Some(0),
                partial_error: Some(format!(
                    "Profile '{}' has no valid, non-expired x.com cookies.",
                    profile.label
                )),
                warnings: Vec::new(),
                pages_fetched: 0,
                items_discovered: 0,
                skipped_count: 0,
                cap_reached: false,
                mode: Some(opts.mode.as_str().to_string()),
                used_profile_id: Some(profile.profile_id.clone()),
                used_profile_label: Some(profile.label.clone()),
                profile_attempts: Vec::new(),
                status_reason: Some("No valid non-expired x.com cookies in profile.".to_string()),
                error_kind: Some(SocialErrorKind::LoginRequired),
                progress_phase: Some("stopped".to_string()),
            };
        };
        let ct0 = self
            .cookies
            .read_cookie_value_for_host(&profile.profile_id, "x.com", "ct0")
            .unwrap_or_default();

        emit_prog(
            "resolving_account",
            0,
            0,
            0,
            0,
            format!("Resolving @{handle} using '{}'…", profile.label),
        );

        let client = self.build_client(settings.network_timeout_seconds);
        let page_url = if opts.mode == XDiscoveryMode::MediaTabOnly {
            format!("https://x.com/{handle}/media")
        } else {
            format!("https://x.com/{handle}")
        };
        let meta = match self
            .discover_runtime_client_meta(&client, &page_url, &cookie_hdr, settings)
            .await
        {
            Ok(m) => m,
            Err((ek, _st, msg)) => {
                return EnumerationPageResult {
                    items: Vec::new(),
                    next_cursor: None,
                    exhausted: true,
                    known_total: Some(0),
                    status_reason: Some(msg.clone()),
                    partial_error: Some(msg),
                    warnings: Vec::new(),
                    pages_fetched: 0,
                    items_discovered: 0,
                    skipped_count: 0,
                    cap_reached: false,
                    mode: Some(opts.mode.as_str().to_string()),
                    used_profile_id: Some(profile.profile_id.clone()),
                    used_profile_label: Some(profile.label.clone()),
                    profile_attempts: Vec::new(),
                    error_kind: Some(ek),
                    progress_phase: Some("stopped".to_string()),
                };
            }
        };

        let op_timeline = match opts.mode {
            XDiscoveryMode::MediaTabOnly => meta.op_user_media.clone(),
            XDiscoveryMode::AllPostsAndReposts => {
                if opts.include_replies {
                    meta.op_user_tweets_and_replies
                        .clone()
                        .or_else(|| meta.op_user_tweets.clone())
                } else {
                    meta.op_user_tweets.clone()
                }
            }
            XDiscoveryMode::SinglePost => None,
        };
        let Some(op_timeline) = op_timeline else {
            return EnumerationPageResult {
                items: Vec::new(),
                next_cursor: None,
                exhausted: true,
                known_total: Some(0),
                status_reason: Some(
                    "X web client bundle did not expose the requested timeline operation."
                        .to_string(),
                ),
                partial_error: Some(
                    "X web client bundle did not expose the requested timeline operation."
                        .to_string(),
                ),
                warnings: Vec::new(),
                pages_fetched: 0,
                items_discovered: 0,
                skipped_count: 0,
                cap_reached: false,
                mode: Some(opts.mode.as_str().to_string()),
                used_profile_id: Some(profile.profile_id.clone()),
                used_profile_label: Some(profile.label.clone()),
                profile_attempts: Vec::new(),
                error_kind: Some(SocialErrorKind::ParserFailure),
                progress_phase: Some("stopped".to_string()),
            };
        };

        // Lookup user rest_id via UserByScreenName
        let user_vars = serde_json::json!({
            "screen_name": handle,
            "withSafetyModeUserFields": true
        })
        .to_string();
        let user_feats = default_user_features_json();
        let mut user_url = Url::parse(&format!(
            "https://x.com/i/api/graphql/{}/UserByScreenName",
            meta.op_user_by_screen_name
        ))
        .unwrap();
        user_url
            .query_pairs_mut()
            .append_pair("variables", &user_vars)
            .append_pair("features", &user_feats);

        let user_json = match self
            .fetch_graphql_get(
                &client,
                &meta,
                &cookie_hdr,
                &ct0,
                user_url.as_str(),
                settings,
            )
            .await
        {
            Ok(v) => v,
            Err((ek, _st, msg)) => {
                return EnumerationPageResult {
                    items: Vec::new(),
                    next_cursor: None,
                    exhausted: true,
                    known_total: Some(0),
                    status_reason: Some(msg.clone()),
                    partial_error: Some(msg),
                    warnings: Vec::new(),
                    pages_fetched: 0,
                    items_discovered: 0,
                    skipped_count: 0,
                    cap_reached: false,
                    mode: Some(opts.mode.as_str().to_string()),
                    used_profile_id: Some(profile.profile_id.clone()),
                    used_profile_label: Some(profile.label.clone()),
                    profile_attempts: Vec::new(),
                    error_kind: Some(ek),
                    progress_phase: Some("stopped".to_string()),
                };
            }
        };

        let (rest_id, canonical_handle, is_protected) =
            match parse_x_user_by_screen_name_json(&user_json) {
                Ok(t) => t,
                Err((ek, _st, msg)) => {
                    return EnumerationPageResult {
                        items: Vec::new(),
                        next_cursor: None,
                        exhausted: true,
                        known_total: Some(0),
                        status_reason: Some(msg.clone()),
                        partial_error: Some(msg),
                        warnings: Vec::new(),
                        pages_fetched: 0,
                        items_discovered: 0,
                        skipped_count: 0,
                        cap_reached: false,
                        mode: Some(opts.mode.as_str().to_string()),
                        used_profile_id: Some(profile.profile_id.clone()),
                        used_profile_label: Some(profile.label.clone()),
                        profile_attempts: Vec::new(),
                        error_kind: Some(ek),
                        progress_phase: Some("stopped".to_string()),
                    };
                }
            };

        let cursor_key = build_x_cursor_key(
            handle,
            opts.mode,
            opts.include_replies,
            opts.media_filter,
            Some(&profile.profile_id),
        );
        let mut cursor = opts.cursor_override.clone().or_else(|| {
            if opts.resume_from_saved {
                self.db
                    .get_discovery_cursor(&cursor_key)
                    .and_then(|(c, _, done)| (!done).then_some(c).flatten())
            } else {
                None
            }
        });
        let mut seen_ids: HashSet<String> = if opts.resume_from_saved {
            self.db
                .get_discovery_cursor(&cursor_key)
                .map(|(_, ids, _)| ids.into_iter().collect())
                .unwrap_or_default()
        } else {
            HashSet::new()
        };
        let mut saved_ids: Vec<String> = seen_ids.iter().cloned().collect();

        let cap = opts.max_items.clamp(1, 5000);
        let op_name = match opts.mode {
            XDiscoveryMode::MediaTabOnly => "UserMedia",
            XDiscoveryMode::AllPostsAndReposts if opts.include_replies => "UserTweetsAndReplies",
            _ => "UserTweets",
        };

        let mut all_posts = Vec::new();
        let mut all_warnings = Vec::new();
        let mut total_assets = 0usize;
        let mut total_scanned = 0usize;
        let mut total_skipped = 0usize;
        let mut pages_fetched = 0usize;
        let mut seen_cursors = HashSet::new();
        let mut exhausted = false;
        let mut cap_reached = false;
        let mut partial_error = None;
        let mut final_err_kind = None;
        let mut stale_pages = 0usize;

        if is_protected {
            all_warnings.push(format!(
                "@{} is a protected account — only posts visible to your signed-in account can be returned.",
                canonical_handle.as_deref().unwrap_or(handle)
            ));
        }

        for _ in 0..MAX_ENUM_PAGES_HARD_CAP {
            if opts
                .cancel_flag
                .as_ref()
                .is_some_and(|f| f.load(Ordering::SeqCst))
            {
                partial_error = Some("Discovery paused/cancelled by user.".to_string());
                break;
            }
            if total_assets >= cap {
                cap_reached = true;
                break;
            }
            if let Some(ref c) = cursor {
                if !seen_cursors.insert(c.clone()) {
                    exhausted = true;
                    break;
                }
            }

            let mut vars = serde_json::json!({
                "userId": rest_id,
                "count": 20,
                "includePromotedContent": false,
                "withClientEventToken": false,
                "withBirdwatchNotes": false,
                "withVoice": true,
                "withV2Timeline": true
            });
            if let Some(ref c) = cursor {
                vars["cursor"] = Value::String(c.clone());
            }
            let mut gql_url = Url::parse(&format!(
                "https://x.com/i/api/graphql/{op_timeline}/{op_name}"
            ))
            .unwrap();
            gql_url
                .query_pairs_mut()
                .append_pair("variables", &vars.to_string())
                .append_pair("features", &user_feats);

            emit_prog(
                "fetching_posts",
                pages_fetched,
                total_scanned,
                total_assets,
                total_skipped,
                format!(
                    "Fetching page {} for @{handle} ({total_assets} media found so far)…",
                    pages_fetched + 1
                ),
            );

            let page_json = match self
                .fetch_graphql_get(
                    &client,
                    &meta,
                    &cookie_hdr,
                    &ct0,
                    gql_url.as_str(),
                    settings,
                )
                .await
            {
                Ok(v) => v,
                Err((ek, _st, msg)) => {
                    final_err_kind = Some(ek);
                    partial_error = Some(msg);
                    break;
                }
            };
            pages_fetched += 1;

            let parse_opts = XTimelineParseOpts {
                mode: opts.mode,
                include_replies: opts.include_replies,
                include_quotes: opts.include_quotes,
                media_filter: opts.media_filter,
                resolution_method: if opts.mode == XDiscoveryMode::MediaTabOnly {
                    "x_graphql_media_tab"
                } else {
                    "x_graphql_timeline"
                },
                used_auth: true,
            };
            let parsed = parse_x_timeline_page_json(&page_json, &parse_opts, &mut seen_ids);
            total_scanned += parsed.posts_scanned;
            total_skipped += parsed.skipped_count;
            all_warnings.extend(parsed.warnings);

            if let Some((ek, _st, msg)) = parsed.error {
                final_err_kind = Some(ek);
                partial_error = Some(msg);
                break;
            }

            let mut page_new_assets = 0usize;
            for mut p in parsed.posts {
                let remaining = cap.saturating_sub(total_assets);
                if remaining == 0 {
                    cap_reached = true;
                    break;
                }
                if p.assets.len() > remaining {
                    p.assets.truncate(remaining);
                    p.reported_media_count = Some(p.assets.len());
                    cap_reached = true;
                }
                for a in &p.assets {
                    saved_ids.push(format!("{}:{}", p.post_id, a.asset_id));
                }
                page_new_assets += p.assets.len();
                total_assets += p.assets.len();
                all_posts.push(p);
            }

            if page_new_assets == 0 {
                stale_pages += 1;
            } else {
                stale_pages = 0;
            }

            let next_c = parsed.next_cursor;
            if next_c.is_none()
                || (parsed.posts_scanned == 0 && stale_pages >= 2)
                || stale_pages >= 4
            {
                exhausted = true;
                cursor = None;
                break;
            }
            cursor = next_c;
            if saved_ids.len() > 2000 {
                let drain = saved_ids.len() - 2000;
                saved_ids.drain(0..drain);
            }
            let _ = self.db.save_discovery_cursor(
                &cursor_key,
                "x_profile",
                &detected.normalized_url,
                cursor.as_deref(),
                &saved_ids,
                false,
            );
        }

        if exhausted && partial_error.is_none() {
            let _ = self.db.save_discovery_cursor(
                &cursor_key,
                "x_profile",
                &detected.normalized_url,
                None,
                &saved_ids,
                true,
            );
        }
        if cap_reached {
            all_warnings.push(format!(
                "Reached configured limit of {cap} media item(s). More items may exist — click Continue discovery to fetch the next page."
            ));
        }

        let status_reason = if let Some(ref e) = partial_error {
            Some(e.clone())
        } else if total_assets == 0 {
            Some(match opts.mode {
                XDiscoveryMode::MediaTabOnly => {
                    format!("No accessible media items were found in @{handle}'s Media tab.")
                }
                _ => {
                    format!("No accessible media items were found on @{handle}'s timeline.")
                }
            })
        } else if cap_reached {
            Some(format!(
                "Fetched {total_assets} media item(s) across {pages_fetched} page(s) (limit {cap} reached; more may exist)."
            ))
        } else {
            Some(format!(
                "Discovered {total_assets} media item(s) across {pages_fetched} page(s)."
            ))
        };

        EnumerationPageResult {
            items: all_posts,
            next_cursor: (!exhausted).then_some(cursor).flatten(),
            exhausted,
            known_total: exhausted.then_some(total_assets),
            partial_error,
            warnings: all_warnings,
            pages_fetched,
            items_discovered: total_assets,
            skipped_count: total_skipped,
            cap_reached,
            mode: Some(opts.mode.as_str().to_string()),
            used_profile_id: Some(profile.profile_id.clone()),
            used_profile_label: Some(profile.label.clone()),
            profile_attempts: Vec::new(),
            status_reason,
            error_kind: final_err_kind,
            progress_phase: Some(if exhausted { "complete" } else { "partial" }.to_string()),
        }
    }

    async fn probe_ytdlp_x(
        &self,
        url: &str,
        post_id: &str,
        settings: &AppSettings,
        profile_id: Option<&str>,
    ) -> Result<SocialPostPreview, (SocialErrorKind, String)> {
        let tools = self.deps.resolve_all_paths(settings);
        let Some(exe) = tools.ytdlp else {
            return Err((
                SocialErrorKind::UnsupportedContent,
                "yt-dlp is not installed. Click Install yt-dlp to enable X video fallback."
                    .to_string(),
            ));
        };

        let mut cmd = Command::new(&exe);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args([
            "--dump-single-json",
            "--skip-download",
            "--no-warnings",
            "--no-color",
            "--no-playlist",
        ]);

        let eph = profile_id.and_then(|pid| self.cookies.materialize_ephemeral(Some(pid)));
        if let Some(ref e) = eph {
            cmd.arg("--cookies").arg(e.path());
        }
        if !settings.proxy_url.trim().is_empty() {
            cmd.arg("--proxy").arg(settings.proxy_url.trim());
        }
        cmd.arg("--")
            .arg(url)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let out = tokio::time::timeout(
            Duration::from_secs(settings.network_timeout_seconds.clamp(15, 60)),
            cmd.output(),
        )
        .await
        .map_err(|_| {
            (
                SocialErrorKind::NetworkError,
                "yt-dlp timed out inspecting X post.".to_string(),
            )
        })?
        .map_err(|e| {
            (
                SocialErrorKind::NetworkError,
                format!("Failed running yt-dlp: {e}"),
            )
        })?;

        if !out.status.success() && out.stdout.is_empty() {
            let stderr = redact_secrets(&String::from_utf8_lossy(&out.stderr)).to_ascii_lowercase();
            if stderr.contains("429") || stderr.contains("rate limit") {
                return Err((
                    SocialErrorKind::RateLimited,
                    "X rate-limited this request. Wait and retry later.".to_string(),
                ));
            }
            if stderr.contains("locked")
                || stderr.contains("captcha")
                || stderr.contains("verification")
            {
                return Err((
                    SocialErrorKind::ChallengeOrAntiBot,
                    "X requires verification in your browser before this post can be accessed."
                        .to_string(),
                ));
            }
            if stderr.contains("login")
                || stderr.contains("nsfw")
                || stderr.contains("age")
                || stderr.contains("private")
                || stderr.contains("protected")
                || stderr.contains("cookies")
                || stderr.contains("401")
                || stderr.contains("expired")
            {
                return Err((
                    SocialErrorKind::LoginRequired,
                    "This X post requires sign-in / an authorized session to access.".to_string(),
                ));
            }
            return Err((
                SocialErrorKind::MediaUnavailable,
                "Could not extract media from this X post.".to_string(),
            ));
        }

        let text = String::from_utf8_lossy(&out.stdout);
        let json_line = text
            .lines()
            .rev()
            .find(|l| l.trim().starts_with('{'))
            .unwrap_or(text.trim());
        let val: Value = serde_json::from_str(json_line).map_err(|e| {
            (
                SocialErrorKind::ParserFailure,
                format!("yt-dlp JSON parse error: {e}"),
            )
        })?;

        let mut ytdlp_parsed = crate::social::providers::parse_ytdlp_social_json(&val, post_id);
        ytdlp_parsed.assets.retain(|a| {
            let u = a
                .media_url
                .as_deref()
                .or(a.thumbnail_url.as_deref())
                .unwrap_or("");
            !is_x_avatar_or_chrome_url(u)
        });
        for (i, a) in ytdlp_parsed.assets.iter_mut().enumerate() {
            a.index = i + 1;
            a.status_id = Some(post_id.to_string());
            a.post_permalink = Some(url.to_string());
            if a.media_kind.is_none() {
                a.media_kind = Some(a.media_type.clone());
            }
        }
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
            thumbnail_url: ytdlp_parsed
                .assets
                .first()
                .and_then(|a| a.thumbnail_url.clone()),
            reported_media_count: ytdlp_parsed.reported_media_count,
            assets: ytdlp_parsed.assets,
            oembed_provider_url: Some("https://publish.twitter.com/oembed".to_string()),
            oembed_available: false,
            resolution_method: if profile_id.is_some() {
                "x_ytdlp_authorized"
            } else {
                "x_ytdlp_public"
            }
            .to_string(),
            used_authenticated_session: profile_id.is_some(),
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

    /// Public enumeration entrypoint used by SocialService & Tauri commands.
    /// Automatically iterates enabled X-compatible cookie profiles in deterministic order,
    /// rotating ONLY on confirmed expired/revoked/invalid sessions.
    pub async fn enumerate_profile(
        &self,
        detected: &SocialDetectedUrl,
        opts: XEnumerateOptions,
        settings: &AppSettings,
    ) -> EnumerationPageResult {
        let handle = detected
            .username
            .as_deref()
            .unwrap_or(&detected.post_id)
            .trim_start_matches('@')
            .to_string();

        if opts.mode == XDiscoveryMode::SinglePost && !detected.is_profile_url {
            let prev = self
                .resolve(detected, settings, !settings.x_public_only)
                .await;
            let count = prev.assets.len();
            let err = prev.error_message.clone();
            let ek = (prev.error_kind != SocialErrorKind::None).then_some(prev.error_kind);
            return EnumerationPageResult {
                items: vec![prev],
                next_cursor: None,
                exhausted: true,
                known_total: Some(count),
                partial_error: err.clone(),
                warnings: Vec::new(),
                pages_fetched: 1,
                items_discovered: count,
                skipped_count: 0,
                cap_reached: false,
                mode: Some(XDiscoveryMode::SinglePost.as_str().to_string()),
                used_profile_id: None,
                used_profile_label: None,
                profile_attempts: Vec::new(),
                status_reason: err
                    .or_else(|| Some(format!("Resolved {count} media item(s) from post."))),
                error_kind: ek,
                progress_phase: Some("complete".to_string()),
            };
        }

        if settings.x_public_only {
            return EnumerationPageResult {
                items: Vec::new(),
                next_cursor: None,
                exhausted: true,
                known_total: None,
                partial_error: Some(
                    "X public-only mode is enabled. Disable 'X public-only mode' in Settings → Social Media and enable an imported X cookie profile to enumerate profile timelines or Media tabs."
                        .to_string(),
                ),
                warnings: vec![
                    "Note: Individual public X post URLs (x.com/<user>/status/<id>) work anonymously without cookies."
                        .to_string(),
                ],
                pages_fetched: 0,
                items_discovered: 0,
                skipped_count: 0,
                cap_reached: false,
                mode: Some(opts.mode.as_str().to_string()),
                used_profile_id: None,
                used_profile_label: None,
                profile_attempts: Vec::new(),
                status_reason: Some("X public-only mode blocks profile enumeration.".to_string()),
                error_kind: Some(SocialErrorKind::LoginRequired),
                progress_phase: Some("stopped".to_string()),
            };
        }

        let candidates = self.cookies.list_candidate_profiles_for_platform(
            SocialPlatform::X,
            settings.active_x_cookie_profile_id.as_deref(),
        );
        if candidates.is_empty() {
            return EnumerationPageResult {
                items: Vec::new(),
                next_cursor: None,
                exhausted: true,
                known_total: None,
                partial_error: Some(
                    "X requires an enabled, authorized X session (x.com / twitter.com cookies) to enumerate profile posts or Media tabs. Click 'Sign in to X' to open X in your browser and import a cookie profile. IMD never scrapes profile avatars as media or bypasses login walls."
                        .to_string(),
                ),
                warnings: vec![
                    "Individual public X post links (x.com/<user>/status/<id>) can still be resolved anonymously."
                        .to_string(),
                ],
                pages_fetched: 0,
                items_discovered: 0,
                skipped_count: 0,
                cap_reached: false,
                mode: Some(opts.mode.as_str().to_string()),
                used_profile_id: None,
                used_profile_label: None,
                profile_attempts: Vec::new(),
                status_reason: Some("No enabled X cookie profile available.".to_string()),
                error_kind: Some(SocialErrorKind::LoginRequired),
                progress_phase: Some("stopped".to_string()),
            };
        }

        let mut attempts: Vec<ProfileAttemptSummary> = Vec::new();
        let mut last_res: Option<EnumerationPageResult> = None;

        for prof in candidates {
            let res = self
                .enumerate_with_profile_graphql(&handle, detected, &prof, &opts, settings)
                .await;
            if res.items_discovered > 0 || res.partial_error.is_none() {
                self.cookies
                    .mark_profile_outcome(&prof.profile_id, "working", true, None);
                attempts.push(ProfileAttemptSummary {
                    profile_id: prof.profile_id.clone(),
                    label: prof.label.clone(),
                    outcome: "success".to_string(),
                    reason: format!(
                        "{} item(s) discovered across {} page(s).",
                        res.items_discovered, res.pages_fetched
                    ),
                });
                let mut out = res;
                out.profile_attempts = attempts;
                return out;
            }

            let err_txt = res.partial_error.clone().unwrap_or_default();
            let ek = res.error_kind.unwrap_or(SocialErrorKind::ParserFailure);
            let should_rotate = should_rotate_cookie_profile(ek, None, &err_txt);
            let status_tag = match ek {
                SocialErrorKind::RateLimited => "rate_limited",
                SocialErrorKind::ChallengeOrAntiBot => "blocked",
                SocialErrorKind::LoginRequired => "expired",
                _ => "error",
            };
            self.cookies
                .mark_profile_outcome(&prof.profile_id, status_tag, false, Some(&err_txt));
            attempts.push(ProfileAttemptSummary {
                profile_id: prof.profile_id.clone(),
                label: prof.label.clone(),
                outcome: status_tag.to_string(),
                reason: redact_secrets(&err_txt),
            });

            if !should_rotate {
                let mut out = res;
                out.profile_attempts = attempts;
                return out;
            }
            last_res = Some(res);
        }

        let mut final_out = last_res.unwrap_or_else(|| {
            EnumerationPageResult::empty_error(
                "All enabled X cookie profiles failed verification.".to_string(),
                Vec::new(),
                Some(SocialErrorKind::LoginRequired),
            )
        });
        final_out.profile_attempts = attempts;
        final_out.partial_error = Some(
            "All enabled X cookie profiles were rejected or expired. Re-authenticate in your browser via 'Sign in to X' and import a fresh session."
                .to_string(),
        );
        final_out.status_reason = final_out.partial_error.clone();
        final_out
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
            let mode = XDiscoveryMode::from_input(None, &target.normalized_url, true);
            return Self::failed_preview(
                &target,
                SocialErrorKind::LoginRequired,
                format!(
                    "This is an X profile URL ({} mode). Use 'All Posts & Reposts' or 'Media Tab Only' to enumerate account media — IMD never runs generic HTML extraction on X profiles.",
                    if mode == XDiscoveryMode::MediaTabOnly {
                        "Media Tab Only"
                    } else {
                        "All Posts & Reposts"
                    }
                ),
            );
        }

        // Always try public/anonymous syndication first.
        match self
            .fetch_syndication(&target.post_id, &target.raw_url, settings)
            .await
        {
            Ok(prev) if prev.media_downloadable => return prev,
            Ok(_) => {}
            Err((SocialErrorKind::RateLimited, msg)) => {
                return Self::failed_preview(&target, SocialErrorKind::RateLimited, msg);
            }
            Err((SocialErrorKind::DeletedOrNotFound, msg)) => {
                return Self::failed_preview(&target, SocialErrorKind::DeletedOrNotFound, msg);
            }
            Err(_) => {}
        }

        // Try yt-dlp anonymously first.
        match self
            .probe_ytdlp_x(&target.normalized_url, &target.post_id, settings, None)
            .await
        {
            Ok(prev) => return prev,
            Err((err_kind, err_msg)) => {
                if use_auth && !settings.x_public_only && err_kind.requires_auth() {
                    let candidates = self.cookies.list_candidate_profiles_for_platform(
                        SocialPlatform::X,
                        settings.active_x_cookie_profile_id.as_deref(),
                    );
                    for prof in candidates {
                        match self
                            .probe_ytdlp_x(
                                &target.normalized_url,
                                &target.post_id,
                                settings,
                                Some(&prof.profile_id),
                            )
                            .await
                        {
                            Ok(prev) => {
                                self.cookies.mark_profile_outcome(
                                    &prof.profile_id,
                                    "working",
                                    true,
                                    None,
                                );
                                self.logs.info(
                                    "social",
                                    format!(
                                        "Resolved X post {} via enabled cookie profile '{}'",
                                        target.post_id, prof.label
                                    ),
                                    "",
                                    None,
                                );
                                return prev;
                            }
                            Err((ak, am)) => {
                                let should_rot = should_rotate_cookie_profile(ak, None, &am);
                                self.cookies.mark_profile_outcome(
                                    &prof.profile_id,
                                    if ak == SocialErrorKind::RateLimited {
                                        "rate_limited"
                                    } else if ak == SocialErrorKind::ChallengeOrAntiBot {
                                        "blocked"
                                    } else {
                                        "expired"
                                    },
                                    false,
                                    Some(&am),
                                );
                                if !should_rot {
                                    return Self::failed_preview(&target, ak, am);
                                }
                            }
                        }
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
        settings: &AppSettings,
        _use_auth: bool,
    ) -> EnumerationPageResult {
        let mode =
            XDiscoveryMode::from_input(None, &detected.normalized_url, detected.is_profile_url);
        let filter = XMediaFilter::from_str_opt(Some(&settings.x_default_media_filter));
        self.enumerate_profile(
            detected,
            XEnumerateOptions {
                mode,
                media_filter: filter,
                include_replies: false,
                include_quotes: true,
                max_items: max_items.clamp(1, 5000),
                resume_from_saved: cursor.is_some(),
                cursor_override: cursor.map(str::to_string),
                cancel_flag: None,
                progress_cb: None,
            },
            settings,
        )
        .await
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

        let prof_root = parse_x_url("https://x.com/IntenseSoft").unwrap();
        assert!(prof_root.is_profile_url);
        assert_eq!(
            XDiscoveryMode::from_input(None, &prof_root.normalized_url, true),
            XDiscoveryMode::AllPostsAndReposts
        );

        let prof_media = parse_x_url("https://x.com/IntenseSoft/media").unwrap();
        assert!(prof_media.is_profile_url);
        assert_eq!(
            XDiscoveryMode::from_input(None, &prof_media.normalized_url, true),
            XDiscoveryMode::MediaTabOnly
        );

        assert!(parse_x_url("https://x.com/home").is_none());
        assert!(parse_x_url("https://x.com/settings").is_none());

        let tco = parse_x_url("https://t.co/abcDEF12").unwrap();
        assert!(tco.is_short_link);
    }

    #[test]
    fn upgrades_pbs_twimg_images_and_rejects_avatars_and_chrome() {
        assert_eq!(
            upgrade_x_image_to_orig("https://pbs.twimg.com/media/AbCdEf.jpg?name=medium"),
            "https://pbs.twimg.com/media/AbCdEf.jpg?name=orig"
        );
        let u2 =
            upgrade_x_image_to_orig("https://pbs.twimg.com/media/AbCdEf?format=png&name=small");
        assert!(u2.contains("format=png") && u2.contains("name=orig"));

        assert!(is_x_avatar_or_chrome_url(
            "https://pbs.twimg.com/profile_images/12345/avatar_400x400.jpg"
        ));
        assert!(is_x_avatar_or_chrome_url(
            "https://pbs.twimg.com/profile_banners/12345/banner"
        ));
        assert!(is_x_avatar_or_chrome_url(
            "https://abs.twimg.com/sticky/default_profile_images/default_profile_normal.png"
        ));
        assert!(!is_x_avatar_or_chrome_url(
            "https://pbs.twimg.com/media/RealPhoto.jpg?name=orig"
        ));
    }

    #[test]
    fn parses_single_multi_video_gif_repost_quote_and_filters_avatars() {
        let sample = serde_json::json!({
            "id_str": "1888999000111",
            "text": "Sample synthetic test post",
            "created_at": "Mon Jan 01 12:00:00 +0000 2027",
            "user": {
                "name": "Test User",
                "screen_name": "testuser",
                "profile_image_url_https": "https://pbs.twimg.com/profile_images/1/avatar_400x400.jpg"
            },
            "mediaDetails": [
                {
                    "type": "photo",
                    "media_key": "3_avatar_bad",
                    "media_url_https": "https://pbs.twimg.com/profile_images/1/avatar_400x400.jpg"
                },
                {
                    "type": "photo",
                    "media_key": "3_1",
                    "media_url_https": "https://pbs.twimg.com/media/TestPhoto1.jpg",
                    "original_info": { "width": 2048, "height": 1365 }
                },
                {
                    "type": "animated_gif",
                    "media_key": "16_9",
                    "media_url_https": "https://pbs.twimg.com/tweet_video_thumb/GifThumb.jpg",
                    "original_info": { "width": 480, "height": 270 },
                    "video_info": {
                        "variants": [{ "content_type": "video/mp4", "bitrate": 0, "url": "https://video.twimg.com/tweet_video/sample.mp4" }]
                    }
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
        let prev = parse_x_syndication_json(
            &sample,
            "https://x.com/testuser/status/1888999000111",
            "1888999000111",
        )
        .unwrap();
        assert!(prev.media_downloadable);
        assert_eq!(prev.assets.len(), 3);
        assert_eq!(prev.assets[0].media_kind.as_deref(), Some("image"));
        assert!(prev.assets[0]
            .media_url
            .as_deref()
            .unwrap()
            .contains("name=orig"));
        assert_eq!(prev.assets[1].media_kind.as_deref(), Some("gif"));
        assert_eq!(prev.assets[2].media_kind.as_deref(), Some("video"));
        assert_eq!(
            prev.assets[2].media_url.as_deref(),
            Some("https://video.twimg.com/high.mp4")
        );
    }

    #[test]
    fn parses_graphql_timeline_reposts_quotes_replies_tombstones_and_cursors() {
        let fixture = serde_json::json!({
            "data": {
                "user": {
                    "result": {
                        "timeline_v2": {
                            "timeline": {
                                "instructions": [{
                                    "type": "TimelineAddEntries",
                                    "entries": [
                                        {
                                            "entryId": "tweet-101",
                                            "content": {
                                                "itemContent": {
                                                    "tweet_results": {
                                                        "result": {
                                                            "__typename": "TweetWithVisibilityResults",
                                                            "tweet": {
                                                                "rest_id": "101",
                                                                "core": { "user_results": { "result": { "legacy": { "name": "Alice", "screen_name": "alice" } } } },
                                                                "legacy": {
                                                                    "id_str": "101",
                                                                    "full_text": "Original photo",
                                                                    "created_at": "Tue Jan 02 10:00:00 +0000 2027",
                                                                    "extended_entities": {
                                                                        "media": [
                                                                            { "type": "photo", "media_key": "3_101", "media_url_https": "https://pbs.twimg.com/media/Orig101.jpg" }
                                                                        ]
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        },
                                        {
                                            "entryId": "tweet-102-repost",
                                            "content": {
                                                "itemContent": {
                                                    "tweet_results": {
                                                        "result": {
                                                            "rest_id": "102",
                                                            "legacy": {
                                                                "id_str": "102",
                                                                "retweeted_status_result": {
                                                                    "result": {
                                                                        "rest_id": "99",
                                                                        "core": { "user_results": { "result": { "legacy": { "name": "Bob", "screen_name": "bob" } } } },
                                                                        "legacy": {
                                                                            "id_str": "99",
                                                                            "full_text": "Reposted media",
                                                                            "extended_entities": {
                                                                                "media": [
                                                                                    { "type": "photo", "media_key": "3_99", "media_url_https": "https://pbs.twimg.com/media/Repost99.png" }
                                                                                ]
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        },
                                        {
                                            "entryId": "tweet-103-reply",
                                            "content": {
                                                "itemContent": {
                                                    "tweet_results": {
                                                        "result": {
                                                            "rest_id": "103",
                                                            "legacy": {
                                                                "id_str": "103",
                                                                "in_reply_to_status_id_str": "50",
                                                                "extended_entities": {
                                                                    "media": [
                                                                        { "type": "photo", "media_key": "3_103", "media_url_https": "https://pbs.twimg.com/media/Reply103.jpg" }
                                                                    ]
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        },
                                        {
                                            "entryId": "tweet-104-tombstone",
                                            "content": {
                                                "itemContent": {
                                                    "tweet_results": {
                                                        "result": { "__typename": "TweetTombstone" }
                                                    }
                                                }
                                            }
                                        },
                                        {
                                            "entryId": "cursor-bottom-999",
                                            "content": {
                                                "entryType": "TimelineTimelineCursor",
                                                "cursorType": "Bottom",
                                                "value": "CURSOR_PAGE_2"
                                            }
                                        }
                                    ]
                                }]
                            }
                        }
                    }
                }
            }
        });

        // Without replies
        let mut seen = HashSet::new();
        let no_rep_opts = XTimelineParseOpts {
            mode: XDiscoveryMode::AllPostsAndReposts,
            include_replies: false,
            include_quotes: true,
            media_filter: XMediaFilter::All,
            resolution_method: "x_graphql_timeline",
            used_auth: true,
        };
        let page = parse_x_timeline_page_json(&fixture, &no_rep_opts, &mut seen);
        assert_eq!(page.posts.len(), 2);
        assert_eq!(
            page.posts[0].assets[0].source_relation.as_deref(),
            Some("original")
        );
        assert_eq!(
            page.posts[1].assets[0].source_relation.as_deref(),
            Some("repost")
        );
        assert_eq!(page.posts[1].post_id, "99");
        assert_eq!(page.skipped_count, 1);
        assert_eq!(page.next_cursor.as_deref(), Some("CURSOR_PAGE_2"));

        // With replies included
        let mut seen2 = HashSet::new();
        let rep_opts = XTimelineParseOpts {
            include_replies: true,
            ..no_rep_opts
        };
        let with_rep = parse_x_timeline_page_json(&fixture, &rep_opts, &mut seen2);
        assert_eq!(with_rep.posts.len(), 3);
        assert_eq!(
            with_rep.posts[2].assets[0].source_relation.as_deref(),
            Some("reply")
        );

        // Cursor key uses opaque ID only
        let ck = build_x_cursor_key(
            "NASA",
            XDiscoveryMode::MediaTabOnly,
            false,
            XMediaFilter::Images,
            Some("ck_abc123"),
        );
        assert_eq!(
            ck,
            "x_profile:nasa:media_tab_only:noreplies:images:ck_abc123"
        );
    }

    #[test]
    fn classifies_x_graphql_errors_truthfully() {
        let rate_err =
            serde_json::json!({ "errors": [{ "code": 88, "message": "Rate limit exceeded" }] });
        assert_eq!(
            classify_x_graphql_errors(&rate_err).unwrap().0,
            SocialErrorKind::RateLimited
        );

        let auth_err = serde_json::json!({ "errors": [{ "code": 89, "message": "Invalid or expired token" }] });
        assert_eq!(
            classify_x_graphql_errors(&auth_err).unwrap().0,
            SocialErrorKind::LoginRequired
        );

        let chall_err =
            serde_json::json!({ "errors": [{ "code": 326, "message": "To protect our users" }] });
        assert_eq!(
            classify_x_graphql_errors(&chall_err).unwrap().0,
            SocialErrorKind::ChallengeOrAntiBot
        );
    }

    #[test]
    fn media_tab_module_grid_deduplicates_across_pages_and_respects_filter() {
        let page1: Value = serde_json::from_str(
            r#"{
              "data": {
                "user": {
                  "result": {
                    "timeline_v2": {
                      "timeline": {
                        "instructions": [{
                          "type": "TimelineAddEntries",
                          "entries": [
                            {
                              "entryId": "profile-grid-0",
                              "content": {
                                "entryType": "TimelineTimelineModule",
                                "items": [{
                                  "entryId": "profile-grid-0-tweet-201",
                                  "item": {
                                    "itemContent": {
                                      "tweet_results": {
                                        "result": {
                                          "rest_id": "201",
                                          "core": { "user_results": { "result": { "legacy": { "name": "Creator", "screen_name": "creator" } } } },
                                          "legacy": {
                                            "id_str": "201",
                                            "full_text": "Photo + video",
                                            "extended_entities": {
                                              "media": [
                                                { "type": "photo", "media_key": "3_201a", "media_url_https": "https://pbs.twimg.com/media/Grid201A.jpg" },
                                                { "type": "video", "media_key": "7_201b", "media_url_https": "https://pbs.twimg.com/ext_tw_video_thumb/201b.jpg", "video_info": { "variants": [{ "content_type": "video/mp4", "bitrate": 832000, "url": "https://video.twimg.com/ext_tw_video/201b.mp4" }] } }
                                              ]
                                            }
                                          }
                                        }
                                      }
                                    }
                                  }
                                }]
                              }
                            },
                            {
                              "entryId": "cursor-bottom-1",
                              "content": { "entryType": "TimelineTimelineCursor", "cursorType": "Bottom", "value": "CUR_MEDIA_2" }
                            }
                          ]
                        }]
                      }
                    }
                  }
                }
              }
            }"#,
        )
        .unwrap();
        let page2: Value = serde_json::from_str(
            r#"{
              "data": {
                "user": {
                  "result": {
                    "timeline_v2": {
                      "timeline": {
                        "instructions": [{
                          "type": "TimelineAddToModule",
                          "moduleItems": [
                            {
                              "entryId": "profile-grid-0-tweet-201-dup",
                              "item": {
                                "itemContent": {
                                  "tweet_results": {
                                    "result": {
                                      "rest_id": "201",
                                      "legacy": {
                                        "id_str": "201",
                                        "extended_entities": {
                                          "media": [
                                            { "type": "photo", "media_key": "3_201a", "media_url_https": "https://pbs.twimg.com/media/Grid201A.jpg" }
                                          ]
                                        }
                                      }
                                    }
                                  }
                                }
                              }
                            },
                            {
                              "entryId": "profile-grid-0-tweet-202",
                              "item": {
                                "itemContent": {
                                  "tweet_results": {
                                    "result": {
                                      "rest_id": "202",
                                      "legacy": {
                                        "id_str": "202",
                                        "extended_entities": {
                                          "media": [
                                            { "type": "photo", "media_key": "3_202a", "media_url_https": "https://pbs.twimg.com/media/Grid202A.png" }
                                          ]
                                        }
                                      }
                                    }
                                  }
                                }
                              }
                            }
                          ]
                        }]
                      }
                    }
                  }
                }
              }
            }"#,
        )
        .unwrap();

        let mut seen = HashSet::new();
        let opts = XTimelineParseOpts {
            mode: XDiscoveryMode::MediaTabOnly,
            include_replies: false,
            include_quotes: true,
            media_filter: XMediaFilter::Images,
            resolution_method: "x_graphql_media_tab",
            used_auth: true,
        };
        let p1 = parse_x_timeline_page_json(&page1, &opts, &mut seen);
        assert_eq!(p1.posts.len(), 1);
        assert_eq!(
            p1.posts[0].assets.len(),
            1,
            "video must be excluded when Images filter is active"
        );
        assert_eq!(p1.next_cursor.as_deref(), Some("CUR_MEDIA_2"));

        let p2 = parse_x_timeline_page_json(&page2, &opts, &mut seen);
        assert_eq!(
            p2.posts.len(),
            1,
            "duplicate media from page 1 must be skipped on page 2"
        );
        assert_eq!(p2.posts[0].post_id, "202");
        assert!(p2.next_cursor.is_none());
    }

    #[tokio::test]
    async fn fetch_graphql_get_rotates_only_on_confirmed_session_rejection() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        async fn serve_once(status: u16, extra_hdr: &'static str, body: &'static str) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                if let Ok((mut sock, _)) = listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let _ = sock.read(&mut buf).await;
                    let resp = format!(
                        "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\n{extra_hdr}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
            });
            format!("http://127.0.0.1:{port}/i/api/graphql/test")
        }

        let dir = tempfile::tempdir().unwrap();
        let db = Database::open(Some(dir.path().join("x_gql_test.db"))).unwrap();
        let deps = DependencyManager::new(db.clone());
        let cookies = CookieManager::new(db.clone(), Some(dir.path().join("cookies")));
        let logs = ActivityBus::new();
        let adapter = XMediaAdapter::new(db, deps, cookies, logs, SocialHostLimiter::default());
        let client = reqwest::Client::new();
        let meta = RuntimeXClientMeta {
            client_auth_header: "Bearer synthetic_test_only".to_string(),
            op_user_by_screen_name: "op_user".to_string(),
            op_user_media: Some("op_media".to_string()),
            op_user_tweets: Some("op_tweets".to_string()),
            op_user_tweets_and_replies: Some("op_replies".to_string()),
        };
        let settings = AppSettings {
            social_min_request_interval_ms: 0,
            ..Default::default()
        };

        // 401 -> LoginRequired & SHOULD rotate
        let u401 = serve_once(401, "", r#"{"errors":[{"code":89}]}"#).await;
        let (k401, st401, m401) = adapter
            .fetch_graphql_get(
                &client,
                &meta,
                "auth_token=fake",
                "ct0_fake",
                &u401,
                &settings,
            )
            .await
            .unwrap_err();
        assert_eq!(k401, SocialErrorKind::LoginRequired);
        assert_eq!(st401, Some(401));
        assert!(should_rotate_cookie_profile(k401, st401, &m401));

        // 403 code 32 -> confirmed session rejection & SHOULD rotate
        let u403_auth = serve_once(
            403,
            "",
            r#"{"errors":[{"code":32,"message":"Could not authenticate you"}]}"#,
        )
        .await;
        let (k403a, st403a, m403a) = adapter
            .fetch_graphql_get(
                &client,
                &meta,
                "auth_token=fake",
                "ct0_fake",
                &u403_auth,
                &settings,
            )
            .await
            .unwrap_err();
        assert_eq!(k403a, SocialErrorKind::LoginRequired);
        assert!(should_rotate_cookie_profile(k403a, st403a, &m403a));

        // 403 generic -> PrivateContent & MUST NOT rotate
        let u403_gen = serve_once(403, "", r#"{"errors":[{"message":"Forbidden"}]}"#).await;
        let (k403g, st403g, m403g) = adapter
            .fetch_graphql_get(
                &client,
                &meta,
                "auth_token=fake",
                "ct0_fake",
                &u403_gen,
                &settings,
            )
            .await
            .unwrap_err();
        assert_eq!(k403g, SocialErrorKind::PrivateContent);
        assert!(!should_rotate_cookie_profile(k403g, st403g, &m403g));

        // 403 challenge (code 326) -> ChallengeOrAntiBot & MUST NOT rotate
        let u403_ch = serve_once(
            403,
            "",
            r#"{"errors":[{"code":326,"message":"Account temporarily locked"}]}"#,
        )
        .await;
        let (k403c, st403c, m403c) = adapter
            .fetch_graphql_get(
                &client,
                &meta,
                "auth_token=fake",
                "ct0_fake",
                &u403_ch,
                &settings,
            )
            .await
            .unwrap_err();
        assert_eq!(k403c, SocialErrorKind::ChallengeOrAntiBot);
        assert!(!should_rotate_cookie_profile(k403c, st403c, &m403c));

        // 429 rate limit -> RateLimited & MUST NOT rotate (and respects Retry-After)
        let u429 = serve_once(429, "Retry-After: 45\r\n", r#"{"errors":[{"code":88}]}"#).await;
        let (k429, st429, m429) = adapter
            .fetch_graphql_get(
                &client,
                &meta,
                "auth_token=fake",
                "ct0_fake",
                &u429,
                &settings,
            )
            .await
            .unwrap_err();
        assert_eq!(k429, SocialErrorKind::RateLimited);
        assert_eq!(st429, Some(429));
        assert!(m429.contains("45"));
        assert!(!should_rotate_cookie_profile(k429, st429, &m429));
    }
}
