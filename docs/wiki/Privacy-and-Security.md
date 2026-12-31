# Privacy and Security

Intense Media Downloader is designed for **local-first privacy** with zero telemetry, zero analytics, and zero backend servers operated by Intense Softwares.

## Local Data Storage

All application state lives under `%APPDATA%\Intense Media Downloader\`:

- `settings.json` — validated atomic preferences
- `data\` — SQLite database (`WAL` mode) and manifests
- `tools\` — managed `yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`
- `artwork_cache\` — cached verified artwork images
- `cookies\` — optional Windows DPAPI-encrypted cookie profiles
- `logs\` — rotating redacted logs (5 MB cap)

See also `README.md#privacy` and `SECURITY.md` in the repository root.

## Credentials, Cookies & Signed URLs

- **Spotify:** zero API keys and zero login credentials required; Spotify domains are stripped from imported Netscape cookie files so Spotify cookies are never stored or sent.
- **Social Media cookies (optional, default OFF):**
  - Supports **Method 1** (manual Netscape `cookies.txt` export via the third-party [`Get cookies.txt LOCALLY`](https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc) extension — not an Intense Softwares product) and **Method 2** (explicitly authorized read-only snapshot from detected local Chrome, Edge, Brave, or Firefox profiles).
  - **Explicit consent & strict domain allowlist:** Direct browser reading requires an unchecked confirmation dialog and only queries cookies for the selected social platforms (`instagram.com`/`cdninstagram.com`, `facebook.com`/`fb.com`/`fb.watch`/`fbcdn.net`, `threads.com`/`threads.net`/`instagram.com`). Saved passwords, autofill data, browsing history, bookmarks, Spotify, YouTube, Google, and unrelated cookies are never accessed or retained.
  - **No browser termination or security bypass:** IMD never terminates running browsers automatically, never injects code, never impersonates browser executables, and never bypasses Chrome 127+ [Application-Bound Encryption](https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html) (`v20`). Temporary SQLite snapshots are zero-overwritten and deleted immediately on drop.
  - **Encryption & isolation:** Stored encrypted at rest on Windows with **DPAPI** (`CryptProtectData` / `CryptUnprotectData`), isolated in `active_social_cookie_profile_id` (separate from YouTube's `active_cookie_profile_id`), masked in the UI, decrypted only into RAII-wiped ephemeral temp files for a single child-process call, and purged immediately with **Clear Social Session Data**.
  - **No credentials or passwords:** IMD never requests Instagram passwords and never transmits cookies to Intense Softwares or any external telemetry service.
- **Log redaction:** Raw cookie values, Meta session tokens, and expiring signed CDN query tokens (`oh`, `oe`, `sig`, `access_token`) are redacted from logs and never exposed to the frontend UI.
- **Signed CDN URLs:** Held in memory only and refreshed from original post permalinks rather than saved in SQLite or metadata sidecars.

## Clipboard Privacy

- WebView `navigator.clipboard.readText()` is never called.
- Explicit **Paste** calls `read_clipboard_text_explicit` (Win32 `CF_UNICODETEXT`, 64 KB cap, no clipboard history or logging).
- Optional clipboard monitoring defaults to **OFF** and requires explicit consent recorded in `settings.json`, enforced in Rust before reading the OS clipboard.

## Network, SSRF & Content Safety

- **SSRF protection:** `universal_resolver.rs` blocks `localhost`, loopback (`127.0.0.1`), and private/LAN IP ranges by default. Users can explicitly opt in via **Settings → Updates & Dependencies** (`Allow local/private network URLs`) for their own local servers.
- **SVG & Markdown:** SVG `<script>` elements and external links are blocked; Markdown raw HTML is escaped by default.
- **Archives:** Path traversal (`../`) and zip-bomb checks run during extraction/repacking; extracted files are never executed and passwords are never bypassed.
- **Anti-DRM / anti-bypass:** Never bypasses DRM, paywalls, private accounts, 2FA, CAPTCHA, or anti-bot challenges; never impersonates search crawlers (such as Googlebot).

## Checksum & Signature Verification

- **Preserved (security-critical):**
  - Dependency installers and executables (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`) are staged, verified against published **SHA-256 checksums** (fail-closed), smoke-tested, and swapped atomically with rollback backups (`deps.rs`).
  - Release artifacts ship with `SHA256SUMS.txt`.
  - Application updates verify **Tauri Ed25519 signatures** against the embedded publisher public key before installation (`updater.rs`).
- **Removed in v4.2.0 (unnecessary):**
  - Thumbnail sidecar checksum files (`.imd_icon.sha256`, `album_cover.*.sha256`, `*.img.sha256`) are no longer generated. Ordinary thumbnails rely on file existence, image decoding/dimension validation, and atomic writes.

## Android Editions & Public Legal Pages

- **Intense Media Downloader + (Android Uncensored):** Saves downloads into public `Internal Storage/Download/IMD/` via Scoped Storage (`MediaStore.Downloads` on Android 10+; `FileProvider` fallback on Android 8–9) without `MANAGE_EXTERNAL_STORAGE`. Requests only `READ_MEDIA_AUDIO` (Android 13+) or `READ_EXTERNAL_STORAGE` (Android 12 and below) on demand when tapping **Scan Device Music**.
- **Intense Media Downloader (Android Play Store):** Zero broad storage or media-library permissions (`READ_MEDIA_*` / `READ_EXTERNAL_STORAGE` / `WRITE_EXTERNAL_STORAGE`). Saves to public `Download/IntenseMediaDownloader/` via `MediaStore.Downloads` (API 29+) or app-specific storage. Uses `INTERNET`, normal Wi-Fi discovery permissions (`ACCESS_NETWORK_STATE`, `ACCESS_WIFI_STATE`, `CHANGE_WIFI_MULTICAST_STATE`), `FOREGROUND_SERVICE` / `FOREGROUND_SERVICE_DATA_SYNC`, and optional `POST_NOTIFICATIONS`. Enforces HTTPS-only direct downloads with private-network guards, Android Keystore-backed encrypted pairing storage with cloud backups disabled (`allowBackup="false"`), local SQLite history (`imd_playstore.db`), and no ads, analytics, or developer servers.
  - Privacy Policy (all editions): https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/
  - Terms of Use (all editions): https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/
- **Device Connect (`IMD-DC-v1`):** Disabled by default on all platforms; see [Security and Privacy](Security-and-Privacy) for cryptographic, IP-boundary, and opt-in auto-accept details.

## Reporting Security Vulnerabilities

Report vulnerabilities privately via GitHub Security Advisories:

https://github.com/IntenseSoftwares/IntenseMediaDownloader/security/advisories

## Related Pages

- [Dependencies](Dependencies)
- [Social Media](Social-Media)
- [Licensing and Attribution](Licensing-and-Attribution)
