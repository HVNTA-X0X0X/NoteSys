//! Lossless Markdown import & export for `TextDocument`.

use crate::document::{Paragraph, ParagraphKind, TextDocument, TextTable};

impl TextDocument {
    /// Parse Markdown headings, lists, checklists, quotes, code fences, and tables into a `TextDocument`.
    pub fn from_markdown(md: &str) -> Self {
        let mut doc = Self::default();
        doc.paragraphs.clear();
        let mut lines = md.lines().peekable();
        let mut in_code: Option<(String, Vec<String>)> = None;

        while let Some(raw) = lines.next() {
            let line = raw.trim_end_matches('\r');
            if let Some((lang, buf)) = in_code.as_mut() {
                if line.trim_start().starts_with("```") {
                    let body = buf.join("\n");
                    let language = lang.clone();
                    in_code = None;
                    doc.push_paragraph(ParagraphKind::CodeBlock { language }, body);
                } else {
                    buf.push(line.to_owned());
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix("```") {
                in_code = Some((rest.trim().to_owned(), Vec::new()));
                continue;
            }
            if line.trim() == "---" || line.trim() == "\\pagebreak" {
                doc.push_paragraph(ParagraphKind::PageBreak, "");
                continue;
            }
            if line.trim_start().starts_with('|') && line.trim_end().ends_with('|') {
                let parse_row = |l: &str| -> Vec<String> {
                    l.trim()
                        .trim_matches('|')
                        .split('|')
                        .map(|c| c.trim().to_owned())
                        .collect()
                };
                let mut rows = vec![parse_row(line)];
                while let Some(&next) = lines.peek() {
                    let t = next.trim();
                    if t.starts_with('|') && t.ends_with('|') {
                        lines.next();
                        let cells = parse_row(t);
                        let is_sep = cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
                        if !is_sep {
                            rows.push(cells);
                        }
                    } else {
                        break;
                    }
                }
                let idx = doc.push_paragraph(ParagraphKind::Body, "");
                doc.paragraphs[idx].table = Some(TextTable { rows });
                continue;
            }
            let hashes = line.bytes().take_while(|&b| b == b'#').count();
            if (1..=6).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
                doc.push_paragraph(ParagraphKind::Heading(hashes as u8), &line[hashes + 1..]);
                continue;
            }
            if let Some(rest) = line.strip_prefix("> ") {
                doc.push_paragraph(ParagraphKind::Quote, rest);
                continue;
            }
            let indent = (line.bytes().take_while(|&b| b == b' ').count() / 2).min(8) as u8;
            let trimmed = line.trim_start();
            if let Some(rest) = trimmed.strip_prefix("- [x] ").or_else(|| trimmed.strip_prefix("- [X] ")) {
                doc.push_paragraph(ParagraphKind::CheckItem { checked: true, indent }, rest);
            } else if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
                doc.push_paragraph(ParagraphKind::CheckItem { checked: false, indent }, rest);
            } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
                doc.push_paragraph(ParagraphKind::BulletItem { indent }, rest);
            } else if let Some((num_s, rest)) = trimmed.split_once(". ")
                && let Ok(num) = num_s.parse::<u32>()
            {
                doc.push_paragraph(ParagraphKind::NumberedItem { indent, number: num }, rest);
            } else {
                doc.push_paragraph(ParagraphKind::Body, line);
            }
        }
        if let Some((language, buf)) = in_code {
            doc.push_paragraph(ParagraphKind::CodeBlock { language }, buf.join("\n"));
        }
        if doc.paragraphs.is_empty() {
            doc.paragraphs.push(Paragraph::new(1, ParagraphKind::Body, ""));
        }
        doc
    }

    /// Serialize the `TextDocument` back to clean portable Markdown.
    pub fn to_markdown(&self) -> String {
        let mut out = Vec::with_capacity(self.paragraphs.len());
        for p in &self.paragraphs {
            if let Some(table) = &p.table {
                for (ri, row) in table.rows.iter().enumerate() {
                    out.push(format!("| {} |", row.join(" | ")));
                    if ri == 0 {
                        let sep = vec!["---"; row.len().max(1)].join(" | ");
                        out.push(format!("| {sep} |"));
                    }
                }
                continue;
            }
            match &p.kind {
                ParagraphKind::Body => out.push(p.text.clone()),
                ParagraphKind::Heading(lvl) => {
                    let n = usize::from((*lvl).clamp(1, 6));
                    out.push(format!("{} {}", "#".repeat(n), p.text));
                }
                ParagraphKind::BulletItem { indent } => {
                    out.push(format!("{}- {}", "  ".repeat(usize::from(*indent)), p.text));
                }
                ParagraphKind::NumberedItem { indent, number } => {
                    out.push(format!("{}{number}. {}", "  ".repeat(usize::from(*indent)), p.text));
                }
                ParagraphKind::CheckItem { checked, indent } => {
                    let mark = if *checked { "x" } else { " " };
                    out.push(format!("{}- [{mark}] {}", "  ".repeat(usize::from(*indent)), p.text));
                }
                ParagraphKind::Quote => out.push(format!("> {}", p.text)),
                ParagraphKind::CodeBlock { language } => {
                    out.push(format!("```{language}\n{}\n```", p.text));
                }
                ParagraphKind::PageBreak => out.push("---".into()),
            }
        }
        out.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{CharStyle, Cursor, Selection};
    use crate::layout::{PageMetrics, PaginationEngine};

    #[test]
    fn incremental_layout_only_recomputes_edited_paragraph_and_paginates() {
        let mut doc = TextDocument::from_plain_text("Deutsch: Größe & Übung\nFrançais: Élève cœur\nEspañol: ¿Año nuevo?\nEnglish: Summary");
        let mut engine = PaginationEngine::default();
        let metrics = PageMetrics { content_height_pt: 60.0, ..PageMetrics::default() };

        let pages1 = engine.paginate(&doc, metrics);
        assert_eq!(engine.last_recomputed_paragraphs, 4);
        assert!(pages1.len() >= 2);

        doc.selection = Selection::caret(Cursor { paragraph: 1, byte: doc.paragraphs[1].text.len() });
        doc.insert_text("!");
        let _pages2 = engine.paginate(&doc, metrics);
        assert_eq!(engine.last_recomputed_paragraphs, 1);

        assert!(doc.undo());
        assert_eq!(doc.paragraphs[1].text, "Français: Élève cœur");
        assert!(doc.redo());
        assert_eq!(doc.paragraphs[1].text, "Français: Élève cœur!");
    }

    #[test]
    fn markdown_tables_checklists_headings_and_search_replace_roundtrip() {
        let md = "# Prüfung\n- [x] Chemie\n- [ ] Physik\n| Fach | Note |\n| --- | --- |\n| Mathe | 5.5 |\n> Zitat";
        let mut doc = TextDocument::from_markdown(md);
        assert_eq!(doc.to_markdown(), md);
        assert_eq!(doc.find_all("physik", false).len(), 1);
        assert_eq!(doc.replace_all("Physik", "Optik"), 1);
        assert!(doc.to_markdown().contains("- [ ] Optik"));

        let heading = &mut doc.paragraphs[0];
        heading.apply_style(0, heading.text.len(), CharStyle { bold: true, ..Default::default() });
        assert_eq!(doc.paragraphs[0].runs.len(), 1);
    }
}
