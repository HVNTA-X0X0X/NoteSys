//! Native support for Markdown queries used by the Obsidian Tasks plugin.

use chrono::{Datelike, Days, NaiveDate};
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Task {
    pub path: PathBuf,
    pub relative: String,
    pub line: usize,
    pub title: String,
    pub done: bool,
    pub due: Option<NaiveDate>,
}

pub fn blocks(source: &str, language: &str) -> Vec<String> {
    let mut output = Vec::new();
    let mut current: Option<String> = None;
    for event in Parser::new(source) {
        match event {
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) if info.split_whitespace().next() == Some(language) => {
                current = Some(String::new());
            }
            Event::Text(text) => {
                if let Some(current) = &mut current { current.push_str(&text); }
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some(current) = current.take() { output.push(current); }
            }
            _ => {}
        }
    }
    output
}

pub fn scan(source: &str) -> Vec<(usize, String, bool, Option<NaiveDate>)> {
    use pulldown_cmark::Options;
    let mut previous = 0;
    let mut line = 1;
    Parser::new_ext(source, Options::ENABLE_TASKLISTS).into_offset_iter().filter_map(|(event, span)| {
        let Event::TaskListMarker(done) = event else { return None; };
        line += source[previous..span.start].bytes().filter(|byte| *byte == b'\n').count();
        previous = span.start;
        let title = source[span.end..].lines().next().unwrap_or_default().trim().to_owned();
        let due = title.split_once('\u{1F4C5}').and_then(|(_, value)| value.split_whitespace().next())
            .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok());
        Some((line, title, done, due))
    }).collect()
}

/// Change the exact checkbox token, preserving the rest of the file verbatim.
pub fn toggle(source: &str, task: &Task) -> Result<String, String> {
    use pulldown_cmark::Options;
    let offset = source.split_inclusive('\n').take(task.line.saturating_sub(1)).map(str::len).sum::<usize>();
    let Some((_, span)) = Parser::new_ext(source, Options::ENABLE_TASKLISTS).into_offset_iter()
        .find(|(event, span)| {
            matches!(event, Event::TaskListMarker(done) if *done == task.done)
                && span.start >= offset && !source[offset..span.start].contains('\n')
                && source[span.end..].lines().next().unwrap_or_default().trim() == task.title
        })
    else { return Err("The task changed on disk. Refresh the vault and try again.".into()); };
    let mut updated = source.to_owned();
    updated.replace_range(span, if task.done { "[ ]" } else { "[x]" });
    Ok(updated)
}

pub struct Results<'a> {
    pub tasks: Vec<&'a Task>,
    pub group: Option<&'static str>,
    pub count_visible: bool,
    pub due_visible: bool,
}

pub fn query<'a>(source: &str, input: &'a [Task], today: NaiveDate) -> Result<Results<'a>, String> {
    let mut tasks: Vec<_> = input.iter().collect();
    let mut limit = None;
    let mut sort = None;
    let mut group = None;
    let mut count_visible = true;
    let mut due_visible = true;
    let date = |value: &str| {
        let value = value.trim();
        match value {
            "today" => Some(today),
            "tomorrow" => today.checked_add_days(Days::new(1)),
            "yesterday" => today.checked_sub_days(Days::new(1)),
            _ => NaiveDate::parse_from_str(value, "%Y-%m-%d").ok(),
        }
    };
    for line in source.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')) {
        match line {
            "done" => tasks.retain(|task| task.done),
            "not done" => tasks.retain(|task| !task.done),
            "has due date" => tasks.retain(|task| task.due.is_some()),
            "no due date" => tasks.retain(|task| task.due.is_none()),
            "hide task count" => count_visible = false,
            "hide due date" => due_visible = false,
            "hide edit button" => {}
            "sort by due" => sort = Some(false),
            "sort by due reverse" => sort = Some(true),
            "group by folder" => group = Some("folder"),
            "group by filename" | "group by path" => group = Some("path"),
            _ => {
                if let Some(count) = line.strip_prefix("limit ")
                    .and_then(|count| count.trim_start_matches("to ").split_whitespace().next())
                    .and_then(|count| count.parse::<usize>().ok())
                {
                    limit = Some(count);
                } else if let Some(needle) = line.strip_prefix("path includes ") {
                    let needle = needle.to_lowercase();
                    tasks.retain(|task| task.relative.to_lowercase().contains(&needle));
                } else if let Some(needle) = line.strip_prefix("description includes ") {
                    let needle = needle.to_lowercase();
                    tasks.retain(|task| task.title.to_lowercase().contains(&needle));
                } else if let Some(rule) = line.strip_prefix("due ") {
                    let mut parts = rule.split_whitespace();
                    let leading = parts.next().ok_or("A due-date filter needs a date.")?;
                    match leading {
                        "before" | "after" | "on" => {
                            let expected = date(parts.next().unwrap_or_default()).ok_or("Invalid due date.")?;
                            if parts.next().is_some() { return Err(format!("Unsupported due-date filter: {line}")); }
                            tasks.retain(|task| task.due.is_some_and(|due| match leading {
                                "before" => due < expected,
                                "after" => due > expected,
                                _ => due == expected,
                            }));
                        }
                        "this" if parts.next() == Some("month") && parts.next().is_none() => {
                            tasks.retain(|task| task.due.is_some_and(|due| due.year() == today.year() && due.month() == today.month()));
                        }
                        _ => {
                            let start = date(leading).ok_or_else(|| format!("Unsupported due-date filter: {line}"))?;
                            let end = parts.next().map(|value| date(value).ok_or("Invalid end date.")).transpose()?.unwrap_or(start);
                            if parts.next().is_some() { return Err(format!("Unsupported due-date filter: {line}")); }
                            tasks.retain(|task| task.due.is_some_and(|due| (start..=end).contains(&due)));
                        }
                    }
                } else {
                    return Err(format!("Unsupported Tasks instruction: {line}"));
                }
            }
        }
    }
    if let Some(reverse) = sort {
        tasks.sort_by_key(|task| (task.due.is_none(), if reverse { -task.due.map_or(0, |date| date.num_days_from_ce()) }
            else { task.due.map_or(0, |date| date.num_days_from_ce()) }));
    }
    if let Some(limit) = limit { tasks.truncate(limit); }
    if let Some(group) = group { tasks.sort_by(|a, b| task_group(a, group).cmp(task_group(b, group))); }
    Ok(Results { tasks, group, count_visible, due_visible })
}

pub fn task_group<'a>(task: &'a Task, group: &str) -> &'a str {
    match group {
        "folder" => task.relative.rsplit_once('/').map_or("Vault", |(folder, _)| folder),
        _ => &task.relative,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn query_uses_markdown_tasks_and_ignores_fenced_examples() {
        let note = "- [ ] Read \u{1F4C5} 2026-11-28\n- [x] Done \u{1F4C5} 2026-11-27\n\n```markdown\n- [ ] Example\n```\n";
        let records: Vec<_> = scan(note).into_iter().map(|(line,title,done,due)| Task {
            path: "School/Test.md".into(), relative: "School/Test.md".into(), line,title,done,due,
        }).collect();
        assert_eq!(records.len(), 2);
        let date = NaiveDate::from_ymd_opt(2026,11,28).unwrap();
        let rows = query("not done\ndue before tomorrow\npath includes School\nsort by due", &records, date).unwrap();
        assert_eq!(rows.tasks.len(), 1);
        assert_eq!(rows.tasks[0].line, 1);
        let updated = toggle(note, rows.tasks[0]).unwrap();
        assert!(updated.starts_with("- [x] Read"));
        assert!(toggle(&updated, rows.tasks[0]).is_err());
        assert!(query("sort by priority", &records, date).is_err());
    }
}
