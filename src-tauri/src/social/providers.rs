//! Public-first provider adapters for Instagram, Threads, and Facebook.
//!
//! Extraction strategy (always anonymous first; optional user session only on genuine auth walls):
//! - Instagram:
//!     1. Canonical URL & share-link redirect resolution (preserving exact shortcode casing)
//!     2. Public embed page (`/p/{code}/embed/captioned/`) with standard iframe navigation headers
//!     3. Canonical public webpage (`/reel/{code}/` or `/p/{code}/`) with standard document headers
//!     4. Installed `yt-dlp` extractor (`--ignore-no-formats-error`, DASH `+bestaudio` merging)
//!     5. Optional user-installed `gallery-dl` CLI fallback (detected only; never bundled/auto-installed)
//!     6. Official Meta tokenless oEmbed API (preview metadata ONLY — never treated as original media)
//! - Threads:
//!     1. Canonical URL & short-link redirect resolution with standard document headers
//!     2. `<script data-sjs>` parser matched strictly by post `code` (including linked/quoted/reposted media)
//!     3. Official Meta tokenless `threads_oembed` (preview metadata ONLY)
//!     (No Googlebot/crawler impersonation and no unofficial Threads yt-dlp plugin.)
//! - Facebook:
//!     1. Canonical URL & `fb.watch` / `/share/` redirect resolution with standard document headers
//!     2. `<script type="application/json">` parser isolated to `data.node_v2` (`Story`)
//!     3. Installed `yt-dlp` extractor for Reels, Watch videos, and video posts
//!     4. Optional user-installed `gallery-dl` CLI fallback for public photo posts/albums
//!     5. Official Meta tokenless `oembed_video` / `oembed_post` (preview metadata ONLY)
//!
//! Before marking direct assets download-ready, IMD validates URL safety, redirect targets,
//! `Content-Type`, and file size (rejecting HTML/JSON interstitials and generic logos).

use crate::constants::BROWSER_USER_AGENT;
use crate::cookies::CookieManager;
use crate::db::Database;
use crate::deps::{find_optional_tool, DependencyManager};
use crate::logging::{redact_secrets, ActivityBus};
use crate::settings::AppSettings;
use crate::social::html_parser::{
    classify_response_error, infer_format_from_url_or_mime, is_generic_logo_url,
    parse_instagram_embed_html, parse_public_social_html_typed, EmbedParseResult, ParsedPublicPage,
};
use crate::social::oembed::{MetaOEmbedClient, OEmbedError};
use crate::social::url::parse_social_url;
use crate::social::{
    SocialContentType, SocialDetectedUrl, SocialErrorKind, SocialJobStatus, SocialMediaAsset,
    SocialMediaVariant, SocialPlatform, SocialPostPreview, SocialResolutionState,
};
use crate::universal_resolver::validate_url_safety;
use chrono::{DateTime, Utc};
use reqwest::header::{
    CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, COOKIE, ORIGIN, RANGE, REFERER, RETRY_AFTER,
};
use reqwest::redirect::Policy;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::Mutex;

const MAX_PUBLIC_HTML_BYTES: usize = 6 * 1024 * 1024;
const DEFAULT_RATE_LIMIT_COOLDOWN_SECS: u64 = 60;
const MIN_RATE_LIMIT_COOLDOWN_SECS: u64 = 5;
const MAX_RATE_LIMIT_COOLDOWN_SECS: u64 = 300;
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Detected CLI flag support for the installed `yt-dlp` binary, cached per executable metadata.
#[derive(Debug, Clone, Default)]
pub struct YtdlpCapabilities {
    pub ignore_config: bool,
    pub no_plugin_dirs: bool,
    pub no_update: bool,
    pub no_remote_components: bool,
    pub dump_single_json: bool,
    pub skip_download: bool,
    pub ignore_no_formats_error: bool,
    pub js_runtimes: bool,
    pub socket_timeout: bool,
    pub playlist_items: bool,
}

impl YtdlpCapabilities {
    fn from_help_text(help: &str) -> Self {
        Self {
            ignore_config: help.contains("--ignore-config"),
            no_plugin_dirs: help.contains("--no-plugin-dirs"),
            no_update: help.contains("--no-update"),
            no_remote_components: help.contains("--no-remote-components"),
            dump_single_json: help.contains("--dump-single-json"),
            skip_download: help.contains("--skip-download"),
            ignore_no_formats_error: help.contains("--ignore-no-formats-error"),
            js_runtimes: help.contains("--js-runtimes"),
            socket_timeout: help.contains("--socket-timeout"),
            playlist_items: help.contains("--playlist-items"),
        }
    }
}

/// Pushes verified `yt-dlp` isolation flags to keep invocations independent of user configs/plugins.
pub fn push_ytdlp_isolation_args(cmd: &mut Command, caps: &YtdlpCapabilities) {
    if caps.ignore_config {
        cmd.arg("--ignore-config");
    }
    if caps.no_plugin_dirs {
        cmd.arg("--no-plugin-dirs");
    }
    if caps.no_update {
        cmd.arg("--no-update");
    }
    if caps.no_remote_components {
        cmd.arg("--no-remote-components");
    }
}

fn tool_cache_key(exe: &Path) -> String {
    let meta = std::fs::metadata(exe).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}|{len}|{mtime}", exe.to_string_lossy())
}

/// Probes the installed `yt-dlp` executable once per path/size/mtime to verify supported flags.
pub async fn probe_ytdlp_capabilities(exe: &Path) -> YtdlpCapabilities {
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg("--help")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(12), cmd.output()).await else {
        return YtdlpCapabilities::default();
    };
    let help = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    YtdlpCapabilities::from_help_text(&help)
}

#[derive(Debug, Clone, Default)]
struct GalleryDlInfo {
    version: Option<String>,
    ignore_config: bool,
    no_colors: bool,
    http_timeout: bool,
    retries: bool,
}

async fn probe_gallerydl_info(exe: &Path) -> GalleryDlInfo {
    let mut ver_cmd = Command::new(exe);
    ver_cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    ver_cmd.creation_flags(CREATE_NO_WINDOW);
    ver_cmd
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let version = tokio::time::timeout(Duration::from_secs(8), ver_cmd.output())
        .await
        .ok()
        .and_then(|r| r.ok())
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty());

    let mut help_cmd = Command::new(exe);
    help_cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    help_cmd.creation_flags(CREATE_NO_WINDOW);
    help_cmd
        .arg("--help")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let help = tokio::time::timeout(Duration::from_secs(10), help_cmd.output())
        .await
        .ok()
        .and_then(|r| r.ok())
        .map(|o| {
            format!(
                "{}\n{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
        })
        .unwrap_or_default();

    GalleryDlInfo {
        version,
        ignore_config: help.contains("--ignore-config"),
        no_colors: help.contains("--no-colors"),
        http_timeout: help.contains("--http-timeout"),
        retries: help.contains("--retries"),
    }
}

/// Parses an HTTP `Retry-After` header supporting both delta-seconds and HTTP-date values.
pub fn parse_retry_after_secs(header_val: &str) -> Option<u64> {
    let trimmed = header_val.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(secs.clamp(MIN_RATE_LIMIT_COOLDOWN_SECS, MAX_RATE_LIMIT_COOLDOWN_SECS));
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(trimmed) {
        let now = Utc::now();
        let diff = dt.with_timezone(&Utc).signed_duration_since(now).num_seconds();
        let secs = diff.max(MIN_RATE_LIMIT_COOLDOWN_SECS as i64) as u64;
        return Some(secs.min(MAX_RATE_LIMIT_COOLDOWN_SECS));
    }
    None
}

/// Structured result of parsing `yt-dlp --dump-single-json` output for social posts/carousels.
#[derive(Debug, Default)]
pub struct YtdlpSocialResult {
    pub author: Option<String>,
    pub caption: Option<String>,
    pub thumbnail: Option<String>,
    pub published_at: Option<String>,
    pub reported_media_count: Option<usize>,
    pub assets: Vec<SocialMediaAsset>,
    pub warnings: Vec<String>,
}

pub fn platform_origin(platform: SocialPlatform) -> &'static str {
    match platform {
        SocialPlatform::Instagram => "https://www.instagram.com",
        SocialPlatform::Threads => "https://www.threads.com",
        SocialPlatform::Facebook => "https://www.facebook.com",
        SocialPlatform::X => "https://x.com",
        SocialPlatform::GenericWeb => "",
    }
}

pub fn platform_referer(platform: SocialPlatform) -> &'static str {
    match platform {
        SocialPlatform::Instagram => "https://www.instagram.com/",
        SocialPlatform::Threads => "https://www.threads.com/",
        SocialPlatform::Facebook => "https://www.facebook.com/",
        SocialPlatform::X => "https://x.com/",
        SocialPlatform::GenericWeb => "",
    }
}

fn add_document_nav_headers(req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
    req.header(
        "Accept",
        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
    )
    .header("Accept-Language", "en-US,en;q=0.9")
    .header("Sec-Fetch-Dest", "document")
    .header("Sec-Fetch-Mode", "navigate")
    .header("Sec-Fetch-Site", "none")
    .header("Sec-Fetch-User", "?1")
}

fn add_iframe_nav_headers(
    req: reqwest::RequestBuilder,
    referer: &str,
) -> reqwest::RequestBuilder {
    req.header(
        "Accept",
        "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
    )
    .header("Accept-Language", "en-US,en;q=0.9")
    .header("Sec-Fetch-Dest", "iframe")
    .header("Sec-Fetch-Mode", "navigate")
    .header("Sec-Fetch-Site", "cross-site")
    .header(REFERER, referer)
}

#[derive(Debug, Clone)]
struct HostAdaptiveState {
    configured_cap: usize,
    effective_limit: usize,
    in_flight: usize,
    success_streak: u32,
}

#[derive(Clone)]
pub struct SocialHostLimiter {
    last_hit: Arc<Mutex<HashMap<String, Instant>>>,
    host_states: Arc<Mutex<HashMap<String, HostAdaptiveState>>>,
    cooldowns: Arc<Mutex<HashMap<String, Instant>>>,
}

impl SocialHostLimiter {
    pub fn new() -> Self {
        Self {
            last_hit: Arc::new(Mutex::new(HashMap::new())),
            host_states: Arc::new(Mutex::new(HashMap::new())),
            cooldowns: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn remaining_cooldown(&self, host: &str) -> Option<Duration> {
        let h = host.to_lowercase();
        let mut map = self.cooldowns.lock().await;
        if let Some(&until) = map.get(&h) {
            let now = Instant::now();
            if until > now {
                return Some(until.duration_since(now));
            }
            map.remove(&h);
        }
        None
    }

    pub async fn set_cooldown(&self, host: &str, duration: Duration) {
        let h = host.to_lowercase();
        let clamped = duration.clamp(
            Duration::from_secs(MIN_RATE_LIMIT_COOLDOWN_SECS),
            Duration::from_secs(MAX_RATE_LIMIT_COOLDOWN_SECS),
        );
        let until = Instant::now() + clamped;
        let mut map = self.cooldowns.lock().await;
        let entry = map.entry(h.clone()).or_insert(until);
        if until > *entry {
            *entry = until;
        }
        drop(map);
        self.record_throttle(&h, true).await;
    }

    /// Adaptive AIMD: record a fast successful request and gradually raise concurrency up to cap.
    pub async fn record_success(&self, host: &str, elapsed: Duration) {
        let h = host.to_lowercase();
        let mut states = self.host_states.lock().await;
        if let Some(st) = states.get_mut(&h) {
            if elapsed > Duration::from_secs(8) {
                st.success_streak = 0;
                if st.effective_limit > 1 {
                    st.effective_limit = (st.effective_limit - 1).max(1);
                }
            } else {
                st.success_streak = st.success_streak.saturating_add(1);
                if st.success_streak >= 5 && st.effective_limit < st.configured_cap {
                    st.effective_limit += 1;
                    st.success_streak = 0;
                }
            }
        }
    }

    /// Adaptive AIMD: halve concurrency on 429 rate-limits or decrement on transient errors.
    pub async fn record_throttle(&self, host: &str, is_rate_limit: bool) {
        let h = host.to_lowercase();
        let mut states = self.host_states.lock().await;
        if let Some(st) = states.get_mut(&h) {
            st.success_streak = 0;
            if is_rate_limit {
                st.effective_limit = (st.effective_limit / 2).max(1);
            } else {
                st.effective_limit = st.effective_limit.saturating_sub(1).max(1);
            }
        }
    }

    pub async fn effective_limit(&self, host: &str, default_cap: usize) -> usize {
        let h = host.to_lowercase();
        let states = self.host_states.lock().await;
        states
            .get(&h)
            .map(|s| s.effective_limit.min(default_cap.clamp(1, 8)))
            .unwrap_or_else(|| default_cap.clamp(1, 8))
    }

    pub async fn acquire(
        &self,
        host: &str,
        min_interval_ms: u64,
        max_concurrency: usize,
    ) -> AdaptiveHostPermit {
        let h = host.to_lowercase();
        let cap = max_concurrency.clamp(1, 8);
        loop {
            let acquired = {
                let mut states = self.host_states.lock().await;
                let st = states.entry(h.clone()).or_insert(HostAdaptiveState {
                    configured_cap: cap,
                    effective_limit: cap,
                    in_flight: 0,
                    success_streak: 0,
                });
                st.configured_cap = cap;
                if st.effective_limit > cap {
                    st.effective_limit = cap;
                }
                if st.in_flight < st.effective_limit.max(1) {
                    st.in_flight += 1;
                    true
                } else {
                    false
                }
            };
            if acquired {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let wait_dur = {
            let mut map = self.last_hit.lock().await;
            let now = Instant::now();
            let interval = Duration::from_millis(min_interval_ms.clamp(250, 15_000));
            if let Some(prev) = map.get(&h) {
                let elapsed = now.duration_since(*prev);
                if elapsed < interval {
                    let wait = interval - elapsed;
                    map.insert(h.clone(), now + wait);
                    Some(wait)
                } else {
                    map.insert(h.clone(), now);
                    None
                }
            } else {
                map.insert(h.clone(), now);
                None
            }
        };
        if let Some(d) = wait_dur {
            tokio::time::sleep(d).await;
        }
        AdaptiveHostPermit {
            host: h,
            states: self.host_states.clone(),
        }
    }
}

pub struct AdaptiveHostPermit {
    host: String,
    states: Arc<Mutex<HashMap<String, HostAdaptiveState>>>,
}

impl Drop for AdaptiveHostPermit {
    fn drop(&mut self) {
        let host = self.host.clone();
        let locked = self.states.try_lock();
        if let Ok(mut g) = locked {
            if let Some(st) = g.get_mut(&host) {
                st.in_flight = st.in_flight.saturating_sub(1);
            }
            return;
        }
        drop(locked);
        let states = self.states.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let mut g = states.lock().await;
                if let Some(st) = g.get_mut(&host) {
                    st.in_flight = st.in_flight.saturating_sub(1);
                }
            });
        }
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
    ytdlp_caps_cache: Arc<Mutex<HashMap<String, YtdlpCapabilities>>>,
    gallerydl_info_cache: Arc<Mutex<HashMap<String, GalleryDlInfo>>>,
}

impl SocialProviderContext {
    pub fn new(
        db: Database,
        deps: DependencyManager,
        cookies: CookieManager,
        logs: ActivityBus,
    ) -> Self {
        let oembed = MetaOEmbedClient::new(db.clone(), 15);
        Self {
            db,
            deps,
            cookies,
            logs,
            oembed,
            limiter: SocialHostLimiter::new(),
            ytdlp_caps_cache: Arc::new(Mutex::new(HashMap::new())),
            gallerydl_info_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub async fn get_ytdlp_caps(&self, exe: &Path) -> YtdlpCapabilities {
        let key = tool_cache_key(exe);
        if let Some(cached) = self.ytdlp_caps_cache.lock().await.get(&key).cloned() {
            return cached;
        }
        let probed = probe_ytdlp_capabilities(exe).await;
        self.ytdlp_caps_cache.lock().await.insert(key, probed.clone());
        probed
    }

    async fn get_gallerydl_info(&self, exe: &Path) -> GalleryDlInfo {
        let key = tool_cache_key(exe);
        if let Some(cached) = self.gallerydl_info_cache.lock().await.get(&key).cloned() {
            return cached;
        }
        let probed = probe_gallerydl_info(exe).await;
        self.gallerydl_info_cache
            .lock()
            .await
            .insert(key, probed.clone());
        probed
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
        if detected.platform == SocialPlatform::X {
            let adapter = crate::social::x_provider::XMediaAdapter::new(
                self.db.clone(),
                self.deps.clone(),
                self.cookies.clone(),
                self.logs.clone(),
                self.limiter.clone(),
            );
            return crate::social::adapter::MediaPageAdapter::resolve(
                &adapter,
                detected,
                settings,
                allow_authenticated_retry && !settings.x_public_only,
            )
            .await;
        }
        if detected.platform == SocialPlatform::GenericWeb {
            let adapter = crate::social::generic_adapter::GenericMediaPageAdapter::new(
                self.db.clone(),
                self.limiter.clone(),
            );
            return crate::social::adapter::MediaPageAdapter::resolve(
                &adapter, detected, settings, false,
            )
            .await;
        }
        let mut preview = self
            .resolve_attempt(detected, settings, force_refresh, false)
            .await;

        let can_retry_auth = preview.error_kind.requires_auth()
            && allow_authenticated_retry
            && settings.social_auth_enabled
            && self.cookies.has_enabled_social_profile_for(
                detected.platform,
                settings.active_social_cookie_profile_id.as_deref(),
            );

        if can_retry_auth {
            let candidates = self.cookies.list_candidate_profiles_for_platform(
                detected.platform,
                settings.active_social_cookie_profile_id.as_deref(),
            );
            for prof in candidates {
                let mut per_prof = settings.clone();
                per_prof.active_social_cookie_profile_id = Some(prof.profile_id.clone());
                self.logs.info(
                    "social",
                    format!(
                        "Anonymous public access required login for {} {}; retrying with enabled cookie profile '{}'.",
                        detected.platform.display_name(),
                        detected.post_id,
                        prof.label
                    ),
                    "",
                    None,
                );
                let auth_preview = self
                    .resolve_attempt(detected, &per_prof, true, true)
                    .await;
                if auth_preview.media_downloadable || !auth_preview.assets.is_empty() {
                    self.cookies.mark_profile_outcome(&prof.profile_id, "working", true, None);
                    preview = auth_preview;
                    break;
                }
                let err_txt = auth_preview.error_message.clone().unwrap_or_default();
                let rotate = crate::cookies::should_rotate_cookie_profile(
                    auth_preview.error_kind,
                    None,
                    &err_txt,
                );
                if rotate {
                    self.cookies.mark_profile_outcome(
                        &prof.profile_id,
                        "expired",
                        false,
                        Some(&err_txt),
                    );
                    continue;
                }
                if auth_preview.error_kind == SocialErrorKind::RateLimited
                    || auth_preview.error_kind == SocialErrorKind::ChallengeOrAntiBot
                {
                    self.cookies.mark_profile_outcome(
                        &prof.profile_id,
                        if auth_preview.error_kind == SocialErrorKind::RateLimited {
                            "rate_limited"
                        } else {
                            "blocked"
                        },
                        false,
                        Some(&err_txt),
                    );
                    preview = auth_preview;
                    break;
                }
                preview.warnings.push(format!(
                    "Authorized session '{}' did not grant access to downloadable media.",
                    prof.label
                ));
                break;
            }
        }

        // Persist metadata-only preview cache (expiring signed CDN URLs stripped).
        // Never cache challenge, rate-limit, or authorization-required responses.
        if settings.social_preview_cache_enabled
            && !preview.used_authenticated_session
            && preview.status != SocialJobStatus::AwaitingAuthorization
            && !matches!(
                preview.error_kind,
                SocialErrorKind::RateLimited | SocialErrorKind::ChallengeOrAntiBot
            )
        {
            let cache_key = format!(
                "social_preview:{}:{}",
                detected.platform.as_str(),
                preview.post_id
            );
            let sanitized = preview.stripped_for_cache();
            if let Ok(json) = serde_json::to_string(&sanitized) {
                let _ = self.db.save_social_preview_cache(
                    &cache_key,
                    detected.platform.as_str(),
                    Some(&preview.post_id),
                    &preview.permalink,
                    &json,
                    settings.social_preview_cache_ttl_minutes,
                );
            }
        }

        preview
    }

    /// Explicit user-requested retry using the user's configured authorized cookie profile.
    /// Never called automatically for `ChallengeOrAntiBot` responses and never enables auth itself.
    /// Performs a single attempt without looping if the platform still rejects or challenges.
    pub async fn resolve_detected_with_authorized_session(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
    ) -> Result<SocialPostPreview, String> {
        if detected.platform == SocialPlatform::X {
            let adapter = crate::social::x_provider::XMediaAdapter::new(
                self.db.clone(),
                self.deps.clone(),
                self.cookies.clone(),
                self.logs.clone(),
                self.limiter.clone(),
            );
            return Ok(crate::social::adapter::MediaPageAdapter::resolve(
                &adapter, detected, settings, true,
            )
            .await);
        }
        if !settings.social_auth_enabled {
            return Err(
                "Optional authenticated fallback is disabled. Enable it in Settings → Social Media to retry with your imported cookie profile."
                    .to_string(),
            );
        }
        let candidates = self.cookies.list_candidate_profiles_for_platform(
            detected.platform,
            settings.active_social_cookie_profile_id.as_deref(),
        );
        if candidates.is_empty() {
            return Err(format!(
                "No enabled cookie profile contains cookies for {}. Import your exported cookies in Settings → Social Media → Import Session File first.",
                detected.platform.display_name()
            ));
        }

        let mut last_preview: Option<SocialPostPreview> = None;
        for prof in candidates {
            let mut per_prof = settings.clone();
            per_prof.active_social_cookie_profile_id = Some(prof.profile_id.clone());
            self.logs.info(
                "social",
                format!(
                    "User-requested authorized session retry for {} {} using '{}'",
                    detected.platform.display_name(),
                    detected.post_id,
                    prof.label
                ),
                "",
                None,
            );

            let mut preview = self.resolve_attempt(detected, &per_prof, true, true).await;
            if preview.media_downloadable {
                self.cookies.mark_profile_outcome(&prof.profile_id, "working", true, None);
                return Ok(preview);
            }
            if preview.error_kind == SocialErrorKind::ChallengeOrAntiBot {
                self.cookies.mark_profile_outcome(
                    &prof.profile_id,
                    "blocked",
                    false,
                    preview.error_message.as_deref(),
                );
                preview.resolution_state = SocialResolutionState::AwaitingVerification;
                preview.media_downloadable = false;
                preview.error_message = Some(format!(
                    "{} still returned a verification challenge for the authorized session. Open the post in your browser to complete verification, refresh your session cookies if needed, and retry later.",
                    detected.platform.display_name()
                ));
                return Ok(preview);
            }
            let err_txt = preview.error_message.clone().unwrap_or_default();
            if crate::cookies::should_rotate_cookie_profile(preview.error_kind, None, &err_txt) {
                self.cookies
                    .mark_profile_outcome(&prof.profile_id, "expired", false, Some(&err_txt));
                last_preview = Some(preview);
                continue;
            }
            if preview.error_kind.requires_auth() {
                preview.warnings.push(format!(
                    "Authorized session '{}' did not grant access to downloadable media (verification may be incomplete, the session may have expired, or this account may not have access).",
                    prof.label
                ));
            }
            return Ok(preview);
        }
        Ok(last_preview.unwrap())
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
            resolution_state: SocialResolutionState::PostIdentified,
            media_validated: false,
            error_kind: SocialErrorKind::None,
            error_message: None,
            warnings: Vec::new(),
            media_downloadable: false,
            from_cache: false,
            resolved_at: crate::models::utc_now_iso(),
        };

        // Early handling for unsupported anonymous types (Stories/Highlights)
        if let Some(ref reason) = detected.unsupported_reason {
            if !use_auth {
                preview.warnings.push(reason.clone());
                if detected.content_type == SocialContentType::Story {
                    preview.status = SocialJobStatus::AwaitingAuthorization;
                    preview.resolution_state = SocialResolutionState::LoginRequired;
                    preview.error_kind = SocialErrorKind::AuthorizedFollowerRequired;
                    preview.error_message = Some(reason.clone());
                    return preview;
                }
                if detected.content_type == SocialContentType::Highlight {
                    preview.status = SocialJobStatus::Failed;
                    preview.resolution_state = SocialResolutionState::Unsupported;
                    preview.error_kind = SocialErrorKind::UnsupportedContent;
                    preview.error_message = Some(reason.clone());
                    return preview;
                }
            }
        }

        // Load metadata-only preview cache (no CDN URLs stored).
        let cache_key = format!(
            "social_preview:{}:{}",
            detected.platform.as_str(),
            detected.post_id
        );
        if settings.social_preview_cache_enabled && !force_refresh && !use_auth {
            if let Some(cm) = self
                .db
                .get_social_preview_cache(&cache_key)
                .and_then(|(json, _)| serde_json::from_str::<SocialPostPreview>(&json).ok())
            {
                preview.author_name = cm.author_name;
                preview.username = preview.username.or(cm.username);
                preview.caption = cm.caption;
                preview.published_at = cm.published_at;
                preview.thumbnail_url = cm.thumbnail_url;
                preview.oembed_available = cm.oembed_available;
                preview.oembed_provider_url = cm.oembed_provider_url;
            }
        }

        let mut page_error_kind = SocialErrorKind::None;
        let mut page_error_msg: Option<String> = None;
        let mut embed_broken = false;
        let mut http_error_page = false;
        let mut saw_video_without_stream = false;
        let mut need_redirect_expand = detected.is_short_link;

        // ── Step 0: Resolve share/short links first so Instagram embed uses the canonical shortcode.
        if settings.social_public_resolution_enabled
            && detected.platform == SocialPlatform::Instagram
            && need_redirect_expand
        {
            if let Ok((_, final_url)) = self
                .resolve_redirect_target(&preview.permalink, settings, use_auth)
                .await
            {
                if let Some(canon) = parse_social_url(&final_url) {
                    preview.permalink = canon.normalized_url;
                    preview.post_id = canon.post_id;
                    if preview.username.is_none() {
                        preview.username = canon.username;
                    }
                    if preview.content_type == SocialContentType::Post {
                        preview.content_type = canon.content_type;
                    }
                }
            }
            need_redirect_expand = false;
        }

        // ── Step 1 (Instagram only): Public embed page `/p/{code}/embed/captioned/`
        //    Fastest anonymous source for single videos, Reels, photos, and sidecar carousels.
        if settings.social_public_resolution_enabled
            && detected.platform == SocialPlatform::Instagram
            && !detected.is_profile_url
            && !matches!(
                preview.content_type,
                SocialContentType::Story | SocialContentType::Highlight
            )
            && !need_redirect_expand
        {
            let embed_url = format!(
                "https://www.instagram.com/p/{}/embed/captioned/",
                preview.post_id
            );
            match self
                .fetch_html_with_mode(&embed_url, settings, use_auth, true, platform_referer(SocialPlatform::Instagram))
                .await
            {
                Ok((code, final_url, html)) if (200..300).contains(&code) => {
                    match parse_instagram_embed_html(&html, &preview.post_id) {
                        EmbedParseResult::Found(parsed) => {
                            saw_video_without_stream |= parsed.saw_video_without_stream;
                            merge_parsed_metadata(&mut preview, parsed, use_auth, "public_embed");
                            if !preview.assets.is_empty() {
                                page_error_kind = SocialErrorKind::None;
                                page_error_msg = None;
                            }
                        }
                        EmbedParseResult::BrokenMedia => {
                            embed_broken = true;
                        }
                        EmbedParseResult::Missing => {
                            let kind = classify_response_error(
                                code,
                                &final_url,
                                &html,
                                SocialPlatform::Instagram,
                            );
                            if matches!(
                                kind,
                                SocialErrorKind::RateLimited | SocialErrorKind::ChallengeOrAntiBot
                            ) {
                                if kind == SocialErrorKind::RateLimited {
                                    self.limiter
                                        .set_cooldown(
                                            "www.instagram.com",
                                            Duration::from_secs(DEFAULT_RATE_LIMIT_COOLDOWN_SECS),
                                        )
                                        .await;
                                }
                                page_error_kind = kind;
                                page_error_msg =
                                    Some(default_error_message(kind, SocialPlatform::Instagram));
                            }
                        }
                    }
                }
                Ok((code, final_url, html)) => {
                    let kind = classify_response_error(code, &final_url, &html, SocialPlatform::Instagram);
                    if matches!(kind, SocialErrorKind::RateLimited | SocialErrorKind::ChallengeOrAntiBot) {
                        page_error_kind = kind;
                        page_error_msg = Some(default_error_message(kind, SocialPlatform::Instagram));
                    }
                }
                Err((kind, msg)) => {
                    if matches!(kind, SocialErrorKind::RateLimited | SocialErrorKind::ChallengeOrAntiBot) {
                        page_error_kind = kind;
                        page_error_msg = Some(msg);
                    }
                }
            }
        }

        // ── Step 2: Canonical public webpage fetch with standard browser document headers
        //    Always run for Threads/Facebook, and for Instagram whenever embed did not yield final media.
        let should_fetch_page = settings.social_public_resolution_enabled
            && !matches!(
                page_error_kind,
                SocialErrorKind::RateLimited | SocialErrorKind::ChallengeOrAntiBot
            )
            && (detected.platform != SocialPlatform::Instagram
                || preview.assets.is_empty()
                || saw_video_without_stream);

        if should_fetch_page {
            // For Instagram posts/Reels, canonical `/p/{code}/` exposes both photo and Reel SSR tags reliably.
            let page_fetch_url = if detected.platform == SocialPlatform::Instagram
                && !detected.is_profile_url
                && !matches!(
                    preview.content_type,
                    SocialContentType::Story | SocialContentType::Highlight
                )
            {
                format!("https://www.instagram.com/p/{}/", preview.post_id)
            } else {
                preview.permalink.clone()
            };

            match self
                .fetch_html_with_mode(
                    &page_fetch_url,
                    settings,
                    use_auth,
                    false,
                    platform_referer(detected.platform),
                )
                .await
            {
                Ok((code, final_url, html)) => {
                    if let Some(canon) = parse_social_url(&final_url) {
                        if detected.is_short_link || preview.permalink.contains("/share/") {
                            preview.permalink = canon.normalized_url;
                            preview.post_id = canon.post_id;
                        }
                        if preview.username.is_none() {
                            preview.username = canon.username;
                        }
                        if preview.content_type == SocialContentType::Post {
                            preview.content_type = canon.content_type;
                        }
                    } else if final_url.starts_with("https://") && detected.is_short_link {
                        preview.permalink = final_url.clone();
                    }

                    if (200..300).contains(&code) {
                        let parsed = parse_public_social_html_typed(
                            &html,
                            detected.platform,
                            &preview.post_id,
                            &final_url,
                            Some(preview.content_type),
                        );
                        http_error_page |= parsed.is_http_error_page;
                        saw_video_without_stream |= parsed.saw_video_without_stream;
                        let had_assets = !preview.assets.is_empty();
                        merge_parsed_metadata(&mut preview, parsed, use_auth, "public_page");
                        if !preview.assets.is_empty() && !had_assets {
                            page_error_kind = SocialErrorKind::None;
                            page_error_msg = None;
                        } else if preview.assets.is_empty() {
                            let kind =
                                classify_response_error(code, &final_url, &html, detected.platform);
                            if kind == SocialErrorKind::RateLimited {
                                if let Some(host) = url::Url::parse(&final_url)
                                    .ok()
                                    .and_then(|u| u.host_str().map(str::to_string))
                                {
                                    self.limiter
                                        .set_cooldown(
                                            &host,
                                            Duration::from_secs(DEFAULT_RATE_LIMIT_COOLDOWN_SECS),
                                        )
                                        .await;
                                }
                            }
                            page_error_kind = kind;
                            page_error_msg = Some(default_error_message(kind, detected.platform));
                        }
                    } else {
                        let kind =
                            classify_response_error(code, &final_url, &html, detected.platform);
                        if kind == SocialErrorKind::RateLimited {
                            if let Some(host) = url::Url::parse(&final_url)
                                .ok()
                                .and_then(|u| u.host_str().map(str::to_string))
                            {
                                self.limiter
                                    .set_cooldown(
                                        &host,
                                        Duration::from_secs(DEFAULT_RATE_LIMIT_COOLDOWN_SECS),
                                    )
                                    .await;
                            }
                        }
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

        // ── Step 3: Supported yt-dlp extractor for Instagram & Facebook (with --ignore-no-formats-error)
        //    Handles DASH video+audio Reels (where embed only has cover!) and Instagram photo carousels.
        //    Never invoked for Threads or Instagram profiles!
        let allow_ytdlp = match detected.platform {
            SocialPlatform::Instagram => {
                !detected.is_profile_url
                    && !matches!(
                        preview.content_type,
                        SocialContentType::Story | SocialContentType::Highlight
                    )
                    && (preview.assets.is_empty()
                        || saw_video_without_stream
                        || matches!(
                            preview.content_type,
                            SocialContentType::Reel | SocialContentType::Video
                        )
                        || preview.assets.iter().any(|a| a.media_type == "video"))
            }
            SocialPlatform::Facebook => {
                !detected.is_profile_url
                    && preview.content_type != SocialContentType::Image
                    && (preview.assets.is_empty()
                        || saw_video_without_stream
                        || matches!(
                            preview.content_type,
                            SocialContentType::Reel | SocialContentType::Video
                        ))
            }
            SocialPlatform::Threads | SocialPlatform::X | SocialPlatform::GenericWeb => false,
        };

        let should_try_ytdlp = allow_ytdlp
            && !matches!(
                page_error_kind,
                SocialErrorKind::RateLimited
                    | SocialErrorKind::ChallengeOrAntiBot
                    | SocialErrorKind::DeletedOrNotFound
            )
            // Don't waste an extra yt-dlp call if embed + page both confirmed the post is an error page.
            && !(embed_broken && http_error_page && !use_auth);

        if should_try_ytdlp {
            match self
                .probe_with_ytdlp(
                    detected.platform,
                    &preview.permalink,
                    &preview.post_id,
                    settings,
                    use_auth,
                )
                .await
            {
                Ok(yt) => {
                    if preview.author_name.is_none() {
                        preview.author_name = yt.author;
                    }
                    if preview.caption.is_none() {
                        preview.caption = yt.caption;
                    }
                    if preview.thumbnail_url.is_none() {
                        preview.thumbnail_url = yt.thumbnail;
                    }
                    if preview.published_at.is_none() {
                        preview.published_at = yt.published_at;
                    }
                    if let Some(rep) = yt.reported_media_count {
                        preview.reported_media_count =
                            Some(preview.reported_media_count.unwrap_or(0).max(rep));
                    }
                    preview.warnings.extend(yt.warnings);
                    if !yt.assets.is_empty() {
                        let had_only_images = !preview.assets.is_empty()
                            && preview.assets.iter().all(|a| a.media_type == "image");
                        let yt_has_video = yt.assets.iter().any(|a| a.media_type == "video");
                        let yt_more_variants = yt.assets.first().map(|a| a.variants.len()).unwrap_or(0)
                            > preview.assets.first().map(|a| a.variants.len()).unwrap_or(0);
                        let prefer_yt = preview.assets.is_empty()
                            || (had_only_images && yt_has_video)
                            || (saw_video_without_stream && yt_has_video)
                            || yt.assets.len() > preview.assets.len()
                            || (preview.assets.len() == 1
                                && yt.assets.len() == 1
                                && yt_has_video
                                && yt_more_variants);
                        if prefer_yt {
                            preview.assets = yt.assets;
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
                Err((yt_kind, yt_err)) => {
                    let safe_err = redact_secrets(&yt_err);
                    self.logs.debug(
                        "social",
                        format!(
                            "yt-dlp probe returned no media for {} {} ({yt_kind:?})",
                            detected.platform.display_name(),
                            preview.post_id
                        ),
                        &safe_err,
                        None,
                    );
                    if preview.assets.is_empty() {
                        if yt_kind == SocialErrorKind::RateLimited {
                            if let Some(host) = url::Url::parse(&preview.permalink)
                                .ok()
                                .and_then(|u| u.host_str().map(str::to_string))
                            {
                                self.limiter
                                    .set_cooldown(
                                        &host,
                                        Duration::from_secs(DEFAULT_RATE_LIMIT_COOLDOWN_SECS),
                                    )
                                    .await;
                            }
                            page_error_kind = SocialErrorKind::RateLimited;
                            page_error_msg = Some(safe_err);
                        } else if matches!(
                            yt_kind,
                            SocialErrorKind::ChallengeOrAntiBot
                                | SocialErrorKind::AuthorizedFollowerRequired
                                | SocialErrorKind::LoginRequired
                                | SocialErrorKind::PrivateContent
                                | SocialErrorKind::DeletedOrNotFound
                                | SocialErrorKind::GeoRestricted
                        ) {
                            page_error_kind = yt_kind;
                            page_error_msg = Some(safe_err);
                        }
                    }
                }
            }
        }

        // ── Step 4: Optional user-installed `gallery-dl` CLI fallback (never bundled/auto-installed)
        let partial_carousel = preview
            .reported_media_count
            .is_some_and(|n| n > preview.assets.len());
        let allow_gallerydl = matches!(
            detected.platform,
            SocialPlatform::Instagram | SocialPlatform::Facebook
        ) && !detected.is_profile_url
            && !matches!(
                preview.content_type,
                SocialContentType::Story | SocialContentType::Highlight
            )
            && (preview.assets.is_empty() || partial_carousel)
            && !matches!(
                page_error_kind,
                SocialErrorKind::RateLimited
                    | SocialErrorKind::ChallengeOrAntiBot
                    | SocialErrorKind::DeletedOrNotFound
            )
            && !(embed_broken && http_error_page && !use_auth);

        if allow_gallerydl {
            if let Some(gdl_res) = self
                .probe_with_user_gallerydl(
                    detected.platform,
                    &preview.permalink,
                    &preview.post_id,
                    settings,
                    use_auth,
                )
                .await
            {
                match gdl_res {
                    Ok((gdl_author, gdl_caption, gdl_date, gdl_assets, gdl_warnings)) => {
                        if preview.author_name.is_none() {
                            preview.author_name = gdl_author;
                        }
                        if preview.caption.is_none() {
                            preview.caption = gdl_caption;
                        }
                        if preview.published_at.is_none() {
                            preview.published_at = gdl_date;
                        }
                        preview.warnings.extend(gdl_warnings);
                        if gdl_assets.len() > preview.assets.len() {
                            preview.assets = gdl_assets;
                            preview.media_downloadable = true;
                            preview.resolution_method = if use_auth {
                                "gallery_dl_authenticated".to_string()
                            } else {
                                "gallery_dl_public".to_string()
                            };
                            page_error_kind = SocialErrorKind::None;
                            page_error_msg = None;
                        }
                    }
                    Err((gdl_kind, gdl_err)) => {
                        let safe_err = redact_secrets(&gdl_err);
                        self.logs.debug(
                            "social",
                            format!(
                                "gallery-dl probe failed for {} {} ({gdl_kind:?})",
                                detected.platform.display_name(),
                                preview.post_id
                            ),
                            &safe_err,
                            None,
                        );
                        if preview.assets.is_empty() {
                            if gdl_kind == SocialErrorKind::RateLimited {
                                if let Some(host) = url::Url::parse(&preview.permalink)
                                    .ok()
                                    .and_then(|u| u.host_str().map(str::to_string))
                                {
                                    self.limiter
                                        .set_cooldown(
                                            &host,
                                            Duration::from_secs(DEFAULT_RATE_LIMIT_COOLDOWN_SECS),
                                        )
                                        .await;
                                }
                                page_error_kind = SocialErrorKind::RateLimited;
                                page_error_msg = Some(safe_err);
                            } else if gdl_kind == SocialErrorKind::ChallengeOrAntiBot
                                || (page_error_kind == SocialErrorKind::None
                                    || page_error_kind == SocialErrorKind::ParserFailure
                                    || page_error_kind == SocialErrorKind::MediaUnavailable)
                                    && gdl_kind != SocialErrorKind::ParserFailure
                            {
                                page_error_kind = gdl_kind;
                                page_error_msg = Some(safe_err);
                            }
                        }
                    }
                }
            }
        }

        // ── Step 5: Official Meta tokenless oEmbed API (supplementary preview metadata ONLY)
        //    Never treated as original downloadable media!
        let mut oembed_not_found = false;
        if settings.social_oembed_enabled
            && !matches!(
                preview.content_type,
                SocialContentType::Story | SocialContentType::Highlight
            )
            && !matches!(
                page_error_kind,
                SocialErrorKind::RateLimited | SocialErrorKind::ChallengeOrAntiBot
            )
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
                    if preview.author_name.is_none() {
                        preview.author_name = oe.author_name;
                    }
                    if preview.thumbnail_url.is_none() {
                        preview.thumbnail_url = oe.thumbnail_url;
                    }
                    if preview.assets.is_empty() {
                        preview.resolution_method = "oembed_preview".to_string();
                    }
                }
                Err(OEmbedError::RateLimited(msg)) => {
                    preview.warnings.push(msg);
                }
                Err(OEmbedError::NotFound(_)) => {
                    oembed_not_found = true;
                    if preview.assets.is_empty()
                        && matches!(
                            page_error_kind,
                            SocialErrorKind::ParserFailure | SocialErrorKind::MediaUnavailable
                        )
                    {
                        page_error_kind = SocialErrorKind::DeletedOrNotFound;
                        page_error_msg = Some(
                            if detected.platform == SocialPlatform::Instagram
                                && embed_broken
                                && http_error_page
                            {
                                format!(
                                    "Instagram post {} could not be accessed anonymously (deleted, private, or embedding disabled).",
                                    preview.post_id
                                )
                            } else {
                                default_error_message(
                                    SocialErrorKind::DeletedOrNotFound,
                                    detected.platform,
                                )
                            },
                        );
                    }
                }
                Err(OEmbedError::NotPublicOrAuthRequired(_)) => {}
                Err(OEmbedError::Unavailable(msg)) => {
                    self.logs.debug("social", "oEmbed unavailable", msg, None);
                }
            }
        }

        // ── Step 6: Validate resolved media URLs before marking download-ready!
        if !preview.assets.is_empty() {
            self.validate_resolved_assets(detected.platform, &mut preview.assets, settings)
                .await;
            preview.media_downloadable = preview.assets.iter().any(|a| a.downloadable);
            preview.media_validated = preview.assets.iter().any(|a| a.downloadable && a.validated);
        }

        // Partial carousel honesty
        if let Some(reported) = preview.reported_media_count {
            let dl_count = preview.assets.iter().filter(|a| a.downloadable).count();
            if reported > dl_count && dl_count > 0 {
                preview.warnings.push(format!(
                    "Resolved {} of {} items; the remaining item(s) could not be retrieved publicly.",
                    dl_count, reported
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
                "Bulk profile crawling is not performed anonymously. Paste specific post, Reel, photo, or video links."
                    .into(),
            );
        }
        if preview.platform == SocialPlatform::Threads
            && preview.assets.is_empty()
            && !page_error_kind.requires_auth()
            && !matches!(
                page_error_kind,
                SocialErrorKind::DeletedOrNotFound | SocialErrorKind::RateLimited
            )
        {
            preview.warnings.push(
                "Threads did not expose downloadable media URLs in the standard public page response. IMD does not impersonate crawlers or use unofficial login-wall bypasses."
                    .into(),
            );
        }
        if preview.platform == SocialPlatform::Instagram
            && preview.assets.is_empty()
            && embed_broken
            && http_error_page
            && !oembed_not_found
            && !page_error_kind.requires_auth()
        {
            page_error_kind = SocialErrorKind::MediaUnavailable;
            page_error_msg = Some(format!(
                "Instagram returned an unavailable/error page for {}. The post may be deleted, private, restricted, or require login.",
                preview.post_id
            ));
        }

        // Final honest status & resolution_state classification
        let has_downloadable = preview.assets.iter().any(|a| a.downloadable);
        let has_validated = preview
            .assets
            .iter()
            .any(|a| a.downloadable && a.validated);

        let has_preview = preview.oembed_available
            || preview.caption.is_some()
            || preview.thumbnail_url.is_some();

        if has_downloadable {
            preview.status = SocialJobStatus::PreviewReady;
            preview.resolution_state = if has_validated {
                SocialResolutionState::DownloadReady
            } else {
                SocialResolutionState::MediaResolved
            };
            preview.media_downloadable = true;
            preview.media_validated = has_validated;
            preview.error_kind = SocialErrorKind::None;
            preview.error_message = None;
        } else if page_error_kind == SocialErrorKind::ChallengeOrAntiBot {
            preview.status = if has_preview {
                SocialJobStatus::PreviewReady
            } else {
                SocialJobStatus::Failed
            };
            preview.resolution_state = SocialResolutionState::AwaitingVerification;
            preview.media_downloadable = false;
            preview.error_kind = SocialErrorKind::ChallengeOrAntiBot;
            preview.error_message = page_error_msg
                .or_else(|| Some(default_error_message(SocialErrorKind::ChallengeOrAntiBot, detected.platform)));
        } else if page_error_kind == SocialErrorKind::RateLimited {
            preview.status = if has_preview {
                SocialJobStatus::PreviewReady
            } else {
                SocialJobStatus::Failed
            };
            preview.resolution_state = SocialResolutionState::RateLimited;
            preview.media_downloadable = false;
            preview.error_kind = SocialErrorKind::RateLimited;
            preview.error_message = page_error_msg
                .or_else(|| Some(default_error_message(SocialErrorKind::RateLimited, detected.platform)));
        } else if page_error_kind.requires_auth() {
            preview.status = SocialJobStatus::AwaitingAuthorization;
            preview.resolution_state = SocialResolutionState::LoginRequired;
            preview.media_downloadable = false;
            preview.error_kind = page_error_kind;
            preview.error_message = page_error_msg;
        } else if has_preview {
            preview.status = SocialJobStatus::PreviewReady;
            preview.resolution_state = SocialResolutionState::PreviewOnly;
            preview.media_downloadable = false;
            preview.error_kind = SocialErrorKind::MediaUnavailable;
            preview.error_message = page_error_msg.or_else(|| {
                Some(
                    "Preview metadata is available, but downloadable original media could not be retrieved through supported public methods."
                        .into(),
                )
            });
        } else if detected.is_profile_url || page_error_kind == SocialErrorKind::UnsupportedContent {
            preview.status = SocialJobStatus::Failed;
            preview.resolution_state = SocialResolutionState::Unsupported;
            preview.error_kind = if page_error_kind == SocialErrorKind::None {
                SocialErrorKind::UnsupportedContent
            } else {
                page_error_kind
            };
            preview.error_message = page_error_msg
                .or_else(|| Some(default_error_message(preview.error_kind, detected.platform)));
        } else {
            preview.status = SocialJobStatus::Failed;
            preview.resolution_state = SocialResolutionState::MediaUnavailable;
            preview.error_kind = if page_error_kind == SocialErrorKind::None {
                SocialErrorKind::MediaUnavailable
            } else {
                page_error_kind
            };
            preview.error_message = page_error_msg
                .or_else(|| Some(default_error_message(preview.error_kind, detected.platform)));
        }

        preview
    }

    async fn resolve_redirect_target(
        &self,
        url: &str,
        settings: &AppSettings,
        use_auth: bool,
    ) -> Result<(u16, String), String> {
        let parsed = validate_url_safety(url, settings.universal_allow_local_network)?;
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
            settings.network_timeout_seconds.min(20),
            settings.universal_allow_local_network,
        );
        let mut req = add_document_nav_headers(client.get(url));
        if use_auth {
            if let Some(cookie_hdr) = self.cookies.build_cookie_header_for_host(
                settings.active_social_cookie_profile_id.as_deref(),
                &host,
            ) {
                req = req.header(COOKIE, cookie_hdr);
            }
        }
        let resp = req.send().await.map_err(|e| e.to_string())?;
        Ok((resp.status().as_u16(), resp.url().to_string()))
    }

    pub async fn fetch_html_for_test(
        &self,
        url: &str,
        settings: &AppSettings,
    ) -> Result<(u16, String, String), (SocialErrorKind, String)> {
        self.fetch_html_with_mode(url, settings, false, false, "https://www.instagram.com/")
            .await
    }

    async fn fetch_html_with_mode(
        &self,
        url: &str,
        settings: &AppSettings,
        use_auth: bool,
        is_iframe: bool,
        referer: &str,
    ) -> Result<(u16, String, String), (SocialErrorKind, String)> {
        let parsed = validate_url_safety(url, settings.universal_allow_local_network)
            .map_err(|e| (SocialErrorKind::UnsupportedContent, e))?;
        let host = parsed.host_str().unwrap_or("meta").to_string();

        // Honour active per-host cooldown before acquiring a slot or sending any request.
        if let Some(rem) = self.limiter.remaining_cooldown(&host).await {
            let secs = rem.as_secs().max(1);
            return Err((
                SocialErrorKind::RateLimited,
                format!(
                    "{host} is rate-limited (HTTP 429). Wait about {secs}s before retrying."
                ),
            ));
        }

        let _permit = self
            .limiter
            .acquire(
                &host,
                settings.social_min_request_interval_ms,
                settings.social_concurrency,
            )
            .await;

        // Re-check cooldown after waiting for the semaphore in case a concurrent call hit 429.
        if let Some(rem) = self.limiter.remaining_cooldown(&host).await {
            let secs = rem.as_secs().max(1);
            return Err((
                SocialErrorKind::RateLimited,
                format!(
                    "{host} is rate-limited (HTTP 429). Wait about {secs}s before retrying."
                ),
            ));
        }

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
            let mut req = if is_iframe {
                add_iframe_nav_headers(client.get(url), referer)
            } else {
                add_document_nav_headers(client.get(url))
            };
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
                        let backoff_secs = (2u64.saturating_pow(attempt - 1)).min(10);
                        tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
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
                    .and_then(parse_retry_after_secs)
                    .unwrap_or(DEFAULT_RATE_LIMIT_COOLDOWN_SECS);
                self.limiter
                    .set_cooldown(&host, Duration::from_secs(wait_secs))
                    .await;
                return Err((
                    SocialErrorKind::RateLimited,
                    format!(
                        "{host} returned HTTP 429 (rate limited). Wait about {wait_secs}s before retrying."
                    ),
                ));
            }

            if status >= 500 && attempt < max_attempts {
                last_err = (
                    SocialErrorKind::NetworkError,
                    format!("{host} returned HTTP {status}."),
                );
                let backoff_secs = (2u64.saturating_pow(attempt - 1)).min(10);
                tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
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

    /// Pre-flight validates resolved media URLs so only genuinely downloadable resources
    /// are marked `download_ready` / `validated = true`.
    async fn validate_resolved_assets(
        &self,
        platform: SocialPlatform,
        assets: &mut [SocialMediaAsset],
        settings: &AppSettings,
    ) {
        let client = self.build_http_client(
            settings.network_timeout_seconds.min(15),
            settings.universal_allow_local_network,
        );
        let referer = platform_referer(platform);
        let origin = platform_origin(platform);

        for asset in assets.iter_mut() {
            if !asset.downloadable {
                continue;
            }
            let has_ytdlp = asset.variants.iter().any(|v| v.is_ytdlp_format);
            let url_opt = asset
                .media_url
                .clone()
                .or_else(|| asset.variants.first().and_then(|v| v.url.clone()));

            // Pure yt-dlp format-selector asset (no single direct HTTP URL — e.g. merged DASH video+audio)
            let Some(media_url) = url_opt else {
                if has_ytdlp {
                    asset.validated = true;
                    asset.downloadable = true;
                } else {
                    asset.downloadable = false;
                    asset.unavailable_reason = Some("No media URL resolved.".into());
                }
                continue;
            };

            if validate_url_safety(&media_url, settings.universal_allow_local_network).is_err()
                || is_generic_logo_url(&media_url)
            {
                asset.downloadable = false;
                asset.validated = false;
                asset.unavailable_reason = Some("Resolved URL is not a valid media file.".into());
                continue;
            }

            // Issue lightweight HEAD probe, falling back to single-byte Range GET when HEAD is rejected.
            let probe = client
                .head(&media_url)
                .header(REFERER, referer)
                .header(ORIGIN, origin)
                .send()
                .await;

            let resp_opt = match probe {
                Ok(r) if !matches!(r.status().as_u16(), 403 | 405 | 501) => Some(r),
                _ => client
                    .get(&media_url)
                    .header(REFERER, referer)
                    .header(ORIGIN, origin)
                    .header(RANGE, "bytes=0-0")
                    .send()
                    .await
                    .ok(),
            };

            let Some(resp) = resp_opt else {
                // Network hiccup during HEAD/Range probe: keep yt-dlp backed assets usable; mark direct unvalidated.
                if has_ytdlp {
                    asset.validated = true;
                }
                continue;
            };

            let status = resp.status().as_u16();
            let final_low = resp.url().as_str().to_lowercase();
            let ctype = resp
                .headers()
                .get(CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.split(';').next().unwrap_or(s).trim().to_lowercase());

            if final_low.contains("/accounts/login") || final_low.contains("/login.php") {
                asset.downloadable = false;
                asset.validated = false;
                asset.unavailable_reason = Some("Media URL redirected to a login page.".into());
                continue;
            }

            if (200..300).contains(&status) {
                let is_html_or_json = ctype.as_deref().is_some_and(|ct| {
                    ct.contains("text/html") || ct.contains("application/json")
                });
                if is_html_or_json {
                    if has_ytdlp {
                        asset.validated = true;
                    } else {
                        asset.downloadable = false;
                        asset.validated = false;
                        asset.unavailable_reason = Some(
                            "Media host returned an HTML/JSON page instead of a media file.".into(),
                        );
                    }
                    continue;
                }

                // Extract total byte size from Content-Range (206) or Content-Length (200).
                let total_size = if status == 206 {
                    resp.headers()
                        .get(CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|cr| cr.rsplit('/').next())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                } else {
                    resp.headers()
                        .get(CONTENT_LENGTH)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .filter(|&n| n > 0)
                };
                if asset.filesize_bytes.is_none() {
                    asset.filesize_bytes = total_size;
                }
                if let Some(ref ct) = ctype {
                    asset.content_type_header = Some(ct.clone());
                    let detected_fmt =
                        infer_format_from_url_or_mime(&media_url, Some(ct), &asset.original_format);
                    if !detected_fmt.is_empty() && !has_ytdlp {
                        asset.original_format = detected_fmt.clone();
                        asset.filename_hint =
                            format!("{:02}_{}.{}", asset.index, asset.media_type, detected_fmt);
                    }
                }
                asset.validated = true;
                asset.downloadable = true;
            } else if has_ytdlp {
                // yt-dlp manages its own session/range headers for DASH segments
                asset.validated = true;
                asset.downloadable = true;
            } else if matches!(status, 401 | 403 | 404 | 410) {
                asset.downloadable = false;
                asset.validated = false;
                asset.unavailable_reason = Some(format!(
                    "Media host returned HTTP {status} during validation."
                ));
            }
        }
    }

    async fn probe_with_ytdlp(
        &self,
        platform: SocialPlatform,
        permalink: &str,
        post_id: &str,
        settings: &AppSettings,
        use_auth: bool,
    ) -> Result<YtdlpSocialResult, (SocialErrorKind, String)> {
        let tools = self.deps.resolve_all_paths(settings);
        let ytdlp = tools
            .ytdlp
            .as_ref()
            .ok_or_else(|| (SocialErrorKind::ParserFailure, "yt-dlp not installed".to_string()))?;
        let caps = self.get_ytdlp_caps(ytdlp).await;
        let eph = if use_auth {
            self.cookies
                .materialize_ephemeral(settings.active_social_cookie_profile_id.as_deref())
        } else {
            None
        };

        let mut cmd = Command::new(ytdlp);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        // Isolate yt-dlp from unexpected user configs, plugins, updates, and remote components.
        push_ytdlp_isolation_args(&mut cmd, &caps);
        if caps.dump_single_json {
            cmd.arg("--dump-single-json");
        } else {
            cmd.arg("-J");
        }
        if caps.skip_download {
            cmd.arg("--skip-download");
        }
        // IMPORTANT: Do NOT pass `--no-playlist` for Instagram posts/Reels so carousel entries
        // are enumerated completely. Keep `--no-playlist` for other providers (e.g. Facebook).
        if platform != SocialPlatform::Instagram {
            cmd.arg("--no-playlist");
        }
        cmd.args(["--no-warnings", "--no-color", "--encoding", "utf-8"]);
        if caps.ignore_no_formats_error {
            cmd.arg("--ignore-no-formats-error");
        }
        if caps.socket_timeout {
            cmd.args([
                "--socket-timeout",
                &settings.network_timeout_seconds.max(10).to_string(),
            ]);
        }
        cmd.args(["--referer", platform_referer(platform)]);
        if caps.js_runtimes {
            if let Some(ref deno) = tools.deno {
                if deno.is_file() {
                    cmd.args(["--js-runtimes", &format!("deno:{}", deno.to_string_lossy())]);
                }
            }
        }
        if let Some(ref ff) = tools.ffmpeg {
            if let Some(dir) = ff.parent() {
                cmd.args(["--ffmpeg-location", &dir.to_string_lossy()]);
            }
        }
        if let Some(ref cookie_guard) = eph {
            cmd.arg("--cookies").arg(cookie_guard.path());
        }
        if !settings.proxy_url.trim().is_empty() {
            cmd.args(["--proxy", settings.proxy_url.trim()]);
        }
        cmd.arg("--")
            .arg(permalink)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let out = tokio::time::timeout(
            Duration::from_secs(settings.network_timeout_seconds.max(15) + 45),
            cmd.output(),
        )
        .await
        .map_err(|_| {
            (
                SocialErrorKind::NetworkError,
                format!("yt-dlp inspection timed out for {permalink}"),
            )
        })?
        .map_err(|e| {
            (
                SocialErrorKind::ParserFailure,
                format!("Failed to spawn yt-dlp: {e}"),
            )
        })?;

        let stderr = redact_secrets(&String::from_utf8_lossy(&out.stderr))
            .trim()
            .to_string();
        let text = String::from_utf8_lossy(&out.stdout);
        let json_line = text
            .lines()
            .rev()
            .find(|l| l.trim().starts_with('{'))
            .unwrap_or("");
        if json_line.is_empty() {
            let (kind, msg) = classify_ytdlp_error(&stderr, platform);
            return Err((kind, msg));
        }
        let info: Value = serde_json::from_str(json_line).map_err(|e| {
            (
                SocialErrorKind::ParserFailure,
                format!("Failed parsing yt-dlp JSON: {e}"),
            )
        })?;
        let parsed = parse_ytdlp_social_json(&info, post_id);
        if parsed.assets.is_empty() && (!out.status.success() || !stderr.is_empty()) {
            let (kind, msg) = classify_ytdlp_error(&stderr, platform);
            if kind != SocialErrorKind::ParserFailure {
                return Err((kind, msg));
            }
        }
        Ok(parsed)
    }

    /// Optional fallback using an already user-installed `gallery-dl` CLI binary.
    /// IMD never bundles, downloads, or copies GPL-2.0 gallery-dl code.
    async fn probe_with_user_gallerydl(
        &self,
        platform: SocialPlatform,
        permalink: &str,
        post_id: &str,
        settings: &AppSettings,
        use_auth: bool,
    ) -> Option<
        Result<
            (
                Option<String>,
                Option<String>,
                Option<String>,
                Vec<SocialMediaAsset>,
                Vec<String>,
            ),
            (SocialErrorKind, String),
        >,
    > {
        let (exe, _) = find_optional_tool("gallery-dl", None)?;
        let info = self.get_gallerydl_info(&exe).await;
        if let Some(ref ver) = info.version {
            self.logs.debug(
                "social",
                format!("Using optional gallery-dl {ver} for {} {}", platform.display_name(), post_id),
                "",
                None,
            );
        }
        let _eph = if use_auth {
            self.cookies
                .materialize_ephemeral(settings.active_social_cookie_profile_id.as_deref())
        } else {
            None
        };

        let mut cmd = Command::new(&exe);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        if info.ignore_config {
            cmd.arg("--ignore-config");
        }
        if info.no_colors {
            cmd.arg("--no-colors");
        }
        cmd.args([
            "-j",
            "-o",
            "output.jsonl=true",
            "-o",
            "output.stdout=utf-8",
            "-o",
            "output.stderr=utf-8",
            "-o",
            "downloader.ytdl.enabled=false",
        ]);
        if info.retries {
            cmd.args(["--retries", "0"]);
        }
        if info.http_timeout {
            cmd.args([
                "--http-timeout",
                &settings.network_timeout_seconds.clamp(15, 60).to_string(),
            ]);
        }
        if let Some(ref eph) = _eph {
            cmd.arg("--cookies").arg(eph.path());
        }
        if !settings.proxy_url.trim().is_empty() {
            cmd.args(["--proxy", settings.proxy_url.trim()]);
        }
        cmd.arg("--")
            .arg(permalink)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let out = match tokio::time::timeout(
            Duration::from_secs(settings.network_timeout_seconds.max(15) + 30),
            cmd.output(),
        )
        .await
        {
            Ok(Ok(o)) => o,
            Ok(Err(e)) => {
                return Some(Err((
                    SocialErrorKind::ParserFailure,
                    format!("Failed to launch gallery-dl: {e}"),
                )));
            }
            Err(_) => {
                return Some(Err((
                    SocialErrorKind::NetworkError,
                    format!("gallery-dl timed out for {}", platform.display_name()),
                )));
            }
        };

        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = redact_secrets(&String::from_utf8_lossy(&out.stderr))
            .trim()
            .to_string();
        let exit_code = out.status.code().unwrap_or(-1);
        let has_ytdlp = self.deps.resolve_all_paths(settings).ytdlp.is_some();
        let parsed = parse_gallerydl_jsonl_with_options(&stdout, platform, post_id, has_ytdlp);

        if !out.status.success() && parsed.3.is_empty() {
            let (kind, msg) = classify_gallerydl_error(&stderr, exit_code, platform);
            return Some(Err((kind, msg)));
        }
        if parsed.3.is_empty() {
            if !stderr.is_empty() {
                let (kind, msg) = classify_gallerydl_error(&stderr, exit_code, platform);
                return Some(Err((kind, msg)));
            }
            return None;
        }
        let mut warnings = parsed.4;
        if !out.status.success() {
            warnings.push(format!(
                "gallery-dl exited with status {exit_code}; some carousel items may have been omitted."
            ));
        }
        Some(Ok((parsed.0, parsed.1, parsed.2, parsed.3, warnings)))
    }
}

fn merge_parsed_metadata(
    preview: &mut SocialPostPreview,
    parsed: ParsedPublicPage,
    use_auth: bool,
    method_label: &str,
) {
    if preview.author_name.is_none() {
        preview.author_name = parsed.author_name;
    }
    if preview.username.is_none() {
        preview.username = parsed.username;
    }
    if preview.profile_image_url.is_none() {
        preview.profile_image_url = parsed.profile_image_url;
    }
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
    if let Some(rep) = parsed.reported_media_count {
        preview.reported_media_count = Some(preview.reported_media_count.unwrap_or(0).max(rep));
    }
    preview.warnings.extend(parsed.warnings);

    if !parsed.assets.is_empty() && preview.assets.is_empty() {
        preview.assets = parsed.assets;
        preview.media_downloadable = preview.assets.iter().any(|a| a.downloadable);
        preview.resolution_method = if use_auth {
            format!("authenticated_{method_label}")
        } else {
            method_label.to_string()
        };
    }
}

pub fn parse_ytdlp_social_json(info: &Value, post_id: &str) -> YtdlpSocialResult {
    let entries: Vec<&Value> = if let Some(arr) = info.get("entries").and_then(|e| e.as_array()) {
        arr.iter().collect()
    } else {
        vec![info]
    };
    let first_entry = entries.first().copied().unwrap_or(info);
    let reported_media_count = info
        .get("playlist_count")
        .and_then(|v| v.as_u64())
        .map(|n| n as usize)
        .filter(|&n| n >= entries.len() && entries.len() > 0)
        .or_else(|| (entries.len() > 1).then_some(entries.len()));

    let author = info
        .get("uploader")
        .or_else(|| info.get("channel"))
        .or_else(|| first_entry.get("uploader"))
        .or_else(|| first_entry.get("channel"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
    let caption = info
        .get("description")
        .or_else(|| first_entry.get("description"))
        .or_else(|| info.get("title"))
        .or_else(|| first_entry.get("title"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string);
    let thumb = info
        .get("thumbnail")
        .or_else(|| first_entry.get("thumbnail"))
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with("http"))
        .map(str::to_string);
    let date = info
        .get("upload_date")
        .or_else(|| first_entry.get("upload_date"))
        .and_then(|v| v.as_str())
        .map(|d| {
            if d.len() == 8 && d.chars().all(|c| c.is_ascii_digit()) {
                format!("{}-{}-{}", &d[0..4], &d[4..6], &d[6..8])
            } else {
                d.to_string()
            }
        })
        .or_else(|| {
            info.get("timestamp")
                .or_else(|| first_entry.get("timestamp"))
                .and_then(|v| v.as_i64())
                .and_then(|ts| DateTime::<Utc>::from_timestamp(ts, 0))
                .map(|dt| dt.to_rfc3339())
        });

    let mut assets = Vec::new();
    let mut warnings = Vec::new();
    let mut seen_ids = HashSet::new();

    for (idx_0, entry) in entries.iter().enumerate() {
        let idx = entry
            .get("playlist_index")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .filter(|&n| n > 0)
            .unwrap_or(idx_0 + 1);
        let id = entry
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{post_id}_{idx}"));
        let dur = entry.get("duration").and_then(|v| v.as_f64());
        let fmts = entry
            .get("formats")
            .and_then(|f| f.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]);

        // Image-only carousel entry emitted by `--ignore-no-formats-error`:
        // no video formats and no duration, highest-res original image sits in `thumbnails`.
        if fmts.is_empty() && dur.is_none() {
            if let Some(best_thumb) = pick_best_ytdlp_thumbnail(entry) {
                if !seen_ids.insert(id.clone()) {
                    continue;
                }
                let fmt = infer_format_from_url_or_mime(&best_thumb.0, None, "jpg");
                let res_lbl = match (best_thumb.1, best_thumb.2) {
                    (Some(w), Some(h)) => Some(format!("{w}×{h}")),
                    _ => None,
                };
                assets.push(SocialMediaAsset {
                    index: idx,
                    asset_id: id,
                    media_type: "image".to_string(),
                    thumbnail_url: Some(best_thumb.0.clone()),
                    media_url: Some(best_thumb.0.clone()),
                    width: best_thumb.1,
                    height: best_thumb.2,
                    duration_seconds: None,
                    resolution_label: res_lbl.clone(),
                    filesize_bytes: None,
                    original_format: fmt.clone(),
                    filename_hint: format!("{idx:02}_image.{fmt}"),
                    variants: vec![SocialMediaVariant {
                        variant_id: "yt_img".into(),
                        label: res_lbl
                            .unwrap_or_else(|| format!("Original ({})", fmt.to_uppercase())),
                        url: Some(best_thumb.0),
                        format: Some(fmt),
                        width: best_thumb.1,
                        height: best_thumb.2,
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
                    content_type_header: None,
                    is_poster_only: false,
                    unavailable_reason: None,
                    media_kind: Some("image".to_string()),
                    source_relation: None,
                    status_id: None,
                    post_permalink: None,
                    author_handle: None,
                    published_at: None,
                });
            }
            continue;
        }

        // Video entry reported with NO playable formats (never substitute thumbnail as a video!)
        if fmts.is_empty() && dur.is_some() {
            warnings.push(format!(
                "Skipped item #{idx} because yt-dlp returned no playable media stream (only a thumbnail was present)."
            ));
            continue;
        }

        if !seen_ids.insert(id.clone()) {
            continue;
        }

        let ext = entry
            .get("ext")
            .and_then(|v| v.as_str())
            .unwrap_or("mp4")
            .to_lowercase();
        let is_img = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp" | "avif" | "gif");
        let media_type = if is_img { "image" } else { "video" };
        let w = entry.get("width").and_then(|v| v.as_u64()).map(|n| n as u32);
        let h = entry.get("height").and_then(|v| v.as_u64()).map(|n| n as u32);
        let et_thumb = entry
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| thumb.clone());
        let fsize = entry
            .get("filesize")
            .or_else(|| entry.get("filesize_approx"))
            .and_then(|v| v.as_u64());

        let has_any_audio_format = fmts.iter().any(|f| {
            f.get("acodec")
                .and_then(|v| v.as_str())
                .is_some_and(|ac| ac != "none")
        });

        let mut labeled_variants = Vec::new();
        let mut fallback_variants = Vec::new();
        let mut seen_labels = HashSet::new();

        // Collect formats sorted highest resolution & bitrate first.
        let mut ranked_fmts: Vec<(u64, u64, &Value)> = fmts
            .iter()
            .map(|f| {
                let fw = f.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                let fh = f.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                let tbr = f.get("tbr").and_then(|v| v.as_f64()).unwrap_or(0.0) as u64;
                (fw * fh, tbr, f)
            })
            .collect();
        ranked_fmts.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));

        for (_, _, f) in ranked_fmts {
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

            // Skip pure audio-only streams in the video variant picker.
            if vcodec.is_none() && acodec.is_some() && !is_img {
                continue;
            }
            // Video-only DASH stream: pair with bestaudio so downloaded Reels keep sound!
            let is_video_only = vcodec.is_some() && acodec.is_none();
            let selector = if is_video_only && has_any_audio_format {
                format!("{fid}+bestaudio/{fid}/best")
            } else {
                fid.to_string()
            };
            let direct_url = (!is_video_only || !has_any_audio_format)
                .then(|| {
                    f.get("url")
                        .and_then(|v| v.as_str())
                        .filter(|u| u.starts_with("http"))
                        .map(str::to_string)
                })
                .flatten();

            let res_lbl = match (fw, fh) {
                (Some(rw), Some(rh)) => format!(
                    "{rw}×{rh} ({}{})",
                    fext.to_uppercase(),
                    if is_video_only && has_any_audio_format {
                        " + audio"
                    } else {
                        ""
                    }
                ),
                _ => format!("{} ({})", fid, fext.to_uppercase()),
            };
            if !seen_labels.insert(res_lbl.clone()) {
                continue;
            }

            let variant = SocialMediaVariant {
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
                has_audio: Some(acodec.is_some() || (is_video_only && has_any_audio_format)),
                video_codec: vcodec.clone(),
                audio_codec: acodec.clone(),
                is_ytdlp_format: true,
                ytdlp_format_id: Some(selector),
            };
            if fw.is_some() && fh.is_some() || vcodec.is_some() {
                labeled_variants.push(variant);
            } else {
                fallback_variants.push(variant);
            }
        }

        let mut variants = if !labeled_variants.is_empty() {
            labeled_variants
        } else {
            fallback_variants
        };
        variants.truncate(8);

        let direct_entry_url = (!has_any_audio_format)
            .then(|| {
                entry
                    .get("url")
                    .and_then(|v| v.as_str())
                    .filter(|u| u.starts_with("http"))
                    .map(str::to_string)
            })
            .flatten();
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
                has_audio: Some(has_any_audio_format),
                video_codec: None,
                audio_codec: None,
                is_ytdlp_format: true,
                ytdlp_format_id: Some("bestvideo+bestaudio/best".to_string()),
            });
        }

        let best_w = variants.first().and_then(|v| v.width).or(w);
        let best_h = variants.first().and_then(|v| v.height).or(h);
        let best_url = variants
            .first()
            .and_then(|v| v.url.clone())
            .or(direct_entry_url);
        let norm_fmt =
            infer_format_from_url_or_mime("", None, if ext == "jpeg" { "jpg" } else { &ext });
        assets.push(SocialMediaAsset {
            index: idx,
            asset_id: id,
            media_type: media_type.to_string(),
            thumbnail_url: et_thumb,
            media_url: best_url,
            width: best_w,
            height: best_h,
            duration_seconds: dur,
            resolution_label: match (best_w, best_h) {
                (Some(rw), Some(rh)) => Some(format!("{rw}×{rh}")),
                _ => None,
            },
            filesize_bytes: variants.first().and_then(|v| v.filesize_bytes).or(fsize),
            original_format: norm_fmt.clone(),
            filename_hint: format!("{idx:02}_{media_type}.{norm_fmt}"),
            variants,
            downloadable: true,
            validated: false,
            content_type_header: None,
            is_poster_only: false,
            unavailable_reason: None,
            media_kind: Some(media_type.to_string()),
            source_relation: None,
            status_id: None,
            post_permalink: None,
            author_handle: None,
            published_at: None,
        });
    }

    assets.sort_by_key(|a| a.index);

    YtdlpSocialResult {
        author,
        caption,
        thumbnail: thumb,
        published_at: date,
        reported_media_count,
        assets,
        warnings,
    }
}

fn pick_best_ytdlp_thumbnail(entry: &Value) -> Option<(String, Option<u32>, Option<u32>)> {
    if let Some(arr) = entry.get("thumbnails").and_then(|v| v.as_array()) {
        // Choose largest known area; fall back to the last entry (yt-dlp puts original last).
        let best = arr
            .iter()
            .filter(|t| t.get("url").and_then(|u| u.as_str()).is_some_and(|u| u.starts_with("http")))
            .enumerate()
            .max_by_key(|(i, t)| {
                let w = t.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
                let h = t.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
                (w * h, *i as u64)
            })
            .map(|(_, t)| t);
        if let Some(t) = best {
            return Some((
                t.get("url")?.as_str()?.to_string(),
                t.get("width").and_then(|v| v.as_u64()).map(|n| n as u32),
                t.get("height").and_then(|v| v.as_u64()).map(|n| n as u32),
            ));
        }
    }
    entry
        .get("thumbnail")
        .and_then(|u| u.as_str())
        .filter(|u| u.starts_with("http"))
        .map(|u| (u.to_string(), None, None))
}

/// Classifies `yt-dlp` stderr output honestly without confusing rate limits or audience gating
/// with CAPTCHA challenges.
pub fn classify_ytdlp_error(stderr: &str, platform: SocialPlatform) -> (SocialErrorKind, String) {
    let pname = platform.display_name();
    let low = stderr.to_lowercase();
    if low.is_empty() {
        return (
            SocialErrorKind::ParserFailure,
            format!("yt-dlp returned no metadata for {pname}."),
        );
    }
    if low.contains("http redirect to challenge")
        || low.contains("/checkpoint")
        || low.contains("/challenge")
        || low.contains("verify you are human")
        || low.contains("verify you're human")
        || low.contains("confirm you're human")
        || low.contains("challenge_required")
    {
        return (
            SocialErrorKind::ChallengeOrAntiBot,
            default_error_message(SocialErrorKind::ChallengeOrAntiBot, platform),
        );
    }
    if low.contains("http error 429") || low.contains("too many requests") {
        return (
            SocialErrorKind::RateLimited,
            default_error_message(SocialErrorKind::RateLimited, platform),
        );
    }
    if low.contains("rate-limit reached or login required") {
        return (
            SocialErrorKind::LoginRequired,
            format!(
                "{pname} reported that the requested content is unavailable (rate-limit reached or login required). Wait briefly or retry with your own authorized session."
            ),
        );
    }
    if low.contains("this content isn't available to everyone")
        || low.contains("this content isn\u{2019}t available to everyone")
        || low.contains("can't be seen by certain audiences")
        || low.contains("age-restricted")
    {
        return (
            SocialErrorKind::AuthorizedFollowerRequired,
            format!(
                "{pname} reports this content isn't available to everyone (audience-restricted or login-gated). Open it in your browser to verify access, or retry with your own authorized session."
            ),
        );
    }
    if low.contains("this account is private")
        || low.contains("private account")
        || low.contains("only visible to followers")
    {
        return (
            SocialErrorKind::PrivateContent,
            default_error_message(SocialErrorKind::PrivateContent, platform),
        );
    }
    if low.contains("login required")
        || low.contains("need to log in")
        || low.contains("sign in to view")
        || low.contains("you need to log in")
        || low.contains("use --cookies")
        || low.contains("cookies-from-browser")
        || low.contains("http redirect to login")
    {
        return (
            SocialErrorKind::LoginRequired,
            default_error_message(SocialErrorKind::LoginRequired, platform),
        );
    }
    if low.contains("not available in your country") || low.contains("geo-restricted") {
        return (
            SocialErrorKind::GeoRestricted,
            default_error_message(SocialErrorKind::GeoRestricted, platform),
        );
    }
    if low.contains("http error 404")
        || low.contains("not found")
        || low.contains("has been deleted")
        || low.contains("does not exist")
        || low.contains("doesn't exist")
        || low.contains("no longer available")
    {
        return (
            SocialErrorKind::DeletedOrNotFound,
            default_error_message(SocialErrorKind::DeletedOrNotFound, platform),
        );
    }
    if low.contains("unsupported url") {
        return (
            SocialErrorKind::UnsupportedContent,
            default_error_message(SocialErrorKind::UnsupportedContent, platform),
        );
    }
    let last_line = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("yt-dlp failed.");
    (SocialErrorKind::ParserFailure, redact_secrets(last_line))
}

/// Classifies `gallery-dl` stderr and exit bitmask (4 = extraction/download error, 16 = auth error).
pub fn classify_gallerydl_error(
    stderr: &str,
    exit_code: i32,
    platform: SocialPlatform,
) -> (SocialErrorKind, String) {
    let low = stderr.to_lowercase();
    if low.contains("http redirect to challenge")
        || low.contains("challengeerror")
        || low.contains("/checkpoint")
        || low.contains("/challenge")
        || low.contains("verify you are human")
    {
        return (
            SocialErrorKind::ChallengeOrAntiBot,
            default_error_message(SocialErrorKind::ChallengeOrAntiBot, platform),
        );
    }
    if low.contains("'429 ") || low.contains("too many requests") || low.contains("rate limit") {
        return (
            SocialErrorKind::RateLimited,
            default_error_message(SocialErrorKind::RateLimited, platform),
        );
    }
    if low.contains("this account is private") || low.contains("private account") {
        return (
            SocialErrorKind::PrivateContent,
            default_error_message(SocialErrorKind::PrivateContent, platform),
        );
    }
    if low.contains("http redirect to login")
        || low.contains("login required")
        || low.contains("could not authenticate")
        || (exit_code > 0 && (exit_code & 16) != 0)
    {
        return (
            SocialErrorKind::LoginRequired,
            default_error_message(SocialErrorKind::LoginRequired, platform),
        );
    }
    if low.contains("'404 ") || low.contains("not found") || low.contains("does not exist") {
        return (
            SocialErrorKind::DeletedOrNotFound,
            default_error_message(SocialErrorKind::DeletedOrNotFound, platform),
        );
    }
    if low.contains("unsupported url") || low.contains("noextractorerror") {
        return (
            SocialErrorKind::UnsupportedContent,
            default_error_message(SocialErrorKind::UnsupportedContent, platform),
        );
    }
    let last_line = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .map(redact_secrets)
        .unwrap_or_else(|| format!("gallery-dl exited with status {exit_code}."));
    (SocialErrorKind::ParserFailure, last_line)
}

#[cfg(test)]
fn parse_gallerydl_jsonl(
    stdout: &str,
    platform: SocialPlatform,
    post_id: &str,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Vec<SocialMediaAsset>,
) {
    let r = parse_gallerydl_jsonl_with_options(stdout, platform, post_id, true);
    (r.0, r.1, r.2, r.3)
}

fn parse_gallerydl_jsonl_with_options(
    stdout: &str,
    _platform: SocialPlatform,
    post_id: &str,
    has_ytdlp: bool,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Vec<SocialMediaAsset>,
    Vec<String>,
) {
    let mut author: Option<String> = None;
    let mut caption: Option<String> = None;
    let mut published_at: Option<String> = None;
    let mut assets = Vec::new();
    let mut warnings = Vec::new();
    let mut seen_urls = HashSet::new();
    let mut seen_asset_ids = HashSet::new();

    for line in stdout.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with('[') {
            continue;
        }
        let Ok(Value::Array(parts)) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(kind) = parts.first().and_then(|v| v.as_i64()) else {
            continue;
        };
        if kind == 2 {
            if let Some(meta) = parts.get(1).and_then(|v| v.as_object()) {
                if author.is_none() {
                    author = meta
                        .get("username")
                        .or_else(|| meta.get("fullname"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string);
                }
                if caption.is_none() {
                    caption = meta
                        .get("description")
                        .or_else(|| meta.get("caption"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string);
                }
                if published_at.is_none() {
                    published_at = meta
                        .get("date")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                }
            }
        } else if kind == 3 {
            let Some(raw_url) = parts.get(1).and_then(|v| v.as_str()) else {
                continue;
            };
            let is_ytdl_ref = raw_url.starts_with("ytdl:");
            let url = if is_ytdl_ref {
                raw_url.trim_start_matches("ytdl:")
            } else {
                raw_url
            };
            if !url.starts_with("http") {
                continue;
            }
            if is_ytdl_ref && !has_ytdlp {
                warnings.push(
                    "gallery-dl referenced a video item via yt-dlp, but yt-dlp is not installed."
                        .to_string(),
                );
                continue;
            }
            if !seen_urls.insert(url.to_string()) {
                continue;
            }
            let meta = parts.get(2).and_then(|v| v.as_object());
            let ext = meta
                .and_then(|m| m.get("extension"))
                .and_then(|v| v.as_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_else(|| {
                    if is_ytdl_ref {
                        "mp4".to_string()
                    } else {
                        infer_format_from_url_or_mime(url, None, "jpg")
                    }
                });
            let norm_ext = if ext == "jpeg" { "jpg".to_string() } else { ext };
            let is_video =
                is_ytdl_ref || matches!(norm_ext.as_str(), "mp4" | "webm" | "mov" | "mkv");
            let media_type = if is_video { "video" } else { "image" };
            let w = meta
                .and_then(|m| m.get("width"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let h = meta
                .and_then(|m| m.get("height"))
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let idx = meta
                .and_then(|m| m.get("num"))
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .filter(|&n| n > 0)
                .unwrap_or(assets.len() + 1);
            let raw_id = meta.and_then(|m| {
                m.get("shortcode")
                    .or_else(|| m.get("media_id"))
                    .or_else(|| m.get("post_id"))
                    .and_then(|v| {
                        v.as_str()
                            .map(str::to_string)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })
            });
            let asset_id = raw_id
                .map(|id| {
                    if id.contains('_') {
                        id
                    } else {
                        format!("{id}_{idx}")
                    }
                })
                .unwrap_or_else(|| format!("{post_id}_{idx}"));
            if !seen_asset_ids.insert(asset_id.clone()) {
                continue;
            }
            let res_lbl = match (w, h) {
                (Some(rw), Some(rh)) if rw > 0 && rh > 0 => Some(format!("{rw}×{rh}")),
                _ => None,
            };
            assets.push(SocialMediaAsset {
                index: idx,
                asset_id,
                media_type: media_type.to_string(),
                thumbnail_url: (!is_video).then(|| url.to_string()),
                media_url: (!is_ytdl_ref).then(|| url.to_string()),
                width: w,
                height: h,
                duration_seconds: None,
                resolution_label: res_lbl.clone(),
                filesize_bytes: None,
                original_format: norm_ext.clone(),
                filename_hint: format!("{idx:02}_{media_type}.{norm_ext}"),
                variants: vec![SocialMediaVariant {
                    variant_id: format!("gdl_{idx}"),
                    label: res_lbl
                        .unwrap_or_else(|| format!("Original ({})", norm_ext.to_uppercase())),
                    url: (!is_ytdl_ref).then(|| url.to_string()),
                    format: Some(norm_ext),
                    width: w,
                    height: h,
                    bitrate_kbps: None,
                    filesize_bytes: None,
                    has_audio: None,
                    video_codec: None,
                    audio_codec: None,
                    is_ytdlp_format: is_ytdl_ref,
                    ytdlp_format_id: is_ytdl_ref.then(|| "bestvideo+bestaudio/best".to_string()),
                }],
                downloadable: true,
                validated: false,
                content_type_header: None,
                is_poster_only: false,
                unavailable_reason: None,
                media_kind: Some(media_type.to_string()),
                source_relation: None,
                status_id: None,
                post_permalink: None,
                author_handle: None,
                published_at: None,
            });
        }
    }

    assets.sort_by_key(|a| a.index);
    for (pos, a) in assets.iter_mut().enumerate() {
        a.index = pos + 1;
        a.filename_hint = format!("{:02}_{}.{}", a.index, a.media_type, a.original_format);
    }

    (author, caption, published_at, assets, warnings)
}

fn default_error_message(kind: SocialErrorKind, platform: SocialPlatform) -> String {
    let pname = platform.display_name();
    match kind {
        SocialErrorKind::LoginRequired => {
            format!("This content requires a {pname} login. Sign in using your own browser, then retry.")
        }
        SocialErrorKind::PrivateContent => {
            format!("This {pname} content is private. Only authorized followers can access it.")
        }
        SocialErrorKind::AuthorizedFollowerRequired => {
            format!("This {pname} content requires an authorized account to view.")
        }
        SocialErrorKind::DeletedOrNotFound => {
            format!("This {pname} post was deleted, made private, or could not be found.")
        }
        SocialErrorKind::RateLimited => {
            format!("{pname} temporarily rate-limited this request (HTTP 429). Wait and retry; login is not required.")
        }
        SocialErrorKind::GeoRestricted => {
            format!("This {pname} content is geographically restricted in your region.")
        }
        SocialErrorKind::ChallengeOrAntiBot => {
            format!(
                "{pname} has temporarily restricted automated access to this post. Open it in your browser and complete any verification requested by {pname}. You can then retry using your own authorized session."
            )
        }
        SocialErrorKind::UnsupportedContent => {
            format!("This {pname} URL or content type is not supported.")
        }
        SocialErrorKind::NetworkError => {
            format!("A network error occurred while contacting {pname}. Check your connection and retry.")
        }
        SocialErrorKind::MediaUnavailable => {
            format!("No downloadable original media could be retrieved from {pname} through supported public methods.")
        }
        SocialErrorKind::ParserFailure | SocialErrorKind::None => {
            format!("{pname} returned a public page whose media structure could not be parsed. Retry or update yt-dlp.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ytdlp_parser_pairs_dash_video_with_bestaudio_and_extracts_images() {
        let reel_json = serde_json::json!({
            "id": "Dbi_MeVOphM",
            "uploader": "Creator",
            "description": "Test Reel",
            "timestamp": 1785693007,
            "width": 1080,
            "height": 1920,
            "ext": "mp4",
            "formats": [
                { "format_id": "1", "ext": "mp4", "url": "https://cdn.example.com/1.mp4" },
                { "format_id": "dash-audio", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.5", "tbr": 65.0 },
                { "format_id": "dash-720v", "ext": "mp4", "width": 720, "height": 1280, "vcodec": "vp09", "acodec": "none", "tbr": 940.0 },
                { "format_id": "dash-1080v", "ext": "mp4", "width": 1080, "height": 1920, "vcodec": "vp09", "acodec": "none", "tbr": 1414.0 }
            ]
        });
        let yt = parse_ytdlp_social_json(&reel_json, "Dbi_MeVOphM");
        assert_eq!(yt.author.as_deref(), Some("Creator"));
        assert_eq!(yt.caption.as_deref(), Some("Test Reel"));
        assert!(yt.published_at.is_some());
        assert_eq!(yt.assets.len(), 1);
        assert_eq!(yt.assets[0].variants[0].width, Some(1080));
        assert_eq!(
            yt.assets[0].variants[0].ytdlp_format_id.as_deref(),
            Some("dash-1080v+bestaudio/dash-1080v/best")
        );
        assert_eq!(yt.assets[0].variants[0].has_audio, Some(true));
        // Unnamed format "1" must be dropped when real labeled formats exist.
        assert!(yt.assets[0].variants.iter().all(|v| v.variant_id != "yt_1"));

        // Carousel image entry with no formats + partial playlist_count + skipped video-without-format
        let carousel_json = serde_json::json!({
            "id": "CAR1",
            "playlist_count": 3,
            "entries": [
                {
                    "id": "img1",
                    "playlist_index": 2,
                    "thumbnails": [
                        { "url": "https://cdn.example.com/small.jpg", "width": 320, "height": 320 },
                        { "url": "https://cdn.example.com/orig.webp", "width": 1080, "height": 1350 }
                    ]
                },
                {
                    "id": "vid_no_stream",
                    "playlist_index": 1,
                    "duration": 9.5,
                    "thumbnails": [
                        { "url": "https://cdn.example.com/cover.jpg", "width": 1080, "height": 1920 }
                    ],
                    "formats": []
                }
            ]
        });
        let car = parse_ytdlp_social_json(&carousel_json, "CAR1");
        assert_eq!(car.reported_media_count, Some(3));
        assert_eq!(car.assets.len(), 1);
        assert_eq!(car.assets[0].media_type, "image");
        assert_eq!(car.assets[0].index, 2);
        assert_eq!(car.assets[0].original_format, "webp");
        assert_eq!(
            car.assets[0].media_url.as_deref(),
            Some("https://cdn.example.com/orig.webp")
        );
        assert_eq!(car.warnings.len(), 1);
    }

    #[test]
    fn gallerydl_jsonl_parser_extracts_carousel_items() {
        let out = r#"
[2, {"username": "demo", "description": "Gallery post", "date": "2026-12-01 10:00:00"}]
[3, "https://cdn.example.com/1.jpg", {"extension": "jpg", "width": 1080, "height": 1080, "media_id": "111"}]
[3, "https://cdn.example.com/1.jpg", {"extension": "jpg", "width": 1080, "height": 1080, "media_id": "111"}]
[3, "ytdl:https://www.instagram.com/reel/ABC/", {"extension": "mp4", "width": 720, "height": 1280, "shortcode": "ABC"}]
"#;
        let (author, caption, date, assets) =
            parse_gallerydl_jsonl(out, SocialPlatform::Instagram, "G1");
        assert_eq!(author.as_deref(), Some("demo"));
        assert_eq!(caption.as_deref(), Some("Gallery post"));
        assert_eq!(date.as_deref(), Some("2026-12-01 10:00:00"));
        assert_eq!(assets.len(), 2);
        assert_eq!(assets[0].media_type, "image");
        assert_eq!(assets[1].media_type, "video");
        assert!(assets[1].variants[0].is_ytdlp_format);
    }

    #[test]
    fn classifies_ytdlp_and_gallerydl_errors_and_retry_after() {
        let (k1, _) = classify_ytdlp_error(
            "ERROR: [Instagram] DhT4mBCRdhe: This content isn't available to everyone: It can't be seen by certain audiences.",
            SocialPlatform::Instagram,
        );
        assert_eq!(k1, SocialErrorKind::AuthorizedFollowerRequired);
        let (k2, _) = classify_ytdlp_error("ERROR: HTTP Error 429: Too Many Requests", SocialPlatform::Instagram);
        assert_eq!(k2, SocialErrorKind::RateLimited);
        let (k3, _) = classify_ytdlp_error("ERROR: HTTP redirect to challenge page", SocialPlatform::Instagram);
        assert_eq!(k3, SocialErrorKind::ChallengeOrAntiBot);
        let (g1, _) = classify_gallerydl_error("[instagram][error] HttpError: '429 Too Many Requests'", 4, SocialPlatform::Instagram);
        assert_eq!(g1, SocialErrorKind::RateLimited);
        let (g2, _) = classify_gallerydl_error("[instagram][error] AbortExtraction: HTTP redirect to challenge page", 4, SocialPlatform::Instagram);
        assert_eq!(g2, SocialErrorKind::ChallengeOrAntiBot);
        let (g3, _) = classify_gallerydl_error("", 16, SocialPlatform::Instagram);
        assert_eq!(g3, SocialErrorKind::LoginRequired);
        assert_eq!(parse_retry_after_secs("45"), Some(45));
        assert_eq!(parse_retry_after_secs("1"), Some(MIN_RATE_LIMIT_COOLDOWN_SECS));
        assert_eq!(parse_retry_after_secs("9999"), Some(MAX_RATE_LIMIT_COOLDOWN_SECS));
    }

    #[tokio::test]
    async fn adaptive_host_limiter_throttles_on_429_and_recovers() {
        let limiter = SocialHostLimiter::new();
        let p = limiter.acquire("example.test", 250, 4).await;
        drop(p);
        assert_eq!(limiter.effective_limit("example.test", 4).await, 4);
        limiter.record_throttle("example.test", true).await;
        assert_eq!(limiter.effective_limit("example.test", 4).await, 2);
        limiter.record_throttle("example.test", true).await;
        assert_eq!(limiter.effective_limit("example.test", 4).await, 1);
        for _ in 0..5 {
            limiter.record_success("example.test", Duration::from_millis(120)).await;
        }
        assert_eq!(limiter.effective_limit("example.test", 4).await, 2);
    }
}
