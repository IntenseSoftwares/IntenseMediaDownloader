# M3U8 & Direct

The **M3U8 & Direct** view is a focused interface for direct HTTP/HTTPS file downloads and HLS (`.m3u8`) streaming playlists.

## Direct HTTP Downloads

- Supports redirects, filename sanitization (preventing Windows path traversal and reserved names), and HTTP `Range` resume when the server advertises byte-range support.
- Uses the **Paste** button (native Windows clipboard access) or manual URL entry in a theme-aware non-resizable textarea.
- Tracks jobs in SQLite (`direct_downloads`) and surfaces them in the unified [Downloads and Failed](Downloads-and-Failed) activity page under the **Direct** provider filter.

## HLS (`.m3u8`) Playlists

- Distinguishes **master playlists** (multiple quality/resolution variants) from **media playlists** (segment sequences).
- Lists available variant resolutions so you can choose the stream you want before starting.
- Merges segments using **FFmpeg** (ensure `FFmpeg` and `FFprobe` are ready in [Dependencies](Dependencies)).
- Supports **live stream recording** with explicit stop controls.
- Detects encrypted/DRM-protected manifests honestly and **refuses** DRM circumvention.

## Output & Queue Controls

- Choose output folder and filename before starting.
- Select multiple items for batch actions (pause, resume, cancel, retry, or record removal).
- Active direct/M3U8 jobs contribute accurately to the window-title active count without double-counting against Music & Video sessions.

## Related Pages

- [Universal Downloader](Universal-Downloader)
- [Downloads and Failed](Downloads-and-Failed)
- [Dependencies](Dependencies)
- [Troubleshooting](Troubleshooting)
