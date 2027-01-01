//! Provider adapter interface and registry for Social Media & compatible public media pages.
//!
//! Defines a clean, uniform contract (`recognize`, `resolve`, `enumerate`, `refresh_expired_url`,
//! `capabilities`) so platform-specific resolvers and generic HTML/gallery extractors share the
//! exact same unified queue, preview UI, history, retry, deduplication, and notification engine.

use crate::settings::AppSettings;
use crate::social::{SocialDetectedUrl, SocialPlatform, SocialPostPreview};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnumerationPageResult {
    pub items: Vec<SocialPostPreview>,
    pub next_cursor: Option<String>,
    pub exhausted: bool,
    pub known_total: Option<usize>,
    pub partial_error: Option<String>,
    pub warnings: Vec<String>,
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
        EnumerationPageResult {
            items: Vec::new(),
            next_cursor: None,
            exhausted: true,
            known_total: Some(0),
            partial_error: Some("Batch enumeration is not supported for this adapter.".to_string()),
            warnings: Vec::new(),
        }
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
