# Testing Guide — Intense Media Downloader

## Automated Checks (Non-Packaging)

```powershell
# Frontend unit tests, release script tests, type-check, and build verification
node --test src/lib/*.test.mjs
node --test scripts/release/release.test.mjs
node scripts/release/cli.mjs scan-secrets
npm run check
npm run build

# Rust formatting, lints, unit tests, integration tests, and Store feature check
cd src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
cargo check --features microsoft-store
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

## Manual Live X Account Verification Checklist

Use **only** a fresh session explicitly imported through the app by the account owner (never use previously exposed credentials or commit cookies/exports).

1. **X Sign-In modal:** Click **Sign in to X** → verify **Open X in default browser** opens `https://x.com/i/flow/login` in the system browser (no blank embedded WebView2 popup). After signing in personally, export Netscape `cookies.txt` for `x.com`, import via **Import session**, and click **Verify session**.
2. **All Posts & Reposts mode:** Paste a profile root (`https://x.com/<handle>`). Confirm it defaults to **All Posts & Reposts** (never generic HTML). Test with **Include replies** off/on and **Include quoted post media** on/off. Confirm original posts, reposts, quote posts, multi-image carousels, videos, and GIFs appear without profile avatars, banners, emojis, or UI chrome.
3. **Media Tab Only mode:** Paste `https://x.com/<handle>/media`. Confirm it defaults to **Media Tab Only**, returns photos/videos/GIFs with pagination, and honors **All / Images / Videos / GIFs** filtering.
4. **Single Post mode:** Paste `https://x.com/<handle>/status/<id>` and verify only that post's attachments resolve without profile chrome.
5. **Pagination, caps & queue:** Verify **Media Page** and **Paginated Gallery** buttons also route X links to the X adapter. Verify discovered/queued/skipped counts, configured item cap readout, **Continue discovery**, **Cancel**, and one-click bulk download into unified **Downloads** (`sjob_*`).
6. **Cookie profile management:** In **Settings → Social Media**, rename a profile, disable/enable it, reorder priorities with **Up / Down**, restart the app, and confirm persistence. Verify unrelated domains are skipped and rate limits (`HTTP 429` / `Retry-After`) stop cleanly without rotating profiles.
7. **Whole-app metrics & tray:** Run two concurrent downloads (e.g., YouTube + Social or Direct HTTPS), click the footer metrics strip to inspect **Metrics details**, verify non-zero aggregate speed/RAM/CPU% even with no job selected, close via `X` to confirm tray minimize + ongoing transfers, and launch a second instance to confirm foreground restore.

## v7.1.0 New Automated Test Coverage & Windows Idle Memory Benchmark

- **New unit tests:** `src/lib/socialFilter.test.mjs`, `src/lib/settingsDirty.test.mjs`, `src/lib/universalFilter.test.mjs`, `scripts/release/release.test.mjs` (`scanSecretsInRepo`), `src-tauri/src/resource_profile.rs`, `src-tauri/src/art_gallery.rs` (multi-page Pixiv artwork, artist pagination/cursor, cancel, 429/403), `src-tauri/src/settings.rs` (image quality 100 upgrade preservation), `src-tauri/src/social/providers.rs` (AIMD adaptive host concurrency), `src-tauri/src/universal_resolver.rs` (JSON-LD/OG/MP4 metadata), and Android `ResourceProfileAndFilterTest.kt` in both `Android/Uncensored/` and `Android/PlayStore/`.
- **Windows Idle Memory Benchmark (measured on Windows 11 x64, `Process` tree via `Get-CimInstance Win32_Process`):**
  - *Baseline (v7.0.2-era debug binary, 6s idle, 8 processes incl. `conhost.exe`):* `396.0 MB` WS / `176.3 MB` Private Bytes (`intense-media-downloader.exe`: `51.7 MB` WS / `10.9 MB` Priv; WebView2 GPU: `73.0 MB` WS / `84.0 MB` Priv; Renderer: `60.1 MB` WS / `23.4 MB` Priv).
  - *v7.1.0 release package (`src-tauri/target/release/intense-media-downloader.exe`, embedded `dist/`, full Liquid Glass UI, 7 processes — no `conhost.exe`):*
    - **Cold start (6s):** `427.6 MB` WS / `334.5 MB` Priv (`intense-media-downloader.exe`: `42.1 MB` WS / `14.5 MB` Priv; WebView2 GPU: `84.6 MB` WS / `220.4 MB` Priv; Renderer: `86.8 MB` WS / `41.0 MB` Priv; Browser: `133.4 MB` WS / `37.0 MB` Priv; Utilities + Crashpad: `80.7 MB` WS / `21.6 MB` Priv; `3646` handles, `215` threads).
    - **Warm idle (20s):** `436.0 MB` WS / **`285.0 MB` Priv** (`intense-media-downloader.exe`: `42.7 MB` WS / **`13.8 MB` Priv**; WebView2 GPU reclaimed `-50.3 MB` transient compositor memory down to `170.1 MB` Priv; Renderer: `92.5 MB` WS / `42.4 MB` Priv; Browser: `133.8 MB` WS / `37.1 MB` Priv; `0.69s` total CPU across 14s idle; `CloseMainWindow()` exited cleanly).
  - **Key takeaway:** The Rust backend uses only `~13.8 MB` Private Bytes (`~42.7 MB` WS) at idle; WebView2 Chromium runtime + GPU compositor textures (especially `backdrop-filter: blur(...)` in Liquid Glass) account for >90% of process-tree private memory. Debug vs. release baselines are reported separately because the debug run lacked embedded production assets.
