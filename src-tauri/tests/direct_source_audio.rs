//! Automated regression & integration tests for Audio-mode **Direct Download**
//! (`AudioResolutionStrategy::DirectSourceAudio`).

use async_trait::async_trait;
use intense_media_downloader_lib::activity::from_track_job;
use intense_media_downloader_lib::artwork::{
    atomic_write_bytes, is_audio_artwork_source_eligible, sha256_bytes, ArtworkSourceKind,
};
use intense_media_downloader_lib::cookies::CookieManager;
use intense_media_downloader_lib::db::Database;
use intense_media_downloader_lib::deps::DependencyManager;
use intense_media_downloader_lib::ffmpeg::{verify_duration_preserved, FFmpegTools};
use intense_media_downloader_lib::logging::ActivityBus;
use intense_media_downloader_lib::models::{
    classify_audio_resolution_strategy, AudioResolutionStrategy, CollectionMetadata,
    ConflictPolicy, DownloadMode, MatchCandidate, MatchDecision, MetadataFreshness, QualityMode,
    ResourceType, SessionManifest, StageStatus, TrackJob, TrackMetadata,
};
use intense_media_downloader_lib::naming::render_track_filename;
use intense_media_downloader_lib::pipeline::PipelineService;
use intense_media_downloader_lib::settings::AppSettings;
use intense_media_downloader_lib::tagger::{read_tags, verify_file_metadata_with_opts};
use intense_media_downloader_lib::url_parser::{
    validate_direct_audio_url, DIRECT_DOWNLOAD_SPOTIFY_ERROR,
};
use intense_media_downloader_lib::ytdlp::{
    ControlSignal, MediaExtractor, ProgressUpdate, VideoDownloadRequest,
};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

struct MockMediaExtractor {
    fixture_audio: Option<PathBuf>,
    fail_download: Option<String>,
    inspect_responses: HashMap<String, Result<Value, String>>,
    inspect_delay_ms: u64,
    inspect_calls: Arc<Mutex<Vec<(String, bool)>>>,
    search_calls: Arc<Mutex<Vec<String>>>,
    download_audio_urls: Arc<Mutex<Vec<String>>>,
}

impl MockMediaExtractor {
    fn new() -> Self {
        Self {
            fixture_audio: None,
            fail_download: None,
            inspect_responses: HashMap::new(),
            inspect_delay_ms: 0,
            inspect_calls: Arc::new(Mutex::new(Vec::new())),
            search_calls: Arc::new(Mutex::new(Vec::new())),
            download_audio_urls: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

#[async_trait]
impl MediaExtractor for MockMediaExtractor {
    async fn inspect_url(&self, url: &str, flat_playlist: bool) -> Result<Value, String> {
        self.inspect_calls
            .lock()
            .unwrap()
            .push((url.to_string(), flat_playlist));
        if self.inspect_delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.inspect_delay_ms)).await;
        }
        if let Some(res) = self.inspect_responses.get(url) {
            return res.clone();
        }
        Err("simulated metadata unavailable".to_string())
    }

    async fn search_yt(&self, query: &str, _limit: usize) -> Result<Vec<MatchCandidate>, String> {
        self.search_calls.lock().unwrap().push(query.to_string());
        Err("search_yt must NOT be called for Direct Download".to_string())
    }

    async fn download_audio(
        &self,
        url: &str,
        temp_dir: &Path,
        file_stem: &str,
        _quality_mode: QualityMode,
        _resume_partial: bool,
        _control: watch::Receiver<ControlSignal>,
        _on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
    ) -> Result<PathBuf, String> {
        self.download_audio_urls
            .lock()
            .unwrap()
            .push(url.to_string());
        if let Some(ref err) = self.fail_download {
            return Err(err.clone());
        }
        let src = self
            .fixture_audio
            .as_ref()
            .expect("fixture_audio must be configured");
        std::fs::create_dir_all(temp_dir).map_err(|e| e.to_string())?;
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("mp3");
        let dst = temp_dir.join(format!("{file_stem}.{ext}"));
        std::fs::copy(src, &dst).map_err(|e| e.to_string())?;
        Ok(dst)
    }

    async fn download_video(
        &self,
        _req: VideoDownloadRequest,
        _control: watch::Receiver<ControlSignal>,
        _on_progress: Arc<dyn Fn(ProgressUpdate) + Send + Sync>,
    ) -> Result<Option<PathBuf>, String> {
        Err("download_video must NOT be called for Direct Download".to_string())
    }
}

fn find_ffmpeg_pair() -> (Option<PathBuf>, Option<PathBuf>) {
    let find = |name: &str| -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        let out = Command::new("where.exe").arg(name).output().ok()?;
        #[cfg(not(target_os = "windows"))]
        let out = Command::new("which").arg(name).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let line = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())?
            .to_string();
        let path = PathBuf::from(line);
        path.is_file().then_some(path)
    };
    (find("ffmpeg"), find("ffprobe"))
}

fn build_test_pipeline(dir: &Path, output_dir: &Path) -> (PipelineService, Database, AppSettings) {
    let db = Database::open(Some(dir.join("direct_test.db"))).unwrap();
    let logs = ActivityBus::new();
    let deps = DependencyManager::new(db.clone());
    let cookies = CookieManager::new(db.clone(), Some(dir.join("cookies")));
    let pipeline = PipelineService::new(db.clone(), deps, cookies, logs)
        .with_artwork_cache_dir(dir.join("art_cache"));
    let mut settings = AppSettings::default();
    settings.output_dir = output_dir.to_string_lossy().to_string();
    settings.audio_format = "mp3".to_string();
    settings.bitrate_kbps = 128;
    settings.quality_mode = QualityMode::FixedBitrate;
    settings.enrich_metadata = true;
    settings.embed_artwork = true;
    settings.embed_metadata = true;
    settings.detect_duplicates = true;
    settings.max_retries = 0;
    (pipeline, db, settings)
}

#[test]
fn validates_direct_audio_urls_without_rewriting_or_spotify_routing() {
    let yt_url = "  https://www.youtube.com/watch?v=AbCdEf12345&t=125&si=KeepQuery99  ";
    let ok = validate_direct_audio_url(yt_url).expect("valid youtube URL");
    assert_eq!(
        ok.exact_url,
        "https://www.youtube.com/watch?v=AbCdEf12345&t=125&si=KeepQuery99"
    );
    assert_eq!(ok.origin_provider, "youtube");
    assert_eq!(ok.video_id.as_deref(), Some("AbCdEf12345"));
    assert!(ok.warning.is_none());

    let ytm_url = "https://music.youtube.com/watch?v=ZyXwVu98765&feature=share";
    let ytm_ok = validate_direct_audio_url(ytm_url).unwrap();
    assert_eq!(ytm_ok.exact_url, ytm_url);
    assert_eq!(ytm_ok.origin_provider, "youtube_music");

    let short_with_list = "https://youtu.be/AbCdEf12345?si=Abc&list=PL123456";
    let list_ok = validate_direct_audio_url(short_with_list).unwrap();
    assert_eq!(list_ok.exact_url, short_with_list);
    assert!(list_ok.warning.is_some());

    let other_ok = validate_direct_audio_url("https://soundcloud.com/artist/track?in=mix").unwrap();
    assert_eq!(
        other_ok.exact_url,
        "https://soundcloud.com/artist/track?in=mix"
    );
    assert_eq!(other_ok.origin_provider, "soundcloud");

    for sp in [
        "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
        "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
        "https://spotify.link/abc123",
        "spotify:track:4cOdK2wGLETKBW3PvgPWqT",
    ] {
        let err = validate_direct_audio_url(sp).unwrap_err();
        assert_eq!(err, DIRECT_DOWNLOAD_SPOTIFY_ERROR, "Failed for {sp}");
    }

    assert!(validate_direct_audio_url("Artist - Song Title").is_err());
    assert!(validate_direct_audio_url("C:\\Music\\song.mp3").is_err());
    assert!(validate_direct_audio_url("file:///C:/Music/song.mp3").is_err());
    assert!(validate_direct_audio_url("https://www.youtube.com/playlist?list=PL12345").is_err());
    assert!(validate_direct_audio_url("https://www.youtube.com/@SomeCreator").is_err());
    assert!(validate_direct_audio_url("https://user:pass@example.com/audio.mp3").is_err());
}

#[test]
fn normal_youtube_spotify_and_video_strategies_remain_unchanged() {
    let yt_track = TrackMetadata {
        title: "Normal YT".into(),
        source_url: Some("https://www.youtube.com/watch?v=AbCdEf12345".into()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    assert_eq!(
        classify_audio_resolution_strategy("youtube", DownloadMode::Audio, &yt_track),
        AudioResolutionStrategy::DirectYouTubeAeri
    );
    assert_eq!(
        classify_audio_resolution_strategy("youtube_music", DownloadMode::Audio, &yt_track),
        AudioResolutionStrategy::DirectYouTubeAeri
    );

    let sp_track = TrackMetadata {
        title: "Normal Spotify".into(),
        source_url: Some("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT".into()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    assert_eq!(
        classify_audio_resolution_strategy("spotify", DownloadMode::Audio, &sp_track),
        AudioResolutionStrategy::SpotifyLegacy
    );
    assert_eq!(
        classify_audio_resolution_strategy("youtube", DownloadMode::Video, &yt_track),
        AudioResolutionStrategy::VideoPipeline
    );
    assert_eq!(
        serde_json::to_string(&AudioResolutionStrategy::DirectSourceAudio).unwrap(),
        "\"direct_source_audio\""
    );
}

#[tokio::test]
async fn queue_direct_audio_persists_strategy_and_reports_multiline_errors() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let (pipeline, db, settings) = build_test_pipeline(dir.path(), &out_dir);

    let exact_url = "https://www.youtube.com/watch?v=MashupVid19&t=15&si=OrigToken123";
    let sc_url = "https://soundcloud.com/creator/long-mix?s=1";
    let mut mock = MockMediaExtractor::new();
    mock.inspect_responses.insert(
        exact_url.to_string(),
        Ok(serde_json::json!({
            "title": "My Mashup Set: Part 1? *Live*",
            "webpage_url": "https://music.youtube.com/watch?v=REWRITTEN_ID",
            "duration": 1140.0,
            "uploader": "Creator Channel",
            "thumbnail": "https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg"
        })),
    );
    mock.inspect_responses.insert(
        sc_url.to_string(),
        Ok(serde_json::json!({
            "title": "Late Night SoundCloud Mix",
            "duration": 360.0,
            "thumbnail": "https://i1.sndcdn.com/artworks-000123-t500x500.jpg"
        })),
    );

    let res = pipeline
        .queue_direct_audio_with_extractor(
            vec![
                format!("  {exact_url}  "),
                "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT".to_string(),
                "random search query".to_string(),
                "C:\\Temp\\local.mp3".to_string(),
                "https://www.youtube.com/playlist?list=PL9999".to_string(),
                sc_url.to_string(),
            ],
            settings,
            &mock,
        )
        .await
        .unwrap();

    assert_eq!(res.queued_count, 2);
    assert_eq!(res.failed_count, 4);
    assert_eq!(res.items.len(), 6);
    assert!(res.items[0].ok);
    assert_eq!(
        res.items[0].title.as_deref(),
        Some("My Mashup Set: Part 1? *Live*")
    );
    assert_eq!(
        res.items[0].thumbnail_url.as_deref(),
        Some("https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg")
    );
    assert!(!res.items[1].ok);
    assert_eq!(
        res.items[1].error.as_deref(),
        Some(DIRECT_DOWNLOAD_SPOTIFY_ERROR)
    );
    assert!(!res.items[2].ok);
    assert!(!res.items[3].ok);
    assert!(!res.items[4].ok);
    assert!(res.items[5].ok);
    assert_eq!(
        res.items[5].title.as_deref(),
        Some("Late Night SoundCloud Mix")
    );
    assert_eq!(
        res.items[5].thumbnail_url.as_deref(),
        Some("https://i1.sndcdn.com/artworks-000123-t500x500.jpg")
    );
    assert!(mock.search_calls.lock().unwrap().is_empty());
    let inspected = mock.inspect_calls.lock().unwrap().clone();
    assert_eq!(inspected.len(), 2);
    assert!(inspected.contains(&(exact_url.to_string(), false)));
    assert!(inspected.contains(&(sc_url.to_string(), false)));

    // Verify independent persisted jobs, metadata agreement & strategy survival across simulated pause/restart/retry.
    let yt_job_id = res.items[0].job_id.clone().unwrap();
    let yt_ses_id = res.items[0].session_id.clone().unwrap();
    let sc_job_id = res.items[5].job_id.clone().unwrap();
    assert_ne!(yt_ses_id, res.items[5].session_id.clone().unwrap());

    let mut yt_job = db.get_job(&yt_job_id).unwrap();
    let yt_ses = db.get_session(&yt_ses_id).unwrap();
    assert_eq!(yt_job.origin_provider.as_deref(), Some("youtube"));
    assert_eq!(
        yt_job.resolution_strategy,
        Some(AudioResolutionStrategy::DirectSourceAudio)
    );
    assert_eq!(
        yt_job.effective_audio_strategy(),
        AudioResolutionStrategy::DirectSourceAudio
    );
    assert_eq!(yt_job.track.source_url.as_deref(), Some(exact_url));
    assert_eq!(yt_job.track.title, "My Mashup Set: Part 1? *Live*");
    assert_eq!(
        yt_job.track.artwork_url.as_deref(),
        Some("https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg")
    );
    assert_eq!(yt_job.track.duration_seconds, Some(1140.0));
    assert_eq!(yt_job.track.channel_name.as_deref(), Some("Creator Channel"));
    assert!(yt_job.track.primary_artist.is_empty());
    assert!(yt_job.track.artists.is_empty());
    assert!(yt_job.track.album.is_none());
    assert_eq!(yt_ses.collection.name, "My Mashup Set: Part 1? *Live*");
    assert_eq!(
        yt_ses.collection.artwork_url.as_deref(),
        Some("https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg")
    );
    assert_eq!(
        yt_job.selected_candidate.as_ref().map(|c| c.title.as_str()),
        Some("My Mashup Set: Part 1? *Live*")
    );
    assert_eq!(
        yt_job
            .selected_candidate
            .as_ref()
            .and_then(|c| c.thumbnail_url.as_deref()),
        Some("https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg")
    );
    assert_eq!(yt_job.source_kind.as_deref(), Some("direct_source_audio"));

    // Activity projection must carry the source thumbnail for Downloads/History/Failed UI.
    let act = from_track_job(&yt_job);
    assert_eq!(
        act.thumbnail_url.as_deref(),
        Some("https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg")
    );
    assert_eq!(act.title, "My Mashup Set: Part 1? *Live*");

    // Simulate interruption -> DB reconcile -> reload -> metadata & strategy preserved.
    yt_job.stages.downloading = StageStatus::Running;
    db.sync_job_transition(&yt_job, None).unwrap();
    let reconciled = db.reconcile_interrupted_jobs().unwrap();
    assert_eq!(reconciled, 1);

    let reloaded = db.get_job(&yt_job_id).unwrap();
    assert_eq!(reloaded.overall_status(), "paused");
    assert_eq!(
        reloaded.resolution_strategy,
        Some(AudioResolutionStrategy::DirectSourceAudio)
    );
    assert_eq!(reloaded.origin_provider.as_deref(), Some("youtube"));
    assert_eq!(reloaded.track.source_url.as_deref(), Some(exact_url));
    assert_eq!(reloaded.track.title, "My Mashup Set: Part 1? *Live*");
    assert_eq!(
        reloaded.track.artwork_url.as_deref(),
        Some("https://i.ytimg.com/vi/MashupVid19/maxresdefault.jpg")
    );

    // Ensure multiple direct URLs never cross-contaminate metadata.
    let sc_job = db.get_job(&sc_job_id).unwrap();
    assert_eq!(sc_job.origin_provider.as_deref(), Some("soundcloud"));
    assert_eq!(
        sc_job.resolution_strategy,
        Some(AudioResolutionStrategy::DirectSourceAudio)
    );
    assert_eq!(sc_job.track.title, "Late Night SoundCloud Mix");
    assert_eq!(
        sc_job.track.artwork_url.as_deref(),
        Some("https://i1.sndcdn.com/artworks-000123-t500x500.jpg")
    );
    assert_eq!(sc_job.track.source_url.as_deref(), Some(sc_url));
}

#[test]
fn duration_guard_rejects_4min_truncation_of_19min_source() {
    assert!(verify_duration_preserved(Some(1140.0), Some(1139.2), "mp3").is_ok());
    assert!(verify_duration_preserved(Some(1140.0), Some(1132.0), "m4a").is_ok());
    let err = verify_duration_preserved(Some(1140.0), Some(240.0), "mp3").unwrap_err();
    assert!(err.contains("1140.0") && err.contains("240.0"));
}

#[tokio::test]
async fn direct_download_bypasses_saved_match_and_preserves_19min_duration() {
    let (ffmpeg_path, ffprobe_path) = find_ffmpeg_pair();
    let (Some(ffmpeg_bin), Some(ffprobe_bin)) = (ffmpeg_path, ffprobe_path) else {
        eprintln!("SKIP: ffmpeg/ffprobe not found on PATH");
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("downloads");
    let fixture_path = dir.path().join("mashup_19min.m4a");

    // Generate a real synthetic 19-minute (1140s) silent audio fixture (fast, zero copyright).
    let gen = Command::new(&ffmpeg_bin)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=mono",
            "-t",
            "1140",
            "-c:a",
            "aac",
            "-b:a",
            "32k",
        ])
        .arg(&fixture_path)
        .status()
        .expect("spawn ffmpeg to generate 19min fixture");
    assert!(gen.success(), "ffmpeg fixture generation failed");

    let (pipeline, db, mut settings) = build_test_pipeline(dir.path(), &out_dir);
    settings.ffmpeg_dir = ffmpeg_bin
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    settings.audio_format = "mp3".to_string();
    settings.bitrate_kbps = 64;
    settings.quality_mode = QualityMode::FixedBitrate;
    // Skip artwork/external enrichment requests if any existed; execute_job must skip them anyway.
    let exact_url = "https://www.youtube.com/watch?v=Mashup19Min&t=30&si=PreserveMe";
    let thumb_url = "https://i.ytimg.com/vi/Mashup19Min/maxresdefault.jpg";
    let real_title = "Full 19 Minute Live Mashup (Unedited)";

    // Verify strict catalogue Audio artwork rule STILL rejects ordinary YouTube video thumbnails.
    assert!(!is_audio_artwork_source_eligible(
        thumb_url,
        ArtworkSourceKind::OfficialAlbumArt
    ));
    assert!(!is_audio_artwork_source_eligible(
        thumb_url,
        ArtworkSourceKind::OfficialArtTrackArt
    ));

    // Seed an isolated 16:9 JPEG fixture in the test artwork cache so thumbnail embedding runs
    // end-to-end deterministically without hitting live YouTube or weakening SSRF protections.
    let wide_jpg = {
        let img = image::RgbImage::from_fn(640, 360, |x, _| {
            if x < 90 || x >= 550 {
                image::Rgb([230, 50, 50])
            } else {
                image::Rgb([25, 110, 225])
            }
        });
        let mut buf = Cursor::new(Vec::new());
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
        enc.encode_image(&img).unwrap();
        buf.into_inner()
    };
    let art_cache = dir.path().join("art_cache");
    let cache_key = sha256_bytes(format!("direct_src:{thumb_url}").as_bytes());
    atomic_write_bytes(&art_cache.join(format!("{cache_key}.img")), &wide_jpg).unwrap();
    atomic_write_bytes(&art_cache.join(format!("{cache_key}.mime")), b"image/jpeg").unwrap();

    let mut queue_mock = MockMediaExtractor::new();
    queue_mock.inspect_responses.insert(
        exact_url.to_string(),
        Ok(serde_json::json!({
            "title": real_title,
            "webpage_url": "https://music.youtube.com/watch?v=WRONG_REWRITE",
            "duration": 1140.0,
            "uploader": "Live Mashup Channel",
            "thumbnails": [
                { "url": "https://i.ytimg.com/vi/Mashup19Min/hqdefault.jpg", "width": 480, "height": 360 },
                { "url": thumb_url, "width": 1280, "height": 720 }
            ]
        })),
    );

    let res = pipeline
        .queue_direct_audio_with_extractor(
            vec![exact_url.to_string()],
            settings.clone(),
            &queue_mock,
        )
        .await
        .unwrap();
    let job_id = res.items[0].job_id.clone().unwrap();
    let job = db.get_job(&job_id).unwrap();

    // Seed a conflicting ~4-minute saved approved match for the exact same canonical_identity()!
    let wrong_short_cand = MatchCandidate {
        url: "https://music.youtube.com/watch?v=ShortSong4M".to_string(),
        title: "Wrong 4-Minute Catalogue Song".to_string(),
        duration_seconds: Some(240.0),
        is_authorized_source: true,
        authorization_basis: "user_authorized".to_string(),
        confidence: 1.0,
        ..Default::default()
    };
    db.save_approved_source(
        &job.track.canonical_identity(),
        &wrong_short_cand,
        "Previous manual match",
    )
    .unwrap();

    // Also seed a previously completed ~4-minute job sharing the exact same YouTube video ID.
    let prev_file = out_dir.join("Previous 4min.mp3");
    std::fs::create_dir_all(&out_dir).unwrap();
    std::fs::write(&prev_file, b"previous-4min-audio").unwrap();
    let mut prev_ids = HashMap::new();
    prev_ids.insert("youtube".to_string(), "Mashup19Min".to_string());
    let prev_track = TrackMetadata {
        title: "Previous 4min".to_string(),
        source_ids: prev_ids,
        source_url: Some("https://music.youtube.com/watch?v=Mashup19Min".to_string()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    let mut prev_job = TrackJob::new("ses_prev".to_string(), prev_track.clone());
    prev_job.is_complete = true;
    prev_job.stages.verification = StageStatus::Done;
    prev_job.output_path = Some(prev_file.to_string_lossy().to_string());
    let prev_manifest = SessionManifest {
        session_id: "ses_prev".to_string(),
        collection: CollectionMetadata {
            name: "Prev".to_string(),
            resource_type: ResourceType::Track,
            source_provider: "youtube_music".to_string(),
            tracks: vec![prev_track],
            freshness: MetadataFreshness::Current,
            is_complete: true,
            media_mode: DownloadMode::Audio,
            ..Default::default()
        },
        jobs: vec![prev_job],
        created_at: "2027-01-01T00:00:00+00:00".to_string(),
        updated_at: "2027-01-01T00:00:00+00:00".to_string(),
        status: "completed".to_string(),
        output_dir: out_dir.to_string_lossy().to_string(),
        audio_format: "mp3".to_string(),
        bitrate_kbps: 128,
        quality_mode: "fixed_bitrate".to_string(),
        media_mode: DownloadMode::Audio,
    };
    db.save_session_with_queue(&prev_manifest).unwrap();

    let mut mock = MockMediaExtractor::new();
    mock.fixture_audio = Some(fixture_path);
    let inspect_calls = mock.inspect_calls.clone();
    let search_calls = mock.search_calls.clone();
    let download_audio_urls = mock.download_audio_urls.clone();

    let (_tx, rx) = watch::channel(ControlSignal::Running);
    let done = pipeline
        .execute_job_with_extractor(job, &settings, &mock, rx)
        .await;

    assert!(
        inspect_calls.lock().unwrap().is_empty(),
        "execute_job must not re-run inspect_url after queue metadata persistence"
    );
    assert!(
        search_calls.lock().unwrap().is_empty(),
        "search_yt must never be called"
    );
    assert_eq!(
        *download_audio_urls.lock().unwrap(),
        vec![exact_url.to_string()],
        "yt-dlp must receive exact original URL untouched (never webpage_url)"
    );
    assert!(
        done.is_complete,
        "Direct Download job failed: {:?}",
        done.error_message
    );
    assert_eq!(done.stages.downloading, StageStatus::Done);
    assert_eq!(done.stages.conversion, StageStatus::Done);
    assert_eq!(done.stages.artwork, StageStatus::Done);
    assert_eq!(done.stages.tagging, StageStatus::Done);
    assert_eq!(done.stages.verification, StageStatus::Done);
    assert_eq!(
        done.resolution_strategy,
        Some(AudioResolutionStrategy::DirectSourceAudio)
    );
    assert_eq!(done.origin_provider.as_deref(), Some("youtube"));
    assert_eq!(
        done.selected_candidate.as_ref().map(|c| c.url.as_str()),
        Some(exact_url)
    );
    assert_eq!(
        done.selected_candidate
            .as_ref()
            .and_then(|c| c.thumbnail_url.as_deref()),
        Some(thumb_url)
    );

    let output_path = PathBuf::from(done.output_path.as_deref().unwrap());
    assert!(output_path.starts_with(&out_dir));
    assert_eq!(
        output_path.file_name().and_then(|n| n.to_str()),
        Some("Full 19 Minute Live Mashup (Unedited).mp3"),
        "Direct Download filename must be title-only with no artist/provider/ID prefix"
    );
    assert_ne!(output_path, prev_file);

    // Verify embedded title tag, no invented artist/album tags, and uncropped 16:9 cover artwork!
    let tags = verify_file_metadata_with_opts(&output_path, None, true, true);
    assert_eq!(tags.read_tags.get("title").map(String::as_str), Some(real_title));
    assert!(tags.read_tags.get("artist").is_none(), "must not invent artist tag");
    assert!(tags.read_tags.get("album").is_none(), "must not invent album tag");
    assert!(tags.artwork_verified, "source thumbnail must be embedded as cover art");
    assert_eq!(tags.artwork_width, Some(640));
    assert_eq!(tags.artwork_height, Some(360));
    assert_eq!(tags.artwork_mime, "image/jpeg");
    assert!(
        tags.warnings.is_empty() && done.verification_errors.is_empty() && from_track_job(&done).warnings.is_empty(),
        "Direct Download must not warn about landscape thumbnail aspect ratio (tag warnings: {:?}, job warnings: {:?})",
        tags.warnings,
        from_track_job(&done).warnings
    );

    let ff = FFmpegTools::new(Some(ffmpeg_bin), Some(ffprobe_bin));
    let probe = ff.probe_file(&output_path).await;
    assert!(probe.error.is_none(), "probe error: {:?}", probe.error);
    let dur = probe.duration_seconds.expect("duration must exist");
    assert!(
        dur >= 1130.0 && dur <= 1150.0,
        "expected full ~19-minute audio (1140s), got {dur:.2}s"
    );
}

#[tokio::test]
async fn direct_download_reports_source_error_and_blocks_tampered_spotify_job() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("out");
    let (pipeline, db, settings) = build_test_pipeline(dir.path(), &out_dir);

    let url = "https://www.youtube.com/watch?v=BrokenSrc12&t=5";
    let queue_mock = MockMediaExtractor::new();
    let res = pipeline
        .queue_direct_audio_with_extractor(vec![url.to_string()], settings.clone(), &queue_mock)
        .await
        .unwrap();
    // Metadata failure must be non-fatal and surface a warning while keeping fallback title.
    assert_eq!(res.queued_count, 1);
    assert!(res.items[0].metadata_warning.is_some());
    let job = db.get_job(res.items[0].job_id.as_deref().unwrap()).unwrap();
    assert_eq!(job.track.title, "YouTube Audio (BrokenSrc12)");
    assert!(job.track.artwork_url.is_none());
    assert!(!from_track_job(&job).warnings.is_empty());

    let mut failing_mock = MockMediaExtractor::new();
    failing_mock.fail_download = Some("HTTP Error 404: Not Found".to_string());
    let inspect_calls = failing_mock.inspect_calls.clone();
    let search_calls = failing_mock.search_calls.clone();
    let download_audio_urls = failing_mock.download_audio_urls.clone();

    let (_tx, rx) = watch::channel(ControlSignal::Running);
    let failed = pipeline
        .execute_job_with_extractor(job, &settings, &failing_mock, rx)
        .await;
    assert!(!failed.is_complete);
    assert_eq!(failed.stages.downloading, StageStatus::Failed);
    assert!(failed
        .error_message
        .as_deref()
        .unwrap_or("")
        .starts_with("Direct source download failed:"));
    assert!(inspect_calls.lock().unwrap().is_empty());
    assert!(search_calls.lock().unwrap().is_empty());
    assert_eq!(*download_audio_urls.lock().unwrap(), vec![url.to_string()]);

    // Even if a job record were tampered with a Spotify URL while flagged DirectSourceAudio,
    // backend execution must refuse it rather than calling search_yt or download_audio.
    let mut tampered = TrackJob::new(
        "ses_tamp".to_string(),
        TrackMetadata {
            title: "Tampered Spotify".into(),
            source_url: Some("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT".into()),
            media_mode: DownloadMode::Audio,
            ..Default::default()
        },
    );
    tampered.set_direct_source_audio("spotify");
    tampered.match_decision = MatchDecision::UserApproved;
    let mock2 = MockMediaExtractor::new();
    let dl_calls2 = mock2.download_audio_urls.clone();
    let search_calls2 = mock2.search_calls.clone();
    let (_tx2, rx2) = watch::channel(ControlSignal::Running);
    let blocked = pipeline
        .execute_job_with_extractor(tampered, &settings, &mock2, rx2)
        .await;
    assert_eq!(blocked.stages.matching, StageStatus::Failed);
    assert_eq!(
        blocked.error_message.as_deref(),
        Some(DIRECT_DOWNLOAD_SPOTIFY_ERROR)
    );
    assert!(dl_calls2.lock().unwrap().is_empty());
    assert!(search_calls2.lock().unwrap().is_empty());
}

#[test]
fn direct_audio_title_only_filename_leaves_normal_templates_unchanged() {
    let mut direct_track = TrackMetadata {
        title: "CON: Live Mix #1 / Official Video?".into(),
        primary_artist: "Some Artist".into(),
        artists: vec!["Some Artist".into()],
        channel_name: Some("Some Channel".into()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    direct_track
        .original_metadata
        .insert("direct_source_audio".into(), Value::Bool(true));
    assert_eq!(
        render_track_filename(&direct_track, "mp3", "{artists} - {title}"),
        "CON Live Mix #1 Official Video.mp3"
    );

    let reserved_direct = TrackMetadata {
        title: "CON".into(),
        original_metadata: HashMap::from([("direct_source_audio".into(), Value::Bool(true))]),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    assert_eq!(
        render_track_filename(&reserved_direct, "flac", "{artists} - {title}"),
        "_CON.flac"
    );

    // Normal catalogue audio download keeps its template and noise stripping intact.
    let normal_track = TrackMetadata {
        title: "Song Name (Official Video)".into(),
        primary_artist: "Artist Name".into(),
        artists: vec!["Artist Name".into()],
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    assert_eq!(
        render_track_filename(&normal_track, "mp3", "{artists} - {title}"),
        "Artist Name - Song Name.mp3"
    );
}

#[tokio::test]
async fn direct_download_missing_or_invalid_thumbnail_warns_and_duplicate_titles_rename() {
    let (ffmpeg_path, ffprobe_path) = find_ffmpeg_pair();
    let (Some(ffmpeg_bin), Some(_ffprobe_bin)) = (ffmpeg_path, ffprobe_path) else {
        eprintln!("SKIP: ffmpeg/ffprobe not found on PATH");
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("downloads");
    std::fs::create_dir_all(&out_dir).unwrap();
    let fixture = dir.path().join("short_clip.wav");
    let gen = Command::new(&ffmpeg_bin)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=mono",
            "-t",
            "3",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&fixture)
        .status()
        .unwrap();
    assert!(gen.success());

    let existing_file = out_dir.join("Shared Title.mp3");
    std::fs::write(&existing_file, b"unrelated-existing-audio").unwrap();

    let (pipeline, db, mut settings) = build_test_pipeline(dir.path(), &out_dir);
    settings.ffmpeg_dir = ffmpeg_bin
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    settings.conflict_policy = ConflictPolicy::Rename;

    // Loopback thumbnail URL is blocked by SSRF guard -> produces non-fatal artwork warning, download still completes!
    let url = "https://www.youtube.com/watch?v=DupTitleVid&t=1";
    let mut queue_mock = MockMediaExtractor::new();
    queue_mock.inspect_responses.insert(
        url.to_string(),
        Ok(serde_json::json!({
            "title": "Shared Title",
            "duration": 3.0,
            "thumbnail": "http://127.0.0.1:9/bad-thumb.jpg"
        })),
    );
    let queued = pipeline
        .queue_direct_audio_with_extractor(vec![url.to_string()], settings.clone(), &queue_mock)
        .await
        .unwrap();
    let job = db.get_job(queued.items[0].job_id.as_deref().unwrap()).unwrap();

    let mut dl_mock = MockMediaExtractor::new();
    dl_mock.fixture_audio = Some(fixture);
    let (_tx, rx) = watch::channel(ControlSignal::Running);
    let done = pipeline
        .execute_job_with_extractor(job, &settings, &dl_mock, rx)
        .await;

    assert!(done.is_complete, "invalid thumbnail must not fail download: {:?}", done.error_message);
    assert_eq!(done.stages.artwork, StageStatus::Skipped);
    assert!(done
        .track
        .original_metadata
        .get("direct_artwork_warning")
        .is_some());
    assert!(!from_track_job(&done).warnings.is_empty());

    // Original unrelated file must remain untouched; new output renamed deterministically.
    assert_eq!(
        std::fs::read(&existing_file).unwrap(),
        b"unrelated-existing-audio"
    );
    let new_path = PathBuf::from(done.output_path.as_deref().unwrap());
    assert_eq!(
        new_path.file_name().and_then(|n| n.to_str()),
        Some("Shared Title (2).mp3")
    );
    assert_eq!(
        read_tags(&new_path).read_tags.get("title").map(String::as_str),
        Some("Shared Title")
    );
}

#[tokio::test]
async fn exact_source_decision_persists_url_bypasses_override_and_preserves_long_duration() {
    let dir = tempfile::tempdir().unwrap();
    let out_dir = dir.path().join("downloads");
    std::fs::create_dir_all(&out_dir).unwrap();
    let (pipeline, db, settings) = build_test_pipeline(dir.path(), &out_dir);

    let orig_url = "https://www.youtube.com/watch?v=Mashup19Min&t=42&si=PreserveMe";
    let wrong_short_url = "https://music.youtube.com/watch?v=WrongShort3";

    // Seed a Needs Review job carrying the exact original YouTube URL.
    let track = TrackMetadata {
        title: "19-Minute Creator Mashup".to_string(),
        primary_artist: "Mashup Artist".to_string(),
        duration_seconds: Some(1140.0),
        source_url: Some(orig_url.to_string()),
        media_mode: DownloadMode::Audio,
        ..Default::default()
    };
    let track_key = track.canonical_identity();

    // Seed an existing approved-source override pointing to a shorter track.
    let wrong_cand = MatchCandidate {
        url: wrong_short_url.to_string(),
        title: "Wrong Short Track".to_string(),
        duration_seconds: Some(185.0),
        provider: "youtube_music".to_string(),
        confidence: 0.99,
        ..Default::default()
    };
    db.save_approved_source(&track_key, &wrong_cand, "Previous manual match")
        .unwrap();

    let mut job = TrackJob::new("ses_exact_test".to_string(), track.clone());
    job.job_id = "job_exact_1".to_string();
    job.match_decision = MatchDecision::Ambiguous;
    job.candidates = vec![wrong_cand];
    job.stages.matching = StageStatus::NeedsReview;
    job.current_stage = "needs_review".to_string();

    let manifest = SessionManifest {
        session_id: "ses_exact_test".to_string(),
        collection: CollectionMetadata {
            name: "19-Minute Creator Mashup".to_string(),
            resource_type: ResourceType::Track,
            source_provider: "youtube".to_string(),
            source_url: Some(orig_url.to_string()),
            tracks: vec![track],
            freshness: MetadataFreshness::Current,
            is_complete: true,
            media_mode: DownloadMode::Audio,
            ..Default::default()
        },
        jobs: vec![job.clone()],
        created_at: "2027-01-01T00:00:00+00:00".to_string(),
        updated_at: "2027-01-01T00:00:00+00:00".to_string(),
        status: "needs_review".to_string(),
        output_dir: out_dir.to_string_lossy().to_string(),
        audio_format: "mp3".to_string(),
        bitrate_kbps: 128,
        quality_mode: "fixed_bitrate".to_string(),
        media_mode: DownloadMode::Audio,
    };
    db.save_session_with_queue(&manifest).unwrap();

    let updated = pipeline
        .apply_exact_source_audio_decision(&job.job_id, settings.clone())
        .await
        .expect("exact source decision succeeds");
    assert_eq!(
        updated.resolution_strategy,
        Some(AudioResolutionStrategy::DirectSourceAudio)
    );
    assert_eq!(
        updated.selected_candidate.as_ref().unwrap().url,
        orig_url,
        "exact query parameters and video ID must be preserved"
    );

    // Reload from DB to verify persistence across restarts.
    let reloaded = db.get_job(&job.job_id).expect("job persisted");
    assert_eq!(
        reloaded.resolution_strategy,
        Some(AudioResolutionStrategy::DirectSourceAudio)
    );
    assert_eq!(reloaded.track.source_url.as_deref(), Some(orig_url));
    assert_eq!(reloaded.selected_candidate.as_ref().unwrap().url, orig_url);
    assert_eq!(reloaded.match_decision, MatchDecision::UserApproved);

    // Approved-source override must NOT have been overwritten by exact-source mode.
    let (saved_override, _) = db
        .get_approved_source(&track_key)
        .expect("override unchanged");
    assert_eq!(saved_override.url, wrong_short_url);

    // Verify execution invokes yt-dlp with exact original URL and preserves 19-minute (1140s) duration.
    let (ffmpeg_path, ffprobe_path) = find_ffmpeg_pair();
    if let (Some(ffmpeg_bin), Some(ffprobe_bin)) = (ffmpeg_path, ffprobe_path) {
        let long_fixture = dir.path().join("mashup_1140s.mp3");
        let gen = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=r=8000:cl=mono",
                "-t",
                "1140",
                "-c:a",
                "libmp3lame",
                "-b:a",
                "8k",
            ])
            .arg(&long_fixture)
            .status()
            .unwrap();
        assert!(gen.success());

        let mut run_settings = settings;
        run_settings.ffmpeg_dir = ffmpeg_bin
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();

        let mut dl_mock = MockMediaExtractor::new();
        dl_mock.fixture_audio = Some(long_fixture);
        let (_tx, rx) = watch::channel(ControlSignal::Running);
        let done = pipeline
            .execute_job_with_extractor(reloaded, &run_settings, &dl_mock, rx)
            .await;

        assert!(
            done.is_complete,
            "exact source job failed: {:?}",
            done.error_message
        );
        assert_eq!(
            *dl_mock.download_audio_urls.lock().unwrap(),
            vec![orig_url.to_string()],
            "must download exact original URL without substituting override"
        );
        assert!(dl_mock.search_calls.lock().unwrap().is_empty());

        let out_path = PathBuf::from(done.output_path.as_deref().unwrap());
        let ff_tools = FFmpegTools::new(Some(ffmpeg_bin), Some(ffprobe_bin));
        let probed = ff_tools.probe_file(&out_path).await;
        verify_duration_preserved(Some(1140.0), probed.duration_seconds, "mp3")
            .expect("19-minute duration must be preserved");
        assert_eq!(
            done.resolution_strategy,
            Some(AudioResolutionStrategy::DirectSourceAudio)
        );
    }
}
