# Android Play Store Edition

**Display Name:** `Intense Media Downloader`  
**Package ID:** `com.intensesoftwares.intensemediadownloader`  
**Namespace:** `com.intensesoftwares.intensemediadownloader.playstore`  
**Version:** `7.1.0` (`versionCode 70100`)  
**Minimum Android:** Android 8.0 (API 26) · **Target SDK:** Android 16 (API 36)  
**Source Directory:** `Android/PlayStore/`  
**Privacy Policy (all editions):** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/  
**Terms of Use (all editions):** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/  
**Distribution:** Manual Android Studio builds and Google Play submission (never built in CI). **Published via testing access.**

## How to Access on Google Play (Testing Access)

1. Join the Google Group: https://groups.google.com/g/intensemediadownloader
2. Opt in to testing: https://play.google.com/apps/testing/com.intensesoftwares.intensemediadownloader
3. Wait about a minute, then open the Google Play Store listing: https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader

> Need more frequent updates on Android? Grab **[[Android Uncensored]]** (`Intense Media Downloader +`). Using desktop? Download **[[Windows Application]]**.

## Rating & Cross-Edition Discovery

- Includes policy-compliant Google Play In-App Review prompts (`com.google.android.play:review-ktx:2.0.2`) triggered occasionally after completed-download milestones (first prompt after 3 completed downloads, then at most once every 30 days and 10 new downloads, max 5 auto prompts, with no pre-gate questions).
- **Settings → About** includes a manual **Rate on Play Store** link.
- **Settings → Other Editions** points users to the Windows desktop edition and Android Uncensored (`+`) for more frequent updates.

## Features & Separation

This edition is strictly separated from `Android/Uncensored/` (own Gradle root, package ID, clean dot-free `IMD` launcher icon, signing config, SQLite database `imd_playstore.db`, preferences, notification channels, and storage root `Download/IntenseMediaDownloader/`):

- **Never** compiled by GitHub Actions. Open `Android/PlayStore/` directly in Android Studio to build and sign manually.
- **Full feature parity with `Android/Uncensored/`:** Bundles `youtubedl-android` (`yt-dlp` + FFmpeg `0.18.1`) for YouTube, YouTube Music, public Spotify oEmbed metadata matching, public Instagram/Threads/Facebook, direct HTTP/HTTPS, and non-DRM HLS playlists (including `#EXT-X-MAP`, `#EXT-X-BYTERANGE`, quality variants, and separate non-DRM audio muxing via Android `MediaExtractor`/`MediaMuxer`), plus offline image (`PNG`, `JPG`, `WebP`), media (`MP3`, `M4A`, `OPUS`, `FLAC`, `WAV`, `MP4`, `MKV`, `WebM` with Android codec fallback), and archive (`ZIP`, `TAR.GZ` / `TGZ`) conversion, and on-demand Music Library scan.
- **Minimal 5-tab Jetpack Compose interface** (**Home**, **Queue**, **Tools**, **Devices**, **Settings**) with **System**, **Light**, **Dark**, and **Liquid Glass** themes (seamless radial backdrop with translucent specular-bordered surfaces and higher-opacity fallback below Android 12).
- **One-input universal Home screen:** Single link input (`"Input link to download"`) revealing per-download settings after link entry, **Paste**, **Import file**, and active status card.
- **Queue & history management:** Local SQLite database (`imd_playstore.db`), persistent queue recovery across restarts, pause/resume/retry/cancel, configurable concurrency (1–4, tuned by Resource Profile), duplicate link skipping, and **Open / Share / Delete** actions.
- **Bulk link file import:** Local in-memory extractor for `.txt`, `.csv`, `.md`, `.html`, `.json`, and `.zip` via Android's Storage Access Framework (`OpenDocument`).
- **Storage & permissions:** Saves to public `Download/IntenseMediaDownloader/` via `MediaStore.Downloads` (API 29+) or app-specific storage. Declares `INTERNET`, Wi-Fi discovery permissions (`ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`), `FOREGROUND_SERVICE` / `FOREGROUND_SERVICE_DATA_SYNC`, optional `POST_NOTIFICATIONS`, on-demand `READ_MEDIA_AUDIO` (API 33+) / `READ_EXTERNAL_STORAGE` (max SDK 32) for Music Library scan, and `WRITE_EXTERNAL_STORAGE` (max SDK 28).
- **Notifications & sounds:** Versioned Android 8+ Notification Channels (`channelEpoch`), built-in chimes, custom SAF audio import, preview volume slider, and channel settings shortcut.
- **In-app legal links:** Settings links directly to the canonical **Privacy Policy** and **Terms of Use** pages.
- **Device Connect (`IMD-DC-v1`):** Optional background-capable local Wi-Fi pairing and encrypted queue transfer (off by default). Receivers always re-classify URLs locally.
- **Public social image/carousel extraction & preview:** Preserves original JPEG/PNG/WebP/GIF images and multi-image carousels in `Auto` mode for Instagram, Threads, and Facebook (no login/DRM bypass), with `Preview Media`, lazy thumbnail carousel, multi-select category filter chips with live counts (`All`, `Images`, `Videos`, `GIFs` — empty categories omitted), `Select Visible / Deselect All`, `48dp` minimum touch targets, and full-screen zoom/pan + video `MediaPreviewDialog` (tapping preview never starts a download).
- **Per-device Resource Profile & image quality 100 (v7.1.0):** Choose **Battery Saver**, **Balanced**, **Performance**, or **Max Throughput** in Settings (never synced across devices). Default lossy image quality is **`100`** (existing saved preferences preserved; lossless PNG ignores lossy quality).
- **First-launch defaults:** Fresh installs default to **Liquid Glass** (existing user theme choices are preserved on upgrade) and check `yt-dlp` once on Home with an inline **Update yt-dlp now** prompt. No GitHub APK updater is included in this edition (updates come from Google Play).
- **Google Play policy note:** Bundling `yt-dlp`/self-updating executables, platform extractors (YouTube/Instagram/etc.), `READ_MEDIA_AUDIO`, `extractNativeLibs=true`, and background `DeviceConnectHostService` carries Google Play review risk and may require policy adjustments or Play Console declarations over time.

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
