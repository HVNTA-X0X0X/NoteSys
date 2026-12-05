//! Visual Document Time Machine (C002 / F320):
//! Inspect object-level diffs against earlier revisions of the active page and restore any single
//! deleted/modified stroke, text box, shape, or image without rolling back newer unrelated edits.

use std::sync::atomic::{AtomicBool, Ordering};

use egui::{Align2, Key, Margin, RichText, Vec2};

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
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                ui.set_width(540.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Page {page_num} History"))
                            .size(15.0)
                            .family(semibold_family())
                            .color(text_primary()),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if super::nsm::close_button(ui, "tm_close", "Close").clicked() {
                            close = true;
                        }
                        super::nsm::keycap(ui, "ESC");
                    });
                });
                ui.label(
                    RichText::new("Restore a single stroke, text box, shape, or image from an earlier snapshot while keeping newer edits.")
                        .size(12.0)
                        .color(text_muted()),
                );
                super::nsm::divider(ui, None);
                ui.add_space(4.0);
                if snap_count == 0 {
                    super::nsm::empty_state(
                        ui,
                        super::icons::IconKind::Clock,
                        "No snapshots yet",
                        "Snapshots appear automatically as you edit this page.",
                        None,
                    );
                } else {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Snapshot {} of {}", rev_idx + 1, snap_count))
                                .size(12.0)
                                .family(mono_family())
                                .color(text_secondary()),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_enabled_ui(rev_idx + 1 < snap_count, |ui| {
                                if super::nsm::button(ui, "tm_older", None, "Older", super::nsm::ButtonVariant::Secondary, 26.0).clicked() {
                                    rev_idx += 1;
                                }
                            });
                            ui.add_enabled_ui(rev_idx > 0, |ui| {
                                if super::nsm::button(ui, "tm_newer", None, "Newer", super::nsm::ButtonVariant::Secondary, 26.0).clicked() {
                                    rev_idx -= 1;
                                }
                            });
                        });
                    });
                    super::nsm::timeline(ui, &[("Current page", "Live"), ("Selected snapshot", if rev_idx == 0 { "Latest" } else { "Earlier" })], 1);
                    super::nsm::divider(ui, None);
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        if diffs.is_empty() {
                            super::nsm::empty_state(
                                ui,
                                super::icons::IconKind::Check,
                                "No differences",
                                "This snapshot matches the current page.",
                                None,
                            );
                        }
                        for (di, item) in diffs.iter().enumerate() {
                            ui.horizontal(|ui| {
                                super::widgets::status_pill(ui, item.kind_label(), accent_color());
                                ui.label(RichText::new(item.summary()).size(12.5).color(text_primary()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if super::nsm::button(
                                        ui,
                                        ("tm_restore", di),
                                        Some(super::icons::IconKind::Undo),
                                        "Restore",
                                        super::nsm::ButtonVariant::Secondary,
                                        26.0,
                                    )
                                    .clicked()
                                    {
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
