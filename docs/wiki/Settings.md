# Settings

All settings are validated and persisted atomically to `%APPDATA%\Intense Media Downloader\settings.json`. Changes apply immediately after clicking **Save Settings** (a live **Unsaved changes / Saving… / Saved** status pill appears immediately beside **Save Settings** with ARIA live announcements; save errors retain the unsaved indicator).

The Settings sidebar contains **16 sections** in this exact order:

| # | Section | Key Controls |
| :--- | :--- | :--- |
| 1 | **General** | Default download mode (`audio` / `video`), default output folder, startup tool checks, **optional clipboard link monitoring** (default **OFF**, requires explicit consent dialog enforced in Rust), library edit confirmations, auto-open output folder on completion. |
| 2 | **Audio** | Format (`MP3`, `M4A`, `AAC`, `OPUS`, `FLAC`, `WAV`), preset bitrate (`64–320 kbps`) or custom (`32–512 kbps`), quality mode, tag embedding, square 1:1 album artwork embedding (Audio mode only uses verified official music artwork), filename template with live preview. |
| 3 | **Video** | Resolution (`Best` to `360p`), container (`MP4`, `MKV`, `WebM`), codec preference (`Auto`, `H.264`, `VP9`, `AV1`), audio preference, stream-copy merge, optional thumbnail embedding, video filename template. |
| 4 | **Folder Organization** | Spotify folder template (default `Artist/Album`), playlist/release/video-channel templates, early Windows folder icon generation, artwork-vs-frame priority, first-frame fallback (**Video mode only**), duplicate file policy (`Skip`, `Keep both`, `Overwrite`). |
| 5 | **Downloads** | **Device Resource Profile** (`Battery Saver`, `Balanced`, `Performance`, `Maximum Throughput`, `Custom` — per-device only), global scheduler concurrency (`1–12`), per-session playlist concurrency (`1–8`), conversion concurrency (`1–6`), retry attempts (`0–10`), exponential backoff, timeout, partial-download resume, duplicate detection, and buffer/batch/polling controls. Updating concurrency wakes `JobScheduler` immediately. |
| 6 | **Metadata & Artwork** | Metadata enrichment, MusicBrainz WS/2 (1 req/s), Cover Art Archive, iTunes Search API, max artwork dimension (`300–3000 px`), cache TTL. |
| 7 | **YouTube & Cookies** | Prioritize official YouTube Music Art Tracks (ATV), optional fallback to ordinary YouTube videos (off by default), default audio/video channel tabs, InnerTube/HTML fallback, masked non-Spotify cookie profiles. |
| 8 | **Spotify** | Zero-credential public metadata fetch, discovery search provider (`YouTube Music Songs ATV` / `yt-dlp ytsearch`), auto-match confidence threshold (default `0.90`), authorization mode. |
| 9 | **Social Media** | Anonymous public resolution (default **ON**), Meta tokenless oEmbed preview assistance (default **ON**), preview metadata cache & TTL, per-host minimum request interval, oEmbed hourly cap (≤ 1,000 req/hr/endpoint), retry limit, adaptive per-host concurrency (`1–8`), raised safe X & generic discovery caps (`500` default / `10,000` max items, `100`/`50` default / `500` max pages), default image quality **`100`** (lossless formats ignore lossy slider; original mode never re-encodes), folder template (`{platform}/{author}/{date}_{post_id}`), optional clean metadata JSON sidecar, **Authentication** (`Import Netscape cookies.txt` with profile label, consent-gated `Import from Browser` for Chrome/Edge/Brave/Firefox including `Instagram`, `Facebook`, `Threads`, `X`, and `Pixiv` scopes, `Verify Session`, isolated priority-ordered cookie profiles with automatic fallback only on confirmed expiry, **Clear Social Session Data**, **Clear Preview Cache**), and persistent **Authentication Help** tutorial. |
| 10 | **Device Connect** | Local Wi-Fi `IMD-DC-v1` pairing (default **OFF**), editable friendly device name, 6–12 digit PIN (Argon2id hashed), peer discovery & SAS pairing, paired device list with trust revocation, transfer history, independent opt-in **Automatically accept incoming pairing requests** (default **OFF**), and per-device **Automatically accept incoming download requests** (default **OFF**). |
| 11 | **Notifications & Sounds** | Independent rules (`Neither`, `Windows notification`, `Sound`, `Both`) for individual download, playlist/release, entire batch, entire queue completed, attention required, social media batch, universal/direct/M3U8 download, conversion, app/tool updates, Device Connect, and failure; persistent event deduplication across restarts; sound toggle; playback **volume slider (`0–100%`, default `70%`, `0%` = silent)**; 4 synthesized WAV chimes (`Soft Chime`, `Crystal Bell`, `Warm Tone`, `Subtle Drop`) + custom `.wav`/`.mp3`/`.ogg`/`.m4a`/`.flac` import (≤ 5 MB) with native `rodio` playback and preview. |
| 12 | **Updates & Dependencies** | Signed GitHub Releases app updater (9-state workflow), startup app update check, core tool status (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`), `yt-dlp` channel (`Stable` / `Nightly`), optional verified FFmpeg fallback, optional engine inspection (`libvips`, `Pandoc`, `LibreOffice`, `7-Zip`), and **Allow local/private network URLs** toggle (SSRF control, off by default). |
| 13 | **Appearance** | Mode (`System`, `Light`, `Dark`, **`Liquid Glass`**) and 3 accents (**Intense Indigo**, **Neutral Slate**, **Emerald**). Liquid Glass applies translucent surfaces, specular hairline borders, restrained `backdrop-filter` blur on structural panels/chrome, and high-contrast fallbacks when blur is unavailable or reduced transparency is preferred. |
| 14 | **Tutorials & Help** | Replay the 9-section full application tour, launch any individual page tutorial, reset tutorial completion flags, or re-enable the first-launch welcome dialog. |
| 15 | **Advanced & Logs** | Log level, custom binary locations (`yt-dlp`, `Deno`, `FFmpeg` dir, `libvips`, `Pandoc`, `LibreOffice`, `7-Zip`), optional HTTP/SOCKS proxy, app data directory button, cache clearing, filterable live diagnostic logs. |
| 16 | **About & Privacy** | Product & publisher info, official website & GitHub links, embedded app updater, local-only privacy disclosure (no telemetry/analytics), third-party license summary. |

## Clipboard Keys

- `clipboard_watch_enabled` (default `false`)
- `clipboard_consent_granted` (default `false`)

`settings.rs` validation forces `clipboard_watch_enabled` back to `false` whenever `clipboard_consent_granted` is `false`.

## Related Pages

- [Dependencies](Dependencies)
- [Tutorials and Help](Tutorials-and-Help)
- [Privacy and Security](Privacy-and-Security)
