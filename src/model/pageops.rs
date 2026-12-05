//! Whole-page operations on the data: turning a page a quarter turn (its picture, ink and every
//! annotation together) and making a page out of a picture.
//!
//! A page keeps its *unrotated* size in `width_mm` / `height_mm` and a quarter-turn count in
//! `rotation_deg`; what the user sees is `effective_dimensions_mm`. The background (a PDF page or a
//! picture) is drawn turned by `rotation_deg`, and the annotations are stored in the turned page's
//! own coordinates, so turning a page moves them with it.

use super::document::{Page, PaperTemplate, PaperTheme};
use super::ink::{Aabb, RgbaColor};

/// Point (x, y) of a page `w` wide and `h` high after a clockwise quarter turn (the page becomes `h` wide).
fn cw(h: f32, x: f32, y: f32) -> (f32, f32) {
    (h - y, x)
}

fn aabb_cw(h: f32, a: &mut Aabb) {
    let (nx0, ny0) = cw(h, a.min_x, a.max_y);
    let (nx1, ny1) = cw(h, a.max_x, a.min_y);
    *a = Aabb { min_x: nx0.min(nx1), min_y: ny0.min(ny1), max_x: nx0.max(nx1), max_y: ny0.max(ny1) };
}

/// [x0, y0, x1, y1]
fn rect_cw(h: f32, r: &mut [f32; 4]) {
    let (a, b) = cw(h, r[0], r[3]);
    let (c, d) = cw(h, r[2], r[1]);
    *r = [a.min(c), b.min(d), a.max(c), b.max(d)];
}

/// A box given by its top-left corner and size, rotated about its centre by a further 90 degrees.
fn boxed_cw(h: f32, x: &mut f32, y: &mut f32, w: f32, hh: f32) {
    let (cx, cy) = cw(h, *x + w / 2.0, *y + hh / 2.0);
    *x = cx - w / 2.0;
    *y = cy - hh / 2.0;
}

impl Page {
    /// Turn the whole page a quarter turn clockwise: the picture, the ink and all annotations.
    pub fn rotate_cw(&mut self) {
        let (_, h) = self.effective_dimensions_mm();
        for s in &mut self.strokes {
            let pts: Vec<_> = s
                .samples
                .iter()
                .map(|p| {
                    let (x, y) = cw(h, p.x, p.y);
                    super::ink::StrokeSample { x, y, ..*p }
                })
                .collect();
            s.samples = std::sync::Arc::new(pts);
            s.recompute_aabb();
        }
        for sh in &mut self.shapes {
            for p in &mut sh.points {
                *p = cw(h, p.0, p.1);
            }
        }
        for t in &mut self.text_boxes {
            boxed_cw(h, &mut t.x, &mut t.y, t.width, t.height);
            t.rotation_deg = (t.rotation_deg + 90.0).rem_euclid(360.0);
        }
        for im in &mut self.images {
            boxed_cw(h, &mut im.x, &mut im.y, im.width, im.height);
            im.rotation_deg = (im.rotation_deg + 90.0).rem_euclid(360.0);
        }
        for n in &mut self.sticky_notes {
            // Notes have no angle: their rectangle turns, so its width and height swap.
            let (nx, ny) = cw(h, n.x, n.y + n.height);
            n.x = nx;
            n.y = ny;
            std::mem::swap(&mut n.width, &mut n.height);
        }
        for t in &mut self.tape_strips {
            for p in &mut t.points {
                *p = cw(h, p.0, p.1);
            }
        }
        for m in &mut self.math_results {
            aabb_cw(h, &mut m.bounds);
        }
        for r in &mut self.recognized_ink {
            aabb_cw(h, &mut r.bounds);
        }
        for o in &mut self.ocr_spans {
            aabb_cw(h, &mut o.bounds);
        }
        for t in &mut self.text_markups {
            for q in &mut t.quads_mm {
                rect_cw(h, q);
            }
        }
        for o in &mut self.pdf_text_overrides {
            rect_cw(h, &mut o.rect_mm);
        }
        for l in &mut self.hyperlinks {
            rect_cw(h, &mut l.rect_mm);
        }
        if !self.pdf_text_spans.is_empty() {
            let spans: Vec<_> = self.pdf_text_spans.iter().cloned().map(|mut s| {
                let (x, y) = cw(h, s.x_mm, s.y_mm);
                s.x_mm = x;
                s.y_mm = y;
                s
            }).collect();
            self.pdf_text_spans = std::sync::Arc::new(spans);
        }
        if !self.pdf_links.is_empty() {
            let links: Vec<_> = self.pdf_links.iter().cloned().map(|mut l| {
                aabb_cw(h, &mut l.rect);
                l
            }).collect();
            self.pdf_links = std::sync::Arc::new(links);
        }
        for v in &mut self.scale_viewports {
            rect_cw(h, &mut v.rect_mm);
        }
        for m in &mut self.measurements {
            for p in &mut m.points {
                *p = cw(h, p.0, p.1);
            }
            if let Some(a) = m.leader_anchor_mm.as_mut() {
                *a = cw(h, a.0, a.1);
            }
        }
        for r in &mut self.redactions {
            rect_cw(h, &mut r.rect_mm);
        }
        for w in &mut self.watermarks {
            w.rotation_deg += 90.0;
        }
        self.rotation_deg = (self.rotation_deg + 90) % 360;
        self.bump_ink();
        self.bump_shape();
    }

    /// Turn by `turns` clockwise quarter turns (3 = a quarter turn counter-clockwise).
    pub fn rotate_turns(&mut self, turns: u8) {
        for _ in 0..turns % 4 {
            self.rotate_cw();
        }
    }

    /// A page that is just the picture, edge to edge: no paper, no margins. The long side is the
    /// long side of an A4 sheet, so the page sits at a familiar size next to the others.
    pub fn image_page(asset_name: String, px_w: f32, px_h: f32) -> Page {
        let mut p = Page::new(super::document::PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let (w, h) = image_page_size_mm(px_w, px_h);
        p.width_mm = w;
        p.height_mm = h;
        p.background_asset = Some(asset_name);
        p.margin_fill = Some(RgbaColor::rgb(0, 0, 0));
        p
    }
}

/// The page size for a picture of `px_w` x `px_h`: aspect kept, long side 297 mm.
pub fn image_page_size_mm(px_w: f32, px_h: f32) -> (f32, f32) {
    let (w, h) = (px_w.max(1.0), px_h.max(1.0));
    let k = 297.0 / w.max(h);
    ((w * k).max(20.0), (h * k).max(20.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, Stroke, StrokeSample, TextBox};

    fn page() -> Page {
        let mut p = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let s: Vec<_> = [(10.0, 20.0), (30.0, 20.0)].iter().map(|&(x, y)| StrokeSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }).collect();
        p.strokes.push(Stroke::new(PenTool::BallpointPen, RgbaColor::rgb(0, 0, 0), 0.5, s));
        p.text_boxes.push(TextBox { x: 10.0, y: 10.0, width: 50.0, height: 10.0, text: "x".into(), ..Default::default() });
        p
    }

    #[test]
    fn a_quarter_turn_moves_ink_with_the_page_and_swaps_the_size() {
        let mut p = page();
        let (w, h) = p.effective_dimensions_mm();
        p.rotate_cw();
        assert_eq!(p.effective_dimensions_mm(), (h, w));
        assert_eq!(p.rotation_deg, 90);
        // The top-left of the page goes to the top-right: a stroke 10 mm from the left edge and 20 mm
        // from the top ends up 20 mm from the new right edge, 10 mm from the new top.
        let first = p.strokes[0].samples[0];
        assert!((first.x - (h - 20.0)).abs() < 1e-3 && (first.y - 10.0).abs() < 1e-3, "{first:?}");
        let last = p.strokes[0].samples[1];
        assert!((last.x - (h - 20.0)).abs() < 1e-3 && (last.y - 30.0).abs() < 1e-3, "{last:?}");
        assert_eq!(p.text_boxes[0].rotation_deg, 90.0);
    }

    #[test]
    fn four_quarter_turns_are_the_identity() {
        let mut p = page();
        let before: Vec<(f32, f32)> = p.strokes[0].samples.iter().map(|s| (s.x, s.y)).collect();
        let (bx, by) = (p.text_boxes[0].x, p.text_boxes[0].y);
        p.rotate_turns(4);
        let after: Vec<(f32, f32)> = p.strokes[0].samples.iter().map(|s| (s.x, s.y)).collect();
        for (a, b) in before.iter().zip(&after) {
            assert!((a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3);
        }
        assert!((p.text_boxes[0].x - bx).abs() < 1e-3 && (p.text_boxes[0].y - by).abs() < 1e-3);
        assert_eq!(p.rotation_deg, 0);
        assert_eq!(p.text_boxes[0].rotation_deg, 0.0);
    }

    #[test]
    fn counter_clockwise_is_three_turns_and_stays_inside_the_page() {
        let mut p = page();
        p.rotate_turns(3);
        assert_eq!(p.rotation_deg, 270);
        let (w, h) = p.effective_dimensions_mm();
        for s in p.strokes[0].samples.iter() {
            assert!((0.0..=w).contains(&s.x) && (0.0..=h).contains(&s.y), "{s:?} outside {w}x{h}");
        }
    }

    #[test]
    fn a_picture_page_has_the_pictures_shape_and_no_paper() {
        let (w, h) = image_page_size_mm(4000.0, 3000.0);
        assert!((w - 297.0).abs() < 0.01 && (h - 222.75).abs() < 0.01, "{w}x{h}");
        let (w, h) = image_page_size_mm(1000.0, 2000.0);
        assert!((h - 297.0).abs() < 0.01 && (w - 148.5).abs() < 0.01);
        let p = Page::image_page("a.png".into(), 4000.0, 3000.0);
        assert_eq!(p.background_asset.as_deref(), Some("a.png"));
        assert_eq!(p.template, PaperTemplate::Blank);
        assert!(p.images.is_empty());
    }
}

/// Policy for reformatting a page when its physical paper dimensions change (e.g. A4 → A5) (C005/G015).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageReformatPolicy {
    /// Keep exact millimeter coordinates (flags overflowing items before commit).
    PreserveCoords,
    /// Uniformly scale ink, shapes, boxes, and images preserving aspect ratio to fit new dimensions.
    ScaleToFit,
    /// Reflow handwritten paragraphs geometrically into the new width while keeping original ink samples.
    ReflowInk,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReformatOverflowPreview {
    pub old_size_mm: (f32, f32),
    pub new_size_mm: (f32, f32),
    pub overflowing_strokes: usize,
    pub overflowing_boxes: usize,
    pub overflowing_images: usize,
    pub overflowing_shapes: usize,
    pub recommended_scale: f32,
}

impl ReformatOverflowPreview {
    pub fn total_overflow(&self) -> usize {
        self.overflowing_strokes + self.overflowing_boxes + self.overflowing_images + self.overflowing_shapes
    }
}

/// Preview what objects would overflow if `page` is resized to `(new_w_mm, new_h_mm)`.
pub fn preview_page_reformat(page: &Page, new_w_mm: f32, new_h_mm: f32) -> ReformatOverflowPreview {
    let (old_w, old_h) = page.effective_dimensions_mm();
    let nw = new_w_mm.max(40.0);
    let nh = new_h_mm.max(40.0);
    let mut prev = ReformatOverflowPreview {
        old_size_mm: (old_w, old_h),
        new_size_mm: (nw, nh),
        recommended_scale: (nw / old_w.max(1.0)).min(nh / old_h.max(1.0)).clamp(0.2, 4.0),
        ..Default::default()
    };
    for s in &page.strokes {
        if s.aabb.is_valid() && (s.aabb.max_x > nw || s.aabb.max_y > nh) {
            prev.overflowing_strokes += 1;
        }
    }
    for t in &page.text_boxes {
        if t.x + t.width > nw || t.y + t.height > nh {
            prev.overflowing_boxes += 1;
        }
    }
    for im in &page.images {
        if im.x + im.width > nw || im.y + im.height > nh {
            prev.overflowing_images += 1;
        }
    }
    for sh in &page.shapes {
        let a = sh.aabb();
        if a.is_valid() && (a.max_x > nw || a.max_y > nh) {
            prev.overflowing_shapes += 1;
        }
    }
    prev
}

/// Apply page dimension change with an explicit `PageReformatPolicy` (reversible via page undo).
pub fn apply_page_reformat(page: &mut Page, new_w_mm: f32, new_h_mm: f32, policy: PageReformatPolicy) {
    let (old_w, old_h) = page.effective_dimensions_mm();
    let nw = new_w_mm.max(40.0);
    let nh = new_h_mm.max(40.0);
    page.width_mm = nw;
    page.height_mm = nh;
    page.rotation_deg = 0;

    match policy {
        PageReformatPolicy::PreserveCoords => {}
        PageReformatPolicy::ScaleToFit => {
            let scale = (nw / old_w.max(1.0)).min(nh / old_h.max(1.0)).clamp(0.2, 4.0);
            let all_idx: Vec<usize> = (0..page.strokes.len()).collect();
            crate::engine::smart_ink::scale_strokes_about(&mut page.strokes, &all_idx, (0.0, 0.0), scale, scale);
            for sh in &mut page.shapes {
                for p in &mut sh.points {
                    p.0 *= scale;
                    p.1 *= scale;
                }
            }
            for t in &mut page.text_boxes {
                t.x *= scale;
                t.y *= scale;
                t.width *= scale;
                t.height *= scale;
            }
            for im in &mut page.images {
                im.x *= scale;
                im.y *= scale;
                im.width *= scale;
                im.height *= scale;
            }
        }
        PageReformatPolicy::ReflowInk => {
            let all_idx: Vec<usize> = (0..page.strokes.len()).collect();
            crate::engine::smart_ink::reflow_handwriting_paragraph(&mut page.strokes, &all_idx, (nw - 20.0).max(40.0), None);
            for t in &mut page.text_boxes {
                t.width = t.width.min((nw - 16.0).max(24.0));
                t.x = t.x.clamp(8.0, (nw - t.width - 8.0).max(8.0));
            }
        }
    }
    page.bump_ink();
    page.bump_shape();
}
