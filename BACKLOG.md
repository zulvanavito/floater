# Floater Backlog

Planned work and roadmap tracks for **Floater**.

**Status Legend:** `[ ]` Todo · `[-]` In Progress · `[x]` Done

---

## Track 1 — `v1.1.x` Operational Polish & Release Engineering
Low-risk daily usability and distribution improvements on top of `v1.1.0`:

- [x] **Tray Toggle "Start with Windows":** Add tray menu entry to register/unregister the active executable path in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`src/platform/autostart.rs`) without requiring manual `shell:startup` shortcut setup.
- [x] **GitHub Actions CI & Automated Release Workflow:** Configure `.github/workflows/ci.yml` and `.github/workflows/release.yml` to run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build --release`, and publish `floater-<tag>-windows-x64.{exe,zip}` + `SHA256SUMS.txt` on `v*` tags.
- [x] **Windows Installers (NSIS + WiX MSI) & GitHub Release Installer Assets:** Add `installer/floater.nsi` (NSIS), `installer/floater.wxs` (WiX Toolset v3.14), and `scripts/build-installer.ps1` for per-user Windows 10/11 setup/uninstall (`floater-<tag>-windows-x64-setup.exe` & `floater-<tag>-windows-x64.msi`) and publish them automatically on GitHub Releases alongside portable builds and `SHA256SUMS.txt`.
- [x] **Minor UX & Diagnostic Polish:** Reflect active summon/paste hotkeys dynamically in the tray tooltip and add an **Open TempDrop Folder** menu shortcut.
- [x] **README Overhaul (Paperclip-Style Structure):** Restructure [README.md](README.md) with centered hero/badges, 3-step workflow table, `"Works with"` matrix, Four Pillars, 3-column Feature grid, `"Without vs. With"` comparison, ASCII architecture diagram + subsystem table, FAQ, and Roadmap preview.

## UI/UX Refresh — Dropover Pure Square & Icon-Aligned Polish (Option A)
Squircle-inspired visual overhaul matching [assets/floater.png](assets/floater.png) and the rounded-square Dropover layout (pure-CPU `tiny-skia`, dark-only palette, `< 30 MB` Working Set, `WS_EX_NOACTIVATE`):

- [x] **`CompactSquare` Geometry (`220×220`, `r = 24 px`) & Frameless Chrome:** Replace rectangular `320 px` bar header/divider with rounded square chrome featuring top-left circular `×` (`HideBtn`), top-right circular `Pin` (`KeepOpenBtn`), conditional circular `≡` (`ToggleExpandBtn` when `items >= 1`), and divider-free top `HeaderMove` drag region.
- [x] **Square Content States (`Empty`, `Stacked`, `Preparing`):**
  - Empty state: subtle `tiny-skia` Floater cloud vector silhouette + `"Drop or Paste"` + bottom pill `Paste` button (Cyan glow on `drop_hover`).
  - Stacked items state: centered `56×56` icon (1 item) or angled stacked icons (multi-item) + compact summary (`filename` or `"N items · total size"`), wide center `ListBody` drag-out zone, and bottom pill controls (`Text`/`File` chip for single text/URL + `Clear` / `Paste`).
  - Preparing state (`PendingImage`): `"Preparing..."` label + indeterminate Cyan–Royal Blue pill progress bar + bottom pill `Cancel` button.
- [x] **`ExpandedList` Detail Toggle (`300×308`, `r = 22 px`):** Toggleable scrollable detail view showing per-row `×` remove buttons and a collapse-to-square button (automatically collapsing back to `CompactSquare` when empty).
- [x] **Dark Navy-Slate Glass + Cyan–Royal Blue Theme (Dark-Only):** Diagonal translucent Navy-Slate fill (`#111827` -> `#1A2234`, `alpha ~228–236`), 2-layer glass rim (`1 px` dark outer + `1 px` inner ice-blue highlight), Cyan (`#38BDF8`) -> Royal Blue (`#2563EB`) active accents, translucent circular/pill buttons, and `400–500 ms` rounded border pulse (`cyan` add / `amber` duplicate).
- [x] **UX Micro-Interactions & Tray Status Polish:**
  - Lightweight hover state (`hovered_target: HitTarget` via `WM_MOUSEMOVE` + `TrackMouseEvent(TME_LEAVE)`, repaint only on target change).
  - Inline `"Clipboard empty"` transient status (`~1.2s`) when clicking `Paste` on an empty clipboard.
  - Subtle `Copy only` visual cue when `TempDrop` or mixed items lock `SHDoDragDrop` to `DROPEFFECT_COPY`.
  - Dynamic tray tooltip status (include staged item count while hidden / `Shake` off indicator) and **Reset Shelf Position** tray menu action.

## Track 2 — `v1.2` Single-Shelf Daily Productivity
High-value single-shelf workflow enhancements preserving `< 30 MB` Total Working Set and `WS_EX_NOACTIVATE`:

- [x] **Partial Multi-Select Drag-Out:** Support `Ctrl` / `Shift` + click item selection in the list body so drag-out can deliver only selected items instead of always sending the entire shelf.
- [x] **Edge Docking:** Allow collapsing the shelf into a thin screen-edge tab and expanding on hover/click without hiding staged contents or stealing focus.
- [x] **NTFS File-ID Path Healing (`Keep-Open`):** Track 128-bit `FileIdInfo` / `OpenFileById` so local files `Shift`-moved on the same NTFS volume update their staged path instead of being pruned.
- [x] **Lightweight Image Thumbnails:** Optional cached thumbnail previews for local and `TempDrop` image rows within strict `< 30 MB` RAM limits.
- [x] **CPU DirectWrite Text Fallback:** Optional `IDWriteBitmapRenderTarget` fallback (zero `D3D11`/`D2D1` GPU context) for full Unicode/CJK/Emoji filenames missing from `segoeui.ttf`.
- [x] **Obsidian Minimalist Visual Refresh (Dropover Polish):** Solid opaque Obsidian/Charcoal surface (`#242427` -> `#1B1B1E`, `alpha = 255`), calm single-blue accent (`#3B82F6` / `#60A5FA`), pure-CPU soft outer drop shadow (`ShadowInsets` + `WM_NCHITTEST` `HTTRANSPARENT` margins + asymmetric `DockedTab` corners), floating borderless icons & rounded thumbnails, ghost header/footer/row chrome, and dashed drop-zone empty state.

## Track 3 — `v2.0` Multi-Shelf Architecture
Multi-batch workspace expansion once single-shelf UX is battle-tested:

- [ ] **Multi-Shelf Window Manager (`max_shelves = 2–3`):** Refactor single-window ownership (`AppContext`, `SingleInstanceMutex` wake handling, worker routing) to share one `FontRenderer` and `IconCache` across concurrent shelves while allocating `CpuSurface` DIB buffers only when visible to stay `< 30 MB` RAM.
- [ ] **Multi-Shelf Summon & Position Persistence:** Define predictable `Win + \` / shake spawn semantics across multiple shelves and multi-shelf position saving while maintaining config compatibility.

---

## Completed Milestones (Archive)
- [x] **`v1.2.0` (2026-12-11):** Track 2 single-shelf productivity & Obsidian Minimalist UI release — partial multi-select drag-out (`Ctrl`/`Shift` + click), `DockedTab` screen-edge docking (`28×104`, `220 ms` hover/click/drag-over expand), NTFS 128-bit File-ID path healing under `Keep-Open`, bounded `32`-entry CPU WIC image thumbnails, lazy CPU DirectWrite Unicode/CJK/Emoji text fallback, and solid opaque Obsidian Minimalist UI with 10-layer CPU soft outer drop shadow — see [CHANGELOG.md](CHANGELOG.md#120---2026-12-11).
- [x] **`v1.0.0` (2026-12-10):** Inaugural full public release — pure-Rust Windows 10/11 floating shelf (`WS_EX_NOACTIVATE`, `< 30 MB` RAM), Dropover `CompactSquare`/`ExpandedList` Dark Navy-Slate Glass UI refresh, `CF_HDROP` + `TempDrop` non-file staging (`24h` TTL / `500 MB` LRU), `Paste` / `Win + Shift + \`, `"Text"`/`"File"` format-isolated `IDataObject`, `VK_LBUTTON`-gated `WH_MOUSE_LL` cursor shake, `Start with Windows`, dynamic tray tooltip, NSIS (`.exe`) & WiX (`.msi`) Windows installers, and GitHub Actions CI/Release workflows — see [CHANGELOG.md](CHANGELOG.md#100---2026-12-10).
