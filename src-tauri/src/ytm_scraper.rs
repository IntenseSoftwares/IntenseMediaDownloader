//! Pure-Rust YouTube Music & Channel scraper + public InnerTube WEB_REMIX helpers.
//! - Uses `music.youtube.com/youtubei/v1/search` with official **Songs** filter (`MUSIC_VIDEO_TYPE_ATV`)
//!   to resolve genuine label/distributor Art Tracks instead of official music videos or random uploads.
//! - Uses `music.youtube.com/youtubei/v1/next` to inspect true `musicVideoType` and extract
//!   high-resolution square `yt3/lh3.googleusercontent.com` album artwork (`=w1200-h1200-l90-rj`).
//! - Uses `music.youtube.com/youtubei/v1/browse` + HTML fallback (`initialData.push` AND `ytInitialData`)
//!   for release/playlist metadata, square release artwork, and ordered track rows.
//! - Respects consent/verification/rate-limit gates (never bypasses restrictions).

use crate::artwork::{
    is_ordinary_video_thumbnail_url, is_square_aspect, upgrade_ytm_square_artwork_url,
};
use crate::constants::BROWSER_USER_AGENT;
use crate::models::{DiscoveredPlaylist, MatchCandidate};
use crate::text::{normalize_whitespace, parse_duration_text, parse_year};
use crate::url_parser::{
    as_music_playlist_url, as_music_track_url, as_youtube_playlist_url, is_valid_video_id,
};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::time::Duration;

/// Official YouTube Music InnerTube search filter params for **Songs** (official catalogue Art Tracks).
const YTM_SONGS_FILTER_PARAMS: &str = "EgWKAQIIAWoKEAkQBRAKEAMQBA%3D%3D";
const YTM_SONGS_FILTER_PARAMS_ALT: &str = "EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D";
const YTM_INNERTUBE_CLIENT_VER: &str = "1.20261006.10.00";
const YTM_CONSENT_COOKIE: &str = "SOCS=CAISAiAD";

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

const BLOCKED_MARKERS: &[&str] = &[
    "recaptcha",
    "hcaptcha",
    "cf-turnstile",
    "verify you are human",
    "unusual traffic from your computer",
    "our systems have detected unusual traffic",
];
const TYPE_TOKENS: &[&str] = &[
    "song", "video", "album", "single", "ep", "artist", "playlist", "podcast", "episode", "profile",
];

fn is_bot_gated(html: &str, final_url: &str) -> bool {
    if final_url.to_lowercase().contains("consent.youtube.com") {
        return true;
    }
    let sample = &html[..html.len().min(10000)].to_lowercase();
    BLOCKED_MARKERS.iter().any(|m| sample.contains(m))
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
    pub album: Option<String>,
    pub artwork_url: Option<String>,
    pub duration_seconds: Option<f64>,
    pub video_type: String,
}

#[derive(Debug, Clone)]
pub struct MusicTrackInfo {
    pub video_id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub release_year: Option<i32>,
    pub duration_seconds: Option<f64>,
    pub artwork_url: Option<String>,
    pub music_video_type: String,
}

impl MusicTrackInfo {
    pub fn is_atv(&self) -> bool {
        self.music_video_type
            .eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV")
    }
}

#[derive(Debug, Clone)]
pub struct MusicPlaylistInfo {
    pub title: Option<String>,
    pub artwork_url: Option<String>,
    pub tracks: Vec<MusicTrackRow>,
}

/// Pick the best square avatar image from a `yt-dlp` channel JSON response.
/// Strictly ignores wide channel banners (`fcrop64` / aspect > 1.35).
pub fn extract_best_channel_avatar(info: &Value) -> Option<String> {
    let thumbs = info.get("thumbnails")?.as_array()?;
    // 1. Explicit `avatar_uncropped` id from yt-dlp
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
    // 2. Largest near-square thumbnail (never banner, never ordinary video thumbnail)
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
/// Strictly rejects `i.ytimg.com` video thumbnails, `fcrop64` banners, and non-square frames
/// so ordinary YouTube video thumbnails never become audio release artwork.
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
}

impl YouTubeMusicScraper {
    pub fn new(timeout_secs: u64) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(BROWSER_USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.max(8)))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    async fn post_innertube(&self, endpoint: &str, mut body: Value) -> Result<Value, String> {
        if let Some(obj) = body.as_object_mut() {
            obj.insert(
                "context".to_string(),
                json!({
                    "client": {
                        "clientName": "WEB_REMIX",
                        "clientVersion": YTM_INNERTUBE_CLIENT_VER,
                        "hl": "en",
                        "gl": "US"
                    }
                }),
            );
        }
        let url = format!("https://music.youtube.com/youtubei/v1/{endpoint}?prettyPrint=false");
        let resp = self
            .client
            .post(&url)
            .header("Content-Type", "application/json")
            .header("Origin", "https://music.youtube.com")
            .header("Referer", "https://music.youtube.com/")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Cookie", YTM_CONSENT_COOKIE)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("YouTube Music request failed: {e}"))?;
        let status = resp.status().as_u16();
        if matches!(status, 401 | 403 | 429) {
            return Err(format!(
                "YouTube Music declined unauthenticated request (HTTP {status})."
            ));
        }
        if status != 200 {
            return Err(format!("YouTube Music returned HTTP {status}."));
        }
        resp.json::<Value>()
            .await
            .map_err(|e| format!("Invalid YouTube Music JSON response: {e}"))
    }

    /// Primary catalogue resolver: search YouTube Music **Songs** (`MUSIC_VIDEO_TYPE_ATV` filter).
    /// Returns high-resolution square album artwork URLs (`=w1200-h1200-l90-rj`).
    pub async fn search_songs(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<MatchCandidate>, String> {
        let clean = normalize_whitespace(query);
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        for params in [YTM_SONGS_FILTER_PARAMS, YTM_SONGS_FILTER_PARAMS_ALT] {
            if let Ok(json) = self
                .post_innertube(
                    "search",
                    json!({
                        "query": clean,
                        "params": params
                    }),
                )
                .await
            {
                let parsed = parse_ytm_json_search(&json, limit);
                if !parsed.is_empty() {
                    return Ok(parsed);
                }
            }
        }
        Ok(Vec::new())
    }

    /// General YouTube Music search combining InnerTube Songs search first, falling back to unfiltered
    /// InnerTube search and public HTML `music.youtube.com/search?q=...`.
    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<MatchCandidate>, String> {
        let clean = normalize_whitespace(query);
        if clean.is_empty() {
            return Ok(Vec::new());
        }
        if let Ok(mut songs) = self.search_songs(&clean, limit).await {
            if !songs.is_empty() {
                // Keep ATV entries prioritized at the top
                songs.sort_by_key(|c| match c.music_video_type.as_deref() {
                    Some("MUSIC_VIDEO_TYPE_ATV") => 0u8,
                    Some("MUSIC_VIDEO_TYPE_OMV") => 1u8,
                    _ => 2u8,
                });
                return Ok(songs);
            }
        }
        // Fallback: public HTML search
        let resp = self
            .client
            .get("https://music.youtube.com/search")
            .query(&[("q", clean.as_str()), ("hl", "en")])
            .header("Accept-Language", "en-US,en;q=0.9")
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
    /// Checks InnerTube `browse` (`VL<playlist_id>`) first, then HTML (`initialData.push('/browse')` + `ytInitialData`).
    pub async fn fetch_music_playlist_info(
        &self,
        playlist_id: &str,
    ) -> Result<MusicPlaylistInfo, String> {
        let pid = playlist_id.trim();
        let browse_id = if pid.starts_with("VL") {
            pid.to_string()
        } else {
            format!("VL{pid}")
        };
        if let Ok(data) = self
            .post_innertube("browse", json!({ "browseId": browse_id }))
            .await
        {
            let tracks = extract_music_track_rows(&data);
            let (title, artwork_url) = extract_playlist_header_meta(&data);
            if !tracks.is_empty() || artwork_url.is_some() {
                return Ok(MusicPlaylistInfo {
                    title,
                    artwork_url,
                    tracks,
                });
            }
        }

        // HTML fallback (supports both `initialData.push({ path: '\/browse' })` and `ytInitialData`)
        let url = as_music_playlist_url(pid);
        let resp = self
            .client
            .get(&url)
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", "https://music.youtube.com/")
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
                let (t, a) = extract_playlist_header_meta(d);
                (t, a, extract_music_track_rows(d))
            }
            None => (None, None, Vec::new()),
        };
        Ok(MusicPlaylistInfo {
            title: hdr_title,
            artwork_url: hdr_art.or(og_art),
            tracks,
        })
    }

    pub async fn fetch_music_playlist_tracks(
        &self,
        playlist_id: &str,
    ) -> Result<Vec<MusicTrackRow>, String> {
        Ok(self.fetch_music_playlist_info(playlist_id).await?.tracks)
    }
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

    let renderer = contents
        .iter()
        .filter_map(|c| c.get("playlistPanelVideoRenderer"))
        .find(|r| {
            r.get("videoId")
                .and_then(|v| v.as_str())
                .is_some_and(|id| id == video_id)
        })
        .or_else(|| {
            contents
                .iter()
                .find_map(|c| c.get("playlistPanelVideoRenderer"))
        })?;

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

    let byline = renderer
        .get("longBylineText")
        .and_then(|t| t.get("runs"))
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.get("text").and_then(|v| v.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default();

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

    Some(MusicTrackInfo {
        video_id: video_id.to_string(),
        title: normalize_whitespace(&title),
        artist: (!artist_raw.is_empty()).then_some(artist_raw),
        album: album_raw.filter(|a| !VIEWS_RE.is_match(a) && parse_year(Some(a)).is_none()),
        release_year: year,
        duration_seconds,
        artwork_url,
        music_video_type: mvt,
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
/// Keeps OMV/UGC rows so our pipeline can inspect and upgrade them to official ATV Art Tracks!
pub fn extract_music_track_rows(data: &Value) -> Vec<MusicTrackRow> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();

    fn visit(val: &Value, rows: &mut Vec<MusicTrackRow>, seen: &mut HashSet<String>) {
        match val {
            Value::Object(map) => {
                if let Some(renderer) = map.get("musicResponsiveListItemRenderer") {
                    if let Some(vid) = music_track_id_from_renderer(renderer) {
                        if seen.insert(vid.clone()) {
                            let meta_col = column_text(renderer, 1);
                            let (artist, album, dur, _year, _item_type) =
                                parse_meta_segments(&meta_col);
                            rows.push(MusicTrackRow {
                                id: vid,
                                title: column_text(renderer, 0),
                                artist: if artist.is_empty() { meta_col } else { artist },
                                album,
                                artwork_url: pick_largest_thumb(renderer.get("thumbnail")),
                                duration_seconds: dur,
                                video_type: music_video_type_from_renderer(renderer),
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

fn music_video_type_from_renderer(renderer: &Value) -> String {
    if let Some(s) = renderer
        .get("musicVideoType")
        .or_else(|| renderer.get("videoType"))
        .and_then(|v| v.as_str())
    {
        return s.to_string();
    }
    if let Some(s) = renderer
        .get("overlay")
        .and_then(|o| o.get("musicItemThumbnailOverlayRenderer"))
        .and_then(|r| r.get("content"))
        .and_then(|c| c.get("musicPlayButtonRenderer"))
        .and_then(|b| b.get("playNavigationEndpoint"))
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("watchEndpointMusicSupportedConfigs"))
        .and_then(|c| c.get("watchEndpointMusicConfig"))
        .and_then(|c| c.get("musicVideoType"))
        .and_then(|v| v.as_str())
    {
        return s.to_string();
    }
    if let Some(s) = renderer
        .get("navigationEndpoint")
        .and_then(|n| n.get("watchEndpoint"))
        .and_then(|w| w.get("watchEndpointMusicSupportedConfigs"))
        .and_then(|c| c.get("watchEndpointMusicConfig"))
        .and_then(|c| c.get("musicVideoType"))
        .and_then(|v| v.as_str())
    {
        return s.to_string();
    }
    let mut stack = vec![renderer];
    while let Some(cur) = stack.pop() {
        match cur {
            Value::Object(map) => {
                for (k, v) in map {
                    if (k == "musicVideoType" || k == "videoType") && v.is_string() {
                        return v.as_str().unwrap_or("").to_string();
                    }
                    if v.is_object() || v.is_array() {
                        stack.push(v);
                    }
                }
            }
            Value::Array(arr) => {
                for item in arr {
                    stack.push(item);
                }
            }
            _ => {}
        }
    }
    String::new()
}

pub fn parse_ytm_search_html(html: &str, limit: usize) -> Vec<MatchCandidate> {
    let Some(payload) = extract_pushed_json(html, "/search") else {
        return Vec::new();
    };
    parse_ytm_json_search(&payload, limit)
}

pub fn parse_ytm_json_search(payload: &Value, limit: usize) -> Vec<MatchCandidate> {
    let mut raw: Vec<(u8, MatchCandidate)> = Vec::new();
    let mut seen = HashSet::new();

    fn walk(node: &Value, raw: &mut Vec<(u8, MatchCandidate)>, seen: &mut HashSet<String>) {
        match node {
            Value::Object(map) => {
                if let Some(card) = map.get("musicCardShelfRenderer") {
                    if let Some((id, prio, cand)) = parse_top_card(card) {
                        if seen.insert(id) {
                            raw.push((prio, cand));
                        }
                    }
                }
                if let Some(item) = map.get("musicResponsiveListItemRenderer") {
                    if let Some((id, prio, cand)) = parse_responsive_item(item) {
                        if seen.insert(id) {
                            raw.push((prio, cand));
                        }
                    }
                }
                for val in map.values() {
                    walk(val, raw, seen);
                }
            }
            Value::Array(arr) => {
                for val in arr {
                    walk(val, raw, seen);
                }
            }
            _ => {}
        }
    }
    walk(payload, &mut raw, &mut seen);
    raw.sort_by_key(|(p, _)| *p);
    raw.into_iter().take(limit.max(1)).map(|(_, c)| c).collect()
}

fn parse_top_card(card: &Value) -> Option<(String, u8, MatchCandidate)> {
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
        mvt = we
            .and_then(|w| w.get("watchEndpointMusicSupportedConfigs"))
            .and_then(|c| c.get("watchEndpointMusicConfig"))
            .and_then(|c| c.get("musicVideoType"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
    }
    let video_id = vid?;
    let sub_text = card
        .get("subtitle")
        .and_then(|s| s.get("runs"))
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                .collect::<String>()
        })
        .unwrap_or_default();
    let (artist, album, duration, year, item_type) = parse_meta_segments(&sub_text);
    if mvt.is_empty() && item_type == "song" {
        mvt = "MUSIC_VIDEO_TYPE_ATV".to_string();
    }
    let (uploader, prio) = classify_video_type(&mvt, &item_type, &artist);
    Some((
        video_id.clone(),
        prio,
        MatchCandidate {
            url: as_music_track_url(&video_id),
            title,
            artist: (!artist.is_empty()).then_some(artist),
            uploader: uploader.clone(),
            channel: uploader,
            album,
            duration_seconds: duration,
            release_year: year,
            provider: "ytmusic_catalogue".to_string(),
            thumbnail_url: pick_largest_thumb(card.get("thumbnail")),
            music_video_type: (!mvt.is_empty()).then_some(mvt),
            is_fallback_source: prio > 0,
            ..Default::default()
        },
    ))
}

fn parse_responsive_item(item: &Value) -> Option<(String, u8, MatchCandidate)> {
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
    let mut mvt = overlay_we
        .and_then(|w| w.get("watchEndpointMusicSupportedConfigs"))
        .and_then(|c| c.get("watchEndpointMusicConfig"))
        .and_then(|c| c.get("musicVideoType"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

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
    let (rvid, rmvt) = extract_watch_info(title_runs);
    let video_id = vid.or(rvid)?;
    if mvt.is_empty() {
        mvt = rmvt;
    }

    let mut meta_parts = Vec::new();
    for fc in flex.iter().skip(1) {
        if let Some(runs) = fc
            .get("musicResponsiveListItemFlexColumnRenderer")
            .and_then(|r| r.get("text"))
            .and_then(|t| t.get("runs"))
            .and_then(|a| a.as_array())
        {
            let txt = normalize_whitespace(
                &runs
                    .iter()
                    .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                    .collect::<String>(),
            );
            if !txt.is_empty() {
                meta_parts.push(txt);
            }
        }
    }
    if let Some(fixed) = item.get("fixedColumns").and_then(|v| v.as_array()) {
        for fc in fixed {
            if let Some(runs) = fc
                .get("musicResponsiveListItemFixedColumnRenderer")
                .and_then(|r| r.get("text"))
                .and_then(|t| t.get("runs"))
                .and_then(|a| a.as_array())
            {
                let txt = normalize_whitespace(
                    &runs
                        .iter()
                        .filter_map(|r| r.get("text").and_then(|v| v.as_str()))
                        .collect::<String>(),
                );
                if !txt.is_empty() {
                    meta_parts.push(txt);
                }
            }
        }
    }
    let (artist, album, duration, year, item_type) = parse_meta_segments(&meta_parts.join(" • "));
    let (uploader, prio) = classify_video_type(&mvt, &item_type, &artist);

    Some((
        video_id.clone(),
        prio,
        MatchCandidate {
            url: as_music_track_url(&video_id),
            title,
            artist: (!artist.is_empty()).then_some(artist),
            uploader: uploader.clone(),
            channel: uploader,
            album,
            duration_seconds: duration,
            release_year: year,
            provider: if prio == 0 {
                "ytmusic_catalogue".to_string()
            } else {
                "ytmusic_crawl".to_string()
            },
            thumbnail_url: pick_largest_thumb(item.get("thumbnail")),
            music_video_type: (!mvt.is_empty()).then_some(mvt),
            is_fallback_source: prio > 0,
            ..Default::default()
        },
    ))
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

fn classify_video_type(mvt: &str, item_type: &str, artist: &str) -> (String, u8) {
    let up = mvt.to_uppercase();
    if up == "MUSIC_VIDEO_TYPE_ATV" || item_type == "song" {
        let lbl = if artist.is_empty() {
            "YouTube Music Song".into()
        } else {
            format!("{artist} - Topic")
        };
        return (lbl, 0);
    }
    if up == "MUSIC_VIDEO_TYPE_OMV" {
        let lbl = if artist.is_empty() {
            "Official Video".into()
        } else {
            format!("{artist} (Official Video)")
        };
        return (lbl, 1);
    }
    (
        if artist.is_empty() {
            "YouTube Music".into()
        } else {
            artist.to_string()
        },
        2,
    )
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
        assert_eq!(rows[1].id, "xyz78901234");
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
