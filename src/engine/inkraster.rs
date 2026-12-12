//! A software rasteriser for the triangles egui would send to the GPU. Ink that has not changed is
//! rendered once into tiles of pixels with it and then drawn as a handful of textured rectangles,
//! instead of re-sending millions of vertices every frame.
//!
//! It follows the GPU's rules so the result matches the vector path: pixel centres are the sample
//! points, vertices snap to 1/256 pixel, the top-left rule gives every pixel on a shared edge to
//! exactly one triangle (so translucent ink is never blended twice along a seam), colours are the
//! premultiplied gamma-space vertex colours interpolated linearly, and blending is
//! `src + dst * (1 - src_alpha)`.

use egui::epaint::Mesh;

pub const TILE: usize = 512;
const SUB: f32 = 256.0;

/// One triangle in physical pixels, with premultiplied RGBA vertex colours.
#[derive(Clone, Copy, Debug)]
pub struct Tri {
    pub p: [[f32; 2]; 3],
    pub c: [[u8; 4]; 3],
}

/// Append the triangles of `mesh`, shifted by `offset_pts` (points) and scaled to pixels. Textured
/// vertices are treated as their vertex colour (everything the ink pipeline emits is untextured).
pub fn mesh_to_tris(mesh: &Mesh, offset_pts: [f32; 2], ppp: f32, out: &mut Vec<Tri>) {
    out.reserve(mesh.indices.len() / 3);
    let v = &mesh.vertices;
    for t in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (v[t[0] as usize], v[t[1] as usize], v[t[2] as usize]);
        if a.color.a() == 0 && b.color.a() == 0 && c.color.a() == 0 {
            continue;
        }
        let px = |p: egui::Pos2| [(p.x + offset_pts[0]) * ppp, (p.y + offset_pts[1]) * ppp];
        out.push(Tri { p: [px(a.pos), px(b.pos), px(c.pos)], c: [a.color.to_array(), b.color.to_array(), c.color.to_array()] });
    }
}

/// A rendered texture drawn as a rectangle (pencil and imported-brush strokes): premultiplied RGBA.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

/// Something to draw, in drawing order.
#[derive(Clone, Copy, Debug)]
pub enum Item {
    Tri(Tri),
    /// `images[img]` stretched over the rectangle `[min_x, min_y, max_x, max_y]` (physical pixels).
    Img { img: usize, rect: [f32; 4] },
}

/// Pixels of one tile: premultiplied RGBA, `TILE * TILE` of them (row-major, 4 bytes each).
pub struct TileImage {
    pub tx: usize,
    pub ty: usize,
    pub rgba: Vec<u8>,
}

/// Rasterise triangles only (see [`raster_items`]).
#[cfg(test)]
pub fn raster(tris: &[Tri], width: usize, height: usize, threads: usize) -> Vec<TileImage> {
    let items: Vec<Item> = tris.iter().map(|t| Item::Tri(*t)).collect();
    raster_items(&items, &[], width, height, threads)
}

/// Rasterise `items` into tiles of a `width` x `height` pixel canvas, in order. Tiles that stay fully
/// transparent are left out. `threads` workers split the tiles between them.
#[cfg(test)]
pub fn raster_items(items: &[Item], images: &[Image], width: usize, height: usize, threads: usize) -> Vec<TileImage> {
    raster_items_filtered(items, images, width, height, threads, None)
}

/// Same as [`raster_items`], but when `only_tiles` is `Some`, only those `(tx, ty)` coordinates are
/// rasterised (used by incremental ink-cache updates when new strokes touch a few tiles).
pub fn raster_items_filtered(
    items: &[Item],
    images: &[Image],
    width: usize,
    height: usize,
    threads: usize,
    only_tiles: Option<&[(usize, usize)]>,
) -> Vec<TileImage> {
    if items.is_empty() || width == 0 || height == 0 {
        return Vec::new();
    }
    let (nx, ny) = (width.div_ceil(TILE), height.div_ceil(TILE));
    let filter_mask = only_tiles.map(|coords| {
        let mut m = vec![false; nx * ny];
        for &(tx, ty) in coords {
            if tx < nx && ty < ny {
                m[ty * nx + tx] = true;
            }
        }
        m
    });
    // Bin items into the tiles their bounding box touches, in drawing order.
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nx * ny];
    for (i, item) in items.iter().enumerate() {
        let ((x0, x1), (y0, y1)) = match item {
            Item::Tri(t) => (minmax(t.p[0][0], t.p[1][0], t.p[2][0]), minmax(t.p[0][1], t.p[1][1], t.p[2][1])),
            Item::Img { rect, .. } => ((rect[0], rect[2]), (rect[1], rect[3])),
        };
        if x1 < 0.0 || y1 < 0.0 || x0 >= width as f32 || y0 >= height as f32 {
            continue;
        }
        let tx0 = (x0.max(0.0) as usize / TILE).min(nx - 1);
        let tx1 = (x1.max(0.0) as usize / TILE).min(nx - 1);
        let ty0 = (y0.max(0.0) as usize / TILE).min(ny - 1);
        let ty1 = (y1.max(0.0) as usize / TILE).min(ny - 1);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                let idx = ty * nx + tx;
                if let Some(ref m) = filter_mask && !m[idx] {
                    continue;
                }
                bins[idx].push(i as u32);
            }
        }
    }
    let jobs: Vec<usize> = (0..nx * ny).filter(|i| !bins[*i].is_empty()).collect();
    if jobs.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<TileImage> = if threads <= 1 || jobs.len() <= 2 {
        // Sequential fast path: reuses one scratch buffer across empty tiles, avoids allocating a
        // trailing unused 1 MiB buffer on the last tile, and tracks non-empty pixels inline.
        let mut tiles = Vec::with_capacity(jobs.len());
        let mut scratch: Option<Vec<u8>> = Some(vec![0u8; TILE * TILE * 4]);
        let job_len = jobs.len();
        for (pos, idx) in jobs.into_iter().enumerate() {
            let (tx, ty) = (idx % nx, idx / nx);
            let buf = scratch.get_or_insert_with(|| vec![0u8; TILE * TILE * 4]);
            let mut wrote_any = false;
            for &ti in &bins[idx] {
                wrote_any |= match &items[ti as usize] {
                    Item::Tri(t) => draw_triangle(buf, (tx * TILE) as i32, (ty * TILE) as i32, t),
                    Item::Img { img, rect } => draw_image(buf, (tx * TILE) as i32, (ty * TILE) as i32, &images[*img], *rect),
                };
            }
            if wrote_any {
                let rgba = scratch.take().unwrap_or_default();
                tiles.push(TileImage { tx, ty, rgba });
                if pos + 1 < job_len {
                    scratch = Some(vec![0u8; TILE * TILE * 4]);
                }
            }
        }
        tiles
    } else {
        use rayon::prelude::*;
        jobs.par_iter()
            .filter_map(|&idx| {
                let (tx, ty) = (idx % nx, idx / nx);
                let mut rgba = vec![0u8; TILE * TILE * 4];
                let mut wrote_any = false;
                for &ti in &bins[idx] {
                    wrote_any |= match &items[ti as usize] {
                        Item::Tri(t) => draw_triangle(&mut rgba, (tx * TILE) as i32, (ty * TILE) as i32, t),
                        Item::Img { img, rect } => draw_image(&mut rgba, (tx * TILE) as i32, (ty * TILE) as i32, &images[*img], *rect),
                    };
                }
                wrote_any.then_some(TileImage { tx, ty, rgba })
            })
            .collect()
    };
    out.sort_unstable_by_key(|t| (t.ty, t.tx));
    out
}

/// A texture stretched over `rect`, sampled bilinearly at pixel centres (clamped at the edges), as
/// the GPU does for a textured rectangle, then blended over what is there.
fn draw_image(buf: &mut [u8], ox: i32, oy: i32, im: &Image, rect: [f32; 4]) -> bool {
    if im.w == 0 || im.h == 0 || rect[2] <= rect[0] || rect[3] <= rect[1] {
        return false;
    }
    let snap = |v: f32| (v * SUB).round() / SUB;
    let (x0, y0, x1, y1) = (snap(rect[0]), snap(rect[1]), snap(rect[2]), snap(rect[3]));
    let (w, h) = (x1 - x0, y1 - y0);
    // Pixels whose centre is inside the rectangle (left and top edges included).
    let first = |lo: f32, tile: i32| ((lo - 0.5).ceil() as i32).max(tile);
    let last = |hi: f32, tile: i32| (((hi - 0.5).ceil() as i32) - 1).min(tile + TILE as i32 - 1);
    let (px0, px1, py0, py1) = (first(x0, ox), last(x1, ox), first(y0, oy), last(y1, oy));
    if px0 > px1 || py0 > py1 {
        return false;
    }
    let mut wrote = false;
    let max_u = im.w as i64 - 1;
    let max_v = im.h as i64 - 1;
    let inv_w = im.w as f32 / w;
    let inv_h = im.h as f32 / h;
    let u_base = (px0 as f32 + 0.5 - x0) * inv_w - 0.5;
    for y in py0..=py1 {
        let v = (y as f32 + 0.5 - y0) * inv_h - 0.5;
        let iv = v.floor();
        let fv = v - iv;
        let one_fv = 1.0 - fv;
        let iv_i = iv as i64;
        let row0_idx = iv_i.clamp(0, max_v) as usize * im.w;
        let row1_idx = (iv_i + 1).clamp(0, max_v) as usize * im.w;
        let row0 = &im.px[row0_idx..row0_idx + im.w];
        let row1 = &im.px[row1_idx..row1_idx + im.w];
        let tile_row = ((y - oy) as usize) * TILE;
        let mut u = u_base;
        for x in px0..=px1 {
            let iu = u.floor();
            let fu = u - iu;
            u += inv_w;
            let iu_i = iu as i64;
            let ix0 = iu_i.clamp(0, max_u) as usize;
            let ix1 = (iu_i + 1).clamp(0, max_u) as usize;
            let a = row0[ix0];
            let b = row0[ix1];
            let c = row1[ix0];
            let d = row1[ix1];
            // Single 4-word OR rejects transparent 2x2 texel neighborhoods immediately.
            let any_nz = u32::from_ne_bytes(a)
                | u32::from_ne_bytes(b)
                | u32::from_ne_bytes(c)
                | u32::from_ne_bytes(d);
            if any_nz == 0 {
                continue;
            }
            let one_fu = 1.0 - fu;
            let wa = one_fu * one_fv;
            let wb = fu * one_fv;
            let wc = one_fu * fv;
            let wd = fu * fv;
            let s = [
                (a[0] as f32).mul_add(wa, (b[0] as f32).mul_add(wb, (c[0] as f32).mul_add(wc, d[0] as f32 * wd))).round().clamp(0.0, 255.0) as u32,
                (a[1] as f32).mul_add(wa, (b[1] as f32).mul_add(wb, (c[1] as f32).mul_add(wc, d[1] as f32 * wd))).round().clamp(0.0, 255.0) as u32,
                (a[2] as f32).mul_add(wa, (b[2] as f32).mul_add(wb, (c[2] as f32).mul_add(wc, d[2] as f32 * wd))).round().clamp(0.0, 255.0) as u32,
                (a[3] as f32).mul_add(wa, (b[3] as f32).mul_add(wb, (c[3] as f32).mul_add(wc, d[3] as f32 * wd))).round().clamp(0.0, 255.0) as u32,
            ];
            if s[3] != 0 {
                wrote = true;
            }
            blend(buf, (tile_row + (x - ox) as usize) * 4, s);
        }
    }
    wrote
}

/// Exact integer `(x + 127) / 255` via bit-shift reciprocity for `x in 0..=65025`.
#[inline(always)]
fn div255_round(x: u32) -> u32 {
    let t = x + 128;
    (t + (t >> 8)) >> 8
}

#[inline(always)]
fn div_ceil_pos_i128(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r > 0 { q + 1 } else { q }
}

#[inline(always)]
fn div_floor_pos_i128(a: i128, b: i128) -> i128 {
    let q = a / b;
    let r = a % b;
    if r < 0 { q - 1 } else { q }
}

/// Exact integer horizontal coverage span `[lo, hi)` within `0..count` where all three linear
/// edge functions `w_k + sx_k * dx >= 0` hold simultaneously. Bit-identical to per-pixel testing.
#[inline(always)]
fn scanline_span_x(
    w0: i64,
    sx0: i64,
    w1: i64,
    sx1: i64,
    w2: i64,
    sx2: i64,
    count: i64,
) -> (usize, usize) {
    let mut lo: i128 = 0;
    let mut hi: i128 = count as i128 - 1;
    for (w, sx) in [(w0 as i128, sx0 as i128), (w1 as i128, sx1 as i128), (w2 as i128, sx2 as i128)] {
        if sx == 0 {
            if w < 0 {
                return (0, 0);
            }
        } else if sx > 0 {
            let need = div_ceil_pos_i128(-w, sx);
            if need > lo {
                lo = need;
            }
        } else {
            let lim = div_floor_pos_i128(w, -sx);
            if lim < hi {
                hi = lim;
            }
        }
        if lo > hi {
            return (0, 0);
        }
    }
    (lo as usize, (hi + 1) as usize)
}

#[inline(always)]
fn blend_flat_span_premul_scalar(span: &mut [[u8; 4]], sc0: u32, sc1: u32, sc2: u32, sa: u32, inv_a: u32) {
    let (chunks, rem) = span.as_chunks_mut::<4>();
    for block in chunks {
        for px in block.iter_mut() {
            px[0] = (sc0 + div255_round(px[0] as u32 * inv_a)).min(255) as u8;
            px[1] = (sc1 + div255_round(px[1] as u32 * inv_a)).min(255) as u8;
            px[2] = (sc2 + div255_round(px[2] as u32 * inv_a)).min(255) as u8;
            px[3] = (sa + div255_round(px[3] as u32 * inv_a)).min(255) as u8;
        }
    }
    for px in rem {
        px[0] = (sc0 + div255_round(px[0] as u32 * inv_a)).min(255) as u8;
        px[1] = (sc1 + div255_round(px[1] as u32 * inv_a)).min(255) as u8;
        px[2] = (sc2 + div255_round(px[2] as u32 * inv_a)).min(255) as u8;
        px[3] = (sa + div255_round(px[3] as u32 * inv_a)).min(255) as u8;
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2")]
unsafe fn blend_flat_span_premul_avx2(span: &mut [[u8; 4]], sc0: u32, sc1: u32, sc2: u32, sa: u32, inv_a: u32) {
    blend_flat_span_premul_scalar(span, sc0, sc1, sc2, sa, inv_a);
}

/// Runtime-dispatched premultiplied flat-span blender: uses AVX2 when available on x86/x86_64
/// while staying portable across older x86-64 and ARM64 CPUs.
#[inline]
fn blend_flat_span_premul(span: &mut [[u8; 4]], sc0: u32, sc1: u32, sc2: u32, sa: u32, inv_a: u32) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if span.len() >= 16 && std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: runtime detection confirmed AVX2 support on this CPU.
            unsafe {
                blend_flat_span_premul_avx2(span, sc0, sc1, sc2, sa, inv_a);
            }
            return;
        }
    }
    blend_flat_span_premul_scalar(span, sc0, sc1, sc2, sa, inv_a);
}

/// `src + dst * (1 - src_alpha)` on premultiplied colours.
#[inline(always)]
fn blend(buf: &mut [u8], i: usize, s: [u32; 4]) {
    let sa = s[3];
    if (sa | s[0] | s[1] | s[2]) == 0 {
        return;
    }
    if sa == 255 {
        buf[i] = s[0].min(255) as u8;
        buf[i + 1] = s[1].min(255) as u8;
        buf[i + 2] = s[2].min(255) as u8;
        buf[i + 3] = 255;
        return;
    }
    let inv_a = 255 - sa;
    for k in 0..3 {
        let sc = s[k].min(sa);
        let d = buf[i + k] as u32;
        buf[i + k] = (sc + div255_round(d * inv_a)).min(255) as u8;
    }
    let d = buf[i + 3] as u32;
    buf[i + 3] = (sa + div255_round(d * inv_a)).min(255) as u8;
}

#[inline(always)]
fn minmax(a: f32, b: f32, c: f32) -> (f32, f32) {
    (a.min(b).min(c), a.max(b).max(c))
}

/// Edge function in 1/256 pixel units: positive when `p` is to the left of a -> b.
#[inline(always)]
fn edge(a: (i64, i64), b: (i64, i64), p: (i64, i64)) -> i64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// A pixel exactly on an edge belongs to the triangle only if that edge is a top or left edge
/// (for a triangle wound the way we normalise it to).
#[inline(always)]
fn is_top_left(a: (i64, i64), b: (i64, i64)) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    dy < 0 || (dy == 0 && dx > 0)
}

fn draw_triangle(buf: &mut [u8], ox: i32, oy: i32, t: &Tri) -> bool {
    let snap = |p: [f32; 2]| ((p[0] * SUB).round() as i64, (p[1] * SUB).round() as i64);
    let (a, mut b, mut c) = (snap(t.p[0]), snap(t.p[1]), snap(t.p[2]));
    let (ca, mut cb, mut cc) = (t.c[0], t.c[1], t.c[2]);
    let mut area = edge(a, b, c);
    if area == 0 {
        return false;
    }
    if area < 0 {
        std::mem::swap(&mut b, &mut c);
        std::mem::swap(&mut cb, &mut cc);
        area = -area;
    }
    let min_x = (a.0.min(b.0).min(c.0) >> 8).max(ox as i64) as i32;
    let max_x = ((a.0.max(b.0).max(c.0) + 255) >> 8).min((ox + TILE as i32) as i64) as i32;
    let min_y = (a.1.min(b.1).min(c.1) >> 8).max(oy as i64) as i32;
    let max_y = ((a.1.max(b.1).max(c.1) + 255) >> 8).min((oy + TILE as i32) as i64) as i32;
    if min_x >= max_x || min_y >= max_y {
        return false;
    }
    let flat = ca == cb && cb == cc;
    if flat && (ca[0] | ca[1] | ca[2] | ca[3]) == 0 {
        return false;
    }
    // Bias so that pixels exactly on a non-top-left edge fall outside.
    let bias = |p: (i64, i64), q: (i64, i64)| if is_top_left(p, q) { 0 } else { -1 };
    let (bias0, bias1, bias2) = (bias(b, c), bias(c, a), bias(a, b));
    let px0 = (min_x as i64) * 256 + 128;
    let py0 = (min_y as i64) * 256 + 128;
    let start_p = (px0, py0);
    let mut w0_row = edge(b, c, start_p) + bias0;
    let mut w1_row = edge(c, a, start_p) + bias1;
    let mut w2_row = edge(a, b, start_p) + bias2;
    let (sx0, sy0) = (-(c.1 - b.1) * 256, (c.0 - b.0) * 256);
    let (sx1, sy1) = (-(a.1 - c.1) * 256, (a.0 - c.0) * 256);
    let (sx2, sy2) = (-(b.1 - a.1) * 256, (b.0 - a.0) * 256);

    if flat {
        let x_start = (min_x - ox) as usize;
        let x_end = (max_x - ox) as usize;
        let span_count = (x_end - x_start) as i64;
        let mut wrote = false;
        if ca[3] == 255 {
            let px = [ca[0], ca[1], ca[2], 255];
            for y in min_y..max_y {
                let (s0, s1) = scanline_span_x(w0_row, sx0, w1_row, sx1, w2_row, sx2, span_count);
                if s0 < s1 {
                    wrote = true;
                    let row_byte = ((y - oy) as usize) * TILE * 4;
                    let row_px = buf[row_byte..row_byte + TILE * 4].as_chunks_mut::<4>().0;
                    row_px[x_start + s0..x_start + s1].fill(px);
                }
                w0_row += sy0;
                w1_row += sy1;
                w2_row += sy2;
            }
        } else {
            let sa = ca[3] as u32;
            let inv_a = 255 - sa;
            let sc0 = (ca[0] as u32).min(sa);
            let sc1 = (ca[1] as u32).min(sa);
            let sc2 = (ca[2] as u32).min(sa);
            for y in min_y..max_y {
                let (s0, s1) = scanline_span_x(w0_row, sx0, w1_row, sx1, w2_row, sx2, span_count);
                if s0 < s1 {
                    if sa != 0 {
                        wrote = true;
                    }
                    let row_byte = ((y - oy) as usize) * TILE * 4;
                    let row_px = buf[row_byte..row_byte + TILE * 4].as_chunks_mut::<4>().0;
                    blend_flat_span_premul(&mut row_px[x_start + s0..x_start + s1], sc0, sc1, sc2, sa, inv_a);
                }
                w0_row += sy0;
                w1_row += sy1;
                w2_row += sy2;
            }
        }
        return wrote;
    }

    let inv = 1.0 / area as f32;
    let dl0_dx = sx0 as f32 * inv;
    let dl1_dx = sx1 as f32 * inv;
    let dl2_dx = sx2 as f32 * inv;
    let to_f = |col: [u8; 4]| [col[0] as f32, col[1] as f32, col[2] as f32, col[3] as f32];
    let (c0, c1, c2) = (to_f(ca), to_f(cb), to_f(cc));
    let x_start = (min_x - ox) as usize;
    let span_count = (max_x - min_x) as i64;
    let mut wrote = false;
    for y in min_y..max_y {
        let (s0, s1) = scanline_span_x(w0_row, sx0, w1_row, sx1, w2_row, sx2, span_count);
        if s0 < s1 {
            let s0_f = s0 as f32;
            let mut l0 = ((w0_row - bias0) as f32).mul_add(inv, dl0_dx * s0_f);
            let mut l1 = ((w1_row - bias1) as f32).mul_add(inv, dl1_dx * s0_f);
            let mut l2 = ((w2_row - bias2) as f32).mul_add(inv, dl2_dx * s0_f);
            let row_base = ((y - oy) as usize) * TILE + x_start;
            for dx in s0..s1 {
                let s = [
                    c0[0].mul_add(l0, c1[0].mul_add(l1, c2[0] * l2)).round().clamp(0.0, 255.0) as u32,
                    c0[1].mul_add(l0, c1[1].mul_add(l1, c2[1] * l2)).round().clamp(0.0, 255.0) as u32,
                    c0[2].mul_add(l0, c1[2].mul_add(l1, c2[2] * l2)).round().clamp(0.0, 255.0) as u32,
                    c0[3].mul_add(l0, c1[3].mul_add(l1, c2[3] * l2)).round().clamp(0.0, 255.0) as u32,
                ];
                if (s[0] | s[1] | s[2] | s[3]) != 0 {
                    if s[3] != 0 {
                        wrote = true;
                    }
                    blend(buf, (row_base + dx) * 4, s);
                }
                l0 += dl0_dx;
                l1 += dl1_dx;
                l2 += dl2_dx;
            }
        }
        w0_row += sy0;
        w1_row += sy1;
        w2_row += sy2;
    }
    wrote
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(p: [[f32; 2]; 3], c: [[u8; 4]; 3]) -> Tri {
        Tri { p, c }
    }

    fn solid(p: [[f32; 2]; 3], rgba: [u8; 4]) -> Tri {
        tri(p, [rgba; 3])
    }

    fn at(tiles: &[TileImage], x: usize, y: usize) -> [u8; 4] {
        let (tx, ty) = (x / TILE, y / TILE);
        match tiles.iter().find(|t| t.tx == tx && t.ty == ty) {
            Some(t) => {
                let i = ((y % TILE) * TILE + x % TILE) * 4;
                [t.rgba[i], t.rgba[i + 1], t.rgba[i + 2], t.rgba[i + 3]]
            }
            None => [0; 4],
        }
    }

    #[test]
    fn div255_round_matches_exact_division_for_all_byte_products() {
        for d in 0u32..=255 {
            for inv_a in 0u32..=255 {
                let x = d * inv_a;
                assert_eq!(div255_round(x), (x + 127) / 255, "mismatch at {x}");
            }
        }
    }

    #[test]
    fn a_triangle_covers_the_pixels_whose_centres_it_contains() {
        // Right triangle with legs of 10 px: 10*10/2 = 50 px area; centres inside = 45.
        let t = solid([[2.0, 2.0], [12.0, 2.0], [2.0, 12.0]], [255, 0, 0, 255]);
        let tiles = raster(&[t], 64, 64, 1);
        let covered = (0..64).flat_map(|y| (0..64).map(move |x| (x, y))).filter(|&(x, y)| at(&tiles, x, y)[3] == 255).count();
        assert_eq!(covered, 45);
        assert_eq!(at(&tiles, 3, 3), [255, 0, 0, 255]);
        assert_eq!(at(&tiles, 20, 20), [0; 4]);
    }

    #[test]
    fn a_shared_edge_is_covered_exactly_once_so_translucent_ink_has_no_seam() {
        // A square split along its diagonal, 50% black (premultiplied: 0,0,0,128).
        let a = solid([[4.0, 4.0], [20.0, 4.0], [20.0, 20.0]], [0, 0, 0, 128]);
        let b = solid([[4.0, 4.0], [20.0, 20.0], [4.0, 20.0]], [0, 0, 0, 128]);
        let tiles = raster(&[a, b], 32, 32, 1);
        for y in 4..20 {
            for x in 4..20 {
                assert_eq!(at(&tiles, x, y), [0, 0, 0, 128], "pixel ({x},{y}) is blended once, on the diagonal too");
            }
        }
    }

    #[test]
    fn overlapping_translucent_triangles_blend_over_each_other() {
        let a = solid([[0.0, 0.0], [16.0, 0.0], [0.0, 16.0]], [100, 0, 0, 128]);
        let b = solid([[0.0, 0.0], [16.0, 0.0], [0.0, 16.0]], [0, 0, 100, 128]);
        let tiles = raster(&[a, b], 16, 16, 1);
        let p = at(&tiles, 2, 2);
        // src + dst * (1 - a): blue over red.
        assert_eq!(p[3] as u32, 128 + (128u32 * 127 + 127) / 255);
        assert_eq!(p[2], 100);
        assert_eq!(p[0] as u32, (100u32 * 127 + 127) / 255);
    }

    #[test]
    fn vertex_colours_are_interpolated_linearly() {
        // Alpha ramp 0 -> 255 across a wide triangle (the anti-aliasing fringe of every ink stroke).
        let t = tri([[0.0, 0.0], [64.0, 0.0], [0.0, 8.0]], [[0, 0, 0, 0], [0, 0, 0, 255], [0, 0, 0, 0]]);
        let tiles = raster(&[t], 64, 8, 1);
        let a = |x| at(&tiles, x, 0)[3] as i32;
        assert!(a(8) < a(32) && a(32) < a(56), "alpha rises along x: {} {} {}", a(8), a(32), a(56));
        assert!((a(32) - 127).abs() <= 6, "about half way at the middle: {}", a(32));
    }

    #[test]
    fn tiles_join_without_seams_and_threads_do_not_change_the_result() {
        let big = solid([[10.0, 10.0], [1100.0, 40.0], [300.0, 900.0]], [40, 80, 20, 255]);
        let tris = [big, solid([[500.0, 100.0], [700.0, 140.0], [520.0, 600.0]], [0, 0, 90, 90])];
        let one = raster(&tris, 1200, 1000, 1);
        let many = raster(&tris, 1200, 1000, 4);
        assert_eq!(one.len(), many.len());
        for (a, b) in one.iter().zip(&many) {
            assert_eq!((a.tx, a.ty), (b.tx, b.ty));
            assert!(a.rgba == b.rgba, "tile ({},{}) differs between thread counts", a.tx, a.ty);
        }
        // The same triangle as a single tile (canvas smaller than one tile) matches the tiled result.
        let small = [solid([[10.0, 10.0], [400.0, 20.0], [100.0, 300.0]], [40, 80, 20, 255])];
        let tiled = raster(&small, 600, 600, 1);
        let solo = raster(&small, 512, 512, 1);
        for y in 0..300 {
            for x in 0..400 {
                assert_eq!(at(&tiled, x, y), at(&solo, x, y), "({x},{y})");
            }
        }
    }

    fn checker(w: usize, h: usize) -> Image {
        Image { w, h, px: (0..w * h).map(|i| if (i % w + i / w).is_multiple_of(2) { [200, 0, 0, 255] } else { [0, 0, 200, 255] }).collect() }
    }

    #[test]
    fn an_image_on_the_pixel_grid_is_copied_exactly() {
        let im = checker(8, 8);
        let tiles = raster_items(&[Item::Img { img: 0, rect: [4.0, 4.0, 12.0, 12.0] }], &[checker(8, 8)], 32, 32, 1);
        for y in 0..8usize {
            for x in 0..8usize {
                assert_eq!(at(&tiles, 4 + x, 4 + y), im.px[y * 8 + x], "({x},{y})");
            }
        }
        assert_eq!(at(&tiles, 3, 4), [0; 4]);
        assert_eq!(at(&tiles, 12, 4), [0; 4], "the right edge is exclusive");
    }

    #[test]
    fn an_image_at_a_half_pixel_offset_is_blended_between_neighbours() {
        let im = Image { w: 2, h: 1, px: vec![[0, 0, 0, 255], [200, 200, 200, 255]] };
        let tiles = raster_items(&[Item::Img { img: 0, rect: [10.5, 5.0, 12.5, 6.0] }], &[im], 32, 32, 1);
        // The pixel centred on the seam between the two texels is their average.
        assert_eq!(at(&tiles, 11, 5), [100, 100, 100, 255]);
    }

    #[test]
    fn items_are_drawn_in_order_and_images_blend_over_triangles() {
        let tri = solid([[0.0, 0.0], [20.0, 0.0], [0.0, 20.0]], [0, 100, 0, 255]);
        let half = Image { w: 1, h: 1, px: vec![[100, 0, 0, 128]] };
        let items = [Item::Tri(tri), Item::Img { img: 0, rect: [2.0, 2.0, 6.0, 6.0] }];
        let tiles = raster_items(&items, &[half], 32, 32, 1);
        let p = at(&tiles, 3, 3);
        assert_eq!(p[3], 255);
        assert_eq!(p[0] as u32, 100, "red from the image on top");
        assert_eq!(p[1] as u32, (100u32 * 127 + 127) / 255, "green from the triangle underneath, attenuated");
    }

    #[test]
    fn empty_and_degenerate_input_is_harmless() {
        assert!(raster(&[], 100, 100, 2).is_empty());
        let degenerate = solid([[5.0, 5.0], [5.0, 5.0], [9.0, 9.0]], [255, 255, 255, 255]);
        let off = solid([[-50.0, -50.0], [-10.0, -50.0], [-10.0, -10.0]], [255, 255, 255, 255]);
        assert!(raster(&[degenerate, off], 64, 64, 2).is_empty());
        let transparent = solid([[2.0, 2.0], [30.0, 2.0], [2.0, 30.0]], [0, 0, 0, 0]);
        assert!(raster(&[transparent], 64, 64, 1).is_empty(), "invisible triangles leave no tile behind");
    }

    #[test]
    fn a_mesh_becomes_pixel_triangles_scaled_by_the_display_scale() {
        let mut m = Mesh::default();
        let c = egui::Color32::from_rgba_premultiplied(10, 20, 30, 255);
        m.colored_vertex(egui::pos2(1.0, 1.0), c);
        m.colored_vertex(egui::pos2(3.0, 1.0), c);
        m.colored_vertex(egui::pos2(1.0, 3.0), c);
        m.add_triangle(0, 1, 2);
        let mut out = Vec::new();
        mesh_to_tris(&m, [1.0, 2.0], 2.0, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].p[0], [4.0, 6.0]);
        assert_eq!(out[0].p[1], [8.0, 6.0]);
        assert_eq!(out[0].c[0], [10, 20, 30, 255]);
    }

    #[test]
    fn incremental_rasterizer_is_bit_identical_to_reference() {
        let mut ref_buf = vec![20u8; TILE * TILE * 4];
        let mut opt_buf = ref_buf.clone();
        let tris = [
            // CW + CCW opaque flat, flat semi-transparent, gradient AA fringe, sliver
            solid([[3.2, 4.7], [87.6, 12.1], [29.4, 91.8]], [180, 40, 25, 255]),
            solid([[110.0, 15.0], [45.0, 120.0], [95.0, 75.0]], [10, 60, 120, 140]),
            tri([[14.1, 33.9], [99.8, 34.0], [42.0, 35.1]], [[0, 0, 0, 0], [10, 20, 200, 255], [0, 0, 0, 64]]),
            solid([[20.0, 20.0], [20.1, 140.0], [21.3, 80.0]], [77, 88, 99, 255]),
        ];
        for t in &tris {
            // Exact per-pixel reference implementation
            let snap = |p: [f32; 2]| ((p[0] * SUB).round() as i64, (p[1] * SUB).round() as i64);
            let (a, mut b, mut c) = (snap(t.p[0]), snap(t.p[1]), snap(t.p[2]));
            let (ca, mut cb, mut cc) = (t.c[0], t.c[1], t.c[2]);
            let mut area = edge(a, b, c);
            if area == 0 {
                continue;
            }
            if area < 0 {
                std::mem::swap(&mut b, &mut c);
                std::mem::swap(&mut cb, &mut cc);
                area = -area;
            }
            let min_x = (a.0.min(b.0).min(c.0) >> 8).max(0) as i32;
            let max_x = ((a.0.max(b.0).max(c.0) + 255) >> 8).min(TILE as i32 as i64) as i32;
            let min_y = (a.1.min(b.1).min(c.1) >> 8).max(0) as i32;
            let max_y = ((a.1.max(b.1).max(c.1) + 255) >> 8).min(TILE as i32 as i64) as i32;
            let bias = |p: (i64, i64), q: (i64, i64)| if is_top_left(p, q) { 0 } else { -1 };
            let (bias0, bias1, bias2) = (bias(b, c), bias(c, a), bias(a, b));
            let inv = 1.0 / area as f32;
            let to_f = |col: [u8; 4]| [col[0] as f32, col[1] as f32, col[2] as f32, col[3] as f32];
            let (c0, c1, c2) = (to_f(ca), to_f(cb), to_f(cc));
            for y in min_y..max_y {
                let py = (y as i64) * 256 + 128;
                for x in min_x..max_x {
                    let p = ((x as i64) * 256 + 128, py);
                    let w0 = edge(b, c, p) + bias0;
                    let w1 = edge(c, a, p) + bias1;
                    let w2 = edge(a, b, p) + bias2;
                    if w0 < 0 || w1 < 0 || w2 < 0 {
                        continue;
                    }
                    let (l0, l1, l2) = (edge(b, c, p) as f32 * inv, edge(c, a, p) as f32 * inv, edge(a, b, p) as f32 * inv);
                    let mut s = [0u32; 4];
                    for k in 0..4 {
                        s[k] = (c0[k] * l0 + c1[k] * l1 + c2[k] * l2).round().clamp(0.0, 255.0) as u32;
                    }
                    if s != [0; 4] {
                        blend(&mut ref_buf, (y as usize * TILE + x as usize) * 4, s);
                    }
                }
            }
            draw_triangle(&mut opt_buf, 0, 0, t);
        }
        assert_eq!(opt_buf, ref_buf);

        let im = Image {
            w: 3,
            h: 2,
            px: vec![[0, 0, 0, 0], [100, 50, 25, 255], [0, 0, 0, 0], [40, 80, 120, 128], [20, 40, 60, 255], [0, 0, 0, 0]],
        };
        let rect = [11.25f32, 13.75, 48.5, 41.25];
        let snap = |v: f32| (v * SUB).round() / SUB;
        let (x0, y0, x1, y1) = (snap(rect[0]), snap(rect[1]), snap(rect[2]), snap(rect[3]));
        let (w, h) = (x1 - x0, y1 - y0);
        let px0 = ((x0 - 0.5).ceil() as i32).max(0);
        let px1 = (((x1 - 0.5).ceil() as i32) - 1).min(TILE as i32 - 1);
        let py0 = ((y0 - 0.5).ceil() as i32).max(0);
        let py1 = (((y1 - 0.5).ceil() as i32) - 1).min(TILE as i32 - 1);
        let at_ref = |x: i64, y: i64| -> [f32; 4] {
            let p = im.px[y.clamp(0, im.h as i64 - 1) as usize * im.w + x.clamp(0, im.w as i64 - 1) as usize];
            [p[0] as f32, p[1] as f32, p[2] as f32, p[3] as f32]
        };
        for y in py0..=py1 {
            for x in px0..=px1 {
                let u = ((x as f32 + 0.5 - x0) / w) * im.w as f32 - 0.5;
                let v = ((y as f32 + 0.5 - y0) / h) * im.h as f32 - 0.5;
                let (iu, iv) = (u.floor(), v.floor());
                let (fu, fv) = (u - iu, v - iv);
                let (a, b, c, d) = (at_ref(iu as i64, iv as i64), at_ref(iu as i64 + 1, iv as i64), at_ref(iu as i64, iv as i64 + 1), at_ref(iu as i64 + 1, iv as i64 + 1));
                let mut s = [0u32; 4];
                for k in 0..4 {
                    let top = a[k] * (1.0 - fu) + b[k] * fu;
                    let bottom = c[k] * (1.0 - fu) + d[k] * fu;
                    s[k] = (top * (1.0 - fv) + bottom * fv).round().clamp(0.0, 255.0) as u32;
                }
                blend(&mut ref_buf, (y as usize * TILE + x as usize) * 4, s);
            }
        }
        draw_image(&mut opt_buf, 0, 0, &im, rect);
        assert_eq!(opt_buf, ref_buf);
    }
}
