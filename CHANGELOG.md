# Changelog

All notable changes to **Intense Media Downloader** are documented here.

## [2.0.0] — Production-Readiness Revision

### Fixed
- **YouTube Music official Art Track (ATV) selection:** Fixed YouTube Music playlist HTML parsing (`initialData.push('/browse')` + InnerTube `browse`/`next`/`search` with the official Songs filter) so tracks inside releases and playlists (such as `OLAK5uy_...` albums) resolve to genuine label-distributed `MUSIC_VIDEO_TYPE_ATV` Art Tracks instead of embedded official music videos or third-party uploads. Ordinary video uploads are never silently substituted as the default; they appear only as an explicit fallback decision.
- **Early staged folder icon pipeline:** Channel avatar icons and individual release/playlist folder icons are now resolved, generated atomically (multi-resolution `16–256px` `.ico` with `desktop.ini` preservation and SHA-256 reuse), and validated **before** media downloads begin.
- **Square 1:1 album artwork:** All audio downloads enforce square artwork (prioritizing Spotify / YouTube Music `yt3.googleusercontent.com` square covers upgraded to `1200x1200`, Cover Art Archive, and iTunes, with 16:9 center-cropping only as a last resort). Never stretches or upscales. Verified on tag read-back.
- **Branding & window title:** Replaced legacy company logo with the new geometric **IMD** monogram icon (SVG, 1024px PNG, multi-res Windows ICO, favicon). Window title now displays `Intense Media Downloader`, live progress (`— 3/12 downloading`), and `— Completed` while backgrounded (cleared automatically upon focus/restore).
- **Updater UI & state machine:** Implemented a 9-state GitHub Releases app updater backed by `tauri-plugin-updater` and `tauri-plugin-process`, separate from external tool (`yt-dlp`, `Deno`, `FFmpeg`) updates. Fixed per-row dependency error and retry feedback.

### Added
- **Complete queue, history, and failed cleanup:** Individual and bulk removal with select-all checkboxes, exact-count confirmation dialogs, history date/provider/status filters, retry selected/all, expandable diagnostics, and strict separation between DB record deletion and disk files.
- **M3U8 & Direct Downloads view:** Dedicated streamed HTTP downloader (redirects, Range resume, retries, filename sanitization) and FFmpeg-backed HLS `.m3u8` parser/downloader (master/media playlists, variant selection, live/DRM detection and honest refusal).
- **Light variants for all three themes:** Preserved *Intense Indigo*, *Neutral Slate*, and *Emerald* with designed Light and Dark palettes plus System mode.
- **Optional completion notifications & sounds:** Per-event preferences (individual, playlist, batch, failure), 3 built-in synthesized chimes + custom sound file preview, non-blocking OS notifications and in-app toasts.
- **Quality-of-life improvements:** Drag-and-drop URLs, optional non-intrusive clipboard URL detection, recent output folders selector, interrupted-queue recovery banner on restart, About & Privacy panel.
- **GitHub Actions & open-source readiness:** Added CI and tag/manual Windows release workflows, `.gitignore`, `LICENSE`, `CONTRIBUTING.md`, `SECURITY.md`, `docs/RELEASING.md`, and rewritten user-friendly `README.md`.

### Removed
- Removed obsolete Python runtime (`spotifyt/`, `run_spotifyt.py`, `SpotifYT.spec`, `pyproject.toml`, `requirements*.txt`), legacy Python tests, caches, and generated temporary artifacts.
