# Troubleshooting — Intense Media Downloader

## YouTube Extraction Errors (HTTP 403 / 429 / Sign-in / PO Tokens)

- Ensure **`yt-dlp`** and **`Deno`** are installed and current in **Settings → Dependencies & Updates**.
- Note: Even with Deno installed, YouTube occasionally enforces rate limits (`429`), anti-bot verification, or Proof of Origin (PO) token requirements. Intense Media Downloader does **not** bypass DRM, paywalls, account restrictions, or bot challenges.
- Wait before retrying if you hit HTTP 429, or lower concurrency in **Settings → Downloads**.
- Optional non-Spotify Netscape cookies can be imported in **Settings → YouTube & Cookies** if you legitimately need authenticated access for your own account on compatible providers. Raw cookie values are never logged or displayed.

## Missing or Outdated Tools

- Open **Settings → Dependencies & Updates** and click **Check Now**.
- Click **Install** or **Update** next to any missing/outdated binary. Downloads are staged, SHA-256 verified, version-checked, and swapped atomically with rollback protection.
- When offline, Intense Media Downloader continues working using any valid local binaries already installed.

## Spotify Playlist Caps at 100 Tracks

- Spotify's unauthenticated public embed HTML commonly caps playlists at 100 tracks with no pagination cursor.
- Intense Media Downloader reports these collections honestly as **PARTIAL** and never fabricates missing tracks.
- To download all remaining tracks, export your playlist as `.csv`, `.json` (including legacy SpotDL JSON), or `.m3u/.m3u8` and click **Import List** on the Dashboard.

## Spotify Link Pasted in Video Mode

- Spotify links are audio-source workflows. Switch the segmented toggle on the Dashboard to **Audio Mode** to resolve and download them.

## Windows Folder Icon Does Not Update Immediately

- Windows Explorer aggressively caches folder icons. Intense Media Downloader sets `+s +r` on the folder, `+h +s` on `desktop.ini`, `+h` on `album_cover.ico`, and broadcasts `SHChangeNotify`.
- If Explorer still shows an old icon, press `F5` inside the parent folder or reopen Explorer.
- Folder icon failures never cancel or fail an otherwise successful media download.

## Upscaled Lossy / Lossy-to-Lossless Warnings

- If a source stream is lossy (e.g., 128 kbps AAC or Opus) and you export as 320 kbps MP3 or FLAC/WAV, FFprobe detects this and displays an honest warning. Re-encoding cannot restore audio fidelity that was not present in the source stream.

## Tracks Pause in Review ("No official YouTube Music Art Track found")

- In Audio Mode, Intense Media Downloader refuses to silently substitute an ordinary YouTube video upload when no official label/distributor Art Track (`MUSIC_VIDEO_TYPE_ATV`) is found.
- Open **Failed & Pending Review → Review** to inspect candidates and explicitly approve the video fallback if desired, or enable fallback in **Settings → YouTube & Cookies**.

## Logs & Diagnostics

- Open **Settings → Advanced & Logs** to filter live logs by keyword.
- Log files are written to `%APPDATA%\Intense Media Downloader\logs\intense_media_downloader.log` (automatically rotated at 5 MB, secrets redacted).
