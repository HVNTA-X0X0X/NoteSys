//! Translate common Dataview Query Language views to the local Bases evaluator.

use std::collections::HashMap;
use serde_json::{json, Map};

pub fn to_base(query: &str) -> Result<String, String> {
    let mut lines = query.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with("//"));
    let header = lines.next().ok_or("Enter a Dataview query.")?;
    let (kind, columns) = words(header);
    let kind = kind.to_ascii_lowercase();
    if !matches!(kind.as_str(), "table" | "list") {
        return Err("Dataview supports TABLE and LIST queries here.".into());
    }
    let mut specs = columns;
    let no_id = specs.get(..10).is_some_and(|value| value.eq_ignore_ascii_case("WITHOUT ID"))
        && specs.get(10..).is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
    if no_id { specs = specs[10..].trim(); }

    let body_lines: Vec<&str> = lines.collect();
    let mut formulas = Map::new();
    let mut properties = Map::new();
    let mut flattened: HashMap<String, String> = HashMap::new();

    // First pass: register FLATTEN bindings so column/WHERE/SORT/GROUP expressions can reference them.
    for &line in &body_lines {
        let (command, value) = words(line);
        if command.eq_ignore_ascii_case("FLATTEN") {
            if value.is_empty() { return Err("Missing expression after FLATTEN.".into()); }
            let (expr, label) = alias(value)?;
            let rewritten = substitute_aliases(expr, &flattened);
            let key = format!("flatten{}", flattened.len());
            formulas.insert(key.clone(), json!(rewritten));
            flattened.insert(label, format!("formula.{key}"));
        }
    }

    let mut order = Vec::new();
    let mut add_formula = |source: &str, label: Option<&str>| {
        let rewritten = substitute_aliases(source, &flattened);
        let key = format!("field{}", formulas.len());
        formulas.insert(key.clone(), json!(rewritten));
        let key = format!("formula.{key}");
        if let Some(label) = label { properties.insert(key.clone(), json!({"displayName": label})); }
        key
    };
    if !specs.is_empty() {
        for column in split_columns(specs)? {
            let (expression, label) = alias(column)?;
            order.push(add_formula(expression, Some(&label)));
        }
    }
    let mut filters = Vec::new();
    let mut sort = Vec::new();
    let mut limit = None;
    let mut group = None;
    for line in body_lines {
        let (command, value) = words(line);
        if value.is_empty() { return Err(format!("Missing expression after {command}.")); }
        match command.to_ascii_uppercase().as_str() {
            "FLATTEN" => {}
            "FROM" => filters.push(parse_from(value)?),
            "WHERE" => filters.push(substitute_aliases(value, &flattened)),
            "SORT" => for expression in split_columns(value)? {
                let (key, direction) = expression.rsplit_once(char::is_whitespace)
                    .filter(|(_, direction)| direction.eq_ignore_ascii_case("asc") || direction.eq_ignore_ascii_case("desc"))
                    .unwrap_or((expression, "asc"));
                sort.push(json!({ "property": add_formula(key.trim(), None), "direction": direction }));
            },
            "LIMIT" => limit = Some(value.parse::<usize>().map_err(|_| "Invalid Dataview LIMIT.")?),
            "GROUP" => {
                let (by, expression) = words(value);
                if !by.eq_ignore_ascii_case("BY") { return Err("Use GROUP BY followed by a property or expression.".into()); }
                let (key, label) = alias(expression)?;
                group = Some(json!({ "property": add_formula(key, Some(&label)), "direction": "ASC" }));
            }
            _ => return Err(format!("Unsupported Dataview instruction: {command}")),
        }
    }
    let mut view = json!({
        "name": "Dataview", "type": kind, "order": order, "sort": sort,
        "hideNoteColumn": no_id,
    });
    if let Some(limit) = limit { view["limit"] = json!(limit); }
    if let Some(group) = group { view["groupBy"] = group; }
    let mut base = json!({ "views": [view], "formulas": formulas, "properties": properties });
    if !filters.is_empty() { base["filters"] = json!({ "and": filters }); }
    serde_json::to_string(&base).map_err(|error| error.to_string())
}

fn parse_from(source: &str) -> Result<String, String> {
    let tokens = tokenize_from(source)?;
    if tokens.is_empty() {
        return Err("Missing expression after FROM.".into());
    }
    let mut cursor = 0usize;
    let expr = parse_from_or(&tokens, &mut cursor, 0)?;
    if cursor != tokens.len() {
        return Err(format!("Unexpected FROM token: {}", tokens[cursor]));
    }
    Ok(expr)
}

fn tokenize_from(source: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(ch) = source[i..].chars().next() {
        if ch.is_whitespace() {
            i += ch.len_utf8();
            continue;
        }
        if matches!(ch, '(' | ')' | '!' | '-' | '&' | '|') {
            tokens.push(ch.to_string());
            i += 1;
            continue;
        }
        if ch == '"' {
            let start = i;
            i += 1;
            let mut escaped = false;
            let mut closed = false;
            while let Some(c) = source[i..].chars().next() {
                i += c.len_utf8();
                if escaped { escaped = false; }
                else if c == '\\' { escaped = true; }
                else if c == '"' { closed = true; break; }
            }
            if !closed { return Err("Unclosed folder string in FROM.".into()); }
            tokens.push(source[start..i].to_owned());
            continue;
        }
        if source[i..].starts_with("[[") {
            let Some(end) = source[i..].find("]]") else {
                return Err("Unclosed link in FROM.".into());
            };
            tokens.push(source[i..i + end + 2].to_owned());
            i += end + 2;
            continue;
        }
        let start = i;
        while let Some(c) = source[i..].chars().next() {
            if c.is_whitespace() || matches!(c, '(' | ')' | '!' | '&' | '|') {
                break;
            }
            i += c.len_utf8();
        }
        tokens.push(source[start..i].to_owned());
    }
    Ok(tokens)
}

fn parse_from_or(tokens: &[String], cursor: &mut usize, depth: usize) -> Result<String, String> {
    let mut left = parse_from_and(tokens, cursor, depth)?;
    while tokens.get(*cursor).is_some_and(|t| t.eq_ignore_ascii_case("OR") || t == "|") {
        *cursor += 1;
        let right = parse_from_and(tokens, cursor, depth)?;
        left = format!("({left} || {right})");
    }
    Ok(left)
}

fn parse_from_and(tokens: &[String], cursor: &mut usize, depth: usize) -> Result<String, String> {
    let mut left = parse_from_atom(tokens, cursor, depth)?;
    while tokens.get(*cursor).is_some_and(|t| t.eq_ignore_ascii_case("AND") || t == "&") {
        *cursor += 1;
        let right = parse_from_atom(tokens, cursor, depth)?;
        left = format!("({left} && {right})");
    }
    Ok(left)
}

fn parse_from_atom(tokens: &[String], cursor: &mut usize, depth: usize) -> Result<String, String> {
    if depth > 32 {
        return Err("FROM expression is too deeply nested.".into());
    }
    let token = tokens.get(*cursor).ok_or("Incomplete FROM expression.")?;
    *cursor += 1;
    if token == "-" || token == "!" || token.eq_ignore_ascii_case("NOT") {
        let inner = parse_from_atom(tokens, cursor, depth + 1)?;
        return Ok(format!("!({inner})"));
    }
    if token == "(" {
        let inner = parse_from_or(tokens, cursor, depth + 1)?;
        if tokens.get(*cursor).map(String::as_str) != Some(")") {
            return Err("Expected closing parenthesis in FROM.".into());
        }
        *cursor += 1;
        return Ok(format!("({inner})"));
    }
    if let Some(tag) = token
        .strip_prefix('#')
        .filter(|tag| !tag.is_empty() && tag.chars().all(|ch| ch.is_alphanumeric() || "_-/".contains(ch)))
    {
        return Ok(format!("file.hasTag({})", json!(tag)));
    }
    if token.starts_with('"')
        && let Ok(folder) = serde_json::from_str::<String>(token)
    {
        return Ok(format!("file.inFolder({})", json!(folder)));
    }
    if let Some(link) = token.strip_prefix("[[").and_then(|s| s.strip_suffix("]]")) {
        return Ok(format!("file.hasLink({})", json!(link.trim())));
    }
    Err("Dataview FROM supports tags, quoted folders, [[links]], AND, OR, NOT, and parentheses.".into())
}

fn substitute_aliases(expr: &str, aliases: &HashMap<String, String>) -> String {
    if aliases.is_empty() {
        return expr.to_owned();
    }
    let mut out = String::with_capacity(expr.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut chars = expr.char_indices().peekable();
    let mut prev_dot = false;
    while let Some((idx, ch)) = chars.next() {
        if let Some(q) = quote {
            out.push(ch);
            if escaped { escaped = false; }
            else if ch == '\\' { escaped = true; }
            else if ch == q { quote = None; }
            prev_dot = false;
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
            out.push(ch);
            prev_dot = false;
            continue;
        }
        if (ch.is_alphabetic() || ch == '_') && !prev_dot {
            let mut end = idx + ch.len_utf8();
            while let Some(&(next_idx, next_ch)) = chars.peek() {
                if next_ch.is_alphanumeric() || next_ch == '_' {
                    end = next_idx + next_ch.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let ident = &expr[idx..end];
            if let Some(replacement) = aliases.get(ident) {
                out.push_str(replacement);
            } else {
                out.push_str(ident);
            }
            prev_dot = false;
            continue;
        }
        out.push(ch);
        prev_dot = ch == '.';
    }
    out
}

fn words(line: &str) -> (&str, &str) {
    line.split_once(char::is_whitespace).map_or((line, ""), |(word, rest)| (word, rest.trim()))
}

fn alias(column: &str) -> Result<(&str, String), String> {
    // An alias follows its expression. Ignore quoted " as " inside expressions.
    for index in unquoted(column)?.into_iter().rev() {
        if column.get(index..index + 4).is_some_and(|word| word.eq_ignore_ascii_case(" as ")) {
            let label = column[index + 4..].trim();
            if label.is_empty() { return Err("Missing column alias.".into()); }
            let label = serde_json::from_str::<String>(label).unwrap_or_else(|_| label.to_owned());
            return Ok((column[..index].trim(), label));
        }
    }
    Ok((column, column.into()))
}

fn split_columns(text: &str) -> Result<Vec<&str>, String> {
    let mut start = 0;
    let mut parts = Vec::new();
    for index in unquoted(text)? {
        if text.as_bytes()[index] == b',' {
            parts.push(text[start..index].trim());
            start = index + 1;
        }
    }
    parts.push(text[start..].trim());
    if parts.contains(&"") { return Err("Missing Dataview field.".into()); }
    Ok(parts)
}

fn unquoted(text: &str) -> Result<Vec<usize>, String> {
    let mut positions = Vec::new();
    let mut quote = None;
    let mut escaped = false;
    let mut stack = Vec::new();
    for (index, ch) in text.char_indices() {
        if let Some(delimiter) = quote {
            if escaped { escaped = false; }
            else if ch == '\\' { escaped = true; }
            else if ch == delimiter { quote = None; }
            continue;
        }
        if stack.is_empty() { positions.push(index); }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            ')' | ']' if stack.pop() != Some(ch) => return Err("Unbalanced query expression.".into()),
            _ => {}
        }
    }
    if quote.is_some() || !stack.is_empty() { return Err("Unclosed query expression.".into()); }
    Ok(positions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{bases::Base, vault::VaultIndex};

    #[test]
    fn translates_and_executes_existing_table_queries() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::write(root.join("Book.md"), "---\ntags: [books]\nscore: 8\n---\n").unwrap();
        std::fs::write(root.join("Todo.md"), "---\nscore: 15\n---\n").unwrap();
        let mut index = VaultIndex::default();
        index.scan_dir(&root);
        let source = to_base("TABLE round(score, 0) AS \"Mark\"\nFROM #books\nWHERE score >= 5\nSORT score DESC\nLIMIT 1").unwrap();
        let base = Base::parse(&source).unwrap();
        let rows = base.rows(&base.views[0], index.markdown_notes.values()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].note.title, "Book");
        assert_eq!(rows[0].cells[0].display(), "8");
        assert!(to_base("TABLE round(5, AS \"invalid\"").is_err());
    }

    #[test]
    fn supports_boolean_from_expressions_and_flatten() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("Archive")).unwrap();
        std::fs::write(root.join("Active.md"), "---\ntags: [books]\nscore: 4\n---\n").unwrap();
        std::fs::write(root.join("Archive/Old.md"), "---\ntags: [books]\nscore: 9\n---\n").unwrap();
        let mut index = VaultIndex::default();
        index.scan_dir(&root);
        let query = "TABLE doubled AS \"Double\"\nFROM #books AND -\"Archive\"\nFLATTEN score * 2 AS doubled\nWHERE doubled >= 8";
        let base = Base::parse(&to_base(query).unwrap()).unwrap();
        let rows = base.rows(&base.views[0], index.markdown_notes.values()).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].note.title, "Active");
        assert_eq!(rows[0].cells[0].display(), "8");
    }
}
