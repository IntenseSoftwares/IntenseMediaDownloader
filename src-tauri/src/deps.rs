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
use crate::models::{
    utc_now_iso, DependencyReport, DependencyStatus, OptionalEngineStatus, UpdateChannel,
};
use crate::paths::{get_tools_dir, get_tools_rollback_dir, get_tools_staging_dir};
use crate::settings::AppSettings;
use crate::text::{compare_versions, is_valid_version};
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

static VER_NUM_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(\d{4}\.\d{2}\.\d{2}(?:\.\d+)?|\d+\.\d+(?:\.\d+)*(?:-[0-9A-Za-z.-]+)?)").unwrap()
});
static BSD_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([A-Za-z0-9-]+)\s*\((.+)\)\s*=\s*(\S+)$").unwrap());
static PS_TABLE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([A-Za-z][A-Za-z0-9-]*)\s+([0-9A-Fa-f]{16,128})\s+(.+)$").unwrap());
static GNU_HASH_FIRST_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([0-9A-Fa-f]{16,128})\s+(\*?.+)$").unwrap());
static FILENAME_LAST_KV_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(.+?)\s*[:=]\s*([A-Za-z0-9-]+:[0-9A-Fa-f]{16,128}|[0-9A-Fa-f]{16,128})$").unwrap()
});
static FILENAME_WS_HASH_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(.+?)\s+([A-Za-z0-9-]+:[0-9A-Fa-f]{16,128}|[0-9A-Fa-f]{16,128})$").unwrap()
});

const MAX_CHECKSUM_BYTES: usize = 2 * 1024 * 1024;
const MAX_EXTRACTED_EXE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct PickedReleaseAsset {
    asset_url: Option<String>,
    asset_sha256: Option<String>,
    checksum_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedChecksum {
    pub sha256: String,
    pub source: String,
    pub warning: Option<String>,
}

#[derive(Debug, Clone)]
pub struct InstallBackup {
    pub target: PathBuf,
    pub backup_path: Option<PathBuf>,
}

impl InstallBackup {
    pub fn restore(&self) -> Result<(), String> {
        match &self.backup_path {
            Some(backup) if backup.is_file() => std::fs::copy(backup, &self.target)
                .map(|_| ())
                .map_err(|e| format!("Failed to restore backup {}: {e}", backup.display())),
            _ => {
                if self.target.is_file() {
                    std::fs::remove_file(&self.target).map_err(|e| {
                        format!(
                            "Failed to remove unverified {}: {e}",
                            self.target.display()
                        )
                    })?;
                }
                Ok(())
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolPaths {
    pub ytdlp: Option<PathBuf>,
    pub deno: Option<PathBuf>,
    pub ffmpeg: Option<PathBuf>,
    pub ffprobe: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YtDlpInstallKind {
    ManagedBinary,
    StandaloneBinary,
    PipOrPython,
    WinGet,
    Unknown,
}

impl YtDlpInstallKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ManagedBinary => "managed_binary",
            Self::StandaloneBinary => "standalone_binary",
            Self::PipOrPython => "pip_python",
            Self::WinGet => "winget",
            Self::Unknown => "unknown",
        }
    }
}

pub fn detect_ytdlp_install_kind(path: &Path, managed_dir: &Path) -> YtDlpInstallKind {
    let norm = path.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
    let mnorm = managed_dir
        .to_string_lossy()
        .to_ascii_lowercase()
        .replace('\\', "/");
    if !mnorm.is_empty() && norm.starts_with(&mnorm) {
        return YtDlpInstallKind::ManagedBinary;
    }
    if norm.contains("/site-packages/")
        || norm.contains("/dist-packages/")
        || norm.contains("/python")
        || norm.contains("/scripts/yt-dlp")
        || norm.contains("/.venv/")
    {
        return YtDlpInstallKind::PipOrPython;
    }
    if norm.contains("/winget/") || norm.contains("/microsoft/winget/") {
        return YtDlpInstallKind::WinGet;
    }
    if path.is_file() {
        return YtDlpInstallKind::StandaloneBinary;
    }
    YtDlpInstallKind::Unknown
}

/// Official yt-dlp age check: flags calendar-versioned releases (YYYY.MM.DD[.N]) older than 90 days.
pub fn is_ytdlp_older_than_90_days(version: &str, today: chrono::NaiveDate) -> bool {
    let trimmed = version.trim();
    let mut parts = trimmed.split('.');
    let (Some(y_s), Some(m_s), Some(d_s)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let (Ok(y), Ok(m), Ok(d)) = (y_s.parse::<i32>(), m_s.parse::<u32>(), d_s.parse::<u32>()) else {
        return false;
    };
    let Some(rel_date) = chrono::NaiveDate::from_ymd_opt(y, m, d) else {
        return false;
    };
    (today - rel_date).num_days() > 90
}

#[derive(Clone)]
pub struct DependencyManager {
    db: Database,
    client: reqwest::Client,
    tool_locks: std::sync::Arc<
        std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    >,
    transfer_meter: std::sync::Arc<std::sync::RwLock<Option<crate::telemetry::AppTransferMeter>>>,
}

impl DependencyManager {
    pub fn new(db: Database) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        Self {
            db,
            client,
            tool_locks: std::sync::Arc::new(std::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
            transfer_meter: std::sync::Arc::new(std::sync::RwLock::new(None)),
        }
    }

    pub fn attach_transfer_meter(&self, meter: crate::telemetry::AppTransferMeter) {
        if let Ok(mut g) = self.transfer_meter.write() {
            *g = Some(meter);
        }
    }

    fn lock_for(&self, dep_id: &str) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        let key = if dep_id == "ffprobe" { "ffmpeg" } else { dep_id };
        if let Ok(mut map) = self.tool_locks.lock() {
            return map
                .entry(key.to_string())
                .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
                .clone();
        }
        std::sync::Arc::new(tokio::sync::Mutex::new(()))
    }

    pub fn resolve_all_paths(&self, settings: &AppSettings) -> ToolPaths {
        ToolPaths {
            ytdlp: find_tool("yt-dlp", non_empty(&settings.ytdlp_path)).map(|(p, _)| p),
            deno: find_tool("deno", non_empty(&settings.deno_path)).map(|(p, _)| p),
            ffmpeg: find_tool("ffmpeg", non_empty(&settings.ffmpeg_dir)).map(|(p, _)| p),
            ffprobe: find_tool("ffprobe", non_empty(&settings.ffmpeg_dir)).map(|(p, _)| p),
        }
    }

    pub fn resolve_converter_tools(
        &self,
        settings: &AppSettings,
    ) -> crate::converter::registry::ConverterTools {
        let base = self.resolve_all_paths(settings);
        crate::converter::registry::ConverterTools {
            ffmpeg: base.ffmpeg,
            ffprobe: base.ffprobe,
            sevenzip: find_optional_tool("7z", non_empty(&settings.sevenzip_path)).map(|(p, _)| p),
            pandoc: find_optional_tool("pandoc", non_empty(&settings.pandoc_path)).map(|(p, _)| p),
            libreoffice: find_optional_tool("libreoffice", non_empty(&settings.libreoffice_path))
                .map(|(p, _)| p),
            libvips: find_optional_tool("libvips", non_empty(&settings.libvips_path))
                .map(|(p, _)| p),
        }
    }

    pub async fn inspect_optional_engines(
        &self,
        settings: &AppSettings,
    ) -> Vec<OptionalEngineStatus> {
        let specs: [(&str, &str, Option<&str>, &str, &str, &str, &str); 4] = [
            (
                "libvips",
                "libvips",
                non_empty(&settings.libvips_path),
                "AVIF, HEIC/HEIF, JPEG XL, and high-speed advanced image conversions.",
                "LGPL-2.1+",
                "https://www.libvips.org/",
                "Optional: install libvips and ensure vips.exe is on PATH or select its path in Settings → Advanced & Logs.",
            ),
            (
                "pandoc",
                "Pandoc",
                non_empty(&settings.pandoc_path),
                "Document conversions across Markdown, HTML, EPUB, LaTeX, DOCX, ODT, RTF, and TXT.",
                "GPL-2.0+",
                "https://pandoc.org/",
                "Optional: install via 'winget install JohnMacFarlane.Pandoc' or select pandoc.exe in Settings → Advanced & Logs.",
            ),
            (
                "libreoffice",
                "LibreOffice",
                non_empty(&settings.libreoffice_path),
                "Office document and high-fidelity PDF export (DOCX/DOC/ODT/RTF/PPTX/XLSX/HTML → PDF).",
                "MPL-2.0",
                "https://www.libreoffice.org/",
                "Optional: install via 'winget install TheDocumentFoundation.LibreOffice' or select soffice.exe in Settings → Advanced & Logs.",
            ),
            (
                "7z",
                "7-Zip",
                non_empty(&settings.sevenzip_path),
                "Create 7Z archives, extract 7Z/RAR, and handle password-protected archive conversion.",
                "LGPL-2.1+ (with unRAR restriction)",
                "https://www.7-zip.org/",
                "Optional: install via 'winget install 7zip.7zip' or select 7z.exe in Settings → Advanced & Logs.",
            ),
        ];

        let mut out = Vec::new();
        for (id, name, custom, enables, license, website_url, install_hint) in specs {
            if let Some((path, source)) = find_optional_tool(id, custom) {
                let (working, version) = if id == "libreoffice" {
                    // Never launch LibreOffice GUI/soffice.exe just to inspect installation on Windows!
                    // Inspect local metadata files (`bootstrap.ini` / `version.ini`) first.
                    if let Some(meta_ver) = read_libreoffice_version_from_files(&path) {
                        (true, Some(meta_ver))
                    } else if cfg!(target_os = "windows") {
                        // Executable exists locally; avoid spawning a visible shell/GUI window during startup/inspection.
                        (path.is_file(), None)
                    } else {
                        probe_libreoffice_headless_version(&path).await
                    }
                } else {
                    let version_args: &[&str] = match id {
                        "7z" => &["i"],
                        _ => &["--version"],
                    };
                    probe_optional_version(&path, version_args).await
                };
                out.push(OptionalEngineStatus {
                    id: id.into(),
                    name: name.into(),
                    installed: true,
                    working,
                    source,
                    path: Some(path.to_string_lossy().to_string()),
                    version,
                    enables: enables.into(),
                    license: license.into(),
                    website_url: website_url.into(),
                    install_hint: install_hint.into(),
                });
            } else {
                out.push(OptionalEngineStatus {
                    id: id.into(),
                    name: name.into(),
                    installed: false,
                    working: false,
                    source: "missing".into(),
                    path: None,
                    version: None,
                    enables: enables.into(),
                    license: license.into(),
                    website_url: website_url.into(),
                    install_hint: install_hint.into(),
                });
            }
        }
        out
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
        let summary = build_dependency_summary(&deps, false, false);
        DependencyReport {
            dependencies: deps,
            checked_at: utc_now_iso(),
            offline: false,
            summary,
        }
    }

    pub async fn check_all(&self, settings: &AppSettings, force_remote: bool) -> DependencyReport {
        let mut report = self.inspect_local_only(settings).await;
        let mut any_remote_failed = false;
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
                        Err(err) => {
                            any_remote_failed = true;
                            apply_remote_check_failure(dep, &err);
                        }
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
                        Err(err) => {
                            any_remote_failed = true;
                            apply_remote_check_failure(dep, &err);
                        }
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
                        Ok(info) => apply_ffmpeg_release_info(dep, &info, settings),
                        Err(err) => {
                            any_remote_failed = true;
                            if settings.allow_intense_repo_ffmpeg_fallback {
                                dep.asset_url = Some(INTENSE_FFMPEG_URL.to_string());
                                dep.asset_sha256 = None;
                                dep.checksum_url = Some(INTENSE_FFMPEG_SHA_URL.to_string());
                            }
                            apply_remote_check_failure(dep, &err);
                        }
                    }
                }
                _ => {}
            }
        }

        report.offline = any_remote_failed;
        report.summary = build_dependency_summary(&report.dependencies, true, any_remote_failed);
        report
    }

    async fn resolve_release_for_install(
        &self,
        dep_id: &str,
        settings: &AppSettings,
    ) -> Result<(String, CachedReleaseInfo), String> {
        let interval = settings.check_updates_interval_hours;
        match dep_id {
            "yt-dlp" => {
                let (channel_str, api) = match settings.ytdlp_channel {
                    UpdateChannel::Stable => ("stable", YTDLP_STABLE_RELEASE_API),
                    UpdateChannel::Nightly => ("nightly", YTDLP_NIGHTLY_RELEASE_API),
                };
                let info = self
                    .fetch_github_release("yt-dlp", channel_str, api, interval, true, pick_ytdlp_asset)
                    .await?;
                Ok(("yt-dlp".to_string(), info))
            }
            "deno" => {
                let info = self
                    .fetch_github_release(
                        "deno",
                        "stable",
                        DENO_RELEASE_API,
                        interval,
                        true,
                        pick_deno_asset,
                    )
                    .await?;
                Ok(("Deno".to_string(), info))
            }
            "ffmpeg" | "ffprobe" => {
                let display_name = if dep_id == "ffmpeg" {
                    "FFmpeg"
                } else {
                    "FFprobe"
                }
                .to_string();
                match self
                    .fetch_github_release(
                        "ffmpeg",
                        "stable",
                        FFMPEG_RELEASE_API,
                        interval,
                        true,
                        pick_ffmpeg_asset,
                    )
                    .await
                {
                    Ok(info) if info.asset_url.is_some() => Ok((display_name, info)),
                    Ok(info) if settings.allow_intense_repo_ffmpeg_fallback => Ok((
                        display_name,
                        CachedReleaseInfo {
                            latest_version: None,
                            asset_url: Some(INTENSE_FFMPEG_URL.to_string()),
                            asset_sha256: None,
                            checksum_url: Some(INTENSE_FFMPEG_SHA_URL.to_string()),
                            release_url: info.release_url,
                            etag: None,
                            last_modified: None,
                            checked_at: utc_now_iso(),
                        },
                    )),
                    Ok(_) => Err("No verified Windows x64 download asset found for FFmpeg.".to_string()),
                    Err(err) if settings.allow_intense_repo_ffmpeg_fallback => {
                        tracing::warn!(
                            target: "imd",
                            category = "deps",
                            "BtbN FFmpeg release check failed ({err}); falling back to Intense Softwares verified mirror."
                        );
                        Ok((
                            display_name,
                            CachedReleaseInfo {
                                latest_version: None,
                                asset_url: Some(INTENSE_FFMPEG_URL.to_string()),
                                asset_sha256: None,
                                checksum_url: Some(INTENSE_FFMPEG_SHA_URL.to_string()),
                                release_url: None,
                                etag: None,
                                last_modified: None,
                                checked_at: utc_now_iso(),
                            },
                        ))
                    }
                    Err(err) => Err(err),
                }
            }
            _ => Err(format!("Unknown dependency: {dep_id}")),
        }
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
        F: Fn(&serde_json::Value) -> PickedReleaseAsset,
    {
        let cached = self.db.get_dep_cache(dep_id, channel);
        if !force {
            if let Some(ref c) = cached {
                let version_ok = dep_id == "ffmpeg"
                    || c.latest_version.as_deref().is_some_and(is_valid_version);
                if !is_timestamp_stale(&c.checked_at, interval_hours)
                    && c.asset_url.is_some()
                    && version_ok
                {
                    return Ok(c.clone());
                }
            }
        }

        let mut req = self
            .client
            .get(api_url)
            .header("Accept", "application/vnd.github+json");
        // Skip conditional headers on forced refresh (e.g. Retry / Install / Check Tools)
        // or when upgrading a pre-v5 cache row that does not yet have `asset_sha256`.
        if !force {
            if let Some(ref c) = cached {
                if c.asset_sha256.is_some() {
                    if let Some(ref etag) = c.etag {
                        req = req.header("If-None-Match", etag);
                    }
                    if let Some(ref lm) = c.last_modified {
                        req = req.header("If-Modified-Since", lm);
                    }
                }
            }
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("Network check failed for {dep_id}: {e}"))?;
        ensure_no_https_downgrade(api_url, resp.url())?;

        if resp.status().as_u16() == 304 {
            if let Some(mut c) = cached {
                let version_ok = dep_id == "ffmpeg"
                    || c.latest_version.as_deref().is_some_and(is_valid_version);
                if c.asset_url.is_some() && version_ok {
                    c.checked_at = utc_now_iso();
                    self.db.save_dep_cache(dep_id, channel, &c);
                    return Ok(c);
                }
            }
            return Err(format!(
                "Incomplete cached release metadata for {dep_id}; please retry."
            ));
        }
        if !resp.status().is_success() {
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
        let raw_tag = json
            .get("tag_name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().trim_start_matches(['v', 'V']).to_string());
        let latest_version = if dep_id == "ffmpeg" {
            raw_tag.filter(|t| is_valid_version(t))
        } else {
            raw_tag.filter(|t| !t.is_empty())
        };
        let release_url = json
            .get("html_url")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let picked = picker(&json);

        let info = CachedReleaseInfo {
            latest_version,
            asset_url: picked.asset_url,
            asset_sha256: picked.asset_sha256,
            checksum_url: picked.checksum_url,
            release_url,
            etag,
            last_modified,
            checked_at: utc_now_iso(),
        };
        self.db.save_dep_cache(dep_id, channel, &info);
        Ok(info)
    }

    /// Install or update a dependency using staging, trusted SHA-256 verification (sidecar and/or
    /// GitHub release asset digest), safe extraction, executable & version verification, backup,
    /// atomic replacement into IMD's managed tools directory, post-install verification, and rollback.
    pub async fn install_or_update(
        &self,
        dep_id: &str,
        settings: &AppSettings,
    ) -> Result<DependencyStatus, String> {
        let lock = self.lock_for(dep_id);
        let _guard = lock.lock().await;
        let custom_override = match dep_id {
            "yt-dlp" => non_empty(&settings.ytdlp_path),
            "deno" => non_empty(&settings.deno_path),
            "ffmpeg" | "ffprobe" => non_empty(&settings.ffmpeg_dir),
            _ => None,
        };
        if let Some(custom_path) = custom_override {
            let p = PathBuf::from(custom_path);
            if dep_id == "yt-dlp"
                && detect_ytdlp_install_kind(&p, &get_tools_dir()) == YtDlpInstallKind::PipOrPython
            {
                return Err(format!(
                    "yt-dlp at {custom_path} appears to be managed by Python/pip. Update it with `pip install -U yt-dlp`, or clear the custom path to install IMD's managed standalone yt-dlp binary."
                ));
            }
            return Err(format!(
                "Custom path is configured for {dep_id} ({custom_path}). Clear it in Settings → Updates & Dependencies to install or update the managed copy."
            ));
        }

        let (display_name, release) = self.resolve_release_for_install(dep_id, settings).await?;
        let tools_dir = get_tools_dir();
        let staging_root = get_tools_staging_dir();
        let rollback_dir = get_tools_rollback_dir();
        self.install_or_update_with_dirs(
            dep_id,
            &display_name,
            &release,
            &tools_dir,
            &staging_root,
            &rollback_dir,
        )
        .await
    }

    pub async fn install_or_update_with_dirs(
        &self,
        dep_id: &str,
        display_name: &str,
        release: &CachedReleaseInfo,
        tools_dir: &Path,
        staging_root: &Path,
        rollback_dir: &Path,
    ) -> Result<DependencyStatus, String> {
        let asset_url = release
            .asset_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .ok_or_else(|| format!("No verified Windows x64 download asset found for {dep_id}."))?;
        let filename = extract_filename_from_url(&asset_url)?;
        let expected_version = release
            .latest_version
            .as_deref()
            .map(str::trim)
            .filter(|v| is_valid_version(v))
            .map(str::to_string);

        // Resolve a trusted expected SHA-256 BEFORE downloading the archive.
        // Uses published checksum sidecar and/or exact-asset GitHub release digest, compares both
        // when available, and fails closed if neither source provides a valid digest or they conflict.
        let sidecar_result = match release.checksum_url.as_deref() {
            Some(csum_url) if !csum_url.trim().is_empty() => {
                Some(self.fetch_expected_sha256(csum_url, &filename).await)
            }
            _ => None,
        };
        let resolved_checksum =
            resolve_expected_sha256(sidecar_result, release.asset_sha256.as_deref(), &filename)?;
        if let Some(ref warn) = resolved_checksum.warning {
            tracing::warn!(target: "imd", category = "deps", "{warn}");
        }

        let staging_dir = staging_root.join(format!("{dep_id}_{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;
        let _cleanup = DirGuard(staging_dir.clone());

        let staged_download = staging_dir.join(&filename);
        self.download_file(&asset_url, &staged_download).await?;

        let actual = sha256_file(&staged_download)?;
        if !resolved_checksum.sha256.eq_ignore_ascii_case(&actual) {
            return Err(format!(
                "SHA-256 checksum mismatch for {dep_id} ({filename}) verified via {}! Expected {}, got {actual}. Existing installation was kept untouched.",
                resolved_checksum.source, resolved_checksum.sha256
            ));
        }

        // Extract safely, smoke-test, verify reported version, back up previous managed copy,
        // replace atomically, and verify the installed binary (rolling back on any failure).
        let (installed_ver, installed_raw) = match dep_id {
            "yt-dlp" => {
                let raw = verify_binary_exec(&staged_download).await?;
                verify_expected_version("yt-dlp", &raw, expected_version.as_deref())?;
                let target = tools_dir.join("yt-dlp.exe");
                let backup =
                    replace_with_backup(&staged_download, &target, rollback_dir, "yt-dlp.exe")?;
                let (post_ver, post_raw) =
                    verify_installed_or_rollback("yt-dlp", &target, expected_version.as_deref(), &[backup])
                        .await?;
                (post_ver, post_raw)
            }
            "deno" => {
                let extracted = extract_exe_from_zip(&staged_download, &staging_dir, "deno.exe")?;
                let raw = verify_binary_exec(&extracted).await?;
                verify_expected_version("deno", &raw, expected_version.as_deref())?;
                let target = tools_dir.join("deno.exe");
                let backup = replace_with_backup(&extracted, &target, rollback_dir, "deno.exe")?;
                let (post_ver, post_raw) =
                    verify_installed_or_rollback("deno", &target, expected_version.as_deref(), &[backup])
                        .await?;
                (post_ver, post_raw)
            }
            "ffmpeg" | "ffprobe" => {
                if filename.to_ascii_lowercase().ends_with(".zip") {
                    let ff = extract_exe_from_zip(&staged_download, &staging_dir, "ffmpeg.exe")?;
                    let fp = extract_exe_from_zip(&staged_download, &staging_dir, "ffprobe.exe")?;
                    let ff_raw = verify_binary_exec(&ff).await?;
                    verify_expected_version("ffmpeg", &ff_raw, expected_version.as_deref())?;
                    let fp_raw = verify_binary_exec(&fp).await?;
                    verify_expected_version("ffprobe", &fp_raw, expected_version.as_deref())?;

                    let ff_target = tools_dir.join("ffmpeg.exe");
                    let fp_target = tools_dir.join("ffprobe.exe");
                    let ff_backup =
                        replace_with_backup(&ff, &ff_target, rollback_dir, "ffmpeg.exe")?;
                    let fp_backup = match replace_with_backup(
                        &fp,
                        &fp_target,
                        rollback_dir,
                        "ffprobe.exe",
                    ) {
                        Ok(b) => b,
                        Err(e) => {
                            let _ = ff_backup.restore();
                            return Err(e);
                        }
                    };
                    let backups = [fp_backup, ff_backup];
                    let (ff_post_ver, ff_post_raw) = verify_installed_or_rollback(
                        "ffmpeg",
                        &ff_target,
                        expected_version.as_deref(),
                        &backups,
                    )
                    .await?;
                    let (fp_post_ver, fp_post_raw) = verify_installed_or_rollback(
                        "ffprobe",
                        &fp_target,
                        expected_version.as_deref(),
                        &backups,
                    )
                    .await?;
                    if dep_id == "ffprobe" {
                        (fp_post_ver, fp_post_raw)
                    } else {
                        (ff_post_ver, ff_post_raw)
                    }
                } else {
                    let exe_name = format!("{dep_id}.exe");
                    let raw = verify_binary_exec(&staged_download).await?;
                    verify_expected_version(dep_id, &raw, expected_version.as_deref())?;
                    let target = tools_dir.join(&exe_name);
                    let backup =
                        replace_with_backup(&staged_download, &target, rollback_dir, &exe_name)?;
                    let (post_ver, post_raw) =
                        verify_installed_or_rollback(dep_id, &target, expected_version.as_deref(), &[backup])
                            .await?;
                    (post_ver, post_raw)
                }
            }
            _ => return Err(format!("Unsupported dependency: {dep_id}")),
        };

        let installed_path = tools_dir.join(format!("{dep_id}.exe"));
        Ok(DependencyStatus {
            id: dep_id.to_string(),
            name: display_name.to_string(),
            installed: true,
            working: true,
            source: "managed".to_string(),
            path: Some(installed_path.to_string_lossy().to_string()),
            version: installed_ver,
            latest_version: release
                .latest_version
                .as_deref()
                .filter(|v| is_valid_version(v))
                .map(str::to_string),
            update_available: false,
            outdated: false,
            status_text: "Ready".to_string(),
            detail: format!("{} (verified via {})", installed_raw, resolved_checksum.source),
            checked_at: Some(utc_now_iso()),
            release_url: release.release_url.clone(),
            asset_url: Some(asset_url),
            asset_sha256: Some(resolved_checksum.sha256),
            checksum_url: release.checksum_url.clone(),
        })
    }

    async fn download_file(&self, url: &str, dst: &Path) -> Result<(), String> {
        let resp = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|e| format!("Download failed for {url}: {e}"))?;
        ensure_no_https_downgrade(url, resp.url())?;
        if !resp.status().is_success() {
            return Err(format!(
                "Download returned HTTP {} for {url}",
                resp.status()
            ));
        }
        let mut file = tokio::fs::File::create(dst)
            .await
            .map_err(|e| format!("Failed to create staging file: {e}"))?;
        let _tx_guard = self.transfer_meter.read().ok().and_then(|g| g.clone()).map(|m| m.begin_transfer());
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let data = chunk.map_err(|e| format!("Download stream error: {e}"))?;
            if let Ok(g) = self.transfer_meter.read() {
                if let Some(ref m) = *g {
                    m.add_download_bytes(data.len() as u64);
                }
            }
            file.write_all(&data)
                .await
                .map_err(|e| format!("Write error: {e}"))?;
        }
        file.flush().await.map_err(|e| e.to_string())?;
        file.sync_all().await.map_err(|e| e.to_string())?;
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
        ensure_no_https_downgrade(checksum_url, resp.url())?;
        if !resp.status().is_success() {
            return Err(format!("Checksum URL returned HTTP {}", resp.status()));
        }
        let mut bytes = Vec::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let data = chunk.map_err(|e| format!("Failed to read checksum file: {e}"))?;
            if bytes.len() + data.len() > MAX_CHECKSUM_BYTES {
                return Err("Checksum file exceeded maximum allowed size.".to_string());
            }
            bytes.extend_from_slice(&data);
        }
        let text = String::from_utf8(bytes)
            .map_err(|_| "Checksum file was not valid UTF-8 text.".to_string())?;
        parse_sha256_manifest(&text, target_filename).ok_or_else(|| {
            format!("Could not find valid SHA-256 entry for {target_filename} in checksum file.")
        })
    }
}

fn ensure_no_https_downgrade(requested_url: &str, final_url: &reqwest::Url) -> Result<(), String> {
    if requested_url.trim().to_ascii_lowercase().starts_with("https://")
        && final_url.scheme() != "https"
    {
        return Err(format!(
            "Refusing insecure redirect from HTTPS to {} ({final_url}).",
            final_url.scheme()
        ));
    }
    Ok(())
}

fn extract_filename_from_url(raw_url: &str) -> Result<String, String> {
    let without_query = raw_url
        .trim()
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let filename = without_query.rsplit('/').next().unwrap_or("").trim();
    if filename.is_empty()
        || filename == "."
        || filename == ".."
        || filename.contains('\\')
        || filename.contains('/')
    {
        return Err(format!("Invalid release asset filename in URL: {raw_url}"));
    }
    Ok(filename.to_string())
}

pub fn parse_github_sha256_digest(digest: &str) -> Option<String> {
    let (alg, val) = digest.trim().split_once(':')?;
    if !alg.eq_ignore_ascii_case("sha256") {
        return None;
    }
    is_hex_sha256(val).then(|| val.to_ascii_lowercase())
}

pub fn resolve_expected_sha256(
    sidecar_result: Option<Result<String, String>>,
    api_digest_hex: Option<&str>,
    target_filename: &str,
) -> Result<ResolvedChecksum, String> {
    let api_sha = api_digest_hex
        .map(str::trim)
        .filter(|s| is_hex_sha256(s))
        .map(|s| s.to_ascii_lowercase());

    match (sidecar_result, api_sha) {
        (Some(Ok(sidecar_raw)), Some(api)) => {
            let sidecar = sidecar_raw.trim().to_ascii_lowercase();
            if !is_hex_sha256(&sidecar) {
                return Ok(ResolvedChecksum {
                    sha256: api,
                    source: "GitHub release asset digest".to_string(),
                    warning: Some(format!(
                        "Checksum file entry for {target_filename} was invalid; used GitHub release asset digest instead."
                    )),
                });
            }
            if sidecar != api {
                return Err(format!(
                    "Conflicting SHA-256 checksums for {target_filename}: checksum file reported {sidecar}, while GitHub release asset digest reported {api}. Refusing unverified download."
                ));
            }
            Ok(ResolvedChecksum {
                sha256: sidecar,
                source: "checksum file + GitHub release digest".to_string(),
                warning: None,
            })
        }
        (Some(Ok(sidecar_raw)), None) => {
            let sidecar = sidecar_raw.trim().to_ascii_lowercase();
            if !is_hex_sha256(&sidecar) {
                return Err(format!(
                    "Checksum file returned an invalid SHA-256 value for {target_filename}. Existing installation was kept untouched."
                ));
            }
            Ok(ResolvedChecksum {
                sha256: sidecar,
                source: "checksum file".to_string(),
                warning: None,
            })
        }
        (Some(Err(sidecar_err)), Some(api)) => Ok(ResolvedChecksum {
            sha256: api,
            source: "GitHub release asset digest".to_string(),
            warning: Some(format!(
                "Checksum file verification unavailable for {target_filename} ({sidecar_err}); falling back to verified GitHub release asset digest."
            )),
        }),
        (None, Some(api)) => Ok(ResolvedChecksum {
            sha256: api,
            source: "GitHub release asset digest".to_string(),
            warning: None,
        }),
        (Some(Err(sidecar_err)), None) => Err(format!(
            "Could not verify {target_filename}: {sidecar_err} No valid GitHub release asset SHA-256 digest was available. Existing installation was kept untouched."
        )),
        (None, None) => Err(format!(
            "No trusted SHA-256 checksum file or GitHub release asset digest was available for {target_filename}. Existing installation was kept untouched."
        )),
    }
}

pub fn parse_sha256_manifest(text: &str, target_filename: &str) -> Option<String> {
    let target = target_filename.trim();
    if target.is_empty() {
        return None;
    }
    let target_low = target.to_ascii_lowercase();
    let cleaned = text.trim_start_matches('\u{FEFF}');

    if let Some(ps_result) = parse_powershell_format_list(cleaned, target) {
        return ps_result;
    }

    let mut matches: Vec<String> = Vec::new();
    let mut standalone_hashes: Vec<String> = Vec::new();
    let mut non_standalone_lines: usize = 0;
    let mut saw_invalid_for_target = false;
    let mut saw_malformed_line = false;

    for raw_line in cleaned.lines() {
        let line = raw_line.trim().trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        // 1. Standalone 64-char SHA-256 hash (or explicit `sha256:<64-hex>`).
        if is_hex_sha256(line) {
            standalone_hashes.push(line.to_ascii_lowercase());
            continue;
        }
        if let Some(prefixed) = parse_github_sha256_digest(line) {
            standalone_hashes.push(prefixed);
            continue;
        }

        non_standalone_lines += 1;

        // 2. BSD / OpenSSL style: `SHA256 (file) = hash` or `SHA2-256(file)=hash`
        if let Some(cap) = BSD_RE.captures(line) {
            let alg = cap.get(1).unwrap().as_str();
            let fname = cap.get(2).unwrap().as_str();
            let hash_raw = cap.get(3).unwrap().as_str();
            if matches_target_filename(fname, target) {
                if is_sha256_algorithm_label(alg) && is_hex_sha256(hash_raw) {
                    matches.push(hash_raw.to_ascii_lowercase());
                } else {
                    saw_invalid_for_target = true;
                }
            }
            continue;
        }

        // 3. PowerShell Format-Table style: `SHA256  <hash>  <path>`
        if let Some(cap) = PS_TABLE_RE.captures(line) {
            let alg = cap.get(1).unwrap().as_str();
            if is_known_hash_algorithm(alg) {
                let hash_raw = cap.get(2).unwrap().as_str();
                let fname = cap.get(3).unwrap().as_str();
                if matches_target_filename(fname, target) {
                    if is_sha256_algorithm_label(alg) && is_hex_sha256(hash_raw) {
                        matches.push(hash_raw.to_ascii_lowercase());
                    } else {
                        saw_invalid_for_target = true;
                    }
                }
                continue;
            }
        }

        // 4. GNU `sha256sum` style: `<hash>  [*]<filename>`
        if let Some(cap) = GNU_HASH_FIRST_RE.captures(line) {
            let hash_raw = cap.get(1).unwrap().as_str();
            let fname = cap.get(2).unwrap().as_str();
            if matches_target_filename(fname, target) {
                if is_hex_sha256(hash_raw) {
                    matches.push(hash_raw.to_ascii_lowercase());
                } else {
                    saw_invalid_for_target = true;
                }
            }
            continue;
        }

        // 5. Filename followed by hash (`file: hash`, `file = hash`, `file  hash`)
        let fn_cap = FILENAME_LAST_KV_RE
            .captures(line)
            .or_else(|| FILENAME_WS_HASH_RE.captures(line));
        if let Some(cap) = fn_cap {
            let fname = cap.get(1).unwrap().as_str();
            let hash_token = cap.get(2).unwrap().as_str();
            if matches_target_filename(fname, target) {
                if let Some(h) = parse_sha256_token(hash_token) {
                    matches.push(h);
                } else {
                    saw_invalid_for_target = true;
                }
            } else if line.to_ascii_lowercase().contains(&target_low) {
                // Guard against prefixed wrong-algorithm lines like `SHA512 target.zip <hash>`.
                let first_tok = fname.split_whitespace().next().unwrap_or("");
                if is_known_hash_algorithm(first_tok) {
                    saw_invalid_for_target = true;
                }
            }
            continue;
        }

        saw_malformed_line = true;
        if line.to_ascii_lowercase().contains(&target_low) {
            saw_invalid_for_target = true;
        }
    }

    if saw_invalid_for_target {
        return None;
    }
    if !matches.is_empty() {
        if !standalone_hashes.is_empty() {
            return None;
        }
        let first = &matches[0];
        if matches.iter().any(|h| h != first) {
            return None;
        }
        return Some(first.clone());
    }
    if standalone_hashes.len() == 1 && non_standalone_lines == 0 && !saw_malformed_line {
        return Some(standalone_hashes[0].clone());
    }
    None
}

/// Parses PowerShell `Get-FileHash | Format-List` output.
/// Returns `None` if the input does not look like Format-List output,
/// `Some(Some(hash))` on a valid unambiguous match for `target_filename`,
/// or `Some(None)` if it is Format-List output that is malformed, wrong-algorithm,
/// ambiguous, or does not match `target_filename`.
fn parse_powershell_format_list(text: &str, target_filename: &str) -> Option<Option<String>> {
    let mut is_format_list = false;
    let mut cur_alg: Option<String> = None;
    let mut cur_hash: Option<String> = None;
    let mut cur_path: Option<String> = None;
    let mut matches: Vec<String> = Vec::new();
    let mut saw_invalid = false;

    let flush = |alg: &mut Option<String>,
                 hash: &mut Option<String>,
                 path: &mut Option<String>,
                 matches: &mut Vec<String>,
                 saw_invalid: &mut bool| {
        if alg.is_none() && hash.is_none() && path.is_none() {
            return;
        }
        match path.as_deref() {
            Some(p) if matches_target_filename(p, target_filename) => {
                let alg_ok = alg
                    .as_deref()
                    .map(is_sha256_algorithm_label)
                    .unwrap_or(true);
                let hash_ok = hash.as_deref().filter(|h| is_hex_sha256(h));
                match (alg_ok, hash_ok) {
                    (true, Some(h)) => matches.push(h.to_ascii_lowercase()),
                    _ => *saw_invalid = true,
                }
            }
            Some(_) => {}
            None => {
                // Incomplete Format-List record without Path must not match ambiguously.
                *saw_invalid = true;
            }
        }
        *alg = None;
        *hash = None;
        *path = None;
    };

    for raw_line in text.lines() {
        let line = raw_line.trim().trim_end_matches('\r');
        if line.is_empty() {
            if is_format_list {
                flush(
                    &mut cur_alg,
                    &mut cur_hash,
                    &mut cur_path,
                    &mut matches,
                    &mut saw_invalid,
                );
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let Some((key_raw, val_raw)) = line.split_once(':') else {
            if is_format_list {
                return Some(None);
            }
            return None;
        };
        let key = key_raw.trim().to_ascii_lowercase();
        let val = val_raw.trim();
        match key.as_str() {
            "algorithm" => {
                is_format_list = true;
                if cur_alg.is_some() {
                    flush(
                        &mut cur_alg,
                        &mut cur_hash,
                        &mut cur_path,
                        &mut matches,
                        &mut saw_invalid,
                    );
                }
                cur_alg = Some(val.to_string());
            }
            "hash" => {
                is_format_list = true;
                if cur_hash.is_some() {
                    flush(
                        &mut cur_alg,
                        &mut cur_hash,
                        &mut cur_path,
                        &mut matches,
                        &mut saw_invalid,
                    );
                }
                cur_hash = Some(val.to_string());
            }
            "path" => {
                is_format_list = true;
                if cur_path.is_some() {
                    flush(
                        &mut cur_alg,
                        &mut cur_hash,
                        &mut cur_path,
                        &mut matches,
                        &mut saw_invalid,
                    );
                }
                cur_path = Some(val.to_string());
            }
            _ => {
                if is_format_list {
                    return Some(None);
                }
                return None;
            }
        }
    }

    if !is_format_list {
        return None;
    }

    flush(
        &mut cur_alg,
        &mut cur_hash,
        &mut cur_path,
        &mut matches,
        &mut saw_invalid,
    );

    if saw_invalid || matches.is_empty() {
        return Some(None);
    }
    let first = &matches[0];
    if matches.iter().any(|h| h != first) {
        return Some(None);
    }
    Some(Some(first.clone()))
}

fn parse_sha256_token(token: &str) -> Option<String> {
    let trimmed = token.trim();
    if is_hex_sha256(trimmed) {
        return Some(trimmed.to_ascii_lowercase());
    }
    parse_github_sha256_digest(trimmed)
}

fn is_sha256_algorithm_label(alg: &str) -> bool {
    matches!(
        alg.trim().to_ascii_uppercase().as_str(),
        "SHA256" | "SHA-256" | "SHA2-256"
    )
}

fn is_known_hash_algorithm(alg: &str) -> bool {
    matches!(
        alg.trim().to_ascii_uppercase().as_str(),
        "SHA256"
            | "SHA-256"
            | "SHA2-256"
            | "SHA512"
            | "SHA-512"
            | "SHA2-512"
            | "SHA384"
            | "SHA-384"
            | "SHA1"
            | "SHA-1"
            | "MD5"
            | "SHA3-256"
            | "SHA3-512"
            | "BLAKE2B"
            | "BLAKE2S"
            | "CRC32"
    )
}

fn matches_target_filename(candidate: &str, target_filename: &str) -> bool {
    let mut s = candidate.trim();
    s = strip_matching_quotes(s);
    s = s.trim_start_matches('*').trim();
    s = strip_matching_quotes(s);
    if s.is_empty() {
        return false;
    }
    let normalized = s.replace('\\', "/");
    let base = normalized.rsplit('/').next().unwrap_or("");
    base.eq_ignore_ascii_case(target_filename.trim())
}

fn strip_matching_quotes(s: &str) -> &str {
    if s.len() >= 2 {
        let bytes = s.as_bytes();
        if (bytes[0] == b'"' && bytes[s.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[s.len() - 1] == b'\'')
        {
            return s[1..s.len() - 1].trim();
        }
    }
    s
}

fn is_hex_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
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
    let target_low = target_exe.to_ascii_lowercase();
    let mut matched_index: Option<usize> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        if entry
            .unix_mode()
            .is_some_and(|m| (m & 0o170000) == 0o120000)
        {
            continue;
        }
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        let base = enclosed
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if base == target_low {
            if matched_index.is_some() {
                return Err(format!(
                    "Archive contained multiple {target_exe} entries; refusing ambiguous extraction."
                ));
            }
            if entry.size() > MAX_EXTRACTED_EXE_BYTES {
                return Err(format!(
                    "Archive entry {target_exe} exceeded maximum allowed size ({} bytes).",
                    entry.size()
                ));
            }
            matched_index = Some(i);
        }
    }
    let idx = matched_index.ok_or_else(|| format!("Archive did not contain {target_exe}"))?;
    let entry = archive.by_index(idx).map_err(|e| e.to_string())?;
    let out_path = dst_dir.join(target_exe);
    let mut out = std::fs::File::create(&out_path).map_err(|e| e.to_string())?;
    let written = std::io::copy(&mut entry.take(MAX_EXTRACTED_EXE_BYTES + 1), &mut out)
        .map_err(|e| e.to_string())?;
    if written == 0 {
        let _ = std::fs::remove_file(&out_path);
        return Err(format!("Extracted {target_exe} was empty."));
    }
    if written > MAX_EXTRACTED_EXE_BYTES {
        let _ = std::fs::remove_file(&out_path);
        return Err(format!(
            "Extracted {target_exe} exceeded maximum allowed size."
        ));
    }
    out.sync_all().map_err(|e| e.to_string())?;
    Ok(out_path)
}

/// Atomically replace `target` with `staged`, keeping a verified backup of the previous managed
/// binary in `rollback_dir` so callers can roll back if post-install verification fails.
pub fn replace_with_backup(
    staged: &Path,
    target: &Path,
    rollback_dir: &Path,
    label: &str,
) -> Result<InstallBackup, String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("Invalid install target path: {}", target.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(rollback_dir).map_err(|e| e.to_string())?;

    let backup_path = if target.is_file() {
        let backup = rollback_dir.join(format!("{label}.bak"));
        std::fs::copy(target, &backup).map_err(|e| {
            format!("Could not back up existing {label} before replacement: {e}. Existing installation was kept untouched.")
        })?;
        Some(backup)
    } else {
        None
    };

    match std::fs::rename(staged, target) {
        Ok(()) => Ok(InstallBackup {
            target: target.to_path_buf(),
            backup_path,
        }),
        Err(rename_err) => {
            // If staging and target are on different volumes (cross-device move fails),
            // copy into a unique sibling temp file in `parent` and atomically rename that
            // so we never truncate or corrupt an in-use executable.
            let sibling = parent.join(format!(".{label}.{}.tmp", uuid::Uuid::new_v4().simple()));
            let copy_res = (|| -> Result<(), String> {
                let mut src = std::fs::File::open(staged).map_err(|e| e.to_string())?;
                let mut dst = std::fs::File::create(&sibling).map_err(|e| e.to_string())?;
                std::io::copy(&mut src, &mut dst).map_err(|e| e.to_string())?;
                dst.sync_all().map_err(|e| e.to_string())?;
                std::fs::rename(&sibling, target).map_err(|e| e.to_string())?;
                Ok(())
            })();
            match copy_res {
                Ok(()) => {
                    let _ = std::fs::remove_file(staged);
                    Ok(InstallBackup {
                        target: target.to_path_buf(),
                        backup_path,
                    })
                }
                Err(fallback_err) => {
                    let _ = std::fs::remove_file(&sibling);
                    Err(format!(
                        "Could not replace {label} (it may be in use by an active download): {rename_err} / {fallback_err}. Previous working version retained."
                    ))
                }
            }
        }
    }
}

/// Atomically replace `target` with `staged`, keeping previous binary in `rollback/` for safety.
pub fn atomic_replace_with_rollback(
    staged: &Path,
    target: &Path,
    rollback_dir: &Path,
    label: &str,
) -> Result<(), String> {
    replace_with_backup(staged, target, rollback_dir, label).map(|_| ())
}

fn extract_version_from_output(raw_output: &str) -> Option<String> {
    VER_NUM_RE
        .captures(raw_output)
        .map(|c| c.get(1).unwrap().as_str().to_string())
        .filter(|v| is_valid_version(v))
}

fn verify_expected_version(
    dep_id: &str,
    raw_output: &str,
    expected: Option<&str>,
) -> Result<Option<String>, String> {
    let actual = extract_version_from_output(raw_output);
    if let Some(exp) = expected.map(str::trim).filter(|v| is_valid_version(v)) {
        let Some(ref act) = actual else {
            return Err(format!(
                "Could not determine version of {dep_id} from output: {}",
                raw_output.trim()
            ));
        };
        if compare_versions(act, exp) != std::cmp::Ordering::Equal {
            return Err(format!(
                "Version mismatch for {dep_id}: expected {exp}, but executable reported {act}."
            ));
        }
    } else if raw_output.trim().is_empty() {
        return Err(format!("{dep_id} returned empty version output."));
    }
    Ok(actual)
}

async fn verify_installed_or_rollback(
    dep_id: &str,
    target: &Path,
    expected_version: Option<&str>,
    backups: &[InstallBackup],
) -> Result<(Option<String>, String), String> {
    let check = async {
        let raw = verify_binary_exec(target).await?;
        let ver = verify_expected_version(dep_id, &raw, expected_version)?;
        Ok::<(Option<String>, String), String>((ver, raw))
    }
    .await;
    match check {
        Ok(res) => Ok(res),
        Err(err) => {
            let mut rollback_notes = Vec::new();
            for b in backups {
                if let Err(re) = b.restore() {
                    rollback_notes.push(re);
                }
            }
            if rollback_notes.is_empty() {
                Err(format!(
                    "Post-install verification failed for {dep_id}: {err}. Previous installation was restored."
                ))
            } else {
                Err(format!(
                    "Post-install verification failed for {dep_id}: {err}. Rollback encountered errors: {}",
                    rollback_notes.join("; ")
                ))
            }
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
            asset_sha256: None,
            checksum_url: None,
        };
    };

    match verify_binary_exec(&path).await {
        Ok(raw_ver) => {
            let parsed_ver = extract_version_from_output(&raw_ver);
            let today = chrono::Utc::now().date_naive();
            let deno_outdated = id == "deno"
                && parsed_ver
                    .as_deref()
                    .is_some_and(|v| compare_versions(v, MIN_DENO_VERSION) == std::cmp::Ordering::Less);
            let ytdlp_aged = id == "yt-dlp"
                && parsed_ver
                    .as_deref()
                    .is_some_and(|v| is_ytdlp_older_than_90_days(v, today));
            let outdated = deno_outdated || ytdlp_aged;
            let install_note = if id == "yt-dlp" {
                let kind = detect_ytdlp_install_kind(&path, &get_tools_dir());
                if kind == YtDlpInstallKind::PipOrPython {
                    " [pip/Python install]"
                } else {
                    ""
                }
            } else {
                ""
            };
            DependencyStatus {
                id: id.into(),
                name: name.into(),
                installed: true,
                working: true,
                source,
                path: Some(path.to_string_lossy().to_string()),
                version: parsed_ver,
                latest_version: None,
                // Never claim an installable update before remote release metadata & asset are verified.
                update_available: false,
                outdated,
                status_text: if deno_outdated {
                    format!("Outdated (requires >= {MIN_DENO_VERSION})")
                } else if ytdlp_aged {
                    "Outdated (>90 days old)".to_string()
                } else {
                    "Ready".to_string()
                },
                detail: format!("{raw_ver}{install_note}"),
                checked_at: Some(utc_now_iso()),
                release_url: None,
                asset_url: None,
                asset_sha256: None,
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
            asset_sha256: None,
            checksum_url: None,
        },
    }
}

fn apply_ffmpeg_release_info(
    dep: &mut DependencyStatus,
    info: &CachedReleaseInfo,
    settings: &AppSettings,
) {
    dep.release_url = info.release_url.clone();
    if info.asset_url.is_some() {
        dep.asset_url = info.asset_url.clone();
        dep.asset_sha256 = info.asset_sha256.clone();
        dep.checksum_url = info.checksum_url.clone();
    } else if settings.allow_intense_repo_ffmpeg_fallback {
        // Replace the entire asset tuple so BtbN's checksum/digest is never paired with the mirror.
        dep.asset_url = Some(INTENSE_FFMPEG_URL.to_string());
        dep.asset_sha256 = None;
        dep.checksum_url = Some(INTENSE_FFMPEG_SHA_URL.to_string());
    } else {
        dep.asset_url = None;
        dep.asset_sha256 = None;
        dep.checksum_url = None;
    }
    // BtbN's rolling release tag is literally "latest" — only expose
    // genuine numeric versions as `latest_version`.
    dep.latest_version = info
        .latest_version
        .as_deref()
        .filter(|v| is_valid_version(v))
        .map(str::to_string);
    dep.checked_at = Some(info.checked_at.clone());
    dep.update_available = false;
    if !dep.installed {
        dep.status_text = "Missing".to_string();
        dep.detail = "Click Install to download verified FFmpeg/FFprobe.".to_string();
    } else if dep.working {
        dep.status_text = "Ready".to_string();
    }
}

fn apply_remote_check_failure(dep: &mut DependencyStatus, err: &str) {
    dep.update_available = false;
    dep.latest_version = None;
    if dep.working && !dep.outdated {
        dep.status_text = "Ready (offline)".to_string();
        dep.detail = format!("{} — unable to check updates: {err}", dep.detail);
    } else if !dep.working {
        dep.detail = format!("{} — unable to check updates: {err}", dep.detail);
    } else if dep.outdated {
        dep.detail = format!("{} — unable to check updates: {err}", dep.detail);
    }
}

fn apply_release_info(dep: &mut DependencyStatus, info: &CachedReleaseInfo, min_ver: Option<&str>) {
    dep.release_url = info.release_url.clone();
    dep.asset_url = info.asset_url.clone();
    dep.asset_sha256 = info.asset_sha256.clone();
    dep.checksum_url = info.checksum_url.clone();
    dep.checked_at = Some(info.checked_at.clone());
    dep.update_available = false;
    dep.outdated = false;

    let valid_latest = info
        .latest_version
        .as_deref()
        .map(str::trim)
        .filter(|v| is_valid_version(v));
    dep.latest_version = valid_latest.map(str::to_string);

    // Missing or broken executables stay reported as Missing / Broken, never as merely an update.
    if !dep.working {
        return;
    }

    let valid_cur = dep
        .version
        .as_deref()
        .map(str::trim)
        .filter(|v| is_valid_version(v));
    let has_asset = info
        .asset_url
        .as_deref()
        .is_some_and(|u| !u.trim().is_empty());

    if let (Some(cur), Some(min)) = (valid_cur, min_ver) {
        if compare_versions(cur, min) == std::cmp::Ordering::Less {
            dep.outdated = true;
            dep.status_text = format!("Outdated (requires >= {min})");
            if let Some(lat) = valid_latest {
                if has_asset
                    && compare_versions(cur, lat) == std::cmp::Ordering::Less
                    && compare_versions(lat, min) != std::cmp::Ordering::Less
                {
                    dep.update_available = true;
                }
            }
            return;
        }
    }

    if let (Some(cur), Some(lat)) = (valid_cur, valid_latest) {
        if compare_versions(cur, lat) == std::cmp::Ordering::Less {
            let ytdlp_aged = dep.id == "yt-dlp"
                && is_ytdlp_older_than_90_days(cur, chrono::Utc::now().date_naive());
            if has_asset {
                dep.update_available = true;
                dep.outdated = ytdlp_aged;
                dep.status_text = if ytdlp_aged {
                    format!("Outdated (>90 days) · Update available ({lat})")
                } else {
                    format!("Update available ({lat})")
                };
            } else {
                dep.outdated = ytdlp_aged;
                dep.status_text = if ytdlp_aged {
                    "Outdated (>90 days old)".to_string()
                } else {
                    "Ready".to_string()
                };
                dep.detail = format!(
                    "{} — release {lat} found without a compatible Windows x64 asset.",
                    dep.detail
                );
            }
            return;
        }
    }

    if dep.id == "yt-dlp" {
        if let Some(cur) = valid_cur {
            if is_ytdlp_older_than_90_days(cur, chrono::Utc::now().date_naive()) {
                dep.outdated = true;
                dep.status_text = "Outdated (>90 days old)".to_string();
                return;
            }
        }
    }

    dep.status_text = "Ready".to_string();
}

pub fn build_dependency_summary(
    deps: &[DependencyStatus],
    remote_checked: bool,
    offline: bool,
) -> String {
    let broken: Vec<&DependencyStatus> = deps.iter().filter(|d| !d.working).collect();
    let outdated: Vec<&DependencyStatus> =
        deps.iter().filter(|d| d.working && d.outdated).collect();
    let updates: Vec<&DependencyStatus> = deps
        .iter()
        .filter(|d| d.working && d.update_available && !d.outdated)
        .collect();

    if broken.len() == 1 {
        let d = broken[0];
        let state = if d.installed { "broken" } else { "missing" };
        return format!("{} is {state}.", d.name);
    }
    if broken.len() > 1 {
        let names = broken
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return format!("{} media tools missing or broken ({names}).", broken.len());
    }
    if outdated.len() == 1 {
        return format!(
            "{} is below the minimum required version.",
            outdated[0].name
        );
    }
    if outdated.len() > 1 {
        let names = outdated
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return format!("{names} are below the minimum required version.");
    }
    if updates.len() == 1 {
        let d = updates[0];
        let base = match (&d.version, &d.latest_version) {
            (Some(cur), Some(lat)) => format!("{} update available: {cur} → {lat}", d.name),
            _ => format!("{} update available", d.name),
        };
        return if offline {
            format!("{base} (some checks unavailable).")
        } else {
            format!("{base}.")
        };
    }
    if updates.len() > 1 {
        let names = updates
            .iter()
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        return if offline {
            format!(
                "{} media tools need an update ({names}; some checks unavailable).",
                updates.len()
            )
        } else {
            format!("{} media tools need an update ({names}).", updates.len())
        };
    }
    if offline {
        return "Unable to check updates; using existing working tools.".to_string();
    }
    if remote_checked {
        "All media tools are installed and up to date.".to_string()
    } else {
        "All media tools are ready.".to_string()
    }
}

fn extract_asset_url_and_sha256(asset: &serde_json::Value) -> (Option<String>, Option<String>) {
    let url = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .filter(|u| u.trim().to_ascii_lowercase().starts_with("https://"))
        .map(str::to_string);
    let sha = asset
        .get("digest")
        .and_then(|v| v.as_str())
        .and_then(parse_github_sha256_digest);
    (url, sha)
}

fn extract_https_url(asset: &serde_json::Value) -> Option<String> {
    asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .filter(|u| u.trim().to_ascii_lowercase().starts_with("https://"))
        .map(str::to_string)
}

fn pick_ytdlp_asset(json: &serde_json::Value) -> PickedReleaseAsset {
    let mut picked = PickedReleaseAsset::default();
    if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name == "yt-dlp.exe" {
                let (url, sha) = extract_asset_url_and_sha256(a);
                picked.asset_url = url;
                picked.asset_sha256 = sha;
            } else if name == "SHA2-256SUMS" {
                // Never read `digest` from the checksum manifest asset itself.
                picked.checksum_url = extract_https_url(a);
            }
        }
    }
    picked
}

fn pick_deno_asset(json: &serde_json::Value) -> PickedReleaseAsset {
    let mut picked = PickedReleaseAsset::default();
    if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            // Explicitly NEVER match `denort`, `libdenort`, `aarch64`, or `bsdiff`!
            if name == "deno-x86_64-pc-windows-msvc.zip" {
                let (url, sha) = extract_asset_url_and_sha256(a);
                picked.asset_url = url;
                picked.asset_sha256 = sha;
            } else if name == "deno-x86_64-pc-windows-msvc.zip.sha256sum" {
                // Never read `digest` from the `.sha256sum` asset itself.
                picked.checksum_url = extract_https_url(a);
            }
        }
    }
    picked
}

fn pick_ffmpeg_asset(json: &serde_json::Value) -> PickedReleaseAsset {
    let mut picked = PickedReleaseAsset::default();
    if let Some(assets) = json.get("assets").and_then(|a| a.as_array()) {
        for a in assets {
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if name == "ffmpeg-master-latest-win64-gpl.zip" {
                let (url, sha) = extract_asset_url_and_sha256(a);
                picked.asset_url = url;
                picked.asset_sha256 = sha;
            } else if name == "checksums.sha256" {
                // Never read `digest` from `checksums.sha256` itself.
                picked.checksum_url = extract_https_url(a);
            }
        }
    }
    picked
}

fn classify_path_source(path: &Path) -> String {
    #[cfg(target_os = "windows")]
    {
        let low = path.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
        if low.contains("\\microsoft\\winget\\") {
            return "winget".to_string();
        }
    }
    let _ = path;
    "system".to_string()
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
    // Always preferred over system/WinGet/user installs so IMD never modifies them.
    let managed = get_tools_dir().join(&exe_name);
    if managed.is_file() {
        return Some((managed, "managed".to_string()));
    }

    // 3. System PATH (distinguishing WinGet shims/packages when applicable)
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(&exe_name);
            if candidate.is_file() {
                let source = classify_path_source(&candidate);
                return Some((candidate, source));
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
        if matches!(name, "deno" | "ffmpeg" | "ffprobe") {
            if let Ok(lad) = std::env::var("LOCALAPPDATA") {
                let winget_root = PathBuf::from(lad).join("Microsoft").join("WinGet");
                let winget_link = winget_root.join("Links").join(&exe_name);
                if winget_link.is_file() {
                    return Some((winget_link, "winget".to_string()));
                }
                let winget = winget_root.join("Packages");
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

/// Detect optional conversion engines without downloading anything automatically.
pub fn find_optional_tool(id: &str, custom: Option<&str>) -> Option<(PathBuf, String)> {
    let exes: &[&str] = if cfg!(target_os = "windows") {
        match id {
            "7z" => &["7z.exe", "7za.exe"],
            "pandoc" => &["pandoc.exe"],
            "libreoffice" => &["soffice.exe", "soffice.com"],
            "libvips" => &["vips.exe"],
            "gallery-dl" => &["gallery-dl.exe"],
            _ => return None,
        }
    } else {
        match id {
            "7z" => &["7z", "7zz", "7za"],
            "pandoc" => &["pandoc"],
            "libreoffice" => &["soffice", "libreoffice"],
            "libvips" => &["vips"],
            "gallery-dl" => &["gallery-dl"],
            _ => return None,
        }
    };

    // 1. Custom path or directory
    if let Some(c) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        let cp = PathBuf::from(c);
        if cp.is_file() {
            return Some((cp, "custom".into()));
        }
        for exe in exes {
            let joined = cp.join(exe);
            if joined.is_file() {
                return Some((joined, "custom".into()));
            }
        }
    }

    // 2. Managed tools directory
    let managed_root = get_tools_dir();
    for exe in exes {
        let p = managed_root.join(exe);
        if p.is_file() {
            return Some((p, "managed".into()));
        }
    }

    // 3. System PATH
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for exe in exes {
                let candidate = dir.join(exe);
                if candidate.is_file() {
                    let source = classify_path_source(&candidate);
                    return Some((candidate, source));
                }
            }
        }
    }

    // 4. Standard Windows installation directories (never downloads anything)
    #[cfg(target_os = "windows")]
    {
        let mut extra_dirs: Vec<PathBuf> = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(base) = std::env::var(env_key) {
                let b = PathBuf::from(base);
                match id {
                    "7z" => extra_dirs.push(b.join("7-Zip")),
                    "libreoffice" => extra_dirs.push(b.join("LibreOffice").join("program")),
                    "pandoc" => extra_dirs.push(b.join("Pandoc")),
                    "libvips" => {
                        extra_dirs.push(b.join("libvips").join("bin"));
                        extra_dirs.push(b.join("vips").join("bin"));
                    }
                    _ => {}
                }
            }
        }
        if let Ok(lad) = std::env::var("LOCALAPPDATA") {
            let l = PathBuf::from(&lad);
            if id == "pandoc" {
                extra_dirs.push(l.join("Pandoc"));
            }
            extra_dirs.push(l.join("Microsoft").join("WinGet").join("Links"));
        }
        for d in extra_dirs {
            for exe in exes {
                let candidate = d.join(exe);
                if candidate.is_file() {
                    let source = classify_path_source(&candidate);
                    return Some((candidate, source));
                }
            }
        }
    }
    None
}

/// Pure-filesystem LibreOffice version lookup (never spawns `soffice.exe` or allocates a console).
pub fn read_libreoffice_version_from_files(soffice_path: &Path) -> Option<String> {
    let dir = soffice_path.parent()?;
    // 1. Check `bootstrap.ini` (`ProductKey=LibreOffice 26.8`)
    let bootstrap = dir.join("bootstrap.ini");
    if let Ok(content) = std::fs::read_to_string(&bootstrap) {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(val) = trimmed.strip_prefix("ProductKey=") {
                if let Some(v) = extract_version_from_output(val) {
                    return Some(v);
                }
            }
        }
    }
    // 2. Fallback: check `version.ini` (`UpdateID=LibreOffice_26_...` or `MsiProductVersion=...`)
    let ver_ini = dir.join("version.ini");
    if let Ok(content) = std::fs::read_to_string(&ver_ini) {
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(val) = trimmed.strip_prefix("MsiProductVersion=") {
                if let Some(v) = extract_version_from_output(val) {
                    return Some(v);
                }
            }
            if let Some(val) = trimmed.strip_prefix("UpdateID=") {
                if let Some(rest) = val.strip_prefix("LibreOffice_") {
                    let major = rest.split('_').next().unwrap_or("");
                    if !major.is_empty() && major.chars().all(|c| c.is_ascii_digit()) {
                        return Some(major.to_string());
                    }
                }
            }
        }
    }
    None
}

async fn probe_libreoffice_headless_version(exe: &Path) -> (bool, Option<String>) {
    let Ok(work) = tempfile::tempdir() else {
        return (exe.is_file(), None);
    };
    let profile_uri = format!(
        "file:///{}",
        work.path().to_string_lossy().replace('\\', "/").trim_start_matches('/')
    );
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.arg(format!("-env:UserInstallation={profile_uri}"))
        .args([
            "--headless",
            "--nologo",
            "--nofirststartwizard",
            "--norestore",
            "--version",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await else {
        return (exe.is_file(), None);
    };
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let ver = extract_version_from_output(&text);
    (out.status.success() || ver.is_some(), ver)
}

async fn probe_optional_version(exe: &Path, args: &[&str]) -> (bool, Option<String>) {
    let mut cmd = Command::new(exe);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(10), cmd.output()).await else {
        return (false, None);
    };
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let ver = extract_version_from_output(&text);
    (out.status.success() || ver.is_some(), ver)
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
    use std::io::Write;

    const DENO_2_9_10_SHA256: &str =
        "a450f28de01bcad49005eb4a1963883e871c19a0a1f642292882e5d079f3482d";
    const DENO_2_9_10_SIDECAR: &str = "\r\nAlgorithm : SHA256\r\nHash      : A450F28DE01BCAD49005EB4A1963883E871C19A0A1F642292882E5D079F3482D\r\nPath      : C:\\a\\deno\\deno\\target\\release\\deno-x86_64-pc-windows-msvc.zip\r\n\r\n";

    #[test]
    fn picks_real_deno_not_denort_and_never_uses_checksum_asset_digest() {
        let deno_rel = serde_json::json!({
            "assets": [
                {
                    "name": "denort-x86_64-pc-windows-msvc.zip",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.9.10/denort-x86_64-pc-windows-msvc.zip",
                    "digest": "sha256:018ebe83f58f6d8d28db780028574524e1e64818958acb08d684a26282d96dfc"
                },
                {
                    "name": "deno-x86_64-pc-windows-msvc.zip",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip",
                    "digest": format!("sha256:{DENO_2_9_10_SHA256}")
                },
                {
                    "name": "deno-x86_64-pc-windows-msvc.zip.sha256sum",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip.sha256sum",
                    "digest": "sha256:fef0dd64ae2e3b28386e38e0c44016e02d629a677695b7df348efb8f0817f70c"
                },
                {
                    "name": "deno-x86_64-pc-windows-msvc.sha256sum",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.sha256sum",
                    "digest": "sha256:2f75ebae9dc5eb2ac0af28edebdcb500fbf926a72695b7df348efb8f0817f70c"
                }
            ]
        });
        let picked = pick_deno_asset(&deno_rel);
        assert_eq!(
            picked.asset_url.as_deref(),
            Some("https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip")
        );
        assert_eq!(
            picked.checksum_url.as_deref(),
            Some("https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip.sha256sum")
        );
        assert_eq!(picked.asset_sha256.as_deref(), Some(DENO_2_9_10_SHA256));
        assert_ne!(
            picked.asset_sha256.as_deref(),
            Some("fef0dd64ae2e3b28386e38e0c44016e02d629a677695b7df348efb8f0817f70c"),
            "Must never use the .sha256sum file's own digest as the ZIP digest"
        );

        // When only the .sha256sum asset has a digest and the ZIP asset omits digest, asset_sha256 MUST be None.
        let no_zip_digest = serde_json::json!({
            "assets": [
                {
                    "name": "deno-x86_64-pc-windows-msvc.zip",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip"
                },
                {
                    "name": "deno-x86_64-pc-windows-msvc.zip.sha256sum",
                    "browser_download_url": "https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip.sha256sum",
                    "digest": "sha256:fef0dd64ae2e3b28386e38e0c44016e02d629a677695b7df348efb8f0817f70c"
                }
            ]
        });
        assert!(pick_deno_asset(&no_zip_digest).asset_sha256.is_none());

        // yt-dlp and ffmpeg pickers preserve exact asset digest without picking checksum file digest.
        let ytdlp_rel = serde_json::json!({
            "assets": [
                {"name": "yt-dlp.exe", "browser_download_url": "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe", "digest": "sha256:4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6"},
                {"name": "SHA2-256SUMS", "browser_download_url": "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/SHA2-256SUMS", "digest": "sha256:5c7f6f4e4a3be743b9e3bbf13f46a281e8441b8d921a4c4a55d639c0849b4949"}
            ]
        });
        let yp = pick_ytdlp_asset(&ytdlp_rel);
        assert_eq!(
            yp.asset_sha256.as_deref(),
            Some("4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6")
        );

        let ffmpeg_rel = serde_json::json!({
            "assets": [
                {"name": "ffmpeg-master-latest-win64-gpl-shared.zip", "browser_download_url": "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl-shared.zip", "digest": "sha256:e22fc793f42295a01eed8ff7b6d35fd0dd22c0b2e528243aed9eb0aa82ddff9a"},
                {"name": "ffmpeg-master-latest-win64-gpl.zip", "browser_download_url": "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip", "digest": "sha256:f1a09831b2502b96f6985e253fde59071f95905123e8520aeace03bd95b1d978"},
                {"name": "checksums.sha256", "browser_download_url": "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/checksums.sha256", "digest": "sha256:29da2f8e36ae9b309432a1327c4389ece7b5cb9b05b5ccfc914168558185584d"}
            ]
        });
        let fp = pick_ffmpeg_asset(&ffmpeg_rel);
        assert_eq!(
            fp.asset_sha256.as_deref(),
            Some("f1a09831b2502b96f6985e253fde59071f95905123e8520aeace03bd95b1d978")
        );
    }

    #[test]
    fn parses_real_deno_v2_9_10_and_all_valid_sha256_formats() {
        let target = "deno-x86_64-pc-windows-msvc.zip";
        let h_upper = DENO_2_9_10_SHA256.to_ascii_uppercase();

        // Exact published Deno v2.9.10 PowerShell Format-List sidecar (CRLF)
        assert_eq!(
            parse_sha256_manifest(DENO_2_9_10_SIDECAR, target),
            Some(DENO_2_9_10_SHA256.to_string())
        );

        // With UTF-8 BOM and surrounding whitespace
        let with_bom = format!("\u{FEFF}  \r\n{DENO_2_9_10_SIDECAR}  ");
        assert_eq!(
            parse_sha256_manifest(&with_bom, target),
            Some(DENO_2_9_10_SHA256.to_string())
        );

        // Standalone 64-char SHA-256 (e.g. Intense ffmpeg.exe.sha256)
        assert_eq!(
            parse_sha256_manifest(
                "5af82a0d4fe2b9eae211b967332ea97edfc51c6b328ca35b827e73eac560dc0d\r\n",
                "ffmpeg.exe"
            ),
            Some("5af82a0d4fe2b9eae211b967332ea97edfc51c6b328ca35b827e73eac560dc0d".to_string())
        );

        // GNU sha256sum (multi-file yt-dlp and ffmpeg manifests, plus `*` binary marker)
        let ytdlp_manifest = "64dc23fcd1838b1c085d20b4e60c63add7d8847f93348f58f28dc91ddf9a07cf  yt-dlp\n4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6  yt-dlp.exe\n";
        assert_eq!(
            parse_sha256_manifest(ytdlp_manifest, "yt-dlp.exe"),
            Some("4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6".to_string())
        );
        let ffmpeg_manifest = "e22fc793f42295a01eed8ff7b6d35fd0dd22c0b2e528243aed9eb0aa82ddff9a  ffmpeg-master-latest-win64-gpl-shared.zip\nf1a09831b2502b96f6985e253fde59071f95905123e8520aeace03bd95b1d978  ffmpeg-master-latest-win64-gpl.zip\n";
        assert_eq!(
            parse_sha256_manifest(ffmpeg_manifest, "ffmpeg-master-latest-win64-gpl.zip"),
            Some("f1a09831b2502b96f6985e253fde59071f95905123e8520aeace03bd95b1d978".to_string())
        );
        assert_eq!(
            parse_sha256_manifest(&format!("{DENO_2_9_10_SHA256} *{target}\r\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );
        assert_eq!(
            parse_sha256_manifest(
                &format!("  {h_upper}  *C:\\a\\deno\\{target}  \r\n"),
                target
            ),
            Some(DENO_2_9_10_SHA256.to_string())
        );

        // Filename followed by hash (whitespace, colon, equals)
        assert_eq!(
            parse_sha256_manifest(&format!("{target}  {h_upper}\r\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );
        assert_eq!(
            parse_sha256_manifest(&format!("*{target}: {DENO_2_9_10_SHA256}\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );
        assert_eq!(
            parse_sha256_manifest(&format!("{target} = {DENO_2_9_10_SHA256}\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );

        // BSD / PowerShell style
        assert_eq!(
            parse_sha256_manifest(&format!("SHA256 ({target}) = {h_upper}\r\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );
        assert_eq!(
            parse_sha256_manifest(&format!("SHA2-256({target})={DENO_2_9_10_SHA256}\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );
        assert_eq!(
            parse_sha256_manifest(
                &format!("SHA256  {h_upper}  C:\\build\\{target}\r\n"),
                target
            ),
            Some(DENO_2_9_10_SHA256.to_string())
        );

        // Explicit `sha256:` GitHub digest helper
        assert_eq!(
            parse_github_sha256_digest(&format!("sha256:{h_upper}")),
            Some(DENO_2_9_10_SHA256.to_string())
        );
        assert_eq!(
            parse_sha256_manifest(&format!("\u{FEFF}sha256:{h_upper}\r\n"), target),
            Some(DENO_2_9_10_SHA256.to_string())
        );
    }

    #[test]
    fn rejects_invalid_wrong_algorithm_unrelated_and_ambiguous_checksums() {
        let target = "deno-x86_64-pc-windows-msvc.zip";
        let sha512 = "a".repeat(128);
        let sha1 = "b".repeat(40);
        let short = "c".repeat(63);

        // Wrong asset (deno.exe sidecar must not match deno-x86_64-pc-windows-msvc.zip)
        let deno_exe_sidecar = "\r\nAlgorithm : SHA256\r\nHash      : 428008EA031E5DE664A50D321E1F628BDE45D6D40D333E861868B1AF412340B2\r\nPath      : C:\\a\\deno\\deno\\target\\release\\deno.exe\r\n\r\n";
        assert_eq!(parse_sha256_manifest(deno_exe_sidecar, target), None);

        // Substring trap (prefixed/suffixed filenames must never match)
        assert_eq!(
            parse_sha256_manifest(&format!("{DENO_2_9_10_SHA256}  not-{target}"), target),
            None
        );
        assert_eq!(
            parse_sha256_manifest(&format!("{DENO_2_9_10_SHA256}  {target}.sha256sum"), target),
            None
        );
        assert_eq!(
            parse_sha256_manifest(&format!("SHA256 (lib{target}) = {DENO_2_9_10_SHA256}"), target),
            None
        );

        // Unrelated multi-file manifest
        let unrelated = format!(
            "{}  denort-x86_64-pc-windows-msvc.zip\n{}  deno-aarch64-pc-windows-msvc.zip\n",
            "1".repeat(64),
            "2".repeat(64)
        );
        assert_eq!(parse_sha256_manifest(&unrelated, target), None);

        // Wrong algorithms (SHA-512, SHA-1, shorter checksums)
        let ps_sha512 = format!("Algorithm : SHA512\r\nHash      : {sha512}\r\nPath      : C:\\a\\{target}\r\n");
        assert_eq!(parse_sha256_manifest(&ps_sha512, target), None);
        let ps_sha512_spoof64 = format!("Algorithm : SHA512\r\nHash      : {DENO_2_9_10_SHA256}\r\nPath      : C:\\a\\{target}\r\n");
        assert_eq!(parse_sha256_manifest(&ps_sha512_spoof64, target), None);
        assert_eq!(
            parse_sha256_manifest(&format!("SHA512 ({target}) = {sha512}"), target),
            None
        );
        assert_eq!(
            parse_sha256_manifest(&format!("SHA1 ({target}) = {sha1}"), target),
            None
        );
        assert_eq!(
            parse_sha256_manifest(&format!("{sha512}  {target}"), target),
            None
        );
        assert_eq!(
            parse_sha256_manifest(&format!("{short}  {target}"), target),
            None
        );
        assert_eq!(parse_sha256_manifest(&sha512, target), None);
        assert_eq!(parse_sha256_manifest(&short, target), None);
        assert_eq!(parse_github_sha256_digest(&format!("sha512:{sha512}")), None);
        assert_eq!(parse_github_sha256_digest(&format!("sha1:{sha1}")), None);
        assert_eq!(parse_github_sha256_digest(DENO_2_9_10_SHA256), None);

        // Ambiguous / conflicting hashes
        let conflicting = format!(
            "{}  {target}\n{}  {target}\n",
            "a".repeat(64),
            "b".repeat(64)
        );
        assert_eq!(parse_sha256_manifest(&conflicting, target), None);
        let two_standalone = format!("{}\n{}\n", "a".repeat(64), "b".repeat(64));
        assert_eq!(parse_sha256_manifest(&two_standalone, target), None);

        // Missing Path in Format-List must not match
        let ps_no_path = format!("Algorithm : SHA256\r\nHash      : {DENO_2_9_10_SHA256}\r\n");
        assert_eq!(parse_sha256_manifest(&ps_no_path, target), None);

        // Empty / HTML / garbage
        assert_eq!(parse_sha256_manifest("", target), None);
        assert_eq!(parse_sha256_manifest("<html>404 Not Found</html>", target), None);
        assert_eq!(
            parse_sha256_manifest(&format!("{target}  not-a-hex-hash"), target),
            None
        );
    }

    #[test]
    fn resolves_checksum_sources_and_fails_closed() {
        let target = "deno-x86_64-pc-windows-msvc.zip";
        let other = "b".repeat(64);

        // Both agree => accepted
        let both_ok = resolve_expected_sha256(
            Some(Ok(DENO_2_9_10_SHA256.to_string())),
            Some(DENO_2_9_10_SHA256),
            target,
        )
        .unwrap();
        assert_eq!(both_ok.sha256, DENO_2_9_10_SHA256);
        assert!(both_ok.source.contains("checksum file"));
        assert!(both_ok.source.contains("GitHub"));

        // Both present and disagree => fail closed
        assert!(resolve_expected_sha256(
            Some(Ok(DENO_2_9_10_SHA256.to_string())),
            Some(&other),
            target
        )
        .is_err());

        // Sidecar parse error + valid GitHub API digest => verified fallback with warning
        let fallback = resolve_expected_sha256(
            Some(Err("Could not find valid SHA-256 entry".to_string())),
            Some(DENO_2_9_10_SHA256),
            target,
        )
        .unwrap();
        assert_eq!(fallback.sha256, DENO_2_9_10_SHA256);
        assert!(fallback.warning.is_some());

        // Missing sidecar + valid GitHub API digest => ok
        let api_only = resolve_expected_sha256(None, Some(DENO_2_9_10_SHA256), target).unwrap();
        assert_eq!(api_only.sha256, DENO_2_9_10_SHA256);

        // Neither source valid => fail closed
        assert!(resolve_expected_sha256(None, None, target).is_err());
        assert!(
            resolve_expected_sha256(Some(Err("HTTP 404".to_string())), None, target).is_err()
        );
        assert!(
            resolve_expected_sha256(Some(Err("parse failed".to_string())), Some("bad"), target)
                .is_err()
        );
    }

    #[test]
    fn extracts_zip_safely_and_verifies_version_matching() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("deno.zip");
        {
            let f = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("deno.exe", opts).unwrap();
            zw.write_all(b"MZ-test-deno-payload").unwrap();
            zw.finish().unwrap();
        }
        let extracted = extract_exe_from_zip(&zip_path, tmp.path(), "deno.exe").unwrap();
        assert_eq!(std::fs::read(&extracted).unwrap(), b"MZ-test-deno-payload");

        // Duplicate deno.exe entries => rejected
        let dup_zip = tmp.path().join("dup.zip");
        {
            let f = std::fs::File::create(&dup_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("deno.exe", opts).unwrap();
            zw.write_all(b"one").unwrap();
            zw.start_file("sub/deno.exe", opts).unwrap();
            zw.write_all(b"two").unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_exe_from_zip(&dup_zip, tmp.path(), "deno.exe").is_err());

        // Version verification
        assert_eq!(
            verify_expected_version(
                "deno",
                "deno 2.9.10 (stable, release, x86_64-pc-windows-msvc)",
                Some("2.9.10")
            )
            .unwrap(),
            Some("2.9.10".to_string())
        );
        assert!(verify_expected_version(
            "deno",
            "deno 2.9.4 (stable, release, x86_64-pc-windows-msvc)",
            Some("2.9.10")
        )
        .is_err());
        assert!(verify_expected_version("deno", "not a version", Some("2.9.10")).is_err());
        assert_eq!(
            verify_expected_version("ffmpeg", "ffmpeg version N-123456 Copyright", None).unwrap(),
            None
        );
        assert!(verify_expected_version("ffmpeg", "   ", None).is_err());
    }

    #[test]
    fn atomic_replace_keeps_rollback_backup_and_restores() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("tool.exe");
        let staged = tmp.path().join("new.exe");
        let rollback = tmp.path().join("rollback");
        std::fs::write(&target, b"old-binary").unwrap();
        std::fs::write(&staged, b"new-binary").unwrap();
        let backup = replace_with_backup(&staged, &target, &rollback, "tool.exe").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new-binary");
        assert_eq!(
            std::fs::read(rollback.join("tool.exe.bak")).unwrap(),
            b"old-binary"
        );
        backup.restore().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"old-binary");

        // Fresh managed install (no prior target): restore removes the new unverified file
        let fresh_target = tmp.path().join("fresh.exe");
        let fresh_staged = tmp.path().join("fresh_new.exe");
        std::fs::write(&fresh_staged, b"fresh-binary").unwrap();
        let fresh_backup =
            replace_with_backup(&fresh_staged, &fresh_target, &rollback, "fresh.exe").unwrap();
        assert!(fresh_backup.backup_path.is_none());
        assert!(fresh_target.is_file());
        fresh_backup.restore().unwrap();
        assert!(!fresh_target.exists());
    }

    fn spawn_mock_http_server(
        routes: Vec<(String, String, Vec<u8>)>,
    ) -> (String, std::thread::JoinHandle<()>) {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for stream in listener.incoming().take(routes.len() + 4) {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    continue;
                }
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("/");
                if let Some((_, status, body)) = routes.iter().find(|(p, _, _)| p == path) {
                    let header = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(body);
                } else {
                    let msg = b"Not Found";
                    let header = format!(
                        "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        msg.len()
                    );
                    let _ = stream.write_all(header.as_bytes());
                    let _ = stream.write_all(msg);
                }
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn end_to_end_local_lifecycle_checksum_errors_and_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("lifecycle.db"))).unwrap();
        let mgr = DependencyManager::new(db);

        let tools_dir = tmp.path().join("tools");
        let staging_dir = tmp.path().join("staging");
        let rollback_dir = tmp.path().join("rollback");
        std::fs::create_dir_all(&tools_dir).unwrap();

        // Build a valid fake zip archive with a non-executable deno.exe to test rollback,
        // plus a real checksum-verified extraction using a mock HTTP server.
        let zip_bytes = {
            let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
            {
                let mut zw = zip::ZipWriter::new(&mut cursor);
                let opts = zip::write::SimpleFileOptions::default();
                zw.start_file("deno.exe", opts).unwrap();
                zw.write_all(b"not-a-valid-pe-binary").unwrap();
                zw.finish().unwrap();
            }
            cursor.into_inner()
        };
        let zip_sha = hex::encode(Sha256::digest(&zip_bytes));
        let ps_sidecar = format!(
            "\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\a\\deno\\deno\\target\\release\\deno-x86_64-pc-windows-msvc.zip\r\n\r\n",
            zip_sha.to_ascii_uppercase()
        );
        let bad_sidecar = format!(
            "\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\a\\deno\\deno\\target\\release\\deno-x86_64-pc-windows-msvc.zip\r\n\r\n",
            "0".repeat(64)
        );
        let (base, _srv) = spawn_mock_http_server(vec![
            (
                "/deno-x86_64-pc-windows-msvc.zip".to_string(),
                "200 OK".to_string(),
                zip_bytes.clone(),
            ),
            (
                "/deno-x86_64-pc-windows-msvc.zip.sha256sum".to_string(),
                "200 OK".to_string(),
                ps_sidecar.into_bytes(),
            ),
            (
                "/bad.sha256sum".to_string(),
                "200 OK".to_string(),
                bad_sidecar.into_bytes(),
            ),
            (
                "/broken.sha256sum".to_string(),
                "200 OK".to_string(),
                b"<html>unparseable</html>".to_vec(),
            ),
        ]);

        // Seed an existing managed deno.exe sentinel to verify it is preserved on EVERY failure!
        let existing_deno = tools_dir.join("deno.exe");
        std::fs::write(&existing_deno, b"existing-deno-2.9.4").unwrap();

        // 1. Checksum mismatch => rejected, existing deno preserved
        let mismatch_rel = CachedReleaseInfo {
            latest_version: Some("2.9.10".into()),
            asset_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip")),
            asset_sha256: None,
            checksum_url: Some(format!("{base}/bad.sha256sum")),
            ..Default::default()
        };
        let err = mgr
            .install_or_update_with_dirs("deno", "Deno", &mismatch_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .unwrap_err();
        assert!(err.contains("mismatch"), "unexpected error: {err}");
        assert_eq!(std::fs::read(&existing_deno).unwrap(), b"existing-deno-2.9.4");

        // 2. Missing checksum metadata (no sidecar & no API digest) => fail closed, preserved
        let no_csum_rel = CachedReleaseInfo {
            latest_version: Some("2.9.10".into()),
            asset_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip")),
            asset_sha256: None,
            checksum_url: None,
            ..Default::default()
        };
        assert!(mgr
            .install_or_update_with_dirs("deno", "Deno", &no_csum_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .is_err());
        assert_eq!(std::fs::read(&existing_deno).unwrap(), b"existing-deno-2.9.4");

        // 3. Offline / unreachable server => fails safely, preserved
        let offline_rel = CachedReleaseInfo {
            latest_version: Some("2.9.10".into()),
            asset_url: Some("http://127.0.0.1:1/deno-x86_64-pc-windows-msvc.zip".into()),
            asset_sha256: Some(zip_sha.clone()),
            checksum_url: Some("http://127.0.0.1:1/deno-x86_64-pc-windows-msvc.zip.sha256sum".into()),
            ..Default::default()
        };
        assert!(mgr
            .install_or_update_with_dirs("deno", "Deno", &offline_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .is_err());
        assert_eq!(std::fs::read(&existing_deno).unwrap(), b"existing-deno-2.9.4");

        // 4. Unparseable sidecar + valid GitHub API digest passes checksum & extraction,
        //    then fails executable verification and preserves existing deno.exe untouched!
        let fallback_rel = CachedReleaseInfo {
            latest_version: Some("2.9.10".into()),
            asset_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip")),
            asset_sha256: Some(zip_sha.clone()),
            checksum_url: Some(format!("{base}/broken.sha256sum")),
            ..Default::default()
        };
        let fb_err = mgr
            .install_or_update_with_dirs("deno", "Deno", &fallback_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .unwrap_err();
        assert!(
            fb_err.contains("Failed to execute") || fb_err.contains("non-zero"),
            "Expected executable check error (meaning API digest fallback succeeded!), got: {fb_err}"
        );
        assert_eq!(std::fs::read(&existing_deno).unwrap(), b"existing-deno-2.9.4");

        // 5. Real PowerShell Format-List sidecar + matching API digest passes checksum & extraction,
        //    then rejects invalid executable cleanly without touching existing deno.exe!
        let ps_rel = CachedReleaseInfo {
            latest_version: Some("2.9.10".into()),
            asset_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip")),
            asset_sha256: Some(zip_sha),
            checksum_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip.sha256sum")),
            ..Default::default()
        };
        let ps_err = mgr
            .install_or_update_with_dirs("deno", "Deno", &ps_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .unwrap_err();
        assert!(
            ps_err.contains("Failed to execute") || ps_err.contains("non-zero"),
            "Expected executable check error (meaning PowerShell sidecar + API digest succeeded!), got: {ps_err}"
        );
        assert_eq!(std::fs::read(&existing_deno).unwrap(), b"existing-deno-2.9.4");
    }

    fn make_dep(id: &str, name: &str, version: Option<&str>, working: bool) -> DependencyStatus {
        DependencyStatus {
            id: id.into(),
            name: name.into(),
            installed: working,
            working,
            source: if working { "system" } else { "missing" }.into(),
            path: working.then(|| format!("C:\\tools\\{id}.exe")),
            version: version.map(str::to_string),
            latest_version: None,
            update_available: false,
            outdated: false,
            status_text: if working { "Ready" } else { "Missing" }.into(),
            detail: String::new(),
            checked_at: None,
            release_url: None,
            asset_url: None,
            asset_sha256: None,
            checksum_url: None,
        }
    }

    fn make_release(latest: Option<&str>, asset: Option<&str>) -> CachedReleaseInfo {
        CachedReleaseInfo {
            latest_version: latest.map(str::to_string),
            asset_url: asset.map(str::to_string),
            asset_sha256: None,
            checksum_url: None,
            release_url: None,
            etag: None,
            last_modified: None,
            checked_at: utc_now_iso(),
        }
    }

    #[test]
    fn evaluates_equal_older_newer_missing_asset_and_outdated_rules() {
        // Equal versions => no update
        let mut ytdlp = make_dep("yt-dlp", "yt-dlp", Some("2026.12.12"), true);
        apply_release_info(
            &mut ytdlp,
            &make_release(Some("2026.12.12"), Some("https://example/yt-dlp.exe")),
            None,
        );
        assert!(!ytdlp.update_available);
        assert_eq!(ytdlp.status_text, "Ready");

        // Installed newer than latest => no update
        let mut newer = make_dep("yt-dlp", "yt-dlp", Some("2026.12.22.232701"), true);
        apply_release_info(
            &mut newer,
            &make_release(Some("2026.12.12"), Some("https://example/yt-dlp.exe")),
            None,
        );
        assert!(!newer.update_available);
        assert_eq!(newer.status_text, "Ready");

        // Installed older with valid Windows asset => update available
        let mut deno = make_dep("deno", "Deno", Some("2.9.4"), true);
        apply_release_info(
            &mut deno,
            &make_release(Some("2.9.10"), Some("https://example/deno.zip")),
            Some(MIN_DENO_VERSION),
        );
        assert!(deno.update_available);
        assert!(!deno.outdated);
        assert_eq!(deno.status_text, "Update available (2.9.10)");
        assert_eq!(
            build_dependency_summary(&[ytdlp.clone(), deno.clone()], true, false),
            "Deno update available: 2.9.4 → 2.9.10."
        );

        // Installed older WITHOUT Windows asset => must NOT advertise installable update
        let mut no_asset = make_dep("deno", "Deno", Some("2.9.4"), true);
        apply_release_info(
            &mut no_asset,
            &make_release(Some("2.9.10"), None),
            Some(MIN_DENO_VERSION),
        );
        assert!(!no_asset.update_available);
        assert_eq!(no_asset.status_text, "Ready");

        // Missing or unparseable latest version => no update
        let mut bad_latest = make_dep("ffmpeg", "FFmpeg", Some("8.0"), true);
        apply_release_info(
            &mut bad_latest,
            &make_release(Some("latest"), Some("https://example/ffmpeg.zip")),
            None,
        );
        assert!(!bad_latest.update_available);
        assert!(bad_latest.latest_version.is_none());

        // Below minimum required version => outdated
        let mut old_deno = make_dep("deno", "Deno", Some("1.46.0"), true);
        apply_release_info(
            &mut old_deno,
            &make_release(Some("2.9.10"), Some("https://example/deno.zip")),
            Some(MIN_DENO_VERSION),
        );
        assert!(old_deno.outdated);
        assert!(old_deno.update_available);
        assert_eq!(
            build_dependency_summary(&[ytdlp.clone(), old_deno], true, false),
            "Deno is below the minimum required version."
        );

        // Offline with working tools => honest offline wording
        let mut offline_dep = make_dep("yt-dlp", "yt-dlp", Some("2026.12.12"), true);
        apply_remote_check_failure(&mut offline_dep, "timeout");
        assert!(!offline_dep.update_available);
        assert_eq!(offline_dep.status_text, "Ready (offline)");
        assert_eq!(
            build_dependency_summary(&[offline_dep], true, true),
            "Unable to check updates; using existing working tools."
        );

        // Missing executable stays missing, never counted as an update
        let mut missing = make_dep("ffmpeg", "FFmpeg", None, false);
        apply_release_info(
            &mut missing,
            &make_release(Some("8.0"), Some("https://example/ffmpeg.zip")),
            None,
        );
        assert!(!missing.update_available);
        assert_eq!(missing.status_text, "Missing");
        assert_eq!(
            build_dependency_summary(&[ytdlp, missing], true, false),
            "FFmpeg is missing."
        );

        // Nightly 4-part CalVer regex captures full build suffix
        let cap = VER_NUM_RE
            .captures("2026.12.22.232701")
            .map(|c| c.get(1).unwrap().as_str());
        assert_eq!(cap, Some("2026.12.22.232701"));
    }

    #[test]
    fn stale_timestamp_and_channel_cache_isolation() {
        assert!(is_timestamp_stale("not-a-timestamp", 12));
        // Future clock-skew timestamp must be treated as stale
        let future = (chrono::Utc::now() + chrono::Duration::hours(2)).to_rfc3339();
        assert!(is_timestamp_stale(&future, 12));

        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("test.db"))).unwrap();
        let mut stable = make_release(Some("2026.12.12"), Some("https://example/yt-dlp.exe"));
        stable.asset_sha256 = Some(DENO_2_9_10_SHA256.to_string());
        db.save_dep_cache("yt-dlp", "stable", &stable);
        let loaded = db.get_dep_cache("yt-dlp", "stable").unwrap();
        assert_eq!(loaded.asset_sha256.as_deref(), Some(DENO_2_9_10_SHA256));
        assert!(
            db.get_dep_cache("yt-dlp", "nightly").is_none(),
            "Switching channels must not reuse another channel's cached release"
        );
    }

    #[test]
    fn migrates_v4_dependency_cache_to_v5_and_persists_asset_sha256() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("v4_upgrade.db");
        {
            // Simulate an existing V4 database without `asset_sha256` column.
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL, description TEXT NOT NULL);
                 INSERT INTO schema_migrations VALUES (1, '2026-01-01T00:00:00+00:00', 'v1');
                 INSERT INTO schema_migrations VALUES (2, '2026-01-01T00:00:00+00:00', 'v2');
                 INSERT INTO schema_migrations VALUES (3, '2026-01-01T00:00:00+00:00', 'v3');
                 INSERT INTO schema_migrations VALUES (4, '2026-01-01T00:00:00+00:00', 'v4');
                 CREATE TABLE dependency_cache (
                     dep_id TEXT PRIMARY KEY,
                     channel TEXT NOT NULL,
                     latest_version TEXT,
                     asset_url TEXT,
                     checksum_url TEXT,
                     release_url TEXT,
                     etag TEXT,
                     last_modified TEXT,
                     checked_at TEXT NOT NULL
                 );
                 INSERT INTO dependency_cache VALUES (
                     'deno', 'stable', '2.9.10',
                     'https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip',
                     'https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip.sha256sum',
                     'https://github.com/denoland/deno/releases/tag/v2.9.10',
                     '\"etag-1\"', NULL, '2026-12-29T00:00:00+00:00'
                 );",
            )
            .unwrap();
        }
        let db = Database::open(Some(db_path)).unwrap();
        let migrated = db.get_dep_cache("deno", "stable").unwrap();
        assert_eq!(migrated.latest_version.as_deref(), Some("2.9.10"));
        assert!(migrated.asset_sha256.is_none());

        let mut updated = migrated;
        updated.asset_sha256 = Some(DENO_2_9_10_SHA256.to_string());
        db.save_dep_cache("deno", "stable", &updated);
        assert_eq!(
            db.get_dep_cache("deno", "stable")
                .unwrap()
                .asset_sha256
                .as_deref(),
            Some(DENO_2_9_10_SHA256)
        );
    }

    #[test]
    fn post_install_refresh_clears_update_badge_and_classifies_winget() {
        let mut deno = make_dep("deno", "Deno", Some("2.9.10"), true);
        deno.source = "managed".to_string();
        let mut rel = make_release(
            Some("2.9.10"),
            Some("https://github.com/denoland/deno/releases/download/v2.9.10/deno-x86_64-pc-windows-msvc.zip"),
        );
        rel.asset_sha256 = Some(DENO_2_9_10_SHA256.to_string());
        apply_release_info(&mut deno, &rel, Some(MIN_DENO_VERSION));
        assert!(!deno.update_available);
        assert!(!deno.outdated);
        assert_eq!(deno.status_text, "Ready");
        assert_eq!(deno.version.as_deref(), Some("2.9.10"));
        assert_eq!(deno.latest_version.as_deref(), Some("2.9.10"));
        assert_eq!(deno.source, "managed");
        assert_eq!(
            build_dependency_summary(&[deno], true, false),
            "All media tools are installed and up to date."
        );

        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                classify_path_source(Path::new(
                    r"C:\Users\demo\AppData\Local\Microsoft\WinGet\Links\deno.exe"
                )),
                "winget"
            );
            assert_eq!(
                classify_path_source(Path::new(r"C:\Users\demo\.deno\bin\deno.exe")),
                "system"
            );
        }
    }

    #[tokio::test]
    async fn full_install_with_real_executable_and_version_mismatch_rollback() {
        // Use a real runnable executable (`rustc`-compiled tiny stub) so we actually verify
        // extraction -> checksum -> exec -> version check -> backup -> atomic replace ->
        // post-install verification -> rollback without touching the user's real Deno install.
        let tmp = tempfile::tempdir().unwrap();
        let stub_src = tmp.path().join("stub.rs");
        let stub_exe_294 = tmp.path().join("deno_294.exe");
        let stub_exe_2910 = tmp.path().join("deno_2910.exe");
        std::fs::write(
            &stub_src,
            "fn main() { println!(\"deno 2.9.4 (stable, release, x86_64-pc-windows-msvc)\"); }",
        )
        .unwrap();
        let c1 = std::process::Command::new("rustc")
            .args([stub_src.to_str().unwrap(), "-o", stub_exe_294.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(c1.success());

        std::fs::write(
            &stub_src,
            "fn main() { println!(\"deno 2.9.10 (stable, release, x86_64-pc-windows-msvc)\"); }",
        )
        .unwrap();
        let c2 = std::process::Command::new("rustc")
            .args([stub_src.to_str().unwrap(), "-o", stub_exe_2910.to_str().unwrap()])
            .status()
            .unwrap();
        assert!(c2.success());

        let zip_2910 = {
            let mut cur = std::io::Cursor::new(Vec::<u8>::new());
            let mut zw = zip::ZipWriter::new(&mut cur);
            zw.start_file("deno.exe", zip::write::SimpleFileOptions::default())
                .unwrap();
            zw.write_all(&std::fs::read(&stub_exe_2910).unwrap()).unwrap();
            zw.finish().unwrap();
            cur.into_inner()
        };
        let sha_2910 = hex::encode(Sha256::digest(&zip_2910));
        let sidecar_2910 = format!(
            "\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : C:\\a\\deno\\deno\\target\\release\\deno-x86_64-pc-windows-msvc.zip\r\n\r\n",
            sha_2910.to_ascii_uppercase()
        );
        let (base, _srv) = spawn_mock_http_server(vec![
            (
                "/deno-x86_64-pc-windows-msvc.zip".to_string(),
                "200 OK".to_string(),
                zip_2910,
            ),
            (
                "/deno-x86_64-pc-windows-msvc.zip.sha256sum".to_string(),
                "200 OK".to_string(),
                sidecar_2910.into_bytes(),
            ),
        ]);

        let tools_dir = tmp.path().join("tools");
        let staging_dir = tmp.path().join("staging");
        let rollback_dir = tmp.path().join("rollback");
        std::fs::create_dir_all(&tools_dir).unwrap();
        let target = tools_dir.join("deno.exe");
        std::fs::copy(&stub_exe_294, &target).unwrap();

        let db = Database::open(Some(tmp.path().join("stub.db"))).unwrap();
        let mgr = DependencyManager::new(db);

        // Wrong expected version (2.9.11 when binary reports 2.9.10) => must reject and preserve 2.9.4!
        let wrong_ver_rel = CachedReleaseInfo {
            latest_version: Some("2.9.11".into()),
            asset_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip")),
            asset_sha256: Some(sha_2910.clone()),
            checksum_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip.sha256sum")),
            ..Default::default()
        };
        let ver_err = mgr
            .install_or_update_with_dirs("deno", "Deno", &wrong_ver_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .unwrap_err();
        assert!(ver_err.contains("Version mismatch"), "unexpected error: {ver_err}");
        assert!(verify_binary_exec(&target).await.unwrap().contains("2.9.4"));

        // Matching version (2.9.10) => installs cleanly, backs up 2.9.4, reports managed 2.9.10!
        let ok_rel = CachedReleaseInfo {
            latest_version: Some("2.9.10".into()),
            asset_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip")),
            asset_sha256: Some(sha_2910),
            checksum_url: Some(format!("{base}/deno-x86_64-pc-windows-msvc.zip.sha256sum")),
            ..Default::default()
        };
        let st = mgr
            .install_or_update_with_dirs("deno", "Deno", &ok_rel, &tools_dir, &staging_dir, &rollback_dir)
            .await
            .unwrap();
        assert!(st.working);
        assert_eq!(st.source, "managed");
        assert_eq!(st.version.as_deref(), Some("2.9.10"));
        assert!(!st.update_available);
        assert!(verify_binary_exec(&target).await.unwrap().contains("2.9.10"));
        assert!(
            verify_binary_exec(&rollback_dir.join("deno.exe.bak"))
                .await
                .unwrap()
                .contains("2.9.4")
        );
    }

    #[test]
    fn detects_ytdlp_install_kinds_accurately() {
        let managed = Path::new(r"C:\Users\demo\AppData\Local\IntenseMediaDownloader\tools");
        assert_eq!(
            detect_ytdlp_install_kind(
                Path::new(r"C:\Users\demo\AppData\Local\IntenseMediaDownloader\tools\yt-dlp.exe"),
                managed,
            ),
            YtDlpInstallKind::ManagedBinary
        );
        assert_eq!(
            detect_ytdlp_install_kind(
                Path::new(r"C:\Users\demo\AppData\Local\Programs\Python\Python312\Scripts\yt-dlp.exe"),
                managed,
            ),
            YtDlpInstallKind::PipOrPython
        );
        assert_eq!(
            detect_ytdlp_install_kind(
                Path::new(r"/home/demo/.venv/lib/python3.12/site-packages/yt_dlp"),
                Path::new("/home/demo/.local/share/imd/tools"),
            ),
            YtDlpInstallKind::PipOrPython
        );
        assert_eq!(
            detect_ytdlp_install_kind(
                Path::new(r"C:\Users\demo\AppData\Local\Microsoft\WinGet\Packages\yt-dlp.yt-dlp\yt-dlp.exe"),
                managed,
            ),
            YtDlpInstallKind::WinGet
        );
    }

    #[test]
    fn flags_ytdlp_older_than_90_days() {
        let today = chrono::NaiveDate::from_ymd_opt(2027, 1, 2).unwrap();
        assert!(!is_ytdlp_older_than_90_days("2026.12.20", today));
        assert!(!is_ytdlp_older_than_90_days("2026.10.04", today)); // exactly 90 days
        assert!(is_ytdlp_older_than_90_days("2026.10.03", today)); // 91 days
        assert!(is_ytdlp_older_than_90_days("2026.01.15.231200", today)); // nightly > 90 days
        assert!(!is_ytdlp_older_than_90_days("not-a-date", today));
    }
}
