//! Text, Unicode, qualifier, similarity, and Windows filename sanitization helpers.

use crate::constants::{NEGATIVE_VERSION_TERMS, PRESERVED_QUALIFIERS};
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;
use unicode_normalization::UnicodeNormalization;

static MULTI_SPACE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());
static INVALID_WIN_CHARS: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"[<>:"/\\|?*\x00-\x1f]"#).unwrap());
static YEAR_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap());
static BRACKET_SEG: Lazy<Regex> = Lazy::new(|| Regex::new(r"[\(\[]([^\)\]]+)[\)\]]").unwrap());
static TRAILING_ID_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+[-_][A-Za-z0-9]{11,}$").unwrap());
static TRAILING_DASH_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+[-–—]\s*$").unwrap());
static NOISE_PATTERNS: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(r"\s*\[[A-Za-z0-9_-]{8,16}\]\s*").unwrap(),
        Regex::new(r"(?i)\s*\((?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer|hd|4k))\)\s*").unwrap(),
        Regex::new(r"(?i)\s*\[(?:official\s*(?:music\s*)?(?:video|audio|lyric\s*video|visualizer|hd|4k))\]\s*").unwrap(),
        Regex::new(r"(?i)\s*\((?:lyrics?|audio|mv|hd|hq|4k)\)\s*").unwrap(),
        Regex::new(r"(?i)\s*\[(?:lyrics?|audio|mv|hd|hq|4k)\]\s*").unwrap(),
        Regex::new(r"(?i)\s*[-–—|]\s*(?:official\s*(?:music\s*)?(?:video|audio|visualizer)|lyrics?)\s*$").unwrap(),
        Regex::new(r"\s*#\S+").unwrap(),
    ]
});
static FEAT_CLAUSE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\s*[\(\[]?\s*(?:feat\.?|ft\.?|featuring)\s+[^\)\]]+[\)\]]?").unwrap()
});
static TOPIC_SUFFIX_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)\s+-\s+(?:Topic|Release)$").unwrap());
static TAB_PREFIX_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(?:Releases|Playlists|Videos)\s+-\s+").unwrap());
static YT_SUFFIX_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"(?i)\s+-\s+YouTube$").unwrap());

const RESERVED_WIN_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn normalize_whitespace(value: &str) -> String {
    MULTI_SPACE.replace_all(value, " ").trim().to_string()
}

pub fn normalize_for_compare(value: &str) -> String {
    let folded: String = value
        .nfkd()
        .filter(|ch| !unicode_normalization::char::is_combining_mark(*ch))
        .collect();
    let lower = folded
        .to_lowercase()
        .replace(['\u{2019}', '\u{2018}', '\u{2032}', '\u{02bc}', '`'], "'")
        .replace('&', " and ");
    let cleaned: String = lower
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c.is_whitespace() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect();
    normalize_whitespace(&cleaned)
}

/// Normalize an artist credit for strict equality/similarity checks (strips `- Topic`, `VEVO`,
/// curly/trailing apostrophes like `Marvel83'` vs `Marvel83`, and punctuation).
pub fn normalize_artist_for_compare(value: &str) -> String {
    let cleaned = clean_topic_author(value).replace("VEVO", "");
    let norm = normalize_for_compare(&cleaned);
    norm.split_whitespace()
        .map(|tok| tok.trim_matches('\''))
        .filter(|tok| !tok.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Split compound artist credit lines (`"A, B & C"`, `"A feat. B"`, `"A x B"`) into distinct artists.
pub fn split_artist_credits(raw: &str) -> Vec<String> {
    static CREDIT_SPLIT_RE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"(?i)\s*(?:,\s*|\s+&\s+|\s+and\s+|\s+(?:feat\.?|ft\.?|featuring|with|avec|con|mit|com)\s+|\s+[x×]\s+)\s*").unwrap()
    });
    let cleaned = clean_topic_author(raw);
    if cleaned.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for part in CREDIT_SPLIT_RE.split(&cleaned) {
        let p = normalize_whitespace(part);
        if !p.is_empty() && !out.iter().any(|existing: &String| existing.eq_ignore_ascii_case(&p)) {
            out.push(p);
        }
    }
    out
}

pub fn strip_video_noise(title: &str) -> String {
    let mut cleaned = title.to_string();
    for pat in NOISE_PATTERNS.iter() {
        cleaned = pat.replace_all(&cleaned, " ").to_string();
    }
    cleaned = TRAILING_ID_RE.replace(&cleaned, "").to_string();
    cleaned = TRAILING_DASH_RE.replace(&cleaned, "").to_string();
    normalize_whitespace(&cleaned)
}

pub fn clean_topic_author(raw: &str) -> String {
    let trimmed = normalize_whitespace(raw);
    let low = trimmed.to_lowercase();
    if low.contains("various artists - topic") || low.contains("release - topic") {
        return String::new();
    }
    let stripped = TOPIC_SUFFIX_RE.replace(&trimmed, "");
    let stripped = TAB_PREFIX_RE.replace(&stripped, "");
    let stripped = YT_SUFFIX_RE.replace(&stripped, "");
    normalize_whitespace(&stripped)
}

pub fn extract_qualifiers(title: &str) -> HashSet<String> {
    let low = title
        .nfkd()
        .collect::<String>()
        .to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'");
    let mut found = HashSet::new();
    for term in PRESERVED_QUALIFIERS {
        if low.contains(term) {
            found.insert(if *term == "remaster" {
                "remastered".to_string()
            } else {
                (*term).to_string()
            });
        }
    }
    for cap in BRACKET_SEG.captures_iter(&low) {
        let seg = cap.get(1).map(|m| m.as_str()).unwrap_or("");
        if [
            "version",
            "vault",
            "remaster",
            "live",
            "acoustic",
            "edit",
            "mix",
            "demo",
            "unplugged",
        ]
        .iter()
        .any(|k| seg.contains(k))
        {
            for term in PRESERVED_QUALIFIERS {
                if seg.contains(term) {
                    found.insert(if *term == "remaster" {
                        "remastered".to_string()
                    } else {
                        (*term).to_string()
                    });
                }
            }
        }
    }
    found
}

pub fn extract_negative_terms(title: &str) -> HashSet<String> {
    let low = title.to_lowercase();
    let mut found = HashSet::new();
    for term in NEGATIVE_VERSION_TERMS {
        let pat = format!(r"\b{}\b", regex::escape(term));
        if let Ok(re) = Regex::new(&pat) {
            if re.is_match(&low) {
                found.insert((*term).to_string());
            }
        }
    }
    found
}

pub fn parse_year(date_str: Option<&str>) -> Option<i32> {
    let raw = date_str?;
    let cap = YEAR_RE.captures(raw)?;
    let year: i32 = cap.get(1)?.as_str().parse().ok()?;
    (1900..=2100).contains(&year).then_some(year)
}

pub fn token_similarity(a: &str, b: &str) -> f64 {
    let na = normalize_for_compare(a);
    let nb = normalize_for_compare(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    let seq_ratio =
        strsim::normalized_levenshtein(&na, &nb).max(strsim::jaro_winkler(&na, &nb) * 0.92);
    let ta: HashSet<&str> = na.split_whitespace().collect();
    let tb: HashSet<&str> = nb.split_whitespace().collect();
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    let min_len = ta.len().min(tb.len()) as f64;
    let overlap = if union > 0.0 { inter / union } else { 0.0 };
    let containment = if min_len > 0.0 { inter / min_len } else { 0.0 };
    seq_ratio.max(0.55 * overlap + 0.45 * containment * 0.95)
}

pub fn sanitize_filename_component(value: &str, fallback: &str, max_len: usize) -> String {
    let norm = normalize_whitespace(value);
    let cleaned = INVALID_WIN_CHARS.replace_all(&norm, " ");
    let mut text = normalize_whitespace(&cleaned)
        .trim_end_matches([' ', '.'])
        .to_string();
    if text.is_empty() {
        return fallback.to_string();
    }
    let stem_upper = text.split('.').next().unwrap_or("").to_uppercase();
    if RESERVED_WIN_NAMES.contains(&stem_upper.as_str()) {
        text = format!("_{text}");
    }
    if text.chars().count() > max_len {
        text = text
            .chars()
            .take(max_len)
            .collect::<String>()
            .trim_end_matches([' ', '.'])
            .to_string();
    }
    if text.is_empty() {
        fallback.to_string()
    } else {
        text
    }
}

pub fn format_duration(seconds: Option<f64>) -> String {
    let Some(secs) = seconds.filter(|s| *s >= 0.0 && s.is_finite()) else {
        return "--:--".to_string();
    };
    let total = secs.round() as u64;
    let (h, rem) = (total / 3600, total % 3600);
    let (m, s) = (rem / 60, rem % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn parse_duration_text(raw: &str) -> Option<f64> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if text.contains(':') {
        let parts: Vec<&str> = text.split(':').collect();
        let nums: Result<Vec<f64>, _> = parts.iter().map(|p| p.trim().parse::<f64>()).collect();
        let nums = nums.ok()?;
        return match nums.as_slice() {
            [m, s] => Some(m * 60.0 + s),
            [h, m, s] => Some(h * 3600.0 + m * 60.0 + s),
            _ => None,
        };
    }
    text.parse::<f64>().ok().filter(|v| *v >= 0.0)
}

pub fn build_search_query(artists: &[String], title: &str) -> String {
    let artist_str = artists
        .iter()
        .take(2)
        .filter(|a| !a.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let clean_title = strip_video_noise(title);
    let mut parts = Vec::new();
    let a = normalize_whitespace(&artist_str);
    let t = normalize_whitespace(&clean_title);
    if !a.is_empty() {
        parts.push(a);
    }
    if !t.is_empty() {
        parts.push(t);
    }
    parts.join(" ")
}

pub fn strip_feat_clause(title: &str) -> String {
    normalize_whitespace(&FEAT_CLAUSE_RE.replace_all(title, " "))
}

/// Build a focused query for YouTube Music Songs search (`artist title`), stripping video noise,
/// duplicate `Artist - ` prefixes, and `(feat. ...)` clauses that hurt ATV catalogue recall.
pub fn build_ytm_song_query(primary_artist: &str, raw_title: &str) -> String {
    let clean_artist = clean_topic_author(primary_artist);
    let clean_title = strip_feat_clause(&strip_video_noise(raw_title));

    // Strip leading "Artist - " if title already carries it (common on OLAK5uy_ OMV entries!)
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

/// Extract clean `(artist, title)` when a YouTube video title uses `"Artist - Song [Official Video]"`.
pub fn split_artist_title(raw_title: &str, fallback_artist: &str) -> (String, String) {
    let stripped = strip_video_noise(raw_title);
    let clean_fallback = clean_topic_author(fallback_artist);
    if let Some((left, right)) = stripped.split_once(" - ") {
        let l = normalize_whitespace(left);
        let r = normalize_whitespace(right);
        if !l.is_empty() && !r.is_empty() {
            return (l, r);
        }
    }
    (clean_fallback, stripped)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    Alpha(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedVersion {
    core: Vec<u64>,
    prerelease: Option<Vec<PreIdent>>,
}

fn parse_version(raw: &str) -> Option<ParsedVersion> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    let without_build = trimmed.split('+').next().unwrap_or(trimmed);
    let (core_str, pre_str) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    if core_str.is_empty() {
        return None;
    }
    let mut core = Vec::new();
    for part in core_str.split('.') {
        if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        core.push(part.parse::<u64>().ok()?);
    }
    if core.len() < 2 || core.len() > 4 {
        return None;
    }
    let prerelease = match pre_str {
        Some(p) if !p.is_empty() => {
            let mut idents = Vec::new();
            for seg in p.split('.') {
                if seg.is_empty()
                    || !seg
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    return None;
                }
                if seg.chars().all(|c| c.is_ascii_digit()) {
                    idents.push(PreIdent::Numeric(seg.parse::<u64>().ok()?));
                } else {
                    idents.push(PreIdent::Alpha(seg.to_ascii_lowercase()));
                }
            }
            Some(idents)
        }
        Some(_) => return None,
        None => None,
    };
    Some(ParsedVersion { core, prerelease })
}

/// Returns `true` when `s` is a valid numeric version (SemVer or CalVer, optional prerelease).
/// Rejects tags like `"latest"`, `"nightly"`, empty strings, or unparseable text.
pub fn is_valid_version(s: &str) -> bool {
    parse_version(s).is_some()
}

/// Strictly parses a stable `X.Y.Z` semantic version (rejecting prereleases and invalid strings).
pub fn parse_stable_semver(s: &str) -> Option<(u64, u64, u64)> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']);
    if trimmed.contains('-') || trimmed.contains('+') {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    if !parts
        .iter()
        .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

/// Returns `true` only when `candidate` is a valid stable SemVer strictly greater than `current`.
pub fn is_newer_stable_version(candidate: &str, current: &str) -> bool {
    match (parse_stable_semver(candidate), parse_stable_semver(current)) {
        (Some(cand), Some(cur)) => cand > cur,
        _ => false,
    }
}

/// Compare version strings supporting both SemVer (e.g. `2.9.4`, `2.10.0-rc.1`) and
/// CalVer (e.g. `2026.12.12`, `2026.12.22.232701`).
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    match (parse_version(a), parse_version(b)) {
        (Some(pa), Some(pb)) => {
            let max_len = pa.core.len().max(pb.core.len());
            for i in 0..max_len {
                let xa = pa.core.get(i).copied().unwrap_or(0);
                let xb = pb.core.get(i).copied().unwrap_or(0);
                if xa != xb {
                    return xa.cmp(&xb);
                }
            }
            match (&pa.prerelease, &pb.prerelease) {
                (None, None) => std::cmp::Ordering::Equal,
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(la), Some(lb)) => {
                    let min_len = la.len().min(lb.len());
                    for i in 0..min_len {
                        let ord = match (&la[i], &lb[i]) {
                            (PreIdent::Numeric(x), PreIdent::Numeric(y)) => x.cmp(y),
                            (PreIdent::Numeric(_), PreIdent::Alpha(_)) => std::cmp::Ordering::Less,
                            (PreIdent::Alpha(_), PreIdent::Numeric(_)) => {
                                std::cmp::Ordering::Greater
                            }
                            (PreIdent::Alpha(x), PreIdent::Alpha(y)) => x.cmp(y),
                        };
                        if ord != std::cmp::Ordering::Equal {
                            return ord;
                        }
                    }
                    la.len().cmp(&lb.len())
                }
            }
        }
        _ => std::cmp::Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_windows_names_and_reserved() {
        assert_eq!(sanitize_filename_component("CON", "fallback", 80), "_CON");
        assert_eq!(
            sanitize_filename_component("Song: Part 1? *New*", "fallback", 80),
            "Song Part 1 New"
        );
        assert_eq!(
            sanitize_filename_component("   ", "Untitled", 80),
            "Untitled"
        );
        assert_eq!(
            sanitize_filename_component("Hello...", "Untitled", 80),
            "Hello"
        );
    }

    #[test]
    fn preserves_musical_qualifiers_and_catches_negative_terms() {
        let q =
            extract_qualifiers("All Too Well (Taylor's Version) (From The Vault) [Official Audio]");
        assert!(q.contains("taylor's version"));
        assert!(q.contains("from the vault"));
        let neg = extract_negative_terms("Anti-Hero (Sped Up + Karaoke)");
        assert!(neg.contains("sped up"));
        assert!(neg.contains("karaoke"));
        assert_eq!(
            strip_video_noise("Song Name (Official Music Video) [dQw4w9WgXcQ]"),
            "Song Name"
        );
    }

    #[test]
    fn compares_calver_and_semver() {
        assert_eq!(
            compare_versions("2026.12.12", "2026.12.01"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_versions("2026.12.22.232701", "2026.12.22"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_versions("2026.12.22.232701", "2026.12.22.232701"),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            compare_versions("2.9.4", "2.9.10"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_versions("v2.9.4", "2.10.0"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_versions("2.9.4", "2.9.4"),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            compare_versions("2.10.0-rc.1", "2.10.0"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_versions("2.10.0", "2.10.0-rc.1"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_versions("latest", "2.9.10"),
            std::cmp::Ordering::Equal
        );
        assert!(!is_valid_version("latest"));
        assert!(!is_valid_version("nightly"));
        assert!(is_valid_version("2026.12.22.232701"));
        assert!(is_valid_version("v2.9.10"));
        assert!(is_newer_stable_version("2.2.0", "2.1.0"));
        assert!(!is_newer_stable_version("2.1.0", "2.1.0"));
        assert!(!is_newer_stable_version("2.0.9", "2.1.0"));
        assert!(!is_newer_stable_version("2.2.0-rc.1", "2.1.0"));
        assert!(!is_newer_stable_version("invalid", "2.1.0"));
    }

    #[test]
    fn cleans_topic_authors() {
        assert_eq!(clean_topic_author("Crywolf - Topic"), "Crywolf");
        assert_eq!(clean_topic_author("Various Artists - Topic"), "");
        assert_eq!(clean_topic_author("Releases - Artist"), "Artist");
    }
}
