# Goldfish Review Report — Stage 5 (Initial Zoom Out Review — Re-Audit 1/1)

* **Target:** `docs/designs/floater-v1.md` (`Lines 1–431`, full file; `FeatureRange: 1..306`, `DetailedRange: 307..431`)
* **Standard:** `zoom-out-standard.md`
* **GoldfishContext:** `concepts_brief.md`
* **Audit Status:** Re-Audit 1/1 (**1-Audit Convergence Cap Reached**)

## Reviewer Status

| Reviewer | Status |
| :--- | :--- |
| `egm-zoom-out` | completed |
| `egm-inventive-catalyst` | completed |

## Summary Breakdown

* **Blocker:** 0
* **Major:** 3
* **Nit:** 4

## Prior Findings Resolution Summary

* **Resolved:** `SHGetKnownFolderPath(FOLDERID_Fonts)` dynamic path resolution; `48x48` `SHIL_EXTRALARGE` single-query `IconCache`; lightweight `std::fs::OpenOptions` rotating log writer + panic hook (removing `tracing*` and runtime `K32GetProcessMemoryInfo`); `OutgoingDragGuard` replacing duplicate `ShelfStateMachine`; cursor-edge opposite-side spawn flip; `4 px` proportional scroll thumb + header staged count; removal of redundant `## Open Questions`; and local-vs-UNC `GetFileAttributesExW` split.
* **Author-Retained Trade-offs:** `fontdue` CPU text rasterizer, `tiny-skia` + `UpdateLayeredWindow`, `Open Settings` / `Reload Settings`, `Win + \`, `DROPEFFECT_COPY` default + `Shift`-Move, `GetFileAttributesExW` pruning, and hide-time buffer release for the `< 12 MB` idle target.

---

## Prioritized Findings (Blockers -> Major -> Nits)

### 1. External `./tests/core_behavior.rs` & `cargo llvm-cov --lib` Gate Without a `[lib]` Target - Severity: Major
* **Reviewer Lens:** `egm-zoom-out`, `egm-inventive-catalyst`
* **Affected Scope:** `DetailedRange`: `#### 2. ./Cargo.toml` (L317), `#### 7. ./src/main.rs` (L335–337), `#### 25. ./tests/core_behavior.rs` (L407–409), `### Verification Plan` (L418, L420)
* **Discrepancy Description:** `Target Files to Create/Modify` defines a binary-only crate (`./src/main.rs`, no `./src/lib.rs`), yet requires `./tests/core_behavior.rs` (a Cargo integration test that cannot import modules from `src/main.rs` without a `[lib]` target) and `cargo llvm-cov --lib` (`>= 85%` coverage gate, which only runs against a library target).
* **Rationale & Recommendation:** Either remove `./tests/core_behavior.rs` and the `>= 85%` `cargo llvm-cov --lib` gate—placing unit tests inside standard `#[cfg(test)]` modules in `./src/core/*.rs` verified via `cargo test`—or explicitly add `./src/lib.rs` to `Target Files`.

### 2. Invalid `settings.json` Overwrite Contradiction in Read-Modify-Merge - Severity: Major
* **Reviewer Lens:** `egm-inventive-catalyst`
* **Affected Scope:** `FeatureRange`: `#### SettingsV1 Schema` (L145–165), `### 6. Process Lifecycle, Hotkey, Tray & Diagnostics` (L205); `DetailedRange`: `#### 12. ./src/core/settings.rs` (L355–358), `#### 24. ./src/platform/window.rs` (L405)
* **Discrepancy Description:** Coupling user-edited `hotkey` and machine-saved `keep_open`/`last_position` inside one `settings.json` file causes `save_merged_ui_state` to re-read disk JSON `"if valid"` (`L357`) before overwriting `settings.json`. If a user edits `settings.json` via `Open Settings`, introduces a syntax typo or invalid `vk`, clicks `Reload Settings` (which promises `"without overwriting the file"`), and then drags the shelf or exits, `save_merged_ui_state` skips merging the invalid file and overwrites the user's edits.
* **Rationale & Recommendation:** Either separate `%LOCALAPPDATA%\Floater\settings.json` (user `hotkey` config, never overwritten by machine writes) from `%LOCALAPPDATA%\Floater\state.json` (machine `keep_open` and `last_position`), or abort `save_merged_ui_state` whenever an existing `settings.json` on disk fails to parse.

### 3. Async `~300 ms` Post-`Move` Worker vs. Immediate Re-Drag Invariant & Concurrent Index Drift - Severity: Major
* **Reviewer Lens:** `egm-inventive-catalyst`
* **Affected Scope:** `FeatureRange`: `### 5. Native OLE Drag-and-Drop Protocol` (L189, L199), `## Non-Functional Requirements` (L283); `DetailedRange`: `#### 19. ./src/platform/metadata.rs` (L383–385), `#### 24. ./src/platform/window.rs` (L405)
* **Discrepancy Description:** Under `Keep-Open == true`, if the user initiates a second drag within `< 300 ms` (or before Explorer's async `IFileOperation` completes), the `~300 ms` worker has not pruned moved paths yet—violating L199's invariant (`"before any subsequent show or SHDoDragDrop"`). Additionally, if `Remove`, `Clear All`, or `Drop` executes while a UNC metadata or prune worker is in flight, unkeyed `WM_APP_*` callbacks can act on shifted row indices.
* **Rationale & Recommendation:** Key all `WM_APP_*` metadata and prune callbacks by `normalized_key` + a `clear_epoch` counter (dropping stale completions), and track a `pending_move_reconcile` flag so `start_shelf_drag` runs a fast local-fixed-only (`is_local_fixed_path`) `GetFileAttributesExW` prune pass immediately before snapshotting paths for `SHDoDragDrop`.

### 4. Remaining Low-Level Details and Repetition in `FeatureRange` (`Lines 1–306`) - Severity: Nit
* **Reviewer Lens:** `egm-zoom-out`, `egm-inventive-catalyst`
* **Affected Scope:** `FeatureRange`: `#### SettingsV1 Schema` (L164), `### 5. Native OLE Drag-and-Drop Protocol` (L194), `### 6. Process Lifecycle, Hotkey, Tray & Diagnostics` (L205–206), `## Non-Functional Requirements` (L284); `DetailedRange`: L357, L389, L401, L413
* **Discrepancy Description:** `FeatureRange` still embeds API-level mechanics (`fRelease == TRUE`/`FALSE`, `ReleaseStgMedium`, `SetForegroundWindow`, `RevokeDragDrop`, `std::fs::OpenOptions`, `above 6 items`, `scroll_offset`) and repeats the 16-entry `hotkey.vk` allowlist four times across the document.
* **Rationale & Recommendation:** Summarize L194, L205–206, and L284 at ownership/contract altitude in `FeatureRange`, and define the full `hotkey.vk` allowlist once in `DetailedRange` (`settings.rs` / `README.md`).

### 5. Hide-Time CPU Surface Deallocation Churn & Thin-Module Fragmentation - Severity: Nit
* **Reviewer Lens:** `egm-zoom-out`
* **Affected Scope:** `FeatureRange`: `## Goals` (L28), `### 1. Three-Layer Component Architecture` (L110–111), `#### Re-Entrancy Rules` (L139), `### 4. CPU Rendering Pipeline` (L182); `DetailedRange`: `#### 10. ./src/core/state.rs` (L347–349), `#### 13. ./src/render/mod.rs` (L361), `#### 16. ./src/render/surface.rs` (L371–373)
* **Discrepancy Description:** `release_buffers()` drops and reallocates a `~0.8–3.0 MB` CPU `CreateDIBSection` + `Pixmap` on every hide/show cycle (retained by author for the `< 12 MB` idle target), and `state.rs` / `surface.rs` remain separate files for small single-struct wrappers.
* **Rationale & Recommendation:** Accepted trade-off on buffer release unless measured idle RAM stays well below `12 MB`; optionally merge `state.rs` into `core/mod.rs` and `surface.rs` into `render/mod.rs`.

### 6. Unspecified `fontdue` Fallback Choice & `fRelease == FALSE` Indecisiveness - Severity: Nit
* **Reviewer Lens:** `egm-zoom-out`
* **Affected Scope:** `FeatureRange`: `### 1. Three-Layer Component Architecture` (L130), `### 5. Native OLE Drag-and-Drop Protocol` (L194); `DetailedRange`: `#### 14. ./src/render/text.rs` (L365), `#### 23. ./src/platform/ole_drag.rs` (L401)
* **Discrepancy Description:** `text.rs` leaves `"with a basic fallback font or replacement glyph"` open, and `ole_drag.rs` leaves `fRelease == FALSE` as `"reject or deep-copy"`.
* **Rationale & Recommendation:** Lock both choices to one behavior: render replacement glyphs for missing `segoeui.ttf` code points (no secondary font discovery) and reject `fRelease == FALSE` in `SetData` (since `IDragSourceHelper` and shell targets use `fRelease == TRUE`).

### 7. Ambiguous `keep_open` on `Reload Settings` & Double-Write on Header Drag End - Severity: Nit
* **Reviewer Lens:** `egm-zoom-out`
* **Affected Scope:** `FeatureRange`: `### 6. Process Lifecycle, Hotkey, Tray & Diagnostics` (L205); `DetailedRange`: `#### 24. ./src/platform/window.rs` (L405)
* **Discrepancy Description:** `Reload Settings` does not state whether disk edits to `keep_open` are applied on reload, and calling `save_merged_ui_state` on `WM_LBUTTONUP / ReleaseCapture / WM_CAPTURECHANGED` fires twice when `ReleaseCapture` synchronously triggers `WM_CAPTURECHANGED`.
* **Rationale & Recommendation:** Clarify whether `Reload Settings` updates `keep_open` from disk, and commit `save_merged_ui_state` exclusively inside `WM_CAPTURECHANGED` (after ending capture).
