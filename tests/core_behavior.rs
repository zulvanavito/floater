use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use floater::core::layout::{
    HitTarget, LayoutEngine, LayoutQuery, PointI, ShadowInsets, SizeI, WorkArea,
    COMPACT_CORNER_RADIUS, COMPACT_SIZE, DOCK_SHADOW_PAD_BOTTOM_LOGICAL,
    DOCK_SHADOW_PAD_EXPOSED_LOGICAL, DOCK_SHADOW_PAD_TOP_LOGICAL, DOCK_TAB_HEIGHT, DOCK_TAB_WIDTH,
    EXPANDED_CORNER_RADIUS, EXPANDED_HEIGHT, EXPANDED_WIDTH, MAX_VISIBLE_ROWS,
    SHADOW_PAD_BOTTOM_LOGICAL, SHADOW_PAD_LEFT_LOGICAL, SHADOW_PAD_RIGHT_LOGICAL,
    SHADOW_PAD_TOP_LOGICAL,
};
use floater::core::model::{
    fnv1a_64, format_batch_summary, format_size_bytes, normalized_image_key, normalized_text_key,
    normalized_url_key, strip_extended_prefix_if_short, temp_filename_for_item, DropResult,
    ShelfItem, ShelfItemKind, ShelfModel, TextDragMode, DUPLICATE_HIGHLIGHT_DURATION,
    MAX_STAGED_ITEMS,
};
use floater::core::settings::{
    default_paste_hotkey, normalize_excluded_apps, HotkeyConfig, HotkeyModifier, SaveOutcome,
    SettingsError, SettingsV1, WindowPosition, SETTINGS_SCHEMA_VERSION,
};
use floater::core::state::{
    format_tray_tooltip, DeferredCmd, DockEdge, OutgoingDragGuard, ShelfViewMode,
};

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock after UNIX_EPOCH")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "floater_core_test_{prefix}_{}_{}",
            std::process::id(),
            unique
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn make_item(path: &str, is_dir: bool, size_bytes: Option<u64>) -> ShelfItem {
    let raw_path = PathBuf::from(path);
    let display_name = raw_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string();
    let ext = raw_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    ShelfItem {
        display_name,
        raw_path,
        normalized_key: path.to_lowercase(),
        is_dir,
        size_bytes,
        icon_key: (ext, is_dir),
        highlight_until: None,
        kind: ShelfItemKind::LocalPath,
        file_id: None,
    }
}

fn make_virtual_text_item(text: &str) -> ShelfItem {
    ShelfItem {
        display_name: text.to_string(),
        raw_path: PathBuf::new(),
        normalized_key: normalized_text_key(text),
        is_dir: false,
        size_bytes: Some(text.len() as u64),
        icon_key: ("__text".to_string(), false),
        highlight_until: None,
        kind: ShelfItemKind::VirtualText {
            text: text.to_string(),
            mode: TextDragMode::Text,
        },
        file_id: None,
    }
}

fn make_virtual_url_item(url: &str) -> ShelfItem {
    ShelfItem {
        display_name: url.to_string(),
        raw_path: PathBuf::new(),
        normalized_key: normalized_url_key(url),
        is_dir: false,
        size_bytes: Some(url.len() as u64),
        icon_key: ("__url".to_string(), false),
        highlight_until: None,
        kind: ShelfItemKind::VirtualUrl {
            url: url.to_string(),
            mode: TextDragMode::Text,
        },
        file_id: None,
    }
}

fn make_pending_image_item(job_id: u64) -> ShelfItem {
    ShelfItem {
        display_name: "Clipboard Image".to_string(),
        raw_path: PathBuf::new(),
        normalized_key: format!("pending:{job_id}"),
        is_dir: false,
        size_bytes: None,
        icon_key: ("__pending".to_string(), false),
        highlight_until: None,
        kind: ShelfItemKind::PendingImage { job_id },
        file_id: None,
    }
}

#[test]
fn shelf_model_deduplicates_case_insensitively_and_refreshes_highlight() {
    let mut model = ShelfModel::new();
    let t0 = Instant::now();

    let first = model.add_item(make_item(r"C:\Work\Report.PDF", false, Some(2048)), t0);
    assert_eq!(first, DropResult::Added(0));
    assert_eq!(model.len(), 1);
    assert_eq!(model.items()[0].highlight_until, None);

    let t1 = t0 + Duration::from_millis(120);
    let dup = model.add_item(make_item(r"c:\work\report.pdf", false, Some(2048)), t1);
    assert_eq!(dup, DropResult::Duplicate(0));
    assert_eq!(model.len(), 1);
    assert_eq!(
        model.items()[0].highlight_until,
        Some(t1 + DUPLICATE_HIGHLIGHT_DURATION)
    );

    assert!(!model.clear_expired_highlights(t1 + Duration::from_millis(499)));
    assert!(model.clear_expired_highlights(t1 + DUPLICATE_HIGHLIGHT_DURATION));
    assert_eq!(model.items()[0].highlight_until, None);
}

#[test]
fn shelf_model_enforces_max_staged_items_cap_and_allows_partial_drop() {
    let mut model = ShelfModel::new();
    let now = Instant::now();

    for i in 0..(MAX_STAGED_ITEMS - 1) {
        let path = format!(r"C:\Batch\file_{i}.txt");
        assert_eq!(
            model.add_item(make_item(&path, false, Some(64)), now),
            DropResult::Added(i)
        );
    }

    // Batch of 3 items: 1st fits at index 4999, 2nd & 3rd hit LimitReached,
    // while duplicates of existing items still succeed as Duplicate.
    let batch = [
        r"C:\Batch\last_slot.txt",
        r"C:\Batch\overflow_1.txt",
        r"C:\Batch\overflow_2.txt",
    ];
    let mut added = 0;
    let mut stopped_at_limit = false;
    for candidate in batch {
        match model.add_item(make_item(candidate, false, Some(10)), now) {
            DropResult::Added(_) => added += 1,
            DropResult::LimitReached => {
                stopped_at_limit = true;
                break;
            }
            DropResult::Duplicate(_) => {}
        }
    }

    assert_eq!(added, 1);
    assert!(stopped_at_limit);
    assert_eq!(model.len(), MAX_STAGED_ITEMS);
    assert_eq!(
        model.add_item(make_item(r"C:\Batch\file_0.txt", false, Some(64)), now),
        DropResult::Duplicate(0)
    );
}

#[test]
fn shelf_model_remove_clear_prune_scroll_and_metadata_update() {
    let mut model = ShelfModel::new();
    let now = Instant::now();

    for i in 0..8 {
        let path = format!(r"D:\Data\item_{i}.bin");
        model.add_item(make_item(&path, false, Some((i as u64 + 1) * 100)), now);
    }

    model.scroll_by(10);
    assert_eq!(model.scroll_offset(), 8 - MAX_VISIBLE_ROWS);

    // Update metadata case-insensitively.
    assert!(model.update_metadata(r"d:\data\ITEM_1.bin", true, None));
    assert!(model.items()[1].is_dir);
    assert_eq!(model.items()[1].size_bytes, None);
    assert!(model.items()[1].icon_key.1);

    // Removing items clamps scroll_offset automatically.
    assert!(model.remove_at(0).is_some());
    assert_eq!(model.len(), 7);
    assert_eq!(model.scroll_offset(), 7 - MAX_VISIBLE_ROWS);

    // Out-of-bounds remove returns None and unmatched metadata update returns false.
    assert_eq!(model.remove_at(99), None);
    assert!(!model.update_metadata(r"Z:\missing.txt", false, Some(10)));

    // Negative scroll_by and explicit set_scroll_offset clamp cleanly.
    model.set_scroll_offset(100);
    assert_eq!(model.scroll_offset(), 7 - MAX_VISIBLE_ROWS);
    model.scroll_by(-5);
    assert_eq!(model.scroll_offset(), 0);

    // Prune missing paths via predicate.
    let pruned = model.prune_missing(|p: &Path| {
        !p.to_string_lossy().ends_with("item_6.bin") && !p.to_string_lossy().ends_with("item_7.bin")
    });
    assert_eq!(pruned, 2);
    assert_eq!(model.len(), 5);
    assert_eq!(model.scroll_offset(), 0);

    model.clear();
    assert!(model.is_empty());
    assert_eq!(model.scroll_offset(), 0);
}

#[test]
fn format_size_bytes_covers_folder_pending_and_binary_units() {
    assert_eq!(format_size_bytes(true, Some(4096)), "Folder");
    assert_eq!(format_size_bytes(false, None), "—");
    assert_eq!(format_size_bytes(false, Some(0)), "0 B");
    assert_eq!(format_size_bytes(false, Some(1023)), "1023 B");
    assert_eq!(format_size_bytes(false, Some(1024)), "1.0 KB");
    assert_eq!(format_size_bytes(false, Some(1536)), "1.5 KB");
    assert_eq!(format_size_bytes(false, Some(1024 * 1024)), "1.0 MB");
    assert_eq!(
        format_size_bytes(false, Some(5 * 1024 * 1024 * 1024)),
        "5.0 GB"
    );
}

#[test]
fn strip_extended_prefix_respects_259_vs_260_utf16_boundary() {
    let exact_259 = "a".repeat(259);
    let prefixed_259 = format!(r"\\?\{exact_259}");
    assert_eq!(strip_extended_prefix_if_short(&prefixed_259), exact_259);

    let exact_260 = "b".repeat(260);
    let prefixed_260 = format!(r"\\?\{exact_260}");
    assert_eq!(strip_extended_prefix_if_short(&prefixed_260), prefixed_260);

    // Non-ASCII surrogate pair counts as 2 UTF-16 code units.
    let emoji_258_plus_2 = format!("{}{}", "c".repeat(258), "😀");
    let prefixed_surrogate = format!(r"\\?\{emoji_258_plus_2}");
    assert_eq!(emoji_258_plus_2.encode_utf16().count(), 260);
    assert_eq!(
        strip_extended_prefix_if_short(&prefixed_surrogate),
        prefixed_surrogate
    );

    // UNC extended prefix is never mangled into invalid `UNC\...`.
    let unc = r"\\?\UNC\server\share\file.txt";
    assert_eq!(strip_extended_prefix_if_short(unc), unc);
}

#[test]
fn outgoing_drag_guard_defers_commands_fifo_during_drag() {
    let mut guard = OutgoingDragGuard::new();

    assert_eq!(
        guard.enqueue_or_run(DeferredCmd::ShowAtCursor),
        Some(DeferredCmd::ShowAtCursor)
    );

    guard.begin_outgoing_drag();
    assert_eq!(guard.enqueue_or_run(DeferredCmd::ToggleVisibility), None);
    assert_eq!(guard.enqueue_or_run(DeferredCmd::ClearAll), None);
    assert_eq!(guard.enqueue_or_run(DeferredCmd::Exit), None);
    assert_eq!(guard.pending_deferred_len(), 3);

    let drained = guard.end_outgoing_drag();
    assert!(!guard.is_dragging_out);
    assert_eq!(
        drained,
        vec![
            DeferredCmd::ToggleVisibility,
            DeferredCmd::ClearAll,
            DeferredCmd::Exit
        ]
    );
    assert_eq!(guard.pending_deferred_len(), 0);
    assert_eq!(guard.bump_clear_epoch(), 1);
    assert_eq!(guard.bump_clear_epoch(), 2);
}

#[test]
fn layout_engine_card_size_and_radius_scale_across_dpis() {
    for dpi in [96_u32, 120, 144, 168, 192] {
        let scale = dpi as f32 / 96.0;
        let compact = LayoutEngine::card_size(ShelfViewMode::CompactSquare, dpi);
        assert_eq!(
            compact,
            SizeI {
                width: (COMPACT_SIZE * scale).round() as i32,
                height: (COMPACT_SIZE * scale).round() as i32,
            }
        );
        assert!(
            (LayoutEngine::corner_radius(ShelfViewMode::CompactSquare, dpi)
                - COMPACT_CORNER_RADIUS * scale)
                .abs()
                < 0.01
        );

        let expanded = LayoutEngine::card_size(ShelfViewMode::ExpandedList, dpi);
        assert_eq!(
            expanded,
            SizeI {
                width: (EXPANDED_WIDTH * scale).round() as i32,
                height: (EXPANDED_HEIGHT * scale).round() as i32,
            }
        );
        assert!(
            (LayoutEngine::corner_radius(ShelfViewMode::ExpandedList, dpi)
                - EXPANDED_CORNER_RADIUS * scale)
                .abs()
                < 0.01
        );
    }
}

#[test]
fn layout_engine_expanded_hit_test_and_scroll_thumb() {
    let dpi = 192; // 2.0x scaling
    let expanded_query = LayoutQuery {
        mode: ShelfViewMode::ExpandedList,
        scroll_offset: 3,
        item_count: 10,
        single_toggleable: false,
        has_pending: false,
        dpi,
    };

    let hide = LayoutEngine::hide_btn_rect(ShelfViewMode::ExpandedList, dpi);
    assert_eq!(
        LayoutEngine::hit_test(hide.x + hide.w * 0.5, hide.y + hide.h * 0.5, expanded_query),
        HitTarget::HideBtn
    );

    let pin = LayoutEngine::keep_open_btn_rect(ShelfViewMode::ExpandedList, dpi);
    assert_eq!(
        LayoutEngine::hit_test(pin.x + pin.w * 0.5, pin.y + pin.h * 0.5, expanded_query),
        HitTarget::KeepOpenBtn
    );

    let toggle = LayoutEngine::toggle_expand_btn_rect(ShelfViewMode::ExpandedList, 10, dpi)
        .expect("collapse button visible in ExpandedList");
    assert_eq!(
        LayoutEngine::hit_test(
            toggle.x + toggle.w * 0.5,
            toggle.y + toggle.h * 0.5,
            expanded_query
        ),
        HitTarget::ToggleExpandBtn
    );

    // Free upper band hits HeaderMove.
    assert_eq!(
        LayoutEngine::hit_test(240.0, 44.0, expanded_query),
        HitTarget::HeaderMove
    );

    // Footer buttons in ExpandedList.
    let (left, right) = LayoutEngine::footer_buttons(expanded_query);
    let (left_target, left_rect) = left.expect("expanded paste button");
    let (right_target, right_rect) = right.expect("expanded clear button");
    assert_eq!(left_target, HitTarget::PasteBtn);
    assert_eq!(right_target, HitTarget::ClearAllBtn);
    assert_eq!(
        LayoutEngine::hit_test(
            left_rect.x + left_rect.w * 0.5,
            left_rect.y + left_rect.h * 0.5,
            expanded_query
        ),
        HitTarget::PasteBtn
    );
    assert_eq!(
        LayoutEngine::hit_test(
            right_rect.x + right_rect.w * 0.5,
            right_rect.y + right_rect.h * 0.5,
            expanded_query
        ),
        HitTarget::ClearAllBtn
    );

    // At scroll_offset = 3 and 2.0x DPI, visible row 0 maps to absolute item index 3.
    let rm0 = LayoutEngine::row_remove_btn_rect(0, dpi);
    assert_eq!(
        LayoutEngine::hit_test(rm0.x + rm0.w * 0.5, rm0.y + rm0.h * 0.5, expanded_query),
        HitTarget::RowRemove(3)
    );
    assert_eq!(
        LayoutEngine::hit_test(160.0, 130.0, expanded_query),
        HitTarget::RowSelect(3)
    );
    let partial_rows_query = LayoutQuery {
        scroll_offset: 0,
        item_count: 2,
        ..expanded_query
    };
    assert_eq!(
        LayoutEngine::hit_test(160.0, 420.0, partial_rows_query),
        HitTarget::ListBody
    );
    assert_eq!(
        LayoutEngine::hit_test(-10.0, 10.0, expanded_query),
        HitTarget::None
    );
    assert!((LayoutEngine::dpi_scale(0) - 1.0).abs() < 0.001);
    assert!(LayoutEngine::list_body_rect(ShelfViewMode::ExpandedList, 96).h > 0.0);
    assert!(LayoutEngine::row_icon_rect(0, 96).w > 0.0);
    assert!(LayoutEngine::row_text_rect(0, 96).w > 0.0);
    assert!(LayoutEngine::row_size_rect(0, 96).w > 0.0);

    // Max 5 visible rows in ExpandedList.
    assert_eq!(MAX_VISIBLE_ROWS, 5);
    assert_eq!(LayoutEngine::scroll_thumb_rect(0, 5, 96), None);
    let top_thumb = LayoutEngine::scroll_thumb_rect(0, 12, 96).expect("thumb visible above 5");
    let bottom_thumb = LayoutEngine::scroll_thumb_rect(7, 12, 96).expect("thumb visible at end");
    assert!(bottom_thumb.y > top_thumb.y);
    assert!((top_thumb.w - 4.0).abs() < 0.01);
}

#[test]
fn layout_engine_clamping_and_cursor_flip_spawn() {
    let work = WorkArea {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    let card = LayoutEngine::card_size(ShelfViewMode::CompactSquare, 96);

    // Normal cursor near top-left spawns +16 px down/right.
    let near_origin =
        LayoutEngine::spawn_position_near_cursor(card, PointI { x: 100, y: 100 }, 96, work);
    assert_eq!(near_origin, PointI { x: 116, y: 116 });

    // Cursor near bottom-right corner flips offset to top-left of cursor.
    let near_corner =
        LayoutEngine::spawn_position_near_cursor(card, PointI { x: 1850, y: 1000 }, 96, work);
    assert_eq!(
        near_corner,
        PointI {
            x: 1850 - card.width - 16,
            y: 1000 - card.height - 16
        }
    );

    // Disconnected monitor coordinates clamp back inside remaining rcWork.
    let clamped = LayoutEngine::clamp_to_work_area(card, PointI { x: -2400, y: 3000 }, work);
    assert_eq!(
        clamped,
        PointI {
            x: 0,
            y: 1040 - card.height
        }
    );
}

#[test]
fn settings_validation_and_case_insensitive_hotkey_parsing() {
    let cfg = HotkeyConfig {
        modifiers: vec!["win".to_string(), "SHIFT".to_string(), "Win".to_string()],
        vk: "vk_oem_5".to_string(),
    };
    let parsed = cfg.validate_and_parse().expect("valid hotkey");
    assert_eq!(
        parsed.modifiers,
        vec![HotkeyModifier::Win, HotkeyModifier::Shift]
    );
    assert_eq!(parsed.vk_code, 0xDC);

    // Function keys are permitted without modifiers.
    let f_key = HotkeyConfig {
        modifiers: vec![],
        vk: "f10".to_string(),
    };
    assert_eq!(
        f_key.validate_and_parse().expect("F10 allowed").vk_code,
        0x79
    );

    // Non-function keys without modifier are rejected.
    let bare_letter = HotkeyConfig {
        modifiers: vec![],
        vk: "A".to_string(),
    };
    assert!(matches!(
        bare_letter.validate_and_parse(),
        Err(SettingsError::InvalidHotkey(_))
    ));

    // Unknown key or modifier is rejected.
    let bad_vk = HotkeyConfig {
        modifiers: vec!["Ctrl".to_string()],
        vk: "VK_NONEXISTENT".to_string(),
    };
    assert!(matches!(
        bad_vk.validate_and_parse(),
        Err(SettingsError::InvalidHotkey(_))
    ));

    // All documented navigation, digit, and OEM keys parse cleanly.
    for key in [
        "5", "Space", "Tab", "Insert", "Delete", "Home", "End", "PageUp", "PageDown", "VK_OEM_1",
        "VK_OEM_2", "VK_OEM_3", "VK_OEM_4", "VK_OEM_6", "VK_OEM_7", "VK_OEM_8",
    ] {
        let cfg = HotkeyConfig {
            modifiers: vec!["Alt".to_string()],
            vk: key.to_string(),
        };
        assert!(cfg.validate_and_parse().is_ok(), "key {key} should parse");
    }

    assert_eq!(HotkeyConfig::default().display_label(), r"Win + \");
    assert_eq!(default_paste_hotkey().display_label(), r"Win + Shift + \");
    assert_eq!(
        HotkeyConfig {
            modifiers: vec!["ctrl".to_string(), "alt".to_string()],
            vk: "s".to_string(),
        }
        .display_label(),
        "Ctrl + Alt + S"
    );
    assert_eq!(
        HotkeyConfig {
            modifiers: vec![],
            vk: "f10".to_string(),
        }
        .display_label(),
        "F10"
    );
}

#[test]
fn settings_ensure_read_modify_merge_and_abort_on_invalid_disk_file() {
    let dir = TempDirGuard::new("settings");
    let nested_path = dir.join("nested").join("config").join("settings.json");

    // Create missing directories and default settings file.
    SettingsV1::ensure_file_exists(&nested_path).expect("create_dir_all + file");
    assert!(nested_path.exists());

    // Simulate external user edit modifying `hotkey` on disk.
    let user_edited = r#"{
  "schema_version": 1,
  "keep_open": false,
  "hotkey": {
    "modifiers": ["Ctrl", "Alt"],
    "vk": "S"
  },
  "last_position": null
}"#;
    fs::write(&nested_path, user_edited).expect("write user edited json");

    // Machine save updates `keep_open` and `last_position` while preserving `hotkey`.
    let new_pos = Some(WindowPosition {
        x: 420,
        y: 260,
        monitor_dpi: 144,
    });
    let outcome =
        SettingsV1::save_merged_ui_state(&nested_path, true, new_pos).expect("save merged");
    assert_eq!(outcome, SaveOutcome::Saved);

    let loaded = SettingsV1::load_or_default(&nested_path);
    assert_eq!(loaded.warning, None);
    assert!(loaded.settings.keep_open);
    assert_eq!(loaded.settings.last_position, new_pos);
    assert_eq!(loaded.settings.hotkey.modifiers, vec!["Ctrl", "Alt"]);
    assert_eq!(loaded.settings.hotkey.vk, "S");
    assert_eq!(loaded.settings.schema_version, SETTINGS_SCHEMA_VERSION);

    // Broken JSON on disk aborts write cleanly without clobbering user's file.
    let corrupt_json = "{ broken json ";
    fs::write(&nested_path, corrupt_json).expect("write corrupt json");
    let abort_parse =
        SettingsV1::save_merged_ui_state(&nested_path, false, None).expect("no io err");
    assert!(matches!(
        abort_parse,
        SaveOutcome::AbortedInvalidDiskFile(SettingsError::Parse(_))
    ));
    assert_eq!(fs::read_to_string(&nested_path).unwrap(), corrupt_json);

    let load_corrupt = SettingsV1::load_or_default(&nested_path);
    assert!(matches!(
        load_corrupt.warning,
        Some(SettingsError::Parse(_))
    ));
    assert_eq!(load_corrupt.settings, SettingsV1::default());

    // Unsupported schema_version != 1 also aborts save_merged_ui_state.
    let future_schema = r#"{"schema_version": 2, "keep_open": true, "hotkey": {"modifiers": ["Win"], "vk": "VK_OEM_5"}, "last_position": null}"#;
    fs::write(&nested_path, future_schema).expect("write schema v2");
    let abort_schema =
        SettingsV1::save_merged_ui_state(&nested_path, false, None).expect("no io err");
    assert_eq!(
        abort_schema,
        SaveOutcome::AbortedInvalidDiskFile(SettingsError::UnsupportedSchema(2))
    );
    assert_eq!(fs::read_to_string(&nested_path).unwrap(), future_schema);
}

#[test]
fn settings_save_creates_default_when_file_absent() {
    let dir = TempDirGuard::new("absent");
    let path = dir.join("sub").join("settings.json");

    let pos = Some(WindowPosition {
        x: 50,
        y: 80,
        monitor_dpi: 96,
    });
    let outcome = SettingsV1::save_merged_ui_state(&path, true, pos).expect("create when absent");
    assert_eq!(outcome, SaveOutcome::Saved);

    let loaded = SettingsV1::load_or_default(&path);
    assert_eq!(loaded.warning, None);
    assert!(loaded.settings.keep_open);
    assert_eq!(loaded.settings.last_position, pos);
    assert_eq!(loaded.settings.hotkey, HotkeyConfig::default());
}

#[test]
fn non_file_hashing_dedup_mode_toggle_and_temp_names() {
    let text_a = "Hello Floater v1.1";
    let text_b = "Hello Floater v1.2";
    assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(
        normalized_text_key(text_a),
        format!("text:{:016x}", fnv1a_64(text_a.as_bytes()))
    );
    assert_ne!(normalized_text_key(text_a), normalized_text_key(text_b));
    let url = "https://example.com/docs";
    assert_eq!(
        normalized_url_key(url),
        format!("url:{:016x}", fnv1a_64(url.as_bytes()))
    );
    assert_eq!(normalized_image_key(0x00ab_cdef), "img:0000000000abcdef");

    let text_kind = ShelfItemKind::VirtualText {
        text: text_a.to_string(),
        mode: TextDragMode::Text,
    };
    let url_kind = ShelfItemKind::VirtualUrl {
        url: url.to_string(),
        mode: TextDragMode::File,
    };
    assert_eq!(
        temp_filename_for_item(&text_kind),
        Some(format!("snippet-{:016x}.txt", fnv1a_64(text_a.as_bytes())))
    );
    assert_eq!(
        temp_filename_for_item(&url_kind),
        Some(format!("link-{:016x}.url", fnv1a_64(url.as_bytes())))
    );
    assert_eq!(temp_filename_for_item(&ShelfItemKind::LocalPath), None);

    let mut model = ShelfModel::new();
    let t0 = Instant::now();
    assert_eq!(
        model.add_item(make_virtual_text_item(text_a), t0),
        DropResult::Added(0)
    );
    assert!(model.is_single_toggleable());

    let t1 = t0 + Duration::from_millis(80);
    assert_eq!(
        model.add_item(make_virtual_text_item(text_a), t1),
        DropResult::Duplicate(0)
    );
    assert_eq!(
        model.items()[0].highlight_until,
        Some(t1 + DUPLICATE_HIGHLIGHT_DURATION)
    );

    assert!(model.toggle_row_mode(0));
    assert!(matches!(
        model.items()[0].kind,
        ShelfItemKind::VirtualText {
            mode: TextDragMode::File,
            ..
        }
    ));
    assert!(model.toggle_row_mode(0));
    assert!(matches!(
        model.items()[0].kind,
        ShelfItemKind::VirtualText {
            mode: TextDragMode::Text,
            ..
        }
    ));
    assert!(!model.toggle_row_mode(1));

    assert_eq!(
        model.add_item(make_virtual_url_item(url), t1),
        DropResult::Added(1)
    );
    assert!(!model.is_single_toggleable());
    assert!(model.toggle_row_mode(1));
    assert!(matches!(
        model.items()[1].kind,
        ShelfItemKind::VirtualUrl {
            mode: TextDragMode::File,
            ..
        }
    ));

    assert_eq!(
        model.add_item(make_item(r"C:\Work\keep.txt", false, Some(10)), t1),
        DropResult::Added(2)
    );
    assert!(!model.toggle_row_mode(2));
}

#[test]
fn pending_image_resolution_failure_prune_and_clear_temp_items() {
    let mut model = ShelfModel::new();
    let now = Instant::now();

    model.add_item(make_item(r"C:\Work\local.txt", false, Some(42)), now);
    model.add_item(make_virtual_text_item("keep me"), now);
    model.add_item(make_virtual_url_item("https://floater.example"), now);
    model.add_item(make_pending_image_item(101), now);
    model.add_item(make_pending_image_item(102), now);

    let existing_temp_path = PathBuf::from(r"C:\TempDrop\existing.png");
    let temp_item = ShelfItem {
        display_name: "existing.png".to_string(),
        raw_path: existing_temp_path.clone(),
        normalized_key: normalized_image_key(0x1111),
        is_dir: false,
        size_bytes: Some(512),
        icon_key: ("png".to_string(), false),
        highlight_until: None,
        kind: ShelfItemKind::TempFile,
        file_id: None,
    };
    model.add_item(temp_item, now);

    assert!(model.has_pending_items());
    assert_eq!(model.active_temp_paths(), vec![existing_temp_path.clone()]);

    // Resolving job 101 to an existing image hash collapses the duplicate pending row.
    assert!(model.resolve_pending_image(
        101,
        PathBuf::from(r"C:\TempDrop\dup.png"),
        512,
        normalized_image_key(0x1111),
    ));
    assert_eq!(model.len(), 5);

    // Resolving job 102 with a distinct hash turns it into a TempFile.
    let resolved_path = PathBuf::from(r"C:\TempDrop\image-0000000000002222.png");
    assert!(model.resolve_pending_image(
        102,
        resolved_path.clone(),
        1024,
        normalized_image_key(0x2222),
    ));
    assert!(!model.has_pending_items());
    assert_eq!(
        model.active_temp_paths(),
        vec![resolved_path.clone(), existing_temp_path]
    );

    // Add another pending job and fail it.
    model.add_item(make_pending_image_item(103), now);
    assert!(model.has_pending_items());
    assert!(model.fail_pending_image(103));
    assert!(!model.fail_pending_image(103));
    assert!(!model.has_pending_items());

    // prune_missing must keep VirtualText, VirtualUrl, and PendingImage while checking paths.
    model.add_item(make_pending_image_item(104), now);
    let pruned = model.prune_missing(|p| p == resolved_path);
    assert_eq!(pruned, 2); // local.txt and existing.png removed; virtual + pending + resolved kept
    assert_eq!(model.len(), 4);

    // remove_temp_items removes TempFile & PendingImage while keeping LocalPath & virtual items.
    model.add_item(make_item(r"C:\Work\still_here.txt", false, Some(7)), now);
    let removed_temp = model.remove_temp_items();
    assert_eq!(removed_temp, 2);
    assert_eq!(model.len(), 3);
    assert!(model.active_temp_paths().is_empty());
}

#[test]
fn compact_square_hit_testing_and_auto_collapse_across_dpis() {
    for dpi in [96_u32, 144, 192] {
        // 1. Empty CompactSquare: centered PasteBtn, no ToggleExpandBtn.
        let empty_q = LayoutQuery {
            mode: ShelfViewMode::CompactSquare,
            scroll_offset: 0,
            item_count: 0,
            single_toggleable: false,
            has_pending: false,
            dpi,
        };
        assert_eq!(
            LayoutEngine::toggle_expand_btn_rect(ShelfViewMode::CompactSquare, 0, dpi),
            None
        );
        let (btn_a, btn_b) = LayoutEngine::footer_buttons(empty_q);
        let (target_a, rect_a) = btn_a.expect("empty square PasteBtn");
        assert_eq!(target_a, HitTarget::PasteBtn);
        assert!(btn_b.is_none());
        assert_eq!(
            LayoutEngine::hit_test(
                rect_a.x + rect_a.w * 0.5,
                rect_a.y + rect_a.h * 0.5,
                empty_q
            ),
            HitTarget::PasteBtn
        );

        let hide = LayoutEngine::hide_btn_rect(ShelfViewMode::CompactSquare, dpi);
        let pin = LayoutEngine::keep_open_btn_rect(ShelfViewMode::CompactSquare, dpi);
        assert_eq!(
            LayoutEngine::hit_test(hide.x + hide.w * 0.5, hide.y + hide.h * 0.5, empty_q),
            HitTarget::HideBtn
        );
        assert_eq!(
            LayoutEngine::hit_test(pin.x + pin.w * 0.5, pin.y + pin.h * 0.5, empty_q),
            HitTarget::KeepOpenBtn
        );
        let hdr = LayoutEngine::header_rect(ShelfViewMode::CompactSquare, dpi);
        assert_eq!(
            LayoutEngine::hit_test(hdr.x + hdr.w * 0.5, hdr.y + hdr.h * 0.5, empty_q),
            HitTarget::HeaderMove
        );
        let body = LayoutEngine::list_body_rect(ShelfViewMode::CompactSquare, dpi);
        assert_eq!(
            LayoutEngine::hit_test(body.x + body.w * 0.5, body.y + body.h * 0.5, empty_q),
            HitTarget::ListBody
        );

        // 2. Pending CompactSquare: CancelPendingBtn + ToggleExpandBtn.
        let pending_q = LayoutQuery {
            mode: ShelfViewMode::CompactSquare,
            scroll_offset: 0,
            item_count: 1,
            single_toggleable: false,
            has_pending: true,
            dpi,
        };
        let expand_rect =
            LayoutEngine::toggle_expand_btn_rect(ShelfViewMode::CompactSquare, 1, dpi)
                .expect("expand button shown when items >= 1");
        assert_eq!(
            LayoutEngine::hit_test(
                expand_rect.x + expand_rect.w * 0.5,
                expand_rect.y + expand_rect.h * 0.5,
                pending_q
            ),
            HitTarget::ToggleExpandBtn
        );
        let (p_a, p_b) = LayoutEngine::footer_buttons(pending_q);
        let (pt_a, pr_a) = p_a.expect("CancelPendingBtn");
        assert_eq!(pt_a, HitTarget::CancelPendingBtn);
        assert!(p_b.is_none());
        assert_eq!(
            LayoutEngine::hit_test(pr_a.x + pr_a.w * 0.5, pr_a.y + pr_a.h * 0.5, pending_q),
            HitTarget::CancelPendingBtn
        );

        // 3. Single toggleable VirtualText/Url in CompactSquare: RowModeToggle(0) + ClearAllBtn.
        let single_q = LayoutQuery {
            mode: ShelfViewMode::CompactSquare,
            scroll_offset: 0,
            item_count: 1,
            single_toggleable: true,
            has_pending: false,
            dpi,
        };
        let (s_a, s_b) = LayoutEngine::footer_buttons(single_q);
        let (st_a, sr_a) = s_a.expect("RowModeToggle(0)");
        let (st_b, sr_b) = s_b.expect("ClearAllBtn");
        assert_eq!(st_a, HitTarget::RowModeToggle(0));
        assert_eq!(st_b, HitTarget::ClearAllBtn);
        assert_eq!(
            LayoutEngine::hit_test(sr_a.x + sr_a.w * 0.5, sr_a.y + sr_a.h * 0.5, single_q),
            HitTarget::RowModeToggle(0)
        );
        assert_eq!(
            LayoutEngine::hit_test(sr_b.x + sr_b.w * 0.5, sr_b.y + sr_b.h * 0.5, single_q),
            HitTarget::ClearAllBtn
        );

        // 4. Multi-item CompactSquare: PasteBtn + ClearAllBtn.
        let multi_q = LayoutQuery {
            mode: ShelfViewMode::CompactSquare,
            scroll_offset: 0,
            item_count: 3,
            single_toggleable: false,
            has_pending: false,
            dpi,
        };
        let (m_a, m_b) = LayoutEngine::footer_buttons(multi_q);
        let (mt_a, mr_a) = m_a.expect("PasteBtn");
        let (mt_b, mr_b) = m_b.expect("ClearAllBtn");
        assert_eq!(mt_a, HitTarget::PasteBtn);
        assert_eq!(mt_b, HitTarget::ClearAllBtn);
        assert_eq!(
            LayoutEngine::hit_test(mr_a.x + mr_a.w * 0.5, mr_a.y + mr_a.h * 0.5, multi_q),
            HitTarget::PasteBtn
        );
        assert_eq!(
            LayoutEngine::hit_test(mr_b.x + mr_b.w * 0.5, mr_b.y + mr_b.h * 0.5, multi_q),
            HitTarget::ClearAllBtn
        );

        // 5. ExpandedList RowModeToggle(0) + text/size rect reservation.
        let expanded_single_q = LayoutQuery {
            mode: ShelfViewMode::ExpandedList,
            scroll_offset: 0,
            item_count: 1,
            single_toggleable: true,
            has_pending: false,
            dpi,
        };
        let toggle = LayoutEngine::row_mode_toggle_rect(0, dpi);
        let tx = toggle.x + toggle.w * 0.5;
        let ty = toggle.y + toggle.h * 0.5;
        assert_eq!(
            LayoutEngine::hit_test(tx, ty, expanded_single_q),
            HitTarget::RowModeToggle(0)
        );
        assert_eq!(
            LayoutEngine::hit_test(
                tx,
                ty,
                LayoutQuery {
                    single_toggleable: false,
                    ..expanded_single_q
                }
            ),
            HitTarget::RowSelect(0)
        );
        assert_eq!(
            LayoutEngine::hit_test(
                tx,
                ty,
                LayoutQuery {
                    item_count: 2,
                    ..expanded_single_q
                }
            ),
            HitTarget::RowSelect(0)
        );

        let text_plain = LayoutEngine::row_text_rect_for_row(0, false, dpi);
        let text_toggled = LayoutEngine::row_text_rect_for_row(0, true, dpi);
        let size_plain = LayoutEngine::row_size_rect_for_row(0, false, dpi);
        let size_toggled = LayoutEngine::row_size_rect_for_row(0, true, dpi);
        assert!(text_toggled.w < text_plain.w);
        assert!(size_toggled.x > size_plain.x);
        assert!(size_toggled.w < size_plain.w);
    }

    // ExpandedList auto-collapses to CompactSquare when empty.
    assert_eq!(
        ShelfViewMode::ExpandedList.normalize(0),
        ShelfViewMode::CompactSquare
    );
    assert_eq!(
        ShelfViewMode::ExpandedList.normalize(2),
        ShelfViewMode::ExpandedList
    );
    assert_eq!(
        ShelfViewMode::CompactSquare.normalize(2),
        ShelfViewMode::CompactSquare
    );
}

#[test]
fn settings_v1_1_backward_compat_paste_hotkey_excluded_apps_and_shake_merge() {
    let dir = TempDirGuard::new("settings_v11");
    let path = dir.join("settings.json");

    // Existing v1 JSON without shake_enabled, excluded_apps, or paste_hotkey loads cleanly.
    let v1_json = r#"{
  "schema_version": 1,
  "keep_open": true,
  "hotkey": { "modifiers": ["Win"], "vk": "VK_OEM_5" },
  "last_position": null
}"#;
    fs::write(&path, v1_json).expect("write v1 json");
    let loaded = SettingsV1::load_or_default(&path);
    assert_eq!(loaded.warning, None);
    assert!(loaded.settings.keep_open);
    assert!(loaded.settings.shake_enabled);
    assert!(loaded.settings.excluded_apps.is_empty());
    assert_eq!(loaded.settings.paste_hotkey, default_paste_hotkey());

    // Excluded apps normalize to deduplicated lowercase `.exe` basenames.
    let normalized = normalize_excluded_apps(&[
        r" C:\Games\Valorant.EXE ".to_string(),
        "Photoshop.exe".to_string(),
        "valorant.exe".to_string(),
        "".to_string(),
        "   /usr/local/bin/Blender.Exe".to_string(),
    ]);
    assert_eq!(
        normalized,
        vec![
            "valorant.exe".to_string(),
            "photoshop.exe".to_string(),
            "blender.exe".to_string(),
        ]
    );

    // Invalid paste_hotkey fails validation cleanly.
    let invalid_paste = r#"{
  "schema_version": 1,
  "keep_open": false,
  "shake_enabled": true,
  "excluded_apps": ["Game.exe"],
  "hotkey": { "modifiers": ["Win"], "vk": "VK_OEM_5" },
  "paste_hotkey": { "modifiers": [], "vk": "V" },
  "last_position": null
}"#;
    fs::write(&path, invalid_paste).expect("write invalid paste hotkey");
    let bad_loaded = SettingsV1::load_or_default(&path);
    assert!(matches!(
        bad_loaded.warning,
        Some(SettingsError::InvalidHotkey(_))
    ));

    // Read-modify-merge of keep_open + shake_enabled preserves excluded_apps, hotkey, paste_hotkey.
    let custom_v11 = r#"{
  "schema_version": 1,
  "keep_open": false,
  "shake_enabled": true,
  "excluded_apps": ["photoshop.exe", "valorant.exe"],
  "hotkey": { "modifiers": ["Ctrl", "Alt"], "vk": "F" },
  "paste_hotkey": { "modifiers": ["Ctrl", "Shift"], "vk": "V" },
  "last_position": null
}"#;
    fs::write(&path, custom_v11).expect("write custom v11");
    let pos = Some(WindowPosition {
        x: 120,
        y: 240,
        monitor_dpi: 144,
    });
    let outcome = SettingsV1::save_merged_ui_and_shake_state(&path, true, false, pos)
        .expect("save merged shake state");
    assert_eq!(outcome, SaveOutcome::Saved);

    let reloaded = SettingsV1::load_or_default(&path);
    assert_eq!(reloaded.warning, None);
    assert!(reloaded.settings.keep_open);
    assert!(!reloaded.settings.shake_enabled);
    assert_eq!(
        reloaded.settings.excluded_apps,
        vec!["photoshop.exe", "valorant.exe"]
    );
    assert_eq!(reloaded.settings.hotkey.vk, "F");
    assert_eq!(reloaded.settings.paste_hotkey.vk, "V");
    assert_eq!(reloaded.settings.last_position, pos);
}

#[test]
fn outgoing_drag_guard_queues_v1_1_deferred_commands() {
    let mut guard = OutgoingDragGuard::new();
    guard.begin_outgoing_drag();
    assert_eq!(guard.enqueue_or_run(DeferredCmd::PasteFromClipboard), None);
    assert_eq!(guard.enqueue_or_run(DeferredCmd::ClearTempCache), None);
    assert_eq!(guard.enqueue_or_run(DeferredCmd::ResetPosition), None);
    assert_eq!(
        guard.end_outgoing_drag(),
        vec![
            DeferredCmd::PasteFromClipboard,
            DeferredCmd::ClearTempCache,
            DeferredCmd::ResetPosition
        ]
    );
}

#[test]
fn model_summary_copy_only_pending_cancel_center_and_tooltip() {
    let mut model = ShelfModel::new();
    let now = Instant::now();
    assert_eq!(format_batch_summary(model.items()), "");
    assert!(!model.is_copy_only_batch());

    model.add_item(make_item(r"C:\Work\photo.png", false, Some(2048)), now);
    assert_eq!(format_batch_summary(model.items()), "photo.png");
    assert!(!model.is_copy_only_batch());

    model.add_item(make_pending_image_item(77), now);
    assert_eq!(model.remove_pending_images(), 1);
    assert!(!model.has_pending_items());

    model.add_item(make_virtual_text_item("hello"), now);
    assert!(model.is_copy_only_batch());
    assert_eq!(format_batch_summary(model.items()), "2 items · 2.0 KB");

    let work = WorkArea {
        left: 100,
        top: 50,
        right: 2020,
        bottom: 1130,
    };
    let card = LayoutEngine::card_size(ShelfViewMode::CompactSquare, 96);
    assert_eq!(
        LayoutEngine::center_in_work_area(card, work),
        PointI {
            x: 100 + (1920 - 220) / 2,
            y: 50 + (1080 - 220) / 2,
        }
    );

    let tip_default = format_tray_tooltip(r"Win + \", r"Win + Shift + \", 0, false, true);
    assert_eq!(tip_default, r"Floater — Win + \ (Paste: Win + Shift + \)");

    let tip_hidden_items = format_tray_tooltip(r"Win + \", r"Win + Shift + \", 3, false, false);
    assert!(tip_hidden_items.contains("3 items staged"));
    assert!(tip_hidden_items.contains("Shake: Off"));
    assert!(tip_hidden_items.encode_utf16().count() < 127);

    let tip_visible_items = format_tray_tooltip(r"Win + \", r"Win + Shift + \", 3, true, true);
    assert_eq!(tip_visible_items, tip_default);
}

#[test]
fn partial_multi_select_drag_out_selection_and_remapping() {
    let mut model = ShelfModel::new();
    let now = Instant::now();
    for i in 0..5 {
        model.add_item(
            make_item(&format!(r"C:\Work\f{i}.txt"), false, Some(100 + i as u64)),
            now,
        );
    }

    // Empty selection targets all items (backward-compatible full-shelf drag).
    assert_eq!(model.selected_count(), 0);
    assert_eq!(model.active_drag_indices(), vec![0, 1, 2, 3, 4]);

    // Plain click selects one row; plain-clicking the sole selected row clears selection.
    assert!(model.apply_row_click(1, false, false));
    assert_eq!(model.selected_indices(), vec![1]);
    assert!(model.apply_row_click(1, false, false));
    assert_eq!(model.selected_count(), 0);

    // Shift+click selects contiguous range around original anchor.
    assert!(model.apply_row_click(1, false, false));
    assert!(model.apply_row_click(3, false, true));
    assert_eq!(model.selected_indices(), vec![1, 2, 3]);
    assert!(model.apply_row_click(0, false, true));
    assert_eq!(model.selected_indices(), vec![0, 1]);

    // Ctrl+click toggles individual items without dropping prior selection.
    assert!(model.apply_row_click(4, true, false));
    assert_eq!(model.selected_indices(), vec![0, 1, 4]);
    assert!(model.apply_row_click(1, true, false));
    assert_eq!(model.selected_indices(), vec![0, 4]);

    // Ctrl+Shift+click extends selection additively using the last anchor.
    assert!(model.apply_row_click(2, true, true));
    assert_eq!(model.selected_indices(), vec![0, 1, 2, 4]);

    // select_single replaces selection cleanly; removals remap remaining selected indices.
    assert!(model.select_single(2));
    assert_eq!(model.selected_indices(), vec![2]);
    assert!(model.remove_at(1).is_some());
    assert_eq!(model.selected_indices(), vec![1]);

    // Pruning index 0 shifts selected item 1 down to index 0.
    let pruned = model.prune_missing(|p| p != Path::new(r"C:\Work\f0.txt"));
    assert_eq!(pruned, 1);
    assert_eq!(model.selected_indices(), vec![0]);

    // Partial removal drops only the dragged indices and clears selection.
    let removed = model.remove_indices(&[0, 2]);
    assert_eq!(removed, 2);
    assert_eq!(model.selected_count(), 0);
    assert_eq!(model.len(), 1);
    assert_eq!(model.items()[0].display_name, "f3.txt");

    // Active pending and copy-only flags track the active selection subset.
    model.clear();
    model.add_item(make_item(r"C:\Work\local.txt", false, Some(64)), now);
    model.add_item(make_virtual_text_item("snippet"), now);
    model.add_item(make_pending_image_item(55), now);

    assert!(model.active_has_pending_items());
    assert!(model.select_single(0));
    assert!(!model.active_has_pending_items());
    assert!(!model.active_is_copy_only());
    assert!(model.select_single(1));
    assert!(model.active_is_copy_only());
    assert!(model.select_single(2));
    assert!(model.active_has_pending_items());
}

#[test]
fn edge_docking_snap_geometry_hit_test_and_normalize() {
    let work = WorkArea {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    let card = LayoutEngine::card_size(ShelfViewMode::CompactSquare, 96);
    assert_eq!(
        LayoutEngine::detect_dock_edge(card, PointI { x: 10, y: 200 }, work, 96),
        Some(DockEdge::Left)
    );
    assert_eq!(
        LayoutEngine::detect_dock_edge(
            card,
            PointI {
                x: 1920 - card.width - 8,
                y: 200
            },
            work,
            96
        ),
        Some(DockEdge::Right)
    );
    assert_eq!(
        LayoutEngine::detect_dock_edge(card, PointI { x: 400, y: 200 }, work, 96),
        None
    );

    let tab_mode = ShelfViewMode::DockedTab(DockEdge::Right);
    assert_eq!(tab_mode.normalize(0), tab_mode);
    assert_eq!(tab_mode.dock_edge(), Some(DockEdge::Right));

    let tab_sz = LayoutEngine::card_size(tab_mode, 96);
    assert_eq!(tab_sz.width, DOCK_TAB_WIDTH as i32);
    assert_eq!(tab_sz.height, DOCK_TAB_HEIGHT as i32);

    let tab_pos = LayoutEngine::docked_tab_position(
        DockEdge::Right,
        tab_sz,
        PointI { x: 1700, y: 300 },
        card,
        work,
    );
    assert_eq!(tab_pos.x, 1920 - tab_sz.width);

    let restored =
        LayoutEngine::undocked_card_position(DockEdge::Right, card, tab_pos, tab_sz, work);
    assert_eq!(restored.x, 1920 - card.width);

    let dock_q = LayoutQuery {
        mode: tab_mode,
        scroll_offset: 0,
        item_count: 2,
        single_toggleable: false,
        has_pending: false,
        dpi: 96,
    };
    assert_eq!(
        LayoutEngine::hit_test(12.0, 40.0, dock_q),
        HitTarget::DockTab
    );
    assert_eq!(LayoutEngine::hit_test(-1.0, 40.0, dock_q), HitTarget::None);
}

#[test]
fn shelf_model_heal_item_path_preserves_selection_and_deduplicates() {
    let mut model = ShelfModel::new();
    let now = Instant::now();
    model.add_item(make_item(r"C:\Work\alpha.txt", false, Some(10)), now);
    model.add_item(make_item(r"C:\Work\beta.txt", false, Some(20)), now);
    assert!(model.select_single(0));

    // In-place NTFS path heal preserves item selection and updates display/key/ext.
    assert!(model.heal_item_path(
        r"c:\work\alpha.txt",
        PathBuf::from(r"C:\Dest\alpha_moved.md"),
        "alpha_moved.md".to_string(),
        r"c:\dest\alpha_moved.md".to_string(),
        "md".to_string(),
    ));
    assert_eq!(model.selected_indices(), vec![0]);
    assert_eq!(model.items()[0].display_name, "alpha_moved.md");
    assert_eq!(model.items()[0].icon_key.0, "md");

    // Healing into an already-staged destination collapses the old entry cleanly.
    assert!(model.heal_item_path(
        r"c:\dest\alpha_moved.md",
        PathBuf::from(r"C:\Work\beta.txt"),
        "beta.txt".to_string(),
        r"c:\work\beta.txt".to_string(),
        "txt".to_string(),
    ));
    assert_eq!(model.len(), 1);
    assert_eq!(model.items()[0].display_name, "beta.txt");
    assert_eq!(model.selected_count(), 0);
}

#[test]
fn settings_v1_2_track2_defaults_and_read_modify_merge() {
    let dir = TempDirGuard::new("track2_settings");
    let path = dir.join("settings.json");

    // v1.0/v1.1 JSON omitting Track 2 fields loads with all three defaulted to true.
    fs::write(
        &path,
        r#"{
  "schema_version": 1,
  "keep_open": false,
  "hotkey": { "modifiers": ["Win"], "vk": "VK_OEM_5" },
  "last_position": null
}"#,
    )
    .expect("write minimal settings");
    let loaded = SettingsV1::load_or_default(&path);
    assert!(loaded.warning.is_none());
    assert!(loaded.settings.edge_docking);
    assert!(loaded.settings.thumbnails_enabled);
    assert!(loaded.settings.directwrite_fallback);

    // Explicit false toggles survive save_merged_ui_and_shake_state.
    fs::write(
        &path,
        r#"{
  "schema_version": 1,
  "keep_open": false,
  "shake_enabled": true,
  "edge_docking": false,
  "thumbnails_enabled": false,
  "directwrite_fallback": false,
  "hotkey": { "modifiers": ["Win"], "vk": "VK_OEM_5" },
  "last_position": null
}"#,
    )
    .expect("write disabled Track 2 flags");
    let save_res = SettingsV1::save_merged_ui_and_shake_state(&path, true, false, None)
        .expect("merge save succeeds");
    assert_eq!(save_res, SaveOutcome::Saved);

    let reloaded = SettingsV1::load_or_default(&path);
    assert!(reloaded.settings.keep_open);
    assert!(!reloaded.settings.shake_enabled);
    assert!(!reloaded.settings.edge_docking);
    assert!(!reloaded.settings.thumbnails_enabled);
    assert!(!reloaded.settings.directwrite_fallback);
}

#[test]
fn layout_engine_shadow_insets_window_coords_and_hit_test_window() {
    for dpi in [96_u32, 144, 192] {
        let scale = dpi as f32 / 96.0;
        let expected_card_insets = ShadowInsets {
            left: (SHADOW_PAD_LEFT_LOGICAL * scale).round() as i32,
            top: (SHADOW_PAD_TOP_LOGICAL * scale).round() as i32,
            right: (SHADOW_PAD_RIGHT_LOGICAL * scale).round() as i32,
            bottom: (SHADOW_PAD_BOTTOM_LOGICAL * scale).round() as i32,
        };

        for mode in [ShelfViewMode::CompactSquare, ShelfViewMode::ExpandedList] {
            let insets = LayoutEngine::shadow_insets(mode, dpi);
            assert_eq!(insets, expected_card_insets);

            let card = LayoutEngine::card_size(mode, dpi);
            let win = LayoutEngine::window_size(mode, dpi);
            assert_eq!(win.width, card.width + insets.left + insets.right);
            assert_eq!(win.height, card.height + insets.top + insets.bottom);

            let card_pos = PointI { x: 420, y: 260 };
            let win_pos = LayoutEngine::window_origin(mode, card_pos, dpi);
            assert_eq!(
                win_pos,
                PointI {
                    x: card_pos.x - insets.left,
                    y: card_pos.y - insets.top
                }
            );
            assert_eq!(
                LayoutEngine::card_origin_from_window(mode, win_pos, dpi),
                card_pos
            );
        }

        // Docked tabs keep zero padding on the anchored screen edge.
        let left_insets =
            LayoutEngine::shadow_insets(ShelfViewMode::DockedTab(DockEdge::Left), dpi);
        assert_eq!(left_insets.left, 0);
        assert_eq!(
            left_insets.right,
            (DOCK_SHADOW_PAD_EXPOSED_LOGICAL * scale).round() as i32
        );
        assert_eq!(
            left_insets.top,
            (DOCK_SHADOW_PAD_TOP_LOGICAL * scale).round() as i32
        );
        assert_eq!(
            left_insets.bottom,
            (DOCK_SHADOW_PAD_BOTTOM_LOGICAL * scale).round() as i32
        );

        let right_insets =
            LayoutEngine::shadow_insets(ShelfViewMode::DockedTab(DockEdge::Right), dpi);
        assert_eq!(right_insets.right, 0);
        assert_eq!(
            right_insets.left,
            (DOCK_SHADOW_PAD_EXPOSED_LOGICAL * scale).round() as i32
        );
    }

    // `hit_test_window` returns `None` inside the transparent shadow halo and maps
    // inner coordinates cleanly to card targets.
    let dpi = 96;
    let query = LayoutQuery {
        mode: ShelfViewMode::CompactSquare,
        scroll_offset: 0,
        item_count: 1,
        single_toggleable: false,
        has_pending: false,
        dpi,
    };
    let insets = LayoutEngine::shadow_insets(ShelfViewMode::CompactSquare, dpi);
    assert_eq!(
        LayoutEngine::hit_test_window(4.0, 4.0, query),
        HitTarget::None
    );

    let hide = LayoutEngine::hide_btn_rect(ShelfViewMode::CompactSquare, dpi);
    assert_eq!(
        LayoutEngine::hit_test_window(
            insets.left as f32 + hide.x + hide.w * 0.5,
            insets.top as f32 + hide.y + hide.h * 0.5,
            query
        ),
        HitTarget::HideBtn
    );
}
