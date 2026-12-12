//! Egui-free stroke smoothing and width maths (shared by every front end).

use crate::model::ink::{PenTool, StrokeSample};


/// How incoming pen samples are smoothed while writing (the "writing feel").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum WritingFeel {
    /// Exponential smoothing driven by the Stabilization setting.
    #[default]
    Balanced,
    /// Average of the last ten samples.
    ArithmeticMean,
    /// A weight on a spring that follows the pen: smooth, with a slight trailing feel.
    SpringMass,
    /// Light smoothing; the stroke is then fitted with a cubic (Catmull-Rom) spline.
    CubicSpline,
    /// Zero-overshoot midpoint quadratic Bézier curve fitting (`(mid(a, b), b, mid(b, c))`).
    MidpointBezier,
    /// The raw samples, untouched.
    Direct,
}

#[cfg(test)]
impl WritingFeel {
    pub const ALL: [WritingFeel; 6] = [
        Self::Balanced,
        Self::ArithmeticMean,
        Self::SpringMass,
        Self::CubicSpline,
        Self::MidpointBezier,
        Self::Direct,
    ];
}

static MIDPOINT_BEZIER_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Enable or disable zero-overshoot midpoint quadratic Bézier curve fitting during stroke tessellation.
pub fn set_midpoint_bezier_mode(enabled: bool) {
    MIDPOINT_BEZIER_MODE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

#[inline]
pub fn midpoint_bezier_mode() -> bool {
    MIDPOINT_BEZIER_MODE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Per-stroke memory for the writing feels (zero-allocation fixed ring on stack).
#[derive(Debug, Clone)]
pub struct FeelState {
    raw: [StrokeSample; 10],
    raw_len: u8,
    raw_head: u8,
    vel: (f32, f32),
}

impl Default for FeelState {
    fn default() -> Self {
        let zero = StrokeSample {
            x: 0.0,
            y: 0.0,
            pressure: 0.0,
            tilt_x: 0.0,
            tilt_y: 0.0,
            timestamp_ms: 0,
        };
        Self {
            raw: [zero; 10],
            raw_len: 0,
            raw_head: 0,
            vel: (0.0, 0.0),
        }
    }
}

/// Strict IEEE-754 finiteness guard for a stroke sample.
#[inline]
pub fn sample_is_finite(s: &StrokeSample) -> bool {
    s.x.is_finite() && s.y.is_finite() && s.pressure.is_finite() && s.tilt_x.is_finite() && s.tilt_y.is_finite()
}

/// Smooth one incoming sample. `prev` is the previous *output* sample, `stab` the Stabilization setting.
pub fn feel_step(feel: WritingFeel, st: &mut FeelState, prev: &StrokeSample, raw: &StrokeSample, stab: f32) -> StrokeSample {
    if !raw.x.is_finite() || !raw.y.is_finite() {
        return *prev;
    }
    let s_clamped = if stab.is_finite() { stab.clamp(0.0, 0.95) } else { 0.0 };
    match feel {
        WritingFeel::Balanced => ema_smooth_point(prev, raw, s_clamped),
        WritingFeel::Direct => *raw,
        WritingFeel::CubicSpline => ema_smooth_point(prev, raw, s_clamped),
        WritingFeel::MidpointBezier => {
            let win = 3usize;
            if (st.raw_len as usize) < win {
                let idx = st.raw_len as usize;
                st.raw[idx] = *raw;
                st.raw_len += 1;
            } else {
                let idx = (st.raw_head as usize) % win;
                st.raw[idx] = *raw;
                st.raw_head = ((idx + 1) % win) as u8;
            }
            let len = (st.raw_len as usize).min(win);
            let n = len as f32;
            let (sx, sy, sp) = st.raw[..len]
                .iter()
                .fold((0.0, 0.0, 0.0), |a, s| (a.0 + s.x, a.1 + s.y, a.2 + s.pressure));
            let avg = StrokeSample {
                x: sx / n,
                y: sy / n,
                pressure: sp / n,
                tilt_x: raw.tilt_x,
                tilt_y: raw.tilt_y,
                timestamp_ms: raw.timestamp_ms,
            };
            if !sample_is_finite(&avg) {
                return *prev;
            }
            if s_clamped > 0.01 {
                ema_smooth_point(prev, &avg, s_clamped * 0.55)
            } else {
                avg
            }
        }
        WritingFeel::ArithmeticMean => {
            if st.raw_len < 10 {
                let idx = st.raw_len as usize;
                st.raw[idx] = *raw;
                st.raw_len += 1;
            } else {
                let idx = st.raw_head as usize;
                st.raw[idx] = *raw;
                st.raw_head = (st.raw_head + 1) % 10;
            }
            let len = st.raw_len as usize;
            let n = len as f32;
            let (sx, sy, sp) = st.raw[..len]
                .iter()
                .fold((0.0, 0.0, 0.0), |a, s| (a.0 + s.x, a.1 + s.y, a.2 + s.pressure));
            let mean = StrokeSample { x: sx / n, y: sy / n, pressure: sp / n, tilt_x: raw.tilt_x, tilt_y: raw.tilt_y, timestamp_ms: raw.timestamp_ms };
            if s_clamped > 0.01 {
                ema_smooth_point(prev, &mean, s_clamped * 0.65)
            } else {
                mean
            }
        }
        WritingFeel::SpringMass => {
            if s_clamped <= 0.001 {
                st.vel = (0.0, 0.0);
                return *raw;
            }
            let k = (0.52 - s_clamped * 0.38).clamp(0.10, 0.55);
            let damp = (0.56 + s_clamped * 0.24).clamp(0.54, 0.80);
            st.vel.0 = (st.vel.0 + (raw.x - prev.x) * k) * damp;
            st.vel.1 = (st.vel.1 + (raw.y - prev.y) * k) * damp;
            let (x, y) = (prev.x + st.vel.0, prev.y + st.vel.1);
            StrokeSample {
                x: if x.is_finite() { x } else { raw.x },
                y: if y.is_finite() { y } else { raw.y },
                pressure: prev.pressure + (raw.pressure - prev.pressure) * 0.5,
                tilt_x: raw.tilt_x,
                tilt_y: raw.tilt_y,
                timestamp_ms: raw.timestamp_ms,
            }
        }
    }
}

/// Velocity-adaptive Exponential Moving Average smoothing applied in real-time during capture.
/// Small micro-jitter at low speed stays smoothed, while fast handwriting ramps `alpha` toward 1.0
/// so ink tracks the stylus/cursor tip with near-zero trailing lag.
pub fn ema_smooth_point(prev: &StrokeSample, raw: &StrokeSample, stabilization: f32) -> StrokeSample {
    let stab = if stabilization.is_finite() { stabilization.clamp(0.0, 0.95) } else { 0.0 };
    if stab <= 0.001 {
        return *raw;
    }
    // Nonlinear GoodNotes-style stabilization curve:
    // 0% -> raw (alpha=1.0), 30% -> crisp everyday smoothing (~0.45), 80-90% -> silky heavy stabilization (~0.04-0.08).
    let base_alpha = (1.0 - stab).powf(2.2).clamp(0.035, 1.0);
    let dt_ms = raw.timestamp_ms.saturating_sub(prev.timestamp_ms);
    let vel_boost = if dt_ms > 0 {
        let dx = raw.x - prev.x;
        let dy = raw.y - prev.y;
        let dist = (dx * dx + dy * dy).sqrt();
        let speed = dist / (dt_ms as f32);
        // Keep velocity catch-up subtle at high stabilization so strokes stay visibly steady.
        let boost_cap = (0.14 * (1.0 - stab * 0.65)).max(0.03);
        (speed * 0.25).clamp(0.0, boost_cap) * (1.0 - base_alpha)
    } else {
        0.0
    };
    let max_alpha = (base_alpha + 0.18).min(0.98).max(base_alpha);
    let alpha = (base_alpha + vel_boost).clamp(base_alpha, max_alpha);
    StrokeSample {
        x: prev.x + (raw.x - prev.x) * alpha,
        y: prev.y + (raw.y - prev.y) * alpha,
        pressure: prev.pressure + (raw.pressure - prev.pressure) * (alpha * 0.35 + 0.65),
        tilt_x: raw.tilt_x,
        tilt_y: raw.tilt_y,
        timestamp_ms: raw.timestamp_ms,
    }
}

/// Zero-overshoot midpoint quadratic Bézier resampling: `(mid(a, b), b, mid(b, c))`.
/// Guarantees C1-smooth curve joints strictly inside the input hull with per-segment finiteness guards.
#[allow(dead_code)]
pub fn midpoint_quadratic_resample(samples: &[StrokeSample], min_subdivisions: usize, px_per_mm: f32) -> Vec<StrokeSample> {
    let valid: Vec<StrokeSample> = samples.iter().copied().filter(sample_is_finite).collect();
    if valid.len() <= 2 {
        return valid;
    }
    let lerp_s = |a: StrokeSample, b: StrokeSample, t: f32| StrokeSample {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * t,
        tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * t,
        timestamp_ms: a.timestamp_ms + ((b.timestamp_ms.saturating_sub(a.timestamp_ms)) as f32 * t) as u64,
    };
    let n = valid.len();
    let mut out = Vec::with_capacity(n * min_subdivisions.max(2) + 2);
    out.push(valid[0]);
    let mut prev_mid = valid[0];
    for i in 1..(n - 1) {
        let ctrl = valid[i];
        let next_mid = lerp_s(ctrl, valid[i + 1], 0.5);
        if !sample_is_finite(&prev_mid) || !sample_is_finite(&ctrl) || !sample_is_finite(&next_mid) {
            continue;
        }
        let chord_px = (next_mid.x - prev_mid.x).hypot(next_mid.y - prev_mid.y) * px_per_mm.max(1.0);
        let subs = if px_per_mm > 0.0 {
            ((chord_px / 2.6).ceil() as usize).clamp(min_subdivisions.max(1), 10)
        } else {
            min_subdivisions.max(2)
        };
        for s in 1..=subs {
            let t = s as f32 / subs as f32;
            let inv = 1.0 - t;
            let w0 = inv * inv;
            let w1 = 2.0 * inv * t;
            let w2 = t * t;
            let pt = StrokeSample {
                x: w0 * prev_mid.x + w1 * ctrl.x + w2 * next_mid.x,
                y: w0 * prev_mid.y + w1 * ctrl.y + w2 * next_mid.y,
                pressure: (w0 * prev_mid.pressure + w1 * ctrl.pressure + w2 * next_mid.pressure).clamp(0.02, 1.0),
                tilt_x: w0 * prev_mid.tilt_x + w1 * ctrl.tilt_x + w2 * next_mid.tilt_x,
                tilt_y: w0 * prev_mid.tilt_y + w1 * ctrl.tilt_y + w2 * next_mid.tilt_y,
                timestamp_ms: ctrl.timestamp_ms,
            };
            if sample_is_finite(&pt) {
                out.push(pt);
            }
        }
        prev_mid = next_mid;
    }
    if let Some(&last) = valid.last()
        && sample_is_finite(&last)
    {
        out.push(last);
    }
    out
}

/// Evaluate Catmull-Rom spline interpolation over stroke samples.
#[allow(dead_code)]
pub fn catmull_rom_resample(samples: &[StrokeSample], subdivisions: usize) -> Vec<StrokeSample> {
    catmull_rom_adaptive(samples, subdivisions, 0.0)
}

/// Catmull-Rom resampling where each segment gets enough subdivisions to look round on screen:
/// roughly one point every 3 px (`px_per_mm` > 0), never fewer than `min_subdivisions`.
pub fn catmull_rom_adaptive(samples: &[StrokeSample], min_subdivisions: usize, px_per_mm: f32) -> Vec<StrokeSample> {
    if samples.len() < 3 || (min_subdivisions <= 1 && px_per_mm <= 0.0) {
        return samples.to_vec();
    }
    let n = samples.len();
    let mut out = Vec::with_capacity(n * min_subdivisions.max(2));
    // Reflected virtual end points keep the curve tangent at the ends (no zero-length knots).
    let refl = |a: &StrokeSample, b: &StrokeSample| StrokeSample { x: 2.0 * a.x - b.x, y: 2.0 * a.y - b.y, ..*a };
    let mut prev_d12: Option<(f32, f32)> = None;
    let mut prev_d23: Option<(f32, f32)> = None;

    for i in 0..n - 1 {
        let p1 = samples[i];
        let p2 = samples[i + 1];
        let p0 = if i == 0 { refl(&p1, &p2) } else { samples[i - 1] };
        let p3 = if i + 2 < n { samples[i + 2] } else { refl(&p2, &p1) };

        // Centripetal parameterisation (alpha = 0.5): reuse adjacent chord lengths across segments.
        let dt01 = if let Some(d) = prev_d12 {
            d.0
        } else {
            let dx = p1.x - p0.x;
            let dy = p1.y - p0.y;
            (dx * dx + dy * dy).sqrt().sqrt().max(1e-3)
        };
        let (dt12, seg_dist) = if let Some(d) = prev_d23 {
            d
        } else {
            let dx = p2.x - p1.x;
            let dy = p2.y - p1.y;
            let dist = (dx * dx + dy * dy).sqrt();
            (dist.sqrt().max(1e-3), dist)
        };
        let (dt23, d23_dist) = {
            let dx = p3.x - p2.x;
            let dy = p3.y - p2.y;
            let dist = (dx * dx + dy * dy).sqrt();
            (dist.sqrt().max(1e-3), dist)
        };
        prev_d12 = Some((dt12, seg_dist));
        prev_d23 = Some((dt23, d23_dist));

        let t0 = 0.0f32;
        let t1 = t0 + dt01;
        let t2 = t1 + dt12;
        let t3 = t2 + dt23;
        let inv_t10 = 1.0 / dt01;
        let inv_t21 = 1.0 / dt12;
        let inv_t32 = 1.0 / dt23;
        let inv_t20 = 1.0 / (t2 - t0);
        let inv_t31 = 1.0 / (t3 - t1);

        let seg_len_px = seg_dist * px_per_mm;
        let subdivisions = ((seg_len_px / 3.0).ceil() as usize).clamp(min_subdivisions.max(1), 28);
        let inv_sub = 1.0 / subdivisions as f32;
        let (q0, q1, q2, q3) = ((p0.x, p0.y), (p1.x, p1.y), (p2.x, p2.y), (p3.x, p3.y));
        let (dx01, dy01) = (q1.0 - q0.0, q1.1 - q0.1);
        let (dx12, dy12) = (q2.0 - q1.0, q2.1 - q1.1);
        let (dx23, dy23) = (q3.0 - q2.0, q3.1 - q2.1);
        let dp = p2.pressure - p1.pressure;
        let dtx = p2.tilt_x - p1.tilt_x;
        let dty = p2.tilt_y - p1.tilt_y;
        let dts = p2.timestamp_ms.saturating_sub(p1.timestamp_ms) as f32;

        for step in 0..subdivisions {
            let u = step as f32 * inv_sub;
            let t = t1 + dt12 * u;
            let w01 = (t - t0) * inv_t10;
            let w12 = (t - t1) * inv_t21;
            let w23 = (t - t2) * inv_t32;
            let a1 = (q0.0 + dx01 * w01, q0.1 + dy01 * w01);
            let a2 = (q1.0 + dx12 * w12, q1.1 + dy12 * w12);
            let a3 = (q2.0 + dx23 * w23, q2.1 + dy23 * w23);
            let w02 = (t - t0) * inv_t20;
            let w13 = (t - t1) * inv_t31;
            let b1 = (a1.0 + (a2.0 - a1.0) * w02, a1.1 + (a2.1 - a1.1) * w02);
            let b2 = (a2.0 + (a3.0 - a2.0) * w13, a2.1 + (a3.1 - a2.1) * w13);
            let c = (b1.0 + (b2.0 - b1.0) * w12, b1.1 + (b2.1 - b1.1) * w12);
            out.push(StrokeSample {
                x: c.0,
                y: c.1,
                pressure: (p1.pressure + dp * u).clamp(0.05, 1.0),
                tilt_x: p1.tilt_x + dtx * u,
                tilt_y: p1.tilt_y + dty * u,
                timestamp_ms: p1.timestamp_ms + (dts * u) as u64,
            });
        }
    }
    if let Some(last) = samples.last() {
        out.push(*last);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmoothLevel {
    None,
    Subtle,
    Medium,
    High,
}

impl SmoothLevel {
    pub const ALL: [SmoothLevel; 4] = [Self::None, Self::Subtle, Self::Medium, Self::High];
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Off",
            Self::Subtle => "Subtle",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }
}

/// Handwriting clean-up, ported from VEditor's `smoothStrokePoints`:
///  1. drop micro-jitter,
///  2. low-pass the pressure and bound its slope along the arc length,
///  3. a multi-pass corner-preserving Taubin (lambda/mu) filter that removes pixel-grid
///     staircases without rounding real letter corners or shrinking small loops.
///
/// Distances are millimetres (VEditor works in PDF points, 1 pt = 0.3528 mm).
pub fn smooth_stroke_points(points: &[StrokeSample], level: SmoothLevel) -> Vec<StrokeSample> {
    const PT: f32 = 0.3528;
    if points.len() <= 2 {
        return points.to_vec();
    }
    // 1. micro-jitter (squared distance avoids sqrt on every sample + pre-allocated buffer)
    let min_d = 0.14 * PT;
    let min_d_sq = min_d * min_d;
    let mut d: Vec<StrokeSample> = Vec::with_capacity(points.len());
    d.push(points[0]);
    for p in &points[1..points.len() - 1] {
        if let Some(l) = d.last() {
            let dx = p.x - l.x;
            let dy = p.y - l.y;
            if dx * dx + dy * dy >= min_d_sq {
                d.push(*p);
            }
        }
    }
    let last_in = *points.last().unwrap();
    let kept = *d.last().unwrap();
    if (last_in.x - kept.x).hypot(last_in.y - kept.y) >= 0.02 * PT || d.len() == 1 {
        d.push(last_in);
    } else {
        *d.last_mut().unwrap() = last_in;
    }
    if d.len() <= 2 {
        return d;
    }
    let n = d.len();

    // 2. pressure low-pass + arc-length slope clamp (reusing thread-local scratch)
    thread_local! {
        static PRESSURE_SCRATCH: std::cell::RefCell<(Vec<f32>, Vec<f32>)> = const { std::cell::RefCell::new((Vec::new(), Vec::new())) };
    }
    let max_slope = 0.45 / PT;
    PRESSURE_SCRATCH.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (ref mut raw, ref mut pr) = *guard;
        raw.clear();
        raw.extend(d.iter().map(|p| p.pressure));
        pr.clear();
        pr.reserve(n);
        for i in 0..n {
            pr.push(raw[i.saturating_sub(1)] * 0.12 + raw[i] * 0.76 + raw[(i + 1).min(n - 1)] * 0.12);
        }
        for i in 1..n {
            let ds = (d[i].x - d[i - 1].x).hypot(d[i].y - d[i - 1].y);
            let md = (ds * max_slope).max(0.05);
            pr[i] = pr[i].clamp(pr[i - 1] - md, pr[i - 1] + md);
        }
        for i in (0..n - 1).rev() {
            let ds = (d[i + 1].x - d[i].x).hypot(d[i + 1].y - d[i].y);
            let md = (ds * max_slope).max(0.05);
            pr[i] = pr[i].clamp(pr[i + 1] - md, pr[i + 1] + md);
        }
        for (p, v) in d.iter_mut().zip(pr.iter()) {
            p.pressure = v.clamp(0.02, 1.0);
        }
    });
    if level == SmoothLevel::None {
        return d;
    }

    // 3. Taubin corner-preserving staircase filter
    let (max_off, lambda, passes) = match level {
        SmoothLevel::Subtle => (0.32 * PT, 0.34f32, 2),
        SmoothLevel::Medium => (0.62 * PT, 0.45, 3),
        _ => (0.85 * PT, 0.52, 3),
    };
    #[derive(Default)]
    struct SmoothScratch {
        cx: Vec<f32>,
        cy: Vec<f32>,
        tx: Vec<f32>,
        ty: Vec<f32>,
        lap_x: Vec<f32>,
        lap_y: Vec<f32>,
        cw: Vec<f32>,
    }
    thread_local! {
        static SCRATCH: std::cell::RefCell<SmoothScratch> = std::cell::RefCell::new(SmoothScratch::default());
    }

    let mu = -0.5 * lambda;
    let chord_max = 7.0 * PT;
    let pix_chord = 2.6 * PT;
    SCRATCH.with(|cell| {
        let mut s = cell.borrow_mut();
        s.cx.clear();
        s.cy.clear();
        s.cx.extend(d.iter().map(|p| p.x));
        s.cy.extend(d.iter().map(|p| p.y));
        s.tx.resize(n, 0.0);
        s.ty.resize(n, 0.0);
        s.lap_x.resize(n, 0.0);
        s.lap_y.resize(n, 0.0);
        s.cw.resize(n, 0.0);
        let SmoothScratch { cx, cy, tx, ty, lap_x, lap_y, cw } = &mut *s;
        tx.copy_from_slice(cx);
        ty.copy_from_slice(cy);
        for _ in 0..passes {
            tx[0] = cx[0];
            ty[0] = cy[0];
            tx[n - 1] = cx[n - 1];
            ty[n - 1] = cy[n - 1];
            lap_x.fill(0.0);
            lap_y.fill(0.0);
            cw.fill(0.0);
            for i in 1..n - 1 {
                let (dx1, dy1) = (cx[i] - cx[i - 1], cy[i] - cy[i - 1]);
                let (dx2, dy2) = (cx[i + 1] - cx[i], cy[i + 1] - cy[i]);
                let (l1, l2) = (dx1.hypot(dy1), dx2.hypot(dy2));
                let max_chord = l1.max(l2);
                if max_chord < chord_max && l1 > 1e-4 * PT && l2 > 1e-4 * PT {
                    let cos1 = (dx1 * dx2 + dy1 * dy2) / (l1 * l2);
                    let mut cos_eff = cos1;
                    if n >= 5 {
                        let ip = i.saturating_sub(2);
                        let inx = (i + 2).min(n - 1);
                        let (m1x, m1y) = (cx[i] - cx[ip], cy[i] - cy[ip]);
                        let (m2x, m2y) = (cx[inx] - cx[i], cy[inx] - cy[i]);
                        let (ml1, ml2) = (m1x.hypot(m1y), m2x.hypot(m2y));
                        if ml1 > 1e-4 * PT && ml2 > 1e-4 * PT {
                            let cos_macro = (m1x * m2x + m1y * m2y) / (ml1 * ml2);
                            cos_eff = if max_chord < pix_chord && cos_macro > 0.2 {
                                cos1.max(cos_macro)
                            } else {
                                0.55 * cos1 + 0.45 * cos1.max(cos_macro)
                            };
                        }
                    }
                    let c_preserve = ((cos_eff + 0.35) / 1.35).clamp(0.0, 1.0);
                    let chord_factor = (1.0 - max_chord / chord_max).max(0.0);
                    let w = lambda * c_preserve * (0.5 + 0.5 * chord_factor);
                    let target_x = (l2 * cx[i - 1] + l1 * cx[i + 1]) / (l1 + l2);
                    let target_y = (l2 * cy[i - 1] + l1 * cy[i + 1]) / (l1 + l2);
                    let (lx, ly) = (target_x - cx[i], target_y - cy[i]);
                    lap_x[i] = lx;
                    lap_y[i] = ly;
                    cw[i] = c_preserve;
                    tx[i] = cx[i] + lx * w;
                    ty[i] = cy[i] + ly * w;
                } else {
                    tx[i] = cx[i];
                    ty[i] = cy[i];
                }
            }
            for i in 1..n - 1 {
                let (mut x, mut y) = (tx[i], ty[i]);
                if cw[i] > 0.0 {
                    let ax = 0.25 * lap_x[i - 1] + 0.5 * lap_x[i] + 0.25 * lap_x[i + 1];
                    let ay = 0.25 * lap_y[i - 1] + 0.5 * lap_y[i] + 0.25 * lap_y[i + 1];
                    if lap_x[i] * ax + lap_y[i] * ay > 0.0 {
                        x += ax * mu * cw[i];
                        y += ay * mu * cw[i];
                    }
                }
                cx[i] = x;
                cy[i] = y;
            }
        }
        let mut out = Vec::with_capacity(n);
        out.push(d[0]);
        for i in 1..n - 1 {
            let (mut dx, mut dy) = (cx[i] - d[i].x, cy[i] - d[i].y);
            let shift = dx.hypot(dy);
            if shift > max_off {
                let k = max_off / shift;
                dx *= k;
                dy *= k;
            }
            out.push(StrokeSample { x: d[i].x + dx, y: d[i].y + dy, ..d[i] });
        }
        out.push(d[n - 1]);
        out
    })
}

/// Highlighter point prep: drop sub-0.45pt duplicates so the marker locks in without lag.
pub fn prepare_highlighter_points(points: &[StrokeSample]) -> Vec<StrokeSample> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let min_d = 0.45 * 0.3528;
    let mut out = vec![points[0]];
    for p in &points[1..points.len() - 1] {
        let l = out.last().unwrap();
        if (p.x - l.x).hypot(p.y - l.y) >= min_d {
            out.push(*p);
        }
    }
    let last = *points.last().unwrap();
    let l = *out.last().unwrap();
    if (last.x - l.x).hypot(last.y - l.y) >= 0.05 * 0.3528 || out.len() == 1 {
        out.push(last);
    } else {
        *out.last_mut().unwrap() = last;
    }
    out
}

/// Width multiplier from pen tilt (degrees, `tilt_x`/`tilt_y` as reported by the digitizer, up to
/// about +-60). Upright (0, 0) is exactly 1.0, so strokes without tilt data render as before.
///
/// * Pencil: lying the pencil on its side shades with the broad edge: up to 2.6x at 60 degrees.
/// * Brush: the bristles splay: up to 1.8x.
/// * Fountain: the nib flattens slightly: up to 1.3x.
static CALLIGRAPHY_ANGLE_TENTHS_DEG: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(450);

/// Set the global Calligraphy chisel nib angle in degrees (`0.0..=90.0`).
#[allow(dead_code)]
pub fn set_calligraphy_angle_deg(deg: f32) {
    let clamped = (deg.clamp(0.0, 90.0) * 10.0).round() as i32;
    CALLIGRAPHY_ANGLE_TENTHS_DEG.store(clamped, std::sync::atomic::Ordering::Relaxed);
}

#[inline]
pub fn calligraphy_angle_deg() -> f32 {
    CALLIGRAPHY_ANGLE_TENTHS_DEG.load(std::sync::atomic::Ordering::Relaxed) as f32 * 0.1
}

/// * Ballpoint and Calligraphy are tilt independent.
#[inline]
pub fn tilt_width_factor(tool: PenTool, tilt_x: f32, tilt_y: f32) -> f32 {
    let gain = match tool {
        PenTool::Pencil => 1.6,
        PenTool::BrushPen => 0.8,
        PenTool::FountainPen => 0.3,
        _ => return 1.0,
    };
    let sq = tilt_x * tilt_x + tilt_y * tilt_y;
    if sq <= 1e-6 {
        return 1.0;
    }
    let mag = (sq.sqrt() * (1.0 / 60.0)).min(1.0);
    1.0 + gain * mag * mag.sqrt()
}

/// Compute per-sample half-width in mm according to the pen profile, velocity, and taper.
pub fn compute_sample_radius_mm(
    tool: PenTool,
    base_width_mm: f32,
    samples: &[StrokeSample],
    idx: usize,
) -> f32 {
    compute_sample_radius_mm_ex(tool, base_width_mm, samples, idx, true, true)
}

/// Like [`compute_sample_radius_mm`], with explicit start/end endcap taper control so incremental
/// live chunks never falsely taper at internal split boundaries.
pub fn compute_sample_radius_mm_ex(
    tool: PenTool,
    base_width_mm: f32,
    samples: &[StrokeSample],
    idx: usize,
    taper_start: bool,
    taper_end: bool,
) -> f32 {
    let s = &samples[idx];
    let n = samples.len();
    let base_r = (base_width_mm * 0.5).max(0.05);

    let taper = || -> f32 {
        if n >= 4 && (taper_start || taper_end) {
            let dist_start = if taper_start { idx as f32 * (1.0 / 3.0) } else { 1.0 };
            let dist_end = if taper_end { (n - 1 - idx) as f32 * (1.0 / 3.0) } else { 1.0 };
            dist_start.min(dist_end).clamp(0.35, 1.0)
        } else {
            1.0
        }
    };

    let tilt = tilt_width_factor(tool, s.tilt_x, s.tilt_y);
    tilt * match tool {
        PenTool::FountainPen => {
            let vel = if idx > 0 {
                let prev = &samples[idx - 1];
                let dx = s.x - prev.x;
                let dy = s.y - prev.y;
                let dt = (s.timestamp_ms.saturating_sub(prev.timestamp_ms)).max(1) as f32;
                (dx * dx + dy * dy).sqrt() / dt
            } else {
                0.0
            };
            let pressure_factor = 0.55 + s.pressure * 0.75;
            let vel_factor = (1.12 - (vel * 0.35).min(0.45)).clamp(0.65, 1.15);
            base_r * pressure_factor * vel_factor * taper()
        }
        PenTool::BallpointPen => base_r * (0.95 + s.pressure * 0.10),
        PenTool::BrushPen => {
            let p = s.pressure.clamp(0.0, 1.0);
            base_r * (0.2 + p * p * 2.0) * taper()
        }
        PenTool::Fineliner | PenTool::Highlighter => base_r,
        PenTool::Pencil => {
            let grain = 0.85 + ((idx as f32 * 1.73).sin() * 0.15);
            base_r * (0.7 + s.pressure * 0.5) * grain
        }
        PenTool::Calligraphy => {
            let a = samples[idx.saturating_sub(1)];
            let b = samples[(idx + 1).min(n - 1)];
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len_sq = dx * dx + dy * dy;
            let rad = calligraphy_angle_deg().to_radians();
            let (sin_a, cos_a) = rad.sin_cos();
            let across = if len_sq > 1e-12 {
                // |sin(stroke_angle - nib_angle)| = |dy * cos_a - dx * sin_a| / hypot(dx, dy)
                (dy * cos_a - dx * sin_a).abs() / len_sq.sqrt()
            } else {
                sin_a.abs().max(0.35)
            };
            base_r * (0.22 + 1.1 * across) * (0.75 + s.pressure * 0.4) * taper()
        }
    }
}

/// Ramer-Douglas-Peucker polyline simplification keeping pressure, tilt, and timestamps.
pub fn rdp_simplify(samples: &[StrokeSample], epsilon_mm: f32) -> Vec<StrokeSample> {
    if samples.len() <= 2 || epsilon_mm <= 0.0 {
        return samples.to_vec();
    }
    let mut keep = vec![false; samples.len()];
    keep[0] = true;
    keep[samples.len() - 1] = true;
    let mut stack = vec![(0usize, samples.len() - 1)];
    while let Some((start, end)) = stack.pop() {
        if end <= start + 1 {
            continue;
        }
        let (ax, ay) = (samples[start].x, samples[start].y);
        let (bx, by) = (samples[end].x, samples[end].y);
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let mut best_i = start;
        let mut best_d = -1.0f32;
        for (i, pt) in samples.iter().enumerate().take(end).skip(start + 1) {
            let d = if len_sq < 1e-8 {
                (pt.x - ax).hypot(pt.y - ay)
            } else {
                ((pt.x - ax) * dy - (pt.y - ay) * dx).abs() / len_sq.sqrt()
            };
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        if best_d > epsilon_mm {
            keep[best_i] = true;
            stack.push((start, best_i));
            stack.push((best_i, end));
        }
    }
    samples
        .iter()
        .zip(keep)
        .filter_map(|(s, k)| k.then_some(*s))
        .collect()
}

/// Chaikin corner-cutting smoothing, preserving endpoints and linearly interpolating pen attributes.
pub fn chaikin_smooth(samples: &[StrokeSample], iterations: usize) -> Vec<StrokeSample> {
    if samples.len() <= 2 || iterations == 0 {
        return samples.to_vec();
    }
    let lerp = |a: StrokeSample, b: StrokeSample, t: f32| StrokeSample {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
        pressure: a.pressure + (b.pressure - a.pressure) * t,
        tilt_x: a.tilt_x + (b.tilt_x - a.tilt_x) * t,
        tilt_y: a.tilt_y + (b.tilt_y - a.tilt_y) * t,
        timestamp_ms: a.timestamp_ms + ((b.timestamp_ms.saturating_sub(a.timestamp_ms)) as f32 * t) as u64,
    };
    let mut cur = samples.to_vec();
    for _ in 0..iterations.min(4) {
        if cur.len() <= 2 {
            break;
        }
        let mut next = Vec::with_capacity(cur.len() * 2);
        next.push(cur[0]);
        for w in cur.windows(2) {
            next.push(lerp(w[0], w[1], 0.25));
            next.push(lerp(w[0], w[1], 0.75));
        }
        next.push(*cur.last().unwrap());
        cur = next;
    }
    cur
}

/// Outline a variable-width stroke into a closed polygon ring `(x, y)` in mm (suitable for vector shape export).
pub fn stroke_to_outline_polygon(stroke: &crate::model::ink::Stroke) -> Vec<(f32, f32)> {
    let samples = &stroke.samples;
    if samples.is_empty() {
        return Vec::new();
    }
    if samples.len() == 1 {
        let s = samples[0];
        let r = (stroke.base_width_mm * 0.5).max(0.25);
        return (0..16)
            .map(|i| {
                let a = std::f32::consts::TAU * i as f32 / 16.0;
                (s.x + r * a.cos(), s.y + r * a.sin())
            })
            .collect();
    }
    let n = samples.len();
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    for i in 0..n {
        let a = samples[i.saturating_sub(1)];
        let b = samples[(i + 1).min(n - 1)];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let len = dx.hypot(dy).max(1e-5);
        let (nx, ny) = (-dy / len, dx / len);
        let r = compute_sample_radius_mm(stroke.tool, stroke.base_width_mm, samples, i).max(0.15);
        left.push((samples[i].x + nx * r, samples[i].y + ny * r));
        right.push((samples[i].x - nx * r, samples[i].y - ny * r));
    }
    left.extend(right.into_iter().rev());
    left
}


#[cfg(test)]
mod feel_tests {
    use super::*;

    fn s(x: f32, y: f32) -> StrokeSample {
        StrokeSample { x, y, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }
    }

    fn run(feel: WritingFeel, raw: &[StrokeSample]) -> Vec<StrokeSample> {
        let mut out = vec![raw[0]];
        let mut st = FeelState::default();
        for r in &raw[1..] {
            let last = *out.last().unwrap();
            out.push(feel_step(feel, &mut st, &last, r, 0.28));
        }
        out
    }

    /// Total vertical wobble of a straight horizontal line with alternating jitter.
    fn wobble(v: &[StrokeSample]) -> f32 {
        v.windows(2).map(|w| (w[1].y - w[0].y).abs()).sum()
    }

    fn shaky() -> Vec<StrokeSample> {
        (0..60).map(|i| s(i as f32, if i % 2 == 0 { 5.0 } else { -5.0 })).collect()
    }

    #[test]
    fn direct_is_untouched_and_every_other_feel_calms_a_shaky_line() {
        let raw = shaky();
        assert_eq!(run(WritingFeel::Direct, &raw).iter().map(|p| p.y).collect::<Vec<_>>(), raw.iter().map(|p| p.y).collect::<Vec<_>>());
        for f in [WritingFeel::Balanced, WritingFeel::ArithmeticMean, WritingFeel::SpringMass, WritingFeel::CubicSpline, WritingFeel::MidpointBezier] {
            let out = run(f, &raw);
            assert!(wobble(&out) < wobble(&raw) * 0.8, "{f:?} should reduce the wobble");
            assert!(out.iter().all(|p| p.x.is_finite() && p.y.is_finite() && p.pressure.is_finite()), "{f:?} stays finite");
        }
    }

    #[test]
    fn every_feel_follows_the_pen_to_where_it_stops() {
        let mut raw: Vec<StrokeSample> = (0..30).map(|i| s(i as f32, 0.0)).collect();
        raw.extend((0..80).map(|_| s(29.0, 0.0)));
        for f in WritingFeel::ALL {
            let out = run(f, &raw);
            let end = out.last().unwrap();
            assert!((end.x - 29.0).abs() < 0.5 && end.y.abs() < 0.5, "{f:?} ended at ({}, {})", end.x, end.y);
        }
    }

    #[test]
    fn the_mean_uses_at_most_ten_samples() {
        let mut st = FeelState::default();
        let mut prev = s(0.0, 0.0);
        for i in 0..40 {
            prev = feel_step(WritingFeel::ArithmeticMean, &mut st, &prev, &s(i as f32, 0.0), 0.0);
        }
        assert!((prev.x - 34.5).abs() < 1e-3, "mean of 30..=39 is 34.5, got {}", prev.x);
    }

    #[test]
    fn rdp_chaikin_and_outline_polygon_work() {
        let raw: Vec<StrokeSample> = (0..25).map(|i| s(i as f32, if i == 12 { 4.0 } else { 0.0 })).collect();
        let simp = rdp_simplify(&raw, 0.5);
        assert!(simp.len() < raw.len() && simp.len() >= 4, "simp={}", simp.len());
        let smooth = chaikin_smooth(&raw[..5], 2);
        assert!(smooth.len() > 5);
        let stroke = crate::model::ink::Stroke::new(PenTool::FountainPen, crate::model::ink::RgbaColor::rgb(0, 0, 0), 1.0, raw);
        let poly = stroke_to_outline_polygon(&stroke);
        assert_eq!(poly.len(), stroke.samples.len() * 2);
    }
}
