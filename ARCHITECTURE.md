# Architecture Overview — Intense Media Downloader

Intense Media Downloader follows a strict Rust-backend / thin-UI split under Tauri 2:

```text
Svelte 5 + TypeScript (src/)
   │  Typed invoke() commands & event listeners
   │  (job-updated, session-updated, direct-job-updated, deps-updated, updater-status, notify-event, log-event)
   ▼
Tauri 2 Core & AppState (src-tauri/src/lib.rs)
   ├── url_parser.rs      Unified Spotify / YouTube / Music / Channel / Tab classification & host rewriting
   ├── spotify.rs         Zero-credential oEmbed + embed __NEXT_DATA__ + OG + local JSON/CSV/M3U recovery
   ├── ytm_scraper.rs     Public InnerTube WEB_REMIX (search Songs/ATV, next track info, browse playlist) + HTML fallback
   ├── enrichers.rs       Rate-limited MusicBrainz WS/2 (1 req/s), Cover Art Archive, iTunes Search API
   ├── matcher.rs         Multi-signal scoring prioritizing official MUSIC_VIDEO_TYPE_ATV Art Tracks over OMV/UGC videos
   ├── ytdlp.rs           MediaExtractor trait + standalone yt-dlp.exe process engine (no shell interpolation)
   ├── ffmpeg.rs          FFmpeg/FFprobe stream probe, 6-format conversion, honest quality report, first-frame decode
   ├── artwork.rs         Image validation, mandatory 1:1 square center-crop (never stretches/upscales), SHA-256 atomic cache
   ├── folder_icon.rs     Multi-size ICO (16–256), atomic writes, SHA-256 reuse, desktop.ini key preservation, SHChangeNotify
   ├── tagger.rs          lofty 6-format tag & square front-cover writer + dimension read-back verification
   ├── naming.rs          Windows-safe templates, Topic/Release cleanup, Artist/Release & Artist/Album hierarchy
   ├── direct_dl.rs       Streamed HTTP direct downloader (redirects, Range resume) + FFmpeg HLS .m3u8 engine
   ├── notifications.rs   Built-in synthesized WAV chimes + custom sound loader (non-blocking)
   ├── updater.rs         9-state signed GitHub Releases updater via tauri-plugin-updater + tauri-plugin-process
   ├── library.rs         Recursive scan, SHA-256 prefix & metadata duplicate detection, confirmation-gated edits
   ├── cookies.rs         Netscape/JSON sanitizer stripping Spotify domains; zero raw value logging
   ├── deps.rs            yt-dlp/Deno/FFmpeg/FFprobe discovery, conditional HTTP cache, SHA-256 staging & rollback
   ├── pipeline.rs        7-stage async Tokio orchestration (icons before downloads!), queue/history/failed management
   ├── db.rs              SQLite WAL + versioned schema migrations (v1/v2/v3) + non-destructive legacy migration
   ├── settings.rs        Validated atomic JSON settings (13 sections)
   └── logging.rs         tracing + rotating file + SQLite ActivityBus + secret redaction
```

## Staged Collection Pipeline

1. **Resolve metadata** — Canonical channel (name + avatar), release/playlist collections, and track lists.
2. **Retrieve artwork** — Three independent sources: channel avatar, release/playlist cover, and per-track square album art.
3. **Prepare directories** — Create `Downloads/Artist/Release/`, `Downloads/Artist/Album/`, or `Downloads/Playlist/`.
4. **Generate icons** — Multi-size ICO + `desktop.ini` (atomic writes, preserving unrelated INI keys, reusing unchanged valid icons).
5. **Validate output structure** — Confirm directories exist and record icon status.
6. **Queue downloads** — Persist ordered `TrackJob` rows into SQLite `persistent_queue`.
7. **Start downloads** — Only after Stages 1–6 finish do media downloads begin.

## Key Design Guarantees

- **Zero Python Dependency:** Official standalone `yt-dlp.exe`, `deno.exe`, `ffmpeg.exe`, and `ffprobe.exe` run via OS argument arrays (`CREATE_NO_WINDOW`).
- **Official YouTube Music Catalogue First:** Audio Mode inspects `musicVideoType` via InnerTube `next` and upgrades OMV/UGC entries inside playlists/releases to `MUSIC_VIDEO_TYPE_ATV` Art Tracks via Songs search. Ordinary videos are never silently substituted as default.
- **No Credentials / No Circumvention:** Zero Spotify API keys, OAuth, DRM bypasses, paywall bypasses, or bot-challenge evasion.
- **Non-Destructive Cleanup:** Removing queue, history, or failure entries only deletes SQLite records — never media files on disk.
