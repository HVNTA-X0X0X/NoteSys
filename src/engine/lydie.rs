//! Lydie-inspired local Knowledge 2.0 utilities ported cleanly for Windows:
//! - Safe unlinked-mention detection & undo-friendly 1-click `[[wikilink]]` insertion
//! - Notion `.zip` workspace export importer (`<Title> <32hex>.md` + `_all.csv` databases)
//! - Unified Markdown + Block document outline extractor
//! - Inbox Quick Capture timestamped entry formatter

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use uuid::Uuid;

use crate::model::document::{
    BlockKind, DatabaseRow, DatabaseSchema, DatabaseViewKind, Notebook, PropValue, PropertyDef,
    PropertyType, SavedView,
};

/// Heading item returned for the Document Outline inspector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineHeading {
    pub level: u8,
    pub text: String,
    pub block_id: Option<Uuid>,
}

/// Collect both Markdown `#`/`##`/`###` headings from `flow_text` and structured `BlockKind::Heading` blocks.
pub fn extract_outline(nb: &Notebook, page_idx: usize) -> Vec<OutlineHeading> {
    let mut out = Vec::new();
    for h in super::knowledge_files::markdown_outline(&nb.flow_text) {
        out.push(OutlineHeading {
            level: h.level as u8,
            text: h.text,
            block_id: None,
        });
    }
    if let Some(page) = nb.pages.get(page_idx) {
        for blk in &page.blocks {
            if blk.kind == BlockKind::Heading {
                let txt = blk.text.trim();
                if !txt.is_empty() {
                    out.push(OutlineHeading {
                        level: 2,
                        text: txt.to_owned(),
                        block_id: Some(blk.id),
                    });
                }
            }
        }
    }
    out
}

/// Append a Lydie-style timestamped bullet (`- HH:MM text`) to an Inbox note body.
pub fn append_quick_capture(existing: &str, text: &str, hh_mm: &str) -> String {
    let body = text.trim();
    if body.is_empty() {
        return existing.to_owned();
    }
    let line = format!("- {hh_mm} {body}");
    let trimmed_end = existing.trim_end_matches(['\r', '\n']);
    if trimmed_end.is_empty() {
        format!("{line}\n")
    } else {
        format!("{trimmed_end}\n{line}\n")
    }
}

fn collect_skip_ranges(md: &str) -> Vec<(usize, usize)> {
    let mut skips = Vec::new();
    let bytes = md.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        if bytes[i] == b'`' {
            // Fenced ```...``` or inline `...`
            let mut ticks = 0;
            while i + ticks < len && bytes[i + ticks] == b'`' {
                ticks += 1;
            }
            let start = i;
            i += ticks;
            while i < len {
                if bytes[i] == b'`' {
                    let mut close = 0;
                    while i + close < len && bytes[i + close] == b'`' {
                        close += 1;
                    }
                    if close == ticks {
                        i += close;
                        break;
                    }
                    i += close;
                } else {
                    i += 1;
                }
            }
            skips.push((start, i));
            continue;
        }
        if md[i..].starts_with("[[") {
            let start = i;
            if let Some(rel_end) = md[i + 2..].find("]]") {
                i = i + 2 + rel_end + 2;
                skips.push((start, i));
                continue;
            }
        }
        if bytes[i] == b'!' && bytes.get(i + 1) == Some(&b'[') || bytes[i] == b'[' {
            let start = i;
            let open_br = if bytes[i] == b'!' { i + 1 } else { i };
            if let Some(rel_close) = md[open_br + 1..].find(']') {
                let after_br = open_br + 1 + rel_close + 1;
                if bytes.get(after_br) == Some(&b'(')
                    && let Some(rel_p) = md[after_br + 1..].find(')')
                {
                    i = after_br + 1 + rel_p + 1;
                    skips.push((start, i));
                    continue;
                }
            }
        }
        if bytes[i] == b'<'
            && let Some(rel_gt) = md[i + 1..].find('>')
            && !md[i + 1..i + 1 + rel_gt].contains('\n')
        {
            let end = i + 1 + rel_gt + 1;
            skips.push((i, end));
            i = end;
            continue;
        }
        if md[i..].starts_with("https://") || md[i..].starts_with("http://") {
            let start = i;
            while i < len && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            skips.push((start, i));
            continue;
        }
        let ch_len = md[i..].chars().next().map_or(1, char::len_utf8);
        i += ch_len;
    }

    skips
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn match_ci_at(haystack: &str, byte_start: usize, phrase_lower: &[char]) -> Option<usize> {
    let mut chars = haystack[byte_start..].char_indices();
    let mut pi = 0usize;
    for (rel, ch) in chars.by_ref() {
        for lc in ch.to_lowercase() {
            if pi >= phrase_lower.len() || lc != phrase_lower[pi] {
                return None;
            }
            pi += 1;
        }
        if pi == phrase_lower.len() {
            return Some(byte_start + rel + ch.len_utf8());
        }
    }
    None
}

/// Find the byte span `(start, end)` of the first plain-text occurrence of `phrase` in `markdown`,
/// skipping `[[wikilinks]]`, `[links](url)`, code spans/fences, `<tags>`, and bare URLs.
pub fn find_unlinked_mention(markdown: &str, phrase: &str) -> Option<(usize, usize)> {
    let target = phrase.trim();
    if target.chars().count() < 2 {
        return None;
    }
    let phrase_lower: Vec<char> = target.chars().flat_map(|c| c.to_lowercase()).collect();
    if phrase_lower.is_empty() {
        return None;
    }
    let skips = collect_skip_ranges(markdown);

    for (start, _) in markdown.char_indices() {
        let Some(end) = match_ci_at(markdown, start, &phrase_lower) else {
            continue;
        };
        if skips.iter().any(|&(a, b)| start < b && end > a) {
            continue;
        }
        let before_ok = markdown[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c));
        let after_ok = markdown[end..]
            .chars()
            .next()
            .is_none_or(|c| !is_word_char(c));
        if before_ok && after_ok {
            return Some((start, end));
        }
    }
    None
}

/// Replace the first unlinked plain-text mention of `title` in `markdown` with `[[Title]]`
/// (or `[[Title|written]]` when casing differs). Returns `None` if no unlinked mention exists.
pub fn link_first_mention(markdown: &str, title: &str) -> Option<String> {
    let clean_title = title.trim();
    let (start, end) = find_unlinked_mention(markdown, clean_title)?;
    let written = &markdown[start..end];
    let replacement = if written == clean_title {
        format!("[[{clean_title}]]")
    } else {
        format!("[[{clean_title}|{written}]]")
    };
    let mut out = String::with_capacity(markdown.len() + replacement.len());
    out.push_str(&markdown[..start]);
    out.push_str(&replacement);
    out.push_str(&markdown[end..]);
    Some(out)
}

fn is_hex_str(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Strip Notion export IDs (`"<Title> <32hex>"` or `"<Title> <4hex>-<4hex>"`) and extensions.
pub fn strip_notion_id(name: &str) -> String {
    let base = name
        .trim()
        .strip_suffix(".md")
        .or_else(|| name.trim().strip_suffix(".csv"))
        .or_else(|| name.trim().strip_suffix(".html"))
        .unwrap_or_else(|| name.trim());

    // Match trailing 32-hex ID (separated by space or '-')
    if base.len() >= 32 {
        let split_at = base.len() - 32;
        if base.is_char_boundary(split_at) {
            let suffix = &base[split_at..];
            if is_hex_str(suffix) {
                let prefix = base[..split_at].trim_end_matches([' ', '-']).trim();
                if !prefix.is_empty() {
                    return prefix.to_owned();
                }
            }
        }
    }
    // Match 2025 short folder suffix "<title> abcd-ef12"
    if base.len() >= 9 {
        let split_at = base.len() - 9;
        if base.is_char_boundary(split_at) {
            let tail = &base[split_at..];
            let tb = tail.as_bytes();
            if tb[4] == b'-' && is_hex_str(&tail[..4]) && is_hex_str(&tail[5..]) {
                let prefix = base[..split_at].trim_end_matches([' ', '-']).trim();
                if !prefix.is_empty() {
                    return prefix.to_owned();
                }
            }
        }
    }
    base.to_owned()
}

/// Parse a Notion CSV export filename such as `"Tasks <32hex>.csv"` or `"Tasks <32hex>_all.csv"`.
pub fn parse_notion_csv_name(filename: &str) -> Option<(String, bool)> {
    let base = filename.rsplit('/').next().unwrap_or(filename).trim();
    if !base.to_ascii_lowercase().ends_with(".csv") {
        return None;
    }
    let stem = &base[..base.len() - 4];
    let (core, is_all) = if let Some(s) = stem.strip_suffix("_all") {
        (s, true)
    } else {
        (stem, false)
    };
    let clean = strip_notion_id(core);
    if clean.is_empty() {
        return None;
    }
    Some((clean, is_all))
}

fn percent_decode_lossy(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let Ok(hex_str) = std::str::from_utf8(&raw[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            bytes.push(val);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Rewrite internal Notion relative `[label](Page%20Name%20<32hex>.md)` links into NoteSys `[[wikilinks]]`.
pub fn rewrite_notion_md_links(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;

    while let Some(open_b) = rest.find('[') {
        // Keep image syntax `![alt](path)` untouched
        if open_b > 0 && rest.as_bytes()[open_b - 1] == b'!' {
            out.push_str(&rest[..=open_b]);
            rest = &rest[open_b + 1..];
            continue;
        }
        // Keep existing `[[wikilinks]]` untouched
        if rest[open_b..].starts_with("[[") {
            let end_w = rest[open_b + 2..].find("]]").map_or(rest.len(), |p| open_b + 2 + p + 2);
            out.push_str(&rest[..end_w]);
            rest = &rest[end_w..];
            continue;
        }
        out.push_str(&rest[..open_b]);
        let after_open = &rest[open_b + 1..];
        let Some(close_b) = after_open.find(']') else {
            out.push('[');
            rest = after_open;
            continue;
        };
        let label = &after_open[..close_b];
        let after_label = &after_open[close_b + 1..];
        if !after_label.starts_with('(') {
            out.push('[');
            out.push_str(label);
            out.push(']');
            rest = after_label;
            continue;
        }
        let Some(close_p) = after_label[1..].find(')') else {
            out.push('[');
            out.push_str(label);
            out.push(']');
            rest = after_label;
            continue;
        };
        let href = after_label[1..1 + close_p].trim();
        let lower_href = href.to_ascii_lowercase();
        if !lower_href.starts_with("http://")
            && !lower_href.starts_with("https://")
            && lower_href.ends_with(".md")
        {
            let last_seg = href.rsplit('/').next().unwrap_or(href);
            let decoded = percent_decode_lossy(last_seg);
            let target = strip_notion_id(&decoded);
            if !target.is_empty() {
                if label.trim().eq_ignore_ascii_case(&target) {
                    out.push_str(&format!("[[{target}]]"));
                } else {
                    out.push_str(&format!("[[{target}|{}]]", label.trim()));
                }
                rest = &after_label[1 + close_p + 1..];
                continue;
            }
        }
        out.push('[');
        out.push_str(label);
        out.push_str("](");
        out.push_str(href);
        out.push(')');
        rest = &after_label[1 + close_p + 1..];
    }
    out.push_str(rest);
    out
}

fn infer_notion_csv_database(title: &str, csv_bytes: &[u8]) -> Result<DatabaseSchema, String> {
    let mut rdr = csv::ReaderBuilder::new()
        .flexible(true)
        .from_reader(csv_bytes);
    let headers: Vec<String> = rdr
        .headers()
        .map_err(|e| format!("CSV header error in {title}: {e}"))?
        .iter()
        .map(|s| s.trim_start_matches('\u{feff}').trim().to_owned())
        .collect();
    if headers.is_empty() {
        return Err(format!("CSV '{title}' has no columns"));
    }

    let mut raw_rows: Vec<Vec<String>> = Vec::new();
    for rec in rdr.records() {
        let rec = rec.map_err(|e| format!("CSV row error in {title}: {e}"))?;
        let vals: Vec<String> = (0..headers.len())
            .map(|idx| rec.get(idx).unwrap_or("").trim().to_owned())
            .collect();
        raw_rows.push(vals);
    }

    let mut prop_defs: Vec<PropertyDef> = Vec::with_capacity(headers.len());
    for (ci, name) in headers.iter().enumerate() {
        let col_vals: Vec<&str> = raw_rows
            .iter()
            .filter_map(|r| r.get(ci).map(String::as_str))
            .filter(|s| !s.is_empty())
            .collect();

        let kind = if ci == 0 || col_vals.is_empty() {
            PropertyType::Text
        } else if col_vals.iter().all(|v| matches!(v.to_ascii_lowercase().as_str(), "yes" | "no" | "true" | "false" | "checked" | "unchecked")) {
            PropertyType::Checkbox
        } else if col_vals.iter().all(|v| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").is_ok()) {
            PropertyType::Date
        } else if col_vals.iter().all(|v| v.parse::<f64>().is_ok_and(f64::is_finite)) {
            PropertyType::Number
        } else {
            let mut uniq: Vec<String> = Vec::new();
            for v in &col_vals {
                let s = (*v).to_owned();
                if !uniq.contains(&s) {
                    uniq.push(s);
                }
            }
            if !uniq.is_empty() && uniq.len() <= 8 && uniq.len() * 2 <= col_vals.len().max(2) {
                PropertyType::Select
            } else {
                PropertyType::Text
            }
        };

        let mut pdef = PropertyDef::new(name, kind);
        if kind == PropertyType::Select {
            for v in &col_vals {
                let s = (*v).to_owned();
                if !pdef.options.contains(&s) {
                    pdef.options.push(s);
                }
            }
        }
        prop_defs.push(pdef);
    }

    let rows: Vec<DatabaseRow> = raw_rows
        .into_iter()
        .map(|vals| {
            let mut cells = BTreeMap::new();
            for (ci, p) in prop_defs.iter().enumerate() {
                let raw = vals.get(ci).map(String::as_str).unwrap_or("");
                if raw.is_empty() {
                    continue;
                }
                let val = match p.kind {
                    PropertyType::Checkbox => PropValue {
                        checked: matches!(raw.to_ascii_lowercase().as_str(), "yes" | "true" | "checked"),
                        ..Default::default()
                    },
                    PropertyType::Number => PropValue {
                        text: raw.to_owned(),
                        number: raw.parse::<f64>().unwrap_or(0.0),
                        ..Default::default()
                    },
                    _ => PropValue {
                        text: raw.to_owned(),
                        ..Default::default()
                    },
                };
                cells.insert(p.id, val);
            }
            DatabaseRow::new(cells)
        })
        .collect();

    Ok(DatabaseSchema {
        id: Uuid::new_v4(),
        title: title.to_owned(),
        properties: prop_defs,
        rows,
        views: vec![
            SavedView::new("Table", DatabaseViewKind::Table),
            SavedView::new("Board", DatabaseViewKind::Board),
        ],
        active_view: 0,
        row_templates: Vec::new(),
        row_button: None,
    })
}

/// Import a Notion workspace `.zip` export (Markdown pages + CSV databases), preferring `_all.csv`
/// canonical data over view-filtered CSVs.
pub fn import_notion_zip_bytes(bytes: &[u8]) -> Result<(Vec<Notebook>, Vec<DatabaseSchema>), String> {
    let reader = std::io::Cursor::new(bytes);
    let mut zip = zip::ZipArchive::new(reader).map_err(|e| format!("Invalid ZIP archive: {e}"))?;

    let mut notebooks = Vec::new();
    let mut csv_candidates: HashMap<String, (bool, Vec<u8>)> = HashMap::new();

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("ZIP entry error: {e}"))?;
        if !entry.is_file() {
            continue;
        }
        let name = entry.name().replace('\\', "/");
        let lower = name.to_ascii_lowercase();
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed reading {name}: {e}"))?;

        if lower.ends_with(".md") {
            let text = String::from_utf8_lossy(&buf);
            let stem = name.rsplit('/').next().unwrap_or(&name);
            let title = strip_notion_id(stem);
            let rewritten = rewrite_notion_md_links(&text);
            let nb = super::knowledge_files::markdown_note(&title, &rewritten, None);
            notebooks.push(nb);
        } else if let Some((db_title, is_all)) = parse_notion_csv_name(&name) {
            match csv_candidates.get(&db_title) {
                Some((existing_all, _)) if *existing_all && !is_all => {}
                _ => {
                    csv_candidates.insert(db_title, (is_all, buf));
                }
            }
        }
    }

    let mut databases = Vec::with_capacity(csv_candidates.len());
    let mut sorted_keys: Vec<String> = csv_candidates.keys().cloned().collect();
    sorted_keys.sort();
    for title in sorted_keys {
        if let Some((_, data)) = csv_candidates.remove(&title)
            && let Ok(db) = infer_notion_csv_database(&title, &data)
        {
            databases.push(db);
        }
    }

    Ok((notebooks, databases))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn unlinked_mention_skips_links_code_urls_and_preserves_alias() {
        let md = "See [[Rust]], `Rust`, https://example.com/Rust, then read about rust systems.";
        let hit = find_unlinked_mention(md, "Rust").unwrap();
        assert_eq!(&md[hit.0..hit.1], "rust");
        let linked = link_first_mention(md, "Rust").unwrap();
        assert!(linked.ends_with("about [[Rust|rust]] systems."));
        assert!(link_first_mention("Already [[Rust]]!", "Rust").is_none());
    }

    #[test]
    fn notion_id_stripping_and_zip_import_prefers_all_csv() {
        assert_eq!(strip_notion_id("Project Roadmap 0123456789abcdef0123456789abcdef.md"), "Project Roadmap");
        assert_eq!(strip_notion_id("Notes a1b2-c3d4"), "Notes");
        assert_eq!(
            parse_notion_csv_name("Tasks 0123456789abcdef0123456789abcdef_all.csv"),
            Some(("Tasks".into(), true))
        );

        let mut raw = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut raw));
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Home 0123456789abcdef0123456789abcdef.md", opts).unwrap();
            zw.write_all(b"# Home\nCheck [Tasks](Tasks%20abcdef0123456789abcdef0123456789.md).").unwrap();
            zw.start_file("Tasks abcdef0123456789abcdef0123456789.csv", opts).unwrap();
            zw.write_all(b"Name,Done\nFiltered only,no\n").unwrap();
            zw.start_file("Tasks abcdef0123456789abcdef0123456789_all.csv", opts).unwrap();
            zw.write_all(b"Name,Done,Score\nItem A,yes,95\nItem B,no,80\n").unwrap();
            zw.finish().unwrap();
        }
        let (notes, dbs) = import_notion_zip_bytes(&raw).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Home");
        assert!(notes[0].flow_text.contains("[[Tasks]]"));
        assert_eq!(dbs.len(), 1);
        assert_eq!(dbs[0].title, "Tasks");
        assert_eq!(dbs[0].rows.len(), 2);
    }

    #[test]
    fn quick_capture_and_outline_work() {
        let out = append_quick_capture("", "Buy ink cartridges", "09:42");
        assert_eq!(out, "- 09:42 Buy ink cartridges\n");
        let out2 = append_quick_capture(&out, "Second note", "09:45");
        assert_eq!(out2, "- 09:42 Buy ink cartridges\n- 09:45 Second note\n");

        let mut nb = Notebook::new_text_document("Doc", None);
        nb.flow_text = "# Intro\n## Details\nBody".into();
        let headings = extract_outline(&nb, 0);
        assert_eq!(headings.len(), 2);
        assert_eq!(headings[0].level, 1);
        assert_eq!(headings[1].text, "Details");
    }
}
