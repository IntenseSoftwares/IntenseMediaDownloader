# Android Play Store Edition

**Display Name:** `Intense Media Downloader`  
**Package ID:** `com.intensesoftwares.intensemediadownloader`  
**Namespace:** `com.intensesoftwares.intensemediadownloader.playstore`  
**Version:** `5.1.0` (`versionCode 50100`)  
**Minimum Android:** Android 8.0 (API 26) · **Target SDK:** Android 16 (API 36)  
**Source Directory:** `Android/PlayStore/`  
**Privacy Policy (all editions):** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/  
**Terms of Use (all editions):** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/  
**Distribution:** Source-only Android Studio project for manual builds and Google Play submission. **Not yet published on Google Play.**

## Design & Policy Compliance

This edition is strictly separated from `Android/Uncensored/` (own Gradle root, package ID, clean dot-free `IMD` launcher icon, signing config, SQLite database, and storage):

- **Never** compiled by GitHub Actions.
- Contains **no** `yt-dlp`, **no** `youtubedl-android`, **no** bundled FFmpeg binaries, **no** YouTube/Spotify/Meta platform extraction logic, **no** cookie/auth extraction, and **no** DRM or anti-bot bypasses.
- **Minimal 5-tab Jetpack Compose interface** (**Home**, **Queue**, **Tools**, **Connect**, **Settings**) with **System**, **Light**, **Dark**, and **Liquid Glass** themes (seamless radial backdrop with translucent specular-bordered surfaces and higher-opacity fallback below Android 12).
- **One-input universal Home screen:** Single link input (`Paste or enter a link`), live validation, **Download** action, optional format selector shown only for multi-variant streams, **Paste**, **Import file**, and active status card — zero provider grids, logos, or website lists.
- **Queue & history management:** Local SQLite database (`imd_playstore.db`), persistent queue recovery across restarts, HTTP `Range` + `If-Range` pause/resume, retry/cancel, configurable concurrency (1–3), duplicate link skipping, and **Open / Location / Share / Delete** actions.
- **Direct HTTPS & finite non-DRM HLS downloads:** Supports publicly accessible HTTPS files (with `Content-Disposition`, MIME extension inference, retry/backoff, and size verification) and finite non-DRM HTTPS HLS playlists (including `#EXT-X-MAP`, `#EXT-X-BYTERANGE`, quality variants, and separate non-DRM audio muxing via Android `MediaExtractor`/`MediaMuxer`). Rejects live, encrypted/DRM, discontinuity, LL-HLS, and cleartext HTTP streams.
- **Bulk link file import:** Local in-memory extractor for `.txt`, `.csv`, `.md`, `.html`, `.json`, and `.zip` via Android's Storage Access Framework (`OpenDocument`).
- **On-device Tools (zero native binaries):** Image conversion (`PNG`, `JPG`, `WebP`), native Android media conversion/remux (`M4A`, `WAV`, `MP4`), and pure-Java archive extraction/creation (`ZIP`, `TAR.GZ` / `TGZ` via `commons-compress` with path-traversal and 512 MB size guards).
- **Storage & permissions:** Zero broad storage or media-library permissions (`READ_MEDIA_*` / `READ_EXTERNAL_STORAGE` / `WRITE_EXTERNAL_STORAGE`). Saves to public `Download/IntenseMediaDownloader/` via `MediaStore.Downloads` (API 29+) or app-specific storage (retaining legacy internal path compatibility). Declares `INTERNET`, normal Wi-Fi discovery permissions (`ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`), `FOREGROUND_SERVICE` / `FOREGROUND_SERVICE_DATA_SYNC` (`DownloadService` with `onTimeout()` handling), and optional `POST_NOTIFICATIONS`.
- **Notifications & sounds:** Versioned Android 8+ Notification Channels (`channelEpoch`), 4 built-in chimes, custom SAF audio import, preview volume slider, and channel settings shortcut.
- **In-app legal links:** Settings links directly to the canonical **Privacy Policy** and **Terms and Conditions** pages.
- **Device Connect (`IMD-DC-v1`, in-process while open):** Optional local Wi-Fi pairing and encrypted link transfer without an idle background foreground service. Receivers always re-classify URLs locally.

## Building & Signing Manually in Android Studio

1. Open `Android/PlayStore/` in Android Studio.
2. Wait for Gradle sync to complete (`compileSdk = 36`, `targetSdk = 36`, JDK 17/21, Gradle 8.14.3).
3. Generate your own upload keystore outside the repository (never commit it):
   ```powershell
   keytool -genkeypair -v -keystore imd-playstore-upload.jks -keyalg RSA -keysize 4096 -validity 10000 -alias upload
   ```
4. Create `Android/PlayStore/keystore.properties` (gitignored) with `storeFile`, `storePassword`, `keyAlias`, and `keyPassword` — or set `IMD_PLAYSTORE_KEYSTORE_PATH`, `IMD_PLAYSTORE_KEYSTORE_PASSWORD`, `IMD_PLAYSTORE_KEY_ALIAS`, and `IMD_PLAYSTORE_KEY_PASSWORD`.
5. Build signed release artifacts with **Build → Generate Signed App Bundle / APK** or `.\build-release.ps1 -RequireSigning`.
6. Do **not** commit keystores, `keystore.properties`, `local.properties`, or signing passwords to Git.

> The Play Store edition uses the clean dot-free `IMD` logo and standard name (**Intense Media Downloader**), strictly separate from **Intense Media Downloader +** (`Android/Uncensored/`).
