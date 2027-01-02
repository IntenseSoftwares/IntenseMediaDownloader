# Troubleshooting — Intense Media Downloader

## Downloads Stay Pending, Ready, or Awaiting Approval

- **Needs Review / Needs Authorization:** In Audio Mode, tracks without a matching official YouTube Music Art Track (`MUSIC_VIDEO_TYPE_ATV`) pause intentionally instead of silently downloading a normal video upload. Open **Downloads** or **Failed → Review**, choose a source, confirm permission if requested, and click **Approve & Queue**.
- **Ready:** The track is approved and authorized, and is waiting for an open concurrency slot (`concurrency` globally, `playlist_concurrency` per multi-job session in **Settings → Downloads**). It starts automatically as soon as an active slot frees up.
- **Paused after restart:** If the app closed while a download was running, startup recovery reconciles orphaned `running` jobs to **Paused** so valid `.part` files are preserved. Click **Resume** on the recovery banner or in **Downloads** / **Failed**.
- **Stuck after an error:** Open **Failed**, expand **Diagnostics** to read the exact stage status and error message, and check **Settings → Advanced & Logs** for details.

## Clipboard Permission Prompt

Intense Media Downloader uses native Windows clipboard commands rather than WebView `navigator.clipboard.readText()`. Automatic clipboard monitoring is **off by default**.

- Use the **Paste** button on **Music & Video** or **M3U8 & Direct** for one-off pastes.
- Enable **Optional clipboard link monitoring** in **Settings → General** only if you want link detection when switching back to the app (requires clicking **Enable** in the in-app consent dialog).
- Look for **Clipboard watch ON** in the status bar to verify whether monitoring is enabled, and click it to jump directly to Settings to turn it off.

## YouTube Extraction Errors (HTTP 403 / 429 / Sign-in / PO Tokens)

- Ensure **`yt-dlp`** and **`Deno`** are installed and current in **Settings → Updates & Dependencies**.
- Note: Even with Deno installed, YouTube occasionally enforces rate limits (`429`), anti-bot verification, or Proof of Origin (PO) token requirements. Intense Media Downloader does **not** bypass DRM, paywalls, account restrictions, or bot challenges.
- Wait before retrying if you hit HTTP 429, or lower concurrency in **Settings → Downloads**.
- Optional non-Spotify Netscape cookies can be imported in **Settings → YouTube & Cookies** for compatible providers. Raw cookie values are never logged or displayed.

## Social Media: X Profiles, Sign-In, Instagram Verification, Login Walls & Rate Limits

- **X profile shows no media or only asked for login:** X profile timelines and `/media` tabs require an enabled, authorized X cookie profile (`x.com` / `twitter.com` cookies). Individual public status URLs (`x.com/<user>/status/<id>`) still resolve anonymously. Profile avatars and banners are intentionally excluded from downloadable media.
- **X Sign-In opens in your default browser (no blank white window):** Starting with v7.0.1, **Sign in to X** opens a helper modal with **Open X in default browser**, **Import session**, **Import from browser**, and **Verify session** rather than launching an embedded WebView2 popup that could hang white.
- **Multiple cookie profiles & automatic fallback:** Enable/disable and order profiles in **Settings → Social Media** or **YouTube & Cookies**. Only enabled profiles matching the target host/provider are tried, and IMD rotates strictly on confirmed expired/rejected sessions — never on HTTP 429 rate limits, challenges, MFA, network failures, or generic HTTP 403s.
- **X cap reached or partial results:** Increase `x_max_profile_items` (default `500`, cap `10,000`) or `x_max_pages` (default `100`, cap `500`) in **Settings → Social Media** or click **Continue discovery** to resume from the saved cursor checkpoint without duplicating already queued items.
- **Pixiv artwork / gallery requires sign-in or returns 403/429:** Import your own encrypted **Pixiv** browser cookies (or Netscape `cookies.txt`) via **Connect Pixiv Session** inside **Universal Downloader** (or **Settings → Social Media**). Raw username/password login is never supported, and session cookies are never sent to `i.pximg.net`. On HTTP 429, wait for the reported cooldown rather than retrying aggressively.
- **Image quality slider disabled for PNG:** Default lossy image quality is **`100`** for formats that accept a quality parameter (JPEG, `libvips`/FFmpeg WebP, etc.). Lossless formats like PNG ignore lossy quality, and **Original** mode never re-encodes files.
- **False CAPTCHA warnings eliminated (v4.4.1):** Ordinary Instagram pages referencing `captcha` or `recaptcha` in JavaScript bundles, allowlists, route maps, or CSS variables are no longer misclassified as anti-bot challenges.
- **Genuine CAPTCHA / checkpoint (`Awaiting browser verification`):** Anonymous extraction stops immediately without looping or bypassing. Follow the contextual **Having trouble downloading this post?** guide in the preview card (or **Settings → Social Media → Authentication Help**): open the post in Chrome, complete verification personally, export **Netscape** `cookies.txt` using the third-party [`Get cookies.txt LOCALLY`](https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc) extension (**recommended**), import via **Import Netscape cookies.txt**, or use consent-gated **Import from Browser** (Chrome 127+ Application-Bound Encryption is never bypassed). Verify with **Verify Session**, enable **optional authenticated fallback**, save settings, and click **Retry with Authorized Session**. Note that not every challenged or private post is guaranteed to succeed even with cookies.
- **Audience-restricted / login-gated (`Awaiting authorization`):** Shown when Instagram reports private, login-required, or audience-restricted content (e.g. *"This content isn't available to everyone"*). Cover thumbnails are clearly labeled **Preview only** with no Download button.
- **HTTP 429 (`Rate limited`):** Handled separately from login requirements. Honours `Retry-After` with a per-host cooldown and stops immediately; Threads and Facebook keep working independently.
- **Carousel completeness:** For Instagram posts and Reels, `yt-dlp` runs isolated without `--no-playlist` so multi-item carousels enumerate completely, while `--playlist-items <index>` selects individual items during download. Optional user-installed `gallery-dl` (never bundled) parses JSONL output, reports exit codes/redacted stderr, and passes cookies only when explicitly enabled.

## Missing or Outdated Tools / App Updater

- External tool updates (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`) are separate from the application updater in **Settings → Updates & Dependencies**.
- If automatic app updates say the publisher public key is not configured in a source build, download releases manually from GitHub Releases.
- Tool downloads are staged, SHA-256 verified, version-checked, and swapped atomically with rollback protection.

## Spotify Playlist Caps at 100 Tracks

- Spotify's unauthenticated public embed HTML commonly caps playlists at 100 tracks with no pagination cursor.
- Intense Media Downloader marks these collections as **Partial** honestly and never fabricates missing tracks. Export the playlist to `.csv`, `.json`, or `.m3u/.m3u8` and click **Import List** on **Music & Video** (or use **Bulk Import**).

## Audio Album Artwork Is Missing or Pending

- In **Audio** mode, ordinary YouTube video thumbnails (`i.ytimg.com`, non-square banners, or video frames) are intentionally rejected so they never overwrite album or release folder icons.
- Tracks awaiting manual review hold artwork uncommitted until you approve an official music candidate in **Downloads** or **Failed → Review**.
- Missing artwork never blocks an audio download; existing folder icons or neutral fallbacks are preserved. Thumbnail `.sha256` sidecars are no longer generated (and legacy sidecars are safely removed automatically without deleting real images).

## Windows Folder Icon Does Not Update Immediately

- Windows Explorer aggressively caches folder icons. Intense Media Downloader sets `+s +r` on the folder, `+h +s` on `desktop.ini`, `+h` on `album_cover.ico`, and broadcasts `SHChangeNotify`.
- If Explorer still shows an old icon, press `F5` inside the parent folder or reopen Explorer.
- Folder icon failures never cancel or fail an otherwise successful media download.

## Upscaled Lossy / Lossy-to-Lossless Warnings

- If a source stream is lossy (for example 128 kbps AAC or Opus) and you export as 320 kbps MP3 or FLAC/WAV, FFprobe reports this honestly. Re-encoding cannot restore audio fidelity absent from the source stream.

## Android Uncensored APK Installation Issues

- **App not installed / signature conflict (`INSTALL_FAILED_UPDATE_INCOMPATIBLE`):** Pre-v7.0.2 GitHub Actions builds of `Android/Uncensored/` signed with ephemeral debug keystores. Starting with v7.0.2, CI requires persistent publisher signing secrets (`ANDROID_KEYSTORE_*`) and fails closed if missing so future releases upgrade in place smoothly. If updating from an older debug-signed APK whose certificate differs, uninstall that old APK once before installing the production-signed release.
- **ABI / split mismatch (`INSTALL_FAILED_NO_MATCHING_ABIS`):** Always prefer the universal APK (`Intense-Media-Downloader-Plus-Android-Uncensored.apk`, covering `arm64-v8a`, `armeabi-v7a`, and `x86_64`) or match your device architecture (almost all modern phones are `arm64-v8a`).
- **Side-by-side install with Play Store edition:** v5.1.0+ gives Uncensored the `.uncensored` package ID, so both Android editions install independently without conflict.

## Logs & Diagnostics

- Open **Settings → Advanced & Logs** to filter live logs by keyword.
- Rotating log files live at `%APPDATA%\Intense Media Downloader\logs\intense_media_downloader.log` (capped at 5 MB, secrets redacted).
