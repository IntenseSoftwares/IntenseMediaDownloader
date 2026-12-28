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
# Frontend unit tests, type-check, and build verification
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

If you only want to keep a clean source tree after validating, remove `dist/` and `src-tauri/target/`.

## Development Mode

```powershell
npm run tauri dev
```

## Packaging (Manual / CI Only)

Packaging produces executables/installers and is **not** stored in the source repository:

```powershell
npm run tauri build
```

See [docs/RELEASING.md](docs/RELEASING.md) and `.github/workflows/release.yml` for GitHub Releases signing and distribution. Never commit private signing keys, certificates, `.exe` files, or release archives.
