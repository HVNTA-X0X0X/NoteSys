//! Grid overlays and precision snapping to grid, annotations, and PDF content.

use serde::{Deserialize, Serialize};

use crate::model::document::Page;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SnapConfig {
    pub show_grid: bool,
    pub grid_spacing_mm: f32,
    pub snap_to_grid: bool,
    pub snap_to_annotations: bool,
    pub snap_to_content: bool,
    pub snap_radius_mm: f32,
}

impl Default for SnapConfig {
    fn default() -> Self {
        Self {
            show_grid: false,
            grid_spacing_mm: 5.0,
            snap_to_grid: false,
            snap_to_annotations: true,
            snap_to_content: true,
            snap_radius_mm: 3.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnapKind {
    #[default]
    None,
    Grid,
    Endpoint,
    Midpoint,
    Corner,
    Content,
}

impl SnapKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Grid => "Grid",
            Self::Endpoint => "Endpoint",
            Self::Midpoint => "Midpoint",
            Self::Corner => "Corner",
            Self::Content => "Content",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SnapResult {
    pub x: f32,
    pub y: f32,
    pub kind: SnapKind,
    pub source_mm: Option<(f32, f32)>,
}

/// Snap `(x_mm, y_mm)` against enabled targets on `page`.
/// Priority order within `cfg.snap_radius_mm`: annotation endpoints/corners/midpoints -> PDF content -> grid intersection.
pub fn snap_point(page: &Page, x_mm: f32, y_mm: f32, cfg: &SnapConfig) -> SnapResult {
    let r = cfg.snap_radius_mm.max(0.5);
    let r2 = r * r;
    let mut best_d2 = r2;
    let mut best: Option<(f32, f32, SnapKind)> = None;

    let consider = |cx: f32, cy: f32, kind: SnapKind, bd2: &mut f32, b: &mut Option<(f32, f32, SnapKind)>| {
        let d2 = (cx - x_mm) * (cx - x_mm) + (cy - y_mm) * (cy - y_mm);
        if d2 <= *bd2 {
            *bd2 = d2;
            *b = Some((cx, cy, kind));
        }
    };

    if cfg.snap_to_annotations {
        for sh in &page.shapes {
            for &p in &sh.points {
                consider(p.0, p.1, SnapKind::Endpoint, &mut best_d2, &mut best);
            }
            for w in sh.points.windows(2) {
                consider((w[0].0 + w[1].0) * 0.5, (w[0].1 + w[1].1) * 0.5, SnapKind::Midpoint, &mut best_d2, &mut best);
            }
            let b = sh.aabb();
            if b.is_valid() {
                consider(b.min_x, b.min_y, SnapKind::Corner, &mut best_d2, &mut best);
                consider(b.max_x, b.min_y, SnapKind::Corner, &mut best_d2, &mut best);
                consider(b.min_x, b.max_y, SnapKind::Corner, &mut best_d2, &mut best);
                consider(b.max_x, b.max_y, SnapKind::Corner, &mut best_d2, &mut best);
            }
        }
        for s in &page.strokes {
            if let Some(first) = s.samples.first() {
                consider(first.x, first.y, SnapKind::Endpoint, &mut best_d2, &mut best);
            }
            if let Some(last) = s.samples.last() {
                consider(last.x, last.y, SnapKind::Endpoint, &mut best_d2, &mut best);
            }
        }
        for m in &page.measurements {
            for &p in &m.points {
                consider(p.0, p.1, SnapKind::Endpoint, &mut best_d2, &mut best);
            }
            for w in m.points.windows(2) {
                consider((w[0].0 + w[1].0) * 0.5, (w[0].1 + w[1].1) * 0.5, SnapKind::Midpoint, &mut best_d2, &mut best);
            }
        }
        for tb in &page.text_boxes {
            consider(tb.x, tb.y, SnapKind::Corner, &mut best_d2, &mut best);
            consider(tb.x + tb.width, tb.y, SnapKind::Corner, &mut best_d2, &mut best);
            consider(tb.x, tb.y + tb.height, SnapKind::Corner, &mut best_d2, &mut best);
            consider(tb.x + tb.width, tb.y + tb.height, SnapKind::Corner, &mut best_d2, &mut best);
        }
    }

    if best.is_none() && cfg.snap_to_content {
        for span in page.pdf_text_spans.iter() {
            let approx_w = (span.text.len() as f32) * (span.font_size_pt * 0.18).max(1.2);
            let h = (span.font_size_pt * 0.352778).max(2.0);
            consider(span.x_mm, span.y_mm, SnapKind::Content, &mut best_d2, &mut best);
            consider(span.x_mm + approx_w, span.y_mm, SnapKind::Content, &mut best_d2, &mut best);
            consider(span.x_mm, span.y_mm - h, SnapKind::Content, &mut best_d2, &mut best);
        }
        let (pw, ph) = page.effective_dimensions_mm();
        for &(bx, by) in &[(0.0, 0.0), (pw, 0.0), (0.0, ph), (pw, ph)] {
            consider(bx, by, SnapKind::Content, &mut best_d2, &mut best);
        }
    }

    if let Some((x, y, kind)) = best {
        return SnapResult { x, y, kind, source_mm: Some((x, y)) };
    }

    if cfg.snap_to_grid && cfg.grid_spacing_mm >= 1.0 {
        let step = cfg.grid_spacing_mm;
        let gx = (x_mm / step).round() * step;
        let gy = (y_mm / step).round() * step;
        let (gdx, gdy) = (gx - x_mm, gy - y_mm);
        if gdx * gdx + gdy * gdy <= r * r {
            return SnapResult {
                x: gx,
                y: gy,
                kind: SnapKind::Grid,
                source_mm: Some((gx, gy)),
            };
        }
    }

    SnapResult {
        x: x_mm,
        y: y_mm,
        kind: SnapKind::None,
        source_mm: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme, PdfTextSpan};
    use crate::model::ink::{RgbaColor, ShapeKind, VectorShape};

    #[test]
    fn snaps_to_endpoints_content_and_grid_by_priority() {
        let mut page = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        page.shapes.push(VectorShape::simple(
            ShapeKind::Line,
            vec![(20.0, 20.0), (60.0, 20.0)],
            RgbaColor::rgb(0, 0, 0),
            None,
            0.5,
        ));
        page.pdf_text_spans = std::sync::Arc::new(vec![PdfTextSpan {
            x_mm: 80.0,
            y_mm: 90.0,
            font_size_pt: 12.0,
            text: "WALL".into(),
            ..Default::default()
        }]);

        let cfg = SnapConfig {
            show_grid: true,
            grid_spacing_mm: 5.0,
            snap_to_grid: true,
            snap_to_annotations: true,
            snap_to_content: true,
            snap_radius_mm: 3.0,
        };

        // Endpoint wins over grid
        let s1 = snap_point(&page, 21.2, 20.9, &cfg);
        assert_eq!(s1.kind, SnapKind::Endpoint);
        assert!((s1.x - 20.0).abs() < 1e-4 && (s1.y - 20.0).abs() < 1e-4);

        // Midpoint of shape line (40, 20)
        let s2 = snap_point(&page, 40.8, 20.4, &cfg);
        assert_eq!(s2.kind, SnapKind::Midpoint);
        assert!((s2.x - 40.0).abs() < 1e-4);

        // Content span corner
        let s3 = snap_point(&page, 80.5, 90.4, &cfg);
        assert_eq!(s3.kind, SnapKind::Content);
        assert!((s3.x - 80.0).abs() < 1e-4 && (s3.y - 90.0).abs() < 1e-4);

        // Grid intersection fallback
        let s4 = snap_point(&page, 101.2, 148.9, &cfg);
        assert_eq!(s4.kind, SnapKind::Grid);
        assert!((s4.x - 100.0).abs() < 1e-4 && (s4.y - 150.0).abs() < 1e-4);
    }
}
