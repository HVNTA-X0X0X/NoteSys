//! Document Builder engine: merge PDFs/notebooks, split, extract, reorder + destination
//! remapping, rotate, delete, extend margins, watermarks, and overlay onto OCG layer.

use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::sync::Arc;

use uuid::Uuid;

use crate::model::archive::NotebookAssets;
use crate::model::document::{CoverStyle, Notebook, OutlineItem, Page, WatermarkSpec};
use crate::model::ink::{HyperlinkTarget, PageImage, RgbaColor};
use crate::model::layers::create_layer;

/// Clone pages from `src` along with all referenced assets (namespaced to prevent collisions)
/// and remap outline / page link destinations.
fn clone_pages_with_assets(
    src: &Notebook,
    src_assets: &NotebookAssets,
    indices: &[usize],
    dst_assets: &mut NotebookAssets,
) -> (Vec<Page>, Vec<Option<usize>>) {
    let prefix = format!("db_{}_", &Uuid::new_v4().simple().to_string()[..8]);
    for (k, v) in &src_assets.files {
        dst_assets.files.insert(format!("{prefix}{k}"), v.clone());
    }
    let mut old_to_new = vec![None; src.pages.len()];
    let mut out_pages = Vec::with_capacity(indices.len());
    for (new_idx, &old_idx) in indices.iter().enumerate() {
        let Some(orig) = src.pages.get(old_idx) else {
            continue;
        };
        if old_idx < old_to_new.len() && old_to_new[old_idx].is_none() {
            old_to_new[old_idx] = Some(new_idx);
        }
        let mut p = orig.clone();
        p.id = Uuid::new_v4();
        if let Some(asset) = &mut p.pdf_asset {
            *asset = format!("{prefix}{asset}");
        }
        for im in &mut p.images {
            im.id = Uuid::new_v4();
            im.asset_name = format!("{prefix}{}", im.asset_name);
        }
        for wm in &mut p.watermarks {
            if let Some(a) = &mut wm.image_asset {
                *a = format!("{prefix}{a}");
            }
        }
        out_pages.push(p);
    }
    (out_pages, old_to_new)
}

fn remap_outline_items(items: &mut Vec<OutlineItem>, map: &[Option<usize>], shift: usize) {
    items.retain_mut(|item| {
        remap_outline_items(&mut item.children, map, shift);
        if let Some(Some(new_idx)) = map.get(item.page_index) {
            item.page_index = new_idx + shift;
            true
        } else {
            !item.children.is_empty()
        }
    });
}

/// Update outline tree indices and internal page/hyperlink targets after a page reorder or deletion.
pub fn remap_destinations(nb: &mut Notebook, old_to_new: &[Option<usize>]) {
    remap_outline_items(&mut nb.outline, old_to_new, 0);
    for page in &mut nb.pages {
        let links = Arc::make_mut(&mut page.pdf_links);
        for link in links.iter_mut() {
            if let Some(old) = link.target_page_index {
                link.target_page_index = old_to_new.get(old).and_then(|v| *v);
            }
        }
        for hl in &mut page.hyperlinks {
            if let HyperlinkTarget::Page(old) = hl.target
                && let Some(Some(new_idx)) = old_to_new.get(old) {
                    hl.target = HyperlinkTarget::Page(*new_idx);
                }
        }
    }
}

/// Merge all pages from `src` into `dst` at `insert_at`, updating existing outline indices.
pub fn merge_notebooks(
    dst: &mut Notebook,
    dst_assets: &mut NotebookAssets,
    src: &Notebook,
    src_assets: &NotebookAssets,
    insert_at: usize,
) -> usize {
    let at = insert_at.min(dst.pages.len());
    let src_indices: Vec<usize> = (0..src.pages.len()).collect();
    let (mut src_pages, src_map) = clone_pages_with_assets(src, src_assets, &src_indices, dst_assets);
    let added = src_pages.len();
    if added == 0 {
        return 0;
    }

    // Remap existing dst links/outline shifted by `added` at >= `at`
    let dst_len = dst.pages.len();
    let dst_map: Vec<Option<usize>> = (0..dst_len)
        .map(|i| Some(if i >= at { i + added } else { i }))
        .collect();
    remap_destinations(dst, &dst_map);

    // Remap newly inserted pages' own links and src outline shifted by `at`
    let shifted_src_map: Vec<Option<usize>> = src_map.iter().map(|m| m.map(|i| i + at)).collect();
    for p in &mut src_pages {
        let links = Arc::make_mut(&mut p.pdf_links);
        for link in links.iter_mut() {
            if let Some(old) = link.target_page_index {
                link.target_page_index = shifted_src_map.get(old).and_then(|v| *v);
            }
        }
        for hl in &mut p.hyperlinks {
            if let HyperlinkTarget::Page(old) = hl.target
                && let Some(Some(new_idx)) = shifted_src_map.get(old)
            {
                hl.target = HyperlinkTarget::Page(*new_idx);
            }
        }
    }
    let mut src_outline = src.outline.clone();
    remap_outline_items(&mut src_outline, &src_map, at);
    dst.outline.extend(src_outline);

    let tail = dst.pages.split_off(at);
    dst.pages.extend(src_pages);
    dst.pages.extend(tail);
    dst.touch();
    added
}

/// Extract selected page indices (0-based) into a standalone notebook.
pub fn extract_pages(
    src: &Notebook,
    src_assets: &NotebookAssets,
    indices: &[usize],
    title: &str,
) -> (Notebook, NotebookAssets) {
    let mut assets = NotebookAssets::default();
    let (mut pages, map) = clone_pages_with_assets(src, src_assets, indices, &mut assets);
    if pages.is_empty() {
        pages.push(Page::new(src.default_size, src.default_template, src.default_theme));
    }
    let mut nb = Notebook::new(
        title,
        src.folder_id,
        CoverStyle::NoCover,
        src.default_size,
        src.default_template,
        src.default_theme,
    );
    nb.workspace = src.workspace.clone();
    nb.is_pdf_document = src.is_pdf_document;
    nb.layers = src.layers.clone();
    nb.active_layer_id = src.active_layer_id;
    nb.pages = pages;
    let mut ol = src.outline.clone();
    remap_outline_items(&mut ol, &map, 0);
    nb.outline = ol;
    for p in &mut nb.pages {
        let links = Arc::make_mut(&mut p.pdf_links);
        for l in links.iter_mut() {
            if let Some(old) = l.target_page_index {
                l.target_page_index = map.get(old).and_then(|v| *v);
            }
        }
        for hl in &mut p.hyperlinks {
            if let HyperlinkTarget::Page(old) = hl.target
                && let Some(Some(new_idx)) = map.get(old)
            {
                hl.target = HyperlinkTarget::Page(*new_idx);
            }
        }
    }
    nb.touch();
    (nb, assets)
}

/// Split a notebook into multiple documents by inclusive 0-based page ranges.
pub fn split_notebook(
    src: &Notebook,
    src_assets: &NotebookAssets,
    ranges: &[RangeInclusive<usize>],
) -> Vec<(Notebook, NotebookAssets)> {
    let mut out = Vec::new();
    for (i, r) in ranges.iter().enumerate() {
        let indices: Vec<usize> = (*r.start()..=(*r.end()).min(src.pages.len().saturating_sub(1))).collect();
        if indices.is_empty() {
            continue;
        }
        let title = format!("{} - Part {}", src.title, i + 1);
        out.push(extract_pages(src, src_assets, &indices, &title));
    }
    out
}

/// Reorder pages according to `new_order` (must contain every page index `0..nb.pages.len()` once).
pub fn reorder_pages(nb: &mut Notebook, new_order: &[usize]) -> Result<(), String> {
    let n = nb.pages.len();
    if new_order.len() != n {
        return Err("Reorder permutation length mismatch".into());
    }
    let mut seen = vec![false; n];
    let mut old_to_new = vec![None; n];
    for (new_idx, &old_idx) in new_order.iter().enumerate() {
        if old_idx >= n || seen[old_idx] {
            return Err("Invalid page permutation".into());
        }
        seen[old_idx] = true;
        old_to_new[old_idx] = Some(new_idx);
    }
    let mut reordered = Vec::with_capacity(n);
    let old_pages = std::mem::take(&mut nb.pages);
    let mut slots: Vec<Option<Page>> = old_pages.into_iter().map(Some).collect();
    for &old_idx in new_order {
        let Some(page) = slots[old_idx].take() else { return Err("Invalid page permutation".into()); };
        reordered.push(page);
    }
    nb.pages = reordered;
    remap_destinations(nb, &old_to_new);
    nb.touch();
    Ok(())
}

/// Rotate specified pages clockwise (`delta_deg > 0`) or counter-clockwise (`delta_deg < 0`).
pub fn rotate_pages(nb: &mut Notebook, indices: &[usize], delta_deg: i16) {
    for &idx in indices {
        if let Some(p) = nb.pages.get_mut(idx) {
            // Whole-page quarter turns: the picture and every annotation turn together.
            let turns = (delta_deg.rem_euclid(360) / 90) as u8;
            p.rotate_turns(turns);
            p.bump_dirty();
        }
    }
    nb.touch();
}

/// Delete specified page indices, keeping at least 1 page remaining and remapping destinations.
pub fn delete_pages(nb: &mut Notebook, indices: &[usize]) -> usize {
    let n = nb.pages.len();
    if n <= 1 {
        return 0;
    }
    let to_del: HashSet<usize> = indices.iter().copied().filter(|&i| i < n).collect();
    if to_del.is_empty() || to_del.len() >= n {
        return 0;
    }
    let mut old_to_new = vec![None; n];
    let mut kept = Vec::with_capacity(n - to_del.len());
    for (old_idx, p) in std::mem::take(&mut nb.pages).into_iter().enumerate() {
        if to_del.contains(&old_idx) {
            continue;
        }
        old_to_new[old_idx] = Some(kept.len());
        kept.push(p);
    }
    let removed = n - kept.len();
    nb.pages = kept;
    remap_destinations(nb, &old_to_new);
    nb.touch();
    removed
}

/// Extend page margins by `(top, right, bottom, left)` mm with `fill` background color,
/// shifting all annotations and PDF coordinates by `(left, top)` mm.
pub fn extend_page_margins(
    page: &mut Page,
    top_mm: f32,
    right_mm: f32,
    bottom_mm: f32,
    left_mm: f32,
    fill: RgbaColor,
) {
    let top = top_mm.max(0.0);
    let right = right_mm.max(0.0);
    let bottom = bottom_mm.max(0.0);
    let left = left_mm.max(0.0);
    page.width_mm = (page.width_mm + left + right).clamp(40.0, 2000.0);
    page.height_mm = (page.height_mm + top + bottom).clamp(40.0, 2400.0);
    page.margin_fill = Some(fill);

    if left > 0.0 || top > 0.0 {
        for s in &mut page.strokes {
            s.translate(left, top);
        }
        for sh in &mut page.shapes {
            sh.translate(left, top);
        }
        for tb in &mut page.text_boxes {
            tb.translate(left, top);
        }
        for im in &mut page.images {
            im.translate(left, top);
        }
        for sn in &mut page.sticky_notes {
            sn.translate(left, top);
        }
        for tp in &mut page.tape_strips {
            tp.translate(left, top);
        }
        for m in &mut page.measurements {
            for p in &mut m.points {
                p.0 += left;
                p.1 += top;
            }
            if let Some(la) = &mut m.leader_anchor_mm {
                la.0 += left;
                la.1 += top;
            }
        }
        for tm in &mut page.text_markups {
            for q in &mut tm.quads_mm {
                q[0] += left;
                q[2] += left;
                q[1] += top;
                q[3] += top;
            }
        }
        for ov in &mut page.pdf_text_overrides {
            ov.rect_mm[0] += left;
            ov.rect_mm[2] += left;
            ov.rect_mm[1] += top;
            ov.rect_mm[3] += top;
        }
        for hl in &mut page.hyperlinks {
            hl.rect_mm[0] += left;
            hl.rect_mm[2] += left;
            hl.rect_mm[1] += top;
            hl.rect_mm[3] += top;
        }
        for vp in &mut page.scale_viewports {
            vp.rect_mm[0] += left;
            vp.rect_mm[2] += left;
            vp.rect_mm[1] += top;
            vp.rect_mm[3] += top;
        }
        for red in &mut page.redactions {
            red.rect_mm[0] += left;
            red.rect_mm[2] += left;
            red.rect_mm[1] += top;
            red.rect_mm[3] += top;
        }
        let spans = Arc::make_mut(&mut page.pdf_text_spans);
        for sp in spans.iter_mut() {
            sp.x_mm += left;
            sp.y_mm += top;
        }
        let links = Arc::make_mut(&mut page.pdf_links);
        for l in links.iter_mut() {
            l.rect.min_x += left;
            l.rect.max_x += left;
            l.rect.min_y += top;
            l.rect.max_y += top;
        }
        for r in &mut page.recognized_ink {
            r.bounds.min_x += left;
            r.bounds.max_x += left;
            r.bounds.min_y += top;
            r.bounds.max_y += top;
        }
    }
    page.bump_ink();
    page.bump_shape();
}

pub fn add_or_update_watermark(page: &mut Page, spec: WatermarkSpec) {
    if let Some(slot) = page.watermarks.iter_mut().find(|w| w.id == spec.id) {
        *slot = spec;
    } else {
        page.watermarks.push(spec);
    }
    page.bump_dirty();
}

pub fn remove_watermark(page: &mut Page, id: Uuid) -> bool {
    let before = page.watermarks.len();
    page.watermarks.retain(|w| w.id != id);
    if page.watermarks.len() != before {
        page.bump_dirty();
        true
    } else {
        false
    }
}

/// Overlay page content from `src[src_page_idx]` onto `dst[dst_page_idx]` on a dedicated OCG layer.
pub fn overlay_page_onto_layer(
    dst: &mut Notebook,
    dst_assets: &mut NotebookAssets,
    dst_page_idx: usize,
    src: &Notebook,
    src_assets: &NotebookAssets,
    src_page_idx: usize,
    layer_name: &str,
) -> Result<Uuid, String> {
    let Some(src_page) = src.pages.get(src_page_idx) else {
        return Err("Source page index out of bounds".into());
    };
    if dst_page_idx >= dst.pages.len() {
        return Err("Destination page index out of bounds".into());
    }
    let layer_id = create_layer(dst, layer_name, false);

    // If source page has PDF background or template geometry, rasterize a clean overlay PNG
    if src_page.pdf_page_index.is_some() {
        let png = crate::engine::pdf_io::render_page_png(
            src,
            src_assets,
            src_page_idx,
            1200,
            crate::engine::pdf_io::ExportLayers {
                background: false,
                annotations: true,
                searchable_ink: false,
                quality: crate::engine::pdf_io::PdfQuality::Balanced,
            },
        )?;
        let asset_name = format!("overlay_{}.png", Uuid::new_v4());
        dst_assets.files.insert(asset_name.clone(), png);
        let (w_mm, h_mm) = src_page.effective_dimensions_mm();
        dst.pages[dst_page_idx].images.push(PageImage {
            id: Uuid::new_v4(),
            asset_name,
            x: 0.0,
            y: 0.0,
            width: w_mm,
            height: h_mm,
            layer_id: Some(layer_id),
            ..Default::default()
        });
    }

    let dst_page = &mut dst.pages[dst_page_idx];
    for s in &src_page.strokes {
        let mut c = s.clone();
        c.id = Uuid::new_v4();
        c.layer_id = Some(layer_id);
        dst_page.strokes.push(c);
    }
    for sh in &src_page.shapes {
        let mut c = sh.clone();
        c.id = Uuid::new_v4();
        c.layer_id = Some(layer_id);
        dst_page.shapes.push(c);
    }
    for tb in &src_page.text_boxes {
        let mut c = tb.clone();
        c.id = Uuid::new_v4();
        c.layer_id = Some(layer_id);
        dst_page.text_boxes.push(c);
    }
    for m in &src_page.measurements {
        let mut c = m.clone();
        c.id = Uuid::new_v4();
        c.layer_id = Some(layer_id);
        dst_page.measurements.push(c);
    }
    dst_page.bump_ink();
    dst_page.bump_shape();
    dst.touch();
    Ok(layer_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, Stroke, StrokeSample, VectorShape, ShapeKind};

    fn dummy_nb(title: &str, count: usize) -> Notebook {
        let mut nb = Notebook::new(title, None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        for _ in 1..count {
            nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        }
        nb
    }

    #[test]
    fn merge_split_extract_reorder_rotate_delete_and_margins() {
        let mut nb_a = dummy_nb("A", 2);
        nb_a.outline.push(OutlineItem { title: "Sec1".into(), page_index: 1, children: vec![] });
        let mut nb_b = dummy_nb("B", 2);
        nb_b.outline.push(OutlineItem { title: "SecB".into(), page_index: 1, children: vec![] });

        let mut a_assets = NotebookAssets::default();
        let b_assets = NotebookAssets::default();
        assert_eq!(merge_notebooks(&mut nb_a, &mut a_assets, &nb_b, &b_assets, 1), 2);
        assert_eq!(nb_a.pages.len(), 4);
        assert_eq!(nb_a.outline[0].page_index, 3); // shifted by 2
        assert_eq!(nb_a.outline[1].page_index, 2); // src[1] inserted at 1 -> 2

        let parts = split_notebook(&nb_a, &a_assets, &[0..=1, 2..=3]);
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].0.pages.len(), 2);

        reorder_pages(&mut nb_a, &[3, 2, 1, 0]).unwrap();
        assert_eq!(nb_a.outline[0].page_index, 0);

        rotate_pages(&mut nb_a, &[0], 90);
        assert_eq!(nb_a.pages[0].rotation_deg, 90);
        assert_eq!(delete_pages(&mut nb_a, &[3]), 1);
        assert_eq!(nb_a.pages.len(), 3);

        nb_a.pages[0].shapes.push(VectorShape::simple(ShapeKind::Line, vec![(10.0, 15.0), (40.0, 15.0)], RgbaColor::rgb(0, 0, 0), None, 0.5));
        extend_page_margins(&mut nb_a.pages[0], 10.0, 5.0, 10.0, 20.0, RgbaColor::rgb(245, 240, 230));
        assert!((nb_a.pages[0].width_mm - 235.0).abs() < 0.01);
        assert!((nb_a.pages[0].shapes[0].points[0].0 - 30.0).abs() < 0.01);
        assert!((nb_a.pages[0].shapes[0].points[0].1 - 25.0).abs() < 0.01);

        add_or_update_watermark(&mut nb_a.pages[0], WatermarkSpec { text: Some("DRAFT".into()), above_content: false, ..Default::default() });
        assert_eq!(nb_a.pages[0].watermarks.len(), 1);
    }

    #[test]
    fn overlay_onto_layer_assigns_new_ocg_layer() {
        let mut dst = dummy_nb("Dst", 1);
        let mut dst_assets = NotebookAssets::default();
        let mut src = dummy_nb("Src", 1);
        let src_assets = NotebookAssets::default();
        src.pages[0].strokes.push(Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(200, 0, 0),
            0.6,
            vec![StrokeSample { x: 10.0, y: 10.0, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }],
        ));
        let lid = overlay_page_onto_layer(&mut dst, &mut dst_assets, 0, &src, &src_assets, 0, "Overlay Rev B").unwrap();
        assert_eq!(dst.layers.len(), 1);
        assert_eq!(dst.pages[0].strokes.len(), 1);
        assert_eq!(dst.pages[0].strokes[0].layer_id, Some(lid));
    }
}
