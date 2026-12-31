# Installation Guide — Intense Media Downloader

**Platforms:** Windows 10 and Windows 11 (x64) · Android 8.0+ (API 26+)

## Option 1: Windows Installer (Recommended)

1. Download and run `Intense-Media-Downloader-<version>-Windows-x64-setup.exe` from [GitHub Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. The installer uses **per-user** installation (`%LOCALAPPDATA%\Intense Media Downloader`), so administrator rights are not required and managed tools are never placed inside protected Program Files directories.
3. Launch **Intense Media Downloader** from the Start Menu or Desktop shortcut.

## Option 2: Portable Bundle

1. Download `Intense-Media-Downloader-<version>-Windows-x64-Portable.zip` from [GitHub Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Extract it into any user-writable folder and launch `intense-media-downloader.exe`. All settings, SQLite history, cache, logs, and managed tools are stored under `%APPDATA%\Intense Media Downloader`.

## Automatic Tool Detection & Setup

You do **not** need Python, `pip`, or manual PATH configuration. On startup, the app checks for:

1. `yt-dlp.exe`
2. `deno.exe` (required for YouTube JS challenge handling)
3. `ffmpeg.exe`
4. `ffprobe.exe`

Existing installations in custom folders, managed tools, `PATH`, or WinGet packages are detected automatically. Any missing tool can be installed directly from **Settings → Updates & Dependencies** with SHA-256 verification.

## Android Editions

### Android Uncensored (`Intense Media Downloader +`)

- Package ID: `com.intensesoftwares.intensemediadownloader.uncensored`
- Download `Intense-Media-Downloader-Plus-Android-Uncensored.apk` (or the versioned/`arm64-v8a` APK and `SHA256SUMS-Android-Uncensored-Plus.txt`) from [GitHub Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
- Install on Android 8.0+ (allow unknown-app installation from your browser or file manager if prompted).
- Completed files are saved to **`Internal Storage/Download/IMD/`** (`YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, and `Converted`).

### Android Play Store (`Intense Media Downloader`)

- Package ID: `com.intensesoftwares.intensemediadownloader`
- Not yet published on Google Play. Maintained as a separate source-only Android Studio project under `Android/PlayStore/` (never compiled by GitHub Actions).
- Installs side-by-side cleanly with **Intense Media Downloader +** because both editions use distinct package IDs.
- Unified [Privacy Policy](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/) and [Terms of Use](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/) covering all three editions.

## Migrating Previous Local Data

If previous local data exists from an older release, Intense Media Downloader performs a **one-time, non-destructive migration** on first launch:

- Backs up the existing SQLite database to `%APPDATA%\Intense Media Downloader\backups\`.
- Imports cached collections, sessions, track jobs, approved sources, library entries, and cookie profile metadata inside a SQLite transaction.
- Copies manifests and artwork cache files that do not already exist.
- Migrates compatible preferences from the previous `settings.json` (output directory, format, bitrate, concurrency, match threshold, theme).
- **Never modifies or deletes the original folder.**

## Uninstalling

Use **Settings → Apps → Installed apps → Intense Media Downloader → Uninstall**. User data under `%APPDATA%\Intense Media Downloader` and downloaded media folders are preserved so you never lose your library or history.
