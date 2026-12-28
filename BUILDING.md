# Building Intense Media Downloader from Source

## Prerequisites (Windows 10 / 11 x64)

1. **Rust toolchain (`x86_64-pc-windows-msvc`)** via `rustup` (1.82+ required).
2. **Visual Studio Build Tools / Visual Studio** with the *Desktop development with C++* workload (`VC.Tools.x86.x64` and Windows SDK).
3. **Node.js 20+** and `npm`.
4. **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 11 and most Windows 10 systems).
5. **NSIS** (`makensis.exe`) if building the Windows installer bundle (Tauri can also download NSIS automatically when absent).

## Verify Toolchain

```powershell
rustc --version
cargo --version
node --version
npm --version
```

## Install Frontend Dependencies

```powershell
npm install
```

## Type-Check & Build Frontend

```powershell
npm run check
npm run build
```

## Run Rust Tests

```powershell
cd src-tauri
cargo test
```

## Development Mode

```powershell
npm run tauri dev
```

## Release Build & Windows NSIS Installer

```powershell
npm run tauri build
```

Artifacts produced:
- Release executable: `src-tauri/target/release/intense-media-downloader.exe`
- NSIS installer (`currentUser` mode): `src-tauri/target/release/bundle/nsis/Intense Media Downloader_2.0.0_x64-setup.exe`

## Notes on Signing

For production distribution, sign both the executable and installer with an Intense Softwares code-signing certificate outside the repository. Never commit private signing keys or certificates.
