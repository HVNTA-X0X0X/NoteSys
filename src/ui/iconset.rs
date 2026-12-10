//! The NoteSys icon set.
//!
//! Every icon is drawn on one 24 x 24 grid with one stroke weight, round caps and round joins,
//! in thin outline form with a few filled accents (the style of GoodNotes' toolbar). Because all
//! icons go through the same small engine, none can have its own stroke width, padding or
//! corner style. Content stays inside the 2..22 safe area, so every icon sits in its box the same
//! way. Add an icon by adding one arm to [`draw`].

use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

use super::icons::IconKind;

/// Stroke weight in grid units (of 24).
const W: f32 = 1.55;

struct Pen<'a> {
    p: &'a Painter,
    origin: Pos2,
    /// Screen pixels per grid unit.
    k: f32,
    col: Color32,
    stroke: Stroke,
}

impl<'a> Pen<'a> {
    fn new(p: &'a Painter, r: Rect, col: Color32) -> Self {
        let k = r.width().min(r.height()) / 24.0;
        let origin = r.center() - Vec2::splat(12.0 * k);
        // Never thinner than a crisp pixel, never heavier than a clear mark.
        let w = (W * k).clamp(1.1, 2.4);
        Self { p, origin, k, col, stroke: Stroke::new(w, col) }
    }

    fn pt(&self, x: f32, y: f32) -> Pos2 {
        self.origin + Vec2::new(x, y) * self.k
    }

    fn cap(&self, x: f32, y: f32) {
        // Round cap: a disc as wide as the stroke.
        self.p.circle_filled(self.pt(x, y), self.stroke.width * 0.5, self.col);
    }

    /// Open polyline with round caps and joins.
    fn line(&self, pts: &[(f32, f32)]) {
        let v: Vec<Pos2> = pts.iter().map(|p| self.pt(p.0, p.1)).collect();
        self.p.add(Shape::line(v, self.stroke));
        if let (Some(a), Some(b)) = (pts.first(), pts.last()) {
            self.cap(a.0, a.1);
            self.cap(b.0, b.1);
        }
        for q in pts.iter().skip(1).take(pts.len().saturating_sub(2)) {
            self.cap(q.0, q.1);
        }
    }

    fn rpoly_pts(pts: &[(f32, f32)], r: f32) -> Vec<(f32, f32)> {
        let n = pts.len();
        if n < 3 || r <= 0.05 {
            return pts.to_vec();
        }
        let mut out = Vec::with_capacity(n * 7);
        for i in 0..n {
            let p_prev = pts[(i + n - 1) % n];
            let p = pts[i];
            let p_next = pts[(i + 1) % n];
            let (v1x, v1y) = (p_prev.0 - p.0, p_prev.1 - p.1);
            let (v2x, v2y) = (p_next.0 - p.0, p_next.1 - p.1);
            let l1 = (v1x * v1x + v1y * v1y).sqrt();
            let l2 = (v2x * v2x + v2y * v2y).sqrt();
            if l1 < 1e-3 || l2 < 1e-3 {
                out.push(p);
                continue;
            }
            let d = r.min(l1 * 0.45).min(l2 * 0.45);
            let a = (p.0 + v1x / l1 * d, p.1 + v1y / l1 * d);
            let b = (p.0 + v2x / l2 * d, p.1 + v2y / l2 * d);
            for s in 0..=6 {
                let t = s as f32 / 6.0;
                let u = 1.0 - t;
                out.push((
                    u * u * a.0 + 2.0 * u * t * p.0 + t * t * b.0,
                    u * u * a.1 + 2.0 * u * t * p.1 + t * t * b.1,
                ));
            }
        }
        out
    }

    /// Open polyline with smoothly rounded corners of radius `r`.
    fn rline(&self, pts: &[(f32, f32)], r: f32) {
        let n = pts.len();
        if n < 3 || r <= 0.05 {
            self.line(pts);
            return;
        }
        let mut out = Vec::with_capacity(n * 7);
        out.push(pts[0]);
        for i in 1..(n - 1) {
            let p_prev = pts[i - 1];
            let p = pts[i];
            let p_next = pts[i + 1];
            let (v1x, v1y) = (p_prev.0 - p.0, p_prev.1 - p.1);
            let (v2x, v2y) = (p_next.0 - p.0, p_next.1 - p.1);
            let l1 = (v1x * v1x + v1y * v1y).sqrt();
            let l2 = (v2x * v2x + v2y * v2y).sqrt();
            if l1 < 1e-3 || l2 < 1e-3 {
                out.push(p);
                continue;
            }
            let d = r.min(l1 * 0.45).min(l2 * 0.45);
            let a = (p.0 + v1x / l1 * d, p.1 + v1y / l1 * d);
            let b = (p.0 + v2x / l2 * d, p.1 + v2y / l2 * d);
            for s in 0..=6 {
                let t = s as f32 / 6.0;
                let u = 1.0 - t;
                out.push((
                    u * u * a.0 + 2.0 * u * t * p.0 + t * t * b.0,
                    u * u * a.1 + 2.0 * u * t * p.1 + t * t * b.1,
                ));
            }
        }
        out.push(pts[n - 1]);
        self.line(&out);
    }

    /// Closed polygon with smoothly rounded corners of radius `r`.
    fn rpoly(&self, pts: &[(f32, f32)], r: f32) {
        let mut v = Self::rpoly_pts(pts, r);
        if let Some(f) = v.first().copied() {
            v.push(f);
        }
        self.line(&v);
    }

    fn poly(&self, pts: &[(f32, f32)]) {
        let mut v = pts.to_vec();
        if let Some(f) = v.first().copied() {
            v.push(f);
        }
        self.line(&v);
    }

    fn poly_fill(&self, pts: &[(f32, f32)], alpha: f32) {
        let v: Vec<Pos2> = pts.iter().map(|p| self.pt(p.0, p.1)).collect();
        self.p.add(Shape::convex_polygon(v, self.col.gamma_multiply(alpha), Stroke::NONE));
        self.poly(pts);
    }

    fn rpoly_fill(&self, pts: &[(f32, f32)], r: f32, alpha: f32) {
        let rounded = Self::rpoly_pts(pts, r);
        let v: Vec<Pos2> = rounded.iter().map(|p| self.pt(p.0, p.1)).collect();
        self.p.add(Shape::convex_polygon(v, self.col.gamma_multiply(alpha), Stroke::NONE));
        self.rpoly(pts, r);
    }

    fn circle(&self, x: f32, y: f32, r: f32) {
        self.p.circle_stroke(self.pt(x, y), r * self.k, self.stroke);
    }

    fn disc(&self, x: f32, y: f32, r: f32) {
        self.p.circle_filled(self.pt(x, y), r * self.k, self.col);
    }

    fn rrect(&self, x: f32, y: f32, w: f32, h: f32, r: f32) {
        let rect = Rect::from_min_size(self.pt(x, y), Vec2::new(w, h) * self.k);
        let cr = (r * self.k).round().clamp(1.0, 120.0) as u8;
        self.p.rect_stroke(rect, cr, self.stroke, StrokeKind::Middle);
    }

    fn rrect_fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, alpha: f32) {
        let rect = Rect::from_min_size(self.pt(x, y), Vec2::new(w, h) * self.k);
        let cr = (r * self.k).round().clamp(1.0, 120.0) as u8;
        self.p.rect_filled(rect, cr, self.col.gamma_multiply(alpha));
        self.rrect(x, y, w, h, r);
    }

    /// Arc of a circle, angles in degrees clockwise from 3 o'clock.
    fn arc(&self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
        let n = (((a1 - a0).abs() / 8.0).ceil() as usize).max(3);
        let pts: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let t = (a0 + (a1 - a0) * i as f32 / n as f32).to_radians();
                (cx + r * t.cos(), cy + r * t.sin())
            })
            .collect();
        self.line(&pts);
    }

    fn curve(&self, p0: (f32, f32), c1: (f32, f32), c2: (f32, f32), p1: (f32, f32)) {
        let pts: Vec<(f32, f32)> = (0..=18)
            .map(|i| {
                let t = i as f32 / 18.0;
                let u = 1.0 - t;
                (
                    u * u * u * p0.0 + 3.0 * u * u * t * c1.0 + 3.0 * u * t * t * c2.0 + t * t * t * p1.0,
                    u * u * u * p0.1 + 3.0 * u * u * t * c1.1 + 3.0 * u * t * t * c2.1 + t * t * t * p1.1,
                )
            })
            .collect();
        self.line(&pts);
    }

    /// An arrow head at `tip`, pointing along `dir` (a vector), `len` long.
    fn head(&self, tip: (f32, f32), dir: (f32, f32), len: f32) {
        let a = dir.1.atan2(dir.0);
        let s = |da: f32| (tip.0 - len * (a + da).cos(), tip.1 - len * (a + da).sin());
        self.rline(&[s(-0.62), tip, s(0.62)], 0.8);
    }

    fn text(&self, x: f32, y: f32, s: &str, size: f32) {
        self.p.text(self.pt(x, y), Align2::CENTER_CENTER, s, FontId::proportional(size * self.k), self.col);
    }
}

fn star_points(cx: f32, cy: f32, r_out: f32, r_in: f32) -> Vec<(f32, f32)> {
    (0..10)
        .map(|i| {
            let a = (-90.0 + 36.0 * i as f32).to_radians();
            let r = if i % 2 == 0 { r_out } else { r_in };
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

/// Draw `icon` into `r` with `col`.
pub fn draw(painter: &Painter, r: Rect, icon: IconKind, col: Color32) {
    let g = Pen::new(painter, r, col);
    use IconKind as I;
    match icon {
        I::Home => {
            g.rline(&[(3.5, 11.5), (12.0, 4.0), (20.5, 11.5)], 1.6);
            g.rline(&[(5.5, 10.0), (5.5, 20.0), (18.5, 20.0), (18.5, 10.0)], 2.0);
            g.rline(&[(10.0, 20.0), (10.0, 14.5), (14.0, 14.5), (14.0, 20.0)], 1.2);
        }
        I::Sidebar => {
            g.rrect(3.5, 4.5, 17.0, 15.0, 3.2);
            g.line(&[(9.5, 4.5), (9.5, 19.5)]);
            g.line(&[(6.0, 9.0), (7.0, 9.0)]);
            g.line(&[(6.0, 12.0), (7.0, 12.0)]);
        }
        I::Search => {
            g.circle(10.5, 10.5, 6.2);
            g.line(&[(15.2, 15.2), (20.5, 20.5)]);
        }
        I::Sparkles => {
            // Smooth 4-point GoodNotes sparkle with concave Bezier arcs.
            g.curve((10.0, 3.5), (10.2, 8.2), (11.8, 9.8), (16.5, 10.0));
            g.curve((16.5, 10.0), (11.8, 10.2), (10.2, 11.8), (10.0, 16.5));
            g.curve((10.0, 16.5), (9.8, 11.8), (8.2, 10.2), (3.5, 10.0));
            g.curve((3.5, 10.0), (8.2, 9.8), (9.8, 8.2), (10.0, 3.5));
            g.curve((18.0, 14.5), (18.1, 17.1), (18.9, 17.9), (21.5, 18.0));
            g.curve((21.5, 18.0), (18.9, 18.1), (18.1, 18.9), (18.0, 21.5));
            g.curve((18.0, 21.5), (17.9, 18.9), (17.1, 18.1), (14.5, 18.0));
            g.curve((14.5, 18.0), (17.1, 17.9), (17.9, 17.1), (18.0, 14.5));
        }
        I::Undo => {
            g.rline(&[(8.5, 5.5), (4.5, 9.5), (8.5, 13.5)], 1.0);
            g.curve((4.5, 9.5), (11.0, 9.0), (19.5, 9.0), (19.5, 17.5));
        }
        I::Redo => {
            g.rline(&[(15.5, 5.5), (19.5, 9.5), (15.5, 13.5)], 1.0);
            g.curve((19.5, 9.5), (13.0, 9.0), (4.5, 9.0), (4.5, 17.5));
        }
        I::Lasso => {
            for k in 0..5 {
                g.arc(12.0, 10.0, 7.5, 60.0 * k as f32 + 20.0, 60.0 * k as f32 + 52.0);
            }
            g.curve((7.2, 15.5), (6.0, 18.0), (7.0, 20.5), (10.5, 20.5));
            g.disc(11.5, 20.5, 1.2);
        }
        I::Pen => {
            g.rpoly(&[(15.5, 3.5), (20.5, 8.5), (9.5, 19.5), (3.5, 20.5), (4.5, 14.5)], 1.2);
            g.line(&[(12.5, 6.5), (17.5, 11.5)]);
            g.line(&[(4.5, 14.5), (9.5, 19.5)]);
        }
        I::FountainNib => {
            g.rpoly(&[(12.0, 3.5), (18.0, 12.5), (15.0, 21.0), (9.0, 21.0), (6.0, 12.5)], 1.2);
            g.line(&[(12.0, 12.0), (12.0, 21.0)]);
            g.circle(12.0, 10.5, 1.5);
        }
        I::BallpointNib => {
            g.rpoly(&[(15.5, 5.5), (18.5, 8.5), (10.5, 16.5), (7.5, 13.5)], 1.0);
            g.rpoly(&[(7.5, 13.5), (10.5, 16.5), (5.0, 20.0)], 0.9);
            g.rline(&[(15.5, 5.5), (17.5, 3.5), (20.5, 6.5), (18.5, 8.5)], 1.0);
            g.line(&[(12.0, 8.0), (15.0, 11.0)]);
        }
        I::ProcreateNib => {
            // A brush head with a few stamped dabs under it.
            g.line(&[(20.5, 3.5), (13.0, 11.0)]);
            g.curve((13.0, 11.0), (10.0, 8.5), (7.0, 11.0), (8.0, 13.5));
            g.line(&[(8.0, 13.5), (13.0, 11.0)]);
            g.line(&[(4.0, 19.0), (5.0, 19.0)]);
            g.line(&[(8.0, 20.0), (9.5, 20.0)]);
            g.line(&[(13.0, 19.0), (16.0, 19.0)]);
        }
        I::BrushNib => {
            g.line(&[(20.5, 3.5), (13.0, 11.0)]);
            g.curve((13.0, 11.0), (9.0, 8.0), (6.0, 11.0), (7.5, 14.0));
            g.curve((7.5, 14.0), (7.5, 17.5), (5.5, 20.0), (3.5, 20.5));
            g.curve((3.5, 20.5), (9.5, 21.5), (13.5, 19.0), (15.0, 15.0));
            g.line(&[(15.0, 15.0), (13.0, 11.0)]);
        }
        I::PencilNib => {
            g.rpoly(&[(16.0, 3.5), (20.5, 8.0), (18.0, 10.5), (13.5, 6.0)], 1.0);
            g.line(&[(13.5, 6.0), (6.5, 13.0)]);
            g.line(&[(18.0, 10.5), (11.0, 17.5)]);
            g.line(&[(15.0, 7.5), (12.5, 10.0)]);
            g.rpoly(&[(6.5, 13.0), (11.0, 17.5), (3.5, 20.5)], 0.9);
            g.line(&[(4.8, 17.5), (6.5, 19.2)]);
        }
        I::FinelinerNib => {
            g.rpoly(&[(16.0, 3.5), (20.5, 8.0), (11.5, 17.0), (7.0, 12.5)], 1.0);
            g.rline(&[(7.0, 12.5), (4.5, 20.0), (11.5, 17.0)], 0.9);
            g.line(&[(14.0, 6.0), (18.5, 10.5)]);
        }
        I::Sun => {
            // Shown in dark mode ("go light"): a circle with the left half filled, unlike the gear.
            g.circle(12.0, 12.0, 8.0);
            let mut x = 4.4_f32;
            while x < 12.0 {
                let h = (64.0_f32 - (x - 12.0) * (x - 12.0)).max(0.0).sqrt();
                g.line(&[(x, 12.0 - h + 0.6), (x, 12.0 + h - 0.6)]);
                x += 0.9;
            }
        }
        I::Moon => {
            // A crescent: outer arc of a 9-radius circle and an inner arc offset to the upper right.
            g.arc(12.0, 12.0, 8.5, 40.0, 320.0);
            g.arc(16.2, 8.6, 6.4, 100.0, 230.0);
        }
        I::CalligraphyNib => {
            // A flat chisel nib on a tilted holder, with a slanted stroke beside it.
            g.rpoly(&[(15.0, 3.0), (20.0, 8.0), (13.5, 14.5), (8.5, 9.5)], 1.0);
            g.rpoly(&[(8.5, 9.5), (13.5, 14.5), (9.0, 19.0), (4.0, 14.0)], 0.9);
            g.line(&[(6.5, 20.5), (20.5, 20.5)]);
            g.line(&[(11.0, 6.5), (16.5, 12.0)]);
        }
        I::Highlighter => {
            g.rpoly(&[(14.5, 3.5), (20.5, 9.5), (13.0, 17.0), (7.0, 11.0)], 1.2);
            g.rpoly(&[(7.0, 11.0), (13.0, 17.0), (10.5, 19.5), (6.5, 19.5), (5.0, 15.0)], 1.0);
            g.line(&[(13.0, 21.0), (21.0, 21.0)]);
        }
        I::Eraser => {
            g.rpoly(&[(4.5, 14.0), (13.0, 5.5), (19.5, 12.0), (11.0, 20.5)], 1.4);
            g.line(&[(8.75, 9.75), (15.25, 16.25)]);
            g.line(&[(13.5, 21.0), (20.5, 21.0)]);
        }
        I::Tape => {
            g.rrect(3.0, 8.0, 18.0, 8.0, 2.2);
            g.line(&[(8.0, 8.0), (8.0, 16.0)]);
            g.line(&[(16.0, 8.0), (16.0, 16.0)]);
        }
        I::Shapes => {
            g.rpoly(&[(8.0, 3.5), (13.0, 12.0), (3.0, 12.0)], 1.6);
            g.circle(16.5, 16.5, 4.5);
        }
        I::TextBox => {
            g.rrect(3.5, 4.0, 17.0, 16.0, 3.2);
            g.line(&[(8.0, 9.0), (16.0, 9.0)]);
            g.line(&[(12.0, 9.0), (12.0, 16.5)]);
        }
        I::Elements => {
            g.circle(12.0, 12.0, 8.5);
            g.disc(9.0, 10.0, 1.1);
            g.disc(15.0, 10.0, 1.1);
            g.arc(12.0, 12.0, 4.8, 30.0, 150.0);
        }
        I::StickyNote => {
            g.rpoly(&[(4.0, 4.0), (20.0, 4.0), (20.0, 14.0), (14.0, 20.0), (4.0, 20.0)], 2.0);
            g.rline(&[(14.0, 20.0), (14.0, 14.0), (20.0, 14.0)], 1.4);
            g.line(&[(7.5, 9.0), (16.0, 9.0)]);
        }
        I::Image => {
            g.rrect(3.5, 4.5, 17.0, 15.0, 3.2);
            g.circle(9.0, 10.0, 1.8);
            g.rline(&[(4.0, 18.0), (10.0, 13.0), (14.0, 16.5), (16.5, 14.0), (20.0, 17.5)], 1.2);
        }
        I::Laser => {
            g.disc(12.0, 12.0, 2.4);
            for k in 0..8 {
                let a = (45.0 * k as f32).to_radians();
                g.line(&[(12.0 + 5.8 * a.cos(), 12.0 + 5.8 * a.sin()), (12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin())]);
            }
        }
        I::Ruler => {
            g.rpoly(&[(3.5, 16.0), (16.0, 3.5), (20.5, 8.0), (8.0, 20.5)], 1.4);
            for t in [0.25_f32, 0.5, 0.75] {
                let (x, y) = (3.5 + (16.0 - 3.5) * t, 16.0 - (16.0 - 3.5) * t);
                g.line(&[(x + 0.6, y + 0.6), (x + 2.8, y + 2.8)]);
            }
        }
        I::Mic => {
            g.rrect(9.0, 3.0, 6.0, 11.0, 3.0);
            g.arc(12.0, 11.0, 6.5, 0.0, 180.0);
            g.line(&[(12.0, 17.5), (12.0, 21.0)]);
            g.line(&[(8.5, 21.0), (15.5, 21.0)]);
        }
        I::ZoomBox => {
            g.circle(10.5, 10.5, 6.2);
            g.line(&[(15.2, 15.2), (20.5, 20.5)]);
            g.line(&[(8.0, 10.5), (13.0, 10.5)]);
            g.line(&[(10.5, 8.0), (10.5, 13.0)]);
        }
        I::AddPage => {
            g.rpoly(&[(14.0, 3.5), (6.5, 3.5), (6.5, 20.5), (17.5, 20.5), (17.5, 7.0)], 1.8);
            g.rline(&[(14.0, 3.5), (14.0, 7.0), (17.5, 7.0)], 1.0);
            g.line(&[(9.5, 14.0), (14.5, 14.0)]);
            g.line(&[(12.0, 11.5), (12.0, 16.5)]);
        }
        I::Export => {
            g.line(&[(12.0, 15.0), (12.0, 3.5)]);
            g.rline(&[(7.5, 8.0), (12.0, 3.5), (16.5, 8.0)], 1.0);
            g.rline(&[(5.0, 12.0), (5.0, 20.0), (19.0, 20.0), (19.0, 12.0)], 2.2);
        }
        I::MoreDots => {
            for x in [5.5_f32, 12.0, 18.5] {
                g.disc(x, 12.0, 1.5);
            }
        }
        I::Present => {
            g.rrect(3.0, 4.0, 18.0, 12.0, 2.8);
            g.line(&[(12.0, 16.0), (12.0, 20.0)]);
            g.line(&[(8.0, 20.0), (16.0, 20.0)]);
        }
        I::SplitView => {
            g.rrect(3.5, 4.5, 17.0, 15.0, 3.2);
            g.line(&[(12.0, 4.5), (12.0, 19.5)]);
        }
        I::Folder => {
            g.rpoly(&[(3.0, 6.5), (9.0, 6.5), (11.5, 9.0), (21.0, 9.0), (21.0, 19.0), (3.0, 19.0)], 2.0);
        }
        I::Star => g.rpoly(&star_points(12.0, 12.5, 9.0, 4.2), 1.0),
        I::StarFilled => g.rpoly_fill(&star_points(12.0, 12.5, 9.0, 4.2), 1.0, 1.0),
        I::Trash => {
            g.line(&[(4.0, 7.0), (20.0, 7.0)]);
            g.rline(&[(9.0, 7.0), (9.0, 4.0), (15.0, 4.0), (15.0, 7.0)], 1.2);
            g.rline(&[(6.0, 7.0), (7.0, 20.0), (17.0, 20.0), (18.0, 7.0)], 1.8);
            g.line(&[(10.0, 11.0), (10.0, 16.0)]);
            g.line(&[(14.0, 11.0), (14.0, 16.0)]);
        }
        I::Flashcards => {
            g.rrect(3.0, 8.0, 14.0, 11.0, 2.6);
            g.rline(&[(7.0, 5.0), (19.0, 5.0), (21.0, 7.0), (21.0, 15.0)], 1.8);
        }
        I::Gear => {
            // Crisp circular GoodNotes/iOS cog: concentric rings + 6 evenly spaced radial lugs.
            g.circle(12.0, 12.0, 5.4);
            g.circle(12.0, 12.0, 2.4);
            for k in 0..6 {
                let a = (-90.0 + 60.0 * k as f32).to_radians();
                g.line(&[
                    (12.0 + 6.2 * a.cos(), 12.0 + 6.2 * a.sin()),
                    (12.0 + 8.6 * a.cos(), 12.0 + 8.6 * a.sin()),
                ]);
            }
        }
        I::Grid => {
            g.rrect(4.0, 4.0, 16.0, 16.0, 3.2);
            g.line(&[(9.3, 4.0), (9.3, 20.0)]);
            g.line(&[(14.7, 4.0), (14.7, 20.0)]);
            g.line(&[(4.0, 9.3), (20.0, 9.3)]);
            g.line(&[(4.0, 14.7), (20.0, 14.7)]);
        }
        I::List => {
            for y in [7.0_f32, 12.0, 17.0] {
                g.disc(5.0, y, 1.2);
                g.line(&[(9.0, y), (20.0, y)]);
            }
        }
        I::NumberList => {
            for (i, y) in [7.0_f32, 12.0, 17.0].into_iter().enumerate() {
                g.text(5.0, y, &format!("{}", i + 1), 5.4);
                g.line(&[(9.5, y), (20.0, y)]);
            }
        }
        I::CheckList => {
            g.rrect(3.5, 4.0, 5.0, 5.0, 1.6);
            g.rline(&[(4.8, 6.6), (5.8, 7.6), (7.4, 5.4)], 0.6);
            g.line(&[(11.5, 6.5), (20.5, 6.5)]);
            g.rrect(3.5, 14.0, 5.0, 5.0, 1.6);
            g.line(&[(11.5, 16.5), (20.5, 16.5)]);
        }
        I::Close => {
            g.line(&[(6.0, 6.0), (18.0, 18.0)]);
            g.line(&[(18.0, 6.0), (6.0, 18.0)]);
        }
        I::Plus => {
            g.line(&[(12.0, 5.0), (12.0, 19.0)]);
            g.line(&[(5.0, 12.0), (19.0, 12.0)]);
        }
        I::Minus => g.line(&[(5.0, 12.0), (19.0, 12.0)]),
        I::Check => g.rline(&[(5.0, 12.5), (10.0, 17.5), (19.5, 7.0)], 1.2),
        I::ChevronLeft => g.rline(&[(14.5, 5.5), (8.0, 12.0), (14.5, 18.5)], 1.2),
        I::ChevronRight => g.rline(&[(9.5, 5.5), (16.0, 12.0), (9.5, 18.5)], 1.2),
        I::ChevronUp => g.rline(&[(5.5, 14.5), (12.0, 8.0), (18.5, 14.5)], 1.2),
        I::ChevronDown => g.rline(&[(5.5, 9.5), (12.0, 16.0), (18.5, 9.5)], 1.2),
        I::Bookmark => g.rpoly(&[(6.5, 3.5), (17.5, 3.5), (17.5, 20.5), (12.0, 16.0), (6.5, 20.5)], 1.4),
        I::BookmarkFilled => g.rpoly_fill(&[(6.5, 3.5), (17.5, 3.5), (17.5, 20.5), (12.0, 16.0), (6.5, 20.5)], 1.4, 1.0),
        I::Stop => g.rrect_fill(6.0, 6.0, 12.0, 12.0, 2.5, 1.0),
        I::Record => g.disc(12.0, 12.0, 6.5),
        I::Play => g.poly_fill(&[(8.0, 5.5), (19.0, 12.0), (8.0, 18.5)], 1.0),
        I::Pause => {
            g.rrect_fill(7.0, 5.0, 3.5, 14.0, 1.2, 1.0);
            g.rrect_fill(13.5, 5.0, 3.5, 14.0, 1.2, 1.0);
        }
        I::Copy => {
            g.rrect(9.0, 9.0, 11.5, 11.5, 2.5);
            g.line(&[(9.0, 15.5), (6.5, 15.5), (4.0, 13.0), (4.0, 6.5), (6.5, 4.0), (13.0, 4.0), (15.5, 6.5), (15.5, 9.0)]);
        }
        I::Duplicate => {
            g.rrect(3.5, 3.5, 11.0, 11.0, 2.5);
            g.rrect(9.5, 9.5, 11.0, 11.0, 2.5);
            g.line(&[(15.0, 12.5), (15.0, 17.5)]);
            g.line(&[(12.5, 15.0), (17.5, 15.0)]);
        }
        I::Cut => {
            g.circle(7.0, 17.0, 2.6);
            g.circle(17.0, 17.0, 2.6);
            g.line(&[(8.6, 15.0), (17.5, 3.5)]);
            g.line(&[(15.4, 15.0), (6.5, 3.5)]);
        }
        I::Paste => {
            g.rrect(5.0, 5.0, 14.0, 15.5, 2.5);
            g.rrect(9.0, 3.0, 6.0, 4.0, 1.5);
            g.line(&[(8.5, 12.0), (15.5, 12.0)]);
            g.line(&[(8.5, 16.0), (13.0, 16.0)]);
        }
        I::Rotate => {
            g.arc(12.0, 12.0, 7.5, 40.0, 320.0);
            g.head((17.74, 7.18), (0.643, 0.766), 3.4);
        }
        I::ScaleUp => {
            g.line(&[(13.5, 3.5), (20.5, 3.5), (20.5, 10.5)]);
            g.line(&[(20.5, 3.5), (13.5, 10.5)]);
            g.line(&[(10.5, 20.5), (3.5, 20.5), (3.5, 13.5)]);
            g.line(&[(3.5, 20.5), (10.5, 13.5)]);
        }
        I::ScaleDown => {
            g.line(&[(3.5, 3.5), (10.5, 10.5)]);
            g.line(&[(10.5, 5.5), (10.5, 10.5), (5.5, 10.5)]);
            g.line(&[(20.5, 20.5), (13.5, 13.5)]);
            g.line(&[(13.5, 18.5), (13.5, 13.5), (18.5, 13.5)]);
        }
        I::FrontLayer => {
            g.rrect(3.5, 3.5, 11.0, 11.0, 2.5);
            g.rrect_fill(9.5, 9.5, 11.0, 11.0, 2.5, 0.28);
        }
        I::BackLayer => {
            g.rrect_fill(3.5, 3.5, 11.0, 11.0, 2.5, 0.28);
            g.rrect(9.5, 9.5, 11.0, 11.0, 2.5);
        }
        I::Hand => {
            g.line(&[(8.0, 12.0), (8.0, 6.0)]);
            g.line(&[(11.0, 11.0), (11.0, 4.0)]);
            g.line(&[(14.0, 11.0), (14.0, 5.0)]);
            g.line(&[(17.0, 12.5), (17.0, 8.5)]);
            g.line(&[(8.0, 12.0), (5.0, 9.5)]);
            g.rline(&[(5.0, 9.5), (5.0, 14.5), (9.0, 20.5), (16.0, 20.5), (19.0, 16.0), (19.0, 11.0)], 2.0);
        }
        I::Swap => {
            g.line(&[(4.5, 8.0), (19.5, 8.0)]);
            g.head((19.5, 8.0), (1.0, 0.0), 3.4);
            g.line(&[(19.5, 16.0), (4.5, 16.0)]);
            g.head((4.5, 16.0), (-1.0, 0.0), 3.4);
        }
        I::Palette => {
            g.circle(12.0, 12.0, 8.5);
            for (x, y) in [(8.0, 10.0), (12.0, 7.5), (16.0, 10.0)] {
                g.disc(x, y, 1.2);
            }
            g.circle(15.5, 15.5, 1.8);
        }
        I::Radial => {
            g.circle(12.0, 12.0, 3.4);
            for k in 0..8 {
                let a = (45.0 * k as f32 - 90.0).to_radians();
                g.disc(12.0 + 8.6 * a.cos(), 12.0 + 8.6 * a.sin(), 1.15);
            }
        }
        I::Table => {
            g.rrect(3.5, 4.5, 17.0, 15.0, 2.0);
            g.line(&[(3.5, 9.5), (20.5, 9.5)]);
            g.line(&[(3.5, 14.5), (20.5, 14.5)]);
            g.line(&[(9.2, 4.5), (9.2, 19.5)]);
            g.line(&[(14.8, 4.5), (14.8, 19.5)]);
        }
        I::Footnote => {
            g.line(&[(5.0, 7.0), (9.0, 7.0)]);
            g.line(&[(7.0, 5.0), (7.0, 9.0)]);
            g.line(&[(12.0, 6.0), (20.0, 6.0)]);
            g.line(&[(12.0, 10.0), (18.0, 10.0)]);
            g.line(&[(4.0, 15.5), (11.0, 15.5)]);
            g.line(&[(4.0, 19.0), (20.0, 19.0)]);
        }
        I::HeaderFooter => {
            g.rrect(5.0, 3.0, 14.0, 18.0, 2.0);
            g.line(&[(5.0, 7.5), (19.0, 7.5)]);
            g.line(&[(5.0, 16.5), (19.0, 16.5)]);
        }
        I::AlignGuides => {
            g.line(&[(4.0, 3.0), (4.0, 21.0)]);
            g.line(&[(7.5, 6.0), (20.0, 6.0)]);
            g.line(&[(7.5, 12.0), (15.0, 12.0)]);
            g.line(&[(7.5, 18.0), (18.0, 18.0)]);
        }
        I::AlignLeft | I::AlignCenter | I::AlignRight | I::AlignJustify => {
            let widths = [18.0_f32, 12.0, 18.0, 9.0];
            for (i, w) in widths.iter().enumerate() {
                let y = 5.5 + 4.3 * i as f32;
                let w = if icon == I::AlignJustify { 18.0 } else { *w };
                let x0 = match icon {
                    I::AlignCenter => 12.0 - w / 2.0,
                    I::AlignRight => 21.0 - w,
                    _ => 3.0,
                };
                g.line(&[(x0, y), (x0 + w, y)]);
            }
        }
        I::IndentIn => {
            g.line(&[(3.5, 5.0), (20.5, 5.0)]);
            g.line(&[(11.0, 10.0), (20.5, 10.0)]);
            g.line(&[(11.0, 14.0), (20.5, 14.0)]);
            g.line(&[(3.5, 19.0), (20.5, 19.0)]);
            g.line(&[(3.5, 9.0), (7.5, 12.0), (3.5, 15.0)]);
        }
        I::IndentOut => {
            g.line(&[(3.5, 5.0), (20.5, 5.0)]);
            g.line(&[(11.0, 10.0), (20.5, 10.0)]);
            g.line(&[(11.0, 14.0), (20.5, 14.0)]);
            g.line(&[(3.5, 19.0), (20.5, 19.0)]);
            g.line(&[(7.5, 9.0), (3.5, 12.0), (7.5, 15.0)]);
        }
        I::Diamond => g.rpoly(&[(12.0, 3.5), (20.5, 12.0), (12.0, 20.5), (3.5, 12.0)], 2.0),
        I::Calendar => {
            g.rrect(3.5, 5.0, 17.0, 15.5, 3.2);
            g.line(&[(3.5, 10.0), (20.5, 10.0)]);
            g.line(&[(8.0, 3.0), (8.0, 7.0)]);
            g.line(&[(16.0, 3.0), (16.0, 7.0)]);
            for (x, y) in [(8.0, 14.0), (12.0, 14.0), (16.0, 14.0), (8.0, 17.5), (12.0, 17.5)] {
                g.disc(x, y, 0.9);
            }
        }
        I::Clock => {
            g.circle(12.0, 12.0, 8.5);
            g.rline(&[(12.0, 7.0), (12.0, 12.0), (15.5, 14.0)], 1.0);
        }
        I::Connector => {
            g.rline(&[(6.0, 7.0), (12.0, 7.0), (12.0, 17.0), (18.0, 17.0)], 1.8);
            g.circle(4.5, 7.0, 1.6);
            g.circle(19.5, 17.0, 1.6);
        }
        I::Filter => {
            g.line(&[(4.0, 7.0), (20.0, 7.0)]);
            g.line(&[(7.0, 12.0), (17.0, 12.0)]);
            g.line(&[(10.0, 17.0), (14.0, 17.0)]);
        }
        I::Bell => {
            g.curve((5.5, 17.0), (6.5, 15.5), (6.5, 14.0), (6.5, 11.0));
            g.curve((6.5, 11.0), (6.5, 7.0), (9.0, 4.5), (12.0, 4.5));
            g.curve((12.0, 4.5), (15.0, 4.5), (17.5, 7.0), (17.5, 11.0));
            g.curve((17.5, 11.0), (17.5, 14.0), (17.5, 15.5), (18.5, 17.0));
            g.line(&[(5.5, 17.0), (18.5, 17.0)]);
            g.curve((10.0, 19.5), (10.5, 21.0), (13.5, 21.0), (14.0, 19.5));
        }
        I::Print => {
            g.rrect(4.0, 9.0, 16.0, 8.0, 2.4);
            g.rline(&[(7.5, 9.0), (7.5, 4.0), (16.5, 4.0), (16.5, 9.0)], 0.8);
            g.rrect(7.5, 14.0, 9.0, 6.0, 1.0);
        }
        I::People => {
            g.circle(9.5, 8.5, 3.3);
            g.curve((3.5, 19.5), (3.5, 14.5), (7.0, 13.5), (9.5, 13.5));
            g.curve((9.5, 13.5), (12.0, 13.5), (15.5, 14.5), (15.5, 19.5));
            g.curve((15.0, 5.5), (17.5, 5.0), (19.0, 7.0), (18.0, 9.5));
            g.curve((17.0, 13.8), (19.5, 14.2), (20.5, 16.5), (20.5, 19.0));
        }
        I::Mirror => {
            g.rrect(8.0, 8.0, 12.0, 9.0, 2.0);
            g.rrect(3.5, 4.5, 10.0, 8.0, 2.0);
            g.line(&[(12.0, 20.0), (16.0, 20.0)]);
        }
        I::Cloud => {
            g.curve((7.0, 18.0), (3.5, 18.0), (3.5, 12.5), (7.5, 12.5));
            g.curve((7.5, 12.5), (7.5, 8.0), (14.0, 6.5), (15.5, 11.0));
            g.curve((15.5, 11.0), (20.5, 10.5), (21.5, 18.0), (17.0, 18.0));
            g.line(&[(7.0, 18.0), (17.0, 18.0)]);
        }
        I::Page => {
            g.rpoly(&[(6.0, 3.5), (14.0, 3.5), (18.5, 8.0), (18.5, 20.5), (6.0, 20.5)], 2.2);
            g.line(&[(14.0, 3.5), (14.0, 8.0), (18.5, 8.0)]);
        }
        I::Camera => {
            g.rrect(3.5, 7.0, 17.0, 12.5, 3.0);
            g.rline(&[(8.5, 7.0), (9.8, 4.5), (14.2, 4.5), (15.5, 7.0)], 0.8);
            g.circle(12.0, 13.2, 3.4);
        }
        I::Import => {
            g.line(&[(12.0, 3.5), (12.0, 15.0)]);
            g.rline(&[(7.5, 10.5), (12.0, 15.0), (16.5, 10.5)], 1.0);
            g.rline(&[(5.0, 12.0), (5.0, 20.0), (19.0, 20.0), (19.0, 12.0)], 2.2);
        }
        I::ReadOnly => {
            // Smooth curved open book / read-only page view icon
            g.line(&[(12.0, 7.0), (12.0, 18.5)]);
            g.curve((12.0, 7.0), (9.5, 5.5), (6.5, 5.5), (4.5, 6.2));
            g.rline(&[(4.5, 6.2), (4.5, 17.5), (12.0, 18.5)], 1.4);
            g.curve((12.0, 7.0), (14.5, 5.5), (17.5, 5.5), (19.5, 6.2));
            g.rline(&[(19.5, 6.2), (19.5, 17.5), (12.0, 18.5)], 1.4);
        }
        I::Speaker => {
            g.rline(&[(4.0, 9.5), (8.0, 9.5), (12.5, 5.5), (12.5, 18.5), (8.0, 14.5), (4.0, 14.5), (4.0, 9.5)], 0.9);
            g.curve((15.5, 9.5), (17.2, 11.0), (17.2, 13.0), (15.5, 14.5));
            g.curve((18.0, 7.2), (20.5, 10.0), (20.5, 14.0), (18.0, 16.8));
        }
        I::Translate => {
            // Two overlapping language badges: "文" glyph + clean "A" triangle badge
            g.line(&[(4.0, 6.0), (13.0, 6.0)]);
            g.line(&[(8.5, 3.8), (8.5, 6.0)]);
            g.curve((11.5, 6.0), (10.5, 10.5), (7.5, 13.0), (4.2, 14.2));
            g.curve((6.2, 8.2), (7.8, 10.8), (10.2, 12.6), (12.8, 13.6));
            g.rline(&[(12.5, 20.0), (16.5, 10.0), (20.5, 20.0)], 0.8);
            g.line(&[(14.0, 16.8), (19.0, 16.8)]);
        }
        I::Airplane => {
            // Crisp single-contour diagonal takeoff aircraft (Dooicons Stroke style: no crossing lines)
            g.rpoly(
                &[
                    (20.4, 3.6),
                    (15.2, 5.2),
                    (6.2, 3.8),
                    (4.4, 5.6),
                    (11.6, 9.8),
                    (7.8, 13.6),
                    (4.2, 12.8),
                    (3.2, 14.2),
                    (6.6, 17.4),
                    (9.8, 20.8),
                    (11.2, 19.8),
                    (10.4, 16.2),
                    (14.2, 12.4),
                    (18.4, 19.6),
                    (20.2, 17.8),
                    (18.8, 8.8),
                ],
                0.7,
            );
        }
        I::Rocket => {
            // Smooth vertical rocket contour + separate round porthole + clean detached fins
            g.curve((12.0, 3.0), (16.4, 6.0), (16.8, 11.4), (14.6, 16.0));
            g.curve((12.0, 3.0), (7.6, 6.0), (7.2, 11.4), (9.4, 16.0));
            g.line(&[(9.4, 16.0), (14.6, 16.0)]);
            g.circle(12.0, 9.6, 1.9);
            g.rline(&[(8.0, 12.6), (4.2, 15.2), (5.0, 17.8), (8.8, 16.0)], 0.9);
            g.rline(&[(16.0, 12.6), (19.8, 15.2), (19.0, 17.8), (15.2, 16.0)], 0.9);
            g.curve((10.2, 18.2), (11.2, 21.2), (12.8, 21.2), (13.8, 18.2));
        }
        I::SparkleWand => {
            // Crisp diagonal wand + rounded 4-point star sparkle
            g.rline(&[(4.2, 19.8), (13.2, 10.8)], 0.8);
            g.line(&[(10.6, 13.4), (11.8, 14.6)]);
            g.rpoly(
                &[
                    (17.0, 3.2),
                    (18.2, 6.8),
                    (21.4, 8.0),
                    (18.2, 9.2),
                    (17.0, 12.8),
                    (15.8, 9.2),
                    (12.6, 8.0),
                    (15.8, 6.8),
                ],
                0.4,
            );
            g.disc(8.5, 6.0, 1.0);
        }
        I::Coffee => {
            g.rrect(4.2, 9.8, 11.6, 8.4, 2.8);
            g.curve((15.8, 11.4), (20.2, 11.4), (20.2, 15.8), (15.8, 15.8));
            g.line(&[(4.0, 20.6), (16.4, 20.6)]);
            g.curve((8.0, 7.2), (7.0, 5.4), (9.0, 4.6), (8.2, 3.2));
            g.curve((12.2, 7.2), (11.2, 5.4), (13.2, 4.6), (12.4, 3.2));
        }
        I::Compass => {
            g.circle(12.0, 12.0, 8.8);
            g.rpoly(&[(15.8, 8.2), (13.4, 13.4), (8.2, 15.8), (10.6, 10.6)], 0.8);
            g.disc(12.0, 12.0, 0.9);
        }
        I::Globe => {
            g.circle(12.0, 12.0, 8.8);
            g.line(&[(3.4, 12.0), (20.6, 12.0)]);
            g.curve((12.0, 3.2), (7.2, 8.2), (7.2, 15.8), (12.0, 20.8));
            g.curve((12.0, 3.2), (16.8, 8.2), (16.8, 15.8), (12.0, 20.8));
        }
        I::GraphNetwork => {
            // Edges stop strictly at node circle rims so zero strokes pass inside circles
            g.circle(5.8, 6.8, 2.3);
            g.circle(18.2, 6.8, 2.3);
            g.circle(12.0, 17.6, 2.5);
            g.line(&[(8.1, 6.8), (15.9, 6.8)]);
            g.line(&[(7.0, 8.8), (10.8, 15.4)]);
            g.line(&[(17.0, 8.8), (13.2, 15.4)]);
        }
        I::DatabaseGrid => {
            g.rrect(3.5, 4.4, 17.0, 15.2, 2.8);
            g.line(&[(3.5, 9.6), (20.5, 9.6)]);
            g.line(&[(3.5, 14.6), (20.5, 14.6)]);
            g.line(&[(9.8, 9.6), (9.8, 19.6)]);
        }
        I::InfiniteCanvas => {
            g.rrect(3.5, 4.4, 17.0, 15.2, 2.8);
            g.rrect(5.8, 7.2, 4.8, 3.8, 1.3);
            g.rrect(13.4, 13.0, 4.8, 3.8, 1.3);
            g.curve((10.6, 9.1), (12.8, 9.1), (11.2, 14.9), (13.4, 14.9));
        }
        I::Terminal => {
            g.rrect(3.5, 4.8, 17.0, 14.4, 2.8);
            g.rline(&[(6.8, 9.4), (10.0, 12.0), (6.8, 14.6)], 0.9);
            g.line(&[(12.4, 14.6), (17.2, 14.6)]);
        }
        I::Lightbulb => {
            g.curve((9.0, 14.2), (6.4, 11.6), (7.2, 4.0), (12.0, 4.0));
            g.curve((12.0, 4.0), (16.8, 4.0), (17.6, 11.6), (15.0, 14.2));
            g.line(&[(9.2, 17.0), (14.8, 17.0)]);
            g.line(&[(10.2, 20.0), (13.8, 20.0)]);
        }
        I::Flame => {
            g.curve((12.0, 3.4), (17.6, 8.2), (18.4, 14.8), (14.6, 19.4));
            g.curve((14.6, 19.4), (11.6, 20.8), (7.2, 19.4), (6.2, 14.8));
            g.curve((6.2, 14.8), (5.8, 10.6), (9.4, 7.4), (12.0, 3.4));
            g.curve((12.0, 11.6), (14.2, 13.8), (13.6, 17.0), (11.8, 17.6));
        }
        I::MusicNote => {
            g.rline(&[(9.0, 16.4), (9.0, 5.8), (18.6, 4.2), (18.6, 14.8)], 1.0);
            g.line(&[(9.0, 9.0), (18.6, 7.4)]);
            g.circle(6.8, 16.8, 2.2);
            g.circle(16.4, 15.2, 2.2);
        }
        I::Headphones => {
            g.arc(12.0, 13.0, 8.2, 180.0, 360.0);
            g.rrect(3.8, 12.6, 3.8, 6.8, 1.8);
            g.rrect(16.4, 12.6, 3.8, 6.8, 1.8);
        }
        I::PaletteFun => {
            g.curve((12.0, 3.8), (19.6, 3.8), (20.4, 11.6), (16.6, 14.2));
            g.curve((16.6, 14.2), (14.0, 15.0), (15.0, 19.6), (11.4, 20.2));
            g.curve((11.4, 20.2), (4.0, 19.6), (4.0, 4.2), (12.0, 3.8));
            g.disc(8.0, 9.2, 1.15);
            g.disc(12.2, 7.6, 1.15);
            g.disc(15.8, 10.2, 1.15);
        }
        I::Ticket => {
            g.rpoly(
                &[
                    (3.6, 6.4),
                    (20.4, 6.4),
                    (20.4, 10.2),
                    (18.2, 12.0),
                    (20.4, 13.8),
                    (20.4, 17.6),
                    (3.6, 17.6),
                    (3.6, 13.8),
                    (5.8, 12.0),
                    (3.6, 10.2),
                ],
                1.2,
            );
            g.line(&[(14.4, 8.2), (14.4, 10.4)]);
            g.line(&[(14.4, 13.6), (14.4, 15.8)]);
        }
        I::Seat => {
            g.rline(&[(6.8, 4.2), (9.8, 4.2), (11.6, 13.8), (18.4, 13.8), (18.4, 16.8), (8.2, 16.8), (6.8, 4.2)], 1.4);
            g.line(&[(13.2, 16.8), (13.2, 20.0)]);
            g.line(&[(9.2, 20.0), (17.2, 20.0)]);
        }
        I::Trophy => {
            g.rpoly(&[(6.8, 4.4), (17.2, 4.4), (16.0, 12.0), (12.0, 14.4), (8.0, 12.0)], 1.4);
            g.curve((6.8, 6.2), (3.8, 6.2), (4.0, 10.6), (7.4, 10.6));
            g.curve((17.2, 6.2), (20.2, 6.2), (20.0, 10.6), (16.6, 10.6));
            g.line(&[(12.0, 14.4), (12.0, 19.4)]);
            g.line(&[(8.0, 19.6), (16.0, 19.6)]);
        }
        I::Magnet => {
            g.curve((5.8, 9.4), (5.8, 19.8), (18.2, 19.8), (18.2, 9.4));
            g.rline(&[(5.8, 9.4), (5.8, 4.8), (9.4, 4.8), (9.4, 9.4)], 0.9);
            g.rline(&[(14.6, 9.4), (14.6, 4.8), (18.2, 4.8), (18.2, 9.4)], 0.9);
            g.curve((9.4, 9.4), (9.4, 16.0), (14.6, 16.0), (14.6, 9.4));
        }
        I::Rainbow => {
            g.arc(12.0, 17.2, 8.6, 180.0, 360.0);
            g.arc(12.0, 17.2, 5.6, 180.0, 360.0);
            g.arc(12.0, 17.2, 2.6, 180.0, 360.0);
        }
        I::Accessories => {
            // Wrench (only drawn if the NoteSys pack were unavailable).
            g.arc(9.0, 9.0, 4.6, 200.0, 430.0);
            g.line(&[(12.2, 12.2), (19.4, 19.4)]);
        }
    }
}
