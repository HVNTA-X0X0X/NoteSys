//! Unified Markup List aggregator, filter/sort/group/custom-column engine,
//! annotation reply helper, apply-to-multiple-pages, CSV export/import, and Adobe XFDF export/import.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use chrono::Utc;
use uuid::Uuid;

use crate::model::document::{Notebook, Page};
use crate::model::ink::{
    AnnotationReply, CommentEntry, RgbaColor, ShapeKind, StickyNote, TextBox, TextMarkup,
    TextMarkupKind, VectorShape,
};

const MM_TO_PT: f32 = 72.0 / 25.4;
const PT_TO_MM: f32 = 25.4 / 72.0;

#[derive(Debug, Clone)]
pub struct MarkupRow {
    pub id: Uuid,
    pub page_index: usize,
    pub page_number: usize,
    pub kind_label: String,
    pub subject: String,
    pub contents: String,
    pub author: String,
    pub color_hex: String,
    pub opacity: f32,
    pub reply_count: usize,
    pub numeric_value: Option<f64>,
    pub custom_fields: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkupSortField {
    #[default]
    Page,
    Kind,
    Author,
    Color,
    Subject,
    NumericValue,
    Replies,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkupGroupBy {
    #[default]
    None,
    Page,
    Kind,
    Author,
    Color,
}

#[derive(Debug, Clone, Default)]
pub struct MarkupQuery {
    pub search: String,
    pub kind_filter: Option<String>,
    pub author_filter: Option<String>,
    pub color_filter: Option<String>,
    pub sort_by: MarkupSortField,
    pub descending: bool,
    pub group_by: MarkupGroupBy,
}

#[derive(Debug, Clone, Default)]
pub struct MarkupAggregations {
    pub count: usize,
    pub reply_total: usize,
    pub numeric_sum: f64,
    pub numeric_avg: Option<f64>,
    pub custom_numeric_sums: HashMap<String, f64>,
}

fn color_to_hex(c: RgbaColor) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn shape_metric(sh: &VectorShape) -> Option<f64> {
    if sh.points.len() < 2 {
        return None;
    }
    match sh.kind {
        ShapeKind::Line | ShapeKind::Arrow | ShapeKind::Polyline => {
            let mut sum = 0.0f64;
            for w in sh.points.windows(2) {
                let (dx, dy) = ((w[1].0 - w[0].0) as f64, (w[1].1 - w[0].1) as f64);
                sum += (dx * dx + dy * dy).sqrt();
            }
            Some(sum)
        }
        ShapeKind::Rectangle | ShapeKind::CloudedRectangle | ShapeKind::Ellipse | ShapeKind::Circle => {
            let (a, b) = (sh.points[0], sh.points[1]);
            Some(((b.0 - a.0).abs() as f64) * ((b.1 - a.1).abs() as f64))
        }
        _ => None,
    }
}

pub fn collect_markup_rows(notebook: &Notebook) -> Vec<MarkupRow> {
    let mut rows = Vec::new();
    for (p_idx, page) in notebook.pages.iter().enumerate() {
        let p_num = p_idx + 1;
        for tm in &page.text_markups {
            let excerpt = if tm.note.is_empty() { tm.text_excerpt.clone() } else { format!("{} — {}", tm.text_excerpt, tm.note) };
            rows.push(MarkupRow {
                id: tm.id,
                page_index: p_idx,
                page_number: p_num,
                kind_label: tm.kind.label().to_string(),
                subject: format!("Text {}", tm.kind.label()),
                contents: excerpt.trim().to_string(),
                author: tm.author.clone(),
                color_hex: color_to_hex(tm.color),
                opacity: tm.opacity,
                reply_count: tm.replies.len(),
                numeric_value: None,
                custom_fields: tm.custom_fields.clone(),
            });
        }
        for sh in &page.shapes {
            rows.push(MarkupRow {
                id: sh.id,
                page_index: p_idx,
                page_number: p_num,
                kind_label: sh.kind.label().to_string(),
                subject: format!("Shape: {}", sh.kind.label()),
                contents: sh.callout_text.clone().unwrap_or_default(),
                author: sh.author.clone(),
                color_hex: color_to_hex(sh.stroke_color),
                opacity: sh.opacity,
                reply_count: sh.replies.len(),
                numeric_value: shape_metric(sh),
                custom_fields: HashMap::new(),
            });
        }
        for sn in &page.sticky_notes {
            let author = sn.comments.first().map(|c| c.author.clone()).unwrap_or_default();
            rows.push(MarkupRow {
                id: sn.id,
                page_index: p_idx,
                page_number: p_num,
                kind_label: "Sticky Note".to_string(),
                subject: "Sticky Note".to_string(),
                contents: sn.text.clone(),
                author,
                color_hex: color_to_hex(sn.color),
                opacity: 1.0,
                reply_count: sn.comments.len(),
                numeric_value: None,
                custom_fields: HashMap::new(),
            });
        }
        for tb in &page.text_boxes {
            if tb.text.trim().is_empty() {
                continue;
            }
            let author = tb.comments.first().map(|c| c.author.clone()).unwrap_or_default();
            rows.push(MarkupRow {
                id: tb.id,
                page_index: p_idx,
                page_number: p_num,
                kind_label: "Text Box".to_string(),
                subject: "Text Box".to_string(),
                contents: tb.text.clone(),
                author,
                color_hex: color_to_hex(tb.color),
                opacity: 1.0,
                reply_count: tb.comments.len(),
                numeric_value: None,
                custom_fields: HashMap::new(),
            });
        }
        for tp in &page.tape_strips {
            rows.push(MarkupRow {
                id: tp.id,
                page_index: p_idx,
                page_number: p_num,
                kind_label: "Study Tape".to_string(),
                subject: "Study Tape".to_string(),
                contents: if tp.revealed { "Revealed" } else { "Hidden" }.to_string(),
                author: String::new(),
                color_hex: color_to_hex(tp.color),
                opacity: 1.0,
                reply_count: 0,
                numeric_value: None,
                custom_fields: HashMap::new(),
            });
        }
        for m in &page.measurements {
            let (val, cap) = crate::engine::measure::evaluate_measurement(page, m);
            rows.push(MarkupRow {
                id: m.id,
                page_index: p_idx,
                page_number: p_num,
                kind_label: m.kind.label().to_string(),
                subject: format!("Measure: {}", m.kind.label()),
                contents: cap,
                author: m.author.clone(),
                color_hex: color_to_hex(m.color),
                opacity: m.opacity,
                reply_count: m.replies.len(),
                numeric_value: Some(val),
                custom_fields: m.custom_fields.clone(),
            });
        }
    }
    rows
}

pub fn filter_and_sort_rows(rows: &[MarkupRow], q: &MarkupQuery) -> Vec<MarkupRow> {
    use std::fmt::Write;
    let needle = q.search.trim().to_lowercase();
    let mut hay = String::new();
    let push_lower = |out: &mut String, s: &str| {
        if s.is_ascii() {
            out.extend(s.bytes().map(|b| (b as char).to_ascii_lowercase()));
        } else {
            out.push_str(&s.to_lowercase());
        }
    };
    let mut out = Vec::new();
    for r in rows {
        if let Some(kf) = &q.kind_filter
            && !kf.is_empty()
            && !r.kind_label.eq_ignore_ascii_case(kf)
        {
            continue;
        }
        if let Some(af) = &q.author_filter
            && !af.is_empty()
            && !r.author.eq_ignore_ascii_case(af)
        {
            continue;
        }
        if let Some(cf) = &q.color_filter
            && !cf.is_empty()
            && !r.color_hex.eq_ignore_ascii_case(cf)
        {
            continue;
        }
        if !needle.is_empty() {
            hay.clear();
            push_lower(&mut hay, &r.subject);
            hay.push(' ');
            push_lower(&mut hay, &r.contents);
            hay.push(' ');
            push_lower(&mut hay, &r.author);
            hay.push(' ');
            push_lower(&mut hay, &r.kind_label);
            let _ = write!(&mut hay, " p{}", r.page_number);
            if !hay.contains(&needle) {
                continue;
            }
        }
        out.push(r.clone());
    }

    out.sort_by(|a, b| {
        let ord = match q.sort_by {
            MarkupSortField::Page => a.page_index.cmp(&b.page_index),
            MarkupSortField::Kind => a.kind_label.cmp(&b.kind_label),
            MarkupSortField::Author => a.author.cmp(&b.author),
            MarkupSortField::Color => a.color_hex.cmp(&b.color_hex),
            MarkupSortField::Subject => a.subject.cmp(&b.subject),
            MarkupSortField::NumericValue => a
                .numeric_value
                .unwrap_or(0.0)
                .total_cmp(&b.numeric_value.unwrap_or(0.0)),
            MarkupSortField::Replies => a.reply_count.cmp(&b.reply_count),
        };
        if q.descending { ord.reverse() } else { ord }
    });
    out
}

pub fn group_rows(rows: &[MarkupRow], by: MarkupGroupBy) -> Vec<(String, Vec<MarkupRow>)> {
    if by == MarkupGroupBy::None {
        return vec![("All Markups".to_string(), rows.to_vec())];
    }
    let mut map: BTreeMap<String, Vec<MarkupRow>> = BTreeMap::new();
    for r in rows {
        let key = match by {
            MarkupGroupBy::None => "All".to_string(),
            MarkupGroupBy::Page => format!("Page {}", r.page_number),
            MarkupGroupBy::Kind => r.kind_label.clone(),
            MarkupGroupBy::Author => {
                if r.author.is_empty() { "(Unattributed)".to_string() } else { r.author.clone() }
            }
            MarkupGroupBy::Color => r.color_hex.clone(),
        };
        map.entry(key).or_default().push(r.clone());
    }
    map.into_iter().collect()
}

pub fn compute_aggregations(rows: &[MarkupRow], custom_columns: &[String]) -> MarkupAggregations {
    let mut agg = MarkupAggregations { count: rows.len(), ..Default::default() };
    let mut num_count = 0usize;
    for r in rows {
        agg.reply_total += r.reply_count;
        if let Some(v) = r.numeric_value {
            agg.numeric_sum += v;
            num_count += 1;
        }
        for col in custom_columns {
            if let Some(raw) = r.custom_fields.get(col)
                && let Ok(v) = raw.trim().parse::<f64>()
            {
                *agg.custom_numeric_sums.entry(col.clone()).or_insert(0.0) += v;
            }
        }
    }
    if num_count > 0 {
        agg.numeric_avg = Some(agg.numeric_sum / num_count as f64);
    }
    agg
}

pub fn add_reply_to_annotation(page: &mut Page, target_id: Uuid, author: &str, body: &str) -> bool {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return false;
    }
    let who = if author.trim().is_empty() { "Author".to_string() } else { author.trim().to_string() };
    for tm in &mut page.text_markups {
        if tm.id == target_id {
            tm.replies.push(AnnotationReply {
                id: Uuid::new_v4(),
                author: who,
                body: trimmed.to_string(),
                created_at: Utc::now(),
            });
            page.bump_dirty();
            return true;
        }
    }
    for sh in &mut page.shapes {
        if sh.id == target_id {
            sh.replies.push(AnnotationReply {
                id: Uuid::new_v4(),
                author: who,
                body: trimmed.to_string(),
                created_at: Utc::now(),
            });
            page.bump_dirty();
            return true;
        }
    }
    for sn in &mut page.sticky_notes {
        if sn.id == target_id {
            sn.comments.push(CommentEntry {
                id: Uuid::new_v4(),
                author: who,
                body: trimmed.to_string(),
                timestamp: Utc::now().to_rfc3339(),
            });
            page.bump_dirty();
            return true;
        }
    }
    for tb in &mut page.text_boxes {
        if tb.id == target_id {
            tb.comments.push(CommentEntry {
                id: Uuid::new_v4(),
                author: who,
                body: trimmed.to_string(),
                timestamp: Utc::now().to_rfc3339(),
            });
            page.bump_dirty();
            return true;
        }
    }
    for m in &mut page.measurements {
        if m.id == target_id {
            m.replies.push(AnnotationReply {
                id: Uuid::new_v4(),
                author: who,
                body: trimmed.to_string(),
                created_at: Utc::now(),
            });
            page.bump_dirty();
            return true;
        }
    }
    false
}

/// Apply an annotation found on `source_page_idx` to all valid indices in `target_pages`.
pub fn apply_annotation_to_pages(
    notebook: &mut Notebook,
    source_page_idx: usize,
    annotation_id: Uuid,
    target_pages: &[usize],
) -> usize {
    let Some(src) = notebook.pages.get(source_page_idx).cloned() else {
        return 0;
    };
    let mut applied = 0usize;
    let total_pages = notebook.pages.len();
    for &p_idx in target_pages {
        if p_idx == source_page_idx || p_idx >= total_pages {
            continue;
        }
        let dst = &mut notebook.pages[p_idx];
        if let Some(sh) = src.shapes.iter().find(|s| s.id == annotation_id) {
            let mut c = sh.clone();
            c.id = Uuid::new_v4();
            dst.shapes.push(c);
            dst.bump_dirty();
            applied += 1;
        } else if let Some(tb) = src.text_boxes.iter().find(|t| t.id == annotation_id) {
            let mut c = tb.clone();
            c.id = Uuid::new_v4();
            dst.text_boxes.push(c);
            dst.bump_dirty();
            applied += 1;
        } else if let Some(sn) = src.sticky_notes.iter().find(|s| s.id == annotation_id) {
            let mut c = sn.clone();
            c.id = Uuid::new_v4();
            dst.sticky_notes.push(c);
            dst.bump_dirty();
            applied += 1;
        } else if let Some(tm) = src.text_markups.iter().find(|t| t.id == annotation_id) {
            let mut c = tm.clone();
            c.id = Uuid::new_v4();
            dst.text_markups.push(c);
            dst.bump_dirty();
            applied += 1;
        } else if let Some(img) = src.images.iter().find(|i| i.id == annotation_id) {
            let mut c = img.clone();
            c.id = Uuid::new_v4();
            dst.images.push(c);
            dst.bump_dirty();
            applied += 1;
        } else if let Some(m) = src.measurements.iter().find(|x| x.id == annotation_id) {
            let mut c = m.clone();
            c.id = Uuid::new_v4();
            dst.measurements.push(c);
            dst.bump_dirty();
            applied += 1;
        }
    }
    applied
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn export_markups_csv(rows: &[MarkupRow], custom_columns: &[String]) -> String {
    let mut out = String::new();
    out.push_str("ID,Page,Kind,Subject,Contents,Author,Color,Opacity,Replies,NumericValue");
    for col in custom_columns {
        let _ = write!(out, ",{}", csv_escape(col));
    }
    out.push('\n');
    for r in rows {
        let num = r.numeric_value.map(|v| format!("{v:.3}")).unwrap_or_default();
        let _ = write!(
            out,
            "{},{},{},{},{},{},{},{:.2},{},{}",
            r.id,
            r.page_number,
            csv_escape(&r.kind_label),
            csv_escape(&r.subject),
            csv_escape(&r.contents),
            csv_escape(&r.author),
            r.color_hex,
            r.opacity,
            r.reply_count,
            num
        );
        for col in custom_columns {
            let v = r.custom_fields.get(col).map(|s| s.as_str()).unwrap_or("");
            let _ = write!(out, ",{}", csv_escape(v));
        }
        out.push('\n');
    }
    out
}

fn parse_csv_line(line: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    let mut in_quotes = false;
    while i < chars.len() {
        let c = chars[i];
        if in_quotes {
            if c == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    cur.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == ',' {
            cols.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
        i += 1;
    }
    cols.push(cur);
    cols
}

pub fn import_markups_csv(notebook: &mut Notebook, csv_text: &str) -> Result<usize, String> {
    let mut lines = csv_text.lines().filter(|l| !l.trim().is_empty());
    let Some(header_line) = lines.next() else {
        return Err("CSV is empty".to_string());
    };
    let headers: Vec<String> = parse_csv_line(header_line).into_iter().map(|h| h.trim().to_lowercase()).collect();
    let idx = |name: &str| headers.iter().position(|h| h == name);
    let page_col = idx("page").unwrap_or(1);
    let kind_col = idx("kind").unwrap_or(2);
    let contents_col = idx("contents").unwrap_or(4);
    let author_col = idx("author").unwrap_or(5);
    let color_col = idx("color").unwrap_or(6);

    let mut imported = 0usize;
    for line in lines {
        let cols = parse_csv_line(line);
        if cols.len() <= 2 {
            continue;
        }
        let page_num = cols.get(page_col).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1);
        let p_idx = page_num.saturating_sub(1).min(notebook.pages.len().saturating_sub(1));
        let kind = cols.get(kind_col).map(|s| s.trim()).unwrap_or("Sticky Note");
        let contents = cols.get(contents_col).cloned().unwrap_or_default();
        let author = cols.get(author_col).cloned().unwrap_or_default();
        let color = cols
            .get(color_col)
            .and_then(|s| RgbaColor::from_hex(s.trim()))
            .unwrap_or(RgbaColor::rgb(255, 235, 120));

        let page = &mut notebook.pages[p_idx];
        if kind.eq_ignore_ascii_case("Text Box") {
            page.text_boxes.push(TextBox {
                x: 20.0,
                y: 20.0 + (imported % 8) as f32 * 18.0,
                text: contents,
                color,
                comments: if author.is_empty() {
                    Vec::new()
                } else {
                    vec![CommentEntry {
                        id: Uuid::new_v4(),
                        author,
                        body: "Imported".to_string(),
                        timestamp: Utc::now().to_rfc3339(),
                    }]
                },
                ..Default::default()
            });
        } else {
            page.sticky_notes.push(StickyNote {
                x: 20.0,
                y: 20.0 + (imported % 8) as f32 * 22.0,
                color,
                text: contents,
                comments: if author.is_empty() {
                    Vec::new()
                } else {
                    vec![CommentEntry {
                        id: Uuid::new_v4(),
                        author,
                        body: "Imported".to_string(),
                        timestamp: Utc::now().to_rfc3339(),
                    }]
                },
                ..Default::default()
            });
        }
        page.bump_dirty();
        imported += 1;
    }
    Ok(imported)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn rect_to_pdf_attr(page_h_mm: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> String {
    let lx = x0.min(x1) * MM_TO_PT;
    let rx = x0.max(x1) * MM_TO_PT;
    let by = (page_h_mm - y0.max(y1)) * MM_TO_PT;
    let ty = (page_h_mm - y0.min(y1)) * MM_TO_PT;
    format!("{lx:.2},{by:.2},{rx:.2},{ty:.2}")
}

pub fn export_notebook_xfdf(notebook: &Notebook, source_pdf_name: &str) -> String {
    let mut xml = String::with_capacity(2048);
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str("<xfdf xmlns=\"http://ns.adobe.com/xfdf/\" xml:space=\"preserve\">\n");
    let _ = writeln!(xml, "  <f href=\"{}\"/>", xml_escape(source_pdf_name));
    xml.push_str("  <annots>\n");
    for (p_idx, page) in notebook.pages.iter().enumerate() {
        let ph = page.height_mm;
        for tm in &page.text_markups {
            let tag = match tm.kind {
                TextMarkupKind::Highlight => "highlight",
                TextMarkupKind::Underline => "underline",
                TextMarkupKind::Strikeout => "strikeout",
                TextMarkupKind::Squiggly => "squiggly",
            };
            let a = tm.aabb();
            let rect = rect_to_pdf_attr(ph, a.min_x, a.min_y, a.max_x, a.max_y);
            let mut coords = Vec::new();
            for &[x0, y0, x1, y1] in &tm.quads_mm {
                let lx = x0.min(x1) * MM_TO_PT;
                let rx = x0.max(x1) * MM_TO_PT;
                let ty = (ph - y0.min(y1)) * MM_TO_PT;
                let by = (ph - y0.max(y1)) * MM_TO_PT;
                coords.push(format!("{lx:.2},{ty:.2},{rx:.2},{ty:.2},{lx:.2},{by:.2},{rx:.2},{by:.2}"));
            }
            let _ = writeln!(
                xml,
                "    <{tag} page=\"{p_idx}\" rect=\"{rect}\" coords=\"{}\" color=\"{}\" opacity=\"{:.2}\" name=\"{}\" title=\"{}\">",
                coords.join(","),
                color_to_hex(tm.color),
                tm.opacity,
                tm.id,
                xml_escape(&tm.author)
            );
            let body = if tm.note.is_empty() { &tm.text_excerpt } else { &tm.note };
            let _ = writeln!(xml, "      <contents>{}</contents>", xml_escape(body));
            let _ = writeln!(xml, "    </{tag}>");
        }
        for sh in &page.shapes {
            let a = sh.aabb();
            let rect = rect_to_pdf_attr(ph, a.min_x, a.min_y, a.max_x, a.max_y);
            let color = color_to_hex(sh.stroke_color);
            match sh.kind {
                ShapeKind::Rectangle | ShapeKind::CloudedRectangle => {
                    let _ = writeln!(
                        xml,
                        "    <square page=\"{p_idx}\" rect=\"{rect}\" color=\"{color}\" opacity=\"{:.2}\" width=\"{:.2}\" name=\"{}\" title=\"{}\"/>",
                        sh.opacity,
                        sh.stroke_width_mm * MM_TO_PT,
                        sh.id,
                        xml_escape(&sh.author)
                    );
                }
                ShapeKind::Ellipse | ShapeKind::Circle => {
                    let _ = writeln!(
                        xml,
                        "    <circle page=\"{p_idx}\" rect=\"{rect}\" color=\"{color}\" opacity=\"{:.2}\" width=\"{:.2}\" name=\"{}\"/>",
                        sh.opacity,
                        sh.stroke_width_mm * MM_TO_PT,
                        sh.id
                    );
                }
                ShapeKind::Line | ShapeKind::Arrow if sh.points.len() >= 2 => {
                    let (x0, y0) = sh.points[0];
                    let (x1, y1) = sh.points[1];
                    let _ = writeln!(
                        xml,
                        "    <line page=\"{p_idx}\" rect=\"{rect}\" start=\"{:.2},{:.2}\" end=\"{:.2},{:.2}\" color=\"{color}\" opacity=\"{:.2}\" width=\"{:.2}\" name=\"{}\"/>",
                        x0 * MM_TO_PT,
                        (ph - y0) * MM_TO_PT,
                        x1 * MM_TO_PT,
                        (ph - y1) * MM_TO_PT,
                        sh.opacity,
                        sh.stroke_width_mm * MM_TO_PT,
                        sh.id
                    );
                }
                ShapeKind::CalloutBox | ShapeKind::SpeechBubble => {
                    let _ = writeln!(
                        xml,
                        "    <freetext page=\"{p_idx}\" rect=\"{rect}\" color=\"{color}\" name=\"{}\"><contents>{}</contents></freetext>",
                        sh.id,
                        xml_escape(sh.callout_text.as_deref().unwrap_or(""))
                    );
                }
                ShapeKind::Polyline | ShapeKind::Polygon | ShapeKind::Triangle => {
                    let tag = if sh.kind == ShapeKind::Polyline { "polyline" } else { "polygon" };
                    let verts: Vec<String> = sh
                        .points
                        .iter()
                        .map(|&(x, y)| format!("{:.2},{:.2}", x * MM_TO_PT, (ph - y) * MM_TO_PT))
                        .collect();
                    let _ = writeln!(
                        xml,
                        "    <{tag} page=\"{p_idx}\" rect=\"{rect}\" color=\"{color}\" opacity=\"{:.2}\" name=\"{}\"><vertices>{}</vertices></{tag}>",
                        sh.opacity,
                        sh.id,
                        verts.join(";")
                    );
                }
                _ => {}
            }
        }
        for sn in &page.sticky_notes {
            let rect = rect_to_pdf_attr(ph, sn.x, sn.y, sn.x + 8.0, sn.y + 8.0);
            let _ = writeln!(
                xml,
                "    <text page=\"{p_idx}\" rect=\"{rect}\" color=\"{}\" name=\"{}\"><contents>{}</contents></text>",
                color_to_hex(sn.color),
                sn.id,
                xml_escape(&sn.text)
            );
        }
        for tb in &page.text_boxes {
            let rect = rect_to_pdf_attr(ph, tb.x, tb.y, tb.x + tb.width, tb.y + tb.height);
            let _ = writeln!(
                xml,
                "    <freetext page=\"{p_idx}\" rect=\"{rect}\" color=\"{}\" name=\"{}\"><contents>{}</contents></freetext>",
                color_to_hex(tb.color),
                tb.id,
                xml_escape(&tb.text)
            );
        }
    }
    xml.push_str("  </annots>\n</xfdf>\n");
    xml
}

fn parse_rect_mm(page_h_mm: f32, s: &str) -> Option<[f32; 4]> {
    let nums: Vec<f32> = s.split(',').filter_map(|p| p.trim().parse::<f32>().ok()).collect();
    if nums.len() < 4 {
        return None;
    }
    let x0 = nums[0] * PT_TO_MM;
    let x1 = nums[2] * PT_TO_MM;
    let y_bot = page_h_mm - nums[1] * PT_TO_MM;
    let y_top = page_h_mm - nums[3] * PT_TO_MM;
    Some([x0.min(x1), y_top.min(y_bot), x0.max(x1), y_top.max(y_bot)])
}

pub fn import_xfdf_into_notebook(notebook: &mut Notebook, xml_str: &str) -> Result<usize, String> {
    let doc = roxmltree::Document::parse(xml_str).map_err(|e| format!("XFDF parse error: {e}"))?;
    let Some(annots) = doc.descendants().find(|n| n.has_tag_name("annots")) else {
        return Ok(0);
    };
    let mut count = 0usize;
    for node in annots.children().filter(|n| n.is_element()) {
        let p_idx = node
            .attribute("page")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
            .min(notebook.pages.len().saturating_sub(1));
        let ph = notebook.pages[p_idx].height_mm;
        let rect = node.attribute("rect").and_then(|r| parse_rect_mm(ph, r)).unwrap_or([20.0, 20.0, 60.0, 30.0]);
        let color = node
            .attribute("color")
            .and_then(RgbaColor::from_hex)
            .unwrap_or(RgbaColor::rgb(255, 220, 40));
        let opacity = node.attribute("opacity").and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0);
        let author = node.attribute("title").unwrap_or("").to_string();
        let contents = node
            .children()
            .find(|c| c.has_tag_name("contents"))
            .and_then(|c| c.text())
            .unwrap_or("")
            .to_string();

        let page = &mut notebook.pages[p_idx];
        match node.tag_name().name() {
            tag @ ("highlight" | "underline" | "strikeout" | "squiggly") => {
                let kind = match tag {
                    "underline" => TextMarkupKind::Underline,
                    "strikeout" => TextMarkupKind::Strikeout,
                    "squiggly" => TextMarkupKind::Squiggly,
                    _ => TextMarkupKind::Highlight,
                };
                page.text_markups.push(TextMarkup {
                    id: Uuid::new_v4(),
                    kind,
                    quads_mm: vec![rect],
                    color,
                    opacity,
                    text_excerpt: String::new(),
                    note: contents,
                    author,
                    created_at: Utc::now(),
                    replies: Vec::new(),
                    layer_id: None,
                    custom_fields: HashMap::new(),
                });
                count += 1;
            }
            "text" => {
                page.sticky_notes.push(StickyNote {
                    x: rect[0],
                    y: rect[1],
                    color,
                    text: contents,
                    ..Default::default()
                });
                count += 1;
            }
            "freetext" => {
                page.text_boxes.push(TextBox {
                    x: rect[0],
                    y: rect[1],
                    width: (rect[2] - rect[0]).max(20.0),
                    height: (rect[3] - rect[1]).max(10.0),
                    text: contents,
                    color,
                    ..Default::default()
                });
                count += 1;
            }
            "square" => {
                page.shapes.push(VectorShape {
                    kind: ShapeKind::Rectangle,
                    points: vec![(rect[0], rect[1]), (rect[2], rect[3])],
                    stroke_color: color,
                    opacity,
                    author,
                    ..Default::default()
                });
                count += 1;
            }
            "circle" => {
                page.shapes.push(VectorShape {
                    kind: ShapeKind::Ellipse,
                    points: vec![(rect[0], rect[1]), (rect[2], rect[3])],
                    stroke_color: color,
                    opacity,
                    author,
                    ..Default::default()
                });
                count += 1;
            }
            "line" => {
                page.shapes.push(VectorShape {
                    kind: ShapeKind::Line,
                    points: vec![(rect[0], rect[1]), (rect[2], rect[3])],
                    stroke_color: color,
                    opacity,
                    author,
                    ..Default::default()
                });
                count += 1;
            }
            _ => {}
        }
        page.bump_dirty();
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};

    #[test]
    fn markup_aggregation_replies_csv_and_xfdf_round_trip() {
        let mut nb = Notebook::new("MarkupTest", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));

        let mut custom = HashMap::new();
        custom.insert("Cost".to_string(), "12.5".to_string());
        let tm_id = Uuid::new_v4();
        nb.pages[0].text_markups.push(TextMarkup {
            id: tm_id,
            kind: TextMarkupKind::Squiggly,
            quads_mm: vec![[20.0, 30.0, 80.0, 36.0]],
            color: RgbaColor::rgb(220, 40, 40),
            opacity: 0.9,
            text_excerpt: "check section".to_string(),
            note: "needs review".to_string(),
            author: "Ada".to_string(),
            created_at: Utc::now(),
            replies: Vec::new(),
            layer_id: None,
            custom_fields: custom,
        });
        nb.pages[0].shapes.push(VectorShape::simple(
            ShapeKind::Rectangle,
            vec![(10.0, 10.0), (20.0, 15.0)],
            RgbaColor::rgb(0, 120, 220),
            None,
            0.8,
        ));

        assert!(add_reply_to_annotation(&mut nb.pages[0], tm_id, "Bob", "Fixed"));
        assert_eq!(apply_annotation_to_pages(&mut nb, 0, tm_id, &[1]), 1);
        assert_eq!(nb.pages[1].text_markups.len(), 1);

        let rows = collect_markup_rows(&nb);
        assert_eq!(rows.len(), 3);
        let agg = compute_aggregations(&rows, &["Cost".to_string()]);
        assert_eq!(agg.reply_total, 2); // duplicated onto page 2
        assert!((agg.custom_numeric_sums["Cost"] - 25.0).abs() < 1e-6);

        let csv = export_markups_csv(&rows, &["Cost".to_string()]);
        assert!(csv.contains("Squiggly") && csv.contains("Cost"));
        let mut nb_csv = Notebook::new("CsvDst", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        assert_eq!(import_markups_csv(&mut nb_csv, &csv).unwrap(), 3);

        let xfdf = export_notebook_xfdf(&nb, "sample.pdf");
        assert!(xfdf.contains("<squiggly") && xfdf.contains("<square"));
        let mut nb_xfdf = Notebook::new("XfdfDst", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb_xfdf.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        assert_eq!(import_xfdf_into_notebook(&mut nb_xfdf, &xfdf).unwrap(), 3);
        assert!(!nb_xfdf.pages[0].text_markups.is_empty());
        assert!(!nb_xfdf.pages[0].shapes.is_empty());
    }
}
