use std::mem::size_of;
use std::path::Path;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_WARNING,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, LoadImageW, PostMessageW,
    SetForegroundWindow, TrackPopupMenu, HICON, IMAGE_ICON, LR_DEFAULTSIZE, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SW_SHOWNORMAL, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RIGHTBUTTON, WM_NULL,
};

use crate::platform::to_wide_null;

pub const TRAY_ICON_ID: u32 = 1;
pub const ICON_RES_ID: usize = 101;

pub const CMD_TOGGLE_SHELF: usize = 1001;
pub const CMD_KEEP_OPEN: usize = 1002;
pub const CMD_CLEAR_SHELF: usize = 1003;
pub const CMD_OPEN_SETTINGS: usize = 1004;
pub const CMD_RELOAD_SETTINGS: usize = 1005;
pub const CMD_OPEN_LOGS: usize = 1006;
pub const CMD_EXIT: usize = 1007;
pub const CMD_PASTE_CLIPBOARD: usize = 1008;
pub const CMD_SHAKE_TOGGLE: usize = 1009;
pub const CMD_CLEAR_TEMP_CACHE: usize = 1010;

/// Manages the system tray icon, `TaskbarCreated` recovery, context menu, and balloons.
pub struct TrayController {
    hwnd: HWND,
    callback_msg: u32,
    hicon: HICON,
    added: bool,
}

impl TrayController {
    pub fn new(hwnd: HWND, callback_msg: u32) -> Result<Self, String> {
        let hicon = load_embedded_tray_icon()?;
        let mut controller = Self {
            hwnd,
            callback_msg,
            hicon,
            added: false,
        };
        controller.add_icon()?;
        Ok(controller)
    }

    pub fn readd_after_taskbar_created(&mut self) -> Result<(), String> {
        self.added = false;
        self.add_icon()
    }

    pub fn show_warning_balloon_on_hwnd(hwnd: HWND, title: &str, body: &str) {
        let mut nid = base_nid_for(hwnd);
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_WARNING;
        copy_wide_fixed(&mut nid.szInfoTitle, title);
        copy_wide_fixed(&mut nid.szInfo, body);

        // SAFETY: Valid initialized NOTIFYICONDATAW bound to `hwnd`.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_warning_balloon(&self, title: &str, body: &str) {
        if !self.added {
            return;
        }
        Self::show_warning_balloon_on_hwnd(self.hwnd, title, body);
    }

    pub fn show_context_menu(
        hwnd: HWND,
        visible: bool,
        keep_open: bool,
        shake_enabled: bool,
        has_items: bool,
    ) {
        // SAFETY: Standard Win32 popup tray menu sequence with SetForegroundWindow + WM_NULL.
        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return;
            };

            let toggle_label = if visible {
                w!("Hide Shelf")
            } else {
                w!("Show Shelf")
            };
            let keep_flags = if keep_open {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let shake_flags = if shake_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };

            let _ = AppendMenuW(hmenu, MF_STRING, CMD_TOGGLE_SHELF, toggle_label);
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                CMD_PASTE_CLIPBOARD,
                w!("Add from Clipboard"),
            );
            let _ = AppendMenuW(hmenu, keep_flags, CMD_KEEP_OPEN, w!("Keep-Open"));
            let _ = AppendMenuW(hmenu, shake_flags, CMD_SHAKE_TOGGLE, w!("Shake to Show"));
            if has_items {
                let _ = AppendMenuW(hmenu, MF_STRING, CMD_CLEAR_SHELF, w!("Clear Shelf"));
            }
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                CMD_CLEAR_TEMP_CACHE,
                w!("Clear Temp Cache"),
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_OPEN_SETTINGS, w!("Open Settings"));
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_RELOAD_SETTINGS, w!("Reload Settings"));
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_OPEN_LOGS, w!("Open Log Folder"));
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_EXIT, w!("Exit"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(hmenu);
        }
    }

    pub fn open_with_shell(hwnd: HWND, target: &Path) {
        let wide = to_wide_null(&target.to_string_lossy());
        // SAFETY: Valid NUL-terminated path passed to ShellExecuteW("open").
        unsafe {
            let _ = ShellExecuteW(
                hwnd,
                w!("open"),
                PCWSTR(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    pub fn remove(&mut self) {
        if self.added {
            let nid = self.base_nid();
            // SAFETY: Removes tray icon associated with `self.hwnd`.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.added = false;
        }
    }

    fn add_icon(&mut self) -> Result<(), String> {
        let mut nid = self.base_nid();
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = self.callback_msg;
        nid.hIcon = self.hicon;
        copy_wide_fixed(&mut nid.szTip, "Floater — Drag & Drop Shelf (Win + \\)");

        // SAFETY: `self.hwnd` is valid and `self.hicon` remains owned until Drop.
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        if ok {
            self.added = true;
            Ok(())
        } else {
            Err("Shell_NotifyIconW(NIM_ADD) failed".to_string())
        }
    }

    fn base_nid(&self) -> NOTIFYICONDATAW {
        base_nid_for(self.hwnd)
    }
}

fn base_nid_for(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    }
}

impl Drop for TrayController {
    fn drop(&mut self) {
        self.remove();
        if !self.hicon.is_invalid() {
            // SAFETY: Single owned HICON loaded via LoadImageW.
            unsafe {
                let _ = DestroyIcon(self.hicon);
            }
        }
    }
}

fn load_embedded_tray_icon() -> Result<HICON, String> {
    // SAFETY: Loads icon resource ID 101 embedded by `assets/floater.rc`.
    unsafe {
        let hmodule =
            GetModuleHandleW(None).map_err(|err| format!("GetModuleHandleW failed: {err}"))?;
        let handle = LoadImageW(
            HINSTANCE(hmodule.0),
            PCWSTR(ICON_RES_ID as *const u16),
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE,
        )
        .map_err(|err| format!("LoadImageW(tray icon) failed: {err}"))?;
        Ok(HICON(handle.0))
    }
}

fn copy_wide_fixed(dst: &mut [u16], text: &str) {
    dst.fill(0);
    if dst.is_empty() {
        return;
    }
    let max_units = dst.len() - 1;
    for (slot, unit) in dst.iter_mut().take(max_units).zip(text.encode_utf16()) {
        *slot = unit;
    }
}
