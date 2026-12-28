# Testing Guide — Intense Media Downloader

## Automated Checks (Non-Packaging)

```powershell
# Frontend title/activity unit tests, type-check, and build verification
node --test src/lib/windowTitle.test.mjs
npm run check
npm run build

# Rust formatting, lints, unit tests, and integration tests
cd src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
cargo test --test scheduler_lifecycle
cargo test --test integration_media
```

Remove `dist/` and `src-tauri/target/` afterward if keeping a clean source-only tree.

## What Is Covered

- **Scheduler (`scheduler.rs` unit tests):** Single job start, duplicate submission prevention, independent concurrent sessions, immediate approval wakeup while a sibling job holds the same session, panic/failure permit release, queued pause/cancel, graceful shutdown, and a 6-session / 120-job stress test with intentional duplicates.
- **Database (`db.rs` unit tests):** Legacy migration idempotency, non-destructive queue/history cleanup (media files untouched), transactional sync across `track_jobs` / `persistent_queue` / `sessions`, orphaned `running` reconciliation, and ignoring stale queue JSON for completed or `needs_review` jobs.
- **Pipeline lifecycle (`tests/scheduler_lifecycle.rs`):** Candidate URL validation, unauthorized hold (`needs_authorization`), approval transition to `ready` and immediate scheduler wakeup without modifying or restarting sibling tracks, clipboard monitoring defaulting to OFF with consent enforcement, and refusing silent retry of unapproved/completed jobs.
- **Window title & counts (`src/lib/windowTitle.test.mjs`):** Verifies plain title for pending-only queues, distinct `ready` and awaiting-approval counts, deduplicated active counts across concurrent sessions and direct downloads, pruning deleted jobs, and background completion clearing on focus.
- **Media & tooling (`tests/integration_media.rs`):** Real FFmpeg/FFprobe conversion, 6-format tagging, square 1:1 artwork center-crop and verification, lossy-to-lossless disclosure, library scan & confirmation guard, Windows ICO + `desktop.ini` generation/reuse/repair, and tool detection.
- **Direct/HLS (`direct_dl.rs` unit tests):** Path-traversal sanitization, `Content-Disposition` parsing, HLS master/media/live/DRM/invalid manifest parsing, local HTTP redirect inspection, error handling, and Range resume.
- **Clipboard (`clipboard.rs` unit tests):** Strict URL extraction rejecting unrelated text, multi-line strings, and oversized input.
- **Updater (`updater.rs` unit tests):** Pubkey configuration validation and duplicate concurrent check prevention.

## Live Public Smoke Tests (Opt-In)

Live tests require internet access and are marked `#[ignore]` so offline/CI builds remain deterministic:

```powershell
cd src-tauri
cargo test --test live_smoke -- --ignored --nocapture
```

Verifies:
- Public Spotify track metadata resolution.
- Public YouTube video format discovery.
- `https://www.youtube.com/@Timecop1983/releases` channel avatar, release discovery, and official `MUSIC_VIDEO_TYPE_ATV` Art Track selection replacing embedded OMV music videos.
