# Google Play release checklist

## Project identity

- Package ID: `com.intensesoftwares.intensemediadownloader`
- Kotlin and resource namespace: `com.intensesoftwares.intensemediadownloader.playstore`
- Display label: `Intense Media Downloader`
- Version: `5.1.0` (`versionCode 50100`)
- SDK levels: minimum 26, compile 36, target 36
- This is the manual Play Store project. Do not build or publish the Uncensored edition in its place.

Google Play's target API level requirement requires new apps and updates to target API 36 or higher from August 31, 2026. This project targets API 36. See [Target API level requirements](https://support.google.com/googleplay/android-developer/answer/11926878).

## Release outputs and checks

- AAB: `app/build/outputs/bundle/release/app-release.aab`
- APK: `app/build/outputs/apk/release/app-release-unsigned.apk` when no keystore is configured.
- Checksums: `app/build/outputs/release-artifacts.sha256`
- Run `.\build-release.ps1` for an unsigned verification build, or `.\build-release.ps1 -RequireSigning` when your local upload keystore is configured.
- No keystore is committed or created automatically. Do not upload unsigned artifacts to Play Console.

## Signing setup

Create and store your own upload keystore outside this repository (via Android Studio **Build > Generate Signed App Bundle / APK** or local `keystore.properties` / `IMD_PLAYSTORE_*` env vars). Enable Play App Signing in Play Console.

## Manifest permissions

- `INTERNET`: user-requested HTTPS downloads and optional local Wi-Fi Device Connect transfers.
- `ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`: normal (install-time, non-runtime) permissions for optional local Wi-Fi mDNS/UDP discovery in Device Connect.
- `POST_NOTIFICATIONS`: optional runtime permission (Android 13+) for download progress, completion, failure, and pairing notifications.
- `FOREGROUND_SERVICE` and `FOREGROUND_SERVICE_DATA_SYNC`: used strictly by `DownloadService` for user-initiated active downloads with visible progress and Cancel action. Stops immediately when work completes, cancels, pauses, or hits Android 15/16's `onTimeout()` limit.
- No storage, all-files, location, contacts, camera, microphone, or media-library permissions (`READ_MEDIA_*` / `READ_EXTERNAL_STORAGE` / `WRITE_EXTERNAL_STORAGE`) are declared.
- Local file tools (Image Converter, Media Converter, Archive Extract/ZIP, Bulk Link Import, Custom Notification Sound) use the Android Storage Access Framework (`OpenDocument` / `OpenMultipleDocuments`).
- Downloads save to `Download/IntenseMediaDownloader/` via `MediaStore.Downloads` (API 29+) or app-specific storage (`Download/IntenseLinkDownloader/` retained for legacy compatibility).

## Foreground service declaration & demo video plan

Complete **App content > Foreground service permissions** in Play Console for `dataSync` (user-initiated file/media download):
1. Start a screen recording on an Android 15/16 device.
2. Open **Intense Media Downloader** and paste a public legal HTTPS file URL (e.g., W3C sample PDF or an open-license large MP4).
3. Tap **Download**.
4. Pull down the notification shade to show the ongoing progress notification with **Cancel**.
5. Minimize the app to the home screen to show the download continues while user-perceptible.
6. Show either completion notification (with **Open** action) or tapping **Cancel** to immediately stop the service and remove the notification.
7. Explain user impact honestly: deferring or killing active transfers causes incomplete downloads and forces users to restart or manually resume large files.

Note: Device Connect runs **only in-process while the app is open** and does NOT run an idle background foreground service.

## Data safety and privacy policy

- No app accounts, ads, analytics, crash reporting SDKs, telemetry, or developer-operated backend servers exist in this build.
- Direct download requests go straight from the user's device to the user-entered HTTPS origin.
- Optional Device Connect sends user-selected links over encrypted local Wi-Fi (`IMD-DC-v1`: Ed25519 + X25519 + HKDF-SHA256 + ChaCha20-Poly1305) directly to a paired device on the same LAN. No cloud relay is used.
- Device Connect identity keys, Argon2id PIN hash/secret, and paired shared secrets are stored locally in `EncryptedSharedPreferences`.
- Privacy Policy: `https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/`
- Terms of Use: `https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/`

## Functionality, UI, and transparency disclosures

- The home screen uses a minimalist universal one-input workflow ("Paste or enter a link" + single "Download" action) with automatic detection and routing. No provider-specific grid, tabs, or logos are shown on the home screen.
- **Supported locally:** Direct publicly accessible HTTPS files (with Range pause/resume, Content-Disposition filenames, MIME extensions, retry/backoff, and size verification) and finite non-DRM HTTPS HLS (`.m3u8`) playlists (including `#EXT-X-MAP`, `#EXT-X-BYTERANGE`, quality variants, and separate non-DRM audio rendition muxing via built-in Android `MediaExtractor`/`MediaMuxer`).
- **Rejected honestly:** Live HLS streams, encrypted/DRM streams (AES-128, SAMPLE-AES, Widevine, FairPlay, PlayReady), `#EXT-X-DISCONTINUITY`, LL-HLS parts, cleartext HTTP local downloads, embedded URL credentials, private/local-network SSRF URLs, and third-party streaming platforms requiring platform extraction.
- **Local tools:** Image converter (`PNG`, `JPG`, `WEBP`), native Android media converter/remux (`M4A`, `WAV`, `MP4`), and pure-Java archive tools (`ZIP`, `TAR.GZ` / `TGZ` extract with path-traversal and size guards + Create `ZIP`).
- Store listing metadata must accurately describe the above capabilities (and note that users may only download content they have permission to save). Never claim "downloads any link".
- **Review instructions:** The downloader works without signing in or pairing. Optional Device Connect requires a second Intense Media Downloader instance on the same local Wi-Fi network.

## Excluded from Play Store (retained in `Android/Uncensored/`)

- `youtubedl-android` (`yt-dlp` + bundled Python/FFmpeg native binaries)
- Platform-specific extractors (YouTube, YouTube Music, Spotify oEmbed-to-YouTube-Music matching, Instagram, Threads, Facebook)
- `READ_MEDIA_AUDIO` device music library scanning (not needed when using SAF document pickers)
- Persistent background `DeviceConnectHostService` foreground listener
- Cleartext HTTP local downloads (`usesCleartextTraffic="false"`)
