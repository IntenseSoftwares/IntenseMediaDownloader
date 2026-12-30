//! Pure-Rust YouTube Music & Channel scraper + public InnerTube `WEB_REMIX` client.
//!
//! Clean-room design informed by public `WEB_REMIX` protocol behavior:
//! - Dynamically retrieves and caches the current client version and anonymous `visitorData`
//!   from `https://music.youtube.com` (24-hour TTL, fallback version only when unavailable).
//! - Sends full desktop `WEB_REMIX` context and headers (`X-YouTube-Client-Name: 67`,
//!   `X-YouTube-Client-Version`, `X-Origin`, `X-Goog-Visitor-Id`, `platform: "DESKTOP"`,
//!   UTC offset, SSL flag, and anonymous `SOCS` consent cookie).
//! - Queries `youtubei/v1/search` using the verified Songs filter first, validates shelf
//!   category, parses all search and continuation response structures, deduplicates by video ID,
//!   and preserves exact candidate provenance (`OfficialArtTrack` vs `YtmCatalogueSong` vs
//!   `OfficialMusicVideo` vs `UserGeneratedVideo` vs `Unknown`).
//! - Never bypasses CAPTCHAs, consent walls, authentication requirements, or regional blocks.

use crate::artwork::{
    is_ordinary_video_thumbnail_url, is_square_aspect, upgrade_ytm_square_artwork_url,
};
use crate::constants::BROWSER_USER_AGENT;
use crate::models::{ArtistCredit, DiscoveredPlaylist, MatchCandidate, MusicMediaClass};
use crate::paths::get_cache_dir;
use crate::text::{normalize_whitespace, parse_duration_text, parse_year};
use crate::url_parser::{
    as_music_playlist_url, as_music_track_url, as_youtube_playlist_url, is_valid_video_id,
    normalize_channel_url,
};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const YTM_ORIGIN: &str = "https://music.youtube.com";
const YTM_ANDROID_VR_ORIGIN: &str = "https://youtubei.googleapis.com";
const YTM_ANDROID_VR_VERSION: &str = "1.73.21";
/// Verified YouTube Music InnerTube search filter params for **Songs**.
pub const YTM_SONGS_FILTER_PARAMS: &str = "EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D";
/// Controlled secondary Songs filter fallback.
pub const YTM_SONGS_FILTER_PARAMS_ALT: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
/// Fallback client version used ONLY when live homepage discovery is unavailable.
pub const YTM_FALLBACK_CLIENT_VER: &str = "1.20261006.10.00";
const YTM_CONSENT_COOKIE: &str = "SOCS=CAISAiAD";
const YTM_CLIENT_CACHE_TTL_SECS: u64 = 24 * 3600;
const YTM_PAGE_RETRY_BACKOFF_SECS: u64 = 30;
const YTM_KEPT_VISITOR_RETRY_SECS: u64 = 10 * 60;
const YTM_MAX_CONTINUATION_PAGES_CAP: usize = 4;

static PUSH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?s)initialData\.push\(\{\s*path:\s*'([^']+)'\s*,\s*params:\s*JSON\.parse\('(?:\\.|[^'\\])*'\)\s*,\s*data:\s*'((?:\\.|[^'\\])*)'\s*\}\)").unwrap()
});
static INITIAL_DATA_START_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?:(?:var\s+)?ytInitialData|"ytInitialData"|window\["ytInitialData"\])\s*[:=]\s*"#,
    )
    .unwrap()
});
static VIEWS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\d[\d.,]*\s*[KMB]?\s*(?:views?|plays?|likes?)$").unwrap());
static YEAR_ONLY_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(19\d{2}|20\d{2})$").unwrap());
static JOINER_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(?:,|&|\+|/|x|×|and|feat\.?|ft\.?|featuring)$").unwrap());

const BLOCKED_MARKERS: &[&str] = &[
    "google.com/sorry",
    "recaptcha",
    "hcaptcha",
    "cf-turnstile",
    "verify you are human",
    "unusual traffic from your computer",
    "our systems have detected unusual traffic",
];
const REGION_STUB_MARKERS: &[&str] = &["available in your country", "available in your area"];
const TYPE_TOKENS: &[&str] = &[
    "song", "video", "album", "single", "ep", "artist", "playlist", "podcast", "episode", "profile",
];
const NON_SONG_SHELF_TITLES: &[&str] = &[
    "videos",
    "albums",
    "singles",
    "artists",
    "playlists",
    "community playlists",
    "featured playlists",
    "podcasts",
    "episodes",
    "profiles",
];

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn unix_now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn local_utc_offset_minutes() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct YtmClientCache {
    pub client_version: String,
    pub visitor_data: String,
    #[serde(default)]
    pub gl: String,
    pub fetched_at_unix: u64,
}

impl YtmClientCache {
    pub fn effective_version(&self) -> &str {
        let v = self.client_version.trim();
        if v.is_empty() {
            YTM_FALLBACK_CLIENT_VER
        } else {
            v
        }
    }

    pub fn effective_gl(&self) -> &str {
        let g = self.gl.trim();
        if g.is_empty() {
            "US"
        } else {
            g
        }
    }
}

#[derive(Default)]
struct ClientCacheState {
    loaded: bool,
    cached: Option<YtmClientCache>,
    failed_at_unix: u64,
    page_failed: bool,
    region_unavailable: bool,
}

static SHARED_CLIENT_STATE: Lazy<Arc<Mutex<ClientCacheState>>> =
    Lazy::new(|| Arc::new(Mutex::new(ClientCacheState::default())));

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YtmApiError {
    Unauthorized(u16),
    Forbidden(String),
    RateLimited,
    ConsentOrChallenge(String),
    RegionUnavailable,
    InvalidJson(String),
    UnexpectedStatus(u16, String),
    BadRequest(String),
    Network(String),
}

impl std::fmt::Display for YtmApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized(code) => {
                write!(f, "YouTube Music declined request (HTTP {code}).")
            }
            Self::Forbidden(msg) if msg.is_empty() => {
                write!(f, "YouTube Music refused request (HTTP 403).")
            }
            Self::Forbidden(msg) => {
                write!(f, "YouTube Music refused request (HTTP 403: {msg}).")
            }
            Self::RateLimited => {
                write!(f, "YouTube Music rate-limited the request (HTTP 429).")
            }
            Self::ConsentOrChallenge(msg) => write!(f, "{msg}"),
            Self::RegionUnavailable => {
                write!(f, "YouTube Music is not available in this region.")
            }
            Self::InvalidJson(msg) => write!(f, "Invalid YouTube Music JSON response: {msg}"),
            Self::UnexpectedStatus(code, msg) if msg.is_empty() => {
                write!(f, "YouTube Music returned HTTP {code}.")
            }
            Self::UnexpectedStatus(code, msg) => {
                write!(f, "YouTube Music returned HTTP {code}: {msg}.")
            }
            Self::BadRequest(msg) => write!(f, "YouTube Music rejected request (HTTP 400: {msg})."),
            Self::Network(msg) => write!(f, "YouTube Music request failed: {msg}"),
        }
    }
}

impl YtmApiError {
    fn is_retryable(&self) -> bool {
        match self {
            Self::BadRequest(_) | Self::RateLimited => true,
            Self::Forbidden(msg) => !msg.to_ascii_lowercase().contains("permission"),
            Self::UnexpectedStatus(code, _) => *code >= 500,
            _ => false,
        }
    }

    fn wants_fresh_context(&self) -> bool {
        matches!(self, Self::BadRequest(_))
    }
}

fn is_bot_gated(html: &str, final_url: &str) -> bool {
    if final_url.to_lowercase().contains("consent.youtube.com") {
        return true;
    }
    let sample = &html[..html.len().min(12000)].to_lowercase();
    BLOCKED_MARKERS.iter().any(|m| sample.contains(m))
}

fn is_region_stub(html: &str) -> bool {
    let low = html[..html.len().min(16000)].to_ascii_lowercase();
    REGION_STUB_MARKERS.iter().any(|m| low.contains(m))
}

fn extract_quoted_field<'a>(src: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":\"");
    let start = src.find(&needle)? + needle.len();
    let end = src[start..].find('"')?;
    let val = &src[start..start + end];
    (!val.is_empty()).then_some(val)
}

fn extract_response_visitor(data: &Value) -> Option<String> {
    data.get("responseContext")
        .and_then(|rc| rc.get("visitorData"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn parse_homepage_context(
    html: &str,
    final_url: &str,
    cookie_visitor: Option<String>,
) -> Result<YtmClientCache, YtmApiError> {
    let is_consent_host = final_url.to_lowercase().contains("consent.");
    if is_bot_gated(html, final_url) {
        return Err(YtmApiError::ConsentOrChallenge(
            "YouTube Music presented a consent/verification gate; refusing to bypass.".to_string(),
        ));
    }
    if !html.contains("\"INNERTUBE_CONTEXT_GL\"") && html.len() < 100_000 {
        if is_consent_host {
            return Err(YtmApiError::ConsentOrChallenge(
                "YouTube Music redirected to a cookie consent page.".to_string(),
            ));
        }
        if is_region_stub(html) {
            return Err(YtmApiError::RegionUnavailable);
        }
        return Err(YtmApiError::ConsentOrChallenge(
            "YouTube Music returned an unexpected short page instead of the web client."
                .to_string(),
        ));
    }
    let version = extract_quoted_field(html, "INNERTUBE_CLIENT_VERSION")
        .or_else(|| extract_quoted_field(html, "INNERTUBE_CONTEXT_CLIENT_VERSION"))
        .unwrap_or(YTM_FALLBACK_CLIENT_VER)
        .to_string();
    let visitor_data = cookie_visitor
        .filter(|s| !s.is_empty())
        .or_else(|| extract_quoted_field(html, "VISITOR_DATA").map(str::to_string))
        .unwrap_or_default();
    let gl = extract_quoted_field(html, "INNERTUBE_CONTEXT_GL")
        .unwrap_or("US")
        .to_string();

    Ok(YtmClientCache {
        client_version: version,
        visitor_data,
        gl,
        fetched_at_unix: unix_now_secs(),
    })
}

fn load_client_cache(path: &Path) -> Option<YtmClientCache> {
    let raw = std::fs::read_to_string(path).ok()?;
    let parsed = serde_json::from_str::<YtmClientCache>(&raw).ok()?;
    if parsed.client_version.trim().is_empty() && parsed.visitor_data.trim().is_empty() {
        return None;
    }
    Some(parsed)
}

fn save_client_cache(path: &Path, cache: &YtmClientCache) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(cache) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, &bytes).is_ok() {
            if std::fs::rename(&tmp, path).is_err() {
                let _ = std::fs::copy(&tmp, path);
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
}

/// Extract a balanced JSON object from `ytInitialData` using serde_json::Deserializer.
pub fn extract_yt_initial_data(html: &str) -> Option<Value> {
    let doc = Html::parse_document(html);
    if let Ok(sel) = Selector::parse("script") {
        for el in doc.select(&sel) {
            let text = el.text().collect::<String>();
            if text.contains("ytInitialData") {
                if let Some(val) = decode_initial_data_from_text(&text) {
                    return Some(val);
                }
            }
        }
    }
    decode_initial_data_from_text(html)
}

fn decode_initial_data_from_text(text: &str) -> Option<Value> {
    for m in INITIAL_DATA_START_RE.find_iter(text) {
        let rest = &text[m.end()..];
        let Some(brace_off) = rest.find('{') else {
            continue;
        };
        let slice = &rest[brace_off..];
        let mut stream = serde_json::Deserializer::from_str(slice).into_iter::<Value>();
        if let Some(Ok(val)) = stream.next() {
            if val.is_object() {
                return Some(val);
            }
        }
    }
    None
}

fn decode_js_single_quoted(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('\'') => out.push('\''),
            Some('/') => out.push('/'),
            Some('b') => out.push('\x08'),
            Some('f') => out.push('\x0c'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('x') => {
                let h: String = chars.by_ref().take(2).collect();
                if let Ok(v) = u32::from_str_radix(&h, 16) {
                    if let Some(ch) = char::from_u32(v) {
                        out.push(ch);
                    }
                }
            }
            Some('u') => {
                let h: String = chars.by_ref().take(4).collect();
                if let Ok(v) = u32::from_str_radix(&h, 16) {
                    if let Some(ch) = char::from_u32(v) {
                        out.push(ch);
                    }
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

/// Extract pushed InnerTube JSON payload for a matching path (e.g. `"/search"` or `"/browse"`).
pub fn extract_pushed_json(html: &str, path_substr: &str) -> Option<Value> {
    for cap in PUSH_RE.captures_iter(html) {
        let path = cap.get(1)?.as_str().replace("\\/", "/");
        if !path.contains(path_substr) {
            continue;
        }
        let decoded = decode_js_single_quoted(cap.get(2)?.as_str());
        if let Ok(v) = serde_json::from_str::<Value>(&decoded) {
            if v.is_object() {
                return Some(v);
            }
        }
    }
    extract_yt_initial_data(html)
}

fn extract_og_image(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse(r#"meta[property="og:image"]"#).ok()?;
    let url = doc.select(&sel).next()?.value().attr("content")?.trim();
    if url.is_empty() || is_ordinary_video_thumbnail_url(url) {
        return None;
    }
    Some(upgrade_ytm_square_artwork_url(url))
}

#[derive(Debug, Clone)]
pub struct MusicTrackRow {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_credits: Vec<ArtistCredit>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub artwork_url: Option<String>,
    pub duration_seconds: Option<f64>,
    pub video_type: String,
    pub media_class: MusicMediaClass,
    pub is_explicit: bool,
    pub original_video_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MusicTrackInfo {
    pub video_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub artists: Vec<String>,
    pub artist_credits: Vec<ArtistCredit>,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub release_year: Option<i32>,
    pub duration_seconds: Option<f64>,
    pub artwork_url: Option<String>,
    pub music_video_type: String,
    pub media_class: MusicMediaClass,
    pub is_explicit: bool,
}

impl MusicTrackInfo {
    pub fn is_atv(&self) -> bool {
        self.music_video_type
            .eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV")
    }
}

#[derive(Debug, Clone)]
pub struct MusicPlaylistInfo {
    pub playlist_id: String,
    pub title: Option<String>,
    pub owner: Option<String>,
    pub artwork_url: Option<String>,
    pub reported_count: Option<u32>,
    pub tracks: Vec<MusicTrackRow>,
    pub pages_fetched: usize,
}

/// Destination returned by YouTube Music's `navigation/resolve_url` or browse-ID classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YtmTarget {
    Artist(String),
    Album(String),
    Playlist(String),
    Song(String),
}

/// Pagination descriptor for an artist's "More" releases grid (e.g. Singles & EPs, Albums).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YtmArtistReleaseSource {
    pub browse_id: String,
    pub params: String,
    pub continuation: Option<String>,
    pub is_single: bool,
}

/// Card parsed from a `musicTwoRowItemRenderer` inside an artist page or releases grid.
#[derive(Debug, Clone)]
pub struct YtmArtistCard {
    pub target: YtmTarget,
    pub title: String,
    pub subtitle: String,
    pub artwork_url: Option<String>,
    pub playlist_id: Option<String>,
    pub track_count: Option<u32>,
    pub is_single: bool,
}

/// A release carousel shelf on a native YouTube Music artist page (e.g. Albums, Singles & EPs).
#[derive(Debug, Clone)]
pub struct YtmArtistReleaseShelf {
    pub title: String,
    pub cards: Vec<YtmArtistCard>,
    pub more_source: Option<YtmArtistReleaseSource>,
}

/// Native YouTube Music artist page parsed from InnerTube `browse`.
#[derive(Debug, Clone)]
pub struct YtmArtistPage {
    pub browse_id: String,
    pub name: String,
    pub artwork_url: Option<String>,
    pub channel_id: Option<String>,
    pub top_songs: Vec<MusicTrackRow>,
    pub top_playlist_id: Option<String>,
    pub releases: Vec<YtmArtistReleaseShelf>,
    pub playlists: Vec<YtmArtistCard>,
}

/// Native YouTube Music album/single/EP page parsed from InnerTube `browse`.
#[derive(Debug, Clone)]
pub struct YtmAlbumPage {
    pub browse_id: String,
    pub playlist_id: Option<String>,
    pub title: String,
    pub kind: String,
    pub artists: Vec<ArtistCredit>,
    pub release_year: Option<i32>,
    pub artwork_url: Option<String>,
    pub tracks: Vec<MusicTrackRow>,
    pub video_indices: Vec<usize>,
    pub vr_swapped_count: usize,
    pub vr_swap_note: Option<String>,
}

const YTM_MAX_PLAYLIST_PAGES: usize = 50;
const YTM_MAX_PLAYLIST_TRACKS: usize = 5000;
const YTM_MIX_DEFAULT_CAP: usize = 500;
const YTM_MAX_RELEASE_PAGES: usize = 25;

#[derive(Debug, Clone)]
pub struct SearchPageResult {
    pub candidates: Vec<MatchCandidate>,
    pub continuation_token: Option<String>,
    pub provenance: String,
    pub pages_fetched: usize,
}

/// Classify a YouTube Music item from its explicit `musicVideoType` and search context.
/// - `MUSIC_VIDEO_TYPE_ATV` -> `OfficialArtTrack`
/// - `MUSIC_VIDEO_TYPE_OMV` / `MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC` -> `OfficialMusicVideo`
/// - `MUSIC_VIDEO_TYPE_UGC` -> `UserGeneratedVideo`
/// - Missing MVT inside a validated dedicated Songs-filter search (with title + artist) -> `YtmCatalogueSong`
/// - Missing MVT anywhere else (unfiltered search, playlist, ordinary upload) -> `Unknown`
pub fn classify_music_media(
    mvt: &str,
    in_songs_filter: bool,
    has_required_song_meta: bool,
) -> MusicMediaClass {
    let up = mvt.trim().to_ascii_uppercase();
    match up.as_str() {
        "MUSIC_VIDEO_TYPE_ATV" => MusicMediaClass::OfficialArtTrack,
        "MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC" => {
            MusicMediaClass::OfficialMusicVideo
        }
        "MUSIC_VIDEO_TYPE_UGC" => MusicMediaClass::UserGeneratedVideo,
        "" if in_songs_filter && has_required_song_meta => MusicMediaClass::YtmCatalogueSong,
        _ => MusicMediaClass::Unknown,
    }
}

/// Pick the best square avatar image from a `yt-dlp` channel JSON response.
/// Strictly ignores wide channel banners (`fcrop64` / aspect > 1.35).
pub fn extract_best_channel_avatar(info: &Value) -> Option<String> {
    let thumbs = info.get("thumbnails")?.as_array()?;
    if let Some(av) = thumbs.iter().find(|t| {
        t.get("id")
            .and_then(|v| v.as_str())
            .is_some_and(|id| id == "avatar_uncropped")
    }) {
        if let Some(u) = av.get("url").and_then(|v| v.as_str()) {
            if !is_ordinary_video_thumbnail_url(u) {
                return Some(upgrade_ytm_square_artwork_url(u));
            }
        }
    }
    thumbs
        .iter()
        .filter_map(|t| {
            let url = t.get("url")?.as_str()?;
            if is_ordinary_video_thumbnail_url(url) {
                return None;
            }
            let w = t.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let h = t.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if w < 100 || h < 100 || !is_square_aspect(w, h) {
                return None;
            }
            Some(((w as u64) * (h as u64), upgrade_ytm_square_artwork_url(url)))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, url)| url)
}

/// Pick the best square release/playlist artwork from a `yt-dlp` playlist JSON response.
/// Strictly rejects `i.ytimg.com` video thumbnails, `fcrop64` banners, and non-square frames.
pub fn extract_best_release_artwork(info: &Value) -> Option<String> {
    if let Some(thumbs) = info.get("thumbnails").and_then(|t| t.as_array()) {
        let best_sq = thumbs
            .iter()
            .filter_map(|t| {
                let url = t.get("url")?.as_str()?;
                if is_ordinary_video_thumbnail_url(url) {
                    return None;
                }
                let w = t.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let h = t.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                if w >= 100 && h >= 100 && is_square_aspect(w, h) {
                    return Some(((w as u64) * (h as u64), upgrade_ytm_square_artwork_url(url)));
                }
                if w == 0 && h == 0 {
                    if let Some((pw, ph)) = crate::artwork::parse_google_cdn_dims(url) {
                        if is_square_aspect(pw, ph) {
                            return Some((
                                (pw as u64) * (ph as u64),
                                upgrade_ytm_square_artwork_url(url),
                            ));
                        }
                    }
                }
                None
            })
            .max_by_key(|(area, _)| *area)
            .map(|(_, u)| u);
        if best_sq.is_some() {
            return best_sq;
        }
    }
    info.get("thumbnail")
        .and_then(|v| v.as_str())
        .filter(|url| {
            !is_ordinary_video_thumbnail_url(url)
                && crate::artwork::parse_google_cdn_dims(url)
                    .is_some_and(|(w, h)| is_square_aspect(w, h))
        })
        .map(upgrade_ytm_square_artwork_url)
}

#[derive(Clone)]
pub struct YouTubeMusicScraper {
    client: reqwest::Client,
    origin: String,
    vr_origin: String,
    cache_path: PathBuf,
    state: Arc<Mutex<ClientCacheState>>,
}

impl YouTubeMusicScraper {
    pub fn new(timeout_secs: u64) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(BROWSER_USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.max(8)))
            .build()
            .unwrap_or_default();
        Self {
            client,
            origin: YTM_ORIGIN.to_string(),
            vr_origin: YTM_ANDROID_VR_ORIGIN.to_string(),
            cache_path: get_cache_dir().join("ytm_client.json"),
            state: SHARED_CLIENT_STATE.clone(),
        }
    }

    /// Construct a scraper bound to a custom origin and isolated cache file (used by tests).
    pub fn with_origin_and_cache(timeout_secs: u64, origin: String, cache_path: PathBuf) -> Self {
        Self::with_origins_and_cache(
            timeout_secs,
            origin.clone(),
            YTM_ANDROID_VR_ORIGIN.to_string(),
            cache_path,
        )
    }

    /// Construct a scraper bound to custom YouTube Music and Android VR origins (used by tests).
    pub fn with_origins_and_cache(
        timeout_secs: u64,
        origin: String,
        vr_origin: String,
        cache_path: PathBuf,
    ) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(BROWSER_USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.max(4)))
            .build()
            .unwrap_or_default();
        Self {
            client,
            origin: origin.trim_end_matches('/').to_string(),
            vr_origin: vr_origin.trim_end_matches('/').to_string(),
            cache_path,
            state: Arc::new(Mutex::new(ClientCacheState::default())),
        }
    }

    async fn read_homepage_context(&self) -> Result<YtmClientCache, YtmApiError> {
        let resp = self
            .client
            .get(&self.origin)
            .header("User-Agent", BROWSER_USER_AGENT)
            .header("Cookie", YTM_CONSENT_COOKIE)
            .header("Accept-Language", "en")
            .send()
            .await
            .map_err(|e| YtmApiError::Network(e.to_string()))?;

        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        if matches!(status, 401 | 403) {
            return Err(YtmApiError::Unauthorized(status));
        }
        if status == 429 {
            return Err(YtmApiError::RateLimited);
        }
        if status != 200 {
            return Err(YtmApiError::UnexpectedStatus(status, String::new()));
        }

        let cookie_visitor = resp.headers().get_all("set-cookie").iter().find_map(|c| {
            let v = c
                .to_str()
                .ok()?
                .strip_prefix("__Secure-YEC=")?
                .split(';')
                .next()?;
            (!v.is_empty()).then(|| v.to_string())
        });
        let html = resp
            .text()
            .await
            .map_err(|e| YtmApiError::Network(e.to_string()))?;
        parse_homepage_context(&html, &final_url, cookie_visitor)
    }

    /// Return cached client version & visitorData, refreshing from `music.youtube.com` when
    /// missing, expired (>24h), or explicitly forced (`force_refresh = true`).
    pub async fn get_client_context(&self, force_refresh: bool) -> Result<YtmClientCache, YtmApiError> {
        let mut st = self.state.lock().await;
        if !st.loaded {
            st.cached = load_client_cache(&self.cache_path);
            st.loaded = true;
        }
        let now = unix_now_secs();
        let is_stale = st.cached.as_ref().is_none_or(|c| {
            force_refresh
                || now.saturating_sub(c.fetched_at_unix) >= YTM_CLIENT_CACHE_TTL_SECS
                || c.visitor_data.trim().is_empty()
        });
        let in_backoff = !force_refresh
            && st.failed_at_unix > 0
            && now.saturating_sub(st.failed_at_unix) < YTM_PAGE_RETRY_BACKOFF_SECS;

        if is_stale && !in_backoff {
            match self.read_homepage_context().await {
                Ok(fresh) => {
                    save_client_cache(&self.cache_path, &fresh);
                    st.cached = Some(fresh);
                    st.page_failed = false;
                    st.region_unavailable = false;
                    st.failed_at_unix = 0;
                }
                Err(YtmApiError::RegionUnavailable) => {
                    st.region_unavailable = true;
                    st.page_failed = false;
                    st.failed_at_unix = unix_now_secs();
                    return Err(YtmApiError::RegionUnavailable);
                }
                Err(err) => {
                    st.failed_at_unix = unix_now_secs();
                    st.page_failed = matches!(err, YtmApiError::ConsentOrChallenge(_));
                    if let Some(mut kept) = st.cached.take() {
                        if !kept.visitor_data.is_empty() {
                            // Keep existing visitor data and retry homepage in ~10 minutes.
                            kept.fetched_at_unix = (unix_now_secs() + YTM_KEPT_VISITOR_RETRY_SECS)
                                .saturating_sub(YTM_CLIENT_CACHE_TTL_SECS)
                                .min(unix_now_secs());
                            save_client_cache(&self.cache_path, &kept);
                            st.cached = Some(kept);
                        }
                    }
                }
            }
        }

        if st.region_unavailable {
            return Err(YtmApiError::RegionUnavailable);
        }

        Ok(st.cached.clone().unwrap_or_else(|| YtmClientCache {
            client_version: YTM_FALLBACK_CLIENT_VER.to_string(),
            visitor_data: String::new(),
            gl: "US".to_string(),
            fetched_at_unix: 0,
        }))
    }

    async fn maybe_store_response_visitor(&self, data: &Value) {
        let Some(visitor) = extract_response_visitor(data) else {
            return;
        };
        let mut st = self.state.lock().await;
        let needs_store = st
            .cached
            .as_ref()
            .is_none_or(|c| c.visitor_data.trim().is_empty());
        if !needs_store {
            return;
        }
        let version = st
            .cached
            .as_ref()
            .map(|c| c.effective_version().to_string())
            .unwrap_or_else(|| YTM_FALLBACK_CLIENT_VER.to_string());
        let gl = st
            .cached
            .as_ref()
            .map(|c| c.effective_gl().to_string())
            .unwrap_or_else(|| "US".to_string());
        let now = unix_now_secs();
        let entry = YtmClientCache {
            client_version: version,
            visitor_data: visitor,
            gl,
            fetched_at_unix: (now + YTM_KEPT_VISITOR_RETRY_SECS)
                .saturating_sub(YTM_CLIENT_CACHE_TTL_SECS)
                .min(now),
        };
        save_client_cache(&self.cache_path, &entry);
        st.cached = Some(entry);
    }

    async fn post_innertube_once(
        &self,
        endpoint: &str,
        body: &Value,
        force_refresh: bool,
        force_english_hl: bool,
    ) -> Result<Value, YtmApiError> {
        let ctx_info = self.get_client_context(force_refresh).await?;
        let client_ver = ctx_info.effective_version().to_string();
        let visitor = ctx_info.visitor_data.trim().to_string();
        let body_hl = body
            .get("context")
            .and_then(|c| c.get("client"))
            .and_then(|c| c.get("hl"))
            .and_then(|v| v.as_str());
        let body_gl = body
            .get("context")
            .and_then(|c| c.get("client"))
            .and_then(|c| c.get("gl"))
            .and_then(|v| v.as_str());
        let hl = if force_english_hl {
            "en"
        } else {
            body_hl.unwrap_or("en")
        };
        // Preserve region context reported by music.youtube.com when searching in English,
        // matching Aeri's `call_in_english()` behavior.
        let gl = body_gl.unwrap_or_else(|| ctx_info.effective_gl());

        let mut client_obj = json!({
            "clientName": "WEB_REMIX",
            "clientVersion": client_ver,
            "platform": "DESKTOP",
            "originalUrl": self.origin,
            "hl": hl,
            "gl": gl,
            "timeZone": "UTC",
            "utcOffsetMinutes": local_utc_offset_minutes(),
        });
        if !visitor.is_empty() {
            if let Some(m) = client_obj.as_object_mut() {
                m.insert("visitorData".to_string(), Value::String(visitor.clone()));
            }
        }

        let mut payload = body.clone();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert(
                "context".to_string(),
                json!({
                    "client": client_obj,
                    "request": { "useSsl": true },
                    "user": { "lockedSafetyMode": false },
                }),
            );
        }

        let url = format!("{}/youtubei/v1/{endpoint}?prettyPrint=false", self.origin);
        let mut req = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("User-Agent", BROWSER_USER_AGENT)
            .header("Origin", &self.origin)
            .header("X-Origin", &self.origin)
            .header("Referer", &self.origin)
            .header("X-YouTube-Client-Name", "67")
            .header("X-YouTube-Client-Version", &client_ver)
            .header("Accept-Language", "en")
            .header("Cookie", YTM_CONSENT_COOKIE);
        if !visitor.is_empty() {
            req = req.header("X-Goog-Visitor-Id", &visitor);
        }

        let resp = req
            .json(&payload)
            .send()
            .await
            .map_err(|e| YtmApiError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .await
            .map_err(|e| YtmApiError::Network(e.to_string()))?;

        if !(200..300).contains(&status) {
            let api_msg = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| {
                    v.get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(|m| m.as_str())
                        .map(str::to_string)
                })
                .unwrap_or_default();
            return Err(match status {
                400 => YtmApiError::BadRequest(api_msg),
                401 => YtmApiError::Unauthorized(status),
                403 => YtmApiError::Forbidden(api_msg),
                429 => YtmApiError::RateLimited,
                _ => YtmApiError::UnexpectedStatus(status, api_msg),
            });
        }

        let parsed: Value =
            serde_json::from_str(&text).map_err(|e| YtmApiError::InvalidJson(e.to_string()))?;
        self.maybe_store_response_visitor(&parsed).await;
        Ok(parsed)
    }

    async fn post_innertube_with_options(
        &self,
        endpoint: &str,
        body: Value,
        force_english_hl: bool,
    ) -> Result<Value, String> {
        let mut last_err = match self
            .post_innertube_once(endpoint, &body, false, force_english_hl)
            .await
        {
            Ok(v) => return Ok(v),
            Err(e) if e.is_retryable() => e,
            Err(e) => return Err(e.to_string()),
        };

        // Anonymous retry schedule aligned with public WEB_REMIX behavior:
        // up to 3 retries, refreshing homepage clientVersion/visitorData only on HTTP 400
        // (stale context) or the final attempt.
        for (idx, base_ms) in [500u64, 1500u64, 3000u64].into_iter().enumerate() {
            let jitter = unix_now_millis() % 300;
            tokio::time::sleep(Duration::from_millis(base_ms + jitter)).await;
            let force_fresh = last_err.wants_fresh_context() || idx == 2;
            match self
                .post_innertube_once(endpoint, &body, force_fresh, force_english_hl)
                .await
            {
                Ok(v) => return Ok(v),
                Err(e) if e.is_retryable() => last_err = e,
                Err(e) => return Err(e.to_string()),
            }
        }
        Err(last_err.to_string())
    }

    async fn post_innertube(&self, endpoint: &str, body: Value) -> Result<Value, String> {
        self.post_innertube_with_options(endpoint, body, false).await
    }

    /// Anonymous English InnerTube request (equivalent to `call_in_english(..., auth = false)`).
    async fn post_innertube_in_english(
        &self,
        endpoint: &str,
        body: Value,
    ) -> Result<Value, String> {
        self.post_innertube_with_options(endpoint, body, true).await
    }

    /// Fetch the current cached or live client context snapshot (for diagnostics/tests).
    pub async fn client_context_snapshot(&self) -> Result<YtmClientCache, String> {
        self.get_client_context(false)
            .await
            .map_err(|e| e.to_string())
    }

    /// Aeri-equivalent `search_songs_in_english(api, query, false)`:
    /// queries YouTube Music's dedicated Songs filter (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D`)
    /// anonymously in English (`hl = "en"`, preserving homepage country `gl`), preserving the
    /// exact result ordering returned by YouTube Music.
    pub async fn search_songs_in_english(
        &self,
        query: &str,
    ) -> Result<Vec<MatchCandidate>, String> {
        let clean = normalize_whitespace(query);
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        let payload = self
            .post_innertube_in_english(
                "search",
                json!({
                    "query": clean,
                    "params": YTM_SONGS_FILTER_PARAMS,
                }),
            )
            .await?;
        let (candidates, _) = parse_ytm_songs_page(&payload, "ytm_songs_filter", 0, 20);
        Ok(candidates)
    }

    /// Fetch an official album's song queue anonymously using the public Android VR InnerTube
    /// client (`playlistId` must start with `OLAK`). Used strictly to substitute music videos
    /// with their matching album songs when track counts align exactly.
    pub async fn fetch_android_vr_album_queue(
        &self,
        playlist_id: &str,
    ) -> Result<Value, String> {
        let pid = playlist_id.trim();
        if !pid.starts_with("OLAK") {
            return Err(format!("Unsupported non-album playlist ID: {pid}"));
        }
        let body = json!({
            "context": {
                "client": {
                    "clientName": "ANDROID_VR",
                    "clientVersion": YTM_ANDROID_VR_VERSION,
                    "deviceMake": "Pico",
                    "deviceModel": "A8110",
                    "osName": "Android",
                    "osVersion": "10",
                    "androidSdkVersion": 29,
                    "hl": "en",
                    "gl": "US",
                }
            },
            "playlistId": pid,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let url = format!("{}/youtubei/v1/next?prettyPrint=false", self.vr_origin);
        let resp = self
            .client
            .post(&url)
            .header(
                "User-Agent",
                format!(
                    "com.google.android.apps.youtube.vr.pico/{YTM_ANDROID_VR_VERSION} (Linux; U; Android 10; A8110 Build/QKQ1) gzip"
                ),
            )
            .header("X-YouTube-Client-Name", "28")
            .header("X-YouTube-Client-Version", YTM_ANDROID_VR_VERSION)
            .timeout(Duration::from_secs(8))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Android VR album_queue request failed: {e}"))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("Android VR album_queue returned HTTP {status}."));
        }
        resp.json::<Value>()
            .await
            .map_err(|e| format!("Invalid Android VR album_queue JSON: {e}"))
    }

    /// Primary catalogue resolver: search YouTube Music **Songs** using the verified Songs filter
    /// first, with the alternative filter as a controlled fallback.
    pub async fn search_songs(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MatchCandidate>, String> {
        let res = self.search_songs_with_pages(query, limit, 1).await?;
        Ok(res.candidates)
    }

    /// Search YouTube Music **Songs** with continuation support up to `max_pages` (capped at 4).
    /// Returns candidates deduplicated by video ID with exact filter/page provenance.
    pub async fn search_songs_with_pages(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<SearchPageResult, String> {
        let clean = normalize_whitespace(query);
        if clean.is_empty() {
            return Ok(SearchPageResult {
                candidates: Vec::new(),
                continuation_token: None,
                provenance: "ytm_songs_filter".to_string(),
                pages_fetched: 0,
            });
        }

        let target_pages = max_pages.clamp(1, YTM_MAX_CONTINUATION_PAGES_CAP);
        let mut last_err: Option<String> = None;

        for (params, prov_name) in [
            (YTM_SONGS_FILTER_PARAMS, "ytm_songs_filter"),
            (YTM_SONGS_FILTER_PARAMS_ALT, "ytm_songs_filter_alt"),
        ] {
            let json = match self
                .post_innertube(
                    "search",
                    json!({
                        "query": clean,
                        "params": params,
                    }),
                )
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    last_err = Some(e);
                    continue;
                }
            };

            let (mut candidates, mut cont_tok) =
                parse_ytm_songs_page(&json, prov_name, 0, limit.max(20));
            let mut seen: HashSet<String> = candidates
                .iter()
                .filter_map(|c| crate::url_parser::extract_video_id_from_url(&c.url))
                .collect();
            let mut pages_fetched = 1usize;

            while pages_fetched < target_pages && candidates.len() < limit.max(1) {
                let Some(tok) = cont_tok.take() else {
                    break;
                };
                match self
                    .search_songs_more(&tok, "ytm_songs_continuation", candidates.len(), limit)
                    .await
                {
                    Ok(more) => {
                        pages_fetched += 1;
                        cont_tok = more.continuation_token;
                        let before = candidates.len();
                        for c in more.candidates {
                            let id = crate::url_parser::extract_video_id_from_url(&c.url)
                                .unwrap_or_else(|| c.url.clone());
                            if seen.insert(id) {
                                candidates.push(c);
                            }
                        }
                        if candidates.len() == before {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }

            if !candidates.is_empty() {
                candidates.truncate(limit.max(1));
                return Ok(SearchPageResult {
                    candidates,
                    continuation_token: cont_tok,
                    provenance: prov_name.to_string(),
                    pages_fetched,
                });
            }
        }

        if let Some(err) = last_err {
            return Err(err);
        }
        Ok(SearchPageResult {
            candidates: Vec::new(),
            continuation_token: None,
            provenance: "ytm_songs_filter".to_string(),
            pages_fetched: 1,
        })
    }

    /// Fetch the next page of a validated Songs-filter search using a continuation token.
    pub async fn search_songs_more(
        &self,
        continuation_token: &str,
        provenance: &str,
        rank_offset: usize,
        limit: usize,
    ) -> Result<SearchPageResult, String> {
        let tok = continuation_token.trim();
        if tok.is_empty() {
            return Ok(SearchPageResult {
                candidates: Vec::new(),
                continuation_token: None,
                provenance: provenance.to_string(),
                pages_fetched: 0,
            });
        }
        let json = self
            .post_innertube("search", json!({ "continuation": tok }))
            .await?;
        let (candidates, next_token) =
            parse_ytm_songs_page(&json, provenance, rank_offset, limit.max(20));
        Ok(SearchPageResult {
            candidates,
            continuation_token: next_token,
            provenance: provenance.to_string(),
            pages_fetched: 1,
        })
    }

    /// General YouTube Music search: tries dedicated Songs-filter search first.
    /// Any fallback results from unfiltered public HTML search remain explicitly classified
    /// (`Unknown` when MVT is missing) so they are never confused with verified catalogue songs.
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<MatchCandidate>, String> {
        let clean = normalize_whitespace(query);
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        if let Ok(songs) = self.search_songs(&clean, limit).await {
            if !songs.is_empty() {
                return Ok(songs);
            }
        }
        // Controlled fallback: public HTML search (rows without explicit MVT stay `Unknown`).
        let resp = self
            .client
            .get(format!("{}/search", self.origin))
            .query(&[("q", clean.as_str()), ("hl", "en")])
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Cookie", YTM_CONSENT_COOKIE)
            .send()
            .await
            .map_err(|e| format!("YouTube Music search failed: {e}"))?;
        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        if matches!(status, 401 | 403 | 429) {
            return Err(format!(
                "YouTube Music declined unauthenticated search (HTTP {status})."
            ));
        }
        if status != 200 {
            return Err(format!("YouTube Music returned HTTP {status}."));
        }
        let html = resp.text().await.map_err(|e| e.to_string())?;
        if is_bot_gated(&html, &final_url) {
            return Err(
                "YouTube Music presented a consent/verification gate; refusing to bypass."
                    .to_string(),
            );
        }
        Ok(parse_ytm_search_html(&html, limit))
    }

    /// Inspect an individual video/song ID on YouTube Music (`next` endpoint) to determine its true
    /// `musicVideoType` (`MUSIC_VIDEO_TYPE_ATV` vs `MUSIC_VIDEO_TYPE_OMV` vs `MUSIC_VIDEO_TYPE_UGC`)
    /// and retrieve its square album cover artwork URL.
    pub async fn inspect_music_track(&self, video_id: &str) -> Result<MusicTrackInfo, String> {
        let vid = video_id.trim();
        if !is_valid_video_id(vid) {
            return Err(format!("Invalid YouTube video ID: {vid}"));
        }
        let data = self
            .post_innertube("next", json!({ "videoId": vid }))
            .await?;
        parse_ytm_next_track_info(&data, vid)
            .ok_or_else(|| format!("No YouTube Music track metadata returned for {vid}."))
    }

    /// Fetch channel avatar directly from public channel HTML (`og:image`) as a fallback.
    pub async fn fetch_channel_avatar_html(&self, channel_url: &str) -> Option<String> {
        let resp = self
            .client
            .get(channel_url)
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
            .ok()?;
        if resp.status().as_u16() != 200 {
            return None;
        }
        let final_url = resp.url().to_string();
        let html = resp.text().await.ok()?;
        if is_bot_gated(&html, &final_url) {
            return None;
        }
        let og = extract_og_image(&html)?;
        if og.contains("fcrop64") {
            return None;
        }
        Some(upgrade_ytm_square_artwork_url(&og))
    }

    /// Fetch ordered playlist IDs/URLs exposed by a YouTube channel tab HTML page (`ytInitialData` fallback).
    pub async fn fetch_channel_playlists_html(&self, tab_url: &str) -> Vec<DiscoveredPlaylist> {
        let Ok(resp) = self
            .client
            .get(tab_url)
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
        else {
            return Vec::new();
        };
        if resp.status().as_u16() != 200 {
            return Vec::new();
        }
        let final_url = resp.url().to_string();
        let Ok(html) = resp.text().await else {
            return Vec::new();
        };
        if is_bot_gated(&html, &final_url) {
            return Vec::new();
        }
        parse_channel_playlists_html(&html)
    }

    /// Recover playlist metadata, square artwork, and song rows from `music.youtube.com/playlist?list=...`.
    /// Primary path uses InnerTube `browse` (`VL<playlist_id>`) with full sequential continuation
    /// pagination (never confusing recommendation/suggestion shelves with playlist tracks).
    /// Falls back to public HTML (`initialData.push('/browse')` + `og:image`) only if `browse` fails.
    pub async fn fetch_music_playlist_info(
        &self,
        playlist_id: &str,
    ) -> Result<MusicPlaylistInfo, String> {
        let pid = playlist_id.trim();
        let browse_id = if pid.starts_with("VL") || pid.starts_with("MPSP") {
            pid.to_string()
        } else {
            format!("VL{pid}")
        };
        let clean_pid = pid.strip_prefix("VL").unwrap_or(pid).to_string();

        if let Ok(data) = self
            .post_innertube("browse", json!({ "browseId": browse_id }))
            .await
        {
            if let Some((mut pl, mut next_tok)) = parse_ytm_playlist_page(&data, &clean_pid) {
                let cap = if clean_pid.starts_with("RD") {
                    pl.reported_count
                        .map(|c| c as usize)
                        .unwrap_or(YTM_MIX_DEFAULT_CAP)
                        .min(YTM_MAX_PLAYLIST_TRACKS)
                } else {
                    YTM_MAX_PLAYLIST_TRACKS
                };
                let mut seen_ids: HashSet<String> = pl.tracks.iter().map(|t| t.id.clone()).collect();
                let mut seen_tokens: HashSet<String> = HashSet::new();
                while pl.tracks.len() < cap && pl.pages_fetched < YTM_MAX_PLAYLIST_PAGES {
                    let Some(tok) = next_tok.take() else {
                        break;
                    };
                    if tok.is_empty() || !seen_tokens.insert(tok.clone()) {
                        break;
                    }
                    let Ok(cont_data) = self
                        .post_innertube("browse", json!({ "continuation": tok }))
                        .await
                    else {
                        break;
                    };
                    let Some((more_rows, after_tok)) =
                        parse_ytm_playlist_continuation(&cont_data)
                    else {
                        break;
                    };
                    pl.pages_fetched += 1;
                    if more_rows.is_empty() {
                        break;
                    }
                    for row in more_rows {
                        // Preserve playlist order; deduplicate identical song rows safely.
                        if seen_ids.insert(row.id.clone()) {
                            pl.tracks.push(row);
                            if pl.tracks.len() >= cap {
                                break;
                            }
                        }
                    }
                    next_tok = after_tok;
                }
                if !pl.tracks.is_empty() || pl.artwork_url.is_some() {
                    return Ok(pl);
                }
            } else {
                let tracks = extract_music_track_rows(&data);
                let (title, artwork_url) = extract_playlist_header_meta(&data);
                if !tracks.is_empty() || artwork_url.is_some() {
                    return Ok(MusicPlaylistInfo {
                        playlist_id: clean_pid,
                        title,
                        owner: None,
                        artwork_url,
                        reported_count: Some(tracks.len() as u32),
                        tracks,
                        pages_fetched: 1,
                    });
                }
            }
        }

        let url = as_music_playlist_url(&clean_pid);
        let resp = self
            .client
            .get(&url)
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", format!("{}/", self.origin))
            .header("Cookie", YTM_CONSENT_COOKIE)
            .send()
            .await
            .map_err(|e| format!("Failed to fetch YouTube Music playlist page: {e}"))?;
        let status = resp.status().as_u16();
        let final_url = resp.url().to_string();
        if matches!(status, 401 | 403 | 429) {
            return Err(format!(
                "YouTube Music playlist page returned HTTP {status}."
            ));
        }
        if status != 200 {
            return Err(format!(
                "YouTube Music playlist page returned HTTP {status}."
            ));
        }
        let html = resp.text().await.map_err(|e| e.to_string())?;
        if is_bot_gated(&html, &final_url) {
            return Err(
                "YouTube Music playlist page presented a consent/verification gate.".to_string(),
            );
        }
        let og_art = extract_og_image(&html);
        let data = extract_pushed_json(&html, "/browse");
        let (hdr_title, hdr_art, tracks) = match data {
            Some(ref d) => {
                if let Some((mut pl, _)) = parse_ytm_playlist_page(d, &clean_pid) {
                    if pl.artwork_url.is_none() {
                        pl.artwork_url = og_art;
                    }
                    return Ok(pl);
                }
                let (t, a) = extract_playlist_header_meta(d);
                (t, a, extract_music_track_rows(d))
            }
            None => (None, None, Vec::new()),
        };
        Ok(MusicPlaylistInfo {
            playlist_id: clean_pid,
            title: hdr_title,
            owner: None,
            artwork_url: hdr_art.or(og_art),
            reported_count: (!tracks.is_empty()).then_some(tracks.len() as u32),
            tracks,
            pages_fetched: 1,
        })
    }

    pub async fn fetch_music_playlist_tracks(
        &self,
        playlist_id: &str,
    ) -> Result<Vec<MusicTrackRow>, String> {
        Ok(self.fetch_music_playlist_info(playlist_id).await?.tracks)
    }

    /// Resolve a YouTube / YouTube Music URL via InnerTube `navigation/resolve_url`
    /// into a validated native target (`Artist`, `Album`, `Playlist`, or `Song`).
    /// Rewrites `youtube.com` hosts to `music.youtube.com` and strips channel tabs
    /// (e.g. `/@artist/releases` -> `/@artist`) because YouTube Music only resolves
    /// root channel URLs reliably. Rejects generic destinations like `FEmusic_home`.
    pub async fn resolve_url(&self, raw_url: &str) -> Result<Option<YtmTarget>, String> {
        let normalized = normalize_url_for_ytm_resolve(raw_url);
        let data = self
            .post_innertube_in_english("navigation/resolve_url", json!({ "url": normalized }))
            .await?;
        Ok(parse_ytm_resolve_url_response(&data))
    }

    /// Fetch a native YouTube Music artist page (`UC...` browse ID).
    pub async fn fetch_artist(&self, browse_id: &str) -> Result<YtmArtistPage, String> {
        let bid = browse_id.trim();
        if !is_safe_ytm_id(bid) || !bid.starts_with("UC") {
            return Err(format!("Invalid YouTube Music artist browse ID: {bid}"));
        }
        let data = self
            .post_innertube_in_english("browse", json!({ "browseId": bid }))
            .await?;
        parse_ytm_artist_page(&data, bid)
            .ok_or_else(|| format!("YouTube Music returned an empty artist page for {bid}."))
    }

    /// Fetch a single page of an artist's releases grid (`browseId` + `params` + optional `continuation`).
    pub async fn fetch_artist_releases_page(
        &self,
        source: &YtmArtistReleaseSource,
    ) -> Result<(Vec<YtmArtistCard>, Option<String>), String> {
        let mut body = json!({
            "browseId": source.browse_id,
            "params": source.params,
        });
        if let Some(ref tok) = source.continuation {
            body["continuation"] = Value::String(tok.clone());
        }
        let data = self.post_innertube_in_english("browse", body).await?;
        parse_ytm_artist_releases_page(&data, source.continuation.as_deref(), source.is_single)
    }

    /// Paginate through every available page of an artist release shelf while preserving
    /// catalogue order and deduplicating by album browse ID.
    pub async fn fetch_all_artist_releases(
        &self,
        shelf: &YtmArtistReleaseShelf,
        max_pages: usize,
    ) -> Vec<YtmArtistCard> {
        let mut cards: Vec<YtmArtistCard> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let push_unique = |list: &mut Vec<YtmArtistCard>,
                           seen_set: &mut HashSet<String>,
                           card: YtmArtistCard| {
            if let YtmTarget::Album(ref aid) = card.target {
                if seen_set.insert(aid.clone()) {
                    list.push(card);
                }
            }
        };

        let Some(mut source) = shelf.more_source.clone() else {
            for c in &shelf.cards {
                push_unique(&mut cards, &mut seen, c.clone());
            }
            return cards;
        };

        let cap = max_pages.clamp(1, YTM_MAX_RELEASE_PAGES);
        let mut seen_tokens: HashSet<String> = HashSet::new();
        let mut pages_loaded = 0usize;
        while pages_loaded < cap {
            let Ok((page_cards, next_tok)) = self.fetch_artist_releases_page(&source).await else {
                break;
            };
            pages_loaded += 1;
            let before = cards.len();
            for c in page_cards {
                push_unique(&mut cards, &mut seen, c);
            }
            let Some(tok) = next_tok else {
                break;
            };
            if tok.is_empty() || !seen_tokens.insert(tok.clone()) || (pages_loaded > 1 && cards.len() == before) {
                break;
            }
            source.continuation = Some(tok);
        }

        // Preserve initial carousel items if the grid endpoint failed or returned nothing.
        if cards.is_empty() {
            for c in &shelf.cards {
                push_unique(&mut cards, &mut seen, c.clone());
            }
        }
        cards
    }

    /// Fetch an official YouTube Music album/single/EP page (`MPRE...` browse ID).
    /// When the album page lists explicit music videos alongside an official `OLAK*` playlist ID,
    /// performs the Android VR `album_queue` song-replacement safeguard automatically:
    /// - Requires exact count alignment (`queue.len() == album.tracks.len()`).
    /// - Matches rows strictly by position when titles agree (ignoring trailing guest credits).
    /// - Replaces only verified video rows and records original video IDs inside provenance note.
    pub async fn fetch_album(&self, browse_id: &str) -> Result<YtmAlbumPage, String> {
        let bid = browse_id.trim();
        if !is_safe_ytm_id(bid) || !bid.starts_with("MPRE") {
            return Err(format!("Invalid YouTube Music album browse ID: {bid}"));
        }
        let data = self
            .post_innertube_in_english("browse", json!({ "browseId": bid }))
            .await?;
        let mut album = parse_ytm_album_page(&data, bid)
            .ok_or_else(|| format!("YouTube Music returned an empty album page for {bid}."))?;

        if !album.video_indices.is_empty() {
            if let Some(ref pid) = album.playlist_id {
                if pid.starts_with("OLAK") {
                    match self.fetch_android_vr_album_queue(pid).await {
                        Ok(vr_payload) => {
                            if let Some(songs) =
                                crate::ytm_aeri_resolver::parse_album_queue_songs(&vr_payload)
                            {
                                if songs.len() == album.tracks.len() {
                                    let mut swapped = 0usize;
                                    for &idx in &album.video_indices {
                                        let (Some(row), Some(song)) =
                                            (album.tracks.get_mut(idx), songs.get(idx))
                                        else {
                                            continue;
                                        };
                                        if row.id != song.id
                                            && crate::ytm_aeri_resolver::titles_match_ignoring_guests(
                                                &row.title,
                                                &song.title,
                                            )
                                        {
                                            row.original_video_id = Some(row.id.clone());
                                            row.id = song.id.clone();
                                            row.duration_seconds =
                                                song.duration_seconds.or(row.duration_seconds);
                                            row.video_type = String::new();
                                            row.media_class = MusicMediaClass::YtmCatalogueSong;
                                            swapped += 1;
                                        }
                                    }
                                    album.vr_swapped_count = swapped;
                                    album.vr_swap_note = Some(format!(
                                        "Android VR album queue replaced {swapped} of {} music video row(s) with album song IDs.",
                                        album.video_indices.len()
                                    ));
                                } else {
                                    album.vr_swap_note = Some(format!(
                                        "Skipped Android VR album song replacement (count mismatch: {} queue vs {} album rows).",
                                        songs.len(),
                                        album.tracks.len()
                                    ));
                                }
                            } else {
                                album.vr_swap_note = Some(
                                    "Skipped Android VR album song replacement (queue response was not a verified Album list)."
                                        .to_string(),
                                );
                            }
                        }
                        Err(err) => {
                            album.vr_swap_note = Some(format!(
                                "Android VR album queue lookup unavailable: {err}"
                            ));
                        }
                    }
                }
            }
        }
        Ok(album)
    }
}

fn is_safe_ytm_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Convert a YouTube Music browse ID into a validated `YtmTarget`.
/// Rejects system home/explore IDs (`FEmusic_home`, etc.).
pub fn parse_ytm_browse_target(browse_id: &str) -> Option<YtmTarget> {
    let id = browse_id.trim();
    if !is_safe_ytm_id(id) || id.starts_with("FE") {
        return None;
    }
    if id.starts_with("MPRE") {
        Some(YtmTarget::Album(id.to_string()))
    } else if id.starts_with("UC") {
        Some(YtmTarget::Artist(id.to_string()))
    } else if let Some(rest) = id.strip_prefix("MPLA") {
        (!rest.is_empty() && rest.starts_with("UC")).then(|| YtmTarget::Artist(rest.to_string()))
    } else if id.starts_with("MPSP") {
        Some(YtmTarget::Playlist(id.to_string()))
    } else {
        id.strip_prefix("VL")
            .filter(|rest| !rest.is_empty())
            .map(|rest| YtmTarget::Playlist(rest.to_string()))
    }
}

/// Normalize a YouTube or YouTube Music URL for InnerTube `navigation/resolve_url`.
pub fn normalize_url_for_ytm_resolve(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{}", trimmed.trim_start_matches('/'))
    };
    if let Ok((root_url, _tab)) = normalize_channel_url(&with_scheme) {
        if let Ok(parsed) = url::Url::parse(&root_url) {
            let path = parsed.path().trim_end_matches('/');
            let low = path.to_lowercase();
            // Do not rewrite watch/playlist/browse paths into channel root URLs.
            if !low.starts_with("/watch")
                && !low.starts_with("/playlist")
                && !low.starts_with("/browse")
                && !path.is_empty()
            {
                return format!("https://music.youtube.com{path}");
            }
        }
    }
    if let Ok(mut parsed) = url::Url::parse(&with_scheme) {
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host.ends_with("youtube.com") && host != "music.youtube.com" {
            let _ = parsed.set_host(Some("music.youtube.com"));
            let _ = parsed.set_scheme("https");
            return parsed.to_string();
        }
    }
    with_scheme
}

/// Parse InnerTube `navigation/resolve_url` response into a validated `YtmTarget`.
pub fn parse_ytm_resolve_url_response(payload: &Value) -> Option<YtmTarget> {
    let ep = payload.get("endpoint")?;
    if let Some(be) = ep.get("browseEndpoint") {
        let bid = be.get("browseId").and_then(|v| v.as_str())?;
        let target = parse_ytm_browse_target(bid)?;
        if matches!(target, YtmTarget::Artist(_)) {
            if let Some(pt) = be
                .get("browseEndpointContextSupportedConfigs")
                .and_then(|c| c.get("browseEndpointContextMusicConfig"))
                .and_then(|c| c.get("pageType"))
                .and_then(|v| v.as_str())
            {
                if !matches!(
                    pt,
                    "MUSIC_PAGE_TYPE_ARTIST"
                        | "MUSIC_PAGE_TYPE_USER_CHANNEL"
                        | "MUSIC_PAGE_TYPE_LIBRARY_ARTIST"
                ) {
                    return None;
                }
            }
        }
        return Some(target);
    }
    if let Some(vid) = ep
        .get("watchEndpoint")
        .and_then(|w| w.get("videoId"))
        .and_then(|v| v.as_str())
    {
        if is_valid_video_id(vid) {
            return Some(YtmTarget::Song(vid.to_string()));
        }
    }
    None
}

fn json_runs_text(node: Option<&Value>) -> Option<String> {
    let val = node?;
    if let Some(s) = val.get("simpleText").and_then(|v| v.as_str()) {
        let clean = normalize_whitespace(s);
        return (!clean.is_empty()).then_some(clean);
    }
    let joined = val
        .get("runs")?
        .as_array()?
        .iter()
        .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
        .collect::<String>();
    let clean = normalize_whitespace(&joined);
    (!clean.is_empty()).then_some(clean)
}

fn is_greyed_out_row(renderer: &Value) -> bool {
    renderer
        .get("musicItemRendererDisplayPolicy")
        .and_then(|v| v.as_str())
        == Some("MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT")
}

fn parse_count_from_text(text: &str) -> Option<u32> {
    let digit_start = text.find(|c: char| c.is_ascii_digit())?;
    let mut digits = String::new();
    let mut chars = text[digit_start..].chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else if !digits.is_empty()
            && matches!(ch, ',' | '.' | ' ' | '\u{a0}' | '\u{202f}')
            && chars.peek().is_some_and(char::is_ascii_digit)
        {
            continue;
        } else {
            break;
        }
    }
    digits.parse::<u32>().ok()
}

fn parse_playlist_header_song_count(second_subtitle: Option<&Value>) -> Option<u32> {
    let arr = second_subtitle?.get("runs")?.as_array()?;
    let parts: Vec<&str> = arr
        .iter()
        .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
        .filter(|t| t.trim() != "•")
        .collect();
    let chosen = parts
        .iter()
        .copied()
        .find(|t| {
            let low = t.to_ascii_lowercase();
            ["song", "track", "episode", "video"]
                .iter()
                .any(|w| low.contains(w))
        })
        .or_else(|| parts.get(if parts.len() == 3 { 1 } else { 0 }).copied())?;
    parse_count_from_text(chosen)
}

fn extract_item_continuation_token(items: &[Value]) -> Option<String> {
    items.iter().find_map(|item| {
        let ep = item
            .get("continuationItemRenderer")?
            .get("continuationEndpoint")?;
        let direct = ep
            .get("continuationCommand")
            .and_then(|c| c.get("token"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        if direct.is_some() {
            return direct;
        }
        ep.get("commandExecutorCommand")
            .and_then(|c| c.get("commands"))
            .and_then(|a| a.as_array())
            .and_then(|cmds| {
                cmds.iter().find_map(|cmd| {
                    cmd.get("continuationCommand")
                        .and_then(|c| c.get("token"))
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                })
            })
    })
}

fn extract_two_column_header(two: &Value) -> Option<&Value> {
    let first = two
        .get("tabs")?
        .as_array()?
        .first()?
        .get("tabRenderer")?
        .get("content")?
        .get("sectionListRenderer")?
        .get("contents")?
        .as_array()?
        .first()?;
    first.get("musicResponsiveHeaderRenderer").or_else(|| {
        first
            .get("musicEditablePlaylistDetailHeaderRenderer")
            .and_then(|e| e.get("header"))
            .and_then(|h| h.get("musicResponsiveHeaderRenderer"))
    })
}

fn parse_header_links(node: Option<&Value>) -> Vec<ArtistCredit> {
    let Some(runs) = node
        .and_then(|v| v.get("runs"))
        .and_then(|r| r.as_array())
    else {
        return Vec::new();
    };
    let mut out: Vec<ArtistCredit> = Vec::new();
    for (idx, run) in runs.iter().enumerate() {
        if is_separator_run(runs, idx) {
            continue;
        }
        let raw = run.get("text").and_then(|v| v.as_str()).unwrap_or("");
        let name = normalize_whitespace(raw);
        if name.is_empty() || name == "•" || JOINER_RE.is_match(&name) {
            continue;
        }
        let bid = browse_id_from_run(run);
        if !out
            .iter()
            .any(|a| a.name.eq_ignore_ascii_case(&name) && a.id == bid)
        {
            out.push(ArtistCredit { name, id: bid });
        }
    }
    out
}

fn is_explicit_video_mvt(mvt: &str) -> bool {
    let up = mvt.trim().to_ascii_uppercase();
    matches!(
        up.as_str(),
        "MUSIC_VIDEO_TYPE_OMV"
            | "MUSIC_VIDEO_TYPE_UGC"
            | "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC"
    )
}

fn parse_native_list_row(renderer: &Value, default_mvt_song: bool) -> Option<MusicTrackRow> {
    if is_greyed_out_row(renderer) {
        return None;
    }
    let vid = music_track_id_from_renderer(renderer)?;
    let title = column_text(renderer, 0);
    if title.is_empty() {
        return None;
    }
    let parsed = parse_list_item_metadata(renderer);
    let mvt = music_video_type_from_renderer(renderer);
    let media_class = if !mvt.is_empty() {
        classify_music_media(&mvt, false, true)
    } else if default_mvt_song && !parsed.is_podcast_episode {
        MusicMediaClass::YtmCatalogueSong
    } else {
        MusicMediaClass::Unknown
    };
    let artist_display = if !parsed.artist_credits.is_empty() {
        parsed
            .artist_credits
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        parsed.fallback_artist.unwrap_or_default()
    };
    Some(MusicTrackRow {
        id: vid,
        title,
        artist: artist_display,
        artist_credits: parsed.artist_credits,
        album: parsed.album,
        album_id: parsed.album_id,
        artwork_url: pick_largest_thumb(renderer.get("thumbnail")),
        duration_seconds: parsed.duration_seconds,
        video_type: mvt,
        media_class,
        is_explicit: parsed.is_explicit,
        original_video_id: None,
    })
}

fn extract_card_olak_playlist_id(menu: Option<&Value>) -> Option<String> {
    let items = menu?.get("menuRenderer")?.get("items")?.as_array()?;
    items.iter().find_map(|item| {
        let pid = item
            .get("menuNavigationItemRenderer")?
            .get("navigationEndpoint")?
            .get("watchPlaylistEndpoint")?
            .get("playlistId")?
            .as_str()?;
        pid.starts_with("OLAK").then(|| pid.to_string())
    })
}

fn parse_two_row_card(renderer: &Value, default_single: bool) -> Option<YtmArtistCard> {
    let title = json_runs_text(renderer.get("title"))?;
    let subtitle = json_runs_text(renderer.get("subtitle")).unwrap_or_default();
    let artwork_url = pick_largest_thumb(renderer.get("thumbnailRenderer"));
    let nav = renderer.get("navigationEndpoint")?;

    let target = if let Some(vid) = nav
        .get("watchEndpoint")
        .and_then(|w| w.get("videoId"))
        .and_then(|v| v.as_str())
        .filter(|id| is_valid_video_id(id))
    {
        YtmTarget::Song(vid.to_string())
    } else if let Some(pid) = nav
        .get("watchPlaylistEndpoint")
        .and_then(|w| w.get("playlistId"))
        .and_then(|v| v.as_str())
        .filter(|id| is_safe_ytm_id(id))
    {
        YtmTarget::Playlist(pid.to_string())
    } else {
        let be = nav.get("browseEndpoint")?;
        let bid = be.get("browseId").and_then(|v| v.as_str())?;
        let pt = be
            .get("browseEndpointContextSupportedConfigs")
            .and_then(|c| c.get("browseEndpointContextMusicConfig"))
            .and_then(|c| c.get("pageType"))
            .and_then(|v| v.as_str());
        match pt {
            Some("MUSIC_PAGE_TYPE_ALBUM" | "MUSIC_PAGE_TYPE_AUDIOBOOK") => {
                if !is_safe_ytm_id(bid) {
                    return None;
                }
                YtmTarget::Album(bid.to_string())
            }
            Some(
                "MUSIC_PAGE_TYPE_ARTIST"
                | "MUSIC_PAGE_TYPE_USER_CHANNEL"
                | "MUSIC_PAGE_TYPE_LIBRARY_ARTIST",
            ) => parse_ytm_browse_target(bid)?,
            Some("MUSIC_PAGE_TYPE_PLAYLIST") => {
                let clean = bid.strip_prefix("VL").unwrap_or(bid);
                if !is_safe_ytm_id(clean) {
                    return None;
                }
                YtmTarget::Playlist(clean.to_string())
            }
            _ => parse_ytm_browse_target(bid)?,
        }
    };

    let playlist_id = if matches!(target, YtmTarget::Album(_)) {
        extract_card_olak_playlist_id(renderer.get("menu"))
    } else {
        None
    };

    let sub_low = subtitle.to_ascii_lowercase();
    let is_single = default_single || sub_low.starts_with("single") || sub_low.starts_with("ep");
    let track_count = if matches!(target, YtmTarget::Playlist(_)) {
        subtitle
            .split('•')
            .find(|s| {
                let low = s.to_ascii_lowercase();
                low.contains("song") || low.contains("track") || low.contains("video")
            })
            .and_then(parse_count_from_text)
    } else {
        None
    };

    Some(YtmArtistCard {
        target,
        title,
        subtitle,
        artwork_url,
        playlist_id,
        track_count,
        is_single,
    })
}

fn parse_artist_release_source(header: &Value, is_single: bool) -> Option<YtmArtistReleaseSource> {
    let candidates = [
        header
            .get("moreContentButton")
            .and_then(|b| b.get("buttonRenderer"))
            .and_then(|r| r.get("navigationEndpoint")),
        header
            .get("title")
            .and_then(|t| t.get("runs"))
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
            .and_then(|r| r.get("navigationEndpoint")),
    ];
    candidates.into_iter().flatten().find_map(|ep| {
        let be = ep.get("browseEndpoint")?;
        let browse_id = be.get("browseId")?.as_str()?.trim().to_string();
        let params = be.get("params")?.as_str()?.trim().to_string();
        if browse_id.is_empty() || params.is_empty() {
            return None;
        }
        Some(YtmArtistReleaseSource {
            browse_id,
            params,
            continuation: None,
            is_single,
        })
    })
}

/// Parse a native YouTube Music artist `browse` response.
/// Preserves top songs, all release shelves (Albums, Singles & EPs) with pagination sources,
/// and artist playlists, keeping wide banners out of square avatar slots.
pub fn parse_ytm_artist_page(payload: &Value, browse_id: &str) -> Option<YtmArtistPage> {
    let hdr_root = payload.get("header")?;
    let hdr = hdr_root
        .get("musicImmersiveHeaderRenderer")
        .or_else(|| hdr_root.get("musicVisualHeaderRenderer"))?;
    let name = json_runs_text(hdr.get("title"))?;
    let artwork_url = pick_largest_thumb(hdr.get("thumbnail"));
    let channel_id = hdr
        .get("subscriptionButton")
        .and_then(|s| s.get("subscribeButtonRenderer"))
        .and_then(|r| r.get("channelId"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let sections = payload
        .get("contents")
        .and_then(|c| c.get("singleColumnBrowseResultsRenderer"))
        .and_then(|r| r.get("tabs"))
        .and_then(|t| t.as_array())
        .and_then(|a| a.first())
        .and_then(|t| t.get("tabRenderer"))
        .and_then(|r| r.get("content"))
        .and_then(|c| c.get("sectionListRenderer"))
        .and_then(|s| s.get("contents"))
        .and_then(|a| a.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut top_songs: Vec<MusicTrackRow> = Vec::new();
    let mut top_playlist_id: Option<String> = None;
    let mut releases: Vec<YtmArtistReleaseShelf> = Vec::new();
    let mut playlists: Vec<YtmArtistCard> = Vec::new();

    for sec in sections {
        if let Some(shelf) = sec.get("musicShelfRenderer") {
            if top_songs.is_empty() {
                if let Some(items) = shelf.get("contents").and_then(|c| c.as_array()) {
                    for it in items {
                        if let Some(row) = it.get("musicResponsiveListItemRenderer") {
                            if let Some(parsed) = parse_native_list_row(row, true) {
                                top_songs.push(parsed);
                            }
                        }
                    }
                }
                let ep = shelf.get("bottomEndpoint").or_else(|| {
                    shelf
                        .get("title")
                        .and_then(|t| t.get("runs"))
                        .and_then(|r| r.as_array())
                        .and_then(|a| a.first())
                        .and_then(|r| r.get("navigationEndpoint"))
                });
                top_playlist_id = ep
                    .and_then(|e| e.get("browseEndpoint"))
                    .and_then(|b| b.get("browseId"))
                    .and_then(|v| v.as_str())
                    .map(|b| b.strip_prefix("VL").unwrap_or(b).to_string());
            }
            continue;
        }

        let Some(carousel) = sec.get("musicCarouselShelfRenderer") else {
            continue;
        };
        let header = carousel
            .get("header")
            .and_then(|h| h.get("musicCarouselShelfBasicHeaderRenderer"));
        // Skip private library ("MPLA...") shelf on artist pages.
        if header
            .and_then(|h| h.get("title"))
            .and_then(|t| t.get("runs"))
            .and_then(|r| r.as_array())
            .and_then(|a| a.first())
            .and_then(browse_id_from_run)
            .is_some_and(|bid| bid.starts_with("MPLA"))
        {
            continue;
        }
        let shelf_title = header
            .and_then(|h| json_runs_text(h.get("title")))
            .unwrap_or_default();
        let is_single = shelf_title.to_ascii_lowercase().starts_with("single");
        let items = carousel
            .get("contents")
            .and_then(|c| c.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        let mut shelf_releases = Vec::new();
        for item in items {
            let Some(two) = item.get("musicTwoRowItemRenderer") else {
                continue;
            };
            let Some(card) = parse_two_row_card(two, is_single) else {
                continue;
            };
            match card.target {
                YtmTarget::Album(_) => shelf_releases.push(card),
                YtmTarget::Playlist(_) => playlists.push(card),
                YtmTarget::Artist(_) | YtmTarget::Song(_) => {}
            }
        }
        if !shelf_releases.is_empty() {
            let more_source = header.and_then(|h| parse_artist_release_source(h, is_single));
            if let Some(ref src) = more_source {
                if let Some(existing) = releases
                    .iter_mut()
                    .find(|s| s.more_source.as_ref() == Some(src))
                {
                    existing.cards.extend(shelf_releases);
                    continue;
                }
            }
            releases.push(YtmArtistReleaseShelf {
                title: shelf_title,
                cards: shelf_releases,
                more_source,
            });
        }
    }

    Some(YtmArtistPage {
        browse_id: browse_id.to_string(),
        name,
        artwork_url,
        channel_id,
        top_songs,
        top_playlist_id,
        releases,
        playlists,
    })
}

/// Parse either the initial artist releases grid or a subsequent continuation response.
pub fn parse_ytm_artist_releases_page(
    payload: &Value,
    current_token: Option<&str>,
    is_single: bool,
) -> Result<(Vec<YtmArtistCard>, Option<String>), String> {
    let mut cards: Vec<YtmArtistCard> = Vec::new();
    let mut next_token: Option<String> = None;

    if current_token.is_some() {
        let items_opt = payload
            .get("onResponseReceivedActions")
            .and_then(|a| a.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.get("appendContinuationItemsAction"))
            .and_then(|x| x.get("continuationItems"))
            .and_then(|x| x.as_array());
        if let Some(items) = items_opt {
            for it in items {
                if let Some(two) = it.get("musicTwoRowItemRenderer") {
                    if let Some(card) = parse_two_row_card(two, is_single) {
                        if matches!(card.target, YtmTarget::Album(_)) {
                            cards.push(card);
                        }
                    }
                }
            }
            next_token = extract_item_continuation_token(items);
        } else if let Some(grid) = payload
            .get("continuationContents")
            .and_then(|c| c.get("gridContinuation"))
        {
            if let Some(items) = grid.get("items").and_then(|a| a.as_array()) {
                for it in items {
                    if let Some(two) = it.get("musicTwoRowItemRenderer") {
                        if let Some(card) = parse_two_row_card(two, is_single) {
                            if matches!(card.target, YtmTarget::Album(_)) {
                                cards.push(card);
                            }
                        }
                    }
                }
                next_token =
                    shelf_continuation_token(grid).or_else(|| extract_item_continuation_token(items));
            }
        }
    } else {
        let sections = payload
            .get("contents")
            .and_then(|c| c.get("singleColumnBrowseResultsRenderer"))
            .and_then(|r| r.get("tabs"))
            .and_then(|t| t.as_array())
            .and_then(|a| a.first())
            .and_then(|t| t.get("tabRenderer"))
            .and_then(|r| r.get("content"))
            .and_then(|c| c.get("sectionListRenderer"))
            .and_then(|s| s.get("contents"))
            .and_then(|a| a.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[]);

        for sec in sections {
            if let Some(grid) = sec.get("gridRenderer") {
                if let Some(items) = grid.get("items").and_then(|a| a.as_array()) {
                    for it in items {
                        if let Some(two) = it.get("musicTwoRowItemRenderer") {
                            if let Some(card) = parse_two_row_card(two, is_single) {
                                if matches!(card.target, YtmTarget::Album(_)) {
                                    cards.push(card);
                                }
                            }
                        }
                    }
                    next_token = next_token
                        .or_else(|| shelf_continuation_token(grid))
                        .or_else(|| extract_item_continuation_token(items));
                }
            }
        }
        if cards.is_empty() {
            for sec in sections {
                if let Some(items) = sec
                    .get("musicCarouselShelfRenderer")
                    .and_then(|c| c.get("contents"))
                    .and_then(|a| a.as_array())
                {
                    for it in items {
                        if let Some(two) = it.get("musicTwoRowItemRenderer") {
                            if let Some(card) = parse_two_row_card(two, is_single) {
                                if matches!(card.target, YtmTarget::Album(_)) {
                                    cards.push(card);
                                }
                            }
                        }
                    }
                    next_token = next_token.or_else(|| extract_item_continuation_token(items));
                }
            }
        }
    }

    if let Some(ref tok) = next_token {
        if tok.is_empty() || current_token == Some(tok.as_str()) {
            return Err("Invalid artist releases continuation token.".to_string());
        }
    }
    Ok((cards, next_token))
}

/// Parse an official YouTube Music album/single/EP `browse` response.
/// Identifies any rows that are explicit music videos (`OMV`/`UGC`/`OFFICIAL_SOURCE_MUSIC`)
/// so `fetch_album()` can apply the strict Android VR album song replacement safeguard.
pub fn parse_ytm_album_page(payload: &Value, browse_id: &str) -> Option<YtmAlbumPage> {
    let two = payload
        .get("contents")?
        .get("twoColumnBrowseResultsRenderer")?;
    let hdr = extract_two_column_header(two)?;
    let title = json_runs_text(hdr.get("title"))?;
    let sub_parts: Vec<String> = hdr
        .get("subtitle")
        .and_then(|s| s.get("runs"))
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                .filter(|t| t.trim() != "•")
                .map(normalize_whitespace)
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let kind = sub_parts
        .first()
        .cloned()
        .unwrap_or_else(|| "Album".to_string());
    let release_year = sub_parts
        .iter()
        .rev()
        .find_map(|s| YEAR_ONLY_RE.is_match(s).then(|| s.parse::<i32>().ok()).flatten());
    let artists = parse_header_links(hdr.get("straplineTextOne"));
    let artwork_url = pick_largest_thumb(hdr.get("thumbnail"));

    let playlist_id = hdr
        .get("buttons")
        .and_then(|b| b.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|b| {
                let play = b
                    .get("musicPlayButtonRenderer")
                    .and_then(|m| m.get("playNavigationEndpoint"));
                [
                    play.and_then(|p| p.get("watchPlaylistEndpoint")),
                    play.and_then(|p| p.get("watchEndpoint")),
                    b.get("downloadButtonRenderer")
                        .and_then(|d| d.get("command"))
                        .and_then(|c| c.get("offlinePlaylistEndpoint")),
                ]
                .into_iter()
                .flatten()
                .find_map(|ep| {
                    ep.get("playlistId")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_string)
                })
            })
        });

    let sections = two
        .get("secondaryContents")
        .and_then(|s| s.get("sectionListRenderer"))
        .and_then(|r| r.get("contents"))
        .and_then(|a| a.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut tracks: Vec<MusicTrackRow> = Vec::new();
    let mut video_indices: Vec<usize> = Vec::new();

    for sec in sections {
        let Some(items) = sec
            .get("musicShelfRenderer")
            .and_then(|s| s.get("contents"))
            .and_then(|a| a.as_array())
        else {
            continue;
        };
        for item in items {
            let Some(row) = item.get("musicResponsiveListItemRenderer") else {
                continue;
            };
            let Some(mut track) = parse_native_list_row(row, true) else {
                continue;
            };
            if track.artwork_url.is_none() {
                track.artwork_url = artwork_url.clone();
            }
            if track.artist_credits.is_empty() {
                track.artist_credits = artists.clone();
            } else {
                // Fill missing artist IDs unambiguously from album header artists.
                for ac in &mut track.artist_credits {
                    if ac.id.is_none() {
                        let matching_ids: Vec<&str> = artists
                            .iter()
                            .filter(|ha| ha.name.eq_ignore_ascii_case(&ac.name))
                            .filter_map(|ha| ha.id.as_deref())
                            .collect();
                        if matching_ids.len() == 1 {
                            ac.id = Some(matching_ids[0].to_string());
                        }
                    }
                }
            }
            if !track.artist_credits.is_empty() {
                track.artist = track
                    .artist_credits
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
            }
            if track.album.is_none() {
                track.album = Some(title.clone());
            }
            if track.album_id.is_none() {
                track.album_id = Some(browse_id.to_string());
            }
            let is_vid = is_explicit_video_mvt(&track.video_type);
            if is_vid {
                video_indices.push(tracks.len());
            }
            tracks.push(track);
        }
    }

    if tracks.is_empty() {
        return None;
    }

    Some(YtmAlbumPage {
        browse_id: browse_id.to_string(),
        playlist_id,
        title,
        kind,
        artists,
        release_year,
        artwork_url,
        tracks,
        video_indices,
        vr_swapped_count: 0,
        vr_swap_note: None,
    })
}

/// Parse the first page of a native YouTube Music playlist (`twoColumnBrowseResultsRenderer`).
/// Only reads the primary playlist shelf (`contents[0]`), never suggestion/recommendation shelves.
pub fn parse_ytm_playlist_page(
    payload: &Value,
    playlist_id: &str,
) -> Option<(MusicPlaylistInfo, Option<String>)> {
    let two = payload
        .get("contents")?
        .get("twoColumnBrowseResultsRenderer")?;
    let hdr = extract_two_column_header(two)?;
    let title = json_runs_text(hdr.get("title"));
    let artwork_url = pick_largest_thumb(hdr.get("thumbnail"));
    let owner = hdr
        .get("facepile")
        .and_then(|f| f.get("avatarStackViewModel"))
        .and_then(|m| m.get("text"))
        .and_then(|t| t.get("content"))
        .and_then(|v| v.as_str())
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
        .or_else(|| {
            parse_header_links(hdr.get("straplineTextOne"))
                .into_iter()
                .next()
                .map(|c| c.name)
        });
    let reported_count = parse_playlist_header_song_count(hdr.get("secondSubtitle"));

    let primary_section = two
        .get("secondaryContents")
        .and_then(|s| s.get("sectionListRenderer"))
        .and_then(|r| r.get("contents"))
        .and_then(|a| a.as_array())
        .and_then(|a| a.first());
    let shelf = primary_section.and_then(|s| {
        s.get("musicPlaylistShelfRenderer")
            .or_else(|| s.get("musicShelfRenderer"))
    });
    let items = shelf
        .and_then(|s| s.get("contents"))
        .and_then(|a| a.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let mut tracks = Vec::new();
    for item in items {
        if let Some(row) = item.get("musicResponsiveListItemRenderer") {
            if let Some(parsed) = parse_native_list_row(row, true) {
                tracks.push(parsed);
            }
        }
    }
    let next_token = extract_item_continuation_token(items)
        .or_else(|| shelf.and_then(shelf_continuation_token));

    Some((
        MusicPlaylistInfo {
            playlist_id: playlist_id.to_string(),
            title,
            owner,
            artwork_url,
            reported_count: reported_count.or_else(|| Some(tracks.len() as u32)),
            tracks,
            pages_fetched: 1,
        },
        next_token,
    ))
}

/// Parse a subsequent continuation page of a native YouTube Music playlist.
pub fn parse_ytm_playlist_continuation(payload: &Value) -> Option<(Vec<MusicTrackRow>, Option<String>)> {
    if let Some(items) = payload
        .get("onResponseReceivedActions")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.get("appendContinuationItemsAction"))
        .and_then(|x| x.get("continuationItems"))
        .and_then(|x| x.as_array())
    {
        let tracks = items
            .iter()
            .filter_map(|i| i.get("musicResponsiveListItemRenderer"))
            .filter_map(|r| parse_native_list_row(r, true))
            .collect();
        return Some((tracks, extract_item_continuation_token(items)));
    }
    let cont = payload.get("continuationContents")?;
    let shelf = cont
        .get("musicPlaylistShelfContinuation")
        .or_else(|| cont.get("musicShelfContinuation"))?;
    let items = shelf.get("contents").and_then(|a| a.as_array())?;
    let tracks = items
        .iter()
        .filter_map(|i| i.get("musicResponsiveListItemRenderer"))
        .filter_map(|r| parse_native_list_row(r, true))
        .collect();
    let next_token =
        extract_item_continuation_token(items).or_else(|| shelf_continuation_token(shelf));
    Some((tracks, next_token))
}

pub fn parse_ytm_next_track_info(data: &Value, video_id: &str) -> Option<MusicTrackInfo> {
    let contents = data
        .get("contents")?
        .get("singleColumnMusicWatchNextResultsRenderer")?
        .get("tabbedRenderer")?
        .get("watchNextTabbedResultsRenderer")?
        .get("tabs")?
        .as_array()?
        .first()?
        .get("tabRenderer")?
        .get("content")?
        .get("musicQueueRenderer")?
        .get("content")?
        .get("playlistPanelRenderer")?
        .get("contents")?
        .as_array()?;

    // Support both direct `playlistPanelVideoRenderer` and `playlistPanelVideoWrapperRenderer.primaryRenderer`.
    let panels: Vec<&Value> = contents
        .iter()
        .filter_map(|c| {
            c.get("playlistPanelVideoRenderer").or_else(|| {
                c.get("playlistPanelVideoWrapperRenderer")
                    .and_then(|w| w.get("primaryRenderer"))
                    .and_then(|p| p.get("playlistPanelVideoRenderer"))
            })
        })
        .collect();

    let renderer = panels
        .iter()
        .copied()
        .find(|r| {
            r.get("videoId")
                .and_then(|v| v.as_str())
                .is_some_and(|id| id == video_id)
        })
        .or_else(|| panels.first().copied())?;

    let title = renderer
        .get("title")
        .and_then(|t| t.get("runs"))
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.get("text").and_then(|v| v.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default();

    let byline_runs = renderer
        .get("longBylineText")
        .and_then(|t| t.get("runs"))
        .and_then(|r| r.as_array())
        .or_else(|| {
            renderer
                .get("shortBylineText")
                .and_then(|t| t.get("runs"))
                .and_then(|r| r.as_array())
        });
    let byline = byline_runs
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.get("text").and_then(|v| v.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default();

    // Extract BOTH linked artist credits (preserving browseId) AND unlinked co-artists
    // in the artist zone before the first bullet separator (e.g. `"OVERWERK & Pilotpriest • 213K views"`
    // where Pilotpriest has no navigationEndpoint), matching `parse_list_item_metadata()`.
    let mut parsed_artist_credits: Vec<ArtistCredit> = Vec::new();
    if let Some(arr) = byline_runs {
        let mut in_artist_zone = true;
        for (ri, run) in arr.iter().enumerate() {
            let raw_text = run.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let trimmed = normalize_whitespace(raw_text);
            if trimmed.is_empty() {
                continue;
            }
            let pt = page_type_from_run(run);
            let bid = browse_id_from_run(run);
            if in_artist_zone {
                if trimmed == "•" {
                    if !parsed_artist_credits.is_empty() {
                        in_artist_zone = false;
                    }
                    continue;
                }
                if ri == 0 && TYPE_TOKENS.contains(&trimmed.to_ascii_lowercase().as_str()) {
                    continue;
                }
                if is_separator_run(arr, ri) || JOINER_RE.is_match(&trimmed) {
                    continue;
                }
                let is_artist_kind = pt.is_none_or(|k| {
                    k == "MUSIC_PAGE_TYPE_ARTIST" || k == "MUSIC_PAGE_TYPE_USER_CHANNEL"
                });
                if is_artist_kind
                    && !looks_like_duration(&trimmed)
                    && !ends_with_plays(&trimmed)
                    && !VIEWS_RE.is_match(&trimmed)
                    && !YEAR_ONLY_RE.is_match(&trimmed)
                {
                    if let Some(existing) = parsed_artist_credits
                        .iter_mut()
                        .find(|a| a.name.eq_ignore_ascii_case(&trimmed))
                    {
                        if existing.id.is_none() && bid.is_some() {
                            existing.id = bid;
                        }
                    } else {
                        parsed_artist_credits.push(ArtistCredit {
                            name: trimmed,
                            id: bid,
                        });
                    }
                    continue;
                }
                if pt.is_some() {
                    in_artist_zone = false;
                }
            }
            if matches!(
                pt,
                Some("MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL")
            ) {
                if let Some(existing) = parsed_artist_credits
                    .iter_mut()
                    .find(|a| a.name.eq_ignore_ascii_case(&trimmed) && a.id.is_none())
                {
                    existing.id = bid;
                } else if !parsed_artist_credits
                    .iter()
                    .any(|a| a.name.eq_ignore_ascii_case(&trimmed) && a.id == bid)
                {
                    parsed_artist_credits.push(ArtistCredit {
                        name: trimmed,
                        id: bid,
                    });
                }
            }
        }
    }
    let linked_artists: Vec<String> = parsed_artist_credits
        .iter()
        .map(|c| c.name.clone())
        .collect();
    let (linked_album, linked_album_id) = byline_runs
        .and_then(|arr| {
            arr.iter()
                .find(|run| page_type_from_run(run) == Some("MUSIC_PAGE_TYPE_ALBUM"))
                .and_then(|run| {
                    let name = normalize_whitespace(run.get("text").and_then(|v| v.as_str())?);
                    (!name.is_empty()).then_some((Some(name), browse_id_from_run(run)))
                })
        })
        .unwrap_or((None, None));
    let is_explicit = has_explicit_badge(renderer.get("badges"));

    let mvt = renderer
        .get("navigationEndpoint")
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("watchEndpointMusicSupportedConfigs"))
        .and_then(|c| c.get("watchEndpointMusicConfig"))
        .and_then(|c| c.get("musicVideoType"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    let duration_seconds = renderer
        .get("lengthText")
        .and_then(|t| t.get("runs"))
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.get("text"))
        .and_then(|v| v.as_str())
        .and_then(parse_duration_text);

    let (artist_raw, album_raw, _dur, year, _item_type) = parse_meta_segments(&byline);
    let artist_credits = if !parsed_artist_credits.is_empty() {
        parsed_artist_credits
    } else if !artist_raw.is_empty()
        && !VIEWS_RE.is_match(&artist_raw)
        && !looks_like_duration(&artist_raw)
        && !YEAR_ONLY_RE.is_match(&artist_raw)
    {
        vec![ArtistCredit {
            name: artist_raw.clone(),
            id: None,
        }]
    } else {
        Vec::new()
    };
    let artists: Vec<String> = if !linked_artists.is_empty() {
        linked_artists
    } else {
        artist_credits.iter().map(|c| c.name.clone()).collect()
    };
    let primary_artist = artists
        .first()
        .cloned()
        .or_else(|| (!artist_raw.is_empty()).then_some(artist_raw));
    let album = linked_album
        .or_else(|| album_raw.filter(|a| !VIEWS_RE.is_match(a) && parse_year(Some(a)).is_none()));

    let artwork_url = pick_largest_thumb(renderer.get("thumbnail")).or_else(|| {
        renderer
            .get("thumbnail")
            .and_then(|t| t.get("thumbnails"))
            .and_then(|a| a.as_array())
            .and_then(|arr| {
                arr.iter()
                    .filter_map(|th| {
                        let u = th.get("url")?.as_str()?;
                        if is_ordinary_video_thumbnail_url(u) {
                            return None;
                        }
                        let w = th.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let h = th.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        if w > 0 && h > 0 && !is_square_aspect(w, h) {
                            return None;
                        }
                        Some(((w as u64) * (h as u64), upgrade_ytm_square_artwork_url(u)))
                    })
                    .max_by_key(|(area, _)| *area)
                    .map(|(_, u)| u)
            })
    });
    let media_class = classify_music_media(&mvt, false, !title.is_empty() && primary_artist.is_some());

    Some(MusicTrackInfo {
        video_id: video_id.to_string(),
        title: normalize_whitespace(&title),
        artist: primary_artist,
        artists,
        artist_credits,
        album,
        album_id: linked_album_id,
        release_year: year,
        duration_seconds,
        artwork_url,
        music_video_type: mvt,
        media_class,
        is_explicit,
    })
}

fn extract_playlist_header_meta(data: &Value) -> (Option<String>, Option<String>) {
    let mut title = None;
    let mut art = None;

    fn visit(val: &Value, title: &mut Option<String>, art: &mut Option<String>) {
        if title.is_some() && art.is_some() {
            return;
        }
        match val {
            Value::Object(map) => {
                for key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer"] {
                    if let Some(hdr) = map.get(key) {
                        if title.is_none() {
                            *title = hdr
                                .get("title")
                                .and_then(|t| t.get("runs"))
                                .and_then(|r| r.as_array())
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(|i| i.get("text").and_then(|x| x.as_str()))
                                        .collect::<String>()
                                })
                                .map(|s| normalize_whitespace(&s))
                                .filter(|s| !s.is_empty());
                        }
                        if art.is_none() {
                            *art = pick_largest_thumb(hdr.get("thumbnail"));
                        }
                    }
                }
                for child in map.values() {
                    visit(child, title, art);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    visit(item, title, art);
                }
            }
            _ => {}
        }
    }
    visit(data, &mut title, &mut art);
    (title, art)
}

pub fn parse_channel_playlists_html(html: &str) -> Vec<DiscoveredPlaylist> {
    let Some(data) = extract_yt_initial_data(html) else {
        return Vec::new();
    };
    collect_ordered_playlists(&data)
}

pub fn collect_ordered_playlists(data: &Value) -> Vec<DiscoveredPlaylist> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    fn visit(val: &Value, out: &mut Vec<DiscoveredPlaylist>, seen: &mut HashSet<String>) {
        match val {
            Value::Object(map) => {
                if let Some(pid) = map.get("playlistId").and_then(|v| v.as_str()) {
                    if !pid.is_empty() && seen.insert(pid.to_string()) {
                        let title = map
                            .get("title")
                            .and_then(|t| {
                                t.get("simpleText")
                                    .and_then(|v| v.as_str())
                                    .map(str::to_string)
                                    .or_else(|| {
                                        t.get("runs").and_then(|r| r.as_array()).map(|arr| {
                                            arr.iter()
                                                .filter_map(|i| {
                                                    i.get("text").and_then(|x| x.as_str())
                                                })
                                                .collect::<String>()
                                        })
                                    })
                            })
                            .unwrap_or_else(|| format!("Playlist {pid}"));
                        out.push(DiscoveredPlaylist {
                            playlist_id: pid.to_string(),
                            url: as_youtube_playlist_url(pid),
                            music_url: as_music_playlist_url(pid),
                            title: normalize_whitespace(&title),
                            uploader: None,
                            artwork_url: None,
                            track_count: None,
                            selected: true,
                        });
                    }
                }
                for child in map.values() {
                    visit(child, out, seen);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    visit(item, out, seen);
                }
            }
            _ => {}
        }
    }
    visit(data, &mut out, &mut seen);
    out
}

/// Extract ALL track rows from a YouTube Music playlist page in order.
/// Keeps OMV/UGC rows so our pipeline can inspect and upgrade them to official catalogue songs.
pub fn extract_music_track_rows(data: &Value) -> Vec<MusicTrackRow> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();

    fn visit(val: &Value, rows: &mut Vec<MusicTrackRow>, seen: &mut HashSet<String>) {
        match val {
            Value::Object(map) => {
                if let Some(renderer) = map.get("musicResponsiveListItemRenderer") {
                    if let Some(vid) = music_track_id_from_renderer(renderer) {
                        if seen.insert(vid.clone()) {
                            let parsed = parse_list_item_metadata(renderer);
                            let meta_col = column_text(renderer, 1);
                            let mvt = music_video_type_from_renderer(renderer);
                            let media_class = classify_music_media(&mvt, false, false);
                            let artist_display = if !parsed.artist_credits.is_empty() {
                                parsed
                                    .artist_credits
                                    .iter()
                                    .map(|c| c.name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            } else {
                                parsed.fallback_artist.unwrap_or(meta_col)
                            };
                            rows.push(MusicTrackRow {
                                id: vid,
                                title: column_text(renderer, 0),
                                artist: artist_display,
                                artist_credits: parsed.artist_credits,
                                album: parsed.album,
                                album_id: parsed.album_id,
                                artwork_url: pick_largest_thumb(renderer.get("thumbnail")),
                                duration_seconds: parsed.duration_seconds,
                                video_type: mvt,
                                media_class,
                                is_explicit: parsed.is_explicit,
                                original_video_id: None,
                            });
                        }
                    }
                    return;
                }
                for child in map.values() {
                    visit(child, rows, seen);
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    visit(item, rows, seen);
                }
            }
            _ => {}
        }
    }
    visit(data, &mut rows, &mut seen);
    rows
}

fn column_text(renderer: &Value, index: usize) -> String {
    let text = renderer
        .get("flexColumns")
        .and_then(|c| c.as_array())
        .and_then(|a| a.get(index))
        .and_then(|c| c.get("musicResponsiveListItemFlexColumnRenderer"))
        .and_then(|r| r.get("text"));
    let Some(t) = text else { return String::new() };
    if let Some(s) = t.get("simpleText").and_then(|v| v.as_str()) {
        return s.trim().to_string();
    }
    t.get("runs")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.get("text").and_then(|v| v.as_str()))
                .collect::<String>()
        })
        .map(|s| normalize_whitespace(&s))
        .unwrap_or_default()
}

fn music_track_id_from_renderer(renderer: &Value) -> Option<String> {
    if let Some(id) = renderer
        .get("playlistItemData")
        .and_then(|d| d.get("videoId"))
        .and_then(|v| v.as_str())
    {
        if is_valid_video_id(id) {
            return Some(id.to_string());
        }
    }
    if let Some(id) = renderer
        .get("navigationEndpoint")
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("videoId"))
        .and_then(|v| v.as_str())
    {
        if is_valid_video_id(id) {
            return Some(id.to_string());
        }
    }
    if let Some(id) = renderer
        .get("overlay")
        .and_then(|o| o.get("musicItemThumbnailOverlayRenderer"))
        .and_then(|r| r.get("content"))
        .and_then(|c| c.get("musicPlayButtonRenderer"))
        .and_then(|b| b.get("playNavigationEndpoint"))
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("videoId"))
        .and_then(|v| v.as_str())
    {
        if is_valid_video_id(id) {
            return Some(id.to_string());
        }
    }
    None
}

fn watch_mvt_under(node: &Value) -> Option<String> {
    match node {
        Value::Object(map) => {
            if let Some(s) = map
                .get("musicVideoType")
                .or_else(|| map.get("videoType"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                return Some(s.to_string());
            }
            for child in map.values() {
                if let Some(found) = watch_mvt_under(child) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => arr.iter().find_map(watch_mvt_under),
        _ => None,
    }
}

/// Extract `musicVideoType` strictly from the item's OWN playable regions
/// (direct renderer field, `overlay`, `flexColumns[0]`, `navigationEndpoint`, `onTap`)
/// rather than walking arbitrary menu/sub-item metadata.
fn music_video_type_from_renderer(renderer: &Value) -> String {
    if let Some(s) = renderer
        .get("musicVideoType")
        .or_else(|| renderer.get("videoType"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        return s.to_string();
    }
    let parts = [
        renderer.get("overlay"),
        renderer
            .get("flexColumns")
            .and_then(|c| c.as_array())
            .and_then(|a| a.first()),
        renderer.get("navigationEndpoint"),
        renderer.get("onTap"),
    ];
    for part in parts.into_iter().flatten() {
        if let Some(found) = watch_mvt_under(part) {
            return found;
        }
    }
    String::new()
}

fn page_type_from_run(run: &Value) -> Option<&str> {
    run.get("navigationEndpoint")
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseEndpointContextSupportedConfigs"))
        .and_then(|c| c.get("browseEndpointContextMusicConfig"))
        .and_then(|c| c.get("pageType"))
        .and_then(|v| v.as_str())
}

fn browse_id_from_run(run: &Value) -> Option<String> {
    run.get("navigationEndpoint")
        .and_then(|n| n.get("browseEndpoint"))
        .and_then(|b| b.get("browseId"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn looks_like_duration(s: &str) -> bool {
    let t = s.trim();
    t.contains(':')
        && t.split(':')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn ends_with_plays(s: &str) -> bool {
    s.trim()
        .strip_suffix("plays")
        .is_some_and(|head| head.ends_with(char::is_whitespace))
}

fn has_explicit_badge(badges: Option<&Value>) -> bool {
    badges
        .and_then(|b| b.as_array())
        .is_some_and(|arr| {
            arr.iter().any(|b| {
                b.get("musicInlineBadgeRenderer")
                    .and_then(|r| r.get("icon"))
                    .and_then(|i| i.get("iconType"))
                    .and_then(|t| t.as_str())
                    == Some("MUSIC_EXPLICIT_BADGE")
            })
        })
}

fn is_separator_run(runs: &[Value], idx: usize) -> bool {
    let has_nav = |j: usize| {
        runs.get(j)
            .is_some_and(|r| r.get("navigationEndpoint").is_some_and(|n| !n.is_null()))
    };
    if has_nav(idx) {
        return false;
    }
    let text = runs[idx].get("text").and_then(|v| v.as_str()).unwrap_or("");
    let italian_e = text.trim() == "e"
        && text.starts_with(char::is_whitespace)
        && text.ends_with(char::is_whitespace);
    !text.chars().any(char::is_alphanumeric)
        || (idx > 0
            && ((has_nav(idx - 1) && has_nav(idx + 1)) || (italian_e && idx + 1 < runs.len())))
}

fn has_podcast_show_link(runs: &[Value]) -> bool {
    runs.iter()
        .any(|run| page_type_from_run(run) == Some("MUSIC_PAGE_TYPE_PODCAST_SHOW_DETAIL_PAGE"))
}

struct ParsedListItemMeta {
    artist_credits: Vec<ArtistCredit>,
    fallback_artist: Option<String>,
    album: Option<String>,
    album_id: Option<String>,
    duration_seconds: Option<f64>,
    release_year: Option<i32>,
    is_explicit: bool,
    is_podcast_episode: bool,
}

/// Extract structured artist credits (linked IDs + unlinked names), album/ID, duration
/// (including fixed columns), release year, explicit badge, and podcast-episode detection
/// from a `musicResponsiveListItemRenderer`.
fn parse_list_item_metadata(item: &Value) -> ParsedListItemMeta {
    let flex = item
        .get("flexColumns")
        .and_then(|v| v.as_array())
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    let mut artist_credits: Vec<ArtistCredit> = Vec::new();
    let mut album: Option<String> = None;
    let mut album_id: Option<String> = None;
    let mut duration_seconds: Option<f64> = None;
    let mut is_podcast_episode = false;
    let mut meta_parts: Vec<String> = Vec::new();

    for (col_idx, fc) in flex.iter().enumerate().skip(1) {
        let Some(runs) = fc
            .get("musicResponsiveListItemFlexColumnRenderer")
            .and_then(|r| r.get("text"))
            .and_then(|t| t.get("runs"))
            .and_then(|a| a.as_array())
        else {
            continue;
        };
        if col_idx == 1 && has_podcast_show_link(runs) {
            is_podcast_episode = true;
        }
        let mut in_artist_zone = col_idx == 1;
        for (ri, run) in runs.iter().enumerate() {
            let raw_text = run.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let trimmed = normalize_whitespace(raw_text);
            if trimmed.is_empty() {
                continue;
            }
            let pt = page_type_from_run(run);
            let bid = browse_id_from_run(run);

            if col_idx == 1 && in_artist_zone {
                if trimmed == "•" {
                    if !artist_credits.is_empty() {
                        in_artist_zone = false;
                    }
                    continue;
                }
                if ri == 0 && TYPE_TOKENS.contains(&trimmed.to_ascii_lowercase().as_str()) {
                    continue;
                }
                if is_separator_run(runs, ri) || JOINER_RE.is_match(&trimmed) {
                    continue;
                }
                let is_artist_kind = pt.is_none_or(|k| {
                    k == "MUSIC_PAGE_TYPE_ARTIST" || k == "MUSIC_PAGE_TYPE_USER_CHANNEL"
                });
                if is_artist_kind
                    && !looks_like_duration(&trimmed)
                    && !ends_with_plays(&trimmed)
                    && !VIEWS_RE.is_match(&trimmed)
                    && !YEAR_ONLY_RE.is_match(&trimmed)
                {
                    if let Some(existing) = artist_credits
                        .iter_mut()
                        .find(|a| a.name.eq_ignore_ascii_case(&trimmed))
                    {
                        if existing.id.is_none() && bid.is_some() {
                            existing.id = bid;
                        }
                    } else {
                        artist_credits.push(ArtistCredit {
                            name: trimmed,
                            id: bid,
                        });
                    }
                    continue;
                }
                if pt.is_some() {
                    // Encountered a linked album/playlist/podcast before a bullet separator.
                    in_artist_zone = false;
                }
            }

            match pt {
                Some("MUSIC_PAGE_TYPE_ARTIST" | "MUSIC_PAGE_TYPE_USER_CHANNEL") => {
                    if let Some(existing) = artist_credits
                        .iter_mut()
                        .find(|a| a.name.eq_ignore_ascii_case(&trimmed) && a.id.is_none())
                    {
                        existing.id = bid;
                    } else if !artist_credits
                        .iter()
                        .any(|a| a.name.eq_ignore_ascii_case(&trimmed) && a.id == bid)
                    {
                        artist_credits.push(ArtistCredit {
                            name: trimmed,
                            id: bid,
                        });
                    }
                }
                Some("MUSIC_PAGE_TYPE_ALBUM") if album.is_none() => {
                    album = Some(trimmed);
                    album_id = bid;
                }
                _ if duration_seconds.is_none() && looks_like_duration(&trimmed) => {
                    duration_seconds = parse_duration_text(&trimmed);
                }
                _ => {}
            }
        }

        let joined = normalize_whitespace(
            &runs
                .iter()
                .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                .collect::<String>(),
        );
        if !joined.is_empty() {
            meta_parts.push(joined);
        }
    }

    // Playlist/album rows place track duration in `fixedColumns[0]`.
    if let Some(fixed_text) = item
        .get("fixedColumns")
        .and_then(|v| v.as_array())
        .and_then(|a| a.first())
        .and_then(|fc| fc.get("musicResponsiveListItemFixedColumnRenderer"))
        .and_then(|r| r.get("text"))
        .and_then(|t| t.get("runs"))
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|r| r.get("text"))
        .and_then(|v| v.as_str())
    {
        if looks_like_duration(fixed_text) {
            if let Some(d) = parse_duration_text(fixed_text) {
                duration_seconds = Some(d);
            }
        }
    }

    let (seg_artist, seg_album, seg_duration, release_year, _item_type) =
        parse_meta_segments(&meta_parts.join(" • "));
    let fallback_artist = (!seg_artist.is_empty()
        && !looks_like_duration(&seg_artist)
        && !ends_with_plays(&seg_artist)
        && !VIEWS_RE.is_match(&seg_artist)
        && !TYPE_TOKENS.contains(&seg_artist.to_ascii_lowercase().as_str()))
    .then_some(seg_artist);

    if artist_credits.is_empty() && !is_podcast_episode {
        if let Some(ref fa) = fallback_artist {
            // Avoid treating an unlinked album name as an artist if it equals parsed album.
            if album.as_deref() != Some(fa.as_str()) {
                artist_credits.push(ArtistCredit {
                    name: fa.clone(),
                    id: None,
                });
            }
        }
    }
    if album.is_none() {
        album = seg_album.filter(|a| !ends_with_plays(a) && !VIEWS_RE.is_match(a));
    }
    if duration_seconds.is_none() {
        duration_seconds = seg_duration;
    }

    ParsedListItemMeta {
        artist_credits,
        fallback_artist,
        album,
        album_id,
        duration_seconds,
        release_year,
        is_explicit: has_explicit_badge(item.get("badges")),
        is_podcast_episode,
    }
}

fn shelf_continuation_token(shelf: &Value) -> Option<String> {
    shelf
        .get("continuations")
        .and_then(|c| c.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|entry| {
                entry
                    .get("nextContinuationData")
                    .and_then(|d| d.get("continuation"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_string)
            })
        })
}

fn trailing_item_continuation_token(items: &[Value]) -> Option<String> {
    items.iter().rev().find_map(|item| {
        item.get("continuationItemRenderer")
            .and_then(|r| r.get("continuationEndpoint"))
            .and_then(|e| e.get("continuationCommand"))
            .and_then(|c| c.get("token"))
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
    })
}

fn is_songs_shelf_title(title: &str) -> bool {
    let low = title.trim().to_ascii_lowercase();
    if low.is_empty() {
        return true;
    }
    if NON_SONG_SHELF_TITLES.iter().any(|t| *t == low) {
        return false;
    }
    low.contains("song")
}

/// Extract raw search rows + optional next-page continuation token across all InnerTube
/// search and continuation layouts.
pub fn extract_search_page_rows(payload: &Value, songs_filter_only: bool) -> (Vec<Value>, Option<String>) {
    let mut rows = Vec::new();
    let mut token: Option<String> = None;

    // 1. Primary search response: `contents.tabbedSearchResultsRenderer.tabs[]`
    if let Some(tabs) = payload
        .get("contents")
        .and_then(|c| c.get("tabbedSearchResultsRenderer"))
        .and_then(|r| r.get("tabs"))
        .and_then(|t| t.as_array())
    {
        let chosen = tabs
            .iter()
            .filter_map(|t| t.get("tabRenderer"))
            .find(|tr| tr.get("selected").and_then(|v| v.as_bool()) == Some(true))
            .or_else(|| tabs.first().and_then(|t| t.get("tabRenderer")));

        if let Some(sections) = chosen
            .and_then(|tr| tr.get("content"))
            .and_then(|c| c.get("sectionListRenderer"))
            .and_then(|s| s.get("contents"))
            .and_then(|a| a.as_array())
        {
            for sec in sections {
                if !songs_filter_only {
                    if sec.get("musicCardShelfRenderer").is_some() {
                        rows.push(sec.clone());
                    }
                }
                if let Some(shelf) = sec.get("musicShelfRenderer") {
                    let shelf_title = shelf
                        .get("title")
                        .and_then(|t| t.get("runs"))
                        .and_then(|r| r.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|i| i.get("text").and_then(|v| v.as_str()))
                                .collect::<String>()
                        })
                        .unwrap_or_default();
                    if songs_filter_only && !is_songs_shelf_title(&shelf_title) {
                        continue;
                    }
                    if let Some(items) = shelf.get("contents").and_then(|c| c.as_array()) {
                        rows.extend(items.iter().cloned());
                        token = token
                            .or_else(|| shelf_continuation_token(shelf))
                            .or_else(|| trailing_item_continuation_token(items));
                    }
                }
                if !songs_filter_only {
                    if let Some(items) = sec
                        .get("itemSectionRenderer")
                        .and_then(|i| i.get("contents"))
                        .and_then(|c| c.as_array())
                    {
                        rows.extend(items.iter().cloned());
                    }
                }
            }
            return (rows, token);
        }
    }

    // 2. Appended continuation items (`onResponseReceivedActions`)
    if let Some(appended) = payload
        .get("onResponseReceivedActions")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.get("appendContinuationItemsAction"))
        .and_then(|x| x.get("continuationItems"))
        .and_then(|x| x.as_array())
    {
        rows.extend(appended.iter().cloned());
        return (rows, trailing_item_continuation_token(appended));
    }

    // 3. Direct shelf continuation (`continuationContents.musicShelfContinuation`)
    if let Some(shelf) = payload
        .get("continuationContents")
        .and_then(|c| c.get("musicShelfContinuation"))
    {
        if let Some(items) = shelf.get("contents").and_then(|c| c.as_array()) {
            rows.extend(items.iter().cloned());
            token = shelf_continuation_token(shelf)
                .or_else(|| trailing_item_continuation_token(items));
        }
        return (rows, token);
    }

    // 4. Whole-section continuation (`continuationContents.sectionListContinuation`)
    if let Some(sec) = payload
        .get("continuationContents")
        .and_then(|c| c.get("sectionListContinuation"))
    {
        if let Some(contents) = sec.get("contents").and_then(|c| c.as_array()) {
            for s in contents {
                if let Some(shelf) = s.get("musicShelfRenderer") {
                    if let Some(items) = shelf.get("contents").and_then(|c| c.as_array()) {
                        rows.extend(items.iter().cloned());
                        token = token
                            .or_else(|| shelf_continuation_token(shelf))
                            .or_else(|| trailing_item_continuation_token(items));
                    }
                }
            }
        }
        return (rows, token.or_else(|| shelf_continuation_token(sec)));
    }

    (rows, None)
}

/// Parse a dedicated YouTube Music Songs-filter response (or its continuation page).
/// Preserves exact search-result ordering, deduplicates by video ID, validates Songs category,
/// and assigns `YtmCatalogueSong` ONLY when MVT is missing inside this Songs-filter context.
pub fn parse_ytm_songs_page(
    payload: &Value,
    provenance: &str,
    rank_offset: usize,
    limit: usize,
) -> (Vec<MatchCandidate>, Option<String>) {
    let (rows, token) = extract_search_page_rows(payload, true);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for row in rows {
        if let Some(item) = row.get("musicResponsiveListItemRenderer") {
            if let Some((id, mut cand)) = parse_responsive_item_with_context(item, true, provenance) {
                if seen.insert(id) {
                    cand.search_rank = Some(rank_offset + out.len());
                    out.push(cand);
                    if out.len() >= limit.max(1) {
                        break;
                    }
                }
            }
        }
    }
    (out, token)
}

pub fn parse_ytm_search_html(html: &str, limit: usize) -> Vec<MatchCandidate> {
    let Some(payload) = extract_pushed_json(html, "/search") else {
        return Vec::new();
    };
    parse_ytm_json_search(&payload, limit)
}

/// General (unfiltered) YouTube Music JSON search parser.
/// Preserves result ordering; rows lacking explicit `musicVideoType` remain `Unknown`.
pub fn parse_ytm_json_search(payload: &Value, limit: usize) -> Vec<MatchCandidate> {
    let (rows, _) = extract_search_page_rows(payload, false);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if !rows.is_empty() {
        for row in rows {
            if let Some(card) = row.get("musicCardShelfRenderer") {
                if let Some((id, mut cand)) = parse_top_card(card, "ytm_unfiltered_search") {
                    if seen.insert(id) {
                        cand.search_rank = Some(out.len());
                        out.push(cand);
                    }
                }
            }
            if let Some(item) = row.get("musicResponsiveListItemRenderer") {
                if let Some((id, mut cand)) =
                    parse_responsive_item_with_context(item, false, "ytm_unfiltered_search")
                {
                    if seen.insert(id) {
                        cand.search_rank = Some(out.len());
                        out.push(cand);
                    }
                }
            }
            if out.len() >= limit.max(1) {
                break;
            }
        }
        return out;
    }

    // Fallback walk for stripped test fixtures that omit `tabbedSearchResultsRenderer`.
    fn walk(node: &Value, out: &mut Vec<MatchCandidate>, seen: &mut HashSet<String>) {
        match node {
            Value::Object(map) => {
                if let Some(card) = map.get("musicCardShelfRenderer") {
                    if let Some((id, mut cand)) = parse_top_card(card, "ytm_unfiltered_search") {
                        if seen.insert(id) {
                            cand.search_rank = Some(out.len());
                            out.push(cand);
                        }
                    }
                }
                if let Some(item) = map.get("musicResponsiveListItemRenderer") {
                    if let Some((id, mut cand)) =
                        parse_responsive_item_with_context(item, false, "ytm_unfiltered_search")
                    {
                        if seen.insert(id) {
                            cand.search_rank = Some(out.len());
                            out.push(cand);
                        }
                    }
                }
                for val in map.values() {
                    walk(val, out, seen);
                }
            }
            Value::Array(arr) => {
                for val in arr {
                    walk(val, out, seen);
                }
            }
            _ => {}
        }
    }
    walk(payload, &mut out, &mut seen);
    out.truncate(limit.max(1));
    out
}

fn parse_top_card(card: &Value, provenance: &str) -> Option<(String, MatchCandidate)> {
    let title_runs = card.get("title")?.get("runs")?.as_array()?;
    let title = normalize_whitespace(
        &title_runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
            .collect::<String>(),
    );
    if title.is_empty() {
        return None;
    }
    let (mut vid, mut mvt) = extract_watch_info(title_runs);
    if vid.is_none() {
        let we = card.get("onTap").and_then(|o| o.get("watchEndpoint"));
        vid = we
            .and_then(|w| w.get("videoId"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        if mvt.is_empty() {
            mvt = we
                .and_then(|w| w.get("watchEndpointMusicSupportedConfigs"))
                .and_then(|c| c.get("watchEndpointMusicConfig"))
                .and_then(|c| c.get("musicVideoType"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
        }
    }
    let video_id = vid.filter(|id| is_valid_video_id(id))?;
    let sub_runs = card
        .get("subtitle")
        .and_then(|s| s.get("runs"))
        .and_then(|r| r.as_array());
    let sub_text = sub_runs
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default();
    let (artist, album, duration, year, _item_type) = parse_meta_segments(&sub_text);
    let media_class = classify_music_media(&mvt, false, !title.is_empty() && !artist.is_empty());
    let (uploader, is_fallback, provider) = metadata_for_media_class(media_class, &artist);
    let artists = if artist.is_empty() {
        Vec::new()
    } else {
        vec![artist.clone()]
    };

    Some((
        video_id.clone(),
        MatchCandidate {
            url: as_music_track_url(&video_id),
            title,
            artist: (!artist.is_empty()).then_some(artist),
            artists,
            uploader: uploader.clone(),
            channel: uploader,
            album,
            duration_seconds: duration,
            release_year: year,
            provider: provider.to_string(),
            thumbnail_url: pick_largest_thumb(card.get("thumbnail")),
            music_video_type: (!mvt.is_empty()).then_some(mvt),
            media_class,
            source_provenance: provenance.to_string(),
            is_fallback_source: is_fallback,
            ..Default::default()
        },
    ))
}

fn parse_responsive_item_with_context(
    item: &Value,
    in_songs_filter: bool,
    provenance: &str,
) -> Option<(String, MatchCandidate)> {
    let mut vid = item
        .get("playlistItemData")
        .and_then(|d| d.get("videoId"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let overlay_we = item
        .get("overlay")
        .and_then(|o| o.get("musicItemThumbnailOverlayRenderer"))
        .and_then(|r| r.get("content"))
        .and_then(|c| c.get("musicPlayButtonRenderer"))
        .and_then(|b| b.get("playNavigationEndpoint"))
        .and_then(|n| n.get("watchEndpoint"));
    if vid.is_none() {
        vid = overlay_we
            .and_then(|w| w.get("videoId"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
    }

    let flex = item.get("flexColumns")?.as_array()?;
    let title_runs = flex
        .first()?
        .get("musicResponsiveListItemFlexColumnRenderer")?
        .get("text")?
        .get("runs")?
        .as_array()?;
    let title = normalize_whitespace(
        &title_runs
            .iter()
            .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
            .collect::<String>(),
    );
    if title.is_empty() {
        return None;
    }
    let (rvid, _) = extract_watch_info(title_runs);
    let video_id = vid.or(rvid).filter(|id| is_valid_video_id(id))?;
    let mvt = music_video_type_from_renderer(item);
    let parsed = parse_list_item_metadata(item);
    // Do not treat podcast episodes as songs in Songs-filter discovery.
    if in_songs_filter && parsed.is_podcast_episode {
        return None;
    }

    let artist_credits = parsed.artist_credits;
    let parsed_artists: Vec<String> = artist_credits.iter().map(|c| c.name.clone()).collect();
    let artist_display = if !parsed_artists.is_empty() {
        parsed_artists.join(", ")
    } else {
        parsed.fallback_artist.unwrap_or_default()
    };
    let album = parsed.album;
    let album_id = parsed.album_id;
    let duration = parsed.duration_seconds;
    let year = parsed.release_year;
    let is_explicit = parsed.is_explicit;
    let has_required_song_meta =
        !title.is_empty() && !artist_credits.is_empty() && !parsed.is_podcast_episode;
    let media_class = classify_music_media(&mvt, in_songs_filter, has_required_song_meta);
    let (uploader, is_fallback, provider) = metadata_for_media_class(media_class, &artist_display);

    Some((
        video_id.clone(),
        MatchCandidate {
            url: as_music_track_url(&video_id),
            title,
            artist: (!artist_display.is_empty()).then_some(artist_display),
            artists: parsed_artists,
            artist_credits,
            uploader: uploader.clone(),
            channel: uploader,
            album,
            album_id,
            duration_seconds: duration,
            release_year: year,
            provider: provider.to_string(),
            thumbnail_url: pick_largest_thumb(item.get("thumbnail")),
            music_video_type: (!mvt.is_empty()).then_some(mvt),
            media_class,
            source_provenance: provenance.to_string(),
            is_fallback_source: is_fallback,
            is_explicit,
            ..Default::default()
        },
    ))
}

fn metadata_for_media_class(
    class: MusicMediaClass,
    artist: &str,
) -> (String, bool, &'static str) {
    match class {
        MusicMediaClass::OfficialArtTrack => (
            if artist.is_empty() {
                "YouTube Music Art Track".to_string()
            } else {
                format!("{artist} - Topic")
            },
            false,
            "ytmusic_catalogue",
        ),
        MusicMediaClass::YtmCatalogueSong => (
            if artist.is_empty() {
                "YouTube Music Song".to_string()
            } else {
                artist.to_string()
            },
            false,
            "ytmusic_catalogue",
        ),
        MusicMediaClass::OfficialMusicVideo => (
            if artist.is_empty() {
                "Official Video".to_string()
            } else {
                format!("{artist} (Official Video)")
            },
            true,
            "ytmusic_video",
        ),
        MusicMediaClass::UserGeneratedVideo => (
            if artist.is_empty() {
                "User Upload".to_string()
            } else {
                format!("{artist} (Upload)")
            },
            true,
            "ytmusic_ugc",
        ),
        MusicMediaClass::Unknown => (
            if artist.is_empty() {
                "YouTube Music".to_string()
            } else {
                artist.to_string()
            },
            true,
            "ytmusic_crawl",
        ),
    }
}

fn extract_watch_info(runs: &[Value]) -> (Option<String>, String) {
    for r in runs {
        if let Some(we) = r
            .get("navigationEndpoint")
            .and_then(|n| n.get("watchEndpoint"))
        {
            if let Some(vid) = we.get("videoId").and_then(|v| v.as_str()) {
                let mvt = we
                    .get("watchEndpointMusicSupportedConfigs")
                    .and_then(|c| c.get("watchEndpointMusicConfig"))
                    .and_then(|c| c.get("musicVideoType"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                return (Some(vid.to_string()), mvt);
            }
        }
    }
    (None, String::new())
}

pub fn parse_meta_segments(
    joined: &str,
) -> (String, Option<String>, Option<f64>, Option<i32>, String) {
    let mut item_type = String::new();
    let mut duration = None;
    let mut year = None;
    let mut remaining = Vec::new();
    for seg in joined
        .split('•')
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
    {
        let low = seg.to_lowercase();
        if item_type.is_empty() && TYPE_TOKENS.contains(&low.as_str()) {
            item_type = low;
            continue;
        }
        if duration.is_none() && seg.contains(':') {
            if let Some(d) = parse_duration_text(&seg) {
                duration = Some(d);
                continue;
            }
        }
        if VIEWS_RE.is_match(&seg) {
            continue;
        }
        if year.is_none() && YEAR_ONLY_RE.is_match(&seg) {
            if let Ok(y) = seg.parse::<i32>() {
                year = Some(y);
                continue;
            }
        }
        remaining.push(seg);
    }
    let artist = remaining.first().cloned().unwrap_or_default();
    let album = remaining.get(1).cloned();
    (artist, album, duration, year, item_type)
}

fn pick_largest_thumb(node: Option<&Value>) -> Option<String> {
    let thumbs = node?
        .get("musicThumbnailRenderer")
        .or_else(|| node?.get("croppedSquareThumbnailRenderer"))?
        .get("thumbnail")?
        .get("thumbnails")?
        .as_array()?;
    thumbs
        .iter()
        .filter_map(|t| {
            let url = t.get("url")?.as_str()?;
            if is_ordinary_video_thumbnail_url(url) {
                return None;
            }
            let w = t.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let h = t.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            if w > 0 && h > 0 && !is_square_aspect(w, h) {
                return None;
            }
            Some(((w as u64) * (h as u64), upgrade_ytm_square_artwork_url(url)))
        })
        .max_by_key(|(area, _)| *area)
        .map(|(_, url)| url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_channel_playlists_and_music_rows_without_dropping_omv() {
        let html = r#"
        <html><head><script>
        var ytInitialData = {
            "tabs": [
                {"playlistId": "OLAK5uy_rel1", "title": {"simpleText": "First Release"}},
                {"playlistId": "OLAK5uy_rel2", "title": {"runs": [{"text": "Second Release"}]}},
                {"playlistId": "OLAK5uy_rel1", "title": {"simpleText": "Duplicate"}}
            ]
        };
        </script></head></html>"#;
        let pls = parse_channel_playlists_html(html);
        assert_eq!(pls.len(), 2);
        assert_eq!(pls[0].playlist_id, "OLAK5uy_rel1");
        assert_eq!(
            pls[0].music_url,
            "https://music.youtube.com/playlist?list=OLAK5uy_rel1"
        );
        assert_eq!(pls[1].title, "Second Release");

        let ytm_json: Value = json!({
            "contents": [
                {"musicResponsiveListItemRenderer": {
                    "playlistItemData": {"videoId": "abcDEF12345"},
                    "musicVideoType": "MUSIC_VIDEO_TYPE_OMV",
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Song One"}]}}},
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Artist A"}]}}}
                    ]
                }},
                {"musicResponsiveListItemRenderer": {
                    "navigationEndpoint": {"watchEndpoint": {"videoId": "xyz78901234"}},
                    "flexColumns": [
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Song Two"}]}}},
                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Artist B"}]}}}
                    ]
                }}
            ]
        });
        let rows = extract_music_track_rows(&ytm_json);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, "abcDEF12345");
        assert_eq!(rows[0].video_type, "MUSIC_VIDEO_TYPE_OMV");
        assert_eq!(rows[0].media_class, MusicMediaClass::OfficialMusicVideo);
        assert_eq!(rows[1].id, "xyz78901234");
        assert_eq!(rows[1].media_class, MusicMediaClass::Unknown);
    }

    #[test]
    fn distinguishes_missing_mvt_songs_filter_vs_unfiltered_and_videos() {
        assert_eq!(
            classify_music_media("MUSIC_VIDEO_TYPE_ATV", false, true),
            MusicMediaClass::OfficialArtTrack
        );
        assert_eq!(
            classify_music_media("MUSIC_VIDEO_TYPE_OMV", true, true),
            MusicMediaClass::OfficialMusicVideo
        );
        assert_eq!(
            classify_music_media("MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC", true, true),
            MusicMediaClass::OfficialMusicVideo
        );
        assert_eq!(
            classify_music_media("MUSIC_VIDEO_TYPE_UGC", true, true),
            MusicMediaClass::UserGeneratedVideo
        );
        assert_eq!(
            classify_music_media("", true, true),
            MusicMediaClass::YtmCatalogueSong
        );
        assert_eq!(
            classify_music_media("", false, true),
            MusicMediaClass::Unknown
        );
        assert_eq!(
            classify_music_media("", true, false),
            MusicMediaClass::Unknown
        );

        let songs_payload: Value = serde_json::from_str(
            r#"{
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "selected": true,
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [
                                        {
                                            "musicShelfRenderer": {
                                                "title": {"runs": [{"text": "Songs"}]},
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "playlistItemData": {"videoId": "noMvtSong12"},
                                                        "thumbnail": {"musicThumbnailRenderer": {"thumbnail": {"thumbnails": [
                                                            {"url": "https://yt3.googleusercontent.com/art=w120-h120-l90-rj", "width": 120, "height": 120}
                                                        ]}}},
                                                        "flexColumns": [
                                                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Night Drive"}]}}},
                                                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [
                                                                {"text": "Artist One", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}},
                                                                {"text": " & "},
                                                                {"text": "Artist Two", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ARTIST"}}}}},
                                                                {"text": " • "},
                                                                {"text": "Debut LP", "navigationEndpoint": {"browseEndpoint": {"browseEndpointContextSupportedConfigs": {"browseEndpointContextMusicConfig": {"pageType": "MUSIC_PAGE_TYPE_ALBUM"}}}}},
                                                                {"text": " • "},
                                                                {"text": "3:42"}
                                                            ]}}}
                                                        ]
                                                    }
                                                }],
                                                "continuations": [{"nextContinuationData": {"continuation": "TOK_PAGE_2"}}]
                                            }
                                        },
                                        {
                                            "musicShelfRenderer": {
                                                "title": {"runs": [{"text": "Videos"}]},
                                                "contents": [{
                                                    "musicResponsiveListItemRenderer": {
                                                        "playlistItemData": {"videoId": "skipVideo12"},
                                                        "flexColumns": [
                                                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Wrong Shelf"}]}}},
                                                            {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Artist"}]}}}
                                                        ]
                                                    }
                                                }]
                                            }
                                        }
                                    ]
                                }
                            }
                        }
                    }]
                }
            }
        }"#,
        )
        .unwrap();
        let (items, cont) = parse_ytm_songs_page(&songs_payload, "ytm_songs_filter", 0, 20);
        assert_eq!(items.len(), 1, "Must filter out non-Songs shelf");
        assert_eq!(cont.as_deref(), Some("TOK_PAGE_2"));
        assert_eq!(items[0].media_class, MusicMediaClass::YtmCatalogueSong);
        assert!(items[0].music_video_type.is_none(), "Must NOT falsely label missing MVT as ATV");
        assert_eq!(items[0].artists, vec!["Artist One", "Artist Two"]);
        assert_eq!(items[0].album.as_deref(), Some("Debut LP"));
        assert_eq!(items[0].duration_seconds, Some(222.0));
        assert_eq!(
            items[0].thumbnail_url.as_deref(),
            Some("https://yt3.googleusercontent.com/art=w1200-h1200-l90-rj")
        );

        // Unfiltered search with identical missing-MVT row stays Unknown!
        let unfiltered = parse_ytm_json_search(&songs_payload, 20);
        let no_mvt = unfiltered
            .iter()
            .find(|c| c.url.contains("noMvtSong12"))
            .unwrap();
        assert_eq!(no_mvt.media_class, MusicMediaClass::Unknown);
        assert!(no_mvt.is_fallback_source);
    }

    #[test]
    fn parses_homepage_client_version_visitor_and_guards() {
        let html = format!(
            "{}\"INNERTUBE_CONTEXT_GL\":\"US\",\"INNERTUBE_CLIENT_VERSION\":\"1.20261213.16.00\",\"VISITOR_DATA\":\"VIS123\"",
            " ".repeat(100)
        );
        let ctx = parse_homepage_context(&html, "https://music.youtube.com/", None).unwrap();
        assert_eq!(ctx.client_version, "1.20261213.16.00");
        assert_eq!(ctx.visitor_data, "VIS123");

        let stub = "<html><body>YouTube Music isn't available in your country</body></html>";
        assert_eq!(
            parse_homepage_context(stub, "https://music.youtube.com/", None).unwrap_err(),
            YtmApiError::RegionUnavailable
        );
        let captcha = r#"<html><form action="https://www.google.com/sorry/index"></form></html>"#;
        assert!(matches!(
            parse_homepage_context(captcha, "https://music.youtube.com/", None).unwrap_err(),
            YtmApiError::ConsentOrChallenge(_)
        ));
    }

    #[tokio::test]
    async fn fetches_dynamic_context_caches_and_reads_continuation_page() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir().unwrap();
        let cache_file = dir.path().join("ytm_client.json");
        let hits = Arc::new(Mutex::new(Vec::<String>::new()));
        let hits_srv = hits.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req.lines().next().unwrap_or("").to_string();
                hits_srv.lock().await.push(req.clone());

                let (status, headers, body) = if first_line.starts_with("GET / ") {
                    let html = format!(
                        "{}\"INNERTUBE_CONTEXT_GL\":\"US\",\"INNERTUBE_CLIENT_VERSION\":\"1.20990101.01.00\",\"VISITOR_DATA\":\"VIS_HTML\"",
                        "x".repeat(50)
                    );
                    (
                        "200 OK",
                        "Content-Type: text/html\r\nSet-Cookie: __Secure-YEC=VIS_COOKIE; Path=/\r\n",
                        html,
                    )
                } else if first_line.starts_with("POST /youtubei/v1/search") {
                    if req.contains("\"continuation\":\"PAGE2_TOK\"") {
                        let p2 = json!({
                            "continuationContents": {
                                "musicShelfContinuation": {
                                    "contents": [{
                                        "musicResponsiveListItemRenderer": {
                                            "playlistItemData": {"videoId": "page2Song12"},
                                            "flexColumns": [
                                                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Second Page Song"}]}}},
                                                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Test Artist"}, {"text": " • "}, {"text": "3:15"}]}}}
                                            ]
                                        }
                                    }]
                                }
                            }
                        });
                        ("200 OK", "Content-Type: application/json\r\n", p2.to_string())
                    } else {
                        let p1: Value = serde_json::from_str(
                            r#"{
                            "contents": {
                                "tabbedSearchResultsRenderer": {
                                    "tabs": [{
                                        "tabRenderer": {
                                            "selected": true,
                                            "content": {
                                                "sectionListRenderer": {
                                                    "contents": [{
                                                        "musicShelfRenderer": {
                                                            "title": {"runs": [{"text": "Songs"}]},
                                                            "contents": [{
                                                                "musicResponsiveListItemRenderer": {
                                                                    "playlistItemData": {"videoId": "page1Song12"},
                                                                    "overlay": {"musicItemThumbnailOverlayRenderer": {"content": {"musicPlayButtonRenderer": {"playNavigationEndpoint": {"watchEndpoint": {"videoId": "page1Song12", "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {"musicVideoType": "MUSIC_VIDEO_TYPE_ATV"}}}}}}}},
                                                                    "flexColumns": [
                                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "First Page Song"}]}}},
                                                                        {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{"text": "Test Artist"}, {"text": " • "}, {"text": "3:00"}]}}}
                                                                    ]
                                                                }
                                                            }],
                                                            "continuations": [{"nextContinuationData": {"continuation": "PAGE2_TOK"}}]
                                                        }
                                                    }]
                                                }
                                            }
                                        }
                                    }]
                                }
                            }
                        }"#,
                        )
                        .unwrap();
                        ("200 OK", "Content-Type: application/json\r\n", p1.to_string())
                    }
                } else {
                    ("404 Not Found", "Content-Type: text/plain\r\n", "missing".to_string())
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes()).await;
            }
        });

        let scraper = YouTubeMusicScraper::with_origin_and_cache(
            5,
            format!("http://{addr}"),
            cache_file.clone(),
        );
        let res = scraper
            .search_songs_with_pages("Test Artist", 5, 2)
            .await
            .unwrap();
        assert_eq!(res.pages_fetched, 2);
        assert_eq!(res.candidates.len(), 2);
        assert_eq!(res.candidates[0].media_class, MusicMediaClass::OfficialArtTrack);
        assert_eq!(res.candidates[1].media_class, MusicMediaClass::YtmCatalogueSong);
        assert!(res.candidates[1].music_video_type.is_none());

        // Verify homepage fetched only once and headers carried dynamic client version & visitor ID.
        let recorded = hits.lock().await.clone();
        let home_fetches = recorded.iter().filter(|r| r.starts_with("GET / ")).count();
        assert_eq!(home_fetches, 1, "Homepage must be cached, not fetched per request");
        assert!(
            recorded.iter().any(|r| r.contains("1.20990101.01.00") && r.contains("VIS_COOKIE")),
            "Requests must include dynamic client version and __Secure-YEC visitor ID"
        );
        assert!(cache_file.is_file());
        server.abort();
    }

    #[test]
    fn extracts_pushed_browse_json_and_best_channel_avatar() {
        let html = r#"<script>initialData.push({path: '\/browse', params: JSON.parse('{}'), data: '{"contents": []}'})</script><meta property="og:image" content="https://yt3.googleusercontent.com/cover=w544-h544-l90-rj">"#;
        assert!(extract_pushed_json(html, "/browse").is_some());
        assert_eq!(
            extract_og_image(html).as_deref(),
            Some("https://yt3.googleusercontent.com/cover=w1200-h1200-l90-rj")
        );

        let ch_info = json!({
            "thumbnails": [
                {"url": "https://yt3.googleusercontent.com/ban=w2560-fcrop64=1,00005a57ffffa5a8-k-c0xffffffff-no-nd-rj", "width": 2560, "height": 424, "id": "5"},
                {"url": "https://yt3.googleusercontent.com/ytc/av=s900-c-k-c0x00ffffff-no-rj", "width": 900, "height": 900, "id": "7"},
                {"url": "https://yt3.googleusercontent.com/ytc/av=s0", "id": "avatar_uncropped"}
            ]
        });
        assert_eq!(
            extract_best_channel_avatar(&ch_info).as_deref(),
            Some("https://yt3.googleusercontent.com/ytc/av=s1200-c-k-c0x00ffffff-no-rj")
        );
    }
}