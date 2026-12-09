# Goldfish Annotated Review Report

**Status:** resolved
**Target:** `docs/designs/floater-v1.md` (`Lines 1–306`)

## Prioritized Findings & AI Suggestions

### Issue 1 [`egm-design`, `egm-structural`] - Severity: Blocker
*   **Affected Scope:** [Lines 1–306](docs/designs/floater-v1.md#L1-L306) (`Non-Functional Requirements` / missing `Risks & Mitigations`)
*   **Discrepancy Description:** The specification lacks a dedicated `## Risks & Mitigations` section and leaves four scalability/failure limits undefined: staged item count / `CF_HDROP` `HGLOBAL` cap, `IconCache` growth cap/eviction, `MAX_PATH` (`longPathAware` / `\\?\` prefix handling), and `OleInitialize` / `CreateDIBSection` allocation failures.
*   **Rationale:** `feature-spec-standard.md` requires a dedicated risks and limits section calling out failure modes, security implications, and scalability limits.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid structural and design gap. Adding `## Risks & Mitigations` before `## Non-Functional Requirements` closes all four scalability and initialization failure modes.
*   ***Proposed Edit:***
    *   Location: Before `## Non-Functional Requirements` (`docs/designs/floater-v1.md#L271`)
    *   Change: Insert `## Risks & Mitigations` covering: (1) staged item cap (`5,000` paths max, tray warning on overflow), (2) `IconCache` bounded LRU cap (`128` entries, ~1.2 MB max), (3) `longPathAware` manifest + stripping `\\?\` when `<= 260` chars (passing `\\?\` only for `> 260` chars), and (4) error logging + tray alert on `OleInitialize` or `CreateDIBSection` failure.

### Issue 2 [`egm-structural`] - Severity: Major
*   **Affected Scope:** [Lines 293–297](docs/designs/floater-v1.md#L293-L297) (`### Additional Resources`, `### Future Improvements`)
*   **Discrepancy Description:** Both headings use `###` (H3) after the horizontal rule following `## Non-Functional Requirements`, nesting them incorrectly under `Non-Functional Requirements`.
*   **Rationale:** Independent top-level sections must use H2 (`##`).
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid heading hierarchy fix.
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L293`, `#L297`
    *   Change: Promote `### Additional Resources` -> `## Additional Resources` and `### Future Improvements` -> `## Future Improvements`.

### Issue 3 [`egm-style`] - Severity: Major
*   **Affected Scope:** [Lines 13, 28, 182, 215, 221, 227, 281](docs/designs/floater-v1.md#L13)
*   **Discrepancy Description:** `< 20–30 MB` combines a less-than operator with a range, leaving unclear whether the hard ceiling is `20 MB` or `30 MB`.
*   **Rationale:** A hard ceiling must be a single unambiguous number.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid clarity fix.
*   ***Proposed Edit:***
    *   Location: Lines `13, 28, 182, 215, 221, 227, 281`
    *   Change: Replace `< 20–30 MB` with `< 30 MB` hard ceiling (targeting `< 20 MB` active, `< 12 MB` idle).

### Issue 4 [`egm-style`] - Severity: Major
*   **Affected Scope:** [Lines 28, 54, 214, 220, 226, 282](docs/designs/floater-v1.md#L28)
*   **Discrepancy Description:** Uses uncalibrated absolute claims ("zero UI cold-start lag", "appears immediately (`< 2 ms` paint, zero cold-start delay)", `~0%` idle CPU) and uncited alternative runtime figures (`80–200+ MB`, `40–100+ MB`, `35–80+ MB`, `100–300 ms`).
*   **Rationale:** Performance numbers before implementation must be stated as design targets, verifiable mechanisms, or typical estimates.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid Plain-English calibration fix.
*   ***Proposed Edit:***
    *   Location: Lines `28, 54, 214, 220, 226, 282`
    *   Change: Frame `< 2 ms` repaint as a target (enabled by resident `HWND`), replace `~0%` idle CPU with "no polling or frame loop when idle", remove "zero cold-start lag/delay" and "immediately", and qualify alternative runtime numbers as typical estimates.

### Issue 5 [`egm-style`, `egm-design`] - Severity: Major
*   **Affected Scope:** [Line 172](docs/designs/floater-v1.md#L172) vs. [Line 284](docs/designs/floater-v1.md#L284)
*   **Discrepancy Description:** Line `172` says "a fixed row cap" without stating `6`, which appears later at line `284`.
*   **Rationale:** Section 3 geometry should be self-contained.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid consistency fix.
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L172`
    *   Change: Replace "a fixed row cap" with "up to `6` visible rows".

### Issue 6 [`egm-design`] - Severity: Major
*   **Affected Scope:** [Lines 130, 181, 302](docs/designs/floater-v1.md#L130) (`fontdue` text rendering)
*   **Discrepancy Description:** `floater-v1.md` loads only `segoeui.ttf` via `fontdue` and renders replacement glyphs (`□`) for unsupported code points, breaking CJK, non-Latin, and Emoji filenames compared to `concepts_brief.md` (`L36`).
*   **Rationale:** Non-Latin/CJK/Emoji filenames become unreadable in the shelf list.
*   ***AI Suggestion:*** ESCALATE
*   ***Justification:*** The author explicitly locked `fontdue` with `segoeui.ttf` and replacement glyphs (no secondary font discovery) in Stage 6, deferring DirectWrite to `Future Improvements`. Confirm whether to keep replacement glyphs as an accepted v1 trade-off, add a minimal fallback font list, or switch to CPU DirectWrite (`IDWriteBitmapRenderTarget`).
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L130`
    *   Change: Pending author decision (keep `fontdue` replacement glyph as accepted v1 trade-off, add fallback fonts, or use CPU DirectWrite).

### Issue 7 [`egm-design`] - Severity: Major
*   **Affected Scope:** [Lines 59–60, 199](docs/designs/floater-v1.md#L199) (`300 ms` post-`Move` timer)
*   **Discrepancy Description:** Explorer `IFileOperation` moves of large files or cross-volume transfers can exceed `300 ms`, leaving stale paths after the single delayed check fires; skipping UNC paths in the synchronous fallback leaves stale network paths on early re-drag.
*   **Rationale:** Single-shot `300 ms` timer is insufficient for slow moves.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid reliability improvement that preserves the author's `reconcile_pending` mechanism.
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L59-L60`, `#L199`
    *   Change: Re-run local `GetFileAttributesExW` validation at the start of every `start_shelf_drag` and `show` whenever `Keep-Open` is active (in addition to `reconcile_pending` timer cancellation), and document eventual consistency for slow UNC moves.

### Issue 8 [`egm-design`] - Severity: Major
*   **Affected Scope:** [Lines 146, 164, 205](docs/designs/floater-v1.md#L146-L164) (Hotkey modifiers & corrupt-disk merge)
*   **Discrepancy Description:** `L164` allows `modifiers: []` paired with `"A"`–`"Z"` or `"0"`–`"9"`, hijacking normal typing globally, and `L146`/`L205` do not specify aborting read-modify-merge if disk `settings.json` fails to parse during `ReleaseCapture`/`Keep-Open`/`WM_DESTROY`.
*   **Rationale:** Prevents global typing hijack and accidental overwrite of user-edited `settings.json` with syntax errors.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid safety fix.
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L146`, `#L164`, `#L205`
    *   Change: Require at least one modifier for non-`F1`–`F12` keys, and specify that if disk `settings.json` fails to parse during read-modify-merge, Floater aborts the write (preserving the user's file) and logs a warning.

### Issue 9 [`egm-design`] - Severity: Major
*   **Affected Scope:** [Lines 117, 140–143, 195, 204, 207](docs/designs/floater-v1.md#L195) (`DragDetect` re-entrancy & UIPI UX)
*   **Discrepancy Description:** `RegisterHotKey` still summons the shelf over elevated windows where UIPI blocks drops silently; `DragDetect` runs a modal mouse-tracking loop before `is_dragging_out` is set in `OutgoingDragGuard`.
*   **Rationale:** Protects `WM_HOTKEY`/`WM_DPICHANGED`/tray commands during `DragDetect` and documents elevated-window summon UX.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid edge-case fix.
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L140-L143`, `#L195`, `#L207`
    *   Change: Extend `OutgoingDragGuard` deferral across `DragDetect` as well as `SHDoDragDrop`, and note in UIPI Boundary that summoning over an elevated window shows the OS no-drop cursor (documented in `README.md`).

### Issue 10 [`egm-design`] - Severity: Major
*   **Affected Scope:** [Line 194](docs/designs/floater-v1.md#L194) (`SetData` `fRelease == FALSE`)
*   **Discrepancy Description:** Returning `E_INVALIDARG` on `fRelease == FALSE` can cause some shell drop targets or drag helpers to treat the `IDataObject` as malformed.
*   **Rationale:** `E_NOTIMPL` is the standard COM signal for unsupported `SetData` ownership modes without invalidating the object.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Valid COM contract refinement (author rejected deep-copying `fRelease == FALSE` in Stage 6, so `E_NOTIMPL` is the clean replacement).
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L194` (and synced `#L401` in Detailed Implementation)
    *   Change: Replace `E_INVALIDARG` with `E_NOTIMPL`.

### Issue 11 [`egm-style`] - Severity: Nit
*   **Affected Scope:** [Lines 13, 32, 54, 115, 220, 227, 276](docs/designs/floater-v1.md#L13)
*   **Discrepancy Description:** Promotional/subjective phrasing ("clean baseline", "100% offline", "100% Safe Rust", "Scale crisply", "safe cursor-relative offset", "developer ergonomics", "unnecessary ... complexity").
*   **Rationale:** Violates Plain-English Standard.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Easy editorial cleanup.
*   ***Proposed Edit:***
    *   Location: Lines `13, 32, 54, 115, 220, 227, 276`
    *   Change: Replace with concrete, objective phrasing.

### Issue 12 [`egm-style`] - Severity: Nit
*   **Affected Scope:** [Lines 23, 119, 256](docs/designs/floater-v1.md#L23)
*   **Discrepancy Description:** Colloquial terms ("stays out of the way", "never clobbered", "hijacking breakpoint toggles").
*   **Rationale:** Formal technical prose improves clarity.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Easy editorial cleanup.
*   ***Proposed Edit:***
    *   Location: Lines `23, 119, 256`
    *   Change: Replace with "remains hidden until summoned", "never overwritten", and "overriding breakpoint toggles".

### Issue 13 [`egm-style`] - Severity: Nit
*   **Affected Scope:** [Lines 72, 143, 146, 175, 194, 195, 277](docs/designs/floater-v1.md#L143)
*   **Discrepancy Description:** Overuse of "strict"/"strictly" (6 times), "automatically restores", "reveal atomically", and "explicitly rejects".
*   **Rationale:** Trims filler adverbs and fixes "atomically" on a single Win32 `SetWindowPos` call.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Easy editorial cleanup.
*   ***Proposed Edit:***
    *   Location: Lines `72, 143, 146, 175, 194, 195, 277`
    *   Change: Remove redundant modifiers and write "reveal in a single `SetWindowPos` call".

### Issue 14 [`egm-style`, `egm-design`] - Severity: Nit
*   **Affected Scope:** [Lines 118, 130, 136, 171, 181, 199, 284](docs/designs/floater-v1.md#L118)
*   **Discrepancy Description:** Minor imprecise phrasing (`O(1) optional byte size`, `convert RGBA to premultiplied BGRA`, `~300 ms`, `Zero retained live HICON handles`, `L171` verbless fragment).
*   **Rationale:** Improves technical precision.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Easy editorial cleanup.
*   ***Proposed Edit:***
    *   Location: Lines `118, 130, 136, 171, 181, 199, 284`
    *   Change: Tighten phrasing (`swizzle premultiplied RGBA to premultiplied BGRA`, `300 ms`, `Zero retained HICON handles`, split `L171` into two clear sentences).

### Issue 15 [`egm-structural`] - Severity: Nit
*   **Affected Scope:** [Line 295](docs/designs/floater-v1.md#L295)
*   **Discrepancy Description:** `../../concepts_brief.md` is inline code instead of a Markdown link.
*   **Rationale:** Clickable relative link improves navigation.
*   ***AI Suggestion:*** PROPOSE FIX
*   ***Justification:*** Simple formatting fix.
*   ***Proposed Edit:***
    *   Location: `docs/designs/floater-v1.md#L295`
    *   Change: Replace with `[concepts_brief.md](../../concepts_brief.md)`.

### Issue 16 [`egm-structural`] - Severity: Nit
*   **Affected Scope:** [Lines 7, 271, 291, 305](docs/designs/floater-v1.md#L7)
*   **Discrepancy Description:** Horizontal rules (`---`) appear inconsistently across top-level H2 boundaries.
*   **Rationale:** Stylistic preference only; current boundaries separate metadata, NFRs, trailing sections, and Detailed Implementation clearly.
*   ***AI Suggestion:*** DECLINE
*   ***Justification:*** Current placement matches the design doc template's major boundary dividers.
