# Floater v1.1 — Non-File Drops (`TempDrop`) & Cursor Shake

*   **Author:** Zulvan Avito
*   **Status:** Proposed
*   **Date:** 2026-12-09

--------------------------------------------------------------------------------

## Overview

Floater v1.1 extends the shipped v1 Rust single-shelf Windows 10/11 application (`windows` `0.58.0`, `tiny-skia`, `fontdue`, `CreateDIBSection`, `UpdateLayeredWindow`, `WS_EX_NOACTIVATE`, offline, `< 30 MB` Total Working Set) with two daily workflow additions:

1.  **Non-File Staging (`TempDrop` + Clipboard + Format-Isolated `IDataObject`):** Accept dragged text, URLs, and offline browser/clipboard images alongside local `CF_HDROP` files, add explicit clipboard intake (`Paste` header button, tray `Add from Clipboard`, and global hotkey `Win + Shift + \`), and separate outbound formats so single text/URL items paste inline in chat/editors by default while images and batches materialize into `%LOCALAPPDATA%\Floater\TempDrop\` (`24h` TTL, `50 MB/item`, `500 MB` total cap, `DROPEFFECT_COPY` only).
2.  **Default-On `WH_MOUSE_LL` Cursor Shake (`VK_LBUTTON`-Gated):** Summon the shelf when the user shakes the cursor during an active drag (`VK_LBUTTON` held), using a dedicated zero-allocation hook thread with main-thread fullscreen suppression (`SHQueryUserNotificationState`), per-app exclusions (`excluded_apps`), and a quick tray toggle.

## The Problem

Floater v1 handles local `CF_HDROP` files and folders, but two daily friction points remain:

1.  **Mixed Web + Local Workflows:** Users frequently collect a screenshot, a copied URL or text snippet, and local files before uploading or sending them together. In v1, non-`CF_HDROP` drops show `DROPEFFECT_NONE` and clipboard images/text cannot be staged onto the shelf. Conversely, unconditionally advertising `CF_HDROP` on every single text/URL item causes Chromium/Electron apps (Slack, Discord, Chrome) to attach a `.txt` file instead of pasting inline text.
2.  **One-Handed Mid-Drag Summoning:** Pressing `Win + \` mid-drag summons the shelf, but requires using the left hand on the keyboard while holding the left mouse button. A `VK_LBUTTON`-gated cursor shake allows one-handed summoning during an active drag without triggering false positives during normal pointer movement or fullscreen apps.

## Goals

*   **Offline Non-File Intake:** Accept `CF_UNICODETEXT`, `CFSTR_INETURLW`, `CF_DIB`/`CF_DIBV5` (`<= 24 MB` raw pixel buffer ceiling; `4096×4096` per-axis guard for lower-bpp or narrow bitmaps), `"PNG"`, and offline `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` streams (`<= 50 MB/item`, `<= 100 MB` total per drop) via drag-in, header `Paste`, tray `Add from Clipboard`, and `Win + Shift + \`.
*   **Format-Isolated Outbound Delivery:** Default single text/URL items to `"Text"` mode (`CF_UNICODETEXT` / `CFSTR_INETURLW` only), provide a pre-drag `"Text"` / `"File"` toggle on that row to switch to `CF_HDROP` without colliding with Windows `Alt` (`DROPEFFECT_LINK`), and deliver images or multi/mixed batches via `TempDrop` `CF_HDROP` locked to `DROPEFFECT_COPY`.
*   **Non-Blocking `TempDrop` Lifecycle:** Encode `CF_DIB`/`CF_DIBV5` row-by-row with the `png` crate on a background worker (`"Preparing..."` row state while encoding), enforce `24h` TTL + `500 MB` LRU cap (pinning live staged files and skipping locked files), and provide tray `Clear Temp Cache`.
*   **Safe Cursor Shake:** Enable `WH_MOUSE_LL` shake detection by default gated on `VK_LBUTTON` held down, with zero allocation/I/O/COM in the hook callback, dynamic hook lifecycle (`Option<MouseHookThread>`), main-thread `SHQueryUserNotificationState` + `excluded_apps` checks, tray toggle, and throttled diagnostics.
*   **Strict v1 Invariants Preserved:** Single-shelf `AppWindow`, `WS_EX_NOACTIVATE`, `< 30 MB` Total Working Set hard ceiling (`< 20 MB` active), `0` HTTP requests, and backward-compatible `SettingsV1` (`schema_version: 1` with `#[serde(default)]`).

## Non-Goals

*   **Multi-Shelf Support:** Deferred to v1.2/v2.0 to avoid tripling surface memory and rewriting single-window ownership.
*   **Corner/Edge Screen Hover Triggers:** Excluded in favor of `Win + \` and `VK_LBUTTON`-gated cursor shake.
*   **Quick Actions:** No ZIP archiving, image resizing/format conversion, OCR, or custom scripts.
*   **Network Image Fetching:** Dragging an `<img src="...">` from a browser never performs HTTP downloads; if no local bitmap/stream/file payload is present, it falls back to staging the URL.
*   **Global `Ctrl+V` Interception:** Incompatible with `WS_EX_NOACTIVATE` and OS-wide paste behavior.

## Critical User Journeys (CUJs)

### CUJ 1: Clipboard Screenshot & Browser Text Staging (`Paste` / `Win + Shift + \`)

*   **Given:** The user copies a screenshot (Win+Shift+S) or highlights text/URL in a browser.
*   **When:** The user presses `Win + Shift + \`, clicks `Paste` in the shelf header, or clicks `Add from Clipboard` in the tray menu.
*   **Then:** Text/URLs stage immediately as virtual items (`"Text"` mode). Clipboard bitmaps (`"PNG"` or `CF_DIB`/`CF_DIBV5`) show `"Preparing..."` while streaming to `%LOCALAPPDATA%\Floater\TempDrop\*.png` on the background encoder, then become draggable without freezing the UI or exceeding `< 30 MB` RAM.

### CUJ 2: Single Text/URL Inline Paste vs. File Mode Toggle

*   **Given:** The shelf contains 1 staged text snippet or URL in default `"Text"` mode.
*   **When:** The user drags the row into Slack/Discord/Chrome without toggling, or toggles the row to `"File"` and drags it into File Explorer.
*   **Then:** In `"Text"` mode, `FloaterDataObject` advertises only `CF_UNICODETEXT` / `CFSTR_INETURLW`, so Slack/Discord pastes inline text rather than attaching a `.txt` file. In `"File"` mode, it materializes a `.txt`/`.url` in `TempDrop` and delivers via `CF_HDROP` (`DROPEFFECT_COPY` only).

### CUJ 3: Mixed Local Files + Browser Image Batch Delivery

*   **Given:** The shelf holds local files (`C:\Work\spec.pdf`) alongside a dragged browser image (`CF_DIB` / `CFSTR_FILECONTENTS`) and a text snippet.
*   **When:** The user drags the full shelf into File Explorer or a browser upload form.
*   **Then:** All non-file items materialize into `TempDrop` and the full batch is delivered together via `CF_HDROP` (`DROPEFFECT_COPY` only, never `Move`), leaving `TempDrop` files intact until `24h` TTL / `500 MB` LRU / manual `Clear Temp Cache`.

### CUJ 4: One-Handed `WH_MOUSE_LL` Cursor Shake Summon & Suppression

*   **Given:** `shake_enabled: true` (default) and the shelf is hidden.
*   **When:** The user holds `VK_LBUTTON` to drag a file in Explorer and shakes the cursor (3–4 reversals within `400–500 ms`), vs. shaking while browsing without `VK_LBUTTON`, in a fullscreen game, or in an `excluded_apps` process.
*   **Then:** Active-drag shakes summon the shelf near the cursor without stealing focus (`WS_EX_NOACTIVATE`) and respect post-summon cooldown. Idle movement, fullscreen games (`SHQueryUserNotificationState`), and `excluded_apps` suppress summoning without cursor stutter.

--------------------------------------------------------------------------------

## Technical Plan (Architecture)

### 1. System Architecture & Threading Model

Floater v1.1 preserves the single-`AppWindow` STA UI architecture from v1 (`AppWindow` owns the `HWND` lifecycle, `AppContext` holds immutable window metadata plus separate `RefCell<AppState>` and `RefCell<Renderer>`, and `AppState` owns mutable UI state, `TempDropWorker`, and `Option<MouseHookThread>`). `TempDropWorker` runs on a separate thread from `MetadataWorker` so blocking UNC/network-share metadata lookups in `MetadataWorker` never stall local PNG encoding or `TempDrop` sweeps.

```text
+-----------------------------------------------------------------------------+
|                    MouseHookThread (Dynamic when shake_enabled)             |
|  SetWindowsHookExW(WH_MOUSE_LL) + GetMessageW loop (zero alloc/COM/I/O)     |
|  Detects VK_LBUTTON held + >= 3 reversals (450 ms, >=120 px, cooldown)      |
+--------------------------------------+--------------------------------------+
                                       | PostMessageW(WM_APP_SHAKE_TRIGGER)
                                       v
+-----------------------------------------------------------------------------+
|                         Main STA Thread (AppContext)                        |
|  WndProc / TrayController / HotkeyManager (ID 1: Toggle, ID 2: Paste)       |
|  Guards on WM_APP_SHAKE_TRIGGER: SHQueryUserNotificationState +             |
|    excluded_apps + !visible + !dragging_out + !header_dragging              |
|  OleDropTarget (CF_HDROP, PNG, CF_DIB/V5, FILECONTENTS, URL, UNICODETEXT)   |
|  FloaterDataObject (Split Text/URL vs TempDrop CF_HDROP; Copy-only lock)    |
|  Renderer (tiny-skia + fontdue + IconCache + CpuSurface)                    |
+-------------------+----------------------------------+----------------------+
                    | mpsc::Sender                     | mpsc::Sender
                    v                                  v
+-----------------------------------+  +--------------------------------------+
|       MetadataWorker (v1)         |  |      TempDropWorker (v1.1)           |
|  UNC metadata + delayed prune     |  |  Streaming `png` encoder (<=24 MB    |
|  (LocalPath & TempFile only)      |  |  raw DIB) + 24h TTL & 500 MB LRU     |
|  -> WM_APP_METADATA/PRUNE_DONE    |  |  -> WM_APP_TEMP_READY                |
+-----------------------------------+  +--------------------------------------+
```

### 2. Data Model (`ShelfItemKind`), Deduplication & Non-Blocking Encoding

*   **Item Variants (`ShelfItemKind`):**
    *   `LocalPath`: Existing v1 local or UNC filesystem reference.
    *   `TempFile`: Materialized file inside `%LOCALAPPDATA%\Floater\TempDrop\` (`.png`, `.txt`, `.url`, or streamed attachment).
    *   `VirtualText` (`Text` default or `File`): In-memory UTF-8 text snippet.
    *   `VirtualUrl` (`Text` default or `File`): In-memory HTTP/HTTPS/URI link.
    *   `PendingImage`: Placeholder row while `TempDropWorker` encodes a clipboard/dragged DIB to `.png` (displays `"Preparing..."`).
*   **Content-Hash Deduplication:** Non-file items compute a 64-bit content hash over their payload so duplicate pastes or drops trigger the existing `500 ms` row highlight instead of duplicating entries.
*   **Pruning Exemption & Drag Readiness:** Filesystem pruning (`ShelfModel::prune_missing` and delayed post-`Move` checks) validates only `LocalPath` and `TempFile` items, leaving virtual and pending items untouched. Outbound drag initiation refuses to start `SHDoDragDrop` while any `PendingImage` row is encoding. When `TempDropWorker` finishes, it posts `WM_APP_TEMP_READY`: on success, the matching `PendingImage` upgrades to `TempFile`; on decode/encode failure, it is removed from the shelf, logged, and surfaced via a tray warning so remaining items are never blocked. Header `Clear All`, row `Remove`, and `Clear Temp Cache` all advance `clear_epoch` to discard stale in-flight encoder outputs.

### 3. Non-File Intake (`OleDropTarget`, Clipboard) & `TempDrop` Lifecycle

*   **Intake Format Priority (Drop-In & Clipboard):**
    1.  `CF_HDROP` -> `LocalPath` (existing v1 path).
    2.  `"PNG"` -> copy raw PNG bytes (`<= 50 MB`) directly to `TempDrop` without re-encoding.
    3.  `CF_DIBV5` / `CF_DIB` -> validate `<= 24 MB` raw pixel buffer (`~2450×2450` at 32bpp, with `4096×4096` per-axis guard for narrower or lower-bpp images) on the STA thread, enqueue `PendingImage` to `TempDropWorker` for row-by-row straight-alpha PNG streaming (supporting `BI_BITFIELDS`, bottom-up/top-down orientation, and opaque `0x00` alpha repair), and trim the working set on completion.
    4.  `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` -> read synchronously on the STA thread in bounded chunks (`<= 50 MB/item`, `<= 100 MB` total per drop), sanitize filenames against path traversal and collisions, write atomically into `TempDrop`, and stage as `TempFile`.
    5.  `CFSTR_INETURLW` -> `VirtualUrl`.
    6.  `CF_UNICODETEXT` -> classify single-line `http://`/`https://` strings as `VirtualUrl`, otherwise `VirtualText`.
*   **Clipboard Access (`Paste` / `Add from Clipboard` / `Win + Shift + \`):** Uses bounded `OpenClipboard` retries with an RAII close guard, extracts the highest-priority format above, and reveals the shelf non-activatingly if hidden.
*   **`TempDrop` TTL, Quota & Manual Clear:**
    *   Directory: `%LOCALAPPDATA%\Floater\TempDrop\`.
    *   **Startup & Periodic (`1h`) Sweep:** Deletes files older than `24 hours`, then evicts oldest files if total size exceeds `500 MB`. Active `TempFile` paths staged on the shelf (including `.txt`/`.url` files materialized for a drag) are pinned against eviction, and files locked by an active upload (`ERROR_SHARING_VIOLATION`) are skipped.
    *   **Tray `Clear Temp Cache`:** Removes all `TempFile` and `PendingImage` rows from the shelf, advances `clear_epoch`, preserves `LocalPath` rows, and deletes all unlocked files in `TempDrop`.

### 4. Header UI, Pre-Drag Row Toggle & Format-Isolated `FloaterDataObject`

*   **Header & Row Layout Additions:**
    *   Add a `Paste` button in the header between the item-count badge and `Clear`.
    *   When the shelf holds 1 `VirtualText` or `VirtualUrl` item, render a compact `"Text"` / `"File"` toggle chip on that row to switch its outbound mode before dragging.
    *   Render synthetic vector badges in `IconCache` for virtual and pending items instead of querying `SHGetFileInfoW` with an empty extension.
*   **Outbound `FloaterDataObject` & `DROPEFFECT_COPY` Lock:**
    *   **Single `VirtualText` / `VirtualUrl` in `Text` mode:** Advertise only `CF_UNICODETEXT` (and `CFSTR_INETURLW` for `VirtualUrl`), omitting `CF_HDROP` so Slack, Discord, and Chrome paste inline text/links.
    *   **Single item in `File` mode, any `TempFile`, or any batch (`> 1` item) containing non-file items:** Materialize virtual text/URLs to `TempDrop` via `TempDropWorker` (pinned against sweeps) before starting `SHDoDragDrop`, then advertise `CF_HDROP` + `CFSTR_PREFERREDDROPEFFECT` (`DROPEFFECT_COPY`)—keeping `ole_drag` decoupled from disk I/O.
    *   Whenever any item in the drag batch is `TempFile` or `Virtual*`, invoke `SHDoDragDrop` with `DROPEFFECT_COPY` only (never `DROPEFFECT_MOVE`).

### 5. `WH_MOUSE_LL` Cursor Shake & Backward-Compatible `SettingsV1`

*   **Hook Thread & Kinematics:** `Option<MouseHookThread>` is spawned only when `shake_enabled == true` and torn down when toggled off. Its callback performs zero heap allocations, I/O, or COM calls: it requires `VK_LBUTTON` held down, tracks directional reversals scaled by a cached system DPI, and posts `WM_APP_SHAKE_TRIGGER` to `HWND` after `>= 3` reversals (`>= 120` logical px each) within `450 ms`, subject to a `1500 ms` cooldown.
*   **Main-Thread Suppression & Diagnostics:** On `WM_APP_SHAKE_TRIGGER`, the STA thread verifies `shake_enabled`, shelf hidden, no active outgoing drag or header move (`Keep-Open` pin state preserved), `SHQueryUserNotificationState() == QUNS_ACCEPTS_NOTIFICATIONS`, and foreground process executable name (`.exe` basename, failing open on `ERROR_ACCESS_DENIED`) not in `excluded_apps`. Logs hook registration and throttled (`>= 5s`) suppression reasons to `floater.log`.
*   **Multi-Hotkey & `SettingsV1` Compatibility:** `HotkeyManager` manages `HOTKEY_ID_TOGGLE = 1` (`Win + \`) and `HOTKEY_ID_PASTE = 2` (`Win + Shift + \`), surfacing the same tray conflict balloon on registration failure. `SettingsV1` keeps `schema_version: 1` with `#[serde(default)]` on `shake_enabled` (`true`), `excluded_apps` (`[]`, JSON-only without UI), and `paste_hotkey` (`{ "modifiers": ["Win", "Shift"], "vk": "VK_OEM_5" }`).

## Alternatives Considered

### Alternative A: Multi-Shelf Support (`max_shelves = 3`) in v1.1

*   **Pros:** Lets users separate unrelated file batches into distinct floating cards simultaneously.
*   **Cons:** Three visible shelves at 175–200% DPI allocate three separate `tiny-skia::Pixmap` and `CreateDIBSection` buffers (`~10.5 MB` for surfaces alone), require rewriting single-window ownership (`AppContext`, `SingleInstanceMutex` wake lookup, `MetadataWorker` routing, `SettingsV1::last_position`), and create ambiguous `Win + \` / `Win + Shift + \` visibility semantics.
*   **Reason for Rejection:** Threatens the `< 30 MB` hard RAM ceiling and adds architectural complexity to v1.1; deferred by author to v1.2/v2.0.

### Alternative B: `Alt` Modifier Key Override for Single Text/URL `CF_HDROP`

*   **Pros:** Requires no extra row UI control to force a single text or URL item out as a `.txt` or `.url` file.
*   **Cons:** Windows OLE drag-and-drop reserves `MK_ALT` (`Alt` held during drag) for `DROPEFFECT_LINK` (creating shortcuts in Explorer), which collides with `DROPEFFECT_COPY` and causes no-drop cursors or unintended `.lnk` shortcut creation.
*   **Reason for Rejection:** Replaced by author with an explicit pre-drag `"Text"` / `"File"` toggle chip on single text/URL rows.

### Alternative C: Unconditional `WH_MOUSE_LL` Cursor Shake Without `VK_LBUTTON` Gate

*   **Pros:** Allows summoning the shelf before picking up a file by shaking an idle mouse cursor.
*   **Cons:** Rapid pointer movement, text scrubbing, and canvas panning in creative or browser apps routinely produce 3–4 direction reversals within `450 ms`, causing frequent unwanted popups when shake is enabled by default.
*   **Reason for Rejection:** Gated shake detection by author on `VK_LBUTTON` held down so only active drags trigger cursor shake.

### Alternative D: Corner/Edge Screen Hover Triggers

*   **Pros:** Provides a fixed spatial target on screen without pressing keys or shaking.
*   **Cons:** Collides with Windows Aero Snap, Windows 11 Desktop Peek / Start / Widgets corners, and multi-monitor cursor transitions.
*   **Reason for Rejection:** Rejected by author as unnecessary alongside `Win + \` and `VK_LBUTTON`-gated cursor shake.

### Alternative E: Global `Ctrl+V` Interception & HTTP Browser Image Fetching

*   **Pros:** Lets users paste via `Ctrl+V` while hovering over the shelf and turns remote `<img>` drags without bitmap payloads into `.png` files.
*   **Cons:** `WS_EX_NOACTIVATE` windows never hold foreground keyboard focus, so intercepting `Ctrl+V` globally would hijack paste across the OS; fetching remote URLs over HTTP breaks the offline invariant and introduces network latency/TLS failures.
*   **Reason for Rejection:** Replaced `Ctrl+V` with header `Paste`, tray `Add from Clipboard`, and `Win + Shift + \`, and restricted browser image extraction by author to offline `IDataObject` payloads (`CF_HDROP`, `PNG`, `CF_DIB`/`CF_DIBV5`, `CFSTR_FILECONTENTS`).

### Alternative F: `tiny-skia::Pixmap::encode_png()` for Clipboard Bitmaps

*   **Pros:** Reuses an existing dependency in `Cargo.toml` without adding the `png` crate.
*   **Cons:** `tiny-skia::Pixmap` requires premultiplied RGBA and allocates a full-frame `Vec<u8>` buffer alongside the `STGMEDIUM` DIB, losing straight-alpha precision and spiking memory on large screenshots.
*   **Reason for Rejection:** Replaced by author with the `png` crate streaming encoder feeding scanlines row-by-row directly to disk within the `<= 24 MB` raw DIB cap.

--------------------------------------------------------------------------------

## Non-Functional Requirements

*   **Memory & CPU Budget:** Total Working Set must remain `< 30 MB` (`< 20 MB` active, `< 12 MB` idle in tray). `TempDropWorker` streams DIB rows into `png` without full-frame RGBA duplication and calls `trim_working_set()` after encoding jobs finish.
*   **Input Queue Latency:** `WH_MOUSE_LL` callback on `MouseHookThread` must complete in `< 1 µs` with zero heap allocations, zero disk/registry I/O, and zero COM calls to avoid `LowLevelHooksTimeout` cursor stutter.
*   **Offline Security & Path Safety:** Zero network calls; `CFSTR_FILEDESCRIPTORW::cFileName` is sanitized against path traversal (`..\`, `/`, drive letters) and collisions before writing to `%LOCALAPPDATA%\Floater\TempDrop\`.
*   **Backward Compatibility & Observability:** `SettingsV1` preserves `schema_version: 1` with `#[serde(default)]` for v1.1 fields; `floater.log` (`2 × 512 KB`) logs hook lifecycle, throttled shake suppression reasons (`>= 5s`), inbound format choices, `TempDrop` cap/TTL evictions, and `job_id` errors.

## Risks & Mitigations

*   **Silent `WH_MOUSE_LL` Unhook or EDR/Anti-Cheat Friction:** Windows silently unhooks slow low-level hooks on timeout, and security/anti-cheat software may flag global hooks. *Mitigation:* Keep callback under `< 1 µs` on a dedicated `GetMessageW` thread, tear down `MouseHookThread` completely when `shake_enabled == false`, log hook setup failures, and keep `Win + \` + tray menu always active as fallback.
*   **UIPI Blocking Over Elevated Windows:** Windows UIPI blocks `WH_MOUSE_LL` and OLE drags from elevated (Administrator) processes into unelevated Floater. *Mitigation:* Document UIPI behavior in `README.md` (`Win + \` remains available; elevated sources display the OS no-drop cursor).
*   **`OpenClipboard` Lock Contention:** Clipboard managers or RDP sessions can transiently hold the clipboard lock (`ERROR_ACCESS_DENIED`). *Mitigation:* Retry `OpenClipboard` (`5 × 10 ms`) with an RAII `CloseClipboard` guard, logging and skipping if still locked.
*   **`TempDrop` Disk Exhaustion / Locked Uploads / Encode Failures:** Large virtual drops or failed DIB decodes could exhaust disk or leave stuck rows. *Mitigation:* Enforce `24 MB` raw DIB, `50 MB/item`, `100 MB/drop`, and `500 MB` total caps with `24h` TTL sweeps (skipping locked files) and remove failed `PendingImage` rows via `fail_pending_image` + tray alert.

--------------------------------------------------------------------------------

## Additional Resources

*   v1.1 Brainstorm Brief: [concepts_brief.md](../reviews/v1.1/concepts_brief.md)
*   v1 Baseline Design: [floater-v1.md](./floater-v1.md)

## Future Improvements

*   **Multi-Shelf Support (v1.2+):** Support 2–3 concurrent shelves sharing `FontRenderer` and `IconCache` with per-shelf `CpuSurface` isolation.
*   **NTFS File-ID Path Healing:** Resolve same-volume `Shift`-`Move` destinations under `Keep-Open` (pin mode keeping staged items after drop-out) via 128-bit `FileIdInfo` / `OpenFileById`.
*   **Full Unicode/CJK/Emoji Shaping:** Optional CPU DirectWrite (`IDWriteBitmapRenderTarget` without `D3D11`/`D2D1`) fallback if `fontdue` glyph coverage proves limiting.

--------------------------------------------------------------------------------

## Detailed Implementation Plan

### Implementation Phases & Checkpoints

1. **Phase 1 — Core Model, Layout, Settings & Unit Tests (`./Cargo.toml`, `./src/core/*`, `./tests/core_behavior.rs`):** Add `png = "0.17.16"`, `ShelfItemKind` + 64-bit FNV-1a deduplication + `TempDrop` materialization helpers, `PasteBtn` / `RowModeToggle` layout geometry, `SettingsV1` backward-compatible v1.1 fields, and unit/integration tests.
   * *Phase 1 Checkpoint:* `cargo test --lib --test core_behavior` and `cargo clippy --lib --tests -- -D warnings`.
2. **Phase 2 — `TempDrop` Worker, DIB/PNG Streaming & Synthetic Icons (`./src/platform/mod.rs`, `./src/platform/temp_drop.rs`, `./src/render/icons.rs`, `./src/render/mod.rs`):** Expose `pub mod temp_drop;` + `temp_drop_dir_path()`, implement streaming `png` encoding (`<= 24 MB` raw DIB, `4096×4096` per-axis guard), `24h` TTL / `500 MB` LRU eviction with pinned-allowlist protection, synthetic icons for virtual items, and `Paste` / `"Text"`-`"File"` / `"Preparing..."` rendering.
   * *Phase 2 Checkpoint:* `cargo check --lib --tests` and `cargo test --lib --test core_behavior`.
3. **Phase 3 — Cursor Shake Hook, Clipboard/OLE Intake, Split `IDataObject` & Wiring (`./src/platform/mouse_hook.rs`, `./src/platform/hotkey.rs`, `./src/platform/tray.rs`, `./src/platform/ole_drop.rs`, `./src/platform/ole_drag.rs`, `./src/platform/window.rs`, `./README.md`):** Wire dynamic `Option<MouseHookThread>`, multi-ID `HotkeyManager`, clipboard extraction, `CFSTR_FILECONTENTS` / `CF_DIB` / URL / text drops, split `FloaterDataObject` (`DROPEFFECT_COPY` lock for `TempDrop`), `reload_settings_from_disk`, tray `Add from Clipboard` / `Clear Temp Cache` / `Shake to Show`, and updated docs.
   * *Phase 3 Checkpoint:* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, and `cargo build --release`.

### Target Files to Create/Modify

#### 1. `./Cargo.toml` (Modify — Phase 1)
*   **Type / Scope:** Rust Package Manifest
*   **Proposed Changes:** Add `png = "0.17.16"` under `[dependencies]` (reusing the version already present in `Cargo.lock` for row-by-row straight-alpha PNG streaming). All required `windows` (`0.58.0`) features (`Win32_System_DataExchange`, `Win32_UI_Shell`, `Win32_System_Threading`, `Win32_Graphics_Gdi`, `Win32_System_Memory`, `Win32_UI_WindowsAndMessaging`) are already enabled.

#### 2. `./src/core/model.rs` (Modify — Phase 1)
*   **Type / Scope:** Core Item Model, Content Hashing & Materialization Naming
*   **Proposed Changes:**
    *   Add `TextDragMode { Text, File }` and `ShelfItemKind { LocalPath, TempFile, VirtualText { text: String, mode: TextDragMode }, VirtualUrl { url: String, mode: TextDragMode }, PendingImage { job_id: u64 } }`.
    *   Extend `ShelfItem` with `kind: ShelfItemKind`. Use `PathBuf::new()` for `raw_path` and `("__text", false)` / `("__url", false)` / `("__pending", false)` for `icon_key` when constructing `VirtualText`, `VirtualUrl`, and `PendingImage` items.
    *   Add `fnv1a_64(bytes: &[u8]) -> u64`, `normalized_text_key(text: &str) -> String` (`"text:<hex16>"`), `normalized_url_key(url: &str) -> String` (`"url:<hex16>"`), `normalized_image_key(hash: u64) -> String` (`"img:<hex16>"`), and `temp_filename_for_item(kind) -> String` (`snippet-<hash16>.txt`, `link-<hash16>.url`).
    *   Add `ShelfModel::has_pending_items() -> bool`, `ShelfModel::toggle_row_mode(index: usize) -> bool`, `ShelfModel::remove_temp_items() -> usize` (removing only `TempFile` and `PendingImage` items while preserving `LocalPath`, `VirtualText`, and `VirtualUrl`), `ShelfModel::active_temp_paths() -> Vec<PathBuf>`, `ShelfModel::resolve_pending_image(job_id: u64, path: PathBuf, size_bytes: u64, normalized_key: String) -> bool`, and `ShelfModel::fail_pending_image(job_id: u64) -> bool`.
    *   Update `ShelfModel::prune_missing` itself to unconditionally retain `VirtualText`, `VirtualUrl`, and `PendingImage` items, calling `exists_fn(&item.raw_path)` only for `LocalPath` and `TempFile`.

#### 3. `./src/core/layout.rs` (Modify — Phase 1)
*   **Type / Scope:** Header `PasteBtn` & Conditional `RowModeToggle` Geometry
*   **Proposed Changes:**
    *   Add `HitTarget::PasteBtn` and `HitTarget::RowModeToggle(usize)`.
    *   Adjust header 96-DPI rects: `keep_open_btn_rect` (`x: 8, y: 10, w: 58, h: 24`), `item_count_badge_rect` (`x: 70, y: 10, w: 56, h: 24`), `paste_btn_rect` (`x: 162, y: 10, w: 54, h: 24`), `clear_all_btn_rect` (`x: 222, y: 10, w: 52, h: 24`), `hide_btn_rect` (`x: 280, y: 10, w: 30, h: 24`).
    *   Add `row_mode_toggle_rect(vis_idx, dpi)` (`x: 194, y: row_y + 10, w: 42, h: 24`) and narrow `row_text_rect` (`w: 146`) / `row_size_rect` (`x: 240, w: 38`) when `single_toggleable == true` (`items.len() == 1` and item is `VirtualText` or `VirtualUrl`). Update `hit_test(x, y, scroll_offset, item_count, single_toggleable, dpi)` to return `HitTarget::PasteBtn` / `HitTarget::RowModeToggle(abs_idx)`.

#### 4. `./src/core/settings.rs` (Modify — Phase 1)
*   **Type / Scope:** Backward-Compatible v1.1 Settings (`schema_version: 1`)
*   **Proposed Changes:**
    *   Add `#[serde(default = "default_true")] pub shake_enabled: bool`, `#[serde(default)] pub excluded_apps: Vec<String>`, and `#[serde(default = "default_paste_hotkey")] pub paste_hotkey: HotkeyConfig` (default `modifiers: ["Win", "Shift"]`, `vk: "VK_OEM_5"`) to `SettingsV1`, keeping `SETTINGS_SCHEMA_VERSION = 1`.
    *   Validate both `hotkey` and `paste_hotkey` in `parse_and_validate`, normalize `excluded_apps` entries to lowercase `.exe` basenames, and add `SettingsV1::save_merged_ui_and_shake_state(path: &Path, keep_open: bool, shake_enabled: bool, last_position: Option<WindowPosition>) -> Result<SaveOutcome, SettingsError>` preserving `excluded_apps`, `hotkey`, and `paste_hotkey` during read-modify-merge.

#### 5. `./src/core/state.rs` (Modify — Phase 1)
*   **Type / Scope:** Deferred Commands for Shake & Temp Cache
*   **Proposed Changes:** Add `DeferredCmd::PasteFromClipboard` and `DeferredCmd::ClearTempCache` so hotkey paste and tray temp clear commands arriving mid-`SHDoDragDrop` execute after `SHDoDragDrop` unwinds.

#### 6. `./src/platform/mod.rs` (Modify — Phase 2)
*   **Type / Scope:** `TempDrop` Module Export & Directory Helper
*   **Proposed Changes:** Export `pub mod temp_drop;` and add `temp_drop_dir_path() -> PathBuf` returning `%LOCALAPPDATA%\Floater\TempDrop`.

#### 7. `./src/platform/temp_drop.rs` (Create — Phase 2)
*   **Type / Scope:** `TempDropWorker`, Streaming PNG Encoder & `24h` TTL / `500 MB` LRU Janitor
*   **Proposed Changes:**
    *   Constants: `MAX_TEMP_ITEM_BYTES = 50 * 1024 * 1024`, `MAX_VIRTUAL_DROP_TOTAL_BYTES = 100 * 1024 * 1024`, `MAX_TEMP_DIR_BYTES = 500 * 1024 * 1024`, `MAX_RAW_DIB_BYTES = 24 * 1024 * 1024`, `MAX_IMAGE_DIM = 4096`, `TEMP_TTL_SECS = 24 * 3600`.
    *   Implement `TempDropWorker` on a dedicated `std::thread::spawn` channel reading `EncodeDib { job_id, clear_epoch, content_hash, raw_dib_bytes }`, `Sweep { pinned_paths: HashSet<PathBuf> }`, and `ClearAllUnlocked` + `Shutdown` in `Drop`.
    *   Decode `BITMAPINFOHEADER` / `BITMAPV5HEADER` (`BI_RGB`, `BI_BITFIELDS`, bottom-up vs. top-down, opaque `0x00` alpha repair) row-by-row into `png::Encoder` writing to `image-<hash16>.png.tmp` and atomically renaming to `image-<hash16>.png`, posting `WM_APP_TEMP_READY` with `TempJobOutcome::Ready { job_id, clear_epoch, path, size_bytes, normalized_key }` or `TempJobOutcome::Failed { job_id, clear_epoch, error }` to `HWND`, and calling `trim_working_set()`.
    *   Provide synchronous `write_temp_text`, `write_temp_url`, `write_raw_png`, and `sanitize_virtual_filename` (stripping `..\`, `/`, `:`, and control chars, appending a unique suffix if a distinct-content file already exists at that name).
    *   Implement `24h` TTL + `500 MB` LRU eviction skipping `pinned_paths` and files returning `ERROR_SHARING_VIOLATION`, logging evictions and rejections to `floater.log`.

#### 8. `./src/render/icons.rs` & `./src/render/mod.rs` (Modify — Phase 2)
*   **Type / Scope:** Synthetic Virtual Icons, `Paste` Button, `"Text"`/`"File"` Chip & `"Preparing..."` Row
*   **Proposed Changes:**
    *   In `icons.rs`, render synthetic `tiny-skia` vector badges for virtual keys (`"__text"`, `"__url"`, `"__pending"`) rather than calling `SHGetFileInfoW` with an empty extension.
    *   In `render/mod.rs`, draw header `"Paste"` button, render `"Preparing..."` in secondary text color for `PendingImage`, and render the `"Text"` / `"File"` toggle chip when `items.len() == 1` and the item is `VirtualText` or `VirtualUrl`.

#### 9. `./src/platform/mouse_hook.rs` (Create — Phase 3)
*   **Type / Scope:** Dedicated `WH_MOUSE_LL` Cursor Shake Thread
*   **Proposed Changes:**
    *   Manage `MouseHookThread` dynamically via `Option<MouseHookThread>` (spawned only when `shake_enabled == true`, exited via `PostThreadMessageW(tid, WM_QUIT, ...)` + `join()` when disabled or dropped).
    *   Inside `low_level_mouse_proc`: zero heap allocations, zero I/O, zero COM. Ignore injected events (`LLMHF_INJECTED`); verify `GetAsyncKeyState(VK_LBUTTON) < 0`; scale physical `MSLLHOOKSTRUCT.pt` deltas using a cached `AtomicU32` system DPI (`GetDpiForSystem()`); track horizontal/vertical direction reversals (`>= 120` logical px per reversal within `450 ms` using `wrapping_sub` on `MSLLHOOKSTRUCT.time`, `>= 3` reversals, `1500 ms` cooldown) and `PostMessageW(hwnd, WM_APP_SHAKE_TRIGGER, 0, 0)`.
    *   Expose `is_fullscreen_app_active() -> bool` (`SHQueryUserNotificationState() != QUNS_ACCEPTS_NOTIFICATIONS`) and `foreground_exe_lowercase() -> Option<String>` (`GetForegroundWindow` -> `GetWindowThreadProcessId` -> `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` -> `QueryFullProcessImageNameW`, failing open on `ERROR_ACCESS_DENIED`) for main-thread evaluation on `WM_APP_SHAKE_TRIGGER`.

#### 10. `./src/platform/hotkey.rs` & `./src/platform/tray.rs` (Modify — Phase 3)
*   **Type / Scope:** Multi-Hotkey Registration & Tray Actions
*   **Proposed Changes:**
    *   Generalize `HotkeyManager` to manage `HOTKEY_ID_TOGGLE = 1` (`Win + \`) and `HOTKEY_ID_PASTE = 2` (`Win + Shift + \`) with transactional rollback and tray conflict alerts per ID.
    *   In `TrayController`, add `CMD_PASTE_CLIPBOARD` (`"Add from Clipboard"`), checkable `CMD_SHAKE_TOGGLE` (`"Shake to Show"`), and `CMD_CLEAR_TEMP_CACHE` (`"Clear Temp Cache"`), plus `show_context_menu` parameter for `shake_enabled`.

#### 11. `./src/platform/ole_drop.rs` & `./src/platform/ole_drag.rs` (Modify — Phase 3)
*   **Type / Scope:** Multi-Format Inbound Extraction & Split Outbound `IDataObject`
*   **Proposed Changes:**
    *   In `ole_drop.rs`, extract inbound payloads in priority order (`CF_HDROP`, `"PNG"`, `CF_DIBV5`/`CF_DIB`, `CFSTR_FILEDESCRIPTORW`+`CFSTR_FILECONTENTS` via `64 KB` bounded `IStream`/`HGLOBAL` read on STA thread capped at `50 MB/item` and `100 MB/drop`, `CFSTR_INETURLW`, `CF_UNICODETEXT`), calling `ReleaseStgMedium` on every extracted medium and logging the selected format to `floater.log`.
    *   Add clipboard extraction helper (`read_clipboard_payload` with `5 × 10 ms` `OpenClipboard` retry + RAII `CloseClipboard` guard) reusing the same priority order.
    *   In `ole_drag.rs`, update `start_shelf_drag(hwnd, payload: OutboundDragPayload, sh_drag_image)` where `OutboundDragPayload` is `SingleText(String)` (advertising `CF_UNICODETEXT` only), `SingleUrl(String)` (advertising `CF_UNICODETEXT` + `CFSTR_INETURLW`), or `Files { paths: Arc<[PathBuf]>, allow_move: bool }` (advertising `CF_HDROP` + `CFSTR_PREFERREDDROPEFFECT` and invoking `SHDoDragDrop` with `DROPEFFECT_COPY` only when `allow_move == false`), keeping `ole_drag.rs` free of `TempDrop` disk I/O.

#### 12. `./src/platform/window.rs` (Modify — Phase 3)
*   **Type / Scope:** Shake Trigger Guards, Clipboard Paste, `TempDrop` Materialization & Mode Toggle
*   **Proposed Changes:**
    *   Own `TempDropWorker` and `Option<MouseHookThread>` inside `AppState`; arm a `1h` `TIMER_TEMP_SWEEP` alongside startup sweep (passing `model.active_temp_paths()` as pinned allowlist).
    *   Handle `HitTarget::PasteBtn`, `CMD_PASTE_CLIPBOARD`, `WM_HOTKEY` (`HOTKEY_ID_PASTE`), `HitTarget::RowModeToggle(0)`, `CMD_SHAKE_TOGGLE` (spawning/tearing down `MouseHookThread` + persisting via `save_merged_ui_and_shake_state`), `CMD_CLEAR_TEMP_CACHE`, `WM_APP_TEMP_READY` (calling `resolve_pending_image` or `fail_pending_image` + tray warning), and `WM_APP_SHAKE_TRIGGER` (main-thread `SHQueryUserNotificationState` + `excluded_apps` checks with `>= 5s` throttled suppression logging).
    *   In `start_list_drag`, block drag if `model.has_pending_items()` (`"Preparing..."`), materialize any `VirtualText`/`VirtualUrl` items in `File` mode or multi-item batches into `TempDrop` via `temp_drop.rs` (upgrading/pinning paths before `SHDoDragDrop`), and build `OutboundDragPayload`.
    *   Filter `TIMER_PRUNE_DELAY` entries to `LocalPath | TempFile`, bump `clear_epoch` on `Clear All` and `RowRemove`, and update `reload_settings_from_disk` to reload `paste_hotkey`, `shake_enabled` (spawning/stopping `Option<MouseHookThread>`), and `excluded_apps`.

#### 13. `./tests/core_behavior.rs` & `./README.md` (Modify — Phase 1 & Phase 3)
*   **Type / Scope:** v1.1 Test Suite & Documentation
*   **Proposed Changes:**
    *   In `tests/core_behavior.rs`: test `ShelfItemKind` 64-bit content-hash deduplication, `"Text"`/`"File"` toggle, `prune_missing` retaining virtual/pending items, `remove_temp_items` preserving `LocalPath`, `PendingImage` resolve/fail transitions, `HitTarget::PasteBtn` and `HitTarget::RowModeToggle(0)` across DPIs, and backward-compatible `SettingsV1` deserialization from v1 JSON without v1.1 fields.
    *   In `README.md`: document `Paste` / `Win + Shift + \`, `TempDrop` (`24h` TTL / `500 MB` cap / `Clear Temp Cache`), `"Text"`/`"File"` toggle, and `shake_enabled` / `excluded_apps` / `paste_hotkey` settings.

### Verification Plan

*   **Compilation & Linting:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo build --release` (zero warnings).
*   **Automated Tests:** `cargo test` covering all `src/core/*` invariants, `TempDrop` filename/hash logic, and `tests/core_behavior.rs`.
*   **Manual Desktop Verification (Windows 10 & Windows 11):**
    *   **RAM & Hook Hygiene:** Verify `< 12 MB` idle, `< 20 MB` active (`< 30 MB` ceiling) during `TempDrop` PNG encoding and after `hide_shelf`; verify zero cursor stutter in `WH_MOUSE_LL` and zero hook thread when `shake_enabled == false`.
    *   **CUJ 1–4:** Verify `Paste` / `Win + Shift + \`, `"Preparing..."` -> `.png` transition, inline Slack/Chrome paste in `"Text"` mode vs. `.txt`/`.url` `CF_HDROP` in `"File"` mode, mixed local + browser image batch `DROPEFFECT_COPY` delivery, `Clear Temp Cache`, and `VK_LBUTTON`-gated shake + fullscreen/`excluded_apps` suppression.

--------------------------------------------------------------------------------

*Drafted with EGM*
