
use crate::model::ink::{
    Aabb, RgbaColor, ShapeKind, StrokeSample, VectorShape, dist_point_to_segment,
};

/// Resample a polyline at a fixed arc-length step so detection does not depend on how many
/// samples the digitiser produced (fast scribbles have few, slow ones thousands).
fn resample_even(samples: &[StrokeSample], step: f32) -> Vec<(f32, f32)> {
    let mut out = vec![(samples[0].x, samples[0].y)];
    let mut carry = 0.0f32;
    for w in samples.windows(2) {
        let (mut ax, mut ay) = (w[0].x, w[0].y);
        let (bx, by) = (w[1].x, w[1].y);
        let mut seg = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
        while seg + carry >= step {
            let t = (step - carry) / seg;
            ax += (bx - ax) * t;
            ay += (by - ay) * t;
            out.push((ax, ay));
            seg = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
            carry = 0.0;
        }
        carry += seg;
    }
    out
}

/// Detect the Scribble-to-Erase gesture with strict anti-cursive conditions:
///  * Resampled at 0.6 mm so digitizer rate does not affect detection.
///  * Rotation-invariant via 2D PCA principal axis `u` (handles horizontal, vertical, diagonal).
///  * Forward-advancing cursive words ("minimum", "running", "hello", "eeeee", "lllll", "mmmmm")
///    move mainly forward along `u` (`u_balance < 0.35`, low half-to-half `overlap_u`) and fail
///    immediately.
///  * Requires >= 3 sharp switchbacks (`>= ~127 deg`, `dot < -0.60`) spanning >= 45% of `major_span`,
///    plus dense over-stroking (`path_len >= 2.85..3.10x major_span`), bidirectional travel balance,
///    and >= 45..55% half-to-half overlap over the scribbled region.
pub fn is_scribble_to_erase(samples: &[StrokeSample]) -> Option<Aabb> {
    if samples.len() < 10 {
        return None;
    }
    let pts = resample_even(samples, 0.6);
    if pts.len() < 18 {
        return None;
    }

    let mut aabb = Aabb::empty();
    let mut path_len = 0.0f32;
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for (i, &(x, y)) in pts.iter().enumerate() {
        aabb.expand_point(x, y, 1.0);
        sx += x;
        sy += y;
        if i > 0 {
            let dx = x - pts[i - 1].0;
            let dy = y - pts[i - 1].1;
            path_len += (dx * dx + dy * dy).sqrt();
        }
    }
    let n = pts.len() as f32;
    let (cx, cy) = (sx / n, sy / n);

    let (mut cxx, mut cyy, mut cxy) = (0.0f32, 0.0f32, 0.0f32);
    for &(x, y) in &pts {
        let dx = x - cx;
        let dy = y - cy;
        cxx += dx * dx;
        cyy += dy * dy;
        cxy += dx * dy;
    }
    let theta = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
    let u = (theta.cos(), theta.sin());

    let mut proj_u = Vec::with_capacity(pts.len());
    let (mut u_min, mut u_max) = (f32::MAX, f32::MIN);
    for &(x, y) in &pts {
        let p = (x - cx) * u.0 + (y - cy) * u.1;
        u_min = u_min.min(p);
        u_max = u_max.max(p);
        proj_u.push(p);
    }
    let major_span = u_max - u_min;
    if !(6.5..=160.0).contains(&major_span) {
        return None;
    }

    let (mut u_pos, mut u_neg) = (0.0f32, 0.0f32);
    for w in proj_u.windows(2) {
        let du = w[1] - w[0];
        if du > 0.0 {
            u_pos += du;
        } else {
            u_neg -= du;
        }
    }
    let u_balance = u_pos.min(u_neg) / u_pos.max(u_neg).max(1e-3);

    let mid = proj_u.len() / 2;
    let (mut a_min, mut a_max) = (f32::MAX, f32::MIN);
    for &p in &proj_u[..mid] {
        a_min = a_min.min(p);
        a_max = a_max.max(p);
    }
    let (mut b_min, mut b_max) = (f32::MAX, f32::MIN);
    for &p in &proj_u[mid..] {
        b_min = b_min.min(p);
        b_max = b_max.max(p);
    }
    let overlap_u = (a_max.min(b_max) - a_min.max(b_min)).max(0.0) / major_span.max(1e-3);

    let look = 2usize; // ~1.2 mm chord
    let dirs: Vec<Option<(f32, f32)>> = (0..pts.len().saturating_sub(look))
        .map(|i| {
            let (dx, dy) = (pts[i + look].0 - pts[i].0, pts[i + look].1 - pts[i].1);
            let len = (dx * dx + dy * dy).sqrt();
            (len >= 0.6).then(|| (dx / len, dy / len))
        })
        .collect();

    let mut reversals = 0usize;
    let (mut rev_u_min, mut rev_u_max) = (f32::MAX, f32::MIN);
    let mut j = 0usize;
    while j + 2 < dirs.len() {
        let mut matched_d = None;
        if let Some(a) = dirs[j] {
            for d in 2..=5 {
                if j + d >= dirs.len() {
                    break;
                }
                if let Some(b) = dirs[j + d]
                    && a.0 * b.0 + a.1 * b.1 < -0.60
                {
                    matched_d = Some(d);
                    break;
                }
            }
        }
        if let Some(d) = matched_d {
            reversals += 1;
            let apex = (j + (d / 2) + 1).min(proj_u.len() - 1);
            rev_u_min = rev_u_min.min(proj_u[apex]);
            rev_u_max = rev_u_max.max(proj_u[apex]);
            j += d + 1;
        } else {
            j += 1;
        }
    }

    if reversals < 3 || (rev_u_max - rev_u_min) < major_span * 0.45 {
        return None;
    }

    let accepted = if reversals == 3 {
        major_span >= 7.5
            && path_len >= major_span * 3.10
            && u_balance >= 0.65
            && overlap_u >= 0.55
    } else {
        path_len >= major_span * 2.85 && u_balance >= 0.55 && overlap_u >= 0.45
    };

    accepted.then_some(aabb)
}

/// True when any sample of the stroke (or the middle of any segment) lies inside `area`.
#[allow(dead_code)]
pub fn stroke_touches_area(samples: &[StrokeSample], area: &Aabb) -> bool {
    let inside = |x: f32, y: f32| x >= area.min_x && x <= area.max_x && y >= area.min_y && y <= area.max_y;
    samples.iter().any(|s| inside(s.x, s.y))
        || samples.windows(2).any(|w| inside((w[0].x + w[1].x) * 0.5, (w[0].y + w[1].y) * 0.5))
}

/// True when `stroke` actually passes within `tol_mm` of the scribble polyline itself
/// (prevents erasing unrelated neighboring ink sitting in empty corners of a diagonal scribble's AABB).
pub fn stroke_intersects_scribble(stroke: &[StrokeSample], scribble: &[StrokeSample], tol_mm: f32) -> bool {
    if stroke.is_empty() || scribble.is_empty() {
        return false;
    }
    let scribble_step = (scribble.len() / 80).max(1);
    let mut sc_pts: Vec<(f32, f32)> = scribble.iter().step_by(scribble_step).map(|s| (s.x, s.y)).collect();
    if let Some(last) = scribble.last()
        && sc_pts.last().copied() != Some((last.x, last.y))
    {
        sc_pts.push((last.x, last.y));
    }

    let stroke_step = (stroke.len() / 160).max(1);
    let mut st_pts: Vec<(f32, f32)> = stroke.iter().step_by(stroke_step).map(|s| (s.x, s.y)).collect();
    if let Some(last) = stroke.last()
        && st_pts.last().copied() != Some((last.x, last.y))
    {
        st_pts.push((last.x, last.y));
    }

    let point_near_scribble = |p: (f32, f32)| -> bool {
        if sc_pts.len() == 1 {
            let (dx, dy) = (p.0 - sc_pts[0].0, p.1 - sc_pts[0].1);
            return dx * dx + dy * dy <= tol_mm * tol_mm;
        }
        sc_pts
            .windows(2)
            .any(|w| dist_point_to_segment(p.0, p.1, w[0].0, w[0].1, w[1].0, w[1].1) <= tol_mm)
    };

    st_pts.iter().copied().any(point_near_scribble)
        || st_pts
            .windows(2)
            .any(|w| point_near_scribble(((w[0].0 + w[1].0) * 0.5, (w[0].1 + w[1].1) * 0.5)))
}

/// Detect the Circle-to-Lasso gesture: a loop drawn around content. Forgiving on purpose:
///  * the loop may stay a little open, or overshoot and cross its own start;
///  * what counts is how close the pen comes back to *where it started* (any of the first third
///    of the path), not the exact first sample;
///  * a mostly straight stroke never qualifies (the path must wrap around the shape).
pub fn is_closed_loop(samples: &[StrokeSample]) -> bool {
    if samples.len() < 12 {
        return false;
    }
    let Some(&last) = samples.last() else { return false };
    let mut aabb = Aabb::empty();
    let mut path = 0.0f32;
    for (i, s) in samples.iter().enumerate() {
        aabb.expand_point(s.x, s.y, 0.0);
        if i > 0 {
            path += ((s.x - samples[i - 1].x).powi(2) + (s.y - samples[i - 1].y).powi(2)).sqrt();
        }
    }
    let diag = (aabb.width().powi(2) + aabb.height().powi(2)).sqrt();
    if diag < 10.0 || path < diag * 1.8 {
        return false;
    }
    // Both sides of the loop must be real: not a thin back-and-forth line.
    if aabb.width().min(aabb.height()) < diag * 0.22 {
        return false;
    }
    let head = (samples.len() / 3).max(3);
    let gap = samples[..head].iter().map(|s| ((last.x - s.x).powi(2) + (last.y - s.y).powi(2)).sqrt()).fold(f32::MAX, f32::min);
    gap < diag * 0.34
}

/// Hold-to-Snap geometric shape recognizer.
/// Classifies a freehand stroke into a clean `VectorShape` (Line, Circle, Ellipse, Triangle, Rectangle, Polygon).
pub fn recognize_shape(
    samples: &[StrokeSample],
    stroke_color: RgbaColor,
    stroke_width_mm: f32,
) -> Option<VectorShape> {
    if samples.len() < 4 {
        return None;
    }

    let (Some(&first), Some(&last)) = (samples.first(), samples.last()) else { return None };
    let mut aabb = Aabb::empty();
    let mut path_len = 0.0f32;
    for i in 0..samples.len() {
        aabb.expand_point(samples[i].x, samples[i].y, 0.0);
        if i > 0 {
            let dx = samples[i].x - samples[i - 1].x;
            let dy = samples[i].y - samples[i - 1].y;
            path_len += (dx * dx + dy * dy).sqrt();
        }
    }

    let diag = (aabb.width().powi(2) + aabb.height().powi(2)).sqrt();
    if diag < 4.0 || path_len < 4.0 {
        return None;
    }

    // 1. Straight line (viveNotes-style fit: three independent tests, refusal is the safe answer)
    if let Some((sx, sy, ex, ey)) = straight_line_fit(samples) {
        return Some(VectorShape::simple(ShapeKind::Line, vec![(sx, sy), (ex, ey)], stroke_color, None, stroke_width_mm));
    }

    // For closed shapes, check closure
    let closed = ((last.x - first.x).powi(2) + (last.y - first.y).powi(2)).sqrt() < diag * 0.35;
    if !closed {
        // An open stroke that is a clean part of a circle becomes an arc.
        let pts: Vec<(f32, f32)> = samples.iter().map(|s| (s.x, s.y)).collect();
        if let Some((tail, tip)) = recognize_arrow(&rdp_simplify(&pts, (diag * 0.05).max(1.5))) {
            return Some(VectorShape::simple(ShapeKind::Arrow, vec![tail, tip], stroke_color, None, stroke_width_mm));
        }
        return crate::model::shapes::recognize_arc(&pts).map(|[a, m, c]| {
            VectorShape::simple(ShapeKind::Arc, vec![a, m, c], stroke_color, None, stroke_width_mm)
        });
    }

    // 2. Check Circle / Ellipse fit via radial variance from bounding-box center
    let (cx, cy) = aabb.center();
    let rx = (aabb.width() * 0.5).max(1.0);
    let ry = (aabb.height() * 0.5).max(1.0);
    let mut ellipse_err_sum = 0.0f32;
    for s in samples {
        let nx = (s.x - cx) / rx;
        let ny = (s.y - cy) / ry;
        let r_norm = (nx * nx + ny * ny).sqrt();
        ellipse_err_sum += (r_norm - 1.0).abs();
    }
    let avg_ellipse_err = ellipse_err_sum / samples.len() as f32;

    // 3. Simplify polyline with Ramer-Douglas-Peucker to count corners
    let pts: Vec<(f32, f32)> = samples.iter().map(|s| (s.x, s.y)).collect();
    let simplified = rdp_simplify(&pts, (diag * 0.06).max(2.0));
    let corner_count = simplified.len().saturating_sub(1); // closed loop shares first/last

    if let Some(pts3) = recognize_speech_bubble(&simplified) {
        return Some(VectorShape::simple(ShapeKind::SpeechBubble, pts3.to_vec(), stroke_color, None, stroke_width_mm));
    }

    // A polygon's samples hug the straight edges between its corners; a circle's bow away from
    // any chord. Measuring that separates a hexagon from a circle, which radial error cannot.
    // A regular 5-8-gon fitted straight to the samples wins over noisy corner counting.
    if let Some(regular) = crate::model::shapes::fit_regular_polygon(&pts) {
        return Some(VectorShape::simple(ShapeKind::Polygon, regular, stroke_color, None, stroke_width_mm));
    }
    let polygonal = (5..=8).contains(&corner_count) && {
        let verts = &simplified[..corner_count];
        let (mx, my) = (verts.iter().map(|p| p.0).sum::<f32>() / corner_count as f32, verts.iter().map(|p| p.1).sum::<f32>() / corner_count as f32);
        let mean_r = verts.iter().map(|p| { let (dx, dy) = (p.0 - mx, p.1 - my); (dx * dx + dy * dy).sqrt() }).sum::<f32>() / corner_count as f32;
        let edge_err: f32 = pts
            .iter()
            .map(|p| (0..corner_count).map(|i| { let (a, b) = (verts[i], verts[(i + 1) % corner_count]); dist_point_to_segment(p.0, p.1, a.0, a.1, b.0, b.1) }).fold(f32::MAX, f32::min))
            .sum::<f32>()
            / pts.len() as f32;
        mean_r > 1.0 && edge_err / mean_r < 0.04
    };

    if !polygonal && avg_ellipse_err < 0.14 && corner_count >= 5 {
        let aspect = (rx / ry).max(ry / rx);
        if aspect < 1.22 {
            let r = (rx + ry) * 0.5;
            return Some(VectorShape::simple(ShapeKind::Circle, vec![(cx - r, cy - r), (cx + r, cy + r)], stroke_color, None, stroke_width_mm));
        } else {
            return Some(VectorShape::simple(ShapeKind::Ellipse, vec![(aabb.min_x, aabb.min_y), (aabb.max_x, aabb.max_y)], stroke_color, None, stroke_width_mm));
        }
    }

    // 4. Triangle
    if corner_count == 3 {
        let verts = simplified[..3].to_vec();
        return Some(VectorShape::simple(ShapeKind::Triangle, verts, stroke_color, None, stroke_width_mm));
    }

    // 5. Rectangle vs Diamond (rhombus with vertices near the 4 axis-aligned edge midpoints)
    if corner_count == 4 {
        let verts = &simplified[..4];
        let mid_targets = [
            (cx, aabb.min_y),
            (aabb.max_x, cy),
            (cx, aabb.max_y),
            (aabb.min_x, cy),
        ];
        let tol = diag * 0.14;
        let is_diamond = aabb.width() >= 6.0
            && aabb.height() >= 6.0
            && mid_targets.iter().all(|&(tx, ty)| {
                verts.iter().any(|&(vx, vy)| { let (dx, dy) = (vx - tx, vy - ty); dx * dx + dy * dy <= tol * tol })
            });
        if is_diamond {
            return Some(VectorShape::simple(
                ShapeKind::Diamond,
                mid_targets.to_vec(),
                stroke_color,
                None,
                stroke_width_mm,
            ));
        }
        return Some(VectorShape::simple(ShapeKind::Rectangle, vec![(aabb.min_x, aabb.min_y), (aabb.max_x, aabb.max_y)], stroke_color, None, stroke_width_mm));
    }

    // 6. Polygon: regular when the drawing is close to regular, otherwise the user's own vertices.
    if (5..=8).contains(&corner_count) {
        let drawn = simplified[..corner_count].to_vec();
        let points = crate::model::shapes::regularize_polygon(&drawn).unwrap_or(drawn);
        return Some(VectorShape::simple(ShapeKind::Polygon, points, stroke_color, None, stroke_width_mm));
    }

    // Fallback to ellipse if reasonably round
    if avg_ellipse_err < 0.22 {
        return Some(VectorShape::simple(ShapeKind::Ellipse, vec![(aabb.min_x, aabb.min_y), (aabb.max_x, aabb.max_y)], stroke_color, None, stroke_width_mm));
    }

    None
}


/// A rectangle with a tail drawn in one closed stroke becomes a speech bubble. `simplified` is the
/// RDP polygon (first point repeated at the end). Returns `[min, max, tail tip]` of the body.
fn recognize_speech_bubble(simplified: &[(f32, f32)]) -> Option<[(f32, f32); 3]> {
    let n = simplified.len().saturating_sub(1);
    if !(6..=8).contains(&n) {
        return None;
    }
    let v = &simplified[..n];
    // Try each vertex as the tail tip: drop it and its two base points, and the rest must be the
    // four corners of a rectangle that the tip clearly leaves.
    for ti in 0..n {
        let tip = v[ti];
        let body: Vec<(f32, f32)> = (0..n).filter(|&i| i != ti && i != (ti + 1) % n && i != (ti + n - 1) % n).map(|i| v[i]).collect();
        if body.len() < 3 {
            continue;
        }
        let (mnx, mxx) = (body.iter().map(|p| p.0).fold(f32::MAX, f32::min), body.iter().map(|p| p.0).fold(f32::MIN, f32::max));
        let (mny, mxy) = (body.iter().map(|p| p.1).fold(f32::MAX, f32::min), body.iter().map(|p| p.1).fold(f32::MIN, f32::max));
        let (w, h) = (mxx - mnx, mxy - mny);
        if w < 8.0 || h < 8.0 {
            continue;
        }
        let tol = 0.12 * w.min(h);
        let corner_ok = body.iter().all(|p| ((p.0 - mnx).abs() < tol || (p.0 - mxx).abs() < tol) && ((p.1 - mny).abs() < tol || (p.1 - mxy).abs() < tol));
        let out = (mnx - tip.0).max(tip.0 - mxx).max(mny - tip.1).max(tip.1 - mxy);
        // All four corners must be present among body vertices or base points.
        let covers = |cx: f32, cy: f32| v.iter().any(|p| (p.0 - cx).abs() < tol && (p.1 - cy).abs() < tol);
        if corner_ok && out > 0.2 * w.min(h) && covers(mnx, mny) && covers(mxx, mny) && covers(mxx, mxy) && covers(mnx, mxy) {
            return Some([(mnx, mny), (mxx, mxy), tip]);
        }
    }
    None
}

/// A single-stroke arrow: a long shaft, then two short barbs at the tip. `open` RDP polyline.
/// Returns (tail, tip).
fn recognize_arrow(simplified: &[(f32, f32)]) -> Option<((f32, f32), (f32, f32))> {
    if simplified.len() != 5 {
        return None;
    }
    let d = |a: (f32, f32), b: (f32, f32)| { let (dx, dy) = (a.0 - b.0, a.1 - b.1); (dx * dx + dy * dy).sqrt() };
    let (tail, tip, b1, tip2, b2) = (simplified[0], simplified[1], simplified[2], simplified[3], simplified[4]);
    let shaft = d(tail, tip);
    if shaft < 12.0 || d(tip, tip2) > 0.25 * shaft {
        return None;
    }
    let (l1, l2) = (d(tip, b1), d(tip, b2));
    if l1 > 0.6 * shaft || l2 > 0.6 * shaft || l1 < 0.08 * shaft || l2 < 0.08 * shaft || (l1 / l2).max(l2 / l1) > 1.8 {
        return None;
    }
    // Barbs point back along the shaft, one to each side.
    let ax = ((tail.0 - tip.0) / shaft, (tail.1 - tip.1) / shaft);
    let side = |b: (f32, f32)| ax.0 * (b.1 - tip.1) - ax.1 * (b.0 - tip.0);
    let back = |b: (f32, f32)| ((b.0 - tip.0) * ax.0 + (b.1 - tip.1) * ax.1) / d(tip, b);
    (side(b1) * side(b2) < 0.0 && back(b1) > 0.35 && back(b2) > 0.35).then_some((tail, tip))
}

fn rdp_simplify(pts: &[(f32, f32)], epsilon: f32) -> Vec<(f32, f32)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else { return pts.to_vec() };
    let mut max_dist = 0.0f32;
    let mut index = 0usize;

    for (i, p) in pts.iter().enumerate().skip(1).take(pts.len() - 2) {
        let d = dist_point_to_segment(p.0, p.1, first.0, first.1, last.0, last.1);
        if d > max_dist {
            max_dist = d;
            index = i;
        }
    }

    if max_dist > epsilon {
        let mut left = rdp_simplify(&pts[..=index], epsilon);
        let right = rdp_simplify(&pts[index..], epsilon);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![first, last]
    }
}


/// Decide whether a freehand trace was meant as a straight line; returns its (start, end) in mm.
///
/// Ported from viveNotes' `StraightLineFit` (used with the author's permission): rather than one
/// blended residual there are three independent refusals — sideways stray, running past an end,
/// and doubling back — so a trace that is slightly bad in three ways cannot sneak through. The
/// ends are the pen's own ends; only a near-axis line is rotated onto the axis about the start,
/// which preserves its drawn length.
pub fn straight_line_fit(samples: &[StrokeSample]) -> Option<(f32, f32, f32, f32)> {
    const MIN_TRAVEL_MM: f32 = 4.0;
    const SIDEWAYS_FRACTION: f32 = 0.035;
    const MIN_SIDEWAYS_MM: f32 = 0.5;
    const BACKTRACK_FRACTION: f32 = 0.06;
    const MIN_BACKTRACK_MM: f32 = 0.7;
    const AXIS_SNAP_DEG: f32 = 5.0;

    if samples.len() < 2 {
        return None;
    }
    let (sx, sy) = (samples[0].x, samples[0].y);
    let last = samples[samples.len() - 1];
    let (span_x, span_y) = (last.x - sx, last.y - sy);
    let chord = (span_x * span_x + span_y * span_y).sqrt();
    if chord < MIN_TRAVEL_MM {
        return None;
    }
    let (ax, ay) = (span_x / chord, span_y / chord);
    let sideways_limit = MIN_SIDEWAYS_MM.max(chord * SIDEWAYS_FRACTION);
    let backtrack_limit = MIN_BACKTRACK_MM.max(chord * BACKTRACK_FRACTION);

    let mut furthest = 0.0f32;
    for p in samples {
        let (dx, dy) = (p.x - sx, p.y - sy);
        if (dx * -ay + dy * ax).abs() > sideways_limit {
            return None;
        }
        let along = dx * ax + dy * ay;
        if along < -backtrack_limit
            || along > chord + backtrack_limit
            || along < furthest - backtrack_limit
        {
            return None;
        }
        furthest = furthest.max(along);
    }

    let deg = span_y.atan2(span_x).to_degrees();
    let m = deg.rem_euclid(90.0);
    let from_axis = m.min(90.0 - m);
    if from_axis > AXIS_SNAP_DEG {
        return Some((sx, sy, last.x, last.y));
    }
    Some(match ((deg / 90.0).round() as i32).rem_euclid(4) {
        0 => (sx, sy, sx + chord, sy),
        1 => (sx, sy, sx, sy + chord),
        2 => (sx, sy, sx - chord, sy),
        _ => (sx, sy, sx, sy - chord),
    })
}

#[cfg(test)]
mod straight_line_tests {
    use super::*;

    fn pts(v: &[(f32, f32)]) -> Vec<StrokeSample> {
        v.iter()
            .enumerate()
            .map(|(i, &(x, y))| StrokeSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 })
            .collect()
    }

    #[test]
    fn near_horizontal_snaps_keeping_length() {
        let (sx, sy, ex, ey) = straight_line_fit(&pts(&[(0.0, 0.0), (50.0, 1.0), (100.0, 3.0)])).unwrap();
        assert_eq!((sx, sy, ey), (0.0, 0.0, 0.0));
        assert!((ex - 100.0f32.hypot(3.0)).abs() < 1e-3);
    }

    #[test]
    fn diagonal_is_left_as_drawn_and_doubling_back_is_refused() {
        let d = straight_line_fit(&pts(&[(0.0, 0.0), (30.0, 30.0), (60.0, 60.0)])).unwrap();
        assert_eq!((d.2, d.3), (60.0, 60.0));
        assert!(straight_line_fit(&pts(&[(0.0, 0.0), (80.0, 0.0), (40.0, 0.0), (90.0, 0.0)])).is_none());
        assert!(straight_line_fit(&pts(&[(0.0, 0.0), (30.0, 12.0), (60.0, 0.0)])).is_none());
    }
}


#[cfg(test)]
mod scribble_tests {
    use super::*;

    fn pts(v: Vec<(f32, f32)>) -> Vec<StrokeSample> {
        v.into_iter()
            .enumerate()
            .map(|(i, (x, y))| StrokeSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 8 })
            .collect()
    }

    fn zigzag(passes: usize, width: f32, height: f32, per_pass: usize) -> Vec<StrokeSample> {
        let mut v = Vec::new();
        for p in 0..passes {
            for i in 0..per_pass {
                let t = i as f32 / per_pass as f32;
                let x = if p % 2 == 0 { t * width } else { (1.0 - t) * width };
                v.push((x, p as f32 * height / passes as f32 + t * 0.4));
            }
        }
        pts(v)
    }

    fn rotate_samples(samples: Vec<StrokeSample>, deg: f32) -> Vec<StrokeSample> {
        let (s, c) = deg.to_radians().sin_cos();
        samples
            .into_iter()
            .map(|mut p| {
                let (rx, ry) = (p.x * c - p.y * s, p.x * s + p.y * c);
                p.x = 40.0 + rx;
                p.y = 40.0 + ry;
                p
            })
            .collect()
    }

    #[test]
    fn deliberate_scribbles_are_detected() {
        assert!(is_scribble_to_erase(&zigzag(4, 16.0, 5.0, 12)).is_some(), "4-pass horizontal scribble");
        assert!(is_scribble_to_erase(&rotate_samples(zigzag(5, 18.0, 6.0, 14), 40.0)).is_some(), "5-pass diagonal 40 deg scribble");
        let vertical: Vec<StrokeSample> = zigzag(4, 16.0, 5.0, 12)
            .into_iter()
            .map(|mut p| {
                std::mem::swap(&mut p.x, &mut p.y);
                p
            })
            .collect();
        assert!(is_scribble_to_erase(&vertical).is_some(), "4-pass vertical scribble");
        assert!(is_scribble_to_erase(&zigzag(7, 14.0, 4.0, 8)).is_some(), "quick 7-pass scribble");
        assert!(is_scribble_to_erase(&zigzag(8, 30.0, 8.0, 40)).is_some(), "big scribble");
    }

    #[test]
    fn ordinary_writing_cursive_and_shapes_are_not_scribbles() {
        let line = pts((0..60).map(|i| (i as f32, 0.0)).collect());
        assert!(is_scribble_to_erase(&line).is_none());
        let circle = pts((0..80).map(|i| { let a = i as f32 / 80.0 * std::f32::consts::TAU; (20.0 + 10.0 * a.cos(), 20.0 + 10.0 * a.sin()) }).collect());
        assert!(is_scribble_to_erase(&circle).is_none());
        let concentric_circle = pts((0..240).map(|i| { let a = i as f32 / 80.0 * std::f32::consts::TAU; (20.0 + 8.0 * a.cos(), 20.0 + 8.0 * a.sin()) }).collect());
        assert!(is_scribble_to_erase(&concentric_circle).is_none(), "multi-turn circle must not erase");
        let wave = pts((0..120).map(|i| (i as f32 * 0.8, 3.0 * (i as f32 * 0.25).sin())).collect());
        assert!(is_scribble_to_erase(&wave).is_none(), "cursive wave moves forward");
        let cursive_minimum = pts((0..180).map(|i| {
            let t = i as f32 * 0.22;
            (t * 1.4 + 0.9 * t.cos(), 4.2 * t.sin())
        }).collect());
        assert!(is_scribble_to_erase(&cursive_minimum).is_none(), "cursive loops must not trigger scribble-to-erase");
        let cursive_eeeee = pts((0..240).map(|i| {
            let t = i as f32 * 0.22;
            (t * 1.1 - 1.4 * t.sin(), 2.5 * t.cos())
        }).collect());
        assert!(is_scribble_to_erase(&cursive_eeeee).is_none(), "cursive eeeee must not trigger scribble-to-erase");
        let cursive_lllll = pts((0..240).map(|i| {
            let t = i as f32 * 0.22;
            (t * 1.1 - 1.4 * t.sin(), 4.5 * t.cos())
        }).collect());
        assert!(is_scribble_to_erase(&cursive_lllll).is_none(), "cursive lllll must not trigger scribble-to-erase");
        let cursive_mmmmm_cusps = pts((0..200).map(|i| {
            let t = i as f32 * 0.22;
            (t * 1.3, 4.5 * t.sin().abs())
        }).collect());
        assert!(is_scribble_to_erase(&cursive_mmmmm_cusps).is_none(), "cursive mmmmm cusps must not trigger");
        let sawtooth = pts((0..200).map(|i| {
            let period = (i % 20) as f32 / 20.0;
            let tri = if period < 0.5 { period * 2.0 } else { (1.0 - period) * 2.0 };
            (i as f32 * 0.35, 5.0 * tri)
        }).collect());
        assert!(is_scribble_to_erase(&sawtooth).is_none(), "advancing triangular sawtooth must not trigger");
        let running_with_t_cross = pts(
            (0..150)
                .map(|i| {
                    let t = i as f32 * 0.22;
                    (t * 1.2 + 0.7 * t.cos(), 3.6 * t.sin())
                })
                .chain((0..25).map(|i| (38.0 - i as f32 * 0.35, 3.0)))
                .collect(),
        );
        assert!(is_scribble_to_erase(&running_with_t_cross).is_none(), "cursive word with single t-cross backtrack must not trigger");
        let two_strokes = zigzag(2, 20.0, 3.0, 30);
        assert!(is_scribble_to_erase(&two_strokes).is_none(), "one back-and-forth is just a V / underline");
        let three_strokes = zigzag(3, 24.0, 2.0, 20);
        assert!(is_scribble_to_erase(&three_strokes).is_none(), "3-pass double underline must not erase");
        let single_z = pts([(0.0, 0.0), (12.0, 0.0), (0.0, 10.0), (12.0, 10.0)].into_iter().collect());
        assert!(is_scribble_to_erase(&single_z).is_none(), "single Z must not erase");
        let single_m = pts([(0.0, 10.0), (2.0, 0.0), (6.0, 6.0), (10.0, 0.0), (12.0, 10.0)].into_iter().collect());
        assert!(is_scribble_to_erase(&single_m).is_none(), "single M must not erase");
        let four_strokes = zigzag(4, 5.0, 3.0, 30);
        assert!(is_scribble_to_erase(&four_strokes).is_none(), "tiny 4-pass flourish must not erase");
    }

    #[test]
    fn diagonal_scribble_intersection_avoids_empty_aabb_corners() {
        let diag_scribble = rotate_samples(zigzag(5, 18.0, 5.0, 14), 45.0);
        let area = is_scribble_to_erase(&diag_scribble).expect("diagonal scribble detected");
        // Stroke right across the diagonal scribble band (centered near 46, 48).
        let crossed_stroke = pts((0..20).map(|i| (40.0 + i as f32 * 0.7, 46.0 + i as f32 * 0.2)).collect());
        assert!(crossed_stroke.iter().any(|s| s.x >= area.min_x && s.x <= area.max_x && s.y >= area.min_y && s.y <= area.max_y));
        assert!(stroke_intersects_scribble(&crossed_stroke, &diag_scribble, 2.8));

        // Neighboring stroke tucked into the empty bottom-right / top-left corner of the rotated AABB.
        let corner_stroke = pts((0..15).map(|i| (area.max_x - 0.5, area.min_y + 0.5 + i as f32 * 0.15)).collect());
        assert!(!stroke_intersects_scribble(&corner_stroke, &diag_scribble, 2.8), "corner stroke outside actual scribble path must not erase");
    }
}

#[cfg(test)]
mod recognition_tests {
    use super::*;

    fn stroke(pts: &[(f32, f32)]) -> Vec<StrokeSample> {
        pts.iter().enumerate().map(|(i, p)| StrokeSample { x: p.0, y: p.1, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 10 }).collect()
    }

    /// A closed outline through `corners`, sampled along each side with a little hand wobble.
    fn trace(corners: &[(f32, f32)], wobble: f32) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for i in 0..corners.len() {
            let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
            for k in 0..14 {
                let t = k as f32 / 14.0;
                let w = wobble * ((i * 14 + k) as f32 * 1.7).sin();
                out.push((a.0 + (b.0 - a.0) * t + w, a.1 + (b.1 - a.1) * t - w));
            }
        }
        out.push(corners[0]);
        out
    }

    fn regular(n: usize, r: f32, start: f32) -> Vec<(f32, f32)> {
        (0..n).map(|i| { let a = (start + 360.0 * i as f32 / n as f32).to_radians(); (60.0 + r * a.cos(), 60.0 + r * a.sin()) }).collect()
    }

    #[test]
    fn a_hand_drawn_hexagon_snaps_to_a_regular_one() {
        let s = stroke(&trace(&regular(6, 22.0, -75.0), 0.5));
        let shape = recognize_shape(&s, RgbaColor::rgb(0, 0, 0), 0.5).expect("a shape");
        assert_eq!(shape.kind, ShapeKind::Polygon);
        assert_eq!(shape.points.len(), 6);
        let (cx, cy) = (shape.points.iter().map(|p| p.0).sum::<f32>() / 6.0, shape.points.iter().map(|p| p.1).sum::<f32>() / 6.0);
        let r0 = (shape.points[0].0 - cx).hypot(shape.points[0].1 - cy);
        assert!(shape.points.iter().all(|p| ((p.0 - cx).hypot(p.1 - cy) - r0).abs() < 0.05), "all vertices equidistant");
    }

    #[test]
    fn a_hand_drawn_arc_becomes_an_arc_but_a_line_stays_a_line() {
        let arc: Vec<(f32, f32)> = (0..40).map(|i| { let t = (210.0 + 110.0 * i as f32 / 39.0).to_radians(); (60.0 + 30.0 * t.cos(), 70.0 + 30.0 * t.sin()) }).collect();
        let shape = recognize_shape(&stroke(&arc), RgbaColor::rgb(0, 0, 0), 0.5).expect("an arc");
        assert_eq!(shape.kind, ShapeKind::Arc);
        assert_eq!(shape.points.len(), 3);
        let line: Vec<(f32, f32)> = (0..30).map(|i| (10.0 + i as f32 * 2.0, 40.0 + (i as f32 * 0.7).sin() * 0.3)).collect();
        assert_eq!(recognize_shape(&stroke(&line), RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Line));
    }

    #[test]
    fn rectangles_triangles_and_circles_are_unaffected() {
        let rect = trace(&[(10.0, 10.0), (70.0, 10.0), (70.0, 45.0), (10.0, 45.0)], 0.4);
        assert_eq!(recognize_shape(&stroke(&rect), RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Rectangle));
        let diamond = trace(&[(50.0, 10.0), (85.0, 45.0), (50.0, 80.0), (15.0, 45.0)], 0.4);
        assert_eq!(recognize_shape(&stroke(&diamond), RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Diamond));
        let tri = trace(&[(40.0, 10.0), (75.0, 60.0), (5.0, 60.0)], 0.4);
        assert_eq!(recognize_shape(&stroke(&tri), RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Triangle));
        let circle: Vec<(f32, f32)> = (0..=48).map(|i| { let t = (i as f32 * 7.5).to_radians(); (50.0 + 20.0 * t.cos(), 50.0 + 20.0 * t.sin()) }).collect();
        assert_eq!(recognize_shape(&stroke(&circle), RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Circle));
    }

    #[test]
    fn an_open_zigzag_is_not_a_shape() {
        let zig: Vec<(f32, f32)> = (0..40).map(|i| (i as f32 * 2.0, if (i / 4) % 2 == 0 { 10.0 } else { 40.0 })).collect();
        assert!(recognize_shape(&stroke(&zig), RgbaColor::rgb(0, 0, 0), 0.5).is_none());
    }

    #[test]
    fn a_pentagon_is_not_mistaken_for_a_circle_and_a_circle_is_not_a_polygon() {
        let pent = stroke(&trace(&regular(5, 24.0, -90.0), 0.4));
        let s = recognize_shape(&pent, RgbaColor::rgb(0, 0, 0), 0.5).unwrap();
        assert_eq!((s.kind, s.points.len()), (ShapeKind::Polygon, 5));
        let circle: Vec<(f32, f32)> = (0..=60).map(|i| { let t = (i as f32 * 6.0).to_radians(); (60.0 + 24.0 * t.cos(), 60.0 + 24.0 * t.sin()) }).collect();
        assert_eq!(recognize_shape(&stroke(&circle), RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Circle));
    }
}

#[cfg(test)]
mod bubble_arrow_tests {
    use super::*;

    fn along(path: &[(f32, f32)]) -> Vec<StrokeSample> {
        let mut out = Vec::new();
        for w in path.windows(2) {
            let (a, b) = (w[0], w[1]);
            let n = (((b.0 - a.0).hypot(b.1 - a.1)) / 1.5).ceil().max(1.0) as usize;
            for i in 0..n {
                let t = i as f32 / n as f32;
                out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
        out.push(*path.last().unwrap());
        out.into_iter().enumerate().map(|(i, (x, y))| StrokeSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 8 }).collect()
    }

    #[test]
    fn a_box_with_a_tail_becomes_a_speech_bubble() {
        let s = along(&[(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (35.0, 40.0), (22.0, 60.0), (20.0, 40.0), (0.0, 40.0), (0.0, 0.0)]);
        let shape = recognize_shape(&s, RgbaColor::rgb(0, 0, 0), 0.5).expect("recognised");
        assert_eq!(shape.kind, ShapeKind::SpeechBubble);
        assert_eq!(shape.points[2], (22.0, 60.0), "the tail tip is kept");
        assert!((shape.points[1].0 - 60.0).abs() < 3.0 && (shape.points[1].1 - 40.0).abs() < 3.0);
    }

    #[test]
    fn a_plain_rectangle_is_not_a_bubble() {
        let s = along(&[(0.0, 0.0), (60.0, 0.0), (60.0, 40.0), (0.0, 40.0), (0.0, 0.0)]);
        let shape = recognize_shape(&s, RgbaColor::rgb(0, 0, 0), 0.5).expect("recognised");
        assert_eq!(shape.kind, ShapeKind::Rectangle);
    }

    #[test]
    fn a_shaft_with_two_barbs_becomes_an_arrow() {
        let s = along(&[(0.0, 0.0), (60.0, 0.0), (48.0, -10.0), (60.0, 0.0), (48.0, 10.0)]);
        let shape = recognize_shape(&s, RgbaColor::rgb(0, 0, 0), 0.5).expect("recognised");
        assert_eq!(shape.kind, ShapeKind::Arrow);
        assert_eq!(shape.points, vec![(0.0, 0.0), (60.0, 0.0)]);
    }

    #[test]
    fn a_hook_is_not_an_arrow() {
        let s = along(&[(0.0, 0.0), (60.0, 0.0), (48.0, -10.0)]);
        assert_ne!(recognize_shape(&s, RgbaColor::rgb(0, 0, 0), 0.5).map(|s| s.kind), Some(ShapeKind::Arrow));
    }
}

#[cfg(test)]
mod loop_tests {
    use super::*;

    fn pt(x: f32, y: f32) -> StrokeSample {
        StrokeSample { x, y, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }
    }

    fn circle(turns: f32, start_deg: f32, r: f32) -> Vec<StrokeSample> {
        let n = 80;
        (0..=n)
            .map(|i| {
                let a = (start_deg + 360.0 * turns * i as f32 / n as f32).to_radians();
                pt(50.0 + r * a.cos(), 50.0 + r * a.sin())
            })
            .collect()
    }

    #[test]
    fn a_closed_circle_is_a_loop() {
        assert!(is_closed_loop(&circle(1.0, 0.0, 20.0)));
    }

    #[test]
    fn an_overshooting_loop_and_a_slightly_open_loop_still_count() {
        assert!(is_closed_loop(&circle(1.15, 30.0, 20.0)), "overshoot past the start");
        assert!(is_closed_loop(&circle(0.88, 30.0, 20.0)), "gap of a few mm");
    }

    #[test]
    fn lines_zigzags_and_half_circles_are_not_loops() {
        let line: Vec<_> = (0..40).map(|i| pt(i as f32, i as f32 * 0.2)).collect();
        assert!(!is_closed_loop(&line));
        assert!(!is_closed_loop(&circle(0.5, 0.0, 20.0)));
        let back_forth: Vec<_> = (0..60).map(|i| pt(if (i / 10) % 2 == 0 { (i % 10) as f32 * 3.0 } else { 27.0 - (i % 10) as f32 * 3.0 }, 5.0)).collect();
        assert!(!is_closed_loop(&back_forth), "a thin scribble is not a loop");
        // Tiny circles are handwriting (an "o"), not a selection.
        assert!(!is_closed_loop(&circle(1.0, 0.0, 2.0)));
    }
}
