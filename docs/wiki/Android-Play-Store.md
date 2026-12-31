# Android Play Store Edition

**Package ID:** `com.intensesoftwares.intensemediadownloader.playstore`  
**Minimum Android:** Android 8.0 (API 26)  
**Source Directory:** `Android/PlayStore/`  
**Distribution:** Source-only Android Studio project for manual builds and Google Play submission. **Not yet published on Google Play.**

## Design & Policy Compliance

This edition is strictly separated from `Android/Uncensored/` (own Gradle project, package ID, launcher badge, signing config, and storage):

- **Never** compiled by GitHub Actions.
- Contains **no** `yt-dlp`, **no** `youtubedl-android`, **no** FFmpeg bundle, **no** YouTube/Spotify/Meta platform extraction logic, and **no** DRM or anti-bot bypasses.
- Simple single-link interface: Paste, Process, Preview (open direct HTTPS resources), Download Locally (direct publicly accessible HTTPS files and non-DRM HLS streams), and progress tracking.
- **Device Connect integration:** Can pair with a Windows Intense Media Downloader installation on the same local Wi-Fi network and forward links. The Windows application always re-classifies received links using its own provider router.
- Minimal permissions disclosed honestly inside the app: Internet, Wi-Fi/Network state (optional local pairing), Foreground Service (`dataSync`), and optional Notifications (Android 13+).

## Building Manually in Android Studio

1. Open `Android/PlayStore/` in Android Studio.
2. Wait for Gradle sync to complete.
3. Configure your own upload keystore in `local.properties` or via **Build → Generate Signed App Bundle / APK**.
4. Do **not** commit keystores or signing passwords to Git.
