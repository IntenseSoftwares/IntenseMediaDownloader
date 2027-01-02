//! Unified Universal Downloader & Converter job manager.
//!
//! Guarantees:
//! - Separate bounded concurrency for downloads (`download_sem`) vs conversions (`convert_sem`).
//! - Distinct staged lifecycle: InspectingUrl -> ResolvingResource -> Downloading ->
//!   DownloadCompleted -> PreparingConversion -> Converting -> VerifyingOutput -> Completed.
//! - Original source files are NEVER deleted until converted output is verified complete.
//! - Persists every job transition to SQLite (`universal_jobs`) for restart recovery and history.
//! - Clean cancellation and pause support with child-process reaping (`kill_on_drop`).
//! - Reuses existing `universal_resolver`, `direct_dl` filename/HLS utilities, `deps`, and `converter`.

use crate::converter::convert_file;
use crate::converter::registry::{resolve_capability, ConversionOptions};
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::direct_dl::sanitize_download_filename;
use crate::file_detect::{detect_file_format, normalize_format_id};
use crate::logging::ActivityBus;
use crate::models::{
    new_id, utc_now_iso, ConflictPolicy, UniversalJob, UniversalJobKind, UniversalJobStatus,
};
use crate::paths::{get_temp_downloads_dir, make_unique_path};
use crate::settings::AppSettings;
use crate::universal_resolver::{build_safe_http_client, inspect_universal_url, validate_url_safety};
use crate::ytdlp::ControlSignal;
use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, RANGE};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{watch, RwLock, Semaphore};

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type UniversalEmitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UniversalDownloadRequest {
    pub url: String,
    pub destination_dir: Option<String>,
    pub filename_override: Option<String>,
    pub target_format: Option<String>,
    pub convert_after_download: bool,
    pub keep_original: Option<bool>,
    pub delete_temp_on_success: Option<bool>,
    pub conflict_policy: Option<ConflictPolicy>,
    pub variant_index: Option<usize>,
    pub conversion_options: Option<ConversionOptions>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LocalConvertRequest {
    pub input_path: String,
    pub destination_dir: Option<String>,
    pub relative_subpath: Option<String>,
    pub target_format: String,
    pub keep_original: Option<bool>,
    pub conflict_policy: Option<ConflictPolicy>,
    pub conversion_options: Option<ConversionOptions>,
}

#[derive(Clone)]
pub struct UniversalService {
    pub db: Database,
    pub deps: DependencyManager,
    pub logs: ActivityBus,
    download_sem: Arc<RwLock<Arc<Semaphore>>>,
    convert_sem: Arc<RwLock<Arc<Semaphore>>>,
    controls: Arc<RwLock<HashMap<String, watch::Sender<ControlSignal>>>>,
    emitter: Arc<std::sync::RwLock<Option<UniversalEmitter>>>,
    transfer_meter: Arc<std::sync::RwLock<Option<crate::telemetry::AppTransferMeter>>>,
}

impl UniversalService {
    pub fn new(db: Database, deps: DependencyManager, logs: ActivityBus) -> Self {
        Self {
            db,
            deps,
            logs,
            download_sem: Arc::new(RwLock::new(Arc::new(Semaphore::new(3)))),
            convert_sem: Arc::new(RwLock::new(Arc::new(Semaphore::new(2)))),
            controls: Arc::new(RwLock::new(HashMap::new())),
            emitter: Arc::new(std::sync::RwLock::new(None)),
            transfer_meter: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    pub fn attach_transfer_meter(&self, meter: crate::telemetry::AppTransferMeter) {
        if let Ok(mut g) = self.transfer_meter.write() {
            *g = Some(meter);
        }
    }

    fn meter(&self) -> Option<crate::telemetry::AppTransferMeter> {
        self.transfer_meter.read().ok().and_then(|g| g.clone())
    }

    pub fn set_emitter(&self, emitter: UniversalEmitter) {
        if let Ok(mut g) = self.emitter.write() {
            *g = Some(emitter);
        }
    }

    pub async fn sync_limits(&self, settings: &AppSettings) {
        let dl_lim = settings.concurrency.clamp(1, 12);
        let cv_lim = settings.max_concurrent_conversions.clamp(1, 6);
        *self.download_sem.write().await = Arc::new(Semaphore::new(dl_lim));
        *self.convert_sem.write().await = Arc::new(Semaphore::new(cv_lim));
    }

    pub fn reconcile_on_startup(&self) -> Result<usize, String> {
        self.db.reconcile_interrupted_universal_jobs()
    }

    fn emit(&self, job: &UniversalJob) {
        let _ = self.db.save_universal_job(job);
        if let Ok(g) = self.emitter.read() {
            if let Some(ref e) = *g {
                if let Ok(v) = serde_json::to_value(job) {
                    e("universal-job-updated", v);
                }
            }
        }
    }

    pub async fn enqueue_download(
        &self,
        req: UniversalDownloadRequest,
        settings: AppSettings,
    ) -> Result<UniversalJob, String> {
        let url = req.url.trim().trim_matches('"').to_string();
        if url.is_empty() {
            return Err("URL is empty.".to_string());
        }
        // Prevent duplicate active jobs for the same URL + target format
        let desired_fmt = req
            .target_format
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(normalize_format_id);
        let active_dup = self
            .db
            .list_universal_jobs(200)
            .into_iter()
            .find(|j| {
                j.source == url
                    && j.target_format == desired_fmt
                    && matches!(
                        j.status,
                        UniversalJobStatus::Pending
                            | UniversalJobStatus::InspectingUrl
                            | UniversalJobStatus::ResolvingResource
                            | UniversalJobStatus::Downloading
                            | UniversalJobStatus::DownloadCompleted
                            | UniversalJobStatus::PreparingConversion
                            | UniversalJobStatus::Converting
                            | UniversalJobStatus::VerifyingOutput
                    )
            });
        if let Some(existing) = active_dup {
            return Ok(existing);
        }

        let dest_dir = req
            .destination_dir
            .filter(|d| !d.trim().is_empty())
            .or_else(|| {
                (!settings.universal_default_dest.trim().is_empty())
                    .then(|| settings.universal_default_dest.clone())
            })
            .unwrap_or_else(|| settings.output_dir.clone());
        let initial_name = req
            .filename_override
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|n| sanitize_download_filename(n, "download", None))
            .unwrap_or_else(|| {
                url::Url::parse(&url)
                    .ok()
                    .and_then(|u| u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)))
                    .filter(|s| !s.is_empty())
                    .map(|n| sanitize_download_filename(&n, "download", None))
                    .unwrap_or_else(|| "download".to_string())
            });
        let now = utc_now_iso();
        let opts_json = req
            .conversion_options
            .as_ref()
            .and_then(|o| serde_json::to_string(o).ok());
        let job = UniversalJob {
            id: new_id("ujob"),
            kind: UniversalJobKind::DirectUrl,
            source: url,
            final_url: None,
            filename: initial_name,
            destination_dir: dest_dir,
            relative_subpath: None,
            detected_format: None,
            detected_category: None,
            detected_mime: None,
            target_format: desired_fmt,
            convert_after_download: req.convert_after_download,
            keep_original: req.keep_original.unwrap_or(settings.universal_keep_original),
            delete_temp_on_success: req
                .delete_temp_on_success
                .unwrap_or(settings.universal_delete_temp),
            conflict_policy: req.conflict_policy.unwrap_or(settings.conflict_policy),
            variant_index: req.variant_index,
            variant_label: None,
            is_live: false,
            total_bytes: None,
            downloaded_bytes: 0,
            accepts_ranges: false,
            download_progress: 0.0,
            conversion_progress: None,
            speed_text: String::new(),
            eta_text: String::new(),
            status: UniversalJobStatus::Pending,
            tool_used: None,
            mode_note: None,
            temp_path: None,
            original_path: None,
            output_path: None,
            warnings: Vec::new(),
            error_message: None,
            retries_used: 0,
            conversion_options_json: opts_json,
            created_at: now.clone(),
            updated_at: now,
        };
        self.emit(&job);
        let svc = self.clone();
        let j_bg = job.clone();
        tokio::spawn(async move {
            svc.execute_download_job(j_bg, settings).await;
        });
        Ok(job)
    }

    pub async fn enqueue_local_convert(
        &self,
        req: LocalConvertRequest,
        settings: AppSettings,
    ) -> Result<UniversalJob, String> {
        let src = PathBuf::from(req.input_path.trim());
        if !src.is_file() {
            return Err(format!("Input file does not exist: {}", src.display()));
        }
        let detected = detect_file_format(&src, None)?;
        let target_fmt = normalize_format_id(&req.target_format);
        let conv_tools = self.deps.resolve_converter_tools(&settings);
        let cap = resolve_capability(&detected.format, &target_fmt, &conv_tools).ok_or_else(|| {
            format!(
                "Cannot convert {} ({}) to {}.",
                detected.display_name,
                detected.format.to_uppercase(),
                target_fmt.to_uppercase()
            )
        })?;
        if !cap.available {
            return Err(format!(
                "Conversion {} → {} requires {} which is not installed or configured.",
                detected.format.to_uppercase(),
                target_fmt.to_uppercase(),
                cap.required_tool_label
            ));
        }

        let dest_dir = req
            .destination_dir
            .filter(|d| !d.trim().is_empty())
            .or_else(|| {
                src.parent().map(|p| p.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| settings.output_dir.clone());
        let file_name = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let size = std::fs::metadata(&src).map(|m| m.len()).ok();
        let now = utc_now_iso();
        let opts_json = req
            .conversion_options
            .as_ref()
            .and_then(|o| serde_json::to_string(o).ok());

        let job = UniversalJob {
            id: new_id("ujob"),
            kind: UniversalJobKind::LocalConvert,
            source: src.to_string_lossy().to_string(),
            final_url: None,
            filename: file_name,
            destination_dir: dest_dir,
            relative_subpath: req.relative_subpath,
            detected_format: Some(detected.format.clone()),
            detected_category: Some(detected.category.as_str().to_string()),
            detected_mime: Some(detected.mime.clone()),
            target_format: Some(target_fmt),
            convert_after_download: true,
            keep_original: req.keep_original.unwrap_or(true), // Local source is preserved by default!
            delete_temp_on_success: true,
            conflict_policy: req.conflict_policy.unwrap_or(ConflictPolicy::Rename),
            variant_index: None,
            variant_label: None,
            is_live: false,
            total_bytes: size,
            downloaded_bytes: size.unwrap_or(0),
            accepts_ranges: false,
            download_progress: 100.0,
            conversion_progress: None,
            speed_text: String::new(),
            eta_text: String::new(),
            status: UniversalJobStatus::PreparingConversion,
            tool_used: Some(cap.required_tool),
            mode_note: None,
            temp_path: None,
            original_path: Some(src.to_string_lossy().to_string()),
            output_path: None,
            warnings: detected.notes,
            error_message: None,
            retries_used: 0,
            conversion_options_json: opts_json,
            created_at: now.clone(),
            updated_at: now,
        };
        self.emit(&job);
        let svc = self.clone();
        let j_bg = job.clone();
        tokio::spawn(async move {
            svc.execute_local_convert_job(j_bg, settings).await;
        });
        Ok(job)
    }

    pub async fn pause_or_cancel(&self, id: &str, pause: bool) {
        if let Some(tx) = self.controls.read().await.get(id) {
            let _ = tx.send(if pause {
                ControlSignal::Paused
            } else {
                ControlSignal::Cancelled
            });
        }
    }

    pub async fn pause_all(&self) {
        let ctrls = self.controls.read().await;
        for tx in ctrls.values() {
            let _ = tx.send(ControlSignal::Paused);
        }
    }

    pub async fn retry(&self, id: &str, settings: AppSettings) -> Result<UniversalJob, String> {
        if self.controls.read().await.contains_key(id) {
            return Err("Job is already active.".to_string());
        }
        let mut job = self
            .db
            .get_universal_job(id)
            .ok_or_else(|| "Universal job not found.".to_string())?;
        job.error_message = None;
        job.speed_text.clear();
        job.eta_text.clear();
        job.conversion_progress = None;
        job.updated_at = utc_now_iso();
        let svc = self.clone();
        if job.kind == UniversalJobKind::LocalConvert {
            job.status = UniversalJobStatus::PreparingConversion;
            self.emit(&job);
            let j_bg = job.clone();
            tokio::spawn(async move {
                svc.execute_local_convert_job(j_bg, settings).await;
            });
        } else {
            job.status = UniversalJobStatus::Pending;
            self.emit(&job);
            let j_bg = job.clone();
            tokio::spawn(async move {
                svc.execute_download_job(j_bg, settings).await;
            });
        }
        Ok(job)
    }

    pub async fn remove_bulk(&self, ids: Vec<String>) -> Result<usize, String> {
        let active: HashSet<String> = self.controls.read().await.keys().cloned().collect();
        let safe: Vec<String> = ids.into_iter().filter(|id| !active.contains(id)).collect();
        self.db.delete_universal_jobs_bulk(&safe)
    }

    pub async fn clear_history(&self) -> Result<usize, String> {
        self.db
            .clear_universal_jobs_by_status(&["completed", "failed", "cancelled"])
    }

    pub async fn execute_local_convert_job(&self, mut job: UniversalJob, settings: AppSettings) {
        let (tx, rx) = watch::channel(ControlSignal::Running);
        self.controls.write().await.insert(job.id.clone(), tx);

        let sem = self.convert_sem.read().await.clone();
        let permit = tokio::select! {
            p = sem.acquire_owned() => p.ok(),
            _ = wait_for_cancel(rx.clone()) => None,
        };
        let Some(_permit) = permit else {
            self.controls.write().await.remove(&job.id);
            job.status = UniversalJobStatus::Cancelled;
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        };

        let opts = job
            .conversion_options_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<ConversionOptions>(s).ok())
            .unwrap_or_else(ConversionOptions::sensible_default);
        let target_fmt = job.target_format.clone().unwrap_or_default();
        let src_path = PathBuf::from(&job.source);
        let final_dest = resolve_output_path(
            &job.destination_dir,
            job.relative_subpath.as_deref(),
            &job.filename,
            &target_fmt,
            job.conflict_policy,
            &src_path,
        );
        if job.conflict_policy == ConflictPolicy::Skip && final_dest.exists() && final_dest != src_path {
            self.controls.write().await.remove(&job.id);
            job.output_path = Some(final_dest.to_string_lossy().to_string());
            job.status = UniversalJobStatus::Completed;
            job.conversion_progress = Some(100.0);
            job.mode_note = Some("Skipped (output file already exists)".into());
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        }

        let stage_out = make_temp_stage_path(&job.id, &target_fmt);
        job.temp_path = Some(stage_out.to_string_lossy().to_string());
        job.status = UniversalJobStatus::Converting;
        job.updated_at = utc_now_iso();
        self.emit(&job);

        let tools = self.deps.resolve_converter_tools(&settings);
        let svc_cb = self.clone();
        let job_snap = Arc::new(tokio::sync::Mutex::new(job.clone()));
        let js_cb = job_snap.clone();
        let on_prog = Arc::new(move |pct: f64, speed: String| {
            if let Ok(mut g) = js_cb.try_lock() {
                g.conversion_progress = (pct >= 0.0).then_some(pct);
                if !speed.is_empty() {
                    g.speed_text = speed;
                }
                g.updated_at = utc_now_iso();
                svc_cb.emit(&g);
            }
        });

        let result = convert_file(&src_path, &stage_out, &target_fmt, &opts, &tools, rx, on_prog).await;
        self.controls.write().await.remove(&job.id);

        match result {
            Ok(outcome) => {
                job.status = UniversalJobStatus::VerifyingOutput;
                job.updated_at = utc_now_iso();
                self.emit(&job);

                if let Err(e) = move_file_verified(&stage_out, &final_dest, job.conflict_policy) {
                    let _ = std::fs::remove_file(&stage_out);
                    job.status = UniversalJobStatus::Failed;
                    job.error_message = Some(format!("Failed moving verified output: {e}"));
                } else {
                    job.temp_path = None;
                    job.output_path = Some(final_dest.to_string_lossy().to_string());
                    job.tool_used = Some(outcome.tool_used);
                    job.mode_note = Some(outcome.mode_note);
                    for w in outcome.warnings {
                        if !job.warnings.contains(&w) {
                            job.warnings.push(w);
                        }
                    }
                    job.conversion_progress = Some(100.0);
                    job.speed_text.clear();
                    job.status = UniversalJobStatus::Completed;
                    job.error_message = None;
                    self.logs.info(
                        "converter",
                        format!("Converted '{}' → '{}'", job.filename, final_dest.display()),
                        "",
                        Some(job.id.clone()),
                    );
                }
            }
            Err(r) if r == "__CANCELLED__" => {
                let _ = std::fs::remove_file(&stage_out);
                job.temp_path = None;
                job.speed_text.clear();
                job.status = UniversalJobStatus::Cancelled;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&stage_out);
                job.temp_path = None;
                job.speed_text.clear();
                job.status = UniversalJobStatus::Failed;
                job.error_message = Some(e.clone());
                self.logs.error(
                    "converter",
                    format!("Conversion failed for '{}'", job.filename),
                    e,
                    Some(job.id.clone()),
                );
            }
        }
        job.updated_at = utc_now_iso();
        self.emit(&job);
    }

    pub async fn execute_download_job(&self, mut job: UniversalJob, settings: AppSettings) {
        let (tx, rx) = watch::channel(ControlSignal::Running);
        self.controls.write().await.insert(job.id.clone(), tx);

        // Acquire bounded download concurrency permit
        let dl_sem = self.download_sem.read().await.clone();
        let dl_permit = tokio::select! {
            p = dl_sem.acquire_owned() => p.ok(),
            _ = wait_for_cancel(rx.clone()) => None,
        };
        let Some(dl_permit) = dl_permit else {
            self.controls.write().await.remove(&job.id);
            job.status = UniversalJobStatus::Cancelled;
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        };

        // Stage 1: Inspect URL
        job.status = UniversalJobStatus::InspectingUrl;
        job.updated_at = utc_now_iso();
        self.emit(&job);
        let tools = self.deps.resolve_all_paths(&settings);
        let inspect_res = inspect_universal_url(
            &job.source,
            &tools,
            settings.network_timeout_seconds,
            settings.universal_allow_local_network,
        )
        .await;
        let info = match inspect_res {
            Ok(i) => i,
            Err(e) => {
                drop(dl_permit);
                self.controls.write().await.remove(&job.id);
                job.status = UniversalJobStatus::Failed;
                job.error_message = Some(e);
                job.updated_at = utc_now_iso();
                self.emit(&job);
                return;
            }
        };

        if info.kind == "specialized" {
            drop(dl_permit);
            self.controls.write().await.remove(&job.id);
            job.status = UniversalJobStatus::Failed;
            job.error_message = Some(
                "This Spotify/YouTube link must be downloaded through the specialized Dashboard pipeline."
                    .into(),
            );
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        }
        if info.kind == "webpage" {
            drop(dl_permit);
            self.controls.write().await.remove(&job.id);
            job.status = UniversalJobStatus::Failed;
            job.error_message = Some(
                "URL is an HTML webpage. Click Inspect first and choose the specific downloadable resources you want."
                    .into(),
            );
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        }
        if info.kind == "encrypted_unsupported" {
            drop(dl_permit);
            self.controls.write().await.remove(&job.id);
            job.status = UniversalJobStatus::Failed;
            job.error_message = Some(info.error.unwrap_or_else(|| "DRM/encrypted stream is unsupported.".into()));
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        }

        // Enforce optional max download size cap before downloading
        let max_bytes = (settings.universal_max_download_mb > 0)
            .then_some(settings.universal_max_download_mb.saturating_mul(1024 * 1024));
        if let (Some(limit), Some(len)) = (max_bytes, info.content_length) {
            if len > limit {
                drop(dl_permit);
                self.controls.write().await.remove(&job.id);
                job.status = UniversalJobStatus::Failed;
                job.error_message = Some(format!(
                    "File size ({:.1} MB) exceeds configured max download limit ({} MB).",
                    len as f64 / (1024.0 * 1024.0),
                    settings.universal_max_download_mb
                ));
                job.updated_at = utc_now_iso();
                self.emit(&job);
                return;
            }
        }

        // Stage 2: Resolve resource metadata & destination path
        job.status = UniversalJobStatus::ResolvingResource;
        job.final_url = Some(info.final_url.clone());
        job.content_length_update(&info);
        if let Some(ref d) = info.detected {
            job.detected_format = Some(d.format.clone());
            job.detected_category = Some(d.category.as_str().to_string());
            job.detected_mime = Some(d.mime.clone());
        }
        if job.filename == "download" || !job.filename.contains('.') {
            job.filename = info.filename.clone();
        }
        job.kind = match info.kind.as_str() {
            "hls_master" | "hls_media" => UniversalJobKind::Hls,
            "generic_media" => UniversalJobKind::GenericMedia,
            _ => UniversalJobKind::DirectUrl,
        };
        let chosen_variant = if job.kind == UniversalJobKind::Hls && !info.variants.is_empty() {
            job.variant_index
                .and_then(|idx| info.variants.iter().find(|v| v.index == idx))
                .or_else(|| info.variants.first())
                .cloned()
        } else {
            None
        };
        if let Some(ref v) = chosen_variant {
            job.final_url = Some(v.url.clone());
            job.variant_label = Some(v.label.clone());
        }
        job.is_live = info.is_live;
        job.updated_at = utc_now_iso();
        self.emit(&job);

        let needs_convert = job.convert_after_download
            && job.target_format.as_deref().is_some_and(|tf| {
                !tf.is_empty()
                    && job
                        .detected_format
                        .as_deref()
                        .is_none_or(|df| normalize_format_id(df) != normalize_format_id(tf))
            });

        let dest_dir = PathBuf::from(&job.destination_dir);
        let _ = std::fs::create_dir_all(&dest_dir);
        let staged_dl_path = if needs_convert {
            let stage_dir = get_temp_downloads_dir().join("universal_stage");
            let _ = std::fs::create_dir_all(&stage_dir);
            stage_dir.join(format!("{}_{}", job.id, job.filename))
        } else {
            let p = dest_dir.join(&job.filename);
            if p.exists() && job.conflict_policy == ConflictPolicy::Skip {
                drop(dl_permit);
                self.controls.write().await.remove(&job.id);
                job.output_path = Some(p.to_string_lossy().to_string());
                job.status = UniversalJobStatus::Completed;
                job.download_progress = 100.0;
                job.mode_note = Some("Skipped (file already exists)".into());
                job.updated_at = utc_now_iso();
                self.emit(&job);
                return;
            }
            if p.exists() && job.conflict_policy == ConflictPolicy::Rename {
                make_unique_path(&p)
            } else {
                p
            }
        };

        // Stage 3: Downloading
        job.status = UniversalJobStatus::Downloading;
        job.temp_path = Some(format!("{}.part", staged_dl_path.to_string_lossy()));
        job.updated_at = utc_now_iso();
        self.emit(&job);

        let dl_result = match job.kind {
            UniversalJobKind::Hls => {
                download_hls_universal(&mut job, &staged_dl_path, &settings, &tools, rx.clone(), self.clone()).await
            }
            UniversalJobKind::GenericMedia => {
                download_ytdlp_generic(&mut job, &staged_dl_path, &tools, rx.clone(), self.clone()).await
            }
            _ => {
                download_http_universal(&mut job, &staged_dl_path, &settings, max_bytes, rx.clone(), self.clone()).await
            }
        };

        // Release download slot immediately once download completes so other downloads proceed
        // even while conversion waits/runs on `convert_sem`!
        drop(dl_permit);

        let downloaded_file = match dl_result {
            Ok(p) => p,
            Err(r) if r == "__PAUSED__" => {
                self.controls.write().await.remove(&job.id);
                job.status = UniversalJobStatus::Paused;
                job.speed_text.clear();
                job.eta_text.clear();
                job.updated_at = utc_now_iso();
                self.emit(&job);
                return;
            }
            Err(r) if r == "__CANCELLED__" => {
                self.controls.write().await.remove(&job.id);
                if let Some(ref tp) = job.temp_path {
                    let _ = std::fs::remove_file(tp);
                }
                let _ = std::fs::remove_file(&staged_dl_path);
                job.status = UniversalJobStatus::Cancelled;
                job.speed_text.clear();
                job.eta_text.clear();
                job.updated_at = utc_now_iso();
                self.emit(&job);
                return;
            }
            Err(e) => {
                self.controls.write().await.remove(&job.id);
                job.status = UniversalJobStatus::Failed;
                job.speed_text.clear();
                job.eta_text.clear();
                job.error_message = Some(e);
                job.updated_at = utc_now_iso();
                self.emit(&job);
                return;
            }
        };

        // Stage 4: Download completed & verify real signature
        job.status = UniversalJobStatus::DownloadCompleted;
        job.download_progress = 100.0;
        job.speed_text.clear();
        job.eta_text.clear();
        job.temp_path = needs_convert.then(|| downloaded_file.to_string_lossy().to_string());
        if let Ok(real_det) = detect_file_format(&downloaded_file, job.detected_mime.as_deref()) {
            job.detected_format = Some(real_det.format.clone());
            job.detected_category = Some(real_det.category.as_str().to_string());
            job.detected_mime = Some(real_det.mime.clone());
            for n in real_det.notes {
                if !job.warnings.contains(&n) {
                    job.warnings.push(n);
                }
            }
        }
        job.updated_at = utc_now_iso();
        self.emit(&job);

        if !needs_convert {
            self.controls.write().await.remove(&job.id);
            job.output_path = Some(downloaded_file.to_string_lossy().to_string());
            job.original_path = Some(downloaded_file.to_string_lossy().to_string());
            job.status = UniversalJobStatus::Completed;
            job.temp_path = None;
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        }

        // Stage 5: Preparing conversion (wait for bounded `convert_sem` permit)
        let target_fmt = job.target_format.clone().unwrap_or_default();
        if job.detected_format.as_deref().is_some_and(|df| normalize_format_id(df) == normalize_format_id(&target_fmt)) {
            // Actual downloaded file already matches requested format!
            let final_dest = resolve_output_path(&job.destination_dir, None, &job.filename, &target_fmt, job.conflict_policy, &downloaded_file);
            let _ = move_file_verified(&downloaded_file, &final_dest, job.conflict_policy);
            self.controls.write().await.remove(&job.id);
            job.output_path = Some(final_dest.to_string_lossy().to_string());
            job.mode_note = Some("Source already matched requested format (no conversion needed).".into());
            job.temp_path = None;
            job.status = UniversalJobStatus::Completed;
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        }

        job.status = UniversalJobStatus::PreparingConversion;
        job.updated_at = utc_now_iso();
        self.emit(&job);

        let cv_sem = self.convert_sem.read().await.clone();
        let cv_permit = tokio::select! {
            p = cv_sem.acquire_owned() => p.ok(),
            _ = wait_for_cancel(rx.clone()) => None,
        };
        let Some(_cv_permit) = cv_permit else {
            self.controls.write().await.remove(&job.id);
            job.status = UniversalJobStatus::Cancelled;
            job.updated_at = utc_now_iso();
            self.emit(&job);
            return;
        };

        let opts = job
            .conversion_options_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<ConversionOptions>(s).ok())
            .unwrap_or_else(ConversionOptions::sensible_default);
        let stage_out = make_temp_stage_path(&job.id, &target_fmt);
        let conv_tools = self.deps.resolve_converter_tools(&settings);

        job.status = UniversalJobStatus::Converting;
        job.updated_at = utc_now_iso();
        self.emit(&job);

        let svc_cb = self.clone();
        let job_snap = Arc::new(tokio::sync::Mutex::new(job.clone()));
        let js_cb = job_snap.clone();
        let on_prog = Arc::new(move |pct: f64, speed: String| {
            if let Ok(mut g) = js_cb.try_lock() {
                g.conversion_progress = (pct >= 0.0).then_some(pct);
                if !speed.is_empty() {
                    g.speed_text = speed;
                }
                g.updated_at = utc_now_iso();
                svc_cb.emit(&g);
            }
        });

        let conv_res = convert_file(&downloaded_file, &stage_out, &target_fmt, &opts, &conv_tools, rx, on_prog).await;
        self.controls.write().await.remove(&job.id);

        match conv_res {
            Ok(outcome) => {
                job.status = UniversalJobStatus::VerifyingOutput;
                job.updated_at = utc_now_iso();
                self.emit(&job);

                let final_dest = resolve_output_path(&job.destination_dir, None, &job.filename, &target_fmt, job.conflict_policy, &downloaded_file);
                if let Err(e) = move_file_verified(&stage_out, &final_dest, job.conflict_policy) {
                    let _ = std::fs::remove_file(&stage_out);
                    job.status = UniversalJobStatus::Failed;
                    job.error_message = Some(format!("Failed moving verified output: {e}"));
                } else {
                    // Only handle/remove original source AFTER verified output is safely at final_dest!
                    if job.keep_original {
                        let orig_dest = dest_dir.join(&job.filename);
                        let saved_orig = if orig_dest.exists() && job.conflict_policy == ConflictPolicy::Rename {
                            make_unique_path(&orig_dest)
                        } else {
                            orig_dest
                        };
                        if move_file_verified(&downloaded_file, &saved_orig, job.conflict_policy).is_ok() {
                            job.original_path = Some(saved_orig.to_string_lossy().to_string());
                        }
                    } else if job.delete_temp_on_success {
                        let _ = std::fs::remove_file(&downloaded_file);
                        job.original_path = None;
                    } else {
                        job.original_path = Some(downloaded_file.to_string_lossy().to_string());
                    }
                    job.temp_path = None;
                    job.output_path = Some(final_dest.to_string_lossy().to_string());
                    job.tool_used = Some(outcome.tool_used);
                    job.mode_note = Some(outcome.mode_note);
                    for w in outcome.warnings {
                        if !job.warnings.contains(&w) {
                            job.warnings.push(w);
                        }
                    }
                    job.conversion_progress = Some(100.0);
                    job.speed_text.clear();
                    job.status = UniversalJobStatus::Completed;
                    job.error_message = None;
                }
            }
            Err(r) if r == "__CANCELLED__" => {
                let _ = std::fs::remove_file(&stage_out);
                job.status = UniversalJobStatus::Cancelled;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&stage_out);
                // Preserve the downloaded original on conversion failure so user doesn't lose data!
                job.original_path = Some(downloaded_file.to_string_lossy().to_string());
                job.status = UniversalJobStatus::Failed;
                job.error_message = Some(format!(
                    "Download succeeded, but conversion failed: {e}. Original file preserved at '{}'.",
                    downloaded_file.display()
                ));
            }
        }
        job.updated_at = utc_now_iso();
        self.emit(&job);
    }
}

trait JobInspectUpdate {
    fn content_length_update(&mut self, info: &crate::universal_resolver::UniversalInspectResult);
}
impl JobInspectUpdate for UniversalJob {
    fn content_length_update(&mut self, info: &crate::universal_resolver::UniversalInspectResult) {
        self.total_bytes = info.content_length;
        self.accepts_ranges = info.accepts_ranges;
    }
}

async fn wait_for_cancel(mut rx: watch::Receiver<ControlSignal>) {
    loop {
        if matches!(*rx.borrow(), ControlSignal::Cancelled | ControlSignal::Paused) {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

fn make_temp_stage_path(job_id: &str, out_ext: &str) -> PathBuf {
    let dir = get_temp_downloads_dir().join("universal_stage");
    let _ = std::fs::create_dir_all(&dir);
    let clean_ext = out_ext.trim_start_matches('.').to_lowercase();
    dir.join(format!("{job_id}_converted.{clean_ext}"))
}

fn resolve_output_path(
    dest_dir: &str,
    relative_subpath: Option<&str>,
    source_filename: &str,
    target_fmt: &str,
    conflict_policy: ConflictPolicy,
    source_path: &Path,
) -> PathBuf {
    let mut base = PathBuf::from(dest_dir);
    if let Some(rel) = relative_subpath.filter(|s| !s.trim().is_empty()) {
        // Safely guard relative subpath against traversal
        for comp in Path::new(&rel.replace('\\', "/")).components() {
            if let std::path::Component::Normal(c) = comp {
                base.push(c);
            }
        }
    }
    let stem = {
        let lower = source_filename.to_lowercase();
        let mut s = source_filename;
        for c in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"] {
            if lower.ends_with(c) {
                s = &source_filename[..source_filename.len() - c.len()];
                break;
            }
        }
        if s.len() == source_filename.len() {
            s.rsplit_once('.').map(|(a, _)| a).unwrap_or(source_filename)
        } else {
            s
        }
    };
    let clean_name = sanitize_download_filename(stem, "converted", Some(target_fmt));
    let mut candidate = base.join(clean_name);
    if candidate == source_path || (candidate.exists() && conflict_policy == ConflictPolicy::Rename) {
        candidate = make_unique_path(&candidate);
    }
    candidate
}

fn move_file_verified(src: &Path, dst: &Path, policy: ConflictPolicy) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if dst.exists() && policy == ConflictPolicy::Overwrite {
        let _ = std::fs::remove_file(dst);
    }
    if std::fs::rename(src, dst).is_err() {
        std::fs::copy(src, dst).map_err(|e| e.to_string())?;
        let src_len = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
        let dst_len = std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0);
        if dst_len != src_len || dst_len == 0 {
            return Err("Output verification size mismatch after move.".into());
        }
        let _ = std::fs::remove_file(src);
    }
    Ok(())
}

async fn download_http_universal(
    job: &mut UniversalJob,
    target_path: &Path,
    settings: &AppSettings,
    max_bytes: Option<u64>,
    mut control: watch::Receiver<ControlSignal>,
    svc: UniversalService,
) -> Result<PathBuf, String> {
    let url_str = job.final_url.clone().unwrap_or_else(|| job.source.clone());
    validate_url_safety(&url_str, settings.universal_allow_local_network)?;
    let client = build_safe_http_client(
        settings.network_timeout_seconds.max(60),
        settings.universal_allow_local_network,
    );
    let part_path = PathBuf::from(format!("{}.part", target_path.to_string_lossy()));
    job.temp_path = Some(part_path.to_string_lossy().to_string());
    let max_attempts = 1 + settings.max_retries;
    let mut last_err = String::new();

    for attempt in 1..=max_attempts {
        if matches!(*control.borrow(), ControlSignal::Paused) {
            return Err("__PAUSED__".into());
        }
        if matches!(*control.borrow(), ControlSignal::Cancelled) {
            return Err("__CANCELLED__".into());
        }
        job.retries_used = attempt - 1;

        let existing_len = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        let mut req = client.get(&url_str);
        // Verified Pixiv CDN hosts require a Referer header; NEVER forward session cookies to CDNs.
        if crate::art_gallery::is_pximg_cdn_host(&url_str) {
            req = req.header(reqwest::header::REFERER, "https://www.pixiv.net/");
        }
        if existing_len > 0 && job.accepts_ranges {
            req = req.header(RANGE, format!("bytes={existing_len}-"));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("Request failed: {e}");
                if attempt < max_attempts {
                    tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                    continue;
                }
                break;
            }
        };
        let code = resp.status().as_u16();
        if !(code == 200 || code == 206) {
            last_err = format!("Server returned HTTP {code}");
            if code >= 500 && attempt < max_attempts {
                tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                continue;
            }
            break;
        }

        let resuming = code == 206 && existing_len > 0;
        if let Some(cl) = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
        {
            job.total_bytes = Some(if resuming { existing_len + cl } else { cl });
        }

        let mut file = if resuming {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .await
                .map_err(|e| e.to_string())?
        } else {
            tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| e.to_string())?
        };
        let chunk_buf_bytes = settings.stream_chunk_kb.clamp(16, 512) * 1024;
        let mut write_buf: Vec<u8> = Vec::with_capacity(chunk_buf_bytes);
        let _tx_guard = svc.meter().map(|m| m.begin_transfer());
        let mut downloaded = if resuming { existing_len } else { 0 };
        let start = Instant::now();
        let mut last_emit = Instant::now();
        let emit_interval = Duration::from_millis(settings.ui_refresh_interval_ms.clamp(150, 1000));
        let mut stream = resp.bytes_stream();
        let mut failed_mid = false;

        loop {
            tokio::select! {
                changed = control.changed() => {
                    if changed.is_ok() {
                        let sig = control.borrow().clone();
                        match sig {
                            ControlSignal::Paused => {
                                if !write_buf.is_empty() {
                                    let _ = file.write_all(&write_buf).await;
                                    write_buf.clear();
                                }
                                let _ = file.flush().await;
                                return Err("__PAUSED__".into());
                            }
                            ControlSignal::Cancelled => { drop(file); return Err("__CANCELLED__".into()); }
                            ControlSignal::Running => {}
                        }
                    }
                }
                chunk = stream.next() => {
                    match chunk {
                        Some(Ok(bytes)) => {
                            if let Some(limit) = max_bytes {
                                if downloaded + bytes.len() as u64 > limit {
                                    drop(file);
                                    let _ = std::fs::remove_file(&part_path);
                                    return Err(format!("Download aborted: exceeded configured limit of {} MB.", limit / (1024 * 1024)));
                                }
                            }
                            write_buf.extend_from_slice(&bytes);
                            if write_buf.len() >= chunk_buf_bytes {
                                file.write_all(&write_buf).await.map_err(|e| e.to_string())?;
                                write_buf.clear();
                            }
                            let n = bytes.len() as u64;
                            downloaded += n;
                            if let Some(m) = svc.meter() {
                                m.add_download_bytes(n);
                            }
                            if last_emit.elapsed() >= emit_interval {
                                let elapsed = start.elapsed().as_secs_f64().max(0.05);
                                let bps = ((downloaded - if resuming { existing_len } else { 0 }) as f64) / elapsed;
                                job.downloaded_bytes = downloaded;
                                job.speed_text = fmt_speed(bps);
                                if let Some(tot) = job.total_bytes.filter(|&t| t > 0) {
                                    job.download_progress = (downloaded as f64 / tot as f64 * 100.0).clamp(0.0, 99.9);
                                    if bps > 0.0 && tot > downloaded {
                                        job.eta_text = fmt_eta((tot - downloaded) as f64 / bps);
                                    }
                                }
                                job.updated_at = utc_now_iso();
                                svc.emit(job);
                                last_emit = Instant::now();
                            }
                        }
                        Some(Err(e)) => {
                            if !write_buf.is_empty() {
                                let _ = file.write_all(&write_buf).await;
                                write_buf.clear();
                            }
                            last_err = format!("Stream interrupted: {e}");
                            failed_mid = true;
                            break;
                        }
                        None => {
                            if !write_buf.is_empty() {
                                file.write_all(&write_buf).await.map_err(|e| e.to_string())?;
                                write_buf.clear();
                            }
                            break;
                        }
                    }
                }
            }
        }
        let _ = file.flush().await;
        drop(file);

        if failed_mid {
            if attempt < max_attempts {
                tokio::time::sleep(Duration::from_secs(attempt as u64)).await;
                continue;
            }
            break;
        }
        if let Some(expected) = job.total_bytes {
            if downloaded < expected {
                last_err = format!("Incomplete download: got {downloaded} of {expected} bytes.");
                if attempt < max_attempts {
                    continue;
                }
                return Err(last_err);
            }
        }
        if downloaded == 0 {
            let _ = std::fs::remove_file(&part_path);
            return Err("Downloaded file is empty (0 bytes).".into());
        }
        move_file_verified(&part_path, target_path, ConflictPolicy::Overwrite)?;
        job.downloaded_bytes = downloaded;
        job.download_progress = 100.0;
        return Ok(target_path.to_path_buf());
    }
    Err(if last_err.is_empty() {
        "Download failed.".into()
    } else {
        last_err
    })
}

async fn download_hls_universal(
    job: &mut UniversalJob,
    target_path: &Path,
    _settings: &AppSettings,
    tools: &crate::deps::ToolPaths,
    mut control: watch::Receiver<ControlSignal>,
    svc: UniversalService,
) -> Result<PathBuf, String> {
    let ffmpeg = tools
        .ffmpeg
        .as_ref()
        .ok_or_else(|| "FFmpeg not found. Install it in Settings → Updates & Dependencies.".to_string())?;
    let url = job.final_url.clone().unwrap_or_else(|| job.source.clone());
    if let Some(parent) = target_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut cmd = Command::new(ffmpeg);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["-hide_banner", "-loglevel", "warning", "-y", "-progress", "pipe:1", "-i", &url, "-c", "copy"]);
    let ext = target_path.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_lowercase();
    if ext == "mp4" || ext == "m4a" {
        cmd.args(["-bsf:a", "aac_adtstoasc", "-movflags", "+faststart"]);
    }
    cmd.arg(target_path).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("Failed spawning FFmpeg: {e}"))?;
    let stdout = child.stdout.take();
    let snap = Arc::new(tokio::sync::Mutex::new(job.clone()));
    let snap_cb = snap.clone();
    let svc_cb = svc.clone();
    let prog_task = tokio::spawn(async move {
        if let Some(so) = stdout {
            let mut lines = BufReader::new(so).lines();
            let mut bytes = 0u64;
            let mut speed = String::new();
            let mut last = Instant::now() - Duration::from_secs(1);
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(v) = line.strip_prefix("total_size=") {
                    bytes = v.trim().parse::<u64>().unwrap_or(bytes);
                } else if let Some(v) = line.strip_prefix("speed=") {
                    if v.trim() != "N/A" {
                        speed = v.trim().to_string();
                    }
                } else if line.starts_with("progress=") && last.elapsed() >= Duration::from_millis(250) {
                    last = Instant::now();
                    let mut g = snap_cb.lock().await;
                    g.downloaded_bytes = bytes;
                    g.speed_text = speed.clone();
                    g.updated_at = utc_now_iso();
                    svc_cb.emit(&g);
                }
            }
        }
    });

    let status = loop {
        tokio::select! {
            res = child.wait() => break res.map_err(|e| e.to_string())?,
            changed = control.changed() => {
                if changed.is_ok() {
                    let sig = control.borrow().clone();
                    match sig {
                        ControlSignal::Paused => { let _ = child.kill().await; let _ = child.wait().await; return Err("__PAUSED__".into()); }
                        ControlSignal::Cancelled => { let _ = child.kill().await; let _ = child.wait().await; let _ = std::fs::remove_file(target_path); return Err("__CANCELLED__".into()); }
                        ControlSignal::Running => {}
                    }
                }
            }
        }
    };
    let _ = prog_task.await;
    if !status.success() || !target_path.is_file() {
        return Err(format!("FFmpeg HLS download failed (exit {:?}).", status.code()));
    }
    Ok(target_path.to_path_buf())
}

async fn download_ytdlp_generic(
    job: &mut UniversalJob,
    target_path: &Path,
    tools: &crate::deps::ToolPaths,
    mut control: watch::Receiver<ControlSignal>,
    svc: UniversalService,
) -> Result<PathBuf, String> {
    let ytdlp = tools
        .ytdlp
        .as_ref()
        .ok_or_else(|| "yt-dlp not found. Install it in Settings → Updates & Dependencies.".to_string())?;
    let parent = target_path.parent().unwrap_or_else(|| Path::new("."));
    let _ = std::fs::create_dir_all(parent);
    let stem = target_path.file_stem().and_then(|s| s.to_str()).unwrap_or("media");
    let out_tpl = parent.join(format!("{stem}.%(ext)s"));

    let mut cmd = Command::new(ytdlp);
    cmd.kill_on_drop(true);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["--no-playlist", "--no-color", "--newline", "-o"])
        .arg(&out_tpl)
        .arg("--print")
        .arg("after_move:filepath");
    if let Some(ref ff) = tools.ffmpeg {
        if let Some(d) = ff.parent() {
            cmd.args(["--ffmpeg-location", &d.to_string_lossy()]);
        }
    }
    cmd.arg(&job.source).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("Failed spawning yt-dlp: {e}"))?;
    let stdout = child.stdout.take();
    let final_printed = Arc::new(tokio::sync::Mutex::new(None::<PathBuf>));
    let fp_cb = final_printed.clone();
    let mut job_clone = job.clone();
    let svc_cb = svc.clone();
    let out_task = tokio::spawn(async move {
        if let Some(so) = stdout {
            let mut lines = BufReader::new(so).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let t = line.trim();
                if t.starts_with("[download]") && t.contains('%') {
                    if let Some(pct) = t
                        .split_whitespace()
                        .find_map(|tok| tok.strip_suffix('%')?.parse::<f64>().ok())
                    {
                        job_clone.download_progress = pct.clamp(0.0, 99.9);
                        job_clone.updated_at = utc_now_iso();
                        svc_cb.emit(&job_clone);
                    }
                } else if Path::new(t).is_file() {
                    *fp_cb.lock().await = Some(PathBuf::from(t));
                }
            }
        }
    });

    let status = loop {
        tokio::select! {
            res = child.wait() => break res.map_err(|e| e.to_string())?,
            changed = control.changed() => {
                if changed.is_ok() && matches!(*control.borrow(), ControlSignal::Cancelled | ControlSignal::Paused) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err("__CANCELLED__".into());
                }
            }
        }
    };
    let _ = out_task.await;
    if !status.success() {
        return Err("yt-dlp failed downloading this resource (site may require login or restrict access).".into());
    }
    let resolved = final_printed
        .lock()
        .await
        .clone()
        .unwrap_or_else(|| target_path.to_path_buf());
    if !resolved.is_file() {
        return Err("yt-dlp exited without producing an output file.".into());
    }
    if let Some(n) = resolved.file_name().and_then(|s| s.to_str()) {
        job.filename = n.to_string();
    }
    Ok(resolved)
}

fn fmt_speed(bps: f64) -> String {
    if !bps.is_finite() || bps <= 0.0 {
        return String::new();
    }
    if bps >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bps / (1024.0 * 1024.0))
    } else if bps >= 1024.0 {
        format!("{:.0} KB/s", bps / 1024.0)
    } else {
        format!("{:.0} B/s", bps)
    }
}

fn fmt_eta(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return String::new();
    }
    let t = secs.round() as u64;
    let (h, rem) = (t / 3600, t % 3600);
    let (m, s) = (rem / 60, rem % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}
