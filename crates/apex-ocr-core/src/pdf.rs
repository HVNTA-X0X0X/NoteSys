use crate::error::OcrError;
use crate::types::OcrPage;
#[cfg(feature = "pdf")]
use crate::types::CancelToken;
use image::DynamicImage;
#[cfg(any(feature = "pdf", test))]
use image::RgbImage;
use std::fmt::Write as _;
use std::io::Cursor;
#[cfg(feature = "pdf")]
use std::sync::Arc;

/// Stream-render PDF pages one at a time via pure-Rust `hayro` (constant O(1) page bitmap memory).
#[cfg(feature = "pdf")]
pub fn render_pdf_pages_streaming<F>(
    pdf_bytes: Vec<u8>,
    render_scale: f32,
    cancel: Option<&CancelToken>,
    mut on_page: F,
) -> Result<usize, OcrError>
where
    F: FnMut(usize, DynamicImage) -> Result<(), OcrError>,
{
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings};

    let pdf = Pdf::new(Arc::new(pdf_bytes))
        .map_err(|e| OcrError::InvalidImage(format!("failed to parse PDF file: {e:?}")))?;

    let cache = RenderCache::new();
    let interp = InterpreterSettings::default();
    let render_settings = RenderSettings::default();
    let scale = render_scale.clamp(0.5, 4.0);
    let pixmap_settings = PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        bg_color: WHITE,
    };

    let pages = pdf.pages();
    let count = pages.len();
    for (idx, page) in pages.iter().enumerate() {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(OcrError::Cancelled);
        }
        let pixmap = hayro::render(page, &cache, &interp, &render_settings, &pixmap_settings);
        let w = pixmap.width() as u32;
        let h = pixmap.height() as u32;
        let rgba = pixmap.data_as_u8_slice();
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in rgba.chunks_exact(4) {
            rgb.push(px[0]);
            rgb.push(px[1]);
            rgb.push(px[2]);
        }
        let rgb_img = RgbImage::from_raw(w, h, rgb)
            .ok_or_else(|| OcrError::InvalidImage("failed to convert PDF pixmap".to_string()))?;
        on_page(idx, DynamicImage::ImageRgb8(rgb_img))?;
    }
    Ok(count)
}

/// Generate a valid Searchable PDF 1.4 embedding each page image as a JPEG XObject
/// overlaid with an invisible (`3 Tr`) selectable text layer aligned to every detected `TextLine`.
pub fn write_searchable_pdf(pages: &[(OcrPage, DynamicImage)]) -> Result<Vec<u8>, OcrError> {
    if pages.is_empty() {
        return Err(OcrError::InvalidImage(
            "cannot build searchable PDF from 0 pages".to_string(),
        ));
    }

    // Object numbering layout:
    // 1: Catalog
    // 2: Pages root
    // 3: Helvetica Type1 Font
    // For each page i (0..N):
    //   base = 4 + i * 3
    //   base + 0: Page object
    //   base + 1: Image XObject (/DCTDecode JPEG)
    //   base + 2: Content stream (draws /Im0 + invisible 3 Tr text layer)
    let num_pages = pages.len();
    let total_objs = 3 + num_pages * 3;
    let mut objects: Vec<Vec<u8>> = vec![Vec::new(); total_objs + 1]; // 1-indexed

    objects[1] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();

    let mut kids = String::new();
    for i in 0..num_pages {
        let page_obj_id = 4 + i * 3;
        let _ = write!(kids, "{page_obj_id} 0 R ");
    }
    objects[2] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.trim_end(),
        num_pages
    )
    .into_bytes();

    objects[3] =
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec();

    for (i, (ocr_page, img)) in pages.iter().enumerate() {
        let page_id = 4 + i * 3;
        let img_id = page_id + 1;
        let content_id = page_id + 2;

        let rgb = img.to_rgb8();
        let (iw, ih) = rgb.dimensions();
        let mut jpeg_bytes = Vec::new();
        {
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_bytes, 85);
            enc.encode(
                rgb.as_raw(),
                iw,
                ih,
                image::ExtendedColorType::Rgb8,
            )?;
        }

        // Map 1 image pixel -> 0.75 PDF pt (96 DPI -> 72 pt/in).
        let pt_scale = 0.75f32;
        let page_w_pt = (iw as f32 * pt_scale).max(1.0);
        let page_h_pt = (ih as f32 * pt_scale).max(1.0);

        // Build image XObject stream.
        let mut img_obj = format!(
            "<< /Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",
            jpeg_bytes.len()
        )
        .into_bytes();
        img_obj.extend_from_slice(&jpeg_bytes);
        img_obj.extend_from_slice(b"\nendstream");
        objects[img_id] = img_obj;

        // Build content stream: draw full-page image + invisible selectable text lines (`3 Tr`).
        let mut stream = String::new();
        let _ = writeln!(stream, "q {:.2} 0 0 {:.2} 0 0 cm /Im0 Do Q", page_w_pt, page_h_pt);
        if !ocr_page.raw_lines.is_empty() {
            stream.push_str("BT\n3 Tr\n");
            for line in &ocr_page.raw_lines {
                let clean = sanitize_pdf_winansi(&line.text);
                if clean.is_empty() {
                    continue;
                }
                let x_pt = (line.bbox.x * pt_scale).clamp(0.0, page_w_pt);
                let h_pt = (line.bbox.height * pt_scale).max(4.0);
                // PDF origin is bottom-left; baseline sits ~20% above bottom of line box.
                let y_pt = (page_h_pt - (line.bbox.bottom() * pt_scale) + h_pt * 0.20)
                    .clamp(0.0, page_h_pt);
                let target_w_pt = (line.bbox.width * pt_scale).max(4.0);
                // Approximate Helvetica average glyph width (~0.52 * font_size) to set horizontal stretch Tz.
                let approx_glyph_w = (clean.len() as f32 * h_pt * 0.52).max(1.0);
                let tz = ((target_w_pt / approx_glyph_w) * 100.0).clamp(40.0, 250.0);
                let escaped = escape_pdf_literal(&clean);
                let _ = writeln!(
                    stream,
                    "/F1 {:.2} Tf {:.1} Tz 1 0 0 1 {:.2} {:.2} Tm ({escaped}) Tj",
                    h_pt, tz, x_pt, y_pt
                );
            }
            stream.push_str("ET\n");
        }

        let stream_bytes = stream.into_bytes();
        let mut content_obj =
            format!("<< /Length {} >>\nstream\n", stream_bytes.len()).into_bytes();
        content_obj.extend_from_slice(&stream_bytes);
        content_obj.extend_from_slice(b"endstream");
        objects[content_id] = content_obj;

        objects[page_id] = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /XObject << /Im0 {img_id} 0 R >> /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>",
            page_w_pt, page_h_pt
        )
        .into_bytes();
    }

    // Serialize complete PDF 1.4 with xref table.
    let mut out = Cursor::new(Vec::with_capacity(64 * 1024));
    out.get_mut().extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let mut offsets = vec![0usize; total_objs + 1];
    for id in 1..=total_objs {
        offsets[id] = out.get_ref().len();
        let header = format!("{id} 0 obj\n");
        out.get_mut().extend_from_slice(header.as_bytes());
        out.get_mut().extend_from_slice(&objects[id]);
        out.get_mut().extend_from_slice(b"\nendobj\n");
    }

    let xref_offset = out.get_ref().len();
    let mut trailer = String::new();
    let _ = writeln!(trailer, "xref\n0 {}", total_objs + 1);
    let _ = writeln!(trailer, "0000000000 65535 f ");
    for offset in offsets.iter().skip(1) {
        let _ = writeln!(trailer, "{offset:010} 00000 n ");
    }
    let _ = writeln!(
        trailer,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF",
        total_objs + 1
    );
    out.get_mut().extend_from_slice(trailer.as_bytes());
    Ok(out.into_inner())
}

fn sanitize_pdf_winansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\u{2013}' | '\u{2014}' => out.push('-'),
            '\u{2018}' | '\u{2019}' => out.push('\''),
            '\u{201C}' | '\u{201D}' => out.push('"'),
            '\u{2022}' => out.push('*'),
            c if (' '..='~').contains(&c) || ('\u{00A0}'..='\u{00FF}').contains(&c) => out.push(c),
            c if c.is_whitespace() => out.push(' '),
            _ => {}
        }
    }
    out
}

fn escape_pdf_literal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.chars() {
        match b {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BBox, OcrPreset, Quad, TextLine, TimingReport};
    use image::Rgb;

    #[test]
    fn generates_searchable_pdf_and_roundtrips_via_hayro() {
        let mut rgb = RgbImage::from_pixel(320, 180, Rgb([255, 255, 255]));
        for y in 40..90 {
            for x in 40..220 {
                rgb.put_pixel(x, y, Rgb([20, 30, 180]));
            }
        }
        let bbox = BBox::new(40.0, 40.0, 180.0, 50.0);
        let page = OcrPage {
            page_index: 0,
            width: 320,
            height: 180,
            skew_angle_deg: 0.0,
            detected_preset: OcrPreset::Screenshot,
            blocks: vec![],
            raw_lines: vec![TextLine {
                text: "Searchable PDF Test (2026)".to_string(),
                confidence: 0.99,
                bbox,
                quad: Quad::from_bbox(bbox),
                angle_deg: 0.0,
                escalated: false,
                is_formula_candidate: false,
            }],
            escalation_candidates: vec![],
            timing: TimingReport::default(),
        };

        let pdf_bytes = write_searchable_pdf(&[(page, DynamicImage::ImageRgb8(rgb))]).unwrap();
        let pdf_str = String::from_utf8_lossy(&pdf_bytes);
        assert!(pdf_str.starts_with("%PDF-1.4"));
        assert!(pdf_str.contains("3 Tr"));
        assert!(pdf_str.contains("Searchable PDF Test \\(2026\\)"));

        #[cfg(feature = "pdf")]
        {
            let mut rendered_pages = 0usize;
            let count = render_pdf_pages_streaming(pdf_bytes, 1.5, None, |idx, img| {
                assert_eq!(idx, 0);
                assert!(img.width() > 200 && img.height() > 100);
                // Center pixel of the blue box should render distinctly non-white!
                let px = img.to_rgb8().get_pixel(90, 60).0;
                assert!(px[0] < 100 && px[2] > 100, "unexpected pixel {px:?}");
                rendered_pages += 1;
                Ok(())
            })
            .unwrap();
            assert_eq!(count, 1);
            assert_eq!(rendered_pages, 1);
        }
    }
}
