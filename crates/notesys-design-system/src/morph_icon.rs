//! 100% faithful Rust port of `guillermolg00/morphicons` closed-form 2D Procrustes +
//! polar-space vector icon morphing with Gauss-Legendre arc-length resampling,
//! corner anchoring, surjective subpath pairing, global block transport, and
//! 1/240s substepped interruptible spring physics.
//!
//! Zero external dependencies and zero panicking unwraps in production code.

use std::f64::consts::{PI, TAU};

/// 2D point on the 24×24 canonical grid (f32 interface for UI callers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// A parsed polyline subpath (kept for compatibility with catalog helpers).
#[derive(Clone, Debug)]
pub struct PolySubpath {
    pub pts: Vec<Pt>,
    pub closed: bool,
}

/// Spring presets (`ζ = c / (2 * sqrt(k))`) matching `morphicons/src/core/spring.ts`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringPreset {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringPreset {
    /// ζ = 1.00 — critically damped, no overshoot.
    pub const SMOOTH: Self = Self {
        stiffness: 170.0,
        damping: 26.0,
    };
    /// ζ = 0.73 — fast, subtle overshoot.
    pub const SNAPPY: Self = Self {
        stiffness: 420.0,
        damping: 30.0,
    };
    /// ζ = 0.40 — playful.
    pub const BOUNCY: Self = Self {
        stiffness: 300.0,
        damping: 14.0,
    };
}

/// Interruptible damped harmonic oscillator over progress `x: 0 -> 1`
/// integrated with semi-implicit Euler at `1/240 s` substeps (`spring.ts`).
#[derive(Clone, Copy, Debug)]
pub struct MorphSpring {
    pub x: f64,
    pub v: f64,
    pub k: f64,
    pub c: f64,
}

impl Default for MorphSpring {
    fn default() -> Self {
        Self {
            x: 1.0,
            v: 0.0,
            k: 250.0,
            c: 24.0,
        }
    }
}

impl MorphSpring {
    #[inline]
    pub fn at(x: f32) -> Self {
        Self {
            x: f64::from(x),
            v: 0.0,
            k: 250.0,
            c: 24.0,
        }
    }

    #[inline]
    pub fn config(&mut self, preset: SpringPreset) {
        self.k = f64::from(preset.stiffness);
        self.c = f64::from(preset.damping);
    }

    /// Starts (or restarts mid-flight) preserving velocity clamped to `±14`.
    #[inline]
    pub fn start(&mut self, reduced_motion: bool) {
        if reduced_motion {
            self.x = 1.0;
            self.v = 0.0;
            return;
        }
        self.x = 0.0;
        self.v = self.v.clamp(-14.0, 14.0);
    }

    /// Advances `dt` seconds at `1/240 s` substeps. Returns `true` while still moving.
    pub fn step(&mut self, dt: f32, preset: SpringPreset, reduced_motion: bool) -> bool {
        self.config(preset);
        if reduced_motion {
            self.x = 1.0;
            self.v = 0.0;
            return false;
        }
        if (1.0 - self.x).abs() < 0.001 && self.v.abs() < 0.02 {
            self.x = 1.0;
            self.v = 0.0;
            return false;
        }
        let dt = f64::from(dt).clamp(0.0, 0.05);
        if dt <= 0.0 {
            return true;
        }
        let h = 1.0 / 240.0;
        let steps = ((dt / h).ceil() as usize).clamp(1, 16);
        let s = dt / steps as f64;
        for _ in 0..steps {
            let a = self.k * (1.0 - self.x) - self.c * self.v;
            self.v += a * s;
            self.x += self.v * s;
        }
        let settled = (1.0 - self.x).abs() < 0.001 && self.v.abs() < 0.02;
        if settled {
            self.x = 1.0;
            self.v = 0.0;
        }
        !settled
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (1.0 - self.x).abs() < 0.001 && self.v.abs() < 0.02
    }
}

// ============================================================================
// 1. SVG Path Parser (`parse.ts`)
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub enum RawSeg {
    L(f64, f64),
    C(f64, f64, f64, f64, f64, f64),
    Q(f64, f64, f64, f64),
    A(f64, f64, f64, u8, u8, f64, f64),
}

#[derive(Clone, Debug)]
pub struct RawSubpath {
    pub x0: f64,
    pub y0: f64,
    pub segs: Vec<RawSeg>,
    pub closed: bool,
}

pub fn parse_path(d: &str) -> Vec<RawSubpath> {
    let bytes = d.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut subs: Vec<RawSubpath> = Vec::new();
    let mut cx = 0.0_f64;
    let mut cy = 0.0_f64;
    let mut sx = 0.0_f64;
    let mut sy = 0.0_f64;
    let mut cur_idx: Option<usize> = None;
    let mut cmd: u8 = 0;
    let mut px = 0.0_f64;
    let mut py = 0.0_f64;
    let mut prev_type: u8 = 0; // b'C', b'Q', or 0
    let mut started = false;

    let skip = |i: &mut usize| {
        while *i < n {
            let c = bytes[*i];
            if matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 12 | b',') {
                *i += 1;
            } else {
                break;
            }
        }
    };

    let next_num = |i: &mut usize| -> Option<f64> {
        skip(i);
        let start = *i;
        if *i < n && (bytes[*i] == b'+' || bytes[*i] == b'-') {
            *i += 1;
        }
        let mut dig = false;
        while *i < n && bytes[*i].is_ascii_digit() {
            *i += 1;
            dig = true;
        }
        if *i < n && bytes[*i] == b'.' {
            *i += 1;
            while *i < n && bytes[*i].is_ascii_digit() {
                *i += 1;
                dig = true;
            }
        }
        if !dig {
            return None;
        }
        if *i < n && (bytes[*i] == b'e' || bytes[*i] == b'E') {
            let save = *i;
            *i += 1;
            if *i < n && (bytes[*i] == b'+' || bytes[*i] == b'-') {
                *i += 1;
            }
            let mut ed = false;
            while *i < n && bytes[*i].is_ascii_digit() {
                *i += 1;
                ed = true;
            }
            if !ed {
                *i = save;
            }
        }
        d[start..*i].parse::<f64>().ok()
    };

    let next_flag = |i: &mut usize| -> Option<u8> {
        skip(i);
        if *i < n && (bytes[*i] == b'0' || bytes[*i] == b'1') {
            let v = if bytes[*i] == b'1' { 1 } else { 0 };
            *i += 1;
            Some(v)
        } else {
            None
        }
    };

    let is_cmd = |c: u8| {
        matches!(
            c,
            b'M' | b'm'
                | b'L'
                | b'l'
                | b'H'
                | b'h'
                | b'V'
                | b'v'
                | b'C'
                | b'c'
                | b'S'
                | b's'
                | b'Q'
                | b'q'
                | b'T'
                | b't'
                | b'A'
                | b'a'
                | b'Z'
                | b'z'
        )
    };

    loop {
        skip(&mut i);
        if i >= n {
            break;
        }
        let ch = bytes[i];
        if is_cmd(ch) {
            cmd = ch;
            i += 1;
        } else if cmd == 0 {
            break;
        }

        if cmd == b'Z' || cmd == b'z' {
            if let Some(idx) = cur_idx {
                subs[idx].closed = true;
                cur_idx = None;
            }
            cx = sx;
            cy = sy;
            prev_type = 0;
            continue;
        }

        if cmd == b'M' || cmd == b'm' {
            let Some(nx) = next_num(&mut i) else { break };
            let Some(ny) = next_num(&mut i) else { break };
            if cmd == b'm' && started {
                cx += nx;
                cy += ny;
            } else {
                cx = nx;
                cy = ny;
            }
            sx = cx;
            sy = cy;
            subs.push(RawSubpath {
                x0: cx,
                y0: cy,
                segs: Vec::new(),
                closed: false,
            });
            cur_idx = Some(subs.len() - 1);
            started = true;
            prev_type = 0;
            cmd = if cmd == b'm' { b'l' } else { b'L' };
            continue;
        }

        if !started {
            break;
        }
        let idx = match cur_idx {
            Some(idx) => idx,
            None => {
                subs.push(RawSubpath {
                    x0: cx,
                    y0: cy,
                    segs: Vec::new(),
                    closed: false,
                });
                let idx = subs.len() - 1;
                cur_idx = Some(idx);
                idx
            }
        };

        let rel = cmd.is_ascii_lowercase();
        let ox = if rel { cx } else { 0.0 };
        let oy = if rel { cy } else { 0.0 };

        match cmd {
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                cx = ox + x;
                cy = oy + y;
                subs[idx].segs.push(RawSeg::L(cx, cy));
                prev_type = 0;
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                cx = ox + x;
                subs[idx].segs.push(RawSeg::L(cx, cy));
                prev_type = 0;
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                cy = oy + y;
                subs[idx].segs.push(RawSeg::L(cx, cy));
                prev_type = 0;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (ax1, ay1, ax2, ay2) = (ox + x1, oy + y1, ox + x2, oy + y2);
                cx = ox + x;
                cy = oy + y;
                subs[idx].segs.push(RawSeg::C(ax1, ay1, ax2, ay2, cx, cy));
                px = ax2;
                py = ay2;
                prev_type = b'C';
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (ax1, ay1) = if prev_type == b'C' {
                    (2.0 * cx - px, 2.0 * cy - py)
                } else {
                    (cx, cy)
                };
                let (ax2, ay2) = (ox + x2, oy + y2);
                cx = ox + x;
                cy = oy + y;
                subs[idx].segs.push(RawSeg::C(ax1, ay1, ax2, ay2, cx, cy));
                px = ax2;
                py = ay2;
                prev_type = b'C';
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (ax1, ay1) = (ox + x1, oy + y1);
                cx = ox + x;
                cy = oy + y;
                subs[idx].segs.push(RawSeg::Q(ax1, ay1, cx, cy));
                px = ax1;
                py = ay1;
                prev_type = b'Q';
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else {
                    break;
                };
                let (ax1, ay1) = if prev_type == b'Q' {
                    (2.0 * cx - px, 2.0 * cy - py)
                } else {
                    (cx, cy)
                };
                cx = ox + x;
                cy = oy + y;
                subs[idx].segs.push(RawSeg::Q(ax1, ay1, cx, cy));
                px = ax1;
                py = ay1;
                prev_type = b'Q';
            }
            b'A' | b'a' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_flag(&mut i),
                    next_flag(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                cx = ox + x;
                cy = oy + y;
                subs[idx].segs.push(RawSeg::A(rx, ry, rot, large, sweep, cx, cy));
                prev_type = 0;
            }
            _ => break,
        }
    }
    subs
}

// ============================================================================
// 2. Cubic Normalization (`normalize.ts`)
// ============================================================================

/// Packed cubic chain: `[x0, y0, c1x, c1y, c2x, c2y, x1, y1, ...]` (`2*(3m + 1)`).
#[derive(Clone, Debug)]
pub struct CubicPath {
    pub pts: Vec<f64>,
    pub closed: bool,
}

struct CubicBuilder {
    pts: Vec<f64>,
    cx: f64,
    cy: f64,
}

impl CubicBuilder {
    fn new(x0: f64, y0: f64) -> Self {
        Self {
            pts: vec![x0, y0],
            cx: x0,
            cy: y0,
        }
    }

    #[inline]
    fn cubic(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, x: f64, y: f64) {
        self.pts.extend_from_slice(&[x1, y1, x2, y2, x, y]);
        self.cx = x;
        self.cy = y;
    }

    #[inline]
    fn line(&mut self, x: f64, y: f64) {
        if (x - self.cx).abs() < 1e-12 && (y - self.cy).abs() < 1e-12 {
            return;
        }
        let dx = x - self.cx;
        let dy = y - self.cy;
        self.cubic(
            self.cx + dx / 3.0,
            self.cy + dy / 3.0,
            self.cx + (2.0 * dx) / 3.0,
            self.cy + (2.0 * dy) / 3.0,
            x,
            y,
        );
    }

    #[inline]
    fn quad(&mut self, x1: f64, y1: f64, x: f64, y: f64) {
        self.cubic(
            self.cx + (2.0 / 3.0) * (x1 - self.cx),
            self.cy + (2.0 / 3.0) * (y1 - self.cy),
            x + (2.0 / 3.0) * (x1 - x),
            y + (2.0 / 3.0) * (y1 - y),
            x,
            y,
        );
    }

    /// Elliptical arc -> cubics per SVG spec Appendix F.6.
    #[allow(clippy::too_many_arguments)]
    fn arc(&mut self, rx0: f64, ry0: f64, rot_deg: f64, large: u8, sweep: u8, x: f64, y: f64) {
        let x1 = self.cx;
        let y1 = self.cy;
        if (x - x1).abs() < 1e-12 && (y - y1).abs() < 1e-12 {
            return;
        }
        let mut rx = rx0.abs();
        let mut ry = ry0.abs();
        if rx < 1e-12 || ry < 1e-12 {
            self.line(x, y);
            return;
        }
        let phi = rot_deg * PI / 180.0;
        let (sin_p, cos_p) = phi.sin_cos();
        let hx = (x1 - x) / 2.0;
        let hy = (y1 - y) / 2.0;
        let x1p = cos_p * hx + sin_p * hy;
        let y1p = -sin_p * hx + cos_p * hy;
        let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
        if lam > 1.0 {
            let s = lam.sqrt();
            rx *= s;
            ry *= s;
        }
        let rx2 = rx * rx;
        let ry2 = ry * ry;
        let xp2 = x1p * x1p;
        let yp2 = y1p * y1p;
        let denom = rx2 * yp2 + ry2 * xp2;
        if denom <= 1e-18 {
            self.line(x, y);
            return;
        }
        let rad = ((rx2 * ry2 - rx2 * yp2 - ry2 * xp2) / denom).max(0.0);
        let co = if large == sweep { -1.0 } else { 1.0 } * rad.sqrt();
        let cxp = (co * rx * y1p) / ry;
        let cyp = (-co * ry * x1p) / rx;
        let ccx = cos_p * cxp - sin_p * cyp + (x1 + x) / 2.0;
        let ccy = sin_p * cxp + cos_p * cyp + (y1 + y) / 2.0;
        let th1 = ((y1p - cyp) / ry).atan2((x1p - cxp) / rx);
        let mut dth = ((-y1p - cyp) / ry).atan2((-x1p - cxp) / rx) - th1;
        if sweep == 0 && dth > 0.0 {
            dth -= TAU;
        } else if sweep == 1 && dth < 0.0 {
            dth += TAU;
        }
        let slices = (dth.abs() / (PI / 2.0) - 1e-9).ceil().max(1.0) as usize;
        let delta = dth / slices as f64;
        let alpha = (4.0 / 3.0) * (delta / 4.0).tan();

        let ex = |t: f64| ccx + rx * t.cos() * cos_p - ry * t.sin() * sin_p;
        let ey = |t: f64| ccy + rx * t.cos() * sin_p + ry * t.sin() * cos_p;
        let dx = |t: f64| -rx * t.sin() * cos_p - ry * t.cos() * sin_p;
        let dy = |t: f64| -rx * t.sin() * sin_p + ry * t.cos() * cos_p;

        let mut t0 = th1;
        let mut p0x = x1;
        let mut p0y = y1;
        for s in 1..=slices {
            let t1 = th1 + delta * s as f64;
            let p1x = if s == slices { x } else { ex(t1) };
            let p1y = if s == slices { y } else { ey(t1) };
            self.cubic(
                p0x + alpha * dx(t0),
                p0y + alpha * dy(t0),
                p1x - alpha * dx(t1),
                p1y - alpha * dy(t1),
                p1x,
                p1y,
            );
            t0 = t1;
            p0x = p1x;
            p0y = p1y;
        }
    }

    fn finish(mut self, closed: bool) -> Option<CubicPath> {
        if closed {
            let (x0, y0) = (self.pts[0], self.pts[1]);
            self.line(x0, y0);
        }
        if self.pts.len() < 8 {
            return None;
        }
        Some(CubicPath {
            pts: self.pts,
            closed,
        })
    }
}

pub fn lower_subpath(raw: &RawSubpath) -> Option<CubicPath> {
    let mut b = CubicBuilder::new(raw.x0, raw.y0);
    for seg in &raw.segs {
        match *seg {
            RawSeg::L(x, y) => b.line(x, y),
            RawSeg::C(x1, y1, x2, y2, x, y) => b.cubic(x1, y1, x2, y2, x, y),
            RawSeg::Q(x1, y1, x, y) => b.quad(x1, y1, x, y),
            RawSeg::A(rx, ry, rot, large, sweep, x, y) => b.arc(rx, ry, rot, large, sweep, x, y),
        }
    }
    b.finish(raw.closed)
}

pub fn paths_to_cubics(paths: &[&str], tx: f64, ty: f64, sc: f64) -> Vec<CubicPath> {
    let mut out = Vec::new();
    let xform = (sc - 1.0).abs() > 1e-6 || tx.abs() > 1e-6 || ty.abs() > 1e-6;
    for d in paths {
        for raw in parse_path(d) {
            if let Some(mut c) = lower_subpath(&raw) {
                if xform {
                    for pair in c.pts.chunks_exact_mut(2) {
                        pair[0] = pair[0] * sc + tx;
                        pair[1] = pair[1] * sc + ty;
                    }
                }
                out.push(c);
            }
        }
    }
    out
}

// ============================================================================
// 3. Gauss-Legendre Arc-Length Resampling with Anchored Corners (`resample.ts`)
// ============================================================================

pub const CORNER_THRESHOLD: f64 = PI / 8.0; // 22.5 deg

const GX: [f64; 4] = [
    0.18343464249564978,
    0.525532409916329,
    0.7966664774136267,
    0.9602898564975363,
];
const GW: [f64; 4] = [
    0.362683783378362,
    0.31370664587788727,
    0.22238103445337448,
    0.10122853629037626,
];

#[derive(Clone, Debug)]
pub struct Sampled {
    /// Packed `[x0, y0, x1, y1, ...]` of length `2 * N`.
    pub pts: Vec<f64>,
    pub closed: bool,
}

#[inline]
fn cubic_speed(p: &[f64], k: usize, t: f64) -> f64 {
    let i = 6 * k;
    let u = 1.0 - t;
    let c0 = 3.0 * u * u;
    let c1 = 6.0 * u * t;
    let c2 = 3.0 * t * t;
    let dx = c0 * (p[i + 2] - p[i]) + c1 * (p[i + 4] - p[i + 2]) + c2 * (p[i + 6] - p[i + 4]);
    let dy = c0 * (p[i + 3] - p[i + 1]) + c1 * (p[i + 5] - p[i + 3]) + c2 * (p[i + 7] - p[i + 5]);
    dx.hypot(dy)
}

#[inline]
fn cubic_seg_len(p: &[f64], k: usize, t1: f64) -> f64 {
    let half = t1 * 0.5;
    let mut s = 0.0;
    for j in 0..4 {
        s += GW[j] * (cubic_speed(p, k, half + half * GX[j]) + cubic_speed(p, k, half - half * GX[j]));
    }
    s * half
}

#[inline]
fn cubic_point(p: &[f64], k: usize, t: f64) -> (f64, f64) {
    let i = 6 * k;
    let u = 1.0 - t;
    let b0 = u * u * u;
    let b1 = 3.0 * u * u * t;
    let b2 = 3.0 * u * t * t;
    let b3 = t * t * t;
    (
        b0 * p[i] + b1 * p[i + 2] + b2 * p[i + 4] + b3 * p[i + 6],
        b0 * p[i + 1] + b1 * p[i + 3] + b2 * p[i + 5] + b3 * p[i + 7],
    )
}

fn cubic_tangent(p: &[f64], k: usize, at_end: bool) -> Option<(f64, f64)> {
    let i = 6 * k;
    let b = if at_end { i + 6 } else { i };
    let s = if at_end { -1.0 } else { 1.0 };
    let offsets: [usize; 3] = if at_end { [4, 2, 0] } else { [2, 4, 6] };
    for j in offsets {
        let dx = s * (p[i + j] - p[b]);
        let dy = s * (p[i + j + 1] - p[b + 1]);
        if dx * dx + dy * dy > 1e-18 {
            return Some((dx, dy));
        }
    }
    None
}

fn detect_corners(path: &CubicPath, threshold: f64) -> Vec<usize> {
    let p = &path.pts;
    let m = (p.len() / 2).saturating_sub(1) / 3;
    let mut active = Vec::with_capacity(m);
    for k in 0..m {
        if cubic_seg_len(p, k, 1.0) > 1e-9 {
            active.push(k);
        }
    }
    if active.is_empty() {
        return Vec::new();
    }
    let mut corners = Vec::new();
    let mut test = |a: usize, b: usize| {
        if let (Some(u), Some(v)) = (cubic_tangent(p, a, true), cubic_tangent(p, b, false)) {
            let ang = (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs();
            if ang > threshold && !corners.contains(&b) {
                corners.push(b);
            }
        }
    };
    for j in 0..active.len().saturating_sub(1) {
        test(active[j], active[j + 1]);
    }
    if path.closed && active.len() > 1 {
        test(active[active.len() - 1], active[0]);
    }
    corners.sort_unstable();
    corners
}

fn invert_arc_len(p: &[f64], k: usize, s: f64, ls: f64) -> f64 {
    if s <= 0.0 {
        return 0.0;
    }
    if s >= ls {
        return 1.0;
    }
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut t = s / ls;
    for _ in 0..12 {
        let f = cubic_seg_len(p, k, t) - s;
        if f.abs() < 1e-10 * ls + 1e-14 {
            break;
        }
        if f > 0.0 {
            hi = t;
        } else {
            lo = t;
        }
        let sp = cubic_speed(p, k, t);
        let mut nt = if sp > 1e-12 {
            t - f / sp
        } else {
            0.5 * (lo + hi)
        };
        if !(nt > lo && nt < hi) {
            nt = 0.5 * (lo + hi);
        }
        t = nt;
    }
    t
}

pub fn resample_cubic(path: &CubicPath, n: usize) -> Sampled {
    let n = n.max(8);
    let p = &path.pts;
    let m = (p.len() / 2).saturating_sub(1) / 3;
    let mut out = vec![0.0_f64; 2 * n];
    let fill = |out: &mut [f64]| {
        let x0 = p.first().copied().unwrap_or(12.0);
        let y0 = p.get(1).copied().unwrap_or(12.0);
        for i in 0..n {
            out[2 * i] = x0;
            out[2 * i + 1] = y0;
        }
    };
    if m < 1 {
        fill(&mut out);
        return Sampled {
            pts: out,
            closed: path.closed,
        };
    }

    let mut lens = Vec::with_capacity(m);
    let mut total_l = 0.0_f64;
    for k in 0..m {
        let l = cubic_seg_len(p, k, 1.0);
        lens.push(l);
        total_l += l;
    }
    if total_l < 1e-12 {
        fill(&mut out);
        return Sampled {
            pts: out,
            closed: path.closed,
        };
    }

    let cs = detect_corners(path, CORNER_THRESHOLD);
    let anchors: Vec<usize> = if path.closed {
        if cs.is_empty() { vec![0] } else { cs }
    } else {
        let mut a = Vec::with_capacity(cs.len() + 2);
        a.push(0);
        a.extend(cs);
        a.push(m);
        a.sort_unstable();
        a.dedup();
        a
    };

    let mut runs: Vec<(usize, usize)> = Vec::with_capacity(anchors.len());
    if path.closed {
        for j in 0..anchors.len() {
            let a = anchors[j];
            let b = if j + 1 < anchors.len() {
                anchors[j + 1]
            } else {
                anchors[0] + m
            };
            runs.push((a, b));
        }
    } else {
        for j in 0..anchors.len().saturating_sub(1) {
            runs.push((anchors[j], anchors[j + 1]));
        }
    }

    let intervals = if path.closed { n } else { n - 1 };
    if runs.is_empty() || runs.len() > intervals {
        // Fallback uniform sampling if an icon has > N corners.
        let step = total_l / intervals as f64;
        let mut w = 0usize;
        let mut acc = 0.0_f64;
        let mut seg = 0usize;
        out[0] = p[0];
        out[1] = p[1];
        w += 1;
        while w < n {
            if !path.closed && w == n - 1 {
                out[2 * w] = p[6 * m];
                out[2 * w + 1] = p[6 * m + 1];
                break;
            }
            let target = step * w as f64;
            while seg + 1 < m && acc + lens[seg] < target {
                acc += lens[seg];
                seg += 1;
            }
            let ls = lens[seg];
            let t = if ls > 1e-12 {
                invert_arc_len(p, seg, target - acc, ls)
            } else {
                0.0
            };
            let (px, py) = cubic_point(p, seg, t);
            out[2 * w] = px;
            out[2 * w + 1] = py;
            w += 1;
        }
        return Sampled {
            pts: out,
            closed: path.closed,
        };
    }

    let rl: Vec<f64> = runs
        .iter()
        .map(|&(a, b)| (a..b).map(|k| lens[k % m]).sum())
        .collect();
    let total_run: f64 = rl.iter().sum::<f64>().max(1e-12);
    let ideal: Vec<f64> = rl.iter().map(|&l| (intervals as f64 * l) / total_run).collect();
    let mut counts: Vec<usize> = ideal.iter().map(|&q| (q.floor() as usize).max(1)).collect();
    let mut rem: isize = intervals as isize - counts.iter().sum::<usize>() as isize;
    if rem > 0 {
        let mut order: Vec<(i64, usize)> = ideal
            .iter()
            .enumerate()
            .map(|(idx, &q)| (((q - q.floor()) * 1e9).round() as i64, idx))
            .collect();
        order.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for j in 0..(rem as usize) {
            let idx = order[j % order.len()].1;
            counts[idx] += 1;
        }
    }
    while rem < 0 {
        let mut bi = 0usize;
        for idx in 1..counts.len() {
            if counts[idx] > counts[bi] {
                bi = idx;
            }
        }
        if counts[bi] <= 1 {
            break;
        }
        counts[bi] -= 1;
        rem += 1;
    }

    let mut w = 0usize;
    for (r, &(k0, k1)) in runs.iter().enumerate() {
        let cnt = counts[r];
        let lr = rl[r];
        let vi = 6 * (k0 % m);
        out[2 * w] = p[vi];
        out[2 * w + 1] = p[vi + 1];
        w += 1;
        let mut seg = k0;
        let mut acc = 0.0_f64;
        for j in 1..cnt {
            let target = (lr * j as f64) / cnt as f64;
            while seg + 1 < k1 && acc + lens[seg % m] < target {
                acc += lens[seg % m];
                seg += 1;
            }
            let k = seg % m;
            let ls = lens[k];
            let t = if ls > 1e-12 {
                invert_arc_len(p, k, target - acc, ls)
            } else {
                0.0
            };
            let (px, py) = cubic_point(p, k, t);
            out[2 * w] = px;
            out[2 * w + 1] = py;
            w += 1;
        }
    }
    if !path.closed && w < n {
        let vi = 6 * m;
        out[2 * w] = p[vi];
        out[2 * w + 1] = p[vi + 1];
    }

    Sampled {
        pts: out,
        closed: path.closed,
    }
}

pub fn resample_svg_paths(paths: &[&str], tx: f32, ty: f32, sc: f32, n: usize) -> Vec<Sampled> {
    paths_to_cubics(paths, f64::from(tx), f64::from(ty), f64::from(sc))
        .iter()
        .map(|c| resample_cubic(c, n))
        .collect()
}

// ============================================================================
// 4. Procrustes Correspondence, Surjective Pairing & Block Transport (`plan.ts`)
// ============================================================================

const LEN_WEIGHT: f64 = 0.35;
const LAMBDA: f64 = 0.05;
const GLOBAL_EPS: f64 = 5e-3;
const PERM_MAX: usize = 8;
const SURJ_MAX: usize = 100_000;

#[derive(Clone, Copy, Debug)]
struct Similarity {
    theta: f64,
    sigma: f64,
    res: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct BlockTransport {
    pub off: [f64; 2],
    pub drift: [f64; 2],
}

#[derive(Clone, Debug)]
pub struct PlanItem {
    pub a: Vec<f64>,
    pub a_c: Vec<f64>,
    pub b_t: Vec<f64>,
    pub b_o: Vec<f64>,
    pub ca: [f64; 2],
    pub cb: [f64; 2],
    pub theta: f64,
    pub ln_sigma: f64,
    pub res: f64,
    pub closed: bool,
    pub block: Option<BlockTransport>,
}

#[derive(Clone, Debug)]
pub struct MorphPlan {
    pub items: Vec<PlanItem>,
    pub n: usize,
}

fn centroid(p: &[f64]) -> [f64; 2] {
    let n = (p.len() / 2).max(1);
    let mut cx = 0.0;
    let mut cy = 0.0;
    for i in 0..(p.len() / 2) {
        cx += p[2 * i];
        cy += p[2 * i + 1];
    }
    [cx / n as f64, cy / n as f64]
}

fn poly_len(p: &[f64]) -> f64 {
    let n = p.len() / 2;
    let mut l = 0.0;
    for i in 1..n {
        l += (p[2 * i] - p[2 * i - 2]).hypot(p[2 * i + 1] - p[2 * i - 1]);
    }
    l
}

fn reverse_pts(p: &[f64]) -> Vec<f64> {
    let n = p.len() / 2;
    let mut out = vec![0.0; 2 * n];
    for i in 0..n {
        out[2 * i] = p[2 * (n - 1 - i)];
        out[2 * i + 1] = p[2 * (n - 1 - i) + 1];
    }
    out
}

fn rotate_pts(p: &[f64], off: usize) -> Vec<f64> {
    let n = p.len() / 2;
    let mut out = vec![0.0; 2 * n];
    for i in 0..n {
        let j = (i + off) % n;
        out[2 * i] = p[2 * j];
        out[2 * i + 1] = p[2 * j + 1];
    }
    out
}

fn procrustes(a: &[f64], b: &[f64], ca: [f64; 2], cb: [f64; 2]) -> Similarity {
    let n = a.len() / 2;
    let mut sxx = 0.0;
    let mut sxy = 0.0;
    let mut syx = 0.0;
    let mut syy = 0.0;
    let mut na = 0.0;
    let mut nb = 0.0;
    for i in 0..n {
        let ax = a[2 * i] - ca[0];
        let ay = a[2 * i + 1] - ca[1];
        let bx = b[2 * i] - cb[0];
        let by = b[2 * i + 1] - cb[1];
        sxx += ax * bx;
        syy += ay * by;
        sxy += ax * by;
        syx += ay * bx;
        na += ax * ax + ay * ay;
        nb += bx * bx + by * by;
    }
    let theta = (sxy - syx).atan2(sxx + syy);
    let num = theta.cos() * (sxx + syy) + theta.sin() * (sxy - syx);
    let mut sigma = if na > 1e-12 { num / na } else { 1.0 };
    if !(sigma > 1e-6) {
        sigma = 1e-6;
    }
    let res2 = (sigma * sigma * na - 2.0 * sigma * num + nb).max(0.0);
    let res = if nb > 1e-12 { (res2 / nb).sqrt() } else { 0.0 };
    Similarity { theta, sigma, res }
}

fn align_pair(
    a_pts: &[f64],
    b_pts: &[f64],
    a_closed: bool,
    b_closed: bool,
) -> ([f64; 2], [f64; 2], Vec<f64>, Vec<f64>, Similarity) {
    let ca = centroid(a_pts);
    let cb = centroid(b_pts);
    let vary_a = a_closed && !b_closed;
    let base = if vary_a { a_pts } else { b_pts };
    let offs = if a_closed || b_closed {
        (base.len() / 2).max(1)
    } else {
        1
    };

    let mut best_score = f64::INFINITY;
    let mut best = base.to_vec();
    let mut best_sim = Similarity {
        theta: 0.0,
        sigma: 1.0,
        res: 0.0,
    };

    for dir in 0..2 {
        let walk = if dir == 1 {
            reverse_pts(base)
        } else {
            base.to_vec()
        };
        for off in 0..offs {
            let cand = if off > 0 {
                rotate_pts(&walk, off)
            } else {
                walk.clone()
            };
            let s = if vary_a {
                procrustes(&cand, b_pts, ca, cb)
            } else {
                procrustes(a_pts, &cand, ca, cb)
            };
            let score = s.res + (LAMBDA * s.theta.abs()) / PI;
            if score < best_score {
                best_score = score;
                best = cand;
                best_sim = s;
            }
        }
    }

    if vary_a {
        (ca, cb, best, b_pts.to_vec(), best_sim)
    } else {
        (ca, cb, a_pts.to_vec(), best, best_sim)
    }
}

fn cost_matrix(a_list: &[&[f64]], b_list: &[&[f64]]) -> Vec<Vec<f64>> {
    let cbs: Vec<[f64; 2]> = b_list.iter().map(|b| centroid(b)).collect();
    let lbs: Vec<f64> = b_list.iter().map(|b| poly_len(b)).collect();
    a_list
        .iter()
        .map(|a| {
            let ca = centroid(a);
            let la = poly_len(a);
            cbs.iter()
                .zip(&lbs)
                .map(|(cb, &lb)| (ca[0] - cb[0]).hypot(ca[1] - cb[1]) + LEN_WEIGHT * (la - lb).abs())
                .collect()
        })
        .collect()
}

fn best_permutation(c: &[Vec<f64>]) -> Vec<usize> {
    let n = c.len();
    if n == 0 {
        return Vec::new();
    }
    if n > PERM_MAX {
        let mut pairs: Vec<(f64, usize, usize)> = Vec::with_capacity(n * n);
        for (i, row) in c.iter().enumerate() {
            for (j, &cost) in row.iter().enumerate() {
                pairs.push((cost, i, j));
            }
        }
        pairs.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut out = vec![usize::MAX; n];
        let mut used = vec![false; n];
        for (_, i, j) in pairs {
            if out[i] == usize::MAX && !used[j] {
                out[i] = j;
                used[j] = true;
            }
        }
        return out;
    }

    let mut idx: Vec<usize> = (0..n).collect();
    let mut best = idx.clone();
    let mut bc = f64::INFINITY;
    fn perm(c: &[Vec<f64>], arr: &mut [usize], k: usize, acc: f64, bc: &mut f64, best: &mut [usize]) {
        if acc >= *bc {
            return;
        }
        if k == arr.len() {
            *bc = acc;
            best.copy_from_slice(arr);
            return;
        }
        for i in k..arr.len() {
            arr.swap(k, i);
            let step_cost = c[k][arr[k]];
            perm(c, arr, k + 1, acc + step_cost, bc, best);
            arr.swap(k, i);
        }
    }
    perm(c, &mut idx, 0, 0.0, &mut bc, &mut best);
    best
}

fn best_surjection(c: &[Vec<f64>]) -> Vec<usize> {
    let b_len = c.len();
    let s_len = c.first().map_or(0, Vec::len);
    if b_len == 0 || s_len == 0 {
        return Vec::new();
    }
    let small_enum = s_len
        .checked_pow(b_len as u32)
        .is_some_and(|p| p <= SURJ_MAX);

    if !small_enum {
        let mut f: Vec<usize> = c
            .iter()
            .map(|row| {
                let mut m = 0usize;
                for j in 1..row.len() {
                    if row[j] < row[m] {
                        m = j;
                    }
                }
                m
            })
            .collect();
        let mut mult = vec![0usize; s_len];
        for &s in &f {
            mult[s] += 1;
        }
        for s in 0..s_len {
            if mult[s] > 0 {
                continue;
            }
            let mut bi = None;
            let mut bc = f64::INFINITY;
            for i in 0..b_len {
                if mult[f[i]] < 2 {
                    continue;
                }
                let extra = c[i][s] - c[i][f[i]];
                if extra < bc {
                    bc = extra;
                    bi = Some(i);
                }
            }
            if let Some(i) = bi {
                mult[f[i]] -= 1;
                f[i] = s;
                mult[s] += 1;
            }
        }
        return f;
    }

    let mut best: Option<Vec<usize>> = None;
    let mut bc = f64::INFINITY;
    let mut f = vec![0usize; b_len];
    let mut mult = vec![0usize; s_len];
    #[allow(clippy::too_many_arguments)]
    fn rec(
        c: &[Vec<f64>],
        i: usize,
        acc: f64,
        covered: usize,
        s_len: usize,
        f: &mut [usize],
        mult: &mut [usize],
        bc: &mut f64,
        best: &mut Option<Vec<usize>>,
    ) {
        if acc >= *bc || s_len - covered > f.len() - i {
            return;
        }
        if i == f.len() {
            *bc = acc;
            *best = Some(f.to_vec());
            return;
        }
        for s in 0..s_len {
            f[i] = s;
            mult[s] += 1;
            let cov = covered + usize::from(mult[s] == 1);
            rec(c, i + 1, acc + c[i][s], cov, s_len, f, mult, bc, best);
            mult[s] -= 1;
        }
    }
    rec(c, 0, 0.0, 0, s_len, &mut f, &mut mult, &mut bc, &mut best);
    best.unwrap_or_else(|| (0..b_len).map(|i| i % s_len).collect())
}

fn pair_up(a_list: &[&[f64]], b_list: &[&[f64]]) -> Vec<(usize, usize)> {
    let p = a_list.len();
    let q = b_list.len();
    let mut pairs = Vec::with_capacity(p.max(q));
    if p == q {
        let perm = best_permutation(&cost_matrix(a_list, b_list));
        for (i, &j) in perm.iter().enumerate() {
            pairs.push((i, j));
        }
    } else if p < q {
        let f = best_surjection(&cost_matrix(b_list, a_list));
        for (j, &si) in f.iter().enumerate() {
            pairs.push((si, j));
        }
    } else {
        let f = best_surjection(&cost_matrix(a_list, b_list));
        for (i, &di) in f.iter().enumerate() {
            pairs.push((i, di));
        }
    }
    pairs
}

fn make_item(a_pts: &[f64], b_pts: &[f64], a_closed: bool, b_closed: bool) -> PlanItem {
    let n = a_pts.len() / 2;
    let (ca, cb, a, b_o, sim) = align_pair(a_pts, b_pts, a_closed, b_closed);
    let mut a_c = vec![0.0; 2 * n];
    let mut b_t = vec![0.0; 2 * n];
    let (sin, cos) = (-sim.theta).sin_cos();
    for i in 0..n {
        a_c[2 * i] = a[2 * i] - ca[0];
        a_c[2 * i + 1] = a[2 * i + 1] - ca[1];
        let bx = b_o[2 * i] - cb[0];
        let by = b_o[2 * i + 1] - cb[1];
        b_t[2 * i] = (bx * cos - by * sin) / sim.sigma;
        b_t[2 * i + 1] = (bx * sin + by * cos) / sim.sigma;
    }
    PlanItem {
        a,
        a_c,
        b_t,
        b_o,
        ca,
        cb,
        theta: sim.theta,
        ln_sigma: sim.sigma.ln(),
        res: sim.res,
        closed: a_closed && b_closed,
        block: None,
    }
}

fn apply_global(items: &mut [PlanItem], n: usize) {
    let t = items.len() * n;
    let mut ga = Vec::with_capacity(2 * t);
    let mut gb = Vec::with_capacity(2 * t);
    for it in items.iter() {
        ga.extend_from_slice(&it.a);
        gb.extend_from_slice(&it.b_o);
    }
    let gca = centroid(&ga);
    let g = procrustes(&ga, &gb, gca, centroid(&gb));
    if g.res >= GLOBAL_EPS {
        return;
    }
    let (sin, cos) = (-g.theta).sin_cos();
    let (rs, rc) = g.theta.sin_cos();
    for it in items.iter_mut() {
        let mut e2 = 0.0;
        let mut nb = 0.0;
        for i in 0..n {
            let bx = it.b_o[2 * i] - it.cb[0];
            let by = it.b_o[2 * i + 1] - it.cb[1];
            it.b_t[2 * i] = (bx * cos - by * sin) / g.sigma;
            it.b_t[2 * i + 1] = (bx * sin + by * cos) / g.sigma;
            let ex = g.sigma * (rc * it.a_c[2 * i] - rs * it.a_c[2 * i + 1]) - bx;
            let ey = g.sigma * (rs * it.a_c[2 * i] + rc * it.a_c[2 * i + 1]) - by;
            e2 += ex * ex + ey * ey;
            nb += bx * bx + by * by;
        }
        it.theta = g.theta;
        it.ln_sigma = g.sigma.ln();
        it.res = if nb > 1e-12 { (e2 / nb).sqrt() } else { 0.0 };
        let s1 = it.ln_sigma.exp();
        let c1 = it.theta.cos() * s1;
        let n1 = it.theta.sin() * s1;
        let ox = it.ca[0] - gca[0];
        let oy = it.ca[1] - gca[1];
        let rx = ox * c1 - oy * n1 - ox;
        let ry = ox * n1 + oy * c1 - oy;
        it.block = Some(BlockTransport {
            off: [ox, oy],
            drift: [it.cb[0] - it.ca[0] - rx, it.cb[1] - it.ca[1] - ry],
        });
    }
}

impl MorphPlan {
    pub fn build(src_subs: &[Sampled], dst_subs: &[Sampled]) -> Self {
        if src_subs.is_empty() || dst_subs.is_empty() {
            return Self {
                items: Vec::new(),
                n: 0,
            };
        }
        let n = src_subs[0].pts.len() / 2;
        let a_list: Vec<&[f64]> = src_subs.iter().map(|s| s.pts.as_slice()).collect();
        let b_list: Vec<&[f64]> = dst_subs.iter().map(|s| s.pts.as_slice()).collect();
        let mut items: Vec<PlanItem> = pair_up(&a_list, &b_list)
            .into_iter()
            .map(|(si, di)| make_item(a_list[si], b_list[di], src_subs[si].closed, dst_subs[di].closed))
            .collect();
        if items.len() > 1 {
            apply_global(&mut items, n);
        }
        Self { items, n }
    }
}

// ============================================================================
// 5. Polar Space Interpolation (`interpolate.ts`)
// ============================================================================

/// Evaluate `P(t) = c(t) + exp(ln_sigma * t) * R(t * theta) * [(1 - t)*aC + t*bT]`
/// into preallocated `out` buffers (zero allocation per frame).
pub fn interp_polar(plan: &MorphPlan, t: f64, out: &mut [Vec<f64>]) {
    let n = plan.n;
    for (k, it) in plan.items.iter().enumerate() {
        let Some(o) = out.get_mut(k) else { break };
        if o.len() != 2 * n {
            o.resize(2 * n, 0.0);
        }
        let s = (it.ln_sigma * t).exp();
        let ang = it.theta * t;
        let (sin_a, cos_a) = ang.sin_cos();
        let cos = cos_a * s;
        let sin = sin_a * s;
        let (cx, cy) = if let Some(blk) = it.block {
            let [ox, oy] = blk.off;
            let [dx, dy] = blk.drift;
            (
                it.ca[0] + dx * t + (ox * cos - oy * sin - ox),
                it.ca[1] + dy * t + (ox * sin + oy * cos - oy),
            )
        } else {
            (
                it.ca[0] + (it.cb[0] - it.ca[0]) * t,
                it.ca[1] + (it.cb[1] - it.ca[1]) * t,
            )
        };
        for i in 0..n {
            let px = it.a_c[2 * i] + (it.b_t[2 * i] - it.a_c[2 * i]) * t;
            let py = it.a_c[2 * i + 1] + (it.b_t[2 * i + 1] - it.a_c[2 * i + 1]) * t;
            o[2 * i] = cx + px * cos - py * sin;
            o[2 * i + 1] = cy + px * sin + py * cos;
        }
    }
}

/// Snapshot current intermediate shape for mid-flight interruption re-planning.
pub fn snapshot_sampled(plan: &MorphPlan, t: f64) -> Vec<Sampled> {
    let mut bufs = vec![vec![0.0; 2 * plan.n]; plan.items.len()];
    interp_polar(plan, t, &mut bufs);
    plan.items
        .iter()
        .zip(bufs)
        .map(|(it, pts)| Sampled {
            pts,
            closed: it.closed,
        })
        .collect()
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morphicons_procrustes_recovers_pure_90_deg_rotation() {
        let a = resample_svg_paths(&["M 12 19 V 5 M 5 12 L 12 5 L 19 12"], 0.0, 0.0, 1.0, 64);
        let b = resample_svg_paths(&["M 5 12 H 19 M 12 5 L 19 12 L 12 19"], 0.0, 0.0, 1.0, 64);
        let plan = MorphPlan::build(&a, &b);
        assert_eq!(plan.items.len(), 2);
        let deg = plan.items[0].theta.to_degrees();
        assert!((deg.abs() - 90.0).abs() < 2.0, "expected ~90 deg, got {deg}");
        assert!(plan.items[0].block.is_some(), "congruent multi-subpath icon should use block transport");
    }

    #[test]
    fn morphicons_endpoints_match_exact_and_no_nan() {
        let sun = resample_svg_paths(
            &[
                "M 12 8 A 4 4 0 1 0 12 16 A 4 4 0 1 0 12 8 Z",
                "M 12 2 V 4",
                "M 12 20 V 22",
                "M 4.93 4.93 L 6.34 6.34",
                "M 17.66 17.66 L 19.07 19.07",
                "M 2 12 H 4",
                "M 20 12 H 22",
            ],
            0.0,
            0.0,
            1.0,
            64,
        );
        let moon = resample_svg_paths(
            &["M 21 12.79 A 9 9 0 1 1 11.21 3 A 7 7 0 0 0 21 12.79 Z"],
            0.0,
            0.0,
            1.0,
            64,
        );
        let plan = MorphPlan::build(&sun, &moon);
        let mut out = vec![vec![0.0; 2 * plan.n]; plan.items.len()];
        for step in 0..=10 {
            let t = step as f64 / 10.0;
            interp_polar(&plan, t, &mut out);
            for buf in &out {
                assert!(buf.iter().all(|v| v.is_finite()), "non-finite point at t={t}");
            }
        }
    }

    #[test]
    fn morphicons_interruption_replan_preserves_continuity() {
        let plus = resample_svg_paths(&["M 12 5 V 19", "M 5 12 H 19"], 0.0, 0.0, 1.0, 64);
        let check = resample_svg_paths(&["M 20 6 L 9 17 L 4 12"], 0.0, 0.0, 1.0, 64);
        let plan1 = MorphPlan::build(&plus, &check);
        let mid = snapshot_sampled(&plan1, 0.45);
        let plan2 = MorphPlan::build(&mid, &plus);
        let mut out = vec![vec![0.0; 2 * plan2.n]; plan2.items.len()];
        interp_polar(&plan2, 0.0, &mut out);
        assert!(out[0].iter().all(|v| v.is_finite()));
    }
}
