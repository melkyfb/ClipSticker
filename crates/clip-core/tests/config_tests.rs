use clip_core::config::{default_config, load_config, parse_config};
use clip_core::types::{AnchorMode, PasteMode, Theme, UnknownSourcePolicy};
use std::path::PathBuf;

const EXAMPLE: &str = include_str!("../../../docs/config.example.toml");

#[test]
fn defaults_match_appendix_b() {
    let cfg = parse_config(EXAMPLE).unwrap();
    assert_eq!(cfg.history.max_recent, 30);
    assert_eq!(cfg.history.max_text_bytes, 1_048_576);
    assert_eq!(cfg.history.max_png_bytes, 10_485_760);
    assert_eq!(cfg.history.max_pixels, 16_000_000);
    assert_eq!(cfg.ui.theme, Theme::System);
    assert_eq!(cfg.ui.anchor, AnchorMode::Auto);
    assert_eq!(cfg.ui.offset_y, 24);
    assert_eq!(cfg.ui.margin, 12);
    assert_eq!(cfg.shortcut.provider, "desktop");
    assert_eq!(cfg.shortcut.binding, "Super+V");
    assert_eq!(cfg.paste.mode, PasteMode::Copy);
    assert_eq!(cfg.paste.terminal_binding, "Ctrl+Shift+V");
    assert!(cfg.privacy.ignored_app_ids.is_empty());
    assert_eq!(
        cfg.privacy.unknown_source,
        UnknownSourcePolicy::SkipIfFiltered
    );
}

#[test]
fn load_config_missing_file_uses_defaults() {
    let path = PathBuf::from(format!(
        "/tmp/opencode/clipsticker-missing-{}-{}.toml",
        std::process::id(),
        "load_defaults"
    ));
    let _ = std::fs::remove_file(&path);
    let cfg = load_config(&path).unwrap();
    assert_eq!(cfg.history.max_recent, default_config().history.max_recent);
}

#[test]
fn max_recent_zero_is_rejected_with_key() {
    let err = parse_config("[history]\nmax_recent = 0\n").unwrap_err();
    assert!(err.to_string().contains("history.max_recent"), "{err}");
}

#[test]
fn invalid_theme_is_rejected_with_key() {
    let err = parse_config("[ui]\ntheme = \"neon\"\n").unwrap_err();
    assert!(err.to_string().contains("ui.theme"), "{err}");
}

#[test]
fn invalid_unknown_source_is_rejected_with_key() {
    let err = parse_config("[privacy]\nunknown_source = \"maybe\"\n").unwrap_err();
    assert!(err.to_string().contains("privacy.unknown_source"), "{err}");
}

#[test]
fn unknown_keys_are_rejected_with_key() {
    let err = parse_config("[privacy]\ncollect_telemetry = true\n").unwrap_err();
    assert!(err.to_string().contains("collect_telemetry"), "{err}");
}

#[test]
fn negative_margin_is_rejected_with_key() {
    let err = parse_config("[ui]\nmargin = -1\n").unwrap_err();
    assert!(err.to_string().contains("ui.margin"), "{err}");
}

#[test]
fn invalid_paste_mode_is_rejected_with_key() {
    let err = parse_config("[paste]\nmode = \"always\"\n").unwrap_err();
    assert!(err.to_string().contains("paste.mode"), "{err}");
}
