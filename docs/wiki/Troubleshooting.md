# Troubleshooting

## Downloads Stay Pending, Ready, or Needs Review

- **Needs Review / Needs Authorization:** In Audio mode, tracks without a validated official YouTube Music Art Track (`MUSIC_VIDEO_TYPE_ATV`) or Songs-filter catalogue song — or with a recording-variant/qualifier mismatch such as *Live*, *Remix*, *Acoustic*, *Piano*, *Slowed*, or *Instrumental* — pause intentionally instead of downloading the wrong recording. Open **Downloads** or **Failed → Review**; the **Score** column reflects metadata similarity, while **Notes** displays the separate strict **Validation** result (`Passed` / `Rejected`) and exact rejection reason. Pick a source, authorize if prompted, and click **Approve & Queue**.
- **Ready:** Approved and waiting for an open slot in `JobScheduler` (`concurrency` globally, `playlist_concurrency` per session in **Settings → Downloads**).
- **Paused after restart:** Orphaned `running` jobs reconcile to **Paused** on launch so valid `.part` files are preserved. Click **Resume** on the banner or inside **Downloads** / **Failed**.
- **Failed:** Open **Failed**, expand **Diagnostics** for stage-level errors, and inspect **Settings → Advanced & Logs**.

## Audio Album Artwork Is Missing or Unchanged

- In **Audio** mode, ordinary YouTube video thumbnails (`i.ytimg.com`, `img.youtube.com`, `fcrop64` banners, non-square Google CDN thumbs, or video first frames) are intentionally **rejected** so they never overwrite album, playlist, or release folder icons.
- Candidates awaiting manual review **do not commit** artwork until approved.
- Missing artwork never blocks an audio download; existing folder icons or neutral fallbacks remain intact.
- Thumbnail `.sha256` sidecars (`.imd_icon.sha256`, `*.img.sha256`, etc.) are no longer created; legacy sidecars are cleaned automatically without deleting real images.

## Windows Folder Icon Does Not Refresh Immediately

- Windows Explorer aggressively caches folder icons. Intense Media Downloader writes `album_cover.ico` + `desktop.ini`, sets `+s +r` / `+h +s` / `+h`, and sends `SHChangeNotify`.
- Press `F5` in the parent folder or reopen Explorer to refresh cached thumbnails.

## Where Did the History Page Go?

Starting in **v4.2.0**, History was merged into the single **Downloads** sidebar page under the **Completed** filter (alongside **Active**, **All**, and **Sessions & Batches**). No historical SQLite records were deleted, and navigating to `#history` opens **Downloads → Completed**.

## YouTube Extraction Errors (403 / 429 / Sign-In / PO Tokens)

- Ensure `yt-dlp` and `Deno` are installed and up to date in **Settings → Updates & Dependencies**.
- Rate limits (`429`), anti-bot verification, and Proof of Origin (PO) tokens cannot be bypassed by design. Wait before retrying or lower concurrency in **Settings → Downloads**.
- Optional non-Spotify cookie profiles can be imported in **Settings → YouTube & Cookies** (DPAPI-encrypted on Windows, never logged).

## Social Media Shows "Login Required" vs. Temporary Errors

- Intense Media Downloader displays **Login required** only when genuine authentication evidence is returned (not for HTTP 429, deleted posts, or parser failures).
- Click **Open Instagram / Threads / Facebook** to view/sign in via your browser, then retry, or configure an optional DPAPI-encrypted session in **Settings → Social Media**.

## Spotify Playlist Capped at 100 Tracks

- Public unauthenticated Spotify embed HTML commonly returns at most 100 tracks without a pagination cursor. Such collections are honestly marked **Partial**. Export the playlist to `.csv`, `.json`, or `.m3u/.m3u8` and use **Import List** or [Bulk Import](Bulk-Import).

## Clipboard Prompt or Auto-Paste

- Automatic clipboard monitoring is **OFF by default**. Use the **Paste** button for one-off imports (native Win32 clipboard access — no WebView permission popup).
- If monitoring is enabled under **Settings → General**, a **Clipboard watch ON** indicator appears in the status bar; click it to jump straight to Settings to disable.

## Logs & Diagnostics

- Open **Settings → Advanced & Logs** for live filtered diagnostics.
- Rotating redacted logs live at `%APPDATA%\Intense Media Downloader\logs\intense_media_downloader.log` (5 MB cap).

## Related Pages

- [Downloads and Failed](Downloads-and-Failed)
- [Music & Video](Music-and-Video)
- [Dependencies](Dependencies)
- [Privacy and Security](Privacy-and-Security)
