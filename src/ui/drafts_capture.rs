//! Drafts-inspired Instant Capture & Action Router (`Ctrl+Shift+N`).
//! Opens directly to a clean blank sheet so a thought lands immediately, then routes it to a
//! Notebook, Today's Daily Note, Knowledge Inbox or Clipboard.

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, Stroke, Vec2};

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
            Frame::new()
                .fill(bg_popover())
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, accent_color().gamma_multiply(0.5)))
                .shadow(egui::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(96),
                })
                .show(ui, |ui| {
                    ui.set_width(520.0);
                    ui.horizontal(|ui| {
                        ui.strong("Quick Capture (Drafts)");
                        ui.weak("Write first, route anywhere");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut text)
                            .desired_rows(6)
                            .desired_width(f32::INFINITY)
                            .hint_text("Capture a thought, quote, task, or [[wikilink]]…"),
                    );
                    resp.request_focus();
                    ui.add_space(8.0);
                    let has_text = !text.trim().is_empty();
                    ui.horizontal_wrapped(|ui| {
                        if ui.add_enabled(has_text, egui::Button::new("→ New Text Doc")).clicked() {
                            let first_line = text.lines().next().unwrap_or("Quick Capture").trim();
                            let title = if first_line.is_empty() { "Quick Capture" } else { first_line };
                            let mut nb = Notebook::new_text_document(title, app.current_folder_id);
                            nb.workspace = app.library.active_workspace.clone();
                            nb.flow_text = text.clone();
                            app.create_and_open_notebook(nb, NotebookAssets::default());
                            text.clear();
                            close = true;
                        }
                        if ui.add_enabled(has_text, egui::Button::new("→ Handwritten .inkside")).clicked() {
                            let ws = app.library.active_workspace.clone();
                            let nb = crate::engine::inkside::parse_inkside_to_notebook(&text, "Quick Ink", app.current_folder_id, &ws);
                            app.create_and_open_notebook(nb, NotebookAssets::default());
                            text.clear();
                            close = true;
                        }
                        if ui.add_enabled(has_text, egui::Button::new("→ Knowledge Inbox")).clicked() {
                            if let Err(err) = app.knowledge_vault.append_to_inbox(&text) {
                                // Fallback: create an Inbox notebook if no vault is mounted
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
                        if ui.add_enabled(has_text, egui::Button::new("Copy")).clicked() {
                            ctx.copy_text(text.clone());
                            app.notify("Copied capture to clipboard");
                            close = true;
                        }
                    });
                });
        });

    ctx.data_mut(|d| d.insert_temp(text_id, text));
    if close {
        DRAFTS_OPEN.store(false, Ordering::Relaxed);
    }
}
