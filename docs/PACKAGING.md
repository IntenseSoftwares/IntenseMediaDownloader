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

See [RELEASING.md](RELEASING.md) and `.github/workflows/release.yml` for tag/manual GitHub Releases packaging, signed Tauri updater bundles (`.sig`), `latest.json`, and portable ZIP upload.
