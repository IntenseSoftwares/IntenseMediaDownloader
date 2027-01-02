//! Tauri 2 application state, IPC commands, event streaming, updater, direct/HLS downloader, and graceful shutdown.

pub mod activity;
pub mod art_gallery;
pub mod artwork;
pub mod browser_cookies;
pub mod bulk_import;
pub mod clipboard;
pub mod constants;
pub mod converter;
pub mod cookies;
pub mod db;
pub mod deps;
pub mod device_connect;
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
pub mod resource_profile;
pub mod scheduler;
pub mod settings;
pub mod single_instance;
pub mod social;
pub mod spotify;
pub mod tagger;
pub mod telemetry;
pub mod text;
pub mod tray;
pub mod universal_resolver;
pub mod universal_service;
pub mod updater;
pub mod url_parser;
pub mod windows_taskbar;
pub mod ytdlp;
pub mod ytm_aeri_resolver;
pub mod ytm_scraper;

use crate::artwork::ArtworkManager;
use crate::constants::{
    APP_NAME, APP_VERSION, COMPANY_NAME, DISTRIBUTION_CHANNEL, REPO_URL, WEBSITE_URL,
};
use crate::cookies::CookieManager;
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::direct_dl::DirectDownloadService;
use crate::enrichers::MetadataEnrichers;
use crate::ffmpeg::FFmpegTools;
use crate::library::MusicLibraryManager;
use crate::logging::{init_tracing, ActivityBus};
use crate::models::{
    utc_now_iso, ActivityJob, ActivitySummary, AppUpdateState, AppUpdateStatus, BulkExtractResult,
    BulkImportDetail, BulkImportItem, BulkImportRecord, BulkItemStatus, BulkQueueRequest,
    BulkQueueResult, CollectionMetadata, CookieProfile, DependencyReport, DependencyStatus,
    DirectAudioQueueResult, DirectDownloadJob, DirectInspectResult, DownloadMode, DuplicateGroup,
    LibraryEntry, LogEvent, MatchCandidate, MigrationReport, OptionalEngineStatus, ParsedInput,
    PreviewResult, SessionManifest, TagVerificationResult, TrackJob, TrackMetadata, TutorialState,
    UniversalJob,
};
use crate::naming::render_track_filename;
use crate::notifications::{
    builtin_sound_data_uri, import_custom_sound, load_custom_sound_data_uri,
    play_sound_blocking_preview, play_sound_non_blocking, prepare_unique_notification,
    restore_notification_defaults, NotifyEvent, QueueCompletionTracker,
};
use crate::paths::{
    clear_dir_contents, dir_size_bytes, get_app_data_dir, get_artwork_cache_dir, get_cache_dir,
    get_device_connect_dir, get_temp_downloads_dir, get_work_dir, open_containing_folder,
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
    pub device_connect: crate::device_connect::DeviceConnectService,
    pub queue_tracker: QueueCompletionTracker,
    pub updater: AppUpdaterState,
    pub transfer_meter: crate::telemetry::AppTransferMeter,
    pub windows_taskbar: crate::windows_taskbar::WindowsTaskbar,
    pub progress_batcher: crate::telemetry::ProgressBatcher,
    pub last_metrics: Mutex<crate::telemetry::SystemMetricsSnapshot>,
    pub dep_install_cancel: Arc<std::sync::atomic::AtomicBool>,
    pub art_gallery_cancel: Arc<std::sync::atomic::AtomicBool>,
    pub migration_report: Mutex<Option<MigrationReport>>,
    pub last_dep_report: Mutex<Option<DependencyReport>>,
    pub optional_engines_cache: Mutex<Option<(String, Vec<OptionalEngineStatus>)>>,
}

#[derive(serde::Serialize)]
pub struct AppInfo {
    pub app_name: &'static str,
    pub company_name: &'static str,
    pub version: &'static str,
    pub distribution_channel: &'static str,
    pub repo_url: &'static str,
    pub website_url: &'static str,
    pub data_dir: String,
    pub cache_size_bytes: u64,
    pub db_stats: serde_json::Value,
    pub migration_report: Option<MigrationReport>,
    pub incomplete_queue_count: usize,
}

#[tauri::command]
fn activity_list_page(
    state: State<'_, AppState>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Vec<TrackJob> {
    state
        .db
        .list_recent_jobs_page(limit.unwrap_or(100), offset.unwrap_or(0))
}

#[tauri::command]
fn get_system_metrics(state: State<'_, AppState>) -> crate::telemetry::SystemMetricsSnapshot {
    state
        .last_metrics
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn get_discovery_snapshots(
    state: State<'_, AppState>,
) -> Result<Vec<crate::telemetry::CollectionDiscoverySnapshot>, String> {
    Ok(state.pipeline.discovery_snapshots().await)
}

#[tauri::command]
fn app_exit_explicit(app: AppHandle) {
    crate::tray::mark_explicit_exit();
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.close();
    } else {
        app.exit(0);
    }
}

#[tauri::command]
async fn social_resolve_generic_page(
    state: State<'_, AppState>,
    url: String,
    paginate: Option<bool>,
) -> Result<crate::social::adapter::EnumerationPageResult, String> {
    let cfg = state.settings.get();
    state
        .social
        .resolve_generic_page(&url, paginate.unwrap_or(false), &cfg)
        .await
}

#[tauri::command]
async fn social_clear_x_session(state: State<'_, AppState>) -> Result<usize, String> {
    let mut cleared = 0usize;
    for prof in state.db.list_cookie_profiles() {
        if crate::cookies::profile_matches_social_platform(
            &prof,
            crate::social::SocialPlatform::X,
        ) {
            state.cookies.remove_profile(&prof.profile_id);
            cleared += 1;
        }
    }
    let cfg = state.settings.get();
    if cfg.active_x_cookie_profile_id.is_some() {
        let mut next = cfg;
        next.active_x_cookie_profile_id = None;
        let _ = state.settings.save(next);
    }
    Ok(cleared)
}

#[tauri::command]
fn social_open_x_login_window(_app: AppHandle) -> Result<(), String> {
    // Open X sign-in in the user's system default browser instead of an embedded WebView2 window
    // (X breaks/blocks embedded WebView2 windows with blank white rendering and redirect loops).
    open_external_url("https://x.com/i/flow/login".to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn social_enumerate_x_profile(
    state: State<'_, AppState>,
    url: String,
    mode: Option<String>,
    media_filter: Option<String>,
    include_replies: Option<bool>,
    include_quotes: Option<bool>,
    max_items: Option<usize>,
    resume_from_saved: Option<bool>,
    cursor_override: Option<String>,
) -> Result<crate::social::adapter::EnumerationPageResult, String> {
    let cfg = state.settings.get();
    state
        .social
        .enumerate_x_profile(
            &url,
            mode,
            media_filter,
            include_replies.unwrap_or(false),
            include_quotes.unwrap_or(true),
            max_items,
            resume_from_saved.unwrap_or(false),
            cursor_override,
            &cfg,
        )
        .await
}

#[tauri::command]
async fn social_cancel_x_discovery(state: State<'_, AppState>, handle: String) -> Result<bool, String> {
    Ok(state.social.cancel_x_discovery(&handle).await)
}

#[tauri::command]
fn cancel_dependency_install(state: State<'_, AppState>) {
    state
        .dep_install_cancel
        .store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
async fn install_recommended_dependencies(
    app: AppHandle,
    state: State<'_, AppState>,
    dep_ids: Vec<String>,
) -> Result<DependencyReport, String> {
    use std::sync::atomic::Ordering;
    state.dep_install_cancel.store(false, Ordering::SeqCst);
    let settings = state.settings.get();
    let total = dep_ids.len().max(1);
    let mut errors: Vec<String> = Vec::new();

    for (idx, dep_id) in dep_ids.iter().enumerate() {
        if state.dep_install_cancel.load(Ordering::SeqCst) {
            let _ = app.emit(
                "dep-install-progress",
                serde_json::json!({
                    "dep_id": dep_id,
                    "phase": "cancelled",
                    "index": idx,
                    "total": total,
                    "message": "Cancelled by user."
                }),
            );
            break;
        }
        let _ = app.emit(
            "dep-install-progress",
            serde_json::json!({
                "dep_id": dep_id,
                "phase": "downloading",
                "index": idx,
                "total": total,
                "message": format!("Installing/updating {dep_id}…")
            }),
        );
        match state.deps.install_or_update(dep_id, &settings).await {
            Ok(st) => {
                let _ = app.emit(
                    "dep-install-progress",
                    serde_json::json!({
                        "dep_id": dep_id,
                        "phase": "ready",
                        "index": idx + 1,
                        "total": total,
                        "version": st.version,
                        "message": format!("{} ready", st.name)
                    }),
                );
            }
            Err(err) => {
                errors.push(format!("{dep_id}: {err}"));
                let _ = app.emit(
                    "dep-install-progress",
                    serde_json::json!({
                        "dep_id": dep_id,
                        "phase": "failed",
                        "index": idx + 1,
                        "total": total,
                        "message": err
                    }),
                );
            }
        }
    }

    let rep = state.deps.check_all(&settings, false).await;
    if let Ok(mut slot) = state.last_dep_report.lock() {
        *slot = Some(rep.clone());
    }
    let _ = app.emit("deps-updated", &rep);
    if !errors.is_empty() && errors.len() == dep_ids.len() {
        return Err(errors.join(" | "));
    }
    Ok(rep)
}

#[tauri::command]
fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        app_name: APP_NAME,
        company_name: COMPANY_NAME,
        version: APP_VERSION,
        distribution_channel: DISTRIBUTION_CHANNEL,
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
async fn save_settings(
    state: State<'_, AppState>,
    next: AppSettings,
) -> Result<AppSettings, String> {
    let saved = state.settings.save(next)?;
    state.pipeline.sync_settings(&saved);
    state.social.sync_settings(&saved);
    state.universal.sync_limits(&saved).await;
    let _ = state
        .device_connect
        .set_device_name(&saved.device_connect_name);
    state.logs.set_level(&saved.log_level);
    state.logs.info("settings", "Settings saved.", "", None);
    Ok(saved)
}

#[tauri::command]
fn get_activity_summary(state: State<'_, AppState>) -> ActivitySummary {
    crate::activity::compute_unified_summary(&state.db, &state.pipeline, &state.social)
}

// ── Unified Activity Manager (all providers, single normalized projection) ──
#[tauri::command]
fn activity_list(state: State<'_, AppState>, limit: Option<usize>) -> Vec<ActivityJob> {
    crate::activity::list_all(&state.db, &state.social, limit.unwrap_or(1000))
}

#[tauri::command]
fn activity_list_failed(state: State<'_, AppState>, limit: Option<usize>) -> Vec<ActivityJob> {
    crate::activity::list_failed(&state.db, &state.social, limit.unwrap_or(500))
}

#[tauri::command]
fn activity_list_history(state: State<'_, AppState>, limit: Option<usize>) -> Vec<ActivityJob> {
    crate::activity::list_history(&state.db, &state.social, limit.unwrap_or(1000))
}

#[tauri::command]
fn activity_get_details(state: State<'_, AppState>, id: String) -> Option<ActivityJob> {
    crate::activity::get_details(&state.db, &state.social, &id)
}

#[tauri::command]
async fn activity_pause(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::activity::pause(&state.pipeline, &state.direct_dl, &state.universal, &id).await
}

#[tauri::command]
async fn activity_resume(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::activity::retry_or_resume(
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
        state.settings.get(),
        &id,
    )
    .await
}

#[tauri::command]
async fn activity_cancel(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::activity::cancel(
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
        &id,
    )
    .await
}

#[tauri::command]
async fn activity_retry(state: State<'_, AppState>, id: String) -> Result<(), String> {
    crate::activity::retry_or_resume(
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
        state.settings.get(),
        &id,
    )
    .await
}

#[tauri::command]
async fn activity_retry_bulk(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<usize, String> {
    let settings = state.settings.get();
    let mut retried = 0usize;
    for id in ids {
        if crate::activity::retry_or_resume(
            &state.pipeline,
            &state.direct_dl,
            &state.universal,
            &state.social,
            settings.clone(),
            &id,
        )
        .await
        .is_ok()
        {
            retried += 1;
        }
    }
    Ok(retried)
}

#[tauri::command]
async fn activity_retry_all_failed(state: State<'_, AppState>) -> Result<usize, String> {
    let settings = state.settings.get();
    let ids: Vec<String> = crate::activity::list_failed(&state.db, &state.social, 1000)
        .into_iter()
        .filter(|j| j.can_retry)
        .map(|j| j.id)
        .collect();
    let mut retried = 0usize;
    for id in ids {
        if crate::activity::retry_or_resume(
            &state.pipeline,
            &state.direct_dl,
            &state.universal,
            &state.social,
            settings.clone(),
            &id,
        )
        .await
        .is_ok()
        {
            retried += 1;
        }
    }
    Ok(retried)
}

#[tauri::command]
async fn activity_remove(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    let n = crate::activity::remove_bulk(
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
        vec![id],
    )
    .await?;
    Ok(n > 0)
}

#[tauri::command]
async fn activity_remove_bulk(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<usize, String> {
    crate::activity::remove_bulk(
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
        ids,
    )
    .await
}

#[tauri::command]
async fn activity_clear_by_status(
    state: State<'_, AppState>,
    statuses: Vec<String>,
) -> Result<usize, String> {
    crate::activity::clear_by_status(
        &state.db,
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
        statuses,
    )
    .await
}

#[tauri::command]
async fn activity_clear_history(state: State<'_, AppState>) -> Result<usize, String> {
    crate::activity::clear_history(
        &state.pipeline,
        &state.direct_dl,
        &state.universal,
        &state.social,
    )
    .await
}

#[tauri::command]
async fn activity_pause_all(state: State<'_, AppState>) -> Result<(), String> {
    state.pipeline.pause_all().await;
    state.direct_dl.pause_all().await;
    state.universal.pause_all().await;
    Ok(())
}

#[tauri::command]
async fn activity_cancel_all(state: State<'_, AppState>) -> Result<(), String> {
    state.pipeline.cancel_all().await;
    let active_direct: Vec<String> = state
        .db
        .list_direct_downloads(500)
        .into_iter()
        .filter(|d| {
            matches!(
                d.status,
                crate::models::DirectDownloadStatus::Pending
                    | crate::models::DirectDownloadStatus::Inspecting
                    | crate::models::DirectDownloadStatus::Downloading
            )
        })
        .map(|d| d.id)
        .collect();
    for id in active_direct {
        state.direct_dl.pause_or_cancel(&id, false).await;
    }
    let active_uni: Vec<String> = state
        .db
        .list_universal_jobs(500)
        .into_iter()
        .filter(|u| {
            matches!(
                u.status,
                crate::models::UniversalJobStatus::Pending
                    | crate::models::UniversalJobStatus::InspectingUrl
                    | crate::models::UniversalJobStatus::ResolvingResource
                    | crate::models::UniversalJobStatus::Downloading
                    | crate::models::UniversalJobStatus::DownloadCompleted
                    | crate::models::UniversalJobStatus::PreparingConversion
                    | crate::models::UniversalJobStatus::Converting
                    | crate::models::UniversalJobStatus::VerifyingOutput
            )
        })
        .map(|u| u.id)
        .collect();
    for id in active_uni {
        state.universal.pause_or_cancel(&id, false).await;
    }
    Ok(())
}

#[tauri::command]
async fn activity_delete_file(state: State<'_, AppState>, id: String) -> Result<bool, String> {
    crate::activity::delete_disk_file(&state.db, &state.pipeline, &state.social, &id).await
}

// ── Guided Tutorial State Persistence ───────────────────────────────────────
#[tauri::command]
fn get_tutorial_state(state: State<'_, AppState>) -> TutorialState {
    state.db.get_tutorial_state()
}

#[tauri::command]
fn save_tutorial_state(
    state: State<'_, AppState>,
    next: TutorialState,
) -> Result<TutorialState, String> {
    state.db.save_tutorial_state(&next)
}

#[tauri::command]
fn reset_tutorial_state(
    state: State<'_, AppState>,
    reset_first_run: Option<bool>,
) -> Result<TutorialState, String> {
    state
        .db
        .reset_tutorial_state(reset_first_run.unwrap_or(false))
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
    mut item: BulkImportItem,
    mode: DownloadMode,
) -> Result<BulkImportItem, String> {
    let settings = state.settings.get();
    match item.route.as_str() {
        "social" => {
            let batch = state
                .social
                .resolve_text(&item.original_url, &settings, false, true)
                .await;
            if let Some(prev) = batch.previews.into_iter().next() {
                item.title = prev
                    .caption
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.lines().next().unwrap_or(s).chars().take(80).collect())
                    .or_else(|| {
                        Some(format!(
                            "{} {}",
                            prev.platform.display_name(),
                            prev.content_type.display_name()
                        ))
                    });
                item.artist = prev.username.or(prev.author_name);
                item.artwork_url = prev.thumbnail_url;
                item.display_type = format!(
                    "{} {}",
                    prev.platform.display_name(),
                    prev.content_type.display_name()
                );
                if prev.error_kind.requires_auth() {
                    item.status = BulkItemStatus::NeedsAuthorization;
                    item.error_message = prev
                        .error_message
                        .or_else(|| Some("Login required for this private post.".into()));
                } else if let Some(err) = prev.error_message {
                    item.error_message = Some(err);
                } else if !prev.assets.is_empty() {
                    item.error_message = None;
                }
            } else {
                item.error_message = Some("Could not resolve social media metadata.".into());
            }
            Ok(item)
        }
        "m3u8" => {
            match state.direct_dl.inspect(&item.original_url).await {
                Ok(info) => {
                    item.title = Some(info.filename);
                    item.duration_seconds = info.total_duration_seconds;
                    item.display_type = if info.kind == "hls_master" {
                        format!("HLS ({} quality)", info.variants.len())
                    } else if info.is_live {
                        "HLS Live Stream".into()
                    } else {
                        "HLS / M3U8 Stream".into()
                    };
                    item.error_message = info.error;
                }
                Err(e) => {
                    item.error_message = Some(e);
                }
            }
            Ok(item)
        }
        "universal" | "universal_inspect" => {
            let tools = state.deps.resolve_all_paths(&settings);
            match crate::universal_resolver::inspect_universal_url(
                &item.original_url,
                &tools,
                settings.network_timeout_seconds,
                settings.universal_allow_local_network,
            )
            .await
            {
                Ok(info) => {
                    item.title = Some(info.filename.clone());
                    if info.kind == "webpage" {
                        let count = info.resources.len();
                        item.display_type = if count > 0 {
                            format!("Webpage ({count} resource(s))")
                        } else {
                            "Webpage (No direct file)".into()
                        };
                        if count == 0 {
                            item.error_message = Some(
                                "Webpage inspected — no direct downloadable media/file resources found."
                                    .into(),
                            );
                        } else {
                            item.error_message = None;
                        }
                    } else if info.kind == "encrypted_unsupported" {
                        item.error_message = info.error.or_else(|| {
                            Some("Protected/encrypted stream is not supported.".into())
                        });
                    } else {
                        if let Some(ref d) = info.detected {
                            item.display_type =
                                format!("Direct File ({})", d.format.to_uppercase());
                        }
                        item.error_message = None;
                    }
                }
                Err(e) => {
                    item.error_message = Some(e);
                }
            }
            Ok(item)
        }
        _ => Ok(state
            .pipeline
            .resolve_bulk_item_metadata(item, mode, &settings)
            .await),
    }
}

#[tauri::command]
async fn bulk_submit_import(
    state: State<'_, AppState>,
    request: BulkQueueRequest,
) -> Result<BulkQueueResult, String> {
    let settings = state.settings.get();
    let has_other_routes = request
        .items
        .iter()
        .any(|i| !i.route.is_empty() && i.route != "music_video" && i.route != "unsupported");
    if !has_other_routes {
        return state.pipeline.submit_bulk_import(request, settings).await;
    }

    let import_id = request
        .import_id
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| crate::models::new_id("imp"));

    let mut mv_items = Vec::new();
    let mut other_items = Vec::new();
    for item in request.items {
        if item.route.is_empty() || item.route == "music_video" {
            mv_items.push(item);
        } else {
            other_items.push(item);
        }
    }

    let mut queued_items = 0usize;
    let mut queued_jobs = 0usize;
    let mut failed_items = 0usize;
    let mut skipped_duplicates = 0usize;
    let mut skipped_active = 0usize;
    let mut batch_session_id = None;
    let mut collection_session_ids = Vec::new();
    let mut warnings = Vec::new();
    let mut all_final_items = Vec::new();

    if !mv_items.is_empty() {
        let mv_req = BulkQueueRequest {
            import_id: Some(import_id.clone()),
            source_type: request.source_type.clone(),
            source_label: request.source_label.clone(),
            chat_title: request.chat_title.clone(),
            media_mode: request.media_mode,
            duplicate_mode: request.duplicate_mode,
            items: mv_items,
        };
        let mv_res = state
            .pipeline
            .submit_bulk_import(mv_req, settings.clone())
            .await?;
        queued_items += mv_res.queued_items;
        queued_jobs += mv_res.queued_jobs;
        failed_items += mv_res.failed_items;
        skipped_duplicates += mv_res.skipped_duplicates;
        skipped_active += mv_res.skipped_active;
        batch_session_id = mv_res.batch_session_id;
        collection_session_ids.extend(mv_res.collection_session_ids);
        warnings.extend(mv_res.warnings);
        all_final_items.extend(mv_res.items);
    }

    for mut item in other_items {
        if !item.selected {
            all_final_items.push(item);
            continue;
        }
        match item.route.as_str() {
            "social" => {
                let res = state
                    .social
                    .resolve_text(&item.original_url, &settings, false, true)
                    .await;
                let Some(prev) = res.previews.into_iter().next() else {
                    item.status = BulkItemStatus::Failed;
                    item.error_message =
                        Some("Could not resolve social media post from URL.".into());
                    failed_items += 1;
                    all_final_items.push(item);
                    continue;
                };
                if prev.error_kind.requires_auth() {
                    item.status = BulkItemStatus::NeedsAuthorization;
                    item.error_message = prev
                        .error_message
                        .or_else(|| Some("Login required — review in Social Media.".into()));
                    warnings.push(format!(
                        "'{}' requires authorization in Social Media.",
                        item.original_url
                    ));
                    all_final_items.push(item);
                    continue;
                }
                let specs: Vec<crate::social::SocialItemDownloadSpec> = prev
                    .assets
                    .iter()
                    .filter(|a| a.downloadable && !a.is_poster_only)
                    .map(|a| {
                        let first_var = a.variants.first();
                        crate::social::SocialItemDownloadSpec {
                            post_permalink: prev.permalink.clone(),
                            platform: prev.platform,
                            post_id: prev.post_id.clone(),
                            author_name: prev.author_name.clone(),
                            username: prev.username.clone(),
                            caption: prev.caption.clone(),
                            published_at: prev.published_at.clone(),
                            asset_index: a.index,
                            asset_id: a.asset_id.clone(),
                            media_type: a.media_type.clone(),
                            original_format: a.original_format.clone(),
                            filename_hint: a.filename_hint.clone(),
                            variant_id: first_var.map(|v| v.variant_id.clone()),
                            target_format: "original".to_string(),
                            conversion_options: None,
                            ephemeral_url: a
                                .media_url
                                .clone()
                                .or_else(|| first_var.and_then(|v| v.url.clone())),
                            is_ytdlp_source: first_var.is_some_and(|v| v.is_ytdlp_format),
                            ytdlp_format_id: first_var.and_then(|v| v.ytdlp_format_id.clone()),
                        }
                    })
                    .collect();
                if specs.is_empty() {
                    item.status = BulkItemStatus::Failed;
                    item.error_message = prev.error_message.or_else(|| {
                        Some("No publicly downloadable media found for this post.".into())
                    });
                    failed_items += 1;
                } else {
                    let sreq = crate::social::SocialBatchRequest {
                        items: specs,
                        strategy: crate::social::SocialOutputStrategy::Separate,
                        retain_individual_files: true,
                        destination_dir: None,
                        folder_template: None,
                        conflict_policy: None,
                        save_metadata_sidecar: None,
                        package_name: None,
                        allow_reencode_combine: false,
                        use_authenticated_session: false,
                    };
                    match state.social.enqueue_batch(sreq, settings.clone()).await {
                        Ok(enq) => {
                            if let Some(first_j) = enq.jobs.first() {
                                item.job_id = Some(first_j.job_id.clone());
                                item.session_id = Some(first_j.session_id.clone());
                            }
                            item.status = BulkItemStatus::Queued;
                            item.error_message = None;
                            queued_items += 1;
                            queued_jobs += enq.jobs.len();
                            skipped_duplicates += enq.skipped_duplicates;
                            warnings.extend(enq.warnings);
                        }
                        Err(e) => {
                            item.status = BulkItemStatus::Failed;
                            item.error_message = Some(e);
                            failed_items += 1;
                        }
                    }
                }
            }
            "m3u8" => {
                match state
                    .direct_dl
                    .enqueue(
                        item.original_url.clone(),
                        settings.output_dir.clone(),
                        None,
                        None,
                        settings.clone(),
                    )
                    .await
                {
                    Ok(dj) => {
                        item.title = Some(dj.filename);
                        item.job_id = Some(dj.id);
                        item.status = BulkItemStatus::Queued;
                        item.error_message = None;
                        queued_items += 1;
                        queued_jobs += 1;
                    }
                    Err(e) => {
                        item.status = BulkItemStatus::Failed;
                        item.error_message = Some(e);
                        failed_items += 1;
                    }
                }
            }
            "universal" | "universal_inspect" => {
                if item.route == "universal_inspect" {
                    let tools = state.deps.resolve_all_paths(&settings);
                    match crate::universal_resolver::inspect_universal_url(
                        &item.original_url,
                        &tools,
                        settings.network_timeout_seconds,
                        settings.universal_allow_local_network,
                    )
                    .await
                    {
                        Ok(info) if info.kind == "webpage" => {
                            item.title = Some(info.filename);
                            item.status = BulkItemStatus::Failed;
                            item.error_message = Some(format!(
                                "Webpage detected ({} resource(s)). Open in Universal Downloader to pick specific files.",
                                info.resources.len()
                            ));
                            failed_items += 1;
                            all_final_items.push(item);
                            continue;
                        }
                        Ok(info) if info.kind == "encrypted_unsupported" => {
                            item.status = BulkItemStatus::Failed;
                            item.error_message = info.error.or_else(|| {
                                Some("Protected/encrypted stream is not supported.".into())
                            });
                            failed_items += 1;
                            all_final_items.push(item);
                            continue;
                        }
                        Err(e) => {
                            item.status = BulkItemStatus::Failed;
                            item.error_message = Some(e);
                            failed_items += 1;
                            all_final_items.push(item);
                            continue;
                        }
                        Ok(_) => {}
                    }
                }
                let ureq = UniversalDownloadRequest {
                    url: item.original_url.clone(),
                    destination_dir: None,
                    filename_override: None,
                    target_format: None,
                    convert_after_download: false,
                    keep_original: None,
                    delete_temp_on_success: None,
                    conflict_policy: None,
                    variant_index: None,
                    conversion_options: None,
                };
                match state
                    .universal
                    .enqueue_download(ureq, settings.clone())
                    .await
                {
                    Ok(uj) => {
                        item.title = Some(uj.filename);
                        item.job_id = Some(uj.id);
                        item.status = BulkItemStatus::Queued;
                        item.error_message = None;
                        queued_items += 1;
                        queued_jobs += 1;
                    }
                    Err(e) => {
                        item.status = BulkItemStatus::Failed;
                        item.error_message = Some(e);
                        failed_items += 1;
                    }
                }
            }
            _ => {
                item.status = BulkItemStatus::Unsupported;
                failed_items += 1;
            }
        }
        all_final_items.push(item);
    }

    all_final_items.sort_by_key(|i| i.item_order);
    let now = utc_now_iso();
    let total_found = all_final_items.len();
    let supported_count = all_final_items
        .iter()
        .filter(|i| i.status != BulkItemStatus::Unsupported)
        .count();
    let unsupported_count = total_found.saturating_sub(supported_count);
    let duplicate_count = all_final_items
        .iter()
        .filter(|i| {
            i.status == BulkItemStatus::Duplicate
                || (i.status == BulkItemStatus::Skipped && i.duplicate_reason.is_some())
        })
        .count();
    let record = BulkImportRecord {
        import_id: import_id.clone(),
        source_type: request.source_type,
        source_label: request.source_label,
        chat_title: request.chat_title,
        media_mode: request.media_mode,
        total_found,
        supported_count,
        unsupported_count,
        duplicate_count,
        accepted_count: queued_items,
        skipped_count: skipped_duplicates + skipped_active,
        completed_count: 0,
        failed_count: failed_items,
        active_count: queued_jobs,
        review_count: all_final_items
            .iter()
            .filter(|i| i.status == BulkItemStatus::NeedsAuthorization)
            .count(),
        created_at: now.clone(),
        updated_at: now,
    };
    let _ = state.db.save_bulk_import_batch(&record, &all_final_items);

    Ok(BulkQueueResult {
        import_record: record,
        batch_session_id,
        collection_session_ids,
        queued_items,
        queued_jobs,
        skipped_duplicates,
        skipped_active,
        failed_items,
        items: all_final_items,
        warnings,
    })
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
async fn queue_direct_audio(
    state: State<'_, AppState>,
    raw_inputs: Vec<String>,
) -> Result<DirectAudioQueueResult, String> {
    let settings = state.settings.get();
    state
        .pipeline
        .queue_direct_audio(raw_inputs, settings)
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
async fn approve_exact_source_audio(
    state: State<'_, AppState>,
    job_id: String,
) -> Result<TrackJob, String> {
    state
        .pipeline
        .apply_exact_source_audio_decision(&job_id, state.settings.get())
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

#[tauri::command]
async fn play_notification_sound(
    choice: String,
    custom_path: Option<String>,
    volume_percent: u8,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        play_sound_blocking_preview(&choice, custom_path.as_deref(), volume_percent)
    })
    .await
    .map_err(|e| format!("Audio preview task failed: {e}"))?
}

#[tauri::command]
fn import_custom_sound_file(path: String) -> Result<String, String> {
    import_custom_sound(&path)
}

#[tauri::command]
fn restore_notification_defaults_cmd(state: State<'_, AppState>) -> Result<AppSettings, String> {
    let mut next = state.settings.get();
    restore_notification_defaults(&mut next);
    let saved = state.settings.save(next)?;
    state.logs.info(
        "notify",
        "Notification and sound settings restored to defaults.",
        "",
        None,
    );
    Ok(saved)
}

fn dispatch_notify_event(
    app: &AppHandle,
    settings: &SettingsManager,
    logs: &ActivityBus,
    mut ev: NotifyEvent,
) {
    let cfg = settings.get();
    // Respect quiet hours for non-urgent completion/update notifications.
    if cfg.notify_quiet_hours_enabled && !matches!(ev.kind.as_str(), "failure" | "attention") {
        let now_local = chrono::Local::now();
        let mins = (chrono::Timelike::hour(&now_local) * 60
            + chrono::Timelike::minute(&now_local)) as u16;
        if crate::telemetry::is_within_quiet_hours(
            &cfg.notify_quiet_start,
            &cfg.notify_quiet_end,
            mins,
        ) {
            return;
        }
    }
    ev.title = crate::telemetry::redact_notification_text(&ev.title);
    ev.body = crate::telemetry::redact_notification_text(&ev.body);
    ev.sound_played_natively = play_sound_non_blocking(&cfg, &ev.kind, Some(logs));
    let _ = app.emit("notify-event", &ev);
}

fn emit_tool_update_notifications(
    app: &AppHandle,
    db: &Database,
    settings: &SettingsManager,
    logs: &ActivityBus,
    report: &DependencyReport,
) {
    let updatable: Vec<String> = report
        .dependencies
        .iter()
        .filter(|d| d.working && d.update_available)
        .map(|d| {
            format!(
                "{} ({})",
                d.name,
                d.latest_version.as_deref().unwrap_or("new")
            )
        })
        .collect();
    if updatable.is_empty() {
        return;
    }
    let key_sig = report
        .dependencies
        .iter()
        .filter(|d| d.working && d.update_available)
        .map(|d| format!("{}:{}", d.id, d.latest_version.as_deref().unwrap_or("new")))
        .collect::<Vec<_>>()
        .join(",");
    if let Some(ev) = prepare_unique_notification(
        db,
        format!("tool_update:{key_sig}"),
        "tool_update",
        "External tools update available",
        format!("Updates ready: {}", updatable.join(", ")),
        None,
        Some("deps".to_string()),
    ) {
        dispatch_notify_event(app, settings, logs, ev);
    }
}

// ── Device Connect (Local-Network Pairing & Queue Transfer) ─────────────────
#[tauri::command]
fn dc_get_status(
    state: State<'_, AppState>,
) -> crate::device_connect::protocol::DeviceConnectStatus {
    state.device_connect.status()
}

#[tauri::command]
async fn dc_enable(
    state: State<'_, AppState>,
    device_name: String,
    pin: Option<String>,
    port: Option<u16>,
) -> Result<crate::device_connect::protocol::DeviceConnectStatus, String> {
    let clean_name = state.device_connect.set_device_name(&device_name)?;
    if let Some(raw_pin) = pin.filter(|p| !p.trim().is_empty()) {
        state.device_connect.set_pin(&raw_pin)?;
    }
    let mut cfg = state.settings.get();
    let target_port = port.unwrap_or(cfg.device_connect_port);
    let bound_port = state.device_connect.start(target_port, true).await?;
    cfg.device_connect_enabled = true;
    cfg.device_connect_name = clean_name;
    cfg.device_connect_port = bound_port;
    let _ = state.settings.save(cfg);
    Ok(state.device_connect.status())
}

#[tauri::command]
fn dc_disable(
    state: State<'_, AppState>,
) -> Result<crate::device_connect::protocol::DeviceConnectStatus, String> {
    state.device_connect.stop();
    let mut cfg = state.settings.get();
    cfg.device_connect_enabled = false;
    let _ = state.settings.save(cfg);
    Ok(state.device_connect.status())
}

#[tauri::command]
fn dc_update_name(
    state: State<'_, AppState>,
    name: String,
) -> Result<crate::device_connect::protocol::DeviceConnectStatus, String> {
    let clean = state.device_connect.set_device_name(&name)?;
    let mut cfg = state.settings.get();
    cfg.device_connect_name = clean;
    let _ = state.settings.save(cfg);
    Ok(state.device_connect.status())
}

#[tauri::command]
fn dc_change_pin(
    state: State<'_, AppState>,
    new_pin: String,
) -> Result<crate::device_connect::protocol::DeviceConnectStatus, String> {
    state.device_connect.set_pin(&new_pin)?;
    Ok(state.device_connect.status())
}

#[tauri::command]
fn dc_set_auto_accept_pairing(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<crate::device_connect::protocol::DeviceConnectStatus, String> {
    state.device_connect.set_auto_accept_pairing(enabled);
    let mut cfg = state.settings.get();
    cfg.device_connect_auto_accept_pairing = enabled;
    state.settings.save(cfg)?;
    Ok(state.device_connect.status())
}

#[tauri::command]
fn dc_set_device_auto_accept_downloads(
    state: State<'_, AppState>,
    device_id: String,
    enabled: bool,
) -> Result<crate::device_connect::protocol::DeviceConnectStatus, String> {
    state
        .device_connect
        .set_device_auto_accept_downloads(&device_id, enabled)?;
    Ok(state.device_connect.status())
}

#[tauri::command]
async fn dc_pair_device(
    state: State<'_, AppState>,
    device_id: String,
    pin: String,
    host: Option<String>,
    port: Option<u16>,
) -> Result<crate::device_connect::protocol::PairedDeviceView, String> {
    state
        .device_connect
        .pair_with_device(&device_id, &pin, host, port)
        .await
}

#[tauri::command]
fn dc_respond_pairing(
    state: State<'_, AppState>,
    request_id: String,
    accept: bool,
) -> Result<(), String> {
    state.device_connect.respond_to_pairing(&request_id, accept)
}

#[tauri::command]
fn dc_remove_device(state: State<'_, AppState>, device_id: String) -> Result<bool, String> {
    state.device_connect.remove_paired_device(&device_id)
}

#[tauri::command]
async fn dc_ping_device(state: State<'_, AppState>, device_id: String) -> Result<bool, String> {
    state.device_connect.ping_paired_device(&device_id).await
}

#[tauri::command]
async fn dc_send_queue(
    state: State<'_, AppState>,
    device_id: String,
    items: Vec<crate::device_connect::protocol::TransferQueueItem>,
    transfer_id: Option<String>,
) -> Result<crate::device_connect::protocol::TransferRecord, String> {
    state
        .device_connect
        .send_queue(&device_id, items, transfer_id)
        .await
}

async fn process_incoming_transfer_acceptance(
    handle: &tauri::AppHandle,
    transfer_id: &str,
) -> Result<crate::device_connect::protocol::TransferRecord, String> {
    use crate::device_connect::protocol::TransferStatus;

    let state = handle.state::<AppState>();
    let transfer = state
        .device_connect
        .get_incoming_transfer(transfer_id)
        .ok_or_else(|| "Incoming transfer not found.".to_string())?;
    if transfer.status != TransferStatus::AwaitingApproval
        && transfer.status != TransferStatus::Received
    {
        return Ok(transfer);
    }
    if !state.device_connect.claim_incoming_transfer(transfer_id) {
        return Ok(transfer);
    }

    let result = async {
        let settings = state.settings.get();
        let mut routes_seen = Vec::new();
        let mut total_queued = 0usize;
        let mut total_failed = 0usize;
        let mut mv_items = Vec::new();
        let mut other_urls: Vec<(crate::device_connect::protocol::TransferQueueItem, String)> =
            Vec::new();

        // ALWAYS re-classify each URL locally using IMD's own parser; ignore client_category_hint.
        for (idx, item) in transfer.items.iter().enumerate() {
            if crate::device_connect::validation::validate_transfer_url(&item.url).is_err() {
                total_failed += 1;
                continue;
            }
            let mode = if item.mode.eq_ignore_ascii_case("video") {
                DownloadMode::Video
            } else {
                DownloadMode::Audio
            };
            let history = state.db.build_bulk_history_index(mode);
            let Ok(extracted) = crate::bulk_import::extract_from_text(
                &item.url,
                mode,
                &format!("Device Connect ({})", transfer.peer_device_name),
                &history,
            ) else {
                total_failed += 1;
                continue;
            };
            let Some(mut bitem) = extracted.items.into_iter().next() else {
                total_failed += 1;
                continue;
            };
            bitem.item_order = idx;
            bitem.selected = true;
            let route_label = if bitem.route.is_empty() {
                "music_video".to_string()
            } else {
                bitem.route.clone()
            };
            if !routes_seen.contains(&route_label) {
                routes_seen.push(route_label.clone());
            }
            if route_label == "music_video" {
                mv_items.push(bitem);
            } else {
                other_urls.push((item.clone(), route_label));
            }
        }

        if !mv_items.is_empty() {
            let mv_mode = if transfer
                .items
                .iter()
                .any(|i| i.mode.eq_ignore_ascii_case("video"))
                && !transfer
                    .items
                    .iter()
                    .any(|i| i.mode.eq_ignore_ascii_case("audio"))
            {
                DownloadMode::Video
            } else {
                DownloadMode::Audio
            };
            let req = BulkQueueRequest {
                import_id: None,
                source_type: "device_connect".to_string(),
                source_label: format!("Device Connect ({})", transfer.peer_device_name),
                chat_title: Some(transfer.peer_device_name.clone()),
                media_mode: mv_mode,
                duplicate_mode: crate::models::BulkDuplicateMode::IncludeDuplicates,
                items: mv_items,
            };
            match state
                .pipeline
                .submit_bulk_import(req, settings.clone())
                .await
            {
                Ok(res) => {
                    total_queued += res.queued_jobs;
                    total_failed += res.failed_items;
                }
                Err(_) => total_failed += 1,
            }
        }

        for (item, route) in other_urls {
            let safe_dest = item
                .destination_hint
                .as_deref()
                .and_then(|rel| {
                    crate::device_connect::validation::sanitize_destination_hint(Some(rel))
                        .ok()
                        .flatten()
                })
                .map(|rel| {
                    Path::new(&settings.output_dir)
                        .join(rel)
                        .to_string_lossy()
                        .to_string()
                });
            match route.as_str() {
                "social" => {
                    let res = state
                        .social
                        .resolve_text(&item.url, &settings, false, true)
                        .await;
                    if let Some(prev) = res.previews.into_iter().next() {
                        let specs: Vec<crate::social::SocialItemDownloadSpec> = prev
                            .assets
                            .iter()
                            .filter(|a| a.downloadable && !a.is_poster_only)
                            .map(|a| {
                                let first_var = a.variants.first();
                                crate::social::SocialItemDownloadSpec {
                                    post_permalink: prev.permalink.clone(),
                                    platform: prev.platform,
                                    post_id: prev.post_id.clone(),
                                    author_name: prev.author_name.clone(),
                                    username: prev.username.clone(),
                                    caption: prev.caption.clone(),
                                    published_at: prev.published_at.clone(),
                                    asset_index: a.index,
                                    asset_id: a.asset_id.clone(),
                                    media_type: a.media_type.clone(),
                                    original_format: a.original_format.clone(),
                                    filename_hint: a.filename_hint.clone(),
                                    variant_id: first_var.map(|v| v.variant_id.clone()),
                                    target_format: "original".to_string(),
                                    conversion_options: None,
                                    ephemeral_url: a
                                        .media_url
                                        .clone()
                                        .or_else(|| first_var.and_then(|v| v.url.clone())),
                                    is_ytdlp_source: first_var.is_some_and(|v| v.is_ytdlp_format),
                                    ytdlp_format_id: first_var
                                        .and_then(|v| v.ytdlp_format_id.clone()),
                                }
                            })
                            .collect();
                        if !specs.is_empty() {
                            let sreq = crate::social::SocialBatchRequest {
                                items: specs,
                                strategy: crate::social::SocialOutputStrategy::Separate,
                                retain_individual_files: true,
                                destination_dir: safe_dest,
                                folder_template: None,
                                conflict_policy: None,
                                save_metadata_sidecar: None,
                                package_name: None,
                                allow_reencode_combine: false,
                                use_authenticated_session: false,
                            };
                            match state.social.enqueue_batch(sreq, settings.clone()).await {
                                Ok(enq) => total_queued += enq.jobs.len(),
                                Err(_) => total_failed += 1,
                            }
                        } else {
                            total_failed += 1;
                        }
                    } else {
                        total_failed += 1;
                    }
                }
                "m3u8" => {
                    let dest = safe_dest.unwrap_or_else(|| settings.output_dir.clone());
                    match state
                        .direct_dl
                        .enqueue(item.url, dest, None, None, settings.clone())
                        .await
                    {
                        Ok(_) => total_queued += 1,
                        Err(_) => total_failed += 1,
                    }
                }
                "universal" | "universal_inspect" => {
                    let ureq = UniversalDownloadRequest {
                        url: item.url,
                        destination_dir: safe_dest,
                        filename_override: None,
                        target_format: item.output_format.filter(|f| f != "original"),
                        convert_after_download: false,
                        keep_original: None,
                        delete_temp_on_success: None,
                        conflict_policy: None,
                        variant_index: None,
                        conversion_options: None,
                    };
                    match state
                        .universal
                        .enqueue_download(ureq, settings.clone())
                        .await
                    {
                        Ok(_) => total_queued += 1,
                        Err(_) => total_failed += 1,
                    }
                }
                _ => total_failed += 1,
            }
        }

        let summary = if total_failed > 0 {
            format!("Queued {total_queued} item(s); {total_failed} unsupported or failed.")
        } else {
            format!(
                "Queued {total_queued} item(s) across {}.",
                routes_seen.join(", ")
            )
        };
        let final_status = if total_queued > 0 {
            TransferStatus::Accepted
        } else {
            TransferStatus::Failed
        };
        state
            .device_connect
            .mark_incoming_decision(
                transfer_id,
                final_status,
                Some(summary),
                Some(total_queued),
                Some(routes_seen),
            )
            .await
    }
    .await;

    state.device_connect.release_incoming_transfer(transfer_id);
    result
}

#[tauri::command]
async fn dc_accept_incoming_transfer(
    handle: tauri::AppHandle,
    transfer_id: String,
) -> Result<crate::device_connect::protocol::TransferRecord, String> {
    process_incoming_transfer_acceptance(&handle, &transfer_id).await
}

#[tauri::command]
async fn dc_reject_incoming_transfer(
    state: State<'_, AppState>,
    transfer_id: String,
) -> Result<crate::device_connect::protocol::TransferRecord, String> {
    state
        .device_connect
        .mark_incoming_decision(
            &transfer_id,
            crate::device_connect::protocol::TransferStatus::Rejected,
            Some("Rejected by user.".to_string()),
            Some(0),
            None,
        )
        .await
}

#[tauri::command]
fn dc_clear_transfer_history(state: State<'_, AppState>) -> Result<(), String> {
    state.device_connect.clear_transfer_history()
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
fn get_resource_profile_info() -> crate::resource_profile::HardwareProfileRecommendation {
    crate::resource_profile::recommend_for_device()
}

#[tauri::command]
async fn apply_resource_profile(
    state: State<'_, AppState>,
    profile: String,
    mark_prompted: Option<bool>,
) -> Result<AppSettings, String> {
    let mut cfg = state.settings.get();
    let pid = crate::resource_profile::ResourceProfileId::from_str_lossy(&profile);
    crate::resource_profile::apply_profile_to_settings(&mut cfg, pid);
    if mark_prompted.unwrap_or(false) {
        cfg.resource_profile_prompted_v710 = true;
    }
    let saved = state.settings.save(cfg)?;
    state.pipeline.sync_settings(&saved);
    state.social.sync_settings(&saved);
    state.universal.sync_limits(&saved).await;
    state.logs.info(
        "settings",
        format!("Applied resource profile '{}'.", pid.display_name()),
        "",
        None,
    );
    Ok(saved)
}

#[tauri::command]
fn universal_cancel_discovery(state: State<'_, AppState>) {
    state
        .art_gallery_cancel
        .store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
async fn universal_write_sidecar(
    destination_dir: String,
    filename: String,
    title: Option<String>,
    creator: Option<String>,
    permalink: String,
    width: Option<u32>,
    height: Option<u32>,
    page_index: Option<usize>,
    published_at: Option<String>,
) -> Result<String, String> {
    let dir = Path::new(destination_dir.trim());
    if dir.as_os_str().is_empty() {
        return Err("Destination folder is empty.".to_string());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Failed creating sidecar folder: {e}"))?;
    let safe_base = crate::direct_dl::sanitize_download_filename(&filename, "item", None);
    let sidecar_path = dir.join(format!("{safe_base}.metadata.json"));
    let meta = serde_json::json!({
        "title": title,
        "creator": creator,
        "permalink": permalink,
        "width": width,
        "height": height,
        "page_index": page_index,
        "published_at": published_at,
        "saved_at": utc_now_iso(),
    });
    let text = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    std::fs::write(&sidecar_path, text).map_err(|e| format!("Failed writing sidecar: {e}"))?;
    Ok(sidecar_path.to_string_lossy().to_string())
}

#[tauri::command]
async fn universal_inspect_url(
    state: State<'_, AppState>,
    url: String,
    cursor: Option<String>,
    max_items: Option<usize>,
) -> Result<crate::universal_resolver::UniversalInspectResult, String> {
    let cfg = state.settings.get();
    if let Some(target) = crate::art_gallery::parse_pixiv_url(&url) {
        state
            .art_gallery_cancel
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let cap = max_items.unwrap_or(cfg.pixiv_max_works).clamp(1, 5000);
        let out = crate::art_gallery::resolve_pixiv_target(
            &target,
            cursor.as_deref(),
            cap,
            cfg.network_timeout_seconds,
            cfg.universal_allow_local_network,
            Some(&state.cookies),
            Some(state.art_gallery_cancel.clone()),
        )
        .await;
        let warnings = out.warnings;
        let note = match out.auth_status.as_str() {
            "authenticated" => "Using your encrypted local Pixiv session (cookies are never sent to image CDNs).".to_string(),
            "auth_required" => "Sign in via encrypted browser cookie import (Pixiv scope) to access restricted works or full pages.".to_string(),
            "auth_expired" => "Stored Pixiv session was rejected or expired. Refresh your imported Pixiv cookies.".to_string(),
            _ => "Anonymous/public Pixiv lookup. Import your own Pixiv browser cookies if a work or artist page requires sign-in.".to_string(),
        };
        return Ok(crate::universal_resolver::UniversalInspectResult {
            input_url: url,
            final_url: out.target.canonical_url,
            kind: "art_gallery".to_string(),
            specialized: None,
            title: out.title,
            filename: String::new(),
            detected: None,
            content_type: Some("application/json".to_string()),
            content_length: None,
            accepts_ranges: false,
            is_live: false,
            is_encrypted: false,
            variants: Vec::new(),
            resources: out.resources,
            extractor_name: Some("Pixiv Art Gallery".to_string()),
            extractor_formats_note: Some(note),
            error: out.error,
            warnings,
            next_cursor: out.next_cursor,
            exhausted: out.exhausted,
            known_total: out.known_total,
            used_auth_session: out.used_auth_session,
            auth_status: Some(out.auth_status),
            skipped_count: out.skipped_count,
            duplicate_count: out.duplicate_count,
            creator: out.creator,
        });
    }
    let tools = state.deps.resolve_all_paths(&cfg);
    let target_url = cursor.filter(|c| c.starts_with("http")).unwrap_or(url);
    crate::universal_resolver::inspect_universal_url(
        &target_url,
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
    let valid_outputs =
        crate::converter::registry::list_valid_outputs(&detected.format, &tools, false);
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
        filename: p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string(),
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
            filename: p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
                .to_string(),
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
    force_refresh: Option<bool>,
) -> Result<Vec<OptionalEngineStatus>, String> {
    let cfg = state.settings.get();
    let cache_key = format!(
        "{}|{}|{}|{}",
        cfg.sevenzip_path, cfg.pandoc_path, cfg.libreoffice_path, cfg.libvips_path
    );
    if !force_refresh.unwrap_or(false) {
        if let Ok(g) = state.optional_engines_cache.lock() {
            if let Some((ref k, ref cached)) = *g {
                if k == &cache_key {
                    return Ok(cached.clone());
                }
            }
        }
    }
    let inspected = state.deps.inspect_optional_engines(&cfg).await;
    if let Ok(mut g) = state.optional_engines_cache.lock() {
        *g = Some((cache_key, inspected.clone()));
    }
    Ok(inspected)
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
async fn social_retry_with_authorized_session(
    state: State<'_, AppState>,
    url: String,
) -> Result<crate::social::SocialPostPreview, String> {
    let cfg = state.settings.get();
    state
        .social
        .resolve_url_with_authorized_session(&url, &cfg)
        .await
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

#[tauri::command]
fn rename_cookie_profile(
    state: State<'_, AppState>,
    profile_id: String,
    label: String,
) -> Result<CookieProfile, String> {
    let prof = state.cookies.rename_profile(&profile_id, &label)?;
    state.logs.info(
        "auth",
        format!("Renamed cookie profile to '{}'", prof.label),
        "",
        None,
    );
    Ok(prof)
}

#[tauri::command]
fn set_cookie_profile_enabled(
    state: State<'_, AppState>,
    profile_id: String,
    enabled: bool,
) -> Result<CookieProfile, String> {
    state.cookies.set_profile_enabled(&profile_id, enabled)
}

#[tauri::command]
fn reorder_cookie_profiles(
    state: State<'_, AppState>,
    ordered_ids: Vec<String>,
) -> Result<Vec<CookieProfile>, String> {
    state.cookies.reorder_profiles(&ordered_ids)
}

#[tauri::command]
fn browser_cookie_list_profiles() -> Vec<crate::browser_cookies::BrowserProfileInfo> {
    crate::browser_cookies::import::list_detected_profiles()
}

#[tauri::command]
fn browser_cookie_check_running(
    browser: crate::browser_cookies::BrowserKind,
) -> crate::browser_cookies::BrowserRunningStatus {
    crate::browser_cookies::import::check_browser_running_status(browser)
}

#[tauri::command]
fn import_social_cookie_file(
    state: State<'_, AppState>,
    path: String,
    label: String,
    scopes: Option<Vec<crate::browser_cookies::SocialScope>>,
) -> Result<CookieProfile, String> {
    let p = Path::new(&path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let scope_list = scopes.unwrap_or_default();
    let prof = if ext == "json" {
        state
            .cookies
            .import_social_json_export(p, &label, &scope_list)?
    } else {
        state
            .cookies
            .import_social_netscape_file(p, &label, &scope_list)?
    };
    state.logs.info(
        "auth",
        format!(
            "Imported social cookie profile '{}' ({} cookie(s) across {} domain(s); values masked)",
            prof.label,
            prof.cookie_count,
            prof.domains.len()
        ),
        "",
        None,
    );
    Ok(prof)
}

#[tauri::command]
fn import_social_browser_cookies(
    state: State<'_, AppState>,
    browser: crate::browser_cookies::BrowserKind,
    profile_id: String,
    scopes: Vec<crate::browser_cookies::SocialScope>,
    consent_granted: bool,
    label: String,
) -> crate::browser_cookies::BrowserImportResult {
    let res = crate::browser_cookies::import::import_social_from_browser(
        &state.cookies,
        browser,
        &profile_id,
        &scopes,
        consent_granted,
        &label,
    );
    if let Some(ref prof) = res.profile {
        state.logs.info(
            "auth",
            format!(
                "Imported social browser session '{}' from {} ({} cookie(s); values masked)",
                prof.label,
                browser.display_name(),
                prof.cookie_count
            ),
            "",
            None,
        );
    } else if let Some(ref err) = res.error {
        state.logs.warn(
            "auth",
            format!(
                "Browser cookie import unavailable for {} ({:?})",
                browser.display_name(),
                err.code
            ),
            &err.message,
            None,
        );
    }
    res
}

#[tauri::command]
async fn social_verify_session(
    state: State<'_, AppState>,
    profile_id: Option<String>,
    post_url: Option<String>,
) -> Result<crate::browser_cookies::SocialSessionVerificationResult, String> {
    use crate::browser_cookies::{SessionVerifyStatus, SocialSessionVerificationResult};
    let settings = state.settings.get();
    let target_id = profile_id
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            let inferred_platform = post_url
                .as_deref()
                .and_then(crate::social::url::parse_social_url)
                .map(|d| d.platform);
            match inferred_platform {
                Some(p) => state
                    .cookies
                    .list_candidate_profiles_for_platform(
                        p,
                        if p == crate::social::SocialPlatform::X {
                            settings.active_x_cookie_profile_id.as_deref()
                        } else {
                            settings.active_social_cookie_profile_id.as_deref()
                        },
                    )
                    .into_iter()
                    .next()
                    .map(|p| p.profile_id),
                None => settings
                    .active_social_cookie_profile_id
                    .clone()
                    .or_else(|| {
                        state
                            .db
                            .list_cookie_profiles()
                            .into_iter()
                            .find(|p| {
                                p.enabled
                                    && p.domains.iter().any(|d| crate::cookies::is_social_domain(d))
                            })
                            .map(|p| p.profile_id)
                    }),
            }
        });

    let Some(pid) = target_id else {
        return Ok(SocialSessionVerificationResult {
            status: SessionVerifyStatus::NoMatchingCookies,
            label: "No matching social cookies found".to_string(),
            message: "No social cookie profile is selected. Import cookies.txt or import from a browser first.".to_string(),
            profile_id: None,
            profile_label: None,
            cookie_count: 0,
            expired_count: 0,
            matching_domains: Vec::new(),
            post_url,
            preview: None,
        });
    };

    let (prof, valid_count, expired_count, matching_domains) =
        match state.cookies.inspect_social_profile(&pid) {
            Ok(info) => info,
            Err(e) => {
                return Ok(SocialSessionVerificationResult {
                    status: SessionVerifyStatus::Error,
                    label: "Session unavailable".to_string(),
                    message: e,
                    profile_id: Some(pid),
                    profile_label: None,
                    cookie_count: 0,
                    expired_count: 0,
                    matching_domains: Vec::new(),
                    post_url,
                    preview: None,
                });
            }
        };

    if valid_count == 0 {
        let (status, label, message) = if expired_count > 0 {
            (
                SessionVerifyStatus::SessionExpired,
                "Session expired",
                format!(
                    "All {expired_count} matching social cookie(s) in '{}' have expired. Complete verification in your browser and export a fresh cookies.txt file.",
                    prof.label
                ),
            )
        } else {
            (
                SessionVerifyStatus::NoMatchingCookies,
                "No matching social cookies found",
                format!(
                    "Profile '{}' contains no valid Instagram, Facebook, or Threads cookies.",
                    prof.label
                ),
            )
        };
        return Ok(SocialSessionVerificationResult {
            status,
            label: label.to_string(),
            message,
            profile_id: Some(prof.profile_id),
            profile_label: Some(prof.label),
            cookie_count: 0,
            expired_count,
            matching_domains,
            post_url,
            preview: None,
        });
    }

    let trimmed_url = post_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let Some(test_url) = trimmed_url else {
        return Ok(SocialSessionVerificationResult {
            status: SessionVerifyStatus::SessionAvailable,
            label: "Session available".to_string(),
            message: format!(
                "Found {valid_count} non-expired social cookie(s) across {}. Presence of cookies does not prove the platform accepts the session — verify against a specific post URL to test access.",
                matching_domains.join(", ")
            ),
            profile_id: Some(prof.profile_id),
            profile_label: Some(prof.label),
            cookie_count: valid_count,
            expired_count,
            matching_domains,
            post_url: None,
            preview: None,
        });
    };

    // Perform a single explicit check against the target post without mutating saved settings.
    let mut check_cfg = settings.clone();
    check_cfg.social_auth_enabled = true;
    check_cfg.active_social_cookie_profile_id = Some(pid.clone());
    match state
        .social
        .resolve_url_with_authorized_session(test_url, &check_cfg)
        .await
    {
        Ok(preview) => {
            let (status, label, message) = if preview.media_downloadable {
                (
                    SessionVerifyStatus::SessionAccepted,
                    "Session accepted",
                    format!(
                        "Verified against the post: resolved {} downloadable media item(s) using '{}'.",
                        preview.assets.iter().filter(|a| a.downloadable).count(),
                        prof.label
                    ),
                )
            } else if preview.error_kind == crate::social::SocialErrorKind::ChallengeOrAntiBot {
                (
                    SessionVerifyStatus::VerificationRequired,
                    "Verification still required",
                    "The platform still requested browser verification/CAPTCHA. Open the post in your browser, complete verification personally, export a fresh session, and retry.".to_string(),
                )
            } else if preview.error_kind == crate::social::SocialErrorKind::RateLimited {
                (
                    SessionVerifyStatus::RateLimited,
                    "Rate limited",
                    preview.error_message.clone().unwrap_or_else(|| {
                        "The platform temporarily rate-limited requests (HTTP 429). Wait before retrying.".to_string()
                    }),
                )
            } else if preview.error_kind.requires_auth() {
                let err_low = preview
                    .error_message
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase();
                if err_low.contains("expired") || err_low.contains("invalid") {
                    (
                        SessionVerifyStatus::SessionExpired,
                        "Session expired",
                        "This session appears expired or refused. Sign in again in your browser and export a fresh cookies.txt file.".to_string(),
                    )
                } else {
                    (
                        SessionVerifyStatus::LoginRequired,
                        "Login required",
                        "The platform still required login or account access for this post. Confirm you can open the post while logged in to this account, then export a fresh session.".to_string(),
                    )
                }
            } else {
                (
                    SessionVerifyStatus::Error,
                    "Could not confirm session",
                    preview.error_message.clone().unwrap_or_else(|| {
                        "No downloadable media could be verified for this post.".to_string()
                    }),
                )
            };
            Ok(SocialSessionVerificationResult {
                status,
                label: label.to_string(),
                message,
                profile_id: Some(prof.profile_id),
                profile_label: Some(prof.label),
                cookie_count: valid_count,
                expired_count,
                matching_domains,
                post_url: Some(test_url.to_string()),
                preview: Some(preview),
            })
        }
        Err(e) => Ok(SocialSessionVerificationResult {
            status: SessionVerifyStatus::Error,
            label: "Verification failed".to_string(),
            message: e,
            profile_id: Some(prof.profile_id),
            profile_label: Some(prof.label),
            cookie_count: valid_count,
            expired_count,
            matching_domains,
            post_url: Some(test_url.to_string()),
            preview: None,
        }),
    }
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
    emit_tool_update_notifications(&app, &state.db, &state.settings, &state.logs, &rep);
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
    if cfg!(feature = "microsoft-store") {
        let managed = state
            .updater
            .set_state(|u| {
                u.state = AppUpdateState::NoUpdate;
                u.updater_configured = false;
                u.available_version = None;
                u.release_notes = None;
                u.release_date = None;
                u.last_checked_at = Some(utc_now_iso());
                u.error_message = None;
            })
            .await;
        let _ = app.emit("updater-status", &managed);
        return Ok(managed);
    }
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
            if let Some(ev) = prepare_unique_notification(
                &state.db,
                format!("app_update:{}", update.version),
                "app_update",
                "Application update available",
                format!(
                    "Intense Media Downloader v{} is ready to download.",
                    update.version
                ),
                None,
                Some("updater".to_string()),
            ) {
                dispatch_notify_event(&app, &state.settings, &state.logs, ev);
            }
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
    if cfg!(feature = "microsoft-store") {
        let managed = state
            .updater
            .set_state(|u| {
                u.state = AppUpdateState::Failed;
                u.updater_configured = false;
                u.error_message = Some(
                    "Updates for the Microsoft Store edition are managed automatically by the Microsoft Store."
                        .to_string(),
                );
            })
            .await;
        let _ = app.emit("updater-status", &managed);
        return Ok(managed);
    }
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

    // Prepare clean shutdown & mark next launch to open in foreground (never hidden in tray).
    let _ = state.db.set_meta("open_foreground_on_next_launch", "true");
    crate::tray::mark_updater_shutdown();
    state.device_connect.stop();
    state.direct_dl.pause_all().await;
    state.universal.pause_all().await;
    state.pipeline.shutdown().await;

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

    // Single-instance guard with foreground restore handoff (unhides tray instance if already running).
    let single_instance_guard = match crate::single_instance::acquire_primary_instance() {
        Some(g) => g,
        None => {
            return;
        }
    };
    let force_show_at_start = crate::single_instance::has_show_window_arg();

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
    let transfer_meter = crate::telemetry::AppTransferMeter::default();
    deps.attach_transfer_meter(transfer_meter.clone());
    let windows_taskbar = crate::windows_taskbar::WindowsTaskbar::new();
    let progress_batcher = crate::telemetry::ProgressBatcher::default();
    let pipeline = PipelineService::new(db.clone(), deps.clone(), cookies.clone(), logs.clone());
    pipeline.attach_transfer_meter(transfer_meter.clone());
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
    direct_dl.attach_transfer_meter(transfer_meter.clone());
    if let Err(e) = direct_dl.reconcile_on_startup() {
        logs.warn(
            "system",
            "Failed reconciling interrupted direct downloads on startup",
            e,
            None,
        );
    }
    let universal = UniversalService::new(db.clone(), deps.clone(), logs.clone());
    universal.attach_transfer_meter(transfer_meter.clone());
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
    social.attach_transfer_meter(transfer_meter.clone());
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
    updater.attach_transfer_meter(transfer_meter.clone());
    let device_connect = crate::device_connect::DeviceConnectService::new(
        get_device_connect_dir(),
        initial_cfg.device_connect_name.clone(),
        logs.clone(),
    )
    .expect("Failed to initialize Device Connect store");
    device_connect.set_auto_accept_pairing(initial_cfg.device_connect_auto_accept_pairing);
    let queue_tracker = QueueCompletionTracker::default();

    let state = AppState {
        db: db.clone(),
        settings: settings.clone(),
        deps,
        cookies,
        logs: logs.clone(),
        pipeline: pipeline.clone(),
        direct_dl: direct_dl.clone(),
        universal: universal.clone(),
        social: social.clone(),
        device_connect: device_connect.clone(),
        queue_tracker: queue_tracker.clone(),
        updater,
        transfer_meter: transfer_meter.clone(),
        windows_taskbar: windows_taskbar.clone(),
        progress_batcher: progress_batcher.clone(),
        last_metrics: Mutex::new(crate::telemetry::SystemMetricsSnapshot::default()),
        dep_install_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        art_gallery_cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        migration_report: Mutex::new(Some(mig_report)),
        last_dep_report: Mutex::new(None),
        optional_engines_cache: Mutex::new(None),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(state)
        .setup(move |app| {
            let handle: AppHandle = app.handle().clone();
            // Wire system tray (stable ID prevents duplicate icons on restart).
            if let Err(err) = crate::tray::setup_tray(&handle) {
                tracing::warn!(target: "imd", "Tray icon setup failed: {err}");
            }
            // Start single-instance pipe listener to restore/focus existing window from tray.
            let h_si = handle.clone();
            crate::single_instance::start_show_listener(
                &single_instance_guard,
                Arc::new(move || crate::tray::restore_main_window(&h_si)),
            );
            // If relaunched by updater or with --show-window, force foreground immediately.
            let db_fg = db.clone();
            let flag_fg = db_fg
                .get_meta("open_foreground_on_next_launch")
                .is_some_and(|v| v == "true");
            if flag_fg {
                let _ = db_fg.set_meta("open_foreground_on_next_launch", "false");
            }
            if flag_fg || force_show_at_start {
                crate::tray::restore_main_window(&handle);
            }
            // Wire updater configured flag from actual tauri.conf.json pubkey
            let pubkey_ok = !cfg!(feature = "microsoft-store")
                && app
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
            let set_pipe = settings.clone();
            let log_pipe = logs.clone();
            let qt_pipe = queue_tracker.clone();
            let pb_pipe = progress_batcher.clone();
            pipeline.set_emitter(Arc::new(move |event, payload| {
                if event == "notify-event" {
                    if let Ok(ev) = serde_json::from_value::<NotifyEvent>(payload.clone()) {
                        dispatch_notify_event(&h_pipe, &set_pipe, &log_pipe, ev);
                        return;
                    }
                }
                if event == "job-progress" {
                    if let Ok(lite) = serde_json::from_value::<crate::telemetry::JobProgressLite>(payload) {
                        pb_pipe.push(lite);
                    }
                    return;
                }
                if event == "job-updated" {
                    let _ = h_pipe.emit(event, &payload);
                    if let Ok(tj) = serde_json::from_value::<TrackJob>(payload) {
                        let st = tj.overall_status();
                        let done = usize::from(st == "completed");
                        let fail = usize::from(st == "failed");
                        let act = usize::from(matches!(
                            st,
                            "queued"
                                | "pending"
                                | "resolving"
                                | "downloading"
                                | "converting"
                                | "tagging"
                        ));
                        qt_pipe.record_activity(act, done, fail);
                        let _ =
                            h_pipe.emit("activity-updated", crate::activity::from_track_job(&tj));
                    }
                    return;
                }
                let _ = h_pipe.emit(event, &payload);
            }));

            let h_dir = handle.clone();
            let db_dir = db.clone();
            let set_dir = settings.clone();
            let log_dir = logs.clone();
            let qt_dir = queue_tracker.clone();
            direct_dl.set_emitter(Arc::new(move |event, payload| {
                let _ = h_dir.emit(event, &payload);
                if event == "direct-job-updated" {
                    if let Ok(dj) = serde_json::from_value::<DirectDownloadJob>(payload) {
                        let _ =
                            h_dir.emit("activity-updated", crate::activity::from_direct_job(&dj));
                        let is_hls = dj.kind.eq_ignore_ascii_case("hls");
                        let prov = if is_hls { "hls" } else { "direct" }.to_string();
                        match dj.status {
                            crate::models::DirectDownloadStatus::Completed => {
                                qt_dir.record_activity(0, 1, 0);
                                if let Some(ev) = prepare_unique_notification(
                                    &db_dir,
                                    format!("direct:{}:completed", dj.id),
                                    "universal",
                                    if is_hls {
                                        "HLS download completed"
                                    } else {
                                        "Direct download completed"
                                    },
                                    dj.filename.clone(),
                                    None,
                                    Some(prov),
                                ) {
                                    dispatch_notify_event(&h_dir, &set_dir, &log_dir, ev);
                                }
                            }
                            crate::models::DirectDownloadStatus::Failed => {
                                qt_dir.record_activity(0, 0, 1);
                                let err = dj.error_message.as_deref().unwrap_or("Unknown error");
                                if let Some(ev) = prepare_unique_notification(
                                    &db_dir,
                                    format!("direct:{}:failed:{}", dj.id, dj.retries_used),
                                    "failure",
                                    if is_hls {
                                        "HLS download failed"
                                    } else {
                                        "Direct download failed"
                                    },
                                    format!("{} — {}", dj.filename, err),
                                    None,
                                    Some(prov),
                                ) {
                                    dispatch_notify_event(&h_dir, &set_dir, &log_dir, ev);
                                }
                            }
                            crate::models::DirectDownloadStatus::Pending
                            | crate::models::DirectDownloadStatus::Inspecting
                            | crate::models::DirectDownloadStatus::Downloading => {
                                qt_dir.record_activity(1, 0, 0);
                            }
                            _ => {}
                        }
                    }
                }
            }));

            let h_uni = handle.clone();
            let db_uni = db.clone();
            let set_uni = settings.clone();
            let log_uni = logs.clone();
            let qt_uni = queue_tracker.clone();
            universal.set_emitter(Arc::new(move |event, payload| {
                let _ = h_uni.emit(event, &payload);
                if event == "universal-job-updated" {
                    if let Ok(uj) = serde_json::from_value::<UniversalJob>(payload) {
                        let _ = h_uni
                            .emit("activity-updated", crate::activity::from_universal_job(&uj));
                        let is_conv = uj.kind == crate::models::UniversalJobKind::LocalConvert;
                        let prov = if is_conv {
                            "conversion"
                        } else if uj.kind == crate::models::UniversalJobKind::Hls {
                            "hls"
                        } else {
                            "universal"
                        }
                        .to_string();
                        match uj.status {
                            crate::models::UniversalJobStatus::Completed => {
                                qt_uni.record_activity(0, 1, 0);
                                let (kind, title, body) = if is_conv {
                                    (
                                        "conversion",
                                        "Conversion completed",
                                        format!(
                                            "{} → {}",
                                            uj.filename,
                                            uj.target_format
                                                .as_deref()
                                                .unwrap_or("output")
                                                .to_uppercase()
                                        ),
                                    )
                                } else {
                                    (
                                        "universal",
                                        "Universal download completed",
                                        uj.filename.clone(),
                                    )
                                };
                                if let Some(ev) = prepare_unique_notification(
                                    &db_uni,
                                    format!("universal:{}:completed", uj.id),
                                    kind,
                                    title,
                                    body,
                                    None,
                                    Some(prov),
                                ) {
                                    dispatch_notify_event(&h_uni, &set_uni, &log_uni, ev);
                                }
                            }
                            crate::models::UniversalJobStatus::Failed => {
                                qt_uni.record_activity(0, 0, 1);
                                let err = uj.error_message.as_deref().unwrap_or("Unknown error");
                                if let Some(ev) = prepare_unique_notification(
                                    &db_uni,
                                    format!("universal:{}:failed:{}", uj.id, uj.retries_used),
                                    "failure",
                                    if is_conv {
                                        "Conversion failed"
                                    } else {
                                        "Universal download failed"
                                    },
                                    format!("{} — {}", uj.filename, err),
                                    None,
                                    Some(prov),
                                ) {
                                    dispatch_notify_event(&h_uni, &set_uni, &log_uni, ev);
                                }
                            }
                            crate::models::UniversalJobStatus::Pending
                            | crate::models::UniversalJobStatus::InspectingUrl
                            | crate::models::UniversalJobStatus::ResolvingResource
                            | crate::models::UniversalJobStatus::Downloading
                            | crate::models::UniversalJobStatus::DownloadCompleted
                            | crate::models::UniversalJobStatus::PreparingConversion
                            | crate::models::UniversalJobStatus::Converting
                            | crate::models::UniversalJobStatus::VerifyingOutput => {
                                qt_uni.record_activity(1, 0, 0);
                            }
                            _ => {}
                        }
                    }
                }
            }));
            let h_soc = handle.clone();
            let db_soc = db.clone();
            let set_soc = settings.clone();
            let log_soc = logs.clone();
            let qt_soc = queue_tracker.clone();
            social.set_emitter(Arc::new(move |event, payload| {
                let _ = h_soc.emit(event, &payload);
                if event == "social-job-updated" {
                    if let Ok(sj) =
                        serde_json::from_value::<crate::social::SocialDownloadJob>(payload)
                    {
                        let _ =
                            h_soc.emit("activity-updated", crate::activity::from_social_job(&sj));
                        match sj.status {
                            crate::social::SocialJobStatus::Completed if sj.batch_id.is_none() => {
                                qt_soc.record_activity(0, 1, 0);
                                if let Some(ev) = prepare_unique_notification(
                                    &db_soc,
                                    format!("social_job:{}:completed", sj.job_id),
                                    "individual",
                                    format!("{} download completed", sj.platform.display_name()),
                                    sj.filename_hint.clone(),
                                    Some(sj.session_id.clone()),
                                    Some(sj.platform.as_str().to_string()),
                                ) {
                                    dispatch_notify_event(&h_soc, &set_soc, &log_soc, ev);
                                }
                            }
                            crate::social::SocialJobStatus::Completed => {
                                qt_soc.record_activity(0, 1, 0);
                            }
                            crate::social::SocialJobStatus::Failed => {
                                qt_soc.record_activity(0, 0, 1);
                                let err = sj.error_message.as_deref().unwrap_or("Unknown error");
                                if let Some(ev) = prepare_unique_notification(
                                    &db_soc,
                                    format!("social_job:{}:failed:{}", sj.job_id, sj.retries_used),
                                    "failure",
                                    format!("{} download failed", sj.platform.display_name()),
                                    format!("{} — {}", sj.filename_hint, err),
                                    Some(sj.session_id.clone()),
                                    Some(sj.platform.as_str().to_string()),
                                ) {
                                    dispatch_notify_event(&h_soc, &set_soc, &log_soc, ev);
                                }
                            }
                            crate::social::SocialJobStatus::AwaitingAuthorization => {
                                if let Some(ev) = prepare_unique_notification(
                                    &db_soc,
                                    format!("social_job:{}:attention", sj.job_id),
                                    "attention",
                                    format!("{} login required", sj.platform.display_name()),
                                    format!(
                                        "{} requires authorization to continue.",
                                        sj.filename_hint
                                    ),
                                    Some(sj.session_id.clone()),
                                    Some(sj.platform.as_str().to_string()),
                                ) {
                                    dispatch_notify_event(&h_soc, &set_soc, &log_soc, ev);
                                }
                            }
                            crate::social::SocialJobStatus::Pending
                            | crate::social::SocialJobStatus::Resolving
                            | crate::social::SocialJobStatus::Downloading
                            | crate::social::SocialJobStatus::Converting
                            | crate::social::SocialJobStatus::Verifying => {
                                qt_soc.record_activity(1, 0, 0);
                            }
                            _ => {}
                        }
                    }
                } else if event == "social-batch-updated" {
                    if let Ok(sb) =
                        serde_json::from_value::<crate::social::SocialBatchRecord>(payload)
                    {
                        match sb.status {
                            crate::social::SocialJobStatus::Completed => {
                                if let Some(ev) = prepare_unique_notification(
                                    &db_soc,
                                    format!("social_batch:{}:completed", sb.batch_id),
                                    "social_batch",
                                    "Social media batch completed",
                                    format!(
                                        "{} ({} item(s))",
                                        sb.package_name,
                                        sb.child_job_ids.len()
                                    ),
                                    None,
                                    Some("social".to_string()),
                                ) {
                                    dispatch_notify_event(&h_soc, &set_soc, &log_soc, ev);
                                }
                            }
                            crate::social::SocialJobStatus::Failed => {
                                let err = sb.error_message.as_deref().unwrap_or("Batch failed");
                                if let Some(ev) = prepare_unique_notification(
                                    &db_soc,
                                    format!("social_batch:{}:failed", sb.batch_id),
                                    "failure",
                                    "Social media batch failed",
                                    format!("{} — {}", sb.package_name, err),
                                    None,
                                    Some("social".to_string()),
                                ) {
                                    dispatch_notify_event(&h_soc, &set_soc, &log_soc, ev);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }));

            // Wire Device Connect events & notifications (stays completely stopped when disabled).
            let h_dc = handle.clone();
            let db_dc = db.clone();
            let set_dc = settings.clone();
            let log_dc = logs.clone();
            device_connect.set_emitter(Arc::new(move |event, payload| {
                let _ = h_dc.emit(event, &payload);
                if event == "dc-auto-paired" {
                    if let Ok(view) = serde_json::from_value::<
                        crate::device_connect::protocol::PairedDeviceView,
                    >(payload)
                    {
                        if let Some(ev) = prepare_unique_notification(
                            &db_dc,
                            format!("dc_pair:{}:{}", view.device_id, view.paired_at),
                            "device_connect",
                            "Device auto-paired",
                            format!(
                                "{} ({}) paired automatically with a valid PIN.",
                                view.device_name, view.device_id
                            ),
                            None,
                            Some("device_connect".to_string()),
                        ) {
                            dispatch_notify_event(&h_dc, &set_dc, &log_dc, ev);
                        }
                    }
                } else if event == "dc-incoming-transfer" {
                    if let Ok(rec) = serde_json::from_value::<
                        crate::device_connect::protocol::TransferRecord,
                    >(payload)
                    {
                        if rec.status == crate::device_connect::protocol::TransferStatus::Received {
                            let h_auto = h_dc.clone();
                            let log_auto = log_dc.clone();
                            let set_auto = set_dc.clone();
                            let db_auto = db_dc.clone();
                            let tid = rec.transfer_id.clone();
                            let peer = rec.peer_device_name.clone();
                            let item_count = rec.item_count;
                            tauri::async_runtime::spawn(async move {
                                match process_incoming_transfer_acceptance(&h_auto, &tid).await {
                                    Ok(done) => {
                                        if let Some(ev) = prepare_unique_notification(
                                            &db_auto,
                                            format!("dc_transfer:{tid}"),
                                            "device_connect",
                                            "Auto-accepted download queue",
                                            done.message.unwrap_or_else(|| {
                                                format!("Queued {item_count} item(s) from {peer}.")
                                            }),
                                            None,
                                            Some("device_connect".to_string()),
                                        ) {
                                            dispatch_notify_event(
                                                &h_auto, &set_auto, &log_auto, ev,
                                            );
                                        }
                                    }
                                    Err(err) => {
                                        log_auto.warn(
                                            "device_connect",
                                            "Auto-accept transfer failed",
                                            &err,
                                            None,
                                        );
                                    }
                                }
                            });
                        } else if let Some(ev) = prepare_unique_notification(
                            &db_dc,
                            format!("dc_transfer:{}", rec.transfer_id),
                            "device_connect",
                            "Incoming download queue",
                            format!(
                                "{} sent {} item(s). Review to accept or reject.",
                                rec.peer_device_name, rec.item_count
                            ),
                            None,
                            Some("device_connect".to_string()),
                        ) {
                            dispatch_notify_event(&h_dc, &set_dc, &log_dc, ev);
                        }
                    }
                }
            }));
            if initial_cfg.device_connect_enabled {
                let dc_boot = device_connect.clone();
                let dc_port = initial_cfg.device_connect_port;
                let dc_logs = logs.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = dc_boot.start(dc_port, true).await {
                        dc_logs.warn(
                            "device_connect",
                            "Device Connect did not auto-start",
                            &err,
                            None,
                        );
                    }
                });
            }

            // Entire-queue completion watcher across all subsystems (debounced).
            let h_q = handle.clone();
            let db_q = db.clone();
            let set_q = settings.clone();
            let log_q = logs.clone();
            let qt_watch = queue_tracker.clone();
            tauri::async_runtime::spawn(async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_millis(1200));
                loop {
                    tick.tick().await;
                    let st = h_q.state::<AppState>();
                    if st.pipeline.scheduler.is_shutting_down() {
                        break;
                    }
                    let summary =
                        crate::activity::compute_unified_summary(&st.db, &st.pipeline, &st.social);
                    let active_now = summary.track_running
                        + summary.track_ready
                        + summary.track_pending
                        + summary.direct_running
                        + summary.direct_pending
                        + summary.universal_running
                        + summary.universal_pending
                        + summary.social_running
                        + summary.social_pending
                        + summary.conversion_running
                        + summary.scheduler_running
                        + summary.scheduler_queued;
                    if let Some((cycle, done, fail)) =
                        qt_watch.poll_completed_cycle(active_now, std::time::Duration::from_secs(2))
                    {
                        let body = if fail > 0 {
                            format!("Queue finished — {done} completed, {fail} failed.")
                        } else {
                            format!("All {done} queued item(s) completed.")
                        };
                        if let Some(ev) = prepare_unique_notification(
                            &db_q,
                            format!("queue_complete:{cycle}:{done}:{fail}"),
                            "queue_complete",
                            "Entire queue completed",
                            body,
                            None,
                            Some("queue".to_string()),
                        ) {
                            dispatch_notify_event(&h_q, &set_q, &log_q, ev);
                        }
                    }
                }
            });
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

            let h_batch = handle.clone();
            let pb_flush = progress_batcher.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let st = h_batch.state::<AppState>();
                    if st.pipeline.scheduler.is_shutting_down() {
                        break;
                    }
                    let refresh_ms = st
                        .settings
                        .get()
                        .ui_refresh_interval_ms
                        .clamp(150, 2000);
                    let batch = pb_flush.drain_all();
                    if !batch.is_empty() {
                        let _ = h_batch.emit("job-progress-batch", &batch);
                        tokio::time::sleep(std::time::Duration::from_millis(refresh_ms)).await;
                    } else {
                        // Back off while idle so the background loop burns essentially zero CPU.
                        tokio::time::sleep(std::time::Duration::from_millis(refresh_ms.max(1000))).await;
                    }
                }
            });

            // Lightweight process-tree metrics + Windows taskbar progress updater loop.
            let h_met = handle.clone();
            let tm_met = transfer_meter.clone();
            let tb_met = windows_taskbar.clone();
            tauri::async_runtime::spawn(async move {
                let mut sampler = crate::telemetry::SystemMetricsSampler::new(tm_met);
                // Prime baseline immediately so the first emitted snapshot already has a valid CPU% reading.
                let _ = sampler.sample();
                loop {
                    let mut interval_ms = h_met
                        .state::<AppState>()
                        .settings
                        .get()
                        .metrics_sample_interval_ms
                        .clamp(1000, 10_000);
                    // Slow down sampling when minimized or completely idle to reduce ToolHelp overhead & RAM churn.
                    let is_hidden_or_idle = {
                        let st_peek = h_met.state::<AppState>();
                        let has_tx = st_peek.transfer_meter.active_count() > 0;
                        let win_hidden = h_met
                            .get_webview_window("main")
                            .and_then(|w| w.is_minimized().ok())
                            .unwrap_or(false);
                        !has_tx || win_hidden
                    };
                    if is_hidden_or_idle {
                        interval_ms = interval_ms.max(5000);
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(interval_ms)).await;
                    let st = h_met.state::<AppState>();
                    if st.pipeline.scheduler.is_shutting_down() {
                        break;
                    }
                    let cfg = st.settings.get();
                    let snap = sampler.sample();
                    if let Ok(mut g) = st.last_metrics.lock() {
                        *g = snap.clone();
                    }
                    if cfg.show_footer_metrics {
                        let _ = h_met.emit("system-metrics", &snap);
                    }
                    let summary =
                        crate::activity::compute_unified_summary(&st.db, &st.pipeline, &st.social);
                    let active_jobs = summary.track_running
                        + summary.direct_running
                        + summary.universal_running
                        + summary.social_running
                        + summary.conversion_running
                        + summary.scheduler_running;
                    let pending_jobs = summary.track_pending
                        + summary.track_ready
                        + summary.direct_pending
                        + summary.universal_pending
                        + summary.social_pending
                        + summary.scheduler_queued;
                    let upd = st.updater.get_status().await;
                    let app_update_progress = if upd.state == AppUpdateState::Downloading {
                        Some((upd.downloaded_bytes, upd.total_bytes.unwrap_or(0)))
                    } else {
                        None
                    };
                    let has_open_discovery = st.pipeline.has_open_discovery().await;
                    let tb_state = crate::telemetry::aggregate_taskbar_state(
                        &crate::telemetry::TaskbarQueueInput {
                            active_jobs,
                            pending_jobs,
                            paused_jobs: summary.track_paused,
                            attention_jobs: summary.track_awaiting_approval,
                            failed_jobs: summary.failed_total,
                            completed_jobs: summary.track_completed,
                            has_open_discovery,
                            known_bytes_downloaded: 0,
                            known_bytes_total: 0,
                            app_update_progress,
                        },
                    );
                    if let Some(win) = h_met.get_webview_window("main") {
                        #[cfg(target_os = "windows")]
                        if let Ok(hwnd) = win.hwnd() {
                            tb_met.update(hwnd.0 as isize, tb_state);
                        }
                    }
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
                    emit_tool_update_notifications(&h_deps, &st.db, &st.settings, &st.logs, &full);
                }
            });

            let cleaned_sidecars = crate::folder_icon::cleanup_stale_thumbnail_checksum_sidecars(
                &get_artwork_cache_dir(),
            );
            if cleaned_sidecars > 0 {
                logs.info(
                    "artwork",
                    format!(
                        "Removed {cleaned_sidecars} legacy thumbnail checksum sidecar file(s)."
                    ),
                    "",
                    None,
                );
            }

            logs.info(
                "system",
                format!("{APP_NAME} v{APP_VERSION} started ({COMPANY_NAME})."),
                "",
                None,
            );
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let st = window.state::<AppState>();
                let cfg = st.settings.get();
                let explicit = crate::tray::is_explicit_exit();
                let updater_down = crate::tray::is_updater_shutdown();
                let summary =
                    crate::activity::compute_unified_summary(&st.db, &st.pipeline, &st.social);
                let has_active_work = summary.track_running
                    + summary.track_ready
                    + summary.track_pending
                    + summary.direct_running
                    + summary.direct_pending
                    + summary.universal_running
                    + summary.universal_pending
                    + summary.social_running
                    + summary.social_pending
                    + summary.conversion_running
                    + summary.scheduler_running
                    + summary.scheduler_queued
                    > 0;

                if !explicit
                    && !updater_down
                    && (cfg.minimize_to_tray_on_close_always
                        || (cfg.minimize_to_tray_on_close_active && has_active_work))
                {
                    api.prevent_close();
                    let _ = window.hide();
                    if st.db.get_meta("tray_hint_shown_v1").as_deref() != Some("true") {
                        let _ = st.db.set_meta("tray_hint_shown_v1", "true");
                        let _ = window.app_handle().emit(
                            "notify-event",
                            NotifyEvent {
                                event_key: "tray_hint_v1".to_string(),
                                kind: "attention".to_string(),
                                title: "Running in system tray".to_string(),
                                body: "Downloads continue in the background. Click the tray icon or relaunch the app to reopen.".to_string(),
                                session_id: None,
                                provider: Some("system".to_string()),
                                sound_played_natively: true,
                            },
                        );
                    }
                    return;
                }

                // Clear taskbar indicator before shutting down.
                #[cfg(target_os = "windows")]
                if let Ok(hwnd) = window.hwnd() {
                    st.windows_taskbar.clear(hwnd.0 as isize);
                }

                st.device_connect.stop();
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
            activity_list_page,
            get_system_metrics,
            get_discovery_snapshots,
            get_resource_profile_info,
            apply_resource_profile,
            app_exit_explicit,
            social_resolve_generic_page,
            social_clear_x_session,
            social_open_x_login_window,
            social_enumerate_x_profile,
            social_cancel_x_discovery,
            cancel_dependency_install,
            install_recommended_dependencies,
            get_app_info,
            get_settings,
            save_settings,
            get_activity_summary,
            activity_list,
            activity_list_failed,
            activity_list_history,
            activity_get_details,
            activity_pause,
            activity_resume,
            activity_cancel,
            activity_retry,
            activity_retry_bulk,
            activity_retry_all_failed,
            activity_remove,
            activity_remove_bulk,
            activity_clear_by_status,
            activity_clear_history,
            activity_pause_all,
            activity_cancel_all,
            activity_delete_file,
            get_tutorial_state,
            save_tutorial_state,
            reset_tutorial_state,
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
            queue_direct_audio,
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
            approve_exact_source_audio,
            list_sessions,
            get_session,
            list_recent_jobs,
            list_failed_jobs,
            list_logs,
            clear_logs,
            open_folder,
            open_external_url,
            get_sound_data_uri,
            play_notification_sound,
            import_custom_sound_file,
            restore_notification_defaults_cmd,
            dc_get_status,
            dc_enable,
            dc_disable,
            dc_update_name,
            dc_change_pin,
            dc_set_auto_accept_pairing,
            dc_set_device_auto_accept_downloads,
            dc_pair_device,
            dc_respond_pairing,
            dc_remove_device,
            dc_ping_device,
            dc_send_queue,
            dc_accept_incoming_transfer,
            dc_reject_incoming_transfer,
            dc_clear_transfer_history,
            direct_inspect_url,
            direct_enqueue,
            direct_list_downloads,
            direct_pause,
            direct_cancel,
            direct_retry,
            direct_remove_bulk,
            direct_clear_history,
            universal_inspect_url,
            universal_cancel_discovery,
            universal_write_sidecar,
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
            social_retry_with_authorized_session,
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
            rename_cookie_profile,
            set_cookie_profile_enabled,
            reorder_cookie_profiles,
            browser_cookie_list_profiles,
            browser_cookie_check_running,
            import_social_cookie_file,
            import_social_browser_cookies,
            social_verify_session,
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
