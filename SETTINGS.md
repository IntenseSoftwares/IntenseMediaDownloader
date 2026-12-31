# Settings Reference — Intense Media Downloader

All settings are validated, stored atomically at `%APPDATA%\Intense Media Downloader\settings.json`, and take effect without restarting the application.

| Section | Key Controls |
| :--- | :--- |
| **General** | Default download mode (`audio` / `video`), default output folder, startup tool checks, **optional clipboard link monitoring** (default **OFF**; requires explicit consent dialog before enabling; enforced in Rust backend), confirmation before library edits, auto-open output folder on completion. |
| **Audio** | Format (`MP3`, `M4A`, `AAC`, `OPUS`, `FLAC`, `WAV`), bitrate (`64–320 kbps`), custom bitrate (`32–512 kbps`), quality mode, tag embedding, square 1:1 album artwork embedding, filename template with live preview. |
| **Video** | Resolution (`Best` to `360p`), container (`MP4`, `MKV`, `WebM`), codec preference (`Auto`, `H.264`, `VP9`, `AV1`), audio preference, stream-copy merge, optional thumbnail embedding, video filename template. |
| **Folder Organization** | Spotify folder template (default albums: `Artist/Album`), playlist/release/video-channel templates, early Windows folder icon generation, artwork-vs-frame priority, first-frame fallback (**Video mode only** — Audio mode never uses video frames or ordinary video thumbnails), duplicate file policy (`Skip`, `Keep both`, `Overwrite`). |
| **Downloads** | Global scheduler concurrency (`1–8`), per-session playlist concurrency (`1–6`), retry attempts (`0–10`), exponential backoff, timeout, partial-download resume, duplicate detection. Updating concurrency wakes the scheduler immediately. |
| **Metadata & Artwork** | Metadata enrichment, MusicBrainz WS/2 (1 req/s), Cover Art Archive, iTunes Search API, max artwork dimension (`300–3000 px`), cache TTL. |
| **YouTube & Cookies** | Prioritize official YouTube Music Art Tracks (ATV), optional fallback to ordinary YouTube videos (off by default), default audio/video channel tabs, InnerTube/HTML fallback, masked non-Spotify cookie profiles. |
| **Spotify** | Zero-credential public metadata fetch, discovery search provider (`YouTube Music Songs ATV` / `yt-dlp ytsearch`), auto-match confidence threshold (default `0.90`), authorization mode. |
| **Social Media** | Anonymous public page resolution (default **ON**), Meta tokenless oEmbed preview assistance (default **ON**), preview metadata cache & TTL, per-host minimum request interval, oEmbed hourly cap (≤ 1,000 req/hr/endpoint), retry limit, per-host concurrency, default image/video formats & quality, folder template (`{platform}/{author}/{date}_{post_id}`), optional clean metadata JSON sidecar, and opt-in DPAPI-encrypted authenticated session management (default **OFF**; includes **Clear Social Session Data** and **Clear Preview Cache**). |
| **Device Connect** | Local Wi-Fi `IMD-DC-v1` pairing (default **OFF**), editable friendly device name, 6–12 digit PIN (Argon2id hashed), peer discovery & SAS pairing, paired device list with trust revocation, transfer history, independent opt-in **Automatically accept incoming pairing requests** (default **OFF**), and per-device **Automatically accept incoming download requests** (default **OFF**). |
| **Notifications & Sounds** | Separate preferences (`Neither`, `Windows Notification`, `Sound`, `Both`) for individual track, playlist/release, entire batch, entire queue completed, attention required, app/tool updates, Device Connect, and failure; master sound toggle; 4 built-in chimes (`Soft Chime`, `Crystal Bell`, `Warm Tone`, `Subtle Drop`) + custom `.wav`/`.mp3`/`.ogg`/`.m4a`/`.flac` import + native non-blocking `rodio` playback + Preview, volume slider (`0–100%`), Test Notification, and Restore Defaults. |
| **Updates & Dependencies** | Signed GitHub Releases app updater (separate 9-state workflow), startup app update check, external tool status (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`), update policy, `yt-dlp` channel (`Stable` / `Nightly`), optional verified FFmpeg fallback. |
| **Appearance** | Mode (`System`, `Light`, `Dark`, **`Liquid Glass`**) and 3 preserved accents (*Intense Indigo*, *Neutral Slate*, *Emerald*). Liquid Glass uses layered translucent surfaces, subtle highlights, lightweight blur on chrome/panels/modals/toasts, and automatic high-contrast fallbacks when blur is unavailable or reduced transparency is requested. |
| **Tutorials & Help** | Replay the 9-section full application tour, launch any individual page tutorial, reset completion flags, or re-enable the first-launch welcome dialog. |
| **Advanced & Logs** | Log level, custom binary locations, optional HTTP/SOCKS proxy, app data directory button, cache clearing, filterable live diagnostic logs. |
| **About & Privacy** | Product & publisher info, official website & GitHub links, embedded app updater, local-only privacy disclosure (no telemetry/analytics), third-party license summary. |

## Clipboard Keys in `settings.json`

- `clipboard_watch_enabled` (default `false`) — enables opt-in checking for single supported Spotify, YouTube, and direct URLs when the window regains focus.
- `clipboard_consent_granted` (default `false`) — recorded only when the user clicks **Enable** in the **Intense Media Downloader — Clipboard Access** dialog. Validation forces `clipboard_watch_enabled` back to `false` whenever `clipboard_consent_granted` is `false`.
- No clipboard contents or history are ever stored or uploaded.
