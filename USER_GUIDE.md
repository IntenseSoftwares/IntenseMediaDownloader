# User Guide — Intense Media Downloader

## Audio Mode vs. Video Mode

Use the segmented **Audio / Video** toggle in the Dashboard header:

- **Audio Mode**
  - Routes YouTube tracks, playlists, and channel Releases through `music.youtube.com`.
  - Prioritizes official YouTube Music **Art Tracks** (`MUSIC_VIDEO_TYPE_ATV`) with square 1:1 album artwork instead of music videos or random uploads.
  - Runs Spotify resolution, matching, metadata enrichment, square artwork validation, tagging, and FFprobe verification.
- **Video Mode**
  - Routes links back to regular `www.youtube.com`.
  - Displays actual formats returned by `yt-dlp` after clicking **Preview**.
  - Merges separate video and audio streams with FFmpeg without unnecessary re-encoding.
  - Spotify links cannot be downloaded as YouTube videos; when pasted in Video Mode, the app offers a one-click switch to Audio Mode.

## Clipboard & Importing Links

- Automatic clipboard reading is **OFF by default**.
- Click the **Paste** button on **Dashboard** or **M3U8 & Direct** to import clipboard text using native Windows clipboard access (no browser permission prompt). Pasting never starts a download automatically.
- To opt into automatic detection of copied supported links when returning to the app, enable **Optional clipboard link monitoring** in **Settings → General**. An in-app consent dialog identifies Intense Media Downloader clearly and explains local processing. You can turn it off anytime, and a **Clipboard watch ON** indicator appears in the status bar while enabled.
- Drag and drop URLs directly onto the window, or click **Import List** for `.json`, `.csv`, `.m3u`, and `.m3u8` files.

## Download Job Lifecycle & Statuses

| Status | Meaning |
| :--- | :--- |
| **Pending** | Queued for metadata resolution or initial source matching. |
| **Needs Review** | Held because no official Art Track met auto-approval or multiple candidates are ambiguous. Open **Review** to select a source. |
| **Needs Authorization** | Candidate requires your explicit permission confirmation before downloading. |
| **Ready** | Approved and authorized; waiting for the next available concurrency slot in the scheduler. |
| **Running** | Actively resolving, downloading, converting, tagging, embedding artwork, or verifying. |
| **Paused** | Stopped with partial progress preserved (when supported) so you can resume later. |
| **Completed** | Downloaded, tagged, and verified by FFprobe. |
| **Skipped** | Existing matching file kept per your conflict policy. |
| **Failed** | Encountered an error (inspect details in **Failed** diagnostics and click **Retry**). |
| **Cancelled** | Cancelled by user. |

### Approving a Track

1. Open **Downloads** or **Failed** and click **Review** on a track marked **Needs Review** or **Needs Authorization**.
2. Choose an official Art Track, fallback video, or custom URL.
3. Confirm permission when prompted and click **Approve & Queue**.
4. The track immediately moves to **Ready** and wakes the centralized scheduler without restarting the rest of the playlist.

## Channel Releases & Folder Icons

Paste a channel Releases URL (for example `https://www.youtube.com/@Timecop1983/releases`) in **Audio** mode and click **Preview**. Intense Media Downloader:

1. Creates `Downloads/<Artist Name>/` with the channel avatar as its Windows folder icon.
2. Creates each `Downloads/<Artist Name>/<Release Name>/` folder with its release artwork icon.
3. **Finishes folder icon setup before starting audio downloads.**
4. Preserves per-track metadata and enforces square 1:1 album covers (center-cropping 16:9 thumbnails only as a last resort).

## M3U8 & Direct Downloads

Open **M3U8 & Direct** in the sidebar for streamed HTTP files (redirects, HTTP Range resume) and HLS `.m3u8` playlists (master/media detection, resolution selector, live recording stop, honest DRM refusal). Direct downloads are tracked with separate IDs and combined accurately with track jobs in the window title count.

## Managing Queue, History, Failed & Restart Recovery

- **Downloads:** Filter by status (including **Ready**), provider, or mode; pause/cancel active or queued items; retry; copy source URL; remove entries; clear pending, completed, or cancelled records.
- **History:** Filter by search, provider, status, or date; delete individual, selected, or all inactive records.
- **Failed:** Retry one, selected, or all failed/paused/cancelled entries; use **Review** for items needing approval; expand **Diagnostics** to inspect stage statuses and errors.
- **Restart recovery:** On launch, orphaned running jobs are reconciled to **Paused** (keeping valid `.part` files), jobs awaiting approval remain held, completed jobs are never restarted, and an interrupted-queue banner lets you resume eligible items.
- Removing database records **never** deletes files on disk. Use **Downloads → Info → Delete File from Disk…** to delete a media file explicitly.
