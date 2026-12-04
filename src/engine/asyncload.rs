//! Decoding page images and rendering PDF pages on a background thread. Both used to run on the UI
//! thread the first time a page came into view, a visible hitch for every new page while scrolling.
//!
//! * Newest request first: scrolling past pages makes their requests worthless, so the queue is a
//!   stack and anything beyond `MAX_QUEUE` falls off the old end.
//! * The caller decides what to show while a result is pending (a stand-in at another resolution,
//!   or the vector placeholder), so nothing flashes blank.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use egui::{Color32, ColorImage};
use hayro::{RenderCache, RenderSettings, hayro_syntax::Pdf};
use uuid::Uuid;

const MAX_QUEUE: usize = 24;
const MAX_DONE: usize = 64;

pub enum Job {
    Image { doc: Uuid, name: String, bytes: Arc<Vec<u8>> },
    PdfPage { doc: Uuid, asset: String, bytes: Arc<Vec<u8>>, index: usize, pixels: u16, color_mode: crate::model::settings::PageColorMode },
}

pub enum Done {
    Image { doc: Uuid, name: String, image: Option<ColorImage> },
    PdfPage { doc: Uuid, asset: String, index: usize, pixels: u16, color_mode: crate::model::settings::PageColorMode, image: Option<ColorImage> },
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    done: VecDeque<Done>,
}

struct Shared {
    q: Mutex<Queue>,
    cv: Condvar,
    wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    done_count: AtomicUsize,
}

pub struct Loader {
    shared: Arc<Shared>,
}

impl Loader {
    /// The process-wide loader (2 parallel decode/PDF worker threads).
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
        });
        let workers = crate::perf::HardwareBudget::current().loader_threads;
        for idx in 0..workers {
            let s = shared.clone();
            let _ = std::thread::Builder::new().name(format!("notesys-loader-{idx}")).spawn(move || worker(s));
        }
        Self { shared }
    }

    /// Called after every finished job (the app asks for a repaint).
    pub fn set_wake(&self, f: Box<dyn Fn() + Send + Sync>) {
        *self.shared.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    pub fn submit(&self, job: Job) {
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.jobs.push_front(job);
        q.jobs.truncate(MAX_QUEUE);
        drop(q);
        self.shared.cv.notify_one();
    }

    /// Remove and return the finished jobs `want` accepts.
    /// Fast lock-free exit when no completed jobs are queued.
    pub fn take(&self, want: impl Fn(&Done) -> bool) -> Vec<Done> {
        if self.shared.done_count.load(Ordering::Acquire) == 0 {
            return Vec::new();
        }
        let mut q = self.shared.q.lock().unwrap_or_else(|e| e.into_inner());
        if q.done.is_empty() {
            self.shared.done_count.store(0, Ordering::Release);
            return Vec::new();
        }
        let mut taken = Vec::new();
        let mut kept = VecDeque::with_capacity(q.done.len());
        while let Some(d) = q.done.pop_front() {
            if want(&d) {
                taken.push(d);
            } else {
                kept.push_back(d);
            }
        }
        self.shared.done_count.store(kept.len(), Ordering::Release);
        q.done = kept;
        taken
    }
}

fn decode_image(doc: Uuid, name: String, bytes: Arc<Vec<u8>>) -> Done {
    let image = image::load_from_memory(&bytes).ok().map(|im| {
        let im = im.to_rgba8();
        ColorImage::from_rgba_unmultiplied([im.width() as usize, im.height() as usize], im.as_raw())
    });
    Done::Image { doc, name, image }
}

fn worker(shared: Arc<Shared>) {
    // Parsed PDFs kept per worker; while sequential pages of the same PDF arrive, a stack-scoped
    // `RenderCache` stays warm across pages without self-referential lifetimes or `unsafe`.
    let mut pdfs: VecDeque<((Uuid, String), Option<Pdf>)> = VecDeque::new();
    let mut carry: Option<Job> = None;
    let publish = |done: Done| {
        let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
        q.done.push_back(done);
        while q.done.len() > MAX_DONE {
            q.done.pop_front();
        }
        shared.done_count.store(q.done.len(), Ordering::Release);
        drop(q);
        if let Some(w) = shared.wake.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w();
        }
    };
    loop {
        let first = match carry.take() {
            Some(j) => j,
            None => {
                let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    if let Some(j) = q.jobs.pop_front() {
                        break j;
                    }
                    q = shared.cv.wait(q).unwrap_or_else(|e| e.into_inner());
                }
            }
        };
        match first {
            Job::Image { doc, name, bytes } => {
                if let Ok(d) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_image(doc, name, bytes))) {
                    publish(d);
                }
            }
            Job::PdfPage { doc, asset, bytes, index, pixels, color_mode } => {
                let key = (doc, asset.clone());
                let slot = match pdfs.iter().position(|(k, _)| *k == key) {
                    Some(i) => i,
                    None => {
                        let pdf_cap = crate::perf::HardwareBudget::current().pdf_worker_parsed_cap.max(1);
                        while pdfs.len() >= pdf_cap {
                            pdfs.pop_front();
                        }
                        pdfs.push_back((key, Pdf::new(bytes).ok()));
                        pdfs.len() - 1
                    }
                };
                if let Some(pdf) = pdfs[slot].1.as_ref() {
                    let cache = RenderCache::new();
                    let img = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        render_page(pdf, &cache, index, pixels, color_mode)
                    }))
                    .unwrap_or(None);
                    publish(Done::PdfPage { doc, asset: asset.clone(), index, pixels, color_mode, image: img });
                    loop {
                        let next_job = {
                            let mut q = shared.q.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(j) = q.jobs.pop_front() {
                                Some(j)
                            } else {
                                let (mut q2, _) = shared
                                    .cv
                                    .wait_timeout(q, std::time::Duration::from_millis(250))
                                    .unwrap_or_else(|e| e.into_inner());
                                q2.jobs.pop_front()
                            }
                        };
                        match next_job {
                            None => break,
                            Some(Job::Image { doc: idoc, name, bytes }) => {
                                if let Ok(d) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode_image(idoc, name, bytes))) {
                                    publish(d);
                                }
                            }
                            Some(Job::PdfPage { doc: d2, asset: a2, bytes: _, index: i2, pixels: p2, color_mode: c2 })
                                if d2 == doc && a2 == asset =>
                            {
                                let img = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    render_page(pdf, &cache, i2, p2, c2)
                                }))
                                .unwrap_or(None);
                                publish(Done::PdfPage { doc: d2, asset: a2, index: i2, pixels: p2, color_mode: c2, image: img });
                            }
                            Some(other) => {
                                carry = Some(other);
                                break;
                            }
                        }
                    }
                } else {
                    publish(Done::PdfPage { doc, asset, index, pixels, color_mode, image: None });
                }
            }
        }
    }
}

fn render_page<'a>(pdf: &'a Pdf, cache: &RenderCache<'a>, index: usize, pixels: u16, color_mode: crate::model::settings::PageColorMode) -> Option<ColorImage> {
    let p = pdf.pages().get(index)?;
    let (w, h) = p.render_dimensions();
    let scale = f32::from(pixels) / w.max(h).max(1.0);
    let settings = RenderSettings { x_scale: scale, y_scale: scale, bg_color: hayro::vello_cpu::color::palette::css::WHITE, ..Default::default() };
    let bitmap = hayro::render(p, cache, &Default::default(), &settings);
    let pixels = if color_mode == crate::model::settings::PageColorMode::Normal {
        bitmap.data_as_u8_slice().chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3])).collect()
    } else {
        bitmap
            .data_as_u8_slice()
            .chunks_exact(4)
            .map(|p| {
                let [r, g, b] = color_mode.process_rgb([p[0], p[1], p[2]]);
                Color32::from_rgba_premultiplied(r, g, b, p[3])
            })
            .collect()
    };
    Some(ColorImage {
        size: [bitmap.width() as usize, bitmap.height() as usize],
        pixels,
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
        l.submit(Job::Image { doc, name: "a.png".into(), bytes: Arc::new(png(40, 30)) });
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
    fn a_broken_file_is_reported_as_failed_not_hung() {
        let l = Loader::global();
        let doc = Uuid::new_v4();
        l.submit(Job::Image { doc, name: "bad".into(), bytes: Arc::new(vec![1, 2, 3, 4]) });
        assert!(matches!(&wait_for(l, doc)[0], Done::Image { image: None, .. }));
        l.submit(Job::PdfPage { doc, asset: "x.pdf".into(), bytes: Arc::new(b"not a pdf".to_vec()), index: 0, pixels: 768, color_mode: crate::model::settings::PageColorMode::Normal });
        assert!(matches!(&wait_for(l, doc)[0], Done::PdfPage { image: None, .. }));
    }

    #[test]
    fn results_are_only_handed_to_whoever_asked() {
        let l = Loader::global();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        l.submit(Job::Image { doc: a, name: "1".into(), bytes: Arc::new(png(8, 8)) });
        l.submit(Job::Image { doc: b, name: "2".into(), bytes: Arc::new(png(8, 8)) });
        let for_a = wait_for(l, a);
        assert_eq!(for_a.len(), 1);
        let for_b = wait_for(l, b);
        assert!(matches!(&for_b[0], Done::Image { name, .. } if name == "2"));
    }
}
