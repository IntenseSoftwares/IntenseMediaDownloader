# Intense Media Downloader

<p align="center">
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe"><img src="docs/assets/buttons/download-windows.svg" width="206" height="59" alt="Download for Windows — Installer (.exe)"></a>&nbsp;
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip"><img src="docs/assets/buttons/windows-portable.svg" width="206" height="59" alt="Windows Portable — No Install (.zip)"></a>&nbsp;
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk"><img src="docs/assets/buttons/android-uncensored.svg" width="206" height="59" alt="Android Uncensored + — Download APK"></a>&nbsp;
  <a href="https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/#downloads"><img src="docs/assets/buttons/android-play-store.svg" width="206" height="59" alt="Android Play Store — Coming Soon · Info and Policy"></a>
</p>

<p align="center">
  <sub><a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest"><strong>Latest Release (v5.1.0)</strong></a> &nbsp;·&nbsp; <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases">All Releases</a> &nbsp;·&nbsp; <a href="https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/">Product Website</a> &nbsp;·&nbsp; <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki">Wiki Docs</a> &nbsp;·&nbsp; <a href="https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/">Play Store Privacy Policy</a></sub>
</p>

<p align="center">
  <img src="docs/assets/imd-readme-hero.svg" alt="Intense Media Downloader v5.1.0 — Abstract Liquid Glass illustration of the Windows desktop and Android mobile ecosystem connected via local Wi-Fi Device Connect" width="100%">
</p>

[![Latest Release](https://img.shields.io/github/v/release/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
[![GitHub Downloads](https://img.shields.io/github/downloads/IntenseSoftwares/IntenseMediaDownloader/total)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases)
[![GitHub Stars](https://img.shields.io/github/stars/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/stargazers)
[![Top Language](https://img.shields.io/github/languages/top/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader)
[![Languages](https://img.shields.io/github/languages/count/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader)
[![Release Workflow](https://img.shields.io/github/actions/workflow/status/IntenseSoftwares/IntenseMediaDownloader/release.yml?branch=main&label=release)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/actions/workflows/release.yml)
[![License](https://img.shields.io/badge/license-MIT%20Attribution-blue)](LICENSE)
[![Citation](https://img.shields.io/badge/citation-CFF%201.2.0-lightgrey)](CITATION.cff)
[![Profile Views (external)](https://hits.sh/github.com/IntenseSoftwares/IntenseMediaDownloader.svg?label=views&color=3159cf)](https://hits.sh/github.com/IntenseSoftwares/IntenseMediaDownloader/)

> **Free, open-source Windows and Android media downloader ecosystem — no ads, no telemetry, no accounts.** Built by **Parijat Das, Intense Softwares**.  
> **Current release:** `v5.1.0` — New translucent **Liquid Glass** theme across all three editions (with accessible non-blur fallbacks), distinct Android Uncensored (`+`) package ID, upgraded Play Store app UI with completed downloads & legal links, public Play Store Privacy Policy & Terms pages, and refreshed ecosystem documentation.

---

## Which Edition Should I Download?

| Edition | Platform & ID | Distribution | Capabilities |
|---|---|---|---|
| **Windows Desktop** | Windows 10 & 11 (x64)<br>`com.intensesoftwares.mediadownloader` | [Installer (`.exe`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe) · [Portable (`.zip`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip) | Full Tauri 2 / Rust / Svelte 5 desktop app with Spotify, YouTube Music, YouTube, public Instagram/Threads/Facebook, bulk Telegram imports, direct HTTP/HLS, local converter, Music Library, **Liquid Glass** theme, signed auto-updates, native notification sounds, and Device Connect. |
| **Intense Media Downloader +** *(Android Uncensored)* | Android 8.0+ (API 26+)<br>`com.intensesoftwares.intensemediadownloader.uncensored` | [APK (GitHub Releases)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk) *(CI-built)* | Full-featured native Jetpack Compose app saving to public `Download/IMD/`, with `youtubedl-android` (`yt-dlp` + FFmpeg), Spotify public lookup, direct/M3U8 downloads, bulk export parsing, offline converter, audio-only Music Library scan, **Liquid Glass** theme, notification channels/custom sounds, and Device Connect. |
| **Intense Media Downloader** *(Android Play Store)* | Android 8.0+ (API 26+)<br>`com.intensesoftwares.intensemediadownloader` | Source-only (`Android/PlayStore/`) — **not yet published on Google Play** | Separate compliant edition for publicly accessible **HTTPS** files and **finite non-DRM HLS** streams, completed download management, **Liquid Glass** theme, notifications, in-app legal links, and optional local Wi-Fi link forwarding to Windows. **Never built by GitHub Actions.** |

> **Checksum verification:** Download `SHA256SUMS.txt` (Windows) and `SHA256SUMS-Android-Uncensored-Plus.txt` (Android Uncensored +) from the [Latest Release](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest). Avoid "Source code (zip)" unless building from source.

---

## Quick Install

### Windows (10 / 11, 64-bit)

1. Download **[`Intense-Media-Downloader-Windows-x64-setup.exe`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe)** (recommended per-user installer with signed in-app updates) or **[`Intense-Media-Downloader-Windows-x64-Portable.zip`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip)**.
2. Run the installer (no admin prompt required) or extract the ZIP and launch `intense-media-downloader.exe`.
3. Open **Settings → Updates & Dependencies** and confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** report **Ready**.

### Android Uncensored (`Intense Media Downloader +` APK)

1. Download **[`Intense-Media-Downloader-Plus-Android-Uncensored.apk`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk)** (or the versioned/`arm64-v8a` APK from [Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)).
2. Install the APK on your Android 8.0+ phone and allow unknown-app installation from your browser/file manager if prompted.
3. Open **Intense Media Downloader +**. Completed files are saved to **`Internal Storage/Download/IMD/`** (`YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, and `Converted`).

> **Upgrading from v5.0.x?** Because v5.1.0 assigns Android Uncensored its dedicated package ID (`com.intensesoftwares.intensemediadownloader.uncensored`), it installs side-by-side cleanly with the Play Store edition (`com.intensesoftwares.intensemediadownloader`) without conflict.

### Android Play Store (`Intense Media Downloader`)

Not yet published on Google Play. Developers can open `Android/PlayStore/` directly in Android Studio, copy `keystore.properties.example` to `keystore.properties` (gitignored), configure their upload key, and run `.\build-release.ps1 -RequireSigning`. See [Android/PlayStore/PLAY_STORE_RELEASE_CHECKLIST.md](Android/PlayStore/PLAY_STORE_RELEASE_CHECKLIST.md).

---

## Highlights in v5.1.0

- **Liquid Glass Theme (Windows + Both Android Editions):** New selectable translucent theme alongside **System**, **Light**, and **Dark**. Features layered atmospheric backdrops, frosted glass surfaces, fine specular borders, crisp typography, and restrained shadows:
  - **Windows:** Lightweight `backdrop-filter` blur only on structural panels/chrome (not table cells), paired with automatic `@supports` and `prefers-reduced-transparency` high-contrast fallbacks. Works with all 3 accents (**Intense Indigo**, **Neutral Slate**, **Emerald**).
  - **Android (Uncensored & Play Store):** Seamless layered radial `Canvas` backdrop with frosted translucent surfaces and specular hairline borders (`API 31+` higher translucency with an automatic higher-opacity fallback on Android 8–11).
- **Separated Android Application IDs:**
  - Android Uncensored (`+`): `com.intensesoftwares.intensemediadownloader.uncensored` (`5.1.0` / `50100`)
  - Android Play Store: `com.intensesoftwares.intensemediadownloader` (`5.1.0` / `50100`)
- **Upgraded Play Store App (`Intense Media Downloader`):** Polished 4-tab layout (**Link**, **Downloads**, **Connect**, **Settings**), completed-file list & details dialog with zero-permission `FileProvider` **Open / Share / Delete**, full notification/sound preferences, **Privacy Policy** & **Terms and Conditions** links in Settings, and finite non-DRM HLS downloading with unit tests.
- **Public Play Store Legal Pages:**
  - Privacy Policy: https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/
  - Terms & Conditions: https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms-and-conditions/

---

## Core Capabilities

- **Music & Video (Windows & Android Uncensored +):** Spotify tracks/albums/playlists via public metadata matching; YouTube Music InnerTube collection resolution & standalone Songs-filter matching; Video mode (`MP4`, `MKV`, `WebM`).
- **Social Media (Windows & Android Uncensored +):** Anonymous-first public Instagram, Threads, and Facebook extraction; optional DPAPI-encrypted cookie import on Windows (strictly isolated from YouTube profiles).
- **Bulk Import & Telegram Exports (Windows & Android Uncensored +):** In-memory `.zip`, HTML, JSON, CSV, TXT, and pasted text parsing without executing scripts.
- **Direct HTTPS & Non-DRM HLS:** Safe SSRF-guarded HTTPS downloads across all editions. Play Store edition supports finite non-DRM HTTPS HLS playlists (rejects live, encrypted/DRM, byte-range, and external-audio streams).
- **Device Connect (`IMD-DC-v1`, Local Wi-Fi):** Off by default. Zero-cloud pairing using Argon2id PIN hashing, X25519 + Ed25519 handshake, 6-digit SAS code confirmation, and ChaCha20-Poly1305 encryption. Optional auto-accept controls (default OFF) on Windows and Android Uncensored +. Receiver always re-classifies URLs locally.
- **Notifications & Custom Sounds:** Windows native non-blocking `rodio` audio engine (4 built-in chimes + custom audio import, `0–100%` volume); Android 8+ Notification Channels respecting system settings.

---

## Legal, Privacy & Documentation

- **Product Website:** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/
- **Play Store Privacy Policy:** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/
- **Play Store Terms & Conditions:** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms-and-conditions/
- **Windows Privacy & Terms:** [Privacy](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/) · [Terms](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/)
- **GitHub Wiki:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki ([source](docs/wiki/Home.md))
- **Guides:** [Device Connect Protocol](docs/device-connect-protocol.md) · [User Guide](USER_GUIDE.md) · [Installation](INSTALLATION.md) · [Settings](SETTINGS.md) · [Architecture](ARCHITECTURE.md) · [Building](BUILDING.md) · [Releases](docs/RELEASING.md) · [Troubleshooting](TROUBLESHOOTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

> *Note on the views badge:* GitHub's official traffic analytics are private; the `views` badge above uses `hits.sh`, an externally hosted counter, and does **not** represent GitHub's official traffic analytics.

## Citation & License

Citation metadata is in [CITATION.cff](CITATION.cff) (CFF 1.2.0). Original source code, docs, and assets are licensed under the **MIT Attribution License (Intense Softwares)** — see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). Third-party libraries retain their own licenses — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

*Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, private-account restrictions, or anti-bot checks.*
