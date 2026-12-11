<p align="center">
  <img src="assets/floater.png" alt="Floater — Native Windows Floating Drag-and-Drop Shelf" width="128" />
</p>

<h1 align="center">Floater</h1>

<p align="center">
  <strong>A lightweight, 100% offline, native Windows 10/11 floating drag-and-drop shelf built in pure Rust.</strong>
</p>

<p align="center">
  <a href="#quickstart"><strong>Quickstart</strong></a> &middot;
  <a href="#features"><strong>Features</strong></a> &middot;
  <a href="#configuration-settingsjson"><strong>Configuration</strong></a> &middot;
  <a href="#whats-under-the-hood"><strong>Architecture</strong></a> &middot;
  <a href="#roadmap"><strong>Roadmap</strong></a> &middot;
  <a href="https://github.com/zulvanavito/floater/releases"><strong>Releases</strong></a> &middot;
  <a href="https://github.com/zulvanavito/floater"><strong>GitHub</strong></a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4?style=flat" height="20" alt="Platform: Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/rust-edition%202021-DEA584?style=flat&logo=rust" height="20" alt="Rust Edition 2021" />
  <img src="https://img.shields.io/badge/network-100%25%20offline-10B981?style=flat" height="20" alt="100% Offline" />
  <img src="https://img.shields.io/badge/memory-%3C%2030%20MB%20working%20set-38BDF8?style=flat" height="20" alt="Memory: < 30 MB Working Set" />
  <a href="https://github.com/zulvanavito/floater/releases"><img src="https://img.shields.io/github/v/release/zulvanavito/floater?style=flat" height="20" alt="Latest Release" /></a>
  <a href="https://github.com/zulvanavito/floater/stargazers"><img src="https://img.shields.io/github/stars/zulvanavito/floater?style=flat" height="20" alt="GitHub Stars" /></a>
</p>

<br/>

**Gather files, folders, browser images, URLs, and text snippets in one non-focus-stealing shelf—then drag or paste the batch cleanly wherever you need it.**

Floater gives you an always-on-top Dropover-style square shelf (`220×220`) without side-by-side Explorer clutter or temporary Desktop folders. Built directly on Win32/COM/OLE and pure-CPU rendering (`tiny-skia` + `fontdue`), it runs with zero Electron, zero WebView2, zero GPU context, and zero network access.

**Stage across windows, without losing focus.**

|        | Step              | How it works                                                                                   |
| ------ | ----------------- | ---------------------------------------------------------------------------------------------- |
| **01** | **Summon**        | Shake the cursor while dragging (`VK_LBUTTON` held) or press `Win + \` — your active window stays focused. |
| **02** | **Stage**         | Drop local files/folders, browser images, links, or text—or press `Win + Shift + \` to paste from clipboard. |
| **03** | **Deliver**       | Drag the stacked batch out to Explorer, browsers, or chat apps, or toggle single text/URLs between `Text` and `File`. |

<br/>

<div align="center">
<table>
  <tr>
    <td align="center" rowspan="2"><strong>Works<br/>with</strong></td>
    <td align="center" valign="top">📁<br/><sub>Explorer<br/>(<code>CF_HDROP</code>)</sub></td>
    <td align="center" valign="top">🖼️<br/><sub>Images<br/>(<code>PNG</code> / <code>DIB</code>)</sub></td>
    <td align="center" valign="top">🔗<br/><sub>Web Links<br/>(<code>INETURLW</code>)</sub></td>
    <td align="center" valign="top">📝<br/><sub>Plain Text<br/>(<code>UNICODETEXT</code>)</sub></td>
    <td align="center" valign="top">📦<br/><sub>Virtual Streams<br/>(<code>FILEDESCRIPTORW</code>)</sub></td>
  </tr>
  <tr>
    <td align="center" valign="top">🖱️<br/><sub>Cursor Shake<br/>(<code>WH_MOUSE_LL</code>)</sub></td>
    <td align="center" valign="top">⌨️<br/><sub>Global Hotkeys<br/>(<code>Win + \</code>)</sub></td>
    <td align="center" valign="top">📋<br/><sub>Clipboard<br/>(<code>Win + Shift + \</code>)</sub></td>
    <td align="center" valign="top">🖥️<br/><sub>Mixed-DPI<br/>(<code>PerMonitorV2</code>)</sub></td>
    <td align="center" valign="top">📌<br/><sub>Keep-Open<br/>Pin Mode</sub></td>
  </tr>
</table>

<em>If Windows can drag it or copy it, Floater can hold it.</em>

</div>

<br/>

## Floater is right for you if

- ✅ You constantly **move files across multiple Explorer windows, browsers, or apps** and hate tiling windows side-by-side
- ✅ You want to **gather a batch of items from different folders** before dropping them into an upload dialog or chat
- ✅ You copy **screenshots, URLs, or text snippets** and want a temporary visual holding zone
- ✅ You refuse to run **150–300 MB Electron/WebView2 utilities** just to hold a few files
- ✅ You need **100% offline execution** with zero telemetry, zero accounts, and zero background HTTP requests
- ✅ You work across **mixed-DPI multi-monitor setups** and want crisp rendering without focus stealing

<br/>

## The four pillars

Four things have to work for a floating shelf to feel invisible until you need it: focus safety, local staging, clean delivery, and minimal footprint. Floater is built around those four pillars.

| Pillar | Built for | What it covers |
| --- | --- | --- |
| **Non-Focus-Stealing Shelf** — Summon, drop, and drag out without interrupting your active app. | Seamless drags | `WS_EX_NOACTIVATE` + `MA_NOACTIVATE` · `WH_MOUSE_LL` cursor shake (`VK_LBUTTON`-gated) · `Win + \` global toggle · `PerMonitorV2` mixed-DPI scaling |
| **Offline Ephemeral Staging** — Local references stay untouched; non-file drops stage cleanly on disk. | Mixed payloads | Reference-only `CF_HDROP` (local & UNC, up to `5,000` items) · `%LOCALAPPDATA%\Floater\TempDrop\` for images/text/URLs/streams · `24h` TTL & `500 MB` LRU janitor |
| **Format-Isolated Delivery** — Targets receive the exact clipboard/drop format they expect. | Chat, browser & Explorer | Single text/URL defaults to `"Text"` (`CF_UNICODETEXT` / `CFSTR_INETURLW`) · Pre-drag `"Text"` / `"File"` toggle · `DROPEFFECT_COPY` lock when non-local items are present |
| **Pure-Rust, Pure-CPU Engine** — Native Win32 performance with zero browser-runtime bloat. | Low overhead | `tiny-skia` + `fontdue` + `png` -> `CreateDIBSection` + `UpdateLayeredWindow` · Releases surface & glyph buffers on hide · `< 30 MB` Total Working Set ceiling |

<br/>

## Features

<table>
<tr>
<td align="center" width="33%">
<h3>🖱️ Cursor Shake Summon</h3>
Shake while holding left-click (<code>>= 3</code> DPI-scaled reversals in <code>450 ms</code>) to summon the shelf near the cursor. Zero allocations inside <code>WH_MOUSE_LL</code>.
</td>
<td align="center" width="33%">
<h3>⌨️ Instant Global Hotkeys</h3>
Press <code>Win + \</code> to show/hide near the cursor, or <code>Win + Shift + \</code> to paste directly from the clipboard and reveal the shelf.
</td>
<td align="center" width="33%">
<h3>📋 Clipboard & Drop Intake</h3>
Accepts <code>CF_HDROP</code>, <code>PNG</code> (<code><= 50 MB</code>), <code>CF_DIBV5</code>/<code>CF_DIB</code> bitmaps (streamed row-by-row on a worker), <code>FILEDESCRIPTORW</code> streams, URLs, and Unicode text.
</td>
</tr>
<tr>
<td align="center">
<h3>🔀 Text / File Toggle</h3>
Single text or URL items advertise inline <code>CF_UNICODETEXT</code> / <code>CFSTR_INETURLW</code> by default so chats paste inline—or flip to <code>File</code> for <code>.txt</code>/<code>.url</code> drops.
</td>
<td align="center">
<h3>🧹 TempDrop Janitor</h3>
Non-file drops materialize in <code>%LOCALAPPDATA%\Floater\TempDrop\</code> with automatic <code>24h</code> TTL and <code>500 MB</code> LRU sweeps (startup & hourly), plus manual <strong>Clear Temp Cache</strong>.
</td>
<td align="center">
<h3>🪟 Square & List Modes</h3>
Starts as an Obsidian Minimalist <code>220×220</code> Pure Square (<code>r = 24 px</code>) with soft drop shadow and floating icons; expand to a <code>300×308</code> scrollable 5-row list (up to <code>5,000</code> items).
</td>
</tr>
<tr>
<td align="center">
<h3>📌 Keep-Open & Auto-Prune</h3>
Pin the shelf with <strong>Keep-Open</strong> to build multi-step batches. Local items <code>Shift</code>-moved out are pruned automatically while <code>TempDrop</code> batches lock to <code>Copy only</code>.
</td>
<td align="center">
<h3>🖥️ Mixed-DPI & Tray Polish</h3>
<code>PerMonitorV2</code> scaling, <code>TaskbarCreated</code> tray recovery, dynamic tooltip showing active hotkeys/hidden count/<code>Shake: Off</code>, and <strong>Reset Shelf Position</strong>.
</td>
<td align="center">
<h3>🚀 Native Windows Setup</h3>
Per-user NSIS (<code>-setup.exe</code>) and WiX MSI (<code>.msi</code>) installers with no UAC prompts, plus tray <strong>Start with Windows</strong> autostart (<code>HKCU\...\Run\Floater</code>).
</td>
</tr>
</table>

<br/>

## Problems Floater solves

| Without Floater | With Floater |
| --- | --- |
| ❌ You open 3–4 Explorer windows side-by-side or dump temporary files onto the Desktop just to collect items from different folders. | ✅ Drop items from anywhere into one compact `220×220` floating shelf, then drag the whole batch out together. |
| ❌ Clicking another window mid-drag steals focus and collapses your selection or closes an upload popup. | ✅ `WS_EX_NOACTIVATE` + `WH_MOUSE_LL` cursor shake lets you summon and drop without ever stealing window focus. |
| ❌ Pasting a text snippet or link into a drop target creates an unwanted `.txt` file—or you actually *want* a `.txt`/`.url` file and have to create it manually. | ✅ Single text/URL rows default to inline `Text` mode and offer a one-click `Text` / `File` pill before you drag out. |
| ❌ Lightweight-looking utilities ship an entire Chromium/WebView2 runtime, eating 150–300 MB of RAM in the background. | ✅ Pure Rust + CPU-only `tiny-skia` rendering trims buffers on hide and stays under `30 MB` Total Working Set. |
| ❌ Orphaned temporary screenshots and dropped blobs pile up silently on disk forever. | ✅ `TempDrop` sweeps expired (`> 24h`) and excess (`> 500 MB`) files automatically while pinning active shelf items. |

<br/>

## Why Floater is special

Floater handles the subtle Win32, COM, and OLE edge cases cleanly.

| | |
| --- | --- |
| **Zero-alloc `WH_MOUSE_LL` hook.** | Hook callback performs zero heap allocations, I/O, or COM calls; fullscreen/game suppression (`SHQueryUserNotificationState`) and `excluded_apps` run on the main thread, and `MouseHookThread` tears down completely when toggled off. |
| **Reference-only local paths.** | Local and UNC `CF_HDROP` files are never copied into temp storage; background `MetadataWorker` inspects them non-hydratingly without triggering cloud-file downloads. |
| **Streaming PNG bitmap worker.** | Clipboard/drag `CF_DIBV5` / `CF_DIB` bitmaps (`<= 24 MB`, `4096×4096` max) encode row-by-row on `TempDropWorker` while the UI shows an animated `"Preparing..."` pill with `Cancel`. |
| **Path & content deduplication.** | Deduplicates local paths case-insensitively and non-file payloads via 64-bit FNV-1a content hashes, flashing a `450 ms` cyan (`Added`) or amber (`Duplicate`) border pulse. |
| **`Copy only` safety guard.** | Outbound `SHDoDragDrop` locks to `DROPEFFECT_COPY` whenever non-local items are present (`Shift` for `Move` applies strictly to `LocalPath`-only batches). |
| **Buffer release on hide.** | When hidden, `Renderer::release_buffers()` frees the `tiny-skia::Pixmap`, `CpuSurface` DIB bitmap, and glyph cache and calls `SetProcessWorkingSetSize`. |

<br/>

## What's Under the Hood

Floater is a layered native Windows application with strict separation between pure-Rust logic, CPU rendering, and Win32/OLE platform glue:

```
┌─────────────────────────────────────────────────────────────────────────┐
│                            FLOATER (floater.exe)                        │
│                                                                         │
│  ┌───────────────────────┐  ┌───────────────────────┐                   │
│  │    src/core/          │  │    src/render/        │                   │
│  │  Pure Rust (0 Win32)  │  │  Pure-CPU Rendering   │                   │
│  │                       │  │                       │                   │
│  │  • model.rs           │  │  • mod.rs (glass UI)  │                   │
│  │  • layout.rs          │  │  • icons.rs (48×48)   │                   │
│  │  • settings.rs        │  │  • text.rs (fontdue)  │                   │
│  │  • state.rs           │  │  • surface.rs (DIB)   │                   │
│  └───────────┬───────────┘  └───────────┬───────────┘                   │
│              │                          │                               │
│              ▼                          ▼                               │
│  ┌───────────────────────────────────────────────────────────────────┐  │
│  │                         src/platform/                             │  │
│  │  window • mouse_hook • hotkey • tray • ole_drop • ole_drag        │  │
│  │  temp_drop • metadata • autostart • lifecycle                     │  │
│  └──────────────────────────────────┬────────────────────────────────┘  │
└─────────────────────────────────────┼───────────────────────────────────┘
                                      ▼
       ┌──────────────────┬───────────────────────┬──────────────────┐
       │ UpdateLayeredWin │ SHDoDragDrop / IDrop  │ WH_MOUSE_LL /    │
       │ WS_EX_NOACTIVATE │ Target / Clipboard    │ RegisterHotKey   │
       └──────────────────┴───────────────────────┴──────────────────┘
```

### The Systems

<table>
<tr>
<td width="50%">

**Core Domain (`src/core/`)** — 100% pure Rust with zero `windows` crate imports so unit and integration tests execute fast without a live HWND. Covers `ShelfItemKind`, `TextDragMode`, FNV-1a dedup keys (`model.rs`), `CompactSquare` / `ExpandedList` DPI geometry and `HitTarget` queries (`layout.rs`), `SettingsV1` (`settings.rs`), and `OutgoingDragGuard` / `PulseKind` / `format_tray_tooltip` (`state.rs`).

</td>
<td width="50%">

**Pure-CPU Renderer (`src/render/`)** — Renders the Obsidian Minimalist card (`#242427` -> `#1B1B1E`) with calm blue (`#3B82F6` / `#60A5FA`) drop-hover glow, soft outer drop shadow, dashed drop-zone empty state, `48×48` Shell icon/thumbnail LRU + rotated floating draw, `fontdue` + CPU DirectWrite fallback text, `"Preparing..."` progress pill, and `240×44` `SHDRAGIMAGE` via `tiny-skia` into `CreateDIBSection` + `UpdateLayeredWindow`.

</td>
</tr>
<tr>
<td>

**Win32 Window & Input (`window.rs`, `mouse_hook.rs`, `hotkey.rs`)** — `WS_POPUP` layered topmost tool window (`WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`), `Local\FloaterSingleInstance` wake-on-relaunch, `PerMonitorV2` DPI scaling, `RegisterHotKey` (`Win + \`, `Win + Shift + \`), and dynamic `WH_MOUSE_LL` cursor shake thread with fullscreen and `excluded_apps` suppression.

</td>
<td>

**OLE Drop, Drag & `TempDrop` (`ole_drop.rs`, `ole_drag.rs`, `temp_drop.rs`)** — Inbound `IDropTarget` + clipboard extraction (`CF_HDROP`, `PNG`, `CF_DIBV5`/`CF_DIB`, `CFSTR_FILEDESCRIPTORW`, `CFSTR_INETURLW`, `CF_UNICODETEXT`), streaming background PNG encoding, `24h` TTL / `500 MB` LRU janitor, and split `IDataObject` / `IDropSource` outbound `SHDoDragDrop`.

</td>
</tr>
<tr>
<td>

**System Tray & Autostart (`tray.rs`, `autostart.rs`)** — `Shell_NotifyIconW` tray icon with `TaskbarCreated` recovery, dynamic shortcut/status tooltip, **Start with Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Floater`), **Reset Shelf Position**, **Open TempDrop Folder**, and **Open Log Folder**.

</td>
<td>

**Lifecycle & Diagnostics (`lifecycle.rs`, `metadata.rs`)** — Atomic read-modify-merge `settings.json` persistence (`%LOCALAPPDATA%\Floater\settings.json`), non-hydrating background `MetadataWorker`, graceful shutdown, and capped rolling logs (`2 × 512 KB` at `%LOCALAPPDATA%\Floater\logs\floater.log`).

</td>
</tr>
</table>

<br/>

## What Floater is not

| | |
| --- | --- |
| **Not a clipboard history manager.** | Floater stages items intentionally for active drag-and-drop or batch delivery; it does not log every `Ctrl + C` in the background. |
| **Not a cloud sync or upload service.** | 100% offline. Nothing ever leaves your machine over the network. |
| **Not an Electron or WebView2 app.** | No bundled browser engine, no Node.js runtime, and no GPU driver context overhead. |
| **Not a permanent file organizer.** | Local files stay reference-only; non-file drops in `TempDrop` are ephemeral (`24h` TTL / `500 MB` LRU). |

<br/>

## Quickstart

100% offline. No account required. Choose an installer or portable build from [GitHub Releases](https://github.com/zulvanavito/floater/releases), or build from source.

### Download & Install (Windows 10/11 x64)

- **NSIS Installer (Recommended for personal use):** `floater-vX.Y.Z-windows-x64-setup.exe`
  - Installs per-user into `%LOCALAPPDATA%\Programs\Floater` without Admin/UAC prompts (avoiding UIPI elevation issues), creates a Start Menu shortcut, offers optional Desktop shortcut and **Start with Windows** components, cleanly closes any running instance on upgrade/uninstall, and preserves `%LOCALAPPDATA%\Floater\settings.json`.
- **MSI Installer (Windows Installer):** `floater-vX.Y.Z-windows-x64.msi`
  - Standard per-user 64-bit Windows Installer package (`msiexec /i ...`) for scripted/IT deployment, cleanly closing running instances and cleaning up startup entries on full uninstall.
- **Portable:** `floater-vX.Y.Z-windows-x64.zip` or standalone `floater-vX.Y.Z-windows-x64.exe` (with `SHA256SUMS.txt` for integrity verification).

### Basic Workflow

1. **Launch `floater.exe`** — Floater runs quietly in the Windows system tray (the tooltip reflects active hotkeys, hidden staged item counts, and `Shake: Off` state).
2. **Summon While Dragging** — Drag files from Explorer or images/text/links from a browser and either **shake the cursor** (`VK_LBUTTON` held) or press **`Win + \`**.
3. **Stage from Clipboard** — Click the bottom **`Paste`** pill, press **`Win + Shift + \`**, or choose **Add from Clipboard** in the tray menu. If empty, the square briefly shows `"Clipboard empty"`; while bitmap PNG encoding runs in the background, it shows `"Preparing..."` with an animated progress pill and **`Cancel`**.
4. **Adjust Single Text/URL Mode (Optional)** — If the shelf holds 1 text snippet or URL, click the **`Text`** / **`File`** pill before dragging to switch between inline paste and file drop.
5. **Drag Out** — Click and drag inside the center **list/drop body** to deliver to Explorer, browsers, or chat apps (`Esc` or right-click cancels). In **Expanded List**, click (`Ctrl+click` / `Shift+click`) rows to select a subset and drag only those selected items (leaving unselected items staged when `Keep-Open` is off; click the sole selected row or empty list space to return to drag-all mode). Non-local or mixed batches display a subtle `Copy only` indicator.

### Shelf Views & Card Controls

- **Pure Square Mode (`220×220`, default):** Frameless Obsidian Minimalist card (`r = 24 px`) with soft outer drop shadow, top-left ghost `×` (Hide), top-right `Pin` (`Keep-Open`), conditional `≡` (Expand to list when `>= 1` item is staged), divider-free top drag region, center dashed drop-zone / floating stacked-icon drag-out zone, and contextual bottom pill buttons (`Paste`, `Cancel`, `Text`/`File` + `Clear`, or `Paste` + `Clear`).
- **Expanded List Mode (`300×308`, `r = 22 px`):** Shows up to `5` scrollable rows with `Ctrl`/`Shift` + click multi-selection, per-item `×` remove buttons, collapse-to-square toggle, `Paste`/`Cancel`, and `Clear` (auto-collapsing back to Pure Square when empty).

### System Tray Menu (Right-Click)

| Menu Item | Action |
| :--- | :--- |
| **Show Shelf** / **Hide Shelf** | Toggles shelf visibility using the last clamped screen position. |
| **Add from Clipboard** | Extracts clipboard payload onto the shelf (revealing it if hidden). |
| **Keep-Open** | Checks/unchecks `Keep-Open` mode and saves to `settings.json`. |
| **Shake to Show** | Dynamically enables/disables the `WH_MOUSE_LL` cursor shake hook and saves to `settings.json`. |
| **Start with Windows** | Registers/unregisters `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Floater` for automatic login launch. |
| **Clear Shelf** | Shown when items are staged; clears all entries from the shelf. |
| **Clear Temp Cache** | Removes active `TempDrop` / pending rows (preserving local files) and deletes unlocked cached files. |
| **Dock to Edge** / **Undock Shelf** | Snaps the shelf into a slim `28×104` screen-edge tab (auto-expanding on hover, click, or drag-over) or expands it back. |
| **Reset Shelf Position** | Clears saved coordinates and centers the shelf inside the active monitor's work area (`rcWork`). |
| **Open Settings** | Creates `%LOCALAPPDATA%\Floater\settings.json` if missing and opens it. |
| **Reload Settings** | Reloads hotkeys, `keep_open`, `shake_enabled`, `edge_docking`, `thumbnails_enabled`, `directwrite_fallback`, `excluded_apps`, and updates the tray shortcut tooltip live. |
| **Open TempDrop Folder** | Opens `%LOCALAPPDATA%\Floater\TempDrop\` in File Explorer. |
| **Open Log Folder** | Opens `%LOCALAPPDATA%\Floater\logs\` in File Explorer. |
| **Exit** | Saves preferences safely, stops background threads, revokes OLE drag-drop, and exits. |

<br/>

## Configuration (`settings.json`)

Preferences live at `%LOCALAPPDATA%\Floater\settings.json` (`schema_version: 1`, backward-compatible with v1 configs via serde defaults):

```json
{
  "schema_version": 1,
  "keep_open": false,
  "shake_enabled": true,
  "edge_docking": true,
  "thumbnails_enabled": true,
  "directwrite_fallback": true,
  "excluded_apps": [],
  "hotkey": {
    "modifiers": ["Win"],
    "vk": "VK_OEM_5"
  },
  "paste_hotkey": {
    "modifiers": ["Win", "Shift"],
    "vk": "VK_OEM_5"
  },
  "last_position": {
    "x": 100,
    "y": 100,
    "monitor_dpi": 96
  }
}
```

- **`edge_docking` / `thumbnails_enabled` / `directwrite_fallback`:** Optional boolean toggles (all default to `true`) controlling snap-to-edge tab docking, `32`-entry CPU WIC image thumbnails, and CPU-only DirectWrite fallback for non-Latin/CJK/Emoji glyphs.
- **`excluded_apps`:** List of process names (e.g. `["valorant.exe", "photoshop.exe"]`), normalized to lowercase `.exe` basenames, where cursor shake is suppressed when focused.
- **`hotkey` / `paste_hotkey`:** Case-insensitive modifiers (`"Win"`, `"Alt"`, `"Ctrl"`, `"Shift"`) + `vk` (`"A"`–`"Z"`, `"0"`–`"9"`, `"F1"`–`"F12"`, `"Space"`, `"Tab"`, `"Insert"`, `"Delete"`, `"Home"`, `"End"`, `"PageUp"`, `"PageDown"`, `"VK_OEM_1"`–`"VK_OEM_8"`). Non-function keys require at least one modifier.

<br/>

## FAQ

**Q: Does Floater steal focus from my active window when I summon or click it?**

**A:** No. Floater uses `WS_EX_NOACTIVATE`, returns `MA_NOACTIVATE` on `WM_MOUSEACTIVATE`, and reveals with `SWP_NOACTIVATE | SWP_SHOWWINDOW`, so Explorer, browsers, and editors keep focus mid-drag.

<br/>

**Q: Does Floater ever access the network or upload my files?**

**A:** Never. Floater is 100% offline with zero network code, zero telemetry, and zero HTTP image fetching. Local files stay reference-only, and non-file drops materialize locally in `%LOCALAPPDATA%\Floater\TempDrop\`.

<br/>

**Q: Why doesn't cursor shake or drag-and-drop work from an Administrator window?**

**A:** Windows User Interface Privilege Isolation (UIPI) blocks `WH_MOUSE_LL` drag events and OLE drag-and-drop from elevated (Administrator) processes into unelevated (`asInvoker`) apps. Use `Win + \` or tray controls when working with elevated windows.

<br/>

**Q: Where are settings, temporary drops, and logs stored?**

**A:** Everything lives under `%LOCALAPPDATA%\Floater\`: `settings.json` for preferences, `TempDrop\` for non-file drops (`24h` TTL / `500 MB` LRU), and `logs\floater.log` (`2 × 512 KB` rolling logs).

<br/>

## Development

### Prerequisites

- Windows 10 (`1809+`) or Windows 11 (`x86_64-pc-windows-msvc`)
- [Rust toolchain](https://rustup.rs/) (`edition = "2021"`)
- Visual Studio Build Tools (MSVC `link.exe`) + Windows 10/11 SDK (`rc.exe`)
- *(Optional, for packaging Windows installers)* [NSIS 3](https://nsis.sourceforge.io/) (`makensis.exe`) and [WiX Toolset v3.14](https://github.com/wixtoolset/wix3/releases/tag/wix3141rtm) (`candle.exe` / `light.exe`)

### Commands

```powershell
git clone https://github.com/zulvanavito/floater.git
cd floater

cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Output executable: `target\release\floater.exe` (`lto = true`, `codegen-units = 1`, `opt-level = "s"`, `strip = true`).

To build local Windows installers (`dist\floater-v<version>-windows-x64-setup.exe` and `dist\floater-v<version>-windows-x64.msi`):

```powershell
pwsh -File scripts/build-installer.ps1 -Target all   # or -Target nsis / -Target msi
```

Automated CI and tagged Windows x64 GitHub Releases (`-setup.exe`, `.msi`, `.exe`, `.zip`, and `SHA256SUMS.txt`) run via [.github/workflows/ci.yml](.github/workflows/ci.yml) and [.github/workflows/release.yml](.github/workflows/release.yml). Detailed design specifications live in [docs/designs/floater-v1.md](docs/designs/floater-v1.md) and [docs/designs/floater-v1.1.md](docs/designs/floater-v1.1.md).

<br/>

## Roadmap

- ✅ Pure-Rust Windows 10/11 floating shelf (`WS_EX_NOACTIVATE`, `< 30 MB` RAM)
- ✅ Dropover-inspired `CompactSquare` (`220×220`) & `ExpandedList` (`300×308`) Obsidian Minimalist UI with soft CPU drop shadow
- ✅ `CF_HDROP` + `TempDrop` non-file staging (`24h` TTL / `500 MB` LRU) & `Win + Shift + \` clipboard paste
- ✅ Format-isolated `IDataObject` (`"Text"` / `"File"` toggle & `Copy only` guard)
- ✅ Default-on `WH_MOUSE_LL` cursor shake with fullscreen & `excluded_apps` suppression
- ✅ Tray **Start with Windows**, dynamic tooltip, NSIS (`.exe`) & WiX (`.msi`) installers
- ✅ Partial multi-select drag-out (`Ctrl` / `Shift` + click)
- ✅ Screen-edge docking tab
- ✅ NTFS `FileIdInfo` path healing after same-volume moves under `Keep-Open`
- ✅ Lightweight cached image thumbnails (`< 30 MB` RAM ceiling)
- ✅ CPU DirectWrite fallback for full Unicode/CJK/Emoji filenames
- ⚪ Multi-shelf workspace (`max_shelves = 2–3`)

This is a short roadmap preview. See the full roadmap in [BACKLOG.md](BACKLOG.md) and release history in [CHANGELOG.md](CHANGELOG.md).

<br/>

## Contributing & Community

- [GitHub Issues](https://github.com/zulvanavito/floater/issues) — Bug reports and feature requests
- [GitHub Releases](https://github.com/zulvanavito/floater/releases) — Official Windows x64 installers and portable builds

---

<p align="center">
  <sub>100% offline, pure-Rust Windows floating shelf. Built to keep your focus intact.</sub>
</p>
