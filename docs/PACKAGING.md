# Windows Packaging — Intense Media Downloader

Intense Media Downloader packages as a native **Tauri 2** Windows desktop application with an NSIS per-user installer and optional portable ZIP.

## Local Build

```powershell
npm install
npm run check
npm run tauri build
```

Artifacts are written under `src-tauri/target/release/`:
- `intense-media-downloader.exe`
- `bundle/nsis/Intense Media Downloader_<version>_x64-setup.exe`

## Automated Release Packaging

Releases are built and published automatically on GitHub-hosted Windows runners whenever changes reach `main`. No local packaging or manual tag creation is required.

Published release assets:
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` (Windows x64 NSIS installer & updater bundle)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe.sig` (Ed25519 signature)
- `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip` (portable Windows x64 bundle)
- `Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi` (or signed without `-UNSIGNED` — offline-WebView2 MSI for manual Microsoft Partner Center submission; see [MICROSOFT_STORE_BUILD.md](MICROSOFT_STORE_BUILD.md))
- `latest.json` (Tauri updater manifest — NSIS only)
- `Intense-Media-Downloader-<version>-Release-Notes.md` (release notes)
- `SHA256SUMS.txt` (SHA-256 checksums)

See [RELEASING.md](RELEASING.md), [MICROSOFT_STORE_BUILD.md](MICROSOFT_STORE_BUILD.md), and `.github/workflows/release.yml` for full details and one-time signing setup.
