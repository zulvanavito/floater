use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::size_of;

use tiny_skia::{
    Color, FillRule, FilterQuality, Mask, Paint, Path, PathBuilder, Pixmap, PixmapPaint, PixmapRef,
    Rect, Stroke, Transform,
};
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
/// Bounded LRU decoded image thumbnail cache size (`32 * 48 * 48 * 4` = `~294 KB` max).
pub const MAX_THUMBNAIL_CACHE_ENTRIES: usize = 32;
pub const ICON_SPRITE_SIZE: u32 = 48;

pub type IconCacheKey = (String, bool);

/// Caches `48x48` premultiplied RGBA system file/folder icon sprites and image thumbnails
/// without retaining `HICON`s.
pub struct IconCache {
    sprites: HashMap<IconCacheKey, Vec<u8>>,
    lru_order: VecDeque<IconCacheKey>,
    thumbnails: HashMap<String, Vec<u8>>,
    thumb_lru: VecDeque<String>,
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            sprites: HashMap::new(),
            lru_order: VecDeque::new(),
            thumbnails: HashMap::new(),
            thumb_lru: VecDeque::new(),
        }
    }

    /// Inserts or refreshes a decoded `48x48` premultiplied RGBA thumbnail for `normalized_key`,
    /// clipping corners smoothly to a `8 px` rounded silhouette with a subtle sheen rim.
    pub fn insert_thumbnail(&mut self, normalized_key: String, rgba_48x48: Vec<u8>) {
        let expected_len = (ICON_SPRITE_SIZE * ICON_SPRITE_SIZE * 4) as usize;
        if rgba_48x48.len() != expected_len {
            return;
        }
        let rounded_rgba = round_thumbnail_sprite_48(&rgba_48x48).unwrap_or(rgba_48x48);
        let lookup = normalized_key.to_lowercase();
        if self.thumbnails.contains_key(&lookup) {
            self.touch_thumb_lru(&lookup);
            self.thumbnails.insert(lookup, rounded_rgba);
            return;
        }
        if self.thumbnails.len() >= MAX_THUMBNAIL_CACHE_ENTRIES {
            if let Some(evicted) = self.thumb_lru.pop_front() {
                self.thumbnails.remove(&evicted);
            }
        }
        self.thumb_lru.push_back(lookup.clone());
        self.thumbnails.insert(lookup, rounded_rgba);
    }

    /// Returns true if a decoded thumbnail is currently cached for `normalized_key`.
    pub fn has_thumbnail(&self, normalized_key: &str) -> bool {
        self.thumbnails.contains_key(&normalized_key.to_lowercase())
    }

    /// Releases cached image thumbnails (e.g. when hiding the shelf to keep idle RAM low).
    pub fn clear_thumbnails(&mut self) {
        self.thumbnails.clear();
        self.thumbnails.shrink_to_fit();
        self.thumb_lru.clear();
    }

    /// Draws the item thumbnail (when enabled & cached) or falls back to the shell/synthetic icon.
    pub fn draw_item_icon(
        &mut self,
        pixmap: &mut Pixmap,
        normalized_key: &str,
        ext: &str,
        is_dir: bool,
        thumbnails_enabled: bool,
        dst: RectF,
    ) {
        self.draw_item_icon_rotated(
            pixmap,
            normalized_key,
            ext,
            is_dir,
            thumbnails_enabled,
            dst,
            0.0,
        );
    }

    /// Draws the item thumbnail (when enabled & cached) or shell/synthetic icon rotated into `dst`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_item_icon_rotated(
        &mut self,
        pixmap: &mut Pixmap,
        normalized_key: &str,
        ext: &str,
        is_dir: bool,
        thumbnails_enabled: bool,
        dst: RectF,
        angle_deg: f32,
    ) {
        if thumbnails_enabled && !is_dir {
            let lookup = normalized_key.to_lowercase();
            if self.thumbnails.contains_key(&lookup) {
                self.touch_thumb_lru(&lookup);
                if let Some(bytes) = self.thumbnails.get(&lookup).map(Vec::as_slice) {
                    Self::draw_sprite_rotated(pixmap, bytes, dst, angle_deg);
                    return;
                }
            }
        }
        self.draw_icon_rotated(pixmap, ext, is_dir, dst, angle_deg);
    }

    /// Draws the cached or freshly extracted system icon sprite scaled into `dst` and rotated
    /// around the destination rectangle center by `angle_deg`.
    pub fn draw_icon_rotated(
        &mut self,
        pixmap: &mut Pixmap,
        ext: &str,
        is_dir: bool,
        dst: RectF,
        angle_deg: f32,
    ) {
        let Some(sprite) = self.get_or_load(ext, is_dir) else {
            return;
        };
        Self::draw_sprite_rotated(pixmap, sprite, dst, angle_deg);
    }

    fn draw_sprite_rotated(pixmap: &mut Pixmap, sprite: &[u8], dst: RectF, angle_deg: f32) {
        let Some(sprite_ref) = PixmapRef::from_bytes(sprite, ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)
        else {
            return;
        };

        let sx = dst.w / ICON_SPRITE_SIZE as f32;
        let sy = dst.h / ICON_SPRITE_SIZE as f32;
        let mut transform = Transform::from_scale(sx, sy).post_translate(dst.x, dst.y);
        if angle_deg.abs() > 0.01 {
            transform =
                transform.post_rotate_at(angle_deg, dst.x + dst.w * 0.5, dst.y + dst.h * 0.5);
        }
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

        let sprite = if !is_dir && matches!(key.0.as_str(), "__text" | "__url" | "__pending") {
            render_synthetic_badge(&key.0)?
        } else {
            extract_shell_icon_sprite(&key.0, is_dir)?
        };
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

    fn touch_thumb_lru(&mut self, key: &str) {
        if let Some(pos) = self.thumb_lru.iter().position(|existing| existing == key) {
            self.thumb_lru.remove(pos);
        }
        self.thumb_lru.push_back(key.to_string());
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

fn round_thumbnail_sprite_48(src_rgba: &[u8]) -> Option<Vec<u8>> {
    let src_ref = PixmapRef::from_bytes(src_rgba, ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)?;
    let size = ICON_SPRITE_SIZE as f32;
    let clip_path = badge_rounded_path(0.0, 0.0, size, size, 8.0)?;
    let mut mask = Mask::new(ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)?;
    mask.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());

    let mut dst = Pixmap::new(ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)?;
    dst.fill(Color::TRANSPARENT);
    dst.draw_pixmap(
        0,
        0,
        src_ref,
        &PixmapPaint::default(),
        Transform::identity(),
        Some(&mask),
    );
    stroke_badge_rounded_rect(
        &mut dst,
        0.0,
        0.0,
        size,
        size,
        8.0,
        1.0,
        [0xFF, 0xFF, 0xFF, 38],
    );
    Some(dst.take())
}

fn render_synthetic_badge(kind: &str) -> Option<Vec<u8>> {
    let mut pixmap = Pixmap::new(ICON_SPRITE_SIZE, ICON_SPRITE_SIZE)?;
    pixmap.fill(Color::TRANSPARENT);

    let fill_rgba = [0x2B, 0x2B, 0x30, 255];
    let stroke_rgba = [0xFF, 0xFF, 0xFF, 36];

    fill_badge_rounded_rect(&mut pixmap, 4.0, 4.0, 40.0, 40.0, 9.0, fill_rgba);
    stroke_badge_rounded_rect(&mut pixmap, 4.0, 4.0, 40.0, 40.0, 9.0, 1.2, stroke_rgba);

    match kind {
        "__text" => {
            let fg = [0xE4, 0xE4, 0xE7, 255];
            fill_badge_rounded_rect(&mut pixmap, 12.0, 14.0, 24.0, 3.6, 1.8, fg);
            fill_badge_rounded_rect(&mut pixmap, 12.0, 22.2, 24.0, 3.6, 1.8, fg);
            fill_badge_rounded_rect(&mut pixmap, 12.0, 30.4, 15.0, 3.6, 1.8, fg);
        }
        "__url" => {
            let fg = [0x60, 0xA5, 0xFA, 255];
            stroke_badge_rounded_rect(&mut pixmap, 10.0, 19.0, 12.0, 10.0, 5.0, 2.3, fg);
            stroke_badge_rounded_rect(&mut pixmap, 26.0, 19.0, 12.0, 10.0, 5.0, 2.3, fg);
            fill_badge_rounded_rect(&mut pixmap, 19.0, 22.8, 10.0, 2.4, 1.2, fg);
        }
        _ => {
            let fg = [0xA1, 0xA1, 0xAA, 255];
            fill_badge_rounded_rect(&mut pixmap, 11.0, 21.0, 6.0, 6.0, 3.0, fg);
            fill_badge_rounded_rect(&mut pixmap, 21.0, 21.0, 6.0, 6.0, 3.0, fg);
            fill_badge_rounded_rect(&mut pixmap, 31.0, 21.0, 6.0, 6.0, 3.0, fg);
        }
    }

    Some(pixmap.take())
}

fn badge_rounded_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 0.0 {
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = r * 0.552_284_8;
    let x1 = x + w;
    let y1 = y + h;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.cubic_to(x + r - k, y1, x, y1 - r + k, x, y1 - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn fill_badge_rounded_rect(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    rgba: [u8; 4],
) {
    let Some(path) = badge_rounded_path(x, y, w, h, radius) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn stroke_badge_rounded_rect(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    stroke_w: f32,
    rgba: [u8; 4],
) {
    let inset = stroke_w * 0.5;
    let Some(path) = badge_rounded_path(
        x + inset,
        y + inset,
        (w - stroke_w).max(0.0),
        (h - stroke_w).max(0.0),
        (radius - inset).max(0.0),
    ) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stroke_w,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_cache_generates_synthetic_badges_without_shell_lookup() {
        let mut cache = IconCache::new();
        for key in ["__text", "__url", "__pending"] {
            let sprite = cache
                .get_or_load(key, false)
                .unwrap_or_else(|| panic!("expected synthetic badge for {key}"));
            assert_eq!(
                sprite.len(),
                (ICON_SPRITE_SIZE * ICON_SPRITE_SIZE * 4) as usize
            );
            assert!(sprite.iter().any(|&b| b != 0));
        }
    }
}
