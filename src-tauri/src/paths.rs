//! Filesystem paths, app-data dirs, legacy SpotifYT discovery, and safe Windows path helpers.

use crate::constants::{APP_NAME, LEGACY_APP_NAME};
use std::path::{Path, PathBuf};

pub fn get_app_data_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("IMD_DATA_DIR") {
        let p = PathBuf::from(override_dir);
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    let p = base.join(APP_NAME);
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn get_legacy_spotifyt_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("IMD_LEGACY_SPOTIFYT_DIR") {
        return PathBuf::from(override_dir);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(LEGACY_APP_NAME)
}

pub fn get_default_output_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::audio_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_NAME)
}

pub fn get_cache_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "cache")
}

pub fn get_artwork_cache_dir() -> PathBuf {
    ensure_sub(&get_cache_dir(), "artwork")
}

pub fn get_temp_downloads_dir() -> PathBuf {
    ensure_sub(&get_cache_dir(), "downloads")
}

pub fn get_work_dir() -> PathBuf {
    ensure_sub(&get_cache_dir(), "work")
}

pub fn get_logs_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "logs")
}

pub fn get_manifests_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "manifests")
}

pub fn get_cookies_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "cookies")
}

pub fn get_backups_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "backups")
}

pub fn get_sounds_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "sounds")
}

pub fn get_device_connect_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "device_connect")
}

pub fn get_tools_dir() -> PathBuf {
    ensure_sub(&get_app_data_dir(), "tools")
}

pub fn get_tools_staging_dir() -> PathBuf {
    ensure_sub(&get_tools_dir(), "staging")
}

pub fn get_tools_rollback_dir() -> PathBuf {
    ensure_sub(&get_tools_dir(), "rollback")
}

pub fn get_db_path() -> PathBuf {
    get_app_data_dir().join("intense_media.db")
}

pub fn get_settings_path() -> PathBuf {
    get_app_data_dir().join("settings.json")
}

fn ensure_sub(root: &Path, name: &str) -> PathBuf {
    let p = root.join(name);
    let _ = std::fs::create_dir_all(&p);
    p
}

pub fn make_unique_path(target_path: &Path) -> PathBuf {
    if !target_path.exists() {
        return target_path.to_path_buf();
    }
    let parent = target_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = target_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = target_path.extension().and_then(|e| e.to_str());
    for counter in 2..10000 {
        let name = match ext {
            Some(e) => format!("{stem} ({counter}).{e}"),
            None => format!("{stem} ({counter})"),
        };
        let candidate = parent.join(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}_{}", uuid::Uuid::new_v4().simple()))
}

pub fn open_containing_folder(target: &Path) -> Result<(), String> {
    let path = if target.exists() {
        target.to_path_buf()
    } else if let Some(parent) = target.parent() {
        if parent.exists() {
            parent.to_path_buf()
        } else {
            return Err(format!("Path does not exist: {}", target.display()));
        }
    } else {
        return Err(format!("Path does not exist: {}", target.display()));
    };

    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("explorer");
        if path.is_file() {
            cmd.arg("/select,").arg(&path);
        } else {
            cmd.arg(&path);
        }
        cmd.spawn()
            .map_err(|e| format!("Failed to open Explorer: {e}"))?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = std::process::Command::new("open");
        if path.is_file() {
            cmd.arg("-R");
        }
        cmd.arg(&path)
            .spawn()
            .map_err(|e| format!("Failed to open Finder: {e}"))?;
        Ok(())
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        let folder = if path.is_file() {
            path.parent().unwrap_or(&path)
        } else {
            &path
        };
        std::process::Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map_err(|e| format!("Failed to open folder: {e}"))?;
        Ok(())
    }
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

pub fn clear_dir_contents(path: &Path) -> Result<u64, String> {
    if !path.exists() {
        return Ok(0);
    }
    let bytes = dir_size_bytes(path);
    for entry in std::fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let p = entry.path();
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(&p);
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
    Ok(bytes)
}
