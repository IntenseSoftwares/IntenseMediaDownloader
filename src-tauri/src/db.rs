//! Thread-safe SQLite repository with versioned schema migrations and idempotent SpotifYT import.

use crate::models::{
    compute_session_status, utc_now_iso, BulkImportDetail, BulkImportItem, BulkImportRecord,
    BulkItemStatus, CollectionMetadata, CookieProfile, DirectDownloadJob, DirectDownloadStatus,
    DownloadMode, LibraryEntry, LogEvent, MatchCandidate, MetadataFreshness, MigrationReport,
    ResourceType, SessionManifest, StageStatus, TrackJob, TutorialState, UniversalJob,
    UniversalJobStatus,
};
use crate::paths::{
    get_artwork_cache_dir, get_backups_dir, get_cookies_dir, get_db_path, get_legacy_spotifyt_dir,
    get_manifests_dir,
};
use crate::settings::SettingsManager;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const SCHEMA_V1_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL,
    description TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS collection_cache (
    cache_key TEXT PRIMARY KEY,
    provider TEXT NOT NULL,
    resource_type TEXT NOT NULL,
    resource_id TEXT,
    source_url TEXT,
    name TEXT NOT NULL,
    total_reported INTEGER,
    is_complete INTEGER NOT NULL DEFAULT 0,
    freshness TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    resolved_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    session_id TEXT PRIMARY KEY,
    collection_name TEXT NOT NULL,
    source_provider TEXT NOT NULL,
    source_id TEXT,
    source_url TEXT,
    status TEXT NOT NULL,
    output_dir TEXT NOT NULL,
    audio_format TEXT NOT NULL,
    bitrate_kbps INTEGER NOT NULL,
    quality_mode TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    manifest_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS track_jobs (
    job_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    track_identity TEXT NOT NULL,
    title TEXT NOT NULL,
    artist TEXT NOT NULL,
    overall_status TEXT NOT NULL,
    output_path TEXT,
    error_message TEXT,
    retries_used INTEGER NOT NULL DEFAULT 0,
    is_complete INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    job_json TEXT NOT NULL,
    FOREIGN KEY(session_id) REFERENCES sessions(session_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_track_jobs_session ON track_jobs(session_id);
CREATE INDEX IF NOT EXISTS idx_track_jobs_status ON track_jobs(overall_status);
CREATE INDEX IF NOT EXISTS idx_track_jobs_identity ON track_jobs(track_identity);

CREATE TABLE IF NOT EXISTS approved_sources (
    track_identity TEXT PRIMARY KEY,
    source_url TEXT NOT NULL,
    candidate_json TEXT NOT NULL,
    authorization_note TEXT NOT NULL DEFAULT '',
    approved_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS library_entries (
    file_path TEXT PRIMARY KEY,
    entry_id TEXT NOT NULL,
    file_name TEXT NOT NULL,
    sha256_prefix TEXT NOT NULL DEFAULT '',
    format TEXT NOT NULL DEFAULT '',
    bitrate_kbps REAL,
    title TEXT NOT NULL DEFAULT '',
    artist TEXT NOT NULL DEFAULT '',
    album TEXT NOT NULL DEFAULT '',
    scanned_at TEXT NOT NULL,
    entry_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_library_sha ON library_entries(sha256_prefix);
CREATE INDEX IF NOT EXISTS idx_library_format ON library_entries(format);

CREATE TABLE IF NOT EXISTS cookie_profiles (
    profile_id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    source_type TEXT NOT NULL,
    status TEXT NOT NULL,
    profile_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS activity_logs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    timestamp TEXT NOT NULL,
    level TEXT NOT NULL,
    category TEXT NOT NULL,
    message TEXT NOT NULL,
    details TEXT NOT NULL DEFAULT '',
    job_id TEXT
);

CREATE INDEX IF NOT EXISTS idx_logs_level ON activity_logs(level);
CREATE INDEX IF NOT EXISTS idx_logs_category ON activity_logs(category);
"#;

const SCHEMA_V2_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS dependency_cache (
    dep_id TEXT PRIMARY KEY,
    channel TEXT NOT NULL,
    latest_version TEXT,
    asset_url TEXT,
    asset_sha256 TEXT,
    checksum_url TEXT,
    release_url TEXT,
    etag TEXT,
    last_modified TEXT,
    checked_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_meta (
    meta_key TEXT PRIMARY KEY,
    meta_value TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS persistent_queue (
    job_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    queue_order INTEGER NOT NULL,
    media_mode TEXT NOT NULL DEFAULT 'audio',
    state TEXT NOT NULL DEFAULT 'pending',
    job_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
"#;

const SCHEMA_V3_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS direct_downloads (
    id TEXT PRIMARY KEY,
    url TEXT NOT NULL,
    kind TEXT NOT NULL,
    filename TEXT NOT NULL,
    status TEXT NOT NULL,
    output_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    job_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_direct_downloads_status ON direct_downloads(status);
"#;

const SCHEMA_V4_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS bulk_imports (
    import_id TEXT PRIMARY KEY,
    source_type TEXT NOT NULL,
    source_label TEXT NOT NULL,
    chat_title TEXT,
    media_mode TEXT NOT NULL DEFAULT 'audio',
    total_found INTEGER NOT NULL DEFAULT 0,
    supported_count INTEGER NOT NULL DEFAULT 0,
    unsupported_count INTEGER NOT NULL DEFAULT 0,
    duplicate_count INTEGER NOT NULL DEFAULT 0,
    accepted_count INTEGER NOT NULL DEFAULT 0,
    skipped_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS bulk_import_items (
    item_id TEXT PRIMARY KEY,
    import_id TEXT NOT NULL,
    item_order INTEGER NOT NULL,
    original_url TEXT NOT NULL,
    canonical_url TEXT,
    canonical_key TEXT,
    provider TEXT NOT NULL,
    resource_type TEXT NOT NULL,
    display_type TEXT NOT NULL DEFAULT '',
    title TEXT,
    artist TEXT,
    duration_seconds REAL,
    artwork_url TEXT,
    status TEXT NOT NULL,
    duplicate_reason TEXT,
    message_date TEXT,
    error_message TEXT,
    session_id TEXT,
    job_id TEXT,
    FOREIGN KEY(import_id) REFERENCES bulk_imports(import_id) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_bulk_import_items_import ON bulk_import_items(import_id);
CREATE INDEX IF NOT EXISTS idx_bulk_import_items_key ON bulk_import_items(canonical_key);
"#;

const SCHEMA_V6_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS universal_jobs (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    source TEXT NOT NULL,
    filename TEXT NOT NULL,
    status TEXT NOT NULL,
    output_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    job_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_universal_jobs_status ON universal_jobs(status);
"#;

const SCHEMA_V7_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS social_preview_cache (
    cache_key TEXT PRIMARY KEY,
    platform TEXT NOT NULL,
    post_id TEXT,
    permalink TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    cached_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_social_preview_expires ON social_preview_cache(expires_at);

CREATE TABLE IF NOT EXISTS social_jobs (
    job_id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    platform TEXT NOT NULL,
    post_id TEXT NOT NULL,
    asset_id TEXT NOT NULL,
    permalink TEXT NOT NULL,
    status TEXT NOT NULL,
    output_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    job_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_social_jobs_status ON social_jobs(status);
CREATE INDEX IF NOT EXISTS idx_social_jobs_identity ON social_jobs(platform, post_id, asset_id);
CREATE INDEX IF NOT EXISTS idx_social_jobs_session ON social_jobs(session_id);

CREATE TABLE IF NOT EXISTS social_batches (
    batch_id TEXT PRIMARY KEY,
    strategy TEXT NOT NULL,
    status TEXT NOT NULL,
    combined_output_path TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    batch_json TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_social_batches_status ON social_batches(status);
"#;

const SCHEMA_V8_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS tutorial_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    first_run_completed INTEGER NOT NULL DEFAULT 0,
    initial_tutorial_choice TEXT,
    full_tutorial_completed INTEGER NOT NULL DEFAULT 0,
    completed_tutorials_json TEXT NOT NULL DEFAULT '[]',
    last_tutorial_version TEXT,
    updated_at TEXT NOT NULL
);
"#;

const SCHEMA_V9_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS social_discovery_cursors (
    cursor_key TEXT PRIMARY KEY,
    platform TEXT NOT NULL,
    source_url TEXT NOT NULL,
    next_cursor TEXT,
    discovered_ids_json TEXT NOT NULL DEFAULT '[]',
    discovered_count INTEGER NOT NULL DEFAULT 0,
    is_complete INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
"#;

static LOG_INSERT_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const LARGE_SESSION_JOB_THRESHOLD: i64 = 30;

#[derive(Debug, Clone, Default)]
pub struct CachedReleaseInfo {
    pub latest_version: Option<String>,
    pub asset_url: Option<String>,
    pub asset_sha256: Option<String>,
    pub checksum_url: Option<String>,
    pub release_url: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub checked_at: String,
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
    pub db_path: PathBuf,
}

impl Database {
    pub fn open(path: Option<PathBuf>) -> Result<Self, String> {
        let db_path = path.unwrap_or_else(get_db_path);
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create database dir: {e}"))?;
        }
        let conn = Connection::open(&db_path)
            .map_err(|e| format!("Failed to open SQLite database {}: {e}", db_path.display()))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;",
        )
        .map_err(|e| format!("Failed to configure SQLite PRAGMAs: {e}"))?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path,
        };
        db.run_migrations()?;
        Ok(db)
    }

    fn run_migrations(&self) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute_batch(SCHEMA_V1_SQL)
            .map_err(|e| format!("Schema v1 migration failed: {e}"))?;

        let has_v1: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 1)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v1 {
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (1, ?1, ?2)",
                params![utc_now_iso(), "SpotifYT baseline schema"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v2: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 2)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v2 {
            conn.execute_batch(SCHEMA_V2_SQL)
                .map_err(|e| format!("Schema v2 migration failed: {e}"))?;
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (2, ?1, ?2)",
                params![utc_now_iso(), "Intense Media Downloader dependency cache, meta, and persistent queue"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v3: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 3)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v3 {
            conn.execute_batch(SCHEMA_V3_SQL)
                .map_err(|e| format!("Schema v3 migration failed: {e}"))?;
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (3, ?1, ?2)",
                params![utc_now_iso(), "Dedicated M3U8 and direct downloads storage"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v4: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 4)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v4 {
            conn.execute_batch(SCHEMA_V4_SQL)
                .map_err(|e| format!("Schema v4 migration failed: {e}"))?;
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (4, ?1, ?2)",
                params![utc_now_iso(), "Bulk import history and duplicate-tracking index"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v5: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 5)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v5 {
            let has_asset_sha256: bool = {
                let mut stmt = conn
                    .prepare("PRAGMA table_info(dependency_cache)")
                    .map_err(|e| format!("Schema v5 inspection failed: {e}"))?;
                let cols: Vec<String> = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| format!("Schema v5 inspection failed: {e}"))?
                    .filter_map(Result::ok)
                    .collect();
                cols.iter().any(|c| c.eq_ignore_ascii_case("asset_sha256"))
            };
            if !has_asset_sha256 {
                conn.execute(
                    "ALTER TABLE dependency_cache ADD COLUMN asset_sha256 TEXT",
                    [],
                )
                .map_err(|e| format!("Schema v5 migration failed: {e}"))?;
            }
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (5, ?1, ?2)",
                params![utc_now_iso(), "Store GitHub release asset SHA-256 digest in dependency_cache"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v6: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 6)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v6 {
            conn.execute_batch(SCHEMA_V6_SQL)
                .map_err(|e| format!("Schema v6 migration failed: {e}"))?;
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (6, ?1, ?2)",
                params![utc_now_iso(), "Universal Downloader & Converter persistent job queue"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v7: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 7)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v7 {
            conn.execute_batch(SCHEMA_V7_SQL)
                .map_err(|e| format!("Schema v7 migration failed: {e}"))?;
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (7, ?1, ?2)",
                params![utc_now_iso(), "Social Media Downloader preview cache, jobs, and batch outputs"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v8: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 8)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v8 {
            conn.execute_batch(SCHEMA_V8_SQL)
                .map_err(|e| format!("Schema v8 migration failed: {e}"))?;
            let (has_table, has_route_col): (bool, bool) = {
                let mut stmt = conn
                    .prepare("PRAGMA table_info(bulk_import_items)")
                    .map_err(|e| format!("Schema v8 inspection failed: {e}"))?;
                let cols: Vec<String> = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| format!("Schema v8 inspection failed: {e}"))?
                    .filter_map(Result::ok)
                    .collect();
                (
                    !cols.is_empty(),
                    cols.iter().any(|c| c.eq_ignore_ascii_case("route")),
                )
            };
            if has_table && !has_route_col {
                conn.execute(
                    "ALTER TABLE bulk_import_items ADD COLUMN route TEXT NOT NULL DEFAULT 'music_video'",
                    [],
                )
                .map_err(|e| format!("Schema v8 route column migration failed: {e}"))?;
            }
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (8, ?1, ?2)",
                params![utc_now_iso(), "Universal bulk import routing and guided tutorial state persistence"],
            )
            .map_err(|e| e.to_string())?;
        }

        let has_v9: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 9)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if !has_v9 {
            conn.execute_batch(SCHEMA_V9_SQL)
                .map_err(|e| format!("Schema v9 migration failed: {e}"))?;
            // Guard index creation because legacy v4 fixture DBs may not yet contain newer feature tables.
            let v9_indexes: [(&str, &str); 6] = [
                ("track_jobs", "CREATE INDEX IF NOT EXISTS idx_track_jobs_updated ON track_jobs(updated_at DESC)"),
                ("track_jobs", "CREATE INDEX IF NOT EXISTS idx_track_jobs_session_status ON track_jobs(session_id, overall_status)"),
                ("sessions", "CREATE INDEX IF NOT EXISTS idx_sessions_updated ON sessions(updated_at DESC)"),
                ("direct_downloads", "CREATE INDEX IF NOT EXISTS idx_direct_downloads_updated ON direct_downloads(updated_at DESC)"),
                ("universal_jobs", "CREATE INDEX IF NOT EXISTS idx_universal_jobs_updated ON universal_jobs(updated_at DESC)"),
                ("social_jobs", "CREATE INDEX IF NOT EXISTS idx_social_jobs_updated ON social_jobs(updated_at DESC)"),
            ];
            for (table, sql) in v9_indexes {
                let exists: bool = conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                        params![table],
                        |r| r.get(0),
                    )
                    .unwrap_or(false);
                if exists {
                    conn.execute_batch(sql)
                        .map_err(|e| format!("Schema v9 index migration failed on {table}: {e}"))?;
                }
            }
            let cols: Vec<String> = {
                let mut stmt = conn
                    .prepare("PRAGMA table_info(tutorial_state)")
                    .map_err(|e| format!("Schema v9 inspection failed: {e}"))?;
                let list = stmt
                    .query_map([], |r| r.get::<_, String>(1))
                    .map_err(|e| format!("Schema v9 inspection failed: {e}"))?
                    .filter_map(Result::ok)
                    .collect();
                list
            };
            if !cols.iter().any(|c| c.eq_ignore_ascii_case("dep_setup_completed")) {
                conn.execute(
                    "ALTER TABLE tutorial_state ADD COLUMN dep_setup_completed INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|e| format!("Schema v9 dep_setup_completed migration failed: {e}"))?;
            }
            if !cols.iter().any(|c| c.eq_ignore_ascii_case("dep_setup_skipped")) {
                conn.execute(
                    "ALTER TABLE tutorial_state ADD COLUMN dep_setup_skipped INTEGER NOT NULL DEFAULT 0",
                    [],
                )
                .map_err(|e| format!("Schema v9 dep_setup_skipped migration failed: {e}"))?;
            }
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at, description) VALUES (9, ?1, ?2)",
                params![utc_now_iso(), "Large-queue performance indexes, dependency setup flags, and social discovery cursors"],
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT meta_value FROM app_meta WHERE meta_key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO app_meta (meta_key, meta_value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(meta_key) DO UPDATE SET meta_value=excluded.meta_value, updated_at=excluded.updated_at",
            params![key, value, utc_now_iso()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Idempotent, non-destructive migration of existing SpotifYT data into Intense Media Downloader.
    /// Never modifies or deletes the original `%APPDATA%\SpotifYT` folder.
    pub fn migrate_legacy_spotifyt_if_needed(
        &self,
        settings_mgr: &SettingsManager,
        legacy_dir_override: Option<&Path>,
    ) -> MigrationReport {
        let legacy_dir = legacy_dir_override
            .map(Path::to_path_buf)
            .unwrap_or_else(get_legacy_spotifyt_dir);
        let mut report = MigrationReport {
            legacy_dir_found: legacy_dir.is_dir(),
            migrated: false,
            sessions_migrated: 0,
            jobs_migrated: 0,
            approved_sources_migrated: 0,
            cached_collections_migrated: 0,
            manifests_copied: 0,
            artwork_files_copied: 0,
            settings_migrated: false,
            backup_path: None,
            notes: Vec::new(),
        };
        if !legacy_dir.is_dir() {
            return report;
        }
        if self.get_meta("spotifyt_migration_done").as_deref() == Some("true") {
            report
                .notes
                .push("SpotifYT migration was already completed previously.".to_string());
            return report;
        }

        // 1. Migrate settings.json only if user has not already saved IMD settings
        let legacy_settings_path = legacy_dir.join("settings.json");
        if legacy_settings_path.is_file() && !settings_mgr.exists_on_disk() {
            if let Ok(raw) = std::fs::read_to_string(&legacy_settings_path) {
                if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
                    let mut merged = settings_mgr.get();
                    merged.merge_legacy_spotifyt(&json);
                    if settings_mgr.save(merged).is_ok() {
                        report.settings_migrated = true;
                        report
                            .notes
                            .push("Migrated preferences from SpotifYT settings.json.".to_string());
                    }
                }
            }
        }

        // 2. Backup and import SQLite database safely inside a transaction
        let legacy_db_path = legacy_dir.join("spotifyt.db");
        if legacy_db_path.is_file() {
            let stamp = Utc::now().format("%Y%m%d_%H%M%S").to_string();
            let backup_file = get_backups_dir().join(format!("spotifyt_pre_migration_{stamp}.db"));
            if std::fs::copy(&legacy_db_path, &backup_file).is_ok() {
                report.backup_path = Some(backup_file.to_string_lossy().to_string());
            }

            if let Ok(src_conn) = Connection::open_with_flags(
                &legacy_db_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            ) {
                if let Ok(mut dst_conn) = self.conn.lock() {
                    if let Ok(tx) = dst_conn.transaction() {
                        // Collection cache
                        if let Ok(mut stmt) = src_conn.prepare(
                            "SELECT cache_key, provider, resource_type, resource_id, source_url, name, total_reported, is_complete, freshness, payload_json, resolved_at FROM collection_cache",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, Option<String>>(3)?,
                                    r.get::<_, Option<String>>(4)?,
                                    r.get::<_, String>(5)?,
                                    r.get::<_, Option<i64>>(6)?,
                                    r.get::<_, i64>(7)?,
                                    r.get::<_, String>(8)?,
                                    r.get::<_, String>(9)?,
                                    r.get::<_, String>(10)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    if tx.execute(
                                        "INSERT OR IGNORE INTO collection_cache (cache_key, provider, resource_type, resource_id, source_url, name, total_reported, is_complete, freshness, payload_json, resolved_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                                        params![row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10],
                                    ).unwrap_or(0) > 0 {
                                        report.cached_collections_migrated += 1;
                                    }
                                }
                            }
                        }

                        // Sessions
                        if let Ok(mut stmt) = src_conn.prepare(
                            "SELECT session_id, collection_name, source_provider, source_id, source_url, status, output_dir, audio_format, bitrate_kbps, quality_mode, created_at, updated_at, manifest_json FROM sessions",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, Option<String>>(3)?,
                                    r.get::<_, Option<String>>(4)?,
                                    r.get::<_, String>(5)?,
                                    r.get::<_, String>(6)?,
                                    r.get::<_, String>(7)?,
                                    r.get::<_, i64>(8)?,
                                    r.get::<_, String>(9)?,
                                    r.get::<_, String>(10)?,
                                    r.get::<_, String>(11)?,
                                    r.get::<_, String>(12)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    if tx.execute(
                                        "INSERT OR IGNORE INTO sessions (session_id, collection_name, source_provider, source_id, source_url, status, output_dir, audio_format, bitrate_kbps, quality_mode, created_at, updated_at, manifest_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                                        params![row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10, row.11, row.12],
                                    ).unwrap_or(0) > 0 {
                                        report.sessions_migrated += 1;
                                    }
                                }
                            }
                        }

                        // Track jobs
                        if let Ok(mut stmt) = src_conn.prepare(
                            "SELECT job_id, session_id, track_identity, title, artist, overall_status, output_path, error_message, retries_used, is_complete, updated_at, job_json FROM track_jobs",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, String>(3)?,
                                    r.get::<_, String>(4)?,
                                    r.get::<_, String>(5)?,
                                    r.get::<_, Option<String>>(6)?,
                                    r.get::<_, Option<String>>(7)?,
                                    r.get::<_, i64>(8)?,
                                    r.get::<_, i64>(9)?,
                                    r.get::<_, String>(10)?,
                                    r.get::<_, String>(11)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    if tx.execute(
                                        "INSERT OR IGNORE INTO track_jobs (job_id, session_id, track_identity, title, artist, overall_status, output_path, error_message, retries_used, is_complete, updated_at, job_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
                                        params![row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10, row.11],
                                    ).unwrap_or(0) > 0 {
                                        report.jobs_migrated += 1;
                                    }
                                }
                            }
                        }

                        // Approved sources
                        if let Ok(mut stmt) = src_conn.prepare(
                            "SELECT track_identity, source_url, candidate_json, authorization_note, approved_at FROM approved_sources",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, String>(3)?,
                                    r.get::<_, String>(4)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    if tx.execute(
                                        "INSERT OR IGNORE INTO approved_sources (track_identity, source_url, candidate_json, authorization_note, approved_at) VALUES (?1,?2,?3,?4,?5)",
                                        params![row.0, row.1, row.2, row.3, row.4],
                                    ).unwrap_or(0) > 0 {
                                        report.approved_sources_migrated += 1;
                                    }
                                }
                            }
                        }

                        // Library entries
                        if let Ok(mut stmt) = src_conn.prepare(
                            "SELECT file_path, entry_id, file_name, sha256_prefix, format, bitrate_kbps, title, artist, album, scanned_at, entry_json FROM library_entries",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, String>(3)?,
                                    r.get::<_, String>(4)?,
                                    r.get::<_, Option<f64>>(5)?,
                                    r.get::<_, String>(6)?,
                                    r.get::<_, String>(7)?,
                                    r.get::<_, String>(8)?,
                                    r.get::<_, String>(9)?,
                                    r.get::<_, String>(10)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    let _ = tx.execute(
                                        "INSERT OR IGNORE INTO library_entries (file_path, entry_id, file_name, sha256_prefix, format, bitrate_kbps, title, artist, album, scanned_at, entry_json) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                                        params![row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10],
                                    );
                                }
                            }
                        }

                        // Cookie profiles metadata (no raw cookie logging)
                        if let Ok(mut stmt) = src_conn.prepare(
                            "SELECT profile_id, label, source_type, status, profile_json, updated_at FROM cookie_profiles",
                        ) {
                            if let Ok(rows) = stmt.query_map([], |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, String>(1)?,
                                    r.get::<_, String>(2)?,
                                    r.get::<_, String>(3)?,
                                    r.get::<_, String>(4)?,
                                    r.get::<_, String>(5)?,
                                ))
                            }) {
                                for row in rows.flatten() {
                                    let _ = tx.execute(
                                        "INSERT OR IGNORE INTO cookie_profiles (profile_id, label, source_type, status, profile_json, updated_at) VALUES (?1,?2,?3,?4,?5,?6)",
                                        params![row.0, row.1, row.2, row.3, row.4, row.5],
                                    );
                                }
                            }
                        }

                        let _ = tx.commit();
                        report.migrated = true;
                        report.notes.push(format!(
                            "Imported {} session(s), {} job(s), {} approved source(s), and {} cached collection(s) from SpotifYT.",
                            report.sessions_migrated,
                            report.jobs_migrated,
                            report.approved_sources_migrated,
                            report.cached_collections_migrated
                        ));
                    }
                }
            } else {
                report
                    .notes
                    .push("Could not open legacy spotifyt.db for reading.".to_string());
            }
        }

        // 3. Copy manifests, artwork cache, and sanitized cookie files (never deleting originals)
        report.manifests_copied =
            copy_missing_files(&legacy_dir.join("manifests"), &get_manifests_dir());
        report.artwork_files_copied = copy_missing_files(
            &legacy_dir.join("cache").join("artwork"),
            &get_artwork_cache_dir(),
        );
        let _ = copy_missing_files(&legacy_dir.join("cookies"), &get_cookies_dir());

        let _ = self.set_meta("spotifyt_migration_done", "true");
        let _ = self.set_meta("spotifyt_migration_at", &utc_now_iso());
        report
    }

    // ── Collection Cache ────────────────────────────────────────────────────
    pub fn build_cache_key(
        provider: &str,
        resource_type: &str,
        resource_id: Option<&str>,
        url: Option<&str>,
    ) -> String {
        if let Some(id) = resource_id.filter(|s| !s.is_empty()) {
            format!("{provider}:{resource_type}:{id}")
        } else {
            format!("{provider}:{resource_type}:{}", url.unwrap_or("unknown"))
        }
    }

    pub fn save_collection_cache(
        &self,
        cache_key: &str,
        col: &CollectionMetadata,
    ) -> Result<(), String> {
        let json = serde_json::to_string(col).map_err(|e| e.to_string())?;
        let rtype = serde_json::to_value(&col.resource_type)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".to_string());
        let freshness = serde_json::to_value(&col.freshness)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "unavailable".to_string());
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO collection_cache (cache_key, provider, resource_type, resource_id, source_url, name, total_reported, is_complete, freshness, payload_json, resolved_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(cache_key) DO UPDATE SET
                 provider=excluded.provider,
                 resource_type=excluded.resource_type,
                 resource_id=excluded.resource_id,
                 source_url=excluded.source_url,
                 name=excluded.name,
                 total_reported=excluded.total_reported,
                 is_complete=excluded.is_complete,
                 freshness=excluded.freshness,
                 payload_json=excluded.payload_json,
                 resolved_at=excluded.resolved_at",
            params![
                cache_key,
                col.source_provider,
                rtype,
                col.source_id,
                col.source_url,
                col.name,
                col.total_reported.map(|v| v as i64),
                col.is_complete as i64,
                freshness,
                json,
                col.resolved_at
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_collection_cache(
        &self,
        cache_key: Option<&str>,
        resource_id: Option<&str>,
        source_url: Option<&str>,
        ttl_hours: u64,
    ) -> Option<CollectionMetadata> {
        let conn = self.conn.lock().ok()?;
        let row: Option<(String, String)> = cache_key
            .and_then(|k| {
                conn.query_row(
                    "SELECT payload_json, resolved_at FROM collection_cache WHERE cache_key = ?1",
                    params![k],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .ok()
                .flatten()
            })
            .or_else(|| {
                resource_id.and_then(|id| {
                    conn.query_row(
                        "SELECT payload_json, resolved_at FROM collection_cache WHERE resource_id = ?1 ORDER BY resolved_at DESC LIMIT 1",
                        params![id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .ok()
                    .flatten()
                })
            })
            .or_else(|| {
                source_url.and_then(|u| {
                    conn.query_row(
                        "SELECT payload_json, resolved_at FROM collection_cache WHERE source_url = ?1 ORDER BY resolved_at DESC LIMIT 1",
                        params![u],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .ok()
                    .flatten()
                })
            });
        let (payload, resolved_at) = row?;
        let mut col: CollectionMetadata = serde_json::from_str(&payload).ok()?;
        if is_timestamp_stale(&resolved_at, ttl_hours) {
            col.freshness = MetadataFreshness::Stale;
        } else if !col.is_complete {
            col.freshness = MetadataFreshness::Partial;
        } else {
            col.freshness = MetadataFreshness::Cached;
        }
        Some(col)
    }

    pub fn find_cached_tracklist_in_sessions(
        &self,
        resource_id: &str,
    ) -> Option<CollectionMetadata> {
        if resource_id.is_empty() {
            return None;
        }
        let conn = self.conn.lock().ok()?;
        let manifest_json: String = conn
            .query_row(
                "SELECT manifest_json FROM sessions WHERE source_id = ?1 ORDER BY updated_at DESC LIMIT 1",
                params![resource_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        let manifest: SessionManifest = serde_json::from_str(&manifest_json).ok()?;
        let mut col = manifest.collection;
        col.freshness = if col.is_complete {
            MetadataFreshness::Cached
        } else {
            MetadataFreshness::Partial
        };
        col.resolver_notes.push(format!(
            "Recovered from previous session {}",
            manifest.session_id
        ));
        Some(col)
    }

    // ── Sessions & Jobs ─────────────────────────────────────────────────────
    pub fn save_session(&self, manifest: &SessionManifest) -> Result<(), String> {
        let updated_at = utc_now_iso();
        let manifest_json = if manifest.jobs.len() as i64 > LARGE_SESSION_JOB_THRESHOLD {
            let mut light = manifest.clone();
            light.jobs.clear();
            serde_json::to_string(&light).map_err(|e| e.to_string())?
        } else {
            serde_json::to_string(manifest).map_err(|e| e.to_string())?
        };
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO sessions (session_id, collection_name, source_provider, source_id, source_url, status, output_dir, audio_format, bitrate_kbps, quality_mode, created_at, updated_at, manifest_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(session_id) DO UPDATE SET
                 collection_name=excluded.collection_name,
                 status=excluded.status,
                 output_dir=excluded.output_dir,
                 audio_format=excluded.audio_format,
                 bitrate_kbps=excluded.bitrate_kbps,
                 quality_mode=excluded.quality_mode,
                 updated_at=excluded.updated_at,
                 manifest_json=excluded.manifest_json",
            params![
                manifest.session_id,
                manifest.collection.name,
                manifest.collection.source_provider,
                manifest.collection.source_id,
                manifest.collection.source_url,
                manifest.status,
                manifest.output_dir,
                manifest.audio_format,
                manifest.bitrate_kbps as i64,
                manifest.quality_mode,
                manifest.created_at,
                updated_at,
                manifest_json
            ],
        )
        .map_err(|e| e.to_string())?;
        for job in &manifest.jobs {
            upsert_job_tx(&tx, job)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Persist a new or updated session together with all `track_jobs` and ordered `persistent_queue` rows atomically.
    pub fn save_session_with_queue(&self, manifest: &SessionManifest) -> Result<(), String> {
        let updated_at = utc_now_iso();
        let manifest_json = if manifest.jobs.len() as i64 > LARGE_SESSION_JOB_THRESHOLD {
            let mut light = manifest.clone();
            light.jobs.clear();
            serde_json::to_string(&light).map_err(|e| e.to_string())?
        } else {
            serde_json::to_string(manifest).map_err(|e| e.to_string())?
        };
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO sessions (session_id, collection_name, source_provider, source_id, source_url, status, output_dir, audio_format, bitrate_kbps, quality_mode, created_at, updated_at, manifest_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(session_id) DO UPDATE SET
                 collection_name=excluded.collection_name,
                 status=excluded.status,
                 output_dir=excluded.output_dir,
                 audio_format=excluded.audio_format,
                 bitrate_kbps=excluded.bitrate_kbps,
                 quality_mode=excluded.quality_mode,
                 updated_at=excluded.updated_at,
                 manifest_json=excluded.manifest_json",
            params![
                manifest.session_id,
                manifest.collection.name,
                manifest.collection.source_provider,
                manifest.collection.source_id,
                manifest.collection.source_url,
                manifest.status,
                manifest.output_dir,
                manifest.audio_format,
                manifest.bitrate_kbps as i64,
                manifest.quality_mode,
                manifest.created_at,
                updated_at,
                manifest_json
            ],
        )
        .map_err(|e| e.to_string())?;
        for (order, job) in manifest.jobs.iter().enumerate() {
            upsert_job_tx(&tx, job)?;
            sync_queue_row_conn(&tx, job, Some(order))?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Transactionally synchronize one job state transition across `track_jobs`, `persistent_queue`, and parent `sessions`.
    /// Never overwrites sibling jobs in `sessions.manifest_json`.
    /// Returns `(updated_manifest_if_found, transitioned_to_settled)`.
    pub fn sync_job_transition(
        &self,
        job: &TrackJob,
        queue_order: Option<usize>,
    ) -> Result<(Option<SessionManifest>, bool), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        upsert_job_tx(&tx, job)?;
        sync_queue_row_conn(&tx, job, queue_order)?;

        let mut updated_manifest: Option<SessionManifest> = None;
        let mut transitioned_to_settled = false;
        let now = utc_now_iso();

        let job_count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM track_jobs WHERE session_id = ?1",
                params![&job.session_id],
                |r| r.get(0),
            )
            .unwrap_or(0);

        if job_count > LARGE_SESSION_JOB_THRESHOLD {
            // Fast O(1)-memory path for large collections (3,000+ songs):
            // Never deserialize/rewrite multi-megabyte `sessions.manifest_json` on every track tick!
            if let Some(prev_status) = tx
                .query_row(
                    "SELECT status FROM sessions WHERE session_id = ?1",
                    params![&job.session_id],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                let was_active =
                    matches!(prev_status.as_str(), "running" | "pending" | "preparing");
                let (active, pending, paused, failed, review, completed, cancelled) =
                    query_session_status_counts_tx(&tx, &job.session_id);
                let next_status = derive_session_status_from_counts(
                    job_count as usize,
                    active,
                    pending,
                    paused,
                    failed,
                    review,
                    completed,
                    cancelled,
                );
                let is_now_active =
                    matches!(next_status, "running" | "pending" | "preparing");
                transitioned_to_settled = was_active && !is_now_active;
                tx.execute(
                    "UPDATE sessions SET status = ?1, updated_at = ?2 WHERE session_id = ?3",
                    params![next_status, now, &job.session_id],
                )
                .map_err(|e| e.to_string())?;
            }
        } else if let Some((prev_status, json)) = tx
            .query_row(
                "SELECT status, manifest_json FROM sessions WHERE session_id = ?1",
                params![&job.session_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        {
            if let Ok(mut manifest) = serde_json::from_str::<SessionManifest>(&json) {
                let was_active =
                    matches!(prev_status.as_str(), "running" | "pending" | "preparing");
                if let Some(slot) = manifest.jobs.iter_mut().find(|j| j.job_id == job.job_id) {
                    *slot = job.clone();
                } else {
                    manifest.jobs.push(job.clone());
                }
                let next_status = compute_session_status(&manifest.jobs).to_string();
                let is_now_active =
                    matches!(next_status.as_str(), "running" | "pending" | "preparing");
                transitioned_to_settled = was_active && !is_now_active;
                manifest.status = next_status.clone();
                manifest.updated_at = now.clone();
                if manifest.jobs.len() == 1
                    && job.effective_audio_strategy()
                        == crate::models::AudioResolutionStrategy::DirectSourceAudio
                {
                    if !job.track.title.trim().is_empty() {
                        manifest.collection.name = job.track.title.clone();
                    }
                    manifest.collection.artwork_url = job.track.artwork_url.clone();
                    if let Some(first_track) = manifest.collection.tracks.first_mut() {
                        *first_track = job.track.clone();
                    }
                }
                let updated_json = serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE sessions SET collection_name = ?1, status = ?2, updated_at = ?3, manifest_json = ?4 WHERE session_id = ?5",
                    params![
                        manifest.collection.name,
                        next_status,
                        now,
                        updated_json,
                        &job.session_id
                    ],
                )
                .map_err(|e| e.to_string())?;
                updated_manifest = Some(manifest);
            }
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok((updated_manifest, transitioned_to_settled))
    }

    /// Lightweight SQL-aggregated status summary for any session (never loads full job JSON blobs).
    pub fn get_session_status_summary(
        &self,
        session_id: &str,
    ) -> Option<crate::models::SessionStatusSummary> {
        let conn = self.conn.lock().ok()?;
        let (collection_name, status, output_dir, source_provider, updated_at): (
            String,
            String,
            String,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT collection_name, status, output_dir, source_provider, updated_at
                 FROM sessions WHERE session_id = ?1",
                params![session_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()
            .ok()
            .flatten()?;
        let (active, pending, paused, failed, review, completed, cancelled) =
            query_session_status_counts_conn(&conn, session_id);
        let total = active + pending + paused + failed + review + completed + cancelled;
        Some(crate::models::SessionStatusSummary {
            session_id: session_id.to_string(),
            collection_name,
            status,
            total_jobs: total,
            completed_jobs: completed,
            skipped_jobs: 0,
            failed_jobs: failed,
            review_jobs: review,
            active_jobs: active,
            paused_jobs: paused,
            cancelled_jobs: cancelled,
            output_dir,
            source_provider,
            updated_at,
        })
    }

    /// Paginated job loader for virtualized UI tables.
    pub fn list_recent_jobs_page(&self, limit: usize, offset: usize) -> Vec<TrackJob> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT job_json FROM track_jobs ORDER BY updated_at DESC LIMIT ?1 OFFSET ?2",
        ) else {
            return Vec::new();
        };
        let rows = stmt
            .query_map(params![limit as i64, offset as i64], |r| r.get::<_, String>(0))
            .ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<TrackJob>(&json).ok())
            .collect()
    }

    /// Persist a social/generic-page enumeration cursor so resume does not restart from scratch.
    pub fn save_discovery_cursor(
        &self,
        cursor_key: &str,
        platform: &str,
        source_url: &str,
        next_cursor: Option<&str>,
        discovered_ids: &[String],
        is_complete: bool,
    ) -> Result<(), String> {
        let ids_json = serde_json::to_string(discovered_ids).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO social_discovery_cursors (cursor_key, platform, source_url, next_cursor, discovered_ids_json, discovered_count, is_complete, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(cursor_key) DO UPDATE SET
                 next_cursor=excluded.next_cursor,
                 discovered_ids_json=excluded.discovered_ids_json,
                 discovered_count=excluded.discovered_count,
                 is_complete=excluded.is_complete,
                 updated_at=excluded.updated_at",
            params![
                cursor_key,
                platform,
                source_url,
                next_cursor,
                ids_json,
                discovered_ids.len() as i64,
                is_complete as i64,
                utc_now_iso()
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_discovery_cursor(
        &self,
        cursor_key: &str,
    ) -> Option<(Option<String>, Vec<String>, bool)> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT next_cursor, discovered_ids_json, is_complete FROM social_discovery_cursors WHERE cursor_key = ?1",
            params![cursor_key],
            |r| {
                let next_c: Option<String> = r.get(0)?;
                let ids_json: String = r.get(1)?;
                let done: i64 = r.get(2)?;
                let ids: Vec<String> = serde_json::from_str(&ids_json).unwrap_or_default();
                Ok((next_c, ids, done != 0))
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn delete_discovery_cursor(&self, cursor_key: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "DELETE FROM social_discovery_cursors WHERE cursor_key = ?1",
                params![cursor_key],
            );
        }
    }

    pub fn count_jobs_by_status_sql(&self) -> (usize, usize, usize, usize, usize, usize) {
        let Ok(conn) = self.conn.lock() else {
            return (0, 0, 0, 0, 0, 0);
        };
        let mut active = 0usize;
        let mut pending = 0usize;
        let mut paused = 0usize;
        let mut failed = 0usize;
        let mut review = 0usize;
        let mut completed = 0usize;
        if let Ok(mut stmt) = conn.prepare(
            "SELECT overall_status, COUNT(*) FROM track_jobs GROUP BY overall_status",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            }) {
                for (st, c) in rows.flatten() {
                    let n = c.max(0) as usize;
                    match st.as_str() {
                        "running" => active += n,
                        "pending" | "ready" => pending += n,
                        "paused" => paused += n,
                        "failed" => failed += n,
                        "needs_review" | "needs_authorization" => review += n,
                        "completed" | "skipped" => completed += n,
                        _ => {}
                    }
                }
            }
        }
        (active, pending, paused, failed, review, completed)
    }

    pub fn hydrate_session_if_large(&self, mut manifest: SessionManifest) -> SessionManifest {
        let Ok(conn) = self.conn.lock() else {
            return manifest;
        };
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM track_jobs WHERE session_id = ?1",
                params![&manifest.session_id],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if count > LARGE_SESSION_JOB_THRESHOLD {
            if let Ok(mut stmt) = conn.prepare(
                "SELECT job_json FROM track_jobs WHERE session_id = ?1 ORDER BY updated_at DESC",
            ) {
                if let Ok(rows) = stmt.query_map(params![&manifest.session_id], |r| r.get::<_, String>(0)) {
                    let live: Vec<TrackJob> = rows
                        .flatten()
                        .filter_map(|j| serde_json::from_str::<TrackJob>(&j).ok())
                        .collect();
                    if !live.is_empty() {
                        manifest.jobs = live;
                    }
                }
            }
        }
        manifest
    }

    pub fn get_job(&self, job_id: &str) -> Option<TrackJob> {
        let conn = self.conn.lock().ok()?;
        let json: String = conn
            .query_row(
                "SELECT job_json FROM track_jobs WHERE job_id = ?1",
                params![job_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        serde_json::from_str(&json).ok()
    }

    pub fn get_job_with_session(&self, job_id: &str) -> Option<(TrackJob, SessionManifest)> {
        let conn = self.conn.lock().ok()?;
        let (job_json, ses_id): (String, String) = conn
            .query_row(
                "SELECT job_json, session_id FROM track_jobs WHERE job_id = ?1",
                params![job_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()?;
        let ses_json: String = conn
            .query_row(
                "SELECT manifest_json FROM sessions WHERE session_id = ?1",
                params![ses_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        let job = serde_json::from_str::<TrackJob>(&job_json).ok()?;
        let ses = serde_json::from_str::<SessionManifest>(&ses_json).ok()?;
        Some((job, ses))
    }

    pub fn upsert_job(&self, job: &TrackJob) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        upsert_job_conn(&conn, job)
    }

    pub fn list_sessions(&self, limit: usize) -> Vec<SessionManifest> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT manifest_json FROM sessions ORDER BY updated_at DESC LIMIT ?1")
        else {
            return Vec::new();
        };
        let rows = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<SessionManifest>(&json).ok())
            .collect()
    }

    pub fn get_session(&self, session_id: &str) -> Option<SessionManifest> {
        let json: String = {
            let conn = self.conn.lock().ok()?;
            conn.query_row(
                "SELECT manifest_json FROM sessions WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?
        };
        let manifest = serde_json::from_str::<SessionManifest>(&json).ok()?;
        Some(self.hydrate_session_if_large(manifest))
    }

    pub fn list_failed_jobs(&self, limit: usize) -> Vec<TrackJob> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT job_json FROM track_jobs
             WHERE overall_status IN ('failed', 'needs_review', 'needs_authorization', 'cancelled', 'paused')
             ORDER BY updated_at DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let rows = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<TrackJob>(&json).ok())
            .collect()
    }

    pub fn list_recent_jobs(&self, limit: usize) -> Vec<TrackJob> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT job_json FROM track_jobs ORDER BY updated_at DESC LIMIT ?1")
        else {
            return Vec::new();
        };
        let rows = stmt
            .query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<TrackJob>(&json).ok())
            .collect()
    }

    pub fn find_completed_job_by_identity(&self, identity: &str) -> Option<TrackJob> {
        let conn = self.conn.lock().ok()?;
        let json: String = conn
            .query_row(
                "SELECT job_json FROM track_jobs WHERE track_identity = ?1 AND is_complete = 1 ORDER BY updated_at DESC LIMIT 1",
                params![identity],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        serde_json::from_str(&json).ok()
    }

    // ── Persistent Queue ────────────────────────────────────────────────────
    pub fn save_queue_job(&self, job: &TrackJob, order: usize, state: &str) -> Result<(), String> {
        let json = serde_json::to_string(job).map_err(|e| e.to_string())?;
        let mode = match job.media_mode {
            crate::models::DownloadMode::Audio => "audio",
            crate::models::DownloadMode::Video => "video",
        };
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO persistent_queue (job_id, session_id, queue_order, media_mode, state, job_json, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(job_id) DO UPDATE SET
                 queue_order=excluded.queue_order,
                 state=excluded.state,
                 job_json=excluded.job_json,
                 updated_at=excluded.updated_at",
            params![job.job_id, job.session_id, order as i64, mode, state, json, utc_now_iso()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn remove_queue_job(&self, job_id: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "DELETE FROM persistent_queue WHERE job_id = ?1",
                params![job_id],
            );
        }
    }

    pub fn load_incomplete_queue_jobs(&self) -> Vec<TrackJob> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        // Authoritative recovery reads `track_jobs` (NOT stale `persistent_queue.job_json`).
        let Ok(mut stmt) = conn.prepare(
            "SELECT tj.job_json
             FROM track_jobs tj
             LEFT JOIN persistent_queue pq ON pq.job_id = tj.job_id
             WHERE tj.is_complete = 0
               AND tj.overall_status IN ('pending', 'ready', 'paused', 'running')
             ORDER BY COALESCE(pq.queue_order, 999999) ASC, tj.updated_at ASC",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<TrackJob>(&json).ok())
            .filter(|job| {
                !job.is_complete
                    && matches!(
                        job.overall_status(),
                        "pending" | "ready" | "paused" | "running"
                    )
            })
            .collect()
    }

    /// Reconcile orphaned `running` jobs and stale `persistent_queue` rows on application startup.
    /// - Orphaned `running` jobs become `paused` (retaining approved candidate & existing partial file).
    /// - `needs_review` and `needs_authorization` jobs retain their status and are NEVER auto-restarted.
    /// - Completed, skipped, cancelled, or deleted jobs are pruned from `persistent_queue`.
    pub fn reconcile_interrupted_jobs(&self) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = utc_now_iso();
        let mut affected_sessions: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut reconciled = 0usize;

        // 1. Prune orphan persistent_queue rows whose job no longer exists or is terminal.
        tx.execute(
            "DELETE FROM persistent_queue
             WHERE job_id NOT IN (SELECT job_id FROM track_jobs)
                OR job_id IN (
                    SELECT job_id FROM track_jobs
                    WHERE is_complete = 1 OR overall_status IN ('completed', 'skipped', 'cancelled')
                )",
            [],
        )
        .map_err(|e| e.to_string())?;

        // 2. Reconcile orphaned `running` track_jobs -> `paused` (preserving partial file only if present).
        let running_rows: Vec<(String, String)> = {
            let mut stmt = tx
                .prepare("SELECT job_id, job_json FROM track_jobs WHERE overall_status = 'running'")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };

        for (_job_id, json) in running_rows {
            let Ok(mut job) = serde_json::from_str::<TrackJob>(&json) else {
                continue;
            };
            if job.is_complete {
                continue;
            }
            if let Some(ref tp) = job.temp_path {
                if !Path::new(tp).is_file() {
                    job.temp_path = None;
                }
            }
            if job.stages.metadata == StageStatus::Running {
                job.stages.metadata = if job.track.title.is_empty() {
                    StageStatus::Pending
                } else {
                    StageStatus::Done
                };
            }
            if job.stages.matching == StageStatus::Running {
                job.stages.matching = if job.user_authorized && job.selected_candidate.is_some() {
                    StageStatus::Done
                } else {
                    StageStatus::Pending
                };
            }
            for stage in [
                &mut job.stages.conversion,
                &mut job.stages.tagging,
                &mut job.stages.artwork,
                &mut job.stages.verification,
            ] {
                if *stage == StageStatus::Running {
                    *stage = StageStatus::Pending;
                }
            }
            job.stages.downloading = StageStatus::Paused;
            job.current_stage = "paused".to_string();
            job.speed_text.clear();
            job.eta_text.clear();
            job.error_message = Some(if job.temp_path.is_some() {
                "Interrupted when application closed — partial file preserved for resume."
                    .to_string()
            } else {
                "Interrupted when application closed — ready to resume.".to_string()
            });
            job.updated_at = now.clone();
            upsert_job_tx(&tx, &job)?;
            sync_queue_row_conn(&tx, &job, None)?;
            affected_sessions.insert(job.session_id.clone());
            reconciled += 1;
        }

        // 3. Ensure every remaining persistent_queue row mirrors authoritative `track_jobs` state & JSON.
        let drift_rows: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "SELECT tj.job_json
                     FROM persistent_queue pq
                     INNER JOIN track_jobs tj ON pq.job_id = tj.job_id
                     WHERE pq.state != tj.overall_status OR pq.job_json != tj.job_json",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        for json in drift_rows {
            if let Ok(job) = serde_json::from_str::<TrackJob>(&json) {
                sync_queue_row_conn(&tx, &job, None)?;
                affected_sessions.insert(job.session_id);
            }
        }

        // 4. Sync affected parent sessions' `manifest_json` and `status`.
        for sid in affected_sessions {
            let latest_jobs: Vec<TrackJob> = {
                let mut stmt = tx
                    .prepare("SELECT job_json FROM track_jobs WHERE session_id = ?1")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![&sid], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.flatten()
                    .filter_map(|j| serde_json::from_str::<TrackJob>(&j).ok())
                    .collect()
            };
            let by_id: std::collections::HashMap<String, TrackJob> = latest_jobs
                .into_iter()
                .map(|j| (j.job_id.clone(), j))
                .collect();
            if let Some(json) = tx
                .query_row(
                    "SELECT manifest_json FROM sessions WHERE session_id = ?1",
                    params![&sid],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                if let Ok(mut manifest) = serde_json::from_str::<SessionManifest>(&json) {
                    for slot in &mut manifest.jobs {
                        if let Some(latest) = by_id.get(&slot.job_id) {
                            *slot = latest.clone();
                        }
                    }
                    let status = compute_session_status(&manifest.jobs).to_string();
                    manifest.status = status.clone();
                    manifest.updated_at = now.clone();
                    let updated_json =
                        serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
                    tx.execute(
                        "UPDATE sessions SET status = ?1, updated_at = ?2, manifest_json = ?3 WHERE session_id = ?4",
                        params![status, now, updated_json, &sid],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(reconciled)
    }

    pub fn reconcile_interrupted_direct_downloads(&self) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = utc_now_iso();
        let rows: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "SELECT job_json FROM direct_downloads WHERE status IN ('downloading', 'inspecting')",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        let mut count = 0usize;
        for json in rows {
            if let Ok(mut job) = serde_json::from_str::<DirectDownloadJob>(&json) {
                job.status = DirectDownloadStatus::Paused;
                job.speed_text.clear();
                job.eta_text.clear();
                if let Some(ref tp) = job.temp_path {
                    if !Path::new(tp).is_file() {
                        job.temp_path = None;
                    }
                }
                job.error_message =
                    Some("Interrupted when application closed — ready to resume.".to_string());
                job.updated_at = now.clone();
                let updated_json = serde_json::to_string(&job).map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE direct_downloads SET status = 'paused', updated_at = ?1, job_json = ?2 WHERE id = ?3",
                    params![now, updated_json, &job.id],
                )
                .map_err(|e| e.to_string())?;
                count += 1;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(count)
    }

    // ── Queue, History & Failure Cleanup (DB-only; NEVER deletes media files on disk!) ──
    pub fn remove_jobs_bulk(&self, job_ids: &[String]) -> Result<usize, String> {
        if job_ids.is_empty() {
            return Ok(0);
        }
        let id_set: std::collections::HashSet<&str> = job_ids.iter().map(String::as_str).collect();
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut affected_sessions: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut removed = 0usize;

        for id in job_ids {
            if let Some(sid) = tx
                .query_row(
                    "SELECT session_id FROM track_jobs WHERE job_id = ?1",
                    params![id],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                affected_sessions.insert(sid);
            }
            tx.execute(
                "DELETE FROM persistent_queue WHERE job_id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
            removed += tx
                .execute("DELETE FROM track_jobs WHERE job_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }

        // Keep each parent session's manifest_json and status consistent with deleted job rows.
        for sid in affected_sessions {
            if let Some(json) = tx
                .query_row(
                    "SELECT manifest_json FROM sessions WHERE session_id = ?1",
                    params![&sid],
                    |r| r.get::<_, String>(0),
                )
                .optional()
                .map_err(|e| e.to_string())?
            {
                if let Ok(mut manifest) = serde_json::from_str::<SessionManifest>(&json) {
                    manifest
                        .jobs
                        .retain(|j| !id_set.contains(j.job_id.as_str()));
                    let status = compute_session_status(&manifest.jobs).to_string();
                    manifest.status = status.clone();
                    manifest.updated_at = utc_now_iso();
                    let updated_json =
                        serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
                    tx.execute(
                        "UPDATE sessions SET status = ?1, manifest_json = ?2, updated_at = ?3 WHERE session_id = ?4",
                        params![status, updated_json, manifest.updated_at, &sid],
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(removed)
    }

    pub fn list_job_ids_by_status(
        &self,
        statuses: &[&str],
        exclude_ids: &std::collections::HashSet<String>,
    ) -> Vec<String> {
        if statuses.is_empty() {
            return Vec::new();
        }
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let placeholders = vec!["?"; statuses.len()].join(",");
        let sql = format!("SELECT job_id FROM track_jobs WHERE overall_status IN ({placeholders})");
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            statuses.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let Ok(rows) = stmt.query_map(params_refs.as_slice(), |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten()
            .filter(|id| !exclude_ids.contains(id))
            .collect()
    }

    pub fn delete_sessions_bulk(
        &self,
        session_ids: &[String],
        active_job_ids: &std::collections::HashSet<String>,
    ) -> Result<usize, String> {
        if session_ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        for sid in session_ids {
            // Never delete a session that still has an actively running job
            let has_active = if active_job_ids.is_empty() {
                false
            } else {
                let mut stmt = tx
                    .prepare("SELECT job_id FROM track_jobs WHERE session_id = ?1")
                    .map_err(|e| e.to_string())?;
                let found = stmt
                    .query_map(params![sid], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .flatten()
                    .any(|jid| active_job_ids.contains(&jid));
                found
            };
            if has_active {
                continue;
            }
            tx.execute(
                "DELETE FROM persistent_queue WHERE session_id = ?1",
                params![sid],
            )
            .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM track_jobs WHERE session_id = ?1", params![sid])
                .map_err(|e| e.to_string())?;
            deleted += tx
                .execute("DELETE FROM sessions WHERE session_id = ?1", params![sid])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(deleted)
    }

    pub fn clear_all_inactive_sessions(
        &self,
        active_job_ids: &std::collections::HashSet<String>,
    ) -> Result<usize, String> {
        let all_ids: Vec<String> = self
            .list_sessions(5000)
            .into_iter()
            .map(|s| s.session_id)
            .collect();
        self.delete_sessions_bulk(&all_ids, active_job_ids)
    }

    // ── Direct / M3U8 Downloads Persistence ─────────────────────────────────
    pub fn save_direct_download(&self, job: &DirectDownloadJob) -> Result<(), String> {
        let status = serde_json::to_value(job.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "pending".to_string());
        let json = serde_json::to_string(job).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO direct_downloads (id, url, kind, filename, status, output_path, created_at, updated_at, job_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                 filename=excluded.filename,
                 status=excluded.status,
                 output_path=excluded.output_path,
                 updated_at=excluded.updated_at,
                 job_json=excluded.job_json",
            params![
                job.id,
                job.url,
                job.kind,
                job.filename,
                status,
                job.output_path,
                job.created_at,
                job.updated_at,
                json
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_direct_downloads(&self, limit: usize) -> Vec<DirectDownloadJob> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT job_json FROM direct_downloads ORDER BY updated_at DESC LIMIT ?1")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<DirectDownloadJob>(&json).ok())
            .collect()
    }

    pub fn get_direct_download(&self, id: &str) -> Option<DirectDownloadJob> {
        let conn = self.conn.lock().ok()?;
        let json: String = conn
            .query_row(
                "SELECT job_json FROM direct_downloads WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        serde_json::from_str(&json).ok()
    }

    pub fn delete_direct_downloads_bulk(&self, ids: &[String]) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        for id in ids {
            deleted += tx
                .execute("DELETE FROM direct_downloads WHERE id = ?1", params![id])
                .unwrap_or(0);
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(deleted)
    }

    pub fn clear_direct_downloads_by_status(&self, statuses: &[&str]) -> Result<usize, String> {
        if statuses.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let placeholders = vec!["?"; statuses.len()].join(",");
        let sql = format!("DELETE FROM direct_downloads WHERE status IN ({placeholders})");
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            statuses.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        conn.execute(&sql, params_refs.as_slice())
            .map_err(|e| e.to_string())
    }

    // ── Universal Downloader & Converter Jobs Persistence ───────────────────
    pub fn save_universal_job(&self, job: &UniversalJob) -> Result<(), String> {
        let status = serde_json::to_value(job.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "pending".to_string());
        let kind = serde_json::to_value(job.kind)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "direct_url".to_string());
        let json = serde_json::to_string(job).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO universal_jobs (id, kind, source, filename, status, output_path, created_at, updated_at, job_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                 filename=excluded.filename,
                 status=excluded.status,
                 output_path=excluded.output_path,
                 updated_at=excluded.updated_at,
                 job_json=excluded.job_json",
            params![
                job.id,
                kind,
                job.source,
                job.filename,
                status,
                job.output_path,
                job.created_at,
                job.updated_at,
                json
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_universal_jobs(&self, limit: usize) -> Vec<UniversalJob> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT job_json FROM universal_jobs ORDER BY updated_at DESC LIMIT ?1")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<UniversalJob>(&json).ok())
            .collect()
    }

    pub fn get_universal_job(&self, id: &str) -> Option<UniversalJob> {
        let conn = self.conn.lock().ok()?;
        let json: String = conn
            .query_row(
                "SELECT job_json FROM universal_jobs WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        serde_json::from_str(&json).ok()
    }

    pub fn delete_universal_jobs_bulk(&self, ids: &[String]) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        for id in ids {
            deleted += tx
                .execute("DELETE FROM universal_jobs WHERE id = ?1", params![id])
                .unwrap_or(0);
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(deleted)
    }

    pub fn clear_universal_jobs_by_status(&self, statuses: &[&str]) -> Result<usize, String> {
        if statuses.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let placeholders = vec!["?"; statuses.len()].join(",");
        let sql = format!("DELETE FROM universal_jobs WHERE status IN ({placeholders})");
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            statuses.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        conn.execute(&sql, params_refs.as_slice())
            .map_err(|e| e.to_string())
    }

    pub fn reconcile_interrupted_universal_jobs(&self) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let now = utc_now_iso();
        let rows: Vec<String> = {
            let mut stmt = tx
                .prepare(
                    "SELECT job_json FROM universal_jobs WHERE status IN ('pending','inspecting_url','resolving_resource','downloading','download_completed','preparing_conversion','converting','verifying_output')",
                )
                .map_err(|e| e.to_string())?;
            let mapped = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            mapped
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?
        };
        let mut count = 0usize;
        for json in rows {
            if let Ok(mut job) = serde_json::from_str::<UniversalJob>(&json) {
                job.status = UniversalJobStatus::Paused;
                job.speed_text.clear();
                job.eta_text.clear();
                job.error_message =
                    Some("Interrupted when application closed — click Retry/Resume to continue.".into());
                job.updated_at = now.clone();
                let updated_json = serde_json::to_string(&job).map_err(|e| e.to_string())?;
                tx.execute(
                    "UPDATE universal_jobs SET status = 'paused', updated_at = ?1, job_json = ?2 WHERE id = ?3",
                    params![now, updated_json, &job.id],
                )
                .map_err(|e| e.to_string())?;
                count += 1;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(count)
    }

    // ── Social Media Downloader (Schema v7) ─────────────────────────────────
    pub fn save_social_preview_cache(
        &self,
        cache_key: &str,
        platform: &str,
        post_id: Option<&str>,
        permalink: &str,
        payload_json: &str,
        ttl_minutes: u64,
    ) -> Result<(), String> {
        let now = Utc::now();
        let cached_at = now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string();
        let expires_at = (now + Duration::minutes(ttl_minutes.clamp(1, 1440) as i64))
            .format("%Y-%m-%dT%H:%M:%S+00:00")
            .to_string();
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO social_preview_cache (cache_key, platform, post_id, permalink, payload_json, cached_at, expires_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(cache_key) DO UPDATE SET
                 platform=excluded.platform,
                 post_id=excluded.post_id,
                 permalink=excluded.permalink,
                 payload_json=excluded.payload_json,
                 cached_at=excluded.cached_at,
                 expires_at=excluded.expires_at",
            params![cache_key, platform, post_id, permalink, payload_json, cached_at, expires_at],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_social_preview_cache(&self, cache_key: &str) -> Option<(String, String)> {
        let now = utc_now_iso();
        let conn = self.conn.lock().ok()?;
        let row: Option<(String, String, String)> = conn
            .query_row(
                "SELECT payload_json, cached_at, expires_at FROM social_preview_cache WHERE cache_key = ?1",
                params![cache_key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .ok()
            .flatten();
        let (payload, cached_at, expires_at) = row?;
        if expires_at <= now {
            let _ = conn.execute(
                "DELETE FROM social_preview_cache WHERE cache_key = ?1",
                params![cache_key],
            );
            return None;
        }
        Some((payload, cached_at))
    }

    pub fn clear_social_preview_cache(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute("DELETE FROM social_preview_cache", [])
            .map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_social_job_raw(
        &self,
        job_id: &str,
        session_id: &str,
        platform: &str,
        post_id: &str,
        asset_id: &str,
        permalink: &str,
        status: &str,
        output_path: Option<&str>,
        created_at: &str,
        updated_at: &str,
        job_json: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO social_jobs (job_id, session_id, platform, post_id, asset_id, permalink, status, output_path, created_at, updated_at, job_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(job_id) DO UPDATE SET
                 status=excluded.status,
                 output_path=excluded.output_path,
                 updated_at=excluded.updated_at,
                 job_json=excluded.job_json",
            params![
                job_id,
                session_id,
                platform,
                post_id,
                asset_id,
                permalink,
                status,
                output_path,
                created_at,
                updated_at,
                job_json
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_social_job_json(&self, job_id: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT job_json FROM social_jobs WHERE job_id = ?1",
            params![job_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_social_job_jsons(&self, limit: usize) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT job_json FROM social_jobs ORDER BY created_at DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .ok()
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn find_social_job_by_identity(
        &self,
        platform: &str,
        post_id: &str,
        asset_id: &str,
    ) -> Option<(String, String, Option<String>)> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT job_id, status, output_path FROM social_jobs WHERE platform = ?1 AND post_id = ?2 AND asset_id = ?3 ORDER BY updated_at DESC LIMIT 1",
            params![platform, post_id, asset_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn delete_social_jobs_bulk(&self, ids: &[String]) -> Result<usize, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let placeholders = std::iter::repeat("?")
            .take(ids.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!("DELETE FROM social_jobs WHERE job_id IN ({placeholders})");
        let refs: Vec<&dyn rusqlite::ToSql> = ids.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        conn.execute(&sql, refs.as_slice())
            .map_err(|e| e.to_string())
    }

    pub fn clear_social_jobs_by_status(&self, statuses: &[&str]) -> Result<usize, String> {
        if statuses.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let placeholders = std::iter::repeat("?")
            .take(statuses.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!("DELETE FROM social_jobs WHERE status IN ({placeholders})");
        let refs: Vec<&dyn rusqlite::ToSql> =
            statuses.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        conn.execute(&sql, refs.as_slice())
            .map_err(|e| e.to_string())
    }

    pub fn list_interrupted_social_job_jsons(&self) -> Vec<(String, String)> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT job_id, job_json FROM social_jobs WHERE status IN ('pending','resolving','downloading','converting','verifying')",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .ok()
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn save_social_batch_raw(
        &self,
        batch_id: &str,
        strategy: &str,
        status: &str,
        combined_output_path: Option<&str>,
        created_at: &str,
        updated_at: &str,
        batch_json: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO social_batches (batch_id, strategy, status, combined_output_path, created_at, updated_at, batch_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(batch_id) DO UPDATE SET
                 status=excluded.status,
                 combined_output_path=excluded.combined_output_path,
                 updated_at=excluded.updated_at,
                 batch_json=excluded.batch_json",
            params![
                batch_id,
                strategy,
                status,
                combined_output_path,
                created_at,
                updated_at,
                batch_json
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_social_batch_json(&self, batch_id: &str) -> Option<String> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT batch_json FROM social_batches WHERE batch_id = ?1",
            params![batch_id],
            |r| r.get(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn list_social_batch_jsons(&self, limit: usize) -> Vec<String> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT batch_json FROM social_batches ORDER BY created_at DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![limit as i64], |r| r.get::<_, String>(0))
            .ok()
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn clear_social_batches_by_status(&self, statuses: &[&str]) -> Result<usize, String> {
        if statuses.is_empty() {
            return Ok(0);
        }
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let placeholders = std::iter::repeat("?")
            .take(statuses.len())
            .collect::<Vec<_>>()
            .join(",");
        let sql = format!("DELETE FROM social_batches WHERE status IN ({placeholders})");
        let refs: Vec<&dyn rusqlite::ToSql> =
            statuses.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        conn.execute(&sql, refs.as_slice())
            .map_err(|e| e.to_string())
    }

    // ── Approved Sources ────────────────────────────────────────────────────
    pub fn save_approved_source(
        &self,
        track_identity: &str,
        candidate: &MatchCandidate,
        authorization_note: &str,
    ) -> Result<(), String> {
        let json = serde_json::to_string(candidate).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO approved_sources (track_identity, source_url, candidate_json, authorization_note, approved_at)
             VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(track_identity) DO UPDATE SET
                 source_url=excluded.source_url,
                 candidate_json=excluded.candidate_json,
                 authorization_note=excluded.authorization_note,
                 approved_at=excluded.approved_at",
            params![track_identity, candidate.url, json, authorization_note, utc_now_iso()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_approved_source(&self, track_identity: &str) -> Option<(MatchCandidate, String)> {
        let conn = self.conn.lock().ok()?;
        let (json, note): (String, String) = conn
            .query_row(
                "SELECT candidate_json, authorization_note FROM approved_sources WHERE track_identity = ?1",
                params![track_identity],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()?;
        let cand: MatchCandidate = serde_json::from_str(&json).ok()?;
        Some((cand, note))
    }

    pub fn delete_approved_source(&self, track_identity: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "DELETE FROM approved_sources WHERE track_identity = ?1",
                params![track_identity],
            );
        }
    }

    // ── Library Entries ─────────────────────────────────────────────────────
    pub fn replace_library_entries(&self, entries: &[LibraryEntry]) -> Result<(), String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM library_entries", [])
            .map_err(|e| e.to_string())?;
        for entry in entries {
            upsert_library_tx(&tx, entry)?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn upsert_library_entry(&self, entry: &LibraryEntry) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        upsert_library_conn(&conn, entry)
    }

    pub fn delete_library_entry(&self, file_path: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "DELETE FROM library_entries WHERE file_path = ?1",
                params![file_path],
            );
        }
    }

    pub fn list_library_entries(&self) -> Vec<LibraryEntry> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT entry_json FROM library_entries ORDER BY artist, title")
        else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<LibraryEntry>(&json).ok())
            .collect()
    }

    // ── Cookie Profiles (metadata only, zero raw values!) ──────────────────
    pub fn save_cookie_profile(&self, profile: &CookieProfile) -> Result<(), String> {
        let json = serde_json::to_string(profile).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO cookie_profiles (profile_id, label, source_type, status, profile_json, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(profile_id) DO UPDATE SET
                 label=excluded.label,
                 source_type=excluded.source_type,
                 status=excluded.status,
                 profile_json=excluded.profile_json,
                 updated_at=excluded.updated_at",
            params![profile.profile_id, profile.label, profile.source_type, profile.status, json, utc_now_iso()],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_cookie_profiles(&self) -> Vec<CookieProfile> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) =
            conn.prepare("SELECT profile_json FROM cookie_profiles ORDER BY updated_at DESC, profile_id ASC")
        else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).ok();
        let Some(rows) = rows else { return Vec::new() };
        let mut profiles: Vec<CookieProfile> = rows
            .flatten()
            .filter_map(|json| serde_json::from_str::<CookieProfile>(&json).ok())
            .collect();
        profiles.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        profiles
    }

    pub fn update_cookie_profiles_tx<F>(&self, updater: F) -> Result<Vec<CookieProfile>, String>
    where
        F: FnOnce(&mut Vec<CookieProfile>) -> Result<(), String>,
    {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut profiles: Vec<CookieProfile> = {
            let mut stmt = tx
                .prepare("SELECT profile_json FROM cookie_profiles ORDER BY updated_at DESC, profile_id ASC")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.flatten()
                .filter_map(|json| serde_json::from_str::<CookieProfile>(&json).ok())
                .collect()
        };
        profiles.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        updater(&mut profiles)?;
        let now = utc_now_iso();
        for profile in &profiles {
            let json = serde_json::to_string(profile).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO cookie_profiles (profile_id, label, source_type, status, profile_json, updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6)
                 ON CONFLICT(profile_id) DO UPDATE SET
                     label=excluded.label,
                     source_type=excluded.source_type,
                     status=excluded.status,
                     profile_json=excluded.profile_json,
                     updated_at=excluded.updated_at",
                params![
                    profile.profile_id,
                    profile.label,
                    profile.source_type,
                    profile.status,
                    json,
                    now
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        profiles.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        Ok(profiles)
    }

    pub fn delete_cookie_profile(&self, profile_id: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "DELETE FROM cookie_profiles WHERE profile_id = ?1",
                params![profile_id],
            );
        }
    }

    // ── Dependency Release Cache ────────────────────────────────────────────
    pub fn get_dep_cache(&self, dep_id: &str, channel: &str) -> Option<CachedReleaseInfo> {
        let conn = self.conn.lock().ok()?;
        conn.query_row(
            "SELECT latest_version, asset_url, asset_sha256, checksum_url, release_url, etag, last_modified, checked_at
             FROM dependency_cache WHERE dep_id = ?1 AND channel = ?2",
            params![dep_id, channel],
            |r| {
                Ok(CachedReleaseInfo {
                    latest_version: r.get(0)?,
                    asset_url: r.get(1)?,
                    asset_sha256: r.get(2)?,
                    checksum_url: r.get(3)?,
                    release_url: r.get(4)?,
                    etag: r.get(5)?,
                    last_modified: r.get(6)?,
                    checked_at: r.get(7)?,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn save_dep_cache(&self, dep_id: &str, channel: &str, info: &CachedReleaseInfo) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "INSERT INTO dependency_cache (dep_id, channel, latest_version, asset_url, asset_sha256, checksum_url, release_url, etag, last_modified, checked_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(dep_id) DO UPDATE SET
                     channel=excluded.channel,
                     latest_version=excluded.latest_version,
                     asset_url=excluded.asset_url,
                     asset_sha256=excluded.asset_sha256,
                     checksum_url=excluded.checksum_url,
                     release_url=excluded.release_url,
                     etag=excluded.etag,
                     last_modified=excluded.last_modified,
                     checked_at=excluded.checked_at",
                params![
                    dep_id,
                    channel,
                    info.latest_version,
                    info.asset_url,
                    info.asset_sha256,
                    info.checksum_url,
                    info.release_url,
                    info.etag,
                    info.last_modified,
                    info.checked_at
                ],
            );
        }
    }

    // ── Activity Logs ───────────────────────────────────────────────────────
    pub fn add_log(&self, event: &LogEvent) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO activity_logs (timestamp, level, category, message, details, job_id) VALUES (?1,?2,?3,?4,?5,?6)",
            params![event.timestamp, event.level, event.category, event.message, event.details, event.job_id],
        )
        .map_err(|e| e.to_string())?;
        let n = LOG_INSERT_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n % 128 == 0 {
            let _ = conn.execute(
                "DELETE FROM activity_logs WHERE id NOT IN (SELECT id FROM activity_logs ORDER BY id DESC LIMIT 5000)",
                [],
            );
        }
        Ok(())
    }

    pub fn list_logs(
        &self,
        level: Option<&str>,
        category: Option<&str>,
        search: Option<&str>,
        limit: usize,
    ) -> Vec<LogEvent> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let mut clauses: Vec<&str> = Vec::new();
        let mut vals: Vec<String> = Vec::new();
        if let Some(l) = level.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("ALL")) {
            clauses.push("level = ?");
            vals.push(l.to_uppercase());
        }
        if let Some(c) = category.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all")) {
            clauses.push("category = ?");
            vals.push(c.to_lowercase());
        }
        if let Some(q) = search.filter(|s| !s.trim().is_empty()) {
            clauses.push("(message LIKE ? OR details LIKE ?)");
            let pat = format!("%{}%", q.trim());
            vals.push(pat.clone());
            vals.push(pat);
        }
        let where_sql = if clauses.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", clauses.join(" AND "))
        };
        let sql = format!(
            "SELECT timestamp, level, category, message, details, job_id FROM activity_logs {where_sql} ORDER BY id DESC LIMIT {limit}"
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        let params_refs: Vec<&dyn rusqlite::ToSql> =
            vals.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
        let Ok(rows) = stmt.query_map(params_refs.as_slice(), |r| {
            Ok(LogEvent {
                timestamp: r.get(0)?,
                level: r.get(1)?,
                category: r.get(2)?,
                message: r.get(3)?,
                details: r.get(4)?,
                job_id: r.get(5)?,
            })
        }) else {
            return Vec::new();
        };
        let mut out: Vec<LogEvent> = rows.flatten().collect();
        out.reverse();
        out
    }

    pub fn clear_logs(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute("DELETE FROM activity_logs", []);
        }
    }

    pub fn cache_stats(&self) -> serde_json::Value {
        let Ok(conn) = self.conn.lock() else {
            return serde_json::json!({});
        };
        let count = |table: &str| -> i64 {
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap_or(0)
        };
        serde_json::json!({
            "cached_collections": count("collection_cache"),
            "sessions": count("sessions"),
            "track_jobs": count("track_jobs"),
            "direct_downloads": count("direct_downloads"),
            "bulk_imports": count("bulk_imports"),
            "approved_sources": count("approved_sources"),
            "library_entries": count("library_entries"),
            "cookie_profiles": count("cookie_profiles"),
            "activity_logs": count("activity_logs"),
        })
    }

    // ── Bulk Import History & Duplicate Index ───────────────────────────────
    /// Build a mode-consistent index of active jobs, completed jobs, and previously imported keys.
    /// Does not modify any database records.
    pub fn build_bulk_history_index(
        &self,
        mode: DownloadMode,
    ) -> crate::bulk_import::ExistingHistoryIndex {
        let mut idx = crate::bulk_import::ExistingHistoryIndex::default();
        let Ok(conn) = self.conn.lock() else {
            return idx;
        };

        // 1. Track jobs: active/in-progress/review jobs and completed jobs (mode-aware for YouTube).
        if let Ok(mut stmt) = conn
            .prepare("SELECT track_identity, overall_status, is_complete, job_json FROM track_jobs")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(3)?,
                ))
            }) {
                for row in rows.flatten() {
                    let (identity, status, is_complete, json) = row;
                    let job_opt = serde_json::from_str::<TrackJob>(&json).ok();
                    let job_mode = job_opt.as_ref().map(|j| j.media_mode).unwrap_or(mode);
                    let mode_matches = job_mode == mode || identity.starts_with("spotify:");
                    if !mode_matches {
                        continue;
                    }
                    let is_active = is_complete == 0
                        && matches!(
                            status.as_str(),
                            "pending"
                                | "ready"
                                | "running"
                                | "paused"
                                | "needs_review"
                                | "needs_authorization"
                        );
                    let is_done =
                        is_complete != 0 || matches!(status.as_str(), "completed" | "skipped");
                    if !is_active && !is_done {
                        continue;
                    }
                    let target_set = if is_active {
                        &mut idx.active_keys
                    } else {
                        &mut idx.completed_keys
                    };
                    if !identity.is_empty() {
                        target_set.insert(identity);
                    }
                    if let Some(job) = job_opt {
                        if let Some(ref src_url) = job.track.source_url {
                            if let Some(ck) =
                                crate::bulk_import::canonical_dedup_key(src_url, job.media_mode)
                            {
                                target_set.insert(ck);
                            }
                        }
                        if let Some(yt_id) = job.track.source_ids.get("youtube") {
                            target_set.insert(format!("youtube:video:{yt_id}"));
                        }
                        if let Some(sp_id) = job.track.source_ids.get("spotify") {
                            target_set.insert(format!("spotify:track:{sp_id}"));
                        }
                    }
                }
            }
        }

        // 2. Active collection sessions (playlists/channels still running/pending/awaiting_review).
        if let Ok(mut stmt) = conn.prepare(
            "SELECT source_url, status, manifest_json FROM sessions WHERE status IN ('running', 'pending', 'preparing', 'awaiting_review', 'paused')",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for row in rows.flatten() {
                    if let (Some(src_url), Ok(manifest)) =
                        (row.0, serde_json::from_str::<SessionManifest>(&row.2))
                    {
                        if manifest.media_mode == mode {
                            if let Some(ck) =
                                crate::bulk_import::canonical_dedup_key(&src_url, manifest.media_mode)
                            {
                                idx.active_keys.insert(ck);
                            }
                        }
                    }
                }
            }
        }

        // 3. Previously imported canonical keys (same media mode, accepted/queued/completed items).
        let mode_str = match mode {
            DownloadMode::Audio => "audio",
            DownloadMode::Video => "video",
        };
        if let Ok(mut stmt) = conn.prepare(
            "SELECT bi.canonical_key
             FROM bulk_import_items bi
             INNER JOIN bulk_imports b ON b.import_id = bi.import_id
             WHERE b.media_mode = ?1
               AND bi.canonical_key IS NOT NULL
               AND bi.status IN ('queued', 'completed', 'needs_review', 'needs_authorization', 'failed')",
        ) {
            if let Ok(rows) = stmt.query_map(params![mode_str], |r| r.get::<_, String>(0)) {
                for key in rows.flatten() {
                    idx.imported_keys.insert(key);
                }
            }
        }

        idx
    }

    pub fn save_bulk_import_batch(
        &self,
        record: &BulkImportRecord,
        items: &[BulkImportItem],
    ) -> Result<(), String> {
        let mode_str = match record.media_mode {
            DownloadMode::Audio => "audio",
            DownloadMode::Video => "video",
        };
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO bulk_imports (
                import_id, source_type, source_label, chat_title, media_mode,
                total_found, supported_count, unsupported_count, duplicate_count,
                accepted_count, skipped_count, created_at, updated_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(import_id) DO UPDATE SET
                accepted_count=excluded.accepted_count,
                skipped_count=excluded.skipped_count,
                updated_at=excluded.updated_at",
            params![
                record.import_id,
                record.source_type,
                record.source_label,
                record.chat_title,
                mode_str,
                record.total_found as i64,
                record.supported_count as i64,
                record.unsupported_count as i64,
                record.duplicate_count as i64,
                record.accepted_count as i64,
                record.skipped_count as i64,
                record.created_at,
                record.updated_at,
            ],
        )
        .map_err(|e| e.to_string())?;

        tx.execute(
            "DELETE FROM bulk_import_items WHERE import_id = ?1",
            params![record.import_id],
        )
        .map_err(|e| e.to_string())?;

        for item in items {
            let rtype_str = serde_json::to_value(&item.resource_type)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "unknown".to_string());
            let status_str = serde_json::to_value(item.status)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_else(|| "valid".to_string());
            tx.execute(
                "INSERT INTO bulk_import_items (
                    item_id, import_id, item_order, original_url, canonical_url, canonical_key,
                    provider, route, resource_type, display_type, title, artist, duration_seconds,
                    artwork_url, status, duplicate_reason, message_date, error_message,
                    session_id, job_id
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20)",
                params![
                    item.item_id,
                    record.import_id,
                    item.item_order as i64,
                    item.original_url,
                    item.canonical_url,
                    item.canonical_key,
                    item.provider,
                    item.route,
                    rtype_str,
                    item.display_type,
                    item.title,
                    item.artist,
                    item.duration_seconds,
                    item.artwork_url,
                    status_str,
                    item.duplicate_reason,
                    item.message_date,
                    item.error_message,
                    item.session_id,
                    item.job_id,
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn list_bulk_imports(&self, limit: usize) -> Vec<BulkImportRecord> {
        let Ok(conn) = self.conn.lock() else {
            return Vec::new();
        };
        let Ok(mut stmt) = conn.prepare(
            "SELECT import_id, source_type, source_label, chat_title, media_mode,
                    total_found, supported_count, unsupported_count, duplicate_count,
                    accepted_count, skipped_count, created_at, updated_at
             FROM bulk_imports
             ORDER BY updated_at DESC
             LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let rows: Vec<BulkImportRecord> = stmt
            .query_map(params![limit as i64], |r| {
                let mode_str: String = r.get(4)?;
                Ok(BulkImportRecord {
                    import_id: r.get(0)?,
                    source_type: r.get(1)?,
                    source_label: r.get(2)?,
                    chat_title: r.get(3)?,
                    media_mode: if mode_str == "video" {
                        DownloadMode::Video
                    } else {
                        DownloadMode::Audio
                    },
                    total_found: r.get::<_, i64>(5)?.max(0) as usize,
                    supported_count: r.get::<_, i64>(6)?.max(0) as usize,
                    unsupported_count: r.get::<_, i64>(7)?.max(0) as usize,
                    duplicate_count: r.get::<_, i64>(8)?.max(0) as usize,
                    accepted_count: r.get::<_, i64>(9)?.max(0) as usize,
                    skipped_count: r.get::<_, i64>(10)?.max(0) as usize,
                    completed_count: 0,
                    failed_count: 0,
                    active_count: 0,
                    review_count: 0,
                    created_at: r.get(11)?,
                    updated_at: r.get(12)?,
                })
            })
            .ok()
            .map(|iter| iter.flatten().collect())
            .unwrap_or_default();
        drop(stmt);

        rows.into_iter()
            .map(|mut rec| {
                let items = load_bulk_items_with_live_status(&conn, &rec.import_id, rec.media_mode);
                recompute_bulk_record_live_counts(&mut rec, &items);
                rec
            })
            .collect()
    }

    pub fn get_bulk_import_detail(&self, import_id: &str) -> Option<BulkImportDetail> {
        let conn = self.conn.lock().ok()?;
        let mut rec = conn
            .query_row(
                "SELECT import_id, source_type, source_label, chat_title, media_mode,
                        total_found, supported_count, unsupported_count, duplicate_count,
                        accepted_count, skipped_count, created_at, updated_at
                 FROM bulk_imports
                 WHERE import_id = ?1",
                params![import_id],
                |r| {
                    let mode_str: String = r.get(4)?;
                    Ok(BulkImportRecord {
                        import_id: r.get(0)?,
                        source_type: r.get(1)?,
                        source_label: r.get(2)?,
                        chat_title: r.get(3)?,
                        media_mode: if mode_str == "video" {
                            DownloadMode::Video
                        } else {
                            DownloadMode::Audio
                        },
                        total_found: r.get::<_, i64>(5)?.max(0) as usize,
                        supported_count: r.get::<_, i64>(6)?.max(0) as usize,
                        unsupported_count: r.get::<_, i64>(7)?.max(0) as usize,
                        duplicate_count: r.get::<_, i64>(8)?.max(0) as usize,
                        accepted_count: r.get::<_, i64>(9)?.max(0) as usize,
                        skipped_count: r.get::<_, i64>(10)?.max(0) as usize,
                        completed_count: 0,
                        failed_count: 0,
                        active_count: 0,
                        review_count: 0,
                        created_at: r.get(11)?,
                        updated_at: r.get(12)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()?;
        let items = load_bulk_items_with_live_status(&conn, &rec.import_id, rec.media_mode);
        recompute_bulk_record_live_counts(&mut rec, &items);
        Some(BulkImportDetail { record: rec, items })
    }

    pub fn delete_bulk_imports(&self, import_ids: &[String]) -> Result<usize, String> {
        if import_ids.is_empty() {
            return Ok(0);
        }
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut deleted = 0usize;
        for id in import_ids {
            tx.execute(
                "DELETE FROM bulk_import_items WHERE import_id = ?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
            deleted += tx
                .execute("DELETE FROM bulk_imports WHERE import_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(deleted)
    }

    /// Clear import history ONLY — never touches download history, active jobs, library, or media files.
    pub fn clear_bulk_imports(&self) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM bulk_import_items", [])
            .map_err(|e| e.to_string())?;
        let deleted = tx
            .execute("DELETE FROM bulk_imports", [])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(deleted)
    }

    // ── Guided Tutorial State Persistence ───────────────────────────────────
    pub fn get_tutorial_state(&self) -> TutorialState {
        let Ok(conn) = self.conn.lock() else {
            return TutorialState::default();
        };
        conn.query_row(
            "SELECT first_run_completed, initial_tutorial_choice, full_tutorial_completed,
                    completed_tutorials_json, last_tutorial_version,
                    COALESCE(dep_setup_completed, 0), COALESCE(dep_setup_skipped, 0)
             FROM tutorial_state WHERE id = 1",
            [],
            |r| {
                let completed_json: String = r.get(3)?;
                let completed_tutorials: Vec<String> =
                    serde_json::from_str(&completed_json).unwrap_or_default();
                Ok(TutorialState {
                    first_run_completed: r.get::<_, i64>(0)? != 0,
                    initial_tutorial_choice: r.get(1)?,
                    full_tutorial_completed: r.get::<_, i64>(2)? != 0,
                    completed_tutorials,
                    last_tutorial_version: r.get(4)?,
                    dep_setup_completed: r.get::<_, i64>(5)? != 0,
                    dep_setup_skipped: r.get::<_, i64>(6)? != 0,
                })
            },
        )
        .optional()
        .ok()
        .flatten()
        .unwrap_or_default()
    }

    pub fn save_tutorial_state(&self, state: &TutorialState) -> Result<TutorialState, String> {
        let mut dedup = Vec::new();
        for id in &state.completed_tutorials {
            let trimmed = id.trim();
            if !trimmed.is_empty() && !dedup.iter().any(|x| x == trimmed) {
                dedup.push(trimmed.to_string());
            }
        }
        let cleaned = TutorialState {
            first_run_completed: state.first_run_completed,
            initial_tutorial_choice: state.initial_tutorial_choice.clone(),
            full_tutorial_completed: state.full_tutorial_completed,
            completed_tutorials: dedup,
            last_tutorial_version: state.last_tutorial_version.clone(),
            dep_setup_completed: state.dep_setup_completed,
            dep_setup_skipped: state.dep_setup_skipped,
        };
        let completed_json =
            serde_json::to_string(&cleaned.completed_tutorials).map_err(|e| e.to_string())?;
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO tutorial_state (
                id, first_run_completed, initial_tutorial_choice, full_tutorial_completed,
                completed_tutorials_json, last_tutorial_version, dep_setup_completed,
                dep_setup_skipped, updated_at
             ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                first_run_completed=excluded.first_run_completed,
                initial_tutorial_choice=excluded.initial_tutorial_choice,
                full_tutorial_completed=excluded.full_tutorial_completed,
                completed_tutorials_json=excluded.completed_tutorials_json,
                last_tutorial_version=excluded.last_tutorial_version,
                dep_setup_completed=excluded.dep_setup_completed,
                dep_setup_skipped=excluded.dep_setup_skipped,
                updated_at=excluded.updated_at",
            params![
                cleaned.first_run_completed as i64,
                cleaned.initial_tutorial_choice,
                cleaned.full_tutorial_completed as i64,
                completed_json,
                cleaned.last_tutorial_version,
                cleaned.dep_setup_completed as i64,
                cleaned.dep_setup_skipped as i64,
                utc_now_iso(),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(cleaned)
    }

    pub fn reset_tutorial_state(&self, reset_first_run: bool) -> Result<TutorialState, String> {
        let mut current = self.get_tutorial_state();
        current.full_tutorial_completed = false;
        current.completed_tutorials.clear();
        if reset_first_run {
            current.first_run_completed = false;
            current.initial_tutorial_choice = None;
        }
        self.save_tutorial_state(&current)
    }
}

fn load_bulk_items_with_live_status(
    conn: &Connection,
    import_id: &str,
    mode: DownloadMode,
) -> Vec<BulkImportItem> {
    let Ok(mut stmt) = conn.prepare(
        "SELECT item_id, item_order, original_url, canonical_url, canonical_key,
                provider, route, resource_type, display_type, title, artist, duration_seconds,
                artwork_url, status, duplicate_reason, message_date, error_message,
                session_id, job_id
         FROM bulk_import_items
         WHERE import_id = ?1
         ORDER BY item_order ASC",
    ) else {
        return Vec::new();
    };
    let mut items: Vec<BulkImportItem> = stmt
        .query_map(params![import_id], |r| {
            let rtype_str: String = r.get(7)?;
            let status_str: String = r.get(13)?;
            let resource_type: ResourceType =
                serde_json::from_value(serde_json::Value::String(rtype_str)).unwrap_or_default();
            let status: BulkItemStatus =
                serde_json::from_value(serde_json::Value::String(status_str)).unwrap_or_default();
            let display_type: String = r.get(8)?;
            let route: String = r.get(6)?;
            Ok(BulkImportItem {
                item_id: r.get(0)?,
                item_order: r.get::<_, i64>(1)?.max(0) as usize,
                original_url: r.get(2)?,
                canonical_url: r.get(3)?,
                canonical_key: r.get(4)?,
                provider: r.get(5)?,
                route: if route.is_empty() {
                    "music_video".to_string()
                } else {
                    route
                },
                display_type: if display_type.is_empty() {
                    crate::bulk_import::bulk_display_type(&resource_type, mode)
                } else {
                    display_type
                },
                resource_type,
                title: r.get(9)?,
                artist: r.get(10)?,
                duration_seconds: r.get(11)?,
                artwork_url: r.get(12)?,
                status,
                duplicate_reason: r.get(14)?,
                message_date: r.get(15)?,
                error_message: r.get(16)?,
                selected: false,
                session_id: r.get(17)?,
                job_id: r.get(18)?,
            })
        })
        .ok()
        .map(|iter| iter.flatten().collect())
        .unwrap_or_default();
    drop(stmt);

    // Reconcile linked jobs / sessions across ALL subsystems for live completion, failure, and review status.
    for item in &mut items {
        if let Some(ref jid) = item.job_id {
            if jid.starts_with("sjob_") {
                if let Ok(Some(st)) = conn
                    .query_row("SELECT status FROM social_jobs WHERE job_id = ?1", params![jid], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()
                {
                    item.status = match st.as_str() {
                        "completed" => BulkItemStatus::Completed,
                        "failed" | "cancelled" => BulkItemStatus::Failed,
                        "awaiting_authorization" => BulkItemStatus::NeedsAuthorization,
                        "pending" | "resolving" | "downloading" | "converting" | "verifying"
                        | "paused" => BulkItemStatus::Queued,
                        _ => item.status,
                    };
                }
            } else if jid.starts_with("ujob_") {
                if let Ok(Some(st)) = conn
                    .query_row("SELECT status FROM universal_jobs WHERE id = ?1", params![jid], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()
                {
                    item.status = match st.as_str() {
                        "completed" => BulkItemStatus::Completed,
                        "failed" | "cancelled" => BulkItemStatus::Failed,
                        _ => BulkItemStatus::Queued,
                    };
                }
            } else if jid.starts_with("dl_") {
                if let Ok(Some(st)) = conn
                    .query_row("SELECT status FROM direct_downloads WHERE id = ?1", params![jid], |r| {
                        r.get::<_, String>(0)
                    })
                    .optional()
                {
                    item.status = match st.as_str() {
                        "completed" => BulkItemStatus::Completed,
                        "failed" | "cancelled" => BulkItemStatus::Failed,
                        _ => BulkItemStatus::Queued,
                    };
                }
            } else if let Ok(Some((overall, title, err))) = conn
                .query_row(
                    "SELECT overall_status, title, error_message FROM track_jobs WHERE job_id = ?1",
                    params![jid],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                        ))
                    },
                )
                .optional()
            {
                if item.title.as_deref().unwrap_or("").is_empty() && !title.is_empty() {
                    item.title = Some(title);
                }
                item.status = match overall.as_str() {
                    "completed" | "skipped" => BulkItemStatus::Completed,
                    "failed" | "cancelled" => {
                        if err.is_some() {
                            item.error_message = err;
                        }
                        BulkItemStatus::Failed
                    }
                    "needs_review" => BulkItemStatus::NeedsReview,
                    "needs_authorization" => BulkItemStatus::NeedsAuthorization,
                    "running" | "ready" | "pending" | "paused" => BulkItemStatus::Queued,
                    _ => item.status,
                };
            }
        } else if let Some(ref sid) = item.session_id {
            if let Ok(Some(ses_status)) = conn
                .query_row(
                    "SELECT status FROM sessions WHERE session_id = ?1",
                    params![sid],
                    |r| r.get::<_, String>(0),
                )
                .optional()
            {
                item.status = match ses_status.as_str() {
                    "completed" => BulkItemStatus::Completed,
                    "completed_with_errors" | "cancelled" => BulkItemStatus::Failed,
                    "awaiting_review" => BulkItemStatus::NeedsReview,
                    "running" | "pending" | "preparing" | "paused" => BulkItemStatus::Queued,
                    _ => item.status,
                };
            }
        }
    }
    items
}

fn recompute_bulk_record_live_counts(rec: &mut BulkImportRecord, items: &[BulkImportItem]) {
    rec.completed_count = 0;
    rec.failed_count = 0;
    rec.active_count = 0;
    rec.review_count = 0;
    for item in items {
        match item.status {
            BulkItemStatus::Completed => rec.completed_count += 1,
            BulkItemStatus::Failed => rec.failed_count += 1,
            BulkItemStatus::Queued => rec.active_count += 1,
            BulkItemStatus::NeedsReview | BulkItemStatus::NeedsAuthorization => {
                rec.review_count += 1
            }
            _ => {}
        }
    }
}

fn upsert_job_tx(tx: &rusqlite::Transaction<'_>, job: &TrackJob) -> Result<(), String> {
    upsert_job_conn(tx, job)
}

fn sync_queue_row_conn(
    conn: &Connection,
    job: &TrackJob,
    queue_order: Option<usize>,
) -> Result<(), String> {
    let status = job.overall_status();
    if job.is_complete || matches!(status, "completed" | "skipped" | "cancelled") {
        conn.execute(
            "DELETE FROM persistent_queue WHERE job_id = ?1",
            params![job.job_id],
        )
        .map_err(|e| e.to_string())?;
        return Ok(());
    }
    let json = serde_json::to_string(job).map_err(|e| e.to_string())?;
    let mode = match job.media_mode {
        crate::models::DownloadMode::Audio => "audio",
        crate::models::DownloadMode::Video => "video",
    };
    let existing_order: i64 = conn
        .query_row(
            "SELECT queue_order FROM persistent_queue WHERE job_id = ?1",
            params![job.job_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .unwrap_or(queue_order.unwrap_or(0) as i64);
    let final_order = queue_order.map(|o| o as i64).unwrap_or(existing_order);
    conn.execute(
        "INSERT INTO persistent_queue (job_id, session_id, queue_order, media_mode, state, job_json, updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)
         ON CONFLICT(job_id) DO UPDATE SET
             queue_order=excluded.queue_order,
             media_mode=excluded.media_mode,
             state=excluded.state,
             job_json=excluded.job_json,
             updated_at=excluded.updated_at",
        params![
            job.job_id,
            job.session_id,
            final_order,
            mode,
            status,
            json,
            utc_now_iso()
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn upsert_job_conn(conn: &Connection, job: &TrackJob) -> Result<(), String> {
    let json = serde_json::to_string(job).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO track_jobs (job_id, session_id, track_identity, title, artist, overall_status, output_path, error_message, retries_used, is_complete, updated_at, job_json)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(job_id) DO UPDATE SET
             track_identity=excluded.track_identity,
             title=excluded.title,
             artist=excluded.artist,
             overall_status=excluded.overall_status,
             output_path=excluded.output_path,
             error_message=excluded.error_message,
             retries_used=excluded.retries_used,
             is_complete=excluded.is_complete,
             updated_at=excluded.updated_at,
             job_json=excluded.job_json",
        params![
            job.job_id,
            job.session_id,
            job.track.canonical_identity(),
            job.track.title,
            job.track.display_artists(),
            job.overall_status(),
            job.output_path,
            job.error_message,
            job.retries_used as i64,
            job.is_complete as i64,
            utc_now_iso(),
            json
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn upsert_library_tx(tx: &rusqlite::Transaction<'_>, e: &LibraryEntry) -> Result<(), String> {
    upsert_library_conn(tx, e)
}

fn upsert_library_conn(conn: &Connection, e: &LibraryEntry) -> Result<(), String> {
    let json = serde_json::to_string(e).map_err(|er| er.to_string())?;
    conn.execute(
        "INSERT INTO library_entries (file_path, entry_id, file_name, sha256_prefix, format, bitrate_kbps, title, artist, album, scanned_at, entry_json)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
         ON CONFLICT(file_path) DO UPDATE SET
             file_name=excluded.file_name,
             sha256_prefix=excluded.sha256_prefix,
             format=excluded.format,
             bitrate_kbps=excluded.bitrate_kbps,
             title=excluded.title,
             artist=excluded.artist,
             album=excluded.album,
             scanned_at=excluded.scanned_at,
             entry_json=excluded.entry_json",
        params![
            e.file_path,
            e.entry_id,
            e.file_name,
            e.sha256_prefix,
            e.format,
            e.bitrate_kbps,
            e.title,
            e.artist,
            e.album,
            e.scanned_at,
            json
        ],
    )
    .map_err(|er| er.to_string())?;
    Ok(())
}

pub fn dump_manifest_to_file(manifest: &SessionManifest) -> Result<PathBuf, String> {
    let path = get_manifests_dir().join(format!("{}.json", manifest.session_id));
    let json = serde_json::to_string_pretty(manifest).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path)
}

pub fn is_timestamp_stale(iso_ts: &str, ttl_hours: u64) -> bool {
    let Ok(dt) = DateTime::parse_from_rfc3339(iso_ts) else {
        return true;
    };
    let age = Utc::now() - dt.with_timezone(&Utc);
    age < Duration::zero() || age > Duration::hours(ttl_hours as i64)
}

fn query_session_status_counts_conn(
    conn: &Connection,
    session_id: &str,
) -> (usize, usize, usize, usize, usize, usize, usize) {
    let mut active = 0usize;
    let mut pending = 0usize;
    let mut paused = 0usize;
    let mut failed = 0usize;
    let mut review = 0usize;
    let mut completed = 0usize;
    let mut cancelled = 0usize;
    if let Ok(mut stmt) = conn.prepare(
        "SELECT overall_status, COUNT(*) FROM track_jobs WHERE session_id = ?1 GROUP BY overall_status",
    ) {
        if let Ok(rows) = stmt.query_map(params![session_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        }) {
            for (st, c) in rows.flatten() {
                let n = c.max(0) as usize;
                match st.as_str() {
                    "running" => active += n,
                    "pending" | "ready" => pending += n,
                    "paused" => paused += n,
                    "failed" => failed += n,
                    "needs_review" | "needs_authorization" => review += n,
                    "completed" | "skipped" => completed += n,
                    "cancelled" => cancelled += n,
                    _ => pending += n,
                }
            }
        }
    }
    (active, pending, paused, failed, review, completed, cancelled)
}

fn query_session_status_counts_tx(
    tx: &rusqlite::Transaction<'_>,
    session_id: &str,
) -> (usize, usize, usize, usize, usize, usize, usize) {
    let mut active = 0usize;
    let mut pending = 0usize;
    let mut paused = 0usize;
    let mut failed = 0usize;
    let mut review = 0usize;
    let mut completed = 0usize;
    let mut cancelled = 0usize;
    if let Ok(mut stmt) = tx.prepare(
        "SELECT overall_status, COUNT(*) FROM track_jobs WHERE session_id = ?1 GROUP BY overall_status",
    ) {
        if let Ok(rows) = stmt.query_map(params![session_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        }) {
            for (st, c) in rows.flatten() {
                let n = c.max(0) as usize;
                match st.as_str() {
                    "running" => active += n,
                    "pending" | "ready" => pending += n,
                    "paused" => paused += n,
                    "failed" => failed += n,
                    "needs_review" | "needs_authorization" => review += n,
                    "completed" | "skipped" => completed += n,
                    "cancelled" => cancelled += n,
                    _ => pending += n,
                }
            }
        }
    }
    (active, pending, paused, failed, review, completed, cancelled)
}

fn derive_session_status_from_counts(
    total: usize,
    active: usize,
    pending: usize,
    paused: usize,
    failed: usize,
    review: usize,
    completed: usize,
    cancelled: usize,
) -> &'static str {
    if total == 0 {
        return "pending";
    }
    if active > 0 || pending > 0 {
        return "running";
    }
    if review > 0 {
        return "needs_review";
    }
    if paused > 0 {
        return "paused";
    }
    if completed == total {
        return "completed";
    }
    if cancelled == total {
        return "cancelled";
    }
    if failed > 0 && completed > 0 {
        return "completed_with_errors";
    }
    if failed > 0 {
        return "failed";
    }
    "completed"
}

fn copy_missing_files(src_dir: &Path, dst_dir: &Path) -> u32 {
    if !src_dir.is_dir() {
        return 0;
    }
    let _ = std::fs::create_dir_all(dst_dir);
    let mut copied = 0u32;
    if let Ok(entries) = std::fs::read_dir(src_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name() {
                    let target = dst_dir.join(name);
                    if !target.exists() && std::fs::copy(&p, &target).is_ok() {
                        copied += 1;
                    }
                }
            }
        }
    }
    copied
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CollectionMetadata, TrackMetadata};

    #[test]
    fn migrates_legacy_spotifyt_db_idempotently() {
        let tmp = tempfile::tempdir().unwrap();
        let legacy = tmp.path().join("SpotifYT");
        let new_dir = tmp.path().join("IMD");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&new_dir).unwrap();

        // Create legacy DB with 1 session & 1 approved source
        let legacy_db = legacy.join("spotifyt.db");
        let conn = Connection::open(&legacy_db).unwrap();
        conn.execute_batch(SCHEMA_V1_SQL).unwrap();
        let col = CollectionMetadata {
            name: "Legacy Playlist".into(),
            source_provider: "spotify".into(),
            tracks: vec![TrackMetadata {
                title: "Test Song".into(),
                primary_artist: "Artist".into(),
                ..Default::default()
            }],
            is_complete: true,
            ..Default::default()
        };
        let manifest = SessionManifest {
            session_id: "ses_legacy1".into(),
            collection: col,
            jobs: vec![],
            created_at: utc_now_iso(),
            updated_at: utc_now_iso(),
            status: "completed".into(),
            output_dir: "C:/Music".into(),
            audio_format: "mp3".into(),
            bitrate_kbps: 320,
            quality_mode: "best_available".into(),
            media_mode: crate::models::DownloadMode::Audio,
        };
        conn.execute(
            "INSERT INTO sessions VALUES (?1,'Legacy Playlist','spotify',NULL,NULL,'completed','C:/Music','mp3',320,'best_available',?2,?2,?3)",
            params!["ses_legacy1", utc_now_iso(), serde_json::to_string(&manifest).unwrap()],
        ).unwrap();
        let cand = MatchCandidate {
            url: "https://music.youtube.com/watch?v=abc12345678".into(),
            title: "Test Song".into(),
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO approved_sources VALUES ('spotify:123', ?1, ?2, 'ok', ?3)",
            params![
                cand.url,
                serde_json::to_string(&cand).unwrap(),
                utc_now_iso()
            ],
        )
        .unwrap();
        std::fs::write(
            legacy.join("settings.json"),
            r#"{"audio_format":"flac","match_auto_threshold":0.85,"theme":"light"}"#,
        )
        .unwrap();

        let db = Database::open(Some(new_dir.join("intense_media.db"))).unwrap();
        let sm = SettingsManager::new(Some(new_dir.join("settings.json")));
        let rep = db.migrate_legacy_spotifyt_if_needed(&sm, Some(&legacy));
        assert!(rep.migrated);
        assert_eq!(rep.sessions_migrated, 1);
        assert_eq!(rep.approved_sources_migrated, 1);
        assert!(rep.settings_migrated);
        assert_eq!(sm.get().audio_format, "flac");
        assert!((sm.get().match_auto_threshold - 0.85).abs() < 0.001);
        assert!(db.get_session("ses_legacy1").is_some());
        assert!(legacy_db.is_file(), "Legacy DB must never be deleted!");

        // Idempotent second run
        let rep2 = db.migrate_legacy_spotifyt_if_needed(&sm, Some(&legacy));
        assert!(!rep2.migrated);
    }

    #[test]
    fn queue_and_history_cleanup_never_deletes_disk_files() {
        use std::collections::HashSet;
        let tmp = tempfile::tempdir().unwrap();
        let media_file = tmp.path().join("song.mp3");
        std::fs::write(&media_file, b"fake-audio-bytes").unwrap();

        let db = Database::open(Some(tmp.path().join("cleanup.db"))).unwrap();
        let mut j1 = TrackJob::new(
            "ses_c1".into(),
            TrackMetadata {
                title: "One".into(),
                ..Default::default()
            },
        );
        j1.is_complete = true;
        j1.stages.verification = crate::models::StageStatus::Done;
        j1.output_path = Some(media_file.to_string_lossy().to_string());

        let mut j2 = TrackJob::new(
            "ses_c1".into(),
            TrackMetadata {
                title: "Two".into(),
                ..Default::default()
            },
        );
        j2.stages.downloading = crate::models::StageStatus::Failed;

        let manifest = SessionManifest {
            session_id: "ses_c1".into(),
            collection: CollectionMetadata {
                name: "Test Col".into(),
                source_provider: "youtube_music".into(),
                ..Default::default()
            },
            jobs: vec![j1.clone(), j2.clone()],
            created_at: utc_now_iso(),
            updated_at: utc_now_iso(),
            status: "completed_with_errors".into(),
            output_dir: tmp.path().to_string_lossy().to_string(),
            audio_format: "mp3".into(),
            bitrate_kbps: 320,
            quality_mode: "best_available".into(),
            media_mode: crate::models::DownloadMode::Audio,
        };
        db.save_session(&manifest).unwrap();

        // Remove j1 record — file on disk MUST remain untouched!
        let removed = db.remove_jobs_bulk(&[j1.job_id.clone()]).unwrap();
        assert_eq!(removed, 1);
        assert!(
            media_file.is_file(),
            "Deleting DB record must NEVER delete media file on disk!"
        );
        let updated_ses = db.get_session("ses_c1").unwrap();
        assert_eq!(updated_ses.jobs.len(), 1);
        assert_eq!(updated_ses.jobs[0].job_id, j2.job_id);

        // Session with an active job must NOT be deleted by history clear
        let mut active = HashSet::new();
        active.insert(j2.job_id.clone());
        assert_eq!(db.clear_all_inactive_sessions(&active).unwrap(), 0);
        assert!(db.get_session("ses_c1").is_some());

        // Once inactive, clear history removes DB record but keeps media file
        active.clear();
        assert_eq!(db.clear_all_inactive_sessions(&active).unwrap(), 1);
        assert!(db.get_session("ses_c1").is_none());
        assert!(
            media_file.is_file(),
            "Clearing history must NEVER delete media file on disk!"
        );
    }

    #[test]
    fn syncs_job_transitions_transactionally_and_ignores_stale_queue_json() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("sync.db"))).unwrap();

        let mut j1 = TrackJob::new(
            "ses_sync".into(),
            TrackMetadata {
                title: "Track A".into(),
                ..Default::default()
            },
        );
        j1.stages.metadata = StageStatus::Done;
        j1.stages.matching = StageStatus::NeedsReview;

        let mut j2 = TrackJob::new(
            "ses_sync".into(),
            TrackMetadata {
                title: "Track B".into(),
                ..Default::default()
            },
        );
        j2.stages.metadata = StageStatus::Done;
        j2.stages.downloading = StageStatus::Running;

        let mut j3 = TrackJob::new(
            "ses_sync".into(),
            TrackMetadata {
                title: "Track C".into(),
                ..Default::default()
            },
        );
        j3.stages.metadata = StageStatus::Done;
        j3.stages.downloading = StageStatus::Ready;
        j3.user_authorized = true;

        let manifest = SessionManifest {
            session_id: "ses_sync".into(),
            collection: CollectionMetadata {
                name: "Sync Album".into(),
                source_provider: "youtube_music".into(),
                ..Default::default()
            },
            jobs: vec![j1.clone(), j2.clone(), j3.clone()],
            created_at: utc_now_iso(),
            updated_at: utc_now_iso(),
            status: "running".into(),
            output_dir: tmp.path().to_string_lossy().to_string(),
            audio_format: "mp3".into(),
            bitrate_kbps: 320,
            quality_mode: "best_available".into(),
            media_mode: crate::models::DownloadMode::Audio,
        };
        db.save_session_with_queue(&manifest).unwrap();

        // Inject a stale `pending` row for an already-completed job into persistent_queue.
        let mut stale_done = j1.clone();
        stale_done.job_id = "job_stale_done".into();
        stale_done.is_complete = true;
        stale_done.stages.verification = StageStatus::Done;
        let mut stale_manifest = db.get_session("ses_sync").unwrap();
        stale_manifest.jobs.push(stale_done.clone());
        db.save_session(&stale_manifest).unwrap();
        db.save_queue_job(&j1, 99, "pending").unwrap(); // wrong stale state
        {
            let conn = db.conn.lock().unwrap();
            let mut fake_pending = stale_done.clone();
            fake_pending.is_complete = false;
            fake_pending.stages.verification = StageStatus::Pending;
            conn.execute(
                "INSERT INTO persistent_queue VALUES (?1,?2,5,'audio','pending',?3,?4)",
                params![
                    stale_done.job_id,
                    "ses_sync",
                    serde_json::to_string(&fake_pending).unwrap(),
                    utc_now_iso()
                ],
            )
            .unwrap();
        }

        // Reconcile orphaned running job & prune stale queue entries.
        let reconciled = db.reconcile_interrupted_jobs().unwrap();
        assert_eq!(reconciled, 1);

        // Track B (orphaned running) -> paused; Track C (ready) stays ready; Track A (needs_review) MUST NOT restart; stale completed MUST NOT restart!
        let incomplete = db.load_incomplete_queue_jobs();
        let ids: Vec<&str> = incomplete.iter().map(|j| j.job_id.as_str()).collect();
        assert!(ids.contains(&j2.job_id.as_str()));
        assert!(ids.contains(&j3.job_id.as_str()));
        assert!(
            !ids.contains(&j1.job_id.as_str()),
            "needs_review job must never auto-restart"
        );
        assert!(
            !ids.contains(&stale_done.job_id.as_str()),
            "completed job with stale queue JSON must never auto-restart"
        );

        let j2_after = db.get_job(&j2.job_id).unwrap();
        assert_eq!(j2_after.overall_status(), "paused");
        let j3_after = db.get_job(&j3.job_id).unwrap();
        assert_eq!(j3_after.overall_status(), "ready");

        // Approve Track A -> transitions to ready and updates track_jobs, persistent_queue, and session manifest atomically.
        j1.stages.matching = StageStatus::Done;
        j1.stages.downloading = StageStatus::Ready;
        j1.user_authorized = true;
        let (updated_ses, settled) = db.sync_job_transition(&j1, None).unwrap();
        assert!(!settled);
        let ses = updated_ses.unwrap();
        assert_eq!(ses.status, "running");
        // Sibling j2's paused state MUST be preserved (never overwritten by stale manifest!).
        assert_eq!(
            ses.jobs
                .iter()
                .find(|x| x.job_id == j2.job_id)
                .unwrap()
                .overall_status(),
            "paused"
        );
        assert_eq!(
            ses.jobs
                .iter()
                .find(|x| x.job_id == j1.job_id)
                .unwrap()
                .overall_status(),
            "ready"
        );

        // Complete all jobs and verify settled notification triggers once & persistent_queue drains.
        for mut j in [j1, j2, j3] {
            j.stages.matching = StageStatus::Done;
            j.stages.downloading = StageStatus::Done;
            j.stages.verification = StageStatus::Done;
            j.is_complete = true;
            let _ = db.sync_job_transition(&j, None).unwrap();
        }
        assert!(db.load_incomplete_queue_jobs().is_empty());
        assert_eq!(db.get_session("ses_sync").unwrap().status, "completed");
    }

    #[test]
    fn large_3000_job_session_stays_fast_and_avoids_manifest_rewrite() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("bench3000.db"))).unwrap();
        let mut jobs = Vec::with_capacity(3000);
        for i in 0..3000usize {
            let mut j = TrackJob::new(
                "ses_large_3k".into(),
                TrackMetadata {
                    title: format!("Song {i}"),
                    primary_artist: format!("Artist {}", i % 50),
                    ..Default::default()
                },
            );
            j.stages.metadata = StageStatus::Done;
            j.stages.downloading = StageStatus::Pending;
            jobs.push(j);
        }
        let manifest = SessionManifest {
            session_id: "ses_large_3k".into(),
            collection: CollectionMetadata {
                name: "Huge Channel Releases".into(),
                source_provider: "youtube_music".into(),
                ..Default::default()
            },
            jobs: jobs.clone(),
            created_at: utc_now_iso(),
            updated_at: utc_now_iso(),
            status: "running".into(),
            output_dir: tmp.path().to_string_lossy().to_string(),
            audio_format: "mp3".into(),
            bitrate_kbps: 320,
            quality_mode: "best_available".into(),
            media_mode: crate::models::DownloadMode::Audio,
        };
        let t0 = std::time::Instant::now();
        db.save_session_with_queue(&manifest).unwrap();
        let insert_ms = t0.elapsed().as_millis();

        // Confirm stored manifest_json is compact (does not duplicate all 3,000 jobs)
        let manifest_len: usize = {
            let conn = db.conn.lock().unwrap();
            conn.query_row(
                "SELECT LENGTH(manifest_json) FROM sessions WHERE session_id = 'ses_large_3k'",
                [],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert!(manifest_len < 4096, "Expected lightweight manifest_json, got {manifest_len} bytes");

        // Update 200 transitions — must stay fast and O(1) per transition!
        let t1 = std::time::Instant::now();
        for j in jobs.iter_mut().take(200) {
            j.stages.downloading = StageStatus::Done;
            j.stages.verification = StageStatus::Done;
            j.is_complete = true;
            let (m_opt, _) = db.sync_job_transition(j, None).unwrap();
            assert!(m_opt.is_none(), "Large session must not return full hydrated manifest per tick");
        }
        let update_ms = t1.elapsed().as_millis();
        let summary = db.get_session_status_summary("ses_large_3k").unwrap();
        assert_eq!(summary.total_jobs, 3000);
        assert_eq!(summary.completed_jobs, 200);
        assert_eq!(summary.status, "running");
        assert_eq!(db.list_recent_jobs_page(50, 0).len(), 50);
        println!(
            "[BENCH] 3000-job insert={insert_ms}ms manifest_bytes={manifest_len} 200-updates={update_ms}ms"
        );
    }
}
