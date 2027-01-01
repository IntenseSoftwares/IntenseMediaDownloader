//! Unified async resolution & staged download pipeline for:
//! - Spotify tracks, albums, playlists, local imports, and searches (zero-credential + ATV matcher)
//! - YouTube Music single songs, playlists, and channel Releases/Playlists (official ATV Art Tracks!)
//! - Regular YouTube single videos, playlists, and channel Videos/Shorts/Streams
//!
//! Staged collection pipeline:
//!   Stage 1: Resolve metadata (channel + releases + playlists + track lists)
//!   Stage 2: Retrieve separate artwork (channel avatar vs release art vs track square art)
//!   Stage 3: Prepare output directories
//!   Stage 4: Generate/reuse multi-size Windows ICO + desktop.ini (atomic writes, early!)
//!   Stage 5: Validate output structure
//!   Stage 6: Persist ordered download queue
//!   Stage 7: Start media downloads

use crate::artwork::{
    classify_audio_artwork_url, detect_is_likely_playlist_collage, is_ordinary_video_thumbnail_url,
    upgrade_ytm_square_artwork_url, ArtworkManager, ArtworkSourceKind,
};
use crate::cookies::CookieManager;
use crate::db::{dump_manifest_to_file, Database};
use crate::deps::DependencyManager;
use crate::enrichers::MetadataEnrichers;
use crate::ffmpeg::FFmpegTools;
use crate::folder_icon::{
    apply_folder_icon_from_bytes, commit_folder_icon_if_absent, create_folder_icon,
    has_committed_folder_icon,
};
use crate::logging::ActivityBus;
use crate::matcher::{build_spotify_ytm_query, SpotifyLegacyMatcher};
use crate::models::{
    utc_now_iso, ActivitySummary, ArtistCredit, AudioResolutionStrategy, AuthorizationMode,
    BulkDuplicateMode, BulkImportItem, BulkImportRecord, BulkItemStatus, BulkQueueRequest,
    BulkQueueResult, CollectionMetadata, ConflictPolicy, DirectAudioQueueItemResult,
    DirectAudioQueueResult, DiscoveredPlaylist, DownloadMode, MatchCandidate, MatchDecision,
    MetadataFreshness, MusicMediaClass, ParsedInput, PreviewResult, QualityMode, ResourceType,
    SessionManifest, StageStatus, TrackJob, TrackMetadata,
};
use crate::naming::{build_collection_folder, build_output_path};
use crate::notifications::prepare_unique_notification;
use crate::paths::{get_temp_downloads_dir, get_work_dir};
use crate::scheduler::{ControlOutcome, JobRunner, JobScheduler, SubmitOutcome};
use crate::settings::AppSettings;
use crate::spotify::{import_collection_file, SpotifyResolver};
use crate::tagger::embed_metadata_and_artwork_with_opts;
use crate::text::{build_search_query, clean_topic_author, sanitize_filename_component};
use crate::url_parser::{
    as_music_playlist_url, as_music_track_url, as_youtube_playlist_url, as_youtube_track_url,
    extract_playlist_id_from_url, extract_video_id_from_url, is_valid_video_id,
    normalize_channel_url, parse_input, redact_url_for_log, validate_direct_audio_url,
};
use crate::ytdlp::{
    extract_direct_source_metadata, extract_video_formats, info_json_to_candidate,
    pick_best_frame_stream, ControlSignal, MediaExtractor, ProgressUpdate, VideoDownloadRequest,
    YtDlpProcessEngine,
};
use crate::ytm_aeri_resolver::{
    apply_album_song_swaps, apply_resolved_song_to_job, is_native_aeri_song_track,
    merge_artist_credits, parse_album_queue_songs, resolve_song_with_aeri_for_source,
    PROVENANCE_NATIVE_ALBUM, PROVENANCE_NATIVE_ARTIST_RELEASE, PROVENANCE_NATIVE_PLAYLIST,
    PROVENANCE_NATIVE_SONG,
};
use crate::ytm_scraper::{
    extract_best_channel_avatar, extract_best_release_artwork, MusicTrackRow, YouTubeMusicScraper,
    YtmTarget,
};
use async_trait::async_trait;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{watch, Mutex, Semaphore};

pub type EventEmitter = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

#[derive(Clone)]
pub struct PipelineService {
    pub db: Database,
    pub deps: DependencyManager,
    pub cookies: CookieManager,
    pub logs: ActivityBus,
    pub scheduler: JobScheduler,
    settings_snapshot: Arc<std::sync::RwLock<AppSettings>>,
    emitter: Arc<std::sync::RwLock<Option<EventEmitter>>>,
    session_multi_flags: Arc<std::sync::RwLock<HashMap<String, bool>>>,
    social_runner: Arc<std::sync::RwLock<Option<Arc<dyn JobRunner>>>>,
    artwork_cache_dir: Arc<std::sync::RwLock<Option<PathBuf>>>,
    transfer_meter: Arc<std::sync::RwLock<Option<crate::telemetry::AppTransferMeter>>>,
    discovery: Arc<Mutex<crate::telemetry::CollectionDiscoveryTracker>>,
}

impl PipelineService {
    pub fn new(
        db: Database,
        deps: DependencyManager,
        cookies: CookieManager,
        logs: ActivityBus,
    ) -> Self {
        let defaults = AppSettings::default();
        let scheduler = JobScheduler::new(defaults.concurrency, defaults.playlist_concurrency);
        let svc = Self {
            db,
            deps,
            cookies,
            logs,
            scheduler,
            settings_snapshot: Arc::new(std::sync::RwLock::new(defaults)),
            emitter: Arc::new(std::sync::RwLock::new(None)),
            session_multi_flags: Arc::new(std::sync::RwLock::new(HashMap::new())),
            social_runner: Arc::new(std::sync::RwLock::new(None)),
            artwork_cache_dir: Arc::new(std::sync::RwLock::new(None)),
            transfer_meter: Arc::new(std::sync::RwLock::new(None)),
            discovery: Arc::new(Mutex::new(
                crate::telemetry::CollectionDiscoveryTracker::default(),
            )),
        };
        svc.scheduler.attach_runner(Arc::new(PipelineJobRunner {
            service: svc.clone(),
        }));
        svc
    }

    /// Override the artwork cache directory (used by isolated tests to avoid touching user cache).
    pub fn with_artwork_cache_dir(self, dir: PathBuf) -> Self {
        if let Ok(mut g) = self.artwork_cache_dir.write() {
            *g = Some(dir);
        }
        self
    }

    pub fn attach_social_runner(&self, runner: Arc<dyn JobRunner>) {
        if let Ok(mut g) = self.social_runner.write() {
            *g = Some(runner);
        }
    }

    pub fn sync_settings(&self, settings: &AppSettings) {
        if let Ok(mut g) = self.settings_snapshot.write() {
            *g = settings.clone();
        }
        self.scheduler
            .set_limits(settings.concurrency, settings.playlist_concurrency);
    }

    fn current_settings(&self) -> AppSettings {
        self.settings_snapshot
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn start(&self, settings: &AppSettings) {
        self.sync_settings(settings);
        self.scheduler.ensure_started();
    }

    /// Reconcile orphaned `running` jobs & stale `persistent_queue` rows on app startup.
    pub fn reconcile_on_startup(&self) -> Result<usize, String> {
        let n = self.db.reconcile_interrupted_jobs()?;
        if n > 0 {
            self.logs.info(
                "system",
                format!("Reconciled {n} interrupted download(s) to paused state."),
                "",
                None,
            );
        }
        Ok(n)
    }

    /// Graceful shutdown: stops new dispatches, signals active jobs to pause, drains queued jobs cleanly.
    pub async fn shutdown(&self) {
        let drained = self.scheduler.shutdown(Duration::from_secs(3)).await;
        for job_id in drained {
            self.persist_control_state_for_queued(&job_id, ControlSignal::Paused);
        }
    }

    pub fn attach_transfer_meter(&self, meter: crate::telemetry::AppTransferMeter) {
        if let Ok(mut g) = self.transfer_meter.write() {
            *g = Some(meter);
        }
    }

    pub async fn discovery_snapshots(
        &self,
    ) -> Vec<crate::telemetry::CollectionDiscoverySnapshot> {
        self.discovery.lock().await.active_snapshots()
    }

    pub async fn has_open_discovery(&self) -> bool {
        self.discovery.lock().await.has_open_discovery()
    }

    pub fn add_downloaded_bytes(&self, delta: u64) {
        if delta == 0 {
            return;
        }
        if let Ok(g) = self.transfer_meter.read() {
            if let Some(ref m) = *g {
                m.add_download_bytes(delta);
            }
        }
    }

    pub fn begin_transfer(&self) -> Option<crate::telemetry::ActiveTransferGuard> {
        self.transfer_meter
            .read()
            .ok()
            .and_then(|g| g.clone())
            .map(|m| m.begin_transfer())
    }

    fn emit_session_light(&self, manifest: &SessionManifest) {
        if manifest.jobs.len() > 30 {
            let mut light = manifest.clone();
            light.jobs.clear();
            self.emit("session-updated", &light);
            if let Some(summary) = self.db.get_session_status_summary(&manifest.session_id) {
                self.emit("session-summary-updated", &summary);
            }
        } else {
            self.emit("session-updated", manifest);
        }
    }

    pub fn set_emitter(&self, emitter: EventEmitter) {
        if let Ok(mut g) = self.emitter.write() {
            *g = Some(emitter);
        }
    }

    fn emit<T: serde::Serialize>(&self, event: &str, payload: &T) {
        if let Ok(g) = self.emitter.read() {
            if let Some(ref e) = *g {
                if let Ok(v) = serde_json::to_value(payload) {
                    e(event, v);
                }
            }
        }
    }

    fn build_ytdlp(&self, settings: &AppSettings) -> YtDlpProcessEngine {
        let tools = self.deps.resolve_all_paths(settings);
        let yt_profile_id = self
            .cookies
            .list_candidate_profiles_for_host("youtube.com", settings.active_cookie_profile_id.as_deref())
            .into_iter()
            .next()
            .map(|p| p.profile_id);
        let eph = self
            .cookies
            .materialize_ephemeral(yt_profile_id.as_deref());
        let proxy = (!settings.proxy_url.trim().is_empty()).then_some(settings.proxy_url.clone());
        YtDlpProcessEngine::new(tools, settings.network_timeout_seconds, None, proxy)
            .with_ephemeral_cookie(eph)
    }

    fn build_ffmpeg(&self, settings: &AppSettings) -> FFmpegTools {
        let tools = self.deps.resolve_all_paths(settings);
        FFmpegTools::new(tools.ffmpeg, tools.ffprobe)
    }

    fn build_enrichers(&self, settings: &AppSettings) -> MetadataEnrichers {
        MetadataEnrichers::new(
            settings.network_timeout_seconds,
            settings.enable_musicbrainz,
            settings.enable_cover_art_archive,
            settings.enable_itunes,
        )
    }

    fn build_artwork_mgr(&self, settings: &AppSettings) -> ArtworkManager {
        let cache_dir = self
            .artwork_cache_dir
            .read()
            .ok()
            .and_then(|g| g.clone());
        ArtworkManager::new(
            settings.max_artwork_size_px,
            settings.network_timeout_seconds,
            cache_dir,
        )
    }

    pub async fn active_job_ids(&self) -> HashSet<String> {
        self.scheduler.active_job_ids()
    }

    pub fn scheduled_job_ids(&self) -> HashSet<String> {
        let mut set = self.scheduler.active_job_ids();
        set.extend(self.scheduler.queued_job_ids());
        set
    }

    pub fn activity_summary(&self) -> ActivitySummary {
        let jobs = self.db.list_recent_jobs(500);
        let direct = self.db.list_direct_downloads(200);
        let (scheduler_running, scheduler_queued) = self.scheduler.snapshot_counts();
        let mut summary = ActivitySummary {
            track_total: jobs.len(),
            scheduler_running,
            scheduler_queued,
            ..Default::default()
        };
        for j in &jobs {
            match j.overall_status() {
                "running" => summary.track_running += 1,
                "ready" => summary.track_ready += 1,
                "pending" => summary.track_pending += 1,
                "needs_review" | "needs_authorization" => summary.track_awaiting_approval += 1,
                "paused" => summary.track_paused += 1,
                "completed" | "skipped" => summary.track_completed += 1,
                "failed" => summary.track_failed += 1,
                "cancelled" => summary.track_cancelled += 1,
                _ => summary.track_pending += 1,
            }
        }
        for d in &direct {
            match d.status {
                crate::models::DirectDownloadStatus::Downloading
                | crate::models::DirectDownloadStatus::Inspecting => summary.direct_running += 1,
                crate::models::DirectDownloadStatus::Pending => summary.direct_pending += 1,
                _ => {}
            }
        }
        summary
    }

    /// Resolve any supported input into a rich PreviewResult before downloading.
    pub async fn resolve_preview(
        &self,
        raw_input: &str,
        mode: DownloadMode,
        settings: &AppSettings,
        selected_channel_tab: Option<String>,
        force_refresh: bool,
    ) -> Result<PreviewResult, String> {
        let mut parsed = parse_input(raw_input, mode);
        if !parsed.is_valid {
            return Err(parsed
                .error
                .unwrap_or_else(|| "Unrecognized URL or input.".to_string()));
        }

        // Spotify short link expansion
        if parsed.provider == "spotify"
            && parsed.resource_type == ResourceType::Unknown
            && parsed
                .canonical_url
                .as_deref()
                .is_some_and(|u| u.contains("spotify.link"))
        {
            let sp = SpotifyResolver::new(settings.network_timeout_seconds);
            if let Some(expanded) = sp
                .resolve_short_link(parsed.canonical_url.as_deref().unwrap())
                .await
            {
                parsed = parse_input(&expanded, mode);
            } else {
                return Err("Could not expand spotify.link short URL publicly.".to_string());
            }
        }

        let mode_mismatch_message = if parsed.provider == "spotify" && mode == DownloadMode::Video {
            Some(
                "Spotify links represent audio-source workflows and cannot be downloaded as YouTube videos. Switch to Audio Mode to download this item."
                    .to_string(),
            )
        } else {
            None
        };

        let mut available_formats = Vec::new();
        let collection = if parsed.resource_type == ResourceType::LocalFile {
            let col = import_collection_file(Path::new(
                parsed.canonical_url.as_deref().unwrap_or(&parsed.raw_input),
            ))?;
            self.logs.info(
                "resolver",
                format!("Imported '{}' ({} tracks)", col.name, col.tracks.len()),
                "",
                None,
            );
            col
        } else if parsed.provider == "spotify" {
            let sp = SpotifyResolver::new(settings.network_timeout_seconds);
            let mut col = sp
                .resolve(
                    &parsed,
                    &self.db,
                    settings.enable_public_spotify_fetch,
                    settings.cache_ttl_hours,
                    force_refresh,
                    Path::new(&settings.output_dir),
                )
                .await;
            col.media_mode = DownloadMode::Audio;
            col
        } else if parsed.resource_type == ResourceType::Search {
            let q = parsed.raw_input.trim().to_string();
            let (artist, title) = if let Some((a, t)) = q.split_once(" - ") {
                (a.trim().to_string(), t.trim().to_string())
            } else {
                (String::new(), q.clone())
            };
            CollectionMetadata {
                name: q,
                resource_type: ResourceType::Search,
                source_provider: "search".into(),
                total_reported: Some(1),
                is_complete: true,
                freshness: MetadataFreshness::Current,
                media_mode: mode,
                tracks: vec![TrackMetadata {
                    title,
                    primary_artist: artist.clone(),
                    artists: if artist.is_empty() {
                        vec![]
                    } else {
                        vec![artist]
                    },
                    collection_position: Some(1),
                    media_mode: mode,
                    ..Default::default()
                }],
                ..Default::default()
            }
        } else if matches!(
            parsed.resource_type,
            ResourceType::Channel
                | ResourceType::ChannelReleases
                | ResourceType::ChannelPlaylists
                | ResourceType::ChannelVideos
                | ResourceType::ChannelShorts
                | ResourceType::ChannelStreams
        ) {
            self.resolve_youtube_channel(&parsed, mode, settings, selected_channel_tab)
                .await?
        } else if parsed.resource_type == ResourceType::Album
            && matches!(parsed.provider.as_str(), "youtube" | "youtube_music")
            && mode == DownloadMode::Audio
            && settings.prefer_youtube_music_audio
        {
            let album_id = parsed
                .resource_id
                .clone()
                .ok_or_else(|| "Could not extract YouTube Music album browse ID.".to_string())?;
            self.resolve_ytm_album(&album_id, settings, PROVENANCE_NATIVE_ALBUM, None)
                .await?
        } else if parsed.resource_type == ResourceType::Playlist {
            self.resolve_youtube_playlist(&parsed, mode, settings)
                .await?
        } else {
            // Single YouTube / YouTube Music / Direct URL
            let target_url = match mode {
                DownloadMode::Audio => parsed
                    .audio_mode_url
                    .clone()
                    .or_else(|| parsed.canonical_url.clone())
                    .unwrap_or_else(|| parsed.raw_input.clone()),
                DownloadMode::Video => parsed
                    .video_mode_url
                    .clone()
                    .or_else(|| parsed.canonical_url.clone())
                    .unwrap_or_else(|| parsed.raw_input.clone()),
            };
            let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
            let vid_pre = parsed
                .video_id
                .clone()
                .or_else(|| extract_video_id_from_url(&target_url));

            // Fast native path for individual verified YouTube Music songs (no yt-dlp pre-scrape, no rematching).
            if mode == DownloadMode::Audio && settings.prefer_youtube_music_audio {
                if let Some(ref vid) = vid_pre {
                    if let Ok(ytm_info) = scraper.inspect_music_track(vid).await {
                        if ytm_info.is_atv() && !ytm_info.title.is_empty() {
                            let clean_credits = merge_artist_credits(
                                &if !ytm_info.artist_credits.is_empty() {
                                    ytm_info.artist_credits.clone()
                                } else {
                                    ytm_info
                                        .artists
                                        .iter()
                                        .map(|name| ArtistCredit {
                                            name: name.clone(),
                                            id: None,
                                        })
                                        .collect()
                                },
                                &[],
                            );
                            let artists: Vec<String> =
                                clean_credits.iter().map(|c| c.name.clone()).collect();
                            let primary_artist = artists.first().cloned().unwrap_or_default();
                            let artwork = ytm_info
                                .artwork_url
                                .clone()
                                .filter(|u| !is_ordinary_video_thumbnail_url(u))
                                .map(|u| upgrade_ytm_square_artwork_url(&u));
                            let mut source_ids = HashMap::new();
                            source_ids.insert("youtube".into(), vid.clone());
                            let mut prov = HashMap::new();
                            prov.insert("artists".into(), "ytm_next".into());
                            prov.insert("aeri_source".into(), PROVENANCE_NATIVE_SONG.into());
                            let mut orig_meta = HashMap::new();
                            if let Some(ref aid) = ytm_info.album_id {
                                orig_meta.insert("album_id".into(), Value::String(aid.clone()));
                            }
                            let music_url = as_music_track_url(vid);
                            let track = TrackMetadata {
                                title: ytm_info.title.clone(),
                                primary_artist: primary_artist.clone(),
                                artists,
                                artist_credits: clean_credits,
                                album: ytm_info.album.clone(),
                                duration_seconds: ytm_info.duration_seconds,
                                release_year: ytm_info.release_year,
                                artwork_url: artwork.clone(),
                                collection_position: Some(1),
                                source_ids,
                                source_url: Some(music_url.clone()),
                                is_explicit: ytm_info.is_explicit.then_some(true),
                                provenance: prov,
                                original_metadata: orig_meta,
                                media_mode: DownloadMode::Audio,
                                channel_name: (!primary_artist.is_empty())
                                    .then_some(primary_artist.clone()),
                                video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
                                ..Default::default()
                            };
                            let col = CollectionMetadata {
                                name: ytm_info.title,
                                owner: (!primary_artist.is_empty())
                                    .then_some(primary_artist.clone()),
                                channel_name: (!primary_artist.is_empty())
                                    .then_some(primary_artist),
                                resource_type: ResourceType::Track,
                                source_provider: "youtube_music".into(),
                                source_id: Some(vid.clone()),
                                source_url: Some(music_url),
                                artwork_url: artwork,
                                total_reported: Some(1),
                                tracks: vec![track],
                                freshness: MetadataFreshness::Current,
                                is_complete: true,
                                media_mode: DownloadMode::Audio,
                                provenance: vec![PROVENANCE_NATIVE_SONG.into()],
                                ..Default::default()
                            };
                            let destination_preview = build_collection_folder(
                                Path::new(&settings.output_dir),
                                &col,
                                &settings.folder_structure,
                                &settings.playlist_folder_template,
                                &settings.release_folder_template,
                                &settings.video_channel_folder_template,
                            )
                            .to_string_lossy()
                            .to_string();
                            return Ok(PreviewResult {
                                parsed,
                                collection: col,
                                available_formats: Vec::new(),
                                destination_preview,
                                mode_mismatch_message: None,
                            });
                        }
                    }
                }
            }

            let ytdlp = self.build_ytdlp(settings);
            let info = ytdlp.inspect_url(&target_url, false).await?;
            if mode == DownloadMode::Video {
                available_formats = extract_video_formats(&info);
            }
            let vid_opt =
                vid_pre.or_else(|| info.get("id").and_then(|v| v.as_str()).map(str::to_string));
            let ytm_info = if mode == DownloadMode::Audio && settings.prefer_youtube_music_audio {
                if let Some(ref vid) = vid_opt {
                    scraper.inspect_music_track(vid).await.ok()
                } else {
                    None
                }
            } else {
                None
            };

            // Only replace the source video title with YTM `next` metadata when the item is
            // already a verified Art Track (ATV). On OMV/UGC videos Content ID may substitute
            // a different track title (e.g. "Feedback (feat. Jordan Macdonald)" for the Piano video).
            let title = ytm_info
                .as_ref()
                .filter(|m| m.is_atv())
                .map(|m| m.title.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    info.get("track")
                        .or_else(|| info.get("title"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                })
                .or_else(|| {
                    ytm_info
                        .as_ref()
                        .map(|m| m.title.clone())
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_else(|| "Untitled".to_string());
            let ytdlp_credits = extract_ytdlp_artist_credits(&info);
            let ytm_credits: Vec<ArtistCredit> = ytm_info
                .as_ref()
                .map(|m| {
                    if !m.artist_credits.is_empty() {
                        m.artist_credits.clone()
                    } else if !m.artists.is_empty() {
                        m.artists
                            .iter()
                            .map(|name| ArtistCredit {
                                name: name.clone(),
                                id: None,
                            })
                            .collect()
                    } else if let Some(ref a) = m.artist {
                        vec![ArtistCredit {
                            name: a.clone(),
                            id: None,
                        }]
                    } else {
                        Vec::new()
                    }
                })
                .unwrap_or_default();
            // Always preserve legitimate YTM linked artist credits (even for OMV/UGC videos)
            // merged with structured yt-dlp artist fields, while keeping channel_name separate.
            let channel = clean_topic_author(
                info.get("channel")
                    .or_else(|| info.get("uploader"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            );
            let (artist_credits, artists_prov) =
                if !ytm_credits.is_empty() || !ytdlp_credits.is_empty() {
                    let prov = if !ytm_credits.is_empty() {
                        "ytm_next"
                    } else {
                        "ytdlp_artist"
                    };
                    (merge_artist_credits(&ytm_credits, &ytdlp_credits), prov)
                } else if !channel.is_empty() {
                    (
                        vec![ArtistCredit {
                            name: channel.clone(),
                            id: None,
                        }],
                        "channel_fallback",
                    )
                } else {
                    (Vec::new(), "unavailable")
                };
            let artists: Vec<String> = artist_credits.iter().map(|c| c.name.clone()).collect();
            let artist = artists.first().cloned().unwrap_or_default();
            let mut source_ids = HashMap::new();
            if let Some(vid) = vid_opt {
                source_ids.insert("youtube".into(), vid);
            }
            // Separate official music artwork from ordinary video thumbnails in Audio mode!
            let artwork = if mode == DownloadMode::Audio {
                ytm_info
                    .as_ref()
                    .filter(|m| m.is_atv())
                    .and_then(|m| m.artwork_url.clone())
                    .filter(|u| !is_ordinary_video_thumbnail_url(u))
                    .map(|u| upgrade_ytm_square_artwork_url(&u))
            } else {
                ytm_info
                    .as_ref()
                    .and_then(|m| m.artwork_url.clone())
                    .or_else(|| {
                        info.get("thumbnail")
                            .and_then(|v| v.as_str())
                            .map(upgrade_ytm_square_artwork_url)
                    })
            };
            let mut track_prov = HashMap::new();
            track_prov.insert("artists".to_string(), artists_prov.to_string());
            let track = TrackMetadata {
                title: title.clone(),
                primary_artist: artist,
                artists,
                artist_credits,
                album: ytm_info.as_ref().and_then(|m| m.album.clone()).or_else(|| {
                    info.get("album")
                        .and_then(|v| v.as_str())
                        .map(str::to_string)
                }),
                duration_seconds: ytm_info
                    .as_ref()
                    .and_then(|m| m.duration_seconds)
                    .or_else(|| info.get("duration").and_then(|v| v.as_f64())),
                release_year: ytm_info
                    .as_ref()
                    .and_then(|m| m.release_year)
                    .or_else(|| {
                        info.get("release_year")
                            .and_then(|v| v.as_i64())
                            .map(|y| y as i32)
                    })
                    .or_else(|| {
                        info.get("upload_date")
                            .and_then(|v| v.as_str())
                            .and_then(|d| d.get(..4))
                            .and_then(|y| y.parse().ok())
                    }),
                artwork_url: artwork.clone(),
                collection_position: Some(1),
                source_ids,
                source_url: Some(target_url.clone()),
                provenance: track_prov,
                media_mode: mode,
                channel_name: (!channel.is_empty()).then_some(channel.clone()),
                video_type: ytm_info.as_ref().map(|m| m.music_video_type.clone()),
                ..Default::default()
            };
            CollectionMetadata {
                name: title,
                owner: (!channel.is_empty()).then_some(channel.clone()),
                channel_name: (!channel.is_empty()).then_some(channel),
                resource_type: ResourceType::Track,
                source_provider: parsed.provider.clone(),
                source_id: parsed.resource_id.clone(),
                source_url: Some(target_url),
                artwork_url: artwork,
                total_reported: Some(1),
                tracks: vec![track],
                freshness: MetadataFreshness::Current,
                is_complete: true,
                media_mode: mode,
                provenance: vec!["yt-dlp".into()],
                ..Default::default()
            }
        };

        let destination_preview = build_collection_folder(
            Path::new(&settings.output_dir),
            &collection,
            &settings.folder_structure,
            &settings.playlist_folder_template,
            &settings.release_folder_template,
            &settings.video_channel_folder_template,
        )
        .to_string_lossy()
        .to_string();

        Ok(PreviewResult {
            parsed,
            collection,
            available_formats,
            destination_preview,
            mode_mismatch_message,
        })
    }

    /// Build a `TrackMetadata` from a native YouTube Music row, preserving official music
    /// metadata, artwork, explicit flag, album ID, artist IDs, and optional Android VR swap provenance.
    fn track_from_native_ytm_row(
        row: MusicTrackRow,
        position: u32,
        total_tracks: Option<u32>,
        fallback_album: Option<&str>,
        fallback_album_id: Option<&str>,
        fallback_artwork: Option<&str>,
        release_year: Option<i32>,
        artist_fallback: Option<&str>,
        aeri_source_provenance: &str,
    ) -> TrackMetadata {
        let is_explicit_video = matches!(
            row.video_type.trim().to_ascii_uppercase().as_str(),
            "MUSIC_VIDEO_TYPE_OMV"
                | "MUSIC_VIDEO_TYPE_UGC"
                | "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC"
        );
        let raw_credits: Vec<ArtistCredit> = if !row.artist_credits.is_empty() {
            row.artist_credits
        } else if !row.artist.trim().is_empty() {
            vec![ArtistCredit {
                name: row.artist,
                id: None,
            }]
        } else if let Some(af) = artist_fallback.filter(|s| !s.trim().is_empty()) {
            vec![ArtistCredit {
                name: af.to_string(),
                id: None,
            }]
        } else {
            Vec::new()
        };
        let artist_credits = merge_artist_credits(&raw_credits, &[]);
        let artists: Vec<String> = artist_credits.iter().map(|c| c.name.clone()).collect();
        let primary_artist = artists.first().cloned().unwrap_or_default();

        let artwork_url = row
            .artwork_url
            .filter(|u| !is_ordinary_video_thumbnail_url(u))
            .map(|u| upgrade_ytm_square_artwork_url(&u))
            .or_else(|| {
                fallback_artwork
                    .filter(|u| !is_ordinary_video_thumbnail_url(u))
                    .map(upgrade_ytm_square_artwork_url)
            });

        let mut source_ids = HashMap::new();
        source_ids.insert("youtube".to_string(), row.id.clone());

        let mut provenance = HashMap::new();
        provenance.insert("artists".to_string(), "ytm_native".to_string());
        if !is_explicit_video {
            provenance.insert(
                "aeri_source".to_string(),
                aeri_source_provenance.to_string(),
            );
        }
        let mut original_metadata = HashMap::new();
        if let Some(orig_vid) = row.original_video_id {
            provenance.insert(
                "album_queue_swap".to_string(),
                "android_vr_album_queue".to_string(),
            );
            original_metadata.insert("original_video_id".to_string(), Value::String(orig_vid));
        }
        if let Some(ref aid) = row.album_id.as_deref().or(fallback_album_id) {
            original_metadata.insert("album_id".to_string(), Value::String((*aid).to_string()));
        }

        TrackMetadata {
            title: if row.title.trim().is_empty() {
                row.id.clone()
            } else {
                row.title
            },
            primary_artist: primary_artist.clone(),
            artists,
            artist_credits,
            album: row.album.or_else(|| fallback_album.map(str::to_string)),
            album_artist: artist_fallback.map(str::to_string),
            duration_seconds: row.duration_seconds,
            track_number: Some(position),
            total_tracks,
            collection_position: Some(position),
            release_year,
            artwork_url,
            source_ids,
            source_url: Some(as_music_track_url(&row.id)),
            is_explicit: row.is_explicit.then_some(true),
            provenance,
            original_metadata,
            media_mode: DownloadMode::Audio,
            channel_name: artist_fallback
                .map(str::to_string)
                .or_else(|| (!primary_artist.is_empty()).then_some(primary_artist)),
            video_type: (!row.video_type.is_empty()).then_some(row.video_type),
            ..Default::default()
        }
    }

    /// Resolve an official YouTube Music album/single/EP (`MPRE...`) directly through native
    /// InnerTube `browse`, including the strict Android VR `album_queue` song replacement.
    async fn resolve_ytm_album(
        &self,
        browse_id: &str,
        settings: &AppSettings,
        aeri_source_provenance: &str,
        channel_artist_override: Option<&str>,
    ) -> Result<CollectionMetadata, String> {
        let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
        let album = scraper.fetch_album(browse_id).await?;
        let album_artist = channel_artist_override
            .map(clean_topic_author)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                album
                    .artists
                    .first()
                    .map(|a| clean_topic_author(&a.name))
                    .filter(|s| !s.is_empty())
            });
        let official_art = album
            .artwork_url
            .clone()
            .filter(|u| !is_ordinary_video_thumbnail_url(u))
            .map(|u| upgrade_ytm_square_artwork_url(&u));
        let total = album.tracks.len() as u32;
        let mut tracks = Vec::with_capacity(album.tracks.len());
        for (idx, row) in album.tracks.into_iter().enumerate() {
            let mut trk = Self::track_from_native_ytm_row(
                row,
                (idx + 1) as u32,
                Some(total),
                Some(&album.title),
                Some(&album.browse_id),
                official_art.as_deref(),
                album.release_year,
                album_artist.as_deref(),
                aeri_source_provenance,
            );
            trk.playlist_title = Some(album.title.clone());
            tracks.push(trk);
        }

        let mut notes = vec![format!(
            "Resolved {} '{}' directly via YouTube Music native catalogue ({total} track(s)).",
            album.kind, album.title
        )];
        if let Some(vr_note) = album.vr_swap_note {
            self.logs.info("youtube", &vr_note, "", None);
            notes.push(vr_note);
        }

        let source_url = album
            .playlist_id
            .as_deref()
            .map(as_music_playlist_url)
            .unwrap_or_else(|| format!("https://music.youtube.com/browse/{}", album.browse_id));

        Ok(CollectionMetadata {
            name: album.title,
            owner: album_artist.clone(),
            channel_name: album_artist,
            resource_type: ResourceType::Album,
            source_provider: "youtube_music".into(),
            source_id: Some(album.browse_id),
            source_url: Some(source_url),
            artwork_url: official_art,
            total_reported: Some(total),
            tracks,
            freshness: MetadataFreshness::Current,
            resolver_notes: notes,
            is_complete: total > 0,
            provenance: vec![aeri_source_provenance.into()],
            media_mode: DownloadMode::Audio,
            ..Default::default()
        })
    }

    /// Resolve a YouTube Music playlist natively through InnerTube `browse` with full
    /// sequential continuation pagination (never pulling recommendation shelves).
    async fn resolve_ytm_playlist_native(
        &self,
        playlist_id: &str,
        settings: &AppSettings,
        aeri_source_provenance: &str,
    ) -> Result<CollectionMetadata, String> {
        let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
        let pl = scraper.fetch_music_playlist_info(playlist_id).await?;
        if pl.tracks.is_empty() {
            return Err(format!(
                "YouTube Music returned no songs for playlist {playlist_id}."
            ));
        }
        let pl_title = pl
            .title
            .clone()
            .map(|s| s.replace("Album - ", "").trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Playlist {playlist_id}"));
        let official_art = pl
            .artwork_url
            .clone()
            .filter(|u| !is_ordinary_video_thumbnail_url(u))
            .map(|u| upgrade_ytm_square_artwork_url(&u));
        let owner = pl
            .owner
            .as_deref()
            .map(clean_topic_author)
            .filter(|s| !s.is_empty());
        let total = pl.tracks.len() as u32;
        let mut tracks = Vec::with_capacity(pl.tracks.len());
        for (idx, row) in pl.tracks.into_iter().enumerate() {
            let mut trk = Self::track_from_native_ytm_row(
                row,
                (idx + 1) as u32,
                Some(total),
                None,
                None,
                None,
                None,
                owner.as_deref(),
                aeri_source_provenance,
            );
            trk.playlist_title = Some(pl_title.clone());
            tracks.push(trk);
        }
        let note = format!(
            "Resolved playlist '{}' directly via YouTube Music native catalogue ({total} track(s) across {} page(s)).",
            pl_title, pl.pages_fetched
        );
        self.logs.info("youtube", &note, "", None);

        Ok(CollectionMetadata {
            name: pl_title,
            owner: owner.clone(),
            channel_name: owner,
            resource_type: ResourceType::Playlist,
            source_provider: "youtube_music".into(),
            source_id: Some(pl.playlist_id.clone()),
            source_url: Some(as_music_playlist_url(&pl.playlist_id)),
            artwork_url: official_art,
            total_reported: pl.reported_count.or(Some(total)),
            tracks,
            freshness: MetadataFreshness::Current,
            resolver_notes: vec![note],
            is_complete: total > 0,
            provenance: vec![aeri_source_provenance.into()],
            media_mode: DownloadMode::Audio,
            ..Default::default()
        })
    }

    async fn resolve_youtube_playlist(
        &self,
        parsed: &ParsedInput,
        mode: DownloadMode,
        settings: &AppSettings,
    ) -> Result<CollectionMetadata, String> {
        let playlist_id = parsed
            .playlist_id
            .clone()
            .or_else(|| {
                parsed
                    .canonical_url
                    .as_deref()
                    .and_then(extract_playlist_id_from_url)
            })
            .ok_or_else(|| "Could not extract YouTube playlist ID.".to_string())?;
        let target_url = if mode == DownloadMode::Audio && settings.prefer_youtube_music_audio {
            as_music_playlist_url(&playlist_id)
        } else {
            as_youtube_playlist_url(&playlist_id)
        };

        // Native YouTube Music collection resolution FIRST for direct Audio playlists/albums!
        if mode == DownloadMode::Audio && settings.prefer_youtube_music_audio {
            let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
            if playlist_id.starts_with("OLAK") {
                if let Ok(Some(YtmTarget::Album(album_id))) = scraper.resolve_url(&target_url).await
                {
                    if let Ok(album_col) = self
                        .resolve_ytm_album(&album_id, settings, PROVENANCE_NATIVE_ALBUM, None)
                        .await
                    {
                        return Ok(album_col);
                    }
                }
            }
            if let Ok(pl_col) = self
                .resolve_ytm_playlist_native(&playlist_id, settings, PROVENANCE_NATIVE_PLAYLIST)
                .await
            {
                return Ok(pl_col);
            }
            self.logs.warn(
                "youtube",
                format!("Native YTM playlist lookup unavailable for {playlist_id}; falling back to yt-dlp metadata inspection"),
                "",
                None,
            );
        }

        self.logs.info(
            "youtube",
            format!(
                "Resolving {} playlist: {target_url}",
                if mode == DownloadMode::Audio {
                    "Music"
                } else {
                    "Video"
                }
            ),
            "",
            None,
        );

        let ytdlp = self.build_ytdlp(settings);
        let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);

        // Fetch yt-dlp metadata AND (in Audio mode) InnerTube/HTML Music playlist info for square release art!
        let info = ytdlp.inspect_url(&target_url, true).await.ok();
        let ytm_pl_info = if mode == DownloadMode::Audio && settings.use_ytm_html_fallback {
            scraper.fetch_music_playlist_info(&playlist_id).await.ok()
        } else {
            None
        };

        let mut tracks: Vec<TrackMetadata> = Vec::new();
        let mut seen = HashSet::new();
        let mut notes = Vec::new();

        // Build lookup map of YTM playlist row metadata (square thumbs, videoType, album) by video_id
        let mut ytm_row_map: HashMap<String, crate::ytm_scraper::MusicTrackRow> = HashMap::new();
        if let Some(ref pi) = ytm_pl_info {
            for r in &pi.tracks {
                ytm_row_map.insert(r.id.clone(), r.clone());
            }
        }

        // Primary: yt-dlp flat playlist entries in preserved order
        if let Some(ref val) = info {
            if let Some(entries) = val.get("entries").and_then(|e| e.as_array()) {
                for (idx, entry) in entries.iter().enumerate() {
                    if !entry.is_object() {
                        continue;
                    }
                    let Some(vid) = extract_entry_video_id(entry) else {
                        continue;
                    };
                    if !seen.insert(vid.clone()) {
                        continue;
                    }
                    let row_opt = ytm_row_map.get(&vid);
                    let track_url =
                        if mode == DownloadMode::Audio && settings.prefer_youtube_music_audio {
                            as_music_track_url(&vid)
                        } else {
                            as_youtube_track_url(&vid)
                        };
                    // Preserve yt-dlp entry title for non-ATV items so Content-ID mislabeling on OMV/UGC
                    // rows cannot destroy recording qualifiers (e.g. `[Piano]`) before Aeri search.
                    let row_is_atv = row_opt
                        .is_some_and(|r| r.video_type.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"));
                    let raw_title = row_opt
                        .filter(|_| row_is_atv)
                        .map(|r| r.title.clone())
                        .filter(|s| !s.is_empty())
                        .or_else(|| {
                            entry
                                .get("track")
                                .or_else(|| entry.get("title"))
                                .and_then(|v| v.as_str())
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                        })
                        .or_else(|| row_opt.map(|r| r.title.clone()).filter(|s| !s.is_empty()))
                        .unwrap_or_else(|| vid.clone());
                    let channel_only = clean_topic_author(
                        entry
                            .get("channel")
                            .or_else(|| entry.get("uploader"))
                            .and_then(|v| v.as_str())
                            .unwrap_or(""),
                    );
                    let ytdlp_entry_credits = extract_ytdlp_artist_credits(entry);
                    let row_credits: Vec<ArtistCredit> = row_opt
                        .map(|r| {
                            if !r.artist_credits.is_empty() {
                                r.artist_credits.clone()
                            } else if !r.artist.trim().is_empty() {
                                vec![ArtistCredit {
                                    name: r.artist.clone(),
                                    id: None,
                                }]
                            } else {
                                Vec::new()
                            }
                        })
                        .unwrap_or_default();
                    let (entry_credits, entry_artists_prov) =
                        if !row_credits.is_empty() || !ytdlp_entry_credits.is_empty() {
                            let prov = if !row_credits.is_empty() {
                                "ytm_playlist_row"
                            } else {
                                "ytdlp_artist"
                            };
                            (
                                merge_artist_credits(&row_credits, &ytdlp_entry_credits),
                                prov,
                            )
                        } else if !channel_only.is_empty() {
                            (
                                vec![ArtistCredit {
                                    name: channel_only.clone(),
                                    id: None,
                                }],
                                "channel_fallback",
                            )
                        } else {
                            (Vec::new(), "unavailable")
                        };
                    let entry_artists: Vec<String> =
                        entry_credits.iter().map(|c| c.name.clone()).collect();
                    // In Audio mode, only attach artwork from a verified official ATV row (never ordinary video thumbnails).
                    let entry_thumb = if mode == DownloadMode::Audio {
                        row_opt
                            .filter(|r| r.video_type.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"))
                            .and_then(|r| r.artwork_url.clone())
                            .filter(|u| !is_ordinary_video_thumbnail_url(u))
                            .map(|u| upgrade_ytm_square_artwork_url(&u))
                    } else {
                        row_opt.and_then(|r| r.artwork_url.clone()).or_else(|| {
                            entry
                                .get("thumbnails")
                                .and_then(|ts| ts.as_array())
                                .and_then(|a| a.last())
                                .and_then(|t| t.get("url"))
                                .and_then(|v| v.as_str())
                                .map(upgrade_ytm_square_artwork_url)
                        })
                    };
                    let mut source_ids = HashMap::new();
                    source_ids.insert("youtube".into(), vid);
                    let mut entry_prov = HashMap::new();
                    entry_prov.insert("artists".to_string(), entry_artists_prov.to_string());
                    tracks.push(TrackMetadata {
                        title: raw_title,
                        primary_artist: entry_artists.first().cloned().unwrap_or_default(),
                        artists: entry_artists,
                        artist_credits: entry_credits,
                        album: row_opt.and_then(|r| r.album.clone()),
                        duration_seconds: row_opt
                            .and_then(|r| r.duration_seconds)
                            .or_else(|| entry.get("duration").and_then(|v| v.as_f64())),
                        artwork_url: entry_thumb,
                        track_number: Some((idx + 1) as u32),
                        collection_position: Some((idx + 1) as u32),
                        source_ids,
                        source_url: Some(track_url),
                        provenance: entry_prov,
                        media_mode: mode,
                        channel_name: (!channel_only.is_empty()).then_some(channel_only),
                        video_type: row_opt
                            .map(|r| r.video_type.clone())
                            .filter(|s| !s.is_empty()),
                        ..Default::default()
                    });
                }
            }
        }

        // Fallback (Audio mode): direct YouTube Music InnerTube/HTML row discovery (keeps OMV/UGC so ATV upgrade resolves them!)
        if tracks.is_empty() && mode == DownloadMode::Audio {
            if let Some(pi) = ytm_pl_info.clone() {
                for (idx, row) in pi.tracks.into_iter().enumerate() {
                    if !seen.insert(row.id.clone()) {
                        continue;
                    }
                    let mut source_ids = HashMap::new();
                    source_ids.insert("youtube".into(), row.id.clone());
                    let clean_credits: Vec<ArtistCredit> = row
                        .artist_credits
                        .iter()
                        .filter_map(|c| {
                            let name = clean_topic_author(&c.name);
                            (!name.is_empty()).then_some(ArtistCredit {
                                name,
                                id: c.id.clone(),
                            })
                        })
                        .collect();
                    let artist = clean_topic_author(&row.artist);
                    let row_artists: Vec<String> = if !clean_credits.is_empty() {
                        clean_credits.iter().map(|c| c.name.clone()).collect()
                    } else if !artist.is_empty() {
                        vec![artist.clone()]
                    } else {
                        vec![]
                    };
                    tracks.push(TrackMetadata {
                        title: if row.title.is_empty() {
                            row.id.clone()
                        } else {
                            row.title
                        },
                        primary_artist: row_artists.first().cloned().unwrap_or_default(),
                        artists: row_artists,
                        artist_credits: clean_credits,
                        album: row.album,
                        duration_seconds: row.duration_seconds,
                        artwork_url: if row.video_type.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV")
                        {
                            row.artwork_url
                                .filter(|u| !is_ordinary_video_thumbnail_url(u))
                        } else {
                            None
                        },
                        track_number: Some((idx + 1) as u32),
                        collection_position: Some((idx + 1) as u32),
                        source_ids,
                        source_url: Some(as_music_track_url(&row.id)),
                        media_mode: DownloadMode::Audio,
                        video_type: (!row.video_type.is_empty()).then_some(row.video_type),
                        ..Default::default()
                    });
                }
                if !tracks.is_empty() {
                    notes
                        .push("Tracks recovered via YouTube Music playlist discovery.".to_string());
                }
            }
        }

        // Aeri-equivalent Android VR album song-list workaround for official OLAK album playlists:
        // when an official album lists explicit music videos, fetch the Android VR album queue and
        // substitute only matching rows if total track counts align identically.
        if mode == DownloadMode::Audio && playlist_id.starts_with("OLAK") && !tracks.is_empty() {
            let video_indices: Vec<usize> = tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    matches!(
                        t.video_type.as_deref(),
                        Some(
                            "MUSIC_VIDEO_TYPE_OMV"
                                | "MUSIC_VIDEO_TYPE_UGC"
                                | "MUSIC_VIDEO_TYPE_OFFICIAL_SOURCE_MUSIC"
                        )
                    )
                })
                .map(|(i, _)| i)
                .collect();
            if !video_indices.is_empty() {
                match scraper.fetch_android_vr_album_queue(&playlist_id).await {
                    Ok(vr_payload) => {
                        if let Some(album_songs) = parse_album_queue_songs(&vr_payload) {
                            if album_songs.len() == tracks.len() {
                                let swapped = apply_album_song_swaps(
                                    &mut tracks,
                                    &video_indices,
                                    &album_songs,
                                );
                                if swapped > 0 {
                                    let note = format!(
                                        "Album {playlist_id}: replaced {swapped} of {} music video row(s) using Android VR album song queue.",
                                        video_indices.len()
                                    );
                                    self.logs.info("youtube", &note, "", None);
                                    notes.push(note);
                                }
                            } else {
                                self.logs.info(
                                    "youtube",
                                    format!(
                                        "Album {playlist_id}: skipped Android VR song substitution (count mismatch: {} queue vs {} album rows).",
                                        album_songs.len(),
                                        tracks.len()
                                    ),
                                    "",
                                    None,
                                );
                            }
                        } else {
                            self.logs.info(
                                "youtube",
                                format!(
                                    "Album {playlist_id}: Android VR queue was not a verified Album list; keeping listed entries."
                                ),
                                "",
                                None,
                            );
                        }
                    }
                    Err(err) => {
                        self.logs.warn(
                            "youtube",
                            format!("Album {playlist_id}: Android VR album queue request failed"),
                            err,
                            None,
                        );
                    }
                }
            }
        }

        let pl_title = info
            .as_ref()
            .and_then(|v| v.get("title").or_else(|| v.get("playlist_title")))
            .and_then(|v| v.as_str())
            .or_else(|| ytm_pl_info.as_ref().and_then(|p| p.title.as_deref()))
            .map(|s| s.replace("Album - ", "").trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Playlist {playlist_id}"));
        let uploader = info
            .as_ref()
            .and_then(|v| v.get("uploader").or_else(|| v.get("channel")))
            .and_then(|v| v.as_str())
            .map(clean_topic_author)
            .filter(|s| !s.is_empty());

        // B. Separate Release/Playlist artwork: official square playlist/release art only.
        // In Audio mode, never use unvalidated video thumbnails or non-ATV rows as release cover art.
        let artwork = if mode == DownloadMode::Audio {
            ytm_pl_info
                .as_ref()
                .and_then(|p| p.artwork_url.clone())
                .filter(|u| !is_ordinary_video_thumbnail_url(u))
                .or_else(|| {
                    info.as_ref()
                        .and_then(extract_best_release_artwork)
                        .filter(|u| !is_ordinary_video_thumbnail_url(u))
                })
        } else {
            info.as_ref()
                .and_then(extract_best_release_artwork)
                .or_else(|| ytm_pl_info.as_ref().and_then(|p| p.artwork_url.clone()))
                .or_else(|| tracks.iter().find_map(|t| t.artwork_url.clone()))
        };

        let total_tracks_count = tracks.len() as u32;
        for t in &mut tracks {
            t.playlist_title = Some(pl_title.clone());
            if t.total_tracks.is_none() {
                t.total_tracks = Some(total_tracks_count);
            }
            if mode == DownloadMode::Audio && t.album.is_none() {
                t.album = Some(pl_title.clone());
            }
        }

        Ok(CollectionMetadata {
            name: pl_title,
            owner: uploader.clone(),
            channel_name: uploader,
            resource_type: ResourceType::Playlist,
            source_provider: if mode == DownloadMode::Audio {
                "youtube_music".into()
            } else {
                "youtube".into()
            },
            source_id: Some(playlist_id),
            source_url: Some(target_url),
            artwork_url: artwork,
            total_reported: Some(tracks.len() as u32),
            is_complete: !tracks.is_empty(),
            tracks,
            freshness: if !seen.is_empty() {
                MetadataFreshness::Current
            } else {
                MetadataFreshness::Unavailable
            },
            resolver_notes: notes,
            media_mode: mode,
            provenance: vec!["yt-dlp".into()],
            ..Default::default()
        })
    }

    async fn resolve_youtube_channel(
        &self,
        parsed: &ParsedInput,
        mode: DownloadMode,
        settings: &AppSettings,
        selected_tab_override: Option<String>,
    ) -> Result<CollectionMetadata, String> {
        let (root_url, explicit_tab) = normalize_channel_url(&parsed.raw_input)?;
        let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);

        let chosen_tab = selected_tab_override
            .or(explicit_tab)
            .unwrap_or_else(|| match mode {
                DownloadMode::Audio => settings.default_audio_channel_tab.clone(),
                DownloadMode::Video => settings.default_video_channel_tab.clone(),
            });

        // Native YouTube Music artist / collection architecture for Direct Audio channels!
        // Uses navigation/resolve_url -> native artist browse -> paginated release shelves ->
        // native album/playlist pages without running yt-dlp on ordinary YouTube channel tabs.
        if mode == DownloadMode::Audio && settings.prefer_youtube_music_audio {
            match scraper.resolve_url(&root_url).await {
                Ok(Some(YtmTarget::Artist(browse_id))) => {
                    match scraper.fetch_artist(&browse_id).await {
                        Ok(artist) => {
                            let mut release_cards: Vec<DiscoveredPlaylist> = Vec::new();
                            let mut seen_rel: HashSet<String> = HashSet::new();
                            for shelf in &artist.releases {
                                let all_cards = scraper.fetch_all_artist_releases(shelf, 25).await;
                                for card in all_cards {
                                    let YtmTarget::Album(album_id) = card.target else {
                                        continue;
                                    };
                                    if !seen_rel.insert(album_id.clone()) {
                                        continue;
                                    }
                                    let music_url =
                                        format!("https://music.youtube.com/browse/{album_id}");
                                    let web_url = card
                                        .playlist_id
                                        .as_deref()
                                        .map(as_youtube_playlist_url)
                                        .unwrap_or_else(|| music_url.clone());
                                    let display_title = if !card.subtitle.is_empty() {
                                        format!("{} ({})", card.title, card.subtitle)
                                    } else {
                                        card.title
                                    };
                                    release_cards.push(DiscoveredPlaylist {
                                        playlist_id: album_id,
                                        url: web_url,
                                        music_url,
                                        title: display_title,
                                        uploader: Some(artist.name.clone()),
                                        artwork_url: card
                                            .artwork_url
                                            .filter(|u| !is_ordinary_video_thumbnail_url(u))
                                            .map(|u| upgrade_ytm_square_artwork_url(&u)),
                                        track_count: card.track_count,
                                        selected: true,
                                    });
                                }
                            }

                            let mut playlist_cards: Vec<DiscoveredPlaylist> = Vec::new();
                            let mut seen_pl: HashSet<String> = HashSet::new();
                            for card in artist.playlists {
                                let YtmTarget::Playlist(pid) = card.target else {
                                    continue;
                                };
                                if !seen_pl.insert(pid.clone()) {
                                    continue;
                                }
                                playlist_cards.push(DiscoveredPlaylist {
                                    playlist_id: pid.clone(),
                                    url: as_youtube_playlist_url(&pid),
                                    music_url: as_music_playlist_url(&pid),
                                    title: card.title,
                                    uploader: Some(artist.name.clone()),
                                    artwork_url: card
                                        .artwork_url
                                        .filter(|u| !is_ordinary_video_thumbnail_url(u))
                                        .map(|u| upgrade_ytm_square_artwork_url(&u)),
                                    track_count: card.track_count,
                                    selected: true,
                                });
                            }

                            let mut channel_artwork_url = artist
                                .artwork_url
                                .clone()
                                .filter(|u| !is_ordinary_video_thumbnail_url(u))
                                .map(|u| upgrade_ytm_square_artwork_url(&u));
                            if channel_artwork_url.is_none() {
                                channel_artwork_url =
                                    scraper.fetch_channel_avatar_html(&root_url).await;
                            }

                            let actual_tab = if chosen_tab == "playlists" {
                                if !playlist_cards.is_empty() {
                                    "playlists".to_string()
                                } else {
                                    "releases".to_string()
                                }
                            } else if !release_cards.is_empty() {
                                "releases".to_string()
                            } else if !playlist_cards.is_empty() {
                                "playlists".to_string()
                            } else {
                                chosen_tab.clone()
                            };

                            let chosen_lists = if actual_tab == "playlists" {
                                playlist_cards
                            } else {
                                release_cards
                            };
                            let count = chosen_lists.len() as u32;
                            let rtype = if actual_tab == "playlists" {
                                ResourceType::ChannelPlaylists
                            } else {
                                ResourceType::ChannelReleases
                            };
                            let mut available_tabs = vec!["releases".into(), "playlists".into()];
                            if !artist.top_songs.is_empty() {
                                available_tabs.push("top_songs".into());
                            }

                            if chosen_tab == "top_songs" && !artist.top_songs.is_empty() {
                                let total = artist.top_songs.len() as u32;
                                let tracks: Vec<TrackMetadata> = artist
                                    .top_songs
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, row)| {
                                        Self::track_from_native_ytm_row(
                                            row,
                                            (i + 1) as u32,
                                            Some(total),
                                            None,
                                            None,
                                            None,
                                            None,
                                            Some(&artist.name),
                                            PROVENANCE_NATIVE_ARTIST_RELEASE,
                                        )
                                    })
                                    .collect();
                                return Ok(CollectionMetadata {
                                    name: format!("{} (Top Songs)", artist.name),
                                    owner: Some(artist.name.clone()),
                                    channel_name: Some(artist.name),
                                    channel_url: Some(root_url.clone()),
                                    source_id: Some(browse_id),
                                    artwork_url: channel_artwork_url.clone(),
                                    channel_artwork_url,
                                    resource_type: ResourceType::Artist,
                                    source_provider: "youtube_music".into(),
                                    source_url: Some(format!("{root_url}/top_songs")),
                                    total_reported: Some(total),
                                    available_tabs,
                                    selected_tab: Some("top_songs".into()),
                                    tracks,
                                    freshness: MetadataFreshness::Current,
                                    is_complete: true,
                                    provenance: vec![PROVENANCE_NATIVE_ARTIST_RELEASE.into()],
                                    media_mode: DownloadMode::Audio,
                                    resolver_notes: vec![format!(
                                        "Loaded {total} native YouTube Music top song(s) directly (no rematching)."
                                    )],
                                    ..Default::default()
                                });
                            }

                            return Ok(CollectionMetadata {
                                name: format!("{} ({actual_tab})", artist.name),
                                owner: Some(artist.name.clone()),
                                channel_name: Some(artist.name),
                                channel_url: Some(root_url.clone()),
                                source_id: Some(browse_id.clone()),
                                artwork_url: channel_artwork_url.clone(),
                                channel_artwork_url,
                                resource_type: rtype,
                                source_provider: "youtube_music".into(),
                                source_url: Some(format!("{root_url}/{actual_tab}")),
                                total_reported: Some(count),
                                available_tabs,
                                selected_tab: Some(actual_tab),
                                sub_playlists: chosen_lists,
                                freshness: if count > 0 {
                                    MetadataFreshness::Current
                                } else {
                                    MetadataFreshness::Unavailable
                                },
                                is_complete: count > 0,
                                media_mode: DownloadMode::Audio,
                                provenance: vec![PROVENANCE_NATIVE_ARTIST_RELEASE.into()],
                                resolver_notes: if count == 0 {
                                    vec!["No public Music releases or playlists were found on this artist page.".into()]
                                } else {
                                    vec![format!(
                                        "Resolved native YouTube Music artist page ({browse_id}) with {count} release(s)/playlist(s), including paginated shelves. Official album song lists and artwork will be loaded directly without video-to-song rematching."
                                    )]
                                },
                                ..Default::default()
                            });
                        }
                        Err(err) => {
                            self.logs.warn(
                                "youtube",
                                format!("Native YTM artist browse failed for {browse_id}; falling back to channel discovery"),
                                err,
                                None,
                            );
                        }
                    }
                }
                Ok(Some(YtmTarget::Album(album_id))) => {
                    return self
                        .resolve_ytm_album(&album_id, settings, PROVENANCE_NATIVE_ALBUM, None)
                        .await;
                }
                Ok(Some(YtmTarget::Playlist(pid))) => {
                    return self
                        .resolve_ytm_playlist_native(&pid, settings, PROVENANCE_NATIVE_PLAYLIST)
                        .await;
                }
                Ok(Some(YtmTarget::Song(vid))) => {
                    let ytm_info = scraper.inspect_music_track(&vid).await?;
                    if !ytm_info.is_atv() {
                        return Err(format!(
                            "Channel URL resolved to non-song video ({vid}); open it directly as an individual video."
                        ));
                    }
                    let art = ytm_info
                        .artwork_url
                        .filter(|u| !is_ordinary_video_thumbnail_url(u))
                        .map(|u| upgrade_ytm_square_artwork_url(&u));
                    let mut source_ids = HashMap::new();
                    source_ids.insert("youtube".into(), vid.clone());
                    let mut prov = HashMap::new();
                    prov.insert("aeri_source".into(), PROVENANCE_NATIVE_SONG.into());
                    let artists = ytm_info.artists.clone();
                    let primary = artists.first().cloned().unwrap_or_default();
                    return Ok(CollectionMetadata {
                        name: ytm_info.title.clone(),
                        owner: (!primary.is_empty()).then_some(primary.clone()),
                        channel_name: (!primary.is_empty()).then_some(primary.clone()),
                        resource_type: ResourceType::Track,
                        source_provider: "youtube_music".into(),
                        source_id: Some(vid.clone()),
                        source_url: Some(as_music_track_url(&vid)),
                        artwork_url: art.clone(),
                        total_reported: Some(1),
                        tracks: vec![TrackMetadata {
                            title: ytm_info.title,
                            primary_artist: primary,
                            artists,
                            artist_credits: ytm_info.artist_credits,
                            album: ytm_info.album,
                            duration_seconds: ytm_info.duration_seconds,
                            release_year: ytm_info.release_year,
                            artwork_url: art,
                            collection_position: Some(1),
                            source_ids,
                            source_url: Some(as_music_track_url(&vid)),
                            provenance: prov,
                            media_mode: DownloadMode::Audio,
                            video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
                            ..Default::default()
                        }],
                        freshness: MetadataFreshness::Current,
                        is_complete: true,
                        provenance: vec![PROVENANCE_NATIVE_SONG.into()],
                        media_mode: DownloadMode::Audio,
                        ..Default::default()
                    });
                }
                Ok(None) => {
                    self.logs.info(
                        "youtube",
                        format!("'{root_url}' is not associated with a YouTube Music artist page; using channel discovery fallback"),
                        "",
                        None,
                    );
                }
                Err(err) => {
                    self.logs.warn(
                        "youtube",
                        format!("YTM navigation/resolve_url failed for '{root_url}'; using channel discovery fallback"),
                        err,
                        None,
                    );
                }
            }
        }

        let ytdlp = self.build_ytdlp(settings);

        let handle_fallback = root_url
            .rsplit('/')
            .next()
            .unwrap_or("Channel")
            .trim_start_matches('@')
            .to_string();
        let tab_url = format!("{root_url}/{chosen_tab}");
        let info = ytdlp.inspect_url(&tab_url, true).await.ok();

        let channel_name = info
            .as_ref()
            .and_then(|v| {
                for key in ["channel", "uploader", "playlist_uploader", "artist"] {
                    if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                        let cleaned = clean_topic_author(s);
                        let low = cleaned.to_lowercase();
                        if !cleaned.is_empty()
                            && ![
                                "youtube",
                                "releases",
                                "playlists",
                                "videos",
                                "shorts",
                                "streams",
                            ]
                            .contains(&low.as_str())
                        {
                            return Some(cleaned);
                        }
                    }
                }
                v.get("title")
                    .and_then(|x| x.as_str())
                    .map(clean_topic_author)
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(handle_fallback);

        // A. Retrieve actual channel/artist avatar (NEVER banner, NEVER generic app logo, NEVER release cover!)
        let mut channel_artwork_url = info.as_ref().and_then(extract_best_channel_avatar);
        if channel_artwork_url.is_none() {
            channel_artwork_url = scraper.fetch_channel_avatar_html(&root_url).await;
        }

        let available_tabs = match mode {
            DownloadMode::Audio => vec!["releases".into(), "playlists".into()],
            DownloadMode::Video => vec![
                "videos".into(),
                "shorts".into(),
                "streams".into(),
                "playlists".into(),
            ],
        };

        let wants_playlists = match mode {
            DownloadMode::Audio => {
                matches!(chosen_tab.as_str(), "releases" | "playlists" | "featured")
            }
            DownloadMode::Video => chosen_tab == "playlists",
        };

        if wants_playlists {
            let order = match chosen_tab.as_str() {
                "releases" => vec!["releases", "playlists"],
                "playlists" => vec!["playlists", "releases"],
                _ => vec![chosen_tab.as_str(), "releases", "playlists"],
            };
            let mut sub_playlists: Vec<DiscoveredPlaylist> = Vec::new();
            let mut actual_tab = chosen_tab.clone();
            for tab in order {
                let candidate_url = format!("{root_url}/{tab}");
                let tab_info = if tab == chosen_tab {
                    info.clone()
                } else {
                    ytdlp.inspect_url(&candidate_url, true).await.ok()
                };
                if let Some(ref val) = tab_info {
                    sub_playlists = extract_playlists_from_ytdlp_info(val);
                    if channel_artwork_url.is_none() {
                        channel_artwork_url = extract_best_channel_avatar(val);
                    }
                }
                if sub_playlists.is_empty() {
                    sub_playlists = scraper.fetch_channel_playlists_html(&candidate_url).await;
                }
                if !sub_playlists.is_empty() {
                    actual_tab = tab.to_string();
                    break;
                }
            }
            let rtype = if actual_tab == "releases" {
                ResourceType::ChannelReleases
            } else {
                ResourceType::ChannelPlaylists
            };
            let count = sub_playlists.len() as u32;
            return Ok(CollectionMetadata {
                name: format!("{channel_name} ({actual_tab})"),
                owner: Some(channel_name.clone()),
                channel_name: Some(channel_name),
                channel_url: Some(root_url.clone()),
                artwork_url: channel_artwork_url.clone(),
                channel_artwork_url,
                resource_type: rtype,
                source_provider: if mode == DownloadMode::Audio {
                    "youtube_music".into()
                } else {
                    "youtube".into()
                },
                source_url: Some(format!("{root_url}/{actual_tab}")),
                total_reported: Some(count),
                available_tabs,
                selected_tab: Some(actual_tab),
                sub_playlists,
                freshness: if count > 0 {
                    MetadataFreshness::Current
                } else {
                    MetadataFreshness::Unavailable
                },
                is_complete: count > 0,
                media_mode: mode,
                resolver_notes: if count == 0 {
                    vec!["No public playlists or releases were found on this channel tab.".into()]
                } else {
                    vec![format!(
                        "Discovered {count} release(s)/playlist(s). Channel & release folder icons will be created BEFORE downloads start, and tracks resolve to official YouTube Music Art Tracks."
                    )]
                },
                ..Default::default()
            });
        }

        // Video channel tab (videos / shorts / streams)
        let mut tracks = Vec::new();
        let mut seen = HashSet::new();
        if let Some(ref val) = info {
            if let Some(entries) = val.get("entries").and_then(|e| e.as_array()) {
                for (idx, entry) in entries.iter().enumerate() {
                    let Some(vid) = extract_entry_video_id(entry) else {
                        continue;
                    };
                    if !seen.insert(vid.clone()) {
                        continue;
                    }
                    let mut source_ids = HashMap::new();
                    source_ids.insert("youtube".into(), vid.clone());
                    tracks.push(TrackMetadata {
                        title: entry
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or(&vid)
                            .trim()
                            .to_string(),
                        primary_artist: channel_name.clone(),
                        artists: vec![channel_name.clone()],
                        duration_seconds: entry.get("duration").and_then(|v| v.as_f64()),
                        collection_position: Some((idx + 1) as u32),
                        source_ids,
                        source_url: Some(as_youtube_track_url(&vid)),
                        media_mode: DownloadMode::Video,
                        channel_name: Some(channel_name.clone()),
                        ..Default::default()
                    });
                }
            }
        }
        let rtype = match chosen_tab.as_str() {
            "shorts" => ResourceType::ChannelShorts,
            "streams" | "live" => ResourceType::ChannelStreams,
            _ => ResourceType::ChannelVideos,
        };
        Ok(CollectionMetadata {
            name: format!("{channel_name} ({chosen_tab})"),
            owner: Some(channel_name.clone()),
            channel_name: Some(channel_name),
            channel_url: Some(root_url),
            artwork_url: channel_artwork_url.clone(),
            channel_artwork_url,
            resource_type: rtype,
            source_provider: "youtube".into(),
            source_url: Some(tab_url),
            total_reported: Some(tracks.len() as u32),
            available_tabs,
            selected_tab: Some(chosen_tab),
            is_complete: !tracks.is_empty(),
            freshness: if !tracks.is_empty() {
                MetadataFreshness::Current
            } else {
                MetadataFreshness::Unavailable
            },
            tracks,
            media_mode: DownloadMode::Video,
            ..Default::default()
        })
    }

    /// Execute the 7-stage pipeline:
    /// Stages 1–6 (metadata, artwork, dirs, icons, validation, queue) finish BEFORE Stage 7 downloads!
    pub async fn create_and_start_session(
        &self,
        mut collection: CollectionMetadata,
        settings: AppSettings,
        selected_indices: Option<Vec<usize>>,
        selected_playlist_ids: Option<Vec<String>>,
        selected_format_id: Option<String>,
    ) -> Result<SessionManifest, String> {
        let mode = collection.media_mode;
        let output_root = PathBuf::from(&settings.output_dir);
        let art_mgr = self.build_artwork_mgr(&settings);
        let ffmpeg = self.build_ffmpeg(&settings);
        let folder_type = if mode == DownloadMode::Video {
            "Videos"
        } else {
            "Music"
        };

        // ── Channel Releases / Playlists Staged Preparation ─────────────────
        let manifest = if !collection.sub_playlists.is_empty() {
            let chosen: Vec<DiscoveredPlaylist> = collection
                .sub_playlists
                .iter()
                .filter(|p| {
                    selected_playlist_ids
                        .as_ref()
                        .map(|ids| ids.contains(&p.playlist_id))
                        .unwrap_or(p.selected)
                })
                .cloned()
                .collect();
            if chosen.is_empty() {
                return Err("No playlists or releases were selected.".to_string());
            }

            let channel_name = collection
                .channel_name
                .clone()
                .or_else(|| collection.owner.clone())
                .unwrap_or_else(|| "Channel".to_string());
            let safe_channel =
                sanitize_filename_component(&clean_topic_author(&channel_name), "Channel", 80);
            let channel_folder = output_root.join(&safe_channel);

            // Stage 2A & 3 & 4 for Channel Folder FIRST!
            std::fs::create_dir_all(&channel_folder)
                .map_err(|e| format!("Failed creating channel folder: {e}"))?;

            let mut channel_icon_status = "disabled".to_string();
            if settings.create_folder_icons {
                let mut ch_art_url = collection
                    .channel_artwork_url
                    .clone()
                    .or_else(|| collection.artwork_url.clone());
                if ch_art_url.is_none() {
                    if let Some(ref cu) = collection.channel_url {
                        let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
                        ch_art_url = scraper.fetch_channel_avatar_html(cu).await;
                    }
                }
                if let Some(ref url) = ch_art_url {
                    let asset = art_mgr.fetch_channel_avatar_square(url).await;
                    if let Some(a) = asset {
                        match apply_folder_icon_from_bytes(
                            &channel_folder,
                            &a.data,
                            folder_type,
                            true,
                        ) {
                            Ok(st) => {
                                channel_icon_status = format!("{st} (channel avatar)");
                                self.logs.info(
                                    "icon",
                                    format!("Channel icon set — {}", channel_folder.display()),
                                    &channel_icon_status,
                                    None,
                                );
                            }
                            Err(err) => {
                                channel_icon_status = format!("failed: {err}");
                                self.logs.warn(
                                    "icon",
                                    format!("Channel icon failed — {}", channel_folder.display()),
                                    err,
                                    None,
                                );
                            }
                        }
                    } else {
                        channel_icon_status = "artwork unavailable".to_string();
                        self.logs.warn(
                            "icon",
                            format!("Channel avatar unavailable for {channel_name}"),
                            "",
                            None,
                        );
                    }
                } else {
                    channel_icon_status = "no channel avatar found".to_string();
                }
            }

            collection.folder_icon_status = Some(channel_icon_status);

            let mut combined_manifest = SessionManifest {
                session_id: crate::models::new_id("ses"),
                collection: collection.clone(),
                jobs: Vec::new(),
                created_at: utc_now_iso(),
                updated_at: utc_now_iso(),
                status: "preparing".to_string(),
                output_dir: channel_folder.to_string_lossy().to_string(),
                audio_format: settings.audio_format.clone(),
                bitrate_kbps: effective_bitrate(&settings),
                quality_mode: serde_json::to_value(settings.quality_mode)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "best_available".into()),
                media_mode: mode,
            };

            // Stage 1–5 concurrently (bounded at 4 releases) BEFORE starting downloads!
            let prep_sem = Arc::new(Semaphore::new(4));
            let mut prep_handles = Vec::new();
            for pl in chosen {
                let svc = self.clone();
                let settings_c = settings.clone();
                let channel_name_c = channel_name.clone();
                let channel_folder_c = channel_folder.clone();
                let ses_id = combined_manifest.session_id.clone();
                let sem_c = prep_sem.clone();
                prep_handles.push(tokio::spawn(async move {
                    let _permit = sem_c.acquire_owned().await;
                    let mut pl_col = if mode == DownloadMode::Audio
                        && settings_c.prefer_youtube_music_audio
                        && pl.playlist_id.starts_with("MPRE")
                    {
                        match svc
                            .resolve_ytm_album(
                                &pl.playlist_id,
                                &settings_c,
                                PROVENANCE_NATIVE_ARTIST_RELEASE,
                                Some(&channel_name_c),
                            )
                            .await
                        {
                            Ok(c) => c,
                            Err(e) => {
                                svc.logs.warn(
                                    "youtube",
                                    format!(
                                        "Could not resolve native album release '{}'",
                                        pl.title
                                    ),
                                    e,
                                    None,
                                );
                                return Vec::new();
                            }
                        }
                    } else if mode == DownloadMode::Audio && settings_c.prefer_youtube_music_audio {
                        match svc
                            .resolve_ytm_playlist_native(
                                &pl.playlist_id,
                                &settings_c,
                                PROVENANCE_NATIVE_PLAYLIST,
                            )
                            .await
                        {
                            Ok(c) => c,
                            Err(_) => {
                                let parsed_pl = parse_input(&pl.music_url, mode);
                                match svc
                                    .resolve_youtube_playlist(&parsed_pl, mode, &settings_c)
                                    .await
                                {
                                    Ok(c) => c,
                                    Err(e) => {
                                        svc.logs.warn(
                                            "youtube",
                                            format!(
                                                "Could not resolve release/playlist '{}'",
                                                pl.title
                                            ),
                                            e,
                                            None,
                                        );
                                        return Vec::new();
                                    }
                                }
                            }
                        }
                    } else {
                        let parsed_pl = parse_input(&pl.url, mode);
                        match svc
                            .resolve_youtube_playlist(&parsed_pl, mode, &settings_c)
                            .await
                        {
                            Ok(c) => c,
                            Err(e) => {
                                svc.logs.warn(
                                    "youtube",
                                    format!("Could not resolve release/playlist '{}'", pl.title),
                                    e,
                                    None,
                                );
                                return Vec::new();
                            }
                        }
                    };
                    pl_col.channel_name = Some(channel_name_c.clone());
                    let release_name = sanitize_filename_component(&pl_col.name, "Release", 90);
                    let release_dir = channel_folder_c.join(&release_name);
                    if let Err(e) = std::fs::create_dir_all(&release_dir) {
                        svc.logs.warn(
                            "icon",
                            format!("Failed creating release folder '{}'", release_dir.display()),
                            e.to_string(),
                            None,
                        );
                        return Vec::new();
                    }

                    // B. Release folder icon:
                    // In Audio mode, ONLY commit verified official release/playlist artwork early.
                    // Never commit unvalidated video thumbnails or extract video first frames in Audio mode.
                    // If absent, leave existing icon untouched and wait for the first validated official track.
                    let mut rel_icon_status: Option<String> = None;
                    if settings_c.create_folder_icons {
                        let art_mgr_local = svc.build_artwork_mgr(&settings_c);
                        let ffmpeg_local = svc.build_ffmpeg(&settings_c);
                        let mut rel_sources: Vec<(String, ArtworkSourceKind)> = Vec::new();
                        if let Some(ra) = pl_col.artwork_url.as_ref().or(pl.artwork_url.as_ref()) {
                            let kind = if mode == DownloadMode::Audio {
                                ArtworkSourceKind::OfficialPlaylistArt
                            } else {
                                ArtworkSourceKind::OfficialAlbumArt
                            };
                            rel_sources.push((ra.clone(), kind));
                        }
                        let icon_asset = if mode == DownloadMode::Audio {
                            art_mgr_local.fetch_best_audio_artwork(&rel_sources).await
                        } else {
                            if let Some(first_art) =
                                pl_col.tracks.iter().find_map(|t| t.artwork_url.clone())
                            {
                                rel_sources
                                    .push((first_art, ArtworkSourceKind::OfficialArtTrackArt));
                            }
                            art_mgr_local.fetch_best_square(&rel_sources).await
                        };

                        if let Some((asset, kind)) = icon_asset {
                            match apply_folder_icon_from_bytes(
                                &release_dir,
                                &asset.data,
                                folder_type,
                                true,
                            ) {
                                Ok(st) => {
                                    rel_icon_status = Some(format!("{st} ({})", kind.label()));
                                    svc.logs.info(
                                        "icon",
                                        format!("Release icon ready — {}", release_dir.display()),
                                        &st,
                                        None,
                                    );
                                }
                                Err(err) => {
                                    rel_icon_status = Some(format!("failed: {err}"));
                                    svc.logs.warn(
                                        "icon",
                                        format!("Release icon failed — {}", release_dir.display()),
                                        err,
                                        None,
                                    );
                                }
                            }
                        } else if mode == DownloadMode::Audio {
                            rel_icon_status =
                                Some("artwork unavailable (pending validated track)".into());
                        } else if settings_c.icon_first_frame_fallback {
                            if let Some(first_url) =
                                pl_col.tracks.iter().find_map(|t| t.source_url.clone())
                            {
                                let ytdlp_local = svc.build_ytdlp(&settings_c);
                                let frame_owned = ytdlp_local
                                    .inspect_url(&first_url, false)
                                    .await
                                    .ok()
                                    .and_then(|inf| {
                                        pick_best_frame_stream(
                                            &inf,
                                            settings_c.icon_first_frame_max_height,
                                        )
                                    });
                                let frame_ref = frame_owned.as_ref().map(|(u, h)| (u.as_str(), h));
                                if let Ok(st) = create_folder_icon(
                                    &release_dir,
                                    None,
                                    frame_ref,
                                    &art_mgr_local,
                                    &ffmpeg_local,
                                    true,
                                    true,
                                    folder_type,
                                )
                                .await
                                {
                                    rel_icon_status = Some(st);
                                }
                            }
                        }
                    }

                    // Stage 5: verify release directory exists & build ordered jobs
                    let mut jobs = Vec::new();
                    if release_dir.is_dir() {
                        for trk in &mut pl_col.tracks {
                            trk.channel_name = Some(channel_name_c.clone());
                            trk.playlist_title = Some(pl_col.name.clone());
                            let mut job = TrackJob::new(ses_id.clone(), trk.clone());
                            job.collection_name = Some(pl_col.name.clone());
                            job.target_dir = Some(release_dir.to_string_lossy().to_string());
                            job.folder_icon_status = rel_icon_status.clone();
                            job.stages.metadata = StageStatus::Done;
                            job.set_origin_context(if mode == DownloadMode::Audio {
                                "youtube_music"
                            } else {
                                "youtube"
                            });
                            job.track
                                .original_metadata
                                .entry("origin_source_label".to_string())
                                .or_insert_with(|| Value::String("YouTube channel".to_string()));
                            jobs.push(job);
                        }
                    }
                    jobs
                }));
            }

            // Preserve original release ordering!
            for h in prep_handles {
                if let Ok(rel_jobs) = h.await {
                    combined_manifest.jobs.extend(rel_jobs);
                }
            }
            if combined_manifest.jobs.is_empty() {
                return Err(
                    "No playable tracks were exposed by the selected releases/playlists."
                        .to_string(),
                );
            }

            // Stage 6: Persist ordered queue + session + track_jobs atomically BEFORE starting downloads!
            combined_manifest.status = "pending".to_string();
            combined_manifest.updated_at = utc_now_iso();
            self.db.save_session_with_queue(&combined_manifest)?;
            let _ = dump_manifest_to_file(&combined_manifest);
            combined_manifest
        } else {
            // Single track, playlist, Spotify album/playlist, or video channel tab
            if let Some(idxs) = selected_indices {
                let keep: HashSet<usize> = idxs.into_iter().collect();
                collection.tracks = collection
                    .tracks
                    .into_iter()
                    .enumerate()
                    .filter(|(i, _)| keep.contains(i))
                    .map(|(_, t)| t)
                    .collect();
            }
            if collection.tracks.is_empty() {
                return Err("No tracks or videos selected to queue.".to_string());
            }

            let target_dir = build_collection_folder(
                &output_root,
                &collection,
                &settings.folder_structure,
                &settings.playlist_folder_template,
                &settings.release_folder_template,
                &settings.video_channel_folder_template,
            );

            // Stage 3 & 4 & 5: Create dirs & folder icon BEFORE downloads!
            std::fs::create_dir_all(&target_dir)
                .map_err(|e| format!("Failed creating destination folder: {e}"))?;

            let mut icon_status: Option<String> = None;
            if settings.create_folder_icons && target_dir != output_root {
                // If target_dir is Artist/Album and we have verified channel_artwork_url, icon Artist folder too!
                if let (Some(parent), Some(ch_art)) =
                    (target_dir.parent(), collection.channel_artwork_url.as_ref())
                {
                    if parent != output_root && parent.starts_with(&output_root) {
                        if let Some(a) = art_mgr.fetch_channel_avatar_square(ch_art).await {
                            let _ =
                                apply_folder_icon_from_bytes(parent, &a.data, folder_type, true);
                        }
                    }
                }

                // Collection folder icon:
                // In Audio mode, only commit official album/playlist artwork early — never unvalidated
                // video thumbnails or video first frames!
                let mut col_sources: Vec<(String, ArtworkSourceKind)> = Vec::new();
                if let Some(ref ca) = collection.artwork_url {
                    let kind = match collection.resource_type {
                        ResourceType::Playlist | ResourceType::ChannelPlaylists => {
                            ArtworkSourceKind::OfficialPlaylistArt
                        }
                        _ => ArtworkSourceKind::OfficialAlbumArt,
                    };
                    col_sources.push((ca.clone(), kind));
                }
                let icon_asset = if mode == DownloadMode::Audio {
                    art_mgr.fetch_best_audio_artwork(&col_sources).await
                } else {
                    if let Some(first_art) =
                        collection.tracks.iter().find_map(|t| t.artwork_url.clone())
                    {
                        col_sources.push((first_art, ArtworkSourceKind::OfficialArtTrackArt));
                    }
                    art_mgr.fetch_best_square(&col_sources).await
                };
                if let Some((asset, kind)) = icon_asset {
                    match apply_folder_icon_from_bytes(&target_dir, &asset.data, folder_type, true)
                    {
                        Ok(st) => {
                            icon_status = Some(format!("{st} ({})", kind.label()));
                            self.logs.info(
                                "icon",
                                format!("Folder icon ready — {}", target_dir.display()),
                                &st,
                                None,
                            );
                        }
                        Err(e) => {
                            icon_status = Some(format!("failed: {e}"));
                        }
                    }
                } else if mode == DownloadMode::Audio {
                    icon_status = Some("artwork unavailable (pending validated track)".into());
                } else if settings.icon_first_frame_fallback {
                    if let Some(first_url) =
                        collection.tracks.iter().find_map(|t| t.source_url.clone())
                    {
                        let ytdlp = self.build_ytdlp(&settings);
                        let frame_owned =
                            ytdlp
                                .inspect_url(&first_url, false)
                                .await
                                .ok()
                                .and_then(|inf| {
                                    pick_best_frame_stream(
                                        &inf,
                                        settings.icon_first_frame_max_height,
                                    )
                                });
                        let frame_ref = frame_owned.as_ref().map(|(u, h)| (u.as_str(), h));
                        if let Ok(st) = create_folder_icon(
                            &target_dir,
                            None,
                            frame_ref,
                            &art_mgr,
                            &ffmpeg,
                            true,
                            true,
                            folder_type,
                        )
                        .await
                        {
                            icon_status = Some(st);
                        }
                    }
                }
            }
            collection.folder_icon_status = icon_status.clone();

            let mut m = SessionManifest {
                session_id: crate::models::new_id("ses"),
                collection: collection.clone(),
                jobs: Vec::new(),
                created_at: utc_now_iso(),
                updated_at: utc_now_iso(),
                status: "running".to_string(),
                output_dir: target_dir.to_string_lossy().to_string(),
                audio_format: settings.audio_format.clone(),
                bitrate_kbps: effective_bitrate(&settings),
                quality_mode: serde_json::to_value(settings.quality_mode)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "best_available".into()),
                media_mode: mode,
            };
            for mut trk in collection.tracks {
                if selected_format_id.is_some() && mode == DownloadMode::Video {
                    trk.selected_format_id = selected_format_id.clone();
                }
                let mut job = TrackJob::new(m.session_id.clone(), trk);
                job.collection_name = Some(collection.name.clone());
                job.target_dir = Some(target_dir.to_string_lossy().to_string());
                job.folder_icon_status = icon_status.clone();
                job.stages.metadata = if job.track.title.is_empty() {
                    StageStatus::Failed
                } else {
                    StageStatus::Done
                };
                job.set_origin_context(collection.source_provider.clone());
                let origin_label =
                    describe_origin_label(&collection.source_provider, &collection.resource_type);
                job.track
                    .original_metadata
                    .entry("origin_source_label".to_string())
                    .or_insert_with(|| Value::String(origin_label.to_string()));
                m.jobs.push(job);
            }

            // Stage 6: Persist ordered queue + session + track_jobs atomically BEFORE starting downloads!
            m.status = "pending".to_string();
            m.updated_at = utc_now_iso();
            self.db.save_session_with_queue(&m)?;
            let _ = dump_manifest_to_file(&m);
            m
        };

        // Stage 7: Submit ordered jobs to the single centralized scheduler!
        self.sync_settings(&settings);
        let multi = manifest.jobs.len() > 1
            || manifest.collection.resource_type == ResourceType::Playlist
            || !manifest.collection.sub_playlists.is_empty();
        if let Some(slot) = self.session_multi_flags.write().ok().as_mut() {
            slot.insert(manifest.session_id.clone(), multi);
        }
        for job in &manifest.jobs {
            self.scheduler
                .submit(job.job_id.clone(), job.session_id.clone(), multi, false);
        }
        self.emit_session_light(&manifest);
        Ok(manifest)
    }

    /// Queue one or more user-submitted URLs strictly for **Direct Download** in Audio mode.
    /// - Performs metadata-only inspection (`inspect_url(exact_url, false)`) with bounded
    ///   concurrency and timeout strictly to retrieve the source's own title, thumbnail,
    ///   duration, and optional uploader/artist.
    /// - Never calls Aeri, Spotify matching, search, catalogue resolution, or URL rewriting;
    ///   the exact user-submitted URL remains the download source verbatim.
    /// - Metadata failure/timeout never blocks the download: falls back cleanly to the
    ///   deterministic URL-derived title and records a non-fatal warning.
    /// - Rejects Spotify URLs/URIs, search text, local paths, playlists, and channels clearly.
    pub async fn queue_direct_audio(
        &self,
        raw_inputs: Vec<String>,
        settings: AppSettings,
    ) -> Result<DirectAudioQueueResult, String> {
        let ytdlp = self.build_ytdlp(&settings);
        self.queue_direct_audio_with_extractor(raw_inputs, settings, &ytdlp)
            .await
    }

    /// Mockable variant of `queue_direct_audio` used by deterministic integration tests.
    pub async fn queue_direct_audio_with_extractor(
        &self,
        raw_inputs: Vec<String>,
        settings: AppSettings,
        extractor: &dyn MediaExtractor,
    ) -> Result<DirectAudioQueueResult, String> {
        let non_empty: Vec<String> = raw_inputs
            .into_iter()
            .filter(|l| !l.trim().is_empty())
            .collect();
        if non_empty.is_empty() {
            return Err("Enter one or more HTTP/HTTPS media URLs.".to_string());
        }

        self.sync_settings(&settings);
        let output_root = PathBuf::from(&settings.output_dir);
        let mut dir_checked = false;

        let mut queued_count = 0usize;
        let mut failed_count = 0usize;
        let mut last_session_id = None;
        let mut items: Vec<DirectAudioQueueItemResult> = Vec::with_capacity(non_empty.len());
        let mut pending_manifests: Vec<(usize, crate::url_parser::ValidatedDirectAudioUrl, SessionManifest)> =
            Vec::new();

        // Phase 1: Validate inputs and persist initial inspecting-metadata records immediately
        // so the UI sees live state without exposing unfinished jobs to the download scheduler.
        for raw in non_empty {
            let validated = match validate_direct_audio_url(&raw) {
                Ok(v) => v,
                Err(err) => {
                    failed_count += 1;
                    items.push(DirectAudioQueueItemResult {
                        raw_input: raw,
                        ok: false,
                        session_id: None,
                        job_id: None,
                        provider: None,
                        title: None,
                        thumbnail_url: None,
                        metadata_warning: None,
                        error: Some(err),
                        warning: None,
                    });
                    continue;
                }
            };

            if !dir_checked {
                std::fs::create_dir_all(&output_root)
                    .map_err(|e| format!("Failed creating output directory: {e}"))?;
                dir_checked = true;
            }

            let mut source_ids = HashMap::new();
            if let Some(ref vid) = validated.video_id {
                source_ids.insert("youtube".to_string(), vid.clone());
            }
            let mut original_metadata = HashMap::new();
            original_metadata.insert(
                "origin_source_label".to_string(),
                Value::String("Direct Download".to_string()),
            );
            original_metadata.insert("direct_source_audio".to_string(), Value::Bool(true));
            original_metadata.insert("direct_metadata_fetched".to_string(), Value::Bool(false));
            original_metadata.insert(
                "direct_source_url_redacted".to_string(),
                Value::String(redact_url_for_log(&validated.exact_url)),
            );

            let track = TrackMetadata {
                title: validated.fallback_title.clone(),
                primary_artist: String::new(),
                artists: Vec::new(),
                artist_credits: Vec::new(),
                collection_position: Some(1),
                source_ids,
                source_url: Some(validated.exact_url.clone()),
                original_metadata,
                media_mode: DownloadMode::Audio,
                ..Default::default()
            };

            let ses_id = crate::models::new_id("ses");
            let mut job = TrackJob::new(ses_id.clone(), track.clone());
            job.set_direct_source_audio(&validated.origin_provider);
            job.collection_name = Some("Direct Download".to_string());
            job.target_dir = Some(output_root.to_string_lossy().to_string());
            job.stages.metadata = StageStatus::Running;
            job.stages.matching = StageStatus::Pending;
            job.stages.downloading = StageStatus::Pending;
            job.match_decision = MatchDecision::UserApproved;
            job.user_authorized = true;
            job.authorization_note = "Explicit Direct Download requested by user".to_string();
            job.source_kind = Some("direct_source_audio".to_string());
            job.is_fallback_source = false;
            job.matching_basis =
                Some("Direct Download — exact submitted source URL (matchers bypassed)".into());
            job.selection_note = Some("Direct Download (no song matching)".into());
            job.current_stage = "inspecting metadata".to_string();

            let cand = MatchCandidate {
                url: validated.exact_url.clone(),
                title: validated.fallback_title.clone(),
                provider: validated.origin_provider.clone(),
                is_authorized_source: true,
                authorization_basis: "user_explicit_direct_download".to_string(),
                confidence: 1.0,
                matching_basis: job.matching_basis.clone(),
                selection_note: job.selection_note.clone(),
                ..Default::default()
            };
            job.selected_candidate = Some(cand.clone());
            job.candidates = vec![cand];

            let job_id = job.job_id.clone();
            let now = utc_now_iso();
            let manifest = SessionManifest {
                session_id: ses_id.clone(),
                collection: CollectionMetadata {
                    name: validated.fallback_title.clone(),
                    resource_type: ResourceType::DirectUrl,
                    source_provider: validated.origin_provider.clone(),
                    source_id: validated.video_id.clone(),
                    source_url: Some(validated.exact_url.clone()),
                    total_reported: Some(1),
                    tracks: vec![track],
                    freshness: MetadataFreshness::Unavailable,
                    resolver_notes: vec![
                        "Queued via Direct Download — exact source URL preserved; song matching bypassed."
                            .to_string(),
                    ],
                    is_complete: true,
                    provenance: vec!["direct_source_audio".to_string()],
                    media_mode: DownloadMode::Audio,
                    ..Default::default()
                },
                jobs: vec![job],
                created_at: now.clone(),
                updated_at: now,
                status: "preparing".to_string(),
                output_dir: output_root.to_string_lossy().to_string(),
                audio_format: settings.audio_format.clone(),
                bitrate_kbps: effective_bitrate(&settings),
                quality_mode: serde_json::to_value(settings.quality_mode)
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_string))
                    .unwrap_or_else(|| "best_available".into()),
                media_mode: DownloadMode::Audio,
            };

            match self.db.save_session_with_queue(&manifest) {
                Ok(()) => {
                    let _ = dump_manifest_to_file(&manifest);
                    if let Some(slot) = self.session_multi_flags.write().ok().as_mut() {
                        slot.insert(ses_id.clone(), false);
                    }
                    self.emit("session-updated", &manifest);
                    let item_idx = items.len();
                    items.push(DirectAudioQueueItemResult {
                        raw_input: raw,
                        ok: true,
                        session_id: Some(ses_id.clone()),
                        job_id: Some(job_id),
                        provider: Some(validated.origin_provider.clone()),
                        title: Some(validated.fallback_title.clone()),
                        thumbnail_url: None,
                        metadata_warning: None,
                        error: None,
                        warning: validated.warning.clone(),
                    });
                    pending_manifests.push((item_idx, validated, manifest));
                }
                Err(err) => {
                    failed_count += 1;
                    items.push(DirectAudioQueueItemResult {
                        raw_input: raw,
                        ok: false,
                        session_id: None,
                        job_id: None,
                        provider: Some(validated.origin_provider),
                        title: None,
                        thumbnail_url: None,
                        metadata_warning: None,
                        error: Some(format!("Failed to persist direct download job: {err}")),
                        warning: validated.warning,
                    });
                }
            }
        }

        // Phase 2: Bounded metadata-only inspection (max 3 concurrent) against each exact submitted URL.
        let inspect_timeout = Duration::from_secs(settings.network_timeout_seconds.clamp(5, 30));
        let sem = Arc::new(Semaphore::new(3));
        let inspected_results = futures_util::future::join_all(
            pending_manifests
                .into_iter()
                .map(|(item_idx, validated, manifest)| {
                    let sem_c = sem.clone();
                    async move {
                        let _permit = sem_c.acquire_owned().await;
                        let inspect_res = tokio::time::timeout(
                            inspect_timeout,
                            extractor.inspect_url(&validated.exact_url, false),
                        )
                        .await;
                        (item_idx, validated, manifest, inspect_res)
                    }
                }),
        )
        .await;

        // Phase 3: Persist final source title/thumbnail/duration atomically BEFORE submitting to scheduler.
        for (item_idx, validated, mut manifest, inspect_res) in inspected_results {
            let safe_url = redact_url_for_log(&validated.exact_url);
            let mut metadata_warning: Option<String> = None;
            let mut got_real_title = false;
            let mut got_thumb = false;

            let Some(mut job) = manifest.jobs.pop() else {
                continue;
            };
            match inspect_res {
                Ok(Ok(info)) => {
                    let meta = extract_direct_source_metadata(&info);
                    if let Some(real_title) = meta.title {
                        job.track.title = real_title.clone();
                        job.track
                            .provenance
                            .insert("title".to_string(), "direct_source_inspect".to_string());
                        job.track
                            .original_metadata
                            .insert("direct_source_title".to_string(), Value::String(real_title));
                        got_real_title = true;
                    }
                    if let Some(thumb) = meta.thumbnail_url {
                        job.track.artwork_url = Some(thumb.clone());
                        job.track
                            .provenance
                            .insert("thumbnail".to_string(), "direct_source_inspect".to_string());
                        job.track.original_metadata.insert(
                            "direct_source_thumbnail_redacted".to_string(),
                            Value::String(redact_url_for_log(&thumb)),
                        );
                        got_thumb = true;
                    }
                    if let Some(dur) = meta.duration_seconds {
                        job.track.duration_seconds = Some(dur);
                        job.track
                            .provenance
                            .insert("duration".to_string(), "direct_source_inspect".to_string());
                    }
                    if let Some(uploader) = meta.uploader {
                        job.track.channel_name = Some(uploader);
                        job.track
                            .provenance
                            .insert("channel".to_string(), "direct_source_inspect".to_string());
                    }
                    if let Some(artist) = meta.artist {
                        job.track.primary_artist = artist.clone();
                        job.track.artists = vec![artist];
                        job.track
                            .provenance
                            .insert("artist".to_string(), "direct_source_inspect".to_string());
                    }
                    job.track
                        .original_metadata
                        .insert("direct_metadata_fetched".to_string(), Value::Bool(true));

                    if !got_real_title && !got_thumb {
                        metadata_warning = Some(
                            "Source metadata did not expose a title or thumbnail; using fallback filename and continuing direct download."
                                .to_string(),
                        );
                    } else if !got_real_title {
                        metadata_warning = Some(
                            "Source metadata did not expose a title; using fallback filename."
                                .to_string(),
                        );
                    } else if !got_thumb {
                        metadata_warning = Some(
                            "Source thumbnail was unavailable; audio will download without embedded cover artwork."
                                .to_string(),
                        );
                    }
                    job.stages.metadata = if got_real_title {
                        StageStatus::Done
                    } else {
                        StageStatus::Skipped
                    };
                }
                Ok(Err(err)) => {
                    let clean_err = redact_url_for_log(&err);
                    metadata_warning = Some(format!(
                        "Could not retrieve source title/thumbnail metadata; using fallback filename and continuing direct download ({clean_err})."
                    ));
                    job.stages.metadata = StageStatus::Skipped;
                }
                Err(_) => {
                    metadata_warning = Some(
                        "Source metadata inspection timed out; using fallback filename and continuing direct download."
                            .to_string(),
                    );
                    job.stages.metadata = StageStatus::Skipped;
                }
            }

            if let Some(ref warn) = metadata_warning {
                job.track.original_metadata.insert(
                    "direct_metadata_warning".to_string(),
                    Value::String(warn.clone()),
                );
                self.logs.warn(
                    "download",
                    "Direct Download metadata inspection incomplete (non-fatal)",
                    format!("URL: {safe_url} | {warn}"),
                    Some(job.job_id.clone()),
                );
            }

            // Ensure the exact user-submitted URL is NEVER altered by metadata inspection.
            job.track.source_url = Some(validated.exact_url.clone());
            job.stages.downloading = StageStatus::Ready;
            job.current_stage = "queued".to_string();

            let cand = MatchCandidate {
                url: validated.exact_url.clone(),
                title: job.track.title.clone(),
                uploader: job.track.channel_name.clone().unwrap_or_default(),
                channel: job.track.channel_name.clone().unwrap_or_default(),
                artist: (!job.track.primary_artist.trim().is_empty())
                    .then_some(job.track.primary_artist.clone()),
                duration_seconds: job.track.duration_seconds,
                provider: validated.origin_provider.clone(),
                thumbnail_url: job.track.artwork_url.clone(),
                is_authorized_source: true,
                authorization_basis: "user_explicit_direct_download".to_string(),
                confidence: 1.0,
                matching_basis: job.matching_basis.clone(),
                selection_note: job.selection_note.clone(),
                ..Default::default()
            };
            job.selected_candidate = Some(cand.clone());
            job.candidates = vec![cand];

            let ses_id = manifest.session_id.clone();
            let job_id = job.job_id.clone();
            let final_title = job.track.title.clone();
            let final_thumb = job.track.artwork_url.clone();

            manifest.collection.name = final_title.clone();
            manifest.collection.artwork_url = final_thumb.clone();
            manifest.collection.source_url = Some(validated.exact_url.clone());
            manifest.collection.tracks = vec![job.track.clone()];
            manifest.collection.freshness = if got_real_title || got_thumb {
                MetadataFreshness::Current
            } else {
                MetadataFreshness::Unavailable
            };
            if let Some(ref warn) = metadata_warning {
                manifest.collection.resolver_notes.push(warn.clone());
            }
            manifest.status = "pending".to_string();
            manifest.updated_at = utc_now_iso();
            manifest.jobs = vec![job];

            match self.db.save_session_with_queue(&manifest) {
                Ok(()) => {
                    let _ = dump_manifest_to_file(&manifest);
                    self.logs.info(
                        "download",
                        "Queued Direct Download audio job (matchers bypassed)",
                        format!(
                            "Audio resolution strategy: DirectSourceAudio | Origin provider: {} | Title: {} | Thumbnail: {} | URL: {}",
                            validated.origin_provider,
                            final_title,
                            if got_thumb { "found" } else { "unavailable" },
                            safe_url
                        ),
                        Some(job_id.clone()),
                    );
                    self.emit("session-updated", &manifest);
                    self.scheduler
                        .submit(job_id.clone(), ses_id.clone(), false, false);
                    queued_count += 1;
                    last_session_id = Some(ses_id);
                    if let Some(slot) = items.get_mut(item_idx) {
                        slot.title = Some(final_title);
                        slot.thumbnail_url = final_thumb;
                        slot.metadata_warning = metadata_warning;
                    }
                }
                Err(err) => {
                    failed_count += 1;
                    if let Some(slot) = items.get_mut(item_idx) {
                        slot.ok = false;
                        slot.error = Some(format!("Failed to persist direct download metadata: {err}"));
                    }
                }
            }
        }

        Ok(DirectAudioQueueResult {
            queued_count,
            failed_count,
            last_session_id,
            items,
        })
    }

    /// Resolve display metadata for a single bulk-import preview row without queueing it.
    pub async fn resolve_bulk_item_metadata(
        &self,
        mut item: BulkImportItem,
        mode: DownloadMode,
        settings: &AppSettings,
    ) -> BulkImportItem {
        let parsed = parse_input(&item.original_url, mode);
        if !crate::bulk_import::is_supported_parsed_input(&parsed) {
            item.status = BulkItemStatus::Unsupported;
            item.error_message = Some(
                parsed
                    .error
                    .unwrap_or_else(|| "Unsupported URL.".to_string()),
            );
            item.selected = false;
            return item;
        }

        // Fast path for individual YouTube Music songs in Audio mode via InnerTube (no subprocess needed).
        if mode == DownloadMode::Audio
            && parsed.resource_type == ResourceType::Track
            && matches!(parsed.provider.as_str(), "youtube" | "youtube_music")
            && settings.prefer_youtube_music_audio
        {
            if let Some(ref vid) = parsed.video_id {
                let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
                if let Ok(ytm) = scraper.inspect_music_track(vid).await {
                    if ytm.is_atv() && !ytm.title.is_empty() {
                        item.title = Some(ytm.title);
                        item.artist = ytm.artist.map(|a| clean_topic_author(&a));
                        item.duration_seconds = ytm.duration_seconds;
                        item.artwork_url = ytm.artwork_url;
                        item.error_message = None;
                        return item;
                    }
                }
            }
        }

        match self
            .resolve_preview(&item.original_url, mode, settings, None, false)
            .await
        {
            Ok(preview) => {
                if let Some(msg) = preview.mode_mismatch_message {
                    item.error_message = Some(msg);
                    return item;
                }
                let col = preview.collection;
                item.title = (!col.name.is_empty()).then_some(col.name);
                item.artist = col.channel_name.or(col.owner).or_else(|| {
                    col.tracks
                        .first()
                        .map(|t| t.display_artists())
                        .filter(|s| !s.is_empty())
                });
                item.duration_seconds = if col.tracks.len() == 1 {
                    col.tracks[0].duration_seconds
                } else {
                    None
                };
                item.artwork_url = col.artwork_url.or(col.channel_artwork_url);
                item.error_message = None;
                // Update canonical fields if a short spotify.link expanded cleanly.
                if item.resource_type == ResourceType::Unknown
                    && col.resource_type != ResourceType::Unknown
                {
                    item.resource_type = col.resource_type.clone();
                    item.display_type =
                        crate::bulk_import::bulk_display_type(&col.resource_type, mode);
                    if let Some(ref su) = col.source_url {
                        item.canonical_url = Some(su.clone());
                        item.canonical_key = crate::bulk_import::canonical_dedup_key(su, mode);
                    }
                }
            }
            Err(err) => {
                item.error_message = Some(err);
            }
        }
        item
    }

    /// Submit a validated bulk import batch through the existing centralized `JobScheduler`.
    /// - Never creates a second queue or downloader.
    /// - Individual tracks are grouped into one ordered batch session preserving input order.
    /// - Playlists, albums, and channels use the existing `resolve_preview` + `create_and_start_session`
    ///   expansion & folder-icon workflows.
    /// - Never duplicates active jobs in the queue, and never lets one bad link block the batch.
    pub async fn submit_bulk_import(
        &self,
        req: BulkQueueRequest,
        settings: AppSettings,
    ) -> Result<BulkQueueResult, String> {
        self.sync_settings(&settings);
        let mode = req.media_mode;
        let history = self.db.build_bulk_history_index(mode);

        let mut items = req.items;
        items.sort_by_key(|i| i.item_order);

        let mut seen_this_submit: HashSet<String> = HashSet::new();
        let mut warnings: Vec<String> = Vec::new();
        let mut skipped_duplicates = 0usize;
        let mut skipped_active = 0usize;
        let mut failed_items = 0usize;
        let mut queued_items = 0usize;
        let mut queued_jobs = 0usize;

        enum PlannedEntry {
            SingleTrack {
                item_idx: usize,
                parsed: Box<ParsedInput>,
            },
            Collection {
                item_idx: usize,
            },
        }

        let mut planned: Vec<PlannedEntry> = Vec::new();

        for (idx, item) in items.iter_mut().enumerate() {
            if !item.selected {
                if item.status == BulkItemStatus::Valid || item.status == BulkItemStatus::Duplicate
                {
                    // Preserve duplicate reason if unselected duplicate.
                    if item.status == BulkItemStatus::Duplicate {
                        skipped_duplicates += 1;
                    }
                }
                continue;
            }

            let parsed = parse_input(&item.original_url, mode);
            if !crate::bulk_import::is_supported_parsed_input(&parsed) {
                item.status = BulkItemStatus::Unsupported;
                item.selected = false;
                item.error_message = Some(
                    parsed
                        .error
                        .unwrap_or_else(|| "Unsupported URL.".to_string()),
                );
                failed_items += 1;
                continue;
            }

            let canon_key = crate::bulk_import::canonical_dedup_key(&item.original_url, mode)
                .unwrap_or_else(|| {
                    parsed
                        .canonical_url
                        .clone()
                        .unwrap_or_else(|| item.original_url.clone())
                });
            item.canonical_key = Some(canon_key.clone());
            item.canonical_url = parsed.canonical_url.clone();
            item.provider = parsed.provider.clone();
            item.resource_type = parsed.resource_type.clone();
            item.display_type = crate::bulk_import::bulk_display_type(&parsed.resource_type, mode);

            let mode_ids = crate::bulk_import::db_identities_for_key(&canon_key, mode);
            let is_active = history.active_keys.contains(&canon_key)
                || mode_ids.iter().any(|id| history.active_keys.contains(id));
            if is_active {
                item.status = BulkItemStatus::Skipped;
                item.duplicate_reason = Some("Already active in queue".to_string());
                item.selected = false;
                skipped_active += 1;
                continue;
            }

            // Within the same submission batch, prevent exact duplicates unless IncludeDuplicates.
            if req.duplicate_mode != BulkDuplicateMode::IncludeDuplicates
                && !seen_this_submit.insert(canon_key.clone())
            {
                item.status = BulkItemStatus::Skipped;
                item.duplicate_reason = Some("Duplicate in this batch".to_string());
                item.selected = false;
                skipped_duplicates += 1;
                continue;
            }

            let is_completed = history.completed_keys.contains(&canon_key)
                || mode_ids
                    .iter()
                    .any(|id| history.completed_keys.contains(id));
            let is_imported = history.imported_keys.contains(&canon_key);

            match req.duplicate_mode {
                BulkDuplicateMode::SkipDuplicates if is_completed => {
                    item.status = BulkItemStatus::Skipped;
                    item.duplicate_reason = Some("Already downloaded".to_string());
                    item.selected = false;
                    skipped_duplicates += 1;
                    continue;
                }
                BulkDuplicateMode::OnlyNew if is_completed || is_imported => {
                    item.status = BulkItemStatus::Skipped;
                    item.duplicate_reason = Some(if is_completed {
                        "Already downloaded".to_string()
                    } else {
                        "Previously imported".to_string()
                    });
                    item.selected = false;
                    skipped_duplicates += 1;
                    continue;
                }
                _ => {}
            }

            if parsed.provider == "spotify" && mode == DownloadMode::Video {
                item.status = BulkItemStatus::Failed;
                item.error_message = Some(
                    "Spotify links are audio-source workflows. Switch to Audio Mode to download."
                        .to_string(),
                );
                failed_items += 1;
                continue;
            }

            let is_single_track = parsed.resource_type == ResourceType::Track;
            if is_single_track {
                planned.push(PlannedEntry::SingleTrack {
                    item_idx: idx,
                    parsed: Box::new(parsed),
                });
            } else {
                planned.push(PlannedEntry::Collection { item_idx: idx });
            }
        }

        let single_tracks_meta: Vec<(usize, ParsedInput)> = planned
            .iter()
            .filter_map(|p| match p {
                PlannedEntry::SingleTrack { item_idx, parsed } => {
                    Some((*item_idx, (**parsed).clone()))
                }
                PlannedEntry::Collection { .. } => None,
            })
            .collect();

        // Build one ordered batch SessionManifest for all individual tracks (if any).
        let mut batch_session_id: Option<String> = None;
        let mut item_to_job_id: HashMap<usize, String> = HashMap::new();
        let mut batch_job_order: Vec<(usize, String)> = Vec::new();

        if !single_tracks_meta.is_empty() {
            let output_root = PathBuf::from(&settings.output_dir);
            if let Err(e) = std::fs::create_dir_all(&output_root) {
                return Err(format!("Failed creating output directory: {e}"));
            }

            let batch_label = match req.chat_title.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(t) => format!("Bulk Import — {}", t.trim()),
                None if !req.source_label.trim().is_empty() => {
                    format!("Bulk Import — {}", req.source_label.trim())
                }
                None => format!("Bulk Import ({} items)", single_tracks_meta.len()),
            };

            let ses_id = crate::models::new_id("ses");
            let mut tracks: Vec<TrackMetadata> = Vec::with_capacity(single_tracks_meta.len());
            let mut jobs: Vec<TrackJob> = Vec::with_capacity(single_tracks_meta.len());

            // Pre-build TrackMetadata for every individual track, enriching missing YouTube titles lightly.
            let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
            let sp = SpotifyResolver::new(settings.network_timeout_seconds);

            for (pos, (item_idx, parsed)) in single_tracks_meta.iter().enumerate() {
                let item = &mut items[*item_idx];
                let trk: Option<TrackMetadata>;

                if parsed.provider == "spotify" {
                    let existing_title = item.title.clone().filter(|s| !s.trim().is_empty());
                    if let Some(title) = existing_title {
                        let mut source_ids = HashMap::new();
                        if let Some(ref rid) = parsed.resource_id {
                            source_ids.insert("spotify".into(), rid.clone());
                        }
                        let artist = item.artist.clone().unwrap_or_default();
                        trk = Some(TrackMetadata {
                            title,
                            primary_artist: artist.clone(),
                            artists: if artist.is_empty() {
                                vec![]
                            } else {
                                vec![artist]
                            },
                            duration_seconds: item.duration_seconds,
                            artwork_url: item.artwork_url.clone(),
                            collection_position: Some((pos + 1) as u32),
                            source_ids,
                            source_url: parsed.canonical_url.clone(),
                            media_mode: DownloadMode::Audio,
                            ..Default::default()
                        });
                    } else {
                        let col = sp
                            .resolve(
                                parsed,
                                &self.db,
                                settings.enable_public_spotify_fetch,
                                settings.cache_ttl_hours,
                                false,
                                &output_root,
                            )
                            .await;
                        if let Some(mut first) = col.tracks.into_iter().next() {
                            first.collection_position = Some((pos + 1) as u32);
                            first.media_mode = DownloadMode::Audio;
                            if !first.title.is_empty() {
                                item.title = Some(first.title.clone());
                            }
                            let disp_art = first.display_artists();
                            if !disp_art.is_empty() {
                                item.artist = Some(disp_art);
                            }
                            item.duration_seconds = first.duration_seconds;
                            item.artwork_url = first.artwork_url.clone();
                            trk = Some(first);
                        } else {
                            let err = col.resolver_notes.first().cloned().unwrap_or_else(|| {
                                "Could not resolve Spotify track metadata publicly.".to_string()
                            });
                            item.status = BulkItemStatus::Failed;
                            item.error_message = Some(err.clone());
                            warnings.push(format!("Skipped '{}': {err}", item.original_url));
                            failed_items += 1;
                            continue;
                        }
                    }
                } else {
                    // YouTube or YouTube Music individual song/video
                    let vid = parsed.video_id.clone().unwrap_or_default();
                    let target_url = match mode {
                        DownloadMode::Audio => parsed
                            .audio_mode_url
                            .clone()
                            .or_else(|| parsed.canonical_url.clone())
                            .unwrap_or_else(|| item.original_url.clone()),
                        DownloadMode::Video => parsed
                            .video_mode_url
                            .clone()
                            .or_else(|| parsed.canonical_url.clone())
                            .unwrap_or_else(|| item.original_url.clone()),
                    };
                    let mut title = item.title.clone().filter(|s| !s.trim().is_empty());
                    let mut artist = item.artist.clone().filter(|s| !s.trim().is_empty());
                    let mut artist_credits: Vec<ArtistCredit> = Vec::new();
                    let mut artists_prov: Option<&'static str> = None;
                    let mut duration = item.duration_seconds;
                    let mut artwork = item.artwork_url.clone();
                    let mut album: Option<String> = None;
                    let mut video_type: Option<String> = None;

                    if title.is_none()
                        && mode == DownloadMode::Audio
                        && settings.prefer_youtube_music_audio
                        && !vid.is_empty()
                    {
                        if let Ok(ytm) = scraper.inspect_music_track(&vid).await {
                            if !ytm.title.is_empty() {
                                title = Some(ytm.title.clone());
                            }
                            let ytm_credits: Vec<ArtistCredit> = if !ytm.artist_credits.is_empty() {
                                ytm.artist_credits.clone()
                            } else if let Some(ref a) = ytm.artist {
                                vec![ArtistCredit {
                                    name: a.clone(),
                                    id: None,
                                }]
                            } else {
                                Vec::new()
                            };
                            if !ytm_credits.is_empty() {
                                artist_credits = merge_artist_credits(&ytm_credits, &[]);
                                artist = artist_credits.first().map(|c| c.name.clone());
                                artists_prov = Some("ytm_next");
                            }
                            duration = duration.or(ytm.duration_seconds);
                            if ytm.is_atv() {
                                artwork = artwork.or(ytm.artwork_url);
                            }
                            album = ytm.album;
                            if !ytm.music_video_type.is_empty() {
                                video_type = Some(ytm.music_video_type);
                            }
                        }
                    }

                    let final_title = title.unwrap_or_else(|| {
                        if !vid.is_empty() {
                            vid.clone()
                        } else {
                            "Untitled".to_string()
                        }
                    });
                    if artist_credits.is_empty() {
                        if let Some(ref a) = artist {
                            artist_credits = merge_artist_credits(
                                &[ArtistCredit {
                                    name: a.clone(),
                                    id: None,
                                }],
                                &[],
                            );
                        }
                    }
                    let final_artists: Vec<String> =
                        artist_credits.iter().map(|c| c.name.clone()).collect();
                    let final_artist = final_artists.first().cloned().unwrap_or_default();
                    let mut source_ids = HashMap::new();
                    if !vid.is_empty() {
                        source_ids.insert("youtube".into(), vid);
                    }
                    item.title = Some(final_title.clone());
                    if !final_artist.is_empty() {
                        item.artist = Some(final_artists.join(", "));
                    }
                    item.duration_seconds = duration;
                    item.artwork_url = artwork.clone();

                    let mut trk_prov = HashMap::new();
                    if let Some(p) = artists_prov {
                        trk_prov.insert("artists".to_string(), p.to_string());
                    }
                    trk = Some(TrackMetadata {
                        title: final_title,
                        primary_artist: final_artist,
                        artists: final_artists,
                        artist_credits,
                        album,
                        duration_seconds: duration,
                        artwork_url: artwork,
                        collection_position: Some((pos + 1) as u32),
                        source_ids,
                        source_url: Some(target_url),
                        provenance: trk_prov,
                        media_mode: mode,
                        video_type,
                        ..Default::default()
                    });
                }

                if let Some(track) = trk {
                    let mut job = TrackJob::new(ses_id.clone(), track.clone());
                    job.collection_name = Some(batch_label.clone());
                    job.target_dir = Some(output_root.to_string_lossy().to_string());
                    job.set_origin_context(parsed.provider.clone());
                    let origin_label =
                        describe_origin_label(&parsed.provider, &parsed.resource_type);
                    job.track
                        .original_metadata
                        .entry("origin_source_label".to_string())
                        .or_insert_with(|| Value::String(origin_label.to_string()));
                    job.stages.metadata = if track.title.is_empty() {
                        StageStatus::Failed
                    } else {
                        StageStatus::Done
                    };
                    let jid = job.job_id.clone();
                    item.session_id = Some(ses_id.clone());
                    item.job_id = Some(jid.clone());
                    item.status = BulkItemStatus::Queued;
                    item.error_message = None;
                    item_to_job_id.insert(*item_idx, jid.clone());
                    batch_job_order.push((*item_idx, jid));
                    tracks.push(track);
                    jobs.push(job);
                    queued_items += 1;
                    queued_jobs += 1;
                }
            }

            if !jobs.is_empty() {
                let total = jobs.len() as u32;
                let source_provider = if tracks.iter().all(|t| t.source_ids.contains_key("spotify"))
                {
                    "spotify".to_string()
                } else if mode == DownloadMode::Audio {
                    "youtube_music".to_string()
                } else {
                    "youtube".to_string()
                };
                let manifest = SessionManifest {
                    session_id: ses_id.clone(),
                    collection: CollectionMetadata {
                        name: batch_label,
                        resource_type: ResourceType::Playlist,
                        source_provider,
                        total_reported: Some(total),
                        tracks,
                        freshness: MetadataFreshness::Imported,
                        is_complete: true,
                        media_mode: mode,
                        ..Default::default()
                    },
                    jobs,
                    created_at: utc_now_iso(),
                    updated_at: utc_now_iso(),
                    status: "pending".to_string(),
                    output_dir: output_root.to_string_lossy().to_string(),
                    audio_format: settings.audio_format.clone(),
                    bitrate_kbps: effective_bitrate(&settings),
                    quality_mode: serde_json::to_value(settings.quality_mode)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_else(|| "best_available".into()),
                    media_mode: mode,
                };

                self.db.save_session_with_queue(&manifest)?;
                let _ = dump_manifest_to_file(&manifest);
                if let Some(slot) = self.session_multi_flags.write().ok().as_mut() {
                    slot.insert(ses_id.clone(), manifest.jobs.len() > 1);
                }
                self.emit_session_light(&manifest);
                batch_session_id = Some(ses_id);
            }
        }

        // Submit individual track jobs & expand/submit collections in exact original input order.
        let mut collection_session_ids: Vec<String> = Vec::new();
        let multi_batch = batch_job_order.len() > 1;
        for entry in planned {
            match entry {
                PlannedEntry::SingleTrack { item_idx, .. } => {
                    if let (Some(ses_id), Some(jid)) =
                        (batch_session_id.as_ref(), item_to_job_id.get(&item_idx))
                    {
                        self.scheduler
                            .submit(jid.clone(), ses_id.clone(), multi_batch, false);
                    }
                }
                PlannedEntry::Collection { item_idx } => {
                    let raw_url = items[item_idx].original_url.clone();
                    match self
                        .resolve_preview(&raw_url, mode, &settings, None, false)
                        .await
                    {
                        Ok(preview) => {
                            if let Some(msg) = preview.mode_mismatch_message {
                                items[item_idx].status = BulkItemStatus::Failed;
                                items[item_idx].error_message = Some(msg.clone());
                                warnings.push(format!("Skipped '{raw_url}': {msg}"));
                                failed_items += 1;
                                continue;
                            }
                            let col = preview.collection;
                            if !col.name.is_empty() {
                                items[item_idx].title = Some(col.name.clone());
                            }
                            if let Some(owner) =
                                col.channel_name.clone().or_else(|| col.owner.clone())
                            {
                                items[item_idx].artist = Some(owner);
                            }
                            items[item_idx].artwork_url = col
                                .artwork_url
                                .clone()
                                .or_else(|| col.channel_artwork_url.clone());

                            match self
                                .create_and_start_session(col, settings.clone(), None, None, None)
                                .await
                            {
                                Ok(manifest) => {
                                    let job_count = manifest.jobs.len();
                                    let sid = manifest.session_id.clone();
                                    items[item_idx].session_id = Some(sid.clone());
                                    if job_count == 1 {
                                        items[item_idx].job_id =
                                            Some(manifest.jobs[0].job_id.clone());
                                    }
                                    items[item_idx].status = BulkItemStatus::Queued;
                                    items[item_idx].error_message = None;
                                    collection_session_ids.push(sid);
                                    queued_items += 1;
                                    queued_jobs += job_count;
                                }
                                Err(err) => {
                                    items[item_idx].status = BulkItemStatus::Failed;
                                    items[item_idx].error_message = Some(err.clone());
                                    warnings.push(format!("Failed queueing '{raw_url}': {err}"));
                                    failed_items += 1;
                                }
                            }
                        }
                        Err(err) => {
                            items[item_idx].status = BulkItemStatus::Failed;
                            items[item_idx].error_message = Some(err.clone());
                            warnings.push(format!("Failed resolving '{raw_url}': {err}"));
                            failed_items += 1;
                        }
                    }
                }
            }
        }

        let now = utc_now_iso();
        let total_found = items.len();
        let supported_count = items
            .iter()
            .filter(|i| i.status != BulkItemStatus::Unsupported)
            .count();
        let unsupported_count = total_found.saturating_sub(supported_count);
        let duplicate_count = items
            .iter()
            .filter(|i| {
                i.status == BulkItemStatus::Duplicate
                    || (i.status == BulkItemStatus::Skipped && i.duplicate_reason.is_some())
            })
            .count();
        let import_id = req
            .import_id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| crate::models::new_id("imp"));

        let mut record = BulkImportRecord {
            import_id,
            source_type: req.source_type,
            source_label: req.source_label,
            chat_title: req.chat_title,
            media_mode: mode,
            total_found,
            supported_count,
            unsupported_count,
            duplicate_count,
            accepted_count: queued_items,
            skipped_count: skipped_duplicates + skipped_active,
            completed_count: 0,
            failed_count: failed_items,
            active_count: queued_items,
            review_count: 0,
            created_at: now.clone(),
            updated_at: now,
        };

        self.db.save_bulk_import_batch(&record, &items)?;
        if let Some(detail) = self.db.get_bulk_import_detail(&record.import_id) {
            record = detail.record;
        }
        self.logs.info(
            "import",
            format!(
                "Bulk import queued {queued_items} item(s) ({queued_jobs} job(s)), skipped {}, failed {failed_items}.",
                skipped_duplicates + skipped_active
            ),
            &record.source_label,
            None,
        );
        self.emit("bulk-import-updated", &record);

        Ok(BulkQueueResult {
            import_record: record,
            batch_session_id,
            collection_session_ids,
            queued_items,
            queued_jobs,
            skipped_duplicates,
            skipped_active,
            failed_items,
            items,
            warnings,
        })
    }

    fn is_multi_job_session(&self, session_id: &str) -> bool {
        if let Ok(g) = self.session_multi_flags.read() {
            if let Some(&v) = g.get(session_id) {
                return v;
            }
        }
        let multi = self
            .db
            .get_session(session_id)
            .is_some_and(|s| s.jobs.len() > 1);
        if let Ok(mut g) = self.session_multi_flags.write() {
            g.insert(session_id.to_string(), multi);
        }
        multi
    }

    async fn run_scheduled_job(&self, job_id: String, control: watch::Receiver<ControlSignal>) {
        let Some(job) = self.db.get_job(&job_id) else {
            self.logs.warn(
                "system",
                format!("Scheduled job {job_id} no longer exists in database; skipping."),
                "",
                Some(job_id),
            );
            return;
        };
        // Never execute terminal or unapproved review jobs from stale submissions.
        if job.is_complete
            || matches!(
                job.overall_status(),
                "completed" | "skipped" | "cancelled" | "needs_review" | "needs_authorization"
            )
        {
            return;
        }
        let settings = self.current_settings();
        let updated = self.execute_job(job, &settings, control).await;
        self.commit_job_transition(&updated, true);
    }

    fn handle_job_panic(&self, job_id: String, message: String) {
        self.logs.error(
            "system",
            format!("Worker crashed for job {job_id}"),
            &message,
            Some(job_id.clone()),
        );
        if let Some(mut job) = self.db.get_job(&job_id) {
            job.stages.downloading = StageStatus::Failed;
            job.current_stage = "failed".into();
            job.speed_text.clear();
            job.eta_text.clear();
            job.error_message = Some(format!("Internal worker error: {message}"));
            self.commit_job_transition(&job, true);
        }
    }

    async fn execute_job(
        &self,
        job: TrackJob,
        settings: &AppSettings,
        control: watch::Receiver<ControlSignal>,
    ) -> TrackJob {
        let ytdlp = self.build_ytdlp(settings);
        self.execute_job_with_extractor(job, settings, &ytdlp, control)
            .await
    }

    /// Execute a single `TrackJob` using the supplied `MediaExtractor` (enables deterministic
    /// mock-based integration tests across the full download -> FFmpeg -> tagging -> verify flow).
    pub async fn execute_job_with_extractor(
        &self,
        mut job: TrackJob,
        settings: &AppSettings,
        ytdlp: &dyn MediaExtractor,
        control: watch::Receiver<ControlSignal>,
    ) -> TrackJob {
        let base_dir = PathBuf::from(
            job.target_dir
                .clone()
                .unwrap_or_else(|| settings.output_dir.clone()),
        );
        let ffmpeg = self.build_ffmpeg(settings);
        let enrichers = self.build_enrichers(settings);
        let art_mgr = self.build_artwork_mgr(settings);

        if job.media_mode == DownloadMode::Video {
            return self
                .execute_video_job(job, &base_dir, settings, ytdlp, &ffmpeg, control)
                .await;
        }

        let is_direct_source =
            job.effective_audio_strategy() == AudioResolutionStrategy::DirectSourceAudio;

        // ── AUDIO MODE WORKFLOW ─────────────────────────────────────────────
        // Stage 1: Metadata enrichment (skipped completely for explicit Direct Download jobs)
        job.current_stage = "metadata".into();
        job.stages.metadata = StageStatus::Running;
        self.emit_job(&job);
        if !is_direct_source && settings.enrich_metadata && !job.track.title.is_empty() {
            enrichers.enrich_track(&mut job.track).await;
        }
        if !is_direct_source && detect_is_likely_playlist_collage(job.track.artwork_url.as_deref())
        {
            job.track.artwork_url = None;
        }
        job.stages.metadata = if job.track.title.is_empty() {
            StageStatus::Failed
        } else {
            StageStatus::Done
        };
        self.emit_job(&job);

        if check_control(&control).is_err() {
            return mark_control_exit(job, &control, self);
        }

        // Stage 2: Route strictly by immutable origin resolution strategy
        job.current_stage = "matching".into();
        job.stages.matching = StageStatus::Running;
        self.emit_job(&job);
        if !self.resolve_audio_match(&mut job, settings, ytdlp).await {
            self.emit_job(&job);
            return job;
        }

        // Stage 3: Authorization gate
        let Some(cand) = job.selected_candidate.clone() else {
            job.stages.matching = StageStatus::Failed;
            job.error_message = Some("No audio source selected.".into());
            self.emit_job(&job);
            return job;
        };
        let is_catalogue_song = cand.is_catalogue_song();
        let auto_ok = job.match_decision == MatchDecision::AutoApproved
            && (cand.confidence >= settings.match_auto_threshold || is_catalogue_song)
            && settings.authorization_mode != AuthorizationMode::AuthorizedOnly;
        let is_authorized = job.user_authorized || cand.is_authorized_source || auto_ok;
        if !is_authorized {
            job.stages.matching = StageStatus::NeedsAuthorization;
            job.current_stage = "awaiting authorization".into();
            job.error_message =
                Some("Confirm download permission in Candidate Review before queuing.".into());
            self.emit_job(&job);
            return job;
        }
        job.stages.matching = StageStatus::Done;
        job.stages.downloading = StageStatus::Ready;
        job.current_stage = "ready".into();
        job.error_message = None;
        self.emit_job(&job);

        // Duplicate / conflict policy.
        // Explicit Direct Download jobs intentionally bypass `detect_duplicates` so a previously
        // resolved shorter song for the same video ID never hijacks or skips the direct stream.
        let mut target_path = build_output_path(
            &base_dir,
            &job.track,
            &settings.audio_format,
            &settings.filename_template,
            "",
            false,
        );
        if settings.detect_duplicates && !is_direct_source {
            if let Some(dup) = self
                .db
                .find_completed_job_by_identity(&job.track.canonical_identity())
            {
                if let Some(ref dp) = dup.output_path {
                    if Path::new(dp).is_file() && settings.conflict_policy == ConflictPolicy::Skip {
                        job.output_path = Some(dp.clone());
                        job.stages.downloading = StageStatus::Skipped;
                        job.stages.conversion = StageStatus::Skipped;
                        job.stages.tagging = StageStatus::Skipped;
                        job.stages.artwork = StageStatus::Skipped;
                        job.stages.verification = StageStatus::Done;
                        job.is_complete = true;
                        job.current_stage = "skipped (duplicate)".into();
                        self.emit_job(&job);
                        return job;
                    }
                }
            }
        }
        if target_path.exists() {
            match settings.conflict_policy {
                ConflictPolicy::Skip => {
                    job.output_path = Some(target_path.to_string_lossy().to_string());
                    job.stages.downloading = StageStatus::Skipped;
                    job.stages.conversion = StageStatus::Skipped;
                    job.stages.tagging = StageStatus::Skipped;
                    job.stages.artwork = StageStatus::Skipped;
                    job.stages.verification = StageStatus::Done;
                    job.is_complete = true;
                    job.current_stage = "skipped (exists)".into();
                    self.emit_job(&job);
                    return job;
                }
                ConflictPolicy::Rename => {
                    target_path = build_output_path(
                        &base_dir,
                        &job.track,
                        &settings.audio_format,
                        &settings.filename_template,
                        "",
                        true,
                    );
                }
                ConflictPolicy::Overwrite => {}
            }
        }

        // Stage 4: Download audio with retries + partial resume
        let raw_path = match self
            .download_audio_with_retries(&mut job, &cand.url, settings, ytdlp, control.clone())
            .await
        {
            Ok(p) => p,
            Err(reason) if reason == "__PAUSED__" || reason == "__CANCELLED__" => {
                return mark_control_exit(job, &control, self);
            }
            Err(err) => {
                let display_err = if is_direct_source {
                    format!("Direct source download failed: {err}")
                } else {
                    err
                };
                job.stages.downloading = StageStatus::Failed;
                job.current_stage = "download failed".into();
                job.error_message = Some(display_err.clone());
                self.logs.error(
                    "download",
                    if is_direct_source {
                        format!("Direct source download failed for '{}'", job.track.title)
                    } else {
                        format!("Audio download failed for '{}'", job.track.title)
                    },
                    display_err,
                    Some(job.job_id.clone()),
                );
                self.emit_job(&job);
                return job;
            }
        };

        // Stage 5: FFmpeg conversion & honest quality comparison
        job.current_stage = "converting".into();
        job.stages.conversion = StageStatus::Running;
        job.progress_percent = 80.0;
        self.emit_job(&job);

        let temp_converted =
            get_work_dir().join(format!("{}.{}", job.job_id, settings.audio_format));
        match ffmpeg
            .convert_audio(
                &raw_path,
                &temp_converted,
                &settings.audio_format,
                effective_bitrate(settings),
                settings.quality_mode,
            )
            .await
        {
            Ok((_, comparison)) => {
                job.quality = Some(comparison);
                job.stages.conversion = StageStatus::Done;
            }
            Err(err) => {
                job.stages.conversion = StageStatus::Failed;
                job.error_message = Some(format!("Conversion failed: {err}"));
                job.current_stage = "conversion failed".into();
                self.logs.error(
                    "ffmpeg",
                    format!("Conversion failed for '{}'", job.track.title),
                    err,
                    Some(job.job_id.clone()),
                );
                self.emit_job(&job);
                return job;
            }
        }

        // Stage 6: Transactional Audio Artwork Commit
        // Strict eligibility order:
        //   1. Official album artwork (Spotify / YTM album / Cover Art Archive)
        //   2. Official playlist artwork
        //   3. Artwork from a validated official Art Track (MUSIC_VIDEO_TYPE_ATV)
        //   4. Verified square music catalogue artwork (iTunes / CAA)
        // Ordinary YouTube video thumbnails (`i.ytimg.com`, non-ATV frames, 16:9 images)
        // are NEVER eligible as album/release/track artwork in Audio mode.
        let mut art_asset = None;
        if settings.embed_artwork && !is_direct_source {
            job.current_stage = "artwork".into();
            job.stages.artwork = StageStatus::Running;
            self.emit_job(&job);

            let cand_is_verified_atv = cand.is_verified_atv() && !cand.is_fallback_source;
            let cand_is_catalogue_song = cand.is_catalogue_song() && !cand.is_fallback_source;

            let mut art_sources: Vec<(String, ArtworkSourceKind)> = Vec::new();
            let push_audio_art =
                |list: &mut Vec<(String, ArtworkSourceKind)>, url: &str, verified_atv: bool| {
                    let kind = classify_audio_artwork_url(url, verified_atv);
                    if kind.is_eligible_for_release_or_track_audio()
                        && !detect_is_likely_playlist_collage(Some(url))
                    {
                        list.push((url.to_string(), kind));
                    }
                };

            if let Some(ref u) = cand.thumbnail_url {
                if !cand.is_fallback_source && cand_is_catalogue_song {
                    push_audio_art(&mut art_sources, u, cand_is_verified_atv);
                }
            }
            if let Some(ref u) = job.track.artwork_url {
                let track_is_atv = job
                    .track
                    .video_type
                    .as_deref()
                    .is_some_and(|m| m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"));
                push_audio_art(&mut art_sources, u, track_is_atv || cand_is_verified_atv);
            }

            if let Some((asset, kind)) = art_mgr.fetch_best_audio_artwork(&art_sources).await {
                // Stage temp artwork file before committing to embedded tags or release folder icon.
                let temp_art_path = get_work_dir().join(format!(
                    "{}.art.{}",
                    job.job_id,
                    if asset.mime_type == "image/png" {
                        "png"
                    } else {
                        "jpg"
                    }
                ));
                let _ = crate::artwork::atomic_write_bytes(&temp_art_path, &asset.data);

                // Commit to release folder icon ONLY if folder icons are enabled, target is not the
                // shared root output dir, and no valid official icon has already been committed.
                let output_root = PathBuf::from(&settings.output_dir);
                if settings.create_folder_icons
                    && base_dir != output_root
                    && base_dir.is_dir()
                    && !has_committed_folder_icon(&base_dir)
                {
                    if let Ok(st) =
                        commit_folder_icon_if_absent(&base_dir, &asset.data, "Music", true)
                    {
                        job.folder_icon_status = Some(format!("{st} ({})", kind.label()));
                        self.logs.info(
                            "icon",
                            format!("Committed validated artwork icon — {}", base_dir.display()),
                            &st,
                            Some(job.job_id.clone()),
                        );
                    }
                }
                let _ = std::fs::remove_file(&temp_art_path);

                job.artwork_provenance = Some(kind.label().to_string());
                job.artwork_status = format!(
                    "committed {}x{} square ({})",
                    asset.width,
                    asset.height,
                    kind.label()
                );
                job.stages.artwork = StageStatus::Done;
                art_asset = Some(asset);
            } else {
                // Artwork unavailable — preserve existing folder icon and allow download to succeed.
                job.artwork_status = "unavailable (no official square music artwork)".into();
                job.stages.artwork = StageStatus::Skipped;
            }
        } else if is_direct_source {
            // Explicit Direct Download exception: accept the exact submitted source's own
            // thumbnail (including ordinary 16:9 YouTube video thumbnails) and preserve its aspect ratio.
            if !settings.embed_artwork {
                job.stages.artwork = StageStatus::Skipped;
                job.artwork_status = "disabled (preference)".into();
            } else if let Some(thumb_url) = job
                .track
                .artwork_url
                .clone()
                .filter(|u| !u.trim().is_empty())
            {
                job.current_stage = "artwork".into();
                job.stages.artwork = StageStatus::Running;
                self.emit_job(&job);
                match art_mgr.fetch_direct_source_thumbnail(&thumb_url).await {
                    Ok(asset) => {
                        job.artwork_provenance = Some("direct_source_thumbnail".into());
                        job.artwork_status = format!(
                            "committed {}x{} ({})",
                            asset.width, asset.height, asset.mime_type
                        );
                        job.stages.artwork = StageStatus::Done;
                        job.track.original_metadata.remove("direct_artwork_warning");
                        art_asset = Some(asset);
                    }
                    Err(err) => {
                        let warn_msg = format!(
                            "Source thumbnail could not be embedded (audio download unaffected): {err}"
                        );
                        job.track.original_metadata.insert(
                            "direct_artwork_warning".to_string(),
                            Value::String(warn_msg.clone()),
                        );
                        job.artwork_status = format!("unavailable ({err})");
                        job.stages.artwork = StageStatus::Skipped;
                        self.logs.warn(
                            "artwork",
                            format!("Direct Download thumbnail skipped for '{}'", job.track.title),
                            &warn_msg,
                            Some(job.job_id.clone()),
                        );
                    }
                }
            } else {
                job.stages.artwork = StageStatus::Skipped;
                job.artwork_status = "unavailable (no source thumbnail)".into();
            }
        } else {
            job.stages.artwork = StageStatus::Skipped;
            job.artwork_status = "disabled".into();
        }

        // Stage 7: Tagging & read-back verification
        job.current_stage = "tagging".into();
        job.stages.tagging = StageStatus::Running;
        job.progress_percent = 92.0;
        self.emit_job(&job);
        let tag_res = embed_metadata_and_artwork_with_opts(
            &temp_converted,
            &job.track,
            art_asset.as_ref(),
            settings.embed_metadata,
            settings.embed_artwork,
            is_direct_source,
        );
        if tag_res.artwork_verified && (is_direct_source || tag_res.artwork_is_square) {
            job.artwork_status = if is_direct_source {
                format!(
                    "{}x{} verified ({})",
                    tag_res.artwork_width.unwrap_or(0),
                    tag_res.artwork_height.unwrap_or(0),
                    tag_res.artwork_mime
                )
            } else {
                format!(
                    "{}x{} square verified ({})",
                    tag_res.artwork_width.unwrap_or(0),
                    tag_res.artwork_height.unwrap_or(0),
                    tag_res.artwork_mime
                )
            };
        } else if is_direct_source && art_asset.is_some() && !tag_res.artwork_verified {
            let warn_msg = format!(
                "Audio saved, but embedded cover artwork could not be verified ({}).",
                tag_res
                    .warnings
                    .first()
                    .map(String::as_str)
                    .unwrap_or("format may not support cover art")
            );
            job.track.original_metadata.insert(
                "direct_artwork_warning".to_string(),
                Value::String(warn_msg.clone()),
            );
            job.artwork_status = "embedding warning (audio valid)".into();
            job.stages.artwork = StageStatus::Skipped;
            self.logs.warn(
                "artwork",
                format!("Direct Download cover verification warning for '{}'", job.track.title),
                &warn_msg,
                Some(job.job_id.clone()),
            );
        }
        job.stages.tagging = if tag_res.ok {
            if settings.embed_metadata {
                StageStatus::Done
            } else {
                StageStatus::Skipped
            }
        } else {
            StageStatus::Failed
        };

        // Stage 8: Final FFprobe verification before moving into destination
        job.current_stage = "verifying".into();
        job.stages.verification = StageStatus::Running;
        self.emit_job(&job);
        let final_probe = ffmpeg.probe_file(&temp_converted).await;
        let mut errors = tag_res.errors;
        if let Some(ref e) = final_probe.error {
            errors.push(format!("FFprobe verification failed: {e}"));
        }
        if final_probe.file_size_bytes == 0 {
            errors.push("Output file is empty.".into());
        }
        if !errors.is_empty() {
            job.verification_errors = errors.clone();
            job.stages.verification = StageStatus::Failed;
            job.error_message = Some(errors.join("; "));
            job.current_stage = "verification failed".into();
            self.emit_job(&job);
            return job;
        }

        if let Some(parent) = target_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(&temp_converted, &target_path).is_err() {
            if let Err(e) = std::fs::copy(&temp_converted, &target_path) {
                job.stages.verification = StageStatus::Failed;
                job.error_message = Some(format!("Failed moving output to destination: {e}"));
                self.emit_job(&job);
                return job;
            }
            let _ = std::fs::remove_file(&temp_converted);
        }
        let _ = std::fs::remove_file(&raw_path);

        job.output_path = Some(target_path.to_string_lossy().to_string());
        job.temp_path = None;
        job.stages.verification = StageStatus::Done;
        job.progress_percent = 100.0;
        job.speed_text.clear();
        job.eta_text.clear();
        job.is_complete = true;
        job.error_message = None;
        job.current_stage = "completed".into();
        self.logs.info(
            "verify",
            format!(
                "Saved '{}'",
                target_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
            ),
            final_probe.quality_label(),
            Some(job.job_id.clone()),
        );
        self.emit_job(&job);
        job
    }

    async fn execute_video_job(
        &self,
        mut job: TrackJob,
        base_dir: &Path,
        settings: &AppSettings,
        ytdlp: &dyn MediaExtractor,
        ffmpeg: &FFmpegTools,
        control: watch::Receiver<ControlSignal>,
    ) -> TrackJob {
        let Some(src_url) = job.track.source_url.clone() else {
            job.stages.downloading = StageStatus::Failed;
            job.error_message = Some("No video URL available.".into());
            self.emit_job(&job);
            return job;
        };
        let video_url = extract_video_id_from_url(&src_url)
            .map(|id| as_youtube_track_url(&id))
            .unwrap_or(src_url);

        job.stages.matching = StageStatus::Done;
        job.stages.downloading = StageStatus::Running;
        job.current_stage = "downloading video".into();
        self.emit_job(&job);

        let _ = std::fs::create_dir_all(base_dir);
        let rendered_name = crate::naming::render_track_filename(
            &job.track,
            &settings.video_container,
            &settings.video_filename_template,
        );
        let stem = Path::new(&rendered_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("video")
            .to_string();
        let output_tmpl = base_dir
            .join(format!("{stem}.%(ext)s"))
            .to_string_lossy()
            .to_string();

        let req = VideoDownloadRequest {
            url: video_url,
            output_template: output_tmpl,
            format_id: job.track.selected_format_id.clone(),
            resolution: settings.video_resolution.clone(),
            container: settings.video_container.clone(),
            codec_pref: settings.video_codec_pref.clone(),
            audio_pref: settings.video_audio_pref.clone(),
            merge_no_reencode: settings.video_merge_no_reencode,
            embed_thumbnail: settings.video_embed_thumbnail,
            resume_partial: settings.resume_partial,
        };

        let svc = self.clone();
        let job_id_cb = job.job_id.clone();
        let last_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let estimator = Arc::new(std::sync::Mutex::new(
            crate::telemetry::SpeedEtaEstimator::default(),
        ));
        let last_emit = Arc::new(std::sync::Mutex::new(
            Instant::now() - Duration::from_secs(1),
        ));
        let _tx_guard = self.begin_transfer();
        let on_prog: Arc<dyn Fn(ProgressUpdate) + Send + Sync> = Arc::new(move |u| {
            let prev = last_bytes.swap(u.downloaded_bytes, std::sync::atomic::Ordering::Relaxed);
            if u.downloaded_bytes > prev {
                svc.add_downloaded_bytes(u.downloaded_bytes - prev);
            } else if u.status == "downloading" && prev > 100_000 && u.downloaded_bytes < prev / 2 {
                // Separate stream started (e.g., audio after video); count initial chunk without double-counting.
                svc.add_downloaded_bytes(u.downloaded_bytes);
            }
            let should_emit = u.status == "finished"
                || last_emit
                    .lock()
                    .map(|mut ts| {
                        if ts.elapsed() >= Duration::from_millis(250) {
                            *ts = Instant::now();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false);
            if !should_emit {
                return;
            }
            let (speed_text, eta_text) = if u.status == "finished" {
                ("Merging streams".to_string(), "—".to_string())
            } else if let Ok(mut est) = estimator.lock() {
                let d = est.record(u.downloaded_bytes, u.total_bytes, Instant::now());
                let spd = if d.phase == "sampling" && !u.speed_text.is_empty() {
                    u.speed_text.clone()
                } else {
                    d.speed_text
                };
                let eta = if d.eta_seconds.is_none() && !u.eta_text.is_empty() && d.phase == "sampling" {
                    u.eta_text.clone()
                } else {
                    d.eta_text
                };
                (spd, eta)
            } else {
                (u.speed_text, u.eta_text)
            };
            let lite = crate::telemetry::JobProgressLite {
                id: format!("music_video:{job_id_cb}"),
                source_job_id: job_id_cb.clone(),
                progress_percent: (u.percent * 0.94).clamp(0.0, 94.0),
                speed_text,
                eta_text,
                stage: if u.status == "finished" {
                    "merging streams".into()
                } else {
                    "downloading video".into()
                },
                downloaded_bytes: u.downloaded_bytes,
                total_bytes: u.total_bytes,
            };
            svc.emit("job-progress", &lite);
        });

        match ytdlp.download_video(req, control.clone(), on_prog).await {
            Ok(Some(out_path)) => {
                job.stages.downloading = StageStatus::Done;
                job.stages.conversion = StageStatus::Done;
                job.stages.tagging = StageStatus::Done;
                job.stages.artwork = StageStatus::Skipped;
                job.current_stage = "verifying".into();
                self.emit_job(&job);
                let probe = ffmpeg.probe_file(&out_path).await;
                if let Some(e) = probe.error {
                    job.stages.verification = StageStatus::Failed;
                    job.error_message = Some(format!("Video verification failed: {e}"));
                } else {
                    job.output_path = Some(out_path.to_string_lossy().to_string());
                    job.stages.verification = StageStatus::Done;
                    job.is_complete = true;
                    job.progress_percent = 100.0;
                    job.current_stage = "completed".into();
                    self.logs.info(
                        "verify",
                        format!(
                            "Saved video '{}'",
                            out_path.file_name().and_then(|n| n.to_str()).unwrap_or("")
                        ),
                        probe.quality_label(),
                        Some(job.job_id.clone()),
                    );
                }
            }
            Ok(None) => {
                job.stages.downloading = StageStatus::Failed;
                job.error_message =
                    Some("Video download completed without reporting output file path.".into());
            }
            Err(r) if r == "__PAUSED__" || r == "__CANCELLED__" => {
                return mark_control_exit(job, &control, self);
            }
            Err(err) => {
                job.stages.downloading = StageStatus::Failed;
                job.current_stage = "download failed".into();
                job.error_message = Some(err.clone());
                self.logs.error(
                    "download",
                    format!("Video download failed for '{}'", job.track.title),
                    err,
                    Some(job.job_id.clone()),
                );
            }
        }
        job.speed_text.clear();
        job.eta_text.clear();
        self.emit_job(&job);
        job
    }

    /// Route Audio-mode matching strictly by the job's immutable originating resolution strategy.
    /// - `DirectSourceAudio` -> exact submitted source URL only (bypasses saved approved sources,
    ///   Aeri, SpotifyLegacy, search, and metadata inspection).
    /// - `DirectYouTubeAeri` -> `resolve_direct_youtube_aeri()` (Aeri Songs search, never SpotifyLegacy)
    /// - `SpotifyLegacy`     -> `resolve_spotify_to_ytm()` (original Spotify matcher, never Aeri)
    /// - `DirectUrl`         -> direct user-supplied URL passthrough
    async fn resolve_audio_match(
        &self,
        job: &mut TrackJob,
        settings: &AppSettings,
        ytdlp: &dyn MediaExtractor,
    ) -> bool {
        let strategy = job.effective_audio_strategy();
        if strategy == AudioResolutionStrategy::DirectSourceAudio {
            let Some(src_url) = job.track.source_url.clone() else {
                job.stages.matching = StageStatus::Failed;
                job.current_stage = "match rejected".into();
                job.error_message =
                    Some("No direct source URL stored on Direct Download job.".into());
                return false;
            };
            let validated = match validate_direct_audio_url(&src_url) {
                Ok(v) => v,
                Err(err) => {
                    job.stages.matching = StageStatus::Failed;
                    job.current_stage = "match rejected".into();
                    job.error_message = Some(err);
                    return false;
                }
            };
            let note = "Direct Download (no song matching)".to_string();
            let basis =
                "Direct Download — exact submitted source URL (matchers bypassed)".to_string();
            let cand = MatchCandidate {
                url: validated.exact_url.clone(),
                title: job.track.title.clone(),
                uploader: job.track.channel_name.clone().unwrap_or_default(),
                channel: job.track.channel_name.clone().unwrap_or_default(),
                artist: (!job.track.primary_artist.trim().is_empty())
                    .then_some(job.track.primary_artist.clone()),
                duration_seconds: job.track.duration_seconds,
                provider: job.effective_origin_provider().to_string(),
                thumbnail_url: job.track.artwork_url.clone(),
                is_authorized_source: true,
                authorization_basis: "user_explicit_direct_download".into(),
                confidence: 1.0,
                matching_basis: Some(basis.clone()),
                is_fallback_source: false,
                selection_note: Some(note.clone()),
                ..Default::default()
            };
            job.resolution_strategy = Some(AudioResolutionStrategy::DirectSourceAudio);
            if job.origin_provider.is_none() && !job.provider.is_empty() {
                job.origin_provider = Some(job.provider.clone());
            }
            job.selected_candidate = Some(cand.clone());
            job.candidates = vec![cand];
            job.match_decision = MatchDecision::UserApproved;
            job.user_authorized = true;
            job.authorization_note = "Explicit Direct Download requested by user".into();
            job.source_kind = Some("direct_source_audio".into());
            job.is_fallback_source = false;
            job.matching_basis = Some(basis);
            job.selection_note = Some(note);
            self.logs.info(
                "download",
                "Direct Download bypassed matchers and approved-source lookup",
                format!(
                    "Audio resolution strategy: DirectSourceAudio | Origin provider: {} | URL: {}",
                    job.effective_origin_provider(),
                    redact_url_for_log(&validated.exact_url)
                ),
                Some(job.job_id.clone()),
            );
            return true;
        }

        if job.selected_candidate.is_some() && job.match_decision == MatchDecision::UserApproved {
            return true;
        }
        if let Some((saved_cand, note)) =
            self.db.get_approved_source(&job.track.canonical_identity())
        {
            job.selected_candidate = Some(saved_cand.clone());
            job.candidates = vec![saved_cand];
            job.match_decision = MatchDecision::UserApproved;
            job.user_authorized = true;
            job.authorization_note = note;
            return true;
        }

        // Lock strategy on legacy pre-4.3.4 jobs once resolved without overwriting new jobs.
        if job.resolution_strategy.is_none() {
            job.resolution_strategy = Some(strategy);
        }
        if job.origin_provider.is_none() && !job.provider.is_empty() {
            job.origin_provider = Some(job.provider.clone());
        }

        let scraper = YouTubeMusicScraper::new(settings.network_timeout_seconds);
        match strategy {
            AudioResolutionStrategy::DirectSourceAudio => unreachable!("handled above"),
            AudioResolutionStrategy::DirectYouTubeAeri => {
                self.resolve_direct_youtube_aeri(job, settings, &scraper)
                    .await
            }
            AudioResolutionStrategy::SpotifyLegacy => {
                self.resolve_spotify_to_ytm(job, settings, ytdlp, &scraper)
                    .await
            }
            AudioResolutionStrategy::DirectUrl => {
                let Some(src_url) = job.track.source_url.clone() else {
                    job.stages.matching = StageStatus::Failed;
                    job.current_stage = "match rejected".into();
                    job.error_message = Some("No direct audio URL available.".into());
                    return false;
                };
                let cand = MatchCandidate {
                    url: src_url,
                    title: job.track.title.clone(),
                    uploader: job.track.channel_name.clone().unwrap_or_default(),
                    channel: job.track.channel_name.clone().unwrap_or_default(),
                    duration_seconds: job.track.duration_seconds,
                    provider: job.effective_origin_provider().to_string(),
                    thumbnail_url: job.track.artwork_url.clone(),
                    is_authorized_source: true,
                    authorization_basis: "user_supplied_url".into(),
                    confidence: 1.0,
                    ..Default::default()
                };
                job.selected_candidate = Some(cand.clone());
                job.candidates = vec![cand];
                job.match_decision = MatchDecision::AutoApproved;
                job.user_authorized = true;
                job.source_kind = Some("direct".into());
                true
            }
            AudioResolutionStrategy::VideoPipeline => {
                job.stages.matching = StageStatus::Failed;
                job.current_stage = "invalid strategy".into();
                job.error_message =
                    Some("Video-pipeline job cannot enter Audio-mode matching.".into());
                false
            }
        }
    }

    /// Strategy A: Direct YouTube / YouTube Music Audio resolution via verified ATV shortcut
    /// and Aeri-style YouTube Music Songs search. Never calls `SpotifyLegacyMatcher`.
    async fn resolve_direct_youtube_aeri(
        &self,
        job: &mut TrackJob,
        settings: &AppSettings,
        scraper: &YouTubeMusicScraper,
    ) -> bool {
        let Some(src_url) = job.track.source_url.clone() else {
            job.stages.matching = StageStatus::Failed;
            job.current_stage = "match rejected".into();
            job.error_message = Some("No YouTube source URL available.".into());
            return false;
        };
        let source_label = job
            .track
            .original_metadata
            .get("origin_source_label")
            .and_then(|v| v.as_str())
            .unwrap_or(if job.effective_origin_provider() == "youtube_music" {
                "YouTube Music song"
            } else {
                "YouTube video"
            })
            .to_string();

        if !settings.prefer_youtube_music_audio {
            let cand = MatchCandidate {
                url: src_url,
                title: job.track.title.clone(),
                uploader: job.track.channel_name.clone().unwrap_or_default(),
                channel: job.track.channel_name.clone().unwrap_or_default(),
                duration_seconds: job.track.duration_seconds,
                provider: job.effective_origin_provider().to_string(),
                thumbnail_url: job.track.artwork_url.clone(),
                is_authorized_source: true,
                authorization_basis: "user_supplied_url".into(),
                confidence: 1.0,
                ..Default::default()
            };
            job.selected_candidate = Some(cand.clone());
            job.candidates = vec![cand];
            job.match_decision = MatchDecision::AutoApproved;
            job.user_authorized = true;
            job.source_kind = Some("direct".into());
            return true;
        }

        // Native Aeri Music Song fast-path (ZERO rematching!):
        // When a track came directly from Aeri's native YouTube Music artist release, album
        // (including Android VR swapped rows), playlist, or verified song endpoint, use its exact
        // song ID, URL, metadata, and official artwork directly without running any matcher.
        if is_native_aeri_song_track(&job.track) {
            let song_id = job
                .track
                .source_ids
                .get("youtube")
                .cloned()
                .unwrap_or_default();
            let music_url = as_music_track_url(&song_id);
            let aeri_prov = job
                .track
                .provenance
                .get("aeri_source")
                .cloned()
                .unwrap_or_else(|| PROVENANCE_NATIVE_SONG.to_string());
            let is_atv = job
                .track
                .video_type
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("MUSIC_VIDEO_TYPE_ATV"));
            let media_class = if is_atv {
                MusicMediaClass::OfficialArtTrack
            } else {
                MusicMediaClass::YtmCatalogueSong
            };
            let official_art = job
                .track
                .artwork_url
                .clone()
                .filter(|u| !is_ordinary_video_thumbnail_url(u))
                .map(|u| upgrade_ytm_square_artwork_url(&u));
            let uploader_display = if !job.track.primary_artist.trim().is_empty() {
                if is_atv {
                    format!("{} - Topic", job.track.primary_artist)
                } else {
                    job.track.primary_artist.clone()
                }
            } else {
                "YouTube Music".to_string()
            };
            let note = format!(
                "Direct native YouTube Music catalogue song ({aeri_prov}) — queued without rematching"
            );
            let cand = MatchCandidate {
                url: music_url,
                title: job.track.title.clone(),
                artist: (!job.track.primary_artist.trim().is_empty())
                    .then_some(job.track.primary_artist.clone()),
                artists: job.track.artists.clone(),
                artist_credits: job.track.artist_credits.clone(),
                uploader: uploader_display.clone(),
                channel: uploader_display,
                album: job.track.album.clone(),
                album_id: job
                    .track
                    .original_metadata
                    .get("album_id")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                duration_seconds: job.track.duration_seconds,
                release_year: job.track.release_year,
                provider: "ytmusic_catalogue".into(),
                thumbnail_url: official_art,
                is_authorized_source: true,
                authorization_basis: aeri_prov.clone(),
                confidence: 1.0,
                music_video_type: job.track.video_type.clone(),
                media_class,
                source_provenance: aeri_prov.clone(),
                is_explicit: job.track.is_explicit.unwrap_or(false),
                matching_basis: Some(note.clone()),
                is_fallback_source: false,
                selection_note: Some(note.clone()),
                catalogue_validation_passed: Some(true),
                ..Default::default()
            };
            self.logs.info(
                "matcher",
                format!(
                    "DirectYouTubeAeri native song direct pass: '{}'",
                    job.track.title
                ),
                format!(
                    "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Provenance: {aeri_prov} | Song ID: {song_id} | Skipped rematching | Decision: Auto-approved"
                ),
                Some(job.job_id.clone()),
            );
            job.selected_candidate = Some(cand.clone());
            job.candidates = vec![cand];
            job.match_decision = MatchDecision::AutoApproved;
            job.user_authorized = true;
            job.source_kind = Some(if is_atv {
                "ytm_atv".into()
            } else {
                "ytm_catalogue_song".into()
            });
            job.media_class = Some(media_class);
            job.matching_basis = Some(note.clone());
            job.is_fallback_source = false;
            job.selection_note = Some(note);
            job.stages.matching = StageStatus::Done;
            job.stages.downloading = StageStatus::Ready;
            job.current_stage = "ready".into();
            job.error_message = None;
            return true;
        }

        // Step 1: Check true `musicVideoType` of this video ID via YTM InnerTube `next`.
        let orig_vid = extract_video_id_from_url(&src_url);
        let mut orig_mvt = job.track.video_type.clone().unwrap_or_default();
        let mut orig_thumb = job
            .track
            .artwork_url
            .clone()
            .filter(|u| !is_ordinary_video_thumbnail_url(u));
        if let Some(ref vid) = orig_vid {
            if let Ok(ytm_info) = scraper.inspect_music_track(vid).await {
                if !ytm_info.music_video_type.is_empty() {
                    orig_mvt = ytm_info.music_video_type.clone();
                    job.track.video_type = Some(ytm_info.music_video_type.clone());
                }
                if ytm_info.is_atv() {
                    if !ytm_info.title.is_empty()
                        && (job.track.title.is_empty() || job.track.title == *vid)
                    {
                        job.track.title = ytm_info.title.clone();
                    }
                    if let Some(sq_art) = ytm_info
                        .artwork_url
                        .clone()
                        .filter(|u| !is_ordinary_video_thumbnail_url(u))
                    {
                        let upgraded = upgrade_ytm_square_artwork_url(&sq_art);
                        job.track.artwork_url = Some(upgraded.clone());
                        orig_thumb = Some(upgraded);
                    }
                    if let Some(ref alb) = ytm_info.album {
                        job.track.album = Some(alb.clone());
                    }
                    let ytm_raw_credits: Vec<ArtistCredit> = if !ytm_info.artist_credits.is_empty()
                    {
                        ytm_info.artist_credits.clone()
                    } else if let Some(ref art) = ytm_info.artist {
                        vec![ArtistCredit {
                            name: art.clone(),
                            id: None,
                        }]
                    } else {
                        Vec::new()
                    };
                    let clean_credits = merge_artist_credits(&ytm_raw_credits, &[]);
                    if !clean_credits.is_empty() {
                        job.track.primary_artist = clean_credits[0].name.clone();
                        job.track.artists = clean_credits.iter().map(|c| c.name.clone()).collect();
                        job.track.artist_credits = clean_credits;
                        job.track
                            .provenance
                            .insert("artists".to_string(), "ytm_next".to_string());
                    }
                    if job.track.duration_seconds.is_none() {
                        job.track.duration_seconds = ytm_info.duration_seconds;
                    }
                    let music_url = as_music_track_url(vid);
                    let cand = MatchCandidate {
                        url: music_url,
                        title: job.track.title.clone(),
                        artist: Some(job.track.primary_artist.clone()),
                        uploader: format!("{} - Topic", job.track.primary_artist),
                        channel: format!("{} - Topic", job.track.primary_artist),
                        album: job.track.album.clone(),
                        duration_seconds: job.track.duration_seconds,
                        provider: "ytmusic_catalogue".into(),
                        thumbnail_url: orig_thumb,
                        is_authorized_source: true,
                        authorization_basis: "ytmusic_atv_catalogue".into(),
                        confidence: 1.0,
                        music_video_type: Some("MUSIC_VIDEO_TYPE_ATV".into()),
                        media_class: MusicMediaClass::OfficialArtTrack,
                        source_provenance: "ytm_next".into(),
                        artists: job.track.artists.clone(),
                        artist_credits: job.track.artist_credits.clone(),
                        album_id: ytm_info.album_id.clone(),
                        is_explicit: ytm_info.is_explicit,
                        matching_basis: Some(
                            "Verified direct YouTube Music Art Track via InnerTube next".into(),
                        ),
                        is_fallback_source: false,
                        selection_note: Some("Official YouTube Music Art Track (ATV)".into()),
                        ..Default::default()
                    };
                    self.logs.info(
                        "matcher",
                        format!("DirectYouTubeAeri verified ATV shortcut: '{}'", job.track.title),
                        format!(
                            "Audio resolution strategy: DirectYouTubeAeri | Source: {source_label} | Resolver: Verified direct ATV shortcut | Selected: {} | Validation: Passed | Decision: Auto-approved",
                            job.track.title
                        ),
                        Some(job.job_id.clone()),
                    );
                    job.selected_candidate = Some(cand.clone());
                    job.candidates = vec![cand];
                    job.track.provenance.insert(
                        "aeri_source".to_string(),
                        PROVENANCE_NATIVE_SONG.to_string(),
                    );
                    job.match_decision = MatchDecision::AutoApproved;
                    job.user_authorized = true;
                    job.source_kind = Some("ytm_atv".into());
                    job.media_class = Some(MusicMediaClass::OfficialArtTrack);
                    job.matching_basis =
                        Some("Verified direct YouTube Music Art Track via InnerTube next".into());
                    job.is_fallback_source = false;
                    job.selection_note = Some("Official YouTube Music Art Track".into());
                    return true;
                }

                // Non-ATV video: extract legitimate YouTube Music artist credits & IDs
                // without overwriting source title, channel_name, artwork, or origin fields.
                let ytm_raw_credits: Vec<ArtistCredit> = if !ytm_info.artist_credits.is_empty() {
                    ytm_info.artist_credits.clone()
                } else if !ytm_info.artists.is_empty() {
                    ytm_info
                        .artists
                        .iter()
                        .map(|name| ArtistCredit {
                            name: name.clone(),
                            id: None,
                        })
                        .collect()
                } else if let Some(ref art) = ytm_info.artist {
                    vec![ArtistCredit {
                        name: art.clone(),
                        id: None,
                    }]
                } else {
                    Vec::new()
                };
                if !ytm_raw_credits.is_empty() {
                    let existing_is_channel_fallback = job
                        .track
                        .provenance
                        .get("artists")
                        .is_some_and(|p| p == "channel_fallback");
                    let has_linked_id = ytm_raw_credits
                        .iter()
                        .any(|c| c.id.as_deref().is_some_and(|id| !id.trim().is_empty()));
                    let merged_credits = if existing_is_channel_fallback && has_linked_id {
                        merge_artist_credits(&ytm_raw_credits, &[])
                    } else {
                        merge_artist_credits(&ytm_raw_credits, &job.track.artist_credits)
                    };
                    if !merged_credits.is_empty() {
                        job.track.primary_artist = merged_credits[0].name.clone();
                        job.track.artists = merged_credits.iter().map(|c| c.name.clone()).collect();
                        job.track.artist_credits = merged_credits;
                        job.track
                            .provenance
                            .insert("artists".to_string(), "ytm_next".to_string());
                    }
                }
                if job.track.duration_seconds.is_none() {
                    job.track.duration_seconds = ytm_info.duration_seconds;
                }
            }
        }

        // Step 2: Run Aeri Songs discovery (`searched_song` -> `search_songs_in_english` -> first five -> `same_song`).
        // Accepted Aeri matches are NEVER gated or reordered by the legacy weighted CandidateMatcher.
        let outcome =
            resolve_song_with_aeri_for_source(scraper, &job.track, false, &source_label).await;
        for entry in &outcome.logs {
            if entry.is_warning {
                self.logs.warn(
                    "matcher",
                    &entry.summary,
                    &entry.detail,
                    Some(job.job_id.clone()),
                );
            } else {
                self.logs.info(
                    "matcher",
                    &entry.summary,
                    &entry.detail,
                    Some(job.job_id.clone()),
                );
            }
        }
        apply_resolved_song_to_job(
            job,
            &outcome,
            orig_vid.as_deref(),
            &orig_mvt,
            orig_thumb,
            &src_url,
            false, // Original YouTube video fallback is strictly disabled for DirectYouTubeAeri.
        )
    }

    /// Strategy B: Restored original Spotify-to-YouTube Music matching workflow (from commit `3bd8d3c`).
    /// Strictly independent of Aeri: does NOT call `resolve_song_with_aeri()`, `same_song()`,
    /// Aeri's first-five cap, video-title cleanup, or the `Original Mix` compatibility rule.
    /// Never overwrites `job.origin_provider`, `job.resolution_strategy`, or `job.track.source_url`.
    async fn resolve_spotify_to_ytm(
        &self,
        job: &mut TrackJob,
        settings: &AppSettings,
        ytdlp: &dyn MediaExtractor,
        scraper: &YouTubeMusicScraper,
    ) -> bool {
        let source_label = job
            .track
            .original_metadata
            .get("origin_source_label")
            .and_then(|v| v.as_str())
            .unwrap_or("Spotify")
            .to_string();
        let query = build_search_query(&job.track.artists, &job.track.title);
        let ytm_query =
            build_spotify_ytm_query(&job.track.effective_primary_artist(), &job.track.title);
        let mut raw_candidates = Vec::new();
        if settings.search_provider == "ytmsearch" {
            if let Ok(page_res) = scraper
                .search_songs_with_pages(&ytm_query, settings.search_result_limit.max(12), 2)
                .await
            {
                let mut crawled = page_res.candidates;
                let mut inspected = 0usize;
                for c in &mut crawled {
                    if inspected < 3 && (c.duration_seconds.is_none() || c.album.is_none()) {
                        inspected += 1;
                        if let Ok(info) = ytdlp.inspect_url(&c.url, false).await {
                            if let Some(det) = info_json_to_candidate(&info, &c.provider) {
                                c.duration_seconds = c.duration_seconds.or(det.duration_seconds);
                                c.album = c.album.clone().or(det.album);
                                c.license = det.license.or(c.license.clone());
                                c.source_codec = det.source_codec;
                                c.source_bitrate_kbps = det.source_bitrate_kbps;
                                c.source_is_lossless = det.source_is_lossless;
                            }
                        }
                    }
                }
                raw_candidates = crawled;
            }
        }
        if raw_candidates.is_empty() {
            if let Ok(mut found) = ytdlp.search_yt(&query, settings.search_result_limit).await {
                for c in &mut found {
                    c.media_class = MusicMediaClass::Unknown;
                    c.source_provenance = "yt_dlp_search".to_string();
                    c.is_fallback_source = true;
                }
                raw_candidates = found;
            }
        }

        let spotify_matcher = SpotifyLegacyMatcher::new(
            settings.match_auto_threshold,
            settings.match_review_threshold,
        );
        let (scored, selected, decision) =
            spotify_matcher.evaluate_candidates(&job.track, raw_candidates);
        job.candidates = scored;
        job.selected_candidate = selected.clone();
        job.match_decision = decision;

        if let Some(ref sel) = selected {
            let is_atv = sel.is_verified_atv();
            let is_cat_song = sel.media_class == MusicMediaClass::YtmCatalogueSong;
            job.media_class = Some(sel.media_class);
            job.matching_basis = sel.matching_basis.clone();
            job.source_kind = Some(if is_atv {
                "spotify_matched_atv".into()
            } else if is_cat_song {
                "spotify_matched_catalogue_song".into()
            } else {
                "spotify_matched_other".into()
            });
            job.is_fallback_source = !(is_atv || is_cat_song);
            job.selection_note = Some(if is_atv {
                "Matched official YouTube Music Art Track (ATV)".into()
            } else if is_cat_song {
                "Matched validated YouTube Music catalogue song (Songs filter, MVT absent)".into()
            } else {
                "Matched non-catalogue discovery source".into()
            });
        }

        match decision {
            MatchDecision::NoMatch | MatchDecision::Rejected => {
                let reason = selected
                    .as_ref()
                    .filter(|s| !s.rejection_reasons.is_empty())
                    .map(|s| s.rejection_reasons.join("; "))
                    .unwrap_or_else(|| {
                        if decision == MatchDecision::NoMatch {
                            "No confident matching audio source found.".into()
                        } else {
                            "Top candidate was rejected due to mismatch or unwanted version markers."
                                .into()
                        }
                    });
                self.logs.warn(
                    "matcher",
                    format!("SpotifyLegacy rejected/no match for '{}'", job.track.title),
                    format!(
                        "Audio resolution strategy: SpotifyLegacy | Source: {source_label} | Resolver: Original Spotify-to-YTM matcher | Track: {} | Validation: Rejected | Reason: {reason}",
                        job.track.title
                    ),
                    Some(job.job_id.clone()),
                );
                job.stages.matching = StageStatus::Failed;
                job.current_stage = "match rejected".into();
                job.error_message = Some(reason);
                false
            }
            MatchDecision::Ambiguous => {
                let cand_desc = selected
                    .as_ref()
                    .map(|s| format!("{} ({:.0}%)", s.title, s.confidence * 100.0))
                    .unwrap_or_else(|| "none".to_string());
                self.logs.warn(
                    "matcher",
                    format!("SpotifyLegacy needs review for '{}'", job.track.title),
                    format!(
                        "Audio resolution strategy: SpotifyLegacy | Source: {source_label} | Resolver: Original Spotify-to-YTM matcher | Track: {} | Candidate selected: {cand_desc} | Validation: Needs review",
                        job.track.title
                    ),
                    Some(job.job_id.clone()),
                );
                job.stages.matching = StageStatus::NeedsReview;
                job.current_stage = "needs review".into();
                job.error_message = Some(
                    "Ambiguous match — open Candidate Review to select an approved source.".into(),
                );
                false
            }
            _ => {
                let cand_title = selected
                    .as_ref()
                    .map(|s| s.title.as_str())
                    .unwrap_or("unknown");
                if settings.authorization_mode == AuthorizationMode::AuthorizedOnly
                    && selected.as_ref().is_some_and(|c| !c.is_authorized_source)
                {
                    job.stages.matching = StageStatus::NeedsAuthorization;
                    job.current_stage = "needs authorization".into();
                    job.error_message = Some(
                        "Authorized-only mode: confirm permission in Candidate Review.".into(),
                    );
                    false
                } else {
                    self.logs.info(
                        "matcher",
                        format!("SpotifyLegacy matched '{}'", cand_title),
                        format!(
                            "Audio resolution strategy: SpotifyLegacy | Source: {source_label} | Resolver: Original Spotify-to-YTM matcher | Track: {} | Candidate selected: {cand_title} | Validation: Passed",
                            job.track.title
                        ),
                        Some(job.job_id.clone()),
                    );
                    true
                }
            }
        }
    }

    async fn download_audio_with_retries(
        &self,
        job: &mut TrackJob,
        url: &str,
        settings: &AppSettings,
        ytdlp: &dyn MediaExtractor,
        control: watch::Receiver<ControlSignal>,
    ) -> Result<PathBuf, String> {
        let temp_dir = get_temp_downloads_dir();
        let max_attempts = 1 + settings.max_retries;
        let mut last_err = String::new();

        for attempt in 1..=max_attempts {
            check_control(&control)?;
            job.retries_used = attempt - 1;
            job.stages.downloading = StageStatus::Running;
            job.current_stage = if attempt == 1 {
                "downloading".into()
            } else {
                format!("retrying ({attempt}/{max_attempts})")
            };
            self.emit_job(job);

            let svc = self.clone();
            let job_id_cb = job.job_id.clone();
            let last_bytes = Arc::new(std::sync::atomic::AtomicU64::new(0));
            let estimator = Arc::new(std::sync::Mutex::new(
                crate::telemetry::SpeedEtaEstimator::default(),
            ));
            let last_emit = Arc::new(std::sync::Mutex::new(
                Instant::now() - Duration::from_secs(1),
            ));
            let _tx_guard = self.begin_transfer();
            let on_prog: Arc<dyn Fn(ProgressUpdate) + Send + Sync> = Arc::new(move |u| {
                let prev =
                    last_bytes.swap(u.downloaded_bytes, std::sync::atomic::Ordering::Relaxed);
                if u.downloaded_bytes > prev {
                    svc.add_downloaded_bytes(u.downloaded_bytes - prev);
                } else if u.status == "downloading" && prev > 100_000 && u.downloaded_bytes < prev / 2 {
                    svc.add_downloaded_bytes(u.downloaded_bytes);
                }
                let should_emit = u.status == "finished"
                    || last_emit
                        .lock()
                        .map(|mut ts| {
                            if ts.elapsed() >= Duration::from_millis(250) {
                                *ts = Instant::now();
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(false);
                if !should_emit {
                    return;
                }
                let (speed_text, eta_text) = if u.status == "finished" {
                    ("Finalizing".to_string(), "0s".to_string())
                } else if let Ok(mut est) = estimator.lock() {
                    let d = est.record(u.downloaded_bytes, u.total_bytes, Instant::now());
                    let spd = if d.phase == "sampling" && !u.speed_text.is_empty() {
                        u.speed_text.clone()
                    } else {
                        d.speed_text
                    };
                    let eta =
                        if d.eta_seconds.is_none() && !u.eta_text.is_empty() && d.phase == "sampling"
                        {
                            u.eta_text.clone()
                        } else {
                            d.eta_text
                        };
                    (spd, eta)
                } else {
                    (u.speed_text, u.eta_text)
                };
                let lite = crate::telemetry::JobProgressLite {
                    id: format!("music_video:{job_id_cb}"),
                    source_job_id: job_id_cb.clone(),
                    progress_percent: (u.percent * 0.78).clamp(0.0, 78.0),
                    speed_text,
                    eta_text,
                    stage: "downloading".into(),
                    downloaded_bytes: u.downloaded_bytes,
                    total_bytes: u.total_bytes,
                };
                svc.emit("job-progress", &lite);
            });

            match ytdlp
                .download_audio(
                    url,
                    &temp_dir,
                    &job.job_id,
                    settings.quality_mode,
                    settings.resume_partial,
                    control.clone(),
                    on_prog,
                )
                .await
            {
                Ok(p) => {
                    job.temp_path = Some(p.to_string_lossy().to_string());
                    job.stages.downloading = StageStatus::Done;
                    job.progress_percent = 78.0;
                    self.emit_job(job);
                    return Ok(p);
                }
                Err(r) if r == "__PAUSED__" || r == "__CANCELLED__" => return Err(r),
                Err(e) => {
                    last_err = e;
                    if attempt < max_attempts {
                        let delay =
                            settings.retry_backoff_seconds * 2_f64.powi((attempt - 1) as i32);
                        tokio::time::sleep(std::time::Duration::from_secs_f64(delay)).await;
                    }
                }
            }
        }
        Err(format!(
            "Failed after {max_attempts} attempt(s): {last_err}"
        ))
    }

    pub async fn pause_job(&self, job_id: &str) {
        if self
            .scheduler
            .request_control(job_id, ControlSignal::Paused)
            == ControlOutcome::RemovedFromQueue
        {
            self.persist_control_state_for_queued(job_id, ControlSignal::Paused);
        }
    }

    pub async fn cancel_job(&self, job_id: &str) {
        if self
            .scheduler
            .request_control(job_id, ControlSignal::Cancelled)
            == ControlOutcome::RemovedFromQueue
        {
            self.persist_control_state_for_queued(job_id, ControlSignal::Cancelled);
        }
    }

    pub async fn pause_all(&self) {
        let drained = self.scheduler.signal_all(ControlSignal::Paused);
        for job_id in drained {
            self.persist_control_state_for_queued(&job_id, ControlSignal::Paused);
        }
    }

    pub async fn cancel_all(&self) {
        let drained = self.scheduler.signal_all(ControlSignal::Cancelled);
        for job_id in drained {
            self.persist_control_state_for_queued(&job_id, ControlSignal::Cancelled);
        }
    }

    fn persist_control_state_for_queued(&self, job_id: &str, signal: ControlSignal) {
        let Some(mut job) = self.db.get_job(job_id) else {
            return;
        };
        if job.is_complete
            || matches!(
                job.overall_status(),
                "completed" | "skipped" | "needs_review" | "needs_authorization"
            )
        {
            return;
        }
        match signal {
            ControlSignal::Paused => {
                job.stages.downloading = StageStatus::Paused;
                job.current_stage = "paused".into();
                job.error_message = Some("Paused — ready to resume.".into());
            }
            ControlSignal::Cancelled => {
                job.stages.downloading = StageStatus::Cancelled;
                job.current_stage = "cancelled".into();
                job.error_message = Some("Cancelled by user.".into());
            }
            ControlSignal::Running => return,
        }
        job.speed_text.clear();
        job.eta_text.clear();
        self.commit_job_transition(&job, false);
    }

    /// Remove DB job records ONLY (never deletes files on disk, never terminates active downloads!).
    pub async fn remove_jobs(&self, job_ids: Vec<String>) -> Result<usize, String> {
        let active = self.active_job_ids().await;
        let safe_ids: Vec<String> = job_ids
            .into_iter()
            .filter(|id| !active.contains(id))
            .collect();
        // If any removed job was sitting queued (not yet running), dequeue it immediately.
        for id in &safe_ids {
            let _ = self.scheduler.request_control(id, ControlSignal::Cancelled);
        }
        self.db.remove_jobs_bulk(&safe_ids)
    }

    pub async fn clear_jobs_by_status(&self, statuses: Vec<String>) -> Result<usize, String> {
        let active = self.active_job_ids().await;
        let refs: Vec<&str> = statuses
            .iter()
            .map(String::as_str)
            .filter(|s| *s != "running")
            .collect();
        let ids = self.db.list_job_ids_by_status(&refs, &active);
        self.db.remove_jobs_bulk(&ids)
    }

    pub async fn delete_sessions(&self, session_ids: Vec<String>) -> Result<usize, String> {
        let active = self.active_job_ids().await;
        self.db.delete_sessions_bulk(&session_ids, &active)
    }

    pub async fn clear_history(&self) -> Result<usize, String> {
        let active = self.active_job_ids().await;
        self.db.clear_all_inactive_sessions(&active)
    }

    /// Explicitly separate operation: delete the downloaded media file on disk for a non-running job.
    pub async fn delete_downloaded_file(&self, job_id: &str) -> Result<bool, String> {
        if self.active_job_ids().await.contains(job_id) {
            return Err("Cancel this active download before deleting its file.".to_string());
        }
        let job = self
            .db
            .get_job(job_id)
            .ok_or_else(|| "Job record not found.".to_string())?;
        let Some(ref out_path) = job.output_path else {
            return Ok(false);
        };
        let p = Path::new(out_path);
        if p.is_file() {
            std::fs::remove_file(p).map_err(|e| format!("Failed to delete file: {e}"))?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Apply a user candidate selection and authorization decision for a single job.
    /// - Validates candidate URL and authorization state.
    /// - Atomically persists updated job, `persistent_queue`, and parent `sessions` manifest
    ///   without touching any sibling job or restarting the collection.
    /// - Immediately submits and wakes the centralized scheduler (`prioritize = true`).
    pub async fn apply_user_decision(
        &self,
        job_id: &str,
        candidate: MatchCandidate,
        authorized: bool,
        remember: bool,
        settings: AppSettings,
    ) -> Result<(), String> {
        let url_trimmed = candidate.url.trim().to_string();
        if !(url_trimmed.starts_with("https://") || url_trimmed.starts_with("http://")) {
            return Err("Selected candidate URL must start with http:// or https://.".to_string());
        }

        let (mut job, _ses) = self
            .db
            .get_job_with_session(job_id)
            .ok_or_else(|| "Job or its original session was not found.".to_string())?;

        if job.is_complete {
            return Err("This job is already completed.".to_string());
        }

        let mut cand = candidate;
        cand.url = url_trimmed;
        let is_atv = cand.is_verified_atv();
        let is_cat_song = cand.media_class == MusicMediaClass::YtmCatalogueSong;
        if authorized {
            cand.is_authorized_source = true;
            cand.authorization_basis = if cand.is_fallback_source {
                "user_approved_fallback_video".into()
            } else if is_atv {
                "ytmusic_atv_catalogue".into()
            } else if is_cat_song {
                "ytmusic_catalogue_song".into()
            } else {
                "user_authorized".into()
            };
        }

        job.match_decision = MatchDecision::UserApproved;
        job.user_authorized = authorized;
        job.is_fallback_source = cand.is_fallback_source;
        job.media_class = Some(cand.media_class);
        // Discard provisional artwork from rejected candidates; only carry forward validated artwork
        // belonging to the approved official music candidate.
        if cand.is_fallback_source {
            cand.thumbnail_url = None;
            if job
                .track
                .artwork_url
                .as_deref()
                .is_some_and(is_ordinary_video_thumbnail_url)
            {
                job.track.artwork_url = None;
            }
            job.artwork_status = "pending catalogue artwork".into();
        } else if is_atv {
            job.track.video_type = Some("MUSIC_VIDEO_TYPE_ATV".into());
            if let Some(ref art) = cand
                .thumbnail_url
                .as_ref()
                .filter(|u| !is_ordinary_video_thumbnail_url(u))
            {
                job.track.artwork_url = Some(upgrade_ytm_square_artwork_url(art));
            }
            job.artwork_status = "pending commit".into();
        } else if is_cat_song {
            if let Some(ref art) = cand
                .thumbnail_url
                .as_ref()
                .filter(|u| !is_ordinary_video_thumbnail_url(u))
            {
                job.track.artwork_url = Some(upgrade_ytm_square_artwork_url(art));
            }
            job.artwork_status = "pending commit".into();
        } else if job
            .track
            .artwork_url
            .as_deref()
            .is_some_and(is_ordinary_video_thumbnail_url)
        {
            job.track.artwork_url = None;
            job.artwork_status = "pending catalogue artwork".into();
        }
        job.selected_candidate = Some(cand.clone());
        job.source_kind = Some(if cand.is_fallback_source {
            "user_approved_fallback_video".into()
        } else if is_atv {
            "ytm_atv".into()
        } else if is_cat_song {
            "ytm_catalogue_song".into()
        } else {
            "user_approved".into()
        });
        job.authorization_note = if authorized {
            "User confirmed download permission in Candidate Review".into()
        } else {
            String::new()
        };
        job.is_complete = false;
        job.error_message = None;
        job.verification_errors.clear();
        job.speed_text.clear();
        job.eta_text.clear();

        if authorized {
            job.stages.matching = StageStatus::Done;
            job.stages.downloading = StageStatus::Ready;
            job.stages.conversion = StageStatus::Pending;
            job.stages.tagging = StageStatus::Pending;
            job.stages.artwork = StageStatus::Pending;
            job.stages.verification = StageStatus::Pending;
            job.current_stage = "ready".into();
        } else {
            job.stages.matching = StageStatus::NeedsAuthorization;
            job.stages.downloading = StageStatus::Pending;
            job.current_stage = "awaiting authorization".into();
            job.error_message =
                Some("Confirm download permission in Candidate Review before queuing.".into());
        }

        if remember && authorized {
            self.db.save_approved_source(
                &job.track.canonical_identity(),
                &cand,
                &job.authorization_note,
            )?;
        }

        // Persist transactionally across track_jobs, persistent_queue, and sessions BEFORE waking scheduler.
        let (updated_manifest, _) = self.db.sync_job_transition(&job, None)?;
        self.emit("job-updated", &job);
        if let Some(ref m) = updated_manifest {
            self.emit("session-updated", m);
        }

        if authorized {
            self.sync_settings(&settings);
            let multi = self.is_multi_job_session(&job.session_id);
            let outcome =
                self.scheduler
                    .submit(job.job_id.clone(), job.session_id.clone(), multi, true);
            self.logs.info(
                "matcher",
                format!("Approved & queued '{}' ({outcome:?})", job.track.title),
                &cand.url,
                Some(job.job_id.clone()),
            );
        }
        Ok(())
    }

    /// Switches a failed/Needs-Review job to exact-source Audio download (`DirectSourceAudio`)
    /// using the exact original source URL retained with the job — bypassing Aeri, SpotifyLegacy,
    /// catalogue matching, preview candidates, duplicate reuse, and approved-source overrides.
    pub async fn apply_exact_source_audio_decision(
        &self,
        job_id: &str,
        settings: AppSettings,
    ) -> Result<TrackJob, String> {
        let (mut job, ses) = self
            .db
            .get_job_with_session(job_id)
            .ok_or_else(|| "Job or its original session was not found.".to_string())?;
        if job.is_complete {
            return Err("This job is already completed.".to_string());
        }

        let original_url = job
            .track
            .source_url
            .clone()
            .or_else(|| {
                job.track
                    .source_ids
                    .get("youtube")
                    .map(|vid| format!("https://www.youtube.com/watch?v={vid}"))
            })
            .or_else(|| ses.collection.source_url.clone())
            .ok_or_else(|| {
                "No original source URL is retained on this job. Use the custom URL field instead."
                    .to_string()
            })?;

        let validated = validate_direct_audio_url(&original_url)?;

        // Preserve exact original URL on track metadata and mark DirectSourceAudio persistently.
        job.track.source_url = Some(validated.exact_url.clone());
        job.track.media_mode = DownloadMode::Audio;
        job.track
            .original_metadata
            .insert("direct_source_audio".to_string(), Value::Bool(true));
        job.track.original_metadata.insert(
            "origin_source_label".to_string(),
            Value::String("Exact Original URL".to_string()),
        );
        if let Some(ref warn) = validated.warning {
            job.track.original_metadata.insert(
                "direct_source_warning".to_string(),
                Value::String(warn.clone()),
            );
        }
        job.media_mode = DownloadMode::Audio;
        job.set_direct_source_audio(&validated.origin_provider);
        job.source_kind = Some("direct_source_audio".to_string());
        job.is_fallback_source = false;
        job.media_class = None;
        job.match_decision = MatchDecision::UserApproved;
        job.user_authorized = true;
        job.authorization_note =
            "User explicitly chose Download exact original URL (no matching)".to_string();
        job.matching_basis = Some(
            "Exact original URL — Aeri, Spotify, catalogue matching, and overrides bypassed"
                .to_string(),
        );
        job.selection_note = Some("Exact original URL (no matching)".to_string());

        let cand = MatchCandidate {
            url: validated.exact_url.clone(),
            title: if job.track.title.trim().is_empty() {
                validated.fallback_title.clone()
            } else {
                job.track.title.clone()
            },
            uploader: job.track.channel_name.clone().unwrap_or_default(),
            channel: job.track.channel_name.clone().unwrap_or_default(),
            artist: (!job.track.primary_artist.trim().is_empty())
                .then_some(job.track.primary_artist.clone()),
            duration_seconds: job.track.duration_seconds,
            provider: validated.origin_provider.clone(),
            thumbnail_url: job.track.artwork_url.clone(),
            is_authorized_source: true,
            authorization_basis: "user_explicit_direct_download".to_string(),
            confidence: 1.0,
            matching_basis: job.matching_basis.clone(),
            is_fallback_source: false,
            selection_note: job.selection_note.clone(),
            warnings: validated.warning.into_iter().collect(),
            ..Default::default()
        };
        job.selected_candidate = Some(cand.clone());
        job.candidates = vec![cand];

        job.is_complete = false;
        job.error_message = None;
        job.verification_errors.clear();
        job.speed_text.clear();
        job.eta_text.clear();
        job.stages.matching = StageStatus::Done;
        job.stages.downloading = StageStatus::Ready;
        job.stages.conversion = StageStatus::Pending;
        job.stages.tagging = StageStatus::Pending;
        job.stages.artwork = StageStatus::Pending;
        job.stages.verification = StageStatus::Pending;
        job.current_stage = "ready".into();

        // Intentionally NEVER calls save_approved_source so normal matching remains unchanged for future items.
        let (updated_manifest, _) = self.db.sync_job_transition(&job, None)?;
        self.emit("job-updated", &job);
        if let Some(ref m) = updated_manifest {
            self.emit("session-updated", m);
        }

        self.sync_settings(&settings);
        let multi = self.is_multi_job_session(&job.session_id);
        let outcome = self
            .scheduler
            .submit(job.job_id.clone(), job.session_id.clone(), multi, true);
        self.logs.info(
            "download",
            format!(
                "Switched '{}' to exact original URL download ({outcome:?})",
                job.track.title
            ),
            redact_url_for_log(&validated.exact_url),
            Some(job.job_id.clone()),
        );
        Ok(job)
    }

    pub async fn retry_job(&self, job_id: &str, settings: AppSettings) -> Result<(), String> {
        let count = self
            .retry_jobs_bulk(vec![job_id.to_string()], settings)
            .await?;
        if count == 0 {
            return Err(
                "Job is already active, completed, awaiting approval, or its session was not found."
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Retry or resume multiple jobs safely through the centralized scheduler.
    /// - Deduplicates active/queued jobs so no duplicate executions occur.
    /// - Preserves approved candidates, authorization, session context, output dir, and valid `.part` files.
    /// - Never restarts completed, skipped, or unapproved (`needs_review` / `needs_authorization`) jobs.
    pub async fn retry_jobs_bulk(
        &self,
        job_ids: Vec<String>,
        settings: AppSettings,
    ) -> Result<usize, String> {
        self.sync_settings(&settings);
        let scheduled = self.scheduled_job_ids();
        let mut seen = HashSet::new();
        let mut total = 0usize;

        for id in job_ids {
            if !seen.insert(id.clone()) || scheduled.contains(&id) {
                continue;
            }
            let Some(mut job) = self.db.get_job(&id) else {
                continue;
            };
            let st = job.overall_status();
            // Do not restart completed/skipped or silently bypass approval gates.
            if job.is_complete
                || matches!(
                    st,
                    "completed" | "skipped" | "needs_review" | "needs_authorization"
                )
            {
                continue;
            }

            if let Some(ref tp) = job.temp_path {
                if !Path::new(tp).is_file() {
                    job.temp_path = None;
                }
            }

            let is_already_authorized = job.user_authorized
                || job
                    .selected_candidate
                    .as_ref()
                    .is_some_and(|c| c.is_authorized_source);

            job.is_complete = false;
            job.error_message = None;
            job.verification_errors.clear();
            job.speed_text.clear();
            job.eta_text.clear();
            if job.stages.matching == StageStatus::Failed {
                job.stages.matching = StageStatus::Pending;
                job.stages.downloading = StageStatus::Pending;
                job.current_stage = "queued".into();
            } else if is_already_authorized {
                job.stages.matching = StageStatus::Done;
                job.stages.downloading = StageStatus::Ready;
                job.current_stage = "ready".into();
            } else {
                job.stages.downloading = StageStatus::Pending;
                job.current_stage = "queued".into();
            }
            job.stages.conversion = StageStatus::Pending;
            job.stages.tagging = StageStatus::Pending;
            job.stages.artwork = StageStatus::Pending;
            job.stages.verification = StageStatus::Pending;

            let (updated_manifest, _) = self.db.sync_job_transition(&job, None)?;
            self.emit("job-updated", &job);
            if let Some(ref m) = updated_manifest {
                self.emit("session-updated", m);
            }
            let multi = self.is_multi_job_session(&job.session_id);
            if matches!(
                self.scheduler
                    .submit(job.job_id.clone(), job.session_id.clone(), multi, false),
                SubmitOutcome::Enqueued | SubmitOutcome::Prioritized
            ) {
                total += 1;
            }
        }
        Ok(total)
    }

    pub async fn retry_all_failed(&self, settings: AppSettings) -> Result<usize, String> {
        let ids: Vec<String> = self
            .db
            .list_failed_jobs(2000)
            .into_iter()
            .filter(|j| matches!(j.overall_status(), "failed" | "paused" | "cancelled"))
            .map(|j| j.job_id)
            .collect();
        self.retry_jobs_bulk(ids, settings).await
    }

    fn commit_job_transition(&self, job: &TrackJob, notify_if_settled: bool) {
        let mut persisted = job.clone();
        persisted.updated_at = utc_now_iso();
        match self.db.sync_job_transition(&persisted, None) {
            Ok((updated_manifest, transitioned_to_settled)) => {
                self.emit("job-updated", &persisted);
                let is_multi_session = self.is_multi_job_session(&persisted.session_id)
                    || updated_manifest.as_ref().is_some_and(|m| m.jobs.len() > 1);
                if notify_if_settled && !self.scheduler.is_shutting_down() {
                    let st = persisted.overall_status();
                    if st == "completed" && !is_multi_session {
                        if let Some(ev) = prepare_unique_notification(
                            &self.db,
                            format!("mv_job:{}:completed", persisted.job_id),
                            "individual",
                            "Download completed",
                            format!(
                                "{} — {}",
                                persisted.track.effective_primary_artist(),
                                persisted.track.title
                            ),
                            Some(persisted.session_id.clone()),
                            Some(persisted.provider.clone()),
                        ) {
                            self.emit("notify-event", &ev);
                        }
                    } else if st == "failed" && !is_multi_session {
                        if let Some(ev) = prepare_unique_notification(
                            &self.db,
                            format!(
                                "mv_job:{}:failed:{}",
                                persisted.job_id, persisted.retries_used
                            ),
                            "failure",
                            "Download failed",
                            format!(
                                "{} — {}",
                                persisted.track.title,
                                persisted
                                    .error_message
                                    .as_deref()
                                    .unwrap_or("Unknown error")
                            ),
                            Some(persisted.session_id.clone()),
                            Some(persisted.provider.clone()),
                        ) {
                            self.emit("notify-event", &ev);
                        }
                    } else if matches!(st, "needs_review" | "needs_authorization") {
                        if let Some(ev) = prepare_unique_notification(
                            &self.db,
                            format!("mv_job:{}:attention:{}", persisted.job_id, st),
                            "attention",
                            "Download requires attention",
                            format!(
                                "{} — {}",
                                persisted.track.title,
                                if st == "needs_authorization" {
                                    "Authorization needed to continue."
                                } else {
                                    "Please review candidate matches."
                                }
                            ),
                            Some(persisted.session_id.clone()),
                            Some(persisted.provider.clone()),
                        ) {
                            self.emit("notify-event", &ev);
                        }
                    }
                }
                if let Some(ref m) = updated_manifest {
                    self.emit("session-updated", m);
                    if notify_if_settled
                        && transitioned_to_settled
                        && !self.scheduler.is_shutting_down()
                        && !matches!(m.status.as_str(), "paused")
                    {
                        let failed_count = m
                            .jobs
                            .iter()
                            .filter(|j| j.overall_status() == "failed")
                            .count();
                        let completed_count = m
                            .jobs
                            .iter()
                            .filter(|j| matches!(j.overall_status(), "completed" | "skipped"))
                            .count();
                        let review_count = m
                            .jobs
                            .iter()
                            .filter(|j| {
                                matches!(j.overall_status(), "needs_review" | "needs_authorization")
                            })
                            .count();
                        let _ = dump_manifest_to_file(m);

                        // Single-track sessions already emitted `individual` or `failure` above;
                        // only emit collection-level notification for multi-item sessions or review holds.
                        if m.jobs.len() > 1 || review_count > 0 {
                            let is_bulk = m.collection.name.starts_with("Bulk Import")
                                || m.collection.source_provider == "bulk_import";
                            let kind = if failed_count > 0 {
                                "failure"
                            } else if is_bulk {
                                "batch"
                            } else {
                                "playlist"
                            };
                            let title = if failed_count > 0 {
                                "Collection finished with errors"
                            } else if review_count > 0 {
                                "Review required"
                            } else if is_bulk {
                                "Batch import completed"
                            } else {
                                "Playlist / release completed"
                            };
                            let body = if review_count > 0 {
                                format!(
                                    "{} — {} completed, {} awaiting review, {} failed",
                                    m.collection.name, completed_count, review_count, failed_count
                                )
                            } else {
                                format!(
                                    "{} — {} completed, {} failed",
                                    m.collection.name, completed_count, failed_count
                                )
                            };
                            if let Some(ev) = prepare_unique_notification(
                                &self.db,
                                format!(
                                    "mv_session:{}:{}:{}:{}",
                                    m.session_id, m.status, completed_count, failed_count
                                ),
                                kind,
                                title,
                                body,
                                Some(m.session_id.clone()),
                                Some(m.collection.source_provider.clone()),
                            ) {
                                self.emit("notify-event", &ev);
                            }
                        }

                        if self.current_settings().auto_open_output_on_complete
                            && m.status == "completed"
                        {
                            let _ = crate::paths::open_containing_folder(Path::new(&m.output_dir));
                        }
                    }
                } else if let Some(summary) =
                    self.db.get_session_status_summary(&persisted.session_id)
                {
                    self.emit("session-summary-updated", &summary);
                    if notify_if_settled
                        && transitioned_to_settled
                        && !self.scheduler.is_shutting_down()
                        && summary.status != "paused"
                    {
                        let kind = if summary.failed_jobs > 0 {
                            "failure"
                        } else if summary.collection_name.starts_with("Bulk Import")
                            || summary.source_provider == "bulk_import"
                        {
                            "batch"
                        } else {
                            "playlist"
                        };
                        let title = if summary.failed_jobs > 0 {
                            "Collection finished with errors"
                        } else if summary.review_jobs > 0 {
                            "Review required"
                        } else {
                            "Playlist / release completed"
                        };
                        let body = format!(
                            "{} — {} completed, {} failed",
                            summary.collection_name, summary.completed_jobs, summary.failed_jobs
                        );
                        if let Some(ev) = prepare_unique_notification(
                            &self.db,
                            format!(
                                "mv_session:{}:{}:{}:{}",
                                summary.session_id,
                                summary.status,
                                summary.completed_jobs,
                                summary.failed_jobs
                            ),
                            kind,
                            title,
                            body,
                            Some(summary.session_id.clone()),
                            Some(summary.source_provider.clone()),
                        ) {
                            self.emit("notify-event", &ev);
                        }
                        if self.current_settings().auto_open_output_on_complete
                            && summary.status == "completed"
                        {
                            let _ = crate::paths::open_containing_folder(Path::new(
                                &summary.output_dir,
                            ));
                        }
                    }
                }
            }
            Err(err) => {
                self.logs.error(
                    "system",
                    format!("Failed persisting state transition for job {}", job.job_id),
                    err,
                    Some(job.job_id.clone()),
                );
                self.emit("job-updated", &persisted);
            }
        }
    }

    fn emit_job(&self, job: &TrackJob) {
        let is_settled = job.is_complete
            || matches!(
                job.overall_status(),
                "completed"
                    | "skipped"
                    | "failed"
                    | "cancelled"
                    | "needs_review"
                    | "needs_authorization"
            );
        self.commit_job_transition(job, is_settled);
    }
}

struct PipelineJobRunner {
    service: PipelineService,
}

#[async_trait]
impl JobRunner for PipelineJobRunner {
    async fn execute(&self, job_id: String, control: watch::Receiver<ControlSignal>) {
        if job_id.starts_with("sjob_") {
            let runner = self
                .service
                .social_runner
                .read()
                .ok()
                .and_then(|g| g.clone());
            if let Some(sr) = runner {
                sr.execute(job_id, control).await;
            }
            return;
        }
        self.service.run_scheduled_job(job_id, control).await;
    }

    async fn on_panic(&self, job_id: String, error_message: String) {
        if job_id.starts_with("sjob_") {
            let runner = self
                .service
                .social_runner
                .read()
                .ok()
                .and_then(|g| g.clone());
            if let Some(sr) = runner {
                sr.on_panic(job_id, error_message).await;
            }
            return;
        }
        self.service.handle_job_panic(job_id, error_message);
    }
}

fn check_control(control: &watch::Receiver<ControlSignal>) -> Result<(), String> {
    match control.borrow().clone() {
        ControlSignal::Paused => Err("__PAUSED__".to_string()),
        ControlSignal::Cancelled => Err("__CANCELLED__".to_string()),
        ControlSignal::Running => Ok(()),
    }
}

fn mark_control_exit(
    mut job: TrackJob,
    control: &watch::Receiver<ControlSignal>,
    svc: &PipelineService,
) -> TrackJob {
    match control.borrow().clone() {
        ControlSignal::Paused => {
            job.stages.downloading = StageStatus::Paused;
            job.current_stage = "paused".into();
            job.error_message = Some("Paused — partial file preserved for resume.".into());
        }
        _ => {
            job.stages.downloading = StageStatus::Cancelled;
            job.current_stage = "cancelled".into();
            job.error_message = Some("Cancelled by user.".into());
        }
    }
    job.speed_text.clear();
    job.eta_text.clear();
    svc.emit_job(&job);
    job
}

fn describe_origin_label(provider: &str, resource_type: &ResourceType) -> &'static str {
    match (provider.to_ascii_lowercase().as_str(), resource_type) {
        ("spotify", ResourceType::Playlist) => "Spotify playlist",
        ("spotify", ResourceType::Album) => "Spotify album",
        ("spotify", ResourceType::Track) => "Spotify track",
        ("spotify", _) => "Spotify",
        (
            "youtube" | "youtube_music",
            ResourceType::Channel
            | ResourceType::ChannelReleases
            | ResourceType::ChannelPlaylists
            | ResourceType::ChannelVideos
            | ResourceType::ChannelShorts
            | ResourceType::ChannelStreams,
        ) => "YouTube channel",
        ("youtube" | "youtube_music", ResourceType::Playlist | ResourceType::Album) => {
            "YouTube playlist"
        }
        ("youtube_music", ResourceType::Track) => "YouTube Music song",
        ("youtube", ResourceType::Track) => "YouTube video",
        ("search", _) => "Search query",
        _ => "Direct URL",
    }
}

fn effective_bitrate(s: &AppSettings) -> u32 {
    if s.quality_mode == QualityMode::CustomBitrate {
        s.custom_bitrate_kbps
    } else {
        s.bitrate_kbps
    }
}

/// Extract structured performer credits from yt-dlp metadata fields without
/// substituting `uploader` or `channel` for actual artist identity.
fn extract_ytdlp_artist_credits(info: &Value) -> Vec<ArtistCredit> {
    let mut credits: Vec<ArtistCredit> = Vec::new();
    if let Some(arr) = info.get("artists").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.as_str() {
                let cleaned = clean_topic_author(name);
                if !cleaned.is_empty() {
                    credits.push(ArtistCredit {
                        name: cleaned,
                        id: None,
                    });
                }
            }
        }
    }
    for key in ["artist", "creator", "album_artist"] {
        if let Some(raw) = info.get(key).and_then(|v| v.as_str()) {
            // Split only on ", " so duo/band names like "Simon & Garfunkel" stay intact.
            for part in raw.split(", ") {
                let cleaned = clean_topic_author(part);
                if !cleaned.is_empty() {
                    credits.push(ArtistCredit {
                        name: cleaned,
                        id: None,
                    });
                }
            }
        }
    }
    merge_artist_credits(&credits, &[])
}

fn extract_entry_video_id(entry: &Value) -> Option<String> {
    if let Some(id) = entry.get("id").and_then(|v| v.as_str()) {
        if is_valid_video_id(id) {
            return Some(id.to_string());
        }
    }
    for key in ["url", "webpage_url", "original_url"] {
        if let Some(u) = entry.get(key).and_then(|v| v.as_str()) {
            if let Some(id) = extract_video_id_from_url(u) {
                return Some(id);
            }
        }
    }
    None
}

fn extract_playlists_from_ytdlp_info(info: &Value) -> Vec<DiscoveredPlaylist> {
    let Some(entries) = info.get("entries").and_then(|e| e.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for e in entries {
        if !e.is_object() {
            continue;
        }
        let mut pid = None;
        for key in ["webpage_url", "original_url", "url"] {
            if let Some(u) = e.get(key).and_then(|v| v.as_str()) {
                if let Some(found) = extract_playlist_id_from_url(u) {
                    pid = Some(found);
                    break;
                }
            }
        }
        if pid.is_none() {
            let ie = e
                .get("ie_key")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let tp = e
                .get("_type")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            if ie.contains("youtubetab") || tp.contains("playlist") {
                pid = e.get("id").and_then(|v| v.as_str()).map(str::to_string);
            }
        }
        if let Some(id) = pid {
            if seen.insert(id.clone()) {
                let title = e
                    .get("title")
                    .and_then(|v| v.as_str())
                    .map(|s| s.replace("Album - ", "").trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Release {id}"));
                let artwork = extract_best_release_artwork(e);
                out.push(DiscoveredPlaylist {
                    url: as_youtube_playlist_url(&id),
                    music_url: as_music_playlist_url(&id),
                    playlist_id: id,
                    title,
                    uploader: e
                        .get("uploader")
                        .and_then(|v| v.as_str())
                        .map(clean_topic_author),
                    artwork_url: artwork,
                    track_count: e
                        .get("playlist_count")
                        .and_then(|v| v.as_u64())
                        .map(|n| n as u32),
                    selected: true,
                });
            }
        }
    }
    out
}
