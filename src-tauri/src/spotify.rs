//! Zero-credential Spotify metadata resolver & local collection recovery (JSON/SpotDL/CSV/M3U).
//! Sends zero cookies, zero Authorization headers, and never bypasses HTTP 401/403/429 or bot gates.

use crate::artwork::detect_is_likely_playlist_collage;
use crate::constants::USER_AGENT;
use crate::db::Database;
use crate::models::{
    CollectionMetadata, DownloadMode, MetadataFreshness, ParsedInput, ResourceType,
    SessionManifest, TrackMetadata,
};
use crate::paths::get_manifests_dir;
use crate::text::{normalize_whitespace, parse_duration_text, parse_year};
use once_cell::sync::Lazy;
use regex::Regex;
use scraper::{Html, Selector};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;
use url::Url;

static SPOTIFY_ID_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?:track|album|playlist)[:/]([A-Za-z0-9]{22})").unwrap());
static EMBED_SRC_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"src="([^"]+open\.spotify\.com/embed/[^"]+)""#).unwrap());

const BLOCKED_MARKERS: &[&str] = &[
    "captcha",
    "recaptcha",
    "hcaptcha",
    "cf-turnstile",
    "verify you are human",
    "just a moment",
];

fn is_bot_gated(html: &str) -> bool {
    let sample = &html[..html.len().min(6000)].to_lowercase();
    BLOCKED_MARKERS.iter().any(|m| sample.contains(m))
}

#[derive(Clone)]
pub struct SpotifyResolver {
    client: reqwest::Client,
}

impl SpotifyResolver {
    pub fn new(timeout_secs: u64) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.max(8)))
            .build()
            .unwrap_or_default();
        Self { client }
    }

    pub async fn resolve_short_link(&self, url: &str) -> Option<String> {
        let resp = self.client.get(url).send().await.ok()?;
        let final_url = resp.url().to_string();
        if final_url.contains("open.spotify.com") {
            Some(final_url)
        } else {
            None
        }
    }

    async fn fetch_oembed(&self, canonical_url: &str) -> Option<Value> {
        let mut u = Url::parse("https://open.spotify.com/oembed").ok()?;
        u.query_pairs_mut().append_pair("url", canonical_url);
        let resp = self.client.get(u).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json().await.ok()
    }

    pub async fn resolve(
        &self,
        parsed: &ParsedInput,
        db: &Database,
        enable_public_fetch: bool,
        cache_ttl_hours: u64,
        force_refresh: bool,
        output_dir: &Path,
    ) -> CollectionMetadata {
        let cache_key = Database::build_cache_key(
            "spotify",
            rtype_str(&parsed.resource_type),
            parsed.resource_id.as_deref(),
            parsed.canonical_url.as_deref(),
        );

        // 1. Fresh cache
        if !force_refresh {
            if let Some(cached) = db.get_collection_cache(
                Some(&cache_key),
                parsed.resource_id.as_deref(),
                parsed.canonical_url.as_deref(),
                cache_ttl_hours,
            ) {
                if cached.freshness == MetadataFreshness::Cached && !cached.tracks.is_empty() {
                    return cached;
                }
            }
        }

        // 2. Public zero-credential resolution
        let mut public_col: Option<CollectionMetadata> = None;
        if enable_public_fetch {
            let col = self.resolve_public(parsed).await;
            if !col.tracks.is_empty() {
                let mut clean = col;
                for t in &mut clean.tracks {
                    if detect_is_likely_playlist_collage(t.artwork_url.as_deref()) {
                        t.artwork_url = None;
                        t.provenance.remove("artwork_url");
                    }
                }
                let _ = db.save_collection_cache(&cache_key, &clean);
                if clean.is_complete {
                    return clean;
                }
                public_col = Some(clean);
            } else {
                public_col = Some(col);
            }
        }

        // 3. Local recovery (cache -> sessions -> manifests / output folder legacy SpotDL JSON)
        let mut recovered = db.get_collection_cache(
            Some(&cache_key),
            parsed.resource_id.as_deref(),
            parsed.canonical_url.as_deref(),
            cache_ttl_hours,
        );
        if recovered.as_ref().is_none_or(|c| c.tracks.is_empty()) {
            if let Some(ref rid) = parsed.resource_id {
                recovered = db.find_cached_tracklist_in_sessions(rid);
            }
        }
        if recovered.as_ref().is_none_or(|c| c.tracks.is_empty()) {
            recovered = recover_from_local_folders(
                &[get_manifests_dir(), output_dir.to_path_buf()],
                parsed.resource_id.as_deref(),
                parsed.canonical_url.as_deref(),
            );
        }

        if let Some(mut rec) = recovered {
            let pub_len = public_col.as_ref().map(|p| p.tracks.len()).unwrap_or(0);
            if rec.tracks.len() > pub_len {
                if rec.artwork_url.is_none() {
                    rec.artwork_url = public_col.as_ref().and_then(|p| p.artwork_url.clone());
                }
                rec.resolver_notes.push(format!(
                    "Recovered {} track(s) from local cache/manifest.",
                    rec.tracks.len()
                ));
                return rec;
            }
        }

        public_col.unwrap_or_else(|| CollectionMetadata {
            name: format!(
                "Spotify {} ({})",
                rtype_str(&parsed.resource_type),
                parsed.resource_id.as_deref().unwrap_or("unknown")
            ),
            resource_type: parsed.resource_type.clone(),
            source_provider: "spotify".to_string(),
            source_id: parsed.resource_id.clone(),
            source_url: parsed.canonical_url.clone(),
            freshness: MetadataFreshness::Unavailable,
            resolver_notes: vec![
                "Public metadata fetch disabled and no cached/local tracklist found.".to_string(),
            ],
            ..Default::default()
        })
    }

    pub async fn resolve_public(&self, parsed: &ParsedInput) -> CollectionMetadata {
        let canonical = parsed.canonical_url.clone().unwrap_or_else(|| {
            format!(
                "https://open.spotify.com/{}/{}",
                rtype_str(&parsed.resource_type),
                parsed.resource_id.as_deref().unwrap_or("unknown")
            )
        });
        let mut col = CollectionMetadata {
            name: format!(
                "Spotify {} ({})",
                rtype_str(&parsed.resource_type),
                parsed.resource_id.as_deref().unwrap_or("unknown")
            ),
            resource_type: parsed.resource_type.clone(),
            source_provider: "spotify".to_string(),
            source_id: parsed.resource_id.clone(),
            source_url: Some(canonical.clone()),
            freshness: MetadataFreshness::Unavailable,
            is_complete: false,
            media_mode: DownloadMode::Audio,
            ..Default::default()
        };

        // Step 1: Official public oEmbed
        let oembed = self.fetch_oembed(&canonical).await;
        let mut embed_url = parsed.resource_id.as_ref().map(|rid| {
            format!(
                "https://open.spotify.com/embed/{}/{}",
                rtype_str(&parsed.resource_type),
                rid
            )
        });
        if let Some(ref oe) = oembed {
            col.provenance.push("spotify_oembed".to_string());
            if let Some(t) = oe.get("title").and_then(|v| v.as_str()) {
                col.name = t.trim().to_string();
            }
            if let Some(th) = oe.get("thumbnail_url").and_then(|v| v.as_str()) {
                col.artwork_url = Some(th.trim().to_string());
            }
            if let Some(html) = oe.get("html").and_then(|v| v.as_str()) {
                if let Some(cap) = EMBED_SRC_RE.captures(html) {
                    embed_url = Some(cap.get(1).unwrap().as_str().to_string());
                }
            }
        }

        // Step 2: Public embed iframe HTML (__NEXT_DATA__)
        if let Some(ref eu) = embed_url {
            if let Some(mut embed_col) = self
                .fetch_and_parse_embed(eu, parsed, &col.name, col.artwork_url.as_deref())
                .await
            {
                if embed_col.artwork_url.is_none() {
                    embed_col.artwork_url = col.artwork_url.clone();
                }
                if oembed.is_some() && !embed_col.provenance.contains(&"spotify_oembed".to_string())
                {
                    embed_col.provenance.insert(0, "spotify_oembed".to_string());
                }
                return embed_col;
            }
        }

        // Step 3: Public OG metadata fallback
        if let Ok(resp) = self.client.get(&canonical).send().await {
            let status = resp.status().as_u16();
            if matches!(status, 401 | 403 | 429) {
                col.resolver_notes.push(format!(
                    "Public Spotify page declined unauthenticated request (HTTP {status}); stopped without bypassing."
                ));
            } else if status == 200 {
                if let Ok(html) = resp.text().await {
                    if is_bot_gated(&html) {
                        col.resolver_notes.push(
                            "Public Spotify page presented a verification challenge; stopped without bypassing."
                                .to_string(),
                        );
                    } else if let Some(og_col) =
                        parse_public_og(&html, parsed, &col.name, col.artwork_url.as_deref())
                    {
                        return og_col;
                    }
                }
            }
        }

        if oembed.is_some() {
            col.freshness = MetadataFreshness::Partial;
            col.resolver_notes.push(
                "Only basic oEmbed metadata (title/thumbnail) was publicly exposed. Import a JSON/CSV/M3U export for the full tracklist."
                    .to_string(),
            );
        } else {
            col.freshness = MetadataFreshness::Unavailable;
            col.resolver_notes.push(
                "Public Spotify metadata could not be reached without credentials. Check connectivity or import a SpotDL JSON / CSV / M3U file."
                    .to_string(),
            );
        }
        col
    }

    async fn fetch_and_parse_embed(
        &self,
        embed_url: &str,
        parsed: &ParsedInput,
        fallback_name: &str,
        fallback_artwork: Option<&str>,
    ) -> Option<CollectionMetadata> {
        let resp = self.client.get(embed_url).send().await.ok()?;
        let status = resp.status().as_u16();
        if matches!(status, 401 | 403 | 429) || status != 200 {
            return None;
        }
        let html = resp.text().await.ok()?;
        if is_bot_gated(&html) {
            return None;
        }
        parse_spotify_embed_html(&html, parsed, fallback_name, fallback_artwork)
    }
}

pub fn parse_spotify_embed_html(
    html: &str,
    parsed: &ParsedInput,
    fallback_name: &str,
    fallback_artwork: Option<&str>,
) -> Option<CollectionMetadata> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse("script#__NEXT_DATA__").ok()?;
    let next_raw = doc.select(&sel).next()?.text().collect::<String>();
    let next_json: Value = serde_json::from_str(next_raw.trim()).ok()?;
    let entity = next_json
        .get("props")?
        .get("pageProps")?
        .get("state")?
        .get("data")?
        .get("entity")?;
    if !entity.is_object() {
        return None;
    }

    let col_type = match entity
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_lowercase()
        .as_str()
    {
        "track" => ResourceType::Track,
        "album" => ResourceType::Album,
        "playlist" => ResourceType::Playlist,
        "artist" => ResourceType::Artist,
        "episode" => ResourceType::Episode,
        "show" => ResourceType::Show,
        _ => parsed.resource_type.clone(),
    };
    let name = normalize_whitespace(
        entity
            .get("name")
            .or_else(|| entity.get("title"))
            .and_then(|v| v.as_str())
            .unwrap_or(fallback_name),
    );
    let artwork = pick_best_image(
        entity
            .get("coverArt")
            .or_else(|| entity.get("visualIdentity")),
    )
    .or_else(|| fallback_artwork.map(str::to_string));
    let description = entity
        .get("description")
        .and_then(|v| v.as_str())
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty());
    let owner = entity
        .get("subtitle")
        .and_then(|v| v.as_str())
        .or_else(|| {
            entity
                .get("owner")
                .and_then(|o| o.get("name"))
                .and_then(|v| v.as_str())
        })
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty());
    let rel_date = entity
        .get("releaseDate")
        .and_then(|rd| rd.get("isoString").or(Some(rd)))
        .and_then(|v| v.as_str())
        .map(|s| s.split('T').next().unwrap_or(s).to_string());
    let rel_year = parse_year(rel_date.as_deref());

    let mut tracks = Vec::new();
    let mut notes = Vec::new();
    let mut total_reported: Option<u32> = None;

    if col_type == ResourceType::Track {
        if let Some(t) = build_track_from_embed_item(
            entity,
            1,
            None,
            artwork.as_deref(),
            rel_date.as_deref(),
            Some(1),
        ) {
            tracks.push(t);
        }
        total_reported = Some(1);
    } else {
        if let Some(list) = entity.get("trackList").and_then(|v| v.as_array()) {
            for (idx, item) in list.iter().enumerate() {
                if let Some(t) = build_track_from_embed_item(
                    item,
                    (idx + 1) as u32,
                    if col_type == ResourceType::Album {
                        Some(name.as_str())
                    } else {
                        None
                    },
                    if col_type == ResourceType::Album {
                        artwork.as_deref()
                    } else {
                        None
                    },
                    if col_type == ResourceType::Album {
                        rel_date.as_deref()
                    } else {
                        None
                    },
                    None,
                ) {
                    tracks.push(t);
                }
            }
        }
        for key in ["totalTracks", "total_tracks", "trackCount", "total"] {
            if let Some(v) = entity.get(key).and_then(|v| v.as_u64()) {
                if v > 0 {
                    total_reported = Some(v as u32);
                    break;
                }
            }
        }
        if total_reported.is_none() {
            if let Some(v) = entity
                .get("tracks")
                .and_then(|t| t.get("total"))
                .and_then(|v| v.as_u64())
            {
                if v > 0 {
                    total_reported = Some(v as u32);
                }
            }
        }
        if col_type == ResourceType::Playlist
            && tracks.len() >= 100
            && total_reported.is_none_or(|t| t > tracks.len() as u32)
        {
            notes.push(format!(
                "Public embed returned {} preview tracks{}. Spotify public embeds cap at 100 tracks; import a JSON/CSV/M3U export for any remaining tracks.",
                tracks.len(),
                total_reported
                    .map(|t| format!(" out of {t} reported"))
                    .unwrap_or_default()
            ));
        }
        if let Some(tot) = total_reported {
            if (tracks.len() as u32) < tot {
                notes.push(format!(
                    "Partial resolution: retrieved {} of {tot} tracks; missing tracks were NOT fabricated.",
                    tracks.len()
                ));
            }
        }
    }

    let eff_total = total_reported.or_else(|| {
        (col_type == ResourceType::Album && !tracks.is_empty()).then_some(tracks.len() as u32)
    });
    if col_type == ResourceType::Album {
        for t in &mut tracks {
            if t.total_tracks.is_none() {
                t.total_tracks = eff_total;
            }
            if t.release_year.is_none() {
                t.release_year = rel_year;
            }
        }
    }

    let mut is_complete = (col_type == ResourceType::Track && tracks.len() == 1)
        || total_reported.is_some_and(|tot| tracks.len() as u32 >= tot)
        || (col_type == ResourceType::Album && total_reported.is_none() && !tracks.is_empty())
        || (col_type == ResourceType::Playlist
            && total_reported.is_none()
            && !tracks.is_empty()
            && tracks.len() < 100);
    if col_type == ResourceType::Playlist && total_reported.is_none() && tracks.len() >= 100 {
        is_complete = false;
    }

    Some(CollectionMetadata {
        name,
        description,
        owner,
        resource_type: col_type,
        source_provider: "spotify".to_string(),
        source_id: parsed.resource_id.clone(),
        source_url: parsed.canonical_url.clone(),
        artwork_url: artwork,
        total_reported: total_reported.or_else(|| is_complete.then_some(tracks.len() as u32)),
        tracks,
        freshness: if is_complete {
            MetadataFreshness::Current
        } else {
            MetadataFreshness::Partial
        },
        resolver_notes: notes,
        is_complete,
        provenance: vec!["spotify_public_embed".to_string()],
        media_mode: DownloadMode::Audio,
        ..Default::default()
    })
}

fn build_track_from_embed_item(
    item: &Value,
    pos: u32,
    album_name: Option<&str>,
    album_art: Option<&str>,
    rel_date: Option<&str>,
    total_tracks: Option<u32>,
) -> Option<TrackMetadata> {
    let title = normalize_whitespace(
        item.get("title")
            .or_else(|| item.get("name"))
            .and_then(|v| v.as_str())?,
    );
    if title.is_empty() {
        return None;
    }
    let mut artists = Vec::new();
    if let Some(arr) = item.get("artists").and_then(|v| v.as_array()) {
        for a in arr {
            if let Some(n) = a
                .get("name")
                .and_then(|v| v.as_str())
                .or_else(|| a.as_str())
            {
                let clean = normalize_whitespace(n);
                if !clean.is_empty() {
                    artists.push(clean);
                }
            }
        }
    }
    if artists.is_empty() {
        if let Some(sub) = item.get("subtitle").and_then(|v| v.as_str()) {
            artists = sub
                .replace('\u{00a0}', " ")
                .split(',')
                .map(normalize_whitespace)
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    let duration_seconds = item
        .get("duration")
        .and_then(|v| v.as_f64())
        .filter(|d| *d > 0.0)
        .map(|d| (d / 100.0).round() / 10.0);

    let sp_id = item
        .get("uri")
        .and_then(|v| v.as_str())
        .and_then(|u| {
            SPOTIFY_ID_RE
                .captures(u)
                .map(|c| c.get(1).unwrap().as_str().to_string())
        })
        .or_else(|| {
            item.get("id")
                .and_then(|v| v.as_str())
                .filter(|id| id.len() == 22)
                .map(str::to_string)
        });
    let mut source_ids = HashMap::new();
    let source_url = sp_id.as_ref().map(|id| {
        source_ids.insert("spotify".into(), id.clone());
        format!("https://open.spotify.com/track/{id}")
    });
    let art = pick_best_image(item.get("coverArt").or_else(|| item.get("visualIdentity")))
        .or_else(|| album_art.map(str::to_string));

    let primary = artists.first().cloned().unwrap_or_default();
    Some(TrackMetadata {
        title,
        primary_artist: primary.clone(),
        artists,
        album: album_name.map(str::to_string),
        album_artist: album_name.map(|_| primary),
        duration_seconds,
        track_number: album_name.map(|_| pos),
        total_tracks,
        release_date: rel_date.map(str::to_string),
        release_year: parse_year(rel_date),
        artwork_url: art,
        collection_position: Some(pos),
        source_ids,
        source_url,
        is_explicit: item.get("isExplicit").and_then(|v| v.as_bool()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    })
}

fn pick_best_image(obj: Option<&Value>) -> Option<String> {
    let o = obj?;
    let mut best: Option<(u64, String)> = None;
    for key in ["sources", "image"] {
        if let Some(arr) = o.get(key).and_then(|v| v.as_array()) {
            for c in arr {
                if let Some(url) = c.get("url").and_then(|v| v.as_str()) {
                    let w = c
                        .get("maxWidth")
                        .or_else(|| c.get("width"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    if best.as_ref().is_none_or(|(bw, _)| w >= *bw) {
                        best = Some((w, url.to_string()));
                    }
                }
            }
        }
    }
    best.map(|(_, u)| u)
}

fn parse_public_og(
    html: &str,
    parsed: &ParsedInput,
    fallback_name: &str,
    fallback_art: Option<&str>,
) -> Option<CollectionMetadata> {
    if parsed.resource_type != ResourceType::Track {
        return None;
    }
    let doc = Html::parse_document(html);
    let sel = Selector::parse("meta").ok()?;
    let mut meta = HashMap::new();
    for el in doc.select(&sel) {
        let key = el
            .value()
            .attr("property")
            .or_else(|| el.value().attr("name"))
            .map(|s| s.to_lowercase());
        let val = el.value().attr("content");
        if let (Some(k), Some(v)) = (key, val) {
            meta.insert(k, v.to_string());
        }
    }
    let title = normalize_whitespace(meta.get("og:title").map(String::as_str).unwrap_or(""));
    if title.is_empty() {
        return None;
    }
    let desc = meta.get("og:description").cloned().unwrap_or_default();
    let mut artists = Vec::new();
    let mut album = None;
    let mut year = None;
    if desc.contains('·') {
        let parts: Vec<String> = desc
            .split('·')
            .map(normalize_whitespace)
            .filter(|s| !s.is_empty())
            .collect();
        if let Some(a) = parts.first() {
            artists.push(a.clone());
        }
        if let Some(b) = parts.get(1) {
            if !["song", "single", "ep"].contains(&b.to_lowercase().as_str()) {
                album = Some(b.clone());
            }
        }
        for p in &parts {
            if let Some(y) = parse_year(Some(p)) {
                year = Some(y);
            }
        }
    }
    let dur = meta
        .get("music:duration")
        .and_then(|s| s.parse::<f64>().ok());
    let art = meta
        .get("og:image")
        .cloned()
        .or_else(|| fallback_art.map(str::to_string));
    let mut source_ids = HashMap::new();
    if let Some(ref id) = parsed.resource_id {
        source_ids.insert("spotify".into(), id.clone());
    }
    let primary = artists.first().cloned().unwrap_or_default();
    let complete = !primary.is_empty();
    Some(CollectionMetadata {
        name: if title.is_empty() {
            fallback_name.into()
        } else {
            title.clone()
        },
        resource_type: ResourceType::Track,
        source_provider: "spotify".into(),
        source_id: parsed.resource_id.clone(),
        source_url: parsed.canonical_url.clone(),
        artwork_url: art.clone(),
        total_reported: Some(1),
        tracks: vec![TrackMetadata {
            title,
            primary_artist: primary,
            artists,
            album,
            duration_seconds: dur,
            release_year: year,
            release_date: meta
                .get("music:release_date")
                .cloned()
                .or_else(|| year.map(|y| y.to_string())),
            artwork_url: art,
            collection_position: Some(1),
            source_ids,
            source_url: parsed.canonical_url.clone(),
            ..Default::default()
        }],
        freshness: if complete {
            MetadataFreshness::Current
        } else {
            MetadataFreshness::Partial
        },
        is_complete: complete,
        provenance: vec!["spotify_public_og".into()],
        ..Default::default()
    })
}

// ── Local Recovery & Imports (Manifest, SpotDL JSON, CSV, M3U/M3U8) ─────────
pub fn import_collection_file(path: &Path) -> Result<CollectionMetadata, String> {
    if !path.is_file() {
        return Err(format!("Metadata file not found: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "json" => import_json_collection(path),
        "csv" => import_csv_collection(path),
        "m3u" | "m3u8" => import_m3u_collection(path),
        _ => Err(format!("Unsupported metadata file format: .{ext}")),
    }
}

pub fn import_json_collection(path: &Path) -> Result<CollectionMetadata, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let val: Value =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported")
        .to_string();

    // 1. SessionManifest
    if val.get("collection").is_some() && val.get("session_id").is_some() {
        if let Ok(m) = serde_json::from_value::<SessionManifest>(val.clone()) {
            let mut c = m.collection;
            c.freshness = MetadataFreshness::Imported;
            c.resolver_notes
                .push(format!("Loaded from manifest: {}", stem));
            return Ok(c);
        }
    }
    // 2. CollectionMetadata JSON
    if val.get("tracks").is_some() && val.get("collection_id").is_some() {
        if let Ok(mut c) = serde_json::from_value::<CollectionMetadata>(val.clone()) {
            c.freshness = MetadataFreshness::Imported;
            c.resolver_notes
                .push(format!("Loaded from collection JSON: {}", stem));
            return Ok(c);
        }
    }
    // 3. Legacy SpotDL JSON or generic track array
    let mut name = stem.clone();
    let mut source_url = None;
    let mut source_id = None;
    let mut artwork_url = None;
    let (items, provider): (Vec<Value>, &str) = if let Some(arr) = val.as_array() {
        (arr.clone(), "legacy_spotdl")
    } else if let Some(obj) = val.as_object() {
        if let Some(n) = obj
            .get("name")
            .or_else(|| obj.get("title"))
            .or_else(|| obj.get("playlist_name"))
            .and_then(|v| v.as_str())
        {
            name = normalize_whitespace(n);
        }
        source_url = obj
            .get("url")
            .or_else(|| obj.get("source_url"))
            .or_else(|| obj.get("spotify_url"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        source_id = obj
            .get("id")
            .or_else(|| obj.get("source_id"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .or_else(|| extract_sp_id(source_url.as_deref()));
        artwork_url = obj
            .get("cover_url")
            .or_else(|| obj.get("artwork_url"))
            .and_then(|v| v.as_str())
            .map(str::to_string);
        if let Some(songs) = obj.get("songs").and_then(|v| v.as_array()) {
            (songs.clone(), "legacy_spotdl")
        } else if let Some(tracks) = obj.get("tracks").and_then(|v| v.as_array()) {
            (tracks.clone(), "local_json")
        } else {
            (vec![val], "local_json")
        }
    } else {
        return Err("JSON file does not contain a valid track list or object.".to_string());
    };

    let mut tracks = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if let Some(t) = parse_track_value(item, (i + 1) as u32) {
            if source_id.is_none() {
                if let Some(lu) = item.get("list_url").and_then(|v| v.as_str()) {
                    source_id = extract_sp_id(Some(lu));
                    source_url = Some(lu.to_string());
                }
            }
            if name == stem {
                if let Some(ln) = item.get("list_name").and_then(|v| v.as_str()) {
                    name = ln.to_string();
                }
            }
            tracks.push(t);
        }
    }

    Ok(CollectionMetadata {
        name,
        resource_type: if tracks.len() == 1 {
            ResourceType::Track
        } else {
            ResourceType::Playlist
        },
        source_provider: provider.into(),
        source_id,
        source_url,
        artwork_url,
        total_reported: Some(tracks.len() as u32),
        is_complete: !tracks.is_empty(),
        tracks,
        freshness: MetadataFreshness::Imported,
        provenance: vec![provider.into()],
        ..Default::default()
    })
}

pub fn import_csv_collection(path: &Path) -> Result<CollectionMetadata, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_path(path)
        .map_err(|e| format!("Failed to read CSV: {e}"))?;
    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| e.to_string())?
        .iter()
        .map(|h| h.trim().trim_start_matches('\u{feff}').to_lowercase())
        .collect();
    let mut tracks = Vec::new();
    for (idx, result) in rdr.records().enumerate() {
        let Ok(rec) = result else { continue };
        let get = |names: &[&str]| -> Option<String> {
            for n in names {
                if let Some(pos) = headers.iter().position(|h| h == *n) {
                    if let Some(v) = rec.get(pos).map(str::trim).filter(|s| !s.is_empty()) {
                        return Some(v.to_string());
                    }
                }
            }
            None
        };
        let Some(title) = get(&["track name", "title", "name", "song"]) else {
            continue;
        };
        let artists_raw = get(&["artist name(s)", "artists", "artist"]).unwrap_or_default();
        let artists: Vec<String> = artists_raw
            .split([',', ';'])
            .map(normalize_whitespace)
            .filter(|s| !s.is_empty())
            .collect();
        let duration_seconds = get(&["duration (ms)", "duration_ms"])
            .and_then(|s| s.parse::<f64>().ok())
            .map(|ms| (ms / 100.0).round() / 10.0)
            .or_else(|| {
                get(&["duration", "duration_seconds"]).and_then(|s| parse_duration_text(&s))
            });
        let sp_id = extract_sp_id(get(&["track uri", "spotify uri", "url"]).as_deref());
        let mut source_ids = HashMap::new();
        let source_url = sp_id.as_ref().map(|id| {
            source_ids.insert("spotify".into(), id.clone());
            format!("https://open.spotify.com/track/{id}")
        });
        let rel_date = get(&["release date", "album release date", "year"]);
        let rel_year = parse_year(rel_date.as_deref());
        tracks.push(TrackMetadata {
            title: normalize_whitespace(&title),
            primary_artist: artists.first().cloned().unwrap_or_default(),
            artists,
            album: get(&["album name", "album"]),
            album_artist: get(&["album artist name(s)", "album artist"]),
            duration_seconds,
            track_number: get(&["track number", "track"]).and_then(|s| s.parse().ok()),
            disc_number: get(&["disc number", "disc"]).and_then(|s| s.parse().ok()),
            release_date: rel_date,
            release_year: rel_year,
            genre: get(&["genres", "genre"]),
            isrc: get(&["isrc"]),
            record_label: get(&["record label", "label"]),
            artwork_url: get(&["album image url", "artwork url"]),
            collection_position: Some((idx + 1) as u32),
            source_ids,
            source_url,
            ..Default::default()
        });
    }
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("CSV Playlist")
        .to_string();
    Ok(CollectionMetadata {
        name,
        resource_type: ResourceType::Playlist,
        source_provider: "local_csv".into(),
        total_reported: Some(tracks.len() as u32),
        is_complete: !tracks.is_empty(),
        tracks,
        freshness: MetadataFreshness::Imported,
        provenance: vec!["local_csv".into()],
        ..Default::default()
    })
}

pub fn import_m3u_collection(path: &Path) -> Result<CollectionMetadata, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut tracks = Vec::new();
    let mut pending_title = String::new();
    let mut pending_artist = String::new();
    let mut pending_dur = None;
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        if let Some(rest) = s.strip_prefix("#EXTINF:") {
            let mut parts = rest.splitn(2, ',');
            if let Some(d) = parts.next().and_then(|v| v.trim().parse::<f64>().ok()) {
                pending_dur = (d > 0.0).then_some(d);
            }
            if let Some(label) = parts.next() {
                if let Some((a, t)) = label.split_once(" - ") {
                    pending_artist = normalize_whitespace(a);
                    pending_title = normalize_whitespace(t);
                } else {
                    pending_title = normalize_whitespace(label);
                }
            }
            continue;
        }
        if s.starts_with('#') {
            continue;
        }
        let mut title = if !pending_title.is_empty() {
            pending_title.clone()
        } else {
            Path::new(s)
                .file_stem()
                .and_then(|x| x.to_str())
                .unwrap_or(s)
                .to_string()
        };
        let mut artist = pending_artist.clone();
        if artist.is_empty() {
            if let Some((a, t)) = title.split_once(" - ") {
                artist = normalize_whitespace(a);
                title = normalize_whitespace(t);
            }
        }
        let src_url =
            (s.starts_with("http://") || s.starts_with("https://")).then_some(s.to_string());
        let artists = if artist.is_empty() {
            Vec::new()
        } else {
            vec![artist.clone()]
        };
        tracks.push(TrackMetadata {
            title,
            primary_artist: artist,
            artists,
            duration_seconds: pending_dur,
            collection_position: Some((tracks.len() + 1) as u32),
            source_url: src_url,
            ..Default::default()
        });
        pending_title.clear();
        pending_artist.clear();
        pending_dur = None;
    }
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("M3U Playlist")
        .to_string();
    Ok(CollectionMetadata {
        name,
        resource_type: ResourceType::Playlist,
        source_provider: "local_m3u".into(),
        total_reported: Some(tracks.len() as u32),
        is_complete: !tracks.is_empty(),
        tracks,
        freshness: MetadataFreshness::Imported,
        provenance: vec!["local_m3u".into()],
        ..Default::default()
    })
}

pub fn recover_from_local_folders(
    dirs: &[std::path::PathBuf],
    resource_id: Option<&str>,
    source_url: Option<&str>,
) -> Option<CollectionMetadata> {
    if resource_id.is_none() && source_url.is_none() {
        return None;
    }
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            {
                if let Ok(mut col) = import_json_collection(&p) {
                    if resource_id.is_some() && col.source_id.as_deref() == resource_id {
                        col.freshness = if col.is_complete {
                            MetadataFreshness::Cached
                        } else {
                            MetadataFreshness::Partial
                        };
                        col.resolver_notes.push(format!(
                            "Recovered matching collection from {}",
                            p.display()
                        ));
                        return Some(col);
                    }
                    if resource_id.is_none()
                        && source_url.is_some()
                        && col.source_url.as_deref().map(|s| s.trim_end_matches('/'))
                            == source_url.map(|s| s.trim_end_matches('/'))
                    {
                        col.freshness = if col.is_complete {
                            MetadataFreshness::Cached
                        } else {
                            MetadataFreshness::Partial
                        };
                        return Some(col);
                    }
                }
            }
        }
    }
    None
}

fn parse_track_value(v: &Value, pos: u32) -> Option<TrackMetadata> {
    let title = normalize_whitespace(
        v.get("title")
            .or_else(|| v.get("name"))
            .and_then(|x| x.as_str())?,
    );
    if title.is_empty() {
        return None;
    }
    let mut artists = Vec::new();
    if let Some(arr) = v.get("artists").and_then(|x| x.as_array()) {
        for a in arr {
            if let Some(s) = a
                .as_str()
                .or_else(|| a.get("name").and_then(|n| n.as_str()))
            {
                let c = normalize_whitespace(s);
                if !c.is_empty() {
                    artists.push(c);
                }
            }
        }
    } else if let Some(s) = v
        .get("artists")
        .or_else(|| v.get("artist"))
        .and_then(|x| x.as_str())
    {
        artists = s
            .split(',')
            .map(normalize_whitespace)
            .filter(|x| !x.is_empty())
            .collect();
    }
    let primary = v
        .get("primary_artist")
        .or_else(|| v.get("artist"))
        .and_then(|x| x.as_str())
        .map(normalize_whitespace)
        .filter(|s| !s.is_empty())
        .or_else(|| artists.first().cloned())
        .unwrap_or_default();
    let dur = v
        .get("duration_seconds")
        .or_else(|| v.get("duration"))
        .and_then(|x| {
            x.as_f64()
                .or_else(|| x.as_str().and_then(parse_duration_text))
        })
        .map(|d| if d > 10000.0 { d / 1000.0 } else { d });
    let mut source_ids = HashMap::new();
    if let Some(id) = v
        .get("song_id")
        .or_else(|| v.get("spotify_id"))
        .and_then(|x| x.as_str())
        .map(str::to_string)
        .or_else(|| extract_sp_id(v.get("url").and_then(|x| x.as_str())))
    {
        source_ids.insert("spotify".into(), id);
    }
    let rel_date = v
        .get("release_date")
        .or_else(|| v.get("date"))
        .and_then(|x| x.as_str())
        .map(str::to_string);
    let rel_year = v
        .get("release_year")
        .or_else(|| v.get("year"))
        .and_then(|x| x.as_i64())
        .map(|y| y as i32)
        .or_else(|| parse_year(rel_date.as_deref()));

    Some(TrackMetadata {
        title,
        primary_artist: primary.clone(),
        artists: if artists.is_empty() && !primary.is_empty() {
            vec![primary]
        } else {
            artists
        },
        album: v
            .get("album")
            .or_else(|| v.get("album_name"))
            .and_then(|x| x.as_str())
            .map(normalize_whitespace),
        album_artist: v
            .get("album_artist")
            .and_then(|x| x.as_str())
            .map(normalize_whitespace),
        duration_seconds: dur,
        track_number: v
            .get("track_number")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        total_tracks: v
            .get("total_tracks")
            .or_else(|| v.get("tracks_count"))
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        disc_number: v
            .get("disc_number")
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        total_discs: v
            .get("total_discs")
            .or_else(|| v.get("disc_count"))
            .and_then(|x| x.as_u64())
            .map(|n| n as u32),
        release_year: rel_year,
        release_date: rel_date,
        genre: v
            .get("genre")
            .and_then(|x| x.as_str())
            .map(str::to_string)
            .or_else(|| {
                v.get("genres")
                    .and_then(|x| x.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|g| g.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .filter(|s| !s.is_empty())
            }),
        isrc: v.get("isrc").and_then(|x| x.as_str()).map(str::to_string),
        composer: v
            .get("composer")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        publisher: v
            .get("publisher")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        record_label: v
            .get("record_label")
            .or_else(|| v.get("label"))
            .and_then(|x| x.as_str())
            .map(str::to_string),
        copyright: v
            .get("copyright")
            .or_else(|| v.get("copyright_text"))
            .and_then(|x| x.as_str())
            .map(str::to_string),
        artwork_url: v
            .get("artwork_url")
            .or_else(|| v.get("cover_url"))
            .and_then(|x| x.as_str())
            .map(str::to_string),
        collection_position: Some(pos),
        source_ids,
        source_url: v
            .get("source_url")
            .or_else(|| v.get("download_url"))
            .or_else(|| v.get("url"))
            .and_then(|x| x.as_str())
            .map(str::to_string),
        is_explicit: v.get("explicit").and_then(|x| x.as_bool()),
        ..Default::default()
    })
}

fn extract_sp_id(text: Option<&str>) -> Option<String> {
    SPOTIFY_ID_RE
        .captures(text?)
        .map(|c| c.get(1).unwrap().as_str().to_string())
}

fn rtype_str(rt: &ResourceType) -> &'static str {
    match rt {
        ResourceType::Track => "track",
        ResourceType::Album => "album",
        ResourceType::Playlist => "playlist",
        ResourceType::Artist => "artist",
        ResourceType::Episode => "episode",
        ResourceType::Show => "show",
        _ => "track",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::url_parser::parse_input;

    #[test]
    fn parses_embed_html_and_marks_100_track_playlist_partial() {
        let mut list = Vec::new();
        for i in 1..=100 {
            list.push(serde_json::json!({
                "title": format!("Track {i}"),
                "subtitle": "Artist X",
                "duration": 200000,
                "uri": format!("spotify:track:{:022}", i)
            }));
        }
        let next_data = serde_json::json!({
            "props": {"pageProps": {"state": {"data": {"entity": {
                "type": "playlist",
                "name": "Big Playlist",
                "trackList": list
            }}}}}
        });
        let html = format!(
            r#"<html><script id="__NEXT_DATA__" type="application/json">{next_data}</script></html>"#
        );
        let parsed = parse_input(
            "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
            DownloadMode::Audio,
        );
        let col = parse_spotify_embed_html(&html, &parsed, "Fallback", None).unwrap();
        assert_eq!(col.tracks.len(), 100);
        assert!(!col.is_complete);
        assert_eq!(col.freshness, MetadataFreshness::Partial);
        assert!(!col.resolver_notes.is_empty());
    }

    #[test]
    fn imports_spotdl_csv_and_m3u() {
        let tmp = tempfile::tempdir().unwrap();
        let json_p = tmp.path().join("legacy.json");
        std::fs::write(&json_p, r#"[{"name":"Midnight","artists":["Crywolf"],"album_name":"Cataclasm","duration":210}]"#).unwrap();
        let col_j = import_collection_file(&json_p).unwrap();
        assert_eq!(col_j.tracks.len(), 1);
        assert_eq!(col_j.tracks[0].album.as_deref(), Some("Cataclasm"));

        let csv_p = tmp.path().join("export.csv");
        std::fs::write(
            &csv_p,
            "Track Name,Artist Name(s),Album Name,Duration (ms)\nAngels,Crywolf,Cataclasm,240000\n",
        )
        .unwrap();
        let col_c = import_collection_file(&csv_p).unwrap();
        assert_eq!(col_c.tracks.len(), 1);
        assert_eq!(col_c.tracks[0].duration_seconds, Some(240.0));

        let m3u_p = tmp.path().join("list.m3u8");
        std::fs::write(
            &m3u_p,
            "#EXTM3U\n#EXTINF:195,Crywolf - Rising\nhttps://example.org/rising.mp3\n",
        )
        .unwrap();
        let col_m = import_collection_file(&m3u_p).unwrap();
        assert_eq!(col_m.tracks.len(), 1);
        assert_eq!(col_m.tracks[0].title, "Rising");
    }
}
