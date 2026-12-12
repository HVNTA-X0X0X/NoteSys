//! Obsidian-style workspace engine: inline `[[wikilinks]]` + embeds `![[...]]`,
//! full YAML frontmatter parse/serialize preserving unknown keys, live incremental vault indexing,
//! shortest-path / relative attachment resolution, and JSON Canvas 1.0 export.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::document::Notebook;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiLinkRef {
    pub raw: String,
    pub target: String,
    pub heading: Option<String>,
    pub alias: Option<String>,
    pub is_embed: bool,
}

impl WikiLinkRef {
    pub fn display_text(&self) -> String {
        if let Some(a) = &self.alias
            && !a.is_empty()
        {
            return a.clone();
        }
        if let Some(h) = &self.heading
            && !h.is_empty()
        {
            return format!("{} › {}", self.target, h);
        }
        self.target.clone()
    }
}

/// Extract all Obsidian `[[Target|Alias]]`, `[[Target#Heading]]`, and `![[embed.png]]` links.
pub fn parse_wikilinks(source: &str) -> Vec<WikiLinkRef> {
    let mut out = Vec::new();
    let bytes = source.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        let is_embed = bytes[i] == b'!' && source[i + 1..].starts_with("[[");
        let start_brackets = if is_embed { i + 1 } else if bytes[i..].starts_with(b"[[") { i } else { i += 1; continue; };
        let inner_start = start_brackets + 2;
        if let Some(rel_end) = source[inner_start..].find("]]") {
            let inner = &source[inner_start..inner_start + rel_end];
            if !inner.contains(['\n', '\r']) && !inner.trim().is_empty() {
                let (before_pipe, alias) = match inner.split_once('|') {
                    Some((a, b)) => (a, Some(b.trim().to_string())),
                    None => (inner, None),
                };
                let (target, heading) = match before_pipe.split_once('#') {
                    Some((t, h)) => (t.trim().to_string(), Some(h.trim().to_string())),
                    None => (before_pipe.trim().to_string(), None),
                };
                if !target.is_empty() {
                    out.push(WikiLinkRef {
                        raw: source[if is_embed { i } else { start_brackets }..inner_start + rel_end + 2].to_string(),
                        target,
                        heading,
                        alias,
                        is_embed,
                    });
                }
                i = inner_start + rel_end + 2;
                continue;
            }
        }
        i = inner_start;
    }
    out
}

/// Split YAML frontmatter (`---\n...\n---\n`) from Markdown body, returning parsed KV map, raw YAML, and body.
pub fn parse_frontmatter(md: &str) -> (BTreeMap<String, String>, String, &str) {
    let trimmed = md.trim_start_matches('\u{feff}');
    if let Some(after_open) = trimmed.strip_prefix("---\n").or_else(|| trimmed.strip_prefix("---\r\n")) {
        let mut offset = 0;
        for line in after_open.split_inclusive('\n') {
            if line.trim_end_matches(['\r', '\n']) == "---" {
                let raw = after_open[..offset].trim_end_matches(['\r', '\n']).replace("\r\n", "\n");
                let map = parse_yaml_kv(&raw);
                return (map, raw, &after_open[offset + line.len()..]);
            }
            offset += line.len();
        }
    }
    (BTreeMap::new(), String::new(), md)
}

fn parse_yaml_kv(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut cur_list_key: Option<String> = None;
    let mut cur_list_vals: Vec<String> = Vec::new();

    let flush = |k: &mut Option<String>, vals: &mut Vec<String>, map: &mut BTreeMap<String, String>| {
        if let Some(key) = k.take()
            && !vals.is_empty()
        {
            map.insert(key, vals.join(", "));
            vals.clear();
        }
    };

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') { continue; }
        if let Some(item) = t.strip_prefix("- ")
            && cur_list_key.is_some()
        {
            cur_list_vals.push(item.trim().trim_matches('"').trim_matches('\'').to_string());
            continue;
        }
        flush(&mut cur_list_key, &mut cur_list_vals, &mut map);
        if let Some((k, v)) = t.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim();
            if val.is_empty() {
                cur_list_key = Some(key);
            } else if val.starts_with('[') && val.ends_with(']') {
                let inner = &val[1..val.len() - 1];
                let items: Vec<String> = inner.split(',').map(|s| s.trim().trim_matches('"').trim_matches('\'').to_string()).filter(|s| !s.is_empty()).collect();
                map.insert(key, items.join(", "));
            } else {
                map.insert(key, val.trim_matches('"').trim_matches('\'').to_string());
            }
        }
    }
    flush(&mut cur_list_key, &mut cur_list_vals, &mut map);
    map
}

/// Serialize frontmatter back into valid YAML, updating or inserting modified scalar/list fields.
pub fn serialize_frontmatter(map: &BTreeMap<String, String>, existing_raw: &str) -> String {
    if map.is_empty() && existing_raw.trim().is_empty() {
        return String::new();
    }
    let mut seen = BTreeSet::new();
    let mut lines = Vec::new();
    for line in existing_raw.lines() {
        if let Some((k, _)) = line.split_once(':')
            && !line.starts_with(' ')
            && !line.starts_with('\t')
        {
            let key = k.trim();
            if let Some(val) = map.get(key) {
                lines.push(format_yaml_entry(key, val));
                seen.insert(key.to_string());
                continue;
            }
        }
        if !line.trim().starts_with("- ") {
            lines.push(line.to_string());
        }
    }
    for (k, v) in map {
        if !seen.contains(k) {
            lines.push(format_yaml_entry(k, v));
        }
    }
    format!("---\n{}\n---\n", lines.join("\n"))
}

fn format_yaml_entry(k: &str, v: &str) -> String {
    if matches!(k, "tags" | "aliases") || v.contains(", ") {
        let items: Vec<String> = v.split(',').map(|s| format!("\"{}\"", s.trim().trim_matches('"'))).filter(|s| s != "\"\"").collect();
        format!("{k}: [{}]", items.join(", "))
    } else if v.contains(':') || v.contains('#') {
        format!("{k}: \"{}\"", v.replace('"', "\\\""))
    } else {
        format!("{k}: {v}")
    }
}

#[derive(Debug, Clone)]
pub struct VaultFileEntry {
    pub path: PathBuf,
    pub rel_path: String,
    pub stem: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub links: Vec<WikiLinkRef>,
    pub properties: BTreeMap<String, String>,
    pub tasks: Vec<(usize, String, bool, Option<chrono::NaiveDate>)>,
    pub search_body: String,
    pub(super) search_names: [String; 3],
    pub(super) search_tags: Vec<String>,
    pub(super) search_aliases: Vec<String>,
    pub preview: String,
    pub typed_properties: BTreeMap<String, serde_yaml::Value>,
    modified: Option<SystemTime>,
    size: u64,
}

impl VaultFileEntry {
    pub fn size_bytes(&self) -> u64 { self.size }
}

#[derive(Debug, Default)]
pub struct VaultIndex {
    pub root: Option<PathBuf>,
    pub markdown_notes: BTreeMap<PathBuf, VaultFileEntry>,
    pub attachments: BTreeMap<String, Vec<PathBuf>>,
    pub last_scan_files: usize,
}

impl VaultIndex {
    pub fn scan_dir(&mut self, dir: &Path) -> usize {
        let Ok(root) = dir.canonicalize() else { return 0 };
        let dir = root.as_path();
        self.root = Some(root.clone());
        use rayon::prelude::*;
        let mut live_md = BTreeSet::new();
        let mut changed_md = Vec::new();
        self.attachments.clear();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(current) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&current) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|value| value.to_str()) else { continue };
                let Ok(kind) = entry.file_type() else { continue };
                if name.starts_with('.') || kind.is_symlink() || !path.canonicalize().is_ok_and(|actual| actual == path) {
                    continue;
                }
                if kind.is_dir() {
                    stack.push(path);
                } else if kind.is_file() && super::mounted_vault::is_markdown(&path) {
                    let Ok(info) = entry.metadata() else { continue };
                    let unchanged = self.markdown_notes.get(&path).is_some_and(|note| {
                        note.modified == info.modified().ok() && note.size == info.len()
                    });
                    if unchanged {
                        live_md.insert(path);
                    } else {
                        changed_md.push((path, info.modified().ok(), info.len()));
                    }
                } else if kind.is_file() {
                    self.attachments.entry(name.to_lowercase()).or_default().push(path);
                }
            }
        }
        let parsed: Vec<(PathBuf, VaultFileEntry)> = changed_md
            .into_par_iter()
            .filter_map(|(path, modified, size)| {
                let text = super::mounted_vault::read_text(&path).ok()?;
                let entry = build_vault_entry(dir, &path, &text, modified, size);
                Some((path, entry))
            })
            .collect();
        for (path, entry) in parsed {
            live_md.insert(path.clone());
            self.markdown_notes.insert(path, entry);
        }
        self.markdown_notes.retain(|path, _| live_md.contains(path));
        for paths in self.attachments.values_mut() {
            paths.sort();
        }
        self.last_scan_files = self.markdown_notes.len() + self.attachments.values().map(Vec::len).sum::<usize>();
        self.last_scan_files
    }

    pub fn index_note(&mut self, root: &Path, path: &Path, text: &str) {
        let info = std::fs::metadata(path).ok();
        let entry = build_vault_entry(
            root,
            path,
            text,
            info.as_ref().and_then(|meta| meta.modified().ok()),
            info.map_or(0, |meta| meta.len()),
        );
        self.markdown_notes.insert(path.to_owned(), entry);
    }

    pub fn resolve_target(&self, query: &str) -> Option<PathBuf> {
        self.resolve_from(None, query)
    }

    pub fn resolve_from(&self, source: Option<&Path>, query: &str) -> Option<PathBuf> {
        let root = self.root.as_ref()?;
        let query = query.trim().trim_start_matches('/');
        if query.is_empty() { return None; }
        let relative = Path::new(query);
        let candidate = source.and_then(Path::parent).unwrap_or(root).join(relative);
        let markdown = candidate.file_name().map(|name| {
            let mut name = name.to_os_string();
            name.push(".md");
            candidate.with_file_name(name)
        });
        for path in std::iter::once(candidate).chain(markdown) {
            if let Ok(actual) = path.canonicalize()
                && actual.starts_with(root)
                && (self.markdown_notes.contains_key(&actual) || self.attachments.values().any(|paths| paths.contains(&actual)))
            {
                return Some(actual);
            }
        }
        let query = query.replace('\\', "/").to_lowercase();
        let find = |predicate: &dyn Fn(&VaultFileEntry) -> bool| {
            self.markdown_notes.values().filter(|note| predicate(note)).min_by_key(|note| (note.path.components().count(), &note.path))
                .map(|note| note.path.clone())
        };
        if let Some(path) = find(&|note| {
            let relative = note.search_names[0].as_str();
            relative == query || relative.strip_suffix(".md") == Some(query.as_str())
        }) {
            return Some(path);
        }
        if let Some(path) = find(&|note| {
            let stem = note.search_names[1].as_str();
            stem == query
                || Some(stem) == query.strip_suffix(".md")
                || note.search_names[2] == query
                || note.search_aliases.iter().any(|alias| alias == &query)
        }) {
            return Some(path);
        }
        self.attachments.get(&query).and_then(|paths| paths.iter().min_by_key(|path| path.components().count())).cloned()
    }
}


fn build_vault_entry(
    root: &Path,
    path: &Path,
    text: &str,
    modified: Option<SystemTime>,
    size: u64,
) -> VaultFileEntry {
    let rel_path = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
    let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or("Untitled").to_owned();
    let (properties, raw, body) = parse_frontmatter(text);
    let typed_properties = serde_yaml::from_str(&raw).unwrap_or_default();
    let title = properties.get("title").filter(|value| !value.is_empty()).cloned().unwrap_or_else(|| stem.clone());
    let values = |key| properties.get(key).into_iter().flat_map(|list| list.split(','))
        .map(str::trim).filter(|value| !value.is_empty());
    let aliases: Vec<_> = values("aliases").map(str::to_owned).collect();
    let mut tags: BTreeSet<_> = values("tags").map(|tag| tag.trim_start_matches('#').to_owned()).collect();
    tags.extend(super::knowledge::scan_tags(body).into_iter().map(str::to_owned));
    VaultFileEntry {
        search_names: [rel_path.to_lowercase(), stem.to_lowercase(), title.to_lowercase()],
        search_tags: tags.iter().map(|tag| tag.to_lowercase()).collect(),
        search_aliases: aliases.iter().map(|alias| alias.to_lowercase()).collect(),
        path: path.to_owned(), rel_path, stem, title, aliases, tags: tags.into_iter().collect(),
        search_body: body.to_lowercase(), preview: body.trim().chars().take(320).collect(),
        links: parse_wikilinks(body), properties, tasks: super::vault_tasks::scan(text), typed_properties, modified, size,
    }
}

#[derive(Serialize, Deserialize)]
struct JsonCanvasFile {
    nodes: Vec<JsonCanvasNode>,
    edges: Vec<JsonCanvasEdge>,
}

#[derive(Serialize, Deserialize)]
struct JsonCanvasNode {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct JsonCanvasEdge {
    id: String,
    #[serde(rename = "fromNode")]
    from_node: String,
    #[serde(rename = "toNode")]
    to_node: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

/// Export a NoteSys notebook (text boxes, sticky notes, page blocks, images, and connectors)
/// into JSON Canvas 1.0 (`.canvas`).
pub fn export_json_canvas(nb: &Notebook) -> Result<String, String> {
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    let px_per_mm = 3.6_f32;
    for (pi, page) in nb.pages.iter().enumerate() {
        let y_off = pi as i32 * ((page.height_mm * px_per_mm) as i32 + 120);
        for tb in &page.text_boxes {
            nodes.push(JsonCanvasNode {
                id: tb.id.to_string(),
                kind: "text".into(),
                x: (tb.x * px_per_mm).round() as i32,
                y: y_off + (tb.y * px_per_mm).round() as i32,
                width: (tb.width * px_per_mm).round().max(120.0) as i32,
                height: (tb.height * px_per_mm).round().max(60.0) as i32,
                text: Some(tb.text.clone()),
                file: None,
                color: None,
            });
        }
        for sn in &page.sticky_notes {
            nodes.push(JsonCanvasNode {
                id: sn.id.to_string(),
                kind: "text".into(),
                x: (sn.x * px_per_mm).round() as i32,
                y: y_off + (sn.y * px_per_mm).round() as i32,
                width: (sn.width * px_per_mm).round().max(140.0) as i32,
                height: (sn.height * px_per_mm).round().max(80.0) as i32,
                text: Some(sn.text.clone()),
                file: None,
                color: Some("3".into()),
            });
        }
        for im in &page.images {
            nodes.push(JsonCanvasNode {
                id: im.id.to_string(),
                kind: "file".into(),
                x: (im.x * px_per_mm).round() as i32,
                y: y_off + (im.y * px_per_mm).round() as i32,
                width: (im.width * px_per_mm).round().max(160.0) as i32,
                height: (im.height * px_per_mm).round().max(120.0) as i32,
                text: None,
                file: Some(im.asset_name.clone()),
                color: None,
            });
        }
        for (bi, b) in page.blocks.iter().enumerate() {
            nodes.push(JsonCanvasNode {
                id: b.id.to_string(),
                kind: "text".into(),
                x: 40,
                y: y_off + bi as i32 * 110,
                width: 360,
                height: 92,
                text: Some(if b.detail.is_empty() { b.text.clone() } else { format!("{}\n\n{}", b.text, b.detail) }),
                file: None,
                color: None,
            });
        }
        for link in &page.connector_links {
            if let (Some(from), Some(to)) = (&link.from, &link.to) {
                edges.push(JsonCanvasEdge {
                    id: Uuid::new_v4().to_string(),
                    from_node: from.shape.to_string(),
                    to_node: to.shape.to_string(),
                    label: None,
                });
            }
        }
    }
    serde_json::to_string_pretty(&JsonCanvasFile { nodes, edges }).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};

    #[test]
    fn parses_wikilinks_aliases_headings_and_embeds() {
        let links = parse_wikilinks("See [[Physics#Optics|Light Optics]] and ![[diagram.png]].");
        assert_eq!(links.len(), 2);
        assert_eq!(links[0].target, "Physics");
        assert_eq!(links[0].heading.as_deref(), Some("Optics"));
        assert_eq!(links[0].alias.as_deref(), Some("Light Optics"));
        assert!(!links[0].is_embed);
        assert!(links[1].is_embed);
        assert_eq!(links[1].target, "diagram.png");
    }

    #[test]
    fn frontmatter_round_trips_preserving_keys() {
        let md = "---\ntitle: \"Lab 1\"\ntags: [physics, optics]\ncustom_key: keep_me\n---\n\nBody text";
        let (mut fm, raw, body) = parse_frontmatter(md);
        assert_eq!(body.trim(), "Body text");
        assert_eq!(fm.get("title").map(String::as_str), Some("Lab 1"));
        assert_eq!(fm.get("custom_key").map(String::as_str), Some("keep_me"));
        fm.insert("status".into(), "reviewed".into());
        let rebuilt = serialize_frontmatter(&fm, &raw);
        let (fm2, _, _) = parse_frontmatter(&format!("{rebuilt}\n{body}"));
        assert_eq!(fm2.get("custom_key").map(String::as_str), Some("keep_me"));
        assert_eq!(fm2.get("status").map(String::as_str), Some("reviewed"));
    }

    #[test]
    fn json_canvas_export_emits_valid_schema() {
        let mut nb = Notebook::new("Canvas Test", None, CoverStyle::Bright, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb.pages[0].blocks.push(crate::model::document::PageBlock::new(crate::model::document::BlockKind::Paragraph));
        let json = export_json_canvas(&nb).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(val["nodes"].as_array().unwrap().len() == 1);
    }
}
