# Changelog

All notable changes to **Intense Media Downloader** are documented here.

## [Unreleased]

## [2.1.0] — Bulk Import, Telegram Export Support & Batch Downloading

### Added
- **Bulk Import view & navigation (`src/views/BulkImportView.svelte`):** Added a dedicated **Bulk Import** section with **Import File**, **Paste Text / Links**, and **Import History** tabs, OS file drag-and-drop support (`onDragDropEvent`) for Telegram export ZIPs/folders/files, Audio/Video mode toggle, output location & format controls, duplicate-handling policy selector, and compact tabular preview.
- **Secure Telegram export & URL extraction engine (`src-tauri/src/bulk_import.rs`):**
  - Parses Telegram Desktop HTML exports (`messages.html` and numerically sorted multi-page `messages2.html`, `messages10.html`, etc.) using the real `scraper` (html5ever) DOM parser — never fragile full-document regexes and never executing exported JavaScript or loading exported HTML into a WebView.
  - Supports ZIP archives with or without an enclosing folder (read directly in memory with zero extraction to disk), extracted HTML folders, Telegram JSON exports (`result.json`, multi-chat `chats.list`, structured `text` & `text_entities` with `link` / `text_link` entities, `date` / `date_unixtime`), plain-text/Markdown/CSV files, and pasted paragraphs.
  - Protects against path traversal, symlinks, zip bombs (entry count, single-file size, total read size, and compression ratio guards), malformed HTML/JSON/ZIP archives, and oversized payloads.
  - Handles Markdown links, Markdown-escaped underscores (preserving YouTube video IDs such as `_xe_4INI6mI`), concatenated comma/space/newline-separated URLs, trailing sentence punctuation, query parameters, Unicode, empty/media-only/service messages, and preserves original message order and optional message timestamps.
  - Separately reports unsupported website URLs instead of silently discarding them.
- **Canonical multi-level duplicate detection:** Deduplicates identical URLs, equivalent YouTube/YouTube Music/youtu.be URLs, equivalent Spotify URLs/URIs, already-active queue jobs, previously completed downloads (mode-aware for YouTube), and previously imported URLs. Supports **Skip duplicates**, **Import only new**, and **Include duplicates** while unconditionally blocking duplicate active jobs.
- **Centralized batch submission (`PipelineService::submit_bulk_import`):** Routes individual songs/videos into one ordered batch session preserving exact input order and expands playlists, albums, channels, and channel releases through the existing collection & folder-icon pipeline inside the single centralized `JobScheduler`. Approval-required or unresolved items never block eligible siblings.
- **Import History (SQLite schema v4):** Added `bulk_imports` and `bulk_import_items` tables storing link metadata only (no full Telegram conversations), with live status reconciliation, reopening without duplicating active jobs, and independent clearing that never touches download history or downloaded media files.
- **Regression fixture & test suite:** Added `src-tauri/tests/fixtures/ChatExport_2026-12-29.zip` (15 distinct YouTube Music links from `Download songs`) plus comprehensive unit and integration tests in `bulk_import.rs` and `tests/bulk_import_integration.rs`.
- **Stable latest-release asset aliases:** Updated release automation (`scripts/release/`) to publish versionless `Intense-Media-Downloader-Windows-x64-setup.exe` and `Intense-Media-Downloader-Windows-x64-Portable.zip` copies alongside versioned assets for permanent README direct-download links (while keeping `latest.json` on versioned URLs).

### Changed
- **Version bumped to `2.1.0`:** Synchronized across `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, and UI fallbacks.
- **README download experience:** Added a prominent **Download for Windows** section near the top with clear installer vs. portable choices, plain-language installation & update instructions, and complete Bulk Import documentation.
- **Automated `main` release workflow:**
  - **Fully automated GitHub Releases on `main`:** Pushes and merged pull requests to `main` (including documentation-only updates) now automatically run CI validation, increment the semantic version, synchronize version metadata across `package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `constants.rs`, and UI fallbacks, commit the version update with `[skip ci]` loop protection, compile and sign the Windows x64 Tauri application on GitHub-hosted runners, stage and verify all release assets and `latest.json`, and publish the GitHub Release immediately (`draft: false`, `prerelease: false`).
  - **Release automation toolkit (`scripts/release/`):** Added modular Node.js helpers and unit tests covering automatic semver incrementing, major/minor override preservation, tag/release collision prevention, rerun idempotency, incomplete release/tag recovery, signing preflight checks, categorized release notes, `latest.json` validation (using rate-limit-free public `releases/download/` URLs), and `SHA256SUMS.txt` generation.
  - **Release configuration files:** Added `src-tauri/tauri.release.conf.json` (enabling `createUpdaterArtifacts: true` in CI without breaking local unsigned builds) and `.github/release.yml` (categorized GitHub-generated release notes excluding automated bump commits).
  - **Consolidated CI & Release workflows:** Updated `.github/workflows/ci.yml` to run read-only validation on pull requests and feature branches (plus reusable `workflow_call` execution for releases), added frontend/release unit tests and CI-safe integration tests, upgraded actions to Node 24 majors (`checkout@v7`, `setup-node@v7`, `tauri-action@v1`), removed conflicting tag triggers from `.github/workflows/release.yml`, and updated versioned asset filenames (`Intense-Media-Downloader-<ver>-Windows-x64-setup.exe`, `Intense-Media-Downloader-<ver>-Windows-x64-Portable.zip`).
  - **Documentation:** Updated `README.md`, `docs/RELEASING.md`, `BUILDING.md`, `docs/PACKAGING.md`, `docs/INSTALLATION_WINDOWS.md`, and `INSTALLATION.md` to document automated `main`-branch releases and one-time signing secret configuration.

## [2.0.0] — Final Stabilization & Source-Only Cleanup

### Fixed
- **Centralized download scheduler & approval deadlock fix:** Replaced per-session `session_locks` and competing `run_session` tasks with a single centralized `JobScheduler` (`src-tauri/src/scheduler.rs`). Approving a candidate no longer blocks behind another job in the same session, never restarts the rest of the playlist, deduplicates job executions, enforces bounded global & per-session concurrency, frees permits even on errors/panics, and wakes immediately via `tokio::sync::Notify`.
- **Explicit authorization & `ready` lifecycle:** Added `StageStatus::Ready` and distinct `ready` status across Rust, SQLite, and Svelte UI. Jobs awaiting review or authorization remain `needs_review` / `needs_authorization`; approved jobs transition to `ready` before executing immediately.
- **Transactional persistent queue consistency:** Added `save_session_with_queue`, `sync_job_transition`, and `reconcile_interrupted_jobs` in `db.rs`. Every state transition atomically updates `track_jobs`, `persistent_queue`, and the single matching job inside `sessions.manifest_json` (preventing stale sibling overwrites). Restart recovery reads authoritative `track_jobs` rows (never stale queue JSON), reconciles orphaned `running` jobs to `paused`, and never auto-restarts jobs awaiting approval or already completed.
- **Window title & activity counts:** Replaced mutable `batchJobIds` tracking in `App.svelte` with pure deduplicated helpers in `src/lib/windowTitle.ts`. Pending, failed, cancelled, paused, and awaiting-approval items are never counted as downloading; deleted/historical jobs cannot inflate denominators; completed counts display only when finished in the background and clear when returning to foreground.
- **Branded native clipboard workflow:** Removed all WebView `navigator.clipboard.readText()` calls that caused the `http://tauri.localhost` browser permission prompt. Added native Win32 clipboard commands (`src-tauri/src/clipboard.rs`), explicit **Paste** buttons on **Dashboard** and **M3U8 & Direct**, an opt-in **Intense Media Downloader — Clipboard Access** consent modal, and a backend-enforced consent gate with monitoring defaulting to **OFF**.
- **Shutdown & child process cleanup:** Added `kill_on_drop(true)` and `child.wait()` reaping across `ytdlp.rs`, `direct_dl.rs`, `ffmpeg.rs`, and `deps.rs`. Window close pauses active direct downloads and calls `pipeline.shutdown()`.
- **Direct/HLS resume & emit throttling:** Preserved `.part` filenames when resuming paused direct downloads, reconciled orphaned `downloading`/`inspecting` direct downloads on startup, and throttled HLS progress emits.
- **README merge conflict resolved** and documentation updated across the repository.
- **YouTube Music official Art Track (ATV) selection:** Preserved InnerTube `browse`/`next`/`search` Songs filter routing (`MUSIC_VIDEO_TYPE_ATV`), early staged folder icon creation, and mandatory 1:1 square album artwork embedding and verification.

### Added
- Unit and integration test suites for `JobScheduler` (including multi-session stress testing), `Database` transactional sync & stale-queue recovery, `PipelineService` approval/authorization lifecycle, native clipboard URL filtering & consent defaults, and window title/activity counting (`src/lib/windowTitle.test.mjs`).
- `ClipboardConsentModal.svelte`, `get_activity_summary` IPC command, and `clipboard_consent_granted` setting.

### Removed
- Removed locally generated release packages, installers, portable ZIPs, build caches, and `dist`/`target` outputs so the project remains a clean source-only repository.
