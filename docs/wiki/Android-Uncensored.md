# Android Uncensored (`Intense Media Downloader +`)

**Display Name:** `Intense Media Downloader +`  
**Package ID:** `com.intensesoftwares.intensemediadownloader.uncensored`  
**Namespace:** `com.intensesoftwares.intensemediadownloader`  
**Version:** `7.1.0` (`versionCode 70100`)  
**Minimum Android:** Android 8.0 (API 26) · **Target SDK:** Android 15 (API 35)  
**Source Directory:** `Android/Uncensored/`  
**Distribution:** Automatically compiled by GitHub Actions and attached to GitHub Releases.

## Key Capabilities

- Dedicated **`IMD+`** vector adaptive icon (clean integrated brand-blue `+` sign, monochrome themed icon, and matching density mipmaps) distinguishing it from the clean dot-free base mark used by Windows and Play Store.
- Mobile-first Material 3 Jetpack Compose UI with **System**, **Light**, **Dark**, and **Liquid Glass** themes and bottom navigation.
- Saves downloads and converted files into the phone's public **`Internal Storage/Download/IMD/`** folder via Scoped Storage (`MediaStore.Downloads` on Android 10+; `FileProvider` fallback on Android 8–9) organized into `YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, and `Converted`.
- Completed downloads in **Queue → History** provide **Open File**, **Open Location**, and **Share** actions using secure content URIs, plus a per-job **Open** action in completion notifications.
- YouTube, YouTube Music, Instagram, Threads, and Facebook downloads via bundled `youtubedl-android` (`yt-dlp` + FFmpeg).
- Public Spotify link metadata lookup via Spotify's oEmbed endpoint matched to YouTube Music search.
- Direct HTTPS/HTTP downloads with `Range` resume and private-network guards.
- Non-DRM HLS (`.m3u8`) playlist inspection and segment downloads (explicit DRM refusal).
- Bulk import & Telegram Desktop `.zip`/HTML/JSON/TXT link extraction directly in memory.
- Local offline Converter: Image (`PNG`/`JPG`/`WEBP`), Audio/Video (bundled FFmpeg), and Archives (`ZIP` creation & `ZIP`/`TAR.GZ` extraction).
- Local Music Library scanner using `MediaStore` — requests `READ_MEDIA_AUDIO` (Android 13+) or `READ_EXTERNAL_STORAGE` (Android 12 and below) **only when you tap Scan Device Music**.
- Foreground Service for ongoing downloads with persistent SQLite v2 queue recovery across app restarts.
- Android 8+ Notification Channels, one-time startup `POST_NOTIFICATIONS` rationale & prompt (Android 13+), live Settings permission refresh, built-in chimes, custom SAF audio import, preview, and volume control.
- **Device Connect (`IMD-DC-v1`)** for encrypted LAN pairing and queue transfers with Windows and Android devices (opt-in auto-accept controls, both default OFF).
- **Other Editions** in Settings linking to the **Windows** desktop downloads and the **Google Play Store** edition (3-step testing access).

## Installing & Troubleshooting the APK

1. Open [Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest) on your Android device.
2. Download `Intense-Media-Downloader-Plus-Android-Uncensored.apk` (universal APK covering `arm64-v8a`, `armeabi-v7a`, and `x86_64`) or the smaller `arm64-v8a` split APK.
3. Tap the downloaded APK and allow installation from unknown sources for your browser/file manager if prompted.
4. Open **Intense Media Downloader +** and review the one-time notification permission prompt.

### APK Repair & Signature Notes
- Removed the conflicting `ndk.abiFilters` block in `app/build.gradle.kts` (which conflicted with `splits.abi`), excluded unused 32-bit `lib/x86/**` binaries via `packaging.jniLibs.excludes`, and added CI `zipalign -c 4` + `apksigner verify` gates.
- CI now refuses to silently substitute an architecture-specific split APK when publishing the universal APK.
- **Signature mismatch (`App not installed` / `INSTALL_FAILED_UPDATE_INCOMPATIBLE`):** Starting with v7.0.2, GitHub Actions enforces fail-closed publisher signing (`ANDROID_KEYSTORE_*` secrets) so upgrades preserve data in place. If upgrading from an older pre-v7.0.2 debug-signed APK whose certificate differs, uninstall that earlier build once before installing the production-signed release.
- **In-app GitHub Releases updater (Uncensored only):** Checks latest stable release once per foreground session, verifies HTTPS, SHA-256 checksum, package ID, `versionCode`, and signing certificate match before launching Android's Package Installer flow.
- **First-launch defaults:** Genuinely fresh installs default to **Liquid Glass** (existing user theme preferences are preserved on upgrade) and prompt to update `yt-dlp` on Home if outdated.
- **Social media image/carousel extraction & preview:** Preserves original JPEG/PNG/WebP/GIF images and multi-image carousels in `Auto` mode for Instagram, Threads, and Facebook, with multi-select category filter chips, live counts, `Select Visible / Deselect All`, `48dp` minimum touch targets, and full-screen zoom/pan + video `MediaPreviewDialog` (never starts a download on preview tap).
- **Per-device Resource Profile & image quality 100 (v7.1.0):** Choose **Battery Saver**, **Balanced**, **Performance**, or **Max Throughput** in Settings (never synced across devices). Default lossy image quality is **`100`** (existing saved preferences preserved; lossless PNG ignores lossy quality).
