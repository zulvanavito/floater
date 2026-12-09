# Initial Zoom Out Report — Floater v1.1 (`Stage 5`)

* **Target:** `docs/designs/floater-v1.1.md` (lines `1..305`)
* **Standard:** `zoom-out-standard.md`
* **Reviewers:** `egm-zoom-out`, `egm-inventive-catalyst`

## Summary Breakdown

* **Blocker:** 0
* **Major:** 5
* **Nit:** 2

## Findings

### 1. [Major] Altitude Drops (Premature Implementation Weeds) (`egm-zoom-out`)
* **Scope:** `Technical Plan` (`L108, L117, L134, L139–140`) & `Detailed Implementation Plan` (`L226–227, L234–235, L241, L260–263, L270–271`)
* **Finding:** `FeatureRange` drops into low-level code details (exact hash algorithm/key-prefix strings `fnv1a_64` / `"text:<hex>"`, Win32 API call chains `GetForegroundWindow -> GetWindowThreadProcessId -> OpenProcess -> QueryFullProcessImageNameW`), and `DetailedRange` repeats internal helper/constant names. Keep `FeatureRange` at architectural interfaces and data flow.

### 2. [Major] Duplicate Background Worker Pattern (`TempDropWorker` vs. `MetadataWorker`) (`egm-zoom-out`)
* **Scope:** `System Architecture & Threading Model` (`L71, L92–97`), `Target Files #8` (`L257–264`)
* **Finding:** `MetadataWorker` (`src/platform/metadata.rs`) already implements the `mpsc::Sender` + `Arc<Mutex<VecDeque<_>>>` + `PostMessageW(WM_APP_*)` + `Drop::join` pattern. Either reuse `MetadataWorker` or explicitly document why PNG encoding requires an isolated thread (preventing stalled UNC network queries from blocking local PNG encoding).

### 3. [Major] `ole_drag.rs` Coupled to `TempDrop` Disk Materialization & Unpinned Lifecycle (`egm-zoom-out`)
* **Scope:** `L134`, `L227`, `L284`
* **Finding:** `FloaterDataObject` (`ole_drag.rs`) lazily writes `.txt`/`.url` files into `TempDrop` while `ShelfModel::active_temp_paths()` only pins `TempFile` items, leaving materialized `.txt`/`.url` files unpinned during sweeps and coupling `ole_drag.rs` to disk I/O. Keep materialization and path ownership inside `TempDrop` / `ShelfModel`.

### 4. [Major] `MouseHookThread` Globally Installed When `shake_enabled == false` (`egm-inventive-catalyst`)
* **Scope:** `L139–140`, `L269–271`, `L289–290`
* **Finding:** `MouseHookThread` installs `SetWindowsHookExW(WH_MOUSE_LL)` unconditionally at startup and only checks `shake_enabled` after posting `WM_APP_SHAKE_TRIGGER`. Manage `Option<MouseHookThread>` dynamically so the hook is installed only when `shake_enabled == true` and torn down on `false`.

### 5. [Major] Unbounded Multi-Item Synchronous STA Read for `CFSTR_FILECONTENTS` (`egm-inventive-catalyst`)
* **Scope:** `L25`, `L117`, `L282`
* **Finding:** `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` (`lindex = 0..N`) is read synchronously on the STA thread up to `50 MB/item` with no per-drop total-size cap, allowing multi-attachment drops from slow archive/shell extensions to freeze `WndProc`. Enforce a bounded per-drop total byte cap across `0..N` (or marshal async `IStream` when supported).

### 6. [Nit] `MAX_RAW_DIB_BYTES` (`24 MB`) vs. `MAX_IMAGE_DIM` (`4096×4096`) Mismatch (`egm-inventive-catalyst`)
* **Scope:** `L25, L116, L179, L211, L260`
* **Finding:** A `4096×4096` 32-bit DIB is `64 MB`, so `24 MB` rejects `4096×4096` 24/32-bit images before the dimension check. Clarify `24 MB` as the governing byte ceiling (`~2450×2450` at 32-bit) and `4096×4096` as a per-axis guard for narrower/lower-bpp bitmaps.

### 7. [Nit] Speculative `excluded_apps` Config Without UI (`egm-zoom-out`)
* **Scope:** `L14, L140, L240–241, L271`
* **Finding:** Cursor shake is already gated on `VK_LBUTTON`, `>= 3` reversals, `SHQueryUserNotificationState()`, and the tray toggle; `excluded_apps` requires hand-editing JSON and adds `OpenProcess`/`QueryFullProcessImageNameW` plumbing (low-risk since it fails open, borderline YAGNI).
