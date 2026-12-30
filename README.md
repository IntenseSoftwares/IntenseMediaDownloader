# Intense Media Downloader

**Intense Media Downloader** is a free Windows desktop application by [Intense Softwares](https://intensesoftwares.github.io/IntenseSoftwares/) for downloading Spotify music, YouTube Music songs and releases, YouTube videos, Telegram chat export link lists, direct files/webpages, HLS (`.m3u8`) streams, and converting media, images, documents, and archives locally.

## Download for Windows

You do **not** need a GitHub account, source code, Rust, Node.js, or Python to use Intense Media Downloader.

- **Recommended — Windows Installer:** [Download Windows Installer (`.exe`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-setup.exe)
  - Best for most people. Installs for your Windows user account (no administrator prompt needed), adds a Start Menu shortcut, and supports automatic signed updates inside the app.
- **Portable Windows Version:** [Download Portable ZIP (`.zip`)](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest/download/Intense-Media-Downloader-Windows-x64-Portable.zip)
  - Use this if you do not want a conventional installation. Extract the ZIP to any folder and run `intense-media-downloader.exe`.
- **Latest Release & Release Notes:** [View Latest Release Page](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest)
  - Browse versioned downloads, release notes, and `SHA256SUMS.txt` checksums.

> **Note:** Stable direct asset links (`Intense-Media-Downloader-Windows-x64-setup.exe` and `Intense-Media-Downloader-Windows-x64-Portable.zip`) are published starting with `v2.1.0`. If you are viewing this before `v2.1.0` finishes publishing, open the [Latest Release Page](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest) and download the `.exe` installer listed under **Assets**. Never download "Source code (zip)" unless you are a developer.

### Simple Installation Steps

1. Click **Download Windows Installer** above to save the `.exe` file (Windows 10 / 11, 64-bit).
2. Double-click the downloaded installer and follow the prompts.
3. Open **Intense Media Downloader** from the Start Menu.
4. On first launch, check **Settings → Updates & Dependencies** and confirm **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** show **Ready** (click **Install** for any missing tool).

### How Updates Work

- **App updates:** Intense Media Downloader checks GitHub Releases using Tauri's signed updater (`latest.json`). Open **Settings → Updates & Dependencies** to download and install new verified releases automatically.
- **Media tool updates:** `yt-dlp`, `Deno`, `FFmpeg`, and `FFprobe` are updated separately from the same **Updates & Dependencies** panel.

## What's New in v4.0.0 — Public Social Media Downloader (Instagram, Threads & Facebook)

The new **Social Media** section lets you paste Instagram, Threads, and Facebook URLs (single, multiple, or mixed into paragraphs), preview publicly available posts and carousels, select individual items, convert formats, and save everything through the existing centralized download scheduler.

- **Public content first — no login required:** Public Instagram, Threads, and Facebook links are always attempted anonymously first. You are never asked for Meta credentials, API keys, developer apps, or cookies to preview or download publicly accessible posts.
- **Official Meta tokenless oEmbed support:** Uses Meta's tokenless oEmbed APIs (`instagram_oembed`, `threads_oembed`, `oembed_post`, `oembed_video`; June 15, 2026 update) for public preview metadata assistance while caching responses in SQLite and respecting the 1,000 requests/endpoint/hour limit. Embed HTML is never treated as a direct media file.
- **Optional authentication only when genuinely required:** Only explicit login walls or private content trigger the **"This content requires a platform login."** prompt (never HTTP 429 rate limits or parser failures). Sign-in happens in your own browser, never inside IMD; optional imported session files are encrypted at rest on Windows using DPAPI (`CryptProtectData`), never logged, and can be cleared immediately in **Settings → Social Media**.
- **Preview & per-item selection:** Unified gallery previews for single images, videos, Reels, and mixed image/video carousels or albums with author, caption, timestamp, dimensions, duration, resolution/variant selection, and independent checkboxes.
- **Per-item conversion & batch settings:** Keeps original files by default without re-encoding. Query the existing converter capability registry per item (`JPG`, `PNG`, `WebP`, `TIFF`, `MP4`, `MKV`, `WebM`, audio extraction, etc.) or apply one format across all compatible selected items.
- **Combined outputs:** Choose **Download separately**, **Package together (ZIP)**, or **Combine compatible media** (multi-page PDF from images, contact sheet grid, animated GIF from 2+ images, or FFmpeg video concatenation with lossless stream copy first and opt-in re-encoding). Mixed image/video combinations are refused honestly.
- **Predictable folders & privacy:** Defaults to `{platform}/{author}/{date}_{post_id}/01_image.jpg` with optional clean metadata JSON sidecars (never storing tokens or signed CDN URLs). Expired signed CDN URLs are refreshed automatically from the original post permalink.
- **Known platform limitations:** Access depends on content being publicly exposed. Instagram profile bulk extraction and Stories/Highlights are not fetched anonymously (IMD does not call `yt-dlp`'s broken Instagram profile extractor). Threads does not always expose downloadable original media URLs to standard anonymous webpage requests — IMD never impersonates crawler bots (e.g., Googlebot), never bundles unofficial Threads plugins, and never bypasses login walls, CAPTCHAs, or private accounts.

See [USER_GUIDE.md](USER_GUIDE.md#social-media-downloader-instagram-threads--facebook) and [SETTINGS.md](SETTINGS.md) for full details.

## What's New in v3.0.0 — Universal Downloader & Converter

The new **Universal** section adds a general-purpose download and local format conversion workspace alongside Spotify and YouTube:

- **Universal URL classification:** Paste direct links (with or without file extensions), HLS `.m3u8` playlists, supported generic media pages (via `yt-dlp`), or ordinary HTML webpages. Spotify, YouTube, and YouTube Music links continue routing cleanly to the specialized **Dashboard** pipeline.
- **Webpage resource extraction:** Parses HTML safely via `scraper` (never executing scripts), resolves relative links and redirects, blocks private/loopback SSRF targets by default, and lets you preview and select which videos, audio clips, images, documents, or archives to download.
- **Broad file downloads:** Download any HTTP/HTTPS resource (including `.exe`, `.msi`, `.iso`, `.csv`, `.json`, fonts, firmware, and binaries) even when no converter exists.
- **Download & Convert in one step:** Stages downloads into a temp directory, verifies the downloaded file signature, converts with a bounded conversion queue, verifies the output, and only then cleans up temporary files (or keeps the original).
- **Local batch & folder conversion:** Drag and drop files or pick an entire folder (preserving directory structure) on the **Convert** tab. Everything processes 100% locally.
- **Right tool for each format (Central Capability Registry):**
  - **Images & SVG (Built-in Rust):** `JPG`, `PNG`, `WebP`, `GIF`, `BMP`, `TIFF`, `ICO`, plus secure `SVG → PNG/WebP/JPG/BMP/TIFF/ICO` (via `resvg`, blocking external references and scripts) and vector-preserving `SVG → PDF` (via `svg2pdf`). Optional **libvips** adds `AVIF`, `HEIC/HEIF`, and `JPEG XL`.
  - **Audio & Video (FFmpeg / FFprobe):** Probes streams first and remuxes losslessly (`stream copy`) when codecs match the target container; transcodes when required (`MP4`, `MKV`, `MOV`, `WebM`, `AVI`, `M4V`, `MPG`, `TS`, `FLV`, `3GP`, `WMV`, `OGV`, `MP3`, `M4A`, `AAC`, `FLAC`, `WAV`, `OPUS`, `OGG`, `WMA`, `AIFF`, `ALAC`, plus 2-pass Video → GIF).
  - **Documents:** Built-in pure-Rust **Markdown → sanitized HTML**. Optional **LibreOffice** (`soffice`) enables `DOCX/DOC/ODT/RTF/HTML/TXT → PDF/DOCX/ODT/RTF/TXT`; optional **Pandoc** enables `EPUB/MD/LaTeX/HTML/DOCX/ODT/RTF/TXT` conversions.
  - **Archives:** Built-in safe repacking across `ZIP`, `TAR`, `TAR.GZ`, `GZ`, `TAR.BZ2`, `BZ2`, `TAR.XZ`, and `XZ` with zip-bomb and path-traversal guards. Optional **7-Zip** adds `7Z` creation and `7Z`/`RAR` extraction (never bypassing archive passwords).
- **Honest limitations:** Not every format can convert into every other format. Impossible pairs are never shown, optional engines are detected without automatic startup downloads, and presets appear only when the required tool is installed.

See [USER_GUIDE.md](USER_GUIDE.md) for full details and optional engine setup.

## What's New in v2.1.0 — Bulk Import

The **Bulk Import** view lets you import many Spotify and YouTube links at once, review them before downloading, remove duplicates, and send them into the existing download queue in one batch.

### Import a Telegram Export ZIP

1. In **Telegram Desktop**, open the chat you want to export, click `⋮` → **Export chat history**.
2. Export messages as **HTML** (or **JSON**). Optionally compress the exported folder into a `.zip` file.
3. Open **Bulk Import** in Intense Media Downloader.
4. Stay on the **Import File** tab, then either **drag and drop the `.zip` file** into the window or click **Select Export File**.
5. The app reads `messages.html` (including multi-page `messages2.html`, etc.) or `result.json` directly in memory—even when inside a subfolder—without extracting the archive or running any scripts.

### Import an Extracted Telegram HTML Folder

1. Open **Bulk Import → Import File**.
2. Click **Select HTML Folder** and choose the exported `ChatExport_...` directory.
3. All supported Spotify and YouTube links are extracted locally in original message order with Telegram dates kept for preview.

### Paste Multiple Links or Ordinary Paragraphs

1. Open **Bulk Import → Paste Text / Links**.
2. Click **Paste** (or paste directly into the box). You can paste:
   - Lists of URLs separated by newlines, spaces, or commas.
   - Ordinary paragraphs or copied Telegram messages with links mixed into sentences.
   - Markdown links such as `[Song](https://music.youtube.com/watch?v=...)`.
3. Click **Extract Links**. Trailing punctuation like `)`, `]`, `,`, or `.` is removed automatically while keeping underscores and query parameters intact.

### Review, Remove Duplicates, and Queue Everything

1. After extraction, inspect the **Import Preview** table (showing Title, Provider, Type, Source URL, Status, and Message Date). Unsupported website links are listed separately below instead of being silently dropped.
2. Click **Retry Metadata** if you want to fetch song/playlist titles before queueing.
3. Choose how to handle duplicates: **Skip duplicates**, **Import only new**, or **Include duplicates**. (Active jobs already running or queued are never duplicated.)
4. Use **Select All**, **Deselect All**, **Valid Only**, **Remove Selected**, or **Remove Duplicates** to refine your list.
5. Click **Add Selected** or **Add All Valid** to send everything to the centralized download scheduler, then click **View Downloads** to track progress.

### How Playlists and Channels Are Processed

- Individual Spotify tracks and YouTube / YouTube Music songs or videos are added to a single ordered batch session.
- Playlists, albums, channels, and channel release links (such as `https://www.youtube.com/@Timecop1983/releases`) automatically expand through the existing collection resolution and folder-icon pipeline while keeping their grouping and track order.
- One unresolved or approval-required link never blocks the rest of your batch.

### Import History & Privacy

- Past batches are tracked under **Bulk Import → Import History** with date, source type, counts found/accepted/skipped/completed/failed, and an **Open** button to inspect live status without duplicating active jobs.
- Only link metadata is stored—never complete Telegram conversations. You can click **Clear Import History** independently of your download history and downloaded files.
- All parsing happens **100% locally**. No Telegram login, bot token, or cloud upload is required.

## Core Features

- **Audio mode:** Resolves Spotify links (zero API keys required) and routes YouTube songs, playlists, and channel releases through YouTube Music to prefer official Art Tracks (`MUSIC_VIDEO_TYPE_ATV`) with square 1:1 album covers.
- **Video mode:** Routes YouTube links to regular `www.youtube.com`, lists real `yt-dlp` formats/resolutions, and merges streams with FFmpeg.
- **Channel releases:** Creates the channel folder with its avatar icon and each release folder with its release cover icon **before** audio downloads begin.
- **M3U8 & Direct:** Streamed HTTP downloads with Range resume and FFmpeg-backed HLS `.m3u8` downloads with variant selection.
- **Queue & recovery:** Centralized job scheduler with explicit job statuses (`Pending`, `Needs Review`, `Needs Authorization`, `Ready`, `Running`, `Paused`, `Completed`, `Failed`, `Cancelled`, `Skipped`), transactional SQLite persistence, and restart recovery.
- **Privacy & clipboard:** No telemetry or analytics. Automatic clipboard reading is **off by default**. Use the **Paste** button or opt into clipboard monitoring through the in-app consent dialog.

## Managing queue, history, and failures

- Removing entries from **Downloads**, **History**, **Failed**, or **Import History** only removes database records. Your downloaded files on disk are **never deleted** unless you explicitly choose **Delete File from Disk…** inside a job's **Info** dialog.
- Active downloads cannot be silently removed while still running.

## Building from source (Developers)

Ordinary users do **not** need to build from source. Developers can see [BUILDING.md](BUILDING.md) for prerequisites and build commands. Automated Windows releases are built and signed by GitHub Actions on pushes to `main` (see [docs/RELEASING.md](docs/RELEASING.md)).

## Documentation

- [User Guide](USER_GUIDE.md)
- [Installation Guide](INSTALLATION.md)
- [Settings Reference](SETTINGS.md)
- [Architecture](ARCHITECTURE.md)
- [Building from Source](BUILDING.md)
- [Automated Releases & Signing](docs/RELEASING.md)
- [Troubleshooting](TROUBLESHOOTING.md)
- [Testing Guide](docs/TESTING.md)
- [Changelog](CHANGELOG.md)
- [Third-Party Notices](THIRD_PARTY_NOTICES.md)

## Links & license

- **Repository:** https://github.com/IntenseSoftwares/IntenseMediaDownloader
- **Website:** https://intensesoftwares.github.io/IntenseSoftwares/
- **License:** [MIT](LICENSE)
- **Privacy:** All history, settings, artwork cache, logs, and optional sanitized cookie profiles stay strictly local inside `%APPDATA%\Intense Media Downloader`. Raw cookie values are never displayed, logged, or sent to Spotify.

*Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, account restrictions, or anti-bot checks.*
