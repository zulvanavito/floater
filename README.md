# Floater

Native Windows 10/11 floating drag-and-drop shelf utility written in pure Rust (`windows` crate + `tiny-skia` + `fontdue`).

## Prerequisites

- Windows 10 (1809+) or Windows 11 (`x86_64-pc-windows-msvc`)
- Rust toolchain (`1.75+`, `edition = "2021"`)
- MSVC Build Tools + Windows 10/11 SDK (`link.exe`, `rc.exe`)

## Build & Run

```powershell
cargo build --release
```

The compiled executable (`target\release\floater.exe`) embeds its `PerMonitorV2` DPI manifest and multi-resolution icon (`16×16` to `48×48`). Launch `floater.exe` to start Floater in the Windows system tray.

## Usage & Controls

- **Global Hotkey (Default `Win + \`):** Toggles the shelf near the cursor without stealing focus from the active window, including mid-drag from File Explorer.
- **Drag-In:** Drop files or folders from any explorer window or folder onto the shelf (`MAX_STAGED_ITEMS = 5000`, duplicate paths are highlighted and ignored).
- **Drag-Out:** Drag from the shelf item list to deliver staged items across multiple folders/drives via native `DROPEFFECT_COPY` (hold `Shift` for `DROPEFFECT_MOVE`).
- **Shelf Header Controls:**
  - Drag header background to move the floating shelf.
  - `Pin` / `Pinned`: Keep the shelf open and staged after drag-out (`Keep-Open`).
  - `Clear`: Empty all staged items.
  - `×`: Hide the shelf (or remove an individual row).
- **System Tray Menu:** Left-click toggles shelf visibility; right-click opens:
  - `Show Shelf` / `Hide Shelf`
  - `Keep-Open`
  - `Clear Shelf`
  - `Open Settings`
  - `Reload Settings`
  - `Open Log Folder`
  - `Exit`

## Configuration (`%LOCALAPPDATA%\Floater\settings.json`)

Use **Open Settings** from the tray menu to create and edit `%LOCALAPPDATA%\Floater\settings.json`, then click **Reload Settings** to apply hotkey changes without restarting:

```json
{
  "schema_version": 1,
  "keep_open": false,
  "hotkey": {
    "modifiers": ["Win"],
    "vk": "VK_OEM_5"
  },
  "last_position": {
    "x": 100,
    "y": 100,
    "monitor_dpi": 96
  }
}
```

### Supported Hotkey Keys (Case-Insensitive)

- **`hotkey.modifiers`:** `"Win"`, `"Alt"`, `"Ctrl"`, `"Shift"` (at least one modifier is required unless `hotkey.vk` is `"F1"`–`"F12"`).
- **`hotkey.vk`:**
  - Letters: `"A"`–`"Z"`
  - Digits: `"0"`–`"9"`
  - Function keys: `"F1"`–`"F12"`
  - Navigation / Control: `"Space"`, `"Tab"`, `"Insert"`, `"Delete"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"`
  - OEM keys: `"VK_OEM_1"`, `"VK_OEM_2"`, `"VK_OEM_3"`, `"VK_OEM_4"`, `"VK_OEM_5"` (`\` on US layouts), `"VK_OEM_6"`, `"VK_OEM_7"`, `"VK_OEM_8"`

*(Note: Physical key mapping of `VK_OEM_*` varies by keyboard layout on non-US keyboards.)*

## Diagnostics

Rotating logs (`floater.log` and `floater.log.1`, capped at `512 KB` each) and panic crash records are written to:

`%LOCALAPPDATA%\Floater\logs\`

## Windows UIPI Limitation

Floater runs unelevated (`asInvoker`). Because of Windows User Interface Privilege Isolation (UIPI), OLE drag-and-drop between elevated (Run as Administrator) windows and unelevated Floater is blocked by the OS. Pressing the global hotkey while an elevated window is focused will summon the shelf, while Windows displays the OS no-drop cursor on elevated drags.
