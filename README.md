# Intense Media Downloader

[![Latest Release](https://img.shields.io/github/v/release/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
[![GitHub Downloads](https://img.shields.io/github/downloads/IntenseSoftwares/IntenseMediaDownloader/total)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases)
[![License](https://img.shields.io/badge/license-MIT%20Attribution-blue)](LICENSE)
[![Release Workflow](https://img.shields.io/github/actions/workflow/status/IntenseSoftwares/IntenseMediaDownloader/release.yml?branch=main&label=release)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/actions/workflows/release.yml)
[![Last Commit](https://img.shields.io/github/last-commit/IntenseSoftwares/IntenseMediaDownloader)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/commits/main)

**Free, open-source Windows desktop application with no ads and no telemetry** by **Parijat Das, Intense Softwares** for downloading and converting media from Spotify, YouTube Music, YouTube, Instagram, Threads, Facebook, Telegram chat exports, direct HTTP/HTTPS links, and HLS (`.m3u8`) streams. Built with Tauri 2, Rust, and Svelte 5.

**Current release:** `v4.4.2` — Adds guided Instagram session import assistance with two methods: (1) recommended manual Netscape `cookies.txt` export using `Get cookies.txt LOCALLY` with step-by-step instructions and contextual recovery inside preview cards, and (2) consent-gated direct import from detected Chrome, Edge, Brave, and Firefox profiles (honestly reporting Chrome 127+ Application-Bound Encryption without bypassing it), plus strict social-domain filtering, session verification, and full YouTube vs. Social cookie profile isolation.

## Documentation & Wiki

- **GitHub Wiki:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/wiki
- **Repository Wiki Source:** [docs/wiki/Home.md](docs/wiki/Home.md)

## Download for Windows

No GitHub account, Rust, Node.js, or Python is required to run the app.

- **Latest Release Page:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest
- **Windows Installer (recommended):** [Download `Intense-Media-Downloader-Windows-x64-setup.exe`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe) — per-user NSIS installer (no administrator prompt) with Start Menu shortcut and signed in-app updates.
- **Portable ZIP:** [Download `Intense-Media-Downloader-Windows-x64-Portable.zip`](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip) — extract and run `intense-media-downloader.exe`.

Do not download "Source code (zip)" unless building from source. Checksums (`SHA256SUMS.txt`) are attached to every release.

### Setup & Updating

1. Run `Intense-Media-Downloader-Windows-x64-setup.exe` (Windows 10/11, 64-bit) or extract the portable ZIP.
2. Open **Settings → Updates & Dependencies** and confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** show **Ready**.
3. App updates install via signed GitHub Releases (`latest.json`); media tools update separately in the same panel.

## Features

- **Free, open source, no ads, no telemetry:** Zero accounts, subscriptions, tracking, or cloud uploads; all data stays locally in `%APPDATA%\Intense Media Downloader`.
- **Music & Video:**
  - **Audio mode:** Routes immutably by originating input source (`AudioResolutionStrategy`). **Spotify** tracks, albums, playlists, and structured local imports use the restored original Spotify-to-YouTube Music matcher (`SpotifyLegacy`, `matcher.rs`). **YouTube / YouTube Music** artist channels, releases, albums, playlists, and songs resolve directly through native YouTube Music InnerTube collections (`navigation/resolve_url`, paginated artist release grids, native album pages with safeguarded Android VR `album_queue` song replacement, and multi-page playlists — queuing verified native songs directly without rematching). Standalone YouTube videos use the independent Aeri-style English Songs-filter resolver (`DirectYouTubeAeri`, `ytm_aeri_resolver.rs` — order-independent artist matching, no `primary_guest_only`, no original-video fallback, strict `same_song` predicates, narrow 5s canonical `Original Mix` equivalence), with square 1:1 artwork eligibility checks, embedded metadata (`MP3`, `M4A`, `AAC`, `OPUS`, `FLAC`, `WAV`), and Windows folder icons.
  - **Video mode:** YouTube videos, playlists, and channel tabs with real `yt-dlp` format selection and FFmpeg merging (`MP4`, `MKV`, `WebM`).
- **Social Media (public content, no login required):** Anonymous-first extraction for public **Instagram**, **Threads**, and **Facebook** Reels, videos, photos, and multi-item carousels (isolated `yt-dlp` without forcing `--no-playlist` on Instagram, plus optional user-installed `gallery-dl` CLI fallback); corroborating CAPTCHA/checkpoint detection with no bypass attempts; conservative `Retry-After` per-host rate-limit cooldowns; pre-flight media validation; distinct **Public download-ready**, **Preview only**, **Awaiting browser verification**, **Awaiting authorization**, **Rate limited**, and **Media unavailable** states; guided **How to import your Instagram session** recovery (recommended **Netscape `cookies.txt`** export via the third-party [`Get cookies.txt LOCALLY`](https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc) extension, plus consent-gated direct import from detected Chrome, Edge, Brave, and Firefox profiles respecting Chrome 127+ Application-Bound Encryption); session verification; DPAPI-encrypted cookies isolated from YouTube profiles; per-item conversions; and ZIP/PDF/contact-sheet/GIF/video combining. Note: posts that Instagram restricts behind verification, private accounts, or CAPTCHA cannot be guaranteed downloadable even with an imported session.
- **Universal Bulk Import:** Imports Telegram Desktop `.zip`, HTML, and `result.json` exports, CSV/TXT/Markdown files, or pasted text; extracts, classifies, deduplicates, and routes links across Music & Video, Social Media, HLS, and Universal Downloader.
- **Universal Downloader:** Direct HTTP/HTTPS downloads (including extensionless URLs) with SSRF/private-network guards and `Range` resume, webpage resource extraction, HLS stream inspection, and optional download-and-convert.
- **Converter (dedicated sidebar tab):** Private, 100% local batch file and folder conversion with signature-based type detection, presets, and hierarchy preservation for images/SVG (`resvg`, `svg2pdf`), audio/video (FFmpeg), Markdown→HTML, archives (`ZIP`, `TAR`, `GZ`, `BZ2`, `XZ`), plus optional detected engines (`libvips`, `Pandoc`, `LibreOffice`, `7-Zip`).
- **M3U8 / HLS Streams:** Master/media playlist inspection, variant selection, live recording controls, FFmpeg remuxing, and explicit DRM refusal.
- **Unified Downloads & Failed Management:** Single **Downloads** view (**Active**, **Completed**, **All**, plus **Sessions & Batches**) and unified **Failed** diagnostics across every subsystem, separating ordinary failures from review/auth items. Candidate Review distinguishes metadata match score from strict catalogue validation status and displays exact rejection reasons.
- **Music Library:** Local folder scanning, metadata/artwork editing, duplicate detection, and confirmation-gated file operations.
- **Notifications & Sounds:** Per-event controls (notification, sound, or both), adjustable playback volume (`0–100%`), built-in chimes, validated custom audio files, and persistent deduplication.
- **Guided Onboarding & Themes:** First-launch tour, per-page top-to-bottom tutorials, and Light/Dark/System themes.

## Troubleshooting

- Confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** report **Ready** under **Settings → Updates & Dependencies**.
- Check **Settings → Advanced & Logs** for redacted diagnostic logs.
- See [TROUBLESHOOTING.md](TROUBLESHOOTING.md) and the [Wiki](docs/wiki/Home.md) for common fixes.

## Citation

GitHub-native citation metadata is provided in [CITATION.cff](CITATION.cff) (Citation File Format 1.2.0).

## License & Third-Party Notices

Original source code, documentation, and assets are licensed under the custom **MIT Attribution License (Intense Softwares)** (`LicenseRef-IntenseSoftwares-MIT-Attribution`) — see [LICENSE](LICENSE) and [NOTICE.md](NOTICE.md). Reusing substantial portions requires crediting **Parijat Das, Intense Softwares** and linking to this repository.

Third-party libraries, external binaries, and studied clean-room references retain their own licenses — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Links

- **Repository:** https://github.com/IntenseSoftwares/IntenseMediaDownloader
- **Issues:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/issues
- **Website:** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/
- **Docs:** [Wiki](docs/wiki/Home.md) · [User Guide](USER_GUIDE.md) · [Installation](INSTALLATION.md) · [Settings](SETTINGS.md) · [Architecture](ARCHITECTURE.md) · [Building](BUILDING.md) · [Releases](docs/RELEASING.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

## Privacy

No telemetry, analytics, ads, or cloud accounts. Settings, history, caches, logs, and optional DPAPI-encrypted cookies stay local in `%APPDATA%\Intense Media Downloader`. Automatic clipboard watching is off by default and requires explicit user consent.

*Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, private-account restrictions, or anti-bot checks.*
