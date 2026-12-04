pub mod ctc;
pub mod dbnet;
pub mod docx;
pub mod error;
pub mod escalate;
pub mod export;
pub mod inference;
pub mod layout;
pub mod math;
pub mod models;
pub mod pdf;
pub mod preprocess;
pub mod seq2seq;
pub mod spell;
pub mod translate;
pub mod types;

use crate::error::OcrError;
use crate::escalate::{LocalOfflineEscalator, Tier2Escalator};
use crate::inference::OcrRuntime;
use crate::layout::{reconstruct_page_layout, stitch_pages};
use crate::models::{list_installed_ocr_packs, resolve_formulanet_model_paths, resolve_handwriting_model_paths, resolve_math_model_paths};
use crate::preprocess::preprocess;
use crate::spell::{SpellCorrector, apply_spellcheck_to_blocks};
use crate::types::{
    BlockKind, CancelToken, EscalationReason, OcrConfig, OcrDocument, OcrPage, OcrPreset,
    TimingReport,
};
use image::{DynamicImage, GenericImageView, ImageFormat, RgbImage};
use std::collections::VecDeque;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use types::{
    BBox, DetConfig, DetTier, DocumentBlock, EscalationCandidate, HardwareBackend, MemoryBudget,
    Quad, TextLine, TextSpan,
};

const MAX_RESULT_CACHE_ENTRIES: usize = 16;

struct ResultCache {
    entries: VecDeque<(u64, OcrPage)>,
}

impl ResultCache {
    fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(MAX_RESULT_CACHE_ENTRIES),
        }
    }

    fn get(&self, key: u64) -> Option<OcrPage> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
    }

    fn insert(&mut self, key: u64, page: OcrPage) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        } else if self.entries.len() >= MAX_RESULT_CACHE_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back((key, page));
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Embeddable, 512 MB iGPU-optimized hybrid OCR engine with full offline feature parity:
/// - Native PDF input (`hayro` pure-Rust rasterizer) & Searchable PDF 1.4 output (`3 Tr` text layer).
/// - Offline LaTeX Math (`pix2text-mfr-1.5`) & INT8 Handwriting (`trocr-base-handwritten`) ONNX models.
/// - Pure-Rust SymSpell OCR dictionary spell-correction & Markdown, JSON, Text, HTML, `.docx`, TSV, hOCR exports.
pub struct ApexOcr {
    config: OcrConfig,
    runtime: OcrRuntime,
    escalator: Arc<dyn Tier2Escalator>,
    translator: Mutex<Option<translate::OfflineTranslator>>,
    cache: Mutex<ResultCache>,
}

impl ApexOcr {
    /// Create a new engine handle without allocating ONNX model memory yet (0 MB startup footprint).
    pub fn new(config: OcrConfig) -> Self {
        let local_escalator = LocalOfflineEscalator::new(
            config.model_dir.clone(),
            config.intra_threads,
            config.enable_offline_math,
            config.enable_offline_handwriting,
        );
        Self {
            config,
            runtime: OcrRuntime::new(),
            escalator: Arc::new(local_escalator),
            translator: Mutex::new(None),
            cache: Mutex::new(ResultCache::new()),
        }
    }

    /// Attach a custom Tier-2 escalator (e.g. `OpenAiVlmEscalator`).
    pub fn with_escalator(mut self, escalator: Arc<dyn Tier2Escalator>) -> Self {
        self.escalator = escalator;
        self
    }

    pub fn config(&self) -> &OcrConfig {
        &self.config
    }

    pub fn is_loaded(&self) -> bool {
        self.runtime.is_loaded()
    }

    pub fn active_backend(&self) -> String {
        self.runtime.active_backend()
    }

    /// Preload Tier-1 ONNX models immediately.
    pub fn warmup(&self) -> Result<(), OcrError> {
        self.runtime.ensure_loaded(&self.config)
    }

    /// Clear cached OCR results.
    pub fn clear_cache(&self) {
        if let Ok(mut g) = self.cache.lock() {
            g.clear();
        }
    }

    /// Immediately free ALL Tier-1, Tier-2, and NLLB-200 ONNX sessions, weights, and cached results from RAM/VRAM.
    pub fn unload_models(&self) {
        self.runtime.unload();
        self.escalator.unload();
        if let Ok(mut g) = self.translator.lock() {
            *g = None;
        }
        self.clear_cache();
    }

    /// Free ONNX sessions if idle for at least `max_idle`; returns `true` if unloaded.
    pub fn unload_if_idle(&self, max_idle: Duration) -> bool {
        let unloaded = self.runtime.unload_if_idle(max_idle);
        if unloaded {
            self.escalator.unload();
            if let Ok(mut g) = self.translator.lock() {
                *g = None;
            }
        }
        unloaded
    }

    /// Translate arbitrary text offline using lightweight EN/FR/DE/JA MarianMT pairs,
    /// automatic 2-hop English pivoting, or optional universal NLLB-200.
    pub fn translate_text(
        &self,
        text: &str,
        src_lang: Option<&str>,
        tgt_lang: &str,
    ) -> Result<String, OcrError> {
        let mut guard = self.translator.lock().unwrap_or_else(|e| e.into_inner());
        let tr = guard.get_or_insert_with(|| {
            translate::OfflineTranslator::new(
                self.config.model_dir.clone(),
                self.config.intra_threads,
            )
        });
        let effective_src = src_lang.or(self.config.translate_from.as_deref());
        tr.translate_text(text, effective_src, tgt_lang, &self.config.language)
    }

    /// Translate an already-recognized `OcrDocument` in-place while preserving Markdown blocks and LaTeX formulas.
    pub fn translate_document(
        &self,
        doc: &mut OcrDocument,
        src_lang: Option<&str>,
        tgt_lang: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<(), OcrError> {
        if tgt_lang.trim().is_empty() {
            return Ok(());
        }
        if matches!(
            self.config.memory_budget,
            MemoryBudget::IGpu512MB | MemoryBudget::UltraLow256MB
        ) {
            self.runtime.unload();
            self.escalator.unload();
        }
        let mut guard = self.translator.lock().unwrap_or_else(|e| e.into_inner());
        let tr = guard.get_or_insert_with(|| {
            translate::OfflineTranslator::new(
                self.config.model_dir.clone(),
                self.config.intra_threads,
            )
        });
        let effective_src = src_lang.or(self.config.translate_from.as_deref());
        let prev_total: f64 = doc.pages.iter().map(|p| p.timing.translate_ms).sum();
        tr.translate_pages(
            &mut doc.pages,
            effective_src,
            tgt_lang,
            &self.config.language,
            cancel,
        )?;
        let new_total: f64 = doc.pages.iter().map(|p| p.timing.translate_ms).sum();
        let delta = (new_total - prev_total).max(0.0);
        doc.total_timing.translate_ms += delta;
        doc.total_timing.total_ms += delta;
        doc.markdown = export::to_markdown(doc);
        doc.plain_text = export::to_plain_text(doc);
        Ok(())
    }

    /// Recognize a `DynamicImage` in memory (page index 0).
    pub fn recognize_image(&self, img: &DynamicImage) -> Result<OcrPage, OcrError> {
        self.recognize_image_with_index(img, 0, None)
    }

    /// Recognize a `DynamicImage` in memory with cooperative cancellation.
    pub fn recognize_image_cancellable(
        &self,
        img: &DynamicImage,
        cancel: Option<&CancelToken>,
    ) -> Result<OcrPage, OcrError> {
        self.recognize_image_with_index(img, 0, cancel)
    }

    /// Crop a specific region of interest (ROI) and run OCR on only that crop.
    pub fn recognize_region(&self, img: &DynamicImage, region: BBox) -> Result<OcrPage, OcrError> {
        let (iw, ih) = img.dimensions();
        let rx = region.x.floor().max(0.0) as u32;
        let ry = region.y.floor().max(0.0) as u32;
        let rx2 = region.right().ceil().min(iw as f32) as u32;
        let ry2 = region.bottom().ceil().min(ih as f32) as u32;
        let rw = rx2.saturating_sub(rx);
        let rh = ry2.saturating_sub(ry);
        if rw == 0 || rh == 0 {
            return Err(OcrError::InvalidImage(
                "ROI region is empty or out of bounds".to_string(),
            ));
        }

        let cropped = img.crop_imm(rx, ry, rw, rh);
        let mut page = self.recognize_image(&cropped)?;
        shift_page_coordinates(&mut page, rx as f32, ry as f32, iw, ih);
        Ok(page)
    }

    /// Zero-copy-friendly in-memory RGB8 recognition API for note-taking apps.
    pub fn recognize_rgb8(&self, width: u32, height: u32, data: &[u8]) -> Result<OcrPage, OcrError> {
        let expected = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(3))
            .ok_or_else(|| OcrError::InvalidImage("image dimensions overflow".to_string()))?;
        if data.len() < expected {
            return Err(OcrError::InvalidImage(format!(
                "expected at least {expected} RGB8 bytes, got {}",
                data.len()
            )));
        }
        let rgb = RgbImage::from_raw(width, height, data[..expected].to_vec())
            .ok_or_else(|| OcrError::InvalidImage("invalid RGB8 buffer".to_string()))?;
        let dyn_img = DynamicImage::ImageRgb8(rgb);
        self.recognize_image(&dyn_img)
    }

    /// Load an image file from disk and recognize it.
    pub fn recognize_file(&self, path: impl AsRef<Path>) -> Result<OcrPage, OcrError> {
        let img = image::open(path.as_ref())?;
        self.recognize_image(&img)
    }

    /// Recognize an in-memory PDF document page-by-page (O(1) page bitmap memory).
    #[cfg(feature = "pdf")]
    pub fn recognize_pdf_bytes(
        &self,
        pdf_bytes: Vec<u8>,
        cancel: Option<&CancelToken>,
    ) -> Result<OcrDocument, OcrError> {
        let mut pages = Vec::new();
        let mut total_timing = TimingReport::default();
        pdf::render_pdf_pages_streaming(
            pdf_bytes,
            self.config.pdf_render_scale,
            cancel,
            |idx, img| {
                let page = self.recognize_image_with_index(&img, idx, cancel)?;
                total_timing.accumulate(&page.timing);
                pages.push(page);
                Ok(())
            },
        )?;
        self.finalize_document(pages, total_timing, cancel)
    }

    /// Recognize a PDF file from disk.
    #[cfg(feature = "pdf")]
    pub fn recognize_pdf_file(
        &self,
        path: impl AsRef<Path>,
        cancel: Option<&CancelToken>,
    ) -> Result<OcrDocument, OcrError> {
        let bytes = std::fs::read(path.as_ref())?;
        self.recognize_pdf_bytes(bytes, cancel)
    }

    /// Stream multiple image and/or PDF files sequentially (O(1) page bitmap in RAM) into one `OcrDocument`.
    pub fn recognize_document_files(
        &self,
        paths: &[PathBuf],
        cancel: Option<&CancelToken>,
    ) -> Result<OcrDocument, OcrError> {
        let mut pages = Vec::new();
        let mut total_timing = TimingReport::default();

        for path in paths {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(OcrError::Cancelled);
            }
            if is_pdf_path(path) {
                #[cfg(feature = "pdf")]
                {
                    let pdf_bytes = std::fs::read(path)?;
                    pdf::render_pdf_pages_streaming(
                        pdf_bytes,
                        self.config.pdf_render_scale,
                        cancel,
                        |_, img| {
                            let idx = pages.len();
                            let page = self.recognize_image_with_index(&img, idx, cancel)?;
                            total_timing.accumulate(&page.timing);
                            pages.push(page);
                            Ok(())
                        },
                    )?;
                    continue;
                }
                #[cfg(not(feature = "pdf"))]
                {
                    return Err(OcrError::InvalidImage(
                        "PDF input requires enabling the `pdf` Cargo feature".to_string(),
                    ));
                }
            }

            let img = image::open(path)?;
            let idx = pages.len();
            let page = self.recognize_image_with_index(&img, idx, cancel)?;
            total_timing.accumulate(&page.timing);
            pages.push(page);
        }

        self.finalize_document(pages, total_timing, cancel)
    }

    /// Recognize input files and simultaneously produce a Searchable PDF 1.4 byte buffer.
    pub fn recognize_and_build_searchable_pdf(
        &self,
        paths: &[PathBuf],
        cancel: Option<&CancelToken>,
    ) -> Result<(OcrDocument, Vec<u8>), OcrError> {
        let mut page_pairs: Vec<(OcrPage, DynamicImage)> = Vec::new();
        let mut total_timing = TimingReport::default();

        for path in paths {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(OcrError::Cancelled);
            }
            if is_pdf_path(path) {
                #[cfg(feature = "pdf")]
                {
                    let pdf_bytes = std::fs::read(path)?;
                    pdf::render_pdf_pages_streaming(
                        pdf_bytes,
                        self.config.pdf_render_scale,
                        cancel,
                        |_, img| {
                            let idx = page_pairs.len();
                            let page = self.recognize_image_with_index(&img, idx, cancel)?;
                            total_timing.accumulate(&page.timing);
                            page_pairs.push((page, img));
                            Ok(())
                        },
                    )?;
                    continue;
                }
                #[cfg(not(feature = "pdf"))]
                {
                    return Err(OcrError::InvalidImage(
                        "PDF input requires enabling the `pdf` Cargo feature".to_string(),
                    ));
                }
            }

            let img = image::open(path)?;
            let idx = page_pairs.len();
            let page = self.recognize_image_with_index(&img, idx, cancel)?;
            total_timing.accumulate(&page.timing);
            page_pairs.push((page, img));
        }

        let (pages, imgs): (Vec<OcrPage>, Vec<DynamicImage>) = page_pairs.into_iter().unzip();
        let doc = self.finalize_document(pages, total_timing, cancel)?;
        let pdf_pairs: Vec<(OcrPage, DynamicImage)> = doc.pages.iter().cloned().zip(imgs).collect();
        let pdf_bytes = pdf::write_searchable_pdf(&pdf_pairs)?;
        Ok((doc, pdf_bytes))
    }

    fn finalize_document(
        &self,
        pages: Vec<OcrPage>,
        total_timing: TimingReport,
        cancel: Option<&CancelToken>,
    ) -> Result<OcrDocument, OcrError> {
        let stitched_pages = stitch_pages(pages, self.config.strip_repeated_headers_footers);
        let mut doc = OcrDocument {
            pages: stitched_pages,
            markdown: String::new(),
            plain_text: String::new(),
            total_timing,
        };
        if let Some(ref tgt) = self.config.translate_to
            && !tgt.trim().is_empty() {
                self.translate_document(
                    &mut doc,
                    self.config.translate_from.as_deref(),
                    tgt,
                    cancel,
                )?;
                return Ok(doc);
            }
        doc.markdown = export::to_markdown(&doc);
        doc.plain_text = export::to_plain_text(&doc);
        Ok(doc)
    }

    fn recognize_image_with_index(
        &self,
        img: &DynamicImage,
        page_index: usize,
        cancel: Option<&CancelToken>,
    ) -> Result<OcrPage, OcrError> {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(OcrError::Cancelled);
        }

        let cache_key = if self.config.enable_result_cache {
            let key = compute_image_cache_key(img, &self.config);
            if let Ok(guard) = self.cache.lock()
                && let Some(mut hit) = guard.get(key) {
                    hit.page_index = page_index;
                    return Ok(hit);
                }
            Some(key)
        } else {
            None
        };

        let t_total = Instant::now();

        let t0 = Instant::now();
        let prep = preprocess(img, self.config.preset, self.config.det.max_side_len);
        let preprocess_ms = t0.elapsed().as_secs_f64() * 1000.0;

        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(OcrError::Cancelled);
        }

        let t1 = Instant::now();
        let boxes = self.runtime.detect(&self.config, &prep.rgb)?;
        let detect_ms = t1.elapsed().as_secs_f64() * 1000.0;

        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(OcrError::Cancelled);
        }

        let t2 = Instant::now();
        let mut lines = self.runtime.recognize_boxes(&self.config, &prep.rgb, &boxes)?;
        if matches!(self.config.language.trim().to_ascii_lowercase().as_str(), "auto" | "all")
            && !lines.is_empty()
        {
            let mean_conf = |ls: &[TextLine]| -> f32 {
                if ls.is_empty() { 0.0 } else { ls.iter().map(|l| l.confidence).sum::<f32>() / ls.len() as f32 }
            };
            let mut best_conf = mean_conf(&lines);
            if best_conf < 0.72 {
                let primary_pack = crate::models::canonical_ocr_pack(&self.config.language);
                for alt_pack in list_installed_ocr_packs(&self.config.model_dir) {
                    if alt_pack == primary_pack || cancel.is_some_and(CancelToken::is_cancelled) {
                        continue;
                    }
                    let mut alt_cfg = self.config.clone();
                    alt_cfg.language = alt_pack;
                    if let Ok(alt_lines) = self.runtime.recognize_boxes(&alt_cfg, &prep.rgb, &boxes) {
                        let c = mean_conf(&alt_lines);
                        if c > best_conf + 0.06 {
                            best_conf = c;
                            lines = alt_lines;
                        }
                    }
                }
            }
        }
        let recognize_ms = t2.elapsed().as_secs_f64() * 1000.0;

        let t4_pre = Instant::now();
        let mut escalate_ms = 0.0f64;

        // If user explicitly requested Handwriting preset & local TrOCR models exist, transcribe each line with TrOCR.
        let has_hw_models = self.config.enable_offline_handwriting
            && resolve_handwriting_model_paths(&self.config.model_dir).is_present();
        let has_math_models = self.config.enable_offline_math
            && (resolve_formulanet_model_paths(&self.config.model_dir).is_present()
                || resolve_math_model_paths(&self.config.model_dir).is_present());

        if prep.resolved_preset == OcrPreset::Handwriting
            && (has_hw_models || self.config.enable_tier2_escalation)
        {
            for line in &mut lines {
                if cancel.is_some_and(CancelToken::is_cancelled) {
                    return Err(OcrError::Cancelled);
                }
                if let Some(crop_png) = encode_bbox_png(&prep.rgb, line.bbox)
                    && let Ok(hw_text) = self.escalator.escalate_region(
                        &crop_png,
                        EscalationReason::HandwritingOrNoise,
                        &line.text,
                    )
                        && !hw_text.trim().is_empty() {
                            line.text = hw_text;
                            line.confidence = line.confidence.max(0.92);
                            line.escalated = true;
                        }
            }
            escalate_ms += t4_pre.elapsed().as_secs_f64() * 1000.0;
        }

        let t3 = Instant::now();
        let (mut blocks, escalation_candidates) = reconstruct_page_layout(
            lines.clone(),
            &prep.gray,
            self.config.escalation_confidence_threshold,
        );
        let layout_ms = t3.elapsed().as_secs_f64() * 1000.0;

        let should_run_tier2 = self.config.enable_tier2_escalation
            || (self.escalator.name() == "local-offline" && (has_math_models || has_hw_models));

        let t4 = Instant::now();
        if should_run_tier2 && self.escalator.name() != "noop" {
            for cand in &escalation_candidates {
                if cancel.is_some_and(CancelToken::is_cancelled) {
                    return Err(OcrError::Cancelled);
                }
                // Skip already-escalated handwriting blocks to avoid double inference.
                if blocks
                    .get(cand.block_index)
                    .is_some_and(|b| b.lines.iter().all(|l| l.escalated))
                {
                    continue;
                }
                if let Some(crop_png) = encode_bbox_png(&prep.rgb, cand.bbox)
                    && let Ok(updated) =
                        self.escalator
                            .escalate_region(&crop_png, cand.reason, &cand.hint_text)
                        && updated.trim() != cand.hint_text.trim() && !updated.trim().is_empty()
                            && let Some(blk) = blocks.get_mut(cand.block_index) {
                                if let BlockKind::Formula { latex } = &mut blk.kind {
                                    *latex = Some(updated.clone());
                                }
                                blk.text = updated;
                                blk.needs_escalation = false;
                                for l in &mut blk.lines {
                                    l.escalated = true;
                                }
                            }
            }
        }
        escalate_ms += t4.elapsed().as_secs_f64() * 1000.0;

        if self.config.enable_spellcheck
            && let Some(corrector) = SpellCorrector::for_language(&self.config.language)
        {
            apply_spellcheck_to_blocks(&mut blocks, corrector);
            for l in &mut lines {
                if !l.is_formula_candidate {
                    l.text = corrector.correct_line(&l.text, l.confidence);
                }
            }
        }

        // Rescale coordinates back to original image dimensions if preprocessing scaled down.
        let inv_scale = if prep.scale > 0.0 && (prep.scale - 1.0).abs() > 1e-4 {
            1.0 / prep.scale
        } else {
            1.0
        };
        if (inv_scale - 1.0).abs() > 1e-4 {
            for l in &mut lines {
                scale_line(l, inv_scale);
            }
            for b in &mut blocks {
                b.bbox = scale_bbox(b.bbox, inv_scale);
                for l in &mut b.lines {
                    scale_line(l, inv_scale);
                }
            }
        }

        let (pw, ph) = (img.width(), img.height());
        let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;

        let page = OcrPage {
            page_index,
            width: pw,
            height: ph,
            skew_angle_deg: prep.skew_angle_deg,
            detected_preset: prep.resolved_preset,
            blocks,
            raw_lines: lines,
            escalation_candidates,
            timing: TimingReport {
                preprocess_ms,
                detect_ms,
                recognize_ms,
                layout_ms,
                escalate_ms,
                translate_ms: 0.0,
                total_ms,
            },
        };

        if let Some(key) = cache_key
            && let Ok(mut guard) = self.cache.lock() {
                guard.insert(key, page.clone());
            }

        Ok(page)
    }
}

fn is_pdf_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

fn shift_page_coordinates(page: &mut OcrPage, dx: f32, dy: f32, full_w: u32, full_h: u32) {
    page.width = full_w;
    page.height = full_h;
    for l in &mut page.raw_lines {
        shift_line(l, dx, dy);
    }
    for b in &mut page.blocks {
        b.bbox.x += dx;
        b.bbox.y += dy;
        for l in &mut b.lines {
            shift_line(l, dx, dy);
        }
    }
    for c in &mut page.escalation_candidates {
        c.bbox.x += dx;
        c.bbox.y += dy;
    }
}

fn shift_line(l: &mut TextLine, dx: f32, dy: f32) {
    l.bbox.x += dx;
    l.bbox.y += dy;
    for pt in &mut l.quad.0 {
        pt[0] += dx;
        pt[1] += dy;
    }
}

fn compute_image_cache_key(img: &DynamicImage, cfg: &OcrConfig) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&img.width().to_le_bytes());
    mix(&img.height().to_le_bytes());
    mix(&[
        cfg.preset as u8,
        cfg.det_tier as u8,
        cfg.memory_budget as u8,
        cfg.enable_spellcheck as u8,
    ]);
    mix(&cfg.det.max_side_len.to_le_bytes());
    mix(cfg.language.as_bytes());
    let raw = img.as_bytes();
    let step = (raw.len() / 4096).max(1);
    for &b in raw.iter().step_by(step) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn scale_bbox(b: BBox, s: f32) -> BBox {
    BBox::new(b.x * s, b.y * s, b.width * s, b.height * s)
}

fn scale_line(l: &mut TextLine, s: f32) {
    l.bbox = scale_bbox(l.bbox, s);
    for pt in &mut l.quad.0 {
        pt[0] *= s;
        pt[1] *= s;
    }
}

fn encode_bbox_png(img: &RgbImage, bbox: BBox) -> Option<Vec<u8>> {
    let pad = 6.0;
    let x1 = (bbox.x - pad).floor().max(0.0) as u32;
    let y1 = (bbox.y - pad).floor().max(0.0) as u32;
    let x2 = (bbox.right() + pad).ceil().min(img.width() as f32) as u32;
    let y2 = (bbox.bottom() + pad).ceil().min(img.height() as f32) as u32;
    let cw = x2.saturating_sub(x1);
    let ch = y2.saturating_sub(y1);
    if cw < 4 || ch < 4 {
        return None;
    }
    let crop = image::imageops::crop_imm(img, x1, y1, cw, ch).to_image();
    let mut bytes = Vec::new();
    let dyn_crop = DynamicImage::ImageRgb8(crop);
    dyn_crop
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_init_and_unload_and_cancel() {
        let engine = ApexOcr::new(OcrConfig::default());
        assert!(!engine.is_loaded());
        assert!(!engine.unload_if_idle(Duration::from_secs(1)));

        let cancel = CancelToken::new();
        cancel.cancel();
        let img = DynamicImage::new_rgb8(64, 64);
        let err = engine
            .recognize_image_with_index(&img, 0, Some(&cancel))
            .unwrap_err();
        assert!(matches!(err, OcrError::Cancelled));
    }

    #[test]
    fn result_cache_inserts_hits_and_evicts_lru() {
        let mut cache = ResultCache::new();
        let mk_page = |idx: usize| OcrPage {
            page_index: idx,
            width: 100,
            height: 100,
            skew_angle_deg: 0.0,
            detected_preset: OcrPreset::Screenshot,
            blocks: vec![],
            raw_lines: vec![],
            escalation_candidates: vec![],
            timing: TimingReport::default(),
        };

        for i in 0..20usize {
            cache.insert(i as u64, mk_page(i));
        }
        assert!(cache.get(0).is_none());
        assert!(cache.get(3).is_none());
        assert_eq!(cache.get(19).unwrap().page_index, 19);
    }

    #[test]
    fn shift_page_coordinates_offsets_all_boxes() {
        let bbox = BBox::new(10.0, 20.0, 30.0, 12.0);
        let line = TextLine {
            text: "hi".to_string(),
            confidence: 0.99,
            bbox,
            quad: Quad::from_bbox(bbox),
            angle_deg: 0.0,
            escalated: false,
            is_formula_candidate: false,
        };
        let mut page = OcrPage {
            page_index: 0,
            width: 100,
            height: 100,
            skew_angle_deg: 0.0,
            detected_preset: OcrPreset::Screenshot,
            blocks: vec![DocumentBlock {
                kind: BlockKind::Paragraph,
                bbox,
                text: "hi".to_string(),
                confidence: 0.99,
                lines: vec![line.clone()],
                needs_escalation: false,
            }],
            raw_lines: vec![line],
            escalation_candidates: vec![EscalationCandidate {
                block_index: 0,
                bbox,
                reason: EscalationReason::LowConfidence,
                confidence: 0.5,
                hint_text: "hi".to_string(),
            }],
            timing: TimingReport::default(),
        };

        shift_page_coordinates(&mut page, 150.0, 250.0, 1000, 800);
        assert_eq!(page.width, 1000);
        assert_eq!(page.height, 800);
        assert_eq!(page.raw_lines[0].bbox.x, 160.0);
        assert_eq!(page.raw_lines[0].bbox.y, 270.0);
        assert_eq!(page.blocks[0].bbox.x, 160.0);
        assert_eq!(page.escalation_candidates[0].bbox.y, 270.0);
    }
}
