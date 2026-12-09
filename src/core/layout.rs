use std::ops::Range;

/// Standard Windows baseline DPI used for logical pixel constants.
pub const BASELINE_DPI: f32 = 96.0;
pub const CARD_WIDTH: f32 = 320.0;
pub const CORNER_RADIUS: f32 = 8.0;
pub const OUTER_PADDING: f32 = 4.0;
pub const HEADER_HEIGHT: f32 = 36.0;
pub const EMPTY_BODY_HEIGHT: f32 = 56.0;
pub const ROW_HEIGHT: f32 = 44.0;
pub const MAX_VISIBLE_ROWS: usize = 6;
pub const SCROLL_THUMB_WIDTH: f32 = 4.0;
pub const MIN_SCROLL_THUMB_HEIGHT: f32 = 20.0;
pub const SPAWN_OFFSET_LOGICAL: f32 = 16.0;
pub const WHEEL_DELTA: i32 = 120;

/// Floating-point rectangle in logical or physical client pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn scale(&self, factor: f32) -> Self {
        Self {
            x: self.x * factor,
            y: self.y * factor,
            w: self.w * factor,
            h: self.h * factor,
        }
    }
}

/// Integer pixel size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SizeI {
    pub width: i32,
    pub height: i32,
}

/// Integer pixel screen coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointI {
    pub x: i32,
    pub y: i32,
}

/// Monitor work area rectangle (`MONITORINFO::rcWork`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// Logical interactive target inside the shelf card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    HeaderMove,
    KeepOpenBtn,
    PasteBtn,
    ClearAllBtn,
    HideBtn,
    RowRemove(usize),
    RowModeToggle(usize),
    ListBody,
    None,
}

/// Pure-Rust DPI-scaled geometry, hit-testing, and monitor clamping calculator.
#[derive(Debug, Default, Clone, Copy)]
pub struct LayoutEngine;

impl LayoutEngine {
    pub fn dpi_scale(dpi: u32) -> f32 {
        if dpi == 0 {
            1.0
        } else {
            dpi as f32 / BASELINE_DPI
        }
    }

    pub fn card_size(item_count: usize, dpi: u32) -> SizeI {
        let scale = Self::dpi_scale(dpi);
        let logical_height = if item_count == 0 {
            HEADER_HEIGHT + EMPTY_BODY_HEIGHT + 2.0 * OUTER_PADDING
        } else {
            let visible_rows = item_count.min(MAX_VISIBLE_ROWS) as f32;
            HEADER_HEIGHT + visible_rows * ROW_HEIGHT + 2.0 * OUTER_PADDING
        };

        SizeI {
            width: (CARD_WIDTH * scale).round() as i32,
            height: (logical_height * scale).round() as i32,
        }
    }

    pub fn header_rect(dpi: u32) -> RectF {
        RectF::new(
            OUTER_PADDING,
            OUTER_PADDING,
            CARD_WIDTH - 2.0 * OUTER_PADDING,
            HEADER_HEIGHT,
        )
        .scale(Self::dpi_scale(dpi))
    }

    pub fn keep_open_btn_rect(dpi: u32) -> RectF {
        RectF::new(8.0, 10.0, 58.0, 24.0).scale(Self::dpi_scale(dpi))
    }

    pub fn item_count_badge_rect(dpi: u32) -> RectF {
        RectF::new(70.0, 10.0, 56.0, 24.0).scale(Self::dpi_scale(dpi))
    }

    pub fn paste_btn_rect(dpi: u32) -> RectF {
        RectF::new(162.0, 10.0, 54.0, 24.0).scale(Self::dpi_scale(dpi))
    }

    pub fn clear_all_btn_rect(dpi: u32) -> RectF {
        RectF::new(222.0, 10.0, 52.0, 24.0).scale(Self::dpi_scale(dpi))
    }

    pub fn hide_btn_rect(dpi: u32) -> RectF {
        RectF::new(280.0, 10.0, 30.0, 24.0).scale(Self::dpi_scale(dpi))
    }

    pub fn list_body_rect(item_count: usize, dpi: u32) -> RectF {
        let body_h = if item_count == 0 {
            EMPTY_BODY_HEIGHT
        } else {
            item_count.min(MAX_VISIBLE_ROWS) as f32 * ROW_HEIGHT
        };

        RectF::new(
            OUTER_PADDING,
            OUTER_PADDING + HEADER_HEIGHT,
            CARD_WIDTH - 2.0 * OUTER_PADDING,
            body_h,
        )
        .scale(Self::dpi_scale(dpi))
    }

    fn row_y_logical(vis_idx: usize) -> f32 {
        OUTER_PADDING + HEADER_HEIGHT + vis_idx as f32 * ROW_HEIGHT
    }

    pub fn row_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(
            OUTER_PADDING,
            Self::row_y_logical(vis_idx),
            CARD_WIDTH - 2.0 * OUTER_PADDING,
            ROW_HEIGHT,
        )
        .scale(Self::dpi_scale(dpi))
    }

    pub fn row_icon_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(12.0, Self::row_y_logical(vis_idx) + 10.0, 24.0, 24.0)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn row_mode_toggle_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(194.0, Self::row_y_logical(vis_idx) + 10.0, 42.0, 24.0)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn row_text_rect_for_row(vis_idx: usize, single_toggleable: bool, dpi: u32) -> RectF {
        let width = if single_toggleable { 146.0 } else { 176.0 };
        RectF::new(44.0, Self::row_y_logical(vis_idx), width, ROW_HEIGHT)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn row_size_rect_for_row(vis_idx: usize, single_toggleable: bool, dpi: u32) -> RectF {
        let (x, width) = if single_toggleable {
            (240.0, 38.0)
        } else {
            (224.0, 54.0)
        };
        RectF::new(x, Self::row_y_logical(vis_idx), width, ROW_HEIGHT).scale(Self::dpi_scale(dpi))
    }

    pub fn row_text_rect(vis_idx: usize, dpi: u32) -> RectF {
        Self::row_text_rect_for_row(vis_idx, false, dpi)
    }

    pub fn row_size_rect(vis_idx: usize, dpi: u32) -> RectF {
        Self::row_size_rect_for_row(vis_idx, false, dpi)
    }

    pub fn row_remove_btn_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(282.0, Self::row_y_logical(vis_idx) + 10.0, 24.0, 24.0)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn visible_row_range(scroll_offset: usize, item_count: usize) -> Range<usize> {
        let clamped_offset = scroll_offset.min(item_count.saturating_sub(MAX_VISIBLE_ROWS));
        let end = (clamped_offset + MAX_VISIBLE_ROWS).min(item_count);
        clamped_offset..end
    }

    pub fn scroll_thumb_rect(scroll_offset: usize, item_count: usize, dpi: u32) -> Option<RectF> {
        if item_count <= MAX_VISIBLE_ROWS {
            return None;
        }

        let scale = Self::dpi_scale(dpi);
        let body_y = OUTER_PADDING + HEADER_HEIGHT;
        let body_h = MAX_VISIBLE_ROWS as f32 * ROW_HEIGHT;
        let max_scroll = (item_count - MAX_VISIBLE_ROWS) as f32;
        let clamped_offset = (scroll_offset as f32).min(max_scroll);

        let raw_thumb_h = body_h * (MAX_VISIBLE_ROWS as f32 / item_count as f32);
        let thumb_h = raw_thumb_h.clamp(MIN_SCROLL_THUMB_HEIGHT, body_h);
        let travel = (body_h - thumb_h).max(0.0);
        let thumb_y = body_y + travel * (clamped_offset / max_scroll);
        let thumb_x = CARD_WIDTH - OUTER_PADDING - SCROLL_THUMB_WIDTH;

        Some(RectF::new(thumb_x, thumb_y, SCROLL_THUMB_WIDTH, thumb_h).scale(scale))
    }

    pub fn hit_test(
        x: f32,
        y: f32,
        scroll_offset: usize,
        item_count: usize,
        single_toggleable: bool,
        dpi: u32,
    ) -> HitTarget {
        if Self::keep_open_btn_rect(dpi).contains(x, y) {
            return HitTarget::KeepOpenBtn;
        }
        if Self::paste_btn_rect(dpi).contains(x, y) {
            return HitTarget::PasteBtn;
        }
        if Self::clear_all_btn_rect(dpi).contains(x, y) {
            return HitTarget::ClearAllBtn;
        }
        if Self::hide_btn_rect(dpi).contains(x, y) {
            return HitTarget::HideBtn;
        }
        if Self::header_rect(dpi).contains(x, y) {
            return HitTarget::HeaderMove;
        }

        if Self::list_body_rect(item_count, dpi).contains(x, y) {
            let visible = Self::visible_row_range(scroll_offset, item_count);
            for (vis_idx, abs_idx) in visible.enumerate() {
                if Self::row_remove_btn_rect(vis_idx, dpi).contains(x, y) {
                    return HitTarget::RowRemove(abs_idx);
                }
                if single_toggleable
                    && item_count == 1
                    && abs_idx == 0
                    && Self::row_mode_toggle_rect(vis_idx, dpi).contains(x, y)
                {
                    return HitTarget::RowModeToggle(0);
                }
            }
            return HitTarget::ListBody;
        }

        HitTarget::None
    }

    pub fn clamp_to_work_area(card_px: SizeI, desired_pos: PointI, rc_work: WorkArea) -> PointI {
        let max_x = (rc_work.right - card_px.width).max(rc_work.left);
        let max_y = (rc_work.bottom - card_px.height).max(rc_work.top);

        PointI {
            x: desired_pos.x.clamp(rc_work.left, max_x),
            y: desired_pos.y.clamp(rc_work.top, max_y),
        }
    }

    /// Computes cursor-adjacent spawn coordinates with forward `16 px` logical offset,
    /// flipping across the cursor when overflowing `rc_work.right` or `rc_work.bottom`.
    pub fn spawn_position_near_cursor(
        card_px: SizeI,
        cursor: PointI,
        dpi: u32,
        rc_work: WorkArea,
    ) -> PointI {
        let offset = (SPAWN_OFFSET_LOGICAL * Self::dpi_scale(dpi)).round() as i32;

        let mut x = cursor.x + offset;
        if x + card_px.width > rc_work.right {
            x = cursor.x - card_px.width - offset;
        }

        let mut y = cursor.y + offset;
        if y + card_px.height > rc_work.bottom {
            y = cursor.y - card_px.height - offset;
        }

        Self::clamp_to_work_area(card_px, PointI { x, y }, rc_work)
    }
}
