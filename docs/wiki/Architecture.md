# Architecture

Intense Media Downloader is built with a **Rust + Tauri v2** backend (`src-tauri/src/`) and a thin **Svelte 5 + TypeScript** frontend (`src/`).

## High-Level Layers

```text
Svelte 5 + TypeScript (src/)
  ├── App.svelte                  Shell, sidebar (10 pages, dedicated Converter tab, no History item), events, modals
  ├── views/                      MusicVideoView, BulkImportView, SocialView, UniversalView,
  │                               ConverterView, M3u8View, DownloadsView (Active/Completed/All),
  │                               FailedView, LibraryView, SettingsView
  ├── components/                 TutorialOverlay, WelcomeTutorialModal, CandidateReviewModal,
  │                               ClipboardConsentModal, ConversionOptionsPanel, ConfirmDialog,
  │                               TrackEditorModal, UpdaterPanel
  └── lib/                        types.ts, format.ts, windowTitle.ts, tutorials.ts
          │
          │  Typed invoke() commands & event streams:
          │  activity-updated, job-updated, session-updated, direct-job-updated,
          │  universal-job-updated, social-job-updated, deps-updated, updater-status,
          │  notify-event, log-event
          ▼
Rust / Tauri v2 Backend (src-tauri/src/)
  ├── lib.rs                      AppState, startup cleanup, migration & command registration
  ├── activity.rs                 Unified ActivityJob projection & dispatch (zero duplicate DB table)
  ├── scheduler.rs                Centralized Tokio JobScheduler (Notify wakeup, bounds, dedup, RAII)
  ├── pipeline.rs                 Music & Video resolution, transactional artwork commit, job execution
  ├── db.rs                       SQLite WAL repository, migrations v1–v8, transactional transitions
  ├── url_parser.rs               Spotify / YouTube / Music / Channel tab classification & rewriting
  ├── spotify.rs                  Zero-credential oEmbed + embed JSON + OG + CSV/JSON/M3U parsing
  ├── ytm_scraper.rs              Dynamic InnerTube WEB_REMIX client (24h cached version/visitorData/GL,
  │                               navigation/resolve_url, native artist pages + paginated release grids,
  │                               native album/playlist continuation parsing, English Songs filter, Android VR album_queue)
  ├── ytm_aeri_resolver.rs        Direct YouTube Audio (`DirectYouTubeAeri`): native provenance passthrough,
  │                               order-independent Aeri `same_song` matching (no `primary_guest_only`, zero original-video fallback),
  │                               narrow 5s canonical Original Mix rule, single alternate query, Android VR OLAK* album song-swap safeguards
  ├── matcher.rs                  Restored original Spotify-to-YTM matcher (`SpotifyLegacyMatcher`, `build_spotify_ytm_query`) + supplemental Score display (`CandidateMatcher`)
  ├── enrichers.rs                MusicBrainz WS/2 (1 req/s), Cover Art Archive, iTunes Search
  ├── artwork.rs                  Strict Audio artwork eligibility, square validation, atomic cache
  ├── folder_icon.rs              Multi-size ICO (16–256), desktop.ini preservation, legacy .sha256 cleanup
  ├── tagger.rs                   lofty 6-format metadata & square cover writer + read-back check
  ├── naming.rs                   Windows-safe templates & Topic/Release cleanup
  ├── ytdlp.rs                    Standalone yt-dlp CLI wrapper (OS argv, CREATE_NO_WINDOW, kill_on_drop)
  ├── ffmpeg.rs                   FFmpeg/FFprobe probing, conversions, video-only first-frame decode
  ├── direct_dl.rs                HTTP Range direct downloader & FFmpeg HLS .m3u8 engine
  ├── bulk_import.rs              In-memory Telegram ZIP/HTML/JSON & paragraph URL extractor/router
  ├── universal_resolver.rs       SSRF-guarded URL inspection, magic-byte sniffing, DOM resource extraction
  ├── universal_service.rs        Shared Universal download & local conversion queue
  ├── converter/                  registry.rs, image_conv.rs, media_conv.rs, doc_conv.rs, archive_conv.rs
  ├── social/                     url.rs, oembed.rs, html_parser.rs, providers.rs, combine.rs, service.rs
  ├── library.rs                  Local audio scanning, duplicate hashing index, confirmation-gated edits
  ├── deps.rs                     Core tool discovery, SHA-256 staging, version probe & rollback
  ├── updater.rs                  9-state Ed25519-signed GitHub Releases app updater
  ├── clipboard.rs                Native Win32 CF_UNICODETEXT with backend-enforced consent gate
  ├── cookies.rs                  DPAPI encryption, Spotify domain stripping, zero raw secret logging
  ├── notifications.rs            Synthesized WAV chimes, bounded custom sound loader & persistent dedup
  ├── settings.rs                 Validated atomic settings.json store
  └── logging.rs                  tracing + rotating redacted logs + SQLite ActivityBus
```

## Centralized Scheduler

All media jobs (Music & Video, playlists, channel releases, approved reviews, retries, resumed items, and Social Media `sjob_*` jobs) flow through a single `JobScheduler`:

- Enforces both global `concurrency` and per-session `playlist_concurrency`.
- Prevents double execution using `queued_set` and `running` maps.
- Wakes immediately on approval or setting updates via `tokio::sync::Notify`.
- Releases permits via an RAII `ActiveJobGuard` even on panic or error.
- Reconciles orphaned `running` jobs to `paused` on startup and drains gracefully on `CloseRequested`.

## Unified Activity Model

`activity.rs` projects live and historical records from every owning table into a single `ActivityJob` representation using namespaced composite IDs (`music_video:*`, `social:*`, `universal:*`, `direct:*`, `m3u8:*`, `conversion:*`). Actions delegate straight back to each subsystem's backend handler — **no duplicate database table** is maintained.

Status mapping distinguishes active pipeline stages (`pending`, `resolving`, `awaiting_review`, `awaiting_authorization`, `ready`, `running`, `downloading`, `converting`, `verifying`, `paused`) from terminal states (`completed`, `skipped`, `failed`, `cancelled`).

## Transactional Audio Artwork Pipeline

1. Discover metadata & match candidate (`ytm_scraper.rs`, `ytm_aeri_resolver.rs`, `matcher.rs`).
2. Hold unconfirmed or variant-mismatched candidates in `needs_review` without committing artwork.
3. Reject ordinary video thumbnails (`i.ytimg.com`, `img.youtube.com`, `fcrop64`, non-square `=wW-hH` URLs).
4. Stage eligible square artwork to temp file inside work directory, validate dimensions (`width / height <= 1.12`), build `.ico`, and commit via `commit_folder_icon_if_absent()`.
5. Mark artwork status clearly (`committed ...` or `unavailable`); never fail an audio download because artwork is missing.

## Related Pages

- [Database and Migrations](Database-and-Migrations)
- [Downloads and Failed](Downloads-and-Failed)
- [Development and Building](Development-and-Building)
