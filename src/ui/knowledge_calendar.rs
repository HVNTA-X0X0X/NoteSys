//! Apple-style Calendar built into NoteSys Knowledge, with Month / Week / Day views,
//! local JSON persistence (`knowledge_calendar.json`), and RFC 5545 `.ics` import & export.

use chrono::{Datelike, Duration, Local, NaiveDate, NaiveTime, Utc};
use egui::{Align2, Color32, CornerRadius, Frame, Margin, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::icons::IconKind;
use super::state::NoteSysApp;
use super::theme::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CalendarViewMode {
    #[default]
    Month,
    Week,
    Day,
    Year,
    Agenda,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RecurrenceRule {
    #[default]
    None,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl RecurrenceRule {
    pub const ALL: [Self; 5] = [Self::None, Self::Daily, Self::Weekly, Self::Monthly, Self::Yearly];
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Does not repeat",
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
            Self::Yearly => "Yearly",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EventColor {
    #[default]
    Blue,
    Green,
    Purple,
    Amber,
    Crimson,
}

impl EventColor {
    pub const ALL: [Self; 5] = [Self::Blue, Self::Green, Self::Purple, Self::Amber, Self::Crimson];

    pub fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Green => "Green",
            Self::Purple => "Purple",
            Self::Amber => "Amber",
            Self::Crimson => "Red",
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Self::Blue => super::folder_3d_peek::srgb_opaque([10, 132, 255]),
            Self::Green => super::folder_3d_peek::srgb_opaque([48, 209, 88]),
            Self::Purple => super::folder_3d_peek::srgb_opaque([175, 82, 222]),
            Self::Amber => super::folder_3d_peek::srgb_opaque([255, 159, 10]),
            Self::Crimson => super::folder_3d_peek::srgb_opaque([255, 69, 58]),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEvent {
    pub id: Uuid,
    pub title: String,
    /// ISO date `YYYY-MM-DD`.
    pub date: String,
    /// `HH:MM` 24h start time (used when `!all_day`).
    pub start_hhmm: String,
    /// `HH:MM` 24h end time (used when `!all_day`).
    pub end_hhmm: String,
    pub all_day: bool,
    pub location: String,
    pub notes: String,
    pub color: EventColor,
    /// Optional multi-day inclusive end date (`YYYY-MM-DD`).
    #[serde(default)]
    pub end_date: Option<String>,
    /// Optional recurrence cadence.
    #[serde(default)]
    pub recurrence: RecurrenceRule,
}

impl Default for CalendarEvent {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            title: String::new(),
            date: Local::now().format("%Y-%m-%d").to_string(),
            start_hhmm: "09:00".to_owned(),
            end_hhmm: "10:00".to_owned(),
            all_day: false,
            location: String::new(),
            notes: String::new(),
            color: EventColor::Blue,
            end_date: None,
            recurrence: RecurrenceRule::None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct CalendarStore {
    events: Vec<CalendarEvent>,
}

const MONTH_NAMES: [&str; 12] = [
    "January", "February", "March", "April", "May", "June",
    "July", "August", "September", "October", "November", "December",
];

#[derive(Clone, Copy, Debug)]
struct ParsedEventSpan {
    start: Option<NaiveDate>,
    end: Option<NaiveDate>,
    recurrence: RecurrenceRule,
}

impl ParsedEventSpan {
    #[inline]
    fn from_event(ev: &CalendarEvent) -> Self {
        let start = NaiveDate::parse_from_str(ev.date.trim(), "%Y-%m-%d").ok();
        let end = ev
            .end_date
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok());
        Self { start, end, recurrence: ev.recurrence }
    }

    /// Zero-allocation O(1) date occurrence test using pre-parsed `NaiveDate` integers.
    #[inline]
    fn occurs_on(self, day: NaiveDate) -> bool {
        let Some(start) = self.start else {
            return false;
        };
        if day == start {
            return true;
        }
        if let Some(end) = self.end
            && day >= start
            && day <= end
        {
            return true;
        }
        if day < start {
            return false;
        }
        match self.recurrence {
            RecurrenceRule::None => false,
            RecurrenceRule::Daily => true,
            RecurrenceRule::Weekly => day.weekday() == start.weekday(),
            RecurrenceRule::Monthly => day.day() == start.day(),
            RecurrenceRule::Yearly => day.month() == start.month() && day.day() == start.day(),
        }
    }
}

struct CalendarUiState {
    loaded: bool,
    events: Vec<CalendarEvent>,
    parsed: Vec<ParsedEventSpan>,
    view: CalendarViewMode,
    anchor: NaiveDate,
    selected: NaiveDate,
    search_query: String,
    color_filter: Option<EventColor>,
    editor_open: bool,
    editing_id: Option<Uuid>,
    draft: CalendarEvent,
    draft_end_date: String,
}

impl Default for CalendarUiState {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            loaded: false,
            events: Vec::new(),
            parsed: Vec::new(),
            view: CalendarViewMode::Month,
            anchor: today,
            selected: today,
            search_query: String::new(),
            color_filter: None,
            editor_open: false,
            editing_id: None,
            draft: CalendarEvent::default(),
            draft_end_date: String::new(),
        }
    }
}

impl CalendarUiState {
    #[inline]
    fn sync_parsed(&mut self) {
        self.parsed.clear();
        self.parsed.extend(self.events.iter().map(ParsedEventSpan::from_event));
    }
}

fn event_matches_filter(ev: &CalendarEvent, query_lower: &str, color_filter: Option<EventColor>) -> bool {
    if let Some(cf) = color_filter
        && ev.color != cf
    {
        return false;
    }
    if query_lower.is_empty() {
        return true;
    }
    ev.title.to_ascii_lowercase().contains(query_lower)
        || ev.location.to_ascii_lowercase().contains(query_lower)
        || ev.notes.to_ascii_lowercase().contains(query_lower)
}

fn calendar_store_path() -> std::path::PathBuf {
    crate::model::archive::app_data_dir().join("knowledge_calendar.json")
}

fn load_events() -> Vec<CalendarEvent> {
    let path = calendar_store_path();
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<CalendarStore>(&s).ok())
        .map(|s| s.events)
        .unwrap_or_default()
}

fn save_events(events: &[CalendarEvent]) {
    let path = calendar_store_path();
    let payload = CalendarStore {
        events: events.to_vec(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&payload) {
        let _ = crate::model::archive::write_file_atomically(&path, json.as_bytes());
    }
}

/// Request opening the New Event modal from anywhere (e.g. Command Palette).
pub fn open_new_event_modal(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("kb_cal_open_new_event"), true));
}

pub fn import_ics_via_dialog(ctx: &egui::Context, app: &mut NoteSysApp) {
    if let Some(path) = rfd::FileDialog::new()
        .add_filter("iCalendar", &["ics"])
        .pick_file()
    {
        match std::fs::read_to_string(&path) {
            Ok(raw) => {
                let parsed = parse_ics_events(&raw);
                let count = parsed.len();
                let state_id = egui::Id::new("kb_apple_calendar_state");
                let mut st = ctx
                    .data(|d| d.get_temp::<std::sync::Arc<std::sync::Mutex<CalendarUiState>>>(state_id))
                    .unwrap_or_else(|| {
                        std::sync::Arc::new(std::sync::Mutex::new(CalendarUiState::default()))
                    });
                if let Ok(mut guard) = st.lock() {
                    if !guard.loaded {
                        guard.events = load_events();
                        guard.loaded = true;
                    }
                    guard.events.extend(parsed);
                    guard.sync_parsed();
                    save_events(&guard.events);
                }
                let _ = &mut st;
                ctx.data_mut(|d| d.insert_temp(state_id, st));
                app.notify(format!("Imported {count} calendar event(s) from .ics"));
            }
            Err(e) => app.notify(format!("Failed to read .ics: {e}")),
        }
    }
}

pub fn export_ics_via_dialog(ctx: &egui::Context, app: &mut NoteSysApp) {
    let state_id = egui::Id::new("kb_apple_calendar_state");
    let events = ctx
        .data(|d| d.get_temp::<std::sync::Arc<std::sync::Mutex<CalendarUiState>>>(state_id))
        .and_then(|st| {
            st.lock().ok().map(|mut g| {
                if !g.loaded {
                    g.events = load_events();
                    g.loaded = true;
                }
                g.events.clone()
            })
        })
        .unwrap_or_else(load_events);

    let body = export_events_to_ics(&events);
    if let Some(dest) = rfd::FileDialog::new()
        .set_file_name("notesys-calendar.ics")
        .add_filter("iCalendar", &["ics"])
        .save_file()
    {
        match std::fs::write(&dest, body) {
            Ok(()) => app.notify(format!("Exported {} event(s) to {}", events.len(), dest.display())),
            Err(e) => app.notify(format!("Export failed: {e}")),
        }
    }
}

/// Unfold RFC 5545 folded lines (`CRLF + space/tab` or `LF + space/tab`).
fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let normalized = raw.replace("\r\n", "\n");
    let mut out: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            if let Some(last) = out.last_mut() {
                last.push_str(&line[1..]);
            }
        } else {
            out.push(line.to_owned());
        }
    }
    out
}

fn parse_ics_datetime(val: &str) -> Option<(String, Option<String>)> {
    let clean = val.trim().trim_end_matches('Z');
    if clean.len() >= 8 {
        let y = &clean[0..4];
        let m = &clean[4..6];
        let d = &clean[6..8];
        if y.chars().all(|c| c.is_ascii_digit())
            && m.chars().all(|c| c.is_ascii_digit())
            && d.chars().all(|c| c.is_ascii_digit())
        {
            let date = format!("{y}-{m}-{d}");
            if clean.len() >= 13 && clean.as_bytes()[8] == b'T' {
                let hh = &clean[9..11];
                let mm = &clean[11..13];
                if hh.chars().all(|c| c.is_ascii_digit()) && mm.chars().all(|c| c.is_ascii_digit()) {
                    return Some((date, Some(format!("{hh}:{mm}"))));
                }
            }
            return Some((date, None));
        }
    }
    None
}

fn unescape_ics_text(s: &str) -> String {
    s.replace("\\n", "\n")
        .replace("\\,", ",")
        .replace("\\;", ";")
        .replace("\\\\", "\\")
}

fn escape_ics_text(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\n', "\\n")
}

/// Parse RFC 5545 `.ics` text into `CalendarEvent` items.
pub fn parse_ics_events(raw: &str) -> Vec<CalendarEvent> {
    let mut events = Vec::new();
    let mut current: Option<CalendarEvent> = None;

    for line in unfold_ics_lines(raw) {
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("BEGIN:VEVENT") {
            current = Some(CalendarEvent::default());
            continue;
        }
        if trimmed.eq_ignore_ascii_case("END:VEVENT") {
            if let Some(ev) = current.take() {
                if !ev.title.is_empty() {
                    events.push(ev);
                }
            }
            continue;
        }
        let Some(ev) = current.as_mut() else { continue };
        let Some((key_raw, val)) = trimmed.split_once(':') else { continue };
        let key = key_raw.split(';').next().unwrap_or(key_raw).to_ascii_uppercase();
        match key.as_str() {
            "SUMMARY" => ev.title = unescape_ics_text(val.trim()),
            "LOCATION" => ev.location = unescape_ics_text(val.trim()),
            "DESCRIPTION" => ev.notes = unescape_ics_text(val.trim()),
            "DTSTART" => {
                if let Some((d, t)) = parse_ics_datetime(val) {
                    ev.date = d;
                    if let Some(hhmm) = t {
                        ev.start_hhmm = hhmm;
                        ev.all_day = false;
                    } else {
                        ev.all_day = true;
                    }
                }
            }
            "DTEND" => {
                if let Some((d, maybe_t)) = parse_ics_datetime(val) {
                    if let Some(hhmm) = maybe_t {
                        ev.end_hhmm = hhmm;
                        if !ev.date.is_empty() && d > ev.date {
                            ev.end_date = Some(d);
                        }
                    } else if let (Ok(sd), Ok(ed)) = (
                        NaiveDate::parse_from_str(&ev.date, "%Y-%m-%d"),
                        NaiveDate::parse_from_str(&d, "%Y-%m-%d"),
                    ) {
                        let inc = ed - Duration::days(1);
                        if inc > sd {
                            ev.end_date = Some(inc.format("%Y-%m-%d").to_string());
                        }
                    }
                }
            }
            "RRULE" => {
                let up = val.trim().to_ascii_uppercase();
                if up.contains("FREQ=DAILY") {
                    ev.recurrence = RecurrenceRule::Daily;
                } else if up.contains("FREQ=WEEKLY") {
                    ev.recurrence = RecurrenceRule::Weekly;
                } else if up.contains("FREQ=MONTHLY") {
                    ev.recurrence = RecurrenceRule::Monthly;
                } else if up.contains("FREQ=YEARLY") {
                    ev.recurrence = RecurrenceRule::Yearly;
                }
            }
            _ => {}
        }
    }
    events
}

/// Serialize `CalendarEvent` items to RFC 5545 `.ics`.
pub fn export_events_to_ics(events: &[CalendarEvent]) -> String {
    let mut out = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//NoteSys//Knowledge Calendar 1.0//EN\r\nCALSCALE:GREGORIAN\r\n",
    );
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    for ev in events {
        let d_compact = ev.date.replace('-', "");
        if d_compact.len() != 8 {
            continue;
        }
        out.push_str("BEGIN:VEVENT\r\n");
        out.push_str(&format!("UID:{}@notesys.local\r\n", ev.id));
        out.push_str(&format!("DTSTAMP:{stamp}\r\n"));
        let end_d_compact = ev
            .end_date
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.replace('-', ""))
            .filter(|s| s.len() == 8);
        if ev.all_day {
            out.push_str(&format!("DTSTART;VALUE=DATE:{d_compact}\r\n"));
            if let Some(end_s) = ev.end_date.as_deref()
                && let Ok(ed) = NaiveDate::parse_from_str(end_s.trim(), "%Y-%m-%d")
            {
                let exc = (ed + Duration::days(1)).format("%Y%m%d").to_string();
                out.push_str(&format!("DTEND;VALUE=DATE:{exc}\r\n"));
            }
        } else {
            let st = ev.start_hhmm.replace(':', "");
            let en = ev.end_hhmm.replace(':', "");
            let st_full = if st.len() == 4 { format!("{st}00") } else { "090000".to_owned() };
            let en_full = if en.len() == 4 { format!("{en}00") } else { "100000".to_owned() };
            let end_d = end_d_compact.as_deref().unwrap_or(&d_compact);
            out.push_str(&format!("DTSTART:{d_compact}T{st_full}\r\n"));
            out.push_str(&format!("DTEND:{end_d}T{en_full}\r\n"));
        }
        match ev.recurrence {
            RecurrenceRule::None => {}
            RecurrenceRule::Daily => out.push_str("RRULE:FREQ=DAILY\r\n"),
            RecurrenceRule::Weekly => out.push_str("RRULE:FREQ=WEEKLY\r\n"),
            RecurrenceRule::Monthly => out.push_str("RRULE:FREQ=MONTHLY\r\n"),
            RecurrenceRule::Yearly => out.push_str("RRULE:FREQ=YEARLY\r\n"),
        }
        out.push_str(&format!("SUMMARY:{}\r\n", escape_ics_text(&ev.title)));
        if !ev.location.trim().is_empty() {
            out.push_str(&format!("LOCATION:{}\r\n", escape_ics_text(&ev.location)));
        }
        if !ev.notes.trim().is_empty() {
            out.push_str(&format!("DESCRIPTION:{}\r\n", escape_ics_text(&ev.notes)));
        }
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

fn month_days_grid(year: i32, month: u32) -> Vec<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_else(|| Local::now().date_naive());
    // Monday = 0 .. Sunday = 6
    let offset = first.weekday().num_days_from_monday() as i64;
    let start = first - Duration::days(offset);
    (0..42).map(|i| start + Duration::days(i)).collect()
}

pub fn show_calendar_panel(ui: &mut Ui, app: &mut NoteSysApp) {
    let state_id = egui::Id::new("kb_apple_calendar_state");
    let arc = ui.ctx().data(|d| {
        d.get_temp::<std::sync::Arc<std::sync::Mutex<CalendarUiState>>>(state_id)
    }).unwrap_or_else(|| {
        let s = std::sync::Arc::new(std::sync::Mutex::new(CalendarUiState::default()));
        ui.ctx().data_mut(|d| d.insert_temp(state_id, s.clone()));
        s
    });

    let Ok(mut st) = arc.lock() else { return };
    if !st.loaded {
        st.events = load_events();
        st.sync_parsed();
        st.loaded = true;
    } else if st.parsed.len() != st.events.len() {
        st.sync_parsed();
    }

    if ui.ctx().data_mut(|d| d.remove_temp::<bool>(egui::Id::new("kb_cal_open_new_event"))).unwrap_or(false) {
        st.editing_id = None;
        st.draft = CalendarEvent {
            date: st.selected.format("%Y-%m-%d").to_string(),
            ..Default::default()
        };
        st.draft_end_date.clear();
        st.editor_open = true;
    }

    let today = Local::now().date_naive();
    let apple_red = super::folder_3d_peek::srgb_opaque([255, 59, 48]);
    let mut dirty_save = false;
    let mut trigger_import = false;
    let mut trigger_export = false;

    // Top Apple Calendar Header
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        let title = match st.view {
            CalendarViewMode::Month => st.anchor.format("%B %Y").to_string(),
            CalendarViewMode::Week => {
                let mon = st.anchor - Duration::days(st.anchor.weekday().num_days_from_monday() as i64);
                let sun = mon + Duration::days(6);
                format!("{} – {}", mon.format("%b %-d"), sun.format("%b %-d, %Y"))
            }
            CalendarViewMode::Day => st.selected.format("%A, %B %-d, %Y").to_string(),
            CalendarViewMode::Year => st.anchor.format("%Y").to_string(),
            CalendarViewMode::Agenda => format!("Agenda · {}", st.anchor.format("%B %Y")),
        };
        ui.label(RichText::new(title).size(20.0).family(semibold_family()).color(text_primary()));

        ui.add_space(6.0);
        if super::nsm::button(ui, "cal_prev", Some(IconKind::ChevronLeft), "", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
            match st.view {
                CalendarViewMode::Month => {
                    let (y, m) = if st.anchor.month() == 1 { (st.anchor.year() - 1, 12) } else { (st.anchor.year(), st.anchor.month() - 1) };
                    if let Some(d) = NaiveDate::from_ymd_opt(y, m, 1) { st.anchor = d; }
                }
                CalendarViewMode::Week => st.anchor -= Duration::days(7),
                CalendarViewMode::Year => {
                    if let Some(d) = NaiveDate::from_ymd_opt(st.anchor.year() - 1, st.anchor.month(), 1) {
                        st.anchor = d;
                    }
                }
                CalendarViewMode::Agenda => st.anchor -= Duration::days(14),
                CalendarViewMode::Day => {
                    st.selected -= Duration::days(1);
                    st.anchor = st.selected;
                }
            }
        }
        if super::nsm::button(ui, "cal_today", None, "Today", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
            st.anchor = today;
            st.selected = today;
        }
        if super::nsm::button(ui, "cal_next", Some(IconKind::ChevronRight), "", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
            match st.view {
                CalendarViewMode::Month => {
                    let (y, m) = if st.anchor.month() == 12 { (st.anchor.year() + 1, 1) } else { (st.anchor.year(), st.anchor.month() + 1) };
                    if let Some(d) = NaiveDate::from_ymd_opt(y, m, 1) { st.anchor = d; }
                }
                CalendarViewMode::Week => st.anchor += Duration::days(7),
                CalendarViewMode::Year => {
                    if let Some(d) = NaiveDate::from_ymd_opt(st.anchor.year() + 1, st.anchor.month(), 1) {
                        st.anchor = d;
                    }
                }
                CalendarViewMode::Agenda => st.anchor += Duration::days(14),
                CalendarViewMode::Day => {
                    st.selected += Duration::days(1);
                    st.anchor = st.selected;
                }
            }
        }

        let mut v_idx = match st.view {
            CalendarViewMode::Month => 0,
            CalendarViewMode::Week => 1,
            CalendarViewMode::Day => 2,
            CalendarViewMode::Year => 3,
            CalendarViewMode::Agenda => 4,
        };
        if super::nsm::tabs_compact(ui, egui::Id::new("kb_cal_view_tabs"), &mut v_idx, &["Month", "Week", "Day", "Year", "Agenda"], 320.0) {
            st.view = match v_idx {
                1 => CalendarViewMode::Week,
                2 => CalendarViewMode::Day,
                3 => CalendarViewMode::Year,
                4 => CalendarViewMode::Agenda,
                _ => CalendarViewMode::Month,
            };
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if super::nsm::button(ui, "cal_new_ev", Some(IconKind::Plus), "New Event", super::nsm::ButtonVariant::Primary, 28.0).clicked() {
                st.editing_id = None;
                st.draft = CalendarEvent {
                    date: st.selected.format("%Y-%m-%d").to_string(),
                    ..Default::default()
                };
                st.draft_end_date.clear();
                st.editor_open = true;
            }
            if super::nsm::button(ui, "cal_exp_ics", Some(IconKind::Export), "Export .ics", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                trigger_export = true;
            }
            if super::nsm::button(ui, "cal_imp_ics", Some(IconKind::Import), "Import .ics", super::nsm::ButtonVariant::Secondary, 28.0).clicked() {
                trigger_import = true;
            }
        });
    });

    ui.add_space(12.0);
    let avail = ui.available_size();
    let show_side = avail.x >= 720.0;
    let side_w = if show_side { (avail.x * 0.24).clamp(176.0, 220.0) } else { 0.0 };
    let grid_w = (avail.x - side_w - if show_side { 12.0 } else { 0.0 }).max(240.0);
    let grid_h = (avail.y - 8.0).max(260.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;

        // Left Apple Sidebar: Selected Day Agenda + Upcoming
        if show_side {
            Frame::new()
                .fill(card_fill())
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                    ui.set_width((side_w - 24.0).max(140.0));
                    ui.set_min_height((grid_h - 24.0).max(160.0));
                    ui.add(
                        egui::TextEdit::singleline(&mut st.search_query)
                            .hint_text("Search events…")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if ui.selectable_label(st.color_filter.is_none(), RichText::new("All").size(10.5)).clicked() {
                            st.color_filter = None;
                        }
                        for c in EventColor::ALL {
                            let (dr, dresp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                            ui.painter().circle_filled(dr.center(), 5.0, c.color());
                            if st.color_filter == Some(c) {
                                ui.painter().circle_stroke(dr.center(), 7.0, Stroke::new(1.5_f32, text_primary()));
                            }
                            if dresp.on_hover_text(c.label()).clicked() {
                                st.color_filter = if st.color_filter == Some(c) { None } else { Some(c) };
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(st.selected.format("%A, %b %-d").to_string())
                            .size(14.0)
                            .family(semibold_family())
                            .color(text_primary()),
                    );
                    ui.add_space(8.0);
                    let q_side = st.search_query.trim().to_ascii_lowercase();
                    let cf_side = st.color_filter;
                    let day_events: Vec<CalendarEvent> = st
                        .events
                        .iter()
                        .zip(st.parsed.iter())
                        .filter(|(e, p)| p.occurs_on(st.selected) && event_matches_filter(e, &q_side, cf_side))
                        .map(|(e, _)| e.clone())
                        .collect();
                    if day_events.is_empty() {
                        ui.label(RichText::new("No events scheduled").size(12.0).color(text_muted()));
                    } else {
                        for ev in day_events {
                            let col = ev.color.color();
                            Frame::new()
                                .fill(fill_soft())
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 8))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let (dot_r, _) = ui.allocate_exact_size(Vec2::new(4.0, 24.0), Sense::hover());
                                        ui.painter().rect_filled(dot_r, CornerRadius::same(2), col);
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&ev.title).size(12.5).family(semibold_family()).color(text_primary()));
                                            let when = if ev.all_day { "All Day".to_owned() } else { format!("{} – {}", ev.start_hhmm, ev.end_hhmm) };
                                            ui.label(RichText::new(when).size(11.0).family(mono_family()).color(text_muted()));
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                    }

                    ui.add_space(12.0);
                    ui.separator();
                    ui.add_space(8.0);
                    ui.label(RichText::new("UPCOMING").size(10.5).family(mono_family()).color(text_muted()));
                    ui.add_space(6.0);
                    let today_iso = today.format("%Y-%m-%d").to_string();
                    let mut upcoming: Vec<CalendarEvent> = st
                        .events
                        .iter()
                        .filter(|e| {
                            (e.date >= today_iso || e.recurrence != RecurrenceRule::None)
                                && event_matches_filter(e, &q_side, cf_side)
                        })
                        .cloned()
                        .collect();
                    upcoming.sort_by(|a, b| a.date.cmp(&b.date).then(a.start_hhmm.cmp(&b.start_hhmm)));
                    for ev in upcoming.into_iter().take(6) {
                        ui.horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.5, ev.color.color());
                            let short_d = ev.date.get(5..).unwrap_or(&ev.date);
                            ui.add(egui::Label::new(RichText::new(format!("{short_d} · {}", ev.title)).size(11.5).color(text_secondary())).truncate());
                        });
                    }
                    });
                });
        }

        // Main Calendar Grid
        Frame::new()
            .fill(card_fill())
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(12))
            .stroke(Stroke::new(1.0_f32, border_subtle()))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                ui.set_width((grid_w - 24.0).max(200.0));
                ui.set_min_height((grid_h - 24.0).max(220.0));
                let inner_w = ui.available_width();
                let q_lower = st.search_query.trim().to_ascii_lowercase();
                let cf = st.color_filter;
                match st.view {
                    CalendarViewMode::Month => {
                        let col_w = ((inner_w - 4.0) / 7.0).floor().max(28.0);
                        let row_h = ((grid_h - 56.0) / 6.0).clamp(48.0, 96.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for day_name in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
                                let (r, _) = ui.allocate_exact_size(Vec2::new(col_w, 22.0), Sense::hover());
                                ui.painter().text(r.center(), Align2::CENTER_CENTER, day_name, egui::FontId::new(11.5, semibold_family()), text_muted());
                            }
                        });
                        let days = month_days_grid(st.anchor.year(), st.anchor.month());
                        for week in days.chunks_exact(7) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for &day in week {
                                    let in_month = day.month() == st.anchor.month();
                                    let is_today = day == today;
                                    let is_sel = day == st.selected;
                                    let (cell_r, resp) = ui.allocate_exact_size(Vec2::new(col_w, row_h), Sense::click());
                                    if resp.clicked() {
                                        st.selected = day;
                                    }
                                    if resp.double_clicked() {
                                        st.selected = day;
                                        st.editing_id = None;
                                        st.draft = CalendarEvent {
                                            date: day.format("%Y-%m-%d").to_string(),
                                            ..Default::default()
                                        };
                                        st.draft_end_date.clear();
                                        st.editor_open = true;
                                    }
                                    let bg = if is_sel {
                                        accent_color().gamma_multiply(0.10)
                                    } else if resp.hovered() {
                                        fill_soft()
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    ui.painter().rect(cell_r, CornerRadius::same(8), bg, Stroke::new(0.5_f32, border_subtle()), egui::StrokeKind::Inside);

                                    let num_center = pos2(cell_r.left() + 16.0, cell_r.top() + 14.0);
                                    if is_today {
                                        ui.painter().circle_filled(num_center, 10.0, apple_red);
                                    }
                                    let num_col = if is_today {
                                        Color32::WHITE
                                    } else if in_month {
                                        text_primary()
                                    } else {
                                        text_muted()
                                    };
                                    ui.painter().text(
                                        num_center,
                                        Align2::CENTER_CENTER,
                                        day.day().to_string(),
                                        egui::FontId::new(11.5, semibold_family()),
                                        num_col,
                                    );

                                    let mut y_off = 28.0_f32;
                                    for (ev, _) in st.events.iter().zip(st.parsed.iter()).filter(|(e, p)| p.occurs_on(day) && event_matches_filter(e, &q_lower, cf)).take(2) {
                                        if y_off + 16.0 > row_h {
                                            break;
                                        }
                                        let pill = Rect::from_min_size(
                                            pos2(cell_r.left() + 4.0, cell_r.top() + y_off),
                                            vec2((col_w - 8.0).max(16.0), 15.0),
                                        );
                                        ui.painter().rect_filled(pill, CornerRadius::same(4), ev.color.color().gamma_multiply(0.22));
                                        ui.painter().rect_filled(
                                            Rect::from_min_size(pill.min, vec2(3.0, pill.height())),
                                            CornerRadius::same(2),
                                            ev.color.color(),
                                        );
                                        ui.painter().with_clip_rect(pill).text(
                                            pos2(pill.left() + 6.0, pill.center().y),
                                            Align2::LEFT_CENTER,
                                            &ev.title,
                                            egui::FontId::proportional(10.0),
                                            text_primary(),
                                        );
                                        y_off += 17.0;
                                    }
                                }
                            });
                        }
                    }
                    CalendarViewMode::Week => {
                        let mon = st.anchor - Duration::days(st.anchor.weekday().num_days_from_monday() as i64);
                        let col_w = (inner_w / 7.0).floor();
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for i in 0..7 {
                                let day = mon + Duration::days(i);
                                let is_today = day == today;
                                let (r, resp) = ui.allocate_exact_size(Vec2::new(col_w, 36.0), Sense::click());
                                if resp.clicked() { st.selected = day; }
                                if is_today {
                                    ui.painter().circle_filled(r.center() + vec2(0.0, 6.0), 10.0, apple_red);
                                }
                                ui.painter().text(r.center() - vec2(0.0, 9.0), Align2::CENTER_CENTER, day.format("%a").to_string(), egui::FontId::proportional(10.5), text_muted());
                                ui.painter().text(r.center() + vec2(0.0, 6.0), Align2::CENTER_CENTER, day.day().to_string(), egui::FontId::new(12.0, semibold_family()), if is_today { Color32::WHITE } else { text_primary() });
                            }
                        });
                        ui.separator();
                        ScrollArea::vertical().id_salt("kb_cal_week_scroll").max_height((grid_h - 90.0).max(160.0)).show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                for i in 0..7 {
                                    let day = mon + Duration::days(i);
                                    ui.vertical(|ui| {
                                        ui.set_width(col_w);
                                        for (ev, _) in st.events.iter().zip(st.parsed.iter()).filter(|(e, p)| p.occurs_on(day) && event_matches_filter(e, &q_lower, cf)) {
                                            Frame::new()
                                                .fill(ev.color.color().gamma_multiply(0.18))
                                                .corner_radius(CornerRadius::same(8))
                                                .inner_margin(Margin::same(8))
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(&ev.title).size(11.5).strong().color(text_primary()));
                                                    let sub = if ev.all_day { "All day".to_owned() } else { ev.start_hhmm.clone() };
                                                    ui.label(RichText::new(sub).size(10.0).family(mono_family()).color(text_muted()));
                                                });
                                            ui.add_space(4.0);
                                        }
                                    });
                                }
                            });
                        });
                    }
                    CalendarViewMode::Day => {
                        ScrollArea::vertical().id_salt("kb_cal_day_scroll").max_height((grid_h - 56.0).max(180.0)).show(ui, |ui| {
                            let mut delete_id: Option<Uuid> = None;
                            let mut edit_ev: Option<CalendarEvent> = None;
                            for (ev, _) in st.events.iter().zip(st.parsed.iter()).filter(|(e, p)| p.occurs_on(st.selected) && event_matches_filter(e, &q_lower, cf)) {
                                Frame::new()
                                    .fill(fill_soft())
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(12, 8))
                                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (bar, _) = ui.allocate_exact_size(Vec2::new(4.0, 32.0), Sense::hover());
                                            ui.painter().rect_filled(bar, CornerRadius::same(2), ev.color.color());
                                            ui.vertical(|ui| {
                                                ui.label(RichText::new(&ev.title).size(13.5).family(semibold_family()).color(text_primary()));
                                                let meta_line = if ev.all_day {
                                                    format!("All Day · {}", ev.location)
                                                } else {
                                                    format!("{} – {} {}", ev.start_hhmm, ev.end_hhmm, ev.location)
                                                };
                                                ui.label(RichText::new(meta_line.trim()).size(11.5).family(mono_family()).color(text_muted()));
                                                if !ev.notes.is_empty() {
                                                    ui.label(RichText::new(&ev.notes).size(12.0).color(text_secondary()));
                                                }
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if super::nsm::button(ui, ("cal_del", ev.id), Some(IconKind::Trash), "Delete", super::nsm::ButtonVariant::Ghost, 24.0).clicked() {
                                                    delete_id = Some(ev.id);
                                                }
                                                if super::nsm::button(ui, ("cal_edit", ev.id), Some(IconKind::Pen), "Edit", super::nsm::ButtonVariant::Secondary, 24.0).clicked() {
                                                    edit_ev = Some(ev.clone());
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(6.0);
                            }
                            if let Some(did) = delete_id {
                                st.events.retain(|e| e.id != did);
                                dirty_save = true;
                            }
                            if let Some(ev) = edit_ev {
                                st.editing_id = Some(ev.id);
                                st.draft_end_date = ev.end_date.clone().unwrap_or_default();
                                st.draft = ev;
                                st.editor_open = true;
                            }
                        });
                    }
                    CalendarViewMode::Year => {
                        // DayFlow-inspired 12-month Year overview grid with event density dots (4px grid compliant)
                        let year = st.anchor.year();
                        ScrollArea::vertical().id_salt("kb_cal_year_scroll").show(ui, |ui| {
                            let cols = if ui.available_width() >= 760.0 { 4 } else if ui.available_width() >= 520.0 { 3 } else { 2 };
                            let cell_w = ((ui.available_width() - (cols as f32 - 1.0) * 8.0) / cols as f32).max(140.0);
                            for row_m in (1..=12).step_by(cols) {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    for m in row_m..(row_m + cols).min(13) {
                                        let Some(first) = NaiveDate::from_ymd_opt(year, m as u32, 1) else { continue };
                                        let next_m_first = if m == 12 {
                                            NaiveDate::from_ymd_opt(year + 1, 1, 1)
                                        } else {
                                            NaiveDate::from_ymd_opt(year, (m + 1) as u32, 1)
                                        };
                                        let m_days = next_m_first.map_or(31, |nf| (nf - first).num_days().clamp(28, 31));
                                        let mut m_event_days = 0usize;
                                        for off in 0..m_days {
                                            let day_k = first + Duration::days(off);
                                            if st.events.iter().zip(st.parsed.iter()).any(|(e, p)| p.occurs_on(day_k) && event_matches_filter(e, &q_lower, cf)) {
                                                m_event_days += 1;
                                            }
                                        }
                                        let month_name = MONTH_NAMES[(m - 1).min(11)];
                                        Frame::new()
                                            .fill(card_fill())
                                            .corner_radius(CornerRadius::same(8))
                                            .inner_margin(Margin::symmetric(8, 8))
                                            .stroke(Stroke::new(1.0_f32, border_subtle()))
                                            .show(ui, |ui| {
                                                ui.set_width(cell_w - 16.0);
                                                ui.horizontal(|ui| {
                                                    if ui.add(egui::Button::new(RichText::new(month_name).size(12.5).family(semibold_family()).color(text_primary())).frame(false)).clicked() {
                                                        st.anchor = first;
                                                        st.selected = first;
                                                        st.view = CalendarViewMode::Month;
                                                    }
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        if m_event_days > 0 {
                                                            ui.label(RichText::new(format!("{m_event_days}")).size(10.5).color(accent_color()));
                                                        }
                                                    });
                                                });
                                                ui.add_space(4.0);
                                                let offset = first.weekday().num_days_from_monday() as i64;
                                                let mut d = first - Duration::days(offset);
                                                for _wk in 0..6 {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 2.0;
                                                        for _wd in 0..7 {
                                                            let in_m = d.month() == m as u32;
                                                            let has_ev = in_m && st.events.iter().zip(st.parsed.iter()).any(|(e, p)| p.occurs_on(d) && event_matches_filter(e, &q_lower, cf));
                                                            let is_t = d == today;
                                                            let lbl = if in_m { format!("{:2}", d.day()) } else { "  ".to_owned() };
                                                            let col = if is_t {
                                                                accent_color()
                                                            } else if has_ev {
                                                                text_primary()
                                                            } else {
                                                                text_muted()
                                                            };
                                                            if ui.add(egui::Button::new(RichText::new(lbl).size(10.0).color(col)).frame(false)).clicked() && in_m {
                                                                st.anchor = d;
                                                                st.selected = d;
                                                                st.view = CalendarViewMode::Day;
                                                            }
                                                            d += Duration::days(1);
                                                        }
                                                    });
                                                }
                                            });
                                    }
                                });
                                ui.add_space(8.0);
                            }
                        });
                    }
                    CalendarViewMode::Agenda => {
                        // Calendar Card Pro-inspired grouped Agenda list with all-day pills & accent bars
                        let mut edit_ev: Option<CalendarEvent> = None;
                        let mut delete_id: Option<Uuid> = None;
                        let mut upcoming: Vec<CalendarEvent> = st
                            .events
                            .iter()
                            .filter(|e| event_matches_filter(e, &q_lower, cf))
                            .cloned()
                            .collect();
                        upcoming.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.start_hhmm.cmp(&b.start_hhmm)));
                        ScrollArea::vertical().id_salt("kb_cal_agenda_scroll").show(ui, |ui| {
                            if upcoming.is_empty() {
                                ui.add_space(24.0);
                                ui.label(RichText::new("No matching events. Click \"New Event\" to add one.").size(13.0).color(text_muted()));
                            }
                            let today_iso_agenda = today.format("%Y-%m-%d").to_string();
                            let mut last_date = String::new();
                            for ev in &upcoming {
                                if ev.date != last_date {
                                    last_date = ev.date.clone();
                                    ui.add_space(8.0);
                                    let day_tag = if ev.date == today_iso_agenda {
                                        format!("Today · {}", ev.date)
                                    } else {
                                        ev.date.clone()
                                    };
                                    ui.label(RichText::new(day_tag).size(12.0).family(semibold_family()).color(accent_color()));
                                    ui.add_space(4.0);
                                }
                                Frame::new()
                                    .fill(card_fill())
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::symmetric(12, 8))
                                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            let (bar_r, _) = ui.allocate_exact_size(vec2(4.0, 28.0), Sense::hover());
                                            ui.painter().rect_filled(bar_r, CornerRadius::same(4), ev.color.color());
                                            ui.add_space(8.0);
                                            ui.vertical(|ui| {
                                                ui.label(RichText::new(&ev.title).size(13.0).family(semibold_family()).color(text_primary()));
                                                let mut meta = if ev.all_day {
                                                    "All day".to_owned()
                                                } else {
                                                    format!("{} – {}", ev.start_hhmm, ev.end_hhmm)
                                                };
                                                if let Some(end_d) = ev.end_date.as_deref().filter(|s| !s.is_empty()) {
                                                    meta.push_str(&format!(" · through {end_d}"));
                                                }
                                                if ev.recurrence != RecurrenceRule::None {
                                                    meta.push_str(&format!(" · {}", ev.recurrence.label()));
                                                }
                                                if !ev.location.is_empty() {
                                                    meta.push_str(&format!(" · {}", ev.location));
                                                }
                                                ui.label(RichText::new(meta).size(11.5).color(text_secondary()));
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if super::nsm::button(ui, ("cal_ag_del", ev.id), Some(IconKind::Trash), "Delete", super::nsm::ButtonVariant::Ghost, 24.0).clicked() {
                                                    delete_id = Some(ev.id);
                                                }
                                                if super::nsm::button(ui, ("cal_ag_edit", ev.id), Some(IconKind::Pen), "Edit", super::nsm::ButtonVariant::Secondary, 24.0).clicked() {
                                                    edit_ev = Some(ev.clone());
                                                }
                                            });
                                        });
                                    });
                                ui.add_space(4.0);
                            }
                        });
                        if let Some(did) = delete_id {
                            st.events.retain(|e| e.id != did);
                            dirty_save = true;
                        }
                        if let Some(ev) = edit_ev {
                            st.editing_id = Some(ev.id);
                            st.draft_end_date = ev.end_date.clone().unwrap_or_default();
                            st.draft = ev;
                            st.editor_open = true;
                        }
                    }
                }
                });
            });
    });

    // Event Create/Edit Modal
    if st.editor_open {
        let mut close_modal = false;
        super::surfaces::paint_modal_backdrop_blur(ui.ctx(), egui::Id::new("kb_calendar_event_modal"), super::theme::is_dark());
        let modal = egui::Modal::new(egui::Id::new("kb_calendar_event_modal"))
            .frame(egui::Frame::NONE)
            .show(ui.ctx(), |ui| {
                super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, Margin::same(16), |ui| {
                    ui.set_width(360.0);
                    ui.label(
                        RichText::new(if st.editing_id.is_some() { "Edit Event" } else { "New Calendar Event" })
                            .size(16.0)
                            .family(semibold_family())
                            .color(text_primary()),
                    );
                    ui.add_space(8.0);
                    ui.add(egui::TextEdit::singleline(&mut st.draft.title).hint_text("Event title").desired_width(f32::INFINITY));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Date").size(12.0).color(text_secondary()));
                        ui.add(egui::TextEdit::singleline(&mut st.draft.date).desired_width(104.0));
                        ui.checkbox(&mut st.draft.all_day, "All-day");
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("End").size(12.0).color(text_secondary()));
                        ui.add(
                            egui::TextEdit::singleline(&mut st.draft_end_date)
                                .hint_text("Optional YYYY-MM-DD")
                                .desired_width(136.0),
                        );
                        egui::ComboBox::from_id_salt("cal_repeat_combo")
                            .selected_text(st.draft.recurrence.label())
                            .width(128.0)
                            .show_ui(ui, |ui| {
                                for r in RecurrenceRule::ALL {
                                    ui.selectable_value(&mut st.draft.recurrence, r, r.label());
                                }
                            });
                    });
                    if !st.draft.all_day {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Start").size(12.0).color(text_secondary()));
                            ui.add(egui::TextEdit::singleline(&mut st.draft.start_hhmm).desired_width(64.0));
                            ui.label(RichText::new("End").size(12.0).color(text_secondary()));
                            ui.add(egui::TextEdit::singleline(&mut st.draft.end_hhmm).desired_width(64.0));
                        });
                    }
                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::singleline(&mut st.draft.location).hint_text("Location (optional)").desired_width(f32::INFINITY));
                    ui.add_space(6.0);
                    ui.add(egui::TextEdit::multiline(&mut st.draft.notes).hint_text("Notes…").desired_rows(2).desired_width(f32::INFINITY));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Color").size(12.0).color(text_secondary()));
                        for c in EventColor::ALL {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 7.0, c.color());
                            if st.draft.color == c {
                                ui.painter().circle_stroke(r.center(), 9.0, Stroke::new(1.5_f32, text_primary()));
                            }
                            if resp.on_hover_text(c.label()).clicked() {
                                st.draft.color = c;
                            }
                        }
                    });
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let start_parsed = NaiveDate::parse_from_str(st.draft.date.trim(), "%Y-%m-%d").ok();
                            let ed_trimmed = st.draft_end_date.trim();
                            let end_valid = ed_trimmed.is_empty()
                                || NaiveDate::parse_from_str(ed_trimmed, "%Y-%m-%d")
                                    .ok()
                                    .zip(start_parsed)
                                    .is_some_and(|(end, start)| end >= start);
                            let can_save = !st.draft.title.trim().is_empty()
                                && start_parsed.is_some()
                                && end_valid
                                && (st.draft.all_day
                                    || (NaiveTime::parse_from_str(st.draft.start_hhmm.trim(), "%H:%M").is_ok()
                                        && NaiveTime::parse_from_str(st.draft.end_hhmm.trim(), "%H:%M").is_ok()));
                            if ui.add_enabled(can_save, egui::Button::new(RichText::new("Save").color(Color32::WHITE)).fill(accent_color()).corner_radius(CornerRadius::same(8))).clicked() {
                                let mut saved = st.draft.clone();
                                saved.title = saved.title.trim().to_owned();
                                saved.date = saved.date.trim().to_owned();
                                let ed = st.draft_end_date.trim();
                                saved.end_date = if !ed.is_empty() && NaiveDate::parse_from_str(ed, "%Y-%m-%d").is_ok() {
                                    Some(ed.to_owned())
                                } else {
                                    None
                                };
                                if let Some(eid) = st.editing_id {
                                    if let Some(slot) = st.events.iter_mut().find(|e| e.id == eid) {
                                        *slot = saved;
                                    }
                                } else {
                                    saved.id = Uuid::new_v4();
                                    st.events.push(saved);
                                }
                                dirty_save = true;
                                close_modal = true;
                            }
                            if super::nsm::button(ui, "cal_modal_cancel", None, "Cancel", super::nsm::ButtonVariant::Ghost, 28.0).clicked() {
                                close_modal = true;
                            }
                        });
                    });
                });
            });
        if close_modal || modal.should_close() {
            st.editor_open = false;
        }
    }

    if dirty_save {
        st.sync_parsed();
        save_events(&st.events);
    }
    drop(st);

    if trigger_import {
        import_ics_via_dialog(ui.ctx(), app);
    }
    if trigger_export {
        export_ics_via_dialog(ui.ctx(), app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ics_roundtrip_preserves_timed_and_all_day_events() {
        let ev1 = CalendarEvent {
            id: Uuid::new_v4(),
            title: "Algorithms Lecture, Room 4B".into(),
            date: "2026-12-08".into(),
            start_hhmm: "10:30".into(),
            end_hhmm: "12:00".into(),
            all_day: false,
            location: "ETH HG E7".into(),
            notes: "Bring notes\nChapter 3".into(),
            color: EventColor::Blue,
            end_date: None,
            recurrence: RecurrenceRule::None,
        };
        let ev2 = CalendarEvent {
            id: Uuid::new_v4(),
            title: "Exam Prep Day".into(),
            date: "2026-12-12".into(),
            all_day: true,
            ..Default::default()
        };
        let ics = export_events_to_ics(&[ev1.clone(), ev2.clone()]);
        let parsed = parse_ics_events(&ics);
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].title, ev1.title);
        assert_eq!(parsed[0].date, "2026-12-08");
        assert_eq!(parsed[0].start_hhmm, "10:30");
        assert_eq!(parsed[0].end_hhmm, "12:00");
        assert_eq!(parsed[0].location, "ETH HG E7");
        assert_eq!(parsed[0].notes, "Bring notes\nChapter 3");
        assert!(!parsed[0].all_day);
        assert_eq!(parsed[1].title, "Exam Prep Day");
        assert!(parsed[1].all_day);
    }

    #[test]
    fn parsed_event_span_handles_multiday_recurrence_and_ics_roundtrip() {
        let ev = CalendarEvent {
            id: Uuid::new_v4(),
            title: "Chemistry Lab".into(),
            date: "2026-12-08".into(),
            start_hhmm: "14:00".into(),
            end_hhmm: "16:00".into(),
            all_day: false,
            location: "KZU".into(),
            notes: "Titration".into(),
            color: EventColor::Green,
            end_date: Some("2026-12-10".into()),
            recurrence: RecurrenceRule::Weekly,
        };
        let span = ParsedEventSpan::from_event(&ev);
        assert!(span.occurs_on(NaiveDate::from_ymd_opt(2026, 12, 8).unwrap()));
        assert!(span.occurs_on(NaiveDate::from_ymd_opt(2026, 12, 9).unwrap()));
        assert!(span.occurs_on(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap()));
        assert!(!span.occurs_on(NaiveDate::from_ymd_opt(2026, 12, 11).unwrap()));
        assert!(span.occurs_on(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()));
        assert!(event_matches_filter(&ev, "chem", Some(EventColor::Green)));
        assert!(!event_matches_filter(&ev, "chem", Some(EventColor::Blue)));

        let ics = export_events_to_ics(&[ev.clone()]);
        let back = parse_ics_events(&ics);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].end_date.as_deref(), Some("2026-12-10"));
        assert_eq!(back[0].recurrence, RecurrenceRule::Weekly);
    }
}
