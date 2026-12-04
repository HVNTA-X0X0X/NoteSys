//! PDF Optional Content Groups (OCGs) and NoteSys document layers.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::document::{Notebook, Page};

/// Semantic study/annotation role for a document layer (Freenotes-style layered studying).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum LayerRole {
    #[default]
    General,
    Questions,
    Answers,
    Explanation,
    Corrections,
    Reference,
    Personal,
}

const fn default_opacity_pct() -> u8 {
    100
}

/// A document annotation layer, mapping 1:1 with a PDF Optional Content Group (OCG).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DocLayer {
    pub id: Uuid,
    pub name: String,
    pub visible: bool,
    pub locked: bool,
    pub printable: bool,
    #[serde(default = "default_opacity_pct")]
    pub opacity_pct: u8,
    #[serde(default)]
    pub role: LayerRole,
}

impl Default for DocLayer {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Layer 1".to_string(),
            visible: true,
            locked: false,
            printable: true,
            opacity_pct: 100,
            role: LayerRole::General,
        }
    }
}

impl DocLayer {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            visible: true,
            locked: false,
            printable: true,
            opacity_pct: 100,
            role: LayerRole::General,
        }
    }

    pub fn with_role(name: impl Into<String>, role: LayerRole) -> Self {
        Self { role, ..Self::new(name) }
    }

    /// Opacity normalized to `0.0..=1.0`.
    pub fn opacity_f32(&self) -> f32 {
        f32::from(self.opacity_pct.min(100)) / 100.0
    }
}

/// Idempotently ensure a study-layer set (Questions, Answers, Explanation, Personal) exists.
pub fn apply_study_layer_preset(nb: &mut Notebook) -> Vec<Uuid> {
    let preset = [
        ("Questions", LayerRole::Questions),
        ("Answers", LayerRole::Answers),
        ("Explanation", LayerRole::Explanation),
        ("Personal Notes", LayerRole::Personal),
    ];
    let mut ids = Vec::with_capacity(preset.len());
    for (name, role) in preset {
        if let Some(existing) = nb.layers.iter().find(|l| l.role == role) {
            ids.push(existing.id);
        } else {
            let layer = DocLayer::with_role(name, role);
            ids.push(layer.id);
            nb.layers.push(layer);
        }
    }
    if nb.active_layer_id.is_none() {
        nb.active_layer_id = ids.last().copied();
    }
    ids
}

/// Show or conceal answer/explanation layers non-destructively during active worksheet study.
pub fn set_answer_layers_visible(nb: &mut Notebook, visible: bool) -> usize {
    let mut changed = 0usize;
    for layer in &mut nb.layers {
        if matches!(layer.role, LayerRole::Answers | LayerRole::Explanation) && layer.visible != visible {
            layer.visible = visible;
            changed += 1;
        }
    }
    changed
}

/// Duplicate a layer definition (returns the new layer ID).
pub fn duplicate_layer(nb: &mut Notebook, source_id: Uuid) -> Option<Uuid> {
    let idx = nb.layers.iter().position(|l| l.id == source_id)?;
    let mut copy = nb.layers[idx].clone();
    copy.id = Uuid::new_v4();
    copy.name = format!("{} (Copy)", copy.name);
    let new_id = copy.id;
    nb.layers.insert(idx + 1, copy);
    Some(new_id)
}

/// Evaluate visibility of an item belonging to `item_layer` under `layers` + optional Focus Mode.
pub fn is_layer_visible(
    layers: &[DocLayer],
    focus_layer_id: Option<Uuid>,
    item_layer: Option<Uuid>,
) -> bool {
    if let Some(focus_id) = focus_layer_id {
        return item_layer == Some(focus_id);
    }
    match item_layer {
        None => true,
        Some(lid) => layers
            .iter()
            .find(|l| l.id == lid)
            .is_none_or(|l| l.visible),
    }
}

/// Add a new layer and return its ID. Optionally switches `active_layer_id` to it.
pub fn create_layer(nb: &mut Notebook, name: impl Into<String>, make_active: bool) -> Uuid {
    let raw = name.into();
    let trimmed = raw.trim();
    let final_name = if trimmed.is_empty() {
        format!("Layer {}", nb.layers.len() + 1)
    } else {
        trimmed.to_string()
    };
    let layer = DocLayer::new(final_name);
    let id = layer.id;
    nb.layers.push(layer);
    if make_active {
        nb.active_layer_id = Some(id);
    }
    nb.touch();
    id
}

pub fn rename_layer(nb: &mut Notebook, id: Uuid, name: impl Into<String>) -> bool {
    let trimmed = name.into();
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(layer) = nb.layers.iter_mut().find(|l| l.id == id) {
        layer.name = trimmed.to_string();
        nb.touch();
        return true;
    }
    false
}

/// Move a layer up (`delta = -1`) or down (`delta = 1`) in `nb.layers`.
pub fn move_layer(nb: &mut Notebook, id: Uuid, delta: isize) -> bool {
    let Some(idx) = nb.layers.iter().position(|l| l.id == id) else {
        return false;
    };
    let target = idx as isize + delta;
    if target < 0 || target as usize >= nb.layers.len() || target as usize == idx {
        return false;
    }
    nb.layers.swap(idx, target as usize);
    nb.touch();
    true
}

/// Delete a layer and reassign all items referencing it across all pages to `reassign_to`.
pub fn delete_layer(nb: &mut Notebook, id: Uuid, reassign_to: Option<Uuid>) -> bool {
    let Some(pos) = nb.layers.iter().position(|l| l.id == id) else {
        return false;
    };
    let fallback = reassign_to.filter(|r| *r != id);
    nb.layers.remove(pos);
    if nb.active_layer_id == Some(id) {
        nb.active_layer_id = fallback.or_else(|| nb.layers.first().map(|l| l.id));
    }
    if nb.focus_layer_id == Some(id) {
        nb.focus_layer_id = None;
    }
    for page in &mut nb.pages {
        reassign_page_layer_refs(page, id, fallback);
    }
    nb.touch();
    true
}

pub fn reassign_page_layer_refs(page: &mut Page, old_layer: Uuid, new_layer: Option<Uuid>) {
    let mut changed = false;
    let upd = |slot: &mut Option<Uuid>, dirty: &mut bool| {
        if *slot == Some(old_layer) {
            *slot = new_layer;
            *dirty = true;
        }
    };
    for s in &mut page.strokes { upd(&mut s.layer_id, &mut changed); }
    for sh in &mut page.shapes { upd(&mut sh.layer_id, &mut changed); }
    for tb in &mut page.text_boxes { upd(&mut tb.layer_id, &mut changed); }
    for im in &mut page.images { upd(&mut im.layer_id, &mut changed); }
    for sn in &mut page.sticky_notes { upd(&mut sn.layer_id, &mut changed); }
    for tm in &mut page.text_markups { upd(&mut tm.layer_id, &mut changed); }
    for ov in &mut page.pdf_text_overrides { upd(&mut ov.layer_id, &mut changed); }
    for hl in &mut page.hyperlinks { upd(&mut hl.layer_id, &mut changed); }
    for tp in &mut page.tape_strips { upd(&mut tp.layer_id, &mut changed); }
    for m in &mut page.measurements { upd(&mut m.layer_id, &mut changed); }
    if changed {
        page.bump_dirty();
    }
}

/// Set the layer of a single annotation ID on `page` (searches all annotation collections).
pub fn set_annotation_layer(page: &mut Page, target_id: Uuid, layer_id: Option<Uuid>) -> bool {
    for s in &mut page.strokes {
        if s.id == target_id {
            s.layer_id = layer_id;
            page.bump_ink();
            return true;
        }
    }
    for sh in &mut page.shapes {
        if sh.id == target_id {
            sh.layer_id = layer_id;
            page.bump_shape();
            return true;
        }
    }
    for tb in &mut page.text_boxes {
        if tb.id == target_id {
            tb.layer_id = layer_id;
            page.bump_dirty();
            return true;
        }
    }
    for im in &mut page.images {
        if im.id == target_id {
            im.layer_id = layer_id;
            page.bump_dirty();
            return true;
        }
    }
    for sn in &mut page.sticky_notes {
        if sn.id == target_id {
            sn.layer_id = layer_id;
            page.bump_dirty();
            return true;
        }
    }
    for tm in &mut page.text_markups {
        if tm.id == target_id {
            tm.layer_id = layer_id;
            page.bump_dirty();
            return true;
        }
    }
    for tp in &mut page.tape_strips {
        if tp.id == target_id {
            tp.layer_id = layer_id;
            page.bump_dirty();
            return true;
        }
    }
    for m in &mut page.measurements {
        if m.id == target_id {
            m.layer_id = layer_id;
            page.bump_dirty();
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{RgbaColor, VectorShape, ShapeKind};

    #[test]
    fn layer_visibility_and_focus_mode() {
        let a = DocLayer::new("A");
        let mut b = DocLayer::new("B");
        b.visible = false;
        let layers = vec![a.clone(), b.clone()];
        assert!(is_layer_visible(&layers, None, None));
        assert!(is_layer_visible(&layers, None, Some(a.id)));
        assert!(!is_layer_visible(&layers, None, Some(b.id)));
        // Focus mode isolates strictly to focused layer
        assert!(is_layer_visible(&layers, Some(b.id), Some(b.id)));
        assert!(!is_layer_visible(&layers, Some(b.id), Some(a.id)));
        assert!(!is_layer_visible(&layers, Some(b.id), None));
    }

    #[test]
    fn create_rename_reorder_and_delete_reassigns_items() {
        let mut nb = Notebook::new("L", None, crate::model::document::CoverStyle::ALL[0], PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let l1 = create_layer(&mut nb, "Markup", true);
        let l2 = create_layer(&mut nb, "Redline", false);
        assert!(rename_layer(&mut nb, l2, "Drafting"));
        assert_eq!(nb.layers[1].name, "Drafting");
        assert!(move_layer(&mut nb, l2, -1));
        assert_eq!(nb.layers[0].id, l2);

        let mut sh = VectorShape::simple(ShapeKind::Line, vec![(0.0, 0.0), (10.0, 10.0)], RgbaColor::rgb(0, 0, 0), None, 0.5);
        sh.layer_id = Some(l1);
        nb.pages[0].shapes.push(sh);
        assert!(delete_layer(&mut nb, l1, Some(l2)));
        assert_eq!(nb.layers.len(), 1);
        assert_eq!(nb.pages[0].shapes[0].layer_id, Some(l2));
    }

    #[test]
    fn study_layer_preset_hides_and_reveals_answers_non_destructively() {
        let mut nb = Notebook::new("Worksheet", None, crate::model::document::CoverStyle::ALL[0], PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let ids = apply_study_layer_preset(&mut nb);
        assert_eq!(ids.len(), 4);
        assert_eq!(set_answer_layers_visible(&mut nb, false), 2);
        assert!(!is_layer_visible(&nb.layers, None, Some(ids[1]))); // Answers hidden
        assert!(is_layer_visible(&nb.layers, None, Some(ids[0])));  // Questions visible
        assert_eq!(set_answer_layers_visible(&mut nb, true), 2);
        assert!(is_layer_visible(&nb.layers, None, Some(ids[1])));  // Answers revealed
        assert!(duplicate_layer(&mut nb, ids[0]).is_some());
    }
}
