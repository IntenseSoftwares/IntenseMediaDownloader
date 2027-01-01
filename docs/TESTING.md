# Testing Guide — Intense Media Downloader

## Automated Checks (Non-Packaging)

```powershell
# Frontend unit tests, release script tests, type-check, and build verification
node --test src/lib/windowTitle.test.mjs src/lib/format.test.mjs src/lib/cookieProfile.test.mjs src/lib/directDownload.test.mjs
node --test scripts/release/release.test.mjs
npm run check
npm run build

# Rust formatting, lints, unit tests, and integration tests
cd src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
cargo test --tests
```

Remove `dist/` and `src-tauri/target/` afterward if keeping a clean source-only tree.

## Current Integration Test Suites (`src-tauri/tests/`)

- `audio_strategy_separation.rs`
- `direct_source_audio.rs`
- `native_ytm_collections.rs`
- `social_integration.rs`
- `universal_integration.rs`
- `ytm_aeri_resolver_tests.rs`
- `ytm_artwork_regression.rs`
- `ytm_catalogue_upgrade.rs`

## What Is Covered

- **Scheduler (`scheduler.rs` unit tests):** Single job start, duplicate submission prevention, independent concurrent sessions, immediate approval wakeup while a sibling job holds the same session, panic/failure permit release, queued pause/cancel, graceful shutdown, and concurrent stress testing.
- **Database (`db.rs` unit tests):** Legacy migration idempotency, non-destructive queue/history cleanup (media files untouched), transactional sync across `track_jobs` / `persistent_queue` / `sessions`, orphaned `running` reconciliation, and ignoring stale queue JSON for completed or `needs_review` jobs.
- **Window title, formatting & cookie filters (`src/lib/*.test.mjs`):** Window title active/ready counts, formatting helpers, and cookie profile logic.
- **Release scripts (`scripts/release/release.test.mjs`):** Release planning, metadata sync, and CI verification logic.
- **Direct/HLS (`direct_dl.rs` unit tests):** Path-traversal sanitization, `Content-Disposition` parsing, HLS manifest parsing, redirect inspection, error handling, and Range resume.
- **Clipboard (`clipboard.rs` unit tests):** Strict URL extraction rejecting unrelated text, multi-line strings, and oversized input.
- **Updater (`updater.rs` unit tests):** Pubkey configuration validation and duplicate concurrent check prevention.
- **Direct Download (`direct_source_audio.rs`, `src/lib/directDownload.test.mjs`, Android `DirectAudioTest.kt`):** Metadata-only inspection against exact submitted URL (ignoring `webpage_url`/`original_url`/`canonical_url`), best thumbnail selection, title-only sanitized filename (no artist/provider/ID prefix, `%` escaping on Android), embedded title tag with no invented artist/album, landscape 16:9 thumbnail acceptance & embedding strictly for `DirectSourceAudio` (while catalogue Audio rules stay unchanged), non-fatal warnings on missing/invalid thumbnail or metadata timeout, verbatim URL preservation (host and query params), Spotify/playlist/channel/local-path/search rejection, persisted `DirectSourceAudio` / `direct_audio` strategy + metadata survival across restart/recovery, bypassing saved approved matches and duplicate skipping, duplicate-title collision rename handling, 19-minute fixture duration preservation vs. 4-minute truncation rejection, and Video mode exclusion.

## Manual Verification Procedure (Long Creator-Uploaded YouTube Video)

1. Choose a publicly accessible, creator-uploaded YouTube video roughly 15–20+ minutes long (for example, a continuous mashup or mix you have permission to test with — do not commit copyrighted samples to the repository).
2. Open **Music & Video** in **Audio** mode, paste the exact `https://www.youtube.com/watch?v=...` URL, and select your desired output format (e.g. `MP3`) and bitrate.
3. Click **Direct Download** (do **not** click **Preview** or **Add to Queue**).
4. Verify in **Downloads** that the job shows the **Direct** badge, preserves the original URL without rewriting it to `music.youtube.com`, and completes without entering **Needs Review** or matching a shorter catalogue song.
5. Inspect the saved output file's duration (in Windows Explorer properties, media player, or `ffprobe -v error -show_entries format=duration -of default=nw=1:nk=1 "<file>"`) and confirm it approximately matches the full original video duration (not truncated to ~4 minutes).
6. Repeat the same URL check on **Android Uncensored +** and **Android Play Store** in Audio mode using **Direct Download** and confirm the saved audio plays for the full duration.
7. Paste a Spotify track URL in Audio mode and click **Direct Download**; verify it shows the unsupported-source message rather than matching through Spotify, while normal **Add to Queue** / **Download** continues to work.
