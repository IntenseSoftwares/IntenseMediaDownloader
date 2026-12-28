# Testing Guide — Intense Media Downloader

## Automated Checks

```powershell
# Frontend type-check & production build
npm run check
npm run build

# Rust formatting, lints, unit tests, and FFmpeg/tagger integration tests
cd src-tauri
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --lib
cargo test --test integration_media
```

## Live Public Smoke Tests (Opt-In)

Live tests require internet access and are marked `#[ignore]` so offline/CI builds stay deterministic:

```powershell
cd src-tauri
cargo test --test live_smoke -- --ignored --nocapture
```

This verifies:
- Public Spotify track metadata resolution
- Public YouTube video format discovery
- `https://www.youtube.com/@Timecop1983/releases` channel avatar, releases discovery, and official `MUSIC_VIDEO_TYPE_ATV` Art Track resolution replacing embedded OMV music videos.
