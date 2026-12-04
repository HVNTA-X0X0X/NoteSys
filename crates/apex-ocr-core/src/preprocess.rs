use crate::types::OcrPreset;
use image::{DynamicImage, GrayImage, Luma, Rgb, RgbImage, imageops::FilterType};
use rayon::prelude::*;

/// Output of the deterministic preprocessing stage.
#[derive(Debug, Clone)]
pub struct PreprocessedImage {
    /// Clean RGB image optimized for neural detection/recognition (preserving grayscale edges).
    pub rgb: RgbImage,
    /// Grayscale representation matching `rgb` (used directly for ruled-table detection).
    pub gray: GrayImage,
    /// Scale factor applied relative to original image (`processed = original * scale`).
    pub scale: f32,
    /// Estimated and corrected skew angle in degrees.
    pub skew_angle_deg: f32,
    /// Resolved preset (`Auto` is resolved to a concrete preset).
    pub resolved_preset: OcrPreset,
}

/// Classify whether an image is a clean digital screenshot vs. a photographed document/whiteboard.
pub fn analyze_image_preset(gray: &GrayImage) -> OcrPreset {
    let (w, h) = gray.dimensions();
    if w == 0 || h == 0 {
        return OcrPreset::Screenshot;
    }

    let raw = gray.as_raw();
    let step = (raw.len() / 16_384).max(1);
    let mut hist = [0u32; 256];
    let mut samples = 0u32;
    for &p in raw.iter().step_by(step) {
        hist[p as usize] += 1;
        samples += 1;
    }
    if samples == 0 {
        return OcrPreset::Screenshot;
    }

    // Count dominant near-uniform peaks (digital screenshots have >60% of pixels in top 3 bins).
    let mut sorted = hist;
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    let top3_frac = (sorted[0] + sorted[1] + sorted[2]) as f32 / samples as f32;

    // Estimate local smoothness by checking neighboring pixel diffs on a subsampled grid.
    let mut flat_edges = 0u32;
    let mut checked = 0u32;
    let stride_y = (h / 64).max(1);
    let stride_x = (w / 64).max(1);
    for y in (0..h).step_by(stride_y as usize) {
        for x in (1..w).step_by(stride_x as usize) {
            let d = gray.get_pixel(x, y)[0].abs_diff(gray.get_pixel(x - 1, y)[0]);
            if d <= 1 {
                flat_edges += 1;
            }
            checked += 1;
        }
    }
    let flat_frac = if checked > 0 {
        flat_edges as f32 / checked as f32
    } else {
        1.0
    };

    if top3_frac >= 0.62 && flat_frac >= 0.78 {
        OcrPreset::Screenshot
    } else if top3_frac >= 0.35 && flat_frac >= 0.55 {
        OcrPreset::Document
    } else {
        OcrPreset::Whiteboard
    }
}

/// Compute Otsu's global threshold for an 8-bit grayscale image.
pub fn otsu_threshold(gray: &GrayImage) -> u8 {
    let raw = gray.as_raw();
    if raw.is_empty() {
        return 128;
    }
    let mut hist = [0u64; 256];
    for &p in raw {
        hist[p as usize] += 1;
    }
    let total = raw.len() as f64;
    let mut sum_all = 0.0f64;
    for (i, &c) in hist.iter().enumerate() {
        sum_all += (i as f64) * (c as f64);
    }

    let mut sum_b = 0.0f64;
    let mut w_b = 0.0f64;
    let mut max_var = -1.0f64;
    let mut best_t = 128u8;

    for (t, &c) in hist.iter().enumerate() {
        w_b += c as f64;
        if w_b == 0.0 {
            continue;
        }
        let w_f = total - w_b;
        if w_f == 0.0 {
            break;
        }
        sum_b += (t as f64) * (c as f64);
        let m_b = sum_b / w_b;
        let m_f = (sum_all - sum_b) / w_f;
        let diff = m_b - m_f;
        let between_var = w_b * w_f * diff * diff;
        if between_var > max_var {
            max_var = between_var;
            best_t = t as u8;
        }
    }
    best_t
}

/// Fast separable box blur in O(W*H) time using sliding window sums.
fn box_blur_gray(gray: &GrayImage, radius: u32) -> GrayImage {
    let (w, h) = gray.dimensions();
    if w == 0 || h == 0 || radius == 0 {
        return gray.clone();
    }
    let wu = w as usize;
    let hu = h as usize;
    let r = radius as isize;
    let src = gray.as_raw();

    // Horizontal pass into f32 buffer.
    let mut horiz = vec![0.0f32; wu * hu];
    horiz
        .par_chunks_mut(wu)
        .enumerate()
        .for_each(|(y, out_row)| {
            let row = &src[y * wu..(y + 1) * wu];
            let mut prefix = Vec::with_capacity(wu + 1);
            prefix.push(0u32);
            let mut acc = 0u32;
            for &px in row {
                acc += px as u32;
                prefix.push(acc);
            }
            for (x, slot) in out_row.iter_mut().enumerate().take(wu) {
                let x0 = (x as isize - r).max(0) as usize;
                let x1 = (x as isize + r + 1).min(wu as isize) as usize;
                *slot = (prefix[x1] - prefix[x0]) as f32 / (x1 - x0) as f32;
            }
        });

    // Vertical pass into output GrayImage.
    let mut out = vec![0u8; wu * hu];
    let mut col_prefix = vec![0.0f64; (hu + 1) * wu];
    for y in 0..hu {
        let h_row = &horiz[y * wu..(y + 1) * wu];
        let prev = y * wu;
        let cur = (y + 1) * wu;
        for x in 0..wu {
            col_prefix[cur + x] = col_prefix[prev + x] + h_row[x] as f64;
        }
    }
    out.par_chunks_mut(wu).enumerate().for_each(|(y, out_row)| {
        let y0 = (y as isize - r).max(0) as usize;
        let y1 = (y as isize + r + 1).min(hu as isize) as usize;
        let inv_h = 1.0 / (y1 - y0) as f64;
        let p0 = &col_prefix[y0 * wu..(y0 + 1) * wu];
        let p1 = &col_prefix[y1 * wu..(y1 + 1) * wu];
        for x in 0..wu {
            let val = ((p1[x] - p0[x]) * inv_h).round().clamp(0.0, 255.0) as u8;
            out_row[x] = val;
        }
    });

    GrayImage::from_raw(w, h, out).expect("box_blur dimensions match")
}

/// Remove uneven lighting, shadows, and whiteboard glare via morphological-style local background ratio.
pub fn normalize_illumination(gray: &GrayImage, radius: u32) -> GrayImage {
    let (w, h) = gray.dimensions();
    if w == 0 || h == 0 {
        return gray.clone();
    }
    let bg = box_blur_gray(gray, radius);
    let src = gray.as_raw();
    let bg_raw = bg.as_raw();
    let mut out = vec![0u8; src.len()];
    out.par_iter_mut()
        .zip(src.par_iter().zip(bg_raw.par_iter()))
        .for_each(|(dst, (&s, &b))| {
            let denom = (b as f32).max(24.0);
            let norm = (s as f32 / denom) * 245.0;
            *dst = norm.clamp(0.0, 255.0) as u8;
        });
    GrayImage::from_raw(w, h, out).expect("normalize_illumination dimensions match")
}

/// Apply illumination gain from grayscale correction back onto an RGB image, preserving color chroma.
fn apply_illumination_to_rgb(rgb: &RgbImage, orig_gray: &GrayImage, radius: u32) -> RgbImage {
    let (w, h) = rgb.dimensions();
    if w == 0 || h == 0 {
        return rgb.clone();
    }
    let bg = box_blur_gray(orig_gray, radius);
    let src = rgb.as_raw();
    let bg_raw = bg.as_raw();
    let mut out = vec![0u8; src.len()];
    out.par_chunks_mut(3)
        .zip(src.par_chunks(3).zip(bg_raw.par_iter()))
        .for_each(|(dst, (px, &b))| {
            let gain = 245.0 / (b as f32).max(24.0);
            dst[0] = (px[0] as f32 * gain).clamp(0.0, 255.0) as u8;
            dst[1] = (px[1] as f32 * gain).clamp(0.0, 255.0) as u8;
            dst[2] = (px[2] as f32 * gain).clamp(0.0, 255.0) as u8;
        });
    RgbImage::from_raw(w, h, out).expect("apply_illumination_to_rgb dimensions match")
}

/// O(1)-per-pixel adaptive Sauvola binarization using 2D integral images (`sum` and `sum_sq`).
/// Output pixels: `0` for ink (foreground), `255` for background.
pub fn sauvola_binarize(gray: &GrayImage, window: u32, k: f32) -> GrayImage {
    let (w, h) = gray.dimensions();
    if w == 0 || h == 0 {
        return gray.clone();
    }
    let wu = w as usize;
    let hu = h as usize;
    let r = (window.max(3) / 2) as isize;
    let src = gray.as_raw();

    let stride = wu + 1;
    let mut int_sum = vec![0.0f64; (hu + 1) * stride];
    let mut int_sq = vec![0.0f64; (hu + 1) * stride];

    for y in 0..hu {
        let mut row_sum = 0.0f64;
        let mut row_sq = 0.0f64;
        let row_src = &src[y * wu..(y + 1) * wu];
        let prev_row = y * stride;
        let cur_row = (y + 1) * stride;
        for x in 0..wu {
            let v = row_src[x] as f64;
            row_sum += v;
            row_sq += v * v;
            int_sum[cur_row + x + 1] = int_sum[prev_row + x + 1] + row_sum;
            int_sq[cur_row + x + 1] = int_sq[prev_row + x + 1] + row_sq;
        }
    }

    let k64 = k as f64;
    let mut out = vec![255u8; wu * hu];
    out.par_chunks_mut(wu).enumerate().for_each(|(y, out_row)| {
        let y0 = (y as isize - r).max(0) as usize;
        let y1 = (y as isize + r + 1).min(hu as isize) as usize;
        let row_src = &src[y * wu..(y + 1) * wu];
        for x in 0..wu {
            let x0 = (x as isize - r).max(0) as usize;
            let x1 = (x as isize + r + 1).min(wu as isize) as usize;
            let area = ((x1 - x0) * (y1 - y0)) as f64;
            let sum = int_sum[y1 * stride + x1] - int_sum[y0 * stride + x1] - int_sum[y1 * stride + x0]
                + int_sum[y0 * stride + x0];
            let sq = int_sq[y1 * stride + x1] - int_sq[y0 * stride + x1] - int_sq[y1 * stride + x0]
                + int_sq[y0 * stride + x0];
            let mean = sum / area;
            let var = (sq / area - mean * mean).max(0.0);
            let std_dev = var.sqrt();
            let thresh = mean * (1.0 + k64 * (std_dev / 128.0 - 1.0));
            out_row[x] = if (row_src[x] as f64) <= thresh { 0 } else { 255 };
        }
    });

    GrayImage::from_raw(w, h, out).expect("sauvola dimensions match")
}

/// Fast 3x3 median filter for salt-and-pepper noise removal.
pub fn median_denoise_3x3(gray: &GrayImage) -> GrayImage {
    let (w, h) = gray.dimensions();
    if w < 3 || h < 3 {
        return gray.clone();
    }
    let wu = w as usize;
    let hu = h as usize;
    let src = gray.as_raw();
    let mut out = src.clone();

    out.par_chunks_mut(wu).enumerate().for_each(|(y, out_row)| {
        if y == 0 || y + 1 == hu {
            return;
        }
        let r0 = &src[(y - 1) * wu..y * wu];
        let r1 = &src[y * wu..(y + 1) * wu];
        let r2 = &src[(y + 1) * wu..(y + 2) * wu];
        for x in 1..(wu - 1) {
            let mut win = [
                r0[x - 1],
                r0[x],
                r0[x + 1],
                r1[x - 1],
                r1[x],
                r1[x + 1],
                r2[x - 1],
                r2[x],
                r2[x + 1],
            ];
            win.select_nth_unstable(4);
            out_row[x] = win[4];
        }
    });

    GrayImage::from_raw(w, h, out).expect("median_denoise dimensions match")
}

/// Contrast stretch using sampled luminance percentiles.
pub fn contrast_stretch(img: &RgbImage, low_pct: f32, high_pct: f32) -> RgbImage {
    let raw = img.as_raw();
    if raw.is_empty() {
        return img.clone();
    }
    let mut hist = [0u32; 256];
    let step = (raw.len() / 3 / 16_384).max(1) * 3;
    let mut total = 0u32;
    for px in raw.chunks(3).step_by((step / 3).max(1)) {
        let luma = ((px[0] as u32 * 77 + px[1] as u32 * 150 + px[2] as u32 * 29) >> 8) as usize;
        hist[luma] += 1;
        total += 1;
    }
    if total == 0 {
        return img.clone();
    }
    let lo_target = (total as f32 * low_pct.clamp(0.0, 0.45)) as u32;
    let hi_target = (total as f32 * high_pct.clamp(0.55, 1.0)) as u32;

    let mut cum = 0u32;
    let mut lo = 0u8;
    let mut hi = 255u8;
    for (i, &c) in hist.iter().enumerate() {
        cum += c;
        if cum >= lo_target {
            lo = i as u8;
            break;
        }
    }
    cum = 0;
    for (i, &c) in hist.iter().enumerate() {
        cum += c;
        if cum >= hi_target {
            hi = i as u8;
            break;
        }
    }
    if hi <= lo.saturating_add(16) {
        return img.clone();
    }

    let scale = 255.0 / (hi - lo) as f32;
    let lo_f = lo as f32;
    let mut out = vec![0u8; raw.len()];
    out.par_iter_mut().zip(raw.par_iter()).for_each(|(d, &s)| {
        *d = ((s as f32 - lo_f) * scale).clamp(0.0, 255.0) as u8;
    });
    let (w, h) = img.dimensions();
    RgbImage::from_raw(w, h, out).expect("contrast_stretch dimensions match")
}

/// Estimate skew angle in degrees (positive = clockwise rotation of text baseline, i.e., rotating by
/// `-angle_deg` corrects it? Let's be explicit: `rotate_rgb_bilinear(img, -angle)` straightens an image
/// whose lines tilt downward to the right by `+angle`, or let's return the exact correction angle needed!).
///
/// Convention: returns the **skew angle** `theta` in degrees (`[-max_angle_deg, +max_angle_deg]`)
/// such that rotating coordinates around center by `-theta` levels horizontal text lines.
/// Concretely, if text lines go slightly downhill from left to right (y increases with x), `theta > 0`.
pub fn estimate_skew_angle(gray: &GrayImage, max_angle_deg: f32) -> f32 {
    let (w, h) = gray.dimensions();
    if w < 32 || h < 32 {
        return 0.0;
    }

    // Downscale to at most 480px on longest side for sub-millisecond projection scoring.
    let max_dim = w.max(h) as f32;
    let work_scale = (480.0 / max_dim).min(1.0);
    let sw = ((w as f32 * work_scale).round() as u32).max(16);
    let sh = ((h as f32 * work_scale).round() as u32).max(16);
    let small = image::imageops::resize(gray, sw, sh, FilterType::Triangle);

    let thresh = otsu_threshold(&small);
    let mut ink_points: Vec<(f32, f32)> = Vec::new();
    let cx = sw as f32 * 0.5;
    let cy = sh as f32 * 0.5;

    // Collect foreground ink points (prefer edge/text pixels, ignore huge solid borders).
    for y in 2..(sh - 2) {
        for x in 2..(sw - 2) {
            if small.get_pixel(x, y)[0] < thresh {
                ink_points.push((x as f32 - cx, y as f32 - cy));
            }
        }
    }
    if ink_points.len() < 40 || ink_points.len() > (sw * sh) as usize * 7 / 10 {
        return 0.0;
    }

    // Subsample points if dense so scoring is always < ~12k points.
    let stride = (ink_points.len() / 10_000).max(1);
    let pts: Vec<(f32, f32)> = ink_points.into_iter().step_by(stride).collect();
    let diag = ((sw * sw + sh * sh) as f32).sqrt().ceil() as usize + 4;
    let half_diag = diag as f32 * 0.5;

    let score_angle = |deg: f32| -> f64 {
        let rad = (-deg).to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let mut bins = vec![0u32; diag];
        for &(px, py) in &pts {
            let ry = px * sin_a + py * cos_a + half_diag;
            let idx = ry as isize;
            if idx >= 0 && (idx as usize) < diag {
                bins[idx as usize] += 1;
            }
        }
        // Maximize sum of squared bin counts + sharp transitions (Rényi / variance energy).
        let mut energy = 0.0f64;
        for &c in &bins {
            let cf = c as f64;
            energy += cf * cf;
        }
        energy
    };

    // Coarse search: step 1.0 deg.
    let mut best_deg = 0.0f32;
    let mut best_score = score_angle(0.0);
    let mut d = -max_angle_deg;
    while d <= max_angle_deg + 1e-4 {
        let s = score_angle(d);
        if s > best_score {
            best_score = s;
            best_deg = d;
        }
        d += 1.0;
    }

    // Fine search: +/- 1.4 deg in 0.2 deg steps.
    let mut fine = (best_deg - 1.4).max(-max_angle_deg);
    let fine_end = (best_deg + 1.4).min(max_angle_deg);
    while fine <= fine_end + 1e-4 {
        let s = score_angle(fine);
        if s > best_score {
            best_score = s;
            best_deg = fine;
        }
        fine += 0.2;
    }

    // Require clear improvement over 0° to avoid rotating clean screenshots needlessly.
    let zero_score = score_angle(0.0);
    if best_deg.abs() < 0.45 || best_score <= zero_score * 1.015 {
        0.0
    } else {
        best_deg
    }
}

/// Parallel bilinear rotation of an RGB image by `angle_deg` clockwise in image coordinates
/// (so passing `-skew_angle_deg` straightens skewed text).
pub fn rotate_rgb_bilinear(img: &RgbImage, angle_deg: f32) -> RgbImage {
    if angle_deg.abs() < 0.35 {
        return img.clone();
    }
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return img.clone();
    }
    let wu = w as usize;
    let hu = h as usize;
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;

    // Estimate background border color from corner medians (fallback white).
    let bg = estimate_border_rgb(img);
    let src = img.as_raw();
    let mut out = vec![0u8; wu * hu * 3];

    out.par_chunks_mut(wu * 3)
        .enumerate()
        .for_each(|(y, out_row)| {
            let dy = y as f32 - cy;
            for x in 0..wu {
                let dx = x as f32 - cx;
                // Inverse mapping from destination (dx, dy) to source (sx, sy).
                let sx = dx * cos_a + dy * sin_a + cx;
                let sy = -dx * sin_a + dy * cos_a + cy;

                let dst = &mut out_row[x * 3..x * 3 + 3];
                if sx < 0.0 || sy < 0.0 || sx >= (w - 1) as f32 || sy >= (h - 1) as f32 {
                    dst.copy_from_slice(&bg);
                    continue;
                }
                let x0 = sx.floor() as usize;
                let y0 = sy.floor() as usize;
                let fx = sx - x0 as f32;
                let fy = sy - y0 as f32;
                let w00 = (1.0 - fx) * (1.0 - fy);
                let w10 = fx * (1.0 - fy);
                let w01 = (1.0 - fx) * fy;
                let w11 = fx * fy;

                let i00 = (y0 * wu + x0) * 3;
                let i10 = i00 + 3;
                let i01 = i00 + wu * 3;
                let i11 = i01 + 3;
                for c in 0..3 {
                    let v = src[i00 + c] as f32 * w00
                        + src[i10 + c] as f32 * w10
                        + src[i01 + c] as f32 * w01
                        + src[i11 + c] as f32 * w11;
                    dst[c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        });

    RgbImage::from_raw(w, h, out).expect("rotate_rgb_bilinear dimensions match")
}

fn estimate_border_rgb(img: &RgbImage) -> [u8; 3] {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return [255, 255, 255];
    }
    let samples = [
        img.get_pixel(0, 0).0,
        img.get_pixel(w - 1, 0).0,
        img.get_pixel(0, h - 1).0,
        img.get_pixel(w - 1, h - 1).0,
    ];
    let mut r = [samples[0][0], samples[1][0], samples[2][0], samples[3][0]];
    let mut g = [samples[0][1], samples[1][1], samples[2][1], samples[3][1]];
    let mut b = [samples[0][2], samples[1][2], samples[2][2], samples[3][2]];
    r.sort_unstable();
    g.sort_unstable();
    b.sort_unstable();
    [r[2], g[2], b[2]]
}

fn rgb_to_gray_fast(rgb: &RgbImage) -> GrayImage {
    let (w, h) = rgb.dimensions();
    let src = rgb.as_raw();
    let mut out = vec![0u8; (w * h) as usize];
    out.par_iter_mut()
        .zip(src.par_chunks(3))
        .for_each(|(dst, px)| {
            *dst = ((px[0] as u32 * 77 + px[1] as u32 * 150 + px[2] as u32 * 29) >> 8) as u8;
        });
    GrayImage::from_raw(w, h, out).expect("rgb_to_gray_fast dimensions match")
}

/// Composite an RGBA image over a solid white background so transparent PNG notes render cleanly.
fn flatten_to_rgb_white(img: &DynamicImage) -> RgbImage {
    match img {
        DynamicImage::ImageRgb8(rgb) => rgb.clone(),
        DynamicImage::ImageLuma8(gray) => {
            let (w, h) = gray.dimensions();
            let mut out = vec![0u8; (w * h * 3) as usize];
            out.par_chunks_mut(3)
                .zip(gray.as_raw().par_iter())
                .for_each(|(dst, &g)| {
                    dst[0] = g;
                    dst[1] = g;
                    dst[2] = g;
                });
            RgbImage::from_raw(w, h, out).expect("luma to rgb")
        }
        other => {
            let rgba = other.to_rgba8();
            let (w, h) = rgba.dimensions();
            let src = rgba.as_raw();
            let mut out = vec![0u8; (w * h * 3) as usize];
            out.par_chunks_mut(3)
                .zip(src.par_chunks(4))
                .for_each(|(dst, px)| {
                    let a = px[3] as u32;
                    if a == 255 {
                        dst[0] = px[0];
                        dst[1] = px[1];
                        dst[2] = px[2];
                    } else if a == 0 {
                        dst[0] = 255;
                        dst[1] = 255;
                        dst[2] = 255;
                    } else {
                        let inv_a = 255 - a;
                        dst[0] = ((px[0] as u32 * a + 255 * inv_a) / 255) as u8;
                        dst[1] = ((px[1] as u32 * a + 255 * inv_a) / 255) as u8;
                        dst[2] = ((px[2] as u32 * a + 255 * inv_a) / 255) as u8;
                    }
                });
            RgbImage::from_raw(w, h, out).expect("rgba flatten")
        }
    }
}

/// If the image is dark-mode (dark background with light text), invert RGB/gray in place so
/// neural OCR & layout pipelines see dark-on-light text like standard documents without cloning.
fn maybe_invert_dark_mode_in_place(rgb: &mut RgbImage, gray: &mut GrayImage) {
    let raw = gray.as_raw();
    if raw.is_empty() {
        return;
    }
    let step = (raw.len() / 8_192).max(1);
    let mut sum = 0u64;
    let mut count = 0u64;
    for &p in raw.iter().step_by(step) {
        sum += p as u64;
        count += 1;
    }
    let mean = sum as f32 / count.max(1) as f32;
    if mean < 92.0 {
        rgb.as_mut().par_iter_mut().for_each(|p| *p = 255 - *p);
        gray.as_mut().par_iter_mut().for_each(|p| *p = 255 - *p);
    }
}

/// Deterministic preprocessing entry point.
///
/// Preserves clean anti-aliased pixels on screenshots (avoiding destructive binarization),
/// while normalizing uneven illumination, contrast, and skew on photographed documents/whiteboards.
pub fn preprocess(img: &DynamicImage, preset: OcrPreset, max_side_len: u32) -> PreprocessedImage {
    let mut rgb = flatten_to_rgb_white(img);
    let (orig_w, orig_h) = rgb.dimensions();
    let max_orig = orig_w.max(orig_h);
    let scale = if max_side_len > 0 && max_orig > max_side_len * 2 {
        // Only downscale huge photos (>2x max_side_len) before preprocessing so tiny text keeps detail.
        let target_max = max_side_len * 2;
        let s = target_max as f32 / max_orig as f32;
        let nw = ((orig_w as f32 * s).round() as u32).max(1);
        let nh = ((orig_h as f32 * s).round() as u32).max(1);
        rgb = image::imageops::resize(&rgb, nw, nh, FilterType::Triangle);
        nw as f32 / orig_w as f32
    } else {
        1.0
    };

    let mut gray = rgb_to_gray_fast(&rgb);
    let resolved_preset = match preset {
        OcrPreset::Auto => analyze_image_preset(&gray),
        other => other,
    };

    maybe_invert_dark_mode_in_place(&mut rgb, &mut gray);

    let (mut clean_rgb, mut clean_gray) = match resolved_preset {
        OcrPreset::Screenshot | OcrPreset::Auto => (rgb, gray),
        OcrPreset::Document => {
            let stretched = contrast_stretch(&rgb, 0.01, 0.99);
            let g = rgb_to_gray_fast(&stretched);
            (stretched, g)
        }
        OcrPreset::Whiteboard | OcrPreset::Handwriting => {
            let radius = ((rgb.width().min(rgb.height()) / 18).clamp(15, 64)) as u32;
            let illum = apply_illumination_to_rgb(&rgb, &gray, radius);
            let stretched = contrast_stretch(&illum, 0.01, 0.985);
            let g = rgb_to_gray_fast(&stretched);
            (stretched, g)
        }
    };

    let skew_angle_deg = match resolved_preset {
        OcrPreset::Screenshot => 0.0,
        _ => estimate_skew_angle(&clean_gray, 15.0),
    };

    if skew_angle_deg.abs() >= 0.45 {
        clean_rgb = rotate_rgb_bilinear(&clean_rgb, -skew_angle_deg);
        clean_gray = rgb_to_gray_fast(&clean_rgb);
    }

    PreprocessedImage {
        rgb: clean_rgb,
        gray: clean_gray,
        scale,
        skew_angle_deg,
        resolved_preset,
    }
}

/// Convert `RgbImage` back to `Luma` for tests or callers.
#[allow(dead_code)]
pub fn to_luma_pixel(p: Rgb<u8>) -> Luma<u8> {
    Luma([((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_striped_test_image(w: u32, h: u32, angle_deg: f32) -> RgbImage {
        let mut img = RgbImage::from_pixel(w, h, Rgb([250, 250, 250]));
        // Draw crisp horizontal text-like bars across the image.
        for row in [60u32, 110, 160, 210, 260, 310] {
            for y in row..(row + 10) {
                for x in 50..(w - 50) {
                    if (x / 12) % 3 != 0 {
                        img.put_pixel(x, y, Rgb([20, 20, 20]));
                    }
                }
            }
        }
        rotate_rgb_bilinear(&img, angle_deg)
    }

    #[test]
    fn deskew_recovers_positive_and_negative_angles() {
        for target_skew in [7.0f32, -5.0f32] {
            let skewed = make_striped_test_image(420, 380, target_skew);
            let gray = rgb_to_gray_fast(&skewed);
            let estimated = estimate_skew_angle(&gray, 15.0);
            assert!(
                (estimated - target_skew).abs() <= 1.0,
                "expected ~{target_skew}, got {estimated}"
            );
        }
    }

    #[test]
    fn illumination_normalization_and_sauvola_handle_gradient() {
        let w = 240u32;
        let h = 120u32;
        let mut raw = vec![0u8; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                // Strong diagonal illumination gradient from 70 to 245.
                let bg = 70.0 + 175.0 * (x as f32 / w as f32);
                let is_text = (45..=65).contains(&y) && (30..=210).contains(&x) && ((x / 8) % 2 == 0);
                let val = if is_text { bg * 0.35 } else { bg };
                raw[(y * w + x) as usize] = val.clamp(0.0, 255.0) as u8;
            }
        }
        let gray = GrayImage::from_raw(w, h, raw).unwrap();
        let norm = normalize_illumination(&gray, 25);
        let left_bg = norm.get_pixel(10, 10)[0];
        let right_bg = norm.get_pixel(w - 10, 10)[0];
        assert!(left_bg > 200 && right_bg > 200, "left={left_bg} right={right_bg}");

        let bin = sauvola_binarize(&norm, 25, 0.2);
        assert_eq!(bin.get_pixel(34, 55)[0], 0, "text pixel must be ink (0)");
        assert_eq!(bin.get_pixel(10, 10)[0], 255, "bg pixel must be white (255)");
    }

    #[test]
    fn screenshot_preset_is_detected_for_clean_image() {
        let mut img = GrayImage::from_pixel(300, 200, Luma([255]));
        for y in 40..60 {
            for x in 40..220 {
                img.put_pixel(x, y, Luma([16]));
            }
        }
        assert_eq!(analyze_image_preset(&img), OcrPreset::Screenshot);
    }
}
