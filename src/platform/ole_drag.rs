use std::cell::{Cell, RefCell};
use std::mem::{size_of, ManuallyDrop};
use std::path::PathBuf;
use std::ptr;
use std::sync::Arc;

use windows::core::{w, HRESULT, PCWSTR};
use windows::Win32::Foundation::{
    BOOL, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, DV_E_FORMATETC,
    DV_E_LINDEX, DV_E_TYMED, E_INVALIDARG, E_NOTIMPL, HANDLE, HGLOBAL, HWND,
    OLE_E_ADVISENOTSUPPORTED, POINT, S_FALSE, S_OK,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HGDIOBJ};
use windows::Win32::System::Com::{
    CoCreateInstance, IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC,
    IEnumFORMATETC_Impl, IEnumSTATDATA, CLSCTX_INPROC_SERVER, DATADIR_GET, DVASPECT_CONTENT,
    FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_GDI, TYMED_HGLOBAL, TYMED_ISTORAGE, TYMED_ISTREAM,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
};
use windows::Win32::System::Ole::{
    IDropSource, IDropSource_Impl, OleDuplicateData, ReleaseStgMedium, CF_HDROP, CF_UNICODETEXT,
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_MOVE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{
    CLSID_DragDropHelper, IDragSourceHelper, SHDoDragDrop, DROPFILES, SHDRAGIMAGE,
};
use windows_core::{implement, ComObject, Result};

use floater::core::model::strip_extended_prefix_if_short;

use crate::platform::lifecycle::log_warn;

/// Outbound format-isolated payload handed to [`start_shelf_drag`].
#[derive(Debug, Clone)]
pub enum OutboundDragPayload {
    SingleText(String),
    SingleUrl(String),
    Files {
        paths: Arc<[PathBuf]>,
        allow_move: bool,
    },
}

/// Result of an outbound `SHDoDragDrop` loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOutcome {
    Cancelled,
    DroppedCopy,
    DroppedMove,
}

#[implement(IEnumFORMATETC)]
struct FloaterEnumFormatEtc {
    formats: Vec<FORMATETC>,
    index: Cell<usize>,
}

impl FloaterEnumFormatEtc {
    fn new(formats: Vec<FORMATETC>) -> Self {
        Self {
            formats,
            index: Cell::new(0),
        }
    }
}

impl IEnumFORMATETC_Impl for FloaterEnumFormatEtc_Impl {
    fn Next(&self, celt: u32, rgelt: *mut FORMATETC, pceltfetched: *mut u32) -> HRESULT {
        if rgelt.is_null() {
            return E_INVALIDARG;
        }
        if celt > 1 && pceltfetched.is_null() {
            return E_INVALIDARG;
        }

        let start = self.index.get();
        let remaining = self.formats.len().saturating_sub(start);
        let count = remaining.min(celt as usize);

        // SAFETY: Caller supplies array `rgelt` with capacity for at least `celt` FORMATETC items.
        unsafe {
            for i in 0..count {
                *rgelt.add(i) = self.formats[start + i];
            }
            if !pceltfetched.is_null() {
                *pceltfetched = count as u32;
            }
        }
        self.index.set(start + count);

        if count == celt as usize {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Skip(&self, celt: u32) -> Result<()> {
        let next = self.index.get().saturating_add(celt as usize);
        if next <= self.formats.len() {
            self.index.set(next);
            Ok(())
        } else {
            self.index.set(self.formats.len());
            Err(S_FALSE.into())
        }
    }

    fn Reset(&self) -> Result<()> {
        self.index.set(0);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumFORMATETC> {
        let clone = ComObject::new(FloaterEnumFormatEtc {
            formats: self.formats.clone(),
            index: Cell::new(self.index.get()),
        });
        Ok(clone.to_interface())
    }
}

#[implement(IDataObject)]
struct FloaterDataObject {
    payload: OutboundDragPayload,
    cf_preferred_drop_effect: u16,
    cf_performed_drop_effect: u16,
    cf_logical_performed_drop_effect: u16,
    cf_ineturl_w: u16,
    dynamic_store: RefCell<Vec<(FORMATETC, STGMEDIUM)>>,
}

impl FloaterDataObject {
    fn new(payload: OutboundDragPayload) -> Self {
        Self {
            payload,
            cf_preferred_drop_effect: register_cf(w!("Preferred DropEffect")),
            cf_performed_drop_effect: register_cf(w!("Performed DropEffect")),
            cf_logical_performed_drop_effect: register_cf(w!("Logical Performed DropEffect")),
            cf_ineturl_w: register_cf(w!("UniformResourceLocatorW")),
            dynamic_store: RefCell::new(Vec::new()),
        }
    }

    fn resolve_performed_effect(&self) -> Option<u32> {
        let store = self.dynamic_store.borrow();
        if let Some(effect) = find_u32_effect(&store, self.cf_performed_drop_effect) {
            return Some(effect);
        }
        if let Some(effect) = find_u32_effect(&store, self.cf_logical_performed_drop_effect) {
            return Some(effect);
        }
        None
    }

    fn matches_static_hdrop(&self, fmt: &FORMATETC) -> bool {
        matches!(self.payload, OutboundDragPayload::Files { .. })
            && fmt.cfFormat == CF_HDROP.0
            && fmt.dwAspect == DVASPECT_CONTENT.0
            && (fmt.lindex == -1 || fmt.lindex == 0)
            && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0
    }

    fn matches_static_preferred(&self, fmt: &FORMATETC) -> bool {
        matches!(self.payload, OutboundDragPayload::Files { .. })
            && self.cf_preferred_drop_effect != 0
            && fmt.cfFormat == self.cf_preferred_drop_effect
            && fmt.dwAspect == DVASPECT_CONTENT.0
            && (fmt.lindex == -1 || fmt.lindex == 0)
            && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0
    }

    fn matches_static_unicodetext(&self, fmt: &FORMATETC) -> bool {
        matches!(
            self.payload,
            OutboundDragPayload::SingleText(_) | OutboundDragPayload::SingleUrl(_)
        ) && fmt.cfFormat == CF_UNICODETEXT.0
            && fmt.dwAspect == DVASPECT_CONTENT.0
            && (fmt.lindex == -1 || fmt.lindex == 0)
            && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0
    }

    fn matches_static_ineturl(&self, fmt: &FORMATETC) -> bool {
        matches!(self.payload, OutboundDragPayload::SingleUrl(_))
            && self.cf_ineturl_w != 0
            && fmt.cfFormat == self.cf_ineturl_w
            && fmt.dwAspect == DVASPECT_CONTENT.0
            && (fmt.lindex == -1 || fmt.lindex == 0)
            && (fmt.tymed & TYMED_HGLOBAL.0 as u32) != 0
    }
}

impl Drop for FloaterDataObject {
    fn drop(&mut self) {
        for (_, mut medium) in self.dynamic_store.get_mut().drain(..) {
            // SAFETY: Releases owned STGMEDIUMs stored via SetData(fRelease = TRUE).
            unsafe {
                ReleaseStgMedium(&mut medium);
            }
        }
    }
}

impl IDataObject_Impl for FloaterDataObject_Impl {
    fn GetData(&self, pformatetcin: *const FORMATETC) -> Result<STGMEDIUM> {
        if pformatetcin.is_null() {
            return Err(E_INVALIDARG.into());
        }
        // SAFETY: Validated non-null FORMATETC pointer from caller.
        let req = unsafe { &*pformatetcin };
        if req.dwAspect != DVASPECT_CONTENT.0 {
            return Err(DV_E_FORMATETC.into());
        }
        if req.lindex != -1 && req.lindex != 0 {
            return Err(DV_E_LINDEX.into());
        }

        if self.matches_static_hdrop(req) {
            if let OutboundDragPayload::Files { paths, .. } = &self.payload {
                let hglobal = build_dropfiles_hglobal(paths)?;
                return Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
        }

        if self.matches_static_preferred(req) {
            let hglobal = alloc_u32_hglobal(DROPEFFECT_COPY.0)?;
            return Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: ManuallyDrop::new(None),
            });
        }

        if self.matches_static_unicodetext(req) {
            let text = match &self.payload {
                OutboundDragPayload::SingleText(t) => t.as_str(),
                OutboundDragPayload::SingleUrl(u) => u.as_str(),
                OutboundDragPayload::Files { .. } => "",
            };
            let hglobal = build_wide_text_hglobal(text)?;
            return Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: hglobal },
                pUnkForRelease: ManuallyDrop::new(None),
            });
        }

        if self.matches_static_ineturl(req) {
            if let OutboundDragPayload::SingleUrl(url) = &self.payload {
                let hglobal = build_wide_text_hglobal(url)?;
                return Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
        }

        let store = self.dynamic_store.borrow();
        if let Some((stored_fmt, stored_med)) = store.iter().find(|(f, _)| same_formatetc(f, req)) {
            return duplicate_stgmedium(stored_fmt, stored_med);
        }

        Err(DV_E_FORMATETC.into())
    }

    fn GetDataHere(&self, _pformatetc: *const FORMATETC, _pmedium: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
        if pformatetc.is_null() {
            return E_INVALIDARG;
        }
        // SAFETY: Validated non-null FORMATETC pointer from caller.
        let req = unsafe { &*pformatetc };
        if req.dwAspect != DVASPECT_CONTENT.0 {
            return DV_E_FORMATETC;
        }
        if self.matches_static_hdrop(req)
            || self.matches_static_preferred(req)
            || self.matches_static_unicodetext(req)
            || self.matches_static_ineturl(req)
        {
            return S_OK;
        }
        if self
            .dynamic_store
            .borrow()
            .iter()
            .any(|(f, _)| same_formatetc(f, req))
        {
            return S_OK;
        }
        DV_E_FORMATETC
    }

    fn GetCanonicalFormatEtc(
        &self,
        _pformatectin: *const FORMATETC,
        pformatetcout: *mut FORMATETC,
    ) -> HRESULT {
        if !pformatetcout.is_null() {
            // SAFETY: Caller supplies out-pointer for canonical FORMATETC.
            unsafe {
                (*pformatetcout).ptd = ptr::null_mut();
            }
        }
        E_NOTIMPL
    }

    fn SetData(
        &self,
        pformatetc: *const FORMATETC,
        pmedium: *const STGMEDIUM,
        frelease: BOOL,
    ) -> Result<()> {
        if pformatetc.is_null() || pmedium.is_null() {
            return Err(E_INVALIDARG.into());
        }
        if !frelease.as_bool() {
            return Err(E_NOTIMPL.into());
        }

        // SAFETY: Both pointers validated non-null; `frelease == TRUE` transfers medium ownership.
        let mut fmt = unsafe { *pformatetc };
        fmt.ptd = ptr::null_mut();
        let incoming = unsafe { ptr::read(pmedium) };

        let mut store = self.dynamic_store.borrow_mut();
        if let Some((_, existing_med)) = store.iter_mut().find(|(f, _)| same_formatetc(f, &fmt)) {
            let mut old = std::mem::replace(existing_med, incoming);
            // SAFETY: Replaced medium was owned by FloaterDataObject.
            unsafe {
                ReleaseStgMedium(&mut old);
            }
        } else {
            store.push((fmt, incoming));
        }

        Ok(())
    }

    fn EnumFormatEtc(&self, dwdirection: u32) -> Result<IEnumFORMATETC> {
        if dwdirection != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }

        let mut formats = Vec::new();
        match &self.payload {
            OutboundDragPayload::Files { .. } => {
                formats.push(FORMATETC {
                    cfFormat: CF_HDROP.0,
                    ptd: ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                });
                if self.cf_preferred_drop_effect != 0 {
                    formats.push(FORMATETC {
                        cfFormat: self.cf_preferred_drop_effect,
                        ptd: ptr::null_mut(),
                        dwAspect: DVASPECT_CONTENT.0,
                        lindex: -1,
                        tymed: TYMED_HGLOBAL.0 as u32,
                    });
                }
            }
            OutboundDragPayload::SingleText(_) => {
                formats.push(FORMATETC {
                    cfFormat: CF_UNICODETEXT.0,
                    ptd: ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                });
            }
            OutboundDragPayload::SingleUrl(_) => {
                formats.push(FORMATETC {
                    cfFormat: CF_UNICODETEXT.0,
                    ptd: ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                });
                if self.cf_ineturl_w != 0 {
                    formats.push(FORMATETC {
                        cfFormat: self.cf_ineturl_w,
                        ptd: ptr::null_mut(),
                        dwAspect: DVASPECT_CONTENT.0,
                        lindex: -1,
                        tymed: TYMED_HGLOBAL.0 as u32,
                    });
                }
            }
        }

        for (fmt, _) in self.dynamic_store.borrow().iter() {
            if !formats.iter().any(|existing| same_formatetc(existing, fmt)) {
                formats.push(*fmt);
            }
        }

        let enumerator = ComObject::new(FloaterEnumFormatEtc::new(formats));
        Ok(enumerator.to_interface())
    }

    fn DAdvise(
        &self,
        _pformatetc: *const FORMATETC,
        _advf: u32,
        _padvsink: Option<&IAdviseSink>,
    ) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _dwconnection: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct FloaterDropSource {
    was_drop: Cell<bool>,
}

impl FloaterDropSource {
    fn new() -> Self {
        Self {
            was_drop: Cell::new(false),
        }
    }
}

impl IDropSource_Impl for FloaterDropSource_Impl {
    fn QueryContinueDrag(&self, fescapepressed: BOOL, grfkeystate: MODIFIERKEYS_FLAGS) -> HRESULT {
        if fescapepressed.as_bool() || (grfkeystate.0 & MK_RBUTTON.0) != 0 {
            self.was_drop.set(false);
            return DRAGDROP_S_CANCEL;
        }
        if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
            self.was_drop.set(true);
            return DRAGDROP_S_DROP;
        }
        S_OK
    }

    fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

/// Runs modal `SHDoDragDrop` over `payload` with a Windows Shell drag ghost bitmap.
pub fn start_shelf_drag(
    hwnd: HWND,
    payload: OutboundDragPayload,
    sh_drag_image: SHDRAGIMAGE,
) -> std::result::Result<DragOutcome, String> {
    let allow_move = match &payload {
        OutboundDragPayload::Files { paths, allow_move } => {
            if paths.is_empty() {
                free_drag_bitmap(sh_drag_image.hbmpDragImage);
                return Ok(DragOutcome::Cancelled);
            }
            *allow_move
        }
        OutboundDragPayload::SingleText(_) | OutboundDragPayload::SingleUrl(_) => false,
    };

    let data_com = ComObject::new(FloaterDataObject::new(payload));
    let data_iface: IDataObject = data_com.to_interface();

    let source_com = ComObject::new(FloaterDropSource::new());
    let source_iface: IDropSource = source_com.to_interface();

    // SAFETY: `CLSID_DragDropHelper::InitializeFromBitmap` takes HBITMAP ownership only on S_OK.
    unsafe {
        match CoCreateInstance::<_, IDragSourceHelper>(
            &CLSID_DragDropHelper,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            Ok(helper) => {
                if let Err(err) = helper.InitializeFromBitmap(&sh_drag_image, &data_iface) {
                    free_drag_bitmap(sh_drag_image.hbmpDragImage);
                    log_warn(&format!(
                        "IDragSourceHelper::InitializeFromBitmap failed: {err}"
                    ));
                }
            }
            Err(err) => {
                free_drag_bitmap(sh_drag_image.hbmpDragImage);
                log_warn(&format!(
                    "CoCreateInstance(CLSID_DragDropHelper) failed: {err}"
                ));
            }
        }

        let allowed_effects = if allow_move {
            DROPEFFECT_COPY | DROPEFFECT_MOVE
        } else {
            DROPEFFECT_COPY
        };

        let res = SHDoDragDrop(hwnd, &data_iface, &source_iface, allowed_effects);

        let Ok(out_effect) = res else {
            return Ok(DragOutcome::Cancelled);
        };
        if !source_com.was_drop.get() {
            return Ok(DragOutcome::Cancelled);
        }

        let performed = data_com.resolve_performed_effect().unwrap_or(out_effect.0);
        if allow_move && (performed & DROPEFFECT_MOVE.0) != 0 {
            Ok(DragOutcome::DroppedMove)
        } else if (performed & (DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0)) != 0 {
            Ok(DragOutcome::DroppedCopy)
        } else {
            Ok(DragOutcome::Cancelled)
        }
    }
}

fn free_drag_bitmap(hbmp: HBITMAP) {
    if !hbmp.is_invalid() {
        // SAFETY: Caller owns the un-transferred preview bitmap handle.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
        }
    }
}

fn register_cf(name: PCWSTR) -> u16 {
    // SAFETY: Valid static NUL-terminated format name string.
    let id = unsafe { RegisterClipboardFormatW(name) };
    id as u16
}

fn same_formatetc(a: &FORMATETC, b: &FORMATETC) -> bool {
    a.cfFormat == b.cfFormat
        && a.dwAspect == b.dwAspect
        && a.lindex == b.lindex
        && (a.tymed & b.tymed) != 0
}

fn find_u32_effect(store: &[(FORMATETC, STGMEDIUM)], cf_format: u16) -> Option<u32> {
    if cf_format == 0 {
        return None;
    }
    let (_, medium) = store
        .iter()
        .find(|(fmt, med)| fmt.cfFormat == cf_format && med.tymed == TYMED_HGLOBAL.0 as u32)?;

    // SAFETY: Reads 4-byte DWORD stored inside HGLOBAL if non-null.
    unsafe {
        let hglobal = medium.u.hGlobal;
        if hglobal.is_invalid() {
            return None;
        }
        let locked = GlobalLock(hglobal);
        if locked.is_null() {
            return None;
        }
        let val = *locked.cast::<u32>();
        let _ = GlobalUnlock(hglobal);
        Some(val)
    }
}

fn build_dropfiles_hglobal(paths: &[PathBuf]) -> Result<HGLOBAL> {
    let mut wide_paths: Vec<u16> = Vec::new();
    for path in paths {
        let lossy = path.to_string_lossy();
        let trimmed = strip_extended_prefix_if_short(&lossy);
        wide_paths.extend(trimmed.encode_utf16());
        wide_paths.push(0);
    }
    wide_paths.push(0); // Double-NUL terminator required by DROPFILES.

    let header_bytes = size_of::<DROPFILES>();
    let total_bytes = header_bytes + wide_paths.len() * size_of::<u16>();

    // SAFETY: Allocates moveable zeroed HGLOBAL, writes packed DROPFILES header + UTF-16 paths.
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes)?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Err(E_INVALIDARG.into());
        }

        let df = DROPFILES {
            pFiles: header_bytes as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: BOOL(0),
            fWide: BOOL(1),
        };
        ptr::write_unaligned(ptr.cast::<DROPFILES>(), df);
        let dst_u16 = ptr.cast::<u8>().add(header_bytes).cast::<u16>();
        ptr::copy_nonoverlapping(wide_paths.as_ptr(), dst_u16, wide_paths.len());

        let _ = GlobalUnlock(hglobal);
        Ok(hglobal)
    }
}

fn build_wide_text_hglobal(text: &str) -> Result<HGLOBAL> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let total_bytes = wide.len() * size_of::<u16>();

    // SAFETY: Allocates moveable zeroed HGLOBAL and copies NUL-terminated UTF-16 text.
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes)?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Err(E_INVALIDARG.into());
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), ptr.cast::<u16>(), wide.len());
        let _ = GlobalUnlock(hglobal);
        Ok(hglobal)
    }
}

fn alloc_u32_hglobal(value: u32) -> Result<HGLOBAL> {
    // SAFETY: Allocates moveable 4-byte HGLOBAL containing `value`.
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, size_of::<u32>())?;
        let ptr = GlobalLock(hglobal);
        if ptr.is_null() {
            return Err(E_INVALIDARG.into());
        }
        ptr::write_unaligned(ptr.cast::<u32>(), value);
        let _ = GlobalUnlock(hglobal);
        Ok(hglobal)
    }
}

fn duplicate_stgmedium(fmt: &FORMATETC, med: &STGMEDIUM) -> Result<STGMEDIUM> {
    // SAFETY: Duplicates stored HGLOBAL/HBITMAP handles via OleDuplicateData or clones COM stream/storage.
    unsafe {
        match med.tymed {
            t if t == TYMED_HGLOBAL.0 as u32 => {
                let dup = OleDuplicateData(
                    HANDLE(med.u.hGlobal.0),
                    windows::Win32::System::Ole::CLIPBOARD_FORMAT(fmt.cfFormat),
                    GMEM_MOVEABLE,
                );
                if dup.is_invalid() {
                    return Err(DV_E_TYMED.into());
                }
                Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 {
                        hGlobal: HGLOBAL(dup.0),
                    },
                    pUnkForRelease: ManuallyDrop::new(None),
                })
            }
            t if t == TYMED_GDI.0 as u32 => {
                let dup = OleDuplicateData(
                    HANDLE(med.u.hBitmap.0),
                    windows::Win32::System::Ole::CLIPBOARD_FORMAT(fmt.cfFormat),
                    GMEM_MOVEABLE,
                );
                if dup.is_invalid() {
                    return Err(DV_E_TYMED.into());
                }
                Ok(STGMEDIUM {
                    tymed: TYMED_GDI.0 as u32,
                    u: STGMEDIUM_0 {
                        hBitmap: HBITMAP(dup.0),
                    },
                    pUnkForRelease: ManuallyDrop::new(None),
                })
            }
            t if t == TYMED_ISTREAM.0 as u32 => {
                let Some(stream) = med.u.pstm.as_ref().cloned() else {
                    return Err(DV_E_TYMED.into());
                };
                Ok(STGMEDIUM {
                    tymed: TYMED_ISTREAM.0 as u32,
                    u: STGMEDIUM_0 {
                        pstm: ManuallyDrop::new(Some(stream)),
                    },
                    pUnkForRelease: ManuallyDrop::new(None),
                })
            }
            t if t == TYMED_ISTORAGE.0 as u32 => {
                let Some(storage) = med.u.pstg.as_ref().cloned() else {
                    return Err(DV_E_TYMED.into());
                };
                Ok(STGMEDIUM {
                    tymed: TYMED_ISTORAGE.0 as u32,
                    u: STGMEDIUM_0 {
                        pstg: ManuallyDrop::new(Some(storage)),
                    },
                    pUnkForRelease: ManuallyDrop::new(None),
                })
            }
            _ => Err(DV_E_TYMED.into()),
        }
    }
}
