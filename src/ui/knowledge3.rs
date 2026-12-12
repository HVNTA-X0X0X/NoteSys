//! Knowledge 3.0 UI:
//! AstroCortex (3D Universe + Anatomical Brain + Spotlight + Connections + Record Studio + Daily Journal),
//! Spatial Canvas (Dual Page / Edgeless Canvas + Frames + Connectors + Brush + Presentation + Mindmap),
//! and Visual Tile Boards (Multi-Space Tile Boards + Quick Inbox + Weekly Planner + Kanban).

use std::cell::RefCell;

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::engine::knowledge3::{
    AspectFormat, ConnectorStyle, CortexColorAxis, CortexFormation, CortexSizeAxis, CortexViewMode,
    EdgelessBlockKind, EdgelessStroke,
    EdgelessTool, EdgelessViewMode, JOURNAL_EMOTIONS, JOURNAL_IMPACTS, JournalPeriod,
    KanbanStatus, MindmapLayout, RecordScene, ShapeKind, TileItem, TilePriority, TileViewMode,
};

use super::state::NoteSysApp;
use super::theme::*;

#[inline]
fn srgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Luminous cosmic & MindCorpus cluster palette (crisp in both Dark OLED & Light mode).
fn cluster_color(idx: u8) -> Color32 {
    let dark = is_dark();
    match idx % 10 {
        0 => if dark { srgba(78, 224, 198, 255) } else { srgba(18, 148, 128, 255) },   // teal / ideas
        1 => if dark { srgba(255, 134, 92, 255) } else { srgba(210, 82, 46, 255) },    // coral / code
        2 => if dark { srgba(194, 132, 255, 255) } else { srgba(124, 68, 198, 255) },  // violet / startup
        3 => if dark { srgba(104, 178, 255, 255) } else { srgba(38, 112, 204, 255) },  // sky / neuroscience
        4 => if dark { srgba(246, 196, 98, 255) } else { srgba(184, 132, 26, 255) },   // amber / design
        5 => if dark { srgba(255, 108, 132, 255) } else { srgba(196, 56, 82, 255) },   // rose / books
        6 => if dark { srgba(136, 232, 138, 255) } else { srgba(46, 150, 62, 255) },   // mint / health
        7 => if dark { srgba(154, 142, 255, 255) } else { srgba(92, 82, 196, 255) },   // indigo / philosophy
        8 => if dark { srgba(96, 214, 246, 255) } else { srgba(24, 138, 174, 255) },   // cyan / music
        _ => if dark { srgba(214, 224, 232, 255) } else { srgba(98, 110, 124, 255) },  // silver
    }
}

fn sync_cortex_notes(app: &mut NoteSysApp) {
    let sig = (app.library.notebooks.len() as u64)
        .wrapping_mul(1_000_003)
        ^ (app.knowledge_index.node_count() as u64);
    if app.knowledge3.cortex.source_sig == sig && !app.knowledge3.cortex.stars.is_empty() {
        return;
    }
    app.knowledge3.cortex.source_sig = sig;
    let mut notes = Vec::new();
    let mut node_to_idx = rustc_hash::FxHashMap::default();
    for nb in &app.library.notebooks {
        if !nb.trashed {
            let folder_name = nb
                .folder_id
                .and_then(|fid| app.library.folders.iter().find(|f| f.id == fid))
                .map(|f| f.name.clone())
                .unwrap_or_else(|| "Notes".to_owned());
            let idx = notes.len();
            notes.push((Some(nb.id), nb.title.clone(), folder_name));
            if let Some(nid) = app.knowledge_index.node_for_notebook(nb.id) {
                node_to_idx.insert(nid, idx);
            }
        }
    }
    for (nid, title, nb_id) in app.knowledge_index.all_nodes() {
        if nb_id.is_none() {
            let idx = notes.len();
            notes.push((None, title.to_owned(), "Knowledge".to_owned()));
            node_to_idx.insert(nid, idx);
        }
    }
    let mut edges = Vec::new();
    for (nid, _, _) in app.knowledge_index.all_nodes() {
        if let Some(&src_idx) = node_to_idx.get(&nid) {
            for &dst in app.knowledge_index.outgoing(nid) {
                if let Some(&dst_idx) = node_to_idx.get(&dst) {
                    edges.push((src_idx, dst_idx));
                }
            }
        }
    }
    app.knowledge3.cortex.rebuild_from_notes(&notes, &edges);
}

// ================================================================================================
// 1. AstroCortex 3D Universe, Anatomical Brain, Spotlight, Connections & Record Studio
// ================================================================================================

pub fn show_cortex_panel(ui: &mut Ui, app: &mut NoteSysApp, target_mode: CortexViewMode) {
    app.knowledge3.ensure_loaded();
    sync_cortex_notes(app);
    let reduced = super::motion::reduced(ui.ctx());
    if app.knowledge3.cortex.mode != target_mode && !app.knowledge3.cortex.record.open {
        app.knowledge3.cortex.set_mode(target_mode, reduced);
    }

    // Ctrl+K toggles floating Spotlight search inside Universe/Brain
    if ui.input(|i| (i.modifiers.ctrl || i.modifiers.mac_cmd) && i.key_pressed(egui::Key::K)) {
        app.knowledge3.cortex.spotlight_open = !app.knowledge3.cortex.spotlight_open;
        app.knowledge3.cortex.spotlight_cursor = 0;
    }

    let dt = ui.input(|i| i.stable_dt);
    if app.knowledge3.cortex.step(dt, reduced) {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }

    let avail = ui.available_rect_before_wrap();
    let has_drawer = app.knowledge3.cortex.selected_star.is_some();
    let drawer_w = if has_drawer && avail.width() > 640.0 { 280.0 } else { 0.0 };
    let canvas_rect = Rect::from_min_max(avail.min, pos2(avail.max.x - drawer_w, avail.max.y));

    let resp = ui.allocate_rect(canvas_rect, Sense::click_and_drag());
    if resp.dragged() {
        let d = resp.drag_delta();
        app.knowledge3.cortex.auto_rotate = false;
        app.knowledge3.cortex.target_camera = None;
        app.knowledge3.cortex.camera.azim -= d.x * 0.008;
        app.knowledge3.cortex.camera.elev =
            (app.knowledge3.cortex.camera.elev + d.y * 0.007).clamp(-1.35, 1.35);
        app.knowledge3.cortex.rot_vel_azim = -d.x * 0.45;
        app.knowledge3.cortex.rot_vel_elev = d.y * 0.35;
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1 {
            app.knowledge3.cortex.target_camera = None;
            app.knowledge3.cortex.camera.distance =
                (app.knowledge3.cortex.camera.distance - scroll * 0.85).clamp(160.0, 1200.0);
        }
    }

    let painter = ui.painter_at(canvas_rect);
    let stage_bg = if is_dark() { srgba(6, 9, 15, 255) } else { bg_canvas_backdrop() };
    painter.rect_filled(canvas_rect, CornerRadius::same(12), stage_bg);
    if is_dark() {
        painter.circle_filled(canvas_rect.center(), canvas_rect.height() * 0.44, srgba(28, 42, 72, 32));
    }
    painter.rect_stroke(canvas_rect, CornerRadius::same(12), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);

    let vp = [
        canvas_rect.min.x,
        canvas_rect.min.y,
        canvas_rect.width(),
        canvas_rect.height(),
    ];

    let mut open_nb_id: Option<uuid::Uuid> = None;
    let mut fly_star_idx: Option<usize> = None;

    {
        let cortex = &mut app.knowledge3.cortex;
        cortex.project_scene(vp);

        // Hit-test hover & click using pre-projected star_screen
        cortex.hovered_star = None;
        if let Some(pointer) = ui.ctx().pointer_latest_pos().filter(|p| canvas_rect.contains(*p)) {
            let mut best: Option<(f32, usize)> = None;
            for (i, scr) in cortex.star_screen.iter().enumerate() {
                let Some([sx, sy, _, _]) = *scr else { continue };
                let d2 = (sx - pointer.x).powi(2) + (sy - pointer.y).powi(2);
                if d2 < 225.0 && best.is_none_or(|b| d2 < b.0) {
                    best = Some((d2, i));
                }
            }
            if let Some((_, si)) = best {
                cortex.hovered_star = Some(si);
                if resp.clicked() {
                    fly_star_idx = Some(si);
                }
            } else if resp.clicked() {
                cortex.selected_star = None;
            }
        }

        if cortex.show_links {
        for link in &cortex.links {
            let (Some(pa), Some(pb)) = (
                cortex.star_screen.get(link.a).copied().flatten(),
                cortex.star_screen.get(link.b).copied().flatten(),
            ) else {
                continue;
            };
            let sa = &cortex.stars[link.a];
            let sb = &cortex.stars[link.b];
            if sa.birth_norm > cortex.grow_t || sb.birth_norm > cortex.grow_t {
                continue;
            }
            let highlighted = cortex.selected_star == Some(link.a) || cortex.selected_star == Some(link.b);
            let dimmed = cortex
                .isolated_cluster
                .is_some_and(|c| sa.cluster != c && sb.cluster != c);
            let alpha = if highlighted { 190 } else if dimmed { 14 } else { 42 };
            let col = cluster_color(cortex.clusters[sa.cluster].color_idx);
            painter.line_segment(
                [pos2(pa[0], pa[1]), pos2(pb[0], pb[1])],
                Stroke::new(
                    if highlighted { 1.5_f32 } else { 1.0_f32 },
                    col.gamma_multiply(alpha as f32 / 255.0),
                ),
            );
        }
        }

        // Draw back-to-front using zero-alloc proj_items
        for item in &cortex.proj_items {
            let pos = pos2(item.sx, item.sy);
            let depth_alpha = (1.0 - (item.depth - 140.0) / 980.0).clamp(0.18, 1.0);
            if item.is_star {
                let s = &cortex.stars[item.index];
                let c = match cortex.color_axis {
                    CortexColorAxis::Space => cluster_color(cortex.clusters[s.cluster].color_idx),
                    CortexColorAxis::MemoryTier => {
                        match crate::engine::memory_graph::MemoryTier::classify(&s.title, "") {
                            crate::engine::memory_graph::MemoryTier::Episodic => cluster_color(4),
                            crate::engine::memory_graph::MemoryTier::Procedural => cluster_color(1),
                            crate::engine::memory_graph::MemoryTier::Semantic => cluster_color(0),
                        }
                    }
                    CortexColorAxis::Centrality => {
                        if s.centrality >= 0.65 { cluster_color(1) }
                        else if s.centrality >= 0.35 { cluster_color(2) }
                        else { cluster_color(3) }
                    }
                };
                let dimmed = cortex.isolated_cluster.is_some_and(|cl| cl != s.cluster);
                let is_sel = cortex.selected_star == Some(item.index);
                let is_hov = cortex.hovered_star == Some(item.index);
                let a = if dimmed { 28 } else { (depth_alpha * 238.0) as u8 };
                let base_sz = match cortex.size_axis {
                    CortexSizeAxis::Centrality => s.size,
                    CortexSizeAxis::Uniform => 3.4,
                };
                let r = (base_sz * item.scale * 0.72 * cortex.node_scale + s.flash * 4.0).clamp(1.6, 14.0);
                let glow = cortex.glow_strength.clamp(0.0, 2.0);
                if glow > 0.05 && !dimmed && (s.flash > 0.05 || is_sel || is_hov || s.centrality > 0.48) {
                    let ga = if is_sel { 0.38 } else if is_hov { 0.28 } else { 0.16 * s.centrality };
                    painter.circle_filled(pos, r * (2.3 + 0.55 * glow), c.gamma_multiply((ga * glow).clamp(0.0, 0.55)));
                }
                if is_sel {
                    painter.circle_stroke(pos, r + 4.5, Stroke::new(1.2_f32, c.gamma_multiply(0.85)));
                }
                painter.circle_filled(pos, r, c.gamma_multiply(a as f32 / 255.0));
                painter.circle_filled(pos, (r * 0.44).max(1.0), text_primary().gamma_multiply(a as f32 / 255.0));
                if cortex.show_labels && ((item.scale > 1.08 && !dimmed) || is_sel || is_hov) {
                    painter.text(
                        pos + vec2(r + 5.0, 0.0),
                        Align2::LEFT_CENTER,
                        &s.title,
                        FontId::proportional(if is_sel { 12.0 } else { 11.0 }),
                        text_primary().gamma_multiply(a as f32 / 255.0),
                    );
                }
            } else {
                let d = &cortex.dust[item.index];
                let c = cluster_color(cortex.clusters[d.cluster].color_idx);
                let dimmed = cortex.isolated_cluster.is_some_and(|cl| cl != d.cluster);
                let a = if dimmed { 14 } else { (depth_alpha * 115.0) as u8 };
                let r = (d.size * item.scale * 0.50).clamp(0.8, 3.0);
                painter.circle_filled(pos, r, srgba(c.r(), c.g(), c.b(), a));
            }
        }
    }

    if let Some(si) = fly_star_idx {
        app.knowledge3.cortex.fly_to_star(si, reduced);
    }

    // Top overlay bar: Galaxy filter pills + Spotlight + Reset + Record + Mode toggle
    let overlay_rect = Rect::from_min_size(
        canvas_rect.min + vec2(12.0, 10.0),
        vec2((canvas_rect.width() - 24.0).max(200.0), 34.0),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(overlay_rect), |ui| {
        ui.horizontal_wrapped(|ui| {
            let all_active = app.knowledge3.cortex.isolated_cluster.is_none();
            if super::widgets::tool_chip(ui, "All Spaces", all_active).clicked() {
                app.knowledge3.cortex.isolated_cluster = None;
            }
            for ci in 0..app.knowledge3.cortex.clusters.len().min(6) {
                let label = format!("{} ({})", app.knowledge3.cortex.clusters[ci].name, app.knowledge3.cortex.clusters[ci].note_count);
                let sel = app.knowledge3.cortex.isolated_cluster == Some(ci);
                if super::widgets::tool_chip(ui, &label, sel).clicked() {
                    app.knowledge3.cortex.isolated_cluster = if sel { None } else { Some(ci) };
                }
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let next_mode = if app.knowledge3.cortex.mode == CortexViewMode::Universe {
                    CortexViewMode::Brain
                } else {
                    CortexViewMode::Universe
                };
                let mode_lbl = if next_mode == CortexViewMode::Brain {
                    "Brain"
                } else {
                    "Universe"
                };
                if super::widgets::tool_chip(ui, "Controls", app.knowledge3.cortex.show_controls).clicked() {
                    app.knowledge3.cortex.show_controls = !app.knowledge3.cortex.show_controls;
                }
                if super::widgets::tool_chip(ui, mode_lbl, false).clicked() {
                    app.knowledge3.cortex.set_mode(next_mode, reduced);
                }
                if super::nsm::button(ui, "cortex_record_btn", Some(super::icons::IconKind::Record), "Record", super::nsm::ButtonVariant::Secondary, 24.0).clicked() {
                    app.knowledge3.cortex.record.open = !app.knowledge3.cortex.record.open;
                }
                if super::widgets::tool_chip(ui, "Spotlight", false).clicked() {
                    app.knowledge3.cortex.spotlight_open = !app.knowledge3.cortex.spotlight_open;
                    app.knowledge3.cortex.spotlight_cursor = 0;
                }
                if super::widgets::tool_chip(ui, "Reset", false).clicked() {
                    app.knowledge3.cortex.isolated_cluster = None;
                    app.knowledge3.cortex.selected_star = None;
                    app.knowledge3.cortex.target_camera = None;
                    app.knowledge3.cortex.grow_t = 1.0;
                    app.knowledge3.cortex.timelapse_playing = false;
                    app.knowledge3.cortex.auto_rotate = true;
                    app.knowledge3.cortex.set_formation(CortexFormation::Galaxy, reduced);
                }
            });
        });
    });

    let clean_id = egui::Id::new("cortex_clean_view");
    let mut clean_view = ui.ctx().data(|d| d.get_temp::<bool>(clean_id)).unwrap_or(false);
    if !ui.ctx().wants_keyboard_input() {
        ui.ctx().input(|i| {
            if i.key_pressed(egui::Key::Space) {
                let next = if app.knowledge3.cortex.formation == CortexFormation::Brain { CortexFormation::Galaxy } else { CortexFormation::Brain };
                app.knowledge3.cortex.set_formation(next, reduced);
            } else if i.key_pressed(egui::Key::C) {
                clean_view = !clean_view;
            } else if i.key_pressed(egui::Key::G) {
                if app.knowledge3.cortex.timelapse_playing {
                    app.knowledge3.cortex.timelapse_playing = false;
                } else {
                    if app.knowledge3.cortex.grow_t >= 0.99 { app.knowledge3.cortex.grow_t = 0.02; }
                    app.knowledge3.cortex.timelapse_playing = true;
                }
            } else if i.key_pressed(egui::Key::R) {
                app.knowledge3.cortex.record.open = !app.knowledge3.cortex.record.open;
            } else if i.key_pressed(egui::Key::Slash) {
                app.knowledge3.cortex.spotlight_open = true;
                app.knowledge3.cortex.spotlight_cursor = 0;
            }
        });
    }
    ui.ctx().data_mut(|d| d.insert_temp(clean_id, clean_view));

    if let Some(ci) = app.knowledge3.cortex.isolated_cluster
        && let Some(cl) = app.knowledge3.cortex.clusters.get(ci)
    {
        let bc_rect = Rect::from_min_size(canvas_rect.min + vec2(14.0, 48.0), vec2(260.0, 28.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bc_rect), |ui| {
            if super::widgets::tool_chip(ui, &format!("← Whole view · {} ({})", cl.name, cl.note_count), true).clicked() {
                app.knowledge3.cortex.isolated_cluster = None;
            }
        });
    }

    if app.knowledge3.cortex.show_controls && !clean_view {
        let ctrl_rect = Rect::from_min_size(
            canvas_rect.min + vec2(12.0, 50.0),
            vec2(244.0, (canvas_rect.height() - 168.0).clamp(240.0, 460.0)),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(ctrl_rect), |ui| {
            Frame::new()
                .fill(bg_panel())
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ScrollArea::vertical().id_salt("cortex_ctrl_scroll").show(ui, |ui| {
                        super::widgets::all_caps_label(ui, "FORM", 10.0, text_muted());
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                            for form in CortexFormation::FORMS {
                                if super::widgets::tool_chip(ui, form.label(), app.knowledge3.cortex.formation == form).clicked() {
                                    app.knowledge3.cortex.set_formation(form, reduced);
                                }
                            }
                        });
                        ui.add_space(6.0);
                        super::widgets::all_caps_label(ui, "ANSWERS", 10.0, text_muted());
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                            for form in CortexFormation::ANSWERS {
                                if super::widgets::tool_chip(ui, form.label(), app.knowledge3.cortex.formation == form).clicked() {
                                    app.knowledge3.cortex.set_formation(form, reduced);
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);
                        super::widgets::all_caps_label(ui, "AXES & VISUALS", 10.0, text_muted());
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Color").size(11.0).color(text_muted()));
                            for ax in CortexColorAxis::ALL {
                                if super::widgets::tool_chip(ui, ax.label(), app.knowledge3.cortex.color_axis == ax).clicked() {
                                    app.knowledge3.cortex.color_axis = ax;
                                }
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Size").size(11.0).color(text_muted()));
                            for ax in CortexSizeAxis::ALL {
                                if super::widgets::tool_chip(ui, ax.label(), app.knowledge3.cortex.size_axis == ax).clicked() {
                                    app.knowledge3.cortex.size_axis = ax;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut app.knowledge3.cortex.show_links, "Links");
                            ui.checkbox(&mut app.knowledge3.cortex.show_labels, "Labels");
                        });
                        ui.add(super::widgets::LiquidSlider::new(&mut app.knowledge3.cortex.node_scale, 0.5..=2.0).text("Scale"));
                        ui.add(super::widgets::LiquidSlider::new(&mut app.knowledge3.cortex.glow_strength, 0.0..=2.0).text("Glow"));
                        ui.add(super::widgets::LiquidSlider::new(&mut app.knowledge3.cortex.orbit_speed, 0.0..=2.5).text("Orbit"));
                        if !app.knowledge3.cortex.clusters.is_empty() {
                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);
                            super::widgets::all_caps_label(ui, "SPACES · NOTES", 10.0, text_muted());
                            ui.add_space(4.0);
                            for ci in 0..app.knowledge3.cortex.clusters.len().min(8) {
                                let name = app.knowledge3.cortex.clusters[ci].name.clone();
                                let count = app.knowledge3.cortex.clusters[ci].note_count;
                                let sel = app.knowledge3.cortex.isolated_cluster == Some(ci);
                                ui.horizontal(|ui| {
                                    if super::widgets::tool_chip(ui, &name, sel).clicked() {
                                        app.knowledge3.cortex.isolated_cluster = if sel { None } else { Some(ci) };
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(RichText::new(format!("{count}")).size(10.5).family(mono_family()).color(text_muted()));
                                    });
                                });
                            }
                        }
                    });
                });
        });
    }

    if !clean_view {
        let mm_rect = Rect::from_min_size(pos2(canvas_rect.left() + 14.0, canvas_rect.bottom() - 108.0), vec2(96.0, 92.0));
        painter.rect_filled(mm_rect, CornerRadius::same(8), bg_panel().gamma_multiply(0.92));
        painter.rect_stroke(mm_rect, CornerRadius::same(8), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
        for (i, scr) in app.knowledge3.cortex.star_screen.iter().enumerate() {
            if let Some([sx, sy, _, _]) = *scr {
                let u = ((sx - canvas_rect.left()) / canvas_rect.width().max(1.0)).clamp(0.05, 0.95);
                let v = ((sy - canvas_rect.top()) / canvas_rect.height().max(1.0)).clamp(0.05, 0.95);
                let col = app.knowledge3.cortex.stars.get(i).map_or(accent_color(), |s| cluster_color(app.knowledge3.cortex.clusters[s.cluster].color_idx));
                let r = if app.knowledge3.cortex.selected_star == Some(i) { 2.8 } else { 1.4 };
                painter.circle_filled(pos2(mm_rect.left() + u * mm_rect.width(), mm_rect.top() + v * mm_rect.height()), r, col);
            }
        }

        if app.knowledge3.cortex.timelapse_playing || app.knowledge3.cortex.grow_t < 0.999 {
            let pill_w = 408.0_f32.min((canvas_rect.width() - 240.0).max(220.0));
            let pill_r = Rect::from_center_size(pos2(canvas_rect.center().x, canvas_rect.bottom() - 28.0), vec2(pill_w, 36.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(pill_r), |ui| {
                Frame::new()
                    .fill(bg_panel())
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(12, 4))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let playing = app.knowledge3.cortex.timelapse_playing;
                            if super::icons::dark_icon_button(ui, if playing { super::icons::IconKind::Pause } else { super::icons::IconKind::Play }, false, "Play/Pause growth", 24.0).clicked() {
                                if !playing && app.knowledge3.cortex.grow_t >= 0.99 { app.knowledge3.cortex.grow_t = 0.02; }
                                app.knowledge3.cortex.timelapse_playing = !playing;
                            }
                            let month_idx = ((app.knowledge3.cortex.grow_t * 23.0).round() as usize).min(23);
                            let months = ["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"];
                            let yr = 2025 + month_idx / 12;
                            ui.label(RichText::new(format!("{} {yr}", months[month_idx % 12])).size(11.0).strong().color(text_primary()));
                            let visible_notes = ((app.knowledge3.cortex.stars.len() as f32) * app.knowledge3.cortex.grow_t).round() as usize;
                            ui.add(super::widgets::LiquidSlider::new(&mut app.knowledge3.cortex.grow_t, 0.02..=1.0).show_value(false).width((pill_w - 252.0).max(60.0)));
                            ui.label(RichText::new(format!("{visible_notes} notes")).size(10.5).family(mono_family()).color(text_secondary()));
                            let spd_lbl = if app.knowledge3.cortex.timelapse_speed > 1.5 { "2×" } else { "1×" };
                            if super::widgets::tool_chip(ui, spd_lbl, false).clicked() {
                                app.knowledge3.cortex.timelapse_speed = if app.knowledge3.cortex.timelapse_speed > 1.5 { 1.0 } else { 2.0 };
                            }
                            if super::icons::dark_icon_button(ui, super::icons::IconKind::Close, false, "Finish timelapse", 22.0).clicked() {
                                app.knowledge3.cortex.timelapse_playing = false;
                                app.knowledge3.cortex.grow_t = 1.0;
                            }
                        });
                    });
            });
        } else {
            let left_clip = Rect::from_min_max(
                pos2(canvas_rect.left() + 14.0, canvas_rect.bottom() - 32.0),
                pos2((canvas_rect.right() - 180.0).max(canvas_rect.left() + 60.0), canvas_rect.bottom() - 6.0),
            );
            painter.with_clip_rect(left_clip).text(
                pos2(left_clip.left(), canvas_rect.bottom() - 12.0),
                Align2::LEFT_BOTTOM,
                format!("Form: {}  ·  [Space] morph  ·  [G] watch it grow  ·  [R] record  ·  [C] clean  ·  [/] search", app.knowledge3.cortex.formation.label()),
                FontId::monospace(10.0),
                text_muted(),
            );
        }

        let (hist_x, hist_y, n_stars) = (canvas_rect.max.x - 102.0, canvas_rect.max.y - 30.0, app.knowledge3.cortex.stars.len().max(1));
        for b in 0..12 {
            let h = (4.0 + (((b * 7 + n_stars) % 9) as f32) * 1.8) * app.knowledge3.cortex.grow_t;
            painter.rect_filled(Rect::from_min_size(pos2(hist_x + b as f32 * 7.5, hist_y - h), vec2(4.5, h)), CornerRadius::same(4), accent_color().gamma_multiply(0.55));
        }
        painter.text(
            pos2(canvas_rect.max.x - 14.0, canvas_rect.max.y - 12.0),
            Align2::RIGHT_BOTTOM,
            format!("{} notes · {} links", app.knowledge3.cortex.stars.len(), app.knowledge3.cortex.links.len()),
            FontId::monospace(10.0),
            text_muted(),
        );
    }

    // Right-hand Connections / Backlinks Drawer when a star is selected
    if drawer_w > 0.0
        && let Some(si) = app.knowledge3.cortex.selected_star
        && let Some(star) = app.knowledge3.cortex.stars.get(si).cloned()
    {
        let drawer_rect = Rect::from_min_max(
            pos2(canvas_rect.max.x + 8.0, avail.min.y),
            avail.max,
        );
        let (outgoing, backlinks) = app.knowledge3.cortex.star_connections(si);
        ui.scope_builder(egui::UiBuilder::new().max_rect(drawer_rect), |ui| {
            Frame::new()
                .fill(bg_panel())
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let col = cluster_color(app.knowledge3.cortex.clusters[star.cluster].color_idx);
                        ui.label(RichText::new("●").color(col));
                        ui.label(RichText::new(&star.title).size(14.0).strong().color(text_primary()));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                app.knowledge3.cortex.selected_star = None;
                            }
                        });
                    });
                    ui.horizontal_wrapped(|ui| {
                        super::widgets::status_pill(ui, &app.knowledge3.cortex.clusters[star.cluster].name, cluster_color(app.knowledge3.cortex.clusters[star.cluster].color_idx));
                        super::widgets::status_pill(ui, &format!("Hub {:.0}%", star.centrality * 100.0), text_secondary());
                    });
                    let is_pinned = app.knowledge3.cortex.pinned_titles.iter().any(|p| p == &star.title);
                    ui.horizontal(|ui| {
                        if super::widgets::tool_chip(ui, if is_pinned { "Pinned" } else { "Pin" }, is_pinned).clicked() {
                            if is_pinned {
                                app.knowledge3.cortex.pinned_titles.retain(|p| p != &star.title);
                            } else {
                                app.knowledge3.cortex.pinned_titles.push(star.title.clone());
                            }
                        }
                    });
                    if let Some(nb_id) = star.notebook_id
                        && let Some(open_doc) = app.open_docs.iter().find(|d| d.notebook.id == nb_id)
                    {
                        let body_trimmed = open_doc.notebook.flow_text.trim();
                        let mut tags_shown = 0usize;
                        ui.horizontal_wrapped(|ui| {
                            for tok in body_trimmed.split_whitespace() {
                                if tok.starts_with('#') && tok.len() >= 2 && tok.len() <= 24 && !tok.starts_with("##") {
                                    let clean = tok.trim_end_matches(|c: char| matches!(c, ',' | '.' | ';' | ':'));
                                    super::widgets::status_pill(ui, clean, text_muted());
                                    tags_shown += 1;
                                    if tags_shown >= 5 { break; }
                                }
                            }
                        });
                        let snippet = crate::engine::memory_graph::safe_utf8_prefix(body_trimmed, 240);
                        if !snippet.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(snippet).size(11.5).color(text_secondary()));
                        }
                    }
                    if let Some((hub_idx, _)) = app.knowledge3.cortex.stars.iter().enumerate().filter(|&(i, _)| i != si).max_by(|a, b| a.1.centrality.total_cmp(&b.1.centrality))
                        && let Some(hops) = app.knowledge3.cortex.shortest_bridge(si, hub_idx)
                        && hops.len() >= 2
                    {
                        let trail: String = hops.iter().filter_map(|&idx| app.knowledge3.cortex.stars.get(idx).map(|s| s.title.as_str())).collect::<Vec<_>>().join(" → ");
                        ui.add_space(4.0);
                        ui.label(RichText::new(format!("Bridge ({} hops): {trail}", hops.len() - 1)).size(10.5).color(text_muted()));
                    }
                    ui.add_space(6.0);
                    if let Some(nb_id) = star.notebook_id
                        && super::nsm::button(ui, "cortex_open_note_cta", Some(super::icons::IconKind::Page), "Open in NoteSys", super::nsm::ButtonVariant::Primary, 30.0).clicked()
                    {
                        open_nb_id = Some(nb_id);
                    }
                    ui.add_space(6.0);
                    ui.separator();
                    ScrollArea::vertical().show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("BACKLINKS ({})", backlinks.len()))
                                .size(10.5)
                                .strong()
                                .color(text_muted()),
                        );
                        for bi in backlinks {
                            if let Some(bs) = app.knowledge3.cortex.stars.get(bi)
                                && ui
                                    .selectable_label(false, RichText::new(format!("← {}", bs.title)).size(12.0))
                                    .clicked()
                            {
                                app.knowledge3.cortex.fly_to_star(bi, reduced);
                            }
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(format!("OUTGOING ({})", outgoing.len()))
                                .size(10.5)
                                .strong()
                                .color(text_muted()),
                        );
                        for oi in outgoing {
                            if let Some(os) = app.knowledge3.cortex.stars.get(oi)
                                && ui
                                    .selectable_label(false, RichText::new(format!("→ {}", os.title)).size(12.0))
                                    .clicked()
                            {
                                app.knowledge3.cortex.fly_to_star(oi, reduced);
                            }
                        }
                    });
                });
        });
    }

    if let Some(nb_id) = open_nb_id {
        app.open_notebook_by_id(nb_id, None);
    }

    // Floating Spotlight Search Modal
    if app.knowledge3.cortex.spotlight_open {
        show_spotlight_modal(ui, app, canvas_rect, reduced);
    }

    if app.knowledge3.cortex.record.open {
        show_record_studio_modal(ui, app);
    }
}

fn show_spotlight_modal(ui: &mut Ui, app: &mut NoteSysApp, canvas_rect: Rect, reduced: bool) {
    let q = app.knowledge3.cortex.spotlight_query.clone();
    let matches = app.knowledge3.cortex.spotlight_matches(&q, 12);
    if !matches.is_empty() {
        app.knowledge3.cortex.spotlight_cursor =
            app.knowledge3.cortex.spotlight_cursor.min(matches.len() - 1);
    } else {
        app.knowledge3.cortex.spotlight_cursor = 0;
    }

    let (up, down, enter, esc) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::ArrowDown),
            i.key_pressed(egui::Key::Enter),
            i.key_pressed(egui::Key::Escape),
        )
    });
    if esc {
        app.knowledge3.cortex.spotlight_open = false;
        return;
    }
    if up && !matches.is_empty() {
        app.knowledge3.cortex.spotlight_cursor =
            app.knowledge3.cortex.spotlight_cursor.saturating_sub(1);
    }
    if down && !matches.is_empty() {
        app.knowledge3.cortex.spotlight_cursor =
            (app.knowledge3.cortex.spotlight_cursor + 1).min(matches.len() - 1);
    }
    if enter && let Some(&si) = matches.get(app.knowledge3.cortex.spotlight_cursor) {
        app.knowledge3.cortex.fly_to_star(si, reduced);
        app.knowledge3.cortex.spotlight_open = false;
        return;
    }

    let modal_w = 420.0_f32.min(canvas_rect.width() - 32.0);
    let modal_pos = pos2(canvas_rect.center().x - modal_w * 0.5, canvas_rect.min.y + 56.0);
    egui::Area::new(egui::Id::new("knowledge3_spotlight"))
        .fixed_pos(modal_pos)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(bg_popover())
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .shadow(egui::Shadow {
                    offset: [0, 10],
                    blur: 24,
                    spread: 0,
                    color: srgba(0, 0, 0, 90),
                })
                .show(ui, |ui| {
                    ui.set_width(modal_w);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut app.knowledge3.cortex.spotlight_query)
                            .hint_text("Search notes in Universe (↑↓ move · Enter fly · Esc close)")
                            .desired_width(modal_w - 8.0),
                    );
                    resp.request_focus();
                    ui.add_space(6.0);
                    for (row, &si) in matches.iter().enumerate() {
                        let star = &app.knowledge3.cortex.stars[si];
                        let cluster = &app.knowledge3.cortex.clusters[star.cluster];
                        let col = cluster_color(cluster.color_idx);
                        let sel = row == app.knowledge3.cortex.spotlight_cursor;
                        let clicked = ui
                            .horizontal(|ui| {
                                ui.label(RichText::new("●").color(col));
                                let r = ui.selectable_label(
                                    sel,
                                    RichText::new(&star.title).size(12.5).color(text_primary()),
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(&cluster.name).size(11.0).color(text_muted()));
                                });
                                r.clicked()
                            })
                            .inner;
                        if clicked {
                            app.knowledge3.cortex.fly_to_star(si, reduced);
                            app.knowledge3.cortex.spotlight_open = false;
                            break;
                        }
                    }
                    if matches.is_empty() {
                        ui.label(RichText::new("No matching stars.").size(11.5).color(text_muted()));
                    }
                });
        });
}

fn show_record_studio_modal(ui: &mut Ui, app: &mut NoteSysApp) {
    let mut close = false;
    let mut do_export = false;
    let screen = ui.ctx().screen_rect();
    egui::Area::new(egui::Id::new("knowledge3_record_studio"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            Frame::new()
                .fill(bg_popover())
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .shadow(egui::Shadow {
                    offset: [0, 12],
                    blur: 28,
                    spread: 0,
                    color: srgba(0, 0, 0, 96),
                })
                .show(ui, |ui| {
                    ui.set_width((screen.width() - 48.0).min(540.0));
                    let rec = &mut app.knowledge3.cortex.record;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("RECORD").size(10.5).strong().color(text_muted()));
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.label(RichText::new("Make it move.").size(22.0).strong().color(text_primary()));
                    ui.label(
                        RichText::new("Rendered frame by frame at full quality — ready to post.")
                            .size(12.0)
                            .color(text_muted()),
                    );
                    ui.add_space(10.0);

                    ui.label(RichText::new("FORMAT").size(10.5).strong().color(text_muted()));
                    ui.horizontal(|ui| {
                        for fmt in [AspectFormat::Vertical9x16, AspectFormat::Square1x1, AspectFormat::Wide16x9] {
                            let sel = rec.format == fmt;
                            if ui
                                .selectable_label(sel, RichText::new(format!("{} · {}", fmt.label(), fmt.sub())).size(12.0))
                                .clicked()
                            {
                                rec.format = fmt;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    ui.label(RichText::new("SCENE").size(10.5).strong().color(text_muted()));
                    ui.horizontal_wrapped(|ui| {
                        for sc in RecordScene::ALL {
                            let sel = rec.scene == *sc;
                            if ui
                                .selectable_label(sel, RichText::new(sc.label()).size(12.0))
                                .on_hover_text(sc.sub())
                                .clicked()
                            {
                                rec.scene = *sc;
                                rec.progress = 0.0;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    ui.label(RichText::new("LENGTH").size(10.5).strong().color(text_muted()));
                    ui.horizontal(|ui| {
                        for sec in [8u8, 12, 20, 30] {
                            if ui
                                .selectable_label(rec.seconds == sec, RichText::new(format!("{sec} s")).size(12.0))
                                .clicked()
                            {
                                rec.seconds = sec;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    ui.label(RichText::new("CAPTION").size(10.5).strong().color(text_muted()));
                    ui.text_edit_singleline(&mut rec.caption);
                    if let Some(msg) = &rec.last_export_msg {
                        ui.add_space(4.0);
                        ui.label(RichText::new(msg).size(11.0).color(accent_color()));
                    }
                    ui.add_space(10.0);

                    let (w, h) = rec.format.dims();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{w} × {h} · 60 fps · PNG/MP4"))
                                .size(11.0)
                                .color(text_muted()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            if ui.button(RichText::new("Export PNG/MP4").size(12.0)).clicked() {
                                do_export = true;
                            }
                            let lbl = if rec.playing { "Pause preview" } else { "Preview" };
                            if ui.button(RichText::new(lbl).size(12.0)).clicked() {
                                rec.playing = !rec.playing;
                                rec.progress = 0.0;
                            }
                        });
                    });
                });
        });

    if do_export {
        let base = dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("NoteSys")
            .join("exports")
            .join(format!("cortex_{}", chrono::Local::now().format("%Y%m%d_%H%M%S")));
        match app.knowledge3.cortex.export_record_sequence(&base, 24, 2) {
            Ok(res) => {
                let msg = if let Some(mp4) = res.mp4_path {
                    format!("Exported {} frames + MP4: {}", res.frame_count, mp4.display())
                } else {
                    format!("Exported {} PNG frames to {}", res.frame_count, res.output_dir.display())
                };
                app.knowledge3.cortex.record.last_export_dir = Some(res.output_dir);
                app.knowledge3.cortex.record.last_export_msg = Some(msg);
            }
            Err(err) => {
                app.knowledge3.cortex.record.last_export_msg = Some(format!("Export failed: {err}"));
            }
        }
    }
    if close {
        app.knowledge3.cortex.record.open = false;
        app.knowledge3.cortex.record.playing = false;
    }
}

// ================================================================================================
// 2. AstroCortex Daily Journal & Mood Analytics
// ================================================================================================

pub fn show_journal_panel(ui: &mut Ui, app: &mut NoteSysApp) {
    app.knowledge3.ensure_loaded();
    let mut dirty = false;

    let (quote, author) = app.knowledge3.journal.daily_quote();
    let streak = app.knowledge3.journal.streak_days();
    let entries_count = app.knowledge3.journal.entries.len();
    let moods = app.knowledge3.journal.last_30_moods();
    let most_felt = app.knowledge3.journal.most_felt();
    let week_ago = app.knowledge3.journal.one_week_ago().cloned();
    let active_date = app.knowledge3.journal.active_date.clone();

    let use_two_cols = ui.available_width() >= 560.0;
    ui.columns(if use_two_cols { 2 } else { 1 }, |cols| {
        cols[0].vertical(|ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&active_date).size(12.0).color(text_muted()));
                if ui.small_button("◀").clicked() {
                    app.knowledge3.journal.shift_day(-1);
                }
                if ui.small_button("Today").clicked() {
                    app.knowledge3.journal.select_today();
                }
                if ui.small_button("▶").clicked() {
                    app.knowledge3.journal.shift_day(1);
                }
            });
            ui.label(RichText::new("Daily Reflection").size(22.0).strong().color(text_primary()));
            ui.label(RichText::new(format!("“{quote}” — {author}")).italics().size(12.0).color(text_muted()));
            ui.add_space(6.0);

            let mut period_idx = usize::from(app.knowledge3.journal.active_period == JournalPeriod::Evening);
            if super::nsm::tabs(
                ui,
                egui::Id::new("knowledge3_journal_period"),
                &mut period_idx,
                &["Morning", "Evening"],
            ) {
                app.knowledge3.journal.active_period = if period_idx == 0 {
                    JournalPeriod::Morning
                } else {
                    JournalPeriod::Evening
                };
            }
            ui.add_space(8.0);

            let entry = app.knowledge3.journal.current_or_insert_mut();
            let mood_label = if entry.mood < 0.30 {
                "Heavy day"
            } else if entry.mood < 0.65 {
                "Steady"
            } else {
                "Bright day"
            };
            Frame::new()
                .fill(bg_panel())
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (ring_rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                        let c = ring_rect.center();
                        ui.painter().circle_stroke(c, 22.0_f32, Stroke::new(2.0_f32, border_subtle()));
                        let ring_col = if entry.mood > 0.65 {
                            cluster_color(0)
                        } else if entry.mood < 0.35 {
                            cluster_color(2)
                        } else {
                            accent_color()
                        };
                        ui.painter().circle_filled(c, 6.0 + entry.mood * 10.0, ring_col);
                        ui.vertical(|ui| {
                            ui.label(RichText::new("How do you feel right now?").size(11.5).color(text_muted()));
                            ui.label(RichText::new(mood_label).size(16.0).strong().color(text_primary()));
                            let slider_w = (ui.available_width() - 16.0).clamp(90.0, 140.0);
                            if ui.add(super::widgets::LiquidSlider::new(&mut entry.mood, 0.0..=1.0).show_value(false).width(slider_w)).changed() {
                                dirty = true;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new("What describes this feeling best?").size(12.0).strong());
                    ui.horizontal_wrapped(|ui| {
                        for em in JOURNAL_EMOTIONS {
                            let has = entry.emotions.iter().any(|x| x == em);
                            if ui.selectable_label(has, RichText::new(*em).size(11.5)).clicked() {
                                if has {
                                    entry.emotions.retain(|x| x != em);
                                } else {
                                    entry.emotions.push((*em).to_owned());
                                }
                                dirty = true;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(RichText::new("What has the biggest impact on you?").size(12.0).strong());
                    ui.horizontal_wrapped(|ui| {
                        for imp in JOURNAL_IMPACTS {
                            let has = entry.impacts.iter().any(|x| x == imp);
                            if ui.selectable_label(has, RichText::new(*imp).size(11.5)).clicked() {
                                if has {
                                    entry.impacts.retain(|x| x != imp);
                                } else {
                                    entry.impacts.push((*imp).to_owned());
                                }
                                dirty = true;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    if ui
                        .add(
                            egui::TextEdit::multiline(&mut entry.note)
                                .desired_rows(4)
                                .hint_text("Capture today's thought or gratitude…")
                                .desired_width(f32::INFINITY),
                        )
                        .changed()
                    {
                        dirty = true;
                    }
                });
        });

        cols[1].vertical(|ui| {
            Frame::new()
                .fill(bg_panel())
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ui.label(RichText::new("Streak").size(11.5).color(text_muted()));
                    ui.label(RichText::new(format!("{streak} days")).size(24.0).strong().color(text_primary()));
                    ui.label(RichText::new(format!("{entries_count} total check-ins")).size(11.0).color(text_muted()));
                    ui.add_space(10.0);

                    ui.label(RichText::new("Mood · last 30 check-ins").size(11.5).color(text_muted()));
                    let (spark_rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 70.0), Sense::hover());
                    let p = ui.painter_at(spark_rect);
                    p.line_segment(
                        [pos2(spark_rect.min.x, spark_rect.center().y), pos2(spark_rect.max.x, spark_rect.center().y)],
                        Stroke::new(1.0_f32, border_subtle()),
                    );
                    if moods.len() >= 2 {
                        let pts: Vec<Pos2> = moods
                            .iter()
                            .enumerate()
                            .map(|(i, m)| {
                                let x = spark_rect.min.x + (i as f32 / (moods.len() - 1) as f32) * spark_rect.width();
                                let y = spark_rect.max.y - 8.0 - m * (spark_rect.height() - 16.0);
                                pos2(x, y)
                            })
                            .collect();
                        for w in pts.windows(2) {
                            p.line_segment([w[0], w[1]], Stroke::new(1.8_f32, accent_color()));
                        }
                        for pt in pts {
                            p.circle_filled(pt, 3.0, accent_color());
                        }
                    }

                    ui.add_space(10.0);
                    ui.label(RichText::new("Most felt").size(11.5).color(text_muted()));
                    for (em, cnt) in most_felt {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(em).size(12.0).color(text_primary()));
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.label(RichText::new(format!("{cnt}×")).size(11.0).color(text_muted()));
                            });
                        });
                    }

                    if let Some(prev) = week_ago {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.label(RichText::new("One week ago").size(11.5).color(text_muted()));
                        ui.label(RichText::new(&prev.date).size(12.5).strong().color(text_primary()));
                        let snippet = if prev.note.is_empty() {
                            prev.emotions.join(" · ")
                        } else {
                            prev.note.clone()
                        };
                        ui.label(RichText::new(snippet).size(11.5).color(text_muted()));
                    }
                });
        });
    });

    if dirty {
        app.knowledge3.mark_dirty();
    }
    app.knowledge3.save_if_dirty();
}

// ================================================================================================
// 3. AFFiNE BlockSuite Dual Page / Edgeless Canvas + Frames + Connectors + Brush + Mindmap
// ================================================================================================

thread_local! {
    static ACTIVE_STROKE: RefCell<Option<Vec<[f32; 2]>>> = const { RefCell::new(None) };
}

fn block_rect(b: &crate::engine::knowledge3::EdgelessBlock) -> Rect {
    Rect::from_min_size(pos2(b.x, b.y), vec2(b.w, b.h))
}

pub fn show_edgeless_panel(ui: &mut Ui, app: &mut NoteSysApp) {
    app.knowledge3.ensure_loaded();
    let reduced = super::motion::reduced(ui.ctx());
    let dt = ui.input(|i| i.stable_dt);
    let mut dirty = false;

    if app.knowledge3.edgeless.step_camera(dt, reduced) {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }

    // Keyboard shortcuts: Ctrl+Z / Ctrl+Y, Delete selected
    if !ui.ctx().wants_keyboard_input() {
        let (undo, redo, del) = ui.input(|i| {
            (
                (i.modifiers.ctrl || i.modifiers.mac_cmd) && !i.modifiers.shift && i.key_pressed(egui::Key::Z),
                (i.modifiers.ctrl || i.modifiers.mac_cmd) && (i.key_pressed(egui::Key::Y) || (i.modifiers.shift && i.key_pressed(egui::Key::Z))),
                i.key_pressed(egui::Key::Delete),
            )
        });
        if undo && app.knowledge3.edgeless.undo() {
            dirty = true;
        }
        if redo && app.knowledge3.edgeless.redo() {
            dirty = true;
        }
        if del && !app.knowledge3.edgeless.selected_ids.is_empty() {
            app.knowledge3.edgeless.push_undo();
            let sel = app.knowledge3.edgeless.selected_ids.clone();
            app.knowledge3.edgeless.blocks.retain(|b| !sel.contains(&b.id));
            app.knowledge3.edgeless.connectors.retain(|c| !sel.contains(&c.from_id) && !sel.contains(&c.to_id));
            app.knowledge3.edgeless.selected_ids.clear();
            dirty = true;
        }
    }

    let ws = &mut app.knowledge3.edgeless;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Spatial Canvas").size(15.0).strong().color(text_primary()));
        ui.separator();
        if ui.selectable_label(ws.mode == EdgelessViewMode::Page, "Page").clicked() {
            ws.mode = EdgelessViewMode::Page;
        }
        if ui.selectable_label(ws.mode == EdgelessViewMode::Edgeless, "Edgeless").clicked() {
            ws.mode = EdgelessViewMode::Edgeless;
        }
        ui.separator();
        if ui.button("Undo").clicked() && ws.undo() {
            dirty = true;
        }
        if ui.button("Redo").clicked() && ws.redo() {
            dirty = true;
        }
        ui.checkbox(&mut ws.snap_to_grid, "Snap");
        if ws.mode == EdgelessViewMode::Edgeless {
            ui.separator();
            if ui.small_button("−").clicked() {
                ws.zoom = (ws.zoom * 0.85).clamp(0.25, 3.0);
            }
            ui.label(RichText::new(format!("{:.0}%", ws.zoom * 100.0)).size(11.5).color(text_muted()));
            if ui.small_button("+").clicked() {
                ws.zoom = (ws.zoom * 1.15).clamp(0.25, 3.0);
            }
            if ui.small_button("Present").clicked() {
                let sz = ui.available_size();
                if ws.present_frame_idx.is_some() {
                    ws.present_frame_idx = None;
                } else {
                    ws.present_step(0, [sz.x.max(400.0), sz.y.max(300.0)]);
                }
            }
        }
    });
    ui.add_space(4.0);

    if ws.mode == EdgelessViewMode::Page {
        ScrollArea::vertical().show(ui, |ui| {
            for b in &mut ws.blocks {
                if !b.show_in_page {
                    continue;
                }
                Frame::new()
                    .fill(bg_panel())
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(b.kind.label()).size(10.5).color(cluster_color(b.color_idx)));
                            if ui.text_edit_singleline(&mut b.title).changed() {
                                dirty = true;
                            }
                        });
                        if ui.add(egui::TextEdit::multiline(&mut b.body).desired_rows(2).desired_width(f32::INFINITY)).changed() {
                            dirty = true;
                        }
                        if !b.checklist.is_empty() {
                            for (text, done) in &mut b.checklist {
                                if ui.checkbox(done, text.as_str()).changed() {
                                    dirty = true;
                                }
                            }
                        }
                    });
                ui.add_space(6.0);
            }
        });
        if dirty {
            app.knowledge3.mark_dirty();
        }
        app.knowledge3.save_if_dirty();
        return;
    }

    // Mindmap quick controls when Mindmap tool or node selected
    if ws.tool == EdgelessTool::Mindmap || ws.selected_mindmap_id.is_some() {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Mindmap:").size(11.0).color(text_muted()));
            for (lay, lbl) in [
                (MindmapLayout::Right, "Right"),
                (MindmapLayout::Left, "Left"),
                (MindmapLayout::Balance, "Balanced"),
            ] {
                if ui.selectable_label(ws.mindmap_layout == lay, lbl).clicked() {
                    ws.mindmap_layout = lay;
                    ws.layout_mindmap();
                    dirty = true;
                }
            }
            let sel_mm = ws.selected_mindmap_id.or_else(|| ws.mindmap.first().map(|n| n.id));
            if let Some(nid) = sel_mm {
                if ui.small_button("+ Child").clicked() {
                    ws.add_mindmap_child(nid, "Branch".into());
                    dirty = true;
                }
                if ui.small_button("+ Sibling").clicked() {
                    ws.add_mindmap_sibling(nid, "Sibling".into());
                    dirty = true;
                }
                if ui.small_button("Collapse").clicked() {
                    ws.toggle_mindmap_collapse(nid);
                    ws.layout_mindmap();
                    dirty = true;
                }
                if ui.small_button("Del Node").clicked() {
                    ws.delete_mindmap_subtree(nid);
                    dirty = true;
                }
            }
        });
    }

    let canvas_rect = ui.available_rect_before_wrap();
    let canvas_resp = ui.allocate_rect(canvas_rect, Sense::click_and_drag());
    if ws.pan[0] < 24.0 && ws.pan[1] == 0.0 && ws.blocks.iter().any(|b| b.x < 16.0) { ws.pan[0] = 36.0; }
    ui.set_clip_rect(ui.clip_rect().intersect(canvas_rect));
    let z = ws.zoom;
    let to_screen = |wx: f32, wy: f32, pan: [f32; 2], zoom: f32| -> Pos2 {
        pos2(canvas_rect.min.x + pan[0] + wx * zoom, canvas_rect.min.y + pan[1] + wy * zoom)
    };
    let to_world = |sp: Pos2, pan: [f32; 2], zoom: f32| -> [f32; 2] {
        [(sp.x - canvas_rect.min.x - pan[0]) / zoom, (sp.y - canvas_rect.min.y - pan[1]) / zoom]
    };

    // Wheel zoom toward cursor
    if canvas_resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1
            && let Some(pt) = ui.ctx().pointer_latest_pos()
        {
            let factor = if scroll > 0.0 { 1.08 } else { 0.92 };
            ws.zoom_at(factor, [pt.x, pt.y], [canvas_rect.min.x, canvas_rect.min.y]);
        }
    }

    // Tool interactions on canvas
    match ws.tool {
        EdgelessTool::Brush | EdgelessTool::Highlighter => {
            if canvas_resp.drag_started()
                && let Some(pt) = ui.ctx().pointer_latest_pos()
            {
                let w = to_world(pt, ws.pan, ws.zoom);
                ACTIVE_STROKE.with(|s| *s.borrow_mut() = Some(vec![w]));
            }
            if canvas_resp.dragged()
                && let Some(pt) = ui.ctx().pointer_latest_pos()
            {
                let w = to_world(pt, ws.pan, ws.zoom);
                ACTIVE_STROKE.with(|s| {
                    if let Some(pts) = &mut *s.borrow_mut() {
                        pts.push(w);
                    }
                });
            }
            if canvas_resp.drag_stopped() {
                ACTIVE_STROKE.with(|s| {
                    if let Some(pts) = s.borrow_mut().take()
                        && pts.len() >= 2
                    {
                        ws.push_undo();
                        let id = ws.next_id;
                        ws.next_id += 1;
                        let hi = ws.tool == EdgelessTool::Highlighter;
                        ws.strokes.push(EdgelessStroke {
                            id,
                            points: pts,
                            width: if hi { 14.0 } else { 2.8 },
                            color_idx: if hi { 4 } else { 0 },
                            highlighter: hi,
                        });
                        dirty = true;
                    }
                });
            }
        }
        EdgelessTool::Note | EdgelessTool::Sticky | EdgelessTool::Shape | EdgelessTool::Frame => {
            if canvas_resp.clicked()
                && let Some(pt) = canvas_resp.interact_pointer_pos()
            {
                let w = to_world(pt, ws.pan, ws.zoom);
                match ws.tool {
                    EdgelessTool::Note => {
                        ws.add_block_kind("Note".into(), "Write here…".into(), EdgelessBlockKind::Note, Some(w));
                    }
                    EdgelessTool::Sticky => {
                        ws.add_block_kind("Sticky".into(), "Quick idea".into(), EdgelessBlockKind::Sticky, Some(w));
                    }
                    EdgelessTool::Shape => {
                        let sk = ws.active_shape.unwrap_or(ShapeKind::RoundedRect);
                        ws.add_block_kind("Shape".into(), String::new(), EdgelessBlockKind::Shape(sk), Some(w));
                    }
                    EdgelessTool::Frame => {
                        ws.add_frame(format!("0{} · Frame", ws.frames.len() + 1), w[0], w[1]);
                    }
                    _ => {}
                }
                ws.tool = EdgelessTool::Select;
                dirty = true;
            }
        }
        _ => {
            if canvas_resp.dragged() {
                ws.pan[0] += canvas_resp.drag_delta().x;
                ws.pan[1] += canvas_resp.drag_delta().y;
            }
        }
    }

    let p = ui.painter_at(canvas_rect);
    p.rect_filled(canvas_rect, CornerRadius::same(12), bg_library_main());
    p.rect_stroke(canvas_rect, CornerRadius::same(12), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);

    // Dot grid
    let step = (28.0 * z).max(14.0);
    let ox = ws.pan[0].rem_euclid(step);
    let oy = ws.pan[1].rem_euclid(step);
    let mut gx = canvas_rect.min.x + ox;
    while gx < canvas_rect.max.x {
        let mut gy = canvas_rect.min.y + oy;
        while gy < canvas_rect.max.y {
            p.circle_filled(pos2(gx, gy), 1.0, border_subtle());
            gy += step;
        }
        gx += step;
    }

    // Frames (drag moves frame + child blocks!)
    let mut frame_drag: Option<(u64, f32, f32)> = None;
    for (idx, fr) in ws.frames.iter().enumerate() {
        let min = to_screen(fr.x, fr.y, ws.pan, z);
        let r = Rect::from_min_size(min, vec2(fr.w * z, fr.h * z));
        let col = cluster_color(fr.color_idx);
        let active_slide = ws.present_frame_idx == Some(idx);
        p.rect_filled(r, CornerRadius::same(12), srgba(col.r(), col.g(), col.b(), 14));
        p.rect_stroke(
            r,
            CornerRadius::same(12),
            Stroke::new(if active_slide { 2.2_f32 } else { 1.2_f32 }, srgba(col.r(), col.g(), col.b(), 160)),
            egui::StrokeKind::Inside,
        );
        p.text(
            r.min + vec2(12.0, 10.0),
            Align2::LEFT_TOP,
            &fr.title,
            FontId::proportional((12.0 * z).clamp(9.0, 16.0)),
            text_muted(),
        );
        let hdr = Rect::from_min_size(r.min, vec2(r.width(), (28.0 * z).max(20.0)));
        let hr = ui.interact(hdr, ui.id().with(("k3_frame", fr.id)), Sense::drag());
        if hr.dragged() {
            let d = hr.drag_delta();
            frame_drag = Some((fr.id, d.x / z, d.y / z));
        }
    }
    if let Some((fid, dx, dy)) = frame_drag {
        ws.move_frame_with_children(fid, dx, dy);
        dirty = true;
    }

    // Connectors
    for conn in &ws.connectors {
        let (Some(a), Some(b)) = (
            ws.blocks.iter().find(|x| x.id == conn.from_id),
            ws.blocks.iter().find(|x| x.id == conn.to_id),
        ) else {
            continue;
        };
        let ca = to_screen(a.x + a.w * 0.5, a.y + a.h * 0.5, ws.pan, z);
        let cb = to_screen(b.x + b.w * 0.5, b.y + b.h * 0.5, ws.pan, z);
        let col = cluster_color(conn.color_idx);
        let stroke = Stroke::new(1.8 * z.clamp(0.7, 1.4), col);
        match conn.style {
            ConnectorStyle::Straight => { p.line_segment([ca, cb], stroke); }
            ConnectorStyle::Orthogonal => {
                let mid_x = (ca.x + cb.x) * 0.5;
                p.line_segment([ca, pos2(mid_x, ca.y)], stroke);
                p.line_segment([pos2(mid_x, ca.y), pos2(mid_x, cb.y)], stroke);
                p.line_segment([pos2(mid_x, cb.y), cb], stroke);
            }
            ConnectorStyle::Curved => {
                let dx = (cb.x - ca.x).abs() * 0.45 + 30.0;
                p.add(egui::epaint::CubicBezierShape::from_points_stroke(
                    [ca, pos2(ca.x + dx, ca.y), pos2(cb.x - dx, cb.y), cb],
                    false,
                    Color32::TRANSPARENT,
                    stroke,
                ));
            }
        }
        if conn.arrow_end {
            let dir = (cb - ca).normalized();
            let perp = vec2(-dir.y, dir.x);
            p.line_segment([cb, cb - dir * 9.0 + perp * 4.5], stroke);
            p.line_segment([cb, cb - dir * 9.0 - perp * 4.5], stroke);
        }
        if !conn.label.is_empty() {
            p.text(
                ca.lerp(cb, 0.5),
                Align2::CENTER_BOTTOM,
                &conn.label,
                FontId::proportional(10.5),
                text_muted(),
            );
        }
    }

    // Freehand Brush & Highlighter strokes
    for st in &ws.strokes {
        let col = cluster_color(st.color_idx);
        let c = srgba(col.r(), col.g(), col.b(), if st.highlighter { 86 } else { 225 });
        let pts: Vec<Pos2> = st.points.iter().map(|pt| to_screen(pt[0], pt[1], ws.pan, z)).collect();
        if pts.len() >= 2 {
            p.add(egui::Shape::line(pts, Stroke::new(st.width * z, c)));
        }
    }
    ACTIVE_STROKE.with(|s| {
        if let Some(raw) = &*s.borrow() && raw.len() >= 2 {
            let pts: Vec<Pos2> = raw.iter().map(|pt| to_screen(pt[0], pt[1], ws.pan, z)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(3.0 * z, accent_color())));
        }
    });

    // Mindmap edges & interactive nodes
    for node in &ws.mindmap {
        if !ws.is_mindmap_node_visible(node.id) {
            continue;
        }
        if let Some(pid) = node.parent
            && let Some(par) = ws.mindmap.iter().find(|n| n.id == pid)
        {
            let a = to_screen(par.x + 68.0, par.y + 16.0, ws.pan, z);
            let b = to_screen(node.x, node.y + 16.0, ws.pan, z);
            p.line_segment([a, b], Stroke::new(1.5 * z, accent_color().gamma_multiply(0.65)));
        }
    }
    for i in 0..ws.mindmap.len() {
        let nid = ws.mindmap[i].id;
        if !ws.is_mindmap_node_visible(nid) {
            continue;
        }
        let min = to_screen(ws.mindmap[i].x, ws.mindmap[i].y, ws.pan, z);
        let nr = Rect::from_min_size(min, vec2(138.0 * z, 32.0 * z));
        let sel = ws.selected_mindmap_id == Some(nid);
        p.rect_filled(nr, CornerRadius::same(8), bg_panel());
        p.rect_stroke(
            nr,
            CornerRadius::same(8),
            Stroke::new(if sel { 1.8_f32 } else { 1.0_f32 }, if sel { accent_color() } else { border_subtle() }),
            egui::StrokeKind::Inside,
        );
        let label = if ws.mindmap[i].collapsed {
            format!("{} [+]", ws.mindmap[i].label)
        } else {
            ws.mindmap[i].label.clone()
        };
        p.text(nr.center(), Align2::CENTER_CENTER, label, FontId::proportional((11.5 * z).clamp(9.0, 14.0)), text_primary());
        let mr = ui.interact(nr, ui.id().with(("k3_mm", nid)), Sense::click());
        if mr.clicked() {
            ws.selected_mindmap_id = Some(nid);
        }
    }

    // Blocks (drag, connect, inline edit)
    let mut connect_pair: Option<(u64, u64)> = None;
    for b in &mut ws.blocks {
        if !b.show_in_edgeless {
            continue;
        }
        let min = to_screen(b.x, b.y, ws.pan, z);
        let r = Rect::from_min_size(min, vec2(b.w * z, b.h * z));
        if !r.intersects(canvas_rect) {
            continue;
        }
        let col = cluster_color(b.color_idx);
        let sel = ws.selected_ids.contains(&b.id) || ws.pending_connector_from == Some(b.id);
        let fill = if b.kind == EdgelessBlockKind::Sticky {
            srgba(col.r(), col.g(), col.b(), 44)
        } else {
            bg_panel()
        };
        let drag_r = ui.interact(r, ui.id().with(("k3_blk", b.id)), Sense::click_and_drag());
        if drag_r.clicked() {
            if ws.tool == EdgelessTool::Connector {
                if let Some(from) = ws.pending_connector_from.take() {
                    connect_pair = Some((from, b.id));
                } else {
                    ws.pending_connector_from = Some(b.id);
                }
            } else {
                ws.selected_ids.clear();
                ws.selected_ids.push(b.id);
            }
        }
        if drag_r.dragged() {
            let d = drag_r.drag_delta();
            b.x += d.x / z;
            b.y += d.y / z;
            dirty = true;
        }
        if drag_r.drag_stopped() && ws.snap_to_grid {
            b.x = (b.x / 16.0).round() * 16.0;
            b.y = (b.y / 16.0).round() * 16.0;
            dirty = true;
        }
        let _ = block_rect(b);

        p.rect_filled(r, CornerRadius::same(12), fill);
        p.rect_stroke(
            r,
            CornerRadius::same(12),
            Stroke::new(if sel { 2.0_f32 } else { 1.0_f32 }, if sel { accent_color() } else { border_subtle() }),
            egui::StrokeKind::Inside,
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink(8.0)), |ui| {
            ui.label(RichText::new(&b.title).size((13.0 * z).clamp(9.0, 16.0)).strong().color(text_primary()));
            ui.label(RichText::new(&b.body).size((11.5 * z).clamp(8.5, 14.0)).color(text_muted()));
        });
    }
    if let Some((from, to)) = connect_pair {
        ws.add_connector(from, to, ConnectorStyle::Curved);
        ws.tool = EdgelessTool::Select;
        dirty = true;
    }

    // Floating Presentation Slide Overlay
    if let Some(fi) = ws.present_frame_idx {
        let total = ws.frames.len().max(1);
        let title = ws.frames.get(fi).map(|f| f.title.clone()).unwrap_or_else(|| "Slide".to_owned());
        egui::Area::new(egui::Id::new("k3_present_overlay"))
            .fixed_pos(pos2(canvas_rect.center().x - 140.0, canvas_rect.min.y + 12.0))
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                Frame::new()
                    .fill(bg_popover())
                    .corner_radius(CornerRadius::same(20))
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button("◀").clicked() {
                                ws.present_step(-1, [canvas_rect.width(), canvas_rect.height()]);
                            }
                            ui.label(RichText::new(format!("{} ({}/{})", title, fi + 1, total)).size(12.0).strong());
                            if ui.small_button("▶").clicked() {
                                ws.present_step(1, [canvas_rect.width(), canvas_rect.height()]);
                            }
                            if ui.small_button("Exit").clicked() {
                                ws.present_frame_idx = None;
                            }
                        });
                    });
            });
    }

    // Bottom Floating AFFiNE Tool Dock (centered, spring sliding-pill animation)
    let dock_labels: [&str; 10] = [
        EdgelessTool::ALL[0].label(),
        EdgelessTool::ALL[1].label(),
        EdgelessTool::ALL[2].label(),
        EdgelessTool::ALL[3].label(),
        EdgelessTool::ALL[4].label(),
        EdgelessTool::ALL[5].label(),
        EdgelessTool::ALL[6].label(),
        EdgelessTool::ALL[7].label(),
        EdgelessTool::ALL[8].label(),
        EdgelessTool::ALL[9].label(),
    ];
    let mut tool_idx = EdgelessTool::ALL.iter().position(|t| *t == ws.tool).unwrap_or(0);
    egui::Area::new(egui::Id::new("k3_affine_dock"))
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(canvas_rect.center().x, canvas_rect.max.y - 12.0))
        .order(egui::Order::Foreground)
        .show(ui.ctx(), |ui| {
            super::surfaces::frame(
                ui,
                20,
                super::surfaces::Elevation::Pill,
                Margin::symmetric(8, 4),
                |ui| {
                    ui.set_max_width((canvas_rect.width() - 24.0).max(240.0));
                    if super::nsm::tabs(ui, egui::Id::new("k3_affine_dock_tabs"), &mut tool_idx, &dock_labels) {
                        ws.tool = EdgelessTool::ALL[tool_idx];
                        ws.pending_connector_from = None;
                    }
                },
            );
        });

    if dirty {
        app.knowledge3.mark_dirty();
    }
    app.knowledge3.save_if_dirty();
}

// ================================================================================================
// 4. xTiles Multi-Space Board, Weekly Planner, Kanban & Quick Inbox
// ================================================================================================

const WEEK_DAYS: &[&str] = &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub fn show_tiles_panel(ui: &mut Ui, app: &mut NoteSysApp) {
    app.knowledge3.ensure_loaded();
    let mut dirty = false;
    let board = &mut app.knowledge3.tiles;

    // Top Space Tabs + View Switcher + Search
    let narrow_tiles = ui.available_width() < 780.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for idx in 0..board.spaces.len() {
            let sel = board.active_space == idx;
            let name = board.spaces[idx].name.clone();
            if ui.selectable_label(sel, RichText::new(name).size(12.5).strong()).clicked() {
                board.active_space = idx;
            }
        }
        if ui.small_button("+ Space").clicked() {
            let n = board.spaces.len() + 1;
            board.add_space(format!("Space {n}"));
            dirty = true;
        }
        ui.separator();
        for (vm, lbl) in [
            (TileViewMode::Board, "Board"),
            (TileViewMode::Weekly, "Weekly"),
            (TileViewMode::Kanban, "Kanban"),
        ] {
            if ui.selectable_label(board.view_mode == vm, lbl).clicked() {
                board.view_mode = vm;
                dirty = true;
            }
        }
        if !narrow_tiles {
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut board.search_query)
                        .hint_text("Filter tiles…")
                        .desired_width(150.0),
                );
                if ui.button("+ Tile").clicked() {
                    let n = board.space().cards.len() + 1;
                    board.add_card(0, format!("Tile {n}"));
                    dirty = true;
                }
            });
        }
    });
    if narrow_tiles {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("+ Tile").clicked() {
                let n = board.space().cards.len() + 1;
                board.add_card(0, format!("Tile {n}"));
                dirty = true;
            }
            ui.add(
                egui::TextEdit::singleline(&mut board.search_query)
                    .hint_text("Filter tiles…")
                    .desired_width(170.0),
            );
        });
    }

    // Quick Inbox Rapid Capture Strip
    ui.add_space(4.0);
    let mut new_inbox = ui.data_mut(|d| d.get_temp::<String>(egui::Id::new("k3_xtiles_inbox")).unwrap_or_default());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        ui.label(RichText::new("Inbox:").size(11.5).strong().color(text_muted()));
        let r = ui.add(
            egui::TextEdit::singleline(&mut new_inbox)
                .hint_text("Quick capture thought or task (Enter)…")
                .desired_width((ui.available_width() - 120.0).clamp(120.0, 240.0)),
        );
        if (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.small_button("Capture").clicked())
            && !new_inbox.trim().is_empty()
        {
            board.inbox.push(new_inbox.trim().to_owned());
            new_inbox.clear();
            dirty = true;
        }
        let mut promote_idx: Option<usize> = None;
        for (i, item) in board.inbox.iter().enumerate().take(3) {
            if ui
                .small_button(format!("↗ {}", item))
                .on_hover_text("Promote to first Board column")
                .clicked()
            {
                promote_idx = Some(i);
            }
        }
        if let Some(pi) = promote_idx {
            board.promote_inbox_item(pi, 0, Some(0));
            dirty = true;
        }
    });
    ui.data_mut(|d| d.insert_temp(egui::Id::new("k3_xtiles_inbox"), new_inbox));
    ui.add_space(6.0);

    let q = board.search_query.trim().to_ascii_lowercase();
    let view_mode = board.view_mode;

    match view_mode {
        TileViewMode::Board => {
            let col_count = board.space().columns.len().max(1);
            ui.columns(col_count, |cols| {
                for (ci, col_ui) in cols.iter_mut().enumerate() {
                    let col_rect = col_ui.available_rect_before_wrap();
                    col_ui.set_clip_rect(col_ui.clip_rect().intersect(col_rect));
                    let col_name = board.space().columns[ci].clone();
                    col_ui.vertical(|ui| {
                        ui.set_max_width((col_rect.width() - 8.0).max(160.0));
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&col_name).size(13.0).strong().color(text_primary()));
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("+").clicked() {
                                    let n = board.space().cards.len() + 1;
                                    board.add_card(ci, format!("Tile {n}"));
                                    dirty = true;
                                }
                            });
                        });
                        ui.add_space(4.0);
                        ScrollArea::vertical().id_salt(("xtiles_col", ci)).show(ui, |ui| {
                            let mut move_action: Option<(u64, isize)> = None;
                            let mut del_id: Option<u64> = None;
                            for card in &mut board.space_mut().cards {
                                if card.column != ci {
                                    continue;
                                }
                                if !q.is_empty() && !card.title.to_ascii_lowercase().contains(&q) {
                                    continue;
                                }
                                let (m, del, chg) = paint_tile_card(ui, card, ci, col_count);
                                if m.is_some() {
                                    move_action = m;
                                }
                                if del {
                                    del_id = Some(card.id);
                                }
                                dirty |= chg;
                            }
                            if let Some((cid, delta)) = move_action {
                                board.move_card_col(cid, delta);
                                dirty = true;
                            }
                            if let Some(cid) = del_id {
                                board.space_mut().cards.retain(|c| c.id != cid);
                                dirty = true;
                            }
                        });
                    });
                }
            });
        }
        TileViewMode::Weekly => {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
                super::kokonut_suite::timezone_dial(ui, egui::Id::new("k3_weekly_timezone_dial"));
                super::kokonut_suite::focus_ring_chart(
                    ui,
                    egui::Id::new("k3_weekly_focus_ring"),
                    "Study Focus Breakdown",
                    &[
                        ("Chemistry", 12.5, cluster_color(0)),
                        ("Math", 10.0, cluster_color(1)),
                        ("Physics", 8.5, cluster_color(2)),
                        ("French", 6.0, cluster_color(3)),
                        ("Music", 4.5, cluster_color(4)),
                    ],
                );
            });
            ui.add_space(10.0);
            let avail_w = ui.available_width();
            let col_w = ((avail_w - 48.0) / 7.0).max(148.0);
            ScrollArea::horizontal()
                .id_salt("k3_weekly_days_hscroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (di, day_lbl) in WEEK_DAYS.iter().enumerate() {
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
                                ui.label(RichText::new(*day_lbl).size(12.5).strong().color(accent_color()));
                                ui.separator();
                                ScrollArea::vertical().id_salt(("xtiles_day", di)).show(ui, |ui| {
                                    for card in &mut board.space_mut().cards {
                                        if card.due_day != Some(di as u8) {
                                            continue;
                                        }
                                        if !q.is_empty() && !card.title.to_ascii_lowercase().contains(&q) {
                                            continue;
                                        }
                                        let (_, _, chg) = paint_tile_card(ui, card, 0, 1);
                                        dirty |= chg;
                                    }
                                });
                            });
                        }
                    });
                });
        }
        TileViewMode::Kanban => {
            ui.columns(KanbanStatus::ALL.len(), |cols| {
                for (si, col_ui) in cols.iter_mut().enumerate() {
                    let st = KanbanStatus::ALL[si];
                    col_ui.vertical(|ui| {
                        ui.label(RichText::new(st.label()).size(13.0).strong().color(text_primary()));
                        ui.separator();
                        ScrollArea::vertical().id_salt(("xtiles_kb", si)).show(ui, |ui| {
                            for card in &mut board.space_mut().cards {
                                if card.status != st {
                                    continue;
                                }
                                if !q.is_empty() && !card.title.to_ascii_lowercase().contains(&q) {
                                    continue;
                                }
                                let (_, _, chg) = paint_tile_card(ui, card, 0, 1);
                                dirty |= chg;
                            }
                        });
                    });
                }
            });
        }
    }

    if dirty {
        app.knowledge3.mark_dirty();
    }
    app.knowledge3.save_if_dirty();
}

fn paint_tile_card(
    ui: &mut Ui,
    card: &mut crate::engine::knowledge3::TileCard,
    col_idx: usize,
    col_count: usize,
) -> (Option<(u64, isize)>, bool, bool) {
    let mut move_act = None;
    let mut delete_card = false;
    let mut dirty = false;
    let bar_col = cluster_color(card.color_idx);
    let (done_cnt, total_cnt) = crate::engine::knowledge3::TileBoard::card_task_progress(card);

    let card_inner_w = (ui.available_width() - 26.0).max(80.0);
    Frame::new()
        .fill(bg_panel())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.set_width(card_inner_w);
            ui.set_max_width(card_inner_w);
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(vec2(5.0, 16.0), Sense::click());
                ui.painter().rect_filled(dot, CornerRadius::same(4), bar_col);
                ui.add(egui::Label::new(RichText::new(&card.title).size(13.0).strong().color(text_primary())).truncate());
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("×").clicked() {
                        delete_card = true;
                    }
                    if col_count > 1 && col_idx + 1 < col_count && ui.small_button("→").clicked() {
                        move_act = Some((card.id, 1));
                    }
                    if col_count > 1 && col_idx > 0 && ui.small_button("←").clicked() {
                        move_act = Some((card.id, -1));
                    }
                    if ui.small_button(if card.collapsed { "+" } else { "−" }).clicked() {
                        card.collapsed = !card.collapsed;
                        dirty = true;
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(card.priority.label()).size(10.0).color(bar_col));
                if let Some(d) = card.due_day.and_then(|i| WEEK_DAYS.get(i as usize)) {
                    ui.label(RichText::new(format!("· {d}")).size(10.0).color(text_muted()));
                }
                if total_cnt > 0 {
                    ui.label(RichText::new(format!("· {done_cnt}/{total_cnt}")).size(10.0).color(text_muted()));
                }
            });

            if !card.collapsed {
                ui.add_space(4.0);
                for it in &mut card.items {
                    match it {
                        TileItem::Text(t) => {
                            ui.label(RichText::new(t.as_str()).size(12.0).color(text_muted()));
                        }
                        TileItem::Task { text, done } => {
                            if ui.checkbox(done, RichText::new(text.as_str()).size(12.0)).changed() {
                                dirty = true;
                            }
                        }
                        TileItem::Link { label, .. } => {
                            ui.label(RichText::new(format!("↗ {label}")).size(12.0).color(accent_color()));
                        }
                        TileItem::Progress { label, pct } => {
                            ui.label(RichText::new(format!("{label}: {:.0}%", *pct * 100.0)).size(11.0).color(text_muted()));
                            let (pr, _) = ui.allocate_exact_size(vec2(ui.available_width().max(80.0), 4.0), Sense::hover());
                            ui.painter().rect_filled(pr, CornerRadius::same(4), border_subtle());
                            let fill_w = pr.width() * pct.clamp(0.0, 1.0);
                            ui.painter().rect_filled(
                                Rect::from_min_size(pr.min, vec2(fill_w, pr.height())),
                                CornerRadius::same(4),
                                bar_col,
                            );
                        }
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    if ui.small_button("+ Task").clicked() {
                        card.items.push(TileItem::Task {
                            text: format!("Task {}", card.items.len() + 1),
                            done: false,
                        });
                        dirty = true;
                    }
                    if ui.small_button("Color").clicked() {
                        card.color_idx = (card.color_idx + 1) % 8;
                        dirty = true;
                    }
                    if ui.small_button("Status").clicked() {
                        card.status = match card.status {
                            KanbanStatus::Backlog => KanbanStatus::InProgress,
                            KanbanStatus::InProgress => KanbanStatus::Done,
                            KanbanStatus::Done => KanbanStatus::Backlog,
                        };
                        dirty = true;
                    }
                    if ui.small_button("Priority").clicked() {
                        card.priority = match card.priority {
                            TilePriority::Low => TilePriority::Medium,
                            TilePriority::Medium => TilePriority::High,
                            TilePriority::High => TilePriority::Low,
                        };
                        dirty = true;
                    }
                });
            }
        });
    ui.add_space(6.0);
    (move_act, delete_card, dirty)
}
