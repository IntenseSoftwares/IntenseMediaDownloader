//! Optional cookie profile manager for compatible non-Spotify providers.
//! - Stores imported cookie files encrypted at rest using Windows DPAPI (`CryptProtectData`)
//!   when available, with backward-compatible reading for legacy plaintext profiles.
//! - Provides short-lived `EphemeralCookieFile` guards for child-process invocations (`yt-dlp`),
//!   deleting decrypted temporary files immediately when dropped.
//! - Never logs, returns, or exposes raw cookie values. Always strips Spotify domains.

use crate::browser_cookies::cookie_filter::{
    is_domain_in_scopes, normalize_and_filter_records, normalize_domain_bare,
    parse_netscape_records, records_to_netscape,
};
use crate::browser_cookies::{BrowserCookieRecord, BrowserKind, SocialScope};
use crate::db::Database;
use crate::models::{new_id, utc_now_iso, CookieProfile};
use crate::paths::{get_cookies_dir, get_work_dir};
use base64::Engine;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const BLOCKED_DOMAINS: &[&str] = &["spotify.com", "scdn.co"];
const SOCIAL_DOMAINS: &[&str] = &[
    "instagram.com",
    "cdninstagram.com",
    "threads.net",
    "threads.com",
    "facebook.com",
    "fb.com",
    "fb.watch",
    "fbcdn.net",
    "meta.com",
    "x.com",
    "twitter.com",
    "twimg.com",
    "pixiv.net",
];
const X_AUTH_DOMAINS: &[&str] = &["x.com", "twitter.com"];
const INSTAGRAM_DOMAINS: &[&str] = &["instagram.com", "cdninstagram.com"];
const THREADS_DOMAINS: &[&str] = &["threads.net", "threads.com", "instagram.com"];
const FACEBOOK_DOMAINS: &[&str] = &["facebook.com", "fb.com", "fb.watch", "fbcdn.net", "meta.com"];
const MAX_PROFILE_LABEL_LEN: usize = 64;
const DPAPI_PREFIX: &str = "IMDDPAPI1:";

fn host_matches_domain(host: &str, domain: &str) -> bool {
    let h = host.trim().trim_start_matches('.').to_ascii_lowercase();
    let d = domain.trim().trim_start_matches('.').to_ascii_lowercase();
    !h.is_empty() && !d.is_empty() && (h == d || h.ends_with(&format!(".{d}")))
}

fn is_blocked_domain(domain: &str) -> bool {
    BLOCKED_DOMAINS.iter().any(|bd| host_matches_domain(domain, bd))
}

pub fn is_social_domain(domain: &str) -> bool {
    SOCIAL_DOMAINS.iter().any(|sd| host_matches_domain(domain, sd))
}

/// Returns true strictly for X session domains (`x.com`, `twitter.com`).
/// Intentionally excludes media CDNs (`pbs.twimg.com`, `video.twimg.com`) to prevent credential forwarding.
pub fn is_x_auth_domain(domain: &str) -> bool {
    X_AUTH_DOMAINS.iter().any(|xd| host_matches_domain(domain, xd))
}

pub fn is_x_domain(domain: &str) -> bool {
    is_x_auth_domain(domain) || host_matches_domain(domain, "twimg.com") || host_matches_domain(domain, "t.co")
}

/// Returns true if a stored cookie profile contains cookies scoped to the given platform.
pub fn profile_matches_social_platform(
    profile: &CookieProfile,
    platform: crate::social::SocialPlatform,
) -> bool {
    use crate::social::SocialPlatform;
    match platform {
        SocialPlatform::X => profile.domains.iter().any(|d| is_x_auth_domain(d)),
        SocialPlatform::Instagram => profile
            .domains
            .iter()
            .any(|d| INSTAGRAM_DOMAINS.iter().any(|id| host_matches_domain(d, id))),
        SocialPlatform::Threads => profile
            .domains
            .iter()
            .any(|d| THREADS_DOMAINS.iter().any(|td| host_matches_domain(d, td))),
        SocialPlatform::Facebook => profile
            .domains
            .iter()
            .any(|d| FACEBOOK_DOMAINS.iter().any(|fd| host_matches_domain(d, fd))),
        SocialPlatform::GenericWeb => false,
    }
}

/// Returns true ONLY when an error genuinely indicates that the selected cookie profile
/// is expired, revoked, invalid, or unauthorized for that host.
///
/// Strictly returns false for:
/// - Rate limiting (HTTP 429 / cooldown)
/// - CAPTCHA, MFA, Arkose, account lock, verification challenges
/// - Network errors, timeouts, DNS, 5xx server errors
/// - Parser errors or missing media
/// - Generic HTTP 403 without explicit session-rejection evidence
pub fn should_rotate_cookie_profile(
    kind: crate::social::SocialErrorKind,
    http_status: Option<u16>,
    error_message: &str,
) -> bool {
    use crate::social::SocialErrorKind;
    if matches!(
        kind,
        SocialErrorKind::RateLimited
            | SocialErrorKind::ChallengeOrAntiBot
            | SocialErrorKind::NetworkError
            | SocialErrorKind::ParserFailure
            | SocialErrorKind::DeletedOrNotFound
            | SocialErrorKind::UnsupportedContent
            | SocialErrorKind::GeoRestricted
            | SocialErrorKind::MediaUnavailable
    ) {
        return false;
    }
    if http_status == Some(429) || http_status.is_some_and(|s| s >= 500) {
        return false;
    }
    let low = error_message.to_ascii_lowercase();
    for stop_word in [
        "rate limit",
        "429",
        "captcha",
        "arkose",
        "verification",
        "verify your",
        "two-factor",
        "2fa",
        "mfa",
        "temporarily locked",
        "suspended",
        "challenge",
        "network error",
        "timed out",
        "timeout",
    ] {
        if low.contains(stop_word) {
            return false;
        }
    }
    if http_status == Some(401) {
        return true;
    }
    if http_status == Some(403) {
        return low.contains("expired")
            || low.contains("invalid session")
            || low.contains("could not authenticate")
            || low.contains("bad authentication")
            || low.contains("invalid or expired token")
            || low.contains("code 32")
            || low.contains("code 89")
            || low.contains("code 215")
            || low.contains("code 239");
    }
    if kind == SocialErrorKind::LoginRequired {
        return low.contains("expired")
            || low.contains("invalid")
            || low.contains("unauthorized")
            || low.contains("could not authenticate")
            || low.contains("logged out")
            || low.contains("sign in again")
            || low.contains("login required")
            || low.contains("requires sign-in")
            || low.contains("requires an authorized session")
            || low.contains("bad authentication")
            || low.contains("code 32")
            || low.contains("code 89")
            || low.contains("code 215")
            || low.contains("code 239");
    }
    false
}

fn validate_profile_label(raw: &str) -> Result<String, String> {
    let cleaned = raw
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    if cleaned.is_empty() {
        return Err("Profile label cannot be empty.".to_string());
    }
    if cleaned.chars().count() > MAX_PROFILE_LABEL_LEN {
        return Err(format!(
            "Profile label must be {MAX_PROFILE_LABEL_LEN} characters or fewer."
        ));
    }
    Ok(cleaned)
}

pub fn parse_and_filter_netscape(text: &str) -> (usize, HashSet<String>, usize, Vec<String>) {
    let mut kept = 0usize;
    let mut skipped = 0usize;
    let mut domains = HashSet::new();
    let mut sanitized_lines = vec![
        "# Netscape HTTP Cookie File".to_string(),
        "# Sanitized by Intense Media Downloader (Spotify domains excluded)".to_string(),
    ];

    for line in text.lines() {
        let s = line.trim();
        if s.is_empty() || (s.starts_with('#') && !s.starts_with("#HttpOnly_")) {
            continue;
        }
        let check = s.strip_prefix("#HttpOnly_").unwrap_or(s);
        let parts: Vec<&str> = check.split('\t').collect();
        if parts.len() < 7 {
            continue;
        }
        let domain = parts[0].trim();
        if is_blocked_domain(domain) {
            skipped += 1;
            continue;
        }
        kept += 1;
        domains.insert(domain.trim_start_matches('.').to_string());
        sanitized_lines.push(line.to_string());
    }
    (kept, domains, skipped, sanitized_lines)
}

#[cfg(target_os = "windows")]
fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len()).map_err(|_| "Cookie payload too large.".to_string())?,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let desc: Vec<u16> = "IMD Cookie Profile\0".encode_utf16().collect();
    let ok = unsafe {
        CryptProtectData(
            &mut input,
            desc.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err("Windows DPAPI failed to encrypt cookie session data.".to_string());
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let mut enc = DPAPI_PREFIX.as_bytes().to_vec();
    enc.extend_from_slice(
        base64::engine::general_purpose::STANDARD
            .encode(slice)
            .as_bytes(),
    );
    unsafe {
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(enc)
}

#[cfg(target_os = "windows")]
fn unprotect_bytes(stored: &[u8]) -> Result<Vec<u8>, String> {
    let text = std::str::from_utf8(stored).unwrap_or("");
    let Some(b64) = text.strip_prefix(DPAPI_PREFIX) else {
        // Legacy plaintext profile (backward compatible)
        return Ok(stored.to_vec());
    };
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| "Stored DPAPI cookie blob is corrupted.".to_string())?;
    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(raw.len()).map_err(|_| "Cookie blob too large.".to_string())?,
        pbData: raw.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err(
            "Windows DPAPI could not decrypt stored session data for the current Windows user."
                .to_string(),
        );
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let plain = slice.to_vec();
    unsafe {
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(plain)
}

#[cfg(not(target_os = "windows"))]
fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>, String> {
    Ok(plain.to_vec())
}

#[cfg(not(target_os = "windows"))]
fn unprotect_bytes(stored: &[u8]) -> Result<Vec<u8>, String> {
    Ok(stored.to_vec())
}

fn write_protected_cookie_file(path: &Path, content: &str) -> Result<(), String> {
    let protected = protect_bytes(content.as_bytes())?;
    std::fs::write(path, protected).map_err(|e| format!("Failed saving protected session file: {e}"))
}

fn read_protected_cookie_file(path: &Path) -> Result<String, String> {
    let raw = std::fs::read(path).map_err(|e| format!("Failed reading session file: {e}"))?;
    let plain = unprotect_bytes(&raw)?;
    String::from_utf8(plain).map_err(|_| "Stored session data is not valid UTF-8.".to_string())
}

/// Short-lived decrypted Netscape cookie file for external tools (`yt-dlp`).
/// Automatically deleted on drop so credentials never persist in plaintext inside temp folders.
pub struct EphemeralCookieFile {
    path: PathBuf,
    delete_on_drop: bool,
}

impl EphemeralCookieFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for EphemeralCookieFile {
    fn drop(&mut self) {
        if self.delete_on_drop {
            // Best-effort overwrite before unlink so transient bytes don't linger
            if let Ok(meta) = std::fs::metadata(&self.path) {
                if meta.len() <= 2 * 1024 * 1024 {
                    let zeros = vec![0u8; meta.len() as usize];
                    let _ = std::fs::write(&self.path, zeros);
                }
            }
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[derive(Clone)]
pub struct CookieManager {
    db: Database,
    storage_dir: PathBuf,
}

impl CookieManager {
    pub fn new(db: Database, storage_dir: Option<PathBuf>) -> Self {
        let dir = storage_dir.unwrap_or_else(get_cookies_dir);
        let _ = std::fs::create_dir_all(&dir);
        Self {
            db,
            storage_dir: dir,
        }
    }

    pub fn import_netscape_file(&self, src: &Path, label: &str) -> Result<CookieProfile, String> {
        if !src.is_file() {
            return Err(format!("Cookie file not found: {}", src.display()));
        }
        let raw = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
        let (count, domains, skipped, lines) = parse_and_filter_netscape(&raw);
        if count == 0 {
            return Err(
                "No valid non-Spotify cookies found in Netscape cookies.txt file.".to_string(),
            );
        }
        let profile_id = new_id("ck");
        let dst = self.storage_dir.join(format!(
            "{profile_id}.{}",
            if cfg!(target_os = "windows") {
                "cookies.dpapi"
            } else {
                "cookies.txt"
            }
        ));
        write_protected_cookie_file(&dst, &format!("{}\n", lines.join("\n")))?;
        let mut sorted_domains: Vec<String> = domains.into_iter().collect();
        sorted_domains.sort();
        sorted_domains.truncate(25);
        let protection_note = if cfg!(target_os = "windows") {
            " Encrypted with Windows DPAPI."
        } else {
            ""
        };
        let notes = if skipped > 0 {
            format!(
                "Imported {count} compatible cookie(s). Excluded {skipped} Spotify domain cookie(s).{protection_note}"
            )
        } else {
            format!("Imported {count} cookie(s).{protection_note}")
        };
        let next_priority = self
            .db
            .list_cookie_profiles()
            .iter()
            .map(|p| p.priority)
            .max()
            .map(|m| m.saturating_add(1))
            .unwrap_or(0);
        let profile = CookieProfile {
            profile_id,
            label: if label.trim().is_empty() {
                src.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Cookies")
                    .to_string()
            } else {
                label.trim().chars().take(MAX_PROFILE_LABEL_LEN).collect()
            },
            source_type: if cfg!(target_os = "windows") {
                "netscape_dpapi".to_string()
            } else {
                "netscape_file".to_string()
            },
            provider_scope: "compatible_authorized".to_string(),
            file_path: Some(dst.to_string_lossy().to_string()),
            browser_name: None,
            browser_profile: None,
            cookie_count: count,
            domains: sorted_domains,
            status: "valid".to_string(),
            last_tested_at: Some(utc_now_iso()),
            notes,
            enabled: true,
            priority: next_priority,
            last_used_at: None,
            last_working_at: None,
            last_error: None,
        };
        self.db.save_cookie_profile(&profile)?;
        Ok(profile)
    }

    /// Imports a social-only Netscape `cookies.txt` file through strict domain & expiry filtering
    /// and encrypts it at rest with Windows DPAPI (never stores unrelated or Spotify/YouTube/Google cookies).
    pub fn import_social_netscape_file(
        &self,
        src: &Path,
        label: &str,
        scopes: &[SocialScope],
    ) -> Result<CookieProfile, String> {
        if !src.is_file() {
            return Err(format!("Cookie file not found: {}", src.display()));
        }
        let active_scopes: Vec<SocialScope> = if scopes.is_empty() {
            SocialScope::all().to_vec()
        } else {
            scopes.to_vec()
        };
        let raw = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
        let parsed = parse_netscape_records(&raw);
        let now_unix = chrono::Utc::now().timestamp();
        let filtered = normalize_and_filter_records(parsed, &active_scopes, now_unix);
        if filtered.records.is_empty() {
            let extra = if filtered.discarded_expired > 0 {
                format!(" ({} matching cookie(s) were expired.)", filtered.discarded_expired)
            } else {
                String::new()
            };
            return Err(format!(
                "No valid, non-expired social cookies found in Netscape cookies.txt file.{extra} Make sure you selected Netscape format while on x.com, instagram.com, facebook.com, or threads.com."
            ));
        }

        let profile_id = new_id("ck");
        let dst = self.storage_dir.join(format!(
            "{profile_id}.{}",
            if cfg!(target_os = "windows") {
                "cookies.dpapi"
            } else {
                "cookies.txt"
            }
        ));
        let serialized = records_to_netscape(&filtered.records);
        write_protected_cookie_file(&dst, &serialized)?;

        let mut sorted_domains = filtered.domains;
        sorted_domains.truncate(25);
        let protection_note = if cfg!(target_os = "windows") {
            " Encrypted with Windows DPAPI."
        } else {
            ""
        };
        let mut detail_parts = vec![format!(
            "Imported {} social cookie(s) across {} domain(s).",
            filtered.records.len(),
            sorted_domains.len()
        )];
        if filtered.discarded_expired > 0 {
            detail_parts.push(format!(
                "Discarded {} expired cookie(s).",
                filtered.discarded_expired
            ));
        }
        if filtered.discarded_unselected > 0 {
            detail_parts.push(format!(
                "Excluded {} unrelated/non-selected domain cookie(s).",
                filtered.discarded_unselected
            ));
        }
        let notes = format!("{}{protection_note}", detail_parts.join(" "));
        let final_label = if label.trim().is_empty() {
            if sorted_domains.iter().any(|d| is_x_auth_domain(d)) {
                "X - Browser Export".to_string()
            } else if sorted_domains.iter().any(|d| d.contains("instagram")) {
                "Instagram - Browser Export".to_string()
            } else {
                src.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Social Session")
                    .to_string()
            }
        } else {
            label.trim().chars().take(MAX_PROFILE_LABEL_LEN).collect()
        };

        let next_priority = self
            .db
            .list_cookie_profiles()
            .iter()
            .map(|p| p.priority)
            .max()
            .map(|m| m.saturating_add(1))
            .unwrap_or(0);
        let profile = CookieProfile {
            profile_id,
            label: final_label,
            source_type: if cfg!(target_os = "windows") {
                "social_netscape_dpapi".to_string()
            } else {
                "social_netscape_file".to_string()
            },
            provider_scope: "social_session".to_string(),
            file_path: Some(dst.to_string_lossy().to_string()),
            browser_name: None,
            browser_profile: None,
            cookie_count: filtered.records.len(),
            domains: sorted_domains,
            status: "valid".to_string(),
            last_tested_at: Some(utc_now_iso()),
            notes,
            enabled: true,
            priority: next_priority,
            last_used_at: None,
            last_working_at: None,
            last_error: None,
        };
        self.db.save_cookie_profile(&profile)?;
        Ok(profile)
    }

    /// Imports a social-only JSON cookie export through strict domain & expiry filtering and DPAPI encryption.
    pub fn import_social_json_export(
        &self,
        src: &Path,
        label: &str,
        scopes: &[SocialScope],
    ) -> Result<CookieProfile, String> {
        if !src.is_file() {
            return Err(format!("JSON cookie export not found: {}", src.display()));
        }
        let active_scopes: Vec<SocialScope> = if scopes.is_empty() {
            SocialScope::all().to_vec()
        } else {
            scopes.to_vec()
        };
        let raw = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
        let val: serde_json::Value =
            serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let items = val
            .as_array()
            .or_else(|| val.get("cookies").and_then(|c| c.as_array()))
            .ok_or_else(|| {
                "Unrecognized JSON cookie export format (expected list of objects).".to_string()
            })?;

        let mut records = Vec::new();
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let domain = obj
                .get("domain")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let value = obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
            if domain.is_empty() || name.is_empty() {
                continue;
            }
            let host_only = obj.get("hostOnly").and_then(|v| v.as_bool());
            let include_subdomains = match host_only {
                Some(true) => false,
                Some(false) => true,
                None => domain.starts_with('.'),
            };
            let path = obj.get("path").and_then(|v| v.as_str()).unwrap_or("/");
            let secure = obj.get("secure").and_then(|v| v.as_bool()).unwrap_or(false);
            let http_only = obj
                .get("httpOnly")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let is_session = obj
                .get("session")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let expiry = if is_session {
                0
            } else {
                obj.get("expirationDate")
                    .or_else(|| obj.get("expires"))
                    .and_then(|v| v.as_f64())
                    .map(|f| f.max(0.0) as i64)
                    .unwrap_or(0)
            };
            records.push(BrowserCookieRecord {
                domain: domain.to_string(),
                include_subdomains,
                path: path.to_string(),
                secure,
                http_only,
                expiry,
                name: name.to_string(),
                value: value.to_string(),
            });
        }

        let now_unix = chrono::Utc::now().timestamp();
        let filtered = normalize_and_filter_records(records, &active_scopes, now_unix);
        if filtered.records.is_empty() {
            return Err("No valid, non-expired social cookies found in JSON export.".to_string());
        }

        let profile_id = new_id("ck");
        let dst = self.storage_dir.join(format!(
            "{profile_id}.{}",
            if cfg!(target_os = "windows") {
                "cookies.dpapi"
            } else {
                "cookies.txt"
            }
        ));
        write_protected_cookie_file(&dst, &records_to_netscape(&filtered.records))?;

        let mut sorted_domains = filtered.domains;
        sorted_domains.truncate(25);
        let protection_note = if cfg!(target_os = "windows") {
            " Encrypted with Windows DPAPI."
        } else {
            ""
        };
        let next_priority = self
            .db
            .list_cookie_profiles()
            .iter()
            .map(|p| p.priority)
            .max()
            .map(|m| m.saturating_add(1))
            .unwrap_or(0);
        let default_json_label = if sorted_domains.iter().any(|d| is_x_auth_domain(d)) {
            "X - JSON Export"
        } else if sorted_domains.iter().any(|d| d.contains("instagram")) {
            "Instagram - JSON Export"
        } else {
            "Social - JSON Export"
        };
        let profile = CookieProfile {
            profile_id,
            label: if label.trim().is_empty() {
                default_json_label.to_string()
            } else {
                label.trim().chars().take(MAX_PROFILE_LABEL_LEN).collect()
            },
            source_type: if cfg!(target_os = "windows") {
                "social_json_dpapi".to_string()
            } else {
                "social_json_export".to_string()
            },
            provider_scope: "social_session".to_string(),
            file_path: Some(dst.to_string_lossy().to_string()),
            browser_name: None,
            browser_profile: None,
            cookie_count: filtered.records.len(),
            domains: sorted_domains,
            status: "valid".to_string(),
            last_tested_at: Some(utc_now_iso()),
            notes: format!(
                "Converted {} social cookie(s). Excluded {} unrelated and {} expired cookie(s).{protection_note}",
                filtered.records.len(),
                filtered.discarded_unselected,
                filtered.discarded_expired
            ),
            enabled: true,
            priority: next_priority,
            last_used_at: None,
            last_working_at: None,
            last_error: None,
        };
        self.db.save_cookie_profile(&profile)?;
        Ok(profile)
    }

    /// Saves normalized cookies extracted from an explicitly authorized local browser profile
    /// through the exact same domain allowlist, expiry check, and DPAPI encryption workflow.
    pub fn import_social_browser_cookies(
        &self,
        browser: BrowserKind,
        browser_profile: &str,
        label: &str,
        records: &[BrowserCookieRecord],
        scopes: &[SocialScope],
        prior_discarded_expired: usize,
        prior_discarded_unselected: usize,
    ) -> Result<CookieProfile, String> {
        let now_unix = chrono::Utc::now().timestamp();
        let filtered = normalize_and_filter_records(records.to_vec(), scopes, now_unix);
        if filtered.records.is_empty() {
            return Err("No valid, non-expired social cookies remained after filtering.".to_string());
        }
        let profile_id = new_id("ck");
        let dst = self.storage_dir.join(format!(
            "{profile_id}.{}",
            if cfg!(target_os = "windows") {
                "cookies.dpapi"
            } else {
                "cookies.txt"
            }
        ));
        write_protected_cookie_file(&dst, &records_to_netscape(&filtered.records))?;

        let mut sorted_domains = filtered.domains;
        sorted_domains.truncate(25);
        let protection_note = if cfg!(target_os = "windows") {
            " Encrypted with Windows DPAPI."
        } else {
            ""
        };
        let total_expired = prior_discarded_expired + filtered.discarded_expired;
        let total_unselected = prior_discarded_unselected + filtered.discarded_unselected;
        let mut note_parts = vec![format!(
            "Imported {} social cookie(s) from {} ({}).",
            filtered.records.len(),
            browser.display_name(),
            browser_profile
        )];
        if total_expired > 0 {
            note_parts.push(format!("Discarded {total_expired} expired cookie(s)."));
        }
        if total_unselected > 0 {
            note_parts.push(format!("Excluded {total_unselected} unrelated cookie(s)."));
        }

        let next_priority = self
            .db
            .list_cookie_profiles()
            .iter()
            .map(|p| p.priority)
            .max()
            .map(|m| m.saturating_add(1))
            .unwrap_or(0);
        let profile = CookieProfile {
            profile_id,
            label: if label.trim().is_empty() {
                format!("Social - {} ({})", browser.display_name(), browser_profile)
            } else {
                label.trim().chars().take(MAX_PROFILE_LABEL_LEN).collect()
            },
            source_type: if cfg!(target_os = "windows") {
                "browser_dpapi".to_string()
            } else {
                "browser_import".to_string()
            },
            provider_scope: "social_session".to_string(),
            file_path: Some(dst.to_string_lossy().to_string()),
            browser_name: Some(browser.display_name().to_string()),
            browser_profile: Some(browser_profile.to_string()),
            cookie_count: filtered.records.len(),
            domains: sorted_domains,
            status: "valid".to_string(),
            last_tested_at: Some(utc_now_iso()),
            notes: format!("{}{protection_note}", note_parts.join(" ")),
            enabled: true,
            priority: next_priority,
            last_used_at: None,
            last_working_at: None,
            last_error: None,
        };
        self.db.save_cookie_profile(&profile)?;
        Ok(profile)
    }

    /// Inspects a stored cookie profile strictly for social session health without returning values.
    /// Returns `(profile, valid_social_count, expired_social_count, matching_domains)`.
    pub fn inspect_social_profile(
        &self,
        profile_id: &str,
    ) -> Result<(CookieProfile, usize, usize, Vec<String>), String> {
        let prof = self
            .db
            .list_cookie_profiles()
            .into_iter()
            .find(|p| p.profile_id == profile_id)
            .ok_or_else(|| "Cookie profile not found.".to_string())?;
        let Some(ref fp) = prof.file_path else {
            return Ok((prof, 0, 0, Vec::new()));
        };
        let p = Path::new(fp);
        if !p.is_file() {
            return Ok((prof, 0, 0, Vec::new()));
        }
        let raw = read_protected_cookie_file(p)?;
        let records = parse_netscape_records(&raw);
        let now_unix = chrono::Utc::now().timestamp();
        let all_scopes = SocialScope::all();
        let mut valid_count = 0usize;
        let mut expired_count = 0usize;
        let mut domains = std::collections::BTreeSet::new();
        for rec in records {
            if !is_domain_in_scopes(&rec.domain, all_scopes) {
                continue;
            }
            if rec.expiry > 0 && rec.expiry <= now_unix {
                expired_count += 1;
            } else {
                valid_count += 1;
                domains.insert(normalize_domain_bare(&rec.domain));
            }
        }
        Ok((prof, valid_count, expired_count, domains.into_iter().collect()))
    }

    pub fn import_json_export(&self, src: &Path, label: &str) -> Result<CookieProfile, String> {
        if !src.is_file() {
            return Err(format!("JSON cookie export not found: {}", src.display()));
        }
        let raw = std::fs::read_to_string(src).map_err(|e| e.to_string())?;
        let val: serde_json::Value =
            serde_json::from_str(raw.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let items = val
            .as_array()
            .or_else(|| val.get("cookies").and_then(|c| c.as_array()))
            .ok_or_else(|| {
                "Unrecognized JSON cookie export format (expected list of objects).".to_string()
            })?;

        let mut lines = vec![
            "# Netscape HTTP Cookie File".to_string(),
            "# Converted by Intense Media Downloader (Spotify domains excluded)".to_string(),
        ];
        let mut domains = HashSet::new();
        let mut kept = 0usize;
        let mut skipped = 0usize;
        for item in items {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let domain = obj
                .get("domain")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let name = obj
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let value = obj.get("value").and_then(|v| v.as_str()).unwrap_or("");
            if domain.is_empty() || name.is_empty() {
                continue;
            }
            if is_blocked_domain(domain) {
                skipped += 1;
                continue;
            }
            let include_sub = if domain.starts_with('.') {
                "TRUE"
            } else {
                "FALSE"
            };
            let path = obj.get("path").and_then(|v| v.as_str()).unwrap_or("/");
            let secure = if obj.get("secure").and_then(|v| v.as_bool()).unwrap_or(false) {
                "TRUE"
            } else {
                "FALSE"
            };
            let expiry = obj
                .get("expirationDate")
                .or_else(|| obj.get("expires"))
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0) as i64;
            lines.push(format!(
                "{domain}\t{include_sub}\t{path}\t{secure}\t{expiry}\t{name}\t{value}"
            ));
            domains.insert(domain.trim_start_matches('.').to_string());
            kept += 1;
        }
        if kept == 0 {
            return Err("No valid non-Spotify cookies found in JSON export.".to_string());
        }
        let profile_id = new_id("ck");
        let dst = self.storage_dir.join(format!(
            "{profile_id}.{}",
            if cfg!(target_os = "windows") {
                "cookies.dpapi"
            } else {
                "cookies.txt"
            }
        ));
        write_protected_cookie_file(&dst, &format!("{}\n", lines.join("\n")))?;
        let mut sorted_domains: Vec<String> = domains.into_iter().collect();
        sorted_domains.sort();
        sorted_domains.truncate(25);
        let protection_note = if cfg!(target_os = "windows") {
            " Encrypted with Windows DPAPI."
        } else {
            ""
        };
        let next_priority = self
            .db
            .list_cookie_profiles()
            .iter()
            .map(|p| p.priority)
            .max()
            .map(|m| m.saturating_add(1))
            .unwrap_or(0);
        let profile = CookieProfile {
            profile_id,
            label: if label.trim().is_empty() {
                src.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Cookies")
                    .to_string()
            } else {
                label.trim().chars().take(MAX_PROFILE_LABEL_LEN).collect()
            },
            source_type: if cfg!(target_os = "windows") {
                "json_dpapi".to_string()
            } else {
                "json_export".to_string()
            },
            provider_scope: "compatible_authorized".to_string(),
            file_path: Some(dst.to_string_lossy().to_string()),
            browser_name: None,
            browser_profile: None,
            cookie_count: kept,
            domains: sorted_domains,
            status: "valid".to_string(),
            last_tested_at: Some(utc_now_iso()),
            notes: if skipped > 0 {
                format!(
                    "Converted {kept} compatible cookie(s). Excluded {skipped} Spotify cookie(s).{protection_note}"
                )
            } else {
                format!("Converted {kept} cookie(s).{protection_note}")
            },
            enabled: true,
            priority: next_priority,
            last_used_at: None,
            last_working_at: None,
            last_error: None,
        };
        self.db.save_cookie_profile(&profile)?;
        Ok(profile)
    }

    pub fn test_profile(&self, profile_id: &str) -> Result<CookieProfile, String> {
        let mut prof = self
            .db
            .list_cookie_profiles()
            .into_iter()
            .find(|p| p.profile_id == profile_id)
            .ok_or_else(|| "Cookie profile not found.".to_string())?;
        prof.last_tested_at = Some(utc_now_iso());
        if let Some(ref fp) = prof.file_path {
            let p = Path::new(fp);
            if p.is_file() {
                let raw = read_protected_cookie_file(p)?;
                let (count, domains, skipped, _) = parse_and_filter_netscape(&raw);
                prof.cookie_count = count;
                let mut d: Vec<String> = domains.into_iter().collect();
                d.sort();
                d.truncate(25);
                prof.domains = d;
                prof.status = if count > 0 { "valid" } else { "empty" }.to_string();
                let enc_label = if fp.ends_with(".dpapi") {
                    " (DPAPI encrypted)"
                } else {
                    ""
                };
                prof.notes = format!(
                    "Verified {count} non-Spotify cookie(s) across {} domain(s){enc_label}.{}",
                    prof.domains.len(),
                    if skipped > 0 {
                        format!(" ({skipped} Spotify cookie(s) ignored.)")
                    } else {
                        String::new()
                    }
                );
            } else {
                prof.status = "missing_file".to_string();
                prof.notes = "Stored cookie file is missing on disk.".to_string();
            }
        }
        self.db.save_cookie_profile(&prof)?;
        Ok(prof)
    }

    pub fn remove_profile(&self, profile_id: &str) {
        if let Some(prof) = self
            .db
            .list_cookie_profiles()
            .into_iter()
            .find(|p| p.profile_id == profile_id)
        {
            if let Some(fp) = prof.file_path {
                secure_remove_file(Path::new(&fp));
            }
        }
        self.db.delete_cookie_profile(profile_id);
    }

    /// Removes all Meta/social session cookies from stored profiles, deleting profiles that only held social cookies.
    pub fn clear_social_sessions(&self) -> Result<usize, String> {
        let profiles = self.db.list_cookie_profiles();
        let mut removed_cookies = 0usize;
        for mut prof in profiles {
            let Some(ref fp) = prof.file_path else {
                continue;
            };
            let p = Path::new(fp);
            if !p.is_file() {
                continue;
            }
            let Ok(raw) = read_protected_cookie_file(p) else {
                continue;
            };
            let mut kept_lines = vec![
                "# Netscape HTTP Cookie File".to_string(),
                "# Sanitized by Intense Media Downloader (social session cookies cleared)"
                    .to_string(),
            ];
            let mut kept_domains = HashSet::new();
            let mut kept_count = 0usize;
            let mut social_removed = 0usize;
            for line in raw.lines() {
                let s = line.trim();
                if s.is_empty() || (s.starts_with('#') && !s.starts_with("#HttpOnly_")) {
                    continue;
                }
                let check = s.strip_prefix("#HttpOnly_").unwrap_or(s);
                let parts: Vec<&str> = check.split('\t').collect();
                if parts.len() < 7 {
                    continue;
                }
                let domain = parts[0].trim();
                if is_social_domain(domain) {
                    social_removed += 1;
                    continue;
                }
                if is_blocked_domain(domain) {
                    continue;
                }
                kept_count += 1;
                kept_domains.insert(domain.trim_start_matches('.').to_string());
                kept_lines.push(line.to_string());
            }
            if social_removed == 0 {
                continue;
            }
            removed_cookies += social_removed;
            if kept_count == 0 {
                secure_remove_file(p);
                self.db.delete_cookie_profile(&prof.profile_id);
            } else {
                write_protected_cookie_file(p, &format!("{}\n", kept_lines.join("\n")))?;
                let mut d: Vec<String> = kept_domains.into_iter().collect();
                d.sort();
                d.truncate(25);
                prof.domains = d;
                prof.cookie_count = kept_count;
                prof.last_tested_at = Some(utc_now_iso());
                prof.notes = format!(
                    "Cleared {social_removed} social session cookie(s); {kept_count} other cookie(s) remain."
                );
                self.db.save_cookie_profile(&prof)?;
            }
        }
        Ok(removed_cookies)
    }

    pub fn rename_profile(&self, profile_id: &str, raw_label: &str) -> Result<CookieProfile, String> {
        let pid = profile_id.trim();
        if pid.is_empty() {
            return Err("Invalid cookie profile ID.".to_string());
        }
        let next_label = validate_profile_label(raw_label)?;
        let mut updated: Option<CookieProfile> = None;
        self.db.update_cookie_profiles_tx(|profiles| {
            let duplicate = profiles.iter().any(|p| {
                p.profile_id != pid && p.label.trim().eq_ignore_ascii_case(&next_label)
            });
            if duplicate {
                return Err(format!(
                    "Another cookie profile is already named \"{next_label}\". Choose a unique label."
                ));
            }
            let target = profiles
                .iter_mut()
                .find(|p| p.profile_id == pid)
                .ok_or_else(|| "Cookie profile not found.".to_string())?;
            target.label = next_label.clone();
            updated = Some(target.clone());
            Ok(())
        })?;
        updated.ok_or_else(|| "Cookie profile not found.".to_string())
    }

    pub fn set_profile_enabled(&self, profile_id: &str, enabled: bool) -> Result<CookieProfile, String> {
        let pid = profile_id.trim();
        if pid.is_empty() {
            return Err("Invalid cookie profile ID.".to_string());
        }
        let mut updated: Option<CookieProfile> = None;
        self.db.update_cookie_profiles_tx(|profiles| {
            let target = profiles
                .iter_mut()
                .find(|p| p.profile_id == pid)
                .ok_or_else(|| "Cookie profile not found.".to_string())?;
            target.enabled = enabled;
            updated = Some(target.clone());
            Ok(())
        })?;
        updated.ok_or_else(|| "Cookie profile not found.".to_string())
    }

    pub fn reorder_profiles(&self, ordered_ids: &[String]) -> Result<Vec<CookieProfile>, String> {
        let mut seen = HashSet::new();
        for id in ordered_ids {
            let t = id.trim();
            if t.is_empty() || !seen.insert(t.to_string()) {
                return Err("Invalid or duplicate profile ID in reorder list.".to_string());
            }
        }
        self.db.update_cookie_profiles_tx(|profiles| {
            let mut next_prio: i32 = 0;
            for id in ordered_ids {
                if let Some(p) = profiles.iter_mut().find(|p| p.profile_id == id.trim()) {
                    p.priority = next_prio;
                    next_prio = next_prio.saturating_add(1);
                }
            }
            for p in profiles.iter_mut() {
                if !seen.contains(&p.profile_id) {
                    p.priority = next_prio;
                    next_prio = next_prio.saturating_add(1);
                }
            }
            Ok(())
        })
    }

    /// Updates sanitized runtime outcome metadata for a profile without exposing any cookie values.
    pub fn mark_profile_outcome(
        &self,
        profile_id: &str,
        status: &str,
        worked: bool,
        error: Option<&str>,
    ) {
        let pid = profile_id.trim().to_string();
        let now = utc_now_iso();
        let safe_err = error.map(|e| {
            let redacted = crate::logging::redact_secrets(e);
            redacted.chars().take(240).collect::<String>()
        });
        let status_owned = status.to_string();
        let _ = self.db.update_cookie_profiles_tx(|profiles| {
            if let Some(p) = profiles.iter_mut().find(|p| p.profile_id == pid) {
                p.last_used_at = Some(now.clone());
                p.last_tested_at = Some(now.clone());
                p.status = status_owned;
                if worked {
                    p.last_working_at = Some(now.clone());
                    p.last_error = None;
                } else {
                    p.last_error = safe_err;
                }
            }
            Ok(())
        });
    }

    /// Returns enabled, compatible cookie profiles for a social platform in deterministic priority order.
    /// `legacy_preferred_id` only breaks ties when profiles share the default priority `0`.
    pub fn list_candidate_profiles_for_platform(
        &self,
        platform: crate::social::SocialPlatform,
        legacy_preferred_id: Option<&str>,
    ) -> Vec<CookieProfile> {
        let mut candidates: Vec<CookieProfile> = self
            .db
            .list_cookie_profiles()
            .into_iter()
            .filter(|p| {
                p.enabled
                    && p.status != "missing_file"
                    && p.status != "empty"
                    && p.file_path.as_deref().is_some_and(|fp| Path::new(fp).is_file())
                    && profile_matches_social_platform(p, platform)
            })
            .collect();
        candidates.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| {
                    let a_pref = legacy_preferred_id.is_some_and(|id| a.profile_id == id);
                    let b_pref = legacy_preferred_id.is_some_and(|id| b.profile_id == id);
                    b_pref.cmp(&a_pref)
                })
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        candidates
    }

    /// Returns enabled cookie profiles containing cookies compatible with `target_host`
    /// (excluding Spotify domains and unrelated hosts) in deterministic priority order.
    pub fn list_candidate_profiles_for_host(
        &self,
        target_host: &str,
        legacy_preferred_id: Option<&str>,
    ) -> Vec<CookieProfile> {
        let host = target_host.trim().to_ascii_lowercase();
        if host.is_empty() || is_blocked_domain(&host) {
            return Vec::new();
        }
        let mut candidates: Vec<CookieProfile> = self
            .db
            .list_cookie_profiles()
            .into_iter()
            .filter(|p| {
                p.enabled
                    && p.status != "missing_file"
                    && p.status != "empty"
                    && p.file_path.as_deref().is_some_and(|fp| Path::new(fp).is_file())
                    && p.domains.iter().any(|d| host_matches_domain(&host, d))
            })
            .collect();
        candidates.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| {
                    let a_pref = legacy_preferred_id.is_some_and(|id| a.profile_id == id);
                    let b_pref = legacy_preferred_id.is_some_and(|id| b.profile_id == id);
                    b_pref.cmp(&a_pref)
                })
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        candidates
    }

    /// Reads one cookie's value for an exact host strictly for internal request headers
    /// (for example `ct0` → `x-csrf-token` on `x.com`). Never logged or exposed to UI.
    pub fn read_cookie_value_for_host(
        &self,
        profile_id: &str,
        target_host: &str,
        cookie_name: &str,
    ) -> Option<String> {
        let host = target_host.trim().to_ascii_lowercase();
        if is_blocked_domain(&host) || !is_social_domain(&host) {
            return None;
        }
        if host_matches_domain(&host, "twimg.com") {
            return None;
        }
        let path = self.active_cookiefile(Some(profile_id))?;
        let raw = read_protected_cookie_file(&path).ok()?;
        let now_ts = chrono::Utc::now().timestamp();
        for rec in parse_netscape_records(&raw) {
            if is_blocked_domain(&rec.domain) || !is_social_domain(&rec.domain) {
                continue;
            }
            let bare = normalize_domain_bare(&rec.domain);
            let matches = if rec.include_subdomains {
                host == bare || host.ends_with(&format!(".{bare}"))
            } else {
                host == bare
            };
            if !matches || (rec.expiry > 0 && rec.expiry <= now_ts) {
                continue;
            }
            if rec.name == cookie_name && !rec.value.is_empty() {
                return Some(rec.value);
            }
        }
        None
    }

    pub fn active_cookiefile(&self, profile_id: Option<&str>) -> Option<PathBuf> {
        let id = profile_id?;
        self.db
            .list_cookie_profiles()
            .into_iter()
            .find(|p| p.profile_id == id)
            .and_then(|p| p.file_path)
            .map(PathBuf::from)
            .filter(|p| p.is_file())
    }

    /// Materialize a decrypted ephemeral cookie file ONLY for a single child-process invocation.
    /// Legacy plaintext `.cookies.txt` profiles are returned directly without deletion.
    pub fn materialize_ephemeral(&self, profile_id: Option<&str>) -> Option<EphemeralCookieFile> {
        let path = self.active_cookiefile(profile_id)?;
        let raw = std::fs::read(&path).ok()?;
        let is_dpapi = raw.starts_with(DPAPI_PREFIX.as_bytes());
        if !is_dpapi {
            return Some(EphemeralCookieFile {
                path,
                delete_on_drop: false,
            });
        }
        let plain = unprotect_bytes(&raw).ok()?;
        let tmp_dir = get_work_dir().join("ephemeral_cookies");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let tmp_path = tmp_dir.join(format!("{}.cookies.txt", new_id("tmpck")));
        std::fs::write(&tmp_path, &plain).ok()?;
        Some(EphemeralCookieFile {
            path: tmp_path,
            delete_on_drop: true,
        })
    }

    /// Build a safe HTTP `Cookie` header strictly for matching social domains when user explicitly opted in.
    /// Returns `None` if no matching cookies exist. Respects `include_subdomains`, `expiry`, and refuses
    /// forwarding session cookies to `twimg.com` media CDNs or unrelated hosts. Values are NEVER logged.
    pub fn build_cookie_header_for_host(
        &self,
        profile_id: Option<&str>,
        target_host: &str,
    ) -> Option<String> {
        let path = self.active_cookiefile(profile_id)?;
        let raw = read_protected_cookie_file(&path).ok()?;
        let host = target_host.trim().to_ascii_lowercase();
        if !is_social_domain(&host) || is_blocked_domain(&host) {
            return None;
        }
        // Never forward X session cookies to media CDN hosts (pbs.twimg.com / video.twimg.com).
        if host_matches_domain(&host, "twimg.com") {
            return None;
        }
        let now_ts = chrono::Utc::now().timestamp();
        let mut pairs = Vec::new();
        for rec in parse_netscape_records(&raw) {
            if is_blocked_domain(&rec.domain) || !is_social_domain(&rec.domain) {
                continue;
            }
            let bare = normalize_domain_bare(&rec.domain);
            let matches = if rec.include_subdomains {
                host == bare || host.ends_with(&format!(".{bare}"))
            } else {
                host == bare
            };
            if !matches {
                continue;
            }
            if rec.expiry > 0 && rec.expiry <= now_ts {
                continue;
            }
            let name = rec.name.trim();
            if !name.is_empty() {
                pairs.push(format!("{name}={}", rec.value));
            }
        }
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    /// Returns true if any enabled profile holds cookies for social platforms (or a specific profile ID does).
    pub fn has_enabled_social_profile_for(
        &self,
        platform: crate::social::SocialPlatform,
        legacy_preferred_id: Option<&str>,
    ) -> bool {
        !self
            .list_candidate_profiles_for_platform(platform, legacy_preferred_id)
            .is_empty()
    }

    pub fn profile_has_social_cookies(&self, profile_id: Option<&str>) -> bool {
        let Some(prof) = profile_id.and_then(|id| {
            self.db
                .list_cookie_profiles()
                .into_iter()
                .find(|p| p.profile_id == id)
        }) else {
            return false;
        };
        prof.enabled && prof.domains.iter().any(|d| is_social_domain(d))
    }
}

fn secure_remove_file(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() <= 2 * 1024 * 1024 {
            let zeros = vec![0u8; meta.len() as usize];
            let _ = std::fs::write(path, zeros);
        }
    }
    let _ = std::fs::remove_file(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_spotify_domains_from_netscape_cookies() {
        let sample = "# Netscape\n.spotify.com\tTRUE\t/\tTRUE\t9999999999\tsp_dc\tsecret\n.youtube.com\tTRUE\t/\tTRUE\t9999999999\tPREF\tval\n";
        let (kept, domains, skipped, lines) = parse_and_filter_netscape(sample);
        assert_eq!(kept, 1);
        assert_eq!(skipped, 1);
        assert!(domains.contains("youtube.com"));
        assert!(!lines.join("\n").contains("sp_dc"));
    }

    #[test]
    fn dpapi_roundtrip_and_social_session_clear() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("ck.db"))).unwrap();
        let mgr = CookieManager::new(db.clone(), Some(tmp.path().join("cookies")));
        let sample = tmp.path().join("raw.cookies.txt");
        std::fs::write(
            &sample,
            "# Netscape\n.instagram.com\tTRUE\t/\tTRUE\t2147483647\tsessionid\tsecret_val\n.youtube.com\tTRUE\t/\tTRUE\t2147483647\tPREF\tkeep\n",
        )
        .unwrap();
        let prof = mgr.import_netscape_file(&sample, "Test Social").unwrap();
        let stored_path = PathBuf::from(prof.file_path.as_ref().unwrap());
        let stored_bytes = std::fs::read(&stored_path).unwrap();
        if cfg!(target_os = "windows") {
            assert!(stored_bytes.starts_with(DPAPI_PREFIX.as_bytes()));
            assert!(
                !String::from_utf8_lossy(&stored_bytes).contains("secret_val"),
                "DPAPI stored file must not contain plaintext cookie values!"
            );
        }
        let header = mgr
            .build_cookie_header_for_host(Some(&prof.profile_id), "www.instagram.com")
            .unwrap();
        assert_eq!(header, "sessionid=secret_val");
        assert!(mgr
            .build_cookie_header_for_host(Some(&prof.profile_id), "open.spotify.com")
            .is_none());

        // Ephemeral file decrypts and deletes on drop
        let eph_path = {
            let eph = mgr.materialize_ephemeral(Some(&prof.profile_id)).unwrap();
            let txt = std::fs::read_to_string(eph.path()).unwrap();
            assert!(txt.contains("sessionid"));
            eph.path().to_path_buf()
        };
        if cfg!(target_os = "windows") {
            assert!(!eph_path.exists(), "Ephemeral decrypted file must be deleted on drop");
        }

        // Clearing social sessions removes IG cookie while keeping YT cookie
        let removed = mgr.clear_social_sessions().unwrap();
        assert_eq!(removed, 1);
        assert!(mgr
            .build_cookie_header_for_host(Some(&prof.profile_id), "www.instagram.com")
            .is_none());
        let tested = mgr.test_profile(&prof.profile_id).unwrap();
        assert_eq!(tested.cookie_count, 1);
        assert_eq!(tested.domains, vec!["youtube.com".to_string()]);
    }

    #[test]
    fn social_netscape_json_and_browser_importers_filter_and_preserve_flags() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("soc_ck.db"))).unwrap();
        let mgr = CookieManager::new(db, Some(tmp.path().join("cookies")));
        let sample = tmp.path().join("ig_export.txt");
        let content = concat!(
            "# Netscape HTTP Cookie File\n",
            "#HttpOnly_.instagram.com\tTRUE\t/\tTRUE\t2147483647\tsessionid\tig_secret_xyz\n",
            "www.instagram.com\tFALSE\t/\tTRUE\t0\tcsrftoken\tcsrf_session_zero\n",
            ".instagram.com\tTRUE\t/\tTRUE\t1000\texpired_ig\tshould_drop\n",
            ".spotify.com\tTRUE\t/\tTRUE\t2147483647\tsp_dc\tnever_store\n",
            ".youtube.com\tTRUE\t/\tTRUE\t2147483647\tSAPISID\tnever_store_yt\n",
            ".google.com\tTRUE\t/\tTRUE\t2147483647\tSID\tnever_store_g\n",
            ".facebook.com\tTRUE\t/\tTRUE\t2147483647\tc_user\tfb_unselected\n",
        );
        std::fs::write(&sample, content).unwrap();

        let prof = mgr
            .import_social_netscape_file(&sample, "Instagram - Chrome", &[SocialScope::Instagram])
            .unwrap();
        assert_eq!(prof.provider_scope, "social_session");
        assert_eq!(prof.label, "Instagram - Chrome");
        assert_eq!(prof.cookie_count, 2);
        assert_eq!(prof.domains, vec!["instagram.com".to_string(), "www.instagram.com".to_string()]);
        assert!(!prof.notes.contains("ig_secret_xyz"));

        let stored = read_protected_cookie_file(Path::new(prof.file_path.as_ref().unwrap())).unwrap();
        assert!(stored.contains("#HttpOnly_.instagram.com\tTRUE\t/\tTRUE\t2147483647\tsessionid\t"));
        assert!(stored.contains("www.instagram.com\tFALSE\t/\tTRUE\t0\tcsrftoken\t"));
        assert!(!stored.contains("expired_ig"));
        assert!(!stored.contains("spotify"));
        assert!(!stored.contains("youtube"));
        assert!(!stored.contains("google"));
        assert!(!stored.contains("facebook"));

        let (_inspected, valid_n, expired_n, doms) = mgr.inspect_social_profile(&prof.profile_id).unwrap();
        assert_eq!(valid_n, 2);
        assert_eq!(expired_n, 0);
        assert_eq!(doms, vec!["instagram.com".to_string(), "www.instagram.com".to_string()]);

        // Browser cookie import round-trip through same encrypted CookieManager workflow
        let recs = vec![BrowserCookieRecord {
            domain: ".instagram.com".into(),
            include_subdomains: true,
            path: "/".into(),
            secure: true,
            http_only: true,
            expiry: 0,
            name: "sessionid".into(),
            value: "browser_ig_secret".into(),
        }];
        let bprof = mgr
            .import_social_browser_cookies(
                BrowserKind::Firefox,
                "Personal",
                "Instagram - Firefox",
                &recs,
                &[SocialScope::Instagram],
                0,
                0,
            )
            .unwrap();
        assert_eq!(bprof.browser_name.as_deref(), Some("Firefox"));
        assert_eq!(bprof.browser_profile.as_deref(), Some("Personal"));
        assert_eq!(bprof.cookie_count, 1);
        assert!(!bprof.notes.contains("browser_ig_secret"));
        let hdr = mgr
            .build_cookie_header_for_host(Some(&bprof.profile_id), "www.instagram.com")
            .unwrap();
        assert_eq!(hdr, "sessionid=browser_ig_secret");
    }

    #[test]
    fn legacy_cookie_profile_migrates_enabled_rename_reorder_and_domain_scoping() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("mig_ck.db"))).unwrap();
        let mgr = CookieManager::new(db.clone(), Some(tmp.path().join("cookies")));

        // Legacy serialized profile missing v7.0.1 fields (`enabled`, `priority`, etc.)
        let legacy_json = serde_json::json!({
            "profile_id": "ck_legacy1",
            "label": "Legacy Profile",
            "source_type": "social_netscape_file",
            "provider_scope": "social_session",
            "file_path": null,
            "browser_name": null,
            "browser_profile": null,
            "cookie_count": 1,
            "domains": ["x.com"],
            "status": "valid",
            "last_tested_at": null,
            "notes": ""
        });
        let migrated: CookieProfile = serde_json::from_value(legacy_json).unwrap();
        assert!(migrated.enabled, "Legacy cookie profile must migrate to enabled=true");
        assert_eq!(migrated.priority, 0);

        let f_x1 = tmp.path().join("x1.txt");
        let f_x2 = tmp.path().join("x2.txt");
        let f_ig = tmp.path().join("ig.txt");
        std::fs::write(
            &f_x1,
            "# Netscape HTTP Cookie File\n.x.com\tTRUE\t/\tTRUE\t2147483647\tauth_token\tsecret_x1\n.x.com\tTRUE\t/\tTRUE\t2147483647\tct0\tcsrf_x1\n",
        )
        .unwrap();
        std::fs::write(
            &f_x2,
            "# Netscape HTTP Cookie File\n.twitter.com\tTRUE\t/\tTRUE\t2147483647\tauth_token\tsecret_x2\n",
        )
        .unwrap();
        std::fs::write(
            &f_ig,
            "# Netscape HTTP Cookie File\n.instagram.com\tTRUE\t/\tTRUE\t2147483647\tsessionid\tsecret_ig\n",
        )
        .unwrap();

        let p_x1 = mgr
            .import_social_netscape_file(&f_x1, "X Main", &[SocialScope::X])
            .unwrap();
        let p_x2 = mgr
            .import_social_netscape_file(&f_x2, "X Backup", &[SocialScope::X])
            .unwrap();
        let p_ig = mgr
            .import_social_netscape_file(&f_ig, "IG Only", &[SocialScope::Instagram])
            .unwrap();

        // Rename validation: trim, reject empty, reject duplicate, reject > 64 chars
        let renamed = mgr.rename_profile(&p_x1.profile_id, "  X Primary  ").unwrap();
        assert_eq!(renamed.label, "X Primary");
        assert!(mgr.rename_profile(&p_x1.profile_id, "   ").is_err());
        assert!(mgr.rename_profile(&p_x1.profile_id, "x backup").is_err());
        assert!(mgr.rename_profile(&p_x1.profile_id, &"a".repeat(65)).is_err());

        // Candidate selection filters strictly by domain and respects enabled + order
        let x_cands = mgr.list_candidate_profiles_for_platform(crate::social::SocialPlatform::X, None);
        assert_eq!(
            x_cands.iter().map(|p| p.profile_id.as_str()).collect::<Vec<_>>(),
            vec![p_x1.profile_id.as_str(), p_x2.profile_id.as_str()]
        );

        // Reorder puts X Backup first
        mgr.reorder_profiles(&[
            p_x2.profile_id.clone(),
            p_x1.profile_id.clone(),
            p_ig.profile_id.clone(),
        ])
        .unwrap();
        let x_reordered = mgr.list_candidate_profiles_for_platform(crate::social::SocialPlatform::X, None);
        assert_eq!(x_reordered[0].profile_id, p_x2.profile_id);
        assert_eq!(x_reordered[1].profile_id, p_x1.profile_id);

        // Disable first profile — only second profile remains candidate
        mgr.set_profile_enabled(&p_x2.profile_id, false).unwrap();
        let x_enabled = mgr.list_candidate_profiles_for_platform(crate::social::SocialPlatform::X, None);
        assert_eq!(x_enabled.len(), 1);
        assert_eq!(x_enabled[0].profile_id, p_x1.profile_id);

        // Never forward X cookies to pbs.twimg.com or unrelated domains
        assert!(mgr
            .build_cookie_header_for_host(Some(&p_x1.profile_id), "x.com")
            .is_some());
        assert!(mgr
            .build_cookie_header_for_host(Some(&p_x1.profile_id), "pbs.twimg.com")
            .is_none());
        assert!(mgr
            .build_cookie_header_for_host(Some(&p_x1.profile_id), "video.twimg.com")
            .is_none());
        assert!(mgr
            .build_cookie_header_for_host(Some(&p_x1.profile_id), "www.instagram.com")
            .is_none());

        // Redact secrets when recording outcome
        mgr.mark_profile_outcome(&p_x1.profile_id, "expired", false, Some("failed with auth_token=secret_x1"));
        let after = db.list_cookie_profiles().into_iter().find(|p| p.profile_id == p_x1.profile_id).unwrap();
        assert!(!after.last_error.unwrap_or_default().contains("secret_x1"));

        // Fallback decision matrix
        use crate::social::SocialErrorKind;
        assert!(should_rotate_cookie_profile(SocialErrorKind::LoginRequired, Some(401), "Unauthorized"));
        assert!(should_rotate_cookie_profile(SocialErrorKind::LoginRequired, None, "Session expired, sign in again"));
        assert!(!should_rotate_cookie_profile(SocialErrorKind::RateLimited, Some(429), "HTTP 429 rate limit"));
        assert!(!should_rotate_cookie_profile(SocialErrorKind::ChallengeOrAntiBot, Some(403), "Arkose verification challenge"));
        assert!(!should_rotate_cookie_profile(SocialErrorKind::NetworkError, None, "Connection timed out"));
        assert!(!should_rotate_cookie_profile(SocialErrorKind::ParserFailure, Some(200), "Invalid JSON"));
        assert!(!should_rotate_cookie_profile(SocialErrorKind::LoginRequired, Some(403), "Forbidden"));
    }
}
