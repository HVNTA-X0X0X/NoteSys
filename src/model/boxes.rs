//! Geometry of rotatable boxes (text boxes): handles, resize with a fixed anchor, rotation with
//! angle snapping, and smart alignment guides. Pure functions on page millimetres.

pub type P = (f32, f32);

/// Rotate vector `v` by `deg` degrees (clockwise on screen, y down).
pub fn rot(v: P, deg: f32) -> P {
    let (s, c) = deg.to_radians().sin_cos();
    (v.0 * c - v.1 * s, v.0 * s + v.1 * c)
}

/// A box by centre, size and rotation about its centre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxGeo {
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub deg: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxHandle {
    N,
    NE,
    E,
    SE,
    S,
    SW,
    W,
    NW,
}

impl BoxHandle {
    pub const ALL: [BoxHandle; 8] = [Self::N, Self::NE, Self::E, Self::SE, Self::S, Self::SW, Self::W, Self::NW];

    /// Which sides move: (-1 left/top, 0 none, 1 right/bottom) for x and y.
    pub fn sign(self) -> (f32, f32) {
        match self {
            Self::N => (0.0, -1.0),
            Self::NE => (1.0, -1.0),
            Self::E => (1.0, 0.0),
            Self::SE => (1.0, 1.0),
            Self::S => (0.0, 1.0),
            Self::SW => (-1.0, 1.0),
            Self::W => (-1.0, 0.0),
            Self::NW => (-1.0, -1.0),
        }
    }

    pub fn is_corner(self) -> bool {
        let (x, y) = self.sign();
        x != 0.0 && y != 0.0
    }
}

impl BoxGeo {
    pub fn from_xywh(x: f32, y: f32, w: f32, h: f32, deg: f32) -> Self {
        Self { cx: x + w * 0.5, cy: y + h * 0.5, w, h, deg }
    }

    /// Unrotated top-left, width and height (what the model stores).
    pub fn xywh(&self) -> (f32, f32, f32, f32) {
        (self.cx - self.w * 0.5, self.cy - self.h * 0.5, self.w, self.h)
    }

    fn to_world(self, local: P) -> P {
        let r = rot(local, self.deg);
        (self.cx + r.0, self.cy + r.1)
    }

    fn to_local(self, world: P) -> P {
        rot((world.0 - self.cx, world.1 - self.cy), -self.deg)
    }

    pub fn corners(&self) -> [P; 4] {
        let (hw, hh) = (self.w * 0.5, self.h * 0.5);
        [self.to_world((-hw, -hh)), self.to_world((hw, -hh)), self.to_world((hw, hh)), self.to_world((-hw, hh))]
    }

    pub fn handle_pos(&self, h: BoxHandle) -> P {
        let (sx, sy) = h.sign();
        self.to_world((sx * self.w * 0.5, sy * self.h * 0.5))
    }

    /// The rotation knob: `gap` mm beyond the middle of the top edge.
    pub fn rotate_knob(&self, gap: f32) -> P {
        self.to_world((0.0, -self.h * 0.5 - gap))
    }

    pub fn contains(&self, p: P) -> bool {
        let l = self.to_local(p);
        l.0.abs() <= self.w * 0.5 && l.1.abs() <= self.h * 0.5
    }

    /// Axis-aligned bounds of the rotated box: (min, max).
    pub fn aabb(&self) -> (P, P) {
        let c = self.corners();
        (
            (c.iter().map(|p| p.0).fold(f32::MAX, f32::min), c.iter().map(|p| p.1).fold(f32::MAX, f32::min)),
            (c.iter().map(|p| p.0).fold(f32::MIN, f32::max), c.iter().map(|p| p.1).fold(f32::MIN, f32::max)),
        )
    }
}

/// Drag `handle` to the world point `pointer`. The opposite edge or corner stays exactly where it
/// is, whatever the rotation. `keep_aspect` (corners) keeps the proportions; `min` is the smallest
/// allowed width and height.
pub fn resize(b: &BoxGeo, handle: BoxHandle, pointer: P, keep_aspect: bool, min: P) -> BoxGeo {
    let (sx, sy) = handle.sign();
    let p = b.to_local(pointer);
    // The fixed anchor in local coordinates: the side opposite the one being dragged.
    let anchor = (-sx * b.w * 0.5, -sy * b.h * 0.5);
    let mut w = if sx != 0.0 { ((p.0 - anchor.0) * sx).max(min.0) } else { b.w };
    let mut h = if sy != 0.0 { ((p.1 - anchor.1) * sy).max(min.1) } else { b.h };
    if keep_aspect && handle.is_corner() && b.w > 0.0 && b.h > 0.0 {
        let k = (w / b.w).max(h / b.h).max((min.0 / b.w).max(min.1 / b.h));
        w = b.w * k;
        h = b.h * k;
    }
    // New centre (local): the anchor plus half the new extent toward the dragged side.
    let c = (
        if sx != 0.0 { anchor.0 + sx * w * 0.5 } else { 0.0 },
        if sy != 0.0 { anchor.1 + sy * h * 0.5 } else { 0.0 },
    );
    let world_c = b.to_world(c);
    BoxGeo { cx: world_c.0, cy: world_c.1, w, h, deg: b.deg }
}

/// Normalise degrees to (-180, 180].
pub fn norm_deg(d: f32) -> f32 {
    let m = d.rem_euclid(360.0);
    if m > 180.0 { m - 360.0 } else { m }
}

/// The rotation that points the box's top at `pointer`. `snap` snaps to multiples of that many
/// degrees (hold Shift for 15); even without it the angle clings to 0/90/180/270 within 2 degrees.
pub fn rotation_to(center: P, pointer: P, snap: Option<f32>) -> f32 {
    let raw = (pointer.1 - center.1).atan2(pointer.0 - center.0).to_degrees() + 90.0;
    let mut d = norm_deg(raw);
    if let Some(step) = snap.filter(|s| *s > 0.0) {
        d = (d / step).round() * step;
    } else {
        let q = (d / 90.0).round() * 90.0;
        if (d - q).abs() < 2.0 {
            d = q;
        }
    }
    norm_deg(d)
}

// ---- alignment guides --------------------------------------------------------------------------

/// A guide line to draw: `vertical` lines sit at x = `at` and span y `from..to`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guide {
    pub vertical: bool,
    pub at: f32,
    pub from: f32,
    pub to: f32,
}

/// Snap a moving box's bounds `(min, max)` to the page's centre and margins and to the edges and
/// centres of `others`. Returns the correction to apply and the guides to show. Only candidates
/// within `threshold` mm count; the nearest wins on each axis.
pub fn align_guides(moving: (P, P), others: &[(P, P)], page: P, margin: f32, threshold: f32) -> (P, Vec<Guide>) {
    let (mn, mx) = moving;
    let mid = ((mn.0 + mx.0) * 0.5, (mn.1 + mx.1) * 0.5);
    // Lines of the moving box and the lines it may snap to, with the span they cover.
    let mut xs: Vec<(f32, f32, f32)> = vec![(0.0, 0.0, page.1), (page.0 * 0.5, 0.0, page.1), (page.0, 0.0, page.1), (margin, 0.0, page.1), (page.0 - margin, 0.0, page.1)];
    let mut ys: Vec<(f32, f32, f32)> = vec![(0.0, 0.0, page.0), (page.1 * 0.5, 0.0, page.0), (page.1, 0.0, page.0), (margin, 0.0, page.0), (page.1 - margin, 0.0, page.0)];
    for (a, b) in others {
        for x in [a.0, (a.0 + b.0) * 0.5, b.0] {
            xs.push((x, a.1.min(mn.1), b.1.max(mx.1)));
        }
        for y in [a.1, (a.1 + b.1) * 0.5, b.1] {
            ys.push((y, a.0.min(mn.0), b.0.max(mx.0)));
        }
    }
    let best = |mine: [f32; 3], lines: &[(f32, f32, f32)]| -> Option<(f32, f32, f32, f32)> {
        let mut out: Option<(f32, f32, f32, f32)> = None; // (delta, at, from, to)
        for m in mine {
            for (at, from, to) in lines {
                let d = at - m;
                if d.abs() <= threshold && out.is_none_or(|o| d.abs() < o.0.abs()) {
                    out = Some((d, *at, *from, *to));
                }
            }
        }
        out
    };
    let bx = best([mn.0, mid.0, mx.0], &xs);
    let by = best([mn.1, mid.1, mx.1], &ys);
    let mut guides = Vec::new();
    if let Some((_, at, from, to)) = bx {
        guides.push(Guide { vertical: true, at, from, to });
    }
    if let Some((_, at, from, to)) = by {
        guides.push(Guide { vertical: false, at, from, to });
    }
    ((bx.map_or(0.0, |b| b.0), by.map_or(0.0, |b| b.0)), guides)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: P, b: P) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    #[test]
    fn handles_follow_the_rotation() {
        let b = BoxGeo::from_xywh(10.0, 10.0, 40.0, 20.0, 0.0);
        assert!(close(b.handle_pos(BoxHandle::NW), (10.0, 10.0)) && close(b.handle_pos(BoxHandle::SE), (50.0, 30.0)));
        assert!(close(b.handle_pos(BoxHandle::E), (50.0, 20.0)));
        // Rotated 90 degrees clockwise about the centre (30, 20): the east handle is now south.
        let r = BoxGeo { deg: 90.0, ..b };
        assert!(close(r.handle_pos(BoxHandle::E), (30.0, 40.0)), "{:?}", r.handle_pos(BoxHandle::E));
        assert!(close(r.rotate_knob(6.0), (46.0, 20.0)), "knob sits 6 mm beyond the top edge: {:?}", r.rotate_knob(6.0));
    }

    #[test]
    fn hit_testing_uses_the_rotated_shape() {
        let b = BoxGeo { cx: 50.0, cy: 50.0, w: 40.0, h: 10.0, deg: 90.0 };
        assert!(b.contains((50.0, 68.0)), "the long side now runs vertically");
        assert!(!b.contains((68.0, 50.0)));
        assert!(b.contains((50.0, 50.0)));
    }

    #[test]
    fn resizing_keeps_the_opposite_corner_fixed_at_any_rotation() {
        for deg in [0.0, 30.0, 90.0, 137.0, -45.0] {
            let b = BoxGeo { cx: 60.0, cy: 40.0, w: 40.0, h: 20.0, deg };
            for h in BoxHandle::ALL {
                let (sx, sy) = h.sign();
                let opposite = {
                    let o = match (sx, sy) { (x, y) if x != 0.0 && y != 0.0 => (x, y), (x, _) if x != 0.0 => (x, 0.0), (_, y) => (0.0, y) };
                    (-o.0, -o.1)
                };
                let before = b.to_world((opposite.0 * b.w * 0.5, opposite.1 * b.h * 0.5));
                // Pull the handle 15 mm further out along its own direction.
                let target = { let p = b.handle_pos(h); let d = rot((sx * 15.0, sy * 15.0), deg); (p.0 + d.0, p.1 + d.1) };
                let n = resize(&b, h, target, false, (5.0, 5.0));
                let after = n.to_world((opposite.0 * n.w * 0.5, opposite.1 * n.h * 0.5));
                assert!(close(before, after), "{h:?} at {deg}: anchor moved {before:?} -> {after:?}");
                assert_eq!(n.deg, deg);
                if sx != 0.0 { assert!((n.w - (b.w + 15.0)).abs() < 1e-3, "{h:?} width {}", n.w); }
                if sy != 0.0 { assert!((n.h - (b.h + 15.0)).abs() < 1e-3, "{h:?} height {}", n.h); }
            }
        }
    }

    #[test]
    fn edge_handles_change_one_dimension_only() {
        let b = BoxGeo::from_xywh(0.0, 0.0, 40.0, 20.0, 0.0);
        let n = resize(&b, BoxHandle::E, (70.0, 999.0), false, (5.0, 5.0));
        assert_eq!((n.w, n.h), (70.0, 20.0));
        let n = resize(&b, BoxHandle::N, (-99.0, -10.0), false, (5.0, 5.0));
        assert_eq!((n.w, n.h), (40.0, 30.0));
    }

    #[test]
    fn a_box_cannot_be_dragged_inside_out_or_below_its_minimum() {
        let b = BoxGeo::from_xywh(0.0, 0.0, 40.0, 20.0, 0.0);
        let n = resize(&b, BoxHandle::E, (-50.0, 10.0), false, (18.0, 8.0));
        assert_eq!(n.w, 18.0);
        let n = resize(&b, BoxHandle::NW, (100.0, 100.0), false, (18.0, 8.0));
        assert_eq!((n.w, n.h), (18.0, 8.0));
        assert!(n.w > 0.0 && n.h > 0.0);
    }

    #[test]
    fn corner_drags_keep_proportions_when_asked() {
        let b = BoxGeo::from_xywh(0.0, 0.0, 40.0, 20.0, 0.0);
        let n = resize(&b, BoxHandle::SE, (120.0, 30.0), true, (5.0, 5.0));
        assert!((n.w / n.h - 2.0).abs() < 1e-3, "{}x{}", n.w, n.h);
        assert!(n.w >= 120.0 - 1e-3, "follows the larger change");
        let n = resize(&b, BoxHandle::E, (120.0, 30.0), true, (5.0, 5.0));
        assert_eq!(n.h, 20.0, "aspect lock only applies to corners");
    }

    #[test]
    fn rotation_points_the_top_at_the_pointer_and_snaps() {
        let c = (50.0, 50.0);
        assert!((rotation_to(c, (50.0, 10.0), None)).abs() < 1e-3, "pointer straight above: upright");
        assert!((rotation_to(c, (90.0, 50.0), None) - 90.0).abs() < 1e-3, "to the right: 90");
        assert!((rotation_to(c, (50.0, 90.0), None).abs() - 180.0).abs() < 1e-3, "below: upside down");
        assert!((rotation_to(c, (10.0, 50.0), None) + 90.0).abs() < 1e-3);
        // 14 degrees snaps to 15 with a step; 1 degree clings to upright without one.
        let p14 = (50.0 + 40.0 * 14.0_f32.to_radians().sin(), 50.0 - 40.0 * 14.0_f32.to_radians().cos());
        assert!((rotation_to(c, p14, Some(15.0)) - 15.0).abs() < 1e-3);
        let p1 = (50.0 + 40.0 * 1.0_f32.to_radians().sin(), 50.0 - 40.0 * 1.0_f32.to_radians().cos());
        assert_eq!(rotation_to(c, p1, None), 0.0);
        let p10 = (50.0 + 40.0 * 10.0_f32.to_radians().sin(), 50.0 - 40.0 * 10.0_f32.to_radians().cos());
        assert!((rotation_to(c, p10, None) - 10.0).abs() < 0.01, "away from the cardinals it is free");
        assert_eq!(norm_deg(270.0), -90.0);
        assert_eq!(norm_deg(-180.0), 180.0);
    }

    #[test]
    fn guides_snap_to_the_page_centre_and_to_neighbours() {
        let page = (210.0, 297.0);
        // A 40 mm wide box whose centre is 1.5 mm left of the page centre snaps to it.
        let ((dx, _), g) = align_guides(((83.5, 100.0), (123.5, 120.0)), &[], page, 10.0, 3.0);
        assert!((dx - 1.5).abs() < 1e-3, "{dx}");
        assert!(g.iter().any(|g| g.vertical && (g.at - 105.0).abs() < 1e-3));
        // Out of range: nothing happens.
        let ((dx, dy), g) = align_guides(((60.0, 60.0), (100.0, 80.0)), &[], page, 10.0, 3.0);
        assert_eq!((dx, dy), (0.0, 0.0));
        assert!(g.is_empty());
        // Snaps its top edge to another object's bottom edge.
        let other = ((20.0, 20.0), (80.0, 50.0));
        let ((_, dy), g) = align_guides(((30.0, 51.5), (70.0, 70.0)), &[other], page, 10.0, 3.0);
        assert!((dy + 1.5).abs() < 1e-3, "{dy}");
        assert!(g.iter().any(|g| !g.vertical && (g.at - 50.0).abs() < 1e-3));
    }

    #[test]
    fn the_nearest_candidate_wins_and_snaps_are_exact() {
        let page = (200.0, 200.0);
        // Left margin at 10 and another object's left edge at 12; the box's left edge is at 11.4.
        let other = ((12.0, 120.0), (40.0, 140.0));
        let ((dx, _), _) = align_guides(((11.4, 20.0), (42.4, 30.0)), &[other], page, 10.0, 3.0);
        assert!((dx - 0.6).abs() < 1e-3, "snaps to 12, the closer line: {dx}");
        let moved = 11.4 + dx;
        assert!((moved - 12.0).abs() < 1e-3);
    }
}
