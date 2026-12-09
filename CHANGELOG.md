# Changelog

All notable changes to **Floater** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **UI/UX Refresh — Dropover Pure Square & Icon-Aligned Polish (Option A):**
  - **Dual-Mode Pure-Rust Layout (`src/core/layout.rs`, `src/core/state.rs`, `src/core/model.rs`):** Added `ShelfViewMode` (`CompactSquare` `220×220`, `r = 24 px` default; `ExpandedList` `300×308`, `r = 22 px` with `5` visible rows and auto-collapse to `CompactSquare` when empty), `LayoutQuery`, `FooterButton`, `HitTarget::ToggleExpandBtn`, `HitTarget::CancelPendingBtn`, `ShelfModel::remove_pending_images`, `ShelfModel::is_copy_only_batch`, and `format_batch_summary`, fully scaled across `96–192+` DPI.
  - **Dark Navy-Slate Glass + Cyan–Royal Blue Renderer (`src/render/mod.rs`, `src/render/icons.rs`):** Implemented diagonal translucent Dark Navy-Slate card gradient (`#111827` -> `#1A2234`), 2-layer glass rim (`1 px` dark outer + `1 px` inner ice-blue highlight), Cyan–Royal Blue (`#38BDF8` -> `#2563EB`) drop-hover glow, active pin, `"File"` mode chip, and indeterminate `"Preparing..."` progress bar; added `tiny-skia` vector cloud silhouette (`"Drop or Paste"` / `~1.2s` `"Clipboard empty"`), single `56×56` and rotated multi-item stacked icons (`IconCache::draw_icon_rotated`), and `"Copy only"` cue.
  - **Micro-Interactions & Tray Status Polish (`src/platform/window.rs`, `src/platform/tray.rs`):** Added `hovered_target` hover tracking via `WM_MOUSEMOVE` + `TrackMouseEvent(TME_LEAVE)` (repainting only on target change), `450 ms` rounded border pulse (`PulseKind::Added` cyan / `PulseKind::Duplicate` amber), `Cancel` pending-image cancellation, dynamic tray tooltip displaying hidden staged item count and `Shake: Off` (`format_tray_tooltip`), and **Reset Shelf Position** (`CMD_RESET_POSITION`, `DeferredCmd::ResetPosition`, `LayoutEngine::center_in_work_area`).
- **Start with Windows (`src/platform/autostart.rs`):** Added Win32 registry autostart toggle (`CMD_START_WITH_WINDOWS`, `"Start with Windows"` checkable tray menu item) reading/writing `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Floater` cleanly using `Win32_System_Registry` (`format_autostart_command`, `is_autostart_enabled`, `set_autostart_enabled`).
- **Dynamic Tray Tooltip & TempDrop Shortcut:** Added `HotkeyConfig::display_label()` in [src/core/settings.rs](src/core/settings.rs), dynamic tooltip updates (`TrayController::update_tooltip` on startup and `Reload Settings`), and tray **Open TempDrop Folder** (`CMD_OPEN_TEMP_FOLDER`).
- **GitHub Actions CI & Release Workflows:** Added `.github/workflows/ci.yml` (`fmt`, `clippy`, `test`, `build --release`) and `.github/workflows/release.yml` (tagged `v*` automated Windows x64 `.exe`, `.zip`, and `SHA256SUMS.txt` GitHub Releases).
- Created `CHANGELOG.md`, `BACKLOG.md`, and `AGENTS.md` workspace consistency rules requiring every change or fix to keep `CHANGELOG.md` and `BACKLOG.md` updated.

### Changed
- Updated `MAX_VISIBLE_ROWS` from `6` to `5` for the `300×308` `ExpandedList` view, restyled synthetic icon badges (`__text`, `__url`, `__pending`) and `SHDRAGIMAGE` drag preview to match the Dark Navy-Slate + Cyan–Royal Blue palette, and expanded [tests/core_behavior.rs](tests/core_behavior.rs) and [README.md](README.md).

## [1.1.0] - 2026-12-10

### Added
- **Non-File Staging (`TempDrop`):** Added `%LOCALAPPDATA%\Floater\TempDrop\` support for `"PNG"`, `CF_DIBV5`/`CF_DIB` (`<= 24 MB` raw pixel buffer, `4096×4096` per-axis guard, row-by-row straight-alpha PNG streaming via `png` crate on `TempDropWorker` with `"Preparing..."` row state), offline `CFSTR_FILEDESCRIPTORW` + `CFSTR_FILECONTENTS` streams (`<= 50 MB/item`, `<= 100 MB/drop`, filename traversal & collision sanitization), `CFSTR_INETURLW`, and `CF_UNICODETEXT`.
- **Clipboard Intake:** Added header **`Paste`** button, tray **Add from Clipboard**, and global hotkey **`Win + Shift + \`** (`HOTKEY_ID_PASTE = 2`) with bounded `OpenClipboard` retries and an RAII close guard.
- **Deduplication & Synthetic Icons:** Added 64-bit FNV-1a content-hash deduplication (`500 ms` highlight) and `tiny-skia` vector badges (`__text`, `__url`, `__pending`) in `IconCache` without querying `SHGetFileInfoW`.
- **Format-Isolated Outbound `IDataObject`:** Added pre-drag **`"Text"` / `"File"`** row toggle chip for single text/URL items (`CF_UNICODETEXT` / `CFSTR_INETURLW` only in `"Text"` mode without `CF_HDROP`; `TempDrop` `.txt`/`.url` `CF_HDROP` in `"File"` mode or batches), locking `SHDoDragDrop` to `DROPEFFECT_COPY` whenever any non-local item is present.
- **`TempDrop` Janitor:** Added startup and hourly (`TIMER_TEMP_SWEEP`) `24h` TTL and `500 MB` LRU sweeps respecting active pinned shelf items and skipping locked files, plus tray **Clear Temp Cache**.
- **Default-On Cursor Shake (`WH_MOUSE_LL`):** Added dynamic `MouseHookThread` (`VK_LBUTTON`-gated, zero-alloc/zero-I/O/zero-COM callback, `>= 3` DPI-scaled directional reversals within `450 ms`, `1500 ms` cooldown), main-thread fullscreen suppression (`SHQueryUserNotificationState`), `excluded_apps` support, tray **Shake to Show** toggle, and backward-compatible `SettingsV1` fields (`shake_enabled`, `excluded_apps`, `paste_hotkey`).

### Changed
- Updated header layout geometry, card empty prompt (`"Drop files or Paste"`), tray context menu actions, and [README.md](README.md) documentation for v1.1.
- Archived v1.1 design and review artifacts in [docs/designs/floater-v1.1.md](docs/designs/floater-v1.1.md) and `docs/reviews/v1.1/`.

## [1.0.0] - 2026-12-09

### Added
- Initial native Windows 10/11 pure-Rust floating drag-and-drop shelf (`windows 0.58.0`, `tiny-skia`, `fontdue`, `CreateDIBSection` + `UpdateLayeredWindow`, `WS_EX_NOACTIVATE`).
- Global summon hotkey (`Win + \`), system tray controls with `TaskbarCreated` recovery, and named mutex (`Local\FloaterSingleInstance`) wake-on-relaunch (`FloaterWakeExisting`).
- Reference-only `CF_HDROP` staging (up to `5,000` items, case-insensitive deduplication, non-hydrating metadata checks, and background UNC `MetadataWorker`).
- Copy-by-default (`Shift` to move) multi-folder `SHDoDragDrop` via custom `FloaterDataObject`, `FloaterDropSource`, and `240×44` drag ghost preview (`IDragSourceHelper`).
- `Keep-Open` pin mode with delayed post-move local pruning, virtualized `> 6`-row scroll (`WM_MOUSEWHEEL`), `PerMonitorV2` mixed-DPI scaling, and atomic read-modify-merge `settings.json` persistence.

### Fixed
- Resolved `RefCell` re-entrancy panic during Shell icon extraction on image files (`AppContext` borrow separation + dynamic `GetDIBits` `48×48` sprite scaling).
- Reduced working-set memory footprint via lazy `segoeui.ttf` font loading, buffer release on hide, and `SetProcessWorkingSetSize` trimming.
