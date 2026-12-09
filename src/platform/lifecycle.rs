use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW};

pub const WINDOW_CLASS_NAME: &str = "FloaterShelfWindow";
pub const WAKE_MESSAGE_NAME: &str = "FloaterWakeExisting";
const MUTEX_NAME: PCWSTR = w!("Local\\FloaterSingleInstance");
const MAX_LOG_FILE_BYTES: u64 = 512 * 1024;

static LOGGER: OnceLock<Mutex<RotatingLogger>> = OnceLock::new();

/// Owns the named single-instance mutex until application exit.
pub struct SingleInstanceMutex {
    handle: HANDLE,
}

impl SingleInstanceMutex {
    /// Acquires `Local\FloaterSingleInstance`. If another instance already holds it,
    /// wakes the existing `FloaterShelfWindow` and returns `Ok(None)`.
    pub fn acquire_or_wake_existing() -> Result<Option<Self>, String> {
        // SAFETY: Valid static mutex name; handle ownership is managed explicitly below and in Drop.
        unsafe {
            let handle = CreateMutexW(None, false, MUTEX_NAME)
                .map_err(|err| format!("CreateMutexW failed: {err}"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let wake_msg = RegisterWindowMessageW(w!("FloaterWakeExisting"));
                if wake_msg != 0 {
                    if let Ok(existing_hwnd) = FindWindowW(w!("FloaterShelfWindow"), PCWSTR::null())
                    {
                        let _ = PostMessageW(existing_hwnd, wake_msg, WPARAM(0), LPARAM(0));
                    }
                }
                let _ = CloseHandle(handle);
                return Ok(None);
            }
            Ok(Some(Self { handle }))
        }
    }
}

impl Drop for SingleInstanceMutex {
    fn drop(&mut self) {
        if !self.handle.is_invalid() {
            // SAFETY: Single owned mutex handle created in `acquire_or_wake_existing`.
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

struct RotatingLogger {
    primary_path: PathBuf,
    backup_path: PathBuf,
    file: Option<File>,
    written_bytes: u64,
}

impl RotatingLogger {
    fn new(log_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&log_dir);
        let primary_path = log_dir.join("floater.log");
        let backup_path = log_dir.join("floater.log.1");
        let existing_len = fs::metadata(&primary_path).map(|m| m.len()).unwrap_or(0);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&primary_path)
            .ok();

        Self {
            primary_path,
            backup_path,
            file,
            written_bytes: existing_len,
        }
    }

    fn write_line(&mut self, level: &str, message: &str) {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let line = format!("[{now_secs}] [{level}] {message}\n");
        let line_len = line.len() as u64;

        if self.written_bytes + line_len > MAX_LOG_FILE_BYTES {
            self.rotate();
        }

        if let Some(file) = self.file.as_mut() {
            if file.write_all(line.as_bytes()).is_ok() {
                let _ = file.flush();
                self.written_bytes += line_len;
            }
        }
    }

    fn rotate(&mut self) {
        self.file = None;
        let _ = fs::remove_file(&self.backup_path);
        let _ = fs::rename(&self.primary_path, &self.backup_path);
        self.file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.primary_path)
            .ok();
        self.written_bytes = 0;
    }
}

/// Initializes rotating size-capped log files and installs a panic crash writer.
pub struct Diagnostics;

impl Diagnostics {
    pub fn init(log_dir: PathBuf) {
        let _ = LOGGER.get_or_init(|| Mutex::new(RotatingLogger::new(log_dir)));

        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            // SAFETY: Read-only Win32 thread-local error query for crash diagnostics.
            let last_err = unsafe { GetLastError().0 };
            let loc = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown>".to_string());
            let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
                (*s).to_string()
            } else if let Some(s) = info.payload().downcast_ref::<String>() {
                s.clone()
            } else {
                "<non-string panic payload>".to_string()
            };
            log_error(&format!("PANIC at {loc}: {msg} (GetLastError={last_err})"));
            prev_hook(info);
        }));
    }
}

pub fn log_info(message: &str) {
    if let Some(lock) = LOGGER.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.write_line("INFO", message);
        }
    }
}

pub fn log_warn(message: &str) {
    if let Some(lock) = LOGGER.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.write_line("WARN", message);
        }
    }
}

pub fn log_error(message: &str) {
    if let Some(lock) = LOGGER.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.write_line("ERROR", message);
        }
    }
}

/// Hints Windows to trim unused startup or idle working-set pages.
pub fn trim_working_set() {
    // SAFETY: Standard Win32 `(SIZE_T)-1, (SIZE_T)-1` working-set trim request for current process.
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}
