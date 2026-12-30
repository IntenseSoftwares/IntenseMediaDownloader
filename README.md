# Intense Media Downloader

[![Latest Release](https://img.shields.io/github/v/release/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
[![GitHub Downloads](https://img.shields.io/github/downloads/IntenseSoftwares/IntenseMediaDownloader/total)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases)
[![License](https://img.shields.io/badge/license-MIT%20Attribution-blue)](LICENSE)
[![Release Workflow](https://img.shields.io/github/actions/workflow/status/IntenseSoftwares/IntenseMediaDownloader/release.yml?branch=main&label=release)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/actions/workflows/release.yml)
[![Last Commit](https://img.shields.io/github/last-commit/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/commits/main)

Windows desktop application by **Parijat Das, Intense Softwares** for downloading and converting media from Spotify, YouTube Music, YouTube, Instagram, Threads, Facebook, Telegram chat exports, direct HTTP/HTTPS links, and HLS (`.m3u8`) streams — with unified download management and built-in guided tutorials. Built with Tauri 2, Rust, and Svelte 5.

**Current release:** `v4.2.0` — strict top-to-bottom detailed tutorials, strict official YouTube Music artwork eligibility (never uses ordinary video thumbnails as album covers), unified **Downloads** activity (**Active**, **Completed**, **All** — separate History page removed), consistent non-resizable theme-aware textareas, removal of unnecessary thumbnail `.sha256` sidecars, and comprehensive Wiki documentation.

## Documentation & Wiki

- **GitHub Wiki:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki
- **Repository Wiki Source (complete local reference):** [docs/wiki/Home.md](docs/wiki/Home.md)

## Download for Windows

No GitHub account, Rust, Node.js, or Python is required to run the app.

- **Latest Release Page:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest
- **Windows Installer (recommended):** [Download `Intense-Media-Downloader-Windows-x64-setup.exe`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe) — per-user NSIS installer (no administrator prompt), Start Menu shortcut, and signed in-app updates.
- **Portable ZIP:** [Download `Intense-Media-Downloader-Windows-x64-Portable.zip`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip) — extract to any folder and run `intense-media-downloader.exe`.

Do not download "Source code (zip)" unless you are building from source. Checksums (`SHA256SUMS.txt`) are attached to each release.

### Installation

1. Download and run `Intense-Media-Downloader-Windows-x64-setup.exe` (Windows 10 / 11, 64-bit), or extract the portable ZIP.
2. Open **Intense Media Downloader** and go to **Settings → Updates & Dependencies**.
3. Confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** report **Ready** (click **Install** for any missing tool).

### Updating

- **App updates:** Check **Settings → Updates & Dependencies** to download and install signed GitHub Releases (`latest.json`).
- **Media tool updates:** `yt-dlp`, `Deno`, `FFmpeg`, and `FFprobe` are updated separately in the same panel.

## Features

### Music & Video (Spotify, YouTube Music & YouTube)

- **Audio mode:** Zero-credential Spotify link resolution (tracks, albums, playlists, local JSON/CSV/M3U imports) and YouTube Music routing that prefers official Art Tracks (`MUSIC_VIDEO_TYPE_ATV`) with square 1:1 album artwork tagging and Windows folder icons for playlists and channel releases.
- **Video mode:** YouTube video inspection with real `yt-dlp` format selection and FFmpeg stream merging (`MP4`, `MKV`, `WebM`).

### Unified Downloads & Failed Management

- One normalized **`ActivityJob`** projection aggregates **Music & Video**, **Bulk Import**, **Social Media**, **Universal Downloader**, **Direct HTTP**, **M3U8/HLS**, and **Local Conversions** inside **Downloads** (**Active**, **Completed**, and **All** views, plus **Sessions & Batches**) and **Failed** without creating duplicate queues or a separate History page.
- Real-time event updates keep progress bars, sidebar badges, and the window title synchronized across every subsystem. Jobs move automatically from **Active** to **Completed** (or **Failed**) without duplication.
- Filter by category (Music, Video, Image, Document, Archive, Other), provider (Spotify, YouTube Music, YouTube, Instagram, Threads, Facebook, Universal, Direct, M3U8, Conversion), operation (Download, Convert, Download + Convert), status, and date.
- Retries route back to the owning specialized engine, preserving original URL, quality, format, destination, and conversion settings. Login-required and review-required items stay clearly separated from ordinary failures.
- Deleting activity or failure records never removes files on disk; deleting a file requires a separate confirmed action.

### Guided Onboarding & Per-Page Tutorials

- First-launch welcome prompt with **Start Tutorial** (complete 9-page guided tour matching top-to-bottom sidebar order) or **Skip for Now** (persisted in SQLite so it does not nag again on restart).
- Every page includes a contextual **Tutorial** button with a complete walkthrough ordered strictly from top to bottom, container-aware smooth scrolling clear of headers, non-overlapping tooltip positioning, and graceful skipping/explanation for conditional controls.
- **Settings → Tutorials & Help** lets users replay the full tour, launch any page tutorial, view completion progress, restart all tutorials, or reset the first-launch prompt.

### Social Media Downloader (Instagram, Threads, Facebook)

Resolves publicly accessible posts anonymously first through a layered extraction pipeline — no Meta login, API keys, or developer app is required for public content.

- **Instagram:** Reels, videos, photos, and mixed image/video carousels.
  1. Share/short-link redirect resolution (preserving exact shortcode casing).
  2. Public embed page (`/p/{code}/embed/captioned/`) with standard iframe navigation headers (`contextJSON` / `gql_data.shortcode_media`).
  3. Canonical public page (`/p/{code}/`) with standard document navigation headers (`og:video:secure_url`, inline JSON, error classification).
  4. Installed `yt-dlp` extractor (`--ignore-no-formats-error`, pairing video-only DASH formats with `+bestaudio` and extracting formatless carousel images).
  5. Optional user-installed `gallery-dl` CLI fallback (detected on `PATH` only; never bundled or auto-installed).
  6. Meta tokenless oEmbed API strictly for supplementary preview metadata (never treated as downloadable original media).
- **Threads:** Public video posts, image posts, carousels, and quoted/reposted inline media parsed from `<script data-sjs>` matched strictly by post `code`, plus Meta tokenless `threads_oembed` metadata fallback. Uses standard browser headers only (no Googlebot impersonation or unofficial plugins).
- **Facebook:** Reels, Watch videos, video posts, photo posts, shared posts, and multi-image albums parsed from `data.node_v2` (`Story`) payloads (ignoring `recent_posts`), `yt-dlp` for videos/Reels, optional user-installed `gallery-dl` fallback, and Meta tokenless `oembed_video` / `oembed_post` metadata fallback.
- **States & validation:** Pre-flight `HEAD` / `Range: bytes=0-0` checks reject HTML/JSON interstitials and generic logos before marking media **Download-ready**. Posts display explicit states: **Download-ready**, **Original media resolved**, **Preview only**, **Login required**, **Unsupported**, or **Media unavailable**.
- **Selection, conversion & queue:** Per-item checkboxes, resolution/variant selection, per-item format conversion, batch presets, **Download separately**, **Package together (ZIP)**, or **Combine compatible media** (PDF, contact sheet, animated GIF from 2+ images, FFmpeg video concat). All jobs run through the shared `JobScheduler` with automatic one-time permalink refresh on expired CDN links.
- **Auth & known limits:** Login prompts appear only on genuine login walls or private content (never HTTP 429 or parser failures). Optional cookie files are encrypted locally on Windows via DPAPI (`CryptProtectData`), never logged, and cleared via **Settings → Social Media**. Posts that are deleted, private, embedding-disabled, or hidden from logged-out visitors cannot be fetched anonymously. IMD does not bypass DRM, CAPTCHAs, 2FA, private accounts, or rate limits.

### Universal Bulk Import

- Imports Telegram Desktop export `.zip` archives (read in memory without extraction or script execution), extracted HTML folders (`messages.html`, `messages2.html`, ...), JSON exports (`result.json`), CSV/TXT/Markdown files, or pasted paragraphs.
- Extracts all valid HTTP/HTTPS URLs and Spotify URIs cleanly, preserving order, query parameters, underscores, and optional message dates.
- Classifies and routes every supported category: **Spotify / YouTube → Music & Video**, **Instagram / Threads / Facebook → Social Media**, **`.m3u8` → HLS Downloader**, **direct files → Universal Downloader**, and **other HTTP/HTTPS webpages → Universal URL inspection**.
- Deduplicates canonical URLs against active jobs and history, lets users preview metadata and select entries, and never lets one failed link block the rest of the batch.

### Universal Downloader & Converter

- Direct HTTP/HTTPS downloads (including extensionless files) with SSRF/private-network guards, `Content-Disposition` filename handling, magic-byte format detection, and `Range` resume.
- Webpage resource extraction via `scraper` (lists downloadable videos, audio, images, documents, and archives without executing scripts).
- Local batch and folder conversion using the shared capability registry:
  - Built-in Rust: raster images (`JPG`, `PNG`, `WebP`, `GIF`, `BMP`, `TIFF`, `ICO`), `SVG` rasterization (`resvg`) and vector `SVG → PDF` (`svg2pdf`), Markdown → sanitized HTML, archives (`ZIP`, `TAR`, `TAR.GZ`, `GZ`, `TAR.BZ2`, `BZ2`, `TAR.XZ`, `XZ`).
  - FFmpeg / FFprobe: audio/video remuxing (stream copy when compatible), transcoding, audio extraction, and 2-pass Video → GIF.
  - Optional user-installed engines (detected only): **libvips**, **Pandoc**, **LibreOffice**, and **7-Zip**.

### M3U8 / HLS Streams

- Parses HLS master and media `.m3u8` playlists with variant resolution/bandwidth selection, VOD vs. live detection, and FFmpeg-backed download/remuxing.
- Detects and refuses DRM/protected streams.

## Troubleshooting

- Confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** report **Ready** under **Settings → Updates & Dependencies**.
- Check **Settings → Advanced & Logs** for redacted diagnostic logs (cookies and signed query tokens are masked).
- See [TROUBLESHOOTING.md](TROUBLESHOOTING.md) for common Windows, social media, and dependency issues.

## Citation

Intense Media Downloader includes GitHub-native citation metadata in [CITATION.cff](CITATION.cff) (Citation File Format 1.2.0). Use GitHub's **Cite this repository** button on the repository sidebar to generate APA or BibTeX citations.

## License

Original source code, documentation, and assets are licensed under the custom **MIT Attribution License (Intense Softwares)** (`LicenseRef-IntenseSoftwares-MIT-Attribution`). See [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md).

Reusing copies or substantial portions of the original source requires crediting **Parijat Das, Intense Softwares**, linking to `https://github.com/IntenseSoftwares/IntenseMediaDownloader`, and retaining the copyright and license notices.

## Third-Party Notices

Third-party Rust crates, frontend packages, external binaries (`yt-dlp`, `Deno`, `FFmpeg`/`FFprobe`, optional `gallery-dl`/conversion tools), and studied reference projects retain their own licenses and copyrights. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Source, Contributing & Documentation

- **Repository:** https://github.com/IntenseSoftwares/IntenseMediaDownloader
- **Issues:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/issues
- **Website:** https://intensesoftwares.github.io/IntenseSoftwares/
- **Guides & Wiki:** [Wiki Home](docs/wiki/Home.md) · [User Guide](USER_GUIDE.md) · [Installation](INSTALLATION.md) · [Settings](SETTINGS.md) · [Architecture](ARCHITECTURE.md) · [Building](BUILDING.md) · [Releases & Signing](docs/RELEASING.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## Privacy

No telemetry, analytics, or cloud accounts. Settings, history, caches, logs, and optional DPAPI-encrypted cookie files stay local in `%APPDATA%\Intense Media Downloader`. Automatic clipboard watching is off by default and requires explicit user consent.

*Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, private-account restrictions, or anti-bot checks.*
