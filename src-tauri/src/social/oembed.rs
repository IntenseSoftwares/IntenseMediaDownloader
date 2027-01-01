//! Official Meta tokenless oEmbed API client (June 15, 2026 update).
//!
//! Supported endpoints (no access token required for public content):
//! - Instagram oEmbed:      https://graph.facebook.com/v27.0/instagram_oembed?url=...&omitscript=true
//! - Threads oEmbed:        https://graph.threads.net/v1.0/oembed?url=... (fallback: graph.threads.com)
//! - Facebook oEmbed Post:  https://graph.facebook.com/v27.0/oembed_post?url=...&omitscript=true
//! - Facebook oEmbed Video: https://graph.facebook.com/v27.0/oembed_video?url=...&omitscript=true
//!
//! Strictly respects Meta's documented 1,000 requests / endpoint / hour limit,
//! deduplicates in-flight calls, caches responses in SQLite with TTL expiry,
//! and treats removed fields (`author_name`, `author_url`, `thumbnail_*`) as strictly optional.
//! Never treats embed HTML as a downloadable media file.

use crate::constants::USER_AGENT;
use crate::db::Database;
use crate::social::{SocialContentType, SocialPlatform};
use reqwest::Client;
use scraper::Html;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

const GRAPH_API_VERSION: &str = "v27.0";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MetaOEmbedResponse {
    pub version: Option<String>,
    pub provider_name: Option<String>,
    pub provider_url: Option<String>,
    #[serde(rename = "type")]
    pub resource_type: Option<String>,
    pub width: Option<u32>,
    /// Safe plain-text snippet derived from embed HTML (for caption preview assistance only).
    pub text_excerpt: Option<String>,
    /// Optional legacy fields — Meta removed these on Facebook/Instagram oEmbed; never assume present.
    pub author_name: Option<String>,
    pub author_url: Option<String>,
    pub thumbnail_url: Option<String>,
    pub endpoint_used: String,
    pub status_code: Option<u16>,
    pub from_cache: bool,
}

#[derive(Debug, Clone)]
pub enum OEmbedError {
    RateLimited(String),
    NotPublicOrAuthRequired(String),
    NotFound(String),
    Unavailable(String),
}

struct EndpointLimiter {
    timestamps: HashMap<String, VecDeque<Instant>>,
}

#[derive(Clone)]
pub struct MetaOEmbedClient {
    http: Client,
    db: Database,
    limiter: Arc<Mutex<EndpointLimiter>>,
    inflight: Arc<tokio::sync::Mutex<HashMap<String, Arc<Notify>>>>,
}

impl MetaOEmbedClient {
    pub fn new(db: Database, timeout_secs: u64) -> Self {
        let http = Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.clamp(5, 30)))
            .build()
            .unwrap_or_default();
        Self {
            http,
            db,
            limiter: Arc::new(Mutex::new(EndpointLimiter {
                timestamps: HashMap::new(),
            })),
            inflight: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
        }
    }

    fn acquire_budget(&self, endpoint_key: &str, max_per_hour: u32) -> bool {
        let cap = max_per_hour.clamp(1, 1000) as usize;
        let window = Duration::from_secs(3600);
        let now = Instant::now();
        let Ok(mut g) = self.limiter.lock() else {
            return false;
        };
        let q = g.timestamps.entry(endpoint_key.to_string()).or_default();
        while let Some(&front) = q.front() {
            if now.duration_since(front) >= window {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= cap {
            return false;
        }
        q.push_back(now);
        true
    }

    pub async fn fetch(
        &self,
        platform: SocialPlatform,
        content_type: SocialContentType,
        canonical_url: &str,
        post_id: Option<&str>,
        cache_enabled: bool,
        cache_ttl_minutes: u64,
        max_per_hour: u32,
        force_refresh: bool,
    ) -> Result<MetaOEmbedResponse, OEmbedError> {
        let (endpoint_key, endpoint_urls) = match platform {
            SocialPlatform::Instagram => (
                "instagram_oembed",
                vec![format!(
                    "https://graph.facebook.com/{GRAPH_API_VERSION}/instagram_oembed"
                )],
            ),
            SocialPlatform::Threads => (
                "threads_oembed",
                vec![
                    "https://graph.threads.net/v1.0/oembed".to_string(),
                    "https://graph.threads.com/v1.0/oembed".to_string(),
                ],
            ),
            SocialPlatform::Facebook => {
                if matches!(content_type, SocialContentType::Reel | SocialContentType::Video) {
                    (
                        "facebook_oembed_video",
                        vec![format!(
                            "https://graph.facebook.com/{GRAPH_API_VERSION}/oembed_video"
                        )],
                    )
                } else {
                    (
                        "facebook_oembed_post",
                        vec![format!(
                            "https://graph.facebook.com/{GRAPH_API_VERSION}/oembed_post"
                        )],
                    )
                }
            }
            SocialPlatform::X => (
                "x_oembed",
                vec!["https://publish.twitter.com/oembed".to_string()],
            ),
            SocialPlatform::GenericWeb => {
                return Err(OEmbedError::NotFound(
                    "oEmbed is not applicable to generic public media pages.".to_string(),
                ));
            }
        };

        let cache_key = format!("oembed:{endpoint_key}:{canonical_url}");
        if cache_enabled && !force_refresh {
            if let Some((payload, _)) = self.db.get_social_preview_cache(&cache_key) {
                if let Ok(mut cached) = serde_json::from_str::<MetaOEmbedResponse>(&payload) {
                    cached.from_cache = true;
                    return Ok(cached);
                }
            }
        }

        // Deduplicate concurrent identical requests.
        let (notify, is_leader) = {
            let mut map = self.inflight.lock().await;
            if let Some(n) = map.get(&cache_key) {
                (n.clone(), false)
            } else {
                let n = Arc::new(Notify::new());
                map.insert(cache_key.clone(), n.clone());
                (n, true)
            }
        };
        if !is_leader {
            let _ = tokio::time::timeout(Duration::from_secs(15), notify.notified()).await;
            if cache_enabled {
                if let Some((payload, _)) = self.db.get_social_preview_cache(&cache_key) {
                    if let Ok(mut cached) = serde_json::from_str::<MetaOEmbedResponse>(&payload) {
                        cached.from_cache = true;
                        return Ok(cached);
                    }
                }
            }
        }

        let res = self
            .fetch_uncached(
                endpoint_key,
                &endpoint_urls,
                canonical_url,
                max_per_hour,
            )
            .await;

        if let Ok(ref ok_val) = res {
            if cache_enabled {
                if let Ok(json) = serde_json::to_string(ok_val) {
                    let _ = self.db.save_social_preview_cache(
                        &cache_key,
                        platform.as_str(),
                        post_id,
                        canonical_url,
                        &json,
                        cache_ttl_minutes,
                    );
                }
            }
        }

        if is_leader {
            let mut map = self.inflight.lock().await;
            map.remove(&cache_key);
            notify.notify_waiters();
        }

        res
    }

    async fn fetch_uncached(
        &self,
        endpoint_key: &str,
        endpoint_urls: &[String],
        canonical_url: &str,
        max_per_hour: u32,
    ) -> Result<MetaOEmbedResponse, OEmbedError> {
        if !self.acquire_budget(endpoint_key, max_per_hour) {
            return Err(OEmbedError::RateLimited(format!(
                "Local hourly limit ({max_per_hour}/hr) reached for {endpoint_key}. Try again later."
            )));
        }

        let mut last_err = OEmbedError::Unavailable("oEmbed endpoint unavailable.".to_string());
        for ep in endpoint_urls {
            let mut req = self.http.get(ep).query(&[("url", canonical_url)]);
            if endpoint_key != "threads_oembed" {
                req = req.query(&[("omitscript", "true")]);
            }
            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) => {
                    last_err = OEmbedError::Unavailable(format!("oEmbed network error: {e}"));
                    continue;
                }
            };
            let code = resp.status().as_u16();
            if code == 429 {
                return Err(OEmbedError::RateLimited(
                    "Meta oEmbed returned HTTP 429 (rate limited).".to_string(),
                ));
            }
            let body = resp.text().await.unwrap_or_default();
            if code == 404 {
                last_err = OEmbedError::NotFound("oEmbed reported content not found.".to_string());
                continue;
            }
            if code == 401 || code == 403 {
                let low = body.to_lowercase();
                if low.contains("private") || low.contains("requires login") {
                    return Err(OEmbedError::NotPublicOrAuthRequired(
                        "Content is not publicly embeddable.".to_string(),
                    ));
                }
                last_err = OEmbedError::Unavailable(format!(
                    "Meta oEmbed returned HTTP {code} (endpoint may require token on this content or be restricted)."
                ));
                continue;
            }
            if !(200..300).contains(&code) {
                last_err = OEmbedError::Unavailable(format!("oEmbed returned HTTP {code}."));
                continue;
            }
            let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) else {
                last_err = OEmbedError::Unavailable("Invalid JSON from oEmbed endpoint.".into());
                continue;
            };
            if let Some(err_obj) = json.get("error") {
                let msg = err_obj
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("oEmbed error");
                let low = msg.to_lowercase();
                if low.contains("rate") || low.contains("limit") {
                    return Err(OEmbedError::RateLimited(msg.to_string()));
                }
                if low.contains("not found") || low.contains("does not exist") {
                    return Err(OEmbedError::NotFound(msg.to_string()));
                }
                return Err(OEmbedError::Unavailable(msg.to_string()));
            }

            let html_excerpt = json
                .get("html")
                .and_then(|v| v.as_str())
                .and_then(extract_safe_text_from_oembed_html);

            return Ok(MetaOEmbedResponse {
                version: json.get("version").and_then(|v| v.as_str()).map(str::to_string),
                provider_name: json
                    .get("provider_name")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                provider_url: json
                    .get("provider_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                resource_type: json.get("type").and_then(|v| v.as_str()).map(str::to_string),
                width: json.get("width").and_then(|v| v.as_u64()).map(|n| n as u32),
                text_excerpt: html_excerpt,
                // Strictly optional — removed by Meta on Facebook/Instagram oEmbed!
                author_name: json
                    .get("author_name")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .filter(|s| !s.trim().is_empty()),
                author_url: json
                    .get("author_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .filter(|s| !s.trim().is_empty()),
                thumbnail_url: json
                    .get("thumbnail_url")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .filter(|s| !s.trim().is_empty()),
                endpoint_used: endpoint_key.to_string(),
                status_code: Some(code),
                from_cache: false,
            });
        }

        Err(last_err)
    }
}

/// Safely extracts plain visible text from oEmbed HTML (no script execution, never extracts media download URLs).
fn extract_safe_text_from_oembed_html(embed_html: &str) -> Option<String> {
    let doc = Html::parse_fragment(embed_html);
    let mut parts = Vec::new();
    for text in doc.root_element().text() {
        let t = text.trim();
        if !t.is_empty()
            && !t.eq_ignore_ascii_case("View this post on Instagram")
            && !t.eq_ignore_ascii_case("View on Threads")
            && !t.starts_with("A post shared by ")
        {
            parts.push(t);
        }
    }
    let joined = parts.join(" ").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined.chars().take(600).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_optional_fields_without_assuming_deprecated_ones() {
        let sample = r#"<blockquote class="instagram-media"><p>Sunset over the coast</p><a>View this post on Instagram</a></blockquote>"#;
        let excerpt = extract_safe_text_from_oembed_html(sample).unwrap();
        assert!(excerpt.contains("Sunset over the coast"));
        assert!(!excerpt.contains("View this post on Instagram"));
    }

    #[test]
    fn rate_limiter_enforces_hourly_cap() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("oe.db"))).unwrap();
        let client = MetaOEmbedClient::new(db, 10);
        assert!(client.acquire_budget("instagram_oembed", 2));
        assert!(client.acquire_budget("instagram_oembed", 2));
        assert!(!client.acquire_budget("instagram_oembed", 2));
        // Independent endpoint has its own budget
        assert!(client.acquire_budget("threads_oembed", 2));
    }
}
