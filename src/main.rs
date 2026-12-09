#![windows_subsystem = "windows"]

mod platform;
mod render;

use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG,
};

use floater::core::settings::SettingsV1;

use crate::platform::lifecycle::{log_error, log_info, Diagnostics, SingleInstanceMutex};
use crate::platform::window::AppWindow;
use crate::platform::{logs_dir_path, settings_file_path};

struct OleGuard;

impl OleGuard {
    fn init() -> Result<Self, String> {
        // SAFETY: STA OLE initialization required for `RegisterDragDrop` and `SHDoDragDrop`.
        unsafe {
            OleInitialize(None).map_err(|err| format!("OleInitialize failed: {err}"))?;
        }
        Ok(Self)
    }
}

impl Drop for OleGuard {
    fn drop(&mut self) {
        // SAFETY: Paired teardown after `AppWindow` has revoked drag-drop and COM interfaces.
        unsafe {
            OleUninitialize();
        }
    }
}

fn main() {
    Diagnostics::init(logs_dir_path());

    let _mutex = match SingleInstanceMutex::acquire_or_wake_existing() {
        Ok(Some(guard)) => guard,
        Ok(None) => return,
        Err(err) => {
            log_error(&err);
            return;
        }
    };

    // SAFETY: Safe fallback if process is executed without an embedded PerMonitorV2 manifest.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let loaded = SettingsV1::load_or_default(&settings_file_path());
    let ole = match OleGuard::init() {
        Ok(guard) => guard,
        Err(err) => {
            log_error(&err);
            return;
        }
    };

    let mut app_window = match AppWindow::create(loaded.settings, loaded.warning) {
        Ok(window) => window,
        Err(err) => {
            log_error(&err);
            return;
        }
    };

    log_info("Floater started and listening in system tray");

    // SAFETY: Standard STA Win32 message pump until `WM_QUIT` (`GetMessageW == 0`) or error.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    app_window.shutdown();
    drop(app_window);
    drop(ole);
}
