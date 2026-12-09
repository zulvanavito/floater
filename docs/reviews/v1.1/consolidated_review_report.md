# Consolidated Review Report — Floater v1.1

* **Target:** `docs/designs/floater-v1.1.md` (`FeatureRange: 1..204`, `DetailedRange: 205..305`)
* **Mode:** Consolidated Full Flow (Stages 5, 6, 7, 8, 9)
* **Stage Reports:** [zoom_out_report.md](./zoom_out_report.md), [comprehension_report.md](./comprehension_report.md), [critic_report.md](./critic_report.md), [intermediate_zoom_out_report.md](./intermediate_zoom_out_report.md), [implementation_readiness_report.md](./implementation_readiness_report.md)

## Executive Summary

| Priority | Count | Summary |
| :--- | :---: | :--- |
| 🔴 **Blocker** | **1** | Phase 1 & Phase 2 checkpoints fail compilation as written |
| 🟡 **Major** | **12** | Risks & Mitigations gap, DIB/STA caps, `PendingImage` failure/epoch rules, worker/hook lifecycle, `ole_drag` boundaries, `prune_missing`, `reload_settings`, altitude/style |
| 🟢 **Nit** | **8** | Filename collision (`hash8` -> `hash16`), DPI scaling in hook, placeholder `raw_path`/`icon_key`, API naming, `excluded_apps` format, formatting/style polish |

---

## Consolidated Action Items

### 🔴 Blocker

#### B1. Fix Phase 1 & Phase 2 Build Checkpoints (`L209–212, L253–255`)
* **Action:** Scope the Phase 1 checkpoint to `cargo test --lib --test core_behavior` and `cargo clippy --lib --tests -- -D warnings` (because `src/main.rs` -> `window.rs` is updated in Phase 3), and move `./src/platform/mod.rs` (`pub mod temp_drop;` + `temp_drop_dir_path()`) into **Phase 2** so `cargo check --all-targets` / `cargo test` compile `temp_drop.rs` cleanly at the Phase 2 checkpoint.
* **Sources:** Stage 9 (`egm-codebase-details #1`, `egm-implementation-readiness #1`).

---

### 🟡 Major

#### M1. Add `## Risks & Mitigations` Section (`L181–190`)
* **Action:** Add a dedicated `## Risks & Mitigations` section in `FeatureRange` covering: silent OS `WH_MOUSE_LL` unhooking, UIPI blocking `WH_MOUSE_LL` over elevated windows, potential EDR/anti-cheat heuristics on global hooks, `OpenClipboard` contention, `TempDrop` disk-space exhaustion, and `PendingImage` encode failures.
* **Sources:** Stage 7 (`egm-design #1`, `egm-structural #1`).

#### M2. Reconcile `<= 24 MB` vs. `4096×4096` Raw DIB Cap (`L25, L116, L179, L185, L211, L260`)
* **Action:** Clarify that `MAX_RAW_DIB_BYTES = 24 MB` is the governing byte ceiling (about `~2450×2450` at 32bpp), while `4096×4096` acts as a per-axis guard for narrower or lower-bpp bitmaps, keeping transient copy + streaming PNG buffers within `< 30 MB`.
* **Sources:** Stage 5 (`egm-inventive-catalyst #3`), Stage 7 (`egm-design #2`), Stage 8 (`egm-zoom-out #7`).

#### M3. Define `PendingImage` Failure Signaling, Whole-Shelf Drag Lock & `clear_epoch` Rules (`L107, L109, L124, L188, L227, L262, L290`)
* **Action:** Specify that `TempDropWorker` posts a failure result (`WM_APP_TEMP_READY` carrying `Result` or `WM_APP_TEMP_FAILED`) so the STA thread calls `fail_pending_image(job_id)`, removes the stuck `"Preparing..."` row (unblocking other items on the shelf), logs the error, and alerts via tray balloon. Also confirm header `ClearAllBtn` and row `Remove` bump `clear_epoch` just like `Clear Temp Cache`.
* **Sources:** Stage 6 (`egm-comprehension #1`), Stage 7 (`egm-design #3`).

#### M4. Bound Multi-Item Synchronous STA Reads for `CFSTR_FILECONTENTS` (`L25, L117, L282`)
* **Action:** Enforce a per-drop total byte ceiling (e.g., `100 MB` total across `lindex = 0..N`) on synchronous `CFSTR_FILECONTENTS` STA reads and reject excess items with a logged warning + tray notice so slow shell extensions/archives cannot freeze `WndProc`.
* **Sources:** Stage 5 (`egm-inventive-catalyst #2`), Stage 7 (`egm-design #4`), Stage 8 (`egm-zoom-out #4`).

#### M5. Manage `Option<MouseHookThread>` Dynamically (`L139–140, L269–271, L289–290`)
* **Action:** Install `SetWindowsHookExW(WH_MOUSE_LL)` only when `shake_enabled == true`, and tear down `MouseHookThread` (`WM_QUIT` + `join()`) immediately when `shake_enabled` is toggled `false` or disabled via `Reload Settings`.
* **Sources:** Stage 5 (`egm-inventive-catalyst #1`), Stage 8 (`egm-zoom-out #3`).

#### M6. Justify `TempDropWorker` Isolation vs. `MetadataWorker` (`L71, L92–97, L257–264`)
* **Action:** Explicitly state that `TempDropWorker` is kept separate from `MetadataWorker` so blocking UNC/network-share metadata calls in `MetadataWorker` never stall local PNG encoding or `TempDrop` sweeps.
* **Sources:** Stage 5 (`egm-zoom-out #2`), Stage 8 (`egm-zoom-out #1`).

#### M7. Keep `TempDrop` Materialization & Pinning Out of `ole_drag.rs` (`L123, L134, L227, L284, L286–291`)
* **Action:** Specify the exact interface between `window.rs::start_list_drag` and `ole_drag::start_shelf_drag` (`FloaterDataObject::new`), and perform any `.txt`/`.url` `TempDrop` materialization in `window.rs` / `temp_drop.rs` before `SHDoDragDrop` (upgrading or registering those paths in `TempDropWorker`'s pinned allowlist) rather than doing disk I/O inside `ole_drag.rs`.
* **Sources:** Stage 5 (`egm-zoom-out #3`), Stage 8 (`egm-zoom-out #2`), Stage 9 (`egm-codebase-details #3`).

#### M8. Move `prune_missing` Filtering into `ShelfModel` & Filter `TIMER_PRUNE_DELAY` (`L228, L286–291`)
* **Action:** Update `ShelfModel::prune_missing` itself to unconditionally retain `VirtualText`, `VirtualUrl`, and `PendingImage` items (calling `exists_fn(&item.raw_path)` only for `LocalPath` and `TempFile`), and filter `TIMER_PRUNE_DELAY` in `window.rs` to `LocalPath | TempFile`.
* **Sources:** Stage 9 (`egm-implementation-readiness #2`, `egm-codebase-details #2`).

#### M9. Specify `reload_settings_from_disk` Updates in `window.rs` (`L286–291`)
* **Action:** Explicitly update `reload_settings_from_disk` in `window.rs` to reload `paste_hotkey` (via `HotkeyManager`), `shake_enabled` (spawning/stopping `Option<MouseHookThread>`), and `excluded_apps`.
* **Sources:** Stage 9 (`egm-codebase-details #4`).

#### M10. Clarify `AppWindow` / `AppContext` / `AppState` Ownership (`L11, L29, L71, L82, L148, L289`)
* **Action:** Briefly define `AppWindow` (owns `HWND` lifecycle), `AppContext` (shared STA context), and `AppState` (mutable state holding `TempDropWorker` and `Option<MouseHookThread>`).
* **Sources:** Stage 6 (`egm-comprehension #2`).

#### M11. Raise `Technical Plan` Altitude (`L108, L117, L134, L139–140`)
* **Action:** Remove code-level implementation weeds from `FeatureRange` (`fnv1a_64`, `"text:<hex>"`, `snippet-<hash8>.txt`, Win32 call chains, `wrapping_sub`, `!guard.*` field names), keeping those specifics in `DetailedRange`.
* **Sources:** Stage 5 (`egm-zoom-out #1`), Stage 8 (`egm-zoom-out #5`).

#### M12. Remove Decorative Adverbs & Calibrate `< 1 µs` NFR (`L21, L45, L62, L63, L133, L139, L186`)
* **Action:** Remove `reliably`, `briefly`, `rapidly`, `cleanly`, and rephrase `(< 1 µs)` (`L186`) as an NFR target (`must complete in < 1 µs`).
* **Sources:** Stage 7 (`egm-style #1, #2`).

---

### 🟢 Nit

1. **N1 (`L117, L134`):** Use full 64-bit `hash16` (`snippet-<hash16>.txt`, `link-<hash16>.url`) and unique collision suffixes for `cFileName` in `TempDrop` (`Stage 7 egm-design #6`).
2. **N2 (`L139, L270`):** Specify cached `AtomicU32` system DPI (`GetDpiForSystem()`) for converting physical `MSLLHOOKSTRUCT.pt` to `>= 120` logical px inside `low_level_mouse_proc` (`Stage 6 #4`, `Stage 9 #4`).
3. **N3 (`L225–226`):** State `PathBuf::new()` for `raw_path` and `("__text", false)` / `("__url", false)` / `("__pending", false)` for `icon_key` on virtual/pending items (`Stage 9 #5`).
4. **N4 (`L241`):** Lock one signature: `save_merged_ui_and_shake_state(path, keep_open, shake_enabled, last_position)` (`Stage 9 #3`, `Stage 9 Codebase #5`).
5. **N5 (`L140–141`):** Clarify `excluded_apps` expects exe basename with `.exe` (e.g. `"game.exe"`) and `paste_hotkey` conflicts show the same tray warning/log as `Win + \` (`Stage 7 egm-design #7`).
6. **N6 (`L14, L140, L240–241, L271`):** Note `excluded_apps` is JSON-only without UI (borderline YAGNI, low risk since it fails open) (`Stage 5 #7`, `Stage 8 #6`).
7. **N7 (`L140, L200`):** Briefly define `Keep-Open` on first mention (`Stage 6 #3`).
8. **N8 (Formatting & Style):** Standardize `**Label:**` colons, show JSON shape for `paste_hotkey` (`L141`), drop `Rejected by author:` inside `**Reason for Rejection:**`, and trim `Pure-Rust` / `100% offline` / `Target-Safe` / `naively` / `disproportionate` / `safely` / `clean` / `primitive` / `exact same` (`Stage 7 Structural #2–3`, `Stage 7 Style #3–5`, `Stage 9 Style #1–4`).

---

## Traceability Matrix

| Action Item | Stage 5 (Zoom Out + Catalyst) | Stage 6 (Comprehension) | Stage 7 (Critic) | Stage 8 (Int. Zoom Out) | Stage 9 (Readiness + Codebase + Style) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **B1** Phase 1–2 compile checkpoints | — | — | — | — | Readiness #1, Codebase #1 |
| **M1** `## Risks & Mitigations` | — | — | Design #1, Structural #1 | — | — |
| **M2** `24 MB` vs `4096×4096` DIB cap | Catalyst #3 | — | Design #2 | ZoomOut #7 | — |
| **M3** `PendingImage` failure & `clear_epoch` | — | Comp #1 | Design #3 | — | — |
| **M4** `CFSTR_FILECONTENTS` STA cap | Catalyst #2 | — | Design #4 | ZoomOut #4 | — |
| **M5** Dynamic `Option<MouseHookThread>` | Catalyst #1 | — | — | ZoomOut #3 | — |
| **M6** `TempDropWorker` isolation rationale | ZoomOut #2 | — | — | ZoomOut #1 | — |
| **M7** `ole_drag` boundary & pinning | ZoomOut #3 | — | — | ZoomOut #2 | Codebase #3 |
| **M8** `prune_missing` + `TIMER_PRUNE_DELAY` | — | — | — | — | Readiness #2, Codebase #2 |
| **M9** `reload_settings_from_disk` v1.1 | — | — | — | — | Codebase #4 |
| **M10** `AppWindow`/`AppContext`/`AppState` | — | Comp #2 | — | — | — |
| **M11** `Technical Plan` altitude | ZoomOut #1 | — | — | ZoomOut #5 | — |
| **M12** Style adverbs & `< 1 µs` NFR | — | — | Style #1, #2 | — | — |
| **N1–N8** Naming, DPI, JSON, style | ZoomOut #4 | Comp #3, #4 | Design #6–7, Struct #2–3, Style #3–5 | ZoomOut #6 | Readiness #3–5, Codebase #5, Style #1–4 |
