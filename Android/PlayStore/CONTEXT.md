# Android/PlayStore - Google Play compliant universal link edition

One job: provide an independent, Google Play compliant Android Studio project (`com.intensesoftwares.intensemediadownloader`, display name `Intense Media Downloader`, v5.1.0 / `50100`, `minSdk 26`, `compileSdk 36`, `targetSdk 36`) featuring a minimal one-input link downloader UX, full queue/history/pause/resume/retry management, finite non-DRM HLS downloading (including byte-range and separate non-DRM audio muxing), bulk link file import, on-device image/media/archive tools, customizable notification channels/sounds, System/Light/Dark/Liquid Glass themes, and optional local Wi-Fi Device Connect (`IMD-DC-v1`, in-process while open).

## Separation, Legal & CI Policy
- Strictly separated from `Android/Uncensored/` (own Gradle root, package ID, signing, icons, database, and storage).
- **Never** compiled by GitHub Actions. Open `Android/PlayStore/` directly in Android Studio to build and sign manually for Play Store submission.
- Links in Settings to the canonical unified Privacy Policy (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/`) and Terms of Use (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/`).
- Contains NO `yt-dlp`, NO `youtubedl-android`, NO bundled FFmpeg binaries, NO YouTube/Spotify/Meta platform extraction logic, NO cookies/authentication extraction, and NO DRM/anti-bot bypasses.
