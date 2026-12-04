//! The second wave of paper: planners, trackers, journals, whiteboard frameworks, graph and
//! handwriting-practice sheets. Every sheet is plain lines, rectangles, dots and labels, so it
//! exports to PDF and SVG exactly as it looks on screen.

use super::super::document::PaperTemplate as T;
use super::G;

fn margin(g: &G) -> f32 {
    (g.w * 0.06).clamp(4.0, 14.0)
}

fn top(g: &G) -> f32 {
    (g.h * 0.10).clamp(8.0, 20.0)
}

/// Title text above a heavy rule.
fn title(g: &mut G, s: &str) -> (f32, f32) {
    let (m, t) = (margin(g), top(g));
    g.text((m, (t - 3.0).max(3.5)), s, 3.4);
    let w = g.w;
    g.hline(t, m, w - m, true);
    (m, t)
}

fn circle(g: &mut G, c: (f32, f32), r: f32, heavy: bool) {
    ellipse(g, c, r, r, heavy);
}

fn ellipse(g: &mut G, c: (f32, f32), rx: f32, ry: f32, heavy: bool) {
    let n = 56;
    let mut prev = (c.0 + rx, c.1);
    for i in 1..=n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        let p = (c.0 + rx * a.cos(), c.1 + ry * a.sin());
        g.line(prev, p, heavy);
        prev = p;
    }
}

fn checkbox(g: &mut G, x: f32, y: f32, s: f32) {
    g.rect((x, y), (x + s, y + s), false);
}

/// A table: heavy outline and column rules, light row rules, optional header labels.
fn table(g: &mut G, p0: (f32, f32), p1: (f32, f32), cols: &[f32], rows: usize, header: &[&str]) {
    let ((x0, y0), (x1, y1)) = (p0, p1);
    g.rect((x0, y0), (x1, y1), true);
    let width = x1 - x0;
    let total: f32 = cols.iter().sum();
    let mut x = x0;
    for (i, c) in cols.iter().enumerate() {
        if i > 0 {
            g.vline(x, y0, y1, true);
        }
        if let Some(h) = header.get(i) {
            g.text((x + 1.5, y0 + 3.2), h, 2.6);
        }
        x += width * c / total;
    }
    let rh = (y1 - y0) / rows as f32;
    for r in 1..rows {
        let y = y0 + rh * r as f32;
        g.hline(y, x0, x1, r == 1 && !header.is_empty());
    }
}

/// `cols` x `rows` equal cells.
fn grid(g: &mut G, x0: f32, y0: f32, x1: f32, y1: f32, cols: usize, rows: usize) {
    g.rect((x0, y0), (x1, y1), true);
    for c in 1..cols {
        let x = x0 + (x1 - x0) * c as f32 / cols as f32;
        g.vline(x, y0, y1, false);
    }
    for r in 1..rows {
        let y = y0 + (y1 - y0) * r as f32 / rows as f32;
        g.hline(y, x0, x1, false);
    }
}

fn month_grid(g: &mut G, x0: f32, y0: f32, x1: f32, y1: f32, days: &[&str], label_size: f32) {
    let cw = (x1 - x0) / 7.0;
    for (i, d) in days.iter().enumerate() {
        g.text((x0 + cw * i as f32 + 1.0, y0 + 2.6), d, label_size);
    }
    grid(g, x0, y0 + 5.5, x1, y1, 7, 6);
}

const MON: [&str; 7] = ["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"];
const SUN: [&str; 7] = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"];

fn week(g: &mut G, days: &[&str; 7]) {
    let (m, t) = title(g, "WEEKLY PLANNER");
    let (w, h) = (g.w, g.h);
    let col_h = (h - m - t - 4.0) * 0.82;
    let half = (w - 2.0 * m) / 2.0;
    for (i, d) in days.iter().enumerate() {
        let (cx, cy) = (m + half * (i % 2) as f32, t + 4.0 + (col_h / 4.0) * (i / 2) as f32);
        let ch = col_h / 4.0;
        g.rect((cx, cy), (cx + half, cy + ch), false);
        g.text((cx + 1.5, cy + 3.2), d, 2.8);
        g.rules(cy + 9.0, cy + ch - 1.0, 7.0, cx + 1.5, cx + half - 1.5);
    }
    // The eighth cell: notes.
    let (cx, cy) = (m + half, t + 4.0 + (col_h / 4.0) * 3.0);
    g.text((cx + 1.5, cy + 3.2), "NOTES", 2.8);
    let ny = t + 4.0 + col_h + 3.0;
    g.text((m, ny + 1.0), "WEEK GOALS", 2.8);
    g.rules(ny + 7.0, h - m, 7.5, m, w - m);
}

pub fn build(t: T, g: &mut G) {
    let (w, h) = (g.w, g.h);
    let m = margin(g);
    let tp = top(g);
    match t {
        // ---- planners -------------------------------------------------------------------------
        T::DailyPlanner => {
            title(g, "DAILY PLANNER");
            g.text((w - m - 34.0, (tp - 3.0).max(3.5)), "DATE ________", 2.6);
            let split = m + (w - 2.0 * m) * 0.56;
            g.vline(split, tp, h - m, true);
            g.text((m, tp + 4.0), "SCHEDULE", 2.8);
            let mut y = tp + 9.0;
            let mut hr = 6;
            while y < h - m - 2.0 {
                g.hline(y, m, split, false);
                g.text((m + 1.0, y + 3.2), &format!("{hr:02}:00"), 2.4);
                y += 8.0;
                hr += 1;
            }
            g.text((split + 3.0, tp + 4.0), "TOP 3", 2.8);
            for i in 0..3 {
                let yy = tp + 10.0 + 9.0 * i as f32;
                checkbox(g, split + 3.0, yy - 3.6, 3.6);
                g.hline(yy, split + 8.0, w - m, false);
            }
            let ty = tp + 42.0;
            g.hline(ty, split, w - m, true);
            g.text((split + 3.0, ty + 4.0), "TO DO", 2.8);
            let mut yy = ty + 11.0;
            while yy < h * 0.74 {
                checkbox(g, split + 3.0, yy - 3.6, 3.6);
                g.hline(yy, split + 8.0, w - m, false);
                yy += 8.0;
            }
            let ny = h * 0.76;
            g.hline(ny, split, w - m, true);
            g.text((split + 3.0, ny + 4.0), "NOTES", 2.8);
            g.rules(ny + 11.0, h - m, 8.0, split + 3.0, w - m);
        }
        T::WeeklyPlannerMon => week(g, &MON),
        T::WeeklyPlannerSun => week(g, &SUN),
        T::MonthlyPlannerSun => {
            title(g, "MONTH ____________  YEAR ______");
            month_grid(g, m, tp + 4.0, w - m, h - m - 22.0, &SUN, 2.6);
            g.text((m, h - m - 18.0), "NOTES", 2.8);
            g.rules(h - m - 11.0, h - m, 7.0, m, w - m);
        }
        T::AllInOnePlanner => {
            title(g, "ALL-IN-ONE PLANNER");
            let mid = tp + (h - tp - m) * 0.46;
            month_grid(g, m, tp + 4.0, w - m, mid, &MON, 2.2);
            let half = (w - 2.0 * m) * 0.5;
            g.text((m, mid + 5.0), "THIS WEEK", 2.8);
            for i in 0..7 {
                g.hline(mid + 11.0 + 8.0 * i as f32, m, m + half - 3.0, false);
            }
            g.vline(m + half, mid + 2.0, h - m, true);
            g.text((m + half + 3.0, mid + 5.0), "TO DO", 2.8);
            let mut y = mid + 11.0;
            while y < h - m - 12.0 {
                checkbox(g, m + half + 3.0, y - 3.6, 3.6);
                g.hline(y, m + half + 8.0, w - m, false);
                y += 8.0;
            }
            g.text((m, h - m - 22.0), "NOTES", 2.8);
            g.rules(h - m - 14.0, h - m, 7.0, m, m + half - 3.0);
        }
        T::YearOverview => {
            title(g, "YEAR ______");
            let (cw, ch) = ((w - 2.0 * m) / 3.0, (h - tp - m) / 4.0);
            let names = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];
            for (i, n) in names.iter().enumerate() {
                let (x, y) = (m + cw * (i % 3) as f32, tp + 2.0 + ch * (i / 3) as f32);
                g.text((x + 2.0, y + 3.0), n, 2.8);
                grid(g, x + 1.5, y + 6.0, x + cw - 1.5, y + ch - 2.0, 7, 6);
            }
        }
        T::AdhdFocus => {
            title(g, "DAILY FOCUS");
            let hw = (w - 2.0 * m) / 2.0;
            g.text((m, tp + 5.0), "BRAIN DUMP", 2.8);
            g.rect((m, tp + 8.0), (m + hw - 2.0, tp + 8.0 + (h - tp) * 0.34), false);
            g.text((m + hw + 2.0, tp + 5.0), "TOP 3 (ONLY 3!)", 2.8);
            for i in 0..3 {
                let y = tp + 15.0 + 11.0 * i as f32;
                checkbox(g, m + hw + 2.0, y - 4.0, 4.5);
                g.hline(y, m + hw + 9.0, w - m, false);
            }
            let by = tp + 8.0 + (h - tp) * 0.34 + 6.0;
            g.text((m, by), "TIME BLOCKS", 2.8);
            for i in 0..4 {
                let y = by + 4.0 + 18.0 * i as f32;
                g.rect((m, y), (m + hw - 2.0, y + 16.0), false);
                g.text((m + 1.5, y + 3.0), &format!("BLOCK {}  __:__", i + 1), 2.4);
            }
            g.text((m + hw + 2.0, by), "BREAKS / WATER / MEDS", 2.8);
            for i in 0..6 {
                checkbox(g, m + hw + 2.0 + 9.0 * i as f32, by + 4.0, 5.0);
            }
            g.text((m + hw + 2.0, by + 20.0), "WINS TODAY", 2.8);
            g.rules(by + 28.0, h - m, 8.0, m + hw + 2.0, w - m);
        }
        T::StudyPlanner => {
            title(g, "STUDY PLANNER");
            table(g, (m, tp + 4.0), (w - m, h - m), &[3.0, 4.0, 2.0, 1.0], 22, &["SUBJECT", "TOPIC / TASK", "DUE", "DONE"]);
        }
        T::ExamPrep => {
            title(g, "EXAM PREP");
            g.text((m, tp + 6.0), "EXAM ____________  DATE ________  DAYS LEFT ____", 2.6);
            g.text((m, tp + 16.0), "TOPICS", 2.8);
            let mut y = tp + 22.0;
            while y < h * 0.52 {
                checkbox(g, m, y - 3.6, 3.6);
                g.hline(y, m + 6.0, w - m, false);
                y += 7.5;
            }
            table(g, (m, h * 0.55), (w - m, h - m), &[1.0, 3.0, 3.0], 9, &["DAY", "REVISE", "PRACTICE"]);
        }
        T::DissertationPlanner => {
            title(g, "DISSERTATION MILESTONES");
            table(g, (m, tp + 4.0), (w - m, h * 0.62), &[3.0, 1.6, 1.6, 1.4], 10, &["CHAPTER / TASK", "START", "DEADLINE", "STATUS"]);
            g.text((m, h * 0.62 + 6.0), "WORD COUNT TRACKER", 2.8);
            grid(g, m, h * 0.62 + 9.0, w - m, h - m, 10, 4);
        }
        T::MealPlanner => {
            title(g, "MEAL PLANNER");
            table(g, (m, tp + 4.0), (w - m, h - m - 24.0), &[1.2, 2.0, 2.0, 2.0, 1.6], 8, &["", "BREAKFAST", "LUNCH", "DINNER", "SNACK"]);
            for (i, d) in MON.iter().enumerate() {
                let rh = (h - m - 24.0 - tp - 4.0) / 8.0;
                g.text((m + 1.5, tp + 4.0 + rh * (i as f32 + 1.0) + rh * 0.5), d, 2.4);
            }
            g.text((m, h - m - 19.0), "SHOPPING NOTES", 2.8);
            g.rules(h - m - 11.0, h - m, 7.0, m, w - m);
        }
        T::GroceryList => {
            title(g, "GROCERY LIST");
            let hw = (w - 2.0 * m) / 2.0;
            for col in 0..2 {
                let x = m + hw * col as f32;
                let mut y = tp + 9.0;
                while y < h - m {
                    checkbox(g, x + 1.0, y - 3.6, 3.6);
                    g.hline(y, x + 6.0, x + hw - 3.0, false);
                    y += 8.0;
                }
            }
            g.vline(m + hw, tp, h - m, true);
        }
        T::BudgetPlanner => {
            title(g, "MONTHLY BUDGET");
            let hw = (w - 2.0 * m) * 0.5;
            table(g, (m, tp + 4.0), (m + hw - 2.0, h * 0.55), &[3.0, 1.5], 9, &["INCOME", "AMOUNT"]);
            table(g, (m + hw + 2.0, tp + 4.0), (w - m, h * 0.55), &[3.0, 1.5, 1.5], 9, &["SAVINGS GOAL", "GOAL", "SAVED"]);
            table(g, (m, h * 0.58), (w - m, h - m), &[3.0, 1.5, 1.5, 1.5], 12, &["EXPENSE", "BUDGET", "ACTUAL", "DIFF"]);
        }
        T::ExpenseTracker => {
            title(g, "EXPENSE TRACKER");
            table(g, (m, tp + 4.0), (w - m, h - m), &[1.4, 1.4, 3.2, 1.4], 26, &["DATE", "CATEGORY", "DESCRIPTION", "AMOUNT"]);
        }
        T::BillTracker => {
            title(g, "BILL TRACKER");
            table(g, (m, tp + 4.0), (w - m, h - m), &[3.0, 1.4, 1.4, 1.0], 20, &["BILL", "DUE", "AMOUNT", "PAID"]);
        }
        T::WorkoutLog => {
            title(g, "WORKOUT LOG");
            g.text((m, tp + 6.0), "DATE ________  FOCUS ____________", 2.6);
            table(g, (m, tp + 10.0), (w - m, h - m), &[3.2, 1.0, 1.0, 1.0, 1.0, 1.0], 16, &["EXERCISE", "SET 1", "SET 2", "SET 3", "SET 4", "NOTE"]);
        }
        T::TravelItinerary => {
            title(g, "TRAVEL ITINERARY");
            g.text((m, tp + 6.0), "DESTINATION ____________  DATES ____________", 2.6);
            table(g, (m, tp + 10.0), (w - m, h * 0.66), &[1.0, 2.0, 2.0, 2.0], 8, &["DAY", "MORNING", "AFTERNOON", "EVENING"]);
            g.text((m, h * 0.66 + 6.0), "PACKING LIST", 2.8);
            let hw = (w - 2.0 * m) / 2.0;
            for col in 0..2 {
                let mut y = h * 0.66 + 12.0;
                while y < h - m {
                    checkbox(g, m + hw * col as f32, y - 3.6, 3.6);
                    g.hline(y, m + hw * col as f32 + 5.0, m + hw * (col as f32 + 1.0) - 3.0, false);
                    y += 7.0;
                }
            }
        }
        T::BakingLog => {
            title(g, "BAKING LOG");
            g.text((m, tp + 6.0), "RECIPE ____________  OVEN ____ C  TIME ____", 2.6);
            let hw = (w - 2.0 * m) * 0.4;
            g.text((m, tp + 14.0), "INGREDIENTS", 2.8);
            g.rules(tp + 20.0, h * 0.7, 7.0, m, m + hw);
            g.vline(m + hw + 3.0, tp + 10.0, h * 0.7, true);
            g.text((m + hw + 6.0, tp + 14.0), "STEPS", 2.8);
            g.rules(tp + 20.0, h * 0.7, 7.0, m + hw + 6.0, w - m);
            g.text((m, h * 0.7 + 6.0), "RESULT / RATING / CHANGES", 2.8);
            g.rules(h * 0.7 + 13.0, h - m, 7.5, m, w - m);
        }
        // ---- trackers & journals --------------------------------------------------------------
        T::MoodTracker => {
            title(g, "MOOD TRACKER");
            let moods = ["GREAT", "GOOD", "OK", "LOW", "BAD"];
            let (x0, x1) = (m + 12.0, w - m);
            let cw = (x1 - x0) / 31.0;
            let rh = (h - tp - m - 10.0) / 5.0;
            for (i, md) in moods.iter().enumerate() {
                g.text((m, tp + 8.0 + rh * i as f32 + rh * 0.5), md, 2.2);
            }
            for d in 1..=31 {
                g.text((x0 + cw * (d as f32 - 1.0) + 0.3, tp + 4.0), &d.to_string(), 1.8);
            }
            grid(g, x0, tp + 7.0, x1, tp + 7.0 + rh * 5.0, 31, 5);
            g.text((m, tp + 7.0 + rh * 5.0 + 6.0), "NOTES", 2.8);
            g.rules(tp + 7.0 + rh * 5.0 + 12.0, h - m, 7.0, m, w - m);
        }
        T::FoodDiary => {
            title(g, "FOOD DIARY");
            g.text((m, tp + 6.0), "DATE ________   WATER  o o o o o o o o", 2.6);
            table(g, (m, tp + 10.0), (w - m, h - m - 20.0), &[1.2, 3.0, 1.2, 1.6], 9, &["MEAL", "WHAT I ATE", "TIME", "FEELING"]);
            g.text((m, h - m - 15.0), "NOTES", 2.8);
            g.rules(h - m - 8.0, h - m, 7.0, m, w - m);
        }
        T::SleepTracker => {
            title(g, "SLEEP TRACKER");
            let (x0, x1) = (m + 10.0, w - m);
            grid(g, x0, tp + 6.0, x1, h - m - 12.0, 24, 31);
            for hr in (0..24).step_by(3) {
                g.text((x0 + (x1 - x0) * hr as f32 / 24.0, tp + 3.5), &format!("{hr}"), 2.2);
            }
            for d in 1..=31 {
                g.text((m, tp + 6.0 + (h - m - 12.0 - tp - 6.0) * (d as f32 - 0.5) / 31.0), &d.to_string(), 1.9);
            }
            g.text((m, h - m - 5.0), "AVERAGE ______ HRS", 2.6);
        }
        T::DreamJournal => {
            title(g, "DREAM JOURNAL");
            g.text((m, tp + 6.0), "DATE ________   MOOD ________   LUCID  [ ]", 2.6);
            g.rules(tp + 14.0, h * 0.72, 8.0, m, w - m);
            g.text((m, h * 0.72 + 6.0), "SYMBOLS / PEOPLE / PLACES", 2.8);
            g.rect((m, h * 0.72 + 9.0), (w - m, h - m), false);
        }
        T::GratitudeJournal => {
            title(g, "GRATITUDE");
            g.text((m, tp + 6.0), "TODAY I AM GRATEFUL FOR", 2.8);
            for i in 0..3 {
                let y = tp + 16.0 + 14.0 * i as f32;
                g.text((m, y - 1.0), &format!("{}.", i + 1), 3.0);
                g.hline(y, m + 6.0, w - m, false);
            }
            g.text((m, tp + 62.0), "HIGHLIGHT OF THE DAY", 2.8);
            g.rules(tp + 70.0, tp + 94.0, 8.0, m, w - m);
            g.text((m, tp + 106.0), "AFFIRMATION", 2.8);
            g.rect((m, tp + 109.0), (w - m, tp + 135.0), false);
        }
        T::ReadingLog => {
            title(g, "READING LOG");
            table(g, (m, tp + 4.0), (w - m, h - m), &[3.0, 2.2, 1.0, 1.4, 1.0], 20, &["TITLE", "AUTHOR", "PAGES", "FINISHED", "RATING"]);
        }
        T::GoalSetting => {
            title(g, "GOAL SETTING");
            g.text((m, tp + 6.0), "MY GOAL", 2.8);
            g.rect((m, tp + 8.0), (w - m, tp + 26.0), true);
            g.text((m, tp + 33.0), "WHY IT MATTERS", 2.8);
            g.rules(tp + 40.0, tp + 56.0, 8.0, m, w - m);
            g.text((m, tp + 63.0), "STEPS", 2.8);
            let mut y = tp + 70.0;
            while y < h * 0.8 {
                checkbox(g, m, y - 3.6, 3.6);
                g.hline(y, m + 6.0, w - m - 40.0, false);
                g.hline(y, w - m - 36.0, w - m, false);
                y += 8.0;
            }
            g.text((w - m - 36.0, tp + 63.0), "DEADLINE", 2.4);
            g.text((m, h * 0.8 + 6.0), "HOW I WILL CELEBRATE", 2.8);
            g.rules(h * 0.8 + 13.0, h - m, 8.0, m, w - m);
        }
        // ---- whiteboard frameworks ------------------------------------------------------------
        T::Fishbone => {
            let (cy, x0, x1) = (h * 0.5, m, w - m - 28.0);
            g.line((x0, cy), (x1, cy), true);
            ellipse(g, (x1 + 14.0, cy), 14.0, 10.0, true);
            g.text((x1 + 6.0, cy), "PROBLEM", 2.6);
            for i in 0..3 {
                let x = x0 + 30.0 + (x1 - x0 - 50.0) * i as f32 / 3.0;
                g.line((x, cy - h * 0.3), (x + 22.0, cy), true);
                g.line((x, cy + h * 0.3), (x + 22.0, cy), true);
                g.text((x - 8.0, cy - h * 0.3 - 3.0), &format!("CAUSE {}", i * 2 + 1), 2.4);
                g.text((x - 8.0, cy + h * 0.3 + 3.0), &format!("CAUSE {}", i * 2 + 2), 2.4);
            }
        }
        T::VennDiagram => {
            let (cx, cy, r) = (w * 0.5, h * 0.5, (w.min(h) * 0.26).max(10.0));
            circle(g, (cx - r * 0.55, cy - r * 0.4), r, true);
            circle(g, (cx + r * 0.55, cy - r * 0.4), r, true);
            circle(g, (cx, cy + r * 0.55), r, true);
            g.text((cx - r * 1.3, cy - r * 1.5), "A", 4.0);
            g.text((cx + r * 1.1, cy - r * 1.5), "B", 4.0);
            g.text((cx - 1.5, cy + r * 1.7), "C", 4.0);
        }
        T::SipocMap => {
            title(g, "SIPOC");
            let names = ["SUPPLIERS", "INPUTS", "PROCESS", "OUTPUTS", "CUSTOMERS"];
            let cw = (w - 2.0 * m) / 5.0;
            for (i, n) in names.iter().enumerate() {
                let x = m + cw * i as f32;
                g.rect((x, tp + 4.0), (x + cw, h - m), true);
                g.text((x + 1.5, tp + 8.0), n, 2.3);
                g.hline(tp + 12.0, x, x + cw, true);
            }
        }
        T::MarketingFunnel => {
            title(g, "MARKETING FUNNEL");
            let names = ["AWARENESS", "INTEREST", "DESIRE", "ACTION", "LOYALTY"];
            let (top_y, bot_y) = (tp + 6.0, h - m);
            let step = (bot_y - top_y) / 5.0;
            for (i, n) in names.iter().enumerate() {
                let (y0, y1) = (top_y + step * i as f32, top_y + step * (i as f32 + 1.0));
                let inset = |y: f32| (w - 2.0 * m) * 0.5 * 0.7 * (y - top_y) / (bot_y - top_y);
                g.line((m + inset(y0), y0), (w - m - inset(y0), y0), true);
                g.line((m + inset(y0), y0), (m + inset(y1), y1), true);
                g.line((w - m - inset(y0), y0), (w - m - inset(y1), y1), true);
                g.text((w * 0.5 - 8.0, y0 + step * 0.4), n, 2.6);
            }
            g.hline(bot_y, m + inset_last(w, m), w - m - inset_last(w, m), true);
        }
        T::Retrospective => {
            title(g, "RETROSPECTIVE");
            let names = ["START", "STOP", "CONTINUE", "KUDOS"];
            let cw = (w - 2.0 * m) / 4.0;
            for (i, n) in names.iter().enumerate() {
                let x = m + cw * i as f32;
                g.rect((x, tp + 4.0), (x + cw, h - m), true);
                g.text((x + 2.0, tp + 9.0), n, 3.0);
                g.hline(tp + 13.0, x, x + cw, true);
            }
        }
        T::RoadmapTimeline => {
            title(g, "ROADMAP");
            let lane = ["PRODUCT", "DESIGN", "ENGINEERING", "MARKETING", "OPERATIONS"];
            let lw = 24.0;
            let qw = (w - 2.0 * m - lw) / 4.0;
            for q in 0..4 {
                g.text((m + lw + qw * q as f32 + 2.0, tp + 6.5), &format!("Q{}", q + 1), 2.8);
            }
            let rh = (h - m - tp - 10.0) / 5.0;
            table(g, (m, tp + 9.0), (w - m, h - m), &[lw, qw, qw, qw, qw], 5, &[]);
            for (i, l) in lane.iter().enumerate() {
                g.text((m + 1.5, tp + 9.0 + rh * i as f32 + rh * 0.5), l, 2.2);
            }
        }
        T::OkrBoard => {
            title(g, "OKR BOARD");
            g.text((m, tp + 7.0), "OBJECTIVE", 2.8);
            g.rect((m, tp + 9.0), (w - m, tp + 27.0), true);
            for i in 0..3 {
                let y = tp + 32.0 + (h - tp - m - 34.0) / 3.0 * i as f32;
                let bh = (h - tp - m - 34.0) / 3.0 - 3.0;
                g.text((m, y + 1.0), &format!("KEY RESULT {}", i + 1), 2.6);
                g.rect((m, y + 3.0), (w - m, y + 3.0 + bh), false);
                g.text((m + 2.0, y + 3.0 + bh - 4.0), "PROGRESS 0% [          ] 100%", 2.2);
            }
        }
        T::EisenhowerMatrix => {
            title(g, "PRIORITY MATRIX");
            let (x0, y0, x1, y1) = (m + 6.0, tp + 8.0, w - m, h - m - 6.0);
            let (mx, my) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
            g.rect((x0, y0), (x1, y1), true);
            g.vline(mx, y0, y1, true);
            g.hline(my, x0, x1, true);
            g.text((x0 + 3.0, y0 + 4.0), "DO FIRST", 3.0);
            g.text((mx + 3.0, y0 + 4.0), "SCHEDULE", 3.0);
            g.text((x0 + 3.0, my + 4.0), "DELEGATE", 3.0);
            g.text((mx + 3.0, my + 4.0), "ELIMINATE", 3.0);
            g.text((x0 + 12.0, y0 - 2.5), "URGENT", 2.2);
            g.text((mx + 10.0, y0 - 2.5), "NOT URGENT", 2.2);
        }
        T::BusinessModelCanvas => {
            title(g, "BUSINESS MODEL CANVAS");
            let (x0, y0, x1, y1) = (m, tp + 4.0, w - m, h - m);
            let cw = (x1 - x0) / 5.0;
            let rh = (y1 - y0) * 0.7 / 2.0;
            let cells: [(&str, usize, f32, usize, f32); 7] = [
                ("KEY PARTNERS", 0, 0.0, 2, 2.0),
                ("KEY ACTIVITIES", 1, 0.0, 1, 1.0),
                ("KEY RESOURCES", 1, 1.0, 1, 1.0),
                ("VALUE PROPOSITIONS", 2, 0.0, 2, 1.0),
                ("CUSTOMER RELATIONS", 3, 0.0, 1, 1.0),
                ("CHANNELS", 3, 1.0, 1, 1.0),
                ("CUSTOMER SEGMENTS", 4, 0.0, 2, 2.0),
            ];
            for (name, col, row, _span, rows) in cells {
                let _ = _span;
                let x = x0 + cw * col as f32;
                let y = y0 + rh * row;
                let hh = rh * rows;
                g.rect((x, y), (x + cw, y + hh), true);
                g.text((x + 1.5, y + 3.0), name, 2.0);
            }
            let by = y0 + rh * 2.0;
            g.rect((x0, by), (x0 + (x1 - x0) / 2.0, y1), true);
            g.text((x0 + 1.5, by + 3.0), "COST STRUCTURE", 2.0);
            g.rect((x0 + (x1 - x0) / 2.0, by), (x1, y1), true);
            g.text((x0 + (x1 - x0) / 2.0 + 1.5, by + 3.0), "REVENUE STREAMS", 2.0);
        }
        T::MindMapStarter => {
            let (cx, cy) = (w * 0.5, h * 0.5);
            ellipse(g, (cx, cy), 24.0, 14.0, true);
            g.text((cx - 9.0, cy), "MAIN IDEA", 2.8);
            for i in 0..6 {
                let a = std::f32::consts::TAU * i as f32 / 6.0 + 0.5;
                let (px, py) = (cx + 62.0 * a.cos(), cy + 62.0 * a.sin());
                g.line((cx + 24.0 * a.cos(), cy + 14.0 * a.sin()), (px - 12.0 * a.cos(), py - 7.0 * a.sin()), false);
                ellipse(g, (px, py), 13.0, 8.0, false);
            }
        }
        T::FlowchartStarter => {
            g.dots(5.0);
            // A legend of the usual shapes, drawn in outline at the top.
            let y = tp * 0.7;
            ellipse(g, (m + 12.0, y), 10.0, 4.5, true);
            g.text((m + 5.0, y), "START", 2.2);
            g.rect((m + 28.0, y - 4.5), (m + 50.0, y + 4.5), true);
            g.text((m + 31.0, y), "PROCESS", 2.2);
            let dx = m + 70.0;
            g.line((dx - 12.0, y), (dx, y - 6.0), true);
            g.line((dx, y - 6.0), (dx + 12.0, y), true);
            g.line((dx + 12.0, y), (dx, y + 6.0), true);
            g.line((dx, y + 6.0), (dx - 12.0, y), true);
            g.text((dx - 6.0, y), "DECISION", 2.0);
            g.line((m + 94.0, y + 4.5), (m + 98.0, y - 4.5), true);
            g.line((m + 98.0, y - 4.5), (m + 118.0, y - 4.5), true);
            g.line((m + 118.0, y - 4.5), (m + 114.0, y + 4.5), true);
            g.line((m + 114.0, y + 4.5), (m + 94.0, y + 4.5), true);
            g.text((m + 99.0, y), "DATA", 2.2);
            g.hline(tp, m, w - m, true);
        }
        T::GanttChart => {
            title(g, "GANTT CHART");
            let lw = 40.0;
            let weeks = 12;
            let cw = (w - 2.0 * m - lw) / weeks as f32;
            for wk in 0..weeks {
                g.text((m + lw + cw * wk as f32 + 0.8, tp + 6.0), &format!("W{}", wk + 1), 2.0);
            }
            table(g, (m, tp + 9.0), (w - m, h - m), &[lw, cw * weeks as f32], 16, &[]);
            let rh = (h - m - tp - 9.0) / 16.0;
            for wk in 1..weeks {
                g.vline(m + lw + cw * wk as f32, tp + 9.0, h - m, false);
            }
            let _ = rh;
        }
        T::UserJourneyMap => {
            title(g, "USER JOURNEY MAP");
            let stages = ["AWARE", "CONSIDER", "BUY", "USE", "ADVOCATE"];
            let rows = ["DOING", "THINKING", "FEELING", "PAIN POINTS", "IDEAS"];
            let lw = 22.0;
            let cw = (w - 2.0 * m - lw) / 5.0;
            for (i, s) in stages.iter().enumerate() {
                g.text((m + lw + cw * i as f32 + 1.5, tp + 6.0), s, 2.4);
            }
            let rh = (h - m - tp - 9.0) / 5.0;
            table(g, (m, tp + 9.0), (w - m, h - m), &[lw, cw, cw, cw, cw, cw], 5, &[]);
            for (i, r) in rows.iter().enumerate() {
                g.text((m + 1.5, tp + 9.0 + rh * i as f32 + rh * 0.5), r, 2.0);
            }
        }
        // ---- graphs & maths -------------------------------------------------------------------
        T::CoordinatePlane => {
            let (cx, cy) = ((w * 0.5 / 5.0).floor() * 5.0, (h * 0.5 / 5.0).floor() * 5.0);
            let mut x = cx % 5.0;
            while x < w {
                g.vline(x, 0.0, h, false);
                x += 5.0;
            }
            let mut y = cy % 5.0;
            while y < h {
                g.hline(y, 0.0, w, false);
                y += 5.0;
            }
            g.hline(cy, 2.0, w - 2.0, true);
            g.vline(cx, 2.0, h - 2.0, true);
            // arrow heads
            g.line((w - 2.0, cy), (w - 5.0, cy - 1.6), true);
            g.line((w - 2.0, cy), (w - 5.0, cy + 1.6), true);
            g.line((cx, 2.0), (cx - 1.6, 5.0), true);
            g.line((cx, 2.0), (cx + 1.6, 5.0), true);
            g.text((w - 6.0, cy + 4.0), "x", 3.0);
            g.text((cx + 2.0, 6.0), "y", 3.0);
            g.text((cx - 4.0, cy + 3.5), "0", 2.4);
            // Tick labels, only where they fit inside the page.
            let mut i = 1;
            loop {
                let (xr, xl) = (cx + 5.0 * i as f32, cx - 5.0 * i as f32);
                if xr > w - 8.0 && xl < 6.0 {
                    break;
                }
                if xr <= w - 8.0 {
                    g.text((xr - 1.0, (cy + 3.5).min(h - 2.5)), &i.to_string(), 2.0);
                }
                if xl >= 6.0 {
                    g.text((xl - 1.5, (cy + 3.5).min(h - 2.5)), &format!("-{i}"), 2.0);
                }
                i += 1;
            }
            let mut j = 1;
            loop {
                let (yu, yd) = (cy - 5.0 * j as f32, cy + 5.0 * j as f32);
                if yu < 8.0 && yd > h - 8.0 {
                    break;
                }
                if yu >= 8.0 {
                    g.text((cx + 1.2, yu), &j.to_string(), 2.0);
                }
                if yd <= h - 8.0 {
                    g.text((cx + 1.2, yd), &format!("-{j}"), 2.0);
                }
                j += 1;
            }
        }
        T::PolarGraph => {
            let (cx, cy) = (w * 0.5, h * 0.5);
            let rmax = (w.min(h) * 0.5 - m).max(10.0);
            for k in 1..=6 {
                circle(g, (cx, cy), rmax * k as f32 / 6.0, k == 6);
            }
            for d in 0..12 {
                let a = (d as f32 * 30.0).to_radians();
                g.line((cx, cy), (cx + rmax * a.cos(), cy - rmax * a.sin()), d % 3 == 0);
                g.text((cx + (rmax + 2.5) * a.cos() - 2.0, cy - (rmax + 2.5) * a.sin()), &format!("{}", d * 30), 1.8);
            }
        }
        T::NumberLine => {
            let mut y = 24.0;
            while y < h - 12.0 {
                g.hline(y, m, w - m, true);
                let mut x = m + 5.0;
                let mut n = -((w - 2.0 * m) / 10.0).floor() as i32 / 2;
                while x < w - m - 3.0 {
                    g.vline(x, y - 2.0, y + 2.0, true);
                    g.text((x - 1.2, y + 5.5), &n.to_string(), 2.0);
                    x += 10.0;
                    n += 1;
                }
                y += 32.0;
            }
        }
        // ---- handwriting & languages -----------------------------------------------------------
        T::HandwritingPractice => {
            let mut y = 22.0;
            while y < h - 20.0 {
                g.hline(y, m, w - m, true);
                g.hline(y + 6.0, m, w - m, false);
                g.hline(y + 12.0, m, w - m, true);
                y += 26.0;
            }
        }
        T::HanziGrid => {
            let s = 14.0;
            let cols = ((w - 2.0 * m) / s).floor().max(1.0) as usize;
            let rows = ((h - 2.0 * m) / s).floor().max(1.0) as usize;
            let (ox, oy) = ((w - cols as f32 * s) * 0.5, (h - rows as f32 * s) * 0.5);
            for r in 0..rows {
                for c in 0..cols {
                    let (x, y) = (ox + c as f32 * s, oy + r as f32 * s);
                    g.rect((x, y), (x + s, y + s), true);
                    g.line((x, y + s * 0.5), (x + s, y + s * 0.5), false);
                    g.line((x + s * 0.5, y), (x + s * 0.5, y + s), false);
                    g.line((x, y), (x + s, y + s), false);
                    g.line((x + s, y), (x, y + s), false);
                }
            }
        }
        T::GenkouYoushi => {
            let s = 9.0;
            let cols = ((w - 2.0 * m) / s).floor().max(1.0) as usize;
            let rows = ((h - 2.0 * m) / s).floor().max(1.0) as usize;
            let (ox, oy) = ((w - cols as f32 * s) * 0.5, (h - rows as f32 * s) * 0.5);
            grid(g, ox, oy, ox + cols as f32 * s, oy + rows as f32 * s, cols, rows);
        }
        T::CalligraphySlant => {
            let mut y = 24.0;
            while y < h - 16.0 {
                g.hline(y, m, w - m, true);
                g.hline(y + 8.0, m, w - m, false);
                g.hline(y + 16.0, m, w - m, true);
                y += 30.0;
            }
            let mut x = m;
            while x < w - m {
                if let Some((a, b)) = super::clip_segment((x, 20.0), (x - 12.0, h - 14.0), w, h) {
                    g.line(a, b, false);
                }
                x += 14.0;
            }
        }
        _ => {}
    }
}

fn inset_last(w: f32, m: f32) -> f32 {
    (w - 2.0 * m) * 0.5 * 0.7
}
