//! Full-text and regex search across every content source in a Notebook:
//! text boxes, sticky notes, PDF extracted spans, recognized handwriting, flow text,
//! and (when present) OCR spans.

use crate::engine::richtext::CompiledQuery;
use crate::model::document::Notebook;

pub use crate::engine::richtext::FindOpts as SearchOpts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchSource {
    TextBox,
    StickyNote,
    PdfText,
    RecognizedInk,
    FlowText,
    PageBlock,
    OcrSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchHit {
    pub page_index: usize,
    pub snippet: String,
    /// Approximate page bounding rectangle in millimetres `[x0, y0, x1, y1]`.
    pub rect_mm: Option<[f32; 4]>,
    pub source: SearchSource,
    pub match_start: usize,
    pub match_end: usize,
}

fn make_snippet(text: &str, char_start: usize, char_end: usize) -> String {
    let s = char_start.saturating_sub(24);
    let max_take = (char_end + 24).saturating_sub(s);
    let mut out = String::with_capacity(max_take.min(96) + 6);
    if s > 0 {
        out.push('\u{2026}');
    }
    let mut it = text.chars().skip(s);
    for _ in 0..max_take {
        let Some(c) = it.next() else { break };
        out.push(if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c });
    }
    if it.next().is_some() {
        out.push('\u{2026}');
    }
    out
}

pub fn search_notebook(nb: &Notebook, query: &str, opts: SearchOpts) -> Result<Vec<SearchHit>, String> {
    search_notebook_limited(nb, query, opts, usize::MAX)
}

pub fn search_notebook_limited(
    nb: &Notebook,
    query: &str,
    opts: SearchOpts,
    max_hits: usize,
) -> Result<Vec<SearchHit>, String> {
    if query.is_empty() || max_hits == 0 {
        return Ok(Vec::new());
    }
    let compiled = CompiledQuery::compile(query, opts)?;
    let mut hits = Vec::new();
    let mut scratch = Vec::new();

    'scan: for (page_index, page) in nb.pages.iter().enumerate() {
        for b in &page.blocks {
            for text in [&b.text, &b.detail].into_iter().chain(b.rows.iter().flatten()) {
                compiled.find_into(text, &mut scratch);
                for &(start, end) in &scratch {
                    hits.push(SearchHit {
                        page_index,
                        snippet: make_snippet(text, start, end),
                        rect_mm: None,
                        source: SearchSource::PageBlock,
                        match_start: start,
                        match_end: end,
                    });
                    if hits.len() >= max_hits {
                        break 'scan;
                    }
                }
            }
        }
        for tb in &page.text_boxes {
            compiled.find_into(&tb.text, &mut scratch);
            for &(ms, me) in &scratch {
                hits.push(SearchHit {
                    page_index,
                    snippet: make_snippet(&tb.text, ms, me),
                    rect_mm: Some([tb.x, tb.y, tb.x + tb.width, tb.y + tb.height]),
                    source: SearchSource::TextBox,
                    match_start: ms,
                    match_end: me,
                });
                if hits.len() >= max_hits {
                    break 'scan;
                }
            }
        }
        for sn in &page.sticky_notes {
            compiled.find_into(&sn.text, &mut scratch);
            for &(ms, me) in &scratch {
                hits.push(SearchHit {
                    page_index,
                    snippet: make_snippet(&sn.text, ms, me),
                    rect_mm: Some([sn.x, sn.y, sn.x + sn.width, sn.y + sn.height]),
                    source: SearchSource::StickyNote,
                    match_start: ms,
                    match_end: me,
                });
                if hits.len() >= max_hits {
                    break 'scan;
                }
            }
        }
        let has_ocr = !page.ocr_spans.is_empty();
        for span in page.pdf_text_spans.iter() {
            // Match FIRST before running expensive char counts or bounding-box math.
            compiled.find_into(&span.text, &mut scratch);
            if scratch.is_empty() {
                continue;
            }
            let char_total = span.text.chars().count().max(1);
            let exact = span.offsets_mm.len() == char_total + 1;
            if !exact && has_ocr {
                continue;
            }
            let approx_w = (span.text.len() as f32 * span.font_size_pt * 0.21).max(4.0);
            let approx_h = if span.height_mm > 0.0 { span.height_mm } else { (span.font_size_pt * 0.42).max(3.5) };
            for &(ms, me) in &scratch {
                let (x0, x1) = if exact {
                    (span.x_mm + span.offsets_mm[ms.min(char_total)], span.x_mm + span.offsets_mm[me.min(char_total)])
                } else {
                    (span.x_mm + approx_w * (ms as f32 / char_total as f32), span.x_mm + approx_w * (me as f32 / char_total as f32))
                };
                hits.push(SearchHit {
                    page_index,
                    snippet: make_snippet(&span.text, ms, me),
                    rect_mm: Some([x0, span.y_mm, x1.max(x0 + 2.0), span.y_mm + approx_h]),
                    source: SearchSource::PdfText,
                    match_start: ms,
                    match_end: me,
                });
                if hits.len() >= max_hits {
                    break 'scan;
                }
            }
        }
        for span in &page.ocr_spans {
            compiled.find_into(&span.text, &mut scratch);
            if scratch.is_empty() {
                continue;
            }
            let char_total = span.text.chars().count().max(1);
            let span_w = (span.bounds.max_x - span.bounds.min_x).max(2.0);
            for &(ms, me) in &scratch {
                let x0 = span.bounds.min_x + span_w * (ms as f32 / char_total as f32);
                let x1 = span.bounds.min_x + span_w * (me as f32 / char_total as f32);
                hits.push(SearchHit {
                    page_index,
                    snippet: make_snippet(&span.text, ms, me),
                    rect_mm: Some([x0, span.bounds.min_y, x1.max(x0 + 2.0), span.bounds.max_y]),
                    source: SearchSource::OcrSpan,
                    match_start: ms,
                    match_end: me,
                });
                if hits.len() >= max_hits {
                    break 'scan;
                }
            }
        }
        for rec in &page.recognized_ink {
            compiled.find_into(&rec.text, &mut scratch);
            if scratch.is_empty() {
                continue;
            }
            let char_total = rec.text.chars().count().max(1);
            let span_w = (rec.bounds.max_x - rec.bounds.min_x).max(2.0);
            for &(ms, me) in &scratch {
                let x0 = rec.bounds.min_x + span_w * (ms as f32 / char_total as f32);
                let x1 = rec.bounds.min_x + span_w * (me as f32 / char_total as f32);
                hits.push(SearchHit {
                    page_index,
                    snippet: make_snippet(&rec.text, ms, me),
                    rect_mm: Some([x0, rec.bounds.min_y, x1.max(x0 + 2.0), rec.bounds.max_y]),
                    source: SearchSource::RecognizedInk,
                    match_start: ms,
                    match_end: me,
                });
                if hits.len() >= max_hits {
                    break 'scan;
                }
            }
        }
    }

    if hits.len() < max_hits && !nb.flow_text.is_empty() {
        compiled.find_into(&nb.flow_text, &mut scratch);
        for &(ms, me) in &scratch {
            hits.push(SearchHit {
                page_index: 0,
                snippet: make_snippet(&nb.flow_text, ms, me),
                rect_mm: None,
                source: SearchSource::FlowText,
                match_start: ms,
                match_end: me,
            });
            if hits.len() >= max_hits {
                break;
            }
        }
    }

    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{RgbaColor, StickyNote, TextBox};
    use crate::model::document::PdfTextSpan;
    use std::sync::Arc;
    use uuid::Uuid;

    #[test]
    fn search_covers_boxes_stickies_pdf_and_regex() {
        let mut nb = Notebook::new("S", None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb.pages[0].text_boxes.push(TextBox {
            id: Uuid::new_v4(),
            x: 10.0,
            y: 20.0,
            width: 80.0,
            height: 20.0,
            text: "Thermodynamics Equation 42".into(),
            font_size_pt: 12.0,
            color: RgbaColor::rgb(0, 0, 0),
            ..Default::default()
        });
        nb.pages[0].sticky_notes.push(StickyNote {
            id: Uuid::new_v4(),
            x: 40.0,
            y: 60.0,
            width: 30.0,
            height: 30.0,
            color: RgbaColor::rgb(255, 235, 120),
            text: "Review equation 99 tomorrow".into(),
            ..Default::default()
        });
        Arc::make_mut(&mut nb.pages[0].pdf_text_spans).push(PdfTextSpan {
            x_mm: 15.0,
            y_mm: 100.0,
            font_size_pt: 11.0,
            text: "Section 12.4 Entropy".into(),
            ..Default::default()
        });

        let plain = search_notebook(&nb, "equation", SearchOpts::default()).unwrap();
        assert_eq!(plain.len(), 2);

        let rx = search_notebook(&nb, r"\b\d{2}\b", SearchOpts { regex: true, ..Default::default() }).unwrap();
        assert_eq!(rx.len(), 3);
        assert!(rx[0].rect_mm.is_some());

        assert!(search_notebook(&nb, "(unclosed", SearchOpts { regex: true, ..Default::default() }).is_err());

        let capped = search_notebook_limited(&nb, "equation", SearchOpts::default(), 1).unwrap();
        assert_eq!(capped.len(), 1);
        assert_eq!(capped[0], plain[0]);
        assert!(search_notebook_limited(&nb, "equation", SearchOpts::default(), 0).unwrap().is_empty());
    }
}


/// Result returned by unified cross-notebook + attachment archive search (Evernote workflow).
#[derive(Debug, Clone, PartialEq)]
pub struct UnifiedArchiveHit {
    pub notebook_id: uuid::Uuid,
    pub notebook_title: String,
    pub hit: SearchHit,
}

/// Search across multiple notebooks (notes, PDF text, OCR spans, recognized ink, blocks, flow text)
/// through one query interface.
pub fn unified_archive_search(
    notebooks: &[&Notebook],
    query: &str,
    opts: SearchOpts,
    max_hits: usize,
) -> Result<Vec<UnifiedArchiveHit>, String> {
    if query.is_empty() || max_hits == 0 {
        return Ok(Vec::new());
    }
    if notebooks.len() >= 16 && max_hits > 32 {
        use rayon::prelude::*;
        let per_nb: Vec<Result<Vec<UnifiedArchiveHit>, String>> = notebooks
            .par_iter()
            .map(|&nb| {
                search_notebook_limited(nb, query, opts, max_hits).map(|hits| {
                    hits.into_iter()
                        .map(|hit| UnifiedArchiveHit {
                            notebook_id: nb.id,
                            notebook_title: nb.title.clone(),
                            hit,
                        })
                        .collect()
                })
            })
            .collect();
        let mut results = Vec::new();
        for res in per_nb {
            for item in res? {
                results.push(item);
                if results.len() >= max_hits {
                    return Ok(results);
                }
            }
        }
        return Ok(results);
    }
    let mut results = Vec::new();
    for &nb in notebooks {
        let remaining = max_hits.saturating_sub(results.len());
        if remaining == 0 {
            break;
        }
        for hit in search_notebook_limited(nb, query, opts, remaining)? {
            results.push(UnifiedArchiveHit {
                notebook_id: nb.id,
                notebook_title: nb.title.clone(),
                hit,
            });
            if results.len() >= max_hits {
                return Ok(results);
            }
        }
    }
    Ok(results)
}
