use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::ptr;
use std::rc::Rc;
use std::thread;
use std::time::Duration;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HGLOBAL, HWND, POINTL, S_FALSE, S_OK};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::{
    IDataObject, IStream, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, ReleaseStgMedium, CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, FILEGROUPDESCRIPTORW, HDROP};
use windows_core::{implement, Result};

use crate::platform::lifecycle::{log_info, log_warn};
use crate::platform::temp_drop::{
    MAX_RAW_DIB_BYTES, MAX_TEMP_ITEM_BYTES, MAX_VIRTUAL_DROP_TOTAL_BYTES,
};
use crate::platform::window::{self, AppContext};

const FD_FILESIZE_FLAG: u32 = 0x0000_0040;
const FD_ATTRIBUTES_FLAG: u32 = 0x0000_0004;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const MAX_DIB_STGMEDIUM_BYTES: usize = MAX_RAW_DIB_BYTES + 65_536;
const MAX_DESCRIPTORS_COUNT: usize = 5000;

/// Normalized inbound drop/clipboard payload handed off to `window::handle_inbound_payload`.
#[derive(Debug, Clone)]
pub enum InboundPayload {
    Paths(Vec<PathBuf>),
    RawPng(Vec<u8>),
    RawDib(Vec<u8>),
    VirtualFiles(Vec<(String, Vec<u8>)>),
    Url(String),
    Text(String),
}

struct RegisteredFormats {
    cf_png: u16,
    cf_filedescriptor_w: u16,
    cf_filecontents: u16,
    cf_ineturl_w: u16,
}

impl RegisteredFormats {
    fn query() -> Self {
        Self {
            cf_png: register_cf(w!("PNG")),
            cf_filedescriptor_w: register_cf(w!("FileGroupDescriptorW")),
            cf_filecontents: register_cf(w!("FileContents")),
            cf_ineturl_w: register_cf(w!("UniformResourceLocatorW")),
        }
    }
}

struct StgMediumGuard(STGMEDIUM);

impl Drop for StgMediumGuard {
    fn drop(&mut self) {
        // SAFETY: Always releases external COM STGMEDIUM returned from GetData.
        unsafe {
            ReleaseStgMedium(&mut self.0);
        }
    }
}

struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: Paired with successful OpenClipboard on the main STA thread.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// Inbound OLE `IDropTarget` accepting `CF_HDROP`, `"PNG"`, `CF_DIBV5`/`CF_DIB`,
/// offline `CFSTR_FILECONTENTS`, `CFSTR_INETURLW`, and `CF_UNICODETEXT`.
#[implement(IDropTarget)]
pub struct OleDropTarget {
    ctx: Rc<AppContext>,
}

impl OleDropTarget {
    pub fn new(ctx: Rc<AppContext>) -> Self {
        Self { ctx }
    }
}

impl IDropTarget_Impl for OleDropTarget_Impl {
    fn DragEnter(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let can_accept = !window::is_dragging_out(&self.ctx) && has_supported_format(pdataobj);
        set_effect(
            pdweffect,
            if can_accept {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            },
        );
        window::set_drop_hover(&self.ctx, can_accept);
        Ok(())
    }

    fn DragOver(
        &self,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        let is_drag_out = window::is_dragging_out(&self.ctx);
        let can_accept = !is_drag_out && window::is_drop_hover(&self.ctx);
        set_effect(
            pdweffect,
            if can_accept {
                DROPEFFECT_COPY
            } else {
                DROPEFFECT_NONE
            },
        );
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        window::set_drop_hover(&self.ctx, false);
        Ok(())
    }

    fn Drop(
        &self,
        pdataobj: Option<&IDataObject>,
        _grfkeystate: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        pdweffect: *mut DROPEFFECT,
    ) -> Result<()> {
        window::set_drop_hover(&self.ctx, false);

        if window::is_dragging_out(&self.ctx) {
            set_effect(pdweffect, DROPEFFECT_NONE);
            return Ok(());
        }

        let Some(data_obj) = pdataobj else {
            set_effect(pdweffect, DROPEFFECT_NONE);
            return Ok(());
        };

        let Some((fmt_name, payload)) = extract_data_object_payload(data_obj) else {
            set_effect(pdweffect, DROPEFFECT_NONE);
            return Ok(());
        };

        log_info(&format!("Inbound drop accepted format: {fmt_name}"));
        window::handle_inbound_payload(&self.ctx, payload);
        set_effect(pdweffect, DROPEFFECT_COPY);
        Ok(())
    }
}

/// Reads the highest-priority supported payload from the Windows clipboard using bounded
/// `OpenClipboard` retries and an RAII `CloseClipboard` guard.
pub fn read_clipboard_payload(
    hwnd: HWND,
) -> std::result::Result<Option<(&'static str, InboundPayload)>, String> {
    let mut opened = false;
    for attempt in 0..5 {
        // SAFETY: STA window HWND opening the Windows clipboard briefly.
        if unsafe { OpenClipboard(hwnd) }.is_ok() {
            opened = true;
            break;
        }
        if attempt < 4 {
            thread::sleep(Duration::from_millis(10));
        }
    }
    if !opened {
        return Err(
            "Clipboard is locked by another application (OpenClipboard denied)".to_string(),
        );
    }
    let _clip_guard = ClipboardGuard;
    let fmts = RegisteredFormats::query();

    // SAFETY: Clipboard handle data belongs to Windows and MUST NOT be freed by caller.
    unsafe {
        if IsClipboardFormatAvailable(u32::from(CF_HDROP.0)).is_ok() {
            if let Ok(handle) = GetClipboardData(u32::from(CF_HDROP.0)) {
                let paths = extract_hdrop_handle(HDROP(handle.0));
                if !paths.is_empty() {
                    return Ok(Some(("CF_HDROP", InboundPayload::Paths(paths))));
                }
            }
        }

        if fmts.cf_png != 0 && IsClipboardFormatAvailable(u32::from(fmts.cf_png)).is_ok() {
            if let Ok(handle) = GetClipboardData(u32::from(fmts.cf_png)) {
                if let Some(bytes) = read_hglobal_bounded(HGLOBAL(handle.0), MAX_TEMP_ITEM_BYTES) {
                    if !bytes.is_empty() {
                        return Ok(Some(("PNG", InboundPayload::RawPng(bytes))));
                    }
                }
            }
        }

        for (fmt_id, label) in [(CF_DIBV5.0, "CF_DIBV5"), (CF_DIB.0, "CF_DIB")] {
            if IsClipboardFormatAvailable(u32::from(fmt_id)).is_ok() {
                if let Ok(handle) = GetClipboardData(u32::from(fmt_id)) {
                    if let Some(bytes) =
                        read_hglobal_bounded(HGLOBAL(handle.0), MAX_DIB_STGMEDIUM_BYTES)
                    {
                        if !bytes.is_empty() {
                            return Ok(Some((label, InboundPayload::RawDib(bytes))));
                        }
                    }
                }
            }
        }

        if fmts.cf_ineturl_w != 0
            && IsClipboardFormatAvailable(u32::from(fmts.cf_ineturl_w)).is_ok()
        {
            if let Ok(handle) = GetClipboardData(u32::from(fmts.cf_ineturl_w)) {
                if let Some(text) = read_wide_hglobal(HGLOBAL(handle.0), MAX_TEMP_ITEM_BYTES) {
                    if let Some(url) = clean_ineturl(&text) {
                        return Ok(Some(("CFSTR_INETURLW", InboundPayload::Url(url))));
                    }
                }
            }
        }

        if IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT.0)).is_ok() {
            if let Ok(handle) = GetClipboardData(u32::from(CF_UNICODETEXT.0)) {
                if let Some(text) = read_wide_hglobal(HGLOBAL(handle.0), MAX_TEMP_ITEM_BYTES) {
                    if let Some(payload) = classify_unicode_text(text) {
                        return Ok(Some(("CF_UNICODETEXT", payload)));
                    }
                }
            }
        }
    }

    Ok(None)
}

fn register_cf(name: PCWSTR) -> u16 {
    // SAFETY: Static NUL-terminated clipboard format name.
    unsafe { RegisterClipboardFormatW(name) as u16 }
}

fn set_effect(out: *mut DROPEFFECT, effect: DROPEFFECT) {
    if !out.is_null() {
        // SAFETY: Out-pointer provided by COM DoDragDrop.
        unsafe {
            *out = effect;
        }
    }
}

fn hglobal_formatetc(cf: u16) -> FORMATETC {
    FORMATETC {
        cfFormat: cf,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn query_format(data_obj: &IDataObject, cf: u16) -> bool {
    if cf == 0 {
        return false;
    }
    let fmt = hglobal_formatetc(cf);
    // SAFETY: Valid FORMATETC passed to QueryGetData.
    unsafe { data_obj.QueryGetData(&fmt) == S_OK }
}

fn has_supported_format(pdataobj: Option<&IDataObject>) -> bool {
    let Some(data_obj) = pdataobj else {
        return false;
    };
    let fmts = RegisteredFormats::query();
    query_format(data_obj, CF_HDROP.0)
        || query_format(data_obj, fmts.cf_png)
        || query_format(data_obj, CF_DIBV5.0)
        || query_format(data_obj, CF_DIB.0)
        || query_format(data_obj, fmts.cf_filedescriptor_w)
        || query_format(data_obj, fmts.cf_ineturl_w)
        || query_format(data_obj, CF_UNICODETEXT.0)
}

fn extract_data_object_payload(data_obj: &IDataObject) -> Option<(&'static str, InboundPayload)> {
    let fmts = RegisteredFormats::query();

    // 1. CF_HDROP (highest priority local/UNC filesystem paths)
    let paths = extract_hdrop_from_data(data_obj);
    if !paths.is_empty() {
        return Some(("CF_HDROP", InboundPayload::Paths(paths)));
    }

    // 2. "PNG" (raw compressed PNG stream from clipboard/browser)
    if let Some(png_bytes) = get_hglobal_bytes(data_obj, fmts.cf_png, MAX_TEMP_ITEM_BYTES) {
        if !png_bytes.is_empty() {
            return Some(("PNG", InboundPayload::RawPng(png_bytes)));
        }
    }

    // 3. CF_DIBV5 / CF_DIB
    for (cf, label) in [(CF_DIBV5.0, "CF_DIBV5"), (CF_DIB.0, "CF_DIB")] {
        if let Some(dib_bytes) = get_hglobal_bytes(data_obj, cf, MAX_DIB_STGMEDIUM_BYTES) {
            if !dib_bytes.is_empty() {
                return Some((label, InboundPayload::RawDib(dib_bytes)));
            }
        }
    }

    // 4. CFSTR_FILEDESCRIPTORW + CFSTR_FILECONTENTS (offline browser/archive streams)
    if let Some(files) = extract_virtual_files(data_obj, &fmts) {
        if !files.is_empty() {
            return Some(("CFSTR_FILECONTENTS", InboundPayload::VirtualFiles(files)));
        }
    }

    // 5. CFSTR_INETURLW
    if let Some(raw_url) = get_wide_text(data_obj, fmts.cf_ineturl_w) {
        if let Some(url) = clean_ineturl(&raw_url) {
            return Some(("CFSTR_INETURLW", InboundPayload::Url(url)));
        }
    }

    // 6. CF_UNICODETEXT
    if let Some(raw_text) = get_wide_text(data_obj, CF_UNICODETEXT.0) {
        if let Some(payload) = classify_unicode_text(raw_text) {
            return Some(("CF_UNICODETEXT", payload));
        }
    }

    None
}

fn extract_hdrop_from_data(data_obj: &IDataObject) -> Vec<PathBuf> {
    let fmt = hglobal_formatetc(CF_HDROP.0);
    // SAFETY: Queries CF_HDROP and guards STGMEDIUM release via StgMediumGuard.
    unsafe {
        let Ok(medium) = data_obj.GetData(&fmt) else {
            return Vec::new();
        };
        let guard = StgMediumGuard(medium);
        if guard.0.tymed == TYMED_HGLOBAL.0 as u32 && !guard.0.u.hGlobal.is_invalid() {
            extract_hdrop_handle(HDROP(guard.0.u.hGlobal.0))
        } else {
            Vec::new()
        }
    }
}

unsafe fn extract_hdrop_handle(hdrop: HDROP) -> Vec<PathBuf> {
    let count = DragQueryFileW(hdrop, u32::MAX, None);
    let mut paths = Vec::with_capacity((count as usize).min(MAX_DESCRIPTORS_COUNT));
    for idx in 0..count {
        let len = DragQueryFileW(hdrop, idx, None);
        if len == 0 {
            continue;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = DragQueryFileW(hdrop, idx, Some(&mut buf));
        if copied > 0 {
            let s = String::from_utf16_lossy(&buf[..copied as usize]);
            paths.push(PathBuf::from(s));
        }
    }
    paths
}

fn get_hglobal_bytes(data_obj: &IDataObject, cf: u16, max_bytes: usize) -> Option<Vec<u8>> {
    if cf == 0 {
        return None;
    }
    let fmt = hglobal_formatetc(cf);
    // SAFETY: Queries TYMED_HGLOBAL data and releases STGMEDIUM via StgMediumGuard.
    unsafe {
        let medium = data_obj.GetData(&fmt).ok()?;
        let guard = StgMediumGuard(medium);
        if guard.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        read_hglobal_bounded(guard.0.u.hGlobal, max_bytes)
    }
}

fn get_wide_text(data_obj: &IDataObject, cf: u16) -> Option<String> {
    if cf == 0 {
        return None;
    }
    let fmt = hglobal_formatetc(cf);
    // SAFETY: Queries TYMED_HGLOBAL UTF-16 text and releases STGMEDIUM via StgMediumGuard.
    unsafe {
        let medium = data_obj.GetData(&fmt).ok()?;
        let guard = StgMediumGuard(medium);
        if guard.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        read_wide_hglobal(guard.0.u.hGlobal, MAX_TEMP_ITEM_BYTES)
    }
}

unsafe fn read_hglobal_bounded(hglobal: HGLOBAL, max_bytes: usize) -> Option<Vec<u8>> {
    if hglobal.is_invalid() {
        return None;
    }
    let size = GlobalSize(hglobal);
    if size == 0 {
        return None;
    }
    if size > max_bytes {
        log_warn(&format!(
            "Rejected inbound payload ({size} bytes > {max_bytes} byte limit)"
        ));
        return None;
    }
    let ptr = GlobalLock(hglobal);
    if ptr.is_null() {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr.cast::<u8>(), size);
    let out = slice.to_vec();
    let _ = GlobalUnlock(hglobal);
    Some(out)
}

unsafe fn read_wide_hglobal(hglobal: HGLOBAL, max_bytes: usize) -> Option<String> {
    let raw = read_hglobal_bounded(hglobal, max_bytes)?;
    let unit_count = raw.len() / 2;
    if unit_count == 0 {
        return None;
    }
    let mut units = Vec::with_capacity(unit_count);
    for pair in raw.as_chunks::<2>().0 {
        let u = u16::from_le_bytes(*pair);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    if units.is_empty() {
        None
    } else {
        Some(String::from_utf16_lossy(&units))
    }
}

fn extract_virtual_files(
    data_obj: &IDataObject,
    fmts: &RegisteredFormats,
) -> Option<Vec<(String, Vec<u8>)>> {
    if fmts.cf_filedescriptor_w == 0 || fmts.cf_filecontents == 0 {
        return None;
    }

    let desc_fmt = hglobal_formatetc(fmts.cf_filedescriptor_w);
    // SAFETY: Reads FILEGROUPDESCRIPTORW array with explicit GlobalSize bounds validation.
    unsafe {
        let medium = data_obj.GetData(&desc_fmt).ok()?;
        let guard = StgMediumGuard(medium);
        if guard.0.tymed != TYMED_HGLOBAL.0 as u32 || guard.0.u.hGlobal.is_invalid() {
            return None;
        }

        let hglobal = guard.0.u.hGlobal;
        let global_bytes = GlobalSize(hglobal);
        if global_bytes < size_of::<u32>() {
            return None;
        }

        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return None;
        }
        let fgd_header = ptr.cast::<FILEGROUPDESCRIPTORW>();
        let item_count = ((*fgd_header).cItems as usize).min(MAX_DESCRIPTORS_COUNT);
        let desc_entry_size = size_of::<windows::Win32::UI::Shell::FILEDESCRIPTORW>();
        let required = size_of::<u32>().saturating_add(item_count.saturating_mul(desc_entry_size));
        if global_bytes < required || item_count == 0 {
            let _ = GlobalUnlock(hglobal);
            return None;
        }

        let fgd_base = ptr.cast::<u8>().add(size_of::<u32>())
            as *const windows::Win32::UI::Shell::FILEDESCRIPTORW;
        let mut results = Vec::new();
        let mut total_bytes = 0usize;

        for idx in 0..item_count {
            let desc = ptr::read_unaligned(fgd_base.add(idx));
            if (desc.dwFlags & FD_ATTRIBUTES_FLAG) != 0
                && (desc.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0
            {
                continue;
            }
            if (desc.dwFlags & FD_FILESIZE_FLAG) != 0 {
                let declared = (u64::from(desc.nFileSizeHigh) << 32) | u64::from(desc.nFileSizeLow);
                if declared > MAX_TEMP_ITEM_BYTES as u64 {
                    log_warn(&format!(
                        "Skipped virtual file #{} exceeding {MAX_TEMP_ITEM_BYTES} byte item cap",
                        idx
                    ));
                    continue;
                }
            }

            let c_file_name = desc.cFileName;
            let name_end = c_file_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(c_file_name.len());
            let name = String::from_utf16_lossy(&c_file_name[..name_end]);

            let remaining_budget = MAX_VIRTUAL_DROP_TOTAL_BYTES.saturating_sub(total_bytes);
            let item_budget = MAX_TEMP_ITEM_BYTES.min(remaining_budget);
            if item_budget == 0 {
                log_warn("Stopped virtual file drop after hitting 100 MB total batch cap");
                break;
            }

            if let Some(bytes) =
                read_file_contents_item(data_obj, fmts.cf_filecontents, idx as i32, item_budget)
            {
                total_bytes = total_bytes.saturating_add(bytes.len());
                results.push((name, bytes));
            }
        }

        let _ = GlobalUnlock(hglobal);
        if results.is_empty() {
            None
        } else {
            Some(results)
        }
    }
}

unsafe fn read_file_contents_item(
    data_obj: &IDataObject,
    cf_filecontents: u16,
    lindex: i32,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    let fmt = FORMATETC {
        cfFormat: cf_filecontents,
        ptd: ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex,
        tymed: (TYMED_ISTREAM.0 | TYMED_HGLOBAL.0) as u32,
    };

    let medium = data_obj.GetData(&fmt).ok()?;
    let guard = StgMediumGuard(medium);

    if guard.0.tymed == TYMED_HGLOBAL.0 as u32 {
        return read_hglobal_bounded(guard.0.u.hGlobal, max_bytes);
    }

    if guard.0.tymed == TYMED_ISTREAM.0 as u32 {
        let stream = guard.0.u.pstm.as_ref()?;
        return read_istream_bounded(stream, max_bytes);
    }

    None
}

unsafe fn read_istream_bounded(stream: &IStream, max_bytes: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = vec![0u8; STREAM_CHUNK_BYTES];

    loop {
        let mut read_bytes = 0u32;
        let hr = stream.Read(
            chunk.as_mut_ptr().cast::<c_void>(),
            chunk.len() as u32,
            Some(&mut read_bytes),
        );
        if hr.is_err() && hr != S_FALSE {
            log_warn(&format!("IStream::Read failed for virtual drop: {hr}"));
            return None;
        }
        let n = read_bytes as usize;
        if n == 0 {
            break;
        }
        if out.len().saturating_add(n) > max_bytes {
            log_warn(&format!(
                "Rejected virtual file stream exceeding {max_bytes} byte cap"
            ));
            return None;
        }
        out.extend_from_slice(&chunk[..n]);
        if hr == S_FALSE && n < chunk.len() {
            break;
        }
    }

    Some(out)
}

fn clean_ineturl(raw: &str) -> Option<String> {
    let trimmed = raw
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?
        .to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn classify_unicode_text(raw: String) -> Option<InboundPayload> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let is_single_line = !trimmed.contains(['\r', '\n']);
    let has_whitespace = trimmed.chars().any(char::is_whitespace);
    let lower = trimmed.to_ascii_lowercase();
    if is_single_line
        && !has_whitespace
        && (lower.starts_with("http://") || lower.starts_with("https://"))
    {
        return Some(InboundPayload::Url(trimmed.to_string()));
    }

    Some(InboundPayload::Text(raw))
}
