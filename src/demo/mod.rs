//! Demo mode: NoteSys plays a short story against its own real screens and records it.
//!
//! ```text
//! NOTESYS_DEMO=tools|cloud|splash  NOTESYS_DEMO_OUT=<folder>  NoteSys
//! ```
//!
//! The story is a list of beats (move the cursor to a control, click it, draw, type, ...). The real
//! app is changed by those beats (the tool really switches, the ink really lands in the notebook, the
//! note really autosaves into a folder), and a drawn cursor with a click ripple is laid over it. Every
//! frame is captured with egui's screenshot command, cropped to the story's frame, and written as a PNG
//! with its timestamp; `tools/make_demo.sh` turns the frames into a GIF or MP4 and a poster still.
//!
//! The layout checks in [`lint`] run on the live frames too: a frame with a clipped, overlapping or
//! off-line control is reported in `report.txt` and the recording exits with status 3.
//!
//! Not part of the shipped experience: nothing here runs unless `NOTESYS_DEMO` is set.

pub mod lint;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use egui::{Color32, Context, Pos2, Rect, Stroke as EStroke, Vec2};

use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample};
use crate::ui::state::{ActiveTool, NoteSysApp, RightDrawer};

/// The story named by `NOTESYS_DEMO`, if any.
pub fn story_name() -> Option<&'static str> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| std::env::var("NOTESYS_DEMO").ok().filter(|s| !s.is_empty())).as_deref()
}

pub fn enabled() -> bool {
    story_name().is_some()
}

/// The window size for demo runs (points).
pub fn window_size() -> [f32; 2] {
    let v = std::env::var("NOTESYS_DEMO_SIZE").unwrap_or_default();
    let mut it = v.split('x').filter_map(|p| p.trim().parse::<f32>().ok());
    match (it.next(), it.next()) {
        (Some(w), Some(h)) => [w, h],
        _ => [1280.0, 800.0],
    }
}

// ---- targets: where the cursor goes -------------------------------------------------------------

static TARGETS: Mutex<Vec<(String, Rect)>> = Mutex::new(Vec::new());

/// Remember where a named control is on screen. Free when demo mode is off.
pub fn target(name: &str, rect: Rect) {
    if !enabled() {
        return;
    }
    if let Ok(mut t) = TARGETS.lock() {
        match t.iter_mut().find(|(n, _)| n == name) {
            Some(e) => e.1 = rect,
            None => t.push((name.to_string(), rect)),
        }
    }
}

/// The rectangle of the control whose name is `name`, or starts with it.
pub fn find(name: &str) -> Option<Rect> {
    let t = TARGETS.lock().ok()?;
    t.iter().find(|(n, _)| n == name).or_else(|| t.iter().find(|(n, _)| n.starts_with(name))).map(|(_, r)| *r)
}

// ---- the script ---------------------------------------------------------------------------------

/// One beat. Beats run one after another; each has a duration.
#[derive(Clone, Debug)]
pub enum Act {
    Wait(f32),
    /// Glide the cursor to a named control.
    Move(&'static str, f32),
    /// Press: a ripple at the cursor.
    Click,
    Tool(ActiveTool),
    /// Draw a stroke along `path` (fractions of the page), the cursor following it.
    Draw { pen: PenTool, color: RgbaColor, width_mm: f32, path: Vec<(f32, f32)>, secs: f32 },
    /// Sweep the eraser along `path`: strokes it touches are removed.
    Erase { path: Vec<(f32, f32)>, secs: f32 },
    /// Mark the frame that tells the story on its own (saved as poster.png).
    Poster,
    /// Frame the recording on this part of the window (fractions: left, top, right, bottom).
    Crop(f32, f32, f32, f32),
    /// Switch the cloud service on: a fake sync folder is created and connected.
    ConnectCloud,
    /// Turn the current page a quarter turn clockwise, as the Rotate Page menu does.
    RotatePage,
    /// Add the picture named by NOTESYS_DEMO_IMAGE as a page after the current one (Add page > Image).
    ImagePage,
    /// Apply a named look change from the Appearance options.
    SetLook(&'static str),
    /// Open a settings page (look or splash).
    Settings(&'static str),
    End,
}

impl Act {
    fn secs(&self) -> f32 {
        match self {
            Act::Wait(s) | Act::Move(_, s) => *s,
            Act::Draw { secs, .. } | Act::Erase { secs, .. } => *secs,
            _ => 0.0,
        }
    }
}

fn pt(x: f32, y: f32) -> (f32, f32) {
    (x, y)
}

/// A hand-drawn line: slight wobble so it does not look ruled.
fn wobble(a: (f32, f32), b: (f32, f32), n: usize, amp: f32) -> Vec<(f32, f32)> {
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t + amp * (t * 9.0).sin() * (0.4 + 0.6 * (t * std::f32::consts::PI).sin()))
        })
        .collect()
}

fn script(story: &str) -> Vec<Act> {
    let navy = RgbaColor::rgb(24, 40, 120);
    let yellow = RgbaColor::rgb(255, 214, 10);
    match story {
        "tools" => vec![
            Act::Crop(0.16, 0.05, 0.84, 0.74),
            Act::Wait(0.7),
            Act::Move("Pen (", 0.8),
            Act::Click,
            Act::Tool(ActiveTool::Pen),
            Act::Wait(0.5),
            Act::Draw { pen: PenTool::FountainPen, color: navy, width_mm: 0.55, path: wobble(pt(0.10, 0.145), pt(0.62, 0.147), 40, 0.002), secs: 1.1 },
            Act::Wait(0.4),
            Act::Move("Highlighter (", 0.8),
            Act::Click,
            Act::Tool(ActiveTool::Highlighter),
            Act::Wait(0.5),
            Act::Draw { pen: PenTool::Highlighter, color: yellow, width_mm: 5.5, path: wobble(pt(0.10, 0.2535), pt(0.56, 0.2535), 30, 0.0015), secs: 1.0 },
            Act::Poster,
            Act::Wait(0.7),
            Act::Move("Vector Eraser", 0.8),
            Act::Click,
            Act::Tool(ActiveTool::Eraser),
            Act::Wait(0.4),
            Act::Erase { path: (0..24).map(|i| pt(0.09 + 0.43 * i as f32 / 23.0, 0.404 + 0.006 * if i % 2 == 0 { 1.0 } else { -1.0 })).collect(), secs: 1.5 },
            Act::Wait(1.2),
            Act::End,
        ],
        "cloud" => vec![
            Act::Crop(0.14, 0.12, 0.86, 1.0),
            Act::ConnectCloud,
            Act::Wait(0.8),
            Act::Move("Pen (", 0.8),
            Act::Click,
            Act::Tool(ActiveTool::Pen),
            Act::Wait(0.4),
            Act::Draw { pen: PenTool::FountainPen, color: navy, width_mm: 0.55, path: wobble(pt(0.10, 0.50), pt(0.58, 0.505), 40, 0.003), secs: 1.2 },
            Act::Wait(1.2),
            Act::Draw { pen: PenTool::FountainPen, color: navy, width_mm: 0.55, path: wobble(pt(0.10, 0.56), pt(0.44, 0.562), 30, 0.003), secs: 0.9 },
            Act::Wait(3.2),
            Act::Poster,
            Act::Wait(1.4),
            Act::End,
        ],
        // Cycle through the Appearance options on the real editor.
        "look" => vec![
            Act::Crop(0.0, 0.0, 1.0, 1.0),
            Act::Wait(0.9),
            Act::Poster,
            Act::SetLook("white-bars"),
            Act::Wait(0.9),
            Act::SetLook("accent-bars"),
            Act::Wait(0.9),
            Act::SetLook("compact-sharp"),
            Act::Wait(0.9),
            Act::SetLook("roomy-round"),
            Act::Wait(0.9),
            Act::SetLook("dark-midnight"),
            Act::Wait(0.9),
            Act::SetLook("dark-soft"),
            Act::Wait(0.9),
            Act::Settings("look"),
            Act::Wait(0.9),
            Act::Settings("splash"),
            Act::Wait(0.9),
            Act::SetLook("default"),
            Act::End,
        ],
        // Open the file named by NOTESYS_DEMO_FILE and turn its first page twice.
        "file" => vec![
            Act::Crop(0.0, 0.0, 1.0, 1.0),
            Act::Wait(1.2),
            Act::Wait(1.0),
            Act::Poster,
            Act::Wait(0.5),
            Act::ImagePage,
            Act::Wait(1.5),
            Act::RotatePage,
            Act::Wait(1.5),
            Act::End,
        ],
        // The splash plays by itself; this only records it.
        _ => vec![Act::Wait(0.0)],
    }
}

// ---- the runner ---------------------------------------------------------------------------------

struct Ripple {
    at: Pos2,
    t0: f32,
}

struct Frame {
    time: f32,
    file: String,
}

pub struct Demo {
    story: &'static str,
    script: Vec<Act>,
    index: usize,
    /// Time the current beat began, in recording seconds.
    act_t0: f32,
    entered: bool,
    start: Option<Instant>,
    cursor: Pos2,
    cursor_from: Pos2,
    cursor_to: Pos2,
    cursor_visible: bool,
    ripples: Vec<Ripple>,
    stroke: Option<(uuid::Uuid, usize, Vec<StrokeSample>)>,
    eraser_at: Option<Pos2>,
    crop: Option<(f32, f32, f32, f32)>,
    out: PathBuf,
    frames: Vec<Frame>,
    shot_pending: Option<f32>,
    poster_wanted: bool,
    issues: Vec<String>,
    frame_no: u32,
    prepared: bool,
    cloud_home: Option<tempfile::TempDir>,
    finished: bool,
    time: f32,
    last_pill: Option<Rect>,
    balance: Option<lint::Balance>,
}

impl Demo {
    pub fn from_env() -> Option<Demo> {
        let story = story_name()?;
        let out = PathBuf::from(std::env::var("NOTESYS_DEMO_OUT").unwrap_or_else(|_| format!("demo-{story}")));
        let _ = std::fs::create_dir_all(&out);
        Some(Demo {
            story,
            script: script(story),
            index: 0,
            act_t0: 0.0,
            entered: false,
            start: None,
            cursor: Pos2::new(640.0, 420.0),
            cursor_from: Pos2::ZERO,
            cursor_to: Pos2::ZERO,
            cursor_visible: story != "splash",
            ripples: Vec::new(),
            stroke: None,
            eraser_at: None,
            crop: None,
            out,
            frames: Vec::new(),
            shot_pending: None,
            poster_wanted: false,
            issues: Vec::new(),
            frame_no: 0,
            prepared: false,
            cloud_home: None,
            finished: false,
            time: 0.0,
            last_pill: None,
            balance: None,
        })
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    Pos2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// A notebook with believable lecture notes (real words, on two pages), and a scribble to erase.
fn demo_notebook() -> crate::model::document::Notebook {
    use crate::model::document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::TextBox;
    let mut nb = Notebook::new("Thermodynamics", None, CoverStyle::Navy, PaperSize::A4, PaperTemplate::Dotted, PaperTheme::White);
    let tb = |x: f32, y: f32, w: f32, h: f32, size: f32, bold: bool, text: &str| TextBox {
        id: uuid::Uuid::new_v4(),
        x,
        y,
        width: w,
        height: h,
        text: text.to_string(),
        font_size_pt: size,
        color: RgbaColor::rgb(30, 32, 40),
        bold,
        ..Default::default()
    };
    nb.pages[0].text_boxes.push(tb(21.0, 25.0, 150.0, 12.0, 24.0, true, "Lecture 4: Heat engines"));
    nb.pages[0].text_boxes.push(tb(21.0, 48.0, 168.0, 12.0, 15.0, false, "The Carnot cycle: two isothermal and two adiabatic steps."));
    nb.pages[0].text_boxes.push(tb(21.0, 68.0, 168.0, 12.0, 17.0, false, "Efficiency  \u{3b7} = 1 \u{2212} Tc / Th"));
    nb.pages[0].text_boxes.push(tb(21.0, 92.0, 168.0, 12.0, 15.0, false, "Heat flows from the hot reservoir to the cold one."));
    // A wrong line, scribbled out: the eraser has something to do.
    let zig: Vec<StrokeSample> = (0..30)
        .map(|i| {
            let t = i as f32 / 29.0;
            StrokeSample { x: 24.0 + 78.0 * t, y: 120.0 + if i % 2 == 0 { -3.5 } else { 3.5 }, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 8 }
        })
        .collect();
    nb.pages[0].strokes.push(Stroke::new(PenTool::BallpointPen, RgbaColor::rgb(170, 40, 40), 0.5, zig));
    let mut p2 = Page::new(PaperSize::A4, PaperTemplate::Dotted, PaperTheme::White);
    p2.text_boxes.push(tb(21.0, 25.0, 168.0, 12.0, 20.0, true, "Carnot engines"));
    p2.text_boxes.push(tb(21.0, 48.0, 168.0, 24.0, 15.0, false, "A Carnot engine reaches the maximum efficiency set by its reservoir temperatures: \u{3b7} = 1 \u{2212} Tc/Th."));
    nb.pages.push(p2);
    nb
}

fn prepare(app: &mut NoteSysApp, _ctx: &Context, demo: &mut Demo) {
    demo.prepared = true;
    app.onboarding.done = true;
    app.tour = None;
    if let Ok(t) = std::env::var("NOTESYS_DEMO_THEME") {
        // The app decides light or dark from this setting every frame (1 light, 2 dark, 0 follow the system).
        app.tools.theme_mode = if t == "dark" { 2 } else { 1 };
    }
    if demo.story == "splash" {
        return;
    }
    app.tools.draw_and_hold = false;
    if demo.story == "look" {
        app.library.notebooks.clear();
        app.create_and_open_notebook(demo_notebook(), Default::default());
        app.tools.active_tool = ActiveTool::Highlighter;
        return;
    }
    if demo.story == "file" {
        if let Ok(f) = std::env::var("NOTESYS_DEMO_FILE") {
            app.open_file_argument(PathBuf::from(f));
        }
        app.sidebar_open = true;
        app.sidebar_tab = crate::ui::state::SidebarTab::Thumbnails;
        return;
    }
    app.library.notebooks.clear();
    let mut nb = demo_notebook();
    if demo.story != "tools" {
        // Only the eraser story needs the scribble; elsewhere it is clutter (and "unread handwriting").
        nb.pages[0].strokes.clear();
    }
    app.create_and_open_notebook(nb, Default::default());
    app.tools.active_tool = ActiveTool::Lasso;
    app.right_drawer = RightDrawer::None;
}

/// Where a page fraction is on screen, and how many millimetres a point is.
fn page_point(app: &NoteSysApp, page: usize, fx: f32, fy: f32) -> Option<(Pos2, (f32, f32))> {
    let (_, r) = app.last_page_rects.iter().find(|(i, _)| *i == page)?;
    let doc = app.active_doc()?;
    let (w, h) = doc.notebook.pages.get(page)?.effective_dimensions_mm();
    Some((Pos2::new(r.left() + r.width() * fx, r.top() + r.height() * fy), (w * fx, h * fy)))
}

fn enter(app: &mut NoteSysApp, demo: &mut Demo, act: &Act) {
    demo.cursor_from = demo.cursor;
    match act {
        Act::Move(name, _) => match find(name) {
            Some(r) => demo.cursor_to = r.center(),
            None => {
                demo.issues.push(format!("t={:.1}s: nothing named {name:?} is on screen to move to", demo.time));
                demo.cursor_to = demo.cursor;
            }
        },
        Act::Click => demo.ripples.push(Ripple { at: demo.cursor, t0: demo.time }),
        Act::Tool(t) => {
            app.tools.active_tool = *t;
            if matches!(t, ActiveTool::Pen | ActiveTool::Highlighter) {
                app.tools.previous_pen_tool = *t;
            }
        }
        Act::Draw { pen, color, width_mm, .. } => {
            app.tools.active_tool = if *pen == PenTool::Highlighter { ActiveTool::Highlighter } else { ActiveTool::Pen };
            let stroke = Stroke::new(*pen, *color, *width_mm, vec![StrokeSample { x: 0.0, y: 0.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }; 2]);
            let id = stroke.id;
            let page = app.active_doc().map(|d| d.active_page).unwrap_or(0);
            if let Some(doc) = app.active_doc_mut()
                && let Some(p) = doc.notebook.pages.get_mut(page)
            {
                p.strokes.push(stroke);
                p.bump_ink();
            }
            demo.stroke = Some((id, page, Vec::new()));
        }
        Act::Erase { .. } => demo.eraser_at = Some(demo.cursor),
        Act::Poster => {
            demo.poster_wanted = true;
            if let Some(doc) = app.active_doc() {
                let pg = &doc.notebook.pages[doc.active_page];
                eprintln!("PAGE w={} h={} rot={} eff={:?} zoom={} bg={:?}", pg.width_mm, pg.height_mm, pg.rotation_deg, pg.effective_dimensions_mm(), doc.zoom, pg.background_asset.is_some());
            }
        }
        Act::Crop(a, b, c, d) => demo.crop = Some((*a, *b, *c, *d)),
        Act::ConnectCloud => connect_cloud(app, demo),
        Act::SetLook(name) => {
            use crate::appearance::*;
            let mut a = Appearance::default();
            match *name {
                "white-bars" => { a.toolbar = BarStyle::White; a.canvas_backdrop = Some([226, 232, 240]); }
                "accent-bars" => { a.toolbar = BarStyle::Accent; a.tab_bar = BarStyle::Accent; a.icon_weight = IconWeight::Bold; }
                "compact-sharp" => { a.density = Density::Compact; a.corners = Corners::Sharp; a.icon_shape = IconShape::Sharp; }
                "roomy-round" => { a.density = Density::Spacious; a.corners = Corners::Pill; a.ui_scale = 1.15; }
                "dark-midnight" => { a.dark_flavour = DarkFlavour::Midnight; }
                "dark-soft" => { a.dark_flavour = DarkFlavour::Soft; }
                _ => {}
            }
            if name.starts_with("dark") {
                app.tools.theme_mode = 2;
            } else if *name == "default" {
                app.tools.theme_mode = 1;
            }
            set(a);
        }
        Act::Settings(page) => {
            app.settings_open = true;
            app.settings_page = match *page {
                "splash" => crate::ui::settings::SettingsPage::SplashScreen,
                _ => crate::ui::settings::SettingsPage::Look,
            };
        }
        Act::ImagePage => {
            if let Ok(f) = std::env::var("NOTESYS_DEMO_IMAGE") {
                app.import_pages_from_path(PathBuf::from(f), crate::ui::state::InsertPosition::After);
            }
        }
        Act::RotatePage => {
            if let Some(doc) = app.active_doc_mut() {
                let idx = doc.active_page;
                doc.push_undo_snapshot(idx);
                doc.notebook.pages[idx].rotate_90();
                doc.invalidate_quadtree(idx);
                doc.dirty = true;
            }
        }
        _ => {}
    }
}

/// A fake "OneDrive" folder in a temporary home, switched on the way Setup's choice would switch it on.
fn connect_cloud(app: &mut NoteSysApp, demo: &mut Demo) {
    use crate::cloud::manager::Kind;
    let Ok(home) = tempfile::tempdir() else { return };
    let _ = std::fs::create_dir_all(home.path().join("OneDrive"));
    app.cloud.places = crate::cloud::services::Where { home: home.path().to_path_buf(), ..Default::default() };
    app.cloud.config.folder_services.push(Kind::OneDriveFolder.id().to_string());
    app.cloud.save_config();
    demo.cloud_home = Some(home);
}

fn update_act(app: &mut NoteSysApp, demo: &mut Demo, act: &Act, p: f32) {
    match act {
        Act::Move(..) => {
            let from = demo.cursor_from;
            let to = demo.cursor_to;
            let e = ease(p);
            // A slight arc, so the cursor does not slide on rails.
            let d = to - from;
            let n = Vec2::new(-d.y, d.x).normalized();
            let bow = if d.length() > 1.0 { n * (d.length() * 0.06 * (std::f32::consts::PI * e).sin()) } else { Vec2::ZERO };
            demo.cursor = lerp(from, to, e) + bow;
        }
        Act::Draw { path, .. } => {
            let Some((id, page, samples)) = demo.stroke.as_mut() else { return };
            let total = path.len();
            let upto = ((total as f32 * ease(p)).ceil() as usize).clamp(2, total);
            samples.clear();
            for (i, &(fx, fy)) in path.iter().take(upto).enumerate() {
                if let Some((_, (mx, my))) = page_point(app, *page, fx, fy) {
                    let t = i as f32 / (total - 1).max(1) as f32;
                    samples.push(StrokeSample { x: mx, y: my, pressure: 0.35 + 0.5 * (std::f32::consts::PI * t).sin(), tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: (i * 8) as u64 });
                }
            }
            if let Some(&(fx, fy)) = path.get(upto - 1)
                && let Some((screen, _)) = page_point(app, *page, fx, fy)
            {
                demo.cursor = screen;
            }
            let (sid, spage, snapshot) = (*id, *page, samples.clone());
            if snapshot.len() >= 2
                && let Some(doc) = app.active_doc_mut()
                && let Some(pg) = doc.notebook.pages.get_mut(spage)
                && let Some(s) = pg.strokes.iter_mut().find(|s| s.id == sid)
            {
                s.samples = std::sync::Arc::new(snapshot);
                s.recompute_aabb();
                pg.bump_ink();
                doc.notebook.touch();
                doc.dirty = true;
                // The canvas culls with a quadtree built from the strokes: it must be rebuilt.
                doc.invalidate_quadtree(spage);
            }
        }
        Act::Erase { path, .. } => {
            let upto = ((path.len() as f32 * ease(p)).ceil() as usize).clamp(1, path.len());
            let (fx, fy) = path[upto - 1];
            let page = app.active_doc().map(|d| d.active_page).unwrap_or(0);
            if let Some((screen, (mx, my))) = page_point(app, page, fx, fy) {
                demo.cursor = screen;
                demo.eraser_at = Some(screen);
                if let Some(doc) = app.active_doc_mut()
                    && let Some(pg) = doc.notebook.pages.get_mut(page)
                {
                    // Take away the ink within reach of the eraser (a vector eraser: strokes are cut, not blurred).
                    let before: usize = pg.strokes.iter().map(|s| s.samples.len()).sum();
                    let mut kept: Vec<Stroke> = Vec::new();
                    for s in pg.strokes.drain(..) {
                        let erasable = s.tool != PenTool::Highlighter && s.color.r > 100 && s.color.g < 60;
                        if !erasable {
                            kept.push(s);
                            continue;
                        }
                        let mut run: Vec<StrokeSample> = Vec::new();
                        let flush = |run: &mut Vec<StrokeSample>, kept: &mut Vec<Stroke>| {
                            if run.len() >= 2 {
                                kept.push(Stroke::new(s.tool, s.color, s.base_width_mm, std::mem::take(run)));
                            } else {
                                run.clear();
                            }
                        };
                        for smp in s.samples.iter() {
                            if (smp.x - mx).hypot(smp.y - my) < 5.0 {
                                flush(&mut run, &mut kept);
                            } else {
                                run.push(*smp);
                            }
                        }
                        flush(&mut run, &mut kept);
                    }
                    let after: usize = kept.iter().map(|s| s.samples.len()).sum();
                    pg.strokes = kept;
                    let changed = before != after;
                    if changed {
                        pg.bump_ink();
                        doc.notebook.touch();
                        doc.dirty = true;
                        doc.invalidate_quadtree(page);
                    }
                }
            }
        }
        _ => {}
    }
}

fn finish_act(_app: &mut NoteSysApp, demo: &mut Demo, act: &Act) {
    match act {
        Act::Draw { .. } => demo.stroke = None,
        Act::Erase { .. } => demo.eraser_at = None,
        _ => {}
    }
}

/// Call first thing every frame: take finished screenshots, advance the script, ask for the next shot.
pub fn begin_frame(ctx: &Context, app: &mut NoteSysApp) {
    let Some(mut demo) = app.demo.take() else { return };
    if demo.finished {
        app.demo = Some(demo);
        return;
    }
    let start = *demo.start.get_or_insert_with(Instant::now);
    demo.time = start.elapsed().as_secs_f32();
    ctx.request_repaint();

    // Screenshots requested on an earlier frame arrive as events.
    let shots: Vec<_> = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
            .collect()
    });
    for image in shots {
        save_frame(ctx, &mut demo, &image);
    }

    if !demo.prepared {
        prepare(app, ctx, &mut demo);
    }

    if demo.story == "splash" {
        // The poster is the card mid-morph, caught once.
        if demo.time >= 1.45 && !demo.out.join("poster.png").exists() {
            demo.poster_wanted = true;
        }
        // Nothing to drive: the splash plays by itself. Record until it is over.
        if demo.time > crate::ui::splash::DURATION + 0.6 {
            finish(ctx, &mut demo);
        }
    } else {
        // Advance the script: instant beats chain within one frame.
        for _ in 0..16 {
            let Some(act) = demo.script.get(demo.index).cloned() else { break };
            if !demo.entered {
                if matches!(act, Act::End) {
                    finish(ctx, &mut demo);
                    break;
                }
                enter(app, &mut demo, &act);
                demo.entered = true;
                demo.act_t0 = demo.time;
            }
            let secs = act.secs();
            let p = if secs <= 0.0 { 1.0 } else { ((demo.time - demo.act_t0) / secs).clamp(0.0, 1.0) };
            update_act(app, &mut demo, &act, p);
            if p >= 1.0 {
                finish_act(app, &mut demo, &act);
                demo.index += 1;
                demo.entered = false;
            } else {
                break;
            }
        }
    }

    if !demo.finished && demo.shot_pending.is_none() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        demo.shot_pending = Some(demo.time);
    }
    app.demo = Some(demo);
}

/// Call last in the frame: the cursor and the click ripples over everything, then the layout checks.
pub fn end_frame(ctx: &Context, app: &mut NoteSysApp) {
    let Some(mut demo) = app.demo.take() else { return };
    if !demo.finished {
        draw_overlay(ctx, &mut demo);
        // The bar is measured once its size has settled: for the one frame after a tool change egui
        // positions the bar from its previous size, so its rectangle and its contents disagree.
        let pill = ctx.memory(|m| m.area_rect(egui::Id::new("floating_tool_properties_pill")));
        let settled = pill.is_some() && pill == demo.last_pill;
        demo.last_pill = pill;
        if settled && demo.frame_no > 20 {
            let found = lint::check_frame(ctx);
            for f in found {
                let line = format!("t={:.1}s: {f}", demo.time);
                if !demo.issues.iter().any(|i| i.split_once(": ").map(|(_, r)| r) == Some(f.as_str())) {
                    demo.issues.push(line);
                }
            }
        }
        demo.frame_no += 1;
    }
    app.demo = Some(demo);
}

fn draw_overlay(ctx: &Context, demo: &mut Demo) {
    use egui::{Align2, LayerId, Order};
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, egui::Id::new("demo_cursor")));
    let accent = crate::ui::theme::accent_color();
    demo.ripples.retain(|r| demo.time - r.t0 < 0.55);
    for r in &demo.ripples {
        let k = ((demo.time - r.t0) / 0.55).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - k) * (1.0 - k);
        let a = ((1.0 - k) * 150.0) as u8;
        painter.circle_filled(r.at, 6.0 + 26.0 * e, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a / 2));
        painter.circle_stroke(r.at, 6.0 + 26.0 * e, EStroke::new(2.0_f32, Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), a)));
    }
    if let Some(at) = demo.eraser_at {
        painter.circle_stroke(at, 11.0, EStroke::new(1.5_f32, Color32::from_gray(90)));
        painter.circle_filled(at, 11.0, Color32::from_rgba_unmultiplied(255, 255, 255, 120));
    }
    if !demo.cursor_visible {
        return;
    }
    // The arrow: white with a dark edge and a soft shadow.
    let c = demo.cursor;
    let shape = |off: Vec2| -> Vec<Pos2> {
        [(0.0, 0.0), (0.0, 17.0), (4.2, 13.2), (7.0, 19.5), (9.6, 18.4), (6.9, 12.3), (12.4, 12.3)].iter().map(|&(x, y)| c + off + Vec2::new(x, y)).collect()
    };
    painter.add(egui::Shape::convex_polygon(shape(Vec2::new(1.5, 2.5)), Color32::from_black_alpha(50), EStroke::NONE));
    painter.add(egui::Shape::Path(egui::epaint::PathShape { points: shape(Vec2::ZERO), closed: true, fill: Color32::WHITE, stroke: egui::epaint::PathStroke::new(1.4_f32, Color32::from_rgb(20, 22, 30)) }));
    let _ = Align2::LEFT_TOP;
}

fn crop_rect(demo: &Demo, size: [usize; 2]) -> [usize; 4] {
    let (w, h) = (size[0], size[1]);
    // NOTESYS_DEMO_NOCROP=1 films the whole window (to measure a crop).
    match demo.crop.filter(|_| std::env::var_os("NOTESYS_DEMO_NOCROP").is_none()) {
        Some((l, t, r, b)) => {
            let (x0, y0) = ((w as f32 * l) as usize, (h as f32 * t) as usize);
            let (x1, y1) = (((w as f32 * r) as usize).min(w), ((h as f32 * b) as usize).min(h));
            // Even sizes: video encoders insist on them.
            let (cw, ch) = ((x1 - x0) & !1, (y1 - y0) & !1);
            [x0, y0, cw.max(2), ch.max(2)]
        }
        None => [0, 0, w & !1, h & !1],
    }
}

/// A calm backdrop for frames with see-through pixels (the splash floats over the desktop).
fn backdrop(x: usize, y: usize, w: usize, h: usize) -> [u8; 3] {
    let k = (y as f32 / h.max(1) as f32 * 0.6 + x as f32 / w.max(1) as f32 * 0.4).clamp(0.0, 1.0);
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k) as u8;
    [mix(188, 120), mix(204, 140), mix(230, 196)]
}

fn save_frame(_ctx: &Context, demo: &mut Demo, image: &egui::ColorImage) {
    let Some(time) = demo.shot_pending.take() else { return };
    let [w, h] = image.size;
    let [x0, y0, cw, ch] = crop_rect(demo, [w, h]);
    let mut rgb = Vec::with_capacity(cw * ch * 3);
    for y in y0..y0 + ch {
        for x in x0..x0 + cw {
            let p = image.pixels[y * w + x];
            if p.a() == 255 {
                rgb.extend_from_slice(&[p.r(), p.g(), p.b()]);
            } else {
                let bg = backdrop(x, y, w, h);
                let a = p.a() as f32 / 255.0;
                // egui's pixels are premultiplied.
                for (c, b) in [p.r(), p.g(), p.b()].into_iter().zip(bg) {
                    rgb.push((c as f32 + b as f32 * (1.0 - a)).round().min(255.0) as u8);
                }
            }
        }
    }
    if demo.poster_wanted {
        let chrome = [crate::ui::theme::tab_bar_bg(), crate::ui::theme::toolbar_bg(), crate::ui::theme::tab_active_bg()];
        demo.balance = Some(lint::balance(&rgb, &chrome, crate::ui::theme::accent_color()));
    }
    let Some(buf) = image::RgbImage::from_raw(cw as u32, ch as u32, rgb) else { return };
    let name = format!("f_{:05}.png", demo.frames.len());
    let _ = buf.save(demo.out.join(&name));
    if demo.poster_wanted {
        let _ = buf.save(demo.out.join("poster.png"));
        demo.poster_wanted = false;
    }
    demo.frames.push(Frame { time, file: name });
}

fn finish(ctx: &Context, demo: &mut Demo) {
    demo.finished = true;
    // The ffmpeg concat list: each frame lasts until the next one was taken.
    let mut list = String::new();
    for (i, f) in demo.frames.iter().enumerate() {
        let next = demo.frames.get(i + 1).map(|n| n.time).unwrap_or(f.time + 0.1);
        list.push_str(&format!("file '{}'\nduration {:.4}\n", f.file, (next - f.time).max(0.01)));
    }
    if let Some(last) = demo.frames.last() {
        list.push_str(&format!("file '{}'\n", last.file));
    }
    let _ = std::fs::write(demo.out.join("frames.txt"), list);
    let secs = demo.frames.last().map(|f| f.time).unwrap_or(0.0);
    let fps = if secs > 0.0 { demo.frames.len() as f32 / secs } else { 0.0 };
    let mut report = format!("story: {}\nframes: {}\nseconds: {:.1}\ncapture rate: {:.1} frames/s\nposter: {}\n", demo.story, demo.frames.len(), secs, fps, demo.out.join("poster.png").exists());
    if let Some(b) = demo.balance {
        report.push_str(&format!("colour balance (60-30-10): neutral {:.0}%, chrome {:.0}%, accent {:.0}%\n", b.neutral * 100.0, b.chrome * 100.0, b.accent * 100.0));
        if b.accent > lint::ACCENT_MAX {
            demo.issues.push(format!("the accent fills {:.0}% of the poster: past {:.0}% it stops being an accent", b.accent * 100.0, lint::ACCENT_MAX * 100.0));
        }
    }
    if demo.issues.is_empty() {
        report.push_str("layout checks: passed\n");
    } else {
        report.push_str("layout checks: FAILED\n");
        for i in &demo.issues {
            report.push_str(&format!("  {i}\n"));
        }
    }
    if !demo.out.join("poster.png").exists() {
        report.push_str("poster: MISSING (the story has no Poster beat, or ended before it)\n");
    }
    let _ = std::fs::write(demo.out.join("report.txt"), &report);
    eprintln!("{report}");
    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    let bad = !demo.issues.is_empty() || !demo.out.join("poster.png").exists();
    std::process::exit(if bad { 3 } else { 0 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_story_ends_and_names_a_poster_and_a_frame() {
        for s in ["tools", "cloud"] {
            let sc = script(s);
            assert!(matches!(sc.last(), Some(Act::End)), "{s} must end");
            assert!(sc.iter().any(|a| matches!(a, Act::Poster)), "{s} needs a poster beat");
            assert!(sc.iter().any(|a| matches!(a, Act::Crop(..))), "{s} needs a frame");
            let total: f32 = sc.iter().map(|a| a.secs()).sum();
            assert!((5.0..=20.0).contains(&total), "{s} runs {total:.1}s: a demo is 5 to 20 seconds");
        }
    }

    #[test]
    fn crops_are_even_and_inside_the_image() {
        let d = Demo::from_env_for_test("tools");
        let r = crop_rect(&d, [2561, 1601]);
        assert_eq!(r[2] % 2, 0);
        assert_eq!(r[3] % 2, 0);
        assert!(r[0] + r[2] <= 2561 && r[1] + r[3] <= 1601);
    }

    #[test]
    fn wobble_stays_near_its_line() {
        let w = wobble((0.1, 0.5), (0.6, 0.5), 20, 0.004);
        assert_eq!(w.len(), 21);
        assert!(w.iter().all(|&(x, y)| (0.1..=0.6).contains(&x) && (y - 0.5).abs() <= 0.005));
    }

    #[test]
    fn the_demo_notebook_has_the_words_the_stories_point_at() {
        let nb = demo_notebook();
        assert_eq!(nb.pages.len(), 2);
        assert!(nb.pages[0].searchable_text().contains("Efficiency"));
        assert!(nb.pages[1].searchable_text().contains("Carnot"));
        assert!(!nb.pages[0].strokes.is_empty(), "a scribble to erase");
    }
}

impl Demo {
    #[cfg(test)]
    fn from_env_for_test(story: &'static str) -> Demo {
        Demo {
            story,
            script: script(story),
            index: 0,
            act_t0: 0.0,
            entered: false,
            start: None,
            cursor: Pos2::ZERO,
            cursor_from: Pos2::ZERO,
            cursor_to: Pos2::ZERO,
            cursor_visible: true,
            ripples: Vec::new(),
            stroke: None,
            eraser_at: None,
            crop: Some((0.16, 0.0, 0.84, 0.72)),
            out: PathBuf::new(),
            frames: Vec::new(),
            shot_pending: None,
            poster_wanted: false,
            issues: Vec::new(),
            frame_no: 0,
            prepared: false,
            cloud_home: None,
            finished: false,
            time: 0.0,
            last_pill: None,
            balance: None,
        }
    }
}

#[cfg(test)]
mod rotate_probe {
    #[test]
    #[ignore]
    fn probe() {
        let (mut nb, _a) = crate::engine::pdf_io::import_pdf_file(std::path::Path::new("/tmp/sample.pdf"), None, String::new()).unwrap();
        let (inb, _) = crate::engine::formats::import_any_document(std::path::Path::new("/tmp/photo.png"), None, "w").unwrap();
        let ip = &inb.pages[0];
        eprintln!("image page: w={} h={} rot={} eff={:?} bg={:?} margin={:?}", ip.width_mm, ip.height_mm, ip.rotation_deg, ip.effective_dimensions_mm(), ip.background_asset, ip.margin_fill.is_some());
        let p = &mut nb.pages[0];
        eprintln!("before: w={} h={} rot={} eff={:?}", p.width_mm, p.height_mm, p.rotation_deg, p.effective_dimensions_mm());
        p.rotate_90();
        eprintln!("after1: w={} h={} rot={} eff={:?}", p.width_mm, p.height_mm, p.rotation_deg, p.effective_dimensions_mm());
        p.rotate_90();
        eprintln!("after2: w={} h={} rot={} eff={:?}", p.width_mm, p.height_mm, p.rotation_deg, p.effective_dimensions_mm());
    }
}
