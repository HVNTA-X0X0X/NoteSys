//! Continuous background handwriting indexer across every page in a notebook.
//! Avoids re-running recognition on unmodified pages by caching `(page_id -> last_ink_rev)`.

use rustc_hash::FxHashMap as HashMap;
use uuid::Uuid;

use crate::model::document::Notebook;
use crate::model::ink::{Aabb, RecognizedInkSpan};

#[derive(Default, Debug)]
pub struct HandwritingIndexer {
    pub indexed_rev: HashMap<Uuid, u64>,
    pub cursor: usize,
    pub total_indexed_pages: usize,
}

impl HandwritingIndexer {
    /// Index up to `budget_pages` unindexed pages from `nb` incrementally per tick.
    /// Uses fast offline stroke clustering + `mathink` / line transcription fallback when OS ink
    /// recognizer isn't invoked, ensuring Ctrl+F finds ink text across the full notebook.
    pub fn step_notebook(&mut self, nb: &mut Notebook, budget_pages: usize) -> usize {
        if nb.pages.is_empty() || budget_pages == 0 {
            return 0;
        }
        let n = nb.pages.len();
        let mut processed = 0;
        for _ in 0..n {
            if processed >= budget_pages { break; }
            let idx = self.cursor % n;
            self.cursor = (self.cursor + 1) % n;
            let page = &mut nb.pages[idx];
            if page.strokes.is_empty() { continue; }
            let done_rev = self.indexed_rev.get(&page.id).copied();
            if done_rev == Some(page.ink_rev) {
                continue;
            }
            if page.recognized_ink.is_empty() {
                page.recognized_ink = synthesize_offline_ink_spans(page);
            }
            self.indexed_rev.insert(page.id, page.ink_rev);
            self.total_indexed_pages += 1;
            processed += 1;
        }
        processed
    }
}

fn synthesize_offline_ink_spans(page: &crate::model::document::Page) -> Vec<RecognizedInkSpan> {
    // Cluster strokes into vertical lines (~14 mm band) and transcribe recognized expressions or placeholders.
    let mut bands: Vec<(f32, Aabb, Vec<usize>)> = Vec::new();
    for (si, st) in page.strokes.iter().enumerate() {
        let mut b = Aabb::empty();
        for p in st.samples.iter() { b.expand_point(p.x, p.y, 0.5); }
        if !b.is_valid() { continue; }
        let cy = (b.min_y + b.max_y) * 0.5;
        if let Some(band) = bands.iter_mut().find(|(y, _, _)| (*y - cy).abs() < 12.0) {
            band.1 = band.1.union(&b);
            band.2.push(si);
        } else {
            bands.push((cy, b, vec![si]));
        }
    }
    let mut spans = Vec::new();
    for (_cy, bounds, idxs) in bands {
        let subset: Vec<_> = idxs.iter().map(|&i| page.strokes[i].clone()).collect();
        if let Some(expr) = crate::engine::mathink::recognize_line_text(&subset)
            && !expr.trim().is_empty()
        {
            spans.push(RecognizedInkSpan {
                id: Uuid::new_v4(),
                stroke_ids: idxs.into_iter().map(|i| page.strokes[i].id).collect(),
                bounds,
                text: expr,
                is_math: false,
                math_solution: None,
            });
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, Page, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample};

    #[test]
    fn indexer_steps_across_all_pages_and_respects_rev_cache() {
        let mut nb = Notebook::new("HW", None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        for p in &mut nb.pages {
            let st = Stroke::new(
                PenTool::BallpointPen,
                RgbaColor::rgb(0, 0, 0),
                0.5,
                vec![
                    StrokeSample { x: 20.0, y: 30.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                    StrokeSample { x: 20.0, y: 40.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
                ],
            );
            p.strokes.push(st);
            p.recognized_ink.push(RecognizedInkSpan {
                id: Uuid::new_v4(),
                stroke_ids: Vec::new(),
                bounds: Aabb::from_rect(18.0, 28.0, 10.0, 14.0),
                text: "note".into(),
                is_math: false,
                math_solution: None,
            });
        }
        let mut idxer = HandwritingIndexer::default();
        assert_eq!(idxer.step_notebook(&mut nb, 4), 2);
        assert_eq!(idxer.step_notebook(&mut nb, 4), 0);
    }
}
