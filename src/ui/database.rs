//! Relational database UI with table, board, gallery, calendar, list, timeline and chart views,
//! saved views, filters, sorts, formulas, relations, and rollups.

use std::collections::BTreeMap;

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui, Vec2};
use uuid::Uuid;

use crate::model::document::{
    DatabaseRow, DatabaseSchema, DatabaseViewKind, FilterGroup, FilterOp, FilterRule, PropValue, PropertyDef,
    PropertyType, RollupAgg, RowButton, RowButtonAction, SavedView, SortRule,
};
use super::database_clipboard::{self, CellRange};
use super::state::NoteSysApp;
use super::theme::*;

#[derive(Default)]
pub struct DatabaseUiState {
    pub open: bool,
    pub active_db_idx: usize,
    pub show_filter_bar: bool,
    pub show_schema_bar: bool,
    pub new_prop_name: String,
    pub new_prop_kind: Option<PropertyType>,
    pub new_filter_val: String,
    pub new_view_name: String,
    pub cal_year: i32,
    pub cal_month: u32,
}

impl DatabaseUiState {
    pub fn ensure_cal(&mut self) {
        if self.cal_year == 0 {
            let now = chrono::Utc::now();
            self.cal_year = chrono::Datelike::year(&now);
            self.cal_month = chrono::Datelike::month(&now);
        }
    }
}

/// Render Relational Databases directly inside the unified NoteSys Knowledge sheet.
pub fn show_embedded(ui: &mut Ui, app: &mut NoteSysApp) {
    let Some(doc_idx) = (!app.open_docs.is_empty()).then_some(app.active_tab) else {
        ui.label("Open a notebook to create and edit databases.");
        return;
    };
    let mut added = None;
    let mut export = false;
    ui.horizontal_wrapped(|ui| {
        if ui.button("New database").clicked() {
            let count = app.open_docs[doc_idx].notebook.databases.len() + 1;
            added = Some(crate::engine::knowledge_files::blank_database(format!("Database {count}")));
        }
        if app.knowledge_vault.has_vault()
            && ui.button("Sync Vault → Database").on_hover_text("Project every Markdown file, YAML property, tag & link from your mounted vault into this Notion database").clicked()
            && let Some(vdb) = app.knowledge_vault.build_notion_database()
        {
            added = Some(vdb);
            app.notify("Synced Vault into a live Knowledge Database");
        }
        if ui.button("Import CSV").clicked()
            && let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"]).pick_file()
        {
            match crate::engine::knowledge_files::read_csv(&path) {
                Ok(database) => added = Some(database),
                Err(error) => app.notify(format!("CSV import failed: {error}")),
            }
        }
        if let Some(database) = app.open_docs[doc_idx].notebook.databases.get(app.database_ui.active_db_idx) {
            export = !database.properties.is_empty() && ui.button("Export view as CSV").clicked();
        }
    });
    let doc = &mut app.open_docs[doc_idx];
    if let Some(database) = added {
        app.database_ui.active_db_idx = doc.notebook.databases.len();
        doc.notebook.databases.push(database);
        doc.notebook.touch();
        doc.dirty = true;
    }
    if doc.notebook.databases.is_empty() {
        ui.weak("Create a database or import a CSV to get started.");
        return;
    }
    if export {
        let all = &doc.notebook.databases;
        let db = &all[app.database_ui.active_db_idx];
        if let Some(path) = rfd::FileDialog::new().add_filter("CSV", &["csv"])
            .set_file_name("Database.csv").save_file()
        {
            let rows = if db.active_view < db.views.len() {
                db.filtered_sorted_row_indices(all, db.active_view)
            } else {
                (0..db.rows.len()).collect()
            };
            let result = crate::engine::knowledge_files::database_csv(db, all, &rows)
                .and_then(|bytes| crate::model::archive::write_file_atomically(&path, &bytes));
            match result {
                Ok(()) => app.notify("Exported the database view"),
                Err(error) => app.notify(format!("CSV export failed: {error}")),
            }
        }
    }
    let db_count = app.open_docs[doc_idx].notebook.databases.len();
    if app.database_ui.active_db_idx >= db_count {
        app.database_ui.active_db_idx = 0;
    }
    ui.horizontal_wrapped(|ui| {
        for i in 0..db_count {
            let title = app.open_docs[doc_idx].notebook.databases[i].title.clone();
            if ui.selectable_label(app.database_ui.active_db_idx == i, title).clicked() {
                app.database_ui.active_db_idx = i;
            }
        }

    });
    ui.separator();
    let active_db = app.database_ui.active_db_idx;
    let all_dbs = app.open_docs[doc_idx].notebook.databases.clone();
    let mut db = all_dbs[active_db].clone();
    let changed = show_database_widget(ui, &mut db, &all_dbs, &mut app.database_ui, false);
    if changed {
        app.open_docs[doc_idx].notebook.databases[active_db] = db;
        app.open_docs[doc_idx].dirty = true;
        app.open_docs[doc_idx].notebook.touch();
    }
}

pub fn show_window(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.database_ui.open {
        return;
    }
    let mut open = app.database_ui.open;
    super::sheets::show_native_sheet(ctx, "notesys_databases_sheet", "Databases", &mut open, 860.0, |ui| {
        show_embedded(ui, app);
        });
    app.database_ui.open = open;
}

/// Renders either an inline database inside a page block or the full database view.
/// Returns `true` if `db` was mutated.
pub fn show_database_widget(
    ui: &mut Ui,
    db: &mut DatabaseSchema,
    all_dbs: &[DatabaseSchema],
    st: &mut DatabaseUiState,
    compact: bool,
) -> bool {
    st.ensure_cal();
    let mut changed = false;
    if db.views.is_empty() {
        db.views.push(SavedView {
            id: Uuid::new_v4(),
            name: "Default Table".into(),
            kind: DatabaseViewKind::Table,
            filters: Vec::new(),
            match_any_filter: false,
            filter_groups: Vec::new(),
            sorts: Vec::new(),
            group_by: db.properties.iter().find(|p| p.kind == PropertyType::Select).map(|p| p.id),
            date_prop: db.properties.iter().find(|p| p.kind == PropertyType::Date).map(|p| p.id),
            chart_value: None,
            hidden_properties: Vec::new(),
        });
        changed = true;
    }
    if db.active_view >= db.views.len() {
        db.active_view = 0;
    }

    // Header + saved views bar
    ui.horizontal_wrapped(|ui| {
        changed |= ui.add(egui::TextEdit::singleline(&mut db.title).desired_width(if compact { 140.0 } else { 200.0 })).changed();
        ui.separator();
        for (vi, v) in db.views.iter().enumerate() {
            let label = format!("{} ({})", v.name, v.kind.label());
            if ui.selectable_label(db.active_view == vi, label).clicked() {
                db.active_view = vi;
                changed = true;
            }
        }
        ui.menu_button("+ View", |ui| {
            ui.add(egui::TextEdit::singleline(&mut st.new_view_name).hint_text("View name…").desired_width(140.0));
            for kind in DatabaseViewKind::ALL {
                if ui.button(kind.label()).clicked() {
                    let name = if st.new_view_name.trim().is_empty() {
                        kind.label().to_string()
                    } else {
                        std::mem::take(&mut st.new_view_name)
                    };
                    db.views.push(SavedView {
                        id: Uuid::new_v4(),
                        name,
                        kind,
                        filters: Vec::new(),
                        match_any_filter: false,
            filter_groups: Vec::new(),
                        sorts: Vec::new(),
                        group_by: db.properties.iter().find(|p| p.kind == PropertyType::Select).map(|p| p.id),
                        date_prop: db.properties.iter().find(|p| p.kind == PropertyType::Date).map(|p| p.id),
                        chart_value: None,
                        hidden_properties: Vec::new(),
                    });
                    db.active_view = db.views.len() - 1;
                    changed = true;
                    ui.close_menu();
                }
            }
        });
        ui.menu_button("View options", |ui| {
            let view = &mut db.views[db.active_view];
            changed |= ui.text_edit_singleline(&mut view.name).changed();
            let mut layout_idx = DatabaseViewKind::ALL.iter().position(|k| *k == view.kind).unwrap_or(0);
            let layout_labels: Vec<&str> = DatabaseViewKind::ALL.iter().map(|k| k.label()).collect();
            if super::nsm::tabs(ui, ui.id().with((view.id, "layout_smooth")), &mut layout_idx, &layout_labels)
                && let Some(&next_kind) = DatabaseViewKind::ALL.get(layout_idx)
            {
                view.kind = next_kind;
                changed = true;
            }
            if matches!(view.kind, DatabaseViewKind::Calendar | DatabaseViewKind::Timeline) {
                changed |= property_picker(ui, (view.id, "date"), "Date property",
                    &mut view.date_prop, db.properties.iter().filter(|property| property.kind == PropertyType::Date));
            }
            if view.kind == DatabaseViewKind::Board {
                changed |= property_picker(ui, (view.id, "group"), "Group by",
                    &mut view.group_by, db.properties.iter().filter(|property| property.kind == PropertyType::Select));
            }
            ui.menu_button("Visible properties", |ui| {
                for property in &db.properties {
                    let mut visible = !view.hidden_properties.contains(&property.id);
                    if ui.checkbox(&mut visible, &property.name).changed() {
                        if visible {
                            view.hidden_properties.retain(|id| *id != property.id);
                        } else {
                            view.hidden_properties.push(property.id);
                        }
                        changed = true;
                    }
                }
            });
            if ui.button("Duplicate view").clicked() {
                let mut copy = view.clone();
                copy.id = Uuid::new_v4();
                copy.name.push_str(" copy");
                db.views.push(copy);
                db.active_view = db.views.len() - 1;
                changed = true;
                ui.close_menu();
            }
        });
        if ui.selectable_label(st.show_filter_bar, "Filter & Sort").clicked() {
            st.show_filter_bar = !st.show_filter_bar;
        }
        if ui.selectable_label(st.show_schema_bar, "Properties").clicked() {
            st.show_schema_bar = !st.show_schema_bar;
        }
        if ui.button("+ Row").clicked() {
            let row = DatabaseRow::new(BTreeMap::new());
            ui.data_mut(|data| data.insert_temp(row_page_id(db.id), row.id));
            db.rows.push(row);
            changed = true;
        }
        if !db.row_templates.is_empty() {
            let mut pick = None;
            let mut remove = None;
            ui.menu_button("Row templates", |ui| {
                for (index, template) in db.row_templates.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.button(row_label(template, &db.properties)).clicked() { pick = Some(index); }
                        if ui.small_button("×").on_hover_text("Remove template").clicked() { remove = Some(index); }
                    });
                }
            });
            if let Some(index) = pick {
                let mut row = db.row_templates[index].clone();
                row.id = Uuid::new_v4();
                ui.data_mut(|data| data.insert_temp(row_page_id(db.id), row.id));
                db.rows.push(row);
                changed = true;
            }
            if let Some(index) = remove { db.row_templates.remove(index); changed = true; }
        }

    });

    let active_v = db.active_view;
    if st.show_filter_bar {
        changed |= show_filter_sort_bar(ui, db, active_v, st);
    }
    if st.show_schema_bar {
        changed |= show_schema_bar(ui, db, all_dbs, st);
    }

    let row_indices = db.filtered_sorted_row_indices(all_dbs, active_v);
    let view_kind = db.views[active_v].kind;

    let max_h = if compact { 260.0 } else { ui.available_height().max(260.0) };
    Frame::new()
        .fill(card_fill())
        .corner_radius(concentric_radius(12, 4))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            egui::ScrollArea::both().id_salt(("db_body", db.id, active_v)).max_height(max_h).show(ui, |ui| {
                match view_kind {
                    DatabaseViewKind::Table => changed |= view_table(ui, db, all_dbs, &row_indices),
                    DatabaseViewKind::Board => changed |= view_board(ui, db, all_dbs, &row_indices, active_v),
                    DatabaseViewKind::Gallery => changed |= view_gallery(ui, db, all_dbs, &row_indices),
                    DatabaseViewKind::Calendar => changed |= view_calendar(ui, db, all_dbs, &row_indices, st, active_v),
                    DatabaseViewKind::List => changed |= view_list(ui, db, all_dbs, &row_indices),
                    DatabaseViewKind::Timeline => changed |= view_timeline(ui, db, all_dbs, &row_indices, active_v),
                    DatabaseViewKind::Chart => changed |= view_chart(ui, db, all_dbs, &row_indices, active_v),
                }
            });

        });

    changed | show_row_page(ui, db, all_dbs)
}

fn row_label<'a>(row: &'a DatabaseRow, properties: &[PropertyDef]) -> &'a str {
    properties.first().and_then(|property| row.cells.get(&property.id))
        .map(|cell| cell.text.as_str()).filter(|name| !name.trim().is_empty()).unwrap_or("Untitled row")
}

fn row_reaches(rows: &[DatabaseRow], start: Uuid, target: Uuid, dependencies: bool) -> bool {
    let mut pending = vec![start];
    let mut visited = std::collections::HashSet::new();
    while let Some(id) = pending.pop() {
        if id == target { return true; }
        if visited.insert(id) && let Some(row) = rows.iter().find(|row| row.id == id) {
            if dependencies { pending.extend(&row.dependencies); }
            else { pending.extend(row.parent); }
        }
    }
    false
}

fn row_page_id(database: Uuid) -> egui::Id {
    egui::Id::new(("database_row_page", database))
}

fn open_row(ui: &mut Ui, db: &DatabaseSchema, row: usize, label: &str) {
    ui.push_id(db.rows[row].id, |ui| {
        if ui.small_button(label).on_hover_text("Open row as page").clicked() {
            ui.data_mut(|data| data.insert_temp(row_page_id(db.id), db.rows[row].id));
        }
    });
}

fn show_row_page(ui: &mut Ui, db: &mut DatabaseSchema, all: &[DatabaseSchema]) -> bool {
    let id = row_page_id(db.id);
    let Some(row_id) = ui.data(|data| data.get_temp::<Uuid>(id)) else { return false };
    let Some(index) = db.rows.iter().position(|row| row.id == row_id) else {
        ui.data_mut(|data| data.remove::<Uuid>(id));
        return false;
    };
    let title = db.properties.first().map(|prop| db.display_cell(all, index, prop))
        .filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Untitled row".into());
    let mut open = true;
    let mut changed = false;
    egui::Window::new(&title)
        .id(id.with("window"))
        .default_width(500.0)
        .collapsible(false)
        .open(&mut open)
        .vscroll(true)
        .show(ui.ctx(), |ui| {
            let (cov, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), egui::Sense::hover());
            ui.painter().rect_filled(cov, CornerRadius::same(8), accent_color().gamma_multiply(0.18));
            ui.add_space(6.0);
            ui.label(RichText::new(&title).size(22.0).strong());
            ui.weak(&db.title);
            ui.add_space(4.0);
            if ui.button("Save as row template").clicked() {
                let mut row = db.rows[index].clone();
                row.id = Uuid::new_v4();
                row.parent = None;
                row.dependencies.clear();
                db.row_templates.push(row);
                changed = true;
            }
            let row_id = db.rows[index].id;
            let options: Vec<_> = db.rows.iter().filter(|row| row.id != row_id)
                .map(|row| (row.id, row_label(row, &db.properties).to_owned())).collect();
            let mut parent = db.rows[index].parent;
            ui.horizontal(|ui| {
                ui.label("Parent item");
                let current = options.iter().find(|(id, _)| Some(*id) == parent).map_or("None", |(_, label)| label.as_str());
                egui::ComboBox::from_id_salt(("parent_row", row_id)).selected_text(current).show_ui(ui, |ui| {
                    ui.selectable_value(&mut parent, None, "None");
                    for (id, label) in &options {
                        if !row_reaches(&db.rows, *id, row_id, false) {
                            ui.selectable_value(&mut parent, Some(*id), label);
                        }
                    }
                });
            });
            if parent != db.rows[index].parent { db.rows[index].parent = parent; changed = true; }
            ui.menu_button("Depends on", |ui| {
                for (id, label) in &options {
                    let mut linked = db.rows[index].dependencies.contains(id);
                    let allowed = linked || !row_reaches(&db.rows, *id, row_id, true);
                    if ui.add_enabled(allowed, egui::Checkbox::new(&mut linked, label)).changed() {
                        if linked { db.rows[index].dependencies.push(*id); }
                        else { db.rows[index].dependencies.retain(|dependency| dependency != id); }
                        changed = true;
                    }
                }
            });

            egui::Grid::new(id.with("properties")).show(ui, |ui| {
                for (column, property) in db.properties.iter().enumerate() {
                    ui.label(&property.name);
                    if property.kind == PropertyType::Formula {
                        render_formula(ui, db, index, property);
                    } else if property.kind == PropertyType::Rollup {
                        ui.label(db.display_cell(all, index, property));
                    } else {
                        changed |= edit_cell_widget(ui, &db.properties, all, &mut db.rows[index], column, false);
                    }
                    ui.end_row();
                }
            });
            ui.separator();
            ui.label("Page content");
            changed |= ui.add(egui::TextEdit::multiline(&mut db.rows[index].body)
                .id(id.with((row_id, "body")))
                .desired_rows(10)
                .desired_width(f32::INFINITY)
                .hint_text("Write notes for this row…")).changed();
        });
    if !open {
        ui.data_mut(|data| data.remove::<Uuid>(id));
    }
    changed
}

fn view_chart(ui: &mut Ui, db: &mut DatabaseSchema, all: &[DatabaseSchema], rows: &[usize], active: usize) -> bool {
    let view = &mut db.views[active];
    let previous = (view.group_by, view.chart_value);
    ui.horizontal_wrapped(|ui| {
        for (label, selection, numeric) in [
            ("Group by", &mut view.group_by, false), ("Measure", &mut view.chart_value, true),
        ] {
            let default = if numeric { "Count rows" } else { "Each row" };
            let current = db.properties.iter().find(|prop| Some(prop.id) == *selection);
            egui::ComboBox::from_id_salt((view.id, label))
                .selected_text(current.map_or(default, |prop| &prop.name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(selection, None, default);
                    for prop in db.properties.iter().filter(|prop| {
                        !numeric || matches!(prop.kind, PropertyType::Number | PropertyType::Formula | PropertyType::Rollup)
                    }) {
                        ui.selectable_value(selection, Some(prop.id), &prop.name);
                    }
                });
        }
    });
    let next = (view.group_by, view.chart_value);
    let props = |id| db.properties.iter().find(|prop| Some(prop.id) == id);
    let mut totals = crate::engine::knowledge_files::chart_totals(db, all, rows, props(next.0), props(next.1));
    totals.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if totals.is_empty() {
        ui.weak("No values match this view.");
    } else {
        let ceiling = totals.iter().map(|(_, n)| n.abs()).fold(0.0, f64::max).max(f64::EPSILON);
        for (label, value) in totals.iter().take(40) {
            ui.horizontal(|ui| {
                ui.add_sized([120.0, 24.0], egui::Label::new(label).truncate()).on_hover_text(label);
                let width = (ui.available_width() - 85.0).clamp(55.0, 380.0);
                let (track, _) = ui.allocate_exact_size(Vec2::new(width, 12.0), egui::Sense::hover());
                let zero = track.center().x;
                let end = zero + track.width() * 0.5 * (value / ceiling) as f32;
                ui.painter().rect_filled(track, 4.0, fill_control());
                let bar = egui::Rect::from_min_max(egui::pos2(zero.min(end), track.top()), egui::pos2(zero.max(end), track.bottom()));
                ui.painter().rect_filled(bar, 4.0, if *value < 0.0 { status_warning() } else { accent_color() });
                ui.monospace(if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.2}") });
            });
        }
        if totals.len() > 40 {
            ui.weak(format!("Showing 40 of {} groups", totals.len()));
        }
    }
    previous != next
}

fn show_filter_sort_bar(ui: &mut Ui, db: &mut DatabaseSchema, active_v: usize, st: &mut DatabaseUiState) -> bool {
    let mut changed = false;
    Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
        let view = &mut db.views[active_v];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Filters");
            changed |= super::widgets::segmented(ui, &mut view.match_any_filter,
                &[(false, "Match all"), (true, "Match any")]);
            let mut rem_f = None;
            for (fi, flt) in view.filters.iter_mut().enumerate() {
                let pname = db.properties.iter().find(|p| p.id == flt.prop_id).map(|p| p.name.as_str()).unwrap_or("Prop");
                ui.label(format!("{pname} {}", flt.op.label()));
                if flt.op != FilterOp::IsChecked {
                    changed |= ui.add(egui::TextEdit::singleline(&mut flt.value).desired_width(80.0)).changed();
                }
                if ui.small_button("×").clicked() {
                    rem_f = Some(fi);
                }
            }
            if let Some(i) = rem_f { view.filters.remove(i); changed = true; }
            if let Some(first_p) = db.properties.first() {
                ui.menu_button("+ Filter", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut st.new_filter_val).hint_text("value…").desired_width(110.0));
                    for p in &db.properties {
                        ui.menu_button(&p.name, |ui| {
                            for op in FilterOp::ALL {
                                if ui.button(op.label()).clicked() {
                                    view.filters.push(FilterRule { prop_id: p.id, op, value: st.new_filter_val.clone() });
                                    changed = true;
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                    let _ = first_p;
                });
            }
            ui.menu_button("Filter groups", |ui| {
                if ui.button("+ Group").clicked() { view.filter_groups.push(FilterGroup::default()); changed = true; }
                let mut remove = None;
                for (index, group) in view.filter_groups.iter_mut().enumerate() {
                    ui.push_id(index, |ui| {
                        changed |= edit_filter_group(ui, group, &db.properties, 0);
                        if ui.small_button("Remove group").clicked() { remove = Some(index); }
                    });
                }
                if let Some(index) = remove { view.filter_groups.remove(index); changed = true; }
            });
            ui.separator();
            ui.strong("Sorts:");
            let mut rem_s = None;
            for (si, srt) in view.sorts.iter_mut().enumerate() {
                let pname = db.properties.iter().find(|p| p.id == srt.prop_id).map(|p| p.name.as_str()).unwrap_or("Prop");
                if ui.small_button(format!("{pname} {}", if srt.ascending { "↑" } else { "↓" })).clicked() {
                    srt.ascending = !srt.ascending;
                    changed = true;
                }
                if ui.small_button("×").clicked() { rem_s = Some(si); }
            }
            if let Some(i) = rem_s { view.sorts.remove(i); changed = true; }
            ui.menu_button("+ Sort", |ui| {
                for p in &db.properties {
                    if ui.button(&p.name).clicked() {
                        view.sorts.push(SortRule { prop_id: p.id, ascending: true });
                        changed = true;
                        ui.close_menu();
                    }
                }
            });
        });
    });
    changed
}

fn edit_filter_group(ui: &mut Ui, group: &mut FilterGroup, properties: &[PropertyDef], depth: usize) -> bool {
    let mut changed = super::widgets::segmented(ui, &mut group.any, &[(false, "AND"), (true, "OR")]);
    let mut remove = None;
    for (index, rule) in group.rules.iter_mut().enumerate() {
        ui.push_id(index, |ui| ui.horizontal(|ui| {
            ui.label(properties.iter().find(|p| p.id == rule.prop_id).map_or("Property", |p| &p.name));
            egui::ComboBox::from_id_salt("op").selected_text(rule.op.label()).show_ui(ui, |ui| {
                for op in FilterOp::ALL { changed |= ui.selectable_value(&mut rule.op, op, op.label()).changed(); }
            });
            if rule.op != FilterOp::IsChecked { changed |= ui.text_edit_singleline(&mut rule.value).changed(); }
            if ui.small_button("×").clicked() { remove = Some(index); }
        }));
    }
    if let Some(index) = remove { group.rules.remove(index); changed = true; }
    ui.menu_button("+ Rule", |ui| {
        for property in properties {
            if ui.button(&property.name).clicked() {
                group.rules.push(FilterRule { prop_id: property.id, op: FilterOp::Eq, value: String::new() });
                changed = true;
            }
        }
    });
    if depth < 5 && ui.small_button("+ Nested group").clicked() { group.children.push(FilterGroup::default()); changed = true; }
    let mut remove = None;
    for (index, child) in group.children.iter_mut().enumerate() {
        ui.push_id(("child", index), |ui| {
            ui.indent("nested", |ui| changed |= edit_filter_group(ui, child, properties, depth + 1));
            if ui.small_button("Remove nested group").clicked() { remove = Some(index); }
        });
    }
    if let Some(index) = remove { group.children.remove(index); changed = true; }
    changed
}

fn property_picker<'a>(
    ui: &mut Ui, id: impl std::hash::Hash, label: &str, selected: &mut Option<Uuid>,
    options: impl Iterator<Item = &'a PropertyDef> + Clone,
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        let current = options.clone().find(|property| Some(property.id) == *selected)
            .map_or("Choose property", |property| &property.name);
        egui::ComboBox::from_id_salt(id).selected_text(current).show_ui(ui, |ui| {
            changed |= ui.selectable_value(selected, None, "Default").changed();
            for property in options {
                changed |= ui.selectable_value(selected, Some(property.id), &property.name).changed();
            }
        });
    });
    changed
}

fn show_schema_bar(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], st: &mut DatabaseUiState) -> bool {
    let mut changed = false;
    Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Add property:");
            ui.add(egui::TextEdit::singleline(&mut st.new_prop_name).hint_text("Column name…").desired_width(120.0));
            let kind = st.new_prop_kind.get_or_insert(PropertyType::Text);
            egui::ComboBox::from_id_salt(("new_prop_kind", db.id)).selected_text(kind.label()).show_ui(ui, |ui| {
                for k in PropertyType::ALL { ui.selectable_value(kind, k, k.label()); }
            });
            if ui.button("Add").clicked() {
                let name = if st.new_prop_name.trim().is_empty() { format!("Field {}", db.properties.len() + 1) } else { std::mem::take(&mut st.new_prop_name) };
                let mut p = PropertyDef::new(name, *kind);
                if matches!(kind, PropertyType::Select | PropertyType::MultiSelect) {
                    p.options = vec!["Option A".into(), "Option B".into(), "Option C".into()];
                }
                db.properties.push(p);
                changed = true;
            }
        });
        ui.menu_button("Row button", |ui| {
            let mut selection = None;
            ui.label("On click");
            for property in db.properties.iter().filter(|property| property.kind == PropertyType::Checkbox) {
                let label = format!("Toggle {}", property.name);
                if ui.button(&label).clicked() {
                    selection = Some(RowButton { label, action: RowButtonAction::ToggleCheckbox(property.id) });
                }
            }
            for template in &db.row_templates {
                let label = format!("Create {}", row_label(template, &db.properties));
                if ui.button(&label).clicked() {
                    selection = Some(RowButton { label, action: RowButtonAction::AddFromTemplate(template.id) });
                }
            }
            if let Some(button) = selection { db.row_button = Some(button); changed = true; }
            if let Some(button) = &mut db.row_button {
                changed |= ui.text_edit_singleline(&mut button.label).changed();
                if ui.button("Remove button").clicked() { db.row_button = None; changed = true; }
            }
        });
        let relations: Vec<_> = db.properties.iter()
            .filter(|property| property.kind == PropertyType::Relation).cloned().collect();
        for p in &mut db.properties {
            if matches!(p.kind, PropertyType::Formula | PropertyType::Rollup | PropertyType::Relation) {
                ui.horizontal_wrapped(|ui| {
                    ui.weak(format!("{} ({}):", p.name, p.kind.label()));
                    match p.kind {
                        PropertyType::Formula => {
                            changed |= ui.add(egui::TextEdit::singleline(&mut p.formula).hint_text("e.g. round(prop(\"Score\") * 1.15)").desired_width(260.0)).changed();
                        }
                        PropertyType::Relation => {
                            let cur = all_dbs.iter().find(|d| Some(d.id) == p.relation_target_db).map(|d| d.title.as_str()).unwrap_or("Pick database");
                            egui::ComboBox::from_id_salt(("rel_db", p.id)).selected_text(cur).show_ui(ui, |ui| {
                                for d in all_dbs {
                                    if ui.selectable_value(&mut p.relation_target_db, Some(d.id), &d.title).changed() { changed = true; }
                                }
                            });
                        }
                        PropertyType::Rollup => {
                            if property_picker(ui, (p.id, "rollup_relation"), "Relation",
                                &mut p.rollup_relation_prop, relations.iter())
                            {
                                p.rollup_target_prop = None;
                                changed = true;
                            }
                            egui::ComboBox::from_id_salt(("roll_agg", p.id)).selected_text(p.rollup_agg.label()).show_ui(ui, |ui| {
                                for a in RollupAgg::ALL {
                                    if ui.selectable_value(&mut p.rollup_agg, a, a.label()).changed() { changed = true; }
                                }
                            });
                            if p.rollup_agg != RollupAgg::Count
                                && let Some(target) = relations.iter().find(|relation| Some(relation.id) == p.rollup_relation_prop)
                                    .and_then(|relation| all_dbs.iter().find(|db| Some(db.id) == relation.relation_target_db))
                            {
                                let kind = if p.rollup_agg == RollupAgg::PercentChecked {
                                    PropertyType::Checkbox
                                } else {
                                    PropertyType::Number
                                };
                                changed |= property_picker(ui, (p.id, "rollup_target"), "Property",
                                    &mut p.rollup_target_prop, target.properties.iter().filter(|property| property.kind == kind));
                            }
                        }
                        _ => {}
                    }
                });
            }
        }
    });
    changed
}

fn edit_cell_widget(ui: &mut Ui, db_props: &[PropertyDef], all_dbs: &[DatabaseSchema], row: &mut DatabaseRow, prop_idx: usize, focus: bool) -> bool {
    let prop = &db_props[prop_idx];
    let cell = row.cells.entry(prop.id).or_default();
    match prop.kind {
        PropertyType::Checkbox => {
            let response = ui.checkbox(&mut cell.checked, "");
            if focus { response.request_focus(); }
            response.changed()
        },
        PropertyType::Number => {
            let response = ui.add(egui::DragValue::new(&mut cell.number).speed(1.0));
            if focus { response.request_focus(); }
            response.changed()
        },
        PropertyType::Select => {
            let mut ch = false;
            let sel = if cell.text.is_empty() { "—" } else { &cell.text };
            egui::ComboBox::from_id_salt(("sel", row.id, prop.id)).selected_text(sel).width(105.0).show_ui(ui, |ui| {
                for opt in &prop.options {
                    if ui.selectable_value(&mut cell.text, opt.clone(), opt).changed() { ch = true; }
                }
            });
            ch
        }
        PropertyType::MultiSelect => {
            let mut joined = cell.multi.join(", ");
            if ui.add(egui::TextEdit::singleline(&mut joined).desired_width(110.0)).changed() {
                cell.multi = joined.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                true
            } else { false }
        }
        PropertyType::Relation => {
            let mut ch = false;
            if let Some(tdb) = prop.relation_target_db.and_then(|id| all_dbs.iter().find(|d| d.id == id)) {
                ui.menu_button(format!("{} linked", cell.related_rows.len()), |ui| {
                    for tr in &tdb.rows {
                        let label = tdb.properties.first().and_then(|tp| tr.cells.get(&tp.id)).map(|c| c.text.clone()).unwrap_or_else(|| "Row".into());
                        let mut linked = cell.related_rows.contains(&tr.id);
                        if ui.checkbox(&mut linked, label).changed() {
                            if linked { cell.related_rows.push(tr.id); } else { cell.related_rows.retain(|x| *x != tr.id); }
                            ch = true;
                        }
                    }
                });
            } else {
                ui.weak("Set relation target");
            }
            ch
        }
        PropertyType::Date => super::nsm::date_field(
            ui, egui::Id::new(("database_date", row.id, prop.id)), &prop.name, &mut cell.text,
        ),
        PropertyType::Url => {
            let mut ch = ui.add(egui::TextEdit::singleline(&mut cell.text).hint_text("https://…").desired_width(110.0)).changed();
            if !cell.text.is_empty() && ui.small_button("↗").clicked() {
                let _ = super::cloud_page::safe_open_url(ui.ctx(), &cell.text);
            }
            let _ = &mut ch;
            ch
        }
        PropertyType::Email | PropertyType::Text => {
            let response = ui.add(egui::TextEdit::singleline(&mut cell.text).desired_width(120.0));
            if focus { response.request_focus(); }
            response.changed()
        },
        PropertyType::Formula | PropertyType::Rollup => false,
    }
}

fn render_formula(ui: &mut Ui, db: &DatabaseSchema, row: usize, property: &PropertyDef) {
    use crate::engine::formula::Value;

    let Some(row_ref) = db.rows.get(row) else { return; };
    let value = match db.formula_value(&property.formula, row_ref) {
        Ok(value) => value,
        Err(error) => { ui.colored_label(status_warning(), error); return; }
    };
    let mut result = &value;
    let mut tags = Vec::new();
    while let Value::Styled(child, style) = result {
        tags.extend(style.iter().map(String::as_str));
        result = child;
    }
    let mut label = RichText::new(result.display()).color(accent_color());
    for tag in tags {
        label = match tag {
            "b" => label.strong(), "i" => label.italics(), "u" => label.underline(),
            "s" => label.strikethrough(), "c" => label.monospace(),
            "red" => label.color(egui::Color32::LIGHT_RED),
            "green" => label.color(egui::Color32::LIGHT_GREEN),
            "blue" => label.color(egui::Color32::LIGHT_BLUE),
            "gray" => label.color(text_muted()),
            _ => label,
        };
    }
    if let Value::Link(_, location) = result
        && let Ok(url) = url::Url::parse(location)
        && matches!(url.scheme(), "http" | "https" | "mailto" | "tel")
    {
        if ui.link(label).clicked() { let _ = super::cloud_page::safe_open_url(ui.ctx(), location); }
    } else { ui.label(label); }
}

#[derive(Clone, Default)]
struct DataGridUiState {
    filter: String,
    sort_col: Option<(Uuid, bool)>,
    pin_first: bool,
    horizontal_offset: f32,
    col_widths: BTreeMap<Uuid, f32>,
    selected_rows: std::collections::BTreeSet<usize>,
    anchor_row: Option<usize>,
    cursor: (usize, usize),
    cell_anchor: Option<(usize, usize)>,
    editing_cell: Option<(Uuid, Uuid)>,
    visible_rows: std::ops::Range<usize>,
    clipboard_feedback: Option<String>,
}

const GRID_SELECTION_WIDTH: f32 = 32.0;
const GRID_COLUMN_GAP: f32 = 12.0;
const GRID_ACTIONS_WIDTH: f32 = 188.0;

/// Clip scrollable cells at the pinned boundary. Header, body and totals share these positions.
struct GridColumns {
    widths: Vec<f32>,
    starts: Vec<f32>,
    viewport: f32,
    frozen_end: f32,
    offset: f32,
    pin_first: bool,
}

impl GridColumns {
    fn new(mut widths: Vec<f32>, viewport: f32, pin_first: bool, offset: f32) -> Self {
        if pin_first {
            if let Some(first) = widths.first_mut() {
                *first = first.min((viewport - GRID_SELECTION_WIDTH - 64.0).max(40.0));
            }
        }
        let mut starts = Vec::with_capacity(widths.len() + 1);
        let mut start = GRID_SELECTION_WIDTH;
        for width in &widths {
            starts.push(start);
            start += width + GRID_COLUMN_GAP;
        }
        starts.push(start);
        let frozen_end = if pin_first {
            starts.get(1).copied().unwrap_or(GRID_SELECTION_WIDTH)
        } else {
            GRID_SELECTION_WIDTH
        };
        let mut layout = Self { widths, starts, viewport, frozen_end, offset, pin_first };
        layout.offset = offset.clamp(0.0, layout.max_offset());
        layout
    }

    fn max_offset(&self) -> f32 {
        (self.starts.last().copied().unwrap_or_default() + GRID_ACTIONS_WIDTH - self.viewport).max(0.0)
    }

    fn left(&self, index: usize) -> f32 {
        self.starts[index] - if self.pin_first && index == 0 { 0.0 } else { self.offset }
    }

    fn cell<R>(&self, ui: &mut Ui, row: egui::Rect, index: usize, id: impl std::hash::Hash,
        draw: impl FnOnce(&mut Ui) -> R,
    ) -> Option<R> {
        let frozen = self.pin_first && index == 0;
        let left = row.left() + self.left(index);
        let width = self.widths.get(index).map_or(GRID_ACTIONS_WIDTH, |w| w + GRID_COLUMN_GAP);
        let rect = egui::Rect::from_min_size(egui::pos2(left, row.top()), Vec2::new(width, row.height()));
        let mut clip = row.intersect(ui.clip_rect());
        if !frozen {
            clip.min.x = clip.min.x.max(row.left() + self.frozen_end);
        }
        let visible = rect.intersect(clip);
        if !visible.is_positive() {
            return None;
        }
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.set_clip_rect(visible);
        Some(draw(&mut child))
    }
}

#[cfg(test)]
mod grid_layout_tests {
    use super::*;

    #[test]
    fn pinning_holds_only_the_first_column_still() {
        let frozen = GridColumns::new(vec![140.0, 200.0], 280.0, true, 65.0);
        let free = GridColumns::new(vec![140.0, 200.0], 280.0, false, 65.0);
        assert_eq!(frozen.left(0), GRID_SELECTION_WIDTH);
        assert_eq!(free.left(0), GRID_SELECTION_WIDTH - 65.0);
        assert_eq!(frozen.left(1), 119.0);
        assert_eq!(frozen.frozen_end, 184.0);
    }

    #[test]
    fn narrow_grids_keep_room_for_scrollable_cells() {
        let layout = GridColumns::new(vec![420.0, 100.0], 180.0, true, 10_000.0);
        assert!(layout.frozen_end < layout.viewport);
        assert_eq!(layout.offset, layout.max_offset());
        assert_eq!(layout.left(0), GRID_SELECTION_WIDTH);
    }
}

/// BoardUI-grade Knowledge Data Grid:
/// row virtualization (`ScrollArea::show_rows`), keyboard cell navigation (arrow keys), Shift-click
/// range selection, bulk edits (Toggle Done / Delete), click-to-sort headers, inline quick filter,
/// pinned first column, draggable column resize seams, and per-column Calculate summary footer.
fn view_table(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], row_indices: &[usize]) -> bool {
    let mut changed = false;
    let hidden = db.views.get(db.active_view).map(|v| &v.hidden_properties);
    let props_snapshot: Vec<_> = db
        .properties
        .iter()
        .filter(|prop| hidden.is_none_or(|h| !h.contains(&prop.id)))
        .cloned()
        .collect();
    if props_snapshot.is_empty() {
        ui.weak("Add a property to display table columns.");
        return false;
    }

    let state_id = ui.id().with(("board_data_grid_state", db.id));
    let mut gs = ui.data(|d| d.get_temp::<DataGridUiState>(state_id)).unwrap_or_default();

    let mut bulk_delete = false;
    let mut bulk_toggle_bool = false;
    let mut grid_focus = state_id.with("keyboard");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let navigate = super::nsm::button(ui, (db.id, "grid_navigation"), None,
            "Select cells", super::nsm::ButtonVariant::Secondary, 28.0)
            .on_hover_text("Arrow keys move · Shift+arrow selects · Enter or F2 edits · Ctrl+C copies · Ctrl+V pastes");
        grid_focus = navigate.id;
        if navigate.clicked() {
            navigate.request_focus();
            gs.editing_cell = None;
        }
        Frame::new()
            .fill(fill_soft())
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0_f32, border_subtle()))
            .show(ui, |ui| {
                if ui.add(egui::TextEdit::singleline(&mut gs.filter)
                    .frame(false).hint_text("Filter rows…").desired_width(180.0)).changed()
                {
                    gs.cell_anchor = None;
                    gs.editing_cell = None;
                }
            });
        if super::nsm::button(
            ui,
            ("grid_pin", db.id),
            None,
            if gs.pin_first { "Pinned col 1" } else { "Pin col 1" },
            if gs.pin_first {
                super::nsm::ButtonVariant::Primary
            } else {
                super::nsm::ButtonVariant::Secondary
            },
            28.0,
        )
        .clicked()
        {
            gs.pin_first = !gs.pin_first;
        }
        if !gs.selected_rows.is_empty() {
            let sel_n = gs.selected_rows.len();
            super::nsm::status_badge(
                ui,
                notesys_design_system::nsm::ControlStatus::Loading,
                &format!("{sel_n} selected"),
            );
            if props_snapshot.iter().any(|p| p.kind == PropertyType::Checkbox)
                && super::nsm::button(
                    ui,
                    ("grid_bulk_chk", db.id),
                    Some(super::icons::IconKind::Check),
                    "Toggle Done",
                    super::nsm::ButtonVariant::Secondary,
                    28.0,
                )
                .clicked()
            {
                bulk_toggle_bool = true;
            }
            if super::nsm::button(
                ui,
                ("grid_bulk_del", db.id),
                Some(super::icons::IconKind::Trash),
                "Delete selected",
                super::nsm::ButtonVariant::Danger,
                28.0,
            )
            .clicked()
            {
                bulk_delete = true;
            }
            if super::nsm::button(
                ui,
                ("grid_bulk_clr", db.id),
                None,
                "Clear",
                super::nsm::ButtonVariant::Ghost,
                28.0,
            )
            .clicked()
            {
                gs.selected_rows.clear();
                gs.anchor_row = None;
            }
        }
    });
    ui.add_space(4.0);

    let needle = gs.filter.trim().to_ascii_lowercase();
    let mut rows_view: Vec<usize> = row_indices
        .iter()
        .copied()
        .filter(|&ri| {
            if ri >= db.rows.len() {
                return false;
            }
            if needle.is_empty() {
                return true;
            }
            props_snapshot
                .iter()
                .any(|p| db.display_cell(all_dbs, ri, p).to_ascii_lowercase().contains(&needle))
        })
        .collect();

    if let Some((sort_pid, asc)) = gs.sort_col
        && let Some(sp) = props_snapshot.iter().find(|p| p.id == sort_pid)
    {
        if sp.kind == PropertyType::Number {
            let mut keyed: Vec<(usize, f64)> = rows_view
                .iter()
                .map(|&ri| {
                    let v = db
                        .rows
                        .get(ri)
                        .and_then(|r| r.cells.get(&sp.id))
                        .map(|c| c.number)
                        .unwrap_or(f64::NAN);
                    (ri, v)
                })
                .collect();
            keyed.sort_by(|a, b| {
                let ord = a.1.total_cmp(&b.1);
                if asc { ord } else { ord.reverse() }
            });
            rows_view.clear();
            rows_view.extend(keyed.into_iter().map(|(ri, _)| ri));
        } else {
            let mut keyed: Vec<(usize, String)> = rows_view
                .iter()
                .map(|&ri| (ri, db.display_cell(all_dbs, ri, sp).to_ascii_lowercase()))
                .collect();
            keyed.sort_by(|a, b| {
                let ord = a.1.cmp(&b.1);
                if asc { ord } else { ord.reverse() }
            });
            rows_view.clear();
            rows_view.extend(keyed.into_iter().map(|(ri, _)| ri));
        }
    }

    let num_rows = rows_view.len();
    let num_cols = props_snapshot.len();
    let row_h = 34.0;
    let row_stride = row_h + ui.spacing().item_spacing.y;
    let mut scroll_to_row = None;
    let mut reveal_column = false;
    let mut focus_editor = ui.data_mut(|data| data.remove_temp::<bool>(state_id.with("focus_cell_editor"))).unwrap_or(false);
    if gs.editing_cell.is_some() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        gs.editing_cell = None;
        ui.memory_mut(|memory| memory.request_focus(grid_focus));
    }
    if num_rows > 0 && num_cols > 0 {
        gs.cursor = (gs.cursor.0.min(num_rows - 1), gs.cursor.1.min(num_cols - 1));
        gs.cell_anchor = gs.cell_anchor.map(|(r, c)| (r.min(num_rows - 1), c.min(num_cols - 1)));
        if ui.memory(|memory| memory.has_focus(grid_focus)) {
            use egui::{Event, Key, Modifiers};
            let old = gs.cursor;
            let (extend, editing, copy, paste) = ui.input_mut(|input| {
                let modifiers = if input.modifiers.shift { Modifiers::SHIFT } else { Modifiers::NONE };
                if input.consume_key(modifiers, Key::ArrowDown) {
                    gs.cursor.0 = (gs.cursor.0 + 1).min(num_rows - 1);
                } else if input.consume_key(modifiers, Key::ArrowUp) {
                    gs.cursor.0 = gs.cursor.0.saturating_sub(1);
                } else if input.consume_key(modifiers, Key::ArrowRight) {
                    gs.cursor.1 = (gs.cursor.1 + 1).min(num_cols - 1);
                } else if input.consume_key(modifiers, Key::ArrowLeft) {
                    gs.cursor.1 = gs.cursor.1.saturating_sub(1);
                }
                let editing = input.consume_key(Modifiers::NONE, Key::F2)
                    || input.consume_key(Modifiers::NONE, Key::Enter);
                let mut copy = input.consume_key(Modifiers::COMMAND, Key::C);
                let mut paste = None;
                input.events.retain(|event| match event {
                    Event::Copy => { copy = true; false }
                    Event::Paste(text) => { paste = Some(text.clone()); false }
                    _ => true,
                });
                (input.modifiers.shift, editing, copy, paste)
            });
            if gs.cursor != old {
                if extend {
                    gs.cell_anchor.get_or_insert(old);
                } else {
                    gs.cell_anchor = None;
                }
                gs.editing_cell = None;
                reveal_column = true;
                if !gs.visible_rows.contains(&gs.cursor.0) {
                    scroll_to_row = Some(gs.cursor.0.saturating_sub(3) as f32 * row_stride);
                }
            }
            if editing {
                gs.editing_cell = Some((db.rows[rows_view[gs.cursor.0]].id, props_snapshot[gs.cursor.1].id));
                focus_editor = true;
            }
            let range = CellRange::between(gs.cell_anchor.unwrap_or(gs.cursor), gs.cursor);
            if copy {
                match database_clipboard::copy(db, all_dbs, &rows_view, &props_snapshot, &range) {
                    Ok(text) => {
                        ui.ctx().copy_text(text);
                        gs.clipboard_feedback = Some("Copied cells".to_owned());
                    }
                    Err(error) => gs.clipboard_feedback = Some(error),
                }
            }
            if let Some(text) = paste {
                let start = (*range.rows.start(), *range.columns.start());
                match database_clipboard::paste(db, &rows_view, &props_snapshot, start, &text) {
                    Ok(result) => {
                        changed |= result.written > 0;
                        gs.clipboard_feedback = Some(format!("Pasted {} · skipped {}", result.written, result.skipped));
                    }
                    Err(error) => gs.clipboard_feedback = Some(error),
                }
            }
        }
    }
    if let Some(message) = &gs.clipboard_feedback {
        ui.label(RichText::new(message).size(11.0).color(text_muted()));
    }
    let active_range = gs.cell_anchor.map(|anchor| CellRange::between(anchor, gs.cursor));

    let col_width = |widths: &BTreeMap<Uuid, f32>, pid: Uuid| -> f32 {
        widths.get(&pid).copied().unwrap_or(148.0).clamp(80.0, 420.0)
    };

    let mut action_row = None;
    let mut delete_row: Option<usize> = None;

    // Leave room for the vertical scrollbar in both the body and its fixed header.
    let viewport = (ui.available_width() - 12.0).max(1.0);
    let mut columns = GridColumns::new(
        props_snapshot.iter().map(|p| col_width(&gs.col_widths, p.id)).collect(),
        viewport, gs.pin_first, gs.horizontal_offset,
    );
    let max_offset = columns.max_offset();
    if reveal_column && !(columns.pin_first && gs.cursor.1 == 0) {
        let left = columns.starts[gs.cursor.1];
        let right = left + columns.widths[gs.cursor.1];
        let minimum = right - columns.viewport;
        let maximum = left - columns.frozen_end;
        columns.offset = columns.offset.max(minimum).min(maximum).clamp(0.0, max_offset);
    }
    if max_offset > 0.0 {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Horizontal scroll").size(11.0).color(text_muted()));
            let slider_width = ui.available_width().clamp(72.0, 236.0);
            ui.add(super::nsm::slider(&mut columns.offset, 0.0..=max_offset)
                .width(slider_width).show_value(false)).on_hover_text("Scroll table columns");
        });
    }
    gs.horizontal_offset = columns.offset;

    let (header, _) = ui.allocate_exact_size(Vec2::new(viewport, 28.0), egui::Sense::hover());
    let selection_rect = |row: egui::Rect| {
        egui::Rect::from_min_size(row.min, Vec2::new(GRID_SELECTION_WIDTH, row.height()))
    };
    let selection_layout = egui::Layout::left_to_right(egui::Align::Center);
    let mut selection = ui.new_child(egui::UiBuilder::new().id_salt("grid_select_all")
        .max_rect(selection_rect(header)).layout(selection_layout.clone()));
    let mut all_visible_selected = !rows_view.is_empty() && rows_view.iter().all(|ri| gs.selected_rows.contains(ri));
    if selection.checkbox(&mut all_visible_selected, "").on_hover_text("Select all visible rows").changed() {
        if all_visible_selected {
            gs.selected_rows.extend(rows_view.iter().copied());
        } else {
            gs.selected_rows.retain(|ri| !rows_view.contains(ri));
        }
    }
    for (ci, p) in props_snapshot.iter().enumerate() {
        let width = columns.widths[ci];
        columns.cell(ui, header, ci, ("header", p.id), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let sort_glyph = match gs.sort_col {
                Some((id, true)) if id == p.id => " ↑",
                Some((id, false)) if id == p.id => " ↓",
                _ => "",
            };
            let pin_tag = if ci == 0 && gs.pin_first { " [Pin]" } else { "" };
            let label = format!("{}{pin_tag}{sort_glyph}", p.name);
            if ui.add_sized(Vec2::new(width, 26.0),
                egui::Button::new(RichText::new(label).size(12.0).color(text_primary()))
                    .fill(fill_soft()).corner_radius(CornerRadius::same(4)))
                .on_hover_text(format!("Sort by {} ({})", p.name, p.kind.label())).clicked()
            {
                gs.cell_anchor = None;
                gs.editing_cell = None;
                gs.sort_col = match gs.sort_col {
                    Some((id, true)) if id == p.id => Some((p.id, false)),
                    Some((id, false)) if id == p.id => None,
                    _ => Some((p.id, true)),
                };
            }
            let (seam, drag) = ui.allocate_exact_size(Vec2::new(6.0, 26.0), egui::Sense::click_and_drag());
            drag.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, ui.is_enabled(),
                format!("Resize {} column", p.name)));
            if drag.clicked() {
                drag.request_focus();
            }
            let width_id = drag.id.with("starting_column_width");
            if drag.drag_started() {
                let original = col_width(&gs.col_widths, p.id);
                ui.data_mut(|data| data.insert_temp(width_id, original));
            }
            if drag.hovered() || drag.dragged() || drag.has_focus() {
                if drag.hovered() || drag.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                ui.painter().vline(seam.center().x, seam.y_range(), Stroke::new(2.0_f32, accent_color()));
            }
            if drag.dragged() {
                let original = ui.data(|data| data.get_temp::<f32>(width_id)).unwrap_or(width);
                gs.col_widths.insert(p.id, (original + drag.drag_delta().x).clamp(80.0, 420.0));
            }
            if drag.has_focus() {
                use egui::{Key, Modifiers};
                let change = ui.input_mut(|input| {
                    if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                        -8.0
                    } else if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                        8.0
                    } else {
                        0.0
                    }
                });
                if change != 0.0 {
                    gs.col_widths.insert(p.id, (col_width(&gs.col_widths, p.id) + change).clamp(80.0, 420.0));
                }
            }
        });
    }
    columns.cell(ui, header, num_cols, "header_actions", |ui| {
        ui.label(RichText::new("Actions").size(11.5).color(text_muted()));
    });
    super::nsm::divider(ui, None);

    let shift_held = ui.input(|i| i.modifiers.shift);
    let mut scrolling = egui::ScrollArea::vertical()
        .id_salt(("board_grid_scroll", db.id)).max_height(380.0);
    if let Some(offset) = scroll_to_row {
        scrolling = scrolling.vertical_scroll_offset(offset);
    }
    let body = scrolling.show_rows(ui, row_h, rows_view.len(), |ui, row_range| {
            gs.visible_rows = row_range.clone();
            for vis_idx in row_range {
                let ri = rows_view[vis_idx];
                let row_id = db.rows[ri].id;
                let (row, _) = ui.allocate_exact_size(Vec2::new(viewport, row_h), egui::Sense::hover());
                let is_row_selected = gs.selected_rows.contains(&ri);
                let row_bg = if is_row_selected {
                    accent_color().gamma_multiply(0.10)
                } else if vis_idx % 2 == 1 {
                    fill_soft().gamma_multiply(0.55)
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(row, 4.0, row_bg);

                let mut selection = ui.new_child(egui::UiBuilder::new().id_salt(("select_row", row_id))
                    .max_rect(selection_rect(row)).layout(selection_layout.clone()));
                let mut checked = is_row_selected;
                if selection.checkbox(&mut checked, "").on_hover_text("Select row").changed() {
                    if shift_held && let Some(anchor) = gs.anchor_row {
                        let lo = anchor.min(vis_idx);
                        let hi = anchor.max(vis_idx).min(rows_view.len() - 1);
                        for &idx in rows_view.get(lo..=hi).unwrap_or_default() {
                            gs.selected_rows.insert(idx);
                        }
                    } else if checked {
                        gs.selected_rows.insert(ri);
                        gs.anchor_row = Some(vis_idx);
                    } else {
                        gs.selected_rows.remove(&ri);
                    }
                }

                for (pi, property) in props_snapshot.iter().enumerate() {
                    columns.cell(ui, row, pi, (row_id, property.id), |ui| {
                        let focused = gs.cursor == (vis_idx, pi);
                        let selected = active_range.as_ref().is_some_and(|range| range.contains(vis_idx, pi));
                        let editable = !matches!(property.kind, PropertyType::Formula | PropertyType::Rollup);
                        let editing = editable && gs.editing_cell == Some((row_id, property.id));
                        let width = columns.widths[pi];
                        let fill = if selected {
                            accent_color().gamma_multiply(0.15)
                        } else if pi == 0 && gs.pin_first {
                            sidebar_active()
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        if editing {
                            ui.set_width(width);
                            if let Some(row_mut) = db.rows.get_mut(ri) {
                                changed |= edit_cell_widget(ui, &props_snapshot, all_dbs, row_mut, pi, focus_editor);
                                focus_editor = false;
                            }
                        } else {
                            let display = db.display_cell(all_dbs, ri, property);
                            let response = ui.add_sized([width, 28.0],
                                egui::Button::new(RichText::new(&display).color(text_primary()))
                                    .fill(fill).stroke(if focused {
                                        Stroke::new(1.0_f32, accent_color())
                                    } else { Stroke::NONE }).truncate())
                                .on_hover_text(if display.is_empty() { &property.name } else { &display });
                            if response.clicked() {
                                if shift_held {
                                    gs.cell_anchor.get_or_insert(gs.cursor);
                                } else {
                                    gs.cell_anchor = None;
                                }
                                gs.cursor = (vis_idx, pi);
                                gs.editing_cell = None;
                                ui.memory_mut(|memory| memory.request_focus(grid_focus));
                            }
                            if editable && response.double_clicked() {
                                gs.editing_cell = Some((row_id, property.id));
                                ui.data_mut(|data| data.insert_temp(state_id.with("focus_cell_editor"), true));
                            } else if !editable {
                                super::widgets::clean_context_menu(&response, ("db_cell_ctx", row_id, property.id), |ui| {
                                    if property.kind == PropertyType::Formula {
                                        render_formula(ui, db, ri, property);
                                    } else {
                                        ui.label(&display);
                                    }
                                });
                            }
                        }
                    });
                }

                columns.cell(ui, row, num_cols, ("row_actions", row_id), |ui| {
                    open_row(ui, db, ri, "Open");
                    if let Some(button) = &db.row_button
                        && super::nsm::button(ui, ("db_row_btn", row_id), None,
                            &button.label, super::nsm::ButtonVariant::Secondary, 24.0).clicked()
                    {
                        action_row = Some(ri);
                    }
                    if super::nsm::button(ui, ("db_del_row", row_id), Some(super::icons::IconKind::Trash),
                        "", super::nsm::ButtonVariant::Ghost, 24.0)
                        .on_hover_text("Delete row").clicked()
                    {
                        delete_row = Some(ri);
                    }
                });
            }
        });
    if max_offset > 0.0
        && ui.rect_contains_pointer(body.inner_rect)
    {
        let horizontal_delta = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.x));
        if horizontal_delta != 0.0 {
            gs.horizontal_offset = (columns.offset - horizontal_delta).clamp(0.0, max_offset);
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        }
    }

    // Per-column Calculate summary footer row (aligned to column widths)
    super::nsm::divider(ui, None);
    let agg_store_id = ui.id().with(("db_table_agg", db.id));
    let mut aggs = ui
        .data(|d| d.get_temp::<BTreeMap<Uuid, u8>>(agg_store_id))
        .unwrap_or_default();
    let mut aggs_changed = false;
    let (footer, _) = ui.allocate_exact_size(Vec2::new(viewport, 24.0), egui::Sense::hover());
    for (ci, p) in props_snapshot.iter().enumerate() {
        columns.cell(ui, footer, ci, ("totals", p.id), |ui| {
            let mode = *aggs.get(&p.id).unwrap_or(&0);
            let label = match mode {
                1 => format!("Count {}", rows_view.len()),
                2 | 3 | 4 | 5 => {
                    let mut nums = Vec::with_capacity(rows_view.len());
                    for &ri in &rows_view {
                        if let Some(row) = db.rows.get(ri) {
                            if p.kind == PropertyType::Number {
                                if let Some(c) = row.cells.get(&p.id) {
                                    nums.push(c.number);
                                }
                            } else if let Ok(v) = db.display_cell(all_dbs, ri, p).replace(',', "").parse::<f64>()
                                && v.is_finite()
                            {
                                nums.push(v);
                            }
                        }
                    }
                    if nums.is_empty() {
                        "No nums".to_owned()
                    } else {
                        match mode {
                            2 => format!("Sum {:.2}", nums.iter().sum::<f64>()),
                            3 => format!("Avg {:.2}", nums.iter().sum::<f64>() / nums.len() as f64),
                            4 => format!("Min {:.2}", nums.iter().copied().fold(f64::INFINITY, f64::min)),
                            _ => format!("Max {:.2}", nums.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
                        }
                    }
                }
                6 => {
                    let total = rows_view.len().max(1);
                    let checked = rows_view
                        .iter()
                        .filter(|&&ri| db.rows.get(ri).and_then(|r| r.cells.get(&p.id)).is_some_and(|c| c.checked))
                        .count();
                    format!("{:.0}%", (checked as f64 / total as f64) * 100.0)
                }
                _ => "Calculate".to_owned(),
            };
            ui.menu_button(
                    RichText::new(label)
                        .size(11.0)
                        .family(mono_family())
                        .color(if mode == 0 { text_muted() } else { accent_color() }),
                    |ui| {
                        for (m, lbl) in [
                            (0u8, "None"),
                            (1, "Count"),
                            (2, "Sum"),
                            (3, "Average"),
                            (4, "Min"),
                            (5, "Max"),
                            (6, "% Checked"),
                        ] {
                            if ui.selectable_label(mode == m, lbl).clicked() {
                                aggs.insert(p.id, m);
                                aggs_changed = true;
                                ui.close_menu();
                            }
                        }
                    },
            );
        });
    }
    if aggs_changed {
        ui.data_mut(|d| d.insert_temp(agg_store_id, aggs));
    }

    if bulk_toggle_bool
        && let Some(bool_prop) = props_snapshot.iter().find(|p| p.kind == PropertyType::Checkbox)
    {
        for &ri in &gs.selected_rows {
            if let Some(row) = db.rows.get_mut(ri) {
                let entry = row.cells.entry(bool_prop.id).or_default();
                entry.checked = !entry.checked;
                changed = true;
            }
        }
    }
    if bulk_delete {
        let mut to_del: Vec<usize> = gs.selected_rows.iter().copied().filter(|&ri| ri < db.rows.len()).collect();
        to_del.sort_unstable_by(|a, b| b.cmp(a));
        for ri in to_del {
            let id = db.rows.remove(ri).id;
            for row in &mut db.rows {
                if row.parent == Some(id) {
                    row.parent = None;
                }
                row.dependencies.retain(|d| *d != id);
            }
            changed = true;
        }
        gs.selected_rows.clear();
        gs.anchor_row = None;
    }
    ui.data_mut(|d| d.insert_temp(state_id, gs));
    if let Some(row) = action_row && let Some(button) = &db.row_button {
        match button.action {
            RowButtonAction::ToggleCheckbox(id) => {
                if db.properties.iter().any(|property| property.id == id && property.kind == PropertyType::Checkbox) {
                    let checked = &mut db.rows[row].cells.entry(id).or_default().checked;
                    *checked = !*checked;
                    changed = true;
                }
            }
            RowButtonAction::AddFromTemplate(id) => {
                if let Some(template) = db.row_templates.iter().find(|template| template.id == id) {
                    let mut new = template.clone();
                    new.id = Uuid::new_v4();
                    db.rows.push(new);
                    changed = true;
                }
            }
        }
    }
    if let Some(ri) = delete_row {
        let id = db.rows.remove(ri).id;
        for row in &mut db.rows {
            if row.parent == Some(id) { row.parent = None; }
            row.dependencies.retain(|dependency| *dependency != id);
        }
        changed = true;
    }
    changed
}

fn view_board(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], row_indices: &[usize], active_v: usize) -> bool {
    let mut changed = false;
    let group_prop = db.views[active_v].group_by
        .and_then(|id| db.properties.iter().find(|p| p.id == id).cloned())
        .or_else(|| db.properties.iter().find(|p| p.kind == PropertyType::Select).cloned());
    let Some(gp) = group_prop else {
        ui.label("Add a Select property to group Kanban columns.");
        return false;
    };
    let columns = gp.options.iter().map(|option| Some(option.as_str())).chain([None]);
    let title_prop_id = db.properties.first().map(|p| p.id);
    let mut move_card: Option<(usize, String)> = None;

    let dragging_card = egui::DragAndDrop::has_payload_of_type::<usize>(ui.ctx());
    ui.horizontal(|ui| {
        for (col_idx, column) in columns.enumerate() {
            let (col_inner, dropped_ri) = ui.dnd_drop_zone::<usize, _>(
                Frame::new()
                    .fill(fill_soft())
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(8)),
                |ui| {
                    ui.set_width(210.0);
                    ui.strong(column.unwrap_or("Uncategorized"));
                    ui.separator();
                    for &ri in row_indices {
                        let cur = db.rows[ri].cells.get(&gp.id).map(|c| c.text.clone()).unwrap_or_default();
                        let matches_col = column.map_or_else(|| !gp.options.contains(&cur), |option| cur == option);
                        if !matches_col { continue; }
                        let card_title = title_prop_id.and_then(|tid| db.rows[ri].cells.get(&tid)).map(|c| c.text.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".into());
                        let card_resp = Frame::new().fill(card_fill()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(8)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let grip = ui.add(egui::Label::new(RichText::new("⋮⋮").color(text_muted())).sense(egui::Sense::drag())).on_hover_text("Drag card to another column");
                                grip.dnd_set_drag_payload(ri);
                                open_row(ui, db, ri, &card_title);
                            });
                            let hidden = &db.views[active_v].hidden_properties;
                            for p in db.properties.iter().skip(1).filter(|p| !hidden.contains(&p.id)).take(3) {
                                let v = db.display_cell(all_dbs, ri, p);
                                if !v.is_empty() { ui.weak(format!("{}: {v}", p.name)); }
                            }
                            ui.horizontal_wrapped(|ui| {
                                for target_opt in &gp.options {
                                    if *target_opt != cur && ui.small_button(format!("→ {target_opt}")).clicked() {
                                        move_card = Some((ri, target_opt.clone()));
                                    }
                                }
                            });
                        });
                        card_resp.response.dnd_set_drag_payload(ri);
                        ui.add_space(4.0);
                    }
                    if ui.small_button("+ Add card").clicked() {
                        let mut cells = BTreeMap::new();
                        if let Some(option) = column {
                            cells.insert(gp.id, PropValue { text: option.to_owned(), ..Default::default() });
                        }
                        if let Some(tid) = title_prop_id {
                            cells.insert(tid, PropValue { text: "New item".into(), ..Default::default() });
                        }
                        db.rows.push(DatabaseRow::new(cells));
                        changed = true;
                    }
                },
            );
            let hovered = col_inner.response.hovered() && dragging_card;
            if hovered {
                ui.painter().rect_stroke(
                    col_inner.response.rect,
                    CornerRadius::same(8),
                    egui::Stroke::new(1.5_f32, accent_color()),
                    egui::StrokeKind::Inside,
                );
            }
            if let Some(dropped) = dropped_ri {
                let _ = col_idx;
                move_card = Some((*dropped, column.unwrap_or("").to_owned()));
            }
        }
    });
    if let Some((ri, dest)) = move_card {
        db.rows[ri].cells.entry(gp.id).or_default().text = dest;
        changed = true;
    }
    changed
}

fn view_gallery(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], row_indices: &[usize]) -> bool {
    let title_id = db.properties.first().map(|p| p.id);
    let badge_prop = db.properties.iter().find(|p| p.kind == PropertyType::Select);
    ui.horizontal_wrapped(|ui| {
        for &ri in row_indices {
            let title = title_id.and_then(|id| db.rows[ri].cells.get(&id)).map(|c| c.text.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Card".into());
            Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.set_width(192.0);
                let (cov, _) = ui.allocate_exact_size(Vec2::new(192.0, 20.0), egui::Sense::hover());
                ui.painter().rect_filled(cov, CornerRadius::same(4), accent_color().gamma_multiply(0.18));
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    open_row(ui, db, ri, &title);
                    if let Some(bp) = badge_prop {
                        let status = db.display_cell(all_dbs, ri, bp);
                        if !status.is_empty() {
                            Frame::new()
                                .fill(accent_color().gamma_multiply(0.16))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(status).size(10.5).color(accent_color()));
                                });
                        }
                    }
                });
                ui.separator();
                let hidden = &db.views[db.active_view].hidden_properties;
                for p in db.properties.iter().skip(1).filter(|p| !hidden.contains(&p.id)).take(4) {
                    let val = db.display_cell(all_dbs, ri, p);
                    ui.weak(format!("{}: {}", p.name, if val.is_empty() { "—" } else { &val }));
                }
            });
        }
    });
    false
}

fn view_calendar(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], row_indices: &[usize], st: &mut DatabaseUiState, active_v: usize) -> bool {
    let mut changed = false;
    let date_prop_id = db.views[active_v].date_prop.or_else(|| db.properties.iter().find(|p| p.kind == PropertyType::Date).map(|p| p.id));
    let Some(dp_id) = date_prop_id else {
        ui.label("Add a Date property (YYYY-MM-DD) to use Calendar view.");
        return false;
    };
    let title_id = db.properties.first().map(|p| p.id);
    ui.horizontal(|ui| {
        if ui.small_button("◀").clicked() {
            if st.cal_month == 1 { st.cal_month = 12; st.cal_year -= 1; } else { st.cal_month -= 1; }
        }
        ui.strong(format!("{:04}-{:02}", st.cal_year, st.cal_month));
        if ui.small_button("▶").clicked() {
            if st.cal_month == 12 { st.cal_month = 1; st.cal_year += 1; } else { st.cal_month += 1; }
        }
    });
    use chrono::{Datelike, NaiveDate};
    let weekday_offset = NaiveDate::from_ymd_opt(st.cal_year, st.cal_month, 1)
        .map_or(0, |date| date.weekday().num_days_from_monday());
    let days_in_month = match st.cal_month {
        2 => if st.cal_year.rem_euclid(4) == 0 && (st.cal_year.rem_euclid(100) != 0 || st.cal_year.rem_euclid(400) == 0) { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let mut add_date: Option<String> = None;
    let _ = all_dbs;
    egui::Grid::new(("db_cal", db.id)).spacing(Vec2::new(4.0, 4.0)).show(ui, |ui| {
        for name in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
            ui.strong(name);
        }
        ui.end_row();
        for _ in 0..weekday_offset {
            ui.allocate_space(Vec2::new(92.0, 56.0));
        }
        for day in 1..=days_in_month {
            let date_str = format!("{:04}-{:02}-{:02}", st.cal_year, st.cal_month, day);
            Frame::new().fill(fill_soft()).corner_radius(CornerRadius::same(4)).inner_margin(Margin::same(4)).show(ui, |ui| {
                ui.set_min_size(Vec2::new(92.0, 56.0));
                ui.horizontal(|ui| {
                    ui.weak(format!("{day}"));
                    if ui.small_button("+").on_hover_text("Add item on this date").clicked() {
                        add_date = Some(date_str.clone());
                    }
                });
                for &ri in row_indices {
                    let row_date = db.rows[ri].cells.get(&dp_id).map(|c| c.text.as_str()).unwrap_or("");
                    if row_date == date_str {
                        let t = title_id.and_then(|id| db.rows[ri].cells.get(&id)).map(|c| c.text.as_str()).unwrap_or("Item");
                        open_row(ui, db, ri, t);
                    }
                }
            });
            if (day + weekday_offset).is_multiple_of(7) { ui.end_row(); }
        }
    });
    if let Some(d) = add_date {
        let mut cells = BTreeMap::new();
        cells.insert(dp_id, PropValue { text: d, ..Default::default() });
        if let Some(tid) = title_id { cells.insert(tid, PropValue { text: "Scheduled item".into(), ..Default::default() }); }
        db.rows.push(DatabaseRow::new(cells));
        changed = true;
    }
    changed
}

fn view_list(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], row_indices: &[usize]) -> bool {
    let mut changed = false;
    let title_id = db.properties.first().map(|p| p.id);
    for &ri in row_indices {
        ui.horizontal(|ui| {
            let hidden = &db.views[db.active_view].hidden_properties;
            if let Some(tid) = title_id.filter(|id| !hidden.contains(id)) {
                let cell = db.rows[ri].cells.entry(tid).or_default();
                changed |= ui.add(egui::TextEdit::singleline(&mut cell.text).desired_width(220.0)).changed();
            }
            open_row(ui, db, ri, "Open");
            let hidden = &db.views[db.active_view].hidden_properties;
            for p in db.properties.iter().skip(1).filter(|p| !hidden.contains(&p.id)) {
                let v = db.display_cell(all_dbs, ri, p);
                if !v.is_empty() { ui.weak(format!("{}: {v}", p.name)); }
            }
        });
    }
    changed
}

fn view_timeline(ui: &mut Ui, db: &mut DatabaseSchema, all_dbs: &[DatabaseSchema], row_indices: &[usize], active_v: usize) -> bool {
    let date_prop = db.views[active_v].date_prop.or_else(|| db.properties.iter().find(|p| p.kind == PropertyType::Date).map(|p| p.id));
    let title_id = db.properties.first().map(|p| p.id);
    let _ = all_dbs;
    let mut dated: Vec<(usize, String, chrono::NaiveDate)> = Vec::new();
    let mut unscheduled: Vec<(usize, String)> = Vec::new();
    for &ri in row_indices {
        let title = title_id.and_then(|id| db.rows[ri].cells.get(&id)).map(|c| c.text.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Item".into());
        let date_str = date_prop.and_then(|id| db.rows[ri].cells.get(&id)).map(|c| c.text.trim()).unwrap_or("");
        if let Ok(d) = chrono::NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
            dated.push((ri, title, d));
        } else {
            unscheduled.push((ri, title));
        }
    }
    if let (Some(min_d), Some(max_d)) = (dated.iter().map(|x| x.2).min(), dated.iter().map(|x| x.2).max()) {
        let span = (max_d - min_d).num_days().max(6) as f32;
        let mid_d = min_d + chrono::Duration::days((span * 0.5).round() as i64);
        ui.horizontal(|ui| {
            ui.weak(min_d.format("%Y-%m-%d").to_string());
            ui.with_layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
                ui.weak(mid_d.format("%Y-%m-%d").to_string());
            });
            ui.weak(max_d.format("%Y-%m-%d").to_string());
        });
        ui.separator();
        let track_w = (ui.available_width() - 120.0).max(160.0);
        dated.sort_by_key(|x| x.2);
        for (ri, title, d) in &dated {
            let offset_px = (((*d - min_d).num_days() as f32 / span) * (track_w * 0.68)).clamp(0.0, track_w * 0.72);
            ui.horizontal(|ui| {
                ui.weak(format!("{d}"));
                ui.add_space(offset_px);
                Frame::new()
                    .fill(accent_color().gamma_multiply(0.18))
                    .stroke(egui::Stroke::new(1.0_f32, accent_color()))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        open_row(ui, db, *ri, title);
                    });
            });
        }
    }
    if !unscheduled.is_empty() {
        ui.add_space(6.0);
        ui.weak("Unscheduled");
        ui.horizontal_wrapped(|ui| {
            for (ri, title) in &unscheduled {
                open_row(ui, db, *ri, title);
            }
        });
    }
    false
}
