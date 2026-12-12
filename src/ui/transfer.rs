//! Dropping files onto NoteSys: the hover overlay, the automatic GoodNotes -> `.notesysnote`
//! conversion on a worker thread, and the import report.

use std::collections::HashSet;
use std::path::PathBuf;

use egui::RichText;
use uuid::Uuid;

use super::state::NoteSysApp;
use super::theme::*;
use crate::model::library::{Folder, LibraryIndex, NotebookMeta};

/// Files that go through the converter (the rest use the ordinary importers).
pub fn is_conversion_input(p: &std::path::Path) -> bool {
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    p.is_dir() || matches!(
        ext.as_str(),
        "goodnotes" | "zip" | "notesysnote" | "inkside" | "md" | "markdown" | "docx" | "rtf" | "xlsx" | "csv" | "pptx" | "ppt" | "txt" | "json"
    )
}

/// The folder names from the root down to `id`.
pub fn folder_path_names(lib: &LibraryIndex, id: Option<Uuid>) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = id;
    let mut guard = 0;
    while let Some(i) = cur {
        guard += 1;
        let Some(f) = lib.folders.iter().find(|f| f.id == i) else { break };
        out.push(f.name.clone());
        cur = f.parent_id;
        if guard > 64 {
            break;
        }
    }
    out.reverse();
    out
}

/// Find or create the folder at `names` (from the root) and return its id.
pub fn ensure_folder_path(lib: &mut LibraryIndex, names: &[String], workspace: &str) -> Option<Uuid> {
    let mut parent: Option<Uuid> = None;
    for n in names {
        let found = lib.folders.iter().find(|f| f.workspace == workspace && f.parent_id == parent && f.name == *n && !f.trashed).map(|f| f.id);
        parent = Some(match found {
            Some(id) => id,
            None => {
                let mut f = Folder::new(n.clone(), parent);
                f.workspace = workspace.to_string();
                let id = f.id;
                lib.folders.push(f);
                id
            }
        });
    }
    parent
}

pub enum PdfImportUpdate {
    Pages(usize, usize),
    Finished(Result<(crate::model::document::Notebook, crate::model::archive::NotebookAssets), String>),
}

impl NoteSysApp {
    pub fn start_pdf_drop(&mut self, path: PathBuf, ctx: &egui::Context) {
        let label = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if self.pdf_drop.is_some() {
            self.notify("A PDF is already being imported");
            return;
        }
        let folder = self.current_folder_id;
        let workspace = self.library.active_workspace.clone();
        let ctx = ctx.clone();
        let wake = ctx.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        match std::thread::Builder::new()
            .name("notesys-pdf-import".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
            crate::perf::lower_background_thread_priority();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let is_archive = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("notes") || e.eq_ignore_ascii_case("notesysnote"));
                if is_archive {
                    let (mut nb, assets) = crate::model::archive::load_notes_archive(&path)?;
                    nb.id = Uuid::new_v4();
                    nb.folder_id = folder;
                    nb.workspace = workspace;
                    Ok((nb, assets))
                } else {
                    crate::engine::pdf_io::import_pdf_file_with_progress(&path, folder, workspace, |done, total| {
                        if done == total || done.is_multiple_of(16) {
                            let _ = tx.send(PdfImportUpdate::Pages(done, total));
                            wake.request_repaint();
                        }
                    })
                }
            }))
            .unwrap_or_else(|_| Err("Import encountered a malformed file.".to_owned()));
            let _ = tx.send(PdfImportUpdate::Finished(result));
            wake.request_repaint();
        }) {
            Ok(_) => {
                self.pdf_drop = Some(rx);
                super::motion_components::notify_file_drop_started(&ctx, label);
            }
            Err(error) => self.notify(format!("Could not start PDF import: {error}")),
        }
    }

    pub fn poll_pdf_drop(&mut self, ctx: &egui::Context) {
        if self.pdf_drop.is_none()
            && let Some(next_path) = self.pending_pdf_imports.pop_front()
        {
            self.start_pdf_drop(next_path, ctx);
        }
        let Some(rx) = &self.pdf_drop else { return };
        loop {
            match rx.try_recv() {
                Ok(PdfImportUpdate::Pages(done, total)) => super::motion_components::notify_file_drop_progress(ctx, done, total),
                Ok(PdfImportUpdate::Finished(result)) => {
                    self.pdf_drop = None;
                    super::motion_components::notify_file_drop_finished(ctx, result.is_ok());
                    match result {
                        Ok((notebook, assets)) => {
                            let pcount = notebook.pages.len();
                            let lcount: usize = notebook.pages.iter().map(|p| p.pdf_links.len()).sum();
                            let is_pdf = notebook.is_pdf_document;
                            self.create_and_open_notebook(notebook, assets);
                            if is_pdf {
                                self.notify(format!("Imported PDF ({pcount} pages, {lcount} links)"));
                            } else {
                                self.notify(format!("Imported notebook ({pcount} pages)"));
                            }
                        }
                        Err(error) => self.notify(error),
                    }
                    if let Some(next_path) = self.pending_pdf_imports.pop_front() {
                        self.start_pdf_drop(next_path, ctx);
                    }
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pdf_drop = None;
                    super::motion_components::notify_file_drop_finished(ctx, false);
                    self.notify("PDF import worker stopped");
                    return;
                }
            }
        }
    }

    /// Convert dropped files and folders in the background. Writes `.notesysnote` files into the library.
    pub fn start_migration(&mut self, paths: Vec<PathBuf>) {
        let base = folder_path_names(&self.library, self.current_folder_id);
        self.run_migration(move || {
            let mut scan = crate::migrate::scan(&paths);
            for job in &mut scan.jobs {
                job.folders = base.iter().chain(job.folders.iter()).cloned().collect();
            }
            scan
        });
    }

    fn run_migration(&mut self, prepare: impl FnOnce() -> crate::migrate::Scan + Send + 'static) {
        if self.migration_rx.is_some() {
            self.notify("Still converting the previous drop");
            return;
        }
        let workspace = self.library.active_workspace.clone();
        let existing: HashSet<(Vec<String>, String)> = self.library.notebooks.iter()
            .filter(|n| !n.trashed && n.workspace == workspace)
            .map(|n| (folder_path_names(&self.library, n.folder_id), n.title.clone())).collect();
        let data = crate::model::archive::app_data_dir();
        let (tx, rx) = std::sync::mpsc::channel();
        self.migration_rx = Some(rx);
        self.notify("Converting\u{2026}");
        let _ = std::thread::Builder::new()
            .name("notesys-migrate".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
            let scan = prepare();
            // Do not keep backup copies in `imports/originals`; delete converted `.goodnotes` sources once verified.
            let report = crate::migrate::run(&scan, &data.join("notebooks"), None, &existing);
            if !report.converted.is_empty() {
                let converted_names: HashSet<&str> =
                    report.converted.iter().map(|w| w.display.as_str()).collect();
                let failed_srcs: HashSet<&std::path::Path> =
                    report.retry_jobs.iter().map(|j| j.src.as_path()).collect();
                for job in &scan.jobs {
                    if job.kind == crate::migrate::SourceKind::GoodNotes
                        && converted_names.contains(job.display.as_str())
                        && !failed_srcs.contains(job.src.as_path())
                        && job.src.exists()
                    {
                        let removed = if job.src.is_dir() {
                            std::fs::remove_dir_all(&job.src)
                        } else {
                            std::fs::remove_file(&job.src)
                        };
                        match removed {
                            Ok(()) => log_info!("migrate", "Deleted converted GoodNotes source: {}", job.src.display()),
                            Err(e) => log_warn!("migrate", "Could not delete GoodNotes source {}: {e}", job.src.display()),
                        }
                    }
                }
            }
            // Library entries are built here, off the UI thread, from the files just written.
            let metas: Vec<NotebookMeta> = report
                .converted
                .iter()
                .filter_map(|w| {
                    let (nb, _) = crate::model::archive::load_notes_archive(&w.file).ok()?;
                    let mut m = crate::model::archive::build_notebook_meta(&nb, w.size);
                    m.workspace = workspace.clone();
                    Some(m)
                })
                .collect();
            let _ = tx.send((report, metas));
        });
    }

    /// Take a finished conversion (call every frame).
    pub fn poll_migration(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.migration_rx else { return };
        let (report, metas) = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.migration_rx = None;
                if self.pdf_drop.is_none() { super::motion_components::notify_file_drop_finished(ctx, false); }
                self.notify("Import failed. The converter stopped unexpectedly.");
                return;
            }
        };
        self.migration_rx = None;
        if self.pdf_drop.is_none() {
            super::motion_components::notify_file_drop_finished(ctx, report.failed.is_empty() && !report.converted.is_empty());
        }
        for mut meta in metas {
            let Some(w) = report.converted.iter().find(|w| w.id == meta.id) else { continue };
            meta.folder_id = ensure_folder_path(&mut self.library, &w.folders, &meta.workspace);
            self.library.notebooks.push(meta);
            // The new file goes to the cloud like any other change.
            super::cloud_page::note_saved(self, w.id);
        }
        self.persist_library();
        self.notify(report.headline());
        // One note: open it. Several: show them in the library, with the report to read.
        if let [w] = report.converted.as_slice() {
            if report.failed.is_empty() {
                self.open_notebook_by_id(w.id, None);
            }
        } else if let Some(w) = report.converted.first() {
            self.current_folder_id = self.library.notebooks.iter().find(|n| n.id == w.id).and_then(|n| n.folder_id);
            self.screen = super::state::AppScreen::Library;
        }
        if !report.warnings().is_empty() || report.converted.len() > 1 || !report.failed.is_empty() {
            self.migration_report = Some(report);
        }
    }
}

/// The overlay shown while files are dragged over the window.
pub fn show_drop_overlay(ctx: &egui::Context, app: &mut NoteSysApp) {
    app.drop_hover = ctx.input(|i| i.raw.hovered_files.iter().map(|f| f.path.as_ref().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_else(|| f.mime.clone())).collect());
    if std::env::var_os("NOTESYS_FAKE_HOVER").is_some() {
        app.drop_hover = vec!["Lecture 4.goodnotes".into()];
    }
    if app.drop_hover.is_empty() {
        return;
    }
    let on_canvas = app.screen == super::state::AppScreen::Workspace
        && app
            .active_doc()
            .is_some_and(|d| d.notebook.kind != crate::model::document::DocumentKind::TextDocument);
    let any_img = app.drop_hover.iter().any(|n| {
        let l = n.to_lowercase();
        l.ends_with(".png") || l.ends_with(".jpg") || l.ends_with(".jpeg") || l.ends_with(".tiff") || l.ends_with(".tif") || l.ends_with(".bmp") || l.ends_with(".gif") || l.starts_with("image/")
    });
    let any_pdf = app.drop_hover.iter().any(|n| n.to_lowercase().ends_with(".pdf"));
    let any_brush = app.drop_hover.iter().any(|n| {
        let l = n.to_lowercase();
        l.ends_with(".brush") || l.ends_with(".brushset")
    });
    let any_txt = app.drop_hover.iter().any(|n| {
        let l = n.to_lowercase();
        l.ends_with(".txt") || l.ends_with(".md") || l.ends_with(".markdown")
    });
    let any_gn = app.drop_hover.iter().any(|n| {
        let l = n.to_lowercase();
        l.ends_with(".goodnotes") || l.ends_with(".zip")
    });
    let any_folder = app.drop_hover.iter().any(|n| !n.is_empty() && !n.contains('.'));
    let text = if on_canvas && any_img {
        "Drop image(s) onto this page (scale, rotate, maximize & minimize)"
    } else if on_canvas && any_txt {
        "Drop text / Markdown onto this page as a Text Box"
    } else if on_canvas && any_pdf {
        if ctx.input(|i| i.modifiers.shift) {
            "Drop PDF to append pages into this notebook"
        } else {
            "Drop PDF to open (hold Shift to append pages to this notebook)"
        }
    } else if any_brush {
        "Drop .brush / .brushset to install custom brushes"
    } else if any_gn {
        "Drop .goodnotes / ZIP to auto-convert to .notesysnote"
    } else if any_folder {
        "Drop folder to open in Knowledge Vault or import notes"
    } else {
        "Drop to import into NoteSys"
    };
    super::motion_components::show_file_drop_hover(ctx, &app.drop_hover[0], text);
}

/// The import report: what was converted, which folders were kept, how many assets, every warning.
pub fn show_report(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(report) = app.migration_report.clone() else { return };
    let mut retry = false;
    let out = super::widgets::settings_sheet(ctx, "migration_import_report", "Import Report", "Done", 500.0, 520.0, |ui| {
        ui.label(RichText::new(report.headline()).size(FONT_ROW).strong().color(text_primary()));
        ui.add_space(6.0);
        ui.label(RichText::new(format!(
            "{} note(s) converted \u{b7} {} folder(s) kept \u{b7} {} file(s) carried inside the notes",
            report.converted.len(),
            report.folders().len(),
            report.assets()
        )).size(FONT_SUBTITLE).color(text_secondary()));
        ui.add_space(10.0);
        super::widgets::group(ui, "Converted Notes", "", |ui| {
            for (i, w) in report.converted.iter().enumerate() {
                let where_ = if w.folders.is_empty() { String::new() } else { format!("({})", w.folders.join(" / ")) };
                super::widgets::menu_item(
                    ui,
                    i == 0,
                    Some(super::icons::IconKind::Check),
                    &format!("{} \u{2192} {}", w.display, w.out_name),
                    (!where_.is_empty()).then_some(where_.as_str()),
                    super::widgets::Trail::None,
                );
            }
        });
        let warnings = report.warnings();
        if !warnings.is_empty() {
            ui.add_space(10.0);
            ui.label(RichText::new("Warnings").size(FONT_SECTION).strong().color(ACCENT_DANGER));
            ui.add_space(4.0);
            for w in warnings {
                ui.label(RichText::new(w).size(FONT_SUBTITLE).color(text_secondary()));
            }
            if !report.retry_jobs.is_empty() {
                retry = ui.add_enabled(app.migration_rx.is_none(), egui::Button::new("Retry failed imports")).clicked();
            }
        }
    });
    if retry {
        app.migration_report = None;
        app.run_migration(move || {
            let mut scan = crate::migrate::Scan::default();
            scan.jobs = report.retry_jobs;
            scan
        });
    } else if out.done || out.cancel {
        app.migration_report = None;
    }
}
