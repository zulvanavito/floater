pub mod icons;
pub mod surface;
pub mod text;

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::time::Instant;

use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path, PathBuilder,
    Pixmap, Point, Rect, SpreadMode, Stroke, Transform,
};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC,
    HGDIOBJ,
};
use windows::Win32::UI::Shell::SHDRAGIMAGE;

use crate::render::icons::IconCache;
use crate::render::surface::CpuSurface;
use crate::render::text::{FontRenderer, FONT_SIZE_FILENAME, FONT_SIZE_UI};
use floater::core::layout::{HitTarget, LayoutEngine, LayoutQuery, PointI, RectF, SizeI};
use floater::core::model::{
    format_batch_summary, format_size_bytes, ShelfItem, ShelfItemKind, TextDragMode,
};
use floater::core::state::{PulseKind, ShelfViewMode, BORDER_PULSE_DURATION};

// Dark-Only Navy-Slate Glass + Cyan-Royal Blue theme matching assets/floater.png.
const COLOR_CARD_BG_TOP: [u8; 4] = [0x11, 0x18, 0x27, 234];
const COLOR_CARD_BG_BOTTOM: [u8; 4] = [0x1A, 0x22, 0x34, 232];
const COLOR_RIM_OUTER: [u8; 4] = [0x00, 0x00, 0x00, 115];
const COLOR_RIM_INNER: [u8; 4] = [0x93, 0xC5, 0xFD, 46];
const COLOR_HAIRLINE_DIVIDER: [u8; 4] = [0x93, 0xC5, 0xFD, 28];

const COLOR_ACCENT_CYAN: [u8; 4] = [0x38, 0xBD, 0xF8, 255];
const COLOR_ACCENT_ROYAL: [u8; 4] = [0x25, 0x63, 0xEB, 255];
const COLOR_AMBER_PULSE: [u8; 4] = [0xF5, 0x9E, 0x0B, 255];
const COLOR_DUPLICATE_ROW: [u8; 4] = [0xF5, 0x9E, 0x0B, 46];

const COLOR_BTN_IDLE_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 22];
const COLOR_BTN_IDLE_RIM: [u8; 4] = [0x94, 0xA3, 0xB8, 42];
const COLOR_BTN_HOVER_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 44];
const COLOR_BTN_HOVER_RIM: [u8; 4] = [0x93, 0xC5, 0xFD, 96];
const COLOR_BTN_CLOSE_HOVER_FILL: [u8; 4] = [0xEF, 0x44, 0x44, 56];
const COLOR_BTN_CLOSE_HOVER_RIM: [u8; 4] = [0xF8, 0x71, 0x71, 130];

const COLOR_TILE_FILL: [u8; 4] = [0x1E, 0x29, 0x3B, 210];
const COLOR_TILE_RIM: [u8; 4] = [0x93, 0xC5, 0xFD, 56];
const COLOR_TRACK_BG: [u8; 4] = [0x0F, 0x17, 0x2A, 195];
const COLOR_COPY_CUE_FILL: [u8; 4] = [0x38, 0xBD, 0xF8, 26];
const COLOR_COPY_CUE_RIM: [u8; 4] = [0x38, 0xBD, 0xF8, 72];

const COLOR_TEXT_PRIMARY: [u8; 4] = [0xF1, 0xF5, 0xF9, 255];
const COLOR_TEXT_SECONDARY: [u8; 4] = [0x94, 0xA3, 0xB8, 255];
const COLOR_TEXT_MUTED_CYAN: [u8; 4] = [0x7D, 0xD3, 0xFC, 255];
const COLOR_TEXT_WARNING_AMBER: [u8; 4] = [0xFB, 0xBF, 0x24, 240];
const COLOR_SCROLL_THUMB: [u8; 4] = [0x93, 0xC5, 0xFD, 110];

const DRAG_PREVIEW_W: f32 = 240.0;
const DRAG_PREVIEW_H: f32 = 44.0;

/// Read-only snapshot of shelf UI state required to paint one frame.
pub struct PaintState<'a> {
    pub items: &'a [ShelfItem],
    pub view_mode: ShelfViewMode,
    pub scroll_offset: usize,
    pub keep_open: bool,
    pub drop_hover: bool,
    pub hovered_target: HitTarget,
    pub border_pulse: Option<(PulseKind, Instant)>,
    pub clipboard_empty: bool,
    pub pending_phase: f32,
    pub copy_only: bool,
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

        let size = LayoutEngine::card_size(state.view_mode, state.dpi);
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
        let radius = 14.0 * scale;
        fill_rounded_rect_gradient(
            &mut pixmap,
            card_rect,
            radius,
            COLOR_CARD_BG_TOP,
            COLOR_CARD_BG_BOTTOM,
        );
        stroke_rounded_rect_gradient(
            &mut pixmap,
            card_rect,
            radius,
            (1.5 * scale).max(1.0),
            COLOR_ACCENT_CYAN,
            COLOR_ACCENT_ROYAL,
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
                fill_rounded_rect_gradient(
                    &mut pixmap,
                    badge_rect,
                    badge_rect.h * 0.5,
                    COLOR_ACCENT_CYAN,
                    COLOR_ACCENT_ROYAL,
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
        let single_toggleable = state.items.len() == 1
            && matches!(
                state.items[0].kind,
                ShelfItemKind::VirtualText { .. } | ShelfItemKind::VirtualUrl { .. }
            );
        let has_pending = state
            .items
            .iter()
            .any(|item| matches!(item.kind, ShelfItemKind::PendingImage { .. }));

        let query = LayoutQuery {
            mode: state.view_mode,
            scroll_offset: state.scroll_offset,
            item_count: state.items.len(),
            single_toggleable,
            has_pending,
            dpi: state.dpi,
        };

        draw_card_shell(pixmap, state, size, scale);
        draw_chrome_buttons(pixmap, state, scale);

        match state.view_mode {
            ShelfViewMode::CompactSquare => {
                self.draw_compact_body(pixmap, state, has_pending, scale);
            }
            ShelfViewMode::ExpandedList => {
                self.draw_expanded_body(pixmap, state, single_toggleable, scale);
            }
        }

        self.draw_footer_buttons(pixmap, state, query, scale);
    }

    fn draw_compact_body(
        &mut self,
        pixmap: &mut Pixmap,
        state: &PaintState<'_>,
        has_pending: bool,
        scale: f32,
    ) {
        if has_pending {
            let label_rect = RectF::new(16.0, 78.0, 188.0, 24.0).scale(scale);
            self.font.draw_text_centered(
                pixmap,
                "Preparing...",
                label_rect,
                13.0 * scale,
                COLOR_TEXT_PRIMARY,
            );

            let track = RectF::new(42.0, 112.0, 136.0, 8.0).scale(scale);
            let track_r = track.h * 0.5;
            fill_rounded_rect(pixmap, track, track_r, COLOR_TRACK_BG);
            stroke_rounded_rect(
                pixmap,
                track,
                track_r,
                (1.0 * scale).max(1.0),
                COLOR_BTN_IDLE_RIM,
            );

            let thumb_w = (46.0 * scale).min(track.w);
            let travel = (track.w - thumb_w).max(0.0);
            let eased = 0.5 - 0.5 * (state.pending_phase * std::f32::consts::TAU).cos();
            let thumb = RectF::new(track.x + travel * eased, track.y, thumb_w, track.h);
            fill_rounded_rect_gradient(
                pixmap,
                thumb,
                thumb.h * 0.5,
                COLOR_ACCENT_CYAN,
                COLOR_ACCENT_ROYAL,
            );

            if state.items.len() > 1 {
                let sub_rect = RectF::new(16.0, 130.0, 188.0, 20.0).scale(scale);
                let sub = format!("{} items staged", state.items.len());
                self.font.draw_text_centered(
                    pixmap,
                    &sub,
                    sub_rect,
                    11.0 * scale,
                    COLOR_TEXT_SECONDARY,
                );
            }
            return;
        }

        if state.items.is_empty() {
            draw_cloud_silhouette(pixmap, scale, state.drop_hover);

            let prompt_rect = RectF::new(16.0, 122.0, 188.0, 24.0).scale(scale);
            if state.clipboard_empty {
                self.font.draw_text_centered(
                    pixmap,
                    "Clipboard empty",
                    prompt_rect,
                    12.5 * scale,
                    COLOR_TEXT_WARNING_AMBER,
                );
            } else {
                let prompt_color = if state.drop_hover {
                    COLOR_TEXT_PRIMARY
                } else {
                    COLOR_TEXT_SECONDARY
                };
                self.font.draw_text_centered(
                    pixmap,
                    "Drop or Paste",
                    prompt_rect,
                    12.5 * scale,
                    prompt_color,
                );
            }
            return;
        }

        // Stacked items presentation (1, 2, or 3+ icons).
        if state.items.len() == 1 {
            let tile = RectF::new(76.0, 52.0, 68.0, 68.0).scale(scale);
            draw_icon_tile(pixmap, tile, 16.0 * scale, 0.0);
            let icon_rect = RectF::new(82.0, 58.0, 56.0, 56.0).scale(scale);
            let first = &state.items[0];
            self.icons
                .draw_icon(pixmap, &first.icon_key.0, first.icon_key.1, icon_rect);
        } else if state.items.len() == 2 {
            let back_tile = RectF::new(72.0, 55.0, 48.0, 48.0).scale(scale);
            draw_icon_tile(pixmap, back_tile, 12.0 * scale, -7.0);
            let back_icon = RectF::new(77.0, 60.0, 38.0, 38.0).scale(scale);
            self.icons.draw_icon_rotated(
                pixmap,
                &state.items[1].icon_key.0,
                state.items[1].icon_key.1,
                back_icon,
                -7.0,
            );

            let front_tile = RectF::new(96.0, 61.0, 48.0, 48.0).scale(scale);
            draw_icon_tile(pixmap, front_tile, 12.0 * scale, 4.0);
            let front_icon = RectF::new(101.0, 66.0, 38.0, 38.0).scale(scale);
            self.icons.draw_icon_rotated(
                pixmap,
                &state.items[0].icon_key.0,
                state.items[0].icon_key.1,
                front_icon,
                4.0,
            );

            self.draw_stack_count_badge(pixmap, state.items.len(), scale);
        } else {
            let left_tile = RectF::new(66.0, 56.0, 46.0, 46.0).scale(scale);
            draw_icon_tile(pixmap, left_tile, 12.0 * scale, -10.0);
            let left_icon = RectF::new(71.0, 61.0, 36.0, 36.0).scale(scale);
            self.icons.draw_icon_rotated(
                pixmap,
                &state.items[2].icon_key.0,
                state.items[2].icon_key.1,
                left_icon,
                -10.0,
            );

            let right_tile = RectF::new(106.0, 57.0, 46.0, 46.0).scale(scale);
            draw_icon_tile(pixmap, right_tile, 12.0 * scale, 9.0);
            let right_icon = RectF::new(111.0, 62.0, 36.0, 36.0).scale(scale);
            self.icons.draw_icon_rotated(
                pixmap,
                &state.items[1].icon_key.0,
                state.items[1].icon_key.1,
                right_icon,
                9.0,
            );

            let center_tile = RectF::new(86.0, 62.0, 48.0, 48.0).scale(scale);
            draw_icon_tile(pixmap, center_tile, 12.0 * scale, 0.0);
            let center_icon = RectF::new(91.0, 67.0, 38.0, 38.0).scale(scale);
            self.icons.draw_icon(
                pixmap,
                &state.items[0].icon_key.0,
                state.items[0].icon_key.1,
                center_icon,
            );

            self.draw_stack_count_badge(pixmap, state.items.len(), scale);
        }

        let summary_raw = format_batch_summary(state.items);
        let summary_rect = RectF::new(14.0, 125.0, 192.0, 22.0).scale(scale);
        let summary_px = 13.0 * scale;
        let summary = self
            .font
            .truncate_with_ellipsis(&summary_raw, summary_px, summary_rect.w);
        self.font.draw_text_centered(
            pixmap,
            &summary,
            summary_rect,
            summary_px,
            COLOR_TEXT_PRIMARY,
        );

        if state.copy_only {
            let cue_text = "Copy only";
            let cue_px = 10.5 * scale;
            let text_w = self.font.measure_width(cue_text, cue_px);
            let pill_w = (text_w + 16.0 * scale).clamp(56.0 * scale, 110.0 * scale);
            let pill_h = 16.0 * scale;
            let pill = RectF::new(
                (220.0 * scale - pill_w) * 0.5,
                150.0 * scale,
                pill_w,
                pill_h,
            );
            fill_rounded_rect(pixmap, pill, pill.h * 0.5, COLOR_COPY_CUE_FILL);
            stroke_rounded_rect(
                pixmap,
                pill,
                pill.h * 0.5,
                (1.0 * scale).max(1.0),
                COLOR_COPY_CUE_RIM,
            );
            self.font
                .draw_text_centered(pixmap, cue_text, pill, cue_px, COLOR_TEXT_MUTED_CYAN);
        } else if state.items.len() == 1 {
            let item = &state.items[0];
            let size_text = format_size_bytes(item.is_dir, item.size_bytes);
            let sub_rect = RectF::new(14.0, 148.0, 192.0, 18.0).scale(scale);
            self.font.draw_text_centered(
                pixmap,
                &size_text,
                sub_rect,
                11.0 * scale,
                COLOR_TEXT_SECONDARY,
            );
        }
    }

    fn draw_stack_count_badge(&mut self, pixmap: &mut Pixmap, count: usize, scale: f32) {
        let label = if count > 99 {
            "99+".to_string()
        } else {
            count.to_string()
        };
        let font_px = 10.5 * scale;
        let text_w = self.font.measure_width(&label, font_px);
        let pill_w = (text_w + 12.0 * scale).max(20.0 * scale);
        let pill_h = 18.0 * scale;
        let badge = RectF::new(134.0 * scale, 50.0 * scale, pill_w, pill_h);
        fill_rounded_rect_gradient(
            pixmap,
            badge,
            pill_h * 0.5,
            COLOR_ACCENT_CYAN,
            COLOR_ACCENT_ROYAL,
        );
        stroke_rounded_rect(
            pixmap,
            badge,
            pill_h * 0.5,
            (1.0 * scale).max(1.0),
            COLOR_CARD_BG_TOP,
        );
        self.font
            .draw_text_centered(pixmap, &label, badge, font_px, COLOR_TEXT_PRIMARY);
    }

    fn draw_expanded_body(
        &mut self,
        pixmap: &mut Pixmap,
        state: &PaintState<'_>,
        single_toggleable: bool,
        scale: f32,
    ) {
        let ui_px = FONT_SIZE_UI * scale;
        let fn_px = FONT_SIZE_FILENAME * scale;

        let count_text = if state.items.len() == 1 {
            "1 item".to_string()
        } else {
            format!("{} items", state.items.len())
        };
        let title_rect = RectF::new(46.0, 10.0, 180.0, 24.0).scale(scale);
        let title_baseline = title_rect.y + title_rect.h * 0.5 + 12.5 * scale * 0.34;
        self.font.draw_text(
            pixmap,
            &count_text,
            title_rect.x,
            title_baseline,
            12.5 * scale,
            COLOR_TEXT_PRIMARY,
        );
        if state.copy_only {
            let count_w = self.font.measure_width(&count_text, 12.5 * scale);
            self.font.draw_text(
                pixmap,
                " · Copy only",
                title_rect.x + count_w,
                title_baseline,
                11.0 * scale,
                COLOR_TEXT_MUTED_CYAN,
            );
        }

        // Subtle hairline dividers framing the scrollable body.
        let top_div = RectF::new(
            12.0 * scale,
            43.5 * scale,
            300.0 * scale - 24.0 * scale,
            (1.0 * scale).max(1.0),
        );
        fill_rect(pixmap, top_div, COLOR_HAIRLINE_DIVIDER);
        let bot_div = RectF::new(
            12.0 * scale,
            263.5 * scale,
            300.0 * scale - 24.0 * scale,
            (1.0 * scale).max(1.0),
        );
        fill_rect(pixmap, bot_div, COLOR_HAIRLINE_DIVIDER);

        let visible = LayoutEngine::visible_row_range(state.scroll_offset, state.items.len());
        for (vis_idx, abs_idx) in visible.enumerate() {
            let item = &state.items[abs_idx];
            if item.highlight_until.is_some_and(|until| state.now < until) {
                let row_rect = LayoutEngine::row_rect(vis_idx, state.dpi);
                fill_rounded_rect(pixmap, row_rect, 10.0 * scale, COLOR_DUPLICATE_ROW);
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
                    let hovered = state.hovered_target == HitTarget::RowModeToggle(0);
                    draw_mode_chip(pixmap, &mut self.font, chip_rect, mode, hovered, scale);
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
                11.0 * scale,
                COLOR_TEXT_SECONDARY,
            );

            let rm_rect = LayoutEngine::row_remove_btn_rect(vis_idx, state.dpi);
            let rm_hovered = state.hovered_target == HitTarget::RowRemove(abs_idx);
            let (rm_fill, rm_rim, cross_color) = if rm_hovered {
                (
                    COLOR_BTN_CLOSE_HOVER_FILL,
                    COLOR_BTN_CLOSE_HOVER_RIM,
                    COLOR_TEXT_PRIMARY,
                )
            } else {
                (
                    COLOR_BTN_IDLE_FILL,
                    COLOR_BTN_IDLE_RIM,
                    COLOR_TEXT_SECONDARY,
                )
            };
            fill_rounded_rect(pixmap, rm_rect, rm_rect.h * 0.5, rm_fill);
            stroke_rounded_rect(
                pixmap,
                rm_rect,
                rm_rect.h * 0.5,
                (1.0 * scale).max(1.0),
                rm_rim,
            );
            draw_cross_glyph(pixmap, rm_rect, (1.3 * scale).max(1.0), cross_color);
        }

        if let Some(thumb) =
            LayoutEngine::scroll_thumb_rect(state.scroll_offset, state.items.len(), state.dpi)
        {
            fill_rounded_rect(pixmap, thumb, thumb.w * 0.5, COLOR_SCROLL_THUMB);
        }
        let _ = ui_px;
    }

    fn draw_footer_buttons(
        &mut self,
        pixmap: &mut Pixmap,
        state: &PaintState<'_>,
        query: LayoutQuery,
        scale: f32,
    ) {
        let (btn_a, btn_b) = LayoutEngine::footer_buttons(query);
        for (target, rect) in [btn_a, btn_b].into_iter().flatten() {
            let hovered = state.hovered_target == target;
            match target {
                HitTarget::PasteBtn => {
                    draw_pill_button(pixmap, &mut self.font, rect, "Paste", hovered, scale);
                }
                HitTarget::CancelPendingBtn => {
                    draw_pill_button(pixmap, &mut self.font, rect, "Cancel", hovered, scale);
                }
                HitTarget::ClearAllBtn => {
                    draw_pill_button(pixmap, &mut self.font, rect, "Clear", hovered, scale);
                }
                HitTarget::RowModeToggle(0) => {
                    if let Some(first) = state.items.first() {
                        let mode = match first.kind {
                            ShelfItemKind::VirtualText { mode, .. }
                            | ShelfItemKind::VirtualUrl { mode, .. } => mode,
                            _ => TextDragMode::Text,
                        };
                        draw_mode_chip(pixmap, &mut self.font, rect, mode, hovered, scale);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

fn draw_card_shell(pixmap: &mut Pixmap, state: &PaintState<'_>, size: SizeI, scale: f32) {
    let radius = LayoutEngine::corner_radius(state.view_mode, state.dpi);
    let full_rect = RectF::new(0.0, 0.0, size.width as f32, size.height as f32);

    fill_rounded_rect_gradient(
        pixmap,
        full_rect,
        radius,
        COLOR_CARD_BG_TOP,
        COLOR_CARD_BG_BOTTOM,
    );

    // Double Glass Rim: 1 px dark outer stroke + 1 px inner ice-blue highlight.
    let rim_w = (1.0 * scale).max(1.0);
    stroke_rounded_rect(pixmap, full_rect, radius, rim_w, COLOR_RIM_OUTER);

    let inner_rect = RectF::new(
        rim_w,
        rim_w,
        (full_rect.w - 2.0 * rim_w).max(0.0),
        (full_rect.h - 2.0 * rim_w).max(0.0),
    );
    stroke_rounded_rect(
        pixmap,
        inner_rect,
        (radius - rim_w).max(0.0),
        rim_w,
        COLOR_RIM_INNER,
    );

    if state.drop_hover {
        let halo_rect = RectF::new(
            2.0 * scale,
            2.0 * scale,
            (full_rect.w - 4.0 * scale).max(0.0),
            (full_rect.h - 4.0 * scale).max(0.0),
        );
        stroke_rounded_rect(
            pixmap,
            halo_rect,
            (radius - 2.0 * scale).max(0.0),
            (3.0 * scale).max(1.5),
            [0x38, 0xBD, 0xF8, 42],
        );
        stroke_rounded_rect_gradient(
            pixmap,
            full_rect,
            radius,
            (2.0 * scale).max(1.5),
            COLOR_ACCENT_CYAN,
            COLOR_ACCENT_ROYAL,
        );
    } else if let Some((kind, until)) = state.border_pulse {
        if state.now < until {
            let t = ((until - state.now).as_secs_f32() / BORDER_PULSE_DURATION.as_secs_f32())
                .clamp(0.0, 1.0);
            let base_rgb = match kind {
                PulseKind::Added => COLOR_ACCENT_CYAN,
                PulseKind::Duplicate => COLOR_AMBER_PULSE,
            };
            let outer_alpha = (230.0 * t).round().clamp(0.0, 255.0) as u8;
            let glow_alpha = (55.0 * t).round().clamp(0.0, 255.0) as u8;
            let glow_rect = RectF::new(
                2.0 * scale,
                2.0 * scale,
                (full_rect.w - 4.0 * scale).max(0.0),
                (full_rect.h - 4.0 * scale).max(0.0),
            );
            stroke_rounded_rect(
                pixmap,
                glow_rect,
                (radius - 2.0 * scale).max(0.0),
                (3.5 * scale).max(1.5),
                [base_rgb[0], base_rgb[1], base_rgb[2], glow_alpha],
            );
            stroke_rounded_rect(
                pixmap,
                full_rect,
                radius,
                (2.0 * scale).max(1.5),
                [base_rgb[0], base_rgb[1], base_rgb[2], outer_alpha],
            );
        }
    }
}

fn draw_chrome_buttons(pixmap: &mut Pixmap, state: &PaintState<'_>, scale: f32) {
    let rim_w = (1.0 * scale).max(1.0);

    // Top-left Hide button (`×`)
    let hide_rect = LayoutEngine::hide_btn_rect(state.view_mode, state.dpi);
    let hide_hovered = state.hovered_target == HitTarget::HideBtn;
    let (hide_fill, hide_rim) = if hide_hovered {
        (COLOR_BTN_CLOSE_HOVER_FILL, COLOR_BTN_CLOSE_HOVER_RIM)
    } else {
        (COLOR_BTN_IDLE_FILL, COLOR_BTN_IDLE_RIM)
    };
    fill_rounded_rect(pixmap, hide_rect, hide_rect.h * 0.5, hide_fill);
    stroke_rounded_rect(pixmap, hide_rect, hide_rect.h * 0.5, rim_w, hide_rim);
    draw_cross_glyph(
        pixmap,
        hide_rect,
        (1.5 * scale).max(1.0),
        if hide_hovered {
            COLOR_TEXT_PRIMARY
        } else {
            COLOR_TEXT_SECONDARY
        },
    );

    // Top-right Pin button (`KeepOpenBtn`)
    let pin_rect = LayoutEngine::keep_open_btn_rect(state.view_mode, state.dpi);
    let pin_hovered = state.hovered_target == HitTarget::KeepOpenBtn;
    if state.keep_open {
        let top = if pin_hovered {
            [0x56, 0xCC, 0xFC, 255]
        } else {
            COLOR_ACCENT_CYAN
        };
        let bot = if pin_hovered {
            [0x3B, 0x82, 0xF6, 255]
        } else {
            COLOR_ACCENT_ROYAL
        };
        fill_rounded_rect_gradient(pixmap, pin_rect, pin_rect.h * 0.5, top, bot);
        stroke_rounded_rect(
            pixmap,
            pin_rect,
            pin_rect.h * 0.5,
            rim_w,
            [0xBA, 0xE6, 0xFD, 160],
        );
    } else {
        let (fill, rim) = if pin_hovered {
            (COLOR_BTN_HOVER_FILL, COLOR_BTN_HOVER_RIM)
        } else {
            (COLOR_BTN_IDLE_FILL, COLOR_BTN_IDLE_RIM)
        };
        fill_rounded_rect(pixmap, pin_rect, pin_rect.h * 0.5, fill);
        stroke_rounded_rect(pixmap, pin_rect, pin_rect.h * 0.5, rim_w, rim);
    }
    draw_pin_glyph(
        pixmap,
        pin_rect,
        state.keep_open,
        scale,
        if state.keep_open || pin_hovered {
            COLOR_TEXT_PRIMARY
        } else {
            COLOR_TEXT_SECONDARY
        },
    );

    // Conditional Expand / Collapse toggle button
    if let Some(toggle_rect) =
        LayoutEngine::toggle_expand_btn_rect(state.view_mode, state.items.len(), state.dpi)
    {
        let hovered = state.hovered_target == HitTarget::ToggleExpandBtn;
        let (fill, rim) = if hovered {
            (COLOR_BTN_HOVER_FILL, COLOR_BTN_HOVER_RIM)
        } else {
            (COLOR_BTN_IDLE_FILL, COLOR_BTN_IDLE_RIM)
        };
        fill_rounded_rect(pixmap, toggle_rect, toggle_rect.h * 0.5, fill);
        stroke_rounded_rect(pixmap, toggle_rect, toggle_rect.h * 0.5, rim_w, rim);
        let glyph_color = if hovered {
            COLOR_TEXT_PRIMARY
        } else {
            COLOR_TEXT_SECONDARY
        };
        match state.view_mode {
            ShelfViewMode::CompactSquare => {
                draw_list_glyph(pixmap, toggle_rect, scale, glyph_color);
            }
            ShelfViewMode::ExpandedList => {
                draw_collapse_square_glyph(pixmap, toggle_rect, scale, glyph_color);
            }
        }
    }
}

fn draw_pill_button(
    pixmap: &mut Pixmap,
    font: &mut FontRenderer,
    rect: RectF,
    label: &str,
    hovered: bool,
    scale: f32,
) {
    let (fill, rim) = if hovered {
        (COLOR_BTN_HOVER_FILL, COLOR_BTN_HOVER_RIM)
    } else {
        (COLOR_BTN_IDLE_FILL, COLOR_BTN_IDLE_RIM)
    };
    let radius = rect.h * 0.5;
    fill_rounded_rect(pixmap, rect, radius, fill);
    stroke_rounded_rect(pixmap, rect, radius, (1.0 * scale).max(1.0), rim);
    font.draw_text_centered(
        pixmap,
        label,
        rect,
        FONT_SIZE_UI * scale,
        COLOR_TEXT_PRIMARY,
    );
}

fn draw_mode_chip(
    pixmap: &mut Pixmap,
    font: &mut FontRenderer,
    rect: RectF,
    mode: TextDragMode,
    hovered: bool,
    scale: f32,
) {
    let radius = rect.h * 0.5;
    let rim_w = (1.0 * scale).max(1.0);
    match mode {
        TextDragMode::File => {
            let top = if hovered {
                [0x56, 0xCC, 0xFC, 255]
            } else {
                COLOR_ACCENT_CYAN
            };
            let bot = if hovered {
                [0x3B, 0x82, 0xF6, 255]
            } else {
                COLOR_ACCENT_ROYAL
            };
            fill_rounded_rect_gradient(pixmap, rect, radius, top, bot);
            stroke_rounded_rect(pixmap, rect, radius, rim_w, [0xBA, 0xE6, 0xFD, 150]);
            font.draw_text_centered(
                pixmap,
                "File",
                rect,
                FONT_SIZE_UI * scale,
                COLOR_TEXT_PRIMARY,
            );
        }
        TextDragMode::Text => {
            let (fill, rim) = if hovered {
                (COLOR_BTN_HOVER_FILL, COLOR_BTN_HOVER_RIM)
            } else {
                (COLOR_BTN_IDLE_FILL, [0x38, 0xBD, 0xF8, 90])
            };
            fill_rounded_rect(pixmap, rect, radius, fill);
            stroke_rounded_rect(pixmap, rect, radius, rim_w, rim);
            font.draw_text_centered(
                pixmap,
                "Text",
                rect,
                FONT_SIZE_UI * scale,
                COLOR_TEXT_PRIMARY,
            );
        }
    }
}

fn draw_icon_tile(pixmap: &mut Pixmap, rect: RectF, radius: f32, angle_deg: f32) {
    let Some(mut path) = build_rounded_rect_path(rect, radius) else {
        return;
    };
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    if angle_deg.abs() > 0.01 {
        let Some(rotated) = path.transform(Transform::from_rotate_at(angle_deg, cx, cy)) else {
            return;
        };
        path = rotated;
    }

    let mut fill_paint = Paint::default();
    fill_paint.set_color_rgba8(
        COLOR_TILE_FILL[0],
        COLOR_TILE_FILL[1],
        COLOR_TILE_FILL[2],
        COLOR_TILE_FILL[3],
    );
    fill_paint.anti_alias = true;
    pixmap.fill_path(
        &path,
        &fill_paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );

    let mut rim_paint = Paint::default();
    rim_paint.set_color_rgba8(
        COLOR_TILE_RIM[0],
        COLOR_TILE_RIM[1],
        COLOR_TILE_RIM[2],
        COLOR_TILE_RIM[3],
    );
    rim_paint.anti_alias = true;
    let stroke = Stroke {
        width: (rect.w * 0.022).max(1.0),
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &rim_paint, &stroke, Transform::identity(), None);
}

fn draw_cloud_silhouette(pixmap: &mut Pixmap, scale: f32, drop_hover: bool) {
    // Minimalist vector cloud silhouette scaled in the center of the 220x220 square.
    // Normalized roughly to (72..148, 66..112) in 96-DPI logical coordinates.
    let ox = 73.0 * scale;
    let oy = 66.0 * scale;
    let w = 74.0 * scale;
    let h = 44.0 * scale;

    let mut pb = PathBuilder::new();
    pb.move_to(ox + 0.22 * w, oy + 0.94 * h);
    pb.cubic_to(
        ox + 0.06 * w,
        oy + 0.94 * h,
        ox + 0.01 * w,
        oy + 0.78 * h,
        ox + 0.04 * w,
        oy + 0.62 * h,
    );
    pb.cubic_to(
        ox + 0.07 * w,
        oy + 0.48 * h,
        ox + 0.16 * w,
        oy + 0.44 * h,
        ox + 0.21 * w,
        oy + 0.45 * h,
    );
    pb.cubic_to(
        ox + 0.21 * w,
        oy + 0.14 * h,
        ox + 0.41 * w,
        oy + 0.02 * h,
        ox + 0.54 * w,
        oy + 0.10 * h,
    );
    pb.cubic_to(
        ox + 0.62 * w,
        oy + 0.15 * h,
        ox + 0.65 * w,
        oy + 0.26 * h,
        ox + 0.66 * w,
        oy + 0.30 * h,
    );
    pb.cubic_to(
        ox + 0.78 * w,
        oy + 0.25 * h,
        ox + 0.88 * w,
        oy + 0.37 * h,
        ox + 0.87 * w,
        oy + 0.51 * h,
    );
    pb.cubic_to(
        ox + 0.97 * w,
        oy + 0.55 * h,
        ox + 0.99 * w,
        oy + 0.73 * h,
        ox + 0.94 * w,
        oy + 0.84 * h,
    );
    pb.cubic_to(
        ox + 0.90 * w,
        oy + 0.93 * h,
        ox + 0.82 * w,
        oy + 0.94 * h,
        ox + 0.76 * w,
        oy + 0.94 * h,
    );
    pb.close();

    let Some(path) = pb.finish() else {
        return;
    };

    let (alpha_top, alpha_bot, stroke_alpha) = if drop_hover {
        (165_u8, 185_u8, 220_u8)
    } else {
        (82_u8, 96_u8, 125_u8)
    };

    let c0 = Color::from_rgba8(
        COLOR_ACCENT_CYAN[0],
        COLOR_ACCENT_CYAN[1],
        COLOR_ACCENT_CYAN[2],
        alpha_top,
    );
    let c1 = Color::from_rgba8(
        COLOR_ACCENT_ROYAL[0],
        COLOR_ACCENT_ROYAL[1],
        COLOR_ACCENT_ROYAL[2],
        alpha_bot,
    );
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(ox, oy),
        Point::from_xy(ox + w, oy + h),
        vec![GradientStop::new(0.0, c0), GradientStop::new(1.0, c1)],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        let mut paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        paint.force_hq_pipeline = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let mut rim = Paint::default();
    rim.set_color_rgba8(
        COLOR_ACCENT_CYAN[0],
        COLOR_ACCENT_CYAN[1],
        COLOR_ACCENT_CYAN[2],
        stroke_alpha,
    );
    rim.anti_alias = true;
    let stroke = Stroke {
        width: (1.3 * scale).max(1.0),
        line_join: LineJoin::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &rim, &stroke, Transform::identity(), None);
}

fn draw_cross_glyph(pixmap: &mut Pixmap, rect: RectF, width: f32, rgba: [u8; 4]) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let half = rect.w * 0.19;

    let mut pb = PathBuilder::new();
    pb.move_to(cx - half, cy - half);
    pb.line_to(cx + half, cy + half);
    pb.move_to(cx + half, cy - half);
    pb.line_to(cx - half, cy + half);
    let Some(path) = pb.finish() else {
        return;
    };

    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_pin_glyph(pixmap: &mut Pixmap, rect: RectF, active: bool, scale: f32, rgba: [u8; 4]) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;

    let mut head_pb = PathBuilder::new();
    head_pb.move_to(cx - 3.6 * scale, cy - 4.2 * scale);
    head_pb.line_to(cx + 3.6 * scale, cy - 4.2 * scale);
    head_pb.line_to(cx + 2.4 * scale, cy - 0.6 * scale);
    head_pb.line_to(cx + 4.4 * scale, cy + 1.4 * scale);
    head_pb.line_to(cx - 4.4 * scale, cy + 1.4 * scale);
    head_pb.line_to(cx - 2.4 * scale, cy - 0.6 * scale);
    head_pb.close();

    if let Some(head_path) = head_pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        if active {
            pixmap.fill_path(
                &head_path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        } else {
            let stroke = Stroke {
                width: (1.25 * scale).max(1.0),
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            pixmap.stroke_path(&head_path, &paint, &stroke, Transform::identity(), None);
        }
    }

    let mut needle_pb = PathBuilder::new();
    needle_pb.move_to(cx, cy + 1.4 * scale);
    needle_pb.line_to(cx, cy + 5.6 * scale);
    if let Some(needle_path) = needle_pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (1.4 * scale).max(1.0),
            line_cap: LineCap::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&needle_path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_list_glyph(pixmap: &mut Pixmap, rect: RectF, scale: f32, rgba: [u8; 4]) {
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let half = 4.6 * scale;
    let gap = 3.2 * scale;

    let mut pb = PathBuilder::new();
    for dy in [-gap, 0.0, gap] {
        pb.move_to(cx - half, cy + dy);
        pb.line_to(cx + half, cy + dy);
    }
    let Some(path) = pb.finish() else {
        return;
    };

    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: (1.5 * scale).max(1.0),
        line_cap: LineCap::Round,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_collapse_square_glyph(pixmap: &mut Pixmap, rect: RectF, scale: f32, rgba: [u8; 4]) {
    let box_rect = RectF::new(
        rect.x + rect.w * 0.28,
        rect.y + rect.h * 0.28,
        rect.w * 0.44,
        rect.h * 0.44,
    );
    stroke_rounded_rect(pixmap, box_rect, 2.5 * scale, (1.4 * scale).max(1.0), rgba);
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

fn fill_rounded_rect_gradient(
    pixmap: &mut Pixmap,
    rect: RectF,
    radius: f32,
    start_rgba: [u8; 4],
    end_rgba: [u8; 4],
) {
    let Some(path) = build_rounded_rect_path(rect, radius) else {
        return;
    };
    let c0 = Color::from_rgba8(start_rgba[0], start_rgba[1], start_rgba[2], start_rgba[3]);
    let c1 = Color::from_rgba8(end_rgba[0], end_rgba[1], end_rgba[2], end_rgba[3]);
    let Some(shader) = LinearGradient::new(
        Point::from_xy(rect.x, rect.y),
        Point::from_xy(rect.x + rect.w, rect.y + rect.h),
        vec![GradientStop::new(0.0, c0), GradientStop::new(1.0, c1)],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };

    let mut paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    paint.force_hq_pipeline = true;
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

fn stroke_rounded_rect_gradient(
    pixmap: &mut Pixmap,
    rect: RectF,
    radius: f32,
    width: f32,
    start_rgba: [u8; 4],
    end_rgba: [u8; 4],
) {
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
    let c0 = Color::from_rgba8(start_rgba[0], start_rgba[1], start_rgba[2], start_rgba[3]);
    let c1 = Color::from_rgba8(end_rgba[0], end_rgba[1], end_rgba[2], end_rgba[3]);
    let Some(shader) = LinearGradient::new(
        Point::from_xy(rect.x, rect.y),
        Point::from_xy(rect.x + rect.w, rect.y + rect.h),
        vec![GradientStop::new(0.0, c0), GradientStop::new(1.0, c1)],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };

    let mut paint = Paint {
        shader,
        anti_alias: true,
        ..Paint::default()
    };
    paint.force_hq_pipeline = true;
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
