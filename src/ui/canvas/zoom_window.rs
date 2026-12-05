//! Canvas submodule (split from the former canvas_view.rs).

use super::*;

/// Docked Zoom Window (Precision Writing Box) with 2.5x–4x magnification & Auto-Advance Zone!
pub(super) fn show_zoom_window_panel(ctx: &egui::Context, app: &mut NoteSysApp) {
    let tab_idx = app.active_tab;
    if tab_idx >= app.open_docs.len() {
        return;
    }

    egui::TopBottomPanel::bottom("precision_zoom_window")
        .exact_height(215.0)
        .frame(
            Frame::new()
                .fill(card_fill())
                .stroke(EguiStroke::new(1.5_f32, accent_color()))
                .inner_margin(Margin::symmetric(12, 8)),
        )
        .show(ctx, |ui| {
            let p_idx = app
                .zoom_window
                .page_index
                .min(app.open_docs[tab_idx].notebook.pages.len().saturating_sub(1));
            app.zoom_window.page_index = p_idx;

            let (page_w, page_h, line_step) = {
                let p = &app.open_docs[tab_idx].notebook.pages[p_idx];
                let (w, h) = p.effective_dimensions_mm();
                (w, h, p.template.line_spacing_mm())
            };

            // Top control bar for Zoom Window
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Zoom Window (Precision Writing Box)")
                        .size(12.5)
                        .strong()
                        .color(text_primary()),
                );
                ui.separator();
                ui.label(RichText::new("Zoom:").size(11.5).color(text_secondary()));
                ui.add(
                    crate::ui::widgets::LiquidSlider::new(&mut app.zoom_window.magnification, 2.5..=4.0)
                        .suffix("x")
                        .fixed_decimals(1),
                );
                if ui.small_button("<- Left").clicked() {
                    app.zoom_window.box_x_mm = (app.zoom_window.box_x_mm - 20.0).max(4.0);
                }
                if ui.small_button("Advance ->").clicked() {
                    advance_zoom_window(&mut app.zoom_window, page_w, page_h, line_step);
                }
                if ui.small_button("Next Line v").clicked() {
                    app.zoom_window.box_x_mm = 16.0;
                    app.zoom_window.box_y_mm =
                        (app.zoom_window.box_y_mm + line_step).min((page_h - 32.0).max(8.0));
                    app.zoom_window.show_auto_advance_zone = false;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        app.zoom_window.open = false;
                    }
                });
            });

            ui.add_space(4.0);

            // Magnified writing strip canvas
            let strip_rect = ui.available_rect_before_wrap();
            let resp = ui.allocate_rect(strip_rect, Sense::click_and_drag());
            let painter = ui.painter_at(strip_rect);

            let z_px_per_mm = BASE_PX_PER_MM * app.zoom_window.magnification;
            app.zoom_window.box_w_mm = (strip_rect.width() / z_px_per_mm).clamp(35.0f32.min(page_w.max(1.0)), page_w.max(1.0));
            app.zoom_window.box_h_mm = (strip_rect.height() / z_px_per_mm).clamp(18.0f32.min(page_h.max(1.0)), page_h.max(1.0));

            let virtual_origin = Pos2::new(
                strip_rect.left() - app.zoom_window.box_x_mm * z_px_per_mm,
                strip_rect.top() - app.zoom_window.box_y_mm * z_px_per_mm,
            );
            let virtual_page_rect = Rect::from_min_size(
                virtual_origin,
                Vec2::new(page_w * z_px_per_mm, page_h * z_px_per_mm),
            );

            let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
            crate::engine::smoothing::set_dark_ink(page.theme == crate::model::document::PaperTheme::Dark);
            painter.rect_filled(strip_rect, CornerRadius::same(8), page.theme.bg_color().to_egui());
            paint_page_template(&painter, page, virtual_page_rect, z_px_per_mm);

            // Single-pass visible stroke partition inside zoom strip (underlay highlighters first, then opaque ink)
            let z_aabb = Aabb::from_rect(
                app.zoom_window.box_x_mm - 5.0,
                app.zoom_window.box_y_mm - 5.0,
                app.zoom_window.box_w_mm + 10.0,
                app.zoom_window.box_h_mm + 10.0,
            );
            let mut z_opaques: Vec<&Stroke> = Vec::with_capacity(64);
            for s in &page.strokes {
                if !s.aabb.intersects(&z_aabb) {
                    continue;
                }
                if s.tool == PenTool::Highlighter {
                    paint_stroke(&painter, s, virtual_origin, z_px_per_mm, false);
                } else {
                    z_opaques.push(s);
                }
            }
            for s in z_opaques {
                paint_stroke(&painter, s, virtual_origin, z_px_per_mm, false);
            }
            for sh in &page.shapes {
                paint_vector_shape(&painter, sh, virtual_origin, z_px_per_mm, false);
            }

            // O(1) incremental live stroke preview inside zoom box
            if let Some(cap) = &app.active_capture
                && cap.from_zoom_window
                && cap.page_index == p_idx
                && !cap.samples.is_empty()
            {
                let crate::ui::state::BrushChoice::Builtin(pencil_grade) = app.tools.brush_choice;
                let brush_id = (app.tools.pen_profile == PenTool::Pencil && app.tools.procreate_pen)
                    .then_some(app.tools.procreate_brush)
                    .flatten()
                    .filter(|id| crate::model::brushes::contains(*id));
                crate::engine::smoothing::paint_live_samples_fast(
                    &painter,
                    &cap.samples,
                    None,
                    app.tools.pen_profile,
                    app.tools.active_pen_color(),
                    app.tools.active_pen_width(),
                    pencil_grade,
                    brush_id,
                    virtual_origin,
                    z_px_per_mm,
                );
            }
            crate::engine::smoothing::set_dark_ink(false);

            // Shaded Auto-Advance Zone on left edge when writing near right margin!
            let advance_zone = Rect::from_min_size(
                strip_rect.left_top(),
                Vec2::new(strip_rect.width() * 0.22, strip_rect.height()),
            );
            if app.zoom_window.show_auto_advance_zone {
                painter.rect_filled(
                    advance_zone,
                    CornerRadius::same(4),
                    Color32::from_rgba_unmultiplied(10, 132, 255, 52),
                );
                painter.rect_stroke(
                    advance_zone,
                    CornerRadius::same(4),
                    EguiStroke::new(1.5_f32, accent_color()),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    advance_zone.center(),
                    Align2::CENTER_CENTER,
                    "Tap to\nAdvance ->",
                    FontId::proportional(13.0),
                    accent_color(),
                );
            }

            // Interactive writing inside the Zoom Window (raw pen / touch samples)
            let zgesture = app
                .frame_input
                .gesture
                .clone()
                .filter(|g| strip_rect.contains(g.start_pos) && (!app.tools.strict_palm_rejection || g.kind == crate::engine::input::PointerKind::Pen));
            if resp.clicked()
                && app.zoom_window.show_auto_advance_zone
                && let Some(pos) = resp.interact_pointer_pos()
                && advance_zone.contains(pos)
            {
                advance_zoom_window(&mut app.zoom_window, page_w, page_h, line_step);
                return;
            }
            if let Some(g) = zgesture {
                if g.cancelled {
                    if app.active_capture.as_ref().is_some_and(|c| c.from_zoom_window) {
                        app.active_capture = None;
                    }
                    return;
                }
                if g.started {
                    if app.zoom_window.show_auto_advance_zone && advance_zone.contains(g.start_pos) {
                        advance_zoom_window(&mut app.zoom_window, page_w, page_h, line_step);
                        return;
                    }
                    let now = Instant::now();
                    app.active_capture = Some(ActiveStrokeCapture {
                        page_index: p_idx,
                        samples: Vec::new(),
                        started_at: now,
                        last_moved_at: now,
                        last_moved_pos: (0.0, 0.0),
                        snapped_shape: None,
                        from_zoom_window: true,
                        feel: Default::default(),
                    });
                    app.capture_t0 = g.points.first().map(|p| p.t).unwrap_or(0.0);
                }
                let t0 = app.capture_t0;
                let (zcurve, zp_on) = (app.tools.pressure_curve, app.tools.pressure_enabled);
                let bz = app.tools.pressure_bezier;
                let stab = app.tools.pen_stabilization;
                let mut reached_right = false;
                if let Some(cap) = app.active_capture.as_mut()
                    && cap.from_zoom_window
                {
                    for p in &g.points {
                        let x_mm = (p.pos.x - virtual_origin.x) / z_px_per_mm;
                        let y_mm = (p.pos.y - virtual_origin.y) / z_px_per_mm;
                        let t_ms = ((p.t - t0).max(0.0) * 1000.0) as u64;
                        let pressure = p.pressure.map(|f| map_pressure_with(f, zcurve, zp_on, bz)).unwrap_or(0.65);
                        let raw = StrokeSample { x: x_mm, y: y_mm, pressure, tilt_x: p.tilt[0], tilt_y: p.tilt[1], timestamp_ms: t_ms };
                        match cap.samples.last().copied() {
                            None => cap.samples.push(raw),
                            Some(last) => {
                                let d = ((x_mm - last.x).powi(2) + (y_mm - last.y).powi(2)).sqrt();
                                if d > 0.05 {
                                    let s = if p.pressure.is_some() { stab * 0.6 } else { stab };
                                    cap.samples.push(ema_smooth_point(&last, &raw, s));
                                }
                            }
                        }
                        // Trigger shaded auto-advance zone when writing past 70% rightward
                        if (p.pos.x - strip_rect.left()) / strip_rect.width().max(1.0) > 0.70 {
                            reached_right = true;
                        }
                    }
                }
                if reached_right {
                    app.zoom_window.show_auto_advance_zone = true;
                }
                ctx.request_repaint();

                if g.ended
                    && let Some(cap) = app.active_capture.take()
                    && !cap.samples.is_empty()
                {
                    let far_right = cap
                        .samples
                        .last()
                        .map(|s| s.x > app.zoom_window.box_x_mm + app.zoom_window.box_w_mm * 0.90)
                        .unwrap_or(false);
                    finalize_stroke_capture(app, tab_idx, cap);
                    if far_right {
                        advance_zoom_window(&mut app.zoom_window, page_w, page_h, line_step);
                    }
                }
            }
        });
}

pub(super) fn advance_zoom_window(
    zw: &mut crate::ui::state::ZoomWindowState,
    page_w: f32,
    page_h: f32,
    line_step: f32,
) {
    let step_x = zw.box_w_mm * 0.68;
    if zw.box_x_mm + zw.box_w_mm + 8.0 >= page_w {
        // Wrap smoothly down to the next ruled line at left margin!
        zw.box_x_mm = 16.0;
        zw.box_y_mm = (zw.box_y_mm + line_step.max(7.0)).min((page_h - zw.box_h_mm).max(8.0));
    } else {
        zw.box_x_mm = (zw.box_x_mm + step_x).min((page_w - zw.box_w_mm).max(4.0));
    }
    zw.show_auto_advance_zone = false;
}

