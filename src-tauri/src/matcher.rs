//! Multi-signal candidate matching, official YouTube Music catalogue (ATV) prioritization,
//! and authorization classification.

use crate::constants::{DEFAULT_MATCH_AUTO_THRESHOLD, DEFAULT_MATCH_REVIEW_THRESHOLD};
use crate::models::{MatchCandidate, MatchDecision, TrackMetadata};
use crate::text::{
    extract_negative_terms, extract_qualifiers, normalize_for_compare, strip_feat_clause,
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

/// Recording-variant tokens that distinguish a remix/live/acoustic/edit/etc. from the studio track.
/// Two entries must agree on these tokens to auto-approve during YouTube Music ATV upgrade.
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
];

fn extract_variant_tokens(title: &str) -> HashSet<String> {
    normalize_for_compare(title)
        .split_whitespace()
        .filter(|w| VARIANT_TOKENS.contains(w))
        .map(str::to_string)
        .collect()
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

    /// Score candidates when upgrading a YouTube/OMV/UGC entry to its official YouTube Music ATV song.
    /// Relaxes duration penalty against edited music videos so full-length album Art Tracks win cleanly.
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

        let cleaned_cand_title = strip_video_noise(&cand.title);
        let target_title = strip_video_noise(&track.title);
        let target_artist = track.effective_primary_artist();

        // 1. Title similarity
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

        // 2. Artist / Channel / Uploader similarity
        let mut artist_sources: Vec<String> = vec![
            cand.artist.clone().unwrap_or_default(),
            cand.uploader.clone(),
            cand.channel.clone(),
        ];
        if let Some((left, _)) = cleaned_cand_title.split_once(" - ") {
            artist_sources.push(left.to_string());
        }
        // Also compare against primary artist before `&` / `,` (e.g. "Timecop1983 & The Bad Dreamers")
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

        // 3. Uploader / Catalogue authority — strongly favors official YTM ATV Art Tracks!
        let mvt_upper = cand
            .music_video_type
            .as_deref()
            .unwrap_or("")
            .to_uppercase();
        let is_atv = mvt_upper == "MUSIC_VIDEO_TYPE_ATV";
        let is_omv_or_ugc = matches!(
            mvt_upper.as_str(),
            "MUSIC_VIDEO_TYPE_OMV" | "MUSIC_VIDEO_TYPE_UGC"
        );
        let uploader_low = format!("{} {}", cand.uploader, cand.channel).to_lowercase();
        let raw_title_low = cand.title.to_lowercase();
        let looks_like_video_upload = VIDEO_UPLOAD_HINTS.iter().any(|h| raw_title_low.contains(h));

        let authority_bonus = if is_atv {
            1.0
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

        // 4. Duration match (relaxed when upgrading edited OMV -> full album ATV)
        let mut dur_score = 0.65;
        if let (Some(td), Some(cd)) = (track.duration_seconds, cand.duration_seconds) {
            let delta = (td - cd).abs();
            if delta <= 2.0 {
                dur_score = 1.0;
            } else if delta <= 5.0 {
                dur_score = 0.90;
            } else if allow_video_duration_drift && is_atv && delta <= 75.0 {
                // Music videos frequently trim or pad intros/outros vs the real album track.
                dur_score = 0.85;
                warnings.push(format!(
                    "Album track differs from video upload length by {delta:.0}s"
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
        if variant_mismatch && allow_video_duration_drift {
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
        }
        let version_score = if variant_mismatch {
            0.20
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

        // 7. Negative marker penalty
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

        // Demote OMV/UGC/video uploads in Audio mode so official ATV catalogue tracks decisively win
        if !is_atv && (is_omv_or_ugc || looks_like_video_upload) {
            penalty += 0.14;
            warnings.push(
                "Ordinary video upload (not an official YouTube Music Art Track)".to_string(),
            );
        }
        // Reject wildly long compilations (> 15 min) unless target itself is long
        if let Some(cd) = cand.duration_seconds {
            if cd > 900.0 && track.duration_seconds.is_none_or(|td| td < 600.0) {
                penalty += 0.40;
                rejections.push("Candidate appears to be a compilation or long mix".to_string());
            }
        }
        breakdown.insert("penalty".into(), round3(-penalty));

        // Small ATV preference bonus when core title & artist match cleanly
        let atv_bonus = if is_atv && title_sim >= 0.80 && artist_sim >= 0.72 {
            0.06
        } else {
            0.0
        };
        breakdown.insert("atv_bonus".into(), round3(atv_bonus));

        let raw_score = 0.34 * title_sim
            + 0.24 * artist_sim
            + 0.16 * dur_score
            + 0.10 * version_score
            + 0.08 * authority_bonus
            + 0.08 * album_score
            + atv_bonus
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
        } else if is_cc {
            cand.is_authorized_source = true;
            format!("license:{}", cand.license.as_deref().unwrap_or("CC"))
        } else if is_auth_domain {
            cand.is_authorized_source = true;
            "authorized_catalogue".to_string()
        } else {
            "unverified_discovery".to_string()
        };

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

    /// Evaluate candidates strictly for official YouTube Music ATV catalogue replacement.
    /// Returns only an ATV song as `AutoApproved`; never silently selects an ordinary video upload.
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

        // Prefer best qualifying ATV catalogue match
        if let Some(atv) = scored.iter().find(|c| {
            c.music_video_type
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"))
                && c.rejection_reasons.is_empty()
                && c.score_breakdown.get("title").copied().unwrap_or(0.0) >= 0.80
                && c.score_breakdown.get("artist").copied().unwrap_or(0.0) >= 0.72
                && c.confidence >= (self.auto_threshold - 0.05).max(0.80)
        }) {
            return (
                scored.clone(),
                Some(atv.clone()),
                MatchDecision::AutoApproved,
            );
        }

        // Otherwise return Ambiguous / NoMatch so caller handles fallback explicitly (never silent!)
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

fn sort_scored_candidates(scored: &mut [MatchCandidate]) {
    scored.sort_by(|a, b| {
        b.confidence.total_cmp(&a.confidence).then_with(|| {
            let a_atv = a
                .music_video_type
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"));
            let b_atv = b
                .music_video_type
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"));
            b_atv.cmp(&a_atv)
        })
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
            uploader: "Taylor Swift - Topic".into(),
            channel: "Taylor Swift - Topic".into(),
            album: Some("Lover".into()),
            duration_seconds: Some(178.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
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
            is_fallback_source: true,
            ..Default::default()
        };
        let atv_cand = MatchCandidate {
            url: "https://music.youtube.com/watch?v=QctPOiCkjt0".into(),
            title: "Back to You".into(),
            artist: Some("Timecop1983 & The Bad Dreamers".into()),
            uploader: "Timecop1983 & The Bad Dreamers - Topic".into(),
            album: Some("Night Drive".into()),
            duration_seconds: Some(268.0), // Full album track longer than edited video
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
            is_fallback_source: false,
            ..Default::default()
        };
        let (_, selected, dec) =
            matcher.evaluate_ytm_catalogue_upgrade(&omv_track, vec![omv_cand, atv_cand]);
        assert_eq!(dec, MatchDecision::AutoApproved);
        assert!(selected.unwrap().url.contains("QctPOiCkjt0"));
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
            uploader: "M83 - Topic".into(),
            duration_seconds: Some(244.0),
            music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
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
