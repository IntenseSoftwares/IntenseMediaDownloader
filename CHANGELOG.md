# Changelog

All notable changes to **Intense Media Downloader** are documented here.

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
