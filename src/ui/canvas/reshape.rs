//! Interactive reshaping of a selected shape: corner and edge handles to resize, vertex handles
//! to reshape, and midpoint handles that curve a line into an arc or add a polygon vertex.
//! The geometry lives in `model::shapes`; this only turns pointer drags into calls.

use super::*;

use crate::model::shapes::{DragTarget, apply_drag, begin_drag, handles};

pub(super) fn show_shape_handles(ctx: &egui::Context, app: &mut NoteSysApp, tab_idx: usize, page_rects: &[(usize, Rect)], px_per_mm: f32) {
    let doc = &app.open_docs[tab_idx];
    let l = &doc.lasso;
    // Handles show when exactly one shape, and nothing else, is selected.
    if l.shape_ids.len() != 1 || !(l.stroke_ids.is_empty() && l.text_ids.is_empty() && l.sticky_ids.is_empty() && l.image_ids.is_empty()) {
        return;
    }
    let (page, id) = (l.page_index, l.shape_ids[0]);
    let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == page).copied() else { return };
    let Some(shape) = doc.notebook.pages.get(page).and_then(|p| p.shapes.iter().find(|s| s.id == id)).cloned() else { return };

    let drag_key = egui::Id::new(("shape_drag", id));
    let mut target: Option<DragTarget> = ctx.data(|d| d.get_temp(drag_key));
    let to_mm = |p: Pos2| ((p.x - page_rect.left()) / px_per_mm, (p.y - page_rect.top()) / px_per_mm);
    let shift = ctx.input(|i| i.modifiers.shift);
    let mut moved = false;
    let mut began = false;

    for (k, h) in handles(&shape).iter().enumerate() {
        let c = Pos2::new(page_rect.left() + h.pos.0 * px_per_mm, page_rect.top() + h.pos.1 * px_per_mm);
        egui::Area::new(egui::Id::new(("shape_handle", id, k)))
            .fixed_pos(c - egui::Vec2::splat(11.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(egui::Vec2::splat(22.0), Sense::drag());
                if resp.hovered() || resp.dragged() {
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }
                if resp.drag_started() {
                    // Snapshot for undo, then pick the handle up. Midpoints reshape the shape first.
                    let doc = &mut app.open_docs[tab_idx];
                    doc.push_undo_snapshot(page);
                    // A connector end being dragged lets go of its shape; it re-attaches on drop.
                    if crate::model::connectors::is_connector(shape.kind) {
                        crate::model::connectors::detach_end(&mut doc.notebook.pages[page], id, k == 0);
                    }
                    if let Some(s) = doc.notebook.pages[page].shapes.iter_mut().find(|s| s.id == id) {
                        target = begin_drag(s, k);
                    }
                    began = true;
                }
                if resp.dragged()
                    && let (Some(t), Some(p)) = (target, resp.interact_pointer_pos())
                {
                    let doc = &mut app.open_docs[tab_idx];
                    if let Some(s) = doc.notebook.pages[page].shapes.iter_mut().find(|s| s.id == id) {
                        apply_drag(s, t, to_mm(p), shift);
                        moved = true;
                    }
                }
                if resp.drag_stopped() {
                    target = None;
                    if crate::model::connectors::is_connector(shape.kind)
                        && let Some(p) = resp.interact_pointer_pos().or_else(|| resp.hover_pos())
                    {
                        let doc = &mut app.open_docs[tab_idx];
                        crate::model::connectors::drop_end(&mut doc.notebook.pages[page], id, k == 0, to_mm(p));
                        doc.invalidate_quadtree(page);
                        doc.dirty = true;
                    }
                }
            });
    }
    if began || moved {
        let doc = &mut app.open_docs[tab_idx];
        if let Some(s) = doc.notebook.pages[page].shapes.iter().find(|s| s.id == id) {
            doc.lasso.bounds = Some(s.aabb());
        }
        doc.invalidate_quadtree(page);
        doc.notebook.touch();
        doc.dirty = true;
        ctx.request_repaint();
    }
    ctx.data_mut(|d| match target {
        Some(t) => d.insert_temp(drag_key, t),
        None => d.remove::<DragTarget>(drag_key),
    });
}

/// Interactive Control-Point Node Editor for a single selected vector stroke (C006/G010):
/// Shows up to 9 evenly spaced control handles along the stroke centerline; dragging any node
/// smoothly deforms neighboring samples with a Gaussian falloff while preserving pressure & tilt.
pub(super) fn show_stroke_control_nodes(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_rects: &[(usize, Rect)],
    px_per_mm: f32,
) {
    let Some(doc) = app.open_docs.get(tab_idx) else { return };
    if !doc.stroke_node_edit {
        return;
    }
    let l = &doc.lasso;
    if l.stroke_ids.len() != 1
        || !(l.shape_ids.is_empty() && l.text_ids.is_empty() && l.sticky_ids.is_empty() && l.image_ids.is_empty())
    {
        return;
    }
    let (page, sid) = (l.page_index, l.stroke_ids[0]);
    let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == page).copied() else { return };
    let Some(stroke) = doc.notebook.pages.get(page).and_then(|p| p.strokes.iter().find(|s| s.id == sid)) else { return };
    let n = stroke.samples.len();
    if n < 3 {
        return;
    }

    let handle_count = n.min(9);
    let node_indices: Vec<usize> = (0..handle_count)
        .map(|k| if handle_count == 1 { 0 } else { k * (n - 1) / (handle_count - 1) })
        .collect();
    let node_pts: Vec<(usize, Pos2)> = node_indices
        .iter()
        .map(|&idx| {
            let s = stroke.samples[idx];
            (idx, Pos2::new(page_rect.left() + s.x * px_per_mm, page_rect.top() + s.y * px_per_mm))
        })
        .collect();

    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("stroke_node_paint")));
    let mut drag_edit: Option<(usize, Vec2, bool)> = None;
    for &(sample_idx, pos) in &node_pts {
        painter.circle_filled(pos, 5.5, Color32::WHITE);
        painter.circle_stroke(pos, 5.5, EguiStroke::new(1.8_f32, accent_color()));
        egui::Area::new(egui::Id::new(("stroke_node", sid, sample_idx)))
            .fixed_pos(pos - Vec2::splat(10.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::drag());
                if resp.hovered() || resp.dragged() {
                    ctx.set_cursor_icon(egui::CursorIcon::Move);
                }
                if resp.dragged() {
                    drag_edit = Some((sample_idx, resp.drag_delta() / px_per_mm, resp.drag_started()));
                }
            });
    }

    if let Some((center_idx, delta_mm, started)) = drag_edit
        && let Some(doc) = app.open_docs.get_mut(tab_idx)
        && page < doc.notebook.pages.len()
    {
        if started {
            doc.push_undo_snapshot(page);
        }
        if let Some(st) = doc.notebook.pages[page].strokes.iter_mut().find(|s| s.id == sid) {
            let mut pts = (*st.samples).clone();
            let sigma = (pts.len() as f32 / (handle_count as f32 * 1.4)).max(2.0);
            for (i, sample) in pts.iter_mut().enumerate() {
                let dist = (i as f32 - center_idx as f32) / sigma;
                let w = (-0.5 * dist * dist).exp();
                if w > 0.02 {
                    sample.x += delta_mm.x * w;
                    sample.y += delta_mm.y * w;
                }
            }
            st.samples = std::sync::Arc::new(pts);
            st.recompute_aabb();
            let new_aabb = st.aabb;
            doc.notebook.pages[page].bump_ink();
            doc.lasso.bounds = Some(new_aabb);
            doc.invalidate_quadtree(page);
            doc.notebook.touch();
            doc.dirty = true;
            ctx.request_repaint();
        }
    }
}

/// Interactive Canvas Draggable Insert/Remove Vertical Space Divider + Live Resizable Reflow Box (C005):
/// When `doc.insert_space_divider_y` is active, renders a full-width horizontal handle directly on
/// the active page; dragging it down inserts space and dragging it up removes space in real time.
pub(super) fn show_interactive_smart_ink_overlays(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_rects: &[(usize, Rect)],
    px_per_mm: f32,
) {
    let Some((p_idx, div_y_mm, view_rot)) = app
        .open_docs
        .get(tab_idx)
        .map(|d| (d.active_page, d.insert_space_divider_y, d.view_rotation_deg))
    else {
        return;
    };

    // Viewport Canvas Rotation HUD Pill (C006/F143) shown whenever canvas view is rotated != 0°
    if view_rot.abs() > 0.5 {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("canvas_rotation_hud"))
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(Pos2::new(screen.center().x, screen.bottom() - 20.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(12, 4), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Canvas View: {:.0}°", view_rot)).size(12.0).strong());
                        if ui.small_button("−15°").clicked()
                            && let Some(d) = app.open_docs.get_mut(tab_idx)
                        {
                            d.view_rotation_deg = (d.view_rotation_deg - 15.0).rem_euclid(360.0);
                        }
                        if ui.small_button("+15°").clicked()
                            && let Some(d) = app.open_docs.get_mut(tab_idx)
                        {
                            d.view_rotation_deg = (d.view_rotation_deg + 15.0).rem_euclid(360.0);
                        }
                        if ui.small_button("Reset 0°").clicked()
                            && let Some(d) = app.open_docs.get_mut(tab_idx)
                        {
                            d.view_rotation_deg = 0.0;
                        }
                    });
                });
            });
    }

    let Some(split_y) = div_y_mm else { return };
    let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == p_idx).copied() else { return };

    let y_scr = page_rect.top() + split_y * px_per_mm;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("insert_space_div")));
    let ac = accent_color();
    painter.line_segment(
        [Pos2::new(page_rect.left(), y_scr), Pos2::new(page_rect.right(), y_scr)],
        EguiStroke::new(2.0_f32, ac),
    );
    let pill = Rect::from_center_size(Pos2::new(page_rect.center().x, y_scr), Vec2::new(190.0, 24.0));
    painter.rect_filled(pill, 12.0, ac);
    painter.text(
        pill.center(),
        Align2::CENTER_CENTER,
        "⇅ Drag to Insert / Remove Space",
        FontId::proportional(11.5),
        Color32::WHITE,
    );

    let mut dy_mm = 0.0_f32;
    let mut started = false;
    let mut close_div = false;
    egui::Area::new(egui::Id::new("insert_space_drag_area"))
        .fixed_pos(Pos2::new(page_rect.left(), y_scr - 14.0))
        .order(egui::Order::Tooltip)
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(Vec2::new(page_rect.width(), 28.0), Sense::click_and_drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if resp.drag_started() {
                started = true;
            }
            if resp.dragged() {
                dy_mm = resp.drag_delta().y / px_per_mm;
            }
            if resp.double_clicked() {
                close_div = true;
            }
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close_div = true;
    }
    if close_div {
        if let Some(doc) = app.open_docs.get_mut(tab_idx) {
            doc.insert_space_divider_y = None;
        }
        return;
    }
    if let Some(doc) = app.open_docs.get_mut(tab_idx)
        && p_idx < doc.notebook.pages.len()
    {
        if started {
            doc.push_undo_snapshot(p_idx);
        }
        if dy_mm.abs() > 0.05 {
            let layers = doc.notebook.layers.clone();
            let moved = crate::engine::smart_ink::insert_vertical_space_filtered(
                &mut doc.notebook.pages[p_idx],
                split_y,
                dy_mm,
                &layers,
                None,
            );
            let max_y = doc.notebook.pages[p_idx].effective_dimensions_mm().1;
            doc.insert_space_divider_y = Some((split_y + dy_mm).clamp(10.0, (max_y - 10.0).max(20.0)));
            if moved > 0 {
                doc.invalidate_quadtree(p_idx);
                doc.notebook.touch();
                doc.dirty = true;
            }
            ctx.request_repaint();
        }
    }
}
