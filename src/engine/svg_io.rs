//! SVG export: pages as real vector art (pressure-shaped pen outlines, shapes, text, paper).
//! The page-to-SVG idea comes from nebo-rs' exporter (MIT); the pen outlines reuse NoteSys'
//! own variable-width ink geometry so exported strokes look like the on-screen ones.

use crate::engine::smoothing::{catmull_rom_adaptive, compute_sample_radius_mm};
use crate::model::document::Page;
use crate::model::ink::{PenTool, RgbaColor, Stroke};

fn css(c: RgbaColor) -> String {
    format!("rgb({},{},{})", c.r, c.g, c.b)
}

fn ink(c: RgbaColor, dark: bool) -> RgbaColor {
    if dark { c.adapt_for_dark() } else { c }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

type StrokeOutline = (Vec<(f32, f32)>, Vec<(f32, f32, f32)>);

/// Closed outline polygon (mm) of a pen stroke plus its round end caps.
fn stroke_outline(stroke: &Stroke) -> Option<StrokeOutline> {
    if stroke.samples.len() < 2 {
        return None;
    }
    let pts = catmull_rom_adaptive(&stroke.samples, 4, 10.0);
    let n = pts.len();
    if n < 2 {
        return None;
    }
    let (mut left, mut right) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let (a, b) = (pts[i.saturating_sub(1)], pts[(i + 1).min(n - 1)]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt().max(1e-6);
        let (nx, ny) = (-dy / len, dx / len);
        let r = compute_sample_radius_mm(stroke.tool, stroke.base_width_mm, &pts, i).max(0.08);
        left.push((pts[i].x + nx * r, pts[i].y + ny * r));
        right.push((pts[i].x - nx * r, pts[i].y - ny * r));
    }
    let mut poly = left;
    poly.extend(right.into_iter().rev());
    let r0 = compute_sample_radius_mm(stroke.tool, stroke.base_width_mm, &pts, 0).max(0.08);
    let r1 = compute_sample_radius_mm(stroke.tool, stroke.base_width_mm, &pts, n - 1).max(0.08);
    Some((poly, vec![(pts[0].x, pts[0].y, r0), (pts[n - 1].x, pts[n - 1].y, r1)]))
}

pub fn page_to_svg(page: &Page, include_background: bool) -> String {
    let (w, h) = page.effective_dimensions_mm();
    let dark = page.theme.dark_paper();
    let mut s = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.2}mm\" height=\"{h:.2}mm\" viewBox=\"0 0 {w:.2} {h:.2}\">\n"
    );
    if include_background {
        s.push_str(&format!("  <rect width=\"{w:.2}\" height=\"{h:.2}\" fill=\"{}\"/>\n", css(page.theme.bg_color())));
        let light = css(page.theme.line_color());
        let heavy = css(page.theme.margin_color());
        for prim in crate::model::templates::geometry(page.template, w, h).iter() {
            use crate::model::templates::Prim;
            match prim {
                Prim::Line { a, b, heavy: hv } => s.push_str(&format!(
                    "  <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-width=\"0.16\"/>\n",
                    a.0, a.1, b.0, b.1, if *hv { &heavy } else { &light }
                )),
                Prim::Rect { min, max, heavy: hv } => s.push_str(&format!(
                    "  <rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" stroke=\"{}\" stroke-width=\"0.16\"/>\n",
                    min.0, min.1, max.0 - min.0, max.1 - min.1, if *hv { &heavy } else { &light }
                )),
                Prim::Dot { p, r } => s.push_str(&format!("  <circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{:.2}\" fill=\"{}\"/>\n", p.0, p.1, r, light)),
                Prim::Text { p, s: text, size } => s.push_str(&format!(
                    "  <text x=\"{:.2}\" y=\"{:.2}\" font-size=\"{:.2}\" font-family=\"Helvetica, Arial, sans-serif\" dominant-baseline=\"middle\" fill=\"{}\">{}</text>\n",
                    p.0, p.1, size * 1.4, heavy, text.replace('&', "&amp;").replace('<', "&lt;")
                )),
            }
        }
    }

    // Highlighters underneath, then pens.
    let mut order: Vec<&Stroke> = page.strokes.iter().filter(|s| s.tool == PenTool::Highlighter).collect();
    order.extend(page.strokes.iter().filter(|s| s.tool != PenTool::Highlighter));
    for st in order {
        let col = ink(st.color, dark);
        if st.tool == PenTool::Highlighter {
            let d: String = st.samples.iter().enumerate().map(|(i, p)| format!("{}{:.2} {:.2}", if i == 0 { "M" } else { " L" }, p.x, p.y)).collect();
            s.push_str(&format!(
                "  <path d=\"{d}\" fill=\"none\" stroke=\"{}\" stroke-opacity=\"{:.2}\" stroke-width=\"{:.2}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\n",
                css(col),
                col.a as f32 / 255.0,
                st.base_width_mm
            ));
        } else if let Some((poly, caps)) = stroke_outline(st) {
            let d: String = poly.iter().enumerate().map(|(i, p)| format!("{}{:.2} {:.2}", if i == 0 { "M" } else { " L" }, p.0, p.1)).collect();
            s.push_str(&format!("  <path d=\"{d} Z\" fill=\"{}\"/>\n", css(col)));
            for (cx, cy, r) in caps {
                s.push_str(&format!("  <circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"{r:.2}\" fill=\"{}\"/>\n", css(col)));
            }
        }
    }

    for sh in &page.shapes {
        if sh.points.len() < 2 {
            continue;
        }
        let col = css(ink(sh.stroke_color, dark));
        let fill = sh.fill_color.map(|c| css(ink(c, dark))).unwrap_or_else(|| "none".into());
        let sw = sh.stroke_width_mm;
        for path in crate::model::shapes::outline(sh) {
            let pts: String = path.pts.iter().map(|p| format!("{:.2},{:.2} ", p.0, p.1)).collect();
            let f = if path.fill && path.closed { &fill } else { "none" };
            let tag = if path.closed { "polygon" } else { "polyline" };
            s.push_str(&format!("  <{tag} points=\"{pts}\" fill=\"{f}\"{} stroke=\"{col}\" stroke-width=\"{sw:.2}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\n", if f != "none" && sh.fill_color.is_some() { " fill-opacity=\"0.19\"" } else { "" }));
        }
    }

    for tb in &page.text_boxes {
        let fs = tb.font_size_pt * 0.3528;
        let col = css(ink(tb.color, dark));
        for (i, line) in tb.text.lines().enumerate() {
            s.push_str(&format!(
                "  <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"Segoe UI, SF Pro Text, Arial, sans-serif\" font-size=\"{fs:.2}\" fill=\"{col}\"{}{}>{}</text>\n",
                tb.x + 1.0,
                tb.y + fs * (1.1 + i as f32 * 1.25),
                if tb.bold { " font-weight=\"bold\"" } else { "" },
                if tb.italic { " font-style=\"italic\"" } else { "" },
                esc(line)
            ));
        }
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::StrokeSample;

    #[test]
    fn svg_contains_vector_ink_and_valid_envelope() {
        let mut page = Page::new(PaperSize::A4, PaperTemplate::RuledNarrow, PaperTheme::White);
        let samples: Vec<StrokeSample> = (0..20)
            .map(|i| StrokeSample { x: 20.0 + i as f32 * 3.0, y: 40.0 + (i as f32 * 0.4).sin() * 5.0, pressure: 0.3 + i as f32 * 0.03, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i * 8 })
            .collect();
        page.strokes.push(Stroke::new(PenTool::FountainPen, RgbaColor::rgb(10, 20, 30), 0.7, samples));
        let svg = page_to_svg(&page, true);
        assert!(svg.starts_with("<?xml"));
        assert!(svg.contains("<path d=\"M") && svg.contains(" Z\""));
        assert!(svg.trim_end().ends_with("</svg>"));
        assert!(page_to_svg(&page, false).len() < svg.len());
    }

    #[test]
    fn dump_demo_svg_when_asked() {
        let Ok(out) = std::env::var("NOTESYS_DUMP_SVG") else { return };
        let mut page = Page::new(PaperSize::A4, PaperTemplate::RuledNarrow, PaperTheme::Cream);
        let wave: Vec<StrokeSample> = (0..80)
            .map(|i| StrokeSample { x: 25.0 + i as f32 * 1.8, y: 60.0 + (i as f32 * 0.22).sin() * 12.0, pressure: 0.25 + 0.7 * ((i as f32 / 80.0) * std::f32::consts::PI).sin(), tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i * 8 })
            .collect();
        page.strokes.push(Stroke::new(PenTool::FountainPen, RgbaColor::rgb(20, 40, 120), 1.4, wave));
        let loopy: Vec<StrokeSample> = (0..120)
            .map(|i| { let a = i as f32 * 0.16; StrokeSample { x: 105.0 + (8.0 + a * 1.4) * a.cos(), y: 130.0 + (8.0 + a * 1.4) * a.sin(), pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i * 8 } })
            .collect();
        page.strokes.push(Stroke::new(PenTool::BrushPen, RgbaColor::rgb(190, 40, 60), 1.6, loopy));
        std::fs::write(out, page_to_svg(&page, true)).unwrap();
    }
}

#[cfg(test)]
mod template_sheet {
    use super::*;
    use crate::model::document::{Notebook, PaperSize, PaperTemplate, PaperTheme, CoverStyle};

    /// `TEMPLATE_SHEET=/some/dir cargo test template_sheet::dump -- --ignored` writes one SVG per
    /// template, to eyeball the paper.
    #[test]
    #[ignore]
    fn dump() {
        let Ok(dir) = std::env::var("TEMPLATE_SHEET") else { return };
        std::fs::create_dir_all(&dir).unwrap();
        for t in PaperTemplate::ALL {
            let nb = Notebook::new("t", None, CoverStyle::Bright, PaperSize::A4, t, PaperTheme::White);
            let page = nb.pages.last().unwrap();
            std::fs::write(format!("{dir}/{t:?}.svg"), page_to_svg(page, true)).unwrap();
        }
    }
}
