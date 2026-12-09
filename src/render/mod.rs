pub mod icons;
pub mod surface;
pub mod text;

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::time::Instant;

use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::Shell::SHDRAGIMAGE;

use crate::render::icons::IconCache;
use crate::render::surface::CpuSurface;
use crate::render::text::{FontRenderer, FONT_SIZE_FILENAME, FONT_SIZE_UI};
use floater::core::layout::{LayoutEngine, PointI, RectF, SizeI, CORNER_RADIUS, OUTER_PADDING};
use floater::core::model::{format_size_bytes, ShelfItem, ShelfItemKind, TextDragMode};

// Locked sRGB palette matching docs/designs/floater-v1.md.
const COLOR_CARD_BG: [u8; 4] = [0x1E, 0x1E, 0x22, 245];
const COLOR_BORDER_IDLE: [u8; 4] = [0x3A, 0x3A, 0x42, 255];
const COLOR_BORDER_HOVER: [u8; 4] = [0x4C, 0x9A, 0xFF, 255];
const COLOR_DUPLICATE_ROW: [u8; 4] = [0x3B, 0x34, 0x20, 255];
const COLOR_BTN_IDLE: [u8; 4] = [0x2C, 0x2C, 0x32, 255];
const COLOR_BTN_PIN_ACTIVE: [u8; 4] = [0x2A, 0x4D, 0x7A, 255];
const COLOR_TEXT_PRIMARY: [u8; 4] = [0xF3, 0xF3, 0xF5, 255];
const COLOR_TEXT_SECONDARY: [u8; 4] = [0xA0, 0xA0, 0xAB, 255];
const COLOR_SCROLL_THUMB: [u8; 4] = [0x5A, 0x5A, 0x66, 220];

const DRAG_PREVIEW_W: f32 = 240.0;
const DRAG_PREVIEW_H: f32 = 44.0;

/// Read-only snapshot of shelf UI state required to paint one frame.
pub struct PaintState<'a> {
    pub items: &'a [ShelfItem],
    pub scroll_offset: usize,
    pub keep_open: bool,
    pub drop_hover: bool,
    pub pos: PointI,
    pub dpi: u32,
    pub now: Instant,
}

/// Pure-CPU renderer coordinating `tiny-skia`, `FontRenderer`, `IconCache`, and `CpuSurface`.
pub struct Renderer {
    dirty: bool,
    pixmap: Option<Pixmap>,
    surface: Option<CpuSurface>,
    font: FontRenderer,
    icons: IconCache,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            dirty: true,
            pixmap: None,
            surface: None,
            font: FontRenderer::new(),
            icons: IconCache::new(),
        }
    }

    pub fn font_warning(&self) -> Option<&str> {
        self.font.load_warning()
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Frees backing pixel, glyph cache, and GDI DIB allocations while keeping tray/HWND alive.
    pub fn release_buffers(&mut self) {
        self.pixmap = None;
        self.surface = None;
        self.font.clear_cache();
        self.dirty = true;
    }

    /// Repaints the card into `tiny-skia::Pixmap` and pushes `UpdateLayeredWindow` when dirty.
    pub fn paint_if_dirty(&mut self, hwnd: HWND, state: &PaintState<'_>) -> Result<bool, String> {
        if !self.dirty {
            return Ok(false);
        }

        let size = LayoutEngine::card_size(state.items.len(), state.dpi);
        let pix_w = size.width.max(1) as u32;
        let pix_h = size.height.max(1) as u32;

        let needs_new_pixmap = match self.pixmap.as_ref() {
            Some(p) => p.width() != pix_w || p.height() != pix_h,
            None => true,
        };
        if needs_new_pixmap {
            self.pixmap = Some(
                Pixmap::new(pix_w, pix_h)
                    .ok_or_else(|| "failed to allocate tiny-skia Pixmap".to_string())?,
            );
        }

        let scale = LayoutEngine::dpi_scale(state.dpi);
        let mut pixmap = self.pixmap.take().expect("allocated above");
        pixmap.fill(Color::TRANSPARENT);

        self.draw_card(&mut pixmap, state, size, scale);

        let present_res =
            CpuSurface::present(&mut self.surface, hwnd, state.pos, size, pixmap.data());
        self.pixmap = Some(pixmap);
        present_res?;
        self.dirty = false;
        Ok(true)
    }

    /// Builds a `240x44` (96-DPI logical) bottom-up 32-bit BGRA DIB for `IDragSourceHelper`.
    pub fn render_drag_preview(
        &mut self,
        items: &[ShelfItem],
        dpi: u32,
    ) -> Result<SHDRAGIMAGE, String> {
        let scale = LayoutEngine::dpi_scale(dpi);
        let cx = (DRAG_PREVIEW_W * scale).round().max(1.0) as i32;
        let cy = (DRAG_PREVIEW_H * scale).round().max(1.0) as i32;

        let mut pixmap = Pixmap::new(cx as u32, cy as u32)
            .ok_or_else(|| "failed to allocate drag preview Pixmap".to_string())?;
        pixmap.fill(Color::TRANSPARENT);

        let card_rect = RectF::new(0.0, 0.0, cx as f32, cy as f32);
        fill_rounded_rect(&mut pixmap, card_rect, CORNER_RADIUS * scale, COLOR_CARD_BG);
        stroke_rounded_rect(
            &mut pixmap,
            card_rect,
            CORNER_RADIUS * scale,
            (1.0 * scale).max(1.0),
            COLOR_BORDER_HOVER,
        );

        if let Some(first) = items.first() {
            let icon_rect = RectF::new(10.0, 10.0, 24.0, 24.0).scale(scale);
            self.icons
                .draw_icon(&mut pixmap, &first.icon_key.0, first.icon_key.1, icon_rect);

            let badge_w = if items.len() > 1 { 64.0 } else { 0.0 };
            let text_max_w = (DRAG_PREVIEW_W - 44.0 - badge_w - 10.0) * scale;
            let px_font = FONT_SIZE_FILENAME * scale;
            let label = self
                .font
                .truncate_with_ellipsis(&first.display_name, px_font, text_max_w);
            self.font.draw_text(
                &mut pixmap,
                &label,
                40.0 * scale,
                22.0 * scale + px_font * 0.34,
                px_font,
                COLOR_TEXT_PRIMARY,
            );

            if items.len() > 1 {
                let badge_rect = RectF::new(DRAG_PREVIEW_W - 70.0, 11.0, 60.0, 22.0).scale(scale);
                fill_rounded_rect(
                    &mut pixmap,
                    badge_rect,
                    (CORNER_RADIUS * 0.6) * scale,
                    COLOR_BTN_PIN_ACTIVE,
                );
                let count_label = format!("{} items", items.len());
                self.font.draw_text_centered(
                    &mut pixmap,
                    &count_label,
                    badge_rect,
                    FONT_SIZE_UI * scale,
                    COLOR_TEXT_PRIMARY,
                );
            }
        }

        let hbmp = create_bottom_up_bgra_dib(cx, cy, pixmap.data())?;
        Ok(SHDRAGIMAGE {
            sizeDragImage: SIZE { cx, cy },
            ptOffset: POINT {
                x: cx / 2,
                y: cy / 2,
            },
            hbmpDragImage: hbmp,
            crColorKey: COLORREF(0xFFFFFFFF),
        })
    }

    fn draw_card(&mut self, pixmap: &mut Pixmap, state: &PaintState<'_>, size: SizeI, scale: f32) {
        let radius = CORNER_RADIUS * scale;
        let full_rect = RectF::new(0.0, 0.0, size.width as f32, size.height as f32);
        fill_rounded_rect(pixmap, full_rect, radius, COLOR_CARD_BG);

        let (border_w, border_color) = if state.drop_hover {
            ((2.0 * scale).max(1.0), COLOR_BORDER_HOVER)
        } else {
            ((1.0 * scale).max(1.0), COLOR_BORDER_IDLE)
        };
        stroke_rounded_rect(pixmap, full_rect, radius, border_w, border_color);

        let ui_px = FONT_SIZE_UI * scale;
        let fn_px = FONT_SIZE_FILENAME * scale;
        let btn_radius = 4.0 * scale;

        // Header buttons & optional count badge.
        let pin_rect = LayoutEngine::keep_open_btn_rect(state.dpi);
        let (pin_bg, pin_label) = if state.keep_open {
            (COLOR_BTN_PIN_ACTIVE, "Pinned")
        } else {
            (COLOR_BTN_IDLE, "Pin")
        };
        fill_rounded_rect(pixmap, pin_rect, btn_radius, pin_bg);
        self.font
            .draw_text_centered(pixmap, pin_label, pin_rect, ui_px, COLOR_TEXT_PRIMARY);

        if !state.items.is_empty() {
            let badge_rect = LayoutEngine::item_count_badge_rect(state.dpi);
            let count_text = if state.items.len() == 1 {
                "1 item".to_string()
            } else {
                format!("{} items", state.items.len())
            };
            self.font.draw_text_centered(
                pixmap,
                &count_text,
                badge_rect,
                ui_px,
                COLOR_TEXT_SECONDARY,
            );
        }

        let paste_rect = LayoutEngine::paste_btn_rect(state.dpi);
        fill_rounded_rect(pixmap, paste_rect, btn_radius, COLOR_BTN_IDLE);
        self.font
            .draw_text_centered(pixmap, "Paste", paste_rect, ui_px, COLOR_TEXT_PRIMARY);

        let clear_rect = LayoutEngine::clear_all_btn_rect(state.dpi);
        fill_rounded_rect(pixmap, clear_rect, btn_radius, COLOR_BTN_IDLE);
        self.font
            .draw_text_centered(pixmap, "Clear", clear_rect, ui_px, COLOR_TEXT_PRIMARY);

        let hide_rect = LayoutEngine::hide_btn_rect(state.dpi);
        fill_rounded_rect(pixmap, hide_rect, btn_radius, COLOR_BTN_IDLE);
        self.font
            .draw_text_centered(pixmap, "×", hide_rect, ui_px, COLOR_TEXT_PRIMARY);

        // Divider below header.
        let divider_y = (OUTER_PADDING + 36.0) * scale;
        let divider = RectF::new(
            8.0 * scale,
            divider_y - 0.5 * scale,
            size.width as f32 - 16.0 * scale,
            (1.0 * scale).max(1.0),
        );
        fill_rect(pixmap, divider, COLOR_BORDER_IDLE);

        if state.items.is_empty() {
            let body = LayoutEngine::list_body_rect(0, state.dpi);
            self.font.draw_text_centered(
                pixmap,
                "Drop files or Paste",
                body,
                ui_px,
                COLOR_TEXT_SECONDARY,
            );
            return;
        }

        let single_toggleable = state.items.len() == 1
            && matches!(
                state.items[0].kind,
                ShelfItemKind::VirtualText { .. } | ShelfItemKind::VirtualUrl { .. }
            );

        let visible = LayoutEngine::visible_row_range(state.scroll_offset, state.items.len());
        for (vis_idx, abs_idx) in visible.enumerate() {
            let item = &state.items[abs_idx];
            if item.highlight_until.is_some_and(|until| state.now < until) {
                let row_rect = LayoutEngine::row_rect(vis_idx, state.dpi);
                fill_rounded_rect(pixmap, row_rect, btn_radius, COLOR_DUPLICATE_ROW);
            }

            let icon_rect = LayoutEngine::row_icon_rect(vis_idx, state.dpi);
            self.icons
                .draw_icon(pixmap, &item.icon_key.0, item.icon_key.1, icon_rect);

            let text_rect =
                LayoutEngine::row_text_rect_for_row(vis_idx, single_toggleable, state.dpi);
            let is_pending = matches!(item.kind, ShelfItemKind::PendingImage { .. });
            let (raw_label, label_color) = if is_pending {
                ("Preparing...", COLOR_TEXT_SECONDARY)
            } else {
                (item.display_name.as_str(), COLOR_TEXT_PRIMARY)
            };
            let truncated = self
                .font
                .truncate_with_ellipsis(raw_label, fn_px, text_rect.w);
            self.font.draw_text(
                pixmap,
                &truncated,
                text_rect.x,
                text_rect.y + text_rect.h * 0.5 + fn_px * 0.34,
                fn_px,
                label_color,
            );

            if single_toggleable && abs_idx == 0 {
                let mode = match item.kind {
                    ShelfItemKind::VirtualText { mode, .. }
                    | ShelfItemKind::VirtualUrl { mode, .. } => Some(mode),
                    _ => None,
                };
                if let Some(mode) = mode {
                    let chip_rect = LayoutEngine::row_mode_toggle_rect(vis_idx, state.dpi);
                    let (chip_bg, chip_border, chip_label) = match mode {
                        TextDragMode::Text => (COLOR_BTN_IDLE, COLOR_BORDER_IDLE, "Text"),
                        TextDragMode::File => (COLOR_BTN_PIN_ACTIVE, COLOR_BORDER_HOVER, "File"),
                    };
                    fill_rounded_rect(pixmap, chip_rect, btn_radius, chip_bg);
                    stroke_rounded_rect(
                        pixmap,
                        chip_rect,
                        btn_radius,
                        (1.0 * scale).max(1.0),
                        chip_border,
                    );
                    self.font.draw_text_centered(
                        pixmap,
                        chip_label,
                        chip_rect,
                        ui_px,
                        COLOR_TEXT_PRIMARY,
                    );
                }
            }

            let size_rect =
                LayoutEngine::row_size_rect_for_row(vis_idx, single_toggleable, state.dpi);
            let size_label = if is_pending {
                "—".to_string()
            } else {
                format_size_bytes(item.is_dir, item.size_bytes)
            };
            self.font.draw_text_right_aligned(
                pixmap,
                &size_label,
                size_rect,
                ui_px,
                COLOR_TEXT_SECONDARY,
            );

            let rm_rect = LayoutEngine::row_remove_btn_rect(vis_idx, state.dpi);
            fill_rounded_rect(pixmap, rm_rect, btn_radius, COLOR_BTN_IDLE);
            self.font
                .draw_text_centered(pixmap, "×", rm_rect, ui_px, COLOR_TEXT_SECONDARY);
        }

        if let Some(thumb) =
            LayoutEngine::scroll_thumb_rect(state.scroll_offset, state.items.len(), state.dpi)
        {
            fill_rounded_rect(pixmap, thumb, thumb.w * 0.5, COLOR_SCROLL_THUMB);
        }
    }
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

fn fill_rect(pixmap: &mut Pixmap, rect: RectF, rgba: [u8; 4]) {
    let Some(r) = Rect::from_xywh(rect.x, rect.y, rect.w.max(0.0), rect.h.max(0.0)) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    pixmap.fill_rect(r, &paint, Transform::identity(), None);
}

fn fill_rounded_rect(pixmap: &mut Pixmap, rect: RectF, radius: f32, rgba: [u8; 4]) {
    let Some(path) = build_rounded_rect_path(rect, radius) else {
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

fn stroke_rounded_rect(pixmap: &mut Pixmap, rect: RectF, radius: f32, width: f32, rgba: [u8; 4]) {
    let inset = width * 0.5;
    let inner = RectF::new(
        rect.x + inset,
        rect.y + inset,
        (rect.w - width).max(0.0),
        (rect.h - width).max(0.0),
    );
    let Some(path) = build_rounded_rect_path(inner, (radius - inset).max(0.0)) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn build_rounded_rect_path(rect: RectF, radius: f32) -> Option<Path> {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
    if r <= 0.0 {
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(rect.x, rect.y, rect.w, rect.h)?);
        return pb.finish();
    }

    // Approximate circular corner arcs with cubic Beziers (`kappa = 0.5522848`).
    let k = r * 0.552_284_8;
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.w;
    let y1 = rect.y + rect.h;

    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

pub fn swizzle_premul_rgba_to_bgra(src: &[u8], dst: &mut [u8]) {
    for (src_px, dst_px) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        dst_px[0] = src_px[2];
        dst_px[1] = src_px[1];
        dst_px[2] = src_px[0];
        dst_px[3] = src_px[3];
    }
}

fn create_bottom_up_bgra_dib(
    cx: i32,
    cy: i32,
    rgba_premul: &[u8],
) -> Result<windows::Win32::Graphics::Gdi::HBITMAP, String> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: cx,
            biHeight: cy, // Positive biHeight -> bottom-up DIB required by SHDRAGIMAGE.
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

    // SAFETY: Allocates an unowned bottom-up HBITMAP transferred to caller (or IDragSourceHelper).
    unsafe {
        let mut bits: *mut c_void = ptr::null_mut();
        let hbmp = CreateDIBSection(HDC::default(), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|err| format!("CreateDIBSection(drag preview) failed: {err}"))?;
        if hbmp.is_invalid() || bits.is_null() {
            if !hbmp.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(hbmp.0));
            }
            return Err("CreateDIBSection(drag preview) returned null pointer".to_string());
        }

        let row_bytes = (cx as usize) * 4;
        let dst = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (cy as usize) * row_bytes);
        for row in 0..(cy as usize) {
            let src_row = &rgba_premul[row * row_bytes..(row + 1) * row_bytes];
            let dst_y = (cy as usize) - 1 - row;
            let dst_row = &mut dst[dst_y * row_bytes..(dst_y + 1) * row_bytes];
            swizzle_premul_rgba_to_bgra(src_row, dst_row);
        }

        Ok(hbmp)
    }
}
