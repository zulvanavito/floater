use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, HBRUSH, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    DragDetect, GetKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE,
    TRACKMOUSEEVENT, VK_CONTROL, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW, KillTimer,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, UnregisterClassW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HICON,
    HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER,
    SWP_SHOWWINDOW, SW_HIDE, WM_APP, WM_CAPTURECHANGED, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
    WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCDESTROY, WM_NCHITTEST, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_core::ComObject;

use floater::core::layout::{HitTarget, LayoutEngine, LayoutQuery, PointI, WorkArea, WHEEL_DELTA};
use floater::core::model::{
    fnv1a_64, normalized_image_key, normalized_text_key, normalized_url_key,
    temp_filename_for_item, DropResult, ShelfItem, ShelfItemKind, ShelfModel, TextDragMode,
    MAX_STAGED_ITEMS,
};
use floater::core::settings::{SaveOutcome, SettingsError, SettingsV1, WindowPosition};
use floater::core::state::{
    format_tray_tooltip, DeferredCmd, OutgoingDragGuard, PulseKind, ShelfViewMode,
    BORDER_PULSE_DURATION,
};

use crate::platform::autostart::{is_autostart_enabled, set_autostart_enabled};
use crate::platform::hotkey::{HotkeyManager, HOTKEY_ID_PASTE, HOTKEY_ID_TOGGLE};
use crate::platform::lifecycle::{
    log_error, log_info, log_warn, trim_working_set, WAKE_MESSAGE_NAME, WINDOW_CLASS_NAME,
};
use crate::platform::metadata::{
    heal_moved_path_by_id, is_local_fixed_path, is_thumbnail_candidate_ext, normalize_path,
    path_exists_no_hydrate, paths_equal_ci, query_file_metadata, query_ntfs_file_id,
    MetadataWorker, WorkerResult,
};
use crate::platform::mouse_hook::{
    foreground_exe_lowercase, is_fullscreen_app_active, MouseHookThread,
};
use crate::platform::ole_drag::{start_shelf_drag, DragOutcome, OutboundDragPayload};
use crate::platform::ole_drop::{read_clipboard_payload, InboundPayload, OleDropTarget};
use crate::platform::temp_drop::{
    validate_dib_bytes, write_raw_png, write_temp_text, write_temp_url, write_virtual_file,
    TempDropWorker, TempJobOutcome,
};
use crate::platform::tray::{
    TrayController, TrayMenuState, CMD_CLEAR_SHELF, CMD_CLEAR_TEMP_CACHE, CMD_EXIT, CMD_KEEP_OPEN,
    CMD_OPEN_LOGS, CMD_OPEN_SETTINGS, CMD_OPEN_TEMP_FOLDER, CMD_PASTE_CLIPBOARD,
    CMD_RELOAD_SETTINGS, CMD_RESET_POSITION, CMD_SHAKE_TOGGLE, CMD_START_WITH_WINDOWS,
    CMD_TOGGLE_DOCK, CMD_TOGGLE_SHELF,
};
use crate::platform::{logs_dir_path, settings_file_path, temp_drop_dir_path, to_wide_null};
use crate::render::{PaintState, Renderer};

const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_APP_METADATA_DONE: u32 = WM_APP + 2;
const WM_APP_PRUNE_DONE: u32 = WM_APP + 3;
const WM_APP_TEMP_READY: u32 = WM_APP + 4;
const WM_APP_SHAKE_TRIGGER: u32 = WM_APP + 5;
const WM_APP_THUMB_DONE: u32 = WM_APP + 6;

const TIMER_HIGHLIGHT_EXPIRY: usize = 1;
const TIMER_PRUNE_DELAY: usize = 2;
const TIMER_TEMP_SWEEP: usize = 3;
const TIMER_UI_FEEDBACK: usize = 4;
const TIMER_DOCK_HOVER: usize = 5;
const HIGHLIGHT_TIMER_MS: u32 = 100;
const PRUNE_DELAY_MS: u32 = 300;
const TEMP_SWEEP_INTERVAL_MS: u32 = 3_600_000;
const UI_FEEDBACK_TIMER_MS: u32 = 40;
const DOCK_HOVER_EXPAND_MS: u32 = 220;
const CLIPBOARD_EMPTY_DURATION: Duration = Duration::from_millis(1200);
const SHAKE_SUPPRESS_LOG_THROTTLE: Duration = Duration::from_secs(5);

/// Pure in-memory mutable STA UI state; never borrowed across synchronous Win32/COM calls.
pub struct AppState {
    pub model: ShelfModel,
    pub guard: OutgoingDragGuard,
    pub settings: SettingsV1,
    pub view_mode: ShelfViewMode,
    pub pre_dock_mode: ShelfViewMode,
    pub dock_hover_armed: bool,
    pub pos: PointI,
    pub dpi: u32,
    pub drop_hover: bool,
    pub hovered_target: HitTarget,
    pub tracking_mouse_leave: bool,
    pub border_pulse: Option<(PulseKind, Instant)>,
    pub clipboard_empty_until: Option<Instant>,
    pub pending_anim_start: Option<Instant>,
    pub header_dragging: bool,
    pub drag_start_screen: POINT,
    pub drag_start_window: PointI,
    pub wheel_accum: i32,
    pub tray: Option<TrayController>,
    pub hotkey: Option<HotkeyManager>,
    pub worker: Option<MetadataWorker>,
    pub temp_worker: Option<TempDropWorker>,
    pub mouse_hook: Option<MouseHookThread>,
    pub next_temp_job_id: u64,
    pub last_shake_suppress_log: Option<Instant>,
}

/// Shared STA window context decoupling immutable window metadata, `AppState`, and `Renderer`
/// so synchronous `WndProc` re-entrancy inside Win32/Shell calls can never panic on `RefCell`.
pub struct AppContext {
    pub hwnd: HWND,
    pub wake_msg: u32,
    pub taskbar_created_msg: u32,
    pub settings_path: PathBuf,
    pub logs_dir: PathBuf,
    pub temp_dir: PathBuf,
    pub state: RefCell<AppState>,
    pub renderer: RefCell<Renderer>,
    pub repaint_queued: Cell<bool>,
    pub font_warning_shown: Cell<bool>,
}

/// Owns the layered shelf window and ensures ordered COM/class teardown.
pub struct AppWindow {
    hwnd: HWND,
    ctx: Rc<AppContext>,
}

impl AppWindow {
    pub fn create(
        initial_settings: SettingsV1,
        startup_warning: Option<SettingsError>,
    ) -> Result<Self, String> {
        let hmodule = unsafe {
            GetModuleHandleW(None).map_err(|err| format!("GetModuleHandleW failed: {err}"))?
        };
        let hinstance = windows::Win32::Foundation::HINSTANCE(hmodule.0);
        let class_wide = to_wide_null(WINDOW_CLASS_NAME);

        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance,
            hIcon: HICON::default(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: PCWSTR(class_wide.as_ptr()),
            ..Default::default()
        };

        // SAFETY: Registers process-local window class cleanly once.
        let atom = unsafe { RegisterClassExW(&wc) };
        if atom == 0 {
            return Err("RegisterClassExW(FloaterShelfWindow) failed".to_string());
        }

        let init_pos = initial_settings
            .last_position
            .map(|p| PointI { x: p.x, y: p.y })
            .unwrap_or(PointI { x: 100, y: 100 });
        let init_dpi = initial_settings
            .last_position
            .map(|p| p.monitor_dpi.max(96))
            .unwrap_or(96);
        let init_win_pos =
            LayoutEngine::window_origin(ShelfViewMode::CompactSquare, init_pos, init_dpi);
        let init_win_size = LayoutEngine::window_size(ShelfViewMode::CompactSquare, init_dpi);

        // SAFETY: Creates hidden WS_POPUP layered topmost non-activating tool window.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                PCWSTR(class_wide.as_ptr()),
                w!("Floater"),
                WS_POPUP,
                init_win_pos.x,
                init_win_pos.y,
                init_win_size.width,
                init_win_size.height,
                None,
                None,
                hinstance,
                None,
            )
            .map_err(|err| format!("CreateWindowExW failed: {err}"))?
        };

        // SAFETY: Window DPI reflects initial monitor placement.
        let window_dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        let wake_msg =
            unsafe { RegisterWindowMessageW(PCWSTR(to_wide_null(WAKE_MESSAGE_NAME).as_ptr())) };
        let taskbar_created_msg = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };

        let temp_dir = temp_drop_dir_path();
        let ctx = Rc::new(AppContext {
            hwnd,
            wake_msg,
            taskbar_created_msg,
            settings_path: settings_file_path(),
            logs_dir: logs_dir_path(),
            temp_dir: temp_dir.clone(),
            state: RefCell::new(AppState {
                model: ShelfModel::new(),
                guard: OutgoingDragGuard::new(),
                settings: initial_settings.clone(),
                view_mode: ShelfViewMode::CompactSquare,
                pre_dock_mode: ShelfViewMode::CompactSquare,
                dock_hover_armed: false,
                pos: init_pos,
                dpi: window_dpi,
                drop_hover: false,
                hovered_target: HitTarget::None,
                tracking_mouse_leave: false,
                border_pulse: None,
                clipboard_empty_until: None,
                pending_anim_start: None,
                header_dragging: false,
                drag_start_screen: POINT::default(),
                drag_start_window: init_pos,
                wheel_accum: 0,
                tray: None,
                hotkey: None,
                worker: None,
                temp_worker: None,
                mouse_hook: None,
                next_temp_job_id: 1,
                last_shake_suppress_log: None,
            }),
            renderer: RefCell::new(Renderer::new()),
            repaint_queued: Cell::new(false),
            font_warning_shown: Cell::new(false),
        });

        // SAFETY: Transfers one `Rc` raw pointer into GWLP_USERDATA; reclaimed in `WM_NCDESTROY`.
        let user_data = Rc::into_raw(Rc::clone(&ctx)) as isize;
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, user_data);
        }

        let drop_target = ComObject::new(OleDropTarget::new(Rc::clone(&ctx)));
        let drop_iface: IDropTarget = drop_target.to_interface();
        // SAFETY: STA thread initialized via OleInitialize before creating AppWindow.
        unsafe {
            RegisterDragDrop(hwnd, &drop_iface)
                .map_err(|err| format!("RegisterDragDrop failed: {err}"))?;
        }

        let tray = TrayController::new(
            hwnd,
            WM_APP_TRAY_CALLBACK,
            format_tray_tooltip(
                &initial_settings.hotkey.display_label(),
                &initial_settings.paste_hotkey.display_label(),
                0,
                false,
                initial_settings.shake_enabled,
            ),
        )?;
        if let Some(err) = startup_warning {
            let msg = format!("Using default settings because settings.json is invalid: {err}");
            log_warn(&msg);
            tray.show_warning_balloon("Floater Settings Warning", &msg);
        }

        let mut hotkey = HotkeyManager::new(hwnd);
        if let Err(err) = hotkey.register(HOTKEY_ID_TOGGLE, &initial_settings.hotkey) {
            let msg = err.to_string();
            log_warn(&msg);
            tray.show_warning_balloon("Floater Hotkey Conflict", &msg);
        }
        if let Err(err) = hotkey.register(HOTKEY_ID_PASTE, &initial_settings.paste_hotkey) {
            let msg = err.to_string();
            log_warn(&msg);
            tray.show_warning_balloon("Floater Paste Hotkey Conflict", &msg);
        }

        ctx.renderer
            .borrow_mut()
            .set_directwrite_fallback(initial_settings.directwrite_fallback);

        let worker = MetadataWorker::spawn(
            hwnd,
            WM_APP_METADATA_DONE,
            WM_APP_PRUNE_DONE,
            WM_APP_THUMB_DONE,
        );
        let temp_worker = TempDropWorker::spawn(hwnd, WM_APP_TEMP_READY, temp_dir);
        temp_worker.enqueue_sweep(HashSet::new());
        arm_timer(hwnd, TIMER_TEMP_SWEEP, TEMP_SWEEP_INTERVAL_MS);

        let mouse_hook = if initial_settings.shake_enabled {
            match MouseHookThread::spawn(hwnd, WM_APP_SHAKE_TRIGGER) {
                Ok(hook) => Some(hook),
                Err(err) => {
                    log_warn(&err);
                    tray.show_warning_balloon("Floater Shake Warning", &err);
                    None
                }
            }
        } else {
            None
        };

        {
            let mut st = ctx.state.borrow_mut();
            st.tray = Some(tray);
            st.hotkey = Some(hotkey);
            st.worker = Some(worker);
            st.temp_worker = Some(temp_worker);
            st.mouse_hook = mouse_hook;
        }

        trim_working_set();
        Ok(Self { hwnd, ctx })
    }

    pub fn shutdown(&mut self) {
        if !self.hwnd.is_invalid() {
            // SAFETY: Triggers WM_DESTROY + WM_NCDESTROY teardown before OleUninitialize.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
            self.hwnd = HWND::default();
        }
        let mut st = self.ctx.state.borrow_mut();
        st.mouse_hook = None;
        st.temp_worker = None;
        st.worker = None;
        st.hotkey = None;
        st.tray = None;
    }
}

impl Drop for AppWindow {
    fn drop(&mut self) {
        self.shutdown();
        if let Ok(hmodule) = unsafe { GetModuleHandleW(None) } {
            let class_wide = to_wide_null(WINDOW_CLASS_NAME);
            // SAFETY: Unregisters process window class after window destruction.
            unsafe {
                let _ = UnregisterClassW(
                    PCWSTR(class_wide.as_ptr()),
                    windows::Win32::Foundation::HINSTANCE(hmodule.0),
                );
            }
        }
    }
}

pub fn is_dragging_out(ctx: &Rc<AppContext>) -> bool {
    ctx.state.borrow().guard.is_dragging_out
}

pub fn is_drop_hover(ctx: &Rc<AppContext>) -> bool {
    ctx.state.borrow().drop_hover
}

pub fn set_drop_hover(ctx: &Rc<AppContext>, hover: bool) {
    let (expand_docked, visible) = {
        let mut st = ctx.state.borrow_mut();
        if st.drop_hover == hover {
            return;
        }
        st.drop_hover = hover;
        (hover && st.view_mode.is_docked(), st.guard.visible)
    };
    if expand_docked {
        expand_from_dock(ctx);
        return;
    }
    ctx.renderer.borrow_mut().mark_dirty();
    if visible {
        repaint_if_visible(ctx);
    }
}

pub fn handle_inbound_payload(ctx: &Rc<AppContext>, payload: InboundPayload) -> bool {
    let mut staged_or_dup = false;
    let mut any_added = false;
    let mut any_duplicate = false;
    let mut overflowed = false;
    let mut has_highlight = false;
    let mut error_notice: Option<(&'static str, String)> = None;
    let now = Instant::now();

    let (visible, arm_feedback) = {
        let mut st = ctx.state.borrow_mut();
        let epoch = st.guard.clear_epoch;

        match payload {
            InboundPayload::Paths(raw_paths) => {
                let mut remote_jobs: Vec<(PathBuf, String, u64)> = Vec::new();

                for raw in raw_paths {
                    let normalized = normalize_path(&raw);
                    let display_name = normalized
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| normalized.to_string_lossy().into_owned());
                    let norm_key = normalized.to_string_lossy().to_lowercase();
                    let ext = normalized
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_lowercase();

                    let (is_dir, size_bytes, file_id) = if is_local_fixed_path(&normalized) {
                        let meta = query_file_metadata(&normalized).unwrap_or((false, None));
                        let id = query_ntfs_file_id(&normalized);
                        (meta.0, meta.1, id)
                    } else {
                        remote_jobs.push((normalized.clone(), norm_key.clone(), epoch));
                        (false, None, None)
                    };

                    let item = ShelfItem {
                        display_name,
                        raw_path: normalized,
                        normalized_key: norm_key,
                        is_dir,
                        size_bytes,
                        icon_key: (ext, is_dir),
                        highlight_until: None,
                        kind: ShelfItemKind::LocalPath,
                        file_id,
                    };

                    match st.model.add_item(item, now) {
                        DropResult::Added(_) => {
                            staged_or_dup = true;
                            any_added = true;
                        }
                        DropResult::Duplicate(_) => {
                            staged_or_dup = true;
                            any_duplicate = true;
                            has_highlight = true;
                        }
                        DropResult::LimitReached => {
                            overflowed = true;
                            break;
                        }
                    }
                }

                if let Some(worker) = st.worker.as_ref() {
                    for (path, key, job_epoch) in remote_jobs {
                        worker.enqueue_remote_query(path, key, job_epoch);
                    }
                }
            }
            InboundPayload::RawPng(png_bytes) => {
                let content_hash = fnv1a_64(&png_bytes);
                let norm_key = normalized_image_key(content_hash);
                if st
                    .model
                    .items()
                    .iter()
                    .any(|item| item.normalized_key == norm_key)
                {
                    let dup_stub = ShelfItem {
                        display_name: format!("image-{content_hash:016x}.png"),
                        raw_path: PathBuf::new(),
                        normalized_key: norm_key,
                        is_dir: false,
                        size_bytes: None,
                        icon_key: ("png".to_string(), false),
                        highlight_until: None,
                        kind: ShelfItemKind::TempFile,
                        file_id: None,
                    };
                    if matches!(st.model.add_item(dup_stub, now), DropResult::Duplicate(_)) {
                        staged_or_dup = true;
                        any_duplicate = true;
                        has_highlight = true;
                    }
                } else {
                    match write_raw_png(&ctx.temp_dir, &png_bytes) {
                        Ok((path, size_bytes, _)) => {
                            let display_name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("image.png")
                                .to_string();
                            let item = ShelfItem {
                                display_name,
                                raw_path: path,
                                normalized_key: norm_key,
                                is_dir: false,
                                size_bytes: Some(size_bytes),
                                icon_key: ("png".to_string(), false),
                                highlight_until: None,
                                kind: ShelfItemKind::TempFile,
                                file_id: None,
                            };
                            match st.model.add_item(item, now) {
                                DropResult::Added(_) => {
                                    staged_or_dup = true;
                                    any_added = true;
                                }
                                DropResult::Duplicate(_) => {
                                    staged_or_dup = true;
                                    any_duplicate = true;
                                    has_highlight = true;
                                }
                                DropResult::LimitReached => overflowed = true,
                            }
                        }
                        Err(err) => {
                            log_warn(&format!("Failed writing raw PNG to TempDrop: {err}"));
                            error_notice = Some(("Floater Image Error", err));
                        }
                    }
                }
            }
            InboundPayload::RawDib(dib_bytes) => match validate_dib_bytes(&dib_bytes) {
                Ok(_) => {
                    let content_hash = fnv1a_64(&dib_bytes);
                    let norm_key = normalized_image_key(content_hash);
                    let job_id = st.next_temp_job_id;
                    st.next_temp_job_id = st.next_temp_job_id.wrapping_add(1);

                    let item = ShelfItem {
                        display_name: "Clipboard Image".to_string(),
                        raw_path: PathBuf::new(),
                        normalized_key: norm_key,
                        is_dir: false,
                        size_bytes: None,
                        icon_key: ("__pending".to_string(), false),
                        highlight_until: None,
                        kind: ShelfItemKind::PendingImage { job_id },
                        file_id: None,
                    };

                    match st.model.add_item(item, now) {
                        DropResult::Added(_) => {
                            staged_or_dup = true;
                            any_added = true;
                            if let Some(worker) = st.temp_worker.as_ref() {
                                worker.enqueue_encode_dib(job_id, epoch, content_hash, dib_bytes);
                            }
                        }
                        DropResult::Duplicate(_) => {
                            staged_or_dup = true;
                            any_duplicate = true;
                            has_highlight = true;
                        }
                        DropResult::LimitReached => {
                            overflowed = true;
                        }
                    }
                }
                Err(err) => {
                    log_warn(&format!("Rejected inbound DIB image: {err}"));
                    error_notice = Some(("Floater Image Error", err));
                }
            },
            InboundPayload::VirtualFiles(files) => {
                for (raw_name, bytes) in files {
                    match write_virtual_file(&ctx.temp_dir, &raw_name, &bytes) {
                        Ok((path, size_bytes, _)) => {
                            let display_name = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("attachment")
                                .to_string();
                            let norm_key = path.to_string_lossy().to_lowercase();
                            let ext = path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("")
                                .to_lowercase();
                            let item = ShelfItem {
                                display_name,
                                raw_path: path,
                                normalized_key: norm_key,
                                is_dir: false,
                                size_bytes: Some(size_bytes),
                                icon_key: (ext, false),
                                highlight_until: None,
                                kind: ShelfItemKind::TempFile,
                                file_id: None,
                            };
                            match st.model.add_item(item, now) {
                                DropResult::Added(_) => {
                                    staged_or_dup = true;
                                    any_added = true;
                                }
                                DropResult::Duplicate(_) => {
                                    staged_or_dup = true;
                                    any_duplicate = true;
                                    has_highlight = true;
                                }
                                DropResult::LimitReached => {
                                    overflowed = true;
                                    break;
                                }
                            }
                        }
                        Err(err) => {
                            log_warn(&format!("Skipped virtual attachment '{raw_name}': {err}"));
                            error_notice = Some(("Floater Attachment Skipped", err));
                        }
                    }
                }
            }
            InboundPayload::Url(url) => {
                let norm_key = normalized_url_key(&url);
                let item = ShelfItem {
                    display_name: url.clone(),
                    raw_path: PathBuf::new(),
                    normalized_key: norm_key,
                    is_dir: false,
                    size_bytes: Some(url.len() as u64),
                    icon_key: ("__url".to_string(), false),
                    highlight_until: None,
                    kind: ShelfItemKind::VirtualUrl {
                        url,
                        mode: TextDragMode::Text,
                    },
                    file_id: None,
                };
                match st.model.add_item(item, now) {
                    DropResult::Added(_) => {
                        staged_or_dup = true;
                        any_added = true;
                    }
                    DropResult::Duplicate(_) => {
                        staged_or_dup = true;
                        any_duplicate = true;
                        has_highlight = true;
                    }
                    DropResult::LimitReached => overflowed = true,
                }
            }
            InboundPayload::Text(text) => {
                let compact_preview = text.split_whitespace().collect::<Vec<_>>().join(" ");
                let display_name = if compact_preview.is_empty() {
                    "Text snippet".to_string()
                } else {
                    compact_preview
                };
                let norm_key = normalized_text_key(&text);
                let size_bytes = Some(text.len() as u64);
                let item = ShelfItem {
                    display_name,
                    raw_path: PathBuf::new(),
                    normalized_key: norm_key,
                    is_dir: false,
                    size_bytes,
                    icon_key: ("__text".to_string(), false),
                    highlight_until: None,
                    kind: ShelfItemKind::VirtualText {
                        text,
                        mode: TextDragMode::Text,
                    },
                    file_id: None,
                };
                match st.model.add_item(item, now) {
                    DropResult::Added(_) => {
                        staged_or_dup = true;
                        any_added = true;
                    }
                    DropResult::Duplicate(_) => {
                        staged_or_dup = true;
                        any_duplicate = true;
                        has_highlight = true;
                    }
                    DropResult::LimitReached => overflowed = true,
                }
            }
        }

        if any_added {
            st.clipboard_empty_until = None;
            st.border_pulse = Some((PulseKind::Added, now + BORDER_PULSE_DURATION));
        } else if any_duplicate {
            st.border_pulse = Some((PulseKind::Duplicate, now + BORDER_PULSE_DURATION));
        }
        if st.model.has_pending_items() {
            st.pending_anim_start.get_or_insert(now);
        }

        let need_feedback_timer = st.border_pulse.is_some() || st.pending_anim_start.is_some();
        (st.guard.visible, need_feedback_timer)
    };

    if overflowed {
        TrayController::show_warning_balloon_on_hwnd(
            ctx.hwnd,
            "Floater Shelf Full",
            &format!("Maximum {MAX_STAGED_ITEMS} staged items reached; extra items skipped."),
        );
    } else if let Some((title, body)) = error_notice {
        TrayController::show_warning_balloon_on_hwnd(ctx.hwnd, title, &body);
    }

    if staged_or_dup {
        enqueue_thumbnails_for_items(ctx);
        refresh_tray_tooltip(ctx);
        ctx.renderer.borrow_mut().mark_dirty();
        if has_highlight {
            arm_timer(ctx.hwnd, TIMER_HIGHLIGHT_EXPIRY, HIGHLIGHT_TIMER_MS);
        }
        if visible {
            if arm_feedback {
                arm_timer(ctx.hwnd, TIMER_UI_FEEDBACK, UI_FEEDBACK_TIMER_MS);
            }
            resize_and_paint_visible(ctx);
        }
    }

    staged_or_dup
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const AppContext;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        // SAFETY: Reclaims the `Rc` stored via `into_raw` during creation.
        drop(Rc::from_raw(ptr));
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    // SAFETY: Increment refcount so `ctx` stays alive for the duration of this message.
    Rc::increment_strong_count(ptr);
    let ctx = Rc::from_raw(ptr);

    let result = dispatch_message(&ctx, hwnd, msg, wparam, lparam);
    result.unwrap_or_else(|| DefWindowProcW(hwnd, msg, wparam, lparam))
}

fn dispatch_message(
    ctx: &Rc<AppContext>,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    if msg == ctx.wake_msg && ctx.wake_msg != 0 {
        enqueue_command(ctx, DeferredCmd::ToggleVisibility);
        return Some(LRESULT(0));
    }
    if msg == ctx.taskbar_created_msg && ctx.taskbar_created_msg != 0 {
        let mut tray = ctx.state.borrow_mut().tray.take();
        if let Some(ref mut t) = tray {
            if let Err(err) = t.readd_after_taskbar_created() {
                log_warn(&format!("TaskbarCreated tray re-add failed: {err}"));
            }
        }
        ctx.state.borrow_mut().tray = tray;
        return Some(LRESULT(0));
    }

    match msg {
        WM_NCHITTEST => {
            let sx = ((lparam.0 & 0xFFFF) as i16) as i32;
            let sy = (((lparam.0 >> 16) & 0xFFFF) as i16) as i32;
            let (pos, view_mode, dpi, header_dragging) = {
                let st = ctx.state.borrow();
                (st.pos, st.view_mode, st.dpi, st.header_dragging)
            };
            if !header_dragging {
                let card = LayoutEngine::card_size(view_mode, dpi);
                if sx < pos.x || sy < pos.y || sx >= pos.x + card.width || sy >= pos.y + card.height
                {
                    return Some(LRESULT(HTTRANSPARENT as isize));
                }
            }
            None
        }
        WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
        WM_LBUTTONDOWN => {
            handle_left_button_down(ctx, hwnd, lparam);
            Some(LRESULT(0))
        }
        WM_MOUSEMOVE => {
            handle_mouse_move(ctx, hwnd, lparam);
            Some(LRESULT(0))
        }
        WM_MOUSELEAVE => {
            handle_mouse_leave(ctx);
            Some(LRESULT(0))
        }
        WM_LBUTTONUP => {
            let was_dragging = ctx.state.borrow().header_dragging;
            if was_dragging {
                // SAFETY: Releases capture cleanly; `WM_CAPTURECHANGED` commits settings once.
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            Some(LRESULT(0))
        }
        WM_CAPTURECHANGED => {
            handle_capture_changed(ctx);
            Some(LRESULT(0))
        }
        WM_MOUSEWHEEL => {
            handle_mouse_wheel(ctx, wparam);
            Some(LRESULT(0))
        }
        WM_HOTKEY => {
            match wparam.0 as i32 {
                HOTKEY_ID_PASTE => enqueue_command(ctx, DeferredCmd::PasteFromClipboard),
                _ => enqueue_command(ctx, DeferredCmd::ShowAtCursor),
            }
            Some(LRESULT(0))
        }
        WM_TIMER => {
            handle_timer(ctx, hwnd, wparam.0);
            Some(LRESULT(0))
        }
        WM_APP_METADATA_DONE | WM_APP_PRUNE_DONE | WM_APP_THUMB_DONE => {
            handle_worker_results(ctx);
            Some(LRESULT(0))
        }
        WM_APP_TEMP_READY => {
            handle_temp_worker_outcomes(ctx);
            Some(LRESULT(0))
        }
        WM_APP_SHAKE_TRIGGER => {
            handle_shake_trigger(ctx);
            Some(LRESULT(0))
        }
        WM_DPICHANGED => {
            handle_dpi_changed(ctx, hwnd, wparam, lparam);
            Some(LRESULT(0))
        }
        WM_APP_TRAY_CALLBACK => {
            handle_tray_callback(ctx, lparam);
            Some(LRESULT(0))
        }
        WM_COMMAND => {
            handle_menu_command(ctx, hwnd, wparam.0 & 0xFFFF);
            Some(LRESULT(0))
        }
        WM_DESTROY => {
            handle_destroy(ctx, hwnd);
            Some(LRESULT(0))
        }
        _ => None,
    }
}

fn current_layout_query(st: &AppState) -> LayoutQuery {
    LayoutQuery {
        mode: st.view_mode,
        scroll_offset: st.model.scroll_offset(),
        item_count: st.model.len(),
        single_toggleable: st.model.is_single_toggleable(),
        has_pending: st.model.has_pending_items(),
        dpi: st.dpi,
    }
}

fn handle_left_button_down(ctx: &Rc<AppContext>, hwnd: HWND, lparam: LPARAM) {
    let x = ((lparam.0 & 0xFFFF) as i16) as f32;
    let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32;

    let target = {
        let st = ctx.state.borrow();
        LayoutEngine::hit_test_window(x, y, current_layout_query(&st))
    };

    match target {
        HitTarget::HeaderMove => {
            let mut cursor = POINT::default();
            // SAFETY: Screen coordinates for smooth relative window dragging.
            unsafe {
                let _ = GetCursorPos(&mut cursor);
            }
            {
                let mut st = ctx.state.borrow_mut();
                st.header_dragging = true;
                st.drag_start_screen = cursor;
                st.drag_start_window = st.pos;
            }
            // SAFETY: Capture released on WM_LBUTTONUP / WM_CAPTURECHANGED.
            unsafe {
                let _ = SetCapture(hwnd);
            }
        }
        HitTarget::KeepOpenBtn => {
            toggle_keep_open(ctx);
        }
        HitTarget::ToggleExpandBtn => {
            let (changed, visible) = {
                let mut st = ctx.state.borrow_mut();
                let next = match st.view_mode {
                    ShelfViewMode::CompactSquare if !st.model.is_empty() => {
                        ShelfViewMode::ExpandedList
                    }
                    _ => ShelfViewMode::CompactSquare,
                };
                let changed = next != st.view_mode;
                st.view_mode = next;
                st.hovered_target = HitTarget::None;
                (changed, st.guard.visible)
            };
            if changed && visible {
                resize_and_paint_visible(ctx);
            }
        }
        HitTarget::PasteBtn => {
            enqueue_command(ctx, DeferredCmd::PasteFromClipboard);
        }
        HitTarget::CancelPendingBtn => {
            let (removed, visible) = {
                let mut st = ctx.state.borrow_mut();
                let removed = st.model.remove_pending_images();
                if removed > 0 {
                    st.guard.bump_clear_epoch();
                    st.pending_anim_start = None;
                    st.view_mode = st.view_mode.normalize(st.model.len());
                    st.hovered_target = HitTarget::None;
                }
                (removed, st.guard.visible)
            };
            if removed > 0 {
                refresh_tray_tooltip(ctx);
                ctx.renderer.borrow_mut().mark_dirty();
                if visible {
                    resize_and_paint_visible(ctx);
                }
            }
        }
        HitTarget::ClearAllBtn => {
            enqueue_command(ctx, DeferredCmd::ClearAll);
        }
        HitTarget::HideBtn => {
            hide_shelf(ctx);
        }
        HitTarget::RowRemove(abs_idx) => {
            let (removed, visible) = {
                let mut st = ctx.state.borrow_mut();
                let removed = st.model.remove_at(abs_idx).is_some();
                if removed {
                    st.guard.bump_clear_epoch();
                    if !st.model.has_pending_items() {
                        st.pending_anim_start = None;
                    }
                    st.view_mode = st.view_mode.normalize(st.model.len());
                    st.hovered_target = HitTarget::None;
                }
                (removed, st.guard.visible)
            };
            if removed {
                refresh_tray_tooltip(ctx);
                ctx.renderer.borrow_mut().mark_dirty();
                if visible {
                    resize_and_paint_visible(ctx);
                }
            }
        }
        HitTarget::RowModeToggle(abs_idx) => {
            let (toggled, visible) = {
                let mut st = ctx.state.borrow_mut();
                (st.model.toggle_row_mode(abs_idx), st.guard.visible)
            };
            if toggled {
                ctx.renderer.borrow_mut().mark_dirty();
                if visible {
                    repaint_if_visible(ctx);
                }
            }
        }
        HitTarget::RowSelect(abs_idx) => {
            // SAFETY: Reads synchronous modifier state matching this WM_LBUTTONDOWN.
            let (ctrl, shift) = unsafe {
                (
                    GetKeyState(i32::from(VK_CONTROL.0)) < 0,
                    GetKeyState(i32::from(VK_SHIFT.0)) < 0,
                )
            };
            handle_row_press_or_drag(ctx, hwnd, abs_idx, ctrl, shift);
        }
        HitTarget::ListBody => {
            handle_list_body_press_or_drag(ctx, hwnd);
        }
        HitTarget::DockTab => {
            expand_from_dock(ctx);
        }
        HitTarget::None => {}
    }
}

fn handle_mouse_move(ctx: &Rc<AppContext>, hwnd: HWND, lparam: LPARAM) {
    let x = ((lparam.0 & 0xFFFF) as i16) as f32;
    let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32;

    let (dragging_pos, hover_update, dock_timer_action) = {
        let mut st = ctx.state.borrow_mut();
        if st.header_dragging {
            let mut cursor = POINT::default();
            // SAFETY: Reads current pointer screen position during captured window drag.
            unsafe {
                let _ = GetCursorPos(&mut cursor);
            }
            let dx = cursor.x - st.drag_start_screen.x;
            let dy = cursor.y - st.drag_start_screen.y;
            let next = PointI {
                x: st.drag_start_window.x + dx,
                y: st.drag_start_window.y + dy,
            };
            st.pos = next;
            st.settings.last_position = Some(WindowPosition {
                x: next.x,
                y: next.y,
                monitor_dpi: st.dpi,
            });
            let win_pos = LayoutEngine::window_origin(st.view_mode, next, st.dpi);
            (Some(win_pos), None, None)
        } else {
            let need_track = !st.tracking_mouse_leave;
            if need_track {
                st.tracking_mouse_leave = true;
            }
            let next_target = LayoutEngine::hit_test_window(x, y, current_layout_query(&st));
            let changed = st.hovered_target != next_target;
            if changed {
                st.hovered_target = next_target;
            }
            let dock_action = if next_target == HitTarget::DockTab && st.view_mode.is_docked() {
                if !st.dock_hover_armed {
                    st.dock_hover_armed = true;
                    Some(true)
                } else {
                    None
                }
            } else if st.dock_hover_armed {
                st.dock_hover_armed = false;
                Some(false)
            } else {
                None
            };
            (
                None,
                Some((need_track, changed, st.guard.visible)),
                dock_action,
            )
        }
    };

    if let Some(arm_hover) = dock_timer_action {
        if arm_hover {
            arm_timer(hwnd, TIMER_DOCK_HOVER, DOCK_HOVER_EXPAND_MS);
        } else {
            // SAFETY: Stops hover auto-expand timer when pointer leaves dock tab.
            unsafe {
                let _ = KillTimer(hwnd, TIMER_DOCK_HOVER);
            }
        }
    }

    if let Some(next_pos) = dragging_pos {
        // Borrow released prior to SetWindowPos to avoid synchronous WndProc re-entrancy.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                next_pos.x,
                next_pos.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        return;
    }

    if let Some((need_track, changed, visible)) = hover_update {
        if need_track {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: Registers one-shot WM_MOUSELEAVE notification for `hwnd`.
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
        }
        if changed && visible {
            ctx.renderer.borrow_mut().mark_dirty();
            repaint_if_visible(ctx);
        }
    }
}

fn handle_mouse_leave(ctx: &Rc<AppContext>) {
    let (changed, visible, kill_dock_hover) = {
        let mut st = ctx.state.borrow_mut();
        st.tracking_mouse_leave = false;
        let kill_hover = st.dock_hover_armed;
        st.dock_hover_armed = false;
        if st.hovered_target != HitTarget::None {
            st.hovered_target = HitTarget::None;
            (true, st.guard.visible, kill_hover)
        } else {
            (false, st.guard.visible, kill_hover)
        }
    };

    if kill_dock_hover {
        // SAFETY: Cancels pending hover expand timer once cursor leaves window.
        unsafe {
            let _ = KillTimer(ctx.hwnd, TIMER_DOCK_HOVER);
        }
    }
    if changed && visible {
        ctx.renderer.borrow_mut().mark_dirty();
        repaint_if_visible(ctx);
    }
}

fn handle_capture_changed(ctx: &Rc<AppContext>) {
    let (snap_edge, commit_args) = {
        let mut st = ctx.state.borrow_mut();
        if !st.header_dragging {
            return;
        }
        st.header_dragging = false;
        let snap_edge = if st.settings.edge_docking && !st.view_mode.is_docked() {
            let card_px = LayoutEngine::card_size(st.view_mode, st.dpi);
            let (_, work_area) = monitor_metrics_for_point(POINT {
                x: st.pos.x + card_px.width / 2,
                y: st.pos.y + card_px.height / 2,
            });
            LayoutEngine::detect_dock_edge(card_px, st.pos, work_area, st.dpi)
        } else {
            None
        };
        (
            snap_edge,
            (
                st.settings.keep_open,
                st.settings.shake_enabled,
                st.settings.last_position,
            ),
        )
    };
    persist_ui_and_shake_state(
        &ctx.settings_path,
        commit_args.0,
        commit_args.1,
        commit_args.2,
    );
    if let Some(edge) = snap_edge {
        dock_to_edge(ctx, edge);
    }
}

fn handle_mouse_wheel(ctx: &Rc<AppContext>, wparam: WPARAM) {
    let delta = ((wparam.0 >> 16) as i16) as i32;
    let changed = {
        let mut st = ctx.state.borrow_mut();
        if st.view_mode != ShelfViewMode::ExpandedList {
            return;
        }
        st.wheel_accum += delta;
        let mut steps = 0isize;
        while st.wheel_accum >= WHEEL_DELTA {
            st.wheel_accum -= WHEEL_DELTA;
            steps -= 1;
        }
        while st.wheel_accum <= -WHEEL_DELTA {
            st.wheel_accum += WHEEL_DELTA;
            steps += 1;
        }
        if steps != 0 {
            let prev = st.model.scroll_offset();
            st.model.scroll_by(steps);
            st.model.scroll_offset() != prev
        } else {
            false
        }
    };

    if changed {
        ctx.renderer.borrow_mut().mark_dirty();
        repaint_if_visible(ctx);
    }
}

fn detect_drag_threshold(hwnd: HWND) -> bool {
    let mut screen_pt = POINT::default();
    // SAFETY: Standard Win32 drag-threshold detection before entering OLE modal loop.
    unsafe {
        let _ = GetCursorPos(&mut screen_pt);
        DragDetect(hwnd, screen_pt).as_bool()
    }
}

fn handle_row_press_or_drag(
    ctx: &Rc<AppContext>,
    hwnd: HWND,
    abs_idx: usize,
    ctrl: bool,
    shift: bool,
) {
    let (should_abort, switched_to_single, visible) = {
        let mut st = ctx.state.borrow_mut();
        if st.model.is_empty() || st.guard.is_dragging_out || abs_idx >= st.model.len() {
            (true, false, false)
        } else if !ctrl && !shift && st.model.selected_count() > 0 && !st.model.is_selected(abs_idx)
        {
            let changed = st.model.select_single(abs_idx);
            (false, changed, st.guard.visible)
        } else {
            (false, false, st.guard.visible)
        }
    };
    if should_abort {
        return;
    }

    if switched_to_single && visible {
        ctx.renderer.borrow_mut().mark_dirty();
        repaint_if_visible(ctx);
    }

    if detect_drag_threshold(hwnd) {
        execute_outgoing_drag(ctx, hwnd);
        return;
    }

    if !switched_to_single {
        let (changed, visible) = {
            let mut st = ctx.state.borrow_mut();
            (
                st.model.apply_row_click(abs_idx, ctrl, shift),
                st.guard.visible,
            )
        };
        if changed && visible {
            ctx.renderer.borrow_mut().mark_dirty();
            repaint_if_visible(ctx);
        }
    }
}

fn handle_list_body_press_or_drag(ctx: &Rc<AppContext>, hwnd: HWND) {
    {
        let st = ctx.state.borrow();
        if st.model.is_empty() || st.guard.is_dragging_out {
            return;
        }
    }

    if detect_drag_threshold(hwnd) {
        execute_outgoing_drag(ctx, hwnd);
        return;
    }

    let (changed, visible) = {
        let mut st = ctx.state.borrow_mut();
        (st.model.clear_selection(), st.guard.visible)
    };
    if changed && visible {
        ctx.renderer.borrow_mut().mark_dirty();
        repaint_if_visible(ctx);
    }
}

fn execute_outgoing_drag(ctx: &Rc<AppContext>, hwnd: HWND) {
    let pending_blocked = {
        let mut st = ctx.state.borrow_mut();
        if st.model.is_empty() || st.guard.is_dragging_out {
            return;
        }
        if st.model.active_has_pending_items() {
            true
        } else {
            st.guard.begin_outgoing_drag();
            false
        }
    };
    if pending_blocked {
        log_info("Blocked drag-out while clipboard/dropped image is still preparing");
        TrayController::show_warning_balloon_on_hwnd(
            hwnd,
            "Floater Preparing Image",
            "Please wait until image encoding finishes before dragging.",
        );
        return;
    }

    flush_local_prune_if_needed(ctx);

    let prepared = {
        let mut st = ctx.state.borrow_mut();
        let drag_indices = st.model.active_drag_indices();
        if drag_indices.is_empty() {
            let deferred = st.guard.end_outgoing_drag();
            drop(st);
            run_deferred_commands(ctx, deferred);
            return;
        }
        prepare_outbound_payload(&mut st.model, &drag_indices, &ctx.temp_dir).map(|payload| {
            let drag_items: Vec<ShelfItem> = drag_indices
                .iter()
                .filter_map(|&idx| st.model.items().get(idx).cloned())
                .collect();
            (
                drag_indices,
                drag_items,
                payload,
                st.settings.thumbnails_enabled,
                st.dpi,
            )
        })
    };

    let (drag_indices, items_snapshot, payload, thumbnails_enabled, dpi) = match prepared {
        Ok(res) => res,
        Err(err) => {
            log_error(&format!(
                "Failed materializing virtual item for drag: {err}"
            ));
            TrayController::show_warning_balloon_on_hwnd(hwnd, "Floater TempDrop Error", &err);
            let deferred = ctx.state.borrow_mut().guard.end_outgoing_drag();
            run_deferred_commands(ctx, deferred);
            return;
        }
    };

    let preview =
        ctx.renderer
            .borrow_mut()
            .render_drag_preview(&items_snapshot, thumbnails_enabled, dpi);
    let Ok(drag_image) = preview else {
        let deferred = ctx.state.borrow_mut().guard.end_outgoing_drag();
        run_deferred_commands(ctx, deferred);
        return;
    };

    let outcome = match start_shelf_drag(hwnd, payload, drag_image) {
        Ok(res) => res,
        Err(err) => {
            log_error(&format!("start_shelf_drag failed: {err}"));
            DragOutcome::Cancelled
        }
    };

    let (keep_open, hide_now, arm_prune_timer, refresh_after, deferred) = {
        let mut st = ctx.state.borrow_mut();
        let deferred = st.guard.end_outgoing_drag();
        let keep_open = st.settings.keep_open;
        let is_full_batch = drag_indices.len() >= st.model.len();

        match outcome {
            DragOutcome::Cancelled => (keep_open, false, false, false, deferred),
            DragOutcome::DroppedCopy | DragOutcome::DroppedMove if !keep_open => {
                if is_full_batch {
                    st.model.clear();
                    st.view_mode = ShelfViewMode::CompactSquare;
                    st.pending_anim_start = None;
                    st.guard.reconcile_pending = false;
                    st.guard.bump_clear_epoch();
                } else {
                    st.model.remove_indices(&drag_indices);
                    if !st.model.has_pending_items() {
                        st.pending_anim_start = None;
                    }
                    st.view_mode = st.view_mode.normalize(st.model.len());
                    st.hovered_target = HitTarget::None;
                }
                (false, true, false, true, deferred)
            }
            DragOutcome::DroppedMove => {
                st.guard.reconcile_pending = true;
                (true, false, true, false, deferred)
            }
            DragOutcome::DroppedCopy => (true, false, false, false, deferred),
        }
    };

    if refresh_after {
        refresh_tray_tooltip(ctx);
        ctx.renderer.borrow_mut().mark_dirty();
    }
    if hide_now {
        hide_shelf(ctx);
    } else if arm_prune_timer && keep_open {
        arm_timer(hwnd, TIMER_PRUNE_DELAY, PRUNE_DELAY_MS);
    }

    run_deferred_commands(ctx, deferred);
}

fn handle_timer(ctx: &Rc<AppContext>, hwnd: HWND, timer_id: usize) {
    match timer_id {
        TIMER_HIGHLIGHT_EXPIRY => {
            let now = Instant::now();
            let (changed, keep_running, visible) = {
                let mut st = ctx.state.borrow_mut();
                let changed = st.model.clear_expired_highlights(now);
                let remaining = st.model.items().iter().any(|i| i.highlight_until.is_some());
                (changed, remaining, st.guard.visible)
            };
            if !keep_running {
                // SAFETY: Kills highlight timer once no active highlights remain.
                unsafe {
                    let _ = KillTimer(hwnd, TIMER_HIGHLIGHT_EXPIRY);
                }
            }
            if changed {
                ctx.renderer.borrow_mut().mark_dirty();
                if visible {
                    repaint_if_visible(ctx);
                }
            }
        }
        TIMER_PRUNE_DELAY => {
            // SAFETY: One-shot post-Move pruning timer.
            unsafe {
                let _ = KillTimer(hwnd, TIMER_PRUNE_DELAY);
            }
            let mut st = ctx.state.borrow_mut();
            if !st.guard.reconcile_pending {
                return;
            }
            st.guard.reconcile_pending = false;
            let entries: Vec<(String, PathBuf, Option<floater::core::model::NtfsFileId>)> = st
                .model
                .items()
                .iter()
                .filter(|i| matches!(i.kind, ShelfItemKind::LocalPath | ShelfItemKind::TempFile))
                .map(|i| (i.normalized_key.clone(), i.raw_path.clone(), i.file_id))
                .collect();
            let epoch = st.guard.clear_epoch;
            if let Some(worker) = st.worker.as_ref() {
                worker.enqueue_prune(entries, epoch);
            }
        }
        TIMER_DOCK_HOVER => {
            // SAFETY: One-shot edge-dock hover expansion timer.
            unsafe {
                let _ = KillTimer(hwnd, TIMER_DOCK_HOVER);
            }
            let should_expand = {
                let mut st = ctx.state.borrow_mut();
                st.dock_hover_armed = false;
                st.guard.visible && st.view_mode.is_docked()
            };
            if should_expand {
                expand_from_dock(ctx);
            }
        }
        TIMER_TEMP_SWEEP => {
            let st = ctx.state.borrow();
            let pinned = collect_pinned_temp_paths(&st.model, &ctx.temp_dir);
            if let Some(worker) = st.temp_worker.as_ref() {
                worker.enqueue_sweep(pinned);
            }
        }
        TIMER_UI_FEEDBACK => {
            let now = Instant::now();
            let (need_repaint, keep_running) = {
                let mut st = ctx.state.borrow_mut();
                let mut expired = false;
                if let Some((_, until)) = st.border_pulse {
                    if now >= until {
                        st.border_pulse = None;
                        expired = true;
                    }
                }
                if let Some(until) = st.clipboard_empty_until {
                    if now >= until {
                        st.clipboard_empty_until = None;
                        expired = true;
                    }
                }
                if !st.model.has_pending_items() && st.pending_anim_start.take().is_some() {
                    expired = true;
                }

                let pulse_active = st.border_pulse.is_some();
                let pending_active = st.pending_anim_start.is_some();
                let keep = st.guard.visible
                    && (pulse_active || pending_active || st.clipboard_empty_until.is_some());
                let repaint = st.guard.visible && (pulse_active || pending_active || expired);
                (repaint, keep)
            };
            if !keep_running {
                // SAFETY: Kills UI animation timer once no transient feedback remains active.
                unsafe {
                    let _ = KillTimer(hwnd, TIMER_UI_FEEDBACK);
                }
            }
            if need_repaint {
                ctx.renderer.borrow_mut().mark_dirty();
                repaint_if_visible(ctx);
            }
        }
        _ => {}
    }
}

fn handle_worker_results(ctx: &Rc<AppContext>) {
    let mut changed = false;
    let mut size_changed = false;
    let mut thumbs_to_insert: Vec<(String, Vec<u8>)> = Vec::new();
    let visible = {
        let mut st = ctx.state.borrow_mut();
        let results = st
            .worker
            .as_ref()
            .map(MetadataWorker::drain_results)
            .unwrap_or_default();
        let active_epoch = st.guard.clear_epoch;

        for result in results {
            match result {
                WorkerResult::Metadata {
                    normalized_key,
                    clear_epoch,
                    is_dir,
                    size_bytes,
                } => {
                    if clear_epoch == active_epoch
                        && st
                            .model
                            .update_metadata(&normalized_key, is_dir, size_bytes)
                    {
                        changed = true;
                    }
                }
                WorkerResult::Prune {
                    clear_epoch,
                    missing_keys,
                    healed,
                } => {
                    if clear_epoch == active_epoch {
                        for (old_key, new_path) in healed {
                            let new_display_name = new_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .map(str::to_string)
                                .unwrap_or_else(|| new_path.to_string_lossy().into_owned());
                            let new_key = new_path.to_string_lossy().to_lowercase();
                            let new_ext = new_path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("")
                                .to_lowercase();
                            if st.model.heal_item_path(
                                &old_key,
                                new_path,
                                new_display_name,
                                new_key,
                                new_ext,
                            ) {
                                changed = true;
                            }
                        }

                        if !missing_keys.is_empty() {
                            let before = st.model.len();
                            let _ = st.model.prune_missing(|p| {
                                let path_str = p.to_string_lossy();
                                !missing_keys
                                    .iter()
                                    .any(|missing| paths_equal_ci(missing, &path_str))
                            });
                            if st.model.len() != before {
                                st.view_mode = st.view_mode.normalize(st.model.len());
                                changed = true;
                                size_changed = true;
                            }
                        }
                    }
                }
                WorkerResult::Thumbnail {
                    normalized_key,
                    clear_epoch,
                    rgba,
                } => {
                    if clear_epoch == active_epoch
                        && st.settings.thumbnails_enabled
                        && st
                            .model
                            .items()
                            .iter()
                            .any(|item| item.normalized_key == normalized_key)
                    {
                        thumbs_to_insert.push((normalized_key, rgba));
                        changed = true;
                    }
                }
            }
        }

        st.guard.visible
    };

    if !thumbs_to_insert.is_empty() {
        let mut renderer = ctx.renderer.borrow_mut();
        for (key, rgba) in thumbs_to_insert {
            renderer.insert_thumbnail(key, rgba);
        }
    }

    if changed {
        if size_changed {
            refresh_tray_tooltip(ctx);
        }
        ctx.renderer.borrow_mut().mark_dirty();
        if visible {
            if size_changed {
                resize_and_paint_visible(ctx);
            } else {
                repaint_if_visible(ctx);
            }
        }
    }
}

fn handle_dpi_changed(ctx: &Rc<AppContext>, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) {
    let new_dpi = ((wparam.0 & 0xFFFF) as u32).max(96);
    if lparam.0 == 0 {
        return;
    }
    // SAFETY: Valid `RECT` pointer supplied by Win32 `WM_DPICHANGED`.
    let suggested = unsafe { *(lparam.0 as *const RECT) };

    let (win_pos, win_size, visible) = {
        let mut st = ctx.state.borrow_mut();
        st.dpi = new_dpi;
        let card_pos = LayoutEngine::card_origin_from_window(
            st.view_mode,
            PointI {
                x: suggested.left,
                y: suggested.top,
            },
            new_dpi,
        );
        st.pos = card_pos;
        st.settings.last_position = Some(WindowPosition {
            x: card_pos.x,
            y: card_pos.y,
            monitor_dpi: new_dpi,
        });
        let win_pos = LayoutEngine::window_origin(st.view_mode, card_pos, new_dpi);
        let win_size = LayoutEngine::window_size(st.view_mode, new_dpi);
        (win_pos, win_size, st.guard.visible)
    };

    ctx.renderer.borrow_mut().mark_dirty();
    if visible {
        repaint_if_visible(ctx);
        // SAFETY: Applies new DPI size/origin without activating.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                win_pos.x,
                win_pos.y,
                win_size.width,
                win_size.height,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn handle_tray_callback(ctx: &Rc<AppContext>, lparam: LPARAM) {
    let event = (lparam.0 & 0xFFFF) as u32;
    match event {
        x if x == WM_LBUTTONUP || x == WM_LBUTTONDBLCLK => {
            enqueue_command(ctx, DeferredCmd::ToggleVisibility);
        }
        x if x == WM_RBUTTONUP => {
            let menu_info = {
                let st = ctx.state.borrow();
                st.tray.as_ref().map(|_| {
                    (
                        st.guard.visible,
                        st.settings.keep_open,
                        st.settings.shake_enabled,
                        !st.model.is_empty(),
                        st.view_mode.is_docked(),
                    )
                })
            };
            if let Some((visible, keep_open, shake_enabled, has_items, is_docked)) = menu_info {
                let start_with_windows = is_autostart_enabled();
                TrayController::show_context_menu(
                    ctx.hwnd,
                    TrayMenuState {
                        visible,
                        keep_open,
                        shake_enabled,
                        start_with_windows,
                        has_items,
                        is_docked,
                    },
                );
            }
        }
        _ => {}
    }
}

fn handle_menu_command(ctx: &Rc<AppContext>, hwnd: HWND, cmd_id: usize) {
    match cmd_id {
        CMD_TOGGLE_SHELF => enqueue_command(ctx, DeferredCmd::ToggleVisibility),
        CMD_PASTE_CLIPBOARD => enqueue_command(ctx, DeferredCmd::PasteFromClipboard),
        CMD_KEEP_OPEN => toggle_keep_open(ctx),
        CMD_SHAKE_TOGGLE => toggle_shake_enabled(ctx),
        CMD_START_WITH_WINDOWS => toggle_start_with_windows(ctx),
        CMD_CLEAR_SHELF => enqueue_command(ctx, DeferredCmd::ClearAll),
        CMD_CLEAR_TEMP_CACHE => enqueue_command(ctx, DeferredCmd::ClearTempCache),
        CMD_TOGGLE_DOCK => enqueue_command(ctx, DeferredCmd::ToggleDock),
        CMD_RESET_POSITION => enqueue_command(ctx, DeferredCmd::ResetPosition),
        CMD_OPEN_SETTINGS => {
            if let Err(err) = SettingsV1::ensure_file_exists(&ctx.settings_path) {
                log_warn(&format!("Failed creating default settings.json: {err}"));
            }
            TrayController::open_with_shell(hwnd, &ctx.settings_path);
        }
        CMD_RELOAD_SETTINGS => enqueue_command(ctx, DeferredCmd::ReloadSettings),
        CMD_OPEN_TEMP_FOLDER => {
            let _ = std::fs::create_dir_all(&ctx.temp_dir);
            TrayController::open_with_shell(hwnd, &ctx.temp_dir);
        }
        CMD_OPEN_LOGS => {
            let _ = std::fs::create_dir_all(&ctx.logs_dir);
            TrayController::open_with_shell(hwnd, &ctx.logs_dir);
        }
        CMD_EXIT => enqueue_command(ctx, DeferredCmd::Exit),
        _ => {}
    }
}

fn handle_destroy(ctx: &Rc<AppContext>, hwnd: HWND) {
    let (
        keep_open,
        shake_enabled,
        last_position,
        mut mouse_hook,
        mut temp_worker,
        mut worker,
        mut hotkey,
        mut tray,
    ) = {
        let mut st = ctx.state.borrow_mut();
        (
            st.settings.keep_open,
            st.settings.shake_enabled,
            st.settings.last_position,
            st.mouse_hook.take(),
            st.temp_worker.take(),
            st.worker.take(),
            st.hotkey.take(),
            st.tray.take(),
        )
    };
    persist_ui_and_shake_state(&ctx.settings_path, keep_open, shake_enabled, last_position);

    // SAFETY: Revokes OLE drop registration before window destruction completes.
    unsafe {
        let _ = KillTimer(hwnd, TIMER_HIGHLIGHT_EXPIRY);
        let _ = KillTimer(hwnd, TIMER_PRUNE_DELAY);
        let _ = KillTimer(hwnd, TIMER_TEMP_SWEEP);
        let _ = KillTimer(hwnd, TIMER_UI_FEEDBACK);
        let _ = KillTimer(hwnd, TIMER_DOCK_HOVER);
        let _ = RevokeDragDrop(hwnd);
    }

    drop(mouse_hook.take());
    drop(temp_worker.take());
    drop(worker.take());
    if let Some(ref mut hk) = hotkey {
        hk.unregister_all();
    }
    if let Some(ref mut t) = tray {
        t.remove();
    }
    ctx.renderer.borrow_mut().release_buffers();

    // SAFETY: Terminates Win32 message loop cleanly.
    unsafe {
        PostQuitMessage(0);
    }
}

fn enqueue_command(ctx: &Rc<AppContext>, cmd: DeferredCmd) {
    let immediate = ctx.state.borrow_mut().guard.enqueue_or_run(cmd);
    if let Some(action) = immediate {
        execute_command(ctx, action);
    }
}

fn run_deferred_commands(ctx: &Rc<AppContext>, commands: Vec<DeferredCmd>) {
    for cmd in commands {
        execute_command(ctx, cmd);
    }
}

fn execute_command(ctx: &Rc<AppContext>, cmd: DeferredCmd) {
    match cmd {
        DeferredCmd::ToggleVisibility => {
            let visible = ctx.state.borrow().guard.visible;
            if visible {
                hide_shelf(ctx);
            } else {
                show_shelf(ctx, false);
            }
        }
        DeferredCmd::ShowAtCursor => {
            let (visible, is_docked) = {
                let st = ctx.state.borrow();
                (st.guard.visible, st.view_mode.is_docked())
            };
            if visible && is_docked {
                expand_from_dock(ctx);
            } else if visible {
                hide_shelf(ctx);
            } else {
                show_shelf(ctx, true);
            }
        }
        DeferredCmd::ToggleDock => toggle_dock_state(ctx),
        DeferredCmd::ClearAll => {
            let visible = {
                let mut st = ctx.state.borrow_mut();
                st.model.clear();
                st.view_mode = ShelfViewMode::CompactSquare;
                st.pending_anim_start = None;
                st.hovered_target = HitTarget::None;
                st.guard.reconcile_pending = false;
                st.guard.bump_clear_epoch();
                st.guard.visible
            };
            refresh_tray_tooltip(ctx);
            ctx.renderer.borrow_mut().mark_dirty();
            if visible {
                resize_and_paint_visible(ctx);
            }
        }
        DeferredCmd::ResetPosition => handle_reset_position(ctx),
        DeferredCmd::ReloadSettings => reload_settings_from_disk(ctx),
        DeferredCmd::PasteFromClipboard => handle_paste_from_clipboard(ctx),
        DeferredCmd::ClearTempCache => handle_clear_temp_cache(ctx),
        DeferredCmd::Exit => {
            // SAFETY: Triggers WM_DESTROY -> PostQuitMessage(0).
            unsafe {
                let _ = DestroyWindow(ctx.hwnd);
            }
        }
    }
}

fn show_shelf(ctx: &Rc<AppContext>, near_cursor: bool) {
    flush_local_prune_if_needed(ctx);

    let mut cursor = POINT::default();
    // SAFETY: Reads pointer location for monitor/DPI selection.
    unsafe {
        let _ = GetCursorPos(&mut cursor);
    }

    let (win_pos, win_size, arm_feedback) = {
        let mut st = ctx.state.borrow_mut();
        if near_cursor && st.view_mode.is_docked() {
            st.view_mode = st.pre_dock_mode;
        }
        st.dock_hover_armed = false;
        st.view_mode = st.view_mode.normalize(st.model.len());
        let ref_pt = if near_cursor {
            cursor
        } else {
            st.settings
                .last_position
                .map(|p| POINT { x: p.x, y: p.y })
                .unwrap_or(cursor)
        };
        let (mon_dpi, work_area) = monitor_metrics_for_point(ref_pt);
        st.dpi = mon_dpi;
        let card_size = LayoutEngine::card_size(st.view_mode, mon_dpi);
        let pos = if near_cursor {
            LayoutEngine::spawn_position_near_cursor(
                card_size,
                PointI {
                    x: cursor.x,
                    y: cursor.y,
                },
                mon_dpi,
                work_area,
            )
        } else {
            let saved = st
                .settings
                .last_position
                .map(|p| PointI { x: p.x, y: p.y })
                .unwrap_or(st.pos);
            LayoutEngine::clamp_to_work_area(card_size, saved, work_area)
        };

        st.pos = pos;
        st.guard.visible = true;
        if st.model.has_pending_items() {
            st.pending_anim_start.get_or_insert_with(Instant::now);
        }
        let arm = st.border_pulse.is_some()
            || st.clipboard_empty_until.is_some()
            || st.pending_anim_start.is_some();
        let win_pos = LayoutEngine::window_origin(st.view_mode, pos, mon_dpi);
        let win_size = LayoutEngine::window_size(st.view_mode, mon_dpi);
        (win_pos, win_size, arm)
    };

    refresh_tray_tooltip(ctx);
    enqueue_thumbnails_for_items(ctx);
    if arm_feedback {
        arm_timer(ctx.hwnd, TIMER_UI_FEEDBACK, UI_FEEDBACK_TIMER_MS);
    }
    ctx.renderer.borrow_mut().mark_dirty();
    repaint_if_visible(ctx);

    // Zero borrows held during SetWindowPos(..., SWP_NOACTIVATE | SWP_SHOWWINDOW).
    unsafe {
        let _ = SetWindowPos(
            ctx.hwnd,
            HWND_TOPMOST,
            win_pos.x,
            win_pos.y,
            win_size.width,
            win_size.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

fn hide_shelf(ctx: &Rc<AppContext>) {
    // Zero borrows held during ShowWindow(SW_HIDE) and KillTimer.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_UI_FEEDBACK);
        let _ = KillTimer(ctx.hwnd, TIMER_DOCK_HOVER);
        let _ = ShowWindow(ctx.hwnd, SW_HIDE);
    }
    {
        let mut st = ctx.state.borrow_mut();
        st.guard.visible = false;
        st.dock_hover_armed = false;
        st.drop_hover = false;
        st.hovered_target = HitTarget::None;
        st.tracking_mouse_leave = false;
        st.border_pulse = None;
        st.clipboard_empty_until = None;
    }
    refresh_tray_tooltip(ctx);
    ctx.renderer.borrow_mut().release_buffers();
    trim_working_set();
}

fn resize_and_paint_visible(ctx: &Rc<AppContext>) {
    {
        let mut st = ctx.state.borrow_mut();
        st.view_mode = st.view_mode.normalize(st.model.len());
        let size = LayoutEngine::card_size(st.view_mode, st.dpi);
        let (_, work_area) = monitor_metrics_for_point(POINT {
            x: st.pos.x,
            y: st.pos.y,
        });
        st.pos = LayoutEngine::clamp_to_work_area(size, st.pos, work_area);
    }
    ctx.renderer.borrow_mut().mark_dirty();
    repaint_if_visible(ctx);
}

fn repaint_if_visible(ctx: &Rc<AppContext>) {
    loop {
        let Ok(mut renderer) = ctx.renderer.try_borrow_mut() else {
            ctx.repaint_queued.set(true);
            return;
        };

        if !renderer.is_dirty() {
            break;
        }

        let now = Instant::now();
        let snapshot = {
            let st = ctx.state.borrow();
            if !st.guard.visible {
                None
            } else {
                let pending_phase = st
                    .pending_anim_start
                    .map(|start| (now.duration_since(start).as_secs_f32() % 1.2) / 1.2)
                    .unwrap_or(0.0);
                let clipboard_empty = st.clipboard_empty_until.is_some_and(|until| now < until);
                Some((
                    st.model.items().to_vec(),
                    st.model.selected_indices(),
                    st.view_mode,
                    st.model.scroll_offset(),
                    st.settings.keep_open,
                    st.drop_hover,
                    st.hovered_target,
                    st.border_pulse,
                    clipboard_empty,
                    pending_phase,
                    st.model.active_is_copy_only(),
                    st.settings.thumbnails_enabled,
                    st.pos,
                    st.dpi,
                ))
            }
        };

        let Some((
            items,
            selected_indices,
            view_mode,
            scroll_offset,
            keep_open,
            drop_hover,
            hovered_target,
            border_pulse,
            clipboard_empty,
            pending_phase,
            copy_only,
            thumbnails_enabled,
            pos,
            dpi,
        )) = snapshot
        else {
            break;
        };

        // `ctx.state` is NOT borrowed across `paint_if_dirty` (`UpdateLayeredWindow` / `SHGetFileInfoW`).
        let paint_state = PaintState {
            items: &items,
            selected_indices: &selected_indices,
            view_mode,
            scroll_offset,
            keep_open,
            drop_hover,
            hovered_target,
            border_pulse,
            clipboard_empty,
            pending_phase,
            copy_only,
            thumbnails_enabled,
            pos,
            dpi,
            now,
        };
        if let Err(err) = renderer.paint_if_dirty(ctx.hwnd, &paint_state) {
            log_error(&err);
        }

        let font_warn = if !ctx.font_warning_shown.get() {
            renderer.font_warning().map(str::to_string)
        } else {
            None
        };
        drop(renderer);

        if let Some(warn) = font_warn {
            ctx.font_warning_shown.set(true);
            log_error(&warn);
            TrayController::show_warning_balloon_on_hwnd(ctx.hwnd, "Floater Font Error", &warn);
        }

        if !ctx.repaint_queued.replace(false) {
            break;
        }
    }
}

fn handle_paste_from_clipboard(ctx: &Rc<AppContext>) {
    let clip_res = read_clipboard_payload(ctx.hwnd);
    let payload = match clip_res {
        Ok(Some((fmt_name, payload))) => {
            log_info(&format!("Clipboard paste accepted format: {fmt_name}"));
            payload
        }
        Ok(None) => {
            log_info("Clipboard paste ignored: no supported format available");
            let visible = {
                let mut st = ctx.state.borrow_mut();
                st.clipboard_empty_until = Some(Instant::now() + CLIPBOARD_EMPTY_DURATION);
                st.guard.visible
            };
            if visible {
                arm_timer(ctx.hwnd, TIMER_UI_FEEDBACK, UI_FEEDBACK_TIMER_MS);
                ctx.renderer.borrow_mut().mark_dirty();
                repaint_if_visible(ctx);
            }
            return;
        }
        Err(err) => {
            log_warn(&err);
            TrayController::show_warning_balloon_on_hwnd(
                ctx.hwnd,
                "Floater Clipboard Warning",
                &err,
            );
            return;
        }
    };

    let active = handle_inbound_payload(ctx, payload);
    let visible = ctx.state.borrow().guard.visible;
    if active && !visible {
        show_shelf(ctx, true);
    }
}

fn handle_clear_temp_cache(ctx: &Rc<AppContext>) {
    let (removed, visible) = {
        let mut st = ctx.state.borrow_mut();
        let removed = st.model.remove_temp_items();
        st.guard.bump_clear_epoch();
        st.pending_anim_start = None;
        st.view_mode = st.view_mode.normalize(st.model.len());
        if let Some(worker) = st.temp_worker.as_ref() {
            worker.enqueue_clear_all_unlocked();
        }
        (removed, st.guard.visible)
    };

    if removed > 0 {
        refresh_tray_tooltip(ctx);
        ctx.renderer.borrow_mut().mark_dirty();
        if visible {
            resize_and_paint_visible(ctx);
        }
    }
}

fn handle_temp_worker_outcomes(ctx: &Rc<AppContext>) {
    let mut changed = false;
    let mut error_msg: Option<String> = None;

    let visible = {
        let mut st = ctx.state.borrow_mut();
        let outcomes = st
            .temp_worker
            .as_ref()
            .map(TempDropWorker::drain_outcomes)
            .unwrap_or_default();
        let active_epoch = st.guard.clear_epoch;

        for outcome in outcomes {
            match outcome {
                TempJobOutcome::Ready {
                    job_id,
                    clear_epoch,
                    path,
                    size_bytes,
                    normalized_key,
                } => {
                    if clear_epoch == active_epoch
                        && st
                            .model
                            .resolve_pending_image(job_id, path, size_bytes, normalized_key)
                    {
                        changed = true;
                    }
                }
                TempJobOutcome::Failed {
                    job_id,
                    clear_epoch,
                    error,
                } => {
                    if clear_epoch == active_epoch && st.model.fail_pending_image(job_id) {
                        changed = true;
                        error_msg = Some(error);
                    }
                }
            }
        }

        if changed {
            if !st.model.has_pending_items() {
                st.pending_anim_start = None;
            }
            st.view_mode = st.view_mode.normalize(st.model.len());
        }
        st.guard.visible
    };

    if let Some(err) = error_msg {
        TrayController::show_warning_balloon_on_hwnd(ctx.hwnd, "Floater Image Error", &err);
    }

    if changed {
        enqueue_thumbnails_for_items(ctx);
        refresh_tray_tooltip(ctx);
        ctx.renderer.borrow_mut().mark_dirty();
        if visible {
            resize_and_paint_visible(ctx);
        }
    }
}

fn handle_shake_trigger(ctx: &Rc<AppContext>) {
    let (shake_enabled, busy_reason, excluded_apps) = {
        let st = ctx.state.borrow();
        let reason = if st.guard.visible {
            Some("shelf already visible")
        } else if st.guard.is_dragging_out {
            Some("outgoing drag already active")
        } else if st.header_dragging {
            Some("header window move in progress")
        } else {
            None
        };
        (
            st.settings.shake_enabled,
            reason,
            st.settings.excluded_apps.clone(),
        )
    };

    if !shake_enabled {
        return;
    }
    if let Some(reason) = busy_reason {
        log_shake_suppressed(ctx, reason);
        return;
    }
    if is_fullscreen_app_active() {
        log_shake_suppressed(ctx, "fullscreen/presentation application active");
        return;
    }
    if !excluded_apps.is_empty() {
        if let Some(exe) = foreground_exe_lowercase() {
            if excluded_apps.iter().any(|entry| entry == &exe) {
                log_shake_suppressed(ctx, &format!("foreground app '{exe}' is excluded"));
                return;
            }
        }
    }

    show_shelf(ctx, true);
}

fn log_shake_suppressed(ctx: &Rc<AppContext>, reason: &str) {
    let now = Instant::now();
    let mut st = ctx.state.borrow_mut();
    let should_log = st
        .last_shake_suppress_log
        .map(|prev| now.duration_since(prev) >= SHAKE_SUPPRESS_LOG_THROTTLE)
        .unwrap_or(true);
    if should_log {
        st.last_shake_suppress_log = Some(now);
        log_info(&format!("Shake trigger suppressed: {reason}"));
    }
}

fn collect_pinned_temp_paths(model: &ShelfModel, temp_dir: &Path) -> HashSet<PathBuf> {
    let mut pinned: HashSet<PathBuf> = model.active_temp_paths().into_iter().collect();
    for item in model.items() {
        if matches!(
            item.kind,
            ShelfItemKind::VirtualText { .. } | ShelfItemKind::VirtualUrl { .. }
        ) {
            if !item.raw_path.as_os_str().is_empty() {
                pinned.insert(item.raw_path.clone());
            } else if let Some(name) = temp_filename_for_item(&item.kind) {
                pinned.insert(temp_dir.join(name));
            }
        }
    }
    pinned
}

fn materialize_item_path(item: &mut ShelfItem, temp_dir: &Path) -> Result<(PathBuf, bool), String> {
    match &item.kind {
        ShelfItemKind::LocalPath => Ok((item.raw_path.clone(), true)),
        ShelfItemKind::TempFile => Ok((item.raw_path.clone(), false)),
        ShelfItemKind::VirtualText { text, .. } => {
            let (path, _) = write_temp_text(temp_dir, text)?;
            item.raw_path = path.clone();
            Ok((path, false))
        }
        ShelfItemKind::VirtualUrl { url, .. } => {
            let (path, _) = write_temp_url(temp_dir, url)?;
            item.raw_path = path.clone();
            Ok((path, false))
        }
        ShelfItemKind::PendingImage { .. } => {
            Err("Cannot drag while image is still preparing".to_string())
        }
    }
}

fn prepare_outbound_payload(
    model: &mut ShelfModel,
    drag_indices: &[usize],
    temp_dir: &Path,
) -> Result<OutboundDragPayload, String> {
    if drag_indices.len() == 1 {
        let idx = drag_indices[0];
        let item = model
            .items_mut()
            .get_mut(idx)
            .ok_or_else(|| "Selected item is out of bounds".to_string())?;
        match &item.kind {
            ShelfItemKind::VirtualText {
                text,
                mode: TextDragMode::Text,
            } => return Ok(OutboundDragPayload::SingleText(text.clone())),
            ShelfItemKind::VirtualUrl {
                url,
                mode: TextDragMode::Text,
            } => return Ok(OutboundDragPayload::SingleUrl(url.clone())),
            _ => {
                let (path, allow_move) = materialize_item_path(item, temp_dir)?;
                return Ok(OutboundDragPayload::Files {
                    paths: Arc::from(vec![path]),
                    allow_move,
                });
            }
        }
    }

    let mut paths = Vec::with_capacity(drag_indices.len());
    let mut allow_move = true;
    let items = model.items_mut();

    for &idx in drag_indices {
        let item = items
            .get_mut(idx)
            .ok_or_else(|| "Selected item is out of bounds".to_string())?;
        let (path, item_allow_move) = materialize_item_path(item, temp_dir)?;
        allow_move &= item_allow_move;
        paths.push(path);
    }

    Ok(OutboundDragPayload::Files {
        paths: paths.into(),
        allow_move,
    })
}

fn toggle_keep_open(ctx: &Rc<AppContext>) {
    let (visible, keep_open, shake_enabled, last_position) = {
        let mut st = ctx.state.borrow_mut();
        st.settings.keep_open = !st.settings.keep_open;
        (
            st.guard.visible,
            st.settings.keep_open,
            st.settings.shake_enabled,
            st.settings.last_position,
        )
    };
    ctx.renderer.borrow_mut().mark_dirty();
    if visible {
        repaint_if_visible(ctx);
    }
    persist_ui_and_shake_state(&ctx.settings_path, keep_open, shake_enabled, last_position);
}

fn toggle_shake_enabled(ctx: &Rc<AppContext>) {
    let (target_enabled, existing_hook, keep_open, last_position) = {
        let mut st = ctx.state.borrow_mut();
        let next = !st.settings.shake_enabled;
        st.settings.shake_enabled = next;
        let hook = if next { None } else { st.mouse_hook.take() };
        (next, hook, st.settings.keep_open, st.settings.last_position)
    };

    drop(existing_hook);

    if target_enabled {
        let spawn_res = MouseHookThread::spawn(ctx.hwnd, WM_APP_SHAKE_TRIGGER);
        match spawn_res {
            Ok(hook) => {
                ctx.state.borrow_mut().mouse_hook = Some(hook);
            }
            Err(err) => {
                log_warn(&err);
                ctx.state.borrow_mut().settings.shake_enabled = false;
                TrayController::show_warning_balloon_on_hwnd(
                    ctx.hwnd,
                    "Floater Shake Warning",
                    &err,
                );
            }
        }
    }

    let final_shake = ctx.state.borrow().settings.shake_enabled;
    persist_ui_and_shake_state(&ctx.settings_path, keep_open, final_shake, last_position);
    refresh_tray_tooltip(ctx);
}

fn dock_to_edge(ctx: &Rc<AppContext>, edge: floater::core::state::DockEdge) {
    // SAFETY: Cancels any stale hover timer before entering DockedTab state.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_DOCK_HOVER);
    }
    let visible = {
        let mut st = ctx.state.borrow_mut();
        st.dock_hover_armed = false;
        if !st.view_mode.is_docked() {
            st.pre_dock_mode = st.view_mode;
        }
        let card_px = LayoutEngine::card_size(st.view_mode, st.dpi);
        let (_, work_area) = monitor_metrics_for_point(POINT {
            x: st.pos.x + card_px.width / 2,
            y: st.pos.y + card_px.height / 2,
        });
        let tab_mode = ShelfViewMode::DockedTab(edge);
        let tab_px = LayoutEngine::card_size(tab_mode, st.dpi);
        let tab_pos = LayoutEngine::docked_tab_position(edge, tab_px, st.pos, card_px, work_area);
        st.view_mode = tab_mode;
        st.pos = tab_pos;
        st.hovered_target = HitTarget::None;
        st.guard.visible
    };
    ctx.renderer.borrow_mut().mark_dirty();
    if visible {
        repaint_if_visible(ctx);
    }
}

fn expand_from_dock(ctx: &Rc<AppContext>) {
    // SAFETY: Clears one-shot dock hover timer once expanded.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_DOCK_HOVER);
    }
    let (visible, commit_args) = {
        let mut st = ctx.state.borrow_mut();
        st.dock_hover_armed = false;
        let Some(edge) = st.view_mode.dock_edge() else {
            return;
        };
        let tab_px = LayoutEngine::card_size(st.view_mode, st.dpi);
        let (_, work_area) = monitor_metrics_for_point(POINT {
            x: st.pos.x + tab_px.width / 2,
            y: st.pos.y + tab_px.height / 2,
        });
        let target_mode = st.pre_dock_mode.normalize(st.model.len());
        let card_px = LayoutEngine::card_size(target_mode, st.dpi);
        let next_pos =
            LayoutEngine::undocked_card_position(edge, card_px, st.pos, tab_px, work_area);
        st.view_mode = target_mode;
        st.pos = next_pos;
        st.hovered_target = HitTarget::None;
        st.settings.last_position = Some(WindowPosition {
            x: next_pos.x,
            y: next_pos.y,
            monitor_dpi: st.dpi,
        });
        (
            st.guard.visible,
            (
                st.settings.keep_open,
                st.settings.shake_enabled,
                st.settings.last_position,
            ),
        )
    };
    persist_ui_and_shake_state(
        &ctx.settings_path,
        commit_args.0,
        commit_args.1,
        commit_args.2,
    );
    ctx.renderer.borrow_mut().mark_dirty();
    if visible {
        repaint_if_visible(ctx);
    } else {
        show_shelf(ctx, false);
    }
}

fn toggle_dock_state(ctx: &Rc<AppContext>) {
    let dock_target = {
        let st = ctx.state.borrow();
        if st.view_mode.is_docked() {
            None
        } else {
            let card_px = LayoutEngine::card_size(st.view_mode, st.dpi);
            let (_, work_area) = monitor_metrics_for_point(POINT {
                x: st.pos.x + card_px.width / 2,
                y: st.pos.y + card_px.height / 2,
            });
            let mid_x = st.pos.x + card_px.width / 2;
            let work_mid = work_area.left + (work_area.right - work_area.left) / 2;
            let edge = if mid_x <= work_mid {
                floater::core::state::DockEdge::Left
            } else {
                floater::core::state::DockEdge::Right
            };
            Some((edge, st.guard.visible))
        }
    };
    match dock_target {
        None => expand_from_dock(ctx),
        Some((edge, visible)) => {
            dock_to_edge(ctx, edge);
            if !visible {
                show_shelf(ctx, false);
            }
        }
    }
}

fn enqueue_thumbnails_for_items(ctx: &Rc<AppContext>) {
    let jobs: Vec<(PathBuf, String, u64)> = {
        let st = ctx.state.borrow();
        if !st.settings.thumbnails_enabled || !st.guard.visible || st.model.is_empty() {
            return;
        }
        let Ok(renderer) = ctx.renderer.try_borrow() else {
            return;
        };
        let epoch = st.guard.clear_epoch;
        st.model
            .items()
            .iter()
            .filter(|item| {
                !item.is_dir
                    && matches!(
                        item.kind,
                        ShelfItemKind::LocalPath | ShelfItemKind::TempFile
                    )
                    && is_thumbnail_candidate_ext(&item.icon_key.0)
                    && !renderer.has_thumbnail(&item.normalized_key)
            })
            .take(32)
            .map(|item| (item.raw_path.clone(), item.normalized_key.clone(), epoch))
            .collect()
    };
    if jobs.is_empty() {
        return;
    }
    let st = ctx.state.borrow();
    if let Some(worker) = st.worker.as_ref() {
        for (path, key, epoch) in jobs {
            worker.enqueue_thumbnail(path, key, epoch);
        }
    }
}

fn handle_reset_position(ctx: &Rc<AppContext>) {
    // SAFETY: Clears any pending edge-dock timer on position reset.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_DOCK_HOVER);
    }
    let mut cursor = POINT::default();
    // SAFETY: Reads pointer monitor so Reset Shelf Position centers on the active screen.
    unsafe {
        let _ = GetCursorPos(&mut cursor);
    }
    let (mon_dpi, work_area) = monitor_metrics_for_point(cursor);

    let (visible, keep_open, shake_enabled) = {
        let mut st = ctx.state.borrow_mut();
        st.dock_hover_armed = false;
        if st.view_mode.is_docked() {
            st.view_mode = st.pre_dock_mode.normalize(st.model.len());
        }
        let size = LayoutEngine::card_size(st.view_mode, mon_dpi);
        let centered = LayoutEngine::center_in_work_area(size, work_area);
        st.dpi = mon_dpi;
        st.pos = centered;
        st.settings.last_position = None;
        (
            st.guard.visible,
            st.settings.keep_open,
            st.settings.shake_enabled,
        )
    };

    persist_ui_and_shake_state(&ctx.settings_path, keep_open, shake_enabled, None);
    if visible {
        ctx.renderer.borrow_mut().mark_dirty();
        repaint_if_visible(ctx);
    }
}

fn refresh_tray_tooltip(ctx: &Rc<AppContext>) {
    let (tip, mut tray) = {
        let mut st = ctx.state.borrow_mut();
        let tip = format_tray_tooltip(
            &st.settings.hotkey.display_label(),
            &st.settings.paste_hotkey.display_label(),
            st.model.len(),
            st.guard.visible,
            st.settings.shake_enabled,
        );
        (tip, st.tray.take())
    };
    if let Some(ref mut t) = tray {
        t.update_tooltip(tip);
    }
    ctx.state.borrow_mut().tray = tray;
}

fn toggle_start_with_windows(ctx: &Rc<AppContext>) {
    let target = !is_autostart_enabled();
    if let Err(err) = set_autostart_enabled(target) {
        log_warn(&err);
        TrayController::show_warning_balloon_on_hwnd(ctx.hwnd, "Floater Autostart Error", &err);
    }
}

fn reload_settings_from_disk(ctx: &Rc<AppContext>) {
    let outcome = SettingsV1::load_or_default(&ctx.settings_path);
    if let Some(err) = outcome.warning {
        let msg = format!("Settings reload failed (kept active hotkeys): {err}");
        log_warn(&msg);
        TrayController::show_warning_balloon_on_hwnd(ctx.hwnd, "Floater Settings Error", &msg);
        return;
    }

    let (mut hotkey, existing_hook) = {
        let mut st = ctx.state.borrow_mut();
        let hk = st.hotkey.take();
        let hook = if outcome.settings.shake_enabled {
            None
        } else {
            st.mouse_hook.take()
        };
        (hk, hook)
    };
    drop(existing_hook);

    let toggle_res = hotkey
        .as_mut()
        .map(|hk| hk.reload(HOTKEY_ID_TOGGLE, &outcome.settings.hotkey))
        .unwrap_or(Ok(()));
    let paste_res = hotkey
        .as_mut()
        .map(|hk| hk.reload(HOTKEY_ID_PASTE, &outcome.settings.paste_hotkey))
        .unwrap_or(Ok(()));

    let (needs_spawn_hook, undock_now, directwrite_fallback, next_tooltip, mut tray) = {
        let mut st = ctx.state.borrow_mut();
        st.hotkey = hotkey;
        if toggle_res.is_ok() {
            st.settings.hotkey = outcome.settings.hotkey;
        }
        if paste_res.is_ok() {
            st.settings.paste_hotkey = outcome.settings.paste_hotkey;
        }
        st.settings.keep_open = outcome.settings.keep_open;
        st.settings.shake_enabled = outcome.settings.shake_enabled;
        st.settings.edge_docking = outcome.settings.edge_docking;
        st.settings.thumbnails_enabled = outcome.settings.thumbnails_enabled;
        st.settings.directwrite_fallback = outcome.settings.directwrite_fallback;
        st.settings.excluded_apps = outcome.settings.excluded_apps;
        let tip = format_tray_tooltip(
            &st.settings.hotkey.display_label(),
            &st.settings.paste_hotkey.display_label(),
            st.model.len(),
            st.guard.visible,
            st.settings.shake_enabled,
        );
        let tray = st.tray.take();
        (
            st.settings.shake_enabled && st.mouse_hook.is_none(),
            !st.settings.edge_docking && st.view_mode.is_docked(),
            st.settings.directwrite_fallback,
            tip,
            tray,
        )
    };

    if let Some(ref mut t) = tray {
        t.update_tooltip(next_tooltip);
    }
    ctx.state.borrow_mut().tray = tray;
    {
        let mut renderer = ctx.renderer.borrow_mut();
        renderer.set_directwrite_fallback(directwrite_fallback);
        renderer.mark_dirty();
    }

    if needs_spawn_hook {
        match MouseHookThread::spawn(ctx.hwnd, WM_APP_SHAKE_TRIGGER) {
            Ok(hook) => {
                ctx.state.borrow_mut().mouse_hook = Some(hook);
            }
            Err(err) => {
                log_warn(&err);
                TrayController::show_warning_balloon_on_hwnd(
                    ctx.hwnd,
                    "Floater Shake Warning",
                    &err,
                );
            }
        }
    }

    if let Err(err) = toggle_res {
        let msg = format!("Hotkey reload failed (kept previous hotkey): {err}");
        log_warn(&msg);
        TrayController::show_warning_balloon_on_hwnd(ctx.hwnd, "Floater Hotkey Conflict", &msg);
    }
    if let Err(err) = paste_res {
        let msg = format!("Paste hotkey reload failed (kept previous paste hotkey): {err}");
        log_warn(&msg);
        TrayController::show_warning_balloon_on_hwnd(
            ctx.hwnd,
            "Floater Paste Hotkey Conflict",
            &msg,
        );
    }

    if undock_now {
        expand_from_dock(ctx);
    } else {
        enqueue_thumbnails_for_items(ctx);
        if ctx.state.borrow().guard.visible {
            repaint_if_visible(ctx);
        }
    }
}

fn flush_local_prune_if_needed(ctx: &Rc<AppContext>) {
    let updated = {
        let mut st = ctx.state.borrow_mut();
        if !(st.settings.keep_open && st.guard.reconcile_pending) {
            return;
        }
        st.guard.reconcile_pending = false;

        let missing_candidates: Vec<(String, PathBuf, floater::core::model::NtfsFileId)> = st
            .model
            .items()
            .iter()
            .filter_map(|item| {
                let id = item.file_id?;
                if matches!(item.kind, ShelfItemKind::LocalPath)
                    && is_local_fixed_path(&item.raw_path)
                    && !path_exists_no_hydrate(&item.raw_path)
                {
                    Some((item.normalized_key.clone(), item.raw_path.clone(), id))
                } else {
                    None
                }
            })
            .collect();

        let mut healed_any = false;
        for (old_key, old_path, id) in missing_candidates {
            if let Some(new_path) = heal_moved_path_by_id(&old_path, id) {
                let new_display_name = new_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| new_path.to_string_lossy().into_owned());
                let new_key = new_path.to_string_lossy().to_lowercase();
                let new_ext = new_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if st
                    .model
                    .heal_item_path(&old_key, new_path, new_display_name, new_key, new_ext)
                {
                    healed_any = true;
                }
            }
        }

        let pruned = st.model.prune_missing(|p| {
            if is_local_fixed_path(p) {
                path_exists_no_hydrate(p)
            } else {
                true
            }
        });
        if pruned > 0 {
            st.view_mode = st.view_mode.normalize(st.model.len());
        }
        healed_any || pruned > 0
    };

    // SAFETY: Cancels pending delayed prune timer since local validation ran synchronously.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_PRUNE_DELAY);
    }
    if updated {
        refresh_tray_tooltip(ctx);
        ctx.renderer.borrow_mut().mark_dirty();
    }
}

fn persist_ui_and_shake_state(
    path: &Path,
    keep_open: bool,
    shake_enabled: bool,
    last_position: Option<WindowPosition>,
) {
    match SettingsV1::save_merged_ui_and_shake_state(path, keep_open, shake_enabled, last_position)
    {
        Ok(SaveOutcome::Saved) => {}
        Ok(SaveOutcome::AbortedInvalidDiskFile(err)) => {
            log_warn(&format!(
                "Skipped settings save to preserve invalid settings.json: {err}"
            ));
        }
        Err(err) => {
            log_error(&format!("Failed writing settings.json: {err}"));
        }
    }
}

fn monitor_metrics_for_point(pt: POINT) -> (u32, WorkArea) {
    // SAFETY: Queries monitor DPI and rcWork containing `pt` (falling back to nearest monitor).
    unsafe {
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut dpi_x = 96u32;
        let mut dpi_y = 96u32;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);

        let mut mi = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            WorkArea {
                left: mi.rcWork.left,
                top: mi.rcWork.top,
                right: mi.rcWork.right,
                bottom: mi.rcWork.bottom,
            }
        } else {
            WorkArea {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        };

        (dpi_x.max(96), work)
    }
}

fn arm_timer(hwnd: HWND, id: usize, ms: u32) {
    // SAFETY: Associates standard Win32 timer ID with `hwnd`.
    unsafe {
        let _ = SetTimer(hwnd, id, ms, None);
    }
}
