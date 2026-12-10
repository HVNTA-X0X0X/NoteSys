//! Knowledge v2.5 Task NLP, Eisenhower Matrix, Typed Objects & Slash Blocks.

use chrono::{Datelike, Duration, NaiveDate, Weekday};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EisenhowerQuadrant { DoNow, Schedule, Delegate, Later }

impl EisenhowerQuadrant {
    pub const ALL: [Self; 4] = [Self::DoNow, Self::Schedule, Self::Delegate, Self::Later];
    #[inline]
    pub const fn title(self) -> &'static str {
        match self {
            Self::DoNow => "Do First · Urgent & Important",
            Self::Schedule => "Schedule · Important",
            Self::Delegate => "Quick Wins · Urgent",
            Self::Later => "Backlog · Later",
        }
    }
}

#[inline]
pub fn classify_eisenhower(priority: u8, due_iso: Option<&str>, today: NaiveDate) -> EisenhowerQuadrant {
    let important = priority >= 2;
    let urgent = due_iso
        .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .is_some_and(|d| d <= today + Duration::days(1));
    match (urgent, important) {
        (true, true) => EisenhowerQuadrant::DoNow,
        (false, true) => EisenhowerQuadrant::Schedule,
        (true, false) => EisenhowerQuadrant::Delegate,
        (false, false) => EisenhowerQuadrant::Later,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedTaskNlp {
    pub clean_title: String,
    pub due_iso: Option<String>,
    pub time_hhmm: Option<String>,
    pub recurrence: Option<String>,
    pub priority: Option<u8>,
    pub project: Option<String>,
    pub tags: Vec<String>,
    pub estimate_mins: Option<u16>,
}

pub fn parse_task_nlp(input: &str, today: NaiveDate) -> ParsedTaskNlp {
    let tokens: Vec<&str> = input.split_whitespace().collect();
    let mut out = ParsedTaskNlp::default();
    let mut kept = Vec::with_capacity(tokens.len());
    let mut i = 0usize;

    while i < tokens.len() {
        let tok = tokens[i];
        let low = tok.to_ascii_lowercase();
        match low.as_str() {
            "p1" | "!urgent" | "!high" => { out.priority = Some(3); i += 1; continue; }
            "p2" | "!med" | "!medium" => { out.priority = Some(2); i += 1; continue; }
            "p3" | "p4" | "!low" => { out.priority = Some(1); i += 1; continue; }
            _ => {}
        }
        if let Some(proj) = tok.strip_prefix('#') && !proj.is_empty() {
            out.project = Some(proj.to_owned()); i += 1; continue;
        }
        if let Some(tag) = tok.strip_prefix('@') && !tag.is_empty() {
            if matches!(tag.to_ascii_lowercase().as_str(), "daily" | "weekly" | "monthly") {
                out.recurrence = Some(tag.to_ascii_lowercase());
            } else { out.tags.push(tag.to_owned()); }
            i += 1; continue;
        }
        if let Some(est) = low.strip_prefix('~') {
            if let Some(mins) = est.strip_suffix('m').and_then(|n| n.parse::<u16>().ok()) {
                out.estimate_mins = Some(mins.clamp(5, 480)); i += 1; continue;
            }
            if let Some(hrs) = est.strip_suffix('h').and_then(|n| n.parse::<u16>().ok()) {
                out.estimate_mins = Some((hrs * 60).clamp(15, 480)); i += 1; continue;
            }
        }
        if low == "every" && i + 1 < tokens.len() {
            let nxt = tokens[i + 1].to_ascii_lowercase();
            if i + 2 < tokens.len() && nxt.parse::<u16>().is_ok()
                && matches!(tokens[i + 2].to_ascii_lowercase().as_str(), "day" | "days" | "week" | "weeks" | "month" | "months")
            {
                out.recurrence = Some(format!("every {nxt} {}", tokens[i + 2].to_ascii_lowercase()));
                i += 3; continue;
            } else if matches!(nxt.as_str(), "day" | "weekday" | "week" | "month" | "year" | "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun") {
                out.recurrence = Some(format!("every {nxt}"));
                i += 2; continue;
            }
        }
        if low == "today" || low == "tod" {
            out.due_iso = Some(today.format("%Y-%m-%d").to_string()); i += 1; continue;
        }
        if low == "tomorrow" || low == "tom" {
            out.due_iso = Some((today + Duration::days(1)).format("%Y-%m-%d").to_string()); i += 1; continue;
        }
        if low == "in" && i + 2 < tokens.len()
            && let Ok(n) = tokens[i + 1].parse::<i64>()
            && matches!(tokens[i + 2].to_ascii_lowercase().as_str(), "day" | "days" | "week" | "weeks")
        {
            let mult = if tokens[i + 2].to_ascii_lowercase().starts_with("week") { 7 } else { 1 };
            out.due_iso = Some((today + Duration::days(n * mult)).format("%Y-%m-%d").to_string());
            i += 3; continue;
        }
        if low == "next" && i + 1 < tokens.len() && let Some(wd) = parse_weekday(&tokens[i + 1].to_ascii_lowercase()) {
            let mut d = today + Duration::days(1);
            while d.weekday() != wd { d += Duration::days(1); }
            out.due_iso = Some(d.format("%Y-%m-%d").to_string());
            i += 2; continue;
        }
        if low == "at" && i + 1 < tokens.len() && is_hhmm(tokens[i + 1]) {
            out.time_hhmm = Some(tokens[i + 1].to_owned()); i += 2; continue;
        }
        if is_hhmm(&low) { out.time_hhmm = Some(tok.to_owned()); i += 1; continue; }
        kept.push(tok);
        i += 1;
    }
    out.clean_title = kept.join(" ");
    out
}

fn parse_weekday(s: &str) -> Option<Weekday> {
    Some(match s {
        "mon" | "monday" => Weekday::Mon, "tue" | "tuesday" => Weekday::Tue,
        "wed" | "wednesday" => Weekday::Wed, "thu" | "thursday" => Weekday::Thu,
        "fri" | "friday" => Weekday::Fri, "sat" | "saturday" => Weekday::Sat,
        "sun" | "sunday" => Weekday::Sun, _ => return None,
    })
}

fn is_hhmm(s: &str) -> bool {
    let Some((h, m)) = s.split_once(':') else { return false };
    h.len() <= 2 && m.len() == 2 && h.parse::<u8>().is_ok_and(|x| x < 24) && m.parse::<u8>().is_ok_and(|x| x < 60)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KnowledgeObjectKind { Page, Lecture, Concept, Task, Book, Person, Formula }

impl KnowledgeObjectKind {
    pub const ALL: [Self; 7] = [Self::Page, Self::Lecture, Self::Concept, Self::Task, Self::Book, Self::Person, Self::Formula];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Page => "Page", Self::Lecture => "Lecture", Self::Concept => "Concept",
            Self::Task => "Task", Self::Book => "Book", Self::Person => "Person", Self::Formula => "Formula",
        }
    }
}

pub const SLASH_BLOCKS: &[(&str, &str, &str)] = &[
    ("/h1", "Heading 1", "# "),
    ("/h2", "Heading 2", "## "),
    ("/todo", "To-Do Checkbox", "- [ ] "),
    ("/callout", "Callout Box", "> [!note] "),
    ("/code", "Code Block", "```\n\n```\n"),
    ("/math", "Math Block", "$$\n\n$$\n"),
    ("/table", "2-Column Table", "| Concept | Notes |\n| --- | --- |\n|  |  |\n"),
    ("/divider", "Section Divider", "\n---\n"),
    ("/link", "Wiki Backlink", "[[]]"),
];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_todoist_opentodo_nlp() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
        let p = parse_task_nlp("Review Thermodynamics tomorrow at 16:30 every 3 days p1 #Chemistry @exam ~45m", today);
        assert_eq!(p.clean_title, "Review Thermodynamics");
        assert_eq!(p.due_iso.as_deref(), Some("2026-12-07"));
        assert_eq!(p.priority, Some(3));
        assert_eq!(classify_eisenhower(3, p.due_iso.as_deref(), today), EisenhowerQuadrant::DoNow);
    }
}
