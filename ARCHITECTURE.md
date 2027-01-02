# Architecture Overview — Intense Media Downloader

Intense Media Downloader uses a Rust backend under Tauri 2 with a thin Svelte 5 + TypeScript frontend:

```text
Svelte 5 + TypeScript (src/)
   │  Typed invoke() commands & event listeners
   │  (activity-updated, job-updated, session-updated, direct-job-updated, universal-job-updated, social-job-updated, deps-updated, updater-status, notify-event, log-event)
   ├── lib/tutorials.ts   Complete 9-page sidebar-ordered tour & strict top-to-bottom per-page tutorial definitions
   ├── lib/windowTitle.ts Pure activity counting & authoritative unified window-title formatter
   └── components/        WelcomeTutorialModal, TutorialOverlay, CandidateReviewModal, ClipboardConsentModal, ConfirmDialog, TrackEditorModal, UpdaterPanel
   ▼
Tauri 2 Core & AppState (src-tauri/src/lib.rs)
   ├── activity.rs        Unified ActivityJob projection & dispatch layer across Music & Video, Social, Universal, Direct, M3U8 & Conversions (no duplicate queue/DB table)
   ├── scheduler.rs       Single centralized Tokio job scheduler (Notify wakeup, bounded global & per-session limits, dedup, RAII cleanup)
   ├── pipeline.rs        Staged collection preparation + job execution + approval/retry/pause/cancel orchestration
   ├── db.rs              SQLite WAL, schema v1–v8 (`tutorial_state`, `bulk_import_items.route`), transactional sync_job_transition, authoritative queue recovery
   ├── clipboard.rs       Native OS clipboard read/write (Win32 CF_UNICODETEXT) with backend-enforced consent gate
   ├── url_parser.rs      Spotify / YouTube / Music / Channel / Tab classification & host rewriting
   ├── spotify.rs         Zero-credential oEmbed + embed JSON + OG + local JSON/CSV/M3U recovery
   ├── ytm_scraper.rs     Public InnerTube WEB_REMIX (dynamic context/GL, English Songs search, next, browse) + Android VR album_queue + HTML fallback
   ├── ytm_aeri_resolver.rs Direct YouTube Audio (`DirectYouTubeAeri`): independent Aeri-style song discovery (first-5 Songs same_song selection, narrow 5s canonical Original Mix rule, single alternate query, Android VR OLAK* swap safeguards)
   ├── enrichers.rs       Rate-limited MusicBrainz WS/2 (1 req/s), Cover Art Archive, iTunes Search API
   ├── matcher.rs         Restored original Spotify-to-YTM matcher (`SpotifyLegacyMatcher`, `build_spotify_ytm_query`) + supplemental display scorer (`CandidateMatcher`)
   ├── ytdlp.rs           MediaExtractor trait + standalone yt-dlp.exe engine (OS argv, kill_on_drop)
   ├── ffmpeg.rs          FFmpeg/FFprobe stream probe, 6-format conversion, honest quality report, first-frame decode
   ├── artwork.rs         Strict Audio-mode artwork eligibility, square 1:1 validation, atomic disk cache (no thumbnail .sha256 sidecars)
   ├── folder_icon.rs     Multi-size ICO (16–256), atomic writes, ICO validity reuse (no .imd_icon.sha256 sidecar), desktop.ini preservation, SHChangeNotify
   ├── tagger.rs          lofty 6-format tag & square front-cover writer + read-back verification
   ├── naming.rs          Windows-safe templates, Topic/Release cleanup, Artist/Release & Artist/Album hierarchy
   ├── direct_dl.rs       Streamed HTTP direct downloader (redirects, Range resume) + FFmpeg HLS .m3u8 engine
   ├── notifications.rs   Native non-blocking rodio background audio worker + 4 built-in WAV chimes + custom sound import
   ├── device_connect/    IMD-DC-v1 local Wi-Fi pairing (Argon2id PIN, X25519/Ed25519, SAS, ChaCha20-Poly1305) & queue transfers
   ├── updater.rs         9-state signed GitHub Releases app updater (independent from dependency updates)
   ├── library.rs         Recursive scan, duplicate detection, confirmation-gated edits
   ├── cookies.rs         Netscape/JSON sanitizer (stripping Spotify domains), DPAPI encryption, enabled/priority multi-profile automatic fallback, strict domain scoping & zero raw value logging
   ├── deps.rs            yt-dlp/Deno/FFmpeg/FFprobe discovery, conditional HTTP cache, SHA-256 staging & rollback
   ├── settings.rs        Validated atomic JSON settings (clipboard consent enforced, image quality default 100, raised safe discovery caps, per-device resource profile)
   ├── resource_profile.rs Per-device Resource Profiles (`battery_saver`, `balanced`, `performance`, `max_throughput`, `custom`) with hard safety ceilings & hardware detection
   ├── art_gallery.rs     Clean-room Pixiv single-work multi-page & paginated artist gallery resolver (encrypted cookie sessions only; no cookies to `i.pximg.net`)
   ├── social/            Public-first Instagram, Threads, Facebook, X (All Posts & Reposts / Media Tab Only / Single Post, cursor pagination, avatar exclusion, cookie fallback) & adaptive generic media-page adapters
   └── logging.rs         tracing + rotating file + SQLite ActivityBus + secret redaction (including Meta cookies & signed URL tokens)
```

## Centralized Job Scheduler & Lifecycle

All media jobs (initial queues, playlist tracks, channel releases, user-approved candidates, retries, and resumed jobs) flow through a single `JobScheduler` instance — there are no per-session mutexes or competing `run_session` runners:

1. **Bounded concurrency:** Enforces both `concurrency` (global) and `playlist_concurrency` (per multi-job session) so one playlist cannot starve another session.
2. **Job-level deduplication:** `queued_set` and `running` maps prevent the same `job_id` from ever being queued or executed twice simultaneously.
3. **Instant approval wakeup:** Approving a candidate validates the URL and authorization state, persists the decision transactionally to `track_jobs`, `persistent_queue`, and `sessions`, marks the job `ready`, and calls `scheduler.submit(..., prioritize: true)` to wake the dispatcher immediately via `tokio::sync::Notify`.
4. **RAII permit & panic cleanup:** An `ActiveJobGuard` removes the active registration, decrements session counters, and wakes the dispatcher even if a job fails or panics.
5. **Graceful shutdown:** `CloseRequested` pauses active direct downloads and calls `pipeline.shutdown()`, which stops new dispatches, signals `Paused` to active workers, persists drained queued jobs as `paused`, and waits briefly for child processes to terminate.

## Job States

Every `TrackJob` maps deterministically via `TrackJob::overall_status()` (mirrored in `src/lib/format.ts`):

`pending` → (`needs_review` | `needs_authorization`) → `ready` → `running` → (`completed` | `skipped` | `paused` | `failed` | `cancelled`)

A job waiting for user review or authorization is never stored as an ordinary `pending` download.

## Persistent Queue Consistency & Recovery

- `save_session_with_queue` inserts `sessions`, `track_jobs`, and ordered `persistent_queue` rows in a single SQLite transaction.
- `sync_job_transition` updates `track_jobs`, updates or prunes `persistent_queue`, replaces only the single matching job inside `sessions.manifest_json` (preventing stale sibling overwrites), and recomputes `sessions.status` inside one transaction.
- On startup, `reconcile_interrupted_jobs` converts orphaned `running` jobs to `paused` (retaining `temp_path` only if the partial file exists on disk), prunes stale/terminal queue entries, and aligns `persistent_queue` with `track_jobs`.
- `load_incomplete_queue_jobs` reads authoritative `track_jobs` rows (never stale `persistent_queue.job_json`) and returns only `pending`, `ready`, `paused`, and `running` jobs — never `needs_review`, `needs_authorization`, `completed`, `skipped`, `failed`, or `cancelled`.

## Native Clipboard & Permissions

- WebView `navigator.clipboard.readText()` is not used anywhere in the frontend, eliminating WebView2 origin prompts (`http://tauri.localhost wants to see text and images...`).
- Explicit **Paste** actions call the narrowly scoped native Rust command `read_clipboard_text_explicit` (Win32 `CF_UNICODETEXT`, 64 KB cap, no history, no logging).
- Optional clipboard monitoring defaults to **OFF** and requires both `clipboard_consent_granted` and `clipboard_watch_enabled` — enforced inside the Rust backend command `read_clipboard_url_if_enabled` before reading the OS clipboard. Only a single validated supported URL is returned.
- `src-tauri/capabilities/default.json` grants no broad clipboard plugin permissions.

## Staged Collection Pipeline

1. Resolve metadata (channel + avatar, releases/playlists, track lists).
2. Retrieve three independent artwork levels (channel avatar, release/playlist cover, per-track square cover).
3. Prepare output folders.
4. Generate/reuse multi-size Windows `.ico` and `desktop.ini` (atomic writes, preserving unrelated INI keys).
5. Validate output structure.
6. Persist ordered queue transactionally via `save_session_with_queue`.
7. Submit ordered jobs to `JobScheduler`.

## Key Design Guarantees

- **Zero Python runtime:** Standalone `yt-dlp.exe`, `deno.exe`, `ffmpeg.exe`, and `ffprobe.exe` run via OS argument arrays (`CREATE_NO_WINDOW`, `kill_on_drop(true)`).
- **Native YouTube Music collections & separated Audio resolution strategies (v4.4.0 / Direct Download in v6.0.0):** Every `TrackJob` persists an immutable `origin_provider` and `resolution_strategy` (`AudioResolutionStrategy`: `DirectYouTubeAeri`, `SpotifyLegacy`, `DirectUrl`, `DirectSourceAudio`, or `VideoPipeline`) determined strictly at job creation — never inferred later from mutable download URLs and preserved across queue transitions, retries, restarts, and review approvals. Direct YouTube / YouTube Music Audio routes through native YouTube Music collections (`navigation/resolve_url`, paginated artist pages, native album pages with safeguarded Android VR `album_queue` song replacement, and multi-page playlists, queuing `aeri_native_*` tracks directly without rematching), while standalone videos use `resolve_direct_youtube_aeri()` (`ytm_aeri_resolver.rs` English Songs-filter discovery with order-independent artist matching, no `primary_guest_only`, narrow 5s canonical `Original Mix` equivalence, and **zero original-video fallback** regardless of `allow_youtube_video_fallback`). Explicit **Direct Download** (`queue_direct_audio`) assigns `AudioResolutionStrategy::DirectSourceAudio` while preserving the honest `origin_provider`, runs bounded metadata-only inspection (`inspect_url(exact_url, false)`) strictly to retrieve the source title, best valid thumbnail, duration, and optional uploader/artist (falling back safely on failure/timeout), persists metadata before submitting to the scheduler, keeps the submitted URL verbatim (never replaced by `webpage_url`/`original_url`/`canonical_url`), bypasses enrichers, duplicate skipping, saved approved-source overrides, Aeri, and Spotify matching, uses title-only sanitized filenames, embeds and displays the source thumbnail preserving aspect ratio (explicit exception for `DirectSourceAudio` while strict catalogue Audio rules stay unchanged), passes `--no-playlist` and `-f bestaudio/best` straight to `yt-dlp`, rejects Spotify URLs/URIs/playlists/channels/search text/local paths honestly, and verifies converted output duration via FFprobe (`verify_duration_preserved`). Spotify routes exclusively to `resolve_spotify_to_ytm()` using the restored original `3bd8d3c` `SpotifyLegacyMatcher` with honest `OfficialArtTrack` vs `YtmCatalogueSong` classification — never entering Aeri's resolver. Local batch conversion now lives in its own dedicated **Converter** tab (`ConverterView.svelte`) sharing the existing `UniversalService` backend queue.
- **Non-destructive cleanup:** Removing queue, history, or failure entries only deletes SQLite records — never media files on disk.
- **Unified Activity Projection (v4.1.0):** `activity.rs` maps every `TrackJob`, `SocialDownloadJob`, `UniversalJob`, and `DirectDownloadJob` into a single normalized `ActivityJob` model with namespaced composite IDs (`music_video:*`, `social:*`, `universal:*`, `direct:*`, `m3u8:*`, `conversion:*`). Actions (pause, resume, cancel, retry, remove, delete file) delegate directly to the owning specialized engine.
- **Universal Bulk Import (v4.1.0):** `bulk_import.rs` extracts all valid HTTP/HTTPS URLs and Spotify URIs locally without executing scripts, classifying routes into `music_video`, `social`, `m3u8`, `universal`, and `universal_inspect`.
- **Silent Optional Engine Inspection (v4.1.0):** On Windows, LibreOffice installation detection inspects `bootstrap.ini` / `version.ini` without spawning `soffice.exe` and caches results in `AppState`; headless conversions invoke sibling `soffice.com` with `CREATE_NO_WINDOW`, `stdin(Stdio::null())`, and isolated temp profiles.
- **Social Media Downloader & X Enumeration (v4.0.1 / v7.0.2):** Shares the single centralized `JobScheduler` via `sjob_*` IDs routed inside `PipelineJobRunner`. Stores preview cache (metadata only), job records, cursor checkpoints keyed by opaque `profile_id` (no raw cookies or expiring signed CDN URLs), and combined output batches in SQLite (`social_preview_cache`, `social_jobs`, `social_batches`, `social_discovery_cursors`). `XMediaAdapter` routes X profile roots, `/media` tabs, and `/status/<id>` links away from generic HTML scraping, parses modern `x-web` HTML (`importmap`, `entry-client`/`startup` bundles, inline public bearer, SSR `data-graphql-request-stream`) with fallback to legacy `responsive-web/client-web` bundles, enumerates `UserOriginalsTimeline` / `UserRepostsTimeline` / optional `UserRepliesTimeline` / `UserPhotoTimeline` tabs with encoded resume cursors and sanitized stage diagnostics, filters avatars/banners/UI chrome, supports repost/quote/reply controls and `All / Images / Videos / GIFs` filters, respects `Retry-After` / `x-rate-limit-reset`, and keeps discovered public client metadata strictly in memory (zero hardcoded tokens or query IDs). `SocialView.svelte` adds a full-size Lightbox Preview Modal, editable max-items cap, and collapsible safe diagnostics. `CookieManager` stores DPAPI-encrypted profiles with `enabled`, `priority`, `last_used_at`, `last_working_at`, and `last_error`; compatible enabled profiles are tried in deterministic priority order and rotated only on confirmed expired/rejected sessions (never on HTTP 429, challenges, MFA, network errors, or generic HTTP 403s). X sign-in opens the user's default system browser via `XSignInModal.svelte` rather than an embedded blank WebView2 popup.
- **Whole-App Footer Telemetry & Custom Controls (v7.0.1):** `telemetry.rs` tracks per-PID CPU counters across the process tree (surviving child process exits), working set + private bytes via `PROCESS_MEMORY_COUNTERS_EX`, and `AppTransferMeter` aggregate RX/TX bytes with `begin_transfer()` RAII guards wired across `pipeline`, `direct_dl`, `universal_service`, `social/service`, `deps`, and `updater`. All dropdown menus standardize on portal-positioned `CustomSelect.svelte` with full ARIA and `forced-colors` support.
- **Liquid Glass Theme, Multi-Platform Android Editions, Resource Profiles & Store MSIX Capture (v7.1.0):** All three editions (`src/`, `Android/Uncensored/`, and `Android/PlayStore/`) support **System**, **Light**, **Dark**, and translucent **Liquid Glass** themes, per-device Resource Profiles (`battery_saver` / `balanced` / `performance` / `max_throughput` / `custom`), default lossy image quality **100** (never re-encoding originals; lossless formats disable/ignore the slider), multi-select social media-type filters with `48dp` Android touch targets, and public-first `SocialMediaExtractor`. Windows adds live **Unsaved changes / Saving… / Saved** settings indicators (`settingsDirty.ts`), Universal MP4/media + Pixiv art gallery extraction with rich filter/sort (`universalFilter.ts`), dynamic idle/minimized polling backoff, and `scan-secrets` CI release preflight. Only `Android/Uncensored/` includes `GitHubAppUpdater` (fail-closed CI signing via `ANDROID_KEYSTORE_*`). Both Android projects remain strictly separate (`com.intensesoftwares.intensemediadownloader.uncensored` vs `com.intensesoftwares.intensemediadownloader`, both at `versionCode 70100` for `7.1.0`). Windows also ships a `microsoft-store` Cargo feature + `src-tauri/tauri.microsoftstore.conf.json` MSIX-Capture NSIS build alongside the standard NSIS installer.
