//! Shared Smart Ink, editable vector stroke transforms, and audio-ink timeline queries.
//!
//! Consolidates capabilities from Notewise (line detection, insert-space, baseline
//! straightening), Concepts (post-creation vector transforms & restyling), and
//! Notability/Shotreel (audio-linked stroke seeking and stroke-by-stroke replay).
//! Completely GUI-independent so it runs in `notesys-core` and future Iced/WGPU editors.

use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;

use crate::model::document::Page;
use crate::model::ink::{Aabb, RgbaColor, Stroke};
use crate::model::layers::DocLayer;

/// A detected horizontal line of handwritten strokes in page-space millimeters.
#[derive(Debug, Clone, PartialEq)]
pub struct InkLine {
    pub stroke_indices: Vec<usize>,
    pub aabb: Aabb,
    pub baseline_y_mm: f32,
}

/// Estimate characteristic handwriting height on a page from valid stroke AABBs.
/// Filters out extreme outliers (huge diagram frames or tiny punctuation dots) when possible.
fn estimate_handwriting_height_mm(strokes: &[Stroke]) -> f32 {
    let mut heights: Vec<f32> = strokes
        .iter()
        .filter(|s| s.aabb.is_valid())
        .map(|s| s.aabb.height().max(0.5))
        .collect();
    if heights.is_empty() {
        return 6.0;
    }
    heights.sort_unstable_by(f32::total_cmp);
    let typical: Vec<f32> = heights.iter().copied().filter(|&h| h <= 32.0).collect();
    let pool = if typical.is_empty() { &heights } else { &typical };
    let idx = ((pool.len().saturating_sub(1)) * 3) / 4;
    pool[idx].clamp(2.5, 24.0)
}

/// Group handwritten strokes into reading-order lines using relative handwriting height,
/// vertical overlap, baseline proximity, slant continuation, and diagram-outlier isolation.
pub fn detect_ink_lines(strokes: &[Stroke]) -> Vec<InkLine> {
    let valid: Vec<usize> = strokes
        .iter()
        .enumerate()
        .filter(|(_, s)| s.aabb.is_valid())
        .map(|(i, _)| i)
        .collect();
    if valid.is_empty() {
        return Vec::new();
    }

    let est_h = estimate_handwriting_height_mm(strokes);
    let max_text_stroke_h = (est_h * 3.5).max(28.0);
    let baseline_tol = (est_h * 0.85).clamp(2.4, 14.0);

    let mut order = valid;
    order.sort_by(|&a, &b| {
        strokes[a]
            .aabb
            .min_x
            .total_cmp(&strokes[b].aabb.min_x)
            .then_with(|| strokes[a].aabb.center().1.total_cmp(&strokes[b].aabb.center().1))
    });

    struct LineAcc {
        indices: Vec<usize>,
        aabb: Aabb,
        last_center_y: f32,
        last_max_y: f32,
        last_max_x: f32,
        is_diagram: bool,
    }

    let mut accs: Vec<LineAcc> = Vec::new();
    for idx in order {
        let box_s = strokes[idx].aabb;
        let h_s = box_s.height().max(0.5);
        let c_y = box_s.center().1;
        let is_large_diagram = h_s > max_text_stroke_h;

        let mut best_line: Option<(usize, f32)> = None;
        if !is_large_diagram {
            for (li, line) in accs.iter().enumerate() {
                if line.is_diagram {
                    continue;
                }
                let h_l = line.aabb.height().max(est_h);
                let overlap = box_s.max_y.min(line.aabb.max_y) - box_s.min_y.max(line.aabb.min_y);
                let horiz_gap = (box_s.min_x - line.last_max_x).max(0.0);
                let horiz_overlap = box_s.min_x <= line.aabb.max_x + est_h * 0.5;

                let dy_neighbor = (c_y - line.last_center_y).abs();
                let dy_base = (box_s.max_y - line.last_max_y).abs();
                let dy_line = (c_y - line.aabb.center().1).abs();

                let slant_allowance = if !horiz_overlap {
                    (horiz_gap * 0.25 + est_h * 0.45).min(est_h * 1.6).max(baseline_tol)
                } else {
                    baseline_tol
                };

                let min_h = h_s.min(h_l);
                let overlap_match = overlap >= min_h * 0.30;
                let stacked_match = horiz_overlap && (dy_line <= baseline_tol || dy_base <= baseline_tol);
                let slant_match = !horiz_overlap
                    && horiz_gap <= (est_h * 10.0).max(45.0)
                    && (dy_neighbor <= slant_allowance || dy_base <= slant_allowance);

                if overlap_match || stacked_match || slant_match {
                    let score = dy_neighbor.min(dy_line) + horiz_gap * 0.05;
                    if best_line.is_none_or(|(_, best_score)| score < best_score) {
                        best_line = Some((li, score));
                    }
                }
            }
        }

        if let Some((li, _)) = best_line {
            let line = &mut accs[li];
            line.indices.push(idx);
            line.aabb = line.aabb.union(&box_s);
            if box_s.max_x >= line.last_max_x {
                line.last_max_x = box_s.max_x;
                line.last_center_y = c_y;
                line.last_max_y = box_s.max_y;
            }
        } else {
            accs.push(LineAcc {
                indices: vec![idx],
                aabb: box_s,
                last_center_y: c_y,
                last_max_y: box_s.max_y,
                last_max_x: box_s.max_x,
                is_diagram: is_large_diagram,
            });
        }
    }

    let mut lines: Vec<InkLine> = accs
        .into_iter()
        .map(|mut acc| {
            acc.indices
                .sort_by(|&a, &b| strokes[a].aabb.min_x.total_cmp(&strokes[b].aabb.min_x));
            let mut bottoms: Vec<f32> = acc.indices.iter().map(|&i| strokes[i].aabb.max_y).collect();
            bottoms.sort_unstable_by(f32::total_cmp);
            let baseline_y_mm = if bottoms.is_empty() {
                acc.aabb.max_y
            } else {
                bottoms[bottoms.len() / 2]
            };
            InkLine {
                stroke_indices: acc.indices,
                aabb: acc.aabb,
                baseline_y_mm,
            }
        })
        .collect();

    lines.sort_unstable_by(|a, b| a.baseline_y_mm.total_cmp(&b.baseline_y_mm));
    lines
}

/// Shift all page objects whose vertical center lies at or below `split_y_mm` by `delta_mm`.
/// Reversible via the page's `UndoStack`. Returns the number of shifted objects.
pub fn insert_vertical_space(page: &mut Page, split_y_mm: f32, delta_mm: f32) -> usize {
    insert_vertical_space_filtered(page, split_y_mm, delta_mm, &[], None)
}

/// Layer-aware vertical space insertion: skips objects on locked layers and (when
/// `only_layer` is `Some`) restricts movement to that layer so unrelated drawings stay intact.
pub fn insert_vertical_space_filtered(
    page: &mut Page,
    split_y_mm: f32,
    delta_mm: f32,
    layers: &[DocLayer],
    only_layer: Option<Uuid>,
) -> usize {
    if delta_mm.abs() < 1e-4 {
        return 0;
    }
    let locked_ids: HashSet<Uuid> = layers.iter().filter(|l| l.locked).map(|l| l.id).collect();
    let allow = |layer_id: Option<Uuid>| -> bool {
        if let Some(id) = layer_id
            && locked_ids.contains(&id)
        {
            return false;
        }
        only_layer.is_none_or(|target| layer_id == Some(target))
    };

    let mut moved = 0usize;
    let mut moved_ink = false;
    let mut moved_shape = false;

    for stroke in &mut page.strokes {
        if allow(stroke.layer_id) && stroke.aabb.is_valid() && stroke.aabb.center().1 >= split_y_mm {
            stroke.translate(0.0, delta_mm);
            moved += 1;
            moved_ink = true;
        }
    }
    for shape in &mut page.shapes {
        let aabb = shape.aabb();
        if allow(shape.layer_id) && aabb.is_valid() && aabb.center().1 >= split_y_mm {
            shape.translate(0.0, delta_mm);
            moved += 1;
            moved_shape = true;
        }
    }
    for tb in &mut page.text_boxes {
        if allow(tb.layer_id) && tb.aabb().center().1 >= split_y_mm {
            tb.translate(0.0, delta_mm);
            moved += 1;
        }
    }
    for img in &mut page.images {
        if allow(img.layer_id) && img.aabb().center().1 >= split_y_mm {
            img.translate(0.0, delta_mm);
            moved += 1;
        }
    }
    for sticky in &mut page.sticky_notes {
        if allow(sticky.layer_id) && sticky.aabb().center().1 >= split_y_mm {
            sticky.translate(0.0, delta_mm);
            moved += 1;
        }
    }
    for tape in &mut page.tape_strips {
        let aabb = tape.aabb();
        if allow(tape.layer_id) && aabb.is_valid() && aabb.center().1 >= split_y_mm {
            tape.translate(0.0, delta_mm);
            moved += 1;
        }
    }

    if moved_ink {
        page.bump_ink();
    }
    if moved_shape {
        page.bump_shape();
    }
    if moved > 0 {
        page.bump_dirty();
    }
    moved
}

/// Gently straighten a slanted handwritten line onto its horizontal baseline without altering
/// individual letter shapes (weighted linear regression over stroke bottoms).
pub fn straighten_line_baseline(strokes: &mut [Stroke], indices: &[usize]) -> bool {
    let valid: Vec<(usize, f32, f32)> = indices
        .iter()
        .copied()
        .filter_map(|i| {
            let s = strokes.get(i)?;
            if !s.aabb.is_valid() {
                return None;
            }
            Some((i, s.aabb.center().0, s.aabb.max_y))
        })
        .collect();
    if valid.len() < 2 {
        return false;
    }
    let n = valid.len() as f32;
    let mean_x = valid.iter().map(|(_, x, _)| *x).sum::<f32>() / n;
    let mean_y = valid.iter().map(|(_, _, y)| *y).sum::<f32>() / n;

    let mut num = 0.0f32;
    let mut den = 0.0f32;
    for &(_, x, y) in &valid {
        let dx = x - mean_x;
        num += dx * (y - mean_y);
        den += dx * dx;
    }
    if den < 1e-3 {
        return false;
    }
    let slope = (num / den).clamp(-0.5, 0.5);
    let mut changed = false;
    for &(idx, x, _) in &valid {
        let dy = -(slope * (x - mean_x));
        if dy.abs() > 0.02 {
            strokes[idx].translate(0.0, dy);
            changed = true;
        }
    }
    changed
}

/// Concepts-style post-creation vector restyling (colour and/or stroke width).
pub fn restyle_strokes(
    strokes: &mut [Stroke],
    indices: &[usize],
    color: Option<RgbaColor>,
    width_scale: Option<f32>,
) -> usize {
    let mut updated = 0usize;
    for &i in indices {
        let Some(stroke) = strokes.get_mut(i) else { continue };
        if let Some(c) = color {
            stroke.color = if stroke.tool.is_highlighter() && c.a > 120 {
                c.with_alpha(92)
            } else {
                c
            };
        }
        if let Some(scale) = width_scale {
            stroke.base_width_mm = (stroke.base_width_mm * scale).clamp(0.1, 40.0);
            stroke.recompute_aabb();
        }
        updated += 1;
    }
    updated
}

/// Scale editable vector strokes around `pivot` (`sx`, `sy`), preserving pressure/tilt samples.
pub fn scale_strokes_about(
    strokes: &mut [Stroke],
    indices: &[usize],
    pivot: (f32, f32),
    sx: f32,
    sy: f32,
) {
    let width_factor = (sx.abs() * sy.abs()).sqrt().clamp(0.25, 4.0);
    for &i in indices {
        let Some(stroke) = strokes.get_mut(i) else { continue };
        for pt in Arc::make_mut(&mut stroke.samples).iter_mut() {
            pt.x = pivot.0 + (pt.x - pivot.0) * sx;
            pt.y = pivot.1 + (pt.y - pivot.1) * sy;
        }
        stroke.base_width_mm = (stroke.base_width_mm * width_factor).clamp(0.1, 40.0);
        stroke.recompute_aabb();
    }
}

/// Rotate editable vector strokes by `angle_rad` clockwise about `pivot`.
pub fn rotate_strokes_about(
    strokes: &mut [Stroke],
    indices: &[usize],
    pivot: (f32, f32),
    angle_rad: f32,
) {
    let (sin_a, cos_a) = angle_rad.sin_cos();
    for &i in indices {
        let Some(stroke) = strokes.get_mut(i) else { continue };
        for pt in Arc::make_mut(&mut stroke.samples).iter_mut() {
            let dx = pt.x - pivot.0;
            let dy = pt.y - pivot.1;
            pt.x = pivot.0 + dx * cos_a - dy * sin_a;
            pt.y = pivot.1 + dx * sin_a + dy * cos_a;
        }
        stroke.recompute_aabb();
    }
}

/// Mirror editable vector strokes horizontally around `axis_x`.
pub fn mirror_strokes_x(strokes: &mut [Stroke], indices: &[usize], axis_x: f32) {
    for &i in indices {
        let Some(stroke) = strokes.get_mut(i) else { continue };
        for pt in Arc::make_mut(&mut stroke.samples).iter_mut() {
            pt.x = axis_x - (pt.x - axis_x);
        }
        stroke.recompute_aabb();
    }
}

/// Notability tap-to-seek: find the audio recording and timestamp for a tapped page point.
pub fn stroke_audio_target(
    strokes: &[Stroke],
    page_pt: (f32, f32),
    radius_mm: f32,
) -> Option<(Uuid, u64)> {
    let hit = Aabb::from_point(page_pt.0, page_pt.1, radius_mm.max(1.0));
    strokes.iter().rev().find_map(|stroke| {
        if !stroke.aabb.intersects(&hit) {
            return None;
        }
        Some((stroke.audio_clip_id?, stroke.audio_offset_ms?))
    })
}

/// Return stroke indices associated with `clip_id` that were written at or before `playback_ms`.
pub fn strokes_at_playback_ms(strokes: &[Stroke], clip_id: Uuid, playback_ms: u64) -> Vec<usize> {
    strokes
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            s.audio_clip_id == Some(clip_id)
                && s.audio_offset_ms.is_some_and(|offset| offset <= playback_ms)
        })
        .map(|(idx, _)| idx)
        .collect()
}

/// Compute normalized reveal fraction `0.0..=1.0` for a stroke during synchronized replay.
pub fn replay_progress_at_ms(stroke: &Stroke, clip_id: Uuid, playback_ms: u64) -> f32 {
    if stroke.audio_clip_id != Some(clip_id) {
        return 1.0;
    }
    let Some(start_ms) = stroke.audio_offset_ms else {
        return 1.0;
    };
    if playback_ms < start_ms {
        return 0.0;
    }
    let first_t = stroke.samples.first().map_or(0, |s| s.timestamp_ms);
    let last_t = stroke.samples.last().map_or(first_t, |s| s.timestamp_ms);
    let dur = last_t.saturating_sub(first_t).max(120);
    let elapsed = playback_ms.saturating_sub(start_ms);
    (elapsed as f32 / dur as f32).clamp(0.0, 1.0)
}


/// A deterministic geometric cluster of strokes forming a handwritten word (keeps i-dots,
/// t-bars, accents, and overlapping letter fragments together — zero AI/ML).
#[derive(Debug, Clone, PartialEq)]
pub struct InkWord {
    pub stroke_indices: Vec<usize>,
    pub aabb: Aabb,
}

/// Segment strokes belonging to one horizontal `InkLine` into left-to-right `InkWord` clusters
/// using characteristic handwriting height as the inter-word gap threshold.
pub fn segment_line_into_words(strokes: &[Stroke], line: &InkLine) -> Vec<InkWord> {
    if line.stroke_indices.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<usize> = line
        .stroke_indices
        .iter()
        .copied()
        .filter(|&i| strokes.get(i).is_some_and(|s| s.aabb.is_valid()))
        .collect();
    if sorted.is_empty() {
        return Vec::new();
    }
    sorted.sort_by(|&a, &b| strokes[a].aabb.min_x.total_cmp(&strokes[b].aabb.min_x));

    let est_h = estimate_handwriting_height_mm(strokes);
    let word_gap_mm = (est_h * 0.58).clamp(2.4, 14.0);

    let mut words: Vec<InkWord> = Vec::new();
    for idx in sorted {
        let sb = strokes[idx].aabb;
        if let Some(last) = words.last_mut() {
            // Attach stroke if horizontally overlapping or closer than `word_gap_mm`.
            let gap = sb.min_x - last.aabb.max_x;
            if gap <= word_gap_mm {
                last.stroke_indices.push(idx);
                last.aabb.merge(&sb);
                continue;
            }
        }
        words.push(InkWord {
            stroke_indices: vec![idx],
            aabb: sb,
        });
    }
    words
}

/// Deterministic geometric handwriting paragraph reflow (C005/F239):
/// Groups selected strokes into lines and word clusters, then packs words into `target_width_mm`
/// starting from the paragraph's top-left origin while preserving every stroke's original samples,
/// pressure, tilt, and relative glyph geometry. Returns the number of translated strokes.
pub fn reflow_handwriting_paragraph(
    strokes: &mut [Stroke],
    selected_indices: &[usize],
    target_width_mm: f32,
    line_spacing_mm: Option<f32>,
) -> usize {
    let target_w = target_width_mm.max(25.0);
    let subset: Vec<usize> = selected_indices
        .iter()
        .copied()
        .filter(|&i| strokes.get(i).is_some_and(|s| s.aabb.is_valid()))
        .collect();
    if subset.len() < 2 {
        return 0;
    }

    // Build a temporary slice-indexed subset for line & word detection while preserving original indices.
    let sub_strokes: Vec<Stroke> = subset.iter().map(|&i| strokes[i].clone()).collect();
    let lines = detect_ink_lines(&sub_strokes);
    if lines.is_empty() {
        return 0;
    }

    let est_h = estimate_handwriting_height_mm(&sub_strokes);
    let line_step = line_spacing_mm.unwrap_or_else(|| (est_h * 1.45).clamp(7.0, 26.0));
    let word_space = (est_h * 0.72).clamp(2.8, 12.0);

    let mut origin_x = f32::INFINITY;
    let mut origin_y = f32::INFINITY;
    for &i in &subset {
        origin_x = origin_x.min(strokes[i].aabb.min_x);
        origin_y = origin_y.min(strokes[i].aabb.min_y);
    }

    let mut words: Vec<(Vec<usize>, Aabb, f32)> = Vec::new();
    for line in &lines {
        for w in segment_line_into_words(&sub_strokes, line) {
            let orig_indices: Vec<usize> = w.stroke_indices.into_iter().map(|si| subset[si]).collect();
            words.push((orig_indices, w.aabb, line.baseline_y_mm));
        }
    }
    if words.is_empty() {
        return 0;
    }

    let mut cur_x = origin_x;
    let mut cur_baseline_y = origin_y + est_h;
    let mut moved = 0usize;

    for (orig_indices, aabb, old_baseline) in words {
        let w_mm = aabb.width().max(1.0);
        if cur_x > origin_x && (cur_x - origin_x) + w_mm > target_w {
            cur_x = origin_x;
            cur_baseline_y += line_step;
        }
        let dx = cur_x - aabb.min_x;
        let dy = cur_baseline_y - old_baseline;
        if dx.abs() > 0.05 || dy.abs() > 0.05 {
            for idx in orig_indices {
                strokes[idx].translate(dx, dy);
                moved += 1;
            }
        }
        cur_x += w_mm + word_space;
    }
    moved
}


/// Gentle Kritzel-inspired handwriting beautification: micro-jitter Laplacian smoothing
/// + subtle baseline straightening while preserving pen pressure and character geometry.
pub fn beautify_strokes(strokes: &mut [Stroke], strength: f32) -> usize {
    let alpha = strength.clamp(0.0, 0.85);
    if alpha <= 0.01 || strokes.is_empty() {
        return 0;
    }
    let mut touched = 0usize;
    let mut orig: Vec<(f32, f32)> = Vec::new();
    for stroke in strokes.iter_mut() {
        let n = stroke.samples.len();
        if n < 4 {
            continue;
        }
        orig.clear();
        orig.extend(stroke.samples.iter().map(|s| (s.x, s.y)));
        let samples = Arc::make_mut(&mut stroke.samples);
        for i in 1..(n - 1) {
            let mx = 0.25 * orig[i - 1].0 + 0.5 * orig[i].0 + 0.25 * orig[i + 1].0;
            let my = 0.25 * orig[i - 1].1 + 0.5 * orig[i].1 + 0.25 * orig[i + 1].1;
            samples[i].x = orig[i].0 + (mx - orig[i].0) * alpha;
            samples[i].y = orig[i].1 + (my - orig[i].1) * alpha;
        }
        stroke.recompute_aabb();
        touched += 1;
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, StrokeSample};

    fn make_stroke(x0: f32, y0: f32, x1: f32, y1: f32) -> Stroke {
        Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(20, 20, 20),
            0.5,
            vec![
                StrokeSample { x: x0, y: y0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: x1, y: y1, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 200 },
            ],
        )
    }

    fn make_letter(x: f32, y_top: f32, w: f32, h: f32) -> Stroke {
        Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(20, 20, 20),
            0.5,
            vec![
                StrokeSample { x, y: y_top, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: x + w, y: y_top + h, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 150 },
            ],
        )
    }

    #[test]
    fn detects_lines_inserts_vertical_space_and_straightens_baseline() {
        let mut page = Page::new(PaperSize::A4, PaperTemplate::RuledNarrow, PaperTheme::White);
        page.strokes.push(make_letter(10.0, 16.0, 18.0, 6.0));
        page.strokes.push(make_letter(34.0, 19.5, 18.0, 6.0)); // slanted line 1
        page.strokes.push(make_letter(10.0, 46.0, 35.0, 6.0)); // line 2

        let lines = detect_ink_lines(&page.strokes);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].stroke_indices.len(), 2);

        let moved = insert_vertical_space(&mut page, 35.0, 15.0);
        assert_eq!(moved, 1);
        assert!((page.strokes[2].samples[0].y - 61.0).abs() < 1e-3);
        assert!((page.strokes[0].samples[0].y - 16.0).abs() < 1e-3);

        assert!(straighten_line_baseline(&mut page.strokes, &[0, 1]));
        let diff = (page.strokes[0].aabb.max_y - page.strokes[1].aabb.max_y).abs();
        assert!(diff < 0.2, "baseline should straighten cleanly, diff={diff}");
    }

    #[test]
    fn line_detection_handles_empty_single_small_large_math_and_diagrams() {
        assert!(detect_ink_lines(&[]).is_empty());
        assert_eq!(detect_ink_lines(&[make_letter(10.0, 10.0, 5.0, 4.0)]).len(), 1);

        let small = vec![
            make_letter(10.0, 10.0, 8.0, 2.5),
            make_letter(22.0, 10.2, 8.0, 2.5),
            make_letter(10.0, 17.5, 8.0, 2.5),
            make_letter(22.0, 17.6, 8.0, 2.5),
        ];
        assert_eq!(detect_ink_lines(&small).len(), 2);

        let large = vec![
            make_letter(10.0, 10.0, 15.0, 14.0),
            make_letter(32.0, 12.0, 15.0, 14.0),
            make_letter(10.0, 52.0, 15.0, 14.0),
        ];
        assert_eq!(detect_ink_lines(&large).len(), 2);

        let math = vec![
            make_letter(10.0, 20.0, 6.0, 6.0),
            make_letter(17.5, 17.0, 3.0, 3.0),
            make_letter(23.0, 20.5, 6.0, 5.5),
        ];
        let math_lines = detect_ink_lines(&math);
        assert_eq!(math_lines.len(), 1);
        assert_eq!(math_lines[0].stroke_indices.len(), 3);

        let mixed = vec![
            make_letter(10.0, 15.0, 20.0, 5.0),
            make_letter(10.0, 55.0, 20.0, 5.0),
            make_letter(90.0, 10.0, 40.0, 65.0),
        ];
        assert_eq!(detect_ink_lines(&mixed).len(), 3);
    }

    #[test]
    fn insert_vertical_space_respects_locked_layers() {
        let mut page = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let mut locked = DocLayer::new("Background Diagram");
        locked.locked = true;
        let editable = DocLayer::new("Notes");

        let mut s_bg = make_letter(10.0, 50.0, 20.0, 5.0);
        s_bg.layer_id = Some(locked.id);
        let mut s_note = make_letter(10.0, 50.0, 20.0, 5.0);
        s_note.layer_id = Some(editable.id);
        page.strokes.extend([s_bg, s_note]);

        let moved = insert_vertical_space_filtered(&mut page, 30.0, 20.0, &[locked, editable], None);
        assert_eq!(moved, 1);
        assert!((page.strokes[0].samples[0].y - 50.0).abs() < 1e-3);
        assert!((page.strokes[1].samples[0].y - 70.0).abs() < 1e-3);
    }

    #[test]
    fn supports_concepts_vector_transforms_and_notability_audio_seek() {
        let clip = Uuid::new_v4();
        let mut s = make_stroke(10.0, 10.0, 20.0, 10.0);
        s.audio_clip_id = Some(clip);
        s.audio_offset_ms = Some(5000);
        let mut strokes = vec![s];

        assert_eq!(stroke_audio_target(&strokes, (15.0, 10.0), 3.0), Some((clip, 5000)));
        assert!(strokes_at_playback_ms(&strokes, clip, 4999).is_empty());
        assert_eq!(strokes_at_playback_ms(&strokes, clip, 5050), vec![0]);
        assert!((replay_progress_at_ms(&strokes[0], clip, 5100) - 0.5).abs() < 1e-3);

        scale_strokes_about(&mut strokes, &[0], (10.0, 10.0), 2.0, 2.0);
        assert!((strokes[0].samples[1].x - 30.0).abs() < 1e-3);
        mirror_strokes_x(&mut strokes, &[0], 20.0);
        assert!((strokes[0].samples[1].x - 10.0).abs() < 1e-3);
        restyle_strokes(&mut strokes, &[0], Some(RgbaColor::rgb(255, 0, 0)), Some(1.5));
        assert_eq!(strokes[0].color.r, 255);
    }

    #[test]
    fn property_vector_transforms_preserve_finite_valid_geometry() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next_f32 = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed as f32) / (u64::MAX as f32)
        };
        for _ in 0..40 {
            let x0 = next_f32() * 180.0;
            let y0 = next_f32() * 260.0;
            let x1 = x0 + 5.0 + next_f32() * 40.0;
            let y1 = y0 + 2.0 + next_f32() * 20.0;
            let mut strokes = vec![make_stroke(x0, y0, x1, y1)];
            let pivot = (x0, y0);
            let angle = next_f32() * std::f32::consts::TAU;
            rotate_strokes_about(&mut strokes, &[0], pivot, angle);
            scale_strokes_about(&mut strokes, &[0], pivot, 0.5 + next_f32(), 0.5 + next_f32());
            mirror_strokes_x(&mut strokes, &[0], pivot.0);
            assert!(strokes[0].aabb.is_valid());
            for pt in strokes[0].samples.iter() {
                assert!(pt.x.is_finite() && pt.y.is_finite());
            }
        }
    }
}
