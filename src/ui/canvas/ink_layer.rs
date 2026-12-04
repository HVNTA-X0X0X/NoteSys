//! Cached ink for dense pages. A page with thousands of strokes costs millions of vertices every
//! frame to draw as vectors. Once the ink has stopped changing it is rendered in the background into
//! 512 px tiles (`engine::inkcache`) and drawn as a few textured rectangles, so writing, scrolling and
//! zooming no longer pay for it. The vector path stays the source of truth:
//!
//! * a rendered copy is only drawn while it provably matches the page (see `inkcache::compare`);
//!   strokes added since are drawn on top as vectors until a newer copy is ready;
//! * anything the copy cannot show (a selection, audio playback, a highlighter added since,
//!   textured pencil ink, a whiteboard) uses the vector path for that frame;
//! * tiles sit on the physical pixel grid, so they are drawn 1:1 and stay crisp.

use egui::{Color32, Painter, Pos2, Rect, Vec2};
use uuid::Uuid;

use crate::engine::inkcache::{self, Generation, Match, StrokeFp, Worker};
use crate::engine::inkraster::TILE;
use crate::model::document::Page;
use crate::model::ink::PenTool;

/// How long a page and its zoom must stay unchanged before a copy is rendered.
const SETTLE_SECS: f64 = 0.045;
/// Strokes written since the last copy that may pile up before it is rendered again (they are drawn
/// as vectors meanwhile), and how long the page must rest for a smaller pile to be folded in.
const TAIL_REBUILD: usize = 14;
const IDLE_REBUILD_SECS: f64 = 0.32;
/// A copy rendered at another zoom is drawn scaled (blurry) only within this range, while a new one is built.
const SCALE_RANGE: (f32, f32) = (0.25, 4.0);
/// Tiles turned into textures per frame (bounded also by `UPLOAD_BUDGET_MS` to eliminate pen-up spikes).
const UPLOADS_PER_FRAME: usize = 6;
/// Hard per-frame CPU budget for texture uploads so pen-up frames stay comfortably under 8.33 ms (120 Hz).
const UPLOAD_BUDGET_MS: f32 = 2.5;
/// Lean GPU tile cache ceiling (keeps active notebook crisp within OneNote-grade RSS).
const MAX_TILES: usize = 36;

/// Quantize scale into ~12% logarithmic buckets during active zoom gestures so pinch/wheel ticks
/// reuse cached tiles smoothly, while snapping to exact native scale once the gesture settles.
#[inline]
fn zoom_bucket_scale(scale: f32) -> f32 {
    const STEP: f32 = 1.12;
    let k = (scale.max(0.05).ln() / STEP.ln()).round();
    STEP.powf(k)
}

#[derive(Default, Clone, Copy, Debug)]
pub struct InkStats {
    pub tile_frames: u64,
    pub vector_frames: u64,
    pub builds: u64,
    pub last_build_ms: f32,
    pub uploads: u64,
}

pub enum Drawn {
    /// Nothing was drawn: use the vector path.
    Vector,
    /// The cached copy was drawn; strokes from `tail_start` on still need drawing as vectors.
    Tiles { tail_start: usize },
}

enum Slot {
    Empty,
    Pending(egui::ColorImage),
    /// Keeps the previously uploaded GPU texture on screen while the updated tile waits for its
    /// turn in the 2.5 ms upload budget — prevents pen-up fallback to 5,000-stroke CPU vectors!
    Updating {
        current: egui::TextureHandle,
        next: egui::ColorImage,
    },
    Texture(egui::TextureHandle),
}

struct Ready {
    gen_id: u64,
    scale: f32,
    scale_bits: u32,
    dark: bool,
    page_mm: (f32, f32),
    fps: Vec<StrokeFp>,
    _keep: Vec<std::sync::Arc<Vec<crate::model::ink::StrokeSample>>>,
    nx: usize,
    ny: usize,
    tiles: Vec<Slot>,
}

#[derive(Clone, Copy)]
struct CompareMemo {
    revision: u64,
    strokes_len: usize,
    quick_sig: u64,
    dark: bool,
    page_mm: (f32, f32),
    ready_gen: u64,
    covered: Option<usize>,
}

#[derive(Default)]
struct PageCache {
    ready: Option<Ready>,
    /// Coarse fallback generation kept while a zoom/rebuild generation finishes uploading.
    fallback: Option<Ready>,
    compare_memo: Option<CompareMemo>,
    next_gen_id: u64,
    /// (job, notebook revision when requested)
    pending: Option<(u64, u64)>,
    seen_rev: u64,
    rev_since: f64,
    seen_scale: u32,
    scale_since: f64,
    last_used: u64,
    /// A build said this page cannot be cached at this revision; do not ask again until it changes.
    refused_rev: Option<u64>,
}

pub struct InkCache {
    worker: Worker,
    pages: rustc_hash::FxHashMap<Uuid, PageCache>,
    frame: u64,
    next_job: u64,
    pub enabled: bool,
    pub min_strokes: usize,
    pub stats: InkStats,
    pub scheduler: notesys_renderer::commands::FrameScheduler,
    /// Shared frame-wide upload counters reset in `begin_frame()` so multiple visible pages never
    /// combine to exceed the frame upload budget.
    frame_uploads: usize,
    frame_upload_ms: f32,
}

impl InkCache {
    pub fn new(ctx: &egui::Context) -> Self {
        let c = ctx.clone();
        let wake: Box<dyn Fn() + Send> = Box::new(move || c.request_repaint());
        let disabled = std::env::var_os("NOTESYS_NO_INK_CACHE").is_some();
        let default_min = crate::perf::HardwareBudget::current().ink_cache_min_strokes;
        let min = std::env::var("NOTESYS_INK_CACHE_MIN").ok().and_then(|v| v.parse().ok()).unwrap_or(default_min);
        Self {
            worker: Worker::new(Some(wake)),
            pages: rustc_hash::FxHashMap::default(),
            frame: 0,
            next_job: 1,
            enabled: !disabled,
            min_strokes: min,
            stats: InkStats::default(),
            scheduler: notesys_renderer::commands::FrameScheduler::default(),
            frame_uploads: 0,
            frame_upload_ms: 0.0,
        }
    }

    /// Forget every rendered copy (setting turned off, theme change, tests).
    pub fn clear(&mut self) {
        self.pages.clear();
        self.pages.shrink_to_fit();
    }

    /// Release cached tile textures for specific closed pages immediately to reclaim RAM/VRAM.
    pub fn evict_pages(&mut self, page_ids: &[Uuid]) {
        for id in page_ids {
            self.pages.remove(id);
        }
        if self.pages.capacity() > self.pages.len().saturating_mul(2).max(16) {
            self.pages.shrink_to_fit();
        }
    }

    /// Once per canvas frame: collect finished builds and drop copies of pages not seen for a while.
    pub fn begin_frame(&mut self) {
        self.frame += 1;
        self.frame_uploads = 0;
        self.frame_upload_ms = 0.0;
        // Prioritize completions for the most recently visible pages first.
        let mut ready_msgs = self.worker.poll();
        if ready_msgs.len() > 1 {
            ready_msgs.sort_unstable_by_key(|(page, _, _)| {
                std::cmp::Reverse(self.pages.get(page).map_or(0, |p| p.last_used))
            });
        }
        for (page, job, gen_) in ready_msgs {
            let Some(pc) = self.pages.get_mut(&page) else { continue };
            let Some((pending_job, rev)) = pc.pending else { continue };
            if pending_job != job {
                continue;
            }
            pc.pending = None;
            match gen_ {
                Some(g) => {
                    self.stats.builds += 1;
                    self.stats.last_build_ms = g.build_ms;
                    self.scheduler.finish_frame(g.build_ms);
                    if g.partial
                        && let Some(cur) = pc.ready.as_mut()
                        && cur.scale_bits == g.scale_bits
                        && cur.dark == g.dark
                        && cur.page_mm == g.page_mm
                        && cur.fps.len() <= g.fps.len()
                        && cur.fps == g.fps[..cur.fps.len()]
                    {
                        cur.fps = g.fps;
                        cur._keep = g.keep;
                        cur.gen_id = pc.next_gen_id;
                        pc.next_gen_id += 1;
                        patch_tiles(cur, g.prepared_tiles, g.tiles);
                        pc.compare_memo = None;
                        pc.refused_rev = None;
                        continue;
                    }
                    if let Some(prev) = pc.ready.take()
                        && prev.tiles.iter().any(|t| matches!(t, Slot::Texture(_)))
                    {
                        pc.fallback = Some(prev);
                    }
                    let gen_id = pc.next_gen_id;
                    pc.next_gen_id += 1;
                    pc.ready = Some(install(g, gen_id));
                    pc.compare_memo = None;
                    pc.refused_rev = None;
                }
                None => pc.refused_rev = Some(rev),
            }
        }
        if self.frame.is_multiple_of(30) {
            let frame = self.frame;
            let budget = crate::perf::HardwareBudget::current();
            let max_tiles = budget.ink_cache_max_tiles.min(MAX_TILES);
            let page_ttl = if budget.low_power { 60 } else { 90 };
            for p in self.pages.values_mut() {
                // Drop coarse zoom fallbacks promptly so they never bloat RAM/VRAM.
                if frame.saturating_sub(p.last_used) >= 30 {
                    p.fallback = None;
                }
            }
            self.pages.retain(|_, p| frame.saturating_sub(p.last_used) < page_ttl || p.pending.is_some());
            let tile_count = |r: &Ready| r.tiles.iter().filter(|t| !matches!(t, Slot::Empty)).count();
            let mut total: usize = self
                .pages
                .values()
                .map(|p| p.ready.as_ref().map_or(0, tile_count) + p.fallback.as_ref().map_or(0, tile_count))
                .sum();
            while total > max_tiles {
                let Some((&oldest, _)) = self
                    .pages
                    .iter()
                    .filter(|(_, p)| p.ready.is_some() || p.fallback.is_some())
                    .min_by_key(|(_, p)| p.last_used)
                else {
                    break;
                };
                let freed = if let Some(p) = self.pages.get_mut(&oldest) {
                    if let Some(fb) = p.fallback.take() {
                        tile_count(&fb)
                    } else if let Some(r) = p.ready.take() {
                        tile_count(&r)
                    } else {
                        0
                    }
                } else {
                    0
                };
                total = total.saturating_sub(freed.max(1));
            }
        }
    }

    /// A page about to scroll into view: start rendering its ink now so it is ready on arrival.
    pub fn prefetch(&mut self, ctx: &egui::Context, page: &Page, px_per_mm: f32, dark: bool, revision: u64) {
        let strokes = &page.strokes;
        if !self.enabled || strokes.len() < self.min_strokes {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let bits = (px_per_mm * ppp).to_bits();
        let page_mm = page.effective_dimensions_mm();
        let pc = self.pages.entry(page.id).or_default();
        pc.last_used = self.frame;
        if pc.pending.is_some() || pc.refused_rev == Some(revision) {
            return;
        }
        // O(1) fast path via compare_memo so panning past cached neighbor pages never rescans all strokes.
        let ready_gen = pc.ready.as_ref().map_or(u64::MAX, |r| r.gen_id);
        let scale_match = pc
            .ready
            .as_ref()
            .is_some_and(|r| r.scale_bits == bits && r.dark == dark && r.page_mm == page_mm);
        if scale_match {
            let qsig = page.quick_sig();
            if let Some(m) = pc.compare_memo
                && m.revision == revision
                && m.strokes_len == strokes.len()
                && m.quick_sig == qsig
                && m.dark == dark
                && m.page_mm == page_mm
                && m.ready_gen == ready_gen
                && m.covered == Some(strokes.len())
            {
                return;
            }
            if let Some(r) = pc.ready.as_ref()
                && inkcache::compare(&r.fps, strokes) == Match::Prefix(strokes.len())
            {
                pc.compare_memo = Some(CompareMemo {
                    revision,
                    strokes_len: strokes.len(),
                    quick_sig: qsig,
                    dark,
                    page_mm,
                    ready_gen,
                    covered: Some(strokes.len()),
                });
                return;
            }
        }
        if !inkcache::eligible(strokes) {
            return;
        }
        let job = self.next_job;
        self.next_job += 1;
        pc.pending = Some((job, revision));
        self.worker.submit(build_request(ctx, page, job, px_per_mm, ppp, dark, None));
    }

    /// Draw this page's cached ink if it is valid and ready, and say what is left for the vector path.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        painter: &Painter,
        page: &Page,
        page_rect: Rect,
        visible: Rect,
        px_per_mm: f32,
        dark: bool,
        revision: u64,
        blocked: bool,
    ) -> Drawn {
        let ppp = ctx.pixels_per_point();
        let strokes = &page.strokes;
        if !self.enabled || blocked || strokes.len() < self.min_strokes {
            self.stats.vector_frames += 1;
            return Drawn::Vector;
        }
        let now = ctx.input(|i| i.time);
        let scale = px_per_mm * ppp;
        let bits = scale.to_bits();
        let page_mm = page.effective_dimensions_mm();
        let qsig = page.quick_sig();
        let pc = self.pages.entry(page.id).or_default();
        pc.last_used = self.frame;
        if pc.seen_rev != revision {
            pc.seen_rev = revision;
            pc.rev_since = now;
        }
        if pc.seen_scale != bits {
            pc.seen_scale = bits;
            pc.scale_since = now;
        }
        let settled = now - pc.rev_since >= SETTLE_SECS && now - pc.scale_since >= SETTLE_SECS;

        // O(1) memoized check: safe under direct mutations because `revision` (touch) and `qsig` + `strokes.len()` both invalidate it.
        let ready_gen = pc.ready.as_ref().map_or(u64::MAX, |r| r.gen_id);
        let covered = if let Some(m) = pc.compare_memo
            && m.revision == revision
            && m.strokes_len == strokes.len()
            && m.quick_sig == qsig
            && m.dark == dark
            && m.page_mm == page_mm
            && m.ready_gen == ready_gen
        {
            m.covered
        } else {
            let cov = match &pc.ready {
                Some(r) if r.dark == dark && r.page_mm == page_mm => match inkcache::compare(&r.fps, strokes) {
                    Match::Prefix(n) if !strokes[n..].iter().any(|s| s.tool == PenTool::Highlighter) => Some(n),
                    _ => None,
                },
                _ => None,
            };
            pc.compare_memo = Some(CompareMemo {
                revision,
                strokes_len: strokes.len(),
                quick_sig: qsig,
                dark,
                page_mm,
                ready_gen,
                covered: cov,
            });
            cov
        };
        // During active zoom gestures, accept the nearest ~12% zoom bucket so wheel/pinch ticks
        // stay buttery smooth; once settled, require exact native scale for pixel-sharp ink.
        let active_bucket = zoom_bucket_scale(scale);
        let scale_ok = pc.ready.as_ref().is_some_and(|r| {
            if settled {
                r.scale_bits == bits || ((r.scale / scale) - 1.0).abs() < 0.02
            } else {
                ((r.scale / active_bucket) - 1.0).abs() < 0.14
            }
        });
        let exact = pc.ready.as_ref().is_some_and(|r| r.scale_bits == bits);
        let up_to_date = covered == Some(strokes.len()) && scale_ok;
        // Writing continues: a few new strokes are cheap to draw as vectors, so the whole page is not
        // rendered again after each one. Anything else (first copy, zoom change, an erase or undo that
        // the copy cannot show) is rendered as soon as the page settles.
        let only_new_strokes = exact && covered.is_some();
        let tail = covered.map_or(0, |n| strokes.len() - n);
        let worth_it = !only_new_strokes || tail >= TAIL_REBUILD || now - pc.rev_since >= IDLE_REBUILD_SECS;
        // The very first copy of a page does not wait for it to settle: nothing is drawn from it yet.
        let first = pc.ready.is_none();
        if (settled || first) && !up_to_date && worth_it && pc.pending.is_none() && pc.refused_rev != Some(revision) && inkcache::eligible(strokes) {
            let dirty_tiles = if only_new_strokes
                && let Some(n) = covered
                && let Some(r) = pc.ready.as_ref()
                && n < strokes.len()
            {
                let d = collect_dirty_tiles(&strokes[n..], scale, r.nx, r.ny);
                if d.is_empty() || d.len() * 2 >= r.nx * r.ny { None } else { Some(d) }
            } else {
                None
            };
            let job = self.next_job;
            self.next_job += 1;
            pc.pending = Some((job, revision));
            self.scheduler.request_document_redraw();
            self.worker.submit(build_request(ctx, page, job, px_per_mm, ppp, dark, dirty_tiles));
        }

        // Helper closure to paint an active Ready generation with strict frame-wide upload time/count budget.
        let draw_ready = |r: &mut Ready, allow_upload: bool, uploads: &mut usize, upload_ms: &mut f32, stats: &mut InkStats| -> Option<bool> {
            let ratio = scale / r.scale;
            if !(SCALE_RANGE.0..=SCALE_RANGE.1).contains(&ratio) {
                return None;
            }
            let origin = Pos2::new((page_rect.min.x * ppp).round(), (page_rect.min.y * ppp).round());
            let tile_pts = TILE as f32 * ratio / ppp;
            let rect_of = |tx: usize, ty: usize| Rect::from_min_size(Pos2::new((origin.x + tx as f32 * TILE as f32 * ratio) / ppp, (origin.y + ty as f32 * TILE as f32 * ratio) / ppp), Vec2::splat(tile_pts));
            let orig_x = origin.x / ppp;
            let orig_y = origin.y / ppp;
            let tx0 = (((visible.left() - orig_x) / tile_pts).floor().max(0.0) as usize).min(r.nx);
            let tx1 = (((visible.right() - orig_x) / tile_pts).ceil().max(0.0) as usize).min(r.nx);
            let ty0 = (((visible.top() - orig_y) / tile_pts).floor().max(0.0) as usize).min(r.ny);
            let ty1 = (((visible.bottom() - orig_y) / tile_pts).ceil().max(0.0) as usize).min(r.ny);
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            if !allow_upload {
                let mut any = false;
                for ty in ty0..ty1 {
                    let row = ty * r.nx;
                    for tx in tx0..tx1 {
                        let tex_opt = match &r.tiles[row + tx] {
                            Slot::Texture(tex) | Slot::Updating { current: tex, .. } => Some(tex),
                            _ => None,
                        };
                        if let Some(tex) = tex_opt {
                            let tr = rect_of(tx, ty);
                            if tr.intersects(visible) {
                                painter.image(tex.id(), tr, uv, Color32::WHITE);
                                any = true;
                            }
                        }
                    }
                }
                return any.then_some(false);
            }
            let upload_cap = crate::perf::HardwareBudget::current().ink_cache_uploads_per_frame.min(UPLOADS_PER_FRAME);
            let mut has_deferred_update = false;
            let frame_key = notesys_design_system::pending_work::RequestKey {
                document: page.id.as_u128(),
                revision,
                generation: r.gen_id,
            };
            let rem_items = upload_cap.saturating_sub(*uploads).max(usize::from(*uploads == 0));
            let rem_ms = (UPLOAD_BUDGET_MS - *upload_ms).max(0.0);
            let mut budget = notesys_design_system::pending_work::InstallBudget::new(
                16 * 1024 * 1024,
                rem_items,
                std::time::Duration::from_secs_f32(rem_ms / 1000.0),
            );
            let batch_start = std::time::Instant::now();
            for ty in ty0..ty1 {
                let row = ty * r.nx;
                for tx in tx0..tx1 {
                    let slot = &mut r.tiles[row + tx];
                    let tile_bytes = match slot {
                        Slot::Pending(img) => img.pixels.len() * 4,
                        Slot::Updating { next, .. } => next.pixels.len() * 4,
                        _ => continue,
                    };
                    if !rect_of(tx, ty).intersects(visible) {
                        continue;
                    }
                    let admit = budget.admit(Some(frame_key), frame_key, tile_bytes, batch_start.elapsed());
                    if admit != notesys_design_system::pending_work::Admission::Install {
                        ctx.request_repaint();
                        if matches!(slot, Slot::Pending(_)) {
                            // Brand-new tile has no prior GPU texture yet -> let fallback/vector stand in.
                            return None;
                        }
                        // Updating tile already has a valid `current` GPU texture -> keep drawing it this frame!
                        has_deferred_update = true;
                        continue;
                    }
                    let t_up = std::time::Instant::now();
                    let next_img = match std::mem::replace(slot, Slot::Empty) {
                        Slot::Pending(img) => img,
                        Slot::Updating { next, .. } => next,
                        other => {
                            *slot = other;
                            continue;
                        }
                    };
                    let tex = ctx.load_texture(format!("ink-{}-{tx}-{ty}", page.id), next_img, egui::TextureOptions::LINEAR);
                    *slot = Slot::Texture(tex);
                    *uploads += 1;
                    *upload_ms += t_up.elapsed().as_secs_f32() * 1000.0;
                    stats.uploads += 1;
                }
            }
            for ty in ty0..ty1 {
                let row = ty * r.nx;
                for tx in tx0..tx1 {
                    let tex_opt = match &r.tiles[row + tx] {
                        Slot::Texture(tex) | Slot::Updating { current: tex, .. } => Some(tex),
                        _ => None,
                    };
                    if let Some(tex) = tex_opt {
                        let tr = rect_of(tx, ty);
                        if tr.intersects(visible) {
                            painter.image(tex.id(), tr, uv, Color32::WHITE);
                        }
                    }
                }
            }
            Some(has_deferred_update)
        };

        if let (Some(n), Some(r)) = (covered, pc.ready.as_mut())
            && let Some(deferred) = draw_ready(r, true, &mut self.frame_uploads, &mut self.frame_upload_ms, &mut self.stats)
        {
            if !deferred {
                pc.fallback = None;
            }
            self.stats.tile_frames += 1;
            return Drawn::Tiles { tail_start: n };
        }
        // Fallback: keep coarser cached tiles on screen while zooming or streaming multi-frame uploads.
        if let Some(fb) = pc.fallback.as_mut()
            && fb.dark == dark
            && fb.page_mm == page_mm
            && let Match::Prefix(n) = inkcache::compare(&fb.fps, strokes)
            && !strokes[n..].iter().any(|s| s.tool == PenTool::Highlighter)
            && draw_ready(fb, false, &mut self.frame_uploads, &mut self.frame_upload_ms, &mut self.stats).is_some()
        {
            self.stats.tile_frames += 1;
            return Drawn::Tiles { tail_start: n };
        }
        self.stats.vector_frames += 1;
        Drawn::Vector
    }
}

fn collect_dirty_tiles(tail_strokes: &[crate::model::ink::Stroke], scale: f32, nx: usize, ny: usize) -> Vec<(usize, usize)> {
    if nx == 0 || ny == 0 {
        return Vec::new();
    }
    let tile_mm = TILE as f32 / scale;
    let mut coords = Vec::new();
    for s in tail_strokes {
        if !s.aabb.is_valid() {
            continue;
        }
        let pad = (s.base_width_mm * 2.0).max(4.0);
        let tx0 = (((s.aabb.min_x - pad) / tile_mm).floor().max(0.0) as usize).min(nx - 1);
        let tx1 = (((s.aabb.max_x + pad) / tile_mm).floor().max(0.0) as usize).min(nx - 1);
        let ty0 = (((s.aabb.min_y - pad) / tile_mm).floor().max(0.0) as usize).min(ny - 1);
        let ty1 = (((s.aabb.max_y + pad) / tile_mm).floor().max(0.0) as usize).min(ny - 1);
        for ty in ty0..=ty1 {
            for tx in tx0..=tx1 {
                coords.push((tx, ty));
            }
        }
    }
    coords.sort_unstable();
    coords.dedup();
    coords
}

fn build_request(ctx: &egui::Context, page: &Page, job: u64, px_per_mm: f32, ppp: f32, dark: bool, dirty_tiles: Option<Vec<(usize, usize)>>) -> inkcache::Request {
    inkcache::Request { page: page.id, job, strokes: page.strokes.clone(), px_per_mm, ppp, dark, page_mm: page.effective_dimensions_mm(), tess: ctx.tessellation_options(|o| *o), dirty_tiles }
}

fn install_patched_slot(slot: &mut Slot, next: egui::ColorImage) {
    let prev = std::mem::replace(slot, Slot::Empty);
    *slot = match prev {
        Slot::Texture(current) | Slot::Updating { current, .. } => Slot::Updating { current, next },
        _ => Slot::Pending(next),
    };
}

fn patch_tiles(ready: &mut Ready, prepared: Vec<(usize, usize, egui::ColorImage)>, raw: Vec<crate::engine::inkraster::TileImage>) {
    for (tx, ty, img) in prepared {
        if tx < ready.nx && ty < ready.ny {
            install_patched_slot(&mut ready.tiles[ty * ready.nx + tx], img);
        }
    }
    for t in raw {
        if t.tx < ready.nx && t.ty < ready.ny {
            let img = egui::ColorImage::from_rgba_premultiplied([TILE, TILE], &t.rgba);
            install_patched_slot(&mut ready.tiles[t.ty * ready.nx + t.tx], img);
        }
    }
}

fn install(g: Generation, gen_id: u64) -> Ready {
    let (nx, ny) = (g.width.div_ceil(TILE), g.height.div_ceil(TILE));
    let mut tiles: Vec<Slot> = (0..nx * ny).map(|_| Slot::Empty).collect();
    for (tx, ty, img) in g.prepared_tiles {
        tiles[ty * nx + tx] = Slot::Pending(img);
    }
    for t in g.tiles {
        tiles[t.ty * nx + t.tx] = Slot::Pending(egui::ColorImage::from_rgba_premultiplied([TILE, TILE], &t.rgba));
    }
    Ready { gen_id, scale: f32::from_bits(g.scale_bits), scale_bits: g.scale_bits, dark: g.dark, page_mm: g.page_mm, fps: g.fps, _keep: g.keep, nx, ny, tiles }
}
