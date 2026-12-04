//! Global Command Palette (`Ctrl+K` / `Ctrl+Shift+P`) across Notebooks, Knowledge,
//! Capture, Focus Flight, navigation and notebook tools.
//!
//! Zero-overhead when closed (single `Id` lookup returning immediately).

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, Vec2};

use super::knowledge::KnowledgeTab;
use super::state::{AppScreen, LibrarySection, NoteSysApp};
use super::theme::*;

use std::sync::atomic::{AtomicBool, Ordering};

static PALETTE_OPEN: AtomicBool = AtomicBool::new(false);
static PALETTE_JUST_OPENED: AtomicBool = AtomicBool::new(false);
const QUERY_KEY: &str = "notesys_global_cmd_palette_query";

pub fn toggle(ctx: &egui::Context) {
    let was = PALETTE_OPEN.fetch_xor(true, Ordering::Relaxed);
    if !was {
        PALETTE_JUST_OPENED.store(true, Ordering::Relaxed);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(QUERY_KEY), String::new()));
    }
}

pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !PALETTE_OPEN.load(Ordering::Relaxed) {
        return;
    }

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        PALETTE_OPEN.store(false, Ordering::Relaxed);
        return;
    }

    let query_id = egui::Id::new(QUERY_KEY);
    let mut query = ctx.data(|d| d.get_temp::<String>(query_id)).unwrap_or_default();
    let needle = query.trim().to_ascii_lowercase();
    let mut close = false;

    enum Action {
        OpenNotebook(uuid::Uuid),
        QuickNote,
        DraftsCapture,
        DailyKnowledge,
        Knowledge(KnowledgeTab),
        Vault,
        FocusFlight(u16),
        ToggleSplit,
        PasteInkside,
        ToggleLowPower,
        ToggleExamMode,
        SaveSubjectWorkspace,
        RestoreSubjectWorkspace(uuid::Uuid),
        AcademicNotation,
        PageLocalUndo,
        PageLocalRedo,
        TimeMachine,
        Keybindings,
        PageReformat,
        InsertSpaceDivider,
        ToggleStrokeNodeEdit,
        RotateCanvasView(f32),
        OcclusionRubric,
        PdfCompare,
        WebClipper,
        LanCollab,
        InsertSmartField(u8),
        ResetNotesy,
        ToggleDarkMode,
        LibraryHome,
        SavedForLater,
        Settings,
        HelpFaqs,
    }

    let mut items: Vec<(&'static str, String, Action)> = vec![
        ("Focus", "Start 25-minute Focus Flight (ZRH → NRT)".into(), Action::FocusFlight(25)),
        ("Focus", "Start 50-minute Deep Work Flight".into(), Action::FocusFlight(50)),
        ("Capture", "Quick Capture / Drafts Router (Ctrl+Shift+N)".into(), Action::DraftsCapture),
        ("Capture", "New Quick Scratchpad Note".into(), Action::QuickNote),
        ("Capture", "Paste .inkside as Editable Handwriting".into(), Action::PasteInkside),
        ("Knowledge", "Knowledge · Home Dashboard (Lydie)".into(), Action::Knowledge(KnowledgeTab::Home)),
        ("Knowledge", "Knowledge · Pages & Blocks (Notion)".into(), Action::Knowledge(KnowledgeTab::Blocks)),
        ("Knowledge", "Knowledge · Vault & Graph (Obsidian)".into(), Action::Knowledge(KnowledgeTab::Links)),
        ("Knowledge", "Knowledge · Relational Databases (Notion + Vault Sync)".into(), Action::Knowledge(KnowledgeTab::Databases)),
        ("Knowledge", "Knowledge · Objects & Types (Anytype)".into(), Action::Knowledge(KnowledgeTab::Objects)),
        ("Knowledge", "Knowledge · Tasks Hub (OpenTodo)".into(), Action::Knowledge(KnowledgeTab::Tasks)),
        ("Knowledge", "Knowledge · Research Cards & Synthesis".into(), Action::Knowledge(KnowledgeTab::Research)),
        ("Knowledge 3.0", "Knowledge 3.0 · 3D Universe & Record Studio".into(), Action::Knowledge(KnowledgeTab::Universe)),
        ("Knowledge 3.0", "Knowledge 3.0 · 3D Anatomical Brain".into(), Action::Knowledge(KnowledgeTab::Brain)),
        ("Knowledge 3.0", "Knowledge 3.0 · Daily Journal & Mood".into(), Action::Knowledge(KnowledgeTab::Journal)),
        ("Knowledge 3.0", "Knowledge 3.0 · AFFiNE Edgeless Canvas".into(), Action::Knowledge(KnowledgeTab::Edgeless)),
        ("Knowledge 3.0", "Knowledge 3.0 · xTiles Visual Board".into(), Action::Knowledge(KnowledgeTab::Tiles)),
        ("Knowledge", "Open Local Obsidian Markdown Vault".into(), Action::Vault),
        ("Knowledge", "Open Today's Daily Journal".into(), Action::DailyKnowledge),
        ("Workspace", "Toggle Split Screen (Side-by-Side / Stacked)".into(), Action::ToggleSplit),
        ("Study", if app.study.exam_mode { "Exit Exam Mode (Restore Answers)".into() } else { "Enter Exam Mode (Conceal Answers & Tape)".into() }, Action::ToggleExamMode),
        ("Notation", "Academic Notation · MathML, Chemistry Molecules & 5-Line Music Staff".into(), Action::AcademicNotation),
        ("History", "Document Time Machine · Restore Single Stroke / Text / Image".into(), Action::TimeMachine),
        ("History", "Undo on Active Page Only (Page-Local History)".into(), Action::PageLocalUndo),
        ("History", "Redo on Active Page Only (Page-Local History)".into(), Action::PageLocalRedo),
        ("Ink", "Toggle Draggable Insert / Remove Vertical Space Divider".into(), Action::InsertSpaceDivider),
        ("Ink", "Toggle Vector Stroke Control-Point Node Editing".into(), Action::ToggleStrokeNodeEdit),
        ("Canvas", "Rotate Canvas View +15° (Non-Destructive)".into(), Action::RotateCanvasView(15.0)),
        ("Canvas", "Reset Canvas View Rotation (0°)".into(), Action::RotateCanvasView(0.0)),
        ("Page", "Reformat Page Size (A4 ↔ A5 / Letter) with Overflow Preview".into(), Action::PageReformat),
        ("Smart Paper", "Insert Smart Paper Checkbox Field on Page".into(), Action::InsertSmartField(0)),
        ("Smart Paper", "Insert Smart Paper Study Timer Field on Page".into(), Action::InsertSmartField(1)),
        ("Study", "Image Occlusion Mask Editor & Manual Rubric Exam Builder".into(), Action::OcclusionRubric),
        ("Research", "Multi-Document Collapse-to-Compare Reading View".into(), Action::PdfCompare),
        ("Capture", "Offline Sanitized Web Clipper (SHA-256 Deduplicated)".into(), Action::WebClipper),
        ("Collab", "LAN Peer-to-Peer CRDT Collaboration Room (Host / Join)".into(), Action::LanCollab),
        ("System", "Keyboard Shortcuts & Keybinding Remapper".into(), Action::Keybindings),
        ("Workspace", "Save Current Tabs & Deck as Subject Study Workspace".into(), Action::SaveSubjectWorkspace),
        ("System", if app.tools.low_power { "Disable Low-Power Mode".into() } else { "Enable Low-Power Mode".into() }, Action::ToggleLowPower),
        ("Appearance", "Toggle Dark / Light Mode".into(), Action::ToggleDarkMode),
        ("Navigation", "Go to Library Home".into(), Action::LibraryHome),
        ("Navigation", "Go to Saved for Later (Favorites)".into(), Action::SavedForLater),
        ("Navigation", "Open Settings".into(), Action::Settings),
        ("System", "Help & Searchable FAQs".into(), Action::HelpFaqs),
        ("Mascot", "Reset Notesy Position to Corner".into(), Action::ResetNotesy),
    ];
    for sw in &app.library.subject_workspaces {
        items.push(("Subject", format!("Restore Subject Workspace: {}", sw.name), Action::RestoreSubjectWorkspace(sw.id)));
    }

    for meta in &app.library.notebooks {
        if !meta.trashed && meta.workspace == app.library.active_workspace {
            items.push(("Notebook", meta.title.clone(), Action::OpenNotebook(meta.id)));
        }
    }

    let filtered: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, (cat, title, _))| {
            needle.is_empty()
                || title.to_ascii_lowercase().contains(&needle)
                || cat.to_ascii_lowercase().contains(&needle)
        })
        .map(|(i, _)| i)
        .take(16)
        .collect();

    let mut chosen: Option<usize> = None;
    let sel_id = egui::Id::new("notesys_cmd_palette_sel");
    let mut sel_pos = ctx.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0);
    if !filtered.is_empty() {
        sel_pos = sel_pos.min(filtered.len() - 1);
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            sel_pos = (sel_pos + 1) % filtered.len();
        }
        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            sel_pos = (sel_pos + filtered.len() - 1) % filtered.len();
        }
        ctx.data_mut(|d| d.insert_temp(sel_id, sel_pos));
    } else {
        sel_pos = 0;
    }

    egui::Area::new(egui::Id::new("notesys_cmd_palette_area"))
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 88.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 24, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                ui.set_width(520.0);
                ui.horizontal(|ui| {
                    super::icons::paint_icon(ui.painter(), egui::Rect::from_min_size(ui.cursor().min + Vec2::new(0.0, 4.0), Vec2::splat(16.0)), super::icons::IconKind::Search, text_muted());
                    ui.add_space(22.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .frame(false)
                            .hint_text("Command Morph · Search notebooks, Knowledge, Pages, Settings…")
                            .desired_width(ui.available_width() - 92.0),
                    );
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Command Morph search"));
                    if PALETTE_JUST_OPENED.swap(false, Ordering::Relaxed) {
                        resp.request_focus();
                    }
                    super::kokonut::keycap_badge(ui, "Ctrl+K");
                    super::kokonut::keycap_badge(ui, "ESC");
                });
                ui.add_space(4.0);
                // Breadcrumb scope chips (NSMinimal Command Morph quick-jump)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (lbl, target_q) in [("All", ""), ("Pages", "Navigation"), ("Knowledge", "Knowledge"), ("Focus", "Focus"), ("System", "System")] {
                        let active = (target_q.is_empty() && needle.is_empty()) || (!target_q.is_empty() && needle == target_q.to_ascii_lowercase());
                        if ui.add(
                            egui::Button::new(RichText::new(lbl).size(11.0).color(if active { accent_color() } else { text_secondary() }))
                                .fill(if active { accent_color().gamma_multiply(0.14) } else { fill_soft() })
                                .corner_radius(CornerRadius::same(8)),
                        ).clicked() {
                            query = target_q.to_owned();
                        }
                    }
                });
                if ctx.input(|i| i.key_pressed(Key::Enter))
                    && let Some(&picked_idx) = filtered.get(sel_pos).or_else(|| filtered.first())
                {
                    chosen = Some(picked_idx);
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    if filtered.is_empty() {
                        ui.weak("No matching commands or notes.");
                    }
                    for (row_pos, &idx) in filtered.iter().enumerate() {
                        let (cat, title, _) = &items[idx];
                        let is_sel = row_pos == sel_pos;
                        let row_resp = Frame::new()
                            .fill(if is_sel { accent_color().gamma_multiply(0.14) } else { Color32::TRANSPARENT })
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(8, 4))
                            .stroke(if is_sel { Stroke::new(1.0_f32, accent_color().gamma_multiply(0.35)) } else { Stroke::NONE })
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    Frame::new()
                                        .fill(accent_color().gamma_multiply(0.12))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(8, 2))
                                        .show(ui, |ui| {
                                            ui.label(RichText::new(*cat).size(11.0).color(accent_color()).monospace());
                                        });
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(title).size(13.0).color(text_primary()));
                                });
                            });
                        if row_resp.response.interact(egui::Sense::click()).clicked() {
                            chosen = Some(idx);
                        }
                    }
                });
            });
        });

    if let Some(idx) = chosen {
        let (_, _, action) = items.swap_remove(idx);
        match action {
            Action::OpenNotebook(id) => app.open_notebook_by_id(id, None),
            Action::QuickNote => app.create_quick_scratchpad(),
            Action::DraftsCapture => super::drafts_capture::open(ctx),
            Action::DailyKnowledge => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Knowledge;
                app.knowledge_vault.open = true;
                app.knowledge_vault.open_daily_note();
            }
            Action::Knowledge(tab) => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Knowledge;
                app.knowledge_vault.open = false;
                app.knowledge_tab = tab;
            }
            Action::Vault => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Knowledge;
                app.knowledge_vault.open = true;
            }
            Action::FocusFlight(mins) => {
                app.study.flight.quick_start(mins);
                app.notify(format!("Focus Flight started ({mins} min)"));
            }
            Action::ToggleSplit => {
                if !app.open_docs.is_empty() {
                    app.split_view = !app.split_view;
                    app.screen = AppScreen::Workspace;
                }
            }
            Action::PasteInkside => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Documents;
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("inkside_paste_open"), true));
            }
            Action::ToggleLowPower => {
                app.tools.low_power = !app.tools.low_power;
                crate::perf::set_low_power(app.tools.low_power);
                app.ink_cache.clear();
                app.notify(if app.tools.low_power { "Low-Power Mode enabled" } else { "Standard Performance Mode enabled" });
            }
            Action::ToggleExamMode => app.toggle_exam_mode(),
            Action::SaveSubjectWorkspace => {
                let name = app
                    .active_doc()
                    .map(|d| d.notebook.title.clone())
                    .unwrap_or_else(|| "Study Workspace".into());
                app.save_subject_workspace(name);
            }
            Action::RestoreSubjectWorkspace(id) => app.restore_subject_workspace(id),
            Action::AcademicNotation => super::notation_sheet::open(),
            Action::PageLocalUndo => super::toolbar_view::perform_page_local_undo(app),
            Action::PageLocalRedo => super::toolbar_view::perform_page_local_redo(app),
            Action::TimeMachine => super::time_machine::open(),
            Action::Keybindings => super::advanced_modals::open_keybindings(),
            Action::PageReformat => super::advanced_modals::open_page_reformat(),
            Action::InsertSpaceDivider => {
                if let Some(doc) = app.active_doc_mut()
                    && let Some(pg) = doc.notebook.pages.get(doc.active_page)
                {
                    let mid = pg.effective_dimensions_mm().1 * 0.5;
                    doc.insert_space_divider_y = if doc.insert_space_divider_y.is_some() { None } else { Some(mid) };
                }
            }
            Action::ToggleStrokeNodeEdit => {
                if let Some(doc) = app.active_doc_mut() {
                    doc.stroke_node_edit = !doc.stroke_node_edit;
                    let on = doc.stroke_node_edit;
                    app.notify(if on {
                        "Stroke Control-Point Editing ON — select 1 stroke with Lasso to drag nodes"
                    } else {
                        "Stroke Control-Point Editing OFF"
                    });
                }
            }
            Action::RotateCanvasView(deg) => {
                if let Some(doc) = app.active_doc_mut() {
                    doc.view_rotation_deg = if deg == 0.0 { 0.0 } else { (doc.view_rotation_deg + deg).rem_euclid(360.0) };
                }
            }
            Action::OcclusionRubric => super::advanced_modals::open_occlusion_rubric(),
            Action::PdfCompare => super::advanced_modals::open_pdf_compare(),
            Action::WebClipper => super::advanced_modals::open_web_clipper(),
            Action::LanCollab => super::advanced_modals::open_lan_collab(),
            Action::InsertSmartField(kind) => {
                if let Some(doc) = app.active_doc_mut()
                    && doc.active_page < doc.notebook.pages.len()
                {
                    let p = doc.active_page;
                    doc.push_undo_snapshot(p);
                    let f = if kind == 0 {
                        crate::model::document::SmartPaperField {
                            id: uuid::Uuid::new_v4(),
                            label: "Review Concept".into(),
                            x: 20.0,
                            y: 26.0 + (doc.notebook.pages[p].smart_fields.len() as f32) * 14.0,
                            width: 68.0,
                            height: 11.0,
                            kind: crate::model::document::SmartFieldKind::Checkbox { checked: false },
                        }
                    } else {
                        crate::model::document::SmartPaperField {
                            id: uuid::Uuid::new_v4(),
                            label: "Study Timer".into(),
                            x: 110.0,
                            y: 26.0 + (doc.notebook.pages[p].smart_fields.len() as f32) * 14.0,
                            width: 68.0,
                            height: 11.0,
                            kind: crate::model::document::SmartFieldKind::StudyTimer {
                                target_secs: 1500,
                                elapsed_secs: 0,
                                running: false,
                            },
                        }
                    };
                    doc.notebook.pages[p].smart_fields.push(f);
                    doc.notebook.touch();
                    doc.dirty = true;
                    app.notify("Inserted interactive Smart Paper field on page");
                }
            }
            Action::ResetNotesy => app.notesy.reset_position(),
            Action::ToggleDarkMode => {
                app.tools.theme_mode = if super::theme::is_dark() { 1 } else { 2 };
                app.notify(if app.tools.theme_mode == 2 { "Dark mode enabled" } else { "Light mode enabled" });
            }
            Action::LibraryHome => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Documents;
            }
            Action::SavedForLater => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Favorites;
            }
            Action::Settings => {
                app.settings_open = true;
            }
            Action::HelpFaqs => {
                super::help_faqs::open();
            }
        }
        close = true;
    }

    ctx.data_mut(|d| d.insert_temp(query_id, query));
    if close {
        PALETTE_OPEN.store(false, Ordering::Relaxed);
    }
}
