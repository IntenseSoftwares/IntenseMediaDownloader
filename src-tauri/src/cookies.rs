//! Optional cookie profile manager for compatible non-Spotify providers.
//! Never logs, returns, or exposes raw cookie values. Always strips Spotify domains.

use crate::db::Database;
use crate::models::{new_id, utc_now_iso, CookieProfile};
use crate::paths::get_cookies_dir;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const BLOCKED_DOMAINS: &[&str] = &["spotify.com", "scdn.co"];

fn is_blocked_domain(domain: &str) -> bool {
    let low = domain.trim().trim_start_matches('.').to_lowercase();
    BLOCKED_DOMAINS
        .iter()
        .any(|bd| low == *bd || low.ends_with(&format!(".{bd}")))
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
        let dst = self.storage_dir.join(format!("{profile_id}.cookies.txt"));
        std::fs::write(&dst, format!("{}\n", lines.join("\n"))).map_err(|e| e.to_string())?;
        let mut sorted_domains: Vec<String> = domains.into_iter().collect();
        sorted_domains.sort();
        sorted_domains.truncate(25);
        let notes = if skipped > 0 {
            format!("Imported {count} compatible cookie(s). Excluded {skipped} Spotify domain cookie(s).")
        } else {
            format!("Imported {count} cookie(s).")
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
            source_type: "netscape_file".to_string(),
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
        let dst = self.storage_dir.join(format!("{profile_id}.cookies.txt"));
        std::fs::write(&dst, format!("{}\n", lines.join("\n"))).map_err(|e| e.to_string())?;
        let mut sorted_domains: Vec<String> = domains.into_iter().collect();
        sorted_domains.sort();
        sorted_domains.truncate(25);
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
            source_type: "json_export".to_string(),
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
                    "Converted {kept} compatible cookie(s). Excluded {skipped} Spotify cookie(s)."
                )
            } else {
                format!("Converted {kept} cookie(s).")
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
                let raw = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
                let (count, domains, skipped, _) = parse_and_filter_netscape(&raw);
                prof.cookie_count = count;
                let mut d: Vec<String> = domains.into_iter().collect();
                d.sort();
                d.truncate(25);
                prof.domains = d;
                prof.status = if count > 0 { "valid" } else { "empty" }.to_string();
                prof.notes = format!(
                    "Verified {count} non-Spotify cookie(s) across {} domain(s).{}",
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
                let _ = std::fs::remove_file(fp);
            }
        }
        self.db.delete_cookie_profile(profile_id);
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
}
