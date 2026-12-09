use std::collections::{HashSet, VecDeque};
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use floater::core::model::{fnv1a_64, normalized_image_key};

use crate::platform::lifecycle::{log_info, log_warn, trim_working_set};
use crate::platform::to_wide_null;

pub const MAX_TEMP_ITEM_BYTES: usize = 50 * 1024 * 1024;
pub const MAX_VIRTUAL_DROP_TOTAL_BYTES: usize = 100 * 1024 * 1024;
pub const MAX_TEMP_DIR_BYTES: u64 = 500 * 1024 * 1024;
pub const MAX_RAW_DIB_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_IMAGE_DIM: u32 = 4096;
pub const TEMP_TTL_SECS: u64 = 24 * 3600;

const BI_RGB_U32: u32 = 0;
const BI_BITFIELDS_U32: u32 = 3;
const MAX_COLORTABLE_ENTRIES: usize = 1024;
const ERROR_SHARING_VIOLATION_CODE: i32 = 32;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

static TMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Validated Windows `CF_DIB` / `CF_DIBV5` layout metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DibInfo {
    pub width: u32,
    pub height: u32,
    pub bit_count: u16,
    pub compression: u32,
    pub top_down: bool,
    pub pixel_offset: usize,
    pub stride: usize,
    pub masks: [u32; 4],
}

/// Validates a raw DIB buffer (`BITMAPINFOHEADER` / `BITMAPV4HEADER` / `BITMAPV5HEADER`)
/// against format, per-axis dimension (`4096`), and `24 MB` raw pixel buffer limits.
pub fn validate_dib_bytes(raw_dib: &[u8]) -> Result<DibInfo, String> {
    if raw_dib.len() < 40 {
        return Err("DIB buffer smaller than BITMAPINFOHEADER (40 bytes)".to_string());
    }

    let bi_size = read_u32_le(raw_dib, 0) as usize;
    if bi_size < 40 || bi_size > raw_dib.len() {
        return Err(format!("invalid DIB header size: {bi_size}"));
    }

    let bi_width = read_i32_le(raw_dib, 4);
    let bi_height = read_i32_le(raw_dib, 8);
    if bi_width <= 0 || bi_height == 0 || bi_height == i32::MIN {
        return Err(format!("invalid DIB dimensions: {bi_width}x{bi_height}"));
    }

    let width = bi_width as u32;
    let height = bi_height.unsigned_abs();
    if width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
        return Err(format!(
            "DIB dimensions {width}x{height} exceed {MAX_IMAGE_DIM}px cap"
        ));
    }

    let bi_planes = read_u16_le(raw_dib, 12);
    if bi_planes != 1 {
        return Err(format!("unsupported DIB plane count: {bi_planes}"));
    }

    let bit_count = read_u16_le(raw_dib, 14);
    if !matches!(bit_count, 16 | 24 | 32) {
        return Err(format!("unsupported DIB bit depth: {bit_count}bpp"));
    }

    let compression = read_u32_le(raw_dib, 16);
    if !matches!(compression, BI_RGB_U32 | BI_BITFIELDS_U32) {
        return Err(format!("unsupported DIB compression mode: {compression}"));
    }
    if compression == BI_BITFIELDS_U32 && bit_count == 24 {
        return Err("BI_BITFIELDS is unsupported for 24bpp DIBs".to_string());
    }

    let clr_used = read_u32_le(raw_dib, 32) as usize;
    if clr_used > MAX_COLORTABLE_ENTRIES {
        return Err(format!("invalid DIB color table count: {clr_used}"));
    }

    let row_bits = (width as usize)
        .checked_mul(usize::from(bit_count))
        .ok_or_else(|| "DIB row bit count overflow".to_string())?;
    let stride = row_bits.div_ceil(32) * 4;
    let pixel_bytes = stride
        .checked_mul(height as usize)
        .ok_or_else(|| "DIB pixel buffer size overflow".to_string())?;
    if pixel_bytes > MAX_RAW_DIB_BYTES {
        return Err(format!(
            "DIB pixel buffer ({pixel_bytes} bytes) exceeds {MAX_RAW_DIB_BYTES} byte cap"
        ));
    }

    let (base_offset, masks) = if compression == BI_BITFIELDS_U32 {
        let masks_end = 52usize;
        if raw_dib.len() < masks_end {
            return Err("truncated DIB BI_BITFIELDS masks".to_string());
        }
        let r = read_u32_le(raw_dib, 40);
        let g = read_u32_le(raw_dib, 44);
        let b = read_u32_le(raw_dib, 48);
        let a = if bi_size >= 56 && raw_dib.len() >= 56 {
            read_u32_le(raw_dib, 52)
        } else {
            0
        };
        let offset = if bi_size == 40 { masks_end } else { bi_size };
        (offset, [r, g, b, a])
    } else if bit_count == 16 {
        (bi_size, [0x7C00, 0x03E0, 0x001F, 0])
    } else {
        (
            bi_size,
            [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000],
        )
    };

    let pixel_offset = base_offset
        .checked_add(clr_used.saturating_mul(4))
        .ok_or_else(|| "DIB pixel offset overflow".to_string())?;
    let required_len = pixel_offset
        .checked_add(pixel_bytes)
        .ok_or_else(|| "DIB total length overflow".to_string())?;
    if raw_dib.len() < required_len {
        return Err(format!(
            "truncated DIB payload: got {} bytes, expected at least {required_len}",
            raw_dib.len()
        ));
    }

    Ok(DibInfo {
        width,
        height,
        bit_count,
        compression,
        top_down: bi_height < 0,
        pixel_offset,
        stride,
        masks,
    })
}

/// Streams a validated raw DIB buffer row-by-row into a straight-alpha RGBA `.png` file inside `dir`.
pub fn encode_dib_to_png_file(
    dir: &Path,
    content_hash: u64,
    raw_dib: &[u8],
) -> Result<(PathBuf, u64), String> {
    let info = validate_dib_bytes(raw_dib)?;
    fs::create_dir_all(dir).map_err(|err| format!("create TempDrop dir failed: {err}"))?;

    let final_path = dir.join(format!("image-{content_hash:016x}.png"));
    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(
        "image-{content_hash:016x}.{}.{}.tmp",
        std::process::id(),
        seq
    ));

    let pixels = &raw_dib[info.pixel_offset..];
    let force_opaque_alpha = should_force_opaque_alpha(&info, pixels);

    let encode_result = (|| -> Result<(), String> {
        let file =
            File::create(&tmp_path).map_err(|err| format!("create temp png failed: {err}"))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), info.width, info.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);

        let mut writer = encoder
            .write_header()
            .map_err(|err| format!("png write_header failed: {err}"))?;
        let mut stream = writer
            .stream_writer()
            .map_err(|err| format!("png stream_writer failed: {err}"))?;

        let mut row_rgba = vec![0u8; (info.width as usize) * 4];
        let specs = ChannelSpecs::from_masks(info.masks);

        for dst_y in 0..info.height {
            let src_y = if info.top_down {
                dst_y
            } else {
                info.height - 1 - dst_y
            };
            let row_start = (src_y as usize) * info.stride;
            let src_row = &pixels[row_start..row_start + info.stride];

            decode_dib_row_to_rgba(
                src_row,
                &mut row_rgba,
                info.width as usize,
                info.bit_count,
                info.compression,
                specs,
                force_opaque_alpha,
            );

            stream
                .write_all(&row_rgba)
                .map_err(|err| format!("png stream write failed: {err}"))?;
        }

        stream
            .finish()
            .map_err(|err| format!("png stream finish failed: {err}"))?;
        Ok(())
    })();

    if let Err(err) = encode_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = replace_file_atomic(&tmp_path, &final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    let size_bytes = fs::metadata(&final_path)
        .map_err(|err| format!("stat encoded png failed: {err}"))?
        .len();
    Ok((final_path, size_bytes))
}

/// Sanitizes an untrusted shell/browser filename (`CFSTR_FILEDESCRIPTORW::cFileName`)
/// against traversal, invalid characters, reserved device names, and distinct-content collisions.
pub fn sanitize_virtual_filename(dir: &Path, raw_name: &str, content_hash: u64) -> PathBuf {
    let base = raw_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .replace("..", "");

    let mut cleaned: String = base
        .chars()
        .map(|ch| {
            if ch <= '\x1f' || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                ch
            }
        })
        .collect();

    cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    cleaned = cleaned.trim_start_matches('.').trim().to_string();

    let (mut stem, ext) = match cleaned.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (cleaned, String::new()),
    };

    if stem.is_empty() {
        stem = format!("file-{content_hash:08x}");
    }
    if is_reserved_windows_stem(&stem) {
        stem = format!("_{stem}");
    }

    let ext_truncated: String = ext.chars().take(16).collect();
    let max_stem_chars = 120usize
        .saturating_sub(ext_truncated.chars().count())
        .max(1);
    let stem_truncated: String = stem.chars().take(max_stem_chars).collect();
    let base_candidate = format!("{stem_truncated}{ext_truncated}");

    let primary = dir.join(&base_candidate);
    if !primary.exists() || existing_file_matches_hash(&primary, content_hash) {
        return primary;
    }

    let hashed_candidate = format!("{stem_truncated}-{content_hash:08x}{ext_truncated}");
    let hashed_path = dir.join(&hashed_candidate);
    if !hashed_path.exists() || existing_file_matches_hash(&hashed_path, content_hash) {
        return hashed_path;
    }

    for suffix in 1..1000u32 {
        let indexed = format!("{stem_truncated}-{content_hash:08x}-{suffix}{ext_truncated}");
        let path = dir.join(indexed);
        if !path.exists() || existing_file_matches_hash(&path, content_hash) {
            return path;
        }
    }

    dir.join(format!("file-{content_hash:016x}{ext_truncated}"))
}

/// Materializes a UTF-8 snippet into `%LOCALAPPDATA%\Floater\TempDrop\snippet-<hash>.txt`.
pub fn write_temp_text(dir: &Path, text: &str) -> Result<(PathBuf, u64), String> {
    let bytes = text.as_bytes();
    if bytes.len() > MAX_TEMP_ITEM_BYTES {
        return Err(format!(
            "text payload ({} bytes) exceeds {MAX_TEMP_ITEM_BYTES} byte limit",
            bytes.len()
        ));
    }
    let hash = fnv1a_64(bytes);
    let path = dir.join(format!("snippet-{hash:016x}.txt"));
    let size = write_atomic_bytes(dir, &path, bytes)?;
    Ok((path, size))
}

/// Materializes an Internet shortcut into `%LOCALAPPDATA%\Floater\TempDrop\link-<hash>.url`.
pub fn write_temp_url(dir: &Path, url: &str) -> Result<(PathBuf, u64), String> {
    let hash = fnv1a_64(url.as_bytes());
    let shortcut = format!("[InternetShortcut]\r\nURL={url}\r\n");
    let bytes = shortcut.as_bytes();
    if bytes.len() > MAX_TEMP_ITEM_BYTES {
        return Err(format!(
            "URL payload ({} bytes) exceeds {MAX_TEMP_ITEM_BYTES} byte limit",
            bytes.len()
        ));
    }
    let path = dir.join(format!("link-{hash:016x}.url"));
    let size = write_atomic_bytes(dir, &path, bytes)?;
    Ok((path, size))
}

/// Persists raw `"PNG"` clipboard/drop bytes directly into `TempDrop` without re-encoding.
pub fn write_raw_png(dir: &Path, png_bytes: &[u8]) -> Result<(PathBuf, u64, u64), String> {
    if png_bytes.is_empty() || png_bytes.len() > MAX_TEMP_ITEM_BYTES {
        return Err(format!(
            "raw PNG payload ({} bytes) outside valid 1..={MAX_TEMP_ITEM_BYTES} byte bounds",
            png_bytes.len()
        ));
    }
    if !png_bytes.starts_with(&PNG_SIGNATURE) {
        return Err("invalid raw PNG signature".to_string());
    }
    let hash = fnv1a_64(png_bytes);
    let path = dir.join(format!("image-{hash:016x}.png"));
    let size = write_atomic_bytes(dir, &path, png_bytes)?;
    Ok((path, size, hash))
}

/// Writes an offline `CFSTR_FILECONTENTS` stream into a sanitized path in `TempDrop`.
pub fn write_virtual_file(
    dir: &Path,
    raw_name: &str,
    bytes: &[u8],
) -> Result<(PathBuf, u64, u64), String> {
    if bytes.len() > MAX_TEMP_ITEM_BYTES {
        return Err(format!(
            "virtual file '{}' ({} bytes) exceeds {MAX_TEMP_ITEM_BYTES} byte limit",
            raw_name,
            bytes.len()
        ));
    }
    fs::create_dir_all(dir).map_err(|err| format!("create TempDrop dir failed: {err}"))?;
    let hash = fnv1a_64(bytes);
    let path = sanitize_virtual_filename(dir, raw_name, hash);
    let size = write_atomic_bytes(dir, &path, bytes)?;
    Ok((path, size, hash))
}

/// Result counts returned by [`sweep_temp_dir`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    pub deleted_ttl: usize,
    pub deleted_lru: usize,
    pub skipped_locked: usize,
    pub remaining_bytes: u64,
}

/// Runs `24h` TTL expiration followed by `500 MB` LRU eviction on `TempDrop`,
/// preserving `pinned_paths` and skipping files locked by active external readers.
pub fn sweep_temp_dir(
    dir: &Path,
    pinned_paths: &HashSet<PathBuf>,
    max_age: Duration,
    max_total_bytes: u64,
) -> SweepReport {
    let mut report = SweepReport::default();
    let entries = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == ErrorKind::NotFound => return report,
        Err(err) => {
            log_warn(&format!("TempDrop sweep read_dir failed: {err}"));
            return report;
        }
    };

    let pinned_ci: HashSet<String> = pinned_paths
        .iter()
        .map(|p| p.to_string_lossy().to_ascii_lowercase())
        .collect();
    let now = SystemTime::now();

    struct FileEntry {
        path: PathBuf,
        len: u64,
        modified: SystemTime,
        pinned: bool,
    }

    let mut survivors = Vec::new();
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }

        let len = meta.len();
        let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let pinned = pinned_ci.contains(&path.to_string_lossy().to_ascii_lowercase());
        let age = now.duration_since(modified).unwrap_or(Duration::ZERO);

        if !pinned && age >= max_age {
            match remove_file_checked(&path) {
                RemoveResult::Removed => {
                    report.deleted_ttl += 1;
                    continue;
                }
                RemoveResult::Locked => {
                    report.skipped_locked += 1;
                }
                RemoveResult::Error => {}
            }
        }

        report.remaining_bytes = report.remaining_bytes.saturating_add(len);
        survivors.push(FileEntry {
            path,
            len,
            modified,
            pinned,
        });
    }

    if report.remaining_bytes > max_total_bytes {
        survivors.sort_by_key(|entry| entry.modified);
        for entry in survivors {
            if report.remaining_bytes <= max_total_bytes {
                break;
            }
            if entry.pinned {
                continue;
            }
            match remove_file_checked(&entry.path) {
                RemoveResult::Removed => {
                    report.deleted_lru += 1;
                    report.remaining_bytes = report.remaining_bytes.saturating_sub(entry.len);
                }
                RemoveResult::Locked => {
                    report.skipped_locked += 1;
                }
                RemoveResult::Error => {}
            }
        }
    }

    report
}

/// Deletes all unlocked files inside `TempDrop`, returning `(deleted, skipped_locked)`.
pub fn clear_all_unlocked(dir: &Path) -> (usize, usize) {
    let entries = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(_) => return (0, 0),
    };

    let mut deleted = 0usize;
    let mut skipped_locked = 0usize;
    for entry in entries.flatten() {
        let path = entry.path();
        if !entry.metadata().map(|m| m.is_file()).unwrap_or(false) {
            continue;
        }
        match remove_file_checked(&path) {
            RemoveResult::Removed => deleted += 1,
            RemoveResult::Locked => skipped_locked += 1,
            RemoveResult::Error => {}
        }
    }
    (deleted, skipped_locked)
}

/// Outcome delivered back to the UI thread via `WM_APP_TEMP_READY`.
#[derive(Debug, Clone)]
pub enum TempJobOutcome {
    Ready {
        job_id: u64,
        clear_epoch: u64,
        path: PathBuf,
        size_bytes: u64,
        normalized_key: String,
    },
    Failed {
        job_id: u64,
        clear_epoch: u64,
        error: String,
    },
}

enum TempWorkerJob {
    EncodeDib {
        job_id: u64,
        clear_epoch: u64,
        content_hash: u64,
        raw_dib_bytes: Vec<u8>,
    },
    Sweep {
        pinned_paths: HashSet<PathBuf>,
    },
    ClearAllUnlocked,
    Shutdown,
}

/// Dedicated background worker for streaming PNG encoding and `TempDrop` janitor sweeps.
pub struct TempDropWorker {
    tx: mpsc::Sender<TempWorkerJob>,
    outcomes: Arc<Mutex<VecDeque<TempJobOutcome>>>,
    join: Option<JoinHandle<()>>,
}

impl TempDropWorker {
    pub fn spawn(hwnd: HWND, msg_temp_ready: u32, temp_dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<TempWorkerJob>();
        let outcomes = Arc::new(Mutex::new(VecDeque::new()));
        let outcomes_bg = Arc::clone(&outcomes);
        let hwnd_raw = hwnd.0 as usize;

        let join = thread::spawn(move || {
            for job in rx {
                match job {
                    TempWorkerJob::EncodeDib {
                        job_id,
                        clear_epoch,
                        content_hash,
                        raw_dib_bytes,
                    } => {
                        let outcome =
                            match encode_dib_to_png_file(&temp_dir, content_hash, &raw_dib_bytes) {
                                Ok((path, size_bytes)) => TempJobOutcome::Ready {
                                    job_id,
                                    clear_epoch,
                                    path,
                                    size_bytes,
                                    normalized_key: normalized_image_key(content_hash),
                                },
                                Err(error) => {
                                    log_warn(&format!(
                                        "TempDrop EncodeDib job {job_id} failed: {error}"
                                    ));
                                    TempJobOutcome::Failed {
                                        job_id,
                                        clear_epoch,
                                        error,
                                    }
                                }
                            };
                        drop(raw_dib_bytes);
                        if let Ok(mut queue) = outcomes_bg.lock() {
                            queue.push_back(outcome);
                        }
                        post_temp_ready_signal(hwnd_raw, msg_temp_ready);
                        trim_working_set();
                    }
                    TempWorkerJob::Sweep { pinned_paths } => {
                        let report = sweep_temp_dir(
                            &temp_dir,
                            &pinned_paths,
                            Duration::from_secs(TEMP_TTL_SECS),
                            MAX_TEMP_DIR_BYTES,
                        );
                        if report.deleted_ttl > 0
                            || report.deleted_lru > 0
                            || report.skipped_locked > 0
                        {
                            log_info(&format!(
                                "TempDrop sweep: ttl_deleted={}, lru_deleted={}, skipped_locked={}, remaining_bytes={}",
                                report.deleted_ttl,
                                report.deleted_lru,
                                report.skipped_locked,
                                report.remaining_bytes
                            ));
                        }
                    }
                    TempWorkerJob::ClearAllUnlocked => {
                        let (deleted, skipped_locked) = clear_all_unlocked(&temp_dir);
                        log_info(&format!(
                            "TempDrop manual clear: deleted={deleted}, skipped_locked={skipped_locked}"
                        ));
                    }
                    TempWorkerJob::Shutdown => break,
                }
            }
        });

        Self {
            tx,
            outcomes,
            join: Some(join),
        }
    }

    pub fn enqueue_encode_dib(
        &self,
        job_id: u64,
        clear_epoch: u64,
        content_hash: u64,
        raw_dib_bytes: Vec<u8>,
    ) {
        let _ = self.tx.send(TempWorkerJob::EncodeDib {
            job_id,
            clear_epoch,
            content_hash,
            raw_dib_bytes,
        });
    }

    pub fn enqueue_sweep(&self, pinned_paths: HashSet<PathBuf>) {
        let _ = self.tx.send(TempWorkerJob::Sweep { pinned_paths });
    }

    pub fn enqueue_clear_all_unlocked(&self) {
        let _ = self.tx.send(TempWorkerJob::ClearAllUnlocked);
    }

    pub fn drain_outcomes(&self) -> Vec<TempJobOutcome> {
        let Ok(mut queue) = self.outcomes.lock() else {
            return Vec::new();
        };
        queue.drain(..).collect()
    }
}

impl Drop for TempDropWorker {
    fn drop(&mut self) {
        let _ = self.tx.send(TempWorkerJob::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn post_temp_ready_signal(hwnd_raw: usize, msg_id: u32) {
    // SAFETY: Notification back to the STA window HWND with no payload pointers.
    unsafe {
        let _ = PostMessageW(HWND(hwnd_raw as *mut c_void), msg_id, WPARAM(0), LPARAM(0));
    }
}

fn read_u16_le(buf: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([buf[offset], buf[offset + 1]])
}

fn read_u32_le(buf: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

fn read_i32_le(buf: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes([
        buf[offset],
        buf[offset + 1],
        buf[offset + 2],
        buf[offset + 3],
    ])
}

#[derive(Clone, Copy)]
struct ChannelSpec {
    mask: u32,
    shift: u32,
    bits: u32,
}

impl ChannelSpec {
    fn from_mask(mask: u32) -> Self {
        if mask == 0 {
            Self {
                mask: 0,
                shift: 0,
                bits: 0,
            }
        } else {
            let shift = mask.trailing_zeros();
            let bits = (mask >> shift).trailing_ones();
            Self { mask, shift, bits }
        }
    }

    fn extract(self, pixel: u32) -> u8 {
        if self.bits == 0 {
            return 0;
        }
        let raw = (pixel & self.mask) >> self.shift;
        if self.bits == 8 {
            return raw as u8;
        }
        let max_val = (1u32 << self.bits) - 1;
        ((raw * 255 + (max_val / 2)) / max_val) as u8
    }
}

#[derive(Clone, Copy)]
struct ChannelSpecs {
    r: ChannelSpec,
    g: ChannelSpec,
    b: ChannelSpec,
    a: ChannelSpec,
}

impl ChannelSpecs {
    fn from_masks(masks: [u32; 4]) -> Self {
        Self {
            r: ChannelSpec::from_mask(masks[0]),
            g: ChannelSpec::from_mask(masks[1]),
            b: ChannelSpec::from_mask(masks[2]),
            a: ChannelSpec::from_mask(masks[3]),
        }
    }
}

fn should_force_opaque_alpha(info: &DibInfo, pixels: &[u8]) -> bool {
    if info.bit_count != 32 {
        return true;
    }

    if info.compression == BI_BITFIELDS_U32 {
        let a_spec = ChannelSpec::from_mask(info.masks[3]);
        if a_spec.bits == 0 {
            return true;
        }
        for y in 0..info.height {
            let start = (y as usize) * info.stride;
            let row = &pixels[start..start + (info.width as usize) * 4];
            for px in row.as_chunks::<4>().0 {
                if a_spec.extract(u32::from_le_bytes(*px)) != 0 {
                    return false;
                }
            }
        }
        return true;
    }

    for y in 0..info.height {
        let start = (y as usize) * info.stride;
        let row = &pixels[start..start + (info.width as usize) * 4];
        if row.as_chunks::<4>().0.iter().any(|px| px[3] != 0) {
            return false;
        }
    }
    true
}

fn decode_dib_row_to_rgba(
    src_row: &[u8],
    dst_rgba: &mut [u8],
    width: usize,
    bit_count: u16,
    compression: u32,
    specs: ChannelSpecs,
    force_opaque_alpha: bool,
) {
    match bit_count {
        24 => {
            let src_pixels = &src_row[..width * 3];
            for (src, dst) in src_pixels
                .as_chunks::<3>()
                .0
                .iter()
                .zip(dst_rgba.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 0xFF;
            }
        }
        32 if compression == BI_BITFIELDS_U32 => {
            let src_pixels = &src_row[..width * 4];
            for (src, dst) in src_pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_rgba.as_chunks_mut::<4>().0.iter_mut())
            {
                let px = u32::from_le_bytes(*src);
                dst[0] = specs.r.extract(px);
                dst[1] = specs.g.extract(px);
                dst[2] = specs.b.extract(px);
                dst[3] = if force_opaque_alpha {
                    0xFF
                } else {
                    specs.a.extract(px)
                };
            }
        }
        32 => {
            let src_pixels = &src_row[..width * 4];
            for (src, dst) in src_pixels
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_rgba.as_chunks_mut::<4>().0.iter_mut())
            {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = if force_opaque_alpha { 0xFF } else { src[3] };
            }
        }
        16 => {
            let src_pixels = &src_row[..width * 2];
            for (src, dst) in src_pixels
                .as_chunks::<2>()
                .0
                .iter()
                .zip(dst_rgba.as_chunks_mut::<4>().0.iter_mut())
            {
                let px = u32::from(u16::from_le_bytes(*src));
                dst[0] = specs.r.extract(px);
                dst[1] = specs.g.extract(px);
                dst[2] = specs.b.extract(px);
                dst[3] = 0xFF;
            }
        }
        _ => {}
    }
}

fn write_atomic_bytes(dir: &Path, final_path: &Path, bytes: &[u8]) -> Result<u64, String> {
    fs::create_dir_all(dir).map_err(|err| format!("create TempDrop dir failed: {err}"))?;
    let seq = TMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.{}.{}.tmp",
        final_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("temp"),
        std::process::id(),
        seq
    );
    let tmp_path = dir.join(tmp_name);

    {
        let mut file =
            File::create(&tmp_path).map_err(|err| format!("create temp file failed: {err}"))?;
        if let Err(err) = file.write_all(bytes) {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("write temp file failed: {err}"));
        }
        let _ = file.flush();
    }

    if let Err(err) = replace_file_atomic(&tmp_path, final_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    Ok(bytes.len() as u64)
}

fn replace_file_atomic(tmp_path: &Path, final_path: &Path) -> Result<(), String> {
    let tmp_w = to_wide_null(&tmp_path.to_string_lossy());
    let dst_w = to_wide_null(&final_path.to_string_lossy());
    // SAFETY: Both paths are NUL-terminated UTF-16 strings for same-directory atomic replace.
    let moved = unsafe {
        MoveFileExW(
            PCWSTR(tmp_w.as_ptr()),
            PCWSTR(dst_w.as_ptr()),
            MOVEFILE_REPLACE_EXISTING,
        )
    };
    if moved.is_ok() {
        return Ok(());
    }

    if final_path.exists() {
        let _ = fs::remove_file(tmp_path);
        return Ok(());
    }

    Err(format!(
        "MoveFileExW('{}' -> '{}') failed",
        tmp_path.display(),
        final_path.display()
    ))
}

fn existing_file_matches_hash(path: &Path, expected_hash: u64) -> bool {
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    fnv1a_64(&bytes) == expected_hash
}

fn is_reserved_windows_stem(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

enum RemoveResult {
    Removed,
    Locked,
    Error,
}

fn remove_file_checked(path: &Path) -> RemoveResult {
    match fs::remove_file(path) {
        Ok(()) => RemoveResult::Removed,
        Err(err)
            if err.raw_os_error() == Some(ERROR_SHARING_VIOLATION_CODE)
                || err.kind() == ErrorKind::PermissionDenied =>
        {
            RemoveResult::Locked
        }
        Err(_) => RemoveResult::Error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            let unique = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "floater_tempdrop_{tag}_{}_{}",
                std::process::id(),
                unique
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("mkdir");
            Self(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn build_dib_header(
        header_size: u32,
        width: i32,
        height: i32,
        bit_count: u16,
        compression: u32,
    ) -> Vec<u8> {
        let mut hdr = vec![0u8; header_size as usize];
        hdr[0..4].copy_from_slice(&header_size.to_le_bytes());
        hdr[4..8].copy_from_slice(&width.to_le_bytes());
        hdr[8..12].copy_from_slice(&height.to_le_bytes());
        hdr[12..14].copy_from_slice(&1u16.to_le_bytes());
        hdr[14..16].copy_from_slice(&bit_count.to_le_bytes());
        hdr[16..20].copy_from_slice(&compression.to_le_bytes());
        hdr
    }

    fn decode_png_rgba(path: &Path) -> (u32, u32, Vec<u8>) {
        let file = File::open(path).expect("open encoded png");
        let decoder = png::Decoder::new(file);
        let mut reader = decoder.read_info().expect("read png info");
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("decode png frame");
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    #[test]
    fn dib_validation_and_png_encoding_handles_24bpp_32bpp_and_16bpp_bitfields() {
        let dir = TestDir::new("dib");

        // 1. 24bpp bottom-up BI_RGB (width=2 -> 6 bytes + 2 bytes padding = 8 byte stride)
        let mut dib24 = build_dib_header(40, 2, 2, 24, BI_RGB_U32);
        // Bottom row (row_y=1 in top-down output): Blue, Green
        dib24.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        // Top row (row_y=0 in top-down output): Red, White
        dib24.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);

        let (p24, _) = encode_dib_to_png_file(&dir.0, 0x101, &dib24).expect("encode 24bpp");
        let (w, h, rgba24) = decode_png_rgba(&p24);
        assert_eq!((w, h), (2, 2));
        assert_eq!(
            rgba24,
            vec![
                255, 0, 0, 255, 255, 255, 255, 255, // top row
                0, 0, 255, 255, 0, 255, 0, 255, // bottom row
            ]
        );

        // 2. 32bpp top-down BI_RGB with all-zero alpha repaired to opaque 0xFF
        let mut dib32_zero_a = build_dib_header(40, 2, -1, 32, BI_RGB_U32);
        dib32_zero_a.extend_from_slice(&[10, 20, 30, 0, 40, 50, 60, 0]);
        let (p32z, _) =
            encode_dib_to_png_file(&dir.0, 0x202, &dib32_zero_a).expect("encode 32bpp zero alpha");
        let (_, _, rgba32z) = decode_png_rgba(&p32z);
        assert_eq!(rgba32z, vec![30, 20, 10, 255, 60, 50, 40, 255]);

        // 3. 32bpp top-down BI_RGB preserving real non-zero alpha
        let mut dib32_alpha = build_dib_header(40, 2, -1, 32, BI_RGB_U32);
        dib32_alpha.extend_from_slice(&[10, 20, 30, 128, 40, 50, 60, 0]);
        let (p32a, _) =
            encode_dib_to_png_file(&dir.0, 0x303, &dib32_alpha).expect("encode 32bpp real alpha");
        let (_, _, rgba32a) = decode_png_rgba(&p32a);
        assert_eq!(rgba32a, vec![30, 20, 10, 128, 60, 50, 40, 0]);

        // 4. 16bpp top-down BI_BITFIELDS (RGB565)
        let mut dib16 = build_dib_header(40, 2, -1, 16, BI_BITFIELDS_U32);
        dib16.extend_from_slice(&0xF800u32.to_le_bytes()); // R
        dib16.extend_from_slice(&0x07E0u32.to_le_bytes()); // G
        dib16.extend_from_slice(&0x001Fu32.to_le_bytes()); // B
        dib16.extend_from_slice(&0xF800u16.to_le_bytes()); // pure red
        dib16.extend_from_slice(&0x07E0u16.to_le_bytes()); // pure green
        let (p16, _) = encode_dib_to_png_file(&dir.0, 0x404, &dib16).expect("encode 16bpp 565");
        let (_, _, rgba16) = decode_png_rgba(&p16);
        assert_eq!(rgba16, vec![255, 0, 0, 255, 0, 255, 0, 255]);

        // 5. Reject width > 4096 and > 24 MB raw DIB buffer
        let too_wide = build_dib_header(40, (MAX_IMAGE_DIM + 1) as i32, 1, 32, BI_RGB_U32);
        assert!(validate_dib_bytes(&too_wide).is_err());

        // 3000 x 3000 x 4 = 36 MB > 24 MB cap
        let too_large = build_dib_header(40, 3000, 3000, 32, BI_RGB_U32);
        assert!(validate_dib_bytes(&too_large).is_err());
    }

    #[test]
    fn sanitize_virtual_filename_blocks_traversal_reserved_names_and_collisions() {
        let dir = TestDir::new("sanitize");

        let traversed = sanitize_virtual_filename(&dir.0, r"..\..\..\Windows\evil:name?.txt", 1);
        assert_eq!(traversed.parent(), Some(dir.0.as_path()));
        assert_eq!(
            traversed.file_name().and_then(|n| n.to_str()),
            Some("evil_name_.txt")
        );

        let reserved = sanitize_virtual_filename(&dir.0, "CON.txt", 2);
        assert_eq!(
            reserved.file_name().and_then(|n| n.to_str()),
            Some("_CON.txt")
        );

        // Collision: existing file with same name but different bytes receives hash suffix.
        let (first_path, _, first_hash) =
            write_virtual_file(&dir.0, "photo.png", b"content-a").expect("first write");
        assert_eq!(
            first_path.file_name().and_then(|n| n.to_str()),
            Some("photo.png")
        );

        // Identical content reuses same path cleanly.
        let (same_path, _, same_hash) =
            write_virtual_file(&dir.0, "photo.png", b"content-a").expect("same write");
        assert_eq!(same_path, first_path);
        assert_eq!(same_hash, first_hash);

        // Different content gets disambiguated filename.
        let (second_path, _, second_hash) =
            write_virtual_file(&dir.0, "photo.png", b"content-b").expect("distinct write");
        assert_ne!(second_path, first_path);
        assert_eq!(
            second_path.file_name().and_then(|n| n.to_str()),
            Some(format!("photo-{second_hash:08x}.png").as_str())
        );
    }

    #[test]
    fn write_temp_text_url_and_raw_png_validate_and_persist() {
        let dir = TestDir::new("writers");

        let (txt_path, txt_len) = write_temp_text(&dir.0, "hello world").expect("write text");
        assert_eq!(txt_len, 11);
        assert_eq!(fs::read_to_string(&txt_path).unwrap(), "hello world");

        let (url_path, _) = write_temp_url(&dir.0, "https://example.com").expect("write url");
        let url_body = fs::read_to_string(&url_path).unwrap();
        assert!(url_body.contains("[InternetShortcut]"));
        assert!(url_body.contains("URL=https://example.com"));

        assert!(write_raw_png(&dir.0, b"NOT A PNG").is_err());

        let mut png_bytes = PNG_SIGNATURE.to_vec();
        png_bytes.extend_from_slice(b"IEND-dummy");
        let (png_path, png_len, _) = write_raw_png(&dir.0, &png_bytes).expect("write raw png");
        assert_eq!(png_len, png_bytes.len() as u64);
        assert_eq!(fs::read(&png_path).unwrap(), png_bytes);
    }

    #[test]
    fn sweep_temp_dir_respects_pinned_paths_ttl_and_lru_quota() {
        let dir = TestDir::new("sweep");

        let pinned_path = dir.0.join("Pinned.png");
        let oldest_unpinned = dir.0.join("old.png");
        let newer_unpinned = dir.0.join("new.png");

        fs::write(&pinned_path, vec![1u8; 300]).unwrap();
        fs::write(&oldest_unpinned, vec![2u8; 300]).unwrap();
        std::thread::sleep(Duration::from_millis(25));
        fs::write(&newer_unpinned, vec![3u8; 300]).unwrap();

        let mut pinned = HashSet::new();
        // Verify case-insensitive Windows pin matching.
        pinned.insert(dir.0.join("pinned.png"));

        // LRU cap 650 bytes with 900 bytes present must evict `old.png` first, keep `new.png` & `Pinned.png`.
        let report_lru = sweep_temp_dir(&dir.0, &pinned, Duration::from_secs(3600), 650);
        assert_eq!(report_lru.deleted_ttl, 0);
        assert_eq!(report_lru.deleted_lru, 1);
        assert!(pinned_path.exists());
        assert!(!oldest_unpinned.exists());
        assert!(newer_unpinned.exists());

        // TTL = 0 evicts `new.png` while preserving pinned `Pinned.png`.
        std::thread::sleep(Duration::from_millis(10));
        let report_ttl = sweep_temp_dir(&dir.0, &pinned, Duration::from_millis(5), 10_000);
        assert_eq!(report_ttl.deleted_ttl, 1);
        assert!(pinned_path.exists());
        assert!(!newer_unpinned.exists());
    }
}
