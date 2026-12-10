use std::ops::RangeInclusive;

use crate::model::document::{DatabaseSchema, PropValue, PropertyDef, PropertyType};

pub(super) const MAX_CELLS: usize = 10_000;
const MAX_TEXT: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct CellRange {
    pub rows: RangeInclusive<usize>,
    pub columns: RangeInclusive<usize>,
}

impl CellRange {
    pub fn between(start: (usize, usize), end: (usize, usize)) -> Self {
        Self {
            rows: start.0.min(end.0)..=start.0.max(end.0),
            columns: start.1.min(end.1)..=start.1.max(end.1),
        }
    }

    pub fn contains(&self, row: usize, column: usize) -> bool {
        self.rows.contains(&row) && self.columns.contains(&column)
    }
}

pub(super) fn copy(
    db: &DatabaseSchema,
    all: &[DatabaseSchema],
    rows: &[usize],
    properties: &[PropertyDef],
    range: &CellRange,
) -> Result<String, String> {
    if range.rows.clone().count().saturating_mul(range.columns.clone().count()) > MAX_CELLS {
        return Err("A clipboard selection can include up to 10,000 cells.".into());
    }
    let mut writer = csv::WriterBuilder::new().delimiter(b'\t').from_writer(Vec::new());
    for view_row in range.rows.clone() {
        let row = rows[view_row];
        let record = range.columns.clone().map(|column| {
            let property = &properties[column];
            if property.kind == PropertyType::Number {
                db.rows[row].cells.get(&property.id).map(|value| value.number.to_string()).unwrap_or_default()
            } else {
                db.display_cell(all, row, property)
            }
        });
        writer.write_record(record).map_err(|error| error.to_string())?;
    }
    let bytes = writer.into_inner().map_err(|error| error.to_string())?;
    if bytes.len() > MAX_TEXT {
        return Err("Clipboard text exceeds 4 MiB.".into());
    }
    String::from_utf8(bytes).map_err(|error| error.to_string())
}

#[derive(Default)]
pub(super) struct PasteResult {
    pub written: usize,
    pub skipped: usize,
}

/// Validate one incoming value. None clears a cell, and an error leaves it unchanged.
fn cell_value(property: &PropertyDef, input: &str) -> Result<Option<PropValue>, ()> {
    let value = input.trim();
    let mut cell = PropValue::default();
    match property.kind {
        PropertyType::Relation | PropertyType::Formula | PropertyType::Rollup => return Err(()),
        _ if value.is_empty() => return Ok(None),
        PropertyType::Text | PropertyType::Email | PropertyType::Url => cell.text = input.to_owned(),
        PropertyType::Date => {
            let date = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| ())?;
            cell.text = date.format("%Y-%m-%d").to_string();
        }
        PropertyType::Number => {
            cell.number = value.parse::<f64>().ok().filter(|n| n.is_finite()).ok_or(())?;
        }
        PropertyType::Checkbox => {
            cell.checked = match value.to_ascii_lowercase().as_str() {
                "yes" | "true" | "1" => true,
                "no" | "false" | "0" => false,
                _ => return Err(()),
            };
        }
        PropertyType::Select => {
            if !property.options.iter().any(|option| option == value) {
                return Err(());
            }
            cell.text = value.to_owned();
        }
        PropertyType::MultiSelect => {
            cell.multi = value.split(',').map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned).collect();
            if !property.options.is_empty()
                && cell.multi.iter().any(|value| !property.options.contains(value))
            {
                return Err(());
            }
        }
    }
    Ok(Some(cell))
}

pub(super) fn paste(
    db: &mut DatabaseSchema,
    rows: &[usize],
    properties: &[PropertyDef],
    start: (usize, usize),
    clipboard: &str,
) -> Result<PasteResult, String> {
    if clipboard.len() > MAX_TEXT {
        return Err("Clipboard text exceeds 4 MiB.".into());
    }
    let mut reader = csv::ReaderBuilder::new().has_headers(false).delimiter(b'\t')
        .flexible(true).from_reader(clipboard.as_bytes());
    let mut pending = Vec::new();
    let mut result = PasteResult::default();
    let mut count = 0_usize;
    for (row_offset, record) in reader.records().enumerate() {
        let record = record.map_err(|error| error.to_string())?;
        count = count.saturating_add(record.len());
        if count > MAX_CELLS {
            return Err("A paste can include up to 10,000 cells.".into());
        }
        let row = rows.get(start.0.saturating_add(row_offset)).copied();
        for (column_offset, text) in record.iter().enumerate() {
            let property = properties.get(start.1.saturating_add(column_offset));
            let edit = row.zip(property).and_then(|(row, property)| {
                cell_value(property, text).ok().map(|cell| (row, property.id, cell))
            });
            if let Some((row, id, cell)) = edit {
                pending.push((row, id, cell));
            } else {
                result.skipped += 1;
            }
        }
    }
    for (row_index, id, value) in pending {
        let Some(row) = db.rows.get_mut(row_index) else { continue };
        if row.cells.get(&id) != value.as_ref() {
            match value {
                Some(value) => { row.cells.insert(id, value); }
                None => { row.cells.remove(&id); }
            }
            result.written += 1;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_includes_both_ends_in_both_directions() {
        let r = CellRange::between((8, 4), (3, 9));
        assert!(r.contains(3, 9) && r.contains(8, 4));
        assert!(!r.contains(2, 9));
    }

    #[test]
    fn validates_editable_types_without_replacing_invalid_cells() {
        let number = PropertyDef::new("n", PropertyType::Number);
        let date = PropertyDef::new("d", PropertyType::Date);
        let formula = PropertyDef::new("f", PropertyType::Formula);
        assert_eq!(cell_value(&number, "2.75").unwrap().unwrap().number, 2.75);
        assert!(cell_value(&number, "inf").is_err());
        assert_eq!(cell_value(&date, "2024-02-29").unwrap().unwrap().text, "2024-02-29");
        assert!(cell_value(&date, "2025-02-29").is_err());
        assert!(cell_value(&formula, "").is_err());
    }

    #[test]
    fn quoted_text_round_trips_and_invalid_values_leave_cells_alone() {
        use crate::model::document::DatabaseRow;
        let mut db = DatabaseSchema::sample("Clipboard");
        db.properties = vec![
            PropertyDef::new("Note", PropertyType::Text),
            PropertyDef::new("Amount", PropertyType::Number),
        ];
        db.rows = vec![DatabaseRow::new(Default::default()), DatabaseRow::new(Default::default())];
        let properties = db.properties.clone();
        let source = "\"with\ta tab\nand newline\"\t1.234567\n";
        let changed = paste(&mut db, &[0, 1], &properties, (0, 0), source).unwrap();
        assert_eq!(changed.written, 2);
        let encoded = copy(&db, &[], &[0, 1], &properties, &CellRange::between((0, 0), (0, 1))).unwrap();
        assert_eq!(paste(&mut db, &[0, 1], &properties, (1, 0), &encoded).unwrap().written, 2);
        assert_eq!(db.rows[0].cells, db.rows[1].cells);
        assert_eq!(paste(&mut db, &[0, 1], &properties, (1, 1), "anything").unwrap().skipped, 1);
        assert_eq!(db.rows[0].cells, db.rows[1].cells);
    }
}
