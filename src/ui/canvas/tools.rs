//! Canvas submodule (split from the former canvas_view.rs).

use super::*;


#[allow(clippy::too_many_arguments)]
pub(super) fn handle_canvas_tool_input(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    page_rects: &[(usize, Rect)],
    px_per_mm: f32,
    response: &egui::Response,
    viewport_rect: Rect,
    space_held: bool,
) {
    let pointer_pos = ctx.pointer_interact_pos();

    // Helper: find which page contains screen Pos2
    let board = app.open_docs[tab_idx].notebook.kind == DocumentKind::Whiteboard;
    let hit_page = |pos: Pos2| -> Option<(usize, Rect, f32, f32)> {
        for &(idx, rect) in page_rects {
            if if board { viewport_rect.contains(pos) } else { rect.contains(pos) } {
                return Some((
                    idx,
                    rect,
                    (pos.x - rect.left()) / px_per_mm,
                    (pos.y - rect.top()) / px_per_mm,
                ));
            }
        }
        None
    };

    if app.ruler.visible && ctx.input(|i| i.key_pressed(egui::Key::R)) {
        app.ruler.angle_deg = (app.ruler.angle_deg + 15.0) % 180.0;
    }

    let tool = app.tools.active_tool;

    // Only clone the gesture if it actually started inside this canvas viewport.
    let gesture: Option<GestureFrame> = app
        .frame_input
        .gesture
        .as_ref()
        .filter(|g| viewport_rect.contains(g.start_pos))
        .cloned();

    // Space-drag / Pan-Hand tool / GoodNotes Read-Only mode: mouse or pen pans/scrolls without inking.
    if space_held || tool == ActiveTool::PanHand || app.tools.read_only {
        if let Some(g) = &gesture
            && let Some(doc) = app.open_docs.get_mut(tab_idx)
        {
            let mut prev = if g.started { g.start_pos } else { app.input_last_pos.unwrap_or(g.start_pos) };
            for p in &g.points {
                doc.pan_x += p.pos.x - prev.x;
                doc.pan_y += p.pos.y - prev.y;
                prev = p.pos;
            }
            app.input_last_pos = if g.ended { None } else { Some(prev) };
        }
        return;
    }

    // "Stylus only": fingers never draw or place things. A mouse is not a finger, so it always works.
    if app.tools.strict_palm_rejection {
        let finger_gesture = gesture.as_ref().is_some_and(|g| g.kind == crate::engine::input::PointerKind::Finger);
        // Only a finger counts. A pen also arrives as touch events on Windows and must always ink.
        let touching = app.input.finger_down();
        if finger_gesture || touching {
            return;
        }
    }

    // Stylus converting into a stroke: a cancelled gesture (pinch / palm) throws the stroke away.
    if let Some(g) = &gesture
        && g.cancelled
    {
        app.active_capture = None;
        app.input_last_pos = None;
        app.open_docs[tab_idx].lasso_polygon.clear();
        return;
    }

    if super::step2c::handle_protractor_drag(app, page_rects, px_per_mm, response) {
        return;
    }

    if app.calibration_pick_mode || tool == ActiveTool::Measure {
        super::step2c::handle_measure_tool_input(ctx, app, tab_idx, page_rects, px_per_mm, response);
        return;
    }

    if tool == ActiveTool::Redact {
        super::step2d::handle_redact_input(ctx, app, tab_idx, page_rects, px_per_mm, response);
        return;
    }

    if app.translate_pick_mode
        || matches!(
            tool,
            ActiveTool::TextSelect
                | ActiveTool::Eyedropper
                | ActiveTool::FormatPainter
                | ActiveTool::Snapshot
                | ActiveTool::Hyperlink
        )
    {
        super::step2b::handle_step2b_tool_input(ctx, app, tab_idx, page_rects, px_per_mm, response);
        return;
    }

    // 1. Laser Pointer
    if tool == ActiveTool::LaserPointer {
        if let Some(g) = &gesture {
            // Writing or drawing with the laser: the trail is recorded while the pen is down and
            // fades afterwards. Each new press starts a new ribbon.
            let mut first = g.started;
            for p in &g.points {
                if let Some((p_idx, _, x_mm, y_mm)) = hit_page(p.pos) {
                    if app.tools.laser_mode == LaserMode::Dot {
                        app.laser_trail.clear();
                    }
                    app.laser_trail.push(LaserPoint { page_index: p_idx, x_mm, y_mm, time: Instant::now(), new_stroke: first });
                    first = false;
                }
            }
            ctx.request_repaint();
        } else if app.tools.laser_mode == LaserMode::Dot
            && let Some(pos) = pointer_pos
            && let Some((p_idx, _, x_mm, y_mm)) = hit_page(pos)
        {
            // The dot follows the pointer without a press (pen in range, or a mouse over the page).
            // The ribbon does not: it only shows what is written.
            let moved = app.laser_trail.last().is_none_or(|l| { let (dx, dy) = (l.x_mm - x_mm, l.y_mm - y_mm); l.page_index != p_idx || dx * dx + dy * dy > 0.0225 });
            if moved {
                app.laser_trail.clear();
                app.laser_trail.push(LaserPoint { page_index: p_idx, x_mm, y_mm, time: Instant::now(), new_stroke: true });
                ctx.request_repaint();
            }
        }
        return;
    }

    // 2. Click-to-place Tools: TextBox, StickyNote, Elements Stamp
    if response.clicked_by(egui::PointerButton::Primary)
        && let Some(pos) = pointer_pos
        && let Some((p_idx, _, x_mm, y_mm)) = hit_page(pos)
    {
        match tool {
            ActiveTool::TextBox => {
                // If this click just deselected an active or handle-selected text box, do NOT spawn a new one.
                if textbox::consume_tb_dismissed(ctx) {
                    return;
                }
                let Some(doc) = app.open_docs.get_mut(tab_idx) else {
                    return;
                };
                if doc.active_text_box_id.is_some() {
                    return;
                }
                let existing = doc
                    .notebook
                    .pages
                    .get(p_idx)
                    .and_then(|pg| {
                        pg.text_boxes
                            .iter()
                            .find(|tb| tb.aabb().contains_point(x_mm, y_mm))
                            .map(|tb| tb.id)
                    });
                if let Some(id) = existing {
                    doc.lasso = Default::default();
                    doc.active_text_box_id = Some(id);
                } else if !doc.lasso.text_ids.is_empty() {
                    doc.lasso = Default::default();
                } else if p_idx < doc.notebook.pages.len() {
                    doc.push_undo_snapshot(p_idx);
                    let id = Uuid::new_v4();
                    let rec_clip = app.audio.active_recording_id();
                    let rec_ms = rec_clip.map(|_| app.audio.current_recording_ms());
                    doc.notebook.pages[p_idx].text_boxes.push(TextBox {
                        id,
                        x: x_mm,
                        y: y_mm,
                        width: 72.0,
                        height: 22.0,
                        text: String::new(),
                        font_size_pt: app.tools.text_font_size,
                        color: app.tools.active_pen_color(),
                        bold: app.tools.text_bold,
                        italic: app.tools.text_italic,
                        underline: app.tools.text_underline,
                        audio_clip_id: rec_clip,
                        audio_offset_ms: rec_ms,
                        ..Default::default()
                    });
                    doc.active_text_box_id = Some(id);
                }
                return;
            }
            ActiveTool::StickyNote => {
                let page = &app.open_docs[tab_idx].notebook.pages[p_idx];
                let existing = page
                    .sticky_notes
                    .iter()
                    .find(|sn| sn.aabb().contains_point(x_mm, y_mm))
                    .map(|sn| sn.id);
                if let Some(id) = existing {
                    let doc = &mut app.open_docs[tab_idx];
                    let already_sel = doc.lasso.page_index == p_idx && doc.lasso.sticky_ids == vec![id];
                    if already_sel || response.double_clicked() {
                        doc.active_sticky_id = Some(id);
                    } else if let Some(sn) = doc.notebook.pages[p_idx].sticky_notes.iter().find(|s| s.id == id) {
                        let aabb = sn.aabb();
                        doc.lasso = crate::engine::lasso::LassoSelection {
                            page_index: p_idx,
                            sticky_ids: vec![id],
                            bounds: Some(aabb),
                            ..Default::default()
                        };
                        doc.active_sticky_id = None;
                    }
                } else {
                    app.open_docs[tab_idx].push_undo_snapshot(p_idx);
                    let id = Uuid::new_v4();
                    let note = StickyNote {
                        id,
                        x: (x_mm - 27.0).max(4.0),
                        y: (y_mm - 22.0).max(4.0),
                        color: app.tools.sticky_color,
                        text: String::new(),
                        ..Default::default()
                    };
                    let aabb = note.aabb();
                    let doc = &mut app.open_docs[tab_idx];
                    doc.notebook.pages[p_idx].sticky_notes.push(note);
                    doc.active_sticky_id = Some(id);
                    doc.lasso = crate::engine::lasso::LassoSelection {
                        page_index: p_idx,
                        sticky_ids: vec![id],
                        bounds: Some(aabb),
                        ..Default::default()
                    };
                    doc.dirty = true;
                }
                return;
            }
            ActiveTool::Elements => {
                if let Some(elem_id) = app.active_element_id
                    && let Some(elem) = app.library.elements.iter().find(|e| e.id == elem_id).cloned()
                {
                    app.open_docs[tab_idx].push_undo_snapshot(p_idx);
                    let doc = &mut app.open_docs[tab_idx];
                    doc.assets.files.extend(elem.image_assets);
                    let page = &mut doc.notebook.pages[p_idx];
                    let ox = x_mm - elem.width_mm * 0.5;
                    let oy = y_mm - elem.height_mm * 0.5;
                    for mut strip in elem.tape {
                        strip.id = Uuid::new_v4();
                        strip.translate(ox, oy);
                        page.tape_strips.push(strip);
                    }
                    for mut im in elem.images {im.id=Uuid::new_v4(); im.translate(ox,oy); page.images.push(im);}
                    for mut n in elem.sticky_notes {n.id=Uuid::new_v4(); n.translate(ox,oy); page.sticky_notes.push(n);}
                    for mut s in elem.strokes {
                        s.id = Uuid::new_v4();
                        s.translate(ox, oy);
                        page.strokes.push(s);
                    }
                    for mut sh in elem.shapes {
                        sh.id = Uuid::new_v4();
                        sh.translate(ox, oy);
                        page.shapes.push(sh);
                    }
                    for mut tb in elem.text_boxes {
                        tb.id = Uuid::new_v4();
                        tb.translate(ox, oy);
                        page.text_boxes.push(tb);
                    }
                    app.open_docs[tab_idx].invalidate_quadtree(p_idx);
                    app.notify(format!("Stamped '{}'", elem.name));
                }
                return;
            }
            _ => {
                // Clicking a text box or sticky note in Pen/Lasso mode doesn't steal pen,
                // except double-click opens inline editor!
            }
        }
    }

    if response.double_clicked()
        && let Some(pos) = pointer_pos
        && let Some((p_idx, _, x_mm, y_mm)) = hit_page(pos)
    {
        if let Some(tb) = app.open_docs[tab_idx].notebook.pages[p_idx]
            .text_boxes
            .iter()
            .find(|t| t.aabb().contains_point(x_mm, y_mm))
        {
            app.open_docs[tab_idx].active_text_box_id = Some(tb.id);
            return;
        }
        if let Some(sn) = app.open_docs[tab_idx].notebook.pages[p_idx]
            .sticky_notes
            .iter()
            .find(|s| s.aabb().contains_point(x_mm, y_mm))
        {
            app.open_docs[tab_idx].active_sticky_id = Some(sn.id);
            return;
        }
    }

    // 3. Vector Eraser (Precision / Whole-Stroke / Highlighter-Only)
    if tool == ActiveTool::Eraser {
        if let Some(g) = &gesture {
            if g.started && let Some((p_idx, _, _, _)) = hit_page(g.start_pos) {
                app.open_docs[tab_idx].push_undo_snapshot(p_idx);
            }
            let rad = app.tools.active_eraser_radius();
            let mode = app.tools.eraser_mode;
            let mut prev = if g.started { None } else { app.input_last_pos };
            let mut batch_page: Option<usize> = None;
            let mut scratch = std::mem::take(&mut app.eraser_scratch);
            let drag_started = g.started;
            let flush_eraser = |app: &mut NoteSysApp, page_idx: usize, scratch: &mut crate::engine::eraser::EraserScratch| {
                let centers = &mut scratch.centers;
                if centers.is_empty() {
                    return;
                }
                let doc = &mut app.open_docs[tab_idx];
                if drag_started {
                    doc.ensure_quadtree(page_idx);
                }
                let crate::ui::state::OpenDocument { notebook, quadtrees, .. } = doc;
                if mode == crate::engine::eraser::EraserMode::TextReviewOnly {
                    if crate::engine::eraser::erase_text_markups_path(
                        &mut notebook.pages[page_idx].text_markups,
                        centers,
                        rad,
                    ) {
                        notebook.pages[page_idx].bump_dirty();
                        doc.dirty = true;
                    }
                } else {
                    let erased = if let Some(Some(qt)) = quadtrees.get(page_idx) {
                        apply_eraser_path_with_scratch(&mut notebook.pages[page_idx].strokes, qt, centers, rad, mode, &mut scratch.candidates)
                    } else {
                        crate::engine::eraser::apply_eraser_path_linear(&mut notebook.pages[page_idx].strokes, centers, rad, mode, &mut scratch.candidates)
                    };
                    if erased {
                        notebook.pages[page_idx].bump_ink();
                        doc.invalidate_quadtree(page_idx);
                        doc.dirty = true;
                    }
                }
                centers.clear();
            };
            for p in &g.points {
                if let Some((p_idx, rect, x_mm, y_mm)) = hit_page(p.pos) {
                    if let Some(bp) = batch_page && bp != p_idx {
                        flush_eraser(app, bp, &mut scratch);
                    }
                    batch_page = Some(p_idx);
                    // Walk the segment so fast swipes never skip over ink.
                    let (px, py) = prev
                        .map(|q: Pos2| ((q.x - rect.left()) / px_per_mm, (q.y - rect.top()) / px_per_mm))
                        .unwrap_or((x_mm, y_mm));
                    let seg = ((x_mm - px).powi(2) + (y_mm - py).powi(2)).sqrt();
                    let steps = ((seg / (rad * 0.6).max(0.4)).ceil() as usize).clamp(1, 48);
                    for k in 1..=steps {
                        let t = k as f32 / steps as f32;
                        scratch.centers.push((px + (x_mm - px) * t, py + (y_mm - py) * t));
                    }
                }
                prev = Some(p.pos);
            }
            if let Some(bp) = batch_page {
                flush_eraser(app, bp, &mut scratch);
            }
            app.eraser_scratch = scratch;
            app.input_last_pos = if g.ended { None } else { prev };
            if g.ended {
                super::super::chrome::restore_arrow_cursor(ctx);
                if app.tools.eraser_auto_deselect {
                    app.tools.active_tool = app.tools.previous_pen_tool;
                }
            }
        }
        return;
    }

    // 4. Freehand / rectangle Lasso Selection & Drag-to-Move
    if tool == ActiveTool::Lasso {
        let alt_held = ctx.input(|i| i.modifiers.alt);
        let rect_lasso = app.tools.lasso_rect;
        if let Some(g) = &gesture {
            if g.started && let Some((p_idx, _, x_mm, y_mm)) = hit_page(g.start_pos) {
                let doc = &mut app.open_docs[tab_idx];
                let inside_existing = doc.lasso.page_index == p_idx
                    && doc.lasso.bounds.map(|b| b.contains_point(x_mm, y_mm)).unwrap_or(false);
                if inside_existing {
                    doc.push_undo_snapshot(p_idx);
                    doc.lasso_polygon.clear();
                    doc.lasso_drag = doc.lasso.bounds.map(|b| (b, (0.0, 0.0)));
                } else {
                    doc.lasso.clear();
                    doc.lasso_polygon.clear();
                    doc.lasso_polygon.push((x_mm, y_mm));
                }
            }
            let mut prev = if g.started { Some(g.start_pos) } else { app.input_last_pos };
            let mut lasso_moved_page: Option<usize> = None;
            for p in &g.points {
                if let Some((p_idx, _, x_mm, y_mm)) = hit_page(p.pos) {
                    let doc = &mut app.open_docs[tab_idx];
                    if !doc.lasso_polygon.is_empty() {
                        if rect_lasso {
                            // rectangle from the press point to the pointer
                            let st = doc.lasso_polygon[0];
                            doc.lasso_polygon = vec![st, (x_mm, st.1), (x_mm, y_mm), (st.0, y_mm), st];
                        } else {
                            doc.lasso_polygon.push((x_mm, y_mm));
                        }
                    } else if !doc.lasso.is_empty() && doc.lasso.page_index == p_idx {
                        let d = prev.map(|q| p.pos - q).unwrap_or(Vec2::ZERO);
                        let (mut dx, mut dy) = (d.x / px_per_mm, d.y / px_per_mm);
                        // Smart guides: snap the dragged selection to the page and to other objects.
                        // The raw (un-snapped) drag is accumulated so the selection can leave a snap.
                        let snap_on = app.tools.align_objects && !alt_held;
                        if let (true, Some((origin, raw)), Some(cur)) = (snap_on, doc.lasso_drag, doc.lasso.bounds) {
                            let raw = (raw.0 + dx, raw.1 + dy);
                            let page = &doc.notebook.pages[p_idx];
                            let sel = &doc.lasso;
                            let mut others: Vec<((f32, f32), (f32, f32))> = Vec::new();
                            let mut add = |a: crate::model::ink::Aabb| others.push(((a.min_x, a.min_y), (a.max_x, a.max_y)));
                            for sh in page.shapes.iter().filter(|x| !sel.shape_ids.contains(&x.id)) { add(sh.aabb()); }
                            for t in page.text_boxes.iter().filter(|x| !sel.text_ids.contains(&x.id)) { add(t.aabb()); }
                            for st in page.sticky_notes.iter().filter(|x| !sel.sticky_ids.contains(&x.id)) { add(st.aabb()); }
                            for im in page.images.iter().filter(|x| !sel.image_ids.contains(&x.id)) { add(im.aabb()); }
                            let target = ((origin.min_x + raw.0, origin.min_y + raw.1), (origin.max_x + raw.0, origin.max_y + raw.1));
                            let (corr, gl) = crate::model::boxes::align_guides(target, &others, (page.width_mm, page.height_mm), 10.0, 1.5);
                            dx = target.0.0 + corr.0 - cur.min_x;
                            dy = target.0.1 + corr.1 - cur.min_y;
                            doc.lasso_drag = Some((origin, raw));
                            doc.lasso_guides = gl;
                        } else {
                            doc.lasso_guides.clear();
                        }
                        let crate::ui::state::OpenDocument { lasso, notebook, .. } = doc;
                        translate_selection(lasso, &mut notebook.pages[p_idx], dx, dy);
                        notebook.pages[p_idx].bump_ink();
                        notebook.pages[p_idx].bump_shape();
                        doc.dirty = true;
                        lasso_moved_page = Some(p_idx);
                    }
                }
                prev = Some(p.pos);
            }
            if let Some(moved_idx) = lasso_moved_page {
                app.open_docs[tab_idx].invalidate_quadtree(moved_idx);
            }
            app.input_last_pos = if g.ended { None } else { prev };
            if g.ended {
                let doc = &mut app.open_docs[tab_idx];
                doc.lasso_guides.clear();
                let was_move = doc.lasso_drag.is_some();
                doc.lasso_drag = None;
                if doc.lasso_polygon.len() >= 3 {
                    let p_idx = doc.active_page;
                    let poly = std::mem::take(&mut doc.lasso_polygon);
                    doc.ensure_quadtree(p_idx);
                    if let Some((page, Some(qt))) = doc.notebook.pages.get(p_idx).zip(doc.quadtrees.get(p_idx)) {
                        doc.lasso = select_in_polygon_filtered(p_idx, page, &poly, qt, &app.tools.lasso_filter);
                    }
                } else {
                    doc.lasso_polygon.clear();
                }
                // A selection that came from circle-to-select (or the pen button) is done once it
                // has been moved and let go of, or dropped with a tap elsewhere: back to the pen
                // that was in use, with the selection accepted where it is.
                if let Some(back) = app.tools.lasso_return {
                    let doc = &mut app.open_docs[tab_idx];
                    let dropped = doc.lasso.is_empty();
                    if was_move || dropped {
                        doc.lasso.clear();
                        doc.lasso_polygon.clear();
                        app.tools.lasso_return = None;
                        app.tools.active_tool = back;
                    }
                }
            }
        }
        return;
    }

    // 5. Pen / Highlighter / Shapes / Occlusion Tape Stroke Capture
    if matches!(
        tool,
        ActiveTool::Pen | ActiveTool::Highlighter | ActiveTool::Shapes | ActiveTool::Tape
    ) {
        let straight = (tool == ActiveTool::Highlighter && app.tools.hl_straight_line)
            || (tool == ActiveTool::Tape && app.tools.tape_straight);
        // Highlighters keep the classic stabilisation; pens follow the chosen writing feel.
        let feel = if tool == ActiveTool::Highlighter { crate::engine::smoothing_core::WritingFeel::Balanced } else { app.tools.writing_feel };
        let stab = if tool == ActiveTool::Highlighter {
            app.tools.hl_stabilization
        } else {
            app.tools.pen_stabilization
        };

        if let Some(g) = &gesture {
            if g.started && let Some((p_idx, _, _, _)) = hit_page(g.start_pos) {
                let now = Instant::now();
                app.active_capture = Some(ActiveStrokeCapture {
                    page_index: p_idx,
                    samples: Vec::with_capacity(256),
                    started_at: now,
                    last_moved_at: now,
                    last_moved_pos: (f32::MAX, f32::MAX),
                    snapped_shape: None,
                    from_zoom_window: false,
                    feel: Default::default(),
                });
                app.capture_t0 = g.points.first().map(|p| p.t).unwrap_or(0.0);
            }

            let ruler_on = app.ruler.visible;
            let ruler = ruler_on.then(|| app.ruler.clone());
            let t0 = app.capture_t0;
            let (curve, p_on) = (app.tools.pressure_curve, app.tools.pressure_enabled);
            let bz = app.tools.pressure_bezier;
            // Magnetic vertex snapping + Shift 15-degree angle snap for the Shapes tool (from VEditor).
            let shift_down = if tool == ActiveTool::Shapes {
                ctx.input(|i| i.modifiers.shift)
            } else {
                false
            };
            let snap_verts: Vec<(f32, f32)> = if tool == ActiveTool::Shapes {
                app.active_capture
                    .as_ref()
                    .and_then(|c| app.open_docs[tab_idx].notebook.pages.get(c.page_index))
                    .map(|pg| {
                        // Magnetic points: every vertex plus the middle of every edge, so flowchart
                        // connectors land on the sides of the boxes they join.
                        pg.shapes
                            .iter()
                            .flat_map(|sh| {
                                let mut v: Vec<(f32, f32)> = sh.points.clone();
                                if matches!(sh.kind, crate::model::ink::ShapeKind::Polygon | crate::model::ink::ShapeKind::Triangle) && sh.points.len() >= 3 {
                                    for i in 0..sh.points.len() {
                                        let (a, b) = (sh.points[i], sh.points[(i + 1) % sh.points.len()]);
                                        v.push(((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5));
                                    }
                                }
                                if sh.kind == crate::model::ink::ShapeKind::Rectangle && sh.points.len() >= 2 {
                                    let (a, b) = (sh.points[0], sh.points[1]);
                                    v.extend([((a.0 + b.0) * 0.5, a.1), ((a.0 + b.0) * 0.5, b.1), (a.0, (a.1 + b.1) * 0.5), (b.0, (a.1 + b.1) * 0.5)]);
                                }
                                v
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if let Some(cap) = app.active_capture.as_mut()
                && !cap.from_zoom_window
                && let Some((_, page_rect)) = page_rects.iter().find(|(i, _)| *i == cap.page_index)
            {
                let page_rect = *page_rect;
                // `straight` constraints only ever need the newest sample.
                let pts: &[crate::engine::input::InputPoint] = if straight && g.points.len() > 1 {
                    &g.points[g.points.len() - 1..]
                } else {
                    &g.points
                };
                for p in pts {
                    let mut x_mm = (p.pos.x - page_rect.left()) / px_per_mm;
                    let mut y_mm = (p.pos.y - page_rect.top()) / px_per_mm;
                    if let Some(r) = &ruler {
                        (x_mm, y_mm) = snap_to_ruler_if_close(r, x_mm, y_mm);
                    }
                    if app.set_square.active {
                        (x_mm, y_mm) = app.set_square.snap_point_mm((x_mm, y_mm), 6.0);
                    }
                    if tool == ActiveTool::Shapes {
                        if shift_down && let Some(first) = cap.samples.first() {
                            let (dx, dy) = (x_mm - first.x, y_mm - first.y);
                            let len = (dx * dx + dy * dy).sqrt();
                            let step = std::f32::consts::PI / 12.0; // 15 degrees
                            let ang = (dy.atan2(dx) / step).round() * step;
                            (x_mm, y_mm) = (first.x + ang.cos() * len, first.y + ang.sin() * len);
                        }
                        if let Some(v) = snap_verts.iter().find(|v| { let (dx, dy) = (v.0 - x_mm, v.1 - y_mm); dx * dx + dy * dy < 6.25 }) {
                            (x_mm, y_mm) = *v;
                        }
                        if app.snap.snap_to_grid || app.snap.snap_to_annotations || app.snap.snap_to_content {
                            let cap_p = cap.page_index;
                            let s = crate::engine::snap::snap_point(&app.open_docs[tab_idx].notebook.pages[cap_p], x_mm, y_mm, &app.snap);
                            (x_mm, y_mm) = (s.x, s.y);
                            app.last_snap = Some(s);
                        }
                    }
                    let t_ms = ((p.t - t0).max(0.0) * 1000.0) as u64;

                    if cap.samples.is_empty() {
                        let pressure = p.pressure.map(|f| map_pressure_with(f, curve, p_on, bz)).unwrap_or(0.6);
                        cap.samples.push(StrokeSample { x: x_mm, y: y_mm, pressure, tilt_x: p.tilt[0] * app.tools.tilt_sensitivity, tilt_y: p.tilt[1] * app.tools.tilt_sensitivity, timestamp_ms: t_ms });
                        cap.last_moved_pos = (x_mm, y_mm);
                        continue;
                    }

                    if straight {
                        let start = cap.samples[0];
                        let ang = (y_mm - start.y).atan2(x_mm - start.x).to_degrees().abs();
                        if ang < 12.0 || (180.0 - ang) < 12.0 {
                            y_mm = start.y;
                        } else if (90.0 - ang).abs() < 12.0 {
                            x_mm = start.x;
                        }
                        let end_s = StrokeSample { x: x_mm, y: y_mm, pressure: 0.65, tilt_x: p.tilt[0] * app.tools.tilt_sensitivity, tilt_y: p.tilt[1] * app.tools.tilt_sensitivity, timestamp_ms: t_ms };
                        if cap.samples.len() <= 1 {
                            cap.samples.push(end_s);
                        } else if let Some(slot) = cap.samples.last_mut() {
                            *slot = end_s;
                        }
                        continue;
                    }

                    let Some(&last) = cap.samples.last() else { continue };
                    let dx = x_mm - last.x;
                    let dy = y_mm - last.y;
                    let dist_sq = dx * dx + dy * dy;
                    // Trim sub-0.08mm stylus digitizer noise (cuts redundant vertices ~30% on 240Hz pens with zero visual loss).
                    let min_dist = if p.pressure.is_some() { 0.08 } else { 0.14 };
                    if dist_sq > min_dist * min_dist {
                        let pressure = match p.pressure {
                            // Real stylus pressure, lightly curved
                            Some(f) => map_pressure_with(f, curve, p_on, bz),
                            None => {
                                let dist = dist_sq.sqrt();
                                let dt = (t_ms.saturating_sub(last.timestamp_ms)).max(1) as f32;
                                let floor = if matches!(app.tools.pen_profile, PenTool::Pencil) { 0.72 } else { 0.28 };
                                (0.88 - (dist / dt) * 0.28).clamp(floor, 0.95)
                            }
                        };
                        if cap.samples.len() == 1 && cap.samples[0].pressure <= 0.06 && p.pressure.is_some() && pressure > 0.08 {
                            cap.samples[0].pressure = (pressure * 0.65).max(0.15);
                        }
                        let raw = StrokeSample { x: x_mm, y: y_mm, pressure, tilt_x: p.tilt[0] * app.tools.tilt_sensitivity, tilt_y: p.tilt[1] * app.tools.tilt_sensitivity, timestamp_ms: t_ms };
                        // High-rate stylus data needs less positional smoothing than a mouse, while keeping instantaneous pressure.
                        let s = if p.pressure.is_some() { stab * 0.55 } else { stab };
                        let mut stepped = crate::engine::smoothing_core::feel_step(feel, &mut cap.feel, &last, &raw, s);
                        if p.pressure.is_some() {
                            stepped.pressure = raw.pressure;
                        }
                        cap.samples.push(stepped);
                    }

                    let adx = x_mm - cap.last_moved_pos.0;
                    let ady = y_mm - cap.last_moved_pos.1;
                    if adx * adx + ady * ady > 2.2 * 2.2 {
                        cap.last_moved_pos = (x_mm, y_mm);
                        cap.last_moved_at = Instant::now();
                        cap.snapped_shape = None;
                    }
                }
            }
            ctx.request_repaint();

            if g.ended {
                super::super::chrome::restore_arrow_cursor(ctx);
            }
            if g.ended
                && let Some(cap) = app.active_capture.take()
                && !cap.samples.is_empty()
            {
                finalize_stroke_capture(app, tab_idx, cap);
            }
        }

        // Draw & Hold shape snapping runs on the clock, not on pointer events (only schedule wake when enabled).
        if let Some(cap) = app.active_capture.as_mut()
            && !cap.from_zoom_window
            && tool == ActiveTool::Pen
            && app.tools.draw_and_hold
            && cap.snapped_shape.is_none()
            && cap.samples.len() > 4
        {
            let elapsed_ms = cap.last_moved_at.elapsed().as_millis() as u64;
            if elapsed_ms >= app.tools.hold_snap_ms {
                cap.snapped_shape = recognize_shape(
                    &cap.samples,
                    app.tools.active_pen_color(),
                    app.tools.active_pen_width(),
                );
                ctx.request_repaint();
            } else {
                let rem = (app.tools.hold_snap_ms - elapsed_ms).clamp(16, 60);
                ctx.request_repaint_after(std::time::Duration::from_millis(rem));
            }
        }
    }
}

pub(super) fn finalize_stroke_capture(app: &mut NoteSysApp, tab_idx: usize, cap: ActiveStrokeCapture) {
    let _commit = crate::perf::scope(crate::perf::Metric::Commit);
    let p_idx = cap.page_index;
    let tool = app.tools.active_tool;

    // 1. Snapped Geometric Shape (from Draw & Hold)
    if let Some(shape) = cap.snapped_shape {
        let glued = if matches!(shape.kind, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::DoubleArrow)
            && shape.points.len() >= 2
        {
            let page_ref = &app.open_docs[tab_idx].notebook.pages[p_idx];
            let (a, b) = (shape.points[0], shape.points[1]);
            if let (Some((fa, fpos)), Some((ta, tpos))) = (
                crate::model::connectors::nearest_attach(page_ref, a, 14.0),
                crate::model::connectors::nearest_attach(page_ref, b, 14.0),
            ) && fa.shape != ta.shape
            {
                let heads = match shape.kind {
                    ShapeKind::Line => 0,
                    ShapeKind::DoubleArrow => 2,
                    _ => 1,
                };
                let (mut conn_shape, link) = crate::model::connectors::make_connector(
                    page_ref,
                    fpos,
                    tpos,
                    app.tools.connector_route,
                    heads,
                    shape.stroke_color,
                    shape.stroke_width_mm,
                );
                conn_shape.layer_id = shape.layer_id;
                Some((conn_shape, link))
            } else {
                None
            }
        } else {
            None
        };
        app.open_docs[tab_idx].push_undo_snapshot(p_idx);
        let page = &mut app.open_docs[tab_idx].notebook.pages[p_idx];
        if let Some((conn_shape, link)) = glued {
            page.shapes.push(conn_shape);
            page.connector_links.push(link);
            app.notify("Snapped glued connector");
        } else {
            page.shapes.push(shape);
            app.notify("Snapped geometric shape");
        }
        return;
    }

    // 2. Explicit Shapes tool
    if tool == ActiveTool::Shapes
        && cap.samples.len() >= 2
        && let (Some(&a), Some(&b)) = (cap.samples.first(), cap.samples.last())
    {
        if app.tools.shape_kind == ShapeKind::Connector {
            // A flowchart connector: its ends glue to the shapes it starts and ends on.
            let (cdx, cdy) = (a.x - b.x, a.y - b.y);
            if cdx * cdx + cdy * cdy < 16.0 {
                return;
            }
            let (route, heads, color, width) = (app.tools.connector_route, app.tools.connector_heads, app.tools.active_pen_color(), app.tools.active_pen_width());
            let (shape, link) = crate::model::connectors::make_connector(&app.open_docs[tab_idx].notebook.pages[p_idx], (a.x, a.y), (b.x, b.y), route, heads, color, width);
            app.open_docs[tab_idx].push_undo_snapshot(p_idx);
            let page = &mut app.open_docs[tab_idx].notebook.pages[p_idx];
            page.shapes.push(shape);
            page.connector_links.push(link);
            return;
        }
        let mut shape = make_shape_from_drag(
            app.tools.shape_kind,
            (a.x, a.y),
            (b.x, b.y),
            app.tools.active_pen_color(),
            app.tools.shape_fill,
            app.tools.active_pen_width(),
        );
        if app.tools.shape_kind == ShapeKind::Polyline && cap.samples.len() >= 3 {
            let simp = crate::engine::smoothing_core::rdp_simplify(&cap.samples, 0.8);
            shape.points = simp.into_iter().map(|s| (s.x, s.y)).collect();
        }
        if app.tools.shape_kind == ShapeKind::CalloutBox && shape.callout_text.is_none() {
            shape.callout_text = Some("Callout".to_string());
        }
        shape.dash = app.active_shape_dash;
        shape.hatch = app.active_shape_hatch;
        shape.start_arrow = app.active_shape_start_arrow;
        if app.tools.shape_kind != ShapeKind::Arrow || app.active_shape_end_arrow != crate::model::ink::ArrowHead::None {
            shape.end_arrow = app.active_shape_end_arrow;
        }
        shape.opacity = app.active_shape_opacity;
        shape.layer_id = app.open_docs[tab_idx].notebook.active_layer_id;
        app.open_docs[tab_idx].push_undo_snapshot(p_idx);
        app.open_docs[tab_idx].notebook.pages[p_idx].shapes.push(shape);
        return;
    }

    // 3. Occlusion Tape strip
    if tool == ActiveTool::Tape && cap.samples.len() >= 2 {
        app.open_docs[tab_idx].push_undo_snapshot(p_idx);
        let layer_id = app.open_docs[tab_idx].notebook.active_layer_id;
        app.open_docs[tab_idx].notebook.pages[p_idx]
            .tape_strips
            .push(TapeStrip {
                id: Uuid::new_v4(),
                points: cap.samples.iter().map(|s| (s.x, s.y)).collect(),
                width_mm: app.tools.tape_width_mm,
                color: app.tools.tape_color,
                revealed: false,
                layer_id,
            });
        return;
    }

    // 4. Pen Gestures: Scribble-to-Erase & Circle-to-Lasso
    if tool == ActiveTool::Pen {
        if app.tools.scribble_to_erase
            && let Some(scribble_box) = is_scribble_to_erase(&cap.samples)
            && let Some(doc) = app.open_docs.get_mut(tab_idx)
            && p_idx < doc.notebook.pages.len()
        {
            // Only ink the scribble genuinely crosses goes (not neighboring ink in an AABB corner).
            let area = scribble_box;
            if let Some(first_hit) = doc.notebook.pages[p_idx]
                .strokes
                .iter()
                .position(|s| s.aabb.intersects(&area) && stroke_intersects_scribble(&s.samples, &cap.samples, 2.8))
            {
                let page_id = doc.notebook.pages[p_idx].id;
                let mut removed: Vec<(usize, Stroke)> = Vec::new();
                let mut kept: Vec<Stroke> = Vec::with_capacity(doc.notebook.pages[p_idx].strokes.len());
                for (idx, s) in doc.notebook.pages[p_idx].strokes.drain(..).enumerate() {
                    let erase = idx == first_hit
                        || (idx > first_hit
                            && s.aabb.intersects(&area)
                            && stroke_intersects_scribble(&s.samples, &cap.samples, 2.8));
                    if erase {
                        removed.push((idx, s));
                    } else {
                        kept.push(s);
                    }
                }
                doc.notebook.pages[p_idx].strokes = kept;
                doc.undo.push_removed_strokes(p_idx, page_id, removed);
                doc.notebook.pages[p_idx].bump_ink();
                doc.notebook.touch();
                doc.dirty = true;
                doc.invalidate_quadtree(p_idx);
                app.notify_undoable("Scribble-to-Erase cleared the ink underneath");
                return;
            }
        }

        // Circling ink with any pen selects it: no hold needed, and an overshooting or
        // slightly open loop counts. A loop that encloses nothing stays a plain drawn circle.
        if app.tools.circle_to_lasso
            && is_closed_loop(&cap.samples)
        {
            let poly: Vec<(f32, f32)> = cap.samples.iter().map(|s| (s.x, s.y)).collect();
            let doc = &mut app.open_docs[tab_idx];
            doc.ensure_quadtree(p_idx);
            let sel = doc
                .notebook
                .pages
                .get(p_idx)
                .zip(doc.quadtrees.get(p_idx))
                .and_then(|(page, qt)| Some(select_in_polygon_filtered(p_idx, page, &poly, qt.as_ref()?, &app.tools.lasso_filter)))
                .unwrap_or_default();
            if !sel.is_empty() {
                app.open_docs[tab_idx].lasso = sel;
                app.tools.lasso_return = Some(tool);
                app.tools.active_tool = ActiveTool::Lasso;
                app.notify("Circle-to-Lasso selected items");
                return;
            }
        }
    }

    // 5. Commit Vector Stroke (with Audio-Synced timestamp if recording!)
    let (pen_tool, color, width_mm) = if tool == ActiveTool::Highlighter {
        (
            PenTool::Highlighter,
            app.tools.active_hl_color(),
            app.tools.active_hl_width(),
        )
    } else {
        (
            app.tools.pen_profile,
            app.tools.active_pen_color(),
            app.tools.active_pen_width(),
        )
    };

    let straight_hl = pen_tool == PenTool::Highlighter && cap.samples.len() == 2;
    let samples = if straight_hl {
        cap.samples
    } else if pen_tool == PenTool::Highlighter {
        prepare_highlighter_points(&cap.samples)
    } else {
        smooth_stroke_points(&cap.samples, app.tools.ink_smoothing)
    };
    let color = if app.tools.rainbow_ink && pen_tool != PenTool::Highlighter {
        app.tools.rainbow_hue = (app.tools.rainbow_hue + 37.0) % 360.0;
        let h = app.tools.rainbow_hue / 60.0;
        let x = 1.0 - (h % 2.0 - 1.0).abs();
        let (r, g, b) = match h as u32 { 0 => (1.0, x, 0.0), 1 => (x, 1.0, 0.0), 2 => (0.0, 1.0, x), 3 => (0.0, x, 1.0), 4 => (x, 0.0, 1.0), _ => (1.0, 0.0, x) };
        RgbaColor::rgb((r * 220.0) as u8, (g * 200.0) as u8, (b * 230.0) as u8)
    } else {
        color
    };
    let mut stroke = Stroke::new(pen_tool, color, width_mm, samples);
    stroke.layer_id = app.open_docs[tab_idx].notebook.active_layer_id;
    app.tools.apply_brush(&mut stroke);
    if app.recording_doc == Some(app.open_docs[tab_idx].notebook.id) && let Some(clip_id) = app.audio.active_recording_id() {
        stroke.audio_clip_id = Some(clip_id);
        stroke.audio_offset_ms = Some(app.audio.current_recording_ms().saturating_sub(cap.started_at.elapsed().as_millis() as u64));
    }

    app.open_docs[tab_idx].append_stroke(p_idx, stroke);
}

