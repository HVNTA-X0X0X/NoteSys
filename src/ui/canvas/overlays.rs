//! Canvas submodule (split from the former canvas_view.rs).

use super::*;


pub(super) fn show_floating_undo_redo_pill(ctx: &egui::Context, app: &mut NoteSysApp, canvas_rect: Rect) {
    let can_undo = app.active_doc().map(|d| d.undo.can_undo()).unwrap_or(false);
    let can_redo = app.active_doc().map(|d| d.undo.can_redo()).unwrap_or(false);

    let (pivot, pos) = if app.tools.undo_redo_right {
        (egui::Align2::RIGHT_TOP, Pos2::new(canvas_rect.right() - 12.0, canvas_rect.top() + 8.0))
    } else {
        (egui::Align2::LEFT_TOP, Pos2::new(canvas_rect.left() + 12.0, canvas_rect.top() + 8.0))
    };

    egui::Area::new(egui::Id::new("floating_undo_redo"))
        .pivot(pivot)
        .fixed_pos(pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Pill, Margin::same(4), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if ui
                            .add_enabled_ui(can_undo, |ui| {
                                dark_icon_button(ui, IconKind::Undo, false, "Undo (Ctrl+Z)", crate::ui::grid::COMPACT)
                            })
                            .inner
                            .clicked()
                        {
                            perform_undo(app);
                        }
                        if ui
                            .add_enabled_ui(can_redo, |ui| {
                                dark_icon_button(ui, IconKind::Redo, false, "Redo (Ctrl+Y)", crate::ui::grid::COMPACT)
                            })
                            .inner
                            .clicked()
                        {
                            perform_redo(app);
                        }
                    });
                });
        });

    // Live Audio Recording HUD pill (GoodNotes Editor/IMG_0202.PNG)
    if app.audio.is_recording() {
        let elapsed_s = app.audio.current_recording_ms() / 1000;
        let mins = elapsed_s / 60;
        let secs = elapsed_s % 60;
        let rec_pos = if app.tools.undo_redo_right {
            (egui::Align2::LEFT_TOP, Pos2::new(canvas_rect.left() + 12.0, canvas_rect.top() + 8.0))
        } else {
            (egui::Align2::RIGHT_TOP, Pos2::new(canvas_rect.right() - 12.0, canvas_rect.top() + 8.0))
        };
        egui::Area::new(egui::Id::new("floating_audio_rec_hud"))
            .pivot(rec_pos.0)
            .fixed_pos(rec_pos.1)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                    ui.horizontal(|ui| {
                        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 4.0, ACCENT_DANGER);
                        ui.label(RichText::new(format!("{mins:02}:{secs:02}")).size(12.0).color(ACCENT_DANGER));
                        if dark_icon_button(ui, IconKind::Stop, false, "Stop Recording", crate::ui::grid::COMPACT).clicked() {
                            crate::ui::toolbar_view::toggle_audio_recording(app);
                        }
                    });
                });
            });
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }

    if app.translate_pick_mode {
        egui::Area::new(egui::Id::new("translate_pick_banner"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(Pos2::new(canvas_rect.center().x, canvas_rect.top() + 10.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 16, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(12, 8), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let ir = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover()).0;
                        crate::ui::icons::paint_icon(ui.painter(), ir, IconKind::Translate, accent_color());
                        ui.label(RichText::new("Mark text on the PDF / page to translate").size(13.0).color(text_primary()));
                        if crate::ui::widgets::action_button(ui, Some(IconKind::Close), "Cancel", false).clicked() {
                            app.translate_pick_mode = false;
                        }
                    });
                });
            });
    }
}

pub(super) fn show_floating_page_and_zoom_pills(ctx: &egui::Context, app: &mut NoteSysApp, canvas_rect: Rect) {
    let Some(doc) = app.open_docs.get(app.active_tab) else {
        return;
    };
    let cur = doc.active_page + 1;
    let total = doc.notebook.pages.len();
    let zoom_pct = (doc.zoom * 100.0).round() as i32;
    let is_horiz = doc.notebook.scroll_direction == ScrollDirection::Horizontal;

    // Bottom-Left Page Counter + Auto-OCR Status Pill (pivoted at LEFT_BOTTOM so it never clips)
    if app.tools.show_page_number || app.auto_ocr_silent_job.is_some() {
        egui::Area::new(egui::Id::new("floating_page_counter"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(Pos2::new(canvas_rect.left() + 12.0, canvas_rect.bottom() - 8.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if app.tools.show_page_number {
                                if is_horiz && dark_icon_button(ui, IconKind::ChevronLeft, false, "Previous page", crate::ui::grid::COMPACT).clicked()
                                    && let Some(d) = app.active_doc_mut()
                                {
                                    d.active_page = d.active_page.saturating_sub(1);
                                }
                                if ui
                                    .add(egui::Button::new(RichText::new(format!("{cur} of {total}")).size(12.0).color(text_primary())).frame(false))
                                    .on_hover_text("Go to Page (Ctrl+G)")
                                    .clicked()
                                {
                                    app.goto_dialog_open = !app.goto_dialog_open;
                                }
                                if is_horiz && dark_icon_button(ui, IconKind::ChevronRight, false, "Next page", crate::ui::grid::COMPACT).clicked()
                                    && let Some(d) = app.active_doc_mut()
                                {
                                    d.active_page = (d.active_page + 1).min(total.saturating_sub(1));
                                }
                            }
                            if app.auto_ocr_silent_job.is_some() {
                                ui.add_space(4.0);
                                let (spin_r, _) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover());
                                let t = ui.input(|i| i.time) as f32 * 3.0;
                                let c = spin_r.center();
                                let rad = 4.5_f32;
                                let pts: Vec<Pos2> = (0..=10)
                                    .map(|k| {
                                        let a = t + (k as f32 / 10.0) * std::f32::consts::PI * 1.35;
                                        Pos2::new(c.x + a.cos() * rad, c.y + a.sin() * rad)
                                    })
                                    .collect();
                                ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.4_f32, text_muted())));
                                ui.label(RichText::new("Indexing PDF\u{2026}").size(11.0).color(text_muted()));
                                crate::perf::request_repaint_tier(crate::perf::RepaintTier::ClockOrSpinner);
                            }
                        });
                    });
            });
    }

    // Bottom-Center Nexus Magnifying Tool Dock (wide canvas viewports; zero collision with page/zoom pills)
    if canvas_rect.width() >= 760.0 && !app.presentation_mode {
        use crate::ui::state::ActiveTool;
        let dock_tools = [
            (ActiveTool::Pen, IconKind::Pen, "Pen (P)"),
            (ActiveTool::Highlighter, IconKind::Highlighter, "Highlighter (H)"),
            (ActiveTool::Eraser, IconKind::Eraser, "Eraser (E)"),
            (ActiveTool::Lasso, IconKind::Lasso, "Lasso (L)"),
            (ActiveTool::Shapes, IconKind::Shapes, "Shapes (S)"),
            (ActiveTool::TextBox, IconKind::TextBox, "Text Box (T)"),
        ];
        let mut dock_items = [
            (IconKind::Pen, "Pen (P)", false),
            (IconKind::Highlighter, "Highlighter (H)", false),
            (IconKind::Eraser, "Eraser (E)", false),
            (IconKind::Lasso, "Lasso (L)", false),
            (IconKind::Shapes, "Shapes (S)", false),
            (IconKind::TextBox, "Text Box (T)", false),
        ];
        for (i, &(tool, icon, label)) in dock_tools.iter().enumerate() {
            dock_items[i] = (icon, label, app.tools.active_tool == tool);
        }
        egui::Area::new(egui::Id::new("nexus_canvas_tool_dock"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(Pos2::new(canvas_rect.center().x, canvas_rect.bottom() - 8.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if let Some(picked) = crate::ui::nsm::tool_dock(
                    ui,
                    egui::Id::new("nexus_canvas_tool_dock_state"),
                    &dock_items,
                ) {
                    let next = dock_tools[picked].0;
                    app.tools.active_tool = next;
                    if matches!(next, ActiveTool::Pen | ActiveTool::Highlighter) {
                        app.tools.previous_pen_tool = next;
                    }
                }
            });
    }

    // Bottom-Right Zoom % Pill (25% - 800%), pivoted at RIGHT_BOTTOM so it never clips
    egui::Area::new(egui::Id::new("floating_zoom_pill"))
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(Pos2::new(canvas_rect.right() - 12.0, canvas_rect.bottom() - 8.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        if dark_icon_button(ui, IconKind::Minus, false, "Zoom out", crate::ui::grid::COMPACT).clicked()
                            && let Some(d) = app.active_doc_mut()
                        {
                            d.zoom = (d.zoom / 1.2).clamp(0.25, 8.0);
                        }
                        if let Some(d) = app.active_doc_mut() {
                            ui.spacing_mut().slider_width = 72.0;
                            ui.add(crate::ui::widgets::LiquidSlider::new(&mut d.zoom, 0.25..=4.0).logarithmic(true).show_value(false).width(84.0));
                        }
                        if ui
                            .add(egui::Button::new(RichText::new(format!("{zoom_pct}%")).size(11.5)).frame(false))
                            .on_hover_text("Reset zoom to 100%")
                            .clicked()
                            && let Some(d) = app.active_doc_mut()
                        {
                            d.zoom = 1.0;
                            d.pan_x = 0.0;
                        }
                        if dark_icon_button(ui, IconKind::Plus, false, "Zoom in", crate::ui::grid::COMPACT).clicked()
                            && let Some(d) = app.active_doc_mut()
                        {
                            d.zoom = (d.zoom * 1.2).clamp(0.25, 8.0);
                        }
                    });
                });
        });
}

pub(super) fn show_presentation_exit_pill(ctx: &egui::Context, app: &mut NoteSysApp, canvas_rect: Rect) {
    egui::Area::new(egui::Id::new("presentation_exit_pill"))
        .fixed_pos(Pos2::new(canvas_rect.right() - 210.0, canvas_rect.bottom() - 44.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            crate::ui::surfaces::frame(ui, 24, crate::ui::surfaces::Elevation::Pill, Margin::same(8), |ui| {
                    ui.horizontal(|ui| {
                        if dark_icon_button(ui, IconKind::ChevronLeft, false, "Previous page", 32.0).clicked()
                            && let Some(d) = app.active_doc_mut()
                        {
                            d.active_page = d.active_page.saturating_sub(1);
                        }
                        if dark_icon_button(ui, IconKind::ChevronRight, false, "Next page", 32.0).clicked()
                            && let Some(d) = app.active_doc_mut()
                        {
                            d.active_page =
                                (d.active_page + 1).min(d.notebook.pages.len().saturating_sub(1));
                        }
                        if ui
                            .button(RichText::new("Exit Presentation").color(Color32::WHITE))
                            .clicked()
                        {
                            app.presentation_mode = false;
                        }
                    });
                });
        });
}



/// Which page a pointer height on the scrubber track means: 0 at the top, `total - 1` at the bottom.
pub fn scrub_page_at(frac: f32, total: usize) -> usize {
    if total <= 1 {
        return 0;
    }
    ((frac.clamp(0.0, 1.0) * (total - 1) as f32).round() as usize).min(total - 1)
}

/// Floating card with a live preview of a page and its number, anchored to the left of `anchor`.
pub(super) fn show_scrub_card(ctx: &egui::Context, anchor: Pos2, page: &Page, idx: usize, total: usize) {
    egui::Area::new(egui::Id::new("page_scrub_card"))
        .pivot(egui::Align2::RIGHT_CENTER)
        .fixed_pos(anchor)
        .order(egui::Order::Tooltip)
        .interactable(false)
        .show(ctx, |ui| {
            crate::ui::surfaces::frame(ui, 16, crate::ui::surfaces::Elevation::Popover, Margin::same(8), |ui| {
                let w = 128.0;
                let (pw, ph) = page.effective_dimensions_mm();
                let h = (w * ph / pw.max(1.0)).clamp(96.0, 220.0);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
                crate::ui::preview::paint_page_preview(ui.painter(), rect, page);
                ui.painter().rect_stroke(rect, 4, EguiStroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
                ui.add_space(4.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("Page {} of {}", idx + 1, total)).size(12.0).color(text_primary()));
                });
            });
        });
}

/// A slim page scrubber on the right edge: drag to jump through pages, hover to peek. A preview
/// card of the page under the pointer floats beside it. Also shows the Go to Page target.
pub(super) fn show_page_scrubber(ctx: &egui::Context, app: &mut NoteSysApp, canvas_rect: Rect) {
    if app.presentation_mode {
        app.goto_preview = None;
        return;
    }
    let goto = app.goto_preview.take();
    let Some(doc) = app.open_docs.get(app.active_tab) else { return };
    let total = doc.notebook.pages.len();
    let vertical = doc.notebook.scroll_direction == ScrollDirection::Vertical;
    let active = doc.active_page;

    // The Go to Page card works for any document.
    if let Some(i) = goto
        && let Some(page) = doc.notebook.pages.get(i)
    {
        show_scrub_card(ctx, Pos2::new(canvas_rect.right() - 24.0, canvas_rect.center().y), page, i, total);
    }
    if !vertical {
        return;
    }
    let Some((lo, hi)) = super::viewport::scroll_limits(ctx, doc) else { return };
    let range = hi - lo;
    // Nothing to scroll (a single page that fits): no bar.
    if range < 1.0 {
        return;
    }
    let pan_y = doc.pan_y;

    // A wide, finger-sized hit area with a slim visible rail inside it.
    let track = Rect::from_min_max(
        Pos2::new(canvas_rect.right() - 34.0, canvas_rect.top() + 70.0),
        Pos2::new(canvas_rect.right() - 2.0, canvas_rect.bottom() - 70.0),
    );
    let view_h = canvas_rect.height();
    let content_h = range + view_h;
    let thumb_h = (track.height() * view_h / content_h).clamp(44.0, (track.height() * 0.9).max(44.0));
    let frac_now = ((hi - pan_y) / range).clamp(0.0, 1.0);
    let mut new_pan: Option<f32> = None;
    let mut peek: Option<(usize, Pos2)> = None;
    let dark = crate::ui::theme::is_dark();
    egui::Area::new(egui::Id::new("page_scrubber"))
        .fixed_pos(track.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(track.size(), Sense::click_and_drag());
            let engaged = resp.hovered() || resp.dragged();
            let t = crate::ui::motion::tween(ui.ctx(), resp.id.with("engaged"), engaged as u8 as f32, 0.15, crate::ui::motion::EASE);
            let p = ui.painter();
            let ink = if dark { Color32::WHITE } else { Color32::BLACK };
            let rail = Rect::from_center_size(Pos2::new(rect.right() - 10.0, rect.center().y), Vec2::new(4.0 + 2.0 * t, rect.height()));
            p.rect_filled(rail, 3, ink.gamma_multiply((20.0 + 30.0 * t) / 255.0));
            let travel = (rect.height() - thumb_h).max(1.0);
            let thumb_center = rect.top() + thumb_h * 0.5 + frac_now * travel;
            let thumb = Rect::from_center_size(Pos2::new(rect.right() - 10.0, thumb_center), Vec2::new(8.0 + 4.0 * t, thumb_h));
            p.rect_filled(thumb, 6, accent_color().gamma_multiply(0.7 + 0.3 * t));
            if let Some(ptr) = resp.interact_pointer_pos().or(resp.hover_pos()) {
                let f = ((ptr.y - rect.top() - thumb_h * 0.5) / travel).clamp(0.0, 1.0);
                if resp.dragged() || resp.clicked() || resp.is_pointer_button_down_on() {
                    new_pan = Some(hi - f * range);
                }
                if total > 1 {
                    let idx = scrub_page_at(f, total);
                    peek = Some((idx, Pos2::new(rect.left() - 8.0, ptr.y)));
                }
            }
        });
    if let Some(y) = new_pan
        && let Some(d) = app.active_doc_mut()
    {
        d.pan_y = y;
        ctx.request_repaint();
    }
    if let Some((i, anchor)) = peek
        && let Some(doc) = app.open_docs.get(app.active_tab)
        && let Some(page) = doc.notebook.pages.get(i)
        && ctx.input(|i| i.pointer.any_down())
    {
        // Keep the card on screen vertically.
        let y = anchor.y.clamp(canvas_rect.top() + 120.0, canvas_rect.bottom() - 120.0);
        show_scrub_card(ctx, Pos2::new(anchor.x, y), page, i, total);
    }
    let _ = active;
}

pub(super) fn show_step2a_overlays(ctx: &egui::Context, app: &mut NoteSysApp, canvas_rect: Rect) {
    // 1. Floating Document Search Pill (Ctrl+F)
    let search_open = app.active_doc().is_some_and(|d| d.doc_search_open);
    if search_open {
        let mut close_search = false;
        let mut jump_to: Option<usize> = None;
        if let Some(doc) = app.active_doc_mut() {
            doc.refresh_search();
        }
        egui::Area::new(egui::Id::new("floating_doc_search_bar"))
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(Pos2::new(canvas_rect.right() - 16.0, canvas_rect.top() + 52.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Popover, Margin::symmetric(12, 8), |ui| {
                    let Some(doc) = app.active_doc_mut() else { return };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let r = ui.add(egui::TextEdit::singleline(&mut doc.doc_search_query).hint_text("Search document\u{2026}").desired_width(170.0));
                        if r.changed() {
                            doc.doc_search_idx = 0;
                        }
                        ui.toggle_value(&mut doc.doc_search_case, "Aa").on_hover_text("Match case");
                        ui.toggle_value(&mut doc.doc_search_word, "ab").on_hover_text("Whole words");
                        ui.toggle_value(&mut doc.doc_search_regex, ".*").on_hover_text("Regular expression");
                        doc.refresh_search();
                        let count = doc.doc_search_hits.len();
                        let lbl = if let Some(err) = &doc.doc_search_err {
                            err.clone()
                        } else if doc.doc_search_query.is_empty() {
                            String::new()
                        } else if count == 0 {
                            "0 hits".into()
                        } else {
                            format!("{} of {}", doc.doc_search_idx.min(count - 1) + 1, count)
                        };
                        ui.label(RichText::new(lbl).size(11.5).color(text_secondary()));
                        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui.small_button("\u{25c0}").clicked()) && count > 0 {
                            doc.doc_search_idx = (doc.doc_search_idx + count - 1) % count;
                            jump_to = Some(doc.doc_search_hits[doc.doc_search_idx].page_index);
                        }
                        if (ui.small_button("\u{25b6}").clicked() || enter) && count > 0 {
                            doc.doc_search_idx = (doc.doc_search_idx + 1) % count;
                            jump_to = Some(doc.doc_search_hits[doc.doc_search_idx].page_index);
                        }
                        if dark_icon_button(ui, IconKind::Close, false, "Close search", 22.0).clicked() {
                            close_search = true;
                        }
                    });
                });
            });
        if let Some(p) = jump_to && let Some(doc) = app.active_doc_mut() {
            doc.go_to_page(p);
        }
        if close_search && let Some(doc) = app.active_doc_mut() {
            doc.doc_search_open = false;
        }
    }

    // 2. Quick Page Jumper (Ctrl+G or clicking page pill)
    if app.goto_dialog_open {
        let total = app.active_doc().map(|d| d.notebook.pages.len()).unwrap_or(1);
        let mut close_goto = false;
        let mut go_page: Option<usize> = None;
        egui::Area::new(egui::Id::new("floating_goto_dialog"))
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(Pos2::new(canvas_rect.center().x, canvas_rect.top() + 56.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 12, crate::ui::surfaces::Elevation::Popover, Margin::symmetric(12, 8), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Go to page (1-{total}):")).size(12.5).color(text_primary()));
                        let ed = ui.add(egui::TextEdit::singleline(&mut app.goto_page_text).desired_width(64.0));
                        ed.request_focus();
                        if let Ok(n) = app.goto_page_text.trim().parse::<usize>() && (1..=total).contains(&n) {
                            app.goto_preview = Some(n - 1);
                            if ui.input(|i| i.key_pressed(egui::Key::Enter)) || ui.button("Go").clicked() {
                                go_page = Some(n - 1);
                                close_goto = true;
                            }
                        } else if ui.button("Go").clicked() {
                            app.notify(format!("Enter a page number 1..={total}"));
                        }
                        if dark_icon_button(ui, IconKind::Close, false, "Close", 22.0).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape))
                        {
                            close_goto = true;
                        }
                    });
                });
            });
        if let Some(p) = go_page && let Some(doc) = app.active_doc_mut() {
            doc.go_to_page(p);
        }
        if close_goto {
            app.goto_dialog_open = false;
        }
    }

    // 3. Offline Dictionary Lookup Popover (Ctrl+Shift+D or menu)
    if app.dict_lookup_open {
        let mut close_dict = false;
        egui::Area::new(egui::Id::new("floating_dictionary_popover"))
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(Pos2::new(canvas_rect.left() + 14.0, canvas_rect.bottom() - 48.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                crate::ui::surfaces::frame(ui, 16, crate::ui::surfaces::Elevation::Popover, Margin::same(12), |ui| {
                    ui.set_width(300.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Dictionary").strong().size(13.5).color(text_primary()));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if dark_icon_button(ui, IconKind::Close, false, "Close", 22.0).clicked() {
                                close_dict = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::singleline(&mut app.dict_lookup_query).hint_text("Type a word (e.g. calibrated)\u{2026}").desired_width(276.0));
                    ui.add_space(8.0);
                    let q = app.dict_lookup_query.trim().to_owned();
                    if let Some(entry) = crate::engine::dictionary::lookup(&q) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(entry.headword).strong().size(14.0).color(accent_color()));
                            ui.label(RichText::new(entry.pos).italics().size(12.0).color(text_muted()));
                        });
                        ui.add_space(3.0);
                        ui.label(RichText::new(entry.definition).size(12.5).color(text_primary()));
                    } else if !q.is_empty() {
                        ui.label(RichText::new("No exact match in offline lexicon.").size(12.0).color(text_muted()));
                        let sugs = crate::engine::dictionary::suggest(&q, 5);
                        if !sugs.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for s in sugs {
                                    if ui.small_button(s.headword).clicked() {
                                        app.dict_lookup_query = s.headword.to_owned();
                                    }
                                }
                            });
                        }
                    } else {
                        ui.label(RichText::new("Look up definitions offline (500+ academic, scientific & drafting terms).").size(11.5).color(text_muted()));
                    }
                });
            });
        if close_dict {
            app.dict_lookup_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::scrub_page_at;

    #[test]
    fn scrubber_maps_track_height_to_pages() {
        assert_eq!(scrub_page_at(0.0, 10), 0);
        assert_eq!(scrub_page_at(1.0, 10), 9);
        assert_eq!(scrub_page_at(0.5, 11), 5);
        assert_eq!(scrub_page_at(-3.0, 10), 0);
        assert_eq!(scrub_page_at(7.0, 10), 9);
        assert_eq!(scrub_page_at(0.5, 1), 0);
        // Monotonic.
        let mut prev = 0;
        for i in 0..=100 {
            let p = scrub_page_at(i as f32 / 100.0, 37);
            assert!(p >= prev);
            prev = p;
        }
    }
}


/// What the pen will do, drawn under the hovering nib: a ring the size of the stroke for pens,
/// the true eraser radius, a crosshair for selection and shape tools.
pub fn reticle_kind(tool: ActiveTool) -> &'static str {
    match tool {
        ActiveTool::Pen => "pen",
        ActiveTool::Highlighter => "highlighter",
        ActiveTool::Eraser => "eraser",
        ActiveTool::TextBox | ActiveTool::StickyNote | ActiveTool::Image => "caret",
        ActiveTool::PanHand => "none",
        _ => "cross",
    }
}

pub(super) fn show_pen_reticle(ctx: &egui::Context, app: &NoteSysApp, canvas_rect: Rect) {
    if !app.tools.show_hover_preview || app.presentation_mode || app.settings_open || app.radial.is_some() || app.tools.read_only {
        return;
    }
    let kind = reticle_kind(app.tools.active_tool);
    let hover_pos = if app.pen.in_range {
        app.pen.pos
    } else {
        ctx.input(|i| i.pointer.hover_pos())
    };
    let Some(pos) = hover_pos else { return };
    if !canvas_rect.contains(pos) {
        return;
    }
    let over_canvas = ctx
        .layer_id_at(pos)
        .map(|l| l.order == egui::Order::Background)
        .unwrap_or(true);
    if !over_canvas {
        return;
    }

    // Hide the OS arrow cursor when using the pen over the canvas so only the dot is shown.
    if kind == "pen" {
        ctx.set_cursor_icon(egui::CursorIcon::None);
    }

    if app.pen.in_contact {
        return;
    }
    if !app.pen.in_range && kind != "pen" {
        return;
    }

    let Some(doc) = app.open_docs.get(app.active_tab) else { return };
    let ppm = BASE_PX_PER_MM * doc.zoom;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("pen_reticle")));
    let ink = EguiStroke::new(1.5_f32, accent_color());
    let live_p = if app.pen.in_range { 0.42 } else { 0.55 };
    let pulse = crate::ui::motion::pressure_pulse(ctx, egui::Id::new("pen_reticle_pulse"), live_p);
    match kind {
        "pen" => {
            let color = app.tools.active_pen_color().to_egui();
            let lum = (color.r() as f32 * 0.299 + color.g() as f32 * 0.587 + color.b() as f32 * 0.114) / 255.0;
            let halo = if lum < 0.5 {
                Color32::from_white_alpha(180)
            } else {
                Color32::from_black_alpha(140)
            };
            let base_px = (app.tools.active_pen_width() * ppm * 0.5).clamp(2.4, 8.0);
            let r = base_px * (0.78 + 0.45 * pulse);
            painter.circle_filled(pos, r, color);
            painter.circle_stroke(pos, r, EguiStroke::new(0.9_f32, halo));
            if pulse > 0.4 {
                painter.circle_stroke(pos, r + 2.2 * pulse, EguiStroke::new(1.0_f32, accent_color().gamma_multiply(0.35 * pulse)));
            }
        }
        "highlighter" => {
            let w = (app.tools.active_hl_width() * ppm).max(6.0);
            let r = Rect::from_center_size(pos, egui::Vec2::new(w * 0.4, w));
            painter.rect_filled(r, 2.0, app.tools.active_hl_color().to_egui().gamma_multiply(0.7));
            painter.rect_stroke(r, 2.0, ink, egui::StrokeKind::Outside);
        }
        "eraser" => {
            let r = (app.tools.active_eraser_radius() * ppm).max(4.0);
            painter.circle_filled(pos, r, Color32::from_white_alpha(70));
            painter.circle_stroke(pos, r, ink);
        }
        "caret" => {
            painter.line_segment([pos - egui::Vec2::new(0.0, 9.0), pos + egui::Vec2::new(0.0, 9.0)], ink);
            painter.line_segment([pos + egui::Vec2::new(-3.0, -9.0), pos + egui::Vec2::new(3.0, -9.0)], ink);
            painter.line_segment([pos + egui::Vec2::new(-3.0, 9.0), pos + egui::Vec2::new(3.0, 9.0)], ink);
        }
        "none" => {}
        _ => {
            painter.line_segment([pos - egui::Vec2::new(8.0, 0.0), pos + egui::Vec2::new(8.0, 0.0)], ink);
            painter.line_segment([pos - egui::Vec2::new(0.0, 8.0), pos + egui::Vec2::new(0.0, 8.0)], ink);
        }
    }
}

#[cfg(test)]
mod reticle_tests {
    use super::*;

    #[test]
    fn each_tool_gets_a_sensible_reticle() {
        assert_eq!(reticle_kind(ActiveTool::Pen), "pen");
        assert_eq!(reticle_kind(ActiveTool::Eraser), "eraser");
        assert_eq!(reticle_kind(ActiveTool::Highlighter), "highlighter");
        assert_eq!(reticle_kind(ActiveTool::Lasso), "cross");
        assert_eq!(reticle_kind(ActiveTool::TextBox), "caret");
        assert_eq!(reticle_kind(ActiveTool::PanHand), "none");
    }
}
