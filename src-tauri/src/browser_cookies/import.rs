//! Consent-gated orchestration for importing social-site cookies from a local browser profile
//! directly into IMD's existing encrypted `CookieManager`.

use crate::browser_cookies::chromium::read_chromium_social_cookies;
use crate::browser_cookies::discovery::is_browser_running;
use crate::browser_cookies::firefox::read_firefox_social_cookies;
use crate::browser_cookies::profiles::{discover_all_profiles, find_profile};
use crate::browser_cookies::{
    BrowserImportError, BrowserImportErrorCode, BrowserImportResult, BrowserKind,
    BrowserProfileInfo, BrowserRunningStatus, SocialScope,
};
use crate::cookies::CookieManager;

pub fn list_detected_profiles() -> Vec<BrowserProfileInfo> {
    discover_all_profiles().into_iter().map(|p| p.info).collect()
}

pub fn check_browser_running_status(browser: BrowserKind) -> BrowserRunningStatus {
    let running = is_browser_running(browser);
    let message = if running {
        format!(
            "{} is currently running. Close every {} window completely (including background tray processes that can keep the cookie database locked), then click Check Again.",
            browser.display_name(),
            browser.display_name()
        )
    } else {
        format!(
            "{} appears closed and ready for a read-only snapshot.",
            browser.display_name()
        )
    };
    BrowserRunningStatus {
        browser,
        browser_label: browser.display_name().to_string(),
        running,
        message,
    }
}

/// Imports strictly selected social-platform cookies from the explicitly chosen local browser
/// profile into the existing `CookieManager` (encrypted with Windows DPAPI at rest).
pub fn import_social_from_browser(
    cookies: &CookieManager,
    browser: BrowserKind,
    profile_id: &str,
    scopes: &[SocialScope],
    consent_granted: bool,
    label: &str,
) -> BrowserImportResult {
    if !consent_granted {
        return BrowserImportResult {
            ok: false,
            profile: None,
            discarded_expired: 0,
            discarded_unselected: 0,
            error: Some(BrowserImportError {
                code: BrowserImportErrorCode::ConsentRequired,
                message: "Explicit authorization is required before reading any browser profile."
                    .to_string(),
                suggest_manual_export: false,
                reference_url: None,
            }),
        };
    }
    if scopes.is_empty() {
        return BrowserImportResult {
            ok: false,
            profile: None,
            discarded_expired: 0,
            discarded_unselected: 0,
            error: Some(BrowserImportError {
                code: BrowserImportErrorCode::InvalidInput,
                message: "Select at least one social platform (Instagram, Facebook, or Threads)."
                    .to_string(),
                suggest_manual_export: false,
                reference_url: None,
            }),
        };
    }
    let Some(profile) = find_profile(browser, profile_id.trim()) else {
        return BrowserImportResult {
            ok: false,
            profile: None,
            discarded_expired: 0,
            discarded_unselected: 0,
            error: Some(BrowserImportError {
                code: BrowserImportErrorCode::ProfileNotFound,
                message: format!(
                    "The selected {} profile could not be found in standard browser locations.",
                    browser.display_name()
                ),
                suggest_manual_export: true,
                reference_url: None,
            }),
        };
    };
    if is_browser_running(browser) {
        return BrowserImportResult {
            ok: false,
            profile: None,
            discarded_expired: 0,
            discarded_unselected: 0,
            error: Some(BrowserImportError::browser_running(browser)),
        };
    }

    let now_unix = chrono::Utc::now().timestamp();
    let extracted = if browser.is_chromium() {
        read_chromium_social_cookies(
            &profile.cookie_db_path,
            profile.user_data_dir.as_deref(),
            browser,
            scopes,
            now_unix,
        )
    } else {
        read_firefox_social_cookies(&profile.cookie_db_path, scopes, now_unix)
    };

    let filtered = match extracted {
        Ok(f) => f,
        Err(err) => {
            return BrowserImportResult {
                ok: false,
                profile: None,
                discarded_expired: 0,
                discarded_unselected: 0,
                error: Some(err),
            };
        }
    };

    if filtered.records.is_empty() {
        return BrowserImportResult {
            ok: false,
            profile: None,
            discarded_expired: filtered.discarded_expired,
            discarded_unselected: filtered.discarded_unselected,
            error: Some(BrowserImportError::no_matching_cookies(browser, scopes)),
        };
    }

    let default_label = if label.trim().is_empty() {
        let scope_label = if scopes.len() == 1 {
            scopes[0].display_name().to_string()
        } else {
            "Social".to_string()
        };
        format!("{scope_label} - {} ({})", browser.display_name(), profile.info.display_name)
    } else {
        label.trim().to_string()
    };

    match cookies.import_social_browser_cookies(
        browser,
        &profile.info.display_name,
        &default_label,
        &filtered.records,
        scopes,
        filtered.discarded_expired,
        filtered.discarded_unselected,
    ) {
        Ok(saved) => BrowserImportResult {
            ok: true,
            profile: Some(saved),
            discarded_expired: filtered.discarded_expired,
            discarded_unselected: filtered.discarded_unselected,
            error: None,
        },
        Err(msg) => BrowserImportResult {
            ok: false,
            profile: None,
            discarded_expired: filtered.discarded_expired,
            discarded_unselected: filtered.discarded_unselected,
            error: Some(BrowserImportError {
                code: BrowserImportErrorCode::IoError,
                message: msg,
                suggest_manual_export: true,
                reference_url: None,
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    #[test]
    fn refuses_browser_import_without_explicit_consent_or_scope() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(Some(tmp.path().join("t.db"))).unwrap();
        let mgr = CookieManager::new(db, Some(tmp.path().join("cookies")));

        let res = import_social_from_browser(
            &mgr,
            BrowserKind::Firefox,
            "Default",
            &[SocialScope::Instagram],
            false,
            "",
        );
        assert!(!res.ok);
        assert_eq!(
            res.error.unwrap().code,
            BrowserImportErrorCode::ConsentRequired
        );

        let res2 = import_social_from_browser(
            &mgr,
            BrowserKind::Firefox,
            "Default",
            &[],
            true,
            "",
        );
        assert!(!res2.ok);
        assert_eq!(
            res2.error.unwrap().code,
            BrowserImportErrorCode::InvalidInput
        );
    }
}
