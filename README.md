# Intense Media Downloader

**Intense Media Downloader** is a free Windows desktop app by [Intense Softwares](https://intensesoftwares.github.io/IntenseSoftwares/) for downloading Spotify music, YouTube Music songs and releases, YouTube videos, HLS (`.m3u8`) streams, and direct files.

## 1. What is Intense Media Downloader?

It combines Spotify metadata matching, official YouTube Music audio selection, regular YouTube video downloading, and a direct/HLS file downloader in one lightweight app. Everything runs natively on Windows with no Python setup and no Spotify Developer keys required.

## 2. Download and install

1. Open the [Releases page](https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest).
2. Download the Windows x64 installer (`Intense Media Downloader_<version>_x64-setup.exe`) or the portable `.zip`.
3. Run the installer (installs for your user account — no administrator rights required) and launch **Intense Media Downloader**.

## 3. First-time setup

Open **Settings → Updates & Dependencies** and make sure **yt-dlp**, **Deno**, **FFmpeg**, and **FFprobe** show **Ready**. If any tool is missing, click **Install** — the app downloads it from the official release, verifies its SHA-256 checksum, and sets it up automatically.

## 4. Download Spotify music

1. Make sure the toggle in the top-right of the **Dashboard** is set to **Audio**.
2. Paste a Spotify track, album, playlist, or artist link (or import a `.csv`, `.json`, or `.m3u/.m3u8` file with **Import List**).
3. Click **Preview** to check the track list, then click **Add to Queue**.
4. Songs are saved with square album artwork and complete music tags. Albums default to `Downloads/Artist Name/Album Name/Song.mp3`.

*Note: Spotify public web embeds sometimes cap playlists at 100 tracks. When that happens, the app marks the preview as Partial instead of inventing missing tracks.*

## 5. Download YouTube Music

1. Select **Audio** mode on the **Dashboard**.
2. Paste a `music.youtube.com` or `youtube.com` song or playlist link.
3. For music audio, the app prioritizes official **YouTube Music Art Tracks** (label/distributor song releases) with square album art rather than official music videos or random uploads.
4. If no official Art Track exists for an item, it pauses in **Failed & Pending Review** so you can explicitly choose a fallback instead of silently downloading a normal video.

## 6. Download YouTube videos

1. Switch the toggle on the **Dashboard** to **Video**.
2. Paste a YouTube video, playlist, or channel URL.
3. Click **Preview** to pick a specific resolution or leave it on **Auto** (e.g., Best Available or up to 1080p MP4).
4. Video and audio streams are merged cleanly with FFmpeg.

## 7. Download channel releases

1. Set the **Dashboard** to **Audio** mode.
2. Paste a music artist's Releases link, such as `https://www.youtube.com/@Timecop1983/releases`.
3. Click **Preview** and choose which releases to download.
4. The app creates `Downloads/Artist Name/` with the artist's channel picture as its Windows folder icon, creates each `Downloads/Artist Name/Release Name/` folder with its release cover icon, and **finishes setting up those folders before starting audio downloads**.

## 8. Use M3U8 and direct downloads

Open **M3U8 & Direct** in the sidebar to download supported direct links (`.mp4`, `.mkv`, `.mp3`, `.flac`, `.zip`, `.pdf`, images, etc.) or HLS `.m3u8` playlists.

- Click **Inspect URL** to preview file size, filename, resumability, or available HLS video resolutions.
- Choose a destination folder and click **Download**.
- Live HLS playlists show a recording indicator; click **Stop & Save** when finished.
- DRM-protected streams and access-controlled pages are not bypassed and will display a clear error.

## 9. Manage the queue

- **Downloads:** Pause, cancel, retry, search, filter by status/provider/mode, select entries with checkboxes, remove individual/selected entries, or clear pending, completed, and cancelled records.
- **History:** Filter by search, provider, status, or date, and delete individual, selected, or all inactive history records.
- **Failed:** Retry one, selected, or all failed entries, expand **Diagnostics** to inspect the exact failure reason, or clear failures.

Deleting queue, history, or failure entries **only removes the app record** and never deletes your downloaded files on disk.

## 10. Change settings

Open **Settings** to customize audio formats (`MP3`, `M4A`, `AAC`, `OPUS`, `FLAC`, `WAV`), video container/resolution, folder templates, folder icons, concurrency, retries, optional non-Spotify cookies, **Notifications & Sounds** (including 3 built-in chimes and custom sound preview), and **Appearance** (3 themes — *Intense Indigo*, *Neutral Slate*, *Emerald* — each with dedicated Dark and Light variants plus System mode).

## 11. Update the application

Open **Settings → Updates & Dependencies**. Application updates are checked from GitHub Releases and verified with a cryptographic signature before installing. External media tool updates (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`) are managed separately right below.

## 12. Troubleshooting

- **Missing tools or YouTube extraction errors:** Update `yt-dlp` and `Deno` in **Settings → Updates & Dependencies**.
- **Folder icons don't refresh right away:** Windows Explorer caches folder icons; press `F5` inside the parent folder.
- **More help:** See [docs/TROUBLESHOOTING.md](docs/TROUBLESHOOTING.md), [docs/USAGE_GUIDE.md](docs/USAGE_GUIDE.md), and [docs/INSTALLATION_WINDOWS.md](docs/INSTALLATION_WINDOWS.md).

## 13. Privacy and third-party tools

All history, settings, artwork cache, logs, and optional sanitized cookie profiles stay strictly local on your computer inside `%APPDATA%\Intense Media Downloader`. Intense Media Downloader collects no analytics or telemetry. Raw cookie values are never shown, logged, or sent to Spotify.

External tools (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`) are separate third-party software under their own licenses — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## 14. Source code and contribution

- **Repository:** https://github.com/IntenseSoftwares/IntenseMediaDownloader
- **Official website:** https://intensesoftwares.github.io/IntenseSoftwares/
- **Build & release docs:** [BUILDING.md](BUILDING.md) · [docs/RELEASING.md](docs/RELEASING.md)
- **Contributing & security:** [CONTRIBUTING.md](CONTRIBUTING.md) · [SECURITY.md](SECURITY.md)
- **License:** [MIT License](LICENSE)

*Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, account restrictions, or anti-bot checks.*
