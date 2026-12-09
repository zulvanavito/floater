**What this proposes**

Floater v1 is a native Windows 10 and Windows 11 desktop utility written in Pure Rust using the `windows` crate. It runs in the background as a system tray application and opens a non-focus-stealing (`WS_EX_NOACTIVATE`) floating shelf via a global hotkey (`Win + \`) or the tray icon so users can collect local file and folder path references (`CF_HDROP`) from multiple directories and drag the entire batch out in one operation. It uses a three-layer architecture that separates a pure-Rust core domain from Win32/COM platform code and a pure-CPU rendering pipeline (`tiny-skia`, `fontdue`, and `CreateDIBSection`/`UpdateLayeredWindow`) to stay under a 20–30 MB RAM ceiling with zero GPU dependencies.

**How the existing system works, per this document**

Floater v1 is a new application with no existing Floater codebase described. Per this document, users currently collect files across multiple Windows locations by using `Alt+Tab` while holding a mouse drag, opening side-by-side File Explorer windows, creating temporary Desktop folders, or using Windows Clipboard History (`Win+V`), which only stores individual text and image clips rather than batchable file path references. Existing cross-platform floating utilities typically bundle web runtimes or GPU rendering stacks that increase background memory usage and interfere with Windows focus and drag semantics. At the OS level, Windows provides `WS_EX_NOACTIVATE`, OLE drag-and-drop (`IDropTarget`, `IDataObject`, `SHDoDragDrop`), `SHCreateDataObject` (which is limited to a single parent folder `PIDL`), `PerMonitorV2` DPI scaling, and User Interface Privilege Isolation (UIPI), which blocks drags from elevated processes into unelevated applications.

---

### Findings

1. **Severity**: Nit
   **Affected Scope**: `CUJ 1` (line 47), `Section 5: Native OLE Drag-and-Drop Protocol` (line 195), `Section 3` (line 171), `src/core/layout.rs` (line 353)
   **Discrepancy Description & Rationale**: Line 47 refers to "the shelf item-list grip" and line 195 refers to "a non-empty list body/grip", whereas Section 3 (line 171) and `LayoutEngine` (line 353) only define a `HeaderMove` handle and `ListBody` with no separate grip sub-region. Clarifying that `ListBody` itself (excluding row `Remove` buttons) is the outbound drag surface would remove this terminology mismatch.

2. **Severity**: Nit
   **Affected Scope**: `ShelfItem Model` (line 136), `Section 3: Viewport & Virtual Scroll` (line 172)
   **Discrepancy Description & Rationale**: Line 136 uses the phrase "non-hydrating normalized comparison key" before OneDrive Files On-Demand placeholder hydration is explained on lines 283 and 385. Similarly, line 172 states "a fixed row cap" without stating the value `6`, which is introduced later on lines 284 and 353 (`MAX_VISIBLE_ROWS = 6`).

3. **Severity**: Nit
   **Affected Scope**: `SettingsV1 Schema` (lines 156–160), `Section 3: Monitor Resolution, Clamping & WM_DPICHANGED` (line 176), `src/core/settings.rs` (line 357)
   **Discrepancy Description & Rationale**: `SettingsV1::last_position` stores `x`, `y`, and `monitor_dpi`, but neither Section 3 (line 176) nor `layout.rs` (line 353) states whether `x` and `y` are physical or logical pixels or how `monitor_dpi` is used when restoring and clamping `last_position` against `rcWork`.

4. **Severity**: Nit
   **Affected Scope**: `src/core/state.rs` (line 349), `src/platform/metadata.rs` (line 385), `src/platform/window.rs` (line 405)
   **Discrepancy Description & Rationale**: `OutgoingDragGuard` defines `clear_epoch: u64`, and `metadata.rs` / `window.rs` verify `WM_APP_*` async results against `clear_epoch`, but the document does not explicitly state which state transitions increment `clear_epoch` (such as `ClearAll` or item removal).

5. **Severity**: Nit
   **Affected Scope**: `Section 5: State Transitions` (line 199) vs. `src/platform/window.rs` (line 405)
   **Discrepancy Description & Rationale**: Line 199 states that `reconcile_pending` is flushed synchronously for local non-UNC paths whenever the user triggers `show` or `start_shelf_drag`. Line 405 explicitly mentions this flush for `WM_HOTKEY` and `list WM_LBUTTONDOWN`, but omits tray-triggered `show` (`ToggleVisibility` / `Show/Hide Shelf`).

6. **Severity**: Nit
   **Affected Scope**: `Section 1` (line 82), `Section 2` (line 140), `Section 5` (line 186), `src/main.rs` (line 337), `Verification Plan` (line 424)
   **Discrepancy Description & Rationale**: `STA` (Single-Threaded Apartment) on lines 82, 140, 186, and 337 and `LMB` (left mouse button, spelled out on line 52) on line 424 are used without expansion.

---

* **Target:** `docs/designs/floater-v1.md` (`FeatureRange: 1..306`, `DetailedRange: 307..431`)
* **Audit Status:** Re-Audit 1/1 (**1-Audit Convergence Cap Reached**)
* **Reviewer Status:** `egm-comprehension` — `completed`
* **Summary Breakdown:** `0 Blocker`, `0 Major`, `6 Nit`
