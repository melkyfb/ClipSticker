use clip_core::config::PrivacyConfig;
use clip_core::policy::{
    default_selection, is_terminal, move_selection, selection_after_delete, should_capture,
};
use clip_core::types::{ContentType, ItemId, ItemSummary, UnknownSourcePolicy};

fn summary(id: ItemId, pinned: bool) -> ItemSummary {
    ItemSummary {
        id,
        content_type: ContentType::Text,
        preview: format!("item {id}"),
        image_path: None,
        width: None,
        height: None,
        is_pinned: pinned,
        created_at: id,
        last_used_at: id,
        use_seq: id,
        available: true,
    }
}

#[test]
fn ignored_app_ids_are_compared_exactly() {
    let cfg = PrivacyConfig {
        ignored_app_ids: vec!["com.example.Vault".into()],
        unknown_source: UnknownSourcePolicy::Allow,
    };
    assert!(!should_capture(Some("com.example.Vault"), &cfg));
    assert!(should_capture(Some("com.example.Vault2"), &cfg));
    assert!(should_capture(Some("org.mozilla.firefox"), &cfg));
}

#[test]
fn unknown_source_policy_controls_capture() {
    let mut cfg = PrivacyConfig {
        ignored_app_ids: Vec::new(),
        unknown_source: UnknownSourcePolicy::Skip,
    };
    assert!(!should_capture(None, &cfg));
    cfg.unknown_source = UnknownSourcePolicy::SkipIfFiltered;
    assert!(should_capture(None, &cfg));
    cfg.ignored_app_ids.push("com.example.Vault".into());
    assert!(!should_capture(None, &cfg));
    cfg.unknown_source = UnknownSourcePolicy::Allow;
    assert!(should_capture(None, &cfg));
}

#[test]
fn terminal_detection_is_conservative() {
    assert!(is_terminal("com.system76.CosmicTerm"));
    assert!(is_terminal("org.gnome.Terminal"));
    assert!(is_terminal("io.kitty"));
    assert!(!is_terminal("org.mozilla.firefox"));
    assert!(!is_terminal("org.example.Editor"));
}

#[test]
fn default_selection_prefers_newest_recent_then_first_pinned() {
    assert_eq!(default_selection(&[]), None);
    let items = vec![
        summary(1, true),
        summary(2, true),
        summary(3, false),
        summary(4, false),
    ];
    assert_eq!(default_selection(&items), Some(3));
    let only_pinned = vec![summary(1, true), summary(2, true)];
    assert_eq!(default_selection(&only_pinned), Some(1));
}

#[test]
fn arrow_navigation_traverses_both_sections_without_wrapping() {
    let items = vec![summary(1, true), summary(2, false), summary(3, false)];
    assert_eq!(move_selection(&items, None, 1), Some(1));
    assert_eq!(move_selection(&items, None, -1), Some(3));
    assert_eq!(move_selection(&items, Some(1), 1), Some(2));
    assert_eq!(move_selection(&items, Some(2), 1), Some(3));
    assert_eq!(move_selection(&items, Some(3), 1), Some(3));
    assert_eq!(move_selection(&items, Some(1), -1), Some(1));
    assert_eq!(move_selection(&items, Some(3), -1), Some(2));
    assert_eq!(move_selection(&[], Some(9), 1), None);
}

#[test]
fn delete_selects_nearest_neighbour() {
    let items = vec![
        summary(1, true),
        summary(2, false),
        summary(3, false),
        summary(4, false),
    ];
    assert_eq!(selection_after_delete(&items, Some(3), 3), Some(4));
    assert_eq!(selection_after_delete(&items, Some(3), 2), Some(3));
    assert_eq!(selection_after_delete(&items, Some(4), 4), Some(3));
    assert_eq!(selection_after_delete(&items, Some(2), 1), Some(2));
    assert_eq!(
        selection_after_delete(&[summary(7, false)], Some(7), 7),
        None
    );
}
