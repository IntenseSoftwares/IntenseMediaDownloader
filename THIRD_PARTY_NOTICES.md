# Third-Party Notices

Intense Media Downloader's original source code, documentation, and branding are
licensed under the custom **MIT Attribution License (Intense Softwares)** (see
[LICENSE](LICENSE) and [NOTICE.md](NOTICE.md)). Third-party dependencies, external
binaries, and reference projects retain their own licenses and copyrights.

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

## Optional External Tools (Detected Only — Never Bundled, Auto-Installed, or Copied)

- **gallery-dl** — GPL-2.0-only — https://github.com/mikf/gallery-dl (invoked only if already installed by the user on `PATH`, strictly as a separate CLI subprocess for public Instagram/Facebook fallback metadata inspection)
- **libvips** — LGPL-2.1+ — https://www.libvips.org/
- **Pandoc** — GPL-2.0+ — https://pandoc.org/
- **LibreOffice** — MPL-2.0 — https://www.libreoffice.org/
- **7-Zip** — LGPL-2.1+ (with unRAR restriction) — https://www.7-zip.org/

## Technical & Architectural References (No Source Code Copied or Bundled)

The following projects were studied as technical and architectural references while independently implementing Intense Media Downloader's Rust social media extraction pipeline. **No source code from these projects was copied into Intense Media Downloader**, and no Python runtime or third-party extractor library is bundled.

| Project | License | Repository | How It Was Used |
|---|---|---|---|
| **Arroxy** | AGPL-3.0-or-later | https://github.com/Arroxy/Arroxy | Architectural reference only (ordered downloader fallbacks, isolated `yt-dlp` flags `--ignore-config` / `--no-plugin-dirs` / `--no-update` / `--no-remote-components`, omitting `--no-playlist` for Instagram carousel enumeration, `--ignore-no-formats-error` behavior for Instagram image entries, `gallery-dl` JSONL & exit-bitmask classification, and Facebook `data.node_v2` story isolation). **No code copied.** |
| **OmniGet** | GPL-3.0 | https://github.com/tonhowtf/omniget | Behavioral reference only (separation of preview vs. original media, browser `Sec-Fetch-*` navigation headers, Instagram `/p/{code}/embed/captioned/` `contextJSON` inspection, Threads `<script data-sjs>` payload structure). **No code copied.** |
| **instagrapi** | MIT | https://github.com/subzeroid/instagrapi | Technical reference only (Instagram shortcode-to-media-ID encoding, GraphQL/sidecar data model fields, `video_versions` / `image_versions2` shapes, and error taxonomy). **No code copied; no Python dependency added.** |
| **Youwee** | MIT | https://github.com/vanloctech/youwee | Architectural reference only (external `gallery-dl` CLI detection/JSON-output invocation patterns and cookie/error handling UX). **No code copied.** |
| **Instaloader** | MIT | https://instaloader.github.io/as-module.html | Data-model reference only (`Post` / `PostSidecarNode` carousel representation). **No code copied; no Python dependency added.** |
| **Aeri** | GPL-3.0-only | https://github.com/grapedjuice/aeri | API-behavior & matching reference only (dynamic `WEB_REMIX` client version & `visitorData` retrieval, `navigation/resolve_url` target resolution, native artist/paginated-release/album/playlist InnerTube parsing, Android VR `album_queue` song replacement, verified Songs filter params, continuation parsing, missing-MVT Songs-filter distinction, `SOCS=CAISAiAD` consent cookie, and order-independent `same_song` / `qualifiers_agree` invariants). **Zero source code copied; no private proxy accessed.** |

## Platform APIs

- **Meta Tokenless oEmbed APIs** (`instagram_oembed`, `threads_oembed`, `oembed_post`, `oembed_video` — public preview metadata only, respecting the documented 1,000 requests/endpoint/hour limit) — https://developers.facebook.com/docs/graph-api/reference/oembed-post/ and https://developers.facebook.com/docs/graph-api/reference/oembed-video/
- **Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`), CNG (`BCryptDecrypt` AES-GCM), and ToolHelp (`CreateToolhelp32Snapshot`)** — Microsoft Windows platform APIs accessed via `windows-sys` (`Win32_Security_Cryptography`, `Win32_System_Diagnostics_ToolHelp`).
- **Get cookies.txt LOCALLY** (recommended manual export extension, linked only — not bundled or affiliated with Intense Softwares) — https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc

© 2026 Parijat Das, Intense Softwares.
