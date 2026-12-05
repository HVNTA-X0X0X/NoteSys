//! Read local Base definitions and run their views against Markdown files.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use super::formula::{Formula, Value};
use super::vault::VaultFileEntry;

#[derive(Deserialize, Default)]
pub struct Base {
    filters: Option<Filter>,
    #[serde(default)]
    formulas: BTreeMap<String, String>,
    #[serde(default)]
    properties: BTreeMap<String, Property>,
    #[serde(default)]
    pub views: Vec<View>,
    #[serde(default)]
    summaries: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Property {
    #[serde(rename = "displayName")]
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Filter {
    Expression(String),
    All { and: Vec<Filter> },
    Any { or: Vec<Filter> },
    None { not: Vec<Filter> },
}

#[derive(Deserialize, Default)]
pub struct View {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default, rename = "hideNoteColumn")]
    pub hide_note: bool,
    pub coordinates: Option<String>,
    #[serde(rename = "mapTiles")] pub map_tiles: Option<String>,
    #[serde(rename = "mapTilesDark")] pub map_tiles_dark: Option<String>,
    #[serde(rename = "markerIcon")] pub marker_icon: Option<String>,
    #[serde(rename = "markerColor")] pub marker_color: Option<String>,
    pub center: Option<serde_yaml::Value>,
    #[serde(rename = "defaultZoom")]
    pub default_zoom: Option<f32>,
    #[serde(default)]
    sort: Vec<Sort>,
    #[serde(default, rename = "groupBy")]
    group_by: Option<Sort>,
    limit: Option<usize>,
    #[serde(default, rename = "groupOrder")]
    group_order: Vec<serde_yaml::Value>,
    #[serde(default)]
    summaries: BTreeMap<String, String>,
    filters: Option<Filter>,
}

impl View {
    pub fn group_property(&self) -> Option<&str> { self.group_by.as_ref().map(|group| group.property.as_str()) }
}

#[derive(Deserialize)]
struct Sort {
    property: String,
    #[serde(default)]
    direction: String,
}

enum FilterTree {
    Leaf(Formula),
    And(Vec<FilterTree>),
    Or(Vec<FilterTree>),
    Not(Vec<FilterTree>),
}

impl Filter {
    fn compile(&self, depth: usize) -> Result<FilterTree, String> {
        if depth > 24 { return Err("Base filters are nested too deeply".into()); }
        let (parts, constructor): (_, fn(Vec<FilterTree>) -> FilterTree) = match self {
            Self::Expression(source) => return Formula::parse(source).map(FilterTree::Leaf),
            Self::All { and } => (and, FilterTree::And),
            Self::Any { or } => (or, FilterTree::Or),
            Self::None { not } => (not, FilterTree::Not),
        };
        parts.iter().map(|part| part.compile(depth + 1)).collect::<Result<_, _>>().map(constructor)
    }
}

impl FilterTree {
    fn matches(&self, property: &dyn Fn(&str) -> Option<Value>) -> Result<bool, String> {
        match self {
            Self::Leaf(expr) => expr.evaluate(property).map(|value| value.truthy()),
            Self::And(parts) => {
                for part in parts { if !part.matches(property)? { return Ok(false); } }
                Ok(true)
            }
            Self::Or(parts) => {
                for part in parts { if part.matches(property)? { return Ok(true); } }
                Ok(false)
            }
            Self::Not(parts) => {
                for part in parts { if part.matches(property)? { return Ok(false); } }
                Ok(true)
            }
        }
    }
}

pub struct BaseRow<'a> {
    pub note: &'a VaultFileEntry,
    pub cells: Vec<Value>,
    pub group: Option<Value>,
    pub coordinates: Option<(f64, f64)>,
    pub marker_icon: Option<String>,
    pub marker_color: Option<String>,
    order: Vec<Value>,
    summary_values: Vec<Value>,
}

impl Base {
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.len() > 256 * 1024 { return Err("Base definitions are limited to 256 KB.".into()); }
        serde_yaml::from_str(source.trim_start_matches('\u{feff}')).map_err(|error| error.to_string())
    }

    pub fn label<'a>(&'a self, key: &'a str) -> &'a str {
        self.properties.get(key).or_else(|| self.properties.get(key.strip_prefix("note.").unwrap_or(key)))
            .and_then(|property| property.name.as_deref()).unwrap_or(key)
    }

    pub fn rows<'a>(&self, view: &View, notes: impl Iterator<Item = &'a VaultFileEntry>) -> Result<Vec<BaseRow<'a>>, String> {
        if view.order.len() > 64 || self.formulas.len() > 128 || view.sort.len() > 16 {
            return Err("The Base has too many columns, formulas, or sort keys.".into());
        }
        let global = self.filters.as_ref().map(|filter| filter.compile(0)).transpose()?;
        let local = view.filters.as_ref().map(|filter| filter.compile(0)).transpose()?;
        let formulas = self.formulas.iter().map(|(key, source)| Ok((key.as_str(), Formula::parse(source)?)))
            .collect::<Result<HashMap<_, _>, String>>()?;
        let mut rows = Vec::new();
        for note in notes {
            let values = std::cell::RefCell::new(HashMap::new());
            let error = std::cell::RefCell::new(None);
            let get = |key: &str| resolve(note, key, &formulas, &values, &error, 0);
            if global.as_ref().map_or(Ok(true), |filter| filter.matches(&get))?
                && local.as_ref().map_or(Ok(true), |filter| filter.matches(&get))?
            {
                let group = view.group_by.as_ref().map(|sort| get(&sort.property).unwrap_or(Value::Empty));
                rows.push(BaseRow {
                    note, group,
                    coordinates: (view.kind == "map").then(|| {
                        get(view.coordinates.as_deref().unwrap_or("coordinates")).as_ref().and_then(coordinates)
                    }).flatten(),
                    marker_icon: view.marker_icon.as_deref().and_then(get).map(|value| value.display()),
                    marker_color: view.marker_color.as_deref().and_then(get).map(|value| value.display()),
                    cells: view.order.iter().map(|key| get(key).unwrap_or(Value::Empty)).collect(),
                    order: view.sort.iter().map(|sort| get(&sort.property).unwrap_or(Value::Empty)).collect(),
                    summary_values: view.summaries.keys().map(|key| get(key).unwrap_or(Value::Empty)).collect(),
                });
            }
            if let Some(error) = error.into_inner() { return Err(error); }
        }
        let group_order: Vec<_> = view.group_order.iter().map(|item| yaml_value(item, 0)).collect();
        if view.group_by.is_some() && !group_order.is_empty() {
            rows.retain(|row| row.group.as_ref().is_some_and(|group| group_order.contains(group)));
        }
        rows.sort_by(|a, b| {
            use std::cmp::Ordering::Equal;
            if let Some((sort, (a, b))) = view.group_by.as_ref().zip(a.group.as_ref().zip(b.group.as_ref())) {
                let order = if group_order.is_empty() {
                    direction(a.compare(b), &sort.direction)
                } else {
                    group_order.iter().position(|value| value == a).cmp(&group_order.iter().position(|value| value == b))
                };
                if order != Equal { return order; }
            }
            for (sort, (left, right)) in view.sort.iter().zip(a.order.iter().zip(&b.order)) {
                let order = direction(left.compare(right), &sort.direction);
                if order != Equal { return order; }
            }
            a.note.rel_path.cmp(&b.note.rel_path)
        });
        if let Some(limit) = view.limit { rows.truncate(limit); }
        Ok(rows)
    }
    pub fn summaries(&self, view: &View, rows: &[BaseRow<'_>]) -> Vec<(String, String)> {
        view.summaries.iter().enumerate().map(|(index, (key, method))| {
            let values: Vec<_> = rows.iter().map(|row| row.summary_values[index].clone()).collect();
            let filled: Vec<_> = values.iter().filter(|value| !matches!(value, Value::Empty)
                && !matches!(value, Value::Text(text) if text.is_empty())).collect();
            let mut distinct = Vec::new();
            let value = match method.as_str() {
                "Count" | "Count all" => rows.len().to_string(),
                "Empty" | "Count empty" => (rows.len() - filled.len()).to_string(),
                "Filled" | "Count filled" | "Not empty" => filled.len().to_string(),
                "Unique" | "Count unique" => {
                    for item in filled { if !distinct.contains(&item) { distinct.push(item); } }
                    distinct.len().to_string()
                }
                method => {
                    let builtin = match method {
                        "Sum" => Some("sum(values)"),
                        "Average" => Some("mean(values)"),
                        "Minimum" | "Min" => Some("min(values)"),
                        "Maximum" | "Max" => Some("max(values)"),
                        "Median" => Some("median(values)"),
                        "Range" => Some("max(values) - min(values)"),
                        _ => None,
                    };
                    if let Some(source) = builtin.or_else(|| self.summaries.get(method).map(String::as_str)) {
                        let args = if builtin.is_some() {
                            values.into_iter().filter(|value| matches!(value, Value::Number(_))).collect()
                        } else { values };
                        Formula::parse(source).and_then(|formula| formula.evaluate(&|variable| {
                            (variable == "values").then(|| Value::List(args.clone()))
                        })).map_or_else(|error| format!("Error: {error}"), |value| value.display())
                    } else {
                        format!("Unsupported summary: {method}")
                    }
                }
            };
            (format!("{} · {method}", self.label(key)), value)
        }).collect()
    }

}

fn direction(order: std::cmp::Ordering, direction: &str) -> std::cmp::Ordering {
    if direction.eq_ignore_ascii_case("DESC") { order.reverse() } else { order }
}

fn resolve(
    note: &VaultFileEntry,
    key: &str,
    formulas: &HashMap<&str, Formula>,
    computed: &std::cell::RefCell<HashMap<String, Option<Value>>>,
    error: &std::cell::RefCell<Option<String>>,
    depth: usize,
) -> Option<Value> {
    if let Some(key) = key.strip_prefix("formula.") {
        if depth > 24 || computed.borrow().get(key).is_some_and(Option::is_none) {
            *error.borrow_mut() = Some(format!("Circular or deeply nested formula: {key}"));
            return None;
        }
        if let Some(value) = computed.borrow().get(key) { return value.clone(); }
        let formula = formulas.get(key)?;
        computed.borrow_mut().insert(key.to_owned(), None);
        let value = match formula.evaluate(&|key| resolve(note, key, formulas, computed, error, depth + 1)) {
            Ok(value) => value,
            Err(problem) => {
                *error.borrow_mut() = Some(format!("{key}: {problem}"));
                Value::Empty
            }
        };
        computed.borrow_mut().insert(key.to_owned(), Some(value.clone()));
        return Some(value);
    }

    let list = |items: &[String]| Value::List(items.iter().cloned().map(Value::Text).collect());
    let value = match key {
        "file" | "file.path" => Value::Text(note.rel_path.clone()),
        "file.name" => Value::Text(note.stem.clone()),
        "file.folder" => Value::Text(note.rel_path.rsplit_once('/').map_or("", |(folder, _)| folder).into()),
        "file.ext" => Value::Text("md".into()),
        "file.tags" => list(&note.tags),
        "file.links" => Value::List(note.links.iter().map(|link| Value::Text(link.target.clone())).collect()),
        "file.aliases" => list(&note.aliases),
        "file.size" => Value::Number(note.size_bytes() as f64),
        key => {
            let key = key.strip_prefix("note.").unwrap_or(key);
            if let Some(value) = note.typed_properties.get(key) { return Some(yaml_value(value, 0)); }
            let text = note.properties.get(key)?;
            if let Ok(num) = text.parse::<f64>()
                && num.is_finite()
            {
                Value::Number(num)
            } else if let Ok(value) = text.parse::<bool>() {
                Value::Bool(value)
            } else if let Ok(date) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
                Value::Date(date)
            } else {
                Value::Text(text.clone())
            }
        }
    };
    Some(value)
}

pub fn coordinates_from_yaml(value: &serde_yaml::Value) -> Option<(f64, f64)> {
    coordinates(&yaml_value(value, 0))
}

fn coordinates(value: &Value) -> Option<(f64, f64)> {
    let as_number = |value: &Value| value.display().trim().parse::<f64>().ok();
    let (lat, lon) = match value {
        Value::List(list) => {
            let [lat, lon] = list.as_slice() else { return None };
            (as_number(lat)?, as_number(lon)?)
        }
        Value::Text(text) => {
            let (lat, lon) = text.trim_matches(['[', ']']).split_once(',')?;
            (lat.trim().parse().ok()?, lon.trim().parse().ok()?)
        }
        _ => return None,
    };
    ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon)).then_some((lat, lon))
}

fn yaml_value(value: &serde_yaml::Value, depth: u8) -> Value {
    use serde_yaml::Value as Yaml;
    if depth >= 12 { return Value::Empty; }
    match value {
        Yaml::Bool(value) => Value::Bool(*value),
        Yaml::Number(value) => value.as_f64().filter(|value| value.is_finite()).map_or(Value::Empty, Value::Number),
        Yaml::String(value) => chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
            .map_or_else(|_| Value::Text(value.clone()), Value::Date),
        Yaml::Sequence(items) => Value::List(items.iter().take(512).map(|item| yaml_value(item, depth + 1)).collect()),
        _ => Value::Empty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::vault::VaultIndex;
    use std::fs;

    #[test]
    fn map_coordinates_resolve_from_note_properties_and_formulas() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::write(root.join("Zurich.md"), "---\nlat: 47.37\nlon: 8.54\n---\n").unwrap();
        let mut index = VaultIndex::default();
        index.scan_dir(&root);
        let base = Base::parse("formulas:\n  location: '[lat, lon]'\nviews:\n  - type: map\n    coordinates: formula.location\n").unwrap();
        let rows = base.rows(&base.views[0], index.markdown_notes.values()).unwrap();
        assert_eq!(rows[0].coordinates, Some((47.37, 8.54)));
        assert_eq!(coordinates(&Value::Text("100, 20".into())), None);
    }

    #[test]
    fn base_combines_global_and_local_filters_formulas_and_sorting() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        for (name, text) in [
            ("A.md", "---\ntags: [book]\nprice: 20\n---\n"),
            ("B.md", "---\ntags: [book]\nprice: 8\n---\n"),
            ("C.md", "---\nprice: 40\n---\n"),
        ] { fs::write(root.join(name), text).unwrap(); }
        let mut index = VaultIndex::default();
        index.scan_dir(&root);
        let base = Base::parse(r#"
filters:
  and:
    - 'file.hasTag("book")'
formulas:
  net: 'round(note.price * 0.8, 2)'
summaries:
  double: 'values.sum() * 2'
views:
  - type: table
    name: Budget
    filters: 'formula.net > 5'
    order: [file.name, formula.net]
    sort:
      - property: formula.net
        direction: DESC
    limit: 1
    summaries:
      formula.net: double
"#).unwrap();
        let rows = base.rows(&base.views[0], index.markdown_notes.values()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cells, [Value::Text("A".into()), Value::Number(16.0)]);
        assert_eq!(base.summaries(&base.views[0], &rows), [("formula.net · double".into(), "32".into())]);
    }
}
