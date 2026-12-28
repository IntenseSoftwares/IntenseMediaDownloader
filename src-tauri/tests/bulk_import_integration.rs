//! Integration tests for Bulk Import: Telegram regression fixture, batch submission into the
//! centralized JobScheduler, duplicate-active-job protection, restart recovery, and history isolation.

use intense_media_downloader_lib::bulk_import::{
    extract_from_path, extract_from_text, ExistingHistoryIndex,
};
use intense_media_downloader_lib::cookies::CookieManager;
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::DependencyManager;
use intense_media_downloader_lib::logging::ActivityBus;
use intense_media_downloader_lib::models::{
    AuthorizationMode, BulkDuplicateMode, BulkItemStatus, BulkQueueRequest, DownloadMode,
    StageStatus,
};
use intense_media_downloader_lib::pipeline::PipelineService;
use intense_media_downloader_lib::settings::{AppSettings, SettingsManager};
use std::path::Path;
use std::time::Duration;

fn make_service(dir: &Path) -> (PipelineService, Database, AppSettings) {
    let db = Database::open(Some(dir.join("bulk_test.db"))).unwrap();
    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), Some(dir.join("cookies")));
    let logs = ActivityBus::new();
    let svc = PipelineService::new(db.clone(), deps, cookies, logs);
    let mut settings = SettingsManager::new(Some(dir.join("settings.json"))).get();
    settings.output_dir = dir.join("out").to_string_lossy().to_string();
    settings.enrich_metadata = false;
    settings.embed_artwork = false;
    settings.create_folder_icons = false;
    settings.max_retries = 0;
    settings.concurrency = 2;
    settings.playlist_concurrency = 2;
    svc.sync_settings(&settings);
    (svc, db, settings)
}

#[tokio::test]
async fn chatexport_zip_submits_all_15_tracks_in_one_batch_without_deadlock_or_duplicates() {
    let tmp = tempfile::tempdir().unwrap();
    let (svc, db, settings) = make_service(tmp.path());

    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("ChatExport_2026-12-29.zip");
    let history = db.build_bulk_history_index(DownloadMode::Audio);
    let mut extracted = extract_from_path(&fixture, DownloadMode::Audio, &history).unwrap();

    assert_eq!(extracted.total_found, 15);
    assert_eq!(extracted.valid_count, 15);
    assert_eq!(extracted.chat_title.as_deref(), Some("Download songs"));

    // Seed synthetic titles so submission exercises the full DB/scheduler pipeline offline & deterministically.
    for (i, item) in extracted.items.iter_mut().enumerate() {
        item.title = Some(format!("Song {}", i + 1));
    }

    // Pause scheduler immediately after validating submission so tests don't make live network requests.
    let req = BulkQueueRequest {
        import_id: None,
        source_type: extracted.source_type.clone(),
        source_label: extracted.source_label.clone(),
        chat_title: extracted.chat_title.clone(),
        media_mode: DownloadMode::Audio,
        duplicate_mode: BulkDuplicateMode::SkipDuplicates,
        items: extracted.items.clone(),
    };

    // Use a separate shut-down scheduler? Even better: test live submission, then immediately pause_all + shutdown
    // so jobs enter `track_jobs`, `persistent_queue`, and `sessions` atomically without stalling!
    let res = svc.submit_bulk_import(req, settings.clone()).await.unwrap();
    svc.pause_all().await;
    svc.shutdown().await;

    assert_eq!(res.queued_items, 15);
    assert_eq!(res.queued_jobs, 15);
    assert_eq!(res.skipped_duplicates, 0);
    assert_eq!(res.skipped_active, 0);
    assert_eq!(res.failed_items, 0);

    let batch_sid = res
        .batch_session_id
        .clone()
        .expect("Expected one batch session ID");
    let session = db
        .get_session(&batch_sid)
        .expect("Batch session must be persisted");
    assert_eq!(session.jobs.len(), 15);
    assert_eq!(session.media_mode, DownloadMode::Audio);
    assert_eq!(session.audio_format, settings.audio_format);
    assert_eq!(session.output_dir, settings.output_dir);

    // Verify exact original message order preserved across all 15 jobs!
    for (idx, job) in session.jobs.iter().enumerate() {
        let expected_url = &extracted.items[idx].original_url;
        assert_eq!(job.track.source_url.as_deref(), Some(expected_url.as_str()));
        assert_eq!(job.track.collection_position, Some((idx + 1) as u32));
    }

    // Verify import history saved without duplicating full chat messages.
    let imports = db.list_bulk_imports(20);
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].total_found, 15);
    assert_eq!(imports[0].accepted_count, 15);
    assert_eq!(imports[0].chat_title.as_deref(), Some("Download songs"));

    // Verify reopening the import and trying to re-queue creates ZERO duplicate active jobs!
    let detail = db.get_bulk_import_detail(&imports[0].import_id).unwrap();
    assert_eq!(detail.items.len(), 15);
    let mut retry_items = detail.items.clone();
    for it in &mut retry_items {
        it.selected = true;
    }
    let dup_res = svc
        .submit_bulk_import(
            BulkQueueRequest {
                import_id: Some(detail.record.import_id.clone()),
                source_type: detail.record.source_type.clone(),
                source_label: detail.record.source_label.clone(),
                chat_title: detail.record.chat_title.clone(),
                media_mode: DownloadMode::Audio,
                duplicate_mode: BulkDuplicateMode::IncludeDuplicates,
                items: retry_items,
            },
            settings.clone(),
        )
        .await
        .unwrap();
    assert_eq!(
        dup_res.queued_jobs, 0,
        "Even with IncludeDuplicates, active jobs must NEVER be duplicated!"
    );
    assert_eq!(dup_res.skipped_active, 15);

    // Simulate restart recovery: mark first job as orphaned `running`, second as `needs_authorization`.
    let mut j0 = session.jobs[0].clone();
    j0.stages.downloading = StageStatus::Running;
    db.sync_job_transition(&j0, None).unwrap();

    let mut j1 = session.jobs[1].clone();
    j1.stages.downloading = StageStatus::Pending;
    j1.stages.matching = StageStatus::NeedsAuthorization;
    db.sync_job_transition(&j1, None).unwrap();

    let reconciled = svc.reconcile_on_startup().unwrap();
    assert_eq!(reconciled, 1);
    assert_eq!(db.get_job(&j0.job_id).unwrap().overall_status(), "paused");
    assert_eq!(
        db.get_job(&j1.job_id).unwrap().overall_status(),
        "needs_authorization"
    );
    let resumable = db.load_incomplete_queue_jobs();
    assert!(resumable.iter().any(|j| j.job_id == j0.job_id));
    assert!(
        !resumable.iter().any(|j| j.job_id == j1.job_id),
        "needs_authorization job must NOT auto-resume"
    );

    // Verify clearing import history leaves download sessions & jobs completely intact!
    let cleared = db.clear_bulk_imports().unwrap();
    assert_eq!(cleared, 1);
    assert!(db.list_bulk_imports(20).is_empty());
    assert!(db.get_session(&batch_sid).is_some());
    assert_eq!(db.get_session(&batch_sid).unwrap().jobs.len(), 15);
}

#[tokio::test]
async fn bulk_import_respects_duplicate_modes_unsupported_separation_and_auth_isolation() {
    let tmp = tempfile::tempdir().unwrap();
    let (svc, db, mut settings) = make_service(tmp.path());
    settings.authorization_mode = AuthorizationMode::AuthorizedOnly;

    let text = r#"
https://music.youtube.com/watch?v=pacvx0CKG_w
https://www.youtube.com/watch?v=pacvx0CKG_w&si=dup
https://youtu.be/FnZalcLKMuA
https://example.org/not-media
"#;
    let mut extracted = extract_from_text(
        text,
        DownloadMode::Audio,
        "Mixed Paste",
        &ExistingHistoryIndex::default(),
    )
    .unwrap();
    assert_eq!(extracted.total_found, 4);
    assert_eq!(extracted.valid_count, 2);
    assert_eq!(extracted.duplicate_count, 1);
    assert_eq!(extracted.unsupported_count, 1);

    // Select everything including unsupported & duplicate; backend MUST enforce validation & dedup.
    for (i, it) in extracted.items.iter_mut().enumerate() {
        it.selected = true;
        if it.status != BulkItemStatus::Unsupported {
            it.title = Some(format!("Track {i}"));
        }
    }

    let res = svc
        .submit_bulk_import(
            BulkQueueRequest {
                import_id: None,
                source_type: extracted.source_type,
                source_label: extracted.source_label,
                chat_title: None,
                media_mode: DownloadMode::Audio,
                duplicate_mode: BulkDuplicateMode::SkipDuplicates,
                items: extracted.items,
            },
            settings,
        )
        .await
        .unwrap();

    // Wait briefly so we confirm scheduler does not deadlock on shutdown.
    tokio::time::sleep(Duration::from_millis(20)).await;
    svc.pause_all().await;
    svc.shutdown().await;

    assert_eq!(res.queued_jobs, 2);
    assert_eq!(res.skipped_duplicates, 1);
    assert_eq!(res.failed_items, 1); // unsupported item rejected cleanly
    assert!(
        db.build_bulk_history_index(DownloadMode::Audio)
            .active_keys
            .len()
            >= 2
    );
    // Video mode history index must remain separate from audio-mode YouTube jobs!
    assert!(!db
        .build_bulk_history_index(DownloadMode::Video)
        .active_keys
        .contains("youtube:video:pacvx0CKG_w"));
}
