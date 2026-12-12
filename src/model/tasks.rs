//! Confirmed tasks and calendar events extracted from notebooks, persisted encrypted in
//! `tasks.bin` next to `library_index.json` without modifying notebook files.
//!
//! The file is sealed like the credential vault (Windows: DPAPI, so only this Windows user on this
//! computer can read it; elsewhere ChaCha20-Poly1305 with a key file). A plain `tasks.json` from an
//! older version is read once, re-saved sealed, and deleted.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

const MAGIC: &[u8; 4] = b"NST1";

/// Seals and opens the tasks file. The program registers the vault's protector at start (see
/// `cloud::tasks_seal`); a build without one (the shared core library) writes plain JSON.
pub trait Sealer: Send + Sync {
    fn id(&self) -> u8;
    fn protect(&self, dir: &Path, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn unprotect(&self, dir: &Path, sealed: &[u8]) -> Result<Vec<u8>, String>;
}

static SEALER: std::sync::OnceLock<Box<dyn Sealer>> = std::sync::OnceLock::new();

/// Register the sealer (first call wins).
pub fn set_sealer(s: Box<dyn Sealer>) {
    let _ = SEALER.set(s);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskItemKind {
    #[default]
    Task,
    Event,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedTaskItem {
    pub id: Uuid,
    pub kind: TaskItemKind,
    pub title: String,
    /// Optional ISO date `YYYY-MM-DD`.
    pub date: Option<String>,
    /// Optional 24-hour local time `HH:MM`.
    pub time: Option<String>,
    pub completed: bool,
    pub source_notebook_id: Option<Uuid>,
    pub source_notebook_title: String,
    pub source_page: Option<usize>,
    pub created_at: DateTime<Utc>,
    /// Priority tier: 0 = none, 1 = low, 2 = medium, 3 = high.
    pub priority: u8,
    /// Project / context tag (without leading `#`).
    pub project: String,
    /// Recurrence cadence: `""`, `"daily"`, `"weekly"`, or `"monthly"`.
    pub recurrence: String,
    /// Checklist subtasks rendered inside the Tasks Hub.
    pub subtasks: Vec<(String, bool)>,
    /// Optional focus time estimate in minutes (`~30m`, `~1h`).
    #[serde(default)]
    pub estimate_mins: Option<u16>,
    /// Freeform `@tags` parsed from task shorthand.
    #[serde(default)]
    pub tags: Vec<String>,
}

impl Default for SavedTaskItem {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: TaskItemKind::Task,
            title: String::new(),
            date: None,
            time: None,
            completed: false,
            source_notebook_id: None,
            source_notebook_title: String::new(),
            source_page: None,
            created_at: Utc::now(),
            priority: 0,
            project: String::new(),
            recurrence: String::new(),
            subtasks: Vec::new(),
            estimate_mins: None,
            tags: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskStore {
    pub items: Vec<SavedTaskItem>,
}

impl TaskStore {
    pub fn path() -> PathBuf {
        super::archive::app_data_dir().join("tasks.bin")
    }

    /// The plain-text file older versions wrote.
    pub fn legacy_path() -> PathBuf {
        super::archive::app_data_dir().join("tasks.json")
    }

    pub fn load() -> Self {
        Self::load_with_migration(&Self::path(), &Self::legacy_path())
    }

    /// Load `sealed`; when only the old plain file exists, read it, save it sealed and delete it.
    pub fn load_with_migration(sealed: &Path, legacy: &Path) -> Self {
        if sealed.exists() || !legacy.exists() {
            return Self::load_from(sealed);
        }
        let store = Self::load_from(legacy);
        if store.save_to(sealed).is_ok() && Self::load_from(sealed) == store {
            let _ = fs::remove_file(legacy);
        }
        store
    }

    /// Read a tasks file: sealed (`NST1`), or plain JSON from an older version.
    pub fn load_from(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else { return Self::default() };
        if bytes.len() > 5 && &bytes[..4] == MAGIC {
            let dir = path.parent().unwrap_or(Path::new("."));
            let Some(sealer) = SEALER.get() else { return Self::default() };
            if bytes[4] != sealer.id() {
                return Self::default();
            }
            return sealer.unprotect(dir, &bytes[5..]).ok().and_then(|p| serde_json::from_slice(&p).ok()).unwrap_or_default();
        }
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let json = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        let out = match SEALER.get() {
            Some(sealer) => {
                let mut out = MAGIC.to_vec();
                out.push(sealer.id());
                out.extend(sealer.protect(path.parent().unwrap_or(Path::new(".")), &json)?);
                out
            }
            None => json,
        };
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, out).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    /// Merge newly confirmed items into the store, skipping duplicates matching
    /// `(normalized title, date, source_notebook_id, source_page)`. Returns count added.
    pub fn merge_confirmed(&mut self, incoming: impl IntoIterator<Item = SavedTaskItem>) -> usize {
        let mut added = 0usize;
        for item in incoming {
            let norm_title = item.title.trim().to_lowercase();
            if norm_title.is_empty() {
                continue;
            }
            let norm_date = item
                .date
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let exists = self.items.iter().any(|existing| {
                existing.title.trim().to_lowercase() == norm_title
                    && existing
                        .date
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        == norm_date
                    && existing.source_page == item.source_page
                    && (existing.source_notebook_id == item.source_notebook_id
                        || existing.source_notebook_id.is_none()
                        || item.source_notebook_id.is_none())
            });
            if !exists {
                self.items.push(item);
                added += 1;
            }
        }
        added
    }
}

/// Normalize a `HH:MM` or `HH:MM:SS` string into zero-padded 24-hour `HH:MM`.
pub fn normalize_hhmm_time(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let (h_str, m_str) = trimmed.split_once(':')?;
    let h: u32 = h_str.trim().parse().ok()?;
    let m_part = m_str.split(':').next().unwrap_or(m_str).trim();
    let m: u32 = m_part.parse().ok()?;
    if h <= 23 && m <= 59 {
        Some(format!("{h:02}:{m:02}"))
    } else {
        None
    }
}

/// Escape RFC 5545 TEXT property characters (`\`, `;`, `,`, and newlines).
pub fn escape_ics_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    let normalized = s.replace("\r\n", "\n").replace('\r', "\n");
    for ch in normalized.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out
}

/// Serialize confirmed tasks and events to an RFC 5545 iCalendar (`.ics`) document with CRLF endings.
pub fn serialize_items_to_ics(items: &[SavedTaskItem], dtstamp_utc: DateTime<Utc>) -> String {
    let stamp = dtstamp_utc.format("%Y%m%dT%H%M%SZ").to_string();
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//NoteSys//Local Tasks//EN".into(),
        "CALSCALE:GREGORIAN".into(),
    ];

    for item in items {
        let uid = format!("{}@notesys.local", item.id);
        let summary = escape_ics_text(item.title.trim());
        let mut desc_parts = Vec::new();
        if !item.source_notebook_title.trim().is_empty() {
            desc_parts.push(format!("Notebook: {}", item.source_notebook_title.trim()));
        }
        if let Some(p) = item.source_page {
            desc_parts.push(format!("Page {}", p + 1));
        }
        let desc = escape_ics_text(&desc_parts.join(" — "));

        let parsed_date = item
            .date
            .as_deref()
            .and_then(|d| chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").ok());
        let parsed_time = item
            .time
            .as_deref()
            .and_then(normalize_hhmm_time)
            .and_then(|hm| chrono::NaiveTime::parse_from_str(&hm, "%H:%M").ok());

        if item.kind == TaskItemKind::Event
            && let Some(date) = parsed_date
        {
            lines.push("BEGIN:VEVENT".into());
            lines.push(format!("UID:{uid}"));
            lines.push(format!("DTSTAMP:{stamp}"));
            if let Some(time) = parsed_time {
                let start_dt = chrono::NaiveDateTime::new(date, time);
                let end_dt = start_dt + chrono::Duration::hours(1);
                lines.push(format!("DTSTART:{}", start_dt.format("%Y%m%dT%H%M%S")));
                lines.push(format!("DTEND:{}", end_dt.format("%Y%m%dT%H%M%S")));
            } else {
                let next_day = date.succ_opt().unwrap_or(date);
                lines.push(format!("DTSTART;VALUE=DATE:{}", date.format("%Y%m%d")));
                lines.push(format!("DTEND;VALUE=DATE:{}", next_day.format("%Y%m%d")));
            }
            lines.push(format!("SUMMARY:{summary}"));
            if !desc.is_empty() {
                lines.push(format!("DESCRIPTION:{desc}"));
            }
            lines.push("END:VEVENT".into());
        } else {
            lines.push("BEGIN:VTODO".into());
            lines.push(format!("UID:{uid}"));
            lines.push(format!("DTSTAMP:{stamp}"));
            lines.push(format!("SUMMARY:{summary}"));
            if let Some(date) = parsed_date {
                if let Some(time) = parsed_time {
                    let due_dt = chrono::NaiveDateTime::new(date, time);
                    lines.push(format!("DUE:{}", due_dt.format("%Y%m%dT%H%M%S")));
                } else {
                    lines.push(format!("DUE;VALUE=DATE:{}", date.format("%Y%m%d")));
                }
            }
            lines.push(format!(
                "STATUS:{}",
                if item.completed {
                    "COMPLETED"
                } else {
                    "NEEDS-ACTION"
                }
            ));
            if !desc.is_empty() {
                lines.push(format!("DESCRIPTION:{desc}"));
            }
            lines.push("END:VTODO".into());
        }
    }

    lines.push("END:VCALENDAR".into());
    let mut out = lines.join("\r\n");
    out.push_str("\r\n");
    out
}

fn parse_weekday_offset(token: &str, today: chrono::NaiveDate) -> Option<chrono::NaiveDate> {
    use chrono::Datelike;
    let target = match token {
        "mon" | "monday" => chrono::Weekday::Mon,
        "tue" | "tues" | "tuesday" => chrono::Weekday::Tue,
        "wed" | "wednesday" => chrono::Weekday::Wed,
        "thu" | "thur" | "thurs" | "thursday" => chrono::Weekday::Thu,
        "fri" | "friday" => chrono::Weekday::Fri,
        "sat" | "saturday" => chrono::Weekday::Sat,
        "sun" | "sunday" => chrono::Weekday::Sun,
        _ => return None,
    };
    let cur = today.weekday().num_days_from_monday() as i64;
    let dst = target.num_days_from_monday() as i64;
    let delta = if dst > cur { dst - cur } else { 7 - (cur - dst) };
    today.checked_add_signed(chrono::Duration::days(delta))
}

/// Parse natural-language OpenTodo-style task input such as:
/// `"Review chapter 4 tomorrow 14:00 !high #Math @weekly"`.
pub fn parse_quick_task(input: &str, today: chrono::NaiveDate) -> SavedTaskItem {
    let mut priority = 0u8;
    let mut project = String::new();
    let mut recurrence = String::new();
    let mut date: Option<String> = None;
    let mut time: Option<String> = None;
    let mut words: Vec<&str> = Vec::new();

    let tokens: Vec<&str> = input.split_whitespace().collect();
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = tokens[i];
        let lower = tok.to_ascii_lowercase();
        if i + 1 < tokens.len() && lower == "next" && tokens[i + 1].eq_ignore_ascii_case("week") {
            if let Some(d) = today.checked_add_signed(chrono::Duration::days(7)) {
                date = Some(d.format("%Y-%m-%d").to_string());
            }
            i += 2;
            continue;
        }
        if i + 1 < tokens.len() && lower == "every" {
            let nxt = tokens[i + 1].to_ascii_lowercase();
            match nxt.as_str() {
                "day" => { recurrence = "daily".into(); i += 2; continue; }
                "week" => { recurrence = "weekly".into(); i += 2; continue; }
                "month" => { recurrence = "monthly".into(); i += 2; continue; }
                _ => {}
            }
        }
        match lower.as_str() {
            "!high" | "!!!" => { priority = 3; i += 1; continue; }
            "!med" | "!medium" | "!!" => { priority = 2; i += 1; continue; }
            "!low" | "!" => { priority = 1; i += 1; continue; }
            "@daily" => { recurrence = "daily".into(); i += 1; continue; }
            "@weekly" => { recurrence = "weekly".into(); i += 1; continue; }
            "@monthly" => { recurrence = "monthly".into(); i += 1; continue; }
            "today" => { date = Some(today.format("%Y-%m-%d").to_string()); i += 1; continue; }
            "tomorrow" => {
                if let Some(d) = today.succ_opt() {
                    date = Some(d.format("%Y-%m-%d").to_string());
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        if let Some(tag) = tok.strip_prefix('#')
            && !tag.is_empty()
        {
            if project.is_empty() {
                project = tag.to_owned();
            }
            i += 1;
            continue;
        }
        if date.is_none()
            && chrono::NaiveDate::parse_from_str(tok, "%Y-%m-%d").is_ok()
        {
            date = Some(tok.to_owned());
            i += 1;
            continue;
        }
        if date.is_none()
            && let Some(wd) = parse_weekday_offset(&lower, today)
        {
            date = Some(wd.format("%Y-%m-%d").to_string());
            i += 1;
            continue;
        }
        if time.is_none()
            && let Some(hhmm) = normalize_hhmm_time(tok)
        {
            time = Some(hhmm);
            i += 1;
            continue;
        }
        words.push(tok);
        i += 1;
    }

    SavedTaskItem {
        title: words.join(" "),
        date,
        time,
        priority,
        project,
        recurrence,
        ..Default::default()
    }
}

/// Advance an ISO `YYYY-MM-DD` date according to a recurrence string (`daily`, `weekly`, `monthly`).
pub fn advance_recurrence_date(date_iso: &str, recurrence: &str) -> Option<String> {
    let base = chrono::NaiveDate::parse_from_str(date_iso.trim(), "%Y-%m-%d").ok()?;
    let next = match recurrence.trim().to_ascii_lowercase().as_str() {
        "daily" => base.checked_add_signed(chrono::Duration::days(1))?,
        "weekly" => base.checked_add_signed(chrono::Duration::days(7))?,
        "monthly" => base.checked_add_months(chrono::Months::new(1))?,
        _ => return None,
    };
    Some(next.format("%Y-%m-%d").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_store_round_trips_and_dedupes_on_title_date_and_page() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("tasks.json");
        let nb_id = Uuid::new_v4();

        let mut store = TaskStore::default();
        let t1 = SavedTaskItem {
            title: "Submit lab report".into(),
            date: Some("2026-12-01".into()),
            source_notebook_id: Some(nb_id),
            source_page: Some(2),
            ..Default::default()
        };
        let dup = SavedTaskItem {
            title: "  submit LAB report ".into(),
            date: Some("2026-12-01".into()),
            source_notebook_id: Some(nb_id),
            source_page: Some(2),
            ..Default::default()
        };
        let diff_page = SavedTaskItem {
            title: "Submit lab report".into(),
            date: Some("2026-12-01".into()),
            source_notebook_id: Some(nb_id),
            source_page: Some(4),
            ..Default::default()
        };

        assert_eq!(store.merge_confirmed(vec![t1, dup, diff_page]), 2);
        store.save_to(&p).unwrap();

        let loaded = TaskStore::load_from(&p);
        assert_eq!(loaded.items.len(), 2);

        // Legacy / minimal JSON tolerates missing optional fields
        fs::write(&p, br#"{"items":[{"title":"Read chapter 5"}]}"#).unwrap();
        let legacy = TaskStore::load_from(&p);
        assert_eq!(legacy.items.len(), 1);
        assert_eq!(legacy.items[0].title, "Read chapter 5");
        assert!(!legacy.items[0].completed);
    }

    #[test]
    fn an_old_plain_tasks_file_is_sealed_once_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let (sealed, legacy) = (dir.path().join("tasks.bin"), dir.path().join("tasks.json"));
        fs::write(&legacy, br#"{"items":[{"title":"Pay rent"},{"title":"Call mum"}]}"#).unwrap();
        let store = TaskStore::load_with_migration(&sealed, &legacy);
        assert_eq!(store.items.len(), 2);
        assert!(sealed.exists() && !legacy.exists(), "the plain copy is gone");
        assert_eq!(TaskStore::load_with_migration(&sealed, &legacy).items.len(), 2);
        // Nothing at all: an empty list, and no file is invented.
        let empty = tempfile::tempdir().unwrap();
        assert!(TaskStore::load_with_migration(&empty.path().join("tasks.bin"), &empty.path().join("tasks.json")).items.is_empty());
        assert!(!empty.path().join("tasks.bin").exists());
    }

    #[test]
    fn quick_task_parser_and_recurrence_advance_work() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let parsed = parse_quick_task("Review calculus tomorrow 14:30 !high #Math @weekly", today);
        assert_eq!(parsed.title, "Review calculus");
        assert_eq!(parsed.date.as_deref(), Some("2026-12-04"));
        assert_eq!(parsed.time.as_deref(), Some("14:30"));
        assert_eq!(parsed.priority, 3);
        assert_eq!(parsed.project, "Math");
        assert_eq!(parsed.recurrence, "weekly");

        assert_eq!(advance_recurrence_date("2026-12-04", "daily").as_deref(), Some("2026-12-05"));
        assert_eq!(advance_recurrence_date("2026-12-04", "weekly").as_deref(), Some("2026-12-11"));
        assert_eq!(advance_recurrence_date("2026-12-04", "monthly").as_deref(), Some("2027-01-04"));
    }
}
