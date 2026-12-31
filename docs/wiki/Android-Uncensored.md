# Android Uncensored (`Intense Media Downloader +`)

**Display Name:** `Intense Media Downloader +`  
**Package ID:** `com.intensesoftwares.intensemediadownloader.uncensored`  
**Version:** `5.1.0` (`versionCode 50100`)  
**Minimum Android:** Android 8.0 (API 26)  
**Source Directory:** `Android/Uncensored/`  
**Distribution:** Automatically compiled by GitHub Actions and attached to GitHub Releases.

## Key Capabilities

- Mobile-first Material 3 Jetpack Compose UI with **System**, **Light**, **Dark**, and **Liquid Glass** themes (seamless layered radial backdrop with translucent specular-bordered surfaces and higher-opacity fallback below Android 12) and bottom navigation.
- Saves downloads and converted files into the phone's public **`Internal Storage/Download/IMD/`** folder via Scoped Storage (`MediaStore.Downloads` on Android 10+; `FileProvider` fallback on Android 8–9) organized into `YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, and `Converted`.
- Completed downloads in **Queue → History** provide **Open File**, **Open Location** (with a helpful folder fallback dialog if no compatible file manager exists), and **Share** actions using secure content URIs, plus a per-job **Open** action in completion notifications.
- YouTube, YouTube Music, Instagram, Threads, and Facebook downloads via bundled `youtubedl-android` (`yt-dlp` + FFmpeg).
- Public Spotify link metadata lookup via Spotify's oEmbed endpoint matched to YouTube Music search.
- Direct HTTPS/HTTP downloads with `Range` resume and private-network guards.
- Non-DRM HLS (`.m3u8`) playlist inspection and segment downloads (explicit DRM refusal).
- Bulk import & Telegram Desktop `.zip`/HTML/JSON/TXT link extraction directly in memory.
- Local offline Converter: Image (PNG/JPG/WEBP), Audio/Video (bundled FFmpeg), and Archives (ZIP creation & ZIP/TAR.GZ extraction).
- Local Music Library scanner using `MediaStore` — requests only `READ_MEDIA_AUDIO` (Android 13+) or `READ_EXTERNAL_STORAGE` (Android 12 and below) **only when you tap Scan Device Music**.
- Foreground Service for ongoing downloads with persistent SQLite v2 queue recovery across app restarts.
- Proper Android 8+ Notification Channels, one-time startup `POST_NOTIFICATIONS` explanation & runtime prompt (Android 13+), live Settings permission status refresh (including returning from Android System Settings), built-in chimes, custom SAF audio import, preview, and volume control.
- **Device Connect (`IMD-DC-v1`)** for encrypted LAN pairing and queue transfers with Windows and Android devices, including independent opt-in pairing auto-accept and per-device queue auto-accept (both default OFF).

## Installing the APK

1. Open [Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest) on your Android device.
2. Download `Intense-Media-Downloader-Plus-Android-Uncensored.apk` (or the `arm64-v8a` split APK).
3. Tap the downloaded APK and allow installation from unknown sources for your browser/file manager if prompted.
4. Open **Intense Media Downloader +** and review the one-time notification permission prompt if you want progress, completion, failure, and Device Connect alerts.
