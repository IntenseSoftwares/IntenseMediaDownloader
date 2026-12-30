# Bulk Import

**Bulk Import** discovers, classifies, deduplicates, and routes large collections of links from files, Telegram Desktop exports, and pasted paragraphs into the appropriate download engines.

## Supported Import Sources

1. **Import File:**
   - **Telegram Desktop exports:** `.zip` archives, extracted folders, `messages.html` / split `messages2.html` pages, and `result.json` (parsed in memory without extracting or executing embedded scripts).
   - **Link lists & playlists:** `.txt`, `.md`, `.csv`, `.json`, `.m3u`, and `.m3u8`.
2. **Paste Text / Links:** Paste raw URLs, Markdown, chat logs, or ordinary paragraphs containing mixed links. Query parameters are preserved while trailing punctuation is trimmed cleanly.
3. **Import History tab:** Revisit past bulk import records stored in SQLite (`bulk_imports` and `bulk_import_items`).

## Provider Classification & Routing

Every extracted URL or Spotify URI (`spotify:track:...`, etc.) is normalized and assigned to its owning route (`bulk_import_items.route`):

| Route | Examples | Destination |
| :--- | :--- | :--- |
| `music_video` | Spotify, YouTube Music, YouTube tracks/playlists/channels | **Music & Video** session (Audio or Video mode) |
| `social` | Instagram, Threads, Facebook public posts/reels/carousels | **Social Media** downloader |
| `m3u8` | HLS `.m3u8` playlists | **M3U8 & Direct** HLS engine |
| `universal` | Direct HTTP/HTTPS files | **Universal Downloader** |
| `universal_inspect` | General HTML webpages | **Universal Downloader** resource inspection |

Unsupported schemes, script tags, timestamps, and invalid URLs are ignored or clearly flagged instead of silently queued.

## Duplicate Detection & Selection

- Normalizes equivalent links into a `canonical_key` while keeping distinct songs/posts separate.
- Detects duplicates both **within the current import** and **against existing SQLite history**.
- Filter imported entries by provider, status (`valid`, `duplicate`, `unsupported`, etc.), or search text.
- Use bulk **Select / Deselect** controls, resolve metadata previews before queueing, and click **Add Selected to Queue**.

## Related Pages

- [Music & Video](Music-and-Video)
- [Social Media](Social-Media)
- [Universal Downloader](Universal-Downloader)
- [M3U8 & Direct](M3U8-and-Direct)
- [Downloads and Failed](Downloads-and-Failed)
