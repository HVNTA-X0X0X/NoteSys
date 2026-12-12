use egui::{Id, Ui};
use uuid::Uuid;

use super::state::{AppScreen, NoteSysApp};
use crate::model::archive::{load_notes_archive, notebook_archive_path};
use crate::model::document::{DocumentKind, Notebook};

pub fn show_history(ui: &mut Ui, app: &mut NoteSysApp, open: &mut bool) {
    if !*open {
        return;
    }
    let id = Id::new("knowledge_recovery");
    let eligible = |note: &&crate::model::library::NotebookMeta| {
        note.workspace == app.library.active_workspace && !note.locked
    };
    let mut selected = ui.data(|data| data.get_temp::<Uuid>(id))
        .or_else(|| app.active_doc().map(|doc| doc.notebook.id));
    let mut restore = None;
    super::surfaces::paint_modal_backdrop_blur(ui.ctx(), id, super::theme::is_dark());
    let dialog = egui::Modal::new(id).show(ui.ctx(), |ui| {
        ui.heading("Note history");
        egui::ComboBox::from_id_salt("history_note")
            .selected_text(app.library.notebooks.iter().filter(eligible)
                .find(|n| Some(n.id) == selected).map_or("Choose a note", |note| &note.title))
            .show_ui(ui, |ui| {
                for note in app.library.notebooks.iter().filter(eligible) {
                    ui.selectable_value(&mut selected, Some(note.id), &note.title);
                }
            });
        if let Some(note) = app.library.notebooks.iter().filter(eligible).find(|n| Some(n.id) == selected) {
            let snapshots = crate::model::recovery::snapshots(&notebook_archive_path(note.id));
            if snapshots.is_empty() {
                ui.weak("No saved versions yet.");
            }
            for snapshot in snapshots {
                if ui.button(format!("Recover a copy · {}", snapshot.timestamp
                    .with_timezone(&chrono::Local).format("%d %b %Y, %H:%M:%S"))).clicked()
                {
                    restore = Some((note.id, note.folder_id, snapshot.path));
                }
            }
        }
        if ui.button("Done").clicked() {
            *open = false;
        }
    });
    if dialog.should_close() {
        *open = false;
    }
    if let Some(selected) = selected {
        ui.data_mut(|data| data.insert_temp(id, selected));
    }
    if let Some((id, folder, path)) = restore {
        match load_notes_archive(&path) {
            Ok((mut note, assets)) if note.id == id => {
                note.id = Uuid::new_v4();
                note.title.push_str(" (Recovered)");
                note.folder_id = folder.filter(|id| app.library.folders.iter().any(|f| f.id == *id && !f.trashed));
                note.trashed = false;
                note.favorite = false;
                note.touch();
                app.create_and_open_notebook(note, assets);
                *open = false;
            }
            Ok(_) => app.notify("Recovery archive belongs to a different note."),
            Err(error) => app.notify(format!("Recovery failed: {error}")),
        }
    }
}

/// Compose new text notes from a selection or from the text of two workspace notes.
pub fn show_composer(ui: &mut Ui, app: &mut NoteSysApp, open: &mut bool) {
    use crate::engine::richtext::{CharStyle, decode_runs, encode_runs};

    if !*open {
        return;
    }
    app.flush_text_sessions();
    let Some(source) = app.active_doc().filter(|doc| {
        !doc.is_protected && doc.notebook.kind == DocumentKind::TextDocument
    }) else {
        *open = false;
        return;
    };
    let id = Id::new(("knowledge_composer", source.notebook.id));
    let editor_id = Id::new(("rich_edit", source.notebook.id));
    let selection = egui::TextEdit::load_state(ui.ctx(), editor_id).and_then(|state| state.cursor.char_range());
    let mut target = ui.data(|data| data.get_temp::<Uuid>(id));
    let mut extract = false;
    let mut remove_excerpt = false;
    let mut merge = false;
    super::surfaces::paint_modal_backdrop_blur(ui.ctx(), id, super::theme::is_dark());
    let dialog = egui::Modal::new(id).show(ui.ctx(), |ui| {
        ui.heading("Compose notes");
        let has_selection = selection.is_some_and(|range| range.primary.index != range.secondary.index);
        extract = ui.add_enabled(has_selection, egui::Button::new("Copy selection to a new note")).clicked();
        remove_excerpt = ui.add_enabled(has_selection, egui::Button::new("Extract selection and leave a link")).clicked();
        extract |= remove_excerpt;
        egui::ComboBox::from_id_salt("merge_note").selected_text(
            app.library.notebooks.iter().find(|meta| Some(meta.id) == target)
                .map_or("Choose another note", |note| &note.title)
        ).show_ui(ui, |ui| {
            for note in app.library.notebooks.iter().filter(|note| {
                !note.trashed && !note.locked && note.workspace == app.library.active_workspace
                    && note.kind == DocumentKind::TextDocument && note.id != source.notebook.id
            }) {
                ui.selectable_value(&mut target, Some(note.id), &note.title);
            }
        });
        merge = ui.add_enabled(target.is_some(), egui::Button::new("Merge text into a new note")).clicked();
        if ui.button("Done").clicked() {
            *open = false;
        }
    });
    if dialog.should_close() {
        *open = false;
    }
    if let Some(id_target) = target {
        ui.data_mut(|data| data.insert_temp(id, id_target));
    }
    let source_id = source.notebook.id;
    let mut extracted_range = None;
    let note = &source.notebook;
    let mut combined = Notebook::new_text_document(format!("{} · Excerpt", note.title), note.folder_id);
    combined.flow_meta = note.flow_meta;
    if extract && let Some(range) = selection {
        let [first, last] = range.sorted();
        let count = note.flow_text.chars().count();
        let start = first.index.min(count);
        let end = last.index.min(count);
        if start == end {
            return;
        }
        combined.flow_text = note.flow_text.chars().skip(start).take(end - start).collect();
        combined.flow_attrs = encode_runs(&decode_runs(&note.flow_attrs, count)[start..end]);
        if remove_excerpt {
            let base = format!("{} · Excerpt", note.title.replace(['[', ']', '|', '#', '\n', '\r'], " "));
            combined.title = crate::migrate::unique_title(&base, &|title| app.library.notebooks.iter().any(|meta| {
                meta.workspace == app.library.active_workspace && meta.title.eq_ignore_ascii_case(title)
            }));
            extracted_range = Some(start..end);
        }
    } else if merge && let Some(id) = target {
        if !app.library.notebooks.iter().any(|meta| meta.id == id && !meta.locked && !meta.trashed
            && meta.workspace == app.library.active_workspace && meta.kind == DocumentKind::TextDocument)
        {
            app.notify("Choose an available text note.");
            return;
        }
        let loaded;
        let other = if let Some(doc) = app.open_docs.iter().find(|doc| doc.notebook.id == id) {
            &doc.notebook
        } else {
            match load_notes_archive(&notebook_archive_path(id)) {
                Ok((notebook, _)) => { loaded = notebook; &loaded }
                Err(error) => {
                    app.notify(format!("Could not open the second note: {error}"));
                    return;
                }
            }
        };
        combined.title = format!("{} + {}", note.title, other.title);
        combined.flow_text = format!("{}\n\n{}", note.flow_text, other.flow_text);
        let mut attrs = decode_runs(&note.flow_attrs, note.flow_text.chars().count());
        attrs.extend([CharStyle::default(); 2]);
        attrs.extend(decode_runs(&other.flow_attrs, other.flow_text.chars().count()));
        combined.flow_attrs = encode_runs(&attrs);
    } else {
        return;
    }
    let new_id = combined.id;
    let title = combined.title.clone();
    app.create_and_open_notebook(combined, Default::default());
    if app.active_doc().is_some_and(|doc| doc.notebook.id == new_id) {
        if let Some(range) = extracted_range
            && let Some(doc) = app.open_docs.iter_mut().find(|doc| doc.notebook.id == source_id)
            && let Some(session) = app.text_sessions.get_mut(&source_id)
        {
            session.replace_document_range(&mut doc.notebook, range, &format!("[[{title}]]"));
            doc.notebook.touch();
            doc.dirty = true;
        }
        app.screen = AppScreen::Library;
        *open = false;
    }
}
