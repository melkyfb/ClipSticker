//! Posicionamento adaptável do painel (RFC §05).

use crate::types::{Anchor, PanelPlacement, Rect, Size};

fn clamp(v: i32, lo: i32, hi: i32) -> i32 {
    v.clamp(lo, hi.max(lo))
}

fn overlaps(a_x: i32, a_y: i32, a_w: i32, a_h: i32, b: &Rect) -> bool {
    let bx = b.x;
    let by = b.y;
    let bw = b.width as i32;
    let bh = b.height as i32;
    a_x < bx + bw && a_x + a_w > bx && a_y < by + bh && a_y + a_h > by
}

/// Calcula a posição do painel dentro da área útil `output`.
/// Ordem: abaixo → acima → lateral com mais espaço → sobreposição parcial.
pub fn compute_panel_position(
    output: Rect,
    margin: i32,
    offset_y: i32,
    anchor: Option<Anchor>,
    panel: Size,
) -> PanelPlacement {
    let w_area = output.width as i32;
    let h_area = output.height as i32;
    let m = if w_area < 400 || h_area < 300 {
        margin.min(4)
    } else {
        margin.max(0)
    };
    let max_w = (w_area - 2 * m).max(1);
    let max_h = (h_area - 2 * m).max(1);
    let w = panel.width.clamp(1, max_w);
    let h = panel.height.clamp(1, max_h);

    let anchor = anchor.filter(|a| match (&a.monitor, &output.monitor) {
        (Some(am), Some(om)) => am == om,
        _ => true,
    });

    let Some(anchor) = anchor else {
        let x = m + (max_w - w) / 2;
        let y = m + (max_h - h) / 2;
        return PanelPlacement {
            x,
            y,
            width: w,
            height: h,
            overlaps_anchor: false,
        };
    };

    let a = anchor.rect;
    let left = clamp(a.x, m, w_area - w - m);
    let below = a.y + a.height as i32 + offset_y.max(0);
    let above = a.y - h - 12;

    if below >= m && below + h <= h_area - m {
        return PanelPlacement {
            x: left,
            y: below,
            width: w,
            height: h,
            overlaps_anchor: false,
        };
    }
    if above >= m && above + h <= h_area - m {
        return PanelPlacement {
            x: left,
            y: above,
            width: w,
            height: h,
            overlaps_anchor: false,
        };
    }

    let a_right = a.x + a.width as i32;
    let space_right = w_area - m - a_right;
    let space_left = a.x - m;
    let side_x = if space_right >= space_left {
        clamp(a_right + 12, m, w_area - w - m)
    } else {
        clamp(a.x - w - 12, m, w_area - w - m)
    };
    let side_y = clamp(a.y - (h - a.height as i32) / 2, m, h_area - h - m);
    let overlapping = overlaps(side_x, side_y, w, h, &a);
    PanelPlacement {
        x: side_x,
        y: side_y,
        width: w,
        height: h,
        overlaps_anchor: overlapping,
    }
}
