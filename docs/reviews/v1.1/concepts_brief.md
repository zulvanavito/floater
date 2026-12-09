# Floater v1.1 — Non-File Drops (`TempDrop`) & Cursor Shake

* **Author:** Zulvan Avito
* **Date:** 2026-12-09

## Overview

Floater v1.1 builds directly on the shipped v1 Pure-Rust single-shelf Windows 10/11 foundation (`windows` `0.58.0`, `tiny-skia`, `fontdue`, `CreateDIBSection`, `UpdateLayeredWindow`, `WS_EX_NOACTIVATE`, 100% offline, `< 30 MB` Total Working Set) to add two focused capabilities without Quick Actions (no ZIP, resize, or OCR):

1. **Non-File Drops (`TempDrop` + Clipboard + Split `IDataObject`):** Stage text snippets, URLs, and offline browser/clipboard images via drag-and-drop, shelf header `Paste`, tray `Add from Clipboard`, or global hotkey `Win + Shift + \`, with target-safe `IDataObject` format separation (per-row `"Text"` / `"File"` pre-drag toggle on single text/URL items) and bounded disk caching (`24h` TTL, `50 MB/item`, `500 MB` total cap, tray `Clear Temp Cache`).
2. **Default-On `WH_MOUSE_LL` Cursor Shake (`VK_LBUTTON`-Gated):** Automatically summon the shelf when shaking the cursor during an active drag (`VK_LBUTTON` held), isolated to a dedicated zero-allocation hook thread with fullscreen/game suppression (`SHQueryUserNotificationState`), `excluded_apps`, and a tray toggle.

Multi-shelf support is intentionally deferred to v1.2/v2.0 to preserve the single-`AppWindow` architecture and keep active RAM well below the `< 30 MB` hard ceiling.

## Analysis

Parallel Goldfish review across the architecture, codebase, YAGNI, inventive-contradiction, and readiness lenses surfaced three core technical tensions, resolved as follows:

1. **PNG Encoding Memory Spikes vs. `< 30 MB` RAM Ceiling:**
   - **Resolution:** Add the `png` crate for row-by-row streaming straight-alpha PNG encoding directly to disk in `%LOCALAPPDATA%\Floater\TempDrop\` (bypassing `tiny-skia::Pixmap::encode_png()` premultiplication loss and avoiding full-frame RGBA buffers). Stream raw `"PNG"` clipboard/drop bytes directly to disk without re-encoding when present; stream `CFSTR_FILECONTENTS` (`TYMED_ISTREAM`) on the STA thread in fixed `64 KB` chunks up to `50 MB` with `cFileName` path-traversal sanitization; handle `CF_DIB`/`CF_DIBV5` (`BI_BITFIELDS`, bottom-up/top-down, opaque `0x00` alpha repair) within a `<= 24 MB` / `4096×4096` raw DIB cap; offload encoding to a dedicated background worker (separate from `MetadataWorker`); and call `trim_working_set()` on completion.
   - **Pending-Encode Drag Behavior:** While background PNG encoding is running, the row displays `"Preparing..."` and cannot be dragged out until the `.png` file is atomically renamed on disk, preventing STA UI freezes or partial-file drags.

2. **`IDataObject` Format Splitting vs. `Alt` Modifier Collision:**
   - **Resolution:** Remove the `Alt` modifier override (which collides with Windows Shell `DROPEFFECT_LINK`). When the shelf holds **1 text or URL item**, `FloaterDataObject` defaults to `"Text"` mode, advertising only `CF_UNICODETEXT` / `CFSTR_INETURLW` so Slack, Discord, and Chrome paste inline text instead of attaching `.txt` files. A pre-drag **`"Text"` / `"File"` toggle** on that row switches the item to `"File"` mode, materializing it to `TempDrop` and advertising `CF_HDROP`. Images and multi/mixed batches (`> 1` item) always materialize to `TempDrop` and deliver via `CF_HDROP` locked to `DROPEFFECT_COPY` only.

3. **`WH_MOUSE_LL` False Positives & Silent Unhook Risk (Default ON):**
   - **Resolution:** Require `VK_LBUTTON` held down (active drag only) plus 3–4 rapid direction reversals within `400–500 ms` with minimum per-reversal travel (`>= 120` logical px) and post-summon cooldown. Run `WH_MOUSE_LL` on a dedicated `GetMessageW` thread pushing only `(x, y, wrapping_time_ms, lbutton_down)` primitives (`< 1 µs`, zero allocation/I/O/COM) and posting a custom `WM_APP_*` signal to the main `HWND`. Run `SHQueryUserNotificationState` (fullscreen/game suppression), `excluded_apps` (`GetForegroundWindow` + `QueryFullProcessImageNameW`, failing open on `ERROR_ACCESS_DENIED`), `is_dragging_out`, and `header_dragging` checks on the main thread, and log hook registration plus throttled suppression reasons to `floater.log`.

4. **`ShelfItem` Virtualization, `TempDrop` Eviction & `SettingsV1` Compatibility:**
   - **Resolution:** Distinguish `ShelfItemKind` (`LocalPath`, `TempFile`, `VirtualText`, `VirtualUrl`) so virtual items skip filesystem `GetFileAttributesExW` pruning and render synthetic icons; pass all active staged `TempDrop` paths as a pinned allowlist to `24h` TTL and `500 MB` LRU sweeps (never evicting live staged files); lock `TempDrop` drags to `DROPEFFECT_COPY` only; and keep `schema_version: 1` with `#[serde(default)]` on new v1.1 `SettingsV1` fields (`shake_enabled`, `excluded_apps`, `paste_hotkey` defaulting to `Win + Shift + \`) so v1 <-> v1.1 settings remain backward-compatible.

## Goals vs. Non-Goals

* **In-Scope Goals (Floater v1.1):**
  * Non-file drop-in (`CF_UNICODETEXT`, `CFSTR_INETURLW`, `CF_DIB`/`CF_DIBV5` up to `<= 24 MB` / `4096×4096`, `"PNG"`, offline `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` streams) plus shelf header `Paste`, tray `Add from Clipboard`, and global hotkey `Win + Shift + \`.
  * `%LOCALAPPDATA%\Floater\TempDrop\` staging (`24h` TTL startup + periodic sweep skipping locked/pinned files, `50 MB/item` and `500 MB` total LRU cap, tray `Clear Temp Cache`, `DROPEFFECT_COPY`-only lock, `"Preparing..."` non-blocking row state during background PNG encode).
  * Target-safe `IDataObject` format splitting with pre-drag `"Text"` / `"File"` row toggle on single text/URL items.
  * Default-on `WH_MOUSE_LL` cursor shake gated on `VK_LBUTTON` down, isolated to a zero-allocation hook thread, with main-thread `SHQueryUserNotificationState`, `excluded_apps`, and tray quick toggle.
* **Out-of-Scope Non-Goals:**
  * Multi-shelf support (deferred to v1.2/v2.0 to preserve single-window simplicity and `< 30 MB` RAM headroom).
  * Corner/edge screen hover triggers (dropped in favor of `Win + \` and cursor shake).
  * Quick Actions (ZIP compression, image resizing/format conversion, OCR, custom scripts).
  * HTTP downloading of remote `<img src="...">` URLs on browser drag (100% offline invariant).
  * Global `Ctrl+V` interception (incompatible with `WS_EX_NOACTIVATE`).
  * Persistent shelf item storage across app restarts or cloud sync.

## Alternatives Weighed

* **Multi-Shelf (`max_shelves = 3`) in v1.1:** Rejected by author after Goldfish review: 3 visible shelves triple `CpuSurface` + `Pixmap` allocations (`~10.5 MB` at 200% DPI), force a multi-`HWND` rewrite of `AppContext`/`SingleInstanceMutex`/`MetadataWorker`/`SettingsV1`, and threaten the `< 30 MB` RAM ceiling. Deferred to v1.2/v2.0.
* **`Alt` Modifier Override for Single Text/URL `CF_HDROP`:** Rejected by author after Goldfish review: collides with Windows Shell `DROPEFFECT_LINK` (`MK_ALT`). Replaced by an explicit pre-drag `"Text"` / `"File"` toggle on single text/URL rows.
* **Unconditional `WH_MOUSE_LL` Shake Without `VK_LBUTTON` Gate:** Rejected by author after Goldfish review: triggers false positives during normal pointer movement, text scrubbing, and creative/game apps. Gated on `VK_LBUTTON` held down.
* **Corner/Edge Screen Hover Triggers:** Rejected by author: collides with Windows Aero Snap, taskbar/Desktop Peek corners, and multi-monitor cursor transitions.
* **Global `Ctrl+V` Paste Interception:** Rejected by author: incompatible with `WS_EX_NOACTIVATE`; replaced by header `Paste`, tray `Add from Clipboard`, and `Win + Shift + \`.
* **HTTP Image Fetching on Browser Drag:** Rejected by author: violates the 100% offline invariant; extracts only local `IDataObject` image payloads and falls back to URL otherwise.
* **`tiny-skia::Pixmap::encode_png()` for Clipboard Bitmaps:** Rejected in favor of the `png` crate streaming encoder to avoid premultiplied-alpha loss and double full-frame RGBA allocations.

## Key Decisions & Staging for Next Steps

All brainstorm objections are resolved and locked for `/egm-draft`:
1. Single-shelf architecture preserved in v1.1 (multi-shelf deferred to v1.2/v2.0).
2. Streaming `png` crate + `<= 24 MB` / `4096×4096` raw DIB cap + `"Preparing..."` non-drag state during background encoding.
3. Pre-drag `"Text"` / `"File"` row toggle on single text/URL items (no `Alt` override).
4. `VK_LBUTTON`-gated `WH_MOUSE_LL` cursor shake (zero-allocation hook thread + main-thread `SHQueryUserNotificationState` / `excluded_apps` + throttled hook diagnostics).
5. Backward-compatible `SettingsV1` (`schema_version: 1` with `#[serde(default)]` on `shake_enabled`, `excluded_apps`, and `paste_hotkey`).
