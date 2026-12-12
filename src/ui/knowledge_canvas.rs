//! Edit local JSON Canvas documents. Unknown fields survive a load/save round trip.

use std::{collections::BTreeMap, path::PathBuf};
use egui::{Color32, Id, Rect, Sense, Stroke, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::state::NoteSysApp;
use super::theme::*;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct Canvas {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Node {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    #[serde(flatten)]
    data: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Edge {
    id: String,
    from_node: String,
    to_node: String,
    #[serde(flatten)]
    data: BTreeMap<String, Value>,
}

#[derive(Clone)]
struct Editor {
    canvas: Canvas,
    path: Option<PathBuf>,
    baseline: Option<String>,
    selected: Option<usize>,
    link_from: Option<usize>,
    offset: Vec2,
    zoom: f32,
    dirty: bool,
}

impl Default for Editor {
    fn default() -> Self {
        Self { canvas: Canvas::default(), path: None, baseline: None, selected: None, link_from: None,
            offset: Vec2::new(24.0, 24.0), zoom: 1.0, dirty: false }
    }
}

impl Node {
    fn label_key(&self) -> &str {
        match self.kind.as_str() {
            "text" => "text",
            "file" => "file",
            "link" => "url",
            _ => "label",
        }
    }

    fn label(&self) -> &str {
        self.data.get(self.label_key()).and_then(Value::as_str).unwrap_or("")
    }
}

fn parse_canvas(content: &[u8]) -> Result<Canvas, String> {
    let canvas: Canvas = serde_json::from_slice(content).map_err(|error| error.to_string())?;
    if canvas.nodes.iter().map(|node| &node.id).collect::<std::collections::HashSet<_>>().len() != canvas.nodes.len() {
        return Err("Canvas contains duplicate card IDs.".into());
    }
    Ok(canvas)
}

fn read_editor(path: PathBuf) -> Result<Editor, String> {
    let raw = crate::engine::mounted_vault::read_text(&path)?;
    let canvas = parse_canvas(raw.as_bytes())?;
    Ok(Editor { canvas, path: Some(path), baseline: Some(raw), ..Editor::default() })
}

pub fn open_path(ui: &egui::Ui, path: PathBuf) -> Result<(), String> {
    let id = Id::new("knowledge_canvas_editor");
    if ui.data(|data| data.get_temp::<Editor>(id).is_some_and(|state| state.dirty)) {
        return Err("Open Canvas and save the current draft before switching files.".into());
    }
    let editor = read_editor(path)?;
    ui.data_mut(|data| data.insert_temp(id, editor));
    Ok(())
}

pub fn show(ui: &mut egui::Ui, app: &mut NoteSysApp, open: &mut bool) {
    if !*open { return; }
    let id = Id::new("knowledge_canvas_editor");
    let mut state = ui.data_mut(|data| data.remove_temp::<Editor>(id)).unwrap_or_default();
    let mut close = false;
    let max = ui.ctx().screen_rect().size() - Vec2::splat(56.0);
    super::surfaces::paint_modal_backdrop_blur(ui.ctx(), id, super::theme::is_dark());
    let modal = egui::Modal::new(id).show(ui.ctx(), |ui| {
        ui.set_width(max.x.clamp(240.0, 1280.0));
        ui.horizontal_wrapped(|ui| {
            ui.heading("Canvas");
            if ui.add_enabled(!state.dirty, egui::Button::new("Open…")).clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("JSON Canvas", &["canvas"]).pick_file()
            {
                match read_editor(path) {
                    Ok(editor) => state = editor,
                    Err(error) => app.notify(format!("Could not open Canvas: {error}")),
                }
            }
            if ui.add_enabled(!state.dirty, egui::Button::new("New")).clicked() {
                state = Editor::default();
            }
            let save = ui.button("Save").clicked();
            let save_as = ui.button("Save as…").clicked();
            if save || save_as {
                let mut path = state.path.clone();
                if save_as || path.is_none() {
                    let mut dialog = rfd::FileDialog::new().add_filter("JSON Canvas", &["canvas"]).set_file_name("Board.canvas");
                    if let Some(folder) = path.as_deref().and_then(std::path::Path::parent) {
                        dialog = dialog.set_directory(folder);
                    }
                    path = dialog.save_file();
                }
                if let Some(path) = path {
                    let result = (|| {
                        if state.path.as_ref() == Some(&path) && let Some(baseline) = &state.baseline
                            && crate::engine::mounted_vault::read_text(&path)? != *baseline
                        {
                            return Err("The Canvas changed on disk. Use Save as to keep your draft.".into());
                        }
                        let text = serde_json::to_string_pretty(&state.canvas).map_err(|error| error.to_string())?;
                        crate::model::archive::write_file_atomically(&path, text.as_bytes())?;
                        Ok::<_, String>(text)
                    })();
                    match result {
                        Ok(text) => { state.path = Some(path); state.baseline = Some(text); state.dirty = false; }
                        Err(error) => app.notify(format!("Could not save Canvas: {error}")),
                    }
                }
            }
            ui.menu_button("Add card", |ui| {
                for (kind, label) in [("text", "Text card"), ("file", "File reference"), ("link", "Link"), ("group", "Group")] {
                    if ui.button(label).clicked() {
                        let at = (Vec2::new(28.0, 28.0) - state.offset) / state.zoom;
                        state.canvas.nodes.push(Node {
                            id: Uuid::new_v4().simple().to_string(), kind: kind.into(),
                            x: at.x.round() as i32, y: at.y.round() as i32, width: 200, height: 120,
                            data: BTreeMap::new(),
                        });
                        state.selected = Some(state.canvas.nodes.len() - 1);
                        state.dirty = true;
                        ui.close_menu();
                    }
                }
            });
            if ui.button("Done").clicked() {
                close = true;
            }
            if state.dirty { ui.weak("Unsaved changes"); }
        });

        let mut delete = None;
        if let Some(index) = state.selected {
            let node = &mut state.canvas.nodes[index];
            let mut label = node.label().to_owned();
            let key = node.label_key().to_owned();
            if ui.add(egui::TextEdit::multiline(&mut label).desired_rows(2).hint_text(&key)).changed() {
                node.data.insert(key, Value::String(label));
                state.dirty = true;
            }
            ui.horizontal_wrapped(|ui| {
                state.dirty |= ui.add(egui::DragValue::new(&mut node.width).range(32..=5000).prefix("Width ")).changed();
                state.dirty |= ui.add(egui::DragValue::new(&mut node.height).range(32..=5000).prefix("Height ")).changed();
                if ui.button("Connect to…").clicked() { state.link_from = Some(index); }
                if ui.button("Disconnect card").clicked() {
                    let before = state.canvas.edges.len();
                    state.canvas.edges.retain(|edge| edge.from_node != node.id && edge.to_node != node.id);
                    state.dirty |= before != state.canvas.edges.len();
                }
                if ui.button("Delete card").clicked() {
                    state.canvas.edges.retain(|edge| edge.from_node != node.id && edge.to_node != node.id);
                    delete = Some(index);
                }
            });
        }
        if let Some(index) = delete {
            state.canvas.nodes.remove(index);
            state.selected = None;
            state.link_from = None;
            state.dirty = true;
        }
        if state.link_from.is_some() { ui.weak("Click the destination card."); }
        ui.weak("Drag a card to move it. Drag the background to pan. Scroll to zoom.");
        let (viewport, background) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), (max.y - 230.0).clamp(150.0, 760.0)), Sense::drag(),
        );
        if background.dragged() { state.offset += ui.input(|input| input.pointer.delta()); }
        if background.hovered() {
            let (scroll, pointer) = ui.input(|input| (input.smooth_scroll_delta.y, input.pointer.hover_pos()));
            if scroll != 0.0 && let Some(pointer) = pointer {
                let anchor = pointer - viewport.min;
                let zoom = (state.zoom * (scroll * 0.003).exp()).clamp(0.18, 3.5);
                state.offset = anchor - (anchor - state.offset) * (zoom / state.zoom);
                state.zoom = zoom;
            }
        }
        let painter = ui.painter_at(viewport);
        painter.rect_filled(viewport, 8.0, fill_soft());
        let origin = viewport.min + state.offset;
        let zoom = state.zoom;
        let bounds = |node: &Node| Rect::from_min_size(
            origin + Vec2::new(node.x as f32, node.y as f32) * zoom,
            Vec2::new(node.width.max(1) as f32, node.height.max(1) as f32) * zoom,
        );
        let positions: std::collections::HashMap<_, _> = state.canvas.nodes.iter()
            .map(|node| (node.id.as_str(), bounds(node))).collect();
        for edge in &state.canvas.edges {
            if let (Some(from), Some(to)) = (positions.get(edge.from_node.as_str()), positions.get(edge.to_node.as_str())) {
                painter.line_segment([from.right_center(), to.left_center()], Stroke::new(1.5_f32, accent_color()));
            }
        }
        let mut select = None;
        for (index, node) in state.canvas.nodes.iter_mut().enumerate() {
            let rect = bounds(node);
            if !rect.intersects(viewport) { continue; }
            let response = ui.interact(rect.intersect(viewport), id.with(&node.id), Sense::click_and_drag());
            if response.dragged() {
                let delta = ui.input(|input| input.pointer.delta()) / zoom;
                node.x = node.x.saturating_add(delta.x.round() as i32);
                node.y = node.y.saturating_add(delta.y.round() as i32);
                state.dirty = true;
            }
            if response.clicked() || response.drag_started() { select = Some(index); }
            let selected = state.selected == Some(index);
            painter.rect_filled(rect, 7.0, if node.kind == "group" { Color32::TRANSPARENT } else { card_fill() });
            if selected || node.kind == "group" {
                painter.rect_stroke(rect, 7.0, Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
            }
            let title = if node.label().is_empty() { node.kind.as_str() } else { node.label() };
            let text = painter.layout(title.to_owned(), egui::FontId::proportional((13.0 * zoom).clamp(8.0, 22.0)),
                text_primary(), (rect.width() - 12.0).max(4.0));
            painter.with_clip_rect(rect.shrink(3.0)).galley(rect.min + Vec2::splat(6.0), text, text_primary());
        }
        if let Some(index) = select {
            if let Some(from) = state.link_from.take() && from != index {
                let (source, destination) = (&state.canvas.nodes[from].id, &state.canvas.nodes[index].id);
                if !state.canvas.edges.iter().any(|edge| &edge.from_node == source && &edge.to_node == destination) {
                    state.canvas.edges.push(Edge {
                        id: Uuid::new_v4().simple().to_string(), from_node: source.clone(),
                        to_node: destination.clone(), data: BTreeMap::new(),
                    });
                    state.dirty = true;
                }
            }
            state.selected = Some(index);
        }
    });
    *open = !(close || modal.should_close());
    ui.data_mut(|data| data.insert_temp(id, state));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_round_trip_preserves_external_card_and_edge_fields() {
        let original = br##"{"nodes":[{"id":"a","type":"file","x":0,"y":0,"width":160,"height":80,"file":"archive.pdf","subpath":"#page=1","color":"2"}],"edges":[{"id":"e","fromNode":"a","toNode":"a","fromSide":"right"}],"metadata":{"version":1}}"##;
        let mut canvas = parse_canvas(original).unwrap();
        canvas.nodes[0].x = 12;
        let saved = serde_json::to_value(&canvas).unwrap();
        assert_eq!(saved["nodes"][0]["subpath"], "#page=1");
        assert_eq!(saved["nodes"][0]["x"], 12);
        assert_eq!(saved["edges"][0]["fromSide"], "right");
        assert_eq!(saved["metadata"]["version"], 1);
    }
}

/// Two-way live Document-to-Whiteboard projection record (C015/C018/G040):
/// References a canonical `(notebook_id, page_index, block_id)` so editing a spatial card edits
/// the source document block live without copying content.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LiveBoardProjection {
    pub board_id: uuid::Uuid,
    pub notebook_id: uuid::Uuid,
    pub page_index: usize,
    pub block_id: uuid::Uuid,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Synchronize a live board edit back into the authoritative `PageBlock` in `open_docs` (zero duplication).
pub fn write_through_live_projection(
    open_docs: &mut [super::state::OpenDocument],
    proj: &LiveBoardProjection,
    new_text: &str,
) -> bool {
    if let Some(doc) = open_docs.iter_mut().find(|d| d.notebook.id == proj.notebook_id)
        && let Some(pg) = doc.notebook.pages.get_mut(proj.page_index)
        && let Some(blk) = pg.blocks.iter_mut().find(|b| b.id == proj.block_id)
    {
        if blk.text != new_text {
            blk.text = new_text.to_string();
            doc.notebook.touch();
            doc.dirty = true;
        }
        return true;
    }
    false
}
