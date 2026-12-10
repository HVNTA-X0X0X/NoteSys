//! Selected text box: outline, eight resize handles, rotation knob, move-by-body with smart
//! alignment guides, double-click to edit. The geometry is in `model::boxes`.

use super::*;

use crate::model::boxes::{BoxGeo, BoxHandle, Guide, align_guides, resize, rotation_to};

const MIN_W_MM: f32 = 18.0;
const MIN_H_MM: f32 = 8.0;
const KNOB_GAP_MM: f32 = 7.0;
const SNAP_MM: f32 = 1.6;

fn geo_of(tb: &TextBox) -> BoxGeo {
    BoxGeo::from_xywh(tb.x, tb.y, tb.width.max(MIN_W_MM), tb.height.max(MIN_H_MM), tb.rotation_deg)
}

fn store(tb: &mut TextBox, g: &BoxGeo) {
    let (x, y, w, h) = g.xywh();
    tb.x = x;
    tb.y = y;
    tb.width = w;
    tb.height = h;
}

pub(super) fn show_textbox_handles(ctx: &egui::Context, app: &mut NoteSysApp, tab_idx: usize, page_rects: &[(usize, Rect)], ppm: f32) {
    let doc = &app.open_docs[tab_idx];
    let l = &doc.lasso;
    if l.text_ids.len() != 1 || !(l.stroke_ids.is_empty() && l.shape_ids.is_empty() && l.sticky_ids.is_empty() && l.image_ids.is_empty()) {
        return;
    }
    let (page, id) = (l.page_index, l.text_ids[0]);
    if doc.active_text_box_id == Some(id) {
        return;
    }
    let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == page).copied() else { return };
    let Some(pg) = doc.notebook.pages.get(page) else { return };
    let Some(tb) = pg.text_boxes.iter().find(|t| t.id == id) else { return };
    let (page_w, page_h) = pg.effective_dimensions_mm();
    let geo = geo_of(tb);
    let others: Vec<_> = pg
        .text_boxes
        .iter()
        .filter(|t| t.id != id)
        .map(|t| { let g = geo_of(t); g.aabb() })
        .chain(pg.shapes.iter().map(|s| { let a = s.aabb(); ((a.min_x, a.min_y), (a.max_x, a.max_y)) }))
        .collect();

    let to_scr = |p: (f32, f32)| Pos2::new(page_rect.left() + p.0 * ppm, page_rect.top() + p.1 * ppm);
    let to_mm = |p: Pos2| ((p.x - page_rect.left()) / ppm, (p.y - page_rect.top()) / ppm);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("tb_handle_paint")));

    // ---- outline, handles and rotation knob
    let corners = geo.corners().map(to_scr);
    let mut outline = corners.to_vec();
    outline.push(corners[0]);
    painter.add(EguiShape::line(outline, EguiStroke::new(1.5_f32, accent_color())));
    let knob = to_scr(geo.rotate_knob(KNOB_GAP_MM));
    painter.line_segment([to_scr(geo.handle_pos(BoxHandle::N)), knob], EguiStroke::new(1.0_f32, accent_color()));
    painter.circle_filled(knob, 9.0, Color32::WHITE);
    painter.circle_stroke(knob, 9.0, EguiStroke::new(1.5_f32, accent_color()));
    crate::ui::icons::paint_icon(&painter, Rect::from_center_size(knob, Vec2::splat(12.0)), crate::ui::icons::IconKind::Rotate, accent_color());
    for h in BoxHandle::ALL {
        let c = to_scr(geo.handle_pos(h));
        painter.circle_filled(c, 5.5, Color32::WHITE);
        painter.circle_stroke(c, 5.5, EguiStroke::new(1.5_f32, accent_color()));
    }

    let shift = ctx.input(|i| i.modifiers.shift);
    let alt = ctx.input(|i| i.modifiers.alt);
    let mut changed = false;
    let mut began = false;
    let mut edit = false;
    let mut new_geo: Option<BoxGeo> = None;
    let mut guides: Vec<Guide> = Vec::new();

    // ---- body: move, double-click to edit (below the handles so they win)
    let (min, max) = geo.aabb();
    let body = Rect::from_min_max(to_scr(min), to_scr(max));
    egui::Area::new(egui::Id::new(("tb_body", id))).fixed_pos(body.min).order(egui::Order::Foreground).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(body.size(), Sense::click_and_drag());
        let inside = resp.interact_pointer_pos().or(resp.hover_pos()).is_some_and(|p| geo.contains(to_mm(p)));
        if inside {
            ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        if resp.double_clicked() && inside {
            edit = true;
        }
        if resp.drag_started() && inside {
            began = true;
        }
        if resp.dragged() && inside {
            let d = resp.drag_delta() / ppm;
            let mut g = geo;
            g.cx += d.x;
            g.cy += d.y;
            if !alt && app.tools.align_objects {
                let (mn, mx) = g.aabb();
                let (corr, gl) = align_guides((mn, mx), &others, (page_w, page_h), 10.0, SNAP_MM);
                g.cx += corr.0;
                g.cy += corr.1;
                guides = gl;
            }
            new_geo = Some(g);
        }
    });

    // ---- resize handles
    for h in BoxHandle::ALL {
        let c = to_scr(geo.handle_pos(h));
        egui::Area::new(egui::Id::new(("tb_handle", id, h as u8))).fixed_pos(c - Vec2::splat(11.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::drag());
            if resp.hovered() || resp.dragged() {
                let (sx, sy) = h.sign();
                // Cursor follows the handle's direction in the box's own frame, rounded to 45 degrees.
                let ang = (sy.atan2(sx).to_degrees() + geo.deg).rem_euclid(180.0);
                ctx.set_cursor_icon(match ((ang / 45.0).round() as i32) % 4 {
                    0 => egui::CursorIcon::ResizeHorizontal,
                    1 => egui::CursorIcon::ResizeNwSe,
                    2 => egui::CursorIcon::ResizeVertical,
                    _ => egui::CursorIcon::ResizeNeSw,
                });
            }
            if resp.drag_started() {
                began = true;
            }
            if resp.dragged()
                && let Some(p) = resp.interact_pointer_pos()
            {
                new_geo = Some(resize(&geo, h, to_mm(p), shift, (MIN_W_MM, MIN_H_MM)));
            }
        });
    }

    // ---- rotation knob
    egui::Area::new(egui::Id::new(("tb_rotate", id))).fixed_pos(knob - Vec2::splat(12.0)).order(egui::Order::Foreground).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::drag());
        if resp.hovered() || resp.dragged() {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        if resp.drag_started() {
            began = true;
        }
        if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let mut g = geo;
            g.deg = rotation_to((geo.cx, geo.cy), to_mm(p), shift.then_some(15.0));
            new_geo = Some(g);
        }
    });

    // Guides while moving.
    for g in &guides {
        let (a, b) = if g.vertical { ((g.at, g.from), (g.at, g.to)) } else { ((g.from, g.at), (g.to, g.at)) };
        painter.line_segment([to_scr(a), to_scr(b)], EguiStroke::new(1.0_f32, ACCENT_DANGER.gamma_multiply(0.85)));
    }

    // Clicking anywhere outside the selected text box body, handles, or rotation knob deselects it
    // cleanly without immediately spawning a new box on click release.
    let knob_rect = Rect::from_center_size(knob, Vec2::splat(28.0));
    let pressed_outside = !began
        && new_geo.is_none()
        && !edit
        && ctx.input(|i| i.pointer.primary_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
            !body.expand(14.0).contains(p) && !knob_rect.contains(p)
        });
    if pressed_outside {
        if let Some(doc) = app.open_docs.get_mut(tab_idx) {
            doc.lasso = Default::default();
        }
        textbox::mark_tb_dismissed(ctx);
        ctx.request_repaint();
        return;
    }

    let Some(doc) = app.open_docs.get_mut(tab_idx) else {
        return;
    };
    if began {
        doc.push_undo_snapshot(page);
    }
    if edit {
        doc.active_text_box_id = Some(id);
        doc.lasso = Default::default();
        return;
    }
    if let Some(g) = new_geo {
        if let Some(t) = doc.notebook.pages[page].text_boxes.iter_mut().find(|t| t.id == id) {
            t.rotation_deg = g.deg;
            store(t, &g);
            changed = true;
        }
        let (mn, mx) = g.aabb();
        doc.lasso.bounds = Some(crate::model::ink::Aabb { min_x: mn.0, min_y: mn.1, max_x: mx.0, max_y: mx.1 });
    }
    if changed {
        doc.invalidate_quadtree(page);
        doc.notebook.touch();
        doc.dirty = true;
        ctx.request_repaint();
    }
}

/// Interactive handles + body drag for a single selected `StickyNote`:
/// 8 resize handles (preserving `BoxHandle::ALL` semantics), move-by-body with alignment guides,
/// and double-click to open the inline note editor.
pub(super) fn show_sticky_handles(ctx: &egui::Context, app: &mut NoteSysApp, tab_idx: usize, page_rects: &[(usize, Rect)], ppm: f32) {
    let doc = &app.open_docs[tab_idx];
    let l = &doc.lasso;
    if l.sticky_ids.len() != 1 || !(l.stroke_ids.is_empty() && l.shape_ids.is_empty() && l.text_ids.is_empty() && l.image_ids.is_empty()) {
        return;
    }
    let (page, id) = (l.page_index, l.sticky_ids[0]);
    if doc.active_sticky_id == Some(id) {
        return;
    }
    let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == page).copied() else { return };
    let Some(pg) = doc.notebook.pages.get(page) else { return };
    let Some(sn) = pg.sticky_notes.iter().find(|s| s.id == id) else { return };
    let (page_w, page_h) = pg.effective_dimensions_mm();
    let geo = BoxGeo::from_xywh(sn.x, sn.y, sn.width.max(24.0), sn.height.max(20.0), 0.0);
    let others: Vec<_> = pg
        .sticky_notes
        .iter()
        .filter(|s| s.id != id)
        .map(|s| { let a = s.aabb(); ((a.min_x, a.min_y), (a.max_x, a.max_y)) })
        .chain(pg.text_boxes.iter().map(|t| geo_of(t).aabb()))
        .chain(pg.shapes.iter().map(|s| { let a = s.aabb(); ((a.min_x, a.min_y), (a.max_x, a.max_y)) }))
        .collect();

    let to_scr = |p: (f32, f32)| Pos2::new(page_rect.left() + p.0 * ppm, page_rect.top() + p.1 * ppm);
    let to_mm = |p: Pos2| ((p.x - page_rect.left()) / ppm, (p.y - page_rect.top()) / ppm);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("sn_handle_paint")));

    let corners = geo.corners().map(to_scr);
    let mut outline = corners.to_vec();
    outline.push(corners[0]);
    painter.add(EguiShape::line(outline, EguiStroke::new(1.5_f32, accent_color())));
    for h in BoxHandle::ALL {
        let c = to_scr(geo.handle_pos(h));
        painter.circle_filled(c, 5.5, Color32::WHITE);
        painter.circle_stroke(c, 5.5, EguiStroke::new(1.5_f32, accent_color()));
    }

    let shift = ctx.input(|i| i.modifiers.shift);
    let alt = ctx.input(|i| i.modifiers.alt);
    let mut changed = false;
    let mut began = false;
    let mut edit = false;
    let mut new_geo: Option<BoxGeo> = None;
    let mut guides: Vec<Guide> = Vec::new();

    let (min, max) = geo.aabb();
    let body = Rect::from_min_max(to_scr(min), to_scr(max));
    egui::Area::new(egui::Id::new(("sn_body", id))).fixed_pos(body.min).order(egui::Order::Foreground).show(ctx, |ui| {
        let (_, resp) = ui.allocate_exact_size(body.size(), Sense::click_and_drag());
        let inside = resp.interact_pointer_pos().or(resp.hover_pos()).is_some_and(|p| geo.contains(to_mm(p)));
        if inside {
            ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        if resp.double_clicked() && inside {
            edit = true;
        }
        if resp.drag_started() && inside {
            began = true;
        }
        if resp.dragged() && inside {
            let d = resp.drag_delta() / ppm;
            let mut g = geo;
            g.cx += d.x;
            g.cy += d.y;
            if !alt && app.tools.align_objects {
                let (mn, mx) = g.aabb();
                let (corr, gl) = align_guides((mn, mx), &others, (page_w, page_h), 10.0, SNAP_MM);
                g.cx += corr.0;
                g.cy += corr.1;
                guides = gl;
            }
            new_geo = Some(g);
        }
    });

    for h in BoxHandle::ALL {
        let c = to_scr(geo.handle_pos(h));
        egui::Area::new(egui::Id::new(("sn_handle", id, h as u8))).fixed_pos(c - Vec2::splat(11.0)).order(egui::Order::Foreground).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::drag());
            if resp.hovered() || resp.dragged() {
                let (sx, sy) = h.sign();
                let ang = sy.atan2(sx).to_degrees().rem_euclid(180.0);
                ctx.set_cursor_icon(match ((ang / 45.0).round() as i32) % 4 {
                    0 => egui::CursorIcon::ResizeHorizontal,
                    1 => egui::CursorIcon::ResizeNwSe,
                    2 => egui::CursorIcon::ResizeVertical,
                    _ => egui::CursorIcon::ResizeNeSw,
                });
            }
            if resp.drag_started() {
                began = true;
            }
            if resp.dragged()
                && let Some(p) = resp.interact_pointer_pos()
            {
                new_geo = Some(resize(&geo, h, to_mm(p), shift, (24.0, 20.0)));
            }
        });
    }

    for g in &guides {
        let (a, b) = if g.vertical { ((g.at, g.from), (g.at, g.to)) } else { ((g.from, g.at), (g.to, g.at)) };
        painter.line_segment([to_scr(a), to_scr(b)], EguiStroke::new(1.0_f32, ACCENT_DANGER.gamma_multiply(0.85)));
    }

    let doc = &mut app.open_docs[tab_idx];
    if began {
        doc.push_undo_snapshot(page);
    }
    if edit {
        doc.active_sticky_id = Some(id);
        return;
    }
    if let Some(g) = new_geo {
        if let Some(s) = doc.notebook.pages[page].sticky_notes.iter_mut().find(|s| s.id == id) {
            let (x, y, w, h) = g.xywh();
            s.x = x;
            s.y = y;
            s.width = w;
            s.height = h;
            changed = true;
        }
        let (mn, mx) = g.aabb();
        doc.lasso.bounds = Some(crate::model::ink::Aabb { min_x: mn.0, min_y: mn.1, max_x: mx.0, max_y: mx.1 });
    }
    if changed {
        doc.invalidate_quadtree(page);
        doc.notebook.touch();
        doc.dirty = true;
        ctx.request_repaint();
    }
}

/// Interactive handles + floating action pill for a single selected `PageImage`:
/// * 8 resize/scale handles (corner handles preserve aspect ratio by default; hold Shift for free stretch)
/// * Top rotation knob (drag freely; hold Shift to snap to 15° steps)
/// * Move-by-body with smart alignment guides
/// * Action pill: Rotate -90° / +90°, Scale Down (-20%), Scale Up (+20%), Maximize (fit page),
///   Minimize (compact thumbnail), Reset Rotation, Crop, and Delete
/// * Click anywhere outside to deselect cleanly.
pub(super) fn show_image_handles(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_rects: &[(usize, Rect)],
    ppm: f32,
) {
    let Some(doc) = app.open_docs.get(tab_idx) else { return };
    let l = &doc.lasso;
    if l.image_ids.len() != 1
        || !(l.stroke_ids.is_empty() && l.shape_ids.is_empty() && l.text_ids.is_empty() && l.sticky_ids.is_empty())
    {
        return;
    }
    let (page, id) = (l.page_index, l.image_ids[0]);
    let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == page).copied() else { return };
    let Some(pg) = doc.notebook.pages.get(page) else { return };
    let Some(img) = pg.images.iter().find(|im| im.id == id) else { return };
    let (page_w, page_h) = pg.effective_dimensions_mm();
    let img_latex = img.latex_source.clone();
    let img_crop_uv = img.crop_uv;

    const IMG_MIN_MM: f32 = 12.0;
    let geo = BoxGeo::from_xywh(img.x, img.y, img.width.max(IMG_MIN_MM), img.height.max(IMG_MIN_MM), img.rotation_deg);
    let others: Vec<_> = pg
        .images
        .iter()
        .filter(|im| im.id != id)
        .map(|im| BoxGeo::from_xywh(im.x, im.y, im.width, im.height, im.rotation_deg).aabb())
        .chain(pg.text_boxes.iter().map(|t| geo_of(t).aabb()))
        .chain(pg.shapes.iter().map(|s| {
            let a = s.aabb();
            ((a.min_x, a.min_y), (a.max_x, a.max_y))
        }))
        .collect();

    let to_scr = |p: (f32, f32)| Pos2::new(page_rect.left() + p.0 * ppm, page_rect.top() + p.1 * ppm);
    let to_mm = |p: Pos2| ((p.x - page_rect.left()) / ppm, (p.y - page_rect.top()) / ppm);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("img_handle_paint")));

    // ---- Rotated outline, 8 resize handles, and top rotation knob
    let corners = geo.corners().map(to_scr);
    let mut outline = corners.to_vec();
    outline.push(corners[0]);
    painter.add(EguiShape::line(outline, EguiStroke::new(1.8_f32, accent_color())));

    let knob = to_scr(geo.rotate_knob(KNOB_GAP_MM));
    painter.line_segment([to_scr(geo.handle_pos(BoxHandle::N)), knob], EguiStroke::new(1.2_f32, accent_color()));
    painter.circle_filled(knob, 9.5, Color32::WHITE);
    painter.circle_stroke(knob, 9.5, EguiStroke::new(1.6_f32, accent_color()));
    crate::ui::icons::paint_icon(
        &painter,
        Rect::from_center_size(knob, Vec2::splat(12.0)),
        crate::ui::icons::IconKind::Rotate,
        accent_color(),
    );

    for h in BoxHandle::ALL {
        let c = to_scr(geo.handle_pos(h));
        let r_px = if h.is_corner() { 6.0 } else { 5.0 };
        painter.circle_filled(c, r_px, Color32::WHITE);
        painter.circle_stroke(c, r_px, EguiStroke::new(1.6_f32, accent_color()));
    }

    let shift = ctx.input(|i| i.modifiers.shift);
    let alt = ctx.input(|i| i.modifiers.alt);
    let mut began = false;
    let mut rotating_now = false;
    let mut new_geo: Option<BoxGeo> = None;
    let mut guides: Vec<Guide> = Vec::new();
    let mut open_crop = false;
    let mut delete_img = false;

    let (min_mm, max_mm) = geo.aabb();
    let body = Rect::from_min_max(to_scr(min_mm), to_scr(max_mm));

    // ---- Body drag (move) + double-click to crop/edit
    egui::Area::new(egui::Id::new(("img_body", id)))
        .fixed_pos(body.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(body.size(), Sense::click_and_drag());
            let inside = resp.interact_pointer_pos().or(resp.hover_pos()).is_some_and(|p| geo.contains(to_mm(p)));
            if inside {
                ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            if resp.double_clicked() && inside {
                open_crop = true;
            }
            if resp.drag_started() && inside {
                began = true;
            }
            if resp.dragged() && inside {
                let d = resp.drag_delta() / ppm;
                let mut g = geo;
                g.cx += d.x;
                g.cy += d.y;
                if !alt && app.tools.align_objects {
                    let (mn, mx) = g.aabb();
                    let (corr, gl) = align_guides((mn, mx), &others, (page_w, page_h), 10.0, SNAP_MM);
                    g.cx += corr.0;
                    g.cy += corr.1;
                    guides = gl;
                }
                new_geo = Some(g);
            }
        });

    // ---- 8 scale/resize handles (corners lock aspect ratio by default so images stay crisp; hold Shift to free-resize)
    for h in BoxHandle::ALL {
        let c = to_scr(geo.handle_pos(h));
        egui::Area::new(egui::Id::new(("img_handle", id, h as u8)))
            .fixed_pos(c - Vec2::splat(12.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::drag());
                if resp.hovered() || resp.dragged() {
                    let (sx, sy) = h.sign();
                    let ang = (sy.atan2(sx).to_degrees() + geo.deg).rem_euclid(180.0);
                    ctx.set_cursor_icon(match ((ang / 45.0).round() as i32) % 4 {
                        0 => egui::CursorIcon::ResizeHorizontal,
                        1 => egui::CursorIcon::ResizeNwSe,
                        2 => egui::CursorIcon::ResizeVertical,
                        _ => egui::CursorIcon::ResizeNeSw,
                    });
                }
                if resp.drag_started() {
                    began = true;
                }
                if resp.dragged()
                    && let Some(p) = resp.interact_pointer_pos()
                {
                    let keep_aspect = h.is_corner() && !shift;
                    let mut g = resize(&geo, h, to_mm(p), keep_aspect, (IMG_MIN_MM, IMG_MIN_MM));
                    g.w = g.w.min(page_w * 2.0);
                    g.h = g.h.min(page_h * 2.0);
                    new_geo = Some(g);
                }
            });
    }

    // ---- Top rotation knob
    egui::Area::new(egui::Id::new(("img_rotate", id)))
        .fixed_pos(knob - Vec2::splat(13.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            if resp.drag_started() {
                began = true;
            }
            if resp.dragged()
                && let Some(p) = resp.interact_pointer_pos()
            {
                rotating_now = true;
                let mut g = geo;
                g.deg = rotation_to((geo.cx, geo.cy), to_mm(p), shift.then_some(15.0));
                new_geo = Some(g);
            }
        });

    if rotating_now && let Some(g) = new_geo {
        let badge_pos = knob + Vec2::new(26.0, -4.0);
        let badge_rect = Rect::from_center_size(badge_pos, Vec2::new(48.0, 20.0));
        painter.rect_filled(badge_rect, 10.0, Color32::from_black_alpha(210));
        painter.text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            format!("{:.0}°", g.deg.rem_euclid(360.0)),
            FontId::proportional(11.5),
            Color32::WHITE,
        );
    }

    // ---- Floating Image Action Pill (Rotate -90/+90, Scale -/+, Maximize, Minimize, Reset, Crop, Delete)
    let screen = ctx.screen_rect().shrink(8.0);
    let pill_y = (body.top().min(knob.y - 16.0) - 42.0).max(screen.top() + 4.0);
    let pill_x = body.center().x.clamp(screen.left() + 180.0, (screen.right() - 180.0).max(screen.left() + 180.0));
    let pill_resp = egui::Area::new(egui::Id::new(("img_action_pill", id)))
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(Pos2::new(pill_x, pill_y))
        .order(egui::Order::Tooltip)
        .show(ctx, |ui| {
            crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if ui.small_button("⟲ 90°").on_hover_text("Rotate 90° counter-clockwise").clicked() {
                        began = true;
                        let mut g = geo;
                        g.deg = (g.deg - 90.0).rem_euclid(360.0);
                        new_geo = Some(g);
                    }
                    if ui.small_button("⟳ 90°").on_hover_text("Rotate 90° clockwise").clicked() {
                        began = true;
                        let mut g = geo;
                        g.deg = (g.deg + 90.0).rem_euclid(360.0);
                        new_geo = Some(g);
                    }
                    ui.separator();
                    if ui.small_button("−").on_hover_text("Scale down (20%)").clicked() {
                        began = true;
                        let mut g = geo;
                        let aspect = g.h / g.w.max(1.0);
                        g.w = (g.w * 0.8).max(IMG_MIN_MM);
                        g.h = (g.w * aspect).max(IMG_MIN_MM);
                        new_geo = Some(g);
                    }
                    if ui.small_button("+").on_hover_text("Scale up (20%)").clicked() {
                        began = true;
                        let mut g = geo;
                        let aspect = g.h / g.w.max(1.0);
                        let nw = (g.w * 1.25).min(page_w * 1.6);
                        let nh = (nw * aspect).min(page_h * 1.6);
                        g.w = nh / aspect.max(0.05);
                        g.h = nh;
                        new_geo = Some(g);
                    }
                    if ui.small_button("Maximize").on_hover_text("Scale up to fit page").clicked() {
                        began = true;
                        let aspect = geo.h / geo.w.max(1.0);
                        let max_w = (page_w * 0.92).max(40.0);
                        let max_h = (page_h * 0.92).max(40.0);
                        let (mut w, mut h) = (max_w, max_w * aspect);
                        if h > max_h {
                            h = max_h;
                            w = h / aspect.max(0.05);
                        }
                        new_geo = Some(BoxGeo { cx: page_w * 0.5, cy: page_h * 0.5, w, h, deg: geo.deg });
                    }
                    if ui.small_button("Minimize").on_hover_text("Scale down to compact thumbnail").clicked() {
                        began = true;
                        let aspect = geo.h / geo.w.max(1.0);
                        let target_w = 42.0_f32.min(page_w * 0.35);
                        let mut w = target_w;
                        let mut h = w * aspect;
                        if h > 56.0 {
                            h = 56.0;
                            w = (h / aspect.max(0.05)).max(IMG_MIN_MM);
                        }
                        let mut g = geo;
                        g.w = w.max(IMG_MIN_MM);
                        g.h = h.max(IMG_MIN_MM);
                        new_geo = Some(g);
                    }
                    if geo.deg.abs() > 0.5 && ui.small_button("0°").on_hover_text("Reset rotation").clicked() {
                        began = true;
                        let mut g = geo;
                        g.deg = 0.0;
                        new_geo = Some(g);
                    }
                    ui.separator();
                    if ui.small_button("Crop").on_hover_text("Crop image").clicked() {
                        open_crop = true;
                    }
                    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Trash, false, "Delete image", 22.0).clicked() {
                        delete_img = true;
                    }
                });
            });
        });
    let pill_rect = pill_resp.response.rect;

    // Alignment guides while moving
    for g in &guides {
        let (a, b) = if g.vertical { ((g.at, g.from), (g.at, g.to)) } else { ((g.from, g.at), (g.to, g.at)) };
        painter.line_segment([to_scr(a), to_scr(b)], EguiStroke::new(1.0_f32, ACCENT_DANGER.gamma_multiply(0.85)));
    }

    // Clicking anywhere outside the image, handles, rotation knob, and action pill deselects cleanly
    let knob_rect = Rect::from_center_size(knob, Vec2::splat(30.0));
    let pressed_outside = !began
        && new_geo.is_none()
        && !open_crop
        && !delete_img
        && ctx.input(|i| i.pointer.primary_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
            !body.expand(16.0).contains(p) && !knob_rect.contains(p) && !pill_rect.expand(6.0).contains(p)
        });
    if pressed_outside {
        if let Some(doc) = app.open_docs.get_mut(tab_idx) {
            doc.lasso = Default::default();
        }
        textbox::mark_tb_dismissed(ctx);
        ctx.request_repaint();
        return;
    }

    // Apply edits
    if open_crop {
        if let Some(src) = img_latex {
            app.latex_input = src;
            app.latex_error = None;
            app.editing_latex_image = Some((page, id));
            app.show_latex_modal = true;
        } else {
            app.crop_image_target = Some((page, id, img_crop_uv.unwrap_or([0.0, 0.0, 1.0, 1.0])));
        }
        return;
    }

    let Some(doc) = app.open_docs.get_mut(tab_idx) else { return };
    if delete_img {
        doc.push_undo_snapshot(page);
        if let Some(pg) = doc.notebook.pages.get_mut(page) {
            pg.images.retain(|im| im.id != id);
        }
        doc.lasso = Default::default();
        doc.notebook.touch();
        doc.dirty = true;
        ctx.request_repaint();
        return;
    }
    if began {
        doc.push_undo_snapshot(page);
    }
    if let Some(g) = new_geo {
        if let Some(im) = doc.notebook.pages.get_mut(page).and_then(|pg| pg.images.iter_mut().find(|im| im.id == id)) {
            let (x, y, w, h) = g.xywh();
            im.x = x;
            im.y = y;
            im.width = w;
            im.height = h;
            im.rotation_deg = g.deg;
        }
        let (mn, mx) = g.aabb();
        doc.lasso.bounds = Some(crate::model::ink::Aabb { min_x: mn.0, min_y: mn.1, max_x: mx.0, max_y: mx.1 });
        doc.invalidate_quadtree(page);
        doc.notebook.touch();
        doc.dirty = true;
        ctx.request_repaint();
    }
}
