use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_ACCEPTS_NOTIFICATIONS};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    PeekMessageW, PostMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage,
    UnhookWindowsHookEx, HC_ACTION, HHOOK, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, WH_MOUSE_LL,
    WM_MOUSEMOVE, WM_QUIT,
};

use crate::platform::lifecycle::log_info;

const SHAKE_WINDOW_MS: u32 = 450;
const SHAKE_COOLDOWN_MS: u32 = 1500;
const SHAKE_REVERSALS_REQUIRED: u8 = 3;
const SHAKE_MIN_LEG_LOGICAL_PX: i64 = 120;
const LLMHF_INJECTED_FLAG: u32 = 1;

static TARGET_HWND: AtomicUsize = AtomicUsize::new(0);
static SHAKE_MSG_ID: AtomicU32 = AtomicU32::new(0);
static CACHED_SYSTEM_DPI: AtomicU32 = AtomicU32::new(96);

thread_local! {
    static HOOK_DETECTOR: Cell<ShakeDetector> = const { Cell::new(ShakeDetector::new()) };
}

/// Pure-Rust DPI-scaled reversal kinematic detector used inside `WH_MOUSE_LL` and unit tests.
#[derive(Debug, Clone, Copy, Default)]
struct ShakeDetector {
    has_anchor: bool,
    last_x: i32,
    last_y: i32,
    dir_x: i8,
    dir_y: i8,
    leg_x: i64,
    leg_y: i64,
    rev_x: i64,
    rev_y: i64,
    reversals: u8,
    first_reversal_ms: u32,
    last_move_ms: u32,
    in_cooldown: bool,
    last_trigger_ms: u32,
}

impl ShakeDetector {
    const fn new() -> Self {
        Self {
            has_anchor: false,
            last_x: 0,
            last_y: 0,
            dir_x: 0,
            dir_y: 0,
            leg_x: 0,
            leg_y: 0,
            rev_x: 0,
            rev_y: 0,
            reversals: 0,
            first_reversal_ms: 0,
            last_move_ms: 0,
            in_cooldown: false,
            last_trigger_ms: 0,
        }
    }

    fn reset(&mut self) {
        let in_cooldown = self.in_cooldown;
        let last_trigger_ms = self.last_trigger_ms;
        *self = Self::new();
        self.in_cooldown = in_cooldown;
        self.last_trigger_ms = last_trigger_ms;
    }

    fn reset_streak(&mut self) {
        self.dir_x = 0;
        self.dir_y = 0;
        self.leg_x = 0;
        self.leg_y = 0;
        self.rev_x = 0;
        self.rev_y = 0;
        self.reversals = 0;
        self.first_reversal_ms = 0;
    }

    fn on_move(&mut self, x: i32, y: i32, time_ms: u32, dpi: u32) -> bool {
        if self.in_cooldown {
            if time_ms.wrapping_sub(self.last_trigger_ms) < SHAKE_COOLDOWN_MS {
                self.last_x = x;
                self.last_y = y;
                self.last_move_ms = time_ms;
                return false;
            }
            self.in_cooldown = false;
            self.reset_streak();
            self.has_anchor = true;
            self.last_x = x;
            self.last_y = y;
            self.last_move_ms = time_ms;
            return false;
        }

        if !self.has_anchor {
            self.has_anchor = true;
            self.last_x = x;
            self.last_y = y;
            self.last_move_ms = time_ms;
            return false;
        }

        if time_ms.wrapping_sub(self.last_move_ms) > SHAKE_WINDOW_MS
            || (self.reversals > 0
                && time_ms.wrapping_sub(self.first_reversal_ms) > SHAKE_WINDOW_MS)
        {
            self.reset_streak();
        }

        let dx = i64::from(x) - i64::from(self.last_x);
        let dy = i64::from(y) - i64::from(self.last_y);
        self.last_x = x;
        self.last_y = y;
        self.last_move_ms = time_ms;

        let min_leg = (SHAKE_MIN_LEG_LOGICAL_PX * i64::from(dpi.max(96))) / 96;
        let mut flipped = update_axis(
            &mut self.dir_x,
            &mut self.leg_x,
            &mut self.rev_x,
            dx,
            min_leg,
        );
        flipped |= update_axis(
            &mut self.dir_y,
            &mut self.leg_y,
            &mut self.rev_y,
            dy,
            min_leg,
        );

        if flipped {
            if self.reversals == 0 {
                self.first_reversal_ms = time_ms;
            }
            self.reversals = self.reversals.saturating_add(1);
            if self.reversals >= SHAKE_REVERSALS_REQUIRED {
                self.in_cooldown = true;
                self.last_trigger_ms = time_ms;
                self.reset_streak();
                return true;
            }
        }

        false
    }
}

fn update_axis(dir: &mut i8, leg: &mut i64, rev: &mut i64, delta: i64, min_leg: i64) -> bool {
    if delta == 0 {
        return false;
    }

    if *dir == 0 {
        *leg += delta;
        if leg.abs() >= min_leg {
            *dir = if *leg > 0 { 1 } else { -1 };
            *leg = 0;
            *rev = 0;
        }
        return false;
    }

    let aligned = delta * i64::from(*dir);
    if aligned < 0 {
        *rev += delta.abs();
        if *rev >= min_leg {
            *dir = -*dir;
            *rev = 0;
            return true;
        }
    } else {
        *rev = rev.saturating_sub(delta.abs());
    }

    false
}

/// Dedicated `WH_MOUSE_LL` message-pump thread spawned dynamically while `shake_enabled == true`.
pub struct MouseHookThread {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl MouseHookThread {
    pub fn spawn(hwnd: HWND, msg_shake_trigger: u32) -> Result<Self, String> {
        // SAFETY: Read-only system DPI baseline cached for fast physical->logical scaling in hook.
        let sys_dpi = unsafe { GetDpiForSystem() }.max(96);
        CACHED_SYSTEM_DPI.store(sys_dpi, Ordering::Release);
        SHAKE_MSG_ID.store(msg_shake_trigger, Ordering::Release);
        TARGET_HWND.store(hwnd.0 as usize, Ordering::Release);

        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(1);

        let join = thread::spawn(move || {
            // SAFETY: Dedicated WH_MOUSE_LL thread with its own Win32 message queue and clean unhook.
            unsafe {
                let mut msg = MSG::default();
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let tid = GetCurrentThreadId();

                let hhook: HHOOK =
                    match SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) {
                        Ok(hook) => hook,
                        Err(err) => {
                            let _ = ready_tx
                                .send(Err(format!("SetWindowsHookExW(WH_MOUSE_LL) failed: {err}")));
                            return;
                        }
                    };

                let _ = ready_tx.send(Ok(tid));
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                let _ = UnhookWindowsHookEx(hhook);
            }
        });

        match ready_rx.recv() {
            Ok(Ok(thread_id)) => {
                log_info("WH_MOUSE_LL cursor shake hook registered");
                Ok(Self {
                    thread_id,
                    join: Some(join),
                })
            }
            Ok(Err(err)) => {
                TARGET_HWND.store(0, Ordering::Release);
                let _ = join.join();
                Err(err)
            }
            Err(_) => {
                TARGET_HWND.store(0, Ordering::Release);
                let _ = join.join();
                Err("MouseHookThread failed before initialization completed".to_string())
            }
        }
    }
}

impl Drop for MouseHookThread {
    fn drop(&mut self) {
        TARGET_HWND.store(0, Ordering::Release);
        if self.thread_id != 0 {
            // SAFETY: Wakes the hook thread's GetMessageW loop cleanly via WM_QUIT.
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
            log_info("WH_MOUSE_LL cursor shake hook unregistered");
        }
    }
}

unsafe extern "system" fn low_level_mouse_proc(
    ncode: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if ncode == HC_ACTION as i32 && wparam.0 as u32 == WM_MOUSEMOVE && lparam.0 != 0 {
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let lbutton_down = (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0;

        if (info.flags & LLMHF_INJECTED_FLAG) == 0 && lbutton_down {
            let dpi = CACHED_SYSTEM_DPI.load(Ordering::Relaxed);
            let triggered = HOOK_DETECTOR.with(|cell| {
                let mut det = cell.get();
                let res = det.on_move(info.pt.x, info.pt.y, info.time, dpi);
                cell.set(det);
                res
            });

            if triggered {
                let hwnd_raw = TARGET_HWND.load(Ordering::Acquire);
                let msg_id = SHAKE_MSG_ID.load(Ordering::Relaxed);
                if hwnd_raw != 0 && msg_id != 0 {
                    let _ =
                        PostMessageW(HWND(hwnd_raw as *mut c_void), msg_id, WPARAM(0), LPARAM(0));
                }
            }
        } else {
            HOOK_DETECTOR.with(|cell| {
                let mut det = cell.get();
                if det.has_anchor || det.reversals > 0 || det.dir_x != 0 || det.dir_y != 0 {
                    det.reset();
                    cell.set(det);
                }
            });
        }
    }

    CallNextHookEx(None, ncode, wparam, lparam)
}

/// Evaluates on the main STA thread whether a fullscreen/presentation/D3D app is active.
pub fn is_fullscreen_app_active() -> bool {
    // SAFETY: Standard Shell query returning QUNS_* enum on the main UI thread.
    match unsafe { SHQueryUserNotificationState() } {
        Ok(state) => state != QUNS_ACCEPTS_NOTIFICATIONS,
        Err(_) => false,
    }
}

struct ProcessHandleGuard(HANDLE);

impl Drop for ProcessHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Single owned process handle opened with PROCESS_QUERY_LIMITED_INFORMATION.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Queries the foreground window executable basename in lowercase (`None` on UIPI access denied).
pub fn foreground_exe_lowercase() -> Option<String> {
    // SAFETY: Standard Win32 foreground PID lookup + limited-info query; fails open cleanly.
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return None;
        };
        let _guard = ProcessHandleGuard(handle);

        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_err()
        {
            return None;
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/'])
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shake_detector_triggers_on_three_reversals_respects_window_cooldown_and_wraparound() {
        let mut det = ShakeDetector::new();

        // Straight drag does not trigger.
        for i in 0..10 {
            assert!(!det.on_move(i * 150, 100, (i as u32) * 30, 96));
        }

        // Start shaking near u32::MAX to verify wrapping_sub handling across rollover.
        let mut det = ShakeDetector::new();
        let t0 = u32::MAX - 200;
        assert!(!det.on_move(0, 0, t0, 96));
        assert!(!det.on_move(140, 0, t0.wrapping_add(40), 96)); // leg +1
        assert!(!det.on_move(0, 0, t0.wrapping_add(90), 96)); // rev 1
        assert!(!det.on_move(140, 0, t0.wrapping_add(140), 96)); // rev 2
                                                                 // Triggers on 3rd reversal after wraparound!
        assert!(det.on_move(0, 0, t0.wrapping_add(250), 96));

        // Inside 1500 ms cooldown must not trigger again.
        assert!(!det.on_move(150, 0, t0.wrapping_add(300), 96));
        assert!(!det.on_move(0, 0, t0.wrapping_add(350), 96));
        assert!(!det.on_move(150, 0, t0.wrapping_add(400), 96));
        assert!(!det.on_move(0, 0, t0.wrapping_add(450), 96));

        // After cooldown expires (>= 1500 ms), shake works again cleanly.
        let t_after = t0.wrapping_add(1900);
        assert!(!det.on_move(0, 0, t_after, 96));
        assert!(!det.on_move(150, 0, t_after.wrapping_add(40), 96));
        assert!(!det.on_move(0, 0, t_after.wrapping_add(90), 96));
        assert!(!det.on_move(150, 0, t_after.wrapping_add(140), 96));
        assert!(det.on_move(0, 0, t_after.wrapping_add(200), 96));
    }

    #[test]
    fn shake_detector_scales_threshold_by_dpi_and_resets_after_450ms_window() {
        let mut det = ShakeDetector::new();
        // At 192 DPI (2x), 120 logical px requires 240 physical px per leg.
        assert!(!det.on_move(0, 0, 100, 192));
        assert!(!det.on_move(150, 0, 150, 192));
        assert!(!det.on_move(0, 0, 200, 192));
        assert!(!det.on_move(150, 0, 250, 192));
        assert!(!det.on_move(0, 0, 300, 192));

        // Slow drags spanning > 450 ms between first reversal and 3rd reversal reset cleanly.
        let mut slow = ShakeDetector::new();
        assert!(!slow.on_move(0, 0, 100, 96));
        assert!(!slow.on_move(140, 0, 150, 96));
        assert!(!slow.on_move(0, 0, 200, 96)); // rev 1 at t=200
        assert!(!slow.on_move(140, 0, 250, 96)); // rev 2 at t=250
                                                 // Next sample arrives at t=700 (500ms after first_reversal_ms=200 -> window expired).
        assert!(!slow.on_move(0, 0, 700, 96));
    }
}
