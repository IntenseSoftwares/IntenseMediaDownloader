//! Zero-credential metadata enrichment via MusicBrainz WS/2 (1 req/sec), Cover Art Archive, and iTunes Search.

use crate::constants::{MUSICBRAINZ_MIN_INTERVAL_MS, USER_AGENT};
use crate::models::TrackMetadata;
use crate::text::{normalize_whitespace, parse_year, token_similarity};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use url::Url;

#[derive(Clone)]
pub struct MetadataEnrichers {
    client: reqwest::Client,
    mb_last: Arc<Mutex<Option<Instant>>>,
    pub enable_musicbrainz: bool,
    pub enable_caa: bool,
    pub enable_itunes: bool,
}

impl MetadataEnrichers {
    pub fn new(
        timeout_secs: u64,
        enable_musicbrainz: bool,
        enable_caa: bool,
        enable_itunes: bool,
    ) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(timeout_secs.max(5)))
            .build()
            .unwrap_or_default();
        Self {
            client,
            mb_last: Arc::new(Mutex::new(None)),
            enable_musicbrainz,
            enable_caa,
            enable_itunes,
        }
    }

    async fn mb_throttle(&self) {
        let mut last = self.mb_last.lock().await;
        if let Some(t) = *last {
            let elapsed = t.elapsed();
            let min = Duration::from_millis(MUSICBRAINZ_MIN_INTERVAL_MS);
            if elapsed < min {
                tokio::time::sleep(min - elapsed).await;
            }
        }
        *last = Some(Instant::now());
    }

    async fn mb_get_json(&self, url: &str) -> Option<serde_json::Value> {
        self.mb_throttle().await;
        let resp = self
            .client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.json().await.ok()
    }

    pub async fn enrich_track(&self, track: &mut TrackMetadata) -> bool {
        if track.title.trim().is_empty() {
            return false;
        }
        let mut changed = false;
        if self.enable_musicbrainz && self.enrich_musicbrainz(track).await {
            changed = true;
        }
        if self.enable_itunes {
            let needs_more = track.album.is_none()
                || track.genre.is_none()
                || track.release_date.is_none()
                || track.artwork_url.is_none()
                || track.total_tracks.is_none();
            if needs_more && self.enrich_itunes(track, true).await {
                changed = true;
            }
        }
        changed
    }

    async fn enrich_musicbrainz(&self, track: &mut TrackMetadata) -> bool {
        let mut recording: Option<serde_json::Value> = None;
        if let Some(ref isrc) = track.isrc {
            let mut u = Url::parse(&format!(
                "https://musicbrainz.org/ws/2/isrc/{}",
                isrc.trim()
            ))
            .ok();
            if let Some(ref mut url) = u {
                url.query_pairs_mut()
                    .append_pair("inc", "artist-credits+releases+isrcs+tags")
                    .append_pair("fmt", "json");
                if let Some(data) = self.mb_get_json(url.as_str()).await {
                    recording = data
                        .get("recordings")
                        .and_then(|r| r.as_array())
                        .and_then(|a| a.first())
                        .cloned();
                }
            }
        }

        if recording.is_none() {
            let artist = track.effective_primary_artist();
            let lucene = if artist != "Unknown Artist" {
                format!("recording:\"{}\" AND artist:\"{}\"", track.title, artist)
            } else {
                format!("recording:\"{}\"", track.title)
            };
            if let Ok(mut url) = Url::parse("https://musicbrainz.org/ws/2/recording") {
                url.query_pairs_mut()
                    .append_pair("query", &lucene)
                    .append_pair("limit", "5")
                    .append_pair("fmt", "json");
                if let Some(data) = self.mb_get_json(url.as_str()).await {
                    if let Some(arr) = data.get("recordings").and_then(|r| r.as_array()) {
                        recording = pick_best_mb_recording(track, arr);
                    }
                }
            }
        }

        let Some(rec) = recording else { return false };
        let mut changed = false;
        if let Some(id) = rec.get("id").and_then(|v| v.as_str()) {
            track
                .source_ids
                .entry("musicbrainz_recording".into())
                .or_insert_with(|| id.to_string());
        }
        if track.isrc.is_none() {
            if let Some(isrc) = rec
                .get("isrcs")
                .and_then(|v| v.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
            {
                changed |=
                    track.set_str_field("isrc", Some(isrc.to_string()), "musicbrainz", false);
            }
        }
        if track.duration_seconds.is_none() {
            if let Some(ms) = rec.get("length").and_then(|v| v.as_f64()) {
                if ms > 0.0 {
                    track.duration_seconds = Some((ms / 100.0).round() / 10.0);
                    changed = true;
                }
            }
        }
        if track.genre.is_none() {
            if let Some(tags) = rec.get("tags").and_then(|v| v.as_array()) {
                let best = tags
                    .iter()
                    .max_by_key(|t| t.get("count").and_then(|c| c.as_i64()).unwrap_or(0));
                if let Some(name) = best
                    .and_then(|t| t.get("name"))
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                {
                    let titled = title_case(name);
                    changed |= track.set_str_field("genre", Some(titled), "musicbrainz", false);
                }
            }
        }

        if let Some(releases) = rec.get("releases").and_then(|v| v.as_array()) {
            if let Some(rel) = releases
                .iter()
                .find(|r| {
                    r.get("status")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| s.eq_ignore_ascii_case("official"))
                })
                .or_else(|| releases.first())
            {
                if let Some(title) = rel.get("title").and_then(|v| v.as_str()) {
                    changed |= track.set_str_field(
                        "album",
                        Some(normalize_whitespace(title)),
                        "musicbrainz",
                        false,
                    );
                }
                if let Some(date) = rel.get("date").and_then(|v| v.as_str()) {
                    changed |= track.set_str_field(
                        "release_date",
                        Some(date.to_string()),
                        "musicbrainz",
                        false,
                    );
                    if track.release_year.is_none() {
                        track.release_year = parse_year(Some(date));
                    }
                }
                if let Some(rel_id) = rel.get("id").and_then(|v| v.as_str()) {
                    track
                        .source_ids
                        .entry("musicbrainz_release".into())
                        .or_insert_with(|| rel_id.to_string());
                    if self.enable_caa
                        && (track.record_label.is_none()
                            || track.artwork_url.is_none()
                            || track.total_tracks.is_none())
                    {
                        let detail_url = format!(
                            "https://musicbrainz.org/ws/2/release/{rel_id}?inc=labels+artist-credits+recordings&fmt=json"
                        );
                        if let Some(detail) = self.mb_get_json(&detail_url).await {
                            if let Some(lbl) = detail
                                .get("label-info")
                                .and_then(|v| v.as_array())
                                .and_then(|a| a.first())
                                .and_then(|li| li.get("label"))
                                .and_then(|l| l.get("name"))
                                .and_then(|v| v.as_str())
                            {
                                changed |= track.set_str_field(
                                    "record_label",
                                    Some(lbl.to_string()),
                                    "musicbrainz",
                                    false,
                                );
                                track.set_str_field(
                                    "publisher",
                                    Some(lbl.to_string()),
                                    "musicbrainz",
                                    false,
                                );
                            }
                            if let Some(aa) = detail
                                .get("artist-credit")
                                .and_then(|v| v.as_array())
                                .and_then(|a| a.first())
                                .and_then(|c| {
                                    c.get("name")
                                        .or_else(|| c.get("artist").and_then(|a| a.get("name")))
                                })
                                .and_then(|v| v.as_str())
                            {
                                track.set_str_field(
                                    "album_artist",
                                    Some(aa.to_string()),
                                    "musicbrainz",
                                    false,
                                );
                            }
                            if track.artwork_url.is_none()
                                && detail
                                    .get("cover-art-archive")
                                    .and_then(|c| c.get("front"))
                                    .and_then(|v| v.as_bool())
                                    .unwrap_or(false)
                            {
                                let caa_url = format!(
                                    "https://coverartarchive.org/release/{rel_id}/front-1200"
                                );
                                changed |= track.set_str_field(
                                    "artwork_url",
                                    Some(caa_url),
                                    "cover_art_archive",
                                    false,
                                );
                            }
                        }
                    }
                }
            }
        }
        changed
    }

    async fn enrich_itunes(&self, track: &mut TrackMetadata, replace_low_res: bool) -> bool {
        let term = format!("{} {}", track.effective_primary_artist(), track.title);
        let Ok(mut url) = Url::parse("https://itunes.apple.com/search") else {
            return false;
        };
        url.query_pairs_mut()
            .append_pair("term", term.trim())
            .append_pair("entity", "song")
            .append_pair("limit", "5");

        let Ok(resp) = self.client.get(url).send().await else {
            return false;
        };
        if !resp.status().is_success() {
            return false;
        }
        let Ok(json) = resp.json::<serde_json::Value>().await else {
            return false;
        };
        let Some(results) = json.get("results").and_then(|v| v.as_array()) else {
            return false;
        };
        let Some(best) = pick_best_itunes(track, results) else {
            return false;
        };

        let mut changed = false;
        if let Some(id) = best.get("trackId").and_then(|v| v.as_i64()) {
            track
                .source_ids
                .entry("itunes".into())
                .or_insert_with(|| id.to_string());
        }
        if let Some(col) = best.get("collectionName").and_then(|v| v.as_str()) {
            changed |=
                track.set_str_field("album", Some(normalize_whitespace(col)), "itunes", false);
        }
        if let Some(aa) = best.get("artistName").and_then(|v| v.as_str()) {
            track.set_str_field(
                "album_artist",
                Some(normalize_whitespace(aa)),
                "itunes",
                false,
            );
        }
        if let Some(g) = best.get("primaryGenreName").and_then(|v| v.as_str()) {
            changed |= track.set_str_field("genre", Some(normalize_whitespace(g)), "itunes", false);
        }
        if let Some(rd) = best.get("releaseDate").and_then(|v| v.as_str()) {
            let date_only = rd.split('T').next().unwrap_or(rd).to_string();
            changed |=
                track.set_str_field("release_date", Some(date_only.clone()), "itunes", false);
            if track.release_year.is_none() {
                track.release_year = parse_year(Some(&date_only));
            }
        }
        if track.track_number.is_none() {
            track.track_number = best
                .get("trackNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
        }
        if track.total_tracks.is_none() {
            track.total_tracks = best
                .get("trackCount")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
        }
        if track.disc_number.is_none() {
            track.disc_number = best
                .get("discNumber")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
        }
        if track.total_discs.is_none() {
            track.total_discs = best
                .get("discCount")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
        }
        if track.duration_seconds.is_none() {
            if let Some(ms) = best.get("trackTimeMillis").and_then(|v| v.as_f64()) {
                track.duration_seconds = Some((ms / 100.0).round() / 10.0);
            }
        }
        if let Some(art) = best.get("artworkUrl100").and_then(|v| v.as_str()) {
            let hi_res = art.replace("100x100bb", "1200x1200bb");
            let current = track.artwork_url.as_deref().unwrap_or("");
            if current.is_empty()
                || (replace_low_res
                    && (current.contains("ab67706c")
                        || current.contains("ab67616d00004851")
                        || current.contains("300x300")))
            {
                changed |= track.set_str_field("artwork_url", Some(hi_res), "itunes", true);
            }
        }
        changed
    }
}

fn pick_best_mb_recording(
    track: &TrackMetadata,
    arr: &[serde_json::Value],
) -> Option<serde_json::Value> {
    let artist = track.effective_primary_artist();
    let mut best: Option<(f64, serde_json::Value)> = None;
    for rec in arr {
        let title_sim = token_similarity(
            &track.title,
            rec.get("title").and_then(|v| v.as_str()).unwrap_or(""),
        );
        let artist_sim = rec
            .get("artist-credit")
            .and_then(|v| v.as_array())
            .map(|cs| {
                cs.iter()
                    .filter_map(|c| {
                        c.get("artist")
                            .and_then(|a| a.get("name"))
                            .and_then(|v| v.as_str())
                    })
                    .map(|an| token_similarity(&artist, an))
                    .fold(0.0_f64, f64::max)
            })
            .unwrap_or(0.0);
        let dur_score = match (
            track.duration_seconds,
            rec.get("length").and_then(|v| v.as_f64()),
        ) {
            (Some(td), Some(ms)) => {
                let diff = (td - ms / 1000.0).abs();
                if diff <= 3.0 {
                    1.0
                } else if diff <= 8.0 {
                    0.7
                } else {
                    0.1
                }
            }
            _ => 0.5,
        };
        let score = 0.45 * title_sim + 0.35 * artist_sim + 0.20 * dur_score;
        if score >= 0.72 && best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, rec.clone()));
        }
    }
    best.map(|(_, v)| v)
}

fn pick_best_itunes(track: &TrackMetadata, arr: &[serde_json::Value]) -> Option<serde_json::Value> {
    let artist = track.effective_primary_artist();
    let mut best: Option<(f64, serde_json::Value)> = None;
    for item in arr {
        let title_sim = token_similarity(
            &track.title,
            item.get("trackName").and_then(|v| v.as_str()).unwrap_or(""),
        );
        let artist_sim = token_similarity(
            &artist,
            item.get("artistName")
                .and_then(|v| v.as_str())
                .unwrap_or(""),
        );
        let dur_score = match (
            track.duration_seconds,
            item.get("trackTimeMillis").and_then(|v| v.as_f64()),
        ) {
            (Some(td), Some(ms)) => {
                let diff = (td - ms / 1000.0).abs();
                if diff <= 3.0 {
                    1.0
                } else if diff <= 8.0 {
                    0.7
                } else {
                    0.1
                }
            }
            _ => 0.5,
        };
        let score = 0.45 * title_sim + 0.35 * artist_sim + 0.20 * dur_score;
        if score >= 0.72 && best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, item.clone()));
        }
    }
    best.map(|(_, v)| v)
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
