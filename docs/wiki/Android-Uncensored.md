# Android Uncensored

**Package ID:** `com.intensesoftwares.intensemediadownloader`  
**Minimum Android:** Android 8.0 (API 26)  
**Source Directory:** `Android/Uncensored/`  
**Distribution:** Automatically compiled by GitHub Actions and attached to GitHub Releases.

## Key Capabilities

- Mobile-first Material 3 Jetpack Compose UI with Dark, Light, and System themes and bottom navigation.
- YouTube, YouTube Music, Instagram, Threads, and Facebook downloads via bundled `youtubedl-android` (`yt-dlp` + FFmpeg).
- Public Spotify link metadata lookup via Spotify's oEmbed endpoint matched to YouTube Music search.
- Direct HTTPS/HTTP downloads with `Range` resume and private-network guards.
- Non-DRM HLS (`.m3u8`) playlist inspection and segment downloads (explicit DRM refusal).
- Bulk import & Telegram Desktop `.zip`/HTML/JSON/TXT link extraction directly in memory.
- Local offline Converter: Image (PNG/JPG/WEBP), Audio/Video (bundled FFmpeg), and Archives (ZIP creation & ZIP/TAR.GZ extraction).
- Local Music Library scanner using `MediaStore`.
- Foreground Service for ongoing downloads with persistent SQLite state recovery across app restarts.
- Proper Android 8+ Notification Channels, runtime `POST_NOTIFICATIONS` permission handling, built-in chimes, custom SAF audio import, preview, and volume control.
- **Device Connect (`IMD-DC-v1`)** for encrypted LAN pairing and queue transfers with Windows and Android devices.

## Installing the APK

1. Open [Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest) on your Android device.
2. Download `Intense-Media-Downloader-Android-Uncensored.apk` (or the `arm64-v8a` split APK).
3. Tap the downloaded APK and allow installation from unknown sources for your browser/file manager if prompted.
4. Open the app and grant notification permission if you want progress and completion alerts.
