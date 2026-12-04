use rustc_hash::FxHashSet;
use uuid::Uuid;

use crate::model::document::Page;
use crate::model::ink::{Aabb, PageImage, RgbaColor, Stroke, TextBox, VectorShape};
use crate::model::library::ElementItem;

/// GoodNotes-style filter controlling which object types Lasso can select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LassoFilter {
    pub strokes: bool,
    pub shapes: bool,
    pub arrows: bool,
    pub tape: bool,
    pub equations: bool,
    pub text_boxes: bool,
    pub sticky_notes: bool,
    pub images: bool,
}

impl Default for LassoFilter {
    fn default() -> Self {
        Self::all()
    }
}

impl LassoFilter {
    pub const fn all() -> Self {
        Self {
            strokes: true,
            shapes: true,
            arrows: true,
            tape: true,
            equations: true,
            text_boxes: true,
            sticky_notes: true,
            images: true,
        }
    }
}

/// Active lasso selection on a specific page.
#[derive(Debug, Clone, Default)]
pub struct LassoSelection {
    pub page_index: usize,
    pub stroke_ids: Vec<Uuid>,
    pub shape_ids: Vec<Uuid>,
    pub tape_ids: Vec<Uuid>,
    pub text_ids: Vec<Uuid>,
    pub sticky_ids: Vec<Uuid>,
    pub image_ids: Vec<Uuid>,
    pub bounds: Option<Aabb>,
}

/// Clipboard payload for Cut/Copy/Paste across pages or notebooks.
#[derive(Debug, Clone, Default)]
pub struct LassoClipboard {
    pub assets: std::collections::HashMap<String, Vec<u8>>,
    pub strokes: Vec<Stroke>,
    pub shapes: Vec<VectorShape>,
    pub tape: Vec<crate::model::ink::TapeStrip>,
    pub text_boxes: Vec<TextBox>,
    pub sticky_notes: Vec<crate::model::ink::StickyNote>,
    pub images: Vec<PageImage>,
}

#[inline]
fn uuid_set(ids: &[Uuid]) -> FxHashSet<Uuid> {
    ids.iter().copied().collect()
}

impl LassoSelection {
    pub fn is_empty(&self) -> bool {
        self.stroke_ids.is_empty()
            && self.shape_ids.is_empty() && self.tape_ids.is_empty()
            && self.text_ids.is_empty()
            && self.sticky_ids.is_empty()
            && self.image_ids.is_empty()
    }

    pub fn clear(&mut self) {
        self.stroke_ids.clear();
        self.shape_ids.clear();
        self.tape_ids.clear();
        self.text_ids.clear();
        self.sticky_ids.clear();
        self.image_ids.clear();
        self.bounds = None;
    }

    pub fn recompute_bounds(&mut self, page: &Page) {
        let mut aabb = Aabb::empty();
        if !self.stroke_ids.is_empty() {
            let set = uuid_set(&self.stroke_ids);
            for s in &page.strokes {
                if set.contains(&s.id) {
                    aabb = aabb.union(&s.aabb);
                }
            }
        }
        if !self.tape_ids.is_empty() {
            let set = uuid_set(&self.tape_ids);
            for strip in &page.tape_strips {
                if set.contains(&strip.id) { aabb = aabb.union(&strip.aabb()); }
            }
        }
        if !self.shape_ids.is_empty() {
            let set = uuid_set(&self.shape_ids);
            for sh in &page.shapes {
                if set.contains(&sh.id) {
                    aabb = aabb.union(&sh.aabb());
                }
            }
        }
        if !self.text_ids.is_empty() {
            let set = uuid_set(&self.text_ids);
            for tb in &page.text_boxes {
                if set.contains(&tb.id) {
                    aabb = aabb.union(&tb.aabb());
                }
            }
        }
        if !self.sticky_ids.is_empty() {
            let set = uuid_set(&self.sticky_ids);
            for sn in &page.sticky_notes {
                if set.contains(&sn.id) {
                    aabb = aabb.union(&sn.aabb());
                }
            }
        }
        if !self.image_ids.is_empty() {
            let set = uuid_set(&self.image_ids);
            for img in &page.images {
                if set.contains(&img.id) {
                    aabb = aabb.union(&img.aabb());
                }
            }
        }
        self.bounds = if aabb.is_valid() { Some(aabb) } else { None };
    }
}

/// Standard ray-casting point-in-polygon test.
pub fn point_in_polygon(px: f32, py: f32, poly: &[(f32, f32)]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        let intersect = ((yi > py) != (yj > py))
            && (px < (xj - xi) * (py - yi) / ((yj - yi).abs().max(1e-7) * (yj - yi).signum()) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
/// Select all strokes, shapes, text boxes, and images inside a drawn lasso polygon.
pub fn select_in_polygon(
    page_index: usize,
    page: &Page,
    poly: &[(f32, f32)],
    tree: &crate::engine::spatial::StrokeQuadtree,
) -> LassoSelection {
    select_in_polygon_filtered(page_index, page, poly, tree, &LassoFilter::all())
}

pub fn select_in_polygon_filtered(
    page_index: usize,
    page: &Page,
    poly: &[(f32, f32)],
    tree: &crate::engine::spatial::StrokeQuadtree,
    filter: &LassoFilter,
) -> LassoSelection {
    let mut sel = LassoSelection {
        page_index,
        ..Default::default()
    };
    if poly.len() < 3 {
        return sel;
    }

    let mut poly_aabb = Aabb::empty();
    for &(x, y) in poly {
        poly_aabb.expand_point(x, y, 0.0);
    }

    let mut bounds = Aabb::empty();
    if filter.strokes || filter.equations {
        let equation_strokes: std::collections::HashSet<_> = page.recognized_ink.iter()
            .filter(|span| span.is_math).flat_map(|span| span.stroke_ids.iter().copied()).collect();
        let mut candidates = Vec::new();
        tree.query(&poly_aabb, &mut candidates);
        for i in candidates {
            let stroke = &page.strokes[i];
            if !(if equation_strokes.contains(&stroke.id) { filter.equations } else { filter.strokes }) {
                continue;
            }
            let inside_count = stroke
                .samples
                .iter()
                .filter(|s| point_in_polygon(s.x, s.y, poly))
                .count();
            if inside_count * 2 >= stroke.samples.len().max(1) {
                sel.stroke_ids.push(stroke.id);
                bounds = bounds.union(&stroke.aabb);
            }
        }
    }

    if filter.shapes || filter.arrows {
        for shape in &page.shapes {
            use crate::model::ink::ShapeKind;
            let arrow = matches!(shape.kind, ShapeKind::Arrow | ShapeKind::DoubleArrow);
            if !(if arrow { filter.arrows } else { filter.shapes }) { continue; }
            let (cx, cy) = shape.aabb().center();
            if point_in_polygon(cx, cy, poly) {
                sel.shape_ids.push(shape.id);
                bounds = bounds.union(&shape.aabb());
            }
        }
    }

    if filter.tape {
        for strip in &page.tape_strips {
            let b = strip.aabb();
            let (x, y) = b.center();
            if point_in_polygon(x, y, poly) {
                sel.tape_ids.push(strip.id);
                bounds = bounds.union(&b);
            }
        }
    }
    if filter.text_boxes {
        for tb in &page.text_boxes {
            let (cx, cy) = tb.aabb().center();
            if point_in_polygon(cx, cy, poly) {
                sel.text_ids.push(tb.id);
                bounds = bounds.union(&tb.aabb());
            }
        }
    }

    if filter.sticky_notes {
        for sn in &page.sticky_notes {
            let (cx, cy) = sn.aabb().center();
            if point_in_polygon(cx, cy, poly) {
                sel.sticky_ids.push(sn.id);
                bounds = bounds.union(&sn.aabb());
            }
        }
    }

    if filter.images {
        for img in &page.images {
            let (cx, cy) = img.aabb().center();
            if point_in_polygon(cx, cy, poly) {
                sel.image_ids.push(img.id);
                bounds = bounds.union(&img.aabb());
            }
        }
    }

    // Expand selection to whole stroke groups when any member stroke was lassoed.
    let mut group_ids: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
    for s in &page.strokes {
        if sel.stroke_ids.contains(&s.id)
            && let Some(gid) = s.group_id
        {
            group_ids.insert(gid);
        }
    }
    if !group_ids.is_empty() {
        for s in &page.strokes {
            if let Some(gid) = s.group_id
                && group_ids.contains(&gid)
                && !sel.stroke_ids.contains(&s.id)
            {
                sel.stroke_ids.push(s.id);
                bounds = bounds.union(&s.aabb);
            }
        }
    }

    sel.bounds = bounds.is_valid().then_some(bounds);
    sel
}

/// Group all currently selected strokes under one shared `group_id`. Returns `None` if fewer than 2 strokes are selected.
pub fn group_selected_strokes(page: &mut Page, sel: &LassoSelection) -> Option<Uuid> {
    if sel.stroke_ids.len() < 2 {
        return None;
    }
    let gid = Uuid::new_v4();
    let set = uuid_set(&sel.stroke_ids);
    let mut matched = 0usize;
    for s in &mut page.strokes {
        if set.contains(&s.id) {
            s.group_id = Some(gid);
            matched += 1;
        }
    }
    if matched >= 2 { Some(gid) } else { None }
}

/// Remove `group_id` from all currently selected strokes.
pub fn ungroup_selected_strokes(page: &mut Page, sel: &LassoSelection) -> bool {
    if sel.stroke_ids.is_empty() {
        return false;
    }
    let set = uuid_set(&sel.stroke_ids);
    let mut changed = false;
    for s in &mut page.strokes {
        if set.contains(&s.id) && s.group_id.take().is_some() {
            changed = true;
        }
    }
    changed
}

pub fn translate_selection(sel: &mut LassoSelection, page: &mut Page, dx: f32, dy: f32) {
    if !sel.stroke_ids.is_empty() {
        let set = uuid_set(&sel.stroke_ids);
        for s in &mut page.strokes {
            if set.contains(&s.id) {
                s.translate(dx, dy);
            }
        }
    }
    if !sel.shape_ids.is_empty() {
        let set = uuid_set(&sel.shape_ids);
        for sh in &mut page.shapes {
            if set.contains(&sh.id) {
                sh.translate(dx, dy);
            }
        }
    }
    if !sel.text_ids.is_empty() {
        let set = uuid_set(&sel.text_ids);
        for tb in &mut page.text_boxes {
            if set.contains(&tb.id) {
                tb.translate(dx, dy);
            }
        }
    }
    if !sel.sticky_ids.is_empty() {
        let set = uuid_set(&sel.sticky_ids);
        for sn in &mut page.sticky_notes {
            if set.contains(&sn.id) {
                sn.translate(dx, dy);
            }
        }
    }
    if !sel.image_ids.is_empty() {
        let set = uuid_set(&sel.image_ids);
        for img in &mut page.images {
            if set.contains(&img.id) {
                img.translate(dx, dy);
            }
        }
    }
    if !sel.tape_ids.is_empty() {
        let set = uuid_set(&sel.tape_ids);
        for strip in page.tape_strips.iter_mut().filter(|s| set.contains(&s.id)) {
            strip.translate(dx, dy);
        }
    }
    sel.recompute_bounds(page);
}

pub fn scale_rotate_selection(
    sel: &mut LassoSelection,
    page: &mut Page,
    scale_factor: f32,
    angle_rad: f32,
) {
    let Some(bounds) = sel.bounds else { return };
    let (cx, cy) = bounds.center();
    let (sin, cos) = angle_rad.sin_cos();
    if !sel.tape_ids.is_empty() {
        let set = uuid_set(&sel.tape_ids);
        for strip in page.tape_strips.iter_mut().filter(|s| set.contains(&s.id)) {
            for (x, y) in &mut strip.points {
                let (dx, dy) = (*x - cx, *y - cy);
                *x = cx + scale_factor * (dx*cos - dy*sin);
                *y = cy + scale_factor * (dx*sin + dy*cos);
            }
            strip.width_mm *= scale_factor.abs();
        }
    }
    if !sel.stroke_ids.is_empty() {
        let set = uuid_set(&sel.stroke_ids);
        for s in &mut page.strokes {
            if set.contains(&s.id) {
                s.transform(cx, cy, scale_factor, scale_factor, angle_rad);
            }
        }
    }
    if !sel.shape_ids.is_empty() {
        let set = uuid_set(&sel.shape_ids);
        for sh in &mut page.shapes {
            if set.contains(&sh.id) {
                sh.transform(cx, cy, scale_factor, scale_factor, angle_rad);
            }
        }
    }
    if !sel.text_ids.is_empty() {
        let set = uuid_set(&sel.text_ids);
        for tb in &mut page.text_boxes {
            if set.contains(&tb.id) {
                // Scale and rotate the box's centre about the selection centre, then the box itself.
                let (bx, by) = (tb.x + tb.width * 0.5 - cx, tb.y + tb.height * 0.5 - cy);
                let (ncx, ncy) = (cx + scale_factor * (bx * cos - by * sin), cy + scale_factor * (bx * sin + by * cos));
                tb.width = (tb.width * scale_factor).max(10.0);
                tb.height = (tb.height * scale_factor).max(6.0);
                tb.font_size_pt = (tb.font_size_pt * scale_factor).clamp(6.0, 96.0);
                tb.x = ncx - tb.width * 0.5;
                tb.y = ncy - tb.height * 0.5;
                tb.rotation_deg = (tb.rotation_deg + angle_rad.to_degrees()).rem_euclid(360.0);
            }
        }
    }
    if !sel.image_ids.is_empty() {
        let set = uuid_set(&sel.image_ids);
        for img in &mut page.images {
            if set.contains(&img.id) {
                img.width = (img.width * scale_factor).max(8.0);
                img.height = (img.height * scale_factor).max(8.0);
                img.rotation_deg = (img.rotation_deg + angle_rad.to_degrees()) % 360.0;
            }
        }
    }
    sel.recompute_bounds(page);
}

pub fn recolor_selection(sel: &LassoSelection, page: &mut Page, color: RgbaColor) {
    if !sel.tape_ids.is_empty() {
        let set = uuid_set(&sel.tape_ids);
        for strip in page.tape_strips.iter_mut().filter(|s| set.contains(&s.id)) { strip.color = color; }
    }
    if !sel.stroke_ids.is_empty() {
        let set = uuid_set(&sel.stroke_ids);
        for s in &mut page.strokes {
            if set.contains(&s.id) {
                s.color = if s.tool.is_highlighter() {
                    color.with_alpha(92)
                } else {
                    color
                };
            }
        }
    }
    for sh in &mut page.shapes {
        if sel.shape_ids.contains(&sh.id) {
            sh.stroke_color = color;
        }
    }
    for tb in &mut page.text_boxes {
        if sel.text_ids.contains(&tb.id) {
            tb.color = color;
        }
    }
}

pub fn delete_selection(sel: &mut LassoSelection, page: &mut Page) {
    page.tape_strips.retain(|s| !sel.tape_ids.contains(&s.id));
    page.recognized_ink.retain(|span| !span.stroke_ids.iter().any(|id| sel.stroke_ids.contains(id)));
    page.strokes.retain(|s| !sel.stroke_ids.contains(&s.id));
    page.shapes.retain(|sh| !sel.shape_ids.contains(&sh.id));
    page.text_boxes.retain(|tb| !sel.text_ids.contains(&tb.id));
    page.sticky_notes
        .retain(|sn| !sel.sticky_ids.contains(&sn.id));
    page.images.retain(|img| !sel.image_ids.contains(&img.id));
    sel.clear();
}

pub fn copy_selection(
    sel: &LassoSelection,
    page: &Page,
    assets: &crate::model::archive::NotebookAssets,
) -> LassoClipboard {
    LassoClipboard {
        assets: page
            .images
            .iter()
            .filter(|im| sel.image_ids.contains(&im.id))
            .filter_map(|im| {
                Some((
                    im.asset_name.clone(),
                    assets.files.get(&im.asset_name)?.clone(),
                ))
            })
            .collect(),
        strokes: page
            .strokes
            .iter()
            .filter(|s| sel.stroke_ids.contains(&s.id))
            .cloned()
            .collect(),
        tape: page.tape_strips.iter().filter(|s| sel.tape_ids.contains(&s.id)).cloned().collect(),
        shapes: page
            .shapes
            .iter()
            .filter(|sh| sel.shape_ids.contains(&sh.id))
            .cloned()
            .collect(),
        text_boxes: page
            .text_boxes
            .iter()
            .filter(|tb| sel.text_ids.contains(&tb.id))
            .cloned()
            .collect(),
        sticky_notes: page
            .sticky_notes
            .iter()
            .filter(|sn| sel.sticky_ids.contains(&sn.id))
            .cloned()
            .collect(),
        images: page
            .images
            .iter()
            .filter(|img| sel.image_ids.contains(&img.id))
            .cloned()
            .collect(),
    }
}

pub fn paste_clipboard(
    clip: &LassoClipboard,
    page_index: usize,
    page: &mut Page,
    offset_mm: f32,
    assets: &mut crate::model::archive::NotebookAssets,
) -> LassoSelection {
    let mut new_sel = LassoSelection {
        page_index,
        ..Default::default()
    };
    for mut s in clip.strokes.clone() {
        s.id = Uuid::new_v4();
        s.translate(offset_mm, offset_mm);
        new_sel.stroke_ids.push(s.id);
        page.strokes.push(s);
    }
    for mut strip in clip.tape.clone() {
        strip.id = Uuid::new_v4();
        strip.translate(offset_mm, offset_mm);
        new_sel.tape_ids.push(strip.id);
        page.tape_strips.push(strip);
    }
    for mut sh in clip.shapes.clone() {
        sh.id = Uuid::new_v4();
        sh.translate(offset_mm, offset_mm);
        new_sel.shape_ids.push(sh.id);
        page.shapes.push(sh);
    }
    for mut tb in clip.text_boxes.clone() {
        tb.id = Uuid::new_v4();
        tb.translate(offset_mm, offset_mm);
        new_sel.text_ids.push(tb.id);
        page.text_boxes.push(tb);
    }
    for mut sn in clip.sticky_notes.clone() {
        sn.id = Uuid::new_v4();
        sn.translate(offset_mm, offset_mm);
        new_sel.sticky_ids.push(sn.id);
        page.sticky_notes.push(sn);
    }
    for mut img in clip.images.clone() {
        if let Some(bytes) = clip.assets.get(&img.asset_name) {
            if assets
                .files
                .get(&img.asset_name)
                .is_some_and(|old| old != bytes)
            {
                img.asset_name = format!("{}_{}", Uuid::new_v4(), img.asset_name);
            }
            if !assets.files.contains_key(&img.asset_name) {
                assets.files.insert(img.asset_name.clone(), bytes.clone());
            }
        }
        img.id = Uuid::new_v4();
        img.translate(offset_mm, offset_mm);
        new_sel.image_ids.push(img.id);
        page.images.push(img);
    }
    new_sel.recompute_bounds(page);
    new_sel
}

/// Convert the current lasso selection into a normalized reusable Element sticker.
pub fn selection_to_element(
    sel: &LassoSelection,
    page: &Page,
    name: String,
    collection: String,
    assets: &crate::model::archive::NotebookAssets,
) -> Option<ElementItem> {
    let bounds = sel.bounds?;
    let dx = -bounds.min_x;
    let dy = -bounds.min_y;

    let mut strokes = Vec::new();
    for s in &page.strokes {
        if sel.stroke_ids.contains(&s.id) {
            let mut c = s.clone();
            c.translate(dx, dy);
            strokes.push(c);
        }
    }
    let mut shapes = Vec::new();
    for sh in &page.shapes {
        if sel.shape_ids.contains(&sh.id) {
            let mut c = sh.clone();
            c.translate(dx, dy);
            shapes.push(c);
        }
    }
    let mut text_boxes = Vec::new();
    for tb in &page.text_boxes {
        if sel.text_ids.contains(&tb.id) {
            let mut c = tb.clone();
            c.translate(dx, dy);
            text_boxes.push(c);
        }
    }

    let mut clip = copy_selection(sel, page, assets);
    for image in &mut clip.images {
        image.translate(dx, dy);
    }
    for sticky in &mut clip.sticky_notes {
        sticky.translate(dx, dy);
    }
    for strip in &mut clip.tape { strip.translate(dx, dy); }
    Some(ElementItem {
        tape: clip.tape,
        images: clip.images,
        image_assets: clip.assets,
        sticky_notes: clip.sticky_notes,
        id: Uuid::new_v4(),
        name,
        collection,
        strokes,
        shapes,
        text_boxes,
        width_mm: bounds.width().max(5.0),
        height_mm: bounds.height().max(5.0),
        ..Default::default()
    })
}

/// Render only the selected objects inside their collective bounds.
pub fn capture_png(
    sel: &LassoSelection,
    page: &Page,
    assets: &crate::model::archive::NotebookAssets,
) -> Result<Vec<u8>, String> {
    use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
    let bounds = sel.bounds.ok_or("No selection")?;
    let mut clip = copy_selection(sel, page, assets);
    let mut notebook = Notebook::new(
        "Selection",
        None,
        CoverStyle::NoCover,
        PaperSize::Custom,
        PaperTemplate::Blank,
        PaperTheme::White,
    );
    let page = &mut notebook.pages[0];
    page.width_mm = bounds.width().max(1.) + 4.;
    page.height_mm = bounds.height().max(1.) + 4.;
    let (dx, dy) = (2. - bounds.min_x, 2. - bounds.min_y);
    for s in &mut clip.strokes {
        s.translate(dx, dy);
    }
    for s in &mut clip.shapes {
        s.translate(dx, dy);
    }
    for t in &mut clip.text_boxes {
        t.translate(dx, dy);
    }
    for n in &mut clip.sticky_notes {
        n.translate(dx, dy);
    }
    for i in &mut clip.images {
        i.translate(dx, dy);
    }
    page.strokes = clip.strokes;
    page.shapes = clip.shapes;
    page.text_boxes = clip.text_boxes;
    page.sticky_notes = clip.sticky_notes;
    for strip in &mut clip.tape { strip.translate(dx, dy); }
    page.tape_strips = clip.tape;
    page.images = clip.images;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = tmp.path().join("selection.pdf");
    super::pdf_io::export_notebook_to_pdf(&path, &notebook, assets, &[0])?;
    let pdf = hayro::hayro_syntax::Pdf::new(std::sync::Arc::new(std::fs::read(path).map_err(|e| e.to_string())?))
        .map_err(|e| format!("{e:?}"))?;
    let p = pdf.pages().first().ok_or("selection PDF has no pages")?;
    let (w, h) = p.render_dimensions();
    let scale = (2048.0 / w.max(h).max(1.0)).min(4.0);
    let settings = hayro::RenderSettings {
        x_scale: scale,
        y_scale: scale,
        ..Default::default()
    };
    hayro::render(
        p,
        &hayro::RenderCache::new(),
        &Default::default(),
        &settings,
    )
    .into_png()
    .map_err(|e| e.to_string())
}

/// Align selected strokes horizontally along clustered text line baselines (or snap to rule spacing).
pub fn align_strokes_to_baseline(page: &mut Page, sel: &LassoSelection, rule_spacing_mm: Option<f32>) -> bool {
    if sel.stroke_ids.is_empty() { return false; }
    let mut idxs: Vec<usize> = page.strokes.iter().enumerate()
        .filter(|(_, s)| sel.stroke_ids.contains(&s.id))
        .map(|(i, _)| i)
        .collect();
    if idxs.is_empty() { return false; }
    idxs.sort_by(|&a, &b| page.strokes[a].aabb.center().1.partial_cmp(&page.strokes[b].aabb.center().1).unwrap_or(std::cmp::Ordering::Equal));

    // Cluster strokes into text lines (~10 mm vertical proximity)
    let mut lines: Vec<Vec<usize>> = Vec::new();
    for i in idxs {
        let cy = page.strokes[i].aabb.center().1;
        if let Some(line) = lines.iter_mut().find(|l| {
            let last_y = page.strokes[*l.last().unwrap()].aabb.center().1;
            (cy - last_y).abs() < 10.0
        }) {
            line.push(i);
        } else {
            lines.push(vec![i]);
        }
    }

    let mut changed = false;
    for line in lines {
        let mut bottoms: Vec<f32> = line.iter().map(|&i| page.strokes[i].aabb.max_y).collect();
        bottoms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let median_base = bottoms[bottoms.len() / 2];
        let target_base = if let Some(step) = rule_spacing_mm.filter(|s| *s > 1.0) {
            (median_base / step).round() * step
        } else {
            median_base
        };
        for i in line {
            let dy = target_base - page.strokes[i].aabb.max_y;
            if dy.abs() > 0.05 {
                page.strokes[i].translate(0.0, dy);
                changed = true;
            }
        }
    }
    if changed { page.bump_ink(); }
    changed
}

/// Redistribute horizontal gaps between selected strokes within each line evenly.
pub fn normalize_stroke_spacing(page: &mut Page, sel: &LassoSelection) -> bool {
    if sel.stroke_ids.len() < 3 { return false; }
    let mut idxs: Vec<usize> = page.strokes.iter().enumerate()
        .filter(|(_, s)| sel.stroke_ids.contains(&s.id))
        .map(|(i, _)| i)
        .collect();
    if idxs.len() < 3 { return false; }
    idxs.sort_by(|&a, &b| page.strokes[a].aabb.min_x.partial_cmp(&page.strokes[b].aabb.min_x).unwrap_or(std::cmp::Ordering::Equal));

    let mut gaps = Vec::with_capacity(idxs.len() - 1);
    for w in idxs.windows(2) {
        gaps.push((page.strokes[w[1]].aabb.min_x - page.strokes[w[0]].aabb.max_x).max(0.8));
    }
    gaps.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let target_gap = gaps[gaps.len() / 2].clamp(1.2, 6.0);

    let mut cursor_x = page.strokes[idxs[0]].aabb.max_x;
    let mut changed = false;
    for &i in idxs.iter().skip(1) {
        let want_min_x = cursor_x + target_gap;
        let dx = want_min_x - page.strokes[i].aabb.min_x;
        if dx.abs() > 0.05 {
            page.strokes[i].translate(dx, 0.0);
            changed = true;
        }
        cursor_x = page.strokes[i].aabb.max_x;
    }
    if changed { page.bump_ink(); }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, StrokeSample};

    #[test]
    fn group_and_ungroup_selected_strokes_expands_lasso() {
        let mut nb = Notebook::new(
            "GroupTest",
            None,
            CoverStyle::NoCover,
            PaperSize::A4,
            PaperTemplate::Blank,
            PaperTheme::White,
        );
        let mk = |x0: f32, x1: f32| {
            Stroke::new(
                PenTool::FountainPen,
                RgbaColor::rgb(0, 0, 0),
                0.5,
                vec![
                    StrokeSample { x: x0, y: 20.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                    StrokeSample { x: x1, y: 20.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
                ],
            )
        };
        let s1 = mk(10.0, 20.0);
        let s2 = mk(80.0, 90.0);
        let s1_id = s1.id;
        let s2_id = s2.id;
        nb.pages[0].strokes.push(s1);
        nb.pages[0].strokes.push(s2);

        let tree = crate::engine::spatial::StrokeQuadtree::build(210.0, 297.0, &nb.pages[0].strokes);
        let full_poly = vec![(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0)];
        let sel_both = select_in_polygon_filtered(0, &nb.pages[0], &full_poly, &tree, &LassoFilter::all());
        assert_eq!(sel_both.stroke_ids.len(), 2);

        let gid = group_selected_strokes(&mut nb.pages[0], &sel_both).expect("grouped");
        assert!(nb.pages[0].strokes.iter().all(|s| s.group_id == Some(gid)));

        // Selecting only s1's region must expand to include grouped sibling s2.
        let left_poly = vec![(5.0, 10.0), (25.0, 10.0), (25.0, 30.0), (5.0, 30.0)];
        let expanded = select_in_polygon_filtered(0, &nb.pages[0], &left_poly, &tree, &LassoFilter::all());
        assert!(expanded.stroke_ids.contains(&s1_id));
        assert!(expanded.stroke_ids.contains(&s2_id));

        assert!(ungroup_selected_strokes(&mut nb.pages[0], &expanded));
        assert!(nb.pages[0].strokes.iter().all(|s| s.group_id.is_none()));
    }

    #[test]
    fn baseline_alignment_and_spacing_normalizes_strokes() {
        let mut p = Page::new(PaperSize::A4, PaperTemplate::RuledWide, PaperTheme::White);
        let mk = |x0: f32, y0: f32| Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(0, 0, 0),
            0.5,
            vec![
                StrokeSample { x: x0, y: y0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: x0 + 4.0, y: y0 + 2.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
            ],
        );
        let s1 = mk(10.0, 20.0);
        let s2 = mk(16.0, 25.0);
        let s3 = mk(40.0, 22.0);
        let sel = LassoSelection {
            page_index: 0,
            stroke_ids: vec![s1.id, s2.id, s3.id],
            ..Default::default()
        };
        p.strokes = vec![s1, s2, s3];
        assert!(align_strokes_to_baseline(&mut p, &sel, None));
        let bottoms: Vec<f32> = p.strokes.iter().map(|s| s.aabb.max_y).collect();
        assert!((bottoms[0] - bottoms[1]).abs() < 0.1 && (bottoms[1] - bottoms[2]).abs() < 0.1);
        assert!(normalize_stroke_spacing(&mut p, &sel));
        let gap1 = p.strokes[1].aabb.min_x - p.strokes[0].aabb.max_x;
        let gap2 = p.strokes[2].aabb.min_x - p.strokes[1].aabb.max_x;
        assert!((gap1 - gap2).abs() < 0.1);
    }
}
