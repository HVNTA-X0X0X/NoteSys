use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, Vec2,
};
use uuid::Uuid;

use crate::model::archive::{NotebookAssets, notebook_archive_path};
use crate::model::document::{
    CoverStyle, DocumentKind, Notebook, PaperSize,
};
use crate::model::library::{Folder, NotebookMeta};

use super::motion;
use super::widgets;
use super::icons::{IconKind, dark_icon_button, paint_folder_art, paint_icon};
use super::state::{
    AppScreen, LibraryFilter, LibrarySection, LibrarySort, LockMode, LockPrompt, NoteSysApp, RightDrawer,
};
use super::study_view::show_study_decks_view;
use super::theme::*;

pub fn show_library_screen(ctx: &egui::Context, app: &mut NoteSysApp) {
    super::chrome::show_library_titlebar(ctx);
    let section = app.library_section;
    if section == LibrarySection::Knowledge {
        egui::TopBottomPanel::top("suite_navigation").frame(
            Frame::new().fill(bg_library_sidebar()).inner_margin(Margin::symmetric(16, 8)),
        ).show(ctx, |ui| {
            ui.horizontal(|ui| {
                widgets::segmented(ui, &mut app.library_section, &[
                    (LibrarySection::Documents, "Library"),
                    (LibrarySection::Knowledge, "Knowledge"),
                ]);
            });
        });
        egui::CentralPanel::default().frame(
            Frame::new().fill(bg_library_main()).inner_margin(Margin::ZERO),
        ).show(ctx, |ui| ui.vertical(|ui| {
            if section == LibrarySection::Knowledge {
                super::knowledge::show_embedded(ui, app);
            }
        }));
        return;
    }
    // Library Sidebar (mirrors to the right edge automatically in RTL locales like Arabic, Hebrew, Urdu, Persian)
    if app.library_sidebar_open {
        let side_panel = if crate::i18n::is_rtl() {
            egui::SidePanel::right("library_sidebar")
        } else {
            egui::SidePanel::left("library_sidebar")
        };
        side_panel
            .exact_width(248.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(bg_library_sidebar())
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .inner_margin(Margin { left: 16, right: 16, top: 24, bottom: 12 }),
            )
            .show(ctx, |ui| {
            ui.add_space(0.0);
            let tgr = ui.horizontal(|ui| {
                ui.add_space(4.0);
                let (tg, tgr) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                let tgr = tgr.on_hover_text("Toggle Sidebar");
                let tg_hov = motion::hover_fade(ctx, tgr.id.with("sb_hov"), tgr.hovered());
                if tgr.hovered() {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if tg_hov > 0.01 {
                    ui.painter().rect_filled(tg, CornerRadius::same(8), toolbar_hover().gamma_multiply(tg_hov));
                }
                paint_icon(ui.painter(), tg.shrink(7.0), IconKind::Sidebar, accent_color());
                ui.add_space(4.0);
                ui.label(RichText::new("NoteSys").size(22.0).family(semibold_family()).color(text_primary()));
                tgr
            }).inner;
            if tgr.clicked() {
                app.library_sidebar_open = false;
            }
            ui.add_space(12.0);
            if super::nsm::search_trigger(ui, "lib_quick_search", "Quick Search…", "Ctrl+K").clicked() {
                super::command_palette::toggle(ctx);
            }
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let active_ws = &app.library.active_workspace;
            let mut docs_count = 0usize;
            let mut fav_count = 0usize;
            let mut trash_count = 0usize;
            for nb in &app.library.notebooks {
                if nb.workspace != *active_ws {
                    continue;
                }
                if nb.trashed {
                    trash_count += 1;
                } else {
                    docs_count += 1;
                    if nb.favorite {
                        fav_count += 1;
                    }
                }
            }
            sidebar_nav_item(
                ui,
                IconKind::Folder,
                crate::i18n::t(crate::i18n::Key::Documents),
                app.library_section == LibrarySection::Documents,
                Some(docs_count),
                |clicked| {
                    if clicked {
                        app.library_section = LibrarySection::Documents;
                    }
                },
            );
            ui.add_space(4.0);
            sidebar_nav_item(
                ui,
                IconKind::Connector,
                crate::i18n::t(crate::i18n::Key::Knowledge),
                app.library_section == LibrarySection::Knowledge,
                None,
                |clicked| {
                    if clicked {
                        app.sync_knowledge_index();
                        app.library_section = LibrarySection::Knowledge;
                    }
                },
            );
            ui.add_space(8.0);
            let div_rect = ui.available_rect_before_wrap();
            ui.painter().hline(
                egui::Rangef::new(div_rect.left() + 8.0, div_rect.right() - 8.0),
                ui.cursor().top(),
                Stroke::new(1.0_f32, border_subtle()),
            );
            ui.add_space(8.0);
            sidebar_nav_item(
                ui,
                IconKind::Star,
                crate::i18n::t(crate::i18n::Key::Favorites),
                app.library_section == LibrarySection::Favorites,
                Some(fav_count),
                |clicked| {
                    if clicked {
                        app.library_section = LibrarySection::Favorites;
                    }
                },
            );
            ui.add_space(4.0);
            sidebar_nav_item(ui, IconKind::People, crate::i18n::t(crate::i18n::Key::Shared), app.library_section == LibrarySection::Shared, None, |clicked| {
                if clicked {
                    app.library_section = LibrarySection::Shared;
                }
            });
            ui.add_space(4.0);
            sidebar_nav_item(ui, IconKind::Trash, crate::i18n::t(crate::i18n::Key::Trash), app.library_section == LibrarySection::Trash, Some(trash_count), |clicked| {
                if clicked {
                    app.library_section = LibrarySection::Trash;
                }
            });

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                // Interactive animated Notesy docks in the bottom-left screen corner (ui::notesy).
                ui.add_space(72.0);
                // Centered bottom utility bar inside the sidebar
                ui.vertical_centered(|ui| {
                    let bar_w = 188.0_f32.min(ui.available_width());
                    ui.allocate_ui_with_layout(
                        Vec2::new(bar_w, 30.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let dark_now = super::theme::is_dark();
                            if super::magic_ui::animated_theme_toggler(
                                ui,
                                egui::Id::new("library_sidebar_theme_switch"),
                                dark_now,
                                false,
                            ) {
                                app.tools.theme_mode = if dark_now { 1 } else { 2 };
                            }
                            if super::nsm::button(ui, "lib_faqs", None, "FAQs", super::nsm::ButtonVariant::Ghost, 28.0)
                                .on_hover_text("Searchable FAQs & Help")
                                .clicked()
                            {
                                super::help_faqs::open();
                            }
                            if super::nsm::button(ui, "lib_keys", None, "Keys", super::nsm::ButtonVariant::Ghost, 28.0)
                                .on_hover_text("Keyboard shortcuts (Ctrl+/)")
                                .clicked()
                            {
                                super::advanced_modals::open_keybindings();
                            }
                            if super::nsm::button(ui, "lib_settings", Some(IconKind::Gear), "", super::nsm::ButtonVariant::Secondary, 28.0)
                                .on_hover_text("Open Settings")
                                .clicked()
                            {
                                app.settings_open = true;
                            }
                        },
                    );
                });
                ui.add_space(8.0);
                if !app.open_docs.is_empty() {
                    if super::widgets::full_width_button(
                        ui,
                        Some(IconKind::Page),
                        &crate::i18n::fmt_open_tabs(app.open_docs.len()),
                        true,
                        false,
                    )
                    .clicked()
                    {
                        app.screen = AppScreen::Workspace;
                    }
                    ui.add_space(8.0);
                }
            });
        });
    }

    // Optional Right Settings Drawer (matching Screenshot 4)
    if app.right_drawer == RightDrawer::Settings {
        show_library_settings_drawer(ctx, app);
    }

    // Content insets are inside the library view so its background fills the available panel.
    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(bg_library_main())
                .inner_margin(Margin { left: 25, right: 24, top: 26, bottom: 8 }),
        )
        .show(ctx, |ui| {
            if app.library_section == LibrarySection::Documents {
                super::matrix_bg::paint_documents_matrix_bg(ui.ctx(), ui.painter(), ui.max_rect());
            }
            let panel_top = ui.max_rect().top() - 26.0;
            // Row 1: Top Utility Row (Sidebar Toggle + Rounded Capsule Search + View toggle + Settings)
            ui.horizontal(|ui| {
                ui.set_height(48.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                let (tg, tgr) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                if !app.library_sidebar_open {
                    let tgr = tgr.on_hover_text("Toggle Sidebar");
                    let tg_hov = motion::hover_fade(ctx, tgr.id.with("sb_open_hov"), tgr.hovered());
                    if tgr.hovered() {
                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if tg_hov > 0.01 {
                        ui.painter().rect_filled(tg.shrink(4.0), CornerRadius::same(8), toolbar_hover().gamma_multiply(tg_hov));
                    }
                    paint_icon(ui.painter(), tg.shrink(1.0), IconKind::Sidebar, accent_color());
                    if tgr.clicked() {
                        app.library_sidebar_open = true;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // Account avatar (green "N") opens the account menu, as in the GPUI build.
                    let (av, avr) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                    let initial = app.account.as_ref().map(|a| a.initial()).unwrap_or('N');
                    super::onboarding::paint_avatar(ui.painter(), av.center(), 19.0, app.avatar_tex.as_ref(), initial);
                    let acct_id = egui::Id::new("account_menu_open");
                    if avr.clicked() {
                        let open = ui.ctx().data(|d| d.get_temp::<bool>(acct_id)).unwrap_or(false);
                        ui.ctx().data_mut(|d| d.insert_temp(acct_id, !open));
                    }
                    if ui.ctx().data(|d| d.get_temp::<bool>(acct_id)).unwrap_or(false) {
                        // GPUI popover: 380 wide, 24 px from the right edge, 78 px below the window top.
                        let screen = ui.ctx().screen_rect();
                        let menu_w = 316.0;
                        let pos = Pos2::new(screen.right() - 24.0 - menu_w, panel_top + 78.0);
                        let mut close = false;
                        let area = egui::Area::new(egui::Id::new("account_menu_area")).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
                            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, Margin::symmetric(8, 8), |ui| {
                                ui.set_width(menu_w - 16.0);
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let clip = ui.max_rect();
                                ui.set_clip_rect(clip.intersect(ui.clip_rect()));
                                if let Some(acct) = &app.account {
                                    let (hr, hresp) = ui.allocate_exact_size(Vec2::new(menu_w - 16.0, 60.0), Sense::click());
                                    let hhov = super::motion::tween(ui.ctx(), hresp.id.with("ahov"), (hresp.hovered() && !super::motion::touch(ui.ctx())) as u8 as f32, 0.12, super::motion::EASE);
                                    if hhov > 0.01 {
                                        ui.painter().rect_filled(hr.shrink(2.0), 12.0, super::theme::toolbar_hover().gamma_multiply(hhov));
                                    }
                                    let c = Pos2::new(hr.left() + 14.0 + 20.0, hr.center().y);
                                    super::onboarding::paint_avatar(ui.painter(), c, 20.0, app.avatar_tex.as_ref(), acct.initial());
                                    ui.painter().text(Pos2::new(c.x + 32.0, hr.center().y - 9.0), egui::Align2::LEFT_CENTER, &acct.name, egui::FontId::new(15.0, super::theme::semibold_family()), super::theme::text_primary());
                                    ui.painter().text(Pos2::new(c.x + 32.0, hr.center().y + 11.0), egui::Align2::LEFT_CENTER, format!("@{}", acct.username), egui::FontId::proportional(12.5), super::theme::text_muted());
                                    if hresp.clicked() {
                                        app.settings_open = true;
                                        app.settings_page = super::settings::SettingsPage::Account;
                                        close = true;
                                    }
                                    let (dv, _) = ui.allocate_exact_size(Vec2::new(menu_w - 16.0, 9.0), Sense::hover());
                                    ui.painter().hline((dv.left() + 8.0)..=(dv.right() - 8.0), dv.center().y, Stroke::new(1.0_f32, super::theme::border_subtle().gamma_multiply(0.85)));
                                }
                                if super::widgets::cmd_row_svg(ui, "gear", crate::i18n::t(crate::i18n::Key::Settings), false).clicked() {
                                    app.settings_open = true;
                                    close = true;
                                }
                                if super::widgets::cmd_row_svg(ui, "template", "Manage Notebook Templates", false).clicked() {
                                    app.library_section = LibrarySection::Marketplace;
                                    close = true;
                                }
                                if super::widgets::cmd_row_svg(ui, "grid", "Custom Paper Templates\u{2026}", false).clicked() {
                                    app.custom_tpl_open = true;
                                    close = true;
                                }
                                if super::widgets::cmd_row_svg(ui, "cloud", "Cloud & Backup", false).clicked() {
                                    app.settings_open = true;
                                    app.settings_page = super::settings::SettingsPage::Backup;
                                    close = true;
                                }
                                if super::widgets::cmd_row_svg(ui, "trash", "Recycling Bin", false).clicked() {
                                    app.library_section = LibrarySection::Trash;
                                    close = true;
                                }
                                let (dv, _) = ui.allocate_exact_size(Vec2::new(menu_w - 16.0, 9.0), Sense::hover());
                                ui.painter().hline((dv.left() + 8.0)..=(dv.right() - 8.0), dv.center().y, Stroke::new(1.0_f32, super::theme::border_subtle().gamma_multiply(0.85)));
                                if super::widgets::cmd_row_svg(ui, "book", "User Guide", false).clicked() {
                                    app.settings_open = true;
                                    close = true;
                                }
                                if super::widgets::cmd_row_svg(ui, "info", "About", false).clicked() {
                                    app.settings_open = true;
                                    close = true;
                                }
                            });
                        });
                        super::motion::pop_layer(ui.ctx(), area.response.layer_id, egui::Id::new("account_menu_enter"), Pos2::new(pos.x + menu_w, pos.y), 0.9);
                        let clicked_away = ui.ctx().input(|i| i.pointer.any_pressed()) && !avr.hovered() && ui.ctx().pointer_interact_pos().is_some_and(|p| !area.response.rect.contains(p));
                        if close || clicked_away {
                            ui.ctx().data_mut(|d| d.insert_temp(acct_id, false));
                        }
                    }
                    ui.add_space(23.0);
                    // Search is an icon that opens a field (also keyboard-accessible via Ctrl+F or `/`).
                    let sid = egui::Id::new("library_search_open");
                    let mut open: bool = ui.data(|d| d.get_temp(sid)).unwrap_or(false);
                    let kb_focus_search = !ui.ctx().wants_keyboard_input()
                        && ui.ctx().input(|i| {
                            (i.modifiers.command && i.key_pressed(egui::Key::F))
                                || (!i.modifiers.any() && i.key_pressed(egui::Key::Slash))
                        });
                    if kb_focus_search {
                        open = true;
                        ui.data_mut(|d| d.insert_temp(sid.with("focus"), true));
                    }
                    if open || !app.library_search.is_empty() {
                        let frame = Frame::new()
                            .fill(fill_soft())
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(8, 4))
                            .stroke(Stroke::new(1.0_f32, border_subtle()));
                        frame.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                                paint_icon(ui.painter(), r, IconKind::Search, accent_color());
                                let te = ui.add(egui::TextEdit::singleline(&mut app.library_search).hint_text(crate::i18n::t(crate::i18n::Key::Search)).desired_width(220.0).frame(false));
                                if ui.data_mut(|d| d.remove_temp::<bool>(sid.with("focus"))).unwrap_or(false) {
                                    te.request_focus();
                                }
                                if crate::ui::icons::dark_icon_button(ui, IconKind::Close, false, "Close search", 24.0).clicked() {
                                    app.library_search.clear();
                                    open = false;
                                }
                            });
                        });
                    } else {
                        let (sr, srr) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                        paint_icon(ui.painter(), sr, IconKind::Search, accent_color());
                        if srr.on_hover_text("Search").clicked() {
                            open = true;
                            ui.data_mut(|d| d.insert_temp(sid.with("focus"), true));
                        }
                    }
                    ui.data_mut(|d| d.insert_temp(sid, open));
                });
            });

            ui.add_space(12.0);

            if app.library_section == LibrarySection::StudyDecks {
                show_study_decks_view(ui, app);
                return;
            }

            // Row 2: Bold GoodNotes Section Heading & Breadcrumbs
            ui.horizontal_wrapped(|ui| {
                use crate::i18n::{Key, t};
                let heading = match app.library_section {
                    LibrarySection::Marketplace => t(Key::Marketplace),
                    LibrarySection::Shared => t(Key::Shared),
                    LibrarySection::Documents => t(Key::Documents),
                    LibrarySection::Knowledge => t(Key::Knowledge),
                    LibrarySection::Favorites => t(Key::Favorites),
                    LibrarySection::Trash => t(Key::Trash),
                    LibrarySection::StudyDecks => t(Key::StudyDecks),
                };
                ui.add_space(0.0);
                ui.label(
                    RichText::new(heading)
                        .size(38.0)
                        .strong()
                        .family(super::theme::display_family())
                        .color(text_primary()),
                );

                // BoardUI Breadcrumb trail when inside nested folders
                if app.library_section == LibrarySection::Documents && app.current_folder_id.is_some() {
                    let crumbs = build_folder_breadcrumbs(&app.library.folders, app.current_folder_id);
                    let mut segs: Vec<&str> = Vec::with_capacity(crumbs.len() + 1);
                    segs.push("Documents");
                    for (_, fname) in &crumbs {
                        segs.push(fname.as_str());
                    }
                    ui.add_space(12.0);
                    if let Some(clicked_idx) = super::nsm::breadcrumb(ui, &segs) {
                        if clicked_idx == 0 {
                            app.current_folder_id = None;
                        } else if let Some((fid, _)) = crumbs.get(clicked_idx - 1) {
                            app.current_folder_id = Some(*fid);
                        }
                    }
                }
            });

            ui.add_space(8.0);

            if app.library_section == LibrarySection::Marketplace {
                ui.label(RichText::new("Notebook templates").size(15.0).strong());
                ui.add_space(8.0);
                ScrollArea::vertical().show(ui, |ui| {
                    use crate::model::document::{PaperTemplate, PaperTheme};
                    let query = app.library_search.trim().to_lowercase();
                    for category in crate::model::templates::TemplateCategory::ALL {
                        let choices: Vec<_> = PaperTemplate::ALL.into_iter().filter(|t| t.category() == category
                            && t.label().to_lowercase().contains(&query)).collect();
                        if choices.is_empty() { continue; }
                        widgets::section_label(ui, category.label());
                        let cols = ((ui.available_width() + 8.0) / 120.0).floor().max(1.0) as usize;
                        for row in choices.chunks(cols) {
                            ui.horizontal_top(|ui| {
                            for &template in row {
                                ui.allocate_ui_with_layout(Vec2::new(112.0, 152.0), Layout::top_down(Align::Min), |ui| {
                                    ui.set_width(112.0);
                                    let (rect, response) = ui.allocate_exact_size(Vec2::new(100.0, 124.0), Sense::click());
                                    super::preview::paint_template_art(ui.painter(), rect, template, PaperTheme::White, PaperSize::A4, false);
                                    let label = ui.add(egui::Label::new(template.label()).sense(Sense::click()));
                                    if response.clicked() || label.clicked() {
                                        app.new_notebook_modal = super::state::NewNotebookModal {
                                            open: true, title: template.label().to_owned(), template, ..Default::default()
                                        };
                                    }
                                });
                            }
                        });
                        }
                    }
                });
                return;
            }
            // BoardUI Import Dropzone: highlights during OS file drag-over or when Documents is empty.
            let is_dragging_files = !app.drop_hover.is_empty();
            let active_ws_empty = app.library_section == LibrarySection::Documents
                && app.current_folder_id.is_none()
                && !app.library.notebooks.iter().any(|n| !n.trashed && n.workspace == app.library.active_workspace);
            if is_dragging_files || active_ws_empty {
                let drop_headline = if is_dragging_files {
                    "Drop files to import into NoteSys"
                } else {
                    "Drag and drop PDFs or notebooks here, or click to import"
                };
                let drop_hint = if is_dragging_files {
                    "Supports .notes, .notesysnote, PDF, Markdown, DOCX, and images"
                } else {
                    "100% local-first — files stay in Documents\\NoteSys"
                };
                if super::nsm::dropzone(ui, "lib_import_dropzone", drop_headline, drop_hint, is_dragging_files).clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("Documents & Media", &["pdf", "notes", "notesysnote", "md", "docx", "png", "jpg", "jpeg"])
                        .pick_file()
                {
                    app.import_file_from_path(path);
                }
                ui.add_space(8.0);
            }

            // Quick-start workflow strip on Documents home: Open PDF, New Note, Recent files, optional Profile/Tour.
            if app.library_section == LibrarySection::Documents && app.current_folder_id.is_none() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if super::icons::pill_button(ui, Some(IconKind::Import), "Open PDF", None, accent_color(), Color32::WHITE)
                        .on_hover_text("Open a local PDF directly for offline markup")
                        .clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("PDF & Documents", &["pdf", "notes", "notesysnote", "png", "jpg", "jpeg"])
                            .pick_file()
                    {
                        app.import_file_from_path(path);
                    }
                    if super::icons::pill_button(ui, Some(IconKind::Plus), "New Note", None, fill_soft(), text_primary())
                        .on_hover_text("Create and open a blank notebook immediately")
                        .clicked()
                    {
                        app.create_quick_scratchpad();
                    }
                    let recents: Vec<(Uuid, String)> = app
                        .library
                        .notebooks
                        .iter()
                        .filter(|n| !n.trashed && n.workspace == app.library.active_workspace)
                        .take(3)
                        .map(|n| (n.id, n.title.clone()))
                        .collect();
                    if !recents.is_empty() {
                        ui.menu_button("Recent ▾", |ui| {
                            for (rid, rtitle) in &recents {
                                if ui.button(rtitle).clicked() {
                                    app.open_notebook_by_id(*rid, None);
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                    if app.account.is_none() {
                        let dismissed_id = egui::Id::new("profile_hint_dismissed");
                        let dismissed = ui.data(|d| d.get_temp::<bool>(dismissed_id)).unwrap_or(false);
                        if !dismissed {
                            if ui.small_button("Set up profile / Tour").clicked() {
                                app.onboarding = super::onboarding::Onboarding { done: false, ..Default::default() };
                            }
                            if ui.small_button("×").on_hover_text("Hide setup hint").clicked() {
                                ui.data_mut(|d| d.insert_temp(dismissed_id, true));
                            }
                        }
                    }
                });
                ui.add_space(6.0);
            }

            // Row 3: GoodNotes Action Bar — Filter ("All v") on left; "+ New v" and Sort ("Date v") on right
            ui.horizontal(|ui| {
                ui.set_height(40.0);
                ui.spacing_mut().item_spacing.x = 8.0;

                // Left: Filter pill (All / Documents / Folders)
                let filter_popup_id = ui.make_persistent_id("library_filter_popup");
                let filter_resp = super::icons::pill_button(
                    ui,
                    Some(super::icons::IconKind::Filter),
                    app.library_filter.label(),
                    None,
                    Color32::TRANSPARENT,
                    accent_color(),
                );
                if filter_resp.clicked() {
                    ui.memory_mut(|m| m.toggle_popup(filter_popup_id));
                }
                egui::popup_below_widget(
                    ui,
                    filter_popup_id,
                    &filter_resp,
                    egui::PopupCloseBehavior::CloseOnClick,
                    |ui| {
                        ui.set_min_width(136.0);
                        for f in [LibraryFilter::All, LibraryFilter::Documents, LibraryFilter::Folders] {
                            if ui.selectable_label(app.library_filter == f, f.label()).clicked() {
                                app.library_filter = f;
                            }
                        }
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 18.0;

                    // Far right: the (decorative) "not synced" cloud, as in the GPUI build.
                    // Zeigarnik effect: an unfinished set-up stays visible. The cloud is grey with a dot while a
                    // service chosen in Setup still waits for its sign-in, accent-coloured once saving there works.
                    let local = dirs::data_local_dir().unwrap_or_default().join("NoteSys");
                    let waiting = app.cloud.waiting_for_signin(&local);
                    let connected = crate::cloud::manager::Kind::ALL.iter().any(|k| app.cloud.is_connected(*k));
                    let (cr, cresp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::hover());
                    super::svg_icons::paint_named(ui.painter(), cr, if connected { "cloud" } else { "cloud_off" }, if connected { accent_color() } else { text_muted() });
                    if !waiting.is_empty() {
                        ui.painter().circle_filled(cr.right_top() + Vec2::new(-3.0, 4.0), 4.5, super::theme::status_warning());
                    }
                    let tip = if !waiting.is_empty() {
                        format!("Waiting for you to sign in to {}", waiting.iter().map(|s| s.name()).collect::<Vec<_>>().join(", "))
                    } else if connected {
                        "Notes are also saved to your cloud".to_string()
                    } else {
                        "Notes are saved on this computer. Add a cloud in Settings > Cloud & Sync".to_string()
                    };
                    cresp.on_hover_text(tip);
                    ui.add_space(10.0);
                    let (dv, _) = ui.allocate_exact_size(Vec2::new(1.0, 28.0), Sense::hover());
                    ui.painter().rect_filled(dv, 0.0, border_subtle());
                    // Rightmost: view and sort menu (Grid / List, then sort order), as in GoodNotes.
                    let sort_popup_id = ui.make_persistent_id("library_sort_popup");
                    let sort_resp = dark_icon_button(
                        ui,
                        if app.library_grid_view { IconKind::Grid } else { IconKind::List },
                        false,
                        "View and sort",
                        44.0,
                    );
                    let _ = sort_popup_id;
                    let sort_id = egui::Id::new("sort_menu_open");
                    if sort_resp.clicked() {
                        let o = ui.ctx().data(|d| d.get_temp::<bool>(sort_id)).unwrap_or(false);
                        ui.ctx().data_mut(|d| d.insert_temp(sort_id, !o));
                    }
                    // GPUI popover: 280 wide, 196 px below the window top.
                    gpui_popover(ui, sort_id, "sort_menu_area", (280.0, panel_top + 196.0, 0.0), sort_resp.rect, |ui, close| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        let gap = |ui: &mut Ui| {
                            let (dv, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 9.0), Sense::hover());
                            ui.painter().hline(
                                (dv.left() + 14.0)..=(dv.right() - 14.0),
                                dv.center().y,
                                Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.85)),
                            );
                        };
                        // (label, left check, trailing svg)
                        let row = |ui: &mut Ui, label: &str, checked: bool, trailing: Option<(&'static str, f32)>| -> bool {
                            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 49.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, 0.0, if super::theme::is_dark() { Color32::from_white_alpha(14) } else { Color32::from_black_alpha(10) });
                            }
                            let col = text_primary();
                            if checked {
                                super::svg_icons::paint_named(ui.painter(), Rect::from_center_size(Pos2::new(r.left() + 25.0, r.center().y), Vec2::splat(18.0)), "check", col);
                            }
                            ui.painter().text(Pos2::new(r.left() + 50.0, r.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(17.0), text_primary());
                            if let Some((name, size)) = trailing {
                                super::svg_icons::paint_named(ui.painter(), Rect::from_center_size(Pos2::new(r.right() - 27.0, r.center().y), Vec2::splat(size)), name, col);
                            }
                            resp.clicked()
                        };
                        let _ = row(ui, "Select Items", false, Some(("check", 18.0)));
                        gap(ui);
                        let finder_cols_id = egui::Id::new("library_finder_columns_mode");
                        let finder_cols = ui.ctx().data(|d| d.get_temp::<bool>(finder_cols_id)).unwrap_or(true);
                        if row(ui, "Icons (Grid)", app.library_grid_view && !finder_cols, Some(("grid", 22.0))) {
                            app.library_grid_view = true;
                            ui.ctx().data_mut(|d| d.insert_temp(finder_cols_id, false));
                            *close = true;
                        }
                        if row(ui, "List", !app.library_grid_view && !finder_cols, Some(("list", 22.0))) {
                            app.library_grid_view = false;
                            ui.ctx().data_mut(|d| d.insert_temp(finder_cols_id, false));
                            *close = true;
                        }
                        if row(ui, "Columns (Finder)", finder_cols, Some(("sidebar", 20.0))) {
                            ui.ctx().data_mut(|d| d.insert_temp(finder_cols_id, true));
                            *close = true;
                        }
                        gap(ui);
                        for sort in [LibrarySort::Created, LibrarySort::Date, LibrarySort::Name, LibrarySort::Type] {
                            let label = match sort {
                                LibrarySort::Type => "Type",
                                other => other.label(),
                            };
                            let trailing = if sort == LibrarySort::Date && app.library_sort == sort { Some(("chevron_down", 18.0)) } else { None };
                            if row(ui, label, app.library_sort == sort, trailing) {
                                app.library_sort = sort;
                                *close = true;
                            }
                        }
                    });

                    if app.library_section == LibrarySection::Trash {
                        let has_trashed = app.library.notebooks.iter().any(|n| n.trashed)
                            || app.library.folders.iter().any(|f| f.trashed);
                        let confirm_id = egui::Id::new("confirm_empty_trash");
                        let mut just_opened_empty = false;
                        if ui
                            .add_enabled(
                                has_trashed,
                                egui::Button::new(RichText::new("Empty").color(if has_trashed { ACCENT_DANGER } else { text_muted() })).frame(false),
                            )
                            .clicked()
                        {
                            ui.data_mut(|d| d.insert_temp(confirm_id, true));
                            just_opened_empty = true;
                        }
                        if ui
                            .add_enabled(
                                has_trashed,
                                egui::Button::new(RichText::new("Restore All").color(if has_trashed { accent_color() } else { text_muted() })).frame(false),
                            )
                            .clicked()
                        {
                            for n in app.library.notebooks.iter_mut() {
                                n.trashed = false;
                            }
                            for f in app.library.folders.iter_mut() {
                                f.trashed = false;
                            }
                            app.persist_library();
                        }
                        if ui.data(|d| d.get_temp::<bool>(confirm_id)).unwrap_or(false) {
                            let ctx = ui.ctx().clone();
                            let dark = super::theme::is_dark();
                            let slider_id = egui::Id::new("empty_trash_slide_confirm");
                            let mut confirmed = false;
                            super::surfaces::paint_modal_backdrop_blur(&ctx, egui::Id::new("empty_trash_modal"), dark);
                            let modal = egui::Modal::new(egui::Id::new("empty_trash_modal"))
                                .frame(Frame::NONE)
                                .backdrop_color(Color32::from_black_alpha(if dark { 88 } else { 36 }))
                                .show(&ctx, |ui| {
                                    super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(20), |ui| {
                                        ui.set_width(340.0);
                                        ui.vertical_centered(|ui| {
                                            ui.label(
                                                RichText::new("Empty Recycling Bin?")
                                                    .size(FONT_SHEET_TITLE)
                                                    .family(semibold_family())
                                                    .color(text_primary()),
                                            );
                                            ui.add_space(6.0);
                                            ui.label(
                                                RichText::new("Everything in the Recycling Bin will be permanently deleted from this device. Click outside to cancel.")
                                                    .size(12.5)
                                                    .color(text_secondary()),
                                            );
                                            ui.add_space(16.0);
                                            if super::kokonut_suite::slide_to_confirm_destructive(
                                                ui,
                                                slider_id,
                                                "Slide to Empty Recycling Bin",
                                            ) {
                                                confirmed = true;
                                            }
                                        });
                                    });
                                });
                            if confirmed {
                                empty_trash(app);
                                ctx.data_mut(|d| d.insert_temp(confirm_id, false));
                                super::kokonut_suite::reset_slide_to_confirm(&ctx, slider_id);
                            } else if !just_opened_empty && (modal.should_close() || ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                                ctx.data_mut(|d| d.insert_temp(confirm_id, false));
                                super::kokonut_suite::reset_slide_to_confirm(&ctx, slider_id);
                            }
                        }
                    } else {
                        // Signature Bright Blue "+ New v" Capsule Pill
                        let new_btn_id = ui.make_persistent_id("new_menu_popup");
                        let btn_resp = super::icons::pill_button(
                            ui,
                            Some(super::icons::IconKind::Plus),
                            "New",
                            None,
                            accent_color(),
                            Color32::WHITE,
                        );
                        if btn_resp.clicked() {
                            ui.memory_mut(|m| m.toggle_popup(new_btn_id));
                        }
                        if btn_resp.double_clicked() {
                            app.create_quick_scratchpad();
                        }

                        let _ = new_btn_id;
                        let new_id = egui::Id::new("new_menu_open");
                        if btn_resp.clicked() {
                            let o = ui.ctx().data(|d| d.get_temp::<bool>(new_id)).unwrap_or(false);
                            ui.ctx().data_mut(|d| d.insert_temp(new_id, !o));
                        }
                        // GPUI popover: 360 wide, 196 px below the window top, 24 px from the right.
                        gpui_popover(ui, new_id, "new_menu_area", (300.0, panel_top + 196.0, 0.0), btn_resp.rect, |ui, close| {
                            ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
                            for (svg, label, which) in [("notebook", "Notebook", 0), ("whiteboard", "Whiteboard", 1), ("text_doc", "Text Doc", 2)] {
                                if super::widgets::cmd_row_svg(ui, svg, label, false).clicked() {
                                    *close = true;
                                    match which {
                                        0 => {
                                            app.new_notebook_modal = Default::default();
                                            app.new_notebook_modal.open = true;
                                        }
                                        1 => {
                                            let nb = Notebook::new_whiteboard("Untitled Whiteboard", app.current_folder_id);
                                            app.create_and_open_notebook(nb, NotebookAssets::default());
                                        }
                                        _ => {
                                            let nb = Notebook::new_text_document("Untitled Text Document", app.current_folder_id);
                                            app.create_and_open_notebook(nb, NotebookAssets::default());
                                        }
                                    }
                                }
                            }
                            if super::widgets::cmd_row_svg(ui, "pen", "Paste .inkside\u{2026}", false).clicked() {
                                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("inkside_paste_open"), true));
                                *close = true;
                            }
                            if super::widgets::cmd_row_svg(ui, "import", "Import", false).clicked() {
                                super::sheets::open_import(app, false);
                                *close = true;
                            }
                            if super::widgets::cmd_row_svg(ui, "export", "Convert a file", false).clicked() {
                                app.filee.open = true;
                                *close = true;
                            }
                            if super::widgets::cmd_row_svg(ui, "book", "Knowledge", false).clicked() {
                                app.sync_knowledge_index();
                                app.library_section = LibrarySection::Knowledge;
                                *close = true;
                            }
                            // QuickNote: a blank notebook, open and ready to write in.
                            if super::widgets::cmd_row_svg(ui, "sticky", "QuickNote", false).clicked() {
                                let title = format!("Quick Note {}", chrono::Local::now().format("%-d %b, %H:%M"));
                                let mut nb = Notebook::new(title, app.current_folder_id, CoverStyle::NoCover, PaperSize::A4, crate::model::document::PaperTemplate::Blank, crate::model::document::PaperTheme::White);
                                nb.workspace = app.library.active_workspace.clone();
                                app.create_and_open_notebook(nb, NotebookAssets::default());
                                *close = true;
                            }
                            if super::widgets::cmd_row_svg(ui, "star_outline", "Study Set", false).clicked() {
                                app.library_section = LibrarySection::StudyDecks;
                                *close = true;
                            }
                            // Image: a picture becomes a notebook page.
                            if super::widgets::cmd_row_svg(ui, "image", "Image", false).clicked() {
                                if let Some(path) = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file() {
                                    app.import_file_from_path(path);
                                }
                                *close = true;
                            }
                            if super::widgets::cmd_row_svg(ui, "folder", "Folder", false).clicked() {
                                app.new_folder_name.clear();
                                app.new_folder_dialog_open = true;
                                *close = true;
                            }
                        });
                    }
                });
            });

            ui.add_space(14.0);

            app.poll_thumbs(ui.ctx());

    let ink_open_id = egui::Id::new("inkside_paste_open");
    let ink_buf_id = egui::Id::new("inkside_paste_buf");
    if ui.ctx().data(|d| d.get_temp::<bool>(ink_open_id)).unwrap_or(false) {
        let mut buf = ui.ctx().data(|d| d.get_temp::<String>(ink_buf_id)).unwrap_or_else(|| {
            "---\ninkside: 1\nlang: en\npaper: grid\naccent: blue\n---\n\n# Study Sheet {underline}\nPaste `.inkside` text here to generate ==editable== NoteSys pen strokes.\n".into()
        });
        let mut close_modal = false;
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), egui::Id::new("inkside_paste_modal"), super::theme::is_dark());
        let modal = egui::Modal::new(egui::Id::new("inkside_paste_modal")).show(ui.ctx(), |ui| {
            ui.set_min_width(480.0);
            ui.heading("Import .inkside as Editable Handwriting");
            ui.weak("Paste `.inkside` markup (from ChatGPT, Claude, or a local file) to generate editable pen strokes, highlights, tables, and drawings.");
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                ui.add_sized([ui.available_width(), 280.0], egui::TextEdit::multiline(&mut buf).code_editor());
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close_modal = true;
                }
                if ui.button("Open .inkside file\u{2026}").clicked()
                    && let Some(path) = rfd::FileDialog::new().add_filter("Inkside", &["inkside", "md", "txt"]).pick_file()
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    buf = text;
                }
                if ui.add_enabled(!buf.trim().is_empty(), egui::Button::new("Create Handwritten Notebook")).clicked() {
                    let ws = app.library.active_workspace.clone();
                    let nb = crate::engine::inkside::parse_inkside_to_notebook(&buf, "Inkside Note", app.current_folder_id, &ws);
                    app.create_and_open_notebook(nb, NotebookAssets::default());
                    buf.clear();
                    close_modal = true;
                }
            });
        });
        if close_modal || modal.should_close() {
            ui.ctx().data_mut(|d| {
                d.insert_temp(ink_open_id, false);
                d.insert_temp(ink_buf_id, buf);
            });
        } else {
            ui.ctx().data_mut(|d| d.insert_temp(ink_buf_id, buf));
        }
    }

            // Filtered & sorted folders and documents (debounced 150 ms on typing; instant on clear/Enter).
            let raw_query = app.library_search.trim();
            let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let deb_id = egui::Id::new("notesys_library_search_debouncer");
            let query = ui.ctx().data_mut(|d| {
                let deb = d.get_temp_mut_or_default::<crate::perf::SearchDebouncer>(deb_id);
                let (eff, wait) = deb.poll(raw_query, std::time::Instant::now(), enter_pressed);
                if let Some(w) = wait {
                    crate::perf::request_repaint_after(w);
                }
                eff.to_lowercase()
            });
            let ws = app.library.active_workspace.clone();
            #[cfg(debug_assertions)]
            let use_stress = app.lib_stress;
            #[cfg(not(debug_assertions))]
            let use_stress = false;

            let (src_folders, src_nbs): (&[Folder], &[NotebookMeta]) = {
                #[cfg(debug_assertions)]
                if use_stress {
                    let s = stress_fixture_cached();
                    (&s.0, &s.1)
                } else {
                    (&app.library.folders, &app.library.notebooks)
                }
                #[cfg(not(debug_assertions))]
                {
                    (&app.library.folders, &app.library.notebooks)
                }
            };

            let lib_sig = {
                use std::hash::{Hash, Hasher};
                let mut h = rustc_hash::FxHasher::default();
                src_folders.len().hash(&mut h);
                src_nbs.len().hash(&mut h);
                app.library.shared_copies.len().hash(&mut h);
                for f in src_folders {
                    f.id.hash(&mut h);
                    f.name.hash(&mut h);
                    f.color.hash(&mut h);
                    f.trashed.hash(&mut h);
                    f.favorite.hash(&mut h);
                    f.parent_id.hash(&mut h);
                    f.created_at.timestamp_millis().hash(&mut h);
                }
                for n in src_nbs {
                    n.id.hash(&mut h);
                    n.title.len().hash(&mut h);
                    n.trashed.hash(&mut h);
                    n.favorite.hash(&mut h);
                    n.folder_id.hash(&mut h);
                    n.bookmarked_pages.len().hash(&mut h);
                    n.modified_at.timestamp_millis().hash(&mut h);
                }
                h.finish()
            };
            type LibCacheKey = (String, u8, u8, u8, Option<Uuid>, String, u64);
            type LibCacheVal = (LibCacheKey, std::sync::Arc<Vec<usize>>, std::sync::Arc<Vec<usize>>);
            let cache_id = egui::Id::new("notesys_library_filtered_cache");
            let cache_key: LibCacheKey = (
                ws.clone(),
                app.library_section as u8,
                app.library_filter as u8,
                app.library_sort as u8,
                app.current_folder_id,
                query.clone(),
                lib_sig,
            );
            let (folder_idxs, nb_idxs): (std::sync::Arc<Vec<usize>>, std::sync::Arc<Vec<usize>>) = match ui.data(|d| d.get_temp::<LibCacheVal>(cache_id)) {
                Some((k, f_idx, n_idx)) if k == cache_key => (f_idx, n_idx),
                _ => {
                    let mut f_idx: Vec<usize> = if app.library_filter == LibraryFilter::Documents {
                        Vec::new()
                    } else {
                        src_folders
                            .iter()
                            .enumerate()
                            .filter(|(_, f)| {
                                if f.workspace != ws {
                                    return false;
                                }
                                match app.library_section {
                                    LibrarySection::Trash => f.trashed && f.name.to_lowercase().contains(&query),
                                    LibrarySection::Favorites => !f.trashed && f.favorite && f.name.to_lowercase().contains(&query),
                                    LibrarySection::Documents => {
                                        if f.trashed {
                                            return false;
                                        }
                                        if query.is_empty() {
                                            f.parent_id == app.current_folder_id
                                        } else {
                                            crate::engine::fuzzy::fuzzy_match(&query, &f.name).is_some()
                                        }
                                    }
                                    LibrarySection::Shared | LibrarySection::Marketplace | LibrarySection::StudyDecks | LibrarySection::Knowledge => false,
                                }
                            })
                            .map(|(i, _)| i)
                            .collect()
                    };

                    let mut n_idx: Vec<usize> = if app.library_filter == LibraryFilter::Folders {
                        Vec::new()
                    } else {
                        src_nbs
                            .iter()
                            .enumerate()
                            .filter(|(_, n)| {
                                if n.workspace != ws {
                                    return false;
                                }
                                match app.library_section {
                                    LibrarySection::Trash => n.trashed && n.title.to_lowercase().contains(&query),
                                    LibrarySection::Favorites => {
                                        !n.trashed && (n.favorite || !n.bookmarked_pages.is_empty()) && n.title.to_lowercase().contains(&query)
                                    }
                                    LibrarySection::Documents => {
                                        if n.trashed {
                                            return false;
                                        }
                                        if query.is_empty() {
                                            n.folder_id == app.current_folder_id
                                        } else {
                                            crate::engine::fuzzy::best_match(
                                                &query,
                                                std::iter::once(n.title.as_str())
                                                    .chain(std::iter::once(n.search_corpus.as_str()))
                                                    .chain(n.tags.iter().map(|t| t.as_str())),
                                            )
                                            .is_some()
                                        }
                                    }
                                    LibrarySection::Shared => !n.trashed && app.library.shared_copies.contains(&n.id) && n.title.to_lowercase().contains(&query),
                                    LibrarySection::Marketplace | LibrarySection::StudyDecks | LibrarySection::Knowledge => false,
                                }
                            })
                            .map(|(i, _)| i)
                            .collect()
                    };

                    match app.library_sort {
                        LibrarySort::Created => {
                            f_idx.sort_unstable_by(|&a, &b| src_folders[b].created_at.cmp(&src_folders[a].created_at));
                            n_idx.sort_unstable_by(|&a, &b| src_nbs[b].created_at.cmp(&src_nbs[a].created_at));
                        }
                        LibrarySort::Date => {
                            f_idx.sort_unstable_by(|&a, &b| src_folders[b].modified_at.cmp(&src_folders[a].modified_at));
                            n_idx.sort_unstable_by(|&a, &b| src_nbs[b].modified_at.cmp(&src_nbs[a].modified_at));
                        }
                        LibrarySort::Name => {
                            f_idx.sort_by_cached_key(|&a| src_folders[a].name.to_lowercase());
                            n_idx.sort_by_cached_key(|&a| src_nbs[a].title.to_lowercase());
                        }
                        LibrarySort::Type => {
                            f_idx.sort_unstable_by(|&a, &b| src_folders[a].name.cmp(&src_folders[b].name));
                            n_idx.sort_unstable_by_key(|&a| (src_nbs[a].is_pdf_document, src_nbs[a].kind as u8));
                        }
                    }
                    let f_arc = std::sync::Arc::new(f_idx);
                    let n_arc = std::sync::Arc::new(n_idx);
                    ui.data_mut(|d| d.insert_temp(cache_id, (cache_key, f_arc.clone(), n_arc.clone())));
                    (f_arc, n_arc)
                }
            };

            let bookmarked_entries: Vec<(Uuid, String, usize)> = if app.library_section == LibrarySection::Favorites {
                let mut out = Vec::new();
                for &idx in nb_idxs.iter() {
                    let nb = &src_nbs[idx];
                    for &p in &nb.bookmarked_pages {
                        out.push((nb.id, nb.title.clone(), p));
                    }
                }
                out
            } else {
                Vec::new()
            };

            let finder_cols_id = egui::Id::new("library_finder_columns_mode");
            let mut finder_cols = ui.ctx().data(|d| d.get_temp::<bool>(finder_cols_id)).unwrap_or(false);
            if app.library_section == LibrarySection::Documents {
                ui.horizontal(|ui| {
                    let mut mode: u8 = if finder_cols { 2 } else if app.library_grid_view { 0 } else { 1 };
                    if super::widgets::segmented(ui, &mut mode, &[(0u8, "Icons"), (1u8, "List"), (2u8, "Columns")]) {
                        match mode {
                            0 => {
                                app.library_grid_view = true;
                                finder_cols = false;
                            }
                            1 => {
                                app.library_grid_view = false;
                                finder_cols = false;
                            }
                            _ => {
                                finder_cols = true;
                            }
                        }
                        ui.ctx().data_mut(|d| d.insert_temp(finder_cols_id, finder_cols));
                    }
                    if let Some(cur_fid) = app.current_folder_id {
                        ui.add_space(8.0);
                        if ui.small_button("↑ Up One Folder").on_hover_text("Go to parent folder").clicked() {
                            let parent = app.library.folders.iter().find(|f| f.id == cur_fid).and_then(|f| f.parent_id);
                            app.current_folder_id = parent;
                        }
                    }
                });
                ui.add_space(6.0);
            } else {
                finder_cols = false;
            }

            let finder_has_any = finder_cols
                && query.is_empty()
                && (app.library.folders.iter().any(|f| !f.trashed && f.workspace == app.library.active_workspace)
                    || app.library.notebooks.iter().any(|n| !n.trashed && n.workspace == app.library.active_workspace));

            if !finder_has_any && folder_idxs.is_empty() && nb_idxs.is_empty() {
                let (head, sub) = if !query.is_empty() {
                    ("No results", "Try a different title, tag, or phrase.")
                } else if app.library_section == LibrarySection::Documents && app.current_folder_id.is_some() {
                    ("This folder is empty", "Add a notebook, subfolder, or move documents here.")
                } else {
                    match app.library_section {
                        LibrarySection::Shared => ("Want to share a document?", "Export a notebook to send it to someone."),
                        LibrarySection::Trash => ("Recycling Bin is Empty", ""),
                        LibrarySection::Favorites => ("Find things quicker with Favorites", "Simply tap the star on a document to add it here."),
                        _ => ("Ready to fill your library with life?", "Add a notebook, import a document, or create a folder to get started."),
                    }
                };
                let path_bar_h = if app.library_section == LibrarySection::Documents { 36.0 } else { 0.0 };
                let area = ui.available_rect_before_wrap();
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(area.width(), (area.height() - path_bar_h).max(200.0)),
                    Sense::hover(),
                );
                let cy = rect.top() + (rect.height() - 120.0) * 0.5;
                let top = cy - 125.0;
                let cx = rect.center().x;
                super::svg_icons::paint_named(ui.painter(), Rect::from_center_size(Pos2::new(cx, top + 75.0), Vec2::splat(150.0)), "notebook", Color32::from_rgb(0x1F, 0x5C, 0x5B));
                ui.painter().text(Pos2::new(cx, top + 233.0), egui::Align2::CENTER_CENTER, head, egui::FontId::new(17.0, super::theme::semibold_family()), text_primary());
                if !sub.is_empty() {
                    ui.painter().text(Pos2::new(cx, top + 275.0), egui::Align2::CENTER_CENTER, sub, egui::FontId::proportional(17.0), text_secondary());
                }
                if app.library_section == LibrarySection::Documents {
                    super::library_finder::show_finder_path_bar(ui, app, 0, 0);
                }
                return;
            }

            let path_bar_reserve = if app.library_section == LibrarySection::Documents { 32.0 } else { 0.0 };
            let scroll_max_h = if bookmarked_entries.is_empty() {
                if path_bar_reserve > 0.0 {
                    Some((ui.available_height() - path_bar_reserve).max(180.0))
                } else {
                    None
                }
            } else {
                Some((ui.available_height() - 120.0 - path_bar_reserve).max(180.0))
            };
            if finder_cols && query.is_empty() {
                super::library_finder::show_library_finder_columns(ui, app, scroll_max_h.unwrap_or((ui.available_height() - 32.0).max(220.0)));
            } else if app.library_grid_view {
                show_library_grid(ui, app, &folder_idxs, &nb_idxs, use_stress, scroll_max_h);
            } else {
                show_library_list(ui, app, &folder_idxs, &nb_idxs, use_stress, scroll_max_h);
            }
            if app.library_section == LibrarySection::Documents {
                super::library_finder::show_finder_path_bar(ui, app, folder_idxs.len(), nb_idxs.len());
            }
            if !bookmarked_entries.is_empty() {
                ui.add_space(16.0);
                ui.label(
                    RichText::new("Bookmarked Pages")
                        .size(16.0)
                        .strong()
                        .color(text_primary()),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for (nb_id, title, page_idx) in bookmarked_entries {
                        if ui
                            .button(format!("{} \u{2014} Page {}", title, page_idx + 1))
                            .clicked()
                        {
                            app.open_notebook_by_id(nb_id, Some(page_idx));
                        }
                    }
                });
            }
        });

    // Modals: New Folder, Edit Folder (Name + Color), Rename, Move Notebook, Move Folder, New Notebook
    show_new_folder_modal(ctx, app);
    super::library_finder::show_edit_folder_modal(ctx, app);
    show_rename_modal(ctx, app);
    show_lock_modal(ctx, app);
    show_move_modal(ctx, app);
    super::library_finder::show_move_folder_modal(ctx, app);
    show_new_notebook_modal(ctx, app);
    show_cover_modal(ctx, app);
    show_trash_confirm_modal(ctx, app);
    super::library_finder::poll_background_zip_export(ctx, app);
}

/// A GPUI-style popover: white card, 16 px corners, soft shadow, `pad` inside, its right edge 24 px
/// from the window's right edge. Opens and closes through the bool stored under `open_id`.
fn gpui_popover(ui: &mut Ui, open_id: egui::Id, area_id: &str, geom: (f32, f32, f32), opener: Rect, add: impl FnOnce(&mut Ui, &mut bool)) {
    gpui_popover_ex(ui, open_id, area_id, geom, (opener, false), add)
}

/// As [`gpui_popover`]; with `close_on_click` any click inside the card closes it (menus of plain rows).
fn gpui_popover_ex(ui: &mut Ui, open_id: egui::Id, area_id: &str, geom: (f32, f32, f32), opener_click: (Rect, bool), add: impl FnOnce(&mut Ui, &mut bool)) {
    let (width, top, pad) = geom;
    let (opener, close_on_click) = opener_click;
    if !ui.ctx().data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) {
        return;
    }
    let screen = ui.ctx().screen_rect();
    let anchored_right = area_id == "nbmenu_area";
    let pos = if anchored_right {
        const GAP: f32 = 6.0;
        const MARGIN: f32 = 12.0;
        let mut x = opener.right() + GAP;
        if x + width > screen.right() - MARGIN {
            x = (opener.left() - GAP - width).max(screen.left() + MARGIN);
        }
        let est_h = 480.0_f32.min((screen.height() - 48.0).max(160.0));
        let y = opener.top().clamp(screen.top() + 36.0, (screen.bottom() - est_h - MARGIN).max(screen.top() + 36.0));
        Pos2::new(x, y)
    } else {
        Pos2::new(screen.right() - 24.0 - width, top)
    };
    let mut close = false;
    let area = egui::Area::new(egui::Id::new(area_id))
        .order(egui::Order::Foreground)
        .fixed_pos(pos)
        .constrain_to(screen.shrink(8.0))
        .show(ui.ctx(), |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, Margin::same(pad as i8), |ui| {
                ui.set_width(width - 2.0 * pad);
                if anchored_right {
                    let sc = &mut ui.style_mut().spacing.scroll;
                    sc.bar_width = 0.0;
                    sc.bar_inner_margin = 0.0;
                    sc.bar_outer_margin = 0.0;
                    add(ui, &mut close);
                } else {
                    let max_height = (screen.bottom() - pos.y - 2.0 * pad - 12.0).max(160.0);
                    ScrollArea::vertical()
                        .id_salt(area_id)
                        .max_height(max_height)
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            add(ui, &mut close);
                        });
                }
            });
        });
    let pivot = if anchored_right { pos } else { Pos2::new(pos.x + width, pos.y) };
    super::motion::pop_layer(ui.ctx(), area.response.layer_id, egui::Id::new((area_id, "enter")), pivot, 0.94);
    let clicked_away = ui.ctx().input(|i| i.pointer.any_pressed()) && ui.ctx().pointer_interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !opener.contains(p));
    let inner_click = close_on_click && ui.ctx().input(|i| i.pointer.primary_clicked()) && ui.ctx().pointer_interact_pos().is_some_and(|p| area.response.rect.contains(p));
    if close || inner_click || clicked_away || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.ctx().data_mut(|d| d.insert_temp(open_id, false));
    }
}

/// Top of the central panel (window top + title bar) for popovers placed from a card.
fn panel_top_for_cards(ui: &Ui) -> f32 {
    ui.ctx().screen_rect().top() + 32.0 + 120.0
}

fn sidebar_nav_item(
    ui: &mut Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    badge_count: Option<usize>,
    on_click: impl FnOnce(bool),
) {
    let resp = super::nsm::nav_item(ui, ("lib_nav", label), icon, label, active, badge_count);
    super::kit_widgets::track_tooltip(&resp, label);
    on_click(resp.clicked());
}

fn clone_visible_folder(app: &NoteSysApp, idx: usize, use_stress: bool) -> Option<Folder> {
    #[cfg(debug_assertions)]
    if use_stress {
        return stress_fixture_cached().0.get(idx).cloned();
    }
    let _ = use_stress;
    app.library.folders.get(idx).cloned()
}

fn clone_visible_notebook(app: &NoteSysApp, idx: usize, use_stress: bool) -> Option<NotebookMeta> {
    #[cfg(debug_assertions)]
    if use_stress {
        return stress_fixture_cached().1.get(idx).cloned();
    }
    let _ = use_stress;
    app.library.notebooks.get(idx).cloned()
}

fn show_library_grid(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    folder_idxs: &[usize],
    nb_idxs: &[usize],
    use_stress: bool,
    max_height: Option<f32>,
) {
    let (base_card_w, base_gap) = match crate::appearance::home_grid() {
        crate::appearance::HomeGridDensity::Compact => (154.0_f32, 32.0_f32),
        crate::appearance::HomeGridDensity::Standard => (188.0_f32, 54.0_f32),
        crate::appearance::HomeGridDensity::Large => (228.0_f32, 56.0_f32),
    };
    let fixed_cols = crate::appearance::home_columns() as usize;
    let (card_w, gap, cols) = if fixed_cols >= 2 {
        let g = (base_gap * 0.75).max(20.0);
        let cw = ((ui.available_width() - g * (fixed_cols.saturating_sub(1) as f32)) / fixed_cols as f32).clamp(132.0, 280.0);
        (cw, g, fixed_cols)
    } else {
        let c = ((ui.available_width() + base_gap) / (base_card_w + base_gap)).floor().max(1.0) as usize;
        (base_card_w, base_gap, c)
    };
    let row_h = if app.library_section == LibrarySection::Trash { 300.0 } else { 276.0 };
    let total_items = nb_idxs.len() + folder_idxs.len();
    let total_rows = total_items.div_ceil(cols);
    let item_gap_y = ui.spacing().item_spacing.y;

    let mut sa = ScrollArea::vertical()
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
    if let Some(mh) = max_height {
        sa = sa.max_height(mh);
    }
    let now_utc = chrono::Utc::now();
    let today = chrono::Local::now().date_naive();
    let scroll_out = sa.show_rows(ui, row_h, total_rows, |ui, row_range| {
        for row_idx in row_range {
            let start = row_idx * cols;
            let end = (start + cols).min(total_items);
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), (row_h - item_gap_y).max(200.0)),
                egui::Layout::left_to_right(egui::Align::TOP),
                |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for pos in start..end {
                        if pos < nb_idxs.len() {
                            if let Some(nb) = clone_visible_notebook(app, nb_idxs[pos], use_stress) {
                                draw_notebook_card(ui, app, &nb, card_w, now_utc, today);
                            }
                        } else if let Some(f) = clone_visible_folder(app, folder_idxs[pos - nb_idxs.len()], use_stress) {
                            draw_folder_card(ui, app, &f, card_w, today);
                        }
                    }
                },
            );
        }
    });
    let max_scroll_y = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0_f32);
    if max_scroll_y > 4.0_f32 {
        let p = (scroll_out.state.offset.y / max_scroll_y).clamp(0.0_f32, 1.0_f32);
        let top_bar = Rect::from_min_size(scroll_out.inner_rect.min, Vec2::new(scroll_out.inner_rect.width(), 2.0_f32));
        motion::paint_scroll_progress(ui.painter(), top_bar, p, accent_color().gamma_multiply(0.55_f32));
    }
}

/// (hover lift 0..1, press 0..1) for a library card.
fn card_motion(ui: &Ui, resp: &egui::Response) -> (f32, f32) {
    let ctx = ui.ctx();
    let hovered = resp.hovered() && !motion::touch(ctx);
    let lift = motion::tween_move(ctx, resp.id.with("lift"), hovered as u8 as f32, 0.16, motion::EASE_OUT);
    let press = motion::tween_move(
        ctx,
        resp.id.with("press"),
        resp.is_pointer_button_down_on() as u8 as f32,
        if resp.is_pointer_button_down_on() { 0.08 } else { 0.16 },
        motion::EASE_OUT,
    );
    (lift, press)
}

/// First-page preview texture for a notebook card (cached; decoded asynchronously off the UI thread).
fn notebook_thumbnail(ctx: &egui::Context, app: &mut NoteSysApp, nb: &NotebookMeta) -> Option<egui::TextureHandle> {
    let stamp = nb.modified_at.timestamp();
    if let Some((s, tex)) = app.lib_thumbs.get(&nb.id)
        && *s == stamp
    {
        return tex.clone();
    }
    app.request_thumbnail(ctx, nb.id, stamp);
    None
}

/// Card title: SF semibold, max two lines, breaks inside over-long words, ellipsis when cut, and the
/// full text on hover (break-ui: never truncate without a way to read the rest).
fn card_title(ui: &mut Ui, text: &str, width: f32, size: f32, shift: f32) -> (Rect, f32) {
    let font = egui::FontId::proportional(size);
    let build = |break_anywhere: bool| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width - 6.0;
        job.wrap.max_rows = 2;
        job.wrap.break_anywhere = break_anywhere;
        job.wrap.overflow_character = Some('\u{2026}');
        job.halign = egui::Align::Center;
        job.append(text, 0.0, egui::TextFormat { font_id: font.clone(), color: text_primary(), ..Default::default() });
        ui.fonts(|f| f.layout_job(job))
    };
    // Break at word boundaries; only split inside a word when a single word is wider than the card
    // (URLs, snake_case, long compound names).
    let mut galley = build(false);
    if galley.rows.iter().any(|r| r.rect.width() > width - 4.0) {
        galley = build(true);
    }
    let row_h = ui.fonts(|f| f.row_height(&font));
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, galley.size().y.max(row_h) + 2.0), Sense::hover());
    ui.painter().galley(Pos2::new(rect.center().x + shift, rect.top()), galley.clone(), text_primary());
    let rect = rect.translate(Vec2::new(shift, 0.0));
    let row_w = galley.rows.first().map(|r| r.rect.width()).unwrap_or(0.0);
    if galley.elided {
        resp.on_hover_text(text);
    }
    (rect, row_w)
}

/// What a notebook card says under its name: the date it changed, or in the Recycling Bin how many
/// days are left before it is deleted for good.
fn card_date(app: &NoteSysApp, nb: &NotebookMeta, now_utc: chrono::DateTime<chrono::Utc>, today: chrono::NaiveDate) -> String {
    if nb.trashed && let Some(l) = crate::cloud::trash::label(&app.library, nb.id, now_utc) {
        return l;
    }
    friendly_date_on(nb.modified_at, today)
}

/// "Today at 01:10", "Yesterday at 22:04", otherwise "21 Nov 2026".
pub(super) fn friendly_date(t: chrono::DateTime<chrono::Utc>) -> String {
    friendly_date_on(t, chrono::Local::now().date_naive())
}

pub(super) fn friendly_date_on(t: chrono::DateTime<chrono::Utc>, today: chrono::NaiveDate) -> String {
    let local = t.with_timezone(&chrono::Local);
    let days = (today - local.date_naive()).num_days();
    match days {
        0 => format!("Today at {}", local.format("%H:%M")),
        1 => format!("Yesterday at {}", local.format("%H:%M")),
        _ => local.format("%-d %b %Y").to_string(),
    }
}

fn draw_notebook_card(ui: &mut Ui, app: &mut NoteSysApp, nb: &NotebookMeta, card_w: f32, now_utc: chrono::DateTime<chrono::Utc>, today: chrono::NaiveDate) {
    ui.vertical(|ui| {
        ui.set_width(card_w);
        let cover_h = 172.0f32;
        let cover_w = 131.0f32;

        let (outer, resp) = ui.allocate_exact_size(Vec2::new(card_w, 176.0), Sense::click());
        // Bottom-aligned in the 166px slot so notebooks and folders share the same baseline.
        let (lift, press) = card_motion(ui, &resp);
        let card_rect = Rect::from_min_size(
            Pos2::new(outer.center().x - (cover_w + 7.0) * 0.5, outer.bottom() - cover_h - 2.0),
            Vec2::new(cover_w, cover_h),
        )
        .translate(Vec2::new(0.0, -4.0 * lift))
        .shrink(2.5 * press);
        // Soft layered shadow that deepens as the card lifts
        for (grow, dy, a) in [(8.0, 3.0, 5.0), (3.0, 1.5, 9.0)] {
            ui.painter().rect_filled(
                card_rect.expand(grow * 0.5 + 1.5 * lift).translate(Vec2::new(0.0, dy + 4.0 * lift)),
                CornerRadius::same((4.0 + grow) as u8),
                Color32::from_black_alpha((a * 0.6 + 7.0 * lift) as u8),
            );
        }

        let (primary, edge) = nb.cover.colors();
        let tint = |c: u8, k: f32| (c as f32 * k + 255.0 * (1.0 - k)) as u8;
        // Clean GoodNotes white sheet card with subtle 1px hairline border
        let has_cover = nb.cover != CoverStyle::NoCover && nb.kind == DocumentKind::Notebook && !nb.is_pdf_document;
        let card_r = if has_cover { CornerRadius { nw: 6, sw: 6, ne: 4, se: 4 } } else { CornerRadius::same(4) };
        if has_cover {
            // The page block peeking out on the right (GPUI cover geometry).
            let pg = Rect::from_min_size(Pos2::new(card_rect.left() + cover_w - 3.0, card_rect.top() + 3.0), Vec2::new(10.0, cover_h - 6.0));
            ui.painter().rect_filled(pg, CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, Color32::from_rgb(0xE4, 0xEA, 0xE4));
        }
        let card_rect = if has_cover { Rect::from_min_size(card_rect.min, Vec2::new(cover_w, cover_h)) } else { card_rect };
        ui.painter().rect_filled(card_rect, card_r, if has_cover { primary.to_egui() } else { Color32::WHITE });
        let inner = card_rect.shrink(if has_cover { 0.0 } else { 2.0 });
        if has_cover {
            // Cloth cover: a darker spine band, a soft top sheen and a ribbon, like a bound notebook.
            let spine = Rect::from_min_size(Pos2::new(card_rect.right() - 19.0, card_rect.top()), Vec2::new(7.0, card_rect.height()));
            ui.painter().rect_filled(spine, 0.0, edge.to_egui());
        } else {
        let thumb = notebook_thumbnail(ui.ctx(), app, nb);
        let morph_id = resp.id.with("thumb_morph");
        let mut morph_state = ui.ctx().data(|d| {
            d.get_temp::<super::kit_widgets::SkeletonMorphState>(morph_id)
        }).unwrap_or_else(|| super::kit_widgets::SkeletonMorphState::new(thumb.is_some()));
        morph_state.loaded = thumb.is_some();
        if let Some(tex) = thumb {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            super::kit_widgets::skeleton_morph(&mut child, &mut morph_state, inner.size(), |ui, opacity| {
                let sz = tex.size_vec2();
                let scale = (inner.width() / sz.x).min(inner.height() / sz.y);
                let img = Rect::from_center_size(inner.center(), sz * scale);
                let tint_col = Color32::from_white_alpha((opacity * 255.0).round() as u8);
                ui.painter().image(tex.id(), img, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), tint_col);
            });
        } else {
            let pending = !app.lib_thumbs.contains_key(&nb.id);
            let painter = ui.painter();
            painter.rect_filled(
                inner,
                CornerRadius::same(8),
                Color32::from_rgb(tint(primary.r, 0.22), tint(primary.g, 0.22), tint(primary.b, 0.22)),
            );
            if pending && !nb.locked {
                super::kit_widgets::paint_skeleton_shimmer(
                    painter,
                    inner,
                    8.0,
                    ui.ctx().input(|i| i.time) as f32,
                );
                ui.ctx().request_repaint();
            }
            let initial = nb.title.chars().find(|c| c.is_alphanumeric()).unwrap_or('N').to_uppercase().to_string();
            painter.text(
                inner.center(),
                egui::Align2::CENTER_CENTER,
                initial,
                egui::FontId::new(52.0, super::theme::display_family()),
                {
                    let dark = |c: u8| (c as f32 * 0.55) as u8;
                    if primary.r as u32 + primary.g as u32 + primary.b as u32 > 600 {
                        Color32::from_rgb(120, 124, 135)
                    } else {
                        Color32::from_rgb(dark(primary.r), dark(primary.g), dark(primary.b))
                    }
                },
            );
        }
        ui.ctx().data_mut(|d| d.insert_temp(morph_id, morph_state));
        }
        let painter = ui.painter();
        if lift > 0.04_f32 && !nb.locked {
            motion::light_sweep_band(
                painter,
                card_rect,
                4.0_f32,
                lift * 0.85_f32,
                Color32::from_white_alpha(if is_dark() { 26 } else { 52 }),
            );
        }
        if nb.locked {
            // Content is never shown for a locked notebook: dim the cover and draw a padlock.
            painter.rect_filled(card_rect, card_r, locked_scrim());
            super::svg_icons::paint_named(painter, Rect::from_center_size(card_rect.center(), Vec2::splat(34.0)), "lock", locked_scrim_icon());
        }
        if nb.is_pdf_document {
            let badge = Rect::from_min_size(Pos2::new(card_rect.left() + 8.0, card_rect.bottom() - 24.0), Vec2::new(36.0, 17.0));
            painter.rect_filled(badge, CornerRadius::same(4), ACCENT_DANGER);
            painter.text(badge.center(), egui::Align2::CENTER_CENTER, "PDF", egui::FontId::proportional(10.0), Color32::WHITE);
        }

        // Document type badge for Whiteboard / Text Document
        if nb.kind != DocumentKind::Notebook {
            let badge_txt = match nb.kind {
                DocumentKind::Whiteboard => "BOARD",
                DocumentKind::TextDocument => "TEXT",
                DocumentKind::Notebook => "",
            };
            let badge = Rect::from_min_size(
                Pos2::new(card_rect.left() + 8.0, card_rect.bottom() - 24.0),
                Vec2::new(46.0, 17.0),
            );
            painter.rect_filled(badge, CornerRadius::same(4), accent_color());
            painter.text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                badge_txt,
                egui::FontId::proportional(9.5),
                Color32::WHITE,
            );
        }

        // Star icon in top-right of cover (just like GoodNotes)
        let star_rect = Rect::from_min_size(
            Pos2::new(card_rect.right() - 25.0, card_rect.top() + 7.0),
            Vec2::splat(17.0),
        );
        let star_resp = ui.interact(star_rect, ui.id().with(("star_nb", nb.id)), Sense::click());
        if nb.favorite {
            paint_icon(painter, star_rect, IconKind::StarFilled, Color32::from_rgba_unmultiplied(255, 255, 255, 176));
        } else if star_resp.hovered() {
            paint_icon(painter, star_rect, IconKind::Star, Color32::from_rgba_unmultiplied(255, 255, 255, 140));
        }
        if star_resp.clicked() {
            if let Some(m) = app.library.notebooks.iter_mut().find(|x| x.id == nb.id) {
                m.favorite = !m.favorite;
            }
            app.persist_library();
        } else if resp.clicked() && !nb.trashed {
            app.open_notebook_by_id(nb.id, None);
        }

        let menu_open_id = egui::Id::new(("nbmenu_open", nb.id));
        let menu_anchor_id = egui::Id::new(("nbmenu_anchor", nb.id));
        if resp.secondary_clicked() {
            let ptr = ui.ctx().pointer_interact_pos().unwrap_or(card_rect.center());
            ui.ctx().data_mut(|d| {
                d.insert_temp(menu_anchor_id, Rect::from_center_size(ptr, Vec2::splat(4.0)));
                d.insert_temp(menu_open_id, true);
            });
        }

        ui.add_space(25.0);
        ui.vertical_centered(|ui| {
            let (trect, tw) = card_title(ui, &nb.title, card_w, 19.0, -10.0);
            // The small chevron beside the name opens the same unified item menu as right-click.
            let chev = Rect::from_center_size(Pos2::new(trect.center().x + tw * 0.5 + 12.0, trect.top() + 13.0), Vec2::splat(14.0));
            let chev_resp = ui.interact(chev.expand(6.0), ui.id().with(("nbchev", nb.id)), Sense::click());
            super::svg_icons::paint_named(ui.painter(), chev, "chevron_down", accent_color());
            if chev_resp.clicked() {
                let o = ui.ctx().data(|d| d.get_temp::<bool>(menu_open_id)).unwrap_or(false);
                ui.ctx().data_mut(|d| {
                    d.insert_temp(menu_anchor_id, chev_resp.rect);
                    d.insert_temp(menu_open_id, !o);
                });
            }
            let anchor_rect = ui.ctx().data(|d| d.get_temp::<Rect>(menu_anchor_id)).unwrap_or(chev_resp.rect);
            gpui_popover_ex(ui, menu_open_id, "nbmenu_area", (264.0, panel_top_for_cards(ui), 0.0), (anchor_rect, true), |ui, close| {
                ui.spacing_mut().item_spacing.y = 0.0;
                gpui_item_menu(ui, app, nb, Some(card_rect));
                let _ = close;
            });
            ui.label(
                RichText::new(card_date(app, nb, now_utc, today))
                    .size(12.0)
                    .color(text_muted()),
            );
            if nb.trashed {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space((card_w - 150.0).max(0.0) * 0.5);
                    if ui.add(egui::Button::new(RichText::new("Restore").size(14.0).color(accent_color())).frame(false)).clicked() {
                        restore_notebook(app, nb.id);
                    }
                    ui.add_space(10.0);
                    if ui.add(egui::Button::new(RichText::new("Delete").size(14.0).color(Color32::from_rgb(0xE5, 0x45, 0x3A))).frame(false)).clicked() {
                        request_trash_delete(
                            ui.ctx(),
                            TrashDeleteTarget::Notebook {
                                id: nb.id,
                                title: nb.title.clone(),
                                card_rect: Some(card_rect),
                                tint: primary.to_egui(),
                            },
                        );
                    }
                });
            }
        });
    });
}

fn draw_folder_card(ui: &mut Ui, app: &mut NoteSysApp, folder: &Folder, card_w: f32, today: chrono::NaiveDate) {
    ui.vertical(|ui| {
        ui.set_width(card_w);
        let (outer, resp) = ui.allocate_exact_size(Vec2::new(card_w, 176.0), Sense::click());
        let (lift, press) = card_motion(ui, &resp);
        let (folder_w, folder_h) = (150.0, 150.0);
        // Bottom-aligned to the same baseline as notebook cards.
        let folder_rect = Rect::from_min_size(
            Pos2::new(outer.center().x - folder_w * 0.5, outer.bottom() - folder_h - 2.0),
            Vec2::new(folder_w, folder_h),
        )
        .translate(Vec2::new(0.0, -4.0 * lift))
        .shrink(2.5 * press);
        // Gather up to 5 real notebooks in this folder for staggered 3D peeking cards (stack array, zero heap alloc)
        let mut peek_items = [super::folder_3d_peek::PeekCardItem::default(); super::folder_3d_peek::MAX_PEEK_CARDS];
        let mut peek_len = 0usize;
        let mut total_notes = 0usize;
        for nb in &app.library.notebooks {
            if !nb.trashed && nb.folder_id == Some(folder.id) {
                total_notes += 1;
                if peek_len < super::folder_3d_peek::MAX_PEEK_CARDS {
                    let (cover_bg, _) = nb.cover.colors();
                    peek_items[peek_len] = super::folder_3d_peek::PeekCardItem {
                        notebook_id: Some(nb.id),
                        accent: cover_bg.to_egui(),
                    };
                    peek_len += 1;
                }
            }
        }
        let art_rect = Rect::from_center_size(
            folder_rect.center(),
            Vec2::new(folder_rect.width(), folder_rect.width() * 0.82),
        );
        let peek_out = super::folder_3d_peek::paint_interactive_folder(
            ui.ctx(),
            ui.painter(),
            resp.id.with("folder_3d_peek"),
            art_rect,
            folder.color,
            resp.hovered(),
            &peek_items[..peek_len],
            total_notes,
        );

        let star_rect = Rect::from_min_size(
            Pos2::new(art_rect.right() - 28.0, art_rect.top() + art_rect.height() * 0.34 + 6.0 * peek_out.flap_open),
            Vec2::splat(17.0),
        );
        let star_resp = ui.interact(star_rect, ui.id().with(("star_f", folder.id)), Sense::click());
        paint_icon(
            ui.painter(),
            star_rect,
            if folder.favorite {
                IconKind::StarFilled
            } else {
                IconKind::Star
            },
            if folder.favorite {
                ACCENT_STAR
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 195)
            },
        );

        if star_resp.clicked() {
            if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == folder.id) {
                f.favorite = !f.favorite;
            }
            app.persist_library();
        } else if let Some(nb_id) = peek_out.clicked_notebook
            && !folder.trashed
        {
            app.open_notebook_by_id(nb_id, None);
        } else if resp.clicked() && !folder.trashed {
            app.current_folder_id = Some(folder.id);
        }

        widgets::clean_context_menu(&resp, ("lib_folder_ctx", folder.id), |ui| {
            if folder.trashed {
                if crate::ui::icons::row_for(ui, "Restore Folder").clicked() {
                    if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == folder.id) {
                        f.trashed = false;
                    }
                    app.persist_library();
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Delete Permanently").clicked() {
                    request_trash_delete(
                        ui.ctx(),
                        TrashDeleteTarget::Folder {
                            id: folder.id,
                            title: folder.name.clone(),
                        },
                    );
                    ui.close_menu();
                }
            } else {
                if crate::ui::icons::row_for(ui, "Open Folder").clicked() {
                    app.current_folder_id = Some(folder.id);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Edit Name & Color…").clicked() {
                    super::library_finder::open_edit_folder_modal(ui.ctx(), folder);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Move Folder…").clicked() {
                    super::library_finder::open_move_folder_modal(ui.ctx(), folder);
                    ui.close_menu();
                }
                if folder.parent_id.is_some() && crate::ui::icons::row_for(ui, "Move Out to Parent").clicked() {
                    super::library_finder::move_folder_out_to_parent(app, folder.id);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Export ZIP (.notesysnote)…").clicked() {
                    super::library_finder::export_folder_to_zip(ui.ctx(), app, folder.id, false);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Export ZIP (PDF)…").clicked() {
                    super::library_finder::export_folder_to_zip(ui.ctx(), app, folder.id, true);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Toggle Favorite").clicked() {
                    if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == folder.id) {
                        f.favorite = !f.favorite;
                    }
                    app.persist_library();
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Move to Trash").clicked() {
                    if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == folder.id) {
                        f.trashed = true;
                    }
                    app.persist_library();
                    ui.close_menu();
                }
            }
        });

        ui.add_space(25.0);
        ui.vertical_centered(|ui| {
            let _ = card_title(ui, &folder.name, card_w, 19.0, 0.0);
            ui.label(
                RichText::new(friendly_date_on(folder.modified_at, today))
                    .size(12.0)
                    .color(text_muted()),
            );
        });
    });
}

fn show_library_list(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    folder_idxs: &[usize],
    nb_idxs: &[usize],
    use_stress: bool,
    max_height: Option<f32>,
) {
    let total_rows = folder_idxs.len() + nb_idxs.len();
    let row_h = 56.0 + ui.spacing().item_spacing.y;
    let mut sa = ScrollArea::vertical()
        .auto_shrink([false, false])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded);
    if let Some(mh) = max_height {
        sa = sa.max_height(mh);
    }
    let today = chrono::Local::now().date_naive();
    // One 56 px row per item: mini cover or folder, title over a grey date, then menu and star.
    sa.show_rows(ui, row_h, total_rows, |ui, row_range| {
        for pos in row_range {
            if pos < folder_idxs.len() {
                let Some(f) = clone_visible_folder(app, folder_idxs[pos], use_stress) else { continue };
                draw_library_folder_row(ui, app, &f, today);
            } else {
                let Some(nb) = clone_visible_notebook(app, nb_idxs[pos - folder_idxs.len()], use_stress) else { continue };
                draw_library_notebook_row(ui, app, &nb, today);
            }
        }
    });
}

fn draw_library_folder_row(ui: &mut Ui, app: &mut NoteSysApp, f: &Folder, today: chrono::NaiveDate) {
        let h = 56.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, toolbar_hover());
        }
        let art = Rect::from_center_size(Pos2::new(rect.left() + 28.0, rect.center().y), Vec2::new(34.0, 30.0));
        paint_folder_art(ui.painter(), art, f.color);
        ui.painter().with_clip_rect(Rect::from_min_max(rect.min, Pos2::new(rect.right() - 68.0, rect.bottom()))).text(Pos2::new(rect.left() + 60.0, rect.center().y - 8.0), egui::Align2::LEFT_CENTER, &f.name, egui::FontId::new(13.5, super::theme::semibold_family()), text_primary());
        ui.painter().text(Pos2::new(rect.left() + 60.0, rect.center().y + 9.0), egui::Align2::LEFT_CENTER, friendly_date_on(f.modified_at, today), egui::FontId::proportional(11.0), text_muted());
        let chev = Rect::from_center_size(Pos2::new(rect.right() - 51.0, rect.center().y), Vec2::splat(14.0));
        paint_icon(ui.painter(), chev, IconKind::ChevronRight, text_muted());
        let star = Rect::from_center_size(Pos2::new(rect.right() - 17.0, rect.center().y), Vec2::splat(18.0));
        let sr = ui.interact(star, ui.id().with(("lst_star_f", f.id)), Sense::click());
        paint_icon(ui.painter(), star, if f.favorite { IconKind::StarFilled } else { IconKind::Star }, if f.favorite { ACCENT_STAR } else { text_muted() });
        if sr.clicked() {
            if let Some(x) = app.library.folders.iter_mut().find(|x| x.id == f.id) {
                x.favorite = !x.favorite;
            }
            app.persist_library();
        } else if resp.clicked() && !f.trashed {
            app.current_folder_id = Some(f.id);
        }
        widgets::clean_context_menu(&resp, ("lib_folder_row_ctx", f.id), |ui| {
            if f.trashed {
                if crate::ui::icons::row_for(ui, "Restore Folder").clicked() {
                    if let Some(x) = app.library.folders.iter_mut().find(|x| x.id == f.id) {
                        x.trashed = false;
                    }
                    app.persist_library();
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Delete Permanently").clicked() {
                    request_trash_delete(
                        ui.ctx(),
                        TrashDeleteTarget::Folder {
                            id: f.id,
                            title: f.name.clone(),
                        },
                    );
                    ui.close_menu();
                }
            } else {
                if crate::ui::icons::row_for(ui, "Edit Name & Color…").clicked() {
                    super::library_finder::open_edit_folder_modal(ui.ctx(), f);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Move Folder…").clicked() {
                    super::library_finder::open_move_folder_modal(ui.ctx(), f);
                    ui.close_menu();
                }
                if f.parent_id.is_some() && crate::ui::icons::row_for(ui, "Move Out to Parent").clicked() {
                    super::library_finder::move_folder_out_to_parent(app, f.id);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Export ZIP (.notesysnote)…").clicked() {
                    super::library_finder::export_folder_to_zip(ui.ctx(), app, f.id, false);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Export ZIP (PDF)…").clicked() {
                    super::library_finder::export_folder_to_zip(ui.ctx(), app, f.id, true);
                    ui.close_menu();
                }
                if crate::ui::icons::row_for(ui, "Move to Trash").clicked() {
                    if let Some(x) = app.library.folders.iter_mut().find(|x| x.id == f.id) {
                        x.trashed = true;
                    }
                    app.persist_library();
                    ui.close_menu();
                }
            }
        });
        ui.painter().hline(rect.left() + 60.0..=rect.right(), rect.bottom(), Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
}

fn draw_library_notebook_row(ui: &mut Ui, app: &mut NoteSysApp, nb: &NotebookMeta, today: chrono::NaiveDate) {
        let h = 56.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(rect, 8.0, toolbar_hover());
        }
        let art = Rect::from_center_size(Pos2::new(rect.left() + 28.0, rect.center().y), Vec2::new(28.0, 38.0));
        let has_cover = nb.cover != CoverStyle::NoCover && nb.kind == DocumentKind::Notebook && !nb.is_pdf_document;
        let (primary, edge) = nb.cover.colors();
        ui.painter().rect_filled(art, 3.0, if has_cover { primary.to_egui() } else { Color32::WHITE });
        if has_cover {
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(art.right() - 8.0, art.top()), Vec2::new(4.0, art.height())), 0.0, edge.to_egui());
        } else {
            ui.painter().rect_stroke(art, 3.0, Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
        }
        let kind = if nb.is_pdf_document { "PDF" } else { nb.kind.label() };
        ui.painter().with_clip_rect(Rect::from_min_max(rect.min, Pos2::new(rect.right() - 68.0, rect.bottom()))).text(Pos2::new(rect.left() + 60.0, rect.center().y - 8.0), egui::Align2::LEFT_CENTER, &nb.title, egui::FontId::new(13.5, super::theme::semibold_family()), text_primary());
        ui.painter().text(Pos2::new(rect.left() + 60.0, rect.center().y + 9.0), egui::Align2::LEFT_CENTER, format!("{} \u{b7} {}", friendly_date_on(nb.modified_at, today), kind), egui::FontId::proportional(11.0), text_muted());
        let star = Rect::from_center_size(Pos2::new(rect.right() - 17.0, rect.center().y), Vec2::splat(18.0));
        let sr = ui.interact(star, ui.id().with(("lst_star", nb.id)), Sense::click());
        paint_icon(ui.painter(), star, if nb.favorite { IconKind::StarFilled } else { IconKind::Star }, if nb.favorite { ACCENT_STAR } else { text_muted() });
        let chev = Rect::from_center_size(Pos2::new(rect.right() - 51.0, rect.center().y), Vec2::splat(18.0));
        let cr = ui.interact(chev, ui.id().with(("lst_menu", nb.id)), Sense::click());
        paint_icon(ui.painter(), chev, IconKind::ChevronDown, text_muted());
        let menu_open_id = egui::Id::new(("nbmenu_open_list", nb.id));
        let menu_anchor_id = egui::Id::new(("nbmenu_anchor_list", nb.id));
        if cr.clicked() {
            let o = ui.ctx().data(|d| d.get_temp::<bool>(menu_open_id)).unwrap_or(false);
            ui.ctx().data_mut(|d| {
                d.insert_temp(menu_anchor_id, cr.rect);
                d.insert_temp(menu_open_id, !o);
            });
        }
        if resp.secondary_clicked() {
            let ptr = ui.ctx().pointer_interact_pos().unwrap_or(rect.center());
            ui.ctx().data_mut(|d| {
                d.insert_temp(menu_anchor_id, Rect::from_center_size(ptr, Vec2::splat(4.0)));
                d.insert_temp(menu_open_id, true);
            });
        }
        let anchor_rect = ui.ctx().data(|d| d.get_temp::<Rect>(menu_anchor_id)).unwrap_or(cr.rect);
        gpui_popover_ex(ui, menu_open_id, "nbmenu_area", (264.0, panel_top_for_cards(ui), 0.0), (anchor_rect, true), |ui, close| {
            ui.spacing_mut().item_spacing.y = 0.0;
            gpui_item_menu(ui, app, nb, None);
            let _ = close;
        });
        if sr.clicked() {
            if let Some(x) = app.library.notebooks.iter_mut().find(|x| x.id == nb.id) {
                x.favorite = !x.favorite;
            }
            app.persist_library();
        } else if resp.clicked() && !cr.clicked() && !nb.trashed {
            app.open_notebook_by_id(nb.id, None);
        }
        ui.painter().hline(rect.left() + 60.0..=rect.right(), rect.bottom(), Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
}

/// Copy a notebook (refused for a locked one: the copy would be written without the lock).
fn duplicate_notebook(app: &mut NoteSysApp, nb: &NotebookMeta) {
            let src = notebook_archive_path(nb.id);
            if nb.locked {
                // A copy would be written without the lock: make the user remove the password first.
                app.notify("Remove the password before duplicating a locked notebook.");
            } else if let Ok((mut notebook, assets)) = crate::model::archive::load_notes_archive(&src) {
                notebook.id = Uuid::new_v4();
                notebook.title = format!("Copy of {}", notebook.title);
                notebook.touch();
                let dst = notebook_archive_path(notebook.id);
                let _ = crate::model::archive::save_notes_archive(&dst, &notebook, &assets);
                let size_bytes = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
                let mut meta = crate::model::archive::build_notebook_meta(&notebook, size_bytes);
                meta.workspace = nb.workspace.clone();
                app.library.notebooks.push(meta);
                app.persist_library();
            }
}

/// Switch a notebook between Notebook and Whiteboard, in the library, on disk and in open tabs.
fn convert_notebook(app: &mut NoteSysApp, id: Uuid, target_kind: DocumentKind) {
                if let Some(x) = app.library.notebooks.iter_mut().find(|x| x.id == id) {
                    x.kind = target_kind;
                }
                let path = notebook_archive_path(id);
                if let Ok((mut notebook, assets)) = crate::model::archive::load_notes_archive(&path) {
                    notebook.kind = target_kind;
                    let _ = crate::model::archive::save_notes_archive(&path, &notebook, &assets);
                }
                for d in &mut app.open_docs {
                    if d.notebook.id == id {
                        d.notebook.kind = target_kind;
                    }
                }
                app.persist_library();
}

/// A row of small colour dots for the cover presets (right-to-left layout aware), plus a custom colour.
fn cover_dots(ui: &mut Ui, cover: &mut CoverStyle) {
    for style in CoverStyle::ALL.into_iter().rev() {
        let (c, _) = style.colors();
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
        ui.painter().circle_filled(r.center(), 10.0, c.to_egui());
        ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.0_f32, Color32::from_black_alpha(40)));
        if *cover == style {
            ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(2.0_f32, accent_color()));
        }
        if resp.on_hover_text(style.label()).clicked() {
            *cover = style;
        }
    }
}

/// Switch a notebook's cover in the library, on disk and in any open tab.
fn set_notebook_cover(app: &mut NoteSysApp, id: Uuid, cover: CoverStyle) {
    if let Some(m) = app.library.notebooks.iter_mut().find(|x| x.id == id) {
        m.cover = cover;
        if m.locked {
            // The file is encrypted: only the card changes until it is next saved while unlocked.
        }
    }
    for d in &mut app.open_docs {
        if d.notebook.id == id {
            d.notebook.cover = cover;
            d.dirty = true;
        }
    }
    let path = notebook_archive_path(id);
    if !crate::model::lock::is_locked_file(&path)
        && let Ok((mut nb, assets)) = crate::model::archive::load_notes_archive(&path) {
            nb.cover = cover;
            let _ = crate::model::archive::save_notes_archive(&path, &nb, &assets);
        }
    app.persist_library();
}

/// The "Change Cover" sheet opened from a card's menu.
pub(super) fn show_cover_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let key = egui::Id::new("cover_edit_target");
    let Some((id, mut cover)) = ctx.data(|d| d.get_temp::<(Uuid, CoverStyle)>(key)) else { return };
    let mut apply = false;
    let out = super::widgets::sheet(ctx, "cover_sheet", "Notebook Color", "Done", 520.0, 420.0, |ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 190.0), Sense::hover());
        let (c, edge) = cover.colors();
        let body = Rect::from_center_size(rect.center(), Vec2::new(118.0, 160.0));
        ui.painter().rect_filled(body, CornerRadius { nw: 6, sw: 6, ne: 4, se: 4 }, c.to_egui());
        ui.painter().rect_filled(Rect::from_min_size(Pos2::new(body.right() - 19.0, body.top()), Vec2::new(7.0, body.height())), 0.0, edge.to_egui());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
            for style in CoverStyle::ALL {
                let (c, _) = style.colors();
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                ui.painter().circle_filled(r.center(), 16.0, c.to_egui());
                ui.painter().circle_stroke(r.center(), 16.0, Stroke::new(1.0_f32, Color32::from_black_alpha(40)));
                if cover == style {
                    ui.painter().circle_stroke(r.center(), 19.0, Stroke::new(2.5_f32, accent_color()));
                }
                if resp.on_hover_text(style.label()).clicked() {
                    cover = style;
                }
            }
        });
        let (mut bg, mut accent) = cover.colors();
        if super::preview::color_pair(ui, "Background", &mut bg, "Spine", &mut accent) {
            cover = CoverStyle::Custom { background: bg, accent };
        }
    });
    apply |= out.done;
    ctx.data_mut(|d| d.insert_temp(key, (id, cover)));
    if apply {
        set_notebook_cover(app, id, cover);
    }
    if out.done || out.cancel {
        ctx.data_mut(|d| d.remove::<(Uuid, CoverStyle)>(key));
    }
}

/// Take a notebook out of the Recycling Bin.
fn restore_notebook(app: &mut NoteSysApp, id: Uuid) {
    if let Some(x) = app.library.notebooks.iter_mut().find(|x| x.id == id) {
        x.trashed = false;
    }
    app.persist_library();
}

/// Delete a notebook's file and library entry for good.
fn remove_all_local_notebook_files(id: Uuid) {
    let dir = crate::model::archive::app_data_dir().join("notebooks");
    for ext in [crate::model::archive::NATIVE_EXT, "notes", "pdf", "tmp"] {
        let p = dir.join(format!("{id}.{ext}"));
        let _ = crate::model::recovery::clear(&p);
        let _ = std::fs::remove_file(&p);
    }
    let archive = notebook_archive_path(id);
    let _ = crate::model::recovery::clear(&archive);
    let _ = std::fs::remove_file(&archive);
}

fn delete_notebook_forever(app: &mut NoteSysApp, id: Uuid) {
    let title = app
        .library
        .notebooks
        .iter()
        .find(|n| n.id == id)
        .map(|n| n.title.clone())
        .unwrap_or_else(|| id.to_string());
    // Delete local files entirely; keep remote cloud copy untouched when synced to cloud.
    app.cloud.local.forget_notebook(id);
    app.cloud.save_local();
    remove_all_local_notebook_files(id);
    app.library.notebooks.retain(|x| x.id != id);
    app.open_docs.retain(|d| d.notebook.id != id);
    app.active_tab = app.active_tab.min(app.open_docs.len().saturating_sub(1));
    app.persist_library();
    log_info!("library", "Deleted document permanently from local storage: \"{title}\" ({id})");
}

#[derive(Clone, Debug)]
enum TrashDeleteTarget {
    Notebook {
        id: Uuid,
        title: String,
        card_rect: Option<Rect>,
        tint: Color32,
    },
    Folder {
        id: Uuid,
        title: String,
    },
}

fn request_trash_delete(ctx: &egui::Context, target: TrashDeleteTarget) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("trash_confirm_delete_target"), target));
}

fn show_trash_confirm_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let key = egui::Id::new("trash_confirm_delete_target");
    let Some(target) = ctx.data(|d| d.get_temp::<TrashDeleteTarget>(key)) else {
        return;
    };
    let (title_text, kind_label) = match &target {
        TrashDeleteTarget::Notebook { title, .. } => (title.as_str(), "notebook"),
        TrashDeleteTarget::Folder { title, .. } => (title.as_str(), "folder"),
    };
    let dark = super::theme::is_dark();
    let mut close = false;
    let mut confirmed = false;

    super::surfaces::paint_modal_backdrop_blur(ctx, egui::Id::new("trash_slide_delete_modal"), dark);
    let modal = egui::Modal::new(egui::Id::new("trash_slide_delete_modal"))
        .frame(Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(if dark { 84 } else { 36 }))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(20), |ui| {
                ui.set_width(340.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new("Delete Permanently")
                            .size(FONT_SHEET_TITLE)
                            .family(semibold_family())
                            .color(text_primary()),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "This {kind_label} (\u{201c}{title_text}\u{201d}) will be permanently removed and cannot be recovered."
                        ))
                        .size(FONT_SUBTITLE)
                        .color(text_muted()),
                    );
                    ui.add_space(16.0);
                    let hold_id = egui::Id::new("trash_permanent_hold_delete");
                    let mut hold_state = ui.ctx().data(|d| d.get_temp::<super::kit_widgets::HoldState>(hold_id)).unwrap_or_default();
                    confirmed = super::kit_widgets::hold_to_delete(
                        ui,
                        &mut hold_state,
                        "Hold to permanently delete",
                        0.9,
                    );
                    ui.ctx().data_mut(|d| d.insert_temp(hold_id, hold_state));
                });
            });
        });

    if modal.should_close() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }

    if confirmed {
        match target {
            TrashDeleteTarget::Notebook { id, title, card_rect, tint } => {
                if let Some(rect) = card_rect {
                    super::motion_components::trigger_dust_delete(ctx, rect, tint);
                }
                delete_notebook_forever(app, id);
                app.notify(format!("Permanently deleted \u{201c}{title}\u{201d}"));
            }
            TrashDeleteTarget::Folder { id, title } => {
                app.library.folders.retain(|x| x.id != id);
                app.persist_library();
                app.notify(format!("Permanently deleted \u{201c}{title}\u{201d}"));
            }
        }
        ctx.data_mut(|d| {
            d.remove::<TrashDeleteTarget>(key);
        });
        super::kokonut_suite::reset_slide_to_confirm(ctx, egui::Id::new("trash_permanent_delete_slider"));
    } else if close {
        ctx.data_mut(|d| {
            d.remove::<TrashDeleteTarget>(key);
        });
        super::kokonut_suite::reset_slide_to_confirm(ctx, egui::Id::new("trash_permanent_delete_slider"));
    }
}

/// Unified item menu opened from either the card chevron or right-click context menu.
fn gpui_item_menu(ui: &mut Ui, app: &mut NoteSysApp, nb: &NotebookMeta, card_rect: Option<Rect>) {
    ui.set_min_width(264.0);
    super::widgets::menu_title(ui, &nb.title);
    let tint = nb.cover.colors().0.to_egui();
    if nb.trashed {
        if super::widgets::cmd_row_svg(ui, "undo", "Restore", false).clicked() {
            restore_notebook(app, nb.id);
            ui.close_menu();
        }
        if super::widgets::cmd_row_svg(ui, "trash", "Delete Permanently", true).clicked() {
            request_trash_delete(
                ui.ctx(),
                TrashDeleteTarget::Notebook {
                    id: nb.id,
                    title: nb.title.clone(),
                    card_rect,
                    tint,
                },
            );
            ui.close_menu();
        }
        return;
    }
    if super::widgets::cmd_row_svg(ui, "notebook", "Open", false).clicked() {
        app.open_notebook_by_id(nb.id, None);
        ui.close_menu();
    }
    if super::widgets::cmd_row_svg(ui, "text_box", "Rename", false).clicked() {
        app.rename_target = Some((nb.id, false, nb.title.clone()));
        ui.close_menu();
    }
    if super::widgets::cmd_row_svg(ui, "copy", "Duplicate", false).clicked() {
        duplicate_notebook(app, nb);
        ui.close_menu();
    }
    if super::widgets::cmd_row_svg(ui, "move", "Move to Folder…", false).clicked() {
        app.move_target = Some((nb.id, nb.folder_id));
        ui.close_menu();
    }
    if nb.folder_id.is_some() && super::widgets::cmd_row_svg(ui, "folder", "Move Out of Folder", false).clicked() {
        super::library_finder::move_notebook_out_to_parent(app, nb.id);
        ui.close_menu();
    }
    if super::widgets::cmd_row_svg(ui, "star", if nb.favorite { "Unfavorite" } else { "Favorite" }, false).clicked() {
        if let Some(x) = app.library.notebooks.iter_mut().find(|x| x.id == nb.id) {
            x.favorite = !x.favorite;
        }
        app.persist_library();
        ui.close_menu();
    }
    if nb.kind == DocumentKind::Notebook && !nb.is_pdf_document && super::widgets::cmd_row_svg(ui, "template", "Change Color", false).clicked() {
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("cover_edit_target"), (nb.id, nb.cover)));
        ui.close_menu();
    }
    if nb.kind != DocumentKind::TextDocument && !nb.is_pdf_document {
        let target = if nb.kind == DocumentKind::Whiteboard { DocumentKind::Notebook } else { DocumentKind::Whiteboard };
        let label = if target == DocumentKind::Whiteboard { "Convert to Whiteboard" } else { "Convert to Notebook" };
        if super::widgets::cmd_row_svg(ui, "whiteboard", label, false).clicked() {
            convert_notebook(app, nb.id, target);
            ui.close_menu();
        }
    }
    if super::widgets::cmd_row_svg(ui, "export", "Export…", false).clicked() {
        app.open_notebook_by_id(nb.id, None);
        if app.active_doc().is_some_and(|doc| doc.notebook.id == nb.id) {
            app.export_sheet = Some(Default::default());
            app.screen = AppScreen::Library;
        } else if app.notebook_opener.pending_notebook_id() == Some(nb.id) {
            // Large notebooks open in the background: show the sheet when it has loaded.
            app.export_after_open = Some(nb.id);
        }
        ui.close_menu();
    }
    cloud_menu_rows(ui, app, nb);
    if !nb.locked {
        if super::widgets::cmd_row_svg(ui, "lock", "Add Lock", false).clicked() {
            app.lock_prompt = Some(LockPrompt::new(nb.id, LockMode::Set));
            ui.close_menu();
        }
    } else {
        if super::widgets::cmd_row_svg(ui, "lock", "Change Password…", false).clicked() {
            app.lock_prompt = Some(LockPrompt::new(nb.id, LockMode::Change));
            ui.close_menu();
        }
        if super::widgets::cmd_row_svg(ui, "lock_open", "Remove Lock", false).clicked() {
            app.lock_prompt = Some(LockPrompt::new(nb.id, LockMode::Remove));
            ui.close_menu();
        }
        if super::widgets::cmd_row_svg(ui, "lock", "Lock Now", false).clicked() {
            let path = notebook_archive_path(nb.id);
            app.open_docs.retain(|d| d.notebook.id != nb.id);
            app.active_tab = app.active_tab.min(app.open_docs.len().saturating_sub(1));
            crate::model::lock::forget_key(&path);
            ui.close_menu();
        }
    }
    if super::widgets::cmd_row_svg(ui, "trash", "Move to Trash", true).clicked() {
        if let Some(rect) = card_rect {
            super::motion_components::trigger_dust_delete(ui.ctx(), rect, tint);
        }
        if let Some(x) = app.library.notebooks.iter_mut().find(|x| x.id == nb.id) {
            x.trashed = true;
        }
        app.persist_library();
        app.notify(format!("Moved \u{201c}{}\u{201d} to Trash", nb.title));
        ui.close_menu();
    }
}

/// Pin, sync and share rows of a notebook's menu.
fn cloud_menu_rows(ui: &mut Ui, app: &mut NoteSysApp, nb: &NotebookMeta) {
    use crate::cloud::manager::{Item, Kind};
    let pinned = app.cloud.local.is_pinned(nb.id);
    if super::widgets::cmd_row_svg(ui, "star", if pinned { "Unpin" } else { "Pin" }, false).clicked() {
        app.cloud.local.toggle_pin(nb.id);
        app.cloud.save_local();
    }
    let kinds: Vec<Kind> = Kind::ALL.into_iter().filter(|k| app.cloud.is_connected(*k)).collect();
    if kinds.is_empty() {
        return;
    }
    let item = Item { id: nb.id, title: nb.title.clone(), path: notebook_archive_path(nb.id) };
    if super::widgets::cmd_row_svg(ui, "cloud", "Sync Now", false).clicked() {
        super::cloud_page::start_sync(app, &kinds, vec![item.clone()]);
        app.notify("Syncing\u{2026}");
    }
    if let Some(k) = kinds.iter().copied().find(|k| *k != Kind::ICloud)
        && super::widgets::cmd_row_svg(ui, "share", "Copy Share Link", false).clicked()
    {
        super::cloud_page::start_sync(app, &[], vec![item.clone()]);
        app.cloud.share_link(k, &item);
        app.notify("Making a link\u{2026}");
    }
}

#[allow(dead_code)]
pub(super) fn notebook_context_menu(ui: &mut Ui, app: &mut NoteSysApp, nb: &NotebookMeta) {
    gpui_item_menu(ui, app, nb, None);
}

/// Worst realistic library: long and unbreakable names, one-letter, emoji-only, CJK, RTL, file-name
/// shapes, plus enough items to show the unvirtualised-grid cost. Never saved.
#[cfg(debug_assertions)]
fn stress_fixture_cached() -> &'static (Vec<Folder>, Vec<NotebookMeta>) {
    static CACHE: std::sync::OnceLock<(Vec<Folder>, Vec<NotebookMeta>)> = std::sync::OnceLock::new();
    CACHE.get_or_init(stress_fixture)
}

#[cfg(debug_assertions)]
fn stress_fixture() -> (Vec<Folder>, Vec<NotebookMeta>) {
    use crate::model::document::{CoverStyle, DocumentKind, PaperSize, PaperTemplate, PaperTheme};
    let names = [
        "Aleksandra Wi\u{15b}niewska-Kowalczyk \u{2014} Quarterly Strategy Review & Roadmap Planning Offsite Notes (FINAL v12)",
        "Jo",
        "\u{65e5}\u{672c}\u{8a9e}\u{306e}\u{30ce}\u{30fc}\u{30c8} \u{2014} \u{6570}\u{5b66}\u{3068}\u{7269}\u{7406} \u{1f9ea}\u{2728}",
        "\u{1f3a8}",
        "Q3-report-final-FINAL-v12-reallyfinal-2026-11-20.pdf",
        "A",
        "\u{645}\u{644}\u{627}\u{62d}\u{638}\u{627}\u{62a} \u{627}\u{644}\u{627}\u{62c}\u{62a}\u{645}\u{627}\u{639} \u{627}\u{644}\u{623}\u{633}\u{628}\u{648}\u{639}\u{64a}",
        "Supercalifragilisticexpialidocious_Supercalifragilisticexpialidocious_notes",
        "1 note",
    ];
    let now = chrono::Utc::now();
    let folders: Vec<Folder> = names.iter().take(4).map(|n| Folder::new(*n, None)).collect();
    let mut notebooks = Vec::new();
    for i in 0..220usize {
        let title = if i < names.len() { names[i].to_string() } else { format!("Lecture {} \u{2014} week {}", i, i % 13) };
        notebooks.push(NotebookMeta {
            id: uuid::Uuid::new_v4(),
            title,
            kind: [DocumentKind::Notebook, DocumentKind::TextDocument, DocumentKind::Whiteboard][i % 3],
            workspace: "Personal".into(),
            folder_id: None,
            cover: CoverStyle::ALL[i % CoverStyle::ALL.len()],
            default_size: PaperSize::A4,
            default_template: PaperTemplate::RuledNarrow,
            default_theme: PaperTheme::White,
            page_count: if i == 5 { 1 } else { 1 + i % 480 },
            bookmarked_pages: Vec::new(),
            favorite: i.is_multiple_of(7),
            trashed: false,
            is_pdf_document: i.is_multiple_of(5),
            created_at: now,
            modified_at: now,
            file_size_bytes: 0,
            tags: Vec::new(),
            search_corpus: String::new(),
            pos: None,
            locked: i % 17 == 3,
        });
    }
    (folders, notebooks)
}

pub(super) fn empty_trash(app: &mut NoteSysApp) {
    let to_delete: Vec<(Uuid, String)> = app
        .library
        .notebooks
        .iter()
        .filter(|n| n.trashed)
        .map(|n| (n.id, n.title.clone()))
        .collect();
    let count = to_delete.len();
    let deleted_ids: std::collections::HashSet<Uuid> = to_delete.iter().map(|(id, _)| *id).collect();
    for (id, title) in to_delete {
        app.cloud.local.forget_notebook(id);
        remove_all_local_notebook_files(id);
        log_info!("library", "Permanently deleted trashed document from local storage: \"{title}\" ({id})");
    }
    app.cloud.save_local();
    app.library.notebooks.retain(|n| !n.trashed);
    app.library.folders.retain(|f| !f.trashed);
    app.open_docs.retain(|d| !deleted_ids.contains(&d.notebook.id));
    app.active_tab = app.active_tab.min(app.open_docs.len().saturating_sub(1));
    app.persist_library();
    log_info!("library", "Emptied Recycling Bin permanently ({count} document(s))");
    app.notify(format!("Emptied Recycling Bin ({count} document(s) permanently deleted)"));
}

pub(super) fn build_folder_breadcrumbs(folders: &[Folder], current: Option<Uuid>) -> Vec<(Uuid, String)> {
    let mut chain = Vec::new();
    let mut cursor = current;
    let mut guard = 0;
    while let Some(id) = cursor {
        guard += 1;
        if guard > 32 {
            break;
        }
        if let Some(f) = folders.iter().find(|x| x.id == id) {
            chain.push((f.id, f.name.clone()));
            cursor = f.parent_id;
        } else {
            break;
        }
    }
    chain.reverse();
    chain
}

pub(super) fn show_library_settings_drawer(ctx: &egui::Context, app: &mut NoteSysApp) {
    egui::SidePanel::right("library_settings_drawer")
        .exact_width(300.0)
        .frame(Frame::new().fill(bg_panel()).inner_margin(Margin::same(16)))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Settings & Workspaces").size(16.0).strong().color(text_primary()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if crate::ui::icons::dark_icon_button(ui, crate::ui::icons::IconKind::Close, false, "Close", 32.0).clicked() {
                        app.right_drawer = RightDrawer::None;
                    }
                });
            });
            ui.separator();
            ui.add_space(8.0);

            ui.label(RichText::new("INPUT & PALM REJECTION").size(11.0).color(text_muted()));
            widgets::toggle(ui, &mut app.tools.strict_palm_rejection, "Strict Palm Rejection (Stylus-only draw)");
            ui.label(
                RichText::new("When enabled the stylus (and mouse) draw; finger touch only pans and pinch-zooms. Turn off to draw with a finger.")
                    .size(11.0)
                    .color(text_muted()),
            );
            egui::ComboBox::from_label("Ink smoothing")
                .selected_text(app.tools.ink_smoothing.label())
                .show_ui(ui, |ui| {
                    for l in crate::engine::smoothing::SmoothLevel::ALL {
                        ui.selectable_value(&mut app.tools.ink_smoothing, l, l.label());
                    }
                });
            #[cfg(debug_assertions)]
            widgets::toggle(ui, &mut app.lib_stress, "Dev: worst-case library data (break-ui)");
            widgets::toggle(ui, &mut app.tools.reduce_motion, "Reduce motion & transparency (fades only, solid surfaces)");
            // Interface size is managed centrally in Settings -> Appearance.
            widgets::toggle(ui, &mut app.tools.pressure_enabled, "Pressure sensitivity");
            egui::ComboBox::from_label("Pressure curve")
                .selected_text(app.tools.pressure_curve.label())
                .show_ui(ui, |ui| {
                    for c in crate::engine::input::PressureCurve::ALL {
                        ui.selectable_value(&mut app.tools.pressure_curve, c, c.label());
                    }
                });
            ui.add(
                widgets::LiquidSlider::new(&mut app.tools.palm_window_s, 0.0..=1.5)
                    .text("Palm window (s)")
                    .fixed_decimals(2),
            );
            widgets::toggle(ui, &mut app.tools.tap_gestures, "Two-finger tap = undo, three-finger tap = redo");
            ui.add_space(10.0);

            ui.label(RichText::new("GESTURES & SHAPE SNAPPING").size(11.0).color(text_muted()));
            widgets::toggle(ui, &mut app.tools.draw_and_hold, "Draw & Hold to Snap Shapes");
            widgets::toggle(ui, &mut app.tools.circle_to_lasso, "Circle-to-Lasso");
            ui.horizontal(|ui| {
                ui.label("Hold Snap Delay (ms):");
                ui.add(widgets::LiquidSlider::new(&mut app.tools.hold_snap_ms, 200..=800));
            });

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("BACKUP").size(11.0).color(text_muted()));
            ui.horizontal(|ui| {
                if crate::ui::icons::row_for(ui, "Back up library...").on_hover_text("One ZIP with every notebook and folder").clicked() {
                    app.backup_library_dialog();
                }
                if crate::ui::icons::row_for(ui, "Restore...").clicked() {
                    app.restore_library_dialog();
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new("WORKSPACES").size(11.0).color(text_muted()));
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut app.new_workspace_name)
                        .hint_text("New workspace name")
                        .desired_width(170.0),
                );
                if ui.button("Add").clicked() {
                    let name = app.new_workspace_name.trim().to_string();
                    if !name.is_empty() && !app.library.workspaces.contains(&name) {
                        app.library.workspaces.push(name);
                        app.new_workspace_name.clear();
                        app.persist_library();
                    }
                }
            });

            ui.add_space(14.0);
            ui.separator();
            ui.add_space(8.0);
            ui.label(RichText::new("ABOUT NOTESYS").size(11.0).color(text_muted()));
            ui.label(RichText::new(crate::brand::APP_DISPLAY_TITLE).size(12.5));
            ui.label(
                RichText::new("100% local & private. Vector .notes ZIP archives, Vector PDF export, WASAPI audio-synced ink, on-device Math Assist.")
                    .size(11.5)
                    .color(text_secondary()),
            );
        });
}

pub(super) fn show_new_folder_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.new_folder_dialog_open {
        return;
    }
    // GoodNotes' folder palette: three rows of swatches.
    const FOLDER_COLORS: [[u8; 3]; 15] = [
        [56, 182, 230], [22, 125, 197], [52, 120, 246], [88, 86, 214], [175, 82, 222],
        [255, 45, 146], [235, 87, 87], [255, 149, 0], [255, 204, 0], [140, 198, 63],
        [52, 199, 89], [0, 199, 190], [142, 142, 147], [99, 99, 102], [28, 28, 30],
    ];
    let mut focus_field = false;
    let out = super::widgets::sheet(ctx, "new_folder_sheet", "New Folder", "Done", 420.0, 520.0, |ui| {
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(110.0, 92.0), Sense::hover());
            super::icons::paint_folder_art(ui.painter(), rect, app.new_folder_color);
            ui.add_space(8.0);
            let te = ui.add(egui::TextEdit::singleline(&mut app.new_folder_name).hint_text("Untitled").desired_width(260.0).horizontal_align(Align::Center));
            focus_field = !te.has_focus();
        });
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(14.0, 12.0);
            ui.add_space(24.0);
            for c in FOLDER_COLORS {
                let (r, sw) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                ui.painter().circle_filled(r.center(), 10.0, super::folder_3d_peek::srgb_opaque(c));
                if app.new_folder_color == c {
                    ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(2.0_f32, accent_color()));
                }
                if sw.clicked() {
                    app.new_folder_color = c;
                }
            }
        });
    });
    let _ = focus_field;
    if out.done || ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
        let name = app.new_folder_name.clone();
        app.create_folder(name);
        app.new_folder_dialog_open = false;
    } else if out.cancel {
        app.new_folder_dialog_open = false;
    }
}

pub(super) fn show_lock_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(mut st) = app.lock_prompt.clone() else {
        return;
    };
    let title = app.library.notebooks.iter().find(|m| m.id == st.id).map(|m| m.title.clone()).unwrap_or_default();
    let master_set = app.master.is_set();
    // First lock ever: the same sheet creates the master password (Password, Repeat, Hint).
    let creating = matches!(st.mode, LockMode::Set) && !master_set;
    let changing = matches!(st.mode, LockMode::Change);
    let (heading, done_label) = match st.mode {
        LockMode::Unlock { .. } => ("Unlock Notebook", "Unlock"),
        LockMode::Set if creating => ("Password Protection", "Continue"),
        LockMode::Set => ("Add Lock", "Lock"),
        LockMode::Remove => ("Remove Lock", "Confirm"),
        LockMode::Change => ("Change Password", "Change"),
    };
    let err_gen_id = egui::Id::new("lock_err_gen");
    let prev_err_id = egui::Id::new("lock_prev_err");
    let prev_err: String = ctx.data(|d| d.get_temp(prev_err_id)).unwrap_or_default();
    let mut err_gen: u64 = ctx.data(|d| d.get_temp(err_gen_id)).unwrap_or(0);
    if !st.error.is_empty() && st.error != prev_err {
        err_gen = err_gen.wrapping_add(1).max(1);
        ctx.data_mut(|d| {
            d.insert_temp(err_gen_id, err_gen);
            d.insert_temp(prev_err_id, st.error.clone());
        });
    } else if st.error.is_empty() && !prev_err.is_empty() {
        ctx.data_mut(|d| d.insert_temp(prev_err_id, String::new()));
    }
    let shake_dx = if !st.error.is_empty() {
        super::motion::shake_offset(ctx, egui::Id::new("lock_sheet_shake"), err_gen)
    } else {
        0.0
    };
    let mut submit = false;
    let out = super::widgets::sheet(ctx, "lock_sheet", heading, done_label, 380.0, 400.0, |ui| {
        if shake_dx.abs() > 0.05 {
            ui.add_space(0.0);
            ui.horizontal(|ui| {
                if shake_dx > 0.0 {
                    ui.add_space(shake_dx);
                }
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&title).color(text_primary()).strong());
                    ui.add_space(6.0);
                    let mut focus = true;
                    let show_pw_id = egui::Id::new("lock_prompt_show_pw");
                    let mut show_pw = ctx.data(|d| d.get_temp::<bool>(show_pw_id)).unwrap_or(false);
                    let mut field = |ui: &mut Ui, label: &str, buf: &mut String, password: bool| {
                        ui.label(label);
                        ui.horizontal(|ui| {
                            let w = ((ui.available_width() - shake_dx.abs()) - if password { 32.0 } else { 0.0 }).max(150.0);
                            let te = ui.add(egui::TextEdit::singleline(buf).password(password && !show_pw).desired_width(w));
                            if focus {
                                te.request_focus();
                                focus = false;
                            }
                            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                submit = true;
                            }
                            if password {
                                let (btn_r, btn_resp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                                super::morph_icons::paint_morph_icon(
                                    ui,
                                    btn_r,
                                    show_pw_id,
                                    "eye",
                                    "read-only",
                                    show_pw,
                                    text_secondary(),
                                    notesys_design_system::morph_icon::SpringPreset::SNAPPY,
                                );
                                if btn_resp.on_hover_text(if show_pw { "Hide password" } else { "Show password" }).clicked() {
                                    show_pw = !show_pw;
                                    ctx.data_mut(|d| d.insert_temp(show_pw_id, show_pw));
                                }
                            }
                        });
                        ui.add_space(4.0);
                    };
                    if creating {
                        ui.label(egui::RichText::new("Lock your documents").size(15.0).strong());
                        ui.label(egui::RichText::new("This password protects every document you lock. If you forget it, locked documents cannot be recovered.").size(11.5).color(text_secondary()));
                        ui.add_space(6.0);
                    }
                    if changing {
                        field(ui, "Current password", &mut st.old, true);
                        field(ui, "New password", &mut st.pw, true);
                        field(ui, "Repeat password", &mut st.pw2, true);
                        field(ui, "Password hint (optional)", &mut st.hint, false);
                    } else if creating {
                        field(ui, "Password", &mut st.pw, true);
                        field(ui, "Repeat password", &mut st.pw2, true);
                        field(ui, "Password hint (shown after 3 failed attempts, optional)", &mut st.hint, false);
                    } else {
                        let label = if matches!(st.mode, LockMode::Unlock { .. }) { "Enter your password" } else { "Password" };
                        field(ui, label, &mut st.pw, true);
                        if let Some(h) = app.master.hint_if_due() {
                            ui.label(egui::RichText::new(format!("Hint: {h}")).size(12.0).color(text_secondary()));
                        }
                    }
                    if !st.error.is_empty() {
                        ui.add_space(4.0);
                        ui.colored_label(ACCENT_DANGER, &st.error);
                        for (sr, sdx) in super::motion::glitch_slices(ctx, egui::Id::new("lock_glitch"), err_gen, ui.max_rect()) {
                            ui.painter().rect_filled(sr.translate(egui::vec2(sdx, 0.0_f32)), 0.0_f32, ACCENT_DANGER.gamma_multiply(0.14_f32));
                        }
                    }
                });
            });
            return;
        }
        ui.label(egui::RichText::new(&title).color(text_primary()).strong());
        ui.add_space(6.0);
        let mut focus = true;
        let show_pw_id = egui::Id::new("lock_prompt_show_pw_inline");
        let mut show_pw = ctx.data(|d| d.get_temp::<bool>(show_pw_id)).unwrap_or(false);
        let mut field = |ui: &mut Ui, label: &str, buf: &mut String, password: bool| {
            ui.label(label);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - if password { 32.0 } else { 0.0 }).max(150.0);
                let te = ui.add(egui::TextEdit::singleline(buf).password(password && !show_pw).desired_width(w));
                if focus {
                    te.request_focus();
                    focus = false;
                }
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                if password {
                    let (btn_r, btn_resp) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                    super::morph_icons::paint_morph_icon(
                        ui,
                        btn_r,
                        show_pw_id,
                        "eye",
                        "read-only",
                        show_pw,
                        text_secondary(),
                        notesys_design_system::morph_icon::SpringPreset::SNAPPY,
                    );
                    if btn_resp.on_hover_text(if show_pw { "Hide password" } else { "Show password" }).clicked() {
                        show_pw = !show_pw;
                        ctx.data_mut(|d| d.insert_temp(show_pw_id, show_pw));
                    }
                }
            });
            ui.add_space(4.0);
        };
        if creating {
            ui.label(egui::RichText::new("Lock your documents").size(15.0).strong());
            ui.label(egui::RichText::new("This password protects every document you lock. If you forget it, locked documents cannot be recovered.").size(11.5).color(text_secondary()));
            ui.add_space(6.0);
        }
        if changing {
            field(ui, "Current password", &mut st.old, true);
            field(ui, "New password", &mut st.pw, true);
            field(ui, "Repeat password", &mut st.pw2, true);
            field(ui, "Password hint (optional)", &mut st.hint, false);
        } else if creating {
            field(ui, "Password", &mut st.pw, true);
            field(ui, "Repeat password", &mut st.pw2, true);
            field(ui, "Password hint (shown after 3 failed attempts, optional)", &mut st.hint, false);
        } else {
            let label = if matches!(st.mode, LockMode::Unlock { .. }) { "Enter your password" } else { "Password" };
            field(ui, label, &mut st.pw, true);
            if let Some(h) = app.master.hint_if_due() {
                ui.label(egui::RichText::new(format!("Hint: {h}")).size(12.0).color(text_secondary()));
            }
        }
        if !st.error.is_empty() {
            ui.add_space(4.0);
            ui.colored_label(ACCENT_DANGER, &st.error);
        }
    });
    if out.cancel {
        app.lock_prompt = None;
        return;
    }
    if !(out.done || submit) {
        app.lock_prompt = Some(st);
        return;
    }

    let path = notebook_archive_path(st.id);
    let result: Result<(), String> = match &st.mode {
        LockMode::Set if creating => app
            .master
            .create(&st.pw, &st.pw2, &st.hint)
            .and_then(|_| crate::model::archive::lock_notes_archive(&path, &st.pw).inspect_err(|_| {
                // Do not leave a master password behind if the first notebook could not be locked.
                let _ = app.master.delete(&st.pw);
            })),
        LockMode::Set => if app.master.verify(&st.pw) { crate::model::archive::lock_notes_archive(&path, &st.pw) } else { Err(crate::model::lock::ERR_BAD_PASSWORD.into()) },
        LockMode::Unlock { .. } => {
            if !app.master.is_set() || app.master.verify(&st.pw) {
                crate::model::archive::unlock_notes_archive(&path, &st.pw).map(|_| ())
            } else {
                Err(crate::model::lock::ERR_BAD_PASSWORD.into())
            }
        }
        LockMode::Remove => if app.master.verify(&st.pw) { crate::model::archive::remove_notes_lock(&path, &st.pw) } else { Err(crate::model::lock::ERR_BAD_PASSWORD.into()) },
        LockMode::Change => {
            let paths = app.all_notebook_paths();
            crate::model::masterlock::change_password_everywhere(&mut app.master, &paths, &st.old, &st.pw, &st.pw2, &st.hint).and_then(|failed| {
                if failed.is_empty() { Ok(()) } else { Err(format!("{} notebook(s) could not be re-encrypted", failed.len())) }
            })
        }
    };
    match result {
        Ok(()) => {
            app.lock_prompt = None;
            app.refresh_lock_meta(st.id);
            match st.mode {
                LockMode::Unlock { jump } => {
                    app.auto_lock.touch(&path);
                    app.open_notebook_by_id(st.id, jump);
                }
                LockMode::Set => {
                    app.auto_lock.touch(&path);
                    app.notify(if creating { "Password Created" } else { "Notebook locked" });
                }
                LockMode::Remove => {
                    app.auto_lock.forget(&path);
                    app.notify("Lock Removed");
                }
                LockMode::Change => app.notify("Password changed"),
            }
        }
        Err(e) => {
            st.error = e;
            st.pw.clear();
            st.pw2.clear();
            st.old.clear();
            app.lock_prompt = Some(st);
        }
    }
}

pub(super) fn show_rename_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some((id, is_folder, mut buf)) = app.rename_target.clone() else {
        return;
    };
    let mut commit = false;
    let mut cancel = false;
    let out = super::widgets::sheet(ctx, "rename_sheet", "Rename", "Done", 380.0, 240.0, |ui| {
        let te = ui.add(egui::TextEdit::singleline(&mut buf).desired_width(ui.available_width()));
        if !te.has_focus() {
            te.request_focus();
        }
        if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            commit = true;
        }
    });
    commit |= out.done;
    cancel |= out.cancel;

    if commit {
        let trimmed = buf.trim().to_string();
        if !trimmed.is_empty() {
            if is_folder {
                if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == id) {
                    f.name = trimmed;
                }
            } else {
                if let Some(n) = app.library.notebooks.iter_mut().find(|x| x.id == id) {
                    n.title = trimmed.clone();
                }
                if let Some(doc) = app.open_docs.iter_mut().find(|d| d.notebook.id == id) {
                    doc.notebook.title = trimmed;
                    doc.dirty = true;
                }
            }
            app.persist_library();
        }
        app.rename_target = None;
    } else if cancel {
        app.rename_target = None;
    } else {
        app.rename_target = Some((id, is_folder, buf));
    }
}

pub(super) fn show_move_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some((nb_id, mut selected_folder)) = app.move_target else {
        return;
    };
    let ws = app.library.active_workspace.clone();
    let mut folders: Vec<(Uuid, String)> = app
        .library
        .folders
        .iter()
        .filter(|f| f.workspace == ws && !f.trashed)
        .map(|f| (f.id, super::library_finder::folder_display_path(&app.library.folders, f.id)))
        .collect();
    folders.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

    let out = super::widgets::sheet(ctx, "move_notebook_sheet", "Select a Location", "Move Here", 340.0, 420.0, |ui| {
        ui.selectable_value(&mut selected_folder, None, "Documents (Root)");
        for (fid, fname) in &folders {
            ui.selectable_value(&mut selected_folder, Some(*fid), fname);
        }
    });
    let commit = out.done;
    let cancel = out.cancel;

    if commit {
        if let Some(nb) = app.library.notebooks.iter_mut().find(|x| x.id == nb_id) {
            nb.folder_id = selected_folder;
        }
        if let Some(doc) = app.open_docs.iter_mut().find(|d| d.notebook.id == nb_id) {
            doc.notebook.folder_id = selected_folder;
            doc.dirty = true;
        }
        let path = notebook_archive_path(nb_id);
        if let Ok((mut notebook, assets)) = crate::model::archive::load_notes_archive(&path) {
            notebook.folder_id = selected_folder;
            let _ = crate::model::archive::save_notes_archive(&path, &notebook, &assets);
        }
        app.persist_library();
        app.move_target = None;
    } else if cancel {
        app.move_target = None;
    } else {
        app.move_target = Some((nb_id, selected_folder));
    }
}

pub(super) fn show_new_notebook_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.new_notebook_modal.open {
        return;
    }
    let mut create_clicked = false;
    let mut close_clicked = false;

    let screen = ctx.screen_rect();
    let width = 760.0f32.min(screen.width() - 32.0);
    let max_h = (screen.height() - 64.0).max(320.0);
    let dark = super::theme::is_dark();
    super::surfaces::paint_modal_backdrop_blur(ctx, egui::Id::new("new_notebook_sheet"), dark);
    let modal = egui::Modal::new(egui::Id::new("new_notebook_sheet"))
        .frame(Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(if dark { 80 } else { 32 }))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::symmetric(16, 12), |ui| {
                ui.set_width(width - 32.0);
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    let header = ui.max_rect();
                    close_clicked = ui.add(egui::Button::new(RichText::new("Cancel").size(17.0).color(accent_color())).frame(false)).clicked();
                    ui.painter().text(header.center(), egui::Align2::CENTER_CENTER, "New Notebook", egui::FontId::new(17.0, semibold_family()), text_primary());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        create_clicked = ui.add(egui::Button::new(RichText::new("Create").size(17.0).color(Color32::WHITE)).fill(accent_color()).corner_radius(CornerRadius::same(16)).min_size(Vec2::new(88.0, 32.0))).clicked();
                    });
                });
                ui.add_space(8.0);
                ScrollArea::vertical().max_height(max_h.min(780.0) - 72.0).min_scrolled_height(max_h.min(780.0) - 72.0).auto_shrink([false, false]).show(ui, |ui| {
                    // Live preview + settings group, as on iPad.
                    ui.horizontal_top(|ui| {
                        // Two previews that double as the Cover / Paper tabs (GPUI layout).
                        let tab_id = egui::Id::new("nb_tab");
                        let mut tab: u8 = ui.data(|d| d.get_temp(tab_id)).unwrap_or(1);
                        if !app.new_notebook_modal.include_cover {
                            tab = 1;
                        }
                        for (idx, label) in [(0u8, "Cover"), (1u8, "Paper")] {
                            if idx == 0 && !app.new_notebook_modal.include_cover {
                                continue;
                            }
                            ui.allocate_ui_with_layout(Vec2::new(124.0, 200.0), Layout::top_down(Align::Min), |ui| {
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(124.0, 160.0), Sense::click());
                                let m = &app.new_notebook_modal;
                                if idx == 0 {
                                    let (c, edge) = m.cover.colors();
                                    let body = Rect::from_min_size(rect.min, Vec2::new(118.0, 160.0));
                                    ui.painter().rect_filled(body, CornerRadius { nw: 6, sw: 6, ne: 4, se: 4 }, c.to_egui());
                                    ui.painter().rect_filled(Rect::from_min_size(Pos2::new(body.right() - 19.0, body.top()), Vec2::new(7.0, body.height())), 0.0, edge.to_egui());
                                } else {
                                    super::preview::paint_template_art(ui.painter(), rect, m.template, m.theme, m.size, m.landscape);
                                }
                                if resp.clicked() {
                                    tab = idx;
                                }
                                ui.add_space(6.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(RichText::new(label).size(13.0).color(text_primary()));
                                });
                                if tab == idx {
                                    let y = ui.cursor().top() + 2.0;
                                    ui.painter().rect_filled(Rect::from_center_size(Pos2::new(rect.center().x, y), Vec2::new(50.0, 2.0)), 1, accent_color());
                                }
                            });
                            ui.add_space(24.0);
                        }
                        ui.data_mut(|d| d.insert_temp(tab_id, tab));
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width().max(360.0));
                            super::widgets::group(ui, "", "", |ui| {
                                {
                                    let trimmed_empty = app.new_notebook_modal.title.trim().is_empty();
                                    let validity = if trimmed_empty {
                                        notesys_design_system::nsm::FieldValidity::Neutral
                                    } else {
                                        notesys_design_system::nsm::FieldValidity::Valid
                                    };
                                    let helper = if trimmed_empty {
                                        Some("Defaults to \"Untitled Notebook\" if left blank")
                                    } else {
                                        Some("Saved locally in your active workspace")
                                    };
                                    super::nsm::field(ui, "Notebook name", helper, validity, None, |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut app.new_notebook_modal.title)
                                                .frame(false)
                                                .hint_text("Untitled Notebook")
                                                .desired_width(ui.available_width().max(220.0))
                                                .font(egui::FontId::proportional(15.0)),
                                        );
                                    });
                                }
                                super::widgets::row(ui, false, "Cover", |ui| {
                                    super::widgets::switch(ui, &mut app.new_notebook_modal.include_cover);
                                });
                                if app.new_notebook_modal.include_cover {
                                    super::widgets::row(ui, false, "Color", |ui| {
                                        cover_dots(ui, &mut app.new_notebook_modal.cover);
                                    });
                                }
                                super::widgets::row(ui, false, "Size", |ui| {
                                    egui::ComboBox::from_id_salt("new_nb_size")
                                        .selected_text(app.new_notebook_modal.size.label())
                                        .show_ui(ui, |ui| {
                                            for sz in PaperSize::ALL {
                                                ui.selectable_value(&mut app.new_notebook_modal.size, sz, sz.label());
                                            }
                                            ui.selectable_value(&mut app.new_notebook_modal.size, PaperSize::Custom, PaperSize::Custom.label());
                                        });
                                });
                                if app.new_notebook_modal.size == PaperSize::Custom {
                                    super::widgets::row(ui, false, "Width \u{d7} Height (mm)", |ui| {
                                        ui.add(egui::DragValue::new(&mut app.new_notebook_modal.custom_height_mm).range(50.0..=600.0).speed(1.0));
                                        ui.label("\u{d7}");
                                        ui.add(egui::DragValue::new(&mut app.new_notebook_modal.custom_width_mm).range(50.0..=600.0).speed(1.0));
                                    });
                                }
                            });
                        });
                    });
                    ui.add_space(12.0);
                    let tab: u8 = if app.new_notebook_modal.include_cover { ui.data(|d| d.get_temp(egui::Id::new("nb_tab"))).unwrap_or(1) } else { 1 };
                    ui.label(RichText::new(if tab == 0 { "Cover Colors" } else { "Paper Templates" }).size(20.0).strong().color(text_primary()));
                    ui.add_space(8.0);
                    if tab == 0 {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                            for cover in CoverStyle::ALL {
                                let (c, _) = cover.colors();
                                let selected = app.new_notebook_modal.cover == cover;
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(56.0, 72.0), Sense::click());
                                ui.painter().rect_filled(rect, CornerRadius::same(8), c.to_egui());
                                if selected {
                                    ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(8), Stroke::new(2.0_f32, accent_color()), egui::StrokeKind::Outside);
                                }
                                if resp.on_hover_text(cover.label()).clicked() {
                                    app.new_notebook_modal.cover = cover;
                                }
                            }
                        });
                        let (mut bg, mut accent) = app.new_notebook_modal.cover.colors();
                        if super::preview::color_pair(ui, "Background", &mut bg, "Accent", &mut accent) {
                            app.new_notebook_modal.cover = CoverStyle::Custom { background: bg, accent };
                        }
                    } else {
                        super::preview::theme_chips(ui, &mut app.new_notebook_modal.theme);
                        ui.add_space(8.0);
                        super::preview::orientation_toggle(ui, &mut app.new_notebook_modal.landscape);
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Custom Templates:").size(12.0).color(text_secondary()));
                            for tpl in app.custom_tpl_store.templates.clone() {
                                if ui.small_button(&tpl.name).clicked() {
                                    app.new_notebook_modal.size = PaperSize::Custom;
                                    app.new_notebook_modal.custom_width_mm = tpl.width_mm;
                                    app.new_notebook_modal.custom_height_mm = tpl.height_mm;
                                    app.new_notebook_modal.template = tpl.base_template;
                                    app.new_notebook_modal.theme = crate::model::document::PaperTheme::Custom {
                                        background: tpl.bg_color,
                                        foreground: tpl.line_color,
                                    };
                                }
                            }
                            if ui.small_button("Manage\u{2026}").clicked() {
                                app.custom_tpl_open = true;
                            }
                        });
                        ui.add_space(8.0);
                        let (tmpl_size, tmpl_theme, land) = (app.new_notebook_modal.size, app.new_notebook_modal.theme, app.new_notebook_modal.landscape);
                        super::preview::template_gallery(ui, &mut app.new_notebook_modal.template, tmpl_theme, tmpl_size, land);
                    }
                });
            });
        });

    super::motion::pop_layer(ctx, modal.response.layer_id, egui::Id::new("new_notebook_sheet_enter"), ctx.screen_rect().center(), 0.95);
    close_clicked |= modal.should_close();
    if create_clicked {
        let m = app.new_notebook_modal.clone();
        let title = if m.title.trim().is_empty() {
            "Untitled Notebook".to_string()
        } else {
            m.title.trim().to_string()
        };
        let mut nb = Notebook::new(
            title,
            app.current_folder_id,
            if m.include_cover { m.cover } else { CoverStyle::NoCover },
            m.size,
            m.template,
            m.theme,
        );
        if app.tools.default_scroll_horizontal {
            nb.scroll_direction = crate::model::document::ScrollDirection::Horizontal;
        }
        for page in &mut nb.pages {
            if m.size == PaperSize::Custom {
                page.width_mm = m.custom_width_mm.clamp(50.0, 600.0);
                page.height_mm = m.custom_height_mm.clamp(50.0, 600.0);
            }
            page.set_landscape(m.landscape);
        }
        let mut assets = NotebookAssets::default();
        if m.include_cover && m.cover != CoverStyle::NoCover {
            let (bg, edge) = m.cover.colors();
            let mut cover = nb.pages[0].clone();
            cover.id = Uuid::new_v4();
            cover.template = crate::model::document::PaperTemplate::Blank;
            let pixels = image::RgbImage::from_fn(256, 4, |x, _| {
                let c = if (217..230).contains(&x) { edge } else { bg };
                image::Rgb([c.r, c.g, c.b])
            });
            let mut bytes = std::io::Cursor::new(Vec::new());
            if let Err(err) = pixels.write_to(&mut bytes, image::ImageFormat::Png) {
                app.notify(format!("Could not create cover: {err}"));
                return;
            }
            cover.background_asset = Some("cover.png".to_owned());
            assets.files.insert("cover.png".to_owned(), bytes.into_inner());
            nb.pages.insert(0, cover);
        }
        app.new_notebook_modal.open = false;
        app.create_and_open_notebook(nb, assets);
    } else if close_clicked {
        app.new_notebook_modal.open = false;
    }
}

