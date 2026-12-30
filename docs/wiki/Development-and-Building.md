# Development and Building

## Prerequisites (Windows)

- **Node.js** (LTS) and **npm**
- **Rust** toolchain (`rustup`, MSVC target on Windows)
- **Tauri v2** system prerequisites (WebView2 Runtime, MSVC Build Tools)
- Optional for live integration tests: `yt-dlp`, `Deno`, `FFmpeg`, `FFprobe` (also discoverable via `PATH` or `%APPDATA%\Intense Media Downloader\tools\`)

## Project Layout

```text
.
├── src/                      # Svelte 5 + TypeScript frontend
│   ├── App.svelte            # Shell, 9-item sidebar, modals, event wiring
│   ├── app.css               # Theme palettes, layout, non-resizable .textarea styling
│   ├── views/                # 9 main views (no separate HistoryView)
│   ├── components/           # TutorialOverlay, WelcomeTutorialModal, UpdaterPanel, etc.
│   └── lib/                  # types.ts, format.ts, windowTitle.ts, tutorials.ts
├── src-tauri/                # Rust / Tauri v2 backend
│   ├── src/                  # Modules (see Architecture)
│   ├── tests/                # Integration & regression suites
│   ├── Cargo.toml            # Crate metadata (v4.2.0)
│   └── tauri.conf.json       # Tauri bundle & updater config (v4.2.0)
├── scripts/release/          # Version sync/verify & GitHub Release publishing CLI
├── docs/wiki/                # Version-controlled mirror of the GitHub Wiki
└── .github/workflows/        # Automated Windows build, signing & release workflow
```

## Frontend Development & Checks

```powershell
npm install
npm run dev                  # Vite dev server
npm run check                # svelte-check TypeScript & Svelte diagnostics
npm run build                # Production frontend bundle (Vite only)
node --test src/lib/format.test.mjs src/lib/windowTitle.test.mjs scripts/release/release.test.mjs
```

## Rust Tests & Tauri Dev

```powershell
npm run tauri dev            # Run full desktop app in dev mode
cargo test --manifest-path src-tauri/Cargo.toml --lib --tests
cargo test --manifest-path src-tauri/Cargo.toml --test ytm_artwork_regression
```

> Note: The pre-existing `bulk_import::tests::regression_fixture_chatexport_zip_extracts_all_15_in_order` unit test expects an external fixture `src-tauri/tests/fixtures/ChatExport_2026-12-29.zip` that is not committed in the repository.

## Version Synchronization

Use the bundled release script so every version reference stays aligned without altering dependency versions or `MIN_DENO_VERSION`:

```powershell
node scripts/release/cli.mjs sync-version --version 4.2.0
node scripts/release/cli.mjs verify-version --version 4.2.0
```

Files kept in sync include `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json`, `src-tauri/src/constants.rs`, `src/App.svelte`, `src/components/UpdaterPanel.svelte`, and `src/views/SettingsView.svelte`.

## Release Process

- Production Windows packaging (`setup.exe`, `Portable.zip`, `SHA256SUMS.txt`, signed `latest.json`) is handled automatically by `.github/workflows/release.yml` when commits land on `main`.
- **Do not** manually publish a GitHub Release or bypass automatic patch versioning for subsequent releases.
- `computeNextVersion()` in `scripts/release/release-lib.mjs` respects intentional major/minor bumps (such as `4.2.0`) and increments patch versions automatically thereafter.

## Wiki Mirror

This repository mirrors Wiki pages under `docs/wiki/`. Note that GitHub Wiki content lives in a separate `.wiki.git` repository; once the Wiki is initialized with an initial page on GitHub, push `docs/wiki/*` directly to `https://github.com/IntenseSoftwares/IntenseMediaDownloader.wiki.git`.

## Related Pages

- [Architecture](Architecture)
- [Database and Migrations](Database-and-Migrations)
- [Licensing and Attribution](Licensing-and-Attribution)
