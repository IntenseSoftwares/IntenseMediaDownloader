//! Tauri 2 application state, IPC commands, event streaming, updater, direct/HLS downloader, and graceful shutdown.

pub mod artwork;
pub mod bulk_import;
pub mod clipboard;
pub mod constants;
pub mod converter;
pub mod cookies;
pub mod db;
pub mod deps;
pub mod direct_dl;
pub mod enrichers;
pub mod ffmpeg;
pub mod file_detect;
pub mod folder_icon;
pub mod library;
pub mod logging;
pub mod matcher;
pub mod models;
pub mod naming;
pub mod notifications;
pub mod paths;
pub mod pipeline;
pub mod scheduler;
pub mod settings;
pub mod social;
pub mod spotify;
pub mod tagger;
pub mod text;
pub mod universal_resolver;
pub mod universal_service;
pub mod updater;
pub mod url_parser;
pub mod ytdlp;
pub mod ytm_scraper;

use crate::artwork::ArtworkManager;
use crate::constants::{APP_NAME, APP_VERSION, COMPANY_NAME, REPO_URL, WEBSITE_URL};
use crate::cookies::CookieManager;
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::direct_dl::DirectDownloadService;
use crate::enrichers::MetadataEnrichers;
use crate::ffmpeg::FFmpegTools;
use crate::library::MusicLibraryManager;
use crate::logging::{init_tracing, ActivityBus};
use crate::models::{
    utc_now_iso, ActivitySummary, AppUpdateState, AppUpdateStatus, BulkExtractResult,
    BulkImportDetail, BulkImportItem, BulkImportRecord, BulkQueueRequest, BulkQueueResult,
    CollectionMetadata, CookieProfile, DependencyReport, DependencyStatus, DirectDownloadJob,
    DirectInspectResult, DownloadMode, DuplicateGroup, LibraryEntry, LogEvent, MatchCandidate,
    MigrationReport, OptionalEngineStatus, ParsedInput, PreviewResult, SessionManifest,
    TagVerificationResult, TrackJob, TrackMetadata, UniversalJob,
};
use crate::naming::render_track_filename;
use crate::notifications::{builtin_sound_data_uri, load_custom_sound_data_uri};
use crate::paths::{
    clear_dir_contents, dir_size_bytes, get_app_data_dir, get_artwork_cache_dir, get_cache_dir,
    get_temp_downloads_dir, get_work_dir, open_containing_folder,
};
use crate::pipeline::PipelineService;
use crate::settings::{AppSettings, SettingsManager};
use crate::universal_service::{LocalConvertRequest, UniversalDownloadRequest, UniversalService};
use crate::updater::{
    is_pubkey_configured, is_valid_app_update, AppUpdaterState, UNCONFIGURED_PUBKEY_MARKER,
};
use crate::url_parser::parse_multiple_inputs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::UpdaterExt;

const UPDATER_CONFIGURED_PUBKEY: &str = UNCONFIGURED_PUBKEY_MARKER;

pub struct AppState {
    pub db: Database,
    pub settings: SettingsManager,
    pub deps: DependencyManager,
    pub cookies: CookieManager,
    pub logs: ActivityBus,
    pub pipeline: PipelineService,
    pub direct_dl: DirectDownloadService,
    pub universal: UniversalService,
    pub social: crate::social::service::SocialService,
    pub updater: AppUpdaterState,
    pub migration_report: Mutex<Option<MigrationReport>>,
    pub last_dep_report: Mutex<Option<DependencyReport>>,
}

#[derive(serde::Serialize)]
pub struct AppInfo {
    pub app_name: &'static str,
    pub company_name: &'static str,
    pub version: &'static str,
    pub repo_url: &'static str,
    pub website_url: &'static str,
    pub data_dir: String,
    pub cache_size_bytes: u64,
    pub db_stats: serde_json::Value,
    pub migration_report: Option<MigrationReport>,
    pub incomplete_queue_count: usize,
}

#[tauri::command]
fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        app_name: APP_NAME,
        company_name: COMPANY_NAME,
        version: APP_VERSION,
        repo_url: REPO_URL,
        website_url: WEBSITE_URL,
        data_dir: get_app_data_dir().to_string_lossy().to_string(),
        cache_size_bytes: dir_size_bytes(&get_cache_dir()),
        db_stats: state.db.cache_stats(),
        migration_report: state.migration_report.lock().ok().and_then(|g| g.clone()),
        incomplete_queue_count: state.db.load_incomplete_queue_jobs().len(),
    }
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.settings.get()
}

#[tauri::command]
async fn save_settings(state: State<'_, AppState>, next: AppSettings) -> Result<AppSettings, String> {
    let saved = state.settings.save(next)?;
    state.pipeline.sync_settings(&saved);
    state.social.sync_settings(&saved);
    state.universal.sync_limits(&saved).await;
    state.logs.set_level(&saved.log_level);
    state.logs.info("settings", "Settings saved.", "", None);
    Ok(saved)
}

#[tauri::command]
fn get_activity_summary(state: State<'_, AppState>) -> ActivitySummary {
    state.pipeline.activity_summary()
}

/// Explicit user-triggered native clipboard read (Paste button).
/// Never stores clipboard history or logs clipboard contents.
#[tauri::command]
fn read_clipboard_text_explicit() -> Result<Option<String>, String> {
    crate::clipboard::read_text_native()
}

/// Opt-in clipboard link check gated strictly on backend consent settings.
/// Returns ONLY a single validated supported URL, never arbitrary clipboard text.
#[tauri::command]
fn read_clipboard_url_if_enabled(state: State<'_, AppState>) -> Result<Option<String>, String> {
    let cfg = state.settings.get();
    if !(cfg.clipboard_watch_enabled && cfg.clipboard_consent_granted) {
        return Ok(None);
    }
    let Some(raw) = crate::clipboard::read_text_native()? else {
        return Ok(None);
    };
    Ok(crate::clipboard::extract_supported_url(&raw))
}

#[tauri::command]
fn write_clipboard_text(text: String) -> Result<(), String> {
    crate::clipboard::write_text_native(&text)
}

#[tauri::command]
fn preview_filename(template: String, format: String, mode: DownloadMode) -> String {
    let sample = TrackMetadata {
        title: if mode == DownloadMode::Audio {
            "End Game (Taylor's Version)".into()
        } else {
            "Official Gameplay Showcase".into()
        },
        primary_artist: "Taylor Swift".into(),
        artists: vec!["Taylor Swift".into(), "Ed Sheeran".into()],
        album: Some("reputation".into()),
        channel_name: Some("Intense Softwares".into()),
        track_number: Some(2),
        collection_position: Some(2),
        release_year: Some(2026),
        media_mode: mode,
        ..Default::default()
    };
    render_track_filename(&sample, &format, &template)
}

#[tauri::command]
fn classify_inputs(raw_text: String, mode: DownloadMode) -> Vec<ParsedInput> {
    parse_multiple_inputs(&raw_text, mode)
}

// ── Bulk Import (Telegram exports, pasted text, batch URLs) ─────────────────
#[tauri::command]
fn bulk_extract_from_path(
    state: State<'_, AppState>,
    path: String,
    mode: DownloadMode,
) -> Result<BulkExtractResult, String> {
    let history = state.db.build_bulk_history_index(mode);
    let res = crate::bulk_import::extract_from_path(Path::new(path.trim()), mode, &history)?;
    state.logs.info(
        "import",
        format!(
            "Extracted {} link(s) from '{}' ({} valid, {} duplicate, {} unsupported)",
            res.total_found,
            res.source_label,
            res.valid_count,
            res.duplicate_count,
            res.unsupported_count
        ),
        "",
        None,
    );
    Ok(res)
}

#[tauri::command]
fn bulk_extract_from_text(
    state: State<'_, AppState>,
    text: String,
    mode: DownloadMode,
    source_label: Option<String>,
) -> Result<BulkExtractResult, String> {
    let history = state.db.build_bulk_history_index(mode);
    let label = source_label
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Pasted text".to_string());
    let res = crate::bulk_import::extract_from_text(&text, mode, &label, &history)?;
    state.logs.info(
        "import",
        format!(
            "Extracted {} link(s) from pasted text ({} valid, {} duplicate, {} unsupported)",
            res.total_found, res.valid_count, res.duplicate_count, res.unsupported_count
        ),
        "",
        None,
    );
    Ok(res)
}

#[tauri::command]
async fn bulk_resolve_item_metadata(
    state: State<'_, AppState>,
    item: BulkImportItem,
    mode: DownloadMode,
) -> Result<BulkImportItem, String> {
    let settings = state.settings.get();
    Ok(state
        .pipeline
        .resolve_bulk_item_metadata(item, mode, &settings)
        .await)
}

#[tauri::command]
async fn bulk_submit_import(
    state: State<'_, AppState>,
    request: BulkQueueRequest,
) -> Result<BulkQueueResult, String> {
    let settings = state.settings.get();
    state.pipeline.submit_bulk_import(request, settings).await
}

#[tauri::command]
fn bulk_list_imports(state: State<'_, AppState>, limit: Option<usize>) -> Vec<BulkImportRecord> {
    state.db.list_bulk_imports(limit.unwrap_or(100))
}

#[tauri::command]
fn bulk_get_import(state: State<'_, AppState>, import_id: String) -> Option<BulkImportDetail> {
    state.db.get_bulk_import_detail(&import_id)
}

#[tauri::command]
fn bulk_delete_imports(
    state: State<'_, AppState>,
    import_ids: Vec<String>,
) -> Result<usize, String> {
    state.db.delete_bulk_imports(&import_ids)
}

#[tauri::command]
fn bulk_clear_imports(state: State<'_, AppState>) -> Result<usize, String> {
    state.db.clear_bulk_imports()
}

#[tauri::command]
async fn resolve_preview(
    state: State<'_, AppState>,
    raw_input: String,
    mode: DownloadMode,
    selected_channel_tab: Option<String>,
    force_refresh: bool,
) -> Result<PreviewResult, String> {
    let settings = state.settings.get();
    state
        .pipeline
        .resolve_preview(
            &raw_input,
            mode,
            &settings,
            selected_channel_tab,
            force_refresh,
        )
        .await
}

#[tauri::command]
async fn queue_collection(
    state: State<'_, AppState>,
    collection: CollectionMetadata,
    selected_indices: Option<Vec<usize>>,
    selected_playlist_ids: Option<Vec<String>>,
    selected_format_id: Option<String>,
) -> Result<SessionManifest, String> {
    let settings = state.settings.get();
    state
        .pipeline
        .create_and_start_session(
            collection,
            settings,
            selected_indices,
            selected_playlist_ids,
            selected_format_id,
        )
        .await
}

#[tauri::command]
async fn pause_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.pipeline.pause_job(&job_id).await;
    Ok(())
}

#[tauri::command]
async fn cancel_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state.pipeline.cancel_job(&job_id).await;
    Ok(())
}

#[tauri::command]
async fn pause_all(state: State<'_, AppState>) -> Result<(), String> {
    state.pipeline.pause_all().await;
    Ok(())
}

#[tauri::command]
async fn cancel_all(state: State<'_, AppState>) -> Result<(), String> {
    state.pipeline.cancel_all().await;
    Ok(())
}

#[tauri::command]
async fn retry_job(state: State<'_, AppState>, job_id: String) -> Result<(), String> {
    state
        .pipeline
        .retry_job(&job_id, state.settings.get())
        .await
}

#[tauri::command]
async fn retry_jobs_bulk(
    state: State<'_, AppState>,
    job_ids: Vec<String>,
) -> Result<usize, String> {
    state
        .pipeline
        .retry_jobs_bulk(job_ids, state.settings.get())
        .await
}

#[tauri::command]
async fn retry_all_failed(state: State<'_, AppState>) -> Result<usize, String> {
    state.pipeline.retry_all_failed(state.settings.get()).await
}

#[tauri::command]
async fn remove_jobs(state: State<'_, AppState>, job_ids: Vec<String>) -> Result<usize, String> {
    state.pipeline.remove_jobs(job_ids).await
}

#[tauri::command]
async fn clear_jobs_by_status(
    state: State<'_, AppState>,
    statuses: Vec<String>,
) -> Result<usize, String> {
    state.pipeline.clear_jobs_by_status(statuses).await
}

#[tauri::command]
async fn delete_sessions(
    state: State<'_, AppState>,
    session_ids: Vec<String>,
) -> Result<usize, String> {
    state.pipeline.delete_sessions(session_ids).await
}

#[tauri::command]
async fn clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.pipeline.clear_history().await
}

#[tauri::command]
async fn delete_downloaded_file(
    state: State<'_, AppState>,
    job_id: String,
) -> Result<bool, String> {
    state.pipeline.delete_downloaded_file(&job_id).await
}

#[tauri::command]
async fn resume_interrupted_queue(state: State<'_, AppState>) -> Result<usize, String> {
    let ids: Vec<String> = state
        .db
        .load_incomplete_queue_jobs()
        .into_iter()
        .map(|j| j.job_id)
        .collect();
    state
        .pipeline
        .retry_jobs_bulk(ids, state.settings.get())
        .await
}

#[tauri::command]
async fn approve_candidate(
    state: State<'_, AppState>,
    job_id: String,
    candidate: MatchCandidate,
    authorized: bool,
    remember: bool,
) -> Result<(), String> {
    state
        .pipeline
        .apply_user_decision(
            &job_id,
            candidate,
            authorized,
            remember,
            state.settings.get(),
        )
        .await
}

#[tauri::command]
fn list_sessions(state: State<'_, AppState>, limit: Option<usize>) -> Vec<SessionManifest> {
    state.db.list_sessions(limit.unwrap_or(200))
}

#[tauri::command]
fn get_session(state: State<'_, AppState>, session_id: String) -> Option<SessionManifest> {
    state.db.get_session(&session_id)
}

#[tauri::command]
fn list_recent_jobs(state: State<'_, AppState>, limit: Option<usize>) -> Vec<TrackJob> {
    state.db.list_recent_jobs(limit.unwrap_or(500))
}

#[tauri::command]
fn list_failed_jobs(state: State<'_, AppState>, limit: Option<usize>) -> Vec<TrackJob> {
    state.db.list_failed_jobs(limit.unwrap_or(500))
}

#[tauri::command]
fn list_logs(
    state: State<'_, AppState>,
    level: Option<String>,
    category: Option<String>,
    search: Option<String>,
    limit: Option<usize>,
) -> Vec<LogEvent> {
    state.db.list_logs(
        level.as_deref(),
        category.as_deref(),
        search.as_deref(),
        limit.unwrap_or(400),
    )
}

#[tauri::command]
fn clear_logs(state: State<'_, AppState>) {
    state.db.clear_logs();
}

#[tauri::command]
fn open_folder(path: String) -> Result<(), String> {
    open_containing_folder(Path::new(&path))
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("Only http:// and https:// URLs can be opened externally.".to_string());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", trimmed])
            .spawn()
            .map_err(|e| format!("Failed opening URL: {e}"))?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ── Notifications & Sounds ──────────────────────────────────────────────────
#[tauri::command]
fn get_sound_data_uri(choice: String, custom_path: Option<String>) -> Result<String, String> {
    if choice == "custom" {
        let p = custom_path.unwrap_or_default();
        return load_custom_sound_data_uri(&p);
    }
    Ok(builtin_sound_data_uri(&choice))
}

// ── Direct / M3U8 Downloads ─────────────────────────────────────────────────
#[tauri::command]
async fn direct_inspect_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<DirectInspectResult, String> {
    state.direct_dl.inspect(&url).await
}

#[tauri::command]
async fn direct_enqueue(
    state: State<'_, AppState>,
    url: String,
    destination_dir: Option<String>,
    variant_index: Option<usize>,
    filename_override: Option<String>,
) -> Result<DirectDownloadJob, String> {
    let settings = state.settings.get();
    let dest = destination_dir
        .filter(|d| !d.trim().is_empty())
        .unwrap_or_else(|| settings.output_dir.clone());
    state
        .direct_dl
        .enqueue(url, dest, variant_index, filename_override, settings)
        .await
}

#[tauri::command]
fn direct_list_downloads(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Vec<DirectDownloadJob> {
    state.db.list_direct_downloads(limit.unwrap_or(200))
}

#[tauri::command]
async fn direct_pause(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.direct_dl.pause_or_cancel(&id, true).await;
    Ok(())
}

#[tauri::command]
async fn direct_cancel(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.direct_dl.pause_or_cancel(&id, false).await;
    Ok(())
}

#[tauri::command]
async fn direct_retry(state: State<'_, AppState>, id: String) -> Result<DirectDownloadJob, String> {
    state.direct_dl.retry(&id, state.settings.get()).await
}

#[tauri::command]
async fn direct_remove_bulk(state: State<'_, AppState>, ids: Vec<String>) -> Result<usize, String> {
    state.direct_dl.remove_bulk(ids).await
}

#[tauri::command]
async fn direct_clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.direct_dl.clear_history().await
}

// ── Universal Downloader & Converter ────────────────────────────────────────
#[derive(serde::Serialize)]
struct LocalFileInspectResult {
    path: String,
    filename: String,
    size_bytes: u64,
    relative_subpath: Option<String>,
    detected: crate::file_detect::DetectedFormat,
    valid_outputs: Vec<crate::converter::registry::ConversionCapability>,
    media_probe: Option<crate::converter::media_conv::MediaProbeDetails>,
}

#[tauri::command]
async fn universal_inspect_url(
    state: State<'_, AppState>,
    url: String,
) -> Result<crate::universal_resolver::UniversalInspectResult, String> {
    let cfg = state.settings.get();
    let tools = state.deps.resolve_all_paths(&cfg);
    crate::universal_resolver::inspect_universal_url(
        &url,
        &tools,
        cfg.network_timeout_seconds,
        cfg.universal_allow_local_network,
    )
    .await
}

#[tauri::command]
async fn universal_inspect_local_file(
    state: State<'_, AppState>,
    path: String,
) -> Result<LocalFileInspectResult, String> {
    let cfg = state.settings.get();
    let p = Path::new(path.trim());
    let detected = crate::file_detect::detect_file_format(p, None)?;
    let tools = state.deps.resolve_converter_tools(&cfg);
    let valid_outputs = crate::converter::registry::list_valid_outputs(&detected.format, &tools, false);
    let media_probe = if matches!(
        detected.category,
        crate::file_detect::FileCategory::Video | crate::file_detect::FileCategory::Audio
    ) && tools.ffprobe.is_some()
    {
        Some(crate::converter::media_conv::probe_media_details(p, &tools).await)
    } else {
        None
    };
    Ok(LocalFileInspectResult {
        path: p.to_string_lossy().to_string(),
        filename: p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string(),
        size_bytes: std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
        relative_subpath: None,
        detected,
        valid_outputs,
        media_probe,
    })
}

#[tauri::command]
async fn universal_scan_local_folder(
    state: State<'_, AppState>,
    folder: String,
) -> Result<Vec<LocalFileInspectResult>, String> {
    let cfg = state.settings.get();
    let root = Path::new(folder.trim());
    if !root.is_dir() {
        return Err(format!("Folder does not exist: {}", root.display()));
    }
    let tools = state.deps.resolve_converter_tools(&cfg);
    let mut results = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .max_depth(8)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        if results.len() >= 500 {
            break;
        }
        let p = entry.path();
        let Ok(detected) = crate::file_detect::detect_file_format(p, None) else {
            continue;
        };
        let valid_outputs =
            crate::converter::registry::list_valid_outputs(&detected.format, &tools, false);
        let rel_sub = p
            .parent()
            .and_then(|par| par.strip_prefix(root).ok())
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .filter(|s| !s.is_empty());
        results.push(LocalFileInspectResult {
            path: p.to_string_lossy().to_string(),
            filename: p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string(),
            size_bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
            relative_subpath: rel_sub,
            detected,
            valid_outputs,
            media_probe: None,
        });
    }
    Ok(results)
}

#[tauri::command]
fn universal_list_presets(
    state: State<'_, AppState>,
) -> Vec<crate::converter::registry::ConversionPreset> {
    let cfg = state.settings.get();
    let tools = state.deps.resolve_converter_tools(&cfg);
    crate::converter::registry::list_available_presets(&tools, true)
}

#[tauri::command]
fn universal_list_valid_outputs(
    state: State<'_, AppState>,
    input_format: String,
    include_unavailable: Option<bool>,
) -> Vec<crate::converter::registry::ConversionCapability> {
    let cfg = state.settings.get();
    let tools = state.deps.resolve_converter_tools(&cfg);
    crate::converter::registry::list_valid_outputs(
        &input_format,
        &tools,
        include_unavailable.unwrap_or(false),
    )
}

#[tauri::command]
async fn universal_check_optional_engines(
    state: State<'_, AppState>,
) -> Result<Vec<OptionalEngineStatus>, String> {
    let cfg = state.settings.get();
    Ok(state.deps.inspect_optional_engines(&cfg).await)
}

#[tauri::command]
async fn universal_enqueue_download(
    state: State<'_, AppState>,
    request: UniversalDownloadRequest,
) -> Result<UniversalJob, String> {
    let cfg = state.settings.get();
    state.universal.enqueue_download(request, cfg).await
}

#[tauri::command]
async fn universal_enqueue_local_convert(
    state: State<'_, AppState>,
    request: LocalConvertRequest,
) -> Result<UniversalJob, String> {
    let cfg = state.settings.get();
    state.universal.enqueue_local_convert(request, cfg).await
}

#[tauri::command]
fn universal_list_jobs(state: State<'_, AppState>, limit: Option<usize>) -> Vec<UniversalJob> {
    state.db.list_universal_jobs(limit.unwrap_or(300))
}

#[tauri::command]
async fn universal_pause(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.universal.pause_or_cancel(&id, true).await;
    Ok(())
}

#[tauri::command]
async fn universal_cancel(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.universal.pause_or_cancel(&id, false).await;
    Ok(())
}

#[tauri::command]
async fn universal_retry(state: State<'_, AppState>, id: String) -> Result<UniversalJob, String> {
    let cfg = state.settings.get();
    state.universal.retry(&id, cfg).await
}

#[tauri::command]
async fn universal_remove_bulk(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<usize, String> {
    state.universal.remove_bulk(ids).await
}

#[tauri::command]
async fn universal_clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.universal.clear_history().await
}

// ── Social Media Downloader (Instagram, Threads, Facebook) ──────────────────
#[tauri::command]
fn social_detect_urls(raw_text: String) -> (Vec<crate::social::SocialDetectedUrl>, Vec<String>) {
    crate::social::url::extract_social_urls_from_text(&raw_text)
}

#[tauri::command]
async fn social_resolve_text(
    state: State<'_, AppState>,
    raw_text: String,
    force_refresh: Option<bool>,
    allow_authenticated_retry: Option<bool>,
) -> Result<crate::social::SocialResolveBatchResult, String> {
    let cfg = state.settings.get();
    Ok(state
        .social
        .resolve_text(
            &raw_text,
            &cfg,
            force_refresh.unwrap_or(false),
            allow_authenticated_retry.unwrap_or(true),
        )
        .await)
}

#[tauri::command]
async fn social_enqueue_batch(
    state: State<'_, AppState>,
    request: crate::social::SocialBatchRequest,
) -> Result<crate::social::SocialEnqueueResult, String> {
    let cfg = state.settings.get();
    state.social.enqueue_batch(request, cfg).await
}

#[tauri::command]
fn social_list_jobs(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Vec<crate::social::SocialDownloadJob> {
    state.social.list_jobs(limit.unwrap_or(300))
}

#[tauri::command]
fn social_list_batches(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Vec<crate::social::SocialBatchRecord> {
    state.social.list_batches(limit.unwrap_or(100))
}

#[tauri::command]
fn social_cancel_job(state: State<'_, AppState>, job_id: String) {
    state.social.cancel_job(&job_id);
}

#[tauri::command]
fn social_retry_job(
    state: State<'_, AppState>,
    job_id: String,
) -> Result<crate::social::SocialDownloadJob, String> {
    state.social.retry_job(&job_id)
}

#[tauri::command]
fn social_remove_jobs(state: State<'_, AppState>, ids: Vec<String>) -> Result<usize, String> {
    state.social.remove_jobs(ids)
}

#[tauri::command]
fn social_clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    state.social.clear_history()
}

#[tauri::command]
fn social_clear_preview_cache(state: State<'_, AppState>) -> Result<usize, String> {
    state.db.clear_social_preview_cache()
}

#[tauri::command]
fn social_clear_sessions(state: State<'_, AppState>) -> Result<usize, String> {
    let removed = state.cookies.clear_social_sessions()?;
    let mut cfg = state.settings.get();
    cfg.social_auth_enabled = false;
    cfg.active_social_cookie_profile_id = None;
    let saved = state.settings.save(cfg)?;
    state.social.sync_settings(&saved);
    state.logs.info(
        "auth",
        format!("Cleared {removed} stored social session cookie(s); authentication disabled."),
        "",
        None,
    );
    Ok(removed)
}

// ── Music Library ───────────────────────────────────────────────────────────
#[tauri::command]
fn list_library(state: State<'_, AppState>) -> Vec<LibraryEntry> {
    state.db.list_library_entries()
}

#[tauri::command]
async fn scan_library(
    state: State<'_, AppState>,
    dir: Option<String>,
) -> Result<Vec<LibraryEntry>, String> {
    let settings = state.settings.get();
    let root = dir.unwrap_or(settings.output_dir.clone());
    let tools = state.deps.resolve_all_paths(&settings);
    let mgr = MusicLibraryManager::new(
        state.db.clone(),
        FFmpegTools::new(tools.ffmpeg, tools.ffprobe),
        ArtworkManager::new(
            settings.max_artwork_size_px,
            settings.network_timeout_seconds,
            None,
        ),
    );
    let entries = mgr.scan_directory(Path::new(&root)).await;
    state.logs.info(
        "library",
        format!("Scanned {} audio file(s) in {root}", entries.len()),
        "",
        None,
    );
    Ok(entries)
}

#[tauri::command]
fn detect_library_duplicates(state: State<'_, AppState>) -> Vec<DuplicateGroup> {
    let entries = state.db.list_library_entries();
    MusicLibraryManager::detect_duplicates(&entries)
}

#[tauri::command]
async fn update_library_tags(
    state: State<'_, AppState>,
    file_path: String,
    track: TrackMetadata,
    artwork_source: Option<String>,
    confirmed: bool,
) -> Result<TagVerificationResult, String> {
    let settings = state.settings.get();
    let tools = state.deps.resolve_all_paths(&settings);
    let mgr = MusicLibraryManager::new(
        state.db.clone(),
        FFmpegTools::new(tools.ffmpeg, tools.ffprobe),
        ArtworkManager::new(
            settings.max_artwork_size_px,
            settings.network_timeout_seconds,
            None,
        ),
    );
    mgr.update_tags(
        Path::new(&file_path),
        &track,
        artwork_source.as_deref(),
        confirmed,
    )
    .await
}

#[tauri::command]
async fn rename_library_file(
    state: State<'_, AppState>,
    entry: LibraryEntry,
    template: Option<String>,
    confirmed: bool,
) -> Result<String, String> {
    let settings = state.settings.get();
    let tools = state.deps.resolve_all_paths(&settings);
    let mgr = MusicLibraryManager::new(
        state.db.clone(),
        FFmpegTools::new(tools.ffmpeg, tools.ffprobe),
        ArtworkManager::new(
            settings.max_artwork_size_px,
            settings.network_timeout_seconds,
            None,
        ),
    );
    let tpl = template.unwrap_or(settings.filename_template);
    let p = mgr.rename_from_tags(&entry, &tpl, confirmed).await?;
    Ok(p.to_string_lossy().to_string())
}

#[tauri::command]
async fn repair_library_entry(
    state: State<'_, AppState>,
    entry: LibraryEntry,
    confirmed: bool,
) -> Result<TagVerificationResult, String> {
    let settings = state.settings.get();
    let tools = state.deps.resolve_all_paths(&settings);
    let mgr = MusicLibraryManager::new(
        state.db.clone(),
        FFmpegTools::new(tools.ffmpeg, tools.ffprobe),
        ArtworkManager::new(
            settings.max_artwork_size_px,
            settings.network_timeout_seconds,
            None,
        ),
    );
    let enrichers = MetadataEnrichers::new(
        settings.network_timeout_seconds,
        settings.enable_musicbrainz,
        settings.enable_cover_art_archive,
        settings.enable_itunes,
    );
    mgr.repair_metadata(&entry, &enrichers, confirmed).await
}

// ── Cookies (values never returned!) ────────────────────────────────────────
#[tauri::command]
fn list_cookie_profiles(state: State<'_, AppState>) -> Vec<CookieProfile> {
    state.db.list_cookie_profiles()
}

#[tauri::command]
fn import_cookie_file(
    state: State<'_, AppState>,
    path: String,
    label: String,
) -> Result<CookieProfile, String> {
    let p = Path::new(&path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let prof = if ext == "json" {
        state.cookies.import_json_export(p, &label)?
    } else {
        state.cookies.import_netscape_file(p, &label)?
    };
    state.logs.info(
        "auth",
        format!(
            "Imported cookie profile '{}' ({} cookies; values masked)",
            prof.label, prof.cookie_count
        ),
        "",
        None,
    );
    Ok(prof)
}

#[tauri::command]
fn test_cookie_profile(
    state: State<'_, AppState>,
    profile_id: String,
) -> Result<CookieProfile, String> {
    state.cookies.test_profile(&profile_id)
}

#[tauri::command]
fn remove_cookie_profile(state: State<'_, AppState>, profile_id: String) {
    state.cookies.remove_profile(&profile_id);
}

// ── Dependencies & Updates ──────────────────────────────────────────────────
#[tauri::command]
fn get_cached_dependencies(state: State<'_, AppState>) -> Option<DependencyReport> {
    state.last_dep_report.lock().ok().and_then(|g| g.clone())
}

#[tauri::command]
async fn check_dependencies(
    app: AppHandle,
    state: State<'_, AppState>,
    force_remote: bool,
) -> Result<DependencyReport, String> {
    let rep = state
        .deps
        .check_all(&state.settings.get(), force_remote)
        .await;
    if let Ok(mut slot) = state.last_dep_report.lock() {
        *slot = Some(rep.clone());
    }
    let _ = app.emit("deps-updated", &rep);
    Ok(rep)
}

#[tauri::command]
async fn install_dependency(
    app: AppHandle,
    state: State<'_, AppState>,
    dep_id: String,
) -> Result<DependencyStatus, String> {
    state.logs.info(
        "deps",
        format!("Installing/updating {dep_id} (verified staging)…"),
        "",
        None,
    );
    let settings = state.settings.get();
    let status = match state.deps.install_or_update(&dep_id, &settings).await {
        Ok(st) => st,
        Err(err) => {
            state
                .logs
                .error("deps", format!("{dep_id} update failed"), &err, None);
            return Err(err);
        }
    };
    let rep = state.deps.check_all(&settings, false).await;
    if let Ok(mut slot) = state.last_dep_report.lock() {
        *slot = Some(rep.clone());
    }
    let _ = app.emit("deps-updated", &rep);
    let refreshed = rep
        .dependencies
        .iter()
        .find(|d| d.id == dep_id)
        .cloned()
        .unwrap_or(status);
    state.logs.info(
        "deps",
        format!(
            "{} updated to {} ({}): {}",
            refreshed.name,
            refreshed.version.as_deref().unwrap_or("verified"),
            refreshed.source,
            refreshed.status_text
        ),
        "",
        None,
    );
    Ok(refreshed)
}

#[tauri::command]
fn clear_caches() -> Result<u64, String> {
    let mut freed = 0u64;
    freed += clear_dir_contents(&get_artwork_cache_dir())?;
    freed += clear_dir_contents(&get_work_dir())?;
    freed += clear_dir_contents(&get_temp_downloads_dir())?;
    Ok(freed)
}

// ── Application Updater (GitHub Releases + Tauri 2 signed updater) ──────────
#[tauri::command]
async fn get_app_update_status(state: State<'_, AppState>) -> Result<AppUpdateStatus, String> {
    Ok(state.updater.get_status().await)
}

#[tauri::command]
async fn check_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateStatus, String> {
    if !state.updater.try_begin().await {
        return Ok(state.updater.get_status().await);
    }
    let emit_status = |s: &AppUpdateStatus| {
        let _ = app.emit("updater-status", s);
    };

    let checking = state
        .updater
        .set_state(|u| {
            u.state = AppUpdateState::Checking;
            u.error_message = None;
            u.progress_percent = 0.0;
        })
        .await;
    emit_status(&checking);

    let configured_key = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .unwrap_or(UPDATER_CONFIGURED_PUBKEY);
    if !is_pubkey_configured(configured_key) {
        let failed = state
            .updater
            .set_state(|u| {
                u.state = AppUpdateState::Failed;
                u.updater_configured = false;
                u.last_checked_at = Some(utc_now_iso());
                u.error_message = Some(
                    "Automatic signed updates are not configured in this build yet (missing publisher public key). Check GitHub Releases directly to download the latest installer."
                        .to_string(),
                );
            })
            .await;
        emit_status(&failed);
        state.updater.finish().await;
        return Ok(failed);
    }

    let result = match app.updater() {
        Ok(updater) => updater
            .check()
            .await
            .map_err(|e| format!("Update check failed: {e}")),
        Err(e) => Err(format!("Updater plugin unavailable: {e}")),
    };

    let final_status = match result {
        Ok(Some(update)) if is_valid_app_update(&update.version, APP_VERSION) => {
            state.logs.info(
                "updater",
                format!("Update available: v{}", update.version),
                "",
                None,
            );
            state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::UpdateAvailable;
                    u.current_version = APP_VERSION.to_string();
                    u.available_version = Some(update.version.clone());
                    u.release_notes = update.body.clone();
                    u.release_date = update.date.map(|d| d.to_string());
                    u.last_checked_at = Some(utc_now_iso());
                    u.error_message = None;
                })
                .await
        }
        Ok(Some(_)) | Ok(None) => {
            state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::NoUpdate;
                    u.current_version = APP_VERSION.to_string();
                    u.available_version = None;
                    u.release_notes = None;
                    u.release_date = None;
                    u.last_checked_at = Some(utc_now_iso());
                    u.error_message = None;
                })
                .await
        }
        Err(err) => {
            state
                .logs
                .warn("updater", "App update check failed", &err, None);
            state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::Failed;
                    u.available_version = None;
                    u.release_notes = None;
                    u.release_date = None;
                    u.last_checked_at = Some(utc_now_iso());
                    u.error_message = Some(err);
                })
                .await
        }
    };
    emit_status(&final_status);
    state.updater.finish().await;
    Ok(final_status)
}

#[tauri::command]
async fn cancel_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateStatus, String> {
    state.updater.request_cancel();
    let st = state
        .updater
        .set_state(|u| {
            if matches!(
                u.state,
                AppUpdateState::Downloading | AppUpdateState::Verifying
            ) {
                u.state = AppUpdateState::UpdateAvailable;
                u.downloaded_bytes = 0;
                u.progress_percent = 0.0;
                u.error_message = Some("Update cancelled before installation.".to_string());
            }
        })
        .await;
    let _ = app.emit("updater-status", &st);
    Ok(st)
}

#[tauri::command]
async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateStatus, String> {
    if !state.updater.try_begin().await {
        return Ok(state.updater.get_status().await);
    }
    let emit_status = |s: &AppUpdateStatus| {
        let _ = app.emit("updater-status", s);
    };

    let configured_key = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .unwrap_or(UPDATER_CONFIGURED_PUBKEY);
    if !is_pubkey_configured(configured_key) {
        let failed = state
            .updater
            .set_state(|u| {
                u.state = AppUpdateState::Failed;
                u.updater_configured = false;
                u.error_message = Some(
                    "Automatic signed updates are not configured in this build yet (missing publisher public key). Check GitHub Releases directly to download the latest installer."
                        .to_string(),
                );
            })
            .await;
        emit_status(&failed);
        state.updater.finish().await;
        return Ok(failed);
    }

    let updater = match app.updater() {
        Ok(u) => u,
        Err(e) => {
            let st = state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::Failed;
                    u.error_message = Some(format!("Updater plugin unavailable: {e}"));
                })
                .await;
            emit_status(&st);
            state.updater.finish().await;
            return Ok(st);
        }
    };

    let update_opt = match updater.check().await {
        Ok(opt) => opt,
        Err(e) => {
            let st = state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::Failed;
                    u.error_message = Some(format!("Could not fetch update metadata: {e}"));
                })
                .await;
            emit_status(&st);
            state.updater.finish().await;
            return Ok(st);
        }
    };

    let Some(update) = update_opt.filter(|u| is_valid_app_update(&u.version, APP_VERSION)) else {
        let st = state
            .updater
            .set_state(|u| {
                u.state = AppUpdateState::NoUpdate;
                u.current_version = APP_VERSION.to_string();
                u.available_version = None;
                u.release_notes = None;
                u.release_date = None;
                u.last_checked_at = Some(utc_now_iso());
                u.error_message = None;
            })
            .await;
        emit_status(&st);
        state.updater.finish().await;
        return Ok(st);
    };

    let dl_start = state
        .updater
        .set_state(|u| {
            u.state = AppUpdateState::Downloading;
            u.downloaded_bytes = 0;
            u.total_bytes = None;
            u.progress_percent = 0.0;
            u.error_message = None;
        })
        .await;
    emit_status(&dl_start);

    let app_prog = app.clone();
    let upd_state_prog = state.updater.clone();
    let last_emit = Arc::new(Mutex::new(std::time::Instant::now()));
    let mut downloaded = 0u64;
    let bytes_res = update
        .download(
            move |chunk_len, content_len| {
                downloaded += chunk_len as u64;
                let done = content_len.is_some_and(|t| t > 0 && downloaded >= t);
                let should_emit = if done {
                    true
                } else if let Ok(mut ts) = last_emit.lock() {
                    if ts.elapsed() >= std::time::Duration::from_millis(120) {
                        *ts = std::time::Instant::now();
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if should_emit {
                    if let Some(s) = upd_state_prog.try_update_progress(downloaded, content_len) {
                        let _ = app_prog.emit("updater-status", &s);
                    }
                }
            },
            || {},
        )
        .await;

    if state.updater.is_cancelled() {
        let st = state
            .updater
            .set_state(|u| {
                u.state = AppUpdateState::UpdateAvailable;
                u.downloaded_bytes = 0;
                u.progress_percent = 0.0;
                u.error_message = Some("Update cancelled before installation.".to_string());
            })
            .await;
        emit_status(&st);
        state.updater.finish().await;
        return Ok(st);
    }

    let bytes = match bytes_res {
        Ok(b) => b,
        Err(e) => {
            let st = state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::Failed;
                    u.error_message =
                        Some(format!("Update download or signature check failed: {e}"));
                })
                .await;
            emit_status(&st);
            state.updater.finish().await;
            return Ok(st);
        }
    };

    let verifying = state
        .updater
        .set_state(|u| {
            u.state = AppUpdateState::Verifying;
            u.progress_percent = 100.0;
        })
        .await;
    emit_status(&verifying);

    let installing = state
        .updater
        .set_state(|u| {
            u.state = AppUpdateState::Installing;
        })
        .await;
    emit_status(&installing);

    let final_st = match update.install(bytes) {
        Ok(()) => {
            state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::RestartRequired;
                    u.error_message = None;
                })
                .await
        }
        Err(e) => {
            state
                .updater
                .set_state(|u| {
                    u.state = AppUpdateState::Failed;
                    u.error_message = Some(format!("Update installation failed: {e}"));
                })
                .await
        }
    };
    emit_status(&final_st);
    state.updater.finish().await;
    Ok(final_st)
}

pub fn run() {
    init_tracing();

    let db = Database::open(None).expect("Failed to initialize SQLite database");
    let settings = SettingsManager::new(None);
    let logs = ActivityBus::new();
    logs.attach_db(db.clone());

    // Idempotent, non-destructive migration of legacy data
    let mig_report = db.migrate_legacy_spotifyt_if_needed(&settings, None);
    let initial_cfg = settings.get();
    logs.set_level(&initial_cfg.log_level);
    if mig_report.migrated {
        logs.info(
            "system",
            format!(
                "Migrated existing local data ({} sessions, {} jobs, {} approved sources).",
                mig_report.sessions_migrated,
                mig_report.jobs_migrated,
                mig_report.approved_sources_migrated
            ),
            "",
            None,
        );
    }

    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), None);
    let pipeline = PipelineService::new(db.clone(), deps.clone(), cookies.clone(), logs.clone());
    pipeline.sync_settings(&initial_cfg);
    if let Err(e) = pipeline.reconcile_on_startup() {
        logs.warn(
            "system",
            "Failed reconciling interrupted track queue on startup",
            e,
            None,
        );
    }
    let direct_dl = DirectDownloadService::new(db.clone(), deps.clone(), logs.clone());
    if let Err(e) = direct_dl.reconcile_on_startup() {
        logs.warn(
            "system",
            "Failed reconciling interrupted direct downloads on startup",
            e,
            None,
        );
    }
    let universal = UniversalService::new(db.clone(), deps.clone(), logs.clone());
    if let Err(e) = universal.reconcile_on_startup() {
        logs.warn(
            "system",
            "Failed reconciling interrupted universal jobs on startup",
            e,
            None,
        );
    }
    let social = crate::social::service::SocialService::new(
        db.clone(),
        deps.clone(),
        cookies.clone(),
        logs.clone(),
        pipeline.scheduler.clone(),
    );
    social.sync_settings(&initial_cfg);
    pipeline.attach_social_runner(social.runner());
    if let Err(e) = social.reconcile_on_startup() {
        logs.warn(
            "system",
            "Failed reconciling interrupted social jobs on startup",
            e,
            None,
        );
    }
    let updater = AppUpdaterState::new(is_pubkey_configured(UPDATER_CONFIGURED_PUBKEY));

    let state = AppState {
        db,
        settings,
        deps,
        cookies,
        logs: logs.clone(),
        pipeline: pipeline.clone(),
        direct_dl: direct_dl.clone(),
        universal: universal.clone(),
        social: social.clone(),
        updater,
        migration_report: Mutex::new(Some(mig_report)),
        last_dep_report: Mutex::new(None),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .setup(move |app| {
            let handle: AppHandle = app.handle().clone();
            // Wire updater configured flag from actual tauri.conf.json pubkey
            let pubkey_ok = app
                .config()
                .plugins
                .0
                .get("updater")
                .and_then(|v| v.get("pubkey"))
                .and_then(|v| v.as_str())
                .is_some_and(is_pubkey_configured);
            let h_upd = handle.clone();
            tauri::async_runtime::spawn(async move {
                let st = h_upd.state::<AppState>();
                st.updater
                    .set_state(|u| {
                        u.updater_configured = pubkey_ok;
                    })
                    .await;
            });

            let h_pipe = handle.clone();
            pipeline.set_emitter(Arc::new(move |event, payload| {
                let _ = h_pipe.emit(event, payload);
            }));

            let h_dir = handle.clone();
            direct_dl.set_emitter(Arc::new(move |event, payload| {
                let _ = h_dir.emit(event, payload);
            }));

            let h_uni = handle.clone();
            universal.set_emitter(Arc::new(move |event, payload| {
                let _ = h_uni.emit(event, payload);
            }));
            let h_soc = handle.clone();
            social.set_emitter(Arc::new(move |event, payload| {
                let _ = h_soc.emit(event, payload);
            }));
            let u_lim = universal.clone();
            let lim_cfg = initial_cfg.clone();
            tauri::async_runtime::spawn(async move {
                u_lim.sync_limits(&lim_cfg).await;
            });

            let h_sched = handle.clone();
            let p_sched = pipeline.clone();
            tauri::async_runtime::spawn(async move {
                let st = h_sched.state::<AppState>();
                p_sched.start(&st.settings.get());
            });

            let mut log_rx = logs.subscribe();
            let h_log = handle.clone();
            tauri::async_runtime::spawn(async move {
                while let Ok(ev) = log_rx.recv().await {
                    let _ = h_log.emit("log-event", &ev);
                }
            });

            let h_deps = handle.clone();
            tauri::async_runtime::spawn(async move {
                let st = h_deps.state::<AppState>();
                let cfg = st.settings.get();
                let local = st.deps.inspect_local_only(&cfg).await;
                if let Ok(mut slot) = st.last_dep_report.lock() {
                    *slot = Some(local.clone());
                }
                let _ = h_deps.emit("deps-updated", &local);
                if cfg.check_deps_on_startup {
                    let full = st.deps.check_all(&cfg, false).await;
                    if let Ok(mut slot) = st.last_dep_report.lock() {
                        *slot = Some(full.clone());
                    }
                    let _ = h_deps.emit("deps-updated", &full);
                }
            });

            logs.info(
                "system",
                format!("{APP_NAME} v{APP_VERSION} started ({COMPANY_NAME})."),
                "",
                None,
            );
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let st = window.state::<AppState>();
                let p = st.pipeline.clone();
                let d = st.direct_dl.clone();
                let u = st.universal.clone();
                tauri::async_runtime::block_on(async move {
                    d.pause_all().await;
                    u.pause_all().await;
                    p.shutdown().await;
                });
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            get_settings,
            save_settings,
            get_activity_summary,
            read_clipboard_text_explicit,
            read_clipboard_url_if_enabled,
            write_clipboard_text,
            preview_filename,
            classify_inputs,
            bulk_extract_from_path,
            bulk_extract_from_text,
            bulk_resolve_item_metadata,
            bulk_submit_import,
            bulk_list_imports,
            bulk_get_import,
            bulk_delete_imports,
            bulk_clear_imports,
            resolve_preview,
            queue_collection,
            pause_job,
            cancel_job,
            pause_all,
            cancel_all,
            retry_job,
            retry_jobs_bulk,
            retry_all_failed,
            remove_jobs,
            clear_jobs_by_status,
            delete_sessions,
            clear_history,
            delete_downloaded_file,
            resume_interrupted_queue,
            approve_candidate,
            list_sessions,
            get_session,
            list_recent_jobs,
            list_failed_jobs,
            list_logs,
            clear_logs,
            open_folder,
            open_external_url,
            get_sound_data_uri,
            direct_inspect_url,
            direct_enqueue,
            direct_list_downloads,
            direct_pause,
            direct_cancel,
            direct_retry,
            direct_remove_bulk,
            direct_clear_history,
            universal_inspect_url,
            universal_inspect_local_file,
            universal_scan_local_folder,
            universal_list_presets,
            universal_list_valid_outputs,
            universal_check_optional_engines,
            universal_enqueue_download,
            universal_enqueue_local_convert,
            universal_list_jobs,
            universal_pause,
            universal_cancel,
            universal_retry,
            universal_remove_bulk,
            universal_clear_history,
            social_detect_urls,
            social_resolve_text,
            social_enqueue_batch,
            social_list_jobs,
            social_list_batches,
            social_cancel_job,
            social_retry_job,
            social_remove_jobs,
            social_clear_history,
            social_clear_preview_cache,
            social_clear_sessions,
            list_library,
            scan_library,
            detect_library_duplicates,
            update_library_tags,
            rename_library_file,
            repair_library_entry,
            list_cookie_profiles,
            import_cookie_file,
            test_cookie_profile,
            remove_cookie_profile,
            get_cached_dependencies,
            check_dependencies,
            install_dependency,
            clear_caches,
            get_app_update_status,
            check_app_update,
            cancel_app_update,
            install_app_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Intense Media Downloader");
}
