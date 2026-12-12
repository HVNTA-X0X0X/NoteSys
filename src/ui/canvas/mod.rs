//! Workspace canvas: viewport, tool input, zoom window, paper painters and floating overlays.

use std::time::Instant;

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Sense,
    Shape as EguiShape, Stroke as EguiStroke, Ui, Vec2,
};
use uuid::Uuid;

use crate::engine::eraser::apply_eraser_path_with_scratch;
use crate::engine::input::{GestureFrame, InputConfig, map_pressure_with};
use crate::engine::gestures::{is_closed_loop, recognize_shape};
use crate::engine::lasso::{
    copy_selection, delete_selection, paste_clipboard, recolor_selection, scale_rotate_selection,
    select_in_polygon_filtered, selection_to_element, translate_selection,
};
use crate::engine::smoothing::{prepare_highlighter_points, smooth_stroke_points, ema_smooth_point, paint_stroke, paint_stroke_uncached, stroke_cache_begin_frame};
use crate::model::document::{
    DocumentKind, Page, PaperTemplate, ScrollDirection,
};
use crate::model::ink::{
    Aabb, CommentEntry, PenTool, RgbaColor, ShapeKind, StickyNote, Stroke, StrokeSample,
    TapeStrip, TextBox, VectorShape,
};

use crate::ui::icons::{IconKind, dark_icon_button};
use crate::ui::state::{
    ActiveStrokeCapture, ActiveTool, NoteSysApp, LaserMode, LaserPoint,
};
use crate::ui::text_editor::show_text_document_editor;
use crate::ui::theme::*;
use crate::ui::toolbar_view::{perform_redo, perform_undo, show_floating_tool_pill};


pub(crate) const BASE_PX_PER_MM: f32 = 3.2;
pub(crate) const PAGE_GAP_PX: f32 = 22.0;

mod box_handles;
mod editors;
mod ink_layer;
pub mod instruments;
mod math_inline;
mod presenter;
mod overlays;
mod paper;
mod reshape;
mod shapes;
mod selection_tools;
mod measurement_tools;
pub(crate) mod document_tools;
mod textbox;
mod tools;
pub(crate) mod viewport;
mod zoom_window;

pub use self::ink_layer::InkCache;
pub(crate) use self::ink_layer::InkStats as InkStatsPub;
pub use self::paper::{paint_page_template, paint_vector_shape};
use self::{box_handles::*, math_inline::*, reshape::*, textbox::*, editors::*, overlays::*, paper::*, shapes::*, tools::*, viewport::*, zoom_window::*};

pub fn show_workspace_canvas(ctx: &egui::Context, app: &mut NoteSysApp) {
    if app.open_docs.is_empty() {
        return;
    }

    // Check if active document is a Typed Text Document
    let is_text_doc = app
        .open_docs
        .get(app.active_tab)
        .map(|d| d.notebook.kind == DocumentKind::TextDocument)
        .unwrap_or(false);

    if is_text_doc && !app.split_view {
        egui::CentralPanel::default()
            .frame(Frame::new().fill(bg_canvas_backdrop()))
            .show(ctx, |ui| {
                show_text_document_editor(ui, app, app.active_tab);
            });
        return;
    }

    if app.presentation_mode { presenter::audience_window(ctx, app); }
    pump_input(ctx, app);

    // Docked Zoom Window (Precision Writing Box) at bottom when enabled
    if app.zoom_window.open && !app.presentation_mode {
        show_zoom_window_panel(ctx, app);
    }

    // Main Central Canvas Area
    egui::CentralPanel::default()
        .frame(Frame::new().fill(bg_canvas_backdrop()))
        .show(ctx, |ui| {
            let full_rect = ui.max_rect();

            if app.split_view && !app.open_docs.is_empty() {
                let secondary = app
                    .split_tab
                    .filter(|&i| i < app.open_docs.len())
                    .unwrap_or_else(|| {
                        (0..app.open_docs.len())
                            .find(|&i| i != app.active_tab)
                            .unwrap_or(app.active_tab)
                    });
                app.split_tab = Some(secondary);
                // Adaptive split axis & ratio: narrow/portrait containers default to stacked unless user explicitly overrides.
                let override_id = egui::Id::new("split_axis_user_override");
                let ratio_target_id = egui::Id::new("split_ratio_spring_target");
                let ratio_spring_id = egui::Id::new("split_ratio_spring_state");
                if let Some(target_r) = ctx.data(|d| d.get_temp::<f32>(ratio_target_id)) {
                    if super::motion::reduced(ctx) {
                        app.split_ratio = target_r.clamp(0.15, 0.85);
                        ctx.data_mut(|d| {
                            d.remove::<f32>(ratio_target_id);
                            d.remove::<super::kit_widgets::Spring1D>(ratio_spring_id);
                        });
                    } else {
                        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.033);
                        let mut sp = ctx
                            .data(|d| d.get_temp::<super::kit_widgets::Spring1D>(ratio_spring_id))
                            .unwrap_or_else(|| super::kit_widgets::Spring1D::new(app.split_ratio, 360.0, 34.0));
                        let moving = sp.step(target_r, dt);
                        app.split_ratio = sp.value.clamp(0.15, 0.85);
                        if moving {
                            ctx.data_mut(|d| d.insert_temp(ratio_spring_id, sp));
                            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
                        } else {
                            app.split_ratio = target_r.clamp(0.15, 0.85);
                            ctx.data_mut(|d| {
                                d.remove::<f32>(ratio_target_id);
                                d.remove::<super::kit_widgets::Spring1D>(ratio_spring_id);
                            });
                        }
                    }
                }
                let user_override = ctx.data(|d| d.get_temp::<bool>(override_id)).unwrap_or(false);
                let auto_stacked = !user_override && !app.split_vertical && full_rect.width() < 640.0 && full_rect.height() > full_rect.width() * 1.15;
                let effective_vertical = app.split_vertical || auto_stacked;
                let ratio = app.split_ratio.clamp(0.15, 0.85);
                let handle_thick = 6.0f32;
                let bar_h = 30.0f32;

                let (pane_a, handle_rect, pane_b) = if effective_vertical {
                    let split_y = full_rect.top() + (full_rect.height() - handle_thick) * ratio;
                    (
                        Rect::from_min_max(full_rect.min, Pos2::new(full_rect.right(), split_y)),
                        Rect::from_min_max(Pos2::new(full_rect.left(), split_y), Pos2::new(full_rect.right(), split_y + handle_thick)),
                        Rect::from_min_max(Pos2::new(full_rect.left(), split_y + handle_thick), full_rect.max),
                    )
                } else {
                    let split_x = full_rect.left() + (full_rect.width() - handle_thick) * ratio;
                    (
                        Rect::from_min_max(full_rect.min, Pos2::new(split_x, full_rect.bottom())),
                        Rect::from_min_max(Pos2::new(split_x, full_rect.top()), Pos2::new(split_x + handle_thick, full_rect.bottom())),
                        Rect::from_min_max(Pos2::new(split_x + handle_thick, full_rect.top()), full_rect.max),
                    )
                };

                if ctx.input(|i| i.pointer.any_pressed())
                    && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
                {
                    if pane_b.contains(pos) {
                        app.split_focus_secondary = true;
                    } else if pane_a.contains(pos) {
                        app.split_focus_secondary = false;
                    }
                }

                let render_pane = |ui: &mut Ui, app: &mut NoteSysApp, pane_rect: Rect, tab_idx: usize, is_secondary: bool| {
                    let focused = app.split_focus_secondary == is_secondary;
                    let header_rect = Rect::from_min_max(pane_rect.min, Pos2::new(pane_rect.right(), (pane_rect.top() + bar_h).min(pane_rect.bottom())));
                    let body_rect = Rect::from_min_max(Pos2::new(pane_rect.left(), header_rect.bottom()), pane_rect.max);

                    ui.painter().rect_filled(header_rect, 0.0, if focused { sidebar_active() } else { card_fill() });
                    let mut h_ui = ui.new_child(egui::UiBuilder::new().max_rect(header_rect.shrink2(Vec2::new(6.0, 2.0))));
                    h_ui.horizontal(|ui| {
                        let cur_title = app
                            .open_docs
                            .get(tab_idx)
                            .map(|d| d.notebook.title.clone())
                            .unwrap_or_else(|| "Document".into());
                        let doc_titles: Vec<(usize, String)> = app
                            .open_docs
                            .iter()
                            .enumerate()
                            .map(|(i, d)| (i, d.notebook.title.clone()))
                            .collect();
                        egui::ComboBox::from_id_salt(("split_pane_picker", is_secondary))
                            .selected_text(cur_title)
                            .width(150.0)
                            .show_ui(ui, |ui| {
                                for (i, t) in doc_titles {
                                    if ui.selectable_label(i == tab_idx, t).clicked() {
                                        if is_secondary {
                                            app.split_tab = Some(i);
                                        } else {
                                            app.active_tab = i;
                                        }
                                    }
                                }
                            });
                        if is_secondary {
                            let pct_a = (app.split_ratio.clamp(0.15, 0.85) * 100.0).round() as i32;
                            let pct_b = 100 - pct_a;
                            ui.label(RichText::new(format!("{pct_a}% / {pct_b}%")).size(11.0).color(text_secondary()));
                            for (lbl, r_val) in [("25/75", 0.25_f32), ("50/50", 0.50_f32), ("75/25", 0.75_f32)] {
                                let active = (app.split_ratio - r_val).abs() < 0.04;
                                if ui.selectable_label(active, RichText::new(lbl).size(10.5)).on_hover_text("Set split pane proportion").clicked() {
                                    ui.ctx().data_mut(|d| {
                                        d.insert_temp(ratio_target_id, r_val);
                                        d.insert_temp(ratio_spring_id, super::kit_widgets::Spring1D::new(app.split_ratio, 360.0, 34.0));
                                    });
                                    crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
                                }
                            }
                            if ui.small_button(if effective_vertical { "Side-by-Side" } else { "Top/Bottom" }).clicked() {
                                app.split_vertical = !effective_vertical;
                                ui.ctx().data_mut(|d| d.insert_temp(override_id, true));
                            }
                            if ui.small_button("⇄ Swap").on_hover_text("Swap split panes").clicked() {
                                let prev = app.active_tab;
                                app.active_tab = tab_idx;
                                app.split_tab = Some(prev);
                            }
                            if app.active_tab != tab_idx
                                && ui.small_button("→ Send Excerpt").on_hover_text("Copy a source-linked excerpt from this page into the other pane").clicked()
                            {
                                let excerpt_info = app.open_docs.get(tab_idx).and_then(|src| {
                                    let p = src.notebook.pages.get(src.active_page)?;
                                    let sample = p
                                        .text_boxes
                                        .first()
                                        .map(|tb| tb.text.clone())
                                        .or_else(|| p.recognized_ink.first().map(|r| r.text.clone()))
                                        .or_else(|| p.ocr_spans.first().map(|o| o.text.clone()))
                                        .unwrap_or_else(|| format!("Excerpt from {} (p. {})", src.notebook.title, src.active_page + 1));
                                    Some((src.notebook.title.clone(), src.active_page, sample))
                                });
                                if let Some((src_title, src_pg, text)) = excerpt_info
                                    && let Some(dst) = app.open_docs.get_mut(app.active_tab)
                                {
                                    let dp = dst.active_page;
                                    dst.push_undo_snapshot(dp);
                                    dst.notebook.pages[dp].text_boxes.push(TextBox {
                                        id: Uuid::new_v4(),
                                        x: 16.0,
                                        y: 16.0,
                                        width: 140.0,
                                        height: 36.0,
                                        text: format!("{text}\n— Source: {src_title}, p. {}", src_pg + 1),
                                        font_size_pt: 11.0,
                                        color: RgbaColor::rgb(24, 28, 36),
                                        ..Default::default()
                                    });
                                    dst.dirty = true;
                                    dst.notebook.touch();
                                    app.notify(format!("Sent source-linked excerpt from {src_title}"));
                                }
                            }
                            if ui.small_button("×").on_hover_text("Close split screen").clicked() {
                                app.split_view = false;
                                app.split_focus_secondary = false;
                            }
                        } else if focused {
                            ui.weak("Active");
                        }
                    });

                    let pane_is_text = app
                        .open_docs
                        .get(tab_idx)
                        .is_some_and(|d| d.notebook.kind == DocumentKind::TextDocument);
                    let mut b_ui = ui.new_child(egui::UiBuilder::new().max_rect(body_rect));
                    b_ui.set_clip_rect(body_rect);
                    if pane_is_text {
                        show_text_document_editor(&mut b_ui, app, tab_idx);
                    } else {
                        render_document_viewport(&mut b_ui, ctx, app, tab_idx, body_rect, focused);
                    }
                    if focused {
                        ui.painter().rect_stroke(pane_rect, 0.0, EguiStroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
                    }
                };

                render_pane(ui, app, pane_a, app.active_tab, false);
                render_pane(ui, app, pane_b, secondary, true);

                let span = if effective_vertical { full_rect.height() } else { full_rect.width() };
                let before_drag = app.split_ratio;
                super::nsm::splitter(ui, egui::Id::new("split_screen_divider"),
                    handle_rect, effective_vertical, span - handle_thick, &mut app.split_ratio);
                if (app.split_ratio - before_drag).abs() > 1e-4 {
                    ctx.data_mut(|d| {
                        d.remove::<f32>(ratio_target_id);
                        d.remove::<super::kit_widgets::Spring1D>(ratio_spring_id);
                    });
                }
            } else {
                render_document_viewport(ui, ctx, app, app.active_tab, full_rect, true);
            }

            // Floating Dynamic Tool Properties Pill (top-center over canvas)
            show_floating_tool_pill(ctx, app, full_rect);

            // Floating Top-Left Undo / Redo Pill (matching Screenshots 5, 13, 15)
            if !app.presentation_mode {
                show_floating_undo_redo_pill(ctx, app, full_rect);
                show_floating_page_and_zoom_pills(ctx, app, full_rect);
                show_page_scrubber(ctx, app, full_rect);
                show_step2a_overlays(ctx, app, full_rect);
                selection_tools::show_step2b_modals(ctx, app);
                measurement_tools::show_scale_calibration_modal(ctx, app);
                document_tools::show_step2d_modals(ctx, app);
                show_pen_reticle(ctx, app, full_rect);
            } else {
                show_presentation_exit_pill(ctx, app, full_rect);
            }
        });

    // Save-as-Element modal when triggered from Lasso floating menu
    show_save_as_element_modal(ctx, app);
}

