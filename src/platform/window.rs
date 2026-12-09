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
    DragDetect, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetWindowLongPtrW, KillTimer,
    PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, UnregisterClassW, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HICON,
    HWND_TOPMOST, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE,
    WM_APP, WM_CAPTURECHANGED, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_HOTKEY, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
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
    is_local_fixed_path, normalize_path, path_exists_no_hydrate, paths_equal_ci,
    query_file_metadata, MetadataWorker, WorkerResult,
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
    CMD_TOGGLE_SHELF,
};
use crate::platform::{logs_dir_path, settings_file_path, temp_drop_dir_path, to_wide_null};
use crate::render::{PaintState, Renderer};

const WM_APP_TRAY_CALLBACK: u32 = WM_APP + 1;
const WM_APP_METADATA_DONE: u32 = WM_APP + 2;
const WM_APP_PRUNE_DONE: u32 = WM_APP + 3;
const WM_APP_TEMP_READY: u32 = WM_APP + 4;
const WM_APP_SHAKE_TRIGGER: u32 = WM_APP + 5;

const TIMER_HIGHLIGHT_EXPIRY: usize = 1;
const TIMER_PRUNE_DELAY: usize = 2;
const TIMER_TEMP_SWEEP: usize = 3;
const TIMER_UI_FEEDBACK: usize = 4;
const HIGHLIGHT_TIMER_MS: u32 = 100;
const PRUNE_DELAY_MS: u32 = 300;
const TEMP_SWEEP_INTERVAL_MS: u32 = 3_600_000;
const UI_FEEDBACK_TIMER_MS: u32 = 40;
const CLIPBOARD_EMPTY_DURATION: Duration = Duration::from_millis(1200);
const SHAKE_SUPPRESS_LOG_THROTTLE: Duration = Duration::from_secs(5);

/// Pure in-memory mutable STA UI state; never borrowed across synchronous Win32/COM calls.
pub struct AppState {
    pub model: ShelfModel,
    pub guard: OutgoingDragGuard,
    pub settings: SettingsV1,
    pub view_mode: ShelfViewMode,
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
        let init_size = LayoutEngine::card_size(ShelfViewMode::CompactSquare, init_dpi);

        // SAFETY: Creates hidden WS_POPUP layered topmost non-activating tool window.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                PCWSTR(class_wide.as_ptr()),
                w!("Floater"),
                WS_POPUP,
                init_pos.x,
                init_pos.y,
                init_size.width,
                init_size.height,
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

        let worker = MetadataWorker::spawn(hwnd, WM_APP_METADATA_DONE, WM_APP_PRUNE_DONE);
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
    let visible = {
        let mut st = ctx.state.borrow_mut();
        if st.drop_hover == hover {
            return;
        }
        st.drop_hover = hover;
        st.guard.visible
    };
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

                    let (is_dir, size_bytes) = if is_local_fixed_path(&normalized) {
                        query_file_metadata(&normalized).unwrap_or((false, None))
                    } else {
                        remote_jobs.push((normalized.clone(), norm_key.clone(), epoch));
                        (false, None)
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
        WM_APP_METADATA_DONE | WM_APP_PRUNE_DONE => {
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
        LayoutEngine::hit_test(x, y, current_layout_query(&st))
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
        HitTarget::ListBody => {
            start_list_drag(ctx, hwnd);
        }
        HitTarget::None => {}
    }
}

fn handle_mouse_move(ctx: &Rc<AppContext>, hwnd: HWND, lparam: LPARAM) {
    let x = ((lparam.0 & 0xFFFF) as i16) as f32;
    let y = (((lparam.0 >> 16) & 0xFFFF) as i16) as f32;

    let (dragging_pos, hover_update) = {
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
            (Some(next), None)
        } else {
            let need_track = !st.tracking_mouse_leave;
            if need_track {
                st.tracking_mouse_leave = true;
            }
            let next_target = LayoutEngine::hit_test(x, y, current_layout_query(&st));
            let changed = st.hovered_target != next_target;
            if changed {
                st.hovered_target = next_target;
            }
            (None, Some((need_track, changed, st.guard.visible)))
        }
    };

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
    let (changed, visible) = {
        let mut st = ctx.state.borrow_mut();
        st.tracking_mouse_leave = false;
        if st.hovered_target != HitTarget::None {
            st.hovered_target = HitTarget::None;
            (true, st.guard.visible)
        } else {
            (false, st.guard.visible)
        }
    };

    if changed && visible {
        ctx.renderer.borrow_mut().mark_dirty();
        repaint_if_visible(ctx);
    }
}

fn handle_capture_changed(ctx: &Rc<AppContext>) {
    let commit_args = {
        let mut st = ctx.state.borrow_mut();
        if !st.header_dragging {
            return;
        }
        st.header_dragging = false;
        (
            st.settings.keep_open,
            st.settings.shake_enabled,
            st.settings.last_position,
        )
    };
    persist_ui_and_shake_state(
        &ctx.settings_path,
        commit_args.0,
        commit_args.1,
        commit_args.2,
    );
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

fn start_list_drag(ctx: &Rc<AppContext>, hwnd: HWND) {
    let pending_blocked = {
        let mut st = ctx.state.borrow_mut();
        if st.model.is_empty() || st.guard.is_dragging_out {
            return;
        }
        if st.model.has_pending_items() {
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

    let mut screen_pt = POINT::default();
    // SAFETY: Standard Win32 drag-threshold detection before entering OLE modal loop.
    let started = unsafe {
        let _ = GetCursorPos(&mut screen_pt);
        DragDetect(hwnd, screen_pt).as_bool()
    };

    if !started {
        let deferred = ctx.state.borrow_mut().guard.end_outgoing_drag();
        run_deferred_commands(ctx, deferred);
        return;
    }

    flush_local_prune_if_needed(ctx);

    let prepared = {
        let mut st = ctx.state.borrow_mut();
        if st.model.is_empty() {
            let deferred = st.guard.end_outgoing_drag();
            drop(st);
            run_deferred_commands(ctx, deferred);
            return;
        }
        prepare_outbound_payload(&mut st.model, &ctx.temp_dir).map(|payload| {
            let items = st.model.items().to_vec();
            (items, payload, st.dpi)
        })
    };

    let (items_snapshot, payload, dpi) = match prepared {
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

    let preview = ctx
        .renderer
        .borrow_mut()
        .render_drag_preview(&items_snapshot, dpi);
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

    let (keep_open, hide_now, arm_prune_timer, deferred) = {
        let mut st = ctx.state.borrow_mut();
        let deferred = st.guard.end_outgoing_drag();
        let keep_open = st.settings.keep_open;

        match outcome {
            DragOutcome::Cancelled => (keep_open, false, false, deferred),
            DragOutcome::DroppedCopy | DragOutcome::DroppedMove if !keep_open => {
                st.model.clear();
                st.view_mode = ShelfViewMode::CompactSquare;
                st.pending_anim_start = None;
                st.guard.reconcile_pending = false;
                st.guard.bump_clear_epoch();
                (false, true, false, deferred)
            }
            DragOutcome::DroppedMove => {
                st.guard.reconcile_pending = true;
                (true, false, true, deferred)
            }
            DragOutcome::DroppedCopy => (true, false, false, deferred),
        }
    };

    if hide_now {
        ctx.renderer.borrow_mut().mark_dirty();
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
            let entries: Vec<(String, PathBuf)> = st
                .model
                .items()
                .iter()
                .filter(|i| matches!(i.kind, ShelfItemKind::LocalPath | ShelfItemKind::TempFile))
                .map(|i| (i.normalized_key.clone(), i.raw_path.clone()))
                .collect();
            let epoch = st.guard.clear_epoch;
            if let Some(worker) = st.worker.as_ref() {
                worker.enqueue_prune(entries, epoch);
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
                } => {
                    if clear_epoch == active_epoch && !missing_keys.is_empty() {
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
        }

        st.guard.visible
    };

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

    let (pos, size, visible) = {
        let mut st = ctx.state.borrow_mut();
        st.dpi = new_dpi;
        st.pos = PointI {
            x: suggested.left,
            y: suggested.top,
        };
        st.settings.last_position = Some(WindowPosition {
            x: st.pos.x,
            y: st.pos.y,
            monitor_dpi: new_dpi,
        });
        let size = LayoutEngine::card_size(st.view_mode, new_dpi);
        (st.pos, size, st.guard.visible)
    };

    ctx.renderer.borrow_mut().mark_dirty();
    if visible {
        repaint_if_visible(ctx);
        // SAFETY: Applies new DPI size/origin without activating.
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                pos.x,
                pos.y,
                size.width,
                size.height,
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
                    )
                })
            };
            if let Some((visible, keep_open, shake_enabled, has_items)) = menu_info {
                let start_with_windows = is_autostart_enabled();
                TrayController::show_context_menu(
                    ctx.hwnd,
                    TrayMenuState {
                        visible,
                        keep_open,
                        shake_enabled,
                        start_with_windows,
                        has_items,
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
            let visible = ctx.state.borrow().guard.visible;
            if visible {
                hide_shelf(ctx);
            } else {
                show_shelf(ctx, true);
            }
        }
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

    let (pos, size, arm_feedback) = {
        let mut st = ctx.state.borrow_mut();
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
        let size = LayoutEngine::card_size(st.view_mode, mon_dpi);
        let pos = if near_cursor {
            LayoutEngine::spawn_position_near_cursor(
                size,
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
            LayoutEngine::clamp_to_work_area(size, saved, work_area)
        };

        st.pos = pos;
        st.guard.visible = true;
        if st.model.has_pending_items() {
            st.pending_anim_start.get_or_insert_with(Instant::now);
        }
        let arm = st.border_pulse.is_some()
            || st.clipboard_empty_until.is_some()
            || st.pending_anim_start.is_some();
        (pos, size, arm)
    };

    refresh_tray_tooltip(ctx);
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
            pos.x,
            pos.y,
            size.width,
            size.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

fn hide_shelf(ctx: &Rc<AppContext>) {
    // Zero borrows held during ShowWindow(SW_HIDE) and KillTimer.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_UI_FEEDBACK);
        let _ = ShowWindow(ctx.hwnd, SW_HIDE);
    }
    {
        let mut st = ctx.state.borrow_mut();
        st.guard.visible = false;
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
                    st.view_mode,
                    st.model.scroll_offset(),
                    st.settings.keep_open,
                    st.drop_hover,
                    st.hovered_target,
                    st.border_pulse,
                    clipboard_empty,
                    pending_phase,
                    st.model.is_copy_only_batch(),
                    st.pos,
                    st.dpi,
                ))
            }
        };

        let Some((
            items,
            view_mode,
            scroll_offset,
            keep_open,
            drop_hover,
            hovered_target,
            border_pulse,
            clipboard_empty,
            pending_phase,
            copy_only,
            pos,
            dpi,
        )) = snapshot
        else {
            break;
        };

        // `ctx.state` is NOT borrowed across `paint_if_dirty` (`UpdateLayeredWindow` / `SHGetFileInfoW`).
        let paint_state = PaintState {
            items: &items,
            view_mode,
            scroll_offset,
            keep_open,
            drop_hover,
            hovered_target,
            border_pulse,
            clipboard_empty,
            pending_phase,
            copy_only,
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

fn prepare_outbound_payload(
    model: &mut ShelfModel,
    temp_dir: &Path,
) -> Result<OutboundDragPayload, String> {
    if model.len() == 1 {
        let item = &mut model.items_mut()[0];
        match &item.kind {
            ShelfItemKind::VirtualText {
                text,
                mode: TextDragMode::Text,
            } => return Ok(OutboundDragPayload::SingleText(text.clone())),
            ShelfItemKind::VirtualUrl {
                url,
                mode: TextDragMode::Text,
            } => return Ok(OutboundDragPayload::SingleUrl(url.clone())),
            ShelfItemKind::VirtualText {
                text,
                mode: TextDragMode::File,
            } => {
                let (path, _) = write_temp_text(temp_dir, text)?;
                item.raw_path = path.clone();
                return Ok(OutboundDragPayload::Files {
                    paths: Arc::from(vec![path]),
                    allow_move: false,
                });
            }
            ShelfItemKind::VirtualUrl {
                url,
                mode: TextDragMode::File,
            } => {
                let (path, _) = write_temp_url(temp_dir, url)?;
                item.raw_path = path.clone();
                return Ok(OutboundDragPayload::Files {
                    paths: Arc::from(vec![path]),
                    allow_move: false,
                });
            }
            ShelfItemKind::LocalPath => {
                return Ok(OutboundDragPayload::Files {
                    paths: Arc::from(vec![item.raw_path.clone()]),
                    allow_move: true,
                });
            }
            ShelfItemKind::TempFile | ShelfItemKind::PendingImage { .. } => {
                return Ok(OutboundDragPayload::Files {
                    paths: Arc::from(vec![item.raw_path.clone()]),
                    allow_move: false,
                });
            }
        }
    }

    let mut paths = Vec::with_capacity(model.len());
    let mut allow_move = true;

    for item in model.items_mut() {
        match &item.kind {
            ShelfItemKind::LocalPath => {
                paths.push(item.raw_path.clone());
            }
            ShelfItemKind::TempFile => {
                allow_move = false;
                paths.push(item.raw_path.clone());
            }
            ShelfItemKind::VirtualText { text, .. } => {
                allow_move = false;
                let (path, _) = write_temp_text(temp_dir, text)?;
                item.raw_path = path.clone();
                paths.push(path);
            }
            ShelfItemKind::VirtualUrl { url, .. } => {
                allow_move = false;
                let (path, _) = write_temp_url(temp_dir, url)?;
                item.raw_path = path.clone();
                paths.push(path);
            }
            ShelfItemKind::PendingImage { .. } => {
                return Err("Cannot drag while image is still preparing".to_string());
            }
        }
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

fn handle_reset_position(ctx: &Rc<AppContext>) {
    let mut cursor = POINT::default();
    // SAFETY: Reads pointer monitor so Reset Shelf Position centers on the active screen.
    unsafe {
        let _ = GetCursorPos(&mut cursor);
    }
    let (mon_dpi, work_area) = monitor_metrics_for_point(cursor);

    let (visible, keep_open, shake_enabled) = {
        let mut st = ctx.state.borrow_mut();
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

    let (needs_spawn_hook, next_tooltip, mut tray) = {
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
            tip,
            tray,
        )
    };

    if let Some(ref mut t) = tray {
        t.update_tooltip(next_tooltip);
    }
    ctx.state.borrow_mut().tray = tray;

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

    ctx.renderer.borrow_mut().mark_dirty();
    if ctx.state.borrow().guard.visible {
        repaint_if_visible(ctx);
    }
}

fn flush_local_prune_if_needed(ctx: &Rc<AppContext>) {
    let should_kill_timer = {
        let mut st = ctx.state.borrow_mut();
        if !(st.settings.keep_open && st.guard.reconcile_pending) {
            return;
        }
        st.guard.reconcile_pending = false;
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
        pruned > 0
    };

    // SAFETY: Cancels pending delayed prune timer since local validation ran synchronously.
    unsafe {
        let _ = KillTimer(ctx.hwnd, TIMER_PRUNE_DELAY);
    }
    if should_kill_timer {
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
