# Database and Migrations

Intense Media Downloader uses **SQLite** (bundled via `rusqlite`) stored at `%APPDATA%\Intense Media Downloader\data\` with:

```sql
PRAGMA journal_mode=WAL;
PRAGMA foreign_keys=ON;
PRAGMA busy_timeout=5000;
```

Migrations are defined sequentially in `src-tauri/src/db.rs` and tracked in `schema_migrations`. Every migration is idempotent and preserves existing user history data.

## Migration History (`v1`–`v8`)

| Version | Description |
| :--- | :--- |
| **v1** | Baseline schema: `schema_migrations`, `collection_cache`, `sessions`, `track_jobs`, `approved_sources`, `library_entries`, `cookie_profiles`, `activity_logs`. |
| **v2** | Dependency cache, app metadata, and persistent queue: `dependency_cache`, `app_meta`, `persistent_queue`. |
| **v3** | Dedicated direct & HLS downloads storage: `direct_downloads`. |
| **v4** | Bulk import history and duplicate-tracking index: `bulk_imports`, `bulk_import_items`. |
| **v5** | Adds `asset_sha256 TEXT` column to `dependency_cache` (via `PRAGMA table_info` check). |
| **v6** | Universal Downloader & Converter job queue: `universal_jobs`. |
| **v7** | Social Media Downloader tables: `social_preview_cache` (metadata only, no expiring signed CDN URLs), `social_jobs`, `social_batches`. |
| **v8** | Guided tutorials & bulk routing: `tutorial_state` singleton row (`id = 1`) and `bulk_import_items.route` column (`DEFAULT 'music_video'`). |

## Core Tables

| Table | Primary Key | Purpose |
| :--- | :--- | :--- |
| `sessions` | `session_id` | Music & Video session metadata and `manifest_json`. |
| `track_jobs` | `job_id` | Authoritative state for Music & Video jobs (`overall_status`, `output_path`, `error_message`, `job_json`). |
| `persistent_queue` | `job_id` | Ordered durable queue state kept synchronized transactionally with `track_jobs`. |
| `approved_sources` | `track_identity` | User-approved source candidates and authorization notes. |
| `direct_downloads` | `id` | M3U8 & direct HTTP jobs. |
| `universal_jobs` | `id` | Universal download, download-and-convert, and local conversion jobs. |
| `social_jobs` / `social_batches` | `job_id` / `batch_id` | Social Media individual jobs and combined ZIP/PDF/GIF/concat batches. |
| `social_preview_cache` | `cache_key` | Expiring metadata-only preview cache (no signed media URLs). |
| `bulk_imports` / `bulk_import_items` | `import_id` / `item_id` | Bulk import sessions, extracted links, `canonical_key` duplicates, and `route`. |
| `library_entries` | `file_path` | Local Music Library index with `sha256_prefix` for duplicate detection. |
| `cookie_profiles` | `profile_id` | Non-Spotify cookie profile metadata (encrypted payload stored separately with DPAPI on Windows). |
| `dependency_cache` | `dep_id` | Conditional HTTP (`ETag` / `Last-Modified`) cache & SHA-256 asset digests for core tools. |
| `tutorial_state` | `id` (`CHECK id = 1`) | First-run choice, full tour completion, completed page list, last version. |
| `activity_logs` | `id` (autoinc) | Redacted diagnostic events for the live log viewer. |
| `app_meta` | `meta_key` | General application key/value metadata. |

## Consistency Guarantees

- `save_session_with_queue` commits `sessions`, `track_jobs`, and `persistent_queue` in one transaction.
- `sync_job_transition` updates `track_jobs`, prunes/updates `persistent_queue`, patches only the single matching job inside `sessions.manifest_json`, and recomputes session status transactionally.
- `reconcile_interrupted_jobs` runs on startup to transition orphaned `running` jobs to `paused` and prune stale queue pointers.
- Removing activity or history rows **never** deletes files on disk.
- Removing the separate **History** UI in v4.2.0 **did not drop or migrate away any SQLite history rows** — the **Completed** filter inside **Downloads** reads directly from the existing tables.

## Related Pages

- [Architecture](Architecture)
- [Downloads and Failed](Downloads-and-Failed)
- [Tutorials and Help](Tutorials-and-Help)
