# Testing Guide — Intense Media Downloader

## Automated Checks (Non-Packaging)

```powershell
# Frontend unit tests, release script tests, type-check, and build verification
node --test src/lib/windowTitle.test.mjs src/lib/format.test.mjs src/lib/cookieProfile.test.mjs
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
