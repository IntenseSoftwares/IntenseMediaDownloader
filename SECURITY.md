# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in **Intense Media Downloader**, please report it privately through GitHub Security Advisories at:

https://github.com/IntenseSoftwares/IntenseMediaDownloader/security/advisories

Please do **not** open a public issue containing exploit details, private cookies, or user credentials.

## Scope & Safeguards

- Intense Media Downloader stores all settings, history, logs, and optional sanitized cookies strictly locally under `%APPDATA%\Intense Media Downloader`.
- Direct browser cookie import (optional, explicit consent required) uses read-only zero-overwritten temporary SQLite snapshots, queries only user-selected social domains (Instagram, Facebook, Threads), never reads passwords/autofill/history/bookmarks/unrelated cookies, never terminates running browsers, and strictly refuses Chrome 127+ Application-Bound Encryption (`v20`) rather than bypassing it.
- On Windows, imported cookie profiles are encrypted at rest with **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`), decrypted only into RAII-wiped ephemeral temp files for a single child-process call, and can be purged immediately via **Settings → Social Media → Clear Social Session Data**.
- Raw cookie values, Meta session tokens, and expiring signed CDN URL query tokens (`oh`, `oe`, `sig`, `access_token`) are redacted from logs and never returned to the frontend UI or sent to Spotify hosts.
- Expiring signed CDN media URLs are held in memory only and refreshed from original post permalinks rather than persisted in SQLite or metadata sidecars.
- Public social media resolution never impersonates search crawlers (e.g., Googlebot), never bundles unofficial login-wall bypass plugins, and never bypasses private accounts, follow approval, 2FA, CAPTCHA, or DRM.
- External tool downloads (`yt-dlp`, `Deno`, `FFmpeg`/`FFprobe`) are staged in a temp directory, verified against published SHA-256 checksums, smoke-tested, and swapped atomically with rollback protection.
- Application updates via GitHub Releases are cryptographically signed with Tauri's Ed25519 updater key before installation.
- Intense Media Downloader never attempts to bypass DRM, paywalls, authentication gates, or anti-bot challenges.
