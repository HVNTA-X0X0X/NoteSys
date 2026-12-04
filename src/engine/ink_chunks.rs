//! Chunked retained ink display list (`dot-0.6.0` architecture).
//!
//! Strokes on a page are partitioned into immutable chunks of [`CHUNK_SIZE`] (48) strokes,
//! tessellated once at stepped logarithmic LOD scales (`lod_for_scale`) and cached by
//! `(page_id, lod_bucket, dark_ink)`. Adding new strokes only rebuilds the tail incomplete chunk;
//! zooming within an LOD bucket rescales cached geometry in-place; panning frustum-culls whole
//! chunks via their combined AABB; and lasso lifting skips selected IDs without cache churn.

use std::cell::RefCell;

use egui::Painter;
use rustc_hash::{FxHashMap, FxHashSet};
use uuid::Uuid;

use crate::model::ink::{Aabb, PenTool, Stroke};
use crate::model::layers::{DocLayer, is_layer_visible};

use super::smoothing::{Part, emit_parts_scaled, is_dark_ink, paint_stroke, set_dark_ink, tessellate_stroke};

/// Number of committed strokes grouped into each retained display chunk.
pub const CHUNK_SIZE: usize = 48;

/// Stepped logarithmic LOD bucket for `px_per_mm` so smooth pinch/wheel zoom reuses geometry.
#[inline]
pub fn lod_for_scale(px_per_mm: f32) -> i8 {
    let clamped = px_per_mm.clamp(0.25, 32.0);
    (clamped.ln() * 4.5).round().clamp(-8.0, 18.0) as i8
}

/// Canonical `px_per_mm` used when tessellating strokes for `lod_bucket`.
#[inline]
pub fn bucket_px_per_mm(lod_bucket: i8) -> f32 {
    (f32::from(lod_bucket) / 4.5).exp()
}

#[inline]
fn stroke_fingerprint(s: &Stroke) -> u64 {
    let mut h = (s.id.as_u128() as u64) ^ ((s.id.as_u128() >> 64) as u64).rotate_left(13);
    h ^= (s.samples.len() as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (s.aabb.min_x.to_bits() as u64).rotate_left(7);
    h ^= (s.aabb.max_y.to_bits() as u64).rotate_left(19);
    h ^= u64::from(u32::from_le_bytes([s.color.r, s.color.g, s.color.b, s.color.a]));
    h ^= (s.base_width_mm.to_bits() as u64).rotate_left(29);
    h ^= (s.tool as u64).rotate_left(41);
    h
}

struct ChunkStroke {
    id: Uuid,
    is_highlighter: bool,
    layer_id: Option<Uuid>,
    parts: Vec<Part>,
}

struct InkChunk {
    aabb: Aabb,
    fingerprints: Vec<u64>,
    items: Vec<ChunkStroke>,
    has_textured: bool,
}

struct PageChunkSet {
    lod_bucket: i8,
    base_px_per_mm: f32,
    dark_ink: bool,
    chunks: Vec<InkChunk>,
    last_used_frame: u64,
}

thread_local! {
    static CHUNK_CACHE: RefCell<(u64, FxHashMap<Uuid, PageChunkSet>)> =
        RefCell::new((0, FxHashMap::default()));
}

/// Advance the chunk cache frame counter and evict idle pages cleanly.
pub fn begin_frame() {
    CHUNK_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        guard.0 += 1;
        let frame = guard.0;
        if frame.is_multiple_of(120) && guard.1.len() > 8 {
            guard.1.retain(|_, v| frame.saturating_sub(v.last_used_frame) < 480);
        }
    });
}

/// Immediately drop cached display chunks for closed pages so memory returns cleanly.
pub fn evict_pages(page_ids: &[Uuid]) {
    if page_ids.is_empty() {
        return;
    }
    CHUNK_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        for id in page_ids {
            guard.1.remove(id);
        }
    });
}

/// Clear all retained page chunks (e.g. when returning to Library with no open tabs).
pub fn clear() {
    CHUNK_CACHE.with(|cell| {
        cell.borrow_mut().1.clear();
    });
}

fn build_chunk(strokes: &[Stroke], base_px_per_mm: f32) -> InkChunk {
    let mut aabb = Aabb::empty();
    let mut fingerprints = Vec::with_capacity(strokes.len());
    let mut items = Vec::with_capacity(strokes.len());
    let mut has_textured = false;
    for s in strokes {
        aabb = aabb.union(&s.aabb);
        fingerprints.push(stroke_fingerprint(s));
        if super::smoothing::is_textured(s) {
            has_textured = true;
        }
        items.push(ChunkStroke {
            id: s.id,
            is_highlighter: s.tool == PenTool::Highlighter,
            layer_id: s.layer_id,
            parts: tessellate_stroke(None, s, base_px_per_mm, false),
        });
    }
    InkChunk {
        aabb,
        fingerprints,
        items,
        has_textured,
    }
}

/// Paint visible strokes for a page using immutable 48-stroke chunks with stepped LOD reuse,
/// chunk-level frustum culling, and O(1) `skip_ids` exclusion for selected/lifted strokes.
#[allow(clippy::too_many_arguments)]
pub fn draw_page_vector_pass(
    painter: &Painter,
    page_id: Uuid,
    strokes: &[Stroke],
    layers: &[DocLayer],
    focus_layer_id: Option<Uuid>,
    page_origin: egui::Pos2,
    px_per_mm: f32,
    dark_ink: bool,
    view_aabb: &Aabb,
    selected_ids: Option<&FxHashSet<Uuid>>,
) {
    if strokes.is_empty() || px_per_mm <= 0.0 {
        return;
    }
    let lod = lod_for_scale(px_per_mm);
    let base_px = bucket_px_per_mm(lod);
    let scale_ratio = px_per_mm / base_px;
    let num_chunks = strokes.len().div_ceil(CHUNK_SIZE);

    let prev_dark = is_dark_ink();
    set_dark_ink(dark_ink);
    CHUNK_CACHE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let frame = guard.0;
        let entry = guard.1.entry(page_id).or_insert_with(|| PageChunkSet {
            lod_bucket: lod,
            base_px_per_mm: base_px,
            dark_ink,
            chunks: Vec::with_capacity(num_chunks),
            last_used_frame: frame,
        });

        // Reset whole page chunk list only when LOD band or paper dark-mode flips.
        if entry.lod_bucket != lod || entry.dark_ink != dark_ink {
            entry.lod_bucket = lod;
            entry.base_px_per_mm = base_px;
            entry.dark_ink = dark_ink;
            entry.chunks.clear();
        }
        entry.last_used_frame = frame;

        if entry.chunks.len() > num_chunks {
            entry.chunks.truncate(num_chunks);
        }

        // Prefix reuse: compare only fingerprints of existing chunks; rebuild strictly dirty/new chunks.
        for ci in 0..num_chunks {
            let start = ci * CHUNK_SIZE;
            let end = (start + CHUNK_SIZE).min(strokes.len());
            let slice = &strokes[start..end];
            let matches = entry.chunks.get(ci).is_some_and(|ch| {
                ch.fingerprints.len() == slice.len()
                    && ch
                        .fingerprints
                        .iter()
                        .zip(slice.iter())
                        .all(|(&fp, st)| fp == stroke_fingerprint(st))
            });
            if !matches {
                let rebuilt = build_chunk(slice, base_px);
                if ci < entry.chunks.len() {
                    entry.chunks[ci] = rebuilt;
                } else {
                    entry.chunks.push(rebuilt);
                }
            }
        }

        // Pass 1: Highlighter underlay chunks inside frustum.
        for (ci, chunk) in entry.chunks.iter().enumerate() {
            if !chunk.aabb.intersects(view_aabb) {
                continue;
            }
            for (si, item) in chunk.items.iter().enumerate() {
                if !item.is_highlighter || !is_layer_visible(layers, focus_layer_id, item.layer_id) {
                    continue;
                }
                if selected_ids.is_some_and(|set| set.contains(&item.id)) {
                    let s = &strokes[ci * CHUNK_SIZE + si];
                    if s.aabb.intersects(view_aabb) {
                        paint_stroke(painter, s, page_origin, px_per_mm, true);
                    }
                    continue;
                }
                if chunk.has_textured && item.parts.iter().any(|p| matches!(p, Part::RawRaster { .. })) {
                    let s = &strokes[ci * CHUNK_SIZE + si];
                    if s.aabb.intersects(view_aabb) {
                        paint_stroke(painter, s, page_origin, px_per_mm, false);
                    }
                } else {
                    emit_parts_scaled(painter, &item.parts, page_origin, scale_ratio);
                }
            }
        }

        // Pass 2: Opaque ink chunks inside frustum.
        for (ci, chunk) in entry.chunks.iter().enumerate() {
            if !chunk.aabb.intersects(view_aabb) {
                continue;
            }
            for (si, item) in chunk.items.iter().enumerate() {
                if item.is_highlighter || !is_layer_visible(layers, focus_layer_id, item.layer_id) {
                    continue;
                }
                if selected_ids.is_some_and(|set| set.contains(&item.id)) {
                    let s = &strokes[ci * CHUNK_SIZE + si];
                    if s.aabb.intersects(view_aabb) {
                        paint_stroke(painter, s, page_origin, px_per_mm, true);
                    }
                    continue;
                }
                if chunk.has_textured && item.parts.iter().any(|p| matches!(p, Part::RawRaster { .. })) {
                    let s = &strokes[ci * CHUNK_SIZE + si];
                    if s.aabb.intersects(view_aabb) {
                        paint_stroke(painter, s, page_origin, px_per_mm, false);
                    }
                } else {
                    emit_parts_scaled(painter, &item.parts, page_origin, scale_ratio);
                }
            }
        }
    });
    set_dark_ink(prev_dark);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ink::{RgbaColor, StrokeSample};

    fn dummy_stroke(y: f32) -> Stroke {
        let mk = |x: f32, pressure: f32, t: u64| StrokeSample {
            x,
            y,
            pressure,
            tilt_x: 0.0,
            tilt_y: 0.0,
            timestamp_ms: t,
        };
        Stroke::new(
            PenTool::FountainPen,
            RgbaColor::new(0, 0, 0, 255),
            1.2,
            vec![mk(10.0, 0.5, 0), mk(30.0, 0.7, 16), mk(50.0, 0.6, 32)],
        )
    }

    #[test]
    fn lod_buckets_quantize_smoothly_and_keep_positive_scale() {
        let b1 = lod_for_scale(2.0);
        let b2 = lod_for_scale(2.05);
        assert_eq!(b1, b2);
        assert!(bucket_px_per_mm(b1) > 0.2);
    }

    #[test]
    fn chunk_prefix_reuse_and_skip_ids_render_without_panics() {
        let ctx = egui::Context::default();
        let pid = Uuid::new_v4();
        let mut strokes: Vec<Stroke> = (0..(CHUNK_SIZE + 5))
            .map(|i| dummy_stroke(10.0 + i as f32 * 2.0))
            .collect();
        let mut skip = FxHashSet::default();
        skip.insert(strokes[2].id);
        let view = Aabb::from_rect(0.0, 0.0, 200.0, 300.0);

        let _ = ctx.run(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            draw_page_vector_pass(
                &painter,
                pid,
                &strokes,
                &[],
                None,
                egui::Pos2::ZERO,
                2.0,
                false,
                &view,
                Some(&skip),
            );
        });

        // Append one more stroke and re-render: chunk 0 remains intact.
        strokes.push(dummy_stroke(160.0));
        let _ = ctx.run(Default::default(), |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            draw_page_vector_pass(
                &painter,
                pid,
                &strokes,
                &[],
                None,
                egui::Pos2::ZERO,
                2.04,
                false,
                &view,
                None,
            );
        });
        assert!(CHUNK_CACHE.with(|c| c.borrow().1.contains_key(&pid)));
        evict_pages(&[pid]);
        assert!(CHUNK_CACHE.with(|c| !c.borrow().1.contains_key(&pid)));
        clear();
        assert!(CHUNK_CACHE.with(|c| c.borrow().1.is_empty()));
    }
}
