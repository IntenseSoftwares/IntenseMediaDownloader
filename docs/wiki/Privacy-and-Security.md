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
- **Social Media cookies (optional, default OFF):** Encrypted at rest on Windows with **DPAPI** (`CryptProtectData` / `CryptUnprotectData`), masked in the UI, decrypted only into RAII-wiped ephemeral temp files for a single child-process call, and cleared immediately with **Clear Social Session Data**.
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

## Reporting Security Vulnerabilities

Report vulnerabilities privately via GitHub Security Advisories:

https://github.com/IntenseSoftwares/IntenseMediaDownloader/security/advisories

## Related Pages

- [Dependencies](Dependencies)
- [Social Media](Social-Media)
- [Licensing and Attribution](Licensing-and-Attribution)
