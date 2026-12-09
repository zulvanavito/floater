# Comprehension Test Report — Floater v1.1 (`Stage 6`)

* **Target:** `docs/designs/floater-v1.1.md` (`FeatureRange: 1..204`, `DetailedRange: 205..305`)
* **Reviewer:** `egm-comprehension`

### What this proposes
Floater v1.1 proposes two additions to the single-shelf Windows desktop application: (1) offline non-file staging (`TempDrop` + clipboard intake + target-safe `IDataObject` output) so users can drag or paste text, URLs, and images alongside local files, and (2) default-on `WH_MOUSE_LL` cursor shake summoning gated on `VK_LBUTTON` being held down. For non-file items, single text/URL entries default to `"Text"` mode (advertising only `CF_UNICODETEXT` / `CFSTR_INETURLW` for inline paste) with a pre-drag `"Text"`/`"File"` row toggle to switch to `CF_HDROP`, while images and multi-item/mixed batches materialize into `%LOCALAPPDATA%\Floater\TempDrop\` (`24h` TTL, `500 MB` LRU cap, `DROPEFFECT_COPY` only) using a background streaming `png` encoder (`TempDropWorker`). For cursor shake, a dedicated zero-allocation hook thread (`MouseHookThread`) detects rapid reversals and posts `WM_APP_SHAKE_TRIGGER` to the main STA thread, which enforces fullscreen (`SHQueryUserNotificationState`) and `excluded_apps` checks while preserving v1's `< 30 MB` Working Set ceiling and `SettingsV1` schema compatibility.

### How the existing system works, per this document
Per this document, Floater v1 is a 100% offline, Pure-Rust single-shelf Windows 10/11 application (`AppWindow` / `AppContext` on a single STA thread) built with `windows` `0.58.0`, `tiny-skia`, `fontdue`, `CreateDIBSection`, `UpdateLayeredWindow`, and `WS_EX_NOACTIVATE`, keeping Total Working Set under `30 MB`. It currently handles only local or UNC `CF_HDROP` files and folders (showing `DROPEFFECT_NONE` for non-`CF_HDROP` drops), summons/toggles via `Win + \` (`HotkeyManager`), and uses `MetadataWorker` over an `mpsc::Sender` for UNC metadata and delayed pruning (`WM_APP_METADATA/PRUNE_DONE`). The existing system also comprises `OleDropTarget` for drop-in, `FloaterDataObject` for drag-out (`SHDoDragDrop`), `TrayController` for tray actions, `IconCache` / `CpuSurface` for rendering, and `SettingsV1` (`schema_version: 1`) for configuration.

---

## Summary Breakdown

* **Blocker:** 0
* **Major:** 2
* **Nit:** 2

## Findings

### 1. [Major] `PendingImage` Failure Signaling & `clear_epoch` Handling (`L109, L124, L188, L227, L262, L290`)
`ShelfModel::fail_pending_image(job_id: u64)` is listed in `./src/core/model.rs` (`L227`), and `floater.log` logs `job_id` errors (`L188`), but the document never explains how `TempDropWorker` signals an encoding failure back to the STA thread (`L262` only mentions `WM_APP_TEMP_READY`). Additionally, `L124` states `Clear Temp Cache` bumps `clear_epoch`, but it is unstated whether header `ClearAllBtn` also bumps `clear_epoch` for `PendingImage` rows.

### 2. [Major] `AppWindow` / `AppContext` / `AppState` Naming (`L11, L29, L71, L82, L148, L289`)
The document refers to `AppWindow` (`L11, L29, L71`), `AppContext` (`L82, L148`), and `AppState` (`L289`) without defining how they relate, leaving unclear where `TempDropWorker` and `MouseHookThread` ownership sits relative to the architecture diagram.

### 3. [Nit] Undefined Internal Identifiers (`guard`, `header_dragging`, `Keep-Open`) (`L140, L200`)
`L140` references `!guard.visible`, `!guard.is_dragging_out`, and `!header_dragging`, and `L200` references `Keep-Open`, without briefly defining them in the document.

### 4. [Nit] Physical vs. Logical Pixels in `low_level_mouse_proc` (`L139, L270`)
`L139` and `L270` specify `>= 120` logical px per reversal inside `low_level_mouse_proc`, without explaining how physical `MSLLHOOKSTRUCT.pt` coordinates are converted to logical pixels on the zero-I/O, zero-allocation hook thread.
