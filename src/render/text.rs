use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;

use fontdue::{Font, FontSettings, Metrics};
use tiny_skia::Pixmap;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Fonts, SHGetKnownFolderPath, KF_FLAG_DEFAULT};

use floater::core::layout::RectF;

/// Logical baseline font sizes (scaled by `dpi / 96.0`).
pub const FONT_SIZE_UI: f32 = 12.0;
pub const FONT_SIZE_FILENAME: f32 = 13.0;

const MAX_GLYPH_CACHE_ENTRIES: usize = 2048;

type GlyphCacheKey = (char, u32);

/// Pure-Rust CPU text rasterizer backed by `fontdue` and `segoeui.ttf` (lazy-loaded on first use).
pub struct FontRenderer {
    font: Option<Font>,
    loaded: bool,
    glyph_cache: HashMap<GlyphCacheKey, (Metrics, Vec<u8>)>,
    load_warning: Option<String>,
}

impl FontRenderer {
    pub fn new() -> Self {
        Self {
            font: None,
            loaded: false,
            glyph_cache: HashMap::new(),
            load_warning: None,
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
    }

    pub fn measure_width(&mut self, text: &str, px_size: f32) -> f32 {
        self.ensure_loaded();
        let Some(font) = self.font.as_ref() else {
            return 0.0;
        };

        let mut width = 0.0f32;
        for ch in text.chars() {
            let glyph = resolve_glyph(font, ch);
            let metrics = font.metrics(glyph, px_size);
            width += metrics.advance_width;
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
        let font = self.font.as_ref().expect("checked above");
        for (idx, ch) in text.char_indices() {
            let glyph = resolve_glyph(font, ch);
            let adv = font.metrics(glyph, px_size).advance_width;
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

        let quantized = quantize_px_size(px_size);
        let pix_w = pixmap.width() as i32;
        let pix_h = pixmap.height() as i32;
        let data = pixmap.data_mut();
        let mut pen_x = start_x;

        for ch in text.chars() {
            let glyph_ch = {
                let font = self.font.as_ref().expect("checked above");
                resolve_glyph(font, ch)
            };
            let key = (glyph_ch, quantized);

            if !self.glyph_cache.contains_key(&key) {
                if self.glyph_cache.len() >= MAX_GLYPH_CACHE_ENTRIES {
                    self.glyph_cache.clear();
                }
                let font = self.font.as_ref().expect("checked above");
                let rasterized = font.rasterize(glyph_ch, px_size);
                self.glyph_cache.insert(key, rasterized);
            }

            let (metrics, bitmap) = self.glyph_cache.get(&key).expect("just inserted");
            let gx = (pen_x + metrics.xmin as f32).round() as i32;
            let gy = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;
            let quad = GlyphQuad {
                x: gx,
                y: gy,
                w: metrics.width,
                h: metrics.height,
            };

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

fn resolve_glyph(font: &Font, ch: char) -> char {
    if ch.is_control() {
        return ' ';
    }
    if font.lookup_glyph_index(ch) != 0 || ch == ' ' {
        ch
    } else {
        '\u{FFFD}'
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

    #[test]
    fn font_renderer_starts_unloaded_and_clears_cache() {
        let mut renderer = FontRenderer::new();
        assert!(!renderer.loaded);
        assert!(renderer.font.is_none());
        assert!(renderer.load_warning().is_none());
        renderer.clear_cache();
        assert_eq!(renderer.glyph_cache.len(), 0);
    }
}
