use std::collections::VecDeque;

/// Commands that mutate shelf visibility, contents, or lifecycle and must be deferred
/// while a nested `SHDoDragDrop` modal loop is on the STA call stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeferredCmd {
    ToggleVisibility,
    ShowAtCursor,
    PasteFromClipboard,
    ClearAll,
    ClearTempCache,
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
