use super::vault::VaultFileEntry;

#[derive(Default)]
pub struct Query(Vec<Vec<Term>>);

struct Term {
    field: String,
    value: String,
    exclude: bool,
    property: Option<String>,
}

impl Query {
    pub fn parse(source: &str) -> Self {
        let mut words = Vec::new();
        let mut word = String::new();
        let mut quote = false;
        for ch in source.chars() {
            match ch {
                '"' => quote = !quote,
                ch if ch.is_whitespace() && !quote => {
                    if !word.is_empty() { words.push(std::mem::take(&mut word)); }
                }
                ch => word.push(ch),
            }
        }
        if !word.is_empty() { words.push(word); }
        let mut alternatives = vec![Vec::new()];
        for word in words {
            if word == "OR" {
                if alternatives.last().is_some_and(|terms| !terms.is_empty()) { alternatives.push(Vec::new()); }
                continue;
            }
            let (exclude, word) = word.strip_prefix('-').map_or((false, word.as_str()), |word| (true, word));
            if let Some(inner) = word.strip_prefix('[').and_then(|value| value.strip_suffix(']')) {
                let (name, value) = inner.split_once(':').unwrap_or((inner, ""));
                if !name.is_empty() {
                    if let Some(last) = alternatives.last_mut() {
                        last.push(Term {
                            property: Some(name.to_lowercase()), value: value.to_lowercase(), exclude,
                            field: "property".into(),
                        });
                    }
                    continue;
                }
            }
            let (field, value) = word.split_once(':').filter(|(field, _)| matches!(*field, "file" | "path" | "content" | "tag" | "line" | "block" | "section" | "task" | "task-todo" | "task-done"))
                .unwrap_or_else(|| word.strip_prefix('#').map_or(("", word), |tag| ("tag", tag)));
            if !value.is_empty() && let Some(terms) = alternatives.last_mut() {
                terms.push(Term { field: field.into(), value: if field == "tag" { value.trim_start_matches('#') } else { value }.to_lowercase(), exclude, property: None });
            }
        }
        alternatives.retain(|terms| !terms.is_empty());
        Self(alternatives)
    }

    pub fn matches(&self, note: &VaultFileEntry) -> bool {
        self.0.is_empty() || self.0.iter().any(|terms| terms.iter().all(|term| {
            let path = || note.search_names[0].contains(&term.value);
            let file = || note.search_names[1].contains(&term.value) || note.search_names[2].contains(&term.value);
            let content = || note.search_body.contains(&term.value);
            let tags = || note.search_tags.iter().any(|tag| {
                tag == &term.value || tag.strip_prefix(&term.value).is_some_and(|suffix| suffix.starts_with('/'))
            });
            let result = match term.field.as_str() {
                "property" => note.typed_properties.iter().any(|(key, value)| {
                    term.property.as_deref() == Some(key.to_lowercase().as_str())
                        && property_matches(value, &term.value)
                }),
                "task" | "task-todo" | "task-done" => note.tasks.iter().any(|(_, title, done, _)| {
                    let status_matches = match term.field.as_str() {
                        "task-todo" => !*done,
                        "task-done" => *done,
                        _ => true,
                    };
                    status_matches && title.to_lowercase().contains(&term.value)
                }),
                "file" => file(),
                "path" => path(),
                "content" => content(),
                "line" => note.search_body.lines().any(|line| line.contains(&term.value)),
                "block" => note.search_body.split("\n\n").any(|block| block.contains(&term.value)),
                "section" => note.search_body.split("\n#").any(|section| section.contains(&term.value)),
                "tag" => tags(),
                _ => file() || path() || content() || note.search_aliases.iter().any(|alias| alias.contains(&term.value)),
            };
            result != term.exclude
        }))
    }
}


fn property_matches(value: &serde_yaml::Value, query: &str) -> bool {
    use serde_yaml::Value;
    if query.is_empty() { return true; }
    if query == "null" { return value.is_null(); }
    match value {
        Value::String(text) => text.to_lowercase().contains(query),
        Value::Bool(flag) => flag.to_string() == query,
        Value::Number(number) => number.to_string() == query,
        Value::Sequence(items) => items.iter().any(|item| property_matches(item, query)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combines_content_phrases_paths_tags_and_exclusion() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let path = root.join("Class.md");
        std::fs::write(&path, "---\ntags: [school/biology]\n---\nCell membranes transport molecules.\n- [ ] Call Alex\n- [x] Email Alex").unwrap();
        let mut index = crate::engine::vault::VaultIndex::default();
        index.scan_dir(&root);
        let note = &index.markdown_notes[&path];
        assert!(Query::parse(r#"file:Class content:"cell membranes" #school -fungi"#).matches(note));
        assert!(!Query::parse(r#"content:"cell membranes" -transport"#).matches(note));
        assert!(Query::parse("frog OR path:Class").matches(note));
        assert!(Query::parse("task-todo:call task-done:email [tags:biology]").matches(note));
        assert!(!Query::parse("task-done:call").matches(note));
        assert!(Query::parse("[tags] -[priority]").matches(note));
        assert!(Query::parse("block:membranes").matches(note));
        assert!(!Query::parse("block:nonexistent").matches(note));
    }
}
