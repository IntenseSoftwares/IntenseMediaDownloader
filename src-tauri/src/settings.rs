//! Comprehensive persisted application settings covering all 11 Settings sections.
//! Automatically validates bounds and migrates compatible SpotifYT settings.json keys.

use crate::constants::{
    DEFAULT_FILENAME_TEMPLATE, DEFAULT_MATCH_AUTO_THRESHOLD, DEFAULT_MATCH_REVIEW_THRESHOLD,
    DEFAULT_PLAYLIST_FOLDER_TEMPLATE, DEFAULT_RELEASE_FOLDER_TEMPLATE,
    DEFAULT_VIDEO_FILENAME_TEMPLATE, HTTP_DEFAULT_TIMEOUT_SECS,
};
use crate::models::{
    AuthorizationMode, ConflictPolicy, DownloadMode, NotificationChannel, QualityMode,
    UpdateChannel, UpdatePolicy,
};
use crate::paths::{get_default_output_dir, get_settings_path};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // General
    pub default_mode: DownloadMode,
    pub output_dir: String,
    pub check_deps_on_startup: bool,
    pub confirm_before_cancel: bool,
    pub confirm_before_modify_library: bool,
    pub auto_open_output_on_complete: bool,

    // Audio
    pub audio_format: String,
    pub bitrate_kbps: u32,
    pub custom_bitrate_kbps: u32,
    pub quality_mode: QualityMode,
    pub embed_metadata: bool,
    pub embed_artwork: bool,
    pub filename_template: String,

    // Video
    pub video_container: String,  // "mp4" | "mkv" | "webm"
    pub video_resolution: String, // "best" | "2160" | "1440" | "1080" | "720" | "480" | "360"
    pub video_codec_pref: String, // "auto" | "h264" | "vp9" | "av1"
    pub video_audio_pref: String, // "best" | "m4a" | "opus"
    pub video_merge_no_reencode: bool,
    pub video_embed_thumbnail: bool,
    pub video_filename_template: String,

    // Folder Organization
    pub folder_structure: String, // optional Spotify custom template
    pub playlist_folder_template: String, // "{playlist_title}" or "{playlist_title} - {uploader}"
    pub release_folder_template: String, // "{channel_name}/{release_title}"
    pub video_channel_folder_template: String, // "{channel_name}"
    pub create_folder_icons: bool,
    pub icon_prefer_artwork_over_frame: bool,
    pub icon_first_frame_fallback: bool,
    pub icon_first_frame_max_height: u32,
    pub conflict_policy: ConflictPolicy,

    // Downloads
    pub concurrency: usize,
    pub playlist_concurrency: usize,
    pub max_retries: u32,
    pub retry_backoff_seconds: f64,
    pub network_timeout_seconds: u64,
    pub resume_partial: bool,
    pub detect_duplicates: bool,

    // Metadata and Artwork
    pub enrich_metadata: bool,
    pub enable_musicbrainz: bool,
    pub enable_itunes: bool,
    pub enable_cover_art_archive: bool,
    pub prefer_front_cover: bool,
    pub max_artwork_size_px: u32,
    pub cache_ttl_hours: u64,

    // YouTube
    pub prefer_youtube_music_audio: bool,
    pub allow_youtube_video_fallback: bool,
    pub default_audio_channel_tab: String, // "releases" | "playlists"
    pub default_video_channel_tab: String, // "videos" | "shorts" | "streams" | "playlists"
    pub active_cookie_profile_id: Option<String>,
    pub cookie_storage_dir: String,
    pub ytdlp_extra_notes: String,
    pub keep_omv_ugc_in_music_playlists: bool,
    pub use_ytm_html_fallback: bool,

    // Spotify
    pub enable_public_spotify_fetch: bool,
    pub enable_browser_playlist_fallback: bool,
    pub search_provider: String, // "ytmsearch" | "ytsearch"
    pub search_result_limit: usize,
    pub match_auto_threshold: f64,
    pub match_review_threshold: f64,
    pub authorization_mode: AuthorizationMode,

    // Dependencies and Updates
    pub dep_update_policy: UpdatePolicy,
    pub ytdlp_channel: UpdateChannel,
    pub check_updates_interval_hours: u64,
    pub allow_intense_repo_ffmpeg_fallback: bool,
    pub check_app_updates_on_startup: bool,
    pub dismissed_update_version: Option<String>,

    // Notifications & Sounds
    pub notify_individual: NotificationChannel,
    pub notify_playlist: NotificationChannel,
    pub notify_batch: NotificationChannel,
    pub notify_queue_complete: NotificationChannel,
    pub notify_failure: NotificationChannel,
    pub notify_attention: NotificationChannel,
    pub notify_social_batch: NotificationChannel,
    pub notify_universal: NotificationChannel,
    pub notify_conversion: NotificationChannel,
    pub notify_app_update: NotificationChannel,
    pub notify_tool_update: NotificationChannel,
    pub notify_device_connect: NotificationChannel,
    #[serde(default)]
    pub notification_defaults_v2_migrated: bool,
    pub sound_enabled: bool,
    pub sound_choice: String, // "soft_chime" | "crystal_bell" | "warm_tone" | "subtle_drop" | "custom"
    pub sound_volume_percent: u8, // 0..=100 playback volume (default 70)
    pub custom_sound_path: String,

    // Device Connect (disabled by default; PIN and keys are never stored in settings.json)
    pub device_connect_enabled: bool,
    pub device_connect_name: String,
    pub device_connect_port: u16,
    #[serde(default)]
    pub device_connect_auto_accept_pairing: bool,

    // Quality of Life
    pub clipboard_watch_enabled: bool,
    pub clipboard_consent_granted: bool,
    pub recent_output_dirs: Vec<String>,

    // Appearance
    pub theme: String,  // "system" | "light" | "dark" | "liquid_glass"
    pub accent: String, // "intense" | "slate" | "emerald"

    // Advanced
    pub log_level: String, // "DEBUG" | "INFO" | "WARNING" | "ERROR"
    pub ffmpeg_dir: String,
    pub ytdlp_path: String,
    pub deno_path: String,
    pub proxy_url: String,
    pub user_agent_override: String,

    // Universal Downloader & Converter
    pub max_concurrent_conversions: usize,
    pub universal_keep_original: bool,
    pub universal_delete_temp: bool,
    pub universal_allow_local_network: bool,
    pub universal_max_download_mb: u64,
    pub universal_default_dest: String,
    pub sevenzip_path: String,
    pub pandoc_path: String,
    pub libreoffice_path: String,
    pub libvips_path: String,

    // Social Media Downloader (Instagram, Threads, Facebook, X, compatible public media pages)
    pub social_public_resolution_enabled: bool,
    pub social_oembed_enabled: bool,
    pub social_preview_cache_enabled: bool,
    pub social_preview_cache_ttl_minutes: u64,
    pub social_min_request_interval_ms: u64,
    pub social_oembed_max_per_hour: u32,
    pub social_max_retries: u32,
    pub social_concurrency: usize,
    pub social_default_image_format: String,
    pub social_default_image_quality: u8,
    pub social_default_video_format: String,
    pub social_default_video_resolution: String,
    pub social_folder_template: String,
    pub social_save_metadata_sidecar: bool,
    pub social_auth_enabled: bool,
    pub active_social_cookie_profile_id: Option<String>,
    pub social_output_dir: String,

    // v7.0.0: Background & Tray behavior
    pub minimize_to_tray_on_close_active: bool,
    pub minimize_to_tray_on_close_always: bool,
    pub resume_after_restart: bool,

    // v7.0.0: Notifications & Quiet Hours
    pub notify_progress_enabled: bool,
    pub notify_progress_interval_secs: u64,
    pub notify_queue_started: bool,
    pub notify_quiet_hours_enabled: bool,
    pub notify_quiet_start: String,
    pub notify_quiet_end: String,

    // v7.0.0: Footer System Metrics & Performance
    pub show_footer_metrics: bool,
    pub show_footer_speed: bool,
    pub show_footer_ram: bool,
    pub show_footer_cpu: bool,
    pub metrics_sample_interval_ms: u64,
    pub thumbnail_cache_mb: u64,
    pub ui_refresh_interval_ms: u64,

    // v7.0.0: Accessibility
    pub high_contrast: bool,
    pub reduced_motion: bool,
    pub ui_scale_percent: u32,

    // v7.0.0: Dependencies UX
    pub dep_auto_prompt_missing: bool,

    // v7.0.0: X & Generic public media-page adapters
    pub x_public_only: bool,
    pub x_max_profile_items: usize,
    pub x_max_pages: usize,
    pub x_default_media_filter: String, // "all" | "images" | "videos" | "gifs"
    pub x_folder_template: String,
    pub active_x_cookie_profile_id: Option<String>,
    pub generic_page_max_items: usize,
    pub generic_page_max_pages: usize,
    pub generic_page_concurrency: usize,
    pub generic_page_host_cooldown_ms: u64,
    pub generic_page_folder_template: String,

    // v7.1.0: Per-device resource profile, art galleries & bounded tuning
    pub resource_profile: String, // "battery_saver" | "balanced" | "performance" | "max_throughput" | "custom"
    pub resource_profile_prompted_v710: bool,
    pub thumbnail_prefetch_count: usize,
    pub thumbnail_max_px: u32,
    pub db_write_batch_size: usize,
    pub stream_chunk_kb: usize,
    pub pixiv_max_works: usize,
    pub pixiv_save_metadata_sidecar: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_mode: DownloadMode::Audio,
            output_dir: get_default_output_dir().to_string_lossy().to_string(),
            check_deps_on_startup: true,
            confirm_before_cancel: true,
            confirm_before_modify_library: true,
            auto_open_output_on_complete: false,

            audio_format: "mp3".to_string(),
            bitrate_kbps: 320,
            custom_bitrate_kbps: 256,
            quality_mode: QualityMode::BestAvailable,
            embed_metadata: true,
            embed_artwork: true,
            filename_template: DEFAULT_FILENAME_TEMPLATE.to_string(),

            video_container: "mp4".to_string(),
            video_resolution: "best".to_string(),
            video_codec_pref: "auto".to_string(),
            video_audio_pref: "m4a".to_string(),
            video_merge_no_reencode: true,
            video_embed_thumbnail: false,
            video_filename_template: DEFAULT_VIDEO_FILENAME_TEMPLATE.to_string(),

            folder_structure: String::new(),
            playlist_folder_template: DEFAULT_PLAYLIST_FOLDER_TEMPLATE.to_string(),
            release_folder_template: DEFAULT_RELEASE_FOLDER_TEMPLATE.to_string(),
            video_channel_folder_template: "{channel_name}".to_string(),
            create_folder_icons: true,
            icon_prefer_artwork_over_frame: true,
            icon_first_frame_fallback: true,
            icon_first_frame_max_height: 1080,
            conflict_policy: ConflictPolicy::Skip,

            concurrency: 3,
            playlist_concurrency: 2,
            max_retries: 3,
            retry_backoff_seconds: 2.0,
            network_timeout_seconds: HTTP_DEFAULT_TIMEOUT_SECS,
            resume_partial: true,
            detect_duplicates: true,

            enrich_metadata: true,
            enable_musicbrainz: true,
            enable_itunes: true,
            enable_cover_art_archive: true,
            prefer_front_cover: true,
            max_artwork_size_px: 1200,
            cache_ttl_hours: 24,

            prefer_youtube_music_audio: true,
            allow_youtube_video_fallback: false,
            default_audio_channel_tab: "releases".to_string(),
            default_video_channel_tab: "videos".to_string(),
            active_cookie_profile_id: None,
            cookie_storage_dir: String::new(),
            ytdlp_extra_notes: String::new(),
            keep_omv_ugc_in_music_playlists: true,
            use_ytm_html_fallback: true,

            enable_public_spotify_fetch: true,
            enable_browser_playlist_fallback: true,
            search_provider: "ytmsearch".to_string(),
            search_result_limit: 8,
            match_auto_threshold: DEFAULT_MATCH_AUTO_THRESHOLD,
            match_review_threshold: DEFAULT_MATCH_REVIEW_THRESHOLD,
            authorization_mode: AuthorizationMode::ConfirmDiscovery,

            dep_update_policy: UpdatePolicy::Notify,
            ytdlp_channel: UpdateChannel::Stable,
            check_updates_interval_hours: 12,
            allow_intense_repo_ffmpeg_fallback: true,
            check_app_updates_on_startup: false,
            dismissed_update_version: None,

            notify_individual: NotificationChannel::None,
            notify_playlist: NotificationChannel::Notification,
            notify_batch: NotificationChannel::Both,
            notify_queue_complete: NotificationChannel::Both,
            notify_failure: NotificationChannel::Both,
            notify_attention: NotificationChannel::Both,
            notify_social_batch: NotificationChannel::Both,
            notify_universal: NotificationChannel::Notification,
            notify_conversion: NotificationChannel::Notification,
            notify_app_update: NotificationChannel::Notification,
            notify_tool_update: NotificationChannel::Notification,
            notify_device_connect: NotificationChannel::Both,
            notification_defaults_v2_migrated: true,
            sound_enabled: true,
            sound_choice: "soft_chime".to_string(),
            sound_volume_percent: 70,
            custom_sound_path: String::new(),

            device_connect_enabled: false,
            device_connect_name: default_device_name(),
            device_connect_port: 47_831,
            device_connect_auto_accept_pairing: false,

            clipboard_watch_enabled: false,
            clipboard_consent_granted: false,
            recent_output_dirs: Vec::new(),

            theme: "system".to_string(),
            accent: "intense".to_string(),

            log_level: "INFO".to_string(),
            ffmpeg_dir: String::new(),
            ytdlp_path: String::new(),
            deno_path: String::new(),
            proxy_url: String::new(),
            user_agent_override: String::new(),

            max_concurrent_conversions: 2,
            universal_keep_original: false,
            universal_delete_temp: true,
            universal_allow_local_network: false,
            universal_max_download_mb: 0,
            universal_default_dest: String::new(),
            sevenzip_path: String::new(),
            pandoc_path: String::new(),
            libreoffice_path: String::new(),
            libvips_path: String::new(),

            social_public_resolution_enabled: true,
            social_oembed_enabled: true,
            social_preview_cache_enabled: true,
            social_preview_cache_ttl_minutes: 60,
            social_min_request_interval_ms: 1200,
            social_oembed_max_per_hour: 900,
            social_max_retries: 3,
            social_concurrency: 2,
            social_default_image_format: "original".to_string(),
            social_default_image_quality: 100,
            social_default_video_format: "original".to_string(),
            social_default_video_resolution: "best".to_string(),
            social_folder_template: "{platform}/{author}/{date}_{post_id}".to_string(),
            social_save_metadata_sidecar: false,
            social_auth_enabled: false,
            active_social_cookie_profile_id: None,
            social_output_dir: String::new(),

            minimize_to_tray_on_close_active: true,
            minimize_to_tray_on_close_always: false,
            resume_after_restart: true,

            notify_progress_enabled: true,
            notify_progress_interval_secs: 3,
            notify_queue_started: false,
            notify_quiet_hours_enabled: false,
            notify_quiet_start: "22:00".to_string(),
            notify_quiet_end: "07:00".to_string(),

            show_footer_metrics: true,
            show_footer_speed: true,
            show_footer_ram: true,
            show_footer_cpu: true,
            metrics_sample_interval_ms: 2000,
            thumbnail_cache_mb: 64,
            ui_refresh_interval_ms: 400,

            high_contrast: false,
            reduced_motion: false,
            ui_scale_percent: 100,

            dep_auto_prompt_missing: true,

            x_public_only: false,
            x_max_profile_items: 500,
            x_max_pages: 100,
            x_default_media_filter: "all".to_string(),
            x_folder_template: "x/{author}/{date}_{post_id}".to_string(),
            active_x_cookie_profile_id: None,
            generic_page_max_items: 500,
            generic_page_max_pages: 50,
            generic_page_concurrency: 3,
            generic_page_host_cooldown_ms: 1000,
            generic_page_folder_template: "media/{author}/{date}_{post_id}".to_string(),

            resource_profile: "balanced".to_string(),
            resource_profile_prompted_v710: false,
            thumbnail_prefetch_count: 12,
            thumbnail_max_px: 480,
            db_write_batch_size: 25,
            stream_chunk_kb: 64,
            pixiv_max_works: 200,
            pixiv_save_metadata_sidecar: false,
        }
    }
}

impl AppSettings {
    pub fn validate(&mut self) {
        self.concurrency = self.concurrency.clamp(1, 12);
        self.playlist_concurrency = self.playlist_concurrency.clamp(1, 8);
        self.max_concurrent_conversions = self.max_concurrent_conversions.clamp(1, 6);
        self.universal_max_download_mb = self.universal_max_download_mb.min(102_400);
        self.social_preview_cache_ttl_minutes = self.social_preview_cache_ttl_minutes.clamp(5, 1440);
        self.social_min_request_interval_ms = self.social_min_request_interval_ms.clamp(300, 10_000);
        self.social_oembed_max_per_hour = self.social_oembed_max_per_hour.clamp(10, 1000);
        self.social_max_retries = self.social_max_retries.clamp(0, 6);
        self.social_concurrency = self.social_concurrency.clamp(1, 6);
        self.social_default_image_quality = self.social_default_image_quality.clamp(1, 100);
        if self.social_folder_template.trim().is_empty() {
            self.social_folder_template = "{platform}/{author}/{date}_{post_id}".to_string();
        }
        let sif = self.social_default_image_format.to_lowercase();
        if !["original", "jpg", "png", "webp", "avif", "bmp", "tiff"].contains(&sif.as_str()) {
            self.social_default_image_format = "original".to_string();
        } else {
            self.social_default_image_format = sif;
        }
        let svf = self.social_default_video_format.to_lowercase();
        if !["original", "mp4", "mkv", "webm"].contains(&svf.as_str()) {
            self.social_default_video_format = "original".to_string();
        } else {
            self.social_default_video_format = svf;
        }
        self.max_retries = self.max_retries.clamp(0, 10);
        self.retry_backoff_seconds = self.retry_backoff_seconds.clamp(0.5, 30.0);
        self.network_timeout_seconds = self.network_timeout_seconds.clamp(5, 120);
        self.max_artwork_size_px = self.max_artwork_size_px.clamp(300, 3000);
        self.cache_ttl_hours = self.cache_ttl_hours.clamp(1, 720);
        self.search_result_limit = self.search_result_limit.clamp(3, 15);
        self.match_auto_threshold = self.match_auto_threshold.clamp(0.50, 0.99);
        self.match_review_threshold = self.match_review_threshold.clamp(0.30, 0.90);
        self.custom_bitrate_kbps = self.custom_bitrate_kbps.clamp(32, 512);
        self.icon_first_frame_max_height = self.icon_first_frame_max_height.clamp(240, 2160);
        self.check_updates_interval_hours = self.check_updates_interval_hours.clamp(1, 168);

        let af = self.audio_format.to_lowercase();
        if !["mp3", "m4a", "aac", "opus", "flac", "wav"].contains(&af.as_str()) {
            self.audio_format = "mp3".to_string();
        } else {
            self.audio_format = af;
        }
        let vc = self.video_container.to_lowercase();
        if !["mp4", "mkv", "webm"].contains(&vc.as_str()) {
            self.video_container = "mp4".to_string();
        } else {
            self.video_container = vc;
        }
        if self.output_dir.trim().is_empty() {
            self.output_dir = get_default_output_dir().to_string_lossy().to_string();
        }
        if self.filename_template.trim().is_empty() {
            self.filename_template = DEFAULT_FILENAME_TEMPLATE.to_string();
        }
        if self.video_filename_template.trim().is_empty() {
            self.video_filename_template = DEFAULT_VIDEO_FILENAME_TEMPLATE.to_string();
        }
        if !["system", "light", "dark", "liquid_glass"].contains(&self.theme.as_str()) {
            self.theme = "system".to_string();
        }
        if !["intense", "slate", "emerald"].contains(&self.accent.as_str()) {
            self.accent = "intense".to_string();
        }
        if !["soft_chime", "crystal_bell", "warm_tone", "subtle_drop", "custom"]
            .contains(&self.sound_choice.as_str())
        {
            self.sound_choice = "soft_chime".to_string();
        }
        self.sound_volume_percent = self.sound_volume_percent.min(100);
        // One-time upgrade for older settings files that defaulted all channels to silent Notification-only.
        if !self.notification_defaults_v2_migrated {
            self.notification_defaults_v2_migrated = true;
            if self.notify_batch == NotificationChannel::Notification {
                self.notify_batch = NotificationChannel::Both;
            }
            if self.notify_failure == NotificationChannel::Notification {
                self.notify_failure = NotificationChannel::Both;
            }
            if self.notify_social_batch == NotificationChannel::Notification {
                self.notify_social_batch = NotificationChannel::Both;
            }
            if self.notify_queue_complete == NotificationChannel::None {
                self.notify_queue_complete = NotificationChannel::Both;
            }
            if self.notify_attention == NotificationChannel::None {
                self.notify_attention = NotificationChannel::Both;
            }
        }
        self.device_connect_name = self.device_connect_name.trim().chars().take(48).collect();
        if self.device_connect_name.is_empty() {
            self.device_connect_name = default_device_name();
        }
        if self.device_connect_port != 0 && self.device_connect_port < 1024 {
            self.device_connect_port = 47_831;
        }
        // Never allow clipboard monitoring without explicit user consent.
        if !self.clipboard_consent_granted {
            self.clipboard_watch_enabled = false;
        }
        // Keep recent output dirs unique and capped at 8
        let mut dedup = Vec::new();
        for d in std::mem::take(&mut self.recent_output_dirs) {
            let trimmed = d.trim().to_string();
            if !trimmed.is_empty() && !dedup.contains(&trimmed) {
                dedup.push(trimmed);
            }
        }
        let cur = self.output_dir.trim().to_string();
        if !cur.is_empty() && !dedup.contains(&cur) {
            dedup.insert(0, cur);
        }
        dedup.truncate(8);
        self.recent_output_dirs = dedup;
        if self.match_review_threshold >= self.match_auto_threshold {
            self.match_review_threshold = (self.match_auto_threshold - 0.15).max(0.30);
        }
        self.notify_progress_interval_secs = self.notify_progress_interval_secs.clamp(1, 30);
        self.metrics_sample_interval_ms = self.metrics_sample_interval_ms.clamp(1000, 10_000);
        self.thumbnail_cache_mb = self.thumbnail_cache_mb.clamp(16, 512);
        self.ui_refresh_interval_ms = self.ui_refresh_interval_ms.clamp(100, 2000);
        self.ui_scale_percent = self.ui_scale_percent.clamp(90, 150);
        self.x_max_profile_items = self.x_max_profile_items.clamp(10, 10_000);
        self.x_max_pages = self.x_max_pages.clamp(1, 500);
        if !["all", "images", "videos", "gifs"].contains(&self.x_default_media_filter.as_str()) {
            self.x_default_media_filter = "all".to_string();
        }
        if self.x_folder_template.trim().is_empty() {
            self.x_folder_template = "x/{author}/{date}_{post_id}".to_string();
        }
        self.generic_page_max_items = self.generic_page_max_items.clamp(10, 10_000);
        self.generic_page_max_pages = self.generic_page_max_pages.clamp(1, 500);
        self.generic_page_concurrency = self.generic_page_concurrency.clamp(1, 8);
        self.generic_page_host_cooldown_ms = self.generic_page_host_cooldown_ms.clamp(250, 15_000);
        if self.generic_page_folder_template.trim().is_empty() {
            self.generic_page_folder_template = "media/{author}/{date}_{post_id}".to_string();
        }
        if ![
            "battery_saver",
            "balanced",
            "performance",
            "max_throughput",
            "custom",
        ]
        .contains(&self.resource_profile.as_str())
        {
            self.resource_profile = "balanced".to_string();
        }
        self.thumbnail_prefetch_count = self.thumbnail_prefetch_count.clamp(2, 64);
        self.thumbnail_max_px = self.thumbnail_max_px.clamp(160, 1920);
        self.db_write_batch_size = self.db_write_batch_size.clamp(1, 200);
        self.stream_chunk_kb = self.stream_chunk_kb.clamp(16, 512);
        self.pixiv_max_works = self.pixiv_max_works.clamp(1, 5000);
    }

    /// Overlay compatible fields from legacy SpotifYT `settings.json` JSON value.
    pub fn merge_legacy_spotifyt(&mut self, legacy: &serde_json::Value) {
        let Some(obj) = legacy.as_object() else {
            return;
        };
        if let Some(v) = obj.get("output_dir").and_then(|x| x.as_str()) {
            if !v.trim().is_empty() {
                self.output_dir = v.to_string();
            }
        }
        if let Some(v) = obj.get("audio_format").and_then(|x| x.as_str()) {
            self.audio_format = v.to_lowercase();
        }
        if let Some(v) = obj.get("bitrate_kbps").and_then(|x| x.as_u64()) {
            self.bitrate_kbps = v as u32;
        }
        if let Some(v) = obj.get("custom_bitrate_kbps").and_then(|x| x.as_u64()) {
            self.custom_bitrate_kbps = v as u32;
        }
        if let Some(v) = obj.get("quality_mode").and_then(|x| x.as_str()) {
            if let Ok(qm) = serde_json::from_value(serde_json::Value::String(v.to_string())) {
                self.quality_mode = qm;
            }
        }
        if let Some(v) = obj.get("filename_template").and_then(|x| x.as_str()) {
            self.filename_template = v.to_string();
        }
        if let Some(v) = obj.get("folder_structure").and_then(|x| x.as_str()) {
            self.folder_structure = v.to_string();
        }
        if let Some(v) = obj.get("conflict_policy").and_then(|x| x.as_str()) {
            if let Ok(cp) = serde_json::from_value(serde_json::Value::String(v.to_string())) {
                self.conflict_policy = cp;
            }
        }
        if let Some(v) = obj.get("concurrency").and_then(|x| x.as_u64()) {
            self.concurrency = v as usize;
        }
        if let Some(v) = obj.get("max_retries").and_then(|x| x.as_u64()) {
            self.max_retries = v as u32;
        }
        if let Some(v) = obj.get("retry_backoff_seconds").and_then(|x| x.as_f64()) {
            self.retry_backoff_seconds = v;
        }
        if let Some(v) = obj.get("network_timeout_seconds").and_then(|x| x.as_u64()) {
            self.network_timeout_seconds = v;
        }
        for (key, dst) in [
            ("resume_partial", &mut self.resume_partial),
            ("detect_duplicates", &mut self.detect_duplicates),
            ("embed_metadata", &mut self.embed_metadata),
            ("embed_artwork", &mut self.embed_artwork),
            ("enrich_metadata", &mut self.enrich_metadata),
            ("enable_musicbrainz", &mut self.enable_musicbrainz),
            ("enable_itunes", &mut self.enable_itunes),
            (
                "enable_cover_art_archive",
                &mut self.enable_cover_art_archive,
            ),
            (
                "enable_public_spotify_fetch",
                &mut self.enable_public_spotify_fetch,
            ),
            (
                "enable_browser_playlist_fallback",
                &mut self.enable_browser_playlist_fallback,
            ),
            ("prefer_front_cover", &mut self.prefer_front_cover),
        ] {
            if let Some(b) = obj.get(key).and_then(|x| x.as_bool()) {
                *dst = b;
            }
        }
        if let Some(v) = obj.get("max_artwork_size_px").and_then(|x| x.as_u64()) {
            self.max_artwork_size_px = v as u32;
        }
        if let Some(v) = obj.get("cache_ttl_hours").and_then(|x| x.as_u64()) {
            self.cache_ttl_hours = v;
        }
        if let Some(v) = obj.get("search_provider").and_then(|x| x.as_str()) {
            self.search_provider = v.to_string();
        }
        if let Some(v) = obj.get("search_result_limit").and_then(|x| x.as_u64()) {
            self.search_result_limit = v as usize;
        }
        if let Some(v) = obj.get("match_auto_threshold").and_then(|x| x.as_f64()) {
            self.match_auto_threshold = v;
        }
        if let Some(v) = obj.get("match_review_threshold").and_then(|x| x.as_f64()) {
            self.match_review_threshold = v;
        }
        if let Some(v) = obj.get("authorization_mode").and_then(|x| x.as_str()) {
            if let Ok(am) = serde_json::from_value(serde_json::Value::String(v.to_string())) {
                self.authorization_mode = am;
            }
        }
        if let Some(v) = obj.get("ffmpeg_dir").and_then(|x| x.as_str()) {
            self.ffmpeg_dir = v.to_string();
        }
        if let Some(v) = obj.get("active_cookie_profile_id").and_then(|x| x.as_str()) {
            self.active_cookie_profile_id = Some(v.to_string());
        }
        if let Some(v) = obj.get("theme").and_then(|x| x.as_str()) {
            if ["light", "dark", "system", "liquid_glass"].contains(&v) {
                self.theme = v.to_string();
            }
        }
        self.validate();
    }
}

fn default_device_name() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();
    let trimmed = host.trim();
    if !trimmed.is_empty() {
        return trimmed.chars().take(48).collect();
    }
    if cfg!(target_os = "windows") {
        "IMD Windows PC".to_string()
    } else if cfg!(target_os = "android") {
        "IMD Android Device".to_string()
    } else {
        "IMD Desktop".to_string()
    }
}

#[derive(Clone)]
pub struct SettingsManager {
    path: PathBuf,
    current: Arc<RwLock<AppSettings>>,
}

impl SettingsManager {
    pub fn new(path: Option<PathBuf>) -> Self {
        let p = path.unwrap_or_else(get_settings_path);
        let settings = Self::load_from(&p);
        Self {
            path: p,
            current: Arc::new(RwLock::new(settings)),
        }
    }

    pub fn exists_on_disk(&self) -> bool {
        self.path.is_file()
    }

    fn load_from(path: &Path) -> AppSettings {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(mut parsed) = serde_json::from_str::<AppSettings>(&raw) {
                parsed.validate();
                return parsed;
            }
        }
        AppSettings::default()
    }

    pub fn get(&self) -> AppSettings {
        self.current.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn save(&self, mut next: AppSettings) -> Result<AppSettings, String> {
        next.validate();
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create settings dir: {e}"))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        let serialized = serde_json::to_string_pretty(&next)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        std::fs::write(&tmp, serialized)
            .map_err(|e| format!("Failed to write temp settings: {e}"))?;
        std::fs::rename(&tmp, &self.path)
            .or_else(|_| {
                std::fs::copy(&tmp, &self.path)?;
                let _ = std::fs::remove_file(&tmp);
                Ok::<(), std::io::Error>(())
            })
            .map_err(|e| format!("Failed to save settings: {e}"))?;
        if let Ok(mut slot) = self.current.write() {
            *slot = next.clone();
        }
        Ok(next)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_image_quality_is_100_and_upgrade_preserves_existing_preference() {
        let fresh = AppSettings::default();
        assert_eq!(fresh.social_default_image_quality, 100);
        assert_eq!(fresh.resource_profile, "balanced");
        assert!(!fresh.resource_profile_prompted_v710);
        assert_eq!(fresh.x_max_profile_items, 500);
        assert_eq!(fresh.generic_page_max_items, 500);
        assert_eq!(fresh.generic_page_max_pages, 50);

        // Existing persisted quality (e.g. 82) must survive deserialization on upgrade.
        let legacy_json = r#"{"social_default_image_quality": 82, "x_max_profile_items": 200}"#;
        let mut upgraded: AppSettings = serde_json::from_str(legacy_json).unwrap();
        upgraded.validate();
        assert_eq!(upgraded.social_default_image_quality, 82);
        assert_eq!(upgraded.x_max_profile_items, 200);
        // Missing v7.1.0 fields default cleanly.
        assert_eq!(upgraded.resource_profile, "balanced");
        assert_eq!(upgraded.stream_chunk_kb, 64);

        // Missing image quality field defaults to 100.
        let missing_q: AppSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(missing_q.social_default_image_quality, 100);
    }
}
