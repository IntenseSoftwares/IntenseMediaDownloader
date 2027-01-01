//! System tray integration, close-to-tray behavior, foreground restoration, and controlled exit.
//!
//! Uses a single stable tray ID (`imd-main-tray`) so updater restarts never leave duplicate icons.

use crate::AppState;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

pub const MAIN_TRAY_ID: &str = "imd-main-tray";

static EXPLICIT_EXIT: AtomicBool = AtomicBool::new(false);
static UPDATER_SHUTDOWN: AtomicBool = AtomicBool::new(false);

pub fn mark_explicit_exit() {
    EXPLICIT_EXIT.store(true, Ordering::SeqCst);
}

pub fn is_explicit_exit() -> bool {
    EXPLICIT_EXIT.load(Ordering::SeqCst)
}

pub fn mark_updater_shutdown() {
    UPDATER_SHUTDOWN.store(true, Ordering::SeqCst);
}

pub fn is_updater_shutdown() -> bool {
    UPDATER_SHUTDOWN.load(Ordering::SeqCst)
}

/// Unhide, unminimize, restore, and bring the main window reliably to the foreground.
pub fn restore_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        #[cfg(target_os = "windows")]
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                let raw = hwnd.0 as windows_sys::Win32::Foundation::HWND;
                windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                    raw,
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_RESTORE,
                );
                windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(raw);
            }
        }
    }
}

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    // Avoid creating duplicate tray icons if setup ever runs twice.
    if app.tray_by_id(MAIN_TRAY_ID).is_some() {
        return Ok(());
    }

    let open_i = MenuItem::with_id(app, "tray_open", "Open Intense Media Downloader", true, None::<&str>)?;
    let downloads_i = MenuItem::with_id(app, "tray_downloads", "View Downloads", true, None::<&str>)?;
    let pause_i = MenuItem::with_id(app, "tray_pause_all", "Pause All", true, None::<&str>)?;
    let resume_i = MenuItem::with_id(app, "tray_resume_all", "Resume All", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let exit_i = MenuItem::with_id(app, "tray_exit", "Exit", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_i, &downloads_i, &pause_i, &resume_i, &sep, &exit_i])?;

    let mut builder = TrayIconBuilder::with_id(MAIN_TRAY_ID)
        .tooltip("Intense Media Downloader")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray_open" => restore_main_window(app),
            "tray_downloads" => {
                restore_main_window(app);
                let _ = app.emit("navigate-to", "downloads");
            }
            "tray_pause_all" => {
                let h = app.clone();
                tauri::async_runtime::spawn(async move {
                    let st = h.state::<AppState>();
                    st.pipeline.pause_all().await;
                    st.direct_dl.pause_all().await;
                    st.universal.pause_all().await;
                });
            }
            "tray_resume_all" => {
                let h = app.clone();
                tauri::async_runtime::spawn(async move {
                    let st = h.state::<AppState>();
                    let cfg = st.settings.get();
                    let ids: Vec<String> = st
                        .db
                        .load_incomplete_queue_jobs()
                        .into_iter()
                        .map(|j| j.job_id)
                        .collect();
                    if !ids.is_empty() {
                        let _ = st.pipeline.retry_jobs_bulk(ids, cfg).await;
                    }
                });
            }
            "tray_exit" => {
                mark_explicit_exit();
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.close();
                } else {
                    app.exit(0);
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                restore_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}
