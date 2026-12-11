use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::core::layout::MAX_VISIBLE_ROWS;

/// Maximum number of items that may be staged in a single shelf session.
pub const MAX_STAGED_ITEMS: usize = 5000;

/// Duration a row remains highlighted after a duplicate drop.
pub const DUPLICATE_HIGHLIGHT_DURATION: Duration = Duration::from_millis(500);

/// Maximum UTF-16 code unit count for an ordinary non-prefixed Windows path (`MAX_PATH - 1`).
pub const MAX_SHORT_PATH_UTF16_LEN: usize = 259;

/// Preferred drag-out payload mode for a single staged text or URL item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextDragMode {
    Text,
    File,
}

/// Discriminates local path references, materialized temp files, virtual snippets, and pending jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShelfItemKind {
    LocalPath,
    TempFile,
    VirtualText { text: String, mode: TextDragMode },
    VirtualUrl { url: String, mode: TextDragMode },
    PendingImage { job_id: u64 },
}

/// 128-bit NTFS object identifier paired with its volume serial number (`Keep-Open` path healing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtfsFileId {
    pub volume_serial_number: u64,
    pub file_id_128: [u8; 16],
}

/// Single file, folder, virtual snippet, or pending image staged on the shelf.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfItem {
    pub display_name: String,
    pub raw_path: PathBuf,
    pub normalized_key: String,
    pub is_dir: bool,
    pub size_bytes: Option<u64>,
    pub icon_key: (String, bool),
    pub highlight_until: Option<Instant>,
    pub kind: ShelfItemKind,
    pub file_id: Option<NtfsFileId>,
}

/// Outcome of attempting to stage a single item into [`ShelfModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropResult {
    Added(usize),
    Duplicate(usize),
    LimitReached,
}

/// Pure-Rust in-memory collection of staged shelf items, selection state, and scroll position.
#[derive(Debug, Default, Clone)]
pub struct ShelfModel {
    items: Vec<ShelfItem>,
    selected: BTreeSet<usize>,
    selection_anchor: Option<usize>,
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

    /// Returns the number of currently selected items (`0` means drag-all mode).
    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    /// Returns true if the item at `index` is currently selected.
    pub fn is_selected(&self, index: usize) -> bool {
        self.selected.contains(&index)
    }

    /// Returns sorted selected indices (`0` items selected yields an empty `Vec`).
    pub fn selected_indices(&self) -> Vec<usize> {
        self.selected.iter().copied().collect()
    }

    /// Returns the indices targeted by an outbound drag: the active selection if non-empty,
    /// or all staged items when nothing is selected.
    pub fn active_drag_indices(&self) -> Vec<usize> {
        if self.selected.is_empty() {
            (0..self.items.len()).collect()
        } else {
            self.selected_indices()
        }
    }

    /// Clears all item selections without removing staged items.
    pub fn clear_selection(&mut self) -> bool {
        if self.selected.is_empty() && self.selection_anchor.is_none() {
            return false;
        }
        self.selected.clear();
        self.selection_anchor = None;
        true
    }

    /// Replaces any existing selection with only `index`.
    pub fn select_single(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return false;
        }
        let changed = !(self.selected.len() == 1
            && self.selected.contains(&index)
            && self.selection_anchor == Some(index));
        self.selected.clear();
        self.selected.insert(index);
        self.selection_anchor = Some(index);
        changed
    }

    /// Applies Explorer-style click selection (`Ctrl` toggle, `Shift` range, plain toggle/select).
    pub fn apply_row_click(&mut self, index: usize, ctrl: bool, shift: bool) -> bool {
        if index >= self.items.len() {
            return false;
        }

        if shift {
            let anchor = self.selection_anchor.unwrap_or(0).min(self.items.len() - 1);
            let (lo, hi) = if anchor <= index {
                (anchor, index)
            } else {
                (index, anchor)
            };
            let prev_selected = self.selected.clone();
            let prev_anchor = self.selection_anchor;
            if !ctrl {
                self.selected.clear();
            }
            for i in lo..=hi {
                self.selected.insert(i);
            }
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(anchor);
            }
            return self.selected != prev_selected || self.selection_anchor != prev_anchor;
        }

        if ctrl {
            if !self.selected.remove(&index) {
                self.selected.insert(index);
            }
            self.selection_anchor = if self.selected.is_empty() {
                None
            } else {
                Some(index)
            };
            return true;
        }

        if self.selected.len() == 1 && self.selected.contains(&index) {
            return self.clear_selection();
        }

        self.select_single(index)
    }

    fn retain_with_selection(&mut self, mut keep: impl FnMut(usize, &ShelfItem) -> bool) -> usize {
        let old_len = self.items.len();
        let mut new_indices = vec![None; old_len];
        let mut next_idx = 0usize;
        for (old_idx, item) in self.items.iter().enumerate() {
            if keep(old_idx, item) {
                new_indices[old_idx] = Some(next_idx);
                next_idx += 1;
            }
        }
        if next_idx == old_len {
            return 0;
        }

        let mut idx = 0usize;
        self.items.retain(|_| {
            let kept = new_indices[idx].is_some();
            idx += 1;
            kept
        });
        self.selected = self
            .selected
            .iter()
            .filter_map(|&old| new_indices[old])
            .collect();
        self.selection_anchor = self.selection_anchor.and_then(|old| new_indices[old]);
        self.clamp_scroll();
        old_len - self.items.len()
    }

    /// Removes the item at `index`, remapping selection indices and clamping scroll offset.
    pub fn remove_at(&mut self, index: usize) -> Option<ShelfItem> {
        if index >= self.items.len() {
            return None;
        }
        let removed = self.items.remove(index);
        self.selected = self
            .selected
            .iter()
            .filter_map(|&i| match i.cmp(&index) {
                std::cmp::Ordering::Less => Some(i),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(i - 1),
            })
            .collect();
        self.selection_anchor = self.selection_anchor.and_then(|a| match a.cmp(&index) {
            std::cmp::Ordering::Less => Some(a),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(a - 1),
        });
        self.clamp_scroll();
        Some(removed)
    }

    /// Removes all items at `indices`, clears active selection, and clamps scroll offset.
    pub fn remove_indices(&mut self, indices: &[usize]) -> usize {
        if indices.is_empty() {
            return 0;
        }
        let to_remove: BTreeSet<usize> = indices.iter().copied().collect();
        let removed = self.retain_with_selection(|idx, _| !to_remove.contains(&idx));
        self.clear_selection();
        removed
    }

    /// Removes all staged items, clears selection, and resets scroll offset to zero.
    pub fn clear(&mut self) {
        self.items.clear();
        self.selected.clear();
        self.selection_anchor = None;
        self.scroll_offset = 0;
    }

    /// Retains all virtual/pending items and only path-backed items (`LocalPath` / `TempFile`)
    /// for which `exists_fn` returns true, returning the number pruned.
    pub fn prune_missing(&mut self, exists_fn: impl Fn(&Path) -> bool) -> usize {
        self.retain_with_selection(|_, item| match item.kind {
            ShelfItemKind::LocalPath | ShelfItemKind::TempFile => exists_fn(&item.raw_path),
            ShelfItemKind::VirtualText { .. }
            | ShelfItemKind::VirtualUrl { .. }
            | ShelfItemKind::PendingImage { .. } => true,
        })
    }

    /// Returns true if any staged item is still waiting on background PNG encoding.
    pub fn has_pending_items(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item.kind, ShelfItemKind::PendingImage { .. }))
    }

    /// Returns true if any item in the active drag batch (selected items, or all items when
    /// none are selected) is still waiting on background PNG encoding.
    pub fn active_has_pending_items(&self) -> bool {
        if self.selected.is_empty() {
            return self.has_pending_items();
        }
        self.selected
            .iter()
            .any(|&idx| matches!(self.items[idx].kind, ShelfItemKind::PendingImage { .. }))
    }

    /// Removes all `PendingImage` items (e.g. when cancelled) and returns the count removed.
    pub fn remove_pending_images(&mut self) -> usize {
        self.retain_with_selection(|_, item| {
            !matches!(item.kind, ShelfItemKind::PendingImage { .. })
        })
    }

    fn is_item_copy_only(item: &ShelfItem) -> bool {
        !matches!(
            item.kind,
            ShelfItemKind::LocalPath | ShelfItemKind::PendingImage { .. }
        )
    }

    /// Returns true when dragging all items will lock `SHDoDragDrop` to `DROPEFFECT_COPY`.
    pub fn is_copy_only_batch(&self) -> bool {
        !self.items.is_empty() && self.items.iter().any(Self::is_item_copy_only)
    }

    /// Returns true when the active drag batch (selected items, or all items when none are
    /// selected) will lock `SHDoDragDrop` to `DROPEFFECT_COPY`.
    pub fn active_is_copy_only(&self) -> bool {
        if self.selected.is_empty() {
            return self.is_copy_only_batch();
        }
        self.selected
            .iter()
            .any(|&idx| Self::is_item_copy_only(&self.items[idx]))
    }

    /// Returns true when the shelf contains exactly one toggleable text or URL item.
    pub fn is_single_toggleable(&self) -> bool {
        self.items.len() == 1
            && matches!(
                self.items[0].kind,
                ShelfItemKind::VirtualText { .. } | ShelfItemKind::VirtualUrl { .. }
            )
    }

    /// Toggles `TextDragMode` between `Text` and `File` for a virtual text/URL item at `index`.
    pub fn toggle_row_mode(&mut self, index: usize) -> bool {
        let Some(item) = self.items.get_mut(index) else {
            return false;
        };
        match &mut item.kind {
            ShelfItemKind::VirtualText { mode, .. } | ShelfItemKind::VirtualUrl { mode, .. } => {
                *mode = match *mode {
                    TextDragMode::Text => TextDragMode::File,
                    TextDragMode::File => TextDragMode::Text,
                };
                true
            }
            ShelfItemKind::LocalPath
            | ShelfItemKind::TempFile
            | ShelfItemKind::PendingImage { .. } => false,
        }
    }

    /// Removes all `TempFile` and `PendingImage` items while preserving `LocalPath` and virtual items.
    pub fn remove_temp_items(&mut self) -> usize {
        self.retain_with_selection(|_, item| {
            !matches!(
                item.kind,
                ShelfItemKind::TempFile | ShelfItemKind::PendingImage { .. }
            )
        })
    }

    /// Returns paths of all active `TempFile` items currently pinned by the shelf.
    pub fn active_temp_paths(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter_map(|item| match item.kind {
                ShelfItemKind::TempFile => Some(item.raw_path.clone()),
                _ => None,
            })
            .collect()
    }

    /// Resolves a completed `PendingImage` job into a staged `TempFile` (or collapses duplicates).
    pub fn resolve_pending_image(
        &mut self,
        job_id: u64,
        path: PathBuf,
        size_bytes: u64,
        normalized_key: String,
    ) -> bool {
        let Some(idx) = self.items.iter().position(
            |item| matches!(item.kind, ShelfItemKind::PendingImage { job_id: id } if id == job_id),
        ) else {
            return false;
        };

        let lookup = normalized_key.to_lowercase();
        let duplicate_exists = self
            .items
            .iter()
            .enumerate()
            .any(|(i, existing)| i != idx && existing.normalized_key == lookup);
        if duplicate_exists {
            self.remove_at(idx);
            return true;
        }

        let display_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let item = &mut self.items[idx];
        item.kind = ShelfItemKind::TempFile;
        if let Some(name) = display_name {
            item.display_name = name;
        }
        item.raw_path = path;
        item.normalized_key = lookup;
        item.is_dir = false;
        item.size_bytes = Some(size_bytes);
        item.icon_key = ("png".to_string(), false);
        true
    }

    /// Removes a failed `PendingImage` job row from the shelf, returning true if one was present.
    pub fn fail_pending_image(&mut self, job_id: u64) -> bool {
        let Some(idx) = self.items.iter().position(
            |item| matches!(item.kind, ShelfItemKind::PendingImage { job_id: id } if id == job_id),
        ) else {
            return false;
        };
        self.remove_at(idx).is_some()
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

    /// Updates a staged local path in place when NTFS `FileIdInfo` resolves a same-volume move.
    /// Collapses via `remove_at` if the healed destination path is already staged elsewhere.
    pub fn heal_item_path(
        &mut self,
        old_normalized_key: &str,
        new_raw_path: PathBuf,
        new_display_name: String,
        new_normalized_key: String,
        new_ext: String,
    ) -> bool {
        let old_lookup = old_normalized_key.to_lowercase();
        let new_lookup = new_normalized_key.to_lowercase();
        let Some(idx) = self
            .items
            .iter()
            .position(|item| item.normalized_key == old_lookup)
        else {
            return false;
        };

        let duplicate_elsewhere = self
            .items
            .iter()
            .enumerate()
            .any(|(i, existing)| i != idx && existing.normalized_key == new_lookup);
        if duplicate_elsewhere {
            self.remove_at(idx);
            return true;
        }

        let item = &mut self.items[idx];
        item.raw_path = new_raw_path;
        item.display_name = new_display_name;
        item.normalized_key = new_lookup;
        item.icon_key.0 = new_ext;
        true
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

/// Computes deterministic 64-bit FNV-1a content hash for non-file deduplication and naming.
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Builds canonical deduplication key for clipboard/dragged plain text.
pub fn normalized_text_key(text: &str) -> String {
    format!("text:{:016x}", fnv1a_64(text.as_bytes()))
}

/// Builds canonical deduplication key for clipboard/dragged URLs.
pub fn normalized_url_key(url: &str) -> String {
    format!("url:{:016x}", fnv1a_64(url.as_bytes()))
}

/// Builds canonical deduplication key for decoded/temp images from a 64-bit content hash.
pub fn normalized_image_key(hash: u64) -> String {
    format!("img:{hash:016x}")
}

/// Returns the deterministic `TempDrop` filename (`snippet-<hash>.txt` or `link-<hash>.url`)
/// for a virtual text or URL item.
pub fn temp_filename_for_item(kind: &ShelfItemKind) -> Option<String> {
    match kind {
        ShelfItemKind::VirtualText { text, .. } => {
            Some(format!("snippet-{:016x}.txt", fnv1a_64(text.as_bytes())))
        }
        ShelfItemKind::VirtualUrl { url, .. } => {
            Some(format!("link-{:016x}.url", fnv1a_64(url.as_bytes())))
        }
        _ => None,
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

/// Formats a compact single-line summary for `CompactSquare` stacked items.
pub fn format_batch_summary(items: &[ShelfItem]) -> String {
    if items.is_empty() {
        return String::new();
    }
    if items.len() == 1 {
        return items[0].display_name.clone();
    }

    let mut total_bytes = 0u64;
    let mut has_file_size = false;
    for item in items {
        if !item.is_dir {
            if let Some(bytes) = item.size_bytes {
                total_bytes = total_bytes.saturating_add(bytes);
                has_file_size = true;
            }
        }
    }

    if has_file_size {
        format!(
            "{} items · {}",
            items.len(),
            format_size_bytes(false, Some(total_bytes))
        )
    } else {
        format!("{} items", items.len())
    }
}
