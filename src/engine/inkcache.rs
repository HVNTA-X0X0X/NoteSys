//! The worker side of the ink cache: what makes a rendered copy of a page's ink still valid, and the
//! background job that renders it. A page with thousands of strokes costs millions of vertices to
//! draw every frame; rendered once into tiles it costs a few textured rectangles. The vector path
//! stays the source of truth: a cached copy is only drawn while it provably matches the page.
//!
//! * A copy records a fingerprint per stroke (identity of its sample data, colour, width, tool). It
//!   is valid for a page whose first strokes have the same fingerprints; strokes added later
//!   (the "tail") are drawn on top as vectors until a newer copy is ready.
//! * Any other change (erase, move, recolour, undo) makes it invalid and the page falls back to the
//!   vector path until a new copy has been built.

use std::sync::{Arc, mpsc};
use std::time::Instant;

use uuid::Uuid;

use super::inkraster::{self, Image, Item, TileImage};
use super::smoothing;
use crate::model::ink::{PenTool, Stroke, StrokeSample};

/// What identifies a stroke as drawn. The sample data is compared by identity: a copy keeps the
/// samples alive, so an edit in place always produces a different object.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StrokeFp {
    pub id: Uuid,
    samples: usize,
    n: u32,
    color: u32,
    width: u32,
    tool: u8,
}

pub fn fingerprint(s: &Stroke) -> StrokeFp {
    StrokeFp {
        id: s.id,
        samples: Arc::as_ptr(&s.samples) as usize,
        n: s.samples.len() as u32,
        color: u32::from_le_bytes([s.color.r, s.color.g, s.color.b, s.color.a]),
        width: s.base_width_mm.to_bits(),
        tool: s.tool as u8,
    }
}

/// How a page's strokes relate to a rendered copy.
#[derive(Debug, PartialEq, Eq)]
pub enum Match {
    /// The copy covers `strokes[..n]` exactly; the rest is the tail.
    Prefix(usize),
    /// The page changed in a way the copy cannot show.
    Changed,
}

pub fn compare(fps: &[StrokeFp], strokes: &[Stroke]) -> Match {
    if strokes.len() < fps.len() {
        return Match::Changed;
    }
    for (fp, s) in fps.iter().zip(strokes) {
        if *fp != fingerprint(s) {
            return Match::Changed;
        }
    }
    Match::Prefix(fps.len())
}

/// Largest canvas (in pixels) worth caching; beyond it the page is so zoomed in that culling makes
/// the vector path cheap anyway.
pub const MAX_PIXELS: usize = 12_000_000;

/// Can this page's ink be rendered into tiles? Every kind of stroke can (pencil and imported-brush
/// strokes are composited from their rendered image).
pub fn eligible(_strokes: &[Stroke]) -> bool {
    true
}

pub struct Request {
    pub page: Uuid,
    pub job: u64,
    pub strokes: Vec<Stroke>,
    /// Pixels per millimetre on screen, in points (the vector path's `px_per_mm`).
    pub px_per_mm: f32,
    pub ppp: f32,
    pub dark: bool,
    pub page_mm: (f32, f32),
    pub tess: egui::epaint::TessellationOptions,
    /// When `Some`, only rasterise tiles in this list (and tessellate only strokes overlapping them).
    pub dirty_tiles: Option<Vec<(usize, usize)>>,
}

pub struct Generation {
    /// `px_per_mm * ppp` as bits: the exact scale the tiles were rendered at.
    pub scale_bits: u32,
    pub dark: bool,
    /// The page size it was rendered for: a resized or rotated page needs a new copy.
    pub page_mm: (f32, f32),
    pub fps: Vec<StrokeFp>,
    /// Keeps the sample data of every stroke alive so identity comparison stays sound.
    pub keep: Vec<Arc<Vec<StrokeSample>>>,
    pub width: usize,
    pub height: usize,
    pub tiles: Vec<TileImage>,
    /// Pre-converted `ColorImage` tiles prepared off the UI thread by `Worker`.
    pub prepared_tiles: Vec<(usize, usize, egui::ColorImage)>,
    pub partial: bool,
    pub build_ms: f32,
    #[cfg(test)]
    pub triangles: usize,
}

fn stroke_touches_dirty_tiles(s: &Stroke, dirty: &[(usize, usize)], scale: f32) -> bool {
    if !s.aabb.is_valid() {
        return true;
    }
    let tile_mm = inkraster::TILE as f32 / scale;
    let pad = (s.base_width_mm * 2.0).max(4.0);
    let sx0 = s.aabb.min_x - pad;
    let sy0 = s.aabb.min_y - pad;
    let sx1 = s.aabb.max_x + pad;
    let sy1 = s.aabb.max_y + pad;
    dirty.iter().any(|&(tx, ty)| {
        let tx0 = tx as f32 * tile_mm;
        let ty0 = ty as f32 * tile_mm;
        let tx1 = tx0 + tile_mm;
        let ty1 = ty0 + tile_mm;
        sx1 >= tx0 && sx0 <= tx1 && sy1 >= ty0 && sy0 <= ty1
    })
}

/// Render the page's ink: highlighters first, then everything else, each in stroke order, exactly
/// the order the vector path draws them in. `None` when the page cannot be cached.
pub fn build(req: Request, threads: usize) -> Option<Generation> {
    let t0 = Instant::now();
    let scale = req.px_per_mm * req.ppp;
    let (w, h) = ((req.page_mm.0 * scale).ceil() as usize + 1, (req.page_mm.1 * scale).ceil() as usize + 1);
    let max_px = crate::perf::HardwareBudget::current().ink_cache_max_pixels.min(MAX_PIXELS);
    if w * h > max_px || !eligible(&req.strokes) {
        return None;
    }
    let partial = req.dirty_tiles.is_some();
    // Highlighters first, then everything else, each in stroke order (the vector path's passes).
    let ordered: Vec<&Stroke> = [true, false]
        .iter()
        .flat_map(|hl| {
            let dirty_ref = req.dirty_tiles.as_deref();
            req.strokes.iter().filter(move |s| {
                (s.tool == PenTool::Highlighter) == *hl
                    && dirty_ref.is_none_or(|d| stroke_touches_dirty_tiles(s, d, scale))
            })
        })
        .collect();
    // Tessellate in parallel via Rayon; concatenating chunks in order preserves z/stroke order.
    let chunk = ordered.len().div_ceil(threads.max(1)).max(1);
    let (px, ppp, dark, opts) = (req.px_per_mm, req.ppp, req.dark, req.tess);
    let parts: Vec<(Vec<Item>, Vec<Image>)> = if ordered.is_empty() {
        Vec::new()
    } else if threads <= 1 || ordered.len() < 32 {
        smoothing::set_dark_ink(dark);
        let mut tess = egui::epaint::Tessellator::new(ppp, opts, [1, 1], Vec::new());
        let cap = ordered.len().saturating_mul(64).min(65_536);
        let (mut items, mut images) = (Vec::with_capacity(cap), Vec::new());
        for s in &ordered {
            smoothing::stroke_items(s, px, ppp, &mut tess, &mut items, &mut images);
        }
        vec![(items, images)]
    } else {
        use rayon::prelude::*;
        ordered
            .par_chunks(chunk)
            .map(|strokes| {
                smoothing::set_dark_ink(dark);
                let mut tess = egui::epaint::Tessellator::new(ppp, opts, [1, 1], Vec::new());
                let cap = strokes.len().saturating_mul(64).min(65_536);
                let (mut items, mut images) = (Vec::with_capacity(cap), Vec::new());
                for s in strokes {
                    smoothing::stroke_items(s, px, ppp, &mut tess, &mut items, &mut images);
                }
                (items, images)
            })
            .collect()
    };
    let mut items: Vec<Item> = Vec::with_capacity(parts.iter().map(|p| p.0.len()).sum());
    let mut images: Vec<Image> = Vec::new();
    for (its, imgs) in parts {
        let base = images.len();
        items.extend(its.into_iter().map(|it| match it {
            Item::Img { img, rect } => Item::Img { img: img + base, rect },
            t => t,
        }));
        images.extend(imgs);
    }
    let tiles = inkraster::raster_items_filtered(&items, &images, w, h, threads, req.dirty_tiles.as_deref());
    Some(Generation {
        scale_bits: scale.to_bits(),
        dark: req.dark,
        page_mm: req.page_mm,
        fps: req.strokes.iter().map(fingerprint).collect(),
        keep: req.strokes.iter().map(|s| s.samples.clone()).collect(),
        width: w,
        height: h,
        tiles,
        prepared_tiles: Vec::new(),
        partial,
        build_ms: t0.elapsed().as_secs_f32() * 1000.0,
        #[cfg(test)]
        triangles: items.len(),
    })
}

/// Pre-convert `Generation::tiles` into `ColorImage` buffers on a background worker thread so
/// the UI thread performs zero per-pixel buffer copies on texture upload.
fn prepare_color_images(mut g: Generation) -> Generation {
    let raw_tiles = std::mem::take(&mut g.tiles);
    g.prepared_tiles = if raw_tiles.len() >= 3 {
        use rayon::prelude::*;
        raw_tiles
            .into_par_iter()
            .map(|t| {
                let img = egui::ColorImage::from_rgba_premultiplied([inkraster::TILE, inkraster::TILE], &t.rgba);
                (t.tx, t.ty, img)
            })
            .collect()
    } else {
        raw_tiles
            .into_iter()
            .map(|t| {
                let img = egui::ColorImage::from_rgba_premultiplied([inkraster::TILE, inkraster::TILE], &t.rgba);
                (t.tx, t.ty, img)
            })
            .collect()
    };
    g
}

/// One background thread that builds copies, newest request per page first.
pub struct Worker {
    tx: mpsc::Sender<Request>,
    rx: mpsc::Receiver<(Uuid, u64, Option<Generation>)>,
    _handle: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn new(wake: Option<Box<dyn Fn() + Send>>) -> Self {
        let (tx, req_rx) = mpsc::channel::<Request>();
        let (res_tx, rx) = mpsc::channel();
        let threads = crate::perf::HardwareBudget::current().ink_worker_threads;
        let handle = std::thread::Builder::new()
            .name("notesys-ink-cache".into())
            .spawn(move || {
                while let Ok(first) = req_rx.recv() {
                    // Skip requests that a newer one for the same page has overtaken.
                    let mut batch = vec![first];
                    while let Ok(more) = req_rx.try_recv() {
                        batch.push(more);
                    }
                    let mut latest: Vec<Request> = Vec::new();
                    for r in batch {
                        match latest.iter_mut().find(|l| l.page == r.page) {
                            Some(slot) => *slot = r,
                            None => latest.push(r),
                        }
                    }
                    for r in latest {
                        let (page, job) = (r.page, r.job);
                        let g = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            build(r, threads).map(prepare_color_images)
                        }))
                        .unwrap_or(None);
                        if res_tx.send((page, job, g)).is_err() {
                            return;
                        }
                        if let Some(w) = &wake {
                            w();
                        }
                    }
                }
            })
            .ok();
        Self { tx, rx, _handle: handle }
    }

    pub fn submit(&self, r: Request) {
        let _ = self.tx.send(r);
    }

    /// Finished builds: (page, job, copy or None when the page turned out not to be cacheable).
    pub fn poll(&self) -> Vec<(Uuid, u64, Option<Generation>)> {
        self.rx.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ink::RgbaColor;

    fn stroke(x: f32, y: f32, tool: PenTool) -> Stroke {
        let samples = (0..30).map(|k| StrokeSample { x: x + k as f32 * 0.6, y: y + (k as f32 * 0.25).sin() * 2.0, pressure: 0.2 + 0.6 * (k as f32 / 30.0), tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: k * 8 }).collect();
        Stroke::new(tool, RgbaColor::rgb(30, 40, 120), if tool == PenTool::Highlighter { 4.0 } else { 0.5 }, samples)
    }

    fn page(n: usize) -> Vec<Stroke> {
        (0..n).map(|i| stroke(10.0 + (i % 10) as f32 * 15.0, 10.0 + (i / 10) as f32 * 6.0, if i % 17 == 5 { PenTool::Highlighter } else { PenTool::FountainPen })).collect()
    }

    fn request(strokes: Vec<Stroke>, scale: f32) -> Request {
        Request { page: Uuid::new_v4(), job: 1, strokes, px_per_mm: scale, ppp: 1.0, dark: false, page_mm: (210.0, 297.0), tess: Default::default(), dirty_tiles: None }
    }

    #[test]
    fn a_copy_matches_the_page_it_was_built_from_and_its_additions() {
        let strokes = page(40);
        let g = build(request(strokes.clone(), 3.2), 2).expect("cacheable");
        assert_eq!(compare(&g.fps, &strokes), Match::Prefix(40));
        let mut more = strokes.clone();
        more.push(stroke(100.0, 200.0, PenTool::FountainPen));
        assert_eq!(compare(&g.fps, &more), Match::Prefix(40), "a stroke added afterwards is only the tail");
        assert!(!g.tiles.is_empty() && g.triangles > 1000);
    }

    #[test]
    fn any_change_to_existing_ink_makes_the_copy_invalid() {
        let strokes = page(40);
        let g = build(request(strokes.clone(), 3.2), 2).unwrap();
        // erased
        let mut erased = strokes.clone();
        erased.remove(7);
        assert_eq!(compare(&g.fps, &erased), Match::Changed);
        // fewer strokes (undo)
        assert_eq!(compare(&g.fps, &strokes[..39]), Match::Changed);
        // recoloured
        let mut recoloured = strokes.clone();
        recoloured[3].color = RgbaColor::rgb(200, 0, 0);
        assert_eq!(compare(&g.fps, &recoloured), Match::Changed);
        // thicker
        let mut wider = strokes.clone();
        wider[3].base_width_mm = 1.2;
        assert_eq!(compare(&g.fps, &wider), Match::Changed);
        // moved in place: the sample data is a new object even though the stroke keeps its id
        let mut moved = strokes.clone();
        std::sync::Arc::make_mut(&mut moved[9].samples).iter_mut().for_each(|s| s.x += 5.0);
        assert_eq!(compare(&g.fps, &moved), Match::Changed, "an edit of the samples cannot slip through");
        // reordered
        let mut swapped = strokes.clone();
        swapped.swap(1, 2);
        assert_eq!(compare(&g.fps, &swapped), Match::Changed);
    }

    #[test]
    fn pencil_strokes_are_cached_too_and_keep_their_place_in_the_drawing_order() {
        let mut strokes = page(20);
        strokes.insert(10, stroke(30.0, 30.0, PenTool::Pencil));
        assert!(eligible(&strokes));
        let g = build(request(strokes.clone(), 3.2), 2).expect("a page with pencil ink is cacheable");
        assert_eq!(compare(&g.fps, &strokes), Match::Prefix(21));
        // A pen stroke written over the pencil stroke covers it: swapping their order changes the pixels.
        let over = vec![stroke(30.0, 30.0, PenTool::Pencil), stroke(30.0, 30.0, PenTool::FountainPen)];
        let mut flipped = over.clone();
        flipped.reverse();
        let a = build(request(over, 3.2), 1).unwrap();
        let b = build(request(flipped, 3.2), 1).unwrap();
        assert!(a.tiles.iter().zip(&b.tiles).any(|(x, y)| x.rgba != y.rgba), "pen over pencil differs from pencil over pen");
    }

    #[test]
    fn the_copy_does_not_depend_on_how_many_threads_built_it() {
        let mut strokes = page(80);
        strokes.insert(33, stroke(40.0, 40.0, PenTool::Pencil));
        strokes.insert(61, stroke(70.0, 90.0, PenTool::Pencil));
        let one = build(request(strokes.clone(), 3.2), 1).unwrap();
        let four = build(request(strokes, 3.2), 4).unwrap();
        assert_eq!(one.tiles.len(), four.tiles.len());
        for (a, b) in one.tiles.iter().zip(&four.tiles) {
            assert!(a.rgba == b.rgba, "tile ({},{}) differs between 1 and 4 threads", a.tx, a.ty);
        }
    }

    #[test]
    fn a_huge_canvas_is_refused() {
        assert!(build(request(page(10), 40.0), 1).is_none(), "far too many pixels: the vector path with culling is cheaper there");
    }

    #[test]
    fn the_copy_is_drawn_from_exactly_the_triangles_the_vector_path_sends_to_egui() {
        // Paint the strokes with the app's own painter, tessellate with egui, and rasterise what
        // egui produced: it must equal the copy, pixel for pixel. Highlighters come first in both.
        let strokes = page(60);
        let ppp = 1.5;
        let ctx = egui::Context::default();
        let mut req = request(strokes.clone(), 3.2);
        req.ppp = ppp;
        let g = build(req, 2).unwrap();

        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1300.0))), viewports: std::iter::once((egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(ppp), ..Default::default() })).collect(), ..Default::default() };
        let out = ctx.run(raw, |ctx| {
            smoothing::stroke_cache_begin_frame();
            smoothing::set_dark_ink(false);
            egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                let painter = ui.painter().clone();
                for hl in [true, false] {
                    for s in strokes.iter().filter(|s| (s.tool == PenTool::Highlighter) == hl) {
                        smoothing::paint_stroke(&painter, s, egui::Pos2::ZERO, 3.2, false);
                    }
                }
            });
        });
        let prims = ctx.tessellate(out.shapes, ppp);
        let mut tris = Vec::new();
        for p in &prims {
            if let egui::epaint::Primitive::Mesh(m) = &p.primitive {
                inkraster::mesh_to_tris(m, [0.0, 0.0], ppp, &mut tris);
            }
        }
        let reference = inkraster::raster(&tris, g.width, g.height, 2);
        assert_eq!(reference.len(), g.tiles.len(), "same tiles are non-empty");
        for (a, b) in reference.iter().zip(&g.tiles) {
            assert_eq!((a.tx, a.ty), (b.tx, b.ty));
            assert!(a.rgba == b.rgba, "tile ({},{}) differs from what the vector path produces", a.tx, a.ty);
        }
    }

    #[test]
    fn the_worker_builds_in_the_background_and_reports_uncacheable_pages() {
        let w = Worker::new(None);
        let ok = request(page(30), 3.2);
        let (id_ok, id_bad) = (ok.page, Uuid::new_v4());
        w.submit(ok);
        // Far too large a canvas: reported as not cacheable instead of hanging.
        let mut bad = request(page(5), 3.2);
        bad.px_per_mm = 60.0;
        bad.page = id_bad;
        w.submit(bad);
        let mut got = Vec::new();
        for _ in 0..200 {
            got.extend(w.poll());
            if got.len() == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(got.len(), 2);
        assert!(got.iter().any(|(p, _, g)| *p == id_ok && g.is_some()));
        assert!(got.iter().any(|(p, _, g)| *p == id_bad && g.is_none()));
    }
}
