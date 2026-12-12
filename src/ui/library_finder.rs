//! Extracted Apple macOS Finder UI (Miller Columns, Preview Inspector, Path Bar)
//! & Folder Management (Edit Name/Color, Move with Cycle Prevention, Off-Thread ZIP Export).

use std::sync::{Arc, Mutex, mpsc};

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, Vec2,
};
use uuid::Uuid;

use crate::model::archive::notebook_archive_path;
use crate::model::document::{CoverStyle, DocumentKind};
use crate::model::library::{Folder, NotebookMeta};

use super::icons::{IconKind, paint_folder_art, paint_icon};
use super::library_view::friendly_date_on;
use super::state::NoteSysApp;
use super::theme::*;
use super::widgets;

type ZipExportRx = Arc<Mutex<mpsc::Receiver<String>>>;

fn zip_export_rx_id() -> egui::Id {
    egui::Id::new("notesys_folder_zip_export_rx")
}

/// Poll off-thread recursive folder ZIP export and show completion notification without blocking UI.
pub(super) fn poll_background_zip_export(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(rx) = ctx.data(|d| d.get_temp::<ZipExportRx>(zip_export_rx_id())) else {
        return;
    };
    let status = rx.lock().map(|g| g.try_recv());
    match status {
        Ok(Ok(msg)) => {
            ctx.data_mut(|d| d.remove::<ZipExportRx>(zip_export_rx_id()));
            app.notify(msg);
        }
        Ok(Err(mpsc::TryRecvError::Empty)) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }
        Ok(Err(mpsc::TryRecvError::Disconnected)) | Err(_) => {
            ctx.data_mut(|d| d.remove::<ZipExportRx>(zip_export_rx_id()));
            app.notify("Folder ZIP export worker stopped unexpectedly");
        }
    }
}

// =================================================================================================
// Folder Management (Edit Name & Color, Move Out / Move Folder, Recursive ZIP Export)
// + Faithful Apple macOS Finder UI (Miller Columns, Live Preview Inspector, Path Bar)
// =================================================================================================

const EDIT_FOLDER_PALETTE: [[u8; 3]; 15] = [
    [56, 182, 230], [22, 125, 197], [52, 120, 246], [88, 86, 214], [175, 82, 222],
    [255, 45, 146], [235, 87, 87], [255, 149, 0], [255, 204, 0], [140, 198, 63],
    [52, 199, 89], [0, 199, 190], [142, 142, 147], [99, 99, 102], [28, 28, 30],
];

#[derive(Clone, Debug)]
struct EditFolderState {
    id: Uuid,
    name: String,
    color: [u8; 3],
}

#[derive(Clone, Copy, Debug)]
struct MoveFolderState {
    folder_id: Uuid,
    dest_parent: Option<Uuid>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FinderSelection {
    Folder(Uuid),
    Notebook(Uuid),
}

fn edit_folder_modal_id() -> egui::Id {
    egui::Id::new("notesys_edit_folder_modal")
}

fn move_folder_modal_id() -> egui::Id {
    egui::Id::new("notesys_move_folder_modal")
}

pub(super) fn open_edit_folder_modal(ctx: &egui::Context, folder: &Folder) {
    ctx.data_mut(|d| {
        d.insert_temp(
            edit_folder_modal_id(),
            EditFolderState {
                id: folder.id,
                name: folder.name.clone(),
                color: folder.color,
            },
        );
    });
}

pub(super) fn open_move_folder_modal(ctx: &egui::Context, folder: &Folder) {
    ctx.data_mut(|d| {
        d.insert_temp(
            move_folder_modal_id(),
            MoveFolderState {
                folder_id: folder.id,
                dest_parent: folder.parent_id,
            },
        );
    });
}

/// Returns `true` if `candidate` is `ancestor` itself or nested inside `ancestor` (prevents cycles).
fn is_folder_descendant(folders: &[Folder], ancestor: Uuid, candidate: Uuid) -> bool {
    let mut cur = Some(candidate);
    let mut depth = 0usize;
    while let Some(id) = cur {
        if id == ancestor {
            return true;
        }
        depth += 1;
        if depth > 64 {
            return true;
        }
        cur = folders.iter().find(|f| f.id == id).and_then(|f| f.parent_id);
    }
    false
}

/// Build a readable breadcrumb path (`School / Physik / 1. Kinematik`) for a folder.
pub(super) fn folder_display_path(folders: &[Folder], id: Uuid) -> String {
    let mut parts = Vec::new();
    let mut cur = Some(id);
    let mut guard = 0usize;
    while let Some(cid) = cur {
        if guard > 32 {
            break;
        }
        guard += 1;
        if let Some(f) = folders.iter().find(|x| x.id == cid) {
            parts.push(f.name.clone());
            cur = f.parent_id;
        } else {
            break;
        }
    }
    parts.reverse();
    parts.join(" / ")
}

/// Return the breadcrumb chain `[root_child, ..., cur_id]` from Documents root down to `cur_id`.
fn folder_chain(folders: &[Folder], cur_id: Option<Uuid>) -> Vec<Uuid> {
    let mut chain = Vec::new();
    let mut cur = cur_id;
    let mut guard = 0usize;
    while let Some(cid) = cur {
        if guard > 32 {
            break;
        }
        guard += 1;
        let Some(f) = folders.iter().find(|f| f.id == cid && !f.trashed) else {
            break;
        };
        chain.push(cid);
        cur = f.parent_id;
    }
    chain.reverse();
    chain
}

pub(super) fn move_folder_out_to_parent(app: &mut NoteSysApp, folder_id: Uuid) {
    let cur_parent = app
        .library
        .folders
        .iter()
        .find(|f| f.id == folder_id)
        .and_then(|f| f.parent_id);
    let Some(parent_id) = cur_parent else {
        return;
    };
    let grandparent = app
        .library
        .folders
        .iter()
        .find(|f| f.id == parent_id)
        .and_then(|f| f.parent_id);
    if let Some(f) = app.library.folders.iter_mut().find(|f| f.id == folder_id) {
        f.parent_id = grandparent;
        f.modified_at = chrono::Utc::now();
    }
    app.persist_library();
    app.notify(if grandparent.is_some() {
        "Moved folder up one level"
    } else {
        "Moved folder to Documents (Root)"
    });
}

pub(super) fn move_notebook_out_to_parent(app: &mut NoteSysApp, nb_id: Uuid) {
    let cur_folder = app
        .library
        .notebooks
        .iter()
        .find(|n| n.id == nb_id)
        .and_then(|n| n.folder_id);
    let Some(fid) = cur_folder else {
        return;
    };
    let dest = app
        .library
        .folders
        .iter()
        .find(|f| f.id == fid)
        .and_then(|f| f.parent_id);
    if let Some(nb) = app.library.notebooks.iter_mut().find(|n| n.id == nb_id) {
        nb.folder_id = dest;
        nb.modified_at = chrono::Utc::now();
    }
    if let Some(doc) = app.open_docs.iter_mut().find(|d| d.notebook.id == nb_id) {
        doc.notebook.folder_id = dest;
        doc.dirty = true;
    }
    let path = notebook_archive_path(nb_id);
    if let Ok((mut notebook, assets)) = crate::model::archive::load_notes_archive(&path) {
        notebook.folder_id = dest;
        let _ = crate::model::archive::save_notes_archive(&path, &notebook, &assets);
    }
    app.persist_library();
    app.notify(if dest.is_some() {
        "Moved document up one folder"
    } else {
        "Moved document to Documents (Root)"
    });
}

pub(super) fn show_edit_folder_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(mut st) = ctx.data(|d| d.get_temp::<EditFolderState>(edit_folder_modal_id())) else {
        return;
    };
    let mut submit_enter = false;
    let out = super::widgets::sheet(ctx, "edit_folder_sheet", "Edit Folder", "Save", 420.0, 480.0, |ui| {
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(116.0, 96.0), Sense::hover());
            super::folder_3d_peek::paint_static_folder(ui.painter(), rect, st.color, 0.25);
            ui.add_space(8.0);
            let te = ui.add(
                egui::TextEdit::singleline(&mut st.name)
                    .hint_text("Folder name")
                    .desired_width(260.0)
                    .horizontal_align(Align::Center),
            );
            if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit_enter = true;
            }
        });
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(14.0, 12.0);
            ui.add_space(24.0);
            for c in EDIT_FOLDER_PALETTE {
                let (r, sw) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                ui.painter().circle_filled(r.center(), 10.0, super::folder_3d_peek::srgb_opaque(c));
                if st.color == c {
                    ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(2.0_f32, accent_color()));
                }
                if sw.clicked() {
                    st.color = c;
                }
            }
        });
    });

    if out.done || submit_enter {
        let trimmed = st.name.trim().to_owned();
        if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == st.id) {
            if !trimmed.is_empty() {
                f.name = trimmed;
            }
            f.color = st.color;
            f.modified_at = chrono::Utc::now();
        }
        app.persist_library();
        ctx.data_mut(|d| d.remove::<EditFolderState>(edit_folder_modal_id()));
    } else if out.cancel {
        ctx.data_mut(|d| d.remove::<EditFolderState>(edit_folder_modal_id()));
    } else {
        ctx.data_mut(|d| d.insert_temp(edit_folder_modal_id(), st));
    }
}

pub(super) fn show_move_folder_modal(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(mut st) = ctx.data(|d| d.get_temp::<MoveFolderState>(move_folder_modal_id())) else {
        return;
    };
    let ws = app.library.active_workspace.clone();
    let mut destinations: Vec<(Uuid, String)> = app
        .library
        .folders
        .iter()
        .filter(|f| f.workspace == ws && !f.trashed && !is_folder_descendant(&app.library.folders, st.folder_id, f.id))
        .map(|f| (f.id, folder_display_path(&app.library.folders, f.id)))
        .collect();
    destinations.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

    let out = super::widgets::sheet(ctx, "move_folder_sheet", "Move Folder To", "Move Here", 360.0, 420.0, |ui| {
        ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            ui.selectable_value(&mut st.dest_parent, None, "Documents (Root)");
            for (fid, label) in &destinations {
                ui.selectable_value(&mut st.dest_parent, Some(*fid), label);
            }
        });
    });

    if out.done {
        if let Some(f) = app.library.folders.iter_mut().find(|x| x.id == st.folder_id) {
            f.parent_id = st.dest_parent;
            f.modified_at = chrono::Utc::now();
        }
        app.persist_library();
        ctx.data_mut(|d| d.remove::<MoveFolderState>(move_folder_modal_id()));
        app.notify("Folder moved");
    } else if out.cancel {
        ctx.data_mut(|d| d.remove::<MoveFolderState>(move_folder_modal_id()));
    } else {
        ctx.data_mut(|d| d.insert_temp(move_folder_modal_id(), st));
    }
}

fn sanitize_zip_segment(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            ch if ch.is_control() => '_',
            ch => ch,
        })
        .collect();
    if cleaned.is_empty() {
        "Untitled".to_owned()
    } else {
        cleaned
    }
}

/// Recursively export a folder and all its nested subfolders & notebooks into a `.zip`
/// containing either native `.notesysnote` archives (`as_pdf = false`) or rendered `.pdf` files (`as_pdf = true`).
pub(super) fn export_folder_to_zip(ctx: &egui::Context, app: &mut NoteSysApp, root_folder_id: Uuid, as_pdf: bool) {
    use std::io::Write as _;

    if ctx.data(|d| d.get_temp::<ZipExportRx>(zip_export_rx_id())).is_some() {
        app.notify("A folder ZIP export is already running in the background…");
        return;
    }
    let Some(root_folder) = app.library.folders.iter().find(|f| f.id == root_folder_id).cloned() else {
        return;
    };
    let ext_tag = if as_pdf { "PDF" } else { "notesysnote" };
    let default_name = format!("{}-{ext_tag}.zip", sanitize_zip_segment(&root_folder.name));
    let Some(save_path) = rfd::FileDialog::new()
        .add_filter("ZIP Archive", &["zip"])
        .set_file_name(&default_name)
        .save_file()
    else {
        return;
    };

    let folders_snap = app.library.folders.clone();
    let nbs_snap = app.library.notebooks.clone();
    let open_snaps: std::collections::HashMap<Uuid, (crate::model::document::Notebook, crate::model::archive::NotebookAssets)> = app
        .open_docs
        .iter()
        .map(|d| (d.notebook.id, (d.notebook.clone(), d.assets.clone())))
        .collect();
    let root_name = root_folder.name.clone();
    let root_name_worker = root_name.clone();
    let root_id = root_folder.id;
    let ctx_wake = ctx.clone();

    let (tx, rx) = mpsc::channel::<String>();
    let spawn_res = std::thread::Builder::new()
        .name("notesys-folder-zip".into())
        .spawn(move || {
            let msg = (|| -> Result<String, String> {
                let file = std::fs::File::create(&save_path).map_err(|e| format!("Could not create ZIP: {e}"))?;
                let mut zip_w = zip::ZipWriter::new(file);
                let opts = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated);

                let mut stack: Vec<(Uuid, String)> = vec![(root_id, sanitize_zip_segment(&root_name_worker))];
                let mut visited: std::collections::HashSet<Uuid> = std::collections::HashSet::new();
                let mut exported = 0usize;
                let mut skipped = 0usize;
                let mut used_paths: std::collections::HashSet<String> = std::collections::HashSet::new();

                while let Some((fid, rel_dir)) = stack.pop() {
                    if !visited.insert(fid) {
                        continue;
                    }
                    let dir_entry = format!("{rel_dir}/");
                    if used_paths.insert(dir_entry.clone()) {
                        let _ = zip_w.add_directory(&dir_entry, opts);
                    }
                    for nb in nbs_snap.iter().filter(|n| !n.trashed && n.folder_id == Some(fid)) {
                        let (notebook, assets) = if let Some((n, a)) = open_snaps.get(&nb.id) {
                            (n.clone(), a.clone())
                        } else {
                            let archive_path = notebook_archive_path(nb.id);
                            let Ok(loaded) = crate::model::archive::load_notes_archive(&archive_path) else {
                                skipped += 1;
                                continue;
                            };
                            loaded
                        };
                        let payload = if as_pdf {
                            let idxs: Vec<usize> = (0..notebook.pages.len()).collect();
                            crate::engine::pdf_io::export_pdf_layers_to_bytes(
                                &notebook, &assets, &idxs, crate::engine::pdf_io::ExportLayers::default(),
                            )
                        } else {
                            crate::model::archive::encode_notesysnote(&notebook, &assets)
                        };
                        let Ok(bytes) = payload else {
                            skipped += 1;
                            continue;
                        };
                        let ext = if as_pdf { "pdf" } else { crate::model::archive::NATIVE_EXT };
                        let stem = sanitize_zip_segment(&nb.title);
                        let mut entry_path = format!("{rel_dir}/{stem}.{ext}");
                        let mut n = 2usize;
                        while !used_paths.insert(entry_path.clone()) {
                            entry_path = format!("{rel_dir}/{stem} ({n}).{ext}");
                            n += 1;
                        }
                        if zip_w.start_file(&entry_path, opts).is_ok() && zip_w.write_all(&bytes).is_ok() {
                            exported += 1;
                        } else {
                            skipped += 1;
                        }
                    }
                    for child in folders_snap.iter().filter(|f| !f.trashed && f.parent_id == Some(fid)) {
                        stack.push((child.id, format!("{rel_dir}/{}", sanitize_zip_segment(&child.name))));
                    }
                }
                zip_w.finish().map_err(|e| format!("ZIP export failed: {e}"))?;
                if skipped > 0 {
                    Ok(format!("Exported {exported} {ext_tag} file(s) to ZIP ({skipped} skipped)"))
                } else {
                    Ok(format!("Exported {exported} {ext_tag} file(s) from \"{root_name_worker}\" to ZIP"))
                }
            })()
            .unwrap_or_else(|e| e);
            let _ = tx.send(msg);
            ctx_wake.request_repaint();
        });
    match spawn_res {
        Ok(_) => {
            ctx.data_mut(|d| d.insert_temp(zip_export_rx_id(), Arc::new(Mutex::new(rx))));
            app.notify(format!("Exporting \"{root_name}\" to {ext_tag} ZIP in background…"));
        }
        Err(e) => {
            app.notify(format!("Could not start ZIP export worker: {e}"));
        }
    }
}

/// Faithful Apple macOS Finder Miller-Columns browser + right-hand Preview/Inspector pane.
pub(super) fn show_library_finder_columns(ui: &mut Ui, app: &mut NoteSysApp, height: f32) {
    let ws = app.library.active_workspace.clone();
    let sel_id = egui::Id::new("library_finder_selection");
    let mut selection = ui.ctx().data(|d| d.get_temp::<Option<FinderSelection>>(sel_id)).flatten();
    if selection.is_none()
        && let Some(fid) = app.current_folder_id
    {
        selection = Some(FinderSelection::Folder(fid));
    }

    let chain = folder_chain(&app.library.folders, app.current_folder_id);
    let mut col_parents: Vec<Option<Uuid>> = Vec::with_capacity(chain.len() + 1);
    col_parents.push(None);
    for &fid in &chain {
        col_parents.push(Some(fid));
    }

    let avail_w = ui.available_width();
    let inspector_w = if avail_w >= 720.0 { 252.0 } else { 0.0 };
    let cols_w = (avail_w - inspector_w - if inspector_w > 0.0 { 8.0 } else { 0.0 }).max(240.0);
    let col_w = 228.0_f32;
    let today = chrono::Local::now().date_naive();

    let mut open_nb: Option<Uuid> = None;
    let mut nav_folder: Option<Option<Uuid>> = None;
    let mut export_req: Option<(Uuid, bool)> = None;
    let mut move_out_folder: Option<Uuid> = None;
    let mut move_out_nb: Option<Uuid> = None;

    // Clean transparent Finder canvas (no heavy gray rectangle background)
    Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::same(0))
        .show(ui, |ui| {
            ui.set_min_size(Vec2::new(avail_w, height));
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;

                // Horizontal scrollable Miller columns
                ui.allocate_ui_with_layout(
                    Vec2::new(cols_w, height),
                    egui::Layout::left_to_right(egui::Align::TOP),
                    |ui| {
                        ScrollArea::horizontal()
                            .id_salt("finder_miller_hscroll")
                            .auto_shrink([false, false])
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                            .show(ui, |ui| {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    for (col_idx, parent_opt) in col_parents.iter().enumerate() {
                                        let active_child = col_parents.get(col_idx + 1).copied().flatten();
                                        let col_folders: Vec<Folder> = {
                                            let mut v: Vec<Folder> = app
                                                .library
                                                .folders
                                                .iter()
                                                .filter(|f| f.workspace == ws && !f.trashed && f.parent_id == *parent_opt)
                                                .cloned()
                                                .collect();
                                            v.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                                            v
                                        };
                                        let col_nbs: Vec<NotebookMeta> = {
                                            let mut v: Vec<NotebookMeta> = app
                                                .library
                                                .notebooks
                                                .iter()
                                                .filter(|n| n.workspace == ws && !n.trashed && n.folder_id == *parent_opt)
                                                .cloned()
                                                .collect();
                                            v.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
                                            v
                                        };

                                        ui.allocate_ui_with_layout(
                                            Vec2::new(col_w, height),
                                            egui::Layout::top_down(egui::Align::LEFT),
                                            |ui| {
                                                let col_hdr = match parent_opt {
                                                    None => "Documents".to_owned(),
                                                    Some(fid) => app
                                                        .library
                                                        .folders
                                                        .iter()
                                                        .find(|f| f.id == *fid)
                                                        .map(|f| f.name.clone())
                                                        .unwrap_or_else(|| "Folder".to_owned()),
                                                };
                                                Frame::new()
                                                    .inner_margin(Margin::symmetric(12, 8))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(col_hdr)
                                                                .size(11.5)
                                                                .family(super::theme::semibold_family())
                                                                .color(text_muted()),
                                                        );
                                                    });
                                                ui.separator();

                                                ScrollArea::vertical()
                                                    .id_salt(("finder_col", col_idx, parent_opt))
                                                    .max_height((height - 34.0).max(120.0))
                                                    .auto_shrink([false, false])
                                                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                                                    .show(ui, |ui| {
                                                        ui.spacing_mut().item_spacing.y = 2.0;
                                                        if col_folders.is_empty() && col_nbs.is_empty() {
                                                            Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                                                                ui.label(RichText::new("Empty folder").size(12.0).color(text_muted()));
                                                            });
                                                        }
                                                        for f in &col_folders {
                                                            let is_in_path = active_child == Some(f.id);
                                                            let is_sel = selection == Some(FinderSelection::Folder(f.id));
                                                            let (r, resp) = ui.allocate_exact_size(Vec2::new(col_w - 12.0, 30.0), Sense::click());
                                                            let row_r = r.translate(Vec2::new(6.0, 0.0));
                                                            if is_sel {
                                                                ui.painter().rect_filled(row_r, CornerRadius::same(8), accent_color());
                                                            } else if is_in_path {
                                                                ui.painter().rect_filled(row_r, CornerRadius::same(8), fill_soft());
                                                            } else if resp.hovered() {
                                                                ui.painter().rect_filled(row_r, CornerRadius::same(8), toolbar_hover());
                                                            }
                                                            let icon_r = Rect::from_center_size(Pos2::new(row_r.left() + 16.0, row_r.center().y), Vec2::new(18.0, 15.0));
                                                            paint_folder_art(ui.painter(), icon_r, f.color);
                                                            let fg = if is_sel { Color32::WHITE } else { text_primary() };
                                                            ui.painter()
                                                                .with_clip_rect(Rect::from_min_max(Pos2::new(row_r.left() + 30.0, row_r.top()), Pos2::new(row_r.right() - 20.0, row_r.bottom())))
                                                                .text(
                                                                    Pos2::new(row_r.left() + 30.0, row_r.center().y),
                                                                    egui::Align2::LEFT_CENTER,
                                                                    &f.name,
                                                                    egui::FontId::proportional(13.0),
                                                                    fg,
                                                                );
                                                            let chev_r = Rect::from_center_size(Pos2::new(row_r.right() - 10.0, row_r.center().y), Vec2::splat(11.0));
                                                            paint_icon(ui.painter(), chev_r, IconKind::ChevronRight, if is_sel { Color32::WHITE } else { text_muted() });
                                                            if resp.clicked() {
                                                                selection = Some(FinderSelection::Folder(f.id));
                                                                nav_folder = Some(Some(f.id));
                                                            }
                                                            widgets::clean_context_menu(&resp, ("finder_f_ctx", f.id), |ui| {
                                                                if crate::ui::icons::row_for(ui, "Edit Name & Color…").clicked() {
                                                                    open_edit_folder_modal(ui.ctx(), f);
                                                                    ui.close_menu();
                                                                }
                                                                if crate::ui::icons::row_for(ui, "Move Folder…").clicked() {
                                                                    open_move_folder_modal(ui.ctx(), f);
                                                                    ui.close_menu();
                                                                }
                                                                if f.parent_id.is_some() && crate::ui::icons::row_for(ui, "Move Out to Parent").clicked() {
                                                                    move_out_folder = Some(f.id);
                                                                    ui.close_menu();
                                                                }
                                                                if crate::ui::icons::row_for(ui, "Export ZIP (.notesysnote)…").clicked() {
                                                                    export_req = Some((f.id, false));
                                                                    ui.close_menu();
                                                                }
                                                                if crate::ui::icons::row_for(ui, "Export ZIP (PDF)…").clicked() {
                                                                    export_req = Some((f.id, true));
                                                                    ui.close_menu();
                                                                }
                                                            });
                                                        }
                                                        for nb in &col_nbs {
                                                            let is_sel = selection == Some(FinderSelection::Notebook(nb.id));
                                                            let (r, resp) = ui.allocate_exact_size(Vec2::new(col_w - 12.0, 30.0), Sense::click());
                                                            let row_r = r.translate(Vec2::new(6.0, 0.0));
                                                            if is_sel {
                                                                ui.painter().rect_filled(row_r, CornerRadius::same(8), accent_color());
                                                            } else if resp.hovered() {
                                                                ui.painter().rect_filled(row_r, CornerRadius::same(8), toolbar_hover());
                                                            }
                                                            let (cov_bg, _) = nb.cover.colors();
                                                            let doc_r = Rect::from_center_size(Pos2::new(row_r.left() + 16.0, row_r.center().y), Vec2::new(13.0, 17.0));
                                                            ui.painter().rect_filled(
                                                                doc_r,
                                                                CornerRadius::same(2),
                                                                if nb.is_pdf_document || nb.cover == CoverStyle::NoCover { Color32::WHITE } else { cov_bg.to_egui() },
                                                            );
                                                            ui.painter().rect_stroke(doc_r, CornerRadius::same(2), Stroke::new(0.8_f32, border_subtle()), egui::StrokeKind::Inside);
                                                            let fg = if is_sel { Color32::WHITE } else { text_primary() };
                                                            ui.painter()
                                                                .with_clip_rect(Rect::from_min_max(Pos2::new(row_r.left() + 30.0, row_r.top()), Pos2::new(row_r.right() - 8.0, row_r.bottom())))
                                                                .text(
                                                                    Pos2::new(row_r.left() + 30.0, row_r.center().y),
                                                                    egui::Align2::LEFT_CENTER,
                                                                    &nb.title,
                                                                    egui::FontId::proportional(13.0),
                                                                    fg,
                                                                );
                                                            if resp.double_clicked() {
                                                                open_nb = Some(nb.id);
                                                            } else if resp.clicked() {
                                                                selection = Some(FinderSelection::Notebook(nb.id));
                                                                nav_folder = Some(*parent_opt);
                                                            }
                                                            widgets::clean_context_menu(&resp, ("finder_nb_ctx", nb.id), |ui| {
                                                                if crate::ui::icons::row_for(ui, "Open").clicked() {
                                                                    open_nb = Some(nb.id);
                                                                    ui.close_menu();
                                                                }
                                                                if crate::ui::icons::row_for(ui, "Move to Folder…").clicked() {
                                                                    app.move_target = Some((nb.id, nb.folder_id));
                                                                    ui.close_menu();
                                                                }
                                                                if nb.folder_id.is_some() && crate::ui::icons::row_for(ui, "Move Out of Folder").clicked() {
                                                                    move_out_nb = Some(nb.id);
                                                                    ui.close_menu();
                                                                }
                                                            });
                                                        }
                                                    });
                                            },
                                        );
                                        let (div_r, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
                                        ui.painter().rect_filled(div_r, 0.0, border_subtle());
                                    }
                                });
                            });
                    },
                );

                // Right-hand Apple Finder Preview / Inspector pane
                if inspector_w > 0.0 {
                    let (div_r, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
                    ui.painter().rect_filled(div_r, 0.0, border_subtle());
                    ui.allocate_ui_with_layout(
                        Vec2::new(inspector_w, height),
                        egui::Layout::top_down(egui::Align::Center),
                        |ui| {
                            Frame::new().inner_margin(Margin::same(16)).show(ui, |ui| {
                                ui.set_width((inspector_w - 32.0).max(160.0));
                                match selection {
                                    Some(FinderSelection::Folder(fid)) => {
                                        if let Some(f) = app.library.folders.iter().find(|x| x.id == fid && !x.trashed).cloned() {
                                            let child_folders = app.library.folders.iter().filter(|x| !x.trashed && x.parent_id == Some(fid)).count();
                                            let child_nbs = app.library.notebooks.iter().filter(|x| !x.trashed && x.folder_id == Some(fid)).count();
                                            let (art_r, _) = ui.allocate_exact_size(Vec2::new(124.0, 102.0), Sense::hover());
                                            super::folder_3d_peek::paint_static_folder(ui.painter(), art_r, f.color, 0.35);
                                            ui.add_space(10.0);
                                            ui.label(RichText::new(&f.name).size(15.0).family(super::theme::semibold_family()).color(text_primary()));
                                            ui.label(RichText::new(format!("Folder · {child_folders} folders, {child_nbs} notes")).size(11.5).color(text_muted()));
                                            ui.add_space(10.0);
                                            ui.separator();
                                            ui.add_space(8.0);
                                            ui.label(RichText::new(format!("Modified: {}", friendly_date_on(f.modified_at, today))).size(11.5).color(text_secondary()));
                                            ui.add_space(12.0);
                                            if super::nsm::button(ui, "finder_edit_f", Some(IconKind::Pen), "Edit Name & Color", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                                                open_edit_folder_modal(ui.ctx(), &f);
                                            }
                                            ui.add_space(4.0);
                                            if super::nsm::button(ui, "finder_move_f", Some(IconKind::Swap), "Move Folder…", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                                                open_move_folder_modal(ui.ctx(), &f);
                                            }
                                            if f.parent_id.is_some() {
                                                ui.add_space(4.0);
                                                if super::nsm::button(ui, "finder_up_f", Some(IconKind::Folder), "Move Out to Parent", super::nsm::ButtonVariant::Ghost, 28.0).clicked() {
                                                    move_out_folder = Some(f.id);
                                                }
                                            }
                                            ui.add_space(8.0);
                                            if super::nsm::button(ui, "finder_zip_ns", Some(IconKind::Export), "Export ZIP (.notesysnote)", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                                                export_req = Some((f.id, false));
                                            }
                                            ui.add_space(4.0);
                                            if super::nsm::button(ui, "finder_zip_pdf", Some(IconKind::Export), "Export ZIP (PDF)", super::nsm::ButtonVariant::Ghost, 28.0).clicked() {
                                                export_req = Some((f.id, true));
                                            }
                                        }
                                    }
                                    Some(FinderSelection::Notebook(nid)) => {
                                        if let Some(nb) = app.library.notebooks.iter().find(|x| x.id == nid && !x.trashed).cloned() {
                                            let (cov_r, cov_resp) = ui.allocate_exact_size(Vec2::new(124.0, 164.0), Sense::click());
                                            if cov_resp.on_hover_text("Double-click to open · Press Space for Quick Look").double_clicked() {
                                                open_nb = Some(nb.id);
                                            }
                                            paint_finder_doc_thumbnail(ui, app, &nb, cov_r);
                                            if ui.input(|i| i.key_pressed(egui::Key::Space)) && !ui.ctx().wants_keyboard_input() {
                                                toggle_quick_look(ui.ctx(), app, nb.id);
                                            }
                                            ui.add_space(10.0);
                                            ui.label(RichText::new(&nb.title).size(15.0).family(super::theme::semibold_family()).color(text_primary()));
                                            let kind = if nb.is_pdf_document { "PDF Document" } else { nb.kind.label() };
                                            ui.label(RichText::new(format!("{kind} · {} page(s)", nb.page_count.max(1))).size(11.5).color(text_muted()));
                                            ui.add_space(8.0);
                                            ui.separator();
                                            ui.add_space(8.0);
                                            ui.label(RichText::new(format!("Modified: {}", friendly_date_on(nb.modified_at, today))).size(11.5).color(text_secondary()));
                                            ui.add_space(12.0);
                                            if super::nsm::button(ui, "finder_open_nb", Some(IconKind::Page), "Open Document", super::nsm::ButtonVariant::Primary, 28.0).clicked() {
                                                open_nb = Some(nb.id);
                                            }
                                            ui.add_space(4.0);
                                            if super::nsm::button(ui, "finder_peek_nb", Some(IconKind::Search), "Quick Look (Space)", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                                                toggle_quick_look(ui.ctx(), app, nb.id);
                                            }
                                            ui.add_space(4.0);
                                            if super::nsm::button(ui, "finder_move_nb", Some(IconKind::Swap), "Move to Folder…", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                                                app.move_target = Some((nb.id, nb.folder_id));
                                            }
                                            if nb.folder_id.is_some() {
                                                ui.add_space(4.0);
                                                if super::nsm::button(ui, "finder_out_nb", Some(IconKind::Folder), "Move Out of Folder", super::nsm::ButtonVariant::Ghost, 28.0).clicked() {
                                                    move_out_nb = Some(nb.id);
                                                }
                                            }
                                        }
                                    }
                                    None => {
                                        ui.add_space(32.0);
                                        ui.label(RichText::new("Select a folder or document\nto inspect details and quick actions.").size(12.0).color(text_muted()));
                                    }
                                }
                            });
                        },
                    );
                }
            });
        });

    ui.ctx().data_mut(|d| d.insert_temp(sel_id, selection));
    if let Some(target_folder) = nav_folder {
        app.current_folder_id = target_folder;
    }
    if let Some(nb_id) = open_nb {
        app.open_notebook_by_id(nb_id, None);
    }
    if let Some(fid) = move_out_folder {
        move_folder_out_to_parent(app, fid);
    }
    if let Some(nid) = move_out_nb {
        move_notebook_out_to_parent(app, nid);
    }
    if let Some((fid, as_pdf)) = export_req {
        export_folder_to_zip(ui.ctx(), app, fid, as_pdf);
    }
    show_quick_look_peek(ui.ctx(), app);
}

/// Faithful Apple Finder bottom Path Bar (`Documents ▸ School ▸ Physik · 2 folders, 4 documents`).
pub(super) fn show_finder_path_bar(ui: &mut Ui, app: &mut NoteSysApp, folder_count: usize, nb_count: usize) {
    let chain = folder_chain(&app.library.folders, app.current_folder_id);
    ui.add_space(4.0);
    Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if ui.add(egui::Button::new(RichText::new("Documents").size(11.5).color(if chain.is_empty() { text_primary() } else { text_secondary() })).frame(false)).clicked() {
                    app.current_folder_id = None;
                }
                for (idx, fid) in chain.iter().enumerate() {
                    ui.label(RichText::new("▸").size(10.5).color(text_muted()));
                    let fname = app
                        .library
                        .folders
                        .iter()
                        .find(|f| f.id == *fid)
                        .map(|f| f.name.as_str())
                        .unwrap_or("Folder");
                    let is_last = idx + 1 == chain.len();
                    if ui.add(egui::Button::new(RichText::new(fname).size(11.5).color(if is_last { text_primary() } else { text_secondary() })).frame(false)).clicked() {
                        app.current_folder_id = Some(*fid);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{folder_count} folders · {nb_count} documents"))
                            .size(11.0)
                            .color(text_muted()),
                    );
                });
            });
        });
}

// =================================================================================================
// Finder Real Document Thumbnails & macOS Spacebar Quick Look (Peek)
// =================================================================================================

#[derive(Clone)]
struct QuickLookState {
    notebook_id: Uuid,
    page_idx: usize,
    opened_pass: u64,
    notebook: Option<Arc<crate::model::document::Notebook>>,
}

fn quick_look_id() -> egui::Id {
    egui::Id::new("notesys_macos_quick_look_peek")
}

pub(super) fn toggle_quick_look(ctx: &egui::Context, app: &NoteSysApp, nb_id: Uuid) {
    let cur = ctx.data(|d| d.get_temp::<QuickLookState>(quick_look_id()));
    if cur.as_ref().is_some_and(|s| s.notebook_id == nb_id) {
        ctx.data_mut(|d| d.remove::<QuickLookState>(quick_look_id()));
    } else {
        let live = app
            .open_docs
            .iter()
            .find(|d| d.notebook.id == nb_id)
            .map(|d| Arc::new(d.notebook.clone()));
        let loaded = live.or_else(|| {
            crate::model::archive::load_notes_archive(&notebook_archive_path(nb_id))
                .ok()
                .map(|(nb, _)| Arc::new(nb))
        });
        ctx.data_mut(|d| {
            d.insert_temp(
                quick_look_id(),
                QuickLookState {
                    notebook_id: nb_id,
                    page_idx: 0,
                    opened_pass: ctx.cumulative_pass_nr(),
                    notebook: loaded,
                },
            );
        });
    }
}

/// Fast, cached real-page thumbnail for Finder Inspector (shows cover or actual page 0 content).
fn paint_finder_doc_thumbnail(ui: &mut Ui, app: &NoteSysApp, nb: &NotebookMeta, rect: Rect) {
    let thumb_key = egui::Id::new(("finder_thumb_cache", nb.id, nb.modified_at.timestamp()));
    let page0 = ui.ctx().data(|d| d.get_temp::<Option<Arc<crate::model::document::Page>>>(thumb_key));
    let page0 = match page0 {
        Some(cached) => cached,
        None => {
            let live = app
                .open_docs
                .iter()
                .find(|d| d.notebook.id == nb.id)
                .and_then(|d| d.notebook.pages.first().cloned())
                .map(Arc::new);
            let loaded = live.or_else(|| {
                crate::model::archive::load_notes_archive(&notebook_archive_path(nb.id))
                    .ok()
                    .and_then(|(doc, _)| doc.pages.into_iter().next())
                    .map(Arc::new)
            });
            ui.ctx().data_mut(|d| d.insert_temp(thumb_key, loaded.clone()));
            loaded
        }
    };

    if let Some(pg) = page0 {
        super::preview::paint_page_preview(ui.painter(), rect, &pg);
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, border_subtle()),
            egui::StrokeKind::Inside,
        );
    } else {
        let (primary, edge) = nb.cover.colors();
        let has_cover = nb.cover != CoverStyle::NoCover && nb.kind == DocumentKind::Notebook && !nb.is_pdf_document;
        ui.painter().rect_filled(rect, CornerRadius::same(8), if has_cover { primary.to_egui() } else { Color32::WHITE });
        if has_cover {
            ui.painter().rect_filled(
                Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.top()), Vec2::new(5.0, rect.height())),
                0.0,
                edge.to_egui(),
            );
        } else {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0_f32, border_subtle()),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// macOS-style Spacebar Quick Look (Peek): fast, lightweight, high-res page viewer.
pub(super) fn show_quick_look_peek(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(mut st) = ctx.data(|d| d.get_temp::<QuickLookState>(quick_look_id())) else {
        return;
    };
    let dark = is_dark();
    super::surfaces::paint_modal_backdrop_blur(ctx, quick_look_id(), dark);

    let title = app
        .library
        .notebooks
        .iter()
        .find(|n| n.id == st.notebook_id)
        .map(|n| n.title.clone())
        .unwrap_or_else(|| "Quick Look".to_owned());

    let screen = ctx.screen_rect();
    let w = (screen.width() * 0.68).clamp(440.0, 920.0);
    let h = (screen.height() * 0.80).clamp(420.0, 860.0);

    let mut close = false;
    let mut open_doc = false;
    let modal = egui::Modal::new(quick_look_id())
        .frame(Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(if dark { 92 } else { 36 }))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                ui.set_width(w);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&title).size(15.0).family(semibold_family()).color(text_primary()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if super::nsm::button(ui, "ql_open", Some(IconKind::Page), "Open", super::nsm::ButtonVariant::Primary, 28.0).clicked() {
                            open_doc = true;
                        }
                        if let Some(ref nb) = st.notebook {
                            ui.label(
                                RichText::new(format!("Page {} / {}", st.page_idx + 1, nb.pages.len().max(1)))
                                    .size(12.0)
                                    .color(text_muted()),
                            );
                        }
                    });
                });
                ui.add_space(8.0);
                ScrollArea::vertical()
                    .id_salt("quick_look_scroll")
                    .max_height(h - 72.0)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        if let Some(ref nb) = st.notebook {
                            for (pi, pg) in nb.pages.iter().enumerate() {
                                let aspect = (pg.height_mm / pg.width_mm.max(1.0)).clamp(0.4, 2.2);
                                let pw = (w - 16.0).max(260.0);
                                let ph = pw * aspect;
                                let (r, _) = ui.allocate_exact_size(Vec2::new(pw, ph), Sense::hover());
                                if ui.is_rect_visible(r) {
                                    st.page_idx = pi;
                                    super::preview::paint_page_preview(ui.painter(), r, pg);
                                    ui.painter().rect_stroke(
                                        r,
                                        CornerRadius::same(8),
                                        Stroke::new(1.0_f32, border_subtle()),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                ui.add_space(12.0);
                            }
                        } else {
                            ui.centered_and_justified(|ui| {
                                ui.label(RichText::new("Preview unavailable for this file.").color(text_muted()));
                            });
                        }
                    });
            });
        });

    let can_key_close = ctx.cumulative_pass_nr() > st.opened_pass;
    if (can_key_close && modal.should_close())
        || (can_key_close && ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Space)))
    {
        close = true;
    }

    if open_doc {
        let id = st.notebook_id;
        ctx.data_mut(|d| d.remove::<QuickLookState>(quick_look_id()));
        app.open_notebook_by_id(id, None);
    } else if close {
        ctx.data_mut(|d| d.remove::<QuickLookState>(quick_look_id()));
    } else {
        ctx.data_mut(|d| d.insert_temp(quick_look_id(), st));
    }
}
