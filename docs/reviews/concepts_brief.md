# Floater v1: Native Windows Floating Drag-and-Drop Shelf

* **Author:** Zulvan Avito
* **Date:** 2026-12-09

## Overview

Floater is a native Windows 10 and Windows 11 desktop utility written in Pure Rust using the official Microsoft `windows` crate. It solves the daily friction of gathering local files and folders from multiple Windows sources (separate File Explorer folders, browser download directories, and screenshot folders) and delivering them in one batch to a single destination (web uploads, chat or email attachments, or directory cleanup) without repeated `Alt+Tab` switching, side-by-side Explorer windows, or temporary Desktop folders.

Windows Clipboard History (`Win+V`) holds recent text and image entries individually but cannot stage local file and folder references incrementally for batch drag-and-drop. Floater v1 closes that gap with a single, ephemeral, non-focus-stealing (`WS_EX_NOACTIVATE`) floating shelf controlled via a global shortcut (`Win + \`) and a system tray icon, running 100% offline within a strict `< 20–30 MB` RAM ceiling.

### Goldfish Brainstorm Review Status

All 7 specialized Goldfish lenses completed independent `BRAINSTORM` evaluations (executed directly in parallel because nested subagent spawning was unavailable in the synthesizer harness):

| Reviewer Lens | Status |
| :--- | :--- |
| `egm-design` (Design Critic) | completed |
| `egm-codebase-details` (Technical Details) | completed |
| `egm-zoom-out` (Contrarian / YAGNI) | completed |
| `egm-comprehension` (UX & Clarity) | completed |
| `egm-implementation-readiness` (Execution Readiness) | completed |
| `egm-structural` (Structure & Maintainability) | completed |
| `egm-inventive-catalyst` (Inventive Catalyst) | completed |

---

## Analysis

Multi-lens scrutiny confirmed the core native architecture (Pure Rust, direct ownership of Win32 `WndProc`, `WS_EX_NOACTIVATE`, and native OLE `RegisterDragDrop` / `SHDoDragDrop`) and resolved five design tensions that shaped the final v1 boundary.

### 1. Memory Budget (`< 20–30 MB`) vs. Hardware Direct2D (`D3D11`/`DXGI`)

* **Risk Identified (`egm-design`, `egm-codebase-details`, `egm-zoom-out`):** Hardware-accelerated Direct2D (`ID2D1DeviceContext` or `ID2D1HwndRenderTarget` with default target types) loads `d3d11.dll`, `dxgi.dll`, `dcomp.dll`, and vendor GPU user-mode drivers (`nvwgf2umx.dll`, `aticfx64.dll`), pushing the working set to **35–80+ MB** and waking discrete laptop GPUs. Tearing down the D3D11 device on hide introduces 100–300 ms re-initialization lag on summon; keeping it alive keeps GPU memory permanently resident while idle in the tray.
* **Resolved Architecture (`egm-inventive-catalyst`, author decision):**
  * **100% CPU Software Rendering:** v1 bans `D3D11` and `DXGI` and renders into a 32-bit premultiplied ARGB `CreateDIBSection` pixel buffer using `tiny-skia` for card geometry/highlights and GDI / DirectWrite GDI-interop (no GPU device) for text, presented via `UpdateLayeredWindow`.
  * **Idle Buffer Release:** When the shelf is hidden in the system tray, Floater keeps the lightweight `HWND` and `RegisterDragDrop` registration alive while freeing the backing `DIBSection` and transient icon bitmaps. This keeps tray-idle RAM at ~2–12 MB and active shelf RAM under ~20 MB with `< 2 ms` re-paint latency.
* **Trade-off & Guardrail:** CPU rasterization cost scales with pixel area on 4K/200% displays and requires explicit `WM_DPICHANGED` buffer invalidation plus custom layout hit-testing. Rasterizing only on state changes (drop, hover, scroll, resize) rather than running a continuous render loop keeps idle CPU near 0%.

### 2. Mid-Drag Summoning Without `WH_MOUSE_LL` Hook Fragility or Modifier Collisions

* **Risk Identified (`egm-design`, `egm-codebase-details`, `egm-implementation-readiness`, `egm-zoom-out`):**
  * Pressing a global hotkey containing `Ctrl`, `Shift`, or `Alt` while holding left-mouse-button during an Explorer drag mutates the active OLE `DoDragDrop` modifiers (`Ctrl` forces Copy, `Shift` forces Move, `Alt` triggers Link or menu cancel). Binding a bare function key like `F9` globally hijacks shortcuts in IDEs and Excel.
  * Adding an optional corner/edge hover trigger zone alongside a settings UI introduces Aero Snap collisions, monitor-seam traps, click-stealing edge windows, and fullscreen game interference (`SHQueryUserNotificationState`).
  * `WH_MOUSE_LL` global hooks risk input lag (`LowLevelHooksTimeout`), antivirus/anti-cheat heuristics, and fail across UIPI privilege boundaries.
* **Resolved Trigger Design (author decision):**
  * **v1 Scope Cut:** Corner/edge hover zones and `WH_MOUSE_LL` shake detection are deferred to v1.1+. v1 relies strictly on **one configurable Global Hotkey** and **System Tray click/menu** (plus `Ctrl+V` / tray paste if needed later, without extra global hooks).
  * **Default Hotkey (`Win + \`):** Bind `MOD_WIN | MOD_NOREPEAT` + `VK_OEM_5` by default (`settings.json` allows rebinding for non-US keyboard layouts or user preference). Using `Win` avoids `Ctrl`/`Shift`/`Alt` OLE drag-effect interference and avoids hijacking application shortcuts, while `MOD_NOREPEAT` prevents repeated repositioning while held. Startup checks `RegisterHotKey` return codes and surfaces `ERROR_HOTKEY_ALREADY_REGISTERED` via a tray alert.
  * **Cursor-Relative Spawn & Stationary Cursor Note:** On summon, the shelf queries `MonitorFromPoint` + `GetDpiForMonitor` + `MONITORINFO::rcWork` and appears at a safe cursor-relative offset clamped inside the target monitor's work area via an atomic `SetWindowPos(..., HWND_TOPMOST, ..., SWP_NOACTIVATE | SWP_SHOWWINDOW)`. Because Windows OLE only re-runs `WindowFromPoint` on `WM_MOUSEMOVE`, spawning offset from the cursor guides the user to move into the shelf rather than dropping blindly on a stationary cursor.

### 3. YAGNI Scope Cut: Local `CF_HDROP` Only in v1 (Deferring Non-File `TempDrop`)

* **Risk Identified (`egm-zoom-out`, `egm-design`, `egm-codebase-details`, `egm-implementation-readiness`):** Supporting non-file items (text, URLs, browser/clipboard images) in v1 would require multi-format `IDataObject` parsing (`CFSTR_FILEDESCRIPTORW`/`CFSTR_FILECONTENTS`, `CF_DIBV5`, `HTML Format`), PNG encoding, `.url` vs `.txt` format compromises, `%LOCALAPPDATA%\Floater\TempDrop\` collision-free batch directories, 24h TTL sweeps skipping locked files, and split outbound `IDataObject` rules (because exposing both `CF_HDROP` and `CF_UNICODETEXT` causes Chromium/Electron chat apps like Slack and Discord to upload `.txt` files instead of pasting text). Meanwhile, `Win+V` already handles single text and image clips, whereas Windows lacks a batch file/folder staging shelf.
* **Resolved Scope (author decision):** Defer non-file materialization (`TempDrop` and 24h TTL cleanup) to v1.1. Floater v1 accepts and holds **local filesystem paths (`CF_HDROP` files and folders)** only, dropping non-`CF_HDROP` payloads cleanly with `DROPEFFECT_NONE` visual feedback. This eliminates temporary disk storage, image RAM spikes, and mixed-format drag conflicts in v1.

### 4. Outbound `DoDragDrop` Policy (`DROPEFFECT_COPY` Default + `Shift` Move) & `Keep-Open` Safety

* **Risk Identified (`egm-design`, `egm-codebase-details`, `egm-comprehension`, `egm-implementation-readiness`):** In Win32 OLE, the drop target decides the performed effect from `dwOKEffects`, and Explorer runs `IFileOperation` moves asynchronously after `Drop` returns. Under standard Explorer defaults (same-drive Move), dragging staged items to a same-drive folder with `Keep-Open` enabled—or dropping to mixed targets that mishandle `DROPEFFECT_MOVE`—leaves dead source paths in the shelf and risks unintended file relocation during repeated drops.
* **Resolved Semantics (author decision — Option B):**
  * **Copy-by-Default (`DROPEFFECT_COPY`):** Outbound `SHCreateDataObject` + `SHDoDragDrop` (with `CLSID_DragDropHelper` / `IDragSourceHelper` for native drag ghost thumbnails and item count badges) sets `CFSTR_PREFERREDDROPEFFECT = DROPEFFECT_COPY` while offering `dwOKEffects = DROPEFFECT_COPY | DROPEFFECT_MOVE`. Holding **`Shift`** requests `DROPEFFECT_MOVE` for intentional directory cleanup.
  * **Zero Source-Side Deletion & Post-Move Reconciliation:** Floater never deletes files itself when `DROPEFFECT_MOVE` returns. If the user holds `Shift` to Move while `Keep-Open` is ON, Floater inspects `CFSTR_PERFORMEDDROPEFFECT` / `pdwEffect` and validates remaining shelf paths via `GetFileAttributesExW` (and optional NTFS 128-bit `FileIdInfo` / `OpenFileById` healing or pruning of moved/missing paths) before any subsequent display or `SHDoDragDrop` call.
  * **Post-Drop Transitions:** On `DRAGDROP_S_CANCEL` or `DROPEFFECT_NONE`, all items stay on the shelf and the shelf remains visible. On successful drop (`!= DROPEFFECT_NONE`), if `Keep-Open` is OFF, the shelf clears its staged items and hides; if `Keep-Open` is ON, valid items remain staged for repeated drops.

### 5. Win32/OLE Re-Entrancy, Explicit UI Hit Zones, Performance & Headless Diagnostics

* **OLE Modal Loop Safety (`egm-codebase-details`, `egm-implementation-readiness`):** The UI thread initializes COM via `OleInitialize` (STA). While `SHDoDragDrop` runs its nested modal message loop, an `is_dragging_out` guard instructs `IDropTarget::DragEnter` to return `DROPEFFECT_NONE` on self-drops, shelf items are snapshotted into an immutable payload beforehand, and incoming `WM_HOTKEY`, clear, or exit commands are queued until `SHDoDragDrop` returns.
* **Separated Window-Move vs. Drag-Out Zones (`egm-comprehension`, `egm-implementation-readiness`):** Because `WS_EX_NOACTIVATE` + `WM_MOUSEACTIVATE -> MA_NOACTIVATE` prevents focus activation (`WM_ACTIVATE (WA_INACTIVE)` and `WM_KEYDOWN` for `Esc`/`Delete` do not fire), the shelf defines explicit mouse regions:
  * **Header bar:** Dragging here repositions the floating shelf window (`SetCapture` + `WM_MOUSEMOVE` -> `SetWindowPos`) and hosts clickable `Keep-Open`, `Clear All`, and `Hide` (`×`) controls.
  * **Item list body / drag grip:** Dragging from here (`DragDetect`) initiates entire-shelf `SHDoDragDrop` (per-row partial drag-out is excluded in v1), while each row includes a clickable `Remove` button and `WM_MOUSEWHEEL` is routed to scroll the list without activating the window.
* **Fast Non-Hydrating Metadata & Shell Icons (`egm-design`, `egm-codebase-details`, `egm-zoom-out`):** To avoid loading third-party shell overlay DLLs (15–50 MB bloat), hanging on UNC network shares, blocking on recursive directory traversal, or hydrating OneDrive Files On-Demand placeholders, Floater reads sizes strictly via `GetFileAttributesExW`, displays `"Folder"` for directories, and resolves icons using `SHGetFileInfoW` with `SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX` (or a bounded `(extension, dpi)` `HICON` RAII cache calling `DestroyIcon` on clear/exit), paired with virtualized row rendering for large batches.
* **Settings Persistence, OS Lifecycle & Diagnostics (`egm-codebase-details`, `egm-implementation-readiness`):**
  * Shelf contents stay **ephemeral** across restarts, while user preferences (`Keep-Open`, hotkey binding, last window `(x, y)` / monitor) persist in `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`), clamped to `MonitorFromPoint` / `MONITORINFO::rcWork` on restore so unplugged displays never spawn the shelf off-screen.
  * Enforce single-instance via Named Mutex (`Local\FloaterSingleInstance`), recover tray icons on `TaskbarCreated`, provide a tray right-click menu (`Show/Hide Shelf`, `Keep-Open`, `Clear Shelf`, `Open Log Folder`, `Exit`), write bounded rolling logs to `%LOCALAPPDATA%\Floater\logs\` (`tracing` + `tracing-appender`) plus a `std::panic::set_hook` crash writer and `K32GetProcessMemoryInfo` diagnostics, and document that Windows UIPI blocks OLE drags from elevated (Administrator) processes into an unelevated Floater.

---

## Goals vs. Non-Goals

* **In-Scope Goals (Floater v1):**
  * Pure Rust native Win32/COM utility (`windows` crate) supporting Windows 10 (latest) and Windows 11 with `PerMonitorV2` mixed-DPI and multi-monitor work-area clamping.
  * Strict memory ceiling: `< 20–30 MB` RAM (target `< 12 MB` idle in tray, `< 20 MB` active) using 100% CPU rendering (`CreateDIBSection` + `tiny-skia` + `UpdateLayeredWindow`, zero `D3D11`/`DXGI`) with idle bitmap buffer release.
  * Single active ephemeral shelf (`WS_EX_NOACTIVATE` + `WM_MOUSEACTIVATE -> MA_NOACTIVATE`) with separate header window-move bar, entire-shelf `SHDoDragDrop` body/grip (with `IDragSourceHelper` ghost preview), Detail View (`SHGFI_USEFILEATTRIBUTES` icon, filename, O(1) file size or `"Folder"` label, per-item remove, `Clear All`, `Hide`), `Keep-Open` toggle, and cursor-position wheel scrolling.
  * Local file and folder path reference staging (`CF_HDROP` only; duplicate path handling, `GetFileAttributesExW` non-hydrating checks, and self-drop guard).
  * `DROPEFFECT_COPY` default outbound drag-out with `Shift` forcing `DROPEFFECT_MOVE`, `CFSTR_PERFORMEDDROPEFFECT` inspection, and post-Move path validation / pruning under `Keep-Open`.
  * Global Hotkey activation (`Win + \` via `MOD_WIN | MOD_NOREPEAT` + `VK_OEM_5`, rebindable) and System Tray icon (left-click toggle, right-click menu with `Exit`, `TaskbarCreated` recovery, `RegisterHotKey` collision notifications).
  * Minimal versioned preference persistence in `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`) for `Keep-Open`, hotkey binding, and clamped window position, plus single-instance mutex and bounded local diagnostics in `%LOCALAPPDATA%\Floater\logs\`.
  * 100% offline-first operation with zero accounts or network requests.

* **Out-of-Scope Non-Goals (Deferred to v1.1+ or Excluded):**
  * Electron, WebView2, Tauri, GPU-backed Rust UI toolkits (`egui`/`eframe`, default GPU `slint`), and hardware-accelerated Direct2D (`D3D11`/`DXGI`).
  * Non-file item materialization (`TempDrop` for text snippets, URLs, clipboard/browser images, `.txt`/`.url`/`.png` encoding, 24h TTL cleanup) and virtual shell streams (`CFSTR_FILEDESCRIPTORW` / `CFSTR_FILECONTENTS`) — deferred to v1.1.
  * Corner/edge hover trigger zones, native `IDropTarget` on the System Tray icon (`explorer.exe`-owned), full-edge Aero Snap triggers, and `WH_MOUSE_LL` shake gesture hooks — deferred/excluded from v1.
  * Elevated/Administrator source-to-shelf drags across Windows UIPI boundaries.
  * Persistent shelf item lists across app restarts, multi-shelf management, screen-edge docking, full-resolution image thumbnails, partial multi-select drag-out, recursive directory size scanning, cloud sharing, OCR, image resizing, PDF stitching, ZIP creation, custom scripts, folder monitoring, and built-in screenshot capture.

---

## Alternatives Weighed

* **Electron / Tauri / WebView2:** Rejected by author — violates the `< 20–30 MB` RAM ceiling, introduces UI cold-start latency, and interferes with native Win32 `WS_EX_NOACTIVATE` and OLE `DoDragDrop` ownership.
* **GPU-Backed Rust UI Toolkits (`egui`/`eframe`, default GPU `slint`):** Rejected by author — `D3D12`/`Vulkan`/`OpenGL`/`Skia` swapchains and drivers push the working set to 40–100+ MB, and external event loops (`winit`) conflict with direct `WndProc`, `WS_EX_NOACTIVATE`, and nested OLE modal loops.
* **Hardware-Accelerated Direct2D (`ID2D1DeviceContext` / `D3D11` / `DXGI`):** Rejected during Goldfish review and confirmed by author — loads GPU user-mode drivers and swapchain buffers (`35–80+ MB` working set), breaking the `< 20–30 MB` RAM budget and adding device-loss recovery complexity.
* **Plain Win32 GDI Owner-Drawn Controls (`ListBox`/`ListView`):** Rejected by author in favor of `CreateDIBSection` + `tiny-skia` + `UpdateLayeredWindow` — pure CPU `tiny-skia` retains clean custom floating card styling and per-pixel alpha corners on both Windows 10 and Windows 11 without GPU overhead.
* **Non-File Materialization (`TempDrop` + 24h TTL) in v1:** Deferred by author to v1.1 after Goldfish YAGNI and format-collision review — avoids `CF_HDROP` vs `CF_UNICODETEXT` chat-app conflicts, image RAM spikes, and temp-file cleanup complexity before the core local file-staging loop is proven.
* **Corner/Edge Hover Trigger Zone & `WH_MOUSE_LL` Shake Gesture in v1:** Deferred by author to v1.1 after Goldfish YAGNI and hook-risk review — avoids Aero Snap/multi-monitor seam conflicts, input lag (`LowLevelHooksTimeout`), antivirus heuristics, and UIPI elevation failures.
* **Native `IDropTarget` on System Tray Icon & Full-Edge Screen Strips:** Rejected by author — `Shell_NotifyIconW` tray icons belong to `explorer.exe` and cannot host `IDropTarget`, while full-edge strips disrupt Windows Aero Snap and multi-monitor cursor transitions.
* **Bare `F9` Single-Key Global Hotkey:** Rejected by author — `RegisterHotKey` intercepts `F9` globally across all running apps, hijacking IDE breakpoint toggles and Excel formula recalculation; replaced by `Win + \` (`MOD_WIN | MOD_NOREPEAT` + `VK_OEM_5`).
* **Same-Drive `Move` as Default Outbound Drag Effect:** Rejected by author in favor of `DROPEFFECT_COPY` default with `Shift` for `Move` — prevents accidental file relocation and broken paths when `Keep-Open` is active or items are dropped across multiple destinations.
* **Zero-Config Stateless v1:** Rejected by author in favor of `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`) — preserves `Keep-Open`, hotkey binding, and clamped monitor position across restarts while keeping shelf items ephemeral.

---

## Key Decisions & Staging for Next Steps

All critical v1 architectural and product decisions are locked for formal technical drafting (`/egm-draft`):

1. **Stack & Renderer:** Pure Rust (`windows` crate) + `OleInitialize` STA `WndProc` + 100% CPU `CreateDIBSection` + `tiny-skia` + `UpdateLayeredWindow` (with buffer release on hide).
2. **Core v1 Scope:** Single ephemeral `CF_HDROP` local file/folder shelf, Detail View (`SHGFI_USEFILEATTRIBUTES` icons, `GetFileAttributesExW` O(1) size / `"Folder"`), explicit window-move header vs. full-shelf `SHDoDragDrop` body (with `IDragSourceHelper`).
3. **Activation & Persistence:** Default `Win + \` (`MOD_WIN | MOD_NOREPEAT` + `VK_OEM_5`) + System Tray icon/menu; preferences stored in `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`) with `PerMonitorV2` `rcWork` clamping.
4. **Outbound Drag Policy:** Default `DROPEFFECT_COPY` (`Shift` forces `DROPEFFECT_MOVE`), zero source-side `DeleteFile`, self-drop guard, and post-Move existence validation/pruning under `Keep-Open`.
5. **Diagnostics & Reliability:** Single-instance Named Mutex, `TaskbarCreated` tray recovery, `RegisterHotKey` collision alert, and bounded rolling logs in `%LOCALAPPDATA%\Floater\logs\`.
