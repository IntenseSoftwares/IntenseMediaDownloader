//! Single-instance guard with foreground restore handoff (Windows named mutex + named pipe).
//!
//! Why not a blind mutex? Blocking a second launch silently leaves the app invisible when
//! the primary instance is minimized to the system tray. Here, a second launch sends `SHOW\n`
//! over the local user-scoped named pipe and exits immediately, causing the running instance
//! to unminimize, show, and focus its main window.

use crate::constants::DISTRIBUTION_CHANNEL;
use std::sync::Arc;

pub type ShowCallback = Arc<dyn Fn() + Send + Sync>;

/// Returns true when launched with an explicit foreground-show flag (e.g. updater relaunch).
pub fn has_show_window_arg() -> bool {
    std::env::args().any(|a| {
        matches!(
            a.as_str(),
            "--show-window" | "--updated-restart" | "--restore"
        )
    })
}

#[cfg(target_os = "windows")]
mod imp {
    use super::ShowCallback;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_GENERIC_WRITE, OPEN_EXISTING,
        PIPE_ACCESS_INBOUND,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub struct SingleInstanceGuard {
        mutex_handle: HANDLE,
        pipe_name: String,
    }

    unsafe impl Send for SingleInstanceGuard {}
    unsafe impl Sync for SingleInstanceGuard {}

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.mutex_handle.is_null() {
                unsafe { CloseHandle(self.mutex_handle) };
            }
        }
    }

    fn pipe_and_mutex_names(channel: &str) -> (String, String) {
        let user = std::env::var("USERNAME")
            .unwrap_or_else(|_| "user".to_string())
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let mutex = format!("Local\\IntenseMediaDownloader-{channel}-{user}-Mutex");
        let pipe = format!("\\\\.\\pipe\\IntenseMediaDownloader-{channel}-{user}-Show");
        (mutex, pipe)
    }

    /// Acquire the primary instance lock. Returns `None` if another instance is already running
    /// (after signaling it to restore and focus its window).
    pub fn acquire_or_signal_existing(channel: &str) -> Option<SingleInstanceGuard> {
        let (mutex_name, pipe_name) = pipe_and_mutex_names(channel);
        let wide_mutex = to_wide_null(&mutex_name);
        let handle = unsafe { CreateMutexW(ptr::null(), 1, wide_mutex.as_ptr()) };
        if handle.is_null() {
            // Fail open rather than preventing launch.
            return Some(SingleInstanceGuard {
                mutex_handle: ptr::null_mut(),
                pipe_name,
            });
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe { CloseHandle(handle) };
            // Best-effort retry signaling existing instance to surface.
            let wide_pipe = to_wide_null(&pipe_name);
            for _ in 0..5 {
                let p = unsafe {
                    CreateFileW(
                        wide_pipe.as_ptr(),
                        FILE_GENERIC_WRITE,
                        0,
                        ptr::null(),
                        OPEN_EXISTING,
                        0,
                        ptr::null_mut(),
                    )
                };
                if p != INVALID_HANDLE_VALUE && !p.is_null() {
                    let msg = b"SHOW\n";
                    let mut written = 0u32;
                    unsafe {
                        let _ = WriteFile(
                            p,
                            msg.as_ptr(),
                            msg.len() as u32,
                            &mut written,
                            ptr::null_mut(),
                        );
                        CloseHandle(p);
                    }
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(80));
            }
            return None;
        }
        Some(SingleInstanceGuard {
            mutex_handle: handle,
            pipe_name,
        })
    }

    pub fn spawn_show_listener(guard: &SingleInstanceGuard, on_show: ShowCallback) {
        let pipe_name = guard.pipe_name.clone();
        let _ = std::thread::Builder::new()
            .name("imd-single-instance".to_string())
            .spawn(move || {
                let wide = to_wide_null(&pipe_name);
                loop {
                    let pipe = unsafe {
                        CreateNamedPipeW(
                            wide.as_ptr(),
                            PIPE_ACCESS_INBOUND,
                            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                            1,
                            0,
                            256,
                            0,
                            ptr::null(),
                        )
                    };
                    if pipe == INVALID_HANDLE_VALUE || pipe.is_null() {
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        continue;
                    }
                    let connected = unsafe { ConnectNamedPipe(pipe, ptr::null_mut()) };
                    if connected != 0 || unsafe { GetLastError() } == 535 {
                        let mut buf = [0u8; 64];
                        let mut read = 0u32;
                        let ok = unsafe {
                            ReadFile(
                                pipe,
                                buf.as_mut_ptr(),
                                buf.len() as u32,
                                &mut read,
                                ptr::null_mut(),
                            )
                        };
                        if ok != 0 && read > 0 {
                            let msg = String::from_utf8_lossy(&buf[..read as usize]);
                            if msg.trim().eq_ignore_ascii_case("SHOW") {
                                on_show();
                            }
                        }
                    }
                    unsafe {
                        DisconnectNamedPipe(pipe);
                        CloseHandle(pipe);
                    }
                }
            });
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::ShowCallback;
    pub struct SingleInstanceGuard;
    pub fn acquire_or_signal_existing(_channel: &str) -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard)
    }
    pub fn spawn_show_listener(_guard: &SingleInstanceGuard, _on_show: ShowCallback) {}
}

pub use imp::SingleInstanceGuard;

pub fn acquire_primary_instance() -> Option<SingleInstanceGuard> {
    imp::acquire_or_signal_existing(DISTRIBUTION_CHANNEL)
}

pub fn start_show_listener(guard: &SingleInstanceGuard, on_show: ShowCallback) {
    imp::spawn_show_listener(guard, on_show);
}
