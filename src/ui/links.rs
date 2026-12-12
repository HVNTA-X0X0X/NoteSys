//! Obsidian-style Workspace Links, Backlinks, Graph View, Live Vault Indexing,
//! YAML Frontmatter Editor, and JSON Canvas Export.

use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;
use egui::{Pos2, Sense, Stroke, Vec2, vec2};
use super::{state::NoteSysApp, theme::*};
use crate::engine::vault::{VaultIndex, export_json_canvas, serialize_frontmatter};

#[derive(Default)]
struct Node {
    id: Uuid,
    title: String,
    targets: Vec<usize>,
    sources: Vec<usize>,
    missing: Vec<String>,
    mentions: Vec<usize>,
}

#[derive(Default)]
pub struct Links {
    pub open: bool,
    nodes: Vec<Node>,
    selected: Option<usize>,
    pub(super) local: bool,
    pub(super) filter: String,
    zoom: f32,
    pan: Vec2,
    workspace: String,
    pub vault: VaultIndex,
    pub(super) new_fm_key: String,
    pub(super) new_fm_val: String,
}

fn targets(source: &str) -> BTreeSet<String> {
    source
        .split("[[")
        .skip(1)
        .filter_map(|part| {
            let (link, _) = part.split_once("]]")?;
            if link.contains(['\n', '\r']) {
                return None;
            }
            let title = link.split(['|', '#']).next()?.trim();
            (!title.is_empty()).then(|| title.to_string())
        })
        .collect()
}

impl Links {
    pub fn rebuild(app: &mut NoteSysApp) {
        let workspace = app.library.active_workspace.clone();
        let notes: Vec<_> = app
            .library
            .notebooks
            .iter()
            .filter(|n| !n.trashed && !n.locked && n.workspace == workspace)
            .collect();
        let mut by_title = BTreeMap::<String, Vec<usize>>::new();
        let mut nodes: Vec<Node> = notes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                by_title.entry(n.title.to_lowercase()).or_default().push(i);
                Node { id: n.id, title: n.title.clone(), ..Default::default() }
            })
            .collect();
        for (i, note) in notes.iter().enumerate() {
            let links = if let Some(doc) = app.open_docs.iter().find(|d| d.notebook.id == note.id) {
                let mut links = targets(&doc.notebook.flow_text);
                for page in &doc.notebook.pages {
                    links.extend(targets(&page.searchable_text()));
                }
                links
            } else {
                targets(&note.search_corpus)
            };
            let mut edges = BTreeSet::new();
            for title in links {
                match by_title.get(&title.to_lowercase()).map(Vec::as_slice) {
                    Some([j]) => {
                        edges.insert(*j);
                    }
                    _ => nodes[i].missing.push(title),
                }
            }
            for &j in &edges {
                nodes[j].sources.push(i);
            }
            nodes[i].targets.extend(edges);
        }
        let mut names = BTreeMap::<String, usize>::new();
        for (title, indices) in &by_title {
            if let [i] = indices.as_slice() {
                names.insert(title.clone(), *i);
            }
        }
        if !names.is_empty() {
            let escaped: Vec<_> = names.keys().map(|title| regex::escape(title)).collect();
            if let Ok(pattern) = regex::RegexBuilder::new(&format!(r"\b(?:{})\b", escaped.join("|")))
                .size_limit(2 * 1024 * 1024)
                .build()
            {
                for (i, note) in notes.iter().enumerate() {
                    let text = note.search_corpus.to_lowercase();
                    let found: BTreeSet<_> = pattern.find_iter(&text).filter_map(|m| names.get(m.as_str()).copied()).collect();
                    for j in found {
                        if j != i && !nodes[i].targets.contains(&j) {
                            nodes[j].mentions.push(i);
                        }
                    }
                }
            }
        }
        let selected_id = app
            .links
            .selected
            .and_then(|i| app.links.nodes.get(i))
            .map(|n| n.id)
            .or_else(|| app.active_doc().map(|d| d.notebook.id));
        app.links.selected = selected_id.and_then(|id| nodes.iter().position(|n| n.id == id)).or((!nodes.is_empty()).then_some(0));
        app.links.nodes = nodes;
        app.links.workspace = workspace;
        if !app.links.open {
            app.links.pan = Vec2::ZERO;
            app.links.zoom = 1.0;
        }
        app.links.open = true;
    }

    pub fn show(app: &mut NoteSysApp, ctx: &egui::Context) {
        if !app.links.open {
            return;
        }
        let allowed: BTreeSet<_> = app
            .library
            .notebooks
            .iter()
            .filter(|n| !n.trashed && !n.locked && n.workspace == app.library.active_workspace)
            .map(|n| n.id)
            .collect();
        if app.links.workspace != app.library.active_workspace || app.links.nodes.iter().any(|node| !allowed.contains(&node.id)) {
            Self::rebuild(app);
        }

        let mut open = true;
        let mut refresh = false;
        let mut jump = None;
        let mut export_canvas = false;
        let mut frontmatter_edit: Option<(String, String)> = None;
        let mut fm_delete: Option<String> = None;

        let active_fm = app.active_doc().map(|d| d.notebook.frontmatter.clone()).unwrap_or_default();

        super::sheets::show_native_sheet(ctx, "notesys_links_sheet", "Links & Graph", &mut open, 760.0, |ui| {
            let state = &mut app.links;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut state.local, false, "Workspace graph");
                ui.selectable_value(&mut state.local, true, "Local graph");
                refresh = ui.button("Refresh").clicked();
                if ui.button("Index Vault Folder…").clicked() && let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    let count = state.vault.scan_dir(&dir);
                    state.filter.clear();
                    let _ = count;
                }
                if ui.button("Export JSON Canvas (.canvas)").clicked() {
                    export_canvas = true;
                }
            });
            if state.vault.last_scan_files > 0 {
                ui.weak(format!(
                    "Indexed vault: {} Markdown notes, {} attachment names",
                    state.vault.markdown_notes.len(),
                    state.vault.attachments.len()
                ));
                if !state.filter.trim().is_empty()
                    && let Some(resolved) = state.vault.resolve_target(&state.filter)
                {
                    if let Some(ent) = state.vault.markdown_notes.get(&resolved) {
                        ui.label(format!(
                            "Vault hit: {} ({}) · stem={} · aliases={:?} · tags={:?} · links={} @ {}",
                            ent.title,
                            ent.rel_path,
                            ent.stem,
                            ent.aliases,
                            ent.tags,
                            ent.links.len(),
                            ent.path.display()
                        ));
                    } else {
                        ui.weak(format!("Attachment resolved: {}", resolved.display()));
                    }
                }
            }
            if state.nodes.is_empty() {
                ui.label("No unlocked notebooks in this workspace.");
                return;
            }
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut state.filter).hint_text("Find notebook…").desired_width(155.0));
                ui.add(super::widgets::LiquidSlider::new(&mut state.zoom, 0.4..=3.0).fixed_decimals(2).text("Zoom").width(108.0));
            });
            let needle = state.filter.trim().to_lowercase();
            if !needle.is_empty() {
                egui::ScrollArea::vertical().id_salt("link-find").max_height(90.0).show(ui, |ui| {
                    for (i, n) in state.nodes.iter().enumerate().filter(|(_, n)| n.title.to_lowercase().contains(&needle)) {
                        if ui.selectable_label(state.selected == Some(i), &n.title).clicked() {
                            state.selected = Some(i);
                        }
                    }
                });
            }
            let visible: Vec<usize> = (0..state.nodes.len())
                .filter(|&i| {
                    !state.local
                        || state.selected.is_some_and(|sel| {
                            i == sel || state.nodes[sel].targets.contains(&i) || state.nodes[sel].sources.contains(&i)
                        })
                })
                .collect();
            let (r, drag) = ui.allocate_exact_size(vec2(ui.available_width(), 200.0), Sense::click_and_drag());
            if drag.dragged() {
                state.pan += ui.input(|i| i.pointer.delta());
            }
            let center = r.center() + state.pan;
            let radius = if visible.len() == 1 { 0.0 } else { (visible.len() as f32 * 4.0).clamp(72.0, 600.0) * state.zoom };
            let points: BTreeMap<usize, Pos2> = visible
                .iter()
                .enumerate()
                .map(|(k, &i)| {
                    let a = k as f32 * std::f32::consts::TAU / visible.len() as f32;
                    (i, center + vec2(a.cos(), a.sin()) * radius)
                })
                .collect();
            let painter = ui.painter_at(r);
            for (&i, &p) in &points {
                for j in &state.nodes[i].targets {
                    if let Some(&q) = points.get(j) {
                        painter.line_segment([p, q], Stroke::new(1_f32, border_subtle()));
                    }
                }
            }
            for (&i, &p) in &points {
                let hover = drag.hover_pos().is_some_and(|cursor| cursor.distance(p) <= 11.0);
                if hover && drag.clicked() {
                    state.selected = Some(i);
                }
                let selected = state.selected == Some(i);
                painter.circle_filled(p, if selected { 6.0 } else { 4.0 }, if selected { accent_color() } else { text_secondary() });
                if selected || hover || visible.len() <= 8 {
                    painter.text(p + vec2(0.0, 8.0), egui::Align2::CENTER_TOP, &state.nodes[i].title, egui::FontId::proportional(12.0), text_primary());
                }
            }
            if let Some(i) = state.selected {
                let node = &state.nodes[i];
                ui.horizontal(|ui| {
                    ui.strong(&node.title);
                    if ui.button("Open notebook").clicked() {
                        jump = Some(node.id);
                    }
                });
                let mut select = None;
                egui::ScrollArea::vertical().id_salt("graph-neighbours").max_height(110.0).show(ui, |ui| {
                    for (label, links) in [("Links", &node.targets), ("Backlinks", &node.sources), ("Unlinked mentions", &node.mentions)] {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!("{label} ({})", links.len()));
                            for &j in links {
                                if ui.link(&state.nodes[j].title).clicked() {
                                    select = Some(j);
                                }
                            }
                        });
                    }
                    for title in &node.missing {
                        ui.weak(format!("Unresolved · {title}"));
                    }
                });
                if let Some(j) = select {
                    state.selected = Some(j);
                }
            }

            ui.separator();
            egui::CollapsingHeader::new("YAML Frontmatter (Active Notebook)").show(ui, |ui| {
                for (k, v) in &active_fm {
                    ui.horizontal(|ui| {
                        ui.strong(format!("{k}:"));
                        ui.label(v);
                        if ui.small_button("×").clicked() {
                            fm_delete = Some(k.clone());
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.new_fm_key).hint_text("key").desired_width(110.0));
                    ui.add(egui::TextEdit::singleline(&mut state.new_fm_val).hint_text("value or tag1, tag2").desired_width(180.0));
                    if ui.button("Set Property").clicked() && !state.new_fm_key.trim().is_empty() {
                        frontmatter_edit = Some((state.new_fm_key.trim().to_string(), state.new_fm_val.trim().to_string()));
                        state.new_fm_key.clear();
                        state.new_fm_val.clear();
                    }
                });
            });
        });

        app.links.open = open && jump.is_none();
        if let Some((k, v)) = frontmatter_edit && let Some(doc) = app.active_doc_mut() {
            doc.notebook.frontmatter.insert(k, v);
            doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
            doc.dirty = true;
            doc.notebook.touch();
        }
        if let Some(k) = fm_delete && let Some(doc) = app.active_doc_mut() {
            doc.notebook.frontmatter.remove(&k);
            doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
            doc.dirty = true;
            doc.notebook.touch();
        }
        if export_canvas && let Some(doc) = app.active_doc() {
            match export_json_canvas(&doc.notebook) {
                Ok(json) => {
                    if let Some(dest) = rfd::FileDialog::new().set_file_name(format!("{}.canvas", doc.notebook.title)).save_file() {
                        match std::fs::write(&dest, json) {
                            Ok(()) => app.notify(format!("Exported JSON Canvas: {}", dest.display())),
                            Err(e) => app.notify(format!("Export failed: {e}")),
                        }
                    }
                }
                Err(e) => app.notify(e),
            }
        }
        if refresh {
            Self::rebuild(app);
        }
        if let Some(id) = jump {
            app.open_notebook_by_id(id, None);
        }
    }

    /// Render Links & Graph directly inside the unified NoteSys Knowledge sheet.
    pub fn show_embedded(ui: &mut egui::Ui, app: &mut NoteSysApp) {
        let mut refresh = false;
        let mut jump = None;
        let mut export_canvas = false;
        let mut frontmatter_edit: Option<(String, String)> = None;
        let mut fm_delete: Option<String> = None;
        let active_fm = app.active_doc().map(|d| d.notebook.frontmatter.clone()).unwrap_or_default();

        let active_id = app.active_doc().map(|d| d.notebook.id);
        {
            let state = &mut app.links;
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut state.local, false, "Workspace graph");
                ui.selectable_value(&mut state.local, true, "Local graph");
                refresh = ui.button("Refresh").clicked();
                if ui.button("Index Folder…").clicked() && let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    let _ = state.vault.scan_dir(&dir);
                    state.filter.clear();
                }
                if ui.button("Export Canvas (.canvas)").clicked() {
                    export_canvas = true;
                }
            });
            if state.vault.last_scan_files > 0 {
                ui.weak(format!(
                    "Indexed folder: {} Markdown notes, {} attachments",
                    state.vault.markdown_notes.len(),
                    state.vault.attachments.len()
                ));
            }
            ui.horizontal(|ui| {
                ui.label("Filter");
                ui.add(egui::TextEdit::singleline(&mut state.filter).hint_text("title, #tag, or [[link]]…"));
            });
            ui.add_space(6.0);
            let needle = state.filter.trim().to_ascii_lowercase();
            let focus = if state.local { active_id } else { None };
            let mut visible: Vec<usize> = (0..state.nodes.len())
                .filter(|&i| {
                    let n = &state.nodes[i];
                    let text_ok = needle.is_empty() || n.title.to_ascii_lowercase().contains(&needle);
                    let scope_ok = focus.is_none_or(|f| n.id == f || n.targets.iter().chain(&n.sources).any(|&neighbor| state.nodes[neighbor].id == f));
                    text_ok && scope_ok
                })
                .collect();
            if visible.is_empty() && !state.nodes.is_empty() {
                visible.push(0);
            }
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 240.0), Sense::hover());
            let painter = ui.painter_at(rect);
            painter.rect_filled(rect, 10.0, fill_soft());
            let center = rect.center();
            let radius = (rect.width().min(rect.height()) * 0.36).max(32.0);
            let count = visible.len().max(1);
            let mut pos_map = std::collections::HashMap::with_capacity(visible.len());
            for (k, &ni) in visible.iter().enumerate() {
                let ang = std::f32::consts::TAU * (k as f32) / (count as f32);
                let p = Pos2::new(center.x + radius * ang.cos(), center.y + radius * ang.sin());
                pos_map.insert(ni, p);
            }
            for (&index, &position) in &pos_map {
                for target in &state.nodes[index].targets {
                    if let Some(&end) = pos_map.get(target) {
                        painter.line_segment([position, end], Stroke::new(1.2_f32, border_subtle()));
                    }
                }
            }
            for &ni in &visible {
                if let Some(&p) = pos_map.get(&ni) {
                    let n = &state.nodes[ni];
                    let is_active = focus == Some(n.id);
                    painter.circle_filled(p, if is_active { 7.0 } else { 5.0 }, if is_active { accent_color() } else { text_secondary() });
                    painter.text(p + Vec2::new(0.0, 14.0), egui::Align2::CENTER_TOP, &n.title, egui::FontId::proportional(11.5), text_primary());
                }
            }
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for &ni in &visible {
                    let n = &state.nodes[ni];
                    if ui.small_button(&n.title).clicked() {
                        jump = Some(n.id);
                    }
                }
            });
            ui.add_space(8.0);
            egui::CollapsingHeader::new("Document Properties").id_salt("kb_frontmatter").show(ui, |ui| {
                for (k, v) in &active_fm {
                    ui.horizontal(|ui| {
                        ui.strong(k);
                        ui.label(v);
                        if ui.small_button("×").clicked() {
                            fm_delete = Some(k.clone());
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut state.new_fm_key).hint_text("key").desired_width(110.0));
                    ui.add(egui::TextEdit::singleline(&mut state.new_fm_val).hint_text("value or tag1, tag2").desired_width(180.0));
                    if ui.button("Set Property").clicked() && !state.new_fm_key.trim().is_empty() {
                        frontmatter_edit = Some((state.new_fm_key.trim().to_string(), state.new_fm_val.trim().to_string()));
                        state.new_fm_key.clear();
                        state.new_fm_val.clear();
                    }
                });
            });
        }

        if let Some((k, v)) = frontmatter_edit && let Some(doc) = app.active_doc_mut() {
            doc.notebook.frontmatter.insert(k, v);
            doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
            doc.dirty = true;
            doc.notebook.touch();
        }
        if let Some(k) = fm_delete && let Some(doc) = app.active_doc_mut() {
            doc.notebook.frontmatter.remove(&k);
            doc.notebook.yaml_raw = serialize_frontmatter(&doc.notebook.frontmatter, &doc.notebook.yaml_raw);
            doc.dirty = true;
            doc.notebook.touch();
        }
        if export_canvas && let Some(doc) = app.active_doc() {
            match export_json_canvas(&doc.notebook) {
                Ok(json) => {
                    if let Some(dest) = rfd::FileDialog::new().set_file_name(format!("{}.canvas", doc.notebook.title)).save_file() {
                        match std::fs::write(&dest, json) {
                            Ok(()) => app.notify(format!("Exported Canvas: {}", dest.display())),
                            Err(e) => app.notify(format!("Export failed: {e}")),
                        }
                    }
                }
                Err(e) => app.notify(e),
            }
        }
        if refresh {
            Self::rebuild(app);
            app.links.open = false;
        }
        if let Some(id) = jump {
            app.open_notebook_by_id(id, None);
            app.knowledge_open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn links_ignore_aliases_and_anchors_and_deduplicate() {
        let parsed = targets("[[ Energy | title ]] [[Energy#Potential]] [[Äpfel]] [[broken\nline]] [[unfinished");
        assert_eq!(parsed.into_iter().collect::<Vec<_>>(), ["Energy", "Äpfel"]);
    }
}
