//! Modular, consent-gated local browser cookie extraction for supported social platforms.
//!
//! Security & privacy guarantees:
//! - Strictly scoped to user-selected social platforms (Instagram, Facebook, Threads).
//! - Never reads passwords, autofill, history, bookmarks, unrelated site cookies, or
//!   other browser data.
//! - Never terminates running browsers automatically.
//! - Never bypasses Chrome 127+ Application-Bound Encryption (`v20`), injects code, or
//!   impersonates browser executables. Unsupported encryption is reported honestly with
//!   guidance to use Method 1 (manual Netscape `cookies.txt` export).
//! - Cookie values are redacted from `Debug` formatting and never logged or exposed to UI.

pub mod chromium;
pub mod cookie_filter;
pub mod discovery;
pub mod firefox;
pub mod import;
pub mod profiles;

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserKind {
    Chrome,
    Edge,
    Brave,
    Firefox,
}

impl BrowserKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Edge => "edge",
            Self::Brave => "brave",
            Self::Firefox => "firefox",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Chrome => "Google Chrome",
            Self::Edge => "Microsoft Edge",
            Self::Brave => "Brave",
            Self::Firefox => "Firefox",
        }
    }

    pub fn is_chromium(&self) -> bool {
        !matches!(self, Self::Firefox)
    }

    pub fn process_names(&self) -> &'static [&'static str] {
        match self {
            Self::Chrome => &["chrome.exe"],
            Self::Edge => &["msedge.exe"],
            Self::Brave => &["brave.exe"],
            Self::Firefox => &["firefox.exe"],
        }
    }

    pub fn all() -> &'static [BrowserKind] {
        &[Self::Chrome, Self::Edge, Self::Brave, Self::Firefox]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SocialScope {
    Instagram,
    Facebook,
    Threads,
    X,
    Pixiv,
}

impl SocialScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Instagram => "instagram",
            Self::Facebook => "facebook",
            Self::Threads => "threads",
            Self::X => "x",
            Self::Pixiv => "pixiv",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Instagram => "Instagram",
            Self::Facebook => "Facebook",
            Self::Threads => "Threads",
            Self::X => "X",
            Self::Pixiv => "Pixiv",
        }
    }

    pub fn allowed_domains(&self) -> &'static [&'static str] {
        match self {
            Self::Instagram => &["instagram.com", "cdninstagram.com"],
            Self::Facebook => &["facebook.com", "fb.com", "fb.watch", "fbcdn.net"],
            Self::Threads => &["threads.com", "threads.net", "instagram.com"],
            Self::X => &["x.com", "twitter.com", "twimg.com"],
            Self::Pixiv => &["pixiv.net"],
        }
    }

    pub fn all() -> &'static [SocialScope] {
        &[Self::Instagram, Self::Facebook, Self::Threads, Self::X, Self::Pixiv]
    }
}

/// Normalized cookie record passed into `CookieManager` encryption & persistence.
/// Custom `Debug` implementation strictly redacts `value`.
#[derive(Clone, PartialEq, Eq)]
pub struct BrowserCookieRecord {
    pub domain: String,
    pub include_subdomains: bool,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    /// Unix timestamp in seconds (`0` indicates a session cookie).
    pub expiry: i64,
    pub name: String,
    pub value: String,
}

impl fmt::Debug for BrowserCookieRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BrowserCookieRecord")
            .field("domain", &self.domain)
            .field("include_subdomains", &self.include_subdomains)
            .field("path", &self.path)
            .field("secure", &self.secure)
            .field("http_only", &self.http_only)
            .field("expiry", &self.expiry)
            .field("name", &self.name)
            .field("value", &"[REDACTED]")
            .finish()
    }
}

/// Safe metadata about a detected browser profile returned to the frontend.
/// Never includes filesystem cookie contents, passwords, or arbitrary raw paths.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserProfileInfo {
    pub browser: BrowserKind,
    pub browser_label: String,
    pub profile_id: String,
    pub display_name: String,
    pub is_default: bool,
    pub cookie_db_exists: bool,
    pub running: bool,
    /// "supported" | "may_use_app_bound" | "sqlite_direct"
    pub encryption_hint: String,
    pub encryption_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserRunningStatus {
    pub browser: BrowserKind,
    pub browser_label: String,
    pub running: bool,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserImportErrorCode {
    ConsentRequired,
    InvalidInput,
    ProfileNotFound,
    BrowserRunning,
    DatabaseLocked,
    UnsupportedBrowserEncryption,
    NoMatchingCookies,
    PermissionDenied,
    IoError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserImportError {
    pub code: BrowserImportErrorCode,
    pub message: String,
    pub suggest_manual_export: bool,
    pub reference_url: Option<String>,
}

impl fmt::Display for BrowserImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl BrowserImportError {
    pub fn unsupported_encryption(browser: BrowserKind, detail: &str) -> Self {
        Self {
            code: BrowserImportErrorCode::UnsupportedBrowserEncryption,
            message: format!(
                "{} protects these cookies with an encryption method that Intense Media Downloader cannot legitimately access ({detail}). IMD does not bypass browser security protections. Please use Method 1 (Export Netscape cookies.txt with Get cookies.txt LOCALLY) instead.",
                browser.display_name()
            ),
            suggest_manual_export: true,
            reference_url: Some(
                "https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html"
                    .to_string(),
            ),
        }
    }

    pub fn browser_running(browser: BrowserKind) -> Self {
        Self {
            code: BrowserImportErrorCode::BrowserRunning,
            message: format!(
                "{} is currently running. Close every {} window completely (including background tray processes that can keep the cookie database locked), then click Check Again. IMD will never close your browser automatically.",
                browser.display_name(),
                browser.display_name()
            ),
            suggest_manual_export: true,
            reference_url: None,
        }
    }

    pub fn no_matching_cookies(browser: BrowserKind, scopes: &[SocialScope]) -> Self {
        let names = scopes
            .iter()
            .map(|s| s.display_name())
            .collect::<Vec<_>>()
            .join(", ");
        Self {
            code: BrowserImportErrorCode::NoMatchingCookies,
            message: format!(
                "No valid, non-expired cookies were found in this {} profile for: {names}. Make sure you are signed in to the selected social site in that browser profile, or use Method 1 (Export Netscape cookies.txt).",
                browser.display_name()
            ),
            suggest_manual_export: true,
            reference_url: None,
        }
    }
}

/// Structured outcome of importing cookies directly from a local browser profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserImportResult {
    pub ok: bool,
    pub profile: Option<crate::models::CookieProfile>,
    pub discarded_expired: usize,
    pub discarded_unselected: usize,
    pub error: Option<BrowserImportError>,
}

/// Status classifications for social session verification (Section 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionVerifyStatus {
    SessionAvailable,
    SessionAccepted,
    SessionExpired,
    LoginRequired,
    VerificationRequired,
    UnsupportedBrowserEncryption,
    NoMatchingCookies,
    RateLimited,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocialSessionVerificationResult {
    pub status: SessionVerifyStatus,
    pub label: String,
    pub message: String,
    pub profile_id: Option<String>,
    pub profile_label: Option<String>,
    pub cookie_count: usize,
    pub expired_count: usize,
    pub matching_domains: Vec<String>,
    pub post_url: Option<String>,
    pub preview: Option<crate::social::SocialPostPreview>,
}

pub const CHROME_EXTENSION_URL: &str =
    "https://chromewebstore.google.com/detail/get-cookiestxt-locally/cclelndahbckbenkjhflpdbgdldlbecc";
pub const CHROME_ABE_BLOG_URL: &str =
    "https://security.googleblog.com/2024/07/improving-security-of-chrome-cookies-on.html";
pub const FIREFOX_PROFILES_HELP_URL: &str =
    "https://support.mozilla.org/en-US/kb/profiles-where-firefox-stores-user-data";
