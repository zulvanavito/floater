# Goldfish Review Report — Stage 8 (Intermediate Zoom Out Review — Re-Audit 1/1)

* **Target:** `docs/designs/floater-v1.md` (`Lines 1–446`; `FeatureRange: 1..317`, `DetailedRange: 318..446`)
* **Standard:** `zoom-out-standard.md`
* **GoldfishContext:** `concepts_brief.md`
* **Audit Status:** Re-Audit 1/1 (**1-Audit Convergence Cap Reached**)

## Reviewer Status

| Reviewer | Status |
| :--- | :--- |
| `egm-zoom-out` | completed |

## Summary Breakdown

* **Blocker:** 0
* **Major:** 1
* **Nit:** 1

## Prior Findings Resolution Summary

* **Resolved:** `./src/lib.rs` (`L350–352`) added exporting `pub mod core;`; `fontdue` locked to `segoeui.ttf` + `\u{FFFD}` replacement glyph only (`L130`, `L380`); `MAX_STAGED_ITEMS = 5000` and `<= 259` `\\?\` stripping wired into `DetailedRange` (`L360`, `L400`, `L412`, `L416`, `L420`, `L424`); `save_merged_ui_state` committed exclusively in `WM_CAPTURECHANGED` (`L420`); and `FeatureRange` implementation weeds trimmed.
* **Author-Retained Trade-offs:** `src/core/state.rs` and `src/render/surface.rs` remain separate files per author choice.

---

## Prioritized Findings (Blockers -> Major -> Nits)

### 1. `\\?\` Prefix Stripping Function Unreachable from `tests/core_behavior.rs` - Severity: Major
* **Reviewer Lens:** `egm-zoom-out`
* **Affected Scope:** `DetailedRange`: `#### 8. ./src/lib.rs` (L350–352), `#### 20. ./src/platform/metadata.rs` (L398–400), `#### 26. ./tests/core_behavior.rs` (L422–424)
* **Discrepancy Description:** `strip_extended_prefix_if_short` is defined in `./src/platform/metadata.rs` (`L400`), while `./src/lib.rs` (`L352`) exports only `pub mod core;`. Because `./tests/core_behavior.rs` (`L424`) imports `floater::core::*` via `./src/lib.rs`, it cannot access `metadata.rs` to test the `<= 259` vs `>= 260` `\\?\` prefix stripping boundary.
* **Rationale & Recommendation:** Move `strip_extended_prefix_if_short` (pure UTF-16 length logic with zero Win32 FFI) into `./src/core/` (e.g., `./src/core/model.rs`) so it sits in the pure-Rust domain layer and is directly testable by `tests/core_behavior.rs`.

### 2. Minor Code-Symbol Leakage in `FeatureRange` and `ReleaseCapture` vs `WM_CAPTURECHANGED` Wording - Severity: Nit
* **Reviewer Lens:** `egm-zoom-out`
* **Affected Scope:** `FeatureRange`: `## Non-Functional Requirements` (L295, L300); `DetailedRange`: `#### 13. ./src/core/settings.rs` (L372), `### Verification Plan` (L442)
* **Discrepancy Description:** `L295` and `L300` in `FeatureRange` still reference implementation symbols (`ReleaseCapture`, `WM_DESTROY`, `std::panic::set_hook`), and `L295`, `L372`, and `L442` still cite `ReleaseCapture` as the `settings.json` write trigger whereas `window.rs` (`L420`) specifies committing `save_merged_ui_state` exclusively inside `WM_CAPTURECHANGED`.
* **Rationale & Recommendation:** Align `L295`, `L372`, and `L442` with `WM_CAPTURECHANGED` (or high-level capture completion in `FeatureRange`).
