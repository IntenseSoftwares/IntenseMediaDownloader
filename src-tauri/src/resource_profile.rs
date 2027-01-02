//! Per-device Resource Profile system (Battery Saver / Low Resource through Maximum Throughput).
//!
//! Profiles map to real, measurable, hard-bounded subsystem controls rather than cosmetic labels.
//! Profiles never disable persistence, checksums, safety validation, or provider rate limits.

use crate::settings::AppSettings;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResourceProfileId {
    BatterySaver,
    #[default]
    Balanced,
    Performance,
    MaxThroughput,
    Custom,
}

impl ResourceProfileId {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::BatterySaver => "battery_saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
            Self::MaxThroughput => "max_throughput",
            Self::Custom => "custom",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "battery_saver" | "low" | "low_resource" | "eco" => Self::BatterySaver,
            "balanced" | "default" => Self::Balanced,
            "performance" | "fast" => Self::Performance,
            "max_throughput" | "maximum" | "max" => Self::MaxThroughput,
            "custom" => Self::Custom,
            _ => Self::Balanced,
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::BatterySaver => "Battery Saver / Low Resource",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
            Self::MaxThroughput => "Maximum Throughput",
            Self::Custom => "Custom",
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::BatterySaver => {
                "Minimizes concurrent jobs, parsing, thumbnail prefetch, and UI refresh to favor low RAM, CPU, and battery draw."
            }
            Self::Balanced => {
                "Recommended general-purpose balance between download speed, responsiveness, and memory usage."
            }
            Self::Performance => {
                "Higher safe parallelism and faster UI/metrics refresh for capable desktops and steady connections."
            }
            Self::MaxThroughput => {
                "Highest safe concurrency, larger stream buffers, and eager pagination within device, thermal, and provider limits."
            }
            Self::Custom => {
                "Advanced per-subsystem limits configured manually in Settings."
            }
        }
    }
}

/// Hard safety ceilings enforced across all profiles, including Custom.
pub const MAX_GLOBAL_CONCURRENCY: usize = 12;
pub const MAX_PLAYLIST_CONCURRENCY: usize = 8;
pub const MAX_SOCIAL_CONCURRENCY: usize = 6;
pub const MAX_GENERIC_PAGE_CONCURRENCY: usize = 8;
pub const MAX_CONVERSIONS: usize = 6;
pub const MAX_THUMB_PREFETCH: usize = 64;
pub const MAX_THUMB_PX: u32 = 1920;
pub const MAX_THUMB_CACHE_MB: u64 = 512;
pub const MAX_STREAM_CHUNK_KB: usize = 512;
pub const MIN_STREAM_CHUNK_KB: usize = 16;
pub const MAX_DB_WRITE_BATCH: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResourceProfilePreset {
    pub id: ResourceProfileId,
    pub label: String,
    pub description: String,
    pub concurrency: usize,
    pub playlist_concurrency: usize,
    pub social_concurrency: usize,
    pub generic_page_concurrency: usize,
    pub generic_page_max_items: usize,
    pub generic_page_max_pages: usize,
    pub x_max_profile_items: usize,
    pub x_max_pages: usize,
    pub max_concurrent_conversions: usize,
    pub thumbnail_prefetch_count: usize,
    pub thumbnail_max_px: u32,
    pub thumbnail_cache_mb: u64,
    pub ui_refresh_interval_ms: u64,
    pub metrics_sample_interval_ms: u64,
    pub db_write_batch_size: usize,
    pub stream_chunk_kb: usize,
    pub notify_progress_interval_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfileRecommendation {
    pub logical_cpus: usize,
    pub recommended_profile: ResourceProfileId,
    pub presets: Vec<ResourceProfilePreset>,
}

pub fn preset_for(id: ResourceProfileId) -> ResourceProfilePreset {
    match id {
        ResourceProfileId::BatterySaver => ResourceProfilePreset {
            id,
            label: id.display_name().to_string(),
            description: id.description().to_string(),
            concurrency: 1,
            playlist_concurrency: 1,
            social_concurrency: 1,
            generic_page_concurrency: 1,
            generic_page_max_items: 150,
            generic_page_max_pages: 20,
            x_max_profile_items: 150,
            x_max_pages: 25,
            max_concurrent_conversions: 1,
            thumbnail_prefetch_count: 4,
            thumbnail_max_px: 256,
            thumbnail_cache_mb: 32,
            ui_refresh_interval_ms: 1000,
            metrics_sample_interval_ms: 5000,
            db_write_batch_size: 10,
            stream_chunk_kb: 32,
            notify_progress_interval_secs: 6,
        },
        ResourceProfileId::Balanced => ResourceProfilePreset {
            id,
            label: id.display_name().to_string(),
            description: id.description().to_string(),
            concurrency: 3,
            playlist_concurrency: 2,
            social_concurrency: 2,
            generic_page_concurrency: 3,
            generic_page_max_items: 500,
            generic_page_max_pages: 50,
            x_max_profile_items: 500,
            x_max_pages: 100,
            max_concurrent_conversions: 2,
            thumbnail_prefetch_count: 12,
            thumbnail_max_px: 480,
            thumbnail_cache_mb: 64,
            ui_refresh_interval_ms: 400,
            metrics_sample_interval_ms: 2000,
            db_write_batch_size: 25,
            stream_chunk_kb: 64,
            notify_progress_interval_secs: 3,
        },
        ResourceProfileId::Performance => ResourceProfilePreset {
            id,
            label: id.display_name().to_string(),
            description: id.description().to_string(),
            concurrency: 6,
            playlist_concurrency: 4,
            social_concurrency: 3,
            generic_page_concurrency: 5,
            generic_page_max_items: 1500,
            generic_page_max_pages: 120,
            x_max_profile_items: 1500,
            x_max_pages: 200,
            max_concurrent_conversions: 3,
            thumbnail_prefetch_count: 24,
            thumbnail_max_px: 720,
            thumbnail_cache_mb: 128,
            ui_refresh_interval_ms: 250,
            metrics_sample_interval_ms: 1500,
            db_write_batch_size: 50,
            stream_chunk_kb: 128,
            notify_progress_interval_secs: 2,
        },
        ResourceProfileId::MaxThroughput => ResourceProfilePreset {
            id,
            label: id.display_name().to_string(),
            description: id.description().to_string(),
            concurrency: 10,
            playlist_concurrency: 6,
            social_concurrency: 4,
            generic_page_concurrency: 8,
            generic_page_max_items: 3000,
            generic_page_max_pages: 250,
            x_max_profile_items: 3000,
            x_max_pages: 350,
            max_concurrent_conversions: 4,
            thumbnail_prefetch_count: 48,
            thumbnail_max_px: 1080,
            thumbnail_cache_mb: 256,
            ui_refresh_interval_ms: 200,
            metrics_sample_interval_ms: 1000,
            db_write_batch_size: 100,
            stream_chunk_kb: 256,
            notify_progress_interval_secs: 2,
        },
        ResourceProfileId::Custom => {
            let mut base = preset_for(ResourceProfileId::Balanced);
            base.id = ResourceProfileId::Custom;
            base.label = ResourceProfileId::Custom.display_name().to_string();
            base.description = ResourceProfileId::Custom.description().to_string();
            base
        }
    }
}

pub fn recommend_for_device() -> HardwareProfileRecommendation {
    let logical_cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let recommended_profile = if logical_cpus <= 2 {
        ResourceProfileId::BatterySaver
    } else if logical_cpus >= 12 {
        ResourceProfileId::Performance
    } else {
        ResourceProfileId::Balanced
    };
    HardwareProfileRecommendation {
        logical_cpus,
        recommended_profile,
        presets: vec![
            preset_for(ResourceProfileId::BatterySaver),
            preset_for(ResourceProfileId::Balanced),
            preset_for(ResourceProfileId::Performance),
            preset_for(ResourceProfileId::MaxThroughput),
        ],
    }
}

/// Apply a named resource profile to `AppSettings` while strictly keeping all values inside
/// hard safety bounds and never weakening provider cooldowns or verification settings.
pub fn apply_profile_to_settings(settings: &mut AppSettings, profile: ResourceProfileId) {
    settings.resource_profile = profile.as_str().to_string();
    if profile == ResourceProfileId::Custom {
        settings.validate();
        return;
    }
    let p = preset_for(profile);
    settings.concurrency = p.concurrency;
    settings.playlist_concurrency = p.playlist_concurrency;
    settings.social_concurrency = p.social_concurrency;
    settings.generic_page_concurrency = p.generic_page_concurrency;
    settings.generic_page_max_items = p.generic_page_max_items;
    settings.generic_page_max_pages = p.generic_page_max_pages;
    settings.x_max_profile_items = p.x_max_profile_items;
    settings.x_max_pages = p.x_max_pages;
    settings.max_concurrent_conversions = p.max_concurrent_conversions;
    settings.thumbnail_prefetch_count = p.thumbnail_prefetch_count;
    settings.thumbnail_max_px = p.thumbnail_max_px;
    settings.thumbnail_cache_mb = p.thumbnail_cache_mb;
    settings.ui_refresh_interval_ms = p.ui_refresh_interval_ms;
    settings.metrics_sample_interval_ms = p.metrics_sample_interval_ms;
    settings.db_write_batch_size = p.db_write_batch_size;
    settings.stream_chunk_kb = p.stream_chunk_kb;
    settings.notify_progress_interval_secs = p.notify_progress_interval_secs;
    // Never lower minimum provider request pacing below safe thresholds.
    if profile == ResourceProfileId::BatterySaver {
        settings.social_min_request_interval_ms = settings.social_min_request_interval_ms.max(1500);
        settings.generic_page_host_cooldown_ms = settings.generic_page_host_cooldown_ms.max(1500);
    }
    settings.validate();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_scale_monotonically_within_hard_safety_bounds() {
        let eco = preset_for(ResourceProfileId::BatterySaver);
        let bal = preset_for(ResourceProfileId::Balanced);
        let perf = preset_for(ResourceProfileId::Performance);
        let max = preset_for(ResourceProfileId::MaxThroughput);

        assert!(eco.concurrency < bal.concurrency);
        assert!(bal.concurrency < perf.concurrency);
        assert!(perf.concurrency < max.concurrency);

        assert!(eco.thumbnail_cache_mb < bal.thumbnail_cache_mb);
        assert!(bal.thumbnail_cache_mb < perf.thumbnail_cache_mb);
        assert!(perf.thumbnail_cache_mb < max.thumbnail_cache_mb);

        assert!(eco.ui_refresh_interval_ms > bal.ui_refresh_interval_ms);
        assert!(bal.ui_refresh_interval_ms > perf.ui_refresh_interval_ms);
        assert!(perf.ui_refresh_interval_ms > max.ui_refresh_interval_ms);

        assert!(eco.stream_chunk_kb < bal.stream_chunk_kb);
        assert!(bal.stream_chunk_kb < perf.stream_chunk_kb);
        assert!(perf.stream_chunk_kb < max.stream_chunk_kb);

        for p in [eco, bal, perf, max] {
            assert!(p.concurrency >= 1 && p.concurrency <= MAX_GLOBAL_CONCURRENCY);
            assert!(
                p.playlist_concurrency >= 1 && p.playlist_concurrency <= MAX_PLAYLIST_CONCURRENCY
            );
            assert!(p.social_concurrency >= 1 && p.social_concurrency <= MAX_SOCIAL_CONCURRENCY);
            assert!(
                p.generic_page_concurrency >= 1
                    && p.generic_page_concurrency <= MAX_GENERIC_PAGE_CONCURRENCY
            );
            assert!(
                p.max_concurrent_conversions >= 1
                    && p.max_concurrent_conversions <= MAX_CONVERSIONS
            );
            assert!(p.thumbnail_prefetch_count <= MAX_THUMB_PREFETCH);
            assert!(p.thumbnail_max_px <= MAX_THUMB_PX);
            assert!(p.thumbnail_cache_mb <= MAX_THUMB_CACHE_MB);
            assert!(
                p.stream_chunk_kb >= MIN_STREAM_CHUNK_KB
                    && p.stream_chunk_kb <= MAX_STREAM_CHUNK_KB
            );
            assert!(p.db_write_batch_size >= 1 && p.db_write_batch_size <= MAX_DB_WRITE_BATCH);
        }
    }

    #[test]
    fn apply_profile_updates_real_settings_and_preserves_custom_and_verification() {
        let mut s = AppSettings::default();
        let orig_interval = s.social_min_request_interval_ms;
        apply_profile_to_settings(&mut s, ResourceProfileId::MaxThroughput);
        assert_eq!(s.resource_profile, "max_throughput");
        assert_eq!(s.concurrency, 10);
        assert_eq!(s.stream_chunk_kb, 256);
        // Provider pacing floor is never weakened by Max Throughput.
        assert_eq!(s.social_min_request_interval_ms, orig_interval);

        // Switching to Custom preserves user-tuned values verbatim (clamped only to hard bounds).
        s.concurrency = 5;
        s.thumbnail_cache_mb = 96;
        apply_profile_to_settings(&mut s, ResourceProfileId::Custom);
        assert_eq!(s.resource_profile, "custom");
        assert_eq!(s.concurrency, 5);
        assert_eq!(s.thumbnail_cache_mb, 96);

        // Battery Saver enforces safe low usage.
        apply_profile_to_settings(&mut s, ResourceProfileId::BatterySaver);
        assert_eq!(s.concurrency, 1);
        assert_eq!(s.max_concurrent_conversions, 1);
        assert!(s.ui_refresh_interval_ms >= 1000);
        assert!(s.metrics_sample_interval_ms >= 5000);
    }
}
