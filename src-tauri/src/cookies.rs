//! Optional cookie profile manager for compatible non-Spotify providers.
//! - Stores imported cookie files encrypted at rest using Windows DPAPI (`CryptProtectData`)
//!   when available, with backward-compatible reading for legacy plaintext profiles.
//! - Provides short-lived `EphemeralCookieFile` guards for child-process invocations (`yt-dlp`),
//!   deleting decrypted temporary files immediately when dropped.
//! - Never logs, returns, or exposes raw cookie values. Always strips Spotify domains.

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
];
const DPAPI_PREFIX: &str = "IMDDPAPI1:";

fn is_blocked_domain(domain: &str) -> bool {
    let low = domain.trim().trim_start_matches('.').to_lowercase();
    BLOCKED_DOMAINS
        .iter()
        .any(|bd| low == *bd || low.ends_with(&format!(".{bd}")))
}

pub fn is_social_domain(domain: &str) -> bool {
    let low = domain.trim().trim_start_matches('.').to_lowercase();
    SOCIAL_DOMAINS
        .iter()
        .any(|sd| low == *sd || low.ends_with(&format!(".{sd}")))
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
        let profile = CookieProfile {
            profile_id,
            label: if label.trim().is_empty() {
                src.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Cookies")
                    .to_string()
            } else {
                label.trim().to_string()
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
        };
        self.db.save_cookie_profile(&profile)?;
        Ok(profile)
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
        let profile = CookieProfile {
            profile_id,
            label: if label.trim().is_empty() {
                src.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Cookies")
                    .to_string()
            } else {
                label.trim().to_string()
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

    /// Build a safe HTTP `Cookie` header strictly for matching Meta domains when user explicitly opted in.
    /// Returns `None` if no matching cookies exist. Values are NEVER logged.
    pub fn build_cookie_header_for_host(
        &self,
        profile_id: Option<&str>,
        target_host: &str,
    ) -> Option<String> {
        let path = self.active_cookiefile(profile_id)?;
        let raw = read_protected_cookie_file(&path).ok()?;
        let host = target_host.trim().to_lowercase();
        if !is_social_domain(&host) {
            return None;
        }
        let now_ts = chrono::Utc::now().timestamp();
        let mut pairs = Vec::new();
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
            let domain = parts[0].trim().trim_start_matches('.').to_lowercase();
            if is_blocked_domain(&domain) || !is_social_domain(&domain) {
                continue;
            }
            if host != domain && !host.ends_with(&format!(".{domain}")) {
                continue;
            }
            let expiry = parts[4].trim().parse::<i64>().unwrap_or(0);
            if expiry > 0 && expiry < now_ts {
                continue;
            }
            let name = parts[5].trim();
            let val = parts[6].trim();
            if !name.is_empty() {
                pairs.push(format!("{name}={val}"));
            }
        }
        (!pairs.is_empty()).then(|| pairs.join("; "))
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
        prof.domains.iter().any(|d| is_social_domain(d))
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
}
