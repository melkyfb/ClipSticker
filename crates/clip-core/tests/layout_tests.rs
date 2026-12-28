use clip_core::layout::compute_panel_position;
use clip_core::types::{Anchor, AnchorSource, Rect, Size};

fn output() -> Rect {
    Rect {
        x: 0,
        y: 0,
        width: 1280,
        height: 720,
        monitor: Some("DP-1".into()),
    }
}

#[test]
fn rfc_example_places_panel_above_caret() {
    let anchor = Anchor {
        monitor: Some("DP-1".into()),
        rect: Rect {
            x: 1200,
            y: 650,
            width: 1,
            height: 20,
            monitor: None,
        },
        source: AnchorSource::AtSpiCaret,
    };
    let placement = compute_panel_position(
        output(),
        12,
        24,
        Some(anchor),
        Size {
            width: 360,
            height: 300,
        },
    );
    assert_eq!((placement.x, placement.y), (908, 338));
    assert_eq!((placement.width, placement.height), (360, 300));
    assert!(!placement.overlaps_anchor);
}

#[test]
fn prefers_below_when_it_fits() {
    let anchor = Anchor {
        monitor: None,
        rect: Rect {
            x: 200,
            y: 100,
            width: 1,
            height: 20,
            monitor: None,
        },
        source: AnchorSource::AtSpiCaret,
    };
    let placement = compute_panel_position(
        output(),
        12,
        24,
        Some(anchor),
        Size {
            width: 360,
            height: 300,
        },
    );
    assert_eq!((placement.x, placement.y), (200, 144));
    assert_eq!(placement.width, 360);
}

#[test]
fn falls_back_to_side_or_partial_overlap_near_edge() {
    let anchor = Anchor {
        monitor: None,
        rect: Rect {
            x: 640,
            y: 0,
            width: 1,
            height: 20,
            monitor: None,
        },
        source: AnchorSource::Pointer,
    };
    let placement = compute_panel_position(
        output(),
        12,
        24,
        Some(anchor),
        Size {
            width: 360,
            height: 300,
        },
    );
    assert!(placement.x >= 12 && placement.y >= 12);
    assert!(placement.x + placement.width <= 1268);
    assert!(placement.y + placement.height <= 708);
}

#[test]
fn ignores_anchor_on_another_monitor_and_centers() {
    let anchor = Anchor {
        monitor: Some("HDMI-1".into()),
        rect: Rect {
            x: 1200,
            y: 650,
            width: 1,
            height: 20,
            monitor: None,
        },
        source: AnchorSource::Pointer,
    };
    let placement = compute_panel_position(
        output(),
        12,
        24,
        Some(anchor),
        Size {
            width: 360,
            height: 300,
        },
    );
    assert_eq!((placement.x, placement.y), (460, 210));
    assert!(!placement.overlaps_anchor);
}

#[test]
fn clamps_panel_to_available_area_with_small_margin_on_tiny_screens() {
    let small = Rect {
        x: 0,
        y: 0,
        width: 300,
        height: 220,
        monitor: None,
    };
    let placement = compute_panel_position(
        small,
        12,
        24,
        None,
        Size {
            width: 500,
            height: 400,
        },
    );
    assert!(placement.x >= 4);
    assert!(placement.y >= 4);
    assert!(placement.x + placement.width <= 296);
    assert!(placement.y + placement.height <= 216);
}
