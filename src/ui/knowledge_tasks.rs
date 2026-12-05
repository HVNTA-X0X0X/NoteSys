//! OpenTodo-inspired Tasks Hub embedded cleanly into NoteSys Knowledge 2.0:
//! natural-language quick entry (`today`, `tomorrow`, `next week`, weekdays, `YYYY-MM-DD`,
//! `HH:MM`, `!high`/`!med`/`!low`, `#project`, `@daily`/`@weekly`/`@monthly`), recurring
//! auto-rescheduling, inline subtasks, `.ics` export, and unified notebook task aggregation.

use chrono::{Datelike, Local};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};

use crate::model::document::BlockKind;
use crate::model::tasks::{advance_recurrence_date, parse_quick_task, serialize_items_to_ics};
use super::state::NoteSysApp;
use super::theme::*;
use super::widgets::{status_pill, tool_chip};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum TaskFilter {
    #[default]
    All,
    Inbox,
    Today,
    Upcoming,
    Completed,
}

pub fn show_embedded(ui: &mut Ui, app: &mut NoteSysApp) {
    let filter_id = ui.id().with("kb_tasks_filter");
    let project_id = ui.id().with("kb_tasks_project");
    let draft_id = ui.id().with("kb_tasks_draft");
    let sub_draft_id = ui.id().with("kb_tasks_sub_draft");

    let mut filter = ui.data(|d| d.get_temp::<TaskFilter>(filter_id)).unwrap_or_default();
    let mut proj_filter = ui.data(|d| d.get_temp::<String>(project_id)).unwrap_or_default();
    let mut draft = ui.data(|d| d.get_temp::<String>(draft_id)).unwrap_or_default();
    let mut sub_drafts = ui
        .data(|d| d.get_temp::<std::collections::HashMap<uuid::Uuid, String>>(sub_draft_id))
        .unwrap_or_default();

    let today = Local::now().date_naive();
    let today_iso = today.format("%Y-%m-%d").to_string();

    ui.horizontal_wrapped(|ui| {
        let total_cnt = app.task_store.items.len().max(1) as f32;
        let done_cnt = app.task_store.items.iter().filter(|t| t.completed).count();
        let today_total = app.task_store.items.iter().filter(|t| t.date.as_deref() == Some(&today_iso)).count().max(1) as f32;
        let today_done = app.task_store.items.iter().filter(|t| t.completed && t.date.as_deref() == Some(&today_iso)).count() as f32;
        let flight_prog = if app.study.flight.is_active() { 0.65 } else { 1.0 };
        super::nsm::activity_ring(
            ui,
            ui.id().with("my_tasks_activity_ring"),
            [done_cnt as f32 / total_cnt, today_done / today_total, flight_prog],
            28.0,
        );
        ui.label(RichText::new("Tasks Hub").size(22.0).strong());
        let open_cnt = app.task_store.items.iter().filter(|t| !t.completed).count();
        status_pill(ui, &format!("{open_cnt} open"), accent_color());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if super::nsm::button(ui, "tasks_export_ics", Some(super::icons::IconKind::Export), "Export .ics", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                let ics = serialize_items_to_ics(&app.task_store.items, chrono::Utc::now());
                if let Some(dest) = rfd::FileDialog::new()
                    .set_file_name("notesys-tasks.ics")
                    .add_filter("iCalendar", &["ics"])
                    .save_file()
                {
                    match std::fs::write(&dest, ics) {
                        Ok(()) => app.notify(format!("Exported {}", dest.display())),
                        Err(e) => app.notify(format!("Export failed: {e}")),
                    }
                }
            }
        });
    });
    ui.add_space(6.0);
    {
        let total_tasks = app.task_store.items.len();
        let done_tasks = app.task_store.items.iter().filter(|t| t.completed).count();
        let today_all = app.task_store.items.iter().filter(|t| t.date.as_deref() == Some(&today_iso)).count();
        let today_done = app.task_store.items.iter().filter(|t| t.completed && t.date.as_deref() == Some(&today_iso)).count();
        let today_frac = if today_all == 0 {
            if total_tasks == 0 { 0.0 } else { done_tasks as f32 / total_tasks as f32 }
        } else {
            today_done as f32 / today_all as f32
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            super::nsm::checklist_ring(
                ui,
                ui.id().with("tasks_checklist_ring"),
                "Task Completion",
                done_tasks,
                total_tasks,
            );
            super::nsm::liquid_progress(
                ui,
                ui.id().with("tasks_today_liquid"),
                "Today's progress",
                today_frac,
            );
        });
    }
    ui.add_space(6.0);

    // Quick natural-language entry bar
    let mut add_now = false;
    Frame::new()
        .fill(fill_soft())
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(8))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let te = ui.add(
                    egui::TextEdit::singleline(&mut draft)
                        .hint_text("Quick task: e.g. Review chapter 4 tomorrow 14:00 !high #Study @weekly")
                        .frame(false)
                        .desired_width((ui.available_width() - 88.0).max(160.0)),
                );
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    add_now = true;
                }
                if super::nsm::button(ui, "tasks_quick_add", Some(super::icons::IconKind::Plus), "Add", if draft.trim().is_empty() { super::nsm::ButtonVariant::Secondary } else { super::nsm::ButtonVariant::Primary }, 28.0).clicked() {
                    add_now = true;
                }
            });
        });

    let mut store_dirty = false;
    if add_now && !draft.trim().is_empty() {
        let item = parse_quick_task(&draft, today);
        if !item.title.is_empty() {
            app.task_store.items.insert(0, item);
            draft.clear();
            store_dirty = true;
            app.notify("Task added");
        }
    }

    ui.add_space(6.0);
    let filter_variants = [TaskFilter::All, TaskFilter::Inbox, TaskFilter::Today, TaskFilter::Upcoming, TaskFilter::Completed];
    let mut filter_idx = filter_variants.iter().position(|&f| f == filter).unwrap_or(0);
    if super::nsm::tabs(ui, ui.id().with("tasks_filter_tabs"), &mut filter_idx, &["All", "Inbox", "Today", "Upcoming", "Completed"]) {
        filter = filter_variants[filter_idx];
    }

    // Collect distinct project tags
    let mut projects: Vec<String> = app
        .task_store
        .items
        .iter()
        .filter(|t| !t.project.trim().is_empty())
        .map(|t| t.project.trim().to_owned())
        .collect();
    projects.sort();
    projects.dedup();
    if !projects.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if tool_chip(ui, "All Projects", proj_filter.is_empty()).clicked() {
                proj_filter.clear();
            }
            for p in &projects {
                let on = proj_filter.eq_ignore_ascii_case(p);
                if tool_chip(ui, &format!("#{p}"), on).clicked() {
                    if on {
                        proj_filter.clear();
                    } else {
                        proj_filter = p.clone();
                    }
                }
            }
        });
    }

    ui.add_space(6.0);
    let mut remove_id: Option<uuid::Uuid> = None;
    let mut spawn_recurring = Vec::new();
    let mut jump_to: Option<(uuid::Uuid, Option<usize>)> = None;

    let indices: Vec<usize> = app
        .task_store
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            if !proj_filter.is_empty() && !item.project.eq_ignore_ascii_case(&proj_filter) {
                return false;
            }
            match filter {
                TaskFilter::Completed => item.completed,
                TaskFilter::Inbox => !item.completed && item.project.trim().is_empty() && item.date.is_none(),
                TaskFilter::Today => {
                    !item.completed && item.date.as_deref().map(str::trim) == Some(today_iso.as_str())
                }
                TaskFilter::Upcoming => {
                    !item.completed
                        && item
                            .date
                            .as_deref()
                            .map(str::trim)
                            .is_some_and(|d| d >= today_iso.as_str())
                }
                TaskFilter::All => !item.completed,
            }
        })
        .map(|(i, _)| i)
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("kb_tasks_scroll")
        .max_height((ui.available_height() - 40.0).max(180.0))
        .show(ui, |ui| {
            if indices.is_empty() {
                ui.add_space(12.0);
                ui.weak("No matching tasks. Type a quick task above with #project, tomorrow, 14:00, !high, or @weekly.");
            }
            for i in indices {
                let item_id = app.task_store.items[i].id;
                let was_done = app.task_store.items[i].completed;
                let item = &mut app.task_store.items[i];

                Frame::new()
                    .fill(card_fill())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.checkbox(&mut item.completed, "").changed() {
                                store_dirty = true;
                                if !was_done
                                    && item.completed
                                    && !item.recurrence.is_empty()
                                    && let Some(base_date) = item.date.as_deref().or(Some(today_iso.as_str()))
                                    && let Some(next_date) = advance_recurrence_date(base_date, &item.recurrence)
                                {
                                    let mut next_item = item.clone();
                                    next_item.id = uuid::Uuid::new_v4();
                                    next_item.completed = false;
                                    next_item.date = Some(next_date);
                                    for (_, done) in &mut next_item.subtasks {
                                        *done = false;
                                    }
                                    next_item.created_at = chrono::Utc::now();
                                    spawn_recurring.push(next_item);
                                }
                            }
                            let title_txt = if item.completed {
                                RichText::new(&item.title).strikethrough().color(text_muted())
                            } else {
                                RichText::new(&item.title).strong().color(text_primary())
                            };
                            ui.label(title_txt);

                            match item.priority {
                                3 => { status_pill(ui, "HIGH", ACCENT_DANGER); }
                                2 => { status_pill(ui, "MED", status_warning()); }
                                1 => { status_pill(ui, "LOW", accent_color()); }
                                _ => {}
                            }
                            if !item.project.is_empty() {
                                status_pill(ui, &format!("#{}", item.project), accent_color());
                            }
                            if let Some(d) = &item.date {
                                let due = match &item.time {
                                    Some(t) => format!("{d} {t}"),
                                    None => d.clone(),
                                };
                                ui.weak(due);
                            }
                            if !item.recurrence.is_empty() {
                                status_pill(ui, &format!("@{}", item.recurrence), text_secondary());
                            }
                            if let Some(src_nb) = item.source_notebook_id
                                && ui.small_button(format!("↗ {}", item.source_notebook_title)).clicked()
                            {
                                jump_to = Some((src_nb, item.source_page));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text("Delete task").clicked() {
                                    remove_id = Some(item_id);
                                }
                            });
                        });

                        // Subtasks list + compact inline adder
                        if !item.subtasks.is_empty() {
                            ui.indent(("subtasks", item_id), |ui| {
                                for (title, done) in &mut item.subtasks {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(done, "").changed() {
                                            store_dirty = true;
                                        }
                                        let txt = if *done {
                                            RichText::new(title.as_str()).strikethrough().color(text_muted())
                                        } else {
                                            RichText::new(title.as_str()).size(12.0)
                                        };
                                        ui.label(txt);
                                    });
                                }
                            });
                        }
                        let sub_buf = sub_drafts.entry(item_id).or_default();
                        ui.horizontal(|ui| {
                            ui.add_space(20.0);
                            let r = ui.add(
                                egui::TextEdit::singleline(sub_buf)
                                    .hint_text("+ Subtask…")
                                    .desired_width(180.0),
                            );
                            if (r.lost_focus() && ui.input(|ip| ip.key_pressed(egui::Key::Enter)) || ui.small_button("+").clicked())
                                && !sub_buf.trim().is_empty()
                            {
                                item.subtasks.push((sub_buf.trim().to_owned(), false));
                                sub_buf.clear();
                                store_dirty = true;
                            }
                        });
                    });
                ui.add_space(4.0);
            }

            // Open notebook Task blocks & Markdown checklist preview
            let mut extracted = Vec::new();
            for doc in &app.open_docs {
                for (p_idx, page) in doc.notebook.pages.iter().enumerate() {
                    for blk in &page.blocks {
                        if blk.kind == BlockKind::Task && !blk.text.trim().is_empty() {
                            extracted.push((
                                doc.notebook.id,
                                doc.notebook.title.clone(),
                                p_idx,
                                blk.text.trim().to_owned(),
                                blk.checked,
                            ));
                        }
                    }
                }
                for line in doc.notebook.flow_text.lines() {
                    let t = line.trim_start();
                    if let Some(body) = t.strip_prefix("- [ ] ").or_else(|| t.strip_prefix("- [x] "))
                        && !body.trim().is_empty()
                    {
                        extracted.push((
                            doc.notebook.id,
                            doc.notebook.title.clone(),
                            0,
                            body.trim().to_owned(),
                            t.starts_with("- [x] "),
                        ));
                    }
                }
            }
            if !extracted.is_empty() {
                ui.add_space(8.0);
                egui::CollapsingHeader::new(format!("Tasks in Open Notes ({})", extracted.len())).show(ui, |ui| {
                    for (nb_id, nb_title, page_idx, text, done) in extracted {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(if done { "☑" } else { "☐" });
                            ui.label(&text);
                            ui.weak(format!("— {nb_title} (p.{})", page_idx + 1));
                            if ui.small_button("+ Sync to Hub").clicked() {
                                let mut item = parse_quick_task(&text, today);
                                item.completed = done;
                                item.source_notebook_id = Some(nb_id);
                                item.source_notebook_title = nb_title.clone();
                                item.source_page = Some(page_idx);
                                if app.task_store.merge_confirmed(std::iter::once(item)) > 0 {
                                    store_dirty = true;
                                    app.notify("Synced note task into Tasks Hub");
                                }
                            }
                        });
                    }
                });
            }
        });

    if let Some(id) = remove_id {
        app.task_store.items.retain(|t| t.id != id);
        store_dirty = true;
    }
    if !spawn_recurring.is_empty() {
        app.task_store.items.extend(spawn_recurring);
        store_dirty = true;
    }
    if store_dirty {
        let _ = app.task_store.save();
    }
    if let Some((nb_id, page_opt)) = jump_to {
        app.open_notebook_by_id(nb_id, page_opt);
    }

    let _ = today.weekday();
    ui.data_mut(|d| {
        d.insert_temp(filter_id, filter);
        d.insert_temp(project_id, proj_filter);
        d.insert_temp(draft_id, draft);
        d.insert_temp(sub_draft_id, sub_drafts);
    });
}
