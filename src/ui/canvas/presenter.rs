//! A second native surface for the audience, independent of editor controls.
use super::*;

pub(super) fn audience_window(ctx: &egui::Context, app: &mut NoteSysApp) {
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("notesys-audience"),
        egui::ViewportBuilder::default()
            .with_title("NoteSys • Presentation")
            .with_inner_size([1000., 720.]),
        |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
                app.presentation_mode = false;
                return;
            }
            egui::CentralPanel::default()
                .frame(Frame::new().fill(Color32::from_gray(30)))
                .show(ctx, |ui| {
                    let Some(doc) = app.open_docs.get_mut(app.active_tab) else {
                        app.presentation_mode = false;
                        return;
                    };
                    if doc.notebook.pages.is_empty() {
                        return;
                    }
                    let i = doc.active_page.min(doc.notebook.pages.len() - 1);
                    let (w, h) = doc.notebook.pages[i].effective_dimensions_mm();
                    let (w, h) = (w.max(1.0), h.max(1.0));
                    let area = ui.max_rect();
                    let scale = (area.width() / w).min(area.height() / h).max(0.01);
                    let rect =
                        Rect::from_center_size(area.center(), Vec2::new(w * scale, h * scale));
                    let painter = ui.painter_at(rect);
                    let images: Vec<_> = doc.notebook.pages[i]
                        .images
                        .iter()
                        .map(|im| im.asset_name.clone())
                        .collect();
                    for key in images {
                        doc.resolve_image_texture(ctx, &key);
                    }
                    let paper_texture = doc.notebook.pages[i]
                        .background_asset
                        .clone()
                        .and_then(|key| doc.resolve_image_texture(ctx, &key));
                    let page = &doc.notebook.pages[i];
                    let origin = rect.min;
                    let xy = |x: f32, y: f32| origin + Vec2::new(x * scale, y * scale);
                    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.));
                    painter.rect_filled(rect, 0., page.theme.bg_color().to_egui());
                    paint_page_template(&painter, page, rect, scale);
                    if let Some(tex) = doc.pdf_view.texture(
                        ctx,
                        doc.notebook.id,
                        page,
                        &doc.assets,
                        rect.width().max(rect.height()) * ctx.pixels_per_point(),
                    ) {
                        painter.image(tex.id(), rect, uv, Color32::WHITE);
                    }
                    if let Some(tex) = paper_texture {
                        painter.image(tex.id(), rect, uv, Color32::WHITE);
                    }
                    for im in &page.images {
                        if let Some(tex) = doc.textures.get(&im.asset_name) {
                            painter.image(
                                tex.id(),
                                Rect::from_min_size(
                                    xy(im.x, im.y),
                                    Vec2::new(im.width, im.height) * scale,
                                ),
                                uv,
                                Color32::WHITE,
                            );
                        }
                    }
                    for pass in [true, false] {
                        for s in page
                            .strokes
                            .iter()
                            .filter(|s| s.tool.is_highlighter() == pass)
                        {
                            paint_stroke(&painter, s, origin, scale, false);
                        }
                    }
                    for s in &page.shapes {
                        paint_vector_shape(&painter, s, origin, scale, false);
                    }
                    for t in &page.text_boxes {
                        let r =
                            Rect::from_min_size(xy(t.x, t.y), Vec2::new(t.width, t.height) * scale);
                        if let Some(bg) = t.background {
                            painter.rect_filled(r, 2., bg.to_egui());
                        }
                        let g =
                            ui.fonts(|f| f.layout_job(textbox_job(t, scale, r.width().max(1.))));
                        painter.galley(r.min, g, t.color.to_egui());
                    }
                    for n in &page.sticky_notes {
                        let r =
                            Rect::from_min_size(xy(n.x, n.y), Vec2::new(n.width, n.height) * scale);
                        painter.rect_filled(r, 2., n.color.to_egui());
                        painter.with_clip_rect(r).text(
                            r.min,
                            Align2::LEFT_TOP,
                            &n.text,
                            FontId::proportional(3.5 * scale),
                            Color32::BLACK,
                        );
                    }
                    for t in page.tape_strips.iter().filter(|t| !t.revealed) {
                        let pts = t.points.iter().map(|&(x, y)| xy(x, y)).collect();
                        painter.add(EguiShape::line(
                            pts,
                            EguiStroke::new(t.width_mm * scale, t.color.to_egui()),
                        ));
                    }
                    paint_laser_trail(
                        &painter,
                        &app.laser_trail,
                        i,
                        origin,
                        scale,
                        app.tools.laser_mode,
                        app.tools.laser_color.to_egui(),
                    );
                });
        },
    );
}
