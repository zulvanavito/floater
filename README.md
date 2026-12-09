<p align="center">
  <img src="assets/floater.png" alt="Floater Logo" width="96" />
</p>

<h1 align="center">Floater</h1>

<p align="center">
  A lightweight, 100% offline, native Windows 10/11 floating drag-and-drop shelf built in pure Rust.
</p>

---

**Floater** gives you a floating drop shelf that stays on top of your screen while you collect files and folders from different File Explorer windows, drives, or download folders. Instead of juggling side-by-side windows or cluttering your Desktop with temporary folders, gather everything in one place and drag the entire batch out at once into another folder, web upload form, chat, or email.

## 1. Overview & Architecture Advantages

- **Target OS:** Windows 10 (`1809+`) and Windows 11 (`x86_64-pc-windows-msvc`).
- **100% Offline & Ephemeral Staging:** Zero network access, zero accounts, and zero disk duplication of staged files—only file path references are held in memory while the shelf is active.
- **Non-Focus-Stealing (`WS_EX_NOACTIVATE`):** Uses a `WS_POPUP` layered topmost window (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), returns `MA_NOACTIVATE` on `WM_MOUSEACTIVATE`, and reveals with `SWP_NOACTIVATE | SWP_SHOWWINDOW` so File Explorer never loses selection or mid-drag focus.
- **Pure Rust + Pure-CPU Rendering:** Built directly on Microsoft's `windows` (`0.58.0`) crate, `tiny-skia`, and `fontdue` (`segoeui.ttf` lazy-loaded on first paint) presenting via `CreateDIBSection` + `UpdateLayeredWindow`. No Electron, WebView2, or D3D11/DXGI GPU device setup.
- **Minimal Memory Footprint:** When hidden, `Renderer::release_buffers()` frees the `tiny-skia::Pixmap`, `CpuSurface` DIB bitmap, and `fontdue` glyph cache and requests a process working-set trim (`SetProcessWorkingSetSize`). Measured on Windows 11 (`release` build):
  - **Binary size:** `~907 KB` (`929,280` bytes) with embedded manifest and multi-DPI icon.
  - **Idle in tray:** `~2.3 MB` Private Working Set (`~7.8 MB` total working set).
  - **Active shelf (staged files):** `~4.6 MB` Private Working Set (`~14.7 MB` total working set).

## 2. Key Features (v1)

- **Instant Hotkey Summon (`Win + \`):** Opens or hides the shelf near the cursor with `MOD_NOREPEAT`, avoiding OLE drag modifiers (`Ctrl`/`Shift`/`Alt`). Works mid-drag while holding the left mouse button in File Explorer.
- **System Tray Control & Resilience:** Left-click tray toggle, right-click context menu, automatic `TaskbarCreated` tray icon recovery if `explorer.exe` restarts, and named mutex (`Local\FloaterSingleInstance`) wake-on-relaunch (`FloaterWakeExisting`).
- **Reference-Only `CF_HDROP` Staging:**
  - Accepts local fixed/removable drive and UNC/network paths (up to `5,000` staged items per shelf).
  - Case-insensitive deduplication via normalized keys, triggering a `500 ms` highlight on duplicate drops.
  - Non-hydrating `GetFullPathNameW` + `GetFileAttributesExW` checks avoid triggering OneDrive Files On-Demand cloud downloads; slow UNC/remote metadata queries run on a background `MetadataWorker` thread.
- **Copy-by-Default Multi-Folder Drag-Out:** Custom COM `FloaterDataObject` (`IDataObject` + `IEnumFORMATETC`) and `FloaterDropSource` (`IDropSource`) deliver `CF_HDROP` batches across multiple folders/drives via `SHDoDragDrop`, with a translucent `240×44` Shell drag-ghost preview (`IDragSourceHelper`) and `DROPEFFECT_COPY` default (hold **`Shift`** for **`Move`**). Short `\\?\` paths (`<= 259` UTF-16 code units) automatically trim the extended prefix for compatibility with legacy drop targets.
- **`Keep-Open` Pin Mode & Auto-Pruning:** When **Pin** (`Keep-Open`) is off, the shelf clears and hides after a successful drop. When enabled, staged paths remain available for repeated drops; after a `Shift` move (`CFSTR_PERFORMEDDROPEFFECT` / `CFSTR_LOGICALPERFORMEDDROPEFFECT`), moved local paths are pruned via `GetFileAttributesExW`.
- **Virtualized Scroll viewport:** Displays up to `6` visible rows (`320 px` base card width) before enabling `WM_MOUSEWHEEL` scrolling (`1` row per `WHEEL_DELTA = 120`) with a proportional `4 px` scroll thumb.
- **Mixed-DPI & Monitor Clamping (`PerMonitorV2`):** Scales cleanly across monitors (`WM_DPICHANGED`, downsampling `48×48` LRU-cached Shell icons with zero retained `HICON` handles) and flips the `16 px` cursor spawn offset inward before clamping to `MONITORINFO::rcWork`.

## 3. User Guide

### Basic Workflow
1. Launch `floater.exe` — Floater starts quietly in the Windows system tray.
2. **Summon Mid-Drag or Idle:** Press **`Win + \`** (or left-click the tray icon) to toggle the shelf. Even while holding the left mouse button to drag files out of File Explorer, pressing `Win + \` spawns the shelf just outside the cursor inside the current monitor's work area.
3. **Stage Items:** Drop one or more files/folders onto the shelf card (`DROP` border highlights blue). Directories display `"Folder"`; pending remote files display `"—"` until resolved.
4. **Deliver Batch (`Drag-Out`):** Click and drag anywhere inside the **item list body** (outside the `×` row buttons) to drag all staged items out to File Explorer or a browser file input:
   - **Default drop:** **Copy** (`DROPEFFECT_COPY`) — preserves staged files cleanly.
   - **Hold `Shift` while dropping:** **Move** (`DROPEFFECT_MOVE`).
   - **Press `Esc` or right-click while dragging:** Cancels the drag and leaves all staged items intact.

### Window Zones & Card Controls
The shelf separates window movement from item drag-out:
- **Header Bar (`HeaderMove`):** Click and drag the top bar background to reposition the shelf anywhere on screen (position is saved once when dragging completes, on `WM_CAPTURECHANGED`).
  - **`Pin` / `Pinned`:** Toggles `Keep-Open` mode (keeps staged items open after dropping).
  - **Item-Count Badge:** Displays `"1 item"` / `"N items"` when non-empty.
  - **`Clear`:** Clears all staged items immediately.
  - **`×` (Header):** Hides the shelf and releases pixel buffers.
- **List Body (`ListBody`):** Initiates `SHDoDragDrop` via `DragDetect` over all staged items.
  - **Row `×` button:** Removes that single item from the shelf.
  - **Mouse wheel:** Scrolls vertically when more than `6` items are staged.

### System Tray Menu (Right-Click)
| Menu Item | Action |
| :--- | :--- |
| **Show Shelf** / **Hide Shelf** | Toggles shelf visibility using the last saved/clamped screen position. |
| **Keep-Open** | Checks/unchecks `Keep-Open` (`Pin`) mode and persists to `settings.json`. |
| **Clear Shelf** | Shown when items are staged; clears all staged entries. |
| **Open Settings** | Creates `%LOCALAPPDATA%\Floater\settings.json` with defaults if absent and opens it in your default editor. |
| **Reload Settings** | Re-parses `settings.json`, updates `keep_open` and global hotkey live (preserving the prior working hotkey if invalid or conflicted). |
| **Open Log Folder** | Opens `%LOCALAPPDATA%\Floater\logs\` in File Explorer. |
| **Exit** | Saves preferences safely, revokes OLE drag-drop, removes tray icon, and exits. |

## 4. Configuration (`settings.json`)

Preferences are stored in `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`). Staged items are never persisted to disk. Machine writes (header move completion, `Keep-Open` toggle, shutdown) perform a **read-modify-merge** so manual edits to `hotkey` on disk are preserved; if `settings.json` is malformed or has an unsupported `schema_version != 1`, Floater aborts writes to protect your file and alerts via a tray warning.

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

### Valid `hotkey.modifiers` and `hotkey.vk` Values (Case-Insensitive)

- **Minimum modifier rule:** Non-function keys require **at least one modifier** in `hotkey.modifiers`. Function keys `"F1"`–`"F12"` may use `[]` (no modifiers) or any modifier combination.

| Field | Accepted Values |
| :--- | :--- |
| `hotkey.modifiers` | `"Win"`, `"Alt"`, `"Ctrl"`, `"Shift"` |
| `hotkey.vk` (Alphanumeric) | `"A"`–`"Z"`, `"0"`–`"9"` |
| `hotkey.vk` (Function) | `"F1"`–`"F12"` |
| `hotkey.vk` (Navigation / Control) | `"Space"`, `"Tab"`, `"Insert"`, `"Delete"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"` |
| `hotkey.vk` (OEM Keys) | `"VK_OEM_1"` (`;:` US), `"VK_OEM_2"` (`/?` US), `"VK_OEM_3"` (`` `~ `` US), `"VK_OEM_4"` (`[{` US), `"VK_OEM_5"` (`\|` US, default), `"VK_OEM_6"` (`]}` US), `"VK_OEM_7"` (`'"` US), `"VK_OEM_8"` |

> **Layout note:** Physical key positions for `VK_OEM_1`–`VK_OEM_8` follow the active Windows keyboard layout and can differ on non-US keyboards.

### Applying Edits
1. Right-click the tray icon -> **Open Settings**.
2. Edit `hotkey` or `keep_open` and save `settings.json`.
3. Right-click the tray icon -> **Reload Settings**.

## 5. Installation, Build from Source & Windows Autostart

### Prerequisites
- Windows 10/11 (`x64`)
- [Rust toolchain](https://rustup.rs/) (`edition = "2021"`, tested with `rustc 1.99.1`)
- Visual Studio Build Tools (`C++ Desktop Development` / MSVC `link.exe`) + Windows 10/11 SDK (`rc.exe`)

### Build Release Binary
```powershell
git clone https://github.com/zulvanavito/floater.git
cd floater
cargo build --release
```
Output executable:
- `target\release\floater.exe` (compiled with `lto = true`, `codegen-units = 1`, `opt-level = "s"`, `strip = true`).

### Optional: Start Automatically with Windows (`shell:startup`)
1. Copy `target\release\floater.exe` to a permanent folder (e.g. `%LOCALAPPDATA%\Programs\Floater\floater.exe`).
2. Press `Win + R`, type `shell:startup`, and press `Enter`.
3. Create a Windows shortcut (`.lnk`) inside the Startup folder pointing to `floater.exe`.

## 6. Code Architecture & Directory Structure

Floater is organized into three strictly separated layers:

1. **`src/core/` (Pure Rust, Zero Win32 Imports):** Shelf collection & path prefix stripping (`model.rs`), drag re-entrancy guard & deferred command queue (`state.rs`), DPI-scaled geometry & `rcWork` clamping (`layout.rs`), and schema-validated config persistence (`settings.rs`).
2. **`src/render/` (Pure-CPU Rendering):** Rounded card, button, and `SHDRAGIMAGE` preview rendering (`mod.rs`), lazy-loaded `segoeui.ttf` glyph rasterization (`text.rs`), dynamic `GetDIBits` `48×48` Shell icon sprite LRU cache (`icons.rs`), and layered 32-bit DIB presentation (`surface.rs`).
3. **`src/platform/` (Win32 / COM / OLE Layer):** Single-instance mutex & rotating diagnostics (`lifecycle.rs`), non-hydrating local metadata & async UNC worker (`metadata.rs`), global hotkey lifecycle (`hotkey.rs`), system tray menu & notifications (`tray.rs`), inbound `IDropTarget` (`ole_drop.rs`), outbound multi-folder `IDataObject`/`IDropSource`/`SHDoDragDrop` (`ole_drag.rs`), and re-entrancy-safe `AppContext` `HWND` message routing (`window.rs`).

`build.rs` embeds `assets/floater.rc` (`assets/floater.manifest` for `PerMonitorV2` + `longPathAware` and multi-resolution `assets/floater.ico` for `16×16`, `24×24`, `32×32`, `48×48` icons; a deterministic placeholder `.ico` is generated only if missing).

```text
floater/
├── assets/
│   ├── floater.ico          # Multi-resolution Win32 icon (16, 24, 32, 48 px)
│   ├── floater.manifest     # PerMonitorV2, longPathAware, asInvoker manifest
│   ├── floater.png          # Transparent 256x256 app logo
│   └── floater.rc           # Win32 resource script (1 RT_MANIFEST, 101 ICON)
├── docs/
│   ├── designs/floater-v1.md
│   └── reviews/             # Architecture & design review artifacts
├── src/
│   ├── core/                # layout.rs, model.rs, settings.rs, state.rs, mod.rs
│   ├── platform/            # hotkey.rs, lifecycle.rs, metadata.rs, ole_drag.rs, ole_drop.rs, tray.rs, window.rs, mod.rs
│   ├── render/              # icons.rs, surface.rs, text.rs, mod.rs
│   ├── lib.rs               # Exports `pub mod core;` for unit/integration tests
│   └── main.rs              # STA entry point & Win32 message pump
├── tests/
│   └── core_behavior.rs     # Pure-Rust unit & integration test suite
├── build.rs                 # Embeds floater.rc via embed-resource
├── Cargo.toml
├── Cargo.lock
└── README.md
```

### Verification Commands
```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Further architectural design details are documented in [docs/designs/floater-v1.md](docs/designs/floater-v1.md).

## 7. Troubleshooting, Diagnostics & v1 Limitations

- **Logs & Crash Diagnostics (`%LOCALAPPDATA%\Floater\logs\`):** Floater writes bounded rotating logs (`floater.log` and `floater.log.1`, capped at `512 KB` each) plus panic hook traces with `GetLastError()` codes. Open them directly from the tray menu via **Open Log Folder**.
- **Hotkey Conflict Warning:** If another app already holds your configured shortcut, `RegisterHotKey` fails with `ERROR_HOTKEY_ALREADY_REGISTERED` (`1409`) and shows a tray warning balloon while keeping tray controls usable. Use **Open Settings** -> **Reload Settings** to switch keys.
- **Windows UIPI Restriction (Administrator Windows):** Floater runs unelevated (`asInvoker`). Windows User Interface Privilege Isolation (UIPI) blocks OLE drag-and-drop between elevated (Run as Administrator) source windows and unelevated Floater—Windows displays the OS no-drop cursor on elevated drags, even though pressing the global hotkey while an elevated window is focused will still summon the shelf.
- **Note on Dynamic Shell DLLs:** While Floater itself links zero GPU DLLs (`d3d11.dll`, `dxgi.dll`, `dcomp.dll`), Windows 11 Explorer/Shell icon providers for UWP apps and drag ghost helpers may load system UI/COM DLLs on demand during drag operations.

### Planned for Future Versions (v1.1+)
- Temporary disk staging (`TempDrop` with 24-hour TTL cleanup) for copied text snippets, URLs, and clipboard/browser images.
- Optional delayed corner/edge hover triggers and opt-in `WH_MOUSE_LL` shake detection.
- NTFS 128-bit `FileIdInfo` / `OpenFileById` path healing after same-volume moves under `Keep-Open`.
- Multi-shelf support, edge docking, full-resolution image thumbnails, partial item multi-select drag-out, and optional session persistence.
