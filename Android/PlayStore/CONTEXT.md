# Android/PlayStore - full-featured independent Android edition

One job: provide an independent Android Studio project (`com.intensesoftwares.intensemediadownloader`, display name `Intense Media Downloader`, v5.1.0 / `50100`, `minSdk 26`, `compileSdk 36`, `targetSdk 36`) with full feature parity to `Android/Uncensored/` (yt-dlp + FFmpeg, YouTube/YouTube Music/Spotify public oEmbed/Instagram/Threads/Facebook/M3U8/HLS/direct HTTP(S) downloads, bulk link import, local image/media/archive conversion, on-demand Music Library scan, full queue/history/pause/resume/retry management, notification channels/sounds, System/Light/Dark/Liquid Glass themes, and background-capable Wi-Fi Device Connect via `IMD-DC-v1`), paired with a minimal one-input home screen (`"Input link to download"` revealing per-download settings after link entry) and compact main Settings.

## Separation, Legal & CI Policy
- Strictly separated from `Android/Uncensored/` (own Gradle root, package ID, signing, icons, database `imd_playstore.db`, preferences, notification channels, and storage root `Download/IntenseMediaDownloader/`).
- **Never** compiled by GitHub Actions. Open `Android/PlayStore/` directly in Android Studio to build and sign manually.
- Links in Settings to the canonical unified Privacy Policy (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/`) and Terms of Use (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/`).
- Note: Bundling `yt-dlp`/self-updating executables, platform extractors (YouTube/Instagram/etc.), `READ_MEDIA_AUDIO`, `extractNativeLibs=true`, and background `DeviceConnectHostService` carries Google Play review risk and may require policy adjustments or Play Console declarations before public submission.
