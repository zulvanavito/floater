# Floater v1: Native Windows Floating Drag-and-Drop Shelf

*   **Author:** Zulvan Avito
*   **Status:** Proposed
*   **Date:** 2026-12-09

--------------------------------------------------------------------------------

## Overview

Floater v1 is a native Windows 10 and Windows 11 desktop utility built in Pure Rust using the official Microsoft `windows` crate. It provides a single, temporary, non-focus-stealing floating shelf that sits in the background and lets users collect local file and folder references from multiple places before dragging the entire batch out in one step.

The first version targets personal daily productivity while keeping a self-contained baseline (no machine-specific paths or external runtime dependencies) for potential public Windows distribution. It runs offline (no network sockets), avoids browser-based UI runtimes and GPU swapchains to stay below a `< 30 MB` hard RAM ceiling, and relies on native Win32 windowing and OLE drag-and-drop behavior.

## The Problem

Collecting files from several Windows locations—such as separate File Explorer directories, browser download folders, and screenshot folders—for a single upload, chat attachment, email, or folder cleanup currently requires repetitive manual steps:

*   Repeatedly switching between windows with `Alt+Tab` while holding a mouse drag or starting multiple separate uploads.
*   Opening side-by-side File Explorer windows or creating disposable staging folders on the Desktop that must be cleaned up manually afterward.
*   Relying on Windows Clipboard History (`Win+V`), which stores text and image clips one by one and cannot collect local file or folder path references incrementally for batch drag-and-drop into web forms or desktop apps.

Existing cross-platform floating utilities typically bundle web runtimes or heavy GPU rendering stacks that increase background memory usage and interfere with Windows focus and drag semantics. Floater v1 addresses this by holding path references in memory inside a lightweight Win32 floating card that remains hidden until summoned and never steals focus from the active window.

## Goals

*   **Incremental Local Reference Staging:** Stage local files and folders (`CF_HDROP`) dropped across multiple batches into a single temporary shelf without copying bytes on disk, then deliver the full batch in one outbound drag-and-drop operation.
*   **Strict Resource and Latency Ceiling:** Stay below a `< 30 MB` hard RAM ceiling (targeting `< 12 MB` while idle in the system tray and `< 20 MB` while the shelf is visible) by rendering on the CPU and releasing pixel buffers when hidden, targeting `< 2 ms` repaint latency by keeping the `HWND` resident.
*   **Non-Focus-Stealing Interaction (`WS_EX_NOACTIVATE`):** Keep the foreground application active when the shelf opens, receives drops, or initiates drags, with separate hit regions for moving the shelf window and dragging staged items out.
*   **Safe Outbound Delivery (`Copy` Default + `Shift`-`Move`):** Default outbound drags to `DROPEFFECT_COPY` so staged items remain safe for repeated drops when `Keep-Open` is enabled, while supporting `Shift` for `DROPEFFECT_MOVE` with post-move path validation and zero source-side file deletion by Floater.
*   **Conflict-Free Mid-Drag Summoning:** Summon or hide the shelf at a cursor-relative offset using `Win + \` (rebindable via `%LOCALAPPDATA%\Floater\settings.json`, `schema_version: 1`) or the system tray icon, avoiding OLE drag-modifier collisions (`Ctrl`/`Shift`/`Alt`) and Windows Aero Snap zones.
*   **Windows 10/11 Multi-Monitor and Mixed-DPI Accuracy:** Scale to the active monitor DPI (`PerMonitorV2`), clamp coordinates within the active monitor's work area (`rcWork`), run offline (no network sockets), and write bounded local diagnostic logs for background reliability.

## Non-Goals

*   **Heavy UI Runtimes or GPU Stacks:** No Electron, WebView2, Tauri, GPU-backed Rust UI toolkits (`egui`/`eframe`, default GPU `slint`), or hardware-accelerated Direct2D (`D3D11`/`DXGI`).
*   **Non-File Materialization and Virtual Streams:** No temporary disk staging folder (`TempDrop`) or 24-hour TTL management for text snippets, URLs, clipboard/browser images, or shell virtual streams (`CFSTR_FILEDESCRIPTORW` / `CFSTR_FILECONTENTS`) in v1 (deferred to v1.1+).
*   **Hover Edge Triggers and Global Mouse Hooks:** No corner/edge hover triggers, no full-edge Aero Snap strips, no native `IDropTarget` registration on the System Tray icon, and no `WH_MOUSE_LL` shake gesture hook in v1 (deferred/excluded).
*   **Cross-Privilege UIPI Drags:** No support for dragging items from elevated (Administrator) processes into an unelevated Floater instance due to Windows User Interface Privilege Isolation (UIPI).
*   **Advanced Shelf and File-Action Features:** No persistent shelf contents across restarts, multi-shelf management, screen-edge docking, full-resolution image thumbnails, partial multi-select drag-out, recursive directory size calculation, cloud sharing, OCR, image resizing, PDF stitching, ZIP creation, custom scripts, folder monitoring, or built-in screenshot capture.

## Critical User Journeys (CUJs)

### CUJ 1: Incremental Multi-Folder Staging and Single-Batch Copy Delivery

*   **Given:** Floater is running in the system tray with `Keep-Open` disabled and an empty shelf.
*   **When:** The user presses `Win + \` (or clicks the tray icon) to show the shelf, drags `report.pdf` from `D:\Work` onto the shelf, switches to `C:\Users\Name\Downloads`, drags `chart.png` and an `Assets` folder onto the same shelf, and then drags from the shelf item-list grip into a browser file-upload drop zone or a target Explorer folder.
*   **Then:** The foreground Explorer and browser windows never lose focus while dropping onto the shelf; the shelf displays system file icons, filenames, and file sizes (or `"Folder"` for directories); outbound drag defaults to `DROPEFFECT_COPY` with a native drag ghost preview; and upon drop completion, the shelf clears its staged references and hides back to the tray.

### CUJ 2: Mid-Drag Summoning via Global Hotkey Without Focus Theft

*   **Given:** The shelf is hidden and the user is actively holding the left mouse button in File Explorer dragging `invoice.pdf`.
*   **When:** The user presses `Win + \` while still holding the left mouse button, then nudges the cursor onto the newly appeared floating card and releases the mouse button.
*   **Then:** The shelf paints within the `< 2 ms` target (because the `HWND` remains resident) at a cursor-relative offset clamped inside the cursor monitor's work area (`MONITORINFO::rcWork`) without stealing foreground focus or altering Explorer's OLE modifier keys (`Ctrl`/`Shift`/`Alt`), accepts `invoice.pdf` as a `CF_HDROP` path reference, and stays visible for additional drops.

### CUJ 3: Intentional File Reorganization via `Shift`-Move and `Keep-Open` Protection

*   **Given:** The user has staged three files onto the shelf and enabled the `Keep-Open` toggle in the shelf header (or tray menu).
*   **When:** The user drags the batch from the shelf grip into a destination Explorer folder on the same drive while holding `Shift`, and later repeats a drag-out of remaining items (or cancels a subsequent drag with `Esc`).
*   **Then:** Holding `Shift` triggers `DROPEFFECT_MOVE` in Explorer without Floater deleting files itself; because `Keep-Open` is active, Floater inspects the performed drop effect and validates local paths via `GetFileAttributesExW` before the next `show` or `start_shelf_drag` (plus a `300 ms` delayed worker check) so moved files are pruned and never passed as broken paths on the next drag; cancelling with `Esc` leaves all staged items intact.

### CUJ 4: Multi-Monitor Mixed-DPI Summoning and Display Disconnect Recovery

*   **Given:** The user has a primary monitor at 100% DPI and a secondary monitor at 175% DPI, and last closed Floater while it sat near the edge of the secondary monitor (`settings.json` stores the last position).
*   **When:** The user moves the cursor to the 175% monitor and presses `Win + \`, or later unplugs the secondary monitor and launches/summons Floater on the single remaining 100% monitor.
*   **Then:** Floater applies `PerMonitorV2` scaling before showing the window so icons, fonts, and card dimensions render at native sharpness without a size jump, and clamps saved coordinates against `MonitorFromPoint` / `MONITORINFO::rcWork` so the shelf never spawns off-screen or behind the taskbar.

### CUJ 5: Shelf Item Management and Background Operational Resilience

*   **Given:** Floater is running with two staged files on the visible shelf.
*   **When:** The user drags the shelf header bar to reposition it, removes one item with its row `Remove` button (or clears all with `Clear All`), attempts to drop non-file browser text onto the shelf, or restarts `explorer.exe` while another app already claims `Win + \`.
*   **Then:** Dragging the header moves the window without triggering `SHDoDragDrop`; non-`CF_HDROP` drops show `DROPEFFECT_NONE` no-drop feedback without corrupting staged items; `TaskbarCreated` restores the system tray icon; and a `RegisterHotKey` conflict surfaces an explicit tray notification while recording diagnostics in `%LOCALAPPDATA%\Floater\logs\`.

## Technical Plan (Architecture)

### 1. Three-Layer Component Architecture

Floater v1 separates application state and pixel layout from `unsafe` Win32/COM FFI boundaries and CPU surface compositing:

```text
+-----------------------------------------------------------------------------+
|                         Win32 STA Main Thread (WndProc)                     |
|                                                                             |
|  [Triggers]                       [OLE Inbound]                             |
|  - HotkeyManager (Win + \)        - OleDropTarget (IDropTarget)             |
|  - TrayController (NotifyIcon)      * checks is_dragging_out & CF_HDROP      |
|  - SingleInstanceMutex              * DragQueryFileW -> GetFullPathNameW     |
+---------------+-------------------------------+-----------------------------+
                |                               |
                v                               v
+-----------------------------------------------------------------------------+
|                    Safe Core Domain (Zero Win32 Imports)                    |
|                                                                             |
|  - OutgoingDragGuard (visible, is_dragging_out + deferred command queue)    |
|  - ShelfModel (ordered items, case-insensitive dedup, highlight timers)     |
|  - LayoutEngine (card geometry, virtual scroll, scroll-aware hit-testing)   |
|  - SettingsV1 (%LOCALAPPDATA%\Floater\settings.json, read-modify-merge)     |
+---------------+-------------------------------+-----------------------------+
                |                               |
                v                               v
+-------------------------------+   +-----------------------------------------+
|   Pure-CPU Renderer (0 GPU)   |   |        OLE Outbound (SHDoDragDrop)      |
|                               |   |                                         |
|  - tiny-skia Pixmap           |   |  - Immutable staged path snapshot       |
|  - fontdue (FOLDERID_Fonts    |   |  - FloaterDataObject (IDataObject +     |
|    segoeui.ttf)               |   |    IEnumFORMATETC + owned SetData)      |
|  - IconCache (SHIL_EXTRALARGE |   |  - CF_HDROP + CFSTR_PREFERREDDROPEFFECT |
|    48x48 ARGB sprite cache)   |   |    (DROPEFFECT_COPY default)            |
|  - CpuSurface (CreateDIB-     |   |  - CLSID_DragDropHelper drag preview    |
|    Section + UpdateLayered-   |   |  - FloaterDropSource (IDropSource)      |
|    Window; freed when Hidden) |   |  - Async local/UNC path prune worker    |
+-------------------------------+   +-----------------------------------------+
```

1.  **Safe Core Domain (Safe Rust, Zero `unsafe` Blocks, Zero Win32 Imports):**
    *   `ShelfModel`: holds the ordered list of staged `ShelfItem` entries, performs case-insensitive deduplication, manages row duplicate-highlight timestamps, and tracks `scroll_offset`.
    *   `OutgoingDragGuard`: tracks shelf visibility, guards `is_dragging_out` across `DragDetect` and `SHDoDragDrop`, and queues re-entrant commands while Win32 `HWND` and `SetCapture` remain the single source of truth for window capture and external drag-over state.
    *   `LayoutEngine`: computes DPI-scaled hit rectangles (header move bar, header buttons, list body, scroll thumb, and per-row `Remove` buttons offset by `scroll_offset`) and visible row indices for virtualized scrolling.
    *   `SettingsV1`: reads `%LOCALAPPDATA%\Floater\settings.json` and commits machine UI state updates via read-modify-merge so manual hotkey edits are never overwritten.
2.  **Win32/COM Platform Shell (Contained `unsafe` via `windows` Crate):**
    *   `SingleInstanceMutex`: enforces one running process via `CreateMutexW`.
    *   `AppWindow`: owns the single layered `WS_POPUP` window, handles `WndProc`, DPI scaling (`PerMonitorV2`), non-activating mouse handling, window dragging, and hover wheel scrolling.
    *   `TrayController` & `HotkeyManager`: manage tray icon notifications, `TaskbarCreated` recovery, tray menu commands, and global hotkey registration.
    *   `OleDropTarget`, `FloaterDataObject`, `FloaterDropSource`: implement COM drag-in and multi-folder drag-out interfaces.
    *   `FileMetadata`: wraps path normalization, case-insensitive comparison, fast local-drive attribute lookups, and bounded worker-thread checks for UNC/remote paths and delayed post-`Move` pruning.
    *   `Diagnostics`: initializes a size-capped standard-Rust rotating log writer and panic crash hook.
3.  **Pure-CPU Rendering Subsystem:**
    *   `CpuSurface`: allocates a 32-bit premultiplied BGRA `CreateDIBSection` and presents via `UpdateLayeredWindow`.
    *   `tiny-skia`: renders the floating card body, rounded corners, drop-hover outline, duplicate-row highlight, proportional scroll thumb, and buttons into a CPU pixel buffer.
    *   `fontdue`: resolves the system Fonts directory dynamically via `SHGetKnownFolderPath(FOLDERID_Fonts)` to load `segoeui.ttf` (rendering a replacement glyph for unsupported code points, without secondary font discovery) so startup and idle RAM stay within budget. Rasterizes glyphs directly into the premultiplied `tiny-skia` buffer, avoiding standard GDI `DrawTextW`, which overwrites the 32-bit alpha channel with `0` under `UpdateLayeredWindow`.
    *   `IconCache`: queries a single `48x48` icon once per `(lowercase_ext, is_dir)` using `SHGetFileInfoW` (`SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX`) passing `FILE_ATTRIBUTE_DIRECTORY` vs `FILE_ATTRIBUTE_NORMAL` plus `SHGetImageList(SHIL_EXTRALARGE)`, extracts premultiplied ARGB pixels, releases handles immediately, stores up to a `128`-entry LRU cap (`~1.2 MB` max), and lets `tiny-skia` downsample to the active monitor DPI without `WM_DPICHANGED` shell re-queries.

### 2. Data Model, Re-Entrancy Guards & Settings

#### `ShelfItem` Model
Each staged entry stores: display basename, raw local path, non-hydrating normalized comparison key (normalized via `GetFullPathNameW` without opening file handles, compared case-insensitively via `CompareStringOrdinal`), directory flag, optional byte size (read via `GetFileAttributesExW` in `O(1)` time; `None` for directories displayed as `"Folder"`, or `None` for pending/failed remote files displayed as `"—"`), icon cache key `(lowercase_ext, is_dir)`, and a duplicate-drop highlight expiry timestamp.

#### Re-Entrancy Rules (`OutgoingDragGuard`)
*   When hidden, the pixel buffer is freed while the `HWND`, `RegisterDragDrop`, hotkey, and tray icon stay active.
*   While `DragDetect` or `SHDoDragDrop` executes its modal mouse-tracking/OLE loop on the STA thread:
    *   `is_dragging_out` forces `IDropTarget::DragEnter` to return `DROPEFFECT_NONE` to block self-drops.
    *   Active paths are cloned into an immutable snapshot owned by `FloaterDataObject`.
    *   Any hotkey, `WM_DPICHANGED`, tray `Clear Shelf`, or `Exit` command arriving mid-drag is queued and executed after `SHDoDragDrop` returns, preventing state mutation or window destruction while COM references remain on the stack.

#### `SettingsV1` Schema (`%LOCALAPPDATA%\Floater\settings.json`)
Shelf contents remain ephemeral in RAM and are never written to disk. Only preferences persist, and machine-triggered updates (committed via write-to-temp-and-rename when header drag capture ends, `Keep-Open` is toggled, or on window shutdown—never during drag movement) perform a **read-modify-merge** preserving any manual `hotkey` edits made by the user on disk. If `settings.json` on disk fails to parse during read-modify-merge, Floater aborts the write (preserving the user's file for manual repair) and logs a warning:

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

Accepted `hotkey.modifiers` values are `"Win"`, `"Alt"`, `"Ctrl"`, and `"Shift"` (requiring at least one modifier unless `hotkey.vk` is `"F1"`–`"F12"`), paired with documented `hotkey.vk` names (alphanumeric keys, function keys, navigation keys, and `VK_OEM_1`–`VK_OEM_8`; full allowlist defined in `Detailed Implementation Plan` and `README.md`).

### 3. Windowing, Focus (`WS_EX_NOACTIVATE`), Mixed-DPI & Geometry

*   **Process DPI Awareness:** Application manifest and startup call set `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2`.
*   **Non-Activating Window:** Single `WS_POPUP` layered topmost window (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`) where `WM_MOUSEACTIVATE` returns `MA_NOACTIVATE` and reveals pass `SWP_NOACTIVATE`.
*   **Logical Geometry (Baseline 96 DPI, Scaled per Monitor):**
    *   The floating card has a fixed width with a top **Header Bar** hosting a left/center window-move drag handle (`SetCapture` + `SetWindowPos`), a staged item count badge, and right-aligned buttons for `Keep-Open`, `Clear All`, and `Hide`.
    *   Below the header sits the **Item List Body**, where each row displays a system icon sprite, truncated filename, formatted size (or `"Folder"`/`"—"`), and a right-aligned `Remove` button.
    *   **Viewport & Virtual Scroll:** Displays up to `6` visible rows before enabling virtualized scrolling (`WM_MOUSEWHEEL` routed under the cursor even when inactive), renders a thin proportional scroll thumb along the right edge when overflowing, and offsets row hit-testing by `scroll_offset`.
*   **Monitor Resolution, Clamping & `WM_DPICHANGED`:**
    *   Before revealing the shelf, query `MonitorFromPoint` + `GetDpiForMonitor` + `GetMonitorInfoW` (`rcWork`).
    *   On hotkey summon, spawn at a small cursor-relative offset (`16` 96-DPI logical pixels scaled by `dpi / 96.0`); if the forward offset overflows `rcWork.right` or `rcWork.bottom`, flip the offset to the opposite side of the cursor before clamping so the card stays adjacent to a stationary drag cursor rather than underneath it. Paint at the target DPI first, then reveal in a single `SetWindowPos(..., SWP_NOACTIVATE | SWP_SHOWWINDOW)` call.
    *   On tray toggle or restart restore, clamp `settings.last_position` inside the nearest valid `rcWork`. On `WM_DPICHANGED`, adopt the OS-provided `RECT`, update scale factor, and repaint using the DPI-independent `48x48` `IconCache` sprites.

### 4. CPU Rendering Pipeline & Memory Budget

*   **Event-Driven Dirty Paint:** No continuous frame loop runs. Repainting executes only on state transitions (drop-in, drag-hover, scroll, button hover/click, highlight expiry timer, `WM_DPICHANGED`, or show).
*   **Compositing Steps:** Render rounded card container, borders, hover outlines, duplicate-row highlights, proportional scroll thumb, and button glyphs into `tiny-skia::Pixmap`; composite cached premultiplied ARGB sprites from `IconCache`; rasterize labels via `fontdue` directly into the `Pixmap`; swizzle premultiplied RGBA to premultiplied BGRA in the 32-bit `CreateDIBSection` buffer; and call `UpdateLayeredWindow`.
*   **Memory Budget Targets:** Transitioning to `Hidden` drops the `CreateDIBSection` and `Pixmap` allocations immediately. Targets are `< 12 MB` idle in the tray and `< 20 MB` while visible, staying within the `< 30 MB` hard ceiling.

### 5. Native OLE Drag-and-Drop Protocol

*   **STA Initialization:** `OleInitialize(None)` runs on the main UI thread before window creation or `RegisterDragDrop`.
*   **Inbound (`OleDropTarget`):**
    *   `DragEnter` / `DragOver`: reject with `DROPEFFECT_NONE` if `is_dragging_out` is true or `CF_HDROP` is absent; otherwise return `DROPEFFECT_COPY` and enable the drop-hover border.
    *   `Drop`: extract UTF-16 paths via `DragQueryFileW`, release `STGMEDIUM`, normalize via `GetFullPathNameW`, deduplicate case-insensitively (triggering a brief highlight on existing rows), query `GetFileAttributesExW` synchronously only for local non-UNC drives (offloading remote/UNC paths to a background worker posting updates back to `HWND`), and insert new `ShelfItem`s.
*   **Outbound (`FloaterDataObject` + `SHDoDragDrop`):**
    *   **Why Custom `FloaterDataObject` Instead of `SHCreateDataObject`:** `SHCreateDataObject` takes a single parent folder PIDL and relative child item IDs, which fails when batching files from multiple folders or different drives (`D:\Work\a.pdf` + `C:\Downloads\b.png`). `FloaterDataObject` implements `IDataObject` and `IEnumFORMATETC` directly to serve:
        1.  `CF_HDROP`: double-null-terminated full UTF-16 paths across any folders/drives inside a `DROPFILES` global memory block.
        2.  `CFSTR_PREFERREDDROPEFFECT`: `DROPEFFECT_COPY` default unless overridden by target/modifier (`Shift` for Move).
        3.  **Owned `SetData` Dynamic Format Store:** Accepts drag-ghost preview bitmaps (`CLSID_DragDropHelper`) and target-written performed-effect records (`CFSTR_PERFORMEDDROPEFFECT` / `CFSTR_LOGICALPERFORMEDDROPEFFECT`). `SetData` enforces `STGMEDIUM` ownership by taking ownership when the caller transfers release responsibility, freeing replaced entries, and releasing all stored entries when the data object is dropped; caller-retained `SetData` calls are rejected with `E_NOTIMPL`.
    *   **Execution & Post-Drop Rules:** Triggered via `DragDetect` on a non-empty list body (excluding row `Remove` buttons), calling `SHDoDragDrop` with copy and move effects allowed. `FloaterDropSource` cancels on `Esc`/right-click and completes on left-button release. Floater never deletes source files itself. When `SHDoDragDrop` returns drop completion, Floater determines whether a move occurred in precedence order: (1) `CFSTR_PERFORMEDDROPEFFECT`, (2) `CFSTR_LOGICALPERFORMEDDROPEFFECT`, and (3) `SHDoDragDrop` out-parameter `pdwEffect`.
    *   **State Transitions:**
        *   Cancelled or `DROPEFFECT_NONE`: keep staged items and remain visible.
        *   Successful drop with `Keep-Open == false`: clear all staged items and transition to `Hidden`.
        *   Successful drop with `Keep-Open == true`: if `DROPEFFECT_MOVE` occurred, set `reconcile_pending = true` and schedule a `300 ms` delayed worker check via `GetFileAttributesExW` to prune missing paths. Because large or cross-volume Explorer moves can exceed `300 ms`, Floater also re-runs synchronous local (non-UNC) `GetFileAttributesExW` validation at the start of every `show` and `start_shelf_drag` whenever `Keep-Open` is active (cancelling any pending timer); slow UNC moves follow eventual consistency via the background worker.

### 6. Process Lifecycle, Hotkey, Tray & Diagnostics

*   **Single-Instance & Recovery:** `CreateMutexW` blocks duplicate processes; launching a second instance locates the existing window by class name (`FloaterShelfWindow`) and posts a registered wake message before exiting. Listening for `RegisterWindowMessageW("TaskbarCreated")` re-registers `Shell_NotifyIconW` if `explorer.exe` restarts.
*   **Global Hotkey (`Win + \`):** Calls `RegisterHotKey` using `MOD_WIN | MOD_NOREPEAT` + `VK_OEM_5` (or user-configured binding from `settings.json`, documenting accepted `hotkey.vk` names and non-US keyboard layout variance in `README.md`). If registration returns `ERROR_HOTKEY_ALREADY_REGISTERED`, Floater displays a tray balloon warning and logs the conflict while keeping tray controls usable.
*   **System Tray Menu & Shutdown:** Left-click toggles shelf visibility; right-click opens the tray menu (`Show/Hide Shelf`, `Keep-Open`, `Clear Shelf`, `Open Settings`, `Reload Settings`, `Open Log Folder`, `Exit`). `Open Settings` creates `%LOCALAPPDATA%\Floater\settings.json` with defaults if missing and opens it in the user's editor; `Reload Settings` re-parses `settings.json`, validates `schema_version: 1` and key names, updates `hotkey` and `keep_open` (preserving live `last_position` and keeping the prior working hotkey on parse failure or registration conflict balloon alert). Invalid `settings.json` at startup also logs an error, uses defaults without overwriting the file, and displays a tray balloon alert. On shutdown, Floater commits pending UI state via read-modify-merge (aborting if disk JSON is invalid) and executes ordered COM, hotkey, and tray teardown.
*   **Headless Diagnostics:** Configures a bounded rotating log writer (`2 x 512 KB` in `%LOCALAPPDATA%\Floater\logs\`) and registers a panic crash writer capturing panic context and OS error codes.
*   **UIPI Boundary:** Windows UIPI blocks OLE drag-and-drop and global hotkeys from elevated (Administrator) windows into an unelevated Floater process; elevated sources are unsupported in v1. Note that `RegisterHotKey` still fires when an elevated window is in the foreground, summoning the shelf while Windows displays the OS no-drop cursor on the elevated drag (documented in `README.md`).

## Alternatives Considered

### Alternative A: Web-Based Desktop Frameworks (Electron, Tauri, WebView2)

*   **Pros:** Fast HTML/CSS layout iteration, built-in text/image rendering, and prebuilt cross-platform UI widgets.
*   **Cons:** Bundles or attaches a browser runtime (WebView2/Chromium) that typically consumes `80–200+ MB` RAM in desktop apps, adds startup lag when initializing the UI, and complicates direct Win32 `WS_EX_NOACTIVATE` focus suppression and native OLE `SHDoDragDrop` nested loops.
*   **Reason for Rejection:** Rejected by author: violates the `< 30 MB` hard RAM ceiling, introduces UI startup lag, and interferes with direct Win32 `WndProc` and OLE ownership.

### Alternative B: GPU-Backed Rust UI Toolkits (`egui`/`eframe`, Default GPU `slint`)

*   **Pros:** Built-in widget layout, scrolling, and DPI scaling without manual rectangle hit-testing.
*   **Cons:** Initializing D3D12, Vulkan, OpenGL, or Skia GPU backends typically allocates `40–100+ MB` of driver and swapchain memory, and external event loops (`winit`) take ownership of window message handling in ways that conflict with `WS_EX_NOACTIVATE` and blocking OLE `DoDragDrop` loops.
*   **Reason for Rejection:** Rejected by author: violates the `< 30 MB` hard RAM constraint and removes direct control over Win32 `WndProc` and COM/OLE re-entrancy.

### Alternative C: Hardware-Accelerated Direct2D (`ID2D1DeviceContext` / `D3D11` / `DXGI`)

*   **Pros:** Native Windows anti-aliased vector graphics, hardware-accelerated scrolling, and built-in DirectWrite typography.
*   **Cons:** Pulling in `d3d11.dll`, `dxgi.dll`, `dcomp.dll`, and vendor GPU user-mode drivers typically adds `35–80+ MB` to the process working set, wakes discrete laptop GPUs, and forces either `100–300 ms` device teardown/recreation lag on hide or permanent GPU RAM residency while idle in the tray.
*   **Reason for Rejection:** Rejected by author following architecture review: breaks the `< 30 MB` working-set budget and adds device-loss (`DXGI_ERROR_DEVICE_REMOVED`) recovery complexity.

### Alternative D: Plain Win32 GDI Controls & Standard GDI `DrawTextW` on Layered Windows

*   **Pros:** Lowest baseline dependency weight, built-in `ListBox`/`ListView` scrolling, and direct `DrawIconEx` support.
*   **Cons:** Standard GDI `DrawTextW` writes `0` into the alpha byte of 32-bit `CreateDIBSection` pixels, causing text to disappear under `UpdateLayeredWindow` (`AC_SRC_ALPHA`), while standard Win32 child controls do not provide uniform per-pixel alpha rounded cards across both Windows 10 and Windows 11.
*   **Reason for Rejection:** Rejected by author in favor of `CreateDIBSection` + `tiny-skia` + `fontdue` + `UpdateLayeredWindow`: pure CPU `tiny-skia` + `fontdue` produces consistent premultiplied ARGB output with zero GPU overhead. CPU DirectWrite (`IDWriteBitmapRenderTarget` without `D3D11`/`D2D1`) remains an optional future fallback if full Unicode/CJK/Emoji shaping is required.

### Alternative E: Shell-Provided `SHCreateDataObject` for Outbound Drag-and-Drop

*   **Pros:** Built-in Windows Shell `IDataObject` implementation with automatic `IDragSourceHelper` support.
*   **Cons:** `SHCreateDataObject` takes a single parent folder `PIDL` plus single-level child item IDs; it cannot represent staged files gathered from multiple directories or different drives (`D:\Work\a.pdf` + `C:\Downloads\b.png`) in one batch.
*   **Reason for Rejection:** Rejected during technical architecture design: replaced by a custom COM `IDataObject` implementation (`FloaterDataObject`) with `CF_HDROP`, `CFSTR_PREFERREDDROPEFFECT`, and owned `SetData` storage paired with `SHDoDragDrop` and `CLSID_DragDropHelper`.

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
*   **Cons:** `RegisterHotKey` intercepts `F9` globally across every running application at all times, overriding breakpoint toggles in IDEs (VS Code, Visual Studio) and formula recalculation in Excel.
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

## Risks & Mitigations

*   **Staged Item / `CF_HDROP` Allocation Ceiling:** Dropping thousands of files could allocate large `DROPFILES` `HGLOBAL` blocks and exceed the `< 30 MB` RAM ceiling. Floater caps staged entries at `5,000` paths per shelf (rejecting excess items with a tray warning).
*   **Unbounded `IconCache` Growth:** Long-running tray sessions across hundreds of file extensions could grow sprite memory. `IconCache` enforces a `128`-entry LRU cap (`~1.2 MB` max at `48x48` ARGB).
*   **`MAX_PATH` (260-Character) & `\\?\` Prefix Compatibility:** Deep paths fail without `longPathAware`, while many shell drop targets reject `\\?\`-prefixed paths in `CF_HDROP`. Floater declares `<ws2:longPathAware>true</ws2:longPathAware>` in its manifest and strips `\\?\` for paths `<= 259` usable UTF-16 characters (`< 260` including NUL), keeping `\\?\` only when usable length is `>= 260`.
*   **Win32 Initialization & Surface Allocation Failures:** If `OleInitialize`, `RegisterDragDrop`, or `CreateDIBSection` fails, Floater logs the `HRESULT`/`GetLastError()` to `%LOCALAPPDATA%\Floater\logs\`, displays a tray balloon alert, and hides the shelf (or exits cleanly on fatal startup COM failure) rather than panicking silently.
*   **UIPI & Slow `Move` Boundaries:** Elevated-to-unelevated drags are blocked by OS UIPI (cannot be bypassed without `uiAccess` signing); slow UNC moves are reconciled eventually by the background worker rather than blocking `WndProc`.

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **Security & Privacy:**
    *   Runs offline with zero network sockets, zero accounts, zero telemetry, and zero remote URL fetching.
    *   Floater never invokes `DeleteFile` on staged user files; file moves happen through the target application's shell drop handler.
    *   Respects Windows UIPI privilege isolation boundaries and does not attempt privilege elevation or cross-integrity hook injection.
    *   Persists only non-sensitive UI preferences in `%LOCALAPPDATA%\Floater\settings.json`; staged item lists stay in memory only (error diagnostics in `%LOCALAPPDATA%\Floater\logs\` may record failing path strings).
*   **Performance & Latency:**
    *   Hard working-set ceiling of `< 30 MB` RAM (targeting `< 12 MB` idle in the system tray with pixel buffers released and `< 20 MB` while the shelf is visible).
    *   Event-driven CPU painting (targeting `< 2 ms` repaint on state changes, with no polling or frame loop when idle).
    *   Non-blocking metadata lookups (`GetFileAttributesExW` synced only for local fixed drives, remote/UNC paths offloaded to a background worker, and `SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX`) that never hydrate OneDrive Files On-Demand placeholders or perform recursive directory scans.
    *   Zero retained `HICON` handles (`DestroyIcon` called after `48x48` ARGB extraction), virtualized row rendering above `6` items with `scroll_offset`-aware hit-testing, and debounced read-modify-merge `settings.json` writes committed only on drag completion (`ReleaseCapture`), `Keep-Open` toggle, or `WM_DESTROY` (aborted if disk JSON is invalid).
*   **Reliability & Recoverability:**
    *   Single-instance enforcement via `Local\FloaterSingleInstance` named mutex.
    *   Automatic system tray recovery on `TaskbarCreated` after `explorer.exe` restarts.
    *   Explicit user alerts on `ERROR_HOTKEY_ALREADY_REGISTERED` and invalid `settings.json` (both at startup and on `Reload Settings`) while preserving the previous working hotkey binding without overwriting the file.
    *   Bounded size-capped standard-Rust rotating log files (`2 x 512 KB`) in `%LOCALAPPDATA%\Floater\logs\` plus a `std::panic::set_hook` crash writer.

--------------------------------------------------------------------------------

## Additional Resources

*   Concept and architecture brainstorm brief: [concepts_brief.md](../reviews/concepts_brief.md)

## Future Improvements

*   **Non-File Materialization (v1.1+):** Temporary disk staging (`TempDrop` with 24-hour TTL cleanup) for text snippets, URLs, clipboard/browser images, and virtual shell streams (`CFSTR_FILEDESCRIPTORW` / `CFSTR_FILECONTENTS`) with target-aware `IDataObject` format separation.
*   **Additional Activation Triggers (v1.1+):** Optional delayed corner/edge hover sensor avoiding Aero Snap and monitor seams, and optional `WH_MOUSE_LL` shake detection with per-app exclusions.
*   **NTFS File-ID Path Healing (v1.1+):** Same-volume 128-bit `FileIdInfo` / `OpenFileById` resolution to update staged paths automatically after `Shift`-`Move` under `Keep-Open`.
*   **Full Unicode/CJK/Emoji Shaping:** Optional fallback to CPU DirectWrite (`IDWriteBitmapRenderTarget` without `D3D11`/`D2D1`) if `fontdue` glyph coverage proves limiting for international filenames.
*   **Power-User Shelf Capabilities:** Multi-shelf support, edge docking, full-resolution image thumbnails, partial multi-select drag-out, and optional session persistence.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Implementation Phases & Checkpoints

1. **Phase 1 — Project Scaffolding & Pure-Rust Core (`./.gitignore`, `./Cargo.toml`, `./src/lib.rs`, `./src/core/*`, `./tests/core_behavior.rs`):** Establish the crate manifest, pure-Rust domain layer (zero `windows` imports), and unit/integration tests.
   * *Phase 1 Checkpoint:* Run `cargo test` and `cargo clippy --lib --tests -- -D warnings`.
2. **Phase 2 — Assets, Build Script & Pure-CPU Rendering (`./build.rs`, `./assets/*`, `./src/render/*`, minimal `./src/main.rs` stub):** Generate/embed the DPI manifest and multi-resolution `.ico` resource, and implement the `tiny-skia`, `fontdue`, `IconCache`, and `CpuSurface` modules.
   * *Phase 2 Checkpoint:* Run `cargo check --all-targets` and `cargo test`.
3. **Phase 3 — Win32/COM Platform Layer, Wiring & Documentation (`./src/platform/*`, full `./src/main.rs`, `./README.md`):** Implement lifecycle diagnostics, metadata worker, global hotkeys, system tray, OLE drop/drag, `WndProc`, and user/developer docs.
   * *Phase 3 Checkpoint:* Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo llvm-cov`, and `cargo build --release`.

### Target Files to Create/Modify

#### 1. `./.gitignore` (Create — Phase 1)
*   **Type / Scope:** Git Ignore Configuration
*   **Proposed Changes:** Ignore Rust build outputs (`target/`), Windows debug symbol files (`*.pdb`), and local runtime logs or user configuration artifacts so repository status stays clean during builds and local testing.

#### 2. `./Cargo.toml` (Create — Phase 1)
*   **Type / Scope:** Rust Package Manifest
*   **Proposed Changes:** Define package `floater` (`edition = "2021"`) with pinned dependencies:
    *   `windows = { version = "0.58.0", features = ["Win32_Foundation", "Win32_System_Com", "Win32_System_Ole", "Win32_System_DataExchange", "Win32_System_LibraryLoader", "Win32_System_SystemServices", "Win32_System_Memory", "Win32_System_Threading", "Win32_UI_WindowsAndMessaging", "Win32_UI_Shell", "Win32_UI_Shell_Common", "Win32_UI_Controls", "Win32_UI_Input_KeyboardAndMouse", "Win32_UI_HiDpi", "Win32_Graphics_Gdi", "Win32_Storage_FileSystem", "Win32_Globalization", "implement"] }`
    *   `windows-core = "0.58.0"`, `tiny-skia = "0.11.4"`, `fontdue = "0.9.2"`, `serde = { version = "1.0.215", features = ["derive"] }`, `serde_json = "1.0.133"` (omitting `tracing*` crates).
    *   `[build-dependencies]`: `embed-resource = "2.5.1"`.
    *   `[profile.release]`: `lto = true`, `codegen-units = 1`, `opt-level = "s"`, `strip = true`.

#### 3. `./src/lib.rs` (Create — Phase 1)
*   **Type / Scope:** Library Crate Root (`[lib]` Target)
*   **Proposed Changes:** Export `pub mod core;` so `./src/main.rs`, `./tests/core_behavior.rs`, and `cargo llvm-cov` share and verify the platform-independent domain layer.

#### 4. `./src/core/mod.rs` (Create — Phase 1)
*   **Type / Scope:** Safe Core Domain Module Root
*   **Proposed Changes:** Export `model`, `state`, `layout`, and `settings` submodules with zero `windows` crate imports so all core invariants remain unit-testable in pure Rust.

#### 5. `./src/core/model.rs` (Create — Phase 1)
*   **Type / Scope:** Shelf Item Collection, Path Prefix Helper & Deduplication Logic
*   **Proposed Changes:**
    *   Define `MAX_STAGED_ITEMS = 5000`, `ShelfItem { display_name, raw_path, normalized_key, is_dir, size_bytes, icon_key, highlight_until }`, `DropResult { Added(usize), Duplicate(usize), LimitReached }`, and `ShelfModel`.
    *   Implement `strip_extended_prefix_if_short(path: &str) -> &str` in pure Rust (stripping `\\?\` when usable UTF-16 code unit length is `<= 259`, keeping `\\?\` for `>= 260`).
    *   Require callers to supply pre-case-folded `normalized_key` (via `.to_lowercase()` or `CompareStringOrdinal` in platform code) to `add_item`; enforce `MAX_STAGED_ITEMS = 5000` (returning `DropResult::LimitReached` when full), append new entries, or refresh `highlight_until = now + 500ms` on duplicate.
    *   Implement `remove_at(index)`, `clear()`, `prune_missing(exists_fn: impl Fn(&Path) -> bool)`, `clamp_scroll`, and `format_size_bytes(is_dir, size_bytes)` (`"Folder"` when `is_dir == true`, `"—"` when `is_dir == false` and `size_bytes == None`, else binary `1024`-unit `"B"` / `"KB"` / `"MB"` / `"GB"` with 1 decimal place for `KB`–`GB`).

#### 6. `./src/core/state.rs` (Create — Phase 1)
*   **Type / Scope:** Re-Entrancy Guard & Deferred Command Queue
*   **Proposed Changes:** Define `DeferredCmd` (`ToggleVisibility`, `ShowAtCursor`, `ClearAll`, `ReloadSettings`, `Exit`) and `OutgoingDragGuard { visible: bool, is_dragging_out: bool, reconcile_pending: bool, clear_epoch: u64, deferred: VecDeque<DeferredCmd> }`. Provide `begin_outgoing_drag()`, `end_outgoing_drag() -> Vec<DeferredCmd>`, and `enqueue_or_run(cmd)` so commands arriving inside `SHDoDragDrop`'s nested modal loop are deferred until the stack unwinds, while incrementing `clear_epoch` on `Clear All`, row `Remove`, and post-drop auto-clear.

#### 7. `./src/core/layout.rs` (Create — Phase 1)
*   **Type / Scope:** DPI-Scaled Card Geometry, Hit-Testing & Work-Area Clamping
*   **Proposed Changes:**
    *   Define `RectF`, `HitTarget` (`HeaderMove`, `KeepOpenBtn`, `ClearAllBtn`, `HideBtn`, `RowRemove(usize)`, `ListBody`, `None`), and `LayoutEngine` with 96-DPI logical constants (all scaled by `scale = dpi as f32 / 96.0`): `CARD_WIDTH = 320.0`, `CORNER_RADIUS = 8.0`, `OUTER_PADDING = 4.0`, `HEADER_HEIGHT = 36.0`, `EMPTY_BODY_HEIGHT = 56.0`, `ROW_HEIGHT = 44.0`, `MAX_VISIBLE_ROWS = 6`, `SCROLL_THUMB_WIDTH = 4.0`, `SPAWN_OFFSET_LOGICAL = 16.0`.
    *   Header sub-element rects (96-DPI logical): `KeepOpenBtn` (`x: 8, y: 10, w: 68, h: 24`), item-count badge (`x: 82, y: 10, w: 56, h: 24`, non-interactive), `ClearAllBtn` (`x: 224, y: 10, w: 52, h: 24`), `HideBtn` (`x: 282, y: 10, w: 28, h: 24`), and `HeaderMove` (remaining header area).
    *   Row sub-element rects (`row_y = OUTER_PADDING + HEADER_HEIGHT + vis_idx * ROW_HEIGHT`): `icon` (`x: 12, y: row_y + 10, w: 24, h: 24`), `text_col` (`x: 44, w: 176`), `size_col` (`x: 224, w: 54`, right-aligned), `RowRemove(scroll_offset + vis_idx)` (`x: 282, y: row_y + 10, w: 24, h: 24`).
    *   Implement `card_size(item_count, dpi)`: width `320.0 * scale`; height `(HEADER_HEIGHT + EMPTY_BODY_HEIGHT + 2.0 * OUTER_PADDING) * scale` (`100.0 * scale`) when `item_count == 0`, or `(HEADER_HEIGHT + item_count.min(6) as f32 * ROW_HEIGHT + 2.0 * OUTER_PADDING) * scale` when `item_count > 0`.
    *   Use row index (`usize`) for `scroll_offset`, clamped to `0..=item_count.saturating_sub(6)`, with `visible_row_range`, `scroll_thumb_rect` (`4.0 px` wide along the right edge of `list_body` when `item_count > 6`), `hit_test(x, y, scroll_offset, item_count, dpi)`, and `clamp_to_work_area(card_px, desired_pos, rc_work)` (flipping `16.0 * scale` to `cursor - card - offset` on `rcWork.right` / `rcWork.bottom` overflow).

#### 8. `./src/core/settings.rs` (Create — Phase 1)
*   **Type / Scope:** Versioned Preference Serialization
*   **Proposed Changes:** Parse `hotkey.modifiers` (`"Win"`, `"Alt"`, `"Ctrl"`, `"Shift"`, case-insensitive, requiring at least one modifier unless `hotkey.vk` is `"F1"`–`"F12"`) and `hotkey.vk` (`"A"`–`"Z"`, `"0"`–`"9"`, `"F1"`–`"F12"`, `"Space"`, `"Tab"`, `"Insert"`, `"Delete"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"`, `"VK_OEM_1"`–`"VK_OEM_8"`, case-insensitive). Define `SettingsV1 { schema_version: u32, keep_open: bool, hotkey: HotkeyConfig, last_position: Option<WindowPosition> }`, `HotkeyConfig` (default `modifiers: ["Win"]`, `vk: "VK_OEM_5"`), and `WindowPosition { x: i32, y: i32, monitor_dpi: u32 }`. Implement `load_or_default(path)` (validating `schema_version == 1` without overwriting invalid files), `ensure_file_exists(path)` (calling `std::fs::create_dir_all`), and `save_merged_ui_state(path, keep_open, last_position)` (calling `create_dir_all`, creating from defaults if absent, re-reading disk JSON if present, aborting the write and logging a warning if disk JSON fails to parse or `schema_version != 1`, otherwise merging and atomically renaming `settings.json.tmp`).

#### 9. `./tests/core_behavior.rs` (Create — Phase 1)
*   **Type / Scope:** Safe Core Domain Unit & Integration Test Suite
*   **Proposed Changes:** Import `floater::core::*` via `./src/lib.rs` to test `ShelfModel` case-insensitive deduplication, `MAX_STAGED_ITEMS = 5000` cap (`DropResult::LimitReached`), duplicate highlight timestamps, single-item removal, `Clear All`, `"Folder"` vs `"—"` vs binary `1024`-unit formatting, `prune_missing`, and `strip_extended_prefix_if_short` (`<= 259` vs `>= 260` UTF-16 boundary); `OutgoingDragGuard` deferred queuing and `clear_epoch` increments; `LayoutEngine` mixed-DPI scaling (`96`, `120`, `168`, `192` DPI), `scroll_offset`-adjusted `RowRemove` hit-testing, scroll thumb sizing above `6` rows, and `rcWork` edge-flip clamping; and `SettingsV1` case-insensitive key parsing, `create_dir_all`, read-modify-merge, and `schema_version != 1` write-abort guards.

#### 10. `./assets/floater.manifest` (Create — Phase 2)
*   **Type / Scope:** Win32 Application Manifest
*   **Proposed Changes:** Declare `<dpiAwareness>PerMonitorV2</dpiAwareness>` (plus `<dpiAware>true/pm</dpiAware>` fallback), `<ws2:longPathAware>true</ws2:longPathAware>`, the Windows 10/11 `<supportedOS>` compatibility GUID (`{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}`), and `<requestedExecutionLevel level="asInvoker" uiAccess="false"/>`.

#### 11. `./assets/floater.rc` (Create — Phase 2)
*   **Type / Scope:** Win32 Resource Script
*   **Proposed Changes:** Embed `./assets/floater.manifest` as `RT_MANIFEST` (`1 24 "floater.manifest"`) and `./assets/floater.ico` as icon resource ID `101` (`101 ICON "floater.ico"`) for taskbar, File Explorer, and `Shell_NotifyIconW` loading.

#### 12. `./build.rs` (Create — Phase 2)
*   **Type / Scope:** Cargo Build Script & `.ico` Generator
*   **Proposed Changes:** Emit `cargo:rerun-if-changed=build.rs`, `./assets/floater.rc`, `./assets/floater.manifest`, and `./assets/floater.ico`. Generate `./assets/floater.ico` programmatically in pure Rust if missing (writing a valid ICO container with `16x16`, `24x24`, `32x32`, and `48x48` uncompressed 32-bit ARGB DIB frames depicting a `#2A4D7A` rounded-square badge with a `#F3F3F5` shelf glyph), then call `embed_resource::compile("./assets/floater.rc", embed_resource::NONE).manifest_required().unwrap()` on Windows targets.

#### 13. `./assets/floater.ico` (Generated by `build.rs` — Phase 2)
*   **Type / Scope:** Multi-Resolution Binary Icon Resource
*   **Proposed Changes:** Generated deterministically by `build.rs` (`16x16`, `24x24`, `32x32`, `48x48` 32-bit ARGB frames) so the system tray icon renders at native DPI across `96` to `192+` DPI taskbars without external image tools.

#### 14. `./src/render/mod.rs` (Create — Phase 2)
*   **Type / Scope:** Pure-CPU Shelf Renderer Coordinator
*   **Proposed Changes:**
    *   Define `Renderer` managing `dirty: bool`, `tiny_skia::Pixmap`, `FontRenderer`, `IconCache`, and `CpuSurface`, using a fixed sRGB palette: card background `#1E1E22` (`alpha 245`), idle border `#3A3A42` (`1 px`), drop-hover border `#4C9AFF` (`2 px`), duplicate highlight `#3B3420`, button idle `#2C2C32` / `Keep-Open` active `#2A4D7A`, text primary `#F3F3F5` / secondary `#A0A0AB`, scroll thumb `#5A5A66` (`alpha 220`), corner radius `8.0 px` (scaled).
    *   Implement `paint_if_dirty(...)` rendering header controls (`"Pin"`/`"Pinned"`, item-count badge, `"Clear"`, `"×"`), virtualized visible rows (icon + truncated text + size/`"Folder"`/`"—"` + `"×"`), `4 px` scroll thumb when `items.len() > 6`, or empty-state drop prompt (`EMPTY_BODY_HEIGHT = 56.0`), then presenting via `CpuSurface::present`.
    *   Implement `render_drag_preview(items, icon_cache, font_renderer, dpi) -> SHDRAGIMAGE` painting a `240 x 44` (96-DPI logical, scaled) translucent card into a **bottom-up** 32-bit premultiplied BGRA `CreateDIBSection` (`biHeight = cy`) with `sizeDragImage = { cx, cy }`, `ptOffset = { cx / 2, cy / 2 }`, and `crColorKey = 0xFFFFFFFF`.
    *   Implement `release_buffers()` to free `Pixmap` and `CpuSurface` when transitioning to `Hidden`.

#### 15. `./src/render/text.rs` (Create — Phase 2)
*   **Type / Scope:** Pure-Rust CPU Glyph Rasterizer (`fontdue`)
*   **Proposed Changes:** Define `FontRenderer` locating the system fonts directory via `SHGetKnownFolderPath(FOLDERID_Fonts)` (immediately calling `CoTaskMemFree` on the returned `PWSTR`) and loading `segoeui.ttf` into `Option<fontdue::Font>` (rendering `\u{FFFD}` / `.notdef` for unsupported code points; if `segoeui.ttf` cannot be loaded, storing `None`, rendering blank text, and surfacing a tray error alert). Rasterize at `12.0 px` (header controls/badge, row size, empty prompt) and `13.0 px` (row filename) scaled by `dpi / 96.0`, caching alpha bitmaps by `(char, px_size)` up to `2048` entries, truncating row text with `"..."` against `176.0 * scale`, and blending premultiplied alpha directly onto `tiny-skia::Pixmap`.

#### 16. `./src/render/icons.rs` (Create — Phase 2)
*   **Type / Scope:** Non-Leaking System File Icon Sprite Cache
*   **Proposed Changes:** Define `IconCache` with a `128`-entry LRU cap (`~1.2 MB` max) mapping `(lowercase_ext: String, is_dir: bool)` to a `48x48` premultiplied ARGB `Vec<u8>` sprite. On cache miss, invoke `SHGetFileInfoW(..., SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX)` (`FILE_ATTRIBUTE_DIRECTORY` when `is_dir == true`, else `FILE_ATTRIBUTE_NORMAL`), fetch the `48x48` icon via `SHGetImageList(SHIL_EXTRALARGE)` -> `IImageList::GetIcon`, extract 32-bit pixels via `GetIconInfo` + `GetDIBits` (synthesizing alpha from `hbmMask` if all `hbmColor` alpha bytes are `0`), and immediately release `hbmColor`, `hbmMask`, `HDC`, and `HICON` via `DeleteObject` / `DeleteDC` / `DestroyIcon`. Downsample cached `48x48` sprites via `tiny-skia` on DPI changes without re-querying the Shell.

#### 17. `./src/render/surface.rs` (Create — Phase 2)
*   **Type / Scope:** Layered `CreateDIBSection` Surface
*   **Proposed Changes:** Define `CpuSurface` allocating a top-down 32-bit premultiplied BGRA `CreateDIBSection` paired with a memory `HDC` (`CreateCompatibleDC` / `SelectObject`, saving `prev_obj: HGDIOBJ`). Implement `present(hwnd, pos, size, rgba_pixels)` swizzling premultiplied RGBA to premultiplied BGRA and calling `UpdateLayeredWindow` with `AC_SRC_ALPHA` and `ULW_ALPHA`, and restore `SelectObject(hdc, prev_obj)` inside `Drop` before calling `DeleteObject(hbmp)` and `DeleteDC(hdc)`.

#### 18. `./src/platform/mod.rs` (Create — Phase 3)
*   **Type / Scope:** Win32/COM Platform Layer Root
*   **Proposed Changes:** Export `lifecycle`, `metadata`, `hotkey`, `tray`, `ole_drop`, `ole_drag`, and `window` submodules encapsulating all `unsafe` FFI and COM calls behind safe Rust interfaces.

#### 19. `./src/platform/lifecycle.rs` (Create — Phase 3)
*   **Type / Scope:** Single-Instance Mutex & Standard-Rust Rotating Diagnostics
*   **Proposed Changes:** Implement `SingleInstanceMutex` (`CreateMutexW` for `Local\FloaterSingleInstance`; on `ERROR_ALREADY_EXISTS`, locate `FindWindowW(w!("FloaterShelfWindow"), None)`, post `RegisterWindowMessageW("FloaterWakeExisting")`, call `CloseHandle`, and exit; also call `CloseHandle` in `Drop`). Implement `Diagnostics` using `std::fs::OpenOptions` size-capped rotating logs (`floater.log` / `floater.log.1`, max `512 KB` each in `%LOCALAPPDATA%\Floater\logs\`) paired with a `std::panic::set_hook` crash writer recording panic messages and `GetLastError()`.

#### 20. `./src/platform/metadata.rs` (Create — Phase 3)
*   **Type / Scope:** Non-Hydrating Path Normalization & Async/Local File Attributes
*   **Proposed Changes:** Provide `normalize_path(path)` using `GetFullPathNameW` (without opening file handles, preventing OneDrive hydration), `paths_equal_ci(a, b)` using `CompareStringOrdinal` (`bIgnoreCase = TRUE`), `is_local_fixed_path(path)` (`GetDriveTypeW != DRIVE_REMOTE` and non-UNC `\\` prefix), synchronous `query_file_metadata(path)` (`GetFileAttributesExW`) for local fixed paths, and a background worker thread offloading UNC/remote metadata queries and delayed (`300 ms`) post-`Move` `path_exists_no_hydrate` checks keyed by `(normalized_key, clear_epoch)` posting `WM_APP_METADATA_DONE` / `WM_APP_PRUNE_DONE` back to `HWND` (cancelled if `reconcile_pending` is flushed synchronously on `show` or `start_shelf_drag`).

#### 21. `./src/platform/hotkey.rs` (Create — Phase 3)
*   **Type / Scope:** Global Hotkey Registration & Validated Key Mapping
*   **Proposed Changes:** Implement `HotkeyManager` translating validated `HotkeyConfig` bindings into `RegisterHotKey` (`MOD_NOREPEAT`) / `UnregisterHotKey`, detecting `ERROR_HOTKEY_ALREADY_REGISTERED` (`1409`) for tray balloon alerts, and preserving the prior active hotkey inside `reload(new_cfg)` if the new binding is invalid or conflicts.

#### 22. `./src/platform/tray.rs` (Create — Phase 3)
*   **Type / Scope:** System Tray Controller & Context Menu
*   **Proposed Changes:** Implement `TrayController` wrapping `Shell_NotifyIconW` (`NIM_ADD`, `NIM_MODIFY`, `NIM_DELETE`, `NIF_INFO`) plus `RegisterWindowMessageW("TaskbarCreated")` re-registration. Handle left-click visibility toggling and right-click `SetForegroundWindow` + `TrackPopupMenu` + `PostMessageW(hwnd, WM_NULL, 0, 0)` exposing `Show/Hide Shelf`, checkable `Keep-Open`, `Clear Shelf`, `Open Settings` (`SettingsV1::ensure_file_exists` + `ShellExecuteW`), `Reload Settings`, `Open Log Folder` (`ShellExecuteW`), and `Exit`.

#### 23. `./src/platform/ole_drop.rs` (Create — Phase 3)
*   **Type / Scope:** Inbound OLE `IDropTarget` Implementation
*   **Proposed Changes:** Implement `OleDropTarget` via `windows_core::implement(IDropTarget)` sharing STA state with `AppWindow` via `Rc<RefCell<AppState>>`. In `DragEnter`/`DragOver`, check `is_dragging_out` and `QueryGetData(CF_HDROP)` to return `DROPEFFECT_NONE` or `DROPEFFECT_COPY` and set `drop_hover = true`. In `DragLeave`, clear `drop_hover = false` and repaint. In `Drop`, clear `drop_hover = false`, read UTF-16 paths via `DragQueryFileW`, call `ReleaseStgMedium`, and add items up to `MAX_STAGED_ITEMS = 5000` (partial-add up to `5000`, stopping and returning `LimitReached` for remaining items).

#### 24. `./src/platform/ole_drag.rs` (Create — Phase 3)
*   **Type / Scope:** Outbound Multi-Folder `IDataObject`, `IDropSource` & `SHDoDragDrop`
*   **Proposed Changes:**
    *   Implement `FloaterDataObject` (`#[implement(IDataObject)]`), `FloaterEnumFormatEtc` (`#[implement(IEnumFORMATETC)]`), and `FloaterDropSource` (`#[implement(IDropSource)]`) over an `Arc<[PathBuf]>` snapshot.
    *   `QueryGetData` & `GetData`: support `CF_HDROP` (calling `floater::core::model::strip_extended_prefix_if_short` per path and allocating a fresh `GMEM_MOVEABLE | GMEM_ZEROINIT` `DROPFILES` `HGLOBAL` per call with `pUnkForRelease = None`), `CFSTR_PREFERREDDROPEFFECT` (allocating a fresh 4-byte `DROPEFFECT_COPY` `HGLOBAL` per call), and dynamic `SetData` entries (duplicating via `OleDuplicateData` with `pUnkForRelease = None` on `GetData` so caller `ReleaseStgMedium` does not double-free).
    *   `EnumFormatEtc(DATADIR_GET)`: enumerate `CF_HDROP`, `CFSTR_PREFERREDDROPEFFECT`, and unique `FORMATETC` keys from the `SetData` store.
    *   `SetData` & `impl Drop for FloaterDataObject` (`std::ops::Drop`): compare entries by `(cfFormat, dwAspect, lindex, tymed)` ignoring `ptd`; on `fRelease == TRUE`, replace any matching entry (calling `ReleaseStgMedium` on the old one) and release all remaining entries in `impl Drop for FloaterDataObject`; on `fRelease == FALSE`, return `E_NOTIMPL`.
    *   `start_shelf_drag(hwnd, paths, sh_drag_image)`: call `IDragSourceHelper::InitializeFromBitmap`; if `CoCreateInstance` or `InitializeFromBitmap` fails, call `DeleteObject(sh_drag_image.hbmpDragImage)` before running `SHDoDragDrop(hwnd, ..., DROPEFFECT_COPY | DROPEFFECT_MOVE, &mut effect)`. Resolve performed effect on `DRAGDROP_S_DROP` in order: (1) `CFSTR_PERFORMEDDROPEFFECT`, (2) `CFSTR_LOGICALPERFORMEDDROPEFFECT`, (3) `SHDoDragDrop` out-parameter `effect`.

#### 25. `./src/platform/window.rs` (Create — Phase 3)
*   **Type / Scope:** Win32 `HWND`, `WndProc` & Mixed-DPI Window Controller
*   **Proposed Changes:** Register `"FloaterShelfWindow"` and create the `WS_POPUP` `HWND` (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), store `Rc<RefCell<AppState>>` in `GWLP_USERDATA` (freed on `WM_NCDESTROY`), register `OleDropTarget` via `RegisterDragDrop`, and route messages:
    *   **Focus & Header Move:** `WM_MOUSEACTIVATE -> MA_NOACTIVATE`; header `WM_LBUTTONDOWN` (`SetCapture` + `WM_MOUSEMOVE` `SetWindowPos`, `ReleaseCapture` on `WM_LBUTTONUP`, committing `save_merged_ui_state` exclusively inside `WM_CAPTURECHANGED`).
    *   **Inbound/Outbound Drag & Controls:** Inbound drops (`ShelfModel::add_item` + tray balloon on `LimitReached`); list `WM_LBUTTONDOWN` (guard `!items.is_empty()` -> `DragDetect` -> flush local `GetFileAttributesExW` pruning if `Keep-Open` -> `render_drag_preview` -> `start_shelf_drag` -> post-drop `Keep-Open` / `reconcile_pending` scheduling); button clicks (`Keep-Open`, `Clear All`, `Hide`, `RowRemove`); `WM_MOUSEWHEEL` (`1` row per `WHEEL_DELTA = 120`).
    *   **Hotkey, Timers, Async & DPI:** `WM_HOTKEY` (if `visible == true`, hide `HWND` + call `Renderer::release_buffers()`; if `visible == false`, flush local `GetFileAttributesExW` pruning when `Keep-Open` is active, then summon at `16.0 * scale` cursor offset clamped to `rcWork` via `SetWindowPos(..., SWP_NOACTIVATE | SWP_SHOWWINDOW)`); `WM_TIMER` (`TIMER_HIGHLIGHT_EXPIRY` 500 ms, `TIMER_PRUNE_DELAY` 300 ms); `WM_APP_METADATA_DONE` / `WM_APP_PRUNE_DONE` (verified against `normalized_key` and `clear_epoch`); `WM_DPICHANGED`; tray/wake/`TaskbarCreated`; and `WM_DESTROY`.

#### 26. `./src/main.rs` (Create — Phase 2 stub, wired in Phase 3)
*   **Type / Scope:** Application Entry Point (`#![windows_subsystem = "windows"]`)
*   **Proposed Changes:** Sequence startup and teardown on the STA thread using `floater::core::*`: initialize `Diagnostics`, acquire `SingleInstanceMutex`, enforce `PerMonitorV2` DPI awareness, load `SettingsV1`, call `OleInitialize(None)`, construct `AppWindow`, `TrayController`, and `HotkeyManager`, run the `GetMessageW` / `TranslateMessage` / `DispatchMessageW` loop, and perform ordered cleanup (`RevokeDragDrop`, `UnregisterHotKey`, `Shell_NotifyIconW(NIM_DELETE)`, final `SettingsV1` flush, and `OleUninitialize`).

#### 27. `./README.md` (Create — Phase 3)
*   **Type / Scope:** Developer & User Documentation
*   **Proposed Changes:** Document Rust toolchain prerequisites, `cargo build --release`, default `Win + \` hotkey, tray menu controls (`Open Settings`, `Reload Settings`), `%LOCALAPPDATA%\Floater\settings.json` schema with all supported `hotkey.modifiers` (`Win`, `Alt`, `Ctrl`, `Shift`) and `hotkey.vk` names (`A`–`Z`, `0`–`9`, `F1`–`F12`, `Space`, `Tab`, `Insert`, `Delete`, `Home`, `End`, `PageUp`, `PageDown`, `VK_OEM_1`–`VK_OEM_8`), `%LOCALAPPDATA%\Floater\logs\` diagnostics path, and the Windows UIPI limitation for elevated source windows.

### Verification Plan

*   **Compilation/Build:** Run `cargo check --all-targets` and `cargo build --release`; inspect the compiled binary resources to verify the embedded `PerMonitorV2` manifest and multi-DPI `.ico` resource.
*   **Unit & Integration Tests:** Run `cargo test` covering all pure-Rust modules (`./src/core/*`) and `./tests/core_behavior.rs`.
*   **Static Analysis & Linting:** Run `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` with zero warnings allowed.
*   **Test Coverage Requirement:** Achieve `>= 85%` line/region coverage across `./src/core/*` via `cargo llvm-cov`.
*   **E2E/Integration (Manual Windows 10 & Windows 11 Verification Checklist):**
    *   **RAM & GPU Isolation:** Measure Working Set via Process Explorer / Task Manager (`< 12 MB` idle in tray, `< 20 MB` active with 20+ staged files); verify zero `d3d11.dll` or `dxgi.dll` modules loaded and zero GDI/User handle leaks (`HICON` count flat across 10 drop/clear cycles).
    *   **CUJ 1 (Multi-Folder Copy Delivery):** Drop files from `C:\` and `D:\` plus a directory (verifying `"Folder"` label and folder icon), drag the full shelf into File Explorer and Chrome `<input type="file">`, verify `DROPEFFECT_COPY` default, native drag ghost thumbnail, and auto-clear/hide when `Keep-Open` is OFF.
    *   **CUJ 2 (Mid-Drag `Win + \` & Focus Preservation):** Hold LMB dragging a file in Explorer, press `Win + \`, verify the shelf spawns offset inside `rcWork` without stealing foreground focus or altering Explorer `Ctrl`/`Shift`/`Alt` drag modifiers, and drop onto the shelf.
    *   **CUJ 3 (`Shift`-Move + `Keep-Open` Pruning):** Enable `Keep-Open`, drag staged files to a same-drive Explorer folder holding `Shift`, verify Explorer moves the files (and Floater never invokes `DeleteFile`), verify moved paths are pruned via `GetFileAttributesExW` before the next drag, and confirm `Esc` drag cancellation leaves all staged items intact.
    *   **CUJ 4 (Mixed-DPI & Monitor Disconnect):** Test `Win + \` summoning and window dragging across 100% and 175% DPI monitors without size jumps; simulate a disconnected secondary monitor in `settings.json` and confirm startup clamps the shelf inside the remaining monitor's `rcWork`.
    *   **CUJ 5 (Tray Settings, Recovery & Error States):** Verify `Open Settings` creates/opens `settings.json`, `Reload Settings` updates the hotkey (and keeps the prior binding on invalid JSON or `ERROR_HOTKEY_ALREADY_REGISTERED` balloon alert), `explorer.exe` restart triggers `TaskbarCreated` tray recovery, second-instance launch wakes the existing instance, non-`CF_HDROP` drops show `DROPEFFECT_NONE`, and dragging the header writes `settings.json` once on `ReleaseCapture` (zero writes during `WM_MOUSEMOVE`).

--------------------------------------------------------------------------------

*Drafted with design review*