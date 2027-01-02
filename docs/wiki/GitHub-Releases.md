# GitHub Releases

Automated releases are built and published from `.github/workflows/release.yml` on every qualifying push to `main`.

## Published Artifacts

### Windows (10 / 11, x64)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` (and stable alias `Intense-Media-Downloader-Windows-x64-setup.exe`)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe.sig`
- `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip` (and stable alias `Intense-Media-Downloader-Windows-x64-Portable.zip`)
- `Intense-Media-Downloader-<version>-Windows-x64-MSIX-Capture-setup.exe` — Store-mode NSIS capture installer compiled with `--features microsoft-store` (GitHub self-updates disabled; **no MSI generated**) for input to Microsoft's MSIX Packaging Tool.
- `latest.json` (Ed25519-signed Tauri updater manifest for the GitHub NSIS installer only)
- `SHA256SUMS.txt`

### Android Uncensored (`Intense Media Downloader +`)
- `Intense-Media-Downloader-Plus-Android-Uncensored.apk` (stable alias, universal APK)
- `Intense-Media-Downloader-Plus-<version>-Android-Uncensored.apk` and `Intense-Media-Downloader-Plus-<version>-Android-Uncensored-arm64-v8a.apk` (permanently production-signed; CI fails closed if `ANDROID_KEYSTORE_*` secrets are missing — never debug-signed fallback; verified with 4B & 16KB `zipalign`, `apksigner verify`, and post-upload readback digest check)
- `Intense-Media-Downloader-Plus-<version>-Android-Uncensored.aab`
- `SHA256SUMS-Android-Uncensored-Plus.txt`

### Preflight Checks
- `node scripts/release/cli.mjs scan-secrets` runs before signing/building to prevent accidental credentials, `.env` files, private keys, or legacy scraper archives from entering a release.

### Android Play Store
`Android/PlayStore/` is **never** built by GitHub Actions. It stays source-only for manual Android Studio compilation and signing.
