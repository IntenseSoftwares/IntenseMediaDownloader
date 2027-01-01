//! Normalized serde-serializable domain models for Intense Media Downloader.
//! Preserves full backward compatibility with SpotifYT's serialized SQLite manifests and jobs.

use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use uuid::Uuid;

pub fn utc_now_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

pub fn new_id(prefix: &str) -> String {
    let raw = Uuid::new_v4().simple().to_string();
    format!("{prefix}_{}", &raw[..12])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DownloadMode {
    #[default]
    Audio,
    Video,
}

/// Immutable audio-matching strategy determined strictly from the original submission source.
/// Never inferred later from a mutable download URL discovered during resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AudioResolutionStrategy {
    /// Direct YouTube / YouTube Music audio inputs routed exclusively to the Aeri resolver.
    #[serde(rename = "direct_youtube_aeri")]
    DirectYouTubeAeri,
    /// Spotify (and Spotify-style structured metadata) routed exclusively to the original Spotify-to-YTM matcher.
    #[serde(rename = "spotify_legacy")]
    SpotifyLegacy,
    /// Direct non-YouTube, non-Spotify audio URLs (e.g. SoundCloud, Bandcamp, archive.org).
    #[serde(rename = "direct_url")]
    DirectUrl,
    /// Explicit user-requested Direct Download for Audio mode.
    /// Uses the exact submitted HTTP/HTTPS URL as-is and strictly bypasses Aeri, Spotify,
    /// search, metadata enrichment, duplicate skipping, and saved approved-source overrides.
    #[serde(rename = "direct_source_audio")]
    DirectSourceAudio,
    /// Video-mode downloads (never routed through audio matching resolvers).
    #[serde(rename = "video_pipeline")]
    VideoPipeline,
}

impl AudioResolutionStrategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::DirectYouTubeAeri => "DirectYouTubeAeri",
            Self::SpotifyLegacy => "SpotifyLegacy",
            Self::DirectUrl => "DirectUrl",
            Self::DirectSourceAudio => "DirectSourceAudio",
            Self::VideoPipeline => "VideoPipeline",
        }
    }
}

/// Determine the immutable audio resolution strategy from the originating provider and media mode.
pub fn classify_audio_resolution_strategy(
    origin_provider: &str,
    media_mode: DownloadMode,
    track: &TrackMetadata,
) -> AudioResolutionStrategy {
    if media_mode == DownloadMode::Video {
        return AudioResolutionStrategy::VideoPipeline;
    }
    let norm = origin_provider.trim().to_ascii_lowercase();
    match norm.as_str() {
        "spotify" | "search" => AudioResolutionStrategy::SpotifyLegacy,
        "youtube" | "youtube_music" => AudioResolutionStrategy::DirectYouTubeAeri,
        "local_csv" | "local_json" | "local_m3u" | "local_file" => {
            if track.source_ids.contains_key("spotify") {
                AudioResolutionStrategy::SpotifyLegacy
            } else if track.source_url.as_deref().is_some_and(|u| {
                let low = u.to_ascii_lowercase();
                low.contains("youtube.com") || low.contains("youtu.be")
            }) {
                AudioResolutionStrategy::DirectYouTubeAeri
            } else {
                AudioResolutionStrategy::SpotifyLegacy
            }
        }
        "soundcloud" | "internet_archive" | "bandcamp" | "jamendo" | "direct_url" | "direct" => {
            AudioResolutionStrategy::DirectUrl
        }
        _ => {
            // Defensive fallback only for empty/unknown providers on legacy objects.
            if track.source_ids.contains_key("spotify")
                || track
                    .source_url
                    .as_deref()
                    .is_some_and(|u| u.to_ascii_lowercase().contains("spotify.com"))
            {
                AudioResolutionStrategy::SpotifyLegacy
            } else if track.source_ids.contains_key("youtube")
                || track.source_url.as_deref().is_some_and(|u| {
                    let low = u.to_ascii_lowercase();
                    low.contains("youtube.com") || low.contains("youtu.be")
                })
            {
                AudioResolutionStrategy::DirectYouTubeAeri
            } else if track.source_url.is_some() {
                AudioResolutionStrategy::DirectUrl
            } else {
                AudioResolutionStrategy::SpotifyLegacy
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResourceType {
    Track,
    Album,
    Playlist,
    Channel,
    ChannelReleases,
    ChannelPlaylists,
    ChannelVideos,
    ChannelShorts,
    ChannelStreams,
    Artist,
    Episode,
    Show,
    DirectUrl,
    Search,
    LocalFile,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MetadataFreshness {
    Current,
    Cached,
    Stale,
    Partial,
    Imported,
    #[default]
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StageStatus {
    #[default]
    Pending,
    Ready,
    Running,
    Done,
    Skipped,
    NeedsReview,
    NeedsAuthorization,
    Failed,
    Cancelled,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MusicMediaClass {
    /// Explicitly identified by InnerTube as `MUSIC_VIDEO_TYPE_ATV`.
    OfficialArtTrack,
    /// Returned by a validated YouTube Music Songs-filter search with missing MVT.
    /// Never falsely labeled as `MUSIC_VIDEO_TYPE_ATV`.
    YtmCatalogueSong,
    /// Explicitly identified as `MUSIC_VIDEO_TYPE_OMV` or `MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC`.
    OfficialMusicVideo,
    /// Explicitly identified as `MUSIC_VIDEO_TYPE_UGC`.
    UserGeneratedVideo,
    /// Unfiltered search or upload where media class cannot be verified from catalogue context.
    #[default]
    Unknown,
}

impl MusicMediaClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::OfficialArtTrack => "official_art_track",
            Self::YtmCatalogueSong => "ytm_catalogue_song",
            Self::OfficialMusicVideo => "official_music_video",
            Self::UserGeneratedVideo => "user_generated_video",
            Self::Unknown => "unknown",
        }
    }

    pub fn is_catalogue_song(&self) -> bool {
        matches!(self, Self::OfficialArtTrack | Self::YtmCatalogueSong)
    }

    pub fn is_explicit_video(&self) -> bool {
        matches!(self, Self::OfficialMusicVideo | Self::UserGeneratedVideo)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MatchDecision {
    #[default]
    Unmatched,
    AutoApproved,
    UserApproved,
    Ambiguous,
    Rejected,
    NoMatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QualityMode {
    #[default]
    BestAvailable,
    PreserveOriginal,
    FixedBitrate,
    CustomBitrate,
    PreferLossless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    #[default]
    Skip,
    Overwrite,
    Rename,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AuthorizationMode {
    AuthorizedOnly,
    #[default]
    ConfirmDiscovery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePolicy {
    Auto,
    #[default]
    Notify,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Nightly,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ParsedInput {
    pub raw_input: String,
    pub provider: String,
    pub resource_type: ResourceType,
    pub resource_id: Option<String>,
    pub video_id: Option<String>,
    pub playlist_id: Option<String>,
    pub channel_tab: Option<String>,
    pub canonical_url: Option<String>,
    pub audio_mode_url: Option<String>,
    pub video_mode_url: Option<String>,
    pub spotify_uri: Option<String>,
    pub intended_mode: Option<DownloadMode>,
    pub is_valid: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ArtistCredit {
    pub name: String,
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackMetadata {
    #[serde(default = "default_track_key")]
    pub track_key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub primary_artist: String,
    #[serde(default)]
    pub artists: Vec<String>,
    #[serde(default)]
    pub artist_credits: Vec<ArtistCredit>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub duration_seconds: Option<f64>,
    pub track_number: Option<u32>,
    pub total_tracks: Option<u32>,
    pub disc_number: Option<u32>,
    pub total_discs: Option<u32>,
    pub release_year: Option<i32>,
    pub release_date: Option<String>,
    pub genre: Option<String>,
    pub isrc: Option<String>,
    pub composer: Option<String>,
    pub publisher: Option<String>,
    pub record_label: Option<String>,
    pub copyright: Option<String>,
    pub artwork_url: Option<String>,
    pub collection_position: Option<u32>,
    #[serde(default)]
    pub source_ids: HashMap<String, String>,
    pub source_url: Option<String>,
    pub is_explicit: Option<bool>,
    #[serde(default)]
    pub provenance: HashMap<String, String>,
    #[serde(default)]
    pub original_metadata: HashMap<String, serde_json::Value>,
    // Extended YouTube / Video fields (defaulted for SpotifYT compatibility)
    #[serde(default)]
    pub media_mode: DownloadMode,
    pub channel_name: Option<String>,
    pub playlist_title: Option<String>,
    pub selected_format_id: Option<String>,
    pub video_type: Option<String>,
}

fn default_track_key() -> String {
    new_id("trk")
}

impl Default for TrackMetadata {
    fn default() -> Self {
        Self {
            track_key: default_track_key(),
            title: String::new(),
            primary_artist: String::new(),
            artists: Vec::new(),
            artist_credits: Vec::new(),
            album: None,
            album_artist: None,
            duration_seconds: None,
            track_number: None,
            total_tracks: None,
            disc_number: None,
            total_discs: None,
            release_year: None,
            release_date: None,
            genre: None,
            isrc: None,
            composer: None,
            publisher: None,
            record_label: None,
            copyright: None,
            artwork_url: None,
            collection_position: None,
            source_ids: HashMap::new(),
            source_url: None,
            is_explicit: None,
            provenance: HashMap::new(),
            original_metadata: HashMap::new(),
            media_mode: DownloadMode::Audio,
            channel_name: None,
            playlist_title: None,
            selected_format_id: None,
            video_type: None,
        }
    }
}

impl TrackMetadata {
    pub fn display_artists(&self) -> String {
        let filtered: Vec<&str> = self
            .artists
            .iter()
            .map(|a| a.trim())
            .filter(|a| !a.is_empty())
            .collect();
        if !filtered.is_empty() {
            filtered.join(", ")
        } else {
            self.primary_artist.trim().to_string()
        }
    }

    pub fn effective_primary_artist(&self) -> String {
        let pa = self.primary_artist.trim();
        if !pa.is_empty() {
            return pa.to_string();
        }
        if let Some(first) = self.artists.first() {
            let trimmed = first.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        if let Some(ch) = &self.channel_name {
            let trimmed = ch.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        "Unknown Artist".to_string()
    }

    pub fn set_str_field(
        &mut self,
        field: &str,
        value: Option<String>,
        source: &str,
        overwrite: bool,
    ) -> bool {
        let Some(v) = value
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        let slot = match field {
            "title" => {
                if !overwrite && !self.title.is_empty() {
                    return false;
                }
                self.title = v;
                true
            }
            "primary_artist" => {
                if !overwrite && !self.primary_artist.is_empty() {
                    return false;
                }
                self.primary_artist = v;
                true
            }
            "album" => {
                if !overwrite && self.album.is_some() {
                    return false;
                }
                self.album = Some(v);
                true
            }
            "album_artist" => {
                if !overwrite && self.album_artist.is_some() {
                    return false;
                }
                self.album_artist = Some(v);
                true
            }
            "release_date" => {
                if !overwrite && self.release_date.is_some() {
                    return false;
                }
                self.release_date = Some(v);
                true
            }
            "genre" => {
                if !overwrite && self.genre.is_some() {
                    return false;
                }
                self.genre = Some(v);
                true
            }
            "isrc" => {
                if !overwrite && self.isrc.is_some() {
                    return false;
                }
                self.isrc = Some(v);
                true
            }
            "composer" => {
                if !overwrite && self.composer.is_some() {
                    return false;
                }
                self.composer = Some(v);
                true
            }
            "publisher" => {
                if !overwrite && self.publisher.is_some() {
                    return false;
                }
                self.publisher = Some(v);
                true
            }
            "record_label" => {
                if !overwrite && self.record_label.is_some() {
                    return false;
                }
                self.record_label = Some(v);
                true
            }
            "copyright" => {
                if !overwrite && self.copyright.is_some() {
                    return false;
                }
                self.copyright = Some(v);
                true
            }
            "artwork_url" => {
                if !overwrite && self.artwork_url.is_some() {
                    return false;
                }
                self.artwork_url = Some(v);
                true
            }
            _ => false,
        };
        if slot {
            self.provenance
                .insert(field.to_string(), source.to_string());
        }
        slot
    }

    /// Return true when this track was queued via explicit Audio-mode Direct Download.
    pub fn is_direct_source_audio(&self) -> bool {
        self.original_metadata
            .get("direct_source_audio")
            .and_then(|v| v.as_bool())
            == Some(true)
    }

    pub fn canonical_identity(&self) -> String {
        if let Some(isrc) = &self.isrc {
            let trimmed = isrc.trim();
            if !trimmed.is_empty() {
                return format!("isrc:{}", trimmed.to_uppercase());
            }
        }
        if let Some(sp_id) = self.source_ids.get("spotify") {
            return format!("spotify:{sp_id}");
        }
        if let Some(yt_id) = self.source_ids.get("youtube") {
            let mode = match self.media_mode {
                DownloadMode::Audio => "audio",
                DownloadMode::Video => "video",
            };
            return format!("youtube:{mode}:{yt_id}");
        }
        if let Some(url) = &self.source_url {
            if !url.is_empty() && !url.contains("spotify.com") {
                let mode = match self.media_mode {
                    DownloadMode::Audio => "audio",
                    DownloadMode::Video => "video",
                };
                return format!("url:{mode}:{url}");
            }
        }
        format!(
            "meta:{}|{}",
            self.effective_primary_artist().to_lowercase(),
            self.title.to_lowercase()
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionMetadata {
    #[serde(default = "default_col_id")]
    pub collection_id: String,
    #[serde(default = "default_col_name")]
    pub name: String,
    pub description: Option<String>,
    pub owner: Option<String>,
    #[serde(default)]
    pub resource_type: ResourceType,
    #[serde(default = "default_unknown")]
    pub source_provider: String,
    pub source_id: Option<String>,
    pub source_url: Option<String>,
    pub artwork_url: Option<String>,
    pub total_reported: Option<u32>,
    #[serde(default)]
    pub tracks: Vec<TrackMetadata>,
    #[serde(default)]
    pub freshness: MetadataFreshness,
    #[serde(default = "utc_now_iso")]
    pub resolved_at: String,
    #[serde(default)]
    pub resolver_notes: Vec<String>,
    #[serde(default)]
    pub is_complete: bool,
    #[serde(default)]
    pub provenance: Vec<String>,
    // Extended YouTube / Channel fields
    #[serde(default)]
    pub media_mode: DownloadMode,
    pub channel_name: Option<String>,
    pub channel_url: Option<String>,
    #[serde(default)]
    pub channel_artwork_url: Option<String>,
    #[serde(default)]
    pub folder_icon_status: Option<String>,
    #[serde(default)]
    pub available_tabs: Vec<String>,
    #[serde(default)]
    pub selected_tab: Option<String>,
    #[serde(default)]
    pub sub_playlists: Vec<DiscoveredPlaylist>,
}

fn default_col_id() -> String {
    new_id("col")
}
fn default_col_name() -> String {
    "Untitled Collection".to_string()
}
fn default_unknown() -> String {
    "unknown".to_string()
}

impl Default for CollectionMetadata {
    fn default() -> Self {
        Self {
            collection_id: default_col_id(),
            name: default_col_name(),
            description: None,
            owner: None,
            resource_type: ResourceType::Unknown,
            source_provider: default_unknown(),
            source_id: None,
            source_url: None,
            artwork_url: None,
            total_reported: None,
            tracks: Vec::new(),
            freshness: MetadataFreshness::Unavailable,
            resolved_at: utc_now_iso(),
            resolver_notes: Vec::new(),
            is_complete: false,
            provenance: Vec::new(),
            media_mode: DownloadMode::Audio,
            channel_name: None,
            channel_url: None,
            channel_artwork_url: None,
            folder_icon_status: None,
            available_tabs: Vec::new(),
            selected_tab: None,
            sub_playlists: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPlaylist {
    pub playlist_id: String,
    pub url: String,
    pub music_url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub artwork_url: Option<String>,
    pub track_count: Option<u32>,
    #[serde(default = "default_true")]
    pub selected: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoFormatOption {
    pub format_id: String,
    pub ext: String,
    pub resolution: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub abr_kbps: Option<f64>,
    pub tbr_kbps: Option<f64>,
    pub filesize_bytes: Option<u64>,
    pub note: String,
    pub is_video_only: bool,
    pub is_audio_only: bool,
    pub requires_merge: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CatalogueValidationDiagnostics {
    #[serde(default)]
    pub original_source_title: String,
    #[serde(default)]
    pub normalized_source_title: String,
    #[serde(default)]
    pub parsed_artist: String,
    #[serde(default)]
    pub known_source_artists: Vec<String>,
    #[serde(default)]
    pub parsed_title: String,
    #[serde(default)]
    pub candidate_title: String,
    #[serde(default)]
    pub candidate_artist: String,
    #[serde(default)]
    pub inferred_title_prefix: Option<String>,
    #[serde(default)]
    pub inferred_prefix_evidence: Option<String>,
    #[serde(default)]
    pub target_duration_seconds: Option<f64>,
    #[serde(default)]
    pub candidate_duration_seconds: Option<f64>,
    #[serde(default)]
    pub duration_diff_seconds: Option<f64>,
    #[serde(default)]
    pub normalized_target_base_title: String,
    #[serde(default)]
    pub normalized_candidate_base_title: String,
    #[serde(default)]
    pub title_validation_passed: bool,
    #[serde(default)]
    pub title_validation_detail: String,
    #[serde(default)]
    pub artist_validation_passed: bool,
    #[serde(default)]
    pub artist_validation_detail: String,
    #[serde(default)]
    pub qualifier_validation_passed: bool,
    #[serde(default)]
    pub qualifier_validation_detail: String,
    #[serde(default)]
    pub variant_validation_passed: bool,
    #[serde(default)]
    pub variant_validation_detail: String,
    #[serde(default)]
    pub duration_validation_passed: bool,
    #[serde(default)]
    pub duration_validation_detail: String,
    #[serde(default)]
    pub source_classification: String,
    #[serde(default)]
    pub source_provenance: String,
    #[serde(default)]
    pub collection_suffix_stripped: bool,
    #[serde(default)]
    pub validation_passed: bool,
    #[serde(default)]
    pub final_decision: String,
    #[serde(default)]
    pub rejection_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchCandidate {
    #[serde(default = "default_cand_id")]
    pub candidate_id: String,
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub uploader: String,
    #[serde(default)]
    pub channel: String,
    pub duration_seconds: Option<f64>,
    pub album: Option<String>,
    pub artist: Option<String>,
    pub release_year: Option<i32>,
    pub license: Option<String>,
    #[serde(default = "default_ytdlp")]
    pub provider: String,
    pub thumbnail_url: Option<String>,
    pub source_codec: Option<String>,
    pub source_bitrate_kbps: Option<f64>,
    pub source_sample_rate: Option<u32>,
    pub source_channels: Option<u32>,
    #[serde(default)]
    pub source_is_lossless: bool,
    #[serde(default)]
    pub is_authorized_source: bool,
    #[serde(default = "default_unverified")]
    pub authorization_basis: String,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub score_breakdown: HashMap<String, f64>,
    #[serde(default)]
    pub rejection_reasons: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub music_video_type: Option<String>,
    #[serde(default)]
    pub media_class: MusicMediaClass,
    #[serde(default)]
    pub source_provenance: String,
    #[serde(default)]
    pub artists: Vec<String>,
    #[serde(default)]
    pub artist_credits: Vec<ArtistCredit>,
    #[serde(default)]
    pub album_id: Option<String>,
    #[serde(default)]
    pub is_explicit: bool,
    #[serde(default)]
    pub search_rank: Option<usize>,
    #[serde(default)]
    pub matching_basis: Option<String>,
    #[serde(default)]
    pub is_fallback_source: bool,
    #[serde(default)]
    pub selection_note: Option<String>,
    #[serde(default)]
    pub catalogue_validation_passed: Option<bool>,
    #[serde(default)]
    pub catalogue_validation_reasons: Vec<String>,
    #[serde(default)]
    pub validation_diagnostics: Option<CatalogueValidationDiagnostics>,
}

impl MatchCandidate {
    pub fn is_verified_atv(&self) -> bool {
        self.media_class == MusicMediaClass::OfficialArtTrack
            || self
                .music_video_type
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"))
    }

    pub fn is_catalogue_song(&self) -> bool {
        self.is_verified_atv() || self.media_class == MusicMediaClass::YtmCatalogueSong
    }

    pub fn is_explicit_video(&self) -> bool {
        self.media_class.is_explicit_video()
            || self.music_video_type.as_deref().is_some_and(|m| {
                m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_OMV")
                    || m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_UGC")
                    || m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC")
            })
    }
}

fn default_cand_id() -> String {
    new_id("cand")
}
fn default_ytdlp() -> String {
    "yt-dlp".to_string()
}
fn default_unverified() -> String {
    "unverified".to_string()
}

impl Default for MatchCandidate {
    fn default() -> Self {
        Self {
            candidate_id: default_cand_id(),
            url: String::new(),
            title: String::new(),
            uploader: String::new(),
            channel: String::new(),
            duration_seconds: None,
            album: None,
            artist: None,
            release_year: None,
            license: None,
            provider: default_ytdlp(),
            thumbnail_url: None,
            source_codec: None,
            source_bitrate_kbps: None,
            source_sample_rate: None,
            source_channels: None,
            source_is_lossless: false,
            is_authorized_source: false,
            authorization_basis: default_unverified(),
            confidence: 0.0,
            score_breakdown: HashMap::new(),
            rejection_reasons: Vec::new(),
            warnings: Vec::new(),
            music_video_type: None,
            media_class: MusicMediaClass::Unknown,
            source_provenance: String::new(),
            artists: Vec::new(),
            artist_credits: Vec::new(),
            album_id: None,
            is_explicit: false,
            search_rank: None,
            matching_basis: None,
            is_fallback_source: false,
            selection_note: None,
            catalogue_validation_passed: None,
            catalogue_validation_reasons: Vec::new(),
            validation_diagnostics: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AudioProbeInfo {
    pub file_path: String,
    #[serde(default)]
    pub container_format: String,
    #[serde(default)]
    pub codec_name: String,
    #[serde(default)]
    pub codec_long_name: String,
    pub bitrate_kbps: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
    pub bits_per_sample: Option<u32>,
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub file_size_bytes: u64,
    #[serde(default)]
    pub is_lossless: bool,
    #[serde(default)]
    pub has_attached_pic: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    #[serde(default)]
    pub tags: HashMap<String, String>,
    pub error: Option<String>,
}

impl AudioProbeInfo {
    pub fn quality_label(&self) -> String {
        if let Some(vc) = &self.video_codec {
            let res = match (self.width, self.height) {
                (Some(w), Some(h)) => format!("{w}x{h}"),
                _ => "video".to_string(),
            };
            let ac = if self.codec_name.is_empty() {
                "no audio".to_string()
            } else {
                self.codec_name.to_uppercase()
            };
            return format!("{} · {} · {}", vc.to_uppercase(), res, ac);
        }
        let codec = if !self.codec_name.is_empty() {
            self.codec_name.to_uppercase()
        } else if !self.container_format.is_empty() {
            self.container_format.to_uppercase()
        } else {
            "UNKNOWN".to_string()
        };
        let mut parts = vec![codec];
        if self.is_lossless {
            if let (Some(bits), Some(sr)) = (self.bits_per_sample, self.sample_rate) {
                parts.push(format!("{bits}-bit/{:.1} kHz", sr as f64 / 1000.0));
            } else if let Some(sr) = self.sample_rate {
                parts.push(format!("{:.1} kHz", sr as f64 / 1000.0));
            }
            parts.push("Lossless".to_string());
        } else {
            if let Some(br) = self.bitrate_kbps {
                parts.push(format!("{} kbps", br.round() as u32));
            }
            if let Some(sr) = self.sample_rate {
                parts.push(format!("{:.1} kHz", sr as f64 / 1000.0));
            }
        }
        parts.join(" · ")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QualityComparison {
    #[serde(default)]
    pub source_codec: String,
    pub source_bitrate_kbps: Option<f64>,
    pub source_sample_rate: Option<u32>,
    #[serde(default)]
    pub source_is_lossless: bool,
    #[serde(default)]
    pub output_format: String,
    #[serde(default)]
    pub output_codec: String,
    pub output_bitrate_kbps: Option<f64>,
    pub output_sample_rate: Option<u32>,
    #[serde(default)]
    pub output_is_lossless: bool,
    #[serde(default)]
    pub is_upscaled_lossy: bool,
    #[serde(default)]
    pub is_transcoded_lossy_to_lossless: bool,
    #[serde(default)]
    pub honest_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StageTracker {
    #[serde(default)]
    pub metadata: StageStatus,
    #[serde(default)]
    pub matching: StageStatus,
    #[serde(default)]
    pub downloading: StageStatus,
    #[serde(default)]
    pub conversion: StageStatus,
    #[serde(default)]
    pub tagging: StageStatus,
    #[serde(default)]
    pub artwork: StageStatus,
    #[serde(default)]
    pub verification: StageStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackJob {
    #[serde(default = "default_job_id")]
    pub job_id: String,
    #[serde(default)]
    pub session_id: String,
    pub track: TrackMetadata,
    #[serde(default)]
    pub stages: StageTracker,
    #[serde(default)]
    pub match_decision: MatchDecision,
    pub selected_candidate: Option<MatchCandidate>,
    #[serde(default)]
    pub candidates: Vec<MatchCandidate>,
    #[serde(default)]
    pub user_authorized: bool,
    #[serde(default)]
    pub authorization_note: String,
    #[serde(default)]
    pub progress_percent: f64,
    #[serde(default)]
    pub speed_text: String,
    #[serde(default)]
    pub eta_text: String,
    #[serde(default = "default_queued")]
    pub current_stage: String,
    pub output_path: Option<String>,
    pub temp_path: Option<String>,
    pub quality: Option<QualityComparison>,
    #[serde(default = "default_pending_str")]
    pub artwork_status: String,
    #[serde(default)]
    pub verification_errors: Vec<String>,
    pub error_message: Option<String>,
    #[serde(default)]
    pub retries_used: u32,
    #[serde(default)]
    pub is_complete: bool,
    #[serde(default = "utc_now_iso")]
    pub updated_at: String,
    // Extended unified downloader fields
    #[serde(default)]
    pub media_mode: DownloadMode,
    #[serde(default)]
    pub provider: String,
    /// Immutable originating provider recorded when the job is first created.
    /// Never overwritten when YouTube Music URLs are later discovered for Spotify jobs.
    #[serde(default)]
    pub origin_provider: Option<String>,
    /// Immutable audio resolution strategy persisted across retries, restarts, and review approvals.
    #[serde(default)]
    pub resolution_strategy: Option<AudioResolutionStrategy>,
    pub collection_name: Option<String>,
    pub target_dir: Option<String>,
    pub folder_icon_status: Option<String>,
    #[serde(default)]
    pub source_kind: Option<String>,
    #[serde(default)]
    pub media_class: Option<MusicMediaClass>,
    #[serde(default)]
    pub matching_basis: Option<String>,
    #[serde(default)]
    pub artwork_provenance: Option<String>,
    #[serde(default)]
    pub is_fallback_source: bool,
    #[serde(default)]
    pub selection_note: Option<String>,
}

fn default_job_id() -> String {
    new_id("job")
}
fn default_queued() -> String {
    "queued".to_string()
}
fn default_pending_str() -> String {
    "pending".to_string()
}

impl TrackJob {
    pub fn new(session_id: String, track: TrackMetadata) -> Self {
        let mode = track.media_mode;
        let provider = if track.source_ids.contains_key("spotify") {
            "spotify".to_string()
        } else if track
            .source_url
            .as_deref()
            .unwrap_or("")
            .contains("music.youtube.com")
        {
            "youtube_music".to_string()
        } else if track
            .source_url
            .as_deref()
            .unwrap_or("")
            .contains("youtube.com")
            || track
                .source_url
                .as_deref()
                .unwrap_or("")
                .contains("youtu.be")
        {
            "youtube".to_string()
        } else {
            "direct".to_string()
        };
        let resolution_strategy = classify_audio_resolution_strategy(&provider, mode, &track);
        let origin_provider = Some(provider.clone());
        Self {
            job_id: default_job_id(),
            session_id,
            track,
            stages: StageTracker::default(),
            match_decision: MatchDecision::Unmatched,
            selected_candidate: None,
            candidates: Vec::new(),
            user_authorized: false,
            authorization_note: String::new(),
            progress_percent: 0.0,
            speed_text: String::new(),
            eta_text: String::new(),
            current_stage: default_queued(),
            output_path: None,
            temp_path: None,
            quality: None,
            artwork_status: default_pending_str(),
            verification_errors: Vec::new(),
            error_message: None,
            retries_used: 0,
            is_complete: false,
            updated_at: utc_now_iso(),
            media_mode: mode,
            provider,
            origin_provider,
            resolution_strategy: Some(resolution_strategy),
            collection_name: None,
            target_dir: None,
            folder_icon_status: None,
            source_kind: None,
            media_class: None,
            matching_basis: None,
            artwork_provenance: None,
            is_fallback_source: false,
            selection_note: None,
        }
    }

    /// Set the immutable originating provider and resolution strategy at job creation time.
    pub fn set_origin_context(&mut self, origin_provider: impl Into<String>) {
        let origin = origin_provider.into();
        let strategy = classify_audio_resolution_strategy(&origin, self.media_mode, &self.track);
        self.provider = origin.clone();
        self.origin_provider = Some(origin);
        self.resolution_strategy = Some(strategy);
    }

    /// Lock this job to the explicit Direct Download audio strategy while preserving
    /// its honest originating provider (e.g. `"youtube"`, `"youtube_music"`, `"direct"`).
    pub fn set_direct_source_audio(&mut self, origin_provider: impl Into<String>) {
        let origin = origin_provider.into();
        self.media_mode = DownloadMode::Audio;
        self.track.media_mode = DownloadMode::Audio;
        self.provider = origin.clone();
        self.origin_provider = Some(origin);
        self.resolution_strategy = Some(AudioResolutionStrategy::DirectSourceAudio);
    }

    /// Return the originating provider recorded at job creation (falling back to `provider` only
    /// for pre-4.3.4 persisted rows).
    pub fn effective_origin_provider(&self) -> &str {
        self.origin_provider
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(self.provider.as_str())
    }

    /// Return the job's authoritative audio resolution strategy.
    /// Uses the persisted `resolution_strategy` directly whenever present; falls back to
    /// originating-provider classification only for legacy pre-4.3.4 rows lacking the field.
    pub fn effective_audio_strategy(&self) -> AudioResolutionStrategy {
        if self.media_mode == DownloadMode::Video {
            return AudioResolutionStrategy::VideoPipeline;
        }
        if let Some(strategy) = self.resolution_strategy {
            return strategy;
        }
        classify_audio_resolution_strategy(
            self.effective_origin_provider(),
            self.media_mode,
            &self.track,
        )
    }

    pub fn overall_status(&self) -> &'static str {
        if self.stages.downloading == StageStatus::Skipped && self.output_path.is_some() {
            return "skipped";
        }
        if self.is_complete && self.stages.verification == StageStatus::Done {
            return "completed";
        }
        if self.stages.downloading == StageStatus::Paused {
            return "paused";
        }
        if self.stages.downloading == StageStatus::Cancelled {
            return "cancelled";
        }
        let any_failed = [
            self.stages.metadata,
            self.stages.matching,
            self.stages.downloading,
            self.stages.conversion,
            self.stages.tagging,
            self.stages.verification,
        ]
        .contains(&StageStatus::Failed);
        if any_failed {
            return "failed";
        }
        match self.stages.matching {
            StageStatus::NeedsReview => return "needs_review",
            StageStatus::NeedsAuthorization => return "needs_authorization",
            _ => {}
        }
        let any_running = [
            self.stages.metadata,
            self.stages.matching,
            self.stages.downloading,
            self.stages.conversion,
            self.stages.tagging,
            self.stages.artwork,
            self.stages.verification,
        ]
        .contains(&StageStatus::Running);
        if any_running {
            return "running";
        }
        if self.stages.downloading == StageStatus::Ready {
            return "ready";
        }
        "pending"
    }
}

/// Derive a session's authoritative persisted status from its jobs.
pub fn compute_session_status(jobs: &[TrackJob]) -> &'static str {
    if jobs.is_empty() {
        return "completed";
    }
    let mut has_running = false;
    let mut has_ready = false;
    let mut has_pending = false;
    let mut has_review = false;
    let mut has_paused = false;
    let mut has_failed = false;
    let mut has_cancelled = false;
    let mut has_completed_or_skipped = false;

    for job in jobs {
        match job.overall_status() {
            "running" => has_running = true,
            "ready" => has_ready = true,
            "pending" => has_pending = true,
            "needs_review" | "needs_authorization" => has_review = true,
            "paused" => has_paused = true,
            "failed" => has_failed = true,
            "cancelled" => has_cancelled = true,
            "completed" | "skipped" => has_completed_or_skipped = true,
            _ => has_pending = true,
        }
    }

    if has_running || has_ready {
        "running"
    } else if has_pending {
        "pending"
    } else if has_review {
        "awaiting_review"
    } else if has_paused {
        "paused"
    } else if has_failed {
        "completed_with_errors"
    } else if has_cancelled && !has_completed_or_skipped {
        "cancelled"
    } else if has_cancelled {
        "completed_with_errors"
    } else {
        "completed"
    }
}

/// Authoritative backend activity counts used to reconcile UI and window title totals.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct ActivitySummary {
    pub track_total: usize,
    pub track_running: usize,
    pub track_ready: usize,
    pub track_pending: usize,
    pub track_awaiting_approval: usize,
    pub track_paused: usize,
    pub track_completed: usize,
    pub track_failed: usize,
    pub track_cancelled: usize,
    pub direct_running: usize,
    pub direct_pending: usize,
    #[serde(default)]
    pub universal_running: usize,
    #[serde(default)]
    pub universal_pending: usize,
    #[serde(default)]
    pub social_running: usize,
    #[serde(default)]
    pub social_pending: usize,
    #[serde(default)]
    pub conversion_running: usize,
    #[serde(default)]
    pub failed_total: usize,
    #[serde(default)]
    pub attention_total: usize,
    pub scheduler_running: usize,
    pub scheduler_queued: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionSummary {
    pub discovered: u32,
    pub resolved: u32,
    pub matched: u32,
    pub completed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub metadata_failures: u32,
    pub artwork_failures: u32,
    pub needs_review: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionManifest {
    #[serde(default = "default_ses_id")]
    pub session_id: String,
    pub collection: CollectionMetadata,
    #[serde(default)]
    pub jobs: Vec<TrackJob>,
    #[serde(default = "utc_now_iso")]
    pub created_at: String,
    #[serde(default = "utc_now_iso")]
    pub updated_at: String,
    #[serde(default = "default_active")]
    pub status: String,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default = "default_mp3")]
    pub audio_format: String,
    #[serde(default = "default_320")]
    pub bitrate_kbps: u32,
    #[serde(default = "default_qm")]
    pub quality_mode: String,
    #[serde(default)]
    pub media_mode: DownloadMode,
}

fn default_ses_id() -> String {
    new_id("ses")
}
fn default_active() -> String {
    "active".to_string()
}
fn default_mp3() -> String {
    "mp3".to_string()
}
fn default_320() -> u32 {
    320
}
fn default_qm() -> String {
    "best_available".to_string()
}

impl SessionManifest {
    pub fn summary(&self) -> SessionSummary {
        let mut s = SessionSummary {
            discovered: self
                .collection
                .total_reported
                .unwrap_or(self.collection.tracks.len() as u32),
            resolved: self.collection.tracks.len() as u32,
            ..Default::default()
        };
        for job in &self.jobs {
            if job.selected_candidate.is_some()
                && matches!(
                    job.match_decision,
                    MatchDecision::AutoApproved | MatchDecision::UserApproved
                )
            {
                s.matched += 1;
            }
            match job.overall_status() {
                "completed" => s.completed += 1,
                "failed" => s.failed += 1,
                "skipped" => s.skipped += 1,
                _ => {}
            }
            if job.stages.metadata == StageStatus::Failed {
                s.metadata_failures += 1;
            }
            if job.stages.artwork == StageStatus::Failed {
                s.artwork_failures += 1;
            }
            if matches!(
                job.stages.matching,
                StageStatus::NeedsReview | StageStatus::NeedsAuthorization
            ) {
                s.needs_review += 1;
            }
        }
        s
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryEntry {
    #[serde(default = "default_lib_id")]
    pub entry_id: String,
    pub file_path: String,
    pub file_name: String,
    #[serde(default)]
    pub file_size_bytes: u64,
    #[serde(default)]
    pub file_mtime: f64,
    #[serde(default)]
    pub sha256_prefix: String,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub codec: String,
    pub bitrate_kbps: Option<f64>,
    pub sample_rate: Option<u32>,
    pub duration_seconds: Option<f64>,
    #[serde(default)]
    pub is_lossless: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub album_artist: String,
    pub track_number: Option<u32>,
    pub disc_number: Option<u32>,
    #[serde(default)]
    pub release_date: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub composer: String,
    #[serde(default)]
    pub publisher: String,
    #[serde(default)]
    pub isrc: String,
    #[serde(default)]
    pub has_artwork: bool,
    #[serde(default)]
    pub artwork_mime: String,
    #[serde(default)]
    pub artwork_size_bytes: usize,
    #[serde(default)]
    pub metadata_issues: Vec<String>,
    #[serde(default = "utc_now_iso")]
    pub scanned_at: String,
}

fn default_lib_id() -> String {
    new_id("lib")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub reason: String,
    pub entries: Vec<LibraryEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEvent {
    #[serde(default = "utc_now_iso")]
    pub timestamp: String,
    #[serde(default = "default_info")]
    pub level: String,
    #[serde(default = "default_sys")]
    pub category: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub details: String,
    pub job_id: Option<String>,
}

fn default_info() -> String {
    "INFO".to_string()
}
fn default_sys() -> String {
    "system".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CookieProfile {
    #[serde(default = "default_ck_id")]
    pub profile_id: String,
    pub label: String,
    pub source_type: String,
    #[serde(default = "default_scope")]
    pub provider_scope: String,
    pub file_path: Option<String>,
    pub browser_name: Option<String>,
    pub browser_profile: Option<String>,
    #[serde(default)]
    pub cookie_count: usize,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default = "default_untested")]
    pub status: String,
    pub last_tested_at: Option<String>,
    #[serde(default)]
    pub notes: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub last_used_at: Option<String>,
    #[serde(default)]
    pub last_working_at: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn default_ck_id() -> String {
    new_id("ck")
}
fn default_scope() -> String {
    "compatible_authorized".to_string()
}
fn default_untested() -> String {
    "untested".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyStatus {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub working: bool,
    pub source: String, // "managed", "custom", "system", "winget", "missing"
    pub path: Option<String>,
    pub version: Option<String>,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub outdated: bool,
    pub status_text: String,
    pub detail: String,
    pub checked_at: Option<String>,
    pub release_url: Option<String>,
    pub asset_url: Option<String>,
    #[serde(default)]
    pub asset_sha256: Option<String>,
    pub checksum_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DependencyReport {
    pub dependencies: Vec<DependencyStatus>,
    pub checked_at: String,
    pub offline: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationReport {
    pub legacy_dir_found: bool,
    pub migrated: bool,
    pub sessions_migrated: u32,
    pub jobs_migrated: u32,
    pub approved_sources_migrated: u32,
    pub cached_collections_migrated: u32,
    pub manifests_copied: u32,
    pub artwork_files_copied: u32,
    pub settings_migrated: bool,
    pub backup_path: Option<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewResult {
    pub parsed: ParsedInput,
    pub collection: CollectionMetadata,
    pub available_formats: Vec<VideoFormatOption>,
    pub destination_preview: String,
    pub mode_mismatch_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectAudioQueueItemResult {
    pub raw_input: String,
    pub ok: bool,
    pub session_id: Option<String>,
    pub job_id: Option<String>,
    pub provider: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub metadata_warning: Option<String>,
    pub error: Option<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectAudioQueueResult {
    pub queued_count: usize,
    pub failed_count: usize,
    pub last_session_id: Option<String>,
    pub items: Vec<DirectAudioQueueItemResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagVerificationResult {
    pub ok: bool,
    pub artwork_verified: bool,
    #[serde(default)]
    pub artwork_is_square: bool,
    #[serde(default)]
    pub artwork_width: Option<u32>,
    #[serde(default)]
    pub artwork_height: Option<u32>,
    pub artwork_mime: String,
    pub artwork_size_bytes: usize,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub read_tags: HashMap<String, String>,
}

// ── M3U8 / Direct General Downloads ─────────────────────────────────────────
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DirectDownloadStatus {
    #[default]
    Pending,
    Inspecting,
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HlsVariant {
    pub index: usize,
    pub url: String,
    pub resolution: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bandwidth: Option<u64>,
    pub codecs: Option<String>,
    pub frame_rate: Option<f64>,
    pub audio_group: Option<String>,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectInspectResult {
    pub url: String,
    pub final_url: String,
    pub kind: String, // "direct" | "hls_master" | "hls_media" | "webpage_unsupported" | "encrypted_unsupported"
    pub filename: String,
    pub content_type: Option<String>,
    pub content_length: Option<u64>,
    pub accepts_ranges: bool,
    pub is_live: bool,
    pub is_encrypted: bool,
    pub encryption_note: Option<String>,
    pub total_duration_seconds: Option<f64>,
    pub variants: Vec<HlsVariant>,
    pub audio_renditions: Vec<String>,
    pub subtitle_renditions: Vec<String>,
    pub error: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectDownloadJob {
    pub id: String,
    pub url: String,
    pub final_url: String,
    pub kind: String, // "direct" | "hls"
    pub filename: String,
    pub destination_dir: String,
    pub output_path: Option<String>,
    pub temp_path: Option<String>,
    pub content_type: Option<String>,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub accepts_ranges: bool,
    pub variant_index: Option<usize>,
    pub variant_label: Option<String>,
    pub is_live: bool,
    pub progress_percent: f64,
    pub speed_text: String,
    pub eta_text: String,
    pub status: DirectDownloadStatus,
    pub error_message: Option<String>,
    pub retries_used: u32,
    pub created_at: String,
    pub updated_at: String,
}

// ── Notifications & App Updater ─────────────────────────────────────────────
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NotificationChannel {
    #[default]
    None,
    Notification,
    Sound,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AppUpdateState {
    #[default]
    Idle,
    Checking,
    NoUpdate,
    UpdateAvailable,
    Downloading,
    Verifying,
    Installing,
    RestartRequired,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUpdateStatus {
    pub state: AppUpdateState,
    pub current_version: String,
    pub available_version: Option<String>,
    pub release_notes: Option<String>,
    pub release_date: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub progress_percent: f64,
    pub error_message: Option<String>,
    pub last_checked_at: Option<String>,
    pub updater_configured: bool,
}

// ── Bulk Import (Telegram exports, pasted text, batch URLs) ─────────────────
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BulkDuplicateMode {
    #[default]
    SkipDuplicates,
    OnlyNew,
    IncludeDuplicates,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BulkItemStatus {
    #[default]
    Valid,
    Resolving,
    Unsupported,
    Duplicate,
    Queued,
    Skipped,
    Completed,
    Failed,
    NeedsReview,
    NeedsAuthorization,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkImportItem {
    #[serde(default = "default_bulk_item_id")]
    pub item_id: String,
    pub item_order: usize,
    pub original_url: String,
    pub canonical_url: Option<String>,
    pub canonical_key: Option<String>,
    #[serde(default)]
    pub provider: String,
    #[serde(default = "default_bulk_route")]
    pub route: String,
    #[serde(default)]
    pub resource_type: ResourceType,
    pub display_type: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration_seconds: Option<f64>,
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub status: BulkItemStatus,
    pub duplicate_reason: Option<String>,
    pub message_date: Option<String>,
    pub error_message: Option<String>,
    #[serde(default)]
    pub selected: bool,
    pub session_id: Option<String>,
    pub job_id: Option<String>,
}

fn default_bulk_item_id() -> String {
    new_id("bitem")
}

fn default_bulk_route() -> String {
    "music_video".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BulkExtractResult {
    pub source_type: String,
    pub source_label: String,
    pub chat_title: Option<String>,
    pub media_mode: DownloadMode,
    pub total_found: usize,
    pub supported_count: usize,
    pub valid_count: usize,
    pub duplicate_count: usize,
    pub unsupported_count: usize,
    pub messages_scanned: usize,
    pub messages_skipped: usize,
    pub items: Vec<BulkImportItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkImportRecord {
    pub import_id: String,
    pub source_type: String,
    pub source_label: String,
    pub chat_title: Option<String>,
    pub media_mode: DownloadMode,
    pub total_found: usize,
    pub supported_count: usize,
    pub unsupported_count: usize,
    pub duplicate_count: usize,
    pub accepted_count: usize,
    pub skipped_count: usize,
    pub completed_count: usize,
    pub failed_count: usize,
    pub active_count: usize,
    pub review_count: usize,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkImportDetail {
    pub record: BulkImportRecord,
    pub items: Vec<BulkImportItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkQueueRequest {
    pub import_id: Option<String>,
    pub source_type: String,
    pub source_label: String,
    pub chat_title: Option<String>,
    pub media_mode: DownloadMode,
    #[serde(default)]
    pub duplicate_mode: BulkDuplicateMode,
    pub items: Vec<BulkImportItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BulkQueueResult {
    pub import_record: BulkImportRecord,
    pub batch_session_id: Option<String>,
    pub collection_session_ids: Vec<String>,
    pub queued_items: usize,
    pub queued_jobs: usize,
    pub skipped_duplicates: usize,
    pub skipped_active: usize,
    pub failed_items: usize,
    pub items: Vec<BulkImportItem>,
    pub warnings: Vec<String>,
}

// ── Universal Downloader & Converter ────────────────────────────────────────
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UniversalJobStatus {
    #[default]
    Pending,
    InspectingUrl,
    ResolvingResource,
    Downloading,
    DownloadCompleted,
    PreparingConversion,
    Converting,
    VerifyingOutput,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UniversalJobKind {
    #[default]
    DirectUrl,
    Hls,
    GenericMedia,
    LocalConvert,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniversalJob {
    pub id: String,
    pub kind: UniversalJobKind,
    /// Original URL or local source file path.
    pub source: String,
    pub final_url: Option<String>,
    pub filename: String,
    pub destination_dir: String,
    /// Relative subpath preserved when converting an entire folder.
    pub relative_subpath: Option<String>,
    pub detected_format: Option<String>,
    pub detected_category: Option<String>,
    pub detected_mime: Option<String>,
    pub target_format: Option<String>,
    pub convert_after_download: bool,
    pub keep_original: bool,
    pub delete_temp_on_success: bool,
    pub conflict_policy: ConflictPolicy,
    pub variant_index: Option<usize>,
    pub variant_label: Option<String>,
    pub is_live: bool,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub accepts_ranges: bool,
    pub download_progress: f64,
    /// Conversion progress 0..=100, or `None` when the underlying engine does not report exact %.
    pub conversion_progress: Option<f64>,
    pub speed_text: String,
    pub eta_text: String,
    pub status: UniversalJobStatus,
    pub tool_used: Option<String>,
    pub mode_note: Option<String>,
    pub temp_path: Option<String>,
    pub original_path: Option<String>,
    pub output_path: Option<String>,
    pub warnings: Vec<String>,
    pub error_message: Option<String>,
    pub retries_used: u32,
    pub conversion_options_json: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptionalEngineStatus {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub working: bool,
    pub source: String, // "custom" | "managed" | "winget" | "system" | "missing"
    pub path: Option<String>,
    pub version: Option<String>,
    pub enables: String,
    pub license: String,
    pub website_url: String,
    pub install_hint: String,
}

// ── Unified Activity Projection & Tutorial Persistence ──────────────────────
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityJob {
    /// Namespaced composite ID: "<source>:<source_job_id>"
    pub id: String,
    pub source_job_id: String,
    /// "music_video" | "social" | "universal" | "direct" | "m3u8" | "conversion"
    pub source: String,
    /// "spotify" | "youtube" | "youtube_music" | "instagram" | "threads" | "facebook" | "direct" | "hls" | "local" | etc.
    pub provider: String,
    pub provider_label: String,
    pub original_url: String,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub thumbnail_url: Option<String>,
    /// "music" | "video" | "image" | "document" | "archive" | "other"
    pub media_category: String,
    pub input_format: Option<String>,
    pub output_format: Option<String>,
    /// "download" | "convert" | "download_convert"
    pub operation: String,
    /// "audio" | "video" | "file" | "image" | "document" | "archive" | "local_convert"
    pub download_mode: String,
    /// "pending" | "ready" | "downloading" | "converting" | "paused" | "awaiting_review" | "awaiting_authorization" | "completed" | "skipped" | "failed" | "cancelled"
    pub status: String,
    pub stage: String,
    pub progress_percent: f64,
    pub speed_text: String,
    pub eta_text: String,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub output_path: Option<String>,
    pub destination_dir: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
    pub error_message: Option<String>,
    pub error_kind: Option<String>,
    pub conversion_state: Option<String>,
    pub retries_used: u32,
    pub can_retry: bool,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_cancel: bool,
    pub can_review: bool,
    pub can_remove: bool,
    pub can_open_file: bool,
    pub can_open_folder: bool,
    pub can_delete_file: bool,
    pub collection_name: Option<String>,
    pub source_kind: Option<String>,
    pub is_fallback_source: bool,
    pub selection_note: Option<String>,
    pub mode_note: Option<String>,
    pub tool_used: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub session_id: Option<String>,
    pub batch_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct TutorialState {
    pub first_run_completed: bool,
    /// "started" | "skipped" | None
    pub initial_tutorial_choice: Option<String>,
    pub full_tutorial_completed: bool,
    pub completed_tutorials: Vec<String>,
    pub last_tutorial_version: Option<String>,
    pub dep_setup_completed: bool,
    pub dep_setup_skipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SessionStatusSummary {
    pub session_id: String,
    pub collection_name: String,
    pub status: String,
    pub total_jobs: usize,
    pub completed_jobs: usize,
    pub skipped_jobs: usize,
    pub failed_jobs: usize,
    pub review_jobs: usize,
    pub active_jobs: usize,
    pub paused_jobs: usize,
    pub cancelled_jobs: usize,
    pub output_dir: String,
    pub source_provider: String,
    pub updated_at: String,
}
