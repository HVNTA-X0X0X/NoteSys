//! Visual Document Time Machine (C002 / F320):
//! Inspect object-level diffs against earlier revisions of the active page and restore any single
//! deleted/modified stroke, text box, shape, or image without rolling back newer unrelated edits.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, RichText, Stroke, Vec2};

use crate::engine::undo::{ObjectDiffItem, diff_page_objects, restore_single_object};
use super::state::NoteSysApp;
use super::theme::*;

static OPEN: AtomicBool = AtomicBool::new(false);

pub fn open() {
    OPEN.store(true, Ordering::Relaxed);
}

pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !OPEN.load(Ordering::Relaxed) {
        return;
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        OPEN.store(false, Ordering::Relaxed);
        return;
    }

    let rev_idx_id = egui::Id::new("notesys_time_machine_rev_idx");
    let mut rev_idx: usize = ctx.data(|d| d.get_temp(rev_idx_id)).unwrap_or(0);
    let mut close = false;
    let mut restore_item: Option<ObjectDiffItem> = None;

    let (page_num, snap_count, diffs) = if let Some(doc) = app.active_doc()
        && let Some(cur_page) = doc.notebook.pages.get(doc.active_page)
    {
        let snaps = doc.undo.snapshots_for_page(cur_page.id);
        let count = snaps.len();
        if count > 0 {
            rev_idx = rev_idx.min(count - 1);
            (doc.active_page + 1, count, diff_page_objects(snaps[rev_idx], cur_page))
        } else {
            (doc.active_page + 1, 0, Vec::new())
        }
    } else {
        (0, 0, Vec::new())
    };

    egui::Area::new(egui::Id::new("notesys_time_machine_modal"))
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(bg_popover())
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(16))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .shadow(egui::Shadow {
                    offset: [0, 14],
                    blur: 36,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                })
                .show(ui, |ui| {
                    ui.set_width(540.0);
                    ui.horizontal(|ui| {
                        ui.strong(RichText::new(format!("Document Time Machine — Page {page_num}")).size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                close = true;
                            }
                        });
                    });
                    ui.weak("Restore a single stroke, text box, shape, or image from an earlier revision while keeping newer edits.");
                    ui.add_space(8.0);
                    if snap_count == 0 {
                        ui.weak("No earlier snapshots recorded for this page yet. Make an edit and snapshots will appear here.");
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(format!("Revision {} of {} (newest → oldest)", rev_idx + 1, snap_count));
                            if ui.add_enabled(rev_idx > 0, egui::Button::new("Newer")).clicked() {
                                rev_idx -= 1;
                            }
                            if ui.add_enabled(rev_idx + 1 < snap_count, egui::Button::new("Older")).clicked() {
                                rev_idx += 1;
                            }
                        });
                        ui.separator();
                        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                            if diffs.is_empty() {
                                ui.weak("No object-level differences between this revision and the current page.");
                            }
                            for item in &diffs {
                                ui.horizontal(|ui| {
                                    super::widgets::status_pill(ui, item.kind_label(), accent_color());
                                    ui.label(item.summary());
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button("Restore Object").clicked() {
                                            restore_item = Some(item.clone());
                                        }
                                    });
                                });
                                ui.add_space(4.0);
                            }
                        });
                    }
                });
        });

    if let Some(item) = restore_item
        && let Some(doc) = app.active_doc_mut()
        && doc.active_page < doc.notebook.pages.len()
    {
        let p = doc.active_page;
        doc.push_undo_snapshot(p);
        restore_single_object(&mut doc.notebook.pages[p], &item);
        doc.invalidate_quadtree(p);
        doc.notebook.touch();
        doc.dirty = true;
        app.notify(format!("Restored {} from Time Machine", item.kind_label()));
    }

    ctx.data_mut(|d| d.insert_temp(rev_idx_id, rev_idx));
    if close {
        OPEN.store(false, Ordering::Relaxed);
    }
}
