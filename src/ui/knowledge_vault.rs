//! The folder-backed Knowledge workspace.

use std::collections::{BTreeMap, BTreeSet};
use rustc_hash::FxHashMap as HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use egui::{RichText, Ui, Vec2};

use crate::engine::bases::Base;
use crate::engine::mounted_vault::{Draft, MountedVault, file_in_vault, is_markdown, read_text};
use crate::engine::vault::{VaultIndex, parse_frontmatter};
use super::theme::*;

#[derive(Default)]
pub struct VaultUi {
    pub open: bool,
    pub requested_canvas: Option<PathBuf>,
    vault: MountedVault,
    scan: Option<Receiver<Result<VaultIndex, String>>>,
    message: String,
    search: String,
    new_path: String,
    new_note: bool,
    bookmarks_only: bool,
    properties_open: bool,
    files_hidden: bool,
    inspector: bool,
    property_edit: Option<(String, String, bool)>,
    plugin: Option<(PathBuf, String)>,
    safe_mode: bool,
    installed_plugins: Vec<crate::engine::mounted_vault::ObsidianPluginInfo>,
    bookmarks_synced_root: Option<PathBuf>,
    js: HashMap<egui::Id, JsResult>,
    reading: bool,
    graph: bool,
    heading: Option<String>,
    selected_view: usize,
    base: Option<Result<BaseDisplay, String>>,
    attachment: Option<(PathBuf, egui::TextureHandle)>,
    links: HashMap<PathBuf, Vec<PathBuf>>,
    tasks: Vec<crate::engine::vault_tasks::Task>,
    embeds: HashMap<(PathBuf, usize), Result<BaseDisplay, String>>,
    node_order: Vec<PathBuf>,
    tabs: Vec<PathBuf>,
    folders: VaultFolder,
    search_cache: (String, Vec<PathBuf>),
    graph_points: Vec<Vec2>,
    graph_edges: Vec<(usize, usize)>,
    backlinks: HashMap<PathBuf, usize>,
}

#[derive(Default)]
struct VaultFolder {
    folders: BTreeMap<String, VaultFolder>,
    notes: Vec<PathBuf>,
}

impl VaultFolder {
    fn insert(&mut self, relative: &str, path: &Path) {
        let mut folder = self;
        if let Some((parents, _)) = relative.rsplit_once('/') {
            for parent in parents.split('/') {
                folder = folder.folders.entry(parent.to_owned()).or_default();
            }
        }
        folder.notes.push(path.to_owned());
    }

    fn show(&self, ui: &mut Ui, state: &VaultUi, destination: &mut Option<PathBuf>) {
        for (name, folder) in &self.folders {
            egui::CollapsingHeader::new(name).id_salt(name).show(ui, |ui| folder.show(ui, state, destination));
        }
        for path in &self.notes {
            show_file_row(ui, state, path, false, destination);
        }
    }
}

fn show_file_row(ui: &mut Ui, state: &VaultUi, path: &Path, relative: bool, destination: &mut Option<PathBuf>) {
    let Some(note) = state.vault.index.markdown_notes.get(path) else { return };
    let active = state.vault.active.as_ref().is_some_and(|draft| draft.path == path);
    let label = if relative { &note.rel_path } else { &note.title };
    if super::widgets::tab(ui, label, active).on_hover_ui(|ui| {
        ui.set_max_width(320.0);
        ui.strong(&note.title);
        if !note.preview.is_empty() { ui.label(&note.preview); }
    }).clicked() {
        *destination = Some(path.to_owned());
    }
}

enum JsResult {
    Running(Receiver<Result<Vec<crate::engine::knowledge_js::Output>, String>>),
    Finished(Result<Vec<crate::engine::knowledge_js::Output>, String>),
}

fn run_view(
    ui: &Ui,
    state: &mut HashMap<egui::Id, JsResult>,
    id: egui::Id,
    run: impl FnOnce() -> Result<Vec<crate::engine::knowledge_js::Output>, String> + Send + 'static,
) {
    if state.len() >= 48 { state.retain(|_, result| matches!(result, JsResult::Running(_))); }
    let (sender, receiver) = mpsc::channel();
    let repaint = ui.ctx().clone();
    std::thread::spawn(move || {
        let _ = sender.send(run());
        repaint.request_repaint();
    });
    state.insert(id, JsResult::Running(receiver));
}

fn show_js(ui: &mut Ui, state: &mut HashMap<egui::Id, JsResult>, id: egui::Id) -> Option<crate::engine::knowledge_js::Output> {
    if let Some(result) = state.get_mut(&id) {
        if let JsResult::Running(receiver) = result {
            match receiver.try_recv() {
                Ok(output) => *result = JsResult::Finished(output),
                Err(mpsc::TryRecvError::Disconnected) => *result = JsResult::Finished(Err("The JavaScript worker exited.".into())),
                Err(mpsc::TryRecvError::Empty) => { ui.spinner(); ui.weak("Running JavaScript…"); return None; }
            }
        }
        if let JsResult::Finished(output) = result {
            match output {
                Ok(output) => return draw_js(ui, output),
                Err(error) => { ui.colored_label(status_warning(), error.as_str()); }
            }
        }
    }
    None
}

fn draw_js(ui: &mut Ui, output: &[crate::engine::knowledge_js::Output]) -> Option<crate::engine::knowledge_js::Output> {
    use crate::engine::knowledge_js::Output;
    for (index, block) in output.iter().enumerate() {
        match block {
            Output::Heading { text } => { ui.heading(text); }
            Output::Text { text } => { ui.label(text); }
            Output::Action { label, .. } => {
                if ui.push_id(index, |ui| ui.button(label).clicked()).inner { return Some(block.clone()); }
            }
            Output::Draft { text } => {
                ui.collapsing("Proposed Markdown", |ui| {
                    egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                        ui.add(egui::TextEdit::multiline(&mut text.as_str()).desired_width(f32::INFINITY).interactive(false));
                    });
                });
                if ui.button("Apply to draft").clicked() { return Some(block.clone()); }
            }
            Output::List { items } => for item in items { ui.label(format!("• {item}")); },
            Output::Table { columns, rows } => {
                egui::ScrollArea::horizontal().id_salt(("js_table", index)).show(ui, |ui| {
                    egui::Grid::new(("rows", index)).striped(true).show(ui, |ui| {
                        for title in columns { ui.strong(title); }
                        ui.end_row();
                        for row in rows {
                            for cell in row { ui.label(cell); }
                            ui.end_row();
                        }
                    });
                });
            }
        }
    }
    None
}

struct BaseDisplay {
    columns: Vec<String>,
    column_keys: Vec<String>,
    group_key: Option<String>,
    views: Vec<String>,
    kind: String,
    rows: Vec<Record>,
    summaries: Vec<(String, String)>,
    map_center: Option<egui::Pos2>,
    map_zoom: Option<f32>,
    map_tiles: Option<(PathBuf, PathBuf)>,
    hide_note: bool,
}

struct Record {
    title: String,
    group: Option<String>,
    cells: Vec<String>,
    path: PathBuf,
    pin: Option<egui::Pos2>,
    marker_icon: Option<String>,
    marker_color: Option<egui::Color32>,
    properties: std::collections::BTreeMap<String, serde_yaml::Value>,
}

impl VaultUi {
    fn dirty(&self) -> bool { self.vault.active.as_ref().is_some_and(Draft::is_dirty) }


    /// Append a quick capture item directly into `<vault>/Inbox.md` (Knowledge Inbox workflow).
    pub fn append_to_inbox(&mut self, text: &str) -> Result<(), String> {
        let root = self.vault.root()?.to_path_buf();
        let inbox = root.join("Inbox.md");
        let existing = std::fs::read_to_string(&inbox).unwrap_or_else(|_| "# Inbox\n\n".to_owned());
        let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M");
        let entry = format!("- [{stamp}] {}\n", text.trim().replace('\n', "\n  "));
        let next = format!("{existing}{entry}");
        crate::model::archive::write_file_atomically(&inbox, next.as_bytes())?;
        self.scan(root);
        Ok(())
    }

    pub fn vault_root_path(&self) -> Option<PathBuf> {
        self.vault.index.root.clone()
    }

    pub fn vault_note_count(&self) -> usize {
        self.vault.index.markdown_notes.len()
    }

    pub fn vault_note_entries(&self) -> Vec<(String, PathBuf)> {
        let mut list: Vec<(String, PathBuf)> = self
            .vault
            .index
            .markdown_notes
            .values()
            .map(|n| (n.title.clone(), n.path.clone()))
            .collect();
        list.sort_by_cached_key(|a| a.0.to_ascii_lowercase());
        list
    }

    pub fn mount_folder_dialog(&mut self) {
        if let Some(root) = rfd::FileDialog::new().pick_folder() {
            self.scan(root);
            self.open = true;
        }
    }

    pub fn open_note_path(&mut self, path: &Path) {
        self.open = true;
        self.open_file(path, None);
    }

    pub fn has_vault(&self) -> bool {
        self.vault.index.root.is_some() && !self.vault.index.markdown_notes.is_empty()
    }

    pub fn open_daily_note(&mut self) {
        if self.vault.index.root.is_some() {
            self.daily_note();
        }
    }

    /// Compile every Markdown note in the mounted local vault (YAML frontmatter, tags, folder,
    /// backlink count, preview body) into a live NoteSys `DatabaseSchema` with Table, Board, Calendar & Gallery views.
    pub fn build_notion_database(&self) -> Option<crate::model::document::DatabaseSchema> {
        use crate::model::document::{
            DatabaseRow, DatabaseSchema, DatabaseViewKind, PropValue, PropertyDef, PropertyType, SavedView,
        };
        if self.vault.index.markdown_notes.is_empty() {
            return None;
        }
        let title_p = PropertyDef::new("Note", PropertyType::Text);
        let mut folder_p = PropertyDef::new("Folder", PropertyType::Select);
        let mut status_p = PropertyDef::new("Status", PropertyType::Select);
        let tags_p = PropertyDef::new("Tags", PropertyType::MultiSelect);
        let links_p = PropertyDef::new("Links", PropertyType::Number);
        let due_p = PropertyDef::new("Date", PropertyType::Date);
        let path_p = PropertyDef::new("Path", PropertyType::Text);

        let (tp, fp, sp, tagp, lp, dp, pp) = (
            title_p.id, folder_p.id, status_p.id, tags_p.id, links_p.id, due_p.id, path_p.id,
        );
        let mut folders = BTreeSet::new();
        let mut statuses = BTreeSet::new();
        let mut rows = Vec::with_capacity(self.vault.index.markdown_notes.len());

        for note in self.vault.index.markdown_notes.values() {
            let folder = note
                .rel_path
                .rsplit_once('/')
                .map_or("Root", |(f, _)| f)
                .to_owned();
            let status = note
                .properties
                .get("status")
                .or_else(|| note.properties.get("Status"))
                .cloned()
                .unwrap_or_else(|| "Active".into());
            let date = note
                .properties
                .get("date")
                .or_else(|| note.properties.get("due"))
                .or_else(|| note.properties.get("created"))
                .cloned()
                .unwrap_or_default();
            folders.insert(folder.clone());
            statuses.insert(status.clone());

            let mut cells = BTreeMap::new();
            cells.insert(tp, PropValue { text: note.title.clone(), ..Default::default() });
            cells.insert(fp, PropValue { text: folder, ..Default::default() });
            cells.insert(sp, PropValue { text: status, ..Default::default() });
            cells.insert(tagp, PropValue { multi: note.tags.clone(), ..Default::default() });
            cells.insert(lp, PropValue { number: note.links.len() as f64, ..Default::default() });
            cells.insert(dp, PropValue { text: date, ..Default::default() });
            cells.insert(pp, PropValue { text: note.rel_path.clone(), ..Default::default() });
            let mut row = DatabaseRow::new(cells);
            row.body = note.preview.clone();
            rows.push(row);
        }
        folder_p.options = folders.into_iter().collect();
        status_p.options = statuses.into_iter().collect();

        let vault_name = self
            .vault
            .index
            .root
            .as_ref()
            .and_then(|r| r.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Local Vault".into());

        Some(DatabaseSchema {
            id: uuid::Uuid::new_v4(),
            title: format!("{vault_name} (Vault DB)"),
            properties: vec![title_p, folder_p, status_p, tags_p, links_p, due_p, path_p],
            rows,
            views: vec![
                SavedView::new("All Notes (Table)", DatabaseViewKind::Table),
                SavedView {
                    group_by: Some(sp),
                    ..SavedView::new("By Status (Board)", DatabaseViewKind::Board)
                },
                SavedView {
                    date_prop: Some(dp),
                    ..SavedView::new("Timeline (Calendar)", DatabaseViewKind::Calendar)
                },
                SavedView::new("Cards (Gallery)", DatabaseViewKind::Gallery),
            ],
            active_view: 0,
            row_templates: Vec::new(),
            row_button: None,
        })
    }


    fn report(&mut self, result: Result<(), String>, success: &str) {
        self.message = result.map_or_else(|error| error, |()| success.to_owned());
    }

    fn open_file(&mut self, path: &Path, heading: Option<String>) {
        if is_markdown(path) || extension(path, "base") {
            let old = self.vault.active.as_ref().map(|draft| &draft.path);
            let changed = old.is_none_or(|old| old != path);
            let result = self.vault.navigate(path);
            if result.is_ok() {
                self.attachment = None;
                if !self.tabs.iter().any(|tab| tab == path) { self.tabs.push(path.to_owned()); }
                self.heading = heading;
                if changed {
                    self.base = None;
                    self.selected_view = 0;
                }
            }
            self.report(result, "");
        }
    }

    fn save(&mut self) {
        if self.scan.is_some() {
            self.message = "Wait for the vault scan to finish before saving.".into();
            return;
        }
        let result = self.vault.save();
        if result.is_ok() {
            self.rebuild_links();
            self.base = None;
        }
        self.report(result, "Saved to the vault folder");
    }

    fn rebuild_links(&mut self) {
        if let Some(draft) = &self.vault.active && !self.tabs.contains(&draft.path) {
            self.tabs.push(draft.path.clone());
        }
        self.links = self.vault.index.markdown_notes.values().map(|note| {
            let mut links: Vec<_> = note.links.iter()
                .filter_map(|link| self.vault.index.resolve_from(Some(&note.path), &link.target))
                .filter(|path| self.vault.index.markdown_notes.contains_key(path) && path != &note.path)
                .collect();
            links.sort();
            links.dedup();
            (note.path.clone(), links)
        }).collect();
        self.embeds.clear();
        self.tasks = self.vault.index.markdown_notes.values().flat_map(|note| {
            note.tasks.iter().map(|(line, title, done, due)| crate::engine::vault_tasks::Task {
                path: note.path.clone(), relative: note.rel_path.clone(), line: *line, title: title.clone(), done: *done, due: *due,
            })
        }).collect();
        self.node_order = self.vault.index.markdown_notes.keys().cloned().collect();
        self.folders = VaultFolder::default();
        self.backlinks.clear();
        for note in self.vault.index.markdown_notes.values() {
            self.folders.insert(&note.rel_path, &note.path);
        }
        for paths in self.links.values() {
            for path in paths { *self.backlinks.entry(path.clone()).or_default() += 1; }
        }
        self.search_cache.0.clear();
        self.search_cache.1.clear();
        let nodes = &self.node_order[..self.node_order.len().min(120)];
        let indices: HashMap<_, _> = nodes.iter().enumerate().map(|(index, path)| (path, index)).collect();
        self.graph_edges = nodes.iter().enumerate().flat_map(|(index, path)| {
            let indices = &indices;
            self.links.get(path).into_iter().flatten().filter_map(move |target| {
                indices.get(target).map(|&target| (index, target))
            })
        }).collect();
        self.graph_points = graph_layout(nodes.len(), &self.graph_edges);
    }

    pub(crate) fn mount_dropped_folder(&mut self, root: PathBuf) -> Result<(), &'static str> {
        if self.dirty() {
            return Err("Save the current vault note before opening another folder.");
        }
        if self.scan.is_some() {
            return Err("Wait for the current vault scan to finish.");
        }
        self.open = true;
        self.scan(root);
        Ok(())
    }

    fn scan(&mut self, root: PathBuf) {
        self.message = "Scanning vault…".into();
        let (sender, receiver) = mpsc::channel();
        self.scan = Some(receiver);
        std::thread::spawn(move || {
            let result = root.canonicalize().map_err(|error| error.to_string()).and_then(|root| {
                std::fs::read_dir(&root).map_err(|error| error.to_string())?;
                let mut index = VaultIndex::default();
                index.scan_dir(&root);
                Ok(index)
            });
            let _ = sender.send(result);
        });
    }

    fn poll(&mut self, ui: &Ui) {
        use std::sync::mpsc::TryRecvError;
        let Some(receiver) = &self.scan else { return };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(150));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("Could not index the selected folder.".into()),
        };
        self.scan = None;
        match result {
            Ok(index) => {
                if self.vault.index.root != index.root {
                    if self.dirty() {
                        self.message = "Save or discard the draft before switching vaults.".into();
                        return;
                    }
                    self.vault = MountedVault::from_index(index);
                    self.tabs.clear();
                    self.attachment = None;
                    self.selected_view = 0;
                    self.heading = None;
                } else {
                    self.vault.index = index;
                }
                if let Some(root) = self.vault.index.root.clone() {
                    ui.data_mut(|data| data.insert_persisted(egui::Id::new("recent_vault_folder"), root));
                }
                self.base = None;
                self.rebuild_links();
                self.message.clear();
            }
            Err(error) => self.message = error,
        }
    }

    fn apply_base_edit(&mut self, edit: &BaseEdit) -> bool {
        let result = (|| {
            if self.dirty() || self.scan.is_some() { return Err("Save the current draft and let the scan finish first.".into()); }
            let root = self.vault.root()?.to_owned();
            let path = file_in_vault(&root, &edit.path)?;
            let original = read_text(&path)?;
            let value = if let Some(value) = &edit.destination {
                value.clone()
            } else {
                match &edit.old {
                    serde_yaml::Value::Number(_) | serde_yaml::Value::Bool(_) => {
                        let value = serde_yaml::from_str(&edit.text).map_err(|_| "Enter a number or checkbox value.")?;
                        if std::mem::discriminant(&value) != std::mem::discriminant(&edit.old) {
                            return Err("Enter a value of the existing property type.".into());
                        }
                        value
                    }
                    _ => serde_yaml::Value::String(edit.text.clone()),
                }
            };
            let updated = crate::engine::mounted_vault::change_scalar_property(&original, &edit.key, &edit.old, &value)?;
            if read_text(&path)? != original { return Err("The file changed on disk. Try again.".into()); }
            crate::model::archive::write_file_atomically(&path, updated.as_bytes())?;
            if self.vault.active.as_ref().is_some_and(|draft| draft.path == path) {
                self.vault.reload()?;
            } else {
                self.vault.index.index_note(&root, &path, &updated);
            }
            self.rebuild_links();
            self.base = None;
            Ok(())
        })();
        let ok = result.is_ok();
        self.report(result, "Saved note property");
        ok
    }

    fn edit_properties(&mut self, before: &str, after: &str, set_value: bool) -> Result<usize, String> {
        use crate::engine::mounted_vault::{change_scalar_property, rename_property};
        if self.dirty() || self.scan.is_some() { return Err("Save the draft and let the scan finish first.".into()); }
        let root = self.vault.root()?.to_owned();
        let value = if set_value {
            Some(serde_yaml::from_str::<serde_yaml::Value>(after).map_err(|_| "Enter a valid YAML scalar.")?)
        } else { None };
        let mut plan = Vec::new();
        for note in self.vault.index.markdown_notes.values().filter(|note| note.typed_properties.contains_key(before)) {
            let path = file_in_vault(&root, &note.path)?;
            let original = read_text(&path)?;
            let updated = match &value {
                Some(value) => {
                    let old = &note.typed_properties[before];
                    if matches!(old, serde_yaml::Value::Mapping(_) | serde_yaml::Value::Sequence(_) | serde_yaml::Value::Tagged(_)) {
                        return Err(format!("{} has a structured property. Edit it in Markdown.", note.rel_path));
                    }
                    change_scalar_property(&original, before, old, value)
                }
                None => rename_property(&original, before, after),
            }.map_err(|error| format!("{}: {error}", note.rel_path))?;
            plan.push((path, original, updated));
        }
        if plan.is_empty() { return Err("No notes use this property.".into()); }
        for (index, (path, original, updated)) in plan.iter().enumerate() {
            let result = (|| {
                if read_text(path)? != *original { return Err("The file changed since preparation.".into()); }
                crate::model::archive::write_file_atomically(path, updated.as_bytes())
            })();
            if let Err(error) = result {
                let mut rollback_failures = 0;
                for (path, initial, modified) in plan[..index].iter().rev() {
                    if !read_text(path).is_ok_and(|text| text == *modified)
                        || crate::model::archive::write_file_atomically(path, initial.as_bytes()).is_err()
                    { rollback_failures += 1; }
                }
                self.scan(root.clone());
                return Err(format!("{}: {error} Rollback could not restore {rollback_failures} file(s).", path.display()));
            }
        }
        for (path, _, updated) in &plan { self.vault.index.index_note(&root, path, updated); }
        if self.vault.active.as_ref().is_some_and(|draft| plan.iter().any(|(path, _, _)| *path == draft.path)) {
            self.vault.reload()?;
        }
        self.rebuild_links();
        self.base = None;
        Ok(plan.len())
    }

    fn daily_note(&mut self) {
        let Ok(root) = self.vault.root() else { return };
        let date = chrono::Local::now().date_naive();
        let folder = if root.join("Daily").is_dir() { "Daily/" } else { "" };
        let file = format!("{folder}{date}.md");
        let path = root.join(&file);
        if path.exists() { self.open_file(&path, None); return; }
        let content = if let Ok(template) = file_in_vault(root, &root.join("Templates/Daily.md"))
            && let Ok(body) = read_text(&template)
        {
            body.replace("{{date}}", &date.to_string()).replace("{{title}}", &date.to_string())
                .replace("{{time}}", &chrono::Local::now().format("%H:%M").to_string())
        } else {
            format!("# {date}\n\n")
        };
        let result = self.vault.create_note(&file, &content);
        if result.is_ok() {
            self.attachment = None;
            self.graph = false;
            self.rebuild_links();
        }
        self.report(result, "");
    }

    fn follow(&mut self, ui: &Ui, source: &Path, target: &str) {
        if target.starts_with("https://") || target.starts_with("http://") {
            let _ = super::cloud_page::safe_open_url(ui.ctx(), target);
            return;
        }
        let decoded = percent_decode(target);
        let (name, heading) = decoded.split_once('#').map_or((decoded.as_str(), None), |(name, heading)| (name, Some(heading.to_owned())));
        if name.is_empty() {
            self.heading = heading;
            ui.ctx().request_repaint();
        } else if let Some(path) = self.vault.index.resolve_from(Some(source), name) {
            if is_markdown(&path) || extension(&path, "base") {
                self.open_file(&path, heading);
            } else if extension(&path, "canvas") {
                self.requested_canvas = Some(path);
            } else {
                let result = self.open_attachment(ui, &path);
                self.report(result, "");
            }
        } else {
            self.message = format!("Could not find {name} in this vault.");
        }
    }

    fn open_attachment(&mut self, ui: &Ui, path: &Path) -> Result<(), String> {
        let path = file_in_vault(self.vault.root()?, path)?;
        let file = std::fs::File::open(&path).map_err(|error| error.to_string())?;
        if file.metadata().map_err(|error| error.to_string())?.len() > 24 * 1024 * 1024 {
            return Err("Image preview is limited to files up to 24 MB.".into());
        }
        let mut reader = image::ImageReader::new(std::io::BufReader::new(file)).with_guessed_format().map_err(|error| error.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(128 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| "Preview is available for supported raster images.".to_owned())?;
        let image = image.thumbnail(1600, 1600).into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let ci = crate::engine::pdf_view::safe_color_image_rgba(size, image.as_raw())
            .ok_or_else(|| "Image has invalid or zero dimensions.".to_owned())?;
        let texture = crate::engine::pdf_view::safe_load_texture(ui.ctx(), "vault image", ci, egui::TextureOptions::LINEAR)
            .ok_or_else(|| "Image could not be uploaded to GPU.".to_owned())?;
        self.attachment = Some((path, texture));
        self.graph = false;
        Ok(())
    }
}

pub fn confirm_close(ctx: &egui::Context, state: &mut VaultUi) {
    let id = egui::Id::new("exit_with_vault_draft");
    if !state.dirty() { return; }
    if ctx.input(|input| input.viewport().close_requested()) {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        ctx.data_mut(|data| data.insert_temp(id, true));
    }
    if !ctx.data(|data| data.get_temp::<bool>(id)).unwrap_or(false) { return; }
    let mut keep_open = true;
    super::surfaces::paint_modal_backdrop_blur(ctx, id, super::theme::is_dark());
    let modal = egui::Modal::new(id).show(ctx, |ui| {
        ui.heading("Save the vault draft before quitting?");
        ui.label(&state.message);
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() { keep_open = false; }
            if ui.button("Save and quit").clicked() {
                state.save();
                if !state.dirty() {
                    keep_open = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            if ui.button("Discard and quit").clicked() {
                state.vault.active = None;
                keep_open = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    });
    if !keep_open || modal.should_close() { ctx.data_mut(|data| data.remove::<bool>(id)); }
}

pub fn show(ui: &mut Ui, state: &mut VaultUi) {
    state.poll(ui);
    let busy = state.scan.is_some();
    let mounted = state.vault.index.root.is_some();
    let save_key = ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S));
    let switch_key = ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::O));
    let bookmarks_id = egui::Id::new("vault_file_bookmarks");
    let mut bookmarks = ui.data_mut(|data| data.get_persisted::<BTreeSet<PathBuf>>(bookmarks_id)).unwrap_or_default();
    let mut save = save_key && state.dirty();
    let mut reset = false;
    ui.horizontal_wrapped(|ui| {
        if ui.button("← Knowledge").clicked() { state.open = false; }
        if ui.add_enabled(!busy && !state.dirty(), egui::Button::new("Open vault folder…")).clicked()
            && let Some(root) = rfd::FileDialog::new().pick_folder()
        {
            state.scan(root);
        }
        if let Some(root) = state.vault.index.root.clone() {
            if ui.add_enabled(!busy && !state.dirty(), egui::Button::new("Refresh files")).clicked() {
                state.scan(root.clone());
            }
            if ui.add_enabled(!busy && !state.dirty(), egui::Button::new("+ Note")).clicked() {
                state.new_note = true;
                state.new_path.clear();
            }
            if ui.add_enabled(!busy && !state.dirty(), egui::Button::new("Daily note")).clicked() {
                state.daily_note();
            }
            if super::widgets::tab(ui, "Files", !state.files_hidden).clicked() {
                state.files_hidden = !state.files_hidden;
            }
            if super::widgets::tab(ui, "Graph", state.graph).clicked() { state.graph = !state.graph; }
            if super::widgets::tab(ui, "Note details", state.inspector).clicked() {
                state.inspector = !state.inspector;
            }
            if ui.checkbox(&mut state.safe_mode, "Safe Mode")
                .on_hover_text("Block local vault JavaScript plugins from running.")
                .changed()
                && state.safe_mode
            {
                state.plugin = None;
            }
            if !state.safe_mode {
                if !state.installed_plugins.is_empty() {
                    ui.menu_button(format!("Plugins ({})", state.installed_plugins.len()), |ui| {
                        for item in &state.installed_plugins {
                            let label = if item.version.is_empty() {
                                item.name.clone()
                            } else {
                                format!("{} ({})", item.name, item.version)
                            };
                            if ui.button(label).clicked() {
                                state.plugin = Some((item.main_js.clone(), String::new()));
                                ui.close_menu();
                            }
                        }
                    });
                }
                if ui.add_enabled(!busy, egui::Button::new("Run local plugin…")).clicked()
                    && let Some(path) = rfd::FileDialog::new().set_directory(root.join(".obsidian/plugins"))
                        .add_filter("JavaScript plugin", &["js"]).pick_file()
                {
                    state.plugin = Some((path, String::new()));
                }
            }
            if ui.add_enabled(state.dirty(), egui::Button::new("Save")).on_hover_text("Ctrl+S").clicked() {
                save = true;
            }
            if ui.button("Reload file").clicked() && state.vault.active.is_some() {
                reset = true;
            }
            ui.weak(root.display().to_string());
        } else if let Some(recent) = ui.data_mut(|data| data.get_persisted::<PathBuf>(egui::Id::new("recent_vault_folder")))
            && ui.add_enabled(!busy, egui::Button::new("Open recent vault")).on_hover_text(recent.display().to_string()).clicked()
        {
            state.scan(recent);
        }
    });
    if save { state.save(); }
    let reset_id = egui::Id::new("reload_vault_file");
    if reset {
        if state.dirty() {
            ui.data_mut(|data| data.insert_temp(reset_id, true));
        } else {
            let result = state.vault.reload();
            if result.is_ok() { state.rebuild_links(); state.base = None; }
            state.report(result, "Reloaded from disk");
        }
    }
    if ui.data(|data| data.get_temp::<bool>(reset_id)).unwrap_or(false) {
        let mut close = false;
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), reset_id, super::theme::is_dark());
        let modal = egui::Modal::new(reset_id).show(ui.ctx(), |ui| {
            ui.heading("Reload the file from disk?");
            ui.label("This discards the unsaved draft.");
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { close = true; }
                if ui.button("Discard draft and reload").clicked() {
                    let result = state.vault.reload();
                    if result.is_ok() { state.rebuild_links(); state.base = None; }
                    state.report(result, "Reloaded from disk");
                    close = true;
                }
            });
        });
        if close || modal.should_close() { ui.data_mut(|data| data.remove::<bool>(reset_id)); }
    }
    if !state.message.is_empty() { ui.label(&state.message); }
    if !mounted {
        ui.add_space(16.0);
        ui.heading("Local vault");
        ui.label("Open a folder of Markdown notes to edit the original files.");
        return;
    }
    if let Some((path, mut command)) = state.plugin.take() {
        let mut close = false;
        let id = egui::Id::new(("local_vault_plugin", &path));
        let snapshot_id = id.with("draft");
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), id, super::theme::is_dark());
        let modal = egui::Modal::new(id).show(ui.ctx(), |ui| {
            ui.heading("Local vault plugin");
            ui.weak(path.file_name().unwrap_or_default().to_string_lossy()).on_hover_text(path.display().to_string());
            ui.add(egui::TextEdit::singleline(&mut command).hint_text("Command ID (optional)"));
            ui.horizontal(|ui| {
                if ui.button("Close").clicked() { close = true; }
                let label = if command.trim().is_empty() { "List commands" } else { "Run command" };
                if ui.add_enabled(!matches!(state.js.get(&id), Some(JsResult::Running(_))), egui::Button::new(label)).clicked() {
                    let active = state.vault.active.as_ref().map_or(Path::new(""), |draft| draft.path.as_path());
                    let (rows, current) = crate::engine::knowledge_js::pages(&state.vault.index, active);
                    let initial = state.vault.active.as_ref().filter(|draft| is_markdown(&draft.path) && draft.text.len() <= 128 * 1024)
                        .map(|draft| (draft.path.clone(), draft.text.clone()));
                    ui.data_mut(|data| data.insert_temp(snapshot_id, initial.clone()));
                    let script_path = path.clone();
                    let command = command.trim().to_owned();
                    let root = state.vault.index.root.clone();
                    run_view(ui, &mut state.js, id, move || {
                        let script = read_text(&script_path)?;
                        crate::engine::knowledge_js::plugin_command(&script, &command, rows, current, initial.map(|(_, text)| text), root)
                    });
                }
            });
            let chosen = egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| show_js(ui, &mut state.js, id)).inner;
            if let Some(crate::engine::knowledge_js::Output::Draft { text }) = chosen {
                let original = ui.data(|data| data.get_temp::<Option<(PathBuf, String)>>(snapshot_id)).flatten();
                if let Some((path, initial)) = original
                    && let Some(draft) = state.vault.active.as_mut()
                    && draft.path == path && draft.text == initial
                {
                    draft.text = text;
                    state.base = None;
                    state.reading = false;
                    state.message = "Plugin changes applied to the draft".into();
                    close = true;
                } else {
                    ui.weak("The note changed. Run the command again to update its proposal.");
                }
            }
        });
        if !close && !modal.should_close() { state.plugin = Some((path, command)); }
        else { ui.data_mut(|data| data.remove::<Option<(PathBuf, String)>>(snapshot_id)); }
    }
    if state.new_note {
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), egui::Id::new("new_vault_note"), super::theme::is_dark());
        let modal = egui::Modal::new(egui::Id::new("new_vault_note")).show(ui.ctx(), |ui| {
            ui.heading("New Markdown note");
            ui.add(egui::TextEdit::singleline(&mut state.new_path).hint_text("School/Biology"));
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { state.new_note = false; }
                if ui.button("Create").clicked() {
                    let result = state.vault.create_note(&state.new_path, "");
                    if result.is_ok() {
                        state.new_note = false;
                        state.attachment = None;
                        state.graph = false;
                        state.rebuild_links();
                    }
                    state.report(result, "");
                }
            });
            if !state.message.is_empty() { ui.label(&state.message); }
        });
        if modal.should_close() { state.new_note = false; }
    }

    let heading_bookmark_id = bookmarks_id.with("headings");
    let mut headings = ui.data_mut(|data| data.get_persisted::<BTreeSet<(PathBuf, String)>>(heading_bookmark_id)).unwrap_or_default();
    let searches_id = bookmarks_id.with("searches");
    let mut synced_searches = ui.data_mut(|data| data.get_persisted::<BTreeSet<String>>(searches_id)).unwrap_or_default();
    if let Some(root) = state.vault.index.root.clone()
        && state.bookmarks_synced_root.as_ref() != Some(&root)
    {
        state.installed_plugins = crate::engine::mounted_vault::discover_obsidian_plugins(&root);
        let obs = crate::engine::mounted_vault::load_obsidian_bookmarks(&root);
        bookmarks.extend(obs.files);
        headings.extend(obs.headings);
        synced_searches.extend(obs.searches);
        ui.data_mut(|data| data.insert_persisted(searches_id, synced_searches.clone()));
        state.bookmarks_synced_root = Some(root);
    }
    let bookmarks_before = bookmarks.clone();
    let headings_before = headings.clone();
    let mut heading_destination = None;
    let mut destination = None;
    let mut image = None;
    let mut canvas = None;
    let height = ui.available_height().max(200.0);
    let width = ui.available_width();
    if switch_key { state.files_hidden = false; }
    let show_files = !state.files_hidden;
    let files_width = (width * 0.22).clamp(140.0, 244.0);
    let show_inspector = state.inspector && state.vault.active.is_some();
    let dock_inspector = show_inspector && width >= if show_files { 1030.0 } else { 800.0 };
    let inspector_width = (width * 0.22).clamp(180.0, 240.0);
    ui.horizontal_top(|ui| {
        if show_files {
        egui::Frame::new().fill(bg_library_sidebar().to_opaque())
            .corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::same(8))
            .show(ui, |ui| ui.vertical(|ui| {
            ui.set_width((files_width - 16.0).max(116.0));
            ui.set_min_height((height - 16.0).max(160.0));
            ui.horizontal_wrapped(|ui| {
                ui.strong("Files");
                ui.selectable_value(&mut state.bookmarks_only, false, "All");
                ui.selectable_value(&mut state.bookmarks_only, true, "Bookmarks");
            });
            let search = ui.add(egui::TextEdit::singleline(&mut state.search).hint_text("Search vault…")
                .desired_width(ui.available_width()))
                .on_hover_text("Use file:, path:, content:, tag:, line:, block:, section:, task:, [prop:val], quoted phrases, OR, and - to exclude.");
            let searches_id = bookmarks_id.with("searches");
            let mut searches = ui.data_mut(|data| data.get_persisted::<BTreeSet<String>>(searches_id)).unwrap_or_default();
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!state.search.trim().is_empty(), egui::Button::new("Save search")).clicked() {
                    searches.insert(state.search.trim().to_owned());
                }
                if !searches.is_empty() {
                    let mut remove = None;
                    ui.menu_button("Saved searches", |ui| {
                        for query in &searches {
                            ui.horizontal(|ui| {
                                if ui.button(query).clicked() {
                                    state.search.clone_from(query);
                                    state.bookmarks_only = false;
                                    ui.close_menu();
                                }
                                if ui.small_button("×").on_hover_text("Remove saved search").clicked() { remove = Some(query.clone()); }
                            });
                        }
                    });
                    if let Some(query) = remove { searches.remove(&query); }
                }
                ui.toggle_value(&mut state.properties_open, "Properties");
            });
            ui.data_mut(|data| data.insert_persisted(searches_id, searches));
            if state.properties_open {
                let mut properties = std::collections::BTreeMap::<&str, usize>::new();
                for note in state.vault.index.markdown_notes.values() {
                    for property in note.typed_properties.keys() { *properties.entry(property).or_default() += 1; }
                }
                egui::ScrollArea::vertical().id_salt("vault_property_list").max_height(136.0).show(ui, |ui| {
                    if properties.is_empty() { ui.weak("No note properties"); }
                    for (property, count) in properties {
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(format!("{property}  ·  {count}")).clicked() {
                                state.search = format!("[{property}]");
                                state.bookmarks_only = false;
                            }
                            if ui.small_button("Rename…").clicked() {
                                state.property_edit = Some((property.to_owned(), property.to_owned(), false));
                            }
                            if ui.small_button("Set value…").clicked() {
                                state.property_edit = Some((property.to_owned(), String::new(), true));
                            }
                        });
                    }
                });
            }
            if switch_key { search.request_focus(); }
            let source = state.search.trim();
            let query = source.to_lowercase();
            if state.search_cache.0 != source {
                state.search_cache.0 = source.to_owned();
                let parsed = crate::engine::vault_search::Query::parse(source);
                let property = source.strip_prefix('[').and_then(|value| value.strip_suffix(']'));
                state.search_cache.1 = state.vault.index.markdown_notes.values()
                    .filter(|note| property.map_or_else(|| parsed.matches(note), |key| note.typed_properties.contains_key(key)))
                    .map(|note| note.path.clone()).collect();
            }
            egui::ScrollArea::vertical().id_salt("mounted_vault_files").max_height(height - 80.0).show(ui, |ui| {
                if !state.bookmarks_only && source.is_empty() {
                    state.folders.show(ui, state, &mut destination);
                } else if source.is_empty() {
                    for path in &bookmarks {
                        show_file_row(ui, state, path, true, &mut destination);
                    }
                } else {
                    for path in &state.search_cache.1 {
                        if !state.bookmarks_only || bookmarks.contains(path) {
                            show_file_row(ui, state, path, true, &mut destination);
                        }
                    }
                }
                if !source.is_empty() && search.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    destination = state.search_cache.1.iter().find(|path| !state.bookmarks_only || bookmarks.contains(*path)).cloned();
                }
                if state.bookmarks_only {
                    let mut remove = None;
                    for (path, heading) in &headings {
                        if !state.vault.index.markdown_notes.contains_key(path) || !heading.to_lowercase().contains(&query) { continue; }
                        ui.horizontal_wrapped(|ui| {
                            if ui.link(format!("# {heading}")).clicked() { heading_destination = Some((path.clone(), heading.clone())); }
                            if ui.small_button("×").clicked() { remove = Some((path.clone(), heading.clone())); }
                        });
                    }
                    if let Some(entry) = remove { headings.remove(&entry); }
                }
                if !state.bookmarks_only {
                    for (name, paths) in &state.vault.index.attachments {
                        if !name.contains(&query) { continue; }
                        for path in paths {
                            if extension(path, "base") && ui.small_button(name).clicked() {
                                destination = Some(path.clone());
                            }
                            if extension(path, "canvas") && ui.small_button(name).clicked() {
                                canvas = Some(path.clone());
                            }
                        }
                    }
                    ui.collapsing("Image attachments", |ui| {
                        for (name, paths) in &state.vault.index.attachments {
                            if !name.contains(&query) { continue; }
                            for path in paths {
                                if ["png", "jpg", "jpeg", "tiff"].iter().any(|ext| extension(path, ext)) {
                                    let label = state.vault.root().ok().and_then(|root| path.strip_prefix(root).ok()).unwrap_or(path);
                                    if ui.small_button(label.display().to_string()).clicked() { image = Some(path.clone()); }
                                }
                            }
                        }
                    });
                }
            });
        }));
        }
        let gap = ui.spacing().item_spacing.x;
        let width = (width - if show_files { files_width + gap } else { 0.0 }
            - if dock_inspector { inspector_width + gap } else { 0.0 }).max(150.0);
        ui.allocate_ui_with_layout(Vec2::new(width, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(width);
            ui.set_max_width(width);
            let mut close_tab = None;
            egui::ScrollArea::horizontal().id_salt("mounted_note_tabs").show(ui, |ui| {
                ui.horizontal(|ui| {
                    for path in &state.tabs {
                        ui.push_id(path, |ui| {
                            let title = state.vault.index.markdown_notes.get(path).map(|note| note.title.as_str())
                                .unwrap_or_else(|| path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("Untitled"));
                            let active = state.vault.active.as_ref().is_some_and(|draft| &draft.path == path);
                            let dirty = active && state.dirty();
                            if super::widgets::tab(ui, title, active).clicked() { destination = Some(path.clone()); }
                            if ui.add_enabled(!dirty, egui::Button::new("×").frame(false)).on_hover_text("Close tab").clicked() {
                                close_tab = Some((path.clone(), active));
                            }
                        });
                    }
                    if ui.add_enabled(!busy && !state.dirty(), egui::Button::new("+").frame(false)).on_hover_text("New note").clicked() {
                        state.new_note = true;
                        state.new_path.clear();
                    }
                });
            });
            if let Some((path, active)) = close_tab {
                state.tabs.retain(|tab| *tab != path);
                if active {
                    state.vault.active = None;
                    destination = state.tabs.last().cloned();
                }
            }
            if let Some((path, texture)) = &state.attachment {
                ui.horizontal(|ui| {
                    ui.label(path.file_name().unwrap_or_default().to_string_lossy());
                    if ui.button("Close preview").clicked() { image = Some(PathBuf::new()); }
                });
                egui::ScrollArea::both().max_height(height).show(ui, |ui| {
                    let width = ui.available_width().max(80.);
                    let factor = (width / texture.size_vec2().x).min(1.0);
                    ui.image((texture.id(), texture.size_vec2() * factor));
                });
            } else if state.graph && state.vault.active.is_some() && width >= 570.0 {
                ui.columns(2, |panes| {
                    show_document(&mut panes[0], state, &mut bookmarks, &mut headings, height, &mut destination);
                    if let Some(node) = show_graph(&mut panes[1], state, height) { destination = Some(node); }
                });
            } else if state.graph {
                if let Some(node) = show_graph(ui, state, height) {
                    destination = Some(node);
                    state.graph = false;
                }
            } else {
                show_document(ui, state, &mut bookmarks, &mut headings, height, &mut destination);
            }
        });
        if dock_inspector {
            egui::Frame::new().fill(bg_library_sidebar().to_opaque())
                .corner_radius(egui::CornerRadius::same(8)).inner_margin(egui::Margin::same(8))
                .show(ui, |ui| ui.vertical(|ui| {
                    ui.set_width(inspector_width - 16.0);
                    ui.set_min_height((height - 16.0).max(160.0));
                    egui::ScrollArea::vertical().id_salt("vault_note_details").max_height(height - 16.0).show(ui, |ui| {
                        draw_note_details(ui, state, &mut destination);
                    });
                }));
        }
    });

    if show_inspector && !dock_inspector {
        let mut open = state.inspector;
        egui::Window::new("Vault note details")
            .id(egui::Id::new("vault_narrow_note_details")).open(&mut open)
            .default_width(240.0).resizable(true)
            .show(ui.ctx(), |ui| draw_note_details(ui, state, &mut destination));
        state.inspector = open;
    }

    if let Some(edit) = ui.data_mut(|data| data.remove_temp::<BaseEdit>(egui::Id::new("base_drop_property"))) {
        state.apply_base_edit(&edit);
    }
    if let Some((before, mut after, set_value)) = state.property_edit.take() {
        let mut keep = true;
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), egui::Id::new("rename_vault_property"), super::theme::is_dark());
        let modal = egui::Modal::new(egui::Id::new("rename_vault_property")).show(ui.ctx(), |ui| {
            ui.heading(if set_value { "Set property across the vault" } else { "Rename property across the vault" });
            let count = state.vault.index.markdown_notes.values().filter(|note| note.typed_properties.contains_key(&before)).count();
            ui.label(format!("{before} appears in {count} notes."));
            if set_value { ui.weak("Enter a YAML scalar, such as true, 5, or \"In progress\"."); }
            ui.text_edit_singleline(&mut after);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { keep = false; }
                let label = if set_value { "Set value in matching notes" } else { "Rename in all matching notes" };
                let enabled = count > 0 && !after.trim().is_empty() && (set_value || after.trim() != before);
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    match state.edit_properties(&before, after.trim(), set_value) {
                        Ok(count) => { state.message = format!("Updated the property in {count} notes"); keep = false; }
                        Err(error) => state.message = error,
                    }
                }
            });
            if !state.message.is_empty() { ui.weak(&state.message); }
        });
        if keep && !modal.should_close() { state.property_edit = Some((before, after, set_value)); }
    }
    let edit_id = egui::Id::new("base_edit_property");
    if let Some(mut edit) = ui.data_mut(|data| data.remove_temp::<BaseEdit>(edit_id)) {
        let mut close = false;
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), edit_id, super::theme::is_dark());
        let modal = egui::Modal::new(edit_id).show(ui.ctx(), |ui| {
            ui.heading(&edit.key);
            let response = ui.text_edit_singleline(&mut edit.text);
            if edit.focus { response.request_focus(); edit.focus = false; }
            let enter = response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() { close = true; }
                if (ui.button("Save property").clicked() || enter) && state.apply_base_edit(&edit) {
                    close = true;
                }
            });
            if !state.message.is_empty() { ui.weak(&state.message); }
        });
        if !close && !modal.should_close() { ui.data_mut(|data| data.insert_temp(edit_id, edit)); }
    }
    if let Some((path, heading)) = heading_destination { state.reading = true; state.open_file(&path, Some(heading)); }
    else if let Some(path) = destination { state.open_file(&path, None); }
    if let Some(path) = canvas {
        match state.vault.root().and_then(|root| file_in_vault(root, &path)) {
            Ok(path) => state.requested_canvas = Some(path),
            Err(error) => state.message = error,
        }
    }
    if let Some(path) = image {
        if path.as_os_str().is_empty() { state.attachment = None; } else {
            let result = state.open_attachment(ui, &path);
            state.report(result, "");
        }
    }
    if let Some(root) = state.vault.index.root.as_deref()
        && (bookmarks != bookmarks_before || headings != headings_before)
    {
        let current_searches = ui.data_mut(|data| data.get_persisted::<BTreeSet<String>>(searches_id)).unwrap_or_default();
        let _ = crate::engine::mounted_vault::save_obsidian_bookmarks(root, &bookmarks, &headings, &current_searches);
    }
    ui.data_mut(|data| { data.insert_persisted(bookmarks_id, bookmarks); data.insert_persisted(heading_bookmark_id, headings); });
}

fn draw_note_details(ui: &mut Ui, state: &VaultUi, destination: &mut Option<PathBuf>) {
    let Some(draft) = &state.vault.active else { return; };
    let Some(note) = state.vault.index.markdown_notes.get(&draft.path) else { return; };
    ui.heading("Note details");
    ui.add_space(8.0);
    let incoming = state.backlinks.get(&draft.path).copied().unwrap_or(0);
    let outgoing = state.links.get(&draft.path);
    ui.weak(format!("{incoming} backlinks · {} linked notes", outgoing.map_or(0, Vec::len)));
    ui.add_space(8.0);
    if let Some(paths) = outgoing {
        for path in paths.iter().take(45) {
            if let Some(note) = state.vault.index.markdown_notes.get(path)
                && ui.link(&note.title).on_hover_text(&note.rel_path).clicked()
            {
                *destination = Some(path.clone());
            }
        }
    }
    if incoming > 0 {
        ui.collapsing("Backlinks", |ui| {
            for (path, _) in state.links.iter().filter(|(_, links)| links.contains(&draft.path)).take(45) {
                if let Some(note) = state.vault.index.markdown_notes.get(path)
                    && ui.link(&note.title).on_hover_text(&note.rel_path).clicked()
                {
                    *destination = Some(path.clone());
                }
            }
        });
    }
    if !note.tags.is_empty() {
        ui.collapsing("Tags", |ui| {
            for tag in &note.tags {
                ui.label(RichText::new(format!("#{tag}")).color(accent_color()));
            }
        });
        let schemas = crate::engine::provenance::SupertagSchema::builtins();
        let mut schema_warnings = Vec::new();
        for tag in &note.tags {
            schema_warnings.extend(crate::engine::provenance::validate_supertag_properties(
                &schemas,
                tag,
                &note.properties,
            ));
        }
        if !schema_warnings.is_empty() {
            ui.collapsing("Supertag validation", |ui| {
                for warning in &schema_warnings {
                    ui.colored_label(status_warning(), warning);
                }
            });
        }
    }
}

fn show_document(ui: &mut Ui, state: &mut VaultUi, bookmarks: &mut BTreeSet<PathBuf>, headings: &mut BTreeSet<(PathBuf, String)>, height: f32, destination: &mut Option<PathBuf>) {
    let Some(draft) = &mut state.vault.active else {
        ui.heading("Select a note or Base");
        return;
    };
    let path = draft.path.clone();
    let is_base = extension(&path, "base");
    ui.horizontal_wrapped(|ui| {
        if draft.is_dirty() { ui.label(RichText::new("Unsaved draft").color(accent_color())); }
        super::widgets::segmented(ui, &mut state.reading, &[(false, "Edit"), (true, if is_base { "View" } else { "Reading" })]);
        if is_markdown(&path) && ui.selectable_label(bookmarks.contains(&path), "Bookmark").clicked()
            && !bookmarks.remove(&path)
        {
            bookmarks.insert(path.clone());
        }
        if is_markdown(&path) {
            ui.menu_button("Supertag…", |ui| {
                let schemas = crate::engine::provenance::SupertagSchema::builtins();
                for schema in &schemas {
                    if ui.button(format!("#{}", schema.tag)).clicked() {
                        let (mut props, raw, body) = crate::engine::vault::parse_frontmatter(&draft.text);
                        let tags_entry = props.entry("tags".into()).or_default();
                        if !tags_entry.split(',').any(|t| t.trim().trim_start_matches('#').eq_ignore_ascii_case(&schema.tag)) {
                            if !tags_entry.is_empty() {
                                tags_entry.push_str(", ");
                            }
                            tags_entry.push_str(&schema.tag);
                        }
                        crate::engine::provenance::apply_supertag_defaults(&schemas, &schema.tag, &mut props);
                        let header = crate::engine::vault::serialize_frontmatter(&props, &raw);
                        draft.text = format!("{header}{body}");
                        ui.close_menu();
                    }
                }
            });
        }
    });
    let filename = path.file_stem().unwrap_or_default().to_string_lossy();
    let title = state.vault.index.markdown_notes.get(&path).map(|note| note.title.as_str()).unwrap_or(&filename);
    ui.add_space(8.0);
    ui.heading(RichText::new(title).size(32.0).strong());
    if let Some(note) = state.vault.index.markdown_notes.get(&path) {
        if !note.tags.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for tag in &note.tags {
                    if super::widgets::tool_chip(ui, &format!("#{tag}"), true).clicked() {
                        state.search = format!("#{tag}");
                    }
                }
            });
        }
        ui.weak(format!("{} backlinks   ·   {} words", state.backlinks.get(&path).copied().unwrap_or(0),
            draft.text.split_whitespace().count()));
    }
    if !state.reading {
        egui::ScrollArea::vertical().id_salt(("vault_edit", &path)).max_height((height - 64.0).max(144.0)).show(ui, |ui| {
            if ui.add(egui::TextEdit::multiline(&mut draft.text).font(egui::TextStyle::Monospace)
                .desired_rows(20).desired_width(f32::INFINITY)).changed()
            {
                state.base = None;
                state.embeds.clear();
            }
        });
        return;
    }
    if is_base {
        show_base(ui, state, height, destination);
        return;
    }
    let (properties, _, body) = parse_frontmatter(&draft.text);
    let anchor = state.heading.take();
    let mut follow = None;
    let mut toggle_task = None;
    egui::ScrollArea::vertical().id_salt(("vault_reading", &path)).max_height((height - 64.0).max(144.0)).show(ui, |ui| {
        if !properties.is_empty() {
            ui.collapsing("Properties", |ui| {
                egui::Grid::new("vault_props").show(ui, |ui| {
                    for (key, value) in properties { ui.strong(key); ui.label(value); ui.end_row(); }
                });
            });
        }
        ui.collapsing("Outline", |ui| {
            for heading in crate::engine::knowledge_files::markdown_outline(body) {
                let entry = (path.clone(), heading.text.clone());
                let saved = headings.contains(&entry);
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(heading.level.saturating_sub(1) as f32 * 8.0);
                    if ui.small_button(if saved { "★" } else { "☆" }).on_hover_text("Bookmark heading").clicked()
                        && !headings.remove(&entry)
                    { headings.insert(entry); }
                    if ui.link(&heading.text).clicked() { follow = Some(format!("#{}", heading.text)); }
                });
            }
        });
        let (target, found) = super::knowledge_reading::show(ui, body, anchor.as_deref());
        if target.is_some() { follow = target; }
        if let Some(heading) = &anchor && !found { ui.weak(format!("Heading not found: {heading}")); }
        let mut sources: Vec<_> = crate::engine::vault_tasks::blocks(body, "base").into_iter().map(Ok).collect();
        for link in crate::engine::vault::parse_wikilinks(body) {
            if link.is_embed && extension(Path::new(&link.target), "base") {
                sources.push(Err(link.target));
            }
        }
        for (index, source) in sources.into_iter().take(12).enumerate() {
            let id = ui.id().with(("base_embed", &path, index));
            egui::CollapsingHeader::new("Base results").id_salt(id).show(ui, |ui| {
                let mut view = ui.data(|data| data.get_temp::<usize>(id)).unwrap_or(0);
                let key = (path.clone(), index);
                let data = state.embeds.entry(key.clone()).or_insert_with(|| {
                    let source = match source {
                        Ok(source) => source,
                        Err(target) => {
                            let root = state.vault.index.root.as_deref().ok_or("Open a vault folder first.")?;
                            let path = state.vault.index.resolve_from(Some(&path), &target)
                                .ok_or_else(|| format!("Base file not found: {target}"))?;
                            read_text(&file_in_vault(root, &path)?)?
                        }
                    };
                    evaluate_base(&source, &state.vault.index, view)
                });
                match data {
                    Ok(display) => {
                        let prior = view;
                        ui.horizontal_wrapped(|ui| for (index, label) in display.views.iter().enumerate() {
                            ui.selectable_value(&mut view, index, label);
                        });
                        render_base(ui, display, destination);
                        if view != prior {
                            ui.data_mut(|data| data.insert_temp(id, view));
                            state.embeds.remove(&key);
                        }
                    }
                    Err(error) => {
                        ui.colored_label(status_warning(), &*error);
                        if ui.button("First view").clicked() {
                            ui.data_mut(|data| data.insert_temp(id, 0_usize));
                            state.embeds.remove(&key);
                        }
                    }
                }
            });
        }
        for (index, query) in crate::engine::vault_tasks::blocks(body, "dataviewjs").into_iter().take(12).enumerate() {
            let id = egui::Id::new(("vault_dataviewjs", &path, index, &query));
            ui.push_id(id, |ui| {
                if ui.add_enabled(!matches!(state.js.get(&id), Some(JsResult::Running(_))),
                    egui::Button::new("Run DataviewJS")).clicked()
                {
                    let (pages, current) = crate::engine::knowledge_js::pages(&state.vault.index, &path);
                    let root = state.vault.index.root.clone();
                    run_view(ui, &mut state.js, id, move || crate::engine::knowledge_js::query(&query, pages, current, root));
                }
                show_js(ui, &mut state.js, id);
            });
        }
        for (index, query) in crate::engine::vault_tasks::blocks(body, "dataview").into_iter().take(12).enumerate() {
            ui.push_id(("dataview", index), |ui| {
                let key = (path.clone(), index + 12);
                let display = state.embeds.entry(key).or_insert_with(|| {
                    crate::engine::dataview::to_base(&query)
                        .and_then(|source| evaluate_base(&source, &state.vault.index, 0))
                });
                match display {
                    Ok(display) => render_base(ui, display, destination),
                    Err(error) => { ui.colored_label(status_warning(), &*error); }
                }
            });
        }
        for (index, query) in crate::engine::vault_tasks::blocks(body, "tasks").into_iter().enumerate() {
            use crate::engine::vault_tasks::{query as run_query, task_group};
            ui.push_id(("tasks_query", index), |ui| {
                match run_query(&query, &state.tasks, chrono::Local::now().date_naive()) {
                    Ok(result) => {
                        let mut shown_group = None;
                        for task in result.tasks.iter().take(250) {
                            let group = result.group.map(|group| task_group(task, group));
                            if group != shown_group {
                                ui.strong(group.unwrap_or_default());
                                shown_group = group;
                            }
                            let title = if result.due_visible { task.title.as_str() } else {
                                task.title.split_once('📅').map_or(task.title.as_str(), |(title, _)| title.trim())
                            };
                            ui.horizontal_wrapped(|ui| {
                                let mut done = task.done;
                                if ui.add_enabled(!draft.is_dirty() && state.scan.is_none(),
                                    egui::Checkbox::new(&mut done, "")).changed()
                                {
                                    toggle_task = Some((*task).clone());
                                }
                                if ui.link(title).on_hover_text(format!("{} · line {}", task.relative, task.line)).clicked() {
                                    *destination = Some(task.path.clone());
                                }
                            });
                        }
                        if result.count_visible { ui.weak(format!("{} matching tasks", result.tasks.len())); }
                        if result.tasks.len() > 250 { ui.weak("Showing the first 250 tasks."); }
                    }
                    Err(error) => { ui.colored_label(status_warning(), error); }
                }
            });
        }
        ui.collapsing("Backlinks", |ui| {
            let mut any = false;
            for source in &state.node_order {
                if state.links.get(source).is_some_and(|edges| edges.contains(&path)) {
                    any = true;
                    if let Some(note) = state.vault.index.markdown_notes.get(source)
                        && ui.link(&note.rel_path).clicked()
                    {
                        *destination = Some(source.clone());
                    }
                }
            }
            if !any { ui.weak("No linked mentions."); }
        });
        ui.collapsing("Embeds and outgoing links", |ui| {
            for link in crate::engine::vault::parse_wikilinks(body) {
                if ui.link(link.display_text()).clicked() {
                    follow = Some(link.heading.map_or_else(|| link.target.clone(), |heading| format!("{}#{heading}", link.target)));
                }
            }
        });
    });
    if let Some(task) = toggle_task {
        let active = state.vault.active.as_ref().is_some_and(|draft| draft.path == task.path);
        let result = (|| {
            let root = state.vault.root()?.to_owned();
            let path = file_in_vault(&root, &task.path)?;
            let original = read_text(&path)?;
            if active && state.vault.active.as_ref().is_some_and(|draft| draft.original != original) {
                return Err("This note changed on disk. Reload it before editing tasks.".into());
            }
            let updated = crate::engine::vault_tasks::toggle(&original, &task)?;
            if read_text(&path)? != original {
                return Err("The note changed while updating the task. Try again.".into());
            }
            crate::model::archive::write_file_atomically(&path, updated.as_bytes())?;
            if active {
                state.vault.reload()?;
            } else {
                state.vault.index.index_note(&root, &path, &updated);
            }
            state.rebuild_links();
            state.base = None;
            Ok(())
        })();
        state.report(result, "Task updated in its Markdown file");
    }
    if let Some(target) = follow { state.follow(ui, &path, &target); }
}

fn evaluate_base(source: &str, index: &VaultIndex, view_number: usize) -> Result<BaseDisplay, String> {
    let base = Base::parse(source)?;
    let view = base.views.get(view_number).ok_or("This Base has no view. Add a view to the YAML definition.")?;
    let evaluated = base.rows(view, index.markdown_notes.values())?;
    let summaries = base.summaries(view, &evaluated);
    let rows = evaluated.into_iter().map(|row| Record {
        title: row.note.title.clone(), group: row.group.map(|value| value.display()),
        cells: row.cells.iter().map(|value| value.display()).collect(), path: row.note.path.clone(),
        properties: row.note.typed_properties.clone(),
        marker_icon: row.marker_icon,
        marker_color: row.marker_color.as_deref().and_then(super::knowledge_map::marker_color),
        pin: row.coordinates.and_then(|(lat, lon)| super::knowledge_map::project(lat, lon)),
    }).collect();
    Ok(BaseDisplay {
        column_keys: view.order.clone(),
        group_key: view.group_property().map(str::to_owned),
        columns: view.order.iter().map(|key| base.label(key).to_owned()).collect(),
        views: base.views.iter().enumerate().map(|(index, view)| {
            if view.name.is_empty() { format!("View {}", index + 1) } else { view.name.clone() }
        }).collect(),
        kind: view.kind.clone(), rows, summaries,
        map_center: view.center.as_ref().and_then(crate::engine::bases::coordinates_from_yaml)
            .and_then(|(lat, lon)| super::knowledge_map::project(lat, lon)),
        map_zoom: view.default_zoom.filter(|zoom| zoom.is_finite()),
        map_tiles: index.root.as_ref().and_then(|root| {
            let path = if is_dark() { view.map_tiles_dark.as_ref().or(view.map_tiles.as_ref()) } else { view.map_tiles.as_ref() };
            super::map_tiles::template(root, path?).map(|source| (root.clone(), source))
        }),
        hide_note: view.hide_note,
    })
}

fn show_base(ui: &mut Ui, state: &mut VaultUi, height: f32, destination: &mut Option<PathBuf>) {
    let Some(draft) = &state.vault.active else { return };
    let view_number = state.selected_view;
    let display = state.base.get_or_insert_with(|| evaluate_base(&draft.text, &state.vault.index, view_number));
    let display = match display {
        Ok(display) => display,
        Err(error) => {
            ui.colored_label(status_warning(), &*error);
            if ui.button("First view").clicked() { state.selected_view = 0; state.base = None; }
            return;
        }
    };
    ui.horizontal_wrapped(|ui| {
        for (index, name) in display.views.iter().enumerate() {
            ui.selectable_value(&mut state.selected_view, index, name);
        }
        ui.weak(format!("{} notes", display.rows.len()));
    });
    if view_number != state.selected_view {
        state.base = None;
        return;
    }
    if !matches!(display.kind.as_str(), "" | "table" | "list" | "cards" | "kanban" | "map") {
        let id = egui::Id::new(("plugin_base", &draft.path, view_number));
        let plugin_id = id.with("script");
        let running = matches!(state.js.get(&id), Some(JsResult::Running(_)));
        let chosen = ui.add_enabled(!running, egui::Button::new("Choose Bases layout plugin…")).clicked()
            .then(|| rfd::FileDialog::new().add_filter("JavaScript plugin", &["js"]).pick_file()).flatten();
        let action = egui::ScrollArea::vertical().id_salt(id).max_height((height - 80.0).max(144.0)).show(ui, |ui| {
            show_js(ui, &mut state.js, id)
        }).inner;
        let next = if let Some(path) = chosen {
            ui.data_mut(|data| data.insert_temp(plugin_id, path.clone()));
            Some((path, String::new()))
        } else if let Some(crate::engine::knowledge_js::Output::Action { action, .. }) = action {
            ui.data(|data| data.get_temp::<PathBuf>(plugin_id)).map(|path| (path, action))
        } else { None };
        if let Some((path, action)) = next {
            let kind = display.kind.clone();
            let root = state.vault.index.root.as_deref();
            let rows = display.rows.iter().take(6000).map(|record| {
                let relative = root.and_then(|root| record.path.strip_prefix(root).ok());
                serde_json::json!({ "title": record.title, "cells": record.cells,
                    "path": relative.map(|path| path.to_string_lossy().replace('\\', "/")),
                    "properties": record.properties })
            }).collect();
            let layout_root = state.vault.index.root.clone();
            run_view(ui, &mut state.js, id, move || {
                let source = read_text(&path)?;
                crate::engine::knowledge_js::plugin_layout(&source, &kind, rows, &action, layout_root)
            });
        }
        return;
    }
    egui::ScrollArea::both().id_salt("mounted_base_rows").max_height((height - 80.0).max(144.0)).show(ui, |ui| {
        ui.push_id((&draft.path, view_number), |ui| render_base(ui, display, destination));
    });
}

#[derive(Clone, Default)]
struct BaseEdit {
    path: PathBuf,
    key: String,
    old: serde_yaml::Value,
    text: String,
    destination: Option<serde_yaml::Value>,
    focus: bool,
}

fn property_key(key: &str) -> Option<&str> {
    if key.starts_with("formula.") || key.starts_with("file.") { return None; }
    Some(key.strip_prefix("note.").unwrap_or(key))
}

fn render_base(ui: &mut Ui, display: &BaseDisplay, destination: &mut Option<PathBuf>) {
    let mut last_group = None;
    if display.kind == "map" {
        let mapped: Vec<_> = display.rows.iter().filter_map(|row| {
            let pin = row.pin?;
            let detail = display.columns.iter().zip(&row.cells)
                .map(|(column, value)| format!("{column}: {value}")).collect::<Vec<_>>().join("\n");
            Some((row, pin, detail))
        }).collect();
        let pins = mapped.iter().map(|(row, pin, detail)| (*pin, row.title.as_str(), detail.as_str(), row.marker_color, row.marker_icon.as_deref()));
        if let Some(index) = super::knowledge_map::show(ui, pins, display.map_center, display.map_zoom, display.map_tiles.as_ref()) {
            *destination = Some(mapped[index].0.path.clone());
        }
    } else if display.kind == "kanban" {
        ui.horizontal_top(|ui| {
            let group_key = display.group_key.as_deref().and_then(property_key);
            for group in display.rows.chunk_by(|a, b| a.group == b.group) {
                let (_, drop) = ui.dnd_drop_zone::<PathBuf, _>(egui::Frame::new().inner_margin(8), |ui| {
                    ui.vertical(|ui| {
                    ui.set_width(180.0);
                    ui.strong(group[0].group.as_deref().filter(|name| !name.is_empty()).unwrap_or("Uncategorized"));
                    for row in group {
                        super::widgets::context_card(ui, |ui| {
                            ui.horizontal(|ui| {
                                if group_key.is_some() {
                                    let drag = ui.add(egui::Label::new("⠿").sense(egui::Sense::drag())).on_hover_text("Drag to move card");
                                    drag.dnd_set_drag_payload(row.path.clone());
                                }
                                if ui.link(&row.title).clicked() { *destination = Some(row.path.clone()); }
                            });
                            for (label, cell) in display.columns.iter().zip(&row.cells) { ui.weak(format!("{label}  {cell}")); }
                        });
                    }
                    });
                });
                if let Some(path) = drop && let Some(key) = group_key
                    && let Some(row) = display.rows.iter().find(|row| &row.path == path.as_ref())
                {
                    let value = group[0].properties.get(key).cloned().unwrap_or_default();
                    let edit = BaseEdit { path: row.path.clone(), key: key.into(),
                        old: row.properties.get(key).cloned().unwrap_or_default(),
                        text: group[0].group.clone().unwrap_or_default(), destination: Some(value), focus: false };
                    ui.data_mut(|data| data.insert_temp(egui::Id::new("base_drop_property"), edit));
                }
            }
        });
    } else if display.kind == "cards" || display.kind == "list" {
        for row in &display.rows {
            if row.group.as_ref() != last_group {
                ui.heading(row.group.as_deref().unwrap_or_default());
                last_group = row.group.as_ref();
            }
            super::widgets::context_card(ui, |ui| {
                if !display.hide_note && ui.link(&row.title).clicked() { *destination = Some(row.path.clone()); }
                for (label, value) in display.columns.iter().zip(&row.cells) { ui.label(format!("{label}  {value}")); }
            });
        }
    } else {
        if !matches!(display.kind.as_str(), "" | "table") {
            ui.weak("Rendering this layout as a table.");
        }
        egui::Grid::new("base_table").striped(true).show(ui, |ui| {
            if !display.hide_note { ui.strong("Note"); }
            for column in &display.columns { ui.strong(column); }
            ui.end_row();
            for row in &display.rows {
                if row.group.as_ref() != last_group {
                    ui.strong(row.group.as_deref().unwrap_or_default());
                    ui.end_row();
                    last_group = row.group.as_ref();
                }
                if !display.hide_note && ui.link(&row.title).clicked() { *destination = Some(row.path.clone()); }
                for (key, cell) in display.column_keys.iter().zip(&row.cells) {
                    if let Some(key) = property_key(key).filter(|_| !display.hide_note) {
                        let old = row.properties.get(key).cloned().unwrap_or_default();
                        if matches!(old, serde_yaml::Value::Null | serde_yaml::Value::String(_) | serde_yaml::Value::Bool(_) | serde_yaml::Value::Number(_)) {
                            if ui.link(if cell.is_empty() { "—" } else { cell }).on_hover_text("Edit note property").clicked() {
                                let edit = BaseEdit { path: row.path.clone(), key: key.into(), old, text: cell.clone(), destination: None, focus: true };
                                ui.data_mut(|data| data.insert_temp(egui::Id::new("base_edit_property"), edit));
                            }
                        } else { ui.label(cell); }
                    } else { ui.label(cell); }
                }
                ui.end_row();
            }
        });
    }
    if !display.summaries.is_empty() {
        ui.separator();
        ui.horizontal_wrapped(|ui| for (label, value) in &display.summaries {
            ui.label(format!("{label}  {value}"));
        });
    }
}

fn graph_layout(count: usize, edges: &[(usize, usize)]) -> Vec<Vec2> {
    let mut points: Vec<_> = (0..count).map(|index| {
        let distance = 0.6 * ((index + 1) as f32 / count as f32).sqrt();
        Vec2::angled(index as f32 * 2.399_963) * distance
    }).collect();
    let mut forces = vec![Vec2::ZERO; count];
    for _ in 0..36 {
        for (force, point) in forces.iter_mut().zip(&points) { *force = *point * -0.03; }
        for a in 0..count {
            for b in a + 1..count {
                let delta = points[a] - points[b];
                let push = delta * (0.001 / delta.length_sq().max(0.002));
                forces[a] += push;
                forces[b] -= push;
            }
        }
        for &(a, b) in edges {
            let delta = points[b] - points[a];
            let pull = delta * 0.08;
            forces[a] += pull;
            forces[b] -= pull;
        }
        for (point, force) in points.iter_mut().zip(&forces) {
            *point += *force * (0.08 / force.length().max(0.08));
        }
    }
    let extent = points.iter().map(|point| point.length()).fold(1.0, f32::max);
    for point in &mut points { *point /= extent; }
    points
}

fn show_graph(ui: &mut Ui, state: &VaultUi, height: f32) -> Option<PathBuf> {
    use egui::{Align2, FontId, Rect, Sense, Stroke};
    ui.strong("Vault graph");
    let nodes = &state.node_order[..state.graph_points.len()];
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), (height - 82.0).max(144.0)), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, card_fill().to_opaque());
    let radius = (rect.width().min(rect.height()) * 0.42).max(16.0);
    let place = |index: usize| rect.center() + state.graph_points[index] * radius;
    for &(from, to) in &state.graph_edges {
        painter.line_segment([place(from), place(to)], Stroke::new(1.0_f32, text_muted().gamma_multiply(0.42)));
    }
    let mut open = None;
    for (index, path) in nodes.iter().enumerate() {
        let pos = place(index);
        let note = &state.vault.index.markdown_notes[path];
        let hit = ui.interact(Rect::from_center_size(pos, Vec2::splat(20.0)), ui.id().with(path), Sense::click()).on_hover_text(&note.rel_path);
        let active = state.vault.active.as_ref().is_some_and(|draft| &draft.path == path);
        painter.circle_filled(pos, if hit.hovered() || active { 6.0 } else { 3.5 },
            if hit.hovered() || active { accent_color() } else { text_secondary() });
        if nodes.len() <= 30 || hit.hovered() {
            painter.text(pos + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, &note.title, FontId::proportional(12.0), text_primary());
        }
        if hit.clicked() { open = Some(path.clone()); }
    }
    if state.node_order.len() > nodes.len() { ui.weak(format!("Showing {} of {} notes", nodes.len(), state.node_order.len())); }
    open
}

fn extension(path: &Path, ext: &str) -> bool {
    path.extension().and_then(|value| value.to_str()).is_some_and(|value| value.eq_ignore_ascii_case(ext))
}

fn percent_decode(target: &str) -> String {
    let mut cursor = 0;
    let bytes = target.as_bytes();
    let mut output = Vec::new();
    while cursor < bytes.len() {
        if bytes[cursor] == b'%' && cursor + 2 < bytes.len()
            && let Some(high) = char::from(bytes[cursor + 1]).to_digit(16)
            && let Some(low) = char::from(bytes[cursor + 2]).to_digit(16)
        {
            output.push((16 * high + low) as u8);
            cursor += 3;
        } else {
            output.push(bytes[cursor]);
            cursor += 1;
        }
    }
    String::from_utf8(output).unwrap_or_else(|_| target.to_owned())
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn folders_keep_same_named_notes_separate_and_graph_positions_are_bounded() {
        let mut root = VaultFolder::default();
        root.insert("School/A/Notes.md", Path::new("a"));
        root.insert("School/B/Notes.md", Path::new("b"));
        assert_eq!(root.folders["School"].folders["A"].notes, [PathBuf::from("a")]);
        assert_eq!(root.folders["School"].folders["B"].notes, [PathBuf::from("b")]);

        let points = graph_layout(5, &[(0, 1), (1, 2), (2, 3), (3, 4)]);
        assert_eq!(points.len(), 5);
        assert!(points.iter().all(|point| point.is_finite() && point.length() <= 1.001));
        assert_ne!(points, graph_layout(5, &[]));
    }
}
