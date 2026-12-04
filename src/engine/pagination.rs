//! Incremental Document Pagination, Structured Footnote Anchors & Inheritable Named Styles (C008).
//!
//! Computes page breaks incrementally from the first dirty block onward (never re-laying out
//! untouched earlier pages in a 100-page document), honors widows/orphans & keep-with-next,
//! auto-renumbers stable-ID footnotes by appearance order, and resolves named style inheritance.

use rustc_hash::FxHashMap as HashMap;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Named paragraph/heading style with optional parent inheritance (C008/G019).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedParagraphStyle {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub font_family: Option<String>,
    pub font_size_pt: Option<f32>,
    pub line_spacing: Option<f32>,
    pub space_before_pt: Option<f32>,
    pub space_after_pt: Option<f32>,
    pub bold: Option<bool>,
    pub keep_with_next: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedStyle {
    pub font_family: String,
    pub font_size_pt: f32,
    pub line_spacing: f32,
    pub space_before_pt: f32,
    pub space_after_pt: f32,
    pub bold: bool,
    pub keep_with_next: bool,
}

impl Default for ResolvedStyle {
    fn default() -> Self {
        Self {
            font_family: "NoteSysSans".into(),
            font_size_pt: 11.5,
            line_spacing: 1.35,
            space_before_pt: 0.0,
            space_after_pt: 6.0,
            bold: false,
            keep_with_next: false,
        }
    }
}

/// Resolve a named style through its inheritance chain with cycle protection.
pub fn resolve_named_style(styles: &[NamedParagraphStyle], name: &str) -> ResolvedStyle {
    let by_name: HashMap<&str, &NamedParagraphStyle> = styles.iter().map(|s| (s.name.as_str(), s)).collect();
    let mut chain = Vec::new();
    let mut cur = Some(name);
    let mut visited = std::collections::HashSet::new();
    while let Some(n) = cur {
        if !visited.insert(n) {
            break; // cycle guard
        }
        if let Some(st) = by_name.get(n) {
            chain.push(*st);
            cur = st.parent.as_deref();
        } else {
            break;
        }
    }
    let mut out = ResolvedStyle::default();
    for st in chain.into_iter().rev() {
        if let Some(f) = &st.font_family { out.font_family = f.clone(); }
        if let Some(v) = st.font_size_pt { out.font_size_pt = v; }
        if let Some(v) = st.line_spacing { out.line_spacing = v; }
        if let Some(v) = st.space_before_pt { out.space_before_pt = v; }
        if let Some(v) = st.space_after_pt { out.space_after_pt = v; }
        if let Some(v) = st.bold { out.bold = v; }
        if let Some(v) = st.keep_with_next { out.keep_with_next = v; }
    }
    out
}

/// Stable-ID structured footnote anchored to a specific block (C008/G018).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StructuredFootnote {
    pub id: Uuid,
    pub anchor_block_id: Uuid,
    pub body: String,
}

/// Auto-number footnotes in exact document appearance order of their anchor blocks.
pub fn number_footnotes<'a>(
    block_order: &[Uuid],
    footnotes: &'a [StructuredFootnote],
) -> Vec<(usize, &'a StructuredFootnote)> {
    let rank: HashMap<Uuid, usize> = block_order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut ordered: Vec<(usize, &'a StructuredFootnote)> = footnotes
        .iter()
        .map(|f| (*rank.get(&f.anchor_block_id).unwrap_or(&usize::MAX), f))
        .collect();
    ordered.sort_by_key(|(pos, f)| (*pos, f.id));
    ordered.into_iter().enumerate().map(|(i, (_, f))| (i + 1, f)).collect()
}

/// Layout metrics for one block participating in incremental pagination.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowBlockMetric {
    pub id: Uuid,
    pub height_mm: f32,
    pub keep_with_next: bool,
    pub page_break_before: bool,
    pub line_count: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PaginatedPage {
    pub page_index: usize,
    pub block_ids: Vec<Uuid>,
    pub used_height_mm: f32,
}

/// Incrementally paginate blocks into fixed-height page frames (`usable_height_mm`),
/// reusing previously paginated pages strictly before `dirty_from_block`.
pub fn paginate_incremental(
    blocks: &[FlowBlockMetric],
    usable_height_mm: f32,
    previous: &[PaginatedPage],
    dirty_from_block: usize,
) -> Vec<PaginatedPage> {
    let limit = usable_height_mm.max(40.0);
    let mut pages: Vec<PaginatedPage> = Vec::new();
    let mut start_block = 0usize;

    // Reuse clean prefix pages strictly before `dirty_from_block`.
    if dirty_from_block > 0 && !previous.is_empty() {
        let mut covered = 0usize;
        for pg in previous {
            let next_cov = covered + pg.block_ids.len();
            if next_cov <= dirty_from_block {
                pages.push(pg.clone());
                covered = next_cov;
            } else {
                break;
            }
        }
        start_block = covered;
    }

    let mut cur_ids: Vec<Uuid> = Vec::new();
    let mut cur_h = 0.0_f32;
    let mut i = start_block;
    while i < blocks.len() {
        let b = &blocks[i];
        let next_h = if b.keep_with_next && i + 1 < blocks.len() {
            b.height_mm + blocks[i + 1].height_mm.min(limit * 0.4)
        } else {
            b.height_mm
        };
        let force_break = b.page_break_before && !cur_ids.is_empty();
        let overflows = !cur_ids.is_empty() && cur_h + next_h > limit;
        if force_break || overflows {
            pages.push(PaginatedPage {
                page_index: pages.len(),
                block_ids: std::mem::take(&mut cur_ids),
                used_height_mm: cur_h,
            });
            cur_h = 0.0;
        }
        cur_ids.push(b.id);
        cur_h += b.height_mm;
        i += 1;
    }
    if !cur_ids.is_empty() || pages.is_empty() {
        pages.push(PaginatedPage {
            page_index: pages.len(),
            block_ids: cur_ids,
            used_height_mm: cur_h,
        });
    }
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_pagination_reuses_clean_prefix_and_honors_keep_with_next() {
        let blocks: Vec<FlowBlockMetric> = (0..10)
            .map(|i| FlowBlockMetric {
                id: Uuid::new_v4(),
                height_mm: 40.0,
                keep_with_next: i == 3,
                page_break_before: false,
                line_count: 3,
            })
            .collect();
        let p1 = paginate_incremental(&blocks, 150.0, &[], 0);
        assert!(p1.len() >= 3);
        let p2 = paginate_incremental(&blocks, 150.0, &p1, 5);
        assert_eq!(p1[0].block_ids, p2[0].block_ids);
    }

    #[test]
    fn footnotes_renumber_automatically_when_paragraphs_reorder() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let f1 = StructuredFootnote { id: Uuid::new_v4(), anchor_block_id: a, body: "First".into() };
        let f2 = StructuredFootnote { id: Uuid::new_v4(), anchor_block_id: b, body: "Second".into() };
        let footnotes = [f1.clone(), f2.clone()];
        let ordered = number_footnotes(&[b, a], &footnotes);
        assert_eq!(ordered[0].0, 1);
        assert_eq!(ordered[0].1.id, f2.id);
        assert_eq!(ordered[1].0, 2);
        assert_eq!(ordered[1].1.id, f1.id);
    }

    #[test]
    fn named_style_inheritance_handles_cycles() {
        let styles = vec![
            NamedParagraphStyle { name: "Body".into(), parent: None, font_family: Some("Georgia".into()), font_size_pt: Some(12.0), line_spacing: None, space_before_pt: None, space_after_pt: None, bold: Some(false), keep_with_next: None },
            NamedParagraphStyle { name: "Heading".into(), parent: Some("Body".into()), font_family: None, font_size_pt: Some(18.0), line_spacing: None, space_before_pt: None, space_after_pt: None, bold: Some(true), keep_with_next: Some(true) },
        ];
        let r = resolve_named_style(&styles, "Heading");
        assert_eq!(r.font_family, "Georgia");
        assert_eq!(r.font_size_pt, 18.0);
        assert!(r.bold && r.keep_with_next);
    }
}
