pub mod icons;
pub mod surface;
pub mod text;

use std::borrow::Cow;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;
use std::time::Instant;

use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, Path,
    PathBuilder, Pixmap, PixmapPaint, Point, Rect, SpreadMode, Stroke, StrokeDash, Transform,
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
use floater::core::state::{DockEdge, PulseKind, ShelfViewMode, BORDER_PULSE_DURATION};

// Neutral Obsidian/Charcoal Dark theme with a single calm blue accent (Dropover-inspired).
const COLOR_CARD_BG_TOP: [u8; 4] = [0x24, 0x24, 0x27, 255];
const COLOR_CARD_BG_BOTTOM: [u8; 4] = [0x1B, 0x1B, 0x1E, 255];
const COLOR_RIM_OUTER: [u8; 4] = [0x00, 0x00, 0x00, 115];
const COLOR_RIM_INNER: [u8; 4] = [0xFF, 0xFF, 0xFF, 22];
const COLOR_HAIRLINE_DIVIDER: [u8; 4] = [0xFF, 0xFF, 0xFF, 15];

const COLOR_ACCENT: [u8; 4] = [0x3B, 0x82, 0xF6, 255];
const COLOR_ACCENT_SOFT: [u8; 4] = [0x60, 0xA5, 0xFA, 255];
const COLOR_ACCENT_HALO: [u8; 4] = [0x3B, 0x82, 0xF6, 40];
const COLOR_ACCENT_TINT_FILL: [u8; 4] = [0x3B, 0x82, 0xF6, 46];
const COLOR_ACCENT_TINT_HOVER: [u8; 4] = [0x3B, 0x82, 0xF6, 72];
const COLOR_ACCENT_TINT_RIM: [u8; 4] = [0x60, 0xA5, 0xFA, 110];

const COLOR_AMBER_PULSE: [u8; 4] = [0xF5, 0x9E, 0x0B, 255];
const COLOR_DUPLICATE_ROW: [u8; 4] = [0xF5, 0x9E, 0x0B, 34];
const COLOR_ROW_HOVER_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 14];
const COLOR_SELECTED_ROW_FILL: [u8; 4] = [0x3B, 0x82, 0xF6, 34];

const COLOR_CHROME_HOVER_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 26];
const COLOR_CLOSE_HOVER_FILL: [u8; 4] = [0xEF, 0x44, 0x44, 52];
const COLOR_CLOSE_HOVER_GLYPH: [u8; 4] = [0xFC, 0xA5, 0xA5, 255];

const COLOR_PILL_IDLE_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 14];
const COLOR_PILL_HOVER_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 28];
const COLOR_CHIP_TEXT_IDLE_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 16];
const COLOR_CHIP_TEXT_HOVER_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 30];

const COLOR_DROP_ZONE_IDLE_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 6];
const COLOR_DROP_ZONE_HOVER_FILL: [u8; 4] = [0x3B, 0x82, 0xF6, 22];
const COLOR_DROP_ZONE_IDLE_DASH: [u8; 4] = [0xFF, 0xFF, 0xFF, 38];
const COLOR_DROP_ZONE_HOVER_DASH: [u8; 4] = [0x60, 0xA5, 0xFA, 210];

const COLOR_TRACK_BG: [u8; 4] = [0xFF, 0xFF, 0xFF, 22];
const COLOR_COPY_CUE_FILL: [u8; 4] = [0xFF, 0xFF, 0xFF, 12];
const COLOR_DOCK_GRIP_IDLE: [u8; 4] = [0xFF, 0xFF, 0xFF, 58];
const COLOR_DRAG_PREVIEW_BG: [u8; 4] = [0x22, 0x22, 0x26, 255];
const COLOR_DRAG_PREVIEW_RIM: [u8; 4] = [0xFF, 0xFF, 0xFF, 38];

const COLOR_TEXT_PRIMARY: [u8; 4] = [0xF4, 0xF4, 0xF5, 255];
const COLOR_TEXT_PILL_IDLE: [u8; 4] = [0xE4, 0xE4, 0xE7, 240];
const COLOR_TEXT_FILE_CHIP: [u8; 4] = [0xDB, 0xEA, 0xFE, 255];
const COLOR_TEXT_SECONDARY: [u8; 4] = [0xA1, 0xA1, 0xAA, 255];
const COLOR_TEXT_TERTIARY: [u8; 4] = [0x71, 0x71, 0x7A, 255];
const COLOR_TEXT_ROW_RM_IDLE: [u8; 4] = [0xA1, 0xA1, 0xAA, 95];
const COLOR_TEXT_ACCENT: [u8; 4] = [0x60, 0xA5, 0xFA, 255];
const COLOR_TEXT_WARNING_AMBER: [u8; 4] = [0xFB, 0xBF, 0x24, 240];
const COLOR_SCROLL_THUMB: [u8; 4] = [0xFF, 0xFF, 0xFF, 56];

const DRAG_PREVIEW_W: f32 = 240.0;
const DRAG_PREVIEW_H: f32 = 44.0;

/// Read-only snapshot of shelf UI state required to paint one frame.
pub struct PaintState<'a> {
    pub items: &'a [ShelfItem],
    pub selected_indices: &'a [usize],
    pub view_mode: ShelfViewMode,
    pub scroll_offset: usize,
    pub keep_open: bool,
    pub drop_hover: bool,
    pub hovered_target: HitTarget,
    pub border_pulse: Option<(PulseKind, Instant)>,
    pub clipboard_empty: bool,
    pub pending_phase: f32,
    pub copy_only: bool,
    pub thumbnails_enabled: bool,
    pub pos: PointI,
    pub dpi: u32,
    pub now: Instant,
}

/// Pure-CPU renderer coordinating `tiny-skia`, `FontRenderer`, `IconCache`, and `CpuSurface`.
pub struct Renderer {
    dirty: bool,
    pixmap: Option<Pixmap>,
    card_pixmap: Option<Pixmap>,
    surface: Option<CpuSurface>,
    font: FontRenderer,
    icons: IconCache,
}

impl Renderer {
    pub fn new() -> Self {
        Self {
            dirty: true,
            pixmap: None,
            card_pixmap: None,
            surface: None,
            font: FontRenderer::new(),
            icons: IconCache::new(),
        }
    }

    pub fn font_warning(&self) -> Option<&str> {
        self.font.load_warning()
    }

    pub fn set_directwrite_fallback(&mut self, enabled: bool) {
        self.font.set_directwrite_fallback(enabled);
        self.dirty = true;
    }

    pub fn insert_thumbnail(&mut self, normalized_key: String, rgba_48x48: Vec<u8>) {
        self.icons.insert_thumbnail(normalized_key, rgba_48x48);
        self.dirty = true;
    }

    pub fn has_thumbnail(&self, normalized_key: &str) -> bool {
        self.icons.has_thumbnail(normalized_key)
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Frees backing pixel, glyph, thumbnail, and GDI DIB allocations while keeping tray/HWND alive.
    pub fn release_buffers(&mut self) {
        self.pixmap = None;
        self.card_pixmap = None;
        self.surface = None;
        self.font.clear_cache();
        self.icons.clear_thumbnails();
        self.dirty = true;
    }

    /// Repaints the soft drop shadow and visual card into `tiny-skia::Pixmap` and pushes
    /// `UpdateLayeredWindow` when dirty.
    pub fn paint_if_dirty(&mut self, hwnd: HWND, state: &PaintState<'_>) -> Result<bool, String> {
        if !self.dirty {
            return Ok(false);
        }

        let card_size = LayoutEngine::card_size(state.view_mode, state.dpi);
        let pad = LayoutEngine::shadow_insets(state.view_mode, state.dpi);
        let win_size = LayoutEngine::window_size(state.view_mode, state.dpi);
        let win_pos = LayoutEngine::window_origin(state.view_mode, state.pos, state.dpi);

        let win_w = win_size.width.max(1) as u32;
        let win_h = win_size.height.max(1) as u32;
        let card_w = card_size.width.max(1) as u32;
        let card_h = card_size.height.max(1) as u32;

        let needs_new_win_pixmap = match self.pixmap.as_ref() {
            Some(p) => p.width() != win_w || p.height() != win_h,
            None => true,
        };
        if needs_new_win_pixmap {
            self.pixmap = Some(
                Pixmap::new(win_w, win_h)
                    .ok_or_else(|| "failed to allocate tiny-skia window Pixmap".to_string())?,
            );
        }

        let needs_new_card_pixmap = match self.card_pixmap.as_ref() {
            Some(p) => p.width() != card_w || p.height() != card_h,
            None => true,
        };
        if needs_new_card_pixmap {
            self.card_pixmap = Some(
                Pixmap::new(card_w, card_h)
                    .ok_or_else(|| "failed to allocate tiny-skia card Pixmap".to_string())?,
            );
        }

        let scale = LayoutEngine::dpi_scale(state.dpi);
        let mut win_pixmap = self.pixmap.take().expect("allocated above");
        let mut card_pixmap = self.card_pixmap.take().expect("allocated above");
        win_pixmap.fill(Color::TRANSPARENT);
        card_pixmap.fill(Color::TRANSPARENT);

        let card_in_win = RectF::new(
            pad.left as f32,
            pad.top as f32,
            card_size.width as f32,
            card_size.height as f32,
        );
        draw_outer_shadow(
            &mut win_pixmap,
            card_in_win,
            state.view_mode,
            state.dpi,
            scale,
        );
        self.draw_card(&mut card_pixmap, state, card_size, scale);
        win_pixmap.draw_pixmap(
            pad.left,
            pad.top,
            card_pixmap.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );

        let present_res = CpuSurface::present(
            &mut self.surface,
            hwnd,
            win_pos,
            win_size,
            win_pixmap.data(),
        );
        self.pixmap = Some(win_pixmap);
        self.card_pixmap = Some(card_pixmap);
        present_res?;
        self.dirty = false;
        Ok(true)
    }

    /// Builds a `240x44` (96-DPI logical) bottom-up 32-bit BGRA DIB for `IDragSourceHelper`.
    pub fn render_drag_preview(
        &mut self,
        items: &[ShelfItem],
        thumbnails_enabled: bool,
        dpi: u32,
    ) -> Result<SHDRAGIMAGE, String> {
        let scale = LayoutEngine::dpi_scale(dpi);
        let cx = (DRAG_PREVIEW_W * scale).round().max(1.0) as i32;
        let cy = (DRAG_PREVIEW_H * scale).round().max(1.0) as i32;

        let mut pixmap = Pixmap::new(cx as u32, cy as u32)
            .ok_or_else(|| "failed to allocate drag preview Pixmap".to_string())?;
        pixmap.fill(Color::TRANSPARENT);

        let card_rect = RectF::new(0.0, 0.0, cx as f32, cy as f32);
        let radius = 12.0 * scale;
        fill_rounded_rect(&mut pixmap, card_rect, radius, COLOR_DRAG_PREVIEW_BG);
        stroke_rounded_rect(
            &mut pixmap,
            card_rect,
            radius,
            (1.0 * scale).max(1.0),
            COLOR_DRAG_PREVIEW_RIM,
        );

        if let Some(first) = items.first() {
            let icon_rect = RectF::new(10.0, 10.0, 24.0, 24.0).scale(scale);
            self.icons.draw_item_icon(
                &mut pixmap,
                &first.normalized_key,
                &first.icon_key.0,
                first.is_dir,
                thumbnails_enabled,
                icon_rect,
            );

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
                fill_rounded_rect(&mut pixmap, badge_rect, badge_rect.h * 0.5, COLOR_ACCENT);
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
        if let ShelfViewMode::DockedTab(edge) = state.view_mode {
            self.draw_docked_tab(pixmap, state, edge, size, scale);
            return;
        }
        draw_chrome_buttons(pixmap, state, scale);

        match state.view_mode {
            ShelfViewMode::CompactSquare => {
                self.draw_compact_body(pixmap, state, has_pending, scale);
            }
            ShelfViewMode::ExpandedList => {
                self.draw_expanded_body(pixmap, state, single_toggleable, scale);
            }
            ShelfViewMode::DockedTab(_) => {}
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

            let track = RectF::new(42.0, 112.0, 136.0, 4.5).scale(scale);
            let track_r = track.h * 0.5;
            fill_rounded_rect(pixmap, track, track_r, COLOR_TRACK_BG);

            let thumb_w = (46.0 * scale).min(track.w);
            let travel = (track.w - thumb_w).max(0.0);
            let eased = 0.5 - 0.5 * (state.pending_phase * std::f32::consts::TAU).cos();
            let thumb = RectF::new(track.x + travel * eased, track.y, thumb_w, track.h);
            fill_rounded_rect(pixmap, thumb, thumb.h * 0.5, COLOR_ACCENT);

            if state.items.len() > 1 {
                let sub_rect = RectF::new(16.0, 128.0, 188.0, 20.0).scale(scale);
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
            draw_empty_drop_zone(pixmap, scale, state.drop_hover);

            let prompt_rect = RectF::new(28.0, 118.0, 164.0, 24.0).scale(scale);
            if state.clipboard_empty {
                self.font.draw_text_centered(
                    pixmap,
                    "Clipboard empty",
                    prompt_rect,
                    12.5 * scale,
                    COLOR_TEXT_WARNING_AMBER,
                );
            } else {
                let (prompt_label, prompt_color) = if state.drop_hover {
                    ("Release to drop", COLOR_TEXT_PRIMARY)
                } else {
                    ("Drop files here", COLOR_TEXT_SECONDARY)
                };
                self.font.draw_text_centered(
                    pixmap,
                    prompt_label,
                    prompt_rect,
                    12.5 * scale,
                    prompt_color,
                );
            }
            return;
        }

        let active_items: Cow<'_, [ShelfItem]> = if state.selected_indices.is_empty() {
            Cow::Borrowed(state.items)
        } else {
            Cow::Owned(
                state
                    .selected_indices
                    .iter()
                    .filter_map(|&idx| state.items.get(idx).cloned())
                    .collect(),
            )
        };

        // Floating Dropover-style icon presentation (no boxed tile frames).
        if active_items.len() == 1 {
            let icon_rect = RectF::new(79.0, 52.0, 62.0, 62.0).scale(scale);
            draw_floating_icon_shadow(pixmap, icon_rect, 12.0 * scale, 0.0, scale);
            let first = &active_items[0];
            self.icons.draw_item_icon(
                pixmap,
                &first.normalized_key,
                &first.icon_key.0,
                first.is_dir,
                state.thumbnails_enabled,
                icon_rect,
            );
        } else if active_items.len() == 2 {
            let back_icon = RectF::new(73.0, 56.0, 46.0, 46.0).scale(scale);
            draw_floating_icon_shadow(pixmap, back_icon, 10.0 * scale, -8.0, scale);
            let back = &active_items[1];
            self.icons.draw_item_icon_rotated(
                pixmap,
                &back.normalized_key,
                &back.icon_key.0,
                back.is_dir,
                state.thumbnails_enabled,
                back_icon,
                -8.0,
            );

            let front_icon = RectF::new(101.0, 61.0, 46.0, 46.0).scale(scale);
            draw_floating_icon_shadow(pixmap, front_icon, 10.0 * scale, 5.0, scale);
            let front = &active_items[0];
            self.icons.draw_item_icon_rotated(
                pixmap,
                &front.normalized_key,
                &front.icon_key.0,
                front.is_dir,
                state.thumbnails_enabled,
                front_icon,
                5.0,
            );

            self.draw_stack_count_badge(pixmap, active_items.len(), scale);
        } else {
            let left_icon = RectF::new(67.0, 57.0, 44.0, 44.0).scale(scale);
            draw_floating_icon_shadow(pixmap, left_icon, 9.0 * scale, -11.0, scale);
            let left = &active_items[2];
            self.icons.draw_item_icon_rotated(
                pixmap,
                &left.normalized_key,
                &left.icon_key.0,
                left.is_dir,
                state.thumbnails_enabled,
                left_icon,
                -11.0,
            );

            let right_icon = RectF::new(109.0, 58.0, 44.0, 44.0).scale(scale);
            draw_floating_icon_shadow(pixmap, right_icon, 9.0 * scale, 9.0, scale);
            let right = &active_items[1];
            self.icons.draw_item_icon_rotated(
                pixmap,
                &right.normalized_key,
                &right.icon_key.0,
                right.is_dir,
                state.thumbnails_enabled,
                right_icon,
                9.0,
            );

            let center_icon = RectF::new(86.0, 62.0, 48.0, 48.0).scale(scale);
            draw_floating_icon_shadow(pixmap, center_icon, 10.0 * scale, 0.0, scale);
            let center = &active_items[0];
            self.icons.draw_item_icon(
                pixmap,
                &center.normalized_key,
                &center.icon_key.0,
                center.is_dir,
                state.thumbnails_enabled,
                center_icon,
            );

            self.draw_stack_count_badge(pixmap, active_items.len(), scale);
        }

        let summary_raw = format_batch_summary(&active_items);
        let summary_rect = RectF::new(14.0, 126.0, 192.0, 22.0).scale(scale);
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
            self.font
                .draw_text_centered(pixmap, cue_text, pill, cue_px, COLOR_TEXT_ACCENT);
        } else if !state.selected_indices.is_empty() {
            let sel_text = if active_items.len() == 1 {
                let item = &active_items[0];
                format!(
                    "{} of {} selected · {}",
                    active_items.len(),
                    state.items.len(),
                    format_size_bytes(item.is_dir, item.size_bytes)
                )
            } else {
                format!("{} of {} selected", active_items.len(), state.items.len())
            };
            let sub_rect = RectF::new(14.0, 148.0, 192.0, 18.0).scale(scale);
            let truncated = self
                .font
                .truncate_with_ellipsis(&sel_text, 11.0 * scale, sub_rect.w);
            self.font.draw_text_centered(
                pixmap,
                &truncated,
                sub_rect,
                11.0 * scale,
                COLOR_TEXT_ACCENT,
            );
        } else if active_items.len() == 1 {
            let item = &active_items[0];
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
        let badge = RectF::new(132.0 * scale, 49.0 * scale, pill_w, pill_h);
        fill_rounded_rect(pixmap, badge, pill_h * 0.5, COLOR_ACCENT);
        stroke_rounded_rect(
            pixmap,
            badge,
            pill_h * 0.5,
            (1.5 * scale).max(1.0),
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

        let count_text = if !state.selected_indices.is_empty() {
            format!(
                "{} of {} selected",
                state.selected_indices.len(),
                state.items.len()
            )
        } else if state.items.len() == 1 {
            "1 item".to_string()
        } else {
            format!("{} items", state.items.len())
        };
        let title_rect = RectF::new(46.0, 10.0, 180.0, 24.0).scale(scale);
        let title_baseline = title_rect.y + title_rect.h * 0.5 + 12.5 * scale * 0.34;
        let copy_cue = if state.copy_only { " · Copy only" } else { "" };
        let cue_w = if state.copy_only {
            self.font.measure_width(copy_cue, 11.0 * scale)
        } else {
            0.0
        };
        let max_title_w = (title_rect.w - cue_w).max(40.0 * scale);
        let rendered_count =
            self.font
                .truncate_with_ellipsis(&count_text, 12.5 * scale, max_title_w);
        self.font.draw_text(
            pixmap,
            &rendered_count,
            title_rect.x,
            title_baseline,
            12.5 * scale,
            COLOR_TEXT_PRIMARY,
        );
        if state.copy_only {
            let count_w = self.font.measure_width(&rendered_count, 12.5 * scale);
            self.font.draw_text(
                pixmap,
                copy_cue,
                title_rect.x + count_w,
                title_baseline,
                11.0 * scale,
                COLOR_TEXT_ACCENT,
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
            let row_rect = LayoutEngine::row_rect(vis_idx, state.dpi);
            let is_selected = state.selected_indices.binary_search(&abs_idx).is_ok();
            let is_duplicate = item.highlight_until.is_some_and(|until| state.now < until);
            let rm_hovered = state.hovered_target == HitTarget::RowRemove(abs_idx);
            let is_row_hovered = state.hovered_target == HitTarget::RowSelect(abs_idx)
                || rm_hovered
                || (abs_idx == 0 && state.hovered_target == HitTarget::RowModeToggle(0));

            if is_duplicate {
                fill_rounded_rect(pixmap, row_rect, 8.0 * scale, COLOR_DUPLICATE_ROW);
            } else if is_selected {
                fill_rounded_rect(pixmap, row_rect, 8.0 * scale, COLOR_SELECTED_ROW_FILL);
            } else if is_row_hovered {
                fill_rounded_rect(pixmap, row_rect, 8.0 * scale, COLOR_ROW_HOVER_FILL);
            }

            if is_selected {
                stroke_rounded_rect(
                    pixmap,
                    row_rect,
                    8.0 * scale,
                    (1.0 * scale).max(1.0),
                    COLOR_ACCENT_TINT_RIM,
                );
            }

            let icon_rect = LayoutEngine::row_icon_rect(vis_idx, state.dpi);
            self.icons.draw_item_icon(
                pixmap,
                &item.normalized_key,
                &item.icon_key.0,
                item.is_dir,
                state.thumbnails_enabled,
                icon_rect,
            );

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
            if rm_hovered {
                fill_rounded_rect(pixmap, rm_rect, rm_rect.h * 0.5, COLOR_CLOSE_HOVER_FILL);
            }
            let cross_color = if rm_hovered {
                COLOR_CLOSE_HOVER_GLYPH
            } else if is_row_hovered {
                COLOR_TEXT_SECONDARY
            } else {
                COLOR_TEXT_ROW_RM_IDLE
            };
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

    fn draw_docked_tab(
        &mut self,
        pixmap: &mut Pixmap,
        state: &PaintState<'_>,
        edge: DockEdge,
        size: SizeI,
        scale: f32,
    ) {
        let hovered = state.hovered_target == HitTarget::DockTab || state.drop_hover;
        let w = size.width as f32;
        let h = size.height as f32;

        // Minimal vertical grab handle along the screen edge.
        let bar_w = 2.5 * scale;
        let bar_x = match edge {
            DockEdge::Left => 2.5 * scale,
            DockEdge::Right => w - bar_w - 2.5 * scale,
        };
        let bar_rect = RectF::new(bar_x, 22.0 * scale, bar_w, h - 44.0 * scale);
        let bar_color = if hovered {
            COLOR_ACCENT_SOFT
        } else {
            COLOR_DOCK_GRIP_IDLE
        };
        fill_rounded_rect(pixmap, bar_rect, bar_w * 0.5, bar_color);

        let has_items = !state.items.is_empty();
        let chevron_cy = if has_items { h * 0.36 } else { h * 0.5 };
        let cx = w * 0.5
            + match edge {
                DockEdge::Left => 1.5 * scale,
                DockEdge::Right => -1.5 * scale,
            };
        let arm = 3.8 * scale;
        let dir = match edge {
            DockEdge::Left => 1.0,
            DockEdge::Right => -1.0,
        };

        let mut pb = PathBuilder::new();
        pb.move_to(cx - dir * arm * 0.5, chevron_cy - arm);
        pb.line_to(cx + dir * arm * 0.5, chevron_cy);
        pb.line_to(cx - dir * arm * 0.5, chevron_cy + arm);
        if let Some(path) = pb.finish() {
            let stroke = Stroke {
                width: (1.7 * scale).max(1.2),
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            let [r, g, b, a] = if hovered {
                COLOR_TEXT_PRIMARY
            } else {
                COLOR_TEXT_SECONDARY
            };
            let mut paint = Paint::default();
            paint.set_color_rgba8(r, g, b, a);
            paint.anti_alias = true;
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }

        if has_items {
            let badge_rect = RectF::new(
                4.0 * scale,
                h * 0.58,
                (w - 8.0 * scale).max(16.0 * scale),
                18.0 * scale,
            );
            fill_rounded_rect(pixmap, badge_rect, badge_rect.h * 0.5, COLOR_ACCENT);
            let label = if state.items.len() > 99 {
                "99+".to_string()
            } else {
                state.items.len().to_string()
            };
            self.font.draw_text_centered(
                pixmap,
                &label,
                badge_rect,
                10.5 * scale,
                COLOR_TEXT_PRIMARY,
            );
        }
    }
}

impl Default for Renderer {
    fn default() -> Self {
        Self::new()
    }
}

fn build_card_path(rect: RectF, radius: f32, view_mode: ShelfViewMode) -> Option<Path> {
    match view_mode {
        ShelfViewMode::DockedTab(DockEdge::Left) => {
            build_asymmetric_rounded_rect_path(rect, 0.0, radius, radius, 0.0)
        }
        ShelfViewMode::DockedTab(DockEdge::Right) => {
            build_asymmetric_rounded_rect_path(rect, radius, 0.0, 0.0, radius)
        }
        ShelfViewMode::CompactSquare | ShelfViewMode::ExpandedList => {
            build_rounded_rect_path(rect, radius)
        }
    }
}

fn draw_outer_shadow(
    win_pixmap: &mut Pixmap,
    card_rect: RectF,
    view_mode: ShelfViewMode,
    dpi: u32,
    scale: f32,
) {
    let radius = LayoutEngine::corner_radius(view_mode, dpi);
    let layers = 10;
    for i in 0..layers {
        let t = i as f32 / (layers - 1) as f32;
        let spread = (9.5 - 9.0 * t) * scale;
        let dy = (5.0 - 4.0 * t) * scale;
        let alpha = (3.0 + 11.0 * t * t).round().clamp(1.0, 20.0) as u8;

        let (x, w, tl, tr, br, bl) = match view_mode {
            ShelfViewMode::DockedTab(DockEdge::Left) => (
                card_rect.x,
                card_rect.w + spread,
                0.0,
                radius + spread * 0.6,
                radius + spread * 0.6,
                0.0,
            ),
            ShelfViewMode::DockedTab(DockEdge::Right) => (
                card_rect.x - spread,
                card_rect.w + spread,
                radius + spread * 0.6,
                0.0,
                0.0,
                radius + spread * 0.6,
            ),
            ShelfViewMode::CompactSquare | ShelfViewMode::ExpandedList => (
                card_rect.x - spread,
                card_rect.w + spread * 2.0,
                radius + spread * 0.6,
                radius + spread * 0.6,
                radius + spread * 0.6,
                radius + spread * 0.6,
            ),
        };
        let shadow_rect = RectF::new(x, card_rect.y - spread + dy, w, card_rect.h + spread * 2.0);
        if let Some(path) = build_asymmetric_rounded_rect_path(shadow_rect, tl, tr, br, bl) {
            let mut paint = Paint::default();
            paint.set_color_rgba8(0, 0, 0, alpha);
            paint.anti_alias = true;
            win_pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Clear shadow behind the translucent card interior to prevent double-darkening.
    let inset = (1.0 * scale).max(1.0);
    let inner_rect = RectF::new(
        card_rect.x
            + match view_mode {
                ShelfViewMode::DockedTab(DockEdge::Left) => 0.0,
                _ => inset,
            },
        card_rect.y + inset,
        (card_rect.w
            - match view_mode {
                ShelfViewMode::DockedTab(_) => inset,
                _ => inset * 2.0,
            })
        .max(0.0),
        (card_rect.h - inset * 2.0).max(0.0),
    );
    if let Some(clear_path) = build_card_path(inner_rect, (radius - inset).max(0.0), view_mode) {
        let clear_paint = Paint {
            blend_mode: BlendMode::Clear,
            anti_alias: true,
            ..Paint::default()
        };
        win_pixmap.fill_path(
            &clear_path,
            &clear_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_card_shell(pixmap: &mut Pixmap, state: &PaintState<'_>, size: SizeI, scale: f32) {
    let radius = LayoutEngine::corner_radius(state.view_mode, state.dpi);
    let full_rect = RectF::new(0.0, 0.0, size.width as f32, size.height as f32);

    if let Some(fill_path) = build_card_path(full_rect, radius, state.view_mode) {
        let c0 = Color::from_rgba8(
            COLOR_CARD_BG_TOP[0],
            COLOR_CARD_BG_TOP[1],
            COLOR_CARD_BG_TOP[2],
            COLOR_CARD_BG_TOP[3],
        );
        let c1 = Color::from_rgba8(
            COLOR_CARD_BG_BOTTOM[0],
            COLOR_CARD_BG_BOTTOM[1],
            COLOR_CARD_BG_BOTTOM[2],
            COLOR_CARD_BG_BOTTOM[3],
        );
        if let Some(shader) = LinearGradient::new(
            Point::from_xy(full_rect.x, full_rect.y),
            Point::from_xy(full_rect.x, full_rect.y + full_rect.h),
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
                &fill_path,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    // Subtle 2-layer obsidian rim: 1 px dark outer edge + 1 px faint neutral highlight inside.
    let rim_w = (1.0 * scale).max(1.0);
    stroke_card_path(
        pixmap,
        full_rect,
        radius,
        rim_w,
        state.view_mode,
        COLOR_RIM_OUTER,
    );

    let inner_rect = RectF::new(
        rim_w,
        rim_w,
        (full_rect.w - 2.0 * rim_w).max(0.0),
        (full_rect.h - 2.0 * rim_w).max(0.0),
    );
    stroke_card_path(
        pixmap,
        inner_rect,
        (radius - rim_w).max(0.0),
        rim_w,
        state.view_mode,
        COLOR_RIM_INNER,
    );

    if state.drop_hover {
        let halo_rect = RectF::new(
            2.0 * scale,
            2.0 * scale,
            (full_rect.w - 4.0 * scale).max(0.0),
            (full_rect.h - 4.0 * scale).max(0.0),
        );
        stroke_card_path(
            pixmap,
            halo_rect,
            (radius - 2.0 * scale).max(0.0),
            (3.0 * scale).max(1.5),
            state.view_mode,
            COLOR_ACCENT_HALO,
        );
        stroke_card_path(
            pixmap,
            full_rect,
            radius,
            (1.8 * scale).max(1.3),
            state.view_mode,
            COLOR_ACCENT_SOFT,
        );
    } else if let Some((kind, until)) = state.border_pulse {
        if state.now < until {
            let t = ((until - state.now).as_secs_f32() / BORDER_PULSE_DURATION.as_secs_f32())
                .clamp(0.0, 1.0);
            let base_rgb = match kind {
                PulseKind::Added => COLOR_ACCENT_SOFT,
                PulseKind::Duplicate => COLOR_AMBER_PULSE,
            };
            let outer_alpha = (220.0 * t).round().clamp(0.0, 255.0) as u8;
            let glow_alpha = (46.0 * t).round().clamp(0.0, 255.0) as u8;
            let glow_rect = RectF::new(
                2.0 * scale,
                2.0 * scale,
                (full_rect.w - 4.0 * scale).max(0.0),
                (full_rect.h - 4.0 * scale).max(0.0),
            );
            stroke_card_path(
                pixmap,
                glow_rect,
                (radius - 2.0 * scale).max(0.0),
                (3.0 * scale).max(1.5),
                state.view_mode,
                [base_rgb[0], base_rgb[1], base_rgb[2], glow_alpha],
            );
            stroke_card_path(
                pixmap,
                full_rect,
                radius,
                (1.8 * scale).max(1.3),
                state.view_mode,
                [base_rgb[0], base_rgb[1], base_rgb[2], outer_alpha],
            );
        }
    }
}

fn stroke_card_path(
    pixmap: &mut Pixmap,
    rect: RectF,
    radius: f32,
    width: f32,
    view_mode: ShelfViewMode,
    rgba: [u8; 4],
) {
    let inset = width * 0.5;
    let inner = RectF::new(
        rect.x + inset,
        rect.y + inset,
        (rect.w - width).max(0.0),
        (rect.h - width).max(0.0),
    );
    let Some(path) = build_card_path(inner, (radius - inset).max(0.0), view_mode) else {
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

fn draw_chrome_buttons(pixmap: &mut Pixmap, state: &PaintState<'_>, scale: f32) {
    // Top-left Hide button (`×`) — borderless ghost at rest, soft red hover.
    let hide_rect = LayoutEngine::hide_btn_rect(state.view_mode, state.dpi);
    let hide_hovered = state.hovered_target == HitTarget::HideBtn;
    if hide_hovered {
        fill_rounded_rect(pixmap, hide_rect, hide_rect.h * 0.5, COLOR_CLOSE_HOVER_FILL);
    }
    draw_cross_glyph(
        pixmap,
        hide_rect,
        (1.4 * scale).max(1.0),
        if hide_hovered {
            COLOR_CLOSE_HOVER_GLYPH
        } else {
            COLOR_TEXT_SECONDARY
        },
    );

    // Top-right Pin button (`KeepOpenBtn`) — ghost when idle, calm blue tint when pinned.
    let pin_rect = LayoutEngine::keep_open_btn_rect(state.view_mode, state.dpi);
    let pin_hovered = state.hovered_target == HitTarget::KeepOpenBtn;
    if state.keep_open {
        let fill = if pin_hovered {
            COLOR_ACCENT_TINT_HOVER
        } else {
            COLOR_ACCENT_TINT_FILL
        };
        fill_rounded_rect(pixmap, pin_rect, pin_rect.h * 0.5, fill);
    } else if pin_hovered {
        fill_rounded_rect(pixmap, pin_rect, pin_rect.h * 0.5, COLOR_CHROME_HOVER_FILL);
    }
    draw_pin_glyph(
        pixmap,
        pin_rect,
        state.keep_open,
        scale,
        if state.keep_open {
            COLOR_ACCENT_SOFT
        } else if pin_hovered {
            COLOR_TEXT_PRIMARY
        } else {
            COLOR_TEXT_SECONDARY
        },
    );

    // Conditional Expand / Collapse toggle button — borderless ghost at rest.
    if let Some(toggle_rect) =
        LayoutEngine::toggle_expand_btn_rect(state.view_mode, state.items.len(), state.dpi)
    {
        let hovered = state.hovered_target == HitTarget::ToggleExpandBtn;
        if hovered {
            fill_rounded_rect(
                pixmap,
                toggle_rect,
                toggle_rect.h * 0.5,
                COLOR_CHROME_HOVER_FILL,
            );
        }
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
            ShelfViewMode::DockedTab(_) => {}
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
    let (fill, text_color) = if hovered {
        (COLOR_PILL_HOVER_FILL, COLOR_TEXT_PRIMARY)
    } else {
        (COLOR_PILL_IDLE_FILL, COLOR_TEXT_PILL_IDLE)
    };
    fill_rounded_rect(pixmap, rect, rect.h * 0.5, fill);
    font.draw_text_centered(pixmap, label, rect, FONT_SIZE_UI * scale, text_color);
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
            let fill = if hovered {
                COLOR_ACCENT_TINT_HOVER
            } else {
                COLOR_ACCENT_TINT_FILL
            };
            fill_rounded_rect(pixmap, rect, radius, fill);
            stroke_rounded_rect(pixmap, rect, radius, rim_w, COLOR_ACCENT_TINT_RIM);
            font.draw_text_centered(
                pixmap,
                "File",
                rect,
                FONT_SIZE_UI * scale,
                COLOR_TEXT_FILE_CHIP,
            );
        }
        TextDragMode::Text => {
            let (fill, text_color) = if hovered {
                (COLOR_CHIP_TEXT_HOVER_FILL, COLOR_TEXT_PRIMARY)
            } else {
                (COLOR_CHIP_TEXT_IDLE_FILL, COLOR_TEXT_PILL_IDLE)
            };
            fill_rounded_rect(pixmap, rect, radius, fill);
            font.draw_text_centered(pixmap, "Text", rect, FONT_SIZE_UI * scale, text_color);
        }
    }
}

fn draw_floating_icon_shadow(
    pixmap: &mut Pixmap,
    rect: RectF,
    radius: f32,
    angle_deg: f32,
    scale: f32,
) {
    let layers = [(2.6, 2.8, 22_u8), (1.4, 1.8, 32_u8), (0.4, 1.0, 36_u8)];
    for (spread, dy, alpha) in layers {
        let s_rect = RectF::new(
            rect.x - spread * scale,
            rect.y - spread * scale + dy * scale,
            rect.w + spread * 2.0 * scale,
            rect.h + spread * 2.0 * scale,
        );
        let Some(path) = build_rounded_rect_path(s_rect, radius + spread * 0.5 * scale) else {
            continue;
        };
        let path = if angle_deg.abs() > 0.01 {
            let cx = s_rect.x + s_rect.w * 0.5;
            let cy = s_rect.y + s_rect.h * 0.5;
            let Some(rotated) = path.transform(Transform::from_rotate_at(angle_deg, cx, cy)) else {
                continue;
            };
            rotated
        } else {
            path
        };
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, alpha);
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_empty_drop_zone(pixmap: &mut Pixmap, scale: f32, drop_hover: bool) {
    let zone = RectF::new(22.0, 48.0, 176.0, 118.0).scale(scale);
    let radius = 16.0 * scale;
    let fill = if drop_hover {
        COLOR_DROP_ZONE_HOVER_FILL
    } else {
        COLOR_DROP_ZONE_IDLE_FILL
    };
    fill_rounded_rect(pixmap, zone, radius, fill);

    let dash_color = if drop_hover {
        COLOR_DROP_ZONE_HOVER_DASH
    } else {
        COLOR_DROP_ZONE_IDLE_DASH
    };
    let stroke_w = (1.3 * scale).max(1.0);
    let inset = stroke_w * 0.5;
    let dash_rect = RectF::new(
        zone.x + inset,
        zone.y + inset,
        (zone.w - stroke_w).max(0.0),
        (zone.h - stroke_w).max(0.0),
    );
    if let Some(path) = build_rounded_rect_path(dash_rect, (radius - inset).max(0.0)) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(dash_color[0], dash_color[1], dash_color[2], dash_color[3]);
        paint.anti_alias = true;
        let stroke = Stroke {
            width: stroke_w,
            line_cap: LineCap::Round,
            dash: StrokeDash::new(vec![5.0 * scale, 4.5 * scale], 0.0),
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }

    // Minimalist Dropover-style downward arrow + open tray glyph centered above the prompt.
    let cx = 110.0 * scale;
    let cy = 88.0 * scale;
    let glyph_color = if drop_hover {
        COLOR_ACCENT_SOFT
    } else {
        COLOR_TEXT_TERTIARY
    };
    let mut pb = PathBuilder::new();
    // Vertical arrow shaft
    pb.move_to(cx, cy - 11.0 * scale);
    pb.line_to(cx, cy + 4.0 * scale);
    // Arrowhead chevron
    pb.move_to(cx - 5.5 * scale, cy - 1.5 * scale);
    pb.line_to(cx, cy + 4.5 * scale);
    pb.line_to(cx + 5.5 * scale, cy - 1.5 * scale);
    // Open tray base
    pb.move_to(cx - 11.0 * scale, cy + 6.5 * scale);
    pb.line_to(cx - 11.0 * scale, cy + 10.5 * scale);
    pb.line_to(cx + 11.0 * scale, cy + 10.5 * scale);
    pb.line_to(cx + 11.0 * scale, cy + 6.5 * scale);

    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(
            glyph_color[0],
            glyph_color[1],
            glyph_color[2],
            glyph_color[3],
        );
        paint.anti_alias = true;
        let stroke = Stroke {
            width: (1.6 * scale).max(1.1),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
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

fn stroke_rounded_rect(pixmap: &mut Pixmap, rect: RectF, radius: f32, width: f32, rgba: [u8; 4]) {
    stroke_card_path(
        pixmap,
        rect,
        radius,
        width,
        ShelfViewMode::CompactSquare,
        rgba,
    );
}

fn build_rounded_rect_path(rect: RectF, radius: f32) -> Option<Path> {
    build_asymmetric_rounded_rect_path(rect, radius, radius, radius, radius)
}

fn build_asymmetric_rounded_rect_path(
    rect: RectF,
    tl: f32,
    tr: f32,
    br: f32,
    bl: f32,
) -> Option<Path> {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let max_r = (rect.w * 0.5).min(rect.h * 0.5).max(0.0);
    let r_tl = tl.clamp(0.0, max_r);
    let r_tr = tr.clamp(0.0, max_r);
    let r_br = br.clamp(0.0, max_r);
    let r_bl = bl.clamp(0.0, max_r);

    if r_tl <= 0.0 && r_tr <= 0.0 && r_br <= 0.0 && r_bl <= 0.0 {
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_xywh(rect.x, rect.y, rect.w, rect.h)?);
        return pb.finish();
    }

    const KAPPA: f32 = 0.552_284_8;
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.x + rect.w;
    let y1 = rect.y + rect.h;

    let mut pb = PathBuilder::new();
    pb.move_to(x0 + r_tl, y0);
    pb.line_to(x1 - r_tr, y0);
    if r_tr > 0.0 {
        let k = r_tr * KAPPA;
        pb.cubic_to(x1 - r_tr + k, y0, x1, y0 + r_tr - k, x1, y0 + r_tr);
    }
    pb.line_to(x1, y1 - r_br);
    if r_br > 0.0 {
        let k = r_br * KAPPA;
        pb.cubic_to(x1, y1 - r_br + k, x1 - r_br + k, y1, x1 - r_br, y1);
    }
    pb.line_to(x0 + r_bl, y1);
    if r_bl > 0.0 {
        let k = r_bl * KAPPA;
        pb.cubic_to(x0 + r_bl - k, y1, x0, y1 - r_bl + k, x0, y1 - r_bl);
    }
    pb.line_to(x0, y0 + r_tl);
    if r_tl > 0.0 {
        let k = r_tl * KAPPA;
        pb.cubic_to(x0, y0 + r_tl - k, x0 + r_tl - k, y0, x0 + r_tl, y0);
    }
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
