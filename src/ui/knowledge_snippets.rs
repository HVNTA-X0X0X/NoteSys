//! massCode & snippets.ch inspired Code Snippet Manager integrated natively with NoteSys NSM UI.
//!
//! Aggregates every `BlockKind::Code` block across open Knowledge notes AND supports dedicated
//! multi-language snippets that can be edited, copied in 1 click (`nsm::copy_button`), or inserted
//! straight into the active Knowledge page.

use egui::{CornerRadius, Frame, Id, Margin, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
use notesys_design_system::tokens::ObsidianNotionPalette;
use uuid::Uuid;

use crate::model::document::{BlockKind, PageBlock};

use super::icons::IconKind;
use super::nsm::{self, ButtonVariant};
use super::state::NoteSysApp;
use super::theme::*;

pub const SNIPPET_LANGUAGES: [&str; 8] = [
    "Rust",
    "Python",
    "TypeScript",
    "LaTeX",
    "SQL",
    "Shell",
    "JSON",
    "Plain",
];

#[derive(Clone, Debug)]
struct LocalSnippet {
    id: Uuid,
    title: String,
    language: String,
    code: String,
}

#[derive(Clone, Debug)]
struct SnippetView {
    id: Uuid,
    title: String,
    language: String,
    code: String,
    source_doc_idx: Option<usize>,
    source_page_idx: usize,
    source_block_idx: usize,
    source_doc_title: String,
}

fn default_snippets() -> Vec<LocalSnippet> {
    vec![
        LocalSnippet {
            id: Uuid::from_u128(0x5A19_0001),
            title: "Damped Harmonic Spring (Rust)".to_owned(),
            language: "Rust".to_owned(),
            code: "pub fn step_spring(v: &mut f32, vel: &mut f32, target: f32, k: f32, d: f32, dt: f32) {\n    let acc = (target - *v) * k - *vel * d;\n    *vel += acc * dt;\n    *v += *vel * dt;\n}".to_owned(),
        },
        LocalSnippet {
            id: Uuid::from_u128(0x5A19_0002),
            title: "Kinematics Summary (LaTeX)".to_owned(),
            language: "LaTeX".to_owned(),
            code: "s(t) = s_0 + v_0 t + \\frac{1}{2} a t^2\nv^2 = v_0^2 + 2 a \\Delta s".to_owned(),
        },
        LocalSnippet {
            id: Uuid::from_u128(0x5A19_0003),
            title: "Active Tasks Query (SQL)".to_owned(),
            language: "SQL".to_owned(),
            code: "SELECT title, status, due_date\nFROM notes\nWHERE status != 'Done'\nORDER BY due_date ASC;".to_owned(),
        },
    ]
}

fn normalize_lang(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Rust".to_owned();
    }
    for &lang in &SNIPPET_LANGUAGES {
        if lang.eq_ignore_ascii_case(trimmed) {
            return lang.to_owned();
        }
    }
    trimmed.to_owned()
}

pub fn show_snippets_panel(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    obs: ObsidianNotionPalette,
    pane_h: f32,
) -> Option<Uuid> {
    let mut jump_to_doc: Option<Uuid> = None;

    let store_id = Id::new("kb_nsm_local_snippets");
    let sel_id = Id::new("kb_nsm_selected_snippet");
    let filter_id = Id::new("kb_nsm_snippet_filter");
    let lang_id = Id::new("kb_nsm_snippet_lang");

    let mut locals = ui.ctx().data(|d| d.get_temp::<Vec<LocalSnippet>>(store_id)).unwrap_or_else(default_snippets);
    let mut filter = ui.ctx().data(|d| d.get_temp::<String>(filter_id)).unwrap_or_default();
    let mut lang_filter = ui.ctx().data(|d| d.get_temp::<String>(lang_id)).unwrap_or_else(|| "All".to_owned());
    let mut selected_id = ui.ctx().data(|d| d.get_temp::<Option<Uuid>>(sel_id)).flatten();

    // Aggregate all `BlockKind::Code` blocks from open docs + local workspace snippets
    let mut items: Vec<SnippetView> = Vec::new();
    for (di, doc) in app.open_docs.iter().enumerate() {
        for (pi, page) in doc.notebook.pages.iter().enumerate() {
            for (bi, blk) in page.blocks.iter().enumerate() {
                if blk.kind == BlockKind::Code {
                    let first_line = blk
                        .text
                        .lines()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("Untitled Code Block")
                        .trim()
                        .trim_start_matches("//")
                        .trim_start_matches('#')
                        .trim();
                    let title = if first_line.chars().count() > 38 {
                        format!("{}…", first_line.chars().take(38).collect::<String>())
                    } else {
                        first_line.to_owned()
                    };
                    items.push(SnippetView {
                        id: blk.id,
                        title,
                        language: normalize_lang(&blk.detail),
                        code: blk.text.clone(),
                        source_doc_idx: Some(di),
                        source_page_idx: pi,
                        source_block_idx: bi,
                        source_doc_title: doc.notebook.title.clone(),
                    });
                }
            }
        }
    }
    for loc in &locals {
        items.push(SnippetView {
            id: loc.id,
            title: loc.title.clone(),
            language: normalize_lang(&loc.language),
            code: loc.code.clone(),
            source_doc_idx: None,
            source_page_idx: 0,
            source_block_idx: 0,
            source_doc_title: "Snippet Library".to_owned(),
        });
    }

    // Header bar
    ui.horizontal(|ui| {
        ui.label(RichText::new("Code Snippets").size(20.0).family(semibold_family()).color(text_primary()));
        ui.add_space(4.0);
        ui.label(RichText::new(format!("{} total", items.len())).size(12.0).color(text_muted()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if nsm::button(ui, "kb_snip_new", Some(IconKind::Plus), "New Snippet", ButtonVariant::Primary, 28.0).clicked() {
                let id = Uuid::new_v4();
                let lang = if lang_filter == "All" { "Rust".to_owned() } else { lang_filter.clone() };
                locals.insert(
                    0,
                    LocalSnippet {
                        id,
                        title: "New Snippet".to_owned(),
                        language: lang.clone(),
                        code: String::new(),
                    },
                );
                items.insert(
                    0,
                    SnippetView {
                        id,
                        title: "New Snippet".to_owned(),
                        language: lang,
                        code: String::new(),
                        source_doc_idx: None,
                        source_page_idx: 0,
                        source_block_idx: 0,
                        source_doc_title: "Snippet Library".to_owned(),
                    },
                );
                filter.clear();
                selected_id = Some(id);
            }
        });
    });
    ui.add_space(8.0);

    // Filter + Language pill bar
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        Frame::new()
            .fill(token_color(obs.surface_elevated))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0_f32, token_color(obs.border)))
            .show(ui, |ui| {
                ui.add(egui::TextEdit::singleline(&mut filter).frame(false).hint_text("Search snippets…").desired_width(180.0));
            });
        for lang in std::iter::once("All").chain(SNIPPET_LANGUAGES.iter().copied()) {
            let active = lang_filter.eq_ignore_ascii_case(lang);
            if super::widgets::tool_chip(ui, lang, active).clicked() {
                lang_filter = lang.to_owned();
            }
        }
    });
    ui.add_space(8.0);

    let q = filter.trim().to_ascii_lowercase();
    let visible: Vec<&SnippetView> = items
        .iter()
        .filter(|s| {
            let lang_ok = lang_filter == "All" || s.language.eq_ignore_ascii_case(&lang_filter);
            let q_ok = q.is_empty()
                || s.title.to_ascii_lowercase().contains(&q)
                || s.code.to_ascii_lowercase().contains(&q)
                || s.language.to_ascii_lowercase().contains(&q)
                || s.source_doc_title.to_ascii_lowercase().contains(&q);
            lang_ok && q_ok
        })
        .collect();

    if selected_id.is_none_or(|id| !visible.iter().any(|s| s.id == id)) {
        selected_id = visible.first().map(|s| s.id);
    }

    let body_h = (pane_h - 190.0).max(200.0);
    let avail_w = ui.available_width().max(240.0);
    let stacked = avail_w < 520.0;
    let list_w = if stacked {
        (avail_w - 16.0).max(180.0)
    } else {
        (avail_w * 0.34).clamp(180.0, 260.0)
    };
    let list_h = if stacked { 148.0 } else { body_h };
    let editor_w = if stacked {
        (avail_w - 24.0).max(180.0)
    } else {
        (avail_w - list_w - 24.0).max(200.0)
    };
    let editor_h = if stacked { (body_h - list_h - 12.0).max(180.0) } else { body_h };

    let mut delete_local: Option<Uuid> = None;
    let mut insert_into_page: Option<(String, String)> = None;
    let mut edit_doc_block: Option<(usize, usize, usize, String, String)> = None;

    {
    let render_list = |ui: &mut Ui, selected_id: &mut Option<Uuid>| {
        Frame::new()
            .fill(card_fill())
            .stroke(Stroke::new(1.0_f32, border_subtle()))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(list_w, list_h));
                ScrollArea::vertical()
                    .id_salt("kb_snip_list")
                    .max_height((list_h - 8.0).max(100.0))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        if visible.is_empty() {
                            ui.label(RichText::new("No matching snippets.").size(12.0).color(text_muted()));
                        }
                        for sn in &visible {
                            ui.push_id(sn.id, |ui| {
                                let is_sel = *selected_id == Some(sn.id);
                                let lines = sn.code.lines().count().max(1);
                                let r_resp = Frame::new()
                                    .fill(if is_sel { accent_color().gamma_multiply(0.14) } else { fill_soft() })
                                    .stroke(Stroke::new(1.0_f32, if is_sel { accent_color() } else { border_subtle() }))
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(8, 8))
                                    .show(ui, |ui| {
                                        ui.set_min_width((list_w - 28.0).max(120.0));
                                        let display_title = if sn.title.trim().is_empty() { "Untitled Snippet" } else { sn.title.as_str() };
                                        ui.label(RichText::new(display_title).size(12.5).family(semibold_family()).color(text_primary()));
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new(&sn.language).size(10.5).strong().color(accent_color()));
                                            ui.label(RichText::new(format!("· {lines}L · {}", sn.source_doc_title)).size(10.5).color(text_muted()));
                                        });
                                    })
                                    .response;
                                if r_resp.interact(Sense::click()).clicked() {
                                    *selected_id = Some(sn.id);
                                }
                            });
                        }
                    });
            });
    };

    let mut render_editor = |ui: &mut Ui, selected_id: Option<Uuid>| {
        Frame::new()
            .fill(card_fill())
            .stroke(Stroke::new(1.0_f32, border_subtle()))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_size(Vec2::new(editor_w, editor_h));
                if let Some(sel) = selected_id.and_then(|id| visible.iter().find(|s| s.id == id).copied()) {
                    let is_local = sel.source_doc_idx.is_none();
                    let mut title_buf = sel.title.clone();
                    let mut lang_buf = sel.language.clone();
                    let mut code_buf = sel.code.clone();
                    let mut changed = false;

                    ui.horizontal_wrapped(|ui| {
                        if is_local {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut title_buf)
                                        .id(Id::new(("kb_snip_title", sel.id)))
                                        .frame(false)
                                        .font(egui::FontId::new(16.0, semibold_family()))
                                        .desired_width((editor_w - 220.0).max(120.0)),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        } else {
                            ui.label(RichText::new(&sel.title).size(15.5).family(semibold_family()).color(text_primary()));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let _ = nsm::copy_button(ui, Id::new(("kb_snip_cp", sel.id)), &code_buf, "Copy");
                            if app.active_doc().is_some()
                                && nsm::button(ui, ("kb_snip_ins", sel.id), Some(IconKind::Plus), "Insert", ButtonVariant::Secondary, 28.0)
                                    .on_hover_text("Insert as a Code Block on the active Knowledge page")
                                    .clicked()
                            {
                                insert_into_page = Some((lang_buf.clone(), code_buf.clone()));
                            }
                            if let Some(di) = sel.source_doc_idx
                                && let Some(doc) = app.open_docs.get(di)
                                && nsm::button(ui, ("kb_snip_src", sel.id), Some(IconKind::Page), "Open Note", ButtonVariant::Ghost, 28.0).clicked()
                            {
                                jump_to_doc = Some(doc.notebook.id);
                            } else if is_local && nsm::button(ui, ("kb_snip_del", sel.id), None, "Delete", ButtonVariant::Ghost, 28.0).clicked() {
                                delete_local = Some(sel.id);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Language:").size(11.5).color(text_muted()));
                        egui::ComboBox::from_id_salt(("kb_snip_lang_cb", sel.id))
                            .selected_text(lang_buf.clone())
                            .width(108.0)
                            .show_ui(ui, |ui| {
                                for &l in &SNIPPET_LANGUAGES {
                                    if ui.selectable_label(lang_buf.eq_ignore_ascii_case(l), l).clicked() {
                                        lang_buf = l.to_owned();
                                        changed = true;
                                    }
                                }
                            });
                        ui.label(RichText::new(format!("· {} lines · {}", code_buf.lines().count().max(1), sel.source_doc_title)).size(11.5).color(text_muted()));
                    });
                    ui.add_space(8.0);

                    Frame::new()
                        .fill(fill_soft())
                        .stroke(Stroke::new(1.0_f32, border_subtle()))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(8))
                        .show(ui, |ui| {
                            ScrollArea::vertical()
                                .id_salt(("kb_snip_code_scroll", sel.id))
                                .max_height((editor_h - 110.0).max(100.0))
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if ui
                                        .add(
                                            egui::TextEdit::multiline(&mut code_buf)
                                                .id(Id::new(("kb_snip_code", sel.id)))
                                                .code_editor()
                                                .frame(false)
                                                .desired_width((editor_w - 44.0).max(140.0))
                                                .desired_rows(10),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                });
                        });

                    if changed {
                        if let Some(di) = sel.source_doc_idx {
                            edit_doc_block = Some((di, sel.source_page_idx, sel.source_block_idx, lang_buf, code_buf));
                        } else if let Some(loc) = locals.iter_mut().find(|x| x.id == sel.id) {
                            loc.title = title_buf;
                            loc.language = lang_buf;
                            loc.code = code_buf;
                        }
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(RichText::new("Select a snippet or click + New Snippet.").size(13.0).color(text_muted()));
                    });
                }
            });
    };

    if stacked {
        render_list(ui, &mut selected_id);
        ui.add_space(8.0);
        render_editor(ui, selected_id);
    } else {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            render_list(ui, &mut selected_id);
            render_editor(ui, selected_id);
        });
    }
    }

    if let Some((di, pi, bi, lang, code)) = edit_doc_block
        && let Some(doc) = app.open_docs.get_mut(di)
        && let Some(page) = doc.notebook.pages.get_mut(pi)
        && let Some(blk) = page.blocks.get_mut(bi)
    {
        blk.detail = lang;
        blk.text = code;
        doc.notebook.touch();
        doc.dirty = true;
    }

    if let Some((lang, code)) = insert_into_page
        && let Some(doc) = app.active_doc_mut()
    {
        let pi = doc.active_page.min(doc.notebook.pages.len().saturating_sub(1));
        if let Some(page) = doc.notebook.pages.get_mut(pi) {
            let mut blk = PageBlock::new(BlockKind::Code);
            blk.detail = lang;
            blk.text = code;
            page.blocks.push(blk);
            doc.notebook.touch();
            doc.dirty = true;
            app.notify("Inserted snippet into active Knowledge page");
        }
    }

    if let Some(del_id) = delete_local {
        locals.retain(|x| x.id != del_id);
        if selected_id == Some(del_id) {
            selected_id = None;
        }
    }

    ui.ctx().data_mut(|d| {
        d.insert_temp(store_id, locals);
        d.insert_temp(filter_id, filter);
        d.insert_temp(lang_id, lang_filter);
        d.insert_temp(sel_id, selected_id);
    });

    jump_to_doc
}
