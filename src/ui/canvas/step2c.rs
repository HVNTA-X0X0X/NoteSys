//! Step 2C Canvas UI & rendering: Measurements, Grid/Content/Annotation Snapping,
//! Circular 360-deg Protractor, Scale Calibration & Multi-Viewport modal.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Vec2};
use uuid::Uuid;

use crate::engine::measure::{evaluate_measurement, measurement_anchor_mm};
use crate::engine::snap::{SnapConfig, SnapKind, SnapResult, snap_point};
use crate::model::document::{Notebook, Page};
use crate::model::layers::is_layer_visible;
use crate::model::measurements::{LengthUnit, Measurement, MeasurementKind, PageScale, ScaleViewport};

use super::super::icons::IconKind;
use super::super::state::{ActiveTool, NoteSysApp, ProtractorState};

/// Paint grid lines and localized detail scale viewports under page annotations.
pub(super) fn paint_grid_overlay(
    painter: &egui::Painter,
    page: &Page,
    page_rect: Rect,
    px_per_mm: f32,
    snap: &SnapConfig,
) {
    if snap.show_grid {
        let step_mm = snap.grid_spacing_mm.max(1.0);
        let step_px = step_mm * px_per_mm;
        if step_px >= 4.0 {
            let minor = Color32::from_rgba_unmultiplied(80, 128, 195, 42);
            let major = Color32::from_rgba_unmultiplied(64, 110, 175, 82);
            let mut ix = 1usize;
            let mut x = page_rect.left() + step_px;
            while x < page_rect.right() - 0.5 {
                let col = if ix.is_multiple_of(5) { major } else { minor };
                painter.line_segment(
                    [Pos2::new(x, page_rect.top()), Pos2::new(x, page_rect.bottom())],
                    Stroke::new(if ix.is_multiple_of(5) { 1.0_f32 } else { 0.6_f32 }, col),
                );
                ix += 1;
                x = page_rect.left() + ix as f32 * step_px;
            }
            let mut iy = 1usize;
            let mut y = page_rect.top() + step_px;
            while y < page_rect.bottom() - 0.5 {
                let col = if iy.is_multiple_of(5) { major } else { minor };
                painter.line_segment(
                    [Pos2::new(page_rect.left(), y), Pos2::new(page_rect.right(), y)],
                    Stroke::new(if iy.is_multiple_of(5) { 1.0_f32 } else { 0.6_f32 }, col),
                );
                iy += 1;
                y = page_rect.top() + iy as f32 * step_px;
            }
        }
    }

    for vp in &page.scale_viewports {
        let [x0, y0, x1, y1] = vp.rect_mm;
        let r = Rect::from_two_pos(
            Pos2::new(page_rect.left() + x0 * px_per_mm, page_rect.top() + y0 * px_per_mm),
            Pos2::new(page_rect.left() + x1 * px_per_mm, page_rect.top() + y1 * px_per_mm),
        );
        let c = Color32::from_rgba_unmultiplied(32, 130, 210, 140);
        let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        for w in pts.windows(2) {
            painter.extend(egui::Shape::dashed_line(&[w[0], w[1]], Stroke::new(1.2_f32, c), 5.0, 4.0));
        }
        painter.text(
            r.left_top() + Vec2::new(4.0, 3.0),
            Align2::LEFT_TOP,
            format!("{} ({})", vp.name, vp.scale.name),
            FontId::proportional(10.0),
            c,
        );
    }
}

/// Paint saved measurements (respecting layer visibility & focus mode) + live draft measurement.
pub(super) fn paint_measurements(
    painter: &egui::Painter,
    notebook: &Notebook,
    page: &Page,
    page_idx: usize,
    page_rect: Rect,
    px_per_mm: f32,
    app: &NoteSysApp,
) {
    let to_px = |x_mm: f32, y_mm: f32| -> Pos2 {
        Pos2::new(page_rect.left() + x_mm * px_per_mm, page_rect.top() + y_mm * px_per_mm)
    };

    for m in &page.measurements {
        if !is_layer_visible(&notebook.layers, notebook.focus_layer_id, m.layer_id) {
            continue;
        }
        paint_single_measurement(painter, page, m, to_px, px_per_mm);
    }

    if app.tools.active_tool == ActiveTool::Measure
        && app.measure_draft_page == Some(page_idx)
        && !app.measure_draft_points.is_empty()
    {
        let mut preview = Measurement::new(
            app.active_measure_kind,
            app.measure_draft_points.clone(),
            app.tools.active_pen_color(),
        );
        preview.depth_real = app.measure_depth_real;
        paint_single_measurement(painter, page, &preview, to_px, px_per_mm);
    }
}

fn paint_single_measurement<F: Fn(f32, f32) -> Pos2>(
    painter: &egui::Painter,
    page: &Page,
    m: &Measurement,
    to_px: F,
    px_per_mm: f32,
) {
    if m.points.is_empty() {
        return;
    }
    let c = Color32::from_rgba_unmultiplied(
        m.color.r,
        m.color.g,
        m.color.b,
        (m.color.a as f32 * m.opacity.clamp(0.1, 1.0)).round() as u8,
    );
    let fill = Color32::from_rgba_unmultiplied(
        m.color.r,
        m.color.g,
        m.color.b,
        (48.0 * m.opacity.clamp(0.1, 1.0)).round() as u8,
    );
    let sw = (m.stroke_width_mm * px_per_mm).max(1.5);
    let stroke = Stroke::new(sw, c);

    match m.kind {
        MeasurementKind::Count => {
            for (i, &(px, py)) in m.points.iter().enumerate() {
                let pt = to_px(px, py);
                let rad = (3.4 * px_per_mm).clamp(2.5, 14.0);
                painter.circle_filled(pt, rad, c);
                painter.circle_stroke(pt, rad, Stroke::new((0.4 * px_per_mm).clamp(0.8, 1.8), Color32::WHITE));
                painter.text(
                    pt,
                    Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    FontId::proportional((rad * 1.05).clamp(3.0, 16.0)),
                    Color32::WHITE,
                );
            }
        }
        MeasurementKind::RectangleArea => {
            if m.points.len() >= 2 {
                let r = Rect::from_two_pos(to_px(m.points[0].0, m.points[0].1), to_px(m.points[1].0, m.points[1].1));
                painter.rect_filled(r, 0.0, fill);
                painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
            }
        }
        MeasurementKind::LinearLength
        | MeasurementKind::PolylineLength
        | MeasurementKind::Perimeter
        | MeasurementKind::PolygonArea
        | MeasurementKind::Volume => {
            let pts_px: Vec<Pos2> = m.points.iter().map(|&(x, y)| to_px(x, y)).collect();
            if pts_px.len() == 2 && matches!(m.kind, MeasurementKind::Volume) {
                let r = Rect::from_two_pos(pts_px[0], pts_px[1]);
                painter.rect_filled(r, 0.0, fill);
                painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
            } else if pts_px.len() >= 3 && matches!(m.kind, MeasurementKind::PolygonArea | MeasurementKind::Volume) {
                let n = pts_px.len() as f32;
                let center = Pos2::new(
                    pts_px.iter().map(|p| p.x).sum::<f32>() / n,
                    pts_px.iter().map(|p| p.y).sum::<f32>() / n,
                );
                for i in 0..pts_px.len() {
                    let j = (i + 1) % pts_px.len();
                    painter.add(egui::Shape::convex_polygon(
                        vec![center, pts_px[i], pts_px[j]],
                        fill,
                        Stroke::NONE,
                    ));
                }
                for i in 0..pts_px.len() {
                    painter.line_segment([pts_px[i], pts_px[(i + 1) % pts_px.len()]], stroke);
                }
            } else if pts_px.len() >= 2 {
                for w in pts_px.windows(2) {
                    painter.line_segment([w[0], w[1]], stroke);
                }
                if m.kind == MeasurementKind::Perimeter && pts_px.len() >= 3 {
                    painter.line_segment([pts_px[pts_px.len() - 1], pts_px[0]], stroke);
                }
                if m.kind == MeasurementKind::LinearLength {
                    // End dimension ticks
                    let (a, b) = (pts_px[0], pts_px[1]);
                    let d = b - a;
                    let len = d.length().max(1.0);
                    let n = Vec2::new(-d.y / len, d.x / len) * 6.0;
                    painter.line_segment([a - n, a + n], stroke);
                    painter.line_segment([b - n, b + n], stroke);
                }
            }
            for &p in &pts_px {
                painter.circle_filled(p, 3.0, c);
            }
        }
    }

    if m.show_caption && (m.kind == MeasurementKind::Count || m.points.len() >= 2) {
        let (_, caption) = evaluate_measurement(page, m);
        let anchor_mm = measurement_anchor_mm(m);
        let anchor_px = to_px(anchor_mm.0, anchor_mm.1);
        let label_mm = m
            .leader_anchor_mm
            .unwrap_or((anchor_mm.0 + 4.0, anchor_mm.1 - 6.0));
        let label_px = to_px(label_mm.0, label_mm.1);
        if m.leader_anchor_mm.is_some() || m.kind != MeasurementKind::LinearLength {
            painter.line_segment([anchor_px, label_px], Stroke::new(1.0_f32, c));
            painter.circle_filled(anchor_px, 2.2, c);
        }
        let galley = painter.layout_no_wrap(caption, FontId::proportional(11.5), Color32::WHITE);
        let pad = Vec2::new(6.0, 3.0);
        let box_rect = Rect::from_center_size(label_px, galley.size() + pad * 2.0);
        painter.rect_filled(box_rect, CornerRadius::same(4), c);
        painter.galley(box_rect.left_top() + pad, galley, Color32::WHITE);
    }
}

pub(super) fn paint_snap_reticle(
    painter: &egui::Painter,
    snap: Option<SnapResult>,
    page_origin: Pos2,
    px_per_mm: f32,
) {
    let Some(s) = snap else {
        return;
    };
    if s.kind == SnapKind::None {
        return;
    }
    let p = Pos2::new(page_origin.x + s.x * px_per_mm, page_origin.y + s.y * px_per_mm);
    let col = match s.kind {
        SnapKind::Grid => Color32::from_rgb(0, 150, 235),
        SnapKind::Endpoint | SnapKind::Corner => Color32::from_rgb(240, 95, 20),
        SnapKind::Midpoint => Color32::from_rgb(30, 180, 90),
        SnapKind::Content => Color32::from_rgb(165, 65, 220),
        SnapKind::None => return,
    };
    let r = 5.5;
    let pts = [
        Pos2::new(p.x, p.y - r),
        Pos2::new(p.x + r, p.y),
        Pos2::new(p.x, p.y + r),
        Pos2::new(p.x - r, p.y),
        Pos2::new(p.x, p.y - r),
    ];
    for w in pts.windows(2) {
        painter.line_segment([w[0], w[1]], Stroke::new(1.6_f32, col));
    }
    painter.text(
        p + Vec2::new(8.0, -8.0),
        Align2::LEFT_BOTTOM,
        s.kind.label(),
        FontId::proportional(10.0),
        col,
    );
}

/// Interactive circular 360-degree drafting protractor overlay.
pub(super) fn paint_protractor(
    painter: &egui::Painter,
    p: &ProtractorState,
    page_origin: Pos2,
    px_per_mm: f32,
) {
    let center = Pos2::new(
        page_origin.x + p.center_mm.0 * px_per_mm,
        page_origin.y + p.center_mm.1 * px_per_mm,
    );
    let rad = (p.radius_mm * px_per_mm).clamp(48.0, 260.0);
    let bg = Color32::from_rgba_unmultiplied(245, 248, 255, 165);
    let rim = Color32::from_rgba_unmultiplied(40, 100, 195, 210);
    let tick_col = Color32::from_rgba_unmultiplied(45, 65, 105, 180);

    painter.circle_filled(center, rad, bg);
    painter.circle_stroke(center, rad, Stroke::new(1.8_f32, rim));
    painter.circle_stroke(center, rad * 0.14, Stroke::new(1.2_f32, rim));
    painter.line_segment([center - Vec2::new(7.0, 0.0), center + Vec2::new(7.0, 0.0)], Stroke::new(1.4_f32, rim));
    painter.line_segment([center - Vec2::new(0.0, 7.0), center + Vec2::new(0.0, 7.0)], Stroke::new(1.4_f32, rim));

    for deg in (0..360).step_by(5) {
        let a = (deg as f32 + p.zero_angle_deg).to_radians();
        let (sin_a, cos_a) = a.sin_cos();
        let len = if deg % 45 == 0 {
            13.0
        } else if deg % 15 == 0 {
            9.0
        } else {
            5.0
        };
        let p_out = Pos2::new(center.x + cos_a * rad, center.y + sin_a * rad);
        let p_in = Pos2::new(center.x + cos_a * (rad - len), center.y + sin_a * (rad - len));
        painter.line_segment([p_in, p_out], Stroke::new(if deg % 45 == 0 { 1.4_f32 } else { 0.9_f32 }, tick_col));

        if deg % 45 == 0 {
            let lbl_pos = Pos2::new(center.x + cos_a * (rad - 23.0), center.y + sin_a * (rad - 23.0));
            painter.text(
                lbl_pos,
                Align2::CENTER_CENTER,
                format!("{deg}\u{00b0}"),
                FontId::proportional(10.0),
                tick_col,
            );
        }
    }

    let z_rad = p.zero_angle_deg.to_radians();
    painter.line_segment(
        [center, Pos2::new(center.x + z_rad.cos() * rad, center.y + z_rad.sin() * rad)],
        Stroke::new(1.2_f32, Color32::from_rgba_unmultiplied(120, 140, 175, 160)),
    );

    if let Some(m_deg) = p.measure_angle_deg {
        let abs_rad = (m_deg + p.zero_angle_deg).to_radians();
        let tip = Pos2::new(center.x + abs_rad.cos() * rad, center.y + abs_rad.sin() * rad);
        painter.line_segment([center, tip], Stroke::new(2.0_f32, Color32::from_rgb(220, 65, 35)));
        painter.circle_filled(tip, 5.0, Color32::from_rgb(220, 65, 35));
        painter.text(
            center + Vec2::new(0.0, rad + 12.0),
            Align2::CENTER_TOP,
            format!("Angle: {:.1}\u{00b0} (Drag center/rim)", m_deg.rem_euclid(360.0)),
            FontId::proportional(11.0),
            rim,
        );
    }
}

/// Interactive protractor dragging + ruler angle shortcut; returns true if pointer consumed.
pub(super) fn handle_protractor_drag(
    app: &mut NoteSysApp,
    page_rects: &[(usize, Rect)],
    px_per_mm: f32,
    response: &egui::Response,
) -> bool {
    if !app.protractor.visible {
        return false;
    }
    let active_p = app.open_docs.get(app.active_tab).map(|d| d.active_page);
    let Some((_, rect)) = active_p
        .and_then(|ap| page_rects.iter().find(|(pi, _)| *pi == ap).copied())
        .or_else(|| page_rects.first().copied())
    else {
        return false;
    };
    let origin = rect.left_top();
    let c = Pos2::new(
        origin.x + app.protractor.center_mm.0 * px_per_mm,
        origin.y + app.protractor.center_mm.1 * px_per_mm,
    );
    let rad = (app.protractor.radius_mm * px_per_mm).clamp(48.0, 260.0);

    if let Some(pos) = response.interact_pointer_pos() {
        let d = pos.distance(c);
        if response.drag_started() {
            if d <= 20.0 {
                app.protractor_drag_mode = 1; // move center
                return true;
            } else if (d - rad).abs() <= 16.0 {
                app.protractor_drag_mode = 2; // rotate reading arm
                let ang = (pos.y - c.y).atan2(pos.x - c.x).to_degrees() - app.protractor.zero_angle_deg;
                app.protractor.measure_angle_deg = Some(ang.rem_euclid(360.0));
                return true;
            }
        }
        if response.dragged() && app.protractor_drag_mode > 0 {
            if app.protractor_drag_mode == 1 {
                app.protractor.center_mm = ((pos.x - origin.x) / px_per_mm, (pos.y - origin.y) / px_per_mm);
            } else if app.protractor_drag_mode == 2 {
                let ang = (pos.y - c.y).atan2(pos.x - c.x).to_degrees() - app.protractor.zero_angle_deg;
                app.protractor.measure_angle_deg = Some(ang.rem_euclid(360.0));
            }
            return true;
        }
    }
    if response.drag_stopped() && app.protractor_drag_mode > 0 {
        app.protractor_drag_mode = 0;
        return true;
    }
    false
}

/// Handle `ActiveTool::Measure` and 2-point scale calibration clicks on the canvas.
pub(super) fn handle_measure_tool_input(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_rects: &[(usize, Rect)],
    px_per_mm: f32,
    response: &egui::Response,
) {
    let hit = |pos: Pos2| -> Option<(usize, f32, f32)> {
        page_rects.iter().find(|(_, r)| r.contains(pos)).map(|(idx, r)| {
            (*idx, (pos.x - r.left()) / px_per_mm, (pos.y - r.top()) / px_per_mm)
        })
    };

    // Update hover snap indicator
    if let Some(pos) = response.hover_pos().or_else(|| ctx.pointer_latest_pos())
        && let Some((p_idx, raw_x, raw_y)) = hit(pos)
    {
        let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
        let snapped = snap_point(page, raw_x, raw_y, &app.snap);
        app.last_snap = Some(snapped);
    } else {
        app.last_snap = None;
    }

    // Two-point scale calibration capture mode
    if app.calibration_pick_mode && response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
        && let Some((p_idx, rx, ry)) = hit(pos)
    {
        let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
        let s = snap_point(page, rx, ry, &app.snap);
        app.calibration_points.push((s.x, s.y));
        if app.calibration_points.len() >= 2 {
            app.calibration_pick_mode = false;
            app.calibration_modal_open = true;
            app.notify("Picked 2 calibration points — enter known distance");
        } else {
            app.notify("Click the second calibration point");
        }
        return;
    }

    if response.secondary_clicked() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        if app.active_measure_kind == MeasurementKind::Count {
            app.active_count_measurement_id = None;
            app.notify("Started new count group");
        } else if !app.measure_draft_points.is_empty() {
            commit_draft_measurement(app, tab_idx);
        }
        return;
    }

    if response.double_clicked() || ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        if !app.measure_draft_points.is_empty() {
            commit_draft_measurement(app, tab_idx);
        }
        return;
    }

    if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
        && let Some((p_idx, rx, ry)) = hit(pos)
    {
        let (x, y, active_layer) = {
            let doc = &app.open_docs[tab_idx];
            let s = snap_point(&doc.notebook.pages[p_idx], rx, ry, &app.snap);
            (s.x, s.y, doc.notebook.active_layer_id)
        };
        if app.active_measure_kind == MeasurementKind::Count {
            let doc = &mut app.open_docs[tab_idx];
            doc.push_undo_snapshot(p_idx);
            if let Some(cid) = app.active_count_measurement_id
                && let Some(m) = doc.notebook.pages[p_idx].measurements.iter_mut().find(|m| m.id == cid)
            {
                m.points.push((x, y));
            } else {
                let mut m = Measurement::new(MeasurementKind::Count, vec![(x, y)], app.tools.active_pen_color());
                m.layer_id = active_layer;
                let id = m.id;
                doc.notebook.pages[p_idx].measurements.push(m);
                app.active_count_measurement_id = Some(id);
            }
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
            return;
        }

        if app.measure_draft_page != Some(p_idx) {
            app.measure_draft_points.clear();
            app.measure_draft_page = Some(p_idx);
        }
        app.measure_draft_points.push((x, y));
        let auto_commit = matches!(
            app.active_measure_kind,
            MeasurementKind::LinearLength | MeasurementKind::RectangleArea
        ) && app.measure_draft_points.len() >= 2;
        if auto_commit {
            commit_draft_measurement(app, tab_idx);
        }
        return;
    }

    // Drag gesture support for LinearLength & RectangleArea
    if matches!(app.active_measure_kind, MeasurementKind::LinearLength | MeasurementKind::RectangleArea) {
        if response.drag_started()
            && let Some(pos) = response.interact_pointer_pos()
            && let Some((p_idx, rx, ry)) = hit(pos)
        {
            let s = snap_point(&app.open_docs[tab_idx].notebook.pages[p_idx], rx, ry, &app.snap);
            app.measure_draft_page = Some(p_idx);
            app.measure_draft_points = vec![(s.x, s.y), (s.x, s.y)];
        } else if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
            && let Some((p_idx, rx, ry)) = hit(pos)
            && app.measure_draft_page == Some(p_idx)
            && app.measure_draft_points.len() >= 2
        {
            let s = snap_point(&app.open_docs[tab_idx].notebook.pages[p_idx], rx, ry, &app.snap);
            app.measure_draft_points[1] = (s.x, s.y);
        } else if response.drag_stopped() && app.measure_draft_points.len() >= 2 {
            let (a, b) = (app.measure_draft_points[0], app.measure_draft_points[1]);
            let (mdx, mdy) = (b.0 - a.0, b.1 - a.1);
            if mdx * mdx + mdy * mdy > 2.25 {
                commit_draft_measurement(app, tab_idx);
            } else {
                app.measure_draft_points.clear();
            }
        }
    }
}

pub(super) fn commit_draft_measurement(app: &mut NoteSysApp, tab_idx: usize) {
    let Some(p_idx) = app.measure_draft_page else {
        app.measure_draft_points.clear();
        return;
    };
    let min_pts = match app.active_measure_kind {
        MeasurementKind::Perimeter | MeasurementKind::PolygonArea => 3,
        MeasurementKind::Count => 1,
        _ => 2,
    };
    if app.measure_draft_points.len() < min_pts {
        app.measure_draft_points.clear();
        app.measure_draft_page = None;
        return;
    }
    let pts = std::mem::take(&mut app.measure_draft_points);
    app.measure_draft_page = None;
    let doc = &mut app.open_docs[tab_idx];
    if p_idx >= doc.notebook.pages.len() {
        return;
    }
    doc.push_undo_snapshot(p_idx);
    let mut m = Measurement::new(app.active_measure_kind, pts, app.tools.active_pen_color());
    m.depth_real = app.measure_depth_real;
    m.layer_id = doc.notebook.active_layer_id;
    let (_, cap) = evaluate_measurement(&doc.notebook.pages[p_idx], &m);
    doc.notebook.pages[p_idx].measurements.push(m);
    doc.notebook.pages[p_idx].bump_dirty();
    doc.notebook.touch();
    doc.dirty = true;
    app.notify(format!("Measured {cap}"));
}

/// Modal dialog for Page Scale calibration, presets, 2-point calibration & Detail Viewports.
pub(super) fn show_scale_calibration_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.calibration_modal_open {
        return;
    }
    let tab_idx = app.active_tab;
    let Some(doc) = app.open_docs.get(tab_idx) else {
        app.calibration_modal_open = false;
        return;
    };
    let p_idx = doc.active_page;
    let cur_scale = doc.notebook.pages[p_idx].scale.clone();
    let cur_vps = doc.notebook.pages[p_idx].scale_viewports.clone();

    let mut close = false;
    let mut apply_scale: Option<PageScale> = None;
    let mut add_vp: Option<ScaleViewport> = None;
    let mut del_vp: Option<Uuid> = None;

    let sheet_out = crate::ui::widgets::settings_sheet(
        ctx,
        "step2c_scale_calibration",
        "Page Scale Calibration & Viewports",
        "Done",
        520.0,
        620.0,
        |ui| {
            crate::ui::widgets::section_label(ui, "Scale Presets");
            crate::ui::widgets::group(ui, "", &format!("Current: {} ({})", cur_scale.name, cur_scale.unit.suffix()), |ui| {
                crate::ui::widgets::row_icon(ui, true, Some(IconKind::Ruler), "Preset", |ui| {
                    let presets = PageScale::presets();
                    let items: Vec<(usize, &str)> = presets.iter().enumerate().map(|(i, p)| (i, p.name.as_str())).collect();
                    let mut chosen = presets.iter().position(|p| p.name == cur_scale.name).unwrap_or(0);
                    if crate::ui::widgets::dropdown(ui, "cal_preset_dd", &cur_scale.name, &mut chosen, &items) {
                        apply_scale = Some(presets[chosen].clone());
                    }
                });
            });

            crate::ui::widgets::section_label(ui, "Two-Point Calibration");
            crate::ui::widgets::group(ui, "", "", |ui| {
                crate::ui::widgets::row_icon(ui, true, Some(IconKind::ScaleUp), "Known real length", |ui| {
                    let units: Vec<(LengthUnit, &'static str)> = LengthUnit::ALL.iter().map(|&u| (u, u.label())).collect();
                    crate::ui::widgets::dropdown(ui, "cal_unit_combo", app.calibration_unit.suffix(), &mut app.calibration_unit, &units);
                    ui.add_space(6.0);
                    ui.add(egui::DragValue::new(&mut app.calibration_known_len).range(0.001..=1_000_000.0).speed(0.5));
                });
                crate::ui::widgets::row_icon(ui, false, Some(IconKind::Plus), "Calibrate on page", |ui| {
                    if crate::ui::widgets::action_button(ui, Some(IconKind::Ruler), "Pick 2 Points", false).clicked() {
                        app.calibration_points.clear();
                        app.calibration_pick_mode = true;
                        app.tools.active_tool = ActiveTool::Measure;
                        close = true;
                        app.notify("Click 2 reference points on the page");
                    }
                    if app.calibration_points.len() >= 2 {
                        let (a, b) = (app.calibration_points[0], app.calibration_points[1]);
                        let (cdx, cdy) = (b.0 - a.0, b.1 - a.1);
                        let d = (cdx * cdx + cdy * cdy).sqrt();
                        ui.add_space(6.0);
                        if crate::ui::widgets::action_button(ui, Some(IconKind::Check), &format!("Apply ({d:.1} mm)"), true).clicked()
                            && let Some(sc) = PageScale::from_two_points(a, b, app.calibration_known_len, app.calibration_unit, None)
                        {
                            apply_scale = Some(sc);
                            app.calibration_points.clear();
                        }
                    }
                });
            });

            crate::ui::widgets::section_label(ui, "Detail Scale Viewports");
            crate::ui::widgets::group(ui, "", "", |ui| {
                let mut first = true;
                for vp in &cur_vps {
                    crate::ui::widgets::row_icon(ui, first, Some(IconKind::ZoomBox), &format!("{} [{}]", vp.name, vp.scale.name), |ui| {
                        if crate::ui::icons::icon_button_tinted(ui, IconKind::Trash, "Remove", 28.0, crate::ui::theme::ACCENT_DANGER).clicked() {
                            del_vp = Some(vp.id);
                        }
                    });
                    first = false;
                }
                crate::ui::widgets::row_icon(ui, first, Some(IconKind::Plus), "New Viewport", |ui| {
                    if crate::ui::widgets::action_button(ui, Some(IconKind::Plus), "Add", true).clicked() {
                        let name = if app.new_viewport_name.trim().is_empty() {
                            format!("Viewport {}", cur_vps.len() + 1)
                        } else {
                            app.new_viewport_name.trim().to_string()
                        };
                        let mut scale = cur_scale.clone();
                        scale.name = format!("{name} ({})", app.calibration_unit.suffix());
                        scale.unit = app.calibration_unit;
                        scale.real_units_per_mm = (app.calibration_known_len / 50.0).max(1e-5);
                        add_vp = Some(ScaleViewport {
                            id: Uuid::new_v4(),
                            name,
                            rect_mm: [20.0, 20.0, 120.0, 120.0],
                            scale,
                        });
                    }
                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::singleline(&mut app.new_viewport_name).hint_text("Name\u{2026}").desired_width(140.0));
                });
            });
        },
    );
    if sheet_out.done || sheet_out.cancel {
        close = true;
    }

    if let Some(doc) = app.open_docs.get_mut(tab_idx) {
        if let Some(sc) = apply_scale {
            doc.push_undo_snapshot(p_idx);
            doc.notebook.pages[p_idx].scale = sc;
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
        }
        if let Some(vp) = add_vp {
            doc.push_undo_snapshot(p_idx);
            doc.notebook.pages[p_idx].scale_viewports.push(vp);
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
        }
        if let Some(id) = del_vp {
            doc.push_undo_snapshot(p_idx);
            doc.notebook.pages[p_idx].scale_viewports.retain(|v| v.id != id);
            doc.notebook.pages[p_idx].bump_dirty();
            doc.notebook.touch();
            doc.dirty = true;
        }
    }
    if close {
        app.calibration_modal_open = false;
    }
}
