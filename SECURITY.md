# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in **Intense Media Downloader**, please report it privately through GitHub Security Advisories at:

https://github.com/IntenseSoftwares/IntenseMediaDownloader/security/advisories

Please do **not** open a public issue containing exploit details, private cookies, or user credentials.

## Scope & Safeguards

- Intense Media Downloader stores all settings, history, logs, and optional sanitized cookies strictly locally under `%APPDATA%\Intense Media Downloader`.
- Raw cookie values are never returned to the frontend UI, written to logs, or sent to Spotify hosts.
- External tool downloads (`yt-dlp`, `Deno`, `FFmpeg`/`FFprobe`) are staged in a temp directory, verified against published SHA-256 checksums, smoke-tested, and swapped atomically with rollback protection.
- Application updates via GitHub Releases are cryptographically signed with Tauri's Ed25519 updater key before installation.
- Intense Media Downloader never attempts to bypass DRM, paywalls, authentication gates, or anti-bot challenges.
