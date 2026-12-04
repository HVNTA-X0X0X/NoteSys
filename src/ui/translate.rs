//! Accessible Translate sheet matching NoteSys's Settings modal format.

use egui::{Color32, RichText, Vec2};
use uuid::Uuid;

use crate::engine::translate::Lang;
use crate::model::ink::{RgbaColor, TextBox};

use super::icons::IconKind;
use super::state::NoteSysApp;
use super::theme::*;
use super::widgets::{action_button, dropdown, group, section_label, settings_sheet};

pub fn show_translate_sheet(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.translate_open {
        return;
    }

    let sel_text = app.selected_pdf_text.trim().to_string();
    let active_page_text = app.active_doc().and_then(|d| {
        d.notebook
            .pages
            .get(d.active_page)
            .map(|p| p.searchable_text().trim().to_string())
    });

    let mut run_translate = false;
    let out = settings_sheet(ctx, "translate_sheet", "Translate", "Done", 580.0, 620.0, |ui| {
        section_label(ui, "Languages");
        group(ui, "", "", |ui| {
            super::widgets::row_icon(ui, true, Some(IconKind::Translate), "From", |ui| {
                let items: Vec<(Lang, &'static str)> = Lang::ALL_SOURCE.iter().map(|&l| (l, l.label())).collect();
                dropdown(ui, "tr_from_lang", app.translate_from.label(), &mut app.translate_from, &items);
            });
            super::widgets::row_icon(ui, false, Some(IconKind::Translate), "To", |ui| {
                let items: Vec<(Lang, &'static str)> = Lang::ALL_TARGET.iter().map(|&l| (l, l.label())).collect();
                dropdown(ui, "tr_to_lang", app.translate_to.label(), &mut app.translate_to, &items);
            });
            super::widgets::row_icon(ui, false, Some(IconKind::Swap), "Direction", |ui| {
                if action_button(ui, Some(IconKind::Swap), "Swap Languages", false).clicked()
                    && app.translate_from != Lang::Auto
                {
                    std::mem::swap(&mut app.translate_from, &mut app.translate_to);
                }
            });
        });

        section_label(ui, "Source text");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if !sel_text.is_empty() && action_button(ui, Some(IconKind::TextBox), "Use Selection", false).clicked() {
                app.translate_source = sel_text.clone();
                run_translate = true;
            }
            if let Some(ref pg_txt) = active_page_text
                && !pg_txt.is_empty()
                && action_button(ui, Some(IconKind::Page), "Use Page Text", false).clicked()
            {
                app.translate_source = pg_txt.clone();
                run_translate = true;
            }
            if app.active_doc().is_some()
                && action_button(ui, Some(IconKind::Highlighter), "Mark on PDF / Page", true).clicked()
            {
                app.translate_pick_mode = true;
                app.translate_open = false;
                app.text_selection_drag = None;
            }
            if action_button(ui, Some(IconKind::Paste), "Paste", false).clicked()
                && let Ok(mut cb) = arboard::Clipboard::new()
                && let Ok(txt) = cb.get_text()
            {
                app.translate_source = txt;
            }
            if !app.translate_source.is_empty() && action_button(ui, Some(IconKind::Close), "Clear", false).clicked() {
                app.translate_source.clear();
                app.translate_output.clear();
                app.translate_error = None;
                app.translate_detected_from = None;
            }
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::multiline(&mut app.translate_source)
                .hint_text("Enter, paste, or select note/PDF text to translate\u{2026}")
                .desired_rows(4)
                .desired_width(ui.available_width()),
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let busy = app.translate.is_busy();
            let lbl = if busy { "Translating\u{2026}" } else { "Translate" };
            if ui
                .add_enabled_ui(!busy && !app.translate_source.trim().is_empty(), |ui| {
                    action_button(ui, Some(IconKind::Translate), lbl, true)
                })
                .inner
                .clicked()
            {
                run_translate = true;
            }
            if busy {
                ui.add_space(8.0);
                ui.spinner();
            }
        });

        if app.translate_from != Lang::Auto && app.translate_from == app.translate_to {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Source and target language are both {} — choose a different target language.",
                    app.translate_to.label()
                ))
                .size(FONT_SUBTITLE)
                .color(text_secondary()),
            );
        } else if app.translate_from == Lang::Auto
            && let Some(det) = app.translate_detected_from
            && det == app.translate_to
            && !app.translate_output.is_empty()
        {
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Detected {} (already in target language).",
                    det.label()
                ))
                .size(FONT_SUBTITLE)
                .color(text_secondary()),
            );
        }

        if let Some(err) = &app.translate_error {
            ui.add_space(4.0);
            ui.label(RichText::new(err).size(FONT_SUBTITLE).color(ACCENT_DANGER));
        }

        if !app.translate_output.is_empty() {
            ui.horizontal(|ui| {
                section_label(ui, "Translation");
                if app.translate_from == Lang::Auto
                    && let Some(det) = app.translate_detected_from
                {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format!("Detected: {}", det.label()))
                            .size(FONT_SUBTITLE)
                            .color(accent_color()),
                    );
                }
            });
            super::widgets::card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(&app.translate_output).size(FONT_ROW).color(text_primary())).wrap());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if action_button(ui, Some(IconKind::Copy), "Copy", false).clicked() {
                        ctx.copy_text(app.translate_output.clone());
                        app.notify("Translation copied");
                    }
                    if app.active_doc().is_some()
                        && action_button(ui, Some(IconKind::TextBox), "Insert as Note", true).clicked()
                    {
                        let out_text = app.translate_output.clone();
                        let fs = app.tools.text_font_size;
                        if let Some(doc) = app.active_doc_mut() {
                            let p = doc.active_page;
                            doc.push_undo_snapshot(p);
                            let id = Uuid::new_v4();
                            doc.notebook.pages[p].text_boxes.push(TextBox {
                                id,
                                x: 24.0,
                                y: 32.0,
                                width: 140.0,
                                height: 44.0,
                                text: out_text,
                                font_size_pt: fs,
                                color: RgbaColor::rgb(28, 30, 36),
                                background: Some(RgbaColor::new(245, 248, 255, 240)),
                                ..Default::default()
                            });
                            doc.active_text_box_id = Some(id);
                            doc.dirty = true;
                            app.notify("Inserted translation on page");
                        }
                    }
                    if action_button(ui, Some(IconKind::Speaker), "Read Aloud", false).clicked() {
                        let txt = app.translate_output.clone();
                        app.speak_text(&txt, "Translation");
                    }
                });
            });
        }
    });

    if run_translate && !app.translate_source.trim().is_empty() {
        app.translate_error = None;
        app.translate_detected_from = None;
        let _ = app.translate.submit(app.translate_source.clone(), app.translate_from, app.translate_to);
    }

    if out.done || out.cancel {
        app.translate_open = false;
    }
    let _ = Color32::WHITE;
    let _ = Vec2::ZERO;
}
