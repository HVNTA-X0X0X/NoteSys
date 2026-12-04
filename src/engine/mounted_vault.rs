//! Files in a mounted vault stay in their original directory.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use super::vault::VaultIndex;

pub const MAX_NOTE_BYTES: u64 = 16 * 1024 * 1024;

pub fn read_text(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.take(MAX_NOTE_BYTES + 1).read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_NOTE_BYTES {
        return Err("This file exceeds the 16 MB editing limit.".into());
    }
    String::from_utf8(bytes).map_err(|_| "This file is not UTF-8 text.".into())
}

#[derive(Debug)]
pub struct Draft {
    pub path: PathBuf,
    pub text: String,
    pub original: String,
}

impl Draft {
    pub fn is_dirty(&self) -> bool {
        self.original != self.text
    }
}

#[derive(Default)]
pub struct MountedVault {
    pub index: VaultIndex,
    pub active: Option<Draft>,
}

impl MountedVault {
    pub fn from_index(index: VaultIndex) -> Self {
        Self { index, active: None }
    }

    pub fn root(&self) -> Result<&Path, String> {
        self.index.root.as_deref().ok_or_else(|| "Open a vault folder first.".into())
    }

    pub fn navigate(&mut self, path: &Path) -> Result<(), String> {
        if self.active.as_ref().is_some_and(|file| file.path == path) {
            return Ok(());
        }
        if self.active.as_ref().is_some_and(Draft::is_dirty) {
            return Err("Save or discard the current draft before opening another file.".into());
        }
        let path = file_in_vault(self.root()?, path)?;
        let text = read_text(&path)?;
        self.active = Some(Draft { path, original: text.clone(), text });
        Ok(())
    }

    pub fn save(&mut self) -> Result<(), String> {
        let root = self.root()?.to_owned();
        let draft = self.active.as_mut().ok_or("Open a note first.")?;
        if !draft.is_dirty() {
            return Ok(());
        }
        if draft.text.len() as u64 > MAX_NOTE_BYTES {
            return Err("This draft exceeds the 16 MB editing limit.".into());
        }
        let path = file_in_vault(&root, &draft.path)?;
        let disk = read_text(&path)?;
        if disk != draft.original {
            return Err("The file changed on disk. Copy your draft, then reload the file to reconcile the changes.".into());
        }
        crate::model::archive::write_file_atomically(&path, draft.text.as_bytes())?;
        draft.original.clone_from(&draft.text);
        if is_markdown(&path) { self.index.index_note(&root, &path, &draft.text); }
        Ok(())
    }

    pub fn reload(&mut self) -> Result<(), String> {
        let root = self.root()?.to_owned();
        let draft = self.active.as_mut().ok_or("Open a note first.")?;
        let path = file_in_vault(&root, &draft.path)?;
        let text = read_text(&path)?;
        if is_markdown(&path) { self.index.index_note(&root, &path, &text); }
        draft.original.clone_from(&text);
        draft.text = text;
        Ok(())
    }

    pub fn create_note(&mut self, name: &str, text: &str) -> Result<(), String> {
        if self.active.as_ref().is_some_and(Draft::is_dirty) {
            return Err("Save or discard the current draft before creating a note.".into());
        }
        let root = self.root()?.to_owned();
        let relative = Path::new(name.trim());
        if relative.as_os_str().is_empty() || !relative.components().all(|part| {
            matches!(part, Component::Normal(name) if name.to_str().is_some_and(valid_component))
        }) {
            return Err("Use a relative note path such as School/Biology.".into());
        }
        let mut path = root.join(relative);
        if !is_markdown(&path) {
            let name = path.file_name().ok_or("Enter a note name.")?;
            let mut name = name.to_os_string();
            name.push(".md");
            path.set_file_name(name);
        }
        let folder = path.parent().ok_or("Choose a folder inside the vault.")?;
        check_inside(&root, folder)?;
        let mut file = OpenOptions::new().write(true).create_new(true).open(&path)
            .map_err(|error| format!("Could not create the note: {error}"))?;
        if let Err(error) = file.write_all(text.as_bytes()).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err(format!("Could not write the new note: {error}"));
        }
        self.index.index_note(&root, &path, text);
        self.active = Some(Draft { path, text: text.to_owned(), original: text.to_owned() });
        Ok(())
    }
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
}

pub fn file_in_vault(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let actual = check_inside(root, path)?;
    if !actual.is_file() {
        return Err("Choose a file inside the mounted vault.".into());
    }
    Ok(actual)
}

fn check_inside(root: &Path, path: &Path) -> Result<PathBuf, String> {
    let actual = path.canonicalize().map_err(|error| format!("{}: {error}", path.display()))?;
    if !actual.starts_with(root) || actual != path {
        return Err("The file must stay inside the mounted vault. Linked paths are skipped.".into());
    }
    Ok(actual)
}

fn valid_component(name: &str) -> bool {
    !name.starts_with('.') && !name.ends_with(['.', ' '])
        && !name.chars().any(|value| value.is_control() || "<>:\"\\|?*".contains(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_edits_the_file_and_preserves_a_draft_when_disk_changes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let path = root.join("Tasks.md");
        fs::write(&path, "---\r\ntags: [todo]\r\n---\r\nOld").unwrap();
        let mut index = VaultIndex::default();
        index.scan_dir(&root);
        let mut vault = MountedVault::from_index(index);
        vault.navigate(&path).unwrap();
        vault.active.as_mut().unwrap().text.push_str(" ![[new]]");
        vault.save().unwrap();
        assert_eq!(read_text(&path).unwrap(), "---\r\ntags: [todo]\r\n---\r\nOld ![[new]]");
        assert_eq!(vault.index.markdown_notes[&path].links[0].target, "new");
        fs::write(&path, "External").unwrap();
        vault.active.as_mut().unwrap().text.push_str(" draft");
        assert!(vault.save().unwrap_err().contains("changed on disk"));
        assert_eq!(read_text(&path).unwrap(), "External");
        assert!(vault.active.as_ref().unwrap().is_dirty());
    }

    #[test]
    fn creating_notes_cannot_overwrite_or_escape_the_vault() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let mut index = VaultIndex::default();
        index.scan_dir(&root);
        let mut vault = MountedVault::from_index(index);
        vault.create_note("Math", "text").unwrap();
        assert!(vault.create_note("Math", "else").is_err());
        assert!(vault.create_note("../other", "else").is_err());
        assert_eq!(read_text(&root.join("Math.md")).unwrap(), "text");
    }
}

/// Update a single scalar while preserving unrelated YAML, Markdown, BOM and line endings.
pub fn change_scalar_property(
    source: &str, key: &str, old: &serde_yaml::Value, value: &serde_yaml::Value,
) -> Result<String, String> {
    use serde_yaml::{Mapping, Value};

    if !key.chars().next().is_some_and(|ch| ch.is_alphabetic() || ch == '_')
        || !key.chars().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | ' '))
        || matches!(value, Value::Mapping(_) | Value::Sequence(_) | Value::Tagged(_))
    {
        return Err("This property must be edited in the Markdown editor.".into());
    }
    let document = source.trim_start_matches('\u{feff}');
    let bom = &source[..source.len() - document.len()];
    let newline = if document.contains("\r\n") { "\r\n" } else { "\n" };
    let (_, raw, body) = super::vault::parse_frontmatter(document);
    let expected: Mapping = if raw.trim().is_empty() { Mapping::new() } else {
        serde_yaml::from_str(&raw).map_err(|_| "Fix the YAML frontmatter before editing it here.")?
    };
    let yaml_key = Value::String(key.to_owned());
    if expected.get(&yaml_key).unwrap_or(&Value::Null) != old {
        return Err("The property changed on disk. Refresh the vault and try again.".into());
    }
    let serialized = serde_json::to_string(value).map_err(|error| error.to_string())?;
    let replacement = format!("{key}: {serialized}{newline}");
    let yaml = if body.len() == document.len() {
        replacement
    } else {
        let prefix = &document[..document.len() - body.len()];
        let opening_end = prefix.find('\n').ok_or("Could not read the YAML header.")? + 1;
        let contents = &prefix[opening_end..];
        let closing = contents.trim_end_matches(['\r', '\n']).len().checked_sub(3).ok_or("Could not read the YAML header.")?;
        let yaml = &contents[..closing];
        let mut updated = String::new();
        let mut replaced = false;
        for line in yaml.split_inclusive('\n') {
            if line.split_once(':').is_some_and(|(name, _)| name.trim_end() == key) {
                updated.push_str(&replacement);
                replaced = true;
            } else { updated.push_str(line); }
        }
        if !replaced { updated.push_str(&replacement); }
        updated
    };
    let mut after = expected;
    after.insert(yaml_key, value.clone());
    let actual = serde_yaml::from_str::<Mapping>(&yaml).map_err(|_| "Edit this property in the Markdown editor.")?;
    if actual != after { return Err("Edit this multi-line or quoted property in the Markdown editor.".into()); }
    Ok(format!("{bom}---{newline}{yaml}---{newline}{body}"))
}


#[cfg(test)]
mod property_tests {
    use super::*;
    #[test]
    fn edits_only_intended_scalar_and_rejects_stale_values() {
        let source = "\u{feff}---\r\nstatus: old\r\n# keep this\r\ntags: [one, two]\r\n---\r\nbody\r\n";
        use serde_yaml::Value;
        let old = Value::String("old".into());
        let next = Value::String("new".into());
        let updated = change_scalar_property(source, "status", &old, &next).unwrap();
        assert_eq!(updated, source.replace("status: old", "status: \"new\""));
        assert!(change_scalar_property(&updated, "status", &old, &next).is_err());
        let created = change_scalar_property("body", "status", &Value::Null, &next).unwrap();
        assert!(created.ends_with("\nbody"));
    }
}

pub fn rename_property(source: &str, before: &str, after: &str) -> Result<String, String> {
    use serde_yaml::{Mapping, Value};
    if before == after || !valid_property_key(after) {
        return Err("Enter a different property name using letters, digits, spaces, underscores, or hyphens.".into());
    }
    let document = source.trim_start_matches('\u{feff}');
    let bom = &source[..source.len() - document.len()];
    let (_, raw, body) = super::vault::parse_frontmatter(document);
    let mut expected: Mapping = serde_yaml::from_str(&raw)
        .map_err(|_| "Fix the YAML frontmatter before renaming this property.")?;
    let new_key = Value::String(after.into());
    if expected.contains_key(&new_key) {
        return Err(format!("This note already has a '{after}' property."));
    }
    let value = expected.remove(Value::String(before.into())).ok_or("The original property is missing.")?;
    expected.insert(new_key, value);
    let prefix = &document[..document.len() - body.len()];
    let start = prefix.find('\n').ok_or("Missing YAML header.")? + 1;
    let end = prefix.trim_end_matches(['\r', '\n']).len().checked_sub(3).ok_or("Missing closing YAML marker.")?;
    let header = prefix.get(start..end).ok_or("Invalid YAML header.")?;
    let mut yaml = String::new();
    let mut found = false;
    for line in header.split_inclusive('\n') {
        if let Some((key, suffix)) = line.split_once(':')
            && !key.starts_with(char::is_whitespace)
            && serde_yaml::from_str::<Value>(key.trim_end()).ok().and_then(|value| value.as_str().map(str::to_owned)).as_deref() == Some(before)
        {
            yaml.push_str(after);
            yaml.push_str(&key[key.trim_end().len()..]);
            yaml.push(':');
            yaml.push_str(suffix);
            found = true;
        } else { yaml.push_str(line); }
    }
    if !found || !serde_yaml::from_str::<Mapping>(&yaml).is_ok_and(|actual| actual == expected) {
        return Err("This YAML key needs to be renamed in the Markdown editor.".into());
    }
    Ok(format!("{bom}{}{yaml}{}{body}", &prefix[..start], &prefix[end..]))
}

fn valid_property_key(key: &str) -> bool {
    key.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && key.trim() == key
        && key.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

#[test]
fn bulk_property_rename_preserves_multiline_yaml_and_detects_collisions() {
    let note = "---\nwork: # label\n  - one\n  - two\nstatus: done\n---\n# Heading";
    assert_eq!(rename_property(note, "work", "tasks").unwrap(), note.replacen("work:", "tasks:", 1));
    assert!(rename_property(note, "work", "status").is_err());
}


/// Discovered Obsidian plugin metadata from `.obsidian/plugins/<id>/manifest.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsidianPluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub main_js: PathBuf,
}

/// Discover installed plugins under `<vault>/.obsidian/plugins/*/manifest.json` with a `main.js`.
pub fn discover_obsidian_plugins(root: &Path) -> Vec<ObsidianPluginInfo> {
    let plugins_dir = root.join(".obsidian").join("plugins");
    let Ok(entries) = fs::read_dir(&plugins_dir) else { return Vec::new(); };
    let mut found = Vec::new();
    for entry in entries.flatten().take(256) {
        let dir = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let main_js = dir.join("main.js");
        if !main_js.is_file() {
            continue;
        }
        let folder_id = dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("plugin")
            .to_owned();
        let (id, name, version) = fs::read_to_string(dir.join("manifest.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .map(|val| {
                let id = val.get("id").and_then(|v| v.as_str()).unwrap_or(&folder_id).to_owned();
                let name = val.get("name").and_then(|v| v.as_str()).unwrap_or(&id).to_owned();
                let version = val.get("version").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                (id, name, version)
            })
            .unwrap_or_else(|| (folder_id.clone(), folder_id, String::new()));
        found.push(ObsidianPluginInfo { id, name, version, main_js });
    }
    found.sort_by_cached_key(|a| a.name.to_lowercase());
    found
}

/// Bookmarks synchronized with `<vault>/.obsidian/bookmarks.json`.
#[derive(Debug, Default, Clone)]
pub struct ObsidianBookmarks {
    pub files: std::collections::BTreeSet<PathBuf>,
    pub headings: std::collections::BTreeSet<(PathBuf, String)>,
    pub searches: std::collections::BTreeSet<String>,
}

/// Read `<vault>/.obsidian/bookmarks.json` into file paths, heading targets, and saved queries.
pub fn load_obsidian_bookmarks(root: &Path) -> ObsidianBookmarks {
    let mut result = ObsidianBookmarks::default();
    let path = root.join(".obsidian").join("bookmarks.json");
    let Ok(raw) = fs::read_to_string(&path) else { return result; };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else { return result; };
    fn visit(root: &Path, items: &[serde_json::Value], out: &mut ObsidianBookmarks, depth: usize) {
        if depth > 16 { return; }
        for item in items {
            match item.get("type").and_then(|v| v.as_str()) {
                Some("file") => {
                    if let Some(rel) = item.get("path").and_then(|v| v.as_str())
                        && let Ok(actual) = file_in_vault(root, &root.join(rel))
                    {
                        if let Some(sub) = item.get("subpath").and_then(|v| v.as_str())
                            && let Some(heading) = sub.strip_prefix('#').filter(|h| !h.is_empty())
                        {
                            out.headings.insert((actual, heading.to_owned()));
                        } else {
                            out.files.insert(actual);
                        }
                    }
                }
                Some("search") => {
                    if let Some(q) = item.get("query").and_then(|v| v.as_str()).filter(|q| !q.trim().is_empty()) {
                        out.searches.insert(q.trim().to_owned());
                    }
                }
                Some("group") => {
                    if let Some(children) = item.get("items").and_then(|v| v.as_array()) {
                        visit(root, children, out, depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(items) = val.get("items").and_then(|v| v.as_array()) {
        visit(root, items, &mut result, 0);
    }
    result
}

/// Atomically write vault bookmarks to `<vault>/.obsidian/bookmarks.json`.
pub fn save_obsidian_bookmarks(
    root: &Path,
    files: &std::collections::BTreeSet<PathBuf>,
    headings: &std::collections::BTreeSet<(PathBuf, String)>,
    searches: &std::collections::BTreeSet<String>,
) -> Result<(), String> {
    let obsidian_dir = root.join(".obsidian");
    if !obsidian_dir.exists() {
        fs::create_dir_all(&obsidian_dir).map_err(|e| e.to_string())?;
    }
    let mut items = Vec::new();
    for path in files {
        if let Ok(rel) = path.strip_prefix(root) {
            items.push(serde_json::json!({
                "type": "file",
                "path": rel.to_string_lossy().replace('\\', "/"),
            }));
        }
    }
    for (path, heading) in headings {
        if let Ok(rel) = path.strip_prefix(root) {
            items.push(serde_json::json!({
                "type": "file",
                "path": rel.to_string_lossy().replace('\\', "/"),
                "subpath": format!("#{heading}"),
            }));
        }
    }
    for query in searches {
        if !query.trim().is_empty() {
            items.push(serde_json::json!({
                "type": "search",
                "query": query.trim(),
            }));
        }
    }
    let json = serde_json::to_string_pretty(&serde_json::json!({ "items": items }))
        .map_err(|e| e.to_string())?;
    crate::model::archive::write_file_atomically(&obsidian_dir.join("bookmarks.json"), json.as_bytes())
}

#[cfg(test)]
mod obsidian_meta_tests {
    use super::*;

    #[test]
    fn discovers_obsidian_plugins_and_roundtrips_bookmarks_json() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let note = root.join("Physics.md");
        fs::write(&note, "# Optics\nBody").unwrap();
        let plugin_dir = root.join(".obsidian/plugins/demo-plugin");
        fs::create_dir_all(&plugin_dir).unwrap();
        fs::write(plugin_dir.join("manifest.json"), r#"{"id":"demo-plugin","name":"Demo Plugin","version":"1.2.0"}"#).unwrap();
        fs::write(plugin_dir.join("main.js"), "module.exports = class {};").unwrap();

        let plugins = discover_obsidian_plugins(&root);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].name, "Demo Plugin");
        assert_eq!(plugins[0].version, "1.2.0");

        let mut files = std::collections::BTreeSet::new();
        files.insert(note.clone());
        let mut headings = std::collections::BTreeSet::new();
        headings.insert((note.clone(), "Optics".into()));
        let mut searches = std::collections::BTreeSet::new();
        searches.insert("tag:stem".into());

        save_obsidian_bookmarks(&root, &files, &headings, &searches).unwrap();
        let loaded = load_obsidian_bookmarks(&root);
        assert!(loaded.files.contains(&note));
        assert!(loaded.headings.contains(&(note, "Optics".into())));
        assert!(loaded.searches.contains("tag:stem"));
    }
}
