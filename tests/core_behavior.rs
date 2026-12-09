use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use floater::core::layout::{
    HitTarget, LayoutEngine, PointI, SizeI, WorkArea, CARD_WIDTH, EMPTY_BODY_HEIGHT, HEADER_HEIGHT,
    MAX_VISIBLE_ROWS, OUTER_PADDING, ROW_HEIGHT,
};
use floater::core::model::{
    format_size_bytes, strip_extended_prefix_if_short, DropResult, ShelfItem, ShelfModel,
    DUPLICATE_HIGHLIGHT_DURATION, MAX_STAGED_ITEMS,
};
use floater::core::settings::{
    HotkeyConfig, HotkeyModifier, SaveOutcome, SettingsError, SettingsV1, WindowPosition,
    SETTINGS_SCHEMA_VERSION,
};
use floater::core::state::{DeferredCmd, OutgoingDragGuard};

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
fn layout_engine_card_size_scales_across_dpis() {
    for dpi in [96_u32, 120, 168, 192] {
        let scale = dpi as f32 / 96.0;
        let empty = LayoutEngine::card_size(0, dpi);
        assert_eq!(
            empty,
            SizeI {
                width: (CARD_WIDTH * scale).round() as i32,
                height: ((HEADER_HEIGHT + EMPTY_BODY_HEIGHT + 2.0 * OUTER_PADDING) * scale).round()
                    as i32,
            }
        );

        let three = LayoutEngine::card_size(3, dpi);
        assert_eq!(
            three.height,
            ((HEADER_HEIGHT + 3.0 * ROW_HEIGHT + 2.0 * OUTER_PADDING) * scale).round() as i32
        );

        let capped = LayoutEngine::card_size(20, dpi);
        assert_eq!(
            capped.height,
            ((HEADER_HEIGHT + 6.0 * ROW_HEIGHT + 2.0 * OUTER_PADDING) * scale).round() as i32
        );
    }
}

#[test]
fn layout_engine_hit_test_and_scroll_thumb() {
    let dpi = 192; // 2.0x scaling
    assert_eq!(
        LayoutEngine::hit_test(20.0, 24.0, 0, 10, dpi),
        HitTarget::KeepOpenBtn
    );
    assert_eq!(
        LayoutEngine::hit_test(460.0, 24.0, 0, 10, dpi),
        HitTarget::ClearAllBtn
    );
    assert_eq!(
        LayoutEngine::hit_test(580.0, 24.0, 0, 10, dpi),
        HitTarget::HideBtn
    );
    assert_eq!(
        LayoutEngine::hit_test(300.0, 24.0, 0, 10, dpi),
        HitTarget::HeaderMove
    );

    // At scroll_offset = 3 and 2.0x DPI, row 0 remove button at x=290*2=580, y=(4+36+10+4)*2=108
    // maps to absolute item index 3.
    assert_eq!(
        LayoutEngine::hit_test(580.0, 110.0, 3, 10, dpi),
        HitTarget::RowRemove(3)
    );
    assert_eq!(
        LayoutEngine::hit_test(160.0, 110.0, 3, 10, dpi),
        HitTarget::ListBody
    );
    assert_eq!(
        LayoutEngine::hit_test(-10.0, 10.0, 3, 10, dpi),
        HitTarget::None
    );
    assert!((LayoutEngine::dpi_scale(0) - 1.0).abs() < 0.001);
    assert!(LayoutEngine::list_body_rect(0, 96).h > 0.0);
    assert!(LayoutEngine::row_icon_rect(0, 96).w > 0.0);
    assert!(LayoutEngine::row_text_rect(0, 96).w > 0.0);
    assert!(LayoutEngine::row_size_rect(0, 96).w > 0.0);

    assert_eq!(LayoutEngine::scroll_thumb_rect(0, 6, 96), None);
    let top_thumb = LayoutEngine::scroll_thumb_rect(0, 12, 96).expect("thumb visible above 6");
    let bottom_thumb = LayoutEngine::scroll_thumb_rect(6, 12, 96).expect("thumb visible at end");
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
    let card = LayoutEngine::card_size(4, 96);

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
