use std::fmt;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// Supported global hotkey modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyModifier {
    Win,
    Alt,
    Ctrl,
    Shift,
}

/// Validated modifier list paired with a Win32 virtual-key code (`VK_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub modifiers: Vec<HotkeyModifier>,
    pub vk_code: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub modifiers: Vec<String>,
    pub vk: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            modifiers: vec!["Win".to_string()],
            vk: "VK_OEM_5".to_string(),
        }
    }
}

impl HotkeyConfig {
    /// Parses `modifiers` and `vk` case-insensitively and validates combination rules.
    pub fn validate_and_parse(&self) -> Result<ParsedHotkey, SettingsError> {
        let (vk_code, is_function_key) = parse_vk_name(&self.vk)?;

        let mut modifiers = Vec::with_capacity(self.modifiers.len());
        for raw in &self.modifiers {
            let modifier = parse_modifier(raw)?;
            if !modifiers.contains(&modifier) {
                modifiers.push(modifier);
            }
        }

        if modifiers.is_empty() && !is_function_key {
            return Err(SettingsError::InvalidHotkey(
                "non-function keys require at least one modifier".to_string(),
            ));
        }

        Ok(ParsedHotkey { modifiers, vk_code })
    }

    /// Formats the hotkey as a compact human-readable shortcut label (e.g. `Win + \`).
    pub fn display_label(&self) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(self.modifiers.len() + 1);
        for raw in &self.modifiers {
            let formatted = match raw.trim().to_ascii_lowercase().as_str() {
                "win" => "Win".to_string(),
                "ctrl" => "Ctrl".to_string(),
                "alt" => "Alt".to_string(),
                "shift" => "Shift".to_string(),
                other if !other.is_empty() => other.to_string(),
                _ => continue,
            };
            if !parts.contains(&formatted) {
                parts.push(formatted);
            }
        }

        let trimmed_vk = self.vk.trim();
        let upper_vk = trimmed_vk.to_ascii_uppercase();
        let key_label = match upper_vk.as_str() {
            "VK_OEM_1" => ";",
            "VK_OEM_2" => "/",
            "VK_OEM_3" => "`",
            "VK_OEM_4" => "[",
            "VK_OEM_5" => "\\",
            "VK_OEM_6" => "]",
            "VK_OEM_7" => "'",
            "VK_OEM_8" => "OEM8",
            "SPACE" => "Space",
            "TAB" => "Tab",
            "INSERT" => "Insert",
            "DELETE" => "Delete",
            "HOME" => "Home",
            "END" => "End",
            "PAGEUP" => "PageUp",
            "PAGEDOWN" => "PageDown",
            _ => upper_vk.as_str(),
        };
        if !key_label.is_empty() {
            parts.push(key_label.to_string());
        }
        parts.join(" + ")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPosition {
    pub x: i32,
    pub y: i32,
    pub monitor_dpi: u32,
}

fn default_true() -> bool {
    true
}

/// Default global hotkey (`Win + Shift + \`) for pasting clipboard items onto the shelf.
pub fn default_paste_hotkey() -> HotkeyConfig {
    HotkeyConfig {
        modifiers: vec!["Win".to_string(), "Shift".to_string()],
        vk: "VK_OEM_5".to_string(),
    }
}

/// Normalizes process exclusion entries to lowercase `.exe` basenames, removing blanks/duplicates.
pub fn normalize_excluded_apps(apps: &[String]) -> Vec<String> {
    let mut normalized = Vec::with_capacity(apps.len());
    for raw in apps {
        let base = raw
            .trim()
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !base.is_empty() && !normalized.contains(&base) {
            normalized.push(base);
        }
    }
    normalized
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsV1 {
    pub schema_version: u32,
    pub keep_open: bool,
    #[serde(default = "default_true")]
    pub shake_enabled: bool,
    #[serde(default = "default_true")]
    pub edge_docking: bool,
    #[serde(default = "default_true")]
    pub thumbnails_enabled: bool,
    #[serde(default = "default_true")]
    pub directwrite_fallback: bool,
    #[serde(default)]
    pub excluded_apps: Vec<String>,
    pub hotkey: HotkeyConfig,
    #[serde(default = "default_paste_hotkey")]
    pub paste_hotkey: HotkeyConfig,
    pub last_position: Option<WindowPosition>,
}

impl Default for SettingsV1 {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            keep_open: false,
            shake_enabled: true,
            edge_docking: true,
            thumbnails_enabled: true,
            directwrite_fallback: true,
            excluded_apps: Vec::new(),
            hotkey: HotkeyConfig::default(),
            paste_hotkey: default_paste_hotkey(),
            last_position: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsError {
    Io(String),
    Parse(String),
    UnsupportedSchema(u32),
    InvalidHotkey(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "settings I/O error: {msg}"),
            Self::Parse(msg) => write!(f, "settings JSON parse error: {msg}"),
            Self::UnsupportedSchema(ver) => write!(f, "unsupported settings schema_version: {ver}"),
            Self::InvalidHotkey(msg) => write!(f, "invalid hotkey configuration: {msg}"),
        }
    }
}

impl std::error::Error for SettingsError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadOutcome {
    pub settings: SettingsV1,
    pub warning: Option<SettingsError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved,
    AbortedInvalidDiskFile(SettingsError),
}

impl SettingsV1 {
    /// Loads and validates `settings.json`, falling back to defaults without overwriting
    /// corrupt or unsupported files.
    pub fn load_or_default(path: &Path) -> LoadOutcome {
        let raw = match fs::read_to_string(path) {
            Ok(content) => content,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return LoadOutcome {
                    settings: Self::default(),
                    warning: None,
                };
            }
            Err(err) => {
                return LoadOutcome {
                    settings: Self::default(),
                    warning: Some(SettingsError::Io(err.to_string())),
                };
            }
        };

        match Self::parse_and_validate(&raw) {
            Ok(settings) => LoadOutcome {
                settings,
                warning: None,
            },
            Err(err) => LoadOutcome {
                settings: Self::default(),
                warning: Some(err),
            },
        }
    }

    /// Creates `settings.json` with default values if missing (used by `Open Settings`).
    pub fn ensure_file_exists(path: &Path) -> Result<(), SettingsError> {
        if path.exists() {
            return Ok(());
        }
        write_atomic_json(path, &Self::default())
    }

    /// Performs a read-modify-merge of `keep_open` and `last_position` while preserving
    /// external user `hotkey`, `paste_hotkey`, `excluded_apps`, and `shake_enabled` edits.
    /// Aborts cleanly if an existing disk file is invalid.
    pub fn save_merged_ui_state(
        path: &Path,
        keep_open: bool,
        last_position: Option<WindowPosition>,
    ) -> Result<SaveOutcome, SettingsError> {
        Self::save_merged_fields(path, keep_open, None, last_position)
    }

    /// Performs a read-modify-merge of `keep_open`, `shake_enabled`, and `last_position` while
    /// preserving `excluded_apps`, `hotkey`, and `paste_hotkey`. Aborts cleanly if invalid on disk.
    pub fn save_merged_ui_and_shake_state(
        path: &Path,
        keep_open: bool,
        shake_enabled: bool,
        last_position: Option<WindowPosition>,
    ) -> Result<SaveOutcome, SettingsError> {
        Self::save_merged_fields(path, keep_open, Some(shake_enabled), last_position)
    }

    fn save_merged_fields(
        path: &Path,
        keep_open: bool,
        shake_enabled: Option<bool>,
        last_position: Option<WindowPosition>,
    ) -> Result<SaveOutcome, SettingsError> {
        let mut merged = match fs::read_to_string(path) {
            Ok(raw) => match serde_json::from_str::<Self>(&raw) {
                Ok(existing) if existing.schema_version == SETTINGS_SCHEMA_VERSION => existing,
                Ok(existing) => {
                    return Ok(SaveOutcome::AbortedInvalidDiskFile(
                        SettingsError::UnsupportedSchema(existing.schema_version),
                    ));
                }
                Err(err) => {
                    return Ok(SaveOutcome::AbortedInvalidDiskFile(SettingsError::Parse(
                        err.to_string(),
                    )));
                }
            },
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(err) => return Err(SettingsError::Io(err.to_string())),
        };

        merged.keep_open = keep_open;
        if let Some(enabled) = shake_enabled {
            merged.shake_enabled = enabled;
        }
        merged.last_position = last_position;
        write_atomic_json(path, &merged)?;
        Ok(SaveOutcome::Saved)
    }

    fn parse_and_validate(raw: &str) -> Result<Self, SettingsError> {
        let mut parsed: Self =
            serde_json::from_str(raw).map_err(|err| SettingsError::Parse(err.to_string()))?;

        if parsed.schema_version != SETTINGS_SCHEMA_VERSION {
            return Err(SettingsError::UnsupportedSchema(parsed.schema_version));
        }

        parsed.hotkey.validate_and_parse()?;
        parsed.paste_hotkey.validate_and_parse()?;
        parsed.excluded_apps = normalize_excluded_apps(&parsed.excluded_apps);
        Ok(parsed)
    }
}

fn write_atomic_json(path: &Path, settings: &SettingsV1) -> Result<(), SettingsError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|err| SettingsError::Io(err.to_string()))?;
        }
    }

    let json = serde_json::to_string_pretty(settings)
        .map_err(|err| SettingsError::Parse(err.to_string()))?;
    let mut tmp_name = path
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_else(|| "settings.json".into());
    tmp_name.push(".tmp");
    let tmp_path = path.with_file_name(tmp_name);

    fs::write(&tmp_path, json).map_err(|err| SettingsError::Io(err.to_string()))?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(SettingsError::Io(err.to_string()));
    }

    Ok(())
}

fn parse_modifier(raw: &str) -> Result<HotkeyModifier, SettingsError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "win" => Ok(HotkeyModifier::Win),
        "alt" => Ok(HotkeyModifier::Alt),
        "ctrl" => Ok(HotkeyModifier::Ctrl),
        "shift" => Ok(HotkeyModifier::Shift),
        _ => Err(SettingsError::InvalidHotkey(format!(
            "unsupported modifier '{raw}'"
        ))),
    }
}

fn parse_vk_name(raw: &str) -> Result<(u32, bool), SettingsError> {
    let trimmed = raw.trim().to_ascii_uppercase();

    if trimmed.len() == 1 {
        let b = trimmed.as_bytes()[0];
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Ok((u32::from(b), false));
        }
    }

    if let Some(num_str) = trimmed.strip_prefix('F') {
        if let Ok(num) = num_str.parse::<u32>() {
            if (1..=12).contains(&num) {
                return Ok((0x70 + (num - 1), true));
            }
        }
    }

    let code = match trimmed.as_str() {
        "SPACE" => 0x20,
        "TAB" => 0x09,
        "INSERT" => 0x2D,
        "DELETE" => 0x2E,
        "HOME" => 0x24,
        "END" => 0x23,
        "PAGEUP" => 0x21,
        "PAGEDOWN" => 0x22,
        "VK_OEM_1" => 0xBA,
        "VK_OEM_2" => 0xBF,
        "VK_OEM_3" => 0xC0,
        "VK_OEM_4" => 0xDB,
        "VK_OEM_5" => 0xDC,
        "VK_OEM_6" => 0xDD,
        "VK_OEM_7" => 0xDE,
        "VK_OEM_8" => 0xDF,
        _ => {
            return Err(SettingsError::InvalidHotkey(format!(
                "unsupported virtual key '{raw}'"
            )))
        }
    };

    Ok((code, false))
}
