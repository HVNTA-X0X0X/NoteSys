//! Calm NSM-native Knowledge Sidebar (65% Notion / 35% Obsidian + Anytype Collections).
//!
//! Replaces the former 18-button icon ribbon with a single breathable NSM navigation column:
//! - NSM Search trigger (`Ctrl+K`) + quick `+ New` / `Daily` actions
//! - Core workspace navigation (`Home`, `Pages`, `Tasks`, `Graph`)
//! - Collapsible `STARRED` favorites
//! - Collapsible `PAGES` nested folder & sub-note tree with backlink counts & quick-create
//! - Collapsible `COLLECTIONS` (`Databases`, `Code Snippets`, `Objects`, `Calendar`, `Canvas`)
//! - Collapsible `More Views` preserving every Knowledge 3.0 view without visual clutter

use egui::{CornerRadius, Frame, Margin, Pos2, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
use notesys_design_system::tokens::ObsidianNotionPalette;
use uuid::Uuid;

use crate::engine::knowledge::NodeId;

use super::icons::{IconKind, paint_icon};
use super::knowledge::KnowledgeTab;
use super::nsm::{self, ButtonVariant};
use super::state::NoteSysApp;
use super::theme::*;

/// Actions emitted by the NSM Knowledge Sidebar back to `knowledge::show_embedded`.
#[derive(Default)]
pub struct SidebarActions {
    pub open_quick_switcher: bool,
    pub toggle_quick_capture: bool,
    pub create_note: Option<String>,
    pub create_in_folder: Option<(Uuid, String)>,
    pub create_daily: bool,
    pub jump_nb: Option<Uuid>,
    pub toggle_canvas: bool,
    pub close_canvas: bool,
    pub import_vault: bool,
}

/// Compact NSM-styled sidebar row (30 px height, 4px grid, concentric 8px corners, spring feel).
fn nsm_sidebar_row(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    icon: IconKind,
    label: &str,
    active: bool,
    badge: Option<usize>,
) -> egui::Response {
    let pal = design_palette();
    let w = ui.available_width().max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = super::motion::hover_fade(ui.ctx(), ui.id().with(("kb_nav_h", id_salt)), resp.hovered());
        let bg = if active {
            accent_color().gamma_multiply(0.14)
        } else if hov > 0.01 {
            token_color(pal.surface_elevated).gamma_multiply(0.75 * hov)
        } else {
            egui::Color32::TRANSPARENT
        };
        if bg != egui::Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
        }
        if active {
            let pill = egui::Rect::from_center_size(Pos2::new(rect.left() + 2.5, rect.center().y), Vec2::new(3.0, 16.0));
            ui.painter().rect_filled(pill, CornerRadius::same(2), accent_color());
        }
        let fg = if active { accent_color() } else { text_primary() };
        let ic_col = if active { accent_color() } else { text_secondary() };
        let ic_r = egui::Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(14.0));
        paint_icon(ui.painter(), ic_r, icon, ic_col);

        let right_pad = if badge.is_some() { 34.0 } else { 8.0 };
        ui.painter()
            .with_clip_rect(egui::Rect::from_min_max(
                Pos2::new(rect.left() + 32.0, rect.top()),
                Pos2::new((rect.right() - right_pad).max(rect.left() + 40.0), rect.bottom()),
            ))
            .text(
                Pos2::new(rect.left() + 32.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::new(
                    13.0,
                    if active { semibold_family() } else { egui::FontFamily::Proportional },
                ),
                fg,
            );

        if let Some(n) = badge
            && n > 0
        {
            let b_rect = egui::Rect::from_center_size(Pos2::new(rect.right() - 16.0, rect.center().y), Vec2::new(22.0, 16.0));
            ui.painter().rect_filled(b_rect, CornerRadius::same(8), fill_soft());
            ui.painter().text(
                b_rect.center(),
                egui::Align2::CENTER_CENTER,
                n.to_string(),
                egui::FontId::proportional(10.5),
                text_muted(),
            );
        }
    }
    resp
}

fn section_header(ui: &mut Ui, id_salt: impl std::hash::Hash, title: &str, count: Option<usize>, default_open: bool) -> bool {
    let id = egui::Id::new(("kb_sb_sec", id_salt));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(default_open);
    let label = match count {
        Some(n) => format!("{}  {} ({n})", if open { "▾" } else { "▸" }, title),
        None => format!("{}  {}", if open { "▾" } else { "▸" }, title),
    };
    let resp = ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(10.5)
                .family(semibold_family())
                .color(text_muted()),
        )
        .frame(false),
    );
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    open
}

#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    obs: ObsidianNotionPalette,
    pane_h: f32,
    left_w: f32,
    vault_mode: &mut u8,
    canvas: bool,
    qcap_open: bool,
    active_nb_id: Option<Uuid>,
    vault_nodes: &[(NodeId, String, Option<Uuid>, usize)],
    all_tags: &[String],
    fav_nbs: &[(Uuid, String)],
) -> SidebarActions {
    let mut act = SidebarActions::default();

    Frame::new()
        .fill(token_color(obs.sidebar_bg))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_min_height((pane_h - 24.0).max(200.0));
            ui.spacing_mut().item_spacing.y = 4.0;

            // 1. NSM Search Trigger (opens Quick Switcher Ctrl+O)
            if nsm::search_trigger(ui, "kb_nsm_search_trigger", "Search or jump…", "Ctrl+O")
                .on_hover_text("Quick Switcher (Ctrl+O) · Command Palette (Ctrl+K)")
                .clicked()
            {
                act.open_quick_switcher = true;
            }
            ui.add_space(4.0);

            // Primary action pair: + New Page (NSM Primary) & Daily (NSM Secondary)
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                if nsm::button(ui, "kb_sb_new_page", Some(IconKind::Plus), "New Page", ButtonVariant::Primary, 28.0).clicked() {
                    let name = if app.links.filter.trim().is_empty() || app.links.filter.starts_with('#') {
                        format!("Note {}", chrono::Local::now().format("%H:%M"))
                    } else {
                        app.links.filter.trim().to_string()
                    };
                    act.create_note = Some(name);
                }
                if nsm::button(ui, "kb_sb_daily", Some(IconKind::Calendar), "Daily", ButtonVariant::Secondary, 28.0)
                    .on_hover_text("Open or create today's Daily Note")
                    .clicked()
                {
                    act.create_daily = true;
                }
            });
            ui.add_space(4.0);

            // Scrollable middle navigation + collections + nested pages tree (full height to footer)
            let scroll_h = (pane_h - 152.0).max(140.0);
            ScrollArea::vertical()
                .id_salt("kb_nsm_sidebar_scroll")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;

                    // Core Workspace Nav
                    if nsm_sidebar_row(ui, "home", IconKind::Home, "Home", !canvas && app.knowledge_tab == KnowledgeTab::Home, None).clicked() {
                        app.knowledge_tab = KnowledgeTab::Home;
                        act.close_canvas = true;
                    }
                    if nsm_sidebar_row(ui, "pages", IconKind::Page, "Active Page", !canvas && app.knowledge_tab == KnowledgeTab::Blocks, None).clicked() {
                        app.knowledge_tab = KnowledgeTab::Blocks;
                        act.close_canvas = true;
                    }
                    if nsm_sidebar_row(ui, "tasks", IconKind::Check, "Tasks", !canvas && app.knowledge_tab == KnowledgeTab::Tasks, None).clicked() {
                        app.knowledge_tab = KnowledgeTab::Tasks;
                        act.close_canvas = true;
                    }
                    if nsm_sidebar_row(ui, "graph", IconKind::GraphNetwork, "Knowledge Graph", !canvas && app.knowledge_tab == KnowledgeTab::Links, None).clicked() {
                        app.knowledge_tab = KnowledgeTab::Links;
                        act.close_canvas = true;
                    }

                    nsm::divider(ui, None);

                    // Collapsible Favorites (Starred)
                    if !fav_nbs.is_empty() && section_header(ui, "starred", "STARRED", Some(fav_nbs.len()), true) {
                        for (id, title) in fav_nbs {
                            let active = !canvas && app.knowledge_tab == KnowledgeTab::Blocks && active_nb_id == Some(*id);
                            if nsm_sidebar_row(ui, ("fav", *id), IconKind::StarFilled, title, active, None).clicked() {
                                act.jump_nb = Some(*id);
                                app.knowledge_tab = KnowledgeTab::Blocks;
                                act.close_canvas = true;
                            }
                        }
                        ui.add_space(4.0);
                    }

                    // Collapsible Pages & Nested Folders Tree (65% Notion + 35% Obsidian)
                    if section_header(ui, "pages_tree", "PAGES & VAULT", Some(vault_nodes.len()), true) {
                        // Compact filter input + Files/Tags toggle
                        Frame::new()
                            .fill(token_color(obs.surface_elevated))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(8, 4))
                            .stroke(Stroke::new(1.0_f32, token_color(obs.border)))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (sr, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                                    paint_icon(ui.painter(), sr, IconKind::Search, token_color(obs.text_muted));
                                    let search = ui.add(
                                        egui::TextEdit::singleline(&mut app.links.filter)
                                            .frame(false)
                                            .hint_text("Filter or #tag…")
                                            .desired_width((left_w - 68.0).max(64.0)),
                                    );
                                    if search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                                        act.jump_nb = vault_nodes.iter().find_map(|(_, _, id, _)| *id);
                                    }
                                });
                            });
                        ui.add_space(4.0);

                        let mut v_idx = usize::from((*vault_mode).min(1));
                        if super::motion_components::tab_pill_compact(ui, "kb_nsm_tree_pill", &["Tree", "Tags"], &mut v_idx) {
                            *vault_mode = v_idx as u8;
                        }
                        ui.add_space(4.0);

                        if *vault_mode == 1 {
                            if all_tags.is_empty() {
                                ui.label(RichText::new("Use #tags in pages to group automatically.").size(11.5).color(text_muted()));
                            }
                            for t in all_tags {
                                let chip = format!("#{t}");
                                let sel = app.links.filter.eq_ignore_ascii_case(&chip);
                                if ui.selectable_label(sel, RichText::new(&chip).size(12.5)).clicked() {
                                    app.links.filter = if sel { String::new() } else { chip };
                                    *vault_mode = 0;
                                }
                            }
                        } else if vault_nodes.is_empty() {
                            ui.label(RichText::new("No matching pages.").size(11.5).color(text_muted()));
                        } else {
                            // Group pages into collapsible folders + root pages
                            let mut folder_groups: Vec<(Uuid, String, Vec<(String, Option<Uuid>, usize)>)> = Vec::new();
                            let mut root_items: Vec<(String, Option<Uuid>, usize)> = Vec::new();
                            for (_, title, nb_id, bl_count) in vault_nodes {
                                let fid = nb_id.and_then(|id| app.library.notebooks.iter().find(|n| n.id == id).and_then(|n| n.folder_id));
                                if let Some(fid) = fid {
                                    if let Some(grp) = folder_groups.iter_mut().find(|g| g.0 == fid) {
                                        grp.2.push((title.clone(), *nb_id, *bl_count));
                                    } else {
                                        let fname = app
                                            .library
                                            .folders
                                            .iter()
                                            .find(|f| f.id == fid)
                                            .map(|f| f.name.clone())
                                            .unwrap_or_else(|| "Folder".to_owned());
                                        folder_groups.push((fid, fname, vec![(title.clone(), *nb_id, *bl_count)]));
                                    }
                                } else {
                                    root_items.push((title.clone(), *nb_id, *bl_count));
                                }
                            }
                            folder_groups.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

                            for (fid, fname, items) in folder_groups {
                                let f_id = egui::Id::new(("kb_nsm_folder_open", fid));
                                let mut open = ui.data(|d| d.get_temp::<bool>(f_id)).unwrap_or(true);
                                ui.horizontal(|ui| {
                                    let chev = if open { "▾" } else { "▸" };
                                    if ui
                                        .add(egui::Button::new(RichText::new(format!("{chev} {fname}")).size(12.0).family(semibold_family()).color(text_secondary())).frame(false))
                                        .clicked()
                                    {
                                        open = !open;
                                        ui.data_mut(|d| d.insert_temp(f_id, open));
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("+").on_hover_text(format!("New page inside {fname}")).clicked() {
                                            act.create_in_folder = Some((fid, format!("Untitled {}", chrono::Local::now().format("%H:%M"))));
                                        }
                                        ui.label(RichText::new(items.len().to_string()).size(10.5).color(text_muted()));
                                    });
                                });
                                if open {
                                    ui.indent(("kb_nsm_f_ind", fid), |ui| {
                                        for (title, nb_id, bl_count) in items {
                                            let active = !canvas && app.knowledge_tab == KnowledgeTab::Blocks && active_nb_id.is_some() && nb_id == active_nb_id;
                                            if nsm_sidebar_row(ui, ("pg_f", fid, nb_id, &title), IconKind::Page, &title, active, (bl_count > 0).then_some(bl_count)).clicked() {
                                                if let Some(id) = nb_id {
                                                    act.jump_nb = Some(id);
                                                    app.knowledge_tab = KnowledgeTab::Blocks;
                                                    act.close_canvas = true;
                                                } else {
                                                    act.create_note = Some(title);
                                                }
                                            }
                                        }
                                    });
                                }
                            }

                            for (title, nb_id, bl_count) in root_items {
                                let active = !canvas && app.knowledge_tab == KnowledgeTab::Blocks && active_nb_id.is_some() && nb_id == active_nb_id;
                                if nsm_sidebar_row(ui, ("pg_r", nb_id, &title), IconKind::Page, &title, active, (bl_count > 0).then_some(bl_count)).clicked() {
                                    if let Some(id) = nb_id {
                                        act.jump_nb = Some(id);
                                        app.knowledge_tab = KnowledgeTab::Blocks;
                                        act.close_canvas = true;
                                    } else {
                                        act.create_note = Some(title);
                                    }
                                }
                            }
                        }
                    }

                    nsm::divider(ui, None);

                    // Collapsible Collections (Anytype Objects + massCode Snippets + AppFlowy DBs)
                    if section_header(ui, "collections", "COLLECTIONS", None, true) {
                        if nsm_sidebar_row(ui, "col_db", IconKind::DatabaseGrid, "Databases", !canvas && app.knowledge_tab == KnowledgeTab::Databases, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Databases;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "col_snip", IconKind::Terminal, "Code Snippets", !canvas && app.knowledge_tab == KnowledgeTab::Snippets, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Snippets;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "col_obj", IconKind::Elements, "Objects & Types", !canvas && app.knowledge_tab == KnowledgeTab::Objects, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Objects;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "col_cal", IconKind::Calendar, "Calendar", !canvas && app.knowledge_tab == KnowledgeTab::Calendar, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Calendar;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "col_canv", IconKind::InfiniteCanvas, "Spatial Canvas", canvas, None).clicked() {
                            act.toggle_canvas = true;
                        }
                    }

                    ui.add_space(4.0);

                    // Quiet Collapsible Power Views (preserves 100% of Knowledge 3.0 views without crowding rail)
                    if section_header(ui, "more_views", "MORE VIEWS", None, false) {
                        if nsm_sidebar_row(ui, "mv_qcap", IconKind::Plus, "Quick Inbox Capture", qcap_open, None).clicked() {
                            act.toggle_quick_capture = true;
                        }
                        if nsm_sidebar_row(ui, "mv_res", IconKind::Sparkles, "Research Cards", !canvas && app.knowledge_tab == KnowledgeTab::Research, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Research;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "mv_jrn", IconKind::Bookmark, "Daily Journal", !canvas && app.knowledge_tab == KnowledgeTab::Journal, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Journal;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "mv_uni", IconKind::Radial, "3D Universe", !canvas && app.knowledge_tab == KnowledgeTab::Universe, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Universe;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "mv_brn", IconKind::Palette, "3D Brain", !canvas && app.knowledge_tab == KnowledgeTab::Brain, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Brain;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "mv_edg", IconKind::Shapes, "Edgeless Board", !canvas && app.knowledge_tab == KnowledgeTab::Edgeless, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Edgeless;
                            act.close_canvas = true;
                        }
                        if nsm_sidebar_row(ui, "mv_til", IconKind::Grid, "Tile Board", !canvas && app.knowledge_tab == KnowledgeTab::Tiles, None).clicked() {
                            app.knowledge_tab = KnowledgeTab::Tiles;
                            act.close_canvas = true;
                        }
                    }
                });

            // Quiet NSM Footer: Mounted Local Vault (.md) + Import
            nsm::divider(ui, None);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                let vault_lbl = if app.knowledge_vault.has_vault() { "Vault (.md)" } else { "Mount .md" };
                let vault_var = if app.knowledge_vault.open { ButtonVariant::Primary } else { ButtonVariant::Ghost };
                if nsm::button(ui, "kb_sb_vault", Some(IconKind::Folder), vault_lbl, vault_var, 26.0)
                    .on_hover_text("Mount or browse a local Obsidian-compatible Markdown folder")
                    .clicked()
                {
                    if app.knowledge_vault.has_vault() {
                        app.knowledge_vault.open = !app.knowledge_vault.open;
                    } else {
                        app.knowledge_vault.mount_folder_dialog();
                    }
                }
                if nsm::button(ui, "kb_sb_import", Some(IconKind::Import), "Import", ButtonVariant::Ghost, 26.0)
                    .on_hover_text("Import Markdown, CSV, or Notion .zip")
                    .clicked()
                {
                    act.import_vault = true;
                }
            });
        });

    act
}
