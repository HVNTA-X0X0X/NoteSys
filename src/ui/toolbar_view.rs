use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, Vec2,
};
use uuid::Uuid;

use crate::engine::eraser::EraserMode;
use crate::engine::intelligence::{
    MindMapNode, build_mind_map,
    generate_flashcards_from_notebook, solve_math_local,
};
use crate::engine::input::PressureCurve;
use crate::model::document::{
    PaperSize, PaperTemplate, PaperTheme, ScrollDirection,
};
use crate::model::ink::{PenTool, RgbaColor, ShapeKind, TextBox};
use crate::model::library::FlashcardDeck;

use super::icons::{IconKind, dark_icon_button, paint_icon, tab_bar_icon_button, toolbar_icon_button};
use super::state::{normalize_toolbar_order, 
    ActiveTool, AppScreen, ExportRangeMode, NoteSysApp, InsertPosition, LaserMode, RightDrawer,
};
use super::theme::*;

/// Row 1: Browser-style Document Tab Bar (deep navy `#1A3662`).
pub fn show_document_tab_bar(ctx: &egui::Context, app: &mut NoteSysApp) {
    if app.presentation_mode {
        return;
    }

    let tab_panel = egui::TopBottomPanel::top("document_tab_bar")
        .show_separator_line(false)
        .exact_height(40.0)
        .frame(
            Frame::new()
                .fill(tab_bar_bg())
                .inner_margin(Margin::symmetric(8, 0)),
        )
        .show(ctx, |ui| {
            let mut close_idx = None;
            let mut switch_idx = None;
            super::chrome::drag_region(ui, ui.max_rect());

            ui.horizontal_centered(|ui| {
                // Library Home Return Button
                if tab_bar_icon_button(ui, IconKind::Home, false, "Back to Library", 28.0).clicked()
                {
                    app.save_all_dirty_and_push_cloud(false);
                    app.screen = AppScreen::Library;
                    app.right_drawer = RightDrawer::None;
                }

                ui.add_space(4.0);

                // Flush GoodNotes-style connected tabs + gliding switch spring physics + overflow scroll
                let doc_count = app.open_docs.len();
                let tabs_width = (ui.available_width() - 316.0).max(80.0);
                let strip_id = ui.make_persistent_id("document_folder_tabs_strip");
                let spec = super::folder_tabs::FolderTabSpec::default();
                let indent = 6.0_f32;
                let tab_w = 176.0_f32;
                let tab_gap = 2.0_f32;
                let total_tabs_w = if doc_count == 0 {
                    0.0
                } else {
                    indent + doc_count as f32 * tab_w + (doc_count.saturating_sub(1)) as f32 * tab_gap + 8.0
                };

                let (strip_rect, _) = ui.allocate_exact_size(Vec2::new(tabs_width, 40.0), Sense::hover());
                let wheel_delta = if strip_rect.contains(ui.input(|i| i.pointer.hover_pos().unwrap_or_default())) {
                    ui.input(|i| {
                        let d = i.smooth_scroll_delta;
                        if d.x.abs() > d.y.abs() { -d.x } else { -d.y }
                    })
                } else {
                    0.0
                };
                let mut scroll_delta_req = wheel_delta;
                let (mut scroll_x, scroll_target, max_scroll) =
                    super::folder_tabs::smooth_tab_scroll(ui.ctx(), strip_id, total_tabs_w, tabs_width, 0.0);
                let (show_left, show_right, _) =
                    super::folder_tabs::overflow_metrics(total_tabs_w, tabs_width, scroll_target);
                let left_btn_t = super::motion::tween(ui.ctx(), strip_id.with("lbtn"), show_left as u8 as f32, 0.20, super::motion::EASE_OUT);
                let right_btn_t = super::motion::tween(ui.ctx(), strip_id.with("rbtn"), show_right as u8 as f32, 0.20, super::motion::EASE_OUT);

                let light_tabs = super::theme::tab_bar_is_light();
                let strip_bg = tab_bar_bg();
                let btn_fg = if light_tabs { text_primary() } else { tab_bar_icon_fg() };

                // Paint gliding GoodNotes connected active tab behind the active document
                if doc_count > 0 && app.active_tab < doc_count {
                    let act_x = strip_rect.left() + indent + app.active_tab as f32 * (tab_w + tab_gap) - scroll_x;
                    let target_rect = Rect::from_min_max(
                        Pos2::new(act_x, strip_rect.top() + 4.0),
                        Pos2::new(act_x + tab_w, strip_rect.bottom() + 1.0),
                    );
                    let active_slot = ui.new_child(egui::UiBuilder::new().max_rect(strip_rect));
                    super::folder_tabs::paint_gliding_connected_tab(
                        &active_slot,
                        strip_id,
                        strip_rect,
                        target_rect,
                        tab_active_bg(),
                    );
                }

                // Render individual tab contents clipped inside the strip
                let mut tabs_ui = ui.new_child(egui::UiBuilder::new().max_rect(strip_rect));
                tabs_ui.set_clip_rect(strip_rect);
                let pointer_pos = tabs_ui.input(|i| i.pointer.hover_pos());
                for idx in 0..doc_count {
                    let is_active = idx == app.active_tab;
                    let tx = strip_rect.left() + indent + idx as f32 * (tab_w + tab_gap) - scroll_x;
                    let tab_rect = Rect::from_min_max(
                        Pos2::new(tx, strip_rect.top() + 4.0),
                        Pos2::new(tx + tab_w, strip_rect.bottom() - 2.0),
                    );
                    if tab_rect.right() < strip_rect.left() - 24.0 || tab_rect.left() > strip_rect.right() + 24.0 {
                        continue;
                    }
                    let tab_id = strip_id.with(("tab_bg", idx));
                    let hovered = pointer_pos.is_some_and(|p| tab_rect.contains(p));
                    let hov_t = super::motion::hover_fade(tabs_ui.ctx(), tab_id, hovered && !is_active);
                    if !is_active && hov_t > 0.01 {
                        let inactive_hover = if light_tabs {
                            Color32::from_black_alpha((14.0 * hov_t) as u8)
                        } else {
                            Color32::from_white_alpha((16.0 * hov_t) as u8)
                        };
                        let cr = CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
                        tabs_ui.painter().rect_filled(tab_rect, cr, inactive_hover);
                    }

                    let mut open_doc_menu = false;
                    let mut chevron_resp: Option<egui::Response> = None;
                    let (doc_id, title_for_menu): (Uuid, String) = {
                        let d = &app.open_docs[idx];
                        let title = d.notebook.title.as_str();
                        let did = d.notebook.id;
                        let btn_sz = 20.0_f32;
                        let gap = 4.0_f32;
                        let inner_rect = tab_rect.shrink2(Vec2::new(10.0, 2.0));
                        let controls_w = if is_active { btn_sz * 2.0 + gap * 2.0 } else { btn_sz + gap };
                        let label_w = (inner_rect.width() - controls_w).max(36.0);

                        let mut item_ui = tabs_ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(inner_rect)
                                .layout(Layout::left_to_right(Align::Center)),
                        );
                        item_ui.spacing_mut().item_spacing.x = gap;
                        let text_col = if is_active {
                            if super::theme::is_dark() || light_tabs { text_primary() } else { Color32::WHITE }
                        } else if light_tabs {
                            text_secondary()
                        } else {
                            Color32::from_white_alpha(196)
                        };
                        let label = egui::Label::new(RichText::new(title).size(12.5).color(text_col)).truncate().sense(Sense::click());
                        let resp = item_ui.add_sized([label_w, 22.0], label).on_hover_text(title);
                        if resp.clicked() {
                            switch_idx = Some(idx);
                        }
                        if resp.middle_clicked() {
                            close_idx = Some(idx);
                        }
                        if is_active {
                            let chev = tab_bar_icon_button(&mut item_ui, super::icons::IconKind::ChevronDown, false, "Document menu", btn_sz);
                            if chev.clicked() {
                                open_doc_menu = true;
                            }
                            chevron_resp = Some(chev);
                        }
                        let close_btn = tab_bar_icon_button(&mut item_ui, super::icons::IconKind::Close, false, "Close tab", btn_sz);
                        if close_btn.clicked() {
                            super::motion_components::trigger_dust_delete(item_ui.ctx(), tab_rect, text_col);
                            close_idx = Some(idx);
                        }
                        (did, if is_active { title.to_owned() } else { String::new() })
                    };

                    if let Some(chevron) = chevron_resp {
                        let menu_id = ui.make_persistent_id(("doc_menu", doc_id));
                        if open_doc_menu {
                            ui.memory_mut(|m| m.toggle_popup(menu_id));
                        }
                        egui::popup_below_widget(
                            ui,
                            menu_id,
                            &chevron,
                            egui::PopupCloseBehavior::CloseOnClick,
                            |ui| {
                                ui.set_min_width(260.0);
                                let meta = app.library.notebooks.iter().find(|n| n.id == doc_id).cloned();
                                let folder_name = meta
                                    .as_ref()
                                    .and_then(|m| m.folder_id)
                                    .and_then(|fid| app.library.folders.iter().find(|f| f.id == fid).map(|f| f.name.clone()))
                                    .unwrap_or_else(|| "Documents".to_owned());
                                let pages = app.open_docs.get(idx).map(|d| d.notebook.pages.len()).unwrap_or(0);
                                let kind = app.open_docs.get(idx).map(|d| d.notebook.kind);
                                super::widgets::menu_title(ui, &title_for_menu);
                                super::widgets::group(ui, "", "", |ui| {
                                    super::widgets::row(ui, true, "Location", |ui| {
                                        ui.label(RichText::new(&folder_name).size(12.5).color(text_muted()));
                                    });
                                    super::widgets::row(ui, false, "Last Edit", |ui| {
                                        if let Some(m) = &meta {
                                            ui.label(RichText::new(super::library_view::friendly_date(m.modified_at)).size(12.5).color(text_muted()));
                                        }
                                    });
                                    super::widgets::row(ui, false, "Pages", |ui| {
                                        ui.label(RichText::new(pages.to_string()).size(12.5).color(text_muted()));
                                    });
                                    super::widgets::row(ui, false, "Scrolling", |ui| {
                                        if let Some(doc) = app.open_docs.get_mut(idx) {
                                            let mut h = doc.notebook.scroll_direction == ScrollDirection::Horizontal;
                                            if super::widgets::segmented(ui, &mut h, &[(false, "Vertical"), (true, "Horizontal")]) {
                                                doc.notebook.scroll_direction = if h { ScrollDirection::Horizontal } else { ScrollDirection::Vertical };
                                                doc.dirty = true;
                                            }
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                                if super::widgets::cmd_row(ui, super::icons::IconKind::TextBox, "Rename", false).clicked() {
                                    app.rename_target = Some((doc_id, false, title_for_menu.clone()));
                                }
                                if kind.is_some_and(|k| k != crate::model::document::DocumentKind::TextDocument) {
                                    let to_board = kind == Some(crate::model::document::DocumentKind::Notebook);
                                    let lbl = if to_board { "Convert to Whiteboard" } else { "Convert to Notebook" };
                                    if super::widgets::cmd_row(ui, super::icons::IconKind::Swap, lbl, false).clicked() {
                                        let target = if to_board { crate::model::document::DocumentKind::Whiteboard } else { crate::model::document::DocumentKind::Notebook };
                                        if let Some(doc) = app.open_docs.get_mut(idx) {
                                            doc.notebook.kind = target;
                                            doc.dirty = true;
                                        }
                                        if let Some(m) = app.library.notebooks.iter_mut().find(|n| n.id == doc_id) {
                                            m.kind = target;
                                        }
                                        app.persist_library();
                                    }
                                }
                                if super::widgets::cmd_row(ui, super::icons::IconKind::Folder, "Move to a Different Folder", false).clicked()
                                    && let Some(m) = &meta {
                                        app.move_target = Some((m.id, m.folder_id));
                                    }
                                if super::widgets::cmd_row(ui, super::icons::IconKind::Export, "Save now", false).clicked() {
                                    app.save_open_doc(idx);
                                    app.notify("Saved .notes archive");
                                }
                                if super::widgets::cmd_row(ui, super::icons::IconKind::SplitView, "Open in New Window", false).clicked() {
                                    app.save_open_doc(idx);
                                    if let Ok(exe) = std::env::current_exe() {
                                        let _ = std::process::Command::new(exe)
                                            .arg("--new-window")
                                            .arg(doc_id.to_string())
                                            .spawn();
                                    }
                                }
                            },
                        );
                    }
                }

                // Video 05/05: Smooth edge fade mask + growing `<` / `>` overflow scroll buttons
                if left_btn_t > 0.02 {
                    let fade_r = Rect::from_min_size(Pos2::new(strip_rect.left() + 24.0, strip_rect.top()), Vec2::new(18.0, strip_rect.height()));
                    super::folder_tabs::paint_edge_fade(tabs_ui.painter(), fade_r, strip_bg, true);
                    let l_rect = Rect::from_min_size(Pos2::new(strip_rect.left() + 2.0, strip_rect.top() + 6.0), Vec2::new(24.0, 24.0));
                    if super::folder_tabs::overflow_scroll_button(ui, strip_id.with("scroll_l"), l_rect, left_btn_t, true, spec, strip_bg, btn_fg) {
                        scroll_delta_req -= tab_w * 1.5;
                    }
                }
                if right_btn_t > 0.02 {
                    let fade_r = Rect::from_min_size(Pos2::new(strip_rect.right() - 44.0, strip_rect.top()), Vec2::new(18.0, strip_rect.height()));
                    super::folder_tabs::paint_edge_fade(tabs_ui.painter(), fade_r, strip_bg, false);
                    let r_rect = Rect::from_min_size(Pos2::new(strip_rect.right() - 26.0, strip_rect.top() + 6.0), Vec2::new(24.0, 24.0));
                    if super::folder_tabs::overflow_scroll_button(ui, strip_id.with("scroll_r"), r_rect, right_btn_t, false, spec, strip_bg, btn_fg) {
                        scroll_delta_req += tab_w * 1.5;
                    }
                }
                if let Some(next_idx) = switch_idx {
                    let target_x = indent + next_idx as f32 * (tab_w + tab_gap);
                    if target_x < scroll_x + 24.0 {
                        scroll_delta_req = (target_x - 24.0).max(0.0) - scroll_target;
                    } else if target_x + tab_w > scroll_x + tabs_width - 28.0 {
                        scroll_delta_req = (target_x + tab_w - tabs_width + 28.0).min(max_scroll) - scroll_target;
                    }
                }
                if scroll_delta_req.abs() > 0.01 {
                    let (nx, _, _) = super::folder_tabs::smooth_tab_scroll(ui.ctx(), strip_id, total_tabs_w, tabs_width, scroll_delta_req);
                    scroll_x = nx;
                    let _ = scroll_x;
                }

                // Right-side controls: Save Status pill, Command Morph, Offline status, Theme Morph, Split View & + New Quick Tab
                let light_tabs = super::theme::tab_bar_is_light();
                let icon_fg = if light_tabs { text_primary() } else { tab_bar_icon_fg() };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if light_tabs {
                        super::chrome::window_controls(ui);
                    } else {
                        super::chrome::window_controls_on_dark(ui);
                    }
                    ui.add_space(8.0);
                    if let Some((status, dirty)) = app.active_doc().map(|d| (d.save_status.clone(), d.dirty)) {
                        use super::state::SaveStatus;
                        use notesys_design_system::nsm::ControlStatus;
                        if let SaveStatus::Failed { ref error, .. } = status {
                            if super::nsm::button(
                                ui,
                                "top_save_retry",
                                None,
                                "Save failed · Retry",
                                super::nsm::ButtonVariant::Danger,
                                24.0,
                            )
                            .on_hover_text(error)
                            .clicked()
                            {
                                app.save_open_doc_async(app.active_tab);
                            }
                        } else if matches!(status, SaveStatus::Saving { .. }) {
                            super::nsm::status_badge(ui, ControlStatus::Loading, "Saving…");
                        } else if dirty {
                            super::nsm::status_badge(ui, ControlStatus::Idle, "Unsaved");
                        } else {
                            super::nsm::status_badge(ui, ControlStatus::Success, "Saved");
                        }
                    }
                    if super::nsm::icon_button(
                        ui,
                        "top_new_quick_tab",
                        IconKind::Plus,
                        false,
                        notesys_design_system::nsm::ButtonSize::Sm,
                        "New Quick Notebook Tab",
                    )
                    .clicked()
                    {
                        app.create_quick_scratchpad();
                    }
                    // Morphicons Sun <-> Moon Dark Mode quick-toggle
                    {
                        let dark_now = super::theme::is_dark();
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        super::morph_icons::paint_morph_icon(
                            ui,
                            r.shrink(4.0),
                            egui::Id::new("tab_bar_theme_morph"),
                            "sun",
                            "moon",
                            dark_now,
                            icon_fg,
                            notesys_design_system::morph_icon::SpringPreset::SMOOTH,
                        );
                        if resp
                            .on_hover_text(if dark_now { "Switch to light mode" } else { "Switch to dark mode" })
                            .clicked()
                        {
                            super::magic_ui::trigger_theme_reveal(ui.ctx(), r.center(), !dark_now);
                            app.tools.theme_mode = if dark_now { 1 } else { 2 };
                            app.notify(if app.tools.theme_mode == 2 { "Dark mode enabled" } else { "Light mode enabled" });
                        }
                    }
                    // Morphicons Cloud <-> CloudOff Offline status badge
                    {
                        let off_id = egui::Id::new("notesys_offline_mode");
                        let offline = ui.ctx().data(|d| d.get_temp::<bool>(off_id)).unwrap_or(false);
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                        super::morph_icons::paint_morph_icon(
                            ui,
                            r.shrink(4.0),
                            egui::Id::new("tab_bar_cloud_morph"),
                            "cloud",
                            "cloud-off",
                            offline,
                            if offline { text_muted() } else { accent_color() },
                            notesys_design_system::morph_icon::SpringPreset::SNAPPY,
                        );
                        if resp
                            .on_hover_text(if offline {
                                "Offline mode active (local OCR, search & queued sync)"
                            } else {
                                "Cloud sync ready (click to toggle offline mode)"
                            })
                            .clicked()
                        {
                            let next = !offline;
                            ui.ctx().data_mut(|d| d.insert_temp(off_id, next));
                            app.notify(if next {
                                "Switched to Offline mode — edits queued locally"
                            } else {
                                "Online sync enabled"
                            });
                        }
                    }
                    // Command Morph (Ctrl+K) quick trigger
                    if tab_bar_icon_button(ui, IconKind::Search, false, "Command Morph (Ctrl+K)", 28.0).clicked() {
                        super::command_palette::toggle(ui.ctx());
                    }

                    if !app.open_docs.is_empty()
                        && tab_bar_icon_button(
                            ui,
                            IconKind::SplitView,
                            app.split_view,
                            "Toggle Split Screen (Side-by-Side / Stacked)",
                            28.0,
                        )
                        .clicked()
                    {
                        app.split_view = !app.split_view;
                        app.split_focus_secondary = false;
                        if app.split_view {
                            let other = (0..app.open_docs.len())
                                .find(|&i| i != app.active_tab)
                                .unwrap_or(app.active_tab);
                            app.split_tab = Some(other);
                        }
                    }
                });
            });

            if let Some(i) = switch_idx {
                app.active_tab = i;
            }
            if let Some(i) = close_idx {
                app.close_tab(i);
            }
        });
    let _ = tab_panel;
}

/// Row 2: Signature Deep-Blue Primary Contextual Toolbar (Screenshots 5, 6, 7).
pub fn show_primary_toolbar(ctx: &egui::Context, app: &mut NoteSysApp) {
    if app.presentation_mode || app.open_docs.is_empty() {
        return;
    }
    if app
        .active_doc()
        .is_some_and(|d| d.notebook.kind == crate::model::document::DocumentKind::TextDocument)
    {
        return;
    }

    let tb_panel = egui::TopBottomPanel::top("primary_toolbar")
        .show_separator_line(false)
        .exact_height(60.0)
        .frame(
            Frame::new()
                .fill(toolbar_bg())
                .inner_margin(Margin::symmetric(8, 4)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                // LEFT CLUSTER: Sidebar, Search, Math/AI Assist, Read-Only Mode
                if toolbar_icon_button(
                    ui,
                    IconKind::Sidebar,
                    app.sidebar_open,
                    "Toggle Sidebar (Thumbnails / Bookmarks / Outline)",
                    44.0,
                )
                .clicked()
                {
                    app.sidebar_open = !app.sidebar_open;
                }

                let search_open = app.active_doc().map(|d| d.doc_search_open).unwrap_or(false);
                if toolbar_icon_button(
                    ui,
                    IconKind::Search,
                    search_open,
                    "Search in Document (Ctrl+F)",
                    44.0,
                )
                .clicked()
                    && let Some(doc) = app.active_doc_mut()
                {
                    doc.doc_search_open = !doc.doc_search_open;
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("focus_doc_search"), doc.doc_search_open));
                }

                // Third button: the page outline (the GPUI toolbar's "pages view").
                if toolbar_icon_button(
                    ui,
                    IconKind::SplitView,
                    app.sidebar_open && app.sidebar_tab == super::state::SidebarTab::Outline,
                    "Outline",
                    44.0,
                )
                .clicked()
                {
                    app.sidebar_open = true;
                    app.sidebar_tab = super::state::SidebarTab::Outline;
                }

                if toolbar_icon_button(
                    ui,
                    IconKind::Translate,
                    app.translate_open,
                    "Translate (Ctrl+Shift+T)",
                    44.0,
                )
                .clicked()
                {
                    app.open_translate(None);
                }

                let is_text_doc = app
                    .active_doc()
                    .is_some_and(|d| d.notebook.kind == crate::model::document::DocumentKind::TextDocument);

                // In Text Document mode, remove the redundant Pen/Highlighter/Shapes/Picture ink strip.
                if !is_text_doc {
                    ui.separator();
                }

                // CENTER CLUSTER: Primary Tools (Markup & Whiteboard only)
                let select_tool = |app: &mut NoteSysApp, tool: ActiveTool| {
                    app.tools.lasso_return = None;
                    if matches!(tool, ActiveTool::Pen | ActiveTool::Highlighter) {
                        app.tools.previous_pen_tool = tool;
                    }
                    app.tools.active_tool = tool;
                };

                if !is_text_doc {
                    let visible = normalize_toolbar_order(&app.tools.toolbar_order).iter().filter(|i| !app.tools.toolbar_hidden.contains(i)).count() as f32;
                    let width = visible * 44.0 + 17.0;
                    let target = ui.max_rect().center().x - width * 0.5 + 14.0;
                    let gap = (target - ui.cursor().left()).max(8.0);
                    ui.add_space(gap);
                } else if let Some(doc) = app.active_doc() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(&doc.notebook.title).size(13.0).strong().color(text_primary()));
                    ui.label(RichText::new("· Text Document").size(11.5).color(text_muted()));
                }
                let toolbar_items_owned = if is_text_doc { Vec::new() } else { normalize_toolbar_order(&app.tools.toolbar_order) };
                let dock_bg = ui.painter().add(egui::Shape::Noop);
                let dock_highlight = ui.painter().add(egui::Shape::Noop);
                let mut dock_rect = egui::Rect::NOTHING;
                let mut hovered = None;
                let mut active_tool_rect: Option<egui::Rect> = None;
                let mut dock_button = |ui: &mut egui::Ui, icon, active, tooltip, size, label, shortcut| {
                    let response = super::icons::dock_icon_button(ui, icon, active, tooltip, size);
                    dock_rect = dock_rect.union(response.rect);
                    if active {
                        active_tool_rect = Some(response.rect);
                    }
                    super::kit_widgets::track_tooltip(&response, label);
                    if response.hovered() && !super::motion::touch(ui.ctx()) {
                        hovered = Some(super::motion_components::DockHover { rect: response.rect, label, shortcut });
                    }
                    response
                };
                for item in toolbar_items_owned {
                    if app.tools.toolbar_hidden.contains(&item) {
                        continue;
                    }
                    match item {
                        0 => {
                        if dock_button(
                            ui,
                            IconKind::Pen,
                            app.tools.active_tool == ActiveTool::Pen,
                            "Pen (Fountain / Ballpoint / Brush / Pencil) [P]",
                            40.0, "Pen", "P",
                        )
                        .clicked()
                        {
                            if app.tools.active_tool == ActiveTool::Pen {
                                app.tools.show_pen_popover = !app.tools.show_pen_popover;
                            } else {
                                select_tool(app, ActiveTool::Pen);
                                app.tools.show_pen_popover = false;
                            }
                        }
                        }
                        1 => {
                        if dock_button(
                            ui,
                            IconKind::Eraser,
                            app.tools.active_tool == ActiveTool::Eraser,
                            "Vector Eraser (Precision / Whole-Stroke / Highlighter-Only) [E]",
                            40.0, "Eraser", "E",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::Eraser);
                        }
                        }
                        2 => {
                        if dock_button(
                            ui,
                            IconKind::Highlighter,
                            app.tools.active_tool == ActiveTool::Highlighter,
                            "Highlighter (Underlay Layer + Straight Line) [H]",
                            40.0, "Highlighter", "H",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::Highlighter);
                        }
                        }
                        3 => {
                        if dock_button(
                            ui,
                            IconKind::Shapes,
                            app.tools.active_tool == ActiveTool::Shapes,
                            "Geometric Shapes [S]",
                            40.0, "Shapes", "S",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::Shapes);
                        }
                        }
                        4 => {
                        if dock_button(
                            ui,
                            IconKind::Lasso,
                            app.tools.active_tool == ActiveTool::Lasso,
                            "Freehand Lasso Selection [L]",
                            40.0, "Lasso", "L",
                        )
                        .clicked()
                        {
                            if app.tools.active_tool == ActiveTool::Lasso {
                                app.tools.show_pen_popover = !app.tools.show_pen_popover;
                            } else {
                                select_tool(app, ActiveTool::Lasso);
                            }
                        }
                        ui.separator();
                        }
                        5 => {
                        if dock_button(
                            ui,
                            IconKind::Elements,
                            app.tools.active_tool == ActiveTool::Elements
                                || app.right_drawer == RightDrawer::ElementsLibrary,
                            "Elements (Reusable Stickers & Stamps)",
                            40.0, "Elements", "",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::Elements);
                            app.right_drawer = if app.right_drawer == RightDrawer::ElementsLibrary {
                                RightDrawer::None
                            } else {
                                RightDrawer::ElementsLibrary
                            };
                        }
                        }
                        6 => {
                        if dock_button(
                            ui,
                            IconKind::Image,
                            app.tools.active_tool == ActiveTool::Image,
                            "Insert Image",
                            40.0, "Image", "",
                        )
                        .clicked()
                        {
                            app.insert_image_into_active_page();
                        }
                        }
                        7 => {
                        if dock_button(
                            ui,
                            IconKind::TextBox,
                            app.tools.active_tool == ActiveTool::TextBox,
                            "Rich Text Box [T]",
                            40.0, "Text box", "T",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::TextBox);
                        }
                        }
                        8 => {
                        if dock_button(
                            ui,
                            IconKind::StickyNote,
                            app.tools.active_tool == ActiveTool::StickyNote,
                            "Sticky Note & Comments",
                            40.0, "Comments", "",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::StickyNote);
                        }
                        }
                        9 => {
                        if dock_button(
                            ui,
                            IconKind::Tape,
                            app.tools.active_tool == ActiveTool::Tape,
                            "Study Occlusion Tape (Tap to Reveal)",
                            40.0, "Study tape", "",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::Tape);
                        }
                        }
                        10 => {
                        if dock_button(
                            ui,
                            IconKind::Laser,
                            app.tools.active_tool == ActiveTool::LaserPointer,
                            "Laser Pointer (Dot / 1.5s Fading Ribbon)",
                            40.0, "Laser", "",
                        )
                        .clicked()
                        {
                            select_tool(app, ActiveTool::LaserPointer);
                        }

                        }
                        11 => {
                        let is_rec = app.audio.is_recording();
                        let acc_id = egui::Id::new("accessories_menu_open");
                        let mic = dock_button(
                            ui,
                            IconKind::Accessories,
                            is_rec || app.ruler.visible || app.zoom_window.open,
                            if is_rec { "Stop recording" } else { "Accessories: audio, ruler, zoom window" },
                            40.0, "Accessories", "",
                        );
                        if mic.clicked() {
                            if is_rec {
                                toggle_audio_recording(app);
                            } else {
                                let open: bool = ui.data(|d| d.get_temp(acc_id)).unwrap_or(false);
                                ui.data_mut(|d| d.insert_temp(acc_id, !open));
                                ui.data_mut(|d| d.insert_temp(egui::Id::new("accessories_anchor"), mic.rect));
                            }
                        }
                        }
                        _ => {}
                    }
                }

                if dock_rect.is_positive() {
                    super::motion_components::paint_morph_dock(ui, dock_rect.expand2(egui::vec2(3.0, 2.0)), dock_bg, dock_highlight, hovered);
                    if let Some(ar) = active_tool_rect {
                        let pid = egui::Id::new("toolbar_active_tool_slide");
                        let mut spring = ui.ctx().data(|d| {
                            d.get_temp::<super::kit_widgets::Spring1D>(pid)
                        }).unwrap_or_else(|| super::kit_widgets::Spring1D::new(ar.center().x, 360.0, 28.0));
                        let dt = ui.ctx().input(|i| i.stable_dt);
                        if super::motion::reduced(ui.ctx()) {
                            spring.value = ar.center().x;
                        } else if spring.step(ar.center().x, dt) {
                            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
                        }
                        ui.ctx().data_mut(|d| d.insert_temp(pid, spring));
                        let pill = egui::Rect::from_center_size(
                            egui::pos2(spring.value, ar.bottom() - 2.0),
                            egui::vec2(18.0, 2.5),
                        );
                        ui.painter().rect_filled(pill, CornerRadius::same(2), accent_color());
                    }
                }

                // RIGHT CLUSTER: Add Page, Share/Export, Presentation Mode, More Page Options
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toolbar_icon_button(
                        ui,
                        IconKind::MoreDots,
                        app.right_drawer == RightDrawer::PageOptions,
                        "Page Options (Bookmark, Rotate, Duplicate, Template, Clear)",
                        44.0,
                    )
                    .clicked()
                    {
                        app.right_drawer = if app.right_drawer == RightDrawer::PageOptions {
                            RightDrawer::None
                        } else {
                            RightDrawer::PageOptions
                        };
                    }

                    if toolbar_icon_button(
                        ui,
                        IconKind::Export,
                        app.right_drawer == RightDrawer::ShareExport,
                        "Share & Export (Vector PDF / .notes Archive)",
                        44.0,
                    )
                    .clicked()
                    {
                        app.right_drawer = if app.right_drawer == RightDrawer::ShareExport {
                            RightDrawer::None
                        } else {
                            RightDrawer::ShareExport
                        };
                    }

                    if toolbar_icon_button(
                        ui,
                        IconKind::AddPage,
                        app.add_page_open,
                        "Add Page (Before / After / Last Page)",
                        44.0,
                    )
                    .clicked()
                    {
                        app.add_page_open = !app.add_page_open;
                        if app.add_page_open {
                            app.right_drawer = RightDrawer::None;
                        }
                    }

                    // Docked Knowledge drawer (Blocks, Live Backlinks/Graph, Databases)
                    if toolbar_icon_button(
                        ui,
                        IconKind::Page,
                        app.right_drawer == RightDrawer::Knowledge,
                        "Knowledge (Blocks, Links & Graph, Databases)",
                        44.0,
                    )
                    .clicked()
                    {
                        app.right_drawer = if app.right_drawer == RightDrawer::Knowledge {
                            RightDrawer::None
                        } else {
                            app.sync_knowledge_index();
                            RightDrawer::Knowledge
                        };
                    }

                    // Record audio, as in the GPUI toolbar's right cluster.
                    let recording = app.audio.is_recording();
                    if toolbar_icon_button(ui, IconKind::Mic, recording, if recording { "Stop recording" } else { "Record audio" }, 44.0).clicked() {
                        toggle_audio_recording(app);
                    }

                    // Focus Flight (Pomo Flight) compact card & live map launcher.
                    let flight_on = app.study.flight.is_panel_open() || app.study.flight.is_active();
                    let flight_button = toolbar_icon_button(ui, IconKind::Airplane, flight_on, "Focus Flight", 44.0);
                    app.study.flight.toolbar_anchor(flight_button.rect);
                    if let Some(seconds) = app.study.flight.countdown_seconds() {
                        let pill = egui::Rect::from_center_size(
                            flight_button.rect.center_bottom() - egui::vec2(0.0, 4.0),
                            egui::vec2(47.0, 14.0),
                        );
                        ui.painter().rect_filled(pill, 7, bg_popover());
                        let mut tbuf = [0u8; 8];
                        let tstr = format_mm_ss_inline(seconds, &mut tbuf);
                        ui.painter().text(pill.center(), egui::Align2::CENTER_CENTER, tstr, egui::FontId::monospace(10.0), accent_color());
                    }
                    if flight_button.clicked() {
                        app.study.flight.toggle_panel();
                    }
                });
            });
        });

    bar_shadow(ctx, tb_panel.response.rect, "toolbar_shadow");

    // Optional Audio-Synced Ink status / playback strip
    show_audio_bar_if_active(ctx, app);

    // Optional In-Document Search strip
    show_in_doc_search_bar(ctx, app);
}

/// Height of every control row in the floating tool pill.
const PILL_ROW_H: f32 = 38.0;

/// A plain text label in the pill, centred in the row (a bare `ui.label` sits on the row's top edge
/// when it is the first thing in it).
fn pill_label(ui: &mut Ui, text: RichText) {
    let galley = egui::WidgetText::from(text.clone()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let w = galley.size().x + 2.0;
    ui.add_sized(Vec2::new(w, PILL_ROW_H), egui::Label::new(text).selectable(false).wrap_mode(egui::TextWrapMode::Extend));
}

/// Floating Black Pill Dynamic Tool Properties Bar (matching Screenshots 5, 12, 13, 15).
pub fn show_floating_tool_pill(ctx: &egui::Context, app: &mut NoteSysApp, canvas_rect: Rect) {
    if app.presentation_mode
        || app.open_docs.is_empty()
        || app.active_doc().is_some_and(|d| d.notebook.kind == crate::model::document::DocumentKind::TextDocument)
        || app.settings_open
        || app.import_sheet.is_some()
        || app.export_sheet.is_some()
        || app.toolbar_customize_open
        || app.add_page_open
        || app.translate_open
    {
        return;
    }

    // Snap-to-edge state (0=Top, 1=Bottom, 2=Left, 3=Right) with smooth spring-glide transition
    let edge_id = egui::Id::new("floating_tool_pill_snap_edge");
    let spring_pos_id = edge_id.with("spring_xy");
    let mut snap_edge: u8 = ctx.data(|d| d.get_temp::<u8>(edge_id)).unwrap_or(0);
    let (pivot, target_pos, max_pill_width) = match snap_edge {
        1 => (
            egui::Align2::CENTER_BOTTOM,
            Pos2::new(canvas_rect.center().x, canvas_rect.bottom() - 12.0),
            (canvas_rect.width() - 220.0).max(180.0),
        ),
        2 => (
            egui::Align2::LEFT_CENTER,
            Pos2::new(canvas_rect.left() + 12.0, canvas_rect.center().y),
            212.0_f32.min((canvas_rect.width() * 0.35).max(152.0)),
        ),
        3 => (
            egui::Align2::RIGHT_CENTER,
            Pos2::new(canvas_rect.right() - 12.0, canvas_rect.center().y),
            212.0_f32.min((canvas_rect.width() * 0.35).max(152.0)),
        ),
        _ => (
            egui::Align2::CENTER_TOP,
            Pos2::new(canvas_rect.center().x, canvas_rect.top() + 8.0),
            (canvas_rect.width() - 24.0).max(160.0),
        ),
    };

    let anchor_pos = if super::motion::reduced(ctx) {
        target_pos
    } else {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.033);
        let (mut sx, mut sy, prev_edge) = ctx
            .data(|d| d.get_temp::<(super::kit_widgets::Spring1D, super::kit_widgets::Spring1D, u8)>(spring_pos_id))
            .unwrap_or_else(|| {
                (
                    super::kit_widgets::Spring1D::new(target_pos.x, 380.0, 28.0),
                    super::kit_widgets::Spring1D::new(target_pos.y, 380.0, 28.0),
                    snap_edge,
                )
            });
        // Snap immediately when canvas resizes on the same edge; spring-glide only on edge transitions.
        if prev_edge == snap_edge && (sx.value - target_pos.x).abs() < 2.0 && (sy.value - target_pos.y).abs() < 2.0 && sx.velocity.abs() < 1.0 && sy.velocity.abs() < 1.0 {
            sx.value = target_pos.x;
            sy.value = target_pos.y;
            sx.velocity = 0.0;
            sy.velocity = 0.0;
        } else {
            let moving = sx.step(target_pos.x, dt) | sy.step(target_pos.y, dt);
            if moving {
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
            }
        }
        ctx.data_mut(|d| d.insert_temp(spring_pos_id, (sx, sy, snap_edge)));
        Pos2::new(sx.value, sy.value)
    };

    let pill_area = egui::Area::new(egui::Id::new("floating_tool_properties_pill"))
        .pivot(pivot)
        .fixed_pos(anchor_pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let pill = super::surfaces::frame(ui, 20, super::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                    ui.set_max_width(max_pill_width - 16.0);
                    ui.spacing_mut().interact_size.y = PILL_ROW_H;
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.horizontal_wrapped(|ui| {
                        let edge_lbl = match snap_edge { 1 => "↓", 2 => "←", 3 => "→", _ => "↑" };
                        if ui
                            .add(egui::Button::new(RichText::new(edge_lbl).size(11.0).color(text_muted())).frame(false))
                            .on_hover_text("Snap toolbar edge (Top / Bottom / Left / Right)")
                            .clicked()
                        {
                            snap_edge = (snap_edge + 1) % 4;
                            ctx.data_mut(|d| d.insert_temp(edge_id, snap_edge));
                        }
                        if app.tools.read_only {
                            ui.label(
                                RichText::new("Read-Only Mode — Drag to scroll")
                                    .size(12.0)
                                    .color(text_secondary()),
                            );
                            if ui.small_button("Edit").clicked() {
                                app.tools.read_only = false;
                            }
                            return;
                        }
                        match app.tools.active_tool {
                        ActiveTool::Pen => show_pen_pill_contents(ui, app, max_pill_width),
                        ActiveTool::Highlighter => show_highlighter_pill_contents(ui, app),
                        ActiveTool::Eraser => show_eraser_pill_contents(ui, app),
                        ActiveTool::Tape => show_tape_pill_contents(ui, app),
                        ActiveTool::Shapes => show_shapes_pill_contents(ui, app),
                        ActiveTool::StickyNote => show_sticky_pill_contents(ui, app),
                        ActiveTool::TextBox => show_textbox_pill_contents(ui, app),
                        ActiveTool::LaserPointer => show_laser_pill_contents(ui, app),
                        ActiveTool::Measure => show_measure_pill_contents(ui, app),
                        ActiveTool::Redact => {
                            ui.label(RichText::new("Drag box to redact").size(12.0).color(text_secondary()));
                            if ui.small_button("Options\u{2026}").clicked() {
                                app.pdf_ops_open = true;
                            }
                        }
                        ActiveTool::Lasso => {
                            let mut mode = app.tools.lasso_rect;
                            if super::widgets::segmented(ui, &mut mode, &[(false, "Freehand"), (true, "Rectangle")]) {
                                app.tools.lasso_rect = mode;
                            }
                            ui.add_space(4.0);
                            if super::icons::dark_icon_button(ui, IconKind::Gear, app.tools.show_pen_popover, "Lasso options", 28.0).clicked() {
                                app.tools.show_pen_popover = !app.tools.show_pen_popover;
                            }
                        }
                        ActiveTool::Elements => {
                            ui.label(
                                RichText::new("Elements: Pick a sticker in right panel, then click page to stamp")
                                    .size(12.0)
                                    .color(text_secondary()),
                            );
                        }
                        _ => {
                            ui.label(
                                RichText::new("Pan / Hand Mode: Drag to pan, Ctrl+Wheel to zoom")
                                    .size(12.0)
                                    .color(text_secondary()),
                            );
                        }
                        }
                    });
                });
            let _ = pill;
        });

    let pill_r = pill_area.response.rect;
    let (popover_pivot, popover_anchor, slide_dir, avail_h) = match snap_edge {
        1 => {
            let cx = pill_r.center().x.clamp(
                canvas_rect.left() + 148.0,
                (canvas_rect.right() - 148.0).max(canvas_rect.left() + 148.0),
            );
            let py = (pill_r.top() - 8.0).max(canvas_rect.top() + 80.0);
            (egui::Align2::CENTER_BOTTOM, Pos2::new(cx, py), Vec2::new(0.0, 12.0), py - canvas_rect.top() - 16.0)
        }
        2 => {
            let px = (pill_r.right() + 8.0).min(canvas_rect.right() - 280.0).max(canvas_rect.left() + 12.0);
            let py = canvas_rect.top() + 16.0;
            (egui::Align2::LEFT_TOP, Pos2::new(px, py), Vec2::new(-12.0, 0.0), canvas_rect.height() - 32.0)
        }
        3 => {
            let px = (pill_r.left() - 8.0).max(canvas_rect.left() + 280.0).min(canvas_rect.right() - 12.0);
            let py = canvas_rect.top() + 16.0;
            (egui::Align2::RIGHT_TOP, Pos2::new(px, py), Vec2::new(12.0, 0.0), canvas_rect.height() - 32.0)
        }
        _ => {
            let cx = pill_r.center().x.clamp(
                canvas_rect.left() + 148.0,
                (canvas_rect.right() - 148.0).max(canvas_rect.left() + 148.0),
            );
            let py = pill_r.bottom() + 8.0;
            (egui::Align2::CENTER_TOP, Pos2::new(cx, py), Vec2::new(0.0, -12.0), ctx.screen_rect().height() - py - 24.0)
        }
    };

    // Tool popover: live preview plus every setting that changes how the tool draws.
    if app.tools.show_pen_popover
        && matches!(app.tools.active_tool, ActiveTool::Pen | ActiveTool::Highlighter | ActiveTool::Eraser)
    {
        let pop = super::motion::popover_progress(ctx, egui::Id::new("pen_settings_popover"), true);
        let slide = slide_dir * (1.0 - pop.min(1.0));
        egui::Area::new(egui::Id::new("pen_settings_popover"))
            .pivot(popover_pivot)
            .fixed_pos(popover_anchor + slide)
            .constrain_to(ctx.screen_rect().shrink(8.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                let max_h = avail_h.max(240.0);
                super::surfaces::frame(ui, 24, super::surfaces::Elevation::Popover, Margin::same(16), |ui| {
                    egui::ScrollArea::vertical().max_height(max_h - 32.0).min_scrolled_height(max_h - 32.0).auto_shrink([true, false]).show(ui, |ui| {
                        show_tool_popover_contents(ui, app);
                    });
                });
            });
    }

    // Lasso Tool popover: selection type and which kinds of object the lasso picks up.
    if app.tools.show_pen_popover && app.tools.active_tool == ActiveTool::Lasso {
        let pop = super::motion::popover_progress(ctx, egui::Id::new("lasso_popover"), true);
        let slide = slide_dir * (1.0 - pop.min(1.0));
        egui::Area::new(egui::Id::new("lasso_popover"))
            .pivot(popover_pivot)
            .fixed_pos(popover_anchor + slide)
            .constrain_to(ctx.screen_rect().shrink(8.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, Margin::same(12), |ui| {
                    ui.set_width(260.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Lasso Tool").strong().size(14.0).color(text_primary()));
                    });
                    super::widgets::section_label(ui, "Lasso type");
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let cw = (ui.available_width() - 8.0) / 2.0;
                        for (rect_mode, label, icon) in [(true, "Rectangular", IconKind::Shapes), (false, "Freehand", IconKind::Lasso)] {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(cw, 64.0), Sense::click());
                            let on = app.tools.lasso_rect == rect_mode;
                            ui.painter().rect_filled(r, 10.0, if on { card_fill() } else { fill_soft() });
                            if on {
                                ui.painter().rect_stroke(r, 10.0, Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
                            }
                            paint_icon(ui.painter(), Rect::from_center_size(Pos2::new(r.center().x, r.center().y - 9.0), Vec2::splat(20.0)), icon, if on { accent_color() } else { text_secondary() });
                            ui.painter().text(Pos2::new(r.center().x, r.bottom() - 12.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), text_primary());
                            if resp.clicked() {
                                app.tools.lasso_rect = rect_mode;
                            }
                        }
                    });
                    super::widgets::section_label(ui, "Cleanup");
                    ui.horizontal(|ui| {
                        let tab = app.active_tab;
                        if ui.button("Align Baseline").clicked()
                            && let Some(doc) = app.open_docs.get_mut(tab)
                        {
                            let p_idx = doc.lasso.page_index;
                            let sel = doc.lasso.clone();
                            if let Some(pg) = doc.notebook.pages.get_mut(p_idx)
                                && crate::engine::lasso::align_strokes_to_baseline(pg, &sel, None)
                            {
                                doc.dirty = true;
                            }
                        }
                        if ui.button("Even Spacing").clicked()
                            && let Some(doc) = app.open_docs.get_mut(tab)
                        {
                            let p_idx = doc.lasso.page_index;
                            let sel = doc.lasso.clone();
                            if let Some(pg) = doc.notebook.pages.get_mut(p_idx)
                                && crate::engine::lasso::normalize_stroke_spacing(pg, &sel)
                            {
                                doc.dirty = true;
                            }
                        }
                    });
                    super::widgets::section_label(ui, "Included in selection");
                    super::widgets::group(ui, "", "", |ui| {
                        super::widgets::row(ui, true, "Handwriting", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.strokes); });
                        super::widgets::row(ui, false, "Images", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.images); });
                        super::widgets::row(ui, false, "Shapes", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.shapes); });
                        super::widgets::row(ui, false, "Arrows", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.arrows); });
                        super::widgets::row(ui, false, "Tape", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.tape); });
                        super::widgets::row(ui, false, "Equations", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.equations); });
                        super::widgets::row(ui, false, "Text Boxes", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.text_boxes); });
                        super::widgets::row(ui, false, "Sticky Notes", |ui| { super::widgets::switch(ui, &mut app.tools.lasso_filter.sticky_notes); });
                    });
                });
            });
    }

    // Custom Color Wheel & Hex Input Popover
    if app.tools.show_color_popover {
        let pop = super::motion::popover_progress(ctx, egui::Id::new("color_wheel_popover"), true);
        let slide = slide_dir * (1.0 - pop.min(1.0));
        egui::Area::new(egui::Id::new("color_wheel_popover"))
            .pivot(popover_pivot)
            .fixed_pos(popover_anchor + slide)
            .constrain_to(ctx.screen_rect().shrink(8.0))
            .order(egui::Order::Tooltip)
            .show(ctx, |ui| {
                super::surfaces::frame(ui, 24, super::surfaces::Elevation::Popover, Margin::same(16), |ui| {
                        ui.set_width(240.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Custom Color").strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Close, false, "Close", 32.0).clicked() {
                                    app.tools.show_color_popover = false;
                                }
                            });
                        });
                        let active_slot = if app.tools.active_tool == ActiveTool::Highlighter {
                            &mut app.tools.hl_colors[app.tools.hl_color_idx]
                        } else {
                            &mut app.tools.pen_colors[app.tools.pen_color_idx]
                        };
                        let mut hsva = super::kit_widgets::Hsva::from_rgb(
                            active_slot.r,
                            active_slot.g,
                            active_slot.b,
                            active_slot.a,
                        );
                        if super::kit_widgets::color_picker(ui, &mut hsva) {
                            let c32 = hsva.to_color32();
                            let new_c = RgbaColor::from_egui(c32);
                            *active_slot = if app.tools.active_tool == ActiveTool::Highlighter {
                                new_c.with_alpha(92)
                            } else {
                                new_c
                            };
                            app.tools.hex_input = active_slot.to_hex();
                        }
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("Hex:");
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut app.tools.hex_input)
                                    .desired_width(90.0),
                            );
                            if (resp.changed() || ui.small_button("Apply").clicked())
                                && let Some(parsed) = RgbaColor::from_hex(&app.tools.hex_input)
                            {
                                *active_slot = if app.tools.active_tool == ActiveTool::Highlighter {
                                    parsed.with_alpha(92)
                                } else {
                                    parsed
                                };
                            }
                        });
                    });
            });
    }
}

/// The Procreate pen: pick one of the imported brushes from a drop-down that shows how each one
/// draws, import more, remove one, or open the folder they live in. The pen's own thickness,
/// opacity, pressure, tilt and stabilisation settings (below) apply to the chosen brush.
fn procreate_group(ui: &mut Ui, app: &mut NoteSysApp) {
    use super::preview::{brush_thumb, paint_brush_thumb};
    super::widgets::group(ui, "PROCREATE BRUSH", "", |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.add_space(4.0);
        let imported = crate::model::brushes::list();
        if imported.is_empty() {
            ui.label(RichText::new("No Procreate brushes yet. Import a .brush or .brushset file and it appears here.").size(12.0).color(text_muted()));
        } else {
            let current = app.tools.procreate_brush.filter(|id| imported.iter().any(|(i, _)| i == id)).or_else(|| imported.first().map(|(i, _)| *i));
            if app.tools.procreate_brush != current {
                app.tools.procreate_brush = current;
            }
            let name = current.and_then(|id| imported.iter().find(|(i, _)| *i == id).map(|(_, n)| n.clone())).unwrap_or_default();
            // How the chosen brush looks.
            let (card, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
            let thumb = current.and_then(|id| brush_thumb(ui.ctx(), id));
            paint_brush_thumb(ui.painter(), card, thumb.as_ref(), false);
            let mut pick: Option<Uuid> = None;
            // The drop-down is drawn inline: the pen popover sits above ordinary pop-ups, so a
            // floating combo list would open underneath it.
            let open_id = egui::Id::new("procreate_list_open");
            let mut open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
            let head = ui.add_sized([ui.available_width() - 8.0, 30.0], egui::Button::new(RichText::new(name).size(13.0)));
            paint_icon(ui.painter(), Rect::from_center_size(Pos2::new(head.rect.right() - 16.0, head.rect.center().y), Vec2::splat(14.0)), if open { IconKind::ChevronUp } else { IconKind::ChevronDown }, text_secondary());
            if head.clicked() {
                open = !open;
            }
            if open {
                egui::ScrollArea::vertical().id_salt("procreate_list").max_height(250.0).show(ui, |ui| {
                    for (id, nm) in &imported {
                        let (row, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 60.0), Sense::click());
                        let sel = current == Some(*id);
                        if resp.hovered() {
                            ui.painter().rect_filled(row, 8, ui.visuals().widgets.hovered.bg_fill);
                        }
                        let cardr = Rect::from_min_size(row.min + Vec2::new(2.0, 3.0), Vec2::new(row.width() * 0.42, row.height() - 6.0));
                        paint_brush_thumb(ui.painter(), cardr, brush_thumb(ui.ctx(), *id).as_ref(), sel);
                        ui.painter().with_clip_rect(row).text(Pos2::new(cardr.right() + 8.0, row.center().y), egui::Align2::LEFT_CENTER, nm, egui::FontId::proportional(12.5), if sel { accent_color() } else { text_primary() });
                        if resp.clicked() {
                            pick = Some(*id);
                            open = false;
                        }
                    }
                });
            }
            ui.data_mut(|d| d.insert_temp(open_id, open));
            if let Some(id) = pick {
                app.tools.procreate_brush = Some(id);
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Import\u{2026}").clicked()
                && let Some(paths) = rfd::FileDialog::new().add_filter("Procreate brushes", &["brush", "brushset"]).pick_files()
            {
                for p in paths {
                    app.import_brush_file(&p);
                }
            }
            if let Some(id) = app.tools.procreate_brush
                && imported.iter().any(|(i, _)| *i == id)
                && ui.button("Remove").on_hover_text("Remove this brush from the library").clicked()
            {
                crate::model::brushes::remove_from_library(id);
                app.tools.procreate_brush = None;
            }
            if ui.button("Open folder").clicked() {
                super::settings::open_folder(&crate::model::brushes::brushes_dir());
            }
        });
        ui.label(RichText::new(format!("Stored in {}", crate::model::brushes::brushes_dir().display())).size(11.0).color(text_muted()));
        ui.add_space(2.0);
    });
}

const PEN_CHOICES: [(PenTool, IconKind, &str, &str); 7] = [
    (PenTool::FountainPen, IconKind::FountainNib, "Fountain pen", "Pressure and speed change line width"),
    (PenTool::BallpointPen, IconKind::BallpointNib, "Ballpoint pen", "Mostly uniform lines"),
    (PenTool::BrushPen, IconKind::BrushNib, "Brush pen", "Wide pressure range and tapered strokes"),
    (PenTool::Pencil, IconKind::PencilNib, "Pencil", "Textured graphite"),
    (PenTool::Fineliner, IconKind::FinelinerNib, "Fineliner", "Precise, constant-width lines"),
    (PenTool::Calligraphy, IconKind::CalligraphyNib, "Calligraphy pen", "Angled chisel nib"),
    (PenTool::Pencil, IconKind::ProcreateNib, "Imported brush", "Uses a brush from your Procreate library"),
];

/// Formats `total_secs` into `MM:SS` on a stack buffer with zero heap allocations.
fn format_mm_ss_inline(total_secs: u64, buf: &mut [u8; 8]) -> &str {
    let mins = (total_secs / 60).min(999);
    let secs = total_secs % 60;
    let len = if mins >= 100 {
        buf[0] = b'0' + ((mins / 100) % 10) as u8;
        buf[1] = b'0' + ((mins / 10) % 10) as u8;
        buf[2] = b'0' + (mins % 10) as u8;
        buf[3] = b':';
        buf[4] = b'0' + (secs / 10) as u8;
        buf[5] = b'0' + (secs % 10) as u8;
        6
    } else {
        buf[0] = b'0' + (mins / 10) as u8;
        buf[1] = b'0' + (mins % 10) as u8;
        buf[2] = b':';
        buf[3] = b'0' + (secs / 10) as u8;
        buf[4] = b'0' + (secs % 10) as u8;
        5
    };
    std::str::from_utf8(&buf[..len]).unwrap_or("00:00")
}

fn show_pen_pill_contents(ui: &mut Ui, app: &mut NoteSysApp, width: f32) {
    const SLOT_LABELS: [&str; 2] = ["P1", "P2"];
    const SLOT_TIPS: [&str; 2] = ["Switch to Pen 1", "Switch to Pen 2"];
    for slot in 0..2 {
        let active = app.active_pen_slot == slot;
        if ui.selectable_label(active, SLOT_LABELS[slot]).on_hover_text(SLOT_TIPS[slot]).clicked() && !active {
            app.switch_pen_slot(slot);
        }
    }
    ui.add_space(4.0);
    let active_index = PEN_CHOICES.iter().position(|&(profile, icon, _, _)| {
        app.tools.pen_profile == profile
            && (profile != PenTool::Pencil || app.tools.procreate_pen == (icon == IconKind::ProcreateNib))
    }).unwrap_or(0);
    let mut selected = active_index;
    let (_, active_icon, active_label, _) = PEN_CHOICES[active_index];
    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
    paint_icon(ui.painter(), icon_rect, active_icon, accent_color());
    egui::ComboBox::from_id_salt("pen_profile_picker")
        .selected_text(active_label)
        .width(112.0)
        .height(350.0)
        .show_ui(ui, |ui| {
            ui.set_min_width(230.0);
            for (index, &(_, icon, label, description)) in PEN_CHOICES.iter().enumerate() {
                use super::widgets::{Trail, menu_item};
                let row = menu_item(ui, index == 0, Some(icon), label, Some(description), Trail::Check(index == active_index));
                if row.clicked() {
                    selected = index;
                    ui.close_menu();
                }
            }
        });
    if width >= 900.0 {
        ui.add_space(4.0);
        for (index, &(_, icon, label, _)) in PEN_CHOICES.iter().enumerate() {
            if dark_icon_button(ui, icon, index == active_index, label, 34.0).clicked() {
                if index == active_index {
                    app.tools.show_pen_popover = !app.tools.show_pen_popover;
                }
                selected = index;
            }
        }
    }
    if selected != active_index {
        let (profile, icon, _, _) = PEN_CHOICES[selected];
        app.tools.pen_profile = profile;
        app.tools.procreate_pen = icon == IconKind::ProcreateNib;
        if app.tools.procreate_pen && app.tools.procreate_brush.is_none() {
            app.tools.procreate_brush = crate::model::brushes::list().first().map(|(id, _)| *id);
        }
    }
    if dark_icon_button(ui, IconKind::Gear, app.tools.show_pen_popover, "Pen settings", 34.0).clicked() {
        app.tools.show_pen_popover = !app.tools.show_pen_popover;
    }
    ui.add_space(4.0);

    // 3 Customizable Stroke-Width Presets (mm)
    for i in 0..3 {
        let mm = app.tools.pen_widths_mm[i];
        let active = app.tools.pen_width_idx == i;
        let (r, resp) = ui.allocate_exact_size(Vec2::new(34.0, 34.0), Sense::click());
        if active {
            ui.painter()
                .rect_filled(r, CornerRadius::same(8), pill_active_bg());
        }
        let thick = (mm * 2.8).clamp(1.4, 6.0);
        ui.painter().line_segment(
            [
                Pos2::new(r.left() + 5.0, r.center().y),
                Pos2::new(r.right() - 5.0, r.center().y),
            ],
            Stroke::new(thick, if active { pill_active_fg() } else { text_secondary() }),
        );
        if resp.on_hover_ui(|ui| { ui.label(format!("{mm:.2} mm")); }).clicked() {
            app.tools.pen_width_idx = i;
        }
    }

    ui.separator();

    // Quick-color swatches + custom color wheel button
    for i in 0..app.tools.pen_colors.len() {
        let c = app.tools.pen_colors[i].to_egui();
        let active = app.tools.pen_color_idx == i;
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
        ui.painter().circle_filled(r.center(), 11.0, c);
        ui.painter().circle_stroke(
            r.center(),
            if active { 14.0 } else { 11.0 },
            Stroke::new(if active { 2.0_f32 } else { 0.0_f32 }, if active { accent_color() } else { Color32::TRANSPARENT }),
        );
        if resp.clicked() {
            if active {
                app.tools.show_color_popover = !app.tools.show_color_popover;
                app.tools.hex_input = app.tools.pen_colors[i].to_hex();
            } else {
                app.tools.pen_color_idx = i;
            }
        }
    }

    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Plus, false, "Color Wheel & Hex Input", 38.0)
        .clicked()
    {
        app.tools.show_color_popover = !app.tools.show_color_popover;
        app.tools.hex_input = app.tools.active_pen_color().to_hex();
    }
}

fn show_highlighter_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    super::widgets::toggle(ui, &mut app.tools.hl_straight_line, "Straight Line");
    ui.separator();
    for i in 0..3 {
        let mm = app.tools.hl_widths_mm[i];
        let active = app.tools.hl_width_idx == i;
        if ui.selectable_label(active, format!("{mm:.1}mm")).clicked() {
            app.tools.hl_width_idx = i;
        }
    }
    ui.separator();
    for i in 0..app.tools.hl_colors.len() {
        let c = app.tools.hl_colors[i].with_alpha(235).to_egui();
        let active = app.tools.hl_color_idx == i;
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
        ui.painter().circle_filled(r.center(), 11.0, c);
        if active {
            ui.painter()
                .circle_stroke(r.center(), 14.0, Stroke::new(2.0_f32, accent_color()));
        }
        if resp.clicked() {
            app.tools.hl_color_idx = i;
        }
    }
    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Plus, false, "Custom Highlighter Color", 38.0).clicked() {
        app.tools.show_color_popover = !app.tools.show_color_popover;
    }
    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::ChevronDown, app.tools.show_pen_popover, "Settings and live preview", 38.0).clicked() {
        app.tools.show_pen_popover = !app.tools.show_pen_popover;
    }
}

fn show_eraser_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    // Mode selector matching Screenshot 12
    egui::ComboBox::from_id_salt("eraser_mode_pill")
        .selected_text(app.tools.eraser_mode.label())
        .width(120.0)
        .show_ui(ui, |ui| {
            for &m in &EraserMode::ALL {
                ui.selectable_value(&mut app.tools.eraser_mode, m, m.label());
            }
        });

    super::widgets::toggle(ui, &mut app.tools.eraser_auto_deselect, "Auto-Deselect")
        .on_hover_text("Return to previous pen as soon as stylus/mouse lifts");

    ui.separator();

    // 3 circular size presets matching Screenshot 12
    for (i, rad) in [(0usize, 5.0f32), (1, 7.5), (2, 10.0)] {
        let active = app.tools.eraser_size_idx == i;
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
        ui.painter()
            .circle_filled(r.center(), rad, fill_control());
        ui.painter().circle_stroke(
            r.center(),
            rad,
            Stroke::new(2.0_f32, if active { accent_color() } else { text_muted() }),
        );
        let eraser_mm = app.tools.eraser_sizes_mm[i];
        if resp
            .on_hover_ui(|ui| { ui.label(format!("{eraser_mm:.1} mm")); })
            .clicked()
        {
            app.tools.eraser_size_idx = i;
        }
    }
    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::ChevronDown, app.tools.show_pen_popover, "Settings and live preview", 32.0).clicked() {
        app.tools.show_pen_popover = !app.tools.show_pen_popover;
    }
}

fn show_tape_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    super::widgets::toggle(ui, &mut app.tools.tape_straight, "Straight Tape");
    ui.separator();
    let palette = [
        RgbaColor::rgb(245, 212, 92),
        RgbaColor::rgb(135, 198, 250),
        RgbaColor::rgb(154, 230, 178),
        RgbaColor::rgb(248, 168, 188),
        RgbaColor::rgb(82, 86, 98),
    ];
    for c in palette {
        let active = app.tools.tape_color == c;
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
        ui.painter().circle_filled(r.center(), 11.0, c.to_egui());
        if active {
            ui.painter()
                .circle_stroke(r.center(), 14.0, Stroke::new(2.0_f32, accent_color()));
        }
        if resp.clicked() {
            app.tools.tape_color = c;
        }
    }
    ui.separator();
    if ui.small_button("Hide All").clicked()
        && let Some(doc) = app.active_doc_mut()
    {
        let p = doc.active_page;
        if let Some(page) = doc.notebook.pages.get_mut(p) {
            for s in &mut page.tape_strips {
                s.revealed = false;
            }
            doc.dirty = true;
        }
    }
    if ui.small_button("Reveal All").clicked()
        && let Some(doc) = app.active_doc_mut()
    {
        let p = doc.active_page;
        if let Some(page) = doc.notebook.pages.get_mut(p) {
            for s in &mut page.tape_strips {
                s.revealed = true;
            }
            doc.dirty = true;
        }
    }
    if ui
        .button(RichText::new("Remove All").color(ACCENT_DANGER).size(11.5))
        .clicked()
        && let Some(doc) = app.active_doc_mut()
    {
        let p = doc.active_page;
        doc.push_undo_snapshot(p);
        if let Some(page) = doc.notebook.pages.get_mut(p) {
            page.tape_strips.clear();
        }
    }
}

/// Drop a labelled x/y coordinate system, centred on the visible page, as editable line shapes.
pub(crate) fn insert_coordinate_system(app: &mut NoteSysApp) {
    use crate::model::ink::{ShapeKind, VectorShape};
    let color = app.tools.active_pen_color();
    let Some(doc) = app.active_doc_mut() else { return };
    let page = doc.active_page.min(doc.notebook.pages.len().saturating_sub(1));
    let Some(pg) = doc.notebook.pages.get(page) else { return };
    let (w, h) = pg.effective_dimensions_mm();
    let (cx, cy) = (w * 0.5, h * 0.5);
    let half = (w.min(h) * 0.42).floor();
    doc.push_undo_snapshot(page);
    let mk = |kind: ShapeKind, a: (f32, f32), b: (f32, f32), wd: f32| VectorShape::simple(kind, vec![a, b], color, None, wd);
    let mut shapes = vec![mk(ShapeKind::Arrow, (cx - half, cy), (cx + half, cy), 0.5), mk(ShapeKind::Arrow, (cx, cy + half), (cx, cy - half), 0.5)];
    let step = 10.0;
    let mut k = step;
    while k < half - 2.0 {
        for s in [-1.0, 1.0] {
            shapes.push(mk(ShapeKind::Line, (cx + s * k, cy - 1.4), (cx + s * k, cy + 1.4), 0.3));
            shapes.push(mk(ShapeKind::Line, (cx - 1.4, cy + s * k), (cx + 1.4, cy + s * k), 0.3));
        }
        k += step;
    }
    doc.notebook.pages[page].shapes.extend(shapes);
    doc.notebook.touch();
    doc.dirty = true;
}

/// Is a flowchart connector selected (so the style controls act on it)?
fn selected_connector(app: &NoteSysApp) -> bool {
    app.active_doc().is_some_and(|d| {
        d.notebook.pages.get(d.lasso.page_index).is_some_and(|p| p.shapes.iter().any(|s| d.lasso.shape_ids.contains(&s.id) && crate::model::connectors::is_connector(s.kind)))
    })
}

/// Apply the route and arrowhead choices to the selected connectors.
fn restyle_selected_connectors(app: &mut NoteSysApp) {
    let (route, heads) = (app.tools.connector_route, app.tools.connector_heads);
    let Some(doc) = app.active_doc_mut() else { return };
    let page = doc.lasso.page_index;
    let ids: Vec<_> = doc.notebook.pages.get(page).map(|p| p.shapes.iter().filter(|s| doc.lasso.shape_ids.contains(&s.id) && crate::model::connectors::is_connector(s.kind)).map(|s| s.id).collect()).unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    doc.push_undo_snapshot(page);
    for id in ids {
        crate::model::connectors::set_style(&mut doc.notebook.pages[page], id, route, heads);
    }
    doc.invalidate_quadtree(page);
    doc.notebook.touch();
    doc.dirty = true;
}

fn show_shapes_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    let kinds = [
        ShapeKind::Line,
        ShapeKind::Arrow,
        ShapeKind::DoubleArrow,
        ShapeKind::Rectangle,
        ShapeKind::CloudedRectangle,
        ShapeKind::Circle,
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::Pentagon,
        ShapeKind::Hexagon,
        ShapeKind::Polyline,
        ShapeKind::Arc,
        ShapeKind::CalloutBox,
        ShapeKind::SpeechBubble,
        ShapeKind::Diamond,
        ShapeKind::Parallelogram,
        ShapeKind::Terminator,
        ShapeKind::Connector,
    ];
    let mut kind = app.tools.shape_kind;
    if super::preview::shape_picker_popup(ui, &mut kind, app.tools.shape_fill, &kinds) {
        app.tools.shape_kind = kind;
    }
    ui.separator();
    egui::ComboBox::from_id_salt("shape_dash")
        .selected_text(app.active_shape_dash.label())
        .width(72.0)
        .show_ui(ui, |ui| {
            for &d in &crate::model::ink::DashStyle::ALL {
                ui.selectable_value(&mut app.active_shape_dash, d, d.label());
            }
        });
    egui::ComboBox::from_id_salt("shape_hatch")
        .selected_text(app.active_shape_hatch.label())
        .width(72.0)
        .show_ui(ui, |ui| {
            for &h in &crate::model::ink::HatchPattern::ALL {
                ui.selectable_value(&mut app.active_shape_hatch, h, h.label());
            }
        });
    egui::ComboBox::from_id_salt("shape_end_arrow")
        .selected_text(app.active_shape_end_arrow.label())
        .width(72.0)
        .show_ui(ui, |ui| {
            for &a in &crate::model::ink::ArrowHead::ALL {
                ui.selectable_value(&mut app.active_shape_end_arrow, a, a.label());
            }
        });
    ui.add(super::widgets::LiquidSlider::new(&mut app.active_shape_opacity, 0.1..=1.0).text("α").show_value(false)).on_hover_text(format!("Opacity {:.0}%", app.active_shape_opacity * 100.0));
    if crate::model::connectors::is_connector(app.tools.shape_kind) || selected_connector(app) {
        ui.separator();
        use crate::model::connectors::Route;
        let mut route = app.tools.connector_route;
        let mut changed = super::widgets::segmented(ui, &mut route, &[(Route::Elbow, "Elbow"), (Route::Straight, "Straight"), (Route::Curved, "Curved")]);
        let mut heads = app.tools.connector_heads;
        changed |= super::widgets::segmented(ui, &mut heads, &[(0u8, "Plain"), (1u8, "Arrow"), (2u8, "Both")]);
        if changed {
            app.tools.connector_route = route;
            app.tools.connector_heads = heads;
            restyle_selected_connectors(app);
        }
    }
    ui.separator();
    if super::icons::dark_icon_button(ui, IconKind::Grid, false, "Insert a coordinate system (x / y axes with ticks)", 38.0).clicked() {
        insert_coordinate_system(app);
    }
    ui.separator();
    // Fill toggle shows what it does: the current shape, outlined or filled.
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(super::grid::CONTROL), Sense::click());
    if app.tools.shape_fill {
        ui.painter().rect_filled(rect, 8, toolbar_active_pill());
    }
    let ink = if app.tools.shape_fill { accent_color() } else { icon_fg() };
    let c = RgbaColor { r: ink.r(), g: ink.g(), b: ink.b(), a: 255 };
    super::preview::paint_shape_swatch(ui.painter(), rect.shrink(6.0), app.tools.shape_kind, c, app.tools.shape_fill.then_some(RgbaColor { a: 150, ..c }));
    if resp.on_hover_text(if app.tools.shape_fill { "Filled" } else { "Outline only" }).clicked() {
        app.tools.shape_fill = !app.tools.shape_fill;
    }
}

fn show_sticky_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    // Vivid sticky-note palette.
    let pastels = [
        RgbaColor::rgb(255, 128, 128),
        RgbaColor::rgb(255, 184, 96),
        RgbaColor::rgb(255, 228, 64),
        RgbaColor::rgb(120, 232, 124),
        RgbaColor::rgb(88, 226, 208),
        RgbaColor::rgb(110, 188, 255),
        RgbaColor::rgb(184, 150, 255),
        RgbaColor::rgb(255, 140, 210),
        RgbaColor::rgb(214, 218, 224),
    ];
    for c in pastels {
        let active = app.tools.sticky_color == c;
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
        ui.painter()
            .rect_filled(r.shrink(2.0), CornerRadius::same(4), c.to_egui());
        if active {
            ui.painter().rect_stroke(
                r,
                CornerRadius::same(4),
                Stroke::new(2.0_f32, accent_color()),
                egui::StrokeKind::Outside,
            );
        }
        if resp.clicked() {
            app.tools.sticky_color = c;
        }
    }
}

/// Insert a table on the visible page: ruled cells (line shapes) with an editable text box in each.
pub(crate) fn insert_table(app: &mut NoteSysApp, rows: usize, cols: usize) {
    use crate::model::ink::{ShapeKind, VectorShape};
    let color = app.tools.active_pen_color();
    let size = app.tools.text_font_size.clamp(8.0, 18.0);
    let Some(doc) = app.active_doc_mut() else { return };
    let page = doc.active_page.min(doc.notebook.pages.len().saturating_sub(1));
    let Some(pg) = doc.notebook.pages.get(page) else { return };
    let (w, h) = pg.effective_dimensions_mm();
    let (rows, cols) = (rows.clamp(1, 20), cols.clamp(1, 10));
    let cell_w = ((w - 30.0) / cols as f32).clamp(14.0, 60.0);
    let cell_h = (size * 0.3528 * 2.2).max(9.0);
    let (tw, th) = (cell_w * cols as f32, cell_h * rows as f32);
    let (x0, y0) = ((w - tw) * 0.5, (h * 0.3).min(h - th - 10.0).max(10.0));
    doc.push_undo_snapshot(page);
    let line = |a: (f32, f32), b: (f32, f32)| VectorShape::simple(ShapeKind::Line, vec![a, b], color, None, 0.35);
    let mut shapes = Vec::new();
    for r in 0..=rows {
        shapes.push(line((x0, y0 + cell_h * r as f32), (x0 + tw, y0 + cell_h * r as f32)));
    }
    for c in 0..=cols {
        shapes.push(line((x0 + cell_w * c as f32, y0), (x0 + cell_w * c as f32, y0 + th)));
    }
    doc.notebook.pages[page].shapes.extend(shapes);
    for r in 0..rows {
        for c in 0..cols {
            doc.notebook.pages[page].text_boxes.push(TextBox {
                id: uuid::Uuid::new_v4(),
                x: x0 + cell_w * c as f32 + 0.5,
                y: y0 + cell_h * r as f32 + 0.5,
                width: cell_w - 1.0,
                height: cell_h - 1.0,
                text: String::new(),
                font_size_pt: size,
                color,
                ..Default::default()
            });
        }
    }
    doc.notebook.touch();
    doc.dirty = true;
}

fn show_textbox_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    let _ = &app;
    pill_label(ui, RichText::new("Table").size(14.0).color(text_secondary()));
    let (mut rows, mut cols): (usize, usize) = ui.data(|d| d.get_temp(egui::Id::new("table_dims"))).unwrap_or((4, 3));
    ui.add(egui::DragValue::new(&mut rows).range(1..=20).suffix(" rows"));
    ui.add(egui::DragValue::new(&mut cols).range(1..=10).suffix(" cols"));
    ui.data_mut(|d| d.insert_temp(egui::Id::new("table_dims"), (rows, cols)));
    if super::icons::dark_icon_button(ui, IconKind::Grid, false, "Insert a table of editable cells on this page", 38.0).clicked() {
        insert_table(app, rows, cols);
    }
    ui.separator();
    show_textbox_pill_hint(ui);
}

fn show_textbox_pill_hint(ui: &mut Ui) {
    // GoodNotes shows only a hint here; all formatting lives in the capsule above the box.
    pill_label(ui, RichText::new("Tap anywhere on the page to add a text box").size(12.5).color(text_secondary()));
}

fn show_laser_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    ui.selectable_value(&mut app.tools.laser_mode, LaserMode::Dot, "Dot");
    ui.selectable_value(
        &mut app.tools.laser_mode,
        LaserMode::Ribbon,
        "Fading Ribbon",
    );
    ui.separator();
    for &st in &crate::model::settings::LaserStyle::ALL {
        ui.selectable_value(&mut app.tools.laser_style, st, st.label());
    }
    ui.add(super::widgets::LiquidSlider::new(&mut app.tools.laser_fade_secs, 0.5..=4.0).text("Fade s"));
    ui.separator();
    for c in [
        RgbaColor::rgb(255, 32, 56),
        RgbaColor::rgb(255, 140, 0),
        RgbaColor::rgb(255, 214, 0),
        RgbaColor::rgb(0, 214, 90),
        RgbaColor::rgb(0, 150, 255),
        RgbaColor::rgb(214, 40, 255),
    ] {
        let active = app.tools.laser_color == c;
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        ui.painter().circle_filled(r.center(), 7.5, c.to_egui());
        if active {
            ui.painter()
                .circle_stroke(r.center(), 14.0, Stroke::new(2.0_f32, accent_color()));
        }
        if resp.clicked() {
            app.tools.laser_color = c;
        }
    }
}

fn show_measure_pill_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    use crate::model::measurements::MeasurementKind;
    super::curves::menu(ui,app);
    for &k in &MeasurementKind::ALL {
        ui.selectable_value(&mut app.active_measure_kind, k, k.label());
    }
    if app.active_measure_kind == MeasurementKind::Volume {
        ui.separator();
        ui.label("Depth:");
        ui.add(egui::DragValue::new(&mut app.measure_depth_real).range(0.01..=10000.0).speed(0.1));
    }
    ui.separator();
    if ui.button("Calibrate Scale\u{2026}").clicked() {
        app.calibration_modal_open = true;
    }
    ui.separator();
    if super::widgets::toggle(ui, &mut app.snap.show_grid, "Grid").changed() {
        app.snap.snap_to_grid = app.snap.show_grid;
    }
    super::widgets::toggle(ui, &mut app.snap.snap_to_annotations, "Snap Ann");
    super::widgets::toggle(ui, &mut app.snap.snap_to_content, "Snap PDF");
    super::widgets::toggle(ui, &mut app.protractor.visible, "Protractor");
    super::widgets::toggle(ui, &mut app.ruler.visible, "Ruler");
    super::widgets::toggle(ui, &mut app.compass.active, "Compass");
    super::widgets::toggle(ui, &mut app.set_square.active, "Set Square");
    if app.set_square.active {
        let mut deg45 = app.set_square.kind == super::canvas::instruments::SetSquareKind::Deg45_45_90;
        if super::widgets::toggle(ui, &mut deg45, "45-45-90").changed() {
            app.set_square.kind = if deg45 {
                super::canvas::instruments::SetSquareKind::Deg45_45_90
            } else {
                super::canvas::instruments::SetSquareKind::Deg30_60_90
            };
        }
    }
    if !app.measure_draft_points.is_empty() && ui.button("Finish").clicked() {
        let tab = app.active_tab;
        if let Some(doc) = app.open_docs.get_mut(tab)
            && let Some(p_idx) = app.measure_draft_page
        {
            let pts = std::mem::take(&mut app.measure_draft_points);
            app.measure_draft_page = None;
            let mut m = crate::model::measurements::Measurement::new(app.active_measure_kind, pts, app.tools.active_pen_color());
            m.depth_real = app.measure_depth_real;
            m.layer_id = doc.notebook.active_layer_id;
            doc.push_undo_snapshot(p_idx);
            doc.notebook.pages[p_idx].measurements.push(m);
            doc.dirty = true;
        }
    }
}

pub(crate) fn toggle_audio_recording(app: &mut NoteSysApp) {
    if app.audio.is_recording() {
        app.finish_recording();
    } else {
        match app.audio.start_recording() {
            Ok(_) => { app.recording_doc = app.active_doc().map(|d|d.notebook.id); app.notify("Recording audio in this notebook"); },
            Err(e) => app.notify(e),
        }
    }
}

fn show_audio_bar_if_active(ctx: &egui::Context, app: &mut NoteSysApp) {
    show_accessories_menu(ctx, app);
    show_stt_bar_if_active(ctx, app);
    let is_rec = app.audio.is_recording();
    let playing_id = app.audio.playing_clip_id();
    if !is_rec && playing_id.is_none() {
        return;
    }
    let peaks_buf = if !is_rec && playing_id.is_some() {
        Some(app.audio.waveform_peaks(48))
    } else {
        None
    };
    let playback_tuple = peaks_buf.as_deref().map(|p| {
        (
            p,
            app.audio.playback_position_ms(),
            app.audio.playback_duration_ms().max(1),
            app.audio.is_playing(),
            app.audio.playback_speed(),
        )
    });
    let acts = super::motion_components::show_lecture_voice_bar(
        ctx,
        is_rec,
        app.audio.current_recording_ms(),
        app.audio.live_rms(),
        playback_tuple,
    );
    if acts.toggle_record {
        toggle_audio_recording(app);
    }
    if acts.toggle_play {
        app.audio.toggle_pause();
    }
    if let Some(ms) = acts.seek_ms {
        app.audio.seek_ms(ms);
    }
    if acts.cycle_speed {
        let spd = app.audio.playback_speed();
        let next = match (spd * 100.0).round() as u32 {
            ..=80 => 1.0,
            81..=110 => 1.25,
            111..=135 => 1.5,
            136..=175 => 2.0,
            _ => 0.75,
        };
        app.audio.set_playback_speed(next);
    }
    let bookmark_position = app.audio.playback_position_ms();
    if acts.add_bookmark
        && let Some(cid) = app.audio.playing_clip_id()
        && let Some(doc) = app.active_doc_mut()
        && let Some(clip) = doc.notebook.audio_clips.iter_mut().find(|c| c.id == cid)
    {
        let pos = bookmark_position;
        let idx = clip.bookmarks.len() + 1;
        clip.bookmarks.push(crate::model::document::AudioBookmark {
            id: Uuid::new_v4(),
            label: format!("Mark {idx} ({:.1}s)", pos as f32 / 1000.0),
            offset_ms: pos,
        });
        doc.notebook.touch();
        doc.dirty = true;
        app.notify(format!("Saved lecture bookmark at {:.1}s", pos as f32 / 1000.0));
    }
    if acts.stop_playback {
        app.audio.stop_playback();
    }
}

/// Compact transient Speech-to-Text dictation strip shown ONLY while actively listening/decoding.
fn show_stt_bar_if_active(ctx: &egui::Context, app: &mut NoteSysApp) {
    use crate::engine::stt::SttPhase;
    let st = app.stt.status();
    if !st.is_active() {
        return;
    }
    egui::TopBottomPanel::top("stt_dictation_bar")
        .exact_height(36.0)
        .frame(Frame::new().fill(bg_panel()).inner_margin(Margin::symmetric(12, 4)))
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Live 16-band Handy FFT waveform meter
                let (meter_rect, _) = ui.allocate_exact_size(Vec2::new(72.0, 20.0), Sense::hover());
                let bar_w = 2.5;
                let gap = 2.0;
                let bar_col = if st.speech_detected { accent_color() } else { text_muted() };
                for (i, lvl) in st.levels.iter().enumerate() {
                    let h = (3.0 + lvl * 15.0).clamp(3.0, 18.0);
                    let x = meter_rect.left() + i as f32 * (bar_w + gap);
                    let r = Rect::from_center_size(
                        Pos2::new(x + bar_w * 0.5, meter_rect.center().y),
                        Vec2::new(bar_w, h),
                    );
                    ui.painter().rect_filled(r, 1.5, bar_col);
                }

                let secs = st.elapsed_ms / 1000;
                ui.label(
                    RichText::new(format!("{:02}:{:02}", secs / 60, secs % 60))
                        .size(11.5)
                        .family(super::theme::mono_family())
                        .color(accent_color()),
                );

                let status_text = if !app.stt_partial.is_empty() {
                    app.stt_partial.as_str()
                } else if !st.partial_text.is_empty() {
                    st.partial_text.as_str()
                } else if st.phase == SttPhase::Transcribing {
                    "Transcribing speech\u{2026}"
                } else {
                    "Listening\u{2026} (Ctrl+Shift+M to stop)"
                };
                let (dots_r, _) = ui.allocate_exact_size(Vec2::new(22.0_f32, 14.0_f32), egui::Sense::hover());
                super::motion::paint_typing_dots(ctx, ui.painter(), dots_r.center(), 2.2_f32, accent_color(), true);
                ui.add(
                    egui::Label::new(RichText::new(status_text).size(12.0).color(text_secondary()))
                        .truncate(),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if super::icons::dark_icon_button(ui, IconKind::Stop, false, "Stop dictation (Esc)", 28.0).clicked() {
                        app.stt.stop();
                    }
                    ui.label(
                        RichText::new(&st.backend_name)
                            .size(11.0)
                            .color(text_muted()),
                    );
                });
            });
        });
}

/// Accessories menu under the microphone button: record, recordings, zoom window, ruler.
fn show_accessories_menu(ctx: &egui::Context, app: &mut NoteSysApp) {
    use super::widgets::{Trail, group, menu_item};
    let id = egui::Id::new("accessories_menu_open");
    if !ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    let anchor: egui::Rect = ctx.data(|d| d.get_temp(egui::Id::new("accessories_anchor"))).unwrap_or(egui::Rect::from_min_size(Pos2::new(300.0, 60.0), Vec2::splat(28.0)));
    let mut close = false;
    let area = egui::Area::new(egui::Id::new("accessories_area"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(anchor.center().x - 20.0, anchor.bottom() + 8.0))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, Margin::same(12), |ui| {
                ui.set_width(276.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Accessories").strong().size(super::theme::FONT_ROW).color(text_primary()));
                });
                ui.add_space(6.0);
                group(ui, "", "", |ui| {
                    if menu_item(ui, true, Some(IconKind::Record), "Record Audio", None, Trail::None).clicked() {
                        toggle_audio_recording(app);
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Play), "Show Recordings", None, Trail::None).clicked() {
                        app.right_drawer = RightDrawer::Audio;
                        close = true;
                    }
                    let stt_active = app.stt.is_active();
                    if menu_item(
                        ui,
                        false,
                        Some(if stt_active { IconKind::Stop } else { IconKind::Mic }),
                        if stt_active { "Stop Dictation" } else { "Dictate" },
                        Some(if stt_active { "Esc" } else { "Speech to Text · Ctrl+Shift+M" }),
                        Trail::None,
                    )
                    .clicked()
                    {
                        app.toggle_dictation();
                        close = true;
                    }
                    if menu_item(
                        ui,
                        false,
                        Some(IconKind::Translate),
                        "Translate\u{2026}",
                        Some("Ctrl+Shift+T"),
                        Trail::Chevron,
                    )
                    .clicked()
                    {
                        app.open_translate(None);
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::ZoomBox), "Zoom Window", None, Trail::Check(app.zoom_window.open)).clicked() {
                        app.zoom_window.open = !app.zoom_window.open;
                        if let Some(doc) = app.active_doc() {
                            app.zoom_window.page_index = doc.active_page;
                        }
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Ruler), "Ruler", None, Trail::Check(app.ruler.visible)).clicked() {
                        app.ruler.visible = !app.ruler.visible;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Ruler), "Protractor", None, Trail::Check(app.protractor.visible)).clicked() {
                        app.protractor.visible = !app.protractor.visible;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Ruler), "Measure", None, Trail::Check(app.tools.active_tool == ActiveTool::Measure)).clicked() {
                        app.tools.active_tool = ActiveTool::Measure;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Grid), "Snap grid", None, Trail::Check(app.snap.show_grid)).clicked() {
                        app.snap.show_grid = !app.snap.show_grid;
                        app.snap.snap_to_grid = app.snap.show_grid;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::ReadOnly), "Redact area", None, Trail::Check(app.tools.active_tool == ActiveTool::Redact)).clicked() {
                        app.tools.active_tool = ActiveTool::Redact;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Page), "Document builder\u{2026}", None, Trail::Chevron).clicked() {
                        app.doc_builder_open = true;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Gear), "PDF tools\u{2026}", None, Trail::Chevron).clicked() {
                        app.pdf_ops_open = true;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Grid), "Paper templates\u{2026}", None, Trail::Chevron).clicked() {
                        app.custom_tpl_open = true;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Gear), "Customize toolbar", None, Trail::Chevron).clicked() {
                        app.toolbar_customize_open = true;
                        close = true;
                    }
                });
                ui.add_space(4.0);
                group(ui, "", "", |ui| {
                    if menu_item(ui, true, Some(IconKind::TextBox), "Select text", None, Trail::Check(app.tools.active_tool == ActiveTool::TextSelect)).clicked() {
                        app.tools.active_tool = ActiveTool::TextSelect;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Pen), "Eyedropper", None, Trail::Check(app.tools.active_tool == ActiveTool::Eyedropper)).clicked() {
                        app.tools.active_tool = ActiveTool::Eyedropper;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Duplicate), "Format Painter", None, Trail::Check(app.tools.active_tool == ActiveTool::FormatPainter)).clicked() {
                        app.tools.active_tool = ActiveTool::FormatPainter;
                        app.format_painter_style = None;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Image), "Page Snapshot", None, Trail::Check(app.tools.active_tool == ActiveTool::Snapshot)).clicked() {
                        app.tools.active_tool = ActiveTool::Snapshot;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Bookmark), "Insert Hyperlink", None, Trail::Check(app.tools.active_tool == ActiveTool::Hyperlink)).clicked() {
                        app.tools.active_tool = ActiveTool::Hyperlink;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Grid), "LaTeX equation\u{2026}", None, Trail::Chevron).clicked() {
                        app.editing_latex_image = None;
                        app.show_latex_modal = true;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::FountainNib), "Signatures\u{2026}", None, Trail::Chevron).clicked() {
                        app.show_signatures_modal = true;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Image), "From webcam\u{2026}", None, Trail::Chevron).clicked() {
                        app.webcam_modal_open = true;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::List), "Markups list", None, Trail::None).clicked() {
                        app.sidebar_open = true;
                        app.sidebar_tab = super::state::SidebarTab::Markups;
                        close = true;
                    }
                    if menu_item(ui, false, Some(IconKind::Grid), "Layers", None, Trail::None).clicked() {
                        app.sidebar_open = true;
                        app.sidebar_tab = super::state::SidebarTab::Layers;
                        close = true;
                    }
                });
            });
        });
    super::motion::pop_layer(
        ctx,
        area.response.layer_id,
        egui::Id::new("accessories_pop"),
        Pos2::new(anchor.center().x, anchor.bottom() + 8.0),
        0.94,
    );
    let rect = area.response.rect;
    let press = ctx.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
    if close || press.is_some_and(|p| !rect.contains(p) && !anchor.contains(p)) {
        ctx.data_mut(|d| d.insert_temp(id, false));
    }
}

/// Audio drawer: every recording of the notebook with play, rename-free label and delete.
pub(super) fn show_audio_drawer(ui: &mut Ui, app: &mut NoteSysApp) {
    use super::widgets::{Trail, group, menu_item};

    let has_clips = app.active_doc().is_some_and(|d| !d.notebook.audio_clips.is_empty());
    if !has_clips {
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No recordings yet").strong().size(13.0).color(text_primary()));
            ui.label(RichText::new("Record from Accessories. Your ink is time-stamped, so tapping a stroke later plays the audio from that moment.").size(11.5).color(text_muted()));
        });
        ui.add_space(8.0);
        return;
    }
    let clips = app.active_doc().map(|d| d.notebook.audio_clips.clone()).unwrap_or_default();
    let mut delete: Option<uuid::Uuid> = None;
    let mut import = None;
    let selected_id = ui.make_persistent_id("audio_transcript_selected_clip");
    let mut selected: Option<uuid::Uuid> = ui.data(|data| data.get_temp(selected_id));
    group(ui, "", "", |ui| {
        for (i, clip) in clips.iter().enumerate() {
            let playing_this = app.audio.playing_clip_id() == Some(clip.id);
            let total_s = clip.duration_ms / 1000;
            let sub = if total_s >= 60 {
                format!("{}:{:02}", total_s / 60, total_s % 60)
            } else {
                format!("{total_s}s")
            };
            let r = menu_item(ui, i == 0, Some(if playing_this && app.audio.is_playing() { IconKind::Pause } else { IconKind::Play }), &clip.label, Some(&sub), Trail::None);
            if r.clicked() {
                selected = Some(clip.id);
                if playing_this {
                    app.audio.toggle_pause();
                } else if let Some(bytes) = app.active_doc().and_then(|d| d.assets.files.get(&clip.asset_name)).cloned()
                    && let Err(e) = app.audio.play_wav_bytes(clip.id, &bytes, 0)
                {
                    app.notify(e);
                }
            }
            super::widgets::clean_context_menu(&r, ("audio_clip_ctx", clip.id), |ui| {
                if super::widgets::cmd_row(ui, IconKind::TextBox, "Open transcript", false).clicked() {
                    selected = Some(clip.id);
                    ui.close_menu();
                }
                if super::widgets::cmd_row(ui, IconKind::Import, "Attach SRT or WebVTT", false).clicked() {
                    import = Some(clip.id);
                    ui.close_menu();
                }
                if super::widgets::cmd_row(ui, IconKind::Trash, "Delete recording", true).clicked() {
                    delete = Some(clip.id);
                    ui.close_menu();
                }
            });
        }
    });
    if let Some(clip) = import {
        selected = Some(clip);
        import_audio_transcript(app, clip);
    }
    if !clips.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new("Right-click a recording to delete it.").size(11.0).color(text_muted()));
    }
    if let Some(id) = delete {
        if app.audio.playing_clip_id() == Some(id) {
            app.audio.stop_playback();
        }
        if let Some(doc) = app.active_doc_mut() {
            let asset = doc.notebook.audio_clips.iter().find(|c| c.id == id).map(|c| c.asset_name.clone());
            doc.notebook.audio_clips.retain(|c| c.id != id);
            if let Some(a) = asset {
                doc.assets.files.remove(&a);
            }
            doc.assets.files.remove(&crate::engine::transcript::asset_name(id));
            for p in &mut doc.notebook.pages {
                for st in &mut p.strokes {
                    if st.audio_clip_id == Some(id) {
                        st.audio_clip_id = None;
                    }
                }
            }
            doc.notebook.touch();
            doc.dirty = true;
        }
        if selected == Some(id) {
            selected = None;
        }
    }
    if let Some(clip) = selected.and_then(|id| clips.iter().find(|clip| clip.id == id && Some(id) != delete)) {
        show_audio_transcript(ui, app, clip);
    }
    ui.data_mut(|data| data.insert_temp(selected_id, selected));
}

fn import_audio_transcript(app: &mut NoteSysApp, clip: uuid::Uuid) {
    use std::io::Read;

    let Some(path) = rfd::FileDialog::new().add_filter("Caption files", &["srt", "vtt"]).pick_file() else {
        return;
    };
    let load = || -> Result<Vec<u8>, String> {
        let mut text = String::new();
        std::fs::File::open(path).map_err(|error| error.to_string())?
            .take(crate::engine::transcript::MAX_BYTES + 1)
            .read_to_string(&mut text).map_err(|error| error.to_string())?;
        let cues = crate::engine::transcript::parse(&text)?;
        serde_json::to_vec(&cues).map_err(|error| error.to_string())
    };
    match load() {
        Ok(bytes) => {
            if let Some(doc) = app.active_doc_mut()
                && doc.notebook.audio_clips.iter().any(|candidate| candidate.id == clip)
            {
                doc.assets.files.insert(crate::engine::transcript::asset_name(clip), bytes);
                doc.notebook.touch();
                doc.dirty = true;
            }
        }
        Err(error) => app.notify(format!("Could not attach captions: {error}")),
    }
}

fn show_audio_transcript(ui: &mut Ui, app: &mut NoteSysApp, clip: &crate::model::document::AudioClip) {
    use crate::engine::transcript::{Cue, active_cue, asset_name};
    use std::sync::Arc;

    let Some(doc) = app.active_doc_mut() else { return };
    let id = ui.make_persistent_id((doc.notebook.id, clip.id, "synced_transcript"));
    let name = asset_name(clip.id);
    let bytes = doc.assets.files.materialize_lazy(&name);
    ui.add_space(8.0);
    ui.label(RichText::new("Transcript").strong());
    let Some(bytes) = bytes else {
        if super::nsm::button(ui, id, Some(IconKind::Import), "Attach captions",
            super::nsm::ButtonVariant::Secondary, 28.0).clicked()
        {
            import_audio_transcript(app, clip.id);
        }
        return;
    };
    type Cache = (Arc<Vec<u8>>, Arc<Vec<Cue>>);
    let cached = ui.data(|data| data.get_temp::<Cache>(id.with("cues")));
    let cues = if let Some((_, cues)) = cached.filter(|(source, _)| Arc::ptr_eq(source, &bytes)) {
        cues
    } else {
        if bytes.len() as u64 > crate::engine::transcript::MAX_BYTES * 4 {
            ui.label("The saved caption file is too large to preview.");
            return;
        }
        let parsed = serde_json::from_slice::<Vec<Cue>>(bytes.as_slice());
        let Ok(parsed) = parsed else {
            ui.label("The saved caption file could not be read.");
            return;
        };
        let cues = Arc::new(parsed);
        ui.data_mut(|data| data.insert_temp(id.with("cues"), (bytes, Arc::clone(&cues))));
        cues
    };
    let current = (app.audio.playing_clip_id() == Some(clip.id))
        .then(|| active_cue(&cues, app.audio.playback_position_ms()))
        .flatten();
    if app.audio.playing_clip_id() == Some(clip.id) && app.audio.is_playing() {
        crate::perf::request_repaint_after(std::time::Duration::from_millis(50));
    }
    let mut follow = ui.data(|data| data.get_temp::<bool>(id.with("follow"))).unwrap_or(true);
    let mut follow_changed = false;
    ui.horizontal(|ui| {
        follow_changed = super::nsm::switch(ui, &mut follow)
            .on_hover_text("Follow the active caption").changed();
        ui.label("Follow playback");
    });
    let previous = ui.data(|data| data.get_temp::<usize>(id.with("last_cue")));
    let mut scroll = egui::ScrollArea::vertical().max_height(256.0).id_salt(id);
    let row_h = 52.0;
    let stride = row_h + ui.spacing().item_spacing.y;
    let jumped = follow && current.is_some() && (follow_changed || current != previous);
    if jumped && let Some(index) = current {
        scroll = scroll.vertical_scroll_offset(index.saturating_sub(1) as f32 * stride);
    }
    let mut seek_to = None;
    if let Some(cue) = current.and_then(|index| cues.get(index)) && !cue.segments.is_empty() {
        let position = app.audio.playback_position_ms();
        let active = cue.segments.partition_point(|word| word.start_ms <= position).saturating_sub(1);
        ui.horizontal_wrapped(|ui| {
            for (index, word) in cue.segments.iter().enumerate() {
                let variant = if index == active {
                    super::nsm::ButtonVariant::Primary
                } else {
                    super::nsm::ButtonVariant::Ghost
                };
                if super::nsm::button(ui, (id, "timed_caption", index), None, &word.text,
                    variant, 24.0).clicked()
                {
                    seek_to = Some(word.start_ms.min(clip.duration_ms.saturating_sub(1)));
                }
            }
        });
    }
    let output = scroll.show_rows(ui, row_h, cues.len(), |ui, range| {
        for index in range {
            let cue = &cues[index];
            let seconds = cue.start_ms / 1000;
            let timestamp = format!("{:02}:{:02}", seconds / 60, seconds % 60);
            let label = format!("{timestamp}  {}", cue.text);
            if ui.add_sized([ui.available_width(), row_h],
                egui::Button::new(RichText::new(label).color(
                    if current == Some(index) { accent_color() } else { text_primary() }
                )).selected(current == Some(index)))
                .on_hover_text(&cue.text)
                .clicked()
            {
                seek_to = Some(cue.start_ms.min(clip.duration_ms.saturating_sub(1)));
            }
        }
    });
    let last_offset = ui.data(|data| data.get_temp::<f32>(id.with("scroll_offset")));
    if follow && !jumped && !follow_changed
        && ui.rect_contains_pointer(output.inner_rect)
        && last_offset.is_some_and(|offset| (offset - output.state.offset.y).abs() > 0.5)
    {
        follow = false;
    }
    ui.data_mut(|data| {
        data.insert_temp(id.with("follow"), follow);
        data.insert_temp(id.with("scroll_offset"), output.state.offset.y);
        if let Some(index) = current {
            data.insert_temp(id.with("last_cue"), index);
        } else {
            data.remove::<usize>(id.with("last_cue"));
        }
    });
    if let Some(position) = seek_to {
        if app.audio.playing_clip_id() == Some(clip.id) {
            app.audio.seek_ms(position);
        } else if let Some(bytes) = app.active_doc_mut().and_then(|doc| doc.assets.files.materialize_lazy(&clip.asset_name))
            && let Err(error) = app.audio.play_wav_bytes(clip.id, &bytes, position)
        {
            app.notify(error);
        }
    }
}

fn show_in_doc_search_bar(ctx: &egui::Context, app: &mut NoteSysApp) {
    let open = app.active_doc().map(|d| d.doc_search_open).unwrap_or(false);
    if !open {
        return;
    }
    // GoodNotes-style Search panel: a floating card at the left with Notes / Outlines tabs.
    let avail = ctx.available_rect();
    let screen = ctx.screen_rect();
    let max_h = (screen.bottom() - avail.top() - 16.0).clamp(240.0, 620.0);
    let mut close = false;
    let mut jump: Option<usize> = None;
    let area = egui::Area::new(egui::Id::new("doc_search_panel"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(8.0, avail.top() + 6.0))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, Margin::same(12), |ui| {
                ui.set_width(336.0);
                ui.set_max_height(max_h - 24.0);
                let tab_id = egui::Id::new("doc_search_tab");
                let mut tab: u8 = ui.data(|d| d.get_temp(tab_id)).unwrap_or(0);
                let Some(doc) = app.active_doc_mut() else { return };
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 30.0;
                    egui::Frame::new().fill(fill_soft()).corner_radius(egui::CornerRadius::same(12)).inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            paint_icon(ui.painter(), r, IconKind::Search, text_secondary());
                            let te = ui.add(egui::TextEdit::singleline(&mut doc.doc_search_query).hint_text("Search").desired_width(164.0).frame(false));
                            if ui.data_mut(|d| d.remove_temp::<bool>(egui::Id::new("focus_doc_search"))).unwrap_or(false) {
                                te.request_focus();
                            }
                            let te_enter = te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            doc.refresh_search_debounced(ui.ctx(), te_enter);
                            let hit_count = doc.doc_search_hits.len();
                            if hit_count > 0 {
                                let cur = doc.doc_search_idx.min(hit_count - 1);
                                ui.label(RichText::new(format!("{}/{}", cur + 1, hit_count)).size(11.0).color(text_secondary()));
                                let shift = ui.input(|i| i.modifiers.shift);
                                if te.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                    if shift {
                                        doc.prev_search_hit();
                                    } else {
                                        doc.next_search_hit();
                                    }
                                    jump = doc.doc_search_hits.get(doc.doc_search_idx).map(|h| h.page_index);
                                }
                            }
                        });
                    });
                    if !doc.doc_search_hits.is_empty() {
                        if super::icons::dark_icon_button(ui, IconKind::ChevronLeft, false, "Previous match (Shift+Enter)", 26.0).clicked() {
                            doc.prev_search_hit();
                            jump = doc.doc_search_hits.get(doc.doc_search_idx).map(|h| h.page_index);
                        }
                        if super::icons::dark_icon_button(ui, IconKind::ChevronRight, false, "Next match (Enter)", 26.0).clicked() {
                            doc.next_search_hit();
                            jump = doc.doc_search_hits.get(doc.doc_search_idx).map(|h| h.page_index);
                        }
                    }
                    if super::icons::dark_icon_button(ui, IconKind::Close, false, "Close search", 28.0).clicked() {
                        close = true;
                    }
                });
                ui.add_space(6.0);
                super::widgets::segmented(ui, &mut tab, &[(0u8, "Notes"), (1u8, "Outlines")]);
                ui.data_mut(|d| d.insert_temp(tab_id, tab));
                ui.add_space(8.0);
                let q = doc.doc_search_query.trim().to_lowercase();
                if q.is_empty() {
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(140.0, 110.0), Sense::hover());
                        super::empty_art::paint(ui.painter(), r, super::empty_art::Art::Search);
                        ui.label(RichText::new("Find everything you need").strong().size(13.0).color(text_primary()));
                        ui.label(RichText::new("Search handwritten and typed notes, PDF text, and outline titles.").size(11.5).color(text_muted()));
                        ui.add_space(8.0);
                    });
                    return;
                }
                if tab == 1 {
                    fn walk(items: &[crate::model::document::OutlineItem], q: &str, out: &mut Vec<(String, usize)>) {
                        for it in items {
                            if it.title.to_lowercase().contains(q) {
                                out.push((it.title.clone(), it.page_index));
                            }
                            walk(&it.children, q, out);
                        }
                    }
                    let mut hits = Vec::new();
                    walk(&doc.notebook.outline, &q, &mut hits);
                    if hits.is_empty() {
                        ui.label(RichText::new("No outline entries match.").size(12.0).color(text_muted()));
                    }
                    for (title, page) in hits {
                        if super::widgets::menu_item(ui, false, Some(IconKind::List), &title, Some(&format!("Page {}", page + 1)), super::widgets::Trail::None).clicked() {
                            jump = Some(page);
                        }
                    }
                    return;
                }
                // Typo-tolerant, ranked: best-matching pages first (cached by query + revision).
                if doc.doc_panel_search_key.0 != q || doc.doc_panel_search_key.1 != doc.notebook.revision {
                    let mut scored: Vec<(usize, i32, String)> = doc
                        .notebook
                        .pages
                        .iter()
                        .enumerate()
                        .filter_map(|(i, p)| {
                            let text = p.searchable_text();
                            let m = crate::engine::fuzzy::fuzzy_match(&q, &text)?;
                            let lower = text.to_lowercase();
                            let pos = lower.find(&q).unwrap_or(0);
                            let start = text.char_indices().map(|(b, _)| b).find(|b| *b + 30 >= pos).unwrap_or(0);
                            let snippet: String = text[start..].chars().take(70).collect::<String>().replace('\n', " ");
                            Some((i, m.score, snippet))
                        })
                        .collect();
                    scored.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                    doc.doc_panel_search_key = (q, doc.notebook.revision);
                    doc.doc_panel_search_hits = scored;
                }
                let hit_n = doc.doc_panel_search_hits.len();
                let hit_lbl = if hit_n == 1 { "1 page matched".to_string() } else { format!("{hit_n} pages matched") };
                ui.label(RichText::new(hit_lbl).size(11.5).color(accent_color()));
                ui.add_space(4.0);
                ScrollArea::vertical().max_height(max_h - 160.0).auto_shrink([false, true]).show(ui, |ui| {
                    let row_w = ui.available_width().max(180.0);
                    for (i, _, snippet) in doc.doc_panel_search_hits.iter().take(40) {
                        let page = &doc.notebook.pages[*i];
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 64.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(rect, 8.0, toolbar_hover());
                        }
                        let th = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 8.0), Vec2::new(34.0, 48.0));
                        super::sidebar_view::paint_mini_page_preview(ui.painter(), th, page);
                        let text_left = rect.left() + 46.0;
                        let text_w = (rect.right() - text_left - 8.0).max(60.0);
                        ui.painter().text(
                            Pos2::new(text_left, rect.top() + 14.0),
                            egui::Align2::LEFT_CENTER,
                            format!("Page {}", i + 1),
                            egui::FontId::new(12.5, super::theme::semibold_family()),
                            text_primary(),
                        );
                        let mut job = egui::text::LayoutJob {
                            wrap: egui::text::TextWrapping {
                                max_width: text_w,
                                max_rows: 2,
                                break_anywhere: true,
                                overflow_character: Some('\u{2026}'),
                            },
                            ..Default::default()
                        };
                        let q_norm = doc.doc_search_query.trim().to_lowercase();
                        let font_id = egui::FontId::proportional(11.0);
                        if !q_norm.is_empty() {
                            let low = snippet.to_lowercase();
                            let mut cursor = 0usize;
                            while cursor < snippet.len() {
                                if let Some(rel) = low[cursor..].find(&q_norm) {
                                    let m_start = cursor + rel;
                                    let m_end = (m_start + q_norm.len()).min(snippet.len());
                                    if m_start > cursor {
                                        job.append(&snippet[cursor..m_start], 0.0, egui::TextFormat::simple(font_id.clone(), text_muted()));
                                    }
                                    job.append(
                                        &snippet[m_start..m_end],
                                        0.0,
                                        egui::TextFormat {
                                            font_id: egui::FontId::new(11.0, super::theme::semibold_family()),
                                            color: accent_color(),
                                            background: accent_color().gamma_multiply(0.18),
                                            ..Default::default()
                                        },
                                    );
                                    cursor = m_end;
                                } else {
                                    job.append(&snippet[cursor..], 0.0, egui::TextFormat::simple(font_id.clone(), text_muted()));
                                    break;
                                }
                            }
                        } else {
                            job.append(snippet.as_str(), 0.0, egui::TextFormat::simple(font_id, text_muted()));
                        }
                        let galley = ui.painter().layout_job(job);
                        let text_clip = Rect::from_min_max(Pos2::new(text_left, rect.top() + 24.0), Pos2::new(rect.right() - 6.0, rect.bottom() - 4.0));
                        ui.painter().with_clip_rect(text_clip).galley(Pos2::new(text_left, rect.top() + 25.0), galley, text_muted());
                        if resp.clicked() {
                            jump = Some(*i);
                            // The first match on that page becomes the active (orange) one.
                            if let Some(h) = doc.doc_search_hits.iter().position(|h| h.page_index == *i) {
                                doc.doc_search_idx = h;
                            }
                        }
                    }
                });
            });
        });
    super::motion::pop_layer(
        ctx,
        area.response.layer_id,
        egui::Id::new("doc_search_pop"),
        Pos2::new(176.0, avail.top() + 6.0),
        0.94,
    );
    if let Some(doc) = app.active_doc_mut() {
        if let Some(p) = jump {
            doc.go_to_page(p);
        }
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            doc.doc_search_open = false;
        }
    }
}

/// Right Inspector Drawers matching Screenshots 13, 14, 15.
pub fn show_workspace_right_drawer(ctx: &egui::Context, app: &mut NoteSysApp) {
    if app.presentation_mode || app.open_docs.is_empty() {
        return;
    }
    if app.right_drawer == RightDrawer::AddPage {
        app.add_page_open = true;
        app.right_drawer = RightDrawer::None;
    }
    if app.right_drawer != RightDrawer::None {
        app.drawer_content = app.right_drawer;
    }
    if app.right_drawer == RightDrawer::None {
        return;
    }
    let screen = ctx.screen_rect();
    let avail = ctx.available_rect();
    let target_w: f32 = if app.right_drawer == RightDrawer::Knowledge { 420.0 } else { 328.0 };
    let w = target_w.min(screen.width() - 16.0);
    let top = avail.top() + 6.0;
    let max_h = (screen.bottom() - top - 12.0).max(200.0);
    let drawer_tag: u8 = match app.right_drawer {
        RightDrawer::PageOptions => 1,
        RightDrawer::ShareExport => 2,
        RightDrawer::SmartTools => 3,
        RightDrawer::ElementsLibrary => 4,
        RightDrawer::Audio => 5,
        RightDrawer::Knowledge => 6,
        _ => 0,
    };
    let area = egui::Area::new(egui::Id::new("workspace_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(Pos2::new(screen.right() - w - 8.0, top))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, Margin::same(12), |ui| {
                ui.set_width(w - 24.0);
                ui.set_max_height(max_h - 24.0);
                let title = match app.right_drawer {
                    RightDrawer::PageOptions => "More",
                    RightDrawer::ShareExport => "Share and Export",
                    RightDrawer::SmartTools => "Math & Smart Tools",
                    RightDrawer::ElementsLibrary => "Elements",
                    RightDrawer::Audio => "Audio",
                    RightDrawer::Knowledge => "Knowledge",
                    RightDrawer::AddPage | RightDrawer::Settings | RightDrawer::None => "",
                };
                if !title.is_empty() && !matches!(app.right_drawer, RightDrawer::ElementsLibrary) {
                    drawer_header(ui, title, &mut app.right_drawer);
                }
                let body_max_h = (max_h - 68.0).max(120.0);
                ScrollArea::vertical().id_salt(drawer_tag).max_height(body_max_h).auto_shrink([false, true]).show(ui, |ui| match app.right_drawer {
                    RightDrawer::PageOptions => show_page_options_drawer(ui, app),
                    RightDrawer::ShareExport => show_share_export_drawer(ui, app),
                    RightDrawer::SmartTools => show_smart_tools_drawer(ui, app),
                    RightDrawer::ElementsLibrary => show_elements_drawer(ui, app),
                    RightDrawer::Audio => show_audio_drawer(ui, app),
                    RightDrawer::Knowledge => super::knowledge::show_drawer(ui, app),
                    RightDrawer::AddPage | RightDrawer::Settings | RightDrawer::None => {}
                });
            });
        });
    super::motion::pop_layer(
        ctx,
        area.response.layer_id,
        egui::Id::new(("workspace_popover_pop", drawer_tag)),
        Pos2::new(screen.right() - w * 0.5 - 8.0, top),
        0.94,
    );
    // A press anywhere below the toolbar and outside the popover dismisses it.
    let rect = area.response.rect;
    let press = ctx.input(|i| if i.pointer.any_pressed() { i.pointer.interact_pos() } else { None });
    if let Some(pos) = press
        && !rect.contains(pos)
        && pos.y > avail.top()
        && app.right_drawer != RightDrawer::None
    {
        app.right_drawer = RightDrawer::None;
    }
}

/// Add Page modal sheet styled consistently with the Settings sheet.
pub fn show_add_page_sheet(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.add_page_open || app.open_docs.is_empty() {
        return;
    }
    let mut should_close = false;
    let out = super::widgets::settings_sheet(ctx, "add_page_sheet", "Add Page", "Done", 480.0, 560.0, |ui| {
        use super::widgets::{Trail, group, menu_item, section_label};
        section_label(ui, "Placement");
        super::widgets::segmented(
            ui,
            &mut app.add_page_position,
            &[(InsertPosition::Before, "Before"), (InsertPosition::After, "After"), (InsertPosition::LastPage, "Last Page")],
        );
        ui.add_space(10.0);

        let (cur_tmpl, cur_theme) = app
            .active_doc()
            .map(|d| (d.notebook.default_template, d.notebook.default_theme))
            .unwrap_or((PaperTemplate::RuledNarrow, PaperTheme::White));
        let page_landscape = app.active_doc().and_then(|d| d.notebook.pages.get(d.active_page)).is_some_and(|p| p.is_landscape());
        let page_size = app.active_doc().and_then(|d| d.notebook.pages.get(d.active_page)).map(|p| p.paper_size()).unwrap_or(PaperSize::A4);

        section_label(ui, "Recent templates");
        let mut quick = vec![cur_tmpl];
        for t in [PaperTemplate::Dotted, PaperTemplate::Grid, PaperTemplate::RuledNarrow, PaperTemplate::Blank] {
            if quick.len() < 3 && !quick.contains(&t) {
                quick.push(t);
            }
        }
        let mut add: Option<PaperTemplate> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let cw = ((ui.available_width() - 24.0) / 3.0).floor();
            for (i, t) in quick.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(cw);
                    let ch = super::preview::card_height(page_size, cw, page_landscape).min(126.0);
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(cw, ch), Sense::click());
                    super::preview::paint_template_art(ui.painter(), rect, *t, cur_theme, page_size, page_landscape);
                    ui.painter().rect_stroke(rect, 6.0, Stroke::new(1.0_f32, if resp.hovered() { accent_color() } else { Color32::TRANSPARENT }), egui::StrokeKind::Inside);
                    if resp.clicked() {
                        add = Some(*t);
                    }
                    ui.add_space(4.0);
                    ui.label(RichText::new(if i == 0 { "Current Template".to_owned() } else { t.label().to_owned() }).size(super::theme::FONT_SUBTITLE).color(text_secondary()));
                });
            }
        });
        if let Some(t) = add {
            app.insert_blank_page(app.add_page_position, t, cur_theme);
            app.notify(format!("Added {} page", t.label()));
            should_close = true;
        }

        ui.add_space(12.0);
        let more_id = egui::Id::new("add_page_more_templates");
        let mut more: bool = ui.data(|d| d.get_temp(more_id)).unwrap_or(false);
        section_label(ui, "More options");
        group(ui, "", "", |ui| {
            if menu_item(ui, true, Some(IconKind::Page), "More from Templates\u{2026}", None, if more { Trail::Check(true) } else { Trail::Chevron }).clicked() {
                more = !more;
            }
            if menu_item(ui, false, Some(IconKind::Image), "Image", None, Trail::None).clicked() {
                app.insert_image_page();
                should_close = true;
            }
            if let Some(path) = app.copied_page.as_ref().map(|f| f.path().to_owned())
                && menu_item(ui, false, Some(IconKind::Duplicate), "Paste copied page", None, Trail::None).clicked() {
                    app.import_pages_from_path(path, app.add_page_position);
                    should_close = true;
                }
            if menu_item(ui, false, Some(IconKind::Import), "Import\u{2026}", None, Trail::Chevron).clicked() {
                super::sheets::open_import(app, true);
                should_close = true;
            }
        });
        ui.data_mut(|d| d.insert_temp(more_id, more));
        if more {
            ui.add_space(10.0);
            let mut picked = cur_tmpl;
            if super::preview::template_gallery(ui, &mut picked, cur_theme, page_size, page_landscape) {
                app.insert_blank_page(app.add_page_position, picked, cur_theme);
                app.notify(format!("Added {} page", picked.label()));
                should_close = true;
            }
        }
    });
    if out.done || out.cancel || should_close {
        app.add_page_open = false;
    }
}

fn show_page_options_drawer(ui: &mut Ui, app: &mut NoteSysApp) {
    use super::widgets::{Trail, group, menu_item, section_label};
    let (page_num, total, is_bookmarked, mut tmpl, mut theme) = match app.active_doc() {
        Some(doc) => {
            let Some(p) = doc.notebook.pages.get(doc.active_page) else { return };
            (doc.active_page + 1, doc.notebook.pages.len(), p.bookmarked, p.template, p.theme)
        }
        None => return,
    };
    let sub_id = egui::Id::new("more_sub_page");
    let mut sub: u8 = ui.data(|d| d.get_temp(sub_id)).unwrap_or(0);
    let back = |ui: &mut Ui, title: &str, sub: &mut u8| {
        ui.horizontal(|ui| {
            if super::icons::dark_icon_button(ui, IconKind::ChevronLeft, false, "Back", 28.0).clicked() {
                *sub = 0;
            }
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.label(RichText::new(title).strong().size(14.0).color(text_primary()));
            });
        });
        ui.add_space(4.0);
    };
    macro_rules! page_op {
        ($doc:ident, $idx:ident, $body:block) => {
            if let Some($doc) = app.active_doc_mut() {
                let $idx = $doc.active_page;
                $body
            }
        };
    }
    match sub {
        1 => {
            back(ui, "Rotate Page", &mut sub);
            group(ui, "", "", |ui| {
                for (i, (label, turns)) in [("Clockwise 90\u{b0}", 1), ("Counter Clockwise 90\u{b0}", 3), ("180\u{b0}", 2)].into_iter().enumerate() {
                    if menu_item(ui, i == 0, Some(IconKind::Rotate), label, None, Trail::None).clicked() {
                        page_op!(doc, idx, {
                            doc.push_undo_snapshot(idx);
                            for _ in 0..turns {
                                doc.notebook.pages[idx].rotate_90();
                            }
                            doc.invalidate_quadtree(idx);
                            doc.dirty = true;
                        });
                        app.notify(match turns { 1 => "Page turned 90\u{b0} clockwise \u{2713}", 3 => "Page turned 90\u{b0} counter-clockwise \u{2713}", _ => "Page turned 180\u{b0} \u{2713}" });
                    }
                }
            });
        }
        2 => {
            back(ui, "Delete Specific Items", &mut sub);
            let sel_id = egui::Id::new("more_delete_sel");
            let mut sel: [bool; 8] = ui.data(|d| d.get_temp(sel_id)).unwrap_or([false; 8]);
            section_label(ui, "Tool");
            let names = ["Pen", "Pencil", "Highlighter", "Tape", "Text", "Images", "Sticky Notes", "Shapes"];
            group(ui, "", "", |ui| {
                for i in 0..names.len() {
                    super::widgets::row(ui, i == 0, names[i], |ui| {
                        super::widgets::switch(ui, &mut sel[i]);
                    });
                }
            });
            ui.data_mut(|d| d.insert_temp(sel_id, sel));
            ui.add_space(8.0);
            let count = app.active_doc().and_then(|d| {
                let p = d.notebook.pages.get(d.active_page)?;
                let mut n = 0;
                n += if sel[0] { p.strokes.iter().filter(|s| !matches!(s.tool, PenTool::Pencil | PenTool::Highlighter)).count() } else { 0 };
                n += if sel[1] { p.strokes.iter().filter(|s| s.tool == PenTool::Pencil).count() } else { 0 };
                n += if sel[2] { p.strokes.iter().filter(|s| s.tool == PenTool::Highlighter).count() } else { 0 };
                n += if sel[3] { p.tape_strips.len() } else { 0 };
                n += if sel[4] { p.text_boxes.len() } else { 0 };
                n += if sel[5] { p.images.len() } else { 0 };
                n += if sel[6] { p.sticky_notes.len() } else { 0 };
                n += if sel[7] { p.shapes.len() } else { 0 };
                Some(n)
            }).unwrap_or(0);
            let label = format!("Delete Page Items ({count})");
            let btn = ui.add_enabled(count > 0, egui::Button::new(RichText::new(label).color(Color32::WHITE).strong()).fill(ACCENT_DANGER).min_size(Vec2::new(ui.available_width(), 32.0)));
            if btn.clicked() {
                page_op!(doc, idx, {
                    doc.push_undo_snapshot(idx);
                    let p = &mut doc.notebook.pages[idx];
                    p.strokes.retain(|s| match s.tool {
                        PenTool::Pencil => !sel[1],
                        PenTool::Highlighter => !sel[2],
                        _ => !sel[0],
                    });
                    if sel[3] { p.tape_strips.clear(); }
                    if sel[4] { p.text_boxes.clear(); }
                    if sel[5] { p.images.clear(); }
                    if sel[6] { p.sticky_notes.clear(); }
                    if sel[7] { p.shapes.clear(); }
                    p.recognized_ink.retain(|span| span.stroke_ids.iter().all(|id| p.strokes.iter().any(|s| s.id == *id)));
                    doc.invalidate_quadtree(idx);
                    doc.dirty = true;
                });
                if let Some((_, rect)) = app.last_page_rects.iter().find(|(index, _)| *index + 1 == page_num) {
                    super::motion_components::trigger_undoable_dust(ui.ctx(), rect.intersect(ui.ctx().screen_rect()).shrink(4.0), text_muted());
                }
                app.notify_undoable("Deleted selected items");
            }
        }
        3 => {
            back(ui, "Change Template", &mut sub);
            let mut tmpl_changed = false;
            let page_landscape = app.active_doc().and_then(|d| d.notebook.pages.get(d.active_page)).is_some_and(|p| p.is_landscape());
            let page_size = app.active_doc().and_then(|d| d.notebook.pages.get(d.active_page)).map(|p| p.paper_size()).unwrap_or(PaperSize::A4);
            if super::preview::theme_chips(ui, &mut theme) {
                tmpl_changed = true;
            }
            ui.add_space(8.0);
            if super::preview::template_gallery(ui, &mut tmpl, theme, page_size, page_landscape) {
                tmpl_changed = true;
            }
            ui.add_space(6.0);
            if menu_item(ui, true, Some(IconKind::Image), "Import stationery image\u{2026}", None, Trail::None).clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Stationery", &["png", "jpg", "jpeg"]).pick_file()
            {
                match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|bytes| {
                    image::load_from_memory(&bytes).map_err(|e| e.to_string())?;
                    Ok(bytes)
                }) {
                    Ok(bytes) => page_op!(doc, i, {
                        doc.push_undo_snapshot(i);
                        let key = format!("paper_{}", Uuid::new_v4());
                        doc.assets.files.insert(key.clone(), bytes);
                        doc.dirty = true;
                        doc.notebook.pages[i].background_asset = Some(key);
                        doc.notebook.pages[i].template = PaperTemplate::Blank;
                    }),
                    Err(e) => app.notify(format!("Could not import stationery: {e}")),
                }
            }
            if tmpl_changed {
                page_op!(doc, idx, {
                    doc.push_undo_snapshot(idx);
                    doc.notebook.pages[idx].background_asset = None;
                    doc.notebook.pages[idx].template = tmpl;
                    doc.notebook.pages[idx].theme = theme;
                    doc.dirty = true;
                });
            }
        }
        4 => {
            back(ui, "Go to Page", &mut sub);
            let page_picker = ui.make_persistent_id("document_page_picker");
            if let Some(page) = super::nsm::pagination(ui, page_picker, page_num, total) {
                page_op!(doc, _i, { doc.go_to_page(page - 1); });
            }
            ui.horizontal(|ui| {
                ui.label(format!("Page (1-{total})"));
                let field = ui.add(egui::TextEdit::singleline(&mut app.goto_page_text).desired_width(60.0));
                if field.has_focus()
                    && let Ok(n) = app.goto_page_text.trim().parse::<usize>()
                    && (1..=total).contains(&n)
                {
                    app.goto_preview = Some(n - 1);
                }
                let go = ui.button("Go").clicked() || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if go && let Ok(n) = app.goto_page_text.trim().parse::<usize>() && (1..=total).contains(&n) {
                    page_op!(doc, _i, { doc.go_to_page(n - 1); });
                }
            });
        }
        _ => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Page {page_num} of {total}")).strong().size(super::theme::FONT_ROW).color(text_primary()));
            });
            ui.add_space(6.0);
            group(ui, "", "", |ui| {
                let fav_label = if is_bookmarked { "Remove from Favorites" } else { "Add to Favorites" };
                if menu_item(ui, true, Some(IconKind::Bookmark), fav_label, None, Trail::None).clicked() {
                    page_op!(doc, idx, {
                        doc.notebook.pages[idx].bookmarked = !is_bookmarked;
                        doc.dirty = true;
                    });
                }
                if menu_item(ui, false, Some(IconKind::Duplicate), "Copy Page", None, Trail::None).clicked() {
                    app.copy_active_page();
                }
                if menu_item(ui, false, Some(IconKind::Rotate), "Rotate Page", None, Trail::Chevron).clicked() {
                    sub = 1;
                }
                if menu_item(ui, false, Some(IconKind::Page), "Change Template", None, Trail::Chevron).clicked() {
                    sub = 3;
                }
                if menu_item(ui, false, Some(IconKind::Search), "Go to Page", None, Trail::Chevron).clicked() {
                    sub = 4;
                }
                if menu_item(ui, false, Some(IconKind::List), "Add page to outline", None, Trail::None).clicked() {
                    app.sidebar_open = true;
                    app.sidebar_tab = super::state::SidebarTab::Outline;
                    app.right_drawer = RightDrawer::None;
                }
            });
            section_label(ui, "Clear or trash page");
            group(ui, "", "", |ui| {
                if menu_item(ui, true, Some(IconKind::Eraser), "Delete Specific Items", None, Trail::Chevron).clicked() {
                    sub = 2;
                }
                if menu_item(ui, false, Some(IconKind::Close), "Clear Page", None, Trail::None).clicked() {
                    page_op!(doc, idx, {
                        doc.push_undo_snapshot(idx);
                        doc.notebook.pages[idx].clear_annotations();
                        doc.invalidate_quadtree(idx);
                    });
                    app.notify_undoable("Page annotations cleared");
                }
                if total > 1 && menu_item(ui, false, Some(IconKind::Trash), "Move Page to Trash", None, Trail::None).clicked() {
                    page_op!(doc, idx, { doc.trash_page(idx); });
                    app.notify("Page moved to trash");
                }
            });
            if let Some(doc) = app.active_doc_mut() && !doc.notebook.deleted_pages.is_empty() {
                ui.collapsing(format!("Deleted pages ({})", doc.notebook.deleted_pages.len()), |ui| {
                    let mut recover = None;
                    for (i, item) in doc.notebook.deleted_pages.iter().enumerate().rev() {
                        if ui.button(format!("Restore page {}", item.index + 1)).clicked() { recover = Some(i); }
                    }
                    if let Some(i) = recover { doc.recover_page(i); }
                });
            }
            section_label(ui, "Object alignment");
            group(ui, "", "", |ui| {
                super::widgets::row_icon(ui, true, Some(IconKind::Grid), "Align Objects", |ui| {
                    super::widgets::switch(ui, &mut app.tools.align_objects);
                });
            });
            section_label(ui, "Tools");
            group(ui, "", "", |ui| {
                if menu_item(ui, true, Some(IconKind::Ruler), "Math Assist", None, Trail::Chevron).clicked() {
                    app.right_drawer = RightDrawer::SmartTools;
                }
                if menu_item(ui, false, Some(IconKind::Translate), "Translate\u{2026}", Some("Ctrl+Shift+T"), Trail::Chevron).clicked() {
                    app.open_translate(None);
                    app.right_drawer = RightDrawer::None;
                }
                super::widgets::row_icon(ui, false, Some(IconKind::ReadOnly), "Read-Only Mode", |ui| {
                    super::widgets::switch(ui, &mut app.tools.read_only);
                });
                super::widgets::row_icon(ui, false, Some(IconKind::Elements), "Show Annotations", |ui| {
                    super::widgets::switch(ui, &mut app.tools.show_annotations);
                });
                if menu_item(ui, false, Some(IconKind::Bookmark), "Word Dictionary", Some("Ctrl+Shift+D"), Trail::None).clicked() {
                    app.dict_lookup_open = true;
                    app.right_drawer = RightDrawer::None;
                }
                if menu_item(ui, false, Some(IconKind::Present), "Presentation Mode", None, Trail::Chevron).clicked() {
                    app.presentation_mode = true;
                    app.tools.active_tool = ActiveTool::LaserPointer;
                    app.right_drawer = RightDrawer::None;
                    app.notify("Move the Presentation window to your external display. Esc ends presentation.");
                }
            });
            section_label(ui, "Settings");
            group(ui, "", "", |ui| {
                let horiz = app.active_doc().is_some_and(|d| d.notebook.scroll_direction == ScrollDirection::Horizontal);
                super::widgets::row_icon(ui, true, Some(IconKind::SplitView), "Scrolling", |ui| {
                    let mut h = horiz;
                    if super::widgets::segmented(ui, &mut h, &[(false, "Vertical"), (true, "Horizontal")]) {
                        page_op!(doc, _i, {
                            doc.notebook.scroll_direction = if h { ScrollDirection::Horizontal } else { ScrollDirection::Vertical };
                            doc.dirty = true;
                        });
                    }
                });
                super::widgets::row_icon(ui, false, Some(IconKind::SplitView), "Sidebar", |ui| {
                    let mut right = app.sidebar_right;
                    if super::widgets::segmented(ui, &mut right, &[(false, "Left"), (true, "Right")]) {
                        app.sidebar_right = right;
                    }
                });
                let cur_layout = app.active_doc().map(|d| d.notebook.layout_mode).unwrap_or_default();
                super::widgets::row_icon(ui, false, Some(IconKind::Page), "Page Layout", |ui| {
                    use crate::model::document::PageLayoutMode;
                    let mut lm = cur_layout;
                    let lm_label = match lm {
                        PageLayoutMode::Single => "Single Page",
                        PageLayoutMode::TwoPage => "Two-Page Spread",
                        PageLayoutMode::CoverPage => "Cover Page",
                    };
                    if super::widgets::dropdown(
                        ui,
                        "more_layout_dd",
                        lm_label,
                        &mut lm,
                        &[
                            (PageLayoutMode::Single, "Single Page"),
                            (PageLayoutMode::TwoPage, "Two-Page Spread"),
                            (PageLayoutMode::CoverPage, "Cover Page"),
                        ],
                    ) {
                        page_op!(doc, _i, {
                            doc.notebook.layout_mode = lm;
                            doc.dirty = true;
                        });
                    }
                });
                super::widgets::row_icon(ui, false, Some(IconKind::Palette), "Page Color", |ui| {
                    use crate::model::settings::PageColorMode;
                    let mut cm = app.tools.page_color_mode;
                    let cm_label = match cm {
                        PageColorMode::Normal => "Original",
                        PageColorMode::InvertDark => "Dark Paper",
                        PageColorMode::Sepia => "Sepia",
                        PageColorMode::HighContrast => "High Contrast",
                        PageColorMode::CustomTint(_) => "Custom Tint",
                    };
                    if super::widgets::dropdown(
                        ui,
                        "more_page_color_dd",
                        cm_label,
                        &mut cm,
                        &[
                            (PageColorMode::Normal, "Original"),
                            (PageColorMode::InvertDark, "Dark Paper"),
                            (PageColorMode::Sepia, "Sepia"),
                            (PageColorMode::HighContrast, "High Contrast"),
                        ],
                    ) {
                        app.tools.page_color_mode = cm;
                    }
                });
                if menu_item(ui, false, Some(IconKind::Pen), "Stylus & palm", None, Trail::Chevron).clicked() {
                    app.settings_open = true;
                    app.right_drawer = RightDrawer::None;
                }
                if menu_item(ui, false, Some(IconKind::Gear), "Pages & margins", None, Trail::Chevron).clicked() {
                    app.doc_builder_open = true;
                    app.right_drawer = RightDrawer::None;
                }
                if menu_item(ui, false, Some(IconKind::ReadOnly), "PDF tools", None, Trail::Chevron).clicked() {
                    app.pdf_ops_open = true;
                    app.right_drawer = RightDrawer::None;
                }
                if menu_item(ui, false, Some(IconKind::Grid), "Paper templates\u{2026}", None, Trail::Chevron).clicked() {
                    app.custom_tpl_open = true;
                    app.right_drawer = RightDrawer::None;
                }
            });
        }
    }
    ui.data_mut(|d| d.insert_temp(sub_id, sub));
}

fn show_share_export_drawer(ui: &mut Ui, app: &mut NoteSysApp) {
    use super::widgets::{Trail, group, menu_item, section_label};

    section_label(ui, "Collaboration");
    group(ui, "", "", |ui| {
        if menu_item(ui, true, Some(IconKind::People), "Share\u{2026}", Some("Send a copy as a .notes file"), Trail::None).clicked() {
            app.export_active_notes_archive();
        }
    });

    section_label(ui, "Export");
    group(ui, "", "", |ui| {
        if menu_item(ui, true, Some(IconKind::Export), "Export This Page", None, Trail::None).clicked() {
            app.export_sheet = Some(super::state::ExportSheet { range: 1, ..Default::default() });
            app.right_drawer = RightDrawer::None;
        }
        if menu_item(ui, false, Some(IconKind::Import), "Export All\u{2026}", None, Trail::Chevron).clicked() {
            app.export_sheet = Some(Default::default());
            app.right_drawer = RightDrawer::None;
        }
        if menu_item(ui, false, Some(IconKind::Page), "Export as SVG", Some("Editable vector, opens in Figma or Inkscape"), Trail::None).clicked() {
            app.export_active_svg();
        }
        if menu_item(ui, false, Some(IconKind::Folder), "Export .notes Archive", Some("Self-contained ZIP"), Trail::None).clicked() {
            app.export_active_notes_archive();
        }
        if menu_item(ui, false, Some(IconKind::TextBox), "Export Text Reviews (.md)", Some("Highlights, comments, replies & measurements"), Trail::None).clicked() {
            app.export_text_reviews_file(true);
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Page range").size(11.5).color(text_muted()));
        ui.add(egui::TextEdit::singleline(&mut app.export_range_text).hint_text("e.g. 1-3, 5").desired_width(120.0));
        if app.export_range_text.trim().is_empty() {
            return;
        }
        if crate::ui::icons::compact_for(ui, "Export range").clicked() {
            app.export_range_mode = ExportRangeMode::CustomRange;
            app.export_active_vector_pdf();
        }
    });

    ui.menu_button("Print", |ui| {
        if ui.button("Print this page").clicked() { ui.close_menu(); app.print_pages(false); }
        if ui.button("Print all pages").clicked() { ui.close_menu(); app.print_pages(true); }
    });
    section_label(ui, "Presentation Mode");
    let styles = [
        ("Mirror Entire Screen", "Audience sees what presenter sees"),
        ("Mirror Presenter Page", "Audience doesn't see the interface"),
        ("Mirror Full Page", "Audience doesn't see interface & zoom"),
    ];
    group(ui, "", "", |ui| {
        for (i, (t, sub)) in styles.iter().enumerate() {
            if menu_item(ui, i == 0, Some(IconKind::Mirror), t, Some(sub), Trail::Check(app.presentation_style as usize == i)).clicked() {
                app.presentation_style = i as u8;
                app.presentation_mode = true;
                app.right_drawer = RightDrawer::None;
                app.tools.active_tool = ActiveTool::LaserPointer;
                app.notify("Move the Presentation window to your external display. Esc ends presentation.");
            }
        }
    });
}

fn show_smart_tools_drawer(ui: &mut Ui, app: &mut NoteSysApp) {
    use super::widgets::{Trail, full_width_button, group, menu_item};

    // 1. On-Device Math Assist & Symbolic Solver
    egui::CollapsingHeader::new(RichText::new("Math Assist").size(super::theme::FONT_ROW).color(text_primary())).id_salt("drawer_math").default_open(false).show(ui, |ui| {
        ui.add_space(4.0);
        super::widgets::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new("Math Assist (100% On-Device)").strong().size(super::theme::FONT_ROW).color(accent_color()));
            ui.label(
                RichText::new("Try: 2x + 5 = 17, x^2 - 5x + 6 = 0, d/dx(sin(x)), integrate(x^2, 0, 3)")
                    .size(super::theme::FONT_SUBTITLE)
                    .color(text_muted()),
            );
            ui.add(
                egui::TextEdit::singleline(&mut app.math_input)
                    .hint_text("Type an expression, equation, 18% of 250, or 5 km to mi")
                    .desired_width(f32::INFINITY),
            );
            // Live instant preview (cached across frames by input + math settings + theme)
            if !app.math_input.trim().is_empty() {
                let dark = super::theme::is_dark();
                let unit_id = crate::engine::math::angle_unit() as u8;
                let approx_id = crate::engine::math::approximation() as u8;
                let cache_key = (app.math_input.clone(), unit_id, approx_id, dark);
                type LiveMathPreviewCache = (
                    (String, u8, u8, bool),
                    String,
                    Option<egui::TextureHandle>,
                );
                let cached: Option<LiveMathPreviewCache> = ui.ctx().data(|d| d.get_temp(egui::Id::new("smart_math_live_preview")));
                let (live_ans, tex_opt) = if let Some((k, ans, tex)) = cached
                    && k == cache_key
                {
                    (ans, tex)
                } else {
                    let sol = solve_math_local(&app.math_input);
                    let ans = if sol.answer.starts_with("Could not") || sol.answer.starts_with("Enter an") {
                        String::new()
                    } else {
                        sol.answer
                    };
                    let latex = crate::engine::math::to_latex(&app.math_input);
                    let fg = if dark {
                        RgbaColor::rgb(235, 235, 240)
                    } else {
                        RgbaColor::rgb(28, 28, 30)
                    };
                    let tex = crate::engine::latex_svg::rasterize_latex_to_png(&latex, fg, 1.0)
                        .ok()
                        .and_then(|(png, _, _)| {
                            image::load_from_memory(&png).ok().and_then(|img| {
                                let rgba = img.to_rgba8();
                                let size = [rgba.width() as usize, rgba.height() as usize];
                                let ci = crate::engine::pdf_view::safe_color_image_rgba(size, rgba.as_raw())?;
                                crate::engine::pdf_view::safe_load_texture(
                                    ui.ctx(),
                                    "smart_math_latex_preview",
                                    ci,
                                    egui::TextureOptions::LINEAR,
                                )
                            })
                        });
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            egui::Id::new("smart_math_live_preview"),
                            (cache_key, ans.clone(), tex.clone()),
                        );
                    });
                    (ans, tex)
                };
                if let Some(tex) = &tex_opt {
                    let sz = tex.size_vec2();
                    let max_w = ui.available_width().max(60.0);
                    let scale = (max_w / sz.x.max(1.0)).min(28.0 / sz.y.max(1.0)).min(1.0);
                    ui.add_space(4.0);
                    ui.image((tex.id(), sz * scale));
                }
                if !live_ans.is_empty() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("=").size(13.0).color(text_muted()));
                        ui.label(
                            RichText::new(&live_ans)
                                .size(13.5)
                                .strong()
                                .family(super::theme::mono_family())
                                .color(accent_color()),
                        );
                    });
                }
            }
            // Angle unit + result format (from the Nebo math engine)
            ui.horizontal(|ui| {
                let mut unit = crate::engine::math::angle_unit();
                if super::widgets::segmented(
                    ui,
                    &mut unit,
                    &[(crate::engine::math::MathAngleUnit::Radians, "Rad"), (crate::engine::math::MathAngleUnit::Degrees, "Deg")],
                ) {
                    crate::engine::math::set_angle_unit(unit);
                }
                let mut ap = crate::engine::math::approximation();
                if super::widgets::segmented(
                    ui,
                    &mut ap,
                    &[
                        (crate::engine::math::MathApproximation::Decimal, "1.5"),
                        (crate::engine::math::MathApproximation::Fraction, "3/2"),
                    ],
                ) {
                    crate::engine::math::set_approximation(ap);
                }
            });
            ui.label(RichText::new("Also: 5!, 2x, 3(4+1), 2pi, min(a,b), asin/acos/atan, cbrt, log2").size(10.5).color(text_muted()));
            group(ui, "", "", |ui| {
                if menu_item(ui, true, Some(IconKind::Duplicate), "Copy LaTeX", None, Trail::None).clicked()
                    && let Ok(mut cb) = arboard::Clipboard::new()
                {
                    let _ = cb.set_text(crate::engine::math::to_latex(&app.math_input));
                    app.toast = Some(("LaTeX copied".into(), std::time::Instant::now()));
                    app.toast_undo = false;
                }
                if menu_item(ui, false, Some(IconKind::Duplicate), "Copy MathML", None, Trail::None).clicked()
                    && let Ok(mut cb) = arboard::Clipboard::new()
                {
                    let _ = cb.set_text(crate::engine::math::to_mathml(&app.math_input));
                    app.toast = Some(("MathML copied".into(), std::time::Instant::now()));
                    app.toast_undo = false;
                }
                if menu_item(ui, false, Some(IconKind::Check), "Solve & Teach Me", None, Trail::None).clicked() {
                    app.math_result = Some(solve_math_local(&app.math_input));
                }
                if let Some(res) = app.math_result.clone()
                    && menu_item(ui, false, Some(IconKind::Plus), "Stamp on Page", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                {
                    let p = doc.active_page;
                    doc.push_undo_snapshot(p);
                    doc.notebook.pages[p].text_boxes.push(TextBox {
                        id: Uuid::new_v4(),
                        x: 24.0,
                        y: 32.0,
                        width: 140.0,
                        height: 40.0,
                        text: format!("{}  =>  {}\n{}", res.input, res.answer, res.steps.join("\n")),
                        font_size_pt: 11.0,
                        color: RgbaColor::rgb(25, 65, 130),
                        background: Some(RgbaColor::new(235, 244, 255, 230)),
                        ..Default::default()
                    });
                }
            });

            if let Some(res) = &app.math_result {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("Answer: {}", res.answer)).size(14.5).strong().color(ACCENT_SUCCESS));
                for step in &res.steps {
                    ui.label(RichText::new(step).size(11.5).color(text_primary()));
                }
                if !res.verification.is_empty() {
                    ui.separator();
                    ui.label(RichText::new("Verification:").size(11.0).color(text_muted()));
                    let verify_col = status_success_text();
                    for v in &res.verification {
                        ui.label(RichText::new(v).size(11.0).color(verify_col));
                    }
                }
            }
        });
    });

    ui.add_space(8.0);

    // 2. OCR & Handwriting Recognition
    egui::CollapsingHeader::new(RichText::new("OCR & Handwriting").size(super::theme::FONT_ROW).color(text_primary())).id_salt("drawer_smartink").default_open(false).show(ui, |ui| {
        ui.add_space(4.0);
        super::widgets::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new("Apex OCR & Smart Ink").strong().size(super::theme::FONT_ROW).color(text_primary()));
            ui.add_space(2.0);
            if app.ocr.is_busy() {
                if full_width_button(ui, Some(IconKind::Stop), "Cancel OCR", false, true).clicked() {
                    app.cancel_manual_ocr();
                }
            } else {
                if full_width_button(ui, Some(IconKind::Search), "Run OCR on Current Page", true, false).clicked()
                    && let Some(p) = app.active_doc().map(|d| d.active_page)
                {
                    app.start_ocr(p);
                }
                if full_width_button(ui, Some(IconKind::Page), "Run OCR on All Pages", false, false).clicked() {
                    app.start_manual_ocr_all_pages();
                }
            }
            #[cfg(windows)]
            ui.add_enabled_ui(app.recognition.is_none(), |ui| {
                if full_width_button(ui, Some(IconKind::Pen), "Recognize Handwriting on This Device", false, false).clicked() {
                    app.recognize_page(ui.ctx().clone());
                }
            });
            #[cfg(not(windows))]
            if full_width_button(ui, Some(IconKind::Pen), "Group Ink for Manual Labeling", false, false).clicked()
                && let Some(doc) = app.active_doc_mut()
            {
                let p = doc.active_page;
                let spans = crate::engine::intelligence::cluster_ink_strokes(&doc.notebook.pages[p].strokes);
                let count = spans.len();
                doc.notebook.pages[p].recognized_ink = spans;
                doc.dirty = true;
                let msg = if count == 1 {
                    "Indexed 1 ink cluster for search & Smart Ink".to_string()
                } else {
                    format!("Indexed {count} ink clusters for search & Smart Ink")
                };
                app.notify(msg);
            }
            let md_for_page = app.active_doc().and_then(|d| {
                let pid = d.notebook.pages.get(d.active_page)?.id;
                app.last_ocr_markdown
                    .as_ref()
                    .filter(|(nid, pg_id, _)| *nid == d.notebook.id && *pg_id == pid)
                    .map(|(_, _, md)| md.clone())
            });
            group(ui, "", "", |ui| {
                let mut first = true;
                if let Some(md) = md_for_page {
                    if menu_item(ui, first, Some(IconKind::Duplicate), "Copy Recognized Markdown", None, Trail::None).clicked()
                        && let Ok(mut cb) = arboard::Clipboard::new()
                    {
                        let _ = cb.set_text(md.clone());
                        app.notify("Recognized Markdown copied");
                    }
                    first = false;
                    if menu_item(ui, first, Some(IconKind::TextBox), "Insert Markdown as Note Text", None, Trail::None).clicked()
                        && let Some(doc) = app.active_doc_mut()
                    {
                        let i = doc.active_page;
                        doc.push_undo_snapshot(i);
                        let id = Uuid::new_v4();
                        doc.notebook.pages[i].text_boxes.push(TextBox {
                            id,
                            x: 18.0,
                            y: 18.0,
                            width: 160.0,
                            height: 60.0,
                            text: md,
                            font_size_pt: 11.5,
                            color: RgbaColor::rgb(25, 25, 25),
                            ..Default::default()
                        });
                        doc.active_text_box_id = Some(id);
                        doc.dirty = true;
                    }
                }
                if menu_item(ui, first, Some(IconKind::AlignGuides), "Smart Ink: Straighten Handwriting Lines", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && !doc.notebook.pages.is_empty()
                {
                    let p = doc.active_page.min(doc.notebook.pages.len() - 1);
                    let lines = crate::engine::smart_ink::detect_ink_lines(&doc.notebook.pages[p].strokes);
                    if !lines.is_empty() {
                        doc.push_undo_snapshot(p);
                        let mut fixed = 0usize;
                        for line in &lines {
                            if crate::engine::smart_ink::straighten_line_baseline(&mut doc.notebook.pages[p].strokes, &line.stroke_indices) {
                                fixed += 1;
                            }
                        }
                        if fixed > 0 {
                            doc.notebook.pages[p].bump_ink();
                            doc.dirty = true;
                            app.notify(format!("Straightened {fixed} handwritten line(s)"));
                        } else {
                            app.notify(format!("Detected {} line(s); baselines already level", lines.len()));
                        }
                    } else {
                        app.notify("No handwritten lines found on this page");
                    }
                }
                first = false;
                if menu_item(ui, first, Some(IconKind::Sparkles), "Smart Ink: Beautify Handwriting", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && !doc.notebook.pages.is_empty()
                {
                    let p = doc.active_page.min(doc.notebook.pages.len() - 1);
                    if !doc.notebook.pages[p].strokes.is_empty() {
                        doc.push_undo_snapshot(p);
                        let touched = crate::engine::smart_ink::beautify_strokes(&mut doc.notebook.pages[p].strokes, 0.42);
                        if touched > 0 {
                            doc.notebook.pages[p].bump_ink();
                            doc.dirty = true;
                            app.notify(format!("Beautified {touched} handwritten stroke(s)"));
                        } else {
                            app.notify("No strokes needed beautification");
                        }
                    } else {
                        app.notify("No handwritten strokes on this page");
                    }
                }
                if menu_item(ui, first, Some(IconKind::AddPage), "Smart Ink: Insert Vertical Space (+15 mm)", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && !doc.notebook.pages.is_empty()
                {
                    let p = doc.active_page.min(doc.notebook.pages.len() - 1);
                    let split_y = doc.notebook.pages[p].height_mm * 0.5;
                    let layers = doc.notebook.layers.clone();
                    doc.push_undo_snapshot(p);
                    let moved = crate::engine::smart_ink::insert_vertical_space_filtered(
                        &mut doc.notebook.pages[p],
                        split_y,
                        15.0,
                        &layers,
                        None,
                    );
                    if moved > 0 {
                        doc.dirty = true;
                        app.notify(format!("Shifted {moved} object(s) down by 15 mm"));
                    } else {
                        app.notify("No unlocked objects below page midpoint");
                    }
                }
                if menu_item(ui, first, Some(IconKind::Minus), "Smart Ink: Remove Vertical Space (-15 mm)", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && !doc.notebook.pages.is_empty()
                {
                    let p = doc.active_page.min(doc.notebook.pages.len() - 1);
                    let split_y = doc.notebook.pages[p].height_mm * 0.5;
                    let layers = doc.notebook.layers.clone();
                    doc.push_undo_snapshot(p);
                    let moved = crate::engine::smart_ink::insert_vertical_space_filtered(
                        &mut doc.notebook.pages[p],
                        split_y,
                        -15.0,
                        &layers,
                        None,
                    );
                    if moved > 0 {
                        doc.dirty = true;
                        app.notify(format!("Pulled {moved} object(s) up by 15 mm"));
                    } else {
                        app.notify("No unlocked objects below page midpoint");
                    }
                }
                if menu_item(ui, first, Some(IconKind::AlignLeft), "Smart Ink: Reflow Selected Handwriting", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && doc.active_page < doc.notebook.pages.len()
                {
                    let p = doc.active_page;
                    let sel_ids = doc.lasso.stroke_ids.clone();
                    let indices: Vec<usize> = doc.notebook.pages[p]
                        .strokes
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| sel_ids.is_empty() || sel_ids.contains(&s.id))
                        .map(|(i, _)| i)
                        .collect();
                    if indices.len() >= 2 {
                        let target_w = (doc.notebook.pages[p].effective_dimensions_mm().0 * 0.78).max(60.0);
                        doc.push_undo_snapshot(p);
                        let moved = crate::engine::smart_ink::reflow_handwriting_paragraph(
                            &mut doc.notebook.pages[p].strokes,
                            &indices,
                            target_w,
                            None,
                        );
                        if moved > 0 {
                            doc.notebook.pages[p].bump_ink();
                            doc.invalidate_quadtree(p);
                            doc.dirty = true;
                            app.notify(format!("Reflowed {moved} stroke(s) cleanly into paragraph width"));
                        } else {
                            app.notify("Handwriting already fits target paragraph width");
                        }
                    } else {
                        app.notify("Write or lasso-select at least 2 strokes to reflow");
                    }
                }
                if menu_item(ui, first, Some(IconKind::Mirror), "Smart Ink: Mirror Selected Strokes", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                {
                    let p = doc.active_page;
                    let sel_ids = doc.lasso.stroke_ids.clone();
                    let indices: Vec<usize> = doc.notebook.pages[p]
                        .strokes
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| sel_ids.contains(&s.id))
                        .map(|(i, _)| i)
                        .collect();
                    if !indices.is_empty() {
                        doc.push_undo_snapshot(p);
                        let axis_x = indices
                            .iter()
                            .map(|&i| doc.notebook.pages[p].strokes[i].aabb.center().0)
                            .sum::<f32>()
                            / indices.len() as f32;
                        crate::engine::smart_ink::mirror_strokes_x(&mut doc.notebook.pages[p].strokes, &indices, axis_x);
                        doc.notebook.pages[p].bump_ink();
                        doc.dirty = true;
                        app.notify(format!("Mirrored {} selected stroke(s)", indices.len()));
                    } else {
                        app.notify("Select strokes with Lasso first");
                    }
                }
                if menu_item(ui, first, Some(IconKind::Rotate), "Smart Ink: Rotate Selected Strokes 90°", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && doc.active_page < doc.notebook.pages.len()
                {
                    let p = doc.active_page;
                    let sel_ids = doc.lasso.stroke_ids.clone();
                    let indices: Vec<usize> = doc.notebook.pages[p]
                        .strokes
                        .iter()
                        .enumerate()
                        .filter(|(_, s)| sel_ids.contains(&s.id))
                        .map(|(i, _)| i)
                        .collect();
                    if !indices.is_empty() {
                        doc.push_undo_snapshot(p);
                        let cx = indices.iter().map(|&i| doc.notebook.pages[p].strokes[i].aabb.center().0).sum::<f32>() / indices.len() as f32;
                        let cy = indices.iter().map(|&i| doc.notebook.pages[p].strokes[i].aabb.center().1).sum::<f32>() / indices.len() as f32;
                        crate::engine::smart_ink::rotate_strokes_about(&mut doc.notebook.pages[p].strokes, &indices, (cx, cy), std::f32::consts::FRAC_PI_2);
                        doc.notebook.pages[p].bump_ink();
                        doc.dirty = true;
                        app.notify(format!("Rotated {} selected stroke(s) 90°", indices.len()));
                    } else {
                        app.notify("Select strokes with Lasso first");
                    }
                }
                if menu_item(ui, first, Some(IconKind::TextBox), "Insert Recognized Ink as Text Box", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc_mut()
                    && doc.active_page < doc.notebook.pages.len()
                {
                    let i = doc.active_page;
                    let text = doc.notebook.pages[i].recognized_ink.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join(" ");
                    if !text.trim().is_empty() {
                        doc.push_undo_snapshot(i);
                        let id = Uuid::new_v4();
                        doc.notebook.pages[i].text_boxes.push(TextBox { id, x: 12., y: 12., width: 140., height: 35., text, font_size_pt: 12., color: RgbaColor::rgb(25, 25, 25), ..Default::default() });
                        doc.active_text_box_id = Some(id);
                    }
                }
            });
            if let Some(doc) = app.active_doc_mut() {
                let p = doc.active_page;
                let spans = &mut doc.notebook.pages[p].recognized_ink;
                for span in spans.iter_mut() {
                    ui.horizontal(|ui| {
                        if ui.text_edit_singleline(&mut span.text).changed() {
                            doc.dirty = true;
                        }
                    });
                }
            }
        });
    });

    ui.add_space(8.0);

    // 3. Language Translation
    if full_width_button(ui, Some(IconKind::Translate), "Open Translate\u{2026} (Ctrl+Shift+T)", false, false).clicked() {
        app.open_translate(None);
        app.right_drawer = RightDrawer::None;
    }

    ui.add_space(8.0);

    // 4. Generate Study Deck & Mind Map
    egui::CollapsingHeader::new(RichText::new("Study Tools").size(super::theme::FONT_ROW).color(text_primary())).id_salt("drawer_study").default_open(false).show(ui, |ui| {
        ui.add_space(4.0);
        super::widgets::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new("Study Generators").strong().size(super::theme::FONT_ROW).color(text_primary()));
            group(ui, "", "", |ui| {
                if menu_item(ui, true, Some(IconKind::Flashcards), "Auto Flashcards", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc()
                {
                    let cards = generate_flashcards_from_notebook(&doc.notebook);
                    let n = cards.len();
                    if n > 0 {
                        let mut deck =
                            FlashcardDeck::new(format!("{} — Cards", doc.notebook.title));
                        deck.cards = cards;
                        app.library.flashcard_decks.push(deck);
                        app.persist_library();
                        app.notify(format!("Generated {n} flashcards in Study & Decks!"));
                    } else {
                        app.notify("Add 'Term: Definition' notes to generate cards.");
                    }
                }
                if menu_item(ui, false, Some(IconKind::Grid), "Build Mind Map", None, Trail::None).clicked()
                    && let Some(doc) = app.active_doc()
                {
                    app.mind_map = Some(build_mind_map(&doc.notebook));
                }
            });

            if let Some(root) = &app.mind_map {
                ui.add_space(6.0);
                draw_mind_map_tree(ui, root, 0);
            }
        });
    });

    ui.add_space(8.0);

    // 5. Local Tasks & Dates (.ics + tasks.bin)
    egui::CollapsingHeader::new(RichText::new("Tasks & Dates").size(super::theme::FONT_ROW).color(text_primary())).id_salt("drawer_tasks").default_open(false).show(ui, |ui| {
        ui.add_space(4.0);
        show_local_tasks_card(ui, app);
    });
}

fn show_local_tasks_card(ui: &mut Ui, app: &mut NoteSysApp) {
    super::widgets::card(ui, |ui| {
        ui.label(RichText::new("Local Tasks & Dates").strong());
        ui.horizontal_wrapped(|ui| {
            if crate::ui::icons::row_for(ui, "Scan Notebook").clicked()
                && let Some(doc) = app.active_doc()
            {
                let found = crate::engine::intelligence::extract_local_tasks_and_dates(&doc.notebook, None);
                let added = app.task_store.merge_confirmed(found);
                let _ = app.task_store.save();
                app.notify(if added == 0 {
                    "No new tasks or dates found (use [ ] or TODO:)".to_string()
                } else {
                    format!("Added {added} local task(s) from notebook")
                });
            }
            if !app.task_store.items.is_empty() && crate::ui::icons::row_for(ui, "Export .ics").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("iCalendar", &["ics"]).set_file_name("notesys-tasks.ics").save_file() {
                    let ics = crate::model::tasks::serialize_items_to_ics(&app.task_store.items, chrono::Utc::now());
                    if let Err(e) = std::fs::write(&path, ics) {
                        app.notify(format!("Could not export .ics: {e}"));
                    } else {
                        app.notify("Exported tasks & dates to .ics");
                    }
                }
        });
        let mut changed = false;
        let mut remove_id = None;
        for item in &mut app.task_store.items {
            ui.horizontal(|ui| {
                if ui.checkbox(&mut item.completed, &item.title).changed() {
                    changed = true;
                }
                if let Some(d) = &item.date {
                    ui.label(RichText::new(d).size(11.0).color(text_muted()));
                }
                if super::icons::dark_icon_button(ui, IconKind::Trash, false, "Remove task", 24.0).clicked() {
                    remove_id = Some(item.id);
                }
            });
        }
        if let Some(id) = remove_id {
            app.task_store.items.retain(|t| t.id != id);
            changed = true;
        }
        if changed {
            let _ = app.task_store.save();
        }
    });
}

fn draw_mind_map_tree(ui: &mut Ui, node: &MindMapNode, depth: usize) {
    ui.horizontal(|ui| {
        ui.add_space(depth as f32 * 12.0);
        let prefix = if depth == 0 { "◆" } else { "└─" };
        ui.label(
            RichText::new(format!("{prefix} {}", node.label))
                .size(if depth == 0 { 13.0 } else { 11.5 })
                .color(if depth == 0 { accent_color() } else { text_primary() }),
        );
    });
    for child in &node.children {
        draw_mind_map_tree(ui, child, depth + 1);
    }
}

fn show_elements_drawer(ui: &mut Ui, app: &mut NoteSysApp) {
    drawer_header(ui, "Elements & Stickers", &mut app.right_drawer);
    ui.label(
        RichText::new("Select an element below, then click anywhere on the page to stamp it.")
            .size(11.5)
            .color(text_secondary()),
    );
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Tag:");
        ui.text_edit_singleline(&mut app.stamp_tag_filter);
    });
    ui.add_space(4.0);

    let filter = app.stamp_tag_filter.trim().to_lowercase();
    let mut delete_id = None;
    let mut arm_id = None;

    ScrollArea::vertical().show(ui, |ui| {
        for elem in &app.library.elements {
            if !filter.is_empty() {
                let tag_match = elem.tags.iter().any(|t| t.to_lowercase().contains(&filter))
                    || elem.name.to_lowercase().contains(&filter)
                    || elem.collection.to_lowercase().contains(&filter);
                if !tag_match {
                    continue;
                }
            }
            let selected = app.active_element_id == Some(elem.id);
            Frame::new()
                .fill(if selected {
                    sidebar_active()
                } else {
                    fill_soft()
                })
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(
                    1.0_f32,
                    if selected { accent_color() } else { Color32::TRANSPARENT },
                ))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (thumb, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                        super::preview::paint_element_thumbnail(ui.painter(), thumb, elem, PaperTheme::White);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&elem.name).strong());
                            ui.label(
                                RichText::new(format!(
                                    "{} · {:.0}×{:.0} mm",
                                    elem.collection, elem.width_mm, elem.height_mm
                                ))
                                .size(11.0)
                                .color(text_muted()),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Trash, false, "Delete element", 32.0).clicked() {
                                delete_id = Some(elem.id);
                            }
                            if ui.button(if selected { "Armed" } else { "Stamp" }).clicked() {
                                arm_id = Some(elem.id);
                            }
                        });
                    });
                });
            ui.add_space(8.0);
        }
    });

    if let Some(id) = arm_id {
        app.active_element_id = Some(id);
        app.tools.active_tool = ActiveTool::Elements;
    }
    if let Some(id) = delete_id {
        if app.active_element_id == Some(id) {
            app.active_element_id = None;
        }
        app.library.elements.retain(|e| e.id != id);
        app.persist_library();
    }
}

fn drawer_header(ui: &mut Ui, title: &str, _drawer: &mut RightDrawer) {
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).size(14.0).strong().color(text_primary()));
    });
    ui.add_space(4.0);
}

pub fn perform_undo(app: &mut NoteSysApp) {
    if let Some(doc) = app.active_doc_mut()
        && let Some(p) = doc.undo.undo(&mut doc.notebook.pages)
    {
        doc.invalidate_quadtree(p);
        doc.active_page = p;
        doc.notebook.touch();
        doc.dirty = true;
    }
}

pub fn perform_redo(app: &mut NoteSysApp) {
    if let Some(doc) = app.active_doc_mut()
        && let Some(p) = doc.undo.redo(&mut doc.notebook.pages)
    {
        doc.invalidate_quadtree(p);
        doc.active_page = p;
        doc.notebook.touch();
        doc.dirty = true;
    }
}

/// Page-local undo (C002/F245): reverts only the latest edit on the currently active page.
pub fn perform_page_local_undo(app: &mut NoteSysApp) {
    let undone = if let Some(doc) = app.active_doc_mut()
        && let Some(pid) = doc.notebook.pages.get(doc.active_page).map(|pg| pg.id)
        && let Some(p) = doc.undo.undo_for_page(&mut doc.notebook.pages, pid)
    {
        doc.invalidate_quadtree(p);
        doc.notebook.touch();
        doc.dirty = true;
        true
    } else {
        false
    };
    app.notify(if undone {
        "Undid latest edit on this page only"
    } else {
        "No page-local undo entries for this page"
    });
}

/// Page-local redo (C002/F245): reapplies the latest undone edit on the currently active page.
pub fn perform_page_local_redo(app: &mut NoteSysApp) {
    let redone = if let Some(doc) = app.active_doc_mut()
        && let Some(pid) = doc.notebook.pages.get(doc.active_page).map(|pg| pg.id)
        && let Some(p) = doc.undo.redo_for_page(&mut doc.notebook.pages, pid)
    {
        doc.invalidate_quadtree(p);
        doc.notebook.touch();
        doc.dirty = true;
        true
    } else {
        false
    };
    app.notify(if redone {
        "Redid edit on this page"
    } else {
        "No page-local redo entries for this page"
    });
}


/// Contents of the pen / highlighter / eraser popover (GoodNotes-style clean grouped cards).
fn show_tool_popover_contents(ui: &mut Ui, app: &mut NoteSysApp) {
    use super::icons::IconKind;
    use super::preview::{PenPreview, paint_eraser_preview, paint_pen_preview_animated};
    use super::widgets::{group, segmented, toggle};

    let width = 340.0_f32;
    ui.set_width(width);
    ui.spacing_mut().slider_width = width - 28.0;
    ui.spacing_mut().item_spacing.y = 8.0;

    let tool = app.tools.active_tool;
    let title = match tool {
        ActiveTool::Highlighter => "Highlighter",
        ActiveTool::Eraser => "Eraser",
        _ => match app.tools.pen_profile {
            PenTool::Pencil if app.tools.procreate_pen => "Procreate Pen",
            PenTool::Pencil => "Standard Pencil",
            _ => app.tools.pen_profile.label(),
        },
    };

    // Centered header title with compact close button on the right
    let header_rect = ui.allocate_space(Vec2::new(width, 28.0)).1;
    ui.painter().text(
        header_rect.center(),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(15.0),
        text_primary(),
    );
    let close_rect = Rect::from_center_size(
        Pos2::new(header_rect.right() - 14.0, header_rect.center().y),
        Vec2::splat(24.0),
    );
    let close_resp = ui.interact(close_rect, ui.id().with("popover_close"), Sense::click());
    if close_resp.hovered() {
        ui.painter().rect_filled(close_rect, 4.0, ui.visuals().widgets.hovered.bg_fill);
    }
    paint_icon(ui.painter(), close_rect.shrink(4.0), IconKind::Close, text_secondary());
    if close_resp.clicked() {
        app.tools.show_pen_popover = false;
    }

    // Preview on the paper the user is actually writing on.
    let theme = app
        .active_doc()
        .and_then(|d| d.notebook.pages.get(d.active_page))
        .map(|p| p.theme)
        .unwrap_or(PaperTheme::White);
    let (prev, _) = ui.allocate_exact_size(Vec2::new(width, 80.0), Sense::hover());

    let slider_hdr = |ui: &mut Ui, label: &str, val: String| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(11.0).color(text_muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(val).size(11.0).color(text_secondary()));
            });
        });
    };

    match tool {
        ActiveTool::Eraser => {
            paint_eraser_preview(ui.painter(), prev, app.tools.active_eraser_radius(), app.tools.eraser_mode, theme);
            group(ui, "ERASER SIZE", "", |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space(4.0);
                let idx = app.tools.eraser_size_idx.min(2);
                slider_hdr(ui, "RADIUS", format!("{:.1} mm", app.tools.eraser_sizes_mm[idx]));
                ui.add(super::widgets::LiquidSlider::new(&mut app.tools.eraser_sizes_mm[idx], 1.0..=30.0).show_value(false));
                ui.separator();
                ui.label(RichText::new("MODE").size(11.0).color(text_muted()));
                let mut mode = app.tools.eraser_mode;
                let modes: Vec<(crate::engine::eraser::EraserMode, &str)> =
                    crate::engine::eraser::EraserMode::ALL.iter().map(|m| (*m, m.label())).collect();
                if segmented(ui, &mut mode, &modes) {
                    app.tools.eraser_mode = mode;
                }
                ui.add_space(4.0);
            });
            group(ui, "SETTINGS", "", |ui| {
                toggle(ui, &mut app.tools.eraser_auto_deselect, "Auto-deselect after erasing");
            });
        }
        ActiveTool::Highlighter => {
            let idx = app.tools.hl_color_idx.min(4);
            let width_mm = app.tools.hl_widths_mm[app.tools.hl_width_idx.min(2)];
            let color = app.tools.hl_colors[idx];
            let preview = PenPreview {
                tool: PenTool::Highlighter,
                color: color.with_alpha(255),
                width_mm,
                curve: app.tools.pressure_curve,
                pressure_enabled: false,
                tilt_deg: 0.0,
                opacity: color.a as f32 / 255.0,
                brush: None,
            };
            paint_pen_preview_animated(ui, prev, &preview, theme);
            group(ui, "PROPERTIES", "", |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space(4.0);
                let wi = app.tools.hl_width_idx.min(2);
                slider_hdr(ui, "THICKNESS", format!("{:.1} mm", app.tools.hl_widths_mm[wi]));
                ui.add(super::widgets::LiquidSlider::new(&mut app.tools.hl_widths_mm[wi], 2.0..=16.0).show_value(false));
                ui.separator();
                let mut pct = color.a as f32 / 255.0 * 100.0;
                slider_hdr(ui, "OPACITY", format!("{:.0}%", pct));
                if ui.add(super::widgets::LiquidSlider::new(&mut pct, 15.0..=100.0).show_value(false)).changed() {
                    app.tools.hl_colors[idx] = color.with_alpha((pct / 100.0 * 255.0).round() as u8);
                }
                ui.add_space(4.0);
            });
            group(ui, "SETTINGS", "", |ui| {
                toggle(ui, &mut app.tools.hl_straight_line, "Draw in straight line");
            });
        }
        _ => {
            let idx = app.tools.pen_color_idx.min(4);
            let color = app.tools.pen_colors[idx];
            let preview = PenPreview {
                tool: app.tools.pen_profile,
                color: color.with_alpha(255),
                width_mm: app.tools.active_pen_width(),
                curve: app.tools.pressure_curve,
                pressure_enabled: app.tools.pressure_enabled,
                tilt_deg: 40.0 * app.tools.tilt_sensitivity,
                opacity: color.a as f32 / 255.0,
                brush: if app.tools.procreate_pen && app.tools.pen_profile == PenTool::Pencil { app.tools.procreate_brush } else { None },
            };
            paint_pen_preview_animated(ui, prev, &preview, theme);

            if app.tools.pen_profile == PenTool::Pencil && app.tools.procreate_pen {
                procreate_group(ui, app);
            }

            group(ui, "PROPERTIES", "", |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space(4.0);
                let wi = app.tools.pen_width_idx.min(2);
                slider_hdr(ui, "THICKNESS", format!("{:.2} mm", app.tools.pen_widths_mm[wi]));
                ui.add(super::widgets::LiquidSlider::new(&mut app.tools.pen_widths_mm[wi], 0.15..=6.0).logarithmic(true).show_value(false));
                ui.separator();

                let mut pct = color.a as f32 / 255.0 * 100.0;
                slider_hdr(ui, "OPACITY", format!("{:.0}%", pct));
                if ui.add(super::widgets::LiquidSlider::new(&mut pct, 20.0..=100.0).show_value(false)).changed() {
                    app.tools.pen_colors[idx] = color.with_alpha((pct / 100.0 * 255.0).round() as u8);
                }
                ui.separator();

                let pressure_label = if app.tools.pressure_enabled {
                    match app.tools.pressure_curve {
                        PressureCurve::Soft => "Soft",
                        PressureCurve::Linear => "Linear",
                        PressureCurve::Firm => "Firm",
                        PressureCurve::Exponential => "Exponential",
                        PressureCurve::Custom => "Custom",
                    }
                } else {
                    "Off"
                };
                slider_hdr(ui, "PRESSURE SENSITIVITY", pressure_label.to_owned());
                ui.horizontal(|ui| {
                    toggle(ui, &mut app.tools.pressure_enabled, "Enable");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(app.tools.pressure_enabled, |ui| {
                            let curves = [
                                (PressureCurve::Soft, "Soft"),
                                (PressureCurve::Linear, "Linear"),
                                (PressureCurve::Firm, "Firm"),
                            ];
                            let mut c = app.tools.pressure_curve;
                            if segmented(ui, &mut c, &curves) {
                                app.tools.pressure_curve = c;
                            }
                        });
                    });
                });
                ui.separator();

                slider_hdr(ui, "TILT SHADING", format!("{:.0}%", app.tools.tilt_sensitivity * 100.0));
                ui.add(super::widgets::LiquidSlider::new(&mut app.tools.tilt_sensitivity, 0.0..=1.0).show_value(false));
                ui.separator();

                if app.tools.pen_profile == PenTool::Calligraphy {
                    slider_hdr(ui, "NIB ANGLE", format!("{:.0}\u{00b0}", app.tools.calligraphy_angle_deg));
                    if ui.add(super::widgets::LiquidSlider::new(&mut app.tools.calligraphy_angle_deg, 0.0..=90.0).show_value(false)).changed() {
                        crate::engine::smoothing_core::set_calligraphy_angle_deg(app.tools.calligraphy_angle_deg);
                    }
                    ui.separator();
                }

                slider_hdr(ui, "STROKE STABILIZATION", format!("{:.0}%", (app.tools.pen_stabilization / 0.95).clamp(0.0, 1.0) * 100.0));
                ui.add(super::widgets::LiquidSlider::new(&mut app.tools.pen_stabilization, 0.0..=0.95).show_value(false));
                ui.add_space(4.0);
            });

            group(ui, "SETTINGS", "", |ui| {
                toggle(ui, &mut app.tools.draw_and_hold, "Draw and Hold (snap shapes)");
                ui.separator();
                toggle(ui, &mut app.tools.circle_to_lasso, "Circle to lasso");
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Hover cursor").size(12.5).color(text_primary()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        use super::state::PenCursorStyle as C;
                        let styles = [
                            (C::Circle, "Circle"),
                            (C::Dot, "Dot"),
                            (C::Crosshair, "Cross"),
                            (C::System, "OS"),
                        ];
                        segmented(ui, &mut app.tools.pen_cursor_style, &styles);
                    });
                });
            });
        }
    }
}
