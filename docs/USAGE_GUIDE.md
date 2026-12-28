# Usage Guide — Intense Media Downloader

## Audio Mode vs. Video Mode

- **Audio Mode** routes YouTube tracks, playlists, and channel Releases through `music.youtube.com` and resolves genuine **YouTube Music Art Tracks (`MUSIC_VIDEO_TYPE_ATV`)** with square 1:1 album artwork. Ordinary music videos are not silently downloaded as defaults.
- **Video Mode** routes links to `www.youtube.com`, exposes actual `yt-dlp` resolution/format options, and merges video + audio cleanly via FFmpeg.

## Channel Releases Workflow

Paste a channel Releases URL (e.g. `https://www.youtube.com/@Timecop1983/releases`) in **Audio** mode and click **Preview**. Select the releases to download. Intense Media Downloader:

1. Resolves the channel name, avatar, and releases.
2. Creates `Downloads/Artist Name/` with the artist's channel avatar icon.
3. Creates each `Downloads/Artist Name/Release Name/` folder with its release cover icon.
4. **Completes folder icon preparation before starting track downloads.**
5. Resolves each track to its official YouTube Music Art Track with square album art.

## Spotify & Local Imports

Paste Spotify URLs, `spotify:` URIs, `spotify.link` short links, or import `.json`, `.csv`, or `.m3u/.m3u8` files using **Import List**. No Spotify Developer credentials are required. Albums default to `Downloads/Artist Name/Album Name/`.

## M3U8 & Direct Downloads

Use **M3U8 & Direct** in the sidebar to inspect and download direct HTTP files (resumable with HTTP Range) and HLS `.m3u8` playlists (resolution selector, live recording stop, DRM refusal).

## Queue, History & Failed Management

All cleanup buttons remove SQLite records only and **never delete media files on disk**. Use **Downloads → Info → Delete File from Disk…** when you explicitly want to delete a file.
