# Floater Workspace Rules (`AGENTS.md`)

These rules apply automatically to all AI agent sessions operating inside `d:\01 Projects\floater`.

## 1. Mandatory Changelog & Backlog Synchronization

After **every** completed modification in this repository — including feature additions, bug fixes, refactors, dependency changes, build/CI updates, or documentation adjustments — you **MUST** update **both**:

1. **`CHANGELOG.md`**:
   - Add or update concise entries under `## [Unreleased]` (or under the new version header when cutting a release) grouped by `Added`, `Changed`, `Fixed`, or `Removed`.
   - Record concrete behavior, symbols, files, or limits that changed without inflating unverified claims.
   - **User-Controlled Versioning:** Never invent, bump, or assign a release version number (in `Cargo.toml`, `CHANGELOG.md`, `BACKLOG.md`, or Git tags) on your own. Always ask and confirm the exact version number with the user first before cutting a release or recording a versioned header in `CHANGELOG.md`.
2. **`BACKLOG.md`**:
   - Mark completed tasks as `[x]`, active tasks as `[-]` (when partially implemented), and add any newly identified follow-up items or deferred work to the appropriate roadmap track (`v1.1.x`, `v1.2`, or `v2.0`).

Do **not** consider a task finished or report completion to the user until both `CHANGELOG.md` and `BACKLOG.md` accurately reflect the current repository state.

## 2. Hard Architectural Invariants

- **Tech Stack & Rendering:** Pure Rust + `windows` crate + Win32/COM, CPU-only rendering (`tiny-skia` + `fontdue` + `png` -> `CreateDIBSection` + `UpdateLayeredWindow`). Never introduce Electron, WebView2, or D3D11/DXGI/D2D1 GPU dependencies.
- **Layer Purity:** `src/core/` must remain 100% pure Rust with zero `windows` crate imports so unit/integration tests execute fast without a live HWND.
- **Focus & Memory Budget:** Preserve `WS_EX_NOACTIVATE`, 100% offline execution, backward-compatible `SettingsV1` (`schema_version: 1` with `#[serde(default)]`), and keep Total Working Set `< 30 MB` (`< 20 MB` active, `< 12 MB` idle).
