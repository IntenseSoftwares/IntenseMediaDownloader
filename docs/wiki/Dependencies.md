# Dependencies

Intense Media Downloader manages four **core external media tools** automatically and detects four **optional conversion engines** (plus optional `gallery-dl`). None are embedded as Python runtimes inside the app binary.

## Core Tools (Managed by `src-tauri/src/deps.rs`)

| Tool | Purpose | Update Channels / Notes |
| :--- | :--- | :--- |
| **yt-dlp** | Audio/video metadata & stream extraction, YouTube & social fallbacks (Instagram carousels run isolated without `--no-playlist`; `--no-playlist` preserved for other providers) | `Stable` or `Nightly` channel from official GitHub releases. |
| **Deno** | JavaScript runtime used by `yt-dlp` for modern extractor challenges | Explicitly excludes `denort` when picking release archives. |
| **FFmpeg** | Stream merging, audio/video conversion, HLS `.m3u8` downloads, first-frame decode (Video mode only) | Discovers managed, custom, `PATH`, or WinGet builds; optional verified fallback URL. |
| **FFprobe** | Stream probing, duration/bitrate/codec verification, honest upscaling warnings | Bundled alongside FFmpeg builds. |

### Discovery Order & Safe Installation Lifecycle

1. Checks custom configured path (`settings.json`), managed app-data directory (`%APPDATA%\Intense Media Downloader\tools\`), system `PATH`, and WinGet locations.
2. Release checks use conditional HTTP (`ETag` / `Last-Modified`) cached in SQLite `dependency_cache` (with `asset_sha256`).
3. Installs download into `tools\staging\`, verify **SHA-256 checksums** (fails closed on missing, invalid, wrong-algorithm, or ambiguous hashes), extract archives safely (`512 MB` max exe cap), smoke-test the executable version, back up the existing binary to `tools\rollback\`, and swap atomically without overwriting in-use executables.
4. Rollback restores the prior working version automatically if post-swap verification fails.

## Optional Engines (Detected Only — Never Bundled or Auto-Installed)

Configure custom paths in **Settings → Advanced & Logs** or install via WinGet / system `PATH`:

| Engine | Enables | License | Website |
| :--- | :--- | :--- | :--- |
| **libvips** (`vips.exe`) | `AVIF`, `HEIC/HEIF`, `JPEG XL`, custom lossy WebP | LGPL-2.1+ | https://www.libvips.org/ |
| **Pandoc** (`pandoc.exe`) | `MD`, `HTML`, `EPUB`, `LaTeX`, `DOCX`, `ODT`, `RTF`, `TXT` | GPL-2.0+ | https://pandoc.org/ |
| **LibreOffice** (`soffice.exe` / `soffice.com`) | Office documents & high-fidelity PDF export (inspected silently via `bootstrap.ini` / `version.ini` on Windows) | MPL-2.0 | https://www.libreoffice.org/ |
| **7-Zip** (`7z.exe`) | `7Z` creation, `7Z`/`RAR` extraction, optional password protection | LGPL-2.1+ (unRAR restriction) | https://www.7-zip.org/ |
| **gallery-dl** (`gallery-dl.exe`) | Optional CLI fallback for public/user-authorized Instagram & Facebook carousel extraction (JSONL parsing, version detection, exit-code & redacted stderr reporting) | GPL-2.0-only | https://github.com/mikf/gallery-dl |

## Troubleshooting Tool Updates

- Application updates and external tool updates are separate workflows in **Settings → Updates & Dependencies**.
- Checksums for **dependency installers, executables, and updater artifacts** remain strictly verified via SHA-256. (Only unnecessary **thumbnail** `.sha256` sidecars were removed in v4.2.0.)

## Related Pages

- [Conversion](Conversion)
- [Settings](Settings)
- [Privacy and Security](Privacy-and-Security)
- [Troubleshooting](Troubleshooting)
