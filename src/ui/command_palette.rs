//! Global Command Palette (`Ctrl+K` / `Ctrl+Shift+P`) across Notebooks, Knowledge,
//! Capture, Focus Flight, navigation, and notebook tools.
//!
//! Fast path: static command descriptors avoid per-frame `String` allocations, results cap early at
//! `MAX_RESULTS` without cloning the notebook catalog, and the popup sizes dynamically to its viewport.

use std::borrow::Cow;
use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, Vec2};

use super::knowledge::KnowledgeTab;
use super::state::{AppScreen, LibrarySection, NoteSysApp};
use super::theme::*;

static PALETTE_OPEN: AtomicBool = AtomicBool::new(false);
static PALETTE_JUST_OPENED: AtomicBool = AtomicBool::new(false);
const QUERY_KEY: &str = "notesys_global_cmd_palette_query";
const MAX_RESULTS: usize = 16;

pub fn toggle(ctx: &egui::Context) {
    let was = PALETTE_OPEN.fetch_xor(true, Ordering::Relaxed);
    if !was {
        PALETTE_JUST_OPENED.store(true, Ordering::Relaxed);
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(QUERY_KEY), String::new()));
    }
}

#[derive(Clone, Copy)]
enum Action {
    OpenNotebook(uuid::Uuid),
    QuickNote,
    DraftsCapture,
    DailyKnowledge,
    Knowledge(KnowledgeTab),
    Vault,
    FocusFlight(u16),
    OpenFocusFlightTheater,
    ToggleAudioRecording,
    ToggleDictation,
    NewCalendarEvent,
    ImportIcs,
    ExportIcs,
    NewTextDocument,
    NewNotebook,
    NewWhiteboard,
    NewKnowledgeNote,
    ToggleSidebar,
    FindInDocument,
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

const STATIC_COMMANDS: &[(&str, &str, Action)] = &[
    ("Focus", "Open Focus Flight Theater", Action::OpenFocusFlightTheater),
    ("Focus", "Start 25-minute Focus Flight (ZRH → NRT)", Action::FocusFlight(25)),
    ("Focus", "Start 50-minute Deep Work Flight", Action::FocusFlight(50)),
    ("Audio", "Start / Stop Audio Recording Drawer", Action::ToggleAudioRecording),
    ("Voice", "Toggle Speech-to-Text Dictation (Ctrl+Shift+M)", Action::ToggleDictation),
    ("Calendar", "Knowledge · Apple Calendar (.ics)", Action::Knowledge(KnowledgeTab::Calendar)),
    ("Calendar", "New Calendar Event", Action::NewCalendarEvent),
    ("Calendar", "Import Calendar (.ics)…", Action::ImportIcs),
    ("Calendar", "Export Calendar (.ics)…", Action::ExportIcs),
    ("Create", "New Text Document", Action::NewTextDocument),
    ("Create", "New Notebook", Action::NewNotebook),
    ("Create", "New Whiteboard", Action::NewWhiteboard),
    ("Create", "New Knowledge Note", Action::NewKnowledgeNote),
    ("Capture", "Quick Capture (Ctrl+Shift+N)", Action::DraftsCapture),
    ("Capture", "New Quick Scratchpad Note", Action::QuickNote),
    ("Capture", "Paste .inkside as Editable Handwriting", Action::PasteInkside),
    ("Knowledge", "Knowledge · Home Dashboard", Action::Knowledge(KnowledgeTab::Home)),
    ("Knowledge", "Knowledge · Pages & Blocks", Action::Knowledge(KnowledgeTab::Blocks)),
    ("Knowledge", "Knowledge · Vault & Graph", Action::Knowledge(KnowledgeTab::Links)),
    ("Knowledge", "Knowledge · Relational Databases", Action::Knowledge(KnowledgeTab::Databases)),
    ("Knowledge", "Knowledge · Code Snippets", Action::Knowledge(KnowledgeTab::Snippets)),
    ("Knowledge", "Knowledge · Objects & Types", Action::Knowledge(KnowledgeTab::Objects)),
    ("Knowledge", "Knowledge · Tasks Hub", Action::Knowledge(KnowledgeTab::Tasks)),
    ("Knowledge", "Knowledge · Research Cards & Synthesis", Action::Knowledge(KnowledgeTab::Research)),
    ("Knowledge 3.0", "Knowledge 3.0 · 3D Universe", Action::Knowledge(KnowledgeTab::Universe)),
    ("Knowledge 3.0", "Knowledge 3.0 · 3D Anatomical Brain", Action::Knowledge(KnowledgeTab::Brain)),
    ("Knowledge 3.0", "Knowledge 3.0 · Daily Journal & Mood", Action::Knowledge(KnowledgeTab::Journal)),
    ("Knowledge 3.0", "Knowledge 3.0 · Edgeless Canvas", Action::Knowledge(KnowledgeTab::Edgeless)),
    ("Knowledge 3.0", "Knowledge 3.0 · Visual Tile Board", Action::Knowledge(KnowledgeTab::Tiles)),
    ("Knowledge", "Open Local Markdown Vault", Action::Vault),
    ("Knowledge", "Open Today's Daily Journal", Action::DailyKnowledge),
    ("Workspace", "Toggle Sidebar", Action::ToggleSidebar),
    ("Workspace", "Find in Document (Ctrl+F)", Action::FindInDocument),
    ("Workspace", "Toggle Split Screen (Side-by-Side / Stacked)", Action::ToggleSplit),
    ("Notation", "Academic Notation · MathML, Chemistry & Music Staff", Action::AcademicNotation),
    ("History", "Page History · Restore Single Stroke, Text, or Image", Action::TimeMachine),
    ("History", "Undo on Active Page Only", Action::PageLocalUndo),
    ("History", "Redo on Active Page Only", Action::PageLocalRedo),
    ("Ink", "Toggle Draggable Insert / Remove Vertical Space Divider", Action::InsertSpaceDivider),
    ("Ink", "Toggle Vector Stroke Control-Point Node Editing", Action::ToggleStrokeNodeEdit),
    ("Canvas", "Rotate Canvas View +15° (Non-Destructive)", Action::RotateCanvasView(15.0)),
    ("Canvas", "Reset Canvas View Rotation (0°)", Action::RotateCanvasView(0.0)),
    ("Page", "Reformat Page Size (A4 / A5 / Letter)", Action::PageReformat),
    ("Smart Paper", "Insert Smart Paper Checkbox Field", Action::InsertSmartField(0)),
    ("Smart Paper", "Insert Smart Paper Study Timer Field", Action::InsertSmartField(1)),
    ("Study", "Image Occlusion & Rubric Builder", Action::OcclusionRubric),
    ("Research", "Side-by-Side Document Compare", Action::PdfCompare),
    ("Capture", "Offline Web Clipper", Action::WebClipper),
    ("Collab", "Local Network Collaboration Room", Action::LanCollab),
    ("System", "Keyboard Shortcuts", Action::Keybindings),
    ("Workspace", "Save Current Tabs & Deck as Subject Workspace", Action::SaveSubjectWorkspace),
    ("Appearance", "Toggle Dark / Light Mode", Action::ToggleDarkMode),
    ("Navigation", "Go to Library Home", Action::LibraryHome),
    ("Navigation", "Go to Saved for Later (Favorites)", Action::SavedForLater),
    ("Navigation", "Open Settings", Action::Settings),
    ("System", "Help & FAQs", Action::HelpFaqs),
    ("Mascot", "Reset Notesy Position to Corner", Action::ResetNotesy),
];

#[inline]
fn matches_needle_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let hb = haystack.as_bytes();
        let nb = needle_lower.as_bytes();
        if nb.len() > hb.len() {
            return false;
        }
        hb.windows(nb.len())
            .any(|w| w.iter().zip(nb).all(|(&a, &b)| a.to_ascii_lowercase() == b))
    } else {
        haystack.to_ascii_lowercase().contains(needle_lower)
    }
}

type PaletteResults<'a> = smallvec::SmallVec<[(&'static str, Cow<'a, str>, Action); MAX_RESULTS]>;

fn push_if_match<'a>(
    results: &mut PaletteResults<'a>, cat: &'static str, title: Cow<'a, str>,
    action: Action, needle: &str,
) {
    if results.len() < MAX_RESULTS
        && (matches_needle_ascii_ci(title.as_ref(), needle) || matches_needle_ascii_ci(cat, needle))
    {
        results.push((cat, title, action));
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

    // Early-capped matching without allocating all titles or cloning the full notebook list.
    let mut results: PaletteResults<'_> =
        smallvec::SmallVec::new();

    // Dynamic stateful toggles (borrowed static str, zero allocation)
    push_if_match(
        &mut results,
        "Study",
        Cow::Borrowed(if app.study.exam_mode {
            "Exit Exam Mode (Restore Answers)"
        } else {
            "Enter Exam Mode (Conceal Answers & Tape)"
        }),
        Action::ToggleExamMode,
        &needle,
    );
    push_if_match(
        &mut results,
        "System",
        Cow::Borrowed(if app.tools.low_power {
            "Disable Low-Power Mode"
        } else {
            "Enable Low-Power Mode"
        }),
        Action::ToggleLowPower,
        &needle,
    );

    for &(cat, title, action) in STATIC_COMMANDS {
        if results.len() >= MAX_RESULTS {
            break;
        }
        push_if_match(&mut results, cat, Cow::Borrowed(title), action, &needle);
    }

    if results.len() < MAX_RESULTS {
        for sw in &app.library.subject_workspaces {
            if results.len() >= MAX_RESULTS {
                break;
            }
            if matches_needle_ascii_ci(&sw.name, &needle) || matches_needle_ascii_ci("Subject", &needle) {
                results.push((
                    "Subject",
                    Cow::Owned(format!("Restore Subject Workspace: {}", sw.name)),
                    Action::RestoreSubjectWorkspace(sw.id),
                ));
            }
        }
    }

    if results.len() < MAX_RESULTS {
        let active_nbs: Vec<&crate::model::library::NotebookMeta> = app
            .library
            .notebooks
            .iter()
            .filter(|m| !m.trashed && m.workspace == app.library.active_workspace)
            .collect();
        if needle.len() >= 2 && !active_nbs.is_empty() {
            let pairs: Vec<(&str, &str)> = active_nbs
                .iter()
                .map(|m| {
                    let body = app
                        .open_docs
                        .iter()
                        .find(|d| d.notebook.id == m.id)
                        .map_or("", |d| d.notebook.flow_text.as_str());
                    (m.title.as_str(), body)
                })
                .collect();
            let ranked = crate::engine::memory_graph::hybrid_search_notes(&pairs, &needle, MAX_RESULTS - results.len());
            for (idx, _) in ranked {
                if results.len() >= MAX_RESULTS { break; }
                let meta = active_nbs[idx];
                results.push(("Notebook", Cow::Borrowed(meta.title.as_str()), Action::OpenNotebook(meta.id)));
            }
        } else {
            for meta in active_nbs {
                if results.len() >= MAX_RESULTS { break; }
                push_if_match(&mut results, "Notebook", Cow::Borrowed(meta.title.as_str()), Action::OpenNotebook(meta.id), &needle);
            }
        }
    }

    let mut chosen_action: Option<Action> = None;
    let mut pending_thumbnail = None;
    let sel_id = egui::Id::new("notesys_cmd_palette_sel");
    let mut sel_pos = ctx.data(|d| d.get_temp::<usize>(sel_id)).unwrap_or(0);
    let mut nav_moved = false;
    if !results.is_empty() {
        sel_pos = sel_pos.min(results.len() - 1);
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) {
            sel_pos = (sel_pos + 1) % results.len();
            nav_moved = true;
        }
        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) {
            sel_pos = (sel_pos + results.len() - 1) % results.len();
            nav_moved = true;
        }
        ctx.data_mut(|d| d.insert_temp(sel_id, sel_pos));
    } else {
        sel_pos = 0;
    }

    let screen = ctx.screen_rect();
    let palette_w = (screen.width() - 48.0).clamp(320.0, 544.0);
    let list_max_h = (screen.height() * 0.44).clamp(160.0, 320.0);
    let top_y = (screen.height() * 0.10).clamp(48.0, 88.0);

    let area = egui::Area::new(egui::Id::new("notesys_cmd_palette_area"))
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, top_y))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 24, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                ui.set_width(palette_w);
                ui.horizontal(|ui| {
                    super::icons::paint_icon(
                        ui.painter(),
                        egui::Rect::from_min_size(ui.cursor().min + Vec2::new(0.0, 4.0), Vec2::splat(16.0)),
                        super::icons::IconKind::Search,
                        text_muted(),
                    );
                    ui.add_space(22.0);
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut query)
                            .frame(false)
                            .hint_text("Search notebooks, Knowledge, Pages, Settings…")
                            .desired_width((ui.available_width() - 96.0).max(120.0)),
                    );
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Command Palette search"));
                    if PALETTE_JUST_OPENED.swap(false, Ordering::Relaxed) {
                        resp.request_focus();
                    }
                    super::nsm::keycap(ui, "Ctrl+K");
                    super::nsm::keycap(ui, "ESC");
                });
                ui.add_space(4.0);
                let scope_queries = ["", "Navigation", "Knowledge", "Focus", "System"];
                let mut scope_idx = scope_queries
                    .iter()
                    .position(|q| (q.is_empty() && needle.is_empty()) || (!q.is_empty() && needle == q.to_ascii_lowercase()))
                    .unwrap_or(0);
                if super::nsm::tabs(
                    ui,
                    egui::Id::new("cmd_palette_scope_tabs"),
                    &mut scope_idx,
                    &["All", "Pages", "Knowledge", "Focus", "System"],
                ) {
                    query = scope_queries[scope_idx].to_owned();
                }
                if ctx.input(|i| i.key_pressed(Key::Enter))
                    && let Some((_, _, act)) = results.get(sel_pos).or_else(|| results.first())
                {
                    chosen_action = Some(*act);
                }
                if let Some(conv) = super::kokonut_suite::eval_student_unit_query(&query) {
                    ui.add_space(6.0);
                    Frame::new()
                        .fill(accent_color().gamma_multiply(0.14))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(12, 8))
                        .stroke(Stroke::new(1.0_f32, accent_color().gamma_multiply(0.35)))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("CONVERT").size(10.5).family(mono_family()).color(accent_color()));
                                ui.add_space(8.0);
                                ui.label(RichText::new(&conv).size(14.0).family(mono_family()).strong().color(text_primary()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Copy").clicked() {
                                        ui.ctx().copy_text(conv.clone());
                                    }
                                });
                            });
                        });
                }
                ui.add_space(8.0);
                super::nsm::divider(ui, None);
                ui.add_space(4.0);
                let mut hovered_notebook = None;
                egui::ScrollArea::vertical().max_height(list_max_h).show(ui, |ui| {
                    if results.is_empty()
                        && super::nsm::empty_state(
                            ui,
                            super::icons::IconKind::Search,
                            "No matching commands",
                            "Try another keyword or clear your filter to view all tools and notebooks.",
                            Some("Clear filter"),
                        )
                    {
                        query.clear();
                    }
                    for (row_pos, (cat, title, action)) in results.iter().enumerate() {
                        let is_sel = row_pos == sel_pos;
                        let row_resp = Frame::new()
                            .fill(if is_sel { sidebar_active() } else { Color32::TRANSPARENT })
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(12, 8))
                            .stroke(if is_sel {
                                Stroke::new(1.0_f32, accent_color().gamma_multiply(0.38))
                            } else {
                                Stroke::NONE
                            })
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    Frame::new()
                                        .fill(accent_color().gamma_multiply(0.14))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(8, 2))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(*cat)
                                                    .size(10.5)
                                                    .family(mono_family())
                                                    .color(accent_color()),
                                            );
                                        });
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(title.as_ref())
                                            .size(13.0)
                                            .family(if is_sel {
                                                semibold_family()
                                            } else {
                                                egui::FontFamily::Proportional
                                            })
                                            .color(text_primary()),
                                    );
                                });
                            });
                        if is_sel {
                            let r = row_resp.response.rect;
                            let rail = egui::Rect::from_min_size(
                                egui::pos2(r.left() + 4.0, r.center().y - 8.0),
                                Vec2::new(3.0, 16.0),
                            );
                            ui.painter().rect_filled(rail, 2.0_f32, accent_color());
                            if nav_moved {
                                row_resp.response.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                        let response = row_resp.response.interact(egui::Sense::click());
                        if !nav_moved && response.hovered() && let Action::OpenNotebook(id) = action {
                            hovered_notebook = Some(*id);
                        }
                        if response.clicked() {
                            chosen_action = Some(*action);
                        }
                    }
                });
                let preview = hovered_notebook.or_else(|| match results.get(sel_pos).map(|row| row.2) {
                    Some(Action::OpenNotebook(id)) => Some(id),
                    _ => None,
                });
                if let Some(meta) = preview.and_then(|id| app.library.notebooks.iter().find(|meta| meta.id == id)) {
                    use super::nsm::{ButtonVariant, ControlStatus};
                    let stamp = meta.modified_at.timestamp();
                    let cached = (!meta.locked).then(|| app.lib_thumbs.get(&meta.id))
                        .flatten().filter(|(revision, _)| *revision == stamp);
                    super::nsm::card(ui, None, None, |ui| {
                        ui.horizontal(|ui| {
                            if let Some((_, Some(texture))) = cached {
                                ui.add(egui::Image::new((texture.id(), egui::vec2(50.0, 68.0))));
                            } else if !meta.locked && cached.is_none() {
                                pending_thumbnail = Some((meta.id, stamp));
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&meta.title).strong());
                                let pages = format!("{} pages", meta.page_count);
                                super::nsm::status_badge(ui, ControlStatus::Idle,
                                    if meta.locked { "Password protected" } else { &pages });
                                if super::nsm::button(ui, (meta.id, "preview_open"), None,
                                    "Open notebook", ButtonVariant::Secondary, 28.0).clicked()
                                {
                                    chosen_action = Some(Action::OpenNotebook(meta.id));
                                }
                            });
                        });
                    });
                }
                super::nsm::command_palette_footer(ui, results.len());
            });
        });
    super::motion::pop_layer(
        ctx,
        area.response.layer_id,
        egui::Id::new("cmd_palette_bouncy_enter"),
        egui::Pos2::new(screen.center().x, top_y + 40.0),
        0.90,
    );
    if ctx.input(|i| i.pointer.any_pressed())
        && ctx.pointer_interact_pos().is_some_and(|p| !area.response.rect.contains(p))
    {
        close = true;
    }

    drop(results);
    if let Some((id, stamp)) = pending_thumbnail {
        app.request_thumbnail(ctx, id, stamp);
    }
    if let Some(action) = chosen_action {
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
            Action::OpenFocusFlightTheater => {
                app.study.flight.open_theater();
            }
            Action::ToggleAudioRecording => {
                if app.screen == AppScreen::Workspace && !app.open_docs.is_empty() {
                    app.right_drawer = if app.right_drawer == super::state::RightDrawer::Audio {
                        super::state::RightDrawer::None
                    } else {
                        super::state::RightDrawer::Audio
                    };
                } else {
                    app.toggle_dictation();
                }
            }
            Action::ToggleDictation => app.toggle_dictation(),
            Action::NewCalendarEvent => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Knowledge;
                app.knowledge_tab = KnowledgeTab::Calendar;
                super::knowledge_calendar::open_new_event_modal(ctx);
            }
            Action::ImportIcs => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Knowledge;
                app.knowledge_tab = KnowledgeTab::Calendar;
                super::knowledge_calendar::import_ics_via_dialog(ctx, app);
            }
            Action::ExportIcs => {
                super::knowledge_calendar::export_ics_via_dialog(ctx, app);
            }
            Action::NewTextDocument => {
                let nb = crate::model::document::Notebook::new_text_document("Untitled Text Document", app.current_folder_id);
                app.create_and_open_notebook(nb, crate::model::archive::NotebookAssets::default());
            }
            Action::NewNotebook => {
                let nb = crate::model::document::Notebook::new(
                    "Untitled Notebook",
                    app.current_folder_id,
                    crate::model::document::CoverStyle::Navy,
                    crate::model::document::PaperSize::A4,
                    crate::model::document::PaperTemplate::RuledNarrow,
                    crate::model::document::PaperTheme::White,
                );
                app.create_and_open_notebook(nb, crate::model::archive::NotebookAssets::default());
            }
            Action::NewWhiteboard => {
                let mut nb = crate::model::document::Notebook::new(
                    "Untitled Whiteboard",
                    app.current_folder_id,
                    crate::model::document::CoverStyle::Navy,
                    crate::model::document::PaperSize::A4,
                    crate::model::document::PaperTemplate::Dotted,
                    crate::model::document::PaperTheme::White,
                );
                nb.kind = crate::model::document::DocumentKind::Whiteboard;
                app.create_and_open_notebook(nb, crate::model::archive::NotebookAssets::default());
            }
            Action::NewKnowledgeNote => {
                let mut nb = crate::model::document::Notebook::new_text_document(
                    format!("Note {}", chrono::Local::now().format("%H:%M")),
                    app.current_folder_id,
                );
                nb.tags.push("knowledge".to_owned());
                app.create_and_open_notebook(nb, crate::model::archive::NotebookAssets::default());
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Knowledge;
                app.knowledge_tab = KnowledgeTab::Blocks;
            }
            Action::ToggleSidebar => {
                app.sidebar_open = !app.sidebar_open;
            }
            Action::FindInDocument => {
                if let Some(doc) = app.active_doc_mut() {
                    doc.doc_search_open = !doc.doc_search_open;
                }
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
                app.notify(if app.tools.low_power {
                    "Low-Power Mode enabled"
                } else {
                    "Standard Performance Mode enabled"
                });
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
                    doc.insert_space_divider_y = if doc.insert_space_divider_y.is_some() {
                        None
                    } else {
                        Some(mid)
                    };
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
                    doc.view_rotation_deg = if deg == 0.0 {
                        0.0
                    } else {
                        (doc.view_rotation_deg + deg).rem_euclid(360.0)
                    };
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
                app.notify(if app.tools.theme_mode == 2 {
                    "Dark mode enabled"
                } else {
                    "Light mode enabled"
                });
            }
            Action::LibraryHome => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Documents;
            }
            Action::SavedForLater => {
                app.screen = AppScreen::Library;
                app.library_section = LibrarySection::Favorites;
            }
            Action::Settings => app.settings_open = true,
            Action::HelpFaqs => super::help_faqs::open(),
        }
        close = true;
    }

    ctx.data_mut(|d| d.insert_temp(query_id, query));
    if close {
        PALETTE_OPEN.store(false, Ordering::Relaxed);
    }
}
