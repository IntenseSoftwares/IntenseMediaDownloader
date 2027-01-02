# Development and Building

## Prerequisites (Windows)

- **Node.js** (LTS) and **npm**
- **Rust** toolchain (`rustup`, MSVC target on Windows)
- **Tauri v2** system prerequisites (WebView2 Runtime, MSVC Build Tools)
- Optional for live integration tests: `yt-dlp`, `Deno`, `FFmpeg`, `FFprobe` (also discoverable via `PATH` or `%APPDATA%\Intense Media Downloader\tools\`)

## Project Layout

```text
.
├── AGENTS.md                 # ICM Architect L0 entry router
├── src/                      # Svelte 5 + TypeScript frontend
├── src-tauri/                # Rust / Tauri v2 backend (incl. device_connect/)
├── Android/
│   ├── Uncensored/           # Full Android edition (CI-built APK/AAB)
│   └── PlayStore/            # Separate Play Store Android Studio project (manual only)
├── scripts/release/          # Version sync/verify & GitHub Release publishing CLI
├── docs/wiki/                # Version-controlled mirror of the GitHub Wiki
└── .github/workflows/        # Automated Windows + Android Uncensored release workflow
```

## Android Builds

- **Android Uncensored (`Android/Uncensored/`):**
  ```powershell
  cd Android\Uncensored
  .\gradlew.bat assembleDebug
  ```
  Automatically compiled on push to `main` by `.github/workflows/release.yml`. Secrets `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`, and `ANDROID_KEY_PASSWORD` are **required** (fail-closed, no silent debug fallback in CI) so production APKs upgrade in place reliably.
- **Android Play Store (`Android/PlayStore/`):** Open directly in Android Studio to build and sign manually. Never compiled by GitHub Actions.

## Version Synchronization

Use the bundled release script so every version reference stays aligned without altering dependency versions or `MIN_DENO_VERSION`:

```powershell
node scripts/release/cli.mjs sync-version --version 7.0.2
node scripts/release/cli.mjs verify-version --version 7.0.2
```

Files kept in sync include `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, `src/App.svelte`, `src/components/UpdaterPanel.svelte`, `src/views/SettingsView.svelte`, `Android/Uncensored/app/build.gradle.kts`, and `Android/PlayStore/app/build.gradle.kts`.

## Release Process

- Production Windows packaging (`setup.exe`, `Portable.zip`, `SHA256SUMS.txt`, signed `latest.json`) is handled automatically by `.github/workflows/release.yml` when commits land on `main`.
- **Do not** manually publish a GitHub Release or bypass automatic patch versioning for subsequent releases.
- `computeNextVersion()` in `scripts/release/release-lib.mjs` respects intentional major/minor bumps (such as `6.0.0`) and increments patch versions automatically thereafter.

## Wiki Mirror

This repository mirrors Wiki pages under `docs/wiki/`. Note that GitHub Wiki content lives in a separate `.wiki.git` repository; once the Wiki is initialized with an initial page on GitHub, push `docs/wiki/*` directly to `https://github.com/IntenseSoftwares/IntenseMediaDownloader.wiki.git`.

## Related Pages

- [Architecture](Architecture)
- [Database and Migrations](Database-and-Migrations)
- [Licensing and Attribution](Licensing-and-Attribution)
