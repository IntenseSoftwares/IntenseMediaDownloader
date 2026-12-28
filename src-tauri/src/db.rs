//! Thread-safe SQLite repository with versioned schema migrations and idempotent SpotifYT import.

use crate::models::{
    utc_now_iso, CollectionMetadata, CookieProfile, DirectDownloadJob, LibraryEntry, LogEvent,
    MatchCandidate, MetadataFreshness, MigrationReport, SessionManifest, TrackJob,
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

#[derive(Debug, Clone)]
pub struct CachedReleaseInfo {
    pub latest_version: Option<String>,
    pub asset_url: Option<String>,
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
        let manifest_json = serde_json::to_string(manifest).map_err(|e| e.to_string())?;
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
        let conn = self.conn.lock().ok()?;
        let json: String = conn
            .query_row(
                "SELECT manifest_json FROM sessions WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        serde_json::from_str(&json).ok()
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
        let Ok(mut stmt) = conn.prepare(
            "SELECT job_json FROM persistent_queue WHERE state IN ('pending', 'paused', 'running') ORDER BY queue_order ASC, updated_at ASC",
        ) else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<TrackJob>(&json).ok())
            .collect()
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
            if let Ok(Some(sid)) = tx
                .query_row(
                    "SELECT session_id FROM track_jobs WHERE job_id = ?1",
                    params![id],
                    |r| r.get::<_, String>(0),
                )
                .optional()
            {
                affected_sessions.insert(sid);
            }
            let _ = tx.execute(
                "DELETE FROM persistent_queue WHERE job_id = ?1",
                params![id],
            );
            removed += tx
                .execute("DELETE FROM track_jobs WHERE job_id = ?1", params![id])
                .unwrap_or(0);
        }

        // Keep each parent session's manifest_json consistent with deleted job rows.
        for sid in affected_sessions {
            if let Ok(Some(json)) = tx
                .query_row(
                    "SELECT manifest_json FROM sessions WHERE session_id = ?1",
                    params![&sid],
                    |r| r.get::<_, String>(0),
                )
                .optional()
            {
                if let Ok(mut manifest) = serde_json::from_str::<SessionManifest>(&json) {
                    manifest
                        .jobs
                        .retain(|j| !id_set.contains(j.job_id.as_str()));
                    if let Ok(updated_json) = serde_json::to_string(&manifest) {
                        let _ = tx.execute(
                            "UPDATE sessions SET manifest_json = ?1, updated_at = ?2 WHERE session_id = ?3",
                            params![updated_json, utc_now_iso(), &sid],
                        );
                    }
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
            let _ = tx.execute(
                "DELETE FROM persistent_queue WHERE session_id = ?1",
                params![sid],
            );
            let _ = tx.execute("DELETE FROM track_jobs WHERE session_id = ?1", params![sid]);
            deleted += tx
                .execute("DELETE FROM sessions WHERE session_id = ?1", params![sid])
                .unwrap_or(0);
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
            conn.prepare("SELECT profile_json FROM cookie_profiles ORDER BY updated_at DESC")
        else {
            return Vec::new();
        };
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).ok();
        let Some(rows) = rows else { return Vec::new() };
        rows.flatten()
            .filter_map(|json| serde_json::from_str::<CookieProfile>(&json).ok())
            .collect()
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
            "SELECT latest_version, asset_url, checksum_url, release_url, etag, last_modified, checked_at
             FROM dependency_cache WHERE dep_id = ?1 AND channel = ?2",
            params![dep_id, channel],
            |r| {
                Ok(CachedReleaseInfo {
                    latest_version: r.get(0)?,
                    asset_url: r.get(1)?,
                    checksum_url: r.get(2)?,
                    release_url: r.get(3)?,
                    etag: r.get(4)?,
                    last_modified: r.get(5)?,
                    checked_at: r.get(6)?,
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
                "INSERT INTO dependency_cache (dep_id, channel, latest_version, asset_url, checksum_url, release_url, etag, last_modified, checked_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                 ON CONFLICT(dep_id) DO UPDATE SET
                     channel=excluded.channel,
                     latest_version=excluded.latest_version,
                     asset_url=excluded.asset_url,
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
        let _ = conn.execute(
            "DELETE FROM activity_logs WHERE id NOT IN (SELECT id FROM activity_logs ORDER BY id DESC LIMIT 5000)",
            [],
        );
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
            "approved_sources": count("approved_sources"),
            "library_entries": count("library_entries"),
            "cookie_profiles": count("cookie_profiles"),
            "activity_logs": count("activity_logs"),
        })
    }
}

fn upsert_job_tx(tx: &rusqlite::Transaction<'_>, job: &TrackJob) -> Result<(), String> {
    upsert_job_conn(tx, job)
}

fn upsert_job_conn(conn: &Connection, job: &TrackJob) -> Result<(), String> {
    let json = serde_json::to_string(job).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO track_jobs (job_id, session_id, track_identity, title, artist, overall_status, output_path, error_message, retries_used, is_complete, updated_at, job_json)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
         ON CONFLICT(job_id) DO UPDATE SET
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
    Utc::now() - dt.with_timezone(&Utc) > Duration::hours(ttl_hours as i64)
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
}
