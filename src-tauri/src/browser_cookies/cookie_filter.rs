//! Strict social-platform cookie allowlisting, expiry filtering, and Netscape serialization.

use crate::browser_cookies::{BrowserCookieRecord, SocialScope};
use std::collections::{BTreeSet, HashMap};

/// Domains that must NEVER be retained during a social-session import even if misconfigured.
const ALWAYS_EXCLUDED_DOMAINS: &[&str] = &[
    "spotify.com",
    "scdn.co",
    "youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "google.com",
    "googleapis.com",
    "googleusercontent.com",
    "gstatic.com",
    "gmail.com",
];

/// Windows/Chromium epoch (`1601-01-01T00:00:00Z`) offset from Unix epoch (`1970-01-01T00:00:00Z`).
const CHROMIUM_EPOCH_OFFSET_SECS: i128 = 11_644_473_600;

#[derive(Debug, Default)]
pub struct FilteredCookies {
    pub records: Vec<BrowserCookieRecord>,
    pub domains: Vec<String>,
    pub discarded_expired: usize,
    pub discarded_unselected: usize,
}

/// Normalizes a cookie host/domain for boundary-safe comparisons (lowercase, no leading dot).
pub fn normalize_domain_bare(domain: &str) -> String {
    domain.trim().trim_start_matches('.').to_lowercase()
}

pub fn domain_matches_suffix(domain: &str, allowed: &str) -> bool {
    let bare = normalize_domain_bare(domain);
    let target = normalize_domain_bare(allowed);
    if bare.is_empty() || target.is_empty() {
        return false;
    }
    bare == target || bare.ends_with(&format!(".{target}"))
}

pub fn is_excluded_domain(domain: &str) -> bool {
    ALWAYS_EXCLUDED_DOMAINS
        .iter()
        .any(|d| domain_matches_suffix(domain, d))
}

pub fn allowed_domains_for_scopes(scopes: &[SocialScope]) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for scope in scopes {
        for &d in scope.allowed_domains() {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

pub fn is_domain_in_scopes(domain: &str, scopes: &[SocialScope]) -> bool {
    if scopes.is_empty() || is_excluded_domain(domain) {
        return false;
    }
    let allowed = allowed_domains_for_scopes(scopes);
    allowed.iter().any(|d| domain_matches_suffix(domain, d))
}

/// Builds SQL `WHERE` clause fragments and bound parameter values strictly restricting
/// database reads to cookies belonging to `scopes` (never fetches unrelated sites into memory).
pub fn build_sql_domain_clause(column: &str, scopes: &[SocialScope]) -> (String, Vec<String>) {
    let domains = allowed_domains_for_scopes(scopes);
    if domains.is_empty() {
        return ("1 = 0".to_string(), Vec::new());
    }
    let mut parts = Vec::new();
    let mut params = Vec::new();
    for d in domains {
        let p_eq = params.len() + 1;
        params.push(d.to_string());
        let p_dot = params.len() + 1;
        params.push(format!(".{d}"));
        let p_sub = params.len() + 1;
        params.push(format!("%.{}", d));
        parts.push(format!(
            "(LOWER({column}) = ?{p_eq} OR LOWER({column}) = ?{p_dot} OR LOWER({column}) LIKE ?{p_sub})"
        ));
    }
    (format!("({})", parts.join(" OR ")), params)
}

/// Converts Chromium `expires_utc` (microseconds since 1601-01-01) to Unix seconds.
/// Returns `0` for session cookies (`<= 0`).
pub fn convert_chromium_expiry_to_unix(expires_utc_micros: i64) -> i64 {
    if expires_utc_micros <= 0 {
        return 0;
    }
    let unix_secs = (expires_utc_micros as i128 / 1_000_000) - CHROMIUM_EPOCH_OFFSET_SECS;
    if unix_secs <= 0 {
        0
    } else if unix_secs > i64::MAX as i128 {
        i64::MAX
    } else {
        unix_secs as i64
    }
}

/// Converts Firefox `moz_cookies.expiry` (Unix seconds, or milliseconds on newer builds) to Unix seconds.
/// Returns `0` for session cookies (`<= 0`).
pub fn convert_firefox_expiry_to_unix(raw_expiry: i64) -> i64 {
    if raw_expiry <= 0 {
        return 0;
    }
    // Unix seconds in year 5138 is ~100_000_000_000; larger values are milliseconds.
    if raw_expiry > 100_000_000_000 {
        raw_expiry / 1000
    } else {
        raw_expiry
    }
}

fn is_safe_cookie_token(s: &str) -> bool {
    !s.contains('\t') && !s.contains('\r') && !s.contains('\n')
}

/// Filters normalized cookie records strictly against `scopes` and `now_unix`.
/// - Keeps session cookies (`expiry == 0`).
/// - Discards expired cookies (`expiry > 0 && expiry <= now_unix`).
/// - Preserves host-only vs domain-cookie status (`include_subdomains`).
/// - Deduplicates by `(domain_lowercase, include_subdomains, path, name)`.
pub fn normalize_and_filter_records(
    records: Vec<BrowserCookieRecord>,
    scopes: &[SocialScope],
    now_unix: i64,
) -> FilteredCookies {
    let mut discarded_expired = 0usize;
    let mut discarded_unselected = 0usize;
    let mut dedup: HashMap<(String, bool, String, String), BrowserCookieRecord> = HashMap::new();
    let mut order: Vec<(String, bool, String, String)> = Vec::new();

    for mut rec in records {
        let name = rec.name.trim().to_string();
        if name.is_empty() || !is_safe_cookie_token(&name) || !is_safe_cookie_token(&rec.value) {
            discarded_unselected += 1;
            continue;
        }
        let raw_domain = rec.domain.trim();
        if raw_domain.is_empty() || !is_safe_cookie_token(raw_domain) {
            discarded_unselected += 1;
            continue;
        }
        if !is_domain_in_scopes(raw_domain, scopes) {
            discarded_unselected += 1;
            continue;
        }
        if rec.expiry > 0 && rec.expiry <= now_unix {
            discarded_expired += 1;
            continue;
        }
        if rec.expiry < 0 {
            rec.expiry = 0;
        }
        let path = if rec.path.trim().is_empty() {
            "/".to_string()
        } else if !is_safe_cookie_token(rec.path.trim()) {
            discarded_unselected += 1;
            continue;
        } else {
            rec.path.trim().to_string()
        };

        let bare = normalize_domain_bare(raw_domain);
        let domain_norm = if rec.include_subdomains {
            format!(".{bare}")
        } else {
            bare.clone()
        };

        rec.domain = domain_norm.clone();
        rec.path = path.clone();
        rec.name = name.clone();

        let key = (bare, rec.include_subdomains, path, name);
        if let Some(existing) = dedup.get(&key) {
            // Keep the record with longer expiry (or session cookie if replacing older)
            let replace = match (existing.expiry, rec.expiry) {
                (e, n) if e > 0 && n > e => true,
                (0, _) => true,
                _ => false,
            };
            if replace {
                dedup.insert(key, rec);
            }
        } else {
            order.push(key.clone());
            dedup.insert(key, rec);
        }
    }

    let mut domains_set = BTreeSet::new();
    let mut kept = Vec::with_capacity(order.len());
    for key in order {
        if let Some(rec) = dedup.remove(&key) {
            domains_set.insert(normalize_domain_bare(&rec.domain));
            kept.push(rec);
        }
    }

    FilteredCookies {
        records: kept,
        domains: domains_set.into_iter().collect(),
        discarded_expired,
        discarded_unselected,
    }
}

/// Parses a Netscape `cookies.txt` payload into normalized `BrowserCookieRecord` items.
/// Supports `#HttpOnly_` prefixes, host-only vs domain-cookie flags, and session cookies (`expiry == 0`).
pub fn parse_netscape_records(text: &str) -> Vec<BrowserCookieRecord> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let lead = trimmed.trim_start();
        if lead.is_empty() {
            continue;
        }
        let (http_only, body) = if let Some(rest) = lead.strip_prefix("#HttpOnly_") {
            (true, rest)
        } else if lead.starts_with('#') {
            continue;
        } else {
            (false, lead)
        };
        let parts: Vec<&str> = body.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }
        let domain = parts[0].trim();
        let flag_str = parts[1].trim();
        let include_subdomains = if flag_str.eq_ignore_ascii_case("TRUE") {
            true
        } else if flag_str.eq_ignore_ascii_case("FALSE") {
            false
        } else {
            domain.starts_with('.')
        };
        let path = parts[2].trim();
        let secure = parts[3].trim().eq_ignore_ascii_case("TRUE");
        let expiry = parts[4].trim().parse::<i64>().unwrap_or(0);
        let name = parts[5];
        let value = parts[6..].join("\t");
        if domain.is_empty() || name.trim().is_empty() {
            continue;
        }
        out.push(BrowserCookieRecord {
            domain: domain.to_string(),
            include_subdomains,
            path: if path.is_empty() {
                "/".to_string()
            } else {
                path.to_string()
            },
            secure,
            http_only,
            expiry: expiry.max(0),
            name: name.to_string(),
            value,
        });
    }
    out
}

/// Serializes normalized cookies into Netscape HTTP Cookie File format.
/// Never logs or exposes values.
pub fn records_to_netscape(records: &[BrowserCookieRecord]) -> String {
    let mut lines = Vec::with_capacity(records.len() + 2);
    lines.push("# Netscape HTTP Cookie File".to_string());
    lines.push(
        "# Sanitized social session by Intense Media Downloader (selected social domains only)"
            .to_string(),
    );
    for rec in records {
        if !is_safe_cookie_token(&rec.domain)
            || !is_safe_cookie_token(&rec.path)
            || !is_safe_cookie_token(&rec.name)
            || !is_safe_cookie_token(&rec.value)
        {
            continue;
        }
        let prefix = if rec.http_only { "#HttpOnly_" } else { "" };
        let include_sub = if rec.include_subdomains {
            "TRUE"
        } else {
            "FALSE"
        };
        let secure = if rec.secure { "TRUE" } else { "FALSE" };
        let domain = if rec.include_subdomains && !rec.domain.starts_with('.') {
            format!(".{}", rec.domain)
        } else if !rec.include_subdomains {
            rec.domain.trim_start_matches('.').to_string()
        } else {
            rec.domain.clone()
        };
        lines.push(format!(
            "{prefix}{domain}\t{include_sub}\t{}\t{secure}\t{}\t{}\t{}",
            rec.path, rec.expiry.max(0), rec.name, rec.value
        ));
    }
    format!("{}\n", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_scope_filtering_excludes_unrelated_and_blocked_domains() {
        let now = 1_800_000_000i64;
        let recs = vec![
            BrowserCookieRecord {
                domain: ".instagram.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: true,
                expiry: now + 3600,
                name: "sessionid".into(),
                value: "ig_tok".into(),
            },
            BrowserCookieRecord {
                domain: "www.instagram.com".into(),
                include_subdomains: false,
                path: "/".into(),
                secure: true,
                http_only: false,
                expiry: 0, // session cookie must be kept!
                name: "csrftoken".into(),
                value: "csrf_tok".into(),
            },
            BrowserCookieRecord {
                domain: ".cdninstagram.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: false,
                expiry: now - 10, // expired must be discarded!
                name: "expired_ck".into(),
                value: "old".into(),
            },
            BrowserCookieRecord {
                domain: ".notinstagram.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: false,
                expiry: now + 3600,
                name: "spoof".into(),
                value: "nope".into(),
            },
            BrowserCookieRecord {
                domain: ".facebook.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: true,
                expiry: now + 3600,
                name: "c_user".into(),
                value: "fb_tok".into(),
            },
            BrowserCookieRecord {
                domain: ".spotify.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: true,
                expiry: now + 3600,
                name: "sp_dc".into(),
                value: "secret".into(),
            },
            BrowserCookieRecord {
                domain: ".youtube.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: true,
                expiry: now + 3600,
                name: "SAPISID".into(),
                value: "yt_secret".into(),
            },
            BrowserCookieRecord {
                domain: ".google.com".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: true,
                expiry: now + 3600,
                name: "SID".into(),
                value: "g_secret".into(),
            },
            BrowserCookieRecord {
                domain: ".threads.net".into(),
                include_subdomains: true,
                path: "/".into(),
                secure: true,
                http_only: false,
                expiry: now + 3600,
                name: "th_ck".into(),
                value: "th_tok".into(),
            },
        ];

        let res = normalize_and_filter_records(recs, &[SocialScope::Instagram], now);
        assert_eq!(res.records.len(), 2);
        assert_eq!(res.discarded_expired, 1);
        assert_eq!(res.discarded_unselected, 6);
        assert!(res.records.iter().any(|r| r.name == "sessionid" && r.http_only && r.include_subdomains));
        assert!(res.records.iter().any(|r| r.name == "csrftoken" && !r.http_only && !r.include_subdomains && r.expiry == 0));

        // Serialization preserves #HttpOnly_, host-only flag, secure, expiry=0
        let netscape = records_to_netscape(&res.records);
        assert!(netscape.contains("#HttpOnly_.instagram.com\tTRUE\t/\tTRUE\t"));
        assert!(netscape.contains("www.instagram.com\tFALSE\t/\tTRUE\t0\tcsrftoken\t"));
        assert!(!netscape.contains("spotify"));
        assert!(!netscape.contains("youtube"));
        assert!(!netscape.contains("google"));
        assert!(!netscape.contains("c_user"));

        // Debug representation must redact value
        let dbg = format!("{:?}", res.records[0]);
        assert!(!dbg.contains("ig_tok"));
        assert!(dbg.contains("[REDACTED]"));
    }

    #[test]
    fn epoch_conversions_handle_session_and_ms_values() {
        assert_eq!(convert_chromium_expiry_to_unix(0), 0);
        // 2025-01-01T00:00:00Z = 1735689600 unix
        let chrome_2025 = (1_735_689_600i64 + 11_644_473_600i64) * 1_000_000;
        assert_eq!(convert_chromium_expiry_to_unix(chrome_2025), 1_735_689_600);

        assert_eq!(convert_firefox_expiry_to_unix(0), 0);
        assert_eq!(convert_firefox_expiry_to_unix(1_735_689_600), 1_735_689_600);
        assert_eq!(convert_firefox_expiry_to_unix(1_735_689_600_000), 1_735_689_600);
    }

    #[test]
    fn sql_domain_clause_only_matches_selected_platforms() {
        let (clause, params) = build_sql_domain_clause("host_key", &[SocialScope::Instagram]);
        assert!(clause.contains("LOWER(host_key) = ?1"));
        assert!(params.contains(&"instagram.com".to_string()));
        assert!(params.contains(&".cdninstagram.com".to_string()));
        assert!(!params.iter().any(|p| p.contains("facebook") || p.contains("google")));
    }
}
