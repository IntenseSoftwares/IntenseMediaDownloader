//! Provider adapter interface and registry for Social Media & compatible public media pages.
//!
//! Defines a clean, uniform contract (`recognize`, `resolve`, `enumerate`, `refresh_expired_url`,
//! `capabilities`) so platform-specific resolvers and generic HTML/gallery extractors share the
//! exact same unified queue, preview UI, history, retry, deduplication, and notification engine.

use crate::settings::AppSettings;
use crate::social::{SocialDetectedUrl, SocialErrorKind, SocialPlatform, SocialPostPreview};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AdapterCapabilities {
    pub single_item: bool,
    pub profile_or_gallery_batch: bool,
    pub pagination: bool,
    pub refresh_expired_url: bool,
    pub supports_authenticated_session: bool,
    pub supports_browser_assisted_fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProfileAttemptSummary {
    pub profile_id: String,
    pub label: String,
    pub outcome: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnumerationPageResult {
    pub items: Vec<SocialPostPreview>,
    pub next_cursor: Option<String>,
    pub exhausted: bool,
    pub known_total: Option<usize>,
    pub partial_error: Option<String>,
    pub warnings: Vec<String>,
    #[serde(default)]
    pub pages_fetched: usize,
    #[serde(default)]
    pub items_discovered: usize,
    #[serde(default)]
    pub skipped_count: usize,
    #[serde(default)]
    pub duplicate_count: usize,
    #[serde(default)]
    pub posts_scanned: usize,
    #[serde(default)]
    pub unique_media_count: usize,
    #[serde(default)]
    pub cap_reached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_profile_label: Option<String>,
    #[serde(default)]
    pub profile_attempts: Vec<ProfileAttemptSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<SocialErrorKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnostics: Option<Vec<String>>,
}

impl EnumerationPageResult {
    pub fn empty_error(
        partial_error: String,
        warnings: Vec<String>,
        error_kind: Option<SocialErrorKind>,
    ) -> Self {
        Self {
            items: Vec::new(),
            next_cursor: None,
            exhausted: true,
            known_total: Some(0),
            status_reason: Some(partial_error.clone()),
            partial_error: Some(partial_error),
            warnings,
            pages_fetched: 0,
            items_discovered: 0,
            skipped_count: 0,
            duplicate_count: 0,
            posts_scanned: 0,
            unique_media_count: 0,
            cap_reached: false,
            mode: None,
            used_profile_id: None,
            used_profile_label: None,
            profile_attempts: Vec::new(),
            error_kind,
            progress_phase: Some("stopped".to_string()),
            diagnostics: None,
        }
    }
}

#[async_trait]
pub trait MediaPageAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn platform(&self) -> SocialPlatform;
    fn capabilities(&self) -> AdapterCapabilities;
    fn recognize(&self, url: &str) -> Option<SocialDetectedUrl>;

    async fn resolve(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
        use_auth: bool,
    ) -> SocialPostPreview;

    async fn enumerate(
        &self,
        _detected: &SocialDetectedUrl,
        _cursor: Option<&str>,
        _max_items: usize,
        _settings: &AppSettings,
        _use_auth: bool,
    ) -> EnumerationPageResult {
        EnumerationPageResult::empty_error(
            "Batch enumeration is not supported for this adapter.".to_string(),
            Vec::new(),
            Some(SocialErrorKind::UnsupportedContent),
        )
    }

    async fn refresh_expired_url(
        &self,
        detected: &SocialDetectedUrl,
        settings: &AppSettings,
        use_auth: bool,
    ) -> SocialPostPreview {
        self.resolve(detected, settings, use_auth).await
    }
}
