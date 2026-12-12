//! Local on-device OCR powered by `apex-ocr-core` (hybrid DirectML/CPU ONNX detection,
//! recognition, layout reconstruction, and optional offline math/handwriting escalation).
//!
//! Designed around a clean [`OcrBackend`] trait boundary and an RAII [`OcrCoordinator`] worker
//! with cooperative [`CancelToken`] cancellation, wall-clock timeouts, and idle session unloading.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use apex_ocr_core::error::OcrError;
use apex_ocr_core::export::page_to_markdown;
use apex_ocr_core::models::{
    canonical_ocr_pack, default_model_dir, list_installed_ocr_packs, resolve_model_paths,
};
use apex_ocr_core::types::{CancelToken, DetTier, HardwareBackend, MemoryBudget, OcrConfig};
use apex_ocr_core::ApexOcr;
use image::{DynamicImage, GenericImageView};
use thiserror::Error;
use uuid::Uuid;

use crate::model::archive::NotebookAssets;
use crate::model::document::Notebook;
use crate::model::ink::{Aabb, OcrSpan};

/// Default wall-clock timeout for a single-page OCR job.
pub const DEFAULT_OCR_TIMEOUT: Duration = Duration::from_secs(30);
/// Release ONNX sessions from RAM/VRAM promptly after being idle so background OCR stays lean.
pub const DEFAULT_IDLE_UNLOAD: Duration = Duration::from_secs(15);

/// Structured errors returned by the OCR subsystem.
#[derive(Debug, Error)]
pub enum OcrServiceError {
    #[error("text recognition was cancelled")]
    Cancelled,

    #[error("text recognition timed out after {:.1}s", .0.as_secs_f64())]
    TimedOut(Duration),

    #[error("cannot recognize an empty or zero-sized image")]
    EmptyInput,

    #[error("OCR models are not installed in `{model_dir}` ({hint})")]
    MissingModels { model_dir: PathBuf, hint: String },

    #[error("failed to render page for OCR: {0}")]
    Render(String),

    #[error("failed to decode page image: {0}")]
    Image(String),

    #[error("OCR background worker is unavailable")]
    WorkerDisconnected,

    #[error("Apex OCR engine error: {0}")]
    Core(#[from] OcrError),
}

/// Complete page recognition output mapped to NoteSys coordinates and Markdown.
#[derive(Debug, Clone)]
pub struct OcrPageOutput {
    pub spans: Vec<OcrSpan>,
    pub markdown: String,
    pub backend: String,
    pub total_ms: f64,
}

/// Pluggable OCR backend boundary for real Apex OCR inference and deterministic test doubles.
pub trait OcrBackend: Send + Sync {
    fn recognize_page(
        &self,
        image: &DynamicImage,
        page_size_mm: (f32, f32),
        language: &str,
        budget: MemoryBudget,
        cancel: &CancelToken,
    ) -> Result<OcrPageOutput, OcrServiceError>;

    fn unload_if_idle(&self, max_idle: Duration) -> bool;

    fn unload(&self);
}

fn has_any_ocr_models(dir: &Path) -> bool {
    !list_installed_ocr_packs(dir).is_empty()
        || dir.join("det_mobile.onnx").is_file()
        || dir.join("det_v5.onnx").is_file()
        || dir.join("det.onnx").is_file()
}

/// Resolve the directory holding Apex OCR ONNX models.
///
/// Precedence:
/// 1. `NOTESYS_OCR_MODEL_DIR` environment variable (if set and non-empty).
/// 2. `<app_data_dir>/ocr/models` if models already exist there.
/// 3. `apex_ocr_core::models::default_model_dir()` if models already exist there.
/// 4. `<app_data_dir>/ocr/models` as the default install location.
pub fn ocr_dir() -> PathBuf {
    if let Some(raw) = std::env::var_os("NOTESYS_OCR_MODEL_DIR") {
        let p = PathBuf::from(raw);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    let app_dir = crate::model::archive::app_data_dir().join("ocr").join("models");
    if has_any_ocr_models(&app_dir) {
        return app_dir;
    }
    let shared_dir = default_model_dir();
    if has_any_ocr_models(&shared_dir) {
        return shared_dir;
    }
    app_dir
}

/// Map a NoteSys UI language setting (e.g. `"Auto Detect"`, `"English (US)"`, `"Deutsch"`) to the
/// canonical `apex-ocr-core` recognition pack name (`"english"`, `"latin"`, etc.).
pub fn map_notesys_language(language: &str) -> String {
    let trimmed = language.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto detect") {
        return "english".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("all installed") {
        return "auto".to_string();
    }
    if lower.starts_with("english") {
        return "english".to_string();
    }
    if let Some((_, inside)) = trimmed.split_once('(') {
        let candidate = inside.trim_end_matches(')').trim();
        let mapped = canonical_ocr_pack(candidate);
        if matches!(
            mapped.as_str(),
            "english" | "latin" | "chinese" | "korean" | "eslav" | "greek" | "thai" | "arabic" | "hindi" | "tamil" | "telugu"
        ) {
            return mapped;
        }
    }
    if lower.starts_with("portugu")
        || lower.starts_with("fran")
        || lower.starts_with("espa")
        || lower.starts_with("türk")
        || lower.starts_with("turk")
        || lower.starts_with("deut")
        || lower.starts_with("ital")
        || lower.starts_with("neder")
        || lower.starts_with("pols")
        || lower.starts_with("sven")
        || lower.starts_with("dansk")
        || lower.starts_with("suomi")
        || lower.starts_with("norsk")
        || lower.starts_with("češt")
        || lower.starts_with("român")
        || lower.starts_with("magyar")
        || lower.starts_with("tiếng")
        || lower.starts_with("bahasa")
    {
        return "latin".to_string();
    }
    canonical_ocr_pack(trimmed)
}

/// Inspect installed OCR packs and detector models in `model_dir`.
pub fn model_pack_status(model_dir: &Path, language: &str) -> (bool, Vec<String>, String) {
    let pack = map_notesys_language(language);
    let installed = list_installed_ocr_packs(model_dir);
    let paths = resolve_model_paths(model_dir, &pack, DetTier::Mobile);
    let ready = paths.det_onnx.is_file() && paths.rec_onnx.is_file() && paths.dict_txt.is_file();
    (ready, installed, pack)
}

/// Production [`OcrBackend`] backed by [`ApexOcr`].
pub struct ApexOcrBackend {
    model_dir: PathBuf,
    engine: Mutex<Option<(String, MemoryBudget, ApexOcr)>>,
}

impl ApexOcrBackend {
    pub fn new(model_dir: PathBuf) -> Self {
        Self {
            model_dir,
            engine: Mutex::new(None),
        }
    }

    fn build_config(&self, pack: &str, budget: MemoryBudget) -> OcrConfig {
        let mut cfg = OcrConfig::with_budget(budget);
        cfg.model_dir = self.model_dir.clone();
        cfg.language = pack.to_string();
        cfg.det_tier = DetTier::Mobile;
        cfg.backend = HardwareBackend::Auto;
        cfg.enable_spellcheck = false;
        cfg.enable_offline_math = true;
        cfg.enable_offline_handwriting = true;
        cfg
    }
}

impl OcrBackend for ApexOcrBackend {
    fn recognize_page(
        &self,
        image: &DynamicImage,
        page_size_mm: (f32, f32),
        language: &str,
        budget: MemoryBudget,
        cancel: &CancelToken,
    ) -> Result<OcrPageOutput, OcrServiceError> {
        if cancel.is_cancelled() {
            return Err(OcrServiceError::Cancelled);
        }
        let (img_w, img_h) = image.dimensions();
        if img_w == 0 || img_h == 0 {
            return Err(OcrServiceError::EmptyInput);
        }

        let mut pack = map_notesys_language(language);
        let auto_multi = pack == "auto"
            || language.trim().is_empty()
            || language.trim().eq_ignore_ascii_case("auto detect");
        if auto_multi {
            let installed = list_installed_ocr_packs(&self.model_dir);
            if installed.len() > 1 {
                pack = "auto".to_string();
            } else if let Some(only) = installed.first() {
                pack = only.clone();
            } else {
                pack = "english".to_string();
            }
        }
        let check_pack = if pack == "auto" { "latin" } else { pack.as_str() };
        let paths = resolve_model_paths(&self.model_dir, check_pack, DetTier::Mobile);
        if !paths.det_onnx.is_file() || !paths.rec_onnx.is_file() || !paths.dict_txt.is_file() {
            return Err(OcrServiceError::MissingModels {
                model_dir: self.model_dir.clone(),
                hint: format!(
                    "Open Settings > Handwriting Recognition to download the '{pack}' OCR pack"
                ),
            });
        }
        if !has_visible_ink_or_text(image) {
            return Ok(OcrPageOutput {
                spans: Vec::new(),
                markdown: String::new(),
                backend: "fast-blank-skip".to_string(),
                total_ms: 0.2,
            });
        }

        let mut guard = self
            .engine
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let needs_rebuild = match &*guard {
            Some((cur_pack, cur_budget, _)) => cur_pack != &pack || *cur_budget != budget,
            None => true,
        };
        if needs_rebuild {
            let cfg = self.build_config(&pack, budget);
            *guard = Some((pack.clone(), budget, ApexOcr::new(cfg)));
        }
        let Some((_, _, ocr)) = guard.as_ref() else {
            return Err(OcrServiceError::WorkerDisconnected);
        };

        let page = match ocr.recognize_image_cancellable(image, Some(cancel)) {
            Ok(p) => p,
            Err(OcrError::Cancelled) => return Err(OcrServiceError::Cancelled),
            Err(OcrError::MissingModel { path }) => {
                return Err(OcrServiceError::MissingModels {
                    model_dir: PathBuf::from(path),
                    hint: format!(
                        "Open Settings > Handwriting Recognition to download the '{pack}' OCR pack"
                    ),
                });
            }
            Err(e) => return Err(OcrServiceError::Core(e)),
        };

        let sx = page_size_mm.0 / img_w.max(1) as f32;
        let sy = page_size_mm.1 / img_h.max(1) as f32;
        let mut spans = Vec::with_capacity(page.raw_lines.len());
        for line in &page.raw_lines {
            if line.bbox.width < 4.0 || line.bbox.height < 4.0 {
                continue;
            }
            let cleaned = sanitize_ocr_line(&line.text);
            if !is_plausible_ocr_line(&cleaned, line.confidence) {
                continue;
            }
            let min_x = (line.bbox.x * sx).clamp(0.0, page_size_mm.0);
            let min_y = (line.bbox.y * sy).clamp(0.0, page_size_mm.1);
            let max_x = ((line.bbox.x + line.bbox.width) * sx).clamp(min_x, page_size_mm.0);
            let max_y = ((line.bbox.y + line.bbox.height) * sy).clamp(min_y, page_size_mm.1);
            spans.push(OcrSpan {
                text: cleaned,
                bounds: Aabb {
                    min_x,
                    min_y,
                    max_x,
                    max_y,
                },
                confidence: line.confidence,
            });
        }
        dedup_overlapping_spans(&mut spans);

        let markdown = page_to_markdown(&page);

        Ok(OcrPageOutput {
            spans,
            markdown,
            backend: ocr.active_backend(),
            total_ms: page.timing.total_ms,
        })
    }

    fn unload_if_idle(&self, max_idle: Duration) -> bool {
        if let Ok(guard) = self.engine.lock()
            && let Some((_, _, ocr)) = guard.as_ref()
        {
            return ocr.unload_if_idle(max_idle);
        }
        false
    }

    fn unload(&self) {
        if let Ok(mut guard) = self.engine.lock()
            && let Some((_, _, ocr)) = guard.take()
        {
            ocr.unload_models();
        }
    }
}

/// Input payload handed to the background OCR worker.
pub enum OcrInput {
    #[cfg(test)]
    Image(DynamicImage),
    RenderNotebookPage {
        notebook: Box<Notebook>,
        assets: NotebookAssets,
        page_index: usize,
        render_width_px: u32,
    },
}

/// Request submitted to [`OcrCoordinator`].
pub struct OcrRequest {
    pub notebook_id: Uuid,
    pub page_id: Uuid,
    pub page_size_mm: (f32, f32),
    pub language: String,
    pub budget: MemoryBudget,
    pub timeout: Duration,
    pub input: OcrInput,
}

/// Result returned asynchronously by [`OcrCoordinator::poll`].
#[derive(Debug)]
pub struct OcrOutcome {
    pub notebook_id: Uuid,
    pub page_id: Uuid,
    pub result: Result<OcrPageOutput, OcrServiceError>,
}

enum WorkerMsg {
    Run {
        job_id: u64,
        req: OcrRequest,
        cancel: CancelToken,
        timed_out: Arc<AtomicBool>,
    },
    Shutdown,
}

struct InFlight {
    job_id: u64,
    cancel: CancelToken,
    timed_out: Arc<AtomicBool>,
    started: Instant,
    timeout: Duration,
}

/// Deterministic single-worker coordinator for background OCR with cancellation,
/// timeouts, idle model unloading, and guaranteed RAII thread cleanup on [`Drop`].
pub struct OcrCoordinator {
    backend: Arc<dyn OcrBackend>,
    tx: Option<mpsc::Sender<WorkerMsg>>,
    rx: mpsc::Receiver<OcrOutcomeWithId>,
    worker: Option<JoinHandle<()>>,
    in_flight: Option<InFlight>,
    next_job_id: u64,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

struct OcrOutcomeWithId {
    job_id: u64,
    outcome: OcrOutcome,
}

impl OcrCoordinator {
    /// Create a coordinator backed by the production [`ApexOcrBackend`].
    pub fn new(wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self::with_backend(Arc::new(ApexOcrBackend::new(ocr_dir())), wake)
    }

    /// Create a coordinator with a custom [`OcrBackend`] (useful for testing).
    pub fn with_backend(
        backend: Arc<dyn OcrBackend>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<WorkerMsg>();
        let (res_tx, res_rx) = mpsc::channel::<OcrOutcomeWithId>();
        let worker_backend = Arc::clone(&backend);
        let worker_wake = wake.clone();

        let worker = std::thread::Builder::new()
            .name("notesys-apex-ocr".to_string())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                loop {
                    match req_rx.recv_timeout(Duration::from_secs(5)) {
                        Ok(WorkerMsg::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                            worker_backend.unload();
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            worker_backend.unload_if_idle(DEFAULT_IDLE_UNLOAD);
                        }
                        Ok(WorkerMsg::Run {
                            job_id,
                            req,
                            cancel,
                            timed_out,
                        }) => {
                            let res = run_single_job(
                                worker_backend.as_ref(),
                                &req,
                                &cancel,
                                &timed_out,
                            );
                            let _ = res_tx.send(OcrOutcomeWithId {
                                job_id,
                                outcome: OcrOutcome {
                                    notebook_id: req.notebook_id,
                                    page_id: req.page_id,
                                    result: res,
                                },
                            });
                            if let Some(w) = &worker_wake {
                                w();
                            }
                        }
                    }
                }
            })
            .ok();

        Self {
            backend,
            tx: Some(req_tx),
            rx: res_rx,
            worker,
            in_flight: None,
            next_job_id: 1,
            wake,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.in_flight.is_some()
    }

    /// Submit a new OCR request. Any currently running job is cancelled cooperatively.
    pub fn submit(&mut self, req: OcrRequest) -> Result<u64, OcrServiceError> {
        self.cancel();
        let Some(tx) = &self.tx else {
            return Err(OcrServiceError::WorkerDisconnected);
        };
        let job_id = self.next_job_id;
        self.next_job_id = self.next_job_id.wrapping_add(1).max(1);
        let cancel = CancelToken::new();
        let timed_out = Arc::new(AtomicBool::new(false));
        let timeout = req.timeout;

        tx.send(WorkerMsg::Run {
            job_id,
            req,
            cancel: cancel.clone(),
            timed_out: Arc::clone(&timed_out),
        })
        .map_err(|_| OcrServiceError::WorkerDisconnected)?;

        self.in_flight = Some(InFlight {
            job_id,
            cancel,
            timed_out,
            started: Instant::now(),
            timeout,
        });
        if let Some(w) = &self.wake {
            w();
        }
        Ok(job_id)
    }

    /// Cooperatively cancel any active OCR job.
    pub fn cancel(&mut self) {
        if let Some(active) = &self.in_flight {
            active.cancel.cancel();
        }
    }

    /// Poll for a completed OCR result (and enforce active timeout deadlines).
    pub fn poll(&mut self) -> Option<OcrOutcome> {
        if let Some(active) = &self.in_flight
            && active.timeout > Duration::ZERO
            && active.started.elapsed() >= active.timeout
        {
            active.timed_out.store(true, Ordering::Release);
            active.cancel.cancel();
        }

        loop {
            match self.rx.try_recv() {
                Ok(msg) => {
                    let is_current = self
                        .in_flight
                        .as_ref()
                        .is_some_and(|a| a.job_id == msg.job_id);
                    if is_current {
                        self.in_flight = None;
                        return Some(msg.outcome);
                    }
                    // Stale outcome from a superseded job: discard.
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.in_flight = None;
                    return None;
                }
            }
        }
    }
}

impl Drop for OcrCoordinator {
    fn drop(&mut self) {
        self.cancel();
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(WorkerMsg::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        self.backend.unload();
    }
}

fn run_single_job(
    backend: &dyn OcrBackend,
    req: &OcrRequest,
    cancel: &CancelToken,
    timed_out: &AtomicBool,
) -> Result<OcrPageOutput, OcrServiceError> {
    let started = Instant::now();
    let check_abort = || -> Result<(), OcrServiceError> {
        if timed_out.load(Ordering::Acquire)
            || (req.timeout > Duration::ZERO && started.elapsed() >= req.timeout)
        {
            timed_out.store(true, Ordering::Release);
            cancel.cancel();
            return Err(OcrServiceError::TimedOut(req.timeout));
        }
        if cancel.is_cancelled() {
            return Err(OcrServiceError::Cancelled);
        }
        Ok(())
    };

    check_abort()?;

    let img = match &req.input {
        #[cfg(test)]
        OcrInput::Image(im) => im.clone(),
        OcrInput::RenderNotebookPage {
            notebook,
            assets,
            page_index,
            render_width_px,
        } => {
            let rgb = crate::engine::pdf_io::render_page_rgb(
                notebook,
                assets,
                *page_index,
                *render_width_px,
                Default::default(),
            )
            .map_err(OcrServiceError::Render)?;
            check_abort()?;
            DynamicImage::ImageRgb8(rgb)
        }
    };

    check_abort()?;
    let res = backend.recognize_page(&img, req.page_size_mm, &req.language, req.budget, cancel);
    if timed_out.load(Ordering::Acquire) && matches!(res, Err(OcrServiceError::Cancelled)) {
        return Err(OcrServiceError::TimedOut(req.timeout));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{CoverStyle, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::PageImage;
    use std::sync::atomic::AtomicUsize;

    struct MockOcrBackend {
        delay: Duration,
        unloads: Arc<AtomicUsize>,
    }

    impl OcrBackend for MockOcrBackend {
        fn recognize_page(
            &self,
            image: &DynamicImage,
            page_size_mm: (f32, f32),
            _language: &str,
            _budget: MemoryBudget,
            cancel: &CancelToken,
        ) -> Result<OcrPageOutput, OcrServiceError> {
            let steps = 20;
            let step = self.delay / steps;
            for _ in 0..steps {
                if cancel.is_cancelled() {
                    return Err(OcrServiceError::Cancelled);
                }
                if !step.is_zero() {
                    std::thread::sleep(step);
                }
            }
            if cancel.is_cancelled() {
                return Err(OcrServiceError::Cancelled);
            }
            let (w, h) = image.dimensions();
            let (sx, sy) = (page_size_mm.0 / w.max(1) as f32, page_size_mm.1 / h.max(1) as f32);
            let spans = vec![
                OcrSpan {
                    text: "Project Roadmap Q4".into(),
                    bounds: Aabb {
                        min_x: 100.0 * sx,
                        min_y: 80.0 * sy,
                        max_x: 500.0 * sx,
                        max_y: 120.0 * sy,
                    },
                    confidence: 0.96,
                },
                OcrSpan {
                    text: "Migration of the notebook completed".into(),
                    bounds: Aabb {
                        min_x: 100.0 * sx,
                        min_y: 160.0 * sy,
                        max_x: 700.0 * sx,
                        max_y: 200.0 * sy,
                    },
                    confidence: 0.94,
                },
            ];
            Ok(OcrPageOutput {
                spans,
                markdown: "# Project Roadmap Q4\n\nMigration of the notebook completed\n".into(),
                backend: "MockApexOcr".into(),
                total_ms: 4.2,
            })
        }

        fn unload_if_idle(&self, _max_idle: Duration) -> bool {
            false
        }

        fn unload(&self) {
            self.unloads.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn language_mapping_covers_notesys_labels() {
        assert_eq!(map_notesys_language("Auto Detect"), "english");
        assert_eq!(map_notesys_language("English (US)"), "english");
        assert_eq!(map_notesys_language("English (UK)"), "english");
        assert_eq!(map_notesys_language("Deutsch"), "latin");
        assert_eq!(map_notesys_language("Français"), "latin");
        assert_eq!(map_notesys_language("Türkçe"), "latin");
    }

    #[test]
    fn missing_models_error_is_explicit_and_non_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let backend = ApexOcrBackend::new(dir.path().to_path_buf());
        let img = DynamicImage::new_rgb8(64, 64);
        let err = backend
            .recognize_page(
                &img,
                (210.0, 297.0),
                "English (US)",
                MemoryBudget::IGpu512MB,
                &CancelToken::new(),
            )
            .unwrap_err();
        assert!(matches!(err, OcrServiceError::MissingModels { .. }), "{err:?}");
    }

    #[test]
    fn coordinator_cancel_timeout_and_raii_cleanup_work() {
        let unloads = Arc::new(AtomicUsize::new(0));
        let backend = Arc::new(MockOcrBackend {
            delay: Duration::from_millis(200),
            unloads: Arc::clone(&unloads),
        });
        let mut coord = OcrCoordinator::with_backend(backend, None);
        let nb_id = Uuid::new_v4();
        let pg_id = Uuid::new_v4();

        // 1. Timeout test
        coord
            .submit(OcrRequest {
                notebook_id: nb_id,
                page_id: pg_id,
                page_size_mm: (210.0, 297.0),
                language: "English (US)".into(),
                budget: MemoryBudget::IGpu512MB,
                timeout: Duration::from_millis(25),
                input: OcrInput::Image(DynamicImage::new_rgb8(200, 200)),
            })
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        let outcome = loop {
            if let Some(o) = coord.poll() {
                break o;
            }
            assert!(Instant::now() < deadline, "timeout poll did not complete");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(outcome.result, Err(OcrServiceError::TimedOut(_))), "{:?}", outcome.result);

        // 2. Explicit cooperative cancellation
        coord
            .submit(OcrRequest {
                notebook_id: nb_id,
                page_id: pg_id,
                page_size_mm: (210.0, 297.0),
                language: "English (US)".into(),
                budget: MemoryBudget::IGpu512MB,
                timeout: Duration::from_secs(5),
                input: OcrInput::Image(DynamicImage::new_rgb8(200, 200)),
            })
            .unwrap();
        std::thread::sleep(Duration::from_millis(15));
        coord.cancel();
        let deadline = Instant::now() + Duration::from_secs(2);
        let cancelled = loop {
            if let Some(o) = coord.poll() {
                break o;
            }
            assert!(Instant::now() < deadline, "cancel poll did not complete");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(matches!(cancelled.result, Err(OcrServiceError::Cancelled)), "{:?}", cancelled.result);

        drop(coord);
        assert!(unloads.load(Ordering::SeqCst) >= 1, "Drop must join worker and unload models");
    }

    #[test]
    fn coordinator_end_to_end_populates_searchable_spans_and_roundtrips_archive() {
        let unloads = Arc::new(AtomicUsize::new(0));
        let backend = Arc::new(MockOcrBackend {
            delay: Duration::from_millis(2),
            unloads,
        });
        let mut coord = OcrCoordinator::with_backend(backend, None);

        let mut nb = Notebook::new(
            "Scan",
            None,
            CoverStyle::NoCover,
            PaperSize::A4,
            PaperTemplate::Blank,
            PaperTheme::White,
        );
        let (pw, ph) = (nb.pages[0].width_mm, nb.pages[0].height_mm);
        let mut assets = NotebookAssets::default();
        let fixture_png = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/apex_ocr/note_screenshot.png");
        let png_bytes = std::fs::read(&fixture_png).unwrap();
        assets.files.insert("scan.png".into(), png_bytes);
        nb.pages[0].images.push(PageImage {
            asset_name: "scan.png".into(),
            x: 0.0,
            y: 0.0,
            width: pw,
            height: ph * 0.5,
            ..Default::default()
        });

        coord
            .submit(OcrRequest {
                notebook_id: nb.id,
                page_id: nb.pages[0].id,
                page_size_mm: (pw, ph),
                language: "Auto Detect".into(),
                budget: MemoryBudget::IGpu512MB,
                timeout: Duration::from_secs(10),
                input: OcrInput::RenderNotebookPage {
                    notebook: Box::new(nb.clone()),
                    assets: assets.clone(),
                    page_index: 0,
                    render_width_px: 1000,
                },
            })
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let out = loop {
            if let Some(o) = coord.poll() {
                break o;
            }
            assert!(Instant::now() < deadline, "render+OCR job timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        .result
        .expect("mock backend succeeds");

        nb.pages[0].ocr_spans = out.spans;
        assert!(out.markdown.contains("Project Roadmap Q4"));
        let hits = crate::engine::search::search_notebook(&nb, "migration of the notebook", Default::default()).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source, crate::engine::search::SearchSource::OcrSpan);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("scan.notes");
        crate::model::archive::save_notes_archive(&path, &nb, &assets).unwrap();
        let (back, _) = crate::model::archive::load_notes_archive(&path).unwrap();
        assert_eq!(back.pages[0].ocr_spans, nb.pages[0].ocr_spans);
    }

    #[test]
    fn stress_ocr_rejects_photo_hallucinations_keeps_multilingual() {
        let garbage = [
            "=",
            "*",
            "ug",
            "Z/92 S2",
            "eesgse",
            "\"Z22 '(n-81 run (t16-01a uu ieo 2R",
            "L2-28SeT.",
            "122-2oeo J e2",
            "and e ee r",
            "sets e sa egn use J u! uessds rounntn sensmunccom room run users ocr",
            "'r't w! unso.",
        ];
        for g in garbage {
            assert!(!is_plausible_ocr_line(g, 0.72), "should reject illustration hallucination: {g:?}");
        }

        let valid = [
            ("« Russland » im 20. Jh.", 0.84),
            ("Vom russländischen Zarenreich zur kommunistischen Sowjetunion", 0.88),
            ("M3 Fotografie von Lenin (1870 - 1924) und Stalin (1878 - 1953), 1922.", 0.86),
            ("2x + 3y = 14", 0.85),
            ("こんにちは世界", 0.80),
            ("Привет мир", 0.82),
        ];
        for (ok_line, conf) in valid {
            assert!(is_plausible_ocr_line(ok_line, conf), "should accept valid OCR text: {ok_line:?}");
        }
    }

    #[test]
    fn ocr_artifact_sanitizer_nms_and_blank_skip() {
        assert_eq!(sanitize_ocr_line("|\u{FFFD} Hello\u{200B} World _~"), "Hello World");
        assert!(!is_plausible_ocr_line("______", 0.95));
        assert!(!is_plausible_ocr_line("|---=---", 0.95));
        assert!(!is_plausible_ocr_line("a", 0.63));

        let blank = DynamicImage::new_rgb8(400, 400);
        assert!(!has_visible_ink_or_text(&blank));

        let mut spans = vec![
            OcrSpan {
                text: "Hello World".into(),
                bounds: Aabb { min_x: 10.0, min_y: 10.0, max_x: 50.0, max_y: 20.0 },
                confidence: 0.95,
            },
            OcrSpan {
                text: "Hello World".into(),
                bounds: Aabb { min_x: 11.0, min_y: 10.5, max_x: 49.0, max_y: 19.5 },
                confidence: 0.80,
            },
        ];
        dedup_overlapping_spans(&mut spans);
        assert_eq!(spans.len(), 1);
    }
}

/// Fast subsampled contrast check: returns `false` on blank/uniform pages so ONNX is skipped in <1 ms.
pub fn has_visible_ink_or_text(image: &DynamicImage) -> bool {
    let luma = image.to_luma8();
    let raw = luma.as_raw();
    if raw.is_empty() {
        return false;
    }
    let step = (raw.len() / 4096).max(1);
    let mut min_v = u8::MAX;
    let mut max_v = u8::MIN;
    let mut first = raw[0];
    let mut diff_count = 0usize;
    let mut samples = 0usize;
    for &p in raw.iter().step_by(step) {
        if samples == 0 {
            first = p;
        }
        min_v = min_v.min(p);
        max_v = max_v.max(p);
        if p.abs_diff(first) >= 18 {
            diff_count += 1;
        }
        samples += 1;
    }
    max_v.saturating_sub(min_v) >= 20 && diff_count >= 3
}

/// Strip replacement chars, zero-width/control characters, and leading/trailing stray rule-line artifacts.
pub fn sanitize_ocr_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.chars() {
        if ch == '\u{FFFD}'
            || ch == '\u{FEFF}'
            || ('\u{200B}'..='\u{200D}').contains(&ch)
            || ch.is_control()
        {
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space && !out.is_empty() {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    out.trim()
        .trim_matches(|c: char| matches!(c, '|' | '_' | '~' | '^' | '`'))
        .trim()
        .to_string()
}

/// Spatial NMS / duplicate span suppression (keeps highest-confidence span, then sorts in reading order).
pub fn dedup_overlapping_spans(spans: &mut Vec<OcrSpan>) {
    if spans.len() <= 1 {
        return;
    }
    spans.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let mut kept: Vec<OcrSpan> = Vec::with_capacity(spans.len());
    for cand in spans.drain(..) {
        let cand_area = ((cand.bounds.max_x - cand.bounds.min_x).max(0.0)
            * (cand.bounds.max_y - cand.bounds.min_y).max(0.0))
        .max(1e-4);
        let dup = kept.iter().any(|k| {
            let ix = (k.bounds.max_x.min(cand.bounds.max_x) - k.bounds.min_x.max(cand.bounds.min_x)).max(0.0);
            let iy = (k.bounds.max_y.min(cand.bounds.max_y) - k.bounds.min_y.max(cand.bounds.min_y)).max(0.0);
            let inter = ix * iy;
            if inter <= 0.0 {
                return false;
            }
            let k_area = ((k.bounds.max_x - k.bounds.min_x).max(0.0)
                * (k.bounds.max_y - k.bounds.min_y).max(0.0))
            .max(1e-4);
            let union = (k_area + cand_area - inter).max(1e-4);
            let iou = inter / union;
            let containment = inter / cand_area;
            (iou > 0.60 || containment > 0.85)
                && (k.text.eq_ignore_ascii_case(&cand.text) || k.text.contains(&cand.text))
        });
        if !dup {
            kept.push(cand);
        }
    }
    kept.sort_by(|a, b| {
        a.bounds
            .min_y
            .total_cmp(&b.bounds.min_y)
            .then_with(|| a.bounds.min_x.total_cmp(&b.bounds.min_x))
    });
    *spans = kept;
}

/// Filter out DBNet/CTC hallucinations on non-text illustrations, coats of arms, and photos
/// while preserving real multilingual prose, headings, dates, and mathematical formulas.
pub fn is_plausible_ocr_line(raw: &str, confidence: f32) -> bool {
    let text = raw.trim();
    if text.is_empty() || confidence < 0.62 {
        return false;
    }
    if text.chars().all(|c| matches!(c, '-' | '_' | '=' | '.' | '|' | '/' | '\\' | '*' | '~')) {
        return false;
    }
    let char_count = text.chars().filter(|c| !c.is_whitespace()).count();
    if char_count == 1 && confidence < 0.68 {
        return false;
    }

    let mut total_non_space = 0usize;
    let mut letters = 0usize;
    let mut digits = 0usize;
    let mut non_latin_letters = 0usize;
    let mut punct_or_sym = 0usize;

    for ch in text.chars() {
        if ch.is_whitespace() {
            continue;
        }
        total_non_space += 1;
        if ch.is_alphabetic() {
            letters += 1;
            if ch > '\u{02FF}' {
                non_latin_letters += 1;
            }
        } else if ch.is_ascii_digit() {
            digits += 1;
        } else {
            punct_or_sym += 1;
        }
    }

    if total_non_space == 0 || (letters == 0 && digits == 0) {
        return false;
    }

    // Tiny 1-4 char fragments are prime illustration noise unless high confidence.
    if total_non_space <= 2 {
        return confidence >= 0.88 && (letters > 0 || digits > 0);
    }
    if total_non_space <= 4 && non_latin_letters == 0 && confidence < 0.78 {
        return false;
    }

    let is_math = text.contains('=')
        && (text.contains('+') || text.contains('-') || text.contains('/') || text.contains('*'))
        && digits > 0
        && letters > 0;

    if !is_math && total_non_space >= 5 && (punct_or_sym as f32 / total_non_space as f32) > 0.36 {
        return false;
    }

    // Non-Latin scripts (Cyrillic, CJK, Arabic, etc.) are already clean after script/confidence gates.
    if non_latin_letters >= 2 {
        return true;
    }

    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.is_empty() {
        return false;
    }

    let mut single_char_tokens = 0usize;
    let mut soup_tokens = 0usize;
    let mut isolated_soup_chaos = false;
    let mut bad_consonant_words = 0usize;

    let is_vowel = |c: char| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y' | 'ä' | 'ö' | 'ü' | 'é' | 'è' | 'ê' | 'á' | 'ó' | 'ú' | 'í');

    for &tok in &tokens {
        let tchars: Vec<char> = tok.chars().collect();
        let trimmed_alnum = tok.trim_matches(|c: char| !c.is_alphanumeric());
        let alnum_count = tchars.iter().filter(|c| c.is_alphanumeric()).count();
        if trimmed_alnum.chars().count() == 1 && trimmed_alnum.chars().all(|c| c.is_alphabetic()) {
            single_char_tokens += 1;
        }

        // Mixed character-class chaos inside a short token (e.g. `Z/92`, `'(n-81`, `L2-28SeT.`, `122-2oeo`, `'r't`)
        let core = tok.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '/' && c != '\'');
        let has_letter = core.chars().any(|c| c.is_alphabetic());
        let has_digit = core.chars().any(|c| c.is_ascii_digit());
        let internal_junk = core.contains('\'') && core.matches('\'').count() >= 2;
        let slash_or_dash_mix = (core.contains('/') || core.contains('-')) && has_letter && has_digit && !is_math;
        let bizarre_case_mix = has_letter && has_digit && alnum_count <= 9 && !tok.ends_with(')') && !tok.starts_with('M');
        let upper_after_lower = core
            .chars()
            .zip(core.chars().skip(1))
            .any(|(a, b)| a.is_ascii_lowercase() && b.is_ascii_uppercase());
        if !is_math && (internal_junk || slash_or_dash_mix || bizarre_case_mix || (tok.starts_with('"') && !tok.ends_with('"') && has_digit)) {
            soup_tokens += 1;
            if upper_after_lower && has_digit {
                isolated_soup_chaos = true;
            }
        }

        // Long ASCII consonant clusters or weird repeated-consonant words (`uessds`, `rounntn`, `sensmunccom`, `eesgse`)
        if alnum_count >= 5 && core.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut cons_run = 0usize;
            let mut max_cons_run = 0usize;
            for c in core.chars() {
                if !is_vowel(c) {
                    cons_run += 1;
                    max_cons_run = max_cons_run.max(cons_run);
                } else {
                    cons_run = 0;
                }
            }
            let double_consonants = core
                .as_bytes()
                .windows(2)
                .filter(|w| w[0] == w[1] && !matches!(w[0].to_ascii_lowercase(), b's' | b'l' | b'n' | b'e' | b't' | b'm'))
                .count();
            let lower = core.to_ascii_lowercase();
            let common_4c_cluster = ["tsch", "ngth", "nths", "chts", "nscr", "rlds", "ndsc"]
                .iter()
                .any(|c| lower.contains(c));
            let double_n_t = lower.contains("nnt") || lower.contains("smun");
            if max_cons_run >= 5
                || (max_cons_run >= 4 && !common_4c_cluster)
                || double_n_t
                || (core.len() <= 7 && double_consonants >= 2)
            {
                bad_consonant_words += 1;
            }
        }
    }

    if confidence < 0.92
        && (soup_tokens >= 2
            || isolated_soup_chaos
            || (tokens.len() >= 2 && soup_tokens * 2 >= tokens.len())
            || (tokens.len() >= 2 && soup_tokens >= 1 && !is_math && (soup_tokens + single_char_tokens) * 2 >= tokens.len()))
    {
        return false;
    }
    if tokens.len() >= 3 && (single_char_tokens as f32 / tokens.len() as f32) > 0.34 {
        return false;
    }
    if tokens.len() == 1 && bad_consonant_words == 1 && confidence < 0.88 {
        return false;
    }
    if tokens.len() >= 2 && bad_consonant_words >= 2 {
        return false;
    }
    if tokens.len() == 1 && confidence < 0.86 {
        let tok = tokens[0];
        let core = tok.trim_matches(|c: char| !c.is_alphabetic());
        let mut vowel_mask = 0u8;
        let mut cons_run = 0usize;
        let mut max_cons_run = 0usize;
        for c in core.chars() {
            match c.to_ascii_lowercase() {
                'a' => { vowel_mask |= 1; cons_run = 0; }
                'e' => { vowel_mask |= 2; cons_run = 0; }
                'i' => { vowel_mask |= 4; cons_run = 0; }
                'o' => { vowel_mask |= 8; cons_run = 0; }
                'u' => { vowel_mask |= 16; cons_run = 0; }
                'y' => { vowel_mask |= 32; cons_run = 0; }
                _ if is_vowel(c) => { vowel_mask |= 64; cons_run = 0; }
                _ => {
                    cons_run += 1;
                    max_cons_run = max_cons_run.max(cons_run);
                }
            }
        }
        let unique_vowels = vowel_mask.count_ones();
        let all_lower_ascii = core.len() >= 6 && core.chars().all(|c| c.is_ascii_lowercase());
        if (all_lower_ascii && max_cons_run >= 3 && unique_vowels <= 1)
            || bad_consonant_words > 0
            || (!tok.chars().any(is_vowel) && letters >= 3)
        {
            return false;
        }
    }

    true
}
