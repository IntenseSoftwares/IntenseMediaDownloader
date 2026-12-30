//! Read-only Firefox `cookies.sqlite` reader.
//!
//! Security boundaries:
//! - Copies only `cookies.sqlite` (and matching WAL/SHM files if present) into a temporary
//!   directory that is zero-overwritten and deleted on drop.
//! - Queries only domains belonging to the user-selected social platforms.
//! - Never reads `key4.db`, `logins.json`, `places.sqlite`, `formhistory.sqlite`, or any
//!   other Firefox profile file.

use crate::browser_cookies::cookie_filter::{
    build_sql_domain_clause, convert_firefox_expiry_to_unix, normalize_and_filter_records,
    FilteredCookies,
};
use crate::browser_cookies::{
    BrowserCookieRecord, BrowserImportError, BrowserImportErrorCode, BrowserKind, SocialScope,
};
use rusqlite::{params_from_iter, Connection, OpenFlags};
use std::path::{Path, PathBuf};

struct SnapshotGuard {
    _dir: tempfile::TempDir,
    db_path: PathBuf,
    sidecars: Vec<PathBuf>,
}

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        zero_file(&self.db_path);
        for p in &self.sidecars {
            zero_file(p);
        }
    }
}

fn zero_file(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path) {
        let len = meta.len();
        if len > 0 && len <= 64 * 1024 * 1024 {
            let chunk = vec![0u8; 64 * 1024];
            if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open(path) {
                use std::io::Write;
                let mut rem = len;
                while rem > 0 {
                    let n = (rem.min(chunk.len() as u64)) as usize;
                    if f.write_all(&chunk[..n]).is_err() {
                        break;
                    }
                    rem -= n as u64;
                }
            }
        }
    }
}

fn is_sharing_or_lock_error(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(32) | Some(33))
        || err.kind() == std::io::ErrorKind::WouldBlock
}

pub fn read_firefox_social_cookies(
    cookies_sqlite: &Path,
    scopes: &[SocialScope],
    now_unix: i64,
) -> Result<FilteredCookies, BrowserImportError> {
    let dir = tempfile::Builder::new()
        .prefix("imd_ff_snap_")
        .tempdir()
        .map_err(|e| BrowserImportError {
            code: BrowserImportErrorCode::IoError,
            message: format!("Failed to create temporary Firefox snapshot directory: {e}"),
            suggest_manual_export: true,
            reference_url: None,
        })?;
    let dst_db = dir.path().join("cookies.sqlite");
    std::fs::copy(cookies_sqlite, &dst_db).map_err(|e| {
        if is_sharing_or_lock_error(&e) {
            BrowserImportError {
                code: BrowserImportErrorCode::DatabaseLocked,
                message: "Firefox cookies.sqlite is locked. Close every Firefox window completely and click Check Again.".to_string(),
                suggest_manual_export: true,
                reference_url: None,
            }
        } else if e.kind() == std::io::ErrorKind::PermissionDenied {
            BrowserImportError {
                code: BrowserImportErrorCode::PermissionDenied,
                message: "Permission denied reading Firefox cookies.sqlite. Use Method 1 (Export Netscape cookies.txt).".to_string(),
                suggest_manual_export: true,
                reference_url: None,
            }
        } else {
            BrowserImportError {
                code: BrowserImportErrorCode::IoError,
                message: format!("Failed to copy Firefox cookies.sqlite snapshot: {e}"),
                suggest_manual_export: true,
                reference_url: None,
            }
        }
    })?;

    let mut sidecars = Vec::new();
    for suffix in ["-wal", "-shm"] {
        let src_side = PathBuf::from(format!("{}{suffix}", cookies_sqlite.to_string_lossy()));
        if src_side.is_file() {
            let dst_side = dir.path().join(format!("cookies.sqlite{suffix}"));
            if std::fs::copy(&src_side, &dst_side).is_ok() {
                sidecars.push(dst_side);
            }
        }
    }

    let snapshot = SnapshotGuard {
        _dir: dir,
        db_path: dst_db,
        sidecars,
    };

    let conn = Connection::open_with_flags(&snapshot.db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| BrowserImportError {
            code: BrowserImportErrorCode::IoError,
            message: format!("Failed opening Firefox cookies.sqlite snapshot: {e}"),
            suggest_manual_export: true,
            reference_url: None,
        })?;

    let (where_clause, sql_params) = build_sql_domain_clause("host", scopes);
    let sql = format!(
        "SELECT host, path, isSecure, isHttpOnly, expiry, name, value
         FROM moz_cookies
         WHERE {where_clause}"
    );
    let mut stmt = conn.prepare(&sql).map_err(|e| BrowserImportError {
        code: BrowserImportErrorCode::IoError,
        message: format!("Unsupported Firefox cookies.sqlite schema: {e}"),
        suggest_manual_export: true,
        reference_url: Some(
            "https://support.mozilla.org/en-US/kb/profiles-where-firefox-stores-user-data"
                .to_string(),
        ),
    })?;

    let records: Vec<BrowserCookieRecord> = stmt
        .query_map(params_from_iter(sql_params.iter()), |row| {
            let host: String = row.get(0)?;
            let path: String = row.get(1).unwrap_or_else(|_| "/".to_string());
            let is_secure: i64 = row.get(2).unwrap_or(0);
            let is_http_only: i64 = row.get(3).unwrap_or(0);
            let expiry: i64 = row.get(4).unwrap_or(0);
            let name: String = row.get(5)?;
            let value: String = row.get(6).unwrap_or_default();
            Ok(BrowserCookieRecord {
                include_subdomains: host.starts_with('.'),
                domain: host,
                path,
                secure: is_secure != 0,
                http_only: is_http_only != 0,
                expiry: convert_firefox_expiry_to_unix(expiry),
                name,
                value,
            })
        })
        .map_err(|e| BrowserImportError {
            code: BrowserImportErrorCode::IoError,
            message: format!(
                "Failed reading selected domains from {}: {e}",
                BrowserKind::Firefox.display_name()
            ),
            suggest_manual_export: true,
            reference_url: None,
        })?
        .filter_map(|r| r.ok())
        .collect();

    Ok(normalize_and_filter_records(records, scopes, now_unix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_selected_social_domains_from_firefox_cookies_sqlite() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("cookies.sqlite");
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "CREATE TABLE moz_cookies (
                host TEXT,
                path TEXT,
                isSecure INTEGER,
                isHttpOnly INTEGER,
                expiry INTEGER,
                name TEXT,
                value TEXT
            )",
            [],
        )
        .unwrap();
        let future = 1_900_000_000i64;
        let past = 1_500_000_000i64;
        conn.execute(
            "INSERT INTO moz_cookies VALUES ('.instagram.com', '/', 1, 1, ?1, 'sessionid', 'ff_ig_val')",
            [future],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moz_cookies VALUES ('www.instagram.com', '/', 1, 0, 0, 'csrftoken', 'ff_csrf')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moz_cookies VALUES ('.instagram.com', '/', 1, 0, ?1, 'old', 'expired')",
            [past],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moz_cookies VALUES ('.spotify.com', '/', 1, 1, ?1, 'sp_dc', 'no')",
            [future],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moz_cookies VALUES ('.youtube.com', '/', 1, 1, ?1, 'SAPISID', 'no')",
            [future],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO moz_cookies VALUES ('.facebook.com', '/', 1, 1, ?1, 'c_user', 'fb_only')",
            [future],
        )
        .unwrap();
        drop(conn);

        let res = read_firefox_social_cookies(&db, &[SocialScope::Instagram], 1_800_000_000).unwrap();
        assert_eq!(res.records.len(), 2);
        assert_eq!(res.discarded_expired, 1);
        assert_eq!(res.domains, vec!["instagram.com".to_string(), "www.instagram.com".to_string()]);
        assert!(res.records.iter().any(|r| r.name == "sessionid" && r.http_only && r.include_subdomains));
        assert!(res.records.iter().any(|r| r.name == "csrftoken" && !r.http_only && !r.include_subdomains && r.expiry == 0));
    }
}
