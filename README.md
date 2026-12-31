# Intense Media Downloader

[![Latest Release](https://img.shields.io/github/v/release/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
[![GitHub Downloads](https://img.shields.io/github/downloads/IntenseSoftwares/IntenseMediaDownloader/total)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases)
[![GitHub Stars](https://img.shields.io/github/stars/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/stargazers)
[![Top Language](https://img.shields.io/github/languages/top/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader)
[![Languages](https://img.shields.io/github/languages/count/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader)
[![Platform Windows](https://img.shields.io/badge/Windows-10%20%7C%2011%20(x64)-0078D4?logo=windows&logoColor=white)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
[![Platform Android](https://img.shields.io/badge/Android-8.0%2B%20(Uncensored%20APK)-3DDC84?logo=android&logoColor=white)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
[![Release Workflow](https://img.shields.io/github/actions/workflow/status/IntenseSoftwares/IntenseMediaDownloader/release.yml?branch=main&label=release)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/actions/workflows/release.yml)
[![License](https://img.shields.io/badge/license-MIT%20Attribution-blue)](LICENSE)
[![Citation](https://img.shields.io/badge/citation-CFF%201.2.0-lightgrey)](CITATION.cff)
[![Profile Views (external)](https://hits.sh/github.com/IntenseSoftwares/IntenseMediaDownloader.svg?label=views&color=3159cf)](https://hits.sh/github.com/IntenseSoftwares/IntenseMediaDownloader/)

> *Note on the views badge:* GitHub's official repository traffic analytics are private and not available as a public dynamic badge. The `views` badge above uses `hits.sh`, an externally hosted counter, and does **not** represent GitHub's official traffic analytics.

**Free, open-source Windows and Android media downloader ecosystem with no ads and no telemetry** by **Parijat Das, Intense Softwares**. Supports Spotify, YouTube Music, YouTube, Instagram, Threads, Facebook, Telegram chat exports, direct HTTP/HTTPS links, HLS (`.m3u8`) streams, local conversion, configurable notifications & sounds, and **Device Connect** encrypted local-network queue transfers.

**Current release:** `v5.0.2` — Device Connect opt-in auto-accept controls, critical Android post-pairing crash fix (`LazyColumn` duplicate key collision), public `Download/IMD/` scoped-storage downloads with Open File / Open Location / Share actions, **Intense Media Downloader +** branding on Android Uncensored, startup notification permission & live Settings refresh, on-demand audio-only Music Library permission, and polished Windows Device Connect modals.

## Editions & Platform Support

| Edition | Platform | Distribution | Key Capabilities |
|---|---|---|---|
| **Windows Desktop** | Windows 10 & Windows 11 (x64) | NSIS installer (`.exe`) + Portable `.zip` (GitHub Releases) | Full Tauri 2 / Rust / Svelte 5 desktop app with signed auto-updates, native notification sound playback, `yt-dlp`/Deno/FFmpeg management, bulk Telegram import, local converter, Music Library, and Device Connect (with optional pairing & per-device queue auto-accept). |
| **Intense Media Downloader +** *(Android Uncensored)* | Android 8.0+ (API 26+) | APK attached to GitHub Releases (compiled by GitHub Actions) | Native Material 3 mobile-first app (`com.intensesoftwares.intensemediadownloader`) saving to public `Download/IMD/<Category>/` via MediaStore, with `youtubedl-android` (`yt-dlp` + FFmpeg), Spotify metadata lookup, direct/M3U8 downloads, Telegram export link extraction, local image/media/archive conversion, Open File / Open Location / Share actions, on-demand audio-only MediaStore library, notification channels/custom sounds, and Device Connect. |
| **Android Play Store** | Android 8.0+ (API 26+) | Source-only Android Studio project (`Android/PlayStore/`) — **not yet published on Google Play** | Separate compliant edition (`com.intensesoftwares.intensemediadownloader.playstore`, retains standard non-`+` branding) focused on direct publicly accessible HTTPS downloads, non-DRM HLS streams, notifications, and sending links to a paired Windows IMD installation over local Wi-Fi. Never built by GitHub Actions. |

## How to Download & Install

No GitHub account, Rust, Node.js, or Python is required to use the app.

### Windows (10 / 11, 64-bit)

1. Open the **[Latest Releases Page](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)**.
2. Download **[`Intense-Media-Downloader-Windows-x64-setup.exe`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe)** (recommended per-user installer with signed in-app updates) **or** **[`Intense-Media-Downloader-Windows-x64-Portable.zip`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip)**.
3. Run the installer (no administrator prompt required) or extract the ZIP and launch `intense-media-downloader.exe`.
4. Open **Settings → Updates & Dependencies** and confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** report **Ready**.

### Android Uncensored (`Intense Media Downloader +` APK)

1. Open the **[Latest Releases Page](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)**.
2. Download **[`Intense-Media-Downloader-Plus-Android-Uncensored.apk`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk)** (or the versioned/`arm64-v8a` APK attached to the release).
3. Tap the downloaded APK on your phone, allow installation from your browser/file manager if prompted, and open **Intense Media Downloader +**.
4. On first launch (Android 13+), a brief prompt explains and requests notification permission for progress, completion, failure, and Device Connect alerts. The app continues working if declined.
5. Downloads and converted files are saved to your phone's public **`Internal Storage/Download/IMD/`** folder (organized into `YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, and `Converted`).

*Do not download "Source code (zip)" unless you are building from source. Checksums (`SHA256SUMS.txt` and `SHA256SUMS-Android-Uncensored-Plus.txt`) are attached to releases.*

### Android Play Store Edition

Not yet published on Google Play. Developers can open `Android/PlayStore/` directly in Android Studio, copy `keystore.properties.example` to `keystore.properties` (or pass `IMD_PLAYSTORE_*` env vars), configure their upload key, and build a signed `.aab` or `.apk` manually.

## Device Connect (Local Wi-Fi Queue Transfers)

Pair your Windows PC and Android devices directly on the same local Wi-Fi network — **no cloud account or external server required**:

1. **Off by default.** Open **Settings → Device Connect** (Windows) or the **Devices** tab (Android).
2. Set an editable **Device Name** and a **6–12 digit PIN** (stored only as an Argon2id hash — never plaintext, never logged, never broadcast).
3. Enable **Device Connect** on both devices. Discovery uses mDNS (`_imd-connect._tcp.local.`) with a private-subnet UDP fallback beacon.
4. Select a nearby device (or enter its **Device ID** and **PIN**), confirm the matching **6-digit verification code** on both devices, and complete pairing.
5. Click **Send to Device** in Music & Video, Social Media, Universal Downloader, M3U8, or Bulk Import. Transfers use X25519 + Ed25519 + ChaCha20-Poly1305 encryption, prevent duplicates via idempotent transfer IDs, and require **Review / Accept / Reject** confirmation by default.
6. **Optional auto-accept controls (both OFF by default):**
   - **Automatically accept incoming pairing requests:** Accepts incoming pairings that pass all PIN cryptographic, signature, replay, rate-limit, protocol version, and local-network checks without manual confirmation. Shows a trust warning before enabling.
   - **Automatically accept incoming download requests from this device:** Configurable independently per paired device. Always re-validates payloads, re-classifies every URL locally, rejects unsupported URLs, adds valid jobs to the scheduler, and notifies the sender.
7. The receiving device **always re-classifies incoming URLs** using its own provider router.

> **Important:** The receiving IMD application **must be open with Device Connect enabled** on the same Wi-Fi network. Closed applications cannot receive download queues.

## Notifications & Custom Sounds

- Configurable per-event notifications across **Individual completed**, **Individual failed**, **Entire queue completed** (enabled by default), **Download requires user attention** (enabled by default), **Playlist/release**, **Bulk batch**, **Social Media batch**, **Universal/Direct/M3U8**, **Conversion**, **App update available** (enabled by default), **External tools update available**, and **Device Connect queue received**.
- **Windows:** Native non-blocking background audio engine (`rodio` on a dedicated worker thread) — plays built-in chimes (`Soft Chime`, `Crystal Bell`, `Warm Tone`, `Subtle Drop`) or validated imported `.wav`, `.mp3`, `.ogg`, `.m4a`, `.flac` files (copied into app storage) at `0–100%` volume even when minimized. Includes **Preview**, **Test Notification**, per-event sound toggles, and **Restore Defaults**.
- **Android:** Proper Android 8+ Notification Channels, runtime `POST_NOTIFICATIONS` permission handling, built-in/custom sound selection, and direct links to Android system channel settings (since Android always gives OS channel settings precedence over app preferences).

## Key Features

- **Free, open source, no ads, no telemetry:** Zero accounts, subscriptions, tracking, or cloud uploads.
- **Music & Video:** Spotify tracks/albums/playlists via public metadata matching; native YouTube Music InnerTube collection resolution; standalone YouTube video Aeri-style Songs-filter resolver; Video mode (`MP4`, `MKV`, `WebM`).
- **Social Media:** Anonymous-first public Instagram, Threads, and Facebook extraction with guided optional cookie import (Windows DPAPI-encrypted, isolated from YouTube profiles).
- **Bulk Import & Telegram Exports:** Reads `.zip`, HTML, JSON, CSV, TXT, and pasted text directly in memory without executing scripts.
- **Universal Downloader & Local Converter:** Direct HTTP/HTTPS downloads with SSRF guards and `Range` resume, webpage resource extraction, non-DRM HLS/M3U8 downloads, and offline format conversion.
- **Unified Downloads, Failed & Music Library:** Single normalized activity view, failure/attention diagnostics, and local library management.

## Documentation & Wiki

- **GitHub Wiki:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki
- **Repository Wiki Source:** [docs/wiki/Home.md](docs/wiki/Home.md)
- **Guides:** [Device Connect Protocol](docs/device-connect-protocol.md) · [User Guide](USER_GUIDE.md) · [Installation](INSTALLATION.md) · [Settings](SETTINGS.md) · [Architecture](ARCHITECTURE.md) · [Building](BUILDING.md) · [Releases](docs/RELEASING.md) · [Troubleshooting](TROUBLESHOOTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## Citation

GitHub-native citation metadata is provided in [CITATION.cff](CITATION.cff) (Citation File Format 1.2.0).

## License & Third-Party Notices

Original source code, documentation, and assets are licensed under the custom **MIT Attribution License (Intense Softwares)** (`LicenseRef-IntenseSoftwares-MIT-Attribution`) — see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). Third-party libraries and external binaries retain their own licenses — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

*Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, private-account restrictions, or anti-bot checks.*
