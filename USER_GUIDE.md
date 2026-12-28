# User Guide — Intense Media Downloader

## Audio Mode vs. Video Mode

Use the segmented **Audio / Video** toggle in the Dashboard header:

- **Audio Mode**
  - Converts regular `youtube.com/watch?v=...` and `youtube.com/playlist?list=...` links to `music.youtube.com` before resolving metadata and downloading.
  - Preserves YouTube Music song versions, track IDs, and playlist order.
  - Runs the full Spotify resolution, matching, metadata enrichment, artwork validation, tagging, and FFprobe verification pipeline.
- **Video Mode**
  - Converts `music.youtube.com` links back to regular `www.youtube.com`.
  - Shows actual formats returned by `yt-dlp` after clicking **Preview**.
  - Merges separate video and audio streams with FFmpeg without unnecessary re-encoding.
  - Spotify links cannot be downloaded as YouTube videos; when pasted in Video Mode, the app warns clearly and offers a one-click switch to Audio Mode.

## Supported Input Types

### Spotify (Audio Mode)
- Track URL (`https://open.spotify.com/track/...`)
- Album URL (`https://open.spotify.com/album/...`)
- Playlist URL (`https://open.spotify.com/playlist/...`)
- Artist URL (`https://open.spotify.com/artist/...`)
- Spotify URIs (`spotify:track:...`, `spotify:album:...`, `spotify:playlist:...`)
- Short links (`https://spotify.link/...`)
- Local playlist exports via **Import List**: SpotDL `.json`, Exportify/generic `.csv`, `.m3u` / `.m3u8`, and saved session manifests.

### YouTube & YouTube Music
- Individual video (`youtube.com/watch?v=...`, `youtu.be/...`, `youtube.com/shorts/...`, `youtube.com/live/...`)
- Individual YouTube Music song (`music.youtube.com/watch?v=...`)
- Playlists (`youtube.com/playlist?list=...`, `music.youtube.com/playlist?list=...`)
- Channels & tabs:
  - `https://www.youtube.com/@ChannelName`
  - `https://www.youtube.com/@ChannelName/releases`
  - `https://www.youtube.com/@ChannelName/playlists`
  - `https://www.youtube.com/@ChannelName/videos`
  - `https://www.youtube.com/channel/CHANNEL_ID/releases`
  - `/c/...` and `/user/...` legacy paths.

### Other Compatible Sources
- Direct authorized media URLs, Bandcamp, SoundCloud, Internet Archive, Jamendo.
- Bare search queries (`Artist - Title`).

## Folder Organization & Windows Icons

Default hierarchies (configurable in **Settings → Folder Organization**):
- **YouTube Channel Releases (Audio):** `Downloads/<Artist Name>/<Release Name>/<Artist - Title>.mp3`
- **Spotify Albums:** `Downloads/<Artist Name>/<Album Name>/<Artist - Title>.mp3`
- **Playlists:** `Downloads/<Playlist Name>/<Track>.ext`
- **YouTube Channel Videos:** `Downloads/<Channel Name>/<Title - Channel>.mp4`

When enabled, the artist/channel folder receives the channel avatar as its icon, and each release/playlist folder receives its own square cover as a multi-resolution Windows `.ico` (`16–256px`) referenced by `desktop.ini` (preserving unrelated `desktop.ini` entries). **Folder icons are generated before downloads begin.**

## M3U8 & Direct Downloads

Open **M3U8 & Direct** in the sidebar to download direct HTTP files or HLS `.m3u8` playlists. Use **Inspect URL** to verify file type, size, resumability, or choose an HLS resolution/variant. DRM-protected streams are never bypassed.

## Managing Downloads, History, Review & Library

- **Downloads:** Filter by status/provider/mode, pause/cancel active jobs, retry, copy source URL, remove individual or selected entries, or clear pending/completed/cancelled records. Deleting queue records never deletes files on disk (a separate **Delete File from Disk…** action is inside **Info**).
- **History:** Filter by search, provider, status, or date; delete individual, selected, or all inactive records without deleting media files.
- **Failed & Pending Review:** Retry one, selected, or all failures, inspect expandable stage diagnostics, or explicitly approve a fallback video when no official YouTube Music Art Track exists.
- **Music Library:** Scan your download folder with FFprobe and tag read-back, search/filter by format or missing tags, detect exact-fingerprint or metadata duplicates, edit tags, repair missing metadata, or rename files from tags. Existing files are never modified without explicit confirmation.
