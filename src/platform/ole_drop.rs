use std::path::PathBuf;
use std::rc::Rc;

use windows::Win32::Foundation::{POINTL, S_OK};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, ReleaseStgMedium, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY,
    DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows_core::{implement, Result};

use crate::platform::window::{self, AppContext};

/// Inbound OLE `IDropTarget` accepting `CF_HDROP` files/directories onto the shelf.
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
        let can_accept = !window::is_dragging_out(&self.ctx) && has_cf_hdrop(pdataobj);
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

        let paths = extract_hdrop_paths(data_obj);
        if paths.is_empty() {
            set_effect(pdweffect, DROPEFFECT_NONE);
            return Ok(());
        }

        window::handle_inbound_drop(&self.ctx, paths);
        set_effect(pdweffect, DROPEFFECT_COPY);
        Ok(())
    }
}

fn set_effect(out: *mut DROPEFFECT, effect: DROPEFFECT) {
    if !out.is_null() {
        // SAFETY: Out-pointer provided by COM `DoDragDrop`/`SHDoDragDrop`.
        unsafe {
            *out = effect;
        }
    }
}

fn hdrop_formatetc() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

fn has_cf_hdrop(pdataobj: Option<&IDataObject>) -> bool {
    let Some(data_obj) = pdataobj else {
        return false;
    };
    let fmt = hdrop_formatetc();
    // SAFETY: Valid FORMATETC pointer passed to external IDataObject::QueryGetData.
    unsafe { data_obj.QueryGetData(&fmt) == S_OK }
}

fn extract_hdrop_paths(data_obj: &IDataObject) -> Vec<PathBuf> {
    let fmt = hdrop_formatetc();
    // SAFETY: Queries `CF_HDROP` via `GetData`, extracts paths via `DragQueryFileW`, and
    // unconditionally frees the `STGMEDIUM` via `ReleaseStgMedium`.
    unsafe {
        let Ok(mut medium) = data_obj.GetData(&fmt) else {
            return Vec::new();
        };

        let mut paths = Vec::new();
        if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.is_invalid() {
            let hdrop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(hdrop, u32::MAX, None);
            paths.reserve(count as usize);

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
        }

        ReleaseStgMedium(&mut medium);
        paths
    }
}
