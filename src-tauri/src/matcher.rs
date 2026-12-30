//! Multi-signal candidate matching, official YouTube Music catalogue prioritization
//! (`OfficialArtTrack` > validated `YtmCatalogueSong` > other verified > explicit fallback video),
//! clean-room `same_song` / `qualifiers_agree` verification, and authorization classification.

use crate::constants::{DEFAULT_MATCH_AUTO_THRESHOLD, DEFAULT_MATCH_REVIEW_THRESHOLD};
use crate::models::{
    CatalogueValidationDiagnostics, MatchCandidate, MatchDecision, MusicMediaClass, TrackMetadata,
};
use crate::text::{
    clean_topic_author, extract_negative_terms, extract_qualifiers, has_collection_position_suffix,
    normalize_artist_for_compare, normalize_for_compare, normalize_source_track_title,
    normalize_whitespace, split_artist_credits, strip_feat_clause,
    strip_redundant_artist_prefixes, strip_video_noise, token_similarity,
};
use std::collections::{HashMap, HashSet};

const CC_HINTS: &[&str] = &["creative commons", "cc-by", "cc by", "public domain", "cc0"];
const AUTHORIZED_DOMAINS: &[&str] = &[
    "archive.org",
    "jamendo.com",
    "freemusicarchive.org",
    "commons.wikimedia.org",
];
const VIDEO_UPLOAD_HINTS: &[&str] = &[
    "official music video",
    "official video",
    "lyric video",
    "lyrics video",
    "visualizer",
    "music video",
];

/// Recording-variant tokens distinguishing remixes, live versions, edits, clean/explicit, etc.
/// Checked across the full title (not just bracketed segments) so `"Song | Acoustic"` is caught.
const VARIANT_TOKENS: &[&str] = &[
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
    "mashup",
    "rework",
    "bootleg",
    "edit",
    "clean",
    "explicit",
    "acapella",
    "dub",
    "vip",
    "tribute",
    "lofi",
    "radio",
];

/// Result of the strict clean-room `same_song` comparison.
#[derive(Debug, Clone)]
pub struct SameSongCheck {
    pub is_same: bool,
    pub reasons: Vec<String>,
    pub basis: String,
    pub diagnostics: CatalogueValidationDiagnostics,
}

fn has_valid_songs_filter_provenance(provenance: &str) -> bool {
    let trimmed = provenance.trim();
    !trimmed.is_empty() && trimmed.starts_with("ytm_songs_")
}

fn extract_variant_tokens(title: &str) -> HashSet<String> {
    let norm = normalize_for_compare(&normalize_source_track_title(title));
    let mut set: HashSet<String> = norm
        .split_whitespace()
        .map(|w| w.trim_matches('\''))
        .filter(|w| VARIANT_TOKENS.contains(w))
        .map(str::to_string)
        .collect();
    // Normalize common compound variants consistently.
    if norm.contains("speed up") || norm.contains("sped up") {
        set.insert("sped".to_string());
    }
    if norm.contains("slowed down") || norm.contains("slowed") {
        set.insert("slowed".to_string());
    }
    if norm.contains("a capella") || norm.contains("acapella") {
        set.insert("acapella".to_string());
    }
    if norm.contains("lo fi") || norm.contains("lofi") {
        set.insert("lofi".to_string());
    }
    set
}

fn strip_leading_artist(title: &str, artist_hints: &[String]) -> String {
    strip_redundant_artist_prefixes(title, artist_hints)
}

/// Extract balanced `(...)` and `[...]` qualifier segments normalized for comparison.
fn extract_bracket_qualifiers(title: &str) -> Vec<String> {
    let mut out = Vec::new();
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
                    let norm = normalize_for_compare(&buf);
                    if !norm.is_empty() {
                        out.push(norm);
                    }
                }
            }
            _ if depth > 0 => buf.push(ch),
            _ => {}
        }
    }
    out
}

fn is_harmless_qualifier(norm_q: &str) -> bool {
    let words: Vec<&str> = norm_q.split_whitespace().collect();
    if words.is_empty() {
        return true;
    }
    // Featured guest credit or soundtrack origin note
    if matches!(
        words[0],
        "feat" | "ft" | "featuring" | "with" | "from" | "avec" | "con" | "mit" | "com"
    ) {
        return true;
    }
    // Remaster label or pure year tag (e.g. "(2022)")
    if words.iter().any(|w| w.starts_with("remaster"))
        || words
            .iter()
            .all(|w| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit()))
    {
        return true;
    }
    // Pure video upload markers already irrelevant to recording identity
    matches!(
        norm_q,
        "official video"
            | "official music video"
            | "official audio"
            | "lyric video"
            | "lyrics video"
            | "lyrics"
            | "lyric"
            | "audio"
            | "visualizer"
            | "mv"
            | "hd"
            | "hq"
            | "4k"
    )
}

fn bracket_qualifier_diff(target_title: &str, candidate_title: &str) -> (bool, String) {
    let norm_a = normalize_source_track_title(target_title);
    let norm_b = normalize_source_track_title(candidate_title);
    let qa = extract_bracket_qualifiers(&norm_a);
    let qb = extract_bracket_qualifiers(&norm_b);
    let unmatched_a: Vec<String> = qa
        .iter()
        .filter(|q| !qb.contains(q) && !is_harmless_qualifier(q))
        .cloned()
        .collect();
    let unmatched_b: Vec<String> = qb
        .iter()
        .filter(|q| !qa.contains(q) && !is_harmless_qualifier(q))
        .cloned()
        .collect();
    if unmatched_a.is_empty() && unmatched_b.is_empty() {
        let detail = if qa.is_empty() && qb.is_empty() {
            "No qualifiers to compare".to_string()
        } else {
            format!("Qualifiers agree ({:?} vs {:?})", qa, qb)
        };
        return (true, detail);
    }
    let detail = match (unmatched_a.is_empty(), unmatched_b.is_empty()) {
        (false, false) => format!(
            "target has [{}], candidate has [{}]",
            unmatched_a.join(", "),
            unmatched_b.join(", ")
        ),
        (false, true) => format!("target has [{}], candidate missing it", unmatched_a.join(", ")),
        _ => format!("candidate has [{}], target missing it", unmatched_b.join(", ")),
    };
    (false, detail)
}

/// Clean-room check ensuring bracketed qualifiers on only one side do not alter recording identity.
/// Treats `[...]` and `(...)` equivalently with case/formatting normalization.
/// Allows featured-artist tags, origin notes (`from ...`), remasters, year tags, and video noise.
/// Rejects unmatched `(Clean)` vs `(Explicit)`, `(Radio Edit)`, `(7" Mix)`, `(Acoustic)`, `[Piano]`, etc.
pub fn qualifiers_agree(target_title: &str, candidate_title: &str) -> bool {
    bracket_qualifier_diff(target_title, candidate_title).0
}

fn core_base_title(title: &str, artist_hints: &[String]) -> String {
    let without_artist = strip_leading_artist(title, artist_hints);
    let no_feat = strip_feat_clause(&without_artist);
    // Remove bracketed segments and trailing pipe qualifiers (`Song | Official Video`).
    let mut cleaned = String::with_capacity(no_feat.len());
    let mut depth = 0u32;
    for ch in no_feat.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' if depth > 0 => depth -= 1,
            _ if depth == 0 => cleaned.push(ch),
            _ => {}
        }
    }
    let before_pipe = cleaned.split('|').next().unwrap_or(&cleaned);
    normalize_whitespace(&normalize_for_compare(before_pipe))
}

fn collect_target_artists(track: &TrackMetadata) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    if !track.primary_artist.trim().is_empty() {
        raw.push(track.primary_artist.clone());
    }
    for a in &track.artists {
        if !a.trim().is_empty() {
            raw.push(a.clone());
        }
    }
    if raw.is_empty() {
        if let Some(ref ch) = track.channel_name {
            if !ch.trim().is_empty() {
                raw.push(ch.clone());
            }
        }
    }
    let mut out = Vec::new();
    for entry in raw {
        for part in split_artist_credits(&entry) {
            let norm = normalize_artist_for_compare(&part);
            if !norm.is_empty() && norm != "unknown artist" && !out.contains(&norm) {
                out.push(norm);
            }
        }
    }
    out
}

fn collect_candidate_artists(cand: &MatchCandidate) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    for a in &cand.artists {
        if !a.trim().is_empty() {
            raw.push(a.clone());
        }
    }
    if let Some(ref a) = cand.artist {
        if !a.trim().is_empty() {
            raw.push(a.clone());
        }
    }
    if raw.is_empty() {
        if !cand.uploader.trim().is_empty() {
            raw.push(cand.uploader.clone());
        }
        if !cand.channel.trim().is_empty() {
            raw.push(cand.channel.clone());
        }
    }
    let mut out = Vec::new();
    for entry in raw {
        for part in split_artist_credits(&entry) {
            let norm = normalize_artist_for_compare(&part);
            if !norm.is_empty()
                && !matches!(
                    norm.as_str(),
                    "youtube music" | "youtube music song" | "youtube music art track"
                )
                && !out.contains(&norm)
            {
                out.push(norm);
            }
        }
    }
    out
}

fn artists_match(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    token_similarity(a, b) >= 0.86
}

/// Independent clean-room `same_song` verification modeled after catalogue-matching invariants:
/// 1. Candidate must NOT be an explicit video (`OMV`, `UGC`, `OFFICIAL_SOURCE_MUSIC`).
/// 2. Base title matches after normalizing trailing collection metadata, artist prefixes, video noise, and feat clauses.
/// 3. Recording variants match across the FULL normalized title (no remix/live/acoustic/clean mismatch).
/// 4. Bracketed qualifiers agree (`[Piano]` == `(piano)`, only harmless guest/origin/remaster/year tags may differ).
/// 5. Primary artist AND credited target artists match candidate artists (prevents guest-only collision).
/// 6. Duration fits using asymmetric video-to-song tolerance when upgrading a video upload.
pub fn same_song_check(
    track: &TrackMetadata,
    cand: &MatchCandidate,
    allow_video_duration_drift: bool,
) -> SameSongCheck {
    let mut reasons = Vec::new();

    if cand.is_explicit_video() {
        let mvt_label = cand.music_video_type.as_deref().unwrap_or("explicit video");
        reasons.push(format!(
            "Candidate is explicitly classified as a video ({mvt_label}), not a song"
        ));
    }

    let target_artist_hints: Vec<String> = collect_target_artists(track);
    let cand_artist_hints: Vec<String> = collect_candidate_artists(cand);

    let collection_suffix_stripped = has_collection_position_suffix(&track.title);
    let normalized_source_title = normalize_source_track_title(&track.title);
    let normalized_cand_title = normalize_source_track_title(&cand.title);

    let target_clean_title = strip_leading_artist(&normalized_source_title, &target_artist_hints);
    let cand_clean_title = strip_leading_artist(&normalized_cand_title, &cand_artist_hints);

    let target_base = core_base_title(&target_clean_title, &target_artist_hints);
    let cand_base = core_base_title(&cand_clean_title, &cand_artist_hints);
    if target_base.is_empty() || cand_base.is_empty() {
        reasons.push("Missing normalized title".to_string());
    } else if target_base != cand_base {
        reasons.push(format!(
            "Normalized title mismatch ('{target_base}' vs '{cand_base}')"
        ));
    }

    let target_variants = extract_variant_tokens(&target_clean_title);
    let cand_variants = extract_variant_tokens(&cand_clean_title);
    let variant_ok = target_variants == cand_variants;
    let variant_detail = if variant_ok {
        if target_variants.is_empty() {
            "No conflicting recording-variant tokens".to_string()
        } else {
            let mut v: Vec<String> = target_variants.iter().cloned().collect();
            v.sort();
            format!("Matching recording variants: [{}]", v.join(", "))
        }
    } else {
        let mut extra_t: Vec<String> = target_variants
            .difference(&cand_variants)
            .cloned()
            .collect();
        let mut extra_c: Vec<String> = cand_variants
            .difference(&target_variants)
            .cloned()
            .collect();
        extra_t.sort();
        extra_c.sort();
        let detail = match (extra_t.is_empty(), extra_c.is_empty()) {
            (false, false) => format!(
                "expected [{}], candidate has [{}]",
                extra_t.join(", "),
                extra_c.join(", ")
            ),
            (false, true) => format!("candidate is missing [{}]", extra_t.join(", ")),
            _ => format!("candidate adds [{}]", extra_c.join(", ")),
        };
        reasons.push(format!("Recording variant mismatch ({detail})"));
        detail
    };

    let (qual_ok, qual_detail) = bracket_qualifier_diff(&target_clean_title, &cand_clean_title);
    if !qual_ok {
        reasons.push(format!("Bracketed qualifier mismatch ({qual_detail})"));
    }

    // Artist verification: primary artist must match (prevents guest-only match on another song),
    // and every credited artist on the target must appear on the candidate.
    let mut artist_ok = true;
    let artist_detail;
    if target_artist_hints.is_empty() {
        artist_ok = false;
        artist_detail = "Target artist missing".to_string();
        reasons.push(artist_detail.clone());
    } else if cand_artist_hints.is_empty() {
        artist_ok = false;
        artist_detail = "Candidate artist missing".to_string();
        reasons.push(artist_detail.clone());
    } else {
        let primary_ok = cand_artist_hints
            .iter()
            .any(|ca| artists_match(&target_artist_hints[0], ca));
        if !primary_ok {
            artist_ok = false;
            reasons.push(format!(
                "Primary artist mismatch ('{}' not credited on candidate)",
                target_artist_hints[0]
            ));
        }
        let all_credited = target_artist_hints
            .iter()
            .all(|ta| cand_artist_hints.iter().any(|ca| artists_match(ta, ca)));
        if !all_credited {
            artist_ok = false;
            reasons.push("Not all credited artists match candidate".to_string());
        }
        artist_detail = if artist_ok {
            format!(
                "Artists match ({} vs {})",
                target_artist_hints.join(", "),
                cand_artist_hints.join(", ")
            )
        } else {
            format!(
                "Artist mismatch (target: [{}] vs candidate: [{}])",
                target_artist_hints.join(", "),
                cand_artist_hints.join(", ")
            )
        };
    }

    // Duration compatibility
    let mut duration_ok = true;
    let mut duration_diff: Option<f64> = None;
    let duration_detail = match (track.duration_seconds, cand.duration_seconds) {
        (Some(v), Some(s)) if v > 0.0 && s > 0.0 => {
            let diff = (v - s).abs();
            duration_diff = Some((diff * 100.0).round() / 100.0);
            if allow_video_duration_drift {
                // Asymmetric tolerance for video uploads (may include intros/outros or be shortened cuts).
                let pad = 30.0_f64.max(v / 5.0);
                if !(s + pad >= v && s <= v * 2.0) {
                    duration_ok = false;
                    let msg = format!(
                        "Incompatible duration (target {v:.0}s vs candidate {s:.0}s, diff {diff:.1}s)"
                    );
                    reasons.push(msg.clone());
                    msg
                } else {
                    format!("Duration compatible (target {v:.0}s vs candidate {s:.0}s, diff {diff:.1}s)")
                }
            } else if diff > 25.0 {
                duration_ok = false;
                let msg = format!("Duration mismatch too large ({diff:.1}s difference)");
                reasons.push(msg.clone());
                msg
            } else {
                format!("Duration compatible (target {v:.0}s vs candidate {s:.0}s, diff {diff:.1}s)")
            }
        }
        (Some(_), None) if allow_video_duration_drift => {
            duration_ok = false;
            let msg = "Candidate duration missing (cannot confirm same recording)".to_string();
            reasons.push(msg.clone());
            msg
        }
        _ => "Duration not available on one or both sides".to_string(),
    };

    let is_same = reasons.is_empty();
    let basis = if is_same {
        match cand.media_class {
            MusicMediaClass::OfficialArtTrack => {
                "Verified ATV Art Track — title, artists, recording variant, qualifiers, and duration agree"
                    .to_string()
            }
            MusicMediaClass::YtmCatalogueSong => {
                "Validated YouTube Music Songs-filter result (MVT absent) — title, artists, recording variant, qualifiers, and duration agree"
                    .to_string()
            }
            _ => "Independent song metadata match".to_string(),
        }
    } else {
        reasons.join("; ")
    };

    let candidate_artist_display = if !cand.artists.is_empty() {
        cand.artists.join(", ")
    } else if let Some(ref a) = cand.artist {
        a.clone()
    } else if !cand.uploader.is_empty() {
        cand.uploader.clone()
    } else {
        cand.channel.clone()
    };

    let title_ok = !target_base.is_empty() && !cand_base.is_empty() && target_base == cand_base;
    let title_detail = if title_ok {
        format!("Base titles match ('{target_base}')")
    } else if target_base.is_empty() || cand_base.is_empty() {
        "Missing normalized title".to_string()
    } else {
        format!("Base title mismatch ('{target_base}' vs '{cand_base}')")
    };

    let diagnostics = CatalogueValidationDiagnostics {
        original_source_title: track.title.clone(),
        normalized_source_title,
        parsed_artist: track.effective_primary_artist(),
        known_source_artists: target_artist_hints.clone(),
        parsed_title: target_clean_title,
        candidate_title: cand.title.clone(),
        candidate_artist: candidate_artist_display,
        inferred_title_prefix: None,
        inferred_prefix_evidence: None,
        target_duration_seconds: track.duration_seconds,
        candidate_duration_seconds: cand.duration_seconds,
        duration_diff_seconds: duration_diff,
        normalized_target_base_title: target_base,
        normalized_candidate_base_title: cand_base,
        title_validation_passed: title_ok,
        title_validation_detail: title_detail,
        artist_validation_passed: artist_ok,
        artist_validation_detail: artist_detail,
        qualifier_validation_passed: qual_ok,
        qualifier_validation_detail: qual_detail,
        variant_validation_passed: variant_ok,
        variant_validation_detail: variant_detail,
        duration_validation_passed: duration_ok,
        duration_validation_detail: duration_detail,
        source_classification: cand.media_class.as_str().to_string(),
        source_provenance: cand.source_provenance.clone(),
        collection_suffix_stripped,
        validation_passed: is_same,
        final_decision: if is_same {
            "AUTO-APPROVED".to_string()
        } else {
            "REJECTED".to_string()
        },
        rejection_reason: (!is_same).then(|| reasons.join("; ")),
    };

    SameSongCheck {
        is_same,
        reasons,
        basis,
        diagnostics,
    }
}

/// Original Spotify-to-YouTube Music search query builder restored from commit `3bd8d3c`.
/// Uses structured Spotify artist and title metadata without Aeri video-title cleanup,
/// collection-position suffix stripping, or `Original Mix` stripping.
pub fn build_spotify_ytm_query(primary_artist: &str, raw_title: &str) -> String {
    let clean_artist = clean_topic_author(primary_artist);
    let clean_title = strip_feat_clause(&strip_video_noise(raw_title));

    if let Some((left, right)) = clean_title.split_once(" - ") {
        let l = left.trim();
        let r = right.trim();
        if !r.is_empty() && (clean_artist.is_empty() || token_similarity(&clean_artist, l) >= 0.65)
        {
            let effective_artist = if clean_artist.is_empty() {
                clean_topic_author(l)
            } else {
                clean_artist.clone()
            };
            return normalize_whitespace(&format!("{effective_artist} {r}"));
        }
    }
    normalize_whitespace(&format!("{clean_artist} {clean_title}"))
}

/// Restored original Spotify-to-YouTube Music matcher (from commit `3bd8d3c`).
///
/// Strictly independent of the direct-YouTube Aeri resolver:
/// - Does NOT call `same_song()`, `qualifiers_agree()`, `VARIANT_TOKENS`, or `prepare_aeri_source()`.
/// - Does NOT apply Aeri's first-five candidate cap or `Original Mix` compatibility rule.
/// - Retains post-`3bd8d3c` reliability improvements: honest `MusicMediaClass` preservation
///   (`OfficialArtTrack` vs `YtmCatalogueSong` vs explicit video/unknown) without falsely labeling
///   missing-MVT rows as ATV.
pub struct SpotifyLegacyMatcher {
    pub auto_threshold: f64,
    pub review_threshold: f64,
}

impl Default for SpotifyLegacyMatcher {
    fn default() -> Self {
        Self {
            auto_threshold: DEFAULT_MATCH_AUTO_THRESHOLD,
            review_threshold: DEFAULT_MATCH_REVIEW_THRESHOLD,
        }
    }
}

impl SpotifyLegacyMatcher {
    pub fn new(auto_threshold: f64, review_threshold: f64) -> Self {
        Self {
            auto_threshold,
            review_threshold,
        }
    }

    pub fn score_candidate(&self, track: &TrackMetadata, mut cand: MatchCandidate) -> MatchCandidate {
        let mut breakdown = HashMap::new();
        let mut warnings = Vec::new();
        let mut rejections = Vec::new();

        let cleaned_cand_title = strip_video_noise(&cand.title);
        let target_title = strip_video_noise(&track.title);
        let target_artist = track.effective_primary_artist();

        // 1. Title similarity (exact 3bd8d3c behavior)
        let mut target_title_only = target_title.as_str();
        if let Some((left, right)) = target_title.split_once(" - ") {
            if target_artist != "Unknown Artist" && token_similarity(&target_artist, left) >= 0.65 {
                target_title_only = right.trim();
            }
        }
        let mut cand_title_only = cleaned_cand_title.as_str();
        if let Some((left, right)) = cleaned_cand_title.split_once(" - ") {
            if target_artist != "Unknown Artist" && token_similarity(&target_artist, left) >= 0.65 {
                cand_title_only = right.trim();
            }
        }
        let title_sim = token_similarity(target_title_only, cand_title_only)
            .max(token_similarity(target_title_only, &cleaned_cand_title) * 0.96)
            .max(token_similarity(
                &strip_feat_clause(target_title_only),
                &strip_feat_clause(cand_title_only),
            ));
        breakdown.insert("title".into(), round3(title_sim));

        // 2. Artist / Channel / Uploader similarity (exact 3bd8d3c behavior)
        let mut artist_sources: Vec<String> = vec![
            cand.artist.clone().unwrap_or_default(),
            cand.uploader.clone(),
            cand.channel.clone(),
        ];
        if let Some((left, _)) = cleaned_cand_title.split_once(" - ") {
            artist_sources.push(left.to_string());
        }
        let mut expanded_sources = Vec::new();
        for s in &artist_sources {
            let cleaned = s.replace(" - Topic", "").replace("VEVO", "");
            expanded_sources.push(cleaned.clone());
            for part in cleaned.split([',', '&']) {
                let p = part.trim();
                if !p.is_empty() {
                    expanded_sources.push(p.to_string());
                }
            }
        }
        let mut artist_sim = expanded_sources
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| token_similarity(&target_artist, s))
            .fold(0.0_f64, f64::max);
        if target_artist != "Unknown Artist"
            && normalize_for_compare(&cleaned_cand_title)
                .contains(&normalize_for_compare(&target_artist))
        {
            artist_sim = artist_sim.max(0.88);
        }
        breakdown.insert("artist".into(), round3(artist_sim));

        // 3. Uploader / Catalogue authority (3bd8d3c + honest YtmCatalogueSong awareness)
        let is_atv = cand.is_verified_atv();
        let is_cat_song = cand.media_class == MusicMediaClass::YtmCatalogueSong;
        let is_omv_or_ugc = cand.is_explicit_video();
        let uploader_low = format!("{} {}", cand.uploader, cand.channel).to_lowercase();
        let raw_title_low = cand.title.to_lowercase();
        let looks_like_video_upload = VIDEO_UPLOAD_HINTS.iter().any(|h| raw_title_low.contains(h));

        let authority_bonus = if is_atv {
            1.0
        } else if is_cat_song {
            0.94
        } else if uploader_low.contains(" - topic") && !looks_like_video_upload {
            0.94
        } else if is_omv_or_ugc || looks_like_video_upload {
            0.30
        } else if uploader_low.contains("vevo") || uploader_low.contains("official") {
            0.65
        } else if target_artist != "Unknown Artist"
            && normalize_for_compare(&uploader_low).contains(&normalize_for_compare(&target_artist))
        {
            0.72
        } else {
            0.35
        };
        breakdown.insert("uploader_authority".into(), round3(authority_bonus));

        // 4. Duration match (exact 3bd8d3c thresholds for structured Spotify durations)
        let mut dur_score = 0.65;
        if let (Some(td), Some(cd)) = (track.duration_seconds, cand.duration_seconds) {
            let delta = (td - cd).abs();
            if delta <= 2.0 {
                dur_score = 1.0;
            } else if delta <= 5.0 {
                dur_score = 0.90;
            } else if delta <= 12.0 {
                dur_score = 0.62;
            } else if delta <= 25.0 {
                dur_score = 0.30;
                warnings.push(format!("Noticeable duration mismatch ({delta:.1}s)"));
            } else {
                dur_score = 0.0;
                rejections.push(format!(
                    "Duration mismatch too large ({delta:.1}s difference)"
                ));
            }
        } else if cand.duration_seconds.is_none() {
            warnings.push("Candidate duration unavailable".to_string());
        }
        breakdown.insert("duration".into(), round3(dur_score));

        // 5. Album match (exact 3bd8d3c behavior)
        let mut album_score = 0.55;
        if let (Some(ta), Some(ca)) = (&track.album, &cand.album) {
            album_score = token_similarity(ta, ca);
            if album_score < 0.40 {
                warnings.push(format!("Album mismatch: expected '{ta}', got '{ca}'"));
            }
        }
        breakdown.insert("album".into(), round3(album_score));

        // 6. Musical qualifier / version parity (exact 3bd8d3c logic — NO Aeri VARIANT_TOKENS/qualifiers_agree)
        let target_quals = extract_qualifiers(&track.title);
        let cand_quals = extract_qualifiers(&cand.title);
        let version_score = if !target_quals.is_empty() {
            let matched: HashSet<_> = target_quals.intersection(&cand_quals).cloned().collect();
            if matched.len() == target_quals.len() {
                1.0
            } else if !matched.is_empty() {
                let mut missing: Vec<String> =
                    target_quals.difference(&cand_quals).cloned().collect();
                missing.sort();
                warnings.push(format!(
                    "Partial qualifier match (missing: {})",
                    missing.join(", ")
                ));
                0.65
            } else {
                let mut missing: Vec<String> = target_quals.iter().cloned().collect();
                missing.sort();
                warnings.push(format!(
                    "Missing required qualifier(s): {}",
                    missing.join(", ")
                ));
                0.25
            }
        } else {
            let alt_set: HashSet<String> = [
                "live",
                "acoustic",
                "demo",
                "unplugged",
                "extended mix",
                "radio edit",
            ]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
            let mut extra: Vec<String> = cand_quals.intersection(&alt_set).cloned().collect();
            if !extra.is_empty() {
                extra.sort();
                warnings.push(format!(
                    "Candidate appears to be alternate version: {}",
                    extra.join(", ")
                ));
                0.30
            } else {
                0.90
            }
        };
        breakdown.insert("version".into(), round3(version_score));

        // 7. Negative marker penalty (exact 3bd8d3c behavior)
        let target_neg = extract_negative_terms(&track.title);
        let cand_neg = extract_negative_terms(&cand.title);
        let mut unexpected: Vec<String> = cand_neg.difference(&target_neg).cloned().collect();
        let mut penalty = if !unexpected.is_empty() {
            unexpected.sort();
            let p = (0.35 * unexpected.len() as f64).min(0.55);
            rejections.push(format!(
                "Unwanted version marker(s): {}",
                unexpected.join(", ")
            ));
            p
        } else {
            0.0
        };

        if !(is_atv || is_cat_song) && (is_omv_or_ugc || looks_like_video_upload) {
            penalty += 0.14;
            warnings.push(
                "Ordinary video upload (not an official YouTube Music Art Track)".to_string(),
            );
        }
        if let Some(cd) = cand.duration_seconds {
            if cd > 900.0 && track.duration_seconds.is_none_or(|td| td < 600.0) {
                penalty += 0.40;
                rejections.push("Candidate appears to be a compilation or long mix".to_string());
            }
        }
        breakdown.insert("penalty".into(), round3(-penalty));

        let catalogue_bonus = if is_atv && title_sim >= 0.80 && artist_sim >= 0.72 {
            0.06
        } else if is_cat_song && title_sim >= 0.80 && artist_sim >= 0.72 {
            0.04
        } else {
            0.0
        };
        breakdown.insert("atv_bonus".into(), round3(catalogue_bonus));

        let raw_score = 0.34 * title_sim
            + 0.24 * artist_sim
            + 0.16 * dur_score
            + 0.10 * version_score
            + 0.08 * authority_bonus
            + 0.08 * album_score
            + catalogue_bonus
            - penalty;
        let confidence = raw_score.clamp(0.0, 1.0);

        let lic_low = cand.license.as_deref().unwrap_or("").to_lowercase();
        let url_low = cand.url.to_lowercase();
        let is_cc = CC_HINTS.iter().any(|h| lic_low.contains(h));
        let is_auth_domain = AUTHORIZED_DOMAINS.iter().any(|d| url_low.contains(d));
        let auth_basis = if cand.is_authorized_source {
            if cand.authorization_basis.is_empty() {
                "user_authorized".to_string()
            } else {
                cand.authorization_basis.clone()
            }
        } else if is_atv {
            "ytmusic_atv_catalogue".to_string()
        } else if is_cat_song {
            "ytmusic_catalogue_song".to_string()
        } else if is_cc {
            cand.is_authorized_source = true;
            format!("license:{}", cand.license.as_deref().unwrap_or("CC"))
        } else if is_auth_domain {
            cand.is_authorized_source = true;
            "authorized_catalogue".to_string()
        } else {
            "unverified_discovery".to_string()
        };

        if cand.matching_basis.is_none() {
            cand.matching_basis = Some(if !rejections.is_empty() {
                rejections.join("; ")
            } else if is_atv {
                "Spotify legacy matcher — Official Art Track (MUSIC_VIDEO_TYPE_ATV)".to_string()
            } else if is_cat_song {
                format!(
                    "Spotify legacy matcher — YTM catalogue song (provenance: {})",
                    if cand.source_provenance.is_empty() {
                        "ytm_songs_filter"
                    } else {
                        &cand.source_provenance
                    }
                )
            } else {
                "Spotify legacy matcher — discovery match".to_string()
            });
        }

        cand.confidence = (confidence * 10000.0).round() / 10000.0;
        cand.score_breakdown = breakdown;
        cand.rejection_reasons = rejections;
        cand.warnings = warnings;
        cand.authorization_basis = auth_basis;
        cand
    }

    /// Evaluate candidates across the full search result list (NOT restricted to Aeri's first five).
    pub fn evaluate_candidates(
        &self,
        track: &TrackMetadata,
        candidates: Vec<MatchCandidate>,
    ) -> (Vec<MatchCandidate>, Option<MatchCandidate>, MatchDecision) {
        if candidates.is_empty() {
            return (Vec::new(), None, MatchDecision::NoMatch);
        }
        let mut scored: Vec<MatchCandidate> = candidates
            .into_iter()
            .map(|c| self.score_candidate(track, c))
            .collect();
        scored.sort_by(|a, b| {
            b.confidence
                .total_cmp(&a.confidence)
                .then_with(|| spotify_catalogue_tier(a).cmp(&spotify_catalogue_tier(b)))
                .then_with(|| a.search_rank.unwrap_or(999).cmp(&b.search_rank.unwrap_or(999)))
        });

        let top = scored[0].clone();
        if !top.rejection_reasons.is_empty() && top.confidence < self.auto_threshold {
            if top.confidence >= self.review_threshold {
                return (scored, Some(top), MatchDecision::Ambiguous);
            }
            return (scored, None, MatchDecision::Rejected);
        }

        if top.confidence >= self.auto_threshold {
            if scored.len() >= 2
                && (top.confidence - scored[1].confidence) < 0.04
                && scored[1].confidence >= self.review_threshold
                && spotify_catalogue_tier(&top) == spotify_catalogue_tier(&scored[1])
            {
                if let (Some(d1), Some(d2)) = (top.duration_seconds, scored[1].duration_seconds) {
                    if (d1 - d2).abs() > 8.0 {
                        let mut warned = top;
                        warned.warnings.push(
                            "Near-tie with another candidate of different duration — manual review recommended.".to_string(),
                        );
                        scored[0] = warned.clone();
                        return (scored, Some(warned), MatchDecision::Ambiguous);
                    }
                }
            }
            return (scored, Some(top), MatchDecision::AutoApproved);
        }

        if top.confidence >= self.review_threshold {
            return (scored, Some(top), MatchDecision::Ambiguous);
        }
        (scored, None, MatchDecision::Rejected)
    }
}

fn spotify_catalogue_tier(c: &MatchCandidate) -> u8 {
    if c.is_verified_atv() {
        0
    } else if c.media_class == MusicMediaClass::YtmCatalogueSong {
        1
    } else {
        2
    }
}

pub struct CandidateMatcher {
    pub auto_threshold: f64,
    pub review_threshold: f64,
}

impl Default for CandidateMatcher {
    fn default() -> Self {
        Self {
            auto_threshold: DEFAULT_MATCH_AUTO_THRESHOLD,
            review_threshold: DEFAULT_MATCH_REVIEW_THRESHOLD,
        }
    }
}

impl CandidateMatcher {
    pub fn new(auto_threshold: f64, review_threshold: f64) -> Self {
        Self {
            auto_threshold,
            review_threshold,
        }
    }

    pub fn score_candidate(&self, track: &TrackMetadata, cand: MatchCandidate) -> MatchCandidate {
        self.score_candidate_inner(track, cand, false)
    }

    /// Score candidates when upgrading a YouTube/OMV/UGC entry to its official YouTube Music song.
    /// Accepts verified `OfficialArtTrack` or validated `YtmCatalogueSong` while relaxing duration
    /// drift strictly against edited music videos.
    pub fn score_candidate_for_ytm_upgrade(
        &self,
        track: &TrackMetadata,
        cand: MatchCandidate,
    ) -> MatchCandidate {
        self.score_candidate_inner(track, cand, true)
    }

    fn score_candidate_inner(
        &self,
        track: &TrackMetadata,
        mut cand: MatchCandidate,
        allow_video_duration_drift: bool,
    ) -> MatchCandidate {
        let mut breakdown = HashMap::new();
        let mut warnings = Vec::new();
        let mut rejections = Vec::new();

        let target_artist_hints = collect_target_artists(track);
        let cand_artist_hints = collect_candidate_artists(&cand);
        let target_artist = track.effective_primary_artist();

        let normalized_source_title = normalize_source_track_title(&track.title);
        let normalized_cand_title = normalize_source_track_title(&cand.title);
        let cleaned_cand_title = strip_leading_artist(&normalized_cand_title, &cand_artist_hints);
        let target_title = strip_leading_artist(&normalized_source_title, &target_artist_hints);

        // 1. Title similarity (normalized, cleaned, and feat-stripped)
        let title_sim = token_similarity(&target_title, &cleaned_cand_title)
            .max(token_similarity(&target_title, &strip_video_noise(&normalized_cand_title)) * 0.96)
            .max(token_similarity(
                &strip_feat_clause(&target_title),
                &strip_feat_clause(&cleaned_cand_title),
            ));
        breakdown.insert("title".into(), round3(title_sim));

        // 2. Artist similarity — check credited primary artist first to stop guest-only hijacks!
        let mut artist_sim = 0.0_f64;
        if let Some(target_primary) = target_artist_hints.first() {
            let credited_sources: Vec<String> = if !cand_artist_hints.is_empty() {
                cand_artist_hints.clone()
            } else {
                vec![
                    normalize_artist_for_compare(&cand.uploader),
                    normalize_artist_for_compare(&cand.channel),
                ]
            };
            // Primary-artist match gets full credit; secondary-artist-only match is capped below threshold.
            if let Some(cand_primary) = credited_sources.first() {
                artist_sim = artist_sim.max(token_similarity(target_primary, cand_primary));
            }
            for ca in credited_sources.iter().skip(1) {
                if !ca.is_empty() && token_similarity(target_primary, ca) >= 0.86 {
                    // Co-artist credit is valid if primary or co-headliner appears in credited list.
                    artist_sim = artist_sim.max(0.92);
                }
            }
            // Reject when candidate artist list is present and target primary isn't credited at all.
            if artist_sim < 0.72 {
                let any_guest_hit = credited_sources
                    .iter()
                    .any(|ca| !ca.is_empty() && token_similarity(target_primary, ca) >= 0.70);
                if !any_guest_hit {
                    // Only check title for "Artist - Song" repost uploads when not already credited.
                    if let Some((left, _)) = strip_video_noise(&cand.title).split_once(" - ") {
                        let nl = normalize_artist_for_compare(left);
                        if !nl.is_empty() && token_similarity(target_primary, &nl) >= 0.86 {
                            artist_sim = artist_sim.max(0.84);
                        }
                    }
                }
            }
        } else if target_artist != "Unknown Artist" {
            artist_sim = token_similarity(&target_artist, &cand.uploader);
        }
        breakdown.insert("artist".into(), round3(artist_sim));

        // 3. Source / media class authority
        let is_atv = cand.is_verified_atv();
        let is_cat_song = cand.media_class == MusicMediaClass::YtmCatalogueSong;
        let is_explicit_video = cand.is_explicit_video();
        let uploader_low = format!("{} {}", cand.uploader, cand.channel).to_lowercase();
        let raw_title_low = cand.title.to_lowercase();
        let looks_like_video_upload = VIDEO_UPLOAD_HINTS.iter().any(|h| raw_title_low.contains(h));

        let authority_bonus = if is_atv {
            1.0
        } else if is_cat_song {
            0.96
        } else if uploader_low.contains(" - topic") && !looks_like_video_upload && !is_explicit_video
        {
            0.90
        } else if is_explicit_video || looks_like_video_upload {
            0.30
        } else if uploader_low.contains("vevo") || uploader_low.contains("official") {
            0.60
        } else if !target_artist_hints.is_empty()
            && normalize_artist_for_compare(&uploader_low).contains(&target_artist_hints[0])
        {
            0.68
        } else {
            0.35
        };
        breakdown.insert("uploader_authority".into(), round3(authority_bonus));

        // 4. Duration match (Aeri-inspired asymmetric tolerance when upgrading edited video -> song)
        let mut dur_score = 0.65;
        if let (Some(td), Some(cd)) = (track.duration_seconds, cand.duration_seconds) {
            let delta = (td - cd).abs();
            let fits_upgrade = {
                let pad = 30.0_f64.max(td / 5.0);
                cd + pad >= td && cd <= td * 2.0
            };
            if delta <= 2.0 {
                dur_score = 1.0;
            } else if delta <= 5.0 {
                dur_score = 0.90;
            } else if allow_video_duration_drift && (is_atv || is_cat_song) && fits_upgrade {
                dur_score = 0.85;
                warnings.push(format!(
                    "Catalogue song differs from video upload length by {delta:.0}s"
                ));
            } else if delta <= 12.0 {
                dur_score = 0.62;
                warnings.push(format!("Duration differs by {delta:.1}s"));
            } else if delta <= 25.0 {
                dur_score = 0.30;
                warnings.push(format!("Noticeable duration mismatch ({delta:.1}s)"));
            } else {
                dur_score = 0.0;
                rejections.push(format!(
                    "Duration mismatch too large ({delta:.1}s difference)"
                ));
            }
        } else if cand.duration_seconds.is_none() {
            warnings.push("Candidate duration unavailable".to_string());
        }
        breakdown.insert("duration".into(), round3(dur_score));

        // 5. Album match
        let mut album_score = 0.55;
        if let (Some(ta), Some(ca)) = (&track.album, &cand.album) {
            album_score = token_similarity(ta, ca);
            if album_score < 0.40 {
                warnings.push(format!("Album mismatch: expected '{ta}', got '{ca}'"));
            }
        }
        breakdown.insert("album".into(), round3(album_score));

        // 6. Musical qualifier / version parity & strict recording-variant check
        let target_quals = extract_qualifiers(&target_title);
        let cand_quals = extract_qualifiers(&cleaned_cand_title);
        let target_variants = extract_variant_tokens(&target_title);
        let cand_variants = extract_variant_tokens(&cleaned_cand_title);
        let variant_mismatch = target_variants != cand_variants;
        let bracket_mismatch = !qualifiers_agree(&target_title, &cleaned_cand_title);

        if variant_mismatch {
            let mut extra_c: Vec<String> =
                cand_variants.difference(&target_variants).cloned().collect();
            let mut extra_t: Vec<String> =
                target_variants.difference(&cand_variants).cloned().collect();
            extra_c.sort();
            extra_t.sort();
            let detail = match (extra_t.is_empty(), extra_c.is_empty()) {
                (false, false) => format!(
                    "expected [{}], candidate has [{}]",
                    extra_t.join(", "),
                    extra_c.join(", ")
                ),
                (false, true) => format!("candidate is missing [{}]", extra_t.join(", ")),
                _ => format!("candidate adds [{}]", extra_c.join(", ")),
            };
            rejections.push(format!("Recording variant mismatch: {detail}"));
        } else if bracket_mismatch {
            warnings.push("Bracketed title qualifier differs between target and candidate".into());
        }

        let version_score = if variant_mismatch {
            0.10
        } else if bracket_mismatch {
            0.40
        } else if !target_quals.is_empty() {
            let matched: HashSet<_> = target_quals.intersection(&cand_quals).cloned().collect();
            if matched.len() == target_quals.len() {
                1.0
            } else if !matched.is_empty() {
                let mut missing: Vec<String> =
                    target_quals.difference(&cand_quals).cloned().collect();
                missing.sort();
                warnings.push(format!(
                    "Partial qualifier match (missing: {})",
                    missing.join(", ")
                ));
                0.65
            } else {
                let mut missing: Vec<String> = target_quals.iter().cloned().collect();
                missing.sort();
                warnings.push(format!(
                    "Missing required qualifier(s): {}",
                    missing.join(", ")
                ));
                0.25
            }
        } else {
            0.95
        };
        breakdown.insert("version".into(), round3(version_score));

        // 7. Artist mismatch guard — high title similarity alone must NEVER override artist mismatch!
        if !target_artist_hints.is_empty() && artist_sim < 0.60 {
            rejections.push(format!(
                "Artist mismatch: expected '{}'",
                track.effective_primary_artist()
            ));
        }

        // 8. Negative marker penalty
        let target_neg = extract_negative_terms(&target_title);
        let cand_neg = extract_negative_terms(&cleaned_cand_title);
        let mut unexpected: Vec<String> = cand_neg.difference(&target_neg).cloned().collect();
        let mut penalty = if !unexpected.is_empty() {
            unexpected.sort();
            let p = (0.35 * unexpected.len() as f64).min(0.55);
            rejections.push(format!(
                "Unwanted version marker(s): {}",
                unexpected.join(", ")
            ));
            p
        } else {
            0.0
        };

        // Demote explicit videos & unverified video uploads in Audio mode
        if !(is_atv || is_cat_song) && (is_explicit_video || looks_like_video_upload) {
            penalty += 0.16;
            warnings.push(
                "Ordinary video upload (not a verified YouTube Music catalogue song)".to_string(),
            );
        }
        if let Some(cd) = cand.duration_seconds {
            if cd > 900.0 && track.duration_seconds.is_none_or(|td| td < 600.0) {
                penalty += 0.40;
                rejections.push("Candidate appears to be a compilation or long mix".to_string());
            }
        }
        breakdown.insert("penalty".into(), round3(-penalty));

        // Prioritize ATV slightly over missing-MVT YTM catalogue songs when core match agrees.
        let catalogue_bonus = if is_atv && title_sim >= 0.80 && artist_sim >= 0.72 {
            0.07
        } else if is_cat_song && title_sim >= 0.80 && artist_sim >= 0.72 {
            0.04
        } else {
            0.0
        };
        breakdown.insert("atv_bonus".into(), round3(catalogue_bonus));

        let raw_score = 0.34 * title_sim
            + 0.24 * artist_sim
            + 0.16 * dur_score
            + 0.10 * version_score
            + 0.08 * authority_bonus
            + 0.08 * album_score
            + catalogue_bonus
            - penalty;
        let confidence = raw_score.clamp(0.0, 1.0);

        let lic_low = cand.license.as_deref().unwrap_or("").to_lowercase();
        let url_low = cand.url.to_lowercase();
        let is_cc = CC_HINTS.iter().any(|h| lic_low.contains(h));
        let is_auth_domain = AUTHORIZED_DOMAINS.iter().any(|d| url_low.contains(d));
        let auth_basis = if cand.is_authorized_source {
            if cand.authorization_basis.is_empty() {
                "user_authorized".to_string()
            } else {
                cand.authorization_basis.clone()
            }
        } else if is_atv {
            "ytmusic_atv_catalogue".to_string()
        } else if is_cat_song {
            "ytmusic_catalogue_song".to_string()
        } else if is_cc {
            cand.is_authorized_source = true;
            format!("license:{}", cand.license.as_deref().unwrap_or("CC"))
        } else if is_auth_domain {
            cand.is_authorized_source = true;
            "authorized_catalogue".to_string()
        } else {
            "unverified_discovery".to_string()
        };

        if cand.matching_basis.is_none() {
            cand.matching_basis = Some(if !rejections.is_empty() {
                rejections.join("; ")
            } else if is_atv {
                "Official Art Track (MUSIC_VIDEO_TYPE_ATV)".to_string()
            } else if is_cat_song {
                format!(
                    "Songs-filter catalogue match (provenance: {})",
                    if cand.source_provenance.is_empty() {
                        "ytm_songs_filter"
                    } else {
                        &cand.source_provenance
                    }
                )
            } else {
                "Discovery match".to_string()
            });
        }

        cand.confidence = (confidence * 10000.0).round() / 10000.0;
        cand.score_breakdown = breakdown;
        cand.rejection_reasons = rejections;
        cand.warnings = warnings;
        cand.authorization_basis = auth_basis;
        cand
    }

    pub fn evaluate_candidates(
        &self,
        track: &TrackMetadata,
        candidates: Vec<MatchCandidate>,
    ) -> (Vec<MatchCandidate>, Option<MatchCandidate>, MatchDecision) {
        if candidates.is_empty() {
            return (Vec::new(), None, MatchDecision::NoMatch);
        }
        let mut scored: Vec<MatchCandidate> = candidates
            .into_iter()
            .map(|c| self.score_candidate(track, c))
            .collect();
        sort_scored_candidates(&mut scored);
        self.decide_from_scored(scored)
    }

    /// Evaluate candidates strictly for YouTube Music catalogue replacement.
    /// Separates metadata match score from independent strict validation eligibility.
    /// Priority order:
    /// 1. Verified `OfficialArtTrack` (`MUSIC_VIDEO_TYPE_ATV`) passing strict validation
    /// 2. Validated `YtmCatalogueSong` (dedicated Songs-filter result with valid `ytm_songs_*`
    ///    provenance, missing MVT, passing `same_song_check`)
    /// 3. Never silently auto-approves `OMV`, `UGC`, `Unknown`, or missing-provenance rows!
    /// Always records `catalogue_validation_passed`, `catalogue_validation_reasons`, and full
    /// `validation_diagnostics` on every candidate so review UIs never display misleading notes.
    pub fn evaluate_ytm_catalogue_upgrade(
        &self,
        track: &TrackMetadata,
        candidates: Vec<MatchCandidate>,
    ) -> (Vec<MatchCandidate>, Option<MatchCandidate>, MatchDecision) {
        self.evaluate_ytm_catalogue_upgrade_with_context(
            track,
            &track.title,
            &track.effective_primary_artist(),
            &normalize_source_track_title(&track.title),
            candidates,
        )
    }

    pub fn evaluate_ytm_catalogue_upgrade_with_context(
        &self,
        track: &TrackMetadata,
        original_source_title: &str,
        parsed_artist: &str,
        parsed_title: &str,
        candidates: Vec<MatchCandidate>,
    ) -> (Vec<MatchCandidate>, Option<MatchCandidate>, MatchDecision) {
        if candidates.is_empty() {
            return (Vec::new(), None, MatchDecision::NoMatch);
        }
        let mut scored: Vec<MatchCandidate> = candidates
            .into_iter()
            .map(|c| self.score_candidate_for_ytm_upgrade(track, c))
            .collect();

        let orig_has_suffix = has_collection_position_suffix(original_source_title);
        let orig_normalized = normalize_source_track_title(original_source_title);

        for c in &mut scored {
            let check = same_song_check(track, c, true);
            let mut val_reasons = check.reasons.clone();
            for r in &c.rejection_reasons {
                if !val_reasons.iter().any(|existing| existing == r) {
                    val_reasons.push(r.clone());
                }
            }

            let is_atv = c.is_verified_atv();
            let is_cat_song = c.media_class == MusicMediaClass::YtmCatalogueSong;
            let has_songs_prov = has_valid_songs_filter_provenance(&c.source_provenance);
            let title_sim = c.score_breakdown.get("title").copied().unwrap_or(0.0);
            let artist_sim = c.score_breakdown.get("artist").copied().unwrap_or(0.0);

            if is_atv {
                if c.is_fallback_source {
                    val_reasons.push("Marked as fallback source — requires explicit approval".to_string());
                }
            } else if is_cat_song {
                if c.is_explicit_video() {
                    // Already captured by same_song_check when explicit video MVT is present.
                } else if c.is_fallback_source {
                    val_reasons.push("Marked as fallback source — requires explicit approval".to_string());
                } else if !has_songs_prov {
                    val_reasons.push(
                        "Missing valid YouTube Music Songs-filter provenance — cannot auto-approve as catalogue song".to_string(),
                    );
                }
            } else if c.is_explicit_video() {
                // Already explained by same_song_check; do not duplicate.
            } else {
                val_reasons.push(
                    "Unverified source classification (unknown / unfiltered search result) — cannot auto-approve as catalogue song".to_string(),
                );
            }

            if val_reasons.is_empty() {
                let (min_title, min_artist, min_conf) = if is_atv {
                    (0.80, 0.72, (self.auto_threshold - 0.05).max(0.80))
                } else {
                    (0.85, 0.80, (self.auto_threshold - 0.05).max(0.82))
                };
                if title_sim < min_title {
                    val_reasons.push(format!(
                        "Normalized title score below catalogue threshold ({title_sim:.2} < {min_title:.2})"
                    ));
                }
                if artist_sim < min_artist {
                    val_reasons.push(format!(
                        "Artist score below catalogue threshold ({artist_sim:.2} < {min_artist:.2})"
                    ));
                }
                if c.confidence < min_conf {
                    val_reasons.push(format!(
                        "Overall match score below catalogue approval threshold ({:.0}% < {:.0}%)",
                        c.confidence * 100.0,
                        min_conf * 100.0
                    ));
                }
            }

            let passed = val_reasons.is_empty();
            let mut diag = check.diagnostics;
            diag.original_source_title = original_source_title.to_string();
            diag.normalized_source_title = orig_normalized.clone();
            if !parsed_artist.trim().is_empty() {
                diag.parsed_artist = parsed_artist.to_string();
            }
            if !parsed_title.trim().is_empty() {
                diag.parsed_title = parsed_title.to_string();
            }
            diag.collection_suffix_stripped = diag.collection_suffix_stripped || orig_has_suffix;
            diag.validation_passed = passed;
            diag.rejection_reason = (!passed).then(|| val_reasons.join("; "));

            c.catalogue_validation_passed = Some(passed);
            c.catalogue_validation_reasons = val_reasons.clone();
            c.validation_diagnostics = Some(diag);
            c.matching_basis = Some(if passed {
                check.basis
            } else {
                format!("Validation rejected: {}", val_reasons.join("; "))
            });
        }

        sort_catalogue_candidates(&mut scored);

        // Tier 1: Verified official ATV Art Track passing strict catalogue validation.
        if let Some(atv) = scored.iter().find(|c| {
            c.catalogue_validation_passed == Some(true)
                && c.is_verified_atv()
                && !c.is_fallback_source
        }).cloned() {
            return (scored, Some(atv), MatchDecision::AutoApproved);
        }

        // Tier 2: Validated Songs-filter catalogue song with absent MVT passing strict validation.
        if let Some(song) = scored.iter().find(|c| {
            c.catalogue_validation_passed == Some(true)
                && c.media_class == MusicMediaClass::YtmCatalogueSong
                && !c.is_explicit_video()
                && !c.is_fallback_source
        }).cloned() {
            return (scored, Some(song), MatchDecision::AutoApproved);
        }

        // Otherwise return Ambiguous / NoMatch so caller handles fallback explicitly (never silent!).
        let top = scored[0].clone();
        if top.confidence >= self.review_threshold {
            (scored, Some(top), MatchDecision::Ambiguous)
        } else {
            (scored, None, MatchDecision::NoMatch)
        }
    }

    fn decide_from_scored(
        &self,
        mut scored: Vec<MatchCandidate>,
    ) -> (Vec<MatchCandidate>, Option<MatchCandidate>, MatchDecision) {
        let top = scored[0].clone();
        if !top.rejection_reasons.is_empty() {
            if top.confidence >= self.review_threshold {
                return (scored, Some(top), MatchDecision::Ambiguous);
            }
            return (scored, None, MatchDecision::Rejected);
        }

        if top.confidence >= self.auto_threshold {
            if scored.len() >= 2
                && (top.confidence - scored[1].confidence) < 0.04
                && scored[1].confidence >= self.review_threshold
                && candidate_priority_tier(&top) == candidate_priority_tier(&scored[1])
            {
                if let (Some(d1), Some(d2)) = (top.duration_seconds, scored[1].duration_seconds) {
                    if (d1 - d2).abs() > 8.0 {
                        let mut warned = top;
                        warned.warnings.push(
                            "Near-tie with another candidate of different duration — manual review recommended.".to_string(),
                        );
                        scored[0] = warned.clone();
                        return (scored, Some(warned), MatchDecision::Ambiguous);
                    }
                }
            }
            return (scored, Some(top), MatchDecision::AutoApproved);
        }

        if top.confidence >= self.review_threshold {
            return (scored, Some(top), MatchDecision::Ambiguous);
        }
        (scored, None, MatchDecision::Rejected)
    }
}

fn candidate_priority_tier(c: &MatchCandidate) -> u8 {
    if c.is_verified_atv() {
        0
    } else if c.media_class == MusicMediaClass::YtmCatalogueSong {
        1
    } else if c.is_authorized_source {
        2
    } else if c.media_class == MusicMediaClass::OfficialMusicVideo {
        3
    } else {
        4
    }
}

fn sort_scored_candidates(scored: &mut [MatchCandidate]) {
    scored.sort_by(|a, b| {
        let a_ok = a.rejection_reasons.is_empty();
        let b_ok = b.rejection_reasons.is_empty();
        b_ok.cmp(&a_ok)
            .then_with(|| b.confidence.total_cmp(&a.confidence))
            .then_with(|| candidate_priority_tier(a).cmp(&candidate_priority_tier(b)))
            .then_with(|| a.search_rank.unwrap_or(999).cmp(&b.search_rank.unwrap_or(999)))
    });
}

fn sort_catalogue_candidates(scored: &mut [MatchCandidate]) {
    scored.sort_by(|a, b| {
        let a_passed = a.catalogue_validation_passed == Some(true);
        let b_passed = b.catalogue_validation_passed == Some(true);
        b_passed
            .cmp(&a_passed)
            .then_with(|| {
                if a_passed && b_passed {
                    candidate_priority_tier(a).cmp(&candidate_priority_tier(b))
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then_with(|| a.rejection_reasons.is_empty().cmp(&b.rejection_reasons.is_empty()).reverse())
            .then_with(|| b.confidence.total_cmp(&a.confidence))
            .then_with(|| candidate_priority_tier(a).cmp(&candidate_priority_tier(b)))
            .then_with(|| a.search_rank.unwrap_or(999).cmp(&b.search_rank.unwrap_or(999)))
    });
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approves_official_topic_match_and_rejects_karaoke() {
        let matcher = CandidateMatcher::new(0.90, 0.55);
        let track = TrackMetadata {
            title: "Cruel Summer".into(),
            primary_artist: "Taylor Swift".into(),
            artists: vec!["Taylor Swift".into()],
            album: Some("Lover".into()),
            duration_seconds: Some(178.0),
            ..Default::default()
        };
        let good = MatchCandidate {
            url: "https://music.youtube.com/watch?v=good1234567".into(),
            title: "Cruel Summer".into(),
            artist: Some("Taylor Swift".into()),
            artists: vec!["Taylor Swift".into()],
            uploader: "Taylor Swift - Topic".into(),
            channel: "Taylor Swift - Topic".into(),
            album: Some("Lover".into()),
            duration_seconds: Some(178.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            media_class: MusicMediaClass::OfficialArtTrack,
            ..Default::default()
        };
        let karaoke = MatchCandidate {
            url: "https://www.youtube.com/watch?v=karaoke1234".into(),
            title: "Cruel Summer (Karaoke Version)".into(),
            uploader: "Karaoke Channel".into(),
            channel: "Karaoke Channel".into(),
            duration_seconds: Some(178.0),
            ..Default::default()
        };
        let (scored, top, dec) = matcher.evaluate_candidates(&track, vec![karaoke, good]);
        assert_eq!(dec, MatchDecision::AutoApproved);
        assert!(top.unwrap().url.contains("good1234567"));
        assert!(!scored[1].rejection_reasons.is_empty());
    }

    #[test]
    fn upgrades_omv_music_video_to_official_atv_catalogue_track() {
        let matcher = CandidateMatcher::new(0.90, 0.55);
        let omv_track = TrackMetadata {
            title: "Timecop1983 - Back to You (feat. The Bad Dreamers) [OFFICIAL VIDEO]".into(),
            primary_artist: "Timecop1983".into(),
            artists: vec!["Timecop1983".into()],
            album: Some("Night Drive".into()),
            duration_seconds: Some(229.0),
            video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
            ..Default::default()
        };
        let omv_cand = MatchCandidate {
            url: "https://music.youtube.com/watch?v=oQH-vtz-ZKo".into(),
            title: "Timecop1983 - Back to You (feat. The Bad Dreamers) [OFFICIAL VIDEO]".into(),
            artist: Some("NewRetroWave".into()),
            uploader: "NewRetroWave".into(),
            duration_seconds: Some(229.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
            media_class: MusicMediaClass::OfficialMusicVideo,
            is_fallback_source: true,
            ..Default::default()
        };
        let atv_cand = MatchCandidate {
            url: "https://music.youtube.com/watch?v=QctPOiCkjt0".into(),
            title: "Back to You".into(),
            artist: Some("Timecop1983 & The Bad Dreamers".into()),
            artists: vec!["Timecop1983".into(), "The Bad Dreamers".into()],
            uploader: "Timecop1983 & The Bad Dreamers - Topic".into(),
            album: Some("Night Drive".into()),
            duration_seconds: Some(268.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            media_class: MusicMediaClass::OfficialArtTrack,
            is_fallback_source: false,
            ..Default::default()
        };
        let (_, selected, dec) =
            matcher.evaluate_ytm_catalogue_upgrade(&omv_track, vec![omv_cand, atv_cand]);
        assert_eq!(dec, MatchDecision::AutoApproved);
        assert!(selected.unwrap().url.contains("QctPOiCkjt0"));
    }

    #[test]
    fn accepts_validated_missing_mvt_songs_filter_result_without_faking_atv() {
        let matcher = CandidateMatcher::new(0.90, 0.55);
        let track = TrackMetadata {
            title: "One Last Dance".into(),
            primary_artist: "Marvel83'".into(),
            artists: vec!["Marvel83'".into()],
            album: Some("Arcade Dreams".into()),
            duration_seconds: Some(234.0),
            ..Default::default()
        };
        let cat_song = MatchCandidate {
            url: "https://music.youtube.com/watch?v=cat12345678".into(),
            title: "One Last Dance".into(),
            artist: Some("Marvel83’".into()), // curly apostrophe normalized cleanly
            artists: vec!["Marvel83’".into()],
            uploader: "Marvel83'".into(),
            album: Some("Arcade Dreams".into()),
            duration_seconds: Some(234.0),
            music_video_type: None,
            media_class: MusicMediaClass::YtmCatalogueSong,
            source_provenance: "ytm_songs_filter".into(),
            is_fallback_source: false,
            ..Default::default()
        };
        let (_, sel, dec) = matcher.evaluate_ytm_catalogue_upgrade(&track, vec![cat_song]);
        assert_eq!(dec, MatchDecision::AutoApproved);
        let approved = sel.unwrap();
        assert_eq!(approved.media_class, MusicMediaClass::YtmCatalogueSong);
        assert!(approved.music_video_type.is_none());
        assert_eq!(approved.authorization_basis, "ytmusic_catalogue_song");
    }

    #[test]
    fn refuses_unknown_missing_mvt_from_unfiltered_search() {
        let matcher = CandidateMatcher::new(0.90, 0.55);
        let track = TrackMetadata {
            title: "One Last Dance".into(),
            primary_artist: "Marvel83'".into(),
            artists: vec!["Marvel83'".into()],
            duration_seconds: Some(234.0),
            ..Default::default()
        };
        let unknown_row = MatchCandidate {
            url: "https://music.youtube.com/watch?v=unk12345678".into(),
            title: "One Last Dance".into(),
            artist: Some("Marvel83'".into()),
            artists: vec!["Marvel83'".into()],
            duration_seconds: Some(234.0),
            music_video_type: None,
            media_class: MusicMediaClass::Unknown,
            source_provenance: "ytm_unfiltered_search".into(),
            is_fallback_source: true,
            ..Default::default()
        };
        let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&track, vec![unknown_row]);
        assert_ne!(dec, MatchDecision::AutoApproved);
    }

    #[test]
    fn enforces_qualifiers_artist_and_variant_invariants() {
        assert!(qualifiers_agree(
            "Back to You (feat. The Bad Dreamers)",
            "Back to You"
        ));
        assert!(qualifiers_agree("Song (2022 Remaster)", "Song"));
        assert!(!qualifiers_agree("Song (Clean)", "Song (Explicit)"));
        assert!(!qualifiers_agree("Song (7\" Mix)", "Song"));
        assert!(!qualifiers_agree("Song (Acoustic)", "Song"));

        let matcher = CandidateMatcher::new(0.90, 0.55);
        let target = TrackMetadata {
            title: "One Last Dance".into(),
            primary_artist: "Marvel83'".into(),
            artists: vec!["Marvel83'".into()],
            duration_seconds: Some(234.0),
            ..Default::default()
        };
        // Same title, wrong artist must NEVER auto-approve!
        let wrong_artist = MatchCandidate {
            url: "https://music.youtube.com/watch?v=LSMxDgFSK9c".into(),
            title: "One Last Dance".into(),
            artist: Some("Tom Morello".into()),
            artists: vec!["Tom Morello".into()],
            duration_seconds: Some(234.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            media_class: MusicMediaClass::OfficialArtTrack,
            ..Default::default()
        };
        let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&target, vec![wrong_artist]);
        assert_ne!(dec, MatchDecision::AutoApproved);

        // Pipe-delimited acoustic variant must NOT match original studio song!
        let acoustic = TrackMetadata {
            title: "Midnight City | Acoustic Version".into(),
            primary_artist: "M83".into(),
            artists: vec!["M83".into()],
            duration_seconds: Some(244.0),
            ..Default::default()
        };
        let studio = MatchCandidate {
            url: "https://music.youtube.com/watch?v=K8v_DaCcORQ".into(),
            title: "Midnight City".into(),
            artist: Some("M83".into()),
            artists: vec!["M83".into()],
            duration_seconds: Some(244.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            media_class: MusicMediaClass::OfficialArtTrack,
            ..Default::default()
        };
        assert!(!same_song_check(&acoustic, &studio, true).is_same);
        let (_, _, dec2) = matcher.evaluate_ytm_catalogue_upgrade(&acoustic, vec![studio]);
        assert_ne!(dec2, MatchDecision::AutoApproved);
    }

    #[test]
    fn refuses_silent_fallback_when_no_atv_exists() {
        let matcher = CandidateMatcher::new(0.90, 0.55);
        let track = TrackMetadata {
            title: "Rare Song".into(),
            primary_artist: "Indie Artist".into(),
            duration_seconds: Some(200.0),
            ..Default::default()
        };
        let video_only = MatchCandidate {
            url: "https://www.youtube.com/watch?v=vidonly1234".into(),
            title: "Rare Song (Official Video)".into(),
            artist: Some("Indie Artist".into()),
            uploader: "Indie Artist".into(),
            duration_seconds: Some(200.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
            media_class: MusicMediaClass::OfficialMusicVideo,
            is_fallback_source: true,
            ..Default::default()
        };
        let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&track, vec![video_only]);
        assert_ne!(
            dec,
            MatchDecision::AutoApproved,
            "Must not silently auto-approve OMV video!"
        );
    }

    #[test]
    fn refuses_auto_upgrade_when_remix_or_live_variant_mismatches() {
        let matcher = CandidateMatcher::new(0.90, 0.55);
        let remix_video = TrackMetadata {
            title: "Midnight City (Summer Remix) [Official Video]".into(),
            primary_artist: "M83".into(),
            artists: vec!["M83".into()],
            duration_seconds: Some(240.0),
            video_type: Some("MUSIC_VIDEO_TYPE_OMV".into()),
            ..Default::default()
        };
        let original_atv = MatchCandidate {
            url: "https://music.youtube.com/watch?v=orig1234567".into(),
            title: "Midnight City".into(),
            artist: Some("M83".into()),
            artists: vec!["M83".into()],
            uploader: "M83 - Topic".into(),
            duration_seconds: Some(244.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            media_class: MusicMediaClass::OfficialArtTrack,
            ..Default::default()
        };
        let (_, _, dec) = matcher.evaluate_ytm_catalogue_upgrade(&remix_video, vec![original_atv]);
        assert_ne!(
            dec,
            MatchDecision::AutoApproved,
            "Must never auto-match a Remix to the original studio Art Track!"
        );
    }
}