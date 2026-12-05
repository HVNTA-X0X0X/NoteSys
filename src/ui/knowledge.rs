//! Unified native NoteSys Knowledge workspace:
//! combines structured Page Blocks, Live Links/Backlinks/Tags/Graph (powered directly by
//! `app.knowledge_index`), and Relational Databases in a full-window workspace.

use egui::{Pos2, RichText, Sense, Stroke, Ui, Vec2};
use notesys_design_system::tokens::ObsidianNotionPalette;

use crate::engine::knowledge::{NodeId, TagId};
use crate::engine::vault::{export_json_canvas, serialize_frontmatter};
use super::state::{NoteSysApp, RightDrawer};
use super::theme::*;
use super::widgets::{context_card, segmented, status_pill, tool_chip};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum KnowledgeTab {
    Home,
    #[default]
    Blocks,
    Links,
    Databases,
    Objects,
    Tasks,
    Research,
    Universe,
    Brain,
    Journal,
    Edgeless,
    Tiles,
}

const TYPING_HOT_WINDOW: std::time::Duration = std::time::Duration::from_millis(150);
const KNOWLEDGE_SYNC_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(200);

fn last_typing_id() -> egui::Id {
    egui::Id::new("notesys_last_typing")
}

pub(crate) fn track_typing(ctx: &egui::Context) -> bool {
    let (now, typed) = ctx.input(|input| {
        let typed = input.events.iter().any(|event| matches!(event,
            egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Ime(_)
            | egui::Event::Key { key: egui::Key::Backspace | egui::Key::Delete | egui::Key::Enter, pressed: true, .. }
        ));
        (input.time, typed)
    });
    if typed {
        ctx.data_mut(|data| data.insert_temp(last_typing_id(), now));
        ctx.request_repaint_after(TYPING_HOT_WINDOW);
    }
    ctx.data(|data| data.get_temp::<f64>(last_typing_id()))
        .is_some_and(|last| now - last < TYPING_HOT_WINDOW.as_secs_f64())
}

fn sync_after_typing(ctx: &egui::Context, app: &mut NoteSysApp) {
    let now = ctx.input(|input| input.time);
    if let Some(last) = ctx.data(|data| data.get_temp::<f64>(last_typing_id())) {
        let remaining = KNOWLEDGE_SYNC_DEBOUNCE.as_secs_f64() - (now - last);
        if remaining > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
            return;
        }
    }
    app.sync_knowledge_index();
}

pub fn open(app: &mut NoteSysApp, tab: KnowledgeTab) {
    app.sync_knowledge_index();
    app.knowledge_tab = tab;
    app.knowledge_open = true;
}

pub(crate) fn open_vault(_ctx: &egui::Context) {}

/// Unified NoteSys Knowledge workspace:
/// Fuses Notion (sidebar tree, breadcrumbs, page blocks, typed properties, relational databases)
/// and Obsidian (left icon ribbon, multi-tab strip, local Markdown vault, [[wikilinks]], backlinks,
/// live graph & infinite .canvas) into a single seamless native interface.
pub fn show_embedded(ui: &mut Ui, app: &mut NoteSysApp) {
    sync_after_typing(ui.ctx(), app);

    let canvas_id = egui::Id::new("knowledge_canvas_open");
    let mut canvas = ui.data(|data| data.get_temp::<bool>(canvas_id)).unwrap_or(false);
    let history_id = egui::Id::new("knowledge_history_open");
    let composer_id = egui::Id::new("knowledge_composer_open");
    let mut history = ui.data(|data| data.get_temp::<bool>(history_id)).unwrap_or(false);
    let mut composer = ui.data(|data| data.get_temp::<bool>(composer_id)).unwrap_or(false);
    let reading_id = egui::Id::new("knowledge_reading");
    let heading_id = reading_id.with("heading");
    let mut reading = ui.data(|data| data.get_temp::<bool>(reading_id)).unwrap_or(false);
    let anchor = ui.data_mut(|data| data.remove_temp::<String>(heading_id));
    let mut create_daily = false;
    let mut import_vault = false;
    let mut export_markdown = false;
    let mut open_workspace = false;
    let mut use_template = false;
    let mut create_note: Option<String> = None;
    let mut jump_nb: Option<uuid::Uuid> = None;
    let mut quick_block: Option<crate::model::document::BlockKind> = None;
    let mut rename_commit: Option<(uuid::Uuid, String, String)> = None;
    let mut fm_add: Option<(String, String)> = None;
    let mut fm_del: Option<String> = None;
    let mut export_canvas = false;
    let mut quick_capture_text: Option<String> = None;
    let mut notion_zip_import = false;
    let mut unlinked_fix: Option<(uuid::Uuid, String)> = None;

    // Persistent UI state in egui temp memory
    let id_rail = egui::Id::new("kb_left_rail_open");
    let id_insp = egui::Id::new("kb_right_insp_open");
    let id_full = egui::Id::new("kb_full_width");
    let id_vmode = egui::Id::new("kb_vault_mode"); // 0 = Files, 1 = Tags, 2 = Bookmarks
    let id_cmd_open = egui::Id::new("kb_cmd_palette_open");
    let id_cmd_q = egui::Id::new("kb_cmd_palette_query");
    let id_ren_open = egui::Id::new("kb_rename_open");
    let id_ren_buf = egui::Id::new("kb_rename_buf");
    let id_qcap_open = egui::Id::new("kb_quick_capture_open");
    let id_qcap_buf = egui::Id::new("kb_quick_capture_buf");
    let mut left_open = ui.ctx().data(|d| d.get_temp::<bool>(id_rail)).unwrap_or(true);
    let mut right_open = ui.ctx().data(|d| d.get_temp::<bool>(id_insp)).unwrap_or(true);
    let mut full_width = ui.ctx().data(|d| d.get_temp::<bool>(id_full)).unwrap_or(false);
    let mut vault_mode = ui.ctx().data(|d| d.get_temp::<u8>(id_vmode)).unwrap_or(0);
    let mut cmd_open = ui.ctx().data(|d| d.get_temp::<bool>(id_cmd_open)).unwrap_or(false);
    let mut cmd_query = ui.ctx().data(|d| d.get_temp::<String>(id_cmd_q)).unwrap_or_default();
    let mut rename_open = ui.ctx().data(|d| d.get_temp::<bool>(id_ren_open)).unwrap_or(false);
    let mut rename_buf = ui.ctx().data(|d| d.get_temp::<String>(id_ren_buf)).unwrap_or_default();
    let mut qcap_open = ui.ctx().data(|d| d.get_temp::<bool>(id_qcap_open)).unwrap_or(false);
    let mut qcap_buf = ui.ctx().data(|d| d.get_temp::<String>(id_qcap_buf)).unwrap_or_default();

    if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, egui::Key::I)) {
        qcap_open = !qcap_open;
    }

    if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::P)) {
        cmd_open = !cmd_open;
        cmd_query.clear();
    }
    let switch_id = egui::Id::new("knowledge_quick_switch");
    let requested_switch = ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
    let mut switch_query = ui.data(|data| data.get_temp::<Option<String>>(switch_id)).flatten();
    let mut focus_switch = requested_switch;
    if requested_switch {
        switch_query = Some(String::new());
    }

    let obs = ObsidianNotionPalette::for_dark(is_dark());
    let kb_accent = accent_color();

    // Flush 36px Obsidian Top Title/Tab Bar (view navigation lives strictly on the vertical icon ribbon)
    let top_bar = egui::Frame::new()
        .fill(token_color(obs.tab_bar_bg))
        .corner_radius(egui::CornerRadius::ZERO)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_min_height(28.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if super::icons::dark_icon_button(
                    ui,
                    super::icons::IconKind::Sidebar,
                    left_open,
                    "Toggle Vault Explorer",
                    28.0,
                )
                .clicked()
                {
                    left_open = !left_open;
                }
                ui.separator();

                let mut switch_tab: Option<usize> = None;
                for (ti, d) in app.open_docs.iter().enumerate() {
                    let is_active = !app.knowledge_vault.open && ti == app.active_tab;
                    if super::widgets::tab(ui, &d.notebook.title, is_active).clicked() {
                        app.knowledge_vault.open = false;
                        switch_tab = Some(ti);
                    }
                }
                if let Some(ti) = switch_tab {
                    app.active_tab = ti;
                }
                if super::icons::dark_icon_button(ui, super::icons::IconKind::Plus, false, "New Knowledge Page", 24.0).clicked() {
                    app.knowledge_vault.open = false;
                    create_note = Some(format!("Untitled {}", chrono::Local::now().format("%H:%M")));
                }

                if app.knowledge_vault.has_vault() {
                    let vault_label = format!("Vault (.md · {})", app.knowledge_vault.vault_note_count());
                    if super::widgets::tab(ui, &vault_label, app.knowledge_vault.open)
                        .on_hover_text("Browse & edit mounted Obsidian Markdown folder")
                        .clicked()
                    {
                        app.knowledge_vault.open = !app.knowledge_vault.open;
                    }
                    if !app.open_docs.is_empty()
                        && ui
                            .small_button("Sync → DB")
                            .on_hover_text("Interlace mounted Markdown files into a Relational Database")
                            .clicked()
                        && let Some(vdb) = app.knowledge_vault.build_notion_database()
                        && let Some(doc) = app.open_docs.get_mut(app.active_tab)
                    {
                        app.database_ui.active_db_idx = doc.notebook.databases.len();
                        doc.notebook.databases.push(vdb);
                        doc.dirty = true;
                        doc.notebook.touch();
                        app.knowledge_vault.open = false;
                        app.knowledge_tab = KnowledgeTab::Databases;
                        app.notify("Vault synced to Knowledge Database");
                    }
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if super::icons::dark_icon_button(
                        ui,
                        super::icons::IconKind::SplitView,
                        right_open,
                        "Toggle Inspector",
                        28.0,
                    )
                    .clicked()
                    {
                        right_open = !right_open;
                    }
                    ui.menu_button("⋯", |ui| {
                        ui.checkbox(&mut full_width, "Full-width page (Notion)");
                        ui.separator();
                        if ui.button("Quick switcher  Ctrl+O").clicked() {
                            switch_query = Some(String::new());
                            focus_switch = true;
                            ui.close_menu();
                        }
                        if ui.button("Command palette  Ctrl+P").clicked() {
                            cmd_open = true;
                            cmd_query.clear();
                            ui.close_menu();
                        }
                        if ui.button("Open Infinite Canvas (.canvas)").clicked() { canvas = true; ui.close_menu(); }
                        if ui.button("Note history").clicked() { history = true; ui.close_menu(); }
                        if ui.button("Today's Daily Note").clicked() { create_daily = true; ui.close_menu(); }
                        if ui.button("Mount local Obsidian folder…").clicked() {
                            app.knowledge_vault.mount_folder_dialog();
                            ui.close_menu();
                        }
                        if ui.button("Import Markdown / CSV / ZIP…").clicked() { import_vault = true; ui.close_menu(); }
                    });
                });
            });
        })
        .response
        .rect;
    ui.painter().line_segment(
        [Pos2::new(top_bar.left(), top_bar.bottom()), Pos2::new(top_bar.right(), top_bar.bottom())],
        Stroke::new(1.0_f32, token_color(obs.border)),
    );

    // If the user opened a mounted local .md Obsidian folder inside the unified workspace, render it
    // seamlessly beneath the shared Notion+Obsidian top chrome (with Canvas modal support).
    if app.knowledge_vault.open {
        super::knowledge_vault::show(ui, &mut app.knowledge_vault);
        if let Some(path) = app.knowledge_vault.requested_canvas.take() {
            match super::knowledge_canvas::open_path(ui, path) {
                Ok(()) => canvas = true,
                Err(error) => {
                    app.notify(error);
                    canvas = true;
                }
            }
        }
        super::knowledge_canvas::show(ui, app, &mut canvas);
        ui.data_mut(|data| {
            data.insert_temp(canvas_id, canvas);
            data.insert_temp(id_rail, left_open);
            data.insert_temp(id_insp, right_open);
            data.insert_temp(id_full, full_width);
        });
        return;
    }

    if let Some(query) = switch_query.as_mut() {
        let mut open = true;
        egui::Window::new("Switch note")
            .id(switch_id)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .resizable(false)
            .collapsible(false)
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                let response = ui.add(egui::TextEdit::singleline(query)
                    .hint_text("Find a note by title")
                    .desired_width(385.0));
                if focus_switch {
                    response.request_focus();
                }
                let query = query.trim().to_lowercase();
                let mut notes: Vec<_> = app.library.notebooks.iter()
                    .filter(|note| !note.locked && !note.trashed
                        && note.workspace == app.library.active_workspace)
                    .filter_map(|note| {
                        let title = note.title.to_lowercase();
                        let offset = title.find(&query)?;
                        Some((offset, title, note))
                    })
                    .collect();
                notes.sort_unstable_by(|a, b| (a.0, &a.1, a.2.id).cmp(&(b.0, &b.1, b.2.id)));
                if notes.is_empty() {
                    ui.weak("No matching notes");
                }
                if response.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter))
                {
                    jump_nb = notes.first().map(|(_, _, note)| note.id);
                }
                egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
                    for (_, _, note) in notes {
                        if ui.selectable_label(false, &note.title).clicked() {
                            jump_nb = Some(note.id);
                        }
                    }
                });
            });
        if !open || jump_nb.is_some()
            || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            switch_query = None;
        }
    }
    ui.data_mut(|data| data.insert_temp(switch_id, switch_query.clone()));

    // Command palette
    if cmd_open {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(bg_popover())
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(12))
            .stroke(Stroke::new(1.0_f32, accent_color()))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Command Palette");
                    ui.add(
                        egui::TextEdit::singleline(&mut cmd_query)
                            .hint_text("Type a command (daily, graph, database, canvas, rename)…")
                            .desired_width(320.0),
                    );
                    if ui.small_button("Close").clicked() {
                        cmd_open = false;
                    }
                });
                let q = cmd_query.trim().to_ascii_lowercase();
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let cmds = [
                        ("home", "Open Knowledge Home Dashboard"),
                        ("capture", "Quick Capture to Inbox"),
                        ("daily", "Open Today's Daily Note"),
                        ("new", "Create New Vault Note"),
                        ("graph", "Open Interactive Graph View"),
                        ("blocks", "Open Page Blocks Editor"),
                        ("database", "Open Relational Databases"),
                        ("objects", "Open Anytype Objects & Types"),
                        ("tasks", "Open OpenTodo Tasks Hub"),
                        ("canvas", "Export Active Note as .canvas"),
                        ("rename", "Rename Note & Auto-Update [[Links]]"),
                    ];
                    for (id, label) in cmds {
                        if q.is_empty() || label.to_ascii_lowercase().contains(&q) || id.contains(&q) {
                            if ui.button(label).clicked() {
                                match id {
                                    "home" => app.knowledge_tab = KnowledgeTab::Home,
                                    "capture" => qcap_open = true,
                                    "daily" => create_daily = true,
                                    "new" => create_note = Some(format!("Note {}", chrono::Local::now().format("%H:%M"))),
                                    "graph" => app.knowledge_tab = KnowledgeTab::Links,
                                    "blocks" => app.knowledge_tab = KnowledgeTab::Blocks,
                                    "database" => app.knowledge_tab = KnowledgeTab::Databases,
                                    "objects" => app.knowledge_tab = KnowledgeTab::Objects,
                                    "tasks" => app.knowledge_tab = KnowledgeTab::Tasks,
                                    "canvas" => export_canvas = true,
                                    "rename" => {
                                        if let Some(d) = app.active_doc() {
                                            rename_buf = d.notebook.title.clone();
                                            rename_open = true;
                                        }
                                    }
                                    _ => {}
                                }
                                cmd_open = false;
                            }
                        }
                    }
                });
            });
    }

    let avail = ui.available_size();
    let ribbon_w = if avail.x >= 360.0 { 44.0 } else { 0.0 };
    let target_left = if left_open && avail.x >= 520.0 { (avail.x * 0.21).clamp(192.0, 240.0) } else { 0.0 };
    let target_right = if right_open && avail.x >= 820.0 { (avail.x * 0.23).clamp(216.0, 272.0) } else { 0.0 };
    let left_w = super::motion::spring_spec_to(ui.ctx(), egui::Id::new("kb_left_anim"), target_left, super::motion::SPRING_SNAPPY);
    let right_w = super::motion::spring_spec_to(ui.ctx(), egui::Id::new("kb_right_anim"), target_right, super::motion::SPRING_SNAPPY);
    let show_vault = left_w > 12.0;
    let show_inspector = right_w > 12.0;
    let pane_gap = 0.0_f32;
    let used = ribbon_w + if show_vault { left_w } else { 0.0 } + if show_inspector { right_w } else { 0.0 };
    let center_w = (avail.x - used).max(220.0);

    let active_nb_id = app.active_doc().map(|d| d.notebook.id);
    let active_title = app
        .active_doc()
        .map(|d| d.notebook.title.clone())
        .unwrap_or_else(|| "Select or create a note".to_string());
    let active_node = active_nb_id.and_then(|id| app.knowledge_index.node_for_notebook(id));
    let active_fm = app
        .active_doc()
        .map(|d| d.notebook.frontmatter.clone())
        .unwrap_or_default();

    let needle = app.links.filter.trim().to_ascii_lowercase();
    let tag_filter = needle.strip_prefix('#');
    let text_filter = needle.strip_prefix("text:").map(str::trim);
    let metadata: std::collections::HashMap<_, _> = app.library.notebooks.iter()
        .filter(|meta| !meta.locked && !meta.trashed && meta.workspace == app.library.active_workspace)
        .map(|meta| (meta.id, meta)).collect();
    let vault_nodes: Vec<(NodeId, String, Option<uuid::Uuid>, usize)> = app
        .knowledge_index
        .all_nodes()
        .filter(|(nid, title, notebook)| {
            if let Some(query) = text_filter {
                return notebook.is_some_and(|id| {
                    let saved_body = metadata.get(&id).map_or("", |meta| meta.search_corpus.as_str());
                    let matches_live = app.open_docs.iter().find(|doc| doc.notebook.id == id)
                        .is_some_and(|doc| doc.notebook.flow_text.to_lowercase().contains(query));
                    matches_live || saved_body.to_lowercase().contains(query)
                });
            }
            if let Some(tf) = tag_filter {
                app.knowledge_index
                    .tags_for_node(*nid)
                    .iter()
                    .any(|&tid: &TagId| {
                        app.knowledge_index
                            .tag_name(tid)
                            .is_some_and(|n| n.contains(tf))
                    })
            } else {
                needle.is_empty() || title.to_ascii_lowercase().contains(&needle)
            }
        })
        .map(|(nid, title, nb_id)| {
            let bl = app.knowledge_index.backlinks(nid).len();
            (nid, title.to_string(), nb_id, bl)
        })
        .collect();
    let all_tags: Vec<String> = app.knowledge_index.all_tags().to_vec();
    let fav_nbs: Vec<(uuid::Uuid, String)> = app
        .library
        .notebooks
        .iter()
        .filter(|n| !n.trashed && n.favorite && n.workspace == app.library.active_workspace)
        .map(|n| (n.id, n.title.clone()))
        .collect();

    // Explicit edge-to-edge Obsidian split-pane dock (zero gaps, 1px hairline borders).
    let pane_h = avail.y.max(360.0);
    let (dock_rect, _) = ui.allocate_exact_size(Vec2::new(avail.x.max(320.0), pane_h), Sense::hover());
    let mut cur_x = dock_rect.left();
    let top_y = dock_rect.top();

    // 0. OBSIDIAN ICON RIBBON (44px far-left dock)
    if ribbon_w > 0.0 {
        let rib_rect = egui::Rect::from_min_size(Pos2::new(cur_x, top_y), Vec2::new(ribbon_w, pane_h));
        cur_x += ribbon_w + pane_gap;
        let mut rib_ui = ui.new_child(egui::UiBuilder::new().max_rect(rib_rect).layout(egui::Layout::top_down(egui::Align::Center)));
        rib_ui.set_clip_rect(rib_rect);
        egui::Frame::new()
            .fill(token_color(obs.ribbon_bg))
            .corner_radius(egui::CornerRadius::ZERO)
            .inner_margin(egui::Margin::symmetric(4, 8))
            .show(&mut rib_ui, |ui| {
                ui.set_min_height((pane_h - 16.0).max(200.0));
                ui.spacing_mut().item_spacing.y = 8.0;
                let rib_btn = |ui: &mut Ui, icon: super::icons::IconKind, active: bool, tip: &str| {
                    let r = super::icons::dark_icon_button(ui, icon, active, tip, 32.0);
                    if active {
                        let bar = egui::Rect::from_min_size(Pos2::new(r.rect.left() - 3.0, r.rect.top() + 6.0), Vec2::new(3.0, r.rect.height() - 12.0));
                        ui.painter().rect_filled(bar, 1.5, kb_accent);
                    }
                    r
                };
                if rib_btn(ui, super::icons::IconKind::Search, switch_query.is_some(), "Quick Switcher (Ctrl+O)").clicked() {
                    switch_query = Some(String::new());
                    focus_switch = true;
                    ui.data_mut(|data| data.insert_temp(switch_id, switch_query.clone()));
                }
                if rib_btn(ui, super::icons::IconKind::Terminal, cmd_open, "Command Palette (Ctrl+P)").clicked() {
                    cmd_open = !cmd_open;
                    cmd_query.clear();
                }
                ui.separator();
                if rib_btn(ui, super::icons::IconKind::Home, !canvas && app.knowledge_tab == KnowledgeTab::Home, "Knowledge Home Dashboard").clicked() {
                    app.knowledge_tab = KnowledgeTab::Home;
                }
                if rib_btn(ui, super::icons::IconKind::Plus, qcap_open, "Quick Capture to Inbox (Ctrl+Shift+I)").clicked() {
                    qcap_open = !qcap_open;
                }
                if rib_btn(ui, super::icons::IconKind::Page, !canvas && app.knowledge_tab == KnowledgeTab::Blocks, "Markdown Page & Blocks Editor").clicked() {
                    app.knowledge_tab = KnowledgeTab::Blocks;
                }
                if rib_btn(ui, super::icons::IconKind::GraphNetwork, app.knowledge_tab == KnowledgeTab::Links, "Obsidian Interactive Graph").clicked() {
                    app.knowledge_tab = KnowledgeTab::Links;
                }
                if rib_btn(ui, super::icons::IconKind::DatabaseGrid, app.knowledge_tab == KnowledgeTab::Databases, "Relational Databases").clicked() {
                    app.knowledge_tab = KnowledgeTab::Databases;
                }
                if rib_btn(ui, super::icons::IconKind::Elements, app.knowledge_tab == KnowledgeTab::Objects, "Anytype Objects & Types").clicked() {
                    app.knowledge_tab = KnowledgeTab::Objects;
                }
                if rib_btn(ui, super::icons::IconKind::Check, app.knowledge_tab == KnowledgeTab::Tasks, "OpenTodo Tasks Hub").clicked() {
                    app.knowledge_tab = KnowledgeTab::Tasks;
                }
                if rib_btn(ui, super::icons::IconKind::Sparkles, app.knowledge_tab == KnowledgeTab::Research, "Research Synthesis & Cards").clicked() {
                    app.knowledge_tab = KnowledgeTab::Research;
                }
                if rib_btn(ui, super::icons::IconKind::Radial, app.knowledge_tab == KnowledgeTab::Universe, "Knowledge 3.0 · 3D Universe").clicked() {
                    app.knowledge_tab = KnowledgeTab::Universe;
                }
                if rib_btn(ui, super::icons::IconKind::Palette, app.knowledge_tab == KnowledgeTab::Brain, "Knowledge 3.0 · 3D Brain").clicked() {
                    app.knowledge_tab = KnowledgeTab::Brain;
                }
                if rib_btn(ui, super::icons::IconKind::Calendar, app.knowledge_tab == KnowledgeTab::Journal, "Knowledge 3.0 · Daily Journal & Mood").clicked() {
                    app.knowledge_tab = KnowledgeTab::Journal;
                }
                if rib_btn(ui, super::icons::IconKind::Shapes, app.knowledge_tab == KnowledgeTab::Edgeless, "Knowledge 3.0 · AFFiNE Edgeless Canvas").clicked() {
                    app.knowledge_tab = KnowledgeTab::Edgeless;
                }
                if rib_btn(ui, super::icons::IconKind::Grid, app.knowledge_tab == KnowledgeTab::Tiles, "Knowledge 3.0 · xTiles Board").clicked() {
                    app.knowledge_tab = KnowledgeTab::Tiles;
                }
                if rib_btn(ui, super::icons::IconKind::InfiniteCanvas, canvas, "Obsidian Infinite Canvas").clicked() {
                    canvas = !canvas;
                }
                if rib_btn(ui, super::icons::IconKind::Calendar, false, "Open Today's Daily Note").clicked() {
                    create_daily = true;
                }
                ui.separator();
                if rib_btn(ui, super::icons::IconKind::Folder, app.knowledge_vault.has_vault() || app.knowledge_vault.open, "Local Obsidian Vault Folder (.md)").clicked() {
                    if app.knowledge_vault.has_vault() {
                        app.knowledge_vault.open = !app.knowledge_vault.open;
                    } else {
                        app.knowledge_vault.mount_folder_dialog();
                    }
                }
                if rib_btn(ui, super::icons::IconKind::Import, false, "Import Markdown / CSV / ZIP").clicked() {
                    import_vault = true;
                }
            });
        ui.painter().line_segment(
            [Pos2::new(rib_rect.right(), rib_rect.top()), Pos2::new(rib_rect.right(), rib_rect.bottom())],
            Stroke::new(1.0_f32, token_color(obs.border)),
        );
    }

    // 1. LEFT PANE: Obsidian Vault Explorer
    if show_vault {
        let left_rect = egui::Rect::from_min_size(Pos2::new(cur_x, top_y), Vec2::new(left_w, pane_h));
        cur_x += left_w + pane_gap;
        let mut left_ui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect).layout(egui::Layout::top_down(egui::Align::Min)));
        left_ui.set_clip_rect(left_rect);
        egui::Frame::new()
            .fill(token_color(obs.sidebar_bg))
            .corner_radius(egui::CornerRadius::ZERO)
            .inner_margin(egui::Margin::same(12))
            .show(&mut left_ui, |ui| {
                ui.set_min_height((pane_h - 24.0).max(200.0));
                let mut v_idx = usize::from(vault_mode);
                if super::motion_components::tab_pill_compact(ui, "kb_vault_mode_pill", &["Files", "Tags", "Starred"], &mut v_idx) {
                    vault_mode = v_idx as u8;
                }
                ui.add_space(6.0);
                egui::Frame::new()
                    .fill(token_color(obs.surface_elevated))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .stroke(Stroke::new(1.0_f32, token_color(obs.border)))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (sr, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                            super::icons::paint_icon(ui.painter(), sr, super::icons::IconKind::Search, token_color(obs.text_muted));
                            let search = ui.add(
                                egui::TextEdit::singleline(&mut app.links.filter)
                                    .frame(false)
                                    .hint_text("Filter or #tag\u{2026}")
                                    .desired_width((left_w - 64.0).max(60.0)),
                            );
                            if search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                                jump_nb = vault_nodes.iter().find_map(|(_, _, id, _)| *id);
                            }
                        });
                    });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if tool_chip(ui, "+ New Page", true).clicked() {
                        let name = if app.links.filter.trim().is_empty() || app.links.filter.starts_with('#') {
                            format!("Note {}", chrono::Local::now().format("%H:%M"))
                        } else {
                            app.links.filter.trim().to_string()
                        };
                        create_note = Some(name);
                    }
                    if tool_chip(ui, "Daily", false).clicked() {
                        create_daily = true;
                    }
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("knowledge_vault_tree")
                    .max_height((pane_h - 170.0).max(160.0))
                    .show(ui, |ui| {
                        match vault_mode {
                            1 => {
                                if all_tags.is_empty() {
                                    ui.label(RichText::new("Add #tags in notes to organize automatically.").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                                }
                                for t in &all_tags {
                                    let chip = format!("#{t}");
                                    let sel = app.links.filter.eq_ignore_ascii_case(&chip);
                                    if ui.selectable_label(sel, RichText::new(&chip).size(FONT_ROW)).clicked() {
                                        app.links.filter = if sel { String::new() } else { chip };
                                        vault_mode = 0;
                                    }
                                }
                            }
                            2 => {
                                if fav_nbs.is_empty() {
                                    ui.label(RichText::new("Star pages to bookmark them here.").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                                }
                                for (id, title) in &fav_nbs {
                                    if ui.selectable_label(active_nb_id == Some(*id), RichText::new(title).size(FONT_ROW)).clicked() {
                                        jump_nb = Some(*id);
                                    }
                                }
                            }
                            _ => {
                                if vault_nodes.is_empty() {
                                    ui.label(RichText::new("No matching pages in vault.").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                                }
                                for (_, title, nb_id, bl_count) in &vault_nodes {
                                    let is_cur = active_nb_id.is_some() && *nb_id == active_nb_id;
                                    ui.horizontal(|ui| {
                                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                                        super::icons::paint_icon(
                                            ui.painter(),
                                            ir,
                                            super::icons::IconKind::Page,
                                            if is_cur { kb_accent } else { token_color(obs.text_muted) },
                                        );
                                        let label = if *bl_count > 0 {
                                            format!("{title} ({bl_count})")
                                        } else {
                                            title.clone()
                                        };
                                        if ui.selectable_label(is_cur, RichText::new(label).size(FONT_ROW)).clicked() {
                                            if let Some(id) = nb_id {
                                                jump_nb = Some(*id);
                                            } else {
                                                create_note = Some(title.clone());
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
            });
        ui.painter().line_segment(
            [Pos2::new(left_rect.right(), left_rect.top()), Pos2::new(left_rect.right(), left_rect.bottom())],
            Stroke::new(1.0_f32, token_color(obs.border)),
        );
    }

    // 2. CENTER PANE: Obsidian Markdown Editor + Structured Blocks / Interactive Graph / Databases
    let center_rect = egui::Rect::from_min_size(Pos2::new(cur_x, top_y), Vec2::new(center_w, pane_h));
    cur_x += center_w + pane_gap;
    let mut center_ui = ui.new_child(egui::UiBuilder::new().max_rect(center_rect).layout(egui::Layout::top_down(egui::Align::Min)));
    center_ui.set_clip_rect(center_rect);
    egui::Frame::new()
        .fill(token_color(obs.canvas_bg))
        .corner_radius(egui::CornerRadius::ZERO)
        .inner_margin(egui::Margin::same(12))
        .show(&mut center_ui, |ui| {
            let inner_w = if full_width { (center_w - 28.0).max(200.0) } else { (center_w - 28.0).min(720.0).max(200.0) };
            ui.set_min_height((pane_h - 24.0).max(200.0));

            // Breadcrumb & Page Actions Row
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Vault").size(FONT_SUBTITLE).color(token_color(obs.text_muted)));
                ui.label(RichText::new("/").size(FONT_SUBTITLE).color(token_color(obs.text_muted)));
                if rename_open && let Some(id) = active_nb_id {
                    ui.add(egui::TextEdit::singleline(&mut rename_buf).desired_width(180.0));
                    if tool_chip(ui, "Rename & Update Links", true).clicked() && !rename_buf.trim().is_empty() {
                        rename_commit = Some((id, active_title.clone(), rename_buf.trim().to_string()));
                        rename_open = false;
                    }
                    if tool_chip(ui, "Cancel", false).clicked() {
                        rename_open = false;
                    }
                } else {
                    ui.label(RichText::new(&active_title).size(13.5).strong().color(token_color(obs.text_primary)));
                    if active_nb_id.is_some() {
                        ui.menu_button("Actions", |ui| {
                            if ui.button("Open in canvas workspace").clicked() { open_workspace = true; ui.close_menu(); }
                            if ui.button("Export Markdown\u{2026}").clicked() { export_markdown = true; ui.close_menu(); }
                            if app.active_doc().is_some_and(|d| d.notebook.kind == crate::model::document::DocumentKind::TextDocument) {
                                if ui.button("Use as template").clicked() { use_template = true; ui.close_menu(); }
                                if ui.button("Compose").clicked() { composer = true; ui.close_menu(); }
                            }
                            if ui.button("Rename & Update Links\u{2026}").clicked() {
                                rename_buf = active_title.clone();
                                rename_open = true;
                                ui.close_menu();
                            }
                        });
                    }
                }
                if app.knowledge_tab == KnowledgeTab::Blocks && app.active_doc().is_some() {
                    ui.menu_button("/ Block", |ui| {
                        use crate::model::document::BlockKind;
                        for kind in BlockKind::ALL {
                            if ui.button(kind.label()).clicked() {
                                quick_block = Some(kind);
                                ui.close_menu();
                            }
                        }
                    });
                }
            });
            ui.separator();
            if qcap_open {
                egui::Frame::new()
                    .fill(token_color(obs.surface_elevated))
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .stroke(Stroke::new(1.0_f32, kb_accent))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Inbox Capture").size(FONT_SUBTITLE).strong().color(kb_accent));
                            let te = ui.add(
                                egui::TextEdit::singleline(&mut qcap_buf)
                                    .hint_text("Write a quick thought -> - HH:MM Inbox entry…")
                                    .frame(false)
                                    .desired_width((inner_w - 192.0).max(120.0)),
                            );
                            if ((te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                || tool_chip(ui, "Capture", !qcap_buf.trim().is_empty()).clicked())
                                && !qcap_buf.trim().is_empty()
                            {
                                quick_capture_text = Some(qcap_buf.trim().to_owned());
                                qcap_buf.clear();
                                qcap_open = false;
                            }
                            if ui.small_button("×").clicked() {
                                qcap_open = false;
                            }
                        });
                    });
                ui.add_space(4.0);
            }

            // Centered Obsidian / Notion Document Surface (max 720px) / Interactive Graph / Databases
            let prev_tab_id = egui::Id::new("kb_prev_tab_idx");
            let cur_tab_i = app.knowledge_tab as i32;
            let prev_tab_i = ui.data(|d| d.get_temp::<i32>(prev_tab_id)).unwrap_or(cur_tab_i);
            let slide_dir = if cur_tab_i >= prev_tab_i { 1.0_f32 } else { -1.0_f32 };
            ui.data_mut(|d| d.insert_temp(prev_tab_id, cur_tab_i));
            let (tab_dx, tab_alpha) = super::motion::directional_slide_offset(
                ui.ctx(),
                egui::Id::new("kb_center_tab_slide"),
                cur_tab_i as usize,
                slide_dir,
                16.0_f32,
            );
            ui.set_opacity(tab_alpha);
            ui.vertical_centered(|ui| {
                ui.set_width(inner_w);
                if tab_dx.abs() > 0.25_f32 {
                    ui.add_space(0.0);
                }
                match app.knowledge_tab {
                    KnowledgeTab::Home => {
                        show_home_panel(
                            ui,
                            app,
                            &mut jump_nb,
                            &mut create_note,
                            &mut create_daily,
                            &mut notion_zip_import,
                            &mut quick_capture_text,
                        );
                    }
                    KnowledgeTab::Blocks => {
                        let text_document = app.active_doc().is_some_and(|doc| {
                            doc.notebook.kind == crate::model::document::DocumentKind::TextDocument
                        });
                        if !app.open_docs.is_empty() {
                            let tab_idx = app.active_tab.min(app.open_docs.len() - 1);
                            let nb = &mut app.open_docs[tab_idx].notebook;
                            let cover_key = nb.page_cover.clone().unwrap_or_else(|| "accent".to_owned());
                            let cover_col = match cover_key.as_str() {
                                "slate" => token_color(obs.surface_elevated),
                                "deep" => kb_accent.gamma_multiply(0.28),
                                "warm" => status_warning().gamma_multiply(0.22),
                                "crimson" => ACCENT_DANGER.gamma_multiply(0.20),
                                "subtle" => token_color(obs.callout_bg),
                                _ => kb_accent.gamma_multiply(0.16),
                            };
                            let (cov_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 40.0), Sense::hover());
                            ui.painter().rect_filled(cov_r, egui::CornerRadius::same(8), cover_col);
                            let mut meta_dirty = false;
                            ui.horizontal_wrapped(|ui| {
                                let icon_glyph = nb.page_icon.as_deref().unwrap_or("◆");
                                ui.label(RichText::new(icon_glyph).size(22.0).color(kb_accent));
                                ui.label(RichText::new(&nb.title).size(24.0).strong().color(token_color(obs.text_primary)));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.menu_button("Cover ▾", |ui| {
                                        for (k, lbl) in [
                                            ("accent", "Accent Glow"),
                                            ("deep", "Deep Tint"),
                                            ("warm", "Amber Dusk"),
                                            ("crimson", "Ruby Rose"),
                                            ("slate", "Obsidian Slate"),
                                            ("subtle", "Minimal Paper"),
                                        ] {
                                            if ui.selectable_label(cover_key == k, lbl).clicked() {
                                                nb.page_cover = Some(k.to_owned());
                                                meta_dirty = true;
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                    ui.menu_button("Icon ▾", |ui| {
                                        for (sym, lbl) in [
                                            ("◆", "Diamond"),
                                            ("★", "Star"),
                                            ("✓", "Checklist"),
                                            ("⚡", "Idea"),
                                            ("◎", "Target"),
                                            ("✎", "Draft"),
                                            ("§", "Reference"),
                                        ] {
                                            if ui.button(format!("{sym}  {lbl}")).clicked() {
                                                nb.page_icon = Some(sym.to_owned());
                                                meta_dirty = true;
                                                ui.close_menu();
                                            }
                                        }
                                        if nb.page_icon.is_some() && ui.button("Clear icon").clicked() {
                                            nb.page_icon = None;
                                            meta_dirty = true;
                                            ui.close_menu();
                                        }
                                    });
                                });
                            });
                            let mut sub_buf = nb.page_subtitle.clone().unwrap_or_default();
                            if ui.add(
                                egui::TextEdit::singleline(&mut sub_buf)
                                    .hint_text("Add a page subtitle or summary…")
                                    .frame(false)
                                    .desired_width(inner_w),
                            ).changed() {
                                nb.page_subtitle = if sub_buf.trim().is_empty() { None } else { Some(sub_buf) };
                                meta_dirty = true;
                            }
                            let bl_cnt = active_node.map_or(0, |n| app.knowledge_index.backlinks(n).len());
                            let words = nb.flow_text.split_whitespace().count();
                            let read_mins = (words.max(1) + 199) / 200;
                            let fm_cnt = nb.frontmatter.len();
                            if meta_dirty {
                                nb.touch();
                                app.open_docs[tab_idx].dirty = true;
                            }
                            egui::Frame::new()
                                .fill(token_color(obs.callout_bg))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new(format!("Backlinks: {bl_cnt}")).size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                                        ui.separator();
                                        ui.label(RichText::new(format!("Words: {words} (~{read_mins}m read)")).size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                                        ui.separator();
                                        ui.label(RichText::new(format!("Properties: {fm_cnt}")).size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                                    });
                                });
                            ui.add_space(6.0);
                        }
                        if text_document {
                            segmented(ui, &mut reading, &[(false, "Edit"), (true, "Reading")]);
                            ui.data_mut(|data| data.insert_temp(reading_id, reading));
                            if reading {
                                let text = app.open_docs.get(app.active_tab).map_or("", |d| d.notebook.flow_text.as_str());
                                let (target, found) = egui::ScrollArea::vertical()
                                    .id_salt((reading_id, active_nb_id))
                                    .max_height((pane_h - 250.0).max(160.0))
                                    .show(ui, |ui| super::knowledge_reading::show(ui, text, anchor.as_deref())).inner;
                                if anchor.is_some() && !found {
                                    ui.weak("Heading not found.");
                                }
                                if let Some(target) = target {
                                    if target.starts_with("https://") || target.starts_with("http://") {
                                        let _ = super::cloud_page::safe_open_url(ui.ctx(), &target);
                                    } else {
                                        let (name, section) = target.split_once('#')
                                            .map_or((target.as_str(), None), |(name, heading)| (name, Some(heading)));
                                        let name = name.strip_suffix(".md").unwrap_or(name).replace("%20", " ");
                                        if name.is_empty() {
                                            if let Some(section) = section {
                                                ui.data_mut(|data| data.insert_temp(heading_id, section.replace("%20", " ")));
                                                ui.ctx().request_repaint();
                                            }
                                        } else {
                                            let mut matches = app.library.notebooks.iter().filter(|note| {
                                                !note.locked && !note.trashed && note.workspace == app.library.active_workspace
                                                    && note.title.eq_ignore_ascii_case(&name)
                                            });
                                            if let Some(note) = matches.next()
                                                && matches.next().is_none()
                                            {
                                                jump_nb = Some(note.id);
                                                if let Some(section) = section {
                                                    ui.data_mut(|data| data.insert_temp(heading_id, section.replace("%20", " ")));
                                                }
                                            } else {
                                                app.notify(format!("Could not resolve {name} in this vault."));
                                            }
                                        }
                                    }
                                }
                            } else {
                                super::text_editor::show_text_document_editor(ui, app, app.active_tab);
                                egui::CollapsingHeader::new("Structured blocks").show(ui, |ui| {
                                    super::blocks::show_embedded(ui, app);
                                });
                            }
                        } else if app.active_doc().is_some() {
                            super::blocks::show_embedded(ui, app);
                        } else {
                            ui.add_space(24.0);
                            ui.label(RichText::new("Select a note from the Vault or press + New Page to start.").size(13.0).color(token_color(obs.text_secondary)));
                        }
                    }
                    KnowledgeTab::Links => show_live_graph_panel(ui, app, false),
                    KnowledgeTab::Databases => super::database::show_embedded(ui, app),
                    KnowledgeTab::Objects => show_objects_panel(ui, app, &mut jump_nb),
                    KnowledgeTab::Tasks => super::knowledge_tasks::show_embedded(ui, app),
                    KnowledgeTab::Research => show_research_panel(ui, app),
                    KnowledgeTab::Universe => super::knowledge3::show_cortex_panel(ui, app, crate::engine::knowledge3::CortexViewMode::Universe),
                    KnowledgeTab::Brain => super::knowledge3::show_cortex_panel(ui, app, crate::engine::knowledge3::CortexViewMode::Brain),
                    KnowledgeTab::Journal => super::knowledge3::show_journal_panel(ui, app),
                    KnowledgeTab::Edgeless => super::knowledge3::show_edgeless_panel(ui, app),
                    KnowledgeTab::Tiles => super::knowledge3::show_tiles_panel(ui, app),
                }
            });
        });

    // 3. RIGHT PANE: Obsidian Backlinks, Outgoing Links, Outline & YAML Properties
    if show_inspector {
        let right_rect = egui::Rect::from_min_size(Pos2::new(cur_x, top_y), Vec2::new(right_w, pane_h));
        let mut right_ui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect).layout(egui::Layout::top_down(egui::Align::Min)));
        right_ui.set_clip_rect(right_rect);
        egui::Frame::new()
            .fill(token_color(obs.sidebar_bg))
            .corner_radius(egui::CornerRadius::ZERO)
            .inner_margin(egui::Margin::same(12))
            .show(&mut right_ui, |ui| {
                ui.set_min_height((pane_h - 24.0).max(200.0));
                super::widgets::all_caps_label(ui, "INSPECTOR", FONT_SUBTITLE, token_color(obs.text_muted));
                ui.add_space(6.0);
                let insp_tab_id = egui::Id::new("kb_inspector_smooth_tab");
                let mut insp_tab = ui.ctx().data(|d| d.get_temp::<usize>(insp_tab_id)).unwrap_or(1);
                super::nsm::tabs(
                    ui,
                    insp_tab_id,
                    &mut insp_tab,
                    &["Outline", "Backlinks", "Props", "Graph"],
                );
                ui.ctx().data_mut(|d| d.insert_temp(insp_tab_id, insp_tab));
                ui.add_space(6.0);

                egui::ScrollArea::vertical().id_salt("kb_inspector_scroll").max_height((pane_h - 96.0).max(140.0)).show(ui, |ui| {
                    if let Some(node) = active_node {
                        let backlinks: Vec<(String, Option<uuid::Uuid>)> = app
                            .knowledge_index
                            .backlinks(node)
                            .iter()
                            .filter_map(|&id| Some((app.knowledge_index.title(id)?.to_string(), app.knowledge_index.notebook_id(id))))
                            .collect();
                        let outgoing: Vec<(String, Option<uuid::Uuid>)> = app
                            .knowledge_index
                            .outgoing(node)
                            .iter()
                            .filter_map(|&id| Some((app.knowledge_index.title(id)?.to_string(), app.knowledge_index.notebook_id(id))))
                            .collect();

                        if insp_tab == 1 {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Linked Mentions").size(FONT_SECTION).strong());
                            status_pill(ui, &backlinks.len().to_string(), kb_accent);
                        });
                        if backlinks.is_empty() {
                            ui.label(RichText::new("Reference this note via [[Title]].").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                        } else {
                            for (t, nb) in &backlinks {
                                if ui.small_button(format!("← {t}")).clicked() && let Some(id) = nb {
                                    jump_nb = Some(*id);
                                }
                            }
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Outgoing Links").size(FONT_SECTION).strong());
                            status_pill(ui, &outgoing.len().to_string(), token_color(obs.text_secondary));
                        });
                        if outgoing.is_empty() {
                            ui.label(RichText::new("No outgoing [[wikilinks]].").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                        } else {
                            for (t, nb) in &outgoing {
                                if ui.small_button(format!("→ {t}")).clicked() {
                                    if let Some(id) = nb {
                                        jump_nb = Some(*id);
                                    } else {
                                        create_note = Some(t.clone());
                                    }
                                }
                            }
                        }

                        // Lydie Unlinked Mentions across open workspace docs
                        if active_title.chars().count() >= 2 && let Some(cur_id) = active_nb_id {
                            let unlinked: Vec<(uuid::Uuid, String)> = app
                                .open_docs
                                .iter()
                                .filter(|d| d.notebook.id != cur_id)
                                .filter(|d| crate::engine::lydie::find_unlinked_mention(&d.notebook.flow_text, &active_title).is_some())
                                .map(|d| (d.notebook.id, d.notebook.title.clone()))
                                .collect();
                            if !unlinked.is_empty() {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Unlinked Mentions").size(FONT_SECTION).strong());
                                    status_pill(ui, &unlinked.len().to_string(), kb_accent);
                                });
                                for (doc_id, doc_name) in unlinked {
                                    ui.horizontal(|ui| {
                                        if ui.small_button(&doc_name).clicked() {
                                            jump_nb = Some(doc_id);
                                        }
                                        if ui.small_button("Link").on_hover_text("Turn plain mention into [[wikilink]]").clicked() {
                                            unlinked_fix = Some((doc_id, active_title.clone()));
                                        }
                                    });
                                }
                            }
                        }
                        } else if insp_tab == 0 {
                        if let Some(doc) = app.active_doc() {
                            let outline = crate::engine::lydie::extract_outline(&doc.notebook, doc.active_page);
                            if outline.is_empty() {
                                ui.label(RichText::new("No headings in this note.").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                            } else {
                                ui.label(RichText::new("Outline").size(FONT_SECTION).strong());
                                for h in outline {
                                    ui.horizontal(|ui| {
                                        ui.add_space((h.level.saturating_sub(1) as f32) * 8.0);
                                        if ui.link(RichText::new(&h.text).size(FONT_ROW)).clicked() {
                                            if let Some(bid) = h.block_id {
                                                ui.data_mut(|data| data.insert_temp(egui::Id::new("block_outline_jump"), bid));
                                                app.knowledge_tab = KnowledgeTab::Blocks;
                                            } else {
                                                ui.data_mut(|data| data.insert_temp(heading_id, h.text.clone()));
                                                ui.data_mut(|data| data.insert_temp(reading_id, true));
                                            }
                                        }
                                    });
                                }
                            }
                        }
                        } else if insp_tab == 3 {
                            ui.label(RichText::new("Local Graph").size(FONT_SECTION).strong());
                            ui.label(RichText::new(format!("{} backlinks · {} outgoing", backlinks.len(), outgoing.len())).size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                            if ui.small_button("Open Global Graph").clicked() {
                                app.knowledge_tab = KnowledgeTab::Links;
                            }
                        } else {
                        ui.label(RichText::new("Properties").size(FONT_SECTION).strong());
                        ui.add_space(4.0);
                        for (k, v) in &active_fm {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(k).size(FONT_ROW).strong().color(token_color(obs.text_secondary)));
                                ui.label(RichText::new(v).size(FONT_ROW));
                                if ui.small_button("×").clicked() {
                                    fm_del = Some(k.clone());
                                }
                            });
                        }
                        let avail_p = ui.available_width().max(132.0);
                        let key_w = ((avail_p - 40.0) * 0.42).clamp(48.0, 112.0);
                        let val_w = ((avail_p - 40.0) * 0.58).clamp(56.0, 144.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            egui::Frame::new()
                                .fill(token_color(obs.surface_elevated))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .stroke(Stroke::new(1.0_f32, token_color(obs.border)))
                                .show(ui, |ui| {
                                    ui.add(egui::TextEdit::singleline(&mut app.links.new_fm_key).frame(false).hint_text("key").desired_width(key_w));
                                });
                            egui::Frame::new()
                                .fill(token_color(obs.surface_elevated))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .stroke(Stroke::new(1.0_f32, token_color(obs.border)))
                                .show(ui, |ui| {
                                    ui.add(egui::TextEdit::singleline(&mut app.links.new_fm_val).frame(false).hint_text("value").desired_width(val_w));
                                });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if tool_chip(ui, "+ Add", false).clicked() && !app.links.new_fm_key.trim().is_empty() {
                                fm_add = Some((app.links.new_fm_key.trim().to_string(), app.links.new_fm_val.trim().to_string()));
                                app.links.new_fm_key.clear();
                                app.links.new_fm_val.clear();
                            }
                            if tool_chip(ui, "Export .canvas", false).clicked() {
                                export_canvas = true;
                            }
                        });
                        }
                    } else {
                        ui.label(RichText::new("Select a note to inspect backlinks, outline headings, and properties.").size(FONT_SUBTITLE).color(token_color(obs.text_secondary)));
                    }
                });
            });
        ui.painter().line_segment(
            [Pos2::new(right_rect.left(), right_rect.top()), Pos2::new(right_rect.left(), right_rect.bottom())],
            Stroke::new(1.0_f32, token_color(obs.border)),
        );
    }

    ui.ctx().data_mut(|d| {
        d.insert_temp(id_rail, left_open);
        d.insert_temp(id_insp, right_open);
        d.insert_temp(id_full, full_width);
        d.insert_temp(id_vmode, vault_mode);
        d.insert_temp(id_cmd_open, cmd_open);
        d.insert_temp(id_cmd_q, cmd_query);
        d.insert_temp(id_ren_open, rename_open);
        d.insert_temp(id_ren_buf, rename_buf);
        d.insert_temp(id_qcap_open, qcap_open);
        d.insert_temp(id_qcap_buf, qcap_buf);
    });

    super::knowledge_canvas::show(ui, app, &mut canvas);
    super::knowledge_history::show_history(ui, app, &mut history);
    super::knowledge_history::show_composer(ui, app, &mut composer);
    ui.data_mut(|data| {
        data.insert_temp(canvas_id, canvas);
        data.insert_temp(history_id, history);
        data.insert_temp(composer_id, composer);
    });

    if import_vault {
        let id = egui::Id::new("knowledge_import_source");
        ui.data_mut(|data| data.insert_temp(id, true));
    }
    let import_id = egui::Id::new("knowledge_import_source");
    if ui.data(|data| data.get_temp::<bool>(import_id)).unwrap_or(false) {
        let mut close = false;
        let dialog = egui::Modal::new(import_id).show(ui.ctx(), |ui| {
            ui.strong("Import to Knowledge");
            if ui.button("Markdown vault folder…").clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                    app.start_migration(vec![folder]);
                    close = true;
                }
            }
            if ui.button("Markdown or CSV files / ZIP…").clicked() {
                if let Some(files) = rfd::FileDialog::new()
                    .add_filter("Markdown, CSV and ZIP", &["md", "markdown", "csv", "zip"]).pick_files()
                {
                    app.start_migration(files);
                    close = true;
                }
            }
            if ui.button("Notion Workspace Export (.zip)…").on_hover_text("Lydie Notion importer: converts <Title 32hex>.md wikilinks & _all.csv databases 1:1").clicked() {
                notion_zip_import = true;
                close = true;
            }
            close |= ui.button("Cancel").clicked();
        });
        if close || dialog.should_close() {
            ui.data_mut(|data| data.insert_temp(import_id, false));
        }
    }

    if open_workspace {
        app.screen = super::state::AppScreen::Workspace;
    }
    if export_markdown && let Some(doc) = app.active_doc() {
        if let Some(path) = rfd::FileDialog::new().add_filter("Markdown", &["md"])
            .set_file_name("Note.md").save_file()
        {
            let text = crate::engine::knowledge_files::markdown_export(&doc.notebook);
            match crate::model::archive::write_file_atomically(&path, text.as_bytes()) {
                Ok(()) => app.notify("Exported Markdown text and properties"),
                Err(error) => app.notify(format!("Markdown export failed: {error}")),
            }
        }
    }
    if use_template {
        app.flush_text_sessions();
        if let Some(note) = app.active_doc().map(|doc| &doc.notebook) {
            let mut copy = crate::model::document::Notebook::new_text_document(
                format!("New {}", note.title), app.current_folder_id,
            );
            copy.flow_text = note.flow_text.replace("{{date}}", &chrono::Local::now().format("%Y-%m-%d").to_string());
            if copy.flow_text == note.flow_text {
                copy.flow_attrs = note.flow_attrs.clone();
            }
            copy.flow_meta = note.flow_meta;
            copy.frontmatter = note.frontmatter.clone();
            copy.yaml_raw = note.yaml_raw.clone();
            app.create_and_open_notebook(copy, Default::default());
            app.screen = super::state::AppScreen::Library;
        }
    }

    // Apply deferred mutations
    if let Some((nb_id, old_title, new_title)) = rename_commit && old_title != new_title {
        app.rename_knowledge_note(nb_id, &old_title, &new_title);
    }

    if let Some((k, v)) = fm_add && let Some(doc) = app.active_doc_mut() {
        doc.notebook.frontmatter.insert(k, v);
        doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
        doc.dirty = true;
        doc.notebook.touch();
    }
    if let Some(k) = fm_del && let Some(doc) = app.active_doc_mut() {
        doc.notebook.frontmatter.remove(&k);
        doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
        doc.dirty = true;
        doc.notebook.touch();
    }
    if export_canvas && let Some(doc) = app.active_doc() {
        match export_json_canvas(&doc.notebook) {
            Ok(json) => {
                if let Some(dest) = rfd::FileDialog::new().set_file_name(format!("{}.canvas", doc.notebook.title)).save_file() {
                    match std::fs::write(&dest, json) {
                        Ok(()) => app.notify(format!("Exported Canvas: {}", dest.display())),
                        Err(e) => app.notify(format!("Export failed: {e}")),
                    }
                }
            }
            Err(e) => app.notify(e),
        }
    }

    if let Some(kind) = quick_block && let Some(doc) = app.active_doc_mut() {
        let idx = doc.active_page;
        if let Some(pg) = doc.notebook.pages.get_mut(idx) {
            pg.blocks.push(crate::model::document::PageBlock::new(kind));
            doc.notebook.touch();
            doc.dirty = true;
        }
    }

    if create_daily {
        let title = format!("Daily {}", chrono::Local::now().format("%Y-%m-%d"));
        let workspace = &app.library.active_workspace;
        let existing = app.library.notebooks.iter().find(|note| {
            !note.trashed && note.workspace == *workspace && note.title == title
        }).map(|note| note.id);
        if let Some(id) = existing {
            app.open_notebook_by_id(id, None);
        } else {
            let mut note = crate::model::document::Notebook::new_text_document(title, app.current_folder_id);
            note.workspace = workspace.clone();
            app.create_and_open_notebook(note, crate::model::archive::NotebookAssets::default());
        }
        app.screen = super::state::AppScreen::Library;
        app.knowledge_tab = KnowledgeTab::Blocks;
    } else if let Some(title) = create_note {
        let mut nb = crate::model::document::Notebook::new_text_document(title, app.current_folder_id);
        nb.workspace = app.library.active_workspace.clone();
        app.create_and_open_notebook(nb, crate::model::archive::NotebookAssets::default());
        app.screen = super::state::AppScreen::Library;
        app.knowledge_tab = KnowledgeTab::Blocks;
    } else if let Some(id) = jump_nb {
        app.open_notebook_by_id(id, None);
        app.screen = super::state::AppScreen::Library;
        app.knowledge_tab = KnowledgeTab::Blocks;
    }

    if let Some((doc_id, mention_title)) = unlinked_fix
        && let Some(doc) = app.open_docs.iter_mut().find(|d| d.notebook.id == doc_id)
        && let Some(updated) = crate::engine::lydie::link_first_mention(&doc.notebook.flow_text, &mention_title)
    {
        doc.notebook.flow_text = updated;
        doc.notebook.touch();
        doc.dirty = true;
        app.sync_knowledge_index();
        app.notify(format!("Linked mention of [[{mention_title}]]"));
    }

    if let Some(cap_text) = quick_capture_text {
        let hh_mm = chrono::Local::now().format("%H:%M").to_string();
        if let Some(doc) = app.open_docs.iter_mut().find(|d| {
            !d.notebook.trashed
                && d.notebook.workspace == app.library.active_workspace
                && d.notebook.title.eq_ignore_ascii_case("Inbox")
        }) {
            doc.notebook.flow_text = crate::engine::lydie::append_quick_capture(&doc.notebook.flow_text, &cap_text, &hh_mm);
            doc.notebook.touch();
            doc.dirty = true;
            app.sync_knowledge_index();
            app.notify("Captured to Inbox");
        } else if let Some(existing_id) = app.library.notebooks.iter().find(|n| {
            !n.trashed && n.workspace == app.library.active_workspace && n.title.eq_ignore_ascii_case("Inbox")
        }).map(|n| n.id) {
            app.notebook_opener.enqueue_inbox_capture(existing_id, cap_text, hh_mm);
            app.open_notebook_queued(existing_id, None, true);
            if !app.open_docs.iter().any(|d| d.notebook.id == existing_id) {
                app.notify("Opening Inbox to save capture…");
            }
        } else {
            let mut inbox = crate::model::document::Notebook::new_text_document("Inbox", app.current_folder_id);
            inbox.workspace = app.library.active_workspace.clone();
            inbox.flow_text = crate::engine::lydie::append_quick_capture("# Inbox", &cap_text, &hh_mm);
            app.create_and_open_notebook(inbox, Default::default());
            app.sync_knowledge_index();
            app.notify("Captured to Inbox");
        }
    }

    if notion_zip_import
        && let Some(path) = rfd::FileDialog::new().add_filter("Notion Export ZIP", &["zip"]).pick_file()
    {
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| crate::engine::lydie::import_notion_zip_bytes(&b)) {
            Ok((notes, dbs)) => {
                let n_cnt = notes.len();
                let d_cnt = dbs.len();
                let ws = app.library.active_workspace.clone();
                if notes.is_empty() && !dbs.is_empty() {
                    if let Some(doc) = app.active_doc_mut() {
                        doc.notebook.databases.extend(dbs);
                        doc.notebook.touch();
                        doc.dirty = true;
                    }
                } else {
                    for (idx, mut nb) in notes.into_iter().enumerate() {
                        nb.workspace = ws.clone();
                        if idx == 0 {
                            nb.databases.extend(dbs.clone());
                        }
                        app.create_and_open_notebook(nb, Default::default());
                    }
                }
                app.sync_knowledge_index();
                app.notify(format!("Imported {n_cnt} Notion pages & {d_cnt} databases"));
            }
            Err(e) => app.notify(format!("Notion import failed: {e}")),
        }
    }
}

/// Docked Workspace Right Drawer view: live Blocks, Backlinks/Graph, and Databases right beside the canvas.
pub fn show_drawer(ui: &mut Ui, app: &mut NoteSysApp) {
    sync_after_typing(ui.ctx(), app);
    let mut tab = app.knowledge_tab;
    ui.horizontal(|ui| {
        segmented(
            ui,
            &mut tab,
            &[
                (KnowledgeTab::Blocks, "Blocks"),
                (KnowledgeTab::Links, "Graph"),
                (KnowledgeTab::Databases, "Data"),
                (KnowledgeTab::Tasks, "Tasks"),
                (KnowledgeTab::Objects, "Objects"),
            ],
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Expand ⤢").on_hover_text("Open the Knowledge workspace").clicked() {
                app.right_drawer = RightDrawer::None;
                app.knowledge_open = true;
            }
        });
    });
    app.knowledge_tab = tab;
    ui.add_space(8.0);
    match tab {
        KnowledgeTab::Home => {
            let mut jump = None;
            let mut create = None;
            let mut daily = false;
            let mut zip_imp = false;
            let mut qcap = None;
            show_home_panel(ui, app, &mut jump, &mut create, &mut daily, &mut zip_imp, &mut qcap);
            if let Some(id) = jump { app.open_notebook_by_id(id, None); }
        }
        KnowledgeTab::Blocks => super::blocks::show_embedded(ui, app),
        KnowledgeTab::Links => show_live_graph_panel(ui, app, true),
        KnowledgeTab::Databases => super::database::show_embedded(ui, app),
        KnowledgeTab::Objects => {
            let mut jump = None;
            show_objects_panel(ui, app, &mut jump);
            if let Some(id) = jump { app.open_notebook_by_id(id, None); }
        }
        KnowledgeTab::Tasks => super::knowledge_tasks::show_embedded(ui, app),
        KnowledgeTab::Research => show_research_panel(ui, app),
        KnowledgeTab::Universe => super::knowledge3::show_cortex_panel(ui, app, crate::engine::knowledge3::CortexViewMode::Universe),
        KnowledgeTab::Brain => super::knowledge3::show_cortex_panel(ui, app, crate::engine::knowledge3::CortexViewMode::Brain),
        KnowledgeTab::Journal => super::knowledge3::show_journal_panel(ui, app),
        KnowledgeTab::Edgeless => super::knowledge3::show_edgeless_panel(ui, app),
        KnowledgeTab::Tiles => super::knowledge3::show_tiles_panel(ui, app),
    }
}

/// Apply a request to open the full Knowledge workspace.
pub fn show_sheet(_ctx: &egui::Context, app: &mut NoteSysApp) {
    if std::mem::take(&mut app.knowledge_open) {
        app.screen = super::state::AppScreen::Library;
        app.library_section = super::state::LibrarySection::Knowledge;
    }
}

#[derive(Clone, Debug)]
pub(crate) struct GraphSimState {
    pub node_ids: Vec<NodeId>,
    pub pos: Vec<Pos2>,
    pub vel: Vec<Vec2>,
    pub pan: Vec2,
    pub zoom: f32,
    pub alpha: f32,
    pub dragging_node: Option<usize>,
    pub settled: bool,
    pub repel: f32,
    pub link_distance: f32,
    node_size: f32,
    local_depth: u8,
    forces: Vec<Vec2>,
    tree: Vec<GraphCell>,
}

impl Default for GraphSimState {
    fn default() -> Self {
        Self {
            node_ids: Vec::new(),
            pos: Vec::new(),
            vel: Vec::new(),
            pan: Vec2::ZERO,
            zoom: 1.0,
            alpha: 1.0,
            dragging_node: None,
            settled: false,
            repel: 2_200.0,
            link_distance: 68.0,
            node_size: 1.0,
            local_depth: 1,
            forces: Vec::new(),
            tree: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct GraphCell {
    bounds: egui::Rect,
    sum: Vec2,
    count: u32,
    child: [Option<usize>; 4],
}

impl GraphCell {
    fn new(bounds: egui::Rect) -> Self {
        Self { bounds, sum: Vec2::ZERO, count: 0, child: [None; 4] }
    }
}

fn insert_graph_point(cells: &mut Vec<GraphCell>, index: usize, point: Pos2, depth: u8) {
    let was_single = cells[index].count == 1;
    let previous = cells[index].sum.to_pos2();
    cells[index].count += 1;
    cells[index].sum += point.to_vec2();
    if cells[index].count == 1 || depth >= 12 {
        return;
    }
    let bounds = cells[index].bounds;
    let center = bounds.center();
    for point in [was_single.then_some(previous), Some(point)].into_iter().flatten() {
        let right = point.x >= center.x;
        let bottom = point.y >= center.y;
        let quadrant = usize::from(right) + usize::from(bottom) * 2;
        let child = if let Some(child) = cells[index].child[quadrant] {
            child
        } else {
            let child = cells.len();
            let min = Pos2::new(if right { center.x } else { bounds.left() }, if bottom { center.y } else { bounds.top() });
            let max = Pos2::new(if right { bounds.right() } else { center.x }, if bottom { bounds.bottom() } else { center.y });
            cells.push(GraphCell::new(egui::Rect::from_min_max(min, max)));
            cells[index].child[quadrant] = Some(child);
            child
        };
        insert_graph_point(cells, child, point, depth + 1);
    }
}

fn graph_repulsion(delta: Vec2, strength: f32) -> Vec2 {
    let distance_sq = delta.length_sq();
    delta * (strength / ((distance_sq + 400.0) * distance_sq.max(16.0).sqrt()))
}

fn accumulate_graph_force(cells: &[GraphCell], cell: &GraphCell, point: Pos2, strength: f32) -> Vec2 {
    if cell.bounds.distance_sq_to_pos(point) > 64_000.0 {
        return Vec2::ZERO;
    }
    let includes_point = cell.bounds.contains(point);
    let center_of_mass = (cell.sum / cell.count as f32).to_pos2();
    let delta = point - center_of_mass;
    let leaf = cell.child.iter().all(Option::is_none);
    if leaf {
        let count = cell.count.saturating_sub(u32::from(includes_point));
        if count == 0 || delta.length_sq() > 64_000.0 {
            return Vec2::ZERO;
        }
        let sum = cell.sum - if includes_point { point.to_vec2() } else { Vec2::ZERO };
        return graph_repulsion(point - (sum / count as f32).to_pos2(), strength * count as f32);
    }
    if !includes_point && cell.bounds.width().powi(2) < 0.25 * delta.length_sq() && delta.length_sq() < 64_000.0 {
        return graph_repulsion(delta, strength * cell.count as f32);
    }
    cell.child.iter().flatten().fold(Vec2::ZERO, |force, &index| force + accumulate_graph_force(cells, &cells[index], point, strength))
}

pub(crate) fn step_graph_physics(sim: &mut GraphSimState, edges: &[(usize, usize)], dt: f32) -> f32 {
    let n = sim.pos.len();
    if n == 0 {
        sim.settled = true;
        return 0.0;
    }
    let alpha = sim.alpha.clamp(0.01_f32, 1.0_f32);
    let step = (dt * 60.0_f32).clamp(0.4_f32, 1.5_f32);
    sim.forces.resize(n, Vec2::ZERO);
    sim.forces.fill(Vec2::ZERO);
    let forces = &mut sim.forces;
    if n > 300 {
        let mut bounds = egui::Rect::NOTHING;
        for &pos in &sim.pos {
            bounds.extend_with(pos);
        }
        let bounds = egui::Rect::from_center_size(bounds.center(), Vec2::splat(bounds.width().max(bounds.height()) + 2.0));
        sim.tree.clear();
        sim.tree.push(GraphCell::new(bounds));
        for &pos in &sim.pos {
            insert_graph_point(&mut sim.tree, 0, pos, 0);
        }
        for (force, &pos) in forces.iter_mut().zip(&sim.pos) {
            *force = accumulate_graph_force(&sim.tree, &sim.tree[0], pos, sim.repel);
        }
    } else {
        for i in 0..n {
            for j in (i + 1)..n {
                let delta = sim.pos[i] - sim.pos[j];
                if delta.length_sq() <= 64_000.0 {
                    let force = graph_repulsion(delta, sim.repel);
                    forces[i] += force;
                    forces[j] -= force;
                }
            }
        }
    }

    // Hooke spring attraction along [[wikilink]] edges
    for &(u, v) in edges {
        if u >= n || v >= n || u == v {
            continue;
        }
        let d = sim.pos[v] - sim.pos[u];
        let dist = d.length().max(1.0_f32);
        let fv = (d / dist) * ((dist - sim.link_distance) * 0.045_f32);
        forces[u] += fv;
        forces[v] -= fv;
    }

    // Center gravity + Obsidian/d3-force annealing cool-down (sleeps cleanly once settled)
    let mut max_speed = 0.0_f32;
    let mut energy = 0.0;
    for (i, force) in forces.iter().copied().enumerate() {
        if sim.dragging_node == Some(i) {
            sim.vel[i] = Vec2::ZERO;
            continue;
        }
        let g = -sim.pos[i].to_vec2() * 0.018_f32;
        let mut v = (sim.vel[i] + (force + g) * (alpha * step)) * 0.68_f32;
        let spd = v.length();
        if spd > 28.0_f32 {
            v *= 28.0_f32 / spd;
        }
        sim.vel[i] = v;
        sim.pos[i] += v * step;
        max_speed = max_speed.max(v.length());
        energy += v.length_sq() * 0.5;
    }
    sim.alpha = if sim.dragging_node.is_some() {
        sim.alpha.max(0.45_f32)
    } else {
        sim.alpha * 0.976_f32
    };
    sim.settled = sim.dragging_node.is_none() && (energy < 0.01 || sim.alpha < 0.015);
    if sim.settled {
        sim.vel.fill(Vec2::ZERO);
    }
    max_speed
}

/// Live Links, Backlinks, Tags, Interactive Graph, and Document Properties powered directly by `app.knowledge_index`.
pub(crate) fn show_live_graph_panel(ui: &mut Ui, app: &mut NoteSysApp, compact: bool) {
    let mut jump_nb: Option<uuid::Uuid> = None;
    let mut export_canvas = false;
    let mut fm_add: Option<(String, String)> = None;
    let mut fm_del: Option<String> = None;

    let active_nb_id = app.active_doc().map(|d| d.notebook.id);
    let active_node = active_nb_id.and_then(|id| app.knowledge_index.node_for_notebook(id));
    let active_fm = app.active_doc().map(|d| d.notebook.frontmatter.clone()).unwrap_or_default();

    // Controls
    ui.horizontal_wrapped(|ui| {
        let mut scope_idx = usize::from(app.links.local);
        if super::motion_components::tab_pill_compact(ui, ("kb_graph_scope", compact), &["Workspace", "Local"], &mut scope_idx) {
            app.links.local = scope_idx == 1;
        }
        if !compact && ui.button("Export Canvas (.canvas)").clicked() {
            export_canvas = true;
        }
    });
    ui.add_space(4.0);
    ui.add(
        egui::TextEdit::singleline(&mut app.links.filter)
            .hint_text("Filter notes or #tags…")
            .desired_width(ui.available_width()),
    );

    // Live #tag filter bar
    let tags: Vec<String> = app.knowledge_index.all_tags().to_vec();
    if !tags.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for t in tags.iter().take(if compact { 8 } else { 18 }) {
                let chip_txt = format!("#{t}");
                let selected = app.links.filter.eq_ignore_ascii_case(&chip_txt);
                if tool_chip(ui, &chip_txt, selected).clicked() {
                    if selected {
                        app.links.filter.clear();
                    } else {
                        app.links.filter = chip_txt;
                    }
                }
            }
        });
    }

    // Active notebook backlinks & outgoing links
    if let Some(node) = active_node {
        let backlinks: Vec<(NodeId, String, Option<uuid::Uuid>)> = app
            .knowledge_index
            .backlinks(node)
            .iter()
            .filter_map(|&id| Some((id, app.knowledge_index.title(id)?.to_string(), app.knowledge_index.notebook_id(id))))
            .collect();
        let outgoing: Vec<(NodeId, String, Option<uuid::Uuid>)> = app
            .knowledge_index
            .outgoing(node)
            .iter()
            .filter_map(|&id| Some((id, app.knowledge_index.title(id)?.to_string(), app.knowledge_index.notebook_id(id))))
            .collect();

        ui.add_space(6.0);
        context_card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.strong("Backlinks");
                status_pill(ui, &backlinks.len().to_string(), accent_color());
                ui.add_space(8.0);
                ui.strong("Outgoing");
                status_pill(ui, &outgoing.len().to_string(), text_secondary());
            });
            if backlinks.is_empty() && outgoing.is_empty() {
                ui.label(RichText::new("Add [[Notebook Title]] in any block, text box, or Focus Writer to link notes live.").size(12.0).color(text_secondary()));
            } else {
                if !backlinks.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Linked from:");
                        for (_, title, nb) in &backlinks {
                            if ui.small_button(format!("← {title}")).clicked()
                                && let Some(id) = nb
                            {
                                jump_nb = Some(*id);
                            }
                        }
                    });
                }
                if !outgoing.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.weak("Links to:");
                        for (_, title, nb) in &outgoing {
                            if ui.small_button(format!("→ {title}")).clicked()
                                && let Some(id) = nb
                            {
                                jump_nb = Some(*id);
                            }
                        }
                    });
                }
            }
        });
    }

    // Interactive Obsidian force-directed graph from KnowledgeIndex
    ui.add_space(6.0);
    let needle = app.links.filter.trim().to_ascii_lowercase();
    let tag_filter = needle.strip_prefix('#');
    let sim_id = egui::Id::new(("kb_graph_sim", compact));
    let mut sim = ui.data_mut(|d| d.remove_temp::<GraphSimState>(sim_id).unwrap_or_default());
    let local = if let Some(active) = active_node.filter(|_| app.links.local) {
        let mut seen = rustc_hash::FxHashSet::default();
        let mut queue = vec![active];
        seen.insert(active);
        let mut head = 0;
        for _ in 0..sim.local_depth {
            let end = queue.len();
            while head < end {
                let node = queue[head];
                head += 1;
                for &adjacent in app.knowledge_index.outgoing(node).iter().chain(app.knowledge_index.backlinks(node)) {
                    if seen.insert(adjacent) {
                        queue.push(adjacent);
                    }
                }
            }
        }
        Some(seen)
    } else { None };
    let mut visible: Vec<(NodeId, &str, Option<uuid::Uuid>)> = Vec::new();
    for (nid, title, nb_id) in app.knowledge_index.all_nodes() {
        let scope_ok = local.as_ref().is_none_or(|nodes| nodes.contains(&nid));
        if !scope_ok {
            continue;
        }
        let match_ok = if let Some(tf) = tag_filter {
            app.knowledge_index
                .tags_for_node(nid)
                .iter()
                .any(|&tid: &TagId| app.knowledge_index.tag_name(tid).is_some_and(|n| n.contains(tf)))
        } else {
            needle.is_empty() || title.to_ascii_lowercase().contains(&needle)
        };
        if match_ok {
            visible.push((nid, title, nb_id));
        }
    }

    let graph_h = if compact { 210.0 } else { 320.0 };
    let new_ids: Vec<NodeId> = visible.iter().map(|(id, _, _)| *id).collect();
    if sim.node_ids != new_ids {
        let mut old_pos = rustc_hash::FxHashMap::default();
        for (&id, &p) in sim.node_ids.iter().zip(sim.pos.iter()) {
            old_pos.insert(id, p);
        }
        let mut pos = Vec::with_capacity(new_ids.len());
        let golden = 2.3999632_f32;
        for (idx, &nid) in new_ids.iter().enumerate() {
            if let Some(&p) = old_pos.get(&nid) {
                pos.push(p);
            } else {
                let r = 18.0_f32 * ((idx + 1) as f32).sqrt();
                let a = idx as f32 * golden;
                pos.push(Pos2::new(r * a.cos(), r * a.sin()));
            }
        }
        sim.vel = vec![Vec2::ZERO; new_ids.len()];
        sim.pos = pos;
        sim.node_ids = new_ids;
        sim.dragging_node = None;
        sim.alpha = 1.0;
        sim.settled = false;
    }

    let mut idx_map = rustc_hash::FxHashMap::default();
    for (i, (nid, _, _)) in visible.iter().enumerate() {
        idx_map.insert(*nid, i);
    }
    let mut edges: Vec<(usize, usize)> = Vec::new();
    let mut degrees: Vec<usize> = vec![0; visible.len()];
    for (u, (nid, _, _)) in visible.iter().enumerate() {
        for dst in app.knowledge_index.outgoing(*nid) {
            if let Some(&v) = idx_map.get(&dst) && u != v {
                edges.push((u, v));
                degrees[u] += 1;
                degrees[v] += 1;
            }
        }
    }

    // Obsidian-style Graph Controls bar with Zoom Slider & Live Metrics
    if !compact {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(RichText::new("Zoom").size(FONT_SUBTITLE).color(text_secondary()));
            ui.spacing_mut().slider_width = 96.0;
            ui.add(super::widgets::LiquidSlider::new(&mut sim.zoom, 0.35..=2.8).show_value(false).width(96.0));
            ui.label(RichText::new(format!("{}%", (sim.zoom * 100.0).round() as u32)).size(FONT_SUBTITLE).monospace().color(text_muted()));
            if ui.small_button("Re-layout").clicked() {
                sim.alpha = 1.0;
                sim.settled = false;
            }
            ui.label(RichText::new(format!("{} nodes · {} links", visible.len(), edges.len())).size(FONT_SUBTITLE).color(text_muted()));
        });
        ui.add_space(4.0);
    }

    if !compact {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = 75.0;
            let repel = ui.add(super::widgets::LiquidSlider::new(&mut sim.repel, 300.0..=6000.0).fixed_decimals(0).text("Repel").width(84.0)).changed();
            let distance = ui.add(super::widgets::LiquidSlider::new(&mut sim.link_distance, 20.0..=160.0).fixed_decimals(0).text("Link distance").width(84.0)).changed();
            ui.add(super::widgets::LiquidSlider::new(&mut sim.node_size, 0.5..=1.6).fixed_decimals(1).text("Node size").width(84.0));
            if app.links.local {
                ui.add(super::widgets::LiquidSlider::new(&mut sim.local_depth, 1..=4).step_by(1.0).text("Depth").width(76.0));
            }
            if repel || distance {
                sim.alpha = 1.0;
                sim.settled = false;
            }
        });
    }

    if !sim.settled {
        let dt = ui.input(|i| i.stable_dt).clamp(0.008_f32, 0.033_f32);
        step_graph_physics(&mut sim, &edges, dt);
        if !sim.settled {
            ui.ctx().request_repaint();
        }
    }

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), graph_h), Sense::click_and_drag());
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.1_f32 {
            sim.zoom = (sim.zoom * (1.0_f32 + scroll * 0.002_f32)).clamp(0.35_f32, 2.8_f32);
        }
    }

    let world_to_screen = |sim_state: &GraphSimState, p: Pos2| -> Pos2 {
        rect.center() + (p.to_vec2() + sim_state.pan) * sim_state.zoom
    };
    let hover_pos = resp.hover_pos().or_else(|| ui.input(|i| i.pointer.interact_pos())).filter(|p| rect.contains(*p));
    let mut hovered_idx = hover_pos.and_then(|hp| {
        sim.pos.iter().enumerate().filter_map(|(i, p)| {
            let sp = world_to_screen(&sim, *p);
            let d = sp.distance(hp);
            (d <= 16.0_f32).then_some((i, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
    });

    if resp.drag_started() {
        sim.dragging_node = hovered_idx;
    }
    if resp.dragged() {
        if let Some(drag_i) = sim.dragging_node && drag_i < sim.pos.len() {
            let wp = if let Some(hp) = hover_pos {
                ((hp - rect.center()) / sim.zoom - sim.pan).to_pos2()
            } else {
                sim.pos[drag_i] + resp.drag_delta() / sim.zoom
            };
            sim.pos[drag_i] = wp;
            sim.vel[drag_i] = Vec2::ZERO;
            sim.alpha = sim.alpha.max(0.45_f32);
            sim.settled = false;
            hovered_idx = Some(drag_i);
            ui.ctx().request_repaint();
        } else {
            sim.pan += resp.drag_delta() / sim.zoom;
        }
    }
    if resp.drag_stopped() {
        sim.dragging_node = None;
    }
    if resp.clicked() && let Some(hit) = hovered_idx && let Some(id) = visible.get(hit).and_then(|n| n.2) {
        jump_nb = Some(id);
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0_f32, fill_soft());
    painter.rect_stroke(rect, 8.0_f32, Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);

    let focus_idx = hovered_idx.or_else(|| active_node.and_then(|an| idx_map.get(&an).copied()));
    let mut neighbor_mask = vec![false; visible.len()];
    if let Some(fi) = focus_idx {
        neighbor_mask[fi] = true;
        for &(u, v) in &edges {
            if u == fi { neighbor_mask[v] = true; }
            if v == fi { neighbor_mask[u] = true; }
        }
    }

    for &(u, v) in &edges {
        let pa = world_to_screen(&sim, sim.pos[u]);
        let pb = world_to_screen(&sim, sim.pos[v]);
        if !egui::Rect::from_two_pos(pa, pb).intersects(rect) { continue; }
        let is_lit = focus_idx.is_some_and(|fi| u == fi || v == fi);
        let col = if focus_idx.is_none() {
            accent_color().gamma_multiply(0.38_f32)
        } else if is_lit {
            accent_color().gamma_multiply(0.88_f32)
        } else {
            text_secondary().gamma_multiply(0.16_f32)
        };
        painter.line_segment([pa, pb], Stroke::new(if is_lit { 1.6_f32 } else { 1.0_f32 }, col));
    }

    for (i, (nid, title, _)) in visible.iter().enumerate() {
        let sp = world_to_screen(&sim, sim.pos[i]);
        if !rect.expand(18.0).contains(sp) { continue; }
        let is_act = active_node == Some(*nid);
        let is_hov = hovered_idx == Some(i);
        let is_nbr = focus_idx.is_none_or(|_| neighbor_mask[i]);
        let rad = (4.5_f32 + (degrees[i] as f32).sqrt() * 1.6_f32) * sim.zoom.clamp(0.75_f32, 1.35_f32) * sim.node_size;
        let fill = if is_act || is_hov {
            accent_color()
        } else if is_nbr {
            text_secondary()
        } else {
            text_secondary().gamma_multiply(0.24_f32)
        };
        if is_hov || is_act {
            painter.circle_stroke(sp, rad + 3.0_f32, Stroke::new(1.5_f32, accent_color().gamma_multiply(0.55_f32)));
        }
        painter.circle_filled(sp, rad, fill);
        if is_hov || is_act || (visible.len() <= 150 && (is_nbr || sim.zoom >= 0.9_f32)) {
            let txt_col = if is_nbr { text_primary() } else { text_secondary().gamma_multiply(0.30_f32) };
            painter.text(sp + Vec2::new(0.0, rad + 6.0_f32), egui::Align2::CENTER_TOP, title, egui::FontId::proportional(FONT_SUBTITLE), txt_col);
        }
    }
    painter.text(
        rect.right_bottom() - Vec2::splat(8.0_f32),
        egui::Align2::RIGHT_BOTTOM,
        format!("{} nodes · {:.0}%", visible.len(), sim.zoom * 100.0_f32),
        egui::FontId::proportional(FONT_SUBTITLE),
        text_secondary(),
    );
    ui.ctx().data_mut(|d| d.insert_temp(sim_id, sim));

    let mut unresolved = None;
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for (_, title, nb_id) in visible.iter().take(24) {
            if ui.small_button(*title).clicked() {
                if let Some(id) = nb_id {
                    jump_nb = Some(*id);
                } else {
                    unresolved = Some(format!("Unresolved note [[{title}]] — create a notebook with this title to link it."));
                }
            }
        }
    });

    if let Some(message) = unresolved { app.notify(message); }

    // Document properties (frontmatter)
    ui.add_space(6.0);
    egui::CollapsingHeader::new("Document Properties").id_salt(("kb_fm", compact)).show(ui, |ui| {
        for (k, v) in &active_fm {
            ui.horizontal(|ui| {
                ui.label(RichText::new(k).size(FONT_ROW).strong());
                ui.label(RichText::new(v).size(FONT_ROW));
                if ui.small_button("×").clicked() {
                    fm_del = Some(k.clone());
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            egui::Frame::new()
                .fill(fill_soft())
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut app.links.new_fm_key).frame(false).hint_text("key").desired_width(84.0));
                });
            egui::Frame::new()
                .fill(fill_soft())
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(8, 4))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ui.add(egui::TextEdit::singleline(&mut app.links.new_fm_val).frame(false).hint_text("value / tags").desired_width(124.0));
                });
            if tool_chip(ui, "Set", false).clicked() && !app.links.new_fm_key.trim().is_empty() {
                fm_add = Some((app.links.new_fm_key.trim().to_string(), app.links.new_fm_val.trim().to_string()));
                app.links.new_fm_key.clear();
                app.links.new_fm_val.clear();
            }
        });
    });

    if let Some((k, v)) = fm_add && let Some(doc) = app.active_doc_mut() {
        doc.notebook.frontmatter.insert(k, v);
        doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
        doc.dirty = true;
        doc.notebook.touch();
    }
    if let Some(k) = fm_del && let Some(doc) = app.active_doc_mut() {
        doc.notebook.frontmatter.remove(&k);
        doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
        doc.dirty = true;
        doc.notebook.touch();
    }
    if export_canvas && let Some(doc) = app.active_doc() {
        match export_json_canvas(&doc.notebook) {
            Ok(json) => {
                if let Some(dest) = rfd::FileDialog::new().set_file_name(format!("{}.canvas", doc.notebook.title)).save_file() {
                    match std::fs::write(&dest, json) {
                        Ok(()) => app.notify(format!("Exported Canvas: {}", dest.display())),
                        Err(e) => app.notify(format!("Export failed: {e}")),
                    }
                }
            }
            Err(e) => app.notify(e),
        }
    }
    if let Some(id) = jump_nb {
        app.open_notebook_by_id(id, None);
        if !compact {
            app.screen = super::state::AppScreen::Library;
            app.knowledge_tab = KnowledgeTab::Blocks;
        }
        app.knowledge_open = false;
    }
}


#[derive(Clone, Default)]
struct ResearchWorkspaceState {
    cards: Vec<crate::engine::provenance::KnowledgeCard>,
    placements: Vec<crate::engine::provenance::BoardCardPlacement>,
    draft_title: String,
    draft_section: String,
    draft_excerpt: String,
    draft_notes: String,
    synthesized_md: String,
}

fn show_research_panel(ui: &mut Ui, app: &mut NoteSysApp) {
    use crate::engine::provenance::{
        BoardCardPlacement, KnowledgeCard, ReanchorOutcome, ResearchBoardStore, SourceAnchor,
        default_research_store_path, load_research_store, reanchor_across_pages, save_research_store,
        synthesize_to_markdown,
    };
    use crate::model::document::{BlockKind, PageBlock};

    let state_id = egui::Id::new("notesys_research_cards_state");
    let mut rs = ui
        .data(|d| d.get_temp::<ResearchWorkspaceState>(state_id))
        .unwrap_or_else(|| {
            let persisted = load_research_store(&default_research_store_path());
            ResearchWorkspaceState {
                cards: persisted.cards,
                placements: persisted.placements,
                synthesized_md: persisted.synthesized_md,
                draft_section: "Key Findings".into(),
                ..Default::default()
            }
        });
    let mut mutated = false;

    let active_source = app.active_doc().map(|d| (d.notebook.id, d.notebook.title.clone(), d.active_page));

    ui.heading("Research Cards & Synthesis");
    ui.weak("Capture source-anchored excerpts, organize cards into sections, and synthesize cited Markdown.");
    ui.add_space(6.0);

    context_card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Title");
            ui.add(egui::TextEdit::singleline(&mut rs.draft_title).hint_text("Concept or claim…").desired_width(180.0));
            ui.label("Section");
            ui.add(egui::TextEdit::singleline(&mut rs.draft_section).hint_text("Section name").desired_width(140.0));
        });
        ui.label("Source excerpt");
        ui.add(egui::TextEdit::multiline(&mut rs.draft_excerpt).desired_rows(2).desired_width(ui.available_width()).hint_text("Quoted passage from active PDF or note…"));
        ui.label("Synthesis notes");
        ui.add(egui::TextEdit::multiline(&mut rs.draft_notes).desired_rows(2).desired_width(ui.available_width()).hint_text("Your explanation in your own words…"));
        ui.horizontal_wrapped(|ui| {
            let can_add = !rs.draft_title.trim().is_empty() && (!rs.draft_notes.trim().is_empty() || !rs.draft_excerpt.trim().is_empty());
            if ui.add_enabled(can_add, egui::Button::new("Add anchored card")).clicked() {
                let mut sources = Vec::new();
                if let Some((doc_id, ref doc_title, page_idx)) = active_source
                    && !rs.draft_excerpt.trim().is_empty()
                {
                    sources.push(SourceAnchor::new(doc_id, doc_title.clone(), page_idx, rs.draft_excerpt.trim()));
                }
                let card_id = uuid::Uuid::new_v4();
                let body = if rs.draft_notes.trim().is_empty() {
                    rs.draft_excerpt.trim().to_owned()
                } else {
                    rs.draft_notes.trim().to_owned()
                };
                rs.cards.push(KnowledgeCard {
                    id: card_id,
                    title: rs.draft_title.trim().to_owned(),
                    body,
                    tags: Vec::new(),
                    sources,
                    related_cards: Vec::new(),
                });
                rs.placements.push(BoardCardPlacement {
                    card_id,
                    x: 0.0,
                    y: (rs.placements.len() as f32) * 120.0,
                    section: rs.draft_section.trim().to_owned(),
                });
                rs.draft_title.clear();
                rs.draft_excerpt.clear();
                rs.draft_notes.clear();
                mutated = true;
            }
            if let Some((_, ref title, page_idx)) = active_source {
                ui.weak(format!("Anchor: {} · p. {}", title, page_idx + 1));
            }
        });
    });

    ui.add_space(6.0);
    let mut jump_to: Option<(uuid::Uuid, usize)> = None;
    let mut remove_idx: Option<usize> = None;

    egui::ScrollArea::vertical().id_salt("research_cards_list").max_height(240.0).show(ui, |ui| {
        if rs.cards.is_empty() {
            ui.weak("No research cards yet.");
        }
        for (idx, card) in rs.cards.iter().enumerate() {
            let section = rs.placements.iter().find(|p| p.card_id == card.id).map_or("", |p| p.section.as_str());
            context_card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&card.title);
                    if !section.is_empty() {
                        status_pill(ui, section, accent_color());
                    }
                    if ui.small_button("Remove").clicked() {
                        remove_idx = Some(idx);
                    }
                });
                ui.label(&card.body);
                for anchor in &card.sources {
                    if ui.link(format!("Source: {} (p. {})", anchor.document_title, anchor.page_index + 1)).clicked() {
                        jump_to = Some((anchor.document_id, anchor.page_index));
                    }
                }
            });
            ui.add_space(4.0);
        }
    });

    if let Some(i) = remove_idx {
        let id = rs.cards.remove(i).id;
        rs.placements.retain(|p| p.card_id != id);
        mutated = true;
    }

    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if ui.add_enabled(!rs.cards.is_empty(), egui::Button::new("Synthesize Markdown")).clicked() {
            let doc_title = active_source
                .as_ref()
                .map_or("Research Synthesis", |(_, t, _)| t.as_str());
            rs.synthesized_md = synthesize_to_markdown(doc_title, &rs.cards, &rs.placements);
            mutated = true;
        }
        if !rs.cards.is_empty()
            && app.active_doc().is_some()
            && ui
                .button("Repair Anchors on Active Doc")
                .on_hover_text("Re-anchor excerpts whose PDF or note pages moved")
                .clicked()
            && let Some(doc) = app.active_doc()
        {
            let page_texts: Vec<(usize, String)> = doc
                .notebook
                .pages
                .iter()
                .enumerate()
                .map(|(i, pg)| (i, pg.searchable_text()))
                .collect();
            let refs: Vec<(usize, &str)> = page_texts.iter().map(|(i, s)| (*i, s.as_str())).collect();
            let (mut exact_n, mut ambig_n, mut unres_n) = (0usize, 0usize, 0usize);
            for card in &mut rs.cards {
                for anchor in &mut card.sources {
                    if anchor.document_id != doc.notebook.id {
                        continue;
                    }
                    match reanchor_across_pages(anchor, &refs) {
                        ReanchorOutcome::Exact { page_index, .. } => {
                            if anchor.page_index != page_index {
                                anchor.page_index = page_index;
                                exact_n += 1;
                                mutated = true;
                            }
                        }
                        ReanchorOutcome::Ambiguous(_) => ambig_n += 1,
                        ReanchorOutcome::Unresolved => unres_n += 1,
                    }
                }
            }
            app.notify(format!(
                "Anchor repair: {exact_n} reconnected · {ambig_n} ambiguous (manual review) · {unres_n} unresolved"
            ));
        }
        if !rs.synthesized_md.is_empty() && ui.button("Copy Markdown").clicked() {
            ui.ctx().copy_text(rs.synthesized_md.clone());
            app.notify("Synthesized Markdown copied");
        }
        if !rs.synthesized_md.is_empty()
            && ui.button("Insert into Page Blocks").clicked()
            && let Some(doc) = app.active_doc_mut()
        {
            if let Some(p) = (!doc.notebook.pages.is_empty()).then(|| doc.active_page.min(doc.notebook.pages.len() - 1)) {
                doc.push_undo_snapshot(p);
                let mut blk = PageBlock::new(BlockKind::Paragraph);
                blk.text = rs.synthesized_md.clone();
                doc.notebook.pages[p].blocks.push(blk);
            }
            doc.dirty = true;
            doc.notebook.touch();
            app.notify("Inserted synthesized draft into page blocks");
        }
    });

    if !rs.synthesized_md.is_empty() {
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("research_synth_md").max_height(180.0).show(ui, |ui| {
            let mut ro = rs.synthesized_md.as_str();
            ui.add_sized([ui.available_width(), 160.0], egui::TextEdit::multiline(&mut ro).code_editor());
        });
    }

    if mutated {
        let store = ResearchBoardStore {
            cards: rs.cards.clone(),
            placements: rs.placements.clone(),
            synthesized_md: rs.synthesized_md.clone(),
        };
        if let Err(err) = save_research_store(&default_research_store_path(), &store) {
            app.notify(format!("Could not save Research cards: {err}"));
        }
    }
    ui.data_mut(|d| d.insert_temp(state_id, rs));

    if let Some((nb_id, page_idx)) = jump_to {
        app.open_notebook_by_id(nb_id, Some(page_idx));
    }
}

fn show_home_panel(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    jump_nb: &mut Option<uuid::Uuid>,
    create_note: &mut Option<String>,
    create_daily: &mut bool,
    notion_zip_import: &mut bool,
    quick_capture_text: &mut Option<String>,
) {
    let draft_id = ui.id().with("kb_home_qcap_draft");
    let mut draft = ui.data(|d| d.get_temp::<String>(draft_id)).unwrap_or_default();

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Knowledge 2.0 Home").size(22.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if super::kokonut_suite::command_button(ui, "Search", "Ctrl+K").clicked() {
                super::command_palette::toggle(ui.ctx());
            }
        });
    });
    ui.weak("Unified workspace: Notion blocks & databases, Obsidian vault & graph, Anytype objects, Lydie inbox capture, OpenTodo tasks.");
    ui.add_space(8.0);

    // Kokonut UI Bento Dashboard strip: KPIs + 7x12 Activity Terrain + Local Vault Uptime
    let note_cnt = app.knowledge_index.all_nodes().count();
    let link_cnt: usize = app.knowledge_index.all_nodes().map(|(id, _, _)| app.knowledge_index.outgoing(id).len()).sum();
    let open_tasks = app.task_store.items.iter().filter(|t| !t.completed).count();
    let done_tasks = app.task_store.items.iter().filter(|t| t.completed).count();
    let terrain = notesys_design_system::kokonut_extra::ActivityTerrainData::from_counts(
        note_cnt,
        link_cnt,
        done_tasks,
        app.study.flight.total_minutes as usize,
    );
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        super::kokonut_suite::metric_card(ui, "Indexed Notes", &note_cnt.to_string(), "+Local");
        super::kokonut_suite::metric_card(ui, "Wikilinks", &link_cnt.to_string(), "");
        super::kokonut_suite::metric_card(ui, "Open Tasks", &open_tasks.to_string(), "");
        super::kokonut_suite::activity_terrain(ui, &terrain);
        super::kokonut_suite::uptime_card(ui, "Vault & OCR", "100% Local", &[1.0, 0.96, 1.0, 1.0, 0.94, 1.0, 1.0, 1.0]);
    });
    ui.add_space(8.0);

    egui::Frame::new()
        .fill(fill_soft())
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(8))
        .stroke(Stroke::new(1.0_f32, accent_color().gamma_multiply(0.5)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let te = ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .hint_text("Quick Capture to Inbox (- HH:MM …)")
                        .frame(false)
                        .desired_width((ui.available_width() - 96.0).max(140.0)),
                );
                if ((te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                    || tool_chip(ui, "Capture", !draft.trim().is_empty()).clicked())
                    && !draft.trim().is_empty()
                {
                    *quick_capture_text = Some(draft.trim().to_owned());
                    draft.clear();
                }
            });
        });
    ui.data_mut(|d| d.insert_temp(draft_id, draft));

    ui.add_space(8.0);
    ui.horizontal_wrapped(|ui| {
        if tool_chip(ui, "+ New Page", true).clicked() {
            *create_note = Some(format!("Page {}", chrono::Local::now().format("%H:%M")));
        }
        if tool_chip(ui, "Today's Daily Note", false).clicked() {
            *create_daily = true;
        }
        if tool_chip(ui, "Tasks Hub", false).clicked() {
            app.knowledge_tab = KnowledgeTab::Tasks;
        }
        if tool_chip(ui, "Objects & Types", false).clicked() {
            app.knowledge_tab = KnowledgeTab::Objects;
        }
        if tool_chip(ui, "Import Notion ZIP…", false).clicked() {
            *notion_zip_import = true;
        }
    });

    ui.add_space(8.0);
    let today_iso = chrono::Local::now().format("%Y-%m-%d").to_string();
    let due_today: Vec<_> = app
        .task_store
        .items
        .iter()
        .filter(|t| !t.completed && t.date.as_deref() == Some(today_iso.as_str()))
        .take(5)
        .collect();
    let ws = &app.library.active_workspace;
    let starred: Vec<_> = app
        .library
        .notebooks
        .iter()
        .filter(|n| !n.trashed && n.favorite && &n.workspace == ws)
        .take(6)
        .map(|n| (n.id, n.title.clone()))
        .collect();
    let mut recent: Vec<_> = app
        .library
        .notebooks
        .iter()
        .filter(|n| !n.trashed && &n.workspace == ws)
        .collect();
    recent.sort_by(|a, b| b.modified_at.cmp(&a.modified_at));
    let recent_list: Vec<_> = recent
        .into_iter()
        .take(8)
        .map(|n| (n.id, n.title.clone(), n.modified_at.format("%Y-%m-%d %H:%M").to_string()))
        .collect();

    egui::ScrollArea::vertical().id_salt("kb_home_scroll").max_height(380.0).show(ui, |ui| {
        if !starred.is_empty() {
            ui.strong("Pinned & Starred");
            ui.horizontal_wrapped(|ui| {
                for (id, title) in starred {
                    if ui.button(format!("★ {title}")).clicked() {
                        *jump_nb = Some(id);
                    }
                }
            });
            ui.add_space(8.0);
        }

        if !due_today.is_empty() {
            context_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Due Today");
                    status_pill(ui, &due_today.len().to_string(), accent_color());
                });
                for t in due_today {
                    ui.label(format!("• {}", t.title));
                }
            });
            ui.add_space(8.0);
        }

        ui.strong("Recent Notes");
        for (id, title, ts) in recent_list {
            ui.horizontal(|ui| {
                if ui.link(&title).clicked() {
                    *jump_nb = Some(id);
                }
                ui.weak(ts);
            });
        }
    });
}

fn show_objects_panel(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    jump_nb: &mut Option<uuid::Uuid>,
) {
    let type_id = ui.id().with("kb_objects_selected_type");
    let custom_types_id = ui.id().with("kb_objects_custom_types");
    let new_type_id = ui.id().with("kb_objects_new_type");

    let mut sel_type = ui.data(|d| d.get_temp::<String>(type_id)).unwrap_or_else(|| "All".to_owned());
    let mut custom_types = ui.data(|d| d.get_temp::<Vec<String>>(custom_types_id)).unwrap_or_default();
    let mut new_type_name = ui.data(|d| d.get_temp::<String>(new_type_id)).unwrap_or_default();

    let builtin = ["Page", "Note", "Project", "Person", "Book", "Meeting", "Idea"];
    let ws = app.library.active_workspace.clone();

    let mut by_id: std::collections::BTreeMap<uuid::Uuid, (String, String)> = std::collections::BTreeMap::new();
    for meta in &app.library.notebooks {
        if !meta.trashed && meta.workspace == ws {
            by_id.insert(meta.id, (meta.title.clone(), "Page".to_owned()));
        }
    }
    for doc in &app.open_docs {
        if !doc.notebook.trashed && doc.notebook.workspace == ws {
            let t = doc.notebook.frontmatter.get("type")
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or("Page")
                .to_owned();
            by_id.insert(doc.notebook.id, (doc.notebook.title.clone(), t));
        }
    }

    let mut type_counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for b in builtin {
        type_counts.entry(b.to_owned()).or_insert(0);
    }
    for ct in &custom_types {
        type_counts.entry(ct.clone()).or_insert(0);
    }
    for (_, t) in by_id.values() {
        *type_counts.entry(t.clone()).or_insert(0) += 1;
    }

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Objects & Types (Anytype)").size(22.0).strong());
        status_pill(ui, &by_id.len().to_string(), accent_color());
    });
    ui.add_space(4.0);

    ui.horizontal_wrapped(|ui| {
        if tool_chip(ui, "All Objects", sel_type == "All").clicked() {
            sel_type = "All".to_owned();
        }
        for (tname, cnt) in &type_counts {
            let lbl = format!("{tname} ({cnt})");
            if tool_chip(ui, &lbl, sel_type.eq_ignore_ascii_case(tname)).clicked() {
                sel_type = tname.clone();
            }
        }
    });

    ui.add_space(6.0);
    let mut create_typed: Option<String> = None;
    ui.horizontal_wrapped(|ui| {
        let target_type = if sel_type == "All" { "Project" } else { sel_type.as_str() };
        if tool_chip(ui, &format!("+ New {target_type}"), true).clicked() {
            create_typed = Some(target_type.to_owned());
        }
        ui.add(
            egui::TextEdit::singleline(&mut new_type_name)
                .hint_text("New custom type…")
                .desired_width(140.0),
        );
        if tool_chip(ui, "+ Add Type", !new_type_name.trim().is_empty()).clicked() {
            let clean = new_type_name.trim().to_owned();
            if !custom_types.iter().any(|t| t.eq_ignore_ascii_case(&clean)) {
                custom_types.push(clean.clone());
            }
            sel_type = clean;
            new_type_name.clear();
        }
    });

    ui.add_space(6.0);
    egui::ScrollArea::vertical().id_salt("kb_objects_scroll").max_height(360.0).show(ui, |ui| {
        egui::Grid::new("kb_objects_set_grid").striped(true).spacing(Vec2::new(12.0, 6.0)).show(ui, |ui| {
            ui.strong("Object");
            ui.strong("Type");
            ui.strong("");
            ui.end_row();
            for (id, (title, t)) in &by_id {
                if sel_type != "All" && !t.eq_ignore_ascii_case(&sel_type) {
                    continue;
                }
                if ui.link(title).clicked() {
                    *jump_nb = Some(*id);
                }
                status_pill(ui, t, accent_color());
                if ui.small_button("Open").clicked() {
                    *jump_nb = Some(*id);
                }
                ui.end_row();
            }
        });
    });

    if let Some(kind_name) = create_typed {
        let title = format!("New {kind_name} {}", chrono::Local::now().format("%H:%M"));
        let mut nb = crate::model::document::Notebook::new_text_document(title, app.current_folder_id);
        nb.workspace = ws;
        nb.frontmatter.insert("type".to_owned(), kind_name.clone());
        nb.yaml_raw = serialize_frontmatter(&nb.frontmatter, "");
        app.create_and_open_notebook(nb, Default::default());
        app.sync_knowledge_index();
        app.knowledge_tab = KnowledgeTab::Blocks;
        app.notify(format!("Created {kind_name} object"));
    }

    ui.data_mut(|d| {
        d.insert_temp(type_id, sel_type);
        d.insert_temp(custom_types_id, custom_types);
        d.insert_temp(new_type_id, new_type_name);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn stress_obsidian_graph_200_nodes_converges_and_sleeps() {
        let mut sim = GraphSimState::default();
        let n = 200usize;
        let golden = 2.3999632_f32;
        for i in 0..n {
            let r = 18.0_f32 * ((i + 1) as f32).sqrt();
            let a = i as f32 * golden;
            sim.pos.push(Pos2::new(r * a.cos(), r * a.sin()));
            sim.vel.push(Vec2::ZERO);
        }
        let mut edges = Vec::with_capacity(400);
        for i in 0..n {
            edges.push((i, (i + 1) % n));
            edges.push((i, (i * 7 + 13) % n));
        }
        let t0 = Instant::now();
        let mut steps = 0usize;
        while !sim.settled && steps < 260 {
            step_graph_physics(&mut sim, &edges, 1.0_f32 / 60.0_f32);
            steps += 1;
        }
        let elapsed = t0.elapsed();
        assert!(sim.settled, "200-node Obsidian graph should settle cleanly within 260 steps (stopped at {steps})");
        assert!(elapsed.as_millis() < 300, "200-node force physics too slow: {elapsed:?}");
        for p in &sim.pos {
            assert!(p.x.is_finite() && p.y.is_finite());
        }
    }
}


