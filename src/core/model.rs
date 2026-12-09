use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::core::layout::MAX_VISIBLE_ROWS;

/// Maximum number of items that may be staged in a single shelf session.
pub const MAX_STAGED_ITEMS: usize = 5000;

/// Duration a row remains highlighted after a duplicate drop.
pub const DUPLICATE_HIGHLIGHT_DURATION: Duration = Duration::from_millis(500);

/// Maximum UTF-16 code unit count for an ordinary non-prefixed Windows path (`MAX_PATH - 1`).
pub const MAX_SHORT_PATH_UTF16_LEN: usize = 259;

/// Single file or directory staged on the shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    pub display_name: String,
    pub raw_path: PathBuf,
    pub normalized_key: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub icon_key: (String, bool),
    pub highlight_until: Option<Instant>,
}

/// Outcome of attempting to stage a single item into [`ShelfModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropResult {
    Added(usize),
    Duplicate(usize),
    LimitReached,
}

/// Pure-Rust in-memory collection of staged shelf items and scroll position.
#[derive(Debug, Default, Clone)]
pub struct ShelfModel {
    items: Vec<ShelfItem>,
    scroll_offset: usize,
}

impl ShelfModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[ShelfItem] {
        &self.items
    }

    pub fn items_mut(&mut self) -> &mut [ShelfItem] {
        &mut self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn scroll_offset(&self) -> usize {
        self.scroll_offset
    }

    pub fn set_scroll_offset(&mut self, offset: usize) {
        self.scroll_offset = offset;
        self.clamp_scroll();
    }

    /// Inserts a new item or refreshes the highlight expiry of an existing duplicate.
    pub fn add_item(&mut self, mut item: ShelfItem, now: Instant) -> DropResult {
        item.normalized_key = item.normalized_key.to_lowercase();

        if let Some(index) = self
            .items
            .iter()
            .position(|existing| existing.normalized_key == item.normalized_key)
        {
            self.items[index].highlight_until = Some(now + DUPLICATE_HIGHLIGHT_DURATION);
            return DropResult::Duplicate(index);
        }

        if self.items.len() >= MAX_STAGED_ITEMS {
            return DropResult::LimitReached;
        }

        let index = self.items.len();
        self.items.push(item);
        DropResult::Added(index)
    }

    /// Removes the item at `index`, clamping scroll offset if needed.
    pub fn remove_at(&mut self, index: usize) -> Option<ShelfItem> {
        if index >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(index);
        self.clamp_scroll();
        Some(removed)
    }

    /// Removes all staged items and resets scroll offset to zero.
    pub fn clear(&mut self) {
        self.items.clear();
        self.scroll_offset = 0;
    }

    /// Retains only items for which `exists_fn` returns true, returning the number pruned.
    pub fn prune_missing(&mut self, exists_fn: impl Fn(&Path) -> bool) -> usize {
        let before = self.items.len();
        self.items.retain(|item| exists_fn(&item.raw_path));
        self.clamp_scroll();
        before - self.items.len()
    }

    /// Clamps `scroll_offset` to the valid range for the current item count.
    pub fn clamp_scroll(&mut self) {
        let max_offset = self.items.len().saturating_sub(MAX_VISIBLE_ROWS);
        if self.scroll_offset > max_offset {
            self.scroll_offset = max_offset;
        }
    }

    /// Adjusts `scroll_offset` by signed row delta and clamps to bounds.
    pub fn scroll_by(&mut self, delta_rows: isize) {
        let next = if delta_rows.is_negative() {
            self.scroll_offset.saturating_sub(delta_rows.unsigned_abs())
        } else {
            self.scroll_offset.saturating_add(delta_rows as usize)
        };
        self.scroll_offset = next;
        self.clamp_scroll();
    }

    /// Clears highlight timestamps that have reached `now`, returning true if any changed.
    pub fn clear_expired_highlights(&mut self, now: Instant) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            if let Some(until) = item.highlight_until {
                if now >= until {
                    item.highlight_until = None;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Updates metadata for an item matching `normalized_key` (case-insensitive).
    pub fn update_metadata(
        &mut self,
        normalized_key: &str,
        is_dir: bool,
        size_bytes: Option<u64>,
    ) -> bool {
        let lookup = normalized_key.to_lowercase();
        let Some(item) = self
            .items
            .iter_mut()
            .find(|existing| existing.normalized_key == lookup)
        else {
            return false;
        };

        let changed = item.is_dir != is_dir || item.size_bytes != size_bytes;
        item.is_dir = is_dir;
        item.size_bytes = size_bytes;
        item.icon_key.1 = is_dir;
        changed
    }
}

/// Strips the Win32 `\\?\` extended-length prefix when the resulting path fits within
/// 259 UTF-16 code units, preserving compatibility with older `MAX_PATH` drop targets.
pub fn strip_extended_prefix_if_short(path: &str) -> &str {
    let Some(stripped) = path.strip_prefix(r"\\?\") else {
        return path;
    };

    if stripped.starts_with(r"UNC\") {
        return path;
    }

    if stripped.encode_utf16().count() <= MAX_SHORT_PATH_UTF16_LEN {
        stripped
    } else {
        path
    }
}

/// Formats item size for row display using binary `1024`-based units.
pub fn format_size_bytes(is_dir: bool, size_bytes: Option<u64>) -> String {
    if is_dir {
        return "Folder".to_string();
    }

    let Some(bytes) = size_bytes else {
        return "—".to_string();
    };

    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else if (bytes as f64) < GB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else {
        format!("{:.1} GB", bytes as f64 / GB)
    }
}
