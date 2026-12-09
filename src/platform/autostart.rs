use std::path::Path;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};

use floater::core::model::strip_extended_prefix_if_short;

use crate::platform::lifecycle::log_info;
use crate::platform::to_wide_null;

const RUN_SUBKEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE_NAME: PCWSTR = w!("Floater");

struct RegKeyGuard(HKEY);

impl Drop for RegKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Single owned HKEY opened/created in `autostart.rs`.
            unsafe {
                let _ = RegCloseKey(self.0);
            }
        }
    }
}

/// Formats the quoted `Run` command string from an executable path, stripping short `\\?\` prefixes.
pub fn format_autostart_command(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    let trimmed = strip_extended_prefix_if_short(&raw);
    format!("\"{trimmed}\"")
}

/// Checks whether `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Floater` is registered.
pub fn is_autostart_enabled() -> bool {
    let mut hkey = HKEY::default();
    // SAFETY: Standard read-only HKCU\...\Run registry lookup with RAII RegCloseKey guard.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_QUERY_VALUE, &mut hkey)
            != ERROR_SUCCESS
        {
            return false;
        }
        let _guard = RegKeyGuard(hkey);

        let mut val_type = REG_VALUE_TYPE::default();
        let mut cb_data = 0u32;
        if RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            Some(&mut val_type),
            None,
            Some(&mut cb_data),
        ) != ERROR_SUCCESS
        {
            return false;
        }
        if !matches!(val_type, REG_SZ | REG_EXPAND_SZ) || cb_data <= 2 {
            return false;
        }

        let mut buf = vec![0u8; cb_data as usize];
        if RegQueryValueExW(
            hkey,
            RUN_VALUE_NAME,
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut cb_data),
        ) != ERROR_SUCCESS
        {
            return false;
        }

        let units: Vec<u16> = buf[..cb_data as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .take_while(|&u| u != 0)
            .collect();
        !String::from_utf16_lossy(&units).trim().is_empty()
    }
}

/// Enables or disables Windows startup registration under `HKCU\...\Run\Floater`.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let exe = std::env::current_exe()
            .map_err(|err| format!("Failed resolving current_exe() for autostart: {err}"))?;
        let command = format_autostart_command(&exe);
        let wide_cmd = to_wide_null(&command);
        let byte_len = wide_cmd.len() * std::mem::size_of::<u16>();
        // SAFETY: `wide_cmd` is initialized and remains alive across RegSetValueExW.
        let bytes = unsafe { std::slice::from_raw_parts(wide_cmd.as_ptr().cast::<u8>(), byte_len) };

        let mut hkey = HKEY::default();
        // SAFETY: Opens/creates HKCU\...\Run with KEY_SET_VALUE and closes via RegKeyGuard.
        unsafe {
            let err = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                RUN_SUBKEY,
                0,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            );
            if err != ERROR_SUCCESS {
                return Err(format!("RegCreateKeyExW(Run) failed with error {}", err.0));
            }
            let _guard = RegKeyGuard(hkey);

            let set_err = RegSetValueExW(hkey, RUN_VALUE_NAME, 0, REG_SZ, Some(bytes));
            if set_err != ERROR_SUCCESS {
                return Err(format!(
                    "RegSetValueExW(Floater) failed with error {}",
                    set_err.0
                ));
            }
        }
        log_info(&format!("Start with Windows enabled: {command}"));
        Ok(())
    } else {
        let mut hkey = HKEY::default();
        // SAFETY: Opens HKCU\...\Run with KEY_SET_VALUE to delete value if present.
        unsafe {
            let open_err =
                RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, 0, KEY_SET_VALUE, &mut hkey);
            if open_err == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_err != ERROR_SUCCESS {
                return Err(format!(
                    "RegOpenKeyExW(Run) failed with error {}",
                    open_err.0
                ));
            }
            let _guard = RegKeyGuard(hkey);

            let del_err = RegDeleteValueW(hkey, RUN_VALUE_NAME);
            if del_err != ERROR_SUCCESS && del_err != ERROR_FILE_NOT_FOUND {
                return Err(format!(
                    "RegDeleteValueW(Floater) failed with error {}",
                    del_err.0
                ));
            }
        }
        log_info("Start with Windows disabled");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn format_autostart_command_quotes_spaces_and_strips_short_extended_prefix() {
        let with_spaces = PathBuf::from(r"\\?\C:\Users\Alice\AppData\Local\Floater\floater.exe");
        assert_eq!(
            format_autostart_command(&with_spaces),
            r#""C:\Users\Alice\AppData\Local\Floater\floater.exe""#
        );

        let long_path_str = format!(r"\\?\C:\{}\floater.exe", "segment_".repeat(35));
        let long_path = PathBuf::from(&long_path_str);
        assert_eq!(
            format_autostart_command(&long_path),
            format!("\"{long_path_str}\"")
        );
    }
}
