# Intermediate Zoom Out Report — Floater v1.1 (`Stage 8`)

* **Target:** `docs/designs/floater-v1.1.md` (`1..305`)
* **Standard:** `zoom-out-standard.md`
* **Reviewer:** `egm-zoom-out`

## Summary Breakdown

* **Blocker:** 0
* **Major:** 5
* **Nit:** 2

## Findings

1. **[Major] Unjustified `TempDropWorker` Duplication vs. `MetadataWorker` (`L71, L92–97, L257–264`):** Either reuse `MetadataWorker` or explicitly document why PNG encoding requires an isolated thread (preventing stalled UNC network queries from blocking local PNG encoding).
2. **[Major] `FloaterDataObject` Coupled to `TempDrop` Disk Materialization & Unpinned Lifecycle (`L123, L134, L227, L284`):** Move `.txt`/`.url` materialization and pinned-path ownership into `temp_drop.rs` / `ShelfModel` rather than `ole_drag.rs`.
3. **[Major] `MouseHookThread` Unconditionally Installed When `shake_enabled == false` (`L139–140, L269–271, L289–290`):** Manage `Option<MouseHookThread>` dynamically so the hook is installed only when `shake_enabled == true`.
4. **[Major] Unbounded Multi-Item Synchronous STA Read for `CFSTR_FILECONTENTS` (`L25, L117, L282`):** Add a bounded per-drop total-bytes ceiling across `lindex = 0..N` to prevent slow shell extensions/archives from freezing `WndProc`.
5. **[Major] Altitude Drops in `Technical Plan` (`L108, L117, L134, L139–140`):** Keep `Technical Plan` at component contracts/data flow; move code-level identifiers and Win32 call chains out of `FeatureRange`.
6. **[Nit] Speculative `excluded_apps` Config Without UI (`L14, L140, L240–241, L271`):** Low-risk (fails open), borderline YAGNI alongside `VK_LBUTTON` gate + `SHQueryUserNotificationState()` + tray toggle.
7. **[Nit] `<= 24 MB` vs. `4096×4096` DIB Cap Contradiction (`L25, L116, L179, L260`):** Clarify `24 MB` as the governing byte ceiling and `4096×4096` as a per-axis guard for narrower/lower-bpp images.
