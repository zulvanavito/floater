use std::collections::VecDeque;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{CompareStringOrdinal, CSTR_EQUAL};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FileIdInfo, GetDriveTypeW, GetFileAttributesExW, GetFileExInfoStandard,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetFullPathNameW, OpenFileById,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_128, FILE_ID_DESCRIPTOR,
    FILE_ID_DESCRIPTOR_0, FILE_ID_INFO, FILE_NAME_NORMALIZED, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, WIN32_FILE_ATTRIBUTE_DATA,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use floater::core::model::{strip_extended_prefix_if_short, NtfsFileId};

use crate::platform::to_wide_null;

const DRIVE_REMOTE_TYPE: u32 = 4;
const THUMB_ICON_SIZE: u32 = 48;
const MAX_THUMBNAIL_SOURCE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_THUMBNAIL_SOURCE_DIM: u32 = 8192;

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Single owned Win32 HANDLE opened by CreateFileW / OpenFileById.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct ComMtaGuard(bool);

impl ComMtaGuard {
    fn init() -> Self {
        // SAFETY: Initializes COM apartment for the background worker thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComMtaGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: Balanced with CoInitializeEx on the same worker thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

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

fn is_cloud_placeholder_attrs(attrs: u32) -> bool {
    (attrs
        & (FILE_ATTRIBUTE_OFFLINE.0
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
            | FILE_ATTRIBUTE_RECALL_ON_OPEN.0))
        != 0
}

fn local_drive_root(path: &Path) -> Option<String> {
    if !is_local_fixed_path(path) {
        return None;
    }
    let text = path.to_string_lossy();
    let check = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let drive = check.as_bytes().first().copied()? as char;
    Some(format!("{drive}:\\"))
}

/// Queries 128-bit NTFS object ID and volume serial number without hydrating cloud placeholders.
pub fn query_ntfs_file_id(path: &Path) -> Option<NtfsFileId> {
    if !is_local_fixed_path(path) {
        return None;
    }

    let wide = to_wide_null(&path.to_string_lossy());
    let mut attr_data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: Non-hydrating attribute probe before opening a zero-access handle.
    let attr_ok = unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            (&mut attr_data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast::<c_void>(),
        )
        .is_ok()
    };
    if !attr_ok || is_cloud_placeholder_attrs(attr_data.dwFileAttributes) {
        return None;
    }

    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    // SAFETY: Zero desired access (`0`) + `FILE_FLAG_BACKUP_SEMANTICS` queries metadata only.
    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide.as_ptr()),
            0,
            share,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .ok()?;
        let _guard = HandleGuard(handle);

        let mut info = FILE_ID_INFO::default();
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast::<c_void>(),
            size_of::<FILE_ID_INFO>() as u32,
        )
        .ok()?;

        Some(NtfsFileId {
            volume_serial_number: info.VolumeSerialNumber,
            file_id_128: info.FileId.Identifier,
        })
    }
}

/// Resolves the current normalized path of a local item moved on the same NTFS volume.
/// Rejects paths moved into `$Recycle.Bin`.
pub fn heal_moved_path_by_id(old_path: &Path, file_id: NtfsFileId) -> Option<PathBuf> {
    let root = local_drive_root(old_path)?;
    let root_wide = to_wide_null(&root);
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

    // SAFETY: Opens volume root with zero access solely as an `OpenFileById` volume hint.
    unsafe {
        let vol_handle = CreateFileW(
            PCWSTR(root_wide.as_ptr()),
            0,
            share,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        )
        .ok()?;
        let _vol_guard = HandleGuard(vol_handle);

        #[allow(clippy::manual_c_str_literals)]
        let desc = FILE_ID_DESCRIPTOR {
            dwSize: size_of::<FILE_ID_DESCRIPTOR>() as u32,
            Type: windows::Win32::Storage::FileSystem::ExtendedFileIdType,
            Anonymous: FILE_ID_DESCRIPTOR_0 {
                ExtendedFileId: FILE_ID_128 {
                    Identifier: file_id.file_id_128,
                },
            },
        };

        let target_handle = OpenFileById(
            vol_handle,
            &desc,
            0,
            share,
            None,
            FILE_FLAG_BACKUP_SEMANTICS,
        )
        .ok()?;
        let _target_guard = HandleGuard(target_handle);

        let mut info = FILE_ID_INFO::default();
        GetFileInformationByHandleEx(
            target_handle,
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast::<c_void>(),
            size_of::<FILE_ID_INFO>() as u32,
        )
        .ok()?;
        if info.VolumeSerialNumber != file_id.volume_serial_number {
            return None;
        }

        let mut buf = vec![0u16; 512];
        let mut len = GetFinalPathNameByHandleW(target_handle, &mut buf, FILE_NAME_NORMALIZED);
        if len == 0 {
            return None;
        }
        if (len as usize) >= buf.len() {
            buf.resize(len as usize + 1, 0);
            len = GetFinalPathNameByHandleW(target_handle, &mut buf, FILE_NAME_NORMALIZED);
            if len == 0 || (len as usize) >= buf.len() {
                return None;
            }
        }

        let raw_final = String::from_utf16_lossy(&buf[..len as usize]);
        let clean_str = strip_extended_prefix_if_short(&raw_final).to_string();
        if clean_str.to_ascii_lowercase().contains(r"\$recycle.bin\") {
            return None;
        }

        let healed = PathBuf::from(clean_str);
        if path_exists_no_hydrate(&healed) {
            Some(healed)
        } else {
            None
        }
    }
}

/// Returns true for image extensions supported by pure-CPU WIC thumbnail decoding.
pub fn is_thumbnail_candidate_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "webp" | "ico" | "tif" | "tiff"
    )
}

/// Decodes frame 0 of a local image via CPU WIC into a `48x48` premultiplied RGBA sprite.
pub fn decode_image_thumbnail_wic(path: &Path) -> Option<Vec<u8>> {
    if !is_local_fixed_path(path) {
        return None;
    }

    let wide = to_wide_null(&path.to_string_lossy());
    let mut attr_data = WIN32_FILE_ATTRIBUTE_DATA::default();
    // SAFETY: Non-hydrating check to skip directories, cloud placeholders, and huge files.
    let attr_ok = unsafe {
        GetFileAttributesExW(
            PCWSTR(wide.as_ptr()),
            GetFileExInfoStandard,
            (&mut attr_data as *mut WIN32_FILE_ATTRIBUTE_DATA).cast::<c_void>(),
        )
        .is_ok()
    };
    if !attr_ok
        || (attr_data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
        || is_cloud_placeholder_attrs(attr_data.dwFileAttributes)
    {
        return None;
    }

    let file_bytes = (u64::from(attr_data.nFileSizeHigh) << 32) | u64::from(attr_data.nFileSizeLow);
    if file_bytes == 0 || file_bytes > MAX_THUMBNAIL_SOURCE_BYTES {
        return None;
    }

    // SAFETY: Runs inside MTA COM worker (with fallback guard if called from a standalone test).
    let _com_fallback = ComMtaGuard::init();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let mut src_w = 0u32;
        let mut src_h = 0u32;
        frame.GetSize(&mut src_w, &mut src_h).ok()?;
        if src_w == 0
            || src_h == 0
            || src_w > MAX_THUMBNAIL_SOURCE_DIM
            || src_h > MAX_THUMBNAIL_SOURCE_DIM
        {
            return None;
        }

        let max_dim = THUMB_ICON_SIZE as f32;
        let scale = (max_dim / src_w as f32).min(max_dim / src_h as f32);
        let dst_w = ((src_w as f32 * scale).round() as u32).clamp(1, THUMB_ICON_SIZE);
        let dst_h = ((src_h as f32 * scale).round() as u32).clamp(1, THUMB_ICON_SIZE);

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, dst_w, dst_h, WICBitmapInterpolationModeFant)
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = dst_w.checked_mul(4)?;
        let mut pbgra = vec![0u8; stride.checked_mul(dst_h)? as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut pbgra)
            .ok()?;

        let mut out = vec![0u8; (THUMB_ICON_SIZE * THUMB_ICON_SIZE * 4) as usize];
        let off_x = ((THUMB_ICON_SIZE - dst_w) / 2) as usize;
        let off_y = ((THUMB_ICON_SIZE - dst_h) / 2) as usize;

        for y in 0..dst_h as usize {
            for x in 0..dst_w as usize {
                let src_idx = (y * dst_w as usize + x) * 4;
                let dst_idx = ((off_y + y) * THUMB_ICON_SIZE as usize + (off_x + x)) * 4;
                out[dst_idx] = pbgra[src_idx + 2];
                out[dst_idx + 1] = pbgra[src_idx + 1];
                out[dst_idx + 2] = pbgra[src_idx];
                out[dst_idx + 3] = pbgra[src_idx + 3];
            }
        }
        Some(out)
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
        healed: Vec<(String, PathBuf)>,
    },
    Thumbnail {
        normalized_key: String,
        clear_epoch: u64,
        rgba: Vec<u8>,
    },
}

enum WorkerJob {
    QueryRemote {
        path: PathBuf,
        normalized_key: String,
        clear_epoch: u64,
    },
    PrunePaths {
        entries: Vec<(String, PathBuf, Option<NtfsFileId>)>,
        clear_epoch: u64,
    },
    DecodeThumbnail {
        path: PathBuf,
        normalized_key: String,
        clear_epoch: u64,
    },
    Shutdown,
}

/// Offloads blocking UNC metadata, NTFS File-ID healing, post-`Move` checks, and WIC thumbnails
/// off the STA thread.
pub struct MetadataWorker {
    tx: mpsc::Sender<WorkerJob>,
    results: Arc<Mutex<VecDeque<WorkerResult>>>,
    join: Option<JoinHandle<()>>,
}

impl MetadataWorker {
    pub fn spawn(
        hwnd: HWND,
        msg_metadata_done: u32,
        msg_prune_done: u32,
        msg_thumb_done: u32,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<WorkerJob>();
        let results = Arc::new(Mutex::new(VecDeque::new()));
        let results_bg = Arc::clone(&results);
        let hwnd_raw = hwnd.0 as usize;

        let join = thread::spawn(move || {
            let _com_guard = ComMtaGuard::init();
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
                        let mut missing_keys = Vec::new();
                        let mut healed = Vec::new();
                        for (key, path, file_id) in entries {
                            if path_exists_no_hydrate(&path) {
                                continue;
                            }
                            if let Some(new_path) =
                                file_id.and_then(|id| heal_moved_path_by_id(&path, id))
                            {
                                healed.push((key, new_path));
                            } else {
                                missing_keys.push(key);
                            }
                        }
                        if let Ok(mut queue) = results_bg.lock() {
                            queue.push_back(WorkerResult::Prune {
                                clear_epoch,
                                missing_keys,
                                healed,
                            });
                        }
                        post_worker_signal(hwnd_raw, msg_prune_done);
                    }
                    WorkerJob::DecodeThumbnail {
                        path,
                        normalized_key,
                        clear_epoch,
                    } => {
                        if let Some(rgba) = decode_image_thumbnail_wic(&path) {
                            if let Ok(mut queue) = results_bg.lock() {
                                queue.push_back(WorkerResult::Thumbnail {
                                    normalized_key,
                                    clear_epoch,
                                    rgba,
                                });
                            }
                            post_worker_signal(hwnd_raw, msg_thumb_done);
                        }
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

    pub fn enqueue_prune(
        &self,
        entries: Vec<(String, PathBuf, Option<NtfsFileId>)>,
        clear_epoch: u64,
    ) {
        let _ = self.tx.send(WorkerJob::PrunePaths {
            entries,
            clear_epoch,
        });
    }

    pub fn enqueue_thumbnail(&self, path: PathBuf, normalized_key: String, clear_epoch: u64) {
        let _ = self.tx.send(WorkerJob::DecodeThumbnail {
            path,
            normalized_key,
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

#[cfg(test)]
mod tests {
    use super::*;

    struct TempFolderGuard(PathBuf);
    impl Drop for TempFolderGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn ntfs_file_id_heals_same_volume_move_and_decodes_wic_thumbnail() {
        let base = std::env::temp_dir().join(format!(
            "floater-meta-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        ));
        let dest_dir = base.join("moved");
        std::fs::create_dir_all(&dest_dir).expect("create test dir");
        let _cleanup = TempFolderGuard(base.clone());

        let orig_path = base.join("sample.txt");
        std::fs::write(&orig_path, b"hello ntfs healing").expect("write test file");

        let file_id = query_ntfs_file_id(&orig_path).expect("query NTFS FileIdInfo");
        let moved_path = dest_dir.join("renamed.txt");
        std::fs::rename(&orig_path, &moved_path).expect("move on same volume");

        let healed = heal_moved_path_by_id(&orig_path, file_id).expect("heal moved path");
        let canonical_moved = std::fs::canonicalize(&moved_path)
            .map(|p| PathBuf::from(strip_extended_prefix_if_short(&p.to_string_lossy())))
            .unwrap_or_else(|_| moved_path.clone());
        assert!(
            paths_equal_ci(
                &healed.to_string_lossy(),
                &canonical_moved.to_string_lossy()
            ),
            "expected healed path '{}' to match canonical moved path '{}'",
            healed.display(),
            canonical_moved.display()
        );

        let png_path = base.join("tiny.png");
        {
            let file = std::fs::File::create(&png_path).expect("create png");
            let mut encoder = png::Encoder::new(file, 4, 4);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("png header");
            let pixels = vec![200u8; 4 * 4 * 4];
            writer.write_image_data(&pixels).expect("png pixels");
            writer.finish().expect("finish png");
        }

        let thumb = decode_image_thumbnail_wic(&png_path).expect("decode WIC thumbnail");
        assert_eq!(
            thumb.len(),
            (THUMB_ICON_SIZE * THUMB_ICON_SIZE * 4) as usize
        );
        assert!(thumb.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    }
}
