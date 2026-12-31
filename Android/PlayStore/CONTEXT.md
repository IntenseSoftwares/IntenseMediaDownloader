# Android/PlayStore - Google Play compliant universal link edition

One job: provide an independent, Google Play compliant Android Studio project (`com.intensesoftwares.intensemediadownloader`, display name `Intense Media Downloader`, v5.1.0 / `50100`) for saving supported direct open-web HTTPS files and finite non-DRM HLS streams, viewing/opening/sharing saved files, and sending links to a paired Windows Intense Media Downloader instance over local Wi-Fi (`IMD-DC-v1`).

## Separation, Legal & CI Policy
- Strictly separated from `Android/Uncensored/` (own Gradle root, package ID, signing, icons, and storage).
- **Never** compiled by GitHub Actions. Open `Android/PlayStore/` directly in Android Studio to build and sign manually for Play Store submission.
- Includes System, Light, Dark, and **Liquid Glass** themes (seamless radial backdrop with translucent specular-bordered surfaces and higher-opacity fallback below Android 12).
- Links in Settings to the public Privacy Policy (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/`) and Terms & Conditions (`https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms-and-conditions/`).
- Contains NO `yt-dlp`, NO `youtubedl-android`, NO YouTube/Spotify/Meta platform extraction logic, and NO DRM/anti-bot bypasses.
