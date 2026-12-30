# Music Library

**Music Library** scans local audio folders, caches file metadata in SQLite (`library_entries`), flags duplicates, and lets you manage tags and artwork safely.

## Scanning & Indexing

- Select one or more folders to scan recursively for supported audio formats (`mp3`, `m4a`, `aac`, `opus`, `ogg`, `flac`, `wav`).
- Reads embedded tags, bitrate, format, file name, and a SHA-256 prefix stored solely for duplicate detection in `library_entries` (note: this is an internal SQLite index, **not** thumbnail `.sha256` sidecar files).
- Filter scanned entries by format, artist/album/title search, or duplicate status.

## Metadata, Artwork & Folder Icons

- Edit track tags and inspect embedded square artwork using the **Track Editor** modal (`TrackEditorModal.svelte`).
- Confirmation prompts protect against accidental edits when enabled in **Settings → General**.
- Folder icons created by Music & Video use multi-size `.ico` files (`album_cover.ico`) paired with `desktop.ini` (with `+s +r` on the folder, `+h +s` on `desktop.ini`, `+h` on the `.ico`, and `SHChangeNotify` broadcast).
- Legacy thumbnail checksum sidecars (`.imd_icon.sha256`, `album_cover.*.sha256`, `*.img.sha256`) are no longer generated and are safely removed during cleanup without deleting any real images.

## Duplicate Detection

- Identifies identical files across scanned folders using the indexed `sha256_prefix` and audio metadata.
- Lets you review duplicates carefully before deciding which files to keep or remove.

## Related Pages

- [Music & Video](Music-and-Video)
- [Settings](Settings)
- [Database and Migrations](Database-and-Migrations)
- [Troubleshooting](Troubleshooting)
