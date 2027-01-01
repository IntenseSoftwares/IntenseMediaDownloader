//! Unified Public Social Media Downloader module (Instagram, Threads, Facebook).
//!
//! Strict principles:
//! - Public content is ALWAYS attempted anonymously first — no Meta login, cookies,
//!   API keys, or developer credentials are ever required for public links.
//! - Login/session authentication is offered ONLY when genuine authentication
//!   evidence is returned (never for HTTP 429 rate limits or parser failures).
//! - Expiring signed CDN URLs are never persisted permanently in SQLite or sidecar metadata.
//! - Uses the application's single centralized `JobScheduler` and existing `converter` engine.

pub mod adapter;
pub mod combine;
pub mod generic_adapter;
pub mod html_parser;
pub mod oembed;
pub mod providers;
pub mod service;
pub mod url;
pub mod x_provider;

use crate::converter::registry::ConversionOptions;
use crate::models::{utc_now_iso, ConflictPolicy};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocialPlatform {
    Instagram,
    Threads,
    Facebook,
    X,
    GenericWeb,
}

impl SocialPlatform {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Instagram => "instagram",
            Self::Threads => "threads",
            Self::Facebook => "facebook",
            Self::X => "x",
            Self::GenericWeb => "generic_web",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Instagram => "Instagram",
            Self::Threads => "Threads",
            Self::Facebook => "Facebook",
            Self::X => "X",
            Self::GenericWeb => "Public Media Page",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SocialContentType {
    Reel,
    Video,
    Image,
    Carousel,
    Album,
    TextPost,
    Profile,
    Story,
    Highlight,
    #[default]
    Post,
}

impl SocialContentType {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Reel => "Reel",
            Self::Video => "Video",
            Self::Image => "Image",
            Self::Carousel => "Carousel",
            Self::Album => "Album",
            Self::TextPost => "Text Post",
            Self::Profile => "Profile",
            Self::Story => "Story",
            Self::Highlight => "Highlight",
            Self::Post => "Post",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SocialErrorKind {
    #[default]
    None,
    LoginRequired,
    PrivateContent,
    AuthorizedFollowerRequired,
    DeletedOrNotFound,
    UnsupportedContent,
    NetworkError,
    RateLimited,
    GeoRestricted,
    ChallengeOrAntiBot,
    ParserFailure,
    MediaUnavailable,
}

impl SocialErrorKind {
    pub fn requires_auth(&self) -> bool {
        matches!(
            self,
            Self::LoginRequired | Self::PrivateContent | Self::AuthorizedFollowerRequired
        )
    }

    pub fn is_challenge(&self) -> bool {
        matches!(self, Self::ChallengeOrAntiBot)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SocialResolutionState {
    #[default]
    PostIdentified,
    PreviewOnly,
    MediaResolved,
    DownloadReady,
    AwaitingVerification,
    LoginRequired,
    RateLimited,
    Unsupported,
    MediaUnavailable,
}

impl SocialResolutionState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PostIdentified => "post_identified",
            Self::PreviewOnly => "preview_only",
            Self::MediaResolved => "media_resolved",
            Self::DownloadReady => "download_ready",
            Self::AwaitingVerification => "awaiting_verification",
            Self::LoginRequired => "login_required",
            Self::RateLimited => "rate_limited",
            Self::Unsupported => "unsupported",
            Self::MediaUnavailable => "media_unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SocialJobStatus {
    Resolving,
    PreviewReady,
    AwaitingAuthorization,
    #[default]
    Pending,
    Downloading,
    Converting,
    Verifying,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl SocialJobStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Resolving => "resolving",
            Self::PreviewReady => "preview_ready",
            Self::AwaitingAuthorization => "awaiting_authorization",
            Self::Pending => "pending",
            Self::Downloading => "downloading",
            Self::Converting => "converting",
            Self::Verifying => "verifying",
            Self::Paused => "paused",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Resolving
                | Self::Pending
                | Self::Downloading
                | Self::Converting
                | Self::Verifying
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialMediaVariant {
    pub variant_id: String,
    pub label: String,
    /// Ephemeral direct media URL — stripped before persisting long-term in SQLite or sidecars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub format: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bitrate_kbps: Option<f64>,
    pub filesize_bytes: Option<u64>,
    pub has_audio: Option<bool>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    #[serde(default)]
    pub is_ytdlp_format: bool,
    pub ytdlp_format_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialMediaAsset {
    pub index: usize,
    pub asset_id: String,
    /// "image" | "video"
    pub media_type: String,
    pub thumbnail_url: Option<String>,
    /// Ephemeral download URL resolved at runtime — never persisted permanently as a source of truth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_seconds: Option<f64>,
    pub resolution_label: Option<String>,
    pub filesize_bytes: Option<u64>,
    pub original_format: String,
    pub filename_hint: String,
    #[serde(default)]
    pub variants: Vec<SocialMediaVariant>,
    /// True if a direct downloadable URL or yt-dlp format was actually resolved anonymously / via authorized session.
    #[serde(default)]
    pub downloadable: bool,
    /// True after a pre-flight validation confirmed the asset URL is a real downloadable media resource.
    #[serde(default)]
    pub validated: bool,
    /// Verified MIME type returned by the media host during pre-flight validation (when available).
    #[serde(default)]
    pub content_type_header: Option<String>,
    /// True if this URL is only a poster/cover thumbnail rather than the original media file.
    #[serde(default)]
    pub is_poster_only: bool,
    #[serde(default)]
    pub unavailable_reason: Option<String>,
    /// Refined media classification ("image" | "video" | "gif") when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_kind: Option<String>,
    /// Relationship to target profile/post ("original" | "repost" | "quote" | "reply").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_relation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_permalink: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_handle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<String>,
}

impl SocialMediaAsset {
    pub fn dedup_key(&self, platform: SocialPlatform, post_id: &str) -> String {
        format!("social:{}:{}:{}", platform.as_str(), post_id, self.asset_id)
    }

    pub fn stripped_for_cache(&self) -> Self {
        let mut clone = self.clone();
        // Strip potentially expiring signed media URLs before writing to persistent cache.
        clone.media_url = None;
        clone.variants = clone
            .variants
            .into_iter()
            .map(|mut v| {
                v.url = None;
                v
            })
            .collect();
        clone
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialPostPreview {
    pub platform: SocialPlatform,
    pub content_type: SocialContentType,
    pub post_id: String,
    pub original_url: String,
    pub permalink: String,
    pub author_name: Option<String>,
    pub username: Option<String>,
    pub profile_image_url: Option<String>,
    pub caption: Option<String>,
    pub published_at: Option<String>,
    pub thumbnail_url: Option<String>,
    /// Total count reported by platform metadata (may exceed `assets.len()` if partial).
    pub reported_media_count: Option<usize>,
    #[serde(default)]
    pub assets: Vec<SocialMediaAsset>,
    /// Official oEmbed HTML snippet (kept solely for safe metadata inspection; never executed in WebView).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oembed_provider_url: Option<String>,
    #[serde(default)]
    pub oembed_available: bool,
    #[serde(default)]
    pub resolution_method: String,
    #[serde(default)]
    pub used_authenticated_session: bool,
    #[serde(default)]
    pub status: SocialJobStatus,
    #[serde(default)]
    pub resolution_state: SocialResolutionState,
    #[serde(default)]
    pub media_validated: bool,
    #[serde(default)]
    pub error_kind: SocialErrorKind,
    pub error_message: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub media_downloadable: bool,
    #[serde(default)]
    pub from_cache: bool,
    #[serde(default = "utc_now_iso")]
    pub resolved_at: String,
}

impl SocialPostPreview {
    pub fn stripped_for_cache(&self) -> Self {
        let mut clone = self.clone();
        clone.assets = clone.assets.iter().map(|a| a.stripped_for_cache()).collect();
        clone
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialDetectedUrl {
    pub raw_url: String,
    pub normalized_url: String,
    pub platform: SocialPlatform,
    pub content_type: SocialContentType,
    pub post_id: String,
    pub username: Option<String>,
    pub is_short_link: bool,
    pub is_profile_url: bool,
    pub unsupported_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialResolveBatchResult {
    pub detected: Vec<SocialDetectedUrl>,
    pub previews: Vec<SocialPostPreview>,
    pub unsupported_urls: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SocialOutputStrategy {
    #[default]
    Separate,
    ZipPackage,
    CombinePdf,
    CombineContactSheet,
    CombineVideo,
    CombineAnimatedGif,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialItemDownloadSpec {
    pub post_permalink: String,
    pub platform: SocialPlatform,
    pub post_id: String,
    pub author_name: Option<String>,
    pub username: Option<String>,
    pub caption: Option<String>,
    pub published_at: Option<String>,
    pub asset_index: usize,
    pub asset_id: String,
    pub media_type: String,
    pub original_format: String,
    pub filename_hint: String,
    /// Optional chosen resolution / variant ID.
    pub variant_id: Option<String>,
    /// "original" or normalized conversion target (e.g. "jpg", "png", "webp", "mp4", "mp3").
    pub target_format: String,
    #[serde(default)]
    pub conversion_options: Option<ConversionOptions>,
    /// Per-item download URL resolved in preview (also kept fresh in memory and refreshed if expired).
    pub ephemeral_url: Option<String>,
    pub is_ytdlp_source: bool,
    pub ytdlp_format_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialBatchRequest {
    pub items: Vec<SocialItemDownloadSpec>,
    pub strategy: SocialOutputStrategy,
    pub retain_individual_files: bool,
    pub destination_dir: Option<String>,
    pub folder_template: Option<String>,
    pub conflict_policy: Option<ConflictPolicy>,
    pub save_metadata_sidecar: Option<bool>,
    pub package_name: Option<String>,
    pub allow_reencode_combine: bool,
    pub use_authenticated_session: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialDownloadJob {
    pub job_id: String,
    pub session_id: String,
    pub batch_id: Option<String>,
    pub platform: SocialPlatform,
    pub post_id: String,
    pub asset_id: String,
    pub asset_index: usize,
    pub permalink: String,
    pub author_label: String,
    pub caption_snippet: Option<String>,
    pub published_at: Option<String>,
    pub media_type: String,
    pub original_format: String,
    pub target_format: String,
    pub variant_id: Option<String>,
    pub ytdlp_format_id: Option<String>,
    pub is_ytdlp_source: bool,
    pub conversion_options_json: Option<String>,
    pub destination_dir: String,
    pub folder_template: String,
    pub filename_hint: String,
    pub conflict_policy: ConflictPolicy,
    pub save_metadata_sidecar: bool,
    pub use_authenticated_session: bool,
    pub status: SocialJobStatus,
    pub error_kind: SocialErrorKind,
    pub error_message: Option<String>,
    pub progress_percent: f64,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_text: String,
    pub output_path: Option<String>,
    pub tool_used: Option<String>,
    pub mode_note: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub retries_used: u32,
    pub refreshed_url_once: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialBatchRecord {
    pub batch_id: String,
    pub strategy: SocialOutputStrategy,
    pub package_name: String,
    pub destination_dir: String,
    pub retain_individual_files: bool,
    pub allow_reencode_combine: bool,
    pub child_job_ids: Vec<String>,
    pub status: SocialJobStatus,
    pub combined_output_path: Option<String>,
    pub error_message: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialEnqueueResult {
    pub batch: Option<SocialBatchRecord>,
    pub jobs: Vec<SocialDownloadJob>,
    pub skipped_duplicates: usize,
    pub warnings: Vec<String>,
}
