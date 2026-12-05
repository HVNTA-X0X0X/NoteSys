//! Native Rust unified Knowledge Engine for NoteSys.
//!
//! Combines structured blocks, relational databases, and bidirectional wikilink/tag graph
//! indexing into a single cache-friendly engine:
//! - Compact interned `NodeId(u32)` and `TagId(u32)` newtypes avoid repeated `String` clones.
//! - Single-pass borrowed-slice parser extracts `[[links]]`, `![[embeds]]`, and `#tags`.
//! - Incremental per-notebook revision tracking (`indexed_revs`) ensures O(1) idle cost while
//!   automatically re-indexing blocks, text boxes, sticky notes, and frontmatter on edit/save.
//! - Backlink and tag inverted indices update via `.entry()` and remove stale edges in O(1)
//!   with `Vec::swap_remove`.

use std::collections::HashMap;
use rustc_hash::FxHashMap;
use uuid::Uuid;

use crate::model::document::Notebook;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TagId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    WikiLink,
    Embed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedLink<'a> {
    pub target: &'a str,
    pub alias: Option<&'a str>,
    pub kind: LinkKind,
}

/// Zero-allocation single-pass extractor for `[[target|alias]]` and `![[embed]]` spans.
pub fn scan_links(text: &str) -> Vec<ParsedLink<'_>> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < bytes.len() {
        let is_embed = bytes[i] == b'!' && i + 2 < bytes.len() && bytes[i + 1] == b'[' && bytes[i + 2] == b'[';
        let is_wiki = bytes[i] == b'[' && bytes[i + 1] == b'[';
        if is_embed || is_wiki {
            let escaped = bytes[..i].iter().rev().take_while(|&&b| b == b'\\').count() % 2 != 0;
            if escaped {
                i += if is_embed { 3 } else { 2 };
                continue;
            }
            let start = if is_embed { i + 3 } else { i + 2 };
            if let Some(rel_end) = text[start..].find("]]") {
                let inner = &text[start..start + rel_end];
                if !inner.contains('\n') && !inner.trim().is_empty() {
                    let (raw_target, alias) = match inner.split_once('|') {
                        Some((t, a)) => (t.trim(), Some(a.trim()).filter(|s| !s.is_empty())),
                        None => (inner.trim(), None),
                    };
                    let target = raw_target.split('#').next().unwrap_or(raw_target).trim();
                    if !target.is_empty() {
                        out.push(ParsedLink {
                            target,
                            alias,
                            kind: if is_embed { LinkKind::Embed } else { LinkKind::WikiLink },
                        });
                    }
                }
                i = start + rel_end + 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn note_target(target: &str) -> &str {
    target.strip_suffix(".md").unwrap_or(target)
}

pub fn links_to(text: &str, title: &str) -> bool {
    scan_links(text).iter().any(|link| note_target(link.target).eq_ignore_ascii_case(title))
}

pub fn update_notebook_links(notebook: &mut Notebook, old: &str, new: &str) -> bool {
    use crate::engine::richtext::{decode_runs, encode_runs};

    let replacement_ranges = |text: &str| {
        use pulldown_cmark::{Event, Parser, Tag};
        let excluded: Vec<_> = if text.contains(['`', '~']) {
            Parser::new(text).into_offset_iter()
                .filter_map(|(event, range)| matches!(event, Event::Code(_) | Event::Start(Tag::CodeBlock(_))).then_some(range))
                .collect()
        } else {
            Vec::new()
        };
        scan_links(text).into_iter().filter_map(|link| {
            let target = note_target(link.target);
            if !target.eq_ignore_ascii_case(old) {
                return None;
            }
            // The parser returns borrowed substrings of this same input.
            let start = target.as_ptr() as usize - text.as_ptr() as usize;
            let end = start + target.len();
            (!excluded.iter().any(|range| range.contains(&start))).then_some(start..end)
        }).collect::<Vec<_>>()
    };
    let rewrite = |text: &mut String| {
        let ranges = replacement_ranges(text);
        for range in ranges.iter().rev() {
            text.replace_range(range.clone(), new);
        }
        !ranges.is_empty()
    };

    let ranges = replacement_ranges(&notebook.flow_text);
    let mut changed = !ranges.is_empty();
    if changed {
        let mut attrs = decode_runs(&notebook.flow_attrs, notebook.flow_text.chars().count());
        for range in ranges.into_iter().rev() {
            let start = notebook.flow_text[..range.start].chars().count();
            let end = start + notebook.flow_text[range.clone()].chars().count();
            let style = attrs.get(start).copied().unwrap_or_default();
            attrs.splice(start..end, std::iter::repeat_n(style, new.chars().count()));
            notebook.flow_text.replace_range(range, new);
        }
        notebook.flow_attrs = encode_runs(&attrs);
    }
    for page in &mut notebook.pages {
        for block in &mut page.blocks {
            if block.kind == crate::model::document::BlockKind::Code {
                continue;
            }
            if rewrite(&mut block.text) {
                if let Some(primary) = block.spans.first_mut() {
                    primary.text.clone_from(&block.text);
                }
                changed = true;
            }
            changed |= rewrite(&mut block.detail);
            for value in block.rows.iter_mut().flatten() {
                changed |= rewrite(value);
            }
        }
        for text_box in &mut page.text_boxes {
            changed |= rewrite(&mut text_box.text);
        }
        for sticky in &mut page.sticky_notes {
            changed |= rewrite(&mut sticky.text);
        }
    }
    for row in notebook.databases.iter_mut().flat_map(|database| &mut database.rows) {
        changed |= rewrite(&mut row.body);
    }
    changed
}

/// Zero-allocation single-pass extractor for `#tag` tokens.
pub fn scan_tags(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() {
                let b = bytes[end];
                if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'/' {
                    end += 1;
                } else {
                    break;
                }
            }
            if end > start {
                out.push(&text[start..end]);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Default, Debug, Clone)]
pub struct KnowledgeIndex {
    titles: Vec<String>,
    notebook_ids: Vec<Option<Uuid>>,
    title_to_id: HashMap<String, NodeId>,
    nb_to_node: FxHashMap<Uuid, NodeId>,
    indexed_revs: FxHashMap<Uuid, u64>,
    tags: Vec<String>,
    tag_to_id: HashMap<String, TagId>,
    outgoing: Vec<Vec<NodeId>>,
    incoming: Vec<Vec<NodeId>>,
    node_tags: Vec<Vec<TagId>>,
    tag_nodes: Vec<Vec<NodeId>>,
    revision: u64,
}

impl KnowledgeIndex {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn node_count(&self) -> usize {
        self.titles.len()
    }

    pub fn tag_count(&self) -> usize {
        self.tags.len()
    }

    pub fn intern_node(&mut self, title: &str) -> NodeId {
        let trimmed = title.trim();
        let key = trimmed.to_ascii_lowercase();
        if let Some(&id) = self.title_to_id.get(&key) {
            return id;
        }
        let id = NodeId(self.titles.len() as u32);
        self.titles.push(trimmed.to_string());
        self.notebook_ids.push(None);
        self.title_to_id.insert(key, id);
        self.outgoing.push(Vec::new());
        self.incoming.push(Vec::new());
        self.node_tags.push(Vec::new());
        id
    }

    /// Ensure a library notebook exists in the graph and is mapped to its `Uuid`.
    pub fn register_library_notebook(&mut self, nb_id: Uuid, title: &str) -> NodeId {
        if let Some(&existing) = self.nb_to_node.get(&nb_id) {
            let idx = existing.0 as usize;
            let trimmed = title.trim();
            if self.titles[idx] != trimmed && !trimmed.is_empty() {
                self.titles[idx] = trimmed.to_string();
                self.title_to_id.insert(trimmed.to_ascii_lowercase(), existing);
            }
            return existing;
        }
        let id = self.intern_node(title);
        self.notebook_ids[id.0 as usize] = Some(nb_id);
        self.nb_to_node.insert(nb_id, id);
        id
    }

    pub fn sync_saved_notebook(&mut self, notebook: Uuid, title: &str, corpus: &str) {
        self.indexed_revs.remove(&notebook);
        let id = self.register_library_notebook(notebook, title);
        self.replace_node_edges(id, corpus);
    }

    /// Incrementally re-index a `Notebook` (all page blocks, text boxes, sticky notes,
    /// and frontmatter) ONLY when its `revision` has changed since the last sync.
    pub fn sync_notebook(&mut self, nb: &Notebook) -> bool {
        if self.indexed_revs.get(&nb.id).copied() == Some(nb.revision) {
            return false;
        }
        let src = self.register_library_notebook(nb.id, &nb.title);
        let mut corpus = String::with_capacity(512 + nb.flow_text.len());
        corpus.push_str(&nb.flow_text);
        for (k, v) in &nb.frontmatter {
            if k.eq_ignore_ascii_case("tags") {
                for raw in v.split([',', ' ']).filter(|s| !s.trim().is_empty()) {
                    let clean = raw.trim().trim_start_matches('#');
                    if !clean.is_empty() {
                        corpus.push_str(" #");
                        corpus.push_str(clean);
                    }
                }
            } else {
                corpus.push(' ');
                corpus.push_str(v);
            }
        }
        for page in &nb.pages {
            for blk in &page.blocks {
                if !blk.text.is_empty() {
                    corpus.push('\n');
                    corpus.push_str(&blk.text);
                }
                if !blk.detail.is_empty() {
                    corpus.push('\n');
                    corpus.push_str(&blk.detail);
                }
                for row in &blk.rows {
                    for cell in row {
                        if !cell.is_empty() {
                            corpus.push(' ');
                            corpus.push_str(cell);
                        }
                    }
                }
            }
            for tb in &page.text_boxes {
                if !tb.text.is_empty() {
                    corpus.push('\n');
                    corpus.push_str(&tb.text);
                }
            }
            for st in &page.sticky_notes {
                if !st.text.is_empty() {
                    corpus.push('\n');
                    corpus.push_str(&st.text);
                }
            }
        }
        for body in nb.databases.iter().flat_map(|database| database.rows.iter().map(|row| &row.body)) {
            corpus.push('\n');
            corpus.push_str(body);
        }
        self.replace_node_edges(src, &corpus);
        self.indexed_revs.insert(nb.id, nb.revision);
        true
    }

    pub fn intern_tag(&mut self, tag: &str) -> TagId {
        let key = tag.trim().to_ascii_lowercase();
        if let Some(&id) = self.tag_to_id.get(&key) {
            return id;
        }
        let id = TagId(self.tags.len() as u32);
        self.tags.push(key.clone());
        self.tag_to_id.insert(key, id);
        self.tag_nodes.push(Vec::new());
        id
    }

    /// Incrementally re-index a single node's links & tags in place using O(1) `swap_remove`.
    pub fn index_node_text(&mut self, title: &str, body: &str) -> NodeId {
        let src = self.intern_node(title);
        self.replace_node_edges(src, body);
        src
    }

    fn replace_node_edges(&mut self, src: NodeId, body: &str) {
        let si = src.0 as usize;

        let prev_out = std::mem::take(&mut self.outgoing[si]);
        for dst in prev_out {
            let inc = &mut self.incoming[dst.0 as usize];
            if let Some(pos) = inc.iter().position(|&n| n == src) {
                inc.swap_remove(pos);
            }
        }
        let prev_tags = std::mem::take(&mut self.node_tags[si]);
        for tid in prev_tags {
            let tn = &mut self.tag_nodes[tid.0 as usize];
            if let Some(pos) = tn.iter().position(|&n| n == src) {
                tn.swap_remove(pos);
            }
        }

        let links: Vec<String> = scan_links(body).into_iter().map(|l| note_target(l.target).to_string()).collect();
        for target in links {
            let dst = self.intern_node(&target);
            if dst != src && !self.outgoing[si].contains(&dst) {
                self.outgoing[si].push(dst);
                self.incoming[dst.0 as usize].push(src);
            }
        }

        let tags: Vec<String> = scan_tags(body).into_iter().map(|t| t.to_string()).collect();
        for tag in tags {
            let tid = self.intern_tag(&tag);
            if !self.node_tags[si].contains(&tid) {
                self.node_tags[si].push(tid);
                self.tag_nodes[tid.0 as usize].push(src);
            }
        }

        self.revision = self.revision.wrapping_add(1);
    }

    pub fn node_for_notebook(&self, nb_id: Uuid) -> Option<NodeId> {
        self.nb_to_node.get(&nb_id).copied()
    }

    pub fn notebook_id(&self, id: NodeId) -> Option<Uuid> {
        self.notebook_ids.get(id.0 as usize).copied().flatten()
    }

    pub fn outgoing(&self, id: NodeId) -> &[NodeId] {
        self.outgoing.get(id.0 as usize).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn backlinks(&self, id: NodeId) -> &[NodeId] {
        self.incoming.get(id.0 as usize).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn tags_for_node(&self, id: NodeId) -> &[TagId] {
        self.node_tags.get(id.0 as usize).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn nodes_with_tag(&self, tag: TagId) -> &[NodeId] {
        self.tag_nodes.get(tag.0 as usize).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn tag_name(&self, id: TagId) -> Option<&str> {
        self.tags.get(id.0 as usize).map(String::as_str)
    }

    pub fn all_tags(&self) -> &[String] {
        &self.tags
    }

    pub fn all_nodes(&self) -> impl Iterator<Item = (NodeId, &str, Option<Uuid>)> {
        self.titles
            .iter()
            .enumerate()
            .map(|(i, t)| (NodeId(i as u32), t.as_str(), self.notebook_ids[i]))
    }

    pub fn title(&self, id: NodeId) -> Option<&str> {
        self.titles.get(id.0 as usize).map(String::as_str)
    }

    pub fn total_edges(&self) -> usize {
        self.outgoing.iter().map(Vec::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewriting_wikilinks_keeps_code_aliases_and_rich_text_intact() {
        use crate::engine::richtext::{BOLD, CharStyle, decode_runs, encode_runs};
        let mut note = Notebook::new_text_document("UTF-8", None);
        note.flow_text = "Grüße [[März#Tag|Today]], ![[März.md#^one]], `[[März]]`, \\[[März]]\n\n~~~\n[[März]]\n~~~".into();
        let mut attrs = vec![CharStyle::default(); note.flow_text.chars().count()];
        attrs.last_mut().unwrap().flags = BOLD;
        note.flow_attrs = encode_runs(&attrs);
        assert!(update_notebook_links(&mut note, "März", "Frühling"));
        assert_eq!(note.flow_text, "Grüße [[Frühling#Tag|Today]], ![[Frühling.md#^one]], `[[März]]`, \\[[März]]\n\n~~~\n[[März]]\n~~~");
        assert_eq!(decode_runs(&note.flow_attrs, note.flow_text.chars().count()).last().unwrap().flags, BOLD);
        assert!(!update_notebook_links(&mut note, "März", "Frühling"));
    }

    #[test]
    fn knowledge_index_tracks_links_tags_and_updates_without_stale_edges() {
        let mut idx = KnowledgeIndex::default();
        let a = idx.index_node_text("Physics", "See [[Optics|Light]] and ![[Waves#Harmonics]] #stem #physics");
        let optics = idx.intern_node("Optics");
        assert_eq!(idx.backlinks(optics), &[a]);
        assert_eq!(idx.tag_count(), 2);

        idx.index_node_text("Physics", "Now only [[Mechanics]] #stem");
        assert!(idx.backlinks(optics).is_empty());
        let mech = idx.intern_node("Mechanics");
        assert_eq!(idx.backlinks(mech), &[a]);
    }
}
