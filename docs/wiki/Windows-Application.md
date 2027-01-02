# Windows Application

Intense Media Downloader for Windows is a free, open-source desktop application built with **Tauri 2**, **Rust**, and **Svelte 5** for Windows 10 and Windows 11 (x64).

## Download & Install

1. Visit the [Latest Release](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Download `Intense-Media-Downloader-Windows-x64-setup.exe` (recommended per-user installer with signed in-app auto-updates) or `Intense-Media-Downloader-Windows-x64-Portable.zip`.
3. Run the installer or extract the portable ZIP and open `intense-media-downloader.exe`.
4. Confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** show **Ready** in **Settings → Updates & Dependencies**.

## Capabilities

- **Music & Video:** Spotify metadata matching, native YouTube Music InnerTube collections, standalone YouTube Aeri-style Songs-filter resolver, and full video mode (`MP4`, `MKV`, `WebM`).
- **Social Media:** Public Instagram, Threads, Facebook, and X extraction (**All Posts & Reposts**, **Media Tab Only**, **Single Post**) with live multi-select media-type filter strips, raised safe discovery caps, adaptive per-host concurrency, and optional DPAPI-encrypted cookie import (including `X` and `Pixiv` scopes).
- **Bulk Import:** Telegram `.zip`, HTML, JSON, CSV, TXT, and pasted text link extraction.
- **Universal Downloader & Local Converter:** Direct HTTP/HTTPS downloads with SSRF guards and `Range` resume, MP4/media gallery extraction (including JSON-LD, OpenGraph, `rel="next"` pagination), Pixiv single-work multi-page & paginated artist galleries, full filter/sort result table, non-DRM HLS/M3U8, and offline format conversion (default lossy image quality `100`).
- **Per-Device Resource Profiles & Settings UX:** **Battery Saver**, **Balanced**, **Performance**, **Maximum Throughput**, and **Custom** profiles tuned per device, plus **Unsaved changes / Saving… / Saved** status feedback beside **Save Settings** and larger accessible click/tap targets.
- **Device Connect:** Local Wi-Fi pairing and encrypted queue transfers with Windows and Android IMD devices.
- **Notifications & Native Audio:** Configurable per-event notifications with a dedicated non-blocking `rodio` background audio thread.
- **Appearance & Liquid Glass:** System, Light, Dark, and translucent **Liquid Glass** modes across Intense Indigo, Neutral Slate, and Emerald accents, with WCAG 2.1 AA contrast (`>= 4.5:1`), `forced-colors: active` Windows Contrast Theme support, keyboard focus trapping in dialogs, skip-to-content navigation, and screen-reader ARIA landmarks/live regions.
- **Cross-Edition Access:** **Settings → About & Privacy** includes links to install the Android Google Play edition (Group → Opt-in → Play Store).
- **Microsoft Store MSIX-Capture Installer:** Starting with `v7.0.0`, MSI packages are no longer generated. Each release attaches `Intense-Media-Downloader-<version>-Windows-x64-MSIX-Capture-setup.exe` built with `--features microsoft-store` (GitHub self-updates disabled) for input to Microsoft's MSIX Packaging Tool. Normal GitHub users should install the NSIS `.exe` or Portable `.zip`.

All user data stays locally in `%APPDATA%\Intense Media Downloader`.
