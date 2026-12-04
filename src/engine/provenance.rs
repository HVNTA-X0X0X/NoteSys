//! Shared provenance, schema-bearing supertags, live block transclusion, and research synthesis.
//!
//! Consolidates the core knowledge-graph & research data primitives across:
//! - Flexcil / LiquidText / MarginNote: `SourceAnchor` (source-linked excerpts & citations)
//! - Tana / Anytype / Capacities: `SupertagSchema` (schema-bearing tags with typed fields & defaults)
//! - SiYuan / Logseq: `resolve_block_transclusion` (cycle-safe live embeds) & link health audits
//! - Supernotes / Heptabase / Scrintal: `KnowledgeCard`, `ResearchBoard`, and citation-preserving synthesis

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::document::{Notebook, PageBlock};

/// Deterministic FNV-1a 64-bit hash used to detect when an excerpt's source text has changed.
pub fn content_hash64(text: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Stable provenance anchor linking an excerpt, concept node, or flashcard back to its source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceAnchor {
    pub document_id: Uuid,
    pub document_title: String,
    pub page_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<Uuid>,
    /// Optional UTF-8 byte offsets `[start, end]` inside the source page/block text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_range: Option<(usize, usize)>,
    /// Optional normalized page coordinates `[x0, y0, x1, y1]` in `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalized_rect: Option<[f32; 4]>,
    pub excerpt: String,
    pub content_hash: u64,
}

impl SourceAnchor {
    pub fn new(
        document_id: Uuid,
        document_title: impl Into<String>,
        page_index: usize,
        excerpt: impl Into<String>,
    ) -> Self {
        let excerpt = excerpt.into();
        let content_hash = content_hash64(&excerpt);
        Self {
            document_id,
            document_title: document_title.into(),
            page_index,
            block_id: None,
            text_range: None,
            normalized_rect: None,
            excerpt,
            content_hash,
        }
    }

    pub fn is_stale(&self, current_excerpt: &str) -> bool {
        content_hash64(current_excerpt) != self.content_hash
    }
}

/// Typed field kinds for schema-bearing supertags (Tana / Anytype / Notion parity).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldKind {
    Text,
    Number,
    Date,
    Checkbox,
    Select,
    Reference,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupertagField {
    pub key: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub default_value: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

/// Schema-bearing supertag that exposes structured properties and defaults when applied to any note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupertagSchema {
    pub tag: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    pub fields: Vec<SupertagField>,
}

/// Deterministic outcome of migrating a `SourceAnchor` across a revised/reordered PDF (C013/F268).
#[derive(Debug, Clone, PartialEq)]
pub enum ReanchorOutcome {
    /// Exact normalized excerpt found uniquely on one page.
    Exact { page_index: usize, byte_offset: usize },
    /// Multiple candidate pages matched or fuzzy trigram similarity was partial; requires user confirmation.
    Ambiguous(Vec<(usize, f32)>),
    /// Source excerpt not found in the revised document.
    Unresolved,
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

fn word_trigrams(s: &str) -> std::collections::HashSet<String> {
    let words: Vec<&str> = s.split_whitespace().collect();
    if words.len() < 3 {
        return words.into_iter().map(str::to_owned).collect();
    }
    words.windows(3).map(|w| format!("{} {} {}", w[0], w[1], w[2])).collect()
}

/// Deterministic PDF revision anchor repair: never guesses silently on ambiguous matches.
pub fn reanchor_across_pages(anchor: &SourceAnchor, revised_pages: &[(usize, &str)]) -> ReanchorOutcome {
    let needle = normalize_ws(&anchor.excerpt);
    if needle.is_empty() {
        return ReanchorOutcome::Unresolved;
    }
    let mut exact_hits: Vec<(usize, usize)> = Vec::new();
    for &(page_idx, text) in revised_pages {
        let hay = normalize_ws(text);
        if let Some(pos) = hay.find(&needle) {
            exact_hits.push((page_idx, pos));
        }
    }
    if exact_hits.len() == 1 {
        return ReanchorOutcome::Exact {
            page_index: exact_hits[0].0,
            byte_offset: exact_hits[0].1,
        };
    }
    if exact_hits.len() > 1 {
        return ReanchorOutcome::Ambiguous(exact_hits.into_iter().map(|(p, _)| (p, 1.0)).collect());
    }
    let needle_tri = word_trigrams(&needle);
    if needle_tri.is_empty() {
        return ReanchorOutcome::Unresolved;
    }
    let mut scored: Vec<(usize, f32)> = Vec::new();
    for &(page_idx, text) in revised_pages {
        let hay_tri = word_trigrams(&normalize_ws(text));
        if hay_tri.is_empty() {
            continue;
        }
        let overlap = needle_tri.intersection(&hay_tri).count() as f32;
        let recall = overlap / needle_tri.len() as f32;
        if recall >= 0.45 {
            scored.push((page_idx, recall));
        }
    }
    scored.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    if scored.is_empty() {
        ReanchorOutcome::Unresolved
    } else {
        scored.truncate(5);
        ReanchorOutcome::Ambiguous(scored)
    }
}

impl SupertagSchema {
    /// Built-in academic & knowledge supertags (`concept`, `course`, `book`, `source`).
    /// Strictly non-productivity (no task priorities, reminders, or CRM contacts).
    pub fn builtins() -> Vec<Self> {
        vec![
            Self {
                tag: "concept".into(),
                extends: None,
                fields: vec![
                    SupertagField { key: "subject".into(), kind: FieldKind::Text, required: true, default_value: String::new(), options: vec![] },
                    SupertagField { key: "definition".into(), kind: FieldKind::Text, required: false, default_value: String::new(), options: vec![] },
                    SupertagField { key: "mastery".into(), kind: FieldKind::Select, required: false, default_value: "Draft".into(), options: vec!["Draft".into(), "Review".into(), "Mastered".into()] },
                ],
            },
            Self {
                tag: "course".into(),
                extends: None,
                fields: vec![
                    SupertagField { key: "term".into(), kind: FieldKind::Text, required: false, default_value: String::new(), options: vec![] },
                    SupertagField { key: "syllabus".into(), kind: FieldKind::Text, required: false, default_value: String::new(), options: vec![] },
                ],
            },
            Self {
                tag: "book".into(),
                extends: None,
                fields: vec![
                    SupertagField { key: "author".into(), kind: FieldKind::Text, required: true, default_value: String::new(), options: vec![] },
                    SupertagField { key: "year".into(), kind: FieldKind::Number, required: false, default_value: String::new(), options: vec![] },
                    SupertagField { key: "status".into(), kind: FieldKind::Select, required: false, default_value: "Reading".into(), options: vec!["Unread".into(), "Reading".into(), "Finished".into()] },
                ],
            },
            Self {
                tag: "source".into(),
                extends: None,
                fields: vec![
                    SupertagField { key: "author".into(), kind: FieldKind::Text, required: true, default_value: String::new(), options: vec![] },
                    SupertagField { key: "date".into(), kind: FieldKind::Date, required: false, default_value: String::new(), options: vec![] },
                    SupertagField { key: "locator".into(), kind: FieldKind::Text, required: false, default_value: String::new(), options: vec![] },
                ],
            },
        ]
    }
}

/// Resolve inherited + direct fields for `tag` with cycle protection.
pub fn resolve_supertag_fields(schemas: &[SupertagSchema], tag: &str) -> Vec<SupertagField> {
    let mut visited = HashSet::new();
    let mut chain = Vec::new();
    let mut cur = Some(tag.trim_start_matches('#').to_ascii_lowercase());
    while let Some(name) = cur {
        if !visited.insert(name.clone()) {
            break;
        }
        if let Some(schema) = schemas.iter().find(|s| s.tag.eq_ignore_ascii_case(&name)) {
            chain.push(schema);
            cur = schema.extends.as_deref().map(|s| s.trim_start_matches('#').to_ascii_lowercase());
        } else {
            break;
        }
    }
    let mut merged: Vec<SupertagField> = Vec::new();
    for schema in chain.into_iter().rev() {
        for field in &schema.fields {
            if let Some(existing) = merged.iter_mut().find(|f| f.key == field.key) {
                *existing = field.clone();
            } else {
                merged.push(field.clone());
            }
        }
    }
    merged
}

/// Apply a supertag's default fields onto a note's frontmatter without overwriting existing values.
pub fn apply_supertag_defaults(
    schemas: &[SupertagSchema],
    tag: &str,
    frontmatter: &mut BTreeMap<String, String>,
) -> usize {
    let mut added = 0usize;
    for field in resolve_supertag_fields(schemas, tag) {
        if let std::collections::btree_map::Entry::Vacant(e) = frontmatter.entry(field.key) {
            e.insert(field.default_value);
            added += 1;
        }
    }
    added
}

/// Validate a note's frontmatter against a supertag schema, returning human-readable errors.
pub fn validate_supertag_properties(
    schemas: &[SupertagSchema],
    tag: &str,
    frontmatter: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut errors = Vec::new();
    for field in resolve_supertag_fields(schemas, tag) {
        let raw = frontmatter.get(&field.key).map(String::as_str).unwrap_or("").trim();
        if field.required && raw.is_empty() {
            errors.push(format!("#{tag}: missing required field '{}'", field.key));
            continue;
        }
        if raw.is_empty() {
            continue;
        }
        match field.kind {
            FieldKind::Number if raw.parse::<f64>().is_err() => {
                errors.push(format!("#{tag}: '{}' must be a number", field.key));
            }
            FieldKind::Checkbox if !matches!(raw.to_ascii_lowercase().as_str(), "true" | "false" | "yes" | "no" | "0" | "1") => {
                errors.push(format!("#{tag}: '{}' must be true or false", field.key));
            }
            FieldKind::Select if !field.options.is_empty() && !field.options.iter().any(|o| o.eq_ignore_ascii_case(raw)) => {
                errors.push(format!("#{tag}: '{}' must be one of {}", field.key, field.options.join(", ")));
            }
            _ => {}
        }
    }
    errors
}

/// Resolution result for SiYuan-style live block transclusion (`((uuid))`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransclusionResult {
    Resolved(String),
    Missing(Uuid),
    CycleDetected(Uuid),
}

/// Resolve `((block_uuid))` transclusions across a notebook with recursive cycle detection.
pub fn resolve_block_transclusion(nb: &Notebook, root_block_id: Uuid) -> TransclusionResult {
    let mut index: HashMap<Uuid, &PageBlock> = HashMap::new();
    for page in &nb.pages {
        for block in &page.blocks {
            index.insert(block.id, block);
        }
    }
    let mut visited = HashSet::new();
    resolve_inner(&index, root_block_id, &mut visited, 0)
}

fn resolve_inner(
    index: &HashMap<Uuid, &PageBlock>,
    id: Uuid,
    visited: &mut HashSet<Uuid>,
    depth: usize,
) -> TransclusionResult {
    if depth > 16 || !visited.insert(id) {
        return TransclusionResult::CycleDetected(id);
    }
    let Some(block) = index.get(&id) else {
        return TransclusionResult::Missing(id);
    };
    let mut out = String::with_capacity(block.text.len());
    let mut rest = block.text.as_str();
    while let Some(start) = rest.find("((") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("))") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let token = after[..end].trim();
        if let Ok(ref_id) = Uuid::parse_str(token) {
            match resolve_inner(index, ref_id, visited, depth + 1) {
                TransclusionResult::Resolved(expanded) => out.push_str(&expanded),
                other => {
                    visited.remove(&id);
                    return other;
                }
            }
        } else {
            out.push_str(&rest[start..start + 2 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    visited.remove(&id);
    TransclusionResult::Resolved(out)
}

/// Health report for broken or cyclic block transclusions in a notebook.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LinkHealthReport {
    pub checked_blocks: usize,
    pub missing_targets: Vec<(Uuid, Uuid)>,
    pub cyclic_blocks: Vec<Uuid>,
}

pub fn audit_notebook_transclusions(nb: &Notebook) -> LinkHealthReport {
    let mut report = LinkHealthReport::default();
    for page in &nb.pages {
        for block in &page.blocks {
            if !block.text.contains("((") {
                continue;
            }
            report.checked_blocks += 1;
            match resolve_block_transclusion(nb, block.id) {
                TransclusionResult::Resolved(_) => {}
                TransclusionResult::Missing(target) => report.missing_targets.push((block.id, target)),
                TransclusionResult::CycleDetected(id) => report.cyclic_blocks.push(id),
            }
        }
    }
    report
}

/// Supernotes / Heptabase atomic knowledge card participating across multiple spatial boards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeCard {
    pub id: Uuid,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<SourceAnchor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_cards: Vec<Uuid>,
}

/// Board-local placement keeping spatial position separate from the card's authoritative content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardCardPlacement {
    pub card_id: Uuid,
    pub x: f32,
    pub y: f32,
    pub section: String,
}

/// Scrintal-style research synthesis: turn ordered research cards into structured Markdown
/// with numbered inline citations and a provenance bibliography.
pub fn synthesize_to_markdown(
    title: &str,
    cards: &[KnowledgeCard],
    placements: &[BoardCardPlacement],
) -> String {
    let by_id: HashMap<Uuid, &KnowledgeCard> = cards.iter().map(|c| (c.id, c)).collect();
    let mut ordered: Vec<(&str, &KnowledgeCard)> = placements
        .iter()
        .filter_map(|p| by_id.get(&p.card_id).map(|&c| (p.section.as_str(), c)))
        .collect();
    if ordered.is_empty() {
        ordered = cards.iter().map(|c| ("", c)).collect();
    }

    let mut out = format!("# {title}\n\n");
    let mut citations: Vec<&SourceAnchor> = Vec::new();
    let mut current_section: Option<&str> = None;

    for (section, card) in ordered {
        if !section.is_empty() && current_section != Some(section) {
            out.push_str(&format!("## {section}\n\n"));
            current_section = Some(section);
        }
        out.push_str(&format!("### {}\n\n", card.title));
        out.push_str(card.body.trim());
        if !card.sources.is_empty() {
            out.push(' ');
            for anchor in &card.sources {
                let idx = if let Some(pos) = citations.iter().position(|a| a.content_hash == anchor.content_hash && a.document_id == anchor.document_id && a.page_index == anchor.page_index) {
                    pos + 1
                } else {
                    citations.push(anchor);
                    citations.len()
                };
                out.push_str(&format!("[{idx}]"));
            }
        }
        out.push_str("\n\n");
    }

    if !citations.is_empty() {
        out.push_str("## Sources\n\n");
        for (i, anchor) in citations.iter().enumerate() {
            let preview: String = anchor.excerpt.trim().chars().take(120).collect();
            out.push_str(&format!(
                "{}. **{}**, p. {} — “{}”\n",
                i + 1,
                anchor.document_title,
                anchor.page_index + 1,
                preview
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{BlockKind, CoverStyle, PaperSize, PaperTemplate, PaperTheme};

    #[test]
    fn supertag_defaults_inheritance_and_validation_work() {
        let mut schemas = SupertagSchema::builtins();
        schemas.push(SupertagSchema {
            tag: "theorem".into(),
            extends: Some("concept".into()),
            fields: vec![SupertagField {
                key: "proof_ref".into(),
                kind: FieldKind::Text,
                required: true,
                default_value: String::new(),
                options: vec![],
            }],
        });
        let mut fm = BTreeMap::new();
        assert!(apply_supertag_defaults(&schemas, "#theorem", &mut fm) >= 4);
        assert_eq!(fm.get("mastery").map(String::as_str), Some("Draft"));
        // Missing required `subject` and `proof_ref`
        let errs = validate_supertag_properties(&schemas, "theorem", &fm);
        assert_eq!(errs.len(), 2);

        fm.insert("subject".into(), "Physics".into());
        fm.insert("proof_ref".into(), "Ch. 3".into());
        assert!(validate_supertag_properties(&schemas, "theorem", &fm).is_empty());
    }

    #[test]
    fn reanchor_recovers_moved_pages_and_flags_ambiguous_or_missing_sources() {
        let anchor = SourceAnchor::new(
            Uuid::new_v4(),
            "Thermodynamics.pdf",
            1,
            "entropy of an isolated system never decreases over time",
        );
        let moved_pages = vec![
            (0usize, "Introduction to classical mechanics and work."),
            (1usize, "First law of thermodynamics and energy balance."),
            (2usize, "In thermodynamics, entropy of an isolated system never decreases over time."),
        ];
        assert!(matches!(
            reanchor_across_pages(&anchor, &moved_pages),
            ReanchorOutcome::Exact { page_index: 2, .. }
        ));
        let dup_pages = vec![
            (0usize, "entropy of an isolated system never decreases over time"),
            (3usize, "entropy of an isolated system never decreases over time"),
        ];
        assert!(matches!(
            reanchor_across_pages(&anchor, &dup_pages),
            ReanchorOutcome::Ambiguous(cands) if cands.len() == 2
        ));
        let unrelated = vec![(0usize, "Organic chemistry nomenclature for alkanes.")];
        assert_eq!(reanchor_across_pages(&anchor, &unrelated), ReanchorOutcome::Unresolved);
    }

    #[test]
    fn transclusion_resolves_embeds_and_catches_cycles_and_missing_refs() {
        let mut nb = Notebook::new("T", None, CoverStyle::ALL[0], PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let mut def = PageBlock::new(BlockKind::Paragraph);
        def.text = "F = m * a".into();
        let def_id = def.id;

        let mut cite = PageBlock::new(BlockKind::Paragraph);
        cite.text = format!("Newton's 2nd law: (({def_id}))");
        let cite_id = cite.id;

        let mut cyc_a = PageBlock::new(BlockKind::Paragraph);
        let mut cyc_b = PageBlock::new(BlockKind::Paragraph);
        cyc_a.text = format!("(({}))", cyc_b.id);
        cyc_b.text = format!("(({}))", cyc_a.id);
        let cyc_a_id = cyc_a.id;

        nb.pages[0].blocks.extend([def, cite, cyc_a, cyc_b]);
        assert_eq!(
            resolve_block_transclusion(&nb, cite_id),
            TransclusionResult::Resolved("Newton's 2nd law: F = m * a".into())
        );
        assert!(matches!(
            resolve_block_transclusion(&nb, cyc_a_id),
            TransclusionResult::CycleDetected(_)
        ));
        let health = audit_notebook_transclusions(&nb);
        assert_eq!(health.cyclic_blocks.len(), 2);
    }

    #[test]
    fn research_synthesis_preserves_provenance_citations() {
        let doc_id = Uuid::new_v4();
        let anchor = SourceAnchor::new(doc_id, "Thermodynamics Ch. 4", 11, "Entropy of an isolated system never decreases.");
        assert!(!anchor.is_stale("Entropy of an isolated system never decreases."));
        assert!(anchor.is_stale("Modified text"));

        let card = KnowledgeCard {
            id: Uuid::new_v4(),
            title: "Second Law".into(),
            body: "Heat flows spontaneously from hot to cold.".into(),
            tags: vec!["physics".into()],
            sources: vec![anchor],
            related_cards: vec![],
        };
        let md = synthesize_to_markdown(
            "Exam Summary",
            std::slice::from_ref(&card),
            &[BoardCardPlacement { card_id: card.id, x: 0.0, y: 0.0, section: "Core Laws".into() }],
        );
        assert!(md.contains("## Core Laws"));
        assert!(md.contains("[1]"));
        assert!(md.contains("Thermodynamics Ch. 4**, p. 12"));
    }
}


/// MarginNote-style hierarchical concept node linked back to its source excerpt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConceptNode {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub title: String,
    pub summary: String,
    pub chapter: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related_ids: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceAnchor>,
}

#[derive(Debug, Default, Clone)]
pub struct ConceptTree {
    pub nodes: Vec<ConceptNode>,
}

impl ConceptTree {
    pub fn add_node(
        &mut self,
        parent_id: Option<Uuid>,
        title: impl Into<String>,
        summary: impl Into<String>,
        chapter: impl Into<String>,
        source: Option<SourceAnchor>,
    ) -> Uuid {
        let id = Uuid::new_v4();
        self.nodes.push(ConceptNode {
            id,
            parent_id,
            title: title.into(),
            summary: summary.into(),
            chapter: chapter.into(),
            related_ids: Vec::new(),
            source,
        });
        id
    }

    pub fn reparent(&mut self, node_id: Uuid, new_parent: Option<Uuid>) -> bool {
        if new_parent == Some(node_id) {
            return false;
        }
        let mut cursor = new_parent;
        while let Some(pid) = cursor {
            if pid == node_id {
                return false;
            }
            cursor = self.nodes.iter().find(|n| n.id == pid).and_then(|n| n.parent_id);
        }
        if let Some(node) = self.nodes.iter_mut().find(|n| n.id == node_id) {
            node.parent_id = new_parent;
            true
        } else {
            false
        }
    }

    pub fn merge_nodes(&mut self, into_id: Uuid, from_id: Uuid) -> bool {
        if into_id == from_id {
            return false;
        }
        let Some(pos) = self.nodes.iter().position(|n| n.id == from_id) else {
            return false;
        };
        let removed = self.nodes.remove(pos);
        for n in &mut self.nodes {
            if n.parent_id == Some(from_id) {
                n.parent_id = Some(into_id);
            }
        }
        if let Some(target) = self.nodes.iter_mut().find(|n| n.id == into_id) {
            if !removed.summary.trim().is_empty() {
                if !target.summary.is_empty() {
                    target.summary.push('\n');
                }
                target.summary.push_str(removed.summary.trim());
            }
            true
        } else {
            false
        }
    }

    pub fn generate_flashcards(&self) -> Vec<crate::model::library::Flashcard> {
        self.nodes
            .iter()
            .filter(|n| !n.title.trim().is_empty() && !n.summary.trim().is_empty())
            .map(|n| {
                let mut card = crate::model::library::Flashcard::new(
                    format!("Explain: {}", n.title.trim()),
                    n.summary.trim(),
                );
                if let Some(anchor) = &n.source {
                    card.source_notebook_id = Some(anchor.document_id);
                    card.source_page = Some(anchor.page_index);
                    card.source_excerpt_hash = Some(anchor.content_hash);
                }
                card
            })
            .collect()
    }
}

#[cfg(test)]
mod concept_map_tests {
    use super::*;

    #[test]
    fn concept_tree_reparents_merges_and_generates_source_linked_flashcards() {
        let doc = Uuid::new_v4();
        let anchor = SourceAnchor::new(doc, "Organic Chemistry", 7, "SN2 proceeds with backside attack.");
        let mut tree = ConceptTree::default();
        let root = tree.add_node(None, "Substitution", "Nucleophilic substitution", "Ch. 3", None);
        let sn2 = tree.add_node(Some(root), "SN2", "Concerted backside attack.", "Ch. 3", Some(anchor.clone()));
        let extra = tree.add_node(Some(root), "Stereochemistry", "Inversion of configuration.", "Ch. 3", None);

        assert!(!tree.reparent(root, Some(sn2)));
        assert!(tree.merge_nodes(sn2, extra));
        assert_eq!(tree.nodes.len(), 2);

        let cards = tree.generate_flashcards();
        assert_eq!(cards.len(), 2);
        let sn2_card = cards.iter().find(|c| c.question_text.contains("SN2")).unwrap();
        assert_eq!(sn2_card.source_notebook_id, Some(doc));
        assert_eq!(sn2_card.source_page, Some(7));
        assert_eq!(sn2_card.source_excerpt_hash, Some(anchor.content_hash));
    }
}


/// Persistent on-disk store for Knowledge Research Cards & Synthesis drafts.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResearchBoardStore {
    #[serde(default)]
    pub cards: Vec<KnowledgeCard>,
    #[serde(default)]
    pub placements: Vec<BoardCardPlacement>,
    #[serde(default)]
    pub synthesized_md: String,
}

pub fn default_research_store_path() -> std::path::PathBuf {
    crate::model::archive::app_data_dir().join("research_cards.json")
}

pub fn load_research_store(path: &std::path::Path) -> ResearchBoardStore {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn save_research_store(path: &std::path::Path, store: &ResearchBoardStore) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(store).map_err(|e| e.to_string())?;
    crate::model::archive::write_file_atomically(path, &bytes)
}

#[cfg(test)]
mod research_store_tests {
    use super::*;

    #[test]
    fn research_cards_persist_atomically_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("research_cards.json");
        let doc_id = Uuid::new_v4();
        let card_id = Uuid::new_v4();
        let store = ResearchBoardStore {
            cards: vec![KnowledgeCard {
                id: card_id,
                title: "Ohm's Law".into(),
                body: "V = I * R".into(),
                tags: vec!["physics".into()],
                sources: vec![SourceAnchor::new(doc_id, "Physics Ch. 2", 4, "Voltage equals current times resistance.")],
                related_cards: Vec::new(),
            }],
            placements: vec![BoardCardPlacement {
                card_id,
                x: 0.0,
                y: 120.0,
                section: "Electricity".into(),
            }],
            synthesized_md: "# Physics\n- Ohm's Law".into(),
        };
        save_research_store(&path, &store).unwrap();
        let reloaded = load_research_store(&path);
        assert_eq!(reloaded, store);
    }
}
