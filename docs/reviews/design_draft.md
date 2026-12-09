# Floater v1: Native Windows Floating Drag-and-Drop Shelf

*   **Author:** Zulvan Avito
*   **Status:** Draft
*   **Date:** 2026-12-09

--------------------------------------------------------------------------------

## Overview

Floater v1 is a native Windows 10 and Windows 11 desktop utility built in Pure Rust using the official Microsoft `windows` crate. It provides a single, temporary, non-focus-stealing floating shelf that sits in the background and lets users collect local file and folder references from multiple places before dragging the entire batch out in one step.

The first version targets personal daily productivity while keeping a clean baseline for potential public Windows distribution. It runs 100% offline, avoids browser-based UI runtimes and GPU swapchains to stay within a `< 20–30 MB` RAM ceiling, and relies on native Win32 windowing and OLE drag-and-drop behavior.

## The Problem

Collecting files from several Windows locations—such as separate File Explorer directories, browser download folders, and screenshot folders—for a single upload, chat attachment, email, or folder cleanup currently requires repetitive manual steps:

*   Repeatedly switching between windows with `Alt+Tab` while holding a mouse drag or starting multiple separate uploads.
*   Opening side-by-side File Explorer windows or creating disposable staging folders on the Desktop that must be cleaned up manually afterward.
*   Relying on Windows Clipboard History (`Win+V`), which stores text and image clips one by one and cannot collect local file or folder path references incrementally for batch drag-and-drop into web forms or desktop apps.

Existing cross-platform floating utilities typically bundle web runtimes or heavy GPU rendering stacks that increase background memory usage and interfere with Windows focus and drag semantics. Floater v1 addresses this by holding path references in memory inside a lightweight Win32 floating card that stays out of the way until summoned and never steals focus from the active window.

## Goals

*   **Incremental Local Reference Staging:** Stage local files and folders (`CF_HDROP`) dropped across multiple batches into a single temporary shelf without copying bytes on disk, then deliver the full batch in one outbound drag-and-drop operation.
*   **Strict Resource and Latency Ceiling:** Stay below `20–30 MB` RAM (targeting `< 12 MB` while idle in the system tray and `< 20 MB` while the shelf is visible) by rendering on the CPU and releasing pixel buffers when hidden, with zero UI cold-start lag when summoned.
*   **Non-Focus-Stealing Interaction (`WS_EX_NOACTIVATE`):** Keep the foreground application active when the shelf opens, receives drops, or initiates drags, with separate hit regions for moving the shelf window and dragging staged items out.
*   **Safe Outbound Delivery (`Copy` Default + `Shift`-`Move`):** Default outbound drags to `DROPEFFECT_COPY` so staged items remain safe for repeated drops when `Keep-Open` is enabled, while supporting `Shift` for `DROPEFFECT_MOVE` with post-move path validation and zero source-side file deletion by Floater.
*   **Conflict-Free Mid-Drag Summoning:** Summon or hide the shelf at a cursor-relative offset using `Win + \` (rebindable via `%LOCALAPPDATA%\Floater\settings.json`, `schema_version: 1`) or the system tray icon, avoiding OLE drag-modifier collisions (`Ctrl`/`Shift`/`Alt`) and Windows Aero Snap zones.
*   **Windows 10/11 Multi-Monitor and Mixed-DPI Accuracy:** Scale crisply across mixed-DPI displays (`PerMonitorV2`), clamp coordinates within the active monitor's work area (`rcWork`), stay 100% offline, and write bounded local diagnostic logs for background reliability.

## Non-Goals

*   **Heavy UI Runtimes or GPU Stacks:** No Electron, WebView2, Tauri, GPU-backed Rust UI toolkits (`egui`/`eframe`, default GPU `slint`), or hardware-accelerated Direct2D (`D3D11`/`DXGI`).
*   **Non-File Materialization and Virtual Streams:** No temporary disk staging (`TempDrop`) or 24-hour TTL management for text snippets, URLs, clipboard/browser images, or shell virtual streams (`CFSTR_FILEDESCRIPTORW` / `CFSTR_FILECONTENTS`) in v1 (deferred to v1.1+).
*   **Hover Edge Triggers and Global Mouse Hooks:** No corner/edge hover triggers, no full-edge Aero Snap strips, no native `IDropTarget` registration on the System Tray icon, and no `WH_MOUSE_LL` shake gesture hook in v1 (deferred/excluded).
*   **Cross-Privilege UIPI Drags:** No support for dragging items from elevated (Administrator) processes into an unelevated Floater instance.
*   **Advanced Shelf and File-Action Features:** No persistent shelf contents across restarts, multi-shelf management, screen-edge docking, full-resolution image thumbnails, partial multi-select drag-out, recursive directory size calculation, cloud sharing, OCR, image resizing, PDF stitching, ZIP creation, custom scripts, folder monitoring, or built-in screenshot capture.

## Open Questions

All open questions from Step 2 were resolved by the author and incorporated into `Technical Plan (Architecture)` below: CPU glyph rasterization via `fontdue` into the `tiny-skia` buffer (`IDWriteBitmapRenderTarget` reserved only as a future fallback for full Unicode/CJK/Emoji shaping), case-insensitive duplicate path ignore with a brief row highlight, `GetFileAttributesExW` pruning for moved files under `Keep-Open` (deferring NTFS `OpenFileById` healing to v1.1+), and `320 px` / `36 px` / `44 px` / `6`-row card geometry at 96 DPI.

## Critical User Journeys (CUJs)

### CUJ 1: Incremental Multi-Folder Staging and Single-Batch Copy Delivery

*   **Given:** Floater is running in the system tray with `Keep-Open` disabled and an empty shelf.
*   **When:** The user presses `Win + \` (or clicks the tray icon) to show the shelf, drags `report.pdf` from `D:\Work` onto the shelf, switches to `C:\Users\Name\Downloads`, drags `chart.png` and an `Assets` folder onto the same shelf, and then drags from the shelf item-list grip into a browser file-upload drop zone or a target Explorer folder.
*   **Then:** The foreground Explorer and browser windows never lose focus while dropping onto the shelf; the shelf displays system file icons, filenames, and file sizes (or `"Folder"` for directories); outbound drag defaults to `DROPEFFECT_COPY` with a native drag ghost preview; and upon drop completion, the shelf clears its staged references and hides back to the tray.

### CUJ 2: Mid-Drag Summoning via Global Hotkey Without Focus Theft

*   **Given:** The shelf is hidden and the user is actively holding the left mouse button in File Explorer dragging `invoice.pdf`.
*   **When:** The user presses `Win + \` while still holding the left mouse button, then nudges the cursor onto the newly appeared floating card and releases the mouse button.
*   **Then:** The shelf appears immediately (`< 2 ms` paint, zero cold-start delay) at a safe cursor-relative offset clamped inside the cursor monitor's work area (`MONITORINFO::rcWork`) without stealing foreground focus or altering Explorer's OLE modifier keys (`Ctrl`/`Shift`/`Alt`), accepts `invoice.pdf` as a `CF_HDROP` path reference, and stays visible for additional drops.

### CUJ 3: Intentional File Reorganization via `Shift`-Move and `Keep-Open` Protection

*   **Given:** The user has staged three files onto the shelf and enabled the `Keep-Open` toggle in the shelf header (or tray menu).
*   **When:** The user drags the batch from the shelf grip into a destination Explorer folder on the same drive while holding `Shift`, and later repeats a drag-out of remaining items (or cancels a subsequent drag with `Esc`).
*   **Then:** Holding `Shift` triggers `DROPEFFECT_MOVE` in Explorer without Floater deleting files itself; because `Keep-Open` is active, Floater checks `CFSTR_PERFORMEDDROPEFFECT` / `pdwEffect` and validates remaining paths via `GetFileAttributesExW` so any moved files are pruned and never passed as broken paths on the next drag; cancelling with `Esc` leaves all staged items intact.

### CUJ 4: Multi-Monitor Mixed-DPI Summoning and Display Disconnect Recovery

*   **Given:** The user has a primary monitor at 100% DPI and a secondary monitor at 175% DPI, and last closed Floater while it sat near the edge of the secondary monitor (`settings.json` stores the last position).
*   **When:** The user moves the cursor to the 175% monitor and presses `Win + \`, or later unplugs the secondary monitor and launches/summons Floater on the single remaining 100% monitor.
*   **Then:** Floater applies `PerMonitorV2` scaling before showing the window so icons, fonts, and card dimensions render at native sharpness without a size jump, and clamps saved coordinates against `MonitorFromPoint` / `MONITORINFO::rcWork` so the shelf never spawns off-screen or behind the taskbar.

### CUJ 5: Shelf Item Management and Background Operational Resilience

*   **Given:** Floater is running with two staged files on the visible shelf.
*   **When:** The user drags the shelf header bar to reposition it, removes one item with its row `Remove` button (or clears all with `Clear All`), attempts to drop non-file browser text onto the shelf, or restarts `explorer.exe` while another app already claims `Win + \`.
*   **Then:** Dragging the header moves the window without triggering `SHDoDragDrop`; non-`CF_HDROP` drops show `DROPEFFECT_NONE` no-drop feedback without corrupting staged items; `TaskbarCreated` automatically restores the system tray icon; and a `RegisterHotKey` conflict surfaces an explicit tray notification while recording diagnostics in `%LOCALAPPDATA%\Floater\logs\`.

## Technical Plan (Architecture)

### 1. Three-Layer Component Architecture

Floater v1 separates application state and pixel layout from `unsafe` Win32/COM FFI boundaries and CPU surface compositing:

```text
+-----------------------------------------------------------------------------+
|                         Win32 STA Main Thread (WndProc)                     |
|                                                                             |
|  [Triggers]                       [OLE Inbound]                             |
|  - HotkeyManager (Win + \)        - OleDropTarget (#[implement(IDropTarget)])|
|  - TrayController (NotifyIcon)      * checks is_dragging_out & CF_HDROP      |
|  - SingleInstanceMutex              * DragQueryFileW -> GetFullPathNameW     |
+---------------+-------------------------------+-----------------------------+
                |                               |
                v                               v
+-----------------------------------------------------------------------------+
|                    Safe Core Domain (Zero Win32 Imports)                    |
|                                                                             |
|  - ShelfStateMachine (Hidden | VisibleIdle | IncomingDragOver |             |
|                       WindowMoving | OutgoingDrag) + DeferredCmdQueue       |
|  - ShelfModel (Vec<ShelfItem>, case-insensitive dedup, highlight timers)    |
|  - LayoutEngine (320x36/44/6-row virtual scroll, hit-test regions)          |
|  - SettingsV1 (%LOCALAPPDATA%\Floater\settings.json, schema_version: 1)     |
+---------------+-------------------------------+-----------------------------+
                |                               |
                v                               v
+-------------------------------+   +-----------------------------------------+
|   Pure-CPU Renderer (0 GPU)   |   |        OLE Outbound (SHDoDragDrop)      |
|                               |   |                                         |
|  - tiny-skia Pixmap           |   |  - Arc<[PathBuf]> immutable snapshot    |
|  - fontdue (segoeui.ttf)      |   |  - FloaterDataObject (IDataObject +     |
|  - IconCache (SHGFI_USEFILE-  |   |    IEnumFORMATETC + SetData store)     |
|    ATTRIBUTES -> GetDIBits -> |   |  - CF_HDROP + CFSTR_PREFERREDDROPEFFECT |
|    DestroyIcon; ARGB cache)   |   |    (DROPEFFECT_COPY default)            |
|  - CpuSurface (CreateDIB-     |   |  - CLSID_DragDropHelper drag preview    |
|    Section + UpdateLayered-   |   |  - FloaterDropSource (IDropSource)      |
|    Window; freed when Hidden) |   |  - Post-Move GetFileAttributesExW prune |
+-------------------------------+   +-----------------------------------------+
```

1.  **Safe Core Domain (100% Safe Rust, Zero Win32 Imports):**
    *   `ShelfModel`: holds the ordered list of staged `ShelfItem` entries, performs case-insensitive deduplication, manages row duplicate-highlight timestamps, and tracks `scroll_offset`.
    *   `ShelfStateMachine`: enforces valid UI and drag transitions (`Hidden`, `VisibleIdle`, `IncomingDragOver`, `WindowMoving`, `OutgoingDrag`) and queues re-entrant commands while `OutgoingDrag` is in flight.
    *   `LayoutEngine`: computes DPI-scaled hit rectangles (`header_move`, `btn_keep_open`, `btn_clear`, `btn_hide`, `list_body`, per-row `btn_remove`) and visible row indices for virtualized scrolling.
    *   `SettingsV1`: reads and writes `%LOCALAPPDATA%\Floater\settings.json`.
2.  **Win32/COM Platform Shell (Contained `unsafe` via `windows` Crate):**
    *   `SingleInstanceMutex`: enforces one running process via `CreateMutexW` (`Local\FloaterSingleInstance`).
    *   `AppWindow`: owns the single `WS_POPUP` `HWND`, handles `WndProc`, DPI scaling (`PerMonitorV2`), `WM_MOUSEACTIVATE -> MA_NOACTIVATE`, window dragging, and `WM_MOUSEWHEEL` hover scrolling.
    *   `TrayController` & `HotkeyManager`: manage `Shell_NotifyIconW`, `TaskbarCreated` recovery, tray menu commands, and `RegisterHotKey`.
    *   `OleDropTarget`, `FloaterDataObject`, `FloaterDropSource`: implement COM drag-in and multi-folder drag-out interfaces via `#[implement(...)]`.
    *   `FileMetadata`: wraps `GetFullPathNameW`, `CompareStringOrdinal`, and non-hydrating `GetFileAttributesExW` checks.
    *   `Diagnostics`: initializes `tracing` + `tracing-appender`, panic crash logging, and `K32GetProcessMemoryInfo` working-set reporting.
3.  **Pure-CPU Rendering Subsystem:**
    *   `CpuSurface`: allocates a 32-bit premultiplied BGRA `CreateDIBSection` and presents via `UpdateLayeredWindow` (`AC_SRC_ALPHA`).
    *   `tiny-skia`: renders the floating card body, rounded corners, drop-hover outline, duplicate-row highlight, and buttons into a CPU `Pixmap`.
    *   `fontdue`: loads `C:\Windows\Fonts\segoeui.ttf` (with a basic fallback font / replacement glyph for unsupported code points) and rasterizes glyphs directly into the premultiplied `tiny-skia` buffer. Avoids standard GDI `DrawTextW`, which overwrites the 32-bit alpha channel with `0` and makes text invisible under `UpdateLayeredWindow`. Full complex-script/CJK/Emoji shaping via CPU DirectWrite (`IDWriteBitmapRenderTarget` without `D3D11`/`D2D1`) remains a future fallback if `fontdue` coverage proves insufficient.
    *   `IconCache`: extracts system icons via `SHGetFileInfoW` (`SHGFI_USEFILEATTRIBUTES | SHGFI_ICON`) passing `FILE_ATTRIBUTE_DIRECTORY` when `is_dir == true` and `FILE_ATTRIBUTE_NORMAL` when `is_dir == false`, immediately converts the `HICON` pixels to a premultiplied ARGB sprite via `GetDIBits`, and calls `DestroyIcon` right away. Sprites are cached in plain Rust memory keyed by `(lowercase_ext, is_dir, dpi)` so zero live `HICON` handles accumulate.

### 2. Data Model, State Machine & Re-Entrancy Guards

#### `ShelfItem` Structure
*   `display_name: String` — file or directory basename shown in the row.
*   `raw_path: PathBuf` — full path passed to `CF_HDROP` on drag-out.
*   `normalized_key: String` — path normalized via `GetFullPathNameW` (without opening file handles, preventing OneDrive placeholder hydration unlike `std::fs::canonicalize`) and compared case-insensitively via `CompareStringOrdinal` (`bIgnoreCase = TRUE`).
*   `is_dir: bool` — directory flag from `GetFileAttributesExW`.
*   `size_bytes: Option<u64>` — O(1) file size from `WIN32_FILE_ATTRIBUTE_DATA` (`None` for directories, formatted as `"Folder"`).
*   `icon_key: (String, bool)` — `(lowercase_ext, is_dir)` key into `IconCache`.
*   `highlight_until: Option<Instant>` — ~500 ms highlight timer activated when an already-staged path is dropped again.

#### `ShelfStateMachine` & Re-Entrancy Rules
*   `Hidden`: window is not visible; pixel buffer (`CreateDIBSection` / `Pixmap`) is freed; `HWND`, `RegisterDragDrop`, hotkey, and tray icon stay active.
*   `VisibleIdle`: window is visible (`SWP_NOACTIVATE | SWP_SHOWWINDOW`) and painted at target monitor DPI.
*   `IncomingDragOver`: external OLE drag hovers over the shelf (`IDropTarget::DragEnter`/`DragOver`); card renders active drop border highlight.
*   `WindowMoving`: user holds left mouse button in the header bar (`SetCapture`) and moves the window via `SetWindowPos`.
*   `OutgoingDrag`: `SHDoDragDrop` is executing a nested modal message loop on the STA thread.
    *   **Re-Entrancy Guard (`is_dragging_out`):** While in `OutgoingDrag`, `IDropTarget::DragEnter` returns `DROPEFFECT_NONE` to block self-drops.
    *   **Immutable Snapshot:** Before calling `SHDoDragDrop`, active paths are cloned into an `Arc<[PathBuf]>` owned by `FloaterDataObject`.
    *   **Deferred Command Queue:** Any `WM_HOTKEY`, tray `Clear Shelf`, or `Exit` message arriving inside `SHDoDragDrop`'s modal loop is appended to a `VecDeque<DeferredCmd>` and applied strictly after `SHDoDragDrop` returns, preventing state mutation or `DestroyWindow` while COM pointers remain on the stack.

#### `SettingsV1` Schema (`%LOCALAPPDATA%\Floater\settings.json`)
Shelf contents remain strictly ephemeral in RAM and are never written to disk. Only preferences persist, and disk writes are committed atomically (write-to-temp-and-rename) only when a header drag ends (`WM_LBUTTONUP` / `ReleaseCapture` / `WM_CAPTURECHANGED`), when `Keep-Open` is toggled, or on `WM_DESTROY`—never on individual `WM_MOUSEMOVE` events:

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

### 3. Windowing, Focus (`WS_EX_NOACTIVATE`), Mixed-DPI & Geometry

*   **Process DPI Awareness:** Application manifest and startup call set `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`.
*   **Non-Activating Window:** Single `HWND` created with `WS_POPUP` and extended styles `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`. `WM_MOUSEACTIVATE` always returns `MA_NOACTIVATE`, and `ShowWindow` / `SetWindowPos` always pass `SWP_NOACTIVATE`.
*   **Logical Geometry (96 DPI Baseline, Scaled by `dpi / 96.0`):**
    *   **Card Width:** `320 px` fixed.
    *   **Header Bar:** `36 px` height. Left/center region acts as the window-move drag handle (`SetCapture` + `WM_MOUSEMOVE` -> `SetWindowPos`); right side holds clickable controls for `Keep-Open` toggle, `Clear All`, and `Hide` (`×`).
    *   **Item Rows:** `44 px` height per row showing system icon sprite, truncated filename, formatted size (or `"Folder"`), and a right-aligned per-row `Remove` button.
    *   **Viewport & Virtual Scroll:** Maximum `6` visible rows (`264 px` list area height; `4 px` top/bottom outer padding -> `308 px` max card height). When empty, the card displays a compact drop prompt. When `items.len() > 6`, only rows intersecting `[scroll_offset, scroll_offset + viewport_height]` are painted, and `WM_MOUSEWHEEL` scrolls the list whenever the cursor sits over the shelf even while the window is inactive.
*   **Monitor Resolution, Clamping & `WM_DPICHANGED`:**
    *   Before revealing the shelf, query `MonitorFromPoint` + `GetDpiForMonitor` + `GetMonitorInfoW` (`rcWork`).
    *   On hotkey summon, spawn at a cursor-relative offset (`+16 px` X/Y at target DPI) clamped inside `rcWork`, paint at the target DPI first, and reveal in one atomic `SetWindowPos(..., HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW)` call.
    *   On tray toggle or restart restore, clamp `settings.last_position` inside the nearest valid `rcWork` so disconnected monitors never place the shelf off-screen.
    *   On `WM_DPICHANGED`, adopt the OS-provided `lParam` `RECT`, update the scale factor, clear DPI-specific `IconCache` entries, and repaint.

### 4. CPU Rendering Pipeline & Memory Budget

*   **Event-Driven Dirty Paint:** No continuous frame loop runs. `paint_if_dirty()` executes only on state transitions (drop-in, drag-hover, scroll, button hover/click, ~500 ms highlight expiry timer, `WM_DPICHANGED`, or show).
*   **Compositing Steps:**
    1.  Render rounded card container, borders, hover outlines, duplicate-row highlights, and button glyphs into `tiny-skia::Pixmap`.
    2.  Composite cached premultiplied ARGB sprites from `IconCache`.
    3.  Rasterize labels using `fontdue` (glyph bitmaps cached per `(char, px_size)`) with premultiplied alpha blending directly into the `Pixmap`.
    4.  Convert RGBA bytes into premultiplied BGRA inside the 32-bit `CreateDIBSection` buffer and invoke `UpdateLayeredWindow` (`ULW_ALPHA`, `AC_SRC_ALPHA`).
*   **Memory Budget Targets:** Transitioning to `Hidden` drops the `CreateDIBSection` and `Pixmap` allocations immediately. Expected working set is `~2–12 MB` idle in the tray and `~12–20 MB` while the shelf is visible, staying within the `< 20–30 MB` ceiling.

### 5. Native OLE Drag-and-Drop Protocol

*   **STA Initialization:** `OleInitialize(None)` runs on the main UI thread before window creation or `RegisterDragDrop(hwnd, &drop_target)`.
*   **Inbound (`OleDropTarget`):**
    *   `DragEnter` / `DragOver`: reject with `DROPEFFECT_NONE` if `is_dragging_out` is true or `QueryGetData` finds no `CF_HDROP`; otherwise return `DROPEFFECT_COPY` and enable the drop-hover border.
    *   `Drop`: extract UTF-16 paths via `DragQueryFileW`, release `STGMEDIUM` via `ReleaseStgMedium`, normalize with `GetFullPathNameW`, check duplicates via `CompareStringOrdinal`, trigger the ~500 ms highlight on existing matches, read non-hydrating metadata via `GetFileAttributesExW` (skipping paths that fail attribute lookup), and insert new `ShelfItem`s.
*   **Outbound (`FloaterDataObject` + `SHDoDragDrop`):**
    *   **Why Custom `FloaterDataObject` Instead of `SHCreateDataObject`:** `SHCreateDataObject` takes a single parent folder PIDL and relative child item IDs, which fails when batching files from multiple folders or different drives (`D:\Work\a.pdf` + `C:\Downloads\b.png`). Floater implements `#[implement(IDataObject)]` + `IEnumFORMATETC` directly:
        1.  `CF_HDROP`: allocates `GMEM_MOVEABLE | GMEM_ZEROINIT` `HGLOBAL` containing a `DROPFILES` header (`fWide = TRUE`) and double-null-terminated full UTF-16 paths.
        2.  `CFSTR_PREFERREDDROPEFFECT`: returns a 4-byte `DWORD` set to `DROPEFFECT_COPY` so Windows Explorer and other targets default to Copy unless overridden.
        3.  `SetData` Dynamic Format Store: stores `(FORMATETC, STGMEDIUM)` entries written by `CLSID_DragDropHelper` (`IDragSourceHelper::InitializeFromBitmap` for native drag ghost previews) and by targets reporting `CFSTR_PERFORMEDDROPEFFECT` / `CFSTR_LOGICALPERFORMEDDROPEFFECT`.
    *   **Execution & Post-Drop Rules:** Triggered via `DragDetect` on the list body/grip (excluding row `Remove` buttons), calling `SHDoDragDrop(hwnd, &data_object, Some(&drop_source), DROPEFFECT_COPY | DROPEFFECT_MOVE, &mut effect)`. `FloaterDropSource` (`#[implement(IDropSource)]`) cancels on `Esc`/right-click and completes on left-button release. Floater never deletes source files itself.
    *   **State Transitions:**
        *   `DRAGDROP_S_CANCEL` or `effect == DROPEFFECT_NONE`: keep staged items and remain visible.
        *   Successful drop with `Keep-Open == false`: clear all staged items and transition to `Hidden` (releasing pixel buffers).
        *   Successful drop with `Keep-Open == true`: inspect `CFSTR_PERFORMEDDROPEFFECT` / `effect`; if `DROPEFFECT_MOVE` occurred (as well as before any subsequent show or `SHDoDragDrop`), validate each staged path via `GetFileAttributesExW` and prune any moved/missing paths.

### 6. Process Lifecycle, Hotkey, Tray & Diagnostics

*   **Single-Instance & Recovery:** `CreateMutexW(None, false, w!("Local\\FloaterSingleInstance"))` blocks duplicate processes; launching a second instance sends a registered window message to summon the active instance and exits. Listening for `RegisterWindowMessageW("TaskbarCreated")` re-registers `Shell_NotifyIconW` if `explorer.exe` restarts.
*   **Global Hotkey (`Win + \`):** Calls `RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, MOD_WIN | MOD_NOREPEAT, VK_OEM_5)` (or user-configured binding from `settings.json`, documenting `VK_OEM_5` layout variance on non-US keyboards). If registration returns `ERROR_HOTKEY_ALREADY_REGISTERED`, Floater displays a tray balloon warning and logs the conflict while keeping tray controls usable.
*   **System Tray Menu & Shutdown:** Left-click toggles shelf visibility; right-click calls `SetForegroundWindow(hwnd)` before `TrackPopupMenu` (`Show/Hide Shelf`, `Keep-Open`, `Clear Shelf`, `Open Settings`, `Reload Settings`, `Open Log Folder`, `Exit`). `Open Settings` creates `%LOCALAPPDATA%\Floater\settings.json` with defaults if missing and opens it via `ShellExecuteW`; `Reload Settings` re-parses `settings.json`, validates `schema_version: 1`, updates `Keep-Open`, and re-registers the global hotkey (preserving the prior working binding on parse failure and showing a tray balloon alert on `ERROR_HOTKEY_ALREADY_REGISTERED` or parse error). On `WM_DESTROY`, Floater persists any pending settings change and executes `RevokeDragDrop`, `UnregisterHotKey`, `Shell_NotifyIconW(NIM_DELETE)`, and `OleUninitialize`.
*   **Headless Diagnostics (`#![windows_subsystem = "windows"]`):** Configures `tracing` + `tracing-appender` with bounded rolling log files in `%LOCALAPPDATA%\Floater\logs\`, registers a `std::panic::set_hook` crash writer capturing panic context and `GetLastError()`, and logs working-set memory checks via `K32GetProcessMemoryInfo`.
*   **UIPI Boundary:** Windows User Interface Privilege Isolation blocks OLE drag-and-drop and global hotkeys from elevated (Administrator) windows into an unelevated Floater process; elevated sources are unsupported in v1.

## Alternatives Considered

### Alternative A: Web-Based Desktop Frameworks (Electron, Tauri, WebView2)

*   **Pros:** Fast HTML/CSS layout iteration, built-in text/image rendering, and prebuilt cross-platform UI widgets.
*   **Cons:** Bundles or attaches a browser runtime (WebView2/Chromium) that routinely consumes `80–200+ MB` RAM, adds cold-start lag when initializing the UI, and complicates direct Win32 `WS_EX_NOACTIVATE` focus suppression and native OLE `SHDoDragDrop` nested loops.
*   **Reason for Rejection:** Rejected by author: violates the `< 20–30 MB` RAM ceiling, introduces UI startup lag, and interferes with direct Win32 `WndProc` and OLE ownership.

### Alternative B: GPU-Backed Rust UI Toolkits (`egui`/`eframe`, Default GPU `slint`)

*   **Pros:** Pure Rust developer ergonomics, built-in scrolling/buttons, and DPI-aware widget layout without manual rectangle hit-testing.
*   **Cons:** Initializing D3D12, Vulkan, OpenGL, or Skia GPU backends allocates `40–100+ MB` of driver and swapchain memory, and external event loops (`winit`) take ownership of window message handling in ways that conflict with `WS_EX_NOACTIVATE` and blocking OLE `DoDragDrop` loops.
*   **Reason for Rejection:** Rejected by author: violates the `< 20–30 MB` RAM constraint and removes direct control over Win32 `WndProc` and COM/OLE re-entrancy.

### Alternative C: Hardware-Accelerated Direct2D (`ID2D1DeviceContext` / `D3D11` / `DXGI`)

*   **Pros:** Native Windows anti-aliased vector graphics, hardware-accelerated scrolling, and built-in DirectWrite typography.
*   **Cons:** Pulling in `d3d11.dll`, `dxgi.dll`, `dcomp.dll`, and vendor GPU user-mode drivers adds `35–80+ MB` to the process working set, wakes discrete laptop GPUs, and forces either `100–300 ms` device teardown/recreation lag on hide or permanent GPU RAM residency while idle in the tray.
*   **Reason for Rejection:** Rejected by author following Goldfish review: breaks the `< 20–30 MB` working-set budget and adds unnecessary device-loss (`DXGI_ERROR_DEVICE_REMOVED`) recovery complexity.

### Alternative D: Plain Win32 GDI Controls & Standard GDI `DrawTextW` on Layered Windows

*   **Pros:** Lowest baseline dependency weight, built-in `ListBox`/`ListView` scrolling, and direct `DrawIconEx` support.
*   **Cons:** Standard GDI `DrawTextW` writes `0` into the alpha byte of 32-bit `CreateDIBSection` pixels, causing text to disappear under `UpdateLayeredWindow` (`AC_SRC_ALPHA`), while standard Win32 child controls do not provide uniform per-pixel alpha rounded cards across both Windows 10 and Windows 11.
*   **Reason for Rejection:** Rejected by author in favor of `CreateDIBSection` + `tiny-skia` + `fontdue` + `UpdateLayeredWindow`: pure CPU `tiny-skia` + `fontdue` produces consistent premultiplied ARGB output with zero GPU overhead. CPU DirectWrite (`IDWriteBitmapRenderTarget` without `D3D11`/`D2D1`) remains an optional future fallback if full Unicode/CJK/Emoji shaping is required.

### Alternative E: Shell-Provided `SHCreateDataObject` for Outbound Drag-and-Drop

*   **Pros:** Built-in Windows Shell `IDataObject` implementation with automatic `IDragSourceHelper` support.
*   **Cons:** `SHCreateDataObject` takes a single parent folder `PIDL` plus single-level child item IDs; it cannot represent staged files gathered from multiple directories or different drives (`D:\Work\a.pdf` + `C:\Downloads\b.png`) in one batch.
*   **Reason for Rejection:** Rejected during technical architecture design: replaced by a custom `#[implement(IDataObject)]` (`FloaterDataObject`) with `CF_HDROP`, `CFSTR_PREFERREDDROPEFFECT`, and dynamic `SetData` storage paired with `SHDoDragDrop` and `CLSID_DragDropHelper`.

### Alternative F: Non-File Item Materialization (`TempDrop` + 24-Hour TTL) in v1

*   **Pros:** Lets users stage copied text snippets, URLs, and browser/clipboard images alongside local files on the same shelf.
*   **Cons:** Windows Clipboard History (`Win+V`) already handles single text and image clips. Adding non-file drops in v1 introduces multi-format `IDataObject` negotiation conflicts (Chromium/Electron apps like Slack and Discord prioritize `CF_HDROP` over `CF_UNICODETEXT` and attach `.txt` files instead of pasting text), `.url` rejection on web uploaders, virtual stream (`CFSTR_FILEDESCRIPTORW`) complexity, raw `CF_DIB` RAM bloat, and a 24-hour `%LOCALAPPDATA%\Floater\TempDrop\` cleanup janitor.
*   **Reason for Rejection:** Deferred by author to v1.1: keeps v1 focused on proving the core `CF_HDROP` multi-folder file-staging loop without temp-disk lifecycle complexity or format collisions.

### Alternative G: System Tray `IDropTarget`, Corner/Edge Hover Zones, and `WH_MOUSE_LL` Shake Gesture in v1

*   **Pros:** One-handed drag-in summoning without pressing a keyboard shortcut while holding the mouse button.
*   **Cons:** System tray icons (`Shell_NotifyIconW`) belong to `explorer.exe` and cannot register `IDropTarget`. Full-edge strips collide with Windows Aero Snap and multi-monitor cursor transitions, while corner hover zones risk click stealing, CPU polling wakeups, and fullscreen game interference. `WH_MOUSE_LL` global hooks risk input lag (`LowLevelHooksTimeout`), antivirus/anti-cheat heuristics, and silent failure across UIPI privilege boundaries.
*   **Reason for Rejection:** System tray `IDropTarget` and full-edge strips rejected by author as technically incompatible with Windows Shell/Snap; corner hover zones and `WH_MOUSE_LL` shake gesture deferred by author to v1.1+.

### Alternative H: Bare `F9` Single-Key Global Hotkey

*   **Pros:** Single-key press without holding modifiers while dragging with the mouse.
*   **Cons:** `RegisterHotKey` intercepts `F9` globally across every running application at all times, hijacking breakpoint toggles in IDEs (VS Code, Visual Studio) and formula recalculation in Excel.
*   **Reason for Rejection:** Rejected by author: replaced by rebindable `Win + \` (`MOD_WIN | MOD_NOREPEAT` + `VK_OEM_5`), which avoids both OLE drag modifiers (`Ctrl`/`Shift`/`Alt`) and standard IDE/office single-key shortcuts.

### Alternative I: Same-Drive `Move` Default & NTFS `OpenFileById` Path Healing in v1

*   **Pros:** Matches File Explorer's habit of moving files on the same volume without holding `Shift`, and automatically repairs staged paths after a same-volume move.
*   **Cons:** Under `Keep-Open` or repeated drops to different targets, defaulting to `DROPEFFECT_MOVE` risks relocating original source files unexpectedly and leaving dangling paths on the shelf; NTFS 128-bit `FileIdInfo` / `OpenFileById` tracking adds volume-handle and filesystem complexity.
*   **Reason for Rejection:** Default `Move` rejected by author in favor of `DROPEFFECT_COPY` default with `Shift` for `DROPEFFECT_MOVE`; NTFS `OpenFileById` path healing deferred by author to v1.1+ in favor of `GetFileAttributesExW` pruning in v1.

### Alternative J: Zero-Config Stateless v1 (No `settings.json`)

*   **Pros:** Eliminates file I/O, JSON parsing dependencies, and schema migration handling.
*   **Cons:** Forces users to re-enable `Keep-Open` on every restart, prevents changing `Win + \` on non-US keyboard layouts or when another application claims the default shortcut, and loses window placement memory.
*   **Reason for Rejection:** Rejected by author in favor of `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`) with debounced atomic writes for user preferences while keeping staged shelf items ephemeral.

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **Security & Privacy:**
    *   Runs 100% offline with zero network sockets, zero accounts, zero telemetry, and zero remote URL fetching.
    *   Floater never invokes `DeleteFile` on staged user files; file moves happen strictly through the target application's shell drop handler.
    *   Respects Windows UIPI privilege isolation boundaries and does not attempt privilege elevation or cross-integrity hook injection.
    *   Persists only non-sensitive UI preferences in `%LOCALAPPDATA%\Floater\settings.json`; staged item lists stay in memory only (error diagnostics in `%LOCALAPPDATA%\Floater\logs\` may record failing path strings).
*   **Performance & Latency:**
    *   Hard working-set ceiling of `< 20–30 MB` RAM (targeting `< 12 MB` idle in the system tray with pixel buffers released and `< 20 MB` while the shelf is visible).
    *   Event-driven CPU painting (`< 2 ms` repaint on state changes, `~0%` idle CPU usage, zero continuous animation loops).
    *   Non-blocking O(1) metadata lookups (`GetFileAttributesExW` and `SHGFI_USEFILEATTRIBUTES`) that never hydrate OneDrive Files On-Demand placeholders or perform recursive directory scans.
    *   Zero retained live `HICON` handles (`DestroyIcon` called immediately after ARGB sprite extraction), virtualized row rendering above `6` items, and debounced atomic `settings.json` writes committed only on drag completion (`ReleaseCapture`), `Keep-Open` toggle, or `WM_DESTROY`.
*   **Reliability & Recoverability:**
    *   Single-instance enforcement via `Local\FloaterSingleInstance` named mutex.
    *   Automatic system tray recovery on `TaskbarCreated` after `explorer.exe` restarts.
    *   Explicit user alerts on `ERROR_HOTKEY_ALREADY_REGISTERED` and invalid `settings.json` reloads while preserving the previous working hotkey binding.
    *   Bounded rolling log files in `%LOCALAPPDATA%\Floater\logs\` plus a `std::panic::set_hook` crash writer and `K32GetProcessMemoryInfo` working-set logging.

--------------------------------------------------------------------------------

### Additional Resources

*   Concept and Goldfish brainstorm brief: `./concepts_brief.md`

### Future Improvements

*   **Non-File Materialization (v1.1+):** Temporary disk staging (`TempDrop` with 24-hour TTL cleanup) for text snippets, URLs, clipboard/browser images, and virtual shell streams (`CFSTR_FILEDESCRIPTORW` / `CFSTR_FILECONTENTS`) with target-aware `IDataObject` format separation.
*   **Additional Activation Triggers (v1.1+):** Optional delayed corner/edge hover sensor avoiding Aero Snap and monitor seams, and optional `WH_MOUSE_LL` shake detection with per-app exclusions.
*   **NTFS File-ID Path Healing (v1.1+):** Same-volume 128-bit `FileIdInfo` / `OpenFileById` resolution to update staged paths automatically after `Shift`-`Move` under `Keep-Open`.
*   **Full Unicode/CJK/Emoji Shaping:** Optional fallback to CPU DirectWrite (`IDWriteBitmapRenderTarget` without `D3D11`/`D2D1`) if `fontdue` glyph coverage proves limiting for international filenames.
*   **Power-User Shelf Capabilities:** Multi-shelf support, edge docking, full-resolution image thumbnails, partial multi-select drag-out, and optional session persistence.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Target Files to Create/Modify

#### 1. `./.gitignore` (Create)
*   **Type / Scope:** Git Ignore Configuration
*   **Proposed Changes:** Ignore Rust build outputs (`target/`), Windows debug symbol files (`*.pdb`), and local runtime logs or user configuration artifacts so repository status stays clean during builds and local testing.

#### 2. `./Cargo.toml` (Create)
*   **Type / Scope:** Rust Package Manifest
*   **Proposed Changes:** Define package `floater` (Rust 2021/2024 edition) with pinned runtime crates: `windows` (enabling `Win32_Foundation`, `Win32_System_Com`, `Win32_System_Ole`, `Win32_System_SystemServices`, `Win32_System_Memory`, `Win32_System_Threading`, `Win32_System_ProcessStatus`, `Win32_UI_WindowsAndMessaging`, `Win32_UI_Shell`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_HiDpi`, `Win32_Graphics_Gdi`, `Win32_Storage_FileSystem`, `Win32_Globalization`, and `implement`), `windows-core`, `tiny-skia`, `fontdue`, `serde` (with `derive`), `serde_json`, `tracing`, `tracing-subscriber`, and `tracing-appender`. Declare `embed-resource` under `[build-dependencies]` and set `[profile.release]` to `lto = true`, `codegen-units = 1`, `opt-level = "s"` (or `"z"`), and `strip = true` to minimize binary size and resident memory.

#### 3. `./build.rs` (Create)
*   **Type / Scope:** Cargo Build Script
*   **Proposed Changes:** Invoke `embed_resource::compile("./assets/floater.rc", embed_resource::NONE)` on Windows targets and emit `cargo:rerun-if-changed` directives for `./assets/floater.rc`, `./assets/floater.manifest`, and `./assets/floater.ico` so the compiled binary embeds the DPI manifest and icon with zero external runtime asset dependencies.

#### 4. `./assets/floater.manifest` (Create)
*   **Type / Scope:** Win32 Application Manifest
*   **Proposed Changes:** Declare `<dpiAwareness>PerMonitorV2</dpiAwareness>` (plus `<dpiAware>true/pm</dpiAware>` fallback), Windows 10 and Windows 11 `<supportedOS>` compatibility GUIDs, and `<requestedExecutionLevel level="asInvoker" uiAccess="false"/>` so Windows scales per monitor without virtualization blur and runs unelevated.

#### 5. `./assets/floater.rc` (Create)
*   **Type / Scope:** Win32 Resource Script
*   **Proposed Changes:** Embed `./assets/floater.manifest` as `RT_MANIFEST` (`1 24 "floater.manifest"`) and `./assets/floater.ico` as icon resource ID `101` (`101 ICON "floater.ico"`) for taskbar, File Explorer, and `Shell_NotifyIconW` loading.

#### 6. `./assets/floater.ico` (Create)
*   **Type / Scope:** Binary Icon Resource
*   **Proposed Changes:** Provide a multi-resolution `.ico` container (`16x16`, `24x24`, `32x32`, and `48x48` 32-bit ARGB frames) so the system tray icon stays sharp across `96` to `192+` DPI taskbars.

#### 7. `./src/main.rs` (Create)
*   **Type / Scope:** Application Entry Point (`#![windows_subsystem = "windows"]`)
*   **Proposed Changes:** Sequence startup and teardown on the STA thread: initialize `platform::lifecycle::Diagnostics` (rolling logs + panic hook), acquire `SingleInstanceMutex` (waking the existing instance and exiting if already running), enforce `PerMonitorV2` DPI awareness, load `SettingsV1`, call `OleInitialize(None)`, construct `AppWindow`, `TrayController`, and `HotkeyManager`, run the `GetMessageW` / `TranslateMessage` / `DispatchMessageW` loop, and perform ordered cleanup (`RevokeDragDrop`, `UnregisterHotKey`, `Shell_NotifyIconW(NIM_DELETE)`, final `SettingsV1` flush, and `OleUninitialize`).

#### 8. `./src/core/mod.rs` (Create)
*   **Type / Scope:** Safe Core Domain Module Root
*   **Proposed Changes:** Export `model`, `state`, `layout`, and `settings` submodules with zero `windows` crate imports so all core invariants remain unit-testable in pure Rust.

#### 9. `./src/core/model.rs` (Create)
*   **Type / Scope:** Shelf Item Collection & Deduplication Logic
*   **Proposed Changes:** Define `ShelfItem { display_name, raw_path, normalized_key, is_dir, size_bytes, icon_key, highlight_until }`, `DropResult { Added(usize), Duplicate(usize) }`, and `ShelfModel`. Implement `add_item` (case-insensitive `normalized_key` lookup; appends new entries or refreshes `highlight_until = now + 500ms` on duplicate), `remove_at(index)`, `clear()`, `prune_missing(exists_fn: impl Fn(&Path) -> bool)` (injectable predicate for unit tests and `GetFileAttributesExW` checks in production), `clamp_scroll`, and `format_size_bytes` (`"Folder"` when `is_dir`, else human-readable `"B"` / `"KB"` / `"MB"` / `"GB"`).

#### 10. `./src/core/state.rs` (Create)
*   **Type / Scope:** Shelf State Machine & Re-Entrancy Queue
*   **Proposed Changes:** Define `ShelfState` (`Hidden`, `VisibleIdle`, `IncomingDragOver`, `WindowMoving`, `OutgoingDrag`), `DeferredCmd` (`ToggleVisibility`, `ShowAtCursor`, `ClearAll`, `ReloadSettings`, `Exit`), and `ShelfStateMachine`. Provide `is_dragging_out() -> bool`, `begin_outgoing_drag()`, `end_outgoing_drag() -> Vec<DeferredCmd>`, and `enqueue_or_run(cmd)` so any hotkey, tray clear, or exit event arriving inside `SHDoDragDrop`'s nested modal loop is deferred safely until the stack unwinds.

#### 11. `./src/core/layout.rs` (Create)
*   **Type / Scope:** DPI-Scaled Card Geometry, Hit-Testing & Work-Area Clamping
*   **Proposed Changes:** Define `RectF`, `HitTarget` (`HeaderMove`, `KeepOpenBtn`, `ClearAllBtn`, `HideBtn`, `RowRemove(usize)`, `ListBody`, `None`), and `LayoutEngine` using 96-DPI baseline constants (`CARD_WIDTH = 320.0`, `HEADER_HEIGHT = 36.0`, `ROW_HEIGHT = 44.0`, `MAX_VISIBLE_ROWS = 6`, `OUTER_PADDING = 4.0`). Implement `card_size(item_count, dpi)`, `visible_row_range(scroll_offset, item_count)` for virtualized rendering, `hit_test(x, y, scroll_offset, item_count, dpi)`, and `clamp_to_work_area(card_px, desired_pos, rc_work)` so the shelf never spawns off-screen or behind the taskbar.

#### 12. `./src/core/settings.rs` (Create)
*   **Type / Scope:** Versioned Preference Serialization
*   **Proposed Changes:** Define `SettingsV1 { schema_version: u32, keep_open: bool, hotkey: HotkeyConfig, last_position: Option<WindowPosition> }`, `HotkeyConfig` (default `modifiers: ["Win"]`, `vk: "VK_OEM_5"`), and `WindowPosition { x: i32, y: i32, monitor_dpi: u32 }`. Implement `load_or_default(path)` (validating `schema_version == 1` and reporting parse errors without overwriting the file), `ensure_file_exists(path)` (for `Open Settings`), and `save_atomic(path)` (writing `settings.json.tmp` then renaming over `settings.json`, called strictly on drag completion `ReleaseCapture`, `Keep-Open` toggle, or `WM_DESTROY`).

#### 13. `./src/render/mod.rs` (Create)
*   **Type / Scope:** Pure-CPU Shelf Renderer Coordinator
*   **Proposed Changes:** Define `Renderer` managing a `dirty: bool` flag, `tiny_skia::Pixmap`, `FontRenderer`, `IconCache`, and `CpuSurface`. Implement `paint_if_dirty(...)` to draw the rounded card background, drop-hover border, duplicate-row highlight, header controls (`Keep-Open`, `Clear All`, `Hide`), virtualized visible rows (icon sprite + truncated text + size/`"Folder"` + `Remove` button), or empty-state prompt, copy premultiplied RGBA into `CpuSurface`, and push `UpdateLayeredWindow`. Provide `release_buffers()` to free `Pixmap` and `CpuSurface` when transitioning to `Hidden`.

#### 14. `./src/render/text.rs` (Create)
*   **Type / Scope:** Pure-Rust CPU Glyph Rasterizer (`fontdue`)
*   **Proposed Changes:** Define `FontRenderer` loading `C:\Windows\Fonts\segoeui.ttf` (with a basic fallback font or replacement glyph for missing code points) into `fontdue::Font`. Cache rasterized alpha bitmaps by `(char, px_size)` in a bounded map, measure text width for ellipsis truncation inside `320 px` rows, and blend glyphs with premultiplied alpha directly onto `tiny-skia::Pixmap` (avoiding GDI `DrawTextW` alpha-zero corruption).

#### 15. `./src/render/icons.rs` (Create)
*   **Type / Scope:** Non-Leaking System File Icon Sprite Cache
*   **Proposed Changes:** Define `IconCache` mapping `(lowercase_ext: String, is_dir: bool, dpi: u32)` to premultiplied ARGB `Vec<u8>` sprites. On cache miss, invoke `SHGetFileInfoW(..., SHGFI_USEFILEATTRIBUTES | SHGFI_ICON)` with `FILE_ATTRIBUTE_DIRECTORY` when `is_dir == true` and `FILE_ATTRIBUTE_NORMAL` when `is_dir == false`, extract 32-bit pixels via `GetIconInfo` + `GetDIBits` (supporting 32-bit ARGB icons and legacy `hbmMask` alpha fallback), and immediately release GDI/User handles via `DeleteObject` + `DestroyIcon` so zero `HICON` handles remain live. Implement `invalidate_for_dpi(dpi)` on `WM_DPICHANGED`.

#### 16. `./src/render/surface.rs` (Create)
*   **Type / Scope:** Layered `CreateDIBSection` Surface
*   **Proposed Changes:** Define `CpuSurface` allocating a top-down 32-bit premultiplied BGRA `CreateDIBSection` paired with a memory `HDC` (`CreateCompatibleDC` / `SelectObject`). Implement `present(hwnd, pos, size, rgba_pixels)` converting RGBA to premultiplied BGRA and calling `UpdateLayeredWindow` with `AC_SRC_ALPHA` and `ULW_ALPHA`, plus `Drop` cleanup releasing the `HBITMAP` and `HDC`.

#### 17. `./src/platform/mod.rs` (Create)
*   **Type / Scope:** Win32/COM Platform Layer Root
*   **Proposed Changes:** Export `lifecycle`, `metadata`, `hotkey`, `tray`, `ole_drop`, `ole_drag`, and `window` submodules encapsulating all `unsafe` FFI and COM calls behind safe Rust interfaces.

#### 18. `./src/platform/lifecycle.rs` (Create)
*   **Type / Scope:** Single-Instance Mutex & Offline Diagnostics
*   **Proposed Changes:** Implement `SingleInstanceMutex` (`CreateMutexW` for `Local\FloaterSingleInstance`; when `ERROR_ALREADY_EXISTS`, locate existing `HWND` and post `RegisterWindowMessageW("FloaterWakeExisting")`). Implement `Diagnostics` setting up `tracing` + `tracing-appender` bounded rolling logs in `%LOCALAPPDATA%\Floater\logs\`, a `std::panic::set_hook` crash writer recording panic messages plus `GetLastError()`, and `log_working_set_memory()` calling `K32GetProcessMemoryInfo`.

#### 19. `./src/platform/metadata.rs` (Create)
*   **Type / Scope:** Non-Hydrating Path Normalization & File Attributes
*   **Proposed Changes:** Provide `normalize_path(path)` using `GetFullPathNameW` (without opening file handles, preventing OneDrive placeholder hydration), `paths_equal_ci(a, b)` using `CompareStringOrdinal` (`bIgnoreCase = TRUE`), `query_file_metadata(path) -> Option<(bool, Option<u64>)>` using `GetFileAttributesExW`, and `path_exists_no_hydrate(path) -> bool` for post-Move pruning.

#### 20. `./src/platform/hotkey.rs` (Create)
*   **Type / Scope:** Global Hotkey Registration & Reload Handling
*   **Proposed Changes:** Implement `HotkeyManager` translating `HotkeyConfig` (`MOD_WIN | MOD_NOREPEAT`, `VK_OEM_5`, plus user-configured bindings) into `RegisterHotKey` / `UnregisterHotKey`. Detect `ERROR_HOTKEY_ALREADY_REGISTERED` (`1409`) to return a typed conflict error for tray balloon alerts, and implement `reload(new_cfg)` so an invalid or conflicting new binding preserves the previous active hotkey until resolved.

#### 21. `./src/platform/tray.rs` (Create)
*   **Type / Scope:** System Tray Controller & Context Menu
*   **Proposed Changes:** Implement `TrayController` wrapping `Shell_NotifyIconW` (`NIM_ADD`, `NIM_MODIFY`, `NIM_DELETE`, and `NIF_INFO` balloon notifications for hotkey/settings errors) plus `RegisterWindowMessageW("TaskbarCreated")` re-registration. Handle left-click visibility toggling and right-click `SetForegroundWindow` + `TrackPopupMenu` exposing `Show/Hide Shelf`, checkable `Keep-Open`, `Clear Shelf`, `Open Settings` (calling `SettingsV1::ensure_file_exists` then `ShellExecuteW`), `Reload Settings`, `Open Log Folder` (`ShellExecuteW`), and `Exit`.

#### 22. `./src/platform/ole_drop.rs` (Create)
*   **Type / Scope:** Inbound OLE `IDropTarget` Implementation
*   **Proposed Changes:** Implement `OleDropTarget` via `windows_core::implement(IDropTarget)`. In `DragEnter`/`DragOver`, check `is_dragging_out` and `QueryGetData(CF_HDROP)` to return `DROPEFFECT_NONE` or `DROPEFFECT_COPY` and toggle the drop-hover border. In `Drop`, read UTF-16 paths with `DragQueryFileW`, call `ReleaseStgMedium`, pass extracted paths to the shelf window handler, and return `S_OK`.

#### 23. `./src/platform/ole_drag.rs` (Create)
*   **Type / Scope:** Outbound Multi-Folder `IDataObject`, `IDropSource` & `SHDoDragDrop`
*   **Proposed Changes:** Implement `FloaterDataObject` (`#[implement(IDataObject)]`), `FloaterEnumFormatEtc` (`#[implement(IEnumFORMATETC)]`), and `FloaterDropSource` (`#[implement(IDropSource)]`) over an `Arc<[PathBuf]>` snapshot. Serve `CF_HDROP` (`GMEM_MOVEABLE | GMEM_ZEROINIT` `DROPFILES` with `fWide = TRUE` and double-null UTF-16 multi-drive paths), `CFSTR_PREFERREDDROPEFFECT` (`DROPEFFECT_COPY`), and a `Vec<(FORMATETC, STGMEDIUM)>` `SetData` store for `CLSID_DragDropHelper` (`IDragSourceHelper::InitializeFromBitmap`) and `CFSTR_PERFORMEDDROPEFFECT` / `CFSTR_LOGICALPERFORMEDDROPEFFECT`. Expose `start_shelf_drag(hwnd, paths, drag_preview_bitmap)` calling `SHDoDragDrop(hwnd, ..., DROPEFFECT_COPY | DROPEFFECT_MOVE, &mut effect)` and returning the performed effect plus `DRAGDROP_S_DROP` vs `DRAGDROP_S_CANCEL`.

#### 24. `./src/platform/window.rs` (Create)
*   **Type / Scope:** Win32 `HWND`, `WndProc` & Mixed-DPI Window Controller
*   **Proposed Changes:** Create the single `WS_POPUP` `HWND` (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), register `OleDropTarget` via `RegisterDragDrop`, and route messages in `WndProc`: `WM_MOUSEACTIVATE -> MA_NOACTIVATE`; header `WM_LBUTTONDOWN` (`SetCapture` + `WM_MOUSEMOVE` `SetWindowPos`, committing `settings.last_position` only on `WM_LBUTTONUP` / `ReleaseCapture` / `WM_CAPTURECHANGED`); list `WM_LBUTTONDOWN` (`DragDetect` -> `start_shelf_drag` -> post-drop `Keep-Open` / `prune_missing` handling); button clicks (`Keep-Open`, `Clear All`, `Hide`, row `Remove`); `WM_MOUSEWHEEL` cursor-over scrolling; `WM_HOTKEY` (summoning at `+16 px` cursor-relative offset clamped to `rcWork` via atomic `SetWindowPos(..., SWP_NOACTIVATE | SWP_SHOWWINDOW)`); `WM_TIMER` for 500 ms duplicate-row highlight expiry; `WM_DPICHANGED` rect/cache updates; tray/wake/`TaskbarCreated` messages; and `WM_DESTROY` cleanup.

#### 25. `./tests/core_behavior.rs` (Create)
*   **Type / Scope:** Safe Core Domain Unit & Integration Test Suite
*   **Proposed Changes:** Test `ShelfModel` case-insensitive deduplication, duplicate highlight timestamps, single-item removal, `Clear All`, `"Folder"` vs byte formatting, and `prune_missing` with mock existence predicates; test `ShelfStateMachine` deferred command queuing during `OutgoingDrag`; test `LayoutEngine` mixed-DPI scaling (`96`, `120`, `168`, `192` DPI), hit-testing across header/body/row-remove regions, virtual scroll ranges above 6 rows, and `rcWork` clamping for disconnected monitors; and test `SettingsV1` JSON round-trips, `schema_version` validation, and rollback behavior on invalid JSON.

#### 26. `./README.md` (Create)
*   **Type / Scope:** Developer & User Documentation
*   **Proposed Changes:** Document Rust toolchain prerequisites and `cargo build --release` instructions, default `Win + \` hotkey and tray menu controls (`Open Settings`, `Reload Settings`), `%LOCALAPPDATA%\Floater\settings.json` schema, `%LOCALAPPDATA%\Floater\logs\` diagnostics path, and the Windows UIPI limitation for elevated source windows.

### Verification Plan

*   **Compilation/Build:** Run `cargo check --all-targets` and `cargo build --release`; inspect the compiled binary resources to verify the embedded `PerMonitorV2` manifest and multi-DPI `.ico` resource.
*   **Unit Tests:** Run `cargo test` covering all pure-Rust modules (`./src/core/*`) and `./tests/core_behavior.rs`.
*   **Static Analysis & Linting:** Run `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` with zero warnings allowed.
*   **Test Coverage Requirement:** Achieve `>= 85%` line/branch coverage across `./src/core/*` (verified via `cargo llvm-cov --lib` or equivalent coverage run on the platform-independent domain layer).
*   **E2E/Integration (Manual Windows 10 & Windows 11 Verification Checklist):**
    *   **RAM & GPU Isolation:** Measure Working Set via `K32GetProcessMemoryInfo` / Process Explorer (`< 12 MB` idle in tray, `< 20 MB` active with 20+ staged files); verify zero `d3d11.dll` or `dxgi.dll` modules loaded and zero GDI/User handle leaks (`HICON` count flat across 10 drop/clear cycles).
    *   **CUJ 1 (Multi-Folder Copy Delivery):** Drop files from `C:\` and `D:\` plus a directory (verifying `"Folder"` label and folder icon), drag the full shelf into File Explorer and Chrome `<input type="file">`, verify `DROPEFFECT_COPY` default, native drag ghost thumbnail, and auto-clear/hide when `Keep-Open` is OFF.
    *   **CUJ 2 (Mid-Drag `Win + \` & Focus Preservation):** Hold LMB dragging a file in Explorer, press `Win + \`, verify the shelf spawns offset inside `rcWork` without stealing foreground focus or altering Explorer `Ctrl`/`Shift`/`Alt` drag modifiers, and drop onto the shelf.
    *   **CUJ 3 (`Shift`-Move + `Keep-Open` Pruning):** Enable `Keep-Open`, drag staged files to a same-drive Explorer folder holding `Shift`, verify Explorer moves the files (and Floater never invokes `DeleteFile`), verify moved paths are pruned via `GetFileAttributesExW` before the next drag, and confirm `Esc` drag cancellation leaves all staged items intact.
    *   **CUJ 4 (Mixed-DPI & Monitor Disconnect):** Test `Win + \` summoning and window dragging across 100% and 175% DPI monitors without size jumps; simulate a disconnected secondary monitor in `settings.json` and confirm startup clamps the shelf inside the remaining monitor's `rcWork`.
    *   **CUJ 5 (Tray Settings, Recovery & Error States):** Verify `Open Settings` creates/opens `settings.json`, `Reload Settings` updates the hotkey (and keeps the prior binding on invalid JSON or `ERROR_HOTKEY_ALREADY_REGISTERED` balloon alert), `explorer.exe` restart triggers `TaskbarCreated` tray recovery, second-instance launch wakes the existing instance, non-`CF_HDROP` drops show `DROPEFFECT_NONE`, and dragging the header writes `settings.json` once on `ReleaseCapture` (zero writes during `WM_MOUSEMOVE`).

--------------------------------------------------------------------------------

*Drafted with EGM*
