# Troubleshooting — Intense Media Downloader

## YouTube / Extraction Issues

- Open **Settings → Updates & Dependencies** and update **`yt-dlp`** and **`Deno`**.
- Intense Media Downloader does not bypass DRM, paywalls, account restrictions, or bot/CAPTCHA checks. If YouTube returns HTTP 429 or a verification challenge, wait before retrying or lower concurrency in **Settings → Downloads**.

## Spotify Playlists Stopping at 100 Tracks

- Public unauthenticated Spotify embed pages often cap playlists at 100 tracks.
- Intense Media Downloader marks them as **Partial** honestly and never fabricates missing tracks. Export your playlist to `.csv`, `.json`, or `.m3u/.m3u8` and click **Import List** on the Dashboard.

## Tracks Held in Review ("No official YouTube Music Art Track found")

- In Audio Mode, ordinary YouTube video uploads are never silently substituted as the default Music catalogue download.
- Open **Failed & Pending Review → Review** to inspect candidates and explicitly approve the video fallback if desired, or enable fallback in **Settings → YouTube & Cookies**.

## Folder Icons Not Showing Immediately

- Press `F5` in Windows Explorer to refresh the folder icon cache.
- Make sure **Generate Windows folder icons early** is enabled in **Settings → Folder Organization**.

## Diagnostics

Open **Settings → Advanced & Logs** or inspect `%APPDATA%\Intense Media Downloader\logs\intense_media_downloader.log` (automatically rotated at 5 MB, secrets redacted).
