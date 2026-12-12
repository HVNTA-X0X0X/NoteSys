//! Page-scoped structured Notion-style blocks: rich-text inline spans, synced blocks across pages,
//! inline databases, clickable `[[wikilinks]]`, and slash insertion.

use egui::text::LayoutJob;
use egui::{Color32, FontFamily, FontId, RichText, TextFormat};
use uuid::Uuid;

use crate::engine::vault::parse_wikilinks;
use crate::model::document::{BlockKind, DatabaseSchema, PageBlock, RichSpan};
use super::state::NoteSysApp;
use super::theme::{accent_color, border_subtle, fill_soft, text_primary, text_secondary};

enum Edit {
    Add(BlockKind),
    InsertAfter(usize, BlockKind),
    Replace(usize, PageBlock),
    DuplicateSynced(usize),
    Unsync(usize),
    Remove(usize),
    Move(usize, usize),
    MoveTo(usize, usize),
}

pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !app.blocks_open || app.screen != super::state::AppScreen::Workspace {
        return;
    }
    let Some((doc_title, idx, page_id, blocks, mut all_dbs)) = app.active_doc().and_then(|d| {
        let p = d.notebook.pages.get(d.active_page)?;
        Some((d.notebook.title.clone(), d.active_page, p.id, p.blocks.clone(), d.notebook.databases.clone()))
    }) else {
        return;
    };

    let mut edit = None;
    let mut open = true;
    let mut nav_target: Option<String> = None;
    let mut local_target = None;
    let mut db_mutated = false;
    let read_only = app.tools.read_only;

    super::sheets::show_native_sheet(ctx, "notesys_blocks_sheet", "Page Blocks", &mut open, 640.0, |ui| {
        ui.add_enabled_ui(!read_only, |ui| {
            ui.horizontal(|ui| {
                ui.weak(format!("{doc_title} · Page {}", idx + 1));
                if ui.small_button("Open Databases…").clicked() {
                    super::knowledge::open(app, super::knowledge::KnowledgeTab::Databases);
                }
            });
            egui::ScrollArea::vertical().id_salt(page_id).max_height(460.0).show(ui, |ui| {
                let mut float_collapsed = false;
                let mut float_hidden = 0usize;
                for (i, block) in blocks.iter().enumerate() {
                    if block.kind == BlockKind::Heading {
                        if float_collapsed && float_hidden > 0 {
                            ui.label(RichText::new(format!("  ▸ {float_hidden} collapsed block(s)")).size(11.0).color(super::theme::text_muted()));
                        }
                        float_collapsed = block.checked;
                        float_hidden = 0;
                    } else if float_collapsed {
                        float_hidden += 1;
                        continue;
                    }
                    ui.push_id((page_id, block.id), |ui| {
                    let jump = egui::Id::new("block_outline_jump");
                    if ui.data(|data| data.get_temp::<Uuid>(jump)) == Some(block.id) {
                        ui.scroll_to_cursor(Some(egui::Align::TOP));
                        ui.data_mut(|data| data.remove::<Uuid>(jump));
                    }
                        let mut next = block.clone();
                        let mut changed = false;

                        ui.horizontal(|ui| {
                            let drag = ui.add(egui::Label::new(RichText::new("⋮⋮").color(super::theme::text_muted())).sense(egui::Sense::drag())).on_hover_text("Drag to reorder block");
                            drag.dnd_set_drag_payload(i);
                            if egui::DragAndDrop::has_payload_of_type::<usize>(ui.ctx()) && drag.hovered() {
                                ui.painter().hline(drag.rect.x_range(), drag.rect.top(), egui::Stroke::new(2.0_f32, accent_color()));
                            }
                            if let Some(from) = drag.dnd_release_payload::<usize>() && *from != i {
                                edit = Some(Edit::MoveTo(*from, i));
                            }
                            if ui.small_button("+").on_hover_text("Insert block below").clicked() {
                                edit = Some(Edit::InsertAfter(i, BlockKind::Paragraph));
                            }
                            ui.strong(block.kind.label());
                            if block.sync_group_id.is_some() {
                                ui.label(RichText::new("Synced").size(11.0).color(accent_color()));
                            }
                            if !matches!(block.kind, BlockKind::Table | BlockKind::InlineDatabase) {
                                let span = next.spans.first().cloned().unwrap_or_default();
                                if ui.selectable_label(span.bold, "B").clicked() { set_primary_style(&mut next, |s| s.bold = !s.bold); changed = true; }
                                if ui.selectable_label(span.italic, "I").clicked() { set_primary_style(&mut next, |s| s.italic = !s.italic); changed = true; }
                                if ui.selectable_label(span.underline, "U").clicked() { set_primary_style(&mut next, |s| s.underline = !s.underline); changed = true; }
                                if ui.selectable_label(span.strike, "S").clicked() { set_primary_style(&mut next, |s| s.strike = !s.strike); changed = true; }
                                if ui.selectable_label(span.code, "<>").clicked() { set_primary_style(&mut next, |s| s.code = !s.code); changed = true; }
                                if ui.selectable_label(span.highlight, "Hi").clicked() { set_primary_style(&mut next, |s| s.highlight = !s.highlight); changed = true; }
                            }
                            ui.menu_button("⋯", |ui| {
                                if i > 0 && ui.button("Move up").clicked() { edit = Some(Edit::Move(i, i - 1)); ui.close_menu(); }
                                if i + 1 < blocks.len() && ui.button("Move down").clicked() { edit = Some(Edit::Move(i, i + 1)); ui.close_menu(); }
                                if ui.button("Copy as Synced Block").clicked() { edit = Some(Edit::DuplicateSynced(i)); ui.close_menu(); }
                                if block.sync_group_id.is_some() && ui.button("Unsync Block").clicked() { edit = Some(Edit::Unsync(i)); ui.close_menu(); }
                                if ui.button("Remove block").clicked() { edit = Some(Edit::Remove(i)); ui.close_menu(); }
                            });
                        });

                        // Show styled preview when rich spans are active
                        if let Some(primary) = next.spans.first()
                            && (primary.bold || primary.italic || primary.underline || primary.strike || primary.code || primary.highlight)
                            && !next.text.is_empty()
                        {
                            ui.label(layout_job_for(&next.text, primary));
                        }

                        match block.kind {
                            BlockKind::Image | BlockKind::File | BlockKind::Audio | BlockKind::Pdf | BlockKind::Video => {
                                changed |= attached_block(ui, app, &mut next);
                            }
                            BlockKind::LinkToPage | BlockKind::Breadcrumb => {
                                if let Some(doc) = app.active_doc() {
                                    changed |= page_navigation_block(ui, &mut next, &doc.notebook, idx, &mut local_target);
                                }
                            }
                            BlockKind::Numbered | BlockKind::Quote | BlockKind::Divider | BlockKind::Equation
                            | BlockKind::Bookmark | BlockKind::TableOfContents => {
                                changed |= extra_block(ui, &mut next, &blocks, i);
                            }
                            BlockKind::Task => {
                                ui.horizontal(|ui| {
                                    changed |= ui.checkbox(&mut next.checked, "").changed();
                                    changed |= ui.text_edit_singleline(&mut next.text).changed();
                                });
                            }
                            BlockKind::Toggle => {
                                ui.horizontal(|ui| {
                                    if ui.small_button(if next.checked { "▾" } else { "▸" }).clicked() { next.checked = !next.checked; changed = true; }
                                    changed |= ui.text_edit_singleline(&mut next.text).changed();
                                });
                                if next.checked { changed |= ui.text_edit_multiline(&mut next.detail).changed(); }
                            }
                            BlockKind::Columns => {
                                changed |= render_columns_block(ui, &mut next);
                            }
                            BlockKind::Heading => {
                                ui.horizontal(|ui| {
                                    let chev = if next.checked { "▸" } else { "▾" };
                                    if ui.add(egui::Button::new(RichText::new(chev).size(14.0).color(super::theme::text_muted())).frame(false)).on_hover_text("Toggle section").clicked() {
                                        next.checked = !next.checked;
                                        changed = true;
                                    }
                                    changed |= ui.add(egui::TextEdit::singleline(&mut next.text).font(egui::TextStyle::Heading)).changed();
                                });
                            }
                            BlockKind::Callout => {
                                egui::Frame::new().fill(fill_soft()).inner_margin(8).corner_radius(8).show(ui, |ui| {
                                    changed |= ui.text_edit_multiline(&mut next.text).changed();
                                });
                            }
                            BlockKind::Code => {
                                changed |= ui.add(egui::TextEdit::multiline(&mut next.text).code_editor()).changed();
                            }
                            BlockKind::Paragraph | BlockKind::Bullet => {
                                changed |= ui.text_edit_multiline(&mut next.text).changed();
                            }
                            BlockKind::Table => {
                                changed |= render_spreadsheet_table(ui, block.id, &mut next);
                            }
                            BlockKind::InlineDatabase => {
                                changed |= inline_database(ui, app, &mut next, &mut all_dbs, &mut db_mutated);
                            }
                        }
                        changed |= inline_slash_menu(ui, &mut next);

                        // Clickable [[wikilinks]] inside any block
                        let wikis = parse_wikilinks(&next.text);
                        if !wikis.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.weak("Links:");
                                for wl in wikis {
                                    if ui.link(format!("↗ {}", wl.display_text())).clicked() {
                                        nav_target = Some(wl.target);
                                    }
                                }
                            });
                        }

                        if changed {
                            sync_text_into_spans(&mut next);
                            edit = Some(Edit::Replace(i, next));
                        }
                        ui.separator();
                    });
                }
                if float_collapsed && float_hidden > 0 {
                    ui.label(RichText::new(format!("  ▸ {float_hidden} collapsed block(s)")).size(11.0).color(super::theme::text_muted()));
                }
            });

            if let Some(kind) = block_picker(ui, page_id) { edit = Some(Edit::Add(kind)); }
        });
    });
    app.blocks_open = open;

    if db_mutated && let Some(doc) = app.active_doc_mut() {
        doc.notebook.databases = all_dbs;
        doc.dirty = true;
        doc.notebook.touch();
    }

    if let Some(action) = edit {
        let mut sync_propagate: Option<(Uuid, PageBlock)> = None;
        let completed = if let Some(doc) = app.active_doc_mut() {
            doc.push_undo_snapshot(idx);
            let page = &mut doc.notebook.pages[idx];
            let done = match action {
                Edit::Add(kind) => { page.blocks.push(PageBlock::new(kind)); false }
                Edit::InsertAfter(i, kind) => {
                    page.blocks.insert((i + 1).min(page.blocks.len()), PageBlock::new(kind));
                    false
                }
                Edit::Replace(i, b) => {
                    if let Some(slot) = page.blocks.get_mut(i) {
                        let done = b.kind == BlockKind::Task && b.checked && !slot.checked;
                        if let Some(gid) = b.sync_group_id {
                            sync_propagate = Some((gid, b.clone()));
                        }
                        *slot = b;
                        done
                    } else {
                        false
                    }
                }
                Edit::DuplicateSynced(i) => {
                    if i < page.blocks.len() {
                        let gid = page.blocks[i].sync_group_id.unwrap_or_else(Uuid::new_v4);
                        page.blocks[i].sync_group_id = Some(gid);
                        let mut clone = page.blocks[i].clone();
                        clone.id = Uuid::new_v4();
                        clone.sync_group_id = Some(gid);
                        page.blocks.insert((i + 1).min(page.blocks.len()), clone);
                    }
                    false
                }
                Edit::Unsync(i) => {
                    if let Some(slot) = page.blocks.get_mut(i) {
                        slot.sync_group_id = None;
                    }
                    false
                }
                Edit::Remove(i) => {
                    if i < page.blocks.len() {
                        page.blocks.remove(i);
                    }
                    false
                }
                Edit::Move(i, j) => {
                    if i < page.blocks.len() && j < page.blocks.len() {
                        page.blocks.swap(i, j);
                    }
                    false
                }
                Edit::MoveTo(from, to) => {
                    if from < page.blocks.len() && to < page.blocks.len() && from != to {
                        let item = page.blocks.remove(from);
                        page.blocks.insert(to, item);
                    }
                    false
                }
            };
            page.bump_dirty();
            doc.dirty = true;
            done
        } else { false };

        if let Some((gid, template)) = sync_propagate {
            for d in &mut app.open_docs {
                for p in &mut d.notebook.pages {
                    let mut touched = false;
                    for blk in &mut p.blocks {
                        if blk.sync_group_id == Some(gid) && blk.id != template.id {
                            blk.text = template.text.clone();
                            blk.detail = template.detail.clone();
                            blk.checked = template.checked;
                            blk.rows = template.rows.clone();
                            blk.spans = template.spans.clone();
                            touched = true;
                        }
                    }
                    if touched {
                        p.bump_dirty();
                        d.dirty = true;
                    }
                }
            }
        }
        if completed {
            app.notify("Task complete");
        }
    }

    if let Some(target) = local_target
        && let Some(doc) = app.active_doc_mut()
    {
        doc.go_to_page(target);
    }
    if let Some(target) = nav_target {
        if let Some(nb_meta) = app.library.notebooks.iter().find(|n| !n.trashed && n.title.eq_ignore_ascii_case(&target)) {
            let id = nb_meta.id;
            app.open_notebook_by_id(id, None);
        } else {
            app.notify(format!("Unresolved link [[{target}]]"));
        }
    }
}

fn block_picker(ui: &mut egui::Ui, page: Uuid) -> Option<BlockKind> {
    let field = ui.id().with(("block_search", page));
    let popup = field.with("popup");
    let cursor = field.with("selection");
    let mut query = ui.data(|data| data.get_temp::<String>(field)).unwrap_or_default();
    let active = ui.memory(|memory| memory.has_focus(field) && memory.is_popup_open(popup));
    let step = if active {
        ui.input_mut(|input| {
            let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
            let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
            (down as i32) - (up as i32)
        })
    } else { 0 };
    let response = ui.add(egui::TextEdit::singleline(&mut query)
        .id(field).hint_text("/  Find a block").desired_width(ui.available_width().min(304.0)));
    let enter = active && ui.input(|input| input.key_pressed(egui::Key::Enter));
    if response.has_focus() && (response.changed() || response.gained_focus()) {
        ui.memory_mut(|memory| memory.open_popup(popup));
    }
    let groups: [(&str, &[BlockKind]); 3] = [
        ("Writing", &[BlockKind::Paragraph, BlockKind::Heading, BlockKind::Bullet, BlockKind::Numbered,
            BlockKind::Task, BlockKind::Quote, BlockKind::Callout, BlockKind::Code, BlockKind::Equation]),
        ("Media", &[BlockKind::Image, BlockKind::File, BlockKind::Audio, BlockKind::Video, BlockKind::Pdf, BlockKind::Bookmark]),
        ("Page structure", &[BlockKind::Toggle, BlockKind::Columns, BlockKind::Table, BlockKind::InlineDatabase,
            BlockKind::Divider, BlockKind::TableOfContents, BlockKind::LinkToPage, BlockKind::Breadcrumb]),
    ];
    let needle = query.trim_start_matches('/').trim().to_lowercase();
    let mut entries = Vec::new();
    for (group, kinds) in groups {
        entries.extend(kinds.iter().copied().filter_map(|kind| {
            let (label, hint) = match kind {
                BlockKind::Paragraph => ("Text", ""),
                BlockKind::Heading => ("Heading", "#"),
                BlockKind::Bullet => ("Bulleted list", "-"),
                BlockKind::Numbered => ("Numbered list", "1."),
                BlockKind::Task => ("To-do", "[ ]"),
                BlockKind::Quote => ("Quote", ">"),
                BlockKind::Code => ("Code", "```"),
                _ => (kind.label(), ""),
            };
            (label.to_lowercase().contains(&needle) || kind.label().to_lowercase().contains(&needle))
                .then_some((group, kind, label, hint))
        }));
    }
    let previous = if response.changed() { 0 } else { ui.data(|data| data.get_temp::<usize>(cursor)).unwrap_or(0) };
    let index = (previous as i32 + step).clamp(0, entries.len().saturating_sub(1) as i32) as usize;
    let mut selection = enter.then(|| entries.get(index).map(|entry| entry.1)).flatten();
    egui::popup::popup_below_widget(ui, popup, &response, egui::popup::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        egui::ScrollArea::vertical().max_height(304.0).show(ui, |ui| {
            let mut last = None;
            for (row, &(group, kind, label, hint)) in entries.iter().enumerate() {
                if last != Some(group) {
                    ui.add_space(4.0);
                    ui.weak(group);
                    last = Some(group);
                }
                ui.horizontal(|ui| {
                    let picked = super::widgets::tab(ui, label, index == row);
                    if picked.clicked() { selection = Some(kind); }
                    if step != 0 && index == row { picked.scroll_to_me(None); }
                    if !hint.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(hint).monospace().color(super::theme::text_muted()));
                        });
                    }
                });
            }
            if entries.is_empty() { ui.weak("No matching blocks"); }
        });
    });
    if selection.is_some() {
        ui.memory_mut(|memory| memory.close_popup());
        query.clear();
    }
    ui.data_mut(|data| {
        data.insert_temp(field, query);
        data.insert_temp(cursor, if selection.is_some() { 0 } else { index });
    });
    selection
}

fn inline_database(
    ui: &mut egui::Ui,
    app: &mut NoteSysApp,
    block: &mut PageBlock,
    local: &mut Vec<DatabaseSchema>,
    local_changed: &mut bool,
) -> bool {
    use crate::model::document::LinkedDatabase;

    let original = block.linked_database.clone();
    let mut change = false;
    let workspace = &app.library.active_workspace;
    ui.menu_button("Database source", |ui| {
        for database in local.iter() {
            if ui.selectable_label(block.linked_database.is_none() && block.database_id == Some(database.id), &database.title).clicked() {
                block.linked_database = None;
                block.database_id = Some(database.id);
                change = true;
                ui.close_menu();
            }
        }
        for (index, document) in app.open_docs.iter().enumerate() {
            let note = &document.notebook;
            if index == app.active_tab || &note.workspace != workspace || note.trashed || note.databases.is_empty() {
                continue;
            }
            if app.library.notebooks.iter().any(|metadata| metadata.id == note.id && (metadata.locked || metadata.trashed)) {
                continue;
            }
            ui.menu_button(&note.title, |ui| {
                for database in &note.databases {
                    if ui.button(&database.title).clicked() {
                        let views = database.views.get(database.active_view).cloned().into_iter().collect();
                        block.linked_database = Some(LinkedDatabase { notebook_id: note.id, database_id: database.id, views, active_view: 0 });
                        change = true;
                        ui.close_menu();
                    }
                }
            });
        }
    });

    if let Some(link) = &mut block.linked_database {
        let index = app.open_docs.iter().position(|document| {
            document.notebook.id == link.notebook_id && document.notebook.workspace == *workspace && !document.notebook.trashed
        });
        let available = app.library.notebooks.iter().any(|metadata| {
            metadata.id == link.notebook_id && !metadata.locked && !metadata.trashed && metadata.workspace == *workspace
        });
        if !available {
            ui.weak("The source notebook is locked, removed, or in another workspace.");
            return change;
        }
        let Some(index) = index else {
            if ui.button("Load source notebook").clicked() {
                let active = app.active_tab;
                let screen = app.screen;
                app.open_notebook_by_id(link.notebook_id, None);
                app.active_tab = active;
                app.screen = screen;
            }
            return change;
        };
        let Some(source) = app.open_docs[index].notebook.databases.iter().position(|database| database.id == link.database_id) else {
            ui.weak("The source database could not be found.");
            return change;
        };
        let notebook = &mut app.open_docs[index];
        let all = &notebook.notebook.databases;
        let mut database = all[source].clone();
        let source_views = std::mem::replace(&mut database.views, link.views.clone());
        let source_active = std::mem::replace(&mut database.active_view, link.active_view);
        if super::database::show_database_widget(ui, &mut database, all, &mut app.database_ui, true) {
            link.views = std::mem::replace(&mut database.views, source_views);
            link.active_view = std::mem::replace(&mut database.active_view, source_active);
            // Database contents live at the source. This block owns the presentation only.
            if all[source] != database {
                notebook.notebook.databases[source] = database;
                notebook.notebook.touch();
                notebook.dirty = true;
            }
        }
        return change || block.linked_database != original;
    }

    if local.is_empty() && block.database_id.is_none() {
        local.push(crate::engine::knowledge_files::blank_database("Page database"));
        *local_changed = true;
    }
    let id = block.database_id.or_else(|| local.first().map(|database| database.id));
    if block.database_id != id {
        block.database_id = id;
        change = true;
    }
    if let Some(index) = local.iter().position(|database| Some(database.id) == id) {
        let mut database = local[index].clone();
        if super::database::show_database_widget(ui, &mut database, local, &mut app.database_ui, true) {
            local[index] = database;
            *local_changed = true;
        }
    } else {
        ui.weak("Choose a database source.");
    }
    change
}

fn attached_block(ui: &mut egui::Ui, app: &mut NoteSysApp, block: &mut PageBlock) -> bool {
    use std::io::{Cursor, Read};

    let mut changed = false;
    let mut message = None;
    let image = block.kind == BlockKind::Image;
    let audio = block.kind == BlockKind::Audio;
    let pdf = block.kind == BlockKind::Pdf;
    let video = block.kind == BlockKind::Video;
    if ui.button(if block.detail.is_empty() { "Choose local file…" } else { "Replace file…" }).clicked() {
        let mut picker = rfd::FileDialog::new();
        if image { picker = picker.add_filter("Images", &["png", "jpg", "jpeg", "tiff"]); }
        if audio { picker = picker.add_filter("WAV audio", &["wav"]); }
        if pdf { picker = picker.add_filter("PDF", &["pdf"]); }
        if video { picker = picker.add_filter("Video", &["mp4", "mov", "mkv", "webm", "avi"]); }
        if let Some(path) = picker.pick_file() {
            let result = (|| {
                let file = std::fs::File::open(&path).map_err(|error| error.to_string())?;
                let mut bytes = Vec::new();
                file.take(32 * 1024 * 1024 + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
                if bytes.len() > 32 * 1024 * 1024 { return Err("Attachments can be up to 32 MB.".into()); }
                if image { preview_image(&bytes)?; }
                if audio { hound::WavReader::new(Cursor::new(&bytes)).map_err(|error| error.to_string())?; }
                if pdf { hayro::hayro_syntax::Pdf::new(std::sync::Arc::new(bytes.clone())).map_err(|error| format!("Invalid PDF: {error:?}"))?; }
                let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("Attachment");
                let key = format!("block-{}-{}", block.id, Uuid::new_v4());
                let doc = app.active_doc_mut().ok_or("Open a notebook first.")?;
                doc.assets.files.insert(key.clone(), bytes);
                block.detail = key;
                block.text = name.to_owned();
                Ok::<_, String>(())
            })();
            match result { Ok(()) => changed = true, Err(error) => message = Some(error) }
        }
    }
    if !block.detail.is_empty() {
        changed |= ui.add(egui::TextEdit::singleline(&mut block.text).hint_text("Display name")).changed();
        let existing = app.active_doc().and_then(|doc| doc.assets.files.get_arc(&block.detail)).cloned();
        if let Some(bytes) = existing {
            let export = ui.button("Save a copy…").clicked();
            if export {
                let name = std::path::Path::new(&block.text).file_name().and_then(|name| name.to_str())
                    .filter(|name| !name.is_empty()).unwrap_or("Attachment");
                if let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file()
                    && let Err(error) = crate::model::archive::write_file_atomically(&path, &bytes)
                {
                    message = Some(error);
                }
            }
            if video { app.attachment_video.show(ui, block.id, &bytes); }
            if audio {
                if app.audio.playing_clip_id() == Some(block.id) {
                    if ui.button("Stop").clicked() { app.audio.stop_playback(); }
                } else if ui.button("Play audio").clicked()
                    && let Err(error) = app.audio.play_wav_bytes(block.id, &bytes, 0)
                {
                    message = Some(error);
                }
            }
            if image || pdf {
                let id = egui::Id::new(("attachment_preview", &block.detail));
                // Cache failures as `None` too: a corrupt PDF/image must not be re-parsed every frame.
                let texture = ui.data(|data| data.get_temp::<Option<egui::TextureHandle>>(id)).unwrap_or_else(|| {
                    let texture = (if pdf { first_pdf_page(&bytes) } else { preview_image(&bytes).ok() }).and_then(|pixels| {
                        let size = [pixels.width() as usize, pixels.height() as usize];
                        let ci = crate::engine::pdf_view::safe_color_image_rgba(size, pixels.as_raw())?;
                        crate::engine::pdf_view::safe_load_texture(ui.ctx(), "Note image", ci, egui::TextureOptions::LINEAR)
                    });
                    ui.data_mut(|data| data.insert_temp(id, texture.clone()));
                    texture
                });
                if let Some(texture) = texture {
                    let size = texture.size_vec2();
                    let scale = (ui.available_width() / size.x).min(340.0 / size.y).min(1.0);
                    if scale > 0.0 { ui.image((texture.id(), size * scale)); }
                }
            }
        } else {
            ui.weak("Attachment data is unavailable in this notebook.");
        }
    }
    if let Some(error) = message { app.notify(error); }
    fn preview_image(bytes: &[u8]) -> Result<image::RgbaImage, String> {
        let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().map_err(|error| error.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        Ok(reader.decode().map_err(|error| error.to_string())?.thumbnail(1024, 1024).into_rgba8())
    }
    fn first_pdf_page(bytes: &[u8]) -> Option<image::RgbaImage> {
        let pdf = hayro::hayro_syntax::Pdf::new(std::sync::Arc::new(bytes.to_vec())).ok()?;
        let page = pdf.pages().first()?;
        let (width, height) = page.render_dimensions();
        let (scale, _, _) = crate::engine::pdf_io::plan_pdf_render_scale(width, height, 760)?;
        let settings = hayro::RenderSettings { x_scale: scale, y_scale: scale,
            bg_color: hayro::vello_cpu::color::palette::css::WHITE, ..Default::default() };
        let bitmap = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            hayro::render(page, &hayro::RenderCache::new(), &Default::default(), &settings)
        }))
        .ok()?;
        let mut pixels = Vec::with_capacity(bitmap.width() as usize * bitmap.height() as usize * 4);
        for px in bitmap.data_as_u8_slice().chunks_exact(4) { pixels.extend_from_slice(&[px[0], px[1], px[2], 255]); }
        image::RgbaImage::from_raw(bitmap.width() as u32, bitmap.height() as u32, pixels)
    }
    changed
}

fn page_navigation_block(
    ui: &mut egui::Ui,
    block: &mut PageBlock,
    notebook: &crate::model::document::Notebook,
    active: usize,
    destination: &mut Option<usize>,
) -> bool {
    let label = |index: usize| {
        notebook.pages[index].blocks.iter()
            .find(|block| block.kind == BlockKind::Heading && !block.text.trim().is_empty())
            .map_or_else(|| format!("Page {}", index + 1), |block| block.text.trim().to_owned())
    };
    if block.kind == BlockKind::Breadcrumb {
        let mut path = vec![active];
        let mut parent = notebook.pages[active].parent_page_id;
        while let Some(id) = parent {
            let Some(index) = notebook.pages.iter().position(|page| page.id == id) else { break; };
            if path.contains(&index) { break; }
            path.push(index);
            parent = notebook.pages[index].parent_page_id;
        }
        ui.horizontal_wrapped(|ui| {
            ui.weak(&notebook.title);
            for index in path.into_iter().rev() {
                ui.weak("›");
                if index == active { ui.label(label(index)); }
                else if ui.link(label(index)).clicked() { *destination = Some(index); }
            }
        });
        return false;
    }
    let target = Uuid::parse_str(&block.detail).ok()
        .and_then(|id| notebook.pages.iter().position(|page| page.id == id));
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        if let Some(index) = target
            && ui.link(label(index)).clicked()
        { *destination = Some(index); }
        ui.menu_button(if target.is_some() { "Change page…" } else { "Choose page…" }, |ui| {
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                for (index, page) in notebook.pages.iter().enumerate().filter(|(index, _)| *index != active) {
                    let title = label(index);
                    if ui.selectable_label(target == Some(index), &title).clicked() {
                        block.detail = page.id.to_string();
                        block.text = title;
                        changed = true;
                        ui.close_menu();
                    }
                }
            });
        });
    });
    changed
}

fn extra_block(ui: &mut egui::Ui, block: &mut PageBlock, blocks: &[PageBlock], index: usize) -> bool {
    match block.kind {
        BlockKind::Divider => { ui.separator(); false }
        BlockKind::Numbered => {
            let number = blocks[..index].iter().rev().take_while(|block| block.kind == BlockKind::Numbered).count() + 1;
            ui.horizontal(|ui| {
                ui.label(format!("{number}."));
                ui.text_edit_singleline(&mut block.text).changed()
            }).inner
        }
        BlockKind::Quote => ui.horizontal(|ui| {
            ui.label(RichText::new("❝").color(accent_color()));
            ui.text_edit_multiline(&mut block.text).changed()
        }).inner,
        BlockKind::Bookmark => {
            let mut changed = ui.add(egui::TextEdit::singleline(&mut block.text).hint_text("Bookmark title")).changed();
            changed |= ui.add(egui::TextEdit::singleline(&mut block.detail).hint_text("https://…")).changed();
            if let Ok(url) = url::Url::parse(&block.detail)
                && matches!(url.scheme(), "https" | "http")
                && ui.link(if block.text.is_empty() { url.as_str() } else { &block.text }).clicked()
            {
                let _ = super::cloud_page::safe_open_url(ui.ctx(), url.as_str());
            }
            changed
        }
        BlockKind::Equation => {
            // TeXpile-style click-to-edit NSM math card: renders clean LaTeX at rest, edits inline on click.
            let edit_id = egui::Id::new(("kb_eq_editing", block.id));
            let mut editing = ui.data(|d| d.get_temp::<bool>(edit_id)).unwrap_or(block.text.trim().is_empty());
            let mut changed = false;

            let card_resp = egui::Frame::new()
                .fill(fill_soft())
                .stroke(egui::Stroke::new(1.0_f32, if editing { accent_color() } else { border_subtle() }))
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_min_width((ui.available_width() - 8.0).max(160.0));
                    if !block.text.trim().is_empty() && block.text.len() <= 2048 {
                        let color = text_primary();
                        let key = egui::Id::new(("block_equation", block.id, &block.text, color));
                        let latest = egui::Id::new(("block_equation_current", block.id));
                        let texture = if let Some(result) = ui.data(|data| data.get_temp::<Option<egui::TextureHandle>>(key)) {
                            result
                        } else {
                            let rgba = crate::model::ink::RgbaColor::rgb(color.r(), color.g(), color.b());
                            let result = crate::engine::latex_svg::rasterize_latex_to_png(&block.text, rgba, 1.0).ok()
                                .and_then(|(png, _, _)| image::load_from_memory(&png).ok())
                                .and_then(|image| {
                                    let image = image.into_rgba8();
                                    let ci = crate::engine::pdf_view::safe_color_image_rgba(
                                        [image.width() as usize, image.height() as usize],
                                        image.as_raw(),
                                    )?;
                                    crate::engine::pdf_view::safe_load_texture(ui.ctx(), "equation", ci, egui::TextureOptions::LINEAR)
                                });
                            ui.data_mut(|data| {
                                if let Some(old) = data.get_temp::<egui::Id>(latest) { data.remove::<Option<egui::TextureHandle>>(old); }
                                data.insert_temp(latest, key);
                                data.insert_temp(key, result.clone());
                            });
                            result
                        };
                        ui.vertical_centered(|ui| {
                            if let Some(texture) = texture {
                                let size = texture.size_vec2();
                                let max_w = (ui.available_width() - 16.0).max(40.0);
                                ui.image((texture.id(), size * (max_w / size.x.max(1.0)).min(1.0)));
                            } else {
                                ui.label(RichText::new(&block.text).monospace().color(text_secondary()));
                            }
                        });
                    }
                    if editing {
                        if !block.text.trim().is_empty() {
                            ui.add_space(8.0);
                        }
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("TeX").size(10.5).strong().color(accent_color()));
                            let te = ui.add(
                                egui::TextEdit::singleline(&mut block.text)
                                    .id(edit_id.with("te"))
                                    .hint_text("Enter LaTeX (e.g. \\frac{1}{2} a t^2)")
                                    .font(egui::TextStyle::Monospace)
                                    .desired_width((ui.available_width() - 64.0).max(120.0)),
                            );
                            if ui.data(|d| d.get_temp::<bool>(edit_id.with("focus"))).unwrap_or(false) {
                                te.request_focus();
                                ui.data_mut(|d| d.remove::<bool>(edit_id.with("focus")));
                            }
                            changed |= te.changed();
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) || (te.lost_focus() && !block.text.trim().is_empty()) {
                                editing = false;
                            }
                        });
                    }
                })
                .response;

            if !editing && card_resp.interact(egui::Sense::click()).on_hover_text("Click to edit LaTeX").clicked() {
                editing = true;
                ui.data_mut(|d| d.insert_temp(edit_id.with("focus"), true));
            }
            ui.data_mut(|d| d.insert_temp(edit_id, editing));
            changed
        }
        BlockKind::TableOfContents => {
            let mut any = false;
            for heading in blocks.iter().filter(|block| block.kind == BlockKind::Heading && !block.text.trim().is_empty()) {
                any = true;
                if ui.link(&heading.text).clicked() {
                    ui.data_mut(|data| data.insert_temp(egui::Id::new("block_outline_jump"), heading.id));
                    ui.ctx().request_repaint();
                }
            }
            if !any { ui.weak("Add headings on this page."); }
            false
        }
        _ => false,
    }
}

fn set_primary_style(blk: &mut PageBlock, f: impl FnOnce(&mut RichSpan)) {
    if blk.spans.is_empty() {
        blk.spans.push(RichSpan { text: blk.text.clone(), ..Default::default() });
    }
    f(&mut blk.spans[0]);
}

fn sync_text_into_spans(blk: &mut PageBlock) {
    if let Some(first) = blk.spans.first_mut() {
        first.text = blk.text.clone();
    }
}

fn layout_job_for(text: &str, style: &RichSpan) -> LayoutJob {
    let mut job = LayoutJob::default();
    let family = if style.code { FontFamily::Monospace } else { FontFamily::Proportional };
    let fmt = TextFormat {
        font_id: FontId::new(13.5, family),
        color: text_primary(),
        italics: style.italic,
        underline: if style.underline { egui::Stroke::new(1.0_f32, text_primary()) } else { egui::Stroke::NONE },
        strikethrough: if style.strike { egui::Stroke::new(1.0_f32, text_primary()) } else { egui::Stroke::NONE },
        background: if style.highlight { Color32::from_rgba_unmultiplied(accent_color().r(), accent_color().g(), accent_color().b(), 52) } else { Color32::TRANSPARENT },
        ..Default::default()
    };
    job.append(text, 0.0, fmt);
    job
}

#[derive(Clone)]
struct EmbeddedBlockSnapshot {
    page_id: Uuid,
    revision: u64,
    blocks: std::sync::Arc<Vec<PageBlock>>,
}

#[derive(Default)]
struct BlockHeights {
    page_id: Uuid,
    width: f32,
    rows: rustc_hash::FxHashMap<Uuid, f32>,
}

fn estimated_height(block: &PageBlock) -> f32 {
    match block.kind {
        BlockKind::Heading => 61.0,
        BlockKind::InlineDatabase => 370.0,
        BlockKind::Image | BlockKind::Video | BlockKind::Pdf => 180.0,
        BlockKind::Table => 68.0 + 27.0 * block.rows.len() as f32,
        BlockKind::Code => 70.0 + 17.0 * block.text.lines().count() as f32,
        _ => 52.0,
    }
}

/// Render Page Blocks directly inside the unified NoteSys Knowledge sheet.
pub fn show_embedded(ui: &mut egui::Ui, app: &mut NoteSysApp) {
    let Some(doc) = app.active_doc() else {
        ui.label("Open a notebook in the workspace to edit structured page blocks.");
        return;
    };
    let idx = doc.active_page;
    let Some(page) = doc.notebook.pages.get(idx) else { return };
    let page_id = page.id;
    let snapshot_key = ui.id().with("embedded_blocks");
    let revision = doc.notebook.revision;
    let snapshot = ui.data(|data| data.get_temp::<EmbeddedBlockSnapshot>(snapshot_key));
    let blocks = if let Some(hit) = snapshot.filter(|hit| hit.page_id == page_id && hit.revision == revision) {
        hit.blocks
    } else {
        let blocks = std::sync::Arc::new(page.blocks.clone());
        ui.data_mut(|data| data.insert_temp(snapshot_key, EmbeddedBlockSnapshot { page_id, revision, blocks: blocks.clone() }));
        blocks
    };
    let mut all_dbs = None;

    let mut edit = None;
    let mut nav_target: Option<String> = None;
    let mut local_target = None;
    let mut db_mutated = false;
    let read_only = app.tools.read_only;

    ui.add_enabled_ui(!read_only, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Blocks").size(12.0).strong().color(super::theme::text_muted()));
            if ui.small_button("Audit Transclusions").on_hover_text("Check ((block-uuid)) live transclusions for broken or cyclic links").clicked()
                && let Some(nb) = app.active_doc().map(|d| &d.notebook)
            {
                let report = crate::engine::provenance::audit_notebook_transclusions(nb);
                let msg = if report.missing_targets.is_empty() && report.cyclic_blocks.is_empty() {
                    format!("Checked {} transcluded block(s): all healthy", report.checked_blocks)
                } else {
                    format!(
                        "Transclusion audit: {} missing, {} cyclic",
                        report.missing_targets.len(),
                        report.cyclic_blocks.len()
                    )
                };
                app.notify(msg);
            }
            ui.menu_button("Layout preset…", |ui| {
                for preset in notesys_design_system::layouts::LayoutPreset::ALL {
                    if ui.button(preset.label()).clicked()
                        && let Some(doc) = app.active_doc_mut()
                    {
                        doc.push_undo_snapshot(idx);
                        let page = &mut doc.notebook.pages[idx];
                        let mut h = PageBlock::new(BlockKind::Heading);
                        h.text = preset.label().to_owned();
                        page.blocks.push(h);
                        match preset {
                            notesys_design_system::layouts::LayoutPreset::TwoColumn
                            | notesys_design_system::layouts::LayoutPreset::QuestionAnswer
                            | notesys_design_system::layouts::LayoutPreset::ImageWithExplanation => {
                                let mut cols = PageBlock::new(BlockKind::Columns);
                                cols.text = "Left column".into();
                                cols.detail = "Right column".into();
                                page.blocks.push(cols);
                            }
                            notesys_design_system::layouts::LayoutPreset::ComparisonTable
                            | notesys_design_system::layouts::LayoutPreset::StatisticalOverview => {
                                let mut tbl = PageBlock::new(BlockKind::Table);
                                tbl.rows = vec![
                                    vec!["Metric / Criteria".into(), "Option A".into(), "Option B".into()],
                                    vec!["".into(), "".into(), "".into()],
                                ];
                                page.blocks.push(tbl);
                            }
                            notesys_design_system::layouts::LayoutPreset::AcademicRevisionSheet => {
                                let mut cols = PageBlock::new(BlockKind::Columns);
                                cols.text = "Cues & Questions".into();
                                cols.detail = "Detailed Notes".into();
                                page.blocks.push(cols);
                                let mut summary = PageBlock::new(BlockKind::Callout);
                                summary.text = "Summary".into();
                                page.blocks.push(summary);
                            }
                            notesys_design_system::layouts::LayoutPreset::SectionDivider => {
                                page.blocks.push(PageBlock::new(BlockKind::Divider));
                            }
                            _ => {
                                let mut body = PageBlock::new(BlockKind::Paragraph);
                                body.text = String::new();
                                page.blocks.push(body);
                            }
                        }
                        doc.dirty = true;
                        doc.notebook.touch();
                        app.notify(format!("Inserted {} layout blocks", preset.label()));
                        ui.close_menu();
                    }
                }
            });
        });
        if idx > 0 { ui.weak(format!("Page {}", idx + 1)); }
        let height_key = ui.id().with("embedded_block_heights");
        let mut heights = ui.data_mut(|data| data.remove_temp::<std::sync::Arc<BlockHeights>>(height_key))
            .and_then(|value| std::sync::Arc::into_inner(value)).unwrap_or_default();
        let width = ui.available_width();
        if heights.page_id != page_id || (width - heights.width).abs() > 1.0 {
            heights.page_id = page_id;
            heights.width = width;
            heights.rows.clear();
        }
        if heights.rows.len() > blocks.len() + 128 {
            heights.rows.clear();
        }
        let focus = ui.data(|data| data.get_temp::<Uuid>(egui::Id::new("block_outline_jump")));
        let estimated = |b: &PageBlock, heights: &BlockHeights| heights.rows.get(&b.id).copied().unwrap_or_else(|| estimated_height(b));
        let blocks_max_h = (ui.available_height() - 108.0).clamp(280.0, 960.0);
        let area = egui::ScrollArea::vertical().id_salt(("kb_blocks", page_id)).max_height(blocks_max_h);
        let area = if let Some(i) = focus.and_then(|id| blocks.iter().position(|row| row.id == id)) {
            area.vertical_scroll_offset(blocks[..i].iter().map(|b| estimated(b, &heights)).sum())
        } else { area };
        area.show_viewport(ui, |ui, viewport| {
            let start_y = ui.cursor().top();
            let y_min = viewport.top() - 100.0;
            let y_max = viewport.bottom() + 150.0;
            let spacing = ui.spacing().item_spacing.y;
            let mut skipped = 0.0_f32;
            let mut y = 0.0_f32;
            if blocks.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Empty block canvas — pick a block below or insert a Layout preset to start writing.")
                        .size(12.5)
                        .color(super::theme::text_muted()),
                );
                ui.add_space(6.0);
            }
            // If Outline jumped to a block inside a collapsed section, keep that section visible so the jump always lands.
            let focus_section_hdr = focus.and_then(|fid| {
                let pos = blocks.iter().position(|b| b.id == fid)?;
                blocks[..=pos].iter().rposition(|b| b.kind == BlockKind::Heading)
            });
            let mut section_collapsed = false;
            let mut collapsed_hidden_count = 0usize;
            for (i, block) in blocks.iter().enumerate() {
                if block.kind == BlockKind::Heading {
                    if section_collapsed && collapsed_hidden_count > 0 {
                        if skipped > 0.0 {
                            ui.add_space(skipped);
                            skipped = 0.0;
                        }
                        ui.label(
                            RichText::new(format!("  ▸ {collapsed_hidden_count} collapsed block(s)"))
                                .size(11.0)
                                .color(super::theme::text_muted()),
                        );
                    }
                    section_collapsed = block.checked && focus_section_hdr != Some(i);
                    collapsed_hidden_count = 0;
                } else if section_collapsed {
                    collapsed_hidden_count += 1;
                    continue;
                }
                let height = estimated(block, &heights);
                if (y + height < y_min || y > y_max) && focus != Some(block.id) {
                    skipped += height;
                    y += height;
                    continue;
                }
                if skipped > 0.0 {
                    ui.add_space(skipped);
                    skipped = 0.0;
                }
                let top = ui.cursor().top();
                ui.push_id(("kb_blk", page_id, block.id), |ui| {
                    let jump = egui::Id::new("block_outline_jump");
                    if ui.data(|data| data.get_temp::<Uuid>(jump)) == Some(block.id) {
                        ui.scroll_to_cursor(Some(egui::Align::TOP));
                        ui.data_mut(|data| data.remove::<Uuid>(jump));
                    }
                    let mut next = block.clone();
                    let mut changed = false;

                    // Zero-jitter Notion/AppFlowy block row: fixed 46px left gutter slot + block body.
                    // Hovering reveals `⋮⋮ + ⋯` inside the reserved left slot with 0.0 px vertical shift.
                    let row_rect_id = egui::Id::new(("kb_blk_rect", page_id, block.id));
                    let prev_row_rect = ui.data(|d| d.get_temp::<egui::Rect>(row_rect_id));
                    let dragging_any = egui::DragAndDrop::has_payload_of_type::<usize>(ui.ctx());
                    let menu_open_any = ui.ctx().memory(|m| m.any_popup_open());
                    let row_hovered = prev_row_rect.is_some_and(|r| ui.rect_contains_pointer(r.expand(6.0)));
                    let show_gutter = row_hovered || dragging_any || menu_open_any || block.sync_group_id.is_some();

                    let body_w = (ui.available_width() - 60.0).max(120.0);
                    let row_rect = ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.allocate_ui_with_layout(
                            egui::Vec2::new(54.0, 22.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if show_gutter {
                                    let drag = ui.add(egui::Label::new(RichText::new("⋮⋮").size(12.0).color(super::theme::text_muted())).sense(egui::Sense::drag())).on_hover_text("Drag to reorder block");
                                    drag.dnd_set_drag_payload(i);
                                    if dragging_any && drag.hovered() {
                                        ui.painter().hline(drag.rect.x_range(), drag.rect.top(), egui::Stroke::new(2.0_f32, accent_color()));
                                    }
                                    if let Some(from) = drag.dnd_release_payload::<usize>() && *from != i {
                                        edit = Some(Edit::MoveTo(*from, i));
                                    }
                                    if ui.add(egui::Button::new(RichText::new("+").size(12.0).color(super::theme::text_muted())).frame(false)).on_hover_text("Insert block below").clicked() {
                                        edit = Some(Edit::InsertAfter(i, BlockKind::Paragraph));
                                    }
                                    ui.menu_button(RichText::new("⋯").size(12.0).color(super::theme::text_muted()), |ui| {
                                        ui.strong(block.kind.label());
                                        if !matches!(block.kind, BlockKind::Table | BlockKind::InlineDatabase) {
                                            let span = next.spans.first().cloned().unwrap_or_default();
                                            for (label, active, toggle) in [
                                                ("Bold", span.bold, (|s: &mut RichSpan| s.bold = !s.bold) as fn(&mut RichSpan)),
                                                ("Italic", span.italic, |s: &mut RichSpan| s.italic = !s.italic),
                                                ("Underline", span.underline, |s: &mut RichSpan| s.underline = !s.underline),
                                                ("Strikethrough", span.strike, |s: &mut RichSpan| s.strike = !s.strike),
                                                ("Inline code", span.code, |s: &mut RichSpan| s.code = !s.code),
                                                ("Highlight", span.highlight, |s: &mut RichSpan| s.highlight = !s.highlight),
                                            ] {
                                                if ui.selectable_label(active, label).clicked() {
                                                    set_primary_style(&mut next, toggle);
                                                    changed = true;
                                                    ui.close_menu();
                                                }
                                            }
                                        }
                                        if i > 0 && ui.button("Move up").clicked() {
                                            edit = Some(Edit::Move(i, i - 1));
                                            ui.close_menu();
                                        }
                                        if i + 1 < blocks.len() && ui.button("Move down").clicked() {
                                            edit = Some(Edit::Move(i, i + 1));
                                            ui.close_menu();
                                        }
                                        if ui.button("Copy as synced block").clicked() {
                                            edit = Some(Edit::DuplicateSynced(i));
                                            ui.close_menu();
                                        }
                                        if block.sync_group_id.is_some() && ui.button("Unsync").clicked() {
                                            edit = Some(Edit::Unsync(i));
                                            ui.close_menu();
                                        }
                                        if ui.button("Remove block").clicked() {
                                            edit = Some(Edit::Remove(i));
                                            ui.close_menu();
                                        }
                                    });
                                } else {
                                    ui.allocate_exact_size(egui::Vec2::new(52.0, 20.0), egui::Sense::hover());
                                }
                            },
                        );

                        ui.vertical(|ui| {
                            ui.set_width(body_w);
                            if block.sync_group_id.is_some() {
                                ui.label(RichText::new("Synced block").size(10.5).strong().color(accent_color()));
                            }
                    match next.kind {
                            BlockKind::Image | BlockKind::File | BlockKind::Audio | BlockKind::Pdf | BlockKind::Video => {
                                changed |= attached_block(ui, app, &mut next);
                            }
                            BlockKind::LinkToPage | BlockKind::Breadcrumb => {
                                if let Some(doc) = app.active_doc() {
                                    changed |= page_navigation_block(ui, &mut next, &doc.notebook, idx, &mut local_target);
                                }
                            }
                            BlockKind::Numbered | BlockKind::Quote | BlockKind::Divider | BlockKind::Equation
                            | BlockKind::Bookmark | BlockKind::TableOfContents => {
                                changed |= extra_block(ui, &mut next, &blocks, i);
                            }
                        BlockKind::Task => {
                            ui.horizontal(|ui| {
                                changed |= ui.checkbox(&mut next.checked, "").changed();
                                changed |= ui.text_edit_singleline(&mut next.text).changed();
                            });
                            sync_text_into_spans(&mut next);
                        }
                        BlockKind::Toggle => {
                            changed |= ui.text_edit_singleline(&mut next.text).changed();
                            sync_text_into_spans(&mut next);
                            egui::CollapsingHeader::new("Details").id_salt(("kb_t", block.id)).show(ui, |ui| {
                                changed |= ui.text_edit_multiline(&mut next.detail).changed();
                            });
                        }
                        BlockKind::Columns => {
                            changed |= render_columns_block(ui, &mut next);
                            sync_text_into_spans(&mut next);
                        }
                        BlockKind::Code => {
                            // massCode-style NSM Code Snippet block (language badge, line count, 1-click Copy)
                            let cur_lang = if next.detail.trim().is_empty() { "Rust" } else { next.detail.trim() }.to_owned();
                            let line_cnt = next.text.lines().count().max(1);
                            egui::Frame::new()
                                .fill(fill_soft())
                                .stroke(egui::Stroke::new(1.0_f32, border_subtle()))
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        egui::ComboBox::from_id_salt(("kb_code_lang", block.id))
                                            .selected_text(RichText::new(&cur_lang).size(11.0).strong().color(accent_color()))
                                            .width(92.0)
                                            .show_ui(ui, |ui| {
                                                for &lang in &super::knowledge_snippets::SNIPPET_LANGUAGES {
                                                    if ui.selectable_label(cur_lang.eq_ignore_ascii_case(lang), lang).clicked() {
                                                        next.detail = lang.to_owned();
                                                        changed = true;
                                                    }
                                                }
                                            });
                                        ui.label(RichText::new(format!("{line_cnt} lines")).size(10.5).color(super::theme::text_muted()));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let _ = super::nsm::copy_button(ui, egui::Id::new(("kb_code_cp", block.id)), &next.text, "Copy");
                                        });
                                    });
                                    ui.separator();
                                    changed |= ui
                                        .add(
                                            egui::TextEdit::multiline(&mut next.text)
                                                .code_editor()
                                                .frame(false)
                                                .desired_width(f32::INFINITY)
                                                .desired_rows(line_cnt.clamp(3, 18)),
                                        )
                                        .changed();
                                });
                            sync_text_into_spans(&mut next);
                        }
                        BlockKind::Table => {
                            changed |= render_spreadsheet_table(ui, block.id, &mut next);
                        }
                        BlockKind::InlineDatabase => {
                            let databases = all_dbs.get_or_insert_with(|| app.active_doc().map(|doc| doc.notebook.databases.clone()).unwrap_or_default());
                            changed |= inline_database(ui, app, &mut next, databases, &mut db_mutated);
                        }
                        BlockKind::Heading | BlockKind::Callout | BlockKind::Bullet | BlockKind::Paragraph => {
                            let span = next.spans.first().cloned().unwrap_or_default();
                            let heading = next.kind == BlockKind::Heading;
                            let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
                                let mut job = layout_job_for(text, &span);
                                if heading {
                                    for section in &mut job.sections {
                                        section.format.font_id = egui::FontId::new(24.0, super::theme::semibold_family());
                                    }
                                }
                                job.wrap.max_width = wrap_width;
                                ui.fonts(|f| f.layout_job(job))
                            };
                            if heading {
                                ui.horizontal(|ui| {
                                    let chev = if next.checked { "▸" } else { "▾" };
                                    if ui
                                        .add(egui::Button::new(RichText::new(chev).size(15.0).color(super::theme::text_muted())).frame(false))
                                        .on_hover_text(if next.checked { "Expand section" } else { "Collapse section" })
                                        .clicked()
                                    {
                                        next.checked = !next.checked;
                                        changed = true;
                                    }
                                    let te = egui::TextEdit::multiline(&mut next.text)
                                        .desired_rows(1)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Toggle Heading")
                                        .frame(false)
                                        .layouter(&mut layouter);
                                    changed |= ui.add(te).changed();
                                });
                            } else if next.kind == BlockKind::Callout {
                                let inner = egui::Frame::new()
                                    .fill(fill_soft())
                                    .stroke(egui::Stroke::new(1.0_f32, border_subtle()))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::symmetric(12, 8))
                                    .show(ui, |ui| {
                                        let te = egui::TextEdit::multiline(&mut next.text)
                                            .desired_rows(1)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("Callout note…")
                                            .frame(false)
                                            .layouter(&mut layouter);
                                        changed |= ui.add(te).changed();
                                    });
                                let r = inner.response.rect;
                                ui.painter().line_segment(
                                    [egui::Pos2::new(r.left() + 2.0, r.top() + 6.0), egui::Pos2::new(r.left() + 2.0, r.bottom() - 6.0)],
                                    egui::Stroke::new(3.0_f32, accent_color()),
                                );
                            } else if next.kind == BlockKind::Bullet {
                                ui.horizontal_top(|ui| {
                                    ui.label(RichText::new("•").size(15.0).color(super::theme::text_muted()));
                                    let te = egui::TextEdit::multiline(&mut next.text)
                                        .desired_rows(1)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("List item…")
                                        .frame(false)
                                        .layouter(&mut layouter);
                                    changed |= ui.add(te).changed();
                                });
                            } else {
                                let te = egui::TextEdit::multiline(&mut next.text).desired_rows(1).desired_width(f32::INFINITY)
                                    .hint_text("Type '/' for commands…").frame(false).layouter(&mut layouter);
                                changed |= ui.add(te).changed();
                            }
                            sync_text_into_spans(&mut next);
                        }
                    }
                    changed |= inline_slash_menu(ui, &mut next);

                    if next.text.contains("((")
                        && let Some(nb) = app.active_doc().map(|d| &d.notebook)
                    {
                        match crate::engine::provenance::resolve_block_transclusion(nb, block.id) {
                            crate::engine::provenance::TransclusionResult::Resolved(expanded) => {
                                ui.group(|ui| {
                                    ui.weak("Live transclusion");
                                    ui.label(expanded);
                                });
                            }
                            crate::engine::provenance::TransclusionResult::Missing(missing_id) => {
                                ui.colored_label(super::theme::status_warning(), format!("Missing transclusion target: {missing_id}"));
                            }
                            crate::engine::provenance::TransclusionResult::CycleDetected(_) => {
                                ui.colored_label(super::theme::ACCENT_DANGER, "Cyclic block transclusion detected");
                            }
                        }
                    }
                    let wikis = crate::engine::knowledge::scan_links(&next.text);
                    if !wikis.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            ui.weak("Links:");
                            for wl in wikis {
                                let label = wl.alias.unwrap_or(wl.target);
                                if ui.small_button(format!("[[{label}]]")).clicked() {
                                    nav_target = Some(wl.target.to_string());
                                }
                            }
                        });
                    }
                    if changed {
                        edit = Some(Edit::Replace(i, next));
                    }
                        });
                    }).response.rect;
                    ui.data_mut(|d| d.insert_temp(row_rect_id, row_rect));
                    ui.add_space(8.0);
                });
                let actual = (ui.cursor().top() - top).max(spacing);
                heights.rows.insert(block.id, actual);
                y = ui.cursor().top() - start_y;
            }
            if skipped > 0.0 {
                ui.add_space(skipped);
            }
            if section_collapsed && collapsed_hidden_count > 0 {
                ui.label(
                    RichText::new(format!("  ▸ {collapsed_hidden_count} collapsed block(s)"))
                        .size(11.0)
                        .color(super::theme::text_muted()),
                );
            }
        });
        ui.data_mut(|data| data.insert_temp(height_key, std::sync::Arc::new(heights)));
        if let Some(kind) = block_picker(ui, page_id) { edit = Some(Edit::Add(kind)); }
    });

    if db_mutated && let Some(databases) = all_dbs && let Some(doc) = app.active_doc_mut() {
        doc.notebook.databases = databases;
        doc.dirty = true;
        doc.notebook.touch();
    }
    if let Some(action) = edit {
        let mut sync_propagate: Option<(Uuid, PageBlock)> = None;
        let completed = if let Some(doc) = app.active_doc_mut() {
            doc.push_undo_snapshot(idx);
            let page = &mut doc.notebook.pages[idx];
            let done = match action {
                Edit::Add(kind) => { page.blocks.push(PageBlock::new(kind)); false }
                Edit::InsertAfter(i, kind) => {
                    page.blocks.insert((i + 1).min(page.blocks.len()), PageBlock::new(kind));
                    false
                }
                Edit::Replace(i, b) => {
                    if let Some(slot) = page.blocks.get_mut(i) {
                        let done = b.kind == BlockKind::Task && b.checked && !slot.checked;
                        if let Some(gid) = b.sync_group_id {
                            sync_propagate = Some((gid, b.clone()));
                        }
                        *slot = b;
                        done
                    } else {
                        false
                    }
                }
                Edit::Remove(i) => {
                    if i < page.blocks.len() {
                        page.blocks.remove(i);
                    }
                    false
                }
                Edit::Move(i, j) => {
                    if i < page.blocks.len() && j < page.blocks.len() {
                        page.blocks.swap(i, j);
                    }
                    false
                }
                Edit::MoveTo(from, to) => {
                    if from < page.blocks.len() && to < page.blocks.len() && from != to {
                        let item = page.blocks.remove(from);
                        page.blocks.insert(to, item);
                    }
                    false
                }
                Edit::Unsync(i) => {
                    if let Some(slot) = page.blocks.get_mut(i) {
                        slot.sync_group_id = None;
                    }
                    false
                }
                Edit::DuplicateSynced(i) => {
                    if i < page.blocks.len() {
                        let gid = page.blocks[i].sync_group_id.unwrap_or_else(Uuid::new_v4);
                        page.blocks[i].sync_group_id = Some(gid);
                        let mut copy = page.blocks[i].clone();
                        copy.id = Uuid::new_v4();
                        copy.sync_group_id = Some(gid);
                        page.blocks.insert((i + 1).min(page.blocks.len()), copy);
                    }
                    false
                }
            };
            if let Some((gid, src)) = sync_propagate {
                for pg in &mut doc.notebook.pages {
                    for blk in &mut pg.blocks {
                        if blk.sync_group_id == Some(gid) && blk.id != src.id {
                            blk.text = src.text.clone();
                            blk.detail = src.detail.clone();
                            blk.checked = src.checked;
                            blk.spans = src.spans.clone();
                            blk.rows = src.rows.clone();
                        }
                    }
                }
            }
            doc.dirty = true;
            doc.notebook.touch();
            done
        } else {
            false
        };
        if completed {
            app.notify("Task complete.");
        }
    }
    if let Some(target) = local_target
        && let Some(doc) = app.active_doc_mut()
    {
        doc.go_to_page(target);
    }
    if let Some(target) = nav_target {
        if let Some(meta) = app.library.notebooks.iter().find(|n| !n.trashed && n.title.eq_ignore_ascii_case(&target)) {
            let id = meta.id;
            app.open_notebook_by_id(id, None);
        } else {
            app.notify(format!("Unresolved link [[{target}]]"));
        }
    }
}

fn inline_slash_menu(ui: &mut egui::Ui, block: &mut PageBlock) -> bool {
    if matches!(block.kind, BlockKind::Table | BlockKind::InlineDatabase | BlockKind::Divider) {
        return false;
    }
    let last_line = block.text.lines().last().unwrap_or(block.text.as_str());
    let trimmed = last_line.trim_start();
    if !trimmed.starts_with('/') || trimmed.len() > 22 {
        return false;
    }
    let query = trimmed[1..].trim().to_ascii_lowercase();
    let mut picked: Option<BlockKind> = None;
    egui::Frame::new()
        .fill(fill_soft())
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(8))
        .stroke(egui::Stroke::new(1.0_f32, accent_color().gamma_multiply(0.5)))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Turn into:");
                for kind in BlockKind::ALL
                    .iter()
                    .copied()
                    .filter(|k| query.is_empty() || k.label().to_ascii_lowercase().contains(&query))
                    .take(10)
                {
                    if ui.small_button(kind.label()).clicked() {
                        picked = Some(kind);
                    }
                }
            });
        });
    if let Some(kind) = picked {
        // Strip the trailing `/query` trigger from text cleanly
        if let Some(pos) = block.text.rfind('/') {
            let prefix = block.text[..pos].trim_end();
            block.text = prefix.to_owned();
        }
        block.kind = kind;
        if kind == BlockKind::Table && block.rows.is_empty() {
            block.rows = vec![vec!["Column 1".into(), "Column 2".into()], vec![String::new(), String::new()]];
        }
        return true;
    }
    false
}

fn render_columns_block(ui: &mut egui::Ui, next: &mut PageBlock) -> bool {
    let mut changed = false;
    let col_count = next.rows.first().map_or(2, |r| r.len().clamp(2, 4));
    if col_count > 2 {
        if let Some(row) = next.rows.first_mut() {
            while row.len() < col_count {
                row.push(String::new());
            }
            ui.columns(col_count, |cols| {
                for (ci, c) in row.iter_mut().enumerate().take(col_count) {
                    changed |= cols[ci].text_edit_multiline(c).changed();
                }
            });
            next.text = row[0].clone();
            next.detail = row[1].clone();
        }
    } else {
        ui.columns(2, |cols| {
            changed |= cols[0].text_edit_multiline(&mut next.text).changed();
            changed |= cols[1].text_edit_multiline(&mut next.detail).changed();
        });
    }
    ui.horizontal(|ui| {
        if col_count < 4 && ui.small_button("+ Column").clicked() {
            if next.rows.is_empty() {
                next.rows = vec![vec![next.text.clone(), next.detail.clone(), String::new()]];
            } else if let Some(row) = next.rows.first_mut() {
                row.push(String::new());
            }
            changed = true;
        }
        if col_count > 2 && ui.small_button("- Column").clicked() {
            if let Some(row) = next.rows.first_mut() {
                row.pop();
                if row.len() <= 2 {
                    next.text = row.first().cloned().unwrap_or_default();
                    next.detail = row.get(1).cloned().unwrap_or_default();
                    next.rows.clear();
                }
            }
            changed = true;
        }
    });
    changed
}

fn render_spreadsheet_table(ui: &mut egui::Ui, block_id: Uuid, next: &mut PageBlock) -> bool {
    let mut changed = false;
    if next.rows.is_empty() {
        next.rows = vec![vec!["Item".into(), "Value".into()], vec!["Sample".into(), "10".into()], vec!["Total".into(), "=SUM(B2:B2)".into()]];
        changed = true;
    }
    let eval = crate::engine::spreadsheet::evaluate_table(&next.rows);
    let chart_id = ui.id().with(("tbl_chart", block_id));
    let mut show_chart = ui.data(|d| d.get_temp::<bool>(chart_id)).unwrap_or(false);

    egui::ScrollArea::horizontal().id_salt(("tbl_scroll", block_id)).show(ui, |ui| {
        egui::Grid::new(("kb_tbl", block_id)).striped(true).show(ui, |ui| {
            for (ri, row) in next.rows.iter_mut().enumerate() {
                for (ci, cell) in row.iter_mut().enumerate() {
                    let is_formula = cell.trim().starts_with('=');
                    ui.vertical(|ui| {
                        changed |= ui.add(egui::TextEdit::singleline(cell).desired_width(108.0)).changed();
                        if is_formula
                            && let Some(val) = eval.values.get(ri).and_then(|r| r.get(ci))
                        {
                            ui.label(RichText::new(format!("→ {val}")).size(10.5).color(accent_color()));
                        }
                    });
                }
                ui.end_row();
            }
        });
    });

    ui.horizontal(|ui| {
        if ui.small_button("+ Row").clicked() {
            let cols = next.rows.first().map_or(2, Vec::len);
            next.rows.push(vec![String::new(); cols]);
            changed = true;
        }
        if ui.small_button("+ Col").clicked() {
            for r in &mut next.rows {
                r.push(String::new());
            }
            changed = true;
        }
        if ui.selectable_label(show_chart, "Mini Chart").clicked() {
            show_chart = !show_chart;
            ui.data_mut(|d| d.insert_temp(chart_id, show_chart));
        }
    });

    if show_chart {
        // Plot the first column that contains at least one positive/finite number (skipping header row 0 when possible)
        let num_cols = next.rows.iter().map(Vec::len).max().unwrap_or(0);
        let value_col = (1..num_cols).chain(0..1).find(|&c| {
            eval.numeric.iter().skip(1).any(|r| r.get(c).and_then(|v| *v).is_some())
        });
        if let Some(vc) = value_col {
            let bars: Vec<(String, f64)> = eval
                .numeric
                .iter()
                .enumerate()
                .skip(1)
                .filter_map(|(ri, row)| {
                    let v = row.get(vc).and_then(|x| *x)?;
                    let label = eval
                        .values
                        .get(ri)
                        .and_then(|r| r.first())
                        .filter(|s| !s.is_empty())
                        .cloned()
                        .unwrap_or_else(|| format!("Row {}", ri + 1));
                    Some((label, v.max(0.0)))
                })
                .collect();
            let max_v = bars.iter().map(|b| b.1).fold(1.0_f64, f64::max).max(1e-6);
            if !bars.is_empty() {
                egui::Frame::new()
                    .fill(fill_soft())
                    .corner_radius(egui::CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        for (label, val) in bars {
                            ui.horizontal(|ui| {
                                ui.add_sized([84.0, 16.0], egui::Label::new(RichText::new(label).size(11.0)).truncate());
                                let track_w = (ui.available_width() - 56.0).max(48.0);
                                let (bar_r, _) = ui.allocate_exact_size(egui::Vec2::new(track_w, 12.0), egui::Sense::hover());
                                ui.painter().rect_filled(bar_r, egui::CornerRadius::same(4), accent_color().gamma_multiply(0.14));
                                let fill_w = ((val / max_v) as f32 * track_w).clamp(4.0, track_w);
                                let fill_r = egui::Rect::from_min_size(bar_r.min, egui::Vec2::new(fill_w, 12.0));
                                ui.painter().rect_filled(fill_r, egui::CornerRadius::same(4), accent_color());
                                ui.label(RichText::new(format!("{val:.1}")).size(11.0).color(text_primary()));
                            });
                        }
                    });
            }
        }
    }
    changed
}
