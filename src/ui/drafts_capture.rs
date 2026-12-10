//! Drafts-inspired Instant Capture & Action Router (`Ctrl+Shift+N`).
//! Opens directly to a clean blank sheet so a thought lands immediately, then routes it to a
//! Notebook, Today's Daily Note, Knowledge Inbox or Clipboard.

use egui::{Align2, CornerRadius, Frame, Key, Margin, Stroke, Vec2};

use super::state::NoteSysApp;
use super::theme::*;
use crate::model::archive::NotebookAssets;
use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};

use std::sync::atomic::{AtomicBool, Ordering};

static DRAFTS_OPEN: AtomicBool = AtomicBool::new(false);
const TEXT_ID: &str = "notesys_drafts_capture_text";

pub fn open(_ctx: &egui::Context) {
    DRAFTS_OPEN.store(true, Ordering::Relaxed);
}

pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !DRAFTS_OPEN.load(Ordering::Relaxed) {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        DRAFTS_OPEN.store(false, Ordering::Relaxed);
        return;
    }

    let text_id = egui::Id::new(TEXT_ID);
    let mut text = ctx.data(|d| d.get_temp::<String>(text_id)).unwrap_or_default();
    let mut close = false;

    egui::Area::new(egui::Id::new("notesys_drafts_capture_area"))
        .anchor(Align2::CENTER_TOP, Vec2::new(0.0, 92.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                ui.set_width(520.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Quick Capture").size(15.0).family(semibold_family()).color(text_primary()));
                    ui.label(egui::RichText::new("Write first, route anywhere").size(12.0).color(text_muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if super::nsm::close_button(ui, "drafts_close", "Close").clicked() {
                            close = true;
                        }
                        super::nsm::keycap(ui, "ESC");
                    });
                });
                super::nsm::divider(ui, None);
                ui.add_space(4.0);
                let resp = Frame::new()
                    .fill(fill_soft())
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(8))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut text)
                                .frame(false)
                                .desired_rows(6)
                                .desired_width(f32::INFINITY)
                                .hint_text("Capture a thought, quote, task, or [[wikilink]]…"),
                        )
                    })
                    .inner;
                resp.request_focus();
                ui.add_space(8.0);
                let has_text = !text.trim().is_empty();
                ui.add_enabled_ui(has_text, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if super::nsm::button(
                            ui,
                            "draft_doc",
                            Some(super::icons::IconKind::Page),
                            "New text doc",
                            super::nsm::ButtonVariant::Primary,
                            32.0,
                        )
                        .clicked()
                        {
                            let first_line = text.lines().next().unwrap_or("Quick Capture").trim();
                            let title = if first_line.is_empty() { "Quick Capture" } else { first_line };
                            let mut nb = Notebook::new_text_document(title, app.current_folder_id);
                            nb.workspace = app.library.active_workspace.clone();
                            nb.flow_text = text.clone();
                            app.create_and_open_notebook(nb, NotebookAssets::default());
                            text.clear();
                            close = true;
                        }
                        if super::nsm::button(
                            ui,
                            "draft_ink",
                            Some(super::icons::IconKind::Pen),
                            "Handwritten note",
                            super::nsm::ButtonVariant::Secondary,
                            32.0,
                        )
                        .clicked()
                        {
                            let ws = app.library.active_workspace.clone();
                            let nb = crate::engine::inkside::parse_inkside_to_notebook(&text, "Quick Ink", app.current_folder_id, &ws);
                            app.create_and_open_notebook(nb, NotebookAssets::default());
                            text.clear();
                            close = true;
                        }
                        if super::nsm::button(
                            ui,
                            "draft_inbox",
                            Some(super::icons::IconKind::Folder),
                            "Send to inbox",
                            super::nsm::ButtonVariant::Secondary,
                            32.0,
                        )
                        .clicked()
                        {
                            if let Err(err) = app.knowledge_vault.append_to_inbox(&text) {
                                let mut nb = Notebook::new(
                                    format!("Inbox {}", chrono::Local::now().format("%Y-%m-%d %H:%M")),
                                    app.current_folder_id,
                                    CoverStyle::NoCover,
                                    PaperSize::A4,
                                    PaperTemplate::Blank,
                                    PaperTheme::White,
                                );
                                nb.workspace = app.library.active_workspace.clone();
                                nb.flow_text = text.clone();
                                app.create_and_open_notebook(nb, NotebookAssets::default());
                                app.notify(format!("Saved as Inbox note ({err})"));
                            } else {
                                app.notify("Sent to Knowledge Inbox.md");
                            }
                            text.clear();
                            close = true;
                        }
                        if super::nsm::button(
                            ui,
                            "draft_copy",
                            Some(super::icons::IconKind::Copy),
                            "Copy",
                            super::nsm::ButtonVariant::Ghost,
                            32.0,
                        )
                        .clicked()
                        {
                            ctx.copy_text(text.clone());
                            app.notify("Copied capture to clipboard");
                            close = true;
                        }
                    });
                });
            });
        });

    ctx.data_mut(|d| d.insert_temp(text_id, text));
    if close {
        DRAFTS_OPEN.store(false, Ordering::Relaxed);
    }
}
