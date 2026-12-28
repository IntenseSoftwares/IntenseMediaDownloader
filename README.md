# Intense Media Downloader

**Intense Media Downloader** is a free Windows desktop application by [Intense Softwares](https://intensesoftwares.github.io/IntenseSoftwares/) for downloading Spotify music, YouTube Music songs and releases, YouTube videos, HLS (`.m3u8`) streams, and direct files.

## What it does

- **Audio mode:** Resolves Spotify links (zero API keys required) and routes YouTube songs, playlists, and channel releases through YouTube Music to prefer official Art Tracks (`MUSIC_VIDEO_TYPE_ATV`) with square 1:1 album covers.
- **Video mode:** Routes YouTube links to regular `www.youtube.com`, lists real `yt-dlp` formats/resolutions, and merges streams with FFmpeg.
- **Channel releases:** Creates the channel folder with its avatar icon and each release folder with its release cover icon **before** audio downloads begin.
- **M3U8 & Direct:** Streamed HTTP downloads with Range resume and FFmpeg-backed HLS `.m3u8` downloads with variant selection.
- **Queue & recovery:** Centralized job scheduler with explicit job statuses (`Pending`, `Needs Review`, `Needs Authorization`, `Ready`, `Running`, `Paused`, `Completed`, `Failed`, `Cancelled`, `Skipped`), transactional SQLite persistence, and restart recovery.
- **Privacy & clipboard:** No telemetry or analytics. Automatic clipboard reading is **off by default**. Use the **Paste** button on the Dashboard or opt into clipboard monitoring through the in-app consent dialog.

## First-time setup

1. Open **Settings → Updates & Dependencies**.
2. Verify that **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** show **Ready**.
3. If any tool is missing, click **Install** to download and SHA-256-verify it locally.

## Basic usage

- **Spotify / YouTube Music audio:** Select **Audio** on the Dashboard, click **Paste** (or enter links / import `.csv`, `.json`, `.m3u`, `.m3u8`), click **Preview**, then **Add to Queue**.
- **YouTube videos:** Select **Video**, paste a regular YouTube link, click **Preview** to pick a resolution (or keep Auto), then **Add to Queue**.
- **Channel releases:** In **Audio** mode, paste a channel Releases link such as `https://www.youtube.com/@Timecop1983/releases`, click **Preview**, pick the releases you want, and click **Add to Queue**.
- **Reviewing held tracks:** If no official Art Track is found for an audio track, it is marked **Needs Review** (never silently replaced with an ordinary video). Open **Failed → Review**, pick a source, confirm permission if needed, and click **Approve & Queue**. Approved items move to **Ready** and wake the scheduler immediately.
- **Direct / HLS downloads:** Open **M3U8 & Direct**, paste or click **Paste**, click **Inspect URL**, choose a variant if HLS, and click **Download**.

## Managing queue, history, and failures

- Removing entries from **Downloads**, **History**, or **Failed** only removes database records. Your downloaded files on disk are **never deleted** unless you explicitly choose **Delete File from Disk…** inside a job's **Info** dialog.
- Active downloads cannot be silently removed while still running.

## Automated Releases & Updates

Every push or merged pull request to `main` automatically triggers GitHub Actions to validate the code, increment the semantic version, compile the Windows x64 Tauri application on GitHub-hosted runners, sign the installer, and publish a new GitHub Release with:

- Windows x64 NSIS installer (`Intense-Media-Downloader-<version>-Windows-x64-setup.exe`)
- Portable Windows x64 ZIP (`Intense-Media-Downloader-<version>-Windows-x64-Portable.zip`)
- Signed Tauri updater manifest (`latest.json`) and signature (`.sig`)
- Release notes and `SHA256SUMS.txt`

Download the latest release from [GitHub Releases](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest), or inspect workflow runs under **Actions → Release Windows**. For the one-time signing key setup required before the first automated release, see [docs/RELEASING.md](docs/RELEASING.md).

## Building from source

See [BUILDING.md](BUILDING.md) for prerequisites and commands. This repository contains clean source code only — all official binaries and release packages are compiled on GitHub Actions runners and published to GitHub Releases rather than committed to the repository.

## Documentation

- [User Guide](USER_GUIDE.md)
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
