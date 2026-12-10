use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::ink::{Aabb, Stroke, StrokeSample};
use super::spatial::StrokeQuadtree;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum EraserMode {
    Precision,
    WholeStroke,
    HighlighterOnly,
    TextReviewOnly,
}

impl EraserMode {
    pub const ALL: [EraserMode; 4] = [EraserMode::Precision, EraserMode::WholeStroke, EraserMode::HighlighterOnly, EraserMode::TextReviewOnly];
    pub fn label(self) -> &'static str {
        match self {
            EraserMode::Precision => "Precision",
            EraserMode::WholeStroke => "Stroke",
            EraserMode::HighlighterOnly => "Highlighter Only",
            EraserMode::TextReviewOnly => "Text Review Only",
        }
    }
}

/// Remove any `TextMarkup` items touched by the eraser path `(cx, cy)` with `radius_mm`.
pub fn erase_text_markups_path(
    markups: &mut Vec<crate::model::ink::TextMarkup>,
    centers: &[(f32, f32)],
    radius_mm: f32,
) -> bool {
    if markups.is_empty() || centers.is_empty() {
        return false;
    }
    let pad = radius_mm.max(0.5);
    let mut p_min_x = f32::INFINITY;
    let mut p_min_y = f32::INFINITY;
    let mut p_max_x = f32::NEG_INFINITY;
    let mut p_max_y = f32::NEG_INFINITY;
    for &(cx, cy) in centers {
        p_min_x = p_min_x.min(cx - pad);
        p_min_y = p_min_y.min(cy - pad);
        p_max_x = p_max_x.max(cx + pad);
        p_max_y = p_max_y.max(cy + pad);
    }
    let before = markups.len();
    markups.retain(|m| {
        let hit = m.quads_mm.iter().any(|&[x0, y0, x1, y1]| {
            let qx0 = x0.min(x1);
            let qx1 = x0.max(x1);
            let qy0 = y0.min(y1);
            let qy1 = y0.max(y1);
            if qx1 < p_min_x || qx0 > p_max_x || qy1 < p_min_y || qy0 > p_max_y {
                return false;
            }
            centers.iter().any(|&(cx, cy)| {
                cx >= qx0 - pad && cx <= qx1 + pad && cy >= qy0 - pad && cy <= qy1 + pad
            })
        });
        !hit
    });
    markups.len() != before
}

/// Apply the vector eraser at `(cx, cy)` with `radius_mm` in page-space millimeters.
/// Returns `true` if any stroke was modified or removed.
#[cfg(test)]
pub fn apply_eraser(
    strokes: &mut Vec<Stroke>,
    quadtree: &StrokeQuadtree,
    cx: f32,
    cy: f32,
    radius_mm: f32,
    mode: EraserMode,
) -> bool {
    apply_eraser_path(strokes, quadtree, &[(cx, cy)], radius_mm, mode)
}

#[derive(Default)]
pub struct EraserScratch {
    pub centers: Vec<(f32, f32)>,
    pub candidates: Vec<usize>,
}

#[cfg(test)]
fn apply_eraser_path(
    strokes: &mut Vec<Stroke>,
    quadtree: &StrokeQuadtree,
    centers: &[(f32, f32)],
    radius_mm: f32,
    mode: EraserMode,
) -> bool {
    apply_eraser_path_with_scratch(strokes, quadtree, centers, radius_mm, mode, &mut Vec::new())
}

/// Apply the vector eraser across a sequence of `(cx, cy)` centers using one read-only
/// quadtree pass and one linear stroke-array update, avoiding per-substep quadtree rebuilds
/// and quadratic `Vec::splice` shifts.
pub fn apply_eraser_path_with_scratch(
    strokes: &mut Vec<Stroke>,
    quadtree: &StrokeQuadtree,
    centers: &[(f32, f32)],
    radius_mm: f32,
    mode: EraserMode,
    candidates: &mut Vec<usize>,
) -> bool {
    candidates.clear();
    if centers.is_empty() || strokes.is_empty() || mode == EraserMode::TextReviewOnly {
        return false;
    }
    let mut query_box = Aabb::empty();
    let pad = radius_mm + 2.0;
    for &(cx, cy) in centers {
        query_box.expand_point(cx, cy, pad);
    }
    quadtree.query(&query_box, candidates);
    apply_eraser_candidates(strokes, centers, radius_mm, mode, candidates)
}

/// Apply the vector eraser via a single-pass AABB scan without requiring a rebuilt quadtree.
/// Used mid-drag so active eraser swipes never rebuild the spatial index every pointer packet.
pub fn apply_eraser_path_linear(
    strokes: &mut Vec<Stroke>,
    centers: &[(f32, f32)],
    radius_mm: f32,
    mode: EraserMode,
    candidates: &mut Vec<usize>,
) -> bool {
    candidates.clear();
    if centers.is_empty() || strokes.is_empty() || mode == EraserMode::TextReviewOnly {
        return false;
    }
    let mut query_box = Aabb::empty();
    let pad = radius_mm + 2.0;
    for &(cx, cy) in centers {
        query_box.expand_point(cx, cy, pad);
    }
    for (idx, s) in strokes.iter().enumerate() {
        if query_box.intersects(&s.aabb) {
            candidates.push(idx);
        }
    }
    apply_eraser_candidates(strokes, centers, radius_mm, mode, candidates)
}

fn apply_eraser_candidates(
    strokes: &mut Vec<Stroke>,
    centers: &[(f32, f32)],
    radius_mm: f32,
    mode: EraserMode,
    candidates: &mut Vec<usize>,
) -> bool {
    if candidates.is_empty() {
        return false;
    }

    candidates.sort_unstable();
    candidates.dedup();

    // Keep only exact hit indices, then compact once while preserving paint order.
    if mode != EraserMode::Precision {
        candidates.retain(|&idx| {
            let Some(stroke) = strokes.get(idx) else { return false };
            if mode == EraserMode::HighlighterOnly && !stroke.tool.is_highlighter() {
                return false;
            }
            let eff_r = radius_mm + stroke.base_width_mm * 0.35;
            centers.iter().any(|&(cx, cy)| {
                stroke_aabb_might_hit(&stroke.aabb, cx, cy, eff_r)
                    && stroke_hits_circle(stroke, cx, cy, eff_r)
            })
        });
        if candidates.is_empty() {
            return false;
        }
        let mut removed = candidates.iter().copied().peekable();
        let mut idx = 0;
        strokes.retain(|_| {
            let keep = removed.next_if_eq(&idx).is_none();
            idx += 1;
            keep
        });
        return true;
    }

    // Precision path: resolve all splits for each touched candidate stroke against `centers`,
    // then merge untouched and split strokes in a single linear pass.
    let mut replacements: Vec<(usize, Vec<Stroke>)> = Vec::new();
    let mut max_extra = 0isize;
    for &idx in candidates.iter() {
        let Some(stroke) = strokes.get(idx) else {
            continue;
        };
        let eff_r = radius_mm + stroke.base_width_mm * 0.35;
        let mut fragments: Option<Vec<Stroke>> = None;
        for &(cx, cy) in centers {
            if let Some(ref mut frags) = fragments {
                if frags.is_empty() {
                    break;
                }
                let mut next_frags: Option<Vec<Stroke>> = None;
                for (fi, frag) in frags.iter().enumerate() {
                    if stroke_aabb_might_hit(&frag.aabb, cx, cy, eff_r)
                        && let Some(sub) = split_stroke_by_circle(frag, cx, cy, eff_r)
                    {
                        let out = next_frags.get_or_insert_with(|| frags[..fi].to_vec());
                        out.extend(sub);
                    } else if let Some(out) = next_frags.as_mut() {
                        out.push(frag.clone());
                    }
                }
                if let Some(out) = next_frags {
                    *frags = out;
                }
            } else if stroke_aabb_might_hit(&stroke.aabb, cx, cy, eff_r)
                && let Some(sub) = split_stroke_by_circle(stroke, cx, cy, eff_r)
            {
                fragments = Some(sub);
            }
        }
        if let Some(frags) = fragments {
            max_extra += frags.len() as isize - 1;
            replacements.push((idx, frags));
        }
    }

    if replacements.is_empty() {
        return false;
    }

    // Single linear O(N) rebuild moving each kept stroke at most once.
    let new_cap = (strokes.len() as isize + max_extra).max(0) as usize;
    let mut out = Vec::with_capacity(new_cap);
    let mut rep_iter = replacements.into_iter().peekable();
    for (idx, stroke) in strokes.drain(..).enumerate() {
        if let Some((rep_idx, _)) = rep_iter.peek()
            && *rep_idx == idx
            && let Some((_, frags)) = rep_iter.next()
        {
            out.extend(frags);
        } else {
            out.push(stroke);
        }
    }
    *strokes = out;
    true
}

#[inline(always)]
fn stroke_aabb_might_hit(aabb: &Aabb, cx: f32, cy: f32, r: f32) -> bool {
    !aabb.is_valid()
        || (aabb.max_x >= cx - r
            && aabb.min_x <= cx + r
            && aabb.max_y >= cy - r
            && aabb.min_y <= cy + r)
}

#[inline]
fn dist_point_to_segment_sq(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let len_sq = vx * vx + vy * vy;
    if len_sq < 1e-8 {
        let dx = px - ax;
        let dy = py - ay;
        return dx * dx + dy * dy;
    }
    let t = (((px - ax) * vx + (py - ay) * vy) / len_sq).clamp(0.0, 1.0);
    let cx = ax + vx * t;
    let cy = ay + vy * t;
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy
}

fn stroke_hits_circle(stroke: &Stroke, cx: f32, cy: f32, r: f32) -> bool {
    let r_sq = r * r;
    if stroke.samples.len() == 1 {
        let s = stroke.samples[0];
        let dx = s.x - cx;
        let dy = s.y - cy;
        return dx * dx + dy * dy <= r_sq;
    }
    let (min_x, max_x, min_y, max_y) = (cx - r, cx + r, cy - r, cy + r);
    for w in stroke.samples.windows(2) {
        let (ax, ay, bx, by) = (w[0].x, w[0].y, w[1].x, w[1].y);
        if ax.max(bx) < min_x || ax.min(bx) > max_x || ay.max(by) < min_y || ay.min(by) > max_y {
            continue;
        }
        if dist_point_to_segment_sq(cx, cy, ax, ay, bx, by) <= r_sq {
            return true;
        }
    }
    false
}

/// Computes exact circle-segment intersections in a single pass and splits `stroke` into
/// 0, 1, or many sub-strokes. Returns `None` if the eraser circle did not intersect.
fn split_stroke_by_circle(stroke: &Stroke, cx: f32, cy: f32, r: f32) -> Option<Vec<Stroke>> {
    if stroke.samples.is_empty() {
        return None;
    }
    if !stroke_aabb_might_hit(&stroke.aabb, cx, cy, r) {
        return None;
    }

    let r_sq = r * r;
    if stroke.samples.len() == 1 {
        let s = stroke.samples[0];
        let dx = s.x - cx;
        let dy = s.y - cy;
        return if dx * dx + dy * dy <= r_sq { Some(Vec::new()) } else { None };
    }

    let is_inside = |x: f32, y: f32| -> bool {
        let dx = x - cx;
        let dy = y - cy;
        dx * dx + dy * dy <= r_sq
    };

    let mut pieces: Vec<Vec<StrokeSample>> = Vec::new();
    let mut current: Vec<StrokeSample> = Vec::with_capacity(stroke.samples.len().min(32));
    let mut hit = false;

    for w in stroke.samples.windows(2) {
        let a = w[0];
        let b = w[1];
        let a_in = is_inside(a.x, a.y);
        let b_in = is_inside(b.x, b.y);

        let (hits, n_hits) = segment_circle_intersections(a.x, a.y, b.x, b.y, cx, cy, r_sq);
        if a_in || b_in || n_hits > 0 {
            hit = true;
        }

        match (a_in, b_in) {
            (true, true) => {
                // Entire segment is inside the eraser -> finalize any active piece
                if current.len() >= 2 {
                    pieces.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            }
            (false, false) => {
                if n_hits == 2 {
                    // Segment enters and exits the eraser circle!
                    let t1 = hits[0];
                    let t2 = hits[1];
                    if current.is_empty() {
                        current.push(a);
                    }
                    current.push(lerp_sample(a, b, t1));
                    if current.len() >= 2 {
                        pieces.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                    current.push(lerp_sample(a, b, t2));
                    current.push(b);
                } else {
                    if current.is_empty() {
                        current.push(a);
                    }
                    current.push(b);
                }
            }
            (false, true) => {
                // Leaves outside and enters eraser
                if current.is_empty() {
                    current.push(a);
                }
                if n_hits > 0 {
                    current.push(lerp_sample(a, b, hits[0]));
                }
                if current.len() >= 2 {
                    pieces.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
            }
            (true, false) => {
                // Exits eraser into outside
                if n_hits > 0 {
                    current.push(lerp_sample(a, b, hits[n_hits - 1]));
                }
                current.push(b);
            }
        }
    }

    if !hit {
        return None;
    }

    if current.len() >= 2 {
        pieces.push(current);
    }

    let result = pieces
        .into_iter()
        .map(|pts| {
            let mut s = Stroke {
                id: Uuid::new_v4(),
                tool: stroke.tool,
                color: stroke.color,
                base_width_mm: stroke.base_width_mm,
                z_layer: stroke.z_layer,
                aabb: Aabb::empty(),
                samples: std::sync::Arc::new(pts),
                pencil_grade: stroke.pencil_grade,
                brush: stroke.brush,
                audio_clip_id: stroke.audio_clip_id,
                audio_offset_ms: stroke.audio_offset_ms,
                group_id: stroke.group_id,
                layer_id: stroke.layer_id,
            };
            s.recompute_aabb();
            s
        })
        .collect();

    Some(result)
}

fn lerp_sample(a: StrokeSample, b: StrokeSample, t: f32) -> StrokeSample {
    StrokeSample {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * t,
        tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * t,
        timestamp_ms: a.timestamp_ms
            + ((b.timestamp_ms.saturating_sub(a.timestamp_ms)) as f32 * t) as u64,
    }
}

/// Returns up to 2 sorted parameter values `t in [0, 1]` where segment A->B intersects circle (cx, cy, sqrt(r_sq)).
#[inline]
fn segment_circle_intersections(
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    cx: f32,
    cy: f32,
    r_sq: f32,
) -> ([f32; 2], usize) {
    let dx = bx - ax;
    let dy = by - ay;
    let fx = ax - cx;
    let fy = ay - cy;

    let a = dx * dx + dy * dy;
    if a < 1e-8 {
        return ([0.0, 0.0], 0);
    }
    let b = 2.0 * (fx * dx + fy * dy);
    let c = fx * fx + fy * fy - r_sq;

    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        return ([0.0, 0.0], 0);
    }

    let sqrt_d = disc.sqrt();
    let inv_2a = 0.5 / a;
    let t1 = (-b - sqrt_d) * inv_2a;
    let t2 = (-b + sqrt_d) * inv_2a;

    let mut out = [0.0f32; 2];
    let mut len = 0usize;
    if (0.0..=1.0).contains(&t1) {
        out[len] = t1;
        len += 1;
    }
    if (0.0..=1.0).contains(&t2) && (t2 - t1).abs() > 1e-4 {
        out[len] = t2;
        len += 1;
    }
    if len == 2 && out[0] > out[1] {
        out.swap(0, 1);
    }
    (out, len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ink::{PenTool, RgbaColor};

    #[test]
    fn precision_eraser_splits_stroke_in_two() {
        let samples = vec![
            StrokeSample { x: 0.0, y: 0.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
            StrokeSample { x: 20.0, y: 0.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 100 },
        ];
        let stroke = Stroke::new(PenTool::FountainPen, RgbaColor::rgb(0, 0, 0), 0.5, samples);
        let split = split_stroke_by_circle(&stroke, 10.0, 0.0, 2.0).expect("should split");
        assert_eq!(split.len(), 2);
        assert!((split[0].samples.last().unwrap().x - 8.0).abs() < 0.1);
        assert!((split[1].samples.first().unwrap().x - 12.0).abs() < 0.1);
    }

    #[test]
    fn apply_eraser_path_matches_sequential_apply_eraser() {
        let mk_samples = |y: f32| -> Vec<StrokeSample> {
            (0..=10)
                .map(|i| StrokeSample {
                    x: i as f32 * 4.0,
                    y,
                    pressure: 0.6,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    timestamp_ms: i * 10,
                })
                .collect()
        };
        let strokes_orig = vec![
            Stroke::new(PenTool::FountainPen, RgbaColor::rgb(0, 0, 0), 0.6, mk_samples(10.0)),
            Stroke::new(PenTool::Highlighter, RgbaColor::rgb(255, 255, 0), 2.0, mk_samples(15.0)),
            Stroke::new(PenTool::FountainPen, RgbaColor::rgb(0, 0, 255), 0.6, mk_samples(40.0)),
        ];
        let centers = [(10.0, 10.0), (14.0, 10.0), (18.0, 10.0), (22.0, 15.0)];

        for mode in [EraserMode::Precision, EraserMode::WholeStroke, EraserMode::HighlighterOnly] {
            let mut seq = strokes_orig.clone();
            let mut qt_seq = StrokeQuadtree::build(210.0, 297.0, &seq);
            let mut seq_changed = false;
            for &(cx, cy) in &centers {
                if apply_eraser(&mut seq, &qt_seq, cx, cy, 3.0, mode) {
                    seq_changed = true;
                    qt_seq = StrokeQuadtree::build(210.0, 297.0, &seq);
                }
            }

            let mut batch = strokes_orig.clone();
            let qt_batch = StrokeQuadtree::build(210.0, 297.0, &batch);
            let batch_changed = apply_eraser_path(&mut batch, &qt_batch, &centers, 3.0, mode);

            assert_eq!(batch_changed, seq_changed, "mode={mode:?}");
            assert_eq!(batch.len(), seq.len(), "mode={mode:?} len mismatch");
            for (b, s) in batch.iter().zip(&seq) {
                assert_eq!(b.samples.len(), s.samples.len(), "mode={mode:?}");
                assert_eq!(b.tool, s.tool);
            }
        }
    }

    #[test]
    fn text_review_eraser_only_removes_touched_markups() {
        use crate::model::ink::{TextMarkup, TextMarkupKind};
        let mk = |y0: f32, y1: f32| TextMarkup {
            id: Uuid::new_v4(),
            kind: TextMarkupKind::Highlight,
            quads_mm: vec![[10.0, y0, 40.0, y1]],
            color: RgbaColor::new(255, 230, 0, 140),
            opacity: 1.0,
            text_excerpt: String::new(),
            note: String::new(),
            author: String::new(),
            created_at: chrono::Utc::now(),
            replies: Vec::new(),
            layer_id: None,
            custom_fields: Default::default(),
        };
        let mut markups = vec![mk(10.0, 16.0), mk(60.0, 66.0)];
        assert!(!erase_text_markups_path(&mut markups, &[(20.0, 40.0)], 2.0));
        assert_eq!(markups.len(), 2);
        assert!(erase_text_markups_path(&mut markups, &[(25.0, 13.0)], 1.5));
        assert_eq!(markups.len(), 1);
        assert!((markups[0].quads_mm[0][1] - 60.0).abs() < 1e-3);
    }
}
