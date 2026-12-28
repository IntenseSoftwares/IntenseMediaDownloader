# Building Intense Media Downloader from Source

## Prerequisites (Windows 10 / 11 x64)

1. **Rust toolchain (`x86_64-pc-windows-msvc`)** via `rustup` (1.82+ required).
2. **Visual Studio Build Tools / Visual Studio** with the *Desktop development with C++* workload (`VC.Tools.x86.x64` and Windows SDK).
3. **Node.js 22+** and `npm`.
4. **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 11 and most Windows 10 systems).
5. **NSIS** (`makensis.exe`) only if you later package a Windows installer bundle yourself.

## Verify Toolchain

```powershell
rustc --version
cargo --version
node --version
npm --version
```

## Install Frontend Dependencies

```powershell
npm ci
```

## Non-Packaging Validation

```powershell
# Frontend unit tests, release script tests, type-check, and build verification
node --test src/lib/windowTitle.test.mjs
node --test scripts/release/release.test.mjs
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

If you only want to keep a clean source tree after validating, remove `dist/` and `src-tauri/target/`.

## Development Mode

```powershell
npm run tauri dev
```

## Automated Release Builds (GitHub Actions)

You do **not** need to compile or package releases locally. All testing, linting, and quality assurance are performed locally before pushing. Every push or merged pull request to `main` triggers `.github/workflows/release.yml`, which:

1. Automatically computes and synchronizes the next semantic version across repository metadata.
2. Compiles and signs the Windows x64 Tauri application (frontend and Rust in a single production build) on a GitHub-hosted runner using `tauri-apps/tauri-action` and `src-tauri/tauri.release.conf.json`.
3. Packages the portable ZIP, generates `latest.json`, and uploads the NSIS installer, portable ZIP, `.sig` signature, `latest.json`, release notes, and `SHA256SUMS.txt` directly to a published GitHub Release.

Check **GitHub → Actions → Release Windows** to inspect build logs and **GitHub → Releases** for published downloads. See [docs/RELEASING.md](docs/RELEASING.md) for the one-time updater signing setup.

## Packaging Locally (Optional / Development Only)

Local packaging is optional because releases are built exclusively on GitHub runners. If you want to test a local unsigned build, remove `dist/` and `src-tauri/target/` afterward and never commit build outputs, `.exe` files, release archives, or private signing keys:

```powershell
npm run tauri build
```
