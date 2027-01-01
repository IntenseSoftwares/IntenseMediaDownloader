//! Native Windows taskbar progress integration via COM `ITaskbarList3`.
//!
//! Zero external crate bloat: calls `CoCreateInstance(CLSID_TaskbarList)` directly via
//! `windows-sys` with a verified `#[repr(C)]` vtable matching Microsoft `ShObjIdl_core.h`:
//!   0..=2: IUnknown (QueryInterface, AddRef, Release)
//!   3..=7: ITaskbarList (HrInit, AddTab, DeleteTab, ActivateTab, SetActiveAlt)
//!   8:     ITaskbarList2 (MarkFullscreenWindow)
//!   9:     ITaskbarList3::SetProgressValue
//!   10:    ITaskbarList3::SetProgressState
//!
//! Guards COM initialization, HRESULT failures, and HWND validity safely.
//! Non-Windows targets compile cleanly as a no-op.

use crate::telemetry::TaskbarProgressState;

#[cfg(target_os = "windows")]
mod imp {
    use super::TaskbarProgressState;
    use crate::telemetry::TaskbarMode;
    use std::ffi::c_void;
    use std::sync::mpsc::{self, Sender};
    use std::sync::Mutex;
    use windows_sys::core::{GUID, HRESULT};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };

    const CLSID_TASKBAR_LIST: GUID = GUID {
        data1: 0x56fdf344,
        data2: 0xfd6d,
        data3: 0x11d0,
        data4: [0x95, 0x8a, 0x00, 0x60, 0x97, 0xc9, 0xa0, 0x90],
    };

    const IID_ITASKBAR_LIST3: GUID = GUID {
        data1: 0xea1afb91,
        data2: 0x9e28,
        data3: 0x4b86,
        data4: [0x90, 0xe9, 0x9e, 0x9f, 0x8a, 0x5e, 0xef, 0xaf],
    };

    const TBPF_NOPROGRESS: u32 = 0x0;
    const TBPF_INDETERMINATE: u32 = 0x1;
    const TBPF_NORMAL: u32 = 0x2;
    const TBPF_ERROR: u32 = 0x4;
    const TBPF_PAUSED: u32 = 0x8;

    #[repr(C)]
    struct ITaskbarList3Vtbl {
        // IUnknown
        query_interface:
            unsafe extern "system" fn(*mut ITaskbarList3, *const GUID, *mut *mut c_void) -> HRESULT,
        add_ref: unsafe extern "system" fn(*mut ITaskbarList3) -> u32,
        release: unsafe extern "system" fn(*mut ITaskbarList3) -> u32,
        // ITaskbarList
        hr_init: unsafe extern "system" fn(*mut ITaskbarList3) -> HRESULT,
        add_tab: unsafe extern "system" fn(*mut ITaskbarList3, HWND) -> HRESULT,
        delete_tab: unsafe extern "system" fn(*mut ITaskbarList3, HWND) -> HRESULT,
        activate_tab: unsafe extern "system" fn(*mut ITaskbarList3, HWND) -> HRESULT,
        set_active_alt: unsafe extern "system" fn(*mut ITaskbarList3, HWND) -> HRESULT,
        // ITaskbarList2
        mark_fullscreen_window: unsafe extern "system" fn(*mut ITaskbarList3, HWND, i32) -> HRESULT,
        // ITaskbarList3
        set_progress_value:
            unsafe extern "system" fn(*mut ITaskbarList3, HWND, u64, u64) -> HRESULT,
        set_progress_state: unsafe extern "system" fn(*mut ITaskbarList3, HWND, u32) -> HRESULT,
    }

    #[repr(C)]
    struct ITaskbarList3 {
        lp_vtbl: *const ITaskbarList3Vtbl,
    }

    enum Cmd {
        Update(isize, TaskbarProgressState),
    }

    #[derive(Clone)]
    pub struct WindowsTaskbar {
        tx: Sender<Cmd>,
        last: std::sync::Arc<Mutex<Option<TaskbarProgressState>>>,
    }

    impl WindowsTaskbar {
        pub fn new() -> Self {
            let (tx, rx) = mpsc::channel::<Cmd>();
            let _ = std::thread::Builder::new()
                .name("imd-taskbar-com".to_string())
                .spawn(move || {
                    let hr_init = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
                    let should_uninit = hr_init >= 0;
                    let mut ptr: *mut c_void = std::ptr::null_mut();
                    let hr = unsafe {
                        CoCreateInstance(
                            &CLSID_TASKBAR_LIST,
                            std::ptr::null_mut(),
                            CLSCTX_INPROC_SERVER,
                            &IID_ITASKBAR_LIST3,
                            &mut ptr,
                        )
                    };
                    if hr < 0 || ptr.is_null() {
                        if should_uninit {
                            unsafe { CoUninitialize() };
                        }
                        return;
                    }
                    let taskbar = ptr as *mut ITaskbarList3;
                    let init_ok = unsafe {
                        let vtbl = &*(*taskbar).lp_vtbl;
                        (vtbl.hr_init)(taskbar) >= 0
                    };
                    if init_ok {
                        while let Ok(Cmd::Update(raw_hwnd, state)) = rx.recv() {
                            if raw_hwnd == 0 {
                                continue;
                            }
                            let hwnd = raw_hwnd as HWND;
                            unsafe {
                                let vtbl = &*(*taskbar).lp_vtbl;
                                let flag = match state.mode {
                                    TaskbarMode::NoProgress => TBPF_NOPROGRESS,
                                    TaskbarMode::Indeterminate => TBPF_INDETERMINATE,
                                    TaskbarMode::Normal => TBPF_NORMAL,
                                    TaskbarMode::Paused => TBPF_PAUSED,
                                    TaskbarMode::Error => TBPF_ERROR,
                                };
                                let _ = (vtbl.set_progress_state)(taskbar, hwnd, flag);
                                if matches!(
                                    state.mode,
                                    TaskbarMode::Normal | TaskbarMode::Paused | TaskbarMode::Error
                                ) && state.total > 0
                                {
                                    let _ = (vtbl.set_progress_value)(
                                        taskbar,
                                        hwnd,
                                        state.completed.min(state.total),
                                        state.total,
                                    );
                                }
                            }
                        }
                    }
                    unsafe {
                        let vtbl = &*(*taskbar).lp_vtbl;
                        let _ = (vtbl.release)(taskbar);
                        if should_uninit {
                            CoUninitialize();
                        }
                    }
                });
            Self {
                tx,
                last: std::sync::Arc::new(Mutex::new(None)),
            }
        }

        pub fn update(&self, raw_hwnd: isize, state: TaskbarProgressState) {
            if raw_hwnd == 0 {
                return;
            }
            if let Ok(mut g) = self.last.lock() {
                if *g == Some(state) {
                    return;
                }
                *g = Some(state);
            }
            let _ = self.tx.send(Cmd::Update(raw_hwnd, state));
        }

        pub fn clear(&self, raw_hwnd: isize) {
            self.update(raw_hwnd, TaskbarProgressState::default());
        }
    }

    impl Default for WindowsTaskbar {
        fn default() -> Self {
            Self::new()
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::TaskbarProgressState;

    #[derive(Clone, Default)]
    pub struct WindowsTaskbar;

    impl WindowsTaskbar {
        pub fn new() -> Self {
            Self
        }
        pub fn update(&self, _raw_hwnd: isize, _state: TaskbarProgressState) {}
        pub fn clear(&self, _raw_hwnd: isize) {}
    }
}

pub use imp::WindowsTaskbar;
