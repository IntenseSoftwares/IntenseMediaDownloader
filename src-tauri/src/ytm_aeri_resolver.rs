//! Independent Aeri-equivalent YouTube Music song discovery and matching resolver.
//!
//! Clean-room Rust implementation of the exact song-discovery workflow and matching
//! invariants specified for Intense Media Downloader (no source code copied from Aeri,
//! which is GPL-3.0-only):
//!
//! 1. Prepare a working copy of the source video metadata (remove video-specific markers
//!    and IMD's anchored trailing collection-position annotations such as `INDEX : 12/14`,
//!    while preserving real recording qualifiers such as `[Piano]`, `(Acoustic)`, `(Remix)`,
//!    `(Live)`, and repeated artist prefixes only when they match the identified artist).
//! 2. Build a search query with the cleaned song title followed by the first credited artist.
//! 3. Query YouTube Music's dedicated Songs filter (`EgWKAQIIAWoQEAMQBBAJEAoQBRAREBAQFQ%3D%3D`)
//!    anonymously in English (`hl = "en"`, preserving country context).
//! 4. Preserve YouTube Music's returned order and inspect the first five results.
//! 5. Select the first candidate satisfying the `same_song` predicate rules:
//!    - Candidate is a genuine song (not an explicit video upload or incomplete row).
//!    - Normalized base titles (outside brackets) are identical and non-empty.
//!    - Recording-variant token sets match across the full title.
//!    - Unmatched bracketed qualifiers are limited to harmless credits/origin/remaster/year tags.
//!    - Artist identity matches by YouTube Music artist page ID when both exist, or by exact
//!      normalized artist name across compound credit separators, requiring every source artist
//!      to be credited and preventing featured-only primary artist collisions.
//!    - Duration satisfies the asymmetric tolerance `s + max(30, v / 5) >= v && s <= v * 2`
//!      with both durations present and valid.
//! 6. Do not allow weighted confidence scores to reject or reorder a valid `same_song` match.
//! 7. Additionally supports the Android VR `album_queue` song-list substitution safeguard for
//!    genuine `OLAK*` album playlists when track counts align exactly and titles agree.

use crate::artwork::{is_ordinary_video_thumbnail_url, upgrade_ytm_square_artwork_url};
use crate::matcher::CandidateMatcher;
use crate::models::{
    ArtistCredit, CatalogueValidationDiagnostics, MatchCandidate, MatchDecision, MusicMediaClass,
    StageStatus, TrackJob, TrackMetadata,
};
use crate::text::{
    clean_topic_author, has_collection_position_suffix, normalize_whitespace,
    strip_collection_position_suffixes,
};
use crate::url_parser::{as_music_track_url, extract_video_id_from_url, is_valid_video_id};
use crate::ytm_scraper::{classify_music_media, YouTubeMusicScraper};
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::Value;

/// Maximum number of leading Songs-filter results evaluated for automatic selection.
pub const AERI_FIRST_PAGE_CANDIDATE_LIMIT: usize = 5;

/// Strict duration tolerance (in seconds) required for the narrow direct-YouTube canonical
/// `Original Mix` ↔ unqualified catalogue title equivalence rule.
pub const ORIGINAL_MIX_CANONICAL_DURATION_TOLERANCE_SECS: f64 = 5.0;

/// Android VR client identifier expected in verified album queue titles.
const ALBUM_QUEUE_TITLE_PREFIX: &str = "Album";

/// Words that represent purely video/upload markings inside bracketed title segments.
const VIDEO_ONLY_BRACKET_WORDS: &[&str] = &[
    "official",
    "video",
    "music",
    "lyric",
    "lyrics",
    "lyrical",
    "audio",
    "visualizer",
    "visualiser",
    "hd",
    "4k",
    "hq",
    "mv",
    "clip",
    "videoclip",
    "officiel",
    "full",
    "song",
    "with",
];

/// Trailing unbracketed phrases denoting video/upload metadata rather than musical identity.
const TRAILING_VIDEO_PHRASES: &[&str] = &[
    "official music video",
    "official lyric video",
    "official video",
    "official audio",
    "official visualizer",
    "music video",
    "lyric video",
    "lyrical video",
    "video song",
    "full video",
];

/// Exact set of recording-variant tokens differentiating alternate recordings/cuts.
/// Note: `[Piano]` is intentionally NOT in this list; it is enforced strictly by
/// `qualifiers_agree()` so `[Piano]` matches `(piano)` while rejecting unadorned titles.
const RECORDING_VARIANT_TOKENS: &[&str] = &[
    "live",
    "acoustic",
    "remix",
    "remixed",
    "cover",
    "instrumental",
    "karaoke",
    "sped",
    "slowed",
    "reverb",
    "nightcore",
    "8d",
    "demo",
    "unplugged",
    "orchestral",
    "extended",
    "version",
    "mashup",
    "rehearsal",
    "edit",
    "mix",
    "rework",
    "bootleg",
];

/// Guest/origin prefix words permitted in unmatched bracketed qualifiers.
const HARMLESS_QUALIFIER_PREFIXES: &[&str] = &[
    "feat",
    "ft",
    "featuring",
    "with",
    "from",
    "avec",
    "con",
    "mit",
    "com",
];

/// Separators recognized inside unlinked compound artist credits.
const ARTIST_CREDIT_SEPARATORS: &[&str] = &[
    " | ", " & ", ", ", " x ", " × ", " feat. ", " ft. ", " and ", " with ",
];

static DASH_PREFIX_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+[-–—]\s+").unwrap());
static FEAT_SEGMENT_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)(?:feat\.?|ft\.?|featuring)\s+(.+)").unwrap());

/// Prepared source-video metadata used to query and evaluate Songs-filter results
/// without altering the original saved track metadata.
#[derive(Debug, Clone)]
pub struct AeriPreparedSource {
    pub original_title: String,
    pub collection_suffix_stripped: bool,
    pub variant_source_title: String,
    pub cleaned_title: String,
    pub base_title: String,
    pub variants: Vec<String>,
    pub artist_credits: Vec<ArtistCredit>,
    pub duration_seconds: Option<f64>,
    pub collection_position: Option<u32>,
    pub track_number: Option<u32>,
    pub query: String,
}

/// Concise structured diagnostic log line produced during resolution.
#[derive(Debug, Clone)]
pub struct AeriLogEntry {
    pub is_warning: bool,
    pub summary: String,
    pub detail: String,
}

/// Result of applying the `same_song` predicate set to a single Songs-filter candidate.
#[derive(Debug, Clone)]
pub struct AeriPredicateOutcome {
    pub passed: bool,
    pub summary_label: String,
    pub rejection_reason: Option<String>,
    pub diagnostics: CatalogueValidationDiagnostics,
}

/// Complete outcome of running Aeri-style song discovery for a source YouTube entry.
#[derive(Debug, Clone)]
pub struct AeriResolutionOutcome {
    pub prepared: Option<AeriPreparedSource>,
    pub search_language: &'static str,
    pub total_parsed: usize,
    pub candidates: Vec<MatchCandidate>,
    pub selected: Option<MatchCandidate>,
    pub selected_rank: Option<usize>,
    pub failure_reason: Option<String>,
    pub logs: Vec<AeriLogEntry>,
}

/// A single album track parsed from the Android VR InnerTube `next` queue.
#[derive(Debug, Clone, PartialEq)]
pub struct AlbumQueueSong {
    pub id: String,
    pub title: String,
    pub duration_seconds: Option<f64>,
}

/// Lowercase alphanumeric words with punctuation dropped and whitespace collapsed
/// (so `"Don't"` ≡ `"Dont"`, `"Marvel83’"` ≡ `"Marvel83'"`, `"Piano"` ≡ `"piano"`).
pub fn normalize_words(input: &str) -> String {
    let kept: String = input
        .to_lowercase()
        .chars()
        .filter(|ch| ch.is_alphanumeric() || ch.is_whitespace())
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Strip IMD's anchored trailing collection-position annotations (`INDEX : 12/14`,
/// `TRACK 12 OF 14`, trailing `#12`) plus purely video-specific markings (`(Official Video)`,
/// `[4K]`, `| Lyric Video`, trailing `Official Audio`), while preserving meaningful recording
/// qualifiers such as `[Piano]`, `(Acoustic)`, `(Remix Official Video)`, and `(2022 Remaster)`.
pub fn clean_video_title_markers(raw_title: &str) -> String {
    let without_suffix = strip_collection_position_suffixes(raw_title);
    let working_source = if without_suffix.is_empty() {
        raw_title.trim().to_string()
    } else {
        without_suffix
    };

    let head = working_source
        .split(" | ")
        .next()
        .unwrap_or(&working_source);

    // Inspect bracketed groups; drop a group only when every word inside is video-only noise.
    let mut rebuilt = String::with_capacity(head.len());
    let mut rest = head;
    while let Some(open_idx) = rest.find(['(', '[']) {
        let open_ch = rest[open_idx..].chars().next().unwrap_or('(');
        let close_ch = if open_ch == '(' { ')' } else { ']' };
        let after_open = &rest[open_idx + open_ch.len_utf8()..];
        let Some(rel_close) = find_matching_close(after_open, open_ch, close_ch) else {
            break;
        };
        let inner = &after_open[..rel_close];
        let inner_words = normalize_words(inner);
        let only_video_noise = !inner_words.is_empty()
            && inner_words
                .split(' ')
                .all(|w| VIDEO_ONLY_BRACKET_WORDS.contains(&w));

        rebuilt.push_str(&rest[..open_idx]);
        if !only_video_noise {
            rebuilt.push(open_ch);
            rebuilt.push_str(inner);
            rebuilt.push(close_ch);
        }
        rest = &after_open[rel_close + close_ch.len_utf8()..];
    }
    rebuilt.push_str(rest);

    let mut current = normalize_whitespace(&rebuilt);

    // Remove trailing unbracketed video phrases only when meaningful text remains.
    loop {
        let lowered = current.to_ascii_lowercase();
        let matched = TRAILING_VIDEO_PHRASES.iter().find(|phrase| {
            if lowered.len() < phrase.len() || !lowered.ends_with(**phrase) {
                return false;
            }
            let cut = lowered.len() - phrase.len();
            if cut == 0 {
                return false;
            }
            current
                .as_bytes()
                .get(cut.wrapping_sub(1))
                .is_none_or(|b| !b.is_ascii_alphanumeric())
        });
        let Some(phrase) = matched else {
            break;
        };
        let cut = current.len() - phrase.len();
        if !current.is_char_boundary(cut) {
            break;
        }
        let trimmed = current[..cut]
            .trim_end_matches(|c: char| c.is_whitespace() || "-–—|:\"'".contains(c))
            .to_string();
        if trimmed.is_empty() {
            break;
        }
        current = trimmed;
    }

    // Re-strip anchored collection-position suffixes in case a trailing video tag sat after one.
    let final_title = strip_collection_position_suffixes(&current);
    if final_title.is_empty() {
        normalize_whitespace(&working_source)
    } else {
        final_title
    }
}

fn find_matching_close(slice: &str, open_ch: char, close_ch: char) -> Option<usize> {
    let mut depth = 1u32;
    for (idx, ch) in slice.char_indices() {
        if ch == open_ch {
            depth += 1;
        } else if ch == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(idx);
            }
        }
    }
    None
}

/// Split a compound credit string by recognized artist separators without mutating
/// whitespace inside individual artist names.
fn split_credit_segments(raw: &str) -> Vec<&str> {
    let mut parts = vec![raw];
    for sep in ARTIST_CREDIT_SEPARATORS {
        parts = parts.into_iter().flat_map(|p| p.split(sep)).collect();
    }
    parts
        .into_iter()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Check whether `lead` matches credited artists either as a single exact artist name
/// (preserving bands like `"Simon & Garfunkel"`) or as a compound list where EVERY
/// separated segment matches an exact normalized credited artist name.
fn lead_matches_artist_list(lead: &str, artists: &[ArtistCredit]) -> bool {
    let lead_norm = normalize_words(lead);
    if lead_norm.is_empty() || artists.is_empty() {
        return false;
    }
    if artists.iter().any(|a| normalize_words(&a.name) == lead_norm) {
        return true;
    }
    let parts = split_credit_segments(lead);
    if parts.len() < 2 {
        return false;
    }
    parts.into_iter().all(|part| {
        let p_norm = normalize_words(part);
        !p_norm.is_empty() && artists.iter().any(|a| normalize_words(&a.name) == p_norm)
    })
}

/// Remove one or more redundant leading `"Artist - "` prefixes (including compound credited
/// artist prefixes such as `"OVERWERK, Pilotpriest - Parallel"`) ONLY when every artist in
/// the prefix exactly matches (after word normalization) an identified credited artist.
pub fn strip_matching_artist_prefix(title: &str, artists: &[ArtistCredit]) -> String {
    if artists.is_empty() {
        return title.trim().to_string();
    }
    let mut current = title.trim().to_string();
    for _ in 0..4 {
        let Some(m) = DASH_PREFIX_RE.find(&current) else {
            break;
        };
        let lead = current[..m.start()].trim();
        let tail = current[m.end()..].trim();
        if lead.is_empty() || tail.is_empty() {
            break;
        }
        if lead_matches_artist_list(lead, artists) {
            current = tail.to_string();
        } else {
            break;
        }
    }
    current
}

/// Remove all balanced `(...)` and `[...]` segments and return normalized base title words.
pub fn extract_base_title(title: &str) -> String {
    let mut outside = String::with_capacity(title.len());
    let mut depth = 0u32;
    for ch in title.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => outside.push(ch),
            _ => {}
        }
    }
    normalize_words(&outside)
}

/// Extract sorted, deduplicated recording-variant tokens from the full title text.
pub fn extract_recording_variants(title: &str) -> Vec<String> {
    let mut found: Vec<String> = normalize_words(title)
        .split(' ')
        .filter(|w| RECORDING_VARIANT_TOKENS.contains(w))
        .map(str::to_string)
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Extract normalized text of each top-level `(...)` or `[...]` segment.
pub fn extract_bracket_qualifiers(title: &str) -> Vec<String> {
    let mut list = Vec::new();
    let mut depth = 0u32;
    let mut buf = String::new();
    for ch in title.chars() {
        match ch {
            '(' | '[' => {
                if depth == 0 {
                    buf.clear();
                }
                depth += 1;
            }
            ')' | ']' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let norm = normalize_words(&buf);
                    if !norm.is_empty() {
                        list.push(norm);
                    }
                }
            }
            _ if depth > 0 => buf.push(ch),
            _ => {}
        }
    }
    list
}

fn is_harmless_unmatched_qualifier(norm_q: &str) -> bool {
    let tokens: Vec<&str> = norm_q.split(' ').filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return true;
    }
    HARMLESS_QUALIFIER_PREFIXES.contains(&tokens[0])
        || tokens.iter().any(|t| t.starts_with("remaster"))
        || tokens
            .iter()
            .all(|t| t.bytes().all(|b| b.is_ascii_digit()))
}

/// Check bracketed qualifier agreement between two titles.
/// Every qualifier present on only one side must be a harmless credit, origin (`from ...`),
/// remaster tag, or pure year annotation.
pub fn qualifiers_agree(title_a: &str, title_b: &str) -> bool {
    qualifier_agreement_detail(title_a, title_b).0
}

fn qualifier_agreement_detail(title_a: &str, title_b: &str) -> (bool, String) {
    let qa = extract_bracket_qualifiers(title_a);
    let qb = extract_bracket_qualifiers(title_b);

    let bad_a: Vec<&String> = qa
        .iter()
        .filter(|q| !qb.contains(q) && !is_harmless_unmatched_qualifier(q))
        .collect();
    let bad_b: Vec<&String> = qb
        .iter()
        .filter(|q| !qa.contains(q) && !is_harmless_unmatched_qualifier(q))
        .collect();

    if bad_a.is_empty() && bad_b.is_empty() {
        let msg = if qa.is_empty() && qb.is_empty() {
            "No bracketed qualifiers".to_string()
        } else {
            format!("Qualifiers agree ({qa:?} vs {qb:?})")
        };
        return (true, msg);
    }

    let mut parts = Vec::new();
    if !bad_a.is_empty() {
        parts.push(format!(
            "target has [{}]",
            bad_a.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    if !bad_b.is_empty() {
        parts.push(format!(
            "candidate has [{}]",
            bad_b.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        ));
    }
    (false, parts.join("; "))
}

/// Compare a single source artist credit against a single candidate artist credit.
/// Prefers matching YouTube Music artist page IDs when both carry one; otherwise
/// compares normalized whole name and compound credit segments without substring collisions.
pub fn same_artist(source: &ArtistCredit, candidate: &ArtistCredit) -> bool {
    if let (Some(sid), Some(cid)) = (source.id.as_deref(), candidate.id.as_deref()) {
        if !sid.trim().is_empty() && sid == cid {
            return true;
        }
    }
    let target = normalize_words(&source.name);
    if target.is_empty() {
        return false;
    }
    let cand_lower = candidate.name.to_lowercase();
    let mut parts = vec![cand_lower.as_str()];
    for sep in ARTIST_CREDIT_SEPARATORS {
        parts = parts.into_iter().flat_map(|p| p.split(sep)).collect();
    }
    std::iter::once(cand_lower.as_str())
        .chain(parts)
        .any(|p| normalize_words(p) == target)
}

/// Check whether `target_artist` appears explicitly inside a `feat.`/`ft.`/`featuring`
/// bracketed or unbracketed credit in `cand_title` (used to block matches where the source's
/// primary artist only appears as a featured guest on another artist's song).
fn is_only_featured_in_title(target_artist: &ArtistCredit, cand_title: &str) -> bool {
    let target = normalize_words(&target_artist.name);
    if target.is_empty() {
        return false;
    }
    let matches_guest_list = |guests_raw: &str| {
        split_credit_segments(guests_raw)
            .into_iter()
            .any(|p| normalize_words(p) == target)
    };
    for seg in extract_bracket_qualifiers(cand_title) {
        if let Some(caps) = FEAT_SEGMENT_RE.captures(&seg) {
            let guests_raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            if matches_guest_list(guests_raw) {
                return true;
            }
        }
    }
    let outside = strip_bracket_groups(cand_title);
    if let Some(caps) = FEAT_SEGMENT_RE.captures(&outside) {
        let guests_raw = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if matches_guest_list(guests_raw) {
            return true;
        }
    }
    false
}

/// Strip balanced `(...)` and `[...]` segments without normalizing punctuation/case.
fn strip_bracket_groups(title: &str) -> String {
    let mut outside = String::with_capacity(title.len());
    let mut depth = 0u32;
    for ch in title.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 => outside.push(ch),
            _ => {}
        }
    }
    outside
}

/// Match a single exact normalized artist name against actual candidate YouTube Music
/// artist credits (no fuzzy or substring matching). Prefers linked artist IDs when available.
fn find_exact_candidate_artist<'a>(
    raw_name: &str,
    known_source: &[ArtistCredit],
    cand_artists: &'a [ArtistCredit],
) -> Option<&'a ArtistCredit> {
    let name_norm = normalize_words(raw_name);
    if name_norm.is_empty() {
        return None;
    }
    // If the source happens to carry a linked ID for this exact artist name, prefer ID match first.
    if let Some(src_id) = known_source
        .iter()
        .find(|sa| normalize_words(&sa.name) == name_norm)
        .and_then(|sa| sa.id.as_deref())
        .filter(|id| !id.trim().is_empty())
    {
        if let Some(by_id) = cand_artists
            .iter()
            .find(|ca| ca.id.as_deref() == Some(src_id))
        {
            return Some(by_id);
        }
    }
    let probe = ArtistCredit {
        name: raw_name.trim().to_string(),
        id: None,
    };
    cand_artists
        .iter()
        .find(|ca| normalize_words(&ca.name) == name_norm)
        .or_else(|| cand_artists.iter().find(|ca| same_artist(&probe, ca)))
}

/// Attempt to recognize one or more clearly separated leading `"Artist - "` prefixes
/// corroborated by the candidate's actual YouTube Music artist credits.
/// Preserves the full remainder (including all remix/piano/live/acoustic qualifiers).
fn match_candidate_confirmed_prefix(
    title: &str,
    known_source: &[ArtistCredit],
    cand_artists: &[ArtistCredit],
) -> Option<(String, Vec<String>, Vec<String>)> {
    if cand_artists.is_empty() {
        return None;
    }
    let mut current = title.trim().to_string();
    let mut confirmed_names: Vec<String> = Vec::new();
    let mut evidence: Vec<String> = Vec::new();
    for _ in 0..3 {
        let Some(m) = DASH_PREFIX_RE.find(&current) else {
            break;
        };
        let lead = current[..m.start()].trim();
        let tail = current[m.end()..].trim();
        if lead.is_empty() || tail.is_empty() || extract_base_title(tail).is_empty() {
            break;
        }
        // Check whole prefix first (handles bands like `"Simon & Garfunkel"`), then
        // compound separated artist names where EVERY part matches a candidate credit.
        if let Some(ca) = find_exact_candidate_artist(lead, known_source, cand_artists) {
            let label = match ca.id.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(id) => format!(
                    "Matched candidate YTM artist credit '{}' (ID: {id}) by exact normalized identity",
                    ca.name
                ),
                None => format!(
                    "Matched candidate YTM artist credit '{}' by exact normalized identity (no artist ID returned)",
                    ca.name
                ),
            };
            confirmed_names.push(lead.to_string());
            evidence.push(label);
            current = tail.to_string();
            continue;
        }
        let parts = split_credit_segments(lead);
        if parts.len() >= 2 {
            let mut matched_all = Vec::with_capacity(parts.len());
            let mut ok = true;
            for part in &parts {
                if let Some(ca) = find_exact_candidate_artist(part, known_source, cand_artists) {
                    matched_all.push((*part, ca));
                } else {
                    ok = false;
                    break;
                }
            }
            if ok {
                for (part, ca) in matched_all {
                    let label = match ca.id.as_deref().filter(|s| !s.trim().is_empty()) {
                        Some(id) => format!(
                            "Matched candidate YTM artist credit '{}' (ID: {id}) by exact normalized identity",
                            ca.name
                        ),
                        None => format!(
                            "Matched candidate YTM artist credit '{}' by exact normalized identity (no artist ID returned)",
                            ca.name
                        ),
                    };
                    confirmed_names.push(part.to_string());
                    evidence.push(label);
                }
                current = tail.to_string();
                continue;
            }
        }
        break;
    }
    if confirmed_names.is_empty() {
        None
    } else {
        Some((current, confirmed_names, evidence))
    }
}

/// Remove a leading `"NN - "` track-number prefix ONLY when the integer exactly equals
/// the source entry's known `collection_position` or `track_number`.
fn strip_corroborated_track_number_prefix(
    title: &str,
    collection_position: Option<u32>,
    track_number: Option<u32>,
) -> Option<(String, u32)> {
    let m = DASH_PREFIX_RE.find(title)?;
    let lead = title[..m.start()].trim();
    let tail = title[m.end()..].trim();
    if lead.is_empty()
        || lead.len() > 3
        || !lead.bytes().all(|b| b.is_ascii_digit())
        || tail.is_empty()
        || extract_base_title(tail).is_empty()
    {
        return None;
    }
    let num = lead.parse::<u32>().ok()?;
    if num == 0 {
        return None;
    }
    let matches_pos = collection_position == Some(num) || track_number == Some(num);
    matches_pos.then(|| (tail.to_string(), num))
}

/// Extract the unbracketed trailing `feat.` / `ft.` / `featuring` guest clause from the
/// bracket-stripped title text, returning `(head_without_feat, guests)`.
fn split_unbracketed_feat(title: &str) -> Option<(String, Vec<String>)> {
    static TRAILING_FEAT_RE: Lazy<Regex> =
        Lazy::new(|| Regex::new(r"(?i)^(.+?)\s+(?:feat\.?|ft\.?|featuring)\s+(.+)$").unwrap());
    let outside = normalize_whitespace(&strip_bracket_groups(title));
    let caps = TRAILING_FEAT_RE.captures(&outside)?;
    let head = caps.get(1)?.as_str().trim();
    let guests_raw = caps.get(2)?.as_str().trim();
    let head_norm = normalize_words(head);
    if head_norm.is_empty() || guests_raw.is_empty() {
        return None;
    }
    let guests: Vec<String> = split_credit_segments(guests_raw)
        .into_iter()
        .map(str::to_string)
        .collect();
    if guests.is_empty() {
        None
    } else {
        Some((head_norm, guests))
    }
}

/// Check whether every guest named in an unbracketed `ft. <guest>` clause is explicitly
/// corroborated by the counterpart title (bracketed or unbracketed `feat`/`ft` clause) or
/// by an exact credited artist on the candidate.
fn guests_corroborated(guests: &[String], other_title: &str, cand_artists: &[ArtistCredit]) -> bool {
    let mut known_guests: Vec<String> = Vec::new();
    for seg in extract_bracket_qualifiers(other_title) {
        if let Some(caps) = FEAT_SEGMENT_RE.captures(&seg) {
            if let Some(raw) = caps.get(1) {
                for p in split_credit_segments(raw.as_str()) {
                    let n = normalize_words(p);
                    if !n.is_empty() {
                        known_guests.push(n);
                    }
                }
            }
        }
    }
    if let Some((_, other_unbracketed)) = split_unbracketed_feat(other_title) {
        for g in other_unbracketed {
            let n = normalize_words(&g);
            if !n.is_empty() {
                known_guests.push(n);
            }
        }
    }
    guests.iter().all(|g| {
        let gn = normalize_words(g);
        !gn.is_empty()
            && (known_guests.iter().any(|kg| kg == &gn)
                || cand_artists.iter().any(|ca| {
                    same_artist(
                        &ArtistCredit {
                            name: g.clone(),
                            id: None,
                        },
                        ca,
                    )
                }))
    })
}

/// Strip top-level balanced `(...)` / `[...]` segments whose normalized text is EXACTLY
/// `"original mix"`. Never alters Remix, Extended Mix, Radio Mix, Club Mix, Instrumental Mix,
/// Live, Acoustic, or any other alternate recording designation.
/// Returns `(stripped_title, had_exact_original_mix)`. If stripping would leave an empty base
/// title (e.g. a song titled literally `"(Original Mix)"`), returns `(title, false)`.
pub fn strip_exact_original_mix_qualifiers(title: &str) -> (String, bool) {
    let mut rebuilt = String::with_capacity(title.len());
    let mut rest = title;
    let mut removed = false;
    while let Some(open_idx) = rest.find(['(', '[']) {
        let open_ch = rest[open_idx..].chars().next().unwrap_or('(');
        let close_ch = if open_ch == '(' { ')' } else { ']' };
        let after_open = &rest[open_idx + open_ch.len_utf8()..];
        let Some(rel_close) = find_matching_close(after_open, open_ch, close_ch) else {
            break;
        };
        let inner = &after_open[..rel_close];
        rebuilt.push_str(&rest[..open_idx]);
        if normalize_words(inner) == "original mix" {
            removed = true;
        } else {
            rebuilt.push(open_ch);
            rebuilt.push_str(inner);
            rebuilt.push(close_ch);
        }
        rest = &after_open[rel_close + close_ch.len_utf8()..];
    }
    rebuilt.push_str(rest);
    if !removed {
        return (title.to_string(), false);
    }
    let cleaned = normalize_whitespace(&rebuilt);
    if extract_base_title(&cleaned).is_empty() {
        return (title.to_string(), false);
    }
    (cleaned, true)
}

/// Build one controlled secondary search query for direct YouTube ONLY when the cleaned source
/// title contains an exact neutral `(Original Mix)` / `[Original Mix]` designation.
/// Returns `<canonical title without Original Mix> <first credited artist>` (never artist alone).
pub fn build_original_mix_alternate_query(prepared: &AeriPreparedSource) -> Option<String> {
    let (without_orig_mix, removed) = strip_exact_original_mix_qualifiers(&prepared.cleaned_title);
    if !removed {
        return None;
    }
    let first_artist = prepared.artist_credits.first()?.name.trim();
    if first_artist.is_empty() || extract_base_title(&without_orig_mix).is_empty() {
        return None;
    }
    let alt_query = normalize_whitespace(&format!("{without_orig_mix} {first_artist}"));
    if alt_query.is_empty() || alt_query.eq_ignore_ascii_case(&prepared.query) {
        return None;
    }
    Some(alt_query)
}

fn close_duration_within(
    source_seconds: Option<f64>,
    candidate_seconds: Option<f64>,
    tolerance_secs: f64,
) -> bool {
    let (Some(v_raw), Some(s_raw)) = (source_seconds, candidate_seconds) else {
        return false;
    };
    if !v_raw.is_finite() || !s_raw.is_finite() || v_raw <= 0.0 || s_raw <= 0.0 {
        return false;
    }
    (v_raw - s_raw).abs() <= tolerance_secs
}

/// Check whether `source_title` and `cand_title` qualify for the narrow canonical
/// `Song (Original Mix)` ↔ `Song` comparison (direct YouTube resolver only).
/// Returns `(is_pair, source_stripped, cand_stripped)` when exactly one side carries a
/// balanced `(Original Mix)` / `[Original Mix]` segment and stripping it removes no other title text.
fn detect_original_mix_canonical_pair(
    source_cleaned_title: &str,
    cand_title: &str,
) -> (bool, String, String) {
    let (src_stripped, src_had) = strip_exact_original_mix_qualifiers(source_cleaned_title);
    let (cand_stripped, cand_had) = strip_exact_original_mix_qualifiers(cand_title);
    if src_had != cand_had {
        (true, src_stripped, cand_stripped)
    } else {
        (false, source_cleaned_title.to_string(), cand_title.to_string())
    }
}

/// Asymmetric duration check for matching a source video duration `v` against a song `s`:
/// `s + max(30, v / 5) >= v` and `s <= v * 2`, with both durations present and positive.
pub fn duration_compatible(source_seconds: Option<f64>, candidate_seconds: Option<f64>) -> bool {
    let (Some(v_raw), Some(s_raw)) = (source_seconds, candidate_seconds) else {
        return false;
    };
    if !v_raw.is_finite() || !s_raw.is_finite() || v_raw <= 0.0 || s_raw <= 0.0 {
        return false;
    }
    let v = v_raw.round() as u32;
    let s = s_raw.round() as u32;
    if v == 0 || s == 0 {
        return false;
    }
    let lower_slack = 30u32.max(v / 5);
    s.saturating_add(lower_slack) >= v && s <= v.saturating_mul(2)
}

/// Merge compatible, non-duplicate artist credits while preserving linked YouTube Music
/// artist IDs (never downgrading `Some(id)` to `None` and never fabricating IDs).
/// Cleans `- Topic` / `- Release` / `- YouTube` suffixes and drops `"Unknown Artist"`.
pub fn merge_artist_credits(
    primary: &[ArtistCredit],
    secondary: &[ArtistCredit],
) -> Vec<ArtistCredit> {
    let mut out: Vec<ArtistCredit> = Vec::new();
    let mut push_unique = |raw_name: &str, id: Option<String>| {
        let cleaned = clean_topic_author(raw_name);
        let norm = normalize_words(&cleaned);
        if cleaned.is_empty() || norm.is_empty() || norm == "unknown artist" {
            return;
        }
        let clean_id = id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(existing) = out.iter_mut().find(|a| normalize_words(&a.name) == norm) {
            if existing.id.is_none() && clean_id.is_some() {
                existing.id = clean_id;
            }
        } else {
            out.push(ArtistCredit {
                name: cleaned,
                id: clean_id,
            });
        }
    };
    for credit in primary {
        push_unique(&credit.name, credit.id.clone());
    }
    for credit in secondary {
        push_unique(&credit.name, credit.id.clone());
    }
    out
}

/// Build clean merged artist credits for a source track by combining `artist_credits`,
/// `primary_artist`, and `artists` without discarding compatible metadata, preferring
/// linked YouTube Music artist IDs when known. Falls back to `channel_name` only when no
/// artist credit metadata exists.
pub fn source_artist_credits(source: &TrackMetadata) -> Vec<ArtistCredit> {
    let mut fallback: Vec<ArtistCredit> = Vec::new();
    if !source.primary_artist.trim().is_empty() {
        fallback.push(ArtistCredit {
            name: source.primary_artist.clone(),
            id: None,
        });
    }
    for name in &source.artists {
        if !name.trim().is_empty() {
            fallback.push(ArtistCredit {
                name: name.clone(),
                id: None,
            });
        }
    }
    let merged = merge_artist_credits(&source.artist_credits, &fallback);
    if !merged.is_empty() {
        return merged;
    }
    if let Some(ref ch) = source.channel_name {
        return merge_artist_credits(
            &[ArtistCredit {
                name: ch.clone(),
                id: None,
            }],
            &[],
        );
    }
    Vec::new()
}

fn candidate_artist_credits(cand: &MatchCandidate) -> Vec<ArtistCredit> {
    if !cand.artist_credits.is_empty() {
        return cand
            .artist_credits
            .iter()
            .filter(|a| !a.name.trim().is_empty())
            .cloned()
            .collect();
    }
    if !cand.artists.is_empty() {
        return cand
            .artists
            .iter()
            .map(|n| n.trim())
            .filter(|n| !n.is_empty())
            .map(|n| ArtistCredit {
                name: n.to_string(),
                id: None,
            })
            .collect();
    }
    if let Some(ref a) = cand.artist {
        let trimmed = a.trim();
        if !trimmed.is_empty() {
            return vec![ArtistCredit {
                name: trimmed.to_string(),
                id: None,
            }];
        }
    }
    Vec::new()
}

/// Prepare a source track's working copy and Aeri-style search query (`"<clean title> <first artist>"`).
/// Returns `None` if no credited artist exists (matching Aeri's requirement).
pub fn prepare_aeri_source(source: &TrackMetadata) -> Option<AeriPreparedSource> {
    let original_title = source.title.clone();
    let collection_suffix_stripped = has_collection_position_suffix(&original_title);
    let variant_source_title = {
        let stripped = strip_collection_position_suffixes(&original_title);
        if stripped.is_empty() {
            original_title.clone()
        } else {
            stripped
        }
    };

    let mut artists = source_artist_credits(source);
    let marker_cleaned = clean_video_title_markers(&original_title);

    // Only infer artist from `"Artist - Title"` when no source artist credit exists at all.
    if artists.is_empty() {
        if let Some(m) = DASH_PREFIX_RE.find(&marker_cleaned) {
            let lead = marker_cleaned[..m.start()].trim();
            let tail = marker_cleaned[m.end()..].trim();
            if !lead.is_empty() && !tail.is_empty() {
                artists.push(ArtistCredit {
                    name: clean_topic_author(lead),
                    id: None,
                });
            }
        }
    }
    let first_artist = artists.first()?.name.trim();
    if first_artist.is_empty() {
        return None;
    }

    let cleaned_title = strip_matching_artist_prefix(&marker_cleaned, &artists);
    let base_title = extract_base_title(&cleaned_title);
    let variants = extract_recording_variants(&variant_source_title);
    let query = normalize_whitespace(&format!("{cleaned_title} {first_artist}"));
    if query.is_empty() {
        return None;
    }

    Some(AeriPreparedSource {
        original_title,
        collection_suffix_stripped,
        variant_source_title,
        cleaned_title,
        base_title,
        variants,
        artist_credits: artists,
        duration_seconds: source.duration_seconds,
        collection_position: source.collection_position,
        track_number: source.track_number,
        query,
    })
}

fn media_class_display_label(class: MusicMediaClass) -> &'static str {
    match class {
        MusicMediaClass::OfficialArtTrack => "Official Art Track",
        MusicMediaClass::YtmCatalogueSong => "YTM Catalogue Song",
        MusicMediaClass::OfficialMusicVideo => "Official Music Video",
        MusicMediaClass::UserGeneratedVideo => "User Upload",
        MusicMediaClass::Unknown => "Unknown",
    }
}

/// Evaluate all Aeri `same_song` predicates against a single candidate song.
/// Includes strictly validated candidate-confirmed artist-prefix handling when source
/// artist metadata is incomplete, position-corroborated track-number prefix handling,
/// and guest-corroborated unbracketed `ft.`/`feat.`/`featuring` normalization — without
/// loosening title comparisons, recording-variant checks, qualifier checks, or artist checks.
pub fn evaluate_same_song(
    prepared: &AeriPreparedSource,
    cand: &MatchCandidate,
    clean_only: bool,
) -> AeriPredicateOutcome {
    let cand_artists = candidate_artist_credits(cand);
    let cand_artist_display = cand_artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let src_artist_names: Vec<String> = prepared
        .artist_credits
        .iter()
        .map(|a| a.name.clone())
        .collect();
    let src_artist_display = src_artist_names.join(", ");
    let cand_vid = extract_video_id_from_url(&cand.url).unwrap_or_default();
    let raw_cand_base = extract_base_title(&cand.title);
    let cand_variants = extract_recording_variants(&cand.title);

    let has_valid_id = !cand_vid.is_empty() && is_valid_video_id(&cand_vid);
    let has_songs_provenance = cand.source_provenance.starts_with("ytm_songs_");
    let is_explicit_video = cand.is_explicit_video();
    let is_valid_song = has_valid_id
        && !cand.title.trim().is_empty()
        && !cand_artists.is_empty()
        && !is_explicit_video
        && !cand.is_fallback_source
        && (cand.is_verified_atv()
            || (cand.media_class == MusicMediaClass::YtmCatalogueSong && has_songs_provenance));

    // Step 1: start with the source-credit-prepared title.
    let mut effective_cleaned_title = prepared.cleaned_title.clone();
    let mut effective_target_base = prepared.base_title.clone();
    let mut effective_cand_base = raw_cand_base.clone();
    let mut inferred_title_prefix: Option<String> = None;
    let mut inferred_prefix_evidence: Option<String> = None;
    let mut extra_title_notes: Vec<String> = Vec::new();

    // Step 2: when direct base titles differ, check strictly corroborated prefixes
    // (never stripping arbitrary dashes, numbers, or fuzzy/unverified names).
    if effective_target_base != effective_cand_base {
        // 2a. Candidate-confirmed leading `"Artist - "` prefix (requires exact match
        // against actual candidate YTM artist credits).
        if let Some((after_artist, names, evidence)) =
            match_candidate_confirmed_prefix(&effective_cleaned_title, &prepared.artist_credits, &cand_artists)
        {
            let after_base = extract_base_title(&after_artist);
            let mut candidate_matches_after = !after_base.is_empty() && after_base == effective_cand_base;
            let mut test_target_base = after_base.clone();
            let mut test_cand_base = effective_cand_base.clone();
            let mut test_title_notes: Vec<String> = Vec::new();

            if !candidate_matches_after {
                if let Some((after_num, num)) = strip_corroborated_track_number_prefix(
                    &after_artist,
                    prepared.collection_position,
                    prepared.track_number,
                ) {
                    let num_base = extract_base_title(&after_num);
                    if !num_base.is_empty() && num_base == test_cand_base {
                        test_target_base = num_base;
                        candidate_matches_after = true;
                        test_title_notes.push(format!("track-number prefix '{num:02}' matched position"));
                    }
                }
            }
            if !candidate_matches_after {
                if let Some((src_head, guests)) = split_unbracketed_feat(&after_artist) {
                    if guests_corroborated(&guests, &cand.title, &cand_artists) {
                        test_target_base = src_head;
                        if let Some((cand_head, cguests)) = split_unbracketed_feat(&cand.title) {
                            if guests_corroborated(&cguests, &after_artist, &cand_artists) {
                                test_cand_base = cand_head;
                            }
                        }
                        if !test_target_base.is_empty() && test_target_base == test_cand_base {
                            candidate_matches_after = true;
                            test_title_notes.push("unbracketed featured-guest clause corroborated".to_string());
                        }
                    }
                }
            }
            if candidate_matches_after {
                effective_cleaned_title = after_artist;
                effective_target_base = test_target_base;
                effective_cand_base = test_cand_base;
                inferred_title_prefix = Some(names.join(", "));
                inferred_prefix_evidence = Some(evidence.join("; "));
                extra_title_notes.extend(test_title_notes);
            }
        }
    }

    // 2b. Collection-position-corroborated leading track-number prefix (`"01 - Title"` when
    // `collection_position == Some(1)` or `track_number == Some(1)`).
    if effective_target_base != effective_cand_base {
        if let Some((after_num, num)) = strip_corroborated_track_number_prefix(
            &effective_cleaned_title,
            prepared.collection_position,
            prepared.track_number,
        ) {
            let num_base = extract_base_title(&after_num);
            let mut matched_num = !num_base.is_empty() && num_base == effective_cand_base;
            let mut test_target_base = num_base;
            let mut test_cand_base = effective_cand_base.clone();
            let mut feat_note: Option<String> = None;

            if !matched_num {
                if let Some((src_head, guests)) = split_unbracketed_feat(&after_num) {
                    if guests_corroborated(&guests, &cand.title, &cand_artists) {
                        test_target_base = src_head;
                        if let Some((cand_head, cguests)) = split_unbracketed_feat(&cand.title) {
                            if guests_corroborated(&cguests, &after_num, &cand_artists) {
                                test_cand_base = cand_head;
                            }
                        }
                        if !test_target_base.is_empty() && test_target_base == test_cand_base {
                            matched_num = true;
                            feat_note = Some("unbracketed featured-guest clause corroborated".to_string());
                        }
                    }
                }
            }
            if matched_num {
                effective_cleaned_title = after_num;
                effective_target_base = test_target_base;
                effective_cand_base = test_cand_base;
                extra_title_notes.push(format!("track-number prefix '{num:02}' matched position"));
                if let Some(note) = feat_note {
                    extra_title_notes.push(note);
                }
            }
        }
    }

    // 2c. Guest-corroborated unbracketed `ft.`/`feat.`/`featuring` clause comparison
    // (only when every guest name is corroborated by the candidate title or artist credits).
    if effective_target_base != effective_cand_base {
        let mut test_target_base = effective_target_base.clone();
        let mut test_cand_base = effective_cand_base.clone();
        let mut changed = false;
        if let Some((src_head, guests)) = split_unbracketed_feat(&effective_cleaned_title) {
            if guests_corroborated(&guests, &cand.title, &cand_artists) {
                test_target_base = src_head;
                changed = true;
            }
        }
        if let Some((cand_head, cguests)) = split_unbracketed_feat(&cand.title) {
            if guests_corroborated(&cguests, &effective_cleaned_title, &cand_artists) {
                test_cand_base = cand_head;
                changed = true;
            }
        }
        if changed && !test_target_base.is_empty() && test_target_base == test_cand_base {
            effective_target_base = test_target_base;
            effective_cand_base = test_cand_base;
            extra_title_notes.push("unbracketed featured-guest clause corroborated".to_string());
        }
    }

    let base_ok = !effective_target_base.is_empty() && effective_target_base == effective_cand_base;

    // Narrow direct-YouTube canonical equivalence: `Song (Original Mix)` ↔ `Song`.
    // Allowed ONLY when one side carries an exact `(Original Mix)` / `[Original Mix]` tag,
    // all remaining variants/qualifiers strictly agree, normalized base titles match exactly,
    // artist credits match, candidate is a validated YTM song/official Art Track, and both
    // durations are present within ORIGINAL_MIX_CANONICAL_DURATION_TOLERANCE_SECS (5s).
    let (orig_mix_pair, cmp_src_title, cmp_cand_title) =
        detect_original_mix_canonical_pair(&effective_cleaned_title, &cand.title);
    let (cmp_src_variants, cmp_cand_variants) = if orig_mix_pair {
        let (variant_src_stripped, _) =
            strip_exact_original_mix_qualifiers(&prepared.variant_source_title);
        (
            extract_recording_variants(&variant_src_stripped),
            extract_recording_variants(&cmp_cand_title),
        )
    } else {
        (prepared.variants.clone(), cand_variants.clone())
    };
    let variants_ok = cmp_src_variants == cmp_cand_variants;
    let (quals_ok, raw_quals_detail) = qualifier_agreement_detail(&cmp_src_title, &cmp_cand_title);
    let canonical_orig_mix_applied = orig_mix_pair && variants_ok && quals_ok;

    let artist_ok = if prepared.artist_credits.is_empty() || cand_artists.is_empty() {
        false
    } else {
        let all_present = prepared
            .artist_credits
            .iter()
            .all(|sa| cand_artists.iter().any(|ca| same_artist(sa, ca)));
        let primary_guest_only = {
            let lead_src = &prepared.artist_credits[0];
            let matches_lead_cand = cand_artists
                .first()
                .is_some_and(|ca| same_artist(lead_src, ca));
            !matches_lead_cand && is_only_featured_in_title(lead_src, &cand.title)
        };
        all_present && !primary_guest_only
    };

    let dur_ok = if canonical_orig_mix_applied {
        close_duration_within(
            prepared.duration_seconds,
            cand.duration_seconds,
            ORIGINAL_MIX_CANONICAL_DURATION_TOLERANCE_SECS,
        )
    } else {
        duration_compatible(prepared.duration_seconds, cand.duration_seconds)
    };
    let dur_diff = match (prepared.duration_seconds, cand.duration_seconds) {
        (Some(v), Some(s)) if v.is_finite() && s.is_finite() && v > 0.0 && s > 0.0 => {
            Some((((v - s).abs()) * 100.0).round() / 100.0)
        }
        _ => None,
    };
    let explicit_ok = !(clean_only && cand.is_explicit);

    let rejection_label = if is_explicit_video {
        Some("Rejected: candidate is explicitly a video".to_string())
    } else if !is_valid_song {
        Some("Rejected: invalid or incomplete candidate".to_string())
    } else if !base_ok {
        Some("Rejected: title mismatch".to_string())
    } else if !variants_ok {
        Some("Rejected: recording variant mismatch".to_string())
    } else if !quals_ok {
        Some("Rejected: qualifier mismatch".to_string())
    } else if !artist_ok {
        Some("Rejected: artist credit mismatch".to_string())
    } else if !dur_ok {
        Some(if canonical_orig_mix_applied {
            "Rejected: canonical Original Mix equivalence requires duration within 5s".to_string()
        } else {
            "Rejected: duration is incompatible".to_string()
        })
    } else if !explicit_ok {
        Some("Rejected: explicit version excluded".to_string())
    } else {
        None
    };

    let passed = rejection_label.is_none();
    let summary_label = rejection_label.clone().unwrap_or_else(|| {
        if canonical_orig_mix_applied {
            "Accepted: same_song checks passed (canonical Original Mix equivalence)".to_string()
        } else {
            "Accepted: same_song checks passed".to_string()
        }
    });

    let detail_reason = if passed {
        None
    } else if is_explicit_video || !is_valid_song {
        rejection_label.clone()
    } else if !base_ok {
        Some(format!(
            "Rejected: title mismatch ('{effective_target_base}' vs '{effective_cand_base}')"
        ))
    } else if !variants_ok {
        Some(format!(
            "Rejected: recording variant mismatch ({:?} vs {:?})",
            prepared.variants, cand_variants
        ))
    } else if !quals_ok {
        Some(format!("Rejected: qualifier mismatch ({raw_quals_detail})"))
    } else if !artist_ok {
        Some(format!(
            "Rejected: artist credit mismatch (target [{src_artist_display}] vs candidate [{cand_artist_display}])"
        ))
    } else if !dur_ok {
        Some(match (prepared.duration_seconds, cand.duration_seconds) {
            (Some(v), Some(s)) if canonical_orig_mix_applied => format!(
                "Rejected: canonical Original Mix equivalence requires duration within {:.0}s (source {v:.0}s vs candidate {s:.0}s, diff {:.1}s)",
                ORIGINAL_MIX_CANONICAL_DURATION_TOLERANCE_SECS,
                (v - s).abs()
            ),
            (Some(v), Some(s)) => format!(
                "Rejected: duration is incompatible (source {v:.0}s vs candidate {s:.0}s)"
            ),
            (None, _) => "Rejected: duration is incompatible (source duration missing)".to_string(),
            (_, None) => {
                "Rejected: duration is incompatible (candidate duration missing)".to_string()
            }
        })
    } else {
        rejection_label.clone()
    };

    let quals_detail = if canonical_orig_mix_applied {
        format!(
            "Canonical Original Mix ↔ unqualified title equivalence ({raw_quals_detail})"
        )
    } else {
        raw_quals_detail
    };
    let variant_validation_detail = if canonical_orig_mix_applied {
        format!(
            "Canonical Original Mix equivalence applied (remaining variants match: {:?})",
            cmp_src_variants
        )
    } else if variants_ok {
        format!("Variants match ({:?})", prepared.variants)
    } else {
        format!(
            "Variant mismatch ({:?} vs {:?})",
            prepared.variants, cand_variants
        )
    };

    let title_validation_detail = if base_ok {
        let mut parts = vec![format!("Base title '{effective_target_base}'")];
        if let Some(ref pfx) = inferred_title_prefix {
            parts.push(format!("candidate-confirmed prefix '{pfx}'"));
        }
        parts.extend(extra_title_notes);
        parts.join("; ")
    } else {
        format!("'{effective_target_base}' vs '{effective_cand_base}'")
    };

    let dur_detail = match (prepared.duration_seconds, cand.duration_seconds) {
        (Some(v), Some(s)) if canonical_orig_mix_applied => format!(
            "{v:.0}s vs {s:.0}s, diff {:.1}s <= {:.0}s",
            (v - s).abs(),
            ORIGINAL_MIX_CANONICAL_DURATION_TOLERANCE_SECS
        ),
        (Some(v), Some(s)) => format!("{v:.0}s vs {s:.0}s"),
        (None, _) => "source duration missing".to_string(),
        (_, None) => "candidate duration missing".to_string(),
    };

    let diagnostics = CatalogueValidationDiagnostics {
        original_source_title: prepared.original_title.clone(),
        normalized_source_title: effective_cleaned_title.clone(),
        parsed_artist: prepared
            .artist_credits
            .first()
            .map(|a| a.name.clone())
            .unwrap_or_default(),
        known_source_artists: src_artist_names,
        parsed_title: effective_cleaned_title,
        candidate_title: cand.title.clone(),
        candidate_artist: cand_artist_display.clone(),
        inferred_title_prefix,
        inferred_prefix_evidence,
        target_duration_seconds: prepared.duration_seconds,
        candidate_duration_seconds: cand.duration_seconds,
        duration_diff_seconds: dur_diff,
        normalized_target_base_title: effective_target_base,
        normalized_candidate_base_title: effective_cand_base,
        title_validation_passed: base_ok,
        title_validation_detail,
        artist_validation_passed: artist_ok,
        artist_validation_detail: if artist_ok {
            format!("Artists match ({cand_artist_display})")
        } else {
            format!("Target [{src_artist_display}] vs candidate [{cand_artist_display}]")
        },
        qualifier_validation_passed: quals_ok,
        qualifier_validation_detail: quals_detail,
        variant_validation_passed: variants_ok,
        variant_validation_detail,
        duration_validation_passed: dur_ok,
        duration_validation_detail: if dur_ok {
            format!("PASSED ({dur_detail})")
        } else {
            format!("FAILED ({dur_detail})")
        },
        source_classification: cand.media_class.as_str().to_string(),
        source_provenance: cand.source_provenance.clone(),
        collection_suffix_stripped: prepared.collection_suffix_stripped,
        validation_passed: passed,
        final_decision: if passed {
            "AUTO-APPROVED".to_string()
        } else {
            "REJECTED".to_string()
        },
        rejection_reason: detail_reason.clone(),
    };

    AeriPredicateOutcome {
        passed,
        summary_label,
        rejection_reason: detail_reason,
        diagnostics,
    }
}

fn format_candidate_diagnostic_log(
    diag: &CatalogueValidationDiagnostics,
    media_class: MusicMediaClass,
) -> String {
    let mut lines = vec![
        format!("Original source title: {}", diag.original_source_title),
        format!(
            "Known source artists: {}",
            diag.known_source_artists.join(", ")
        ),
        format!("Candidate artists: {}", diag.candidate_artist),
    ];
    if let Some(ref prefix) = diag.inferred_title_prefix {
        lines.push(format!("Candidate-confirmed title prefix: {prefix}"));
        if let Some(ref ev) = diag.inferred_prefix_evidence {
            lines.push(format!("Prefix evidence: {ev}"));
        }
    }
    lines.push(format!(
        "Normalized source title: {}",
        diag.normalized_source_title
    ));
    lines.push(format!("Candidate title: {}", diag.candidate_title));
    if diag.normalized_target_base_title == diag.normalized_candidate_base_title {
        lines.push(format!("Base title: {}", diag.normalized_target_base_title));
    } else {
        lines.push(format!(
            "Base title: {} vs {}",
            diag.normalized_target_base_title, diag.normalized_candidate_base_title
        ));
    }
    lines.push(format!(
        "Title validation: {}",
        if diag.title_validation_passed {
            "PASSED"
        } else {
            "FAILED"
        }
    ));
    lines.push(format!(
        "Artist validation: {}",
        if diag.artist_validation_passed {
            "PASSED"
        } else {
            "FAILED"
        }
    ));
    lines.push(format!(
        "Recording variant validation: {}",
        if diag.variant_validation_passed {
            "PASSED"
        } else {
            "FAILED"
        }
    ));
    lines.push(format!(
        "Qualifier validation: {}",
        if diag.qualifier_validation_passed {
            "PASSED"
        } else {
            "FAILED"
        }
    ));
    lines.push(format!(
        "Duration validation: {}",
        diag.duration_validation_detail
    ));
    lines.push(format!(
        "Source classification: {}",
        media_class_display_label(media_class)
    ));
    lines.push(format!("Songs provenance: {}", diag.source_provenance));
    lines.push(format!("Final decision: {}", diag.final_decision));
    if let Some(ref reason) = diag.rejection_reason {
        lines.push(format!("Reason: {reason}"));
    }
    lines.join(" | ")
}

/// Evaluate already-parsed Songs-filter candidates in their exact original YouTube Music order.
/// Inspects only the first five candidates for automatic selection.
/// Supplemental weighted scores are computed purely for display and never gate or reorder matches.
pub fn select_from_songs_results(
    source: &TrackMetadata,
    prepared: &AeriPreparedSource,
    raw_candidates: Vec<MatchCandidate>,
    clean_only: bool,
) -> AeriResolutionOutcome {
    let display_scorer = CandidateMatcher::default();
    let total_parsed = raw_candidates.len();
    let mut evaluated: Vec<MatchCandidate> = Vec::with_capacity(total_parsed);
    let mut selected: Option<MatchCandidate> = None;
    let mut selected_rank: Option<usize> = None;
    let mut logs: Vec<AeriLogEntry> = Vec::new();
    let mut first_five_reasons: Vec<String> = Vec::new();

    let target_artists_str = prepared
        .artist_credits
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");

    logs.push(AeriLogEntry {
        is_warning: false,
        summary: format!("Aeri-style Songs search prepared for '{}'", prepared.cleaned_title),
        detail: format!(
            "norm_title='{}' artists=[{}] query='{}' lang=en parsed={}",
            prepared.cleaned_title, target_artists_str, prepared.query, total_parsed
        ),
    });

    for (idx, mut cand) in raw_candidates.into_iter().enumerate() {
        cand.search_rank = Some(idx);
        let mut outcome = evaluate_same_song(prepared, &cand, clean_only);

        // Compute supplemental match score purely for UI transparency (never used for selection).
        let scored_copy = display_scorer.score_candidate_for_ytm_upgrade(source, cand.clone());
        cand.confidence = scored_copy.confidence;
        cand.score_breakdown = scored_copy.score_breakdown;
        cand.warnings = scored_copy.warnings;

        let in_first_five = idx < AERI_FIRST_PAGE_CANDIDATE_LIMIT;
        let is_selected_match = selected.is_none() && in_first_five && outcome.passed;
        outcome.diagnostics.final_decision = if is_selected_match {
            "AUTO-APPROVED".to_string()
        } else if outcome.passed {
            if in_first_five {
                "MATCHED (later rank)".to_string()
            } else {
                "MANUAL REVIEW (beyond first 5)".to_string()
            }
        } else {
            "REJECTED".to_string()
        };

        if in_first_five {
            logs.push(AeriLogEntry {
                is_warning: !outcome.passed,
                summary: format!(
                    "[#{}/{}] '{}' — {}",
                    idx + 1,
                    AERI_FIRST_PAGE_CANDIDATE_LIMIT.min(total_parsed.max(1)),
                    cand.title,
                    outcome.summary_label
                ),
                detail: format_candidate_diagnostic_log(&outcome.diagnostics, cand.media_class),
            });
            if !outcome.passed {
                first_five_reasons.push(format!(
                    "#{} '{}': {}",
                    idx + 1,
                    cand.title,
                    outcome
                        .rejection_reason
                        .as_deref()
                        .unwrap_or(&outcome.summary_label)
                ));
            }
        }

        cand.catalogue_validation_passed = Some(outcome.passed);
        cand.catalogue_validation_reasons = outcome
            .rejection_reason
            .clone()
            .into_iter()
            .collect();
        cand.validation_diagnostics = Some(outcome.diagnostics);
        cand.matching_basis = Some(if outcome.passed && in_first_five {
            format!(
                "Accepted: same_song checks passed (Songs filter rank #{} of {})",
                idx + 1,
                AERI_FIRST_PAGE_CANDIDATE_LIMIT
            )
        } else if outcome.passed {
            format!(
                "Matched same_song beyond first {} results (rank #{}, manual review only)",
                AERI_FIRST_PAGE_CANDIDATE_LIMIT,
                idx + 1
            )
        } else {
            outcome
                .rejection_reason
                .unwrap_or_else(|| outcome.summary_label.clone())
        });

        // Select the FIRST valid candidate within the first five results in original order.
        if is_selected_match {
            selected = Some(cand.clone());
            selected_rank = Some(idx);
        }

        evaluated.push(cand);
    }

    let failure_reason = if let (Some(ref sel), Some(rank)) = (&selected, selected_rank) {
        logs.push(AeriLogEntry {
            is_warning: false,
            summary: format!(
                "Selected '{}' at rank #{} ({})",
                sel.title,
                rank + 1,
                sel.media_class.as_str()
            ),
            detail: format!("url={} — Accepted: same_song checks passed", sel.url),
        });
        None
    } else if total_parsed == 0 {
        let msg = format!(
            "No YouTube Music Songs results were returned for query '{}'.",
            prepared.query
        );
        logs.push(AeriLogEntry {
            is_warning: true,
            summary: "No match found in YouTube Music Songs search".to_string(),
            detail: msg.clone(),
        });
        Some(msg)
    } else {
        let msg = format!(
            "None of the first {} YouTube Music Songs results passed same_song checks: {}",
            AERI_FIRST_PAGE_CANDIDATE_LIMIT.min(total_parsed),
            first_five_reasons.join(" | ")
        );
        logs.push(AeriLogEntry {
            is_warning: true,
            summary: format!(
                "No valid match in first {} YouTube Music Songs results",
                AERI_FIRST_PAGE_CANDIDATE_LIMIT.min(total_parsed)
            ),
            detail: msg.clone(),
        });
        Some(msg)
    };

    AeriResolutionOutcome {
        prepared: Some(prepared.clone()),
        search_language: "en",
        total_parsed,
        candidates: evaluated,
        selected,
        selected_rank,
        failure_reason,
        logs,
    }
}

/// Run Aeri-style song discovery against YouTube Music's anonymous English Songs search.
/// Uses the exact primary Aeri query (`<clean title> <first artist>`), evaluating ONLY the first
/// five results in original returned order. If no valid match is found and the title contains a
/// neutral `(Original Mix)` / `[Original Mix]` designation, performs one controlled secondary
/// query with that neutral label omitted and validates its first five results against the original
/// prepared source metadata.
pub async fn resolve_song_with_aeri(
    scraper: &YouTubeMusicScraper,
    source: &TrackMetadata,
    clean_only: bool,
) -> AeriResolutionOutcome {
    resolve_song_with_aeri_for_source(scraper, source, clean_only, "YouTube").await
}

/// Same as [`resolve_song_with_aeri`], annotating structured logs with the originating source label
/// (e.g. `"YouTube channel"`, `"YouTube playlist"`, `"YouTube video"`, `"YouTube Music song"`).
pub async fn resolve_song_with_aeri_for_source(
    scraper: &YouTubeMusicScraper,
    source: &TrackMetadata,
    clean_only: bool,
    source_label: &str,
) -> AeriResolutionOutcome {
    let Some(prepared) = prepare_aeri_source(source) else {
        let msg = "Rejected: artist credit mismatch (source track has no artist credit to search)".to_string();
        return AeriResolutionOutcome {
            prepared: None,
            search_language: "en",
            total_parsed: 0,
            candidates: Vec::new(),
            selected: None,
            selected_rank: None,
            failure_reason: Some(msg.clone()),
            logs: vec![AeriLogEntry {
                is_warning: true,
                summary: "Skipped Aeri Songs search — missing source artist credit".to_string(),
                detail: format!(
                    "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Resolver: Aeri Songs search | {msg}"
                ),
            }],
        };
    };

    let mut primary = match scraper.search_songs_in_english(&prepared.query).await {
        Ok(hits) => select_from_songs_results(source, &prepared, hits, clean_only),
        Err(err) => {
            let msg = format!("YouTube Music English Songs search failed: {err}");
            return AeriResolutionOutcome {
                prepared: Some(prepared),
                search_language: "en",
                total_parsed: 0,
                candidates: Vec::new(),
                selected: None,
                selected_rank: None,
                failure_reason: Some(msg.clone()),
                logs: vec![AeriLogEntry {
                    is_warning: true,
                    summary: "YouTube Music Songs search request failed".to_string(),
                    detail: format!(
                        "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Resolver: Aeri Songs search | {msg}"
                    ),
                }],
            };
        }
    };

    if let Some(ref sel) = primary.selected {
        primary.logs.push(AeriLogEntry {
            is_warning: false,
            summary: format!("DirectYouTubeAeri decision: Auto-approved '{}'", sel.title),
            detail: format!(
                "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Resolver: Aeri Songs search | Query: {} | Search results parsed: {} (inspected first {}) | Selected: {} | Validation: Passed | Decision: Auto-approved",
                prepared.query,
                primary.total_parsed,
                AERI_FIRST_PAGE_CANDIDATE_LIMIT.min(primary.total_parsed),
                sel.title
            ),
        });
        return primary;
    }

    // Controlled single alternate query ONLY for exact neutral `(Original Mix)` / `[Original Mix]` titles.
    let Some(alt_query) = build_original_mix_alternate_query(&prepared) else {
        return primary;
    };

    let mut logs = primary.logs;
    logs.push(AeriLogEntry {
        is_warning: false,
        summary: format!("Trying controlled Original Mix alternate query: '{alt_query}'"),
        detail: format!(
            "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Resolver: Aeri Songs search | Primary query '{}' returned {} result(s) with no valid match in first {}; trying canonical query '{}' once",
            prepared.query,
            primary.total_parsed,
            AERI_FIRST_PAGE_CANDIDATE_LIMIT.min(primary.total_parsed),
            alt_query
        ),
    });

    match scraper.search_songs_in_english(&alt_query).await {
        Ok(alt_hits) => {
            let mut alt_prepared = prepared.clone();
            alt_prepared.query = alt_query.clone();
            // Validate strictly against the original prepared metadata fields (only `query` differs
            // for accurate logging), preserving Original Mix canonical 5s tolerance and all checks.
            let mut alt_outcome =
                select_from_songs_results(source, &alt_prepared, alt_hits, clean_only);
            logs.extend(alt_outcome.logs.drain(..));
            if let Some(ref sel) = alt_outcome.selected {
                logs.push(AeriLogEntry {
                    is_warning: false,
                    summary: format!("DirectYouTubeAeri decision: Auto-approved '{}'", sel.title),
                    detail: format!(
                        "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Resolver: Aeri Songs search | Query: {} | Search results parsed: {} (inspected first {}) | Selected: {} | Validation: Passed | Decision: Auto-approved",
                        alt_query,
                        alt_outcome.total_parsed,
                        AERI_FIRST_PAGE_CANDIDATE_LIMIT.min(alt_outcome.total_parsed),
                        sel.title
                    ),
                });
                alt_outcome.prepared = Some(alt_prepared);
                alt_outcome.logs = logs;
                return alt_outcome;
            }
            // Keep alternate candidates if non-empty, otherwise fall back to primary candidates for review.
            if alt_outcome.candidates.is_empty() && !primary.candidates.is_empty() {
                alt_outcome.candidates = primary.candidates;
                alt_outcome.total_parsed = primary.total_parsed;
            }
            alt_outcome.prepared = Some(alt_prepared);
            alt_outcome.logs = logs;
            alt_outcome
        }
        Err(err) => {
            logs.push(AeriLogEntry {
                is_warning: true,
                summary: "Controlled Original Mix alternate query failed".to_string(),
                detail: format!("Query '{alt_query}' failed: {err}"),
            });
            primary.logs = logs;
            primary
        }
    }
}

/// Apply an `AeriResolutionOutcome` directly to a `TrackJob` for Audio-mode YouTube entries.
/// Returns `true` when the job is authorized & `Ready` for download, or `false` when held in
/// `NeedsReview` with exact predicate diagnostics.
pub fn apply_resolved_song_to_job(
    job: &mut TrackJob,
    outcome: &AeriResolutionOutcome,
    orig_vid: Option<&str>,
    orig_mvt: &str,
    orig_thumb: Option<String>,
    src_url: &str,
    allow_fallback: bool,
) -> bool {
    let orig_music_url = orig_vid
        .map(as_music_track_url)
        .unwrap_or_else(|| src_url.to_string());
    let orig_media_class = classify_music_media(orig_mvt, false, false);
    let parsed_artist = outcome
        .prepared
        .as_ref()
        .and_then(|p| p.artist_credits.first().map(|a| a.name.clone()))
        .unwrap_or_else(|| job.track.effective_primary_artist());
    let parsed_artists = outcome
        .prepared
        .as_ref()
        .map(|p| p.artist_credits.iter().map(|a| a.name.clone()).collect())
        .unwrap_or_default();

    let fallback_cand = MatchCandidate {
        url: orig_music_url,
        title: format!("{} [Fallback: YouTube Video]", job.track.title),
        artist: (!parsed_artist.is_empty()).then_some(parsed_artist),
        artists: parsed_artists,
        uploader: job.track.channel_name.clone().unwrap_or_default(),
        channel: job.track.channel_name.clone().unwrap_or_default(),
        duration_seconds: job.track.duration_seconds,
        provider: "youtube_fallback".into(),
        thumbnail_url: orig_thumb,
        is_authorized_source: false,
        authorization_basis: "fallback_youtube_video".into(),
        confidence: 0.45,
        music_video_type: (!orig_mvt.is_empty()).then_some(orig_mvt.to_string()),
        media_class: orig_media_class,
        source_provenance: "youtube_original_upload".into(),
        is_fallback_source: true,
        selection_note: Some(
            "Original YouTube video upload (not a verified Music catalogue song)".into(),
        ),
        catalogue_validation_passed: Some(false),
        catalogue_validation_reasons: vec![
            "Original YouTube video upload is a fallback source, not a verified YouTube Music catalogue song".into(),
        ],
        ..Default::default()
    };

    let mut all_candidates = outcome.candidates.clone();

    if let Some(mut song) = outcome.selected.clone() {
        let rank_1based = outcome.selected_rank.unwrap_or(0) + 1;
        let is_verified_atv = song.is_verified_atv();
        let class_label = if is_verified_atv {
            "Official Art Track (MUSIC_VIDEO_TYPE_ATV)"
        } else {
            "YTM Catalogue Song (Songs filter, MVT absent)"
        };
        let note = format!(
            "Selected {class_label} via Aeri-style Songs search (rank #{rank_1based} of {}): {}",
            AERI_FIRST_PAGE_CANDIDATE_LIMIT, song.url
        );

        song.is_authorized_source = true;
        song.is_fallback_source = false;
        song.selection_note = Some(note.clone());

        // Preserve raw source title in original_metadata before applying official song metadata.
        let original_title = job.track.title.clone();
        job.track
            .original_metadata
            .entry("source_title".to_string())
            .or_insert_with(|| Value::String(original_title));
        if let Some(vid) = orig_vid {
            job.track
                .original_metadata
                .entry("original_video_id".to_string())
                .or_insert_with(|| Value::String(vid.to_string()));
        }

        if !song.title.is_empty() {
            job.track.title = song.title.clone();
        }
        let credits = candidate_artist_credits(&song);
        if !credits.is_empty() {
            let clean_credits: Vec<ArtistCredit> = credits
                .into_iter()
                .filter_map(|c| {
                    let name = clean_topic_author(&c.name);
                    (!name.is_empty()).then_some(ArtistCredit { name, id: c.id })
                })
                .collect();
            if !clean_credits.is_empty() {
                job.track.primary_artist = clean_credits[0].name.clone();
                job.track.artists = clean_credits.iter().map(|c| c.name.clone()).collect();
                job.track.artist_credits = clean_credits;
            }
        }
        if let Some(ref alb) = song.album {
            if !alb.trim().is_empty() {
                job.track.album = Some(alb.clone());
            }
        }
        if let Some(dur) = song.duration_seconds {
            job.track.duration_seconds = Some(dur);
        }
        if let Some(art) = song
            .thumbnail_url
            .as_ref()
            .filter(|u| !is_ordinary_video_thumbnail_url(u))
        {
            job.track.artwork_url = Some(upgrade_ytm_square_artwork_url(art));
        }
        if let Some(song_vid) = extract_video_id_from_url(&song.url) {
            job.track.source_ids.insert("youtube".into(), song_vid);
        }
        // Preserve honest MVT status: never invent ATV when absent.
        job.track.video_type = song.music_video_type.clone();
        if song.is_explicit {
            job.track.is_explicit = Some(true);
        }

        all_candidates.push(fallback_cand);
        job.candidates = all_candidates;
        job.media_class = Some(song.media_class);
        job.matching_basis = song.matching_basis.clone();
        job.selected_candidate = Some(song);
        job.match_decision = MatchDecision::AutoApproved;
        job.user_authorized = true;
        job.source_kind = Some(if is_verified_atv {
            "ytm_atv".into()
        } else {
            "ytm_catalogue_song".into()
        });
        job.is_fallback_source = false;
        job.selection_note = Some(note);
        job.stages.matching = StageStatus::Done;
        job.stages.downloading = StageStatus::Ready;
        job.current_stage = "ready".into();
        job.error_message = None;
        return true;
    }

    let reason = outcome
        .failure_reason
        .clone()
        .unwrap_or_else(|| "No matching YouTube Music song was found.".to_string());
    let msg = format!(
        "{reason} Normal YouTube video upload is available only as an explicit fallback."
    );
    all_candidates.push(fallback_cand.clone());
    job.candidates = all_candidates;
    job.is_fallback_source = true;
    job.media_class = Some(orig_media_class);

    if allow_fallback {
        let mut fb = fallback_cand;
        fb.is_authorized_source = true;
        fb.thumbnail_url = None;
        job.selected_candidate = Some(fb);
        job.match_decision = MatchDecision::AutoApproved;
        job.user_authorized = true;
        job.source_kind = Some("fallback_video".into());
        job.matching_basis = Some("Explicit video fallback setting enabled".into());
        job.selection_note = Some(msg);
        job.stages.matching = StageStatus::Done;
        job.stages.downloading = StageStatus::Ready;
        job.current_stage = "ready".into();
        job.error_message = None;
        return true;
    }

    // Do not commit provisional artwork while awaiting review.
    job.artwork_status = "pending review (not committed)".into();
    job.selected_candidate = Some(fallback_cand);
    job.match_decision = if outcome.candidates.is_empty() {
        MatchDecision::NoMatch
    } else {
        MatchDecision::Ambiguous
    };
    job.stages.matching = StageStatus::NeedsReview;
    job.current_stage = "needs review (no Aeri same_song match)".into();
    job.source_kind = Some("fallback_pending_review".into());
    job.matching_basis = Some(reason);
    job.selection_note = Some(msg.clone());
    job.error_message = Some(msg);
    false
}

/// Extract ordered album songs from an Android VR InnerTube `next` response.
/// Returns `None` unless the playlist title identifies an album (`"Album..."`) and every
/// item in the queue parses cleanly with a valid video ID and non-empty title.
pub fn parse_album_queue_songs(payload: &Value) -> Option<Vec<AlbumQueueSong>> {
    let playlist = payload
        .get("contents")?
        .get("singleColumnWatchNextResults")?
        .get("playlist")?
        .get("playlist")?;
    let title = playlist.get("title").and_then(|v| v.as_str())?;
    if !title.starts_with(ALBUM_QUEUE_TITLE_PREFIX) {
        return None;
    }
    let contents = playlist.get("contents")?.as_array()?;
    if contents.is_empty() {
        return None;
    }
    let mut songs = Vec::with_capacity(contents.len());
    for entry in contents {
        let renderer = entry.get("playlistPanelVideoRenderer")?;
        let id = renderer.get("videoId").and_then(|v| v.as_str())?;
        if !is_valid_video_id(id) {
            return None;
        }
        let song_title = extract_json_text(renderer.get("title"))?;
        if song_title.is_empty() {
            return None;
        }
        let duration_seconds = extract_json_text(renderer.get("lengthText"))
            .and_then(|s| crate::text::parse_duration_text(&s));
        songs.push(AlbumQueueSong {
            id: id.to_string(),
            title: song_title,
            duration_seconds,
        });
    }
    Some(songs)
}

fn extract_json_text(node: Option<&Value>) -> Option<String> {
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

fn strip_trailing_guest_clause(title: &str) -> &str {
    let trimmed = title.trim_end();
    if let (Some(open), true) = (trimmed.rfind(['(', '[']), trimmed.ends_with([')', ']'])) {
        let inner = trimmed[open + 1..].to_lowercase();
        if inner.starts_with("feat") || inner.starts_with("ft.") {
            return trimmed[..open].trim_end();
        }
    }
    trimmed
}

/// Compare two album-row titles ignoring case, punctuation, spacing, and a trailing
/// `(feat. ...)` / `(ft. ...)` / `[featuring ...]` guest tag.
pub fn titles_match_ignoring_guests(a: &str, b: &str) -> bool {
    let na = normalize_words(strip_trailing_guest_clause(a));
    let nb = normalize_words(strip_trailing_guest_clause(b));
    !na.is_empty() && na == nb
}

/// Replace identified video rows inside an album tracklist with the corresponding songs
/// returned by the Android VR album queue.
///
/// Safeguards:
/// - Requires exact track-count alignment (`songs.len() == tracks.len()`).
/// - Modifies only indices listed in `video_indices` (never overwrites valid songs).
/// - Replaces an entry only when its title matches (ignoring trailing guest credits).
/// - Preserves the original video ID in `original_metadata["original_video_id"]`.
pub fn apply_album_song_swaps(
    tracks: &mut [TrackMetadata],
    video_indices: &[usize],
    songs: &[AlbumQueueSong],
) -> usize {
    if songs.len() != tracks.len() {
        return 0;
    }
    let mut swapped = 0usize;
    for &idx in video_indices {
        let (Some(track), Some(song)) = (tracks.get_mut(idx), songs.get(idx)) else {
            continue;
        };
        let current_vid = track
            .source_ids
            .get("youtube")
            .cloned()
            .or_else(|| {
                track
                    .source_url
                    .as_deref()
                    .and_then(extract_video_id_from_url)
            })
            .unwrap_or_default();
        if current_vid == song.id || !titles_match_ignoring_guests(&track.title, &song.title) {
            continue;
        }
        if !current_vid.is_empty() {
            track
                .original_metadata
                .entry("original_video_id".to_string())
                .or_insert_with(|| Value::String(current_vid));
        }
        track
            .source_ids
            .insert("youtube".to_string(), song.id.clone());
        track.source_url = Some(as_music_track_url(&song.id));
        track.duration_seconds = song.duration_seconds.or(track.duration_seconds);
        // Clear stale explicit-video MVT; InnerTube `next` will verify true song MVT honestly.
        track.video_type = None;
        track.provenance.insert(
            "album_queue_swap".to_string(),
            "android_vr_album_queue".to_string(),
        );
        swapped += 1;
    }
    swapped
}
