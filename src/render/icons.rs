use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::size_of;

use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PixmapRef, Transform};
use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHGetImageList, SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES,
    SHIL_EXTRALARGE,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

use floater::core::layout::RectF;

/// Bounded LRU icon cache size (`128 * 48 * 48 * 4` = `~1.18 MB` max).
pub const MAX_ICON_CACHE_ENTRIES: usize = 128;
pub const ICON_SPRITE_SIZE: u32 = 48;

pub type IconCacheKey = (String, bool);

/// Caches `48x48` premultiplied RGBA system file/folder icon sprites without retaining `HICON`s.
pub struct IconCache {
    sprites: HashMap<IconCacheKey, Vec<u8>>,
    lru_order: VecDeque<IconCacheKey>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            sprites: HashMap::new(),
            lru_order: VecDeque::new(),
        }
    }

    /// Draws the cached or freshly extracted system icon sprite scaled into `dst`.
    pub fn draw_icon(&mut self, pixmap: &mut Pixmap, ext: &str, is_dir: bool, dst: RectF) {
        let Some(sprite) = self.get_or_load(ext, is_dir) else {
            return;
        };
        let Some(sprite_ref) = PixmapRef::from_bytes(sprite, ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)
        else {
            return;
        };

        let sx = dst.w / ICON_SPRITE_SIZE as f32;
        let sy = dst.h / ICON_SPRITE_SIZE as f32;
        let transform = Transform::from_scale(sx, sy).post_translate(dst.x, dst.y);
        let paint = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..PixmapPaint::default()
        };
        pixmap.draw_pixmap(0, 0, sprite_ref, &paint, transform, None);
    }

    pub fn get_or_load(&mut self, ext: &str, is_dir: bool) -> Option<&[u8]> {
        let normalized_ext = if is_dir {
            String::new()
        } else {
            ext.to_ascii_lowercase()
        };
        let key = (normalized_ext, is_dir);

        if self.sprites.contains_key(&key) {
            self.touch_lru(&key);
            return self.sprites.get(&key).map(Vec::as_slice);
        }

        let sprite = extract_shell_icon_sprite(&key.0, is_dir)?;
        if self.sprites.len() >= MAX_ICON_CACHE_ENTRIES {
            if let Some(evicted) = self.lru_order.pop_front() {
                self.sprites.remove(&evicted);
            }
        }
        self.lru_order.push_back(key.clone());
        self.sprites.insert(key.clone(), sprite);
        self.sprites.get(&key).map(Vec::as_slice)
    }

    fn touch_lru(&mut self, key: &IconCacheKey) {
        if let Some(pos) = self.lru_order.iter().position(|existing| existing == key) {
            self.lru_order.remove(pos);
        }
        self.lru_order.push_back(key.clone());
    }
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new()
    }
}

struct IconGuard(HICON);
impl Drop for IconGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: owned HICON extracted from IImageList::GetIcon.
            unsafe {
                let _ = DestroyIcon(self.0);
            }
        }
    }
}

struct IconInfoGuard(ICONINFO);
impl Drop for IconInfoGuard {
    fn drop(&mut self) {
        // SAFETY: HBITMAP fields came from GetIconInfo and must be deleted once finished.
        unsafe {
            if !self.0.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.0.hbmColor.0));
            }
            if !self.0.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.0.hbmMask.0));
            }
        }
    }
}

struct MemoryDcGuard(HDC);
impl Drop for MemoryDcGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: owned compatible HDC created via CreateCompatibleDC.
            unsafe {
                let _ = DeleteDC(self.0);
            }
        }
    }
}

fn extract_shell_icon_sprite(lowercase_ext: &str, is_dir: bool) -> Option<Vec<u8>> {
    let dummy_name = if is_dir {
        "folder".to_string()
    } else if lowercase_ext.is_empty() {
        "file".to_string()
    } else {
        format!("file.{lowercase_ext}")
    };
    let mut wide: Vec<u16> = dummy_name.encode_utf16().collect();
    wide.push(0);

    let attrs: FILE_FLAGS_AND_ATTRIBUTES = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };

    // SAFETY: Win32 shell image-list lookup using SHGFI_USEFILEATTRIBUTES avoids disk I/O;
    // all returned HICON, ICONINFO bitmaps, and HDC handles are immediately freed by Drop guards.
    unsafe {
        let mut shfi = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attrs,
            Some(&mut shfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX,
        );
        if res == 0 {
            return None;
        }

        let image_list: IImageList = SHGetImageList(SHIL_EXTRALARGE as i32).ok()?;
        let hicon = image_list.GetIcon(shfi.iIcon, ILD_TRANSPARENT.0).ok()?;
        let _icon_guard = IconGuard(hicon);

        let mut icon_info = ICONINFO::default();
        GetIconInfo(hicon, &mut icon_info).ok()?;
        let icon_info = IconInfoGuard(icon_info);

        let hdc = CreateCompatibleDC(HDC::default());
        if hdc.is_invalid() {
            return None;
        }
        let _dc_guard = MemoryDcGuard(hdc);

        if icon_info.0.hbmColor.is_invalid() {
            return None;
        }
        let (bw, bh) = probe_bitmap_dims(hdc, icon_info.0.hbmColor)?;
        let pixel_count = (bw as usize).checked_mul(bh as usize)?;
        let mut bgra = vec![0u8; pixel_count.checked_mul(4)?];
        let mut bmi = top_down_bgra_bmi(bw as i32, bh as i32);

        let scanlines = GetDIBits(
            hdc,
            icon_info.0.hbmColor,
            0,
            bh,
            Some(bgra.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if scanlines == 0 {
            return None;
        }

        // Legacy icons may supply zero alpha in hbmColor; synthesize alpha from hbmMask.
        let has_alpha = bgra.as_chunks::<4>().0.iter().any(|px| px[3] != 0);
        if !has_alpha {
            let mut mask_applied = false;
            if !icon_info.0.hbmMask.is_invalid() {
                if let Some((mw, mh)) = probe_bitmap_dims(hdc, icon_info.0.hbmMask) {
                    if mw == bw && mh == bh {
                        let mut mask_bgra = vec![0u8; pixel_count * 4];
                        let mut mask_bmi = top_down_bgra_bmi(bw as i32, bh as i32);
                        let mask_lines = GetDIBits(
                            hdc,
                            icon_info.0.hbmMask,
                            0,
                            bh,
                            Some(mask_bgra.as_mut_ptr() as *mut c_void),
                            &mut mask_bmi,
                            DIB_RGB_COLORS,
                        );
                        if mask_lines != 0 {
                            for (px, mask_px) in bgra
                                .as_chunks_mut::<4>()
                                .0
                                .iter_mut()
                                .zip(mask_bgra.as_chunks::<4>().0.iter())
                            {
                                let is_transparent = (mask_px[0] | mask_px[1] | mask_px[2]) != 0;
                                px[3] = if is_transparent { 0 } else { 0xFF };
                            }
                            mask_applied = true;
                        }
                    }
                }
            }
            if !mask_applied {
                for px in bgra.as_chunks_mut::<4>().0.iter_mut() {
                    px[3] = 0xFF;
                }
            }
        }

        // Convert BGRA (straight/alpha from DIB) to premultiplied RGBA for tiny-skia.
        let mut rgba_premul = vec![0u8; pixel_count * 4];
        for (src, dst) in bgra
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rgba_premul.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = src[3] as u16;
            dst[0] = ((src[2] as u16 * a + 127) / 255) as u8;
            dst[1] = ((src[1] as u16 * a + 127) / 255) as u8;
            dst[2] = ((src[0] as u16 * a + 127) / 255) as u8;
            dst[3] = a as u8;
        }

        if bw == ICON_SPRITE_SIZE && bh == ICON_SPRITE_SIZE {
            Some(rgba_premul)
        } else {
            scale_to_sprite_48(&rgba_premul, bw, bh)
        }
    }
}

unsafe fn probe_bitmap_dims(hdc: HDC, hbm: HBITMAP) -> Option<(u32, u32)> {
    let mut probe = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            ..Default::default()
        },
        bmiColors: Default::default(),
    };
    let ok = GetDIBits(hdc, hbm, 0, 0, None, &mut probe, DIB_RGB_COLORS);
    if ok == 0 {
        return None;
    }
    let bw = probe.bmiHeader.biWidth.unsigned_abs();
    let bh = probe.bmiHeader.biHeight.unsigned_abs();
    if bw == 0 || bh == 0 || bw > 512 || bh > 512 {
        return None;
    }
    Some((bw, bh))
}

fn scale_to_sprite_48(src_rgba: &[u8], w: u32, h: u32) -> Option<Vec<u8>> {
    let src_ref = PixmapRef::from_bytes(src_rgba, w, h)?;
    let mut dst = Pixmap::new(ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)?;
    let sx = ICON_SPRITE_SIZE as f32 / w as f32;
    let sy = ICON_SPRITE_SIZE as f32 / h as f32;
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    dst.draw_pixmap(0, 0, src_ref, &paint, Transform::from_scale(sx, sy), None);
    Some(dst.take())
}

fn top_down_bgra_bmi(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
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
    }
}
