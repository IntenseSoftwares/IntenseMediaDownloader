# GitHub Releases

Automated releases are built and published from `.github/workflows/release.yml` on every qualifying push to `main`.

## Published Artifacts

### Windows (10 / 11, x64)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` (and stable alias `Intense-Media-Downloader-Windows-x64-setup.exe`)
- `Intense-Media-Downloader-<version>-Windows-x64-setup.exe.sig`
- `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip` (and stable alias `Intense-Media-Downloader-Windows-x64-Portable.zip`)
- `Intense-Media-Downloader-<version>-Windows-x64-Microsoft-Store-UNSIGNED.msi` *(or signed without `-UNSIGNED` when Authenticode signing secrets are configured)* — offline-WebView2 MSI for manual Microsoft Partner Center submission (not the recommended normal GitHub download)
- `latest.json` (Ed25519-signed Tauri updater manifest for the NSIS installer only)
- `SHA256SUMS.txt`

### Android Uncensored (`Intense Media Downloader +`)
- `Intense-Media-Downloader-Plus-Android-Uncensored.apk` (stable alias, universal APK)
- `Intense-Media-Downloader-Plus-<version>-Android-Uncensored*.apk` (universal + `arm64-v8a` split; labeled `-dev` if debug-signed when release keystore secrets are not configured; verified with `zipalign -c 4` and `apksigner verify`)
- `Intense-Media-Downloader-Plus-<version>-Android-Uncensored.aab` (only when production release signing secrets are configured)
- `SHA256SUMS-Android-Uncensored-Plus.txt`

### Android Play Store
`Android/PlayStore/` is **never** built by GitHub Actions. It stays source-only for manual Android Studio compilation and signing.
