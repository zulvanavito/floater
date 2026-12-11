use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::rc::Rc;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::Pixmap;
use windows::core::{w, IUnknown, Result as WinResult};
use windows::Win32::Foundation::{BOOL, COLORREF};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteBitmapRenderTarget, IDWriteFactory, IDWriteInlineObject,
    IDWritePixelSnapping_Impl, IDWriteRenderingParams, IDWriteTextFormat, IDWriteTextRenderer,
    IDWriteTextRenderer_Impl, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_GLYPH_RUN,
    DWRITE_GLYPH_RUN_DESCRIPTION, DWRITE_MATRIX, DWRITE_MEASURING_MODE, DWRITE_STRIKETHROUGH,
    DWRITE_TEXT_METRICS, DWRITE_UNDERLINE,
};
use windows::Win32::Graphics::Gdi::{
    GetCurrentObject, GetDIBits, PatBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLACKNESS,
    DIB_RGB_COLORS, HBITMAP, HDC, OBJ_BITMAP,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Fonts, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
use windows_core::implement;

use floater::core::layout::RectF;

/// Logical baseline font sizes (scaled by `dpi / 96.0`).
pub const FONT_SIZE_UI: f32 = 12.0;
pub const FONT_SIZE_FILENAME: f32 = 13.0;

const MAX_GLYPH_CACHE_ENTRIES: usize = 2048;

type GlyphCacheKey = (char, u32);

/// Pure-Rust CPU text rasterizer backed by `fontdue` (`segoeui.ttf`) with an optional lazy
/// CPU-only DirectWrite GDI DIB fallback for Unicode/CJK/Emoji characters missing from Segoe UI.
pub struct FontRenderer {
    font: Option<Font>,
    loaded: bool,
    directwrite_enabled: bool,
    dwrite: Option<DWriteFallback>,
    dwrite_failed: bool,
    glyph_cache: HashMap<GlyphCacheKey, (Metrics, Vec<u8>)>,
    load_warning: Option<String>,
}

impl FontRenderer {
    pub fn new() -> Self {
        Self {
            font: None,
            loaded: false,
            directwrite_enabled: true,
            dwrite: None,
            dwrite_failed: false,
            glyph_cache: HashMap::new(),
            load_warning: None,
        }
    }

    pub fn set_directwrite_fallback(&mut self, enabled: bool) {
        if self.directwrite_enabled != enabled {
            self.directwrite_enabled = enabled;
            if !enabled {
                self.dwrite = None;
            }
            self.dwrite_failed = false;
            self.clear_cache();
        }
    }

    fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        match load_segoe_ui_font() {
            Ok(font) => self.font = Some(font),
            Err(err) => self.load_warning = Some(err),
        }
    }

    pub fn load_warning(&self) -> Option<&str> {
        self.load_warning.as_deref()
    }

    pub fn clear_cache(&mut self) {
        self.glyph_cache.clear();
        self.glyph_cache.shrink_to_fit();
        self.dwrite = None;
    }

    fn ensure_glyph_cached(&mut self, ch: char, px_size: f32) -> Option<GlyphCacheKey> {
        self.ensure_loaded();
        let quantized = quantize_px_size(px_size);
        let mapped = if ch.is_control() { ' ' } else { ch };

        let font = self.font.as_ref()?;
        let in_primary = mapped == ' ' || font.lookup_glyph_index(mapped) != 0;
        if in_primary {
            let key = (mapped, quantized);
            if !self.glyph_cache.contains_key(&key) {
                if self.glyph_cache.len() >= MAX_GLYPH_CACHE_ENTRIES {
                    self.glyph_cache.clear();
                }
                let rasterized = font.rasterize(mapped, px_size);
                self.glyph_cache.insert(key, rasterized);
            }
            return Some(key);
        }

        if self.directwrite_enabled && !self.dwrite_failed {
            let key = (mapped, quantized);
            if self.glyph_cache.contains_key(&key) {
                return Some(key);
            }
            if self.dwrite.is_none() {
                match DWriteFallback::new() {
                    Ok(dw) => self.dwrite = Some(dw),
                    Err(_) => self.dwrite_failed = true,
                }
            }
            if let Some(dw) = self.dwrite.as_mut() {
                if let Some(rasterized) = dw.rasterize_char(mapped, px_size, quantized) {
                    if self.glyph_cache.len() >= MAX_GLYPH_CACHE_ENTRIES {
                        self.glyph_cache.clear();
                    }
                    self.glyph_cache.insert(key, rasterized);
                    return Some(key);
                }
            }
        }

        let fallback = '\u{FFFD}';
        let key = (fallback, quantized);
        if !self.glyph_cache.contains_key(&key) {
            if self.glyph_cache.len() >= MAX_GLYPH_CACHE_ENTRIES {
                self.glyph_cache.clear();
            }
            let rasterized = self.font.as_ref()?.rasterize(fallback, px_size);
            self.glyph_cache.insert(key, rasterized);
        }
        Some(key)
    }

    pub fn measure_width(&mut self, text: &str, px_size: f32) -> f32 {
        self.ensure_loaded();
        if self.font.is_none() {
            return 0.0;
        }

        let mut width = 0.0f32;
        for ch in text.chars() {
            if let Some(key) = self.ensure_glyph_cached(ch, px_size) {
                if let Some((metrics, _)) = self.glyph_cache.get(&key) {
                    width += metrics.advance_width;
                }
            }
        }
        width
    }

    pub fn truncate_with_ellipsis(&mut self, text: &str, px_size: f32, max_width: f32) -> String {
        self.ensure_loaded();
        if self.font.is_none() || max_width <= 0.0 {
            return String::new();
        }
        if self.measure_width(text, px_size) <= max_width {
            return text.to_string();
        }

        let ellipsis = "...";
        let ellipsis_w = self.measure_width(ellipsis, px_size);
        if ellipsis_w >= max_width {
            return String::new();
        }

        let budget = max_width - ellipsis_w;
        let mut cut_idx = 0usize;
        let mut acc = 0.0f32;
        for (idx, ch) in text.char_indices() {
            let adv = self
                .ensure_glyph_cached(ch, px_size)
                .and_then(|key| self.glyph_cache.get(&key))
                .map(|(m, _)| m.advance_width)
                .unwrap_or(0.0);
            if acc + adv > budget {
                break;
            }
            acc += adv;
            cut_idx = idx + ch.len_utf8();
        }

        let mut out = String::with_capacity(cut_idx + ellipsis.len());
        out.push_str(&text[..cut_idx]);
        out.push_str(ellipsis);
        out
    }

    pub fn draw_text(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        px_size: f32,
        rgba: [u8; 4],
    ) {
        self.ensure_loaded();
        if self.font.is_none() || text.is_empty() {
            return;
        }

        let pix_w = pixmap.width() as i32;
        let pix_h = pixmap.height() as i32;
        let mut pen_x = start_x;

        for ch in text.chars() {
            let Some(key) = self.ensure_glyph_cached(ch, px_size) else {
                continue;
            };
            let Some((metrics, bitmap)) = self.glyph_cache.get(&key) else {
                continue;
            };
            let gx = (pen_x + metrics.xmin as f32).round() as i32;
            let gy = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;
            let quad = GlyphQuad {
                x: gx,
                y: gy,
                w: metrics.width,
                h: metrics.height,
            };

            let data = pixmap.data_mut();
            blend_glyph(data, pix_w, pix_h, quad, bitmap, rgba);
            pen_x += metrics.advance_width;
        }
    }

    pub fn draw_text_centered(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        rect: RectF,
        px_size: f32,
        rgba: [u8; 4],
    ) {
        let w = self.measure_width(text, px_size);
        let x = rect.x + ((rect.w - w) * 0.5).max(0.0);
        let baseline_y = rect.y + rect.h * 0.5 + px_size * 0.34;
        self.draw_text(pixmap, text, x, baseline_y, px_size, rgba);
    }

    pub fn draw_text_right_aligned(
        &mut self,
        pixmap: &mut Pixmap,
        text: &str,
        rect: RectF,
        px_size: f32,
        rgba: [u8; 4],
    ) {
        let w = self.measure_width(text, px_size);
        let x = (rect.x + rect.w - w).max(rect.x);
        let baseline_y = rect.y + rect.h * 0.5 + px_size * 0.34;
        self.draw_text(pixmap, text, x, baseline_y, px_size, rgba);
    }
}

impl Default for FontRenderer {
    fn default() -> Self {
        Self::new()
    }
}

fn quantize_px_size(px_size: f32) -> u32 {
    (px_size.max(1.0) * 10.0).round() as u32
}

struct DWriteFallback {
    factory: IDWriteFactory,
    params: IDWriteRenderingParams,
    target: IDWriteBitmapRenderTarget,
    target_dim: u32,
    text_format: Option<(u32, IDWriteTextFormat)>,
}

impl DWriteFallback {
    fn new() -> Result<Self, String> {
        let target_dim = 96u32;
        // SAFETY: Pure-CPU DirectWrite GDI bitmap render target (no D3D11/DXGI/D2D1 GPU context).
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|err| format!("DWriteCreateFactory failed: {err}"))?;
            let gdi = factory
                .GetGdiInterop()
                .map_err(|err| format!("GetGdiInterop failed: {err}"))?;
            let target = gdi
                .CreateBitmapRenderTarget(HDC::default(), target_dim, target_dim)
                .map_err(|err| format!("CreateBitmapRenderTarget failed: {err}"))?;
            let _ = target.SetPixelsPerDip(1.0);
            let params = factory
                .CreateRenderingParams()
                .map_err(|err| format!("CreateRenderingParams failed: {err}"))?;
            Ok(Self {
                factory,
                params,
                target,
                target_dim,
                text_format: None,
            })
        }
    }

    fn format_for_size(&mut self, px_size: f32, quantized: u32) -> Option<IDWriteTextFormat> {
        if let Some((q, fmt)) = &self.text_format {
            if *q == quantized {
                return Some(fmt.clone());
            }
        }
        // SAFETY: Valid static wide font family & locale strings.
        let fmt = unsafe {
            self.factory
                .CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    px_size.max(1.0),
                    w!(""),
                )
                .ok()?
        };
        self.text_format = Some((quantized, fmt.clone()));
        Some(fmt)
    }

    fn rasterize_char(
        &mut self,
        ch: char,
        px_size: f32,
        quantized: u32,
    ) -> Option<(Metrics, Vec<u8>)> {
        let needed_dim = ((px_size * 3.0).ceil() as u32 + 32).max(96);
        if needed_dim > self.target_dim {
            // SAFETY: Resizes owned bitmap render target cleanly.
            unsafe {
                self.target.Resize(needed_dim, needed_dim).ok()?;
            }
            self.target_dim = needed_dim;
        }

        let fmt = self.format_for_size(px_size, quantized)?;
        let mut utf16 = [0u16; 2];
        let encoded = ch.encode_utf16(&mut utf16);

        // SAFETY: DirectWrite CPU text layout + GDI bitmap render target draw.
        unsafe {
            let layout = self
                .factory
                .CreateTextLayout(encoded, &fmt, 512.0, 512.0)
                .ok()?;
            let mut text_metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut text_metrics).ok()?;
            let advance_width = text_metrics
                .widthIncludingTrailingWhitespace
                .max(text_metrics.width);

            let hdc = self.target.GetMemoryDC();
            if hdc.is_invalid() {
                return None;
            }
            let dim = self.target_dim as i32;
            let _ = PatBlt(hdc, 0, 0, dim, dim, BLACKNESS);

            let origin_x = 16.0f32;
            let origin_y = 16.0f32;
            let baseline_slot = Rc::new(RefCell::new(None));
            let renderer = BitmapGlyphRenderer {
                target: self.target.clone(),
                params: self.params.clone(),
                baseline_y: Rc::clone(&baseline_slot),
            };
            let renderer_com: IDWriteTextRenderer = renderer.into();
            layout.Draw(None, &renderer_com, origin_x, origin_y).ok()?;

            // Read out rendered baseline and pixels from the memory DC's top-down DIB.
            let hbmp = HBITMAP(GetCurrentObject(hdc, OBJ_BITMAP).0);
            if hbmp.is_invalid() {
                return None;
            }
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: dim,
                    biHeight: -dim,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bgra = vec![0u8; (dim * dim * 4) as usize];
            let lines = GetDIBits(
                hdc,
                hbmp,
                0,
                self.target_dim,
                Some(bgra.as_mut_ptr().cast::<c_void>()),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines == 0 {
                return None;
            }

            let mut min_x = dim;
            let mut min_y = dim;
            let mut max_x = -1i32;
            let mut max_y = -1i32;
            for y in 0..dim {
                for x in 0..dim {
                    let idx = ((y * dim + x) * 4) as usize;
                    let cov = ((u16::from(bgra[idx + 2]) * 77
                        + u16::from(bgra[idx + 1]) * 150
                        + u16::from(bgra[idx]) * 29)
                        >> 8) as u8;
                    if cov != 0 {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }

            if max_x < min_x || max_y < min_y {
                let empty_metrics = Metrics {
                    xmin: 0,
                    ymin: 0,
                    width: 0,
                    height: 0,
                    advance_width,
                    advance_height: 0.0,
                    bounds: Default::default(),
                };
                return Some((empty_metrics, Vec::new()));
            }

            let crop_w = (max_x - min_x + 1) as usize;
            let crop_h = (max_y - min_y + 1) as usize;
            let mut coverage = vec![0u8; crop_w * crop_h];
            for row in 0..crop_h {
                for col in 0..crop_w {
                    let src_idx =
                        (((min_y + row as i32) * dim + (min_x + col as i32)) * 4) as usize;
                    coverage[row * crop_w + col] = ((u16::from(bgra[src_idx + 2]) * 77
                        + u16::from(bgra[src_idx + 1]) * 150
                        + u16::from(bgra[src_idx]) * 29)
                        >> 8) as u8;
                }
            }

            let recorded_baseline = baseline_slot.borrow().unwrap_or(origin_y + px_size * 0.8);
            let baseline_px = recorded_baseline.round() as i32;
            let metrics = Metrics {
                xmin: min_x - origin_x.round() as i32,
                ymin: baseline_px - min_y - crop_h as i32,
                width: crop_w,
                height: crop_h,
                advance_width,
                advance_height: 0.0,
                bounds: Default::default(),
            };
            Some((metrics, coverage))
        }
    }
}

#[implement(IDWriteTextRenderer)]
struct BitmapGlyphRenderer {
    target: IDWriteBitmapRenderTarget,
    params: IDWriteRenderingParams,
    baseline_y: Rc<RefCell<Option<f32>>>,
}

impl IDWritePixelSnapping_Impl for BitmapGlyphRenderer_Impl {
    fn IsPixelSnappingDisabled(&self, _ctx: *const c_void) -> WinResult<BOOL> {
        Ok(BOOL(0))
    }

    fn GetCurrentTransform(
        &self,
        _ctx: *const c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> WinResult<()> {
        if !transform.is_null() {
            // SAFETY: DirectWrite passes valid writable `DWRITE_MATRIX`.
            unsafe {
                *transform = DWRITE_MATRIX {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    dx: 0.0,
                    dy: 0.0,
                };
            }
        }
        Ok(())
    }

    fn GetPixelsPerDip(&self, _ctx: *const c_void) -> WinResult<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for BitmapGlyphRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        _ctx: *const c_void,
        baselineoriginx: f32,
        baselineoriginy: f32,
        measuringmode: DWRITE_MEASURING_MODE,
        glyphrun: *const DWRITE_GLYPH_RUN,
        _glyphrundescription: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _clientdrawingeffect: Option<&IUnknown>,
    ) -> WinResult<()> {
        if self.baseline_y.borrow().is_none() {
            *self.baseline_y.borrow_mut() = Some(baselineoriginy);
        }
        // SAFETY: Delegates directly to DirectWrite CPU bitmap render target.
        unsafe {
            self.target.DrawGlyphRun(
                baselineoriginx,
                baselineoriginy,
                measuringmode,
                glyphrun,
                &self.params,
                COLORREF(0x00FF_FFFF),
                None,
            )
        }
    }

    fn DrawUnderline(
        &self,
        _ctx: *const c_void,
        _bx: f32,
        _by: f32,
        _u: *const DWRITE_UNDERLINE,
        _fx: Option<&IUnknown>,
    ) -> WinResult<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _ctx: *const c_void,
        _bx: f32,
        _by: f32,
        _s: *const DWRITE_STRIKETHROUGH,
        _fx: Option<&IUnknown>,
    ) -> WinResult<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _ctx: *const c_void,
        _ox: f32,
        _oy: f32,
        _obj: Option<&IDWriteInlineObject>,
        _sideways: BOOL,
        _rtl: BOOL,
        _fx: Option<&IUnknown>,
    ) -> WinResult<()> {
        Ok(())
    }
}

fn load_segoe_ui_font() -> Result<Font, String> {
    let fonts_dir = resolve_fonts_dir()?;
    let font_path = fonts_dir.join("segoeui.ttf");
    let bytes = std::fs::read(&font_path)
        .map_err(|err| format!("failed to read {}: {err}", font_path.display()))?;
    Font::from_bytes(
        bytes,
        FontSettings {
            collection_index: 0,
            scale: 24.0,
            load_substitutions: false,
        },
    )
    .map_err(|err| format!("failed to parse {}: {err}", font_path.display()))
}

fn resolve_fonts_dir() -> Result<PathBuf, String> {
    // SAFETY: FOLDERID_Fonts is a valid static GUID; we immediately free `pwstr` via CoTaskMemFree.
    unsafe {
        let pwstr = SHGetKnownFolderPath(&FOLDERID_Fonts, KF_FLAG_DEFAULT, None)
            .map_err(|err| format!("SHGetKnownFolderPath(FOLDERID_Fonts) failed: {err}"))?;
        let str_res = pwstr
            .to_string()
            .map_err(|err| format!("invalid UTF-16 fonts path: {err}"));
        CoTaskMemFree(Some(pwstr.0 as *const c_void));
        str_res.map(PathBuf::from)
    }
}

struct GlyphQuad {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
}

fn blend_glyph(
    dst: &mut [u8],
    dst_w: i32,
    dst_h: i32,
    quad: GlyphQuad,
    coverage: &[u8],
    rgba: [u8; 4],
) {
    let fg_a = rgba[3] as u32;
    if fg_a == 0 {
        return;
    }

    for row in 0..quad.h {
        let py = quad.y + row as i32;
        if py < 0 || py >= dst_h {
            continue;
        }
        for col in 0..quad.w {
            let px = quad.x + col as i32;
            if px < 0 || px >= dst_w {
                continue;
            }

            let cov = coverage[row * quad.w + col] as u32;
            if cov == 0 {
                continue;
            }

            let src_a = (cov * fg_a + 127) / 255;
            if src_a == 0 {
                continue;
            }

            let src_r = (rgba[0] as u32 * src_a + 127) / 255;
            let src_g = (rgba[1] as u32 * src_a + 127) / 255;
            let src_b = (rgba[2] as u32 * src_a + 127) / 255;
            let inv_a = 255 - src_a;

            let idx = ((py * dst_w + px) * 4) as usize;
            dst[idx] = (src_r + (dst[idx] as u32 * inv_a + 127) / 255).min(255) as u8;
            dst[idx + 1] = (src_g + (dst[idx + 1] as u32 * inv_a + 127) / 255).min(255) as u8;
            dst[idx + 2] = (src_b + (dst[idx + 2] as u32 * inv_a + 127) / 255).min(255) as u8;
            dst[idx + 3] = (src_a + (dst[idx + 3] as u32 * inv_a + 127) / 255).min(255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FontRenderer;
    use tiny_skia::Pixmap;

    #[test]
    fn font_renderer_starts_unloaded_and_clears_cache() {
        let mut renderer = FontRenderer::new();
        assert!(!renderer.loaded);
        assert!(renderer.font.is_none());
        assert!(renderer.load_warning().is_none());
        renderer.clear_cache();
        assert_eq!(renderer.glyph_cache.len(), 0);
    }

    #[test]
    fn directwrite_fallback_measures_and_draws_cjk_on_cpu_pixmap() {
        let mut renderer = FontRenderer::new();
        let w = renderer.measure_width("日本語", 14.0);
        assert!(w > 10.0, "expected positive CJK width, got {w}");

        let mut pixmap = Pixmap::new(64, 32).expect("pixmap");
        renderer.draw_text(&mut pixmap, "日本語", 4.0, 22.0, 14.0, [255, 255, 255, 255]);
        assert!(
            pixmap.data().as_chunks::<4>().0.iter().any(|px| px[3] > 0),
            "expected non-transparent pixels from CPU DirectWrite fallback"
        );

        renderer.set_directwrite_fallback(false);
        assert!(renderer.dwrite.is_none());
        assert_eq!(renderer.glyph_cache.len(), 0);
    }
}
