//! Paper template geometry: the one place that knows what ruled paper, a calendar or a guitar tab
//! looks like.
//!
//! Every renderer (the canvas, the PDF exporter, the SVG exporter, thumbnails and the template
//! picker) draws the same [`Prim`] list, so a template can never look different in the app and in
//! an export. All coordinates are millimetres from the page's top-left corner and every primitive
//! is kept inside the page, in any paper size and either orientation.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use super::document::PaperTemplate;

/// One drawable element of a template.
#[derive(Debug, Clone, PartialEq)]
pub enum Prim {
    /// A straight line. `heavy` lines (margins, column borders) use the stronger template colour.
    Line { a: (f32, f32), b: (f32, f32), heavy: bool },
    /// A filled dot of radius `r` mm.
    Dot { p: (f32, f32), r: f32 },
    /// A rectangle outline, `min` to `max`.
    Rect { min: (f32, f32), max: (f32, f32), heavy: bool },
    /// Label text with its left-baseline-ish anchor at `p` (left, vertically centred), `size` mm tall.
    Text { p: (f32, f32), s: String, size: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateCategory {
    Essentials,
    WritingPapers,
    Planner,
    Music,
    MoreTemplates,
    Trackers,
    Whiteboard,
    Math,
    Languages,
}

impl TemplateCategory {
    pub const ALL: [TemplateCategory; 9] = [Self::Essentials, Self::WritingPapers, Self::Planner, Self::Trackers, Self::Whiteboard, Self::Math, Self::Languages, Self::Music, Self::MoreTemplates];

    pub fn label(self) -> &'static str {
        match self {
            Self::Essentials => "Essentials",
            Self::WritingPapers => "Writing Papers",
            Self::Planner => "Planner",
            Self::Music => "Music",
            Self::MoreTemplates => "More templates",
            Self::Trackers => "Trackers & Journals",
            Self::Whiteboard => "Whiteboard Frameworks",
            Self::Math => "Graphs & Math",
            Self::Languages => "Handwriting & Languages",
        }
    }
}

#[path = "templates_extra.rs"]
mod extra;

struct G {
    w: f32,
    h: f32,
    out: Vec<Prim>,
}

impl G {
    fn new(w: f32, h: f32) -> Self {
        Self { w, h, out: Vec::new() }
    }
    fn line(&mut self, a: (f32, f32), b: (f32, f32), heavy: bool) {
        self.out.push(Prim::Line { a, b, heavy });
    }
    fn hline(&mut self, y: f32, x0: f32, x1: f32, heavy: bool) {
        self.line((x0, y), (x1, y), heavy);
    }
    fn vline(&mut self, x: f32, y0: f32, y1: f32, heavy: bool) {
        self.line((x, y0), (x, y1), heavy);
    }
    fn rect(&mut self, min: (f32, f32), max: (f32, f32), heavy: bool) {
        self.out.push(Prim::Rect { min, max, heavy });
    }
    fn text(&mut self, p: (f32, f32), s: &str, size: f32) {
        self.out.push(Prim::Text { p, s: s.to_owned(), size });
    }
    fn dot(&mut self, p: (f32, f32), r: f32) {
        self.out.push(Prim::Dot { p, r });
    }
    /// Horizontal rules from `y0` while `y <= y1`, every `step`.
    fn rules(&mut self, y0: f32, y1: f32, step: f32, x0: f32, x1: f32) {
        let mut y = y0;
        while y <= y1 + 1e-3 {
            self.hline(y, x0, x1, false);
            y += step;
        }
    }
    fn dots(&mut self, step: f32) {
        let mut y = step;
        while y < self.h - 0.5 {
            let mut x = step;
            while x < self.w - 0.5 {
                self.dot((x, y), 0.35);
                x += step;
            }
            y += step;
        }
    }
    /// A staff of `n` lines `gap` mm apart starting at `y`; returns its bottom y.
    fn staff(&mut self, y: f32, n: usize, gap: f32, x0: f32, x1: f32) -> f32 {
        for i in 0..n {
            self.hline(y + i as f32 * gap, x0, x1, false);
        }
        y + (n - 1) as f32 * gap
    }
}

/// Clip the segment `a`-`b` to `[0, w] x [0, h]` (Liang-Barsky). `None` when nothing is inside.
pub fn clip_segment(a: (f32, f32), b: (f32, f32), w: f32, h: f32) -> Option<((f32, f32), (f32, f32))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0_f32, 1.0_f32);
    for (p, q) in [(-dx, a.0), (dx, w - a.0), (-dy, a.1), (dy, h - a.1)] {
        if p.abs() < 1e-9 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 > t1 {
                return None;
            }
        }
    }
    Some(((a.0 + t0 * dx, a.1 + t0 * dy), (a.0 + t1 * dx, a.1 + t1 * dy)))
}

/// Lines of a family with direction `deg` (from the x axis, y down), perpendicular spacing
/// `step`, clipped to the page.
fn line_family(g: &mut G, deg: f32, step: f32) {
    let th = deg.to_radians();
    let (dir, n) = ((th.cos(), th.sin()), (-th.sin(), th.cos()));
    let corners = [(0.0, 0.0), (g.w, 0.0), (0.0, g.h), (g.w, g.h)];
    let offs: Vec<f32> = corners.iter().map(|c| c.0 * n.0 + c.1 * n.1).collect();
    let (lo, hi) = (offs.iter().cloned().fold(f32::MAX, f32::min), offs.iter().cloned().fold(f32::MIN, f32::max));
    let reach = (g.w + g.h) * 2.0;
    let mut k = (lo / step).ceil();
    while k * step <= hi {
        let c = k * step;
        let mid = (n.0 * c, n.1 * c);
        let a = (mid.0 - dir.0 * reach, mid.1 - dir.1 * reach);
        let b = (mid.0 + dir.0 * reach, mid.1 + dir.1 * reach);
        if let Some((p, q)) = clip_segment(a, b, g.w, g.h)
            && (p.0 - q.0).hypot(p.1 - q.1) > 0.5
        {
            g.line(p, q, false);
        }
        k += 1.0;
    }
}

fn key(p: (f32, f32)) -> (i32, i32) {
    ((p.0 * 100.0).round() as i32, (p.1 * 100.0).round() as i32)
}

fn draw_grid_mm(g: &mut G, margin: f32, step: f32, major_every: usize, border: bool) {
    let x0 = margin;
    let y0 = margin;
    let x1 = g.w - margin;
    let y1 = g.h - margin;
    if border {
        g.rect((x0, y0), (x1, y1), true);
    }
    let mut ix = 1usize;
    let mut x = x0 + step;
    while x < x1 - 0.1 {
        let heavy = major_every > 0 && ix.is_multiple_of(major_every);
        g.vline(x, y0, y1, heavy);
        ix += 1;
        x = x0 + ix as f32 * step;
    }
    let mut iy = 1usize;
    let mut y = y0 + step;
    while y < y1 - 0.1 {
        let heavy = major_every > 0 && iy.is_multiple_of(major_every);
        g.hline(y, x0, x1, heavy);
        iy += 1;
        y = y0 + iy as f32 * step;
    }
}

fn draw_hex_grid(g: &mut G, s: f32) {
    let (cw, rh) = (3.0_f32.sqrt() * s, 1.5 * s);
    let margin = 6.0_f32.min((g.w * 0.05).max(3.0));
    let mut seen: HashSet<((i32, i32), (i32, i32))> = HashSet::new();
    let mut row = 0;
    loop {
        let cy = margin + s + row as f32 * rh;
        if cy + s > g.h - margin {
            break;
        }
        let off = if row % 2 == 1 { cw * 0.5 } else { 0.0 };
        let mut col = 0;
        loop {
            let cx = margin + cw * 0.5 + off + col as f32 * cw;
            if cx + cw * 0.5 > g.w - margin {
                break;
            }
            let v: Vec<(f32, f32)> = (0..6)
                .map(|i| {
                    let a = (60.0 * i as f32 - 90.0).to_radians();
                    (cx + s * a.cos(), cy + s * a.sin())
                })
                .collect();
            for i in 0..6 {
                let (p, q) = (v[i], v[(i + 1) % 6]);
                let k = if key(p) <= key(q) { (key(p), key(q)) } else { (key(q), key(p)) };
                if seen.insert(k) {
                    g.line(p, q, false);
                }
            }
            col += 1;
        }
        row += 1;
    }
}

/// Build the geometry of `t` for a page of `w` x `h` mm.
pub fn build(t: PaperTemplate, w: f32, h: f32) -> Vec<Prim> {
    use PaperTemplate as T;
    let mut g = G::new(w, h);
    match t {
        T::Blank => {}
        T::RuledNarrow | T::RuledWide => {
            let step = t.line_spacing_mm();
            g.rules(24.0, h - 12.0, step, 10.0, w - 10.0);
            g.vline(28.0, 0.0, h, true);
        }
        T::RuledMedium => {
            g.rules(20.0, h - 10.0, 7.0, 8.0, w - 8.0);
            g.hline(20.0, 8.0, w - 8.0, true);
            g.vline(22.0, 0.0, h, true);
        }
        T::RuledMini => {
            g.rules(18.0, h - 8.0, 5.0, 8.0, w - 8.0);
            g.vline(19.0, 0.0, h, true);
        }
        T::GreggRuled => {
            g.hline(20.0, 8.0, w - 8.0, true);
            g.rules(20.0, h - 10.0, 8.5, 8.0, w - 8.0);
            g.vline(w * 0.5, 12.0, h - 10.0, true);
        }
        T::PitmanRuled => {
            g.hline(18.0, 8.0, w - 8.0, true);
            g.rules(18.0, h - 10.0, 8.0, 8.0, w - 8.0);
            g.vline(w / 3.0, 12.0, h - 10.0, true);
            g.vline(w * 2.0 / 3.0, 12.0, h - 10.0, true);
        }
        T::Grid => {
            draw_grid_mm(&mut g, 0.0, 5.0, 0, false);
        }
        T::EngineeringGrid => {
            let m = 10.0;
            g.hline(m + 10.0, m, w - m, true);
            g.rect((m, m), (w - m, h - m), true);
            let y0 = m + 10.0;
            let mut ix = 1usize;
            let mut x = m + 5.0;
            while x < w - m - 0.1 {
                g.vline(x, y0, h - m, ix.is_multiple_of(5));
                ix += 1;
                x = m + ix as f32 * 5.0;
            }
            let mut iy = 1usize;
            let mut y = y0 + 5.0;
            while y < h - m - 0.1 {
                g.hline(y, m, w - m, iy.is_multiple_of(5));
                iy += 1;
                y = y0 + iy as f32 * 5.0;
            }
        }
        T::Graph1mm => draw_grid_mm(&mut g, 10.0, 1.0, 10, true),
        T::Graph5mm => draw_grid_mm(&mut g, 8.0, 5.0, 5, true),
        T::Graph10mm => draw_grid_mm(&mut g, 8.0, 10.0, 5, true),
        T::GraphEighthIn => draw_grid_mm(&mut g, 8.0, 3.175, 8, true),
        T::GraphQuarterIn => draw_grid_mm(&mut g, 8.0, 6.35, 4, true),
        T::Dotted => g.dots(6.0),
        T::DottedFive => g.dots(5.0),
        T::DottedSeven => g.dots(7.0),
        T::Dotted10mm => {
            let mut y = 10.0;
            while y < h - 0.6 {
                let mut x = 10.0;
                while x < w - 0.6 {
                    g.dot((x, y), 0.52);
                    x += 10.0;
                }
                y += 10.0;
            }
        }
        T::Isometric => {
            let d = 6.0;
            line_family(&mut g, 90.0, d);
            line_family(&mut g, 30.0, d);
            line_family(&mut g, 150.0, d);
        }
        T::IsometricDotted => {
            let d = 6.0_f32;
            let dy = d * 0.8660254;
            let mut row = 0usize;
            let mut y = d;
            while y < h - 0.6 {
                let off = if row % 2 == 1 { d * 0.5 } else { 0.0 };
                let mut x = d + off;
                while x < w - 0.6 {
                    g.dot((x, y), 0.48);
                    x += d;
                }
                row += 1;
                y = d + row as f32 * dy;
            }
        }
        T::Hexagonal => draw_hex_grid(&mut g, 7.0),
        T::HexEighthIn => draw_hex_grid(&mut g, 3.175),
        T::HexQuarterIn => draw_hex_grid(&mut g, 6.35),
        T::HexHalfIn => draw_hex_grid(&mut g, 12.7),
        T::HexOneIn => draw_hex_grid(&mut g, 25.4),
        T::LegalPad => {
            g.hline(26.0, 0.0, w, true);
            g.rules(34.0, h - 12.0, 8.7, 0.0, w);
            g.vline(24.0, 0.0, h, true);
            g.vline(26.0, 0.0, h, true);
        }
        T::Cornell => {
            let (cue_x, sum_y) = (w * 0.28, h * 0.80);
            g.rules(28.0, sum_y, 8.0, cue_x + 4.0, w - 10.0);
            g.hline(22.0, 0.0, w, true);
            g.vline(cue_x, 22.0, sum_y, true);
            g.hline(sum_y, 0.0, w, true);
            g.text((8.0, 15.0), "TOPIC / DATE", 3.5);
            g.text((8.0, 28.0), "CUES", 3.5);
            g.text((8.0, sum_y + 6.0), "SUMMARY", 3.5);
        }
        T::TwoColumn => {
            let mid = w * 0.5;
            g.hline(24.0, 0.0, w, true);
            g.vline(mid, 24.0, h - 10.0, true);
            g.rules(32.0, h - 12.0, 8.0, 10.0, mid - 5.0);
            g.rules(32.0, h - 12.0, 8.0, mid + 5.0, w - 10.0);
            g.text((10.0, 15.0), "LECTURE / DATE", 3.5);
            g.text((mid + 5.0, 29.0), "NOTES", 3.0);
            g.text((10.0, 29.0), "TERMS", 3.0);
        }
        T::FlashcardGrid => {
            let (cols, rows, gap, m) = (2, 5, 5.0, 10.0);
            let cw = (w - 2.0 * m - gap * (cols as f32 - 1.0)) / cols as f32;
            let ch = (h - 2.0 * m - gap * (rows as f32 - 1.0)) / rows as f32;
            for r in 0..rows {
                for c in 0..cols {
                    let (x, y) = (m + c as f32 * (cw + gap), m + r as f32 * (ch + gap));
                    g.rect((x, y), (x + cw, y + ch), true);
                    g.hline(y + ch * 0.5, x + 4.0, x + cw - 4.0, false);
                    g.text((x + 3.0, y + 5.0), "Q", 3.0);
                    g.text((x + 3.0, y + ch * 0.5 + 5.0), "A", 3.0);
                }
            }
        }
        T::WeeklyPlanner => {
            let days = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
            let (top, row_h) = (20.0, (h - 20.0 - 14.0) / 7.0);
            for (i, day) in days.iter().enumerate() {
                let y = top + i as f32 * row_h;
                g.hline(y, 12.0, w - 12.0, true);
                g.text((16.0, y + 6.0), day, 3.6);
            }
            g.hline(top + 7.0 * row_h, 12.0, w - 12.0, true);
            g.vline(40.0, top, h - 14.0, true);
        }
        T::DailyTimeBlock => {
            g.text((10.0, 12.0), "DATE", 3.5);
            g.hline(18.0, 10.0, w - 10.0, true);
            g.rect((10.0, 22.0), (w - 10.0, 52.0), true);
            g.text((13.0, 27.0), "TOP PRIORITIES", 3.0);
            let (top, bottom) = (58.0, h - 12.0);
            let hours = ((bottom - top) / 9.0).floor().max(1.0) as usize;
            for i in 0..=hours {
                let y = top + i as f32 * 9.0;
                g.hline(y, 10.0, w - 10.0, i == 0 || i == hours);
                if i < hours {
                    g.text((12.0, y + 4.5), &format!("{:02}:00", 6 + i), 3.0);
                }
            }
            g.vline(28.0, top, top + hours as f32 * 9.0, true);
        }
        T::MonthlyCalendar => {
            let (m, top) = (8.0, 34.0);
            let (cw, ch) = ((w - 2.0 * m) / 7.0, (h - top - m) / 6.0);
            g.text((m, 16.0), "MONTH / YEAR", 5.0);
            for (i, d) in ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"].iter().enumerate() {
                g.text((m + i as f32 * cw + 2.0, top - 4.0), d, 3.0);
            }
            g.rect((m, top), (w - m, top + 6.0 * ch), true);
            for c in 1..7 {
                g.vline(m + c as f32 * cw, top, top + 6.0 * ch, false);
            }
            for r in 1..6 {
                g.hline(top + r as f32 * ch, m, w - m, false);
            }
        }
        T::HabitTracker => {
            let (m, top, label_w) = (10.0, 30.0, (w * 0.28).max(30.0));
            let days = 31usize;
            let cw = (w - 2.0 * m - label_w) / days as f32;
            let rows = 12usize;
            let rh = ((h - top - m) / rows as f32).min(12.0);
            g.text((m, 14.0), "HABIT TRACKER", 5.0);
            g.rect((m, top), (w - m, top + rows as f32 * rh), true);
            g.vline(m + label_w, top, top + rows as f32 * rh, true);
            for d in 1..days {
                g.vline(m + label_w + d as f32 * cw, top, top + rows as f32 * rh, false);
            }
            for r in 1..rows {
                g.hline(top + r as f32 * rh, m, w - m, false);
            }
            for d in 0..days {
                if d % 5 == 0 || d == days - 1 {
                    g.text((m + label_w + d as f32 * cw + 0.3, top - 3.0), &format!("{}", d + 1), 2.2);
                }
            }
        }
        T::Kanban => {
            let (m, gap, top) = (10.0, 6.0, 30.0);
            let cw = (w - 2.0 * m - 2.0 * gap) / 3.0;
            g.text((m, 15.0), "PROJECT", 5.0);
            for (i, name) in ["TO DO", "DOING", "DONE"].iter().enumerate() {
                let x = m + i as f32 * (cw + gap);
                g.rect((x, top), (x + cw, h - m), true);
                g.hline(top + 10.0, x, x + cw, true);
                g.text((x + 3.0, top + 5.0), name, 3.6);
            }
        }
        T::Ledger => {
            let m = 10.0;
            let cols = [0.0, 0.14, 0.52, 0.68, 0.84, 1.0];
            let names = ["DATE", "DESCRIPTION", "DEBIT", "CREDIT", "BALANCE"];
            let inner = w - 2.0 * m;
            g.text((m, 14.0), "LEDGER", 5.0);
            g.rect((m, 24.0), (w - m, h - m), true);
            g.hline(34.0, m, w - m, true);
            for (i, c) in cols.iter().enumerate() {
                if i > 0 && i < cols.len() - 1 {
                    g.vline(m + c * inner, 24.0, h - m, true);
                }
                if i < names.len() {
                    g.text((m + c * inner + 2.0, 29.0), names[i], 3.0);
                }
            }
            g.rules(41.0, h - m - 1.0, 7.0, m, w - m);
        }
        T::MusicStaff => {
            let mut y = 22.0;
            while y + 10.0 < h - 14.0 {
                g.staff(y, 5, 2.2, 16.0, w - 16.0);
                y += 22.0;
            }
        }
        T::GrandStaff => {
            let (x0, x1) = (16.0, w - 16.0);
            let mut y = 20.0;
            while y + 36.0 < h - 12.0 {
                let top_end = g.staff(y, 5, 2.0, x0, x1);
                let bass_start = top_end + 12.0;
                let bass_end = g.staff(bass_start, 5, 2.0, x0, x1);
                g.vline(x0, y, bass_end, true);
                g.vline(x1, y, bass_end, false);
                y += 48.0;
            }
        }
        T::GuitarTab => {
            let (x0, x1) = (22.0, w - 12.0);
            let mut y = 24.0;
            while y + 14.0 < h - 12.0 {
                let end = g.staff(y, 6, 2.6, x0, x1);
                g.vline(x0, y, end, true);
                g.vline(x1, y, end, false);
                g.text((10.0, y + 6.5), "TAB", 4.0);
                y += 24.0;
            }
        }
        T::GuitarScore => {
            let (x0, x1) = (22.0, w - 12.0);
            let mut y = 20.0;
            while y + 40.0 < h - 12.0 {
                let staff_end = g.staff(y, 5, 2.0, x0, x1);
                let tab_start = staff_end + 9.0;
                let tab_end = g.staff(tab_start, 6, 2.4, x0, x1);
                g.vline(x0, y, tab_end, true);
                g.text((10.0, tab_start + 6.0), "TAB", 3.5);
                y += 46.0;
            }
        }
        T::Storyboard => {
            let (cols, rows, gap, m) = (2, 3, 8.0, 10.0);
            let cw = (w - 2.0 * m - gap) / cols as f32;
            let fh = (cw * 9.0 / 16.0).min((h - 2.0 * m - gap * 2.0) / rows as f32 - 14.0).max(10.0);
            let block = fh + 14.0;
            for r in 0..rows {
                for c in 0..cols {
                    let (x, y) = (m + c as f32 * (cw + gap), m + r as f32 * (block + gap));
                    if y + block > h - 4.0 {
                        continue;
                    }
                    g.rect((x, y), (x + cw, y + fh), true);
                    g.hline(y + fh + 5.0, x, x + cw, false);
                    g.hline(y + fh + 10.0, x, x + cw, false);
                }
            }
        }
        T::SingleColumnMix => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let mid = h * 0.45;
            g.hline(mid, m, w - m, true);
            g.rules(mid + 7.5, h - m, 7.5, m, w - m);
        }
        T::SingleColumn => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let y0 = m + 6.0;
            let y1 = h - m;
            g.vline(m, y0, y1, false);
            g.vline(w - m, y0, y1, false);
            g.rules(y0, y1, 8.0, m, w - m);
        }
        T::ThreeColumn => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let top = (h * 0.10).clamp(8.0, 20.0);
            let inner_w = w - 2.0 * m;
            let x1 = m + inner_w / 3.0;
            let x2 = m + inner_w * 2.0 / 3.0;
            g.hline(top, m, w - m, true);
            g.vline(x1, top, h - m, true);
            g.vline(x2, top, h - m, true);
            g.rules(top + 7.5, h - m, 7.5, m, w - m);
        }
        T::Todos => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let top = (h * 0.10).clamp(8.0, 20.0);
            let split = (m + 9.0).min(w - m - 10.0);
            g.text((m, (top - 3.0).max(3.5)), "TO-DO", 3.5);
            g.hline(top, m, w - m, true);
            g.vline(split, top, h - m, true);
            let mut y = top + 8.5;
            while y <= h - m + 1e-3 {
                g.hline(y, m, w - m, false);
                let bx = m + ((split - m) - 3.6) * 0.5;
                let by = y - 5.8;
                if by > top + 0.5 {
                    g.rect((bx, by), (bx + 3.6, by + 3.6), false);
                }
                y += 8.5;
            }
        }
        T::MeetingAgenda => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let top = (h * 0.10).clamp(8.0, 20.0);
            let split_x = m + (w - 2.0 * m) * 0.34;
            g.text((m, (top - 3.0).max(3.5)), "MEETING AGENDA", 3.2);
            g.hline(top, m, w - m, true);
            g.vline(split_x, top, h - m, true);
            g.rules(top + 8.0, h - m, 8.0, m, w - m);
        }
        T::ProductLaunchPlan => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let top = (h * 0.10).clamp(8.0, 20.0);
            g.text((m, (top - 3.0).max(3.5)), "PRODUCT LAUNCH PLAN", 3.2);
            g.hline(top, m, w - m, true);
            // Goal band, then four phase columns, then a milestone checklist.
            let goal_b = top + 16.0;
            g.rect((m, top + 3.0), (w - m, goal_b), false);
            g.text((m + 2.0, top + 7.5), "GOAL", 2.8);
            let cols_top = goal_b + 4.0;
            let cols_bot = cols_top + (h - cols_top - m) * 0.55;
            let cw = (w - 2.0 * m) / 4.0;
            for (i, name) in ["PLAN", "BUILD", "LAUNCH", "REVIEW"].iter().enumerate() {
                let x = m + cw * i as f32;
                g.rect((x, cols_top), (x + cw, cols_bot), false);
                g.text((x + 1.5, cols_top + 4.0), name, 2.6);
                g.rules(cols_top + 9.0, cols_bot - 1.0, 8.0, x + 1.0, x + cw - 1.0);
            }
            g.text((m, cols_bot + 6.0), "MILESTONES", 2.8);
            let mut y = cols_bot + 13.0;
            while y <= h - m + 1e-3 {
                g.hline(y, m, w - m, false);
                g.rect((m, y - 5.6), (m + 3.6, y - 2.0), false);
                y += 8.0;
            }
        }
        T::DailyActionItems => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let top = (h * 0.10).clamp(8.0, 20.0);
            g.text((m, (top - 3.0).max(3.5)), "DAILY ACTION ITEMS", 3.2);
            g.text((w - m - 28.0, (top - 3.0).max(3.5)), "DATE", 2.6);
            g.hline(top, m, w - m, true);
            g.text((m, top + 7.0), "TOP 3", 2.8);
            for i in 0..3 {
                let y = top + 14.0 + i as f32 * 9.0;
                g.rect((m, y - 5.4), (m + 4.0, y - 1.4), false);
                g.hline(y, m + 7.0, w - m, false);
            }
            let list_top = top + 14.0 + 3.0 * 9.0 + 6.0;
            g.hline(list_top, m, w - m, true);
            g.text((m, list_top + 6.0), "TASKS", 2.8);
            let mut y = list_top + 14.0;
            let notes_h = (h - m - list_top) * 0.22;
            while y <= h - m - notes_h + 1e-3 {
                g.hline(y, m + 7.0, w - m, false);
                g.rect((m, y - 5.4), (m + 3.6, y - 1.8), false);
                y += 8.0;
            }
            g.hline(h - m - notes_h, m, w - m, true);
            g.text((m, h - m - notes_h + 5.5), "NOTES", 2.8);
        }
        T::SwotAnalysis => {
            let m = (w * 0.06).clamp(4.0, 14.0);
            let top = (h * 0.10).clamp(8.0, 20.0);
            let mid_x = w * 0.5;
            let mid_y = (top + (h - m)) * 0.5;
            g.hline(top, m, w - m, true);
            g.vline(mid_x, top, h - m, true);
            g.hline(mid_y, m, w - m, true);
            g.text((m + 2.0, top + 4.5), "S", 3.4);
            g.text((mid_x + 2.0, top + 4.5), "W", 3.4);
            g.text((m + 2.0, mid_y + 4.5), "O", 3.4);
            g.text((mid_x + 2.0, mid_y + 4.5), "T", 3.4);
            g.rules(top + 8.0, mid_y - 2.0, 8.0, m, w - m);
            g.rules(mid_y + 8.0, h - m, 8.0, m, w - m);
        }
        other => extra::build(other, &mut g),
    }
    g.out
}

type CacheKey = (PaperTemplate, i32, i32);

/// `build`, memoised: pages are redrawn every frame and some templates (hexagons) are not free.
pub fn geometry(t: PaperTemplate, w: f32, h: f32) -> Arc<Vec<Prim>> {
    static CACHE: Mutex<Option<HashMap<CacheKey, Arc<Vec<Prim>>>>> = Mutex::new(None);
    let key = (t, (w * 10.0).round() as i32, (h * 10.0).round() as i32);
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 64 {
        map.clear();
    }
    map.entry(key).or_insert_with(|| Arc::new(build(t, w, h))).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZES: [(f32, f32); 5] = [(210.0, 297.0), (297.0, 210.0), (215.9, 279.4), (148.0, 210.0), (279.4, 215.9)];

    fn bounds(p: &Prim) -> Vec<(f32, f32)> {
        match p {
            Prim::Line { a, b, .. } => vec![*a, *b],
            Prim::Dot { p, r } => vec![(p.0 - r, p.1 - r), (p.0 + r, p.1 + r)],
            Prim::Rect { min, max, .. } => vec![*min, *max],
            Prim::Text { p, size, .. } => vec![(p.0, p.1 - size * 0.5)],
        }
    }

    #[test]
    fn every_template_stays_inside_every_page_in_both_orientations() {
        for t in PaperTemplate::ALL {
            for (w, h) in SIZES {
                for p in build(t, w, h) {
                    for (x, y) in bounds(&p) {
                        assert!(x >= -0.01 && y >= -0.01 && x <= w + 0.01 && y <= h + 0.01, "{t:?} {w}x{h}: {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn blank_is_empty_and_everything_else_draws() {
        for t in PaperTemplate::ALL {
            let n = build(t, 210.0, 297.0).len();
            assert_eq!(n == 0, t == PaperTemplate::Blank, "{t:?} has {n} primitives");
        }
    }

    #[test]
    fn no_two_templates_produce_the_same_drawing() {
        let all: Vec<(PaperTemplate, Vec<Prim>)> = PaperTemplate::ALL.iter().map(|t| (*t, build(*t, 210.0, 297.0))).collect();
        for (i, (a, ga)) in all.iter().enumerate() {
            for (b, gb) in &all[i + 1..] {
                assert!(ga != gb, "{a:?} and {b:?} are identical");
            }
        }
    }

    #[test]
    fn every_template_has_a_category_label_and_unique_name() {
        let mut names = HashSet::new();
        for t in PaperTemplate::ALL {
            assert!(names.insert(t.label()), "duplicate label {}", t.label());
            assert!(!t.details().is_empty());
            let _ = t.category();
        }
        // The brief's four groups are all populated.
        for c in TemplateCategory::ALL {
            assert!(PaperTemplate::ALL.iter().any(|t| t.category() == c), "{c:?} is empty");
        }
        assert!(PaperTemplate::ALL.len() >= 24, "the library covers the full list");
    }

    #[test]
    fn hexagons_share_edges_without_drawing_them_twice() {
        let g = build(PaperTemplate::Hexagonal, 210.0, 297.0);
        let mut seen = HashSet::new();
        for p in &g {
            if let Prim::Line { a, b, .. } = p {
                let k = if key(*a) <= key(*b) { (key(*a), key(*b)) } else { (key(*b), key(*a)) };
                assert!(seen.insert(k), "duplicate edge {a:?}-{b:?}");
            }
        }
        // Every edge is the 7 mm side.
        for p in &g {
            if let Prim::Line { a, b, .. } = p {
                let len = ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
                assert!((len - 7.0).abs() < 0.05, "edge length {len}");
            }
        }
        assert!(g.len() > 400);
    }

    #[test]
    fn isometric_paper_has_three_line_directions_at_sixty_degrees() {
        let g = build(PaperTemplate::Isometric, 210.0, 297.0);
        let mut dirs = HashSet::new();
        for p in &g {
            if let Prim::Line { a, b, .. } = p {
                let ang = ((b.1 - a.1).atan2(b.0 - a.0).to_degrees().rem_euclid(180.0)).round() as i32;
                dirs.insert(ang);
            }
        }
        assert_eq!(dirs, [30, 90, 150].into_iter().collect(), "{dirs:?}");
    }

    #[test]
    fn dotted_densities_follow_their_spacing() {
        let count = |t| build(t, 210.0, 297.0).iter().filter(|p| matches!(p, Prim::Dot { .. })).count();
        let (five, six, seven) = (count(PaperTemplate::DottedFive), count(PaperTemplate::Dotted), count(PaperTemplate::DottedSeven));
        assert!(five > six && six > seven, "{five} {six} {seven}");
    }

    #[test]
    fn music_and_tab_templates_have_the_right_line_counts() {
        let lines = |t: PaperTemplate| build(t, 210.0, 297.0).iter().filter(|p| matches!(p, Prim::Line { .. })).count();
        // Staves are five lines, tab staves six, so per-system counts are multiples of those.
        let g = build(PaperTemplate::GuitarTab, 210.0, 297.0);
        let horizontal = g.iter().filter(|p| matches!(p, Prim::Line { a, b, .. } if (a.1 - b.1).abs() < 1e-3)).count();
        assert_eq!(horizontal % 6, 0, "tab systems are six lines");
        let grand = build(PaperTemplate::GrandStaff, 210.0, 297.0);
        let h = grand.iter().filter(|p| matches!(p, Prim::Line { a, b, .. } if (a.1 - b.1).abs() < 1e-3)).count();
        assert_eq!(h % 10, 0, "a grand staff is two five-line staves");
        assert!(lines(PaperTemplate::GuitarScore) > lines(PaperTemplate::GuitarTab) / 2);
    }

    #[test]
    fn clipping_keeps_only_the_part_inside() {
        let c = clip_segment((-10.0, 5.0), (30.0, 5.0), 20.0, 10.0).unwrap();
        assert_eq!(c, ((0.0, 5.0), (20.0, 5.0)));
        assert!(clip_segment((-5.0, -5.0), (-1.0, 50.0), 20.0, 10.0).is_none());
        assert!(clip_segment((5.0, 20.0), (15.0, 20.0), 20.0, 10.0).is_none());
    }

    #[test]
    fn the_memoised_geometry_matches_a_fresh_build() {
        let a = geometry(PaperTemplate::Kanban, 210.0, 297.0);
        let b = geometry(PaperTemplate::Kanban, 210.0, 297.0);
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(*a, build(PaperTemplate::Kanban, 210.0, 297.0));
    }
}
