//! NSM UI Searchable FAQs & Help Drawer with fuzzy filtering and Morphicons accordion rows.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, Vec2};

use super::state::NoteSysApp;
use super::theme::*;

static HELP_OPEN: AtomicBool = AtomicBool::new(false);
static HELP_JUST_OPENED: AtomicBool = AtomicBool::new(false);

pub fn open() {
    HELP_OPEN.store(true, Ordering::Relaxed);
    HELP_JUST_OPENED.store(true, Ordering::Relaxed);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FaqCat {
    All,
    Ink,
    Text,
    Knowledge,
    Study,
    Offline,
    Shortcuts,
}

impl FaqCat {
    const ALL: &[Self] = &[
        Self::All,
        Self::Ink,
        Self::Text,
        Self::Knowledge,
        Self::Study,
        Self::Offline,
        Self::Shortcuts,
    ];

    #[allow(dead_code)]
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Ink => "Ink & Pen",
            Self::Text => "Text Docs",
            Self::Knowledge => "Knowledge",
            Self::Study => "Study & Flight",
            Self::Offline => "Sync & Offline",
            Self::Shortcuts => "Shortcuts",
        }
    }
}

struct FaqItem {
    cat: FaqCat,
    q: &'static str,
    a: &'static str,
}

const FAQS: &[FaqItem] = &[
    FaqItem {
        cat: FaqCat::Ink,
        q: "How do I customize pen pressure and palm rejection?",
        a: "Open Settings -> Calibration to tune your stylus pressure curve and palm-rejection margin, or switch nibs directly in the Ink Tool Dock.",
    },
    FaqItem {
        cat: FaqCat::Text,
        q: "How does Word-style Text Document export work?",
        a: "Ctrl+S saves the native .notes archive. Use File -> Export -> DOCX / PDF / Markdown to export formatted documents with headers, footers, and styles.",
    },
    FaqItem {
        cat: FaqCat::Knowledge,
        q: "How do I open the Obsidian-compatible Knowledge Graph & Databases?",
        a: "Select Knowledge in the Library sidebar or press Ctrl+K and type 'Knowledge' to jump to Graph, Pages & Blocks, Relational Databases, or Tasks.",
    },
    FaqItem {
        cat: FaqCat::Study,
        q: "How do Flick Card reviews and Focus Flight work together?",
        a: "Open Study Decks for spaced-repetition Flick Cards (grading stays independent of revealing). Launch Focus Flight from the top bar or Ctrl+K for timed focus sessions.",
    },
    FaqItem {
        cat: FaqCat::Offline,
        q: "Does OCR, search, and translation work completely offline?",
        a: "Yes. Apex OCR, handwriting indexing, fuzzy search, and offline translation run 100% locally. Click the Cloud icon in the top tab bar to toggle Offline mode.",
    },
    FaqItem {
        cat: FaqCat::Shortcuts,
        q: "What are the essential keyboard shortcuts?",
        a: "Ctrl+K: Command Morph · Ctrl+/: Help & Shortcuts · Ctrl+W: Close tab · Ctrl+Tab: Switch tab · Ctrl+S: Save · Ctrl+Z/Y: Undo/Redo · Ctrl+F: Find.",
    },
];

pub fn show(ctx: &egui::Context, _app: &mut NoteSysApp) {
    if !HELP_OPEN.load(Ordering::Relaxed) {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        HELP_OPEN.store(false, Ordering::Relaxed);
        return;
    }

    let query_id = egui::Id::new("notesys_help_faqs_query");
    let cat_id = egui::Id::new("notesys_help_faqs_cat");
    let exp_id = egui::Id::new("notesys_help_faqs_expanded");
    let mut query = ctx.data(|d| d.get_temp::<String>(query_id)).unwrap_or_default();
    let mut active_cat = ctx.data(|d| d.get_temp::<usize>(cat_id)).unwrap_or(0);
    let mut expanded = ctx.data(|d| d.get_temp::<Option<usize>>(exp_id)).unwrap_or(Some(0));

    let mut close = false;
    egui::Area::new(egui::Id::new("notesys_help_faqs_modal"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                ui.set_width(560.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Help & FAQs").size(16.0).family(semibold_family()).color(text_primary()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if super::nsm::close_button(ui, "faq_close", "Close").clicked() {
                            close = true;
                        }
                        super::nsm::keycap(ui, "ESC");
                    });
                });
                ui.add_space(8.0);
                let search_resp = Frame::new()
                    .fill(fill_soft())
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut query)
                                .frame(false)
                                .hint_text("Search FAQs, shortcuts, offline OCR, export…")
                                .desired_width(ui.available_width()),
                        )
                    })
                    .inner;
                search_resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Search FAQs"));
                if HELP_JUST_OPENED.swap(false, Ordering::Relaxed) {
                    search_resp.request_focus();
                }
                ui.add_space(8.0);
                let cat_labels = ["All", "Ink", "Text", "Knowledge", "Study", "Sync", "Keys"];
                let _ = super::nsm::tabs(
                    ui,
                    egui::Id::new("help_faqs_cat_tabs"),
                    &mut active_cat,
                    &cat_labels,
                );
                ui.add_space(8.0);
                super::nsm::divider(ui, None);
                ui.add_space(4.0);

                let mut clear_query = false;
                let needle = query.trim();
                let selected_cat = FaqCat::ALL.get(active_cat).copied().unwrap_or(FaqCat::All);
                egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    let mut shown = 0usize;
                    for (idx, item) in FAQS.iter().enumerate() {
                        if selected_cat != FaqCat::All && item.cat != selected_cat {
                            continue;
                        }
                        if !needle.is_empty()
                            && crate::engine::fuzzy::fuzzy_match(needle, item.q).is_none()
                            && crate::engine::fuzzy::fuzzy_match(needle, item.a).is_none()
                        {
                            continue;
                        }
                        shown += 1;
                        let is_open = expanded == Some(idx);
                        Frame::new()
                            .fill(if is_open { fill_soft() } else { Color32::TRANSPARENT })
                            .stroke(Stroke::new(1.0_f32, border_subtle()))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                let row = ui.horizontal(|ui| {
                                    ui.label(RichText::new(item.q).size(13.5).strong().color(text_primary()));
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let (cr, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
                                        super::morph_icons::paint_morph_icon(
                                            ui,
                                            cr,
                                            egui::Id::new(("faq_chev", idx)),
                                            "chevron-down",
                                            "chevron-up",
                                            is_open,
                                            text_secondary(),
                                            notesys_design_system::morph_icon::SpringPreset::SNAPPY,
                                        );
                                    });
                                });
                                if row.response.interact(egui::Sense::click()).clicked() {
                                    expanded = if is_open { None } else { Some(idx) };
                                }
                                if is_open {
                                    ui.add_space(4.0);
                                    ui.label(RichText::new(item.a).size(12.5).color(text_secondary()));
                                }
                            });
                        ui.add_space(4.0);
                    }
                    if shown == 0
                        && super::nsm::empty_state(
                            ui,
                            super::icons::IconKind::Search,
                            "No matching answers",
                            "Try another keyword or switch back to All topics.",
                            Some("Clear search"),
                        )
                    {
                        clear_query = true;
                        active_cat = 0;
                    }
                });
                if clear_query {
                    query.clear();
                }
            });
        });

    ctx.data_mut(|d| {
        d.insert_temp(query_id, query);
        d.insert_temp(cat_id, active_cat);
        d.insert_temp(exp_id, expanded);
    });
    if close {
        HELP_OPEN.store(false, Ordering::Relaxed);
    }
}
