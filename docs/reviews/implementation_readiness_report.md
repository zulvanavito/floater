# Goldfish Review Report — Stage 9 (Implementation Readiness Test)

* **Target:** `docs/designs/floater-v1.md` (`DetailedRange: 318..446`, context `1..317`)
* **Standard:** `implementation-readiness-standard.md`, Plain-English Standard (`egm-style`)
* **GoldfishContext:** `concepts_brief.md`

## Reviewer Status

| Reviewer | Status |
| :--- | :--- |
| `egm-implementation-readiness` | completed |
| `egm-codebase-details` | completed |
| `egm-style` | completed |

## Summary Breakdown

* **Blocker:** 7
* **Major:** 7
* **Nit:** 13

---

## Prioritized Findings (Blockers -> Major -> Nits)

### 1. Missing Implementation Phases & Intermediate Checkpoints - Severity: Blocker
* **Reviewer Lens:** `egm-implementation-readiness`, `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `## Detailed Implementation Plan` (`L318–443`)
* **Discrepancy Description:** `implementation-readiness-standard.md` requires partitioning work into logical incremental phases where each phase leaves the codebase buildable and testable. Lines `320–429` list 27 `(Create)` files as a single flat sequence with no phases or intermediate `cargo check` / `cargo test` checkpoints.
* **Rationale & Recommendation:** Group the 27 files into incremental buildable phases (e.g., Phase 1: `Cargo.toml` + `src/lib.rs` + `src/core/*` + `tests/core_behavior.rs`; Phase 2: `assets/*` + `build.rs` + `src/render/*`; Phase 3: `src/platform/*` + `src/main.rs` + `README.md`), each ending with a runnable verification command.

### 2. Unpinned Crate Versions, Undecided Rust Edition/Opt-Level & Missing `windows` Features - Severity: Blocker
* **Reviewer Lens:** `egm-codebase-details`, `egm-implementation-readiness`, `egm-style`
* **Affected Scope:** `DetailedRange`: `#### 2. ./Cargo.toml` (`L326–328`)
* **Discrepancy Description:**
  1. Missing `windows` features: `Win32_System_DataExchange` (required for `RegisterClipboardFormatW` in `ole_drag.rs`) and `Win32_System_LibraryLoader` (required for `GetModuleHandleW` in `window.rs` and `tray.rs`).
  2. No pinned version numbers for `windows`, `windows-core`, `tiny-skia`, `fontdue`, `serde`, `serde_json`, or `embed-resource` (breaking `#[implement]` and COM changes across `windows` crate releases).
  3. Undecided `edition` (`"2021"` vs `"2024"`) and `opt-level` (`"s"` vs `"z"`).
* **Rationale & Recommendation:** Lock one exact `edition` (`"2021"` or `"2024"`), one `opt-level`, exact pinned crate versions, and add `Win32_System_DataExchange` and `Win32_System_LibraryLoader` to `Cargo.toml`.

### 3. `strip_extended_prefix_if_short` Unreachable from `tests/core_behavior.rs` - Severity: Blocker
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 8. ./src/lib.rs` (`L352`), `#### 20. ./src/platform/metadata.rs` (`L400`), `#### 26. ./tests/core_behavior.rs` (`L424`)
* **Discrepancy Description:** `src/lib.rs` exports only `pub mod core;`, while `strip_extended_prefix_if_short` is defined in `src/platform/metadata.rs`, preventing `tests/core_behavior.rs` (`use floater::core::*`) from compiling or testing the `<= 259` vs `>= 260` boundary.
* **Rationale & Recommendation:** Move `strip_extended_prefix_if_short` (pure UTF-16/string logic with zero Win32 FFI) into `src/core/model.rs` (or `src/core/mod.rs`).

### 4. Incomplete `FloaterDataObject::GetData` / `QueryGetData` & `IDragSourceHelper` Ownership Rules - Severity: Blocker
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 24. ./src/platform/ole_drag.rs` (`L416`)
* **Discrepancy Description:**
  1. `SetData` stores `(FORMATETC, STGMEDIUM)` entries, but `QueryGetData`, `GetData`, and `EnumFormatEtc` do not state how those dynamic formats are served back to `SHDoDragDrop`/Explorer (including `OleDuplicateData` or `HGLOBAL`/`HBITMAP` duplication so caller `ReleaseStgMedium` does not double-free entries still held by `FloaterDataObject`).
  2. `GetData` for `CF_HDROP` and `CFSTR_PREFERREDDROPEFFECT` does not state that a fresh `HGLOBAL` (`TYMED_HGLOBAL`) must be allocated per `GetData` call when `pUnkForRelease` is `None`.
  3. `IDragSourceHelper::InitializeFromBitmap` only takes ownership of `SHDRAGIMAGE::hbmpDragImage` on `S_OK`; error-path `DeleteObject(sh_drag_image.hbmpDragImage)` cleanup is omitted.
* **Rationale & Recommendation:** Specify `QueryGetData`/`GetData`/`EnumFormatEtc` dynamic format serving, per-call `HGLOBAL` allocation, and `InitializeFromBitmap` failure `DeleteObject` cleanup.

### 5. Underspecified `LayoutEngine` Sub-Component Geometry & `scroll_offset` Units - Severity: Blocker
* **Reviewer Lens:** `egm-implementation-readiness`, `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 12. ./src/core/layout.rs` (`L368`), `#### 15. ./src/render/text.rs` (`L380`), `#### 25. ./src/platform/window.rs` (`L420`)
* **Discrepancy Description:** Omits exact widths, heights, padding, and horizontal positions for `KeepOpenBtn`, `ClearAllBtn`, `HideBtn`, item-count badge, `HeaderMove`, row `icon`, `size_col`, and `RowRemove`; omits the `card_size` formula for `item_count > 0`; and omits `scroll_offset` units (logical pixels vs row index) and `WM_MOUSEWHEEL` step per `WHEEL_DELTA` (`120`).
* **Rationale & Recommendation:** Specify exact 96-DPI dimensions and offsets for every header/row sub-element, the `item_count > 0` `card_size` formula, and `scroll_offset` units + wheel delta step.

### 6. Missing Visual Palette, Typography & `SHDRAGIMAGE` Parameters - Severity: Blocker
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 14. ./src/render/mod.rs` (`L376`), `#### 15. ./src/render/text.rs` (`L380`)
* **Discrepancy Description:** No RGBA colors (background, border, drop-hover outline, duplicate highlight, buttons, text, scroll thumb), corner radius, font sizes, or button labels/icons are specified. `SHDRAGIMAGE` omits `ptOffset`, `crColorKey`, and DIB orientation (top-down vs bottom-up).
* **Rationale & Recommendation:** Define a concrete RGBA palette, corner radius, font sizes, button labels, and `SHDRAGIMAGE` fields (`sizeDragImage`, `ptOffset`, `crColorKey = 0xFFFFFFFF`, top-down/bottom-up `HBITMAP`).

### 7. Binary Asset `./assets/floater.ico` Has No Source or Generator Specification - Severity: Blocker
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 6. ./assets/floater.ico` (`L342–344`)
* **Discrepancy Description:** Lists `./assets/floater.ico` as `(Create)` with `16x16`, `24x24`, `32x32`, and `48x48` 32-bit ARGB frames, without specifying a pixel design or a build-time/generator script to produce the binary `.ico`.
* **Rationale & Recommendation:** Either specify generating `./assets/floater.ico` programmatically in `build.rs` (or a small helper) from a defined vector/pixel spec, or provide exact generation instructions.

---

### 8. Unstated Win32/GDI/COM Handle Lifecycles - Severity: Major
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `L380` (`text.rs`), `L384` (`icons.rs`), `L388` (`surface.rs`), `L396` (`lifecycle.rs`)
* **Discrepancy Description:**
  * `text.rs`: Missing `CoTaskMemFree` on the `PWSTR` returned by `SHGetKnownFolderPath(FOLDERID_Fonts)`.
  * `icons.rs`: Missing `DeleteObject(hbmColor)` + `DeleteObject(hbmMask)` + `HDC` release for `GetIconInfo`/`GetDIBits`, and missing `hbmMask` alpha synthesis when `hbmColor` has zero alpha bytes.
  * `surface.rs`: `CpuSurface::Drop` must restore the original `HGDIOBJ` from `SelectObject` before calling `DeleteObject(hbmp)` and `DeleteDC(hdc)`.
  * `lifecycle.rs`: `SingleInstanceMutex` must call `CloseHandle` on `Drop` and on `ERROR_ALREADY_EXISTS` early exit.
* **Rationale & Recommendation:** Document every handle pair and cleanup rule explicitly in the corresponding file entries.

### 9. `ShelfModel` Case-Folding, `format_size_bytes` Units & `5000`-Cap Semantics - Severity: Major
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 10. ./src/core/model.rs` (`L360`), `#### 20. ./src/platform/metadata.rs` (`L400`), `#### 23. ./src/platform/ole_drop.rs` (`L412`)
* **Discrepancy Description:**
  * `core` has zero `windows` imports, so `normalized_key` must specify pre-case-folding (`to_lowercase()` or `LCMapStringEx`) before `ShelfModel::add_item`.
  * `format_size_bytes` does not specify binary (`1024`) vs decimal (`1000`) units or decimal precision.
  * `MAX_STAGED_ITEMS = 5000` mid-drop behavior is ambiguous between partial-add up to `5000` vs whole-batch rejection.
* **Rationale & Recommendation:** Specify pre-case-folding for `normalized_key`, binary `1024` units with precision, and partial-add up to `5000` (returning `LimitReached` for remaining items).

### 10. `SettingsV1` Directory Creation, Key Case-Sensitivity & `schema_version != 1` Write Guard - Severity: Major
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 13. ./src/core/settings.rs` (`L372`)
* **Discrepancy Description:** Does not specify calling `create_dir_all` on `%LOCALAPPDATA%\Floater\`, behavior of `save_merged_ui_state` when `settings.json` does not exist yet, case-sensitivity of `hotkey.modifiers`/`hotkey.vk`, or aborting `save_merged_ui_state` when `schema_version != 1`.
* **Rationale & Recommendation:** State `create_dir_all`, create-from-memory when absent, case-insensitive key parsing, and aborting write on any invalid/unsupported `schema_version`.

### 11. `OleDropTarget::DragLeave` & STA State Sharing Mechanism - Severity: Major
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 23. ./src/platform/ole_drop.rs` (`L412`), `#### 25. ./src/platform/window.rs` (`L420`)
* **Discrepancy Description:** `ole_drop.rs` omits `IDropTarget::DragLeave` (needed to clear the drop-hover border when the cursor leaves the shelf) and does not specify how `OleDropTarget` and `WndProc` share state (`Rc<RefCell<...>>` vs `GWLP_USERDATA` + `PostMessageW`).
* **Rationale & Recommendation:** Specify `IDropTarget::DragLeave` and the exact STA state-sharing pattern.

### 12. `WM_HOTKEY` Toggle-Hide Branch Omitted in `window.rs` - Severity: Major
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 25. ./src/platform/window.rs` (`L420`)
* **Discrepancy Description:** `WM_HOTKEY` describes only the show path and omits hiding the `HWND` and calling `Renderer::release_buffers()` when `visible == true`.
* **Rationale & Recommendation:** State both toggle branches (`visible == true` -> hide + release buffers; `visible == false` -> flush + show).

### 13. Coverage Command Mismatch (`cargo llvm-cov --lib` vs `./tests/core_behavior.rs`) - Severity: Major
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `### Verification Plan` (`L435`)
* **Discrepancy Description:** `cargo llvm-cov --lib` runs only unit tests inside `src/`, skipping `./tests/core_behavior.rs`.
* **Rationale & Recommendation:** Use `cargo llvm-cov` (without `--lib`, or `--include-tests` / unit tests inside `src/core/*.rs`).

### 14. Overloaded Run-On Sentence in `window.rs` Specification - Severity: Major
* **Reviewer Lens:** `egm-style`
* **Affected Scope:** `DetailedRange`: `#### 25. ./src/platform/window.rs` (`L420`)
* **Discrepancy Description:** `L420` is a single 200+ word sentence mixing window creation, drag/drop, buttons, wheel, hotkeys, timers, DPI, and shutdown.
* **Rationale & Recommendation:** Split into sub-bullets by message/interaction group.

---

### 15. `embed_resource::compile` `#[must_use]` & `build.rs` Rerun Directive - Severity: Nit
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 3. ./build.rs` (`L332`), `L434`
* **Discrepancy Description:** Ignoring `embed_resource::compile(...)`'s `#[must_use]` return value fails `cargo clippy -- -D warnings`, and omitting `cargo:rerun-if-changed=build.rs` suppresses rerun on `build.rs` edits.
* **Rationale & Recommendation:** Check/unwrap the result (`manifest_dir` / `.manifest_required().unwrap()`) and emit `cargo:rerun-if-changed=build.rs`.

### 16. Premultiplied RGBA Swizzle Wording in `CpuSurface::present` - Severity: Nit
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 17. ./src/render/surface.rs` (`L388`)
* **Discrepancy Description:** Says "converting RGBA to premultiplied BGRA" when `tiny-skia::Pixmap` is already premultiplied.
* **Rationale & Recommendation:** Clarify as "swizzling premultiplied RGBA to premultiplied BGRA".

### 17. Single Windows 10/11 `<supportedOS>` GUID - Severity: Nit
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 4. ./assets/floater.manifest` (`L336`)
* **Discrepancy Description:** Says "Windows 10 and Windows 11 `<supportedOS>` compatibility GUIDs" (plural), whereas both share `{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}`.
* **Rationale & Recommendation:** Use singular GUID wording with the exact GUID.

### 18. `PostMessageW(hwnd, WM_NULL, ...)` After `TrackPopupMenu` - Severity: Nit
* **Reviewer Lens:** `egm-codebase-details`
* **Affected Scope:** `DetailedRange`: `#### 22. ./src/platform/tray.rs` (`L408`)
* **Discrepancy Description:** Omits `PostMessageW(hwnd, WM_NULL, 0, 0)` after `TrackPopupMenu` required for reliable menu dismissal on outside clicks.
* **Rationale & Recommendation:** Add `PostMessageW(hwnd, WM_NULL, ...)` after `TrackPopupMenu`.

### 19. `FontRenderer` Failure Mode When `segoeui.ttf` Is Missing - Severity: Nit
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 15. ./src/render/text.rs` (`L380`)
* **Discrepancy Description:** Unstated whether missing `segoeui.ttf` aborts startup or stores `Option<fontdue::Font>` (rendering blank text).
* **Rationale & Recommendation:** Specify `Option<fontdue::Font>` fallback + tray alert.

### 20. Unnamed `WM_TIMER` / `WM_APP_*` Constants & `clear_epoch` Increment Sites - Severity: Nit
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 11. ./src/core/state.rs` (`L364`), `#### 25. ./src/platform/window.rs` (`L420`)
* **Discrepancy Description:** Timer IDs, `WM_APP_*` IDs, and `clear_epoch` increment sites (`Clear All`, `Remove`, post-drop clear) are unnamed.
* **Rationale & Recommendation:** Name constants (`TIMER_HIGHLIGHT_EXPIRY`, `TIMER_PRUNE_DELAY`, `WM_APP_METADATA_DONE`, `WM_APP_PRUNE_DONE`) and list `clear_epoch` increment sites.

### 21. `FloaterDataObject::SetData` `FORMATETC` Matching Fields - Severity: Nit
* **Reviewer Lens:** `egm-implementation-readiness`
* **Affected Scope:** `DetailedRange`: `#### 24. ./src/platform/ole_drag.rs` (`L416`)
* **Discrepancy Description:** Unstated which `FORMATETC` fields are compared when replacing entries.
* **Rationale & Recommendation:** Compare `cfFormat`, `dwAspect`, `lindex`, and `tymed` (ignoring `ptd`).

### 22–27. Style & Phrasing Polish in `DetailedRange` (`egm-style` Nits #1–#7) - Severity: Nit
* **Reviewer Lens:** `egm-style`
* **Affected Scope:** `DetailedRange`: `L344`, `L368`, `L380`, `L400`, `L412`, `L435`, `L446`
* **Discrepancy Description:** `"stays sharp"` (`L344`), filler `"explicitly"` (`L368`), `"dynamically"` + uncalibrated `"keeping startup/idle RAM minimal"` (`L380`), `"lightweight worker"` (`L400`), `"stopping cleanly"` (`L412`), `"line/branch coverage"` on stable `cargo llvm-cov` (`L435`), and boilerplate footer (`L446`).
* **Rationale & Recommendation:** Tighten wording to concrete technical phrasing and calibrate `cargo llvm-cov` line/region coverage on stable Rust.
