# Intense Media Downloader Wiki

Welcome to the official documentation for **Intense Media Downloader (v4.4.1)**, a free, open-source Windows desktop media downloader and universal local format converter (no ads, no telemetry) built by **Parijat Das / Intense Softwares** using Rust, Tauri v2, and Svelte 5.

- **Repository:** https://github.com/IntenseSoftwares/IntenseMediaDownloader
- **Website:** https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/
- **Releases:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest
- **Issue Tracker:** https://github.com/IntenseSoftwares/IntenseMediaDownloader/issues

> **Important:** Only download content you have permission to save. Intense Media Downloader does not bypass DRM, paywalls, account restrictions, or anti-bot challenges, and is not affiliated with Spotify, YouTube, Google, Meta, or Telegram.

## User Guide

- [Installation and First Launch](Installation-and-First-Launch) — Windows installer, portable ZIP, first-launch welcome flow, and updating.
- [Music & Video](Music-and-Video) — Spotify, YouTube Music, YouTube audio/video, Art Tracks, strict square artwork eligibility, playlists, and channel releases.
- [Bulk Import](Bulk-Import) — File imports, Telegram Desktop HTML/JSON/ZIP exports, pasted paragraphs, provider routing, and duplicate detection.
- [Social Media](Social-Media) — Anonymous public Instagram, Threads, and Facebook resolution, carousels, optional DPAPI sessions, and combined outputs.
- [Universal Downloader](Universal-Downloader) — Direct HTTP downloads, webpage resource discovery, extensionless files, redirects, and download-and-convert.
- [Converter](Conversion) — Dedicated left-sidebar local batch converter for images, SVG, audio, video, documents, and archives plus optional engines.
- [M3U8 & Direct](M3U8-and-Direct) — Direct HTTP streams, HLS playlists, variant selection, live recordings, and FFmpeg merging.
- [Music Library](Music-Library) — Scanning local folders, metadata editing, artwork inspection, duplicates, and folder maintenance.
- [Downloads and Failed](Downloads-and-Failed) — Unified activity lifecycle (**Active**, **Completed**, **All**), Sessions & Batches, Failed diagnostics, record removal vs. disk deletion.
- [Settings](Settings) — Every settings category in sidebar order.
- [Tutorials and Help](Tutorials-and-Help) — First-launch tour, strict top-to-bottom per-page walkthroughs, and persistence.
- [Dependencies](Dependencies) — Core tools (`yt-dlp`, `Deno`, `FFmpeg`, `FFprobe`), optional engines (`LibreOffice`, `Pandoc`, `libvips`, `7-Zip`), SHA-256 verification, and rollback.
- [Troubleshooting](Troubleshooting) — Concrete fixes for common runtime, extraction, artwork, and update issues.

## Developer & Governance Docs

- [Architecture](Architecture) — Rust/Tauri backend modules, Svelte 5 frontend, scheduler, activity model, and event system.
- [Database and Migrations](Database-and-Migrations) — SQLite WAL schema versions `v1`–`v8`, tables, indexes, and safe migrations.
- [Development and Building](Development-and-Building) — Prerequisites, dev server, local checks, version synchronization, and CI release workflow.
- [Privacy and Security](Privacy-and-Security) — Local-only storage, SSRF protections, cookie redaction, DPAPI encryption, and checksum policies.
- [Licensing and Attribution](Licensing-and-Attribution) — MIT Attribution License, third-party notices, and clean-room references.
