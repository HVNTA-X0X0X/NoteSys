//! Flowchart connectors in the manner of draw.io: a connector is an ordinary polyline shape whose
//! two ends can be attached to the sides of other shapes. Attached ends follow their shapes when
//! those are moved or resized, and the path is re-routed around the other shapes on the page
//! (elbow style), drawn straight, or as a curve.
//!
//! Coordinates are page millimetres. The routing is pure geometry and has no UI in it.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::document::Page;
use super::ink::{RgbaColor, ShapeKind, VectorShape};

pub type P = (f32, f32);

/// A side of a shape's bounding box; connectors attach to its midpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    /// The way a connector leaves a shape through this side.
    pub fn dir(self) -> P {
        match self {
            Side::Top => (0.0, -1.0),
            Side::Right => (1.0, 0.0),
            Side::Bottom => (0.0, 1.0),
            Side::Left => (-1.0, 0.0),
        }
    }

    fn horizontal(self) -> bool {
        matches!(self, Side::Left | Side::Right)
    }
}

/// One connector end glued to a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attach {
    pub shape: Uuid,
    pub side: Side,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Route {
    /// Right-angled, going around the shapes in the way.
    #[default]
    Elbow,
    Straight,
    Curved,
}

/// How a connector is attached; the connector itself is the [`VectorShape`] with `shape_id`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConnLink {
    pub shape_id: Uuid,
    pub from: Option<Attach>,
    pub to: Option<Attach>,
    #[serde(default)]
    pub route: Route,
    /// What the last routing was computed from; routing is skipped while it is unchanged.
    #[serde(skip)]
    pub sig: u64,
}

/// Axis-aligned rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct R {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl R {
    fn inflate(self, d: f32) -> R {
        R { x0: self.x0 - d, y0: self.y0 - d, x1: self.x1 + d, y1: self.y1 + d }
    }
    fn contains(self, p: P) -> bool {
        p.0 >= self.x0 && p.0 <= self.x1 && p.1 >= self.y0 && p.1 <= self.y1
    }
    fn area(self) -> f32 {
        (self.x1 - self.x0) * (self.y1 - self.y0)
    }
}

/// A connector end as the router sees it: where it is and which way it leaves.
#[derive(Clone, Copy, Debug)]
pub struct End {
    pub pos: P,
    pub dir: Option<Side>,
}

/// Can a connector be glued to this kind of shape?
pub fn attachable(kind: ShapeKind) -> bool {
    !matches!(kind, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::DoubleArrow | ShapeKind::Arc) && !is_connector(kind)
}

pub fn is_connector(kind: ShapeKind) -> bool {
    matches!(kind, ShapeKind::Connector | ShapeKind::ConnectorBoth | ShapeKind::ConnectorPlain)
}

/// The kind that draws `heads` arrowheads: 0 none, 1 at the end, 2 at both ends.
pub fn kind_for_heads(heads: u8) -> ShapeKind {
    match heads {
        0 => ShapeKind::ConnectorPlain,
        2 => ShapeKind::ConnectorBoth,
        _ => ShapeKind::Connector,
    }
}

pub fn rect_of(s: &VectorShape) -> Option<R> {
    let first = *s.points.first()?;
    let mut r = R { x0: first.0, y0: first.1, x1: first.0, y1: first.1 };
    for p in &s.points {
        r.x0 = r.x0.min(p.0);
        r.y0 = r.y0.min(p.1);
        r.x1 = r.x1.max(p.0);
        r.y1 = r.y1.max(p.1);
    }
    Some(r)
}

pub fn side_point(r: R, side: Side) -> P {
    let (cx, cy) = ((r.x0 + r.x1) * 0.5, (r.y0 + r.y1) * 0.5);
    match side {
        Side::Top => (cx, r.y0),
        Side::Right => (r.x1, cy),
        Side::Bottom => (cx, r.y1),
        Side::Left => (r.x0, cy),
    }
}

fn dist(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The shape (topmost first) whose bounding box `p` is in or within `radius` of, with the side
/// whose midpoint is closest, and that midpoint.
pub fn nearest_attach(page: &Page, p: P, radius: f32) -> Option<(Attach, P)> {
    page.shapes
        .iter()
        .rev()
        .filter(|s| attachable(s.kind))
        .filter_map(|s| rect_of(s).map(|r| (s.id, r)))
        .filter(|(_, r)| r.inflate(radius).contains(p))
        .min_by(|a, b| a.1.area().partial_cmp(&b.1.area()).unwrap_or(std::cmp::Ordering::Equal))
        .and_then(|(id, r)| {
            let (side, pos) = Side::ALL
                .iter()
                .map(|s| (*s, side_point(r, *s)))
                .min_by(|a, b| dist(a.1, p).partial_cmp(&dist(b.1, p)).unwrap_or(std::cmp::Ordering::Equal))?;
            Some((Attach { shape: id, side }, pos))
        })
}

/// Which way a free end should leave to face the other end.
fn facing(from: P, to: P) -> Side {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if dx.abs() >= dy.abs() {
        if dx >= 0.0 { Side::Right } else { Side::Left }
    } else if dy >= 0.0 {
        Side::Bottom
    } else {
        Side::Top
    }
}

fn add(p: P, d: P, k: f32) -> P {
    (p.0 + d.0 * k, p.1 + d.1 * k)
}

/// Drop repeated points and middle points of straight runs.
fn tidy(pts: Vec<P>) -> Vec<P> {
    let mut out: Vec<P> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_none_or(|q| dist(*q, p) > 1e-3) {
            out.push(p);
        }
    }
    let mut i = 1;
    while i + 1 < out.len() {
        let (a, b, c) = (out[i - 1], out[i], out[i + 1]);
        let cross = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        let same_dir = (b.0 - a.0) * (c.0 - b.0) + (b.1 - a.1) * (c.1 - b.1) > 0.0;
        if cross.abs() < 1e-3 && same_dir {
            out.remove(i);
        } else {
            i += 1;
        }
    }
    out
}

const STUB: f32 = 5.0;
const CLEARANCE: f32 = 2.5;
const BEND_COST: f32 = 8.0;
const MAX_NODES: usize = 60_000;

/// A right-angled route that leaves `a` and arrives at `b` straight out of their sides, with the
/// fewest bends, around `obstacles` (shapes whose insides it must not cross).
pub fn elbow(a: End, b: End, obstacles: &[R]) -> Vec<P> {
    let da = a.dir.unwrap_or_else(|| facing(a.pos, b.pos));
    let db = b.dir.unwrap_or_else(|| facing(b.pos, a.pos));
    let stub = STUB.min((dist(a.pos, b.pos) / 3.0).max(0.5));
    let clear = CLEARANCE.min(stub * 0.6);
    let sa = add(a.pos, da.dir(), stub);
    let sb = add(b.pos, db.dir(), stub);
    let fallback = || {
        let mid = if da.horizontal() { vec![((sa.0 + sb.0) * 0.5, sa.1), ((sa.0 + sb.0) * 0.5, sb.1)] } else { vec![(sa.0, (sa.1 + sb.1) * 0.5), (sb.0, (sa.1 + sb.1) * 0.5)] };
        let mut v = vec![a.pos, sa];
        v.extend(mid);
        v.extend([sb, b.pos]);
        tidy(v)
    };

    let blocks: Vec<R> = obstacles.iter().map(|r| r.inflate(clear)).collect();
    let mut xs = vec![sa.0, sb.0];
    let mut ys = vec![sa.1, sb.1];
    for r in &blocks {
        xs.extend([r.x0, r.x1]);
        ys.extend([r.y0, r.y1]);
    }
    let prep = |mut v: Vec<f32>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        v.dedup_by(|a, b| (*a - *b).abs() < 0.05);
        v
    };
    let (xs, ys) = (prep(xs), prep(ys));
    let (nx, ny) = (xs.len(), ys.len());
    if nx * ny > MAX_NODES {
        return fallback();
    }
    let find = |v: &[f32], t: f32| v.iter().position(|x| (*x - t).abs() < 0.06).unwrap_or(0);
    let (sx, sy) = (find(&xs, sa.0), find(&ys, sa.1));
    let (gx, gy) = (find(&xs, sb.0), find(&ys, sb.1));

    // Is the segment between two grid nodes clear of every block's inside?
    let clear_seg = |p: P, q: P| {
        let eps = 1e-3;
        blocks.iter().all(|r| {
            let (lo_x, hi_x, lo_y, hi_y) = (p.0.min(q.0), p.0.max(q.0), p.1.min(q.1), p.1.max(q.1));
            !(hi_x > r.x0 + eps && lo_x < r.x1 - eps && hi_y > r.y0 + eps && lo_y < r.y1 - eps)
        })
    };

    // State = (column, row, axis of the last move: 0 horizontal, 1 vertical).
    let id = |x: usize, y: usize, ax: u8| (x * ny + y) * 2 + ax as usize;
    let axis_of = |s: Side| if s.horizontal() { 0u8 } else { 1u8 };
    let start_axis = axis_of(da);
    let goal_axis = axis_of(db);
    let mut best = vec![f32::INFINITY; nx * ny * 2];
    let mut prev: Vec<usize> = vec![usize::MAX; nx * ny * 2];
    let mut heap: BinaryHeap<(Reverse<u32>, usize)> = BinaryHeap::new();
    let h = |x: usize, y: usize| (xs[x] - xs[gx]).abs() + (ys[y] - ys[gy]).abs();
    let key = |f: f32| Reverse(f.max(0.0).to_bits());
    let s0 = id(sx, sy, start_axis);
    best[s0] = 0.0;
    heap.push((key(h(sx, sy)), s0));
    let mut goal_state = None;
    while let Some((_, s)) = heap.pop() {
        let (ax, node) = ((s % 2) as u8, s / 2);
        let (x, y) = (node / ny, node % ny);
        let g = best[s];
        if x == gx && y == gy {
            if ax == goal_axis {
                goal_state = Some(s);
                break;
            }
            // Arriving along the wrong axis costs one more bend at the very end.
            let t = id(x, y, goal_axis);
            if g + BEND_COST < best[t] {
                best[t] = g + BEND_COST;
                prev[t] = s;
                heap.push((key(g + BEND_COST), t));
            }
            continue;
        }
        let here = (xs[x], ys[y]);
        let mut moves = [(0usize, 0usize, 0u8); 4];
        let mut n_moves = 0usize;
        if x > 0 {
            moves[n_moves] = (x - 1, y, 0);
            n_moves += 1;
        }
        if x + 1 < nx {
            moves[n_moves] = (x + 1, y, 0);
            n_moves += 1;
        }
        if y > 0 {
            moves[n_moves] = (x, y - 1, 1);
            n_moves += 1;
        }
        if y + 1 < ny {
            moves[n_moves] = (x, y + 1, 1);
            n_moves += 1;
        }
        for &(mx, my, nax) in &moves[..n_moves] {
            let there = (xs[mx], ys[my]);
            if !clear_seg(here, there) {
                continue;
            }
            let cost = g + dist(here, there) + if nax != ax { BEND_COST } else { 0.0 };
            let t = id(mx, my, nax);
            if cost < best[t] {
                best[t] = cost;
                prev[t] = s;
                heap.push((key(cost + h(mx, my)), t));
            }
        }
    }
    let Some(mut s) = goal_state else { return fallback() };
    let mut nodes = Vec::new();
    loop {
        let node = s / 2;
        nodes.push((xs[node / ny], ys[node % ny]));
        if prev[s] == usize::MAX {
            break;
        }
        s = prev[s];
    }
    nodes.reverse();
    let mut v = vec![a.pos];
    v.extend(nodes);
    v.push(b.pos);
    tidy(v)
}

/// A smooth S-shaped curve between the two ends, sampled as a polyline.
pub fn curve(a: End, b: End) -> Vec<P> {
    let da = a.dir.unwrap_or_else(|| facing(a.pos, b.pos));
    let db = b.dir.unwrap_or_else(|| facing(b.pos, a.pos));
    let k = (dist(a.pos, b.pos) * 0.45).max(8.0);
    let (c1, c2) = (add(a.pos, da.dir(), k), add(b.pos, db.dir(), k));
    let n = 28;
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let w = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            (w.0 * a.pos.0 + w.1 * c1.0 + w.2 * c2.0 + w.3 * b.pos.0, w.0 * a.pos.1 + w.1 * c1.1 + w.2 * c2.1 + w.3 * b.pos.1)
        })
        .collect()
}

pub fn route(style: Route, a: End, b: End, obstacles: &[R]) -> Vec<P> {
    match style {
        Route::Straight => tidy(vec![a.pos, b.pos]),
        Route::Curved => curve(a, b),
        Route::Elbow => elbow(a, b, obstacles),
    }
}

/// The shapes a connector between `a` and `b` has to go around, from `rects`.
fn local_obstacles(rects: &[(Uuid, R)], a: P, b: P) -> Vec<R> {
    let zone = R { x0: a.0.min(b.0), y0: a.1.min(b.1), x1: a.0.max(b.0), y1: a.1.max(b.1) }.inflate(40.0);
    rects.iter().map(|(_, r)| *r).filter(|r| r.x1 >= zone.x0 && r.x0 <= zone.x1 && r.y1 >= zone.y0 && r.y0 <= zone.y1).collect()
}

fn signature(a: End, b: End, style: Route, obstacles: &[R]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let q = |v: f32| (v * 100.0).round() as i64;
    for e in [a, b] {
        (q(e.pos.0), q(e.pos.1), e.dir.map(|d| d as u8)).hash(&mut h);
    }
    (style as u8).hash(&mut h);
    for r in obstacles {
        (q(r.x0), q(r.y0), q(r.x1), q(r.y1)).hash(&mut h);
    }
    h.finish() | 1
}

/// Where an attachment is now: the side midpoint of its shape, or `None` when the shape is gone.
fn resolve(at: &mut Option<Attach>, fallback: P, rects: &[(Uuid, R)]) -> End {
    if let Some(a) = *at {
        if let Some((_, r)) = rects.iter().find(|(id, _)| *id == a.shape) {
            return End { pos: side_point(*r, a.side), dir: Some(a.side) };
        }
        *at = None;
    }
    End { pos: fallback, dir: None }
}

fn rects_of(page: &Page) -> Vec<(Uuid, R)> {
    page.shapes.iter().filter(|s| attachable(s.kind)).filter_map(|s| rect_of(s).map(|r| (s.id, r))).collect()
}

/// Re-route every connector on the page whose shapes moved. Returns true when a path changed.
pub fn reroute_page(page: &mut Page) -> bool {
    if page.connector_links.is_empty() {
        return false;
    }
    let rects = rects_of(page);
    let mut changed = false;
    let mut links = std::mem::take(&mut page.connector_links);
    links.retain_mut(|link| {
        let Some(ci) = page.shapes.iter().position(|s| s.id == link.shape_id) else { return false };
        let (Some(&first), Some(&last)) = (page.shapes[ci].points.first(), page.shapes[ci].points.last()) else { return true };
        let a = resolve(&mut link.from, first, &rects);
        let b = resolve(&mut link.to, last, &rects);
        let obstacles = local_obstacles(&rects, a.pos, b.pos);
        let sig = signature(a, b, link.route, &obstacles);
        let ends_ok = dist(first, a.pos) < 0.01 && dist(last, b.pos) < 0.01;
        if sig != link.sig || !ends_ok {
            let pts = route(link.route, a, b, &obstacles);
            if pts != page.shapes[ci].points {
                page.shapes[ci].points = pts;
                changed = true;
            }
            link.sig = sig;
        }
        true
    });
    page.connector_links = links;
    changed
}

/// A new connector from `a` to `b` (page mm): ends near a shape glue to its nearest side.
/// Returns the shape and its link (the caller pushes both onto the page).
pub fn make_connector(page: &Page, a: P, b: P, style: Route, heads: u8, color: RgbaColor, width_mm: f32) -> (VectorShape, ConnLink) {
    const SNAP: f32 = 7.0;
    let from = nearest_attach(page, a, SNAP);
    let to = nearest_attach(page, b, SNAP).filter(|(at, _)| from.is_none_or(|(f, _)| f.shape != at.shape));
    let rects = rects_of(page);
    let ea = End { pos: from.map_or(a, |f| f.1), dir: from.map(|f| f.0.side) };
    let eb = End { pos: to.map_or(b, |t| t.1), dir: to.map(|t| t.0.side) };
    let obstacles = local_obstacles(&rects, ea.pos, eb.pos);
    let id = Uuid::new_v4();
    let shape = VectorShape::simple(kind_for_heads(heads), route(style, ea, eb, &obstacles), color, None, width_mm);
    let shape = VectorShape { id, ..shape };
    let link = ConnLink { shape_id: id, from: from.map(|f| f.0), to: to.map(|t| t.0), route: style, sig: 0 };
    (shape, link)
}

/// Unattached preview of the connector being dragged out (same routing, nothing stored).
pub fn preview(page: &Page, a: P, b: P, style: Route, heads: u8, color: RgbaColor, width_mm: f32) -> VectorShape {
    make_connector(page, a, b, style, heads, color, width_mm).0
}

/// Glue (or free) one end of a connector after the user dropped its handle at `pos`.
pub fn drop_end(page: &mut Page, connector: Uuid, start: bool, pos: P) {
    let hit = nearest_attach(page, pos, 7.0).map(|h| h.0);
    let other = page.connector_links.iter().find(|l| l.shape_id == connector).and_then(|l| if start { l.to } else { l.from });
    let hit = hit.filter(|h| other.is_none_or(|o| o.shape != h.shape));
    if let Some(link) = page.connector_links.iter_mut().find(|l| l.shape_id == connector) {
        if start {
            link.from = hit;
        } else {
            link.to = hit;
        }
        link.sig = 0;
    } else {
        let (from, to) = if start { (hit, None) } else { (None, hit) };
        page.connector_links.push(ConnLink { shape_id: connector, from, to, route: Route::Elbow, sig: 0 });
    }
    reroute_page(page);
}

/// Let go of one end so it follows the pointer while it is being dragged.
pub fn detach_end(page: &mut Page, connector: Uuid, start: bool) {
    if let Some(link) = page.connector_links.iter_mut().find(|l| l.shape_id == connector) {
        if start {
            link.from = None;
        } else {
            link.to = None;
        }
        link.sig = 0;
    }
}

/// Change how an existing connector is drawn.
pub fn set_style(page: &mut Page, connector: Uuid, style: Route, heads: u8) {
    if let Some(s) = page.shapes.iter_mut().find(|s| s.id == connector) {
        s.kind = kind_for_heads(heads);
    }
    match page.connector_links.iter_mut().find(|l| l.shape_id == connector) {
        Some(l) => {
            l.route = style;
            l.sig = 0;
        }
        None => page.connector_links.push(ConnLink { shape_id: connector, from: None, to: None, route: style, sig: 0 }),
    }
    reroute_page(page);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};

    fn page() -> Page {
        Notebook::new("t", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White).pages.remove(0)
    }

    fn rect_shape(p0: P, p1: P) -> VectorShape {
        VectorShape::simple(ShapeKind::Rectangle, vec![p0, p1], RgbaColor::rgb(0, 0, 0), None, 0.5)
    }

    fn orthogonal(pts: &[P]) -> bool {
        pts.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 1e-3 || (w[0].1 - w[1].1).abs() < 1e-3)
    }

    fn crosses(pts: &[P], r: R) -> bool {
        pts.windows(2).any(|w| {
            let (lo_x, hi_x, lo_y, hi_y) = (w[0].0.min(w[1].0), w[0].0.max(w[1].0), w[0].1.min(w[1].1), w[0].1.max(w[1].1));
            hi_x > r.x0 + 0.01 && lo_x < r.x1 - 0.01 && hi_y > r.y0 + 0.01 && lo_y < r.y1 - 0.01
        })
    }

    #[test]
    fn side_by_side_boxes_get_a_single_straight_run() {
        let a = End { pos: (30.0, 20.0), dir: Some(Side::Right) };
        let b = End { pos: (80.0, 20.0), dir: Some(Side::Left) };
        assert_eq!(elbow(a, b, &[]), vec![(30.0, 20.0), (80.0, 20.0)]);
    }

    #[test]
    fn offset_boxes_get_a_two_bend_elbow_with_right_angles() {
        let a = End { pos: (30.0, 20.0), dir: Some(Side::Right) };
        let b = End { pos: (80.0, 60.0), dir: Some(Side::Left) };
        let pts = elbow(a, b, &[]);
        assert_eq!(pts.len(), 4, "out, across, in: {pts:?}");
        assert!(orthogonal(&pts));
        assert_eq!(pts.first(), Some(&(30.0, 20.0)));
        assert_eq!(pts.last(), Some(&(80.0, 60.0)));
    }

    #[test]
    fn the_route_goes_around_a_shape_in_the_way() {
        let a = End { pos: (30.0, 50.0), dir: Some(Side::Right) };
        let b = End { pos: (110.0, 50.0), dir: Some(Side::Left) };
        let wall = R { x0: 55.0, y0: 30.0, x1: 85.0, y1: 70.0 };
        let pts = elbow(a, b, &[wall]);
        assert!(orthogonal(&pts), "{pts:?}");
        assert!(!crosses(&pts, wall), "route cuts through the box: {pts:?}");
        assert!(pts.len() >= 5);
    }

    #[test]
    fn a_connector_leaves_and_arrives_square_to_the_sides() {
        let a = End { pos: (50.0, 40.0), dir: Some(Side::Bottom) };
        let b = End { pos: (50.0, 100.0), dir: Some(Side::Top) };
        let pts = elbow(a, b, &[]);
        assert_eq!(pts, vec![(50.0, 40.0), (50.0, 100.0)]);
        let b = End { pos: (90.0, 100.0), dir: Some(Side::Top) };
        let pts = elbow(a, b, &[]);
        assert!(pts[1].0 == 50.0 && pts[pts.len() - 2].0 == 90.0, "leaves downward, arrives from above: {pts:?}");
    }

    #[test]
    fn attaching_picks_the_nearest_side_and_follows_the_shape() {
        let mut pg = page();
        let left = rect_shape((20.0, 40.0), (50.0, 60.0));
        let right = rect_shape((100.0, 40.0), (130.0, 60.0));
        let (lid, rid) = (left.id, right.id);
        pg.shapes.push(left);
        pg.shapes.push(right);
        let (conn, link) = make_connector(&pg, (49.0, 50.0), (101.0, 52.0), Route::Elbow, 1, RgbaColor::rgb(0, 0, 0), 0.5);
        assert_eq!(link.from, Some(Attach { shape: lid, side: Side::Right }));
        assert_eq!(link.to, Some(Attach { shape: rid, side: Side::Left }));
        assert_eq!(conn.points, vec![(50.0, 50.0), (100.0, 50.0)]);
        let cid = conn.id;
        pg.shapes.push(conn);
        pg.connector_links.push(link);

        // Move the right box down and to the right: the connector follows with a new elbow.
        pg.shapes.iter_mut().find(|s| s.id == rid).unwrap().translate(20.0, 40.0);
        assert!(reroute_page(&mut pg));
        let pts = &pg.shapes.iter().find(|s| s.id == cid).unwrap().points;
        assert_eq!(pts.first(), Some(&(50.0, 50.0)));
        assert_eq!(pts.last(), Some(&(120.0, 90.0)));
        assert!(orthogonal(pts));
        assert!(!reroute_page(&mut pg), "nothing changed, nothing re-routed");
    }

    #[test]
    fn deleting_a_shape_frees_the_connector_end_where_it_was() {
        let mut pg = page();
        let a = rect_shape((20.0, 40.0), (50.0, 60.0));
        let b = rect_shape((100.0, 40.0), (130.0, 60.0));
        let (aid, bid) = (a.id, b.id);
        pg.shapes.extend([a, b]);
        let (conn, link) = make_connector(&pg, (50.0, 50.0), (100.0, 50.0), Route::Straight, 1, RgbaColor::rgb(0, 0, 0), 0.5);
        let cid = conn.id;
        pg.shapes.push(conn);
        pg.connector_links.push(link);
        pg.shapes.retain(|s| s.id != bid);
        reroute_page(&mut pg);
        let link = &pg.connector_links[0];
        assert_eq!(link.from.map(|a| a.shape), Some(aid));
        assert!(link.to.is_none(), "the end is free now");
        assert_eq!(pg.shapes.iter().find(|s| s.id == cid).unwrap().points.last(), Some(&(100.0, 50.0)));
        // Deleting the connector drops its link.
        pg.shapes.retain(|s| s.id != cid);
        reroute_page(&mut pg);
        assert!(pg.connector_links.is_empty());
    }

    #[test]
    fn dropping_an_end_on_a_shape_glues_it_and_on_empty_paper_frees_it() {
        let mut pg = page();
        let a = rect_shape((20.0, 40.0), (50.0, 60.0));
        let b = rect_shape((100.0, 80.0), (130.0, 100.0));
        let bid = b.id;
        pg.shapes.extend([a, b]);
        let (conn, link) = make_connector(&pg, (50.0, 50.0), (75.0, 50.0), Route::Elbow, 1, RgbaColor::rgb(0, 0, 0), 0.5);
        let cid = conn.id;
        assert!(link.to.is_none());
        pg.shapes.push(conn);
        pg.connector_links.push(link);
        drop_end(&mut pg, cid, false, (99.0, 91.0));
        assert_eq!(pg.connector_links[0].to, Some(Attach { shape: bid, side: Side::Left }));
        detach_end(&mut pg, cid, false);
        drop_end(&mut pg, cid, false, (200.0, 200.0));
        assert!(pg.connector_links[0].to.is_none());
    }

    #[test]
    fn curves_start_and_end_on_the_ends_and_stay_smooth() {
        let a = End { pos: (30.0, 20.0), dir: Some(Side::Right) };
        let b = End { pos: (90.0, 70.0), dir: Some(Side::Left) };
        let c = curve(a, b);
        assert_eq!(c.first(), Some(&(30.0, 20.0)));
        let l = c.last().unwrap();
        assert!((l.0 - 90.0).abs() < 1e-3 && (l.1 - 70.0).abs() < 1e-3);
        assert!(c.len() > 20);
    }

    #[test]
    fn only_closed_shapes_take_connectors() {
        assert!(attachable(ShapeKind::Rectangle) && attachable(ShapeKind::Diamond) && attachable(ShapeKind::Polygon));
        assert!(!attachable(ShapeKind::Line) && !attachable(ShapeKind::Connector) && !attachable(ShapeKind::Arc));
        assert_eq!(kind_for_heads(0), ShapeKind::ConnectorPlain);
        assert_eq!(kind_for_heads(1), ShapeKind::Connector);
        assert_eq!(kind_for_heads(2), ShapeKind::ConnectorBoth);
    }
}
