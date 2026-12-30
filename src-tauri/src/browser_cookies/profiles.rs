//! Browser profile enumeration strictly for Chrome, Edge, Brave, and Firefox.
//!
//! Only discovers profile metadata and checks cookie database file existence.
//! Never opens cookie databases, passwords, history, bookmarks, or autofill files before
//! explicit user consent.

use crate::browser_cookies::discovery::{browser_user_data_dir, is_browser_running};
use crate::browser_cookies::{BrowserKind, BrowserProfileInfo};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

/// Internal resolved profile entry (never serialized directly to the frontend).
#[derive(Debug, Clone)]
pub struct DiscoveredProfile {
    pub info: BrowserProfileInfo,
    pub profile_dir: PathBuf,
    pub cookie_db_path: PathBuf,
    /// Chromium only: parent `User Data` directory (for `Local State` legacy `v10` key lookup).
    pub user_data_dir: Option<PathBuf>,
}

pub fn discover_all_profiles() -> Vec<DiscoveredProfile> {
    let mut out = Vec::new();
    for &browser in BrowserKind::all() {
        let Some(root) = browser_user_data_dir(browser) else {
            continue;
        };
        let running = is_browser_running(browser);
        if browser.is_chromium() {
            out.extend(discover_chromium_profiles(&root, browser, running));
        } else {
            out.extend(discover_firefox_profiles(&root, running));
        }
    }
    out
}

pub fn find_profile(browser: BrowserKind, profile_id: &str) -> Option<DiscoveredProfile> {
    let root = browser_user_data_dir(browser)?;
    let running = is_browser_running(browser);
    let list = if browser.is_chromium() {
        discover_chromium_profiles(&root, browser, running)
    } else {
        discover_firefox_profiles(&root, running)
    };
    list.into_iter().find(|p| p.info.profile_id == profile_id)
}

fn is_safe_single_segment(name: &str) -> bool {
    if name.is_empty() || name.len() > 128 {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
}

fn chromium_cookie_db_path(profile_dir: &Path) -> Option<PathBuf> {
    let modern = profile_dir.join("Network").join("Cookies");
    if modern.is_file() {
        return Some(modern);
    }
    let legacy = profile_dir.join("Cookies");
    if legacy.is_file() {
        return Some(legacy);
    }
    None
}

/// Reads only `profile.info_cache.<dir>.name` (friendly profile names) from `Local State`.
/// Never reads `app_bound_encrypted_key` or any credentials.
fn read_chromium_profile_names(user_data_dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let local_state = user_data_dir.join("Local State");
    let Ok(raw) = std::fs::read_to_string(local_state) else {
        return map;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return map;
    };
    if let Some(cache) = json
        .get("profile")
        .and_then(|p| p.get("info_cache"))
        .and_then(|c| c.as_object())
    {
        for (dir_name, meta) in cache {
            if !is_safe_single_segment(dir_name) {
                continue;
            }
            if let Some(label) = meta
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                map.insert(dir_name.clone(), label.to_string());
            }
        }
    }
    map
}

pub fn discover_chromium_profiles(
    user_data_dir: &Path,
    browser: BrowserKind,
    running: bool,
) -> Vec<DiscoveredProfile> {
    let friendly_names = read_chromium_profile_names(user_data_dir);
    let Ok(entries) = std::fs::read_dir(user_data_dir) else {
        return Vec::new();
    };
    let mut candidates: Vec<DiscoveredProfile> = Vec::new();
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().to_string();
        if !is_safe_single_segment(&dir_name) {
            continue;
        }
        let is_standard_dir = dir_name == "Default"
            || dir_name.starts_with("Profile ")
            || friendly_names.contains_key(&dir_name);
        if !is_standard_dir {
            continue;
        }
        let profile_dir = entry.path();
        let Some(cookie_db_path) = chromium_cookie_db_path(&profile_dir) else {
            continue;
        };
        let is_default = dir_name == "Default";
        let display_name = match friendly_names.get(&dir_name) {
            Some(label) if !label.eq_ignore_ascii_case(&dir_name) => {
                format!("{dir_name} ({label})")
            }
            _ => dir_name.clone(),
        };
        let (enc_hint, enc_note) = if cfg!(target_os = "windows") && browser == BrowserKind::Chrome {
            (
                "may_use_app_bound".to_string(),
                Some(
                    "Modern Chrome (127+) uses Application-Bound Encryption on Windows. Direct import may be unavailable; Method 1 (cookies.txt) is recommended."
                        .to_string(),
                ),
            )
        } else if cfg!(target_os = "windows") {
            (
                "may_use_app_bound".to_string(),
                Some(
                    "Chromium browsers on Windows may use Application-Bound Encryption depending on version. If unavailable, use Method 1 (cookies.txt)."
                        .to_string(),
                ),
            )
        } else {
            ("supported".to_string(), None)
        };
        candidates.push(DiscoveredProfile {
            info: BrowserProfileInfo {
                browser,
                browser_label: browser.display_name().to_string(),
                profile_id: dir_name,
                display_name,
                is_default,
                cookie_db_exists: true,
                running,
                encryption_hint: enc_hint,
                encryption_note: enc_note,
            },
            profile_dir,
            cookie_db_path,
            user_data_dir: Some(user_data_dir.to_path_buf()),
        });
    }
    candidates.sort_by(|a, b| {
        b.info
            .is_default
            .cmp(&a.info.is_default)
            .then_with(|| a.info.profile_id.cmp(&b.info.profile_id))
    });
    candidates
}

#[derive(Debug, Default)]
struct IniFirefoxProfile {
    name: Option<String>,
    path: Option<String>,
    is_relative: bool,
    is_default: bool,
}

fn is_safe_relative_subpath(rel: &str) -> bool {
    let p = Path::new(rel);
    if p.is_absolute() {
        return false;
    }
    !p.components()
        .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_) | Component::RootDir))
}

/// Parses Mozilla's `profiles.ini` and resolves profiles that contain `cookies.sqlite`.
pub fn discover_firefox_profiles(firefox_root: &Path, running: bool) -> Vec<DiscoveredProfile> {
    let ini_path = firefox_root.join("profiles.ini");
    let Ok(ini_text) = std::fs::read_to_string(ini_path) else {
        return Vec::new();
    };

    let mut sections: Vec<(String, IniFirefoxProfile)> = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur = IniFirefoxProfile {
        is_relative: true,
        ..Default::default()
    };

    for raw_line in ini_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if let Some(prev_name) = cur_name.take() {
                if prev_name.starts_with("Profile") {
                    sections.push((prev_name, cur));
                }
            }
            cur_name = Some(sec.trim().to_string());
            cur = IniFirefoxProfile {
                is_relative: true,
                ..Default::default()
            };
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let key = k.trim().to_lowercase();
            let val = v.trim();
            match key.as_str() {
                "name" => cur.name = Some(val.to_string()),
                "path" => cur.path = Some(val.to_string()),
                "isrelative" => cur.is_relative = val == "1",
                "default" => cur.is_default = val == "1",
                _ => {}
            }
        }
    }
    if let Some(prev_name) = cur_name {
        if prev_name.starts_with("Profile") {
            sections.push((prev_name, cur));
        }
    }

    let mut out = Vec::new();
    for (_sec_name, entry) in sections {
        let Some(rel_or_abs) = entry.path else {
            continue;
        };
        let profile_dir = if entry.is_relative {
            if !is_safe_relative_subpath(&rel_or_abs) {
                continue;
            }
            let normalized = rel_or_abs.replace('/', std::path::MAIN_SEPARATOR_STR);
            firefox_root.join(normalized)
        } else {
            let abs = PathBuf::from(&rel_or_abs);
            if !abs.is_dir() {
                continue;
            }
            abs
        };
        let cookies_db = profile_dir.join("cookies.sqlite");
        if !cookies_db.is_file() {
            continue;
        }
        let dir_label = profile_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("profile")
            .to_string();
        let display_name = entry
            .name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| dir_label.clone());
        out.push(DiscoveredProfile {
            info: BrowserProfileInfo {
                browser: BrowserKind::Firefox,
                browser_label: BrowserKind::Firefox.display_name().to_string(),
                profile_id: dir_label,
                display_name,
                is_default: entry.is_default,
                cookie_db_exists: true,
                running,
                encryption_hint: "sqlite_direct".to_string(),
                encryption_note: Some(
                    "Reads only selected social domains from Firefox cookies.sqlite (passwords and key4.db are never accessed)."
                        .to_string(),
                ),
            },
            profile_dir,
            cookie_db_path: cookies_db,
            user_data_dir: None,
        });
    }
    out.sort_by(|a, b| {
        b.info
            .is_default
            .cmp(&a.info.is_default)
            .then_with(|| a.info.display_name.cmp(&b.info.display_name))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_firefox_profiles_from_profiles_ini() {
        let tmp = tempfile::tempdir().unwrap();
        let personal = tmp.path().join("Profiles").join("abc.Personal");
        let work = tmp.path().join("Profiles").join("def.Work");
        let empty = tmp.path().join("Profiles").join("ghi.NoCookies");
        std::fs::create_dir_all(&personal).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::write(personal.join("cookies.sqlite"), b"").unwrap();
        std::fs::write(work.join("cookies.sqlite"), b"").unwrap();
        std::fs::write(
            tmp.path().join("profiles.ini"),
            "[General]\nStartWithLastProfile=1\n\n[Profile0]\nName=Personal\nIsRelative=1\nPath=Profiles/abc.Personal\nDefault=1\n\n[Profile1]\nName=Work\nIsRelative=1\nPath=Profiles/def.Work\n\n[Profile2]\nName=Empty\nIsRelative=1\nPath=Profiles/ghi.NoCookies\n\n[Profile3]\nName=Evil\nIsRelative=1\nPath=../../Windows\n",
        )
        .unwrap();

        let found = discover_firefox_profiles(tmp.path(), false);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].info.display_name, "Personal");
        assert!(found[0].info.is_default);
        assert_eq!(found[1].info.display_name, "Work");
    }

    #[test]
    fn discovers_only_chromium_profiles_with_cookie_db() {
        let tmp = tempfile::tempdir().unwrap();
        let def = tmp.path().join("Default").join("Network");
        let p1 = tmp.path().join("Profile 1");
        let p2 = tmp.path().join("Profile 2");
        let unrelated = tmp.path().join("ShaderCache");
        std::fs::create_dir_all(&def).unwrap();
        std::fs::create_dir_all(&p1).unwrap();
        std::fs::create_dir_all(&p2).unwrap();
        std::fs::create_dir_all(&unrelated).unwrap();
        std::fs::write(def.join("Cookies"), b"").unwrap();
        std::fs::write(p1.join("Cookies"), b"").unwrap(); // legacy layout
        std::fs::write(unrelated.join("Cookies"), b"").unwrap(); // must ignore!
        std::fs::write(
            tmp.path().join("Local State"),
            r#"{"profile":{"info_cache":{"Default":{"name":"Main"},"Profile 1":{"name":"Alt"}}}}"#,
        )
        .unwrap();

        let found = discover_chromium_profiles(tmp.path(), BrowserKind::Edge, false);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].info.profile_id, "Default");
        assert_eq!(found[0].info.display_name, "Default (Main)");
        assert_eq!(found[1].info.profile_id, "Profile 1");
        assert_eq!(found[1].info.display_name, "Profile 1 (Alt)");
    }
}
