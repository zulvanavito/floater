<p align="center">
  <img src="assets/floater.png" alt="Floater Logo" width="128" />
</p>

# Floater

**Floater** is a lightweight, 100% offline, native Windows 10/11 floating drag-and-drop shelf built in pure Rust.

Floater gives you an always-on-top shelf to gather local files, folders, browser text/URLs, and screenshots across windows without side-by-side Explorer clutter or temporary Desktop folders—and then drag or paste the batch out cleanly where you need it.

---

## 1. Overview & Architecture Advantages

- **Target OS:** Windows 10 (`1809+`) and Windows 11 (`x86_64-pc-windows-msvc`).
- **100% Offline & Ephemeral Staging:** Zero network access and zero HTTP image fetching. Local files stay reference-only; clipboard/browser non-file drops materialize locally in `%LOCALAPPDATA%\Floater\TempDrop\` with `24h` TTL and `500 MB` LRU cleanup.
- **Non-Focus-Stealing (`WS_EX_NOACTIVATE`):** Uses a `WS_POPUP` layered topmost tool window (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), returns `MA_NOACTIVATE` on `WM_MOUSEACTIVATE`, and reveals with `SWP_NOACTIVATE | SWP_SHOWWINDOW` so Explorer or your browser never loses selection mid-drag.
- **Pure Rust + Pure-CPU Rendering:** Built directly on `windows` (`0.58.0`), `tiny-skia`, `fontdue`, and `png` (`CreateDIBSection` + `UpdateLayeredWindow`). No Electron, WebView2, or D3D11/DXGI GPU device setup.
- **Minimal Memory Footprint (`< 30 MB` Ceiling):** When hidden, `Renderer::release_buffers()` frees the `tiny-skia::Pixmap`, `CpuSurface` DIB bitmap, and glyph cache and calls `SetProcessWorkingSetSize`.

## 2. Key Features (v1.1)

- **Instant Global Hotkeys:**
  - **`Win + \`:** Shows or hides the shelf near the cursor (`MOD_NOREPEAT`, safe during active Explorer drags).
  - **`Win + Shift + \`:** Pastes the highest-priority supported item directly from the Windows clipboard and reveals the shelf non-activatingly if hidden.
- **Default-On Cursor Shake (`WH_MOUSE_LL`, `VK_LBUTTON`-Gated):**
  - Shake the cursor while holding left-click (`>= 3` directional reversals within `450 ms`, scaled by system DPI) to summon the shelf near the cursor without using the keyboard.
  - Zero heap allocations, I/O, or COM inside the hook callback; automatically tears down `MouseHookThread` when **Shake to Show** is toggled off.
  - Main-thread suppression checks `SHQueryUserNotificationState` (fullscreen/game suppression) and per-app `excluded_apps`.
- **Non-File Drop & Clipboard Intake (`TempDrop`):**
  - Accepts `CF_HDROP` local/UNC files and folders, `"PNG"` raw images (`<= 50 MB`), `CF_DIBV5`/`CF_DIB` bitmaps (`<= 24 MB` raw buffer, `4096×4096` max axis, streamed row-by-row to PNG on a dedicated background worker), offline `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` streams (`<= 50 MB/item`, `<= 100 MB` total), `CFSTR_INETURLW`, and `CF_UNICODETEXT`.
  - Deduplicates both local paths (case-insensitive) and non-file content (64-bit FNV-1a content hash) with a `500 ms` row highlight.
- **Format-Isolated Outbound Drag-Out:**
  - **Single Text / URL (`"Text"` mode, default):** Advertises `CF_UNICODETEXT` (and `CFSTR_INETURLW` for URLs) without `CF_HDROP` so chat/editor targets paste inline instead of attaching `.txt` files.
  - **Pre-Drag `"Text"` / `"File"` Toggle:** Flip a single text/URL row to `"File"` to materialize `.txt`/`.url` and send via `CF_HDROP`.
  - **Batches, Images & `TempDrop` Protection:** Materializes batches to `TempDrop` (`snippet-*.txt`, `link-*.url`, `image-*.png`) and locks outbound `SHDoDragDrop` to `DROPEFFECT_COPY` only whenever non-local items are present (`Shift` for `Move` applies strictly to `LocalPath`-only batches).
- **`TempDrop` Janitor (`24h` TTL / `500 MB` LRU / Manual Clear):**
  - Sweeps expired (`> 24 hours`) and excess (`> 500 MB` oldest-first) files on startup and hourly while pinning active shelf items and skipping locked browser uploads.
  - **Clear Temp Cache** in the tray removes active temp/pending items (preserving `LocalPath` rows) and clears unlocked files on disk.
- **Mixed-DPI & `Keep-Open` Mode:** `PerMonitorV2` scaling across monitors, Dropover-style `220×220` Pure Square default with a toggleable `300×308` Expandable List (`5` visible rows with virtualized scrolling up to `MAX_STAGED_ITEMS = 5000`), and `TaskbarCreated` tray recovery.

## 3. User Guide

### Basic Workflow
1. Launch `floater.exe` — Floater runs quietly in the Windows system tray (the tooltip dynamically reflects active hotkeys, hidden staged item counts, and `Shake: Off` state).
2. **Summon While Dragging:** Drag files from Explorer or images/text/links from a browser and either **shake the cursor** (`VK_LBUTTON` held) or press **`Win + \`**.
3. **Stage from Clipboard:** Click the bottom **`Paste`** pill, press **`Win + Shift + \`**, or choose **Add from Clipboard** in the tray menu. If the clipboard is empty or unsupported, the square briefly shows `"Clipboard empty"`; while bitmap PNG encoding runs in the background, it shows `"Preparing..."` with an animated progress pill and a **`Cancel`** button.
4. **Adjust Single Text/URL Mode (Optional):** If the shelf holds 1 text snippet or URL, click the **`Text`** / **`File`** pill before dragging to switch between inline paste and file drop.
5. **Drag Out:** Click and drag inside the center **list/drop body** to deliver to Explorer, browsers, or chat apps (`Esc` or right-click cancels). Non-local or mixed batches display a subtle `Copy only` indicator.

### Shelf Views & Card Controls
- **Pure Square Mode (`220×220`, default):** Frameless Dark Navy-Slate Glass card (`r = 24 px`) with top-left `×` (Hide), top-right `Pin` (`Keep-Open`), conditional `≡` (Expand to list when `>= 1` item is staged), divider-free top drag region, center drop/stacked-icon drag-out zone, and contextual bottom pill buttons (`Paste`, `Cancel`, `Text`/`File` + `Clear`, or `Paste` + `Clear`).
- **Expanded List Mode (`300×308`, `r = 22 px`):** Shows up to `5` scrollable rows with per-item `×` remove buttons, collapse-to-square toggle, `Paste`/`Cancel`, and `Clear` (auto-collapsing back to Pure Square when empty).

### System Tray Menu (Right-Click)
| Menu Item | Action |
| :--- | :--- |
| **Show Shelf** / **Hide Shelf** | Toggles shelf visibility using the last clamped screen position. |
| **Add from Clipboard** | Extracts clipboard payload onto the shelf (revealing it if hidden). |
| **Keep-Open** | Checks/unchecks `Keep-Open` mode and saves to `settings.json`. |
| **Shake to Show** | Dynamically enables/disables the `WH_MOUSE_LL` cursor shake hook and saves to `settings.json`. |
| **Start with Windows** | Registers/unregisters `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Floater` for automatic login launch. |
| **Clear Shelf** | Shown when items are staged; clears all entries from the shelf. |
| **Clear Temp Cache** | Removes active `TempDrop` / pending rows (preserving local files) and deletes unlocked cached files. |
| **Reset Shelf Position** | Clears saved coordinates and centers the shelf inside the active monitor's work area (`rcWork`). |
| **Open Settings** | Creates `%LOCALAPPDATA%\Floater\settings.json` if missing and opens it. |
| **Reload Settings** | Reloads hotkeys, `keep_open`, `shake_enabled`, `excluded_apps`, and updates the tray shortcut tooltip live. |
| **Open TempDrop Folder** | Opens `%LOCALAPPDATA%\Floater\TempDrop\` in File Explorer. |
| **Open Log Folder** | Opens `%LOCALAPPDATA%\Floater\logs\` in File Explorer. |
| **Exit** | Saves preferences safely, stops background threads, revokes OLE drag-drop, and exits. |

## 4. Configuration (`settings.json`)

Preferences live at `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`, backward-compatible with v1 configs via serde defaults):

```json
{
  "schema_version": 1,
  "keep_open": false,
  "shake_enabled": true,
  "excluded_apps": [],
  "hotkey": {
    "modifiers": ["Win"],
    "vk": "VK_OEM_5"
  },
  "paste_hotkey": {
    "modifiers": ["Win", "Shift"],
    "vk": "VK_OEM_5"
  },
  "last_position": {
    "x": 100,
    "y": 100,
    "monitor_dpi": 96
  }
}
```

- **`excluded_apps`:** List of process names (e.g. `["valorant.exe", "photoshop.exe"]`), normalized to lowercase `.exe` basenames, where cursor shake is suppressed when focused.
- **`hotkey` / `paste_hotkey`:** Case-insensitive modifiers (`"Win"`, `"Alt"`, `"Ctrl"`, `"Shift"`) + `vk` (`"A"`–`"Z"`, `"0"`–`"9"`, `"F1"`–`"F12"`, `"Space"`, `"Tab"`, `"Insert"`, `"Delete"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"`, `"VK_OEM_1"`–`"VK_OEM_8"`). Non-function keys require at least one modifier.

## 5. Download, Install & Build from Source

### Download & Install (Windows 10/11)

Download the latest release assets from [GitHub Releases](https://github.com/zulvanavito/floater/releases):

- **NSIS Installer (Recommended for personal use):** `floater-vX.Y.Z-windows-x64-setup.exe`
  - Installs per-user into `%LOCALAPPDATA%\Programs\Floater` without Admin/UAC prompts (avoiding UIPI elevation issues), creates a Start Menu shortcut, offers optional Desktop shortcut and **Start with Windows** components, cleanly closes any running instance during upgrade/uninstall, and preserves `%LOCALAPPDATA%\Floater\settings.json`.
- **MSI Installer (Windows Installer):** `floater-vX.Y.Z-windows-x64.msi`
  - Standard per-user 64-bit Windows Installer package (`msiexec /i ...`) for scripted/IT deployment, cleanly closing running instances and cleaning up startup entries on full uninstall.
- **Portable:** `floater-vX.Y.Z-windows-x64.zip` or standalone `floater-vX.Y.Z-windows-x64.exe` (accompanied by `SHA256SUMS.txt` for integrity verification).

### Build from Source

#### Prerequisites
- Windows 10/11 (`x64`)
- [Rust toolchain](https://rustup.rs/) (`edition = "2021"`)
- Visual Studio Build Tools (MSVC `link.exe`) + Windows 10/11 SDK (`rc.exe`)
- *(Optional, for packaging Windows installers)* [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`) and [WiX Toolset v3.14](https://github.com/wixtoolset/wix3/releases/tag/wix3141rtm) (`candle.exe` / `light.exe`)

#### Build & Verify Commands
```powershell
git clone https://github.com/zulvanavito/floater.git
cd floater
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```
Output executable: `target\release\floater.exe` (`lto = true`, `codegen-units = 1`, `opt-level = "s"`, `strip = true`).

To build both local Windows installers (`dist\floater-v<version>-windows-x64-setup.exe` and `dist\floater-v<version>-windows-x64.msi`):
```powershell
pwsh -File scripts/build-installer.ps1 -Target all
```
*(You can also pass `-Target nsis` or `-Target msi` to build a single installer format.)*

To run automatically on startup, enable **Start with Windows** during NSIS setup or right-click Floater's tray icon and toggle **Start with Windows** (copy portable `floater.exe` to a permanent folder first so the registered path stays fixed). Automated CI and tagged Windows x64 GitHub Releases (`-setup.exe`, `.msi`, `.exe`, `.zip`, and `SHA256SUMS.txt`) run via `.github/workflows/ci.yml` and `.github/workflows/release.yml`.

## 6. Code Architecture

- **`src/core/` (Pure Rust, zero Win32 imports):** `model.rs` (`ShelfItemKind`, `TextDragMode`, `format_batch_summary`, FNV-1a keys), `layout.rs` (`ShelfViewMode` `CompactSquare`/`ExpandedList`, `LayoutQuery`, `HitTarget`, DPI geometry), `settings.rs` (`SettingsV1`, `HotkeyConfig::display_label`, `shake_enabled`/`excluded_apps`/`paste_hotkey`), and `state.rs` (`OutgoingDragGuard`, `DeferredCmd`, `PulseKind`, `format_tray_tooltip`).
- **`src/render/` (Pure-CPU Rendering):** `mod.rs` (Dark Navy-Slate Glass + Cyan–Royal Blue card, cloud silhouette, stacked icons, `"Preparing..."` progress pill, `"Text"`/`"File"` chip, `SHDRAGIMAGE`), `icons.rs` (`48×48` Shell icon LRU, rotated stacked draw, synthetic vector badges), `text.rs` (`fontdue` `segoeui.ttf`), `surface.rs` (`CreateDIBSection` + `UpdateLayeredWindow`).
- **`src/platform/` (Win32 / COM / OLE):** `autostart.rs` (`HKCU\...\Run` startup registration), `mouse_hook.rs` (`WH_MOUSE_LL` thread + fullscreen/exclusion guards), `temp_drop.rs` (streaming `png` encoder + `24h` TTL / `500 MB` LRU janitor), `hotkey.rs`, `tray.rs`, `ole_drop.rs` (drop & clipboard extraction), `ole_drag.rs` (split `IDataObject`), `metadata.rs`, `lifecycle.rs`, and `window.rs`.

Detailed specifications live in [docs/designs/floater-v1.md](docs/designs/floater-v1.md) and [docs/designs/floater-v1.1.md](docs/designs/floater-v1.1.md).

## 7. Troubleshooting & Limitations

- **Logs (`%LOCALAPPDATA%\Floater\logs\floater.log`):** Capped rolling logs (`2 × 512 KB`) capture hook registration, throttled shake suppressions, inbound drop/clipboard format selection, `TempDrop` evictions, encode errors, and panics.
- **Windows UIPI (Administrator Windows):** Windows blocks `WH_MOUSE_LL` drag events and OLE drag-and-drop from elevated apps into unelevated (`asInvoker`) Floater; use `Win + \` / tray controls in elevated contexts.
- **Planned for Future Versions (v1.2+):** Multi-shelf support, NTFS `FileIdInfo` path healing after same-volume moves under `Keep-Open`, full Unicode/CJK/Emoji shaping fallback, and optional edge docking.
