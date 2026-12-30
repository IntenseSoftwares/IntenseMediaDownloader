//! Multi-signal candidate matching, official YouTube Music catalogue prioritization
//! (`OfficialArtTrack` > validated `YtmCatalogueSong` > other verified > explicit fallback video),
//! clean-room `same_song` / `qualifiers_agree` verification, and authorization classification.

use crate::constants::{DEFAULT_MATCH_AUTO_THRESHOLD, DEFAULT_MATCH_REVIEW_THRESHOLD};
use crate::models::{MatchCandidate, MatchDecision, MusicMediaClass, TrackMetadata};
use crate::text::{
    extract_negative_terms, extract_qualifiers, normalize_artist_for_compare,
    normalize_for_compare, normalize_whitespace, split_artist_credits, strip_feat_clause,
    strip_video_noise, token_similarity,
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
}

fn extract_variant_tokens(title: &str) -> HashSet<String> {
    let norm = normalize_for_compare(title);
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
    let stripped = strip_video_noise(title);
    if let Some((left, right)) = stripped.split_once(" - ") {
        let l = left.trim();
        let r = right.trim();
        if !r.is_empty()
            && artist_hints.iter().any(|a| {
                let na = normalize_artist_for_compare(a);
                let nl = normalize_artist_for_compare(l);
                !na.is_empty() && !nl.is_empty() && (na == nl || token_similarity(&na, &nl) >= 0.72)
            })
        {
            return r.to_string();
        }
    }
    stripped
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

/// Clean-room check ensuring bracketed qualifiers on only one side do not alter recording identity.
/// Allows featured-artist tags, origin notes (`from ...`), remasters, year tags, and video noise.
/// Rejects unmatched `(Clean)` vs `(Explicit)`, `(Radio Edit)`, `(7" Mix)`, `(Acoustic)`, etc.
pub fn qualifiers_agree(target_title: &str, candidate_title: &str) -> bool {
    let qa = extract_bracket_qualifiers(target_title);
    let qb = extract_bracket_qualifiers(candidate_title);
    let unmatched_a = qa.iter().filter(|q| !qb.contains(q));
    let unmatched_b = qb.iter().filter(|q| !qa.contains(q));
    unmatched_a
        .chain(unmatched_b)
        .all(|q| is_harmless_qualifier(q))
}

fn core_base_title(title: &str, artist_hints: &[String]) -> String {
    let without_artist = strip_leading_artist(title, artist_hints);
    let no_noise = strip_video_noise(&without_artist);
    let no_feat = strip_feat_clause(&no_noise);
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
/// 2. Base title matches after stripping artist prefix, video noise, and feat clauses.
/// 3. Recording variants match across the FULL title (no remix/live/acoustic/clean mismatch).
/// 4. Bracketed qualifiers agree (only harmless guest/origin/remaster/year tags may differ).
/// 5. Primary artist AND credited target artists match candidate artists (prevents guest-only collision).
/// 6. Duration fits using asymmetric video-to-song tolerance when upgrading a video upload.
pub fn same_song_check(
    track: &TrackMetadata,
    cand: &MatchCandidate,
    allow_video_duration_drift: bool,
) -> SameSongCheck {
    let mut reasons = Vec::new();

    if cand.is_explicit_video() {
        reasons.push("Candidate is explicitly classified as a video, not a song".to_string());
    }

    let target_artist_hints: Vec<String> = collect_target_artists(track);
    let cand_artist_hints: Vec<String> = collect_candidate_artists(cand);

    let target_base = core_base_title(&track.title, &target_artist_hints);
    let cand_base = core_base_title(&cand.title, &cand_artist_hints);
    if target_base.is_empty() || cand_base.is_empty() {
        reasons.push("Missing normalized title".to_string());
    } else if target_base != cand_base {
        reasons.push(format!(
            "Title mismatch ('{target_base}' vs '{cand_base}')"
        ));
    }

    let target_variants = extract_variant_tokens(&track.title);
    let cand_variants = extract_variant_tokens(&cand.title);
    if target_variants != cand_variants {
        reasons.push("Recording variant mismatch".to_string());
    }

    let target_clean_title = strip_leading_artist(&track.title, &target_artist_hints);
    if !qualifiers_agree(&target_clean_title, &cand.title) {
        reasons.push("Bracketed qualifier mismatch".to_string());
    }

    // Artist verification: primary artist must match (prevents guest-only match on another song),
    // and every credited artist on the target must appear on the candidate.
    if target_artist_hints.is_empty() {
        reasons.push("Target artist missing".to_string());
    } else if cand_artist_hints.is_empty() {
        reasons.push("Candidate artist missing".to_string());
    } else {
        let primary_ok = cand_artist_hints
            .iter()
            .any(|ca| artists_match(&target_artist_hints[0], ca));
        if !primary_ok {
            reasons.push(format!(
                "Primary artist mismatch ('{}' not credited on candidate)",
                target_artist_hints[0]
            ));
        }
        let all_credited = target_artist_hints
            .iter()
            .all(|ta| cand_artist_hints.iter().any(|ca| artists_match(ta, ca)));
        if !all_credited {
            reasons.push("Not all credited artists match candidate".to_string());
        }
    }

    // Duration compatibility
    match (track.duration_seconds, cand.duration_seconds) {
        (Some(v), Some(s)) if v > 0.0 && s > 0.0 => {
            if allow_video_duration_drift {
                // Asymmetric tolerance for video uploads (may include intros/outros or be shortened cuts).
                let pad = 30.0_f64.max(v / 5.0);
                if !(s + pad >= v && s <= v * 2.0) {
                    reasons.push(format!(
                        "Incompatible duration (target {v:.0}s vs candidate {s:.0}s)"
                    ));
                }
            } else if (v - s).abs() > 25.0 {
                reasons.push(format!(
                    "Duration mismatch too large ({:.1}s difference)",
                    (v - s).abs()
                ));
            }
        }
        (Some(_), None) if allow_video_duration_drift => {
            reasons.push("Candidate duration missing (cannot confirm same recording)".to_string());
        }
        _ => {}
    }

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

    SameSongCheck {
        is_same,
        reasons,
        basis,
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

        let cleaned_cand_title = strip_leading_artist(&cand.title, &cand_artist_hints);
        let target_title = strip_leading_artist(&track.title, &target_artist_hints);

        // 1. Title similarity (original, cleaned, and feat-stripped)
        let title_sim = token_similarity(&target_title, &cleaned_cand_title)
            .max(token_similarity(&target_title, &strip_video_noise(&cand.title)) * 0.96)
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
        let target_quals = extract_qualifiers(&track.title);
        let cand_quals = extract_qualifiers(&cand.title);
        let target_variants = extract_variant_tokens(&track.title);
        let cand_variants = extract_variant_tokens(&cand.title);
        let variant_mismatch = target_variants != cand_variants;
        let bracket_mismatch = !qualifiers_agree(&target_title, &cand.title);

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
    /// Priority order:
    /// 1. Verified `OfficialArtTrack` (`MUSIC_VIDEO_TYPE_ATV`)
    /// 2. Validated `YtmCatalogueSong` (dedicated Songs-filter result, missing MVT, passing `same_song_check`)
    /// 3. Never silently auto-approves `OMV`, `UGC`, or `Unknown` videos!
    pub fn evaluate_ytm_catalogue_upgrade(
        &self,
        track: &TrackMetadata,
        candidates: Vec<MatchCandidate>,
    ) -> (Vec<MatchCandidate>, Option<MatchCandidate>, MatchDecision) {
        if candidates.is_empty() {
            return (Vec::new(), None, MatchDecision::NoMatch);
        }
        let mut scored: Vec<MatchCandidate> = candidates
            .into_iter()
            .map(|c| self.score_candidate_for_ytm_upgrade(track, c))
            .collect();
        sort_scored_candidates(&mut scored);

        // Tier 1: Verified official ATV Art Track passing independent checks.
        if let Some(atv) = scored.iter().find(|c| {
            c.is_verified_atv()
                && c.rejection_reasons.is_empty()
                && same_song_check(track, c, true).is_same
                && c.score_breakdown.get("title").copied().unwrap_or(0.0) >= 0.80
                && c.score_breakdown.get("artist").copied().unwrap_or(0.0) >= 0.72
                && c.confidence >= (self.auto_threshold - 0.05).max(0.80)
        }) {
            let mut chosen = atv.clone();
            chosen.matching_basis = Some(same_song_check(track, &chosen, true).basis);
            return (scored, Some(chosen), MatchDecision::AutoApproved);
        }

        // Tier 2: Validated Songs-filter catalogue song with absent MVT passing strict `same_song_check`.
        if let Some(song) = scored.iter().find(|c| {
            c.media_class == MusicMediaClass::YtmCatalogueSong
                && !c.is_explicit_video()
                && c.rejection_reasons.is_empty()
                && same_song_check(track, c, true).is_same
                && c.score_breakdown.get("title").copied().unwrap_or(0.0) >= 0.85
                && c.score_breakdown.get("artist").copied().unwrap_or(0.0) >= 0.80
                && c.confidence >= (self.auto_threshold - 0.05).max(0.82)
        }) {
            let mut chosen = song.clone();
            chosen.matching_basis = Some(same_song_check(track, &chosen, true).basis);
            return (scored, Some(chosen), MatchDecision::AutoApproved);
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