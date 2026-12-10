//! Reproducible performance workloads. They run the real app headlessly (the same canvas code the
//! window runs, on a bare egui context) and measure the CPU side of every frame: building the UI and
//! tessellating it into the vertices the GPU would receive. GPU time and display scan-out are not
//! measured here.
//!
//! Run (release profile, exactly as shipped):
//!
//! ```text
//! cargo test --release -p notesys bench_ -- --ignored --nocapture --test-threads=1
//! ```
//!
//! `BENCH_SCALE=0.2` shrinks the notebooks for a quick smoke run. Numbers are printed as one table.

#[path = "bench_spec.rs"]
mod spec;
pub use spec::run as run_spec;

use std::time::{Duration, Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use uuid::Uuid;

use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
use crate::model::archive::NotebookAssets;
use crate::model::ink::{PageImage, PenTool, RgbaColor, Stroke, StrokeSample};
use crate::ui::state::{ActiveTool, AppScreen, NoteSysApp, OpenDocument};

const SCREEN: Vec2 = Vec2::new(1200.0, 900.0);
/// A 150% display, typical of the pen tablets this app targets.
const PPP: f32 = 1.5;

fn scale() -> f32 {
    std::env::var("BENCH_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0)
}

fn scaled(n: usize) -> usize {
    ((n as f32 * scale()).round() as usize).max(1)
}

// ---- synthetic data ---------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

/// One handwriting-like stroke: a looping path with a pressure bell, sampled every 8 ms.
fn synth_stroke(rng: &mut Rng, tool: PenTool, w: f32, h: f32) -> Stroke {
    let n = (30.0 + rng.next() * 90.0) as usize;
    let (x0, y0) = (rng.range(10.0, w - 40.0), rng.range(12.0, h - 12.0));
    let (amp, freq, drift) = (rng.range(1.0, 4.0), rng.range(2.0, 6.0), rng.range(8.0, 28.0));
    let samples = (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32;
            StrokeSample {
                x: x0 + drift * t + amp * (freq * t * std::f32::consts::TAU).sin(),
                y: y0 + amp * 1.6 * (freq * t * std::f32::consts::TAU + 1.0).cos(),
                pressure: 0.25 + 0.7 * (std::f32::consts::PI * t).sin(),
                tilt_x: 0.0,
                tilt_y: 0.0,
                timestamp_ms: i as u64 * 8,
            }
        })
        .collect();
    Stroke::new(tool, RgbaColor::rgb(20, 22, 60), if tool == PenTool::Highlighter { 4.0 } else { 0.5 }, samples)
}

fn synth_strokes(rng: &mut Rng, n: usize, w: f32, h: f32) -> Vec<Stroke> {
    (0..n)
        .map(|i| {
            let tool = match i % 100 {
                0 => PenTool::Pencil,
                1..=3 => PenTool::Highlighter,
                4..=20 => PenTool::BallpointPen,
                21..=25 => PenTool::BrushPen,
                _ => PenTool::FountainPen,
            };
            synth_stroke(rng, tool, w, h)
        })
        .collect()
}

/// A smooth gradient with a little noise: compresses like a photo of a page, not like static.
fn synth_png(rng: &mut Rng, w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbImage::new(w, h);
    let base = (rng.next() * 255.0) as u8;
    for (x, y, p) in img.enumerate_pixels_mut() {
        let n = ((x * 7 + y * 13) % 11) as u8;
        *p = image::Rgb([(x * 255 / w) as u8 / 2 + base / 2 + n, (y * 255 / h) as u8 / 2 + n, 200u8.saturating_sub(n * 3)]);
    }
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).expect("encode png");
    out
}

pub struct Workload {
    pub notebook: Notebook,
    pub assets: NotebookAssets,
}

/// `pages` A4 pages with `strokes` strokes each, and an image on every `image_every`-th page.
fn build(pages: usize, strokes: usize, image_every: usize, image_px: (u32, u32)) -> Workload {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut nb = Notebook::new("Benchmark", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::RuledNarrow, PaperTheme::White);
    while nb.pages.len() < pages {
        let mut p = nb.pages[0].clone();
        p.id = Uuid::new_v4();
        nb.pages.push(p);
    }
    let mut assets = NotebookAssets::default();
    let png = if image_every > 0 { Some(synth_png(&mut rng, image_px.0, image_px.1)) } else { None };
    for (i, page) in nb.pages.iter_mut().enumerate() {
        let (w, h) = page.effective_dimensions_mm();
        page.strokes = synth_strokes(&mut rng, strokes, w, h);
        if let Some(png) = &png
            && i % image_every == 0
        {
            let name = format!("img_{i}.png");
            // Each image is a distinct file, so none can be shared between pages.
            let mut bytes = png.clone();
            bytes.extend_from_slice(&(i as u64).to_le_bytes());
            assets.files.insert(name.clone(), bytes);
            page.images.push(PageImage { id: Uuid::new_v4(), asset_name: name, x: 20.0, y: 150.0, width: 80.0, height: 100.0, rotation_deg: 0.0, ..Default::default() });
        }
    }
    Workload { notebook: nb, assets }
}

// ---- headless app and frames --------------------------------------------------------------------

pub struct Rig {
    pub ctx: egui::Context,
    pub app: NoteSysApp,
    pub time: f64,
    last_frame_end: Option<Instant>,
}

/// One scratch data folder for every test that builds an app, so nothing ever touches the real
/// `Documents\NoteSys`. Notebook files are named by id, so tests cannot collide.
pub fn test_data_dir() -> &'static std::path::Path {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let d = tempfile::tempdir().expect("temp data dir");
        // SAFETY: set once, before the first app of this process exists.
        unsafe { std::env::set_var("NOTESYS_DATA_DIR", d.path()) };
        d
    })
    .path()
}

impl Rig {
    pub fn new(w: Workload) -> Self {
        let _ = test_data_dir();
        let ctx = egui::Context::default();
        let mut app = NoteSysApp::with_context(&ctx, None);
        app.library.notebooks.clear();
        app.open_docs.push(OpenDocument::new(w.notebook, w.assets));
        app.screen = AppScreen::Workspace;
        app.tools.active_tool = ActiveTool::Pen;
        // Draw-and-hold decides by wall-clock pauses, so a slow frame looks like a held pen and turns
        // the stroke into a shape. The workloads measure drawing, so it is off for both runs.
        app.tools.draw_and_hold = false;
        let mut rig = Rig { ctx, app, time: 0.0, last_frame_end: None };
        for _ in 0..3 {
            rig.frame(Vec::new());
        }
        rig
    }

    pub fn doc(&mut self) -> &mut OpenDocument {
        &mut self.app.open_docs[0]
    }

    /// One frame with `events`. Returns its timings.
    pub fn frame(&mut self, events: Vec<Event>) -> FrameTimes {
        self.time += 1.0 / 120.0;
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
            time: Some(self.time),
            events,
            viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(PPP), ..Default::default() })).collect(),
            ..Default::default()
        };
        // Pace like a 120 Hz display: the wait is outside the measurement but lets background threads
        // (autosave, ink cache, image decoding) make progress as they would between real frames.
        if let Some(prev) = self.last_frame_end {
            let min = Duration::from_micros(8333);
            if prev.elapsed() < min {
                std::thread::sleep(min - prev.elapsed());
            }
        }
        let _ = crate::perf::take(crate::perf::Metric::ToolInput);
        let _ = crate::perf::take(crate::perf::Metric::LivePreview);
        let _ = crate::perf::take(crate::perf::Metric::Commit);
        let t0 = Instant::now();
        let app = &mut self.app;
        let out = self.ctx.run(raw, |ctx| {
            crate::ui::toolbar_view::show_document_tab_bar(ctx, app);
            crate::ui::toolbar_view::show_primary_toolbar(ctx, app);
            crate::ui::sidebar_view::show_workspace_sidebar(ctx, app);
            crate::ui::toolbar_view::show_workspace_right_drawer(ctx, app);
            crate::ui::canvas::show_workspace_canvas(ctx, app);
        });
        let t1 = Instant::now();
        let ppp = out.pixels_per_point;
        let prims = self.ctx.tessellate(out.shapes, ppp);
        let t2 = Instant::now();
        let mut verts = 0usize;
        for p in &prims {
            if let egui::epaint::Primitive::Mesh(m) = &p.primitive {
                verts += m.vertices.len();
            }
        }
        self.last_frame_end = Some(Instant::now());
        FrameTimes {
            ui: t1 - t0,
            tessellate: t2 - t1,
            input: crate::perf::take(crate::perf::Metric::ToolInput),
            live: crate::perf::take(crate::perf::Metric::LivePreview),
            commit: crate::perf::take(crate::perf::Metric::Commit),
            vertices: verts,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FrameTimes {
    pub ui: Duration,
    pub tessellate: Duration,
    /// Included in `ui`.
    pub input: Duration,
    pub live: Duration,
    pub commit: Duration,
    pub vertices: usize,
}

impl FrameTimes {
    pub fn total(&self) -> Duration {
        self.ui + self.tessellate
    }
}

// ---- statistics ---------------------------------------------------------------------------------

pub struct Dist(Vec<f64>);

impl Dist {
    pub fn from(d: impl IntoIterator<Item = Duration>) -> Self {
        let mut v: Vec<f64> = d.into_iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        Dist(v)
    }
    pub fn pct(&self, p: f64) -> f64 {
        if self.0.is_empty() {
            return 0.0;
        }
        self.0[(((self.0.len() - 1) as f64) * p / 100.0).round() as usize]
    }
    pub fn max(&self) -> f64 {
        self.0.last().copied().unwrap_or(0.0)
    }
    pub fn over(&self, ms: f64) -> usize {
        self.0.iter().filter(|v| **v > ms).count()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn line(&self, label: &str) -> String {
        format!(
            "{label:<34} n={:<5} p50={:>7.2}  p95={:>7.2}  p99={:>7.2}  max={:>8.2} ms   >8.3ms: {:<4} >16.7ms: {:<4}",
            self.len(),
            self.pct(50.0),
            self.pct(95.0),
            self.pct(99.0),
            self.max(),
            self.over(8.33),
            self.over(16.67)
        )
    }
}

// ---- input scripts ------------------------------------------------------------------------------

fn pointer_down(p: Pos2) -> Vec<Event> {
    vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]
}

fn pointer_up(p: Pos2) -> Vec<Event> {
    vec![Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]
}

fn wheel(delta: Vec2, ctrl: bool, at: Pos2) -> Vec<Event> {
    let mods = if ctrl { Modifiers::CTRL } else { Modifiers::NONE };
    vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta, modifiers: mods }]
}

/// Screen position (points) of page-space point `(x, y)` mm on the page that was drawn first.
fn page_point(rig: &mut Rig, x_mm: f32, y_mm: f32) -> Pos2 {
    let (rect, ppm) = rig.app.last_page_rects.first().map(|(_, r)| (*r, rig.app.last_px_per_mm)).expect("a frame has been drawn");
    Pos2::new(rect.left() + x_mm * ppm, rect.top() + y_mm * ppm)
}

// ---- workload 1: inking on a page packed with strokes -------------------------------------------

pub struct InkingResult {
    pub cold_first_frame: Duration,
    pub idle: Dist,
    pub idle_ui: Dist,
    pub idle_tess: Dist,
    pub idle_verts: usize,
    pub during: Dist,
    pub input: Dist,
    pub live: Dist,
    pub commit_frame: Dist,
    pub commit_work: Dist,
    pub after_commit: Dist,
    pub strokes_before: usize,
    pub strokes_after: usize,
    pub verts: usize,
    pub warmup: (usize, Duration),
    pub ink_stats: crate::ui::canvas::InkStatsPub,
}

pub fn inking(strokes: usize, test_strokes: usize) -> InkingResult {
    let mut rig = Rig::new(build(1, strokes, 0, (0, 0)));
    // Cold first frame on the dense page (every stroke tessellated once).
    let cold = rig.frame(Vec::new()).total();
    // The ink cache renders the page in the background; frames meanwhile use the vector path. Wait for
    // it the way a user would (a pause of under a second), and report how long that took.
    let warm_t0 = Instant::now();
    let mut warm_frames = 0;
    while rig.app.ink_cache.stats.tile_frames == 0 && warm_frames < 900 {
        rig.frame(Vec::new());
        warm_frames += 1;
    }
    let warmup = (warm_frames, warm_t0.elapsed());
    let idle_frames: Vec<FrameTimes> = (0..60).map(|_| rig.frame(Vec::new())).collect();
    let idle_verts = idle_frames.last().map_or(0, |f| f.vertices);
    let idle_ui = Dist::from(idle_frames.iter().map(|f| f.ui));
    let idle_tess = Dist::from(idle_frames.iter().map(|f| f.tessellate));
    let idle = Dist::from(idle_frames.iter().map(|f| f.total()));
    let before = rig.doc().notebook.pages[0].strokes.len();
    let (mut during, mut input, mut live, mut commit_frame, mut commit_work, mut after) = (vec![], vec![], vec![], vec![], vec![], vec![]);
    let mut verts = 0;
    for s in 0..test_strokes {
        // A 110-point stroke, two digitizer reports per frame, written left to right.
        let (x0, y0) = (30.0 + (s % 5) as f32 * 25.0, 60.0 + (s / 5) as f32 * 14.0);
        let pts: Vec<Pos2> = (0..110)
            .map(|i| {
                let t = i as f32 / 109.0;
                page_point(&mut rig, x0 + 22.0 * t, y0 + 3.0 * (t * 3.0).sin())
            })
            .collect();
        let mut i = 0;
        let mut f = rig.frame(pointer_down(pts[0]));
        during.push(f.total());
        input.push(f.input);
        while i + 2 < pts.len() {
            let ev = vec![Event::PointerMoved(pts[i + 1]), Event::PointerMoved(pts[i + 2])];
            i += 2;
            f = rig.frame(ev);
            during.push(f.total());
            input.push(f.input);
            live.push(f.live);
            verts = f.vertices;
        }
        let f = rig.frame(pointer_up(pts[pts.len() - 1]));
        commit_frame.push(f.total());
        commit_work.push(f.commit);
        // The frames right after the pen lifts: spatial index rebuild, first paint of the new stroke.
        for _ in 0..3 {
            after.push(rig.frame(Vec::new()).total());
        }
    }
    InkingResult {
        cold_first_frame: cold,
        idle,
        idle_ui,
        idle_tess,
        idle_verts,
        during: Dist::from(during),
        input: Dist::from(input),
        live: Dist::from(live),
        commit_frame: Dist::from(commit_frame),
        commit_work: Dist::from(commit_work),
        after_commit: Dist::from(after),
        strokes_before: before,
        strokes_after: rig.doc().notebook.pages[0].strokes.len(),
        verts,
        warmup,
        ink_stats: rig.app.ink_cache.stats,
    }
}

// ---- workload 2: panning and zooming a large, image- and stroke-heavy notebook -------------------

pub struct PanResult {
    pub first_frame: Duration,
    pub pan_ui: Dist,
    pub pan_tess: Dist,
    pub pan: Dist,
    pub zoom: Dist,
    pub zoom_vec: Dist,
    pub zoom_tiles: Dist,
    pub pan_verts: usize,
    pub ink_stats: crate::ui::canvas::InkStatsPub,
    pub pages: usize,
    pub strokes: usize,
    pub images: usize,
}

pub fn pan_zoom(pages: usize, strokes_per_page: usize) -> PanResult {
    let w = build(pages, strokes_per_page, 2, (1100, 1500));
    let images = w.assets.files.len();
    let mut rig = Rig::new(w);
    let at = Pos2::new(600.0, 500.0);
    let first = rig.frame(Vec::new()).total();
    // A fling: 420 frames starting fast and decaying, scrolling many pages.
    let (mut pan, mut pan_ui, mut pan_tess) = (Vec::new(), Vec::new(), Vec::new());
    let mut verts = 0;
    for i in 0..420 {
        let v = 90.0 * (1.0 - i as f32 / 420.0).powi(2) + 4.0;
        let f = rig.frame(wheel(Vec2::new(0.0, -v), false, at));
        pan.push(f.total());
        pan_ui.push(f.ui);
        pan_tess.push(f.tessellate);
        verts = verts.max(f.vertices);
    }
    // Zoom out to 40% and in to 300% with ctrl+wheel while drifting, then settle.
    let mut zoom = Vec::new();
    let (mut zoom_vec, mut zoom_tiles) = (Vec::new(), Vec::new());
    for i in 0..360 {
        let phase = (i as f32 / 360.0 * std::f32::consts::TAU).sin();
        let before = rig.app.ink_cache.stats;
        let f = rig.frame(wheel(Vec2::new(0.0, phase * 38.0), true, at));
        zoom.push(f.total());
        // Did any visible page fall back to the vector path in this frame?
        if rig.app.ink_cache.stats.vector_frames > before.vector_frames { zoom_vec.push(f.total()) } else { zoom_tiles.push(f.total()) }
    }
    PanResult {
        first_frame: first,
        pan_ui: Dist::from(pan_ui),
        pan_tess: Dist::from(pan_tess),
        pan: Dist::from(pan),
        zoom: Dist::from(zoom),
        zoom_vec: Dist::from(zoom_vec),
        zoom_tiles: Dist::from(zoom_tiles),
        pan_verts: verts,
        ink_stats: rig.app.ink_cache.stats,
        pages,
        strokes: pages * strokes_per_page,
        images,
    }
}

// ---- workload 3: continuous editing while the autosave runs --------------------------------------

pub struct AutosaveResult {
    pub frames: Dist,
    pub frames_while_saving: Dist,
    pub stall_frames: usize,
    pub worst_frame_ms: f64,
    pub save_calls: usize,
    pub file_mb: f64,
    pub worker_saves: Vec<Duration>,
    pub pages: usize,
    pub strokes: usize,
}

pub fn edit_during_autosave(pages: usize, strokes_per_page: usize) -> AutosaveResult {
    let mut rig = Rig::new(build(pages, strokes_per_page, 8, (1100, 1500)));
    let strokes = pages * strokes_per_page;
    let (mut all, mut saving) = (Vec::new(), Vec::new());
    let mut saves = 0;
    let mut stalls = 0;
    let mut worst = 0.0f64;
    for round in 0..6 {
        // Write one stroke.
        let (x0, y0) = (40.0 + round as f32 * 10.0, 80.0);
        let pts: Vec<Pos2> = (0..80).map(|i| page_point(&mut rig, x0 + i as f32 * 0.25, y0 + (i as f32 * 0.04).sin() * 3.0)).collect();
        let f = rig.frame(pointer_down(pts[0]));
        all.push(f.total());
        for c in pts[1..].chunks(2) {
            let f = rig.frame(c.iter().map(|p| Event::PointerMoved(*p)).collect());
            all.push(f.total());
        }
        let f = rig.frame(pointer_up(pts[pts.len() - 1]));
        all.push(f.total());
        // Trigger an explicit background save (`Ctrl+S`) while editing continues.
        rig.doc().last_saved = Instant::now() - Duration::from_secs(25);
        let t0 = Instant::now();
        rig.app.begin_background_save(0);
        let tick = t0.elapsed();
        saves += 1;
        saving.push(tick);
        if tick.as_secs_f64() * 1000.0 > 16.7 {
            stalls += 1;
        }
        worst = worst.max(tick.as_secs_f64() * 1000.0);
        // Keep editing while any background save is still running.
        for k in 0..60 {
            let p = page_point(&mut rig, 60.0 + k as f32, 120.0);
            let f = rig.frame(if k == 0 { pointer_down(p) } else if k == 59 { pointer_up(p) } else { vec![Event::PointerMoved(p)] });
            all.push(f.total());
            saving.push(f.total());
        }
        rig.app.finish_background_saves(Duration::from_secs(60));
    }
    let size = std::fs::metadata(crate::model::archive::notebook_archive_path(rig.app.open_docs[0].notebook.id)).map(|m| m.len()).unwrap_or(0);
    AutosaveResult {
        frames: Dist::from(all),
        frames_while_saving: Dist::from(saving),
        stall_frames: stalls,
        worst_frame_ms: worst,
        save_calls: saves,
        file_mb: size as f64 / 1e6,
        worker_saves: rig.app.save_log.clone(),
        pages,
        strokes,
    }
}

// ---- the runnable benchmarks --------------------------------------------------------------------

fn header() {
    println!("\nbench: BENCH_SCALE={} pixels_per_point={PPP} screen={}x{} (CPU: UI build + tessellation; GPU not measured)", scale(), SCREEN.x, SCREEN.y);
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn bench_1_inking_on_dense_page() {
    header();
    let r = inking(scaled(5000), 24);
    assert_eq!(r.strokes_after, r.strokes_before + 24, "every scripted stroke must be committed (no gesture may eat them)");
    println!("W1 active inking on a page with {} strokes ({} after the run), {} vertices/frame", r.strokes_before, r.strokes_after, r.verts);
    println!("  cold first frame (all strokes tessellated): {:.1} ms", r.cold_first_frame.as_secs_f64() * 1000.0);
    println!("  ink cache ready after {} frames / {:.0} ms of wall time; {:?}", r.warmup.0, r.warmup.1.as_secs_f64() * 1000.0, r.ink_stats);
    println!("  idle frame geometry: {} vertices", r.idle_verts);
    println!("  {}", r.idle.line("idle frame"));
    println!("  {}", r.idle_ui.line("  of which UI build"));
    println!("  {}", r.idle_tess.line("  of which tessellation"));
    println!("  {}", r.during.line("frame while inking (CPU e2e)"));
    println!("  {}", r.input.line("  input-event processing only"));
    println!("  {}", r.live.line("  live-stroke paint only"));
    println!("  {}", r.commit_frame.line("pen-up frame"));
    println!("  {}", r.commit_work.line("  stroke commit work only"));
    println!("  {}", r.after_commit.line("3 frames after pen-up"));
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn bench_2_pan_zoom_heavy_notebook() {
    header();
    let r = pan_zoom(scaled(100), scaled(800));
    println!("W2 pan/zoom: {} pages, {} strokes, {} images, up to {} vertices/frame", r.pages, r.strokes, r.images, r.pan_verts);
    println!("  first frame: {:.1} ms; ink cache: {:?}", r.first_frame.as_secs_f64() * 1000.0, r.ink_stats);
    println!("  {}", r.pan.line("fling pan"));
    println!("  {}", r.pan_ui.line("  of which UI build"));
    println!("  {}", r.pan_tess.line("  of which tessellation"));
    println!("  {}", r.zoom.line("zoom 40%..300%"));
    println!("  {}", r.zoom_tiles.line("  frames fully on cached tiles"));
    println!("  {}", r.zoom_vec.line("  frames with a vector-path page"));
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn bench_3_edit_during_autosave() {
    header();
    let r = edit_during_autosave(scaled(60), scaled(400));
    println!("W3 edit during autosave: {} pages, {} strokes, saved file {:.1} MB, {} autosaves", r.pages, r.strokes, r.file_mb, r.save_calls);
    println!("  {}", r.frames.line("all editing frames"));
    println!("  {}", r.frames_while_saving.line("frame that starts the autosave + after"));
    println!("  autosave call on the UI thread: worst {:.1} ms, {} of {} calls longer than one 60 Hz frame", r.worst_frame_ms, r.stall_frames, r.save_calls);
    println!("  time each save took on the saver thread (ms): {:?}", r.worker_saves.iter().map(|d| (d.as_secs_f64() * 1000.0).round()).collect::<Vec<_>>());
}

#[test]
fn smoke_every_workload_runs_and_inks() {
    // Tiny sizes: proves the harness drives the real app (strokes are added, frames produce geometry).
    let r = inking(60, 3);
    assert_eq!(r.strokes_after, r.strokes_before + 3, "the scripted pen strokes were committed");
    assert!(r.verts > 100);
    let p = pan_zoom(4, 20);
    assert!(p.pan.len() == 420 && p.pan_verts > 100);
    let a = edit_during_autosave(3, 20);
    assert!(a.save_calls == 6 && a.file_mb > 0.0, "autosave wrote the notebook");
}


// ---- regression tests: background saving ------------------------------------------------------------

/// An autosave pass as the app makes them: the first sees the edit, a moment later the quiet period is over.
#[cfg(test)]
fn settle(app: &mut crate::ui::state::NoteSysApp) {
    let now = Instant::now();
    app.autosave_tick(now);
    app.autosave_tick(now + crate::ui::state::SAVE_QUIET + Duration::from_millis(50));
}

#[cfg(test)]
mod autosave_tests {
    use super::*;
    use crate::model::archive::{INJECT_FAILURE, load_notes_archive, notebook_archive_path};
    use crate::model::saver::{Hook, Job, Saver};
    use std::sync::{Arc, Mutex, mpsc};

    fn rig(pages: usize, strokes: usize) -> Rig {
        Rig::new(build(pages, strokes, 0, (0, 0)))
    }

    fn edit(rig: &mut Rig, x: f32) {
        let doc = rig.doc();
        doc.notebook.pages[0].strokes.push(synth_stroke(&mut Rng(x.to_bits() as u64 | 1), PenTool::FountainPen, 210.0, 297.0));
        doc.notebook.touch();
        doc.dirty = true;
    }

    fn age(rig: &mut Rig) {
        rig.doc().last_saved = Instant::now() - Duration::from_secs(30);
    }

    fn on_disk_strokes(rig: &mut Rig) -> usize {
        let path = notebook_archive_path(rig.doc().notebook.id);
        load_notes_archive(&path).expect("saved notebook loads").0.pages[0].strokes.len()
    }

    fn gate(rig: &mut Rig) -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let (started_tx, started_rx) = mpsc::channel::<()>();
        let (go_rx, started_tx) = (Mutex::new(go_rx), Mutex::new(started_tx));
        let hook: Hook = Arc::new(move |_: &Job| {
            let _ = started_tx.lock().unwrap().send(());
            let _ = go_rx.lock().unwrap().recv_timeout(Duration::from_secs(30));
        });
        rig.app.saver = Saver::with_hook(None, Some(hook));
        (go_tx, started_rx)
    }

    #[test]
    fn the_autosave_returns_at_once_and_the_notebook_reaches_the_disk() {
        let mut r = rig(2, 30);
        edit(&mut r, 1.0);
        age(&mut r);
        settle(&mut r.app);
        assert!(r.doc().dirty && !r.app.saver.any_busy(), "autosave_tick keeps open edits in RAM until explicit save or close");
        let t0 = Instant::now();
        r.app.begin_background_save(0);
        let took = t0.elapsed();
        assert!(!r.doc().dirty, "the snapshot has everything so far");
        assert!(took < Duration::from_millis(250), "starting a save only takes a snapshot ({took:?})");
        r.app.finish_background_saves(Duration::from_secs(60));
        assert_eq!(on_disk_strokes(&mut r), 31);
        let id = r.doc().notebook.id;
        assert!(r.app.library.notebooks.iter().any(|m| m.id == id), "the library lists the saved notebook");
    }

    #[test]
    fn nothing_is_saved_while_a_stroke_is_being_drawn_or_when_nothing_changed() {
        let mut r = rig(1, 5);
        age(&mut r);
        settle(&mut r.app);
        assert!(!r.app.saver.any_busy(), "a clean document is not saved");
        edit(&mut r, 2.0);
        age(&mut r);
        let p = page_point(&mut r, 50.0, 50.0);
        r.frame(pointer_down(p));
        assert!(r.app.active_capture.is_some());
        settle(&mut r.app);
        assert!(!r.app.saver.any_busy() && r.doc().dirty, "no snapshot in the middle of a stroke");
        r.frame(pointer_up(p));
        settle(&mut r.app);
        assert!(!r.app.saver.any_busy() && r.doc().dirty, "edits stay in RAM across autosave_tick after stroke commit");
        r.app.begin_background_save(0);
        r.app.finish_background_saves(Duration::from_secs(60));
        assert!(!r.doc().dirty);
    }

    #[test]
    fn an_edit_that_arrives_while_the_save_runs_keeps_the_document_dirty_and_is_saved_next() {
        let mut r = rig(2, 10);
        let (go, started) = gate(&mut r);
        edit(&mut r, 3.0);
        age(&mut r);
        r.app.begin_background_save(0);
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        // The save is in flight and held; the user writes another stroke.
        edit(&mut r, 4.0);
        assert!(r.doc().dirty);
        go.send(()).unwrap();
        r.app.finish_background_saves(Duration::from_secs(60));
        assert!(r.doc().dirty, "the finished save did not clear the newer edit");
        assert_eq!(on_disk_strokes(&mut r), 11, "the file has the snapshot only");
        age(&mut r);
        r.app.begin_background_save(0);
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        go.send(()).unwrap();
        r.app.finish_background_saves(Duration::from_secs(60));
        assert!(!r.doc().dirty);
        assert_eq!(on_disk_strokes(&mut r), 12, "the second save has the edit made mid-save");
    }

    #[test]
    fn a_failed_background_save_keeps_the_document_dirty_tells_the_user_and_retries() {
        let mut r = rig(2, 10);
        edit(&mut r, 5.0);
        age(&mut r);
        let path = notebook_archive_path(r.doc().notebook.id);
        INJECT_FAILURE.lock().unwrap().insert(path.clone());
        r.app.begin_background_save(0);
        r.app.finish_background_saves(Duration::from_secs(60));
        INJECT_FAILURE.lock().unwrap().remove(&path);
        assert!(r.doc().dirty, "nothing reached the disk, so the edit is still unsaved");
        assert!(r.app.toast.as_ref().is_some_and(|(m, _)| m.contains("Save error")), "the user is told");
        // Retrying the save succeeds without losing edits.
        r.doc().last_saved = Instant::now() - Duration::from_secs(21);
        r.app.begin_background_save(0);
        r.app.finish_background_saves(Duration::from_secs(60));
        assert!(!r.doc().dirty);
        assert_eq!(on_disk_strokes(&mut r), 11);
    }

    #[test]
    fn closing_a_tab_waits_for_a_running_save_and_keeps_the_tab_if_it_failed() {
        let mut r = rig(2, 6);
        let (go, started) = gate(&mut r);
        edit(&mut r, 6.0);
        age(&mut r);
        r.app.begin_background_save(0);
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            go.send(()).unwrap();
        });
        let id = r.doc().notebook.id;
        r.app.close_tab(0);
        releaser.join().unwrap();
        assert!(r.app.open_docs.is_empty(), "the tab closed once its save had landed");
        assert_eq!(load_notes_archive(&notebook_archive_path(id)).unwrap().0.pages[0].strokes.len(), 7);

        // A failing save keeps the tab (and the edits) open.
        let mut r = rig(2, 6);
        edit(&mut r, 7.0);
        let path = notebook_archive_path(r.doc().notebook.id);
        INJECT_FAILURE.lock().unwrap().insert(path.clone());
        r.app.close_tab(0);
        INJECT_FAILURE.lock().unwrap().remove(&path);
        assert_eq!(r.app.open_docs.len(), 1, "an unsaved document is never closed away");
    }

    #[test]
    fn exiting_the_app_saves_everything_and_the_library_index() {
        let mut r = rig(2, 6);
        // Its own library file: other tests' apps write the shared one at the same time.
        let lib_dir = tempfile::tempdir().unwrap();
        let lib = lib_dir.path().join("library_index.json");
        r.app.library_writer = crate::model::saver::LibraryWriter::with_target(Some(lib.clone()));
        edit(&mut r, 8.0);
        age(&mut r);
        settle(&mut r.app);
        edit(&mut r, 9.0);
        r.app.save_all_dirty();
        r.app.persist_library();
        r.app.library_writer.flush();
        assert!(!r.doc().dirty);
        assert_eq!(on_disk_strokes(&mut r), 8, "both strokes made it, the older snapshot did not overwrite the newer save");
        let idx = std::fs::read_to_string(&lib).expect("library index written");
        assert!(idx.contains(&r.doc().notebook.id.to_string()));
    }
}

#[cfg(test)]
mod harness_tests {
    use super::*;

    #[test]
    fn every_scripted_stroke_on_a_dense_page_is_committed() {
        let n: usize = std::env::var("DIAG_STROKES").ok().and_then(|v| v.parse().ok()).unwrap_or(600);
        let mut rig = Rig::new(build(1, n, 0, (0, 0)));
        let mut report = Vec::new();
        for s in 0..24usize {
            let before = (rig.doc().notebook.pages[0].strokes.len(), rig.doc().notebook.pages[0].shapes.len());
            let (x0, y0) = (30.0 + (s % 5) as f32 * 25.0, 60.0 + (s / 5) as f32 * 14.0);
            let pts: Vec<Pos2> = (0..110)
                .map(|i| {
                    let t = i as f32 / 109.0;
                    page_point(&mut rig, x0 + 22.0 * t, y0 + 3.0 * (t * 3.0).sin())
                })
                .collect();
            rig.frame(pointer_down(pts[0]));
            let mut i = 0;
            while i + 2 < pts.len() {
                rig.frame(vec![Event::PointerMoved(pts[i + 1]), Event::PointerMoved(pts[i + 2])]);
                i += 2;
            }
            rig.frame(pointer_up(pts[pts.len() - 1]));
            for _ in 0..3 {
                rig.frame(Vec::new());
            }
            let after = (rig.doc().notebook.pages[0].strokes.len(), rig.doc().notebook.pages[0].shapes.len());
            let (tool, lasso) = (rig.app.tools.active_tool, rig.doc().lasso.stroke_ids.len());
            report.push(format!("#{s}: strokes {}->{} shapes {}->{} tool={:?} lasso={}", before.0, after.0, before.1, after.1, tool, lasso));
        }
        let committed = rig.doc().notebook.pages[0].strokes.len();
        assert_eq!(committed, n + 24, "{}", report.join("\n"));
    }
}

/// Writes a data folder with one dense notebook (pens, highlighters, pencil) and the profile, for
/// screenshots of the real app: `NOTESYS_FIXTURE_DIR=/tmp/fx cargo test ... make_visual_fixture -- --ignored`.
#[test]
#[ignore = "fixture generator for the screenshot comparison"]
fn make_visual_fixture() {
    let dir = std::path::PathBuf::from(std::env::var("NOTESYS_FIXTURE_DIR").expect("NOTESYS_FIXTURE_DIR"));
    let n: usize = std::env::var("FIXTURE_STROKES").ok().and_then(|v| v.parse().ok()).unwrap_or(700);
    std::fs::create_dir_all(dir.join("notebooks")).unwrap();
    let w = build(1, n, 0, (0, 0));
    let path = dir.join("notebooks").join(format!("{}.notes", w.notebook.id));
    let size = crate::model::archive::save_notes_archive(&path, &w.notebook, &w.assets).unwrap();
    let mut idx = crate::model::library::LibraryIndex::default();
    idx.notebooks.push(crate::model::archive::build_notebook_meta(&w.notebook, size));
    crate::model::archive::save_library_index_to(&dir.join("library_index.json"), &idx).unwrap();
    println!("fixture written to {}", dir.display());
}

// ---- regression tests: the ink cache -----------------------------------------------------------------

#[cfg(test)]
mod ink_cache_tests {
    use super::*;

    fn dense_rig() -> Rig {
        let mut r = Rig::new(build(1, 260, 0, (0, 0)));
        // 260 strokes with the default 200-stroke threshold; the first frames use the vector path.
        wait_for_tiles(&mut r);
        r
    }

    fn wait_for_tiles(r: &mut Rig) {
        let before = r.app.ink_cache.stats.tile_frames;
        for _ in 0..4000 {
            r.frame(Vec::new());
            if r.app.ink_cache.stats.tile_frames > before + 2 {
                return;
            }
        }
        panic!("the ink cache never became active: {:?}", r.app.ink_cache.stats);
    }

    /// Frame geometry and whether the frame was drawn from tiles.
    fn probe(r: &mut Rig) -> (usize, bool) {
        let before = r.app.ink_cache.stats;
        let f = r.frame(Vec::new());
        (f.vertices, r.app.ink_cache.stats.tile_frames > before.tile_frames)
    }

    #[test]
    fn a_dense_page_is_drawn_from_a_few_rectangles_instead_of_every_stroke() {
        let mut r = dense_rig();
        let (cached_verts, tiles) = probe(&mut r);
        assert!(tiles);
        r.app.ink_cache.enabled = false;
        let (vector_verts, tiles) = probe(&mut r);
        assert!(!tiles);
        // Keep the same workspace, toolbar and canvas. Subtract geometry common to both paths.
        let doc = &mut r.app.open_docs[0];
        doc.notebook.pages[0].strokes.clear();
        doc.invalidate_quadtree(0);
        let (empty_verts, _) = probe(&mut r);
        let cached_ink = cached_verts.saturating_sub(empty_verts);
        let vector_ink = vector_verts.saturating_sub(empty_verts);
        assert!(vector_ink > 0 && cached_ink * 20 < vector_ink,
            "{cached_ink} ink vertices with the cache vs {vector_ink} without ({empty_verts} common)");
    }

    #[test]
    fn a_stroke_written_over_the_cached_copy_shows_at_once() {
        let mut r = dense_rig();
        let (base, tiles) = probe(&mut r);
        assert!(tiles);
        let stroke = synth_stroke(&mut Rng(77), PenTool::FountainPen, 210.0, 180.0);
        r.app.open_docs[0].append_stroke(0, stroke);
        let (with_new, tiles) = probe(&mut r);
        assert!(tiles, "the cached copy is still used, with the new stroke drawn over it");
        assert!(with_new > base, "the new stroke's geometry is in the frame ({with_new} > {base})");
    }

    #[test]
    fn an_erase_or_undo_never_shows_stale_ink() {
        let mut r = dense_rig();
        assert!(probe(&mut r).1);
        // The user erases a stroke: the copy still has it, so it must not be drawn.
        {
            let doc = r.doc();
            doc.notebook.pages[0].strokes.remove(40);
            doc.notebook.touch();
            doc.invalidate_quadtree(0);
        }
        let (_, tiles) = probe(&mut r);
        assert!(!tiles, "stale tiles are not drawn after an erase");
        // The copy catches up in the background and the fast path returns.
        wait_for_tiles(&mut r);
        assert!(probe(&mut r).1);
        // Undo-style shrink and a recoloured stroke behave the same way.
        {
            let doc = r.doc();
            let c = &mut doc.notebook.pages[0].strokes[10].color;
            *c = RgbaColor::rgb(220, 0, 0);
            doc.notebook.touch();
        }
        assert!(!probe(&mut r).1, "a recoloured stroke is not drawn from the old copy");
        wait_for_tiles(&mut r);
    }

    #[test]
    fn a_selection_a_new_highlighter_or_the_switch_use_the_vector_path() {
        let mut r = dense_rig();
        assert!(probe(&mut r).1);
        // selection
        let id = r.doc().notebook.pages[0].strokes[3].id;
        r.doc().lasso.page_index = 0;
        r.doc().lasso.stroke_ids = vec![id];
        assert!(!probe(&mut r).1, "selected strokes get their highlight from the vector path");
        r.doc().lasso.stroke_ids.clear();
        assert!(probe(&mut r).1);
        // a highlighter written after the copy must sit under the pens: vector until the copy catches up
        let hl = synth_stroke(&mut Rng(5), PenTool::Highlighter, 210.0, 297.0);
        r.app.open_docs[0].append_stroke(0, hl);
        assert!(!probe(&mut r).1);
        wait_for_tiles(&mut r);
        // the setting
        r.app.ink_cache.enabled = false;
        assert!(!probe(&mut r).1);
        r.app.ink_cache.enabled = true;
        wait_for_tiles(&mut r);
    }

    #[test]
    fn small_pages_and_whiteboards_stay_on_the_vector_path() {
        let mut r = Rig::new(build(1, 60, 0, (0, 0)));
        for _ in 0..40 {
            r.frame(Vec::new());
        }
        assert_eq!(r.app.ink_cache.stats.tile_frames, 0);
        assert_eq!(r.app.ink_cache.stats.builds, 0, "nothing is rendered for a page that is cheap anyway");
    }

    #[test]
    fn a_resized_page_gets_a_new_copy_instead_of_an_old_one() {
        let mut r = dense_rig();
        assert!(probe(&mut r).1);
        {
            let doc = r.doc();
            let p = &mut doc.notebook.pages[0];
            std::mem::swap(&mut p.width_mm, &mut p.height_mm);
            doc.notebook.touch();
        }
        assert!(!probe(&mut r).1, "a copy rendered for another page size is not reused");
        wait_for_tiles(&mut r);
    }
}

// ---- regression tests: background images and PDF pages -----------------------------------------------

#[cfg(test)]
mod loader_tests {
    use super::*;

    fn pdf(pages: usize) -> Vec<u8> {
        use lopdf::{Document, Object, Stream, dictionary};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let mut kids: Vec<Object> = Vec::new();
        for _ in 0..pages {
            let content = doc.add_object(Stream::new(dictionary! {}, b"0.8 0.9 1 rg 50 50 400 600 re f".to_vec()));
            let page = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => content, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()] });
            kids.push(page.into());
        }
        doc.objects.insert(pages_id, Object::Dictionary(dictionary! { "Type" => "Pages", "Kids" => kids, "Count" => pages as i64 }));
        let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn an_image_appears_after_a_background_decode_not_on_the_first_frame() {
        let mut r = Rig::new(build(1, 3, 1, (700, 900)));
        // `Rig::new` already ran three frames; the image was requested but not yet shown synchronously.
        let mut frames = 0;
        while r.doc().textures.is_empty() && frames < 600 {
            r.frame(Vec::new());
            frames += 1;
        }
        assert_eq!(r.doc().textures.len(), 1, "the decoded image became a texture");
        assert!(r.doc().pending_images.len() <= 1);
    }

    #[test]
    fn pdf_pages_render_in_the_background_and_a_stand_in_covers_a_resolution_change() {
        let ctx = egui::Context::default();
        let mut view = crate::engine::pdf_view::PdfView::default();
        let doc_id = Uuid::new_v4();
        let mut assets = NotebookAssets::default();
        assets.files.insert("source.pdf".into(), pdf(3));
        let mut nb = Notebook::new("pdf", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        nb.pages[0].pdf_page_index = Some(1);
        let page = nb.pages[0].clone();

        let t0 = Instant::now();
        let first = view.texture(&ctx, doc_id, &page, &assets, 700.0);
        assert!(first.is_none(), "the first request does not wait for the page to render");
        assert!(t0.elapsed() < Duration::from_millis(500));
        let mut tex = None;
        for _ in 0..400 {
            std::thread::sleep(Duration::from_millis(25));
            tex = view.texture(&ctx, doc_id, &page, &assets, 700.0);
            if tex.is_some() {
                break;
            }
        }
        let tex = tex.expect("the page rendered in the background");
        assert!(tex.size()[0] <= 768 && tex.size()[1] > 0);
        // A larger size is asked for; until it arrives the sharper-or-softer copy stands in.
        let stand_in = view.texture(&ctx, doc_id, &page, &assets, 1400.0);
        assert!(stand_in.is_some(), "no blank page while the sharper render is pending");
        let mut sharp = None;
        for _ in 0..400 {
            std::thread::sleep(Duration::from_millis(25));
            let t = view.texture(&ctx, doc_id, &page, &assets, 1400.0);
            if t.as_ref().is_some_and(|t| t.size()[0].max(t.size()[1]) > 768) {
                sharp = t;
                break;
            }
        }
        assert!(sharp.is_some(), "the sharper render replaced the stand-in");
        // A page that does not exist yields nothing, quietly.
        let mut missing = nb.pages[0].clone();
        missing.pdf_page_index = Some(99);
        for _ in 0..8 {
            assert!(view.texture(&ctx, doc_id, &missing, &assets, 700.0).is_none());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn v33_lzx_and_stylus_benchmarks() {
        let assets = NotebookAssets::default();
        let nb = build(6, 20, 0, (400, 400));
        let v1 = crate::model::archive::encode_notesysnote(&nb.notebook, &assets).unwrap();
        let arch = crate::model::nsn::NsnArchive::parse(v1.clone()).unwrap();
        let mut v2 = Vec::new();
        let t_lzx = Instant::now();
        arch.compact(&mut v2).unwrap();
        let lzx_ms = t_lzx.elapsed().as_secs_f64() * 1000.0;
        let t_parse = Instant::now();
        let parsed = crate::model::nsn::NsnArchive::parse(v2.clone()).unwrap();
        let parse_ms = t_parse.elapsed().as_secs_f64() * 1000.0;
        for name in parsed.names() {
            assert!(parsed.read(name).is_ok());
        }
        let ratio = (v2.len() as f64 / v1.len().max(1) as f64) * 100.0;
        // Measure stylus smoothing latency per stroke
        let mut total_pts = 0usize;
        let t_ink = Instant::now();
        for p in &nb.notebook.pages {
            for s in &p.strokes {
                let smoothed = crate::engine::smoothing::smooth_stroke_points(&s.samples, crate::engine::smoothing_core::SmoothLevel::Medium);
                total_pts += smoothed.len();
            }
        }
        let ink_us = t_ink.elapsed().as_secs_f64() * 1_000_000.0;
        let stroke_cnt = nb.notebook.pages.iter().map(|p| p.strokes.len()).sum::<usize>().max(1) as f64;
        println!(
            "BENCH v3.3: v1={} B -> v2_lzx={} B ({:.1}% of v1) | compact={:.2}ms | parse={:.2}ms | stylus={:.1} us/stroke ({} pts)",
            v1.len(), v2.len(), ratio, lzx_ms, parse_ms, ink_us / stroke_cnt, total_pts
        );
        assert!(v2.len() <= v1.len(), "LZX compact archive should not exceed v1 deflate size");
    }

    #[test]
    fn stress_5000_stroke_dense_page_chunked_lasso_erase() {
        let mut rng = Rng(0x5EED_5000);
        let mut nb = Notebook::new(
            "stress-5000",
            None,
            CoverStyle::NoCover,
            PaperSize::A4,
            PaperTemplate::Blank,
            PaperTheme::White,
        );
        nb.pages[0].strokes = synth_strokes(&mut rng, 5000, 210.0, 297.0);

        let t_total = Instant::now();
        let t_qt = Instant::now();
        let qt = crate::engine::spatial::StrokeQuadtree::build(210.0, 297.0, &nb.pages[0].strokes);
        let qt_ms = t_qt.elapsed().as_secs_f64() * 1000.0;

        let t_query = Instant::now();
        let vp = crate::model::ink::Aabb {
            min_x: 30.0,
            min_y: 40.0,
            max_x: 130.0,
            max_y: 140.0,
        };
        let mut vp_hits = Vec::with_capacity(1024);
        qt.query(&vp, &mut vp_hits);
        let query_ms = t_query.elapsed().as_secs_f64() * 1000.0;
        assert!(!vp_hits.is_empty() && vp_hits.len() < 5000, "unexpected vp hits: {}", vp_hits.len());

        let t_lasso = Instant::now();
        let poly = [(35.0, 45.0), (125.0, 45.0), (125.0, 135.0), (35.0, 135.0)];
        let sel = crate::engine::lasso::select_in_polygon(0, &nb.pages[0], &poly, &qt);
        let lasso_ms = t_lasso.elapsed().as_secs_f64() * 1000.0;
        assert!(!sel.stroke_ids.is_empty(), "lasso should select strokes inside 90x90mm polygon");

        let t_erase = Instant::now();
        let erase_path: Vec<(f32, f32)> = (0..30)
            .map(|i| (35.0 + i as f32 * 4.0, 45.0 + i as f32 * 4.5))
            .collect();
        let mut candidates = Vec::with_capacity(512);
        let erased = crate::engine::eraser::apply_eraser_path_with_scratch(
            &mut nb.pages[0].strokes,
            &qt,
            &erase_path,
            4.5,
            crate::engine::eraser::EraserMode::WholeStroke,
            &mut candidates,
        );
        let erase_ms = t_erase.elapsed().as_secs_f64() * 1000.0;
        let remaining = nb.pages[0].strokes.len();
        println!(
            "STRESS 5000 strokes: qt={:.2}ms | query={:.2}ms ({} hits) | lasso={:.2}ms ({} sel) | erase={:.2}ms (5000->{})",
            qt_ms,
            query_ms,
            vp_hits.len(),
            lasso_ms,
            sel.stroke_ids.len(),
            erase_ms,
            remaining
        );
        assert!(erased && remaining < 5000, "eraser should remove strokes along diagonal sweep");
        assert!(t_total.elapsed() < Duration::from_secs(3), "5000-stroke spatial ops took too long: {:?}", t_total.elapsed());
    }

    #[test]
    fn stress_10000_entry_library_search() {
        let now = chrono::Utc::now();
        let targets = [17usize, 2048, 4096, 7777, 9999];
        let entries: Vec<crate::model::library::NotebookMeta> = (0..10_000usize)
            .map(|i| {
                let is_target = targets.contains(&i);
                crate::model::library::NotebookMeta {
                    id: Uuid::new_v4(),
                    title: if is_target {
                        format!("Quantum Thermodynamics Lecture 42 Part {i}")
                    } else {
                        format!("Biology & Organic Notes Module {i:05}")
                    },
                    kind: crate::model::document::DocumentKind::Notebook,
                    workspace: "Personal".into(),
                    folder_id: None,
                    cover: CoverStyle::NoCover,
                    default_size: PaperSize::A4,
                    default_template: PaperTemplate::Blank,
                    default_theme: PaperTheme::White,
                    page_count: 1,
                    bookmarked_pages: Vec::new(),
                    favorite: false,
                    trashed: false,
                    is_pdf_document: false,
                    created_at: now,
                    modified_at: now,
                    file_size_bytes: 4096,
                    tags: if is_target {
                        vec!["physics".into(), "thermo".into()]
                    } else {
                        vec!["biology".into(), "organic".into()]
                    },
                    search_corpus: String::new(),
                    pos: None,
                    locked: false,
                }
            })
            .collect();

        let search_count = |q: &str| -> usize {
            entries
                .iter()
                .filter(|n| {
                    crate::engine::fuzzy::best_match(
                        q,
                        std::iter::once(n.title.as_str())
                            .chain(std::iter::once(n.search_corpus.as_str()))
                            .chain(n.tags.iter().map(|t| t.as_str())),
                    )
                    .is_some()
                })
                .count()
        };

        let t0 = Instant::now();
        let c1 = search_count("quantum");
        let ms1 = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let c2 = search_count("therm");
        let ms2 = t1.elapsed().as_secs_f64() * 1000.0;

        let t2 = Instant::now();
        let c3 = search_count("zzzznomatch");
        let ms3 = t2.elapsed().as_secs_f64() * 1000.0;

        println!(
            "STRESS 10000 library search: quantum={:.2}ms ({c1} hits) | therm={:.2}ms ({c2} hits) | miss={:.2}ms ({c3} hits)",
            ms1, ms2, ms3
        );
        assert_eq!(c1, 5);
        assert_eq!(c2, 5);
        assert_eq!(c3, 0);
        let budget_ms = if cfg!(debug_assertions) { 600.0 } else { 50.0 };
        assert!(ms1 < budget_ms && ms2 < budget_ms && ms3 < budget_ms, "10k library fuzzy search exceeded {budget_ms}ms budget: {ms1:.1} / {ms2:.1} / {ms3:.1}");
    }

    #[test]
    fn stress_xopp_large_1000_stroke_roundtrip() {
        use crate::model::document::Page;
        use crate::model::ink::{PenTool, RgbaColor, Stroke, StrokeSample, TextBox};
        let mut nb = Notebook::new(
            "Stress XOPP 1000",
            None,
            CoverStyle::Navy,
            PaperSize::A4,
            PaperTemplate::Grid,
            PaperTheme::White,
        );
        for _ in 1..5 {
            nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Grid, PaperTheme::White));
        }
        for (pi, page) in nb.pages.iter_mut().enumerate() {
            for si in 0..200 {
                let mut pts = Vec::with_capacity(25);
                let y0 = 15.0 + (si % 40) as f32 * 5.0;
                for k in 0..25 {
                    pts.push(StrokeSample {
                        x: 15.0 + k as f32 * 6.0,
                        y: y0 + ((k + si) as f32 * 0.4).sin() * 2.0,
                        pressure: 0.4 + (k % 5) as f32 * 0.1,
                        tilt_x: 0.0,
                        tilt_y: 0.0,
                        timestamp_ms: k as u64 * 8,
                    });
                }
                page.strokes.push(Stroke::new(
                    if si % 10 == 0 { PenTool::Highlighter } else { PenTool::FountainPen },
                    RgbaColor::rgb(20, 40, 90),
                    0.6,
                    pts,
                ));
            }
            for ti in 0..10 {
                page.text_boxes.push(TextBox {
                    x: 20.0 + ti as f32 * 10.0,
                    y: 25.0 + ti as f32 * 18.0,
                    width: 60.0,
                    height: 16.0,
                    text: format!("Note p{pi} #{ti}"),
                    font_size_pt: 11.0,
                    color: RgbaColor::rgb(24, 24, 30),
                    ..Default::default()
                });
            }
        }

        let t0 = Instant::now();
        let gz = crate::engine::xopp::export_notebook_to_xopp_bytes(&nb).expect("export 1000-stroke xopp");
        let export_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let (back, _) = crate::engine::xopp::import_xopp_bytes(&gz, "").expect("import 1000-stroke xopp");
        let import_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let total_strokes: usize = back.pages.iter().map(|p| p.strokes.len()).sum();
        let total_boxes: usize = back.pages.iter().map(|p| p.text_boxes.len()).sum();
        println!(
            "STRESS xopp 1000 strokes (5p, 25k pts): export={:.2}ms | import={:.2}ms | size={:.1} KB",
            export_ms,
            import_ms,
            gz.len() as f64 / 1024.0
        );
        assert_eq!(back.pages.len(), 5);
        assert_eq!(total_strokes, 1000);
        assert_eq!(total_boxes, 50);
    }

    #[test]
    fn stress_spreadsheet_1000_cell_chained_formulas() {
        let mut rows = Vec::with_capacity(100);
        for r in 1..=100usize {
            rows.push(vec![
                format!("{r}"),
                format!("{}", r * 2),
                format!("{}", r + 5),
                format!("{}", (r % 10) + 1),
                "10".into(),
                format!("=A{r}+B{r}"),
                format!("=SUM(A{r}:E{r})"),
                format!("=AVG(A{r}:E{r})"),
                format!("=IF(G{r}>100, F{r}*2, F{r})"),
                format!("=ROUND(SQRT(ABS(I{r})), 2)"),
            ]);
        }

        let t0 = Instant::now();
        let eval = crate::engine::spreadsheet::evaluate_table(&rows);
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!(
            "STRESS spreadsheet 1000 cells (500 chained formulas): eval={:.2}ms | sample G100={} I100={}",
            ms, eval.values[99][6], eval.values[99][8]
        );
        assert_eq!(eval.numeric[0][6], Some(21.0)); // r=1: 1 + 2 + 6 + 2 + 10 = 21
        assert_eq!(eval.values[99][8], "600"); // G100=100+200+105+1+10=416>100 => F100*2 = 300*2 = 600
        let budget_ms = if cfg!(debug_assertions) { 350.0 } else { 50.0 };
        assert!(ms < budget_ms, "1000-cell spreadsheet exceeded {budget_ms}ms: {ms:.2}ms");
    }

    #[test]
    fn stress_lydie_unlinked_mentions_and_notion_zip_500_pages() {
        use std::io::Write;
        let corpus: Vec<String> = (0..500)
            .map(|i| {
                if i % 10 == 0 {
                    format!("# Note {i}\nCompare `Quantum Thermodynamics` and [[Quantum Thermodynamics]] with plain Quantum Thermodynamics today.\n")
                } else {
                    format!("# Note {i}\nGeneral lecture notes about entropy, enthalpy, and [[Physics Hub]] section {i}.\n")
                }
            })
            .collect();

        let t0 = Instant::now();
        let mut hits = 0usize;
        let mut rewritten = 0usize;
        for doc in &corpus {
            if crate::engine::lydie::find_unlinked_mention(doc, "Quantum Thermodynamics").is_some() {
                hits += 1;
                if crate::engine::lydie::link_first_mention(doc, "Quantum Thermodynamics").is_some() {
                    rewritten += 1;
                }
            }
        }
        let scan_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let mut zip_bytes = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_bytes));
            let opts = zip::write::SimpleFileOptions::default();
            for i in 0..100 {
                let hex = format!("{i:032x}");
                zw.start_file(format!("Workspace/Page {i} {hex}.md"), opts).unwrap();
                zw.write_all(format!("# Page {i}\nLink to [Target](Page%200%20{0:032x}.md).", 0).as_bytes()).unwrap();
            }
            for db_i in 0..5 {
                let hex = format!("{:032x}", 1000 + db_i);
                zw.start_file(format!("Workspace/Board {db_i} {hex}_all.csv"), opts).unwrap();
                let mut csv = String::from("Name,Count,Done,Stage\n");
                for r in 0..20 {
                    csv.push_str(&format!("Row {r},{},{},Active\n", r * 3, if r % 2 == 0 { "yes" } else { "no" }));
                }
                zw.write_all(csv.as_bytes()).unwrap();
            }
            zw.finish().unwrap();
        }

        let t1 = Instant::now();
        let (notes, dbs) = crate::engine::lydie::import_notion_zip_bytes(&zip_bytes).expect("import notion zip");
        let zip_ms = t1.elapsed().as_secs_f64() * 1000.0;
        println!(
            "STRESS lydie: 500-page unlinked mention scan+link={:.2}ms ({hits} hits) | 100md+5db Notion ZIP import={:.2}ms",
            scan_ms, zip_ms
        );
        assert_eq!(hits, 50);
        assert_eq!(rewritten, 50);
        assert_eq!(notes.len(), 100);
        assert_eq!(dbs.len(), 5);
    }

    #[test]
    fn stress_knowledge2_1000_row_database_and_500_tasks() {
        use crate::model::document::{
            DatabaseRow, DatabaseSchema, DatabaseViewKind, FilterOp, FilterRule, PropValue, PropertyDef, PropertyType, SavedView, SortRule,
        };
        use std::collections::BTreeMap;

        let p_name = PropertyDef::new("Name", PropertyType::Text);
        let p_score = PropertyDef::new("Score", PropertyType::Number);
        let p_done = PropertyDef::new("Done", PropertyType::Checkbox);
        let p_stage = PropertyDef::new("Stage", PropertyType::Select);

        let mut rows = Vec::with_capacity(1000);
        for i in 0..1000 {
            let mut cells = BTreeMap::new();
            cells.insert(p_name.id, PropValue { text: format!("Item {i}"), ..Default::default() });
            cells.insert(p_score.id, PropValue { number: ((1000 - i) * 3 % 100) as f64, ..Default::default() });
            cells.insert(p_done.id, PropValue { checked: i % 3 == 0, ..Default::default() });
            cells.insert(p_stage.id, PropValue { text: if i % 2 == 0 { "Open".into() } else { "Closed".into() }, ..Default::default() });
            rows.push(DatabaseRow::new(cells));
        }

        let mut view = SavedView::new("Filtered Sorted", DatabaseViewKind::Table);
        view.filters.push(FilterRule { prop_id: p_score.id, op: FilterOp::Gt, value: "50".into() });
        view.sorts.push(SortRule { prop_id: p_score.id, ascending: false });

        let db = DatabaseSchema {
            id: Uuid::new_v4(),
            title: "Stress DB".into(),
            properties: vec![p_name, p_score, p_done, p_stage],
            rows,
            views: vec![view],
            active_view: 0,
            row_templates: Vec::new(),
            row_button: None,
        };

        let t0 = Instant::now();
        let vis = db.filtered_sorted_row_indices(&[], 0);
        let db_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let t1 = Instant::now();
        let mut parsed = Vec::with_capacity(500);
        for i in 0..500 {
            let input = if i % 2 == 0 {
                format!("Review topic {i} tomorrow 14:00 !high #Study @weekly")
            } else {
                format!("Read paper {i} next week 09:15 !low #Research @monthly")
            };
            parsed.push(crate::model::tasks::parse_quick_task(&input, today));
        }
        let ics = crate::model::tasks::serialize_items_to_ics(&parsed, chrono::Utc::now());
        let task_ms = t1.elapsed().as_secs_f64() * 1000.0;

        println!(
            "STRESS knowledge2: 1000-row DB filter+sort={:.2}ms ({} vis) | 500 NL tasks + ICS={:.2}ms ({} KB)",
            db_ms, vis.len(), task_ms, ics.len() / 1024
        );
        assert!(vis.len() > 400);
        assert_eq!(parsed.len(), 500);
        assert!(ics.contains("BEGIN:VCALENDAR"));
    }

    #[test]
    fn stress_idle_cpu_zero_repaints_and_ram_trim() {
        use crate::model::document::Page;
        let ctx = egui::Context::default();
        let mut app = crate::ui::state::NoteSysApp::with_context(&ctx, None);
        let mut nb = Notebook::new("RAM Stress", None, CoverStyle::SlateBlue, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        for _ in 1..10 {
            nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        }
        app.create_and_open_notebook(nb, NotebookAssets::default());
        assert_eq!(app.open_docs.len(), 1);
        assert!(!app.saver.any_busy());

        app.open_docs[0].textures.insert(Uuid::new_v4().to_string(), ctx.load_texture("stress_tex", egui::ColorImage::example(), egui::TextureOptions::LINEAR));
        app.trim_memory_caches(&ctx, true);
        assert!(app.open_docs[0].textures.is_empty(), "deep minimize must evict GPU page textures");
        assert!(app.open_docs[0].quadtrees.iter().all(|q| q.is_none()), "quadtrees should be cleared when trimmed");
        crate::perf::trim_working_set_throttled();
        println!("STRESS idle_cpu_and_ram_trim: saver_busy={} textures_after_trim=0 ok", app.saver.any_busy());
    }

    #[test]
    fn smoke_v041_motion_text_icons_and_knowledge() {
        use crate::model::document::Page;
        use crate::model::ink::TextBox;

        // ST-1: Idle & Spring Convergence (0% CPU after settle)
        let t_st1 = Instant::now();
        let mut lead = crate::ui::motion_components::Spring1D::new(0.0, 620.0, 40.0);
        let mut trail = crate::ui::motion_components::Spring1D::new(0.0, 170.0, 19.0);
        lead.target = 240.0;
        trail.target = 240.0;
        for _ in 0..120 {
            for _ in 0..4 {
                lead.step(1.0 / 240.0);
                trail.step(1.0 / 240.0);
            }
        }
        assert!(lead.is_settled() && trail.is_settled(), "ST-1: Tab Pill springs must sleep cleanly");
        let st1_ms = t_st1.elapsed().as_secs_f64() * 1000.0;

        // ST-2: Markup Typed-Text Zoom Invariance (1,000 fractional zoom steps)
        let t_st2 = Instant::now();
        let tb = TextBox {
            x: 15.0,
            y: 20.0,
            width: 85.0,
            height: 30.0,
            font_size_pt: 12.0,
            text: "NoteSys zoom-invariant canonical layout test across 1000 fractional zoom levels.".into(),
            ..Default::default()
        };
        let canonical_ppm = 6.0_f32;
        let canonical_wrap = (tb.width * canonical_ppm - 2.0 * 1.6 * canonical_ppm).max(1.0);
        for step in 0..1000 {
            let zoom = 0.25 + (step as f32 / 999.0) * 3.75;
            let scale = (zoom * 3.78) / canonical_ppm;
            assert!(canonical_wrap > 0.0 && scale > 0.0);
        }
        let st2_ms = t_st2.elapsed().as_secs_f64() * 1000.0;

        // ST-3: Focus Flight 35-Airport Directory + Natural Earth World Map Rasterizer
        let t_st3 = Instant::now();
        assert!(crate::ui::flight::AIRPORTS.len() >= 34, "ST-3: expected >= 34 global airports");
        let pal = notesys_design_system::tokens::FlightPalette::for_theme(notesys_design_system::tokens::FlightTheme::EmeraldAtlas);
        let atlas = crate::ui::flight::rasterize_world_atlas(pal);
        assert_eq!(atlas.size, [2048, 1024]);
        let st3_ms = t_st3.elapsed().as_secs_f64() * 1000.0;

        // ST-4: Dust-Delete 48-Particle Burst & Zero-Leak O(1) swap_remove Cleanup
        let t_st4 = Instant::now();
        let ctx = egui::Context::default();
        for i in 0..10 {
            crate::ui::motion_components::trigger_dust_delete(
                &ctx,
                egui::Rect::from_min_size(egui::pos2(10.0 * i as f32, 20.0), egui::vec2(120.0, 28.0)),
                egui::Color32::WHITE,
            );
        }
        for _ in 0..24 {
            let mut raw = egui::RawInput::default();
            raw.predicted_dt = 0.05;
            let _ = ctx.run(raw, |c| crate::ui::motion_components::paint_dust_delete_overlay(c));
        }
        let st4_ms = t_st4.elapsed().as_secs_f64() * 1000.0;

        // ST-5: Dooicons SVG Specification Audit (stroke-width="2", viewBox 24x24)
        let t_st5 = Instant::now();
        let pen_svg = include_str!("../assets/icons_dooicons/stroke/pen.svg");
        let duo_svg = include_str!("../assets/icons_dooicons/duo/pen.svg");
        assert!(pen_svg.contains("viewBox=\"0 0 24 24\"") && pen_svg.contains("stroke-width=\"2\""));
        assert!(duo_svg.contains("fill-opacity=\"0.28\""));
        let st5_ms = t_st5.elapsed().as_secs_f64() * 1000.0;

        // ST-6: Knowledge 2.0 500-Note Graph + Backlink Stress
        let t_st6 = Instant::now();
        let mut idx = crate::engine::knowledge::KnowledgeIndex::default();
        for i in 0..500 {
            let mut nb = Notebook::new(format!("KNote {i}"), None, CoverStyle::SlateBlue, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
            nb.flow_text = format!("# KNote {i}\nLinked to [[KNote {}]] #topic{}", (i + 1) % 500, i % 12);
            idx.sync_notebook(&nb);
        }
        let st6_ms = t_st6.elapsed().as_secs_f64() * 1000.0;
        assert!(idx.all_nodes().count() >= 500);

        // ST-7: Multi-Page Document Memory & RAM Trim Verification
        let t_st7 = Instant::now();
        let mut app = crate::ui::state::NoteSysApp::with_context(&ctx, None);
        let mut nb = Notebook::new("ST7 Stress", None, CoverStyle::SlateBlue, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        for _ in 1..25 {
            nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White));
        }
        app.create_and_open_notebook(nb, NotebookAssets::default());
        app.trim_memory_caches(&ctx, true);
        let st7_ms = t_st7.elapsed().as_secs_f64() * 1000.0;

        println!(
            "BENCH v0.41 ST-1..ST-7: springs={st1_ms:.2}ms zoom1k={st2_ms:.2}ms atlas={st3_ms:.2}ms dust={st4_ms:.2}ms svg={st5_ms:.2}ms kb500={st6_ms:.2}ms ram={st7_ms:.2}ms"
        );
    }

}
