//! Morphicons closed-form 2D Procrustes + polar-space icon morphing.
//!
//! Zero external dependencies and zero panicking unwraps in production code.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

impl Pt {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SpringPreset {
    pub stiffness: f32,
    pub damping: f32,
}

impl SpringPreset {
    pub const SMOOTH: Self = Self { stiffness: 170.0, damping: 26.0 };
    pub const SNAPPY: Self = Self { stiffness: 420.0, damping: 30.0 };
    pub const BOUNCY: Self = Self { stiffness: 300.0, damping: 14.0 };
}

/// Interruptible damped harmonic oscillator driving morph progress `t in [0, 1]`.
#[derive(Clone, Copy, Debug)]
pub struct MorphSpring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Default for MorphSpring {
    fn default() -> Self {
        Self { value: 0.0, velocity: 0.0, target: 0.0 }
    }
}

impl MorphSpring {
    pub fn at(value: f32) -> Self {
        Self { value, velocity: 0.0, target: value }
    }

    pub fn set_target(&mut self, target: f32, reduced_motion: bool) {
        self.target = target;
        if reduced_motion {
            self.value = target;
            self.velocity = 0.0;
        }
    }

    /// Advance spring by `dt` seconds. Returns `true` while still in motion.
    pub fn step(&mut self, dt: f32, preset: SpringPreset, reduced_motion: bool) -> bool {
        if reduced_motion {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let err = (self.target - self.value).abs();
        if err < 1e-3 && self.velocity.abs() < 1e-2 {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt.clamp(0.0, 0.05);
        let sub_steps = if dt > 0.016 { 2 } else { 1 };
        let h = dt / sub_steps as f32;
        for _ in 0..sub_steps {
            let accel = preset.stiffness * (self.target - self.value) - preset.damping * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
        true
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < 1e-3 && self.velocity.abs() < 1e-2
    }
}

/// Resample an open or closed polyline to `n` evenly arc-length-spaced points.
pub fn resample_polyline(pts: &[Pt], closed: bool, n: usize, out: &mut Vec<Pt>) {
    out.clear();
    if pts.is_empty() || n == 0 {
        return;
    }
    if pts.len() == 1 || n == 1 {
        out.resize(n, pts[0]);
        return;
    }
    let segs = if closed { pts.len() } else { pts.len() - 1 };
    let mut total = 0.0_f32;
    for i in 0..segs {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        total += (b.x - a.x).hypot(b.y - a.y);
    }
    if total <= 1e-6 {
        out.resize(n, pts[0]);
        return;
    }
    let denom = if closed { n as f32 } else { (n - 1) as f32 };
    let step = total / denom;
    out.push(pts[0]);
    let mut seg = 0;
    let mut seg_start = pts[0];
    let mut seg_end = pts[1 % pts.len()];
    let mut seg_len = (seg_end.x - seg_start.x).hypot(seg_end.y - seg_start.y);
    let mut dist_in_seg = 0.0_f32;
    let max_iters = n.saturating_add(segs).saturating_mul(4).max(64);
    let mut iters = 0usize;
    while out.len() < n && iters < max_iters {
        iters += 1;
        if !closed && out.len() == n - 1 {
            if let Some(&last) = pts.last() {
                out.push(last);
            }
            break;
        }
        let need = step - dist_in_seg;
        if seg_len - dist_in_seg >= need - 1e-5 && seg_len > 1e-6 {
            dist_in_seg += need;
            let u = (dist_in_seg / seg_len).clamp(0.0, 1.0);
            out.push(Pt::new(
                seg_start.x + (seg_end.x - seg_start.x) * u,
                seg_start.y + (seg_end.y - seg_start.y) * u,
            ));
            dist_in_seg = 0.0;
            if let Some(&last) = out.last() {
                seg_start = last;
            }
            seg_len = (seg_end.x - seg_start.x).hypot(seg_end.y - seg_start.y);
        } else {
            dist_in_seg = 0.0;
            seg = (seg + 1) % segs;
            seg_start = pts[seg];
            seg_end = pts[(seg + 1) % pts.len()];
            seg_len = (seg_end.x - seg_start.x).hypot(seg_end.y - seg_start.y);
        }
    }
    let fallback = pts[pts.len() - 1];
    while out.len() < n {
        out.push(fallback);
    }
}

#[derive(Clone, Debug)]
pub struct SubpathPlan {
    pub center_a: Pt,
    pub center_b: Pt,
    pub theta: f32,
    pub scale: f32,
    pub closed: bool,
    pub local_a: Vec<Pt>,
    pub aligned_b: Vec<Pt>,
}

fn centroid(pts: &[Pt]) -> Pt {
    let inv = 1.0 / pts.len().max(1) as f32;
    let (sx, sy) = pts.iter().fold((0.0, 0.0), |(ax, ay), p| (ax + p.x, ay + p.y));
    Pt::new(sx * inv, sy * inv)
}

/// Closed-form 2D Procrustes similarity alignment between two equal-length resampled subpaths.
pub fn plan_subpath(a: &[Pt], b: &[Pt], closed: bool) -> SubpathPlan {
    let n = a.len().min(b.len());
    if n == 0 {
        return SubpathPlan {
            center_a: Pt::new(12.0, 12.0),
            center_b: Pt::new(12.0, 12.0),
            theta: 0.0,
            scale: 1.0,
            closed,
            local_a: Vec::new(),
            aligned_b: Vec::new(),
        };
    }
    let a = &a[..n];
    let b = &b[..n];
    let ca = centroid(a);
    let cb = centroid(b);
    let local_a: Vec<Pt> = a.iter().map(|p| Pt::new(p.x - ca.x, p.y - ca.y)).collect();
    let local_b: Vec<Pt> = b.iter().map(|p| Pt::new(p.x - cb.x, p.y - cb.y)).collect();
    let norm_a2: f32 = local_a.iter().map(|p| p.x * p.x + p.y * p.y).sum::<f32>().max(1e-6);

    let mut best_cost = f32::INFINITY;
    let mut best_theta = 0.0_f32;
    let mut best_scale = 1.0_f32;
    let mut best_reverse = false;
    let mut best_shift = 0usize;

    let shifts = if closed { n } else { 1 };
    for &reverse in &[false, true] {
        for shift in 0..shifts {
            let mut dot = 0.0_f32;
            let mut cross = 0.0_f32;
            for i in 0..n {
                let idx = if reverse { (n - 1 - i + shift) % n } else { (i + shift) % n };
                let pa = local_a[i];
                let pb = local_b[idx];
                dot += pa.x * pb.x + pa.y * pb.y;
                cross += pa.x * pb.y - pa.y * pb.x;
            }
            let theta = cross.atan2(dot);
            let (sin_t, cos_t) = theta.sin_cos();
            let scale = ((cos_t * dot + sin_t * cross) / norm_a2).clamp(0.1, 10.0);
            let inv_s = 1.0 / scale;
            let mut err = 0.0_f32;
            for i in 0..n {
                let idx = if reverse { (n - 1 - i + shift) % n } else { (i + shift) % n };
                let pb = local_b[idx];
                let bx = inv_s * (cos_t * pb.x + sin_t * pb.y);
                let by = inv_s * (-sin_t * pb.x + cos_t * pb.y);
                let dx = local_a[i].x - bx;
                let dy = local_a[i].y - by;
                err += dx * dx + dy * dy;
            }
            let cost = (err / n as f32).sqrt() + 0.05 * (theta.abs() / std::f32::consts::PI);
            if cost < best_cost {
                best_cost = cost;
                best_theta = theta;
                best_scale = scale;
                best_reverse = reverse;
                best_shift = shift;
            }
        }
    }

    let (sin_t, cos_t) = best_theta.sin_cos();
    let inv_s = 1.0 / best_scale;
    let mut aligned_b = Vec::with_capacity(n);
    for i in 0..n {
        let idx = if best_reverse { (n - 1 - i + best_shift) % n } else { (i + best_shift) % n };
        let pb = local_b[idx];
        aligned_b.push(Pt::new(
            inv_s * (cos_t * pb.x + sin_t * pb.y),
            inv_s * (-sin_t * pb.x + cos_t * pb.y),
        ));
    }

    SubpathPlan {
        center_a: ca,
        center_b: cb,
        theta: best_theta,
        scale: best_scale,
        closed,
        local_a,
        aligned_b,
    }
}

impl SubpathPlan {
    /// Polar-space interpolation: `P(t) = c(t) + sigma^t * R(t * theta) * [(1 - t)*a + t*b_tilde]`
    pub fn sample(&self, t: f32, out: &mut Vec<Pt>) {
        out.clear();
        let t = t.clamp(0.0, 1.0);
        let cx = self.center_a.x + (self.center_b.x - self.center_a.x) * t;
        let cy = self.center_a.y + (self.center_b.y - self.center_a.y) * t;
        let s = self.scale.powf(t);
        let (sin_t, cos_t) = (t * self.theta).sin_cos();
        out.reserve(self.local_a.len());
        for (pa, pb) in self.local_a.iter().zip(&self.aligned_b) {
            let lx = pa.x + (pb.x - pa.x) * t;
            let ly = pa.y + (pb.y - pa.y) * t;
            out.push(Pt::new(
                cx + s * (cos_t * lx - sin_t * ly),
                cy + s * (sin_t * lx + cos_t * ly),
            ));
        }
    }
}

/// A parsed subpath on the 24×24 canonical grid.
#[derive(Clone, Debug)]
pub struct PolySubpath {
    pub pts: Vec<Pt>,
    pub closed: bool,
}

/// Multi-subpath morph plan between Icon A and Icon B.
#[derive(Clone, Debug)]
pub struct MorphPlan {
    pub subpaths: Vec<SubpathPlan>,
}

impl MorphPlan {
    /// Build a complete morph plan between two sets of subpaths, resampling each to `n` points.
    pub fn build(a_paths: &[PolySubpath], b_paths: &[PolySubpath], n: usize) -> Self {
        let n = n.max(8);
        if a_paths.is_empty() || b_paths.is_empty() {
            return Self { subpaths: Vec::new() };
        }
        let target_count = a_paths.len().max(b_paths.len());
        let mut a_norm = Vec::with_capacity(target_count);
        let mut b_norm = Vec::with_capacity(target_count);
        for i in 0..target_count {
            let pa = &a_paths[i % a_paths.len()];
            let pb = &b_paths[i % b_paths.len()];
            let mut ra = Vec::with_capacity(n);
            let mut rb = Vec::with_capacity(n);
            resample_polyline(&pa.pts, pa.closed, n, &mut ra);
            resample_polyline(&pb.pts, pb.closed, n, &mut rb);
            a_norm.push((ra, pa.closed));
            b_norm.push((rb, pb.closed));
        }

        // Greedy nearest-centroid matching for paired subpaths.
        let mut used_b = vec![false; b_norm.len()];
        let mut subpaths = Vec::with_capacity(target_count);
        for (pts_a, closed_a) in &a_norm {
            let ca = centroid(pts_a);
            let mut best_j = 0usize;
            let mut best_d = f32::INFINITY;
            for (j, (pts_b, _)) in b_norm.iter().enumerate() {
                if used_b[j] {
                    continue;
                }
                let cb = centroid(pts_b);
                let d = (ca.x - cb.x).hypot(ca.y - cb.y);
                if d < best_d {
                    best_d = d;
                    best_j = j;
                }
            }
            used_b[best_j] = true;
            let (ref pts_b, closed_b) = b_norm[best_j];
            subpaths.push(plan_subpath(pts_a, pts_b, *closed_a && closed_b));
        }
        Self { subpaths }
    }
}

/// Flatten an SVG `d` path string into `PolySubpath`s on the 24×24 grid.
pub fn flatten_svg_path(d: &str) -> Vec<PolySubpath> {
    let tokens = tokenize_path(d);
    let mut out = Vec::new();
    let mut cur = Vec::<Pt>::new();
    let mut pen = Pt::new(0.0, 0.0);
    let mut start = Pt::new(0.0, 0.0);
    let mut last_ctrl: Option<Pt> = None;
    let mut last_cmd = ' ';
    let mut idx = 0usize;

    let next_num = |i: &mut usize| -> Option<f32> {
        if let Some(PathTok::Num(v)) = tokens.get(*i).copied() {
            *i += 1;
            return Some(v);
        }
        None
    };

    while idx < tokens.len() {
        let cmd = match tokens[idx] {
            PathTok::Cmd(c) => {
                idx += 1;
                c
            }
            PathTok::Num(_) => match last_cmd {
                'M' => 'L',
                'm' => 'l',
                other => other,
            },
        };
        match cmd {
            'M' | 'm' => {
                if !cur.is_empty() {
                    out.push(PolySubpath { pts: std::mem::take(&mut cur), closed: false });
                }
                let (Some(x), Some(y)) = (next_num(&mut idx), next_num(&mut idx)) else { break };
                pen = if cmd == 'm' { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                start = pen;
                cur.push(pen);
                last_ctrl = None;
            }
            'L' | 'l' => {
                let (Some(x), Some(y)) = (next_num(&mut idx), next_num(&mut idx)) else { break };
                pen = if cmd == 'l' { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                cur.push(pen);
                last_ctrl = None;
            }
            'H' | 'h' => {
                let Some(x) = next_num(&mut idx) else { break };
                pen.x = if cmd == 'h' { pen.x + x } else { x };
                cur.push(pen);
                last_ctrl = None;
            }
            'V' | 'v' => {
                let Some(y) = next_num(&mut idx) else { break };
                pen.y = if cmd == 'v' { pen.y + y } else { y };
                cur.push(pen);
                last_ctrl = None;
            }
            'C' | 'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                ) else {
                    break;
                };
                let rel = cmd == 'c';
                let c1 = if rel { Pt::new(pen.x + x1, pen.y + y1) } else { Pt::new(x1, y1) };
                let c2 = if rel { Pt::new(pen.x + x2, pen.y + y2) } else { Pt::new(x2, y2) };
                let p3 = if rel { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                push_cubic(pen, c1, c2, p3, &mut cur);
                pen = p3;
                last_ctrl = Some(c2);
            }
            'S' | 's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                ) else {
                    break;
                };
                let c1 = match (last_cmd, last_ctrl) {
                    ('C' | 'c' | 'S' | 's', Some(c)) => Pt::new(2.0 * pen.x - c.x, 2.0 * pen.y - c.y),
                    _ => pen,
                };
                let rel = cmd == 's';
                let c2 = if rel { Pt::new(pen.x + x2, pen.y + y2) } else { Pt::new(x2, y2) };
                let p3 = if rel { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                push_cubic(pen, c1, c2, p3, &mut cur);
                pen = p3;
                last_ctrl = Some(c2);
            }
            'Q' | 'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                ) else {
                    break;
                };
                let rel = cmd == 'q';
                let c1 = if rel { Pt::new(pen.x + x1, pen.y + y1) } else { Pt::new(x1, y1) };
                let p2 = if rel { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                push_quad(pen, c1, p2, &mut cur);
                pen = p2;
                last_ctrl = Some(c1);
            }
            'T' | 't' => {
                let (Some(x), Some(y)) = (next_num(&mut idx), next_num(&mut idx)) else { break };
                let c1 = match (last_cmd, last_ctrl) {
                    ('Q' | 'q' | 'T' | 't', Some(c)) => Pt::new(2.0 * pen.x - c.x, 2.0 * pen.y - c.y),
                    _ => pen,
                };
                let p2 = if cmd == 't' { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                push_quad(pen, c1, p2, &mut cur);
                pen = p2;
                last_ctrl = Some(c1);
            }
            'A' | 'a' => {
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                    next_num(&mut idx),
                ) else {
                    break;
                };
                let p2 = if cmd == 'a' { Pt::new(pen.x + x, pen.y + y) } else { Pt::new(x, y) };
                push_arc(pen, rx, ry, rot, large > 0.5, sweep > 0.5, p2, &mut cur);
                pen = p2;
                last_ctrl = None;
            }
            'Z' | 'z' => {
                if !cur.is_empty() {
                    out.push(PolySubpath { pts: std::mem::take(&mut cur), closed: true });
                }
                pen = start;
                last_ctrl = None;
            }
            _ => break,
        }
        last_cmd = cmd;
    }
    if !cur.is_empty() {
        out.push(PolySubpath { pts: cur, closed: false });
    }
    out
}

fn push_cubic(p0: Pt, p1: Pt, p2: Pt, p3: Pt, out: &mut Vec<Pt>) {
    const STEPS: usize = 5;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        let u2 = u * u;
        let t2 = t * t;
        out.push(Pt::new(
            u2 * u * p0.x + 3.0 * u2 * t * p1.x + 3.0 * u * t2 * p2.x + t2 * t * p3.x,
            u2 * u * p0.y + 3.0 * u2 * t * p1.y + 3.0 * u * t2 * p2.y + t2 * t * p3.y,
        ));
    }
}

fn push_quad(p0: Pt, p1: Pt, p2: Pt, out: &mut Vec<Pt>) {
    const STEPS: usize = 4;
    for i in 1..=STEPS {
        let t = i as f32 / STEPS as f32;
        let u = 1.0 - t;
        out.push(Pt::new(
            u * u * p0.x + 2.0 * u * t * p1.x + t * t * p2.x,
            u * u * p0.y + 2.0 * u * t * p1.y + t * t * p2.y,
        ));
    }
}

fn push_arc(p0: Pt, mut rx: f32, mut ry: f32, x_rot_deg: f32, large_arc: bool, sweep: bool, p1: Pt, out: &mut Vec<Pt>) {
    if (p0.x - p1.x).abs() < 1e-5 && (p0.y - p1.y).abs() < 1e-5 {
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx < 1e-5 || ry < 1e-5 {
        out.push(p1);
        return;
    }
    let phi = x_rot_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx2 = (p0.x - p1.x) * 0.5;
    let dy2 = (p0.y - p1.y) * 0.5;
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let num = (rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2).max(0.0);
    let den = (rx2 * y1p2 + ry2 * x1p2).max(1e-8);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let factor = sign * (num / den).sqrt();
    let cxp = factor * (rx * y1p / ry);
    let cyp = factor * (-ry * x1p / rx);
    let cx = cos_phi * cxp - sin_phi * cyp + (p0.x + p1.x) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (p0.y + p1.y) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let det = ux * vy - uy * vx;
        det.atan2(dot)
    };
    let theta1 = angle(1.0, 0.0, (x1p - cxp) / rx, (y1p - cyp) / ry);
    let mut dtheta = angle((x1p - cxp) / rx, (y1p - cyp) / ry, (-x1p - cxp) / rx, (-y1p - cyp) / ry);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }
    let steps = ((dtheta.abs() / std::f32::consts::FRAC_PI_2) * 3.0).ceil().clamp(2.0, 8.0) as usize;
    for i in 1..=steps {
        let a = theta1 + dtheta * (i as f32 / steps as f32);
        let (sa, ca) = a.sin_cos();
        let x = cx + cos_phi * (rx * ca) - sin_phi * (ry * sa);
        let y = cy + sin_phi * (rx * ca) + cos_phi * (ry * sa);
        out.push(Pt::new(x, y));
    }
}

#[derive(Clone, Copy)]
enum PathTok {
    Cmd(char),
    Num(f32),
}

fn tokenize_path(d: &str) -> Vec<PathTok> {
    let mut out = Vec::new();
    let bytes = d.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() || b == b',' {
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() {
            out.push(PathTok::Cmd(b as char));
            i += 1;
            continue;
        }
        let start = i;
        if b == b'-' || b == b'+' {
            i += 1;
        }
        let mut seen_dot = false;
        while i < bytes.len() {
            let c = bytes[i];
            if c.is_ascii_digit() {
                i += 1;
            } else if c == b'.' && !seen_dot {
                seen_dot = true;
                i += 1;
            } else if (c == b'e' || c == b'E') && i > start {
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
            } else {
                break;
            }
        }
        if i > start {
            if let Ok(v) = d[start..i].parse::<f32>() {
                out.push(PathTok::Num(v));
            }
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morphicons_procrustes_recovers_pure_90_deg_rotation() {
        let right = [Pt::new(4.0, 12.0), Pt::new(20.0, 12.0)];
        let down = [Pt::new(12.0, 4.0), Pt::new(12.0, 20.0)];
        let mut a = Vec::new();
        let mut b = Vec::new();
        resample_polyline(&right, false, 16, &mut a);
        resample_polyline(&down, false, 16, &mut b);
        let plan = plan_subpath(&a, &b, false);
        assert!((plan.theta - std::f32::consts::FRAC_PI_2).abs() < 1e-3);
        assert!((plan.scale - 1.0).abs() < 1e-3);
        let mut mid = Vec::new();
        plan.sample(0.5, &mut mid);
        let len = (mid[15].x - mid[0].x).hypot(mid[15].y - mid[0].y);
        assert!((len - 16.0).abs() < 1e-2);
    }

    #[test]
    fn svg_path_flattens_and_builds_plan() {
        let plus = flatten_svg_path("M6 12H18M12 6V18");
        let close = flatten_svg_path("M6.75 17.24L17.24 6.75M6.75 6.75L17.24 17.24");
        let plan = MorphPlan::build(&plus, &close, 32);
        assert_eq!(plan.subpaths.len(), 2);
        let mut buf = Vec::new();
        plan.subpaths[0].sample(0.5, &mut buf);
        assert_eq!(buf.len(), 32);
    }
}
