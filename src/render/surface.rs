use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{self, NonNull};

use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, AC_SRC_ALPHA,
    AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use floater::core::layout::{PointI, SizeI};

/// Allocates a top-down 32-bit premultiplied BGRA DIB section and presents to a layered HWND.
pub struct CpuSurface {
    hdc: HDC,
    hbmp: HBITMAP,
    prev_obj: HGDIOBJ,
    bits: NonNull<u8>,
    width: i32,
    height: i32,
}

impl CpuSurface {
    /// Creates or resizes the backing DIB surface, swizzles premultiplied RGBA into
    /// premultiplied BGRA, and updates the layered window via `UpdateLayeredWindow`.
    pub fn present(
        slot: &mut Option<Self>,
        hwnd: HWND,
        pos: PointI,
        size: SizeI,
        rgba_premul: &[u8],
    ) -> Result<(), String> {
        if size.width <= 0 || size.height <= 0 {
            return Err("cannot present zero-sized layered surface".to_string());
        }
        let expected_len = (size.width as usize) * (size.height as usize) * 4;
        if rgba_premul.len() != expected_len {
            return Err(format!(
                "pixel buffer size mismatch: got {}, expected {}",
                rgba_premul.len(),
                expected_len
            ));
        }

        let needs_realloc = match slot.as_ref() {
            Some(surface) => surface.width != size.width || surface.height != size.height,
            None => true,
        };
        if needs_realloc {
            *slot = None;
            *slot = Some(Self::allocate(size.width, size.height)?);
        }

        let surface = slot.as_mut().expect("allocated above");
        // SAFETY: `surface.bits` points to `size.width * size.height * 4` bytes owned by `hbmp`.
        unsafe {
            let dst = std::slice::from_raw_parts_mut(surface.bits.as_ptr(), expected_len);
            crate::render::swizzle_premul_rgba_to_bgra(rgba_premul, dst);

            let pt_dst = POINT { x: pos.x, y: pos.y };
            let win_size = SIZE {
                cx: size.width,
                cy: size.height,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            UpdateLayeredWindow(
                hwnd,
                HDC::default(),
                Some(&pt_dst),
                Some(&win_size),
                surface.hdc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .map_err(|err| format!("UpdateLayeredWindow failed: {err}"))?;
        }

        Ok(())
    }

    fn allocate(width: i32, height: i32) -> Result<Self, String> {
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: Default::default(),
        };

        // SAFETY: CreateCompatibleDC / CreateDIBSection / SelectObject paired cleanly with Drop cleanup.
        unsafe {
            let hdc = CreateCompatibleDC(HDC::default());
            if hdc.is_invalid() {
                return Err("CreateCompatibleDC failed".to_string());
            }

            let mut bits: *mut c_void = ptr::null_mut();
            let hbmp = match CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) if !bmp.is_invalid() => bmp,
                Ok(_) => {
                    let _ = DeleteDC(hdc);
                    return Err("CreateDIBSection returned invalid handle".to_string());
                }
                Err(err) => {
                    let _ = DeleteDC(hdc);
                    return Err(format!("CreateDIBSection failed: {err}"));
                }
            };

            let Some(non_null_bits) = NonNull::new(bits.cast::<u8>()) else {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
                let _ = DeleteDC(hdc);
                return Err("CreateDIBSection returned null pixel pointer".to_string());
            };

            let prev_obj = SelectObject(hdc, HGDIOBJ(hbmp.0));
            Ok(Self {
                hdc,
                hbmp,
                prev_obj,
                bits: non_null_bits,
                width,
                height,
            })
        }
    }
}

impl Drop for CpuSurface {
    fn drop(&mut self) {
        // SAFETY: Restore previous GDI object before deleting the DIB section and memory DC.
        unsafe {
            if !self.hdc.is_invalid() {
                if !self.prev_obj.is_invalid() {
                    let _ = SelectObject(self.hdc, self.prev_obj);
                }
                if !self.hbmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.hbmp.0));
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}
