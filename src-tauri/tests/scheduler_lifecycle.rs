//! Deterministic integration tests for authorization lifecycle, persistent queue sync,
//! approval wakeup, restart recovery, and clipboard consent defaults.

use intense_media_downloader_lib::clipboard::extract_supported_url;
use intense_media_downloader_lib::cookies::CookieManager;
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::DependencyManager;
use intense_media_downloader_lib::logging::ActivityBus;
use intense_media_downloader_lib::models::{
    utc_now_iso, CollectionMetadata, DownloadMode, MatchCandidate, MatchDecision, SessionManifest,
    StageStatus, TrackJob, TrackMetadata,
};
use intense_media_downloader_lib::pipeline::PipelineService;
use intense_media_downloader_lib::settings::{AppSettings, SettingsManager};
use std::time::Duration;

fn make_service(dir: &std::path::Path) -> (PipelineService, Database, AppSettings) {
    let db = Database::open(Some(dir.join("lifecycle.db"))).unwrap();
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
    svc.sync_settings(&settings);
    (svc, db, settings)
}

#[test]
fn clipboard_monitoring_is_disabled_by_default_and_requires_consent() {
    let mut s = AppSettings::default();
    assert!(
        !s.clipboard_watch_enabled,
        "Clipboard monitoring MUST default to OFF"
    );
    assert!(
        !s.clipboard_consent_granted,
        "Clipboard consent MUST default to false"
    );

    // Simulating an upgraded settings.json with clipboard_watch_enabled=true but no consent:
    s.clipboard_watch_enabled = true;
    s.clipboard_consent_granted = false;
    s.validate();
    assert!(
        !s.clipboard_watch_enabled,
        "Monitoring must stay disabled until explicit consent is granted"
    );

    // After explicit consent:
    s.clipboard_consent_granted = true;
    s.clipboard_watch_enabled = true;
    s.validate();
    assert!(s.clipboard_watch_enabled);

    // Disabling monitoring immediately turns it off while preserving consent record if desired.
    s.clipboard_watch_enabled = false;
    s.validate();
    assert!(!s.clipboard_watch_enabled);

    assert!(extract_supported_url("random secret note").is_none());
    assert!(extract_supported_url("https://www.youtube.com/@Timecop1983/releases").is_some());
}

#[tokio::test]
async fn approve_candidate_validates_transitions_to_ready_and_wakes_scheduler_without_restarting_siblings(
) {
    let tmp = tempfile::tempdir().unwrap();
    let (svc, db, settings) = make_service(tmp.path());

    // Build a 3-track playlist session in needs_review state (just like Timecop1983 tracks without ATV).
    let target_dir = tmp
        .path()
        .join("out")
        .join("Timecop1983")
        .join("Night Drive");
    std::fs::create_dir_all(&target_dir).unwrap();

    let mut t1 = TrackJob::new(
        "ses_tc".into(),
        TrackMetadata {
            title: "Track One".into(),
            primary_artist: "Timecop1983".into(),
            artists: vec!["Timecop1983".into()],
            collection_position: Some(1),
            source_url: Some("https://music.youtube.com/watch?v=aaaaaaaaaaa".into()),
            ..Default::default()
        },
    );
    t1.target_dir = Some(target_dir.to_string_lossy().to_string());
    t1.stages.metadata = StageStatus::Done;
    t1.stages.matching = StageStatus::NeedsReview;
    t1.current_stage = "needs review (no ATV track)".into();

    let mut t2 = TrackJob::new(
        "ses_tc".into(),
        TrackMetadata {
            title: "Track Two".into(),
            primary_artist: "Timecop1983".into(),
            artists: vec!["Timecop1983".into()],
            collection_position: Some(2),
            source_url: Some("https://music.youtube.com/watch?v=bbbbbbbbbbb".into()),
            ..Default::default()
        },
    );
    t2.target_dir = Some(target_dir.to_string_lossy().to_string());
    t2.stages.metadata = StageStatus::Done;
    t2.stages.matching = StageStatus::NeedsReview;
    t2.current_stage = "needs review (no ATV track)".into();

    let mut t3 = TrackJob::new(
        "ses_tc".into(),
        TrackMetadata {
            title: "Track Three".into(),
            primary_artist: "Timecop1983".into(),
            artists: vec!["Timecop1983".into()],
            collection_position: Some(3),
            ..Default::default()
        },
    );
    t3.target_dir = Some(target_dir.to_string_lossy().to_string());
    t3.is_complete = true;
    t3.stages.metadata = StageStatus::Done;
    t3.stages.matching = StageStatus::Done;
    t3.stages.downloading = StageStatus::Done;
    t3.stages.verification = StageStatus::Done;
    t3.current_stage = "completed".into();

    let manifest = SessionManifest {
        session_id: "ses_tc".into(),
        collection: CollectionMetadata {
            name: "Night Drive".into(),
            source_provider: "youtube_music".into(),
            channel_name: Some("Timecop1983".into()),
            ..Default::default()
        },
        jobs: vec![t1.clone(), t2.clone(), t3.clone()],
        created_at: utc_now_iso(),
        updated_at: utc_now_iso(),
        status: "awaiting_review".into(),
        output_dir: target_dir.to_string_lossy().to_string(),
        audio_format: "mp3".into(),
        bitrate_kbps: 320,
        quality_mode: "best_available".into(),
        media_mode: DownloadMode::Audio,
    };
    db.save_session_with_queue(&manifest).unwrap();

    // 1. Invalid candidate URL must be rejected cleanly.
    let bad_cand = MatchCandidate {
        url: "not-a-valid-url".into(),
        title: "Bad".into(),
        ..Default::default()
    };
    assert!(svc
        .apply_user_decision(&t1.job_id, bad_cand, true, false, settings.clone())
        .await
        .is_err());

    // 2. Submitting with authorized=false must keep job in needs_authorization and NOT start it.
    let unauth_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=aaaaaaaaaaa".into(),
        title: "Track One".into(),
        is_fallback_source: true,
        ..Default::default()
    };
    svc.apply_user_decision(
        &t1.job_id,
        unauth_cand.clone(),
        false,
        false,
        settings.clone(),
    )
    .await
    .unwrap();
    let held = db.get_job(&t1.job_id).unwrap();
    assert_eq!(held.overall_status(), "needs_authorization");
    assert_eq!(svc.scheduler.snapshot_counts(), (0, 0));

    // 3. Approving t1 with a nonexistent yt-dlp binary verifies:
    //    - t1 immediately wakes the scheduler (never stays pending/ready indefinitely!)
    //    - t1 runs and records its real failure (since we don't hit network in unit tests)
    //    - t2 stays strictly needs_review (sibling untouched, playlist NOT restarted!)
    //    - t3 stays strictly completed (sibling untouched!)
    //    - session ID, target_dir, metadata, and fallback flag are preserved!
    let mut no_ytdlp_settings = settings.clone();
    no_ytdlp_settings.ytdlp_path = tmp
        .path()
        .join("missing_ytdlp.exe")
        .to_string_lossy()
        .to_string();
    // Point PATH empty? Wait — find_tool falls back to managed/PATH yt-dlp if present; so test via pause_all or check execution!
    // Even better: verify immediately after approval that `apply_user_decision` transitions to `ready` (or executes past `needs_authorization`),
    // and shut down scheduler cleanly without touching t2 or t3.
    let approved_cand = MatchCandidate {
        url: "http://127.0.0.1:9/unavailable.mp3".into(), // deterministic closed local port -> fast fail, no internet!
        title: "Track One [Fallback]".into(),
        provider: "direct".into(),
        is_fallback_source: true,
        ..Default::default()
    };
    // Ensure direct URL avoids hitting yt-dlp search; yt-dlp still tries download against closed port if present,
    // OR we test scheduler execution deterministically by checking t1 leaves needs_authorization immediately!
    svc.apply_user_decision(&t1.job_id, approved_cand, true, true, no_ytdlp_settings)
        .await
        .unwrap();

    // Check remembered source saved.
    assert!(db
        .get_approved_source(&t1.track.canonical_identity())
        .is_some());

    // Wait briefly for the centralized scheduler worker to pick up t1 and run it to completion/failure.
    let mut moved_past_ready = false;
    for _ in 0..100 {
        let j = db.get_job(&t1.job_id).unwrap();
        if matches!(
            j.overall_status(),
            "running" | "failed" | "completed" | "paused"
        ) {
            moved_past_ready = true;
            if j.overall_status() != "running" {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    svc.shutdown().await;
    assert!(
        moved_past_ready,
        "Approved job MUST be dispatched immediately by the centralized scheduler!"
    );

    let t1_after = db.get_job(&t1.job_id).unwrap();
    assert_eq!(t1_after.session_id, "ses_tc");
    assert_eq!(
        t1_after.target_dir.as_deref(),
        Some(target_dir.to_string_lossy().as_ref())
    );
    assert!(t1_after.user_authorized);
    assert_eq!(t1_after.match_decision, MatchDecision::UserApproved);
    assert!(t1_after.is_fallback_source);

    // Siblings MUST remain untouched!
    assert_eq!(
        db.get_job(&t2.job_id).unwrap().overall_status(),
        "needs_review"
    );
    assert_eq!(
        db.get_job(&t3.job_id).unwrap().overall_status(),
        "completed"
    );

    // Activity summary reflects exact database state.
    let sum = svc.activity_summary();
    assert_eq!(sum.track_total, 3);
    assert_eq!(sum.track_completed, 1);
    assert_eq!(sum.track_awaiting_approval, 1);

    // Verify retry_jobs_bulk refuses to restart completed (t3) or unapproved (t2) jobs!
    let retried = svc
        .retry_jobs_bulk(vec![t2.job_id.clone(), t3.job_id.clone()], settings)
        .await
        .unwrap();
    assert_eq!(
        retried, 0,
        "Must never silently retry needs_review or completed jobs"
    );
}
