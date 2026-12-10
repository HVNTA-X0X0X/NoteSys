//! Step 2B canvas rendering, tools (`TextSelect`, `Eyedropper`, `FormatPainter`, `Snapshot`,
//! `Hyperlink`), lasso vector actions, and modals (`LaTeX`, `Signatures`, `Webcam`, `Cropper`,
//! `ExternalUrl` prompt, `PDFTextOverride` editor).

use std::collections::HashMap;

use chrono::Utc;
use egui::{Color32, CornerRadius, FontId, Margin, Pos2, Rect, RichText, Sense, Shape as EguiShape, Stroke as EguiStroke, Vec2};
use image::ImageEncoder as _;
use uuid::Uuid;

use crate::engine::{lasso, latex_svg, richtext, smoothing_core, webcam};
use crate::model::ink::{
    HyperlinkTarget, PageHyperlink, PageImage, PdfTextOverride, PenTool, RgbaColor, ShapeKind, StrokeSample,
    TextMarkup, TextMarkupKind, VectorShape,
};
use crate::model::signatures::SignaturePreset;
use crate::ui::state::{ActiveTool, NoteSysApp};
use crate::ui::theme::{ACCENT_DANGER, FONT_SUBTITLE, accent_color, border_subtle, text_muted, text_secondary};

pub fn paint_page_markups_and_links(
    painter: &egui::Painter,
    page_idx: usize,
    page: &crate::model::document::Page,
    layer_ctx: (&[crate::model::layers::DocLayer], Option<Uuid>),
    page_geom: (Rect, f32),
    app: &NoteSysApp,
) {
    let (layers, focus_layer_id) = layer_ctx;
    let (page_rect, px_per_mm) = page_geom;
    let to_scr = |x: f32, y: f32| Pos2::new(page_rect.left() + x * px_per_mm, page_rect.top() + y * px_per_mm);

    if app.tools.show_annotations {
        let vis_layer = |lid: Option<Uuid>| -> bool {
            crate::model::layers::is_layer_visible(layers, focus_layer_id, lid)
        };
        // Text review markups (Highlight / Underline / Strikeout / Squiggly)
        for tm in &page.text_markups {
            if !vis_layer(tm.layer_id) { continue; }
            let op = tm.opacity.clamp(0.1, 1.0);
            let col = tm.color.to_egui().gamma_multiply(op);
            for &[x0, y0, x1, y1] in &tm.quads_mm {
                let r = Rect::from_two_pos(to_scr(x0, y0), to_scr(x1, y1));
                match tm.kind {
                    TextMarkupKind::Highlight => {
                        painter.rect_filled(r, CornerRadius::same(2), col.gamma_multiply(0.38));
                    }
                    TextMarkupKind::Underline => {
                        painter.line_segment(
                            [Pos2::new(r.left(), r.bottom() - 1.0), Pos2::new(r.right(), r.bottom() - 1.0)],
                            EguiStroke::new((0.35 * px_per_mm).clamp(0.6, 6.0), col),
                        );
                    }
                    TextMarkupKind::Strikeout => {
                        painter.line_segment(
                            [Pos2::new(r.left(), r.center().y), Pos2::new(r.right(), r.center().y)],
                            EguiStroke::new((0.35 * px_per_mm).clamp(0.6, 6.0), col),
                        );
                    }
                    TextMarkupKind::Squiggly => {
                        let y = r.bottom() - (0.35 * px_per_mm).clamp(0.5, 2.0);
                        let step = (1.1 * px_per_mm).clamp(1.5, 10.0);
                        let amp = (0.45 * px_per_mm).clamp(0.6, 4.0);
                        let mut pts = Vec::new();
                        let mut x = r.left();
                        let mut up = true;
                        while x <= r.right() {
                            pts.push(Pos2::new(x, y + if up { -amp } else { amp }));
                            up = !up;
                            x += step;
                        }
                        if pts.len() >= 2 {
                            painter.add(EguiShape::line(pts, EguiStroke::new((0.35 * px_per_mm).clamp(0.6, 5.0), col)));
                        }
                    }
                }
            }
        }

        // Direct inline PDF text replacement overrides
        for ov in &page.pdf_text_overrides {
            if !vis_layer(ov.layer_id) { continue; }
            let r = Rect::from_two_pos(to_scr(ov.rect_mm[0], ov.rect_mm[1]), to_scr(ov.rect_mm[2], ov.rect_mm[3]));
            painter.rect_filled(r, CornerRadius::same(2), ov.bg_color.to_egui());
            let fpx = (ov.font_size_pt * 0.3527 * px_per_mm).clamp(1.5, 220.0);
            let clip_p = painter.with_clip_rect(r.intersect(painter.clip_rect()));
            clip_p.text(
                Pos2::new(r.left() + (0.5 * px_per_mm).max(0.5), r.center().y),
                egui::Align2::LEFT_CENTER,
                &ov.replacement_text,
                FontId::proportional(fpx),
                ov.color.to_egui(),
            );
        }

        // Custom interactive page / external hyperlinks
        let show_boxes = app.tools.active_tool == ActiveTool::Hyperlink;
        for hl in &page.hyperlinks {
            if !vis_layer(hl.layer_id) { continue; }
            let r = Rect::from_two_pos(to_scr(hl.rect_mm[0], hl.rect_mm[1]), to_scr(hl.rect_mm[2], hl.rect_mm[3]));
            let stroke_col = if show_boxes {
                accent_color()
            } else {
                accent_color().gamma_multiply(0.35)
            };
            painter.rect_stroke(r, CornerRadius::same(2), EguiStroke::new(1.2_f32, stroke_col), egui::StrokeKind::Outside);
            if show_boxes && !hl.label.is_empty() {
                painter.text(
                    Pos2::new(r.left(), r.top() - 2.0),
                    egui::Align2::LEFT_BOTTOM,
                    &hl.label,
                    FontId::proportional(10.0),
                    accent_color(),
                );
            }
        }
    }

    // Active TextSelect highlight quads / drag rectangle
    if let Some((dp_idx, a, b)) = app.text_selection_drag
        && dp_idx == page_idx
    {
        let r = Rect::from_two_pos(to_scr(a.0, a.1), to_scr(b.0, b.1));
        painter.rect_filled(r, CornerRadius::same(4), accent_color().gamma_multiply(0.18));
        painter.rect_stroke(r, CornerRadius::same(4), EguiStroke::new(1.4_f32, accent_color()), egui::StrokeKind::Outside);
    } else if let Some((sp_idx, _)) = app.text_selection_rect
        && sp_idx == page_idx
    {
        let acc = accent_color();
        for &[x0, y0, x1, y1] in &app.selected_pdf_quads {
            let r = Rect::from_two_pos(to_scr(x0, y0), to_scr(x1, y1));
            painter.rect_filled(r, CornerRadius::same(2), acc.gamma_multiply(0.26));
            painter.rect_stroke(r, CornerRadius::same(2), EguiStroke::new(0.8_f32, acc.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        }
    }
}

pub fn handle_hyperlink_click_if_any(
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_idx: usize,
    x_mm: f32,
    y_mm: f32,
) -> bool {
    let target = app.open_docs.get(tab_idx).and_then(|d| d.notebook.pages.get(page_idx)).and_then(|p| {
        p.hyperlinks
            .iter()
            .find(|h| x_mm >= h.rect_mm[0] && x_mm <= h.rect_mm[2] && y_mm >= h.rect_mm[1] && y_mm <= h.rect_mm[3])
            .map(|h| h.target.clone())
    });
    match target {
        Some(HyperlinkTarget::Page(target_p)) => {
            if let Some(doc) = app.open_docs.get_mut(tab_idx) {
                let max_p = doc.notebook.pages.len().saturating_sub(1);
                doc.go_to_page(target_p.min(max_p));
            }
            true
        }
        Some(HyperlinkTarget::ExternalUrl(url)) => {
            // Mandatory external-link security confirmation prompt.
            app.pending_external_url = Some(url);
            true
        }
        None => false,
    }
}

pub fn handle_step2b_tool_input(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_rects: &[(usize, Rect)],
    px_per_mm: f32,
    response: &egui::Response,
) {
    let tool = if app.translate_pick_mode {
        ActiveTool::TextSelect
    } else {
        app.tools.active_tool
    };
    let to_mm = |p: Pos2| -> Option<(usize, f32, f32)> {
        page_rects
            .iter()
            .find(|(_, r)| r.contains(p))
            .map(|(i, r)| (*i, (p.x - r.left()) / px_per_mm, (p.y - r.top()) / px_per_mm))
    };

    match tool {
        ActiveTool::Eyedropper => {
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
                && let Some((p_idx, x, y)) = to_mm(pos)
            {
                let sampled = {
                    let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
                    page.shapes
                        .iter()
                        .rev()
                        .find(|s| s.aabb().contains_point(x, y))
                        .map(|s| s.stroke_color)
                        .or_else(|| {
                            page.strokes
                                .iter()
                                .rev()
                                .find(|s| s.aabb.contains_point(x, y))
                                .map(|s| s.color)
                        })
                        .or_else(|| {
                            page.text_markups
                                .iter()
                                .rev()
                                .find(|t| t.aabb().contains_point(x, y))
                                .map(|t| t.color)
                        })
                        .or_else(|| {
                            page.sticky_notes
                                .iter()
                                .rev()
                                .find(|n| n.aabb().contains_point(x, y))
                                .map(|n| n.color)
                        })
                        .unwrap_or_else(|| page.theme.bg_color())
                };
                let idx = app.tools.pen_color_idx.min(app.tools.pen_colors.len().saturating_sub(1));
                app.tools.pen_colors[idx] = sampled;
                app.tools.hex_input = sampled.to_hex();
                app.notify(format!("Sampled {}", sampled.to_hex()));
            }
        }
        ActiveTool::FormatPainter => {
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
                && let Some((p_idx, x, y)) = to_mm(pos)
            {
                if let Some(style) = app.format_painter_style {
                    let doc = &mut app.open_docs[tab_idx];
                    let page = &mut doc.notebook.pages[p_idx];
                    let mut changed = false;
                    if let Some(sh) = page.shapes.iter_mut().rev().find(|s| s.aabb().contains_point(x, y)) {
                        sh.stroke_color = style.0;
                        sh.fill_color = style.1;
                        sh.stroke_width_mm = style.2;
                        sh.dash = style.3;
                        sh.hatch = style.4;
                        sh.start_arrow = style.5;
                        sh.end_arrow = style.6;
                        sh.opacity = style.7;
                        changed = true;
                    } else if let Some(st) = page.strokes.iter_mut().rev().find(|s| s.aabb.contains_point(x, y)) {
                        st.color = style.0;
                        st.base_width_mm = style.2;
                        changed = true;
                    } else if let Some(tm) = page.text_markups.iter_mut().rev().find(|t| t.aabb().contains_point(x, y)) {
                        tm.color = style.0;
                        tm.opacity = style.7;
                        changed = true;
                    }
                    if changed {
                        page.bump_dirty();
                        doc.dirty = true;
                        app.notify("Applied copied formatting");
                    }
                } else {
                    let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
                    if let Some(sh) = page.shapes.iter().rev().find(|s| s.aabb().contains_point(x, y)) {
                        app.format_painter_style = Some((
                            sh.stroke_color,
                            sh.fill_color,
                            sh.stroke_width_mm,
                            sh.dash,
                            sh.hatch,
                            sh.start_arrow,
                            sh.end_arrow,
                            sh.opacity,
                        ));
                        app.notify("Copied shape style — click target to paste");
                    } else if let Some(st) = page.strokes.iter().rev().find(|s| s.aabb.contains_point(x, y)) {
                        app.format_painter_style = Some((
                            st.color,
                            None,
                            st.base_width_mm,
                            app.active_shape_dash,
                            app.active_shape_hatch,
                            app.active_shape_start_arrow,
                            app.active_shape_end_arrow,
                            1.0,
                        ));
                        app.notify("Copied stroke style — click target to paste");
                    } else if let Some(tm) = page.text_markups.iter().rev().find(|t| t.aabb().contains_point(x, y)) {
                        app.format_painter_style = Some((
                            tm.color,
                            None,
                            0.6,
                            app.active_shape_dash,
                            app.active_shape_hatch,
                            app.active_shape_start_arrow,
                            app.active_shape_end_arrow,
                            tm.opacity,
                        ));
                        app.notify("Copied markup style — click target to paste");
                    }
                }
            }
        }
        ActiveTool::TextSelect | ActiveTool::Snapshot | ActiveTool::Hyperlink => {
            let drag_started = response.drag_started();
            let dragged = response.dragged();
            let drag_stopped = response.drag_stopped();
            if drag_started && let Some(pos) = response.interact_pointer_pos() && let Some((p_idx, x, y)) = to_mm(pos) {
                app.text_selection_drag = Some((p_idx, (x, y), (x, y)));
            } else if dragged
                && let Some(pos) = ctx.input(|i| i.pointer.latest_pos())
                && let Some((dp_idx, a, _)) = app.text_selection_drag
                && let Some((_, r)) = page_rects.iter().find(|(idx, _)| *idx == dp_idx)
            {
                let x = ((pos.x - r.left()) / px_per_mm).max(0.0);
                let y = ((pos.y - r.top()) / px_per_mm).max(0.0);
                app.text_selection_drag = Some((dp_idx, a, (x, y)));
            } else if drag_stopped
                && let Some((p_idx, a, b)) = app.text_selection_drag.take()
            {
                let rect_mm = [a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)];
                if (rect_mm[2] - rect_mm[0]) < 2.0 && (rect_mm[3] - rect_mm[1]) < 2.0 {
                    return;
                }
                match tool {
                    ActiveTool::Hyperlink => {
                        app.hyperlink_draft = Some((p_idx, rect_mm, 1, "https://".to_string(), "Link".to_string()));
                    }
                    ActiveTool::TextSelect => {
                        let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
                        let mut parts: Vec<String> = Vec::new();
                        let mut quads: Vec<[f32; 4]> = Vec::new();
                        let has_ocr = !page.ocr_spans.is_empty();
                        for sp in page.pdf_text_spans.iter() {
                            let chars: Vec<char> = sp.text.chars().collect();
                            let char_total = chars.len();
                            if char_total == 0 {
                                continue;
                            }
                            let exact = sp.offsets_mm.len() == char_total + 1;
                            let h_mm = if sp.height_mm > 0.0 { sp.height_mm } else { (sp.font_size_pt * 0.3527).max(2.5) };
                            let w_mm = if sp.width_mm > 0.0 {
                                sp.width_mm
                            } else {
                                (char_total as f32 * h_mm * 0.55).max(3.0)
                            };
                            let (min_x, min_y, max_x, max_y) = (sp.x_mm, sp.y_mm, sp.x_mm + w_mm, sp.y_mm + h_mm);
                            if max_x >= rect_mm[0] && min_x <= rect_mm[2] && max_y >= rect_mm[1] && min_y <= rect_mm[3] {
                                if exact {
                                    let mut first = None;
                                    let mut last = 0usize;
                                    for i in 0..char_total {
                                        let cx0 = sp.x_mm + sp.offsets_mm[i];
                                        let cx1 = sp.x_mm + sp.offsets_mm[i + 1].max(sp.offsets_mm[i] + 0.2);
                                        if cx1 >= rect_mm[0] && cx0 <= rect_mm[2] {
                                            if first.is_none() {
                                                first = Some(i);
                                            }
                                            last = i;
                                        }
                                    }
                                    if let Some(a) = first {
                                        let sub: String = chars[a..=last].iter().collect();
                                        let trimmed = sub.trim();
                                        if !trimmed.is_empty() {
                                            parts.push(trimmed.to_string());
                                            let qx0 = sp.x_mm + sp.offsets_mm[a];
                                            let qx1 = sp.x_mm + sp.offsets_mm[last + 1];
                                            quads.push([qx0, min_y, qx1.max(qx0 + 1.0), max_y]);
                                        }
                                    }
                                } else {
                                    parts.push(sp.text.trim().to_string());
                                    quads.push([min_x, min_y, max_x, max_y]);
                                }
                            }
                        }
                        if parts.is_empty() && has_ocr {
                            for sp in &page.ocr_spans {
                                let (min_x, min_y, max_x, max_y) = (sp.bounds.min_x, sp.bounds.min_y, sp.bounds.max_x, sp.bounds.max_y);
                                if max_x >= rect_mm[0] && min_x <= rect_mm[2] && max_y >= rect_mm[1] && min_y <= rect_mm[3] {
                                    let t = sp.text.trim();
                                    if !t.is_empty() {
                                        parts.push(t.to_string());
                                        quads.push([min_x, min_y, max_x, max_y]);
                                    }
                                }
                            }
                        }
                        if quads.is_empty() {
                            quads.push(rect_mm);
                        }
                        let joined = parts.join(" ");
                        app.selected_pdf_text = joined.clone();
                        if app.translate_pick_mode {
                            app.translate_pick_mode = false;
                            if joined.trim().is_empty() {
                                app.notify("No selectable text in marked area — try OCR first");
                                app.translate_open = true;
                            } else {
                                app.open_translate(Some(joined));
                            }
                            app.text_selection_rect = None;
                            app.selected_pdf_quads.clear();
                        } else {
                            app.selected_pdf_quads = quads;
                            app.text_selection_rect = Some((p_idx, rect_mm));
                        }
                    }
                    ActiveTool::Snapshot => {
                        take_page_snapshot(app, tab_idx, p_idx, rect_mm);
                    }
                    _ => {}
                }
            } else if tool == ActiveTool::Hyperlink
                && response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
                && let Some((p_idx, x, y)) = to_mm(pos)
            {
                handle_hyperlink_click_if_any(app, tab_idx, p_idx, x, y);
            }
        }
        _ => {}
    }
}

fn take_page_snapshot(app: &mut NoteSysApp, tab_idx: usize, p_idx: usize, rect_mm: [f32; 4]) {
    let w_mm = (rect_mm[2] - rect_mm[0]).max(8.0);
    let h_mm = (rect_mm[3] - rect_mm[1]).max(8.0);
    let bg = app.open_docs[tab_idx].notebook.pages[p_idx].theme.bg_color();
    let p_rgb = app.tools.page_color_mode.process_rgb([bg.r, bg.g, bg.b]);
    let pw = ((w_mm * 4.0) as u32).clamp(32, 1600);
    let ph = ((h_mm * 4.0) as u32).clamp(32, 1600);
    let mut img = image::RgbaImage::from_pixel(pw, ph, image::Rgba([p_rgb[0], p_rgb[1], p_rgb[2], 255]));
    // Composite strokes inside the snapshot bounds
    let sx = pw as f32 / w_mm;
    let sy = ph as f32 / h_mm;
    for st in &app.open_docs[tab_idx].notebook.pages[p_idx].strokes {
        let sc = app.tools.page_color_mode.process_rgb([st.color.r, st.color.g, st.color.b]);
        for s in st.samples.iter() {
            if s.x >= rect_mm[0] && s.x <= rect_mm[2] && s.y >= rect_mm[1] && s.y <= rect_mm[3] {
                let px = (((s.x - rect_mm[0]) * sx) as i32).clamp(0, (pw as i32 - 1).max(0)) as u32;
                let py = (((s.y - rect_mm[1]) * sy) as i32).clamp(0, (ph as i32 - 1).max(0)) as u32;
                img.put_pixel(px, py, image::Rgba([sc[0], sc[1], sc[2], 255]));
            }
        }
    }
    let mut png = Vec::new();
    if image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&img, pw, ph, image::ExtendedColorType::Rgba8)
        .is_ok()
    {
        let doc = &mut app.open_docs[tab_idx];
        doc.push_undo_snapshot(p_idx);
        let (pw_mm, ph_mm) = (
            doc.notebook.pages[p_idx].width_mm,
            doc.notebook.pages[p_idx].height_mm,
        );
        let key = format!("snap_{}.png", Uuid::new_v4());
        doc.assets.files.insert(key.clone(), png);
        doc.notebook.pages[p_idx].images.push(PageImage {
            id: Uuid::new_v4(),
            asset_name: key,
            x: (rect_mm[0] + 6.0).min((pw_mm - w_mm).max(4.0)),
            y: (rect_mm[1] + 6.0).min((ph_mm - h_mm).max(4.0)),
            width: w_mm,
            height: h_mm,
            ..Default::default()
        });
        doc.dirty = true;
        app.notify("Captured Page Snapshot as reusable image");
    }
}

pub fn show_lasso_step2b_buttons(ui: &mut egui::Ui, app: &mut NoteSysApp, tab_idx: usize, p_idx: usize) {
    let has_strokes = !app.open_docs[tab_idx].lasso.stroke_ids.is_empty();
    if !has_strokes {
        return;
    }
    ui.separator();
    if ui.small_button("Group").on_hover_text("Group selected strokes").clicked() {
        let doc = &mut app.open_docs[tab_idx];
        doc.push_undo_snapshot(p_idx);
        if lasso::group_selected_strokes(&mut doc.notebook.pages[p_idx], &doc.lasso).is_some() {
            doc.dirty = true;
            app.notify("Grouped strokes");
        }
    }
    if ui.small_button("Ungroup").clicked() {
        let doc = &mut app.open_docs[tab_idx];
        doc.push_undo_snapshot(p_idx);
        if lasso::ungroup_selected_strokes(&mut doc.notebook.pages[p_idx], &doc.lasso) {
            doc.dirty = true;
            app.notify("Ungrouped strokes");
        }
    }
    if ui.small_button("Simplify").on_hover_text("RDP vector point simplify").clicked() {
        let doc = &mut app.open_docs[tab_idx];
        doc.push_undo_snapshot(p_idx);
        let ids = doc.lasso.stroke_ids.clone();
        for s in &mut doc.notebook.pages[p_idx].strokes {
            if ids.contains(&s.id) {
                let smp = smoothing_core::rdp_simplify(&s.samples, 0.35);
                s.samples = std::sync::Arc::new(smp);
                s.recompute_aabb();
            }
        }
        doc.invalidate_quadtree(p_idx);
        doc.notebook.pages[p_idx].bump_ink();
        doc.dirty = true;
    }
    if ui.small_button("Smooth").on_hover_text("Chaikin stroke smooth").clicked() {
        let doc = &mut app.open_docs[tab_idx];
        doc.push_undo_snapshot(p_idx);
        let ids = doc.lasso.stroke_ids.clone();
        for s in &mut doc.notebook.pages[p_idx].strokes {
            if ids.contains(&s.id) {
                let smp = smoothing_core::chaikin_smooth(&s.samples, 2);
                s.samples = std::sync::Arc::new(smp);
                s.recompute_aabb();
            }
        }
        doc.invalidate_quadtree(p_idx);
        doc.notebook.pages[p_idx].bump_ink();
        doc.dirty = true;
    }
    if ui.small_button("Outline").on_hover_text("Convert stroke to filled Polygon outline").clicked() {
        let doc = &mut app.open_docs[tab_idx];
        doc.push_undo_snapshot(p_idx);
        let ids = doc.lasso.stroke_ids.clone();
        let mut created = Vec::new();
        for s in &doc.notebook.pages[p_idx].strokes {
            if ids.contains(&s.id) {
                let poly = smoothing_core::stroke_to_outline_polygon(s);
                if poly.len() >= 3 {
                    created.push(VectorShape::simple(ShapeKind::Polygon, poly, s.color, Some(s.color), 0.3));
                }
            }
        }
        let n = created.len();
        doc.notebook.pages[p_idx].shapes.extend(created);
        doc.notebook.pages[p_idx].bump_shape();
        doc.dirty = true;
        app.notify(format!("Outlined {n} stroke(s) to polygon"));
    }
}

pub fn show_step2b_modals(ctx: &egui::Context, app: &mut NoteSysApp) {
    use crate::ui::icons::IconKind;
    use crate::ui::widgets::{action_button, action_button_colored, full_width_button, group, row_icon, section_label, segmented, settings_sheet};

    // 1. Floating Text Select Action Bar (borderless Mica pill, zero Window chrome)
    if let Some((p_idx, rect_mm)) = app.text_selection_rect {
        let mut close_sel = false;
        let mut add_markup: Option<TextMarkupKind> = None;
        let area = egui::Area::new(egui::Id::new("step2b_text_select_bar"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(Pos2::new(ctx.screen_rect().center().x, ctx.screen_rect().bottom() - 72.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 18, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(12, 8), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if action_button(ui, Some(IconKind::Highlighter), "Highlight", false).clicked() {
                            add_markup = Some(TextMarkupKind::Highlight);
                        }
                        if action_button(ui, None, "Underline", false).clicked() {
                            add_markup = Some(TextMarkupKind::Underline);
                        }
                        if action_button(ui, None, "Strike", false).clicked() {
                            add_markup = Some(TextMarkupKind::Strikeout);
                        }
                        if action_button(ui, None, "Squiggly", false).clicked() {
                            add_markup = Some(TextMarkupKind::Squiggly);
                        }
                        ui.separator();
                        if action_button(ui, Some(IconKind::Copy), "Copy", false).clicked() {
                            ctx.copy_text(app.selected_pdf_text.clone());
                            app.notify("Copied text");
                        }
                        if action_button(ui, Some(IconKind::Copy), "Clean", false).clicked() {
                            let cleaned = richtext::clean_extracted_text(&app.selected_pdf_text);
                            ctx.copy_text(cleaned);
                            app.notify("Copied cleaned text");
                        }
                        if action_button(ui, Some(IconKind::Translate), "Translate", true).clicked() {
                            let sel = app.selected_pdf_text.clone();
                            app.open_translate(Some(sel));
                        }
                        if action_button(ui, Some(IconKind::TextBox), "Edit", false).clicked() {
                            let orig = app.selected_pdf_text.clone();
                            app.editing_pdf_override = Some((p_idx, rect_mm, orig.clone(), orig));
                        }
                        if action_button(ui, Some(IconKind::Bookmark), "Define", false).clicked() {
                            let first_word = app.selected_pdf_text.split_whitespace().next().unwrap_or("").to_string();
                            app.dict_lookup_query = first_word;
                            app.dict_lookup_open = true;
                        }
                        if crate::ui::icons::dark_icon_button(ui, IconKind::Close, false, "Close", 28.0).clicked() {
                            close_sel = true;
                        }
                    });
                });
            });
        crate::ui::motion::pop_layer(ctx, area.response.layer_id, egui::Id::new("text_sel_bar_pop"), Pos2::new(ctx.screen_rect().center().x, ctx.screen_rect().bottom() - 72.0), 0.94);
        if let Some(kind) = add_markup
            && let Some(doc) = app.open_docs.get_mut(app.active_tab)
        {
            doc.push_undo_snapshot(p_idx);
            let quads = if app.selected_pdf_quads.is_empty() { vec![rect_mm] } else { app.selected_pdf_quads.clone() };
            let color = match kind {
                TextMarkupKind::Highlight => RgbaColor::rgb(255, 224, 0),
                TextMarkupKind::Underline => RgbaColor::rgb(0, 122, 255),
                TextMarkupKind::Strikeout => RgbaColor::rgb(229, 69, 58),
                TextMarkupKind::Squiggly => RgbaColor::rgb(52, 199, 89),
            };
            doc.notebook.pages[p_idx].text_markups.push(TextMarkup {
                id: Uuid::new_v4(),
                kind,
                quads_mm: quads,
                color,
                opacity: 1.0,
                text_excerpt: app.selected_pdf_text.clone(),
                note: String::new(),
                author: String::new(),
                created_at: Utc::now(),
                replies: Vec::new(),
                layer_id: None,
                custom_fields: HashMap::new(),
            });
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
            close_sel = true;
        }
        if close_sel {
            app.text_selection_rect = None;
            app.selected_pdf_quads.clear();
        }
    }

    // 2. Direct PDF Text Replacement Sheet
    if let Some((p_idx, rect_mm, orig, mut draft)) = app.editing_pdf_override.clone() {
        let mut save = false;
        let out = settings_sheet(ctx, "edit_pdf_text_sheet", "Edit PDF Text", "Apply", 480.0, 400.0, |ui| {
            section_label(ui, "Replacement text");
            ui.add(egui::TextEdit::multiline(&mut draft).desired_rows(4).desired_width(ui.available_width()));
            ui.add_space(10.0);
            if full_width_button(ui, Some(IconKind::Check), "Apply Replacement", true, false).clicked() {
                save = true;
            }
        });
        if (out.done || save) && let Some(doc) = app.open_docs.get_mut(app.active_tab) {
            doc.push_undo_snapshot(p_idx);
            let bg = doc.notebook.pages[p_idx].theme.bg_color();
            let ink_col = if doc.notebook.pages[p_idx].theme == crate::model::document::PaperTheme::Dark {
                RgbaColor::rgb(235, 238, 245)
            } else {
                RgbaColor::rgb(20, 22, 26)
            };
            doc.notebook.pages[p_idx].pdf_text_overrides.push(PdfTextOverride {
                id: Uuid::new_v4(),
                rect_mm,
                original_text: orig,
                replacement_text: draft,
                font_size_pt: 11.0,
                color: ink_col,
                bg_color: bg,
                layer_id: None,
            });
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
            app.editing_pdf_override = None;
        } else if out.cancel {
            app.editing_pdf_override = None;
        } else {
            app.editing_pdf_override = Some((p_idx, rect_mm, orig, draft));
        }
    }

    // 3. Hyperlink Creator Sheet
    if let Some((p_idx, rect_mm, mut kind_idx, mut val, mut label)) = app.hyperlink_draft.clone() {
        let mut save = false;
        let out = settings_sheet(ctx, "insert_hyperlink_sheet", "Insert Hyperlink", "Done", 480.0, 380.0, |ui| {
            section_label(ui, "Link Target");
            group(ui, "", "", |ui| {
                row_icon(ui, true, Some(IconKind::Bookmark), "Destination", |ui| {
                    segmented(ui, &mut kind_idx, &[(0u8, "Page Number"), (1u8, "External URL")]);
                });
                row_icon(ui, false, Some(IconKind::TextBox), "Label", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut label).desired_width(220.0));
                });
                row_icon(ui, false, Some(IconKind::Page), if kind_idx == 0 { "Page (1..N)" } else { "URL" }, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut val).desired_width(220.0));
                });
            });
            ui.add_space(10.0);
            if full_width_button(ui, Some(IconKind::Check), "Create Link", true, false).clicked() {
                save = true;
            }
        });
        if (out.done || save) && let Some(doc) = app.open_docs.get_mut(app.active_tab) {
            let target = if kind_idx == 0 {
                HyperlinkTarget::Page(val.trim().parse::<usize>().unwrap_or(1).saturating_sub(1))
            } else {
                HyperlinkTarget::ExternalUrl(val.trim().to_string())
            };
            doc.push_undo_snapshot(p_idx);
            doc.notebook.pages[p_idx].hyperlinks.push(PageHyperlink {
                id: Uuid::new_v4(),
                rect_mm,
                label,
                target,
                layer_id: None,
            });
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
            app.hyperlink_draft = None;
        } else if out.cancel {
            app.hyperlink_draft = None;
        } else {
            app.hyperlink_draft = Some((p_idx, rect_mm, kind_idx, val, label));
        }
    }

    // 4. External Hyperlink Confirmation Sheet
    if let Some(url) = app.pending_external_url.clone() {
        let mut allow = false;
        let out = settings_sheet(ctx, "external_link_sheet", "External Link", "Cancel", 480.0, 300.0, |ui| {
            group(ui, "Destination", "Only open links you trust.", |ui| {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&url).monospace().color(accent_color())).wrap());
                ui.add_space(8.0);
            });
            ui.add_space(10.0);
            if full_width_button(ui, Some(IconKind::Export), "Open in Browser", true, false).clicked() {
                allow = true;
            }
        });
        if allow {
            if !crate::ui::cloud_page::safe_open_url(ctx, &url) {
                app.notify("Blocked unsafe link scheme (only http/https/mailto/tel are allowed)");
            }
            app.pending_external_url = None;
        } else if out.done || out.cancel {
            app.pending_external_url = None;
        }
    }

    // 5. LaTeX Equation Editor Sheet
    if app.show_latex_modal {
        let mut insert_eq = false;
        let out = settings_sheet(ctx, "latex_editor_sheet", "LaTeX Equation", "Done", 540.0, 440.0, |ui| {
            section_label(ui, "Expression");
            ui.add(egui::TextEdit::multiline(&mut app.latex_input).desired_rows(3).desired_width(ui.available_width()));
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (lbl, snippet) in [
                    ("Frac", r"\frac{a}{b}"),
                    ("Sqrt", r"\sqrt{x^2 + y^2}"),
                    ("Sum", r"\sum_{i=1}^{n} x_i"),
                    ("Int", r"\int_{a}^{b} f(x)\,dx"),
                    ("Matrix", r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}"),
                ] {
                    if action_button(ui, None, lbl, false).clicked() {
                        app.latex_input.push(' ');
                        app.latex_input.push_str(snippet);
                    }
                }
            });
            if let Some(err) = &app.latex_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).size(FONT_SUBTITLE).color(ACCENT_DANGER));
            }
            ui.add_space(10.0);
            if full_width_button(ui, Some(IconKind::Grid), "Render & Insert Equation", true, false).clicked() {
                insert_eq = true;
            }
        });
        if insert_eq {
            let color = app.tools.active_pen_color();
            match latex_svg::rasterize_latex_to_png(&app.latex_input, color, 2.0) {
                Ok((png, pw, ph)) => {
                    if let Some(doc) = app.open_docs.get_mut(app.active_tab) {
                        let p_idx = app.editing_latex_image.map(|x| x.0).unwrap_or(doc.active_page);
                        doc.push_undo_snapshot(p_idx);
                        let key = format!("latex_{}.png", Uuid::new_v4());
                        doc.assets.files.insert(key.clone(), png);
                        let w_mm = (pw as f32 / 6.0).clamp(18.0, 140.0);
                        let h_mm = (w_mm * (ph as f32 / pw.max(1) as f32)).max(8.0);
                        if let Some((_, img_id)) = app.editing_latex_image.take()
                            && let Some(ex) = doc.notebook.pages[p_idx].images.iter_mut().find(|i| i.id == img_id)
                        {
                            let old_name = std::mem::replace(&mut ex.asset_name, key);
                            ex.width = w_mm;
                            ex.height = h_mm;
                            ex.latex_source = Some(app.latex_input.clone());
                            doc.forget_image(&old_name);
                        } else {
                            doc.notebook.pages[p_idx].images.push(PageImage {
                                id: Uuid::new_v4(),
                                asset_name: key,
                                x: 35.0,
                                y: 40.0,
                                width: w_mm,
                                height: h_mm,
                                latex_source: Some(app.latex_input.clone()),
                                ..Default::default()
                            });
                        }
                        doc.notebook.pages[p_idx].bump_dirty();
                        doc.notebook.touch();
                        doc.dirty = true;
                    }
                    app.latex_error = None;
                    app.show_latex_modal = false;
                }
                Err(e) => app.latex_error = Some(e),
            }
        } else if out.done || out.cancel {
            app.show_latex_modal = false;
            app.editing_latex_image = None;
        }
    }

    // 6. Custom Signatures Library Sheet
    if app.show_signatures_modal {
        let mut stamp_idx: Option<usize> = None;
        let mut del_idx: Option<usize> = None;
        let out = settings_sheet(ctx, "signatures_sheet", "Custom Signatures", "Done", 500.0, 580.0, |ui| {
            segmented(ui, &mut app.sig_tab, &[(0u8, "Draw Pad"), (1u8, "Type Font"), (2u8, "Import Image")]);
            ui.add_space(6.0);
            group(ui, "", "", |ui| {
                row_icon(ui, true, Some(IconKind::FountainNib), "Preset Name", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut app.sig_name).desired_width(220.0));
                });
            });
            ui.add_space(8.0);
            match app.sig_tab {
                0 => {
                    #[derive(Clone, Copy)]
                    struct SigSpring { x: f32, y: f32, vx: f32, vy: f32, width: f32, held: bool }
                    let sim_id = egui::Id::new("notesys_sig_spring_sim");
                    let mut sim = ui.ctx().data(|d| d.get_temp::<SigSpring>(sim_id)).unwrap_or(SigSpring { x: 0.0, y: 0.0, vx: 0.0, vy: 0.0, width: 0.85, held: false });

                    let (pad, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 168.0), Sense::click_and_drag());
                    let pad_bg = if super::super::theme::is_dark() { Color32::from_gray(18) } else { Color32::WHITE };
                    ui.painter().rect_filled(pad, CornerRadius::same(12), pad_bg);
                    ui.painter().rect_stroke(pad, CornerRadius::same(12), EguiStroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);

                    let line_y = pad.bottom() - 36.0;
                    ui.painter().hline((pad.left() + 20.0)..=(pad.right() - 20.0), line_y, EguiStroke::new(1.0_f32, border_subtle()));
                    if app.sig_strokes.is_empty() && !sim.held {
                        ui.painter().text(
                            Pos2::new(pad.left() + 24.0, line_y - 8.0),
                            egui::Align2::LEFT_BOTTOM,
                            "×  Sign here",
                            egui::FontId::proportional(13.0),
                            text_muted(),
                        );
                    }

                    if resp.hovered() && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
                        app.sig_strokes.pop();
                    }

                    if resp.drag_started() && let Some(pos) = resp.interact_pointer_pos() {
                        let lx = pos.x - pad.left();
                        let ly = pos.y - pad.top();
                        sim = SigSpring { x: lx, y: ly, vx: 0.0, vy: 0.0, width: 0.85, held: true };
                        let sample = StrokeSample { x: lx * 0.25, y: ly * 0.25, pressure: 0.85, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 };
                        app.sig_strokes.push(crate::model::ink::Stroke::new(
                            PenTool::FountainPen,
                            app.tools.active_pen_color(),
                            0.85,
                            vec![sample],
                        ));
                    } else if sim.held && resp.dragged() && let Some(pos) = resp.interact_pointer_pos() {
                        let tx = pos.x - pad.left();
                        let ty = pos.y - pad.top();
                        let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.04);
                        const STEP: f32 = 1.0 / 240.0;
                        let mut rem = dt;
                        while rem > 0.0 {
                            let h = rem.min(STEP);
                            let ax = (tx - sim.x) * 2600.0 - sim.vx * 78.0;
                            let ay = (ty - sim.y) * 2600.0 - sim.vy * 78.0;
                            sim.vx += ax * h;
                            sim.vy += ay * h;
                            sim.x += sim.vx * h;
                            sim.y += sim.vy * h;
                            let speed = sim.vx.hypot(sim.vy);
                            let goal_p = (0.95 - 0.62 * (speed / 1800.0).clamp(0.0, 1.0)).clamp(0.28, 1.0);
                            sim.width += (goal_p - sim.width) * 0.08;
                            if let Some(last) = app.sig_strokes.last_mut() {
                                let sx = sim.x * 0.25;
                                let sy = sim.y * 0.25;
                                let far = last.samples.last().is_none_or(|p| (sx - p.x).hypot(sy - p.y) >= 0.18);
                                if far {
                                    let mut pts = last.samples.to_vec();
                                    pts.push(StrokeSample { x: sx, y: sy, pressure: sim.width, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 });
                                    last.samples = std::sync::Arc::new(pts);
                                    last.recompute_aabb();
                                }
                            }
                            rem -= h;
                        }
                        ui.ctx().request_repaint();
                    }
                    if resp.drag_stopped() {
                        sim.held = false;
                    }
                    ui.ctx().data_mut(|d| d.insert_temp(sim_id, sim));

                    let ink_col = accent_color();
                    for (si, st) in app.sig_strokes.iter().enumerate() {
                        let open = sim.held && si + 1 == app.sig_strokes.len();
                        let n = st.samples.len();
                        for i in 0..n {
                            let s = st.samples[i];
                            let start_t = ((i + 1) as f32 / 7.0).min(1.0);
                            let end_t = if open { 1.0 } else { ((n - i) as f32 / 7.0).min(1.0) };
                            let w = (1.1 + 2.6 * s.pressure) * (0.35 + 0.65 * start_t.min(end_t));
                            let cp = Pos2::new(pad.left() + s.x * 4.0, pad.top() + s.y * 4.0);
                            if i > 0 {
                                let prev = st.samples[i - 1];
                                let pp = Pos2::new(pad.left() + prev.x * 4.0, pad.top() + prev.y * 4.0);
                                ui.painter().line_segment([pp, cp], EguiStroke::new(w, ink_col));
                            }
                            ui.painter().circle_filled(cp, w * 0.5, ink_col);
                        }
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if action_button(ui, Some(IconKind::Undo), "Undo", false).clicked() {
                            app.sig_strokes.pop();
                        }
                        if action_button(ui, Some(IconKind::Trash), "Clear", false).clicked() {
                            app.sig_strokes.clear();
                        }
                        if action_button(ui, Some(IconKind::Check), "Save Signature", true).clicked() && !app.sig_strokes.is_empty() {
                            let preset = SignaturePreset::from_strokes(app.sig_name.clone(), std::mem::take(&mut app.sig_strokes));
                            app.signature_library.items.push(preset);
                            let _ = app.signature_library.save();
                        }
                    });
                }
                1 => {
                    group(ui, "", "", |ui| {
                        row_icon(ui, true, Some(IconKind::TextBox), "Text", |ui| {
                            ui.add(egui::TextEdit::singleline(&mut app.sig_text).desired_width(220.0));
                        });
                    });
                    ui.add_space(8.0);
                    if full_width_button(ui, Some(IconKind::Check), "Save Typed Signature", true, false).clicked() && !app.sig_text.trim().is_empty() {
                        let preset = SignaturePreset::from_font(app.sig_name.clone(), app.sig_text.clone(), app.sig_font.clone(), app.tools.active_pen_color());
                        app.signature_library.items.push(preset);
                        let _ = app.signature_library.save();
                    }
                }
                _ => {
                    if full_width_button(ui, Some(IconKind::Image), "Choose PNG/JPG File\u{2026}", true, false).clicked()
                        && let Some(p) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg"]).pick_file()
                        && let Ok(bytes) = std::fs::read(p)
                        && let Ok(img) = image::load_from_memory(&bytes)
                    {
                        let mut png = Vec::new();
                        let rgba = img.to_rgba8();
                        if image::codecs::png::PngEncoder::new(&mut png)
                            .write_image(&rgba, rgba.width(), rgba.height(), image::ExtendedColorType::Rgba8)
                            .is_ok()
                        {
                            let aspect = rgba.width() as f32 / rgba.height().max(1) as f32;
                            let preset = SignaturePreset::from_image_png(app.sig_name.clone(), png, aspect);
                            app.signature_library.items.push(preset);
                            let _ = app.signature_library.save();
                        }
                    }
                }
            }
            section_label(ui, &format!("Saved Signatures ({})", app.signature_library.items.len()));
            group(ui, "", "", |ui| {
                for (i, item) in app.signature_library.items.iter().enumerate() {
                    row_icon(ui, i == 0, Some(IconKind::FountainNib), &item.name, |ui| {
                        if crate::ui::icons::icon_button_tinted(ui, IconKind::Trash, "Delete", 28.0, ACCENT_DANGER).clicked() {
                            del_idx = Some(i);
                        }
                        ui.add_space(4.0);
                        if action_button(ui, Some(IconKind::Elements), "Stamp", true).clicked() {
                            stamp_idx = Some(i);
                        }
                    });
                }
            });
        });
        if let Some(i) = stamp_idx
            && let Some(preset) = app.signature_library.items.get(i).cloned()
            && let Some(doc) = app.open_docs.get_mut(app.active_tab)
        {
            let p_idx = doc.active_page;
            doc.push_undo_snapshot(p_idx);
            preset.stamp_onto_page(&mut doc.notebook.pages[p_idx], &mut doc.assets.files, 45.0, 65.0);
            doc.dirty = true;
            app.notify(format!("Stamped signature '{}'", preset.name));
            app.show_signatures_modal = false;
        }
        if let Some(i) = del_idx
            && i < app.signature_library.items.len()
        {
            app.signature_library.items.remove(i);
            let _ = app.signature_library.save();
        }
        if out.done || out.cancel {
            app.show_signatures_modal = false;
        }
    }

    // 7. Webcam Photo Capture Sheet
    if app.webcam_modal_open {
        let mut do_capture = false;
        let mut refresh_cams = false;
        if !app.webcam_cameras_loaded {
            app.webcam_cameras = webcam::list_cameras();
            app.webcam_cameras_loaded = true;
        }
        let out = settings_sheet(ctx, "webcam_sheet", "Insert from Webcam", "Done", 460.0, 400.0, |ui| {
            section_label(ui, "Camera");
            if app.webcam_cameras.is_empty() {
                ui.label(RichText::new("No active system camera driver listed — capture will still probe MediaCapture if available.").size(FONT_SUBTITLE).color(text_secondary()));
            } else {
                group(ui, "", "", |ui| {
                    for (i, cam) in app.webcam_cameras.iter().enumerate() {
                        if crate::ui::widgets::check_row(ui, i == 0, &cam.name, app.webcam_selected_idx == cam.index) {
                            app.webcam_selected_idx = cam.index;
                        }
                    }
                });
            }
            if let Some(err) = &app.webcam_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).size(FONT_SUBTITLE).color(ACCENT_DANGER));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if action_button(ui, Some(IconKind::Camera), "Capture & Insert", true).clicked() {
                    do_capture = true;
                }
                if action_button(ui, Some(IconKind::Rotate), "Refresh", false).clicked() {
                    refresh_cams = true;
                }
            });
        });
        if refresh_cams {
            app.webcam_cameras = webcam::list_cameras();
        }
        if do_capture {
            match webcam::capture_still_png(app.webcam_selected_idx) {
                Ok(frame) => {
                    if let Some(doc) = app.open_docs.get_mut(app.active_tab) {
                        let p_idx = doc.active_page;
                        doc.push_undo_snapshot(p_idx);
                        let key = format!("cam_{}.png", Uuid::new_v4());
                        doc.assets.files.insert(key.clone(), frame.png_bytes);
                        let w_mm = 90.0;
                        let h_mm = (w_mm * frame.height as f32 / frame.width.max(1) as f32).clamp(24.0, 140.0);
                        doc.notebook.pages[p_idx].images.push(PageImage {
                            id: Uuid::new_v4(),
                            asset_name: key,
                            x: 35.0,
                            y: 45.0,
                            width: w_mm,
                            height: h_mm,
                            ..Default::default()
                        });
                        doc.notebook.pages[p_idx].bump_dirty();
                        doc.notebook.touch();
                        doc.dirty = true;
                        app.notify(format!("Captured photo from {}", frame.device_name));
                    }
                    app.webcam_error = None;
                    app.webcam_modal_open = false;
                    app.webcam_cameras_loaded = false;
                }
                Err(e) => app.webcam_error = Some(e.to_string()),
            }
        } else if out.done || out.cancel {
            app.webcam_modal_open = false;
            app.webcam_cameras_loaded = false;
        }
    }

    // 8. Image Cropper Sheet
    if let Some((p_idx, img_id, mut uv)) = app.crop_image_target {
        let mut apply_uv = false;
        let mut apply_destructive = false;
        let mut remove_background = false;
        let mut reset_uv = false;
        let [u0, v0, u1, v1] = uv;
        let out = settings_sheet(ctx, "crop_image_sheet", "Crop Image", "Done", 460.0, 420.0, |ui| {
            section_label(ui, "Crop Bounds");
            group(ui, "", "", |ui| {
                row_icon(ui, true, Some(IconKind::Image), "Left U", |ui| {
                    ui.add(crate::ui::widgets::LiquidSlider::new(&mut uv[0], 0.0..=(u1 - 0.05).max(0.0)));
                });
                row_icon(ui, false, Some(IconKind::Image), "Right U", |ui| {
                    ui.add(crate::ui::widgets::LiquidSlider::new(&mut uv[2], (u0 + 0.05).min(1.0)..=1.0));
                });
                row_icon(ui, false, Some(IconKind::Image), "Top V", |ui| {
                    ui.add(crate::ui::widgets::LiquidSlider::new(&mut uv[1], 0.0..=(v1 - 0.05).max(0.0)));
                });
                row_icon(ui, false, Some(IconKind::Image), "Bottom V", |ui| {
                    ui.add(crate::ui::widgets::LiquidSlider::new(&mut uv[3], (v0 + 0.05).min(1.0)..=1.0));
                });
            });
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if action_button(ui, Some(IconKind::Check), "Apply Non-Destructive", true).clicked() {
                    apply_uv = true;
                }
                if ui.add_enabled(app.cutout_job.is_none() && !app.tools.read_only, egui::Button::new("Remove background")).on_hover_text("Remove a plain, edge-connected background locally").clicked() { remove_background = true; }
                if action_button(ui, Some(IconKind::Cut), "Bake Crop PNG", false).clicked() {
                    apply_destructive = true;
                }
                if action_button_colored(ui, Some(IconKind::Undo), "Reset", false, false).clicked() {
                    reset_uv = true;
                }
            });
        });
        if remove_background {
            crate::ui::cutout::start(app,ctx,p_idx,img_id);
            app.crop_image_target = None;
        } else if apply_uv && let Some(doc) = app.open_docs.get_mut(app.active_tab) {
            doc.push_undo_snapshot(p_idx);
            if let Some(im) = doc.notebook.pages[p_idx].images.iter_mut().find(|i| i.id == img_id) {
                im.crop_uv = Some(uv);
                doc.notebook.pages[p_idx].bump_dirty();
                doc.notebook.touch();
                doc.dirty = true;
            }
            app.crop_image_target = None;
        } else if apply_destructive && let Some(doc) = app.open_docs.get_mut(app.active_tab) {
            doc.push_undo_snapshot(p_idx);
            if let Some(im) = doc.notebook.pages[p_idx].images.iter_mut().find(|i| i.id == img_id)
                && let Some(raw) = doc.assets.files.get(&im.asset_name)
                && let Ok((cropped, _, _)) = webcam::crop_png_by_uv(raw, uv)
            {
                let name = im.asset_name.clone();
                im.crop_uv = None;
                doc.assets.files.insert(name.clone(), cropped);
                doc.forget_image(&name);
                doc.notebook.pages[p_idx].bump_dirty();
                doc.notebook.touch();
                doc.dirty = true;
            }
            app.crop_image_target = None;
        } else if reset_uv && let Some(doc) = app.open_docs.get_mut(app.active_tab) {
            doc.push_undo_snapshot(p_idx);
            if let Some(im) = doc.notebook.pages[p_idx].images.iter_mut().find(|i| i.id == img_id) {
                im.crop_uv = None;
                doc.notebook.pages[p_idx].bump_dirty();
                doc.notebook.touch();
                doc.dirty = true;
            }
            app.crop_image_target = None;
        } else if out.done || out.cancel {
            app.crop_image_target = None;
        } else {
            app.crop_image_target = Some((p_idx, img_id, uv));
        }
    }
}
