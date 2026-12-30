# Third-Party Notices

Intense Media Downloader incorporates the open-source libraries listed below. Original application source, branding, and documentation are licensed under the MIT License (see [LICENSE](LICENSE)).

## External Tools (Downloaded & Managed Separately — Not Linked or Bundled in Source)

- **yt-dlp** — The Unlicense — https://github.com/yt-dlp/yt-dlp
- **Deno** — MIT License — https://github.com/denoland/deno
- **FFmpeg / FFprobe** — LGPL 2.1+ / GPL 2+ depending on build (e.g., BtbN GPL or Gyan.dev builds) — https://ffmpeg.org

> FFmpeg builds distributed with GPL encoders (such as `libx264`) are governed by the GPL. Users and redistributors should review the license accompanying whichever FFmpeg binary they install or distribute.

## Frontend Libraries

- **Svelte** — MIT License
- **Vite** — MIT License
- **TypeScript** — Apache-2.0 License
- **@tauri-apps/api** — Apache-2.0 / MIT
- **@tauri-apps/plugin-dialog** — Apache-2.0 / MIT
- **@tauri-apps/plugin-notification** — Apache-2.0 / MIT
- **@tauri-apps/plugin-process** — Apache-2.0 / MIT
- **@tauri-apps/plugin-updater** — Apache-2.0 / MIT

## Core Rust Crates

- **tauri**, **tauri-plugin-dialog**, **tauri-plugin-notification**, **tauri-plugin-process**, **tauri-plugin-updater** — Apache-2.0 / MIT
- **tokio**, **futures-util**, **async-trait** — MIT / Apache-2.0
- **reqwest** (with **rustls**) — MIT / Apache-2.0
- **serde**, **serde_json**, **csv**, **uuid**, **chrono**, **base64** — MIT / Apache-2.0
- **rusqlite** (bundled SQLite — Public Domain) — MIT
- **scraper** — ISC License
- **regex**, **once_cell**, **unicode-normalization**, **strsim** — MIT / Apache-2.0
- **sha2**, **hex** — MIT / Apache-2.0
- **image**, **ico** — MIT / Apache-2.0
- **resvg**, **usvg**, **tiny-skia**, **svg2pdf** — Apache-2.0 / MIT
- **tar**, **flate2**, **bzip2** (`libbz2-rs-sys`), **lzma-rs** — MIT / Apache-2.0
- **pulldown-cmark** — MIT
- **lofty** — MIT / Apache-2.0
- **zip**, **walkdir**, **dirs**, **tracing**, **tracing-subscriber**, **thiserror**, **anyhow**, **tempfile**, **windows-sys** — MIT / Apache-2.0

## Optional External Conversion Engines (Detected Only — Never Bundled or Auto-Installed)

- **libvips** — LGPL-2.1+ — https://www.libvips.org/
- **Pandoc** — GPL-2.0+ — https://pandoc.org/
- **LibreOffice** — MPL-2.0 — https://www.libreoffice.org/
- **7-Zip** — LGPL-2.1+ (with unRAR restriction) — https://www.7-zip.org/

## Social Media API & Design References (No Third-Party Python Extractors Bundled)

- **Meta Tokenless oEmbed APIs** (Instagram, Threads, Facebook oEmbed Post & Video — public preview metadata only, respecting the documented 1,000 requests/endpoint/hour limit) — https://developers.facebook.com/docs/graph-api/reference/oembed-post/ and https://developers.facebook.com/docs/graph-api/reference/oembed-video/
- **Instaloader** (data model reference only for `Post` / `PostSidecarNode` carousel structures; MIT License — no Python dependency or code bundled) — https://instaloader.github.io/as-module.html
- **gallery-dl** (evaluated as reference only; **NOT bundled or redistributed** due to GPL-2.0-only licensing) — https://github.com/mikf/gallery-dl
- **Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`)** — Microsoft Windows platform API accessed via `windows-sys` (`Win32_Security_Cryptography`).

© 2026 Intense Softwares.
