<div align="center">

<img src="public/imd-icon.svg" width="84" height="84" alt="Intense Media Downloader logo">

# Intense Media Downloader

**Free, open-source media downloader and local converter for Windows and Android.**  
No ads · No telemetry · No accounts · Built by **Parijat Das, Intense Softwares**

<p>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe"><img src="docs/assets/buttons/download-windows.svg" width="212" height="60" alt="Download for Windows — Installer (.exe)"></a>
  &nbsp;
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip"><img src="docs/assets/buttons/windows-portable.svg" width="212" height="60" alt="Windows Portable — No Install (.zip)"></a>
  &nbsp;
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk"><img src="docs/assets/buttons/android-uncensored.svg" width="212" height="60" alt="Android Uncensored + — Download APK"></a>
  &nbsp;
  <a href="https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader"><img src="docs/assets/buttons/android-play-store.svg" width="212" height="60" alt="Android Play Store — Testing Access"></a>
</p>

<p>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest"><strong>Latest Release (v7.1.0)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/">Product Website</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki">Wiki Docs</a>
  &nbsp;·&nbsp;
  <a href="https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/">Privacy Policy</a>
  &nbsp;·&nbsp;
  <a href="https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/">Terms of Use</a>
</p>

<p>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest"><img src="https://img.shields.io/github/v/release/IntenseSoftwares/IntenseMediaDownloader?style=flat-square&color=4f76ff" alt="Latest Release"></a>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases"><img src="https://img.shields.io/github/downloads/IntenseSoftwares/IntenseMediaDownloader/total?style=flat-square&color=38bdf8" alt="GitHub Downloads"></a>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/stargazers"><img src="https://img.shields.io/github/stars/IntenseSoftwares/IntenseMediaDownloader?style=flat-square&color=818cf8" alt="GitHub Stars"></a>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/IntenseSoftwares/IntenseMediaDownloader/release.yml?branch=main&style=flat-square&label=build" alt="Release Workflow"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT%20Attribution-22c55e?style=flat-square" alt="License"></a>
  <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/"><img src="https://hits.sh/github.com/IntenseSoftwares/IntenseMediaDownloader.svg?style=flat-square&label=views&color=3159cf" alt="External views counter"></a>
</p>

<br>

<img src="docs/assets/imd-readme-hero.svg" alt="Intense Media Downloader v7.1.0 — Abstract Liquid Glass ecosystem illustration" width="100%">

</div>

---

<h2 align="center">Editions at a Glance</h2>

<p align="center">
  <img src="public/imd-icon.svg" width="32" height="32" alt="Base IMD icon" align="absmiddle">
  &nbsp;<strong>Intense Media Downloader</strong> (Windows &amp; Play Store)
  &nbsp;&nbsp;&nbsp;&nbsp;
  <img src="docs/assets/imd-plus-icon.svg" width="32" height="32" alt="IMD+ icon" align="absmiddle">
  &nbsp;<strong>Intense Media Downloader +</strong> (Android Uncensored)
</p>

| Edition | Platform & Package ID | Distribution | Key Capabilities |
| :--- | :--- | :--- | :--- |
| **Windows Desktop** | Windows 10 & 11 (x64)<br>`com.intensesoftwares.mediadownloader` | [Installer (`.exe`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe) · [Portable (`.zip`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip) | Full Tauri 2 / Rust / Svelte 5 app: Spotify lookup, YouTube / YouTube Music, Audio **Direct Download**, public Instagram / Facebook / Threads / X + additional compatible public media pages, bulk Telegram imports, direct HTTP/HTTPS & HLS, local converter, Music Library, **Liquid Glass** & High Contrast themes, one-click tool setup/updates, taskbar progress, tray & single-instance handoff, footer resource metrics, Settings Search, signed quiet auto-updates, native notification sounds, and Device Connect. |
| **Intense Media Downloader +**<br>*(Android Uncensored)* | Android 8.0+ (API 26–35)<br>`com.intensesoftwares.intensemediadownloader.uncensored` | [APK (GitHub Releases)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk) *(CI-built)* | Native Jetpack Compose app with **`IMD+`** icon, saving to public `Download/IMD/`. Includes `youtubedl-android` (`yt-dlp` + FFmpeg), Spotify lookup, Audio **Direct Download** (exact URL, `--no-playlist`), direct/M3U8 downloads, bulk export parsing, offline converter, audio-only Music Library scan, **Liquid Glass** theme, custom notification sounds, and Device Connect. |
| **Intense Media Downloader**<br>*(Android Play Store)* | Android 8.0+ (API 26–36)<br>`com.intensesoftwares.intensemediadownloader` | [Google Play Testing Access](#android-play-store-intense-media-downloader) *(manual Android Studio builds — never built in CI)* | Full-parity Android edition with minimal one-input UX, full queue/history/pause/resume/retry, `yt-dlp` + FFmpeg, Spotify lookup, Audio **Direct Download** (exact URL, `--no-playlist`), bulk imports, offline tools, **Liquid Glass** theme, notifications, occasional Google Play In-App Review prompts, and background-capable Device Connect. |

<p align="center">
  <sub>Verify downloads with <code>SHA256SUMS.txt</code> (Windows) and <code>SHA256SUMS-Android-Uncensored-Plus.txt</code> (Android Uncensored +) on the <a href="https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest">Latest Release</a>.</sub>
</p>

---

## Quick Install

### Windows (10 / 11, 64-bit)

1. Download the **[NSIS Installer (`.exe`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe)** (per-user install, signed in-app auto-updates) or **[Portable ZIP](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip)**.
2. Run the installer or extract the ZIP and open `intense-media-downloader.exe`.
3. Complete the **Set up your download tools** panel right after the welcome tutorial (or use the inline one-click update banners on any page) to verify **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** report **Ready**.

### Android Uncensored (`Intense Media Downloader +` APK)

1. Download **[`Intense-Media-Downloader-Plus-Android-Uncensored.apk`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Plus-Android-Uncensored.apk)** (universal APK) or the smaller `arm64-v8a` split from [Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Allow unknown-app installation from your browser or file manager if prompted, then install.
3. Completed files save to **`Internal Storage/Download/IMD/`** (`YouTube`, `YouTube Music`, `Spotify`, `Instagram`, `Threads`, `Facebook`, `Universal`, `M3U8`, `Converted`).

> **APK shows "App not installed" when updating?**  
> Uncensored v7.0.2+ enforces fail-closed persistent publisher signing in CI (`ANDROID_KEYSTORE_*` secrets) and includes an in-app GitHub Releases updater that verifies SHA-256 and signing certificate match before offering installation. If upgrading from an older debug-signed pre-v7.0.2 APK whose key differs, uninstall that earlier build once before installing the production-signed release. See [TROUBLESHOOTING.md](TROUBLESHOOTING.md#android-uncensored-apk-installation-issues) for details.  
> Because v5.1.0+ gives Uncensored its own ID (`.uncensored`), it installs side by side with the Play Store edition.

### Android Play Store (`Intense Media Downloader`)

Published on Google Play! While testing access is active, follow these three steps to install:

1. **Join the Google Group:** https://groups.google.com/g/intensemediadownloader
2. **Register as a tester:** https://play.google.com/apps/testing/com.intensesoftwares.intensemediadownloader
3. **Wait about a minute, then open Google Play:** https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader

> Looking for more frequent updates on Android? Use the [Android Uncensored + APK](#android-uncensored-intense-media-downloader--apk) from GitHub Releases. Need desktop? Grab the [Windows Installer or Portable ZIP](#windows-10--11-64-bit).

To build from source, open `Android/PlayStore/` directly in Android Studio (`compileSdk/targetSdk 36`, JDK 17/21), configure a local `keystore.properties` (or `IMD_PLAYSTORE_*` env vars), and run `.\build-release.ps1 -RequireSigning`. See [PLAY_STORE_RELEASE_CHECKLIST.md](Android/PlayStore/PLAY_STORE_RELEASE_CHECKLIST.md).

### Microsoft Store MSIX Capture Installer (Windows)

Starting with `v7.0.0`, MSI packages are no longer generated or published. Each GitHub Release attaches a separate Store-mode NSIS capture installer (`Intense-Media-Downloader-<version>-Windows-x64-MSIX-Capture-setup.exe`) built with `--features microsoft-store` (GitHub self-updates disabled) as an input to Microsoft's **MSIX Packaging Tool** on a clean Windows VM. Microsoft Store applies production MSIX signing after certification. **Normal GitHub Windows users should use the NSIS installer or Portable ZIP above.** See [docs/MICROSOFT_STORE_BUILD.md](docs/MICROSOFT_STORE_BUILD.md).

---

## Core Capabilities

- **Liquid Glass Theme (All Editions):** Translucent layered theme alongside **System**, **Light**, and **Dark**, with accessible high-contrast / non-blur fallbacks (plus 3 accents on Windows).
- **Clean Edition Branding:** Base dot-free `IMD` mark on Windows, Play Store, and the website; dedicated integrated `IMD+` vector adaptive icon on Android Uncensored +.
- **Universal One-Input Workflow (Play Store):** Minimal 5-tab layout (**Home**, **Queue**, **Tools**, **Connect**, **Settings**). Paste a link, tap **Download**, and let the app inspect, route, pause/resume, manage history, and save to `Download/IntenseMediaDownloader/` (or app storage) without broad storage permissions.
- **Music, Video, Social & Universal Galleries (Windows & Uncensored +):** Spotify public metadata matching, YouTube Music native collection resolution, public Instagram, Facebook, Threads, and X (**All Posts & Reposts**, **Media Tab Only**, and **Single Post** modes with raised safe discovery caps, adaptive per-host concurrency, live multi-select media-type filters across batches, click-card selection, repost/quote support, and browser-based sign-in), plus Universal public MP4/media gallery extraction and Pixiv single-work multi-page / artist gallery support with encrypted local cookie sessions, rich result filtering/sorting, and optional metadata sidecars.
- **Per-Device Resource Profiles & Settings UX (v7.1.0):** Choose **Battery Saver**, **Balanced**, **Performance**, **Maximum Throughput**, or **Custom** per device (never synced cross-device) with real concurrency, chunking, cache, DB batching, and polling limits plus an optional first-launch / upgrade picker. Settings show real-time **Unsaved changes / Saving… / Saved** states beside Save Settings, default lossy image quality is **100** (preserving existing saved values on upgrade and never re-encoding originals), and selection/tap targets are enlarged and accessible across Windows and Android.
- **Large-Queue Performance & Background Execution (Windows):** Native Rust workers independent of WebView visibility, O(1) SQLite transitions, coalesced progress batches, virtualized large queue lists, truthful discovery counts, monotonic EWMA speed/ETA, native `ITaskbarList3` taskbar progress, close-to-tray + single-instance window restore, and live whole-app footer RAM (working set + private bytes), CPU%, and aggregate transfer speed with a **Metrics details** popover.
- **One-Click Dependencies, Settings Search & Accessibility:** Post-tutorial download-tools setup panel, inline page update banners (including outdated `yt-dlp` >90 days), quiet per-user GitHub auto-updates relaunching in the foreground, throttled anti-spam notifications with quiet hours, rounded dropdowns across all themes, Settings Search, High Contrast / `forced-colors`, reduced motion, and UI scaling.
- **Direct HTTPS, Non-DRM HLS & Bulk Import:** SSRF-guarded HTTPS downloads and finite non-DRM HLS across all editions (byte-range + separate non-DRM audio muxing on Play Store); in-memory `.zip`, HTML, JSON, CSV, TXT link import without executing scripts.
- **Local Converters:** 100% offline conversion — full desktop suite on Windows, bundled FFmpeg + image/archive tools on Uncensored +, and zero-binary Android codec (`M4A`, `WAV`, `MP4`) + image (`PNG`, `JPG`, `WebP`) + archive (`ZIP`, `TAR.GZ`) tools on Play Store.
- **Device Connect (`IMD-DC-v1`, Local Wi-Fi):** Off by default. Zero-cloud LAN pairing via Argon2id PIN hashing, X25519 + Ed25519 handshake, 6-digit verification code, and ChaCha20-Poly1305 encryption. Receivers always re-classify URLs locally.
- **Notifications & Custom Sounds:** Native Windows `rodio` audio playback and Android 8+ Notification Channels with 4 built-in chimes, custom audio import, and volume preview.

---

## Documentation & Legal

<div align="center">

[Product Website](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/) ·
[Wiki](https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki) ·
[Privacy Policy](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/) ·
[Terms of Use](https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/) ·
[Support Hub](https://intensesoftwares.github.io/IntenseSoftwares/support/#intense-media-downloader)

[Protocol](docs/device-connect-protocol.md) ·
[User Guide](USER_GUIDE.md) ·
[Architecture](ARCHITECTURE.md) ·
[Building](BUILDING.md) ·
[Releases](docs/RELEASING.md) ·
[Microsoft Store MSIX Guide](docs/MICROSOFT_STORE_BUILD.md) ·
[Troubleshooting](TROUBLESHOOTING.md) ·
[Security](SECURITY.md) ·
[Changelog](CHANGELOG.md)

</div>

---

<p align="center">
  <sub>Citation: <a href="CITATION.cff">CITATION.cff</a> (CFF 1.2.0) &nbsp;·&nbsp; License: <a href="LICENSE">MIT Attribution License</a> (<a href="NOTICE.md">NOTICE.md</a> · <a href="THIRD_PARTY_NOTICES.md">Third-Party Notices</a>)<br>
  The <code>views</code> badge uses <a href="https://hits.sh">hits.sh</a> (an external counter, not GitHub's official traffic analytics).<br>
  Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, private accounts, or anti-bot checks.</sub>
</p>
