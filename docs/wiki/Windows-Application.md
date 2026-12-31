# Windows Application

Intense Media Downloader for Windows is a free, open-source desktop application built with **Tauri 2**, **Rust**, and **Svelte 5** for Windows 10 and Windows 11 (x64).

## Download & Install

1. Visit the [Latest Release](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Download `Intense-Media-Downloader-Windows-x64-setup.exe` (recommended per-user installer with signed in-app auto-updates) or `Intense-Media-Downloader-Windows-x64-Portable.zip`.
3. Run the installer or extract the portable ZIP and open `intense-media-downloader.exe`.
4. Confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** show **Ready** in **Settings → Updates & Dependencies**.

## Capabilities

- **Music & Video:** Spotify metadata matching, native YouTube Music InnerTube collections, standalone YouTube Aeri-style Songs-filter resolver, and full video mode (`MP4`, `MKV`, `WebM`).
- **Social Media:** Public Instagram, Threads, and Facebook extraction with optional DPAPI-encrypted cookie import.
- **Bulk Import:** Telegram `.zip`, HTML, JSON, CSV, TXT, and pasted text link extraction.
- **Universal Downloader & Local Converter:** Direct HTTP/HTTPS downloads with SSRF guards and `Range` resume, webpage resource inspection, non-DRM HLS/M3U8, and offline format conversion.
- **Device Connect:** Local Wi-Fi pairing and encrypted queue transfers with Windows and Android IMD devices.
- **Notifications & Native Audio:** Configurable per-event notifications with a dedicated non-blocking `rodio` background audio thread.
- **Appearance & Liquid Glass:** System, Light, Dark, and translucent **Liquid Glass** modes across Intense Indigo, Neutral Slate, and Emerald accents, with WCAG 2.1 AA contrast (`>= 4.5:1`), `forced-colors: active` Windows Contrast Theme support, keyboard focus trapping in dialogs, skip-to-content navigation, and screen-reader ARIA landmarks/live regions.
- **Cross-Edition Access:** **Settings → About & Privacy** includes links to install the Android Google Play edition (Group → Opt-in → Play Store).
- **Microsoft Store Submission MSI:** Each `v6.0.0+` release also attaches an offline-WebView2 MSI (`-UNSIGNED.msi` until Authenticode signing secrets are configured) built with `--features microsoft-store` so Store-distributed builds rely on Microsoft Store updates. Normal GitHub users should install the NSIS `.exe` or Portable `.zip`.

All user data stays locally in `%APPDATA%\Intense Media Downloader`.
