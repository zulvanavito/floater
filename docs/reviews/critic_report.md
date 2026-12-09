# Goldfish Review Report — Stage 7 (Critic Review — Re-Audit 1/1)

* **Target:** `docs/designs/floater-v1.md` (`FeatureRange: 1..317`)
* **Standard:** `feature-spec-standard.md`, Plain-English Standard (`egm-style`)
* **GoldfishContext:** `concepts_brief.md`
* **Audit Status:** Re-Audit 1/1 (**1-Audit Convergence Cap Reached**)

## Reviewer Status

| Reviewer | Status |
| :--- | :--- |
| `egm-design` | completed |
| `egm-structural` | completed |
| `egm-style` | completed |

## Summary Breakdown

* **Blocker:** 0
* **Major:** 2
* **Nit:** 5

## Prior Findings Resolution Summary

* **Resolved:** Dedicated `## Risks & Mitigations` section added (`274..280`); trailing H2 headings promoted (`304`, `308`) with clickable link (`306`); `< 30 MB` hard ceiling and target/mechanism phrasing calibrated across `FeatureRange`; `6`-row viewport cap specified (`173`); `fontdue` lazy fallback (`msyh.ttc`, `seguisym.ttf`) documented (`130`); `show`/`start_shelf_drag` synchronous local `GetFileAttributesExW` validation added (`60`, `200`); hotkey modifier validation (`164`) and corrupt-JSON read-modify-merge abort (`146`, `206`) specified; `OutgoingDragGuard` extended across `DragDetect` (`117`, `140..143`); elevated-source UIPI UX documented (`208`); and `SetData` returns `E_NOTIMPL` on `fRelease == FALSE` (`195`).

---

## Prioritized Findings (Blockers -> Major -> Nits)

### 1. Lazy `msyh.ttc` Fallback Font Memory Impact & Release on `Hidden` - Severity: Major
* **Reviewer Lens:** `egm-design`
* **Affected Scope:** `FeatureRange`: Lines `130`, `183`, `274..280`, `292`
* **Discrepancy Description:** Lazy-loading `msyh.ttc` (`~18–20 MB` on Windows 10/11) via `fontdue` on the first non-Latin/CJK filename can push working set past the `< 20 MB` active target and `< 30 MB` hard ceiling. Because `L183` only releases `CreateDIBSection` and `Pixmap` on `Hidden`, loaded fallback font data remains resident and can exceed `< 12 MB` idle.
* **Rationale & Recommendation:** Document this memory delta in `## Risks & Mitigations` (`274..280`) and drop lazily loaded fallback `fontdue::Font` instances on `Hidden` (or memory-map the font file).

### 2. Background UNC Worker Stale-Result Cancellation & `WM_DESTROY` Detach - Severity: Major
* **Reviewer Lens:** `egm-design`
* **Affected Scope:** `FeatureRange`: Lines `190`, `200`, `206`, `280`
* **Discrepancy Description:** `FeatureRange` states that remote/UNC `GetFileAttributesExW` lookups run on a background worker posting results to `HWND`, without specifying how stale responses after `Clear All` / item removal are discarded or confirming that `WM_DESTROY` detaches the worker instead of blocking shutdown on an unreachable UNC share.
* **Rationale & Recommendation:** State in `FeatureRange` that worker results are keyed by a monotonic shelf generation/epoch ID (`clear_epoch`) and that `WM_DESTROY` detaches in-flight UNC worker threads without waiting.

### 3. `MAX_PATH` Off-by-One Threshold (`<= 260` vs. `< 260`) - Severity: Nit
* **Reviewer Lens:** `egm-design`
* **Affected Scope:** `FeatureRange`: Line `278`
* **Discrepancy Description:** Line `278` strips `\\?\` for paths `<= 260` characters. Win32 `MAX_PATH` (`260`) includes the terminating NUL character, so 260-character paths fail legacy `MAX_PATH` APIs without `\\?\`.
* **Rationale & Recommendation:** Clarify the threshold as `< 260` characters (`<= 259` usable UTF-16 code units).

### 4. Uncalibrated Alternative Timing Range (`100–300 ms`) - Severity: Nit
* **Reviewer Lens:** `egm-style`
* **Affected Scope:** `FeatureRange`: `Alternative C`, Line `227`
* **Discrepancy Description:** `"100–300 ms device teardown/recreation lag"` is stated without `"typical"` qualification (unlike `"typically adds 35–80+ MB"` in the same sentence).
* **Rationale & Recommendation:** Qualify as `"typical 100–300 ms device teardown/recreation lag"`.

### 5. Subjective Adjective (`"native sharpness"`) - Severity: Nit
* **Reviewer Lens:** `egm-style`
* **Affected Scope:** `FeatureRange`: `CUJ 4`, Line `66`
* **Discrepancy Description:** `"render at native sharpness without a size jump"` uses subjective phrasing.
* **Rationale & Recommendation:** Replace with `"render at the monitor's native DPI scale without a size jump"`.

### 6. Repeated Adjective (`"minimal"`) in Single Sentence - Severity: Nit
* **Reviewer Lens:** `egm-style`
* **Affected Scope:** `FeatureRange`: `Technical Plan`, Line `130`
* **Discrepancy Description:** `"minimal Windows fallback fonts ... so startup/idle RAM stays minimal"` repeats `"minimal"` in one sentence.
* **Rationale & Recommendation:** Replace the second occurrence with `"bounded"`.

### 7. Inconsistent Horizontal Rule Section Dividers - Severity: Nit
* **Reviewer Lens:** `egm-structural`
* **Affected Scope:** `FeatureRange`: Lines `7`, `272`, `282`, `302`, `316` vs. other H2 headings
* **Discrepancy Description:** Horizontal rules (`---`) appear only at select H2 boundaries.
* **Rationale & Recommendation:** Standardize divider placement across H2 sections (previously declined as stylistic preference).
