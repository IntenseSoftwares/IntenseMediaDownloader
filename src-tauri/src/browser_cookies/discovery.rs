//! Standard OS installation/profile directory discovery and non-destructive process detection.
//!
//! Never scans arbitrary directories, never inspects password stores, and never terminates
//! any running browser process.

use crate::browser_cookies::BrowserKind;
use std::path::PathBuf;

/// Returns the standard OS user-data root for the requested browser if it exists.
pub fn browser_user_data_dir(browser: BrowserKind) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(dirs::data_local_dir);
        let app_data = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(dirs::config_dir);
        let path = match browser {
            BrowserKind::Chrome => local_app_data?.join("Google").join("Chrome").join("User Data"),
            BrowserKind::Edge => local_app_data?.join("Microsoft").join("Edge").join("User Data"),
            BrowserKind::Brave => local_app_data?
                .join("BraveSoftware")
                .join("Brave-Browser")
                .join("User Data"),
            BrowserKind::Firefox => app_data?.join("Mozilla").join("Firefox"),
        };
        path.is_dir().then_some(path)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let home = dirs::home_dir()?;
        let path = match browser {
            BrowserKind::Chrome => {
                let linux = home.join(".config/google-chrome");
                if linux.is_dir() {
                    linux
                } else {
                    home.join("Library/Application Support/Google/Chrome")
                }
            }
            BrowserKind::Edge => {
                let linux = home.join(".config/microsoft-edge");
                if linux.is_dir() {
                    linux
                } else {
                    home.join("Library/Application Support/Microsoft Edge")
                }
            }
            BrowserKind::Brave => {
                let linux = home.join(".config/BraveSoftware/Brave-Browser");
                if linux.is_dir() {
                    linux
                } else {
                    home.join("Library/Application Support/BraveSoftware/Brave-Browser")
                }
            }
            BrowserKind::Firefox => {
                let linux = home.join(".mozilla/firefox");
                if linux.is_dir() {
                    linux
                } else {
                    home.join("Library/Application Support/Firefox")
                }
            }
        };
        path.is_dir().then_some(path)
    }
}

/// Checks read-only whether any process matching `browser` is currently running.
/// Never terminates or signals any process.
#[cfg(target_os = "windows")]
pub fn is_browser_running(browser: BrowserKind) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let targets: Vec<String> = browser
        .process_names()
        .iter()
        .map(|s| s.to_lowercase())
        .collect();

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return false;
    }

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        cntUsage: 0,
        th32ProcessID: 0,
        th32DefaultHeapID: 0,
        th32ModuleID: 0,
        cntThreads: 0,
        th32ParentProcessID: 0,
        pcPriClassBase: 0,
        dwFlags: 0,
        szExeFile: [0u16; 260],
    };

    let mut found = false;
    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) };
    while ok != 0 {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
        if targets.iter().any(|t| t == &name) {
            found = true;
            break;
        }
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        ok = unsafe { Process32NextW(snapshot, &mut entry) };
    }

    unsafe {
        CloseHandle(snapshot);
    }
    found
}

#[cfg(not(target_os = "windows"))]
pub fn is_browser_running(_browser: BrowserKind) -> bool {
    false
}
