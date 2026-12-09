pub mod autostart;
pub mod hotkey;
pub mod lifecycle;
pub mod metadata;
pub mod mouse_hook;
pub mod ole_drag;
pub mod ole_drop;
pub mod temp_drop;
pub mod tray;
pub mod window;

use std::ffi::c_void;
use std::path::PathBuf;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

/// Encodes a Rust `&str` into a NUL-terminated UTF-16 vector for Win32 `PCWSTR` calls.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = s.encode_utf16().collect();
    wide.push(0);
    wide
}

/// Resolves `%LOCALAPPDATA%\Floater` via `SHGetKnownFolderPath` with `LOCALAPPDATA` fallback.
pub fn floater_data_dir() -> PathBuf {
    // SAFETY: FOLDERID_LocalAppData is a valid static GUID; `pwstr` is freed via CoTaskMemFree.
    unsafe {
        if let Ok(pwstr) = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None) {
            let res = pwstr.to_string();
            CoTaskMemFree(Some(pwstr.0 as *const c_void));
            if let Ok(base) = res {
                return PathBuf::from(base).join("Floater");
            }
        }
    }

    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Floater")
}

/// Returns `%LOCALAPPDATA%\Floater\settings.json`.
pub fn settings_file_path() -> PathBuf {
    floater_data_dir().join("settings.json")
}

/// Returns `%LOCALAPPDATA%\Floater\logs`.
pub fn logs_dir_path() -> PathBuf {
    floater_data_dir().join("logs")
}

/// Returns `%LOCALAPPDATA%\Floater\TempDrop`.
pub fn temp_drop_dir_path() -> PathBuf {
    floater_data_dir().join("TempDrop")
}
