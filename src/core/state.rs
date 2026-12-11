use std::collections::VecDeque;
use std::time::Duration;

/// Duration of the rounded border pulse on item drop or duplicate detection.
pub const BORDER_PULSE_DURATION: Duration = Duration::from_millis(450);

/// Horizontal screen edge used when docking the shelf as a slim tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockEdge {
    Left,
    Right,
}

/// Display mode of the floating shelf window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShelfViewMode {
    #[default]
    CompactSquare,
    ExpandedList,
    DockedTab(DockEdge),
}

impl ShelfViewMode {
    /// Auto-collapses `ExpandedList` to `CompactSquare` whenever the shelf has no staged items,
    /// while preserving `DockedTab` across empty/non-empty transitions.
    pub fn normalize(self, item_count: usize) -> Self {
        match self {
            Self::ExpandedList if item_count == 0 => Self::CompactSquare,
            other => other,
        }
    }

    pub fn dock_edge(self) -> Option<DockEdge> {
        match self {
            Self::DockedTab(edge) => Some(edge),
            _ => None,
        }
    }

    pub fn is_docked(self) -> bool {
        matches!(self, Self::DockedTab(_))
    }
}

/// Visual pulse tone triggered on the shelf outer border.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PulseKind {
    Added,
    Duplicate,
}

/// Commands that mutate shelf visibility, contents, or lifecycle and must be deferred
/// while a nested `SHDoDragDrop` modal loop is on the STA call stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferredCmd {
    ToggleVisibility,
    ShowAtCursor,
    PasteFromClipboard,
    ClearAll,
    ClearTempCache,
    ResetPosition,
    ToggleDock,
    ReloadSettings,
    Exit,
}

/// Tracks outgoing OLE drag modal state, deferred commands, and monotonic clear epochs.
#[derive(Debug, Default)]
pub struct OutgoingDragGuard {
    pub visible: bool,
    pub is_dragging_out: bool,
    pub reconcile_pending: bool,
    pub clear_epoch: u64,
    deferred: VecDeque<DeferredCmd>,
}

impl OutgoingDragGuard {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks an outgoing `SHDoDragDrop` loop as active.
    pub fn begin_outgoing_drag(&mut self) {
        self.is_dragging_out = true;
    }

    /// Ends the outgoing drag loop and drains queued commands in FIFO order.
    pub fn end_outgoing_drag(&mut self) -> Vec<DeferredCmd> {
        self.is_dragging_out = false;
        self.deferred.drain(..).collect()
    }

    /// Returns `None` after queuing `cmd` when an outgoing drag is active, or `Some(cmd)`
    /// for immediate execution when idle.
    pub fn enqueue_or_run(&mut self, cmd: DeferredCmd) -> Option<DeferredCmd> {
        if self.is_dragging_out {
            self.deferred.push_back(cmd);
            None
        } else {
            Some(cmd)
        }
    }

    /// Advances the epoch used to discard stale background metadata or prune results.
    pub fn bump_clear_epoch(&mut self) -> u64 {
        self.clear_epoch = self.clear_epoch.wrapping_add(1);
        self.clear_epoch
    }

    pub fn pending_deferred_len(&self) -> usize {
        self.deferred.len()
    }
}

/// Formats the dynamic system-tray tooltip including staged count (when hidden) and shake status.
pub fn format_tray_tooltip(
    summon_label: &str,
    paste_label: &str,
    staged_count: usize,
    visible: bool,
    shake_enabled: bool,
) -> String {
    let mut chips: Vec<String> = Vec::new();
    if !visible && staged_count > 0 {
        if staged_count == 1 {
            chips.push("1 item staged".to_string());
        } else {
            chips.push(format!("{staged_count} items staged"));
        }
    }
    if !shake_enabled {
        chips.push("Shake: Off".to_string());
    }

    if chips.is_empty() {
        format!("Floater — {summon_label} (Paste: {paste_label})")
    } else {
        format!(
            "Floater — {} · {summon_label} (Paste: {paste_label})",
            chips.join(" · ")
        )
    }
}
