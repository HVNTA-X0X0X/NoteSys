//! PDF Operations: Permanent Area/Text Redaction, Annotation Flattening,
//! Stream Optimization / Compression, and Visual + Text Revision Comparison / Diff.

use std::collections::HashSet;
use std::sync::Arc;

use image::ImageEncoder as _;
use uuid::Uuid;

use crate::engine::pdf_io::{ExportLayers, PdfQuality, render_page_png};
use crate::model::archive::NotebookAssets;
use crate::model::document::{Notebook, Page, PaperTemplate, RedactionBox};
use crate::model::ink::{Aabb, PageImage, RgbaColor};

fn norm_rect(r: [f32; 4]) -> Aabb {
    Aabb {
        min_x: r[0].min(r[2]),
        min_y: r[1].min(r[3]),
        max_x: r[0].max(r[2]),
        max_y: r[1].max(r[3]),
    }
}

/// Permanently burn an opaque redaction box into `page` and strip underlying text/markups inside `rect_mm`.
pub fn apply_area_redaction(
    page: &mut Page,
    rect_mm: [f32; 4],
    fill_color: RgbaColor,
    overlay_text: &str,
) {
    let box_mm = norm_rect(rect_mm);

    // Strip PDF text spans intersecting the redacted area
    let spans = Arc::make_mut(&mut page.pdf_text_spans);
    spans.retain(|sp| {
        let h_mm = (sp.font_size_pt * 0.3527).max(2.5);
        let w_mm = (sp.text.chars().count() as f32 * h_mm * 0.55).max(3.0);
        let sp_box = Aabb {
            min_x: sp.x_mm,
            min_y: (sp.y_mm - h_mm).max(0.0),
            max_x: sp.x_mm + w_mm,
            max_y: sp.y_mm,
        };
        !box_mm.intersects(&sp_box)
    });

    page.recognized_ink.retain(|rk| !box_mm.intersects(&rk.bounds));
    page.text_markups.retain(|tm| {
        !tm.quads_mm
            .iter()
            .any(|q| box_mm.intersects(&norm_rect(*q)))
    });
    page.pdf_text_overrides
        .retain(|ov| !box_mm.intersects(&norm_rect(ov.rect_mm)));
    page.hyperlinks
        .retain(|hl| !box_mm.intersects(&norm_rect(hl.rect_mm)));
    page.text_boxes
        .retain(|tb| !box_mm.intersects(&Aabb::from_rect(tb.x, tb.y, tb.width, tb.height)));
    page.sticky_notes
        .retain(|sn| !box_mm.intersects(&Aabb::from_rect(sn.x, sn.y, sn.width, sn.height)));
    page.shapes.retain(|sh| !box_mm.intersects(&sh.aabb()));
    page.strokes
        .retain(|s| !s.samples.iter().any(|pt| box_mm.contains_point(pt.x, pt.y)));
    page.measurements.retain(|m| !box_mm.intersects(&m.bounding_box()));

    page.redactions.push(RedactionBox {
        id: Uuid::new_v4(),
        rect_mm: [box_mm.min_x, box_mm.min_y, box_mm.max_x, box_mm.max_y],
        fill_color,
        overlay_text: overlay_text.trim().to_string(),
        applied: true,
    });
    page.bump_ink();
    page.bump_shape();
}

/// Permanently search and redact every matching PDF text span and text box occurrence across `nb`.
pub fn apply_text_redaction(
    nb: &mut Notebook,
    query: &str,
    case_sensitive: bool,
    fill_color: RgbaColor,
    overlay_text: &str,
) -> usize {
    let q = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    if q.trim().is_empty() {
        return 0;
    }
    let mut hits = 0usize;
    for page in &mut nb.pages {
        let mut rects: Vec<[f32; 4]> = Vec::new();
        for sp in page.pdf_text_spans.iter() {
            let hay = if case_sensitive { sp.text.clone() } else { sp.text.to_lowercase() };
            if hay.contains(&q) {
                let h_mm = (sp.font_size_pt * 0.3527).max(3.0);
                let w_mm = (sp.text.chars().count() as f32 * h_mm * 0.55).max(4.0);
                rects.push([sp.x_mm, (sp.y_mm - h_mm).max(0.0), sp.x_mm + w_mm, sp.y_mm + 0.5]);
            }
        }
        for tb in &page.text_boxes {
            let hay = if case_sensitive { tb.text.clone() } else { tb.text.to_lowercase() };
            if hay.contains(&q) {
                rects.push([tb.x, tb.y, tb.x + tb.width, tb.y + tb.height]);
            }
        }
        for r in rects {
            apply_area_redaction(page, r, fill_color, overlay_text);
            hits += 1;
        }
    }
    if hits > 0 {
        nb.touch();
    }
    hits
}

/// Flatten all mutable annotations, vector shapes, and ink on `page_idx` into a permanent image layer.
pub fn flatten_page_annotations(
    nb: &mut Notebook,
    assets: &mut NotebookAssets,
    page_idx: usize,
    width_px: u32,
) -> Result<(), String> {
    if page_idx >= nb.pages.len() {
        return Err("Page index out of range".into());
    }
    let png = render_page_png(
        nb,
        assets,
        page_idx,
        width_px.max(600),
        ExportLayers {
            background: true,
            annotations: true,
            searchable_ink: false,
            quality: PdfQuality::Original,
        },
    )?;
    if page_idx >= nb.pages.len() {
        return Err(format!("Page index {page_idx} out of bounds"));
    }
    let (w_mm, h_mm) = nb.pages[page_idx].effective_dimensions_mm();
    let page = &mut nb.pages[page_idx];
    page.clear_annotations();
    page.watermarks.clear();
    page.redactions.clear();
    page.pdf_page_index = None;
    page.pdf_asset = None;
    page.template = PaperTemplate::Blank;
    let key = format!("flat_{}.png", Uuid::new_v4());
    assets.files.insert(key.clone(), png);
    page.images.push(PageImage {
        id: Uuid::new_v4(),
        asset_name: key,
        x: 0.0,
        y: 0.0,
        width: w_mm,
        height: h_mm,
        ..Default::default()
    });
    page.bump_ink();
    page.bump_shape();
    nb.touch();
    Ok(())
}

/// Optimize & compress raw PDF bytes using `lopdf` object pruning, stream removal, and deflate compression.
pub fn compress_pdf_bytes(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut doc = lopdf::Document::load_mem(raw).map_err(|e| e.to_string())?;
    doc.prune_objects();
    doc.delete_zero_length_streams();
    doc.compress();
    doc.renumber_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

#[derive(Debug, Clone)]
pub struct PageDiff {
    pub page_index: usize,
    pub pixel_diff_ratio: f32,
    pub added_text: Vec<String>,
    pub removed_text: Vec<String>,
    pub diff_overlay_png: Vec<u8>,
}

/// Compare two notebooks page-by-page (both searchable text lines and visual raster pixels).
pub fn compare_notebooks(
    a: &Notebook,
    a_assets: &NotebookAssets,
    b: &Notebook,
    b_assets: &NotebookAssets,
) -> Result<Vec<PageDiff>, String> {
    let total = a.pages.len().max(b.pages.len());
    let mut diffs = Vec::with_capacity(total);
    let layers = ExportLayers::default();
    let cmp_w = 480u32;

    for i in 0..total {
        let a_lines: HashSet<String> = a
            .pages
            .get(i)
            .map(|p| p.searchable_text().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
            .unwrap_or_default();
        let b_lines: HashSet<String> = b
            .pages
            .get(i)
            .map(|p| p.searchable_text().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
            .unwrap_or_default();
        let mut added_text: Vec<String> = b_lines.difference(&a_lines).cloned().collect();
        let mut removed_text: Vec<String> = a_lines.difference(&b_lines).cloned().collect();
        added_text.sort_unstable();
        removed_text.sort_unstable();

        let img_a = if i < a.pages.len() {
            let png = render_page_png(a, a_assets, i, cmp_w, layers)?;
            Some(image::load_from_memory(&png).map_err(|e| e.to_string())?.to_rgba8())
        } else {
            None
        };
        let img_b = if i < b.pages.len() {
            let png = render_page_png(b, b_assets, i, cmp_w, layers)?;
            Some(image::load_from_memory(&png).map_err(|e| e.to_string())?.to_rgba8())
        } else {
            None
        };

        let (w, h) = img_a
            .as_ref()
            .or(img_b.as_ref())
            .map(|im| im.dimensions())
            .unwrap_or((cmp_w, 640));
        let norm_a = img_a.unwrap_or_else(|| image::RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255])));
        let norm_b_raw = img_b.unwrap_or_else(|| image::RgbaImage::from_pixel(w, h, image::Rgba([255, 255, 255, 255])));
        let norm_b = if norm_b_raw.dimensions() != (w, h) {
            image::imageops::resize(&norm_b_raw, w, h, image::imageops::FilterType::Triangle)
        } else {
            norm_b_raw
        };

        let mut overlay = image::RgbaImage::new(w, h);
        let mut diff_px = 0usize;
        let lum = |p: &image::Rgba<u8>| (p[0] as i32 * 299 + p[1] as i32 * 587 + p[2] as i32 * 114) / 1000;
        for y in 0..h {
            for x in 0..w {
                let pa = norm_a.get_pixel(x, y);
                let pb = norm_b.get_pixel(x, y);
                let d = (pa[0] as i32 - pb[0] as i32).abs()
                    + (pa[1] as i32 - pb[1] as i32).abs()
                    + (pa[2] as i32 - pb[2] as i32).abs();
                if d > 28 {
                    diff_px += 1;
                    // Darker in B => newly drawn/added (Red); darker in A => removed (Cyan)
                    if lum(pb) < lum(pa) {
                        overlay.put_pixel(x, y, image::Rgba([225, 45, 45, 255]));
                    } else {
                        overlay.put_pixel(x, y, image::Rgba([20, 175, 210, 255]));
                    }
                } else {
                    let g = (((pb[0] as u16 + pb[1] as u16 + pb[2] as u16) / 3) as f32 * 0.25 + 190.0).min(255.0) as u8;
                    overlay.put_pixel(x, y, image::Rgba([g, g, g, 255]));
                }
            }
        }
        let mut diff_png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut diff_png)
            .write_image(overlay.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        let pixel_diff_ratio = diff_px as f32 / (w.max(1) * h.max(1)) as f32;

        diffs.push(PageDiff {
            page_index: i,
            pixel_diff_ratio,
            added_text,
            removed_text,
            diff_overlay_png: diff_png,
        });
    }
    Ok(diffs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTheme, PdfTextSpan};
    use crate::model::ink::{PenTool, Stroke, StrokeSample, TextBox};

    #[test]
    fn permanent_redaction_strips_text_and_burns_box() {
        let mut nb = Notebook::new("Red", None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let spans = Arc::make_mut(&mut nb.pages[0].pdf_text_spans);
        spans.push(PdfTextSpan { x_mm: 20.0, y_mm: 30.0, font_size_pt: 12.0, text: "SSN-123-45".into(), ..Default::default() });
        spans.push(PdfTextSpan { x_mm: 20.0, y_mm: 60.0, font_size_pt: 12.0, text: "Public note".into(), ..Default::default() });
        nb.pages[0].text_boxes.push(TextBox { id: Uuid::new_v4(), x: 18.0, y: 24.0, width: 50.0, height: 10.0, text: "Secret SSN-123-45".into(), ..Default::default() });

        let hits = apply_text_redaction(&mut nb, "ssn-123-45", false, RgbaColor::rgb(0, 0, 0), "REDACTED");
        assert!(hits >= 1);
        assert_eq!(nb.pages[0].pdf_text_spans.len(), 1);
        assert_eq!(nb.pages[0].pdf_text_spans[0].text, "Public note");
        assert!(nb.pages[0].text_boxes.is_empty());
        assert!(!nb.pages[0].redactions.is_empty());
        assert!(!nb.pages[0].searchable_text().contains("SSN-123-45"));
    }

    #[test]
    fn flatten_compress_and_diff_work_end_to_end() {
        let nb1 = Notebook::new("Rev1", None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let mut nb2 = nb1.clone();
        nb2.pages[0].strokes.push(Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(0, 0, 0),
            2.0,
            vec![
                StrokeSample { x: 20.0, y: 20.0, pressure: 0.8, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 120.0, y: 20.0, pressure: 0.8, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
            ],
        ));
        nb2.pages[0].text_boxes.push(TextBox { id: Uuid::new_v4(), x: 20.0, y: 40.0, width: 60.0, height: 12.0, text: "Added clause".into(), ..Default::default() });

        let diffs = compare_notebooks(&nb1, &NotebookAssets::default(), &nb2, &NotebookAssets::default()).unwrap();
        assert_eq!(diffs.len(), 1);
        assert!(diffs[0].pixel_diff_ratio > 0.0);
        assert_eq!(diffs[0].added_text, vec!["Added clause".to_string()]);
        assert!(!diffs[0].diff_overlay_png.is_empty());

        let mut assets = NotebookAssets::default();
        flatten_page_annotations(&mut nb2, &mut assets, 0, 800).unwrap();
        assert!(nb2.pages[0].strokes.is_empty());
        assert!(nb2.pages[0].text_boxes.is_empty());
        assert_eq!(nb2.pages[0].images.len(), 1);

        let dir = tempfile::tempdir().unwrap();
        let pdf = dir.path().join("flat.pdf");
        crate::engine::pdf_io::export_notebook_to_pdf(&pdf, &nb2, &assets, &[0]).unwrap();
        let raw = std::fs::read(&pdf).unwrap();
        let compact = compress_pdf_bytes(&raw).unwrap();
        assert!(!compact.is_empty());
        assert!(lopdf::Document::load_mem(&compact).is_ok());
    }
}
