use std::ops::Range;

use crate::core::state::{DockEdge, ShelfViewMode};

/// Standard Windows baseline DPI used for logical pixel constants.
pub const BASELINE_DPI: f32 = 96.0;
pub const COMPACT_SIZE: f32 = 220.0;
pub const COMPACT_CORNER_RADIUS: f32 = 24.0;
pub const COMPACT_HEADER_HEIGHT: f32 = 44.0;
pub const COMPACT_FOOTER_HEIGHT: f32 = 46.0;
pub const CHROME_BTN_SIZE: f32 = 24.0;

pub const EXPANDED_WIDTH: f32 = 300.0;
pub const EXPANDED_HEIGHT: f32 = 308.0;
pub const EXPANDED_CORNER_RADIUS: f32 = 22.0;
pub const EXPANDED_HEADER_HEIGHT: f32 = 44.0;
pub const EXPANDED_FOOTER_HEIGHT: f32 = 44.0;
pub const DOCK_TAB_WIDTH: f32 = 28.0;
pub const DOCK_TAB_HEIGHT: f32 = 104.0;
pub const DOCK_TAB_CORNER_RADIUS: f32 = 12.0;
pub const DOCK_SNAP_THRESHOLD: f32 = 16.0;
pub const SHADOW_PAD_LEFT_LOGICAL: f32 = 14.0;
pub const SHADOW_PAD_TOP_LOGICAL: f32 = 10.0;
pub const SHADOW_PAD_RIGHT_LOGICAL: f32 = 14.0;
pub const SHADOW_PAD_BOTTOM_LOGICAL: f32 = 20.0;
pub const DOCK_SHADOW_PAD_EXPOSED_LOGICAL: f32 = 14.0;
pub const DOCK_SHADOW_PAD_TOP_LOGICAL: f32 = 10.0;
pub const DOCK_SHADOW_PAD_BOTTOM_LOGICAL: f32 = 14.0;
pub const ROW_HEIGHT: f32 = 44.0;
pub const MAX_VISIBLE_ROWS: usize = 5;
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

/// Physical pixel padding surrounding the visual card for soft outer drop shadow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowInsets {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitTarget {
    HeaderMove,
    KeepOpenBtn,
    ToggleExpandBtn,
    PasteBtn,
    CancelPendingBtn,
    ClearAllBtn,
    HideBtn,
    RowRemove(usize),
    RowModeToggle(usize),
    RowSelect(usize),
    DockTab,
    ListBody,
    #[default]
    None,
}

/// Button target paired with its scaled rectangle.
pub type FooterButton = (HitTarget, RectF);

/// Parameters required to evaluate layout hit-testing and footer pill placement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayoutQuery {
    pub mode: ShelfViewMode,
    pub scroll_offset: usize,
    pub item_count: usize,
    pub single_toggleable: bool,
    pub has_pending: bool,
    pub dpi: u32,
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

    pub fn card_size(mode: ShelfViewMode, dpi: u32) -> SizeI {
        let scale = Self::dpi_scale(dpi);
        let (w, h) = match mode {
            ShelfViewMode::CompactSquare => (COMPACT_SIZE, COMPACT_SIZE),
            ShelfViewMode::ExpandedList => (EXPANDED_WIDTH, EXPANDED_HEIGHT),
            ShelfViewMode::DockedTab(_) => (DOCK_TAB_WIDTH, DOCK_TAB_HEIGHT),
        };
        SizeI {
            width: (w * scale).round() as i32,
            height: (h * scale).round() as i32,
        }
    }

    /// DPI-scaled transparent shadow padding surrounding the visual card.
    /// Docked tabs keep `0` padding on their screen-edge side so they sit flush.
    pub fn shadow_insets(mode: ShelfViewMode, dpi: u32) -> ShadowInsets {
        let scale = Self::dpi_scale(dpi);
        match mode {
            ShelfViewMode::CompactSquare | ShelfViewMode::ExpandedList => ShadowInsets {
                left: (SHADOW_PAD_LEFT_LOGICAL * scale).round() as i32,
                top: (SHADOW_PAD_TOP_LOGICAL * scale).round() as i32,
                right: (SHADOW_PAD_RIGHT_LOGICAL * scale).round() as i32,
                bottom: (SHADOW_PAD_BOTTOM_LOGICAL * scale).round() as i32,
            },
            ShelfViewMode::DockedTab(DockEdge::Left) => ShadowInsets {
                left: 0,
                top: (DOCK_SHADOW_PAD_TOP_LOGICAL * scale).round() as i32,
                right: (DOCK_SHADOW_PAD_EXPOSED_LOGICAL * scale).round() as i32,
                bottom: (DOCK_SHADOW_PAD_BOTTOM_LOGICAL * scale).round() as i32,
            },
            ShelfViewMode::DockedTab(DockEdge::Right) => ShadowInsets {
                left: (DOCK_SHADOW_PAD_EXPOSED_LOGICAL * scale).round() as i32,
                top: (DOCK_SHADOW_PAD_TOP_LOGICAL * scale).round() as i32,
                right: 0,
                bottom: (DOCK_SHADOW_PAD_BOTTOM_LOGICAL * scale).round() as i32,
            },
        }
    }

    /// Full layered window bitmap dimensions (`card_size + shadow_insets`).
    pub fn window_size(mode: ShelfViewMode, dpi: u32) -> SizeI {
        let card = Self::card_size(mode, dpi);
        let pad = Self::shadow_insets(mode, dpi);
        SizeI {
            width: card.width + pad.left + pad.right,
            height: card.height + pad.top + pad.bottom,
        }
    }

    /// Translates visual card top-left origin into outer layered window origin.
    pub fn window_origin(mode: ShelfViewMode, card_pos: PointI, dpi: u32) -> PointI {
        let pad = Self::shadow_insets(mode, dpi);
        PointI {
            x: card_pos.x - pad.left,
            y: card_pos.y - pad.top,
        }
    }

    /// Translates outer layered window origin back into visual card top-left origin.
    pub fn card_origin_from_window(mode: ShelfViewMode, win_pos: PointI, dpi: u32) -> PointI {
        let pad = Self::shadow_insets(mode, dpi);
        PointI {
            x: win_pos.x + pad.left,
            y: win_pos.y + pad.top,
        }
    }

    pub fn corner_radius(mode: ShelfViewMode, dpi: u32) -> f32 {
        let scale = Self::dpi_scale(dpi);
        match mode {
            ShelfViewMode::CompactSquare => COMPACT_CORNER_RADIUS * scale,
            ShelfViewMode::ExpandedList => EXPANDED_CORNER_RADIUS * scale,
            ShelfViewMode::DockedTab(_) => DOCK_TAB_CORNER_RADIUS * scale,
        }
    }

    pub fn header_rect(mode: ShelfViewMode, dpi: u32) -> RectF {
        let (w, h) = match mode {
            ShelfViewMode::CompactSquare => (COMPACT_SIZE, COMPACT_HEADER_HEIGHT),
            ShelfViewMode::ExpandedList => (EXPANDED_WIDTH, EXPANDED_HEADER_HEIGHT),
            ShelfViewMode::DockedTab(_) => (0.0, 0.0),
        };
        RectF::new(0.0, 0.0, w, h).scale(Self::dpi_scale(dpi))
    }

    pub fn hide_btn_rect(mode: ShelfViewMode, dpi: u32) -> RectF {
        let y = match mode {
            ShelfViewMode::CompactSquare => 12.0,
            ShelfViewMode::ExpandedList => 10.0,
            ShelfViewMode::DockedTab(_) => return RectF::new(0.0, 0.0, 0.0, 0.0),
        };
        RectF::new(12.0, y, CHROME_BTN_SIZE, CHROME_BTN_SIZE).scale(Self::dpi_scale(dpi))
    }

    pub fn keep_open_btn_rect(mode: ShelfViewMode, dpi: u32) -> RectF {
        let (x, y) = match mode {
            ShelfViewMode::CompactSquare => (184.0, 12.0),
            ShelfViewMode::ExpandedList => (264.0, 10.0),
            ShelfViewMode::DockedTab(_) => return RectF::new(0.0, 0.0, 0.0, 0.0),
        };
        RectF::new(x, y, CHROME_BTN_SIZE, CHROME_BTN_SIZE).scale(Self::dpi_scale(dpi))
    }

    pub fn toggle_expand_btn_rect(
        mode: ShelfViewMode,
        item_count: usize,
        dpi: u32,
    ) -> Option<RectF> {
        let scale = Self::dpi_scale(dpi);
        match mode {
            ShelfViewMode::CompactSquare if item_count >= 1 => {
                Some(RectF::new(152.0, 12.0, CHROME_BTN_SIZE, CHROME_BTN_SIZE).scale(scale))
            }
            ShelfViewMode::ExpandedList => {
                Some(RectF::new(232.0, 10.0, CHROME_BTN_SIZE, CHROME_BTN_SIZE).scale(scale))
            }
            ShelfViewMode::CompactSquare | ShelfViewMode::DockedTab(_) => None,
        }
    }

    pub fn list_body_rect(mode: ShelfViewMode, dpi: u32) -> RectF {
        let rect = match mode {
            ShelfViewMode::CompactSquare => RectF::new(
                0.0,
                COMPACT_HEADER_HEIGHT,
                COMPACT_SIZE,
                COMPACT_SIZE - COMPACT_HEADER_HEIGHT - COMPACT_FOOTER_HEIGHT,
            ),
            ShelfViewMode::ExpandedList => RectF::new(
                0.0,
                EXPANDED_HEADER_HEIGHT,
                EXPANDED_WIDTH,
                MAX_VISIBLE_ROWS as f32 * ROW_HEIGHT,
            ),
            ShelfViewMode::DockedTab(_) => RectF::new(0.0, 0.0, 0.0, 0.0),
        };
        rect.scale(Self::dpi_scale(dpi))
    }

    /// Returns the active bottom pill controls for the current view mode and shelf contents.
    pub fn footer_buttons(query: LayoutQuery) -> (Option<FooterButton>, Option<FooterButton>) {
        let scale = Self::dpi_scale(query.dpi);
        match query.mode {
            ShelfViewMode::DockedTab(_) => (None, None),
            ShelfViewMode::CompactSquare => {
                if query.has_pending {
                    (
                        Some((
                            HitTarget::CancelPendingBtn,
                            RectF::new(58.0, 180.0, 104.0, 28.0).scale(scale),
                        )),
                        None,
                    )
                } else if query.item_count == 0 {
                    (
                        Some((
                            HitTarget::PasteBtn,
                            RectF::new(58.0, 180.0, 104.0, 28.0).scale(scale),
                        )),
                        None,
                    )
                } else {
                    let left_target = if query.item_count == 1 && query.single_toggleable {
                        HitTarget::RowModeToggle(0)
                    } else {
                        HitTarget::PasteBtn
                    };
                    (
                        Some((
                            left_target,
                            RectF::new(16.0, 180.0, 90.0, 28.0).scale(scale),
                        )),
                        Some((
                            HitTarget::ClearAllBtn,
                            RectF::new(114.0, 180.0, 90.0, 28.0).scale(scale),
                        )),
                    )
                }
            }
            ShelfViewMode::ExpandedList => {
                let left_rect = RectF::new(14.0, 272.0, 132.0, 26.0).scale(scale);
                let right_rect = RectF::new(154.0, 272.0, 132.0, 26.0).scale(scale);
                let left_target = if query.has_pending {
                    HitTarget::CancelPendingBtn
                } else {
                    HitTarget::PasteBtn
                };
                (
                    Some((left_target, left_rect)),
                    Some((HitTarget::ClearAllBtn, right_rect)),
                )
            }
        }
    }

    fn row_y_logical(vis_idx: usize) -> f32 {
        EXPANDED_HEADER_HEIGHT + vis_idx as f32 * ROW_HEIGHT
    }

    pub fn row_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(8.0, Self::row_y_logical(vis_idx) + 2.0, 284.0, 40.0).scale(Self::dpi_scale(dpi))
    }

    pub fn row_icon_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(16.0, Self::row_y_logical(vis_idx) + 10.0, 24.0, 24.0)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn row_mode_toggle_rect(vis_idx: usize, dpi: u32) -> RectF {
        RectF::new(166.0, Self::row_y_logical(vis_idx) + 10.0, 44.0, 24.0)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn row_text_rect_for_row(vis_idx: usize, single_toggleable: bool, dpi: u32) -> RectF {
        let width = if single_toggleable { 114.0 } else { 158.0 };
        RectF::new(48.0, Self::row_y_logical(vis_idx), width, ROW_HEIGHT)
            .scale(Self::dpi_scale(dpi))
    }

    pub fn row_size_rect_for_row(vis_idx: usize, single_toggleable: bool, dpi: u32) -> RectF {
        let (x, width) = if single_toggleable {
            (214.0, 44.0)
        } else {
            (210.0, 48.0)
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
        RectF::new(264.0, Self::row_y_logical(vis_idx) + 11.0, 22.0, 22.0)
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
        let body_y = EXPANDED_HEADER_HEIGHT + 4.0;
        let body_h = (MAX_VISIBLE_ROWS as f32 * ROW_HEIGHT) - 8.0;
        let max_scroll = (item_count - MAX_VISIBLE_ROWS) as f32;
        let clamped_offset = (scroll_offset as f32).min(max_scroll);

        let raw_thumb_h = body_h * (MAX_VISIBLE_ROWS as f32 / item_count as f32);
        let thumb_h = raw_thumb_h.clamp(MIN_SCROLL_THUMB_HEIGHT, body_h);
        let travel = (body_h - thumb_h).max(0.0);
        let thumb_y = body_y + travel * (clamped_offset / max_scroll);
        let thumb_x = EXPANDED_WIDTH - 7.0;

        Some(RectF::new(thumb_x, thumb_y, SCROLL_THUMB_WIDTH, thumb_h).scale(scale))
    }

    pub fn hit_test_window(win_x: f32, win_y: f32, query: LayoutQuery) -> HitTarget {
        let pad = Self::shadow_insets(query.mode, query.dpi);
        Self::hit_test(win_x - pad.left as f32, win_y - pad.top as f32, query)
    }

    pub fn hit_test(x: f32, y: f32, query: LayoutQuery) -> HitTarget {
        let card = Self::card_size(query.mode, query.dpi);
        if x < 0.0 || y < 0.0 || x >= card.width as f32 || y >= card.height as f32 {
            return HitTarget::None;
        }
        if query.mode.is_docked() {
            return HitTarget::DockTab;
        }

        if Self::hide_btn_rect(query.mode, query.dpi).contains(x, y) {
            return HitTarget::HideBtn;
        }
        if Self::keep_open_btn_rect(query.mode, query.dpi).contains(x, y) {
            return HitTarget::KeepOpenBtn;
        }
        if let Some(toggle_rect) =
            Self::toggle_expand_btn_rect(query.mode, query.item_count, query.dpi)
        {
            if toggle_rect.contains(x, y) {
                return HitTarget::ToggleExpandBtn;
            }
        }

        let (btn_a, btn_b) = Self::footer_buttons(query);
        if let Some((target, rect)) = btn_a {
            if rect.contains(x, y) {
                return target;
            }
        }
        if let Some((target, rect)) = btn_b {
            if rect.contains(x, y) {
                return target;
            }
        }

        if Self::header_rect(query.mode, query.dpi).contains(x, y) {
            return HitTarget::HeaderMove;
        }

        if Self::list_body_rect(query.mode, query.dpi).contains(x, y) {
            if query.mode == ShelfViewMode::ExpandedList {
                let visible = Self::visible_row_range(query.scroll_offset, query.item_count);
                for (vis_idx, abs_idx) in visible.enumerate() {
                    if Self::row_remove_btn_rect(vis_idx, query.dpi).contains(x, y) {
                        return HitTarget::RowRemove(abs_idx);
                    }
                    if query.single_toggleable
                        && query.item_count == 1
                        && abs_idx == 0
                        && Self::row_mode_toggle_rect(vis_idx, query.dpi).contains(x, y)
                    {
                        return HitTarget::RowModeToggle(0);
                    }
                    if Self::row_rect(vis_idx, query.dpi).contains(x, y) {
                        return HitTarget::RowSelect(abs_idx);
                    }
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

    /// Computes a centered origin for `card_px` inside `rc_work`.
    pub fn center_in_work_area(card_px: SizeI, rc_work: WorkArea) -> PointI {
        let work_w = (rc_work.right - rc_work.left).max(0);
        let work_h = (rc_work.bottom - rc_work.top).max(0);
        let desired = PointI {
            x: rc_work.left + (work_w - card_px.width) / 2,
            y: rc_work.top + (work_h - card_px.height) / 2,
        };
        Self::clamp_to_work_area(card_px, desired, rc_work)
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

    /// Detects whether a shelf card near the horizontal edges of `rc_work` should snap-dock.
    pub fn detect_dock_edge(
        card_px: SizeI,
        pos: PointI,
        rc_work: WorkArea,
        dpi: u32,
    ) -> Option<DockEdge> {
        let threshold = (DOCK_SNAP_THRESHOLD * Self::dpi_scale(dpi)).round() as i32;
        let dist_left = pos.x - rc_work.left;
        let dist_right = rc_work.right - (pos.x + card_px.width);
        if dist_left <= threshold && dist_left <= dist_right {
            Some(DockEdge::Left)
        } else if dist_right <= threshold {
            Some(DockEdge::Right)
        } else {
            None
        }
    }

    /// Computes docked tab origin flush against `edge` inside `rc_work`, aligned to the card midpoint.
    pub fn docked_tab_position(
        edge: DockEdge,
        tab_px: SizeI,
        card_pos: PointI,
        card_px: SizeI,
        rc_work: WorkArea,
    ) -> PointI {
        let x = match edge {
            DockEdge::Left => rc_work.left,
            DockEdge::Right => rc_work.right - tab_px.width,
        };
        let y = card_pos.y + (card_px.height - tab_px.height) / 2;
        Self::clamp_to_work_area(tab_px, PointI { x, y }, rc_work)
    }

    /// Restores card origin cleanly inside `rc_work` when expanding out of `DockedTab`.
    pub fn undocked_card_position(
        edge: DockEdge,
        card_px: SizeI,
        tab_pos: PointI,
        tab_px: SizeI,
        rc_work: WorkArea,
    ) -> PointI {
        let x = match edge {
            DockEdge::Left => rc_work.left,
            DockEdge::Right => rc_work.right - card_px.width,
        };
        let y = tab_pos.y + (tab_px.height - card_px.height) / 2;
        Self::clamp_to_work_area(card_px, PointI { x, y }, rc_work)
    }
}
