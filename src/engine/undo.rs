use std::collections::VecDeque;

use uuid::Uuid;

use crate::model::document::Page;
use crate::model::ink::{PageImage, Stroke, TextBox, VectorShape};

const MAX_UNDO_DEPTH: usize = 120;
/// Cap heavy full-page snapshots so NoteSys stays well inside the <= 150 MiB RSS target.
const MAX_PAGE_SNAPSHOTS: usize = 8;
/// Hard byte budget for in-memory undo/redo history (24 MiB) so large notebooks never spike RAM.
const MAX_UNDO_BYTES: usize = 24 * 1024 * 1024;

#[derive(Debug, Clone)]
enum UndoEntry {
    PageSnapshot { page_index: usize, page: Box<Page> },
    PushStroke { page_index: usize, page_id: Uuid, stroke: Stroke },
    /// Lightweight delta for erasing a subset of strokes without cloning the full page.
    RemoveStrokes { page_index: usize, page_id: Uuid, removed: Vec<(usize, Stroke)> },
    /// Compact delta for split-eraser or stroke transforms.
    ReplaceStrokes { page_index: usize, page_id: Uuid, before: Vec<(usize, Stroke)>, after_ids: Vec<Uuid> },
    /// Compact delta for moving/resizing/editing a single TextBox.
    UpsertTextBox { page_index: usize, page_id: Uuid, before: Option<TextBox>, after: Option<TextBox> },
    /// Compact delta for moving/scaling/rotating/cropping a single PageImage.
    UpsertImage { page_index: usize, page_id: Uuid, before: Option<PageImage>, after: Option<PageImage> },
    /// Compact delta for reshaping/moving/deleting a single VectorShape.
    UpsertShape { page_index: usize, page_id: Uuid, before: Option<VectorShape>, after: Option<VectorShape> },
}

impl UndoEntry {
    fn page_id(&self) -> Uuid {
        match self {
            UndoEntry::PageSnapshot { page, .. } => page.id,
            UndoEntry::PushStroke { page_id, .. }
            | UndoEntry::RemoveStrokes { page_id, .. }
            | UndoEntry::ReplaceStrokes { page_id, .. }
            | UndoEntry::UpsertTextBox { page_id, .. }
            | UndoEntry::UpsertImage { page_id, .. }
            | UndoEntry::UpsertShape { page_id, .. } => *page_id,
        }
    }

    fn approx_bytes(&self) -> usize {
        match self {
            UndoEntry::PageSnapshot { page, .. } => {
                let strokes: usize = page.strokes.iter().map(|s| 128 + s.samples.len() * 24).sum();
                1024
                    + strokes
                    + page.text_boxes.len() * 256
                    + page.shapes.len() * 256
                    + page.images.len() * 128
                    + page.pdf_text_spans.len() * 64
                    + page.ocr_spans.len() * 64
            }
            UndoEntry::PushStroke { stroke, .. } => 128 + stroke.samples.len() * 24,
            UndoEntry::RemoveStrokes { removed, .. } => {
                64 + removed.iter().map(|(_, s)| 128 + s.samples.len() * 24).sum::<usize>()
            }
            UndoEntry::ReplaceStrokes { before, after_ids, .. } => {
                64 + before.iter().map(|(_, s)| 128 + s.samples.len() * 24).sum::<usize>()
                    + after_ids.len() * 16
            }
            UndoEntry::UpsertTextBox { .. }
            | UndoEntry::UpsertImage { .. }
            | UndoEntry::UpsertShape { .. } => 512,
        }
    }
}

/// Object-level difference entry used by the Visual Document Time Machine (C002/F320).
#[derive(Debug, Clone)]
pub enum ObjectDiffItem {
    Stroke { id: Uuid, summary: String, stroke: Stroke },
    TextBox { id: Uuid, summary: String, text_box: TextBox },
    Shape { id: Uuid, summary: String, shape: VectorShape },
    Image { id: Uuid, summary: String, image: PageImage },
}

impl ObjectDiffItem {
    pub fn id(&self) -> Uuid {
        match self {
            Self::Stroke { id, .. } | Self::TextBox { id, .. } | Self::Shape { id, .. } | Self::Image { id, .. } => *id,
        }
    }
    pub fn kind_label(&self) -> &'static str {
        match self {
            Self::Stroke { .. } => "Ink Stroke",
            Self::TextBox { .. } => "Text Box",
            Self::Shape { .. } => "Vector Shape",
            Self::Image { .. } => "Image",
        }
    }
    pub fn summary(&self) -> &str {
        match self {
            Self::Stroke { summary, .. }
            | Self::TextBox { summary, .. }
            | Self::Shape { summary, .. }
            | Self::Image { summary, .. } => summary,
        }
    }
}

/// Compute object-level differences between an older revision of a page and the current page so the
/// user can selectively restore a single deleted or modified stroke, text box, shape, or image.
pub fn diff_page_objects(older: &Page, current: &Page) -> Vec<ObjectDiffItem> {
    use rustc_hash::FxHashMap;
    let mut diffs = Vec::new();
    let cur_strokes: FxHashMap<Uuid, &Stroke> = current.strokes.iter().map(|c| (c.id, c)).collect();
    for s in &older.strokes {
        let changed = cur_strokes
            .get(&s.id)
            .is_none_or(|c| c.samples.len() != s.samples.len() || c.color != s.color || (c.base_width_mm - s.base_width_mm).abs() > 1e-3);
        if changed {
            diffs.push(ObjectDiffItem::Stroke {
                id: s.id,
                summary: format!("{:?} stroke ({} pts)", s.tool, s.samples.len()),
                stroke: s.clone(),
            });
        }
    }
    let cur_boxes: FxHashMap<Uuid, &TextBox> = current.text_boxes.iter().map(|c| (c.id, c)).collect();
    for tb in &older.text_boxes {
        let changed = cur_boxes
            .get(&tb.id)
            .is_none_or(|c| c.text != tb.text || (c.x - tb.x).abs() > 0.2 || (c.y - tb.y).abs() > 0.2);
        if changed {
            let preview: String = tb.text.chars().take(42).collect();
            diffs.push(ObjectDiffItem::TextBox {
                id: tb.id,
                summary: format!("Text: \"{}\"", preview.replace('\n', " ")),
                text_box: tb.clone(),
            });
        }
    }
    let cur_shapes: FxHashMap<Uuid, &VectorShape> = current.shapes.iter().map(|c| (c.id, c)).collect();
    for sh in &older.shapes {
        let changed = cur_shapes
            .get(&sh.id)
            .is_none_or(|c| c.points != sh.points || c.stroke_color != sh.stroke_color);
        if changed {
            diffs.push(ObjectDiffItem::Shape {
                id: sh.id,
                summary: format!("{:?} shape ({} pts)", sh.kind, sh.points.len()),
                shape: sh.clone(),
            });
        }
    }
    let cur_images: FxHashMap<Uuid, &PageImage> = current.images.iter().map(|c| (c.id, c)).collect();
    for im in &older.images {
        let changed = cur_images
            .get(&im.id)
            .is_none_or(|c| (c.x - im.x).abs() > 0.2 || (c.y - im.y).abs() > 0.2 || (c.width - im.width).abs() > 0.2 || (c.rotation_deg - im.rotation_deg).abs() > 0.2);
        if changed {
            diffs.push(ObjectDiffItem::Image {
                id: im.id,
                summary: format!("Image {} ({:.0}×{:.0} mm)", im.asset_name, im.width, im.height),
                image: im.clone(),
            });
        }
    }
    diffs
}

/// Restore one single object from an older revision onto `target_page` without rolling back newer edits.
pub fn restore_single_object(target_page: &mut Page, item: &ObjectDiffItem) {
    match item {
        ObjectDiffItem::Stroke { id, stroke, .. } => {
            if let Some(slot) = target_page.strokes.iter_mut().find(|s| s.id == *id) {
                *slot = stroke.clone();
            } else {
                target_page.strokes.push(stroke.clone());
            }
            target_page.bump_ink();
        }
        ObjectDiffItem::TextBox { id, text_box, .. } => {
            if let Some(slot) = target_page.text_boxes.iter_mut().find(|t| t.id == *id) {
                *slot = text_box.clone();
            } else {
                target_page.text_boxes.push(text_box.clone());
            }
            target_page.bump_dirty();
        }
        ObjectDiffItem::Shape { id, shape, .. } => {
            if let Some(slot) = target_page.shapes.iter_mut().find(|s| s.id == *id) {
                *slot = shape.clone();
            } else {
                target_page.shapes.push(shape.clone());
            }
            target_page.bump_shape();
        }
        ObjectDiffItem::Image { id, image, .. } => {
            if let Some(slot) = target_page.images.iter_mut().find(|im| im.id == *id) {
                *slot = image.clone();
            } else {
                target_page.images.push(image.clone());
            }
            target_page.bump_dirty();
        }
    }
}

/// Per-document Undo/Redo stack storing `VecDeque` entries with lightweight deltas for
/// single stroke appends and full page snapshots for complex edits.
#[derive(Debug, Clone, Default)]
pub struct UndoStack {
    undo_frames: VecDeque<UndoEntry>,
    redo_frames: VecDeque<UndoEntry>,
}

impl UndoStack {
    fn total_undo_bytes(&self) -> usize {
        self.undo_frames.iter().map(UndoEntry::approx_bytes).sum()
    }

    fn enforce_limits(&mut self) {
        while self.undo_frames.len() > MAX_UNDO_DEPTH {
            self.undo_frames.pop_front();
        }
        let mut snapshots = self
            .undo_frames
            .iter()
            .filter(|e| matches!(e, UndoEntry::PageSnapshot { .. }))
            .count();
        while snapshots > MAX_PAGE_SNAPSHOTS {
            if let Some(pos) = self
                .undo_frames
                .iter()
                .position(|e| matches!(e, UndoEntry::PageSnapshot { .. }))
            {
                self.undo_frames.remove(pos);
                snapshots -= 1;
            } else {
                break;
            }
        }
        let mut total = self.total_undo_bytes();
        while self.undo_frames.len() > 1 && total > MAX_UNDO_BYTES {
            if let Some(dropped) = self.undo_frames.pop_front() {
                total = total.saturating_sub(dropped.approx_bytes());
            } else {
                break;
            }
        }
    }

    pub fn push(&mut self, page_index: usize, page_before: Page) {
        self.undo_frames.push_back(UndoEntry::PageSnapshot { page_index, page: Box::new(page_before) });
        self.enforce_limits();
        self.redo_frames.clear();
        self.redo_frames.shrink_to_fit();
    }

    pub fn push_stroke(&mut self, page_index: usize, page_id: Uuid, stroke: Stroke) {
        self.undo_frames.push_back(UndoEntry::PushStroke { page_index, page_id, stroke });
        self.enforce_limits();
        self.redo_frames.clear();
        self.redo_frames.shrink_to_fit();
    }

    /// Record removed strokes as a compact delta (stores original indices + strokes, not the whole page).
    pub fn push_removed_strokes(&mut self, page_index: usize, page_id: Uuid, removed: Vec<(usize, Stroke)>) {
        if removed.is_empty() {
            return;
        }
        self.undo_frames.push_back(UndoEntry::RemoveStrokes { page_index, page_id, removed });
        self.enforce_limits();
        self.redo_frames.clear();
        self.redo_frames.shrink_to_fit();
    }

    pub fn push_textbox_delta(&mut self, page_index: usize, page_id: Uuid, before: Option<TextBox>, after: Option<TextBox>) {
        self.push_entry(UndoEntry::UpsertTextBox { page_index, page_id, before, after });
    }

    pub fn push_image_delta(&mut self, page_index: usize, page_id: Uuid, before: Option<PageImage>, after: Option<PageImage>) {
        self.push_entry(UndoEntry::UpsertImage { page_index, page_id, before, after });
    }

    pub fn push_shape_delta(&mut self, page_index: usize, page_id: Uuid, before: Option<VectorShape>, after: Option<VectorShape>) {
        self.push_entry(UndoEntry::UpsertShape { page_index, page_id, before, after });
    }

    pub fn push_replace_strokes(&mut self, page_index: usize, page_id: Uuid, before: Vec<(usize, Stroke)>, after_ids: Vec<Uuid>) {
        self.push_entry(UndoEntry::ReplaceStrokes { page_index, page_id, before, after_ids });
    }

    fn push_entry(&mut self, entry: UndoEntry) {
        self.undo_frames.push_back(entry);
        self.enforce_limits();
        self.redo_frames.clear();
        self.redo_frames.shrink_to_fit();
    }

    /// Return all stored full-page snapshots for a given page ID (newest first) for Visual Time Machine diffs.
    pub fn snapshots_for_page(&self, page_id: Uuid) -> Vec<&Page> {
        self.undo_frames
            .iter()
            .rev()
            .filter_map(|e| match e {
                UndoEntry::PageSnapshot { page, .. } if page.id == page_id => Some(page.as_ref()),
                _ => None,
            })
            .collect()
    }

    /// Page-local undo (C002/F245): undo the most recent edit belonging to `target_page_id`
    /// without rolling back unrelated edits on other pages.
    pub fn undo_for_page(&mut self, pages: &mut [Page], target_page_id: Uuid) -> Option<usize> {
        let pos = self.undo_frames.iter().rposition(|e| e.page_id() == target_page_id)?;
        let entry = self.undo_frames.remove(pos)?;
        self.apply_undo_entry(entry, pages)
    }

    /// Page-local redo (C002/F245): redo the most recent undone edit belonging to `target_page_id`.
    pub fn redo_for_page(&mut self, pages: &mut [Page], target_page_id: Uuid) -> Option<usize> {
        let pos = self.redo_frames.iter().rposition(|e| e.page_id() == target_page_id)?;
        let entry = self.redo_frames.remove(pos)?;
        self.apply_redo_entry(entry, pages)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_frames.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_frames.is_empty()
    }

    fn find_page(pages: &[Page], hint: usize, page_id: Uuid) -> Option<usize> {
        if pages.get(hint).is_some_and(|p| p.id == page_id) {
            Some(hint)
        } else {
            pages.iter().position(|p| p.id == page_id)
        }
    }

    fn apply_undo_entry(&mut self, entry: UndoEntry, pages: &mut [Page]) -> Option<usize> {
        match entry {
            UndoEntry::PageSnapshot { page_index, page: snapshot } => {
                let idx = Self::find_page(pages, page_index, snapshot.id)?;
                let mut restored = *snapshot;
                restored.bump_ink();
                restored.bump_shape();
                let current = std::mem::replace(&mut pages[idx], restored);
                self.redo_frames.push_back(UndoEntry::PageSnapshot { page_index: idx, page: Box::new(current) });
                Some(idx)
            }
            UndoEntry::PushStroke { page_index, page_id, stroke } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                let removed = if page.strokes.last().is_some_and(|s| s.id == stroke.id) {
                    page.strokes.pop()
                } else if let Some(pos) = page.strokes.iter().rposition(|s| s.id == stroke.id) {
                    Some(page.strokes.remove(pos))
                } else {
                    None
                };
                let restored_stroke = removed.unwrap_or(stroke);
                page.bump_ink();
                self.redo_frames.push_back(UndoEntry::PushStroke {
                    page_index: idx,
                    page_id,
                    stroke: restored_stroke,
                });
                Some(idx)
            }
            UndoEntry::RemoveStrokes { page_index, page_id, mut removed } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                removed.sort_by_key(|(i, _)| *i);
                let page = &mut pages[idx];
                for (orig_i, stroke) in &removed {
                    let pos = (*orig_i).min(page.strokes.len());
                    page.strokes.insert(pos, stroke.clone());
                }
                page.bump_ink();
                self.redo_frames.push_back(UndoEntry::RemoveStrokes {
                    page_index: idx,
                    page_id,
                    removed,
                });
                Some(idx)
            }
            UndoEntry::ReplaceStrokes { page_index, page_id, mut before, after_ids } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                let mut saved_after = Vec::new();
                for aid in &after_ids {
                    if let Some(p) = page.strokes.iter().position(|s| s.id == *aid) {
                        saved_after.push((p, page.strokes.remove(p)));
                    }
                }
                let restored_ids: Vec<Uuid> = before.iter().map(|(_, s)| s.id).collect();
                before.sort_by_key(|(i, _)| *i);
                for (orig_i, stroke) in before {
                    let pos = orig_i.min(page.strokes.len());
                    page.strokes.insert(pos, stroke);
                }
                page.bump_ink();
                self.redo_frames.push_back(UndoEntry::ReplaceStrokes {
                    page_index: idx,
                    page_id,
                    before: saved_after,
                    after_ids: restored_ids,
                });
                Some(idx)
            }
            UndoEntry::UpsertTextBox { page_index, page_id, before, after } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                if let Some(a) = &after {
                    page.text_boxes.retain(|t| t.id != a.id);
                }
                if let Some(b) = &before {
                    if let Some(slot) = page.text_boxes.iter_mut().find(|t| t.id == b.id) {
                        *slot = b.clone();
                    } else {
                        page.text_boxes.push(b.clone());
                    }
                }
                page.bump_dirty();
                self.redo_frames.push_back(UndoEntry::UpsertTextBox { page_index: idx, page_id, before, after });
                Some(idx)
            }
            UndoEntry::UpsertImage { page_index, page_id, before, after } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                if let Some(a) = &after {
                    page.images.retain(|im| im.id != a.id);
                }
                if let Some(b) = &before {
                    if let Some(slot) = page.images.iter_mut().find(|im| im.id == b.id) {
                        *slot = b.clone();
                    } else {
                        page.images.push(b.clone());
                    }
                }
                page.bump_dirty();
                self.redo_frames.push_back(UndoEntry::UpsertImage { page_index: idx, page_id, before, after });
                Some(idx)
            }
            UndoEntry::UpsertShape { page_index, page_id, before, after } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                if let Some(a) = &after {
                    page.shapes.retain(|s| s.id != a.id);
                }
                if let Some(b) = &before {
                    if let Some(slot) = page.shapes.iter_mut().find(|s| s.id == b.id) {
                        *slot = b.clone();
                    } else {
                        page.shapes.push(b.clone());
                    }
                }
                page.bump_shape();
                self.redo_frames.push_back(UndoEntry::UpsertShape { page_index: idx, page_id, before, after });
                Some(idx)
            }
        }
    }

    fn apply_redo_entry(&mut self, entry: UndoEntry, pages: &mut [Page]) -> Option<usize> {
        match entry {
            UndoEntry::PageSnapshot { page_index, page: snapshot } => {
                let idx = Self::find_page(pages, page_index, snapshot.id)?;
                let mut restored = *snapshot;
                restored.bump_ink();
                restored.bump_shape();
                let current = std::mem::replace(&mut pages[idx], restored);
                self.undo_frames.push_back(UndoEntry::PageSnapshot { page_index: idx, page: Box::new(current) });
                Some(idx)
            }
            UndoEntry::PushStroke { page_index, page_id, stroke } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                page.strokes.push(stroke.clone());
                page.bump_ink();
                self.undo_frames.push_back(UndoEntry::PushStroke {
                    page_index: idx,
                    page_id,
                    stroke,
                });
                Some(idx)
            }
            UndoEntry::RemoveStrokes { page_index, page_id, removed } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                let mut re_removed = Vec::with_capacity(removed.len());
                for (_, target) in &removed {
                    if let Some(pos) = page.strokes.iter().position(|s| s.id == target.id) {
                        re_removed.push((pos, page.strokes.remove(pos)));
                    }
                }
                page.bump_ink();
                self.undo_frames.push_back(UndoEntry::RemoveStrokes {
                    page_index: idx,
                    page_id,
                    removed: if re_removed.is_empty() { removed } else { re_removed },
                });
                Some(idx)
            }
            UndoEntry::ReplaceStrokes { page_index, page_id, mut before, after_ids } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                let mut saved_prev = Vec::new();
                for aid in &after_ids {
                    if let Some(p) = page.strokes.iter().position(|s| s.id == *aid) {
                        saved_prev.push((p, page.strokes.remove(p)));
                    }
                }
                let applied_ids: Vec<Uuid> = before.iter().map(|(_, s)| s.id).collect();
                before.sort_by_key(|(i, _)| *i);
                for (orig_i, stroke) in before {
                    let pos = orig_i.min(page.strokes.len());
                    page.strokes.insert(pos, stroke);
                }
                page.bump_ink();
                self.undo_frames.push_back(UndoEntry::ReplaceStrokes {
                    page_index: idx,
                    page_id,
                    before: saved_prev,
                    after_ids: applied_ids,
                });
                Some(idx)
            }
            UndoEntry::UpsertTextBox { page_index, page_id, before, after } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                if let Some(b) = &before {
                    page.text_boxes.retain(|t| t.id != b.id);
                }
                if let Some(a) = &after {
                    if let Some(slot) = page.text_boxes.iter_mut().find(|t| t.id == a.id) {
                        *slot = a.clone();
                    } else {
                        page.text_boxes.push(a.clone());
                    }
                }
                page.bump_dirty();
                self.undo_frames.push_back(UndoEntry::UpsertTextBox { page_index: idx, page_id, before, after });
                Some(idx)
            }
            UndoEntry::UpsertImage { page_index, page_id, before, after } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                if let Some(b) = &before {
                    page.images.retain(|im| im.id != b.id);
                }
                if let Some(a) = &after {
                    if let Some(slot) = page.images.iter_mut().find(|im| im.id == a.id) {
                        *slot = a.clone();
                    } else {
                        page.images.push(a.clone());
                    }
                }
                page.bump_dirty();
                self.undo_frames.push_back(UndoEntry::UpsertImage { page_index: idx, page_id, before, after });
                Some(idx)
            }
            UndoEntry::UpsertShape { page_index, page_id, before, after } => {
                let idx = Self::find_page(pages, page_index, page_id)?;
                let page = &mut pages[idx];
                if let Some(b) = &before {
                    page.shapes.retain(|s| s.id != b.id);
                }
                if let Some(a) = &after {
                    if let Some(slot) = page.shapes.iter_mut().find(|s| s.id == a.id) {
                        *slot = a.clone();
                    } else {
                        page.shapes.push(a.clone());
                    }
                }
                page.bump_shape();
                self.undo_frames.push_back(UndoEntry::UpsertShape { page_index: idx, page_id, before, after });
                Some(idx)
            }
        }
    }

    pub fn undo(&mut self, pages: &mut [Page]) -> Option<usize> {
        while let Some(entry) = self.undo_frames.pop_back() {
            if let Some(idx) = self.apply_undo_entry(entry, pages) {
                return Some(idx);
            }
        }
        None
    }

    pub fn redo(&mut self, pages: &mut [Page]) -> Option<usize> {
        while let Some(entry) = self.redo_frames.pop_back() {
            if let Some(idx) = self.apply_redo_entry(entry, pages) {
                return Some(idx);
            }
        }
        None
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.undo_frames.clear();
        self.redo_frames.clear();
        self.redo_frames.shrink_to_fit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    #[test]
    fn undo_follows_page_across_reorder_and_deletion() {
        let new_page = || Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let mut pages = vec![new_page(), new_page()];
        let mut undo = UndoStack::default();
        undo.push(0, pages[0].clone());
        pages[0].bookmarked = true;
        undo.push(1, pages[1].clone());
        let deleted = pages.remove(1);
        pages.insert(0, new_page());
        assert_eq!(undo.undo(&mut pages), Some(1));
        assert!(!pages[1].bookmarked);
        assert_ne!(pages[1].id, deleted.id);
        assert_eq!(undo.redo(&mut pages), Some(1));
        assert!(pages[1].bookmarked);
    }

    #[test]
    fn delta_push_stroke_undo_redo_keeps_rev_and_strokes() {
        use crate::model::ink::{PenTool, RgbaColor, StrokeSample};
        let mut pages = vec![Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White)];
        let pid = pages[0].id;
        let s = Stroke::new(
            PenTool::FountainPen,
            RgbaColor::rgb(0, 0, 0),
            0.5,
            vec![StrokeSample { x: 1.0, y: 1.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }],
        );
        let mut undo = UndoStack::default();
        undo.push_stroke(0, pid, s.clone());
        pages[0].strokes.push(s);
        let rev0 = pages[0].ink_rev;
        assert_eq!(undo.undo(&mut pages), Some(0));
        assert!(pages[0].strokes.is_empty());
        assert_ne!(pages[0].ink_rev, rev0);
        assert_eq!(undo.redo(&mut pages), Some(0));
        assert_eq!(pages[0].strokes.len(), 1);
    }
}


#[cfg(test)]
mod property_undo_tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, RgbaColor, StrokeSample};

    #[test]
    fn property_undo_redo_sequence_restores_exact_stroke_counts_and_caps_snapshots() {
        let mut pages = vec![Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White)];
        let page_id = pages[0].id;
        let mut stack = UndoStack::default();

        for i in 0..50usize {
            let s = Stroke::new(
                PenTool::BallpointPen,
                RgbaColor::rgb(0, 0, 0),
                0.5,
                vec![StrokeSample { x: i as f32, y: 10.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 }],
            );
            pages[0].strokes.push(s.clone());
            stack.push_stroke(0, page_id, s);
        }
        assert_eq!(pages[0].strokes.len(), 50);
        for expected in (0..50).rev() {
            assert_eq!(stack.undo(&mut pages), Some(0));
            assert_eq!(pages[0].strokes.len(), expected);
        }
        for expected in 1..=50 {
            assert_eq!(stack.redo(&mut pages), Some(0));
            assert_eq!(pages[0].strokes.len(), expected);
        }
        for _ in 0..60 {
            stack.push(0, pages[0].clone());
        }
        let snap_count = stack
            .undo_frames
            .iter()
            .filter(|e| matches!(e, UndoEntry::PageSnapshot { .. }))
            .count();
        assert!(snap_count <= MAX_PAGE_SNAPSHOTS);
    }

    #[test]
    fn undo_stack_enforces_24mib_byte_budget() {
        let mut stack = UndoStack::default();
        let page_id = Uuid::new_v4();
        let big_samples: Vec<StrokeSample> = (0..100_000)
            .map(|i| StrokeSample {
                x: i as f32,
                y: 1.0,
                pressure: 0.5,
                tilt_x: 0.0,
                tilt_y: 0.0,
                timestamp_ms: i as u64,
            })
            .collect();
        for _ in 0..20 {
            let s = Stroke::new(
                PenTool::BallpointPen,
                RgbaColor::rgb(0, 0, 0),
                0.5,
                big_samples.clone(),
            );
            stack.push_stroke(0, page_id, s);
        }
        assert!(stack.total_undo_bytes() <= MAX_UNDO_BYTES);
    }
}
