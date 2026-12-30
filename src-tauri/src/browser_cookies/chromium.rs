//! Read-only Chromium cookie reader (`Chrome`, `Edge`, `Brave`).
//!
//! Security boundaries:
//! - Opens only a temporary read-only snapshot of the selected profile's `Cookies` SQLite DB;
//!   never modifies browser files and zero-overwrites the temporary copy on drop.
//! - Queries only domains belonging to the user-selected social platforms.
//! - Strictly refuses to decrypt or bypass Chrome 127+ Application-Bound Encryption (`v20`) and
//!   never reads `os_crypt.app_bound_encrypted_key`, `Login Data`, `History`, or `Bookmarks`.
//! - Legacy `v10` cookies protected solely by the current Windows user's DPAPI key
//!   (`os_crypt.encrypted_key`) are decrypted using documented Windows APIs (`CryptUnprotectData`
//!   and CNG `BCryptDecrypt` AES-256-GCM).

use crate::browser_cookies::cookie_filter::{
    build_sql_domain_clause, convert_chromium_expiry_to_unix, normalize_and_filter_records,
    FilteredCookies,
};
use crate::browser_cookies::{
    BrowserCookieRecord, BrowserImportError, BrowserImportErrorCode, BrowserKind, SocialScope,
};
use rusqlite::{params_from_iter, Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// RAII temporary directory that overwrites copied database files before deleting them.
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
    // Windows ERROR_SHARING_VIOLATION = 32, ERROR_LOCK_VIOLATION = 33
    matches!(err.raw_os_error(), Some(32) | Some(33))
        || err.kind() == std::io::ErrorKind::WouldBlock
}

fn copy_db_snapshot(src_db: &Path, browser: BrowserKind) -> Result<SnapshotGuard, BrowserImportError> {
    let dir = tempfile::Builder::new()
        .prefix("imd_ck_snap_")
        .tempdir()
        .map_err(|e| BrowserImportError {
            code: BrowserImportErrorCode::IoError,
            message: format!("Failed to create temporary snapshot directory: {e}"),
            suggest_manual_export: true,
            reference_url: None,
        })?;
    let dst_db = dir.path().join("Cookies");
    std::fs::copy(src_db, &dst_db).map_err(|e| {
        if is_sharing_or_lock_error(&e) {
            BrowserImportError {
                code: BrowserImportErrorCode::DatabaseLocked,
                message: format!(
                    "The {} cookie database is locked. Close every {} window completely (including background processes) and click Check Again.",
                    browser.display_name(),
                    browser.display_name()
                ),
                suggest_manual_export: true,
                reference_url: None,
            }
        } else if e.kind() == std::io::ErrorKind::PermissionDenied {
            BrowserImportError {
                code: BrowserImportErrorCode::PermissionDenied,
                message: format!(
                    "Permission denied while reading the {} cookie database. Try Method 1 (Export Netscape cookies.txt).",
                    browser.display_name()
                ),
                suggest_manual_export: true,
                reference_url: None,
            }
        } else {
            BrowserImportError {
                code: BrowserImportErrorCode::IoError,
                message: format!(
                    "Could not snapshot the {} cookie database: {e}",
                    browser.display_name()
                ),
                suggest_manual_export: true,
                reference_url: None,
            }
        }
    })?;

    let mut sidecars = Vec::new();
    for suffix in ["-wal", "-shm", "-journal"] {
        let src_side = PathBuf::from(format!("{}{suffix}", src_db.to_string_lossy()));
        if src_side.is_file() {
            let dst_side = dir.path().join(format!("Cookies{suffix}"));
            if std::fs::copy(&src_side, &dst_side).is_ok() {
                sidecars.push(dst_side);
            }
        }
    }

    Ok(SnapshotGuard {
        _dir: dir,
        db_path: dst_db,
        sidecars,
    })
}

/// Reads and filters social-platform cookies from a Chromium `Cookies` database.
pub fn read_chromium_social_cookies(
    cookie_db_path: &Path,
    user_data_dir: Option<&Path>,
    browser: BrowserKind,
    scopes: &[SocialScope],
    now_unix: i64,
) -> Result<FilteredCookies, BrowserImportError> {
    let snapshot = copy_db_snapshot(cookie_db_path, browser)?;
    let conn = Connection::open_with_flags(&snapshot.db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| BrowserImportError {
            code: BrowserImportErrorCode::IoError,
            message: format!(
                "Failed to open {} cookie snapshot (database may be locked or corrupt): {e}",
                browser.display_name()
            ),
            suggest_manual_export: true,
            reference_url: None,
        })?;

    // Check Chromium cookie DB schema version (v24+ prepends SHA-256(host_key) to plaintext).
    let db_version: i64 = conn
        .query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| {
            let s: String = r.get(0)?;
            Ok(s.parse::<i64>().unwrap_or(0))
        })
        .unwrap_or(0);

    let (where_clause, sql_params) = build_sql_domain_clause("host_key", scopes);
    let sql = format!(
        "SELECT host_key, path, is_secure, is_httponly, expires_utc, name, value, encrypted_value
         FROM cookies
         WHERE {where_clause}"
    );

    let mut stmt = conn.prepare(&sql).map_err(|e| BrowserImportError {
        code: BrowserImportErrorCode::IoError,
        message: format!(
            "Unsupported {} cookie database schema: {e}",
            browser.display_name()
        ),
        suggest_manual_export: true,
        reference_url: None,
    })?;

    let raw_rows: Vec<(String, String, i64, i64, i64, String, String, Vec<u8>)> = stmt
        .query_map(params_from_iter(sql_params.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2).unwrap_or(0),
                row.get::<_, i64>(3).unwrap_or(0),
                row.get::<_, i64>(4).unwrap_or(0),
                row.get::<_, String>(5)?,
                row.get::<_, String>(6).unwrap_or_default(),
                row.get::<_, Vec<u8>>(7).unwrap_or_default(),
            ))
        })
        .map_err(|e| BrowserImportError {
            code: BrowserImportErrorCode::IoError,
            message: format!("Failed querying {} cookies: {e}", browser.display_name()),
            suggest_manual_export: true,
            reference_url: None,
        })?
        .filter_map(|r| r.ok())
        .collect();

    if raw_rows.is_empty() {
        return Ok(FilteredCookies::default());
    }

    // Refuse Chrome 127+ Application-Bound Encryption (`v20`) before attempting any decryption.
    let mut saw_v10 = false;
    for (_, _, _, _, _, _, _, enc) in &raw_rows {
        if enc.starts_with(b"v20") {
            return Err(BrowserImportError::unsupported_encryption(
                browser,
                "Chrome 127+ Application-Bound Encryption (v20)",
            ));
        }
        if enc.starts_with(b"v10") {
            saw_v10 = true;
        }
    }

    let mut legacy_key: Option<Vec<u8>> = None;
    if saw_v10 {
        let Some(udd) = user_data_dir else {
            return Err(BrowserImportError::unsupported_encryption(
                browser,
                "missing browser encryption metadata",
            ));
        };
        legacy_key = Some(load_legacy_dpapi_key(udd, browser)?);
    }

    let mut records = Vec::with_capacity(raw_rows.len());
    for (host_key, path, is_secure, is_httponly, expires_utc, name, plain_val, enc) in raw_rows {
        let value = if !enc.is_empty() {
            decrypt_legacy_chromium_value(&enc, &host_key, db_version, legacy_key.as_deref(), browser)?
        } else {
            plain_val
        };
        records.push(BrowserCookieRecord {
            include_subdomains: host_key.starts_with('.'),
            domain: host_key,
            path,
            secure: is_secure != 0,
            http_only: is_httponly != 0,
            expiry: convert_chromium_expiry_to_unix(expires_utc),
            name,
            value,
        });
    }

    // Zero decrypted key material before leaving scope.
    if let Some(ref mut k) = legacy_key {
        for b in k.iter_mut() {
            *b = 0;
        }
    }

    Ok(normalize_and_filter_records(records, scopes, now_unix))
}

fn strip_v24_host_hash_if_present(mut plain: Vec<u8>, host_key: &str, db_version: i64) -> Result<String, String> {
    if db_version >= 24 && plain.len() >= 32 {
        let mut hasher = Sha256::new();
        hasher.update(host_key.as_bytes());
        let expected = hasher.finalize();
        if plain[..32] == expected[..] {
            plain.drain(..32);
        }
    }
    let res = String::from_utf8(plain).map_err(|_| "Decrypted cookie payload was not valid UTF-8.".to_string());
    res
}

#[cfg(target_os = "windows")]
fn load_legacy_dpapi_key(user_data_dir: &Path, browser: BrowserKind) -> Result<Vec<u8>, BrowserImportError> {
    use base64::Engine;
    let local_state_path = user_data_dir.join("Local State");
    let raw = std::fs::read_to_string(&local_state_path).map_err(|_| {
        BrowserImportError::unsupported_encryption(browser, "Local State metadata is unreadable")
    })?;
    let json: serde_json::Value = serde_json::from_str(&raw).map_err(|_| {
        BrowserImportError::unsupported_encryption(browser, "Local State metadata is invalid")
    })?;
    // ONLY read legacy `os_crypt.encrypted_key`. NEVER read `app_bound_encrypted_key`.
    let b64 = json
        .get("os_crypt")
        .and_then(|o| o.get("encrypted_key"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            BrowserImportError::unsupported_encryption(
                browser,
                "legacy DPAPI key is unavailable (profile may use Application-Bound Encryption)",
            )
        })?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|_| {
            BrowserImportError::unsupported_encryption(browser, "invalid encryption key format")
        })?;
    let Some(dpapi_blob) = decoded.strip_prefix(b"DPAPI") else {
        return Err(BrowserImportError::unsupported_encryption(
            browser,
            "non-DPAPI key wrapper",
        ));
    };
    dpapi_unprotect(dpapi_blob).map_err(|_| {
        BrowserImportError::unsupported_encryption(
            browser,
            "Windows DPAPI could not unwrap the legacy encryption key for this user",
        )
    })
}

#[cfg(not(target_os = "windows"))]
fn load_legacy_dpapi_key(_user_data_dir: &Path, browser: BrowserKind) -> Result<Vec<u8>, BrowserImportError> {
    Err(BrowserImportError::unsupported_encryption(
        browser,
        "direct OS-protected Chromium decryption is currently only implemented on Windows",
    ))
}

#[cfg(target_os = "windows")]
fn decrypt_legacy_chromium_value(
    enc: &[u8],
    host_key: &str,
    db_version: i64,
    legacy_key: Option<&[u8]>,
    browser: BrowserKind,
) -> Result<String, BrowserImportError> {
    if enc.starts_with(b"v20") {
        return Err(BrowserImportError::unsupported_encryption(
            browser,
            "Chrome 127+ Application-Bound Encryption (v20)",
        ));
    }
    if let Some(payload) = enc.strip_prefix(b"v10") {
        let key = legacy_key.ok_or_else(|| {
            BrowserImportError::unsupported_encryption(browser, "missing legacy decryption key")
        })?;
        // Chromium v10 AES-256-GCM layout: "v10" || 12-byte nonce || ciphertext || 16-byte tag
        if payload.len() < 12 + 16 {
            return Err(BrowserImportError::unsupported_encryption(
                browser,
                "malformed v10 encrypted cookie",
            ));
        }
        let nonce = &payload[..12];
        let ct_and_tag = &payload[12..];
        let split = ct_and_tag.len() - 16;
        let ciphertext = &ct_and_tag[..split];
        let tag = &ct_and_tag[split..];
        let plain = bcrypt_aes_gcm_decrypt(key, nonce, ciphertext, tag).map_err(|_| {
            BrowserImportError::unsupported_encryption(
                browser,
                "cookie decryption failed (profile may use newer encryption)",
            )
        })?;
        return strip_v24_host_hash_if_present(plain, host_key, db_version).map_err(|_| {
            BrowserImportError::unsupported_encryption(browser, "decrypted cookie encoding mismatch")
        });
    }
    if let Some(dpapi_blob) = enc.strip_prefix(b"DPAPI") {
        let plain = dpapi_unprotect(dpapi_blob).map_err(|_| {
            BrowserImportError::unsupported_encryption(browser, "legacy DPAPI decryption failed")
        })?;
        return strip_v24_host_hash_if_present(plain, host_key, db_version).map_err(|_| {
            BrowserImportError::unsupported_encryption(browser, "decrypted cookie encoding mismatch")
        });
    }
    // Check raw legacy DPAPI blobs without prefix vs unknown schemes (v11, v21, etc.)
    if enc.len() >= 3 && enc[0] == b'v' && enc[1].is_ascii_digit() && enc[2].is_ascii_digit() {
        let scheme = String::from_utf8_lossy(&enc[..3]);
        return Err(BrowserImportError::unsupported_encryption(
            browser,
            &format!("unsupported encryption scheme ({scheme})"),
        ));
    }
    dpapi_unprotect(enc)
        .map_err(|_| {
            BrowserImportError::unsupported_encryption(browser, "unsupported cookie encryption")
        })
        .and_then(|plain| {
            strip_v24_host_hash_if_present(plain, host_key, db_version).map_err(|_| {
                BrowserImportError::unsupported_encryption(
                    browser,
                    "decrypted cookie encoding mismatch",
                )
            })
        })
}

#[cfg(not(target_os = "windows"))]
fn decrypt_legacy_chromium_value(
    enc: &[u8],
    _host_key: &str,
    _db_version: i64,
    _legacy_key: Option<&[u8]>,
    browser: BrowserKind,
) -> Result<String, BrowserImportError> {
    if enc.starts_with(b"v20") {
        return Err(BrowserImportError::unsupported_encryption(
            browser,
            "Chrome 127+ Application-Bound Encryption (v20)",
        ));
    }
    Err(BrowserImportError::unsupported_encryption(
        browser,
        "direct OS-protected Chromium decryption is currently only implemented on Windows",
    ))
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(blob: &[u8]) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let mut input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(blob.len()).map_err(|_| "Blob too large".to_string())?,
        pbData: blob.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &mut input,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 || output.pbData.is_null() {
        return Err("DPAPI unprotect failed".to_string());
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let plain = slice.to_vec();
    unsafe {
        LocalFree(output.pbData as *mut core::ffi::c_void);
    }
    Ok(plain)
}

#[cfg(target_os = "windows")]
fn bcrypt_aes_gcm_decrypt(
    key: &[u8],
    nonce: &[u8],
    ciphertext: &[u8],
    tag: &[u8],
) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptCloseAlgorithmProvider, BCryptDecrypt, BCryptDestroyKey, BCryptGenerateSymmetricKey,
        BCryptOpenAlgorithmProvider, BCryptSetProperty, BCRYPT_ALG_HANDLE,
        BCRYPT_AES_ALGORITHM, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO,
        BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_CHAINING_MODE,
        BCRYPT_CHAIN_MODE_GCM, BCRYPT_KEY_HANDLE,
    };

    struct AlgGuard(BCRYPT_ALG_HANDLE);
    impl Drop for AlgGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    BCryptCloseAlgorithmProvider(self.0, 0);
                }
            }
        }
    }
    struct KeyGuard(BCRYPT_KEY_HANDLE);
    impl Drop for KeyGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    BCryptDestroyKey(self.0);
                }
            }
        }
    }

    let mut alg: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
    let st = unsafe {
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, std::ptr::null(), 0)
    };
    if st != 0 || alg.is_null() {
        return Err("BCryptOpenAlgorithmProvider failed".to_string());
    }
    let _alg_guard = AlgGuard(alg);

    let mode_bytes = unsafe {
        let mut len = 0usize;
        while *BCRYPT_CHAIN_MODE_GCM.add(len) != 0 {
            len += 1;
        }
        std::slice::from_raw_parts(BCRYPT_CHAIN_MODE_GCM as *const u8, (len + 1) * 2)
    };
    let st = unsafe {
        BCryptSetProperty(
            alg,
            BCRYPT_CHAINING_MODE,
            mode_bytes.as_ptr(),
            mode_bytes.len() as u32,
            0,
        )
    };
    if st != 0 {
        return Err("BCryptSetProperty(GCM) failed".to_string());
    }

    let mut hkey: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
    let st = unsafe {
        BCryptGenerateSymmetricKey(
            alg,
            &mut hkey,
            std::ptr::null_mut(),
            0,
            key.as_ptr(),
            key.len() as u32,
            0,
        )
    };
    if st != 0 || hkey.is_null() {
        return Err("BCryptGenerateSymmetricKey failed".to_string());
    }
    let _key_guard = KeyGuard(hkey);

    let mut nonce_buf = nonce.to_vec();
    let mut tag_buf = tag.to_vec();
    let mut auth_info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
        cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
        dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
        pbNonce: nonce_buf.as_mut_ptr(),
        cbNonce: nonce_buf.len() as u32,
        pbAuthData: std::ptr::null_mut(),
        cbAuthData: 0,
        pbTag: tag_buf.as_mut_ptr(),
        cbTag: tag_buf.len() as u32,
        pbMacContext: std::ptr::null_mut(),
        cbMacContext: 0,
        cbAAD: 0,
        cbData: 0,
        dwFlags: 0,
    };

    let mut plain = vec![0u8; ciphertext.len()];
    let mut result_len: u32 = 0;
    let st = unsafe {
        BCryptDecrypt(
            hkey,
            ciphertext.as_ptr(),
            ciphertext.len() as u32,
            (&mut auth_info as *mut BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(),
            std::ptr::null_mut(),
            0,
            plain.as_mut_ptr(),
            plain.len() as u32,
            &mut result_len,
            0,
        )
    };
    if st != 0 {
        return Err("BCryptDecrypt failed".to_string());
    }
    plain.truncate(result_len as usize);
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_chromium_db(path: &Path, rows: &[(&str, &str, i64, &str, &[u8])]) {
        let conn = Connection::open(path).unwrap();
        conn.execute(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO meta VALUES ('version', '24')", [])
            .unwrap();
        conn.execute(
            "CREATE TABLE cookies (
                host_key TEXT NOT NULL,
                path TEXT NOT NULL,
                is_secure INTEGER NOT NULL,
                is_httponly INTEGER NOT NULL,
                expires_utc INTEGER NOT NULL,
                name TEXT NOT NULL,
                value TEXT NOT NULL,
                encrypted_value BLOB NOT NULL
            )",
            [],
        )
        .unwrap();
        for (host, name, exp, val, enc) in rows {
            conn.execute(
                "INSERT INTO cookies VALUES (?1, '/', 1, 1, ?2, ?3, ?4, ?5)",
                rusqlite::params![host, exp, name, val, enc],
            )
            .unwrap();
        }
    }

    #[test]
    fn refuses_v20_app_bound_encryption_and_suggests_manual_export() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("Cookies");
        let future = (1_900_000_000i64 + 11_644_473_600i64) * 1_000_000;
        create_test_chromium_db(
            &db,
            &[(".instagram.com", "sessionid", future, "", b"v20\x01\x02\x03\x04")],
        );
        let err = read_chromium_social_cookies(
            &db,
            Some(tmp.path()),
            BrowserKind::Chrome,
            &[SocialScope::Instagram],
            1_800_000_000,
        )
        .unwrap_err();
        assert_eq!(err.code, BrowserImportErrorCode::UnsupportedBrowserEncryption);
        assert!(err.suggest_manual_export);
        assert!(err.reference_url.unwrap().contains("security.googleblog.com"));
        assert!(!err.message.contains("sessionid="));
    }

    #[test]
    fn ignores_v20_cookies_from_unrelated_sites_when_reading_social_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("Cookies");
        let future = (1_900_000_000i64 + 11_644_473_600i64) * 1_000_000;
        create_test_chromium_db(
            &db,
            &[
                (".google.com", "SID", future, "", b"v20secretgoogle"),
                (".spotify.com", "sp_dc", future, "", b"v20secretspotify"),
                (".instagram.com", "csrftoken", future, "plain_test_val", b""),
            ],
        );
        let filtered = read_chromium_social_cookies(
            &db,
            Some(tmp.path()),
            BrowserKind::Edge,
            &[SocialScope::Instagram],
            1_800_000_000,
        )
        .unwrap();
        assert_eq!(filtered.records.len(), 1);
        assert_eq!(filtered.records[0].name, "csrftoken");
        assert_eq!(filtered.domains, vec!["instagram.com".to_string()]);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn strips_v24_host_key_sha256_prefix() {
        let host = ".instagram.com";
        let mut plain = Sha256::digest(host.as_bytes()).to_vec();
        plain.extend_from_slice(b"abc_session_value");
        let out = strip_v24_host_hash_if_present(plain, host, 24).unwrap();
        assert_eq!(out, "abc_session_value");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn bcrypt_aes_256_gcm_roundtrip_matches_v10_layout() {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptCloseAlgorithmProvider, BCryptDestroyKey, BCryptEncrypt,
            BCryptGenerateSymmetricKey, BCryptOpenAlgorithmProvider, BCryptSetProperty,
            BCRYPT_AES_ALGORITHM, BCRYPT_ALG_HANDLE, BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO,
            BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION, BCRYPT_CHAINING_MODE,
            BCRYPT_CHAIN_MODE_GCM, BCRYPT_KEY_HANDLE,
        };
        let key = [0x42u8; 32];
        let nonce = [0x13u8; 12];
        let host = ".instagram.com";
        let mut plaintext = Sha256::digest(host.as_bytes()).to_vec();
        plaintext.extend_from_slice(b"synthetic_v10_cookie");

        let mut alg: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
        assert_eq!(
            unsafe { BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_AES_ALGORITHM, std::ptr::null(), 0) },
            0
        );
        let mode_bytes = unsafe {
            let mut len = 0usize;
            while *BCRYPT_CHAIN_MODE_GCM.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(BCRYPT_CHAIN_MODE_GCM as *const u8, (len + 1) * 2)
        };
        assert_eq!(
            unsafe { BCryptSetProperty(alg, BCRYPT_CHAINING_MODE, mode_bytes.as_ptr(), mode_bytes.len() as u32, 0) },
            0
        );
        let mut hkey: BCRYPT_KEY_HANDLE = std::ptr::null_mut();
        assert_eq!(
            unsafe { BCryptGenerateSymmetricKey(alg, &mut hkey, std::ptr::null_mut(), 0, key.as_ptr(), key.len() as u32, 0) },
            0
        );
        let mut nonce_buf = nonce.to_vec();
        let mut tag = vec![0u8; 16];
        let mut ct = vec![0u8; plaintext.len()];
        let mut ct_len = 0u32;
        let mut info = BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO {
            cbSize: std::mem::size_of::<BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO>() as u32,
            dwInfoVersion: BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO_VERSION,
            pbNonce: nonce_buf.as_mut_ptr(),
            cbNonce: nonce_buf.len() as u32,
            pbAuthData: std::ptr::null_mut(),
            cbAuthData: 0,
            pbTag: tag.as_mut_ptr(),
            cbTag: tag.len() as u32,
            pbMacContext: std::ptr::null_mut(),
            cbMacContext: 0,
            cbAAD: 0,
            cbData: 0,
            dwFlags: 0,
        };
        assert_eq!(
            unsafe {
                BCryptEncrypt(
                    hkey,
                    plaintext.as_ptr(),
                    plaintext.len() as u32,
                    (&mut info as *mut BCRYPT_AUTHENTICATED_CIPHER_MODE_INFO).cast(),
                    std::ptr::null_mut(),
                    0,
                    ct.as_mut_ptr(),
                    ct.len() as u32,
                    &mut ct_len,
                    0,
                )
            },
            0
        );
        ct.truncate(ct_len as usize);
        unsafe {
            BCryptDestroyKey(hkey);
            BCryptCloseAlgorithmProvider(alg, 0);
        }

        let mut v10_blob = b"v10".to_vec();
        v10_blob.extend_from_slice(&nonce);
        v10_blob.extend_from_slice(&ct);
        v10_blob.extend_from_slice(&tag);

        let dec = decrypt_legacy_chromium_value(&v10_blob, host, 24, Some(&key), BrowserKind::Chrome).unwrap();
        assert_eq!(dec, "synthetic_v10_cookie");
    }
}
