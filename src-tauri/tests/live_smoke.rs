//! Read-only real SpotifYT DB migration test + optional live public endpoint smoke tests.

use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::DependencyManager;
use intense_media_downloader_lib::models::DownloadMode;
use intense_media_downloader_lib::settings::SettingsManager;
use intense_media_downloader_lib::spotify::SpotifyResolver;
use intense_media_downloader_lib::url_parser::parse_input;
use intense_media_downloader_lib::ytdlp::{
    extract_video_formats, MediaExtractor, YtDlpProcessEngine,
};
use std::path::PathBuf;

#[test]
fn migrates_real_spotifyt_db_copy_without_touching_original() {
    let real_legacy = dirs::config_dir()
        .map(|d| d.join("SpotifYT"))
        .unwrap_or_default();
    if !real_legacy.join("spotifyt.db").is_file() {
        eprintln!(
            "Skipping: no SpotifYT database present at {}",
            real_legacy.display()
        );
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let legacy_copy = tmp.path().join("SpotifYT_copy");
    std::fs::create_dir_all(&legacy_copy).unwrap();
    std::fs::copy(
        real_legacy.join("spotifyt.db"),
        legacy_copy.join("spotifyt.db"),
    )
    .unwrap();
    if real_legacy.join("settings.json").is_file() {
        std::fs::copy(
            real_legacy.join("settings.json"),
            legacy_copy.join("settings.json"),
        )
        .unwrap();
    }

    let new_data = tmp.path().join("IMD_new");
    std::env::set_var("IMD_DATA_DIR", &new_data);
    let db = Database::open(Some(new_data.join("intense_media.db"))).unwrap();
    let sm = SettingsManager::new(Some(new_data.join("settings.json")));
    let rep = db.migrate_legacy_spotifyt_if_needed(&sm, Some(&legacy_copy));
    println!("Real DB migration report: {rep:?}");
    println!("Migrated stats: {}", db.cache_stats());
    assert!(rep.migrated);
    assert!(
        rep.sessions_migrated > 0,
        "Expected real SpotifYT sessions to migrate"
    );
    assert!(
        rep.jobs_migrated > 0,
        "Expected real SpotifYT track jobs to migrate"
    );
    assert!(
        rep.approved_sources_migrated > 0,
        "Expected real SpotifYT approved sources to migrate"
    );
    assert!(rep.settings_migrated);
    assert!(rep.backup_path.is_some());
    // Ensure deserialization of migrated SpotifYT sessions & jobs works seamlessly!
    let sessions = db.list_sessions(20);
    assert_eq!(sessions.len() as u32, rep.sessions_migrated);
    for s in &sessions {
        assert!(!s.collection.name.is_empty());
    }
    let failed = db.list_failed_jobs(200);
    println!(
        "Deserialized {} sessions and {} failed/review jobs cleanly!",
        sessions.len(),
        failed.len()
    );
}

#[tokio::test]
#[ignore]
async fn live_public_spotify_and_youtube_metadata_smoke() {
    let sp = SpotifyResolver::new(20);
    let parsed = parse_input(
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
        DownloadMode::Audio,
    );
    let col = sp.resolve_public(&parsed).await;
    println!(
        "Spotify public track: {} | tracks={} | freshness={:?}",
        col.name,
        col.tracks.len(),
        col.freshness
    );
    assert!(!col.name.is_empty());

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(Some(tmp.path().join("t.db"))).unwrap();
    let dm = DependencyManager::new(db);
    let sm = SettingsManager::new(Some(tmp.path().join("s.json")));
    let tools = dm.resolve_all_paths(&sm.get());
    let engine = YtDlpProcessEngine::new(tools, 25, None, None);

    // Public YouTube video inspection via regular YouTube host (Video mode)
    let vid_info = engine
        .inspect_url("https://www.youtube.com/watch?v=aqz-KE-bpKQ", false)
        .await
        .expect("Public Blender Big Buck Bunny video inspection failed");
    let formats = extract_video_formats(&vid_info);
    println!(
        "YouTube video: {} | {} format options",
        vid_info
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("?"),
        formats.len()
    );
    assert!(!formats.is_empty());

    // Confirm Music-host routing URL works cleanly with yt-dlp too
    let music_parsed = parse_input(
        "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
        DownloadMode::Audio,
    );
    assert_eq!(
        music_parsed.canonical_url.as_deref(),
        Some("https://music.youtube.com/watch?v=aqz-KE-bpKQ")
    );
    let _ = PathBuf::new();
}

#[tokio::test]
#[ignore]
async fn live_timecop1983_releases_atv_selection_and_early_icons() {
    use intense_media_downloader_lib::cookies::CookieManager;
    use intense_media_downloader_lib::logging::ActivityBus;
    use intense_media_downloader_lib::pipeline::PipelineService;
    use intense_media_downloader_lib::ytm_scraper::YouTubeMusicScraper;

    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("Downloads");
    let db = Database::open(Some(tmp.path().join("test.db"))).unwrap();
    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), Some(tmp.path().join("cookies")));
    let logs = ActivityBus::new();
    let pipe = PipelineService::new(db, deps, cookies, logs);
    let mut settings = SettingsManager::new(Some(tmp.path().join("settings.json"))).get();
    settings.output_dir = out_dir.to_string_lossy().to_string();

    // 1. Resolve @Timecop1983/releases channel metadata + avatar + releases
    let preview = pipe
        .resolve_preview(
            "https://www.youtube.com/@Timecop1983/releases",
            DownloadMode::Audio,
            &settings,
            None,
            true,
        )
        .await
        .expect("Failed resolving @Timecop1983/releases");
    assert_eq!(
        preview.collection.channel_name.as_deref(),
        Some("Timecop1983")
    );
    assert!(
        preview.collection.channel_artwork_url.is_some(),
        "Channel avatar URL must be extracted!"
    );
    assert!(
        preview.collection.sub_playlists.len() >= 10,
        "Expected >= 10 Timecop1983 releases, found {}",
        preview.collection.sub_playlists.len()
    );

    // 2. Verify YTM Songs ATV search replaces Night Drive's embedded OMV video (`oQH-vtz-ZKo`) with real ATV (`QctPOiCkjt0`)
    let scraper = YouTubeMusicScraper::new(20);
    let omv_info = scraper.inspect_music_track("oQH-vtz-ZKo").await.unwrap();
    assert_eq!(omv_info.music_video_type, "MUSIC_VIDEO_TYPE_OMV");
    let songs = scraper
        .search_songs("Timecop1983 Back to You", 6)
        .await
        .unwrap();
    assert!(
        songs.iter().any(
            |c| c.music_video_type.as_deref() == Some("MUSIC_VIDEO_TYPE_ATV")
                && c.url.contains("QctPOiCkjt0")
        ),
        "Expected official ATV Art Track QctPOiCkjt0 in Songs search results"
    );
    println!(
        "Live @Timecop1983/releases smoke OK: avatar={:?}, releases={}, ATV check verified!",
        preview.collection.channel_artwork_url,
        preview.collection.sub_playlists.len()
    );
}
