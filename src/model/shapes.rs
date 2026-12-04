//! Vector shape geometry: one outline per shape that the canvas, the PDF exporter and the SVG
//! exporter all draw, plus the reshape handles and the helpers shape recognition uses.
//!
//! Coordinates are page millimetres. Curves are flattened to polylines fine enough to look
//! smooth at any zoom a notebook allows.

use super::ink::{ArrowHead, DashStyle, ShapeKind, VectorShape};

/// One drawable path of a shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub pts: Vec<(f32, f32)>,
    /// Joined back to its start.
    pub closed: bool,
    /// Receives the shape's fill colour when it has one.
    pub fill: bool,
}

const ELLIPSE_SEGMENTS: usize = 96;
const ARC_SEGMENTS_PER_RADIAN: f32 = 14.0;

fn open(pts: Vec<(f32, f32)>) -> Path {
    Path { pts, closed: false, fill: false }
}

fn closed(pts: Vec<(f32, f32)>) -> Path {
    Path { pts, closed: true, fill: true }
}

fn rect_pts(a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// Arrow-head length for a stroke of `sw` mm.
pub fn head_len(sw: f32) -> f32 {
    (sw * 5.0).clamp(2.5, 9.0)
}

pub fn arrow_head_paths(style: ArrowHead, tip: (f32, f32), from: (f32, f32), len: f32) -> Vec<Path> {
    if style == ArrowHead::None || (tip.0 - from.0).hypot(tip.1 - from.1) < 1e-4 {
        return Vec::new();
    }
    let ang = (tip.1 - from.1).atan2(tip.0 - from.0);
    let dir = (ang.cos(), ang.sin());
    let perp = (-dir.1, dir.0);
    let side = |da: f32| (tip.0 - len * (ang + da).cos(), tip.1 - len * (ang + da).sin());
    match style {
        ArrowHead::None => Vec::new(),
        ArrowHead::Open => vec![open(vec![side(-0.45), tip, side(0.45)])],
        ArrowHead::Closed => vec![closed(vec![side(-0.42), tip, side(0.42)])],
        ArrowHead::Diamond => {
            let back = (tip.0 - dir.0 * len * 1.15, tip.1 - dir.1 * len * 1.15);
            let mid = (tip.0 - dir.0 * len * 0.58, tip.1 - dir.1 * len * 0.58);
            let w = len * 0.42;
            vec![closed(vec![
                tip,
                (mid.0 + perp.0 * w, mid.1 + perp.1 * w),
                back,
                (mid.0 - perp.0 * w, mid.1 - perp.1 * w),
            ])]
        }
        ArrowHead::Circle => {
            let r = len * 0.4;
            let cx = tip.0 - dir.0 * r;
            let cy = tip.1 - dir.1 * r;
            vec![closed((0..16).map(|i| {
                let t = std::f32::consts::TAU * i as f32 / 16.0;
                (cx + r * t.cos(), cy + r * t.sin())
            }).collect())]
        }
        ArrowHead::Slash => {
            let w = len * 0.55;
            vec![open(vec![
                (tip.0 - dir.0 * w * 0.4 + perp.0 * w, tip.1 - dir.1 * w * 0.4 + perp.1 * w),
                (tip.0 + dir.0 * w * 0.4 - perp.0 * w, tip.1 + dir.1 * w * 0.4 - perp.1 * w),
            ])]
        }
    }
}

/// Scalloped revision-cloud boundary walking clockwise around rectangle `[a, b]`.
fn cloud_rect_pts(a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    let (w, h) = ((x1 - x0).max(2.0), (y1 - y0).max(2.0));
    let arc_step = (w.min(h) * 0.22).clamp(4.0, 12.0);
    let mut out = Vec::new();
    let add_edge = |p0: (f32, f32), p1: (f32, f32), out: &mut Vec<(f32, f32)>| {
        let len = (p1.0 - p0.0).hypot(p1.1 - p0.1);
        let bumps = ((len / arc_step).round() as usize).max(2);
        let (dx, dy) = ((p1.0 - p0.0) / len, (p1.1 - p0.1) / len);
        // Outward normal for clockwise rectangle walk (y down): (dy, -dx).
        let (nx, ny) = (dy, -dx);
        let radius = (len / bumps as f32) * 0.5;
        for i in 0..bumps {
            let s = i as f32 / bumps as f32;
            let e = (i + 1) as f32 / bumps as f32;
            let mx = p0.0 + (p1.0 - p0.0) * (s + e) * 0.5;
            let my = p0.1 + (p1.1 - p0.1) * (s + e) * 0.5;
            let base_ang = (-dy).atan2(-dx);
            for k in 0..6 {
                let t = k as f32 / 6.0;
                let ang = t * std::f32::consts::PI;
                let along = -ang.cos() * radius;
                let outw = ang.sin() * radius * 0.72;
                let _ = base_ang;
                out.push((mx + dx * along + nx * outw, my + dy * along + ny * outw));
            }
        }
    };
    add_edge((x0, y0), (x1, y0), &mut out);
    add_edge((x1, y0), (x1, y1), &mut out);
    add_edge((x1, y1), (x0, y1), &mut out);
    add_edge((x0, y1), (x0, y0), &mut out);
    out
}

/// Break a path into dash segments when `dash != DashStyle::Solid`.
pub fn apply_dash(pts: &[(f32, f32)], closed_path: bool, dash: DashStyle, stroke_w_mm: f32) -> Vec<Vec<(f32, f32)>> {
    let mut seq: Vec<(f32, f32)> = pts.to_vec();
    if closed_path && seq.len() >= 2 {
        seq.push(seq[0]);
    }
    if dash == DashStyle::Solid || seq.len() < 2 {
        return vec![seq];
    }
    let u = stroke_w_mm.max(0.5);
    let pattern: &[f32] = match dash {
        DashStyle::Solid => unreachable!(),
        DashStyle::Dashed => &[u * 4.5, u * 2.5],
        DashStyle::Dotted => &[u * 1.1, u * 2.2],
        DashStyle::DashDot => &[u * 5.0, u * 2.2, u * 1.1, u * 2.2],
    };
    let mut out: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur: Vec<(f32, f32)> = Vec::new();
    let mut pat_i = 0usize;
    let mut rem = pattern[0];
    let mut draw = true;
    for w in seq.windows(2) {
        let (mut x0, mut y0) = w[0];
        let (x1, y1) = w[1];
        let mut left = (x1 - x0).hypot(y1 - y0);
        if left < 1e-5 {
            continue;
        }
        let (ux, uy) = ((x1 - x0) / left, (y1 - y0) / left);
        if draw && cur.is_empty() {
            cur.push((x0, y0));
        }
        while left > 1e-5 {
            if rem <= left {
                let nx = x0 + ux * rem;
                let ny = y0 + uy * rem;
                if draw {
                    cur.push((nx, ny));
                    if cur.len() >= 2 {
                        out.push(std::mem::take(&mut cur));
                    } else {
                        cur.clear();
                    }
                }
                x0 = nx;
                y0 = ny;
                left -= rem;
                pat_i = (pat_i + 1) % pattern.len();
                rem = pattern[pat_i];
                draw = pat_i.is_multiple_of(2);
                if draw {
                    cur.push((x0, y0));
                }
            } else {
                if draw {
                    cur.push((x1, y1));
                }
                rem -= left;
                left = 0.0;
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

pub type HatchSegment = ((f32, f32), (f32, f32));

/// Generate hatch pattern line segments clipped inside `poly` bounding/interior via scanline even-odd clipping.
pub fn hatch_lines(poly: &[(f32, f32)], pattern: super::ink::HatchPattern, spacing_mm: f32) -> Vec<HatchSegment> {
    use super::ink::HatchPattern;
    if pattern == HatchPattern::None || poly.len() < 3 {
        return Vec::new();
    }
    let step = spacing_mm.max(1.5);
    let mut out = Vec::new();
    let emit_angle = |deg: f32, out: &mut Vec<HatchSegment>| {
        let rad = deg.to_radians();
        let (c, s) = (rad.cos(), rad.sin());
        let rot = |(x, y): (f32, f32)| (x * c + y * s, -x * s + y * c);
        let unrot = |(u, v): (f32, f32)| (u * c - v * s, u * s + v * c);
        let rpoly: Vec<(f32, f32)> = poly.iter().copied().map(rot).collect();
        let vmin = rpoly.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        let vmax = rpoly.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        let n = rpoly.len();
        let mut v = (vmin / step).ceil() * step;
        while v < vmax {
            let mut xs = Vec::new();
            for i in 0..n {
                let (x1, y1) = rpoly[i];
                let (x2, y2) = rpoly[(i + 1) % n];
                if (y1 <= v && y2 > v) || (y2 <= v && y1 > v) {
                    let t = (v - y1) / (y2 - y1);
                    xs.push(x1 + t * (x2 - x1));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.as_chunks::<2>().0 {
                if (pair[1] - pair[0]) > 0.3 {
                    out.push((unrot((pair[0], v)), unrot((pair[1], v))));
                }
            }
            v += step;
        }
    };
    match pattern {
        HatchPattern::None => {}
        HatchPattern::Diagonal45 => emit_angle(45.0, &mut out),
        HatchPattern::Diagonal135 => emit_angle(135.0, &mut out),
        HatchPattern::CrossHatch => {
            emit_angle(45.0, &mut out);
            emit_angle(135.0, &mut out);
        }
        HatchPattern::Horizontal => emit_angle(0.0, &mut out),
        HatchPattern::Vertical => emit_angle(90.0, &mut out),
        HatchPattern::Dots => {
            // Represent dots as tiny horizontal cross-ticks.
            let mut tmp = Vec::new();
            emit_angle(0.0, &mut tmp);
            for ((x0, y), (x1, _)) in tmp {
                let mut x = (x0 / step).ceil() * step;
                while x <= x1 {
                    out.push(((x - 0.25, y), (x + 0.25, y)));
                    x += step;
                }
            }
        }
    }
    out
}

/// The circle through three points: centre and radius, or `None` when they are collinear.
pub fn circle_through(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> Option<((f32, f32), f32)> {
    let d = 2.0 * (a.0 * (b.1 - c.1) + b.0 * (c.1 - a.1) + c.0 * (a.1 - b.1));
    if d.abs() < 1e-4 {
        return None;
    }
    let (a2, b2, c2) = (a.0 * a.0 + a.1 * a.1, b.0 * b.0 + b.1 * b.1, c.0 * c.0 + c.1 * c.1);
    let ux = (a2 * (b.1 - c.1) + b2 * (c.1 - a.1) + c2 * (a.1 - b.1)) / d;
    let uy = (a2 * (c.0 - b.0) + b2 * (a.0 - c.0) + c2 * (b.0 - a.0)) / d;
    Some(((ux, uy), ((a.0 - ux).powi(2) + (a.1 - uy).powi(2)).sqrt()))
}

/// Points along the arc from `a` through `m` to `c`.
pub fn arc_points(a: (f32, f32), m: (f32, f32), c: (f32, f32)) -> Vec<(f32, f32)> {
    let Some(((cx, cy), r)) = circle_through(a, m, c) else { return vec![a, c] };
    let ang = |p: (f32, f32)| (p.1 - cy).atan2(p.0 - cx);
    let (a0, am, a1) = (ang(a), ang(m), ang(c));
    let tau = std::f32::consts::TAU;
    // Sweep from a to c in the direction that passes through m.
    let norm = |x: f32| x.rem_euclid(tau);
    let ccw_to_m = norm(am - a0);
    let ccw_to_c = norm(a1 - a0);
    let sweep = if ccw_to_m <= ccw_to_c { ccw_to_c } else { -(tau - ccw_to_c) };
    let n = ((sweep.abs() * ARC_SEGMENTS_PER_RADIAN).ceil() as usize).clamp(4, 400);
    (0..=n)
        .map(|i| {
            let t = a0 + sweep * i as f32 / n as f32;
            (cx + r * t.cos(), cy + r * t.sin())
        })
        .collect()
}

/// A rounded rectangle with a tail pointing at `tip`, as one closed outline.
fn bubble_pts(a: (f32, f32), b: (f32, f32), tip: (f32, f32)) -> Vec<(f32, f32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    let (w, h) = (x1 - x0, y1 - y0);
    let r = (w.min(h) * 0.2).max(0.5);
    let corner = |cx: f32, cy: f32, from: f32, out: &mut Vec<(f32, f32)>| {
        for i in 0..=8 {
            let t = (from + 90.0 * i as f32 / 8.0).to_radians();
            out.push((cx + r * t.cos(), cy + r * t.sin()));
        }
    };
    let mut p = Vec::new();
    corner(x0 + r, y0 + r, 180.0, &mut p); // top-left
    corner(x1 - r, y0 + r, 270.0, &mut p); // top-right
    corner(x1 - r, y1 - r, 0.0, &mut p); // bottom-right
    // The tail leaves the bottom edge between 20% and 45% of the width (or the top when the tip is above).
    let below = tip.1 >= (y0 + y1) * 0.5;
    let (t0, t1) = (x0 + w * 0.2, x0 + w * 0.45);
    if below {
        p.push((t1.max(x0 + r), y1));
        p.push(tip);
        p.push((t0.max(x0 + r), y1));
    }
    corner(x0 + r, y1 - r, 90.0, &mut p); // bottom-left
    if !below {
        // Tail on the top edge: rebuild so the tip sits between the top corners.
        let mut q = Vec::new();
        corner(x0 + r, y0 + r, 180.0, &mut q);
        q.push((t0.max(x0 + r), y0));
        q.push(tip);
        q.push((t1.max(x0 + r), y0));
        corner(x1 - r, y0 + r, 270.0, &mut q);
        corner(x1 - r, y1 - r, 0.0, &mut q);
        corner(x0 + r, y1 - r, 90.0, &mut q);
        return q;
    }
    p
}

/// Radius of the rounded corners drawn at the bends of right-angled connectors.
const CONNECTOR_CORNER_MM: f32 = 2.5;

/// `pts` with every bend of a right-angled path rounded (other paths are returned unchanged).
fn round_corners(pts: &[(f32, f32)], radius: f32) -> Vec<(f32, f32)> {
    let square = pts.len() > 2 && pts.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 1e-3 || (w[0].1 - w[1].1).abs() < 1e-3);
    if !square {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for i in 1..pts.len() - 1 {
        let (a, b, c) = (pts[i - 1], pts[i], pts[i + 1]);
        let (la, lc) = ((b.0 - a.0).hypot(b.1 - a.1), (c.0 - b.0).hypot(c.1 - b.1));
        let r = radius.min(la * 0.5).min(lc * 0.5);
        let (ua, uc) = (((b.0 - a.0) / la, (b.1 - a.1) / la), ((c.0 - b.0) / lc, (c.1 - b.1) / lc));
        let (p1, p2) = ((b.0 - ua.0 * r, b.1 - ua.1 * r), (b.0 + uc.0 * r, b.1 + uc.1 * r));
        for k in 0..=6 {
            let t = k as f32 / 6.0;
            let u = 1.0 - t;
            out.push((u * u * p1.0 + 2.0 * u * t * b.0 + t * t * p2.0, u * u * p1.1 + 2.0 * u * t * b.1 + t * t * p2.1));
        }
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// The paths that draw `shape`.
pub fn outline(shape: &VectorShape) -> Vec<Path> {
    let pts = &shape.points;
    if pts.len() < 2 {
        return Vec::new();
    }
    let add_end_heads = |v: &mut Vec<Path>, first_from: (f32, f32), first_tip: (f32, f32), last_from: (f32, f32), last_tip: (f32, f32)| {
        let len_end = head_len(shape.stroke_width_mm).min(((last_tip.0 - last_from.0).hypot(last_tip.1 - last_from.1)) * 0.45);
        let len_start = head_len(shape.stroke_width_mm).min(((first_tip.0 - first_from.0).hypot(first_tip.1 - first_from.1)) * 0.45);
        if shape.start_arrow != ArrowHead::None {
            v.extend(arrow_head_paths(shape.start_arrow, first_tip, first_from, len_start));
        }
        if shape.end_arrow != ArrowHead::None {
            v.extend(arrow_head_paths(shape.end_arrow, last_tip, last_from, len_end));
        }
    };
    match shape.kind {
        ShapeKind::Line => {
            let mut v = vec![open(vec![pts[0], pts[1]])];
            add_end_heads(&mut v, pts[1], pts[0], pts[0], pts[1]);
            v
        }
        ShapeKind::Arrow | ShapeKind::DoubleArrow => {
            let (a, b) = (pts[0], pts[1]);
            let len = head_len(shape.stroke_width_mm).min(((a.0 - b.0).hypot(a.1 - b.1)) * 0.45);
            let mut v = vec![open(vec![a, b])];
            let end_style = if shape.end_arrow != ArrowHead::None { shape.end_arrow } else { ArrowHead::Open };
            v.extend(arrow_head_paths(end_style, b, a, len));
            if shape.kind == ShapeKind::DoubleArrow {
                let start_style = if shape.start_arrow != ArrowHead::None { shape.start_arrow } else { ArrowHead::Open };
                v.extend(arrow_head_paths(start_style, a, b, len));
            } else if shape.start_arrow != ArrowHead::None {
                v.extend(arrow_head_paths(shape.start_arrow, a, b, len));
            }
            v
        }
        ShapeKind::Connector | ShapeKind::ConnectorBoth | ShapeKind::ConnectorPlain => {
            let n = pts.len();
            let mut v = vec![open(round_corners(pts, CONNECTOR_CORNER_MM))];
            let seg = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
            if shape.kind != ShapeKind::ConnectorPlain {
                let len = head_len(shape.stroke_width_mm).min(seg(pts[n - 2], pts[n - 1]) * 0.6);
                let style = if shape.end_arrow != ArrowHead::None { shape.end_arrow } else { ArrowHead::Open };
                v.extend(arrow_head_paths(style, pts[n - 1], pts[n - 2], len));
            }
            if shape.kind == ShapeKind::ConnectorBoth {
                let len = head_len(shape.stroke_width_mm).min(seg(pts[0], pts[1]) * 0.6);
                let style = if shape.start_arrow != ArrowHead::None { shape.start_arrow } else { ArrowHead::Open };
                v.extend(arrow_head_paths(style, pts[0], pts[1], len));
            }
            v
        }
        ShapeKind::Rectangle => vec![closed(rect_pts(pts[0], pts[1]))],
        ShapeKind::CloudedRectangle => vec![closed(cloud_rect_pts(pts[0], pts[1]))],
        ShapeKind::Circle | ShapeKind::Ellipse => {
            let (cx, cy) = ((pts[0].0 + pts[1].0) * 0.5, (pts[0].1 + pts[1].1) * 0.5);
            let (rx, ry) = ((pts[1].0 - pts[0].0).abs() * 0.5, (pts[1].1 - pts[0].1).abs() * 0.5);
            vec![closed((0..ELLIPSE_SEGMENTS).map(|i| {
                let t = std::f32::consts::TAU * i as f32 / ELLIPSE_SEGMENTS as f32;
                (cx + rx * t.cos(), cy + ry * t.sin())
            }).collect())]
        }
        ShapeKind::Polyline => {
            let mut v = vec![open(pts.clone())];
            if pts.len() >= 2 {
                add_end_heads(&mut v, pts[1], pts[0], pts[pts.len() - 2], pts[pts.len() - 1]);
            }
            v
        }
        ShapeKind::Triangle | ShapeKind::Polygon | ShapeKind::Pentagon | ShapeKind::Hexagon | ShapeKind::Diamond | ShapeKind::Parallelogram | ShapeKind::Terminator => {
            if pts.len() < 3 { vec![open(pts.clone())] } else { vec![closed(pts.clone())] }
        }
        ShapeKind::Arc => {
            if pts.len() < 3 {
                vec![open(pts.clone())]
            } else {
                let arc = arc_points(pts[0], pts[1], pts[2]);
                let mut v = vec![open(arc.clone())];
                if arc.len() >= 2 {
                    add_end_heads(&mut v, arc[1], arc[0], arc[arc.len() - 2], arc[arc.len() - 1]);
                }
                v
            }
        }
        ShapeKind::SpeechBubble => {
            let tip = pts.get(2).copied().unwrap_or((pts[1].0, pts[1].1 + 8.0));
            vec![closed(bubble_pts(pts[0], pts[1], tip))]
        }
        ShapeKind::CalloutBox => {
            let (x0, x1, y0, y1) = (pts[0].0.min(pts[1].0), pts[0].0.max(pts[1].0), pts[0].1.min(pts[1].1), pts[0].1.max(pts[1].1));
            let tip = pts.get(2).copied().unwrap_or((x0 - 8.0, (y0 + y1) * 0.5));
            let anchor = (
                if tip.0 < (x0 + x1) * 0.5 { x0 } else { x1 },
                if y0 + 1.0 <= y1 - 1.0 { tip.1.clamp(y0 + 1.0, y1 - 1.0) } else { (y0 + y1) * 0.5 },
            );
            let knee = ((anchor.0 + tip.0) * 0.5, anchor.1);
            let mut v = vec![closed(rect_pts((x0, y0), (x1, y1))), open(vec![anchor, knee, tip])];
            let style = if shape.end_arrow != ArrowHead::None { shape.end_arrow } else { ArrowHead::Closed };
            let len = head_len(shape.stroke_width_mm).min(((tip.0 - knee.0).hypot(tip.1 - knee.1)) * 0.7).max(1.5);
            v.extend(arrow_head_paths(style, tip, knee, len));
            v
        }
    }
}

/// Ear-clipping triangulation of a simple polygon, as index triples. Works for concave outlines
/// (the speech bubble), unlike a convex-only fill.
pub fn triangulate(poly: &[(f32, f32)]) -> Vec<[usize; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    let area: f32 = (0..n).map(|i| poly[i].0 * poly[(i + 1) % n].1 - poly[(i + 1) % n].0 * poly[i].1).sum::<f32>() * 0.5;
    let mut idx: Vec<usize> = if area >= 0.0 { (0..n).collect() } else { (0..n).rev().collect() };
    let cross = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let inside = |p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)| cross(a, b, p) >= -1e-6 && cross(b, c, p) >= -1e-6 && cross(c, a, p) >= -1e-6;
    let mut out = Vec::with_capacity(n - 2);
    let mut guard = 0;
    while idx.len() > 3 && guard < n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for k in 0..m {
            let (i0, i1, i2) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            let (a, b, c) = (poly[i0], poly[i1], poly[i2]);
            if cross(a, b, c) <= 1e-9 {
                continue; // reflex or degenerate corner
            }
            if idx.iter().any(|&j| j != i0 && j != i1 && j != i2 && inside(poly[j], a, b, c)) {
                continue;
            }
            out.push([i0, i1, i2]);
            idx.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            // Degenerate input (all collinear): drop a vertex so the loop always ends.
            idx.remove(0);
        }
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

// ---- reshaping ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HandleRole {
    /// Moves the shape's `points[i]`.
    Vertex(usize),
    /// Midpoint of the edge from point `i` to the next: pulling it curves a line or adds a vertex.
    Mid(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Handle {
    pub pos: (f32, f32),
    pub role: HandleRole,
}

fn mid(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
}

/// The handles shown on a selected shape.
pub fn handles(shape: &VectorShape) -> Vec<Handle> {
    let p = &shape.points;
    let mut out = Vec::new();
    let v = |i: usize, out: &mut Vec<Handle>| {
        if let Some(pos) = p.get(i) {
            out.push(Handle { pos: *pos, role: HandleRole::Vertex(i) });
        }
    };
    match shape.kind {
        ShapeKind::Line | ShapeKind::Arrow | ShapeKind::DoubleArrow => {
            v(0, &mut out);
            v(1, &mut out);
            if p.len() >= 2 {
                out.push(Handle { pos: mid(p[0], p[1]), role: HandleRole::Mid(0) });
            }
        }
        ShapeKind::Arc => {
            for i in 0..3 {
                v(i, &mut out);
            }
        }
        // A connector is reshaped by its two ends; the path between them is routed.
        ShapeKind::Connector | ShapeKind::ConnectorBoth | ShapeKind::ConnectorPlain => {
            v(0, &mut out);
            if p.len() >= 2 {
                v(p.len() - 1, &mut out);
            }
        }
        ShapeKind::Rectangle | ShapeKind::CloudedRectangle | ShapeKind::Circle | ShapeKind::Ellipse | ShapeKind::SpeechBubble | ShapeKind::CalloutBox => {
            if p.len() >= 2 {
                let (x0, x1, y0, y1) = (p[0].0.min(p[1].0), p[0].0.max(p[1].0), p[0].1.min(p[1].1), p[0].1.max(p[1].1));
                // Corners first (indices into points are resolved on drag), then edge midpoints.
                for (cx, cy) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                    out.push(Handle { pos: (cx, cy), role: HandleRole::Vertex(usize::MAX) });
                }
                for (mx, my) in [((x0 + x1) * 0.5, y0), (x1, (y0 + y1) * 0.5), ((x0 + x1) * 0.5, y1), (x0, (y0 + y1) * 0.5)] {
                    out.push(Handle { pos: (mx, my), role: HandleRole::Mid(usize::MAX) });
                }
                if matches!(shape.kind, ShapeKind::SpeechBubble | ShapeKind::CalloutBox) {
                    v(2, &mut out);
                }
            }
        }
        ShapeKind::Polyline => {
            for i in 0..p.len() {
                v(i, &mut out);
            }
            for i in 0..p.len().saturating_sub(1) {
                out.push(Handle { pos: mid(p[i], p[i + 1]), role: HandleRole::Mid(i) });
            }
        }
        ShapeKind::Triangle | ShapeKind::Polygon | ShapeKind::Pentagon | ShapeKind::Hexagon | ShapeKind::Diamond | ShapeKind::Parallelogram | ShapeKind::Terminator => {
            for i in 0..p.len() {
                v(i, &mut out);
            }
            for i in 0..p.len() {
                out.push(Handle { pos: mid(p[i], p[(i + 1) % p.len()]), role: HandleRole::Mid(i) });
            }
        }
    }
    out
}

/// Start dragging a midpoint handle: a line becomes an arc through the dragged point, a polygon
/// gains a vertex. Returns the vertex handle to keep dragging, or `None` if the midpoint cannot
/// be pulled on this shape.
pub fn begin_mid_drag(shape: &mut VectorShape, i: usize) -> Option<HandleRole> {
    match shape.kind {
        ShapeKind::Line if shape.points.len() >= 2 => {
            let m = mid(shape.points[0], shape.points[1]);
            let end = shape.points[1];
            shape.kind = ShapeKind::Arc;
            shape.points = vec![shape.points[0], m, end];
            Some(HandleRole::Vertex(1))
        }
        ShapeKind::Polyline if i + 1 < shape.points.len() => {
            let m = mid(shape.points[i], shape.points[i + 1]);
            shape.points.insert(i + 1, m);
            Some(HandleRole::Vertex(i + 1))
        }
        ShapeKind::Triangle | ShapeKind::Polygon | ShapeKind::Pentagon | ShapeKind::Hexagon | ShapeKind::Diamond | ShapeKind::Parallelogram | ShapeKind::Terminator if i < shape.points.len() => {
            let n = shape.points.len();
            let m = mid(shape.points[i], shape.points[(i + 1) % n]);
            shape.points.insert(i + 1, m);
            // A triangle with a fourth vertex is a general polygon.
            shape.kind = ShapeKind::Polygon;
            Some(HandleRole::Vertex(i + 1))
        }
        _ => None,
    }
}

/// Move a handle to `to`. `lock_aspect` keeps circles and (when dragged by a corner) boxes
/// proportional.
pub fn drag_handle(shape: &mut VectorShape, handle: Handle, to: (f32, f32), lock_aspect: bool) {
    let p = &mut shape.points;
    match (shape.kind, handle.role) {
        (ShapeKind::Rectangle | ShapeKind::CloudedRectangle | ShapeKind::Circle | ShapeKind::Ellipse | ShapeKind::SpeechBubble | ShapeKind::CalloutBox, role) if p.len() >= 2 => {
            let (mut x0, mut x1, mut y0, mut y1) = (p[0].0.min(p[1].0), p[0].0.max(p[1].0), p[0].1.min(p[1].1), p[0].1.max(p[1].1));
            let (hx, hy) = handle.pos;
            let tol = 1e-3;
            let on_left = (hx - x0).abs() < tol;
            let on_right = (hx - x1).abs() < tol;
            let on_top = (hy - y0).abs() < tol;
            let on_bottom = (hy - y1).abs() < tol;
            if let HandleRole::Vertex(i) = role
                && i != usize::MAX
            {
                // The speech bubble or callout tail tip.
                if matches!(shape.kind, ShapeKind::SpeechBubble | ShapeKind::CalloutBox) && i == 2 && p.len() >= 3 {
                    p[2] = to;
                }
                return;
            }
            let corner = matches!(role, HandleRole::Vertex(_));
            let (w0, h0) = (x1 - x0, y1 - y0);
            if on_left { x0 = to.0.min(x1 - 0.5); }
            if on_right { x1 = to.0.max(x0 + 0.5); }
            if on_top { y0 = to.1.min(y1 - 0.5); }
            if on_bottom { y1 = to.1.max(y0 + 0.5); }
            let keep = lock_aspect || shape.kind == ShapeKind::Circle;
            if keep && corner && w0 > 0.0 && h0 > 0.0 {
                // Follow the larger of the two changes so the box stays proportional.
                let scale = ((x1 - x0) / w0).max((y1 - y0) / h0);
                let (nw, nh) = (w0 * scale, h0 * scale);
                if on_left { x0 = x1 - nw; }
                if on_right { x1 = x0 + nw; }
                if on_top { y0 = y1 - nh; }
                if on_bottom { y1 = y0 + nh; }
            }
            p[0] = (x0, y0);
            p[1] = (x1, y1);
        }
        (_, HandleRole::Vertex(i)) if i < p.len() => {
            p[i] = to;
        }
        _ => {}
    }
}

/// What a drag in progress is moving. Handle positions change as the shape does, so a drag
/// remembers *which* handle it holds, not where it started.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DragTarget {
    /// A shape point, by index.
    Vertex(usize),
    /// One of a box's eight handles, by position in [`handles`].
    Box(usize),
}

/// Begin dragging `handle` (index `k` in `handles(shape)`). Midpoint handles first reshape the
/// shape (a line becomes an arc, a polygon gains a vertex). `None` when nothing can be dragged.
pub fn begin_drag(shape: &mut VectorShape, k: usize) -> Option<DragTarget> {
    let h = *handles(shape).get(k)?;
    match h.role {
        HandleRole::Vertex(i) if i != usize::MAX => Some(DragTarget::Vertex(i)),
        HandleRole::Mid(i) if i != usize::MAX => match begin_mid_drag(shape, i)? {
            HandleRole::Vertex(v) => Some(DragTarget::Vertex(v)),
            HandleRole::Mid(_) => None,
        },
        _ => Some(DragTarget::Box(k)),
    }
}

/// Move the held handle to `to` (page mm). With `shift`, boxes keep their proportions and line
/// or arrow ends snap to 15 degree steps around the other end.
pub fn apply_drag(shape: &mut VectorShape, target: DragTarget, to: (f32, f32), shift: bool) {
    match target {
        DragTarget::Vertex(i) => {
            let mut to = to;
            let straight = matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::DoubleArrow);
            if shift && straight && shape.points.len() == 2 {
                let other = shape.points[1 - i.min(1)];
                let (dx, dy) = (to.0 - other.0, to.1 - other.1);
                let len = dx.hypot(dy);
                let a = snap_angle(dy.atan2(dx), 15.0, true);
                to = (other.0 + len * a.cos(), other.1 + len * a.sin());
            }
            if let Some(h) = shape.points.get(i).copied() {
                drag_handle(shape, Handle { pos: h, role: HandleRole::Vertex(i) }, to, false);
            }
        }
        DragTarget::Box(k) => {
            if let Some(h) = handles(shape).get(k).copied() {
                drag_handle(shape, h, to, shift);
            }
        }
    }
}

/// Snap `angle_rad` to the nearest multiple of `step_deg` when `enabled`.
pub fn snap_angle(angle_rad: f32, step_deg: f32, enabled: bool) -> f32 {
    if !enabled || step_deg <= 0.0 {
        return angle_rad;
    }
    let s = step_deg.to_radians();
    (angle_rad / s).round() * s
}

// ---- recognition helpers -----------------------------------------------------------------------

/// A regular `n`-gon inscribed in the box `a`-`b` (upright, one vertex at the top).
/// Flowchart decision: a diamond filling the box.
pub fn diamond_in_box(a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    let (cx, cy) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    vec![(cx, y0), (x1, cy), (cx, y1), (x0, cy)]
}

/// Flowchart data: a parallelogram leaning right by a fifth of its width.
pub fn parallelogram_in_box(a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    let k = (x1 - x0) * 0.2;
    vec![(x0 + k, y0), (x1, y0), (x1 - k, y1), (x0, y1)]
}

/// Flowchart start/end: a rounded "stadium" (half-circle ends) filling the box.
pub fn terminator_in_box(a: (f32, f32), b: (f32, f32)) -> Vec<(f32, f32)> {
    let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
    let r = ((y1 - y0) * 0.5).min((x1 - x0) * 0.5);
    let cy = (y0 + y1) * 0.5;
    let mut pts = Vec::new();
    let n = 10;
    for i in 0..=n {
        let t = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / n as f32;
        pts.push((x1 - r + r * t.cos(), cy + r * t.sin()));
    }
    for i in 0..=n {
        let t = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / n as f32;
        pts.push((x0 + r + r * t.cos(), cy + r * t.sin()));
    }
    pts
}

pub fn regular_polygon_in_box(a: (f32, f32), b: (f32, f32), n: usize) -> Vec<(f32, f32)> {
    let (cx, cy) = ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
    let (rx, ry) = ((b.0 - a.0).abs() * 0.5, (b.1 - a.1).abs() * 0.5);
    (0..n)
        .map(|i| {
            let t = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * i as f32 / n as f32;
            (cx + rx * t.cos(), cy + ry * t.sin())
        })
        .collect()
}

/// A regular `n`-gon replacing a hand-drawn polygon, or `None` when the drawing is too uneven to
/// be meant as regular. The orientation follows the drawing, snapped upright when close to it.
pub fn regularize_polygon(pts: &[(f32, f32)]) -> Option<Vec<(f32, f32)>> {
    let n = pts.len();
    if !(5..=8).contains(&n) {
        return None;
    }
    let (cx, cy) = (pts.iter().map(|p| p.0).sum::<f32>() / n as f32, pts.iter().map(|p| p.1).sum::<f32>() / n as f32);
    let radii: Vec<f32> = pts.iter().map(|p| (p.0 - cx).hypot(p.1 - cy)).collect();
    let r = radii.iter().sum::<f32>() / n as f32;
    if r < 1.0 || radii.iter().any(|x| (x - r).abs() / r > 0.3) {
        return None;
    }
    // Vertices must also be spread around the centre, not bunched on one side.
    let mut angles: Vec<f32> = pts.iter().map(|p| (p.1 - cy).atan2(p.0 - cx)).collect();
    angles.sort_by(|a, b| a.total_cmp(b));
    let tau = std::f32::consts::TAU;
    let step = tau / n as f32;
    for i in 0..n {
        let gap = if i + 1 < n { angles[i + 1] - angles[i] } else { angles[0] + tau - angles[i] };
        if gap < step * 0.5 || gap > step * 1.6 {
            return None;
        }
    }
    // Orientation: the drawn vertex nearest "up" decides the rotation; snap to upright within 12 degrees.
    let up = -std::f32::consts::FRAC_PI_2;
    let mut a0 = angles.iter().copied().min_by(|a, b| (a - up).abs().total_cmp(&(b - up).abs()))?;
    if (a0 - up).abs() < 12.0_f32.to_radians() {
        a0 = up;
    }
    Some((0..n).map(|i| (cx + r * (a0 + step * i as f32).cos(), cy + r * (a0 + step * i as f32).sin())).collect())
}

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-9 { 0.0 } else { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) };
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

/// Mean distance from `pts` to the closed polygon `poly`.
fn polygon_fit_error(pts: &[(f32, f32)], poly: &[(f32, f32)]) -> f32 {
    let n = poly.len();
    pts.iter().map(|p| (0..n).map(|i| dist_to_segment(*p, poly[i], poly[(i + 1) % n])).fold(f32::MAX, f32::min)).sum::<f32>() / pts.len() as f32
}

/// Fit a regular 5- to 8-gon to a closed stroke. Tries every side count over orientation and
/// size and keeps the best; refuses unless the stroke follows that polygon's straight edges
/// closely (so a circle, whose best 8-gon is visibly bowed, is left to the circle recogniser).
pub fn fit_regular_polygon(pts: &[(f32, f32)]) -> Option<Vec<(f32, f32)>> {
    if pts.len() < 8 {
        return None;
    }
    // Centre: the mean of sample midpoints weighted by segment length, so uneven sampling
    // speed does not drag it toward slowly drawn corners.
    let (mut sx, mut sy, mut total) = (0.0_f32, 0.0_f32, 0.0_f32);
    for w in pts.windows(2) {
        let l = (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1);
        sx += (w[0].0 + w[1].0) * 0.5 * l;
        sy += (w[0].1 + w[1].1) * 0.5 * l;
        total += l;
    }
    if total < 4.0 {
        return None;
    }
    let (cx, cy) = (sx / total, sy / total);
    let mean_r = pts.iter().map(|p| (p.0 - cx).hypot(p.1 - cy)).sum::<f32>() / pts.len() as f32;
    if mean_r < 2.0 {
        return None;
    }
    let tau = std::f32::consts::TAU;
    let build = |n: usize, r: f32, a0: f32| -> Vec<(f32, f32)> { (0..n).map(|i| (cx + r * (a0 + tau * i as f32 / n as f32).cos(), cy + r * (a0 + tau * i as f32 / n as f32).sin())).collect() };
    // More sides look more like a circle, so they must fit tighter to be believed. Measured on
    // a circle, the best-fit errors are 0.041, 0.031, 0.024 and 0.020 of the radius for 5 to 8
    // sides; a hand-drawn polygon with 1.6% wobble fits at about 0.011. Limits sit between.
    let limit = |n: usize| match n { 5 | 6 => 0.021, 7 => 0.017, _ => 0.015 };
    let mut best: Option<(f32, usize, f32, f32)> = None; // (relative error, n, r, a0)
    for n in 5..=8usize {
        let period = tau / n as f32;
        let steps = 48;
        let mut local: Option<(f32, f32, f32)> = None; // (error, r, a0)
        for k in 0..steps {
            let a0 = period * k as f32 / steps as f32;
            for si in 0..13 {
                let r = mean_r * (0.95 + 0.0625 * si as f32 * 0.5);
                let e = polygon_fit_error(pts, &build(n, r, a0));
                if local.is_none_or(|l| e < l.0) {
                    local = Some((e, r, a0));
                }
            }
        }
        if let Some((e, r, a0)) = local {
            let rel = e / r;
            if rel <= limit(n) && best.is_none_or(|b| rel < b.0) {
                best = Some((rel, n, r, a0));
            }
        }
    }
    let (_, n, r, a0) = best?;
    // Upright when close to it: one vertex straight up (within 12 degrees), else as drawn.
    let up = -std::f32::consts::FRAC_PI_2;
    let period = tau / n as f32;
    let off = (up - a0).rem_euclid(period);
    let off = if off > period * 0.5 { off - period } else { off };
    let a0 = if off.abs() < 12.0_f32.to_radians() { up } else { a0 };
    Some(build(n, r, a0))
}

/// Least-squares circle through `pts` (Kasa fit): centre, radius and rms error.
pub fn fit_circle(pts: &[(f32, f32)]) -> Option<((f32, f32), f32, f32)> {
    let n = pts.len() as f64;
    if pts.len() < 3 {
        return None;
    }
    let (mx, my) = (pts.iter().map(|p| p.0 as f64).sum::<f64>() / n, pts.iter().map(|p| p.1 as f64).sum::<f64>() / n);
    let (mut suu, mut suv, mut svv, mut suuu, mut svvv, mut suvv, mut svuu) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for p in pts {
        let (u, v) = (p.0 as f64 - mx, p.1 as f64 - my);
        suu += u * u;
        suv += u * v;
        svv += v * v;
        suuu += u * u * u;
        svvv += v * v * v;
        suvv += u * v * v;
        svuu += v * u * u;
    }
    let det = suu * svv - suv * suv;
    if det.abs() < 1e-9 {
        return None;
    }
    let uc = (svv * (suuu + suvv) * 0.5 - suv * (svvv + svuu) * 0.5) / det;
    let vc = (suu * (svvv + svuu) * 0.5 - suv * (suuu + suvv) * 0.5) / det;
    let r = (uc * uc + vc * vc + (suu + svv) / n).sqrt();
    let (cx, cy) = (uc + mx, vc + my);
    let rms = (pts.iter().map(|p| (((p.0 as f64 - cx).hypot(p.1 as f64 - cy)) - r).powi(2)).sum::<f64>() / n).sqrt();
    Some(((cx as f32, cy as f32), r as f32, rms as f32))
}

/// An open stroke that is a clean circular arc: its start, a middle point and its end. Needs a
/// sweep between 35 and 320 degrees and a tight fit.
pub fn recognize_arc(pts: &[(f32, f32)]) -> Option<[(f32, f32); 3]> {
    if pts.len() < 6 {
        return None;
    }
    let ((cx, cy), r, rms) = fit_circle(pts)?;
    if r < 2.0 || rms / r > 0.05 {
        return None;
    }
    // Total turning angle around the fitted centre, walking the samples in order.
    let mut sweep = 0.0_f32;
    let mut prev = (pts[0].1 - cy).atan2(pts[0].0 - cx);
    for p in &pts[1..] {
        let a = (p.1 - cy).atan2(p.0 - cx);
        let mut d = a - prev;
        while d > std::f32::consts::PI { d -= std::f32::consts::TAU; }
        while d < -std::f32::consts::PI { d += std::f32::consts::TAU; }
        sweep += d;
        prev = a;
    }
    let deg = sweep.abs().to_degrees();
    if !(35.0..=320.0).contains(&deg) {
        return None;
    }
    let a0 = (pts[0].1 - cy).atan2(pts[0].0 - cx);
    let on = |t: f32| (cx + r * t.cos(), cy + r * t.sin());
    Some([on(a0), on(a0 + sweep * 0.5), on(a0 + sweep)])
}

#[cfg(test)]
mod tests {
    use super::*;
    

    fn shape(kind: ShapeKind, points: &[(f32, f32)]) -> VectorShape {
        VectorShape::simple(kind, points.to_vec(), super::super::ink::RgbaColor::rgb(0, 0, 0), None, 0.5)
    }

    fn bounds(paths: &[Path]) -> ((f32, f32), (f32, f32)) {
        let all: Vec<_> = paths.iter().flat_map(|p| p.pts.iter()).collect();
        (
            (all.iter().map(|p| p.0).fold(f32::MAX, f32::min), all.iter().map(|p| p.1).fold(f32::MAX, f32::min)),
            (all.iter().map(|p| p.0).fold(f32::MIN, f32::max), all.iter().map(|p| p.1).fold(f32::MIN, f32::max)),
        )
    }

    #[test]
    fn every_kind_produces_an_outline_inside_its_control_box() {
        let cases = [
            (ShapeKind::Line, vec![(10.0, 10.0), (50.0, 30.0)]),
            (ShapeKind::Arrow, vec![(10.0, 10.0), (50.0, 30.0)]),
            (ShapeKind::DoubleArrow, vec![(10.0, 10.0), (50.0, 30.0)]),
            (ShapeKind::Rectangle, vec![(10.0, 10.0), (50.0, 30.0)]),
            (ShapeKind::Circle, vec![(10.0, 10.0), (40.0, 40.0)]),
            (ShapeKind::Ellipse, vec![(10.0, 10.0), (50.0, 30.0)]),
            (ShapeKind::Triangle, vec![(30.0, 10.0), (50.0, 40.0), (10.0, 40.0)]),
            (ShapeKind::Polygon, vec![(10.0, 10.0), (40.0, 10.0), (50.0, 30.0), (25.0, 45.0), (5.0, 30.0)]),
            (ShapeKind::Arc, vec![(10.0, 30.0), (30.0, 10.0), (50.0, 30.0)]),
            (ShapeKind::SpeechBubble, vec![(10.0, 10.0), (60.0, 35.0), (22.0, 50.0)]),
        ];
        for (kind, pts) in cases {
            let paths = outline(&shape(kind, &pts));
            assert!(!paths.is_empty(), "{kind:?} draws something");
            let ((x0, y0), (x1, y1)) = bounds(&paths);
            let (lo, hi) = (pts.iter().map(|p| p.0).fold(f32::MAX, f32::min), pts.iter().map(|p| p.0).fold(f32::MIN, f32::max));
            assert!(x0 >= lo - 12.0 && x1 <= hi + 12.0, "{kind:?} x range {x0}..{x1}");
            assert!(y1 > y0 && x1 > x0, "{kind:?} has extent");
        }
        assert!(outline(&shape(ShapeKind::Line, &[(1.0, 1.0)])).is_empty(), "too few points draws nothing");
    }

    #[test]
    fn arrows_have_one_or_two_heads_and_a_shaft() {
        let n = |k| outline(&shape(k, &[(0.0, 0.0), (40.0, 0.0)])).len();
        assert_eq!((n(ShapeKind::Line), n(ShapeKind::Arrow), n(ShapeKind::DoubleArrow)), (1, 2, 3));
        // Both heads of a double arrow point outward: their tips are the endpoints.
        let d = outline(&shape(ShapeKind::DoubleArrow, &[(0.0, 0.0), (40.0, 0.0)]));
        assert_eq!(d[1].pts[1], (40.0, 0.0));
        assert_eq!(d[2].pts[1], (0.0, 0.0));
    }

    #[test]
    fn an_arc_passes_through_its_three_points_and_bulges_toward_the_middle_one() {
        let s = shape(ShapeKind::Arc, &[(0.0, 0.0), (20.0, -10.0), (40.0, 0.0)]);
        let pts = &outline(&s)[0].pts;
        assert!((pts[0].0 - 0.0).abs() < 1e-3 && (pts.last().unwrap().0 - 40.0).abs() < 1e-3);
        let top = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
        assert!((top - -10.0).abs() < 0.2, "the highest point reaches the middle handle: {top}");
        // The other way round bulges the other way.
        let down = &outline(&shape(ShapeKind::Arc, &[(0.0, 0.0), (20.0, 10.0), (40.0, 0.0)]))[0].pts;
        assert!(down.iter().map(|p| p.1).fold(f32::MIN, f32::max) > 9.8);
        // Collinear points degrade to a straight segment instead of NaNs.
        let flat = &outline(&shape(ShapeKind::Arc, &[(0.0, 0.0), (20.0, 0.0), (40.0, 0.0)]))[0].pts;
        assert!(flat.iter().all(|p| p.0.is_finite() && p.1.is_finite()));
    }

    #[test]
    fn circle_through_three_points_is_exact() {
        let ((cx, cy), r) = circle_through((10.0, 0.0), (0.0, 10.0), (-10.0, 0.0)).unwrap();
        assert!(cx.abs() < 1e-4 && cy.abs() < 1e-4 && (r - 10.0).abs() < 1e-4);
        assert!(circle_through((0.0, 0.0), (1.0, 1.0), (2.0, 2.0)).is_none());
    }

    #[test]
    fn triangulation_covers_a_concave_outline_exactly() {
        // An L shape (concave) has area 3 and needs 4 triangles.
        let l = [(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (1.0, 1.0), (1.0, 2.0), (0.0, 2.0)];
        let tris = triangulate(&l);
        assert_eq!(tris.len(), 4);
        let area: f32 = tris.iter().map(|t| { let (a, b, c) = (l[t[0]], l[t[1]], l[t[2]]); ((b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)).abs() * 0.5 }).sum();
        assert!((area - 3.0).abs() < 1e-4, "{area}");
        // Either winding works, and the speech bubble (concave at the tail) fills fully.
        let rev: Vec<_> = l.iter().rev().copied().collect();
        assert_eq!(triangulate(&rev).len(), 4);
        let bubble = &outline(&shape(ShapeKind::SpeechBubble, &[(0.0, 0.0), (40.0, 20.0), (10.0, 32.0)]))[0].pts;
        assert_eq!(triangulate(bubble).len(), bubble.len() - 2);
        assert!(triangulate(&[(0.0, 0.0), (1.0, 1.0)]).is_empty());
        let collinear = triangulate(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)]);
        let _ = collinear; // must terminate
    }

    #[test]
    fn pulling_a_lines_midpoint_curves_it_and_a_polygons_adds_a_vertex() {
        let mut line = shape(ShapeKind::Line, &[(0.0, 0.0), (40.0, 0.0)]);
        let hs = handles(&line);
        assert_eq!(hs.len(), 3);
        let HandleRole::Mid(i) = hs[2].role else { panic!() };
        let role = begin_mid_drag(&mut line, i).unwrap();
        drag_handle(&mut line, Handle { pos: (20.0, 0.0), role }, (20.0, -8.0), false);
        assert_eq!(line.kind, ShapeKind::Arc);
        assert_eq!(line.points[1], (20.0, -8.0));
        assert_eq!((line.points[0], line.points[2]), ((0.0, 0.0), (40.0, 0.0)), "the ends stay put");

        let mut tri = shape(ShapeKind::Triangle, &[(0.0, 0.0), (10.0, 0.0), (5.0, 8.0)]);
        let role = begin_mid_drag(&mut tri, 0).unwrap();
        assert_eq!(tri.points.len(), 4);
        assert_eq!(tri.kind, ShapeKind::Polygon);
        drag_handle(&mut tri, Handle { pos: (5.0, 0.0), role }, (5.0, -4.0), false);
        assert_eq!(tri.points[1], (5.0, -4.0));
        assert!(begin_mid_drag(&mut shape(ShapeKind::Rectangle, &[(0.0, 0.0), (1.0, 1.0)]), 0).is_none());
    }

    #[test]
    fn dragging_a_box_corner_resizes_and_a_locked_drag_keeps_proportions() {
        let mut r = shape(ShapeKind::Rectangle, &[(0.0, 0.0), (40.0, 20.0)]);
        let br = handles(&r).into_iter().find(|h| h.pos == (40.0, 20.0)).unwrap();
        drag_handle(&mut r, br, (60.0, 20.0), false);
        assert_eq!(r.points, vec![(0.0, 0.0), (60.0, 20.0)]);
        let mut r = shape(ShapeKind::Rectangle, &[(0.0, 0.0), (40.0, 20.0)]);
        drag_handle(&mut r, br, (80.0, 22.0), true);
        let (w, h) = (r.points[1].0 - r.points[0].0, r.points[1].1 - r.points[0].1);
        assert!((w / h - 2.0).abs() < 1e-3, "aspect kept: {w}x{h}");
        // An edge midpoint moves one edge only.
        let mut r = shape(ShapeKind::Rectangle, &[(0.0, 0.0), (40.0, 20.0)]);
        let right = handles(&r).into_iter().find(|h| h.pos == (40.0, 10.0)).unwrap();
        drag_handle(&mut r, right, (55.0, 99.0), false);
        assert_eq!(r.points, vec![(0.0, 0.0), (55.0, 20.0)]);
        // A box cannot be dragged inside out.
        let edge = handles(&r).into_iter().find(|h| h.pos == (55.0, 10.0)).unwrap();
        drag_handle(&mut r, edge, (-30.0, 0.0), false);
        assert!(r.points[1].0 > r.points[0].0);
        // Circles stay round when a corner is dragged.
        let mut c = shape(ShapeKind::Circle, &[(0.0, 0.0), (20.0, 20.0)]);
        let corner = handles(&c).into_iter().find(|h| h.pos == (20.0, 20.0)).unwrap();
        drag_handle(&mut c, corner, (50.0, 30.0), false);
        let (w, h) = (c.points[1].0 - c.points[0].0, c.points[1].1 - c.points[0].1);
        assert!((w - h).abs() < 1e-3);
    }

    #[test]
    fn a_drag_keeps_hold_of_its_handle_as_the_shape_changes_under_it() {
        // Dragging a box corner over many frames: each frame the corner has moved, but the drag
        // still holds the same one.
        let mut r = shape(ShapeKind::Rectangle, &[(0.0, 0.0), (40.0, 20.0)]);
        let k = handles(&r).iter().position(|h| h.pos == (40.0, 20.0)).unwrap();
        let t = begin_drag(&mut r, k).unwrap();
        for step in 1..=5 {
            apply_drag(&mut r, t, (40.0 + step as f32 * 5.0, 20.0 + step as f32 * 2.0), false);
        }
        assert_eq!(r.points, vec![(0.0, 0.0), (65.0, 30.0)]);
        // A line's midpoint turns into a curve and the same drag keeps pulling it.
        let mut l = shape(ShapeKind::Line, &[(0.0, 0.0), (40.0, 0.0)]);
        let mid_k = handles(&l).iter().position(|h| matches!(h.role, HandleRole::Mid(_))).unwrap();
        let t = begin_drag(&mut l, mid_k).unwrap();
        assert_eq!(l.kind, ShapeKind::Arc);
        apply_drag(&mut l, t, (20.0, -5.0), false);
        apply_drag(&mut l, t, (20.0, -12.0), false);
        assert_eq!(l.points[1], (20.0, -12.0));
        // Polygons gain exactly one vertex however many frames the drag lasts.
        let mut p = shape(ShapeKind::Polygon, &[(0.0, 0.0), (10.0, 0.0), (5.0, 8.0)]);
        let mid_k = handles(&p).iter().position(|h| h.role == HandleRole::Mid(1)).unwrap();
        let t = begin_drag(&mut p, mid_k).unwrap();
        for y in [2.0, 4.0, 6.0] {
            apply_drag(&mut p, t, (9.0, y), false);
        }
        assert_eq!(p.points.len(), 4);
        assert_eq!(p.points[2], (9.0, 6.0));
        // Nothing to drag at a bad index.
        assert!(begin_drag(&mut p, 99).is_none());
    }

    #[test]
    fn shift_snaps_line_ends_to_fifteen_degrees_and_keeps_box_proportions() {
        let mut l = shape(ShapeKind::Line, &[(0.0, 0.0), (30.0, 0.0)]);
        let t = begin_drag(&mut l, 1).unwrap();
        apply_drag(&mut l, t, (30.0, 9.0), true); // about 16.7 degrees
        let (dx, dy) = (l.points[1].0, l.points[1].1);
        assert!(((dy.atan2(dx)).to_degrees() - 15.0).abs() < 0.01, "{dx},{dy}");
        assert!((dx.hypot(dy) - 30.0_f32.hypot(9.0)).abs() < 0.01, "length is kept");
        // Dragging the start end snaps around the fixed far end.
        let mut l = shape(ShapeKind::Arrow, &[(0.0, 0.0), (30.0, 0.0)]);
        let t = begin_drag(&mut l, 0).unwrap();
        apply_drag(&mut l, t, (-20.0, 1.0), true);
        assert!((l.points[0].1).abs() < 0.01, "snapped back to horizontal");
        // Boxes: shift keeps the aspect ratio.
        let mut b = shape(ShapeKind::Ellipse, &[(0.0, 0.0), (40.0, 20.0)]);
        let k = handles(&b).iter().position(|h| h.pos == (40.0, 20.0)).unwrap();
        let t = begin_drag(&mut b, k).unwrap();
        apply_drag(&mut b, t, (100.0, 25.0), true);
        let (w, h) = (b.points[1].0 - b.points[0].0, b.points[1].1 - b.points[0].1);
        assert!((w / h - 2.0).abs() < 1e-3);
    }

    #[test]
    fn angles_snap_to_the_chosen_step() {
        let deg = |d: f32| d.to_radians();
        assert!((snap_angle(deg(14.0), 15.0, true) - deg(15.0)).abs() < 1e-5);
        assert!((snap_angle(deg(41.0), 45.0, true) - deg(45.0)).abs() < 1e-5);
        assert!((snap_angle(deg(100.0), 90.0, true) - deg(90.0)).abs() < 1e-5);
        assert_eq!(snap_angle(deg(33.0), 15.0, false), deg(33.0));
        assert!((snap_angle(deg(-44.0), 45.0, true) - deg(-45.0)).abs() < 1e-5);
    }

    fn polygon(n: usize, r: f32, start_deg: f32, jitter: f32) -> Vec<(f32, f32)> {
        (0..n)
            .map(|i| {
                let a = (start_deg + 360.0 * i as f32 / n as f32).to_radians();
                let j = 1.0 + jitter * (((i * 7 + 3) % 5) as f32 - 2.0) / 2.0;
                (50.0 + r * j * a.cos(), 50.0 + r * j * a.sin())
            })
            .collect()
    }

    #[test]
    fn wobbly_pentagons_and_hexagons_become_regular_and_upright() {
        for n in [5usize, 6] {
            let drawn = polygon(n, 20.0, -80.0, 0.18);
            let reg = regularize_polygon(&drawn).unwrap_or_else(|| panic!("{n}-gon accepted"));
            assert_eq!(reg.len(), n);
            let (cx, cy) = (reg.iter().map(|p| p.0).sum::<f32>() / n as f32, reg.iter().map(|p| p.1).sum::<f32>() / n as f32);
            assert!((cx - 50.0).abs() < 3.0 && (cy - 50.0).abs() < 3.0, "stays where it was drawn");
            let r0 = (reg[0].0 - cx).hypot(reg[0].1 - cy);
            for p in &reg {
                assert!(((p.0 - cx).hypot(p.1 - cy) - r0).abs() < 0.05, "equal radii");
            }
            // Within 12 degrees of upright snaps to exactly upright.
            assert!((reg[0].0 - cx).abs() < 0.05 && reg[0].1 < cy, "{n}-gon points up: {:?}", reg[0]);
        }
    }

    #[test]
    fn lopsided_polygons_are_left_alone() {
        // Four vertices on one side and one far away: not a regular pentagon.
        let uneven = [(0.0, 0.0), (10.0, 0.0), (20.0, 0.0), (30.0, 2.0), (15.0, 40.0)];
        assert!(regularize_polygon(&uneven).is_none());
        assert!(regularize_polygon(&polygon(4, 20.0, 0.0, 0.0)).is_none(), "only 5 to 8 sided");
        assert!(regularize_polygon(&polygon(5, 0.2, 0.0, 0.0)).is_none(), "tiny shapes are left alone");
    }

    #[test]
    fn clean_arcs_are_recognised_with_their_sweep_and_straight_or_circular_strokes_are_not() {
        let arc: Vec<(f32, f32)> = (0..30).map(|i| { let t = (200.0 + 120.0 * i as f32 / 29.0).to_radians(); (30.0 + 25.0 * t.cos(), 40.0 + 25.0 * t.sin()) }).collect();
        let [a, m, c] = recognize_arc(&arc).expect("a 120 degree arc");
        assert!((a.0 - arc[0].0).hypot(a.1 - arc[0].1) < 0.3 && (c.0 - arc[29].0).hypot(c.1 - arc[29].1) < 0.3);
        // The middle point lies on the circle halfway round.
        let mid_t = (260.0_f32).to_radians();
        assert!((m.0 - (30.0 + 25.0 * mid_t.cos())).hypot(m.1 - (40.0 + 25.0 * mid_t.sin())) < 0.5);
        // A near-straight stroke has too small a sweep; a full circle too large.
        let straight: Vec<(f32, f32)> = (0..20).map(|i| (i as f32 * 2.0, (i as f32 * 0.01))).collect();
        assert!(recognize_arc(&straight).is_none());
        let full: Vec<(f32, f32)> = (0..40).map(|i| { let t = (i as f32 * 9.0).to_radians(); (30.0 + 20.0 * t.cos(), 30.0 + 20.0 * t.sin()) }).collect();
        assert!(recognize_arc(&full).is_none());
        // A wobbly stroke is not an arc.
        let wobble: Vec<(f32, f32)> = (0..30).map(|i| (i as f32 * 2.0, if i % 2 == 0 { 0.0 } else { 6.0 })).collect();
        assert!(recognize_arc(&wobble).is_none());
    }

    #[test]
    fn a_stroke_is_fitted_with_the_right_number_of_sides_whatever_corner_detection_says() {
        let trace = |poly: &[(f32, f32)], wobble: f32| -> Vec<(f32, f32)> {
            let mut out = Vec::new();
            for i in 0..poly.len() {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                for k in 0..16 {
                    let t = k as f32 / 16.0;
                    let w = wobble * ((i * 16 + k) as f32 * 1.9).sin();
                    out.push((a.0 + (b.0 - a.0) * t + w, a.1 + (b.1 - a.1) * t - w));
                }
            }
            out.push(poly[0]);
            out
        };
        for n in [5usize, 6, 7, 8] {
            let ideal: Vec<(f32, f32)> = (0..n).map(|i| { let a = (-80.0 + 360.0 * i as f32 / n as f32).to_radians(); (60.0 + 25.0 * a.cos(), 60.0 + 25.0 * a.sin()) }).collect();
            let fit = fit_regular_polygon(&trace(&ideal, 0.4)).unwrap_or_else(|| panic!("{n}-gon accepted"));
            assert_eq!(fit.len(), n, "{n} sides");
            let (cx, cy) = (fit.iter().map(|p| p.0).sum::<f32>() / n as f32, fit.iter().map(|p| p.1).sum::<f32>() / n as f32);
            assert!((cx - 60.0).abs() < 1.5 && (cy - 60.0).abs() < 1.5, "centred where drawn: {cx},{cy}");
        }
        // Circles, squares and triangles are not 5-8-gons.
        let circle: Vec<(f32, f32)> = (0..=60).map(|i| { let t = (i as f32 * 6.0).to_radians(); (60.0 + 25.0 * t.cos(), 60.0 + 25.0 * t.sin()) }).collect();
        assert!(fit_regular_polygon(&circle).is_none());
        assert!(fit_regular_polygon(&trace(&[(10.0, 10.0), (70.0, 10.0), (70.0, 60.0), (10.0, 60.0)], 0.3)).is_none());
        assert!(fit_regular_polygon(&trace(&[(40.0, 10.0), (75.0, 60.0), (5.0, 60.0)], 0.3)).is_none());
        assert!(fit_regular_polygon(&[(0.0, 0.0), (1.0, 1.0)]).is_none());
    }

    #[test]
    fn circle_fit_recovers_centre_and_radius() {
        let pts: Vec<(f32, f32)> = (0..24).map(|i| { let t = (i as f32 * 15.0).to_radians(); (12.0 + 7.0 * t.cos(), -3.0 + 7.0 * t.sin()) }).collect();
        let ((cx, cy), r, rms) = fit_circle(&pts).unwrap();
        assert!((cx - 12.0).abs() < 1e-2 && (cy + 3.0).abs() < 1e-2 && (r - 7.0).abs() < 1e-2 && rms < 1e-2);
        assert!(fit_circle(&[(0.0, 0.0), (1.0, 1.0)]).is_none());
    }
}
