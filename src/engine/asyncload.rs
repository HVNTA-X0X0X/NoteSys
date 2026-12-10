//! Decoding page images and rendering PDF pages on a background thread. Both used to run on the UI
//! thread the first time a page came into view, a visible hitch for every new page while scrolling.
//!
//! * Newest request first: scrolling past pages makes their requests worthless, so the queue is a
//!   stack and anything beyond `MAX_QUEUE` falls off the old end.
//! * The caller decides what to show while a result is pending (a stand-in at another resolution,
//!   or the vector placeholder), so nothing flashes blank.

use crate::engine::pdf_io::plan_pdf_render_scale;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use egui::{Color32, ColorImage};
use hayro::{RenderCache, RenderSettings, hayro_syntax::Pdf};
use uuid::Uuid;

const MAX_QUEUE: usize = 24;
const MAX_DONE: usize = 64;
const MAX_DONE_BYTES: usize = 36 * 1024 * 1024;
const THUMB_PIXELS_MAX: u16 = 256;
const HEAVY_RASTER_PIXELS_THRESHOLD: u16 = 768;

/// Longest side of a full-size decoded image (canvas, presenter).
pub const FULL_IMAGE_SIDE: u32 = 4096;
/// Longest side of a small decoded image (sidebar page thumbnails).
pub const THUMB_IMAGE_SIDE: u32 = 256;

pub enum Job {
    /// Decode an image, scaled down so its longest side is at most `max_side`.
    Image { doc: Uuid, name: String, bytes: Arc<Vec<u8>>, max_side: u32 },
    PdfPage { doc: Uuid, asset: String, bytes: Arc<Vec<u8>>, index: usize, pixels: u16, color_mode: crate::model::settings::PageColorMode },
}

pub enum Done {
    Image { doc: Uuid, name: String, max_side: u32, image: Option<ColorImage> },
    /// `cancelled`: the request was dropped unrendered (scrolled far out of view or pushed out of a
    /// full queue). The view forgets it at once so the page can be asked for again when needed.
    PdfPage { doc: Uuid, asset: String, index: usize, pixels: u16, color_mode: crate::model::settings::PageColorMode, image: Option<ColorImage>, cancelled: bool },
}

impl Done {
    fn approx_bytes(&self) -> usize {
        let img = match self {
            Self::Image { image, .. } | Self::PdfPage { image, .. } => image.as_ref(),
        };
        img.map_or(0, |im| im.size[0].saturating_mul(im.size[1]).saturating_mul(4))
    }
}

struct QueuedJob {
    priority: u8,
    job: Job,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<QueuedJob>,
    done: VecDeque<Done>,
    done_bytes: usize,
    active_doc: Option<Uuid>,
    doc_windows: HashMap<Uuid, (usize, usize)>,
    cancelled_docs: HashSet<Uuid>,
}

type ParseSlot = Arc<(Mutex<Option<Arc<Option<Pdf>>>>, Condvar)>;

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    done_count: AtomicUsize,
    alive_workers: AtomicUsize,
    pdfs: Mutex<VecDeque<((Uuid, String), Arc<Option<Pdf>>)>>,
    in_flight_pdfs: Mutex<HashMap<(Uuid, String), ParseSlot>>,
    raster_permits: (Mutex<usize>, Condvar),
}

pub struct Loader {
    shared: Arc<Shared>,
}

fn record_worker_error(context: &str) {
    eprintln!("[notesys-loader] {context}");
    let log_path = crate::model::archive::app_data_dir().join("notesys_worker.log");
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) else {
        return;
    };
    if let Ok(meta) = f.metadata()
        && meta.len() > 64 * 1024
    {
        let _ = f.set_len(0);
    }
    use std::io::Write as _;
    let _ = writeln!(f, "{context}");
}

fn panic_payload_str(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "non-string panic payload"
    }
}

struct RasterPermitGuard<'a>(&'a (Mutex<usize>, Condvar));
impl Drop for RasterPermitGuard<'_> {
    fn drop(&mut self) {
        let mut active = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        self.0.1.notify_one();
    }
}

fn acquire_heavy_raster_permit(
    shared: &Shared,
    doc: Uuid,
    index: usize,
    pixels: u16,
) -> Option<RasterPermitGuard<'_>> {
    let max_permits = crate::perf::HardwareBudget::current().pdf_max_concurrent_rasters.max(1);
    let mut active = shared.raster_permits.0.lock().unwrap_or_else(|e| e.into_inner());
    while *active >= max_permits {
        if is_obsolete_pdf_job(shared, doc, index, pixels) {
            return None;
        }
        let (next, _) = shared
            .raster_permits
            .1
            .wait_timeout(active, std::time::Duration::from_millis(25))
            .unwrap_or_else(|e| e.into_inner());
        active = next;
    }
    if is_obsolete_pdf_job(shared, doc, index, pixels) {
        return None;
    }
    *active += 1;
    Some(RasterPermitGuard(&shared.raster_permits))
}

impl Loader {
    /// The process-wide loader (bounded background decode/PDF worker threads).
    pub fn global() -> &'static Loader {
        static L: OnceLock<Loader> = OnceLock::new();
        L.get_or_init(Loader::new)
    }

    fn new() -> Self {
        let shared = Arc::new(Shared {
            q: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            wake: Mutex::new(None),
            done_count: AtomicUsize::new(0),
            alive_workers: AtomicUsize::new(0),
            pdfs: Mutex::new(VecDeque::new()),
            in_flight_pdfs: Mutex::new(HashMap::new()),
            raster_permits: (Mutex::new(0), Condvar::new()),
        });
        let workers = crate::perf::HardwareBudget::current().loader_threads;
        for idx in 0..workers {
            let s = shared.clone();
            match std::thread::Builder::new()
                .name(format!("notesys-loader-{idx}"))
                .stack_size(8 * 1024 * 1024)
                .spawn(move || worker(s))
            {
                Ok(_) => {
                    shared.alive_workers.fetch_add(1, Ordering::Release);
                }
                Err(e) => {
                    record_worker_error(&format!("Failed to spawn loader worker {idx}: {e}"));
                }
            }
        }
        Self { shared }
    }

    /// Number of healthy background decode/PDF worker threads.
    #[allow(dead_code)]
    pub fn alive_workers(&self) -> usize {
        self.shared.alive_workers.load(Ordering::Acquire)
    }

    /// Approximate CPU-side bytes held in completed `Done` results waiting for GPU upload.
    pub fn done_bytes(&self) -> usize {
        self.shared.q.lock().unwrap_or_else(|e| e.into_inner()).done_bytes
    }

    /// Called after every finished job (the app asks for a repaint).
    pub fn set_wake(&self, f: Box<dyn Fn() + Send + Sync>) {
        *self.shared.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    /// Seed an already-parsed `Pdf` so subsequent page renders skip duplicate parsing.
    #[allow(dead_code)]
    pub fn seed_parsed_pdf(&self, doc: Uuid, asset: &str, pdf: Arc<Option<Pdf>>) {
        let key = (doc, asset.to_owned());
        let mut cache = self.shared.pdfs.lock().unwrap_or_else(|e| e.into_inner());
        if cache.iter().any(|(k, _)| *k == key) {
            return;
        }
        let pdf_cap = crate::perf::HardwareBudget::current().pdf_worker_parsed_cap.max(1);
        while cache.len() >= pdf_cap {
            cache.pop_front();
        }
        cache.push_back((key, pdf));
    }

    /// Update the visible page window and active-tab status for fair scheduling & obsolete cancellation.
    pub fn set_doc_window(&self, doc: Uuid, min_page: usize, max_page: usize, is_active: bool) {
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.cancelled_docs.remove(&doc);
        q.doc_windows.insert(doc, (min_page, max_page));
        if is_active {
            q.active_doc = Some(doc);
        }
    }

    /// Cancel queued/pending jobs and drop cached parsed PDF handles for a closed document.
    pub fn cancel_doc(&self, doc: Uuid) {
        {
            let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
            q.cancelled_docs.insert(doc);
            q.doc_windows.remove(&doc);
            if q.active_doc == Some(doc) {
                q.active_doc = None;
            }
            q.jobs.retain(|qj| match &qj.job {
                Job::Image { doc: d, .. } | Job::PdfPage { doc: d, .. } => *d != doc,
            });
            let mut kept = VecDeque::with_capacity(q.done.len());
            let mut new_bytes = 0usize;
            while let Some(d) = q.done.pop_front() {
                let d_doc = match &d {
                    Done::Image { doc: d2, .. } | Done::PdfPage { doc: d2, .. } => *d2,
                };
                if d_doc != doc {
                    new_bytes = new_bytes.saturating_add(d.approx_bytes());
                    kept.push_back(d);
                }
            }
            q.done = kept;
            q.done_bytes = new_bytes;
            self.shared.done_count.store(q.done.len(), Ordering::Release);
        }
        let mut pdfs = self.shared.pdfs.lock().unwrap_or_else(|e| e.into_inner());
        pdfs.retain(|((d, _), _)| *d != doc);
        drop(pdfs);
        self.shared.raster_permits.1.notify_all();
    }

    pub fn submit(&self, job: Job) {
        self.submit_prioritized(job, 0);
    }

    pub fn submit_prioritized(&self, job: Job, priority: u8) {
        if self.shared.alive_workers.load(Ordering::Acquire) == 0 {
            let failed = match job {
                Job::Image { doc, name, max_side, .. } => Done::Image { doc, name, max_side, image: None },
                Job::PdfPage { doc, asset, index, pixels, color_mode, .. } => {
                    Done::PdfPage { doc, asset, index, pixels, color_mode, image: None, cancelled: false }
                }
            };
            let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
            q.done.push_back(failed);
            self.shared.done_count.store(q.done.len(), Ordering::Release);
            drop(q);
            if let Some(w) = self.shared.wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                w();
            }
            return;
        }
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        let job_doc = match &job {
            Job::Image { doc, .. } | Job::PdfPage { doc, .. } => *doc,
        };
        q.cancelled_docs.remove(&job_doc);
        // Deduplicate queued jobs (upgrading priority if already waiting).
        if let Some(existing) = q.jobs.iter_mut().find(|qj| match (&qj.job, &job) {
            (Job::Image { doc: d1, name: n1, max_side: m1, .. }, Job::Image { doc: d2, name: n2, max_side: m2, .. }) => {
                d1 == d2 && n1 == n2 && m1 == m2
            }
            (
                Job::PdfPage { doc: d1, asset: a1, index: i1, pixels: p1, color_mode: c1, .. },
                Job::PdfPage { doc: d2, asset: a2, index: i2, pixels: p2, color_mode: c2, .. },
            ) => d1 == d2 && a1 == a2 && i1 == i2 && p1 == p2 && c1 == c2,
            _ => false,
        }) {
            if priority < existing.priority {
                existing.priority = priority;
            }
            return;
        }
        q.jobs.push_front(QueuedJob { priority, job });
        // Over capacity: drop the least important (highest priority number, then oldest) job rather
        // than whatever happens to be last, and tell the PDF view so it never waits on a lost request.
        let mut dropped_any = false;
        while q.jobs.len() > MAX_QUEUE {
            let Some(victim) = q
                .jobs
                .iter()
                .enumerate()
                .max_by_key(|(i, qj)| (qj.priority, *i))
                .map(|(i, _)| i)
            else {
                break;
            };
            if let Some(QueuedJob { job: Job::PdfPage { doc, asset, index, pixels, color_mode, .. }, .. }) = q.jobs.remove(victim) {
                q.done.push_back(Done::PdfPage { doc, asset, index, pixels, color_mode, image: None, cancelled: true });
                dropped_any = true;
            }
        }
        if dropped_any {
            self.shared.done_count.store(q.done.len(), Ordering::Release);
        }
        drop(q);
        self.shared.cv.notify_one();
    }

    /// Remove and return all finished jobs `want` accepts.
    pub fn take(&self, want: impl Fn(&Done) -> bool) -> Vec<Done> {
        self.take_limited(want, usize::MAX).0
    }

    /// Remove and return at most `max_items` finished jobs matching `want`, plus whether more matching
    /// results remain queued for subsequent frames (bounding GPU texture uploads per frame).
    pub fn take_limited(&self, want: impl Fn(&Done) -> bool, max_items: usize) -> (Vec<Done>, bool) {
        if max_items == 0 || self.shared.done_count.load(Ordering::Acquire) == 0 {
            return (Vec::new(), self.shared.done_count.load(Ordering::Acquire) > 0);
        }
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        if q.done.is_empty() {
            q.done_bytes = 0;
            self.shared.done_count.store(0, Ordering::Release);
            return (Vec::new(), false);
        }
        let mut taken = Vec::new();
        let mut kept = VecDeque::with_capacity(q.done.len());
        let mut new_bytes = 0usize;
        let mut has_more = false;
        while let Some(d) = q.done.pop_front() {
            if want(&d) {
                if taken.len() < max_items {
                    taken.push(d);
                    continue;
                }
                has_more = true;
            }
            new_bytes = new_bytes.saturating_add(d.approx_bytes());
            kept.push_back(d);
        }
        q.done_bytes = new_bytes;
        self.shared.done_count.store(kept.len(), Ordering::Release);
        q.done = kept;
        (taken, has_more)
    }
}

fn decode_image(doc: Uuid, name: String, bytes: Arc<Vec<u8>>, max_side: u32) -> Done {
    let side = max_side.clamp(16, FULL_IMAGE_SIDE);
    let image = image::ImageReader::new(std::io::Cursor::new(bytes.as_slice()))
        .with_guessed_format()
        .ok()
        .and_then(|mut reader| {
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(16_384);
            limits.max_image_height = Some(16_384);
            // A 50 MP phone photo needs ~150 MB to decode; 128 MB rejected such images outright.
            limits.max_alloc = Some(256 * 1024 * 1024);
            reader.limits(limits);
            reader.decode().ok()
        })
        .map(|im| {
            let im = if im.width() > side || im.height() > side {
                if side <= THUMB_IMAGE_SIDE {
                    im.thumbnail(side, side)
                } else {
                    im.resize(side, side, image::imageops::FilterType::Triangle)
                }
            } else {
                im
            };
            let rgba = im.to_rgba8();
            ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw())
        });
    Done::Image { doc, name, max_side, image }
}

/// Single-flight PDF parsing: at most one worker parses a given `(doc, asset)` at a time,
/// while concurrent workers wait on the slot's `Condvar` and share the parsed `Arc<Option<Pdf>>`.
fn get_or_parse_pdf(shared: &Shared, doc: Uuid, asset: &str, bytes: Arc<Vec<u8>>) -> Arc<Option<Pdf>> {
    let key = (doc, asset.to_owned());
    {
        let cache = shared.pdfs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, existing)) = cache.iter().find(|(k, _)| *k == key) {
            return Arc::clone(existing);
        }
    }

    let (slot, is_owner) = {
        let mut inflight = shared.in_flight_pdfs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing_slot) = inflight.get(&key) {
            (Arc::clone(existing_slot), false)
        } else {
            let new_slot = Arc::new((Mutex::new(None), Condvar::new()));
            inflight.insert(key.clone(), Arc::clone(&new_slot));
            (new_slot, true)
        }
    };

    if !is_owner {
        let mut res = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        while res.is_none() {
            res = slot.1.wait(res).unwrap_or_else(|e| e.into_inner());
        }
        return res.as_ref().map(Arc::clone).unwrap_or_else(|| Arc::new(None));
    }

    let parsed = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Pdf::new(bytes).ok())) {
        Ok(p) => Arc::new(p),
        Err(payload) => {
            record_worker_error(&format!("PDF parse panicked for {doc}/{asset}: {}", panic_payload_str(&*payload)));
            Arc::new(None)
        }
    };

    {
        let mut cache = shared.pdfs.lock().unwrap_or_else(|e| e.into_inner());
        let pdf_cap = crate::perf::HardwareBudget::current().pdf_worker_parsed_cap.max(1);
        while cache.len() >= pdf_cap {
            cache.pop_front();
        }
        cache.push_back((key.clone(), Arc::clone(&parsed)));
    }
    {
        let mut res = slot.0.lock().unwrap_or_else(|e| e.into_inner());
        *res = Some(Arc::clone(&parsed));
        slot.1.notify_all();
    }
    shared.in_flight_pdfs.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
    parsed
}

fn pop_best_job(q: &mut Queue) -> Option<QueuedJob> {
    if q.jobs.is_empty() {
        return None;
    }
    let active = q.active_doc;
    let mut best_idx = 0usize;
    let mut best_score = (1u8, u8::MAX);
    for (idx, qj) in q.jobs.iter().enumerate() {
        let doc = match &qj.job {
            Job::Image { doc, .. } | Job::PdfPage { doc, .. } => *doc,
        };
        let doc_rank = if Some(doc) == active { 0 } else { 1 };
        let score = (doc_rank, qj.priority);
        if score < best_score {
            best_score = score;
            best_idx = idx;
            if score == (0, 0) {
                break;
            }
        }
    }
    q.jobs.remove(best_idx)
}

fn is_obsolete_pdf_job(shared: &Shared, doc: Uuid, index: usize, pixels: u16) -> bool {
    obsolete_pdf_job(shared, doc, index, pixels).is_some()
}

/// `None`: the page is still wanted. `Some(true)`: it scrolled far out of view (the requesting view
/// must be told so it can ask again later). `Some(false)`: its document was closed.
fn obsolete_pdf_job(shared: &Shared, doc: Uuid, index: usize, pixels: u16) -> Option<bool> {
    let q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
    if q.cancelled_docs.contains(&doc) {
        return Some(false);
    }
    if pixels > THUMB_PIXELS_MAX
        && let Some(&(min_p, max_p)) = q.doc_windows.get(&doc)
        && (index + 4 < min_p || index > max_p + 4)
    {
        return Some(true);
    }
    None
}

fn worker(shared: Arc<Shared>) {
    let publish = |done: Done| {
        let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = done.approx_bytes();
        q.done_bytes = q.done_bytes.saturating_add(bytes);
        q.done.push_back(done);
        while q.done.len() > MAX_DONE || (q.done.len() > 1 && q.done_bytes > MAX_DONE_BYTES) {
            if let Some(evicted) = q.done.pop_front() {
                q.done_bytes = q.done_bytes.saturating_sub(evicted.approx_bytes());
            }
        }
        shared.done_count.store(q.done.len(), Ordering::Release);
        drop(q);
        if let Some(w) = shared.wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w();
        }
    };
    loop {
        let qj = {
            let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(j) = pop_best_job(&mut q) {
                    break j;
                }
                q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        match qj.job {
            Job::Image { doc, name, bytes, max_side } => {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_image(doc, name.clone(), bytes, max_side))) {
                    Ok(d) => publish(d),
                    Err(payload) => {
                        record_worker_error(&format!("Image decode panicked for {doc}/{name}: {}", panic_payload_str(&*payload)));
                        publish(Done::Image { doc, name, max_side, image: None });
                    }
                }
            }
            Job::PdfPage { doc, asset, bytes, index, pixels, color_mode } => {
                // Ok(image): rendered (None = the page could not be drawn). Err(notify): dropped as
                // obsolete; `notify` is false only when the document was closed (nobody waits).
                let outcome: Result<Option<ColorImage>, bool> = (|| {
                    if let Some(notify) = obsolete_pdf_job(&shared, doc, index, pixels) {
                        return Err(notify);
                    }
                    let parsed = get_or_parse_pdf(&shared, doc, &asset, bytes);
                    if let Some(notify) = obsolete_pdf_job(&shared, doc, index, pixels) {
                        return Err(notify);
                    }
                    let Some(pdf) = parsed.as_ref().as_ref() else {
                        return Ok(None);
                    };
                    let _permit = if pixels > HEAVY_RASTER_PIXELS_THRESHOLD {
                        match acquire_heavy_raster_permit(&shared, doc, index, pixels) {
                            Some(p) => Some(p),
                            None => return Err(obsolete_pdf_job(&shared, doc, index, pixels).unwrap_or(true)),
                        }
                    } else {
                        None
                    };
                    if let Some(notify) = obsolete_pdf_job(&shared, doc, index, pixels) {
                        return Err(notify);
                    }
                    let cache = RenderCache::new();
                    Ok(match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render_page(pdf, &cache, index, pixels, color_mode)
                    })) {
                        Ok(im) => im,
                        Err(payload) => {
                            record_worker_error(&format!("PDF render panicked on {doc}/{asset} p.{}: {}", index + 1, panic_payload_str(&*payload)));
                            None
                        }
                    })
                })();
                match outcome {
                    Ok(image) => publish(Done::PdfPage { doc, asset, index, pixels, color_mode, image, cancelled: false }),
                    Err(true) => publish(Done::PdfPage { doc, asset, index, pixels, color_mode, image: None, cancelled: true }),
                    Err(false) => {}
                }
            }
        }
    }
}

fn render_page<'a>(pdf: &'a Pdf, cache: &RenderCache<'a>, index: usize, pixels: u16, color_mode: crate::model::settings::PageColorMode) -> Option<ColorImage> {
    let p = pdf.pages().get(index)?;
    let (w, h) = p.render_dimensions();
    let (scale, _est_w, _est_h) = plan_pdf_render_scale(w, h, pixels)?;
    let settings = RenderSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE, ..Default::default() };
    let bitmap = hayro::render(p, cache, &Default::default(), &settings);
    let bw = bitmap.width() as usize;
    let bh = bitmap.height() as usize;
    if bw == 0 || bh == 0 || bw > 4096 || bh > 4096 {
        return None;
    }
    let raw = bitmap.data_as_u8_slice();
    let mut out = Vec::with_capacity(bw.saturating_mul(bh));
    if color_mode == crate::model::settings::PageColorMode::Normal {
        for px in raw.chunks_exact(4) {
            out.push(Color32::from_rgba_premultiplied(px[0], px[1], px[2], px[3]));
        }
    } else {
        for px in raw.chunks_exact(4) {
            let [r, g, b] = color_mode.process_rgb([px[0], px[1], px[2]]);
            out.push(Color32::from_rgba_premultiplied(r, g, b, px[3]));
        }
    }
    Some(ColorImage {
        size: [bw, bh],
        pixels: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([10, 200, 30, 255]));
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    fn wait_for(l: &Loader, doc: Uuid) -> Vec<Done> {
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.is_empty() && t0.elapsed() < Duration::from_secs(20) {
            got = l.take(|d| matches!(d, Done::Image { doc: d2, .. } | Done::PdfPage { doc: d2, .. } if *d2 == doc));
            std::thread::sleep(Duration::from_millis(5));
        }
        got
    }

    #[test]
    fn images_are_decoded_off_the_calling_thread() {
        let l = Loader::global();
        let doc = Uuid::new_v4();
        l.submit(Job::Image { doc, name: "a.png".into(), bytes: Arc::new(png(40, 30)), max_side: FULL_IMAGE_SIDE });
        let got = wait_for(l, doc);
        match &got[0] {
            Done::Image { name, image: Some(im), .. } => {
                assert_eq!(name, "a.png");
                assert_eq!(im.size, [40, 30]);
                assert_eq!(im.pixels[0], Color32::from_rgb(10, 200, 30));
            }
            _ => panic!("expected a decoded image"),
        }
    }

    #[test]
    fn thumbnail_and_full_decodes_of_one_image_are_separate_jobs() {
        let l = Loader::global();
        let doc = Uuid::new_v4();
        let bytes = Arc::new(png(1024, 512));
        l.submit(Job::Image { doc, name: "p.png".into(), bytes: bytes.clone(), max_side: THUMB_IMAGE_SIDE });
        l.submit(Job::Image { doc, name: "p.png".into(), bytes, max_side: FULL_IMAGE_SIDE });
        let t0 = Instant::now();
        let mut got = Vec::new();
        while got.len() < 2 && t0.elapsed() < Duration::from_secs(20) {
            got.extend(l.take(|d| matches!(d, Done::Image { doc: d2, .. } if *d2 == doc)));
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut sizes: Vec<(u32, [usize; 2])> = got
            .iter()
            .filter_map(|d| match d {
                Done::Image { max_side, image: Some(im), .. } => Some((*max_side, im.size)),
                _ => None,
            })
            .collect();
        sizes.sort();
        assert_eq!(sizes, vec![(THUMB_IMAGE_SIDE, [256, 128]), (FULL_IMAGE_SIDE, [1024, 512])]);
    }

    #[test]
    fn a_page_dropped_as_out_of_view_is_reported_cancelled_not_lost() {
        // Before: the job vanished silently and the view waited 3 s (holding an in-flight slot).
        let l = Loader::global();
        let doc = Uuid::new_v4();
        l.set_doc_window(doc, 100, 110, false);
        l.submit(Job::PdfPage {
            doc,
            asset: "x.pdf".into(),
            bytes: Arc::new(b"not a pdf".to_vec()),
            index: 0,
            pixels: 1536,
            color_mode: crate::model::settings::PageColorMode::Normal,
        });
        let got = wait_for(l, doc);
        assert!(matches!(&got[0], Done::PdfPage { cancelled: true, image: None, .. }));
        l.cancel_doc(doc);
    }

    #[test]
    fn pdf_render_scale_bounds_extreme_boxes_before_allocation() {
        assert!(plan_pdf_render_scale(0.0, 500.0, 1536).is_none());
        assert!(plan_pdf_render_scale(f32::NAN, 500.0, 1536).is_none());
        assert!(plan_pdf_render_scale(-10.0, 200.0, 1536).is_none());
        let (scale, ew, eh) = plan_pdf_render_scale(50_000.0, 50_000.0, 2560).expect("valid huge sheet");
        assert!(scale > 0.0 && ew <= 4096 && eh <= 4096);
        let (_s2, tw, th) = plan_pdf_render_scale(100_000.0, 120.0, 2560).expect("valid thin banner");
        assert!(tw <= 4096 && th >= 1 && tw * th <= 16_777_216);
    }

    #[test]
    fn a_broken_file_is_reported_as_failed_not_hung() {
        let l = Loader::global();
        let doc = Uuid::new_v4();
        l.submit(Job::Image { doc, name: "bad".into(), bytes: Arc::new(vec![1, 2, 3, 4]), max_side: FULL_IMAGE_SIDE });
        assert!(matches!(&wait_for(l, doc)[0], Done::Image { image: None, .. }));
        l.submit(Job::PdfPage { doc, asset: "x.pdf".into(), bytes: Arc::new(b"not a pdf".to_vec()), index: 0, pixels: 768, color_mode: crate::model::settings::PageColorMode::Normal });
        assert!(matches!(&wait_for(l, doc)[0], Done::PdfPage { image: None, .. }));
    }

    #[test]
    fn results_are_only_handed_to_whoever_asked() {
        let l = Loader::global();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        l.submit(Job::Image { doc: a, name: "1".into(), bytes: Arc::new(png(8, 8)), max_side: FULL_IMAGE_SIDE });
        l.submit(Job::Image { doc: b, name: "2".into(), bytes: Arc::new(png(8, 8)), max_side: FULL_IMAGE_SIDE });
        let for_a = wait_for(l, a);
        assert_eq!(for_a.len(), 1);
        let for_b = wait_for(l, b);
        assert!(matches!(&for_b[0], Done::Image { name, .. } if name == "2"));
    }

    #[test]
    fn take_limited_caps_per_frame_and_reports_remaining() {
        let l = Loader::global();
        let doc = Uuid::new_v4();
        for i in 0..4 {
            l.submit_prioritized(Job::Image { doc, name: format!("img_{i}.png"), bytes: Arc::new(png(8, 8)), max_side: FULL_IMAGE_SIDE }, 0);
        }
        let mut collected = Vec::new();
        let t0 = Instant::now();
        while collected.len() < 4 && t0.elapsed() < Duration::from_secs(10) {
            let (batch, _more) = l.take_limited(
                |d| matches!(d, Done::Image { doc: d2, .. } if *d2 == doc),
                2,
            );
            assert!(batch.len() <= 2);
            collected.extend(batch);
            if collected.len() < 4 {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert_eq!(collected.len(), 4);
    }

    #[test]
    fn single_flight_parse_deduplicates_concurrent_calls() {
        let shared = Arc::new(Shared {
            q: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            wake: Mutex::new(None),
            done_count: AtomicUsize::new(0),
            alive_workers: AtomicUsize::new(0),
            pdfs: Mutex::new(VecDeque::new()),
            in_flight_pdfs: Mutex::new(HashMap::new()),
            raster_permits: (Mutex::new(0), Condvar::new()),
        });
        let doc = Uuid::new_v4();
        let bytes = Arc::new(b"not a real pdf".to_vec());
        let s1 = Arc::clone(&shared);
        let b1 = Arc::clone(&bytes);
        let s2 = Arc::clone(&shared);
        let b2 = Arc::clone(&bytes);
        let h1 = std::thread::spawn(move || get_or_parse_pdf(&s1, doc, "a.pdf", b1));
        let h2 = std::thread::spawn(move || get_or_parse_pdf(&s2, doc, "a.pdf", b2));
        let r1 = h1.join().unwrap();
        let r2 = h2.join().unwrap();
        assert!(Arc::ptr_eq(&r1, &r2), "concurrent callers must share one parsed Arc");
    }

    #[test]
    fn cancel_doc_evicts_queued_and_done_jobs_and_reports_healthy_workers() {
        let l = Loader::global();
        assert!(l.alive_workers() >= 1);
        let doc = Uuid::new_v4();
        l.submit_prioritized(Job::Image { doc, name: "k.png".into(), bytes: Arc::new(png(8, 8)), max_side: FULL_IMAGE_SIDE }, 0);
        l.cancel_doc(doc);
        let (taken, _) = l.take_limited(|d| matches!(d, Done::Image { doc: d2, .. } if *d2 == doc), 10);
        assert!(taken.is_empty());
    }
}
