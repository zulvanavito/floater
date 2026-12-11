# Changelog

All notable changes to **Floater** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.2.0] - 2026-12-11

### Added
- **Partial Multi-Select Drag-Out (`Ctrl` / `Shift` + Click):** Added Explorer-style row selection (`ShelfModel::apply_row_click`, `remove_indices`, `active_drag_indices`, `HitTarget::RowSelect`, blue selection highlight + `"N of M selected"` counters in [src/render/mod.rs](src/render/mod.rs)) so users in `ExpandedList` can click, `Ctrl+click`, or `Shift+click` specific rows and drag only that subset (removing only dragged rows when `Keep-Open` is off while keeping empty selection in drag-all mode for full v1 compatibility).
- **Screen-Edge Docking Tab (`DockedTab`):** Dragging the shelf header within `16 px` of the left/right work-area edge (when `edge_docking` is enabled) or choosing **Dock to Edge / Undock Shelf** in the tray menu collapses the shelf into a `28×104` screen-edge tab without hiding staged contents or stealing focus, automatically expanding (`SWP_NOACTIVATE`) on click, `220 ms` hover, inbound file drag-over, or `Win + \`.
- **NTFS File-ID Path Healing (`Keep-Open`):** Captures 128-bit NTFS object IDs (`FILE_ID_INFO` via zero-access `GetFileInformationByHandleEx`) on fixed-drive local drops and resolves same-volume `Shift`-moves via `OpenFileById` + `GetFinalPathNameByHandleW` in both background `MetadataWorker` pruning and synchronous `flush_local_prune_if_needed`, skipping recycled paths (`\$Recycle.Bin\`).
- **Lightweight CPU WIC Image Thumbnails:** Decodes local and `TempDrop` images asynchronously via pure-CPU Windows Imaging Component (`IWICImagingFactory`, bounded `20 MB` / `8192 px` guard, `48×48` premultiplied RGBA sprites) into a `32`-entry (`~294 KB` max) `IconCache` thumbnail LRU cleared on shelf hide.
- **CPU DirectWrite Text Fallback:** Added a lazy pure-CPU DirectWrite GDI bitmap render target fallback (`IDWriteGdiInterop::CreateBitmapRenderTarget`, zero D3D11/DXGI/D2D1 GPU context) inside [src/render/text.rs](src/render/text.rs) for CJK/Unicode/Emoji characters absent from `segoeui.ttf`, freed when hiding.
- **Track 2 Configuration Flags (`SettingsV1`):** Added backward-compatible `#[serde(default = "default_true")]` booleans `edge_docking`, `thumbnails_enabled`, and `directwrite_fallback` in [src/core/settings.rs](src/core/settings.rs), plus unit & integration tests across `tests/core_behavior.rs`, `src/platform/metadata.rs`, and `src/render/text.rs`.

### Changed
- **Dropover-Inspired Obsidian Minimalist UI Redesign (`src/core/layout.rs`, `src/platform/window.rs`, `src/render/mod.rs`, `src/render/icons.rs`):**
  - Replaced the dark navy-slate palette and cyan–royal gradients with a solid opaque Obsidian/Charcoal Dark surface (`#242427` -> `#1B1B1E`, `alpha = 255`), `1 px` neutral inner highlight (`rgba(255,255,255,0.086)`), and a single calm blue accent (`#3B82F6` / `#60A5FA`).
  - Added pure-CPU multi-layer soft outer drop shadow (`ShadowInsets` `14/10/14/20` logical px for cards; flush `0 px` edge inset with asymmetric corners for `DockedTab`), clearing the card interior (`BlendMode::Clear`) to prevent double-darkening and returning `HTTRANSPARENT` in `WM_NCHITTEST` across shadow margins.
  - Removed boxed icon tile frames (`draw_icon_tile`) and idle button borders in favor of floating icons with soft rotated drop shadows, rounded (`r = 8 px`) image thumbnails, borderless ghost header/row/footer controls, and a minimalist dashed drop-zone empty state (`"Drop files here"` / `"Release to drop"`).
- Restructured [README.md](README.md) following the `paperclipai/paperclip` layout: centered hero header with badges and quick links, 3-step summary table, `"Works with"` grid, `"Floater is right for you if"` checklist, Four Pillars table, 3-column HTML Features grid, Problems Solved & Why Floater is Special tables, ASCII architecture diagram + `"The Systems"` breakdown, `"What Floater is not"` section, Quickstart/Tray/Configuration guide, FAQ, Development commands, and Roadmap preview.

## [1.0.0] - 2026-12-10

### Added
- **Native Windows 10/11 Core & Rendering Engine:** Built a pure-Rust, 100% offline floating drag-and-drop shelf (`windows 0.58.0`, `tiny-skia`, `fontdue`, `CreateDIBSection` + `UpdateLayeredWindow`, `WS_EX_NOACTIVATE`) with `PerMonitorV2` mixed-DPI scaling, `Local\FloaterSingleInstance` wake-on-relaunch (`FloaterWakeExisting`), and atomic read-modify-merge `settings.json` persistence (`schema_version: 1`).
- **Dual-Mode Dropover Square UI & Navy-Slate Glass Theme:**
  - `CompactSquare` (`220×220`, `r = 24 px` default) and `ExpandedList` (`300×308`, `r = 22 px`, `MAX_VISIBLE_ROWS = 5`, auto-collapse when empty) in [src/core/layout.rs](src/core/layout.rs) and [src/core/state.rs](src/core/state.rs).
  - Frameless rounded Dark Navy-Slate glass card (`#111827` -> `#1A2234`) with 2-layer glass rim, Cyan–Royal Blue (`#38BDF8` -> `#2563EB`) drop-hover glow, circular top chrome buttons (`×`, `Pin`, `≡`), empty vector cloud silhouette (`"Drop or Paste"` / `~1.2s` `"Clipboard empty"`), stacked angled multi-item icons (`56×56` single / rotated stack), indeterminate `"Preparing..."` progress bar + `Cancel` button, `"Copy only"` cue, hovered-target visual feedback (`WM_MOUSEMOVE` + `TrackMouseEvent(TME_LEAVE)`), and `450 ms` rounded border pulse (`Added` cyan / `Duplicate` amber).
- **Local & Non-File Staging (`TempDrop`) + Clipboard Intake:**
  - Reference-only `CF_HDROP` local/UNC staging (up to `5,000` items, case-insensitive deduplication, non-hydrating metadata checks, background `MetadataWorker`).
  - `%LOCALAPPDATA%\Floater\TempDrop\` staging for `"PNG"`, `CF_DIBV5`/`CF_DIB` (`<= 24 MB` raw buffer, `4096×4096` max axis, streaming row-by-row PNG encoding via `png` crate on `TempDropWorker`), offline `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` (`<= 50 MB/item`, `<= 100 MB/drop`, path-traversal & collision sanitization), `CFSTR_INETURLW`, and `CF_UNICODETEXT`, with 64-bit FNV-1a content-hash deduplication and `tiny-skia` vector badges (`__text`, `__url`, `__pending`).
  - Header **`Paste`** button, tray **Add from Clipboard**, and global hotkey **`Win + Shift + \`** (`HOTKEY_ID_PASTE = 2`) with bounded `OpenClipboard` retries and RAII close guard, alongside **`Win + \`** (`HOTKEY_ID_TOGGLE = 1`) cursor summon.
  - `24h` TTL and `500 MB` LRU `TempDrop` janitor sweeps (startup + hourly `TIMER_TEMP_SWEEP`, pinning active shelf items and skipping locked files) plus tray **Clear Temp Cache**.
- **Format-Isolated Outbound `SHDoDragDrop`:** Copy-by-default (`Shift` to move for `LocalPath`-only batches) multi-folder delivery via custom `FloaterDataObject`, `FloaterDropSource`, and `240×44` drag ghost preview (`IDragSourceHelper`), plus a pre-drag **`"Text"` / `"File"`** toggle chip for single text/URL items (`CF_UNICODETEXT`/`CFSTR_INETURLW` only in `"Text"` mode; `TempDrop` `CF_HDROP` locked to `DROPEFFECT_COPY` whenever non-local items are present) and `Keep-Open` post-move local pruning.
- **Default-On Cursor Shake (`WH_MOUSE_LL`):** Dynamic `MouseHookThread` (`VK_LBUTTON`-gated, zero-alloc/zero-I/O/zero-COM callback, `>= 3` DPI-scaled directional reversals within `450 ms`, `1500 ms` cooldown), main-thread fullscreen suppression (`SHQueryUserNotificationState`), `excluded_apps`, tray **Shake to Show** toggle, and `SettingsV1` (`shake_enabled`, `excluded_apps`, `paste_hotkey`).
- **System Tray Polish & Windows Autostart:** `TaskbarCreated` recovery, **`Start with Windows`** (`src/platform/autostart.rs` via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Floater`), dynamic tray tooltip showing active shortcuts, hidden item count, and `Shake: Off` (`HotkeyConfig::display_label`, `TrayController::update_tooltip`), **`Reset Shelf Position`**, **`Open TempDrop Folder`**, and rolling diagnostics logs (`%LOCALAPPDATA%\Floater\logs\floater.log`).
- **Native Windows Installers (NSIS + WiX MSI):** Added commercial-safe NSIS 3 ([installer/floater.nsi](installer/floater.nsi)) and WiX Toolset v3.14 ([installer/floater.wxs](installer/floater.wxs)) definitions plus [scripts/build-installer.ps1](scripts/build-installer.ps1) supporting per-user `%LOCALAPPDATA%\Programs\Floater` installation, Start Menu shortcuts, optional NSIS Desktop & `Start with Windows` components, and graceful `FloaterShelfWindow` shutdown on upgrade/uninstall.
- **CI, Release Packaging & Docs:** GitHub Actions CI ([.github/workflows/ci.yml](.github/workflows/ci.yml)), tagged Windows x64 release workflow ([.github/workflows/release.yml](.github/workflows/release.yml) producing `-setup.exe`, `.msi`, portable `.exe`/`.zip`, and `SHA256SUMS.txt`), centered header logo & install docs in [README.md](README.md), [AGENTS.md](AGENTS.md), [BACKLOG.md](BACKLOG.md), `.gitignore` (`/dist/`), and architecture/review docs in `docs/`.

### Changed
- Aligned package and Win32 manifest version metadata (`Cargo.toml`, `Cargo.lock`, `assets/floater.manifest`) to `1.0.0` / `1.0.0.0`.
- Consolidated pre-release notes into the inaugural `1.0.0` release header and verified all `9` binary unit tests and `18` `core_behavior` integration tests (`27` tests total).

### Fixed
- Resolved `RefCell` re-entrancy panic during Shell icon extraction on image files (`AppContext` borrow separation + dynamic `GetDIBits` `48×48` sprite scaling).
- Reduced working-set memory footprint (`< 30 MB` Total Working Set) via lazy `segoeui.ttf` font loading, surface/glyph buffer release on hide, and `SetProcessWorkingSetSize` trimming.
