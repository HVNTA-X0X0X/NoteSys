//! Local interchange for Knowledge notes and relational databases.

use std::path::Path;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use uuid::Uuid;

use crate::model::document::{
    BlockKind, DatabaseRow, DatabaseSchema, DatabaseViewKind, Notebook, PropValue,
    PropertyDef, PropertyType, SavedView,
};

pub fn markdown_note(title: &str, text: &str, folder: Option<Uuid>) -> Notebook {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let (properties, yaml, body) = super::vault::parse_frontmatter(text);
    // Keep the filename as the note title, since vault wiki links normally target the filename.
    let mut note = Notebook::new_text_document(title, folder);
    note.flow_text = body.to_owned();
    note.frontmatter = properties;
    note.yaml_raw = yaml;
    note
}

pub fn markdown_export(note: &Notebook) -> String {
    let mut output = if note.yaml_raw.is_empty() {
        super::vault::serialize_frontmatter(&note.frontmatter, "")
    } else {
        format!("---\n{}\n---\n", note.yaml_raw)
    };
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    output.push_str(&note.flow_text);
    for page in &note.pages {
        for block in &page.blocks {
            if !output.is_empty() {
                output.push_str("\n\n");
            }
            match block.kind {
                BlockKind::Heading => output.push_str("## "),
                BlockKind::Bullet => output.push_str("- "),
                BlockKind::Numbered => output.push_str("1. "),
                BlockKind::Quote => {
                    output.push_str(&block.text.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n"));
                    continue;
                }
                BlockKind::Divider => { output.push_str("---"); continue; }
                BlockKind::Equation => { output.push_str(&format!("$$\n{}\n$$", block.text)); continue; }
                BlockKind::Image | BlockKind::File | BlockKind::Audio | BlockKind::Pdf | BlockKind::Video => {
                    // This text-only export cannot include notebook attachments.
                    output.push_str(&block.text);
                    continue;
                }
                BlockKind::Bookmark => {
                    let title = block.text.replace(']', "\\]");
                    let destination = block.detail.replace(['<', '>', '\r', '\n'], "");
                    output.push_str(&format!("[{title}](<{destination}>)"));
                    continue;
                }
                BlockKind::LinkToPage => {
                    let title = block.text.replace(['[', ']', '\n', '\r'], "");
                    if !title.is_empty() { output.push_str(&format!("[[{title}]]")); }
                    continue;
                }
                BlockKind::Breadcrumb => { output.push_str(&note.title); continue; }
                BlockKind::TableOfContents => {
                    for heading in page.blocks.iter().filter(|item| item.kind == BlockKind::Heading) {
                        output.push_str(&format!("- [{}](#{})\n", heading.text,
                            heading.text.trim().to_lowercase().replace(' ', "-")));
                    }
                    continue;
                }
                BlockKind::Task => output.push_str(if block.checked { "- [x] " } else { "- [ ] " }),
                BlockKind::Callout => output.push_str("> "),
                _ => {}
            }
            if block.kind == BlockKind::Code {
                let longest = block.text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
                let fence = "`".repeat((longest + 1).max(3));
                output.push_str(&format!("{fence}\n{}\n{fence}", block.text));
            } else {
                output.push_str(&block.text);
            }
            if !block.detail.is_empty() {
                output.push_str("\n\n");
                output.push_str(&block.detail);
            }
            if let Some(first_row) = block.rows.first().filter(|row| !row.is_empty()) {
                output.push('\n');
                for (index, row) in block.rows.iter().enumerate() {
                    output.push('|');
                    for i in 0..first_row.len() {
                        let cell = row.get(i).map_or("", String::as_str)
                            .replace('|', "\\|").replace(['\r', '\n'], " ");
                        output.push_str(&format!(" {cell} |"));
                    }
                    output.push('\n');
                    if index == 0 {
                        output.push('|');
                        for _ in first_row {
                            output.push_str(" --- |");
                        }
                        output.push('\n');
                    }
                }
            }
        }
    }
    output
}

pub struct Heading {
    pub level: usize,
    pub text: String,
}

pub fn markdown_outline(text: &str) -> Vec<Heading> {
    let mut headings = Vec::new();
    let mut current: Option<Heading> = None;
    for event in Parser::new_ext(text, Options::ENABLE_GFM) {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                current = Some(Heading { level: level as usize, text: String::new() });
            }
            Event::End(TagEnd::Heading(_)) => headings.extend(current.take()),
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = &mut current {
                    heading.text.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(heading) = &mut current {
                    heading.text.push(' ');
                }
            }
            _ => {}
        }
    }
    headings
}

pub fn blank_database(title: impl Into<String>) -> DatabaseSchema {
    DatabaseSchema {
        id: Uuid::new_v4(),
        title: title.into(),
        properties: vec![PropertyDef::new("Name", PropertyType::Text)],
        rows: Vec::new(),
        views: vec![SavedView {
            id: Uuid::new_v4(), name: "Table".into(), kind: DatabaseViewKind::Table,
            filters: Vec::new(), match_any_filter: false, filter_groups: Vec::new(), sorts: Vec::new(), group_by: None, date_prop: None, chart_value: None, hidden_properties: Vec::new(),
        }],
        active_view: 0,
        row_templates: Vec::new(),
        row_button: None,
    }
}

pub fn read_csv(path: &Path) -> Result<DatabaseSchema, String> {
    let title = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("Imported table");
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    import_csv(title, file)
}

pub fn import_csv(title: &str, input: impl std::io::Read) -> Result<DatabaseSchema, String> {
    let mut reader = csv::Reader::from_reader(input);
    let headers = reader.headers().map_err(|error| error.to_string())?;
    if headers.is_empty() {
        return Err("The CSV needs a header row.".into());
    }
    let mut db = blank_database(title);
    db.properties = headers.iter().enumerate().map(|(index, name)| {
        let name = if name.trim().is_empty() { format!("Column {}", index + 1) } else { name.to_owned() };
        PropertyDef::new(name, PropertyType::Text)
    }).collect();
    for record in reader.records() {
        let record = record.map_err(|error| error.to_string())?;
        let cells = db.properties.iter().zip(record.iter()).map(|(property, text)| {
            (property.id, PropValue { text: text.to_owned(), ..PropValue::default() })
        }).collect();
        db.rows.push(DatabaseRow::new(cells));
    }
    Ok(db)
}

/// Import the cached cell values from each non-empty sheet as an editable database.
pub fn read_xlsx(path: &Path) -> Result<Vec<DatabaseSchema>, String> {
    use calamine::{Reader, Xlsx, open_workbook};
    let mut workbook: Xlsx<_> = open_workbook(path).map_err(|error: calamine::XlsxError| error.to_string())?;
    let mut out = Vec::new();
    for title in workbook.sheet_names().to_vec() {
        let sheet = workbook.worksheet_range(&title).map_err(|error| format!("{title}: {error}"))?;
        let mut rows = sheet.rows();
        let Some(headers) = rows.next() else { continue };
        let mut db = blank_database(title);
        db.properties = headers.iter().enumerate().map(|(index, cell)| {
            let name = cell.to_string();
            let name = if name.trim().is_empty() { format!("Column {}", index + 1) } else { name };
            PropertyDef::new(name, PropertyType::Text)
        }).collect();
        for row in rows {
            let cells = db.properties.iter().zip(row).map(|(property, cell)| {
                (property.id, PropValue { text: cell.to_string(), ..PropValue::default() })
            }).collect();
            db.rows.push(DatabaseRow::new(cells));
        }
        out.push(db);
    }
    if out.is_empty() {
        return Err("The workbook has no non-empty sheets.".into());
    }
    Ok(out)
}

pub fn database_csv(db: &DatabaseSchema, all: &[DatabaseSchema], rows: &[usize]) -> Result<Vec<u8>, String> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    let visible = |prop: &&PropertyDef| db.views.get(db.active_view)
        .is_none_or(|view| !view.hidden_properties.contains(&prop.id));
    writer.write_record(db.properties.iter().filter(visible).map(|p| &p.name)).map_err(|error| error.to_string())?;
    for &row in rows {
        writer.write_record(db.properties.iter().filter(visible).map(|prop| {
            if prop.kind == PropertyType::Number {
                db.rows.get(row).and_then(|record| record.cells.get(&prop.id))
                    .map(|cell| cell.number.to_string()).unwrap_or_default()
            } else {
                db.display_cell(all, row, prop)
            }
        }))
            .map_err(|error| error.to_string())?;
    }
    writer.into_inner().map_err(|error| error.to_string())
}

/// Aggregate the visible rows by a property, or treat each row as its own group.
pub fn chart_totals(
    db: &DatabaseSchema, all: &[DatabaseSchema], rows: &[usize],
    group: Option<&PropertyDef>, value: Option<&PropertyDef>,
) -> Vec<(String, f64)> {
    let mut totals = std::collections::BTreeMap::new();
    for &row in rows {
        let label = group.map_or_else(|| format!("Row {}", row + 1), |prop| {
            let label = db.display_cell(all, row, prop);
            if label.is_empty() { "(Empty)".into() } else { label }
        });
        let amount = value.map_or(Some(1.0), |prop| {
            if prop.kind == PropertyType::Number {
                db.rows.get(row)?.cells.get(&prop.id).map(|cell| cell.number)
            } else {
                db.display_cell(all, row, prop).parse().ok()
            }
        });
        if let Some(amount) = amount.filter(|value| value.is_finite()) {
            *totals.entry(label).or_insert(0.0) += amount;
        }
    }
    totals.into_iter().filter(|(_, total): &(_, f64)| total.is_finite()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_filters_preserve_group_precedence() {
        use crate::model::document::{FilterGroup, FilterOp, FilterRule};
        let mut db = import_csv("Tasks", b"Name,Status\nOne,Ready\nTwo,Pending\nThree,Blocked\n".as_slice()).unwrap();
        let name = db.properties[0].id;
        let status = db.properties[1].id;
        let eq = |id, value: &str| FilterRule { prop_id:id, op:FilterOp::Eq, value:value.into() };
        db.views[0].filter_groups.push(FilterGroup { any: true, rules: vec![eq(status, "Ready")],
            children: vec![FilterGroup { any: false, rules: vec![eq(name, "Two"), eq(status, "Pending")], children: vec![] }] });
        assert_eq!(db.filtered_sorted_row_indices(std::slice::from_ref(&db), 0), [0,1]);
    }

    #[test]
    fn row_page_content_and_view_visibility_survive_serialization() {
        let mut database = import_csv("Tasks", "Name,Status\nStudy,Todo\n".as_bytes()).unwrap();
        database.rows[0].body = "Read [[Chapter 4]]".into();
        database.views[0].hidden_properties.push(database.properties[1].id);
        let database: DatabaseSchema = serde_json::from_slice(&serde_json::to_vec(&database).unwrap()).unwrap();
        assert_eq!(database.rows[0].body, "Read [[Chapter 4]]");
        assert_eq!(database_csv(&database, std::slice::from_ref(&database), &[0]).unwrap(), b"Name\nStudy\n");
        assert!(serde_json::from_str::<DatabaseRow>(&format!(r#"{{"id":"{}"}}"#, Uuid::nil())).unwrap().body.is_empty());
    }

    #[test]
    fn database_views_switch_between_all_and_any_filters() {
        use crate::model::document::{FilterOp, FilterRule};
        let mut db = import_csv("Tasks", "Title,Status\nPhysics,Done\nFrench,Next\nBiology,Done\n".as_bytes()).unwrap();
        db.views[0].filters = vec![
            FilterRule { prop_id: db.properties[0].id, op: FilterOp::Eq, value: "French".into() },
            FilterRule { prop_id: db.properties[1].id, op: FilterOp::Eq, value: "Done".into() },
        ];
        assert!(db.filtered_sorted_row_indices(std::slice::from_ref(&db), 0).is_empty());
        db.views[0].match_any_filter = true;
        assert_eq!(db.filtered_sorted_row_indices(std::slice::from_ref(&db), 0), [0, 1, 2]);
    }

    #[test]
    fn chart_aggregates_only_the_filtered_rows() {
        let mut db = import_csv("Scores", "Class,Score\nA,1\nA,100\nB,3\n".as_bytes()).unwrap();
        db.properties[1].kind = PropertyType::Number;
        for row in &mut db.rows {
            let cell = row.cells.get_mut(&db.properties[1].id).unwrap();
            cell.number = cell.text.parse().unwrap();
        }
        let result = chart_totals(&db, std::slice::from_ref(&db), &[0, 2], Some(&db.properties[0]), Some(&db.properties[1]));
        assert_eq!(result, [("A".to_owned(), 1.0), ("B".to_owned(), 3.0)]);
    }

    #[test]
    fn markdown_round_trips_properties_and_body_and_extracts_real_headings() {
        let note = markdown_note("Biology", "\u{feff}---\r\ntags: [plants, cells]\r\n---\r\n# Cell **wall**\n===\n\n```\n# Code, not a heading\n```\n", None);
        assert_eq!(note.frontmatter["tags"], "plants, cells");
        let headings = markdown_outline(&note.flow_text);
        assert_eq!(headings.len(), 1);
        assert_eq!(headings[0].text, "Cell wall");
        let restored = markdown_note("Biology", &markdown_export(&note), None);
        assert_eq!(note.frontmatter, restored.frontmatter);
        assert_eq!(note.flow_text, restored.flow_text);
    }

    #[test]
    fn csv_preserves_quoted_multiline_cells_and_rejects_ragged_input() {
        let original = "Name,Note,Code\r\nA,\"comma, line\n\"\"quoted\"\"\",001\r\n";
        let db = import_csv("Example", original.as_bytes()).unwrap();
        assert_eq!(db.rows.len(), 1);
        let note = &db.rows[0].cells[&db.properties[1].id].text;
        assert!(note.contains('\n') && note.contains("\"quoted\""));
        let encoded = database_csv(&db, std::slice::from_ref(&db), &[0]).unwrap();
        let imported = import_csv("Copy", encoded.as_slice()).unwrap();
        assert_eq!(imported.rows[0].cells[&imported.properties[2].id].text, "001");
        assert!(import_csv("Bad", "A,B\n1\n".as_bytes()).is_err());
    }
}
