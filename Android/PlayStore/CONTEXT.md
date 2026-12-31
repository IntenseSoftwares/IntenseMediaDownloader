# Android/PlayStore - Google Play compliant universal link edition

One job: provide an independent, Google Play compliant Android Studio project (`com.intensesoftwares.intensemediadownloader.playstore`) for saving supported direct open-web files, non-DRM HLS streams, and sending links to a paired Windows Intense Media Downloader instance over local Wi-Fi (`IMD-DC-v1`).

## Separation & CI Policy
- Strictly separated from `Android/Uncensored/` (own Gradle root, package ID, signing, icons, and storage).
- **Never** compiled by GitHub Actions. Open `Android/PlayStore/` directly in Android Studio to build and sign manually for Play Store submission.
- Contains NO `yt-dlp`, NO `youtubedl-android`, NO YouTube/Spotify/Meta platform extraction logic, and NO DRM/anti-bot bypasses.
