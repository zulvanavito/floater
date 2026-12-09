use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
use windows::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileAttributesExW, GetFileExInfoStandard, GetFullPathNameW,
    FILE_ATTRIBUTE_DIRECTORY, WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::platform::to_wide_null;

const DRIVE_REMOTE_TYPE: u32 = 4;

/// Non-hydrating path normalization via `GetFullPathNameW` (opens zero file handles).
pub fn normalize_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let wide = to_wide_null(&raw);
    let mut buf = vec![0u16; 512];

    // SAFETY: `wide` is NUL-terminated UTF-16 and `buf` capacity matches slice len.
    unsafe {
        let len = GetFullPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf), None);
        if len == 0 {
            return path.to_path_buf();
        }
        if (len as usize) > buf.len() {
            buf.resize(len as usize, 0);
            let len2 = GetFullPathNameW(PCWSTR(wide.as_ptr()), Some(&mut buf), None);
            if len2 == 0 || (len2 as usize) >= buf.len() {
                return path.to_path_buf();
            }
            return PathBuf::from(String::from_utf16_lossy(&buf[..len2 as usize]));
        }
        PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Ordinal case-insensitive path comparison via `CompareStringOrdinal`.
pub fn paths_equal_ci(a: &str, b: &str) -> bool {
    let a_utf16: Vec<u16> = a.encode_utf16().collect();
    let b_utf16: Vec<u16> = b.encode_utf16().collect();
    // SAFETY: Valid UTF-16 slices passed to CompareStringOrdinal.
    unsafe { CompareStringOrdinal(&a_utf16, &b_utf16, true) == CSTR_EQUAL }
}

/// Returns true for local fixed/removable drive letters and false for UNC or mapped network drives.
pub fn is_local_fixed_path(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let check = text.strip_prefix(r"\\?\").unwrap_or(&text);
    if check.starts_with(r"\\") || check.starts_with("UNC\\") {
        return false;
    }

    let bytes = check.as_bytes();
    if bytes.len() < 2 || bytes[1] != b':' || !bytes[0].is_ascii_alphabetic() {
        return false;
    }

    let root = format!("{}:\\", bytes[0] as char);
    let root_wide = to_wide_null(&root);
    // SAFETY: NUL-terminated drive root string `X:\`.
    let drive_type = unsafe { GetDriveTypeW(PCWSTR(root_wide.as_ptr())) };
    drive_type != DRIVE_REMOTE_TYPE
}

/// Queries `(is_dir, size_bytes)` without opening file handles or hydrating cloud placeholders.
pub fn query_file_metadata(path: &Path) -> Option<(bool, Option<u64>)> {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: `wide` is NUL-terminated and `data` matches `GetFileExInfoStandard`.
    let ok = unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            (&mut data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast::<c_void>(),
        )
    };
    if ok.is_err() {
        return None;
    }

    let is_dir = (data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
    let size = if is_dir {
        None
    } else {
        Some((u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow))
    };
    Some((is_dir, size))
}

/// Returns true if the path still resolves via `GetFileAttributesExW`.
pub fn path_exists_no_hydrate(path: &Path) -> bool {
    let wide = to_wide_null(&path.to_string_lossy());
    let mut data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: `wide` is NUL-terminated and `data` matches `GetFileExInfoStandard`.
    unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            (&mut data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast::<c_void>(),
        )
        .is_ok()
    }
}

pub enum WorkerResult {
    Metadata {
        normalized_key: String,
        clear_epoch: u64,
        is_dir: bool,
        size_bytes: Option<u64>,
    },
    Prune {
        clear_epoch: u64,
        missing_keys: Vec<String>,
    },
}

enum WorkerJob {
    QueryRemote {
        path: PathBuf,
        normalized_key: String,
        clear_epoch: u64,
    },
    PrunePaths {
        entries: Vec<(String, PathBuf)>,
        clear_epoch: u64,
    },
    Shutdown,
}

/// Offloads blocking UNC metadata lookups and delayed post-`Move` checks off the STA thread.
pub struct MetadataWorker {
    tx: mpsc::Sender<WorkerJob>,
    results: Arc<Mutex<VecDeque<WorkerResult>>>,
    join: Option<JoinHandle<()>>,
}

impl MetadataWorker {
    pub fn spawn(hwnd: HWND, msg_metadata_done: u32, msg_prune_done: u32) -> Self {
        let (tx, rx) = mpsc::channel::<WorkerJob>();
        let results = Arc::new(Mutex::new(VecDeque::new()));
        let results_bg = Arc::clone(&results);
        let hwnd_raw = hwnd.0 as usize;

        let join = thread::spawn(move || {
            for job in rx {
                match job {
                    WorkerJob::QueryRemote {
                        path,
                        normalized_key,
                        clear_epoch,
                    } => {
                        if let Some((is_dir, size_bytes)) = query_file_metadata(&path) {
                            if let Ok(mut queue) = results_bg.lock() {
                                queue.push_back(WorkerResult::Metadata {
                                    normalized_key,
                                    clear_epoch,
                                    is_dir,
                                    size_bytes,
                                });
                            }
                            post_worker_signal(hwnd_raw, msg_metadata_done);
                        }
                    }
                    WorkerJob::PrunePaths {
                        entries,
                        clear_epoch,
                    } => {
                        let missing_keys: Vec<String> = entries
                            .into_iter()
                            .filter(|(_, p)| !path_exists_no_hydrate(p))
                            .map(|(k, _)| k)
                            .collect();
                        if let Ok(mut queue) = results_bg.lock() {
                            queue.push_back(WorkerResult::Prune {
                                clear_epoch,
                                missing_keys,
                            });
                        }
                        post_worker_signal(hwnd_raw, msg_prune_done);
                    }
                    WorkerJob::Shutdown => break,
                }
            }
        });

        Self {
            tx,
            results,
            join: Some(join),
        }
    }

    pub fn enqueue_remote_query(&self, path: PathBuf, normalized_key: String, clear_epoch: u64) {
        let _ = self.tx.send(WorkerJob::QueryRemote {
            path,
            normalized_key,
            clear_epoch,
        });
    }

    pub fn enqueue_prune(&self, entries: Vec<(String, PathBuf)>, clear_epoch: u64) {
        let _ = self.tx.send(WorkerJob::PrunePaths {
            entries,
            clear_epoch,
        });
    }

    pub fn drain_results(&self) -> Vec<WorkerResult> {
        let Ok(mut queue) = self.results.lock() else {
            return Vec::new();
        };
        queue.drain(..).collect()
    }
}

impl Drop for MetadataWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerJob::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn post_worker_signal(hwnd_raw: usize, msg_id: u32) {
    // SAFETY: Posting parameterless WM_APP notification back to STA window HWND.
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut c_void), msg_id, WPARAM(0), LPARAM(0));
    }
}
