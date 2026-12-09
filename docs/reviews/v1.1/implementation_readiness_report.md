# Implementation Readiness Report — Floater v1.1 (`Stage 9`)

* **Target:** `docs/designs/floater-v1.1.md` (`DetailedRange: 205..305`, context `1..204`)
* **Reviewers:** `egm-implementation-readiness`, `egm-codebase-details`, `egm-style`

## Summary Breakdown

* **Blocker:** 1
* **Major:** 4
* **Nit:** 7

## Findings (Blocker -> Major -> Nit)

### 1. [Blocker] Phase 1 & Phase 2 Checkpoints Fail Compilation (`egm-codebase-details`, `egm-implementation-readiness`)
* **Scope:** `L209–212`, `L253–255` (`src/core/*`, `src/platform/mod.rs`, `src/platform/temp_drop.rs`, `src/platform/window.rs`)
* **Finding:** Phase 1 modifies `ShelfItem`, `HitTarget`, `LayoutEngine::hit_test`, and `DeferredCmd` while deferring `window.rs` to Phase 3, yet Phase 1 runs `cargo test` (which compiles `src/main.rs` -> `window.rs` and fails). Likewise, Phase 2 creates `src/platform/temp_drop.rs` and runs `cargo check --all-targets` / `cargo test`, while `pub mod temp_drop;` + `temp_drop_dir_path()` in `src/platform/mod.rs` are deferred to Phase 3.
* **Recommendation:** Scope Phase 1 checkpoint to `cargo test --lib --test core_behavior` + `cargo clippy --lib --tests -- -D warnings` (or include minimal `window.rs` stub compatibility), and move `src/platform/mod.rs` (`pub mod temp_drop;` + `temp_drop_dir_path()`) into Phase 2.

### 2. [Major] `prune_missing` Closure Cannot Inspect `ShelfItemKind` & `TIMER_PRUNE_DELAY` Omitted (`egm-implementation-readiness`, `egm-codebase-details`)
* **Scope:** `L228, L286–291` (`src/core/model.rs`, `src/platform/window.rs`)
* **Finding:** `ShelfModel::prune_missing` only passes `&item.raw_path` to `exists_fn`, so callers cannot skip `VirtualText`, `VirtualUrl`, or `PendingImage`. Additionally, `TIMER_PRUNE_DELAY` in `window.rs` iterates `st.model.items()` directly without calling `prune_missing`.
* **Recommendation:** Have `ShelfModel::prune_missing` itself unconditionally retain non-filesystem kinds (`VirtualText`, `VirtualUrl`, `PendingImage`), and filter `TIMER_PRUNE_DELAY` in `window.rs` to `LocalPath | TempFile`.

### 3. [Major] `start_list_drag` -> `start_shelf_drag` Interface & Materialization Boundary Unspecified (`egm-codebase-details`)
* **Scope:** `L284, L286–291` (`src/platform/window.rs`, `src/platform/ole_drag.rs`)
* **Finding:** Does not specify the updated signature of `start_shelf_drag` / `FloaterDataObject::new` (currently taking `Arc<[PathBuf]>`) or which module (`window.rs` vs `ole_drag.rs`) materializes `VirtualText`/`VirtualUrl` into `TempDrop`.

### 4. [Major] `reload_settings_from_disk` Missing v1.1 Fields (`egm-codebase-details`)
* **Scope:** `L286–291` (`src/platform/window.rs`)
* **Finding:** `reload_settings_from_disk` currently reloads only `hotkey` and `keep_open`; `window.rs` must also reload `paste_hotkey`, `shake_enabled`, and `excluded_apps`.

### 5. [Nit] `SettingsV1` Persistence Signature Ambiguity (`L241`) (`egm-implementation-readiness`, `egm-codebase-details`)
* **Finding:** Pick one concrete signature (`save_merged_ui_and_shake_state(path, keep_open, shake_enabled, last_position)`).

### 6. [Nit] Physical-to-Logical DPI Scaling in `low_level_mouse_proc` (`L270`) (`egm-implementation-readiness`)
* **Finding:** Specify how physical `MSLLHOOKSTRUCT.pt` coordinates scale to `>= 120` logical px on the zero-I/O hook thread (e.g., cached `AtomicU32` system DPI initialized via `GetDpiForSystem()`).

### 7. [Nit] Placeholder `raw_path` & `icon_key` for Virtual Items (`L225–226`) (`egm-implementation-readiness`)
* **Finding:** State `PathBuf::new()` for `raw_path` and `("__text", false)` / `("__url", false)` / `("__pending", false)` for `icon_key`.

### 8–11. [Nits] Style Polish (`L245, L250, L270, L283`) (`egm-style`)
* **Finding:** Remove `"safely"` (`L245`), `"clean"` (`L250`), `"primitive"` (`L270`), and simplify `"exact same"` -> `"same"` (`L283`).
