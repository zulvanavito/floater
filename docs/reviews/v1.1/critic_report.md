# Critic Review Report — Floater v1.1 (`Stage 7`)

* **Target:** `docs/designs/floater-v1.1.md` (`FeatureRange: 1..204`)
* **Reviewers:** `egm-design`, `egm-structural`, `egm-style`

## Summary Breakdown

* **Blocker:** 0
* **Major:** 7
* **Nit:** 7

## Findings (Major -> Nit)

### 1. [Major] Missing `## Risks & Mitigations` Section (`egm-design`, `egm-structural`)
* **Scope:** `L181–190` (`## Non-Functional Requirements`)
* **Finding:** `feature-spec-standard.md` requires explicit failure modes, security/scalability limits, and mitigations (`## Risks & Mitigations`). `FeatureRange` omits operational risks including silent OS `WH_MOUSE_LL` unhooking, UIPI blocking `WH_MOUSE_LL` over elevated windows, potential EDR/anti-cheat heuristics on global hooks, `OpenClipboard` contention, `TempDrop` disk exhaustion, and `PendingImage` encode failures.

### 2. [Major] Contradictory `<= 24 MB` vs. `4096×4096` DIB Cap (`egm-design`)
* **Scope:** `L25, L116, L179, L185`
* **Finding:** A `4096×4096` 32-bit `CF_DIB` is `64 MB` (and 4K `3840×2160` is `~31.6 MB`), so `<= 24 MB` silently rejects `4096×4096` 32-bit screenshots (`~2508×2508` max at 32bpp). Furthermore, holding a `24 MB` DIB buffer alongside the `12–15 MB` baseline risks crossing `< 30 MB` before `trim_working_set()` runs.

### 3. [Major] Missing `PendingImage` Encode-Failure Path & Whole-Shelf Drag Lock (`egm-design`)
* **Scope:** `L107, L109`
* **Finding:** `start_list_drag` refuses `SHDoDragDrop` while *any* `PendingImage` row is encoding, and only the `WM_APP_TEMP_READY` success path is specified in `FeatureRange`. An encode failure on a malformed DIB would leave a permanent `"Preparing..."` row blocking the entire shelf.

### 4. [Major] Unbounded Synchronous `CFSTR_FILECONTENTS` (`50 MB/item`) on STA Thread (`egm-design`)
* **Scope:** `L25, L117`
* **Finding:** Reading `N × 50 MB` virtual attachments synchronously on the STA thread blocks `WndProc` and freezes both Floater and the drag source. Add a per-drop total byte/time budget or async fallback.

### 5. [Major] Decorative Adverbs & Uncalibrated Timing Claim (`egm-style`)
* **Scope:** `L21, L45, L62, L63, L133, L139, L186`
* **Finding:** Remove decorative adverbs (`reliably`, `briefly`, `rapidly`, `cleanly`), and calibrate `L186` (`(< 1 µs)`) as an NFR target (`must complete in < 1 µs`) rather than an observed fact.

### 6. [Nit] 32-bit `hash8` Filename Collision & `cFileName` Overwrite Risk (`egm-design`)
* **Scope:** `L117, L134`
* **Finding:** Truncated 8-hex-digit hashes (`snippet-<hash8>.txt`, `link-<hash8>.url`) and raw sanitized `cFileName` (`image.png` from two tabs) can collide and overwrite distinct `TempDrop` files. Use 64-bit `hash16` or unique suffixes.

### 7. [Nit] `excluded_apps` Format & `paste_hotkey` Conflict Handling (`egm-design`)
* **Scope:** `L140–141`
* **Finding:** Clarify whether `excluded_apps` requires `.exe` suffix and confirm `paste_hotkey` (`HOTKEY_ID_PASTE`) conflicts trigger the same tray balloon/logging behavior as `Win + \`.

### 8. [Nit] Style & Punctuation Polish (`egm-structural`, `egm-style`)
* **Scope:** `L3–5, L11, L13, L20, L25–37, L43–63, L126, L141, L147–179, L185–188`
* **Finding:** Standardize bold-colon placement (`**Label:**`), replace mixed `paste_hotkey` notation (`["Win", "Shift"] + "VK_OEM_5"`) with JSON shape, drop redundant `Rejected by author:` prefix inside `**Reason for Rejection**`, and replace `Pure-Rust` / `100% offline` / `Target-Safe` / `naively` / `disproportionate` with plain direct wording.
