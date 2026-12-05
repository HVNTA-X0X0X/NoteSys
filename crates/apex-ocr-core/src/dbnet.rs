use crate::types::{BBox, DetConfig, Quad};
use image::{Rgb, RgbImage, imageops::FilterType};
use rayon::prelude::*;

/// Text detection box produced by DBNet post-processing in original-image coordinates.
#[derive(Debug, Clone)]
pub struct DetectedBox {
    pub quad: Quad,
    pub bbox: BBox,
    pub score: f32,
}

/// Prepare NCHW `[1, 3, H, W]` tensor for PaddleOCR DBNet into a reusable scratch buffer.
///
/// Resizes preserving aspect ratio to multiples of `bucket_step` (`32` for CPU, `64` for DirectML
/// to minimize D3D12 shader recompilations and VRAM fragmentation), capped at `max_side_len`,
/// and normalizes BGR channels with ImageNet mean/std.
pub fn prepare_det_input_into(
    img: &RgbImage,
    max_side_len: u32,
    bucket_step: u32,
    tensor: &mut Vec<f32>,
) -> (usize, usize, f32, f32) {
    let (w, h) = img.dimensions();
    let step = bucket_step.max(32);
    let step_f = step as f32;
    let max_side = max_side_len.max(64) as f32;
    let ratio = if w.max(h) as f32 > max_side {
        max_side / (w.max(h) as f32)
    } else {
        1.0
    };

    let mut resize_w = ((w as f32 * ratio) / step_f).round().max(1.0) as u32 * step;
    let mut resize_h = ((h as f32 * ratio) / step_f).round().max(1.0) as u32 * step;
    resize_w = resize_w.max(step);
    resize_h = resize_h.max(step);

    let resized = if resize_w == w && resize_h == h {
        std::borrow::Cow::Borrowed(img)
    } else {
        std::borrow::Cow::Owned(image::imageops::resize(
            img,
            resize_w,
            resize_h,
            FilterType::Triangle,
        ))
    };

    let rw = resize_w as usize;
    let rh = resize_h as usize;
    let plane = rw * rh;
    let needed = 3 * plane;
    if tensor.len() < needed {
        tensor.resize(needed, 0.0);
    }
    let raw = resized.as_raw();

    // PaddleOCR DBNet uses BGR order with ImageNet mean [0.485, 0.456, 0.406] (RGB) ->
    // B: mean=0.406, std=0.225; G: mean=0.456, std=0.224; R: mean=0.485, std=0.229.
    let active = &mut tensor[..needed];
    let (ch0, rest) = active.split_at_mut(plane);
    let (ch1, ch2) = rest.split_at_mut(plane);

    const INV_255: f32 = 1.0 / 255.0;
    const MEAN_B: f32 = 0.406;
    const MEAN_G: f32 = 0.456;
    const MEAN_R: f32 = 0.485;
    const INV_STD_B: f32 = 1.0 / 0.225;
    const INV_STD_G: f32 = 1.0 / 0.224;
    const INV_STD_R: f32 = 1.0 / 0.229;

    ch0.par_iter_mut()
        .zip(ch1.par_iter_mut())
        .zip(ch2.par_iter_mut())
        .zip(raw.par_chunks_exact(3))
        .for_each(|(((b_out, g_out), r_out), px)| {
            let r = px[0] as f32 * INV_255;
            let g = px[1] as f32 * INV_255;
            let b = px[2] as f32 * INV_255;
            *b_out = (b - MEAN_B) * INV_STD_B;
            *g_out = (g - MEAN_G) * INV_STD_G;
            *r_out = (r - MEAN_R) * INV_STD_R;
        });

    let scale_x = w as f32 / rw as f32;
    let scale_y = h as f32 / rh as f32;
    (rw, rh, scale_x, scale_y)
}

/// Convenience allocating wrapper for `prepare_det_input_into`.
pub fn prepare_det_input(img: &RgbImage, max_side_len: u32) -> (Vec<f32>, usize, usize, f32, f32) {
    let mut tensor = Vec::new();
    let (rw, rh, sx, sy) = prepare_det_input_into(img, max_side_len, 32, &mut tensor);
    tensor.truncate(3 * rw * rh);
    (tensor, rw, rh, sx, sy)
}

struct UnionFind {
    parent: Vec<u32>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n as u32).collect(),
        }
    }

    #[inline]
    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = p;
        }
        x
    }

    #[inline]
    fn union(&mut self, a: u32, b: u32) -> u32 {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            ra
        } else if ra < rb {
            self.parent[rb as usize] = ra;
            ra
        } else {
            self.parent[ra as usize] = rb;
            rb
        }
    }
}

#[derive(Default, Clone)]
struct ComponentStats {
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    area: u32,
    perimeter_edges: u32,
    prob_sum: f64,
    sum_x: f64,
    sum_y: f64,
    sum_xx: f64,
    sum_yy: f64,
    sum_xy: f64,
    points: Vec<(f32, f32)>,
}

/// Extract text bounding boxes/quads from a DBNet probability heatmap (`[map_h, map_w]`).
pub fn extract_text_boxes(
    prob_map: &[f32],
    map_dims: (usize, usize),
    scale: (f32, f32),
    img_dims: (u32, u32),
    cfg: &DetConfig,
) -> Vec<DetectedBox> {
    let (map_w, map_h) = map_dims;
    let (scale_x, scale_y) = scale;
    let (img_w, img_h) = img_dims;
    if map_w == 0 || map_h == 0 || prob_map.len() < map_w * map_h {
        return Vec::new();
    }

    let n = map_w * map_h;
    let mut labels = vec![0u32; n];
    let mut uf = UnionFind::new(1); // label 0 = background
    let thresh = cfg.bin_thresh;

    // Pass 1: 4-connected component labeling with union-find.
    for y in 0..map_h {
        let row_off = y * map_w;
        for x in 0..map_w {
            let idx = row_off + x;
            if prob_map[idx] <= thresh {
                continue;
            }
            let left = if x > 0 { labels[idx - 1] } else { 0 };
            let up = if y > 0 { labels[idx - map_w] } else { 0 };
            let lbl = match (left, up) {
                (0, 0) => {
                    let next = uf.parent.len() as u32;
                    uf.parent.push(next);
                    next
                }
                (l, 0) => l,
                (0, u) => u,
                (l, u) => uf.union(l, u),
            };
            labels[idx] = lbl;
        }
    }

    if uf.parent.len() <= 1 {
        return Vec::new();
    }

    // Flatten roots & allocate dense component ids.
    let mut root_to_dense = vec![0u32; uf.parent.len()];
    let mut dense_count = 0u32;
    for i in 1..uf.parent.len() {
        let r = uf.find(i as u32);
        if root_to_dense[r as usize] == 0 {
            dense_count += 1;
            root_to_dense[r as usize] = dense_count;
        }
        root_to_dense[i] = root_to_dense[r as usize];
    }

    let mut stats = vec![
        ComponentStats {
            min_x: u32::MAX,
            min_y: u32::MAX,
            ..Default::default()
        };
        dense_count as usize
    ];

    // Pass 2: gather moments, score, and boundary perimeter.
    for y in 0..map_h {
        let row_off = y * map_w;
        for x in 0..map_w {
            let idx = row_off + x;
            let raw_lbl = labels[idx];
            if raw_lbl == 0 {
                continue;
            }
            let comp_idx = (root_to_dense[raw_lbl as usize] - 1) as usize;
            let st = &mut stats[comp_idx];
            let xu = x as u32;
            let yu = y as u32;
            st.min_x = st.min_x.min(xu);
            st.min_y = st.min_y.min(yu);
            st.max_x = st.max_x.max(xu);
            st.max_y = st.max_y.max(yu);
            st.area += 1;
            st.prob_sum += prob_map[idx] as f64;

            let xf = x as f64;
            let yf = y as f64;
            st.sum_x += xf;
            st.sum_y += yf;
            st.sum_xx += xf * xf;
            st.sum_yy += yf * yf;
            st.sum_xy += xf * yf;

            let is_border = x == 0
                || y == 0
                || x + 1 == map_w
                || y + 1 == map_h
                || labels[idx - 1] == 0
                || labels[idx + 1] == 0
                || labels[idx - map_w] == 0
                || labels[idx + map_w] == 0;
            if is_border {
                st.perimeter_edges += 1;
                st.points.push((x as f32, y as f32));
            }
        }
    }

    let mut boxes = Vec::new();
    for st in stats {
        if st.area < 4 {
            continue;
        }
        let mean_score = (st.prob_sum / st.area as f64) as f32;
        if mean_score < cfg.box_thresh {
            continue;
        }

        let aabb_w = (st.max_x - st.min_x + 1) as f32;
        let aabb_h = (st.max_y - st.min_y + 1) as f32;
        if aabb_w.min(aabb_h) < 1.5 {
            continue;
        }

        // Compute principal axis via 2D covariance to handle rotated lines cleanly.
        let n_f = st.area as f64;
        let mx = st.sum_x / n_f;
        let my = st.sum_y / n_f;
        let cxx = (st.sum_xx / n_f - mx * mx).max(0.0);
        let cyy = (st.sum_yy / n_f - my * my).max(0.0);
        let cxy = st.sum_xy / n_f - mx * my;

        let angle_rad = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
        // Snap near-horizontal/near-vertical components (< 2.5 deg) to exact AABB for crispness.
        let use_aabb = angle_rad.abs() < 2.5f64.to_radians()
            || (angle_rad.abs() - std::f64::consts::FRAC_PI_2).abs() < 2.5f64.to_radians();

        let (mut quad_pts, poly_area, poly_perim) = if use_aabb {
            let x1 = st.min_x as f32;
            let y1 = st.min_y as f32;
            let x2 = (st.max_x + 1) as f32;
            let y2 = (st.max_y + 1) as f32;
            let w = x2 - x1;
            let h = y2 - y1;
            (
                [[x1, y1], [x2, y1], [x2, y2], [x1, y2]],
                w * h,
                2.0 * (w + h),
            )
        } else {
            let cos_a = angle_rad.cos() as f32;
            let sin_a = angle_rad.sin() as f32;
            let mut min_u = f32::INFINITY;
            let mut max_u = f32::NEG_INFINITY;
            let mut min_v = f32::INFINITY;
            let mut max_v = f32::NEG_INFINITY;
            for &(px, py) in &st.points {
                let u = px * cos_a + py * sin_a;
                let v = -px * sin_a + py * cos_a;
                min_u = min_u.min(u);
                max_u = max_u.max(u);
                min_v = min_v.min(v);
                max_v = max_v.max(v);
            }
            max_u += 1.0;
            max_v += 1.0;
            let pts = [
                [min_u * cos_a - min_v * sin_a, min_u * sin_a + min_v * cos_a],
                [max_u * cos_a - min_v * sin_a, max_u * sin_a + min_v * cos_a],
                [max_u * cos_a - max_v * sin_a, max_u * sin_a + max_v * cos_a],
                [min_u * cos_a - max_v * sin_a, min_u * sin_a + max_v * cos_a],
            ];
            let w = (max_u - min_u).max(1.0);
            let h = (max_v - min_v).max(1.0);
            (pts, w * h, 2.0 * (w + h))
        };

        // DBNet unclipping: expand outward by d = area * unclip_ratio / perimeter.
        let unclip_dist = if poly_perim > 1e-3 {
            (poly_area * cfg.unclip_ratio) / poly_perim
        } else {
            1.0
        };
        expand_quad_outward(&mut quad_pts, unclip_dist);

        // Map back to original image space and clamp.
        for pt in &mut quad_pts {
            pt[0] = (pt[0] * scale_x).clamp(0.0, img_w as f32);
            pt[1] = (pt[1] * scale_y).clamp(0.0, img_h as f32);
        }
        let quad = Quad(order_quad_clockwise(quad_pts));
        let bbox = BBox::from_quad(&quad);
        if bbox.width < cfg.min_box_size || bbox.height < cfg.min_box_size {
            continue;
        }
        boxes.push(DetectedBox {
            quad,
            bbox,
            score: mean_score,
        });
        if boxes.len() >= cfg.max_candidates {
            break;
        }
    }

    // Sort top-to-bottom, left-to-right.
    boxes.sort_by(|a, b| {
        let dy = a.bbox.y - b.bbox.y;
        if dy.abs() < 10.0 {
            a.bbox.x.total_cmp(&b.bbox.x)
        } else {
            a.bbox.y.total_cmp(&b.bbox.y)
        }
    });

    boxes
}

fn expand_quad_outward(pts: &mut [[f32; 2]; 4], dist: f32) {
    let cx = (pts[0][0] + pts[1][0] + pts[2][0] + pts[3][0]) * 0.25;
    let cy = (pts[0][1] + pts[1][1] + pts[2][1] + pts[3][1]) * 0.25;

    // Expand along each edge normal direction for exact rectangular dilation.
    let e0x = pts[1][0] - pts[0][0];
    let e0y = pts[1][1] - pts[0][1];
    let l0 = (e0x * e0x + e0y * e0y).sqrt().max(1e-4);
    let u0 = [e0x / l0, e0y / l0];

    let e1x = pts[3][0] - pts[0][0];
    let e1y = pts[3][1] - pts[0][1];
    let l1 = (e1x * e1x + e1y * e1y).sqrt().max(1e-4);
    let u1 = [e1x / l1, e1y / l1];

    // Push each corner outward away from center along both basis axes.
    for pt in pts.iter_mut() {
        let dx = pt[0] - cx;
        let dy = pt[1] - cy;
        let s0 = if dx * u0[0] + dy * u0[1] >= 0.0 { 1.0 } else { -1.0 };
        let s1 = if dx * u1[0] + dy * u1[1] >= 0.0 { 1.0 } else { -1.0 };
        pt[0] += s0 * u0[0] * dist + s1 * u1[0] * dist;
        pt[1] += s0 * u0[1] * dist + s1 * u1[1] * dist;
    }
}

fn order_quad_clockwise(mut pts: [[f32; 2]; 4]) -> [[f32; 2]; 4] {
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let (tl, bl) = if pts[0][1] <= pts[1][1] {
        (pts[0], pts[1])
    } else {
        (pts[1], pts[0])
    };
    let (tr, br) = if pts[2][1] <= pts[3][1] {
        (pts[2], pts[3])
    } else {
        (pts[3], pts[2])
    };
    [tl, tr, br, bl]
}

/// Crop a text line from the RGB image (perspective/bilinear warp when tilted, fast direct slice when axis-aligned).
/// Rotates 90° clockwise if vertical (`height > 1.5 * width`).
pub fn crop_line(img: &RgbImage, quad: &Quad) -> RgbImage {
    let [tl, tr, br, bl] = quad.0;
    let is_axis_aligned = (tl[1] - tr[1]).abs() < 1.5 && (tl[0] - bl[0]).abs() < 1.5;

    let mut cropped = if is_axis_aligned {
        let x1 = tl[0].floor().max(0.0) as u32;
        let y1 = tl[1].floor().max(0.0) as u32;
        let x2 = tr[0].max(br[0]).ceil().min(img.width() as f32) as u32;
        let y2 = bl[1].max(br[1]).ceil().min(img.height() as f32) as u32;
        let cw = x2.saturating_sub(x1).max(1);
        let ch = y2.saturating_sub(y1).max(1);
        image::imageops::crop_imm(img, x1, y1, cw, ch).to_image()
    } else {
        let w_top = ((tr[0] - tl[0]).powi(2) + (tr[1] - tl[1]).powi(2)).sqrt();
        let w_bot = ((br[0] - bl[0]).powi(2) + (br[1] - bl[1]).powi(2)).sqrt();
        let h_left = ((bl[0] - tl[0]).powi(2) + (bl[1] - tl[1]).powi(2)).sqrt();
        let h_right = ((br[0] - tr[0]).powi(2) + (br[1] - tr[1]).powi(2)).sqrt();
        let cw = (w_top.max(w_bot).round() as u32).max(1);
        let ch = (h_left.max(h_right).round() as u32).max(1);

        let mut out = RgbImage::new(cw, ch);
        let max_x = (img.width().saturating_sub(1)) as f32;
        let max_y = (img.height().saturating_sub(1)) as f32;
        // True projective homography from normalized [0,1]^2 -> quad corners (fixes keystone / skewed book photos).
        if let Some(h) = solve_unit_square_homography([tl, tr, br, bl]) {
            for y in 0..ch {
                let v = (y as f32 + 0.5) / ch as f32;
                for x in 0..cw {
                    let u = (x as f32 + 0.5) / cw as f32;
                    let denom = (h[6] * u + h[7] * v + 1.0).max(1e-6);
                    let sx = ((h[0] * u + h[1] * v + h[2]) / denom).clamp(0.0, max_x);
                    let sy = ((h[3] * u + h[4] * v + h[5]) / denom).clamp(0.0, max_y);
                    out.put_pixel(x, y, sample_rgb_bilinear(img, sx, sy));
                }
            }
        } else {
            for y in 0..ch {
                let v = (y as f32 + 0.5) / ch as f32;
                let lx = tl[0] + (bl[0] - tl[0]) * v;
                let ly = tl[1] + (bl[1] - tl[1]) * v;
                let rx = tr[0] + (br[0] - tr[0]) * v;
                let ry = tr[1] + (br[1] - tr[1]) * v;
                for x in 0..cw {
                    let u = (x as f32 + 0.5) / cw as f32;
                    let sx = (lx + (rx - lx) * u).clamp(0.0, max_x);
                    let sy = (ly + (ry - ly) * u).clamp(0.0, max_y);
                    out.put_pixel(x, y, sample_rgb_bilinear(img, sx, sy));
                }
            }
        }
        out
    };

    if cropped.height() as f32 > cropped.width() as f32 * 2.2 {
        cropped = image::imageops::rotate90(&cropped);
    }
    cropped
}

#[inline]
fn sample_rgb_bilinear(img: &RgbImage, sx: f32, sy: f32) -> Rgb<u8> {
    let x0 = sx.floor() as u32;
    let y0 = sy.floor() as u32;
    let x1 = (x0 + 1).min(img.width().saturating_sub(1));
    let y1 = (y0 + 1).min(img.height().saturating_sub(1));
    let fx = sx - x0 as f32;
    let fy = sy - y0 as f32;
    let p00 = img.get_pixel(x0, y0).0;
    let p10 = img.get_pixel(x1, y0).0;
    let p01 = img.get_pixel(x0, y1).0;
    let p11 = img.get_pixel(x1, y1).0;
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    Rgb([
        (p00[0] as f32 * w00 + p10[0] as f32 * w10 + p01[0] as f32 * w01 + p11[0] as f32 * w11)
            .round()
            .clamp(0.0, 255.0) as u8,
        (p00[1] as f32 * w00 + p10[1] as f32 * w10 + p01[1] as f32 * w01 + p11[1] as f32 * w11)
            .round()
            .clamp(0.0, 255.0) as u8,
        (p00[2] as f32 * w00 + p10[2] as f32 * w10 + p01[2] as f32 * w01 + p11[2] as f32 * w11)
            .round()
            .clamp(0.0, 255.0) as u8,
    ])
}


/// Closed-form projective homography mapping `(0,0)->tl, (1,0)->tr, (1,1)->br, (0,1)->bl`.
fn solve_unit_square_homography(q: [[f32; 2]; 4]) -> Option<[f32; 8]> {
    let ([x0, y0], [x1, y1], [x2, y2], [x3, y3]) = (q[0], q[1], q[2], q[3]);
    let dx1 = x1 - x2;
    let dx2 = x3 - x2;
    let dx3 = x0 - x1 + x2 - x3;
    let dy1 = y1 - y2;
    let dy2 = y3 - y2;
    let dy3 = y0 - y1 + y2 - y3;
    let det = dx1 * dy2 - dx2 * dy1;
    if det.abs() < 1e-5 {
        return None;
    }
    let g = (dx3 * dy2 - dx2 * dy3) / det;
    let h = (dx1 * dy3 - dx3 * dy1) / det;
    let a = x1 - x0 + g * x1;
    let b = x3 - x0 + h * x3;
    let c = x0;
    let d = y1 - y0 + g * y1;
    let e = y3 - y0 + h * y3;
    let f = y0;
    Some([a, b, c, d, e, f, g, h])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_multiple_boxes_and_unclips() {
        let w = 128usize;
        let h = 64usize;
        let mut prob = vec![0.0f32; w * h];

        // Box 1 at (10..50, 10..20)
        for y in 10..20 {
            for x in 10..50 {
                prob[y * w + x] = 0.92;
            }
        }
        // Box 2 at (20..90, 35..47)
        for y in 35..47 {
            for x in 20..90 {
                prob[y * w + x] = 0.88;
            }
        }

        let cfg = DetConfig::default();
        let boxes = extract_text_boxes(&prob, (w, h), (2.0, 2.0), (256, 128), &cfg);
        assert_eq!(boxes.len(), 2);
        // Box 1 should have been expanded beyond 40*2=80 width and 10*2=20 height via unclip.
        assert!(boxes[0].bbox.width > 80.0);
        assert!(boxes[0].bbox.height > 20.0);
        assert!(boxes[0].score > 0.85);
        assert!(boxes[0].bbox.y < boxes[1].bbox.y);
    }

    #[test]
    fn unit_square_homography_maps_trapezoid_corners_accurately() {
        let quad = [[10.0, 20.0], [110.0, 24.0], [120.0, 62.0], [4.0, 58.0]];
        let h = solve_unit_square_homography(quad).expect("valid trapezoid");
        for ((u, v), expected) in [
            ((0.0, 0.0), quad[0]),
            ((1.0, 0.0), quad[1]),
            ((1.0, 1.0), quad[2]),
            ((0.0, 1.0), quad[3]),
        ] {
            let denom = h[6] * u + h[7] * v + 1.0;
            let x = (h[0] * u + h[1] * v + h[2]) / denom;
            let y = (h[3] * u + h[4] * v + h[5]) / denom;
            assert!((x - expected[0]).abs() < 1e-2 && (y - expected[1]).abs() < 1e-2);
        }
    }
}
