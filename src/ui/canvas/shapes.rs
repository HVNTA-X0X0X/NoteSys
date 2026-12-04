//! Canvas submodule (split from the former canvas_view.rs).

use super::*;


pub(super) fn make_shape_from_drag(
    kind: ShapeKind,
    a: (f32, f32),
    b: (f32, f32),
    color: RgbaColor,
    filled: bool,
    width_mm: f32,
) -> VectorShape {
    let points = match kind {
        ShapeKind::Triangle => {
            let top = ((a.0 + b.0) * 0.5, a.1.min(b.1));
            let bl = (a.0.min(b.0), a.1.max(b.1));
            let br = (a.0.max(b.0), a.1.max(b.1));
            vec![top, br, bl]
        }
        ShapeKind::Circle => {
            let side = (b.0 - a.0).abs().max((b.1 - a.1).abs());
            vec![
                a,
                (
                    a.0 + side * (b.0 - a.0).signum(),
                    a.1 + side * (b.1 - a.1).signum(),
                ),
            ]
        }
        ShapeKind::Pentagon => crate::model::shapes::regular_polygon_in_box(a, b, 5),
        ShapeKind::Hexagon => crate::model::shapes::regular_polygon_in_box(a, b, 6),
        ShapeKind::Diamond => crate::model::shapes::diamond_in_box(a, b),
        ShapeKind::Parallelogram => crate::model::shapes::parallelogram_in_box(a, b),
        ShapeKind::Terminator => crate::model::shapes::terminator_in_box(a, b),
        ShapeKind::Arc => {
            // A gentle bow: the middle point sits a quarter of the chord to one side.
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let m = ((a.0 + b.0) * 0.5 - dy * 0.25, (a.1 + b.1) * 0.5 + dx * 0.25);
            vec![a, m, b]
        }
        ShapeKind::SpeechBubble => {
            let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
            vec![(x0, y0), (x1, y1), (x0 + (x1 - x0) * 0.3, y1 + (y1 - y0).max(6.0) * 0.35)]
        }
        ShapeKind::CalloutBox => {
            let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
            vec![(x0, y0), (x1, y1), (x0 - (x1 - x0).max(10.0) * 0.35, (y0 + y1) * 0.5)]
        }
        _ => vec![a, b],
    };
    // Pentagon and Hexagon are tools: what is stored is a regular polygon.
    let kind = if matches!(kind, ShapeKind::Pentagon | ShapeKind::Hexagon | ShapeKind::Diamond | ShapeKind::Parallelogram | ShapeKind::Terminator) { ShapeKind::Polygon } else { kind };
    VectorShape::simple(
        kind,
        points,
        color,
        if filled { Some(color.with_alpha(48)) } else { None },
        width_mm,
    )
}

pub(super) fn snap_to_ruler_if_close(ruler: &crate::ui::state::RulerState, x_mm: f32, y_mm: f32) -> (f32, f32) {
    let rad = ruler.angle_deg.to_radians();
    let dx = rad.cos();
    let dy = rad.sin();
    let nx = -dy;
    let ny = dx;
    // Top edge of ruler sits 10mm along -normal
    let edge_cx = ruler.center_mm.0 - nx * 10.0;
    let edge_cy = ruler.center_mm.1 - ny * 10.0;
    let rx = x_mm - edge_cx;
    let ry = y_mm - edge_cy;
    let perp_dist = (rx * nx + ry * ny).abs();
    let along = rx * dx + ry * dy;
    if perp_dist < 8.0 && along.abs() <= ruler.length_mm * 0.55 {
        (edge_cx + dx * along, edge_cy + dy * along)
    } else {
        (x_mm, y_mm)
    }
}
