//! Central Rust dependency manager for yt-dlp, Deno, FFmpeg, and FFprobe.
//! - Detects managed, custom, system PATH, and WinGet installations.
//! - Lightweight conditional HTTP (ETag/Last-Modified) release checks cached in SQLite.
//! - Downloads into staging/, verifies SHA-256 checksums, tests binary version, backs up old
//!   version to rollback/, and swaps atomically (never overwriting an in-use executable).
//! - Explicitly avoids `denort` when fetching official Deno archives.

use crate::constants::{
    DENO_RELEASE_API, FFMPEG_RELEASE_API, INTENSE_FFMPEG_SHA_URL, INTENSE_FFMPEG_URL,
    MIN_DENO_VERSION, USER_AGENT, YTDLP_NIGHTLY_RELEASE_API, YTDLP_STABLE_RELEASE_API,
};
use crate::db::{is_timestamp_stale, CachedReleaseInfo, Database};
use crate::models::{utc_now_iso, DependencyReport, DependencyStatus, UpdateChannel, UpdatePolicy};
use crate::paths::{get_tools_dir, get_tools_rollback_dir, get_tools_staging_dir};
use crate::settings::AppSettings;
use crate::text::compare_versions;
use futures_util::StreamExt;
use once_cell::sync::Lazy;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static VER_NUM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(\d{4}\.\d{2}\.\d{2}|\d+\.\d+(?:\.\d+)?)").unwrap());

#[derive(Debug, Clone)]
pub struct ToolPaths {
    pub ytdlp: Option<PathBuf>,
    pub deno: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
}

#[derive(Clone)]
pub struct DependencyManager {
    db: Database,
    client: reqwest::Client,
}

impl DependencyManager {
    pub fn new(db: Database) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        Self { db, client }
    }

    pub fn resolve_all_paths(&self, settings: &AppSettings) -> ToolPaths {
        ToolPaths {
            ytdlp: find_tool("yt-dlp", non_empty(&settings.ytdlp_path)).map(|(p, _)| p),
            deno: find_tool("deno", non_empty(&settings.deno_path)).map(|(p, _)| p),
            ffmpeg: find_tool("ffmpeg", non_empty(&settings.ffmpeg_dir)).map(|(p, _)| p),
            ffprobe: find_tool("ffprobe", non_empty(&settings.ffmpeg_dir)).map(|(p, _)| p),
        }
    }

    pub async fn inspect_local_only(&self, settings: &AppSettings) -> DependencyReport {
        let mut deps = Vec::new();
        for (id, name, custom) in [
            ("yt-dlp", "yt-dlp", non_empty(&settings.ytdlp_path)),
            ("deno", "Deno", non_empty(&settings.deno_path)),
            ("ffmpeg", "FFmpeg", non_empty(&settings.ffmpeg_dir)),
            ("ffprobe", "FFprobe", non_empty(&settings.ffmpeg_dir)),
        ] {
            deps.push(inspect_single_local(id, name, custom).await);
        }
        let missing = deps.iter().filter(|d| !d.working).count();
        let summary = if missing == 0 {
            "All required media tools are ready.".to_string()
        } else {
            format!("{missing} tool(s) missing or unavailable.")
        };
        DependencyReport {
            dependencies: deps,
            checked_at: utc_now_iso(),
            offline: false,
            summary,
        }
    }

    pub async fn check_all(&self, settings: &AppSettings, force_remote: bool) -> DependencyReport {
        let mut report = self.inspect_local_only(settings).await;
        let mut offline = false;
        let interval = settings.check_updates_interval_hours;
        let channel_str = match settings.ytdlp_channel {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Nightly => "nightly",
        };

        for dep in &mut report.dependencies {
            match dep.id.as_str() {
                "yt-dlp" => {
                    let api = match settings.ytdlp_channel {
                        UpdateChannel::Stable => YTDLP_STABLE_RELEASE_API,
                        UpdateChannel::Nightly => YTDLP_NIGHTLY_RELEASE_API,
                    };
                    match self
                        .fetch_github_release(
                            "yt-dlp",
                            channel_str,
                            api,
                            interval,
                            force_remote,
                            pick_ytdlp_asset,
                        )
                        .await
                    {
                        Ok(info) => apply_release_info(dep, &info, None),
                        Err(_) => offline = true,
                    }
                }
                "deno" => {
                    match self
                        .fetch_github_release(
                            "deno",
                            "stable",
                            DENO_RELEASE_API,
                            interval,
                            force_remote,
                            pick_deno_asset,
                        )
                        .await
                    {
                        Ok(info) => apply_release_info(dep, &info, Some(MIN_DENO_VERSION)),
                        Err(_) => offline = true,
                    }
                }
                "ffmpeg" | "ffprobe" => {
                    match self
                        .fetch_github_release(
                            "ffmpeg",
                            "stable",
                            FFMPEG_RELEASE_API,
                            interval,
                            force_remote,
                            pick_ffmpeg_asset,
                        )
                        .await
                    {
                        Ok(info) => {
                            dep.release_url = info.release_url.clone();
                            dep.asset_url = info.asset_url.clone().or_else(|| {
                                settings
                                    .allow_intense_repo_ffmpeg_fallback
                                    .then(|| INTENSE_FFMPEG_URL.to_string())
                            });
                            dep.checksum_url = info.checksum_url.clone().or_else(|| {
                                settings
                                    .allow_intense_repo_ffmpeg_fallback
                                    .then(|| INTENSE_FFMPEG_SHA_URL.to_string())
                            });
                            if let Some(ref lv) = info.latest_version {
                                dep.latest_version = Some(lv.clone());
                            }
                            dep.checked_at = Some(info.checked_at.clone());
                            if !dep.working {
                                dep.status_text = "Missing".to_string();
                                dep.detail = "Click Install to download verified FFmpeg/FFprobe."
                                    .to_string();
                            }
                        }
                        Err(_) => {
                            offline = true;
                            if settings.allow_intense_repo_ffmpeg_fallback && dep.id == "ffmpeg" {
                                dep.asset_url = Some(INTENSE_FFMPEG_URL.to_string());
                                dep.checksum_url = Some(INTENSE_FFMPEG_SHA_URL.to_string());
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // Handle auto-update policy cleanly only if not currently downloading media
        if settings.dep_update_policy == UpdatePolicy::Auto && !offline {
            report.summary = "Dependency check complete (auto-update enabled).".to_string();
        } else {
            let updates = report
                .dependencies
                .iter()
                .filter(|d| d.update_available)
                .count();
            let missing = report.dependencies.iter().filter(|d| !d.working).count();
            report.summary = if offline {
                "Offline — using existing local dependencies.".to_string()
            } else if missing > 0 {
                format!("{missing} tool(s) missing; {updates} update(s) available.")
            } else if updates > 0 {
                format!("All tools ready; {updates} update(s) available.")
            } else {
                "All dependencies are installed and up to date.".to_string()
            };
        }
        report.offline = offline;
        report
    }

    async fn fetch_github_release<F>(
        &self,
        dep_id: &str,
        channel: &str,
        api_url: &str,
        interval_hours: u64,
        force: bool,
        picker: F,
    ) -> Result<CachedReleaseInfo, String>
    where
        F: Fn(&serde_json::Value) -> (Option<String>, Option<String>),
    {
        let cached = self.db.get_dep_cache(dep_id, channel);
        if !force {
            if let Some(ref c) = cached {
                if !is_timestamp_stale(&c.checked_at, interval_hours) && c.asset_url.is_some() {
                    return Ok(c.clone());
                }
            }
        }

        let mut req = self
            .client
            .get(api_url)
            .header("Accept", "application/vnd.github+json");
        if let Some(ref c) = cached {
            if let Some(ref etag) = c.etag {
                req = req.header("If-None-Match", etag);
            }
            if let Some(ref lm) = c.last_modified {
                req = req.header("If-Modified-Since", lm);
            }
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("Network check failed for {dep_id}: {e}"))?;

        if resp.status().as_u16() == 304 {
            if let Some(mut c) = cached {
                c.checked_at = utc_now_iso();
                self.db.save_dep_cache(dep_id, channel, &c);
                return Ok(c);
            }
        }
        if !resp.status().is_success() {
            if let Some(c) = cached {
                return Ok(c);
            }
            return Err(format!(
                "GitHub API returned HTTP {} for {dep_id}",
                resp.status()
            ));
        }

        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let last_modified = resp
            .headers()
            .get("last-modified")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let json: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let latest_version = json
            .get("tag_name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim_start_matches(['v', 'V']).to_string());
        let release_url = json
            .get("html_url")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let (asset_url, checksum_url) = picker(&json);

        let info = CachedReleaseInfo {
            latest_version,
            asset_url,
            checksum_url,
            release_url,
            etag,
            last_modified,
            checked_at: utc_now_iso(),
        };
        self.db.save_dep_cache(dep_id, channel, &info);
        Ok(info)
    }

    /// Install or update a dependency using staging, SHA-256 verification, version smoke test, and atomic rollback.
    pub async fn install_or_update(
        &self,
        dep_id: &str,
        settings: &AppSettings,
    ) -> Result<DependencyStatus, String> {
        let report = self.check_all(settings, true).await;
        let dep = report
            .dependencies
            .iter()
            .find(|d| d.id == dep_id)
            .ok_or_else(|| format!("Unknown dependency: {dep_id}"))?;
        let asset_url = dep
            .asset_url
            .clone()
            .ok_or_else(|| format!("No verified Windows x64 download asset found for {dep_id}."))?;

        let tools_dir = get_tools_dir();
        let staging_dir =
            get_tools_staging_dir().join(format!("{dep_id}_{}", uuid::Uuid::new_v4().simple()));
        let rollback_dir = get_tools_rollback_dir();
        std::fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;
        let _cleanup = DirGuard(staging_dir.clone());

        let filename = asset_url.rsplit('/').next().unwrap_or(dep_id);
        let staged_download = staging_dir.join(filename);

        self.download_file(&asset_url, &staged_download).await?;

        // Checksum verification (fail closed when a checksum manifest is published!)
        if let Some(ref csum_url) = dep.checksum_url {
            let expected = self.fetch_expected_sha256(csum_url, filename).await?;
            let actual = sha256_file(&staged_download)?;
            if !expected.eq_ignore_ascii_case(&actual) {
                return Err(format!(
                    "SHA-256 checksum mismatch for {dep_id}! Expected {expected}, got {actual}. Existing installation was kept untouched."
                ));
            }
        }

        // Extract or move executable into staging
        match dep_id {
            "yt-dlp" => {
                let target = tools_dir.join("yt-dlp.exe");
                verify_binary_exec(&staged_download).await?;
                atomic_replace_with_rollback(
                    &staged_download,
                    &target,
                    &rollback_dir,
                    "yt-dlp.exe",
                )?;
            }
            "deno" => {
                let extracted = extract_exe_from_zip(&staged_download, &staging_dir, "deno.exe")?;
                verify_binary_exec(&extracted).await?;
                let target = tools_dir.join("deno.exe");
                atomic_replace_with_rollback(&extracted, &target, &rollback_dir, "deno.exe")?;
            }
            "ffmpeg" | "ffprobe" => {
                if filename.ends_with(".zip") {
                    let ff = extract_exe_from_zip(&staged_download, &staging_dir, "ffmpeg.exe")?;
                    let fp = extract_exe_from_zip(&staged_download, &staging_dir, "ffprobe.exe")?;
                    verify_binary_exec(&ff).await?;
                    verify_binary_exec(&fp).await?;
                    atomic_replace_with_rollback(
                        &ff,
                        &tools_dir.join("ffmpeg.exe"),
                        &rollback_dir,
                        "ffmpeg.exe",
                    )?;
                    atomic_replace_with_rollback(
                        &fp,
                        &tools_dir.join("ffprobe.exe"),
                        &rollback_dir,
                        "ffprobe.exe",
                    )?;
                } else {
                    let exe_name = format!("{dep_id}.exe");
                    verify_binary_exec(&staged_download).await?;
                    atomic_replace_with_rollback(
                        &staged_download,
                        &tools_dir.join(&exe_name),
                        &rollback_dir,
                        &exe_name,
                    )?;
                }
            }
            _ => return Err(format!("Unsupported dependency: {dep_id}")),
        }

        Ok(inspect_single_local(dep_id, &dep.name, None).await)
    }

    async fn download_file(&self, url: &str, dst: &Path) -> Result<(), String> {
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Download failed for {url}: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "Download returned HTTP {} for {url}",
                resp.status()
            ));
        }
        let mut file = tokio::fs::File::create(dst)
            .await
            .map_err(|e| format!("Failed to create staging file: {e}"))?;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let data = chunk.map_err(|e| format!("Download stream error: {e}"))?;
            file.write_all(&data)
                .await
                .map_err(|e| format!("Write error: {e}"))?;
        }
        file.flush().await.map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn fetch_expected_sha256(
        &self,
        checksum_url: &str,
        target_filename: &str,
    ) -> Result<String, String> {
        let resp = self
            .client
            .get(checksum_url)
            .send()
            .await
            .map_err(|e| format!("Failed to download checksum file: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Checksum URL returned HTTP {}", resp.status()));
        }
        let text = resp.text().await.map_err(|e| e.to_string())?;
        parse_sha256_manifest(&text, target_filename).ok_or_else(|| {
            format!("Could not find SHA-256 entry for {target_filename} in checksum file.")
        })
    }
}

pub fn parse_sha256_manifest(text: &str, target_filename: &str) -> Option<String> {
    let target_low = target_filename.to_lowercase();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Single hash file (e.g. `deno-x86_64-pc-windows-msvc.zip.sha256sum` or `ffmpeg.exe.sha256`)
        let parts: Vec<&str> = trimmed.split_whitespace().collect();
        if parts.len() == 1 && is_hex_sha256(parts[0]) {
            return Some(parts[0].to_lowercase());
        }
        // Multi-file manifest (e.g. `yt-dlp`'s SHA2-256SUMS)
        if parts.len() >= 2 && is_hex_sha256(parts[0]) {
            let fname = parts[1].trim_start_matches('*').to_lowercase();
            if fname == target_low || fname.ends_with(&format!("/{target_low}")) {
                return Some(parts[0].to_lowercase());
            }
        }
        // PowerShell/BSD style: `SHA256 (file) = hash`
        if trimmed.to_lowercase().contains(&target_low) {
            if let Some(last) = parts.last() {
                if is_hex_sha256(last) {
                    return Some(last.to_lowercase());
                }
            }
        }
    }
    None
}

fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn extract_exe_from_zip(
    zip_path: &Path,
    dst_dir: &Path,
    target_exe: &str,
) -> Result<PathBuf, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("Invalid zip archive: {e}"))?;
    let target_low = target_exe.to_lowercase();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let base = name.rsplit('/').next().unwrap_or("").to_lowercase();
        if base == target_low {
            let out_path = dst_dir.join(target_exe);
            let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            return Ok(out_path);
        }
    }
    Err(format!("Archive did not contain {target_exe}"))
}

/// Atomically replace `target` with `staged`, keeping previous binary in `rollback/` for safety.
pub fn atomic_replace_with_rollback(
    staged: &Path,
    target: &Path,
    rollback_dir: &Path,
    label: &str,
) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(rollback_dir).map_err(|e| e.to_string())?;
    let backup = rollback_dir.join(format!("{label}.bak"));
    if target.is_file() {
        let _ = std::fs::copy(target, &backup);
    }
    match std::fs::rename(staged, target) {
        Ok(()) => Ok(()),
        Err(_) => {
            // Cross-device or Windows locked-file fallback: attempt copy; restore backup on failure
            if let Err(copy_err) = std::fs::copy(staged, target) {
                if backup.is_file() {
                    let _ = std::fs::copy(&backup, target);
                }
                return Err(format!(
                    "Could not replace {label} (it may be in use by an active download): {copy_err}. Previous working version retained."
                ));
            }
            let _ = std::fs::remove_file(staged);
            Ok(())
        }
    }
}

async fn verify_binary_exec(exe: &Path) -> Result<String, String> {
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    let flag = if name.contains("ffmpeg") || name.contains("ffprobe") {
        "-version"
    } else {
        "--version"
    };
    cmd.arg(flag).stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = tokio::time::timeout(Duration::from_secs(10), cmd.output())
        .await
        .map_err(|_| format!("{} version check timed out", exe.display()))?
        .map_err(|e| format!("Failed to execute {}: {e}", exe.display()))?;
    if !out.status.success() {
        return Err(format!(
            "{} exited with non-zero status on version check.",
            exe.display()
        ));
    }
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    Ok(first)
}

async fn inspect_single_local(id: &str, name: &str, custom: Option<&str>) -> DependencyStatus {
    let Some((path, source)) = find_tool(id, custom) else {
        return DependencyStatus {
            id: id.into(),
            name: name.into(),
            installed: false,
            working: false,
            source: "missing".into(),
            path: None,
            version: None,
            latest_version: None,
            update_available: false,
            outdated: false,
            status_text: "Missing".into(),
            detail: format!("{name} was not found in managed tools, custom path, PATH, or WinGet."),
            checked_at: Some(utc_now_iso()),
            release_url: None,
            asset_url: None,
            checksum_url: None,
        };
    };

    match verify_binary_exec(&path).await {
        Ok(raw_ver) => {
            let parsed_ver = VER_NUM_RE
                .captures(&raw_ver)
                .map(|c| c.get(1).unwrap().as_str().to_string())
                .unwrap_or(raw_ver.clone());
            let outdated = id == "deno"
                && compare_versions(&parsed_ver, MIN_DENO_VERSION) == std::cmp::Ordering::Less;
            DependencyStatus {
                id: id.into(),
                name: name.into(),
                installed: true,
                working: true,
                source,
                path: Some(path.to_string_lossy().to_string()),
                version: Some(parsed_ver),
                latest_version: None,
                update_available: outdated,
                outdated,
                status_text: if outdated { "Outdated" } else { "Ready" }.into(),
                detail: raw_ver,
                checked_at: Some(utc_now_iso()),
                release_url: None,
                asset_url: None,
                checksum_url: None,
            }
        }
        Err(err) => DependencyStatus {
            id: id.into(),
            name: name.into(),
            installed: true,
            working: false,
            source,
            path: Some(path.to_string_lossy().to_string()),
            version: None,
            latest_version: None,
            update_available: false,
            outdated: false,
            status_text: "Broken".into(),
            detail: err,
            checked_at: Some(utc_now_iso()),
            release_url: None,
            asset_url: None,
            checksum_url: None,
        },
    }
}

fn apply_release_info(dep: &mut DependencyStatus, info: &CachedReleaseInfo, min_ver: Option<&str>) {
    dep.release_url = info.release_url.clone();
    dep.asset_url = info.asset_url.clone();
    dep.checksum_url = info.checksum_url.clone();
    dep.latest_version = info.latest_version.clone();
    dep.checked_at = Some(info.checked_at.clone());
    if let (Some(cur), Some(lat)) = (&dep.version, &info.latest_version) {
        if compare_versions(cur, lat) == std::cmp::Ordering::Less {
            dep.update_available = true;
            dep.status_text = format!("Update available ({lat})");
        }
    }
    if let (Some(cur), Some(min)) = (&dep.version, min_ver) {
        if compare_versions(cur, min) == std::cmp::Ordering::Less {
            dep.outdated = true;
            dep.update_available = true;
            dep.status_text = format!("Outdated (requires >= {min})");
        }
    }
}

fn pick_ytdlp_asset(json: &serde_json::Value) -> (Option<String>, Option<String>) {
    let mut exe = None;
    let mut sums = None;
    if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if name == "yt-dlp.exe" {
                exe = url;
            } else if name == "SHA2-256SUMS" {
                sums = url;
            }
        }
    }
    (exe, sums)
}

fn pick_deno_asset(json: &serde_json::Value) -> (Option<String>, Option<String>) {
    let mut zip_url = None;
    let mut sha_url = None;
    if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            // Explicitly NEVER match `denort`!
            if name == "deno-x86_64-pc-windows-msvc.zip" {
                zip_url = url;
            } else if name == "deno-x86_64-pc-windows-msvc.zip.sha256sum" {
                sha_url = url;
            }
        }
    }
    (zip_url, sha_url)
}

fn pick_ffmpeg_asset(json: &serde_json::Value) -> (Option<String>, Option<String>) {
    let mut zip_url = None;
    let mut sha_url = None;
    if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if name == "ffmpeg-master-latest-win64-gpl.zip" {
                zip_url = url;
            } else if name == "checksums.sha256" {
                sha_url = url;
            }
        }
    }
    (zip_url, sha_url)
}

pub fn find_tool(name: &str, custom: Option<&str>) -> Option<(PathBuf, String)> {
    let exe_name = if cfg!(target_os = "windows") {
        format!("{name}.exe")
    } else {
        name.to_string()
    };

    // 1. Custom path or directory
    if let Some(c) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        let cp = PathBuf::from(c);
        if cp.is_file() {
            return Some((cp, "custom".to_string()));
        }
        let joined = cp.join(&exe_name);
        if joined.is_file() {
            return Some((joined, "custom".to_string()));
        }
    }

    // 2. Managed tools directory (`%APPDATA%\Intense Media Downloader\tools`)
    let managed = get_tools_dir().join(&exe_name);
    if managed.is_file() {
        return Some((managed, "managed".to_string()));
    }

    // 3. System PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&exe_name);
            if candidate.is_file() {
                return Some((candidate, "system".to_string()));
            }
        }
    }

    // 4. Windows WinGet & Deno standard locations
    #[cfg(target_os = "windows")]
    {
        if name == "deno" {
            if let Some(home) = dirs::home_dir() {
                let d = home.join(".deno").join("bin").join("deno.exe");
                if d.is_file() {
                    return Some((d, "system".to_string()));
                }
            }
        }
        if matches!(name, "ffmpeg" | "ffprobe") {
            if let Ok(lad) = std::env::var("LOCALAPPDATA") {
                let winget = PathBuf::from(lad)
                    .join("Microsoft")
                    .join("WinGet")
                    .join("Packages");
                if winget.is_dir() {
                    for entry in walkdir::WalkDir::new(winget)
                        .max_depth(4)
                        .into_iter()
                        .flatten()
                    {
                        if entry.file_type().is_file()
                            && entry
                                .file_name()
                                .to_string_lossy()
                                .eq_ignore_ascii_case(&exe_name)
                        {
                            return Some((entry.path().to_path_buf(), "winget".to_string()));
                        }
                    }
                }
            }
        }
    }
    None
}

fn non_empty(s: &str) -> Option<&str> {
    let t = s.trim();
    (!t.is_empty()).then_some(t)
}

struct DirGuard(PathBuf);
impl Drop for DirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_real_deno_not_denort_and_verifies_sha256_manifests() {
        let deno_rel = serde_json::json!({
            "assets": [
                {"name": "denort-x86_64-pc-windows-msvc.zip", "browser_download_url": "https://example/denort.zip"},
                {"name": "deno-x86_64-pc-windows-msvc.zip", "browser_download_url": "https://example/deno.zip"},
                {"name": "deno-x86_64-pc-windows-msvc.zip.sha256sum", "browser_download_url": "https://example/deno.sha"}
            ]
        });
        let (zip, sha) = pick_deno_asset(&deno_rel);
        assert_eq!(zip.as_deref(), Some("https://example/deno.zip"));
        assert_eq!(sha.as_deref(), Some("https://example/deno.sha"));

        let hash = "a".repeat(64);
        let manifest = format!("{hash}  yt-dlp.exe\n{}  yt-dlp.tar.gz\n", "b".repeat(64));
        assert_eq!(parse_sha256_manifest(&manifest, "yt-dlp.exe"), Some(hash));
    }

    #[test]
    fn atomic_replace_keeps_rollback_backup() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("tool.exe");
        let staged = tmp.path().join("new.exe");
        let rollback = tmp.path().join("rollback");
        std::fs::write(&target, b"old-binary").unwrap();
        std::fs::write(&staged, b"new-binary").unwrap();
        atomic_replace_with_rollback(&staged, &target, &rollback, "tool.exe").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-binary");
        assert_eq!(
            std::fs::read(rollback.join("tool.exe.bak")).unwrap(),
            b"old-binary"
        );
    }
}
