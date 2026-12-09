use windows::core::HRESULT;
use windows::Win32::Foundation::{ERROR_HOTKEY_ALREADY_REGISTERED, HWND};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN,
};

use floater::core::settings::{HotkeyConfig, HotkeyModifier, ParsedHotkey};

pub const HOTKEY_ID_TOGGLE: i32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotkeyError {
    InvalidConfig(String),
    Conflict(String),
    Win32(String),
}

impl std::fmt::Display for HotkeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(msg) | Self::Conflict(msg) | Self::Win32(msg) => f.write_str(msg),
        }
    }
}

/// Owns global `RegisterHotKey` lifecycle and transactional `reload` recovery.
pub struct HotkeyManager {
    hwnd: HWND,
    active_config: Option<HotkeyConfig>,
}

impl HotkeyManager {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            active_config: None,
        }
    }

    pub fn register(&mut self, cfg: &HotkeyConfig) -> Result<(), HotkeyError> {
        let parsed = cfg
            .validate_and_parse()
            .map_err(|err| HotkeyError::InvalidConfig(err.to_string()))?;

        register_parsed(self.hwnd, &parsed, cfg)?;
        self.active_config = Some(cfg.clone());
        Ok(())
    }

    /// Validates `new_cfg`, swaps hotkey registration, and restores the prior working binding
    /// if the new registration fails or collides (`ERROR_HOTKEY_ALREADY_REGISTERED`).
    pub fn reload(&mut self, new_cfg: &HotkeyConfig) -> Result<(), HotkeyError> {
        let parsed_new = new_cfg
            .validate_and_parse()
            .map_err(|err| HotkeyError::InvalidConfig(err.to_string()))?;

        let prev = self.active_config.clone();
        self.unregister();

        match register_parsed(self.hwnd, &parsed_new, new_cfg) {
            Ok(()) => {
                self.active_config = Some(new_cfg.clone());
                Ok(())
            }
            Err(err) => {
                if let Some(old_cfg) = prev {
                    if let Ok(parsed_old) = old_cfg.validate_and_parse() {
                        if register_parsed(self.hwnd, &parsed_old, &old_cfg).is_ok() {
                            self.active_config = Some(old_cfg);
                        }
                    }
                }
                Err(err)
            }
        }
    }

    pub fn unregister(&mut self) {
        if self.active_config.take().is_some() {
            // SAFETY: Unregisters hotkey ID owned by `self.hwnd`.
            unsafe {
                let _ = UnregisterHotKey(self.hwnd, HOTKEY_ID_TOGGLE);
            }
        }
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.unregister();
    }
}

fn register_parsed(
    hwnd: HWND,
    parsed: &ParsedHotkey,
    display_cfg: &HotkeyConfig,
) -> Result<(), HotkeyError> {
    let mut mods = MOD_NOREPEAT;
    for modifier in &parsed.modifiers {
        mods |= match modifier {
            HotkeyModifier::Win => MOD_WIN,
            HotkeyModifier::Alt => MOD_ALT,
            HotkeyModifier::Ctrl => MOD_CONTROL,
            HotkeyModifier::Shift => MOD_SHIFT,
        };
    }

    // SAFETY: `hwnd` is a valid STA window handle created by AppWindow.
    let res = unsafe {
        RegisterHotKey(
            hwnd,
            HOTKEY_ID_TOGGLE,
            HOT_KEY_MODIFIERS(mods.0),
            parsed.vk_code,
        )
    };
    if let Err(err) = res {
        if err.code() == HRESULT::from_win32(ERROR_HOTKEY_ALREADY_REGISTERED.0) {
            return Err(HotkeyError::Conflict(format!(
                "Hotkey {} + {} is already registered by another application (ERROR_HOTKEY_ALREADY_REGISTERED).",
                display_cfg.modifiers.join("+"),
                display_cfg.vk
            )));
        }
        return Err(HotkeyError::Win32(format!("RegisterHotKey failed: {err}")));
    }

    Ok(())
}
