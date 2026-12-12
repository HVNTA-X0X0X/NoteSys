//! NoteSys Tasks Hub embedded cleanly into NoteSys Knowledge:
//! natural-language quick entry (`today`, `tomorrow`, `next week`, weekdays, `YYYY-MM-DD`,
//! `HH:MM`, `!high`/`!med`/`!low`, `#project`, `@daily`/`@weekly`/`@monthly`), recurring
//! auto-rescheduling, inline subtasks, Focus Timer, Kanban Board, `.ics` export, and unified task aggregation.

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
    Board,
    Eisenhower,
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
        status_pill(ui, &format!("{open_cnt} open"), text_secondary());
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

    // Compact Focus Timer (Pomodoro 25m / Break 5m) — 0% CPU when paused
    {
        #[derive(Clone, Copy)]
        struct FocusTimer {
            running: bool,
            is_break: bool,
            remaining_secs: f32,
        }
        let timer_id = ui.id().with("kb_tasks_focus_timer");
        let mut ft = ui.ctx().data(|d| d.get_temp::<FocusTimer>(timer_id)).unwrap_or(FocusTimer {
            running: false,
            is_break: false,
            remaining_secs: 25.0 * 60.0,
        });
        if ft.running {
            let dt = ui.ctx().input(|i| i.stable_dt).clamp(0.0, 0.25);
            ft.remaining_secs = (ft.remaining_secs - dt).max(0.0);
            if ft.remaining_secs <= 0.0 {
                ft.running = false;
                ft.is_break = !ft.is_break;
                ft.remaining_secs = if ft.is_break { 5.0 * 60.0 } else { 25.0 * 60.0 };
                app.notify(if ft.is_break { "Focus session complete — Break time!" } else { "Break complete — Ready to focus!" });
            } else {
                crate::perf::request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        let total = if ft.is_break { 5.0 * 60.0 } else { 25.0 * 60.0 };
        let prog = (1.0 - ft.remaining_secs / total).clamp(0.0, 1.0);
        let secs = ft.remaining_secs.ceil() as u32;
        let mut clock = super::kit_widgets::StackStr::<16>::new();
        let _ = core::fmt::Write::write_fmt(&mut clock, format_args!("{:02}:{:02}", secs / 60, secs % 60));

        Frame::new()
            .fill(bg_panel())
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(12, 8))
            .stroke(Stroke::new(1.0_f32, border_subtle()))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ft.is_break { "Break Timer" } else { "Focus Timer" }).size(12.0).strong());
                    ui.label(RichText::new(clock.as_str()).size(13.5).family(mono_family()).color(if ft.running { accent_color() } else { text_primary() }));
                    let (bar, _) = ui.allocate_exact_size(egui::vec2(84.0, 6.0), egui::Sense::hover());
                    ui.painter().rect_filled(bar, CornerRadius::same(4), border_subtle());
                    if prog > 0.01 {
                        ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * prog, bar.height())), CornerRadius::same(4), accent_color());
                    }
                    if tool_chip(ui, if ft.running { "Pause" } else { "Start" }, ft.running).clicked() {
                        ft.running = !ft.running;
                    }
                    if tool_chip(ui, if ft.is_break { "25m" } else { "5m" }, false).clicked() {
                        ft.running = false;
                        ft.is_break = !ft.is_break;
                        ft.remaining_secs = if ft.is_break { 5.0 * 60.0 } else { 25.0 * 60.0 };
                    }
                    if tool_chip(ui, "Reset", false).clicked() {
                        ft.running = false;
                        ft.remaining_secs = if ft.is_break { 5.0 * 60.0 } else { 25.0 * 60.0 };
                    }
                });
            });
        ui.ctx().data_mut(|d| d.insert_temp(timer_id, ft));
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
                        .desired_width((ui.available_width() - 96.0).max(80.0)),
                );
                if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    add_now = true;
                }
                if super::nsm::button(ui, "tasks_quick_add", Some(super::icons::IconKind::Plus), "Add", if draft.trim().is_empty() { super::nsm::ButtonVariant::Secondary } else { super::nsm::ButtonVariant::Primary }, 28.0).clicked() {
                    add_now = true;
                }
            });
        });

    if !draft.trim().is_empty() {
        let parsed = crate::engine::knowledge_tasks_nlp::parse_task_nlp(&draft, today);
        let has_meta = parsed.due_iso.is_some()
            || parsed.time_hhmm.is_some()
            || parsed.recurrence.is_some()
            || parsed.priority.is_some()
            || parsed.project.is_some()
            || parsed.estimate_mins.is_some()
            || !parsed.tags.is_empty();
        if has_meta {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                if let Some(d) = &parsed.due_iso { status_pill(ui, d, accent_color()); }
                if let Some(t) = &parsed.time_hhmm { status_pill(ui, t, text_secondary()); }
                if let Some(r) = &parsed.recurrence { status_pill(ui, r, accent_color()); }
                if let Some(p) = parsed.priority { status_pill(ui, &format!("P{}", 4 - p.min(3)), accent_color()); }
                if let Some(pr) = &parsed.project { status_pill(ui, &format!("#{pr}"), text_secondary()); }
                if let Some(est) = parsed.estimate_mins { status_pill(ui, &format!("~{est}m"), text_secondary()); }
                for tag in &parsed.tags { status_pill(ui, &format!("@{tag}"), text_secondary()); }
            });
        }
    }

    let mut store_dirty = false;
    if add_now && !draft.trim().is_empty() {
        let parsed = crate::engine::knowledge_tasks_nlp::parse_task_nlp(&draft, today);
        let mut item = parse_quick_task(&draft, today);
        if !parsed.clean_title.is_empty() { item.title = parsed.clean_title; }
        if parsed.due_iso.is_some() { item.date = parsed.due_iso; }
        if parsed.time_hhmm.is_some() { item.time = parsed.time_hhmm; }
        if let Some(p) = parsed.priority { item.priority = p; }
        if let Some(pr) = parsed.project { item.project = pr; }
        if let Some(rec) = parsed.recurrence { item.recurrence = rec; }
        item.estimate_mins = parsed.estimate_mins;
        item.tags = parsed.tags;
        if !item.title.is_empty() {
            app.task_store.items.insert(0, item);
            draft.clear();
            store_dirty = true;
            app.notify("Task added");
        }
    }

    let today_est_mins: u32 = app
        .task_store
        .items
        .iter()
        .filter(|t| !t.completed && t.date.as_deref() == Some(today_iso.as_str()))
        .map(|t| u32::from(t.estimate_mins.unwrap_or(20)))
        .sum();
    if today_est_mins > 0 {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let frac = (today_est_mins as f32 / 240.0).clamp(0.0, 1.0);
            ui.label(RichText::new(format!("Today's load: {today_est_mins} min / 240 min")).size(11.5).color(text_secondary()));
            let (bar, _) = ui.allocate_exact_size(egui::vec2(120.0, 6.0), egui::Sense::hover());
            ui.painter().rect_filled(bar, CornerRadius::same(4), border_subtle());
            let fill_col = if today_est_mins > 240 { ACCENT_DANGER } else { accent_color() };
            ui.painter().rect_filled(egui::Rect::from_min_size(bar.min, egui::vec2(bar.width() * frac, bar.height())), CornerRadius::same(4), fill_col);
        });
    }

    ui.add_space(6.0);
    let filter_variants = [
        TaskFilter::All, TaskFilter::Inbox, TaskFilter::Today,
        TaskFilter::Board, TaskFilter::Eisenhower, TaskFilter::Completed,
    ];
    let mut filter_idx = filter_variants.iter().position(|&f| f == filter).unwrap_or(0);
    if super::nsm::tabs_compact(ui, ui.id().with("tasks_filter_tabs"), &mut filter_idx, &["All", "Inbox", "Today", "Board", "Matrix", "Logbook"], ui.available_width()) {
        filter = filter_variants[filter_idx];
    }
    if filter == TaskFilter::Board {
        ui.add_space(8.0);
        ui.columns(3, |cols| {
            let todo_list: Vec<usize> = app.task_store.items.iter().enumerate()
                .filter(|(_, t)| !t.completed && t.priority < 3)
                .map(|(i, _)| i).collect();
            let focus_list: Vec<usize> = app.task_store.items.iter().enumerate()
                .filter(|(_, t)| !t.completed && t.priority >= 3)
                .map(|(i, _)| i).collect();
            let done_list: Vec<usize> = app.task_store.items.iter().enumerate()
                .filter(|(_, t)| t.completed)
                .map(|(i, _)| i).collect();
            for (ci, (col_title, list)) in [
                ("To Do", todo_list),
                ("High Priority", focus_list),
                ("Done", done_list),
            ].into_iter().enumerate() {
                Frame::new()
                    .fill(bg_panel())
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(&mut cols[ci], |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(col_title).size(13.0).strong());
                            status_pill(ui, &list.len().to_string(), if ci == 1 { ACCENT_DANGER } else { accent_color() });
                        });
                        ui.add_space(6.0);
                        for idx in list.into_iter().take(12) {
                            let title = app.task_store.items[idx].title.clone();
                            let completed = app.task_store.items[idx].completed;
                            Frame::new()
                                .fill(card_fill())
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::same(8))
                                .stroke(Stroke::new(1.0_f32, border_subtle()))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut app.task_store.items[idx].completed, "").changed() {
                                            store_dirty = true;
                                            let _ = completed;
                                        }
                                        ui.label(RichText::new(&title).size(12.0));
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    });
            }
        });
    }
    if filter == TaskFilter::Eisenhower {
        use crate::engine::knowledge_tasks_nlp::{EisenhowerQuadrant, classify_eisenhower};
        ui.add_space(8.0);
        for row_q in [[EisenhowerQuadrant::DoNow, EisenhowerQuadrant::Schedule], [EisenhowerQuadrant::Delegate, EisenhowerQuadrant::Later]] {
            ui.columns(2, |cols| {
                for (ci, q) in row_q.into_iter().enumerate() {
                    Frame::new()
                        .fill(bg_panel())
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(12))
                        .stroke(Stroke::new(1.0_f32, border_subtle()))
                        .show(&mut cols[ci], |ui| {
                            ui.label(RichText::new(q.title()).size(12.0).strong().color(accent_color()));
                            ui.add_space(4.0);
                            let mut any = false;
                            for task in app.task_store.items.iter_mut().filter(|t| !t.completed) {
                                if classify_eisenhower(task.priority, task.date.as_deref(), today) == q {
                                    any = true;
                                    if ui.checkbox(&mut task.completed, RichText::new(&task.title).size(12.5)).changed() {
                                        store_dirty = true;
                                    }
                                }
                            }
                            if !any { ui.label(RichText::new("Clear").size(11.5).color(text_muted())); }
                        });
                }
            });
            ui.add_space(8.0);
        }
    }

    let projects: std::collections::BTreeSet<&str> = app
        .task_store
        .items
        .iter()
        .map(|t| t.project.trim())
        .filter(|p| !p.is_empty())
        .collect();
    if !projects.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if tool_chip(ui, "All Projects", proj_filter.is_empty()).clicked() {
                proj_filter.clear();
            }
            for &p in &projects {
                let on = proj_filter.eq_ignore_ascii_case(p);
                if tool_chip(ui, &format!("#{p}"), on).clicked() {
                    if on {
                        proj_filter.clear();
                    } else {
                        proj_filter = p.to_owned();
                    }
                }
            }
        });
    }

    ui.add_space(6.0);
    let mut remove_id: Option<uuid::Uuid> = None;
    let mut spawn_recurring = Vec::new();
    let mut jump_to: Option<(uuid::Uuid, Option<usize>)> = None;
    let mut launch_focus_task: Option<(String, u16)> = None;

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
                TaskFilter::Board | TaskFilter::Eisenhower => false,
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

                let mut trigger_dust_here = false;
                let row_frame = Frame::new()
                    .fill(card_fill())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui.checkbox(&mut item.completed, "").changed() {
                                store_dirty = true;
                                if !was_done && item.completed { trigger_dust_here = true; }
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
                            if let Some(est) = item.estimate_mins {
                                status_pill(ui, &format!("~{est}m"), text_secondary());
                            }
                            for tag in &item.tags {
                                status_pill(ui, &format!("@{tag}"), text_secondary());
                            }
                            if let Some(src_nb) = item.source_notebook_id
                                && tool_chip(ui, &item.source_notebook_title, false).clicked()
                            {
                                jump_to = Some((src_nb, item.source_page));
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if super::icons::dark_icon_button(ui, super::icons::IconKind::Trash, false, "Delete task", 24.0).clicked() {
                                    remove_id = Some(item_id);
                                    trigger_dust_here = true;
                                }
                                if !item.completed
                                    && super::icons::dark_icon_button(ui, super::icons::IconKind::Airplane, false, "Start Focus Flight for this task", 24.0).clicked()
                                {
                                    launch_focus_task = Some((item.title.clone(), item.estimate_mins.unwrap_or(25)));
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
                                    .desired_width((ui.available_width() - 56.0).clamp(72.0, 180.0)),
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
                if trigger_dust_here {
                    super::motion_components::trigger_dust_delete(ui.ctx(), row_frame.response.rect, accent_color());
                }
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
    if let Some((title, mins)) = launch_focus_task {
        app.study.flight.quick_start(mins);
        app.notify(format!("Focus Flight started for \u{201c}{title}\u{201d} ({mins}m)"));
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
