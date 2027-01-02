//! Centralized Social Media Download Service.
//!
//! Shares IMD's single `JobScheduler` (via `sjob_*` IDs routed by `PipelineJobRunner`).
//! Never creates an independent download queue.
//! Never persists expiring signed CDN URLs in SQLite or metadata sidecars.
//! Refreshes expired signed URLs automatically from the original post permalink.

use crate::constants::BROWSER_USER_AGENT;
use crate::converter::convert_file;
use crate::converter::registry::ConversionOptions;
use crate::cookies::CookieManager;
use crate::db::Database;
use crate::deps::DependencyManager;
use crate::file_detect::{detect_file_format, normalize_format_id};
use crate::logging::ActivityBus;
use crate::models::{new_id, utc_now_iso, ConflictPolicy};
use crate::paths::{get_temp_downloads_dir, make_unique_path};
use crate::scheduler::{ControlOutcome, JobRunner, JobScheduler};
use crate::settings::AppSettings;
use crate::social::combine::{
    combine_images_to_animated_gif, combine_images_to_contact_sheet, combine_images_to_pdf,
    combine_videos_ffmpeg, package_files_to_zip,
};
use crate::social::providers::{
    platform_origin, platform_referer, push_ytdlp_isolation_args, SocialProviderContext,
};
use crate::social::url::{extract_social_urls_from_text, parse_social_url};
use crate::social::{
    SocialBatchRecord, SocialBatchRequest, SocialDownloadJob, SocialEnqueueResult, SocialErrorKind,
    SocialJobStatus, SocialOutputStrategy, SocialPlatform, SocialPostPreview,
    SocialResolveBatchResult,
};
use crate::text::sanitize_filename_component;
use crate::universal_resolver::validate_url_safety;
use crate::ytdlp::ControlSignal;
use async_trait::async_trait;
use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE, ORIGIN, REFERER};
use reqwest::redirect::Policy;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::watch;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub type SocialEmitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

#[derive(Clone)]
struct EphemeralMediaRef {
    url: Option<String>,
    ytdlp_format_id: Option<String>,
    is_ytdlp: bool,
    stored_at: Instant,
}

#[derive(Clone)]
pub struct SocialService {
    pub db: Database,
    pub deps: DependencyManager,
    pub cookies: CookieManager,
    pub logs: ActivityBus,
    pub scheduler: JobScheduler,
    pub providers: SocialProviderContext,
    settings_snapshot: Arc<RwLock<AppSettings>>,
    emitter: Arc<RwLock<Option<SocialEmitter>>>,
    transfer_meter: Arc<RwLock<Option<crate::telemetry::AppTransferMeter>>>,
    x_cancel_flags: Arc<tokio::sync::Mutex<HashMap<String, Arc<std::sync::atomic::AtomicBool>>>>,
    /// In-memory ONLY cache of ephemeral CDN URLs — never written permanently to SQLite!
    ephemeral_urls: Arc<tokio::sync::Mutex<HashMap<String, EphemeralMediaRef>>>,
}

impl SocialService {
    pub fn new(
        db: Database,
        deps: DependencyManager,
        cookies: CookieManager,
        logs: ActivityBus,
        scheduler: JobScheduler,
    ) -> Self {
        let providers =
            SocialProviderContext::new(db.clone(), deps.clone(), cookies.clone(), logs.clone());
        Self {
            db,
            deps,
            cookies,
            logs,
            scheduler,
            providers,
            settings_snapshot: Arc::new(RwLock::new(AppSettings::default())),
            emitter: Arc::new(RwLock::new(None)),
            transfer_meter: Arc::new(RwLock::new(None)),
            x_cancel_flags: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
            ephemeral_urls: Arc::new(tokio::sync::Mutex::new(HashMap::new())),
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

    pub fn runner(&self) -> Arc<dyn JobRunner> {
        Arc::new(SocialJobRunner {
            service: self.clone(),
        })
    }

    pub fn sync_settings(&self, settings: &AppSettings) {
        if let Ok(mut g) = self.settings_snapshot.write() {
            *g = settings.clone();
        }
    }

    fn current_settings(&self) -> AppSettings {
        self.settings_snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_emitter(&self, emitter: SocialEmitter) {
        if let Ok(mut g) = self.emitter.write() {
            *g = Some(emitter);
        }
    }

    fn emit_job(&self, job: &SocialDownloadJob) {
        if let Ok(json) = serde_json::to_string(job) {
            let _ = self.db.save_social_job_raw(
                &job.job_id,
                &job.session_id,
                job.platform.as_str(),
                &job.post_id,
                &job.asset_id,
                &job.permalink,
                job.status.as_str(),
                job.output_path.as_deref(),
                &job.created_at,
                &job.updated_at,
                &json,
            );
        }
        if let Ok(g) = self.emitter.read() {
            if let Some(ref e) = *g {
                if let Ok(v) = serde_json::to_value(job) {
                    e("social-job-updated", v);
                }
            }
        }
    }

    fn emit_batch(&self, batch: &SocialBatchRecord) {
        if let Ok(json) = serde_json::to_string(batch) {
            let _ = self.db.save_social_batch_raw(
                &batch.batch_id,
                strategy_str(batch.strategy),
                batch.status.as_str(),
                batch.combined_output_path.as_deref(),
                &batch.created_at,
                &batch.updated_at,
                &json,
            );
        }
        if let Ok(g) = self.emitter.read() {
            if let Some(ref e) = *g {
                if let Ok(v) = serde_json::to_value(batch) {
                    e("social-batch-updated", v);
                }
            }
        }
    }

    pub fn reconcile_on_startup(&self) -> Result<usize, String> {
        let interrupted = self.db.list_interrupted_social_job_jsons();
        let mut count = 0usize;
        for (_, json) in interrupted {
            if let Ok(mut job) = serde_json::from_str::<SocialDownloadJob>(&json) {
                job.status = SocialJobStatus::Paused;
                job.speed_text.clear();
                job.error_message = Some(
                    "Interrupted when application closed — click Retry to refresh link and resume."
                        .into(),
                );
                job.updated_at = utc_now_iso();
                self.emit_job(&job);
                count += 1;
            }
        }
        Ok(count)
    }

    /// Resolve one or multiple Instagram, Threads, or Facebook URLs (or arbitrary text containing them).
    pub async fn resolve_text(
        &self,
        raw_text: &str,
        settings: &AppSettings,
        force_refresh: bool,
        allow_authenticated_retry: bool,
    ) -> SocialResolveBatchResult {
        let (detected, unsupported_urls) = extract_social_urls_from_text(raw_text);
        let mut previews = Vec::new();
        for det in &detected {
            let prev = self
                .providers
                .resolve_detected(det, settings, force_refresh, allow_authenticated_retry)
                .await;
            self.cache_ephemeral_from_preview(&prev).await;
            previews.push(prev);
        }
        SocialResolveBatchResult {
            detected,
            previews,
            unsupported_urls,
        }
    }

    /// Explicit user-requested retry for a single post using the configured authorized session profile.
    /// Never invoked automatically on challenges; never modifies auth settings.
    /// Explicit user-requested generic public media-page / paginated gallery inspection.
    /// Automatically routes any X / Twitter URL straight to `XMediaAdapter` (never scrapes X HTML avatars).
    pub async fn resolve_generic_page(
        &self,
        url: &str,
        paginate: bool,
        settings: &AppSettings,
    ) -> Result<crate::social::adapter::EnumerationPageResult, String> {
        if let Some(x_det) = crate::social::x_provider::parse_x_url(url) {
            let mode = crate::social::x_provider::XDiscoveryMode::from_input(
                None,
                &x_det.normalized_url,
                x_det.is_profile_url,
            );
            return self
                .enumerate_x_profile(
                    &x_det.raw_url,
                    Some(mode.as_str().to_string()),
                    None,
                    false,
                    true,
                    Some(settings.x_max_profile_items),
                    false,
                    None,
                    settings,
                )
                .await;
        }
        let det = crate::social::generic_adapter::recognize_generic_public_page(url)
            .ok_or_else(|| "Enter a valid public http:// or https:// media page URL.".to_string())?;
        let adapter = crate::social::generic_adapter::GenericMediaPageAdapter::new(
            self.db.clone(),
            self.providers.limiter.clone(),
        );
        if paginate {
            let res = crate::social::adapter::MediaPageAdapter::enumerate(
                &adapter,
                &det,
                None,
                settings.generic_page_max_items,
                settings,
                false,
            )
            .await;
            for p in &res.items {
                self.cache_ephemeral_from_preview(p).await;
            }
            Ok(res)
        } else {
            let prev =
                crate::social::adapter::MediaPageAdapter::resolve(&adapter, &det, settings, false)
                    .await;
            self.cache_ephemeral_from_preview(&prev).await;
            let count = prev.assets.len();
            let err = prev.error_message.clone();
            let warns = prev.warnings.clone();
            Ok(crate::social::adapter::EnumerationPageResult {
                items: vec![prev],
                next_cursor: None,
                exhausted: true,
                known_total: Some(count),
                partial_error: err.clone(),
                warnings: warns,
                pages_fetched: 1,
                items_discovered: count,
                skipped_count: 0,
                duplicate_count: 0,
                posts_scanned: 1,
                unique_media_count: count,
                cap_reached: false,
                mode: Some("generic_public_html".to_string()),
                used_profile_id: None,
                used_profile_label: None,
                profile_attempts: Vec::new(),
                status_reason: err,
                error_kind: None,
                progress_phase: Some("complete".to_string()),
                diagnostics: None,
            })
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn enumerate_x_profile(
        &self,
        url: &str,
        mode_raw: Option<String>,
        media_filter_raw: Option<String>,
        include_replies: bool,
        include_quotes: bool,
        max_items: Option<usize>,
        resume_from_saved: bool,
        cursor_override: Option<String>,
        settings: &AppSettings,
    ) -> Result<crate::social::adapter::EnumerationPageResult, String> {
        let det = crate::social::x_provider::parse_x_url(url)
            .ok_or_else(|| "Enter a valid X / Twitter profile or post URL.".to_string())?;
        let mode = crate::social::x_provider::XDiscoveryMode::from_input(
            mode_raw.as_deref(),
            &det.normalized_url,
            det.is_profile_url,
        );
        let filter = crate::social::x_provider::XMediaFilter::from_str_opt(
            media_filter_raw
                .as_deref()
                .or(Some(settings.x_default_media_filter.as_str())),
        );
        let handle = det
            .username
            .as_deref()
            .unwrap_or(&det.post_id)
            .to_ascii_lowercase();
        let cancel_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let mut flags = self.x_cancel_flags.lock().await;
            flags.insert(handle.clone(), cancel_flag.clone());
        }
        let emitter_opt = self.emitter.read().ok().and_then(|g| g.clone());
        let progress_cb: Option<
            Arc<dyn Fn(crate::social::x_provider::XDiscoveryProgress) + Send + Sync>,
        > = emitter_opt.map(|emit_fn| {
            Arc::new(move |prog: crate::social::x_provider::XDiscoveryProgress| {
                if let Ok(v) = serde_json::to_value(prog) {
                    emit_fn("x-discovery-progress", v);
                }
            })
                as Arc<dyn Fn(crate::social::x_provider::XDiscoveryProgress) + Send + Sync>
        });

        let adapter = crate::social::x_provider::XMediaAdapter::new(
            self.db.clone(),
            self.deps.clone(),
            self.cookies.clone(),
            self.logs.clone(),
            self.providers.limiter.clone(),
        );
        let res = adapter
            .enumerate_profile(
                &det,
                crate::social::x_provider::XEnumerateOptions {
                    mode,
                    media_filter: filter,
                    include_replies,
                    include_quotes,
                    max_items: max_items.unwrap_or(settings.x_max_profile_items).clamp(1, 10_000),
                    resume_from_saved,
                    cursor_override,
                    cancel_flag: Some(cancel_flag),
                    progress_cb,
                },
                settings,
            )
            .await;
        {
            let mut flags = self.x_cancel_flags.lock().await;
            flags.remove(&handle);
        }
        for p in &res.items {
            self.cache_ephemeral_from_preview(p).await;
        }
        Ok(res)
    }

    pub async fn cancel_x_discovery(&self, handle: &str) -> bool {
        let key = handle.trim().trim_start_matches('@').to_ascii_lowercase();
        let flags = self.x_cancel_flags.lock().await;
        if let Some(flag) = flags.get(&key) {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    pub async fn resolve_url_with_authorized_session(
        &self,
        url: &str,
        settings: &AppSettings,
    ) -> Result<SocialPostPreview, String> {
        let det = parse_social_url(url)
            .ok_or_else(|| "Not a supported Instagram, Threads, or Facebook URL.".to_string())?;
        let preview = self
            .providers
            .resolve_detected_with_authorized_session(&det, settings)
            .await?;
        self.cache_ephemeral_from_preview(&preview).await;
        Ok(preview)
    }

    async fn cache_ephemeral_from_preview(&self, preview: &SocialPostPreview) {
        let mut map = self.ephemeral_urls.lock().await;
        for asset in &preview.assets {
            let key = asset.dedup_key(preview.platform, &preview.post_id);
            let chosen_var = asset.variants.first();
            map.insert(
                key,
                EphemeralMediaRef {
                    url: asset
                        .media_url
                        .clone()
                        .or_else(|| chosen_var.and_then(|v| v.url.clone())),
                    ytdlp_format_id: chosen_var.and_then(|v| v.ytdlp_format_id.clone()),
                    is_ytdlp: chosen_var.is_some_and(|v| v.is_ytdlp_format),
                    stored_at: Instant::now(),
                },
            );
            for v in &asset.variants {
                map.insert(
                    format!("{}:{}", asset.dedup_key(preview.platform, &preview.post_id), v.variant_id),
                    EphemeralMediaRef {
                        url: v.url.clone(),
                        ytdlp_format_id: v.ytdlp_format_id.clone(),
                        is_ytdlp: v.is_ytdlp_format,
                        stored_at: Instant::now(),
                    },
                );
            }
        }
    }

    /// Enqueues selected items into the SINGLE centralized `JobScheduler`.
    pub async fn enqueue_batch(
        &self,
        req: SocialBatchRequest,
        settings: AppSettings,
    ) -> Result<SocialEnqueueResult, String> {
        self.sync_settings(&settings);
        if req.items.is_empty() {
            return Err("Select at least one media item to download.".to_string());
        }

        // Validate output strategy compatibility upfront
        let all_images = req.items.iter().all(|i| i.media_type == "image");
        let all_videos = req.items.iter().all(|i| i.media_type == "video");
        match req.strategy {
            SocialOutputStrategy::CombinePdf | SocialOutputStrategy::CombineContactSheet => {
                if !all_images {
                    return Err(
                        "PDF and Contact Sheet outputs require all selected items to be images. Use Download Separately or ZIP Package for mixed media."
                            .into(),
                    );
                }
            }
            SocialOutputStrategy::CombineVideo => {
                if !all_videos || req.items.len() < 2 {
                    return Err(
                        "Combining videos requires at least 2 video items (mixed image/video is not allowed)."
                            .into(),
                    );
                }
            }
            SocialOutputStrategy::CombineAnimatedGif => {
                if !all_images || req.items.len() < 2 {
                    return Err(
                        "Creating a combined animated GIF requires at least 2 image items."
                            .into(),
                    );
                }
            }
            SocialOutputStrategy::Separate | SocialOutputStrategy::ZipPackage => {}
        }

        let dest_dir = req
            .destination_dir
            .filter(|d| !d.trim().is_empty())
            .or_else(|| (!settings.social_output_dir.trim().is_empty()).then(|| settings.social_output_dir.clone()))
            .unwrap_or_else(|| settings.output_dir.clone());
        let folder_tpl = req
            .folder_template
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| settings.social_folder_template.clone());
        let conflict = req.conflict_policy.unwrap_or(settings.conflict_policy);
        let save_sidecar = req
            .save_metadata_sidecar
            .unwrap_or(settings.social_save_metadata_sidecar);

        let session_id = new_id("sses");
        let needs_batch = req.strategy != SocialOutputStrategy::Separate;
        let batch_id = needs_batch.then(|| new_id("sbat"));
        let mut jobs = Vec::new();
        let mut skipped_duplicates = 0usize;
        let mut warnings = Vec::new();

        for item in req.items {
            // Duplicate check strictly by (platform, post_id, asset_id) — never title alone!
            if let Some((_, existing_status, _)) = self.db.find_social_job_by_identity(
                item.platform.as_str(),
                &item.post_id,
                &item.asset_id,
            ) {
                if matches!(
                    existing_status.as_str(),
                    "resolving" | "pending" | "downloading" | "converting" | "verifying"
                ) {
                    skipped_duplicates += 1;
                    warnings.push(format!(
                        "Skipped duplicate active item: {} {} #{}",
                        item.platform.display_name(),
                        item.post_id,
                        item.asset_index
                    ));
                    continue;
                }
            }

            let target_fmt = if item.target_format.trim().is_empty()
                || item.target_format.eq_ignore_ascii_case("original")
            {
                "original".to_string()
            } else {
                normalize_format_id(&item.target_format)
            };

            let job_id = new_id("sjob");
            let author_label = item
                .username
                .clone()
                .or(item.author_name.clone())
                .unwrap_or_else(|| "unknown".to_string());
            let now = utc_now_iso();
            let opts_json = item
                .conversion_options
                .as_ref()
                .and_then(|o| serde_json::to_string(o).ok());

            // Keep ephemeral URL in RAM ONLY (never stored in SQLite!)
            let key = format!(
                "social:{}:{}:{}",
                item.platform.as_str(),
                item.post_id,
                item.asset_id
            );
            {
                let mut map = self.ephemeral_urls.lock().await;
                map.insert(
                    key,
                    EphemeralMediaRef {
                        url: item.ephemeral_url.clone(),
                        ytdlp_format_id: item.ytdlp_format_id.clone(),
                        is_ytdlp: item.is_ytdlp_source,
                        stored_at: Instant::now(),
                    },
                );
            }

            let job = SocialDownloadJob {
                job_id: job_id.clone(),
                session_id: session_id.clone(),
                batch_id: batch_id.clone(),
                platform: item.platform,
                post_id: item.post_id,
                asset_id: item.asset_id,
                asset_index: item.asset_index,
                permalink: item.post_permalink,
                author_label,
                caption_snippet: item.caption.map(|c| c.chars().take(400).collect()),
                published_at: item.published_at,
                media_type: item.media_type,
                original_format: item.original_format,
                target_format: target_fmt,
                variant_id: item.variant_id,
                ytdlp_format_id: item.ytdlp_format_id,
                is_ytdlp_source: item.is_ytdlp_source,
                conversion_options_json: opts_json,
                destination_dir: dest_dir.clone(),
                folder_template: folder_tpl.clone(),
                filename_hint: item.filename_hint,
                conflict_policy: conflict,
                save_metadata_sidecar: save_sidecar,
                use_authenticated_session: req.use_authenticated_session,
                status: SocialJobStatus::Pending,
                error_kind: SocialErrorKind::None,
                error_message: None,
                progress_percent: 0.0,
                downloaded_bytes: 0,
                total_bytes: None,
                speed_text: String::new(),
                output_path: None,
                tool_used: None,
                mode_note: None,
                warnings: Vec::new(),
                retries_used: 0,
                refreshed_url_once: false,
                created_at: now.clone(),
                updated_at: now,
            };
            self.emit_job(&job);
            jobs.push(job);
        }

        if jobs.is_empty() {
            return Ok(SocialEnqueueResult {
                batch: None,
                jobs,
                skipped_duplicates,
                warnings,
            });
        }

        let batch = batch_id.map(|bid| {
            let pkg_name = req
                .package_name
                .filter(|s| !s.trim().is_empty())
                .map(|s| sanitize_filename_component(&s, "social_batch", 100))
                .unwrap_or_else(|| {
                    format!(
                        "{}_{}_{}",
                        jobs[0].platform.display_name(),
                        sanitize_filename_component(&jobs[0].author_label, "creator", 60),
                        chrono::Utc::now().format("%Y%m%d_%H%M%S")
                    )
                });
            let now = utc_now_iso();
            let rec = SocialBatchRecord {
                batch_id: bid,
                strategy: req.strategy,
                package_name: pkg_name,
                destination_dir: dest_dir,
                retain_individual_files: req.retain_individual_files,
                allow_reencode_combine: req.allow_reencode_combine,
                child_job_ids: jobs.iter().map(|j| j.job_id.clone()).collect(),
                status: SocialJobStatus::Pending,
                combined_output_path: None,
                error_message: None,
                warnings: Vec::new(),
                created_at: now.clone(),
                updated_at: now,
            };
            self.emit_batch(&rec);
            rec
        });

        let multi = jobs.len() > 1;
        for j in &jobs {
            self.scheduler
                .submit(j.job_id.clone(), j.session_id.clone(), multi, false);
        }

        Ok(SocialEnqueueResult {
            batch,
            jobs,
            skipped_duplicates,
            warnings,
        })
    }

    pub fn cancel_job(&self, job_id: &str) {
        let out = self.scheduler.request_control(job_id, ControlSignal::Cancelled);
        if out == ControlOutcome::RemovedFromQueue {
            if let Some(mut job) = self.get_job(job_id) {
                job.status = SocialJobStatus::Cancelled;
                job.speed_text.clear();
                job.updated_at = utc_now_iso();
                self.emit_job(&job);
                self.maybe_finalize_batch(job.batch_id.as_deref());
            }
        }
    }

    pub fn retry_job(&self, job_id: &str) -> Result<SocialDownloadJob, String> {
        let mut job = self
            .get_job(job_id)
            .ok_or_else(|| "Social download job not found.".to_string())?;
        if job.status.is_active() && self.scheduler.is_job_scheduled(job_id) {
            return Err("Job is already active.".to_string());
        }
        job.status = SocialJobStatus::Pending;
        job.error_kind = SocialErrorKind::None;
        job.error_message = None;
        job.refreshed_url_once = false;
        job.updated_at = utc_now_iso();
        self.emit_job(&job);
        self.scheduler
            .submit(job.job_id.clone(), job.session_id.clone(), false, true);
        Ok(job)
    }

    pub fn list_jobs(&self, limit: usize) -> Vec<SocialDownloadJob> {
        self.db
            .list_social_job_jsons(limit)
            .into_iter()
            .filter_map(|j| serde_json::from_str::<SocialDownloadJob>(&j).ok())
            .collect()
    }

    pub fn list_batches(&self, limit: usize) -> Vec<SocialBatchRecord> {
        self.db
            .list_social_batch_jsons(limit)
            .into_iter()
            .filter_map(|j| serde_json::from_str::<SocialBatchRecord>(&j).ok())
            .collect()
    }

    pub fn get_job(&self, job_id: &str) -> Option<SocialDownloadJob> {
        self.db
            .get_social_job_json(job_id)
            .and_then(|j| serde_json::from_str::<SocialDownloadJob>(&j).ok())
    }

    pub fn remove_jobs(&self, ids: Vec<String>) -> Result<usize, String> {
        let active = self.scheduler.active_job_ids();
        let safe: Vec<String> = ids.into_iter().filter(|i| !active.contains(i)).collect();
        self.db.delete_social_jobs_bulk(&safe)
    }

    pub fn clear_history(&self) -> Result<usize, String> {
        let n = self
            .db
            .clear_social_jobs_by_status(&["completed", "failed", "cancelled"])?;
        let _ = self
            .db
            .clear_social_batches_by_status(&["completed", "failed", "cancelled"]);
        Ok(n)
    }

    async fn run_scheduled_job(&self, job_id: String, control: watch::Receiver<ControlSignal>) {
        let Some(mut job) = self.get_job(&job_id) else {
            return;
        };
        if job.status.is_terminal() {
            return;
        }
        let settings = self.current_settings();
        let key = format!(
            "social:{}:{}:{}",
            job.platform.as_str(),
            job.post_id,
            job.asset_id
        );

        let folder = render_social_folder(
            &job.destination_dir,
            &job.folder_template,
            job.platform,
            &job.author_label,
            job.published_at.as_deref(),
            &job.post_id,
        );
        let _ = std::fs::create_dir_all(&folder);

        // Optional clean metadata sidecar (zero tokens, zero signed CDN URLs!)
        if job.save_metadata_sidecar {
            let sidecar_path = folder.join("post_metadata.json");
            if !sidecar_path.exists() {
                let meta = serde_json::json!({
                    "platform": job.platform.display_name(),
                    "post_id": job.post_id,
                    "permalink": job.permalink,
                    "author": job.author_label,
                    "published_at": job.published_at,
                    "caption": job.caption_snippet,
                    "saved_at": utc_now_iso(),
                });
                if let Ok(s) = serde_json::to_string_pretty(&meta) {
                    let _ = std::fs::write(sidecar_path, s);
                }
            }
        }

        // Obtain ephemeral media reference (or refresh from original permalink if missing / stale!)
        let mut media_ref = {
            let map = self.ephemeral_urls.lock().await;
            map.get(&key).cloned().filter(|r| r.stored_at.elapsed() < Duration::from_secs(900))
        };

        if media_ref.is_none() || (media_ref.as_ref().is_some_and(|r| r.url.is_none() && !r.is_ytdlp)) {
            media_ref = self.refresh_media_ref(&mut job, &settings).await;
        }

        let Some(mut cur_ref) = media_ref else {
            if job.status != SocialJobStatus::AwaitingAuthorization {
                job.status = SocialJobStatus::Failed;
                if job.error_message.is_none() {
                    job.error_message = Some(
                        "Could not refresh downloadable media URL from original permalink.".into(),
                    );
                }
            }
            job.updated_at = utc_now_iso();
            self.emit_job(&job);
            self.maybe_finalize_batch(job.batch_id.as_deref());
            return;
        };

        // Determine staging/final paths
        let needs_convert = job.target_format != "original"
            && normalize_format_id(&job.target_format) != normalize_format_id(&job.original_format);
        let stage_dir = get_temp_downloads_dir().join("social_stage");
        let _ = std::fs::create_dir_all(&stage_dir);

        let clean_stem = Path::new(&job.filename_hint)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| sanitize_filename_component(s, &format!("{:02}_{}", job.asset_index, job.media_type), 100))
            .unwrap_or_else(|| format!("{:02}_{}", job.asset_index, job.media_type));
        let orig_ext = normalize_format_id(&job.original_format);
        let dl_target = if needs_convert {
            stage_dir.join(format!("{}_{}.{}", job.job_id, clean_stem, orig_ext))
        } else {
            let p = folder.join(format!("{clean_stem}.{orig_ext}"));
            if p.exists() && job.conflict_policy == ConflictPolicy::Skip {
                job.output_path = Some(p.to_string_lossy().to_string());
                job.progress_percent = 100.0;
                job.status = SocialJobStatus::Completed;
                job.mode_note = Some("Skipped (already exists)".into());
                job.updated_at = utc_now_iso();
                self.emit_job(&job);
                self.maybe_finalize_batch(job.batch_id.as_deref());
                return;
            }
            if p.exists() && job.conflict_policy == ConflictPolicy::Rename {
                make_unique_path(&p)
            } else {
                p
            }
        };

        // Download (with automatic ONE-TIME permalink refresh on expired signed CDN URLs!)
        job.status = SocialJobStatus::Downloading;
        job.updated_at = utc_now_iso();
        self.emit_job(&job);

        let mut dl_res = self
            .download_once(&mut job, &cur_ref, &dl_target, &settings, control.clone())
            .await;

        if let Err(ref err_msg) = dl_res {
            let looks_expired = err_msg.contains("HTTP 403")
                || err_msg.contains("HTTP 410")
                || err_msg.contains("HTTP 404")
                || err_msg.contains("HTTP 400")
                || err_msg.contains("returned HTML")
                || err_msg.contains("403");
            if looks_expired && !job.refreshed_url_once && !err_msg.starts_with("__") {
                job.refreshed_url_once = true;
                job.warnings
                    .push("Media link expired or returned an HTML page; refreshed from the original permalink.".into());
                self.logs.info(
                    "social",
                    format!("Refreshing expired media link for {} {}", job.platform.display_name(), job.post_id),
                    "",
                    Some(job.job_id.clone()),
                );
                if let Some(fresh) = self.refresh_media_ref(&mut job, &settings).await {
                    cur_ref = fresh;
                    job.status = SocialJobStatus::Downloading;
                    job.updated_at = utc_now_iso();
                    self.emit_job(&job);
                    dl_res = self
                        .download_once(&mut job, &cur_ref, &dl_target, &settings, control.clone())
                        .await;
                }
            }
        }

        // If direct CDN fetch still returned HTML or HTTP 403/410 on Instagram/Facebook,
        // try yt-dlp once as a clean fallback when available.
        if let Err(ref err_msg) = dl_res {
            let should_ytdlp_fallback = !err_msg.starts_with("__")
                && !cur_ref.is_ytdlp
                && job.platform != SocialPlatform::Threads
                && self.deps.resolve_all_paths(&settings).ytdlp.is_some()
                && (err_msg.contains("returned HTML")
                    || err_msg.contains("HTTP 403")
                    || err_msg.contains("HTTP 410"));
            if should_ytdlp_fallback {
                let yt_ref = EphemeralMediaRef {
                    url: None,
                    ytdlp_format_id: Some("bestvideo+bestaudio/best".to_string()),
                    is_ytdlp: true,
                    stored_at: Instant::now(),
                };
                dl_res = self
                    .download_with_ytdlp(&mut job, &yt_ref, &dl_target, &settings, control.clone())
                    .await;
            }
        }

        let downloaded_path = match dl_res {
            Ok(p) => p,
            Err(r) if r == "__CANCELLED__" => {
                let _ = std::fs::remove_file(&dl_target);
                job.status = SocialJobStatus::Cancelled;
                job.speed_text.clear();
                job.updated_at = utc_now_iso();
                self.emit_job(&job);
                self.maybe_finalize_batch(job.batch_id.as_deref());
                return;
            }
            Err(r) if r == "__PAUSED__" => {
                job.status = SocialJobStatus::Paused;
                job.speed_text.clear();
                job.updated_at = utc_now_iso();
                self.emit_job(&job);
                return;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&dl_target);
                job.status = SocialJobStatus::Failed;
                job.error_message = Some(e.clone());
                job.speed_text.clear();
                job.updated_at = utc_now_iso();
                self.logs.error(
                    "social",
                    format!("Social download failed: {} {}", job.platform.display_name(), job.post_id),
                    e,
                    Some(job.job_id.clone()),
                );
                self.emit_job(&job);
                self.maybe_finalize_batch(job.batch_id.as_deref());
                return;
            }
        };

        // Detect true file format via existing magic-byte detector and reject HTML/JSON error pages.
        let actual_fmt = match detect_file_format(&downloaded_path, None) {
            Ok(d) => {
                let dfmt = d.format.to_ascii_lowercase();
                if matches!(dfmt.as_str(), "html" | "htm" | "json" | "xml" | "txt")
                    && (job.media_type == "image" || job.media_type == "video")
                {
                    let _ = std::fs::remove_file(&downloaded_path);
                    job.status = SocialJobStatus::Failed;
                    job.error_message = Some(format!(
                        "Downloaded file appears to be {dfmt} instead of a valid {} file.",
                        job.media_type
                    ));
                    job.speed_text.clear();
                    job.updated_at = utc_now_iso();
                    self.emit_job(&job);
                    self.maybe_finalize_batch(job.batch_id.as_deref());
                    return;
                }
                d.format
            }
            Err(_) => orig_ext.clone(),
        };

        let final_path = if job.target_format != "original"
            && normalize_format_id(&job.target_format) != normalize_format_id(&actual_fmt)
        {
            job.status = SocialJobStatus::Converting;
            job.progress_percent = 100.0;
            job.speed_text.clear();
            job.updated_at = utc_now_iso();
            self.emit_job(&job);

            let out_ext = normalize_format_id(&job.target_format);
            let mut dst = folder.join(format!("{clean_stem}.{out_ext}"));
            if dst.exists() && job.conflict_policy == ConflictPolicy::Rename {
                dst = make_unique_path(&dst);
            }
            let opts = job
                .conversion_options_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<ConversionOptions>(s).ok())
                .unwrap_or_else(ConversionOptions::sensible_default);
            let conv_tools = self.deps.resolve_converter_tools(&settings);
            let svc_cb = self.clone();
            let j_cb = Arc::new(std::sync::Mutex::new(job.clone()));
            let j_cb_inner = j_cb.clone();
            let on_prog = Arc::new(move |pct: f64, spd: String| {
                if let Ok(mut g) = j_cb_inner.lock() {
                    if pct >= 0.0 {
                        g.progress_percent = pct;
                    }
                    if !spd.is_empty() {
                        g.speed_text = spd;
                    }
                    g.updated_at = utc_now_iso();
                    svc_cb.emit_job(&g);
                }
            });

            match convert_file(&downloaded_path, &dst, &out_ext, &opts, &conv_tools, control, on_prog).await {
                Ok(outcome) => {
                    job.tool_used = Some(outcome.tool_used);
                    job.mode_note = Some(outcome.mode_note);
                    job.warnings.extend(outcome.warnings);
                    let _ = std::fs::remove_file(&downloaded_path);
                    dst
                }
                Err(r) if r == "__CANCELLED__" => {
                    let _ = std::fs::remove_file(&downloaded_path);
                    let _ = std::fs::remove_file(&dst);
                    job.status = SocialJobStatus::Cancelled;
                    job.updated_at = utc_now_iso();
                    self.emit_job(&job);
                    self.maybe_finalize_batch(job.batch_id.as_deref());
                    return;
                }
                Err(e) => {
                    // Keep downloaded original safely on conversion failure!
                    let fallback_orig = folder.join(format!("{clean_stem}.{actual_fmt}"));
                    let _ = std::fs::rename(&downloaded_path, &fallback_orig)
                        .or_else(|_| std::fs::copy(&downloaded_path, &fallback_orig).map(|_| ()));
                    job.status = SocialJobStatus::Failed;
                    job.error_message = Some(format!(
                        "Download succeeded, but conversion failed: {e}. Original saved to '{}'.",
                        fallback_orig.display()
                    ));
                    job.updated_at = utc_now_iso();
                    self.emit_job(&job);
                    self.maybe_finalize_batch(job.batch_id.as_deref());
                    return;
                }
            }
        } else {
            downloaded_path
        };

        // Verification stage
        job.status = SocialJobStatus::Verifying;
        job.speed_text.clear();
        job.updated_at = utc_now_iso();
        self.emit_job(&job);

        let sz = std::fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
        if sz == 0 || !final_path.is_file() {
            job.status = SocialJobStatus::Failed;
            job.error_message = Some("Output file verification failed (missing or 0 bytes).".into());
        } else {
            job.output_path = Some(final_path.to_string_lossy().to_string());
            job.downloaded_bytes = sz;
            job.total_bytes = Some(sz);
            job.progress_percent = 100.0;
            job.status = SocialJobStatus::Completed;
            job.error_message = None;
            if job.mode_note.is_none() {
                job.mode_note = Some("Saved original file".into());
            }
        }
        job.updated_at = utc_now_iso();
        self.emit_job(&job);
        self.maybe_finalize_batch(job.batch_id.as_deref());
    }

    async fn refresh_media_ref(
        &self,
        job: &mut SocialDownloadJob,
        settings: &AppSettings,
    ) -> Option<EphemeralMediaRef> {
        job.status = SocialJobStatus::Resolving;
        job.updated_at = utc_now_iso();
        self.emit_job(job);

        let det = parse_social_url(&job.permalink)?;
        let prev = self
            .providers
            .resolve_detected(&det, settings, true, job.use_authenticated_session)
            .await;
        self.cache_ephemeral_from_preview(&prev).await;

        if prev.status == SocialJobStatus::AwaitingAuthorization {
            job.status = SocialJobStatus::AwaitingAuthorization;
            job.error_kind = prev.error_kind;
            job.error_message = prev.error_message;
            return None;
        }
        let matched = prev
            .assets
            .iter()
            .find(|a| a.downloadable && a.asset_id == job.asset_id)
            .or_else(|| prev.assets.get(job.asset_index.saturating_sub(1)).filter(|a| a.downloadable))?;
        let chosen_var = job
            .variant_id
            .as_deref()
            .and_then(|vid| matched.variants.iter().find(|v| v.variant_id == vid))
            .or_else(|| matched.variants.first());
        Some(EphemeralMediaRef {
            url: chosen_var
                .and_then(|v| v.url.clone())
                .or_else(|| matched.media_url.clone()),
            ytdlp_format_id: chosen_var.and_then(|v| v.ytdlp_format_id.clone()),
            is_ytdlp: chosen_var.is_some_and(|v| v.is_ytdlp_format),
            stored_at: Instant::now(),
        })
    }

    async fn download_once(
        &self,
        job: &mut SocialDownloadJob,
        media_ref: &EphemeralMediaRef,
        target: &Path,
        settings: &AppSettings,
        control: watch::Receiver<ControlSignal>,
    ) -> Result<PathBuf, String> {
        if media_ref.is_ytdlp
            && !matches!(
                job.platform,
                SocialPlatform::Threads | SocialPlatform::GenericWeb
            )
        {
            return self
                .download_with_ytdlp(job, media_ref, target, settings, control)
                .await;
        }
        let Some(ref direct_url) = media_ref.url else {
            if !matches!(
                job.platform,
                SocialPlatform::Threads | SocialPlatform::GenericWeb
            ) && self.deps.resolve_all_paths(settings).ytdlp.is_some()
            {
                return self
                    .download_with_ytdlp(job, media_ref, target, settings, control)
                    .await;
            }
            return Err("No direct downloadable media URL available for this item.".into());
        };
        self.download_direct_http(job, direct_url, target, settings, control)
            .await
    }

    async fn download_direct_http(
        &self,
        job: &mut SocialDownloadJob,
        raw_url: &str,
        target: &Path,
        settings: &AppSettings,
        mut control: watch::Receiver<ControlSignal>,
    ) -> Result<PathBuf, String> {
        validate_url_safety(raw_url, settings.universal_allow_local_network)?;
        let allow_local = settings.universal_allow_local_network;
        let policy = Policy::custom(move |attempt| {
            if attempt.previous().len() >= 10 {
                return attempt.error("Too many redirects");
            }
            if let Err(m) = validate_url_safety(attempt.url().as_str(), allow_local) {
                return attempt.error(m);
            }
            attempt.follow()
        });
        let client = reqwest::Client::builder()
            .user_agent(BROWSER_USER_AGENT)
            .timeout(Duration::from_secs(settings.network_timeout_seconds.max(60)))
            .redirect(policy)
            .build()
            .unwrap_or_default();

        let resp = client
            .get(raw_url)
            .header(REFERER, platform_referer(job.platform))
            .header(ORIGIN, platform_origin(job.platform))
            .send()
            .await
            .map_err(|e| format!("Download request failed: {e}"))?;
        let code = resp.status().as_u16();
        if !(200..300).contains(&code) {
            return Err(format!("Media host returned HTTP {code}"));
        }
        let resp_ctype = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or(s).trim().to_lowercase());
        if resp_ctype
            .as_deref()
            .is_some_and(|ct| ct.contains("text/html") || ct.contains("application/json"))
        {
            return Err(format!(
                "Media host returned HTML/JSON ({}) instead of a downloadable media file.",
                resp_ctype.unwrap_or_default()
            ));
        }
        if let Some(cl) = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
        {
            job.total_bytes = Some(cl);
        }

        let part = PathBuf::from(format!("{}.part", target.to_string_lossy()));
        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _tx_guard = self.meter().map(|m| m.begin_transfer());
        let mut f = tokio::fs::File::create(&part)
            .await
            .map_err(|e| e.to_string())?;
        let mut stream = resp.bytes_stream();
        let mut downloaded = 0u64;
        let start = Instant::now();
        let mut last_emit = Instant::now();

        loop {
            tokio::select! {
                changed = control.changed() => {
                    if changed.is_ok() {
                        let sig = control.borrow().clone();
                        match sig {
                            ControlSignal::Paused => { let _ = f.flush().await; return Err("__PAUSED__".into()); }
                            ControlSignal::Cancelled => { drop(f); let _ = std::fs::remove_file(&part); return Err("__CANCELLED__".into()); }
                            ControlSignal::Running => {}
                        }
                    }
                }
                chunk = stream.next() => {
                    match chunk {
                        Some(Ok(bytes)) => {
                            f.write_all(&bytes).await.map_err(|e| e.to_string())?;
                            let n = bytes.len() as u64;
                            downloaded += n;
                            if let Some(m) = self.meter() {
                                m.add_download_bytes(n);
                            }
                            if last_emit.elapsed() >= Duration::from_millis(200) {
                                let elapsed = start.elapsed().as_secs_f64().max(0.05);
                                let bps = downloaded as f64 / elapsed;
                                job.downloaded_bytes = downloaded;
                                job.speed_text = fmt_speed(bps);
                                if let Some(tot) = job.total_bytes.filter(|&t| t > 0) {
                                    job.progress_percent = (downloaded as f64 / tot as f64 * 100.0).clamp(0.0, 99.5);
                                }
                                job.updated_at = utc_now_iso();
                                self.emit_job(job);
                                last_emit = Instant::now();
                            }
                        }
                        Some(Err(e)) => {
                            drop(f);
                            let _ = std::fs::remove_file(&part);
                            return Err(format!("Download interrupted: {e}"));
                        }
                        None => break,
                    }
                }
            }
        }
        let _ = f.flush().await;
        drop(f);
        if downloaded == 0 {
            let _ = std::fs::remove_file(&part);
            return Err("Downloaded media was empty (0 bytes).".into());
        }
        if target.exists() {
            let _ = std::fs::remove_file(target);
        }
        std::fs::rename(&part, target).map_err(|e| e.to_string())?;
        Ok(target.to_path_buf())
    }

    async fn download_with_ytdlp(
        &self,
        job: &mut SocialDownloadJob,
        media_ref: &EphemeralMediaRef,
        target: &Path,
        settings: &AppSettings,
        mut control: watch::Receiver<ControlSignal>,
    ) -> Result<PathBuf, String> {
        let tools = self.deps.resolve_all_paths(settings);
        let ytdlp = tools
            .ytdlp
            .as_ref()
            .ok_or_else(|| "yt-dlp not found. Install it in Settings → Updates & Dependencies.".to_string())?;
        let parent = target.parent().unwrap_or_else(|| Path::new("."));
        let _ = std::fs::create_dir_all(parent);
        let stem = target.file_stem().and_then(|s| s.to_str()).unwrap_or("social_media");
        let tpl = parent.join(format!("{stem}.%(ext)s"));

        // Keep ephemeral DPAPI-decrypted cookie alive only for this single process call!
        let _eph = if job.use_authenticated_session && (settings.social_auth_enabled || job.platform == SocialPlatform::X) {
            let preferred = if job.platform == SocialPlatform::X {
                settings.active_x_cookie_profile_id.as_deref()
            } else {
                settings.active_social_cookie_profile_id.as_deref()
            };
            self.cookies
                .list_candidate_profiles_for_platform(job.platform, preferred)
                .into_iter()
                .next()
                .and_then(|p| self.cookies.materialize_ephemeral(Some(&p.profile_id)))
        } else {
            None
        };

        let caps = self.providers.get_ytdlp_caps(ytdlp).await;
        let mut cmd = Command::new(ytdlp);
        cmd.kill_on_drop(true);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(CREATE_NO_WINDOW);
        push_ytdlp_isolation_args(&mut cmd, &caps);
        // For Instagram posts/carousels, avoid `--no-playlist` and select the exact carousel item.
        if job.platform == SocialPlatform::Instagram {
            if caps.playlist_items && job.asset_index > 0 {
                cmd.args(["--playlist-items", &job.asset_index.to_string()]);
            }
        } else {
            cmd.arg("--no-playlist");
        }
        cmd.args([
            "--no-color",
            "--newline",
            "--encoding",
            "utf-8",
            "--referer",
            platform_referer(job.platform),
        ]);
        let chosen_fid = media_ref
            .ytdlp_format_id
            .as_ref()
            .or(job.ytdlp_format_id.as_ref());
        if let Some(fid) = chosen_fid {
            cmd.args(["-f", fid]);
            if fid.contains('+') {
                let merge_ext = match job.original_format.as_str() {
                    "mkv" => "mkv",
                    "webm" => "webm",
                    _ => "mp4",
                };
                cmd.args(["--merge-output-format", merge_ext]);
            }
        }
        if let Some(ref deno) = tools.deno {
            if deno.is_file() {
                cmd.args(["--js-runtimes", &format!("deno:{}", deno.to_string_lossy())]);
            }
        }
        if let Some(ref ff) = tools.ffmpeg {
            if let Some(d) = ff.parent() {
                cmd.args(["--ffmpeg-location", &d.to_string_lossy()]);
            }
        }
        if let Some(ref eph) = _eph {
            cmd.arg("--cookies").arg(eph.path());
        }
        if !settings.proxy_url.trim().is_empty() {
            cmd.args(["--proxy", &settings.proxy_url]);
        }
        let _tx_guard = self.meter().map(|m| m.begin_transfer());
        let meter_cb = self.meter();
        let last_dl = Arc::new(std::sync::atomic::AtomicU64::new(0));
        cmd.arg("-o")
            .arg(&tpl)
            .arg("--progress-template")
            .arg("download:IMD_SPROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s")
            .arg("--print")
            .arg("after_move:filepath")
            .arg("--")
            .arg(&job.permalink)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed spawning yt-dlp: {e}"))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let final_out = Arc::new(tokio::sync::Mutex::new(None::<PathBuf>));
        let err_tail = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));
        let fp_cb = final_out.clone();
        let err_cb = err_tail.clone();
        let mut j_cb = job.clone();
        let svc_cb = self.clone();
        let reader_task = tokio::spawn(async move {
            if let Some(so) = stdout {
                let mut lines = BufReader::new(so).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let t = line.trim();
                    if let Some(rest) = t.strip_prefix("IMD_SPROG|") {
                        let mut parts = rest.split('|');
                        let dl = parts.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0).max(0.0) as u64;
                        let tot = parts.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0).max(0.0) as u64;
                        let prev = last_dl.swap(dl, std::sync::atomic::Ordering::Relaxed);
                        let delta = if dl >= prev {
                            dl - prev
                        } else if dl < prev / 2 && prev > 100_000 {
                            dl
                        } else {
                            0
                        };
                        if delta > 0 {
                            if let Some(ref m) = meter_cb {
                                m.add_download_bytes(delta);
                            }
                        }
                        if tot > 0 {
                            j_cb.progress_percent = (dl as f64 / tot as f64 * 100.0).clamp(0.0, 99.5);
                            j_cb.downloaded_bytes = dl;
                            j_cb.total_bytes = Some(tot);
                            j_cb.updated_at = utc_now_iso();
                            svc_cb.emit_job(&j_cb);
                        }
                    } else if t.starts_with("[download]") && t.contains('%') {
                        if let Some(pct) = t
                            .split_whitespace()
                            .find_map(|tok| tok.strip_suffix('%')?.parse::<f64>().ok())
                        {
                            j_cb.progress_percent = pct.clamp(0.0, 99.5);
                            j_cb.updated_at = utc_now_iso();
                            svc_cb.emit_job(&j_cb);
                        }
                    } else if Path::new(t).is_file() {
                        *fp_cb.lock().await = Some(PathBuf::from(t));
                    }
                }
            }
        });
        let err_task = tokio::spawn(async move {
            if let Some(se) = stderr {
                let mut lines = BufReader::new(se).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let mut g = err_cb.lock().await;
                    if g.len() >= 15 {
                        g.remove(0);
                    }
                    g.push(line);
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
                            ControlSignal::Cancelled => { let _ = child.kill().await; let _ = child.wait().await; return Err("__CANCELLED__".into()); }
                            ControlSignal::Running => {}
                        }
                    }
                }
            }
        };
        let _ = reader_task.await;
        let _ = err_task.await;
        if !status.success() {
            let tail = crate::logging::redact_secrets(&err_tail.lock().await.join(" | "));
            return Err(if tail.is_empty() {
                "yt-dlp failed downloading this social media item (post may require login, be unavailable, or URL expired).".into()
            } else {
                format!("yt-dlp failed: {tail}")
            });
        }
        let resolved = final_out
            .lock()
            .await
            .clone()
            .unwrap_or_else(|| target.to_path_buf());
        if !resolved.is_file() {
            return Err("yt-dlp exited without producing an output file.".into());
        }
        Ok(resolved)
    }

    fn maybe_finalize_batch(&self, batch_id: Option<&str>) {
        let Some(bid) = batch_id else {
            return;
        };
        let Some(mut batch) = self
            .db
            .get_social_batch_json(bid)
            .and_then(|j| serde_json::from_str::<SocialBatchRecord>(&j).ok())
        else {
            return;
        };
        if batch.status.is_terminal() {
            return;
        }
        let children: Vec<SocialDownloadJob> = batch
            .child_job_ids
            .iter()
            .filter_map(|id| self.get_job(id))
            .collect();
        if children.is_empty() || children.iter().any(|c| !c.status.is_terminal() && c.status != SocialJobStatus::AwaitingAuthorization) {
            return;
        }

        let completed_files: Vec<PathBuf> = children
            .iter()
            .filter(|c| c.status == SocialJobStatus::Completed)
            .filter_map(|c| c.output_path.as_ref().map(PathBuf::from))
            .filter(|p| p.is_file())
            .collect();
        let failed_count = children.iter().filter(|c| c.status != SocialJobStatus::Completed).count();
        if failed_count > 0 {
            batch.warnings.push(format!(
                "{failed_count} item(s) did not complete and were omitted from the combined output."
            ));
        }

        if completed_files.is_empty() {
            batch.status = SocialJobStatus::Failed;
            batch.error_message = Some("No child items completed successfully to build combined output.".into());
            batch.updated_at = utc_now_iso();
            self.emit_batch(&batch);
            return;
        }

        let settings = self.current_settings();
        let conv_tools = self.deps.resolve_converter_tools(&settings);
        let svc = self.clone();
        batch.status = SocialJobStatus::Converting;
        batch.updated_at = utc_now_iso();
        self.emit_batch(&batch);

        tokio::spawn(async move {
            let base = PathBuf::from(&batch.destination_dir);
            let _ = std::fs::create_dir_all(&base);
            let res = match batch.strategy {
                SocialOutputStrategy::ZipPackage => {
                    let out = make_unique_path(&base.join(format!("{}.zip", batch.package_name)));
                    let files = completed_files.clone();
                    tokio::task::spawn_blocking(move || package_files_to_zip(&files, &out))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                }
                SocialOutputStrategy::CombinePdf => {
                    let out = make_unique_path(&base.join(format!("{}.pdf", batch.package_name)));
                    let files = completed_files.clone();
                    tokio::task::spawn_blocking(move || combine_images_to_pdf(&files, &out))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                }
                SocialOutputStrategy::CombineContactSheet => {
                    let out = make_unique_path(&base.join(format!("{}_contact_sheet.png", batch.package_name)));
                    let files = completed_files.clone();
                    tokio::task::spawn_blocking(move || combine_images_to_contact_sheet(&files, &out))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                }
                SocialOutputStrategy::CombineAnimatedGif => {
                    let out = make_unique_path(&base.join(format!("{}.gif", batch.package_name)));
                    let files = completed_files.clone();
                    tokio::task::spawn_blocking(move || combine_images_to_animated_gif(&files, &out))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                }
                SocialOutputStrategy::CombineVideo => {
                    let out = make_unique_path(&base.join(format!("{}_combined.mp4", batch.package_name)));
                    combine_videos_ffmpeg(&completed_files, &out, &conv_tools, batch.allow_reencode_combine).await
                }
                SocialOutputStrategy::Separate => Ok((base.clone(), Vec::new())),
            };

            match res {
                Ok((out_path, warns)) => {
                    batch.warnings.extend(warns);
                    batch.combined_output_path = Some(out_path.to_string_lossy().to_string());
                    batch.status = SocialJobStatus::Completed;
                    batch.error_message = None;
                    if !batch.retain_individual_files && batch.strategy != SocialOutputStrategy::Separate {
                        for p in &completed_files {
                            let _ = std::fs::remove_file(p);
                        }
                    }
                }
                Err(e) => {
                    batch.status = SocialJobStatus::Failed;
                    batch.error_message = Some(format!(
                        "Combined output failed: {e}. Individual downloaded files were preserved."
                    ));
                }
            }
            batch.updated_at = utc_now_iso();
            svc.emit_batch(&batch);
        });
    }

    fn handle_panic(&self, job_id: String, msg: String) {
        if let Some(mut job) = self.get_job(&job_id) {
            job.status = SocialJobStatus::Failed;
            job.error_message = Some(format!("Unexpected worker error: {msg}"));
            job.updated_at = utc_now_iso();
            self.emit_job(&job);
            self.maybe_finalize_batch(job.batch_id.as_deref());
        }
    }
}

struct SocialJobRunner {
    service: SocialService,
}

#[async_trait]
impl JobRunner for SocialJobRunner {
    async fn execute(&self, job_id: String, control: watch::Receiver<ControlSignal>) {
        self.service.run_scheduled_job(job_id, control).await;
    }

    async fn on_panic(&self, job_id: String, error_message: String) {
        self.service.handle_panic(job_id, error_message);
    }
}

fn strategy_str(s: SocialOutputStrategy) -> &'static str {
    match s {
        SocialOutputStrategy::Separate => "separate",
        SocialOutputStrategy::ZipPackage => "zip_package",
        SocialOutputStrategy::CombinePdf => "combine_pdf",
        SocialOutputStrategy::CombineContactSheet => "combine_contact_sheet",
        SocialOutputStrategy::CombineVideo => "combine_video",
        SocialOutputStrategy::CombineAnimatedGif => "combine_animated_gif",
    }
}

pub fn render_social_folder(
    base_dir: &str,
    template: &str,
    platform: SocialPlatform,
    author: &str,
    published_at: Option<&str>,
    post_id: &str,
) -> PathBuf {
    let date_part = published_at
        .and_then(|d| d.get(0..10))
        .filter(|d| d.len() == 10 && d.chars().nth(4) == Some('-'))
        .map(str::to_string)
        .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
    let clean_author = sanitize_filename_component(author, "unknown", 60).replace("..", "_");
    let clean_post = sanitize_filename_component(post_id, "post", 80).replace("..", "_");
    let expanded = template
        .replace("{platform}", platform.display_name())
        .replace("{author}", &clean_author)
        .replace("{username}", &clean_author)
        .replace("{date}", &date_part)
        .replace("{post_id}", &clean_post);
    let mut path = PathBuf::from(base_dir);
    for seg in expanded.split(['/', '\\']) {
        let s = seg.trim();
        if s.is_empty() || s == "." || s == ".." {
            continue;
        }
        path.push(sanitize_filename_component(s, "item", 80).replace("..", "_"));
    }
    path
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
