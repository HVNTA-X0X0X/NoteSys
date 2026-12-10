//! Incremental paragraph layout cache & automatic page pagination.

use std::collections::HashMap;

use crate::document::{Paragraph, ParagraphKind, TextDocument};
use crate::grapheme::grapheme_count;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageMetrics {
    pub content_width_pt: f32,
    pub content_height_pt: f32,
    pub base_font_pt: f32,
    pub line_height_mult: f32,
    pub paragraph_spacing_pt: f32,
}

impl Default for PageMetrics {
    fn default() -> Self {
        Self {
            content_width_pt: 468.0,
            content_height_pt: 700.0,
            base_font_pt: 16.0,
            line_height_mult: 1.45,
            paragraph_spacing_pt: 8.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct CachedLayout {
    rev: u64,
    lines: usize,
    height_pt: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaginatedPage {
    pub page_index: usize,
    pub paragraph_indices: Vec<usize>,
    pub line_count: usize,
    pub used_height_pt: f32,
}

/// Incremental layout & pagination engine avoiding full-document reflow per keystroke.
#[derive(Debug, Default)]
pub struct PaginationEngine {
    last_metrics: Option<PageMetrics>,
    cache: HashMap<u64, CachedLayout>,
    pub last_recomputed_paragraphs: usize,
}

impl PaginationEngine {
    pub fn paginate(&mut self, doc: &TextDocument, metrics: PageMetrics) -> Vec<PaginatedPage> {
        if self.last_metrics != Some(metrics) {
            self.cache.clear();
            self.last_metrics = Some(metrics);
        }
        let mut recomputed = 0usize;
        let mut pages = vec![PaginatedPage {
            page_index: 0,
            paragraph_indices: Vec::new(),
            line_count: 0,
            used_height_pt: 0.0,
        }];

        for (idx, para) in doc.paragraphs.iter().enumerate() {
            if para.kind == ParagraphKind::PageBreak {
                let next_idx = pages.len();
                pages.push(PaginatedPage {
                    page_index: next_idx,
                    paragraph_indices: Vec::new(),
                    line_count: 0,
                    used_height_pt: 0.0,
                });
                continue;
            }
            let measured = match self.cache.get(&para.id).copied() {
                Some(hit) if hit.rev == para.rev => hit,
                _ => {
                    recomputed += 1;
                    let next = measure_paragraph(para, metrics);
                    self.cache.insert(para.id, next);
                    next
                }
            };
            let height_pt = measured.height_pt;
            let need_new_page = pages
                .last()
                .is_some_and(|c| !c.paragraph_indices.is_empty() && c.used_height_pt + height_pt > metrics.content_height_pt);
            if need_new_page {
                let next_idx = pages.len();
                pages.push(PaginatedPage {
                    page_index: next_idx,
                    paragraph_indices: vec![idx],
                    line_count: measured.lines,
                    used_height_pt: height_pt,
                });
            } else if let Some(current) = pages.last_mut() {
                current.paragraph_indices.push(idx);
                current.line_count += measured.lines;
                current.used_height_pt += height_pt;
            }
        }
        self.last_recomputed_paragraphs = recomputed;
        pages
    }
}

fn measure_paragraph(para: &Paragraph, m: PageMetrics) -> CachedLayout {
    let font_pt = match para.kind {
        ParagraphKind::Heading(1) => m.base_font_pt * 1.65,
        ParagraphKind::Heading(2) => m.base_font_pt * 1.35,
        ParagraphKind::Heading(3) => m.base_font_pt * 1.15,
        ParagraphKind::Heading(_) => m.base_font_pt * 1.05,
        ParagraphKind::CodeBlock { .. } => m.base_font_pt * 0.88,
        _ => m.base_font_pt,
    };
    let line_h = font_pt * m.line_height_mult;
    let avg_glyph_w = (font_pt * 0.54).max(4.0);
    let chars_per_line = (m.content_width_pt / avg_glyph_w).floor().max(8.0) as usize;

    let mut lines = if para.text.is_empty() {
        1
    } else {
        grapheme_count(&para.text).div_ceil(chars_per_line).max(1)
    };
    if let Some(table) = &para.table {
        lines += table.rows.len();
    }
    let inline_extra: f32 = para
        .inline_objects
        .iter()
        .map(|(_, obj)| match obj {
            crate::document::InlineObject::Image { height_pt, .. } => *height_pt,
            crate::document::InlineObject::Equation { display_mode, .. } => {
                if *display_mode { font_pt * 2.2 } else { 0.0 }
            }
            crate::document::InlineObject::Attachment { .. } => font_pt * 1.5,
        })
        .sum();

    CachedLayout {
        rev: para.rev,
        lines,
        height_pt: lines as f32 * line_h + inline_extra + m.paragraph_spacing_pt,
    }
}
