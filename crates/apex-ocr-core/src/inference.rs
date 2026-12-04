use crate::ctc::{Charset, decode_ctc_greedy};
use crate::dbnet::{DetectedBox, crop_line, extract_text_boxes, prepare_det_input_into};
use crate::error::OcrError;
use crate::models::{ensure_models_present, resolve_model_paths};
use crate::types::{HardwareBackend, MemoryBudget, OcrConfig, Quad, TextLine};
use image::{RgbImage, imageops::FilterType};
use ort::environment::Environment;
use ort::logging::LogLevel;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{RunOptions, Session};
use ort::value::{TensorRef, ValueType};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(any(feature = "directml", target_os = "windows"))]
use ort::ep::ExecutionProvider;

static ORT_ENV: OnceLock<Result<Environment, String>> = OnceLock::new();

/// Fixed DirectML-friendly width buckets to minimize D3D12 shader compilation & padding waste.
pub const WIDTH_BUCKETS: [usize; 9] = [128, 192, 256, 384, 512, 768, 1024, 1536, 2048];

#[inline]
pub fn snap_width_bucket(w: usize) -> usize {
    for &b in &WIDTH_BUCKETS {
        if w <= b {
            return b;
        }
    }
    2048
}

/// Group width-sorted crop indices into mini-batches that share the exact same width bucket.
pub fn group_crops_by_width_bucket(
    bucketed_widths: &[(usize, usize)],
    max_batch: usize,
) -> Vec<(usize, Vec<usize>)> {
    let max_b = max_batch.max(1);
    let mut batches: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut i = 0usize;
    while i < bucketed_widths.len() {
        let bucket_w = bucketed_widths[i].1;
        let mut group = Vec::with_capacity(max_b);
        while i < bucketed_widths.len() && bucketed_widths[i].1 == bucket_w && group.len() < max_b {
            group.push(bucketed_widths[i].0);
            i += 1;
        }
        batches.push((bucket_w, group));
    }
    batches
}

pub(crate) fn get_ort_env(_intra_threads: usize) -> Result<Environment, OcrError> {
    let res = ORT_ENV.get_or_init(|| {
        let env = ort::init()
            .with_name("apex-ocr")
            .with_telemetry(false)
            .build()
            .map_err(|e| e.to_string())?;
        if std::env::var_os("APEX_OCR_TRACE").is_some() {
            env.set_log_level(LogLevel::Verbose);
        } else if std::env::var_os("APEX_OCR_LOG").is_some() {
            env.set_log_level(LogLevel::Warning);
        } else {
            env.set_log_level(LogLevel::Error);
        }
        Ok(env)
    });
    match res {
        Ok(env) => Ok(env.clone()),
        Err(msg) => Err(OcrError::Http(format!("ORT environment init failed: {msg}"))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EpTarget {
    Cpu,
    DirectMl,
}

impl EpTarget {
    fn label(self) -> &'static str {
        match self {
            EpTarget::Cpu => "cpu",
            EpTarget::DirectMl => "dml",
        }
    }
}

/// Lazily initialized ONNX Runtime sessions with 512 MB iGPU optimization & idle eviction.
pub struct OcrRuntime {
    inner: Mutex<Option<LoadedSessions>>,
}

struct LoadedSessions {
    det: Option<Session>,
    rec: Option<Session>,
    cls: Option<Session>,
    det_ep: EpTarget,
    rec_ep: EpTarget,
    rec_loaded_lang: String,
    charset: Charset,
    rec_target_h: usize,
    run_opts: Option<RunOptions>, // Applied only on Cpu sessions ("cpu:0" arena shrinkage).
    det_scratch: Vec<f32>,
    rec_scratch: Vec<f32>,
    last_used: Instant,
}

impl OcrRuntime {
    pub const fn new() -> Self {
        Self {
            inner: Mutex::new(None),
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.as_ref().is_some_and(|s| s.det.is_some() || s.rec.is_some()))
            .unwrap_or(false)
    }

    pub fn active_backend(&self) -> String {
        self.inner
            .lock()
            .ok()
            .and_then(|g| {
                g.as_ref().map(|s| {
                    if s.det_ep == s.rec_ep {
                        s.det_ep.label().to_string()
                    } else {
                        format!("hybrid({}-det+{}-rec)", s.det_ep.label(), s.rec_ep.label())
                    }
                })
            })
            .unwrap_or_else(|| "unloaded".to_string())
    }

    /// Immediately release all ONNX Runtime sessions, scratch buffers, and model weights from RAM/VRAM.
    pub fn unload(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }

    /// Drop ONNX sessions if they have been idle longer than `max_idle`.
    pub fn unload_if_idle(&self, max_idle: Duration) -> bool {
        if let Ok(mut guard) = self.inner.lock()
            && let Some(ref loaded) = *guard
                && loaded.last_used.elapsed() >= max_idle {
                    *guard = None;
                    return true;
                }
        false
    }

    /// Explicitly warm up sessions into memory.
    pub fn ensure_loaded(&self, cfg: &OcrConfig) -> Result<(), OcrError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(init_state(cfg, !cfg.sequential_sessions)?);
        } else if let Some(ref mut s) = *guard {
            s.last_used = Instant::now();
        }
        Ok(())
    }

    /// Run DBNet text detection using reusable zero-alloc NCHW scratch buffers and shape bucketing.
    pub fn detect(&self, cfg: &OcrConfig, img: &RgbImage) -> Result<Vec<DetectedBox>, OcrError> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(init_state(cfg, !cfg.sequential_sessions)?);
        }
        let Some(state) = guard.as_mut() else { return Err(OcrError::InvalidImage("OCR runtime failed to initialize".into())); };
        state.last_used = Instant::now();

        if state.det.is_none() {
            let paths = resolve_model_paths(&cfg.model_dir, &cfg.language, cfg.det_tier);
            ensure_models_present(&paths)?;
            let env = get_ort_env(cfg.intra_threads)?;
            let (sess, ep) = build_session_with_fallback(&env, &paths.det_onnx, cfg, state.det_ep)?;
            state.det = Some(sess);
            state.det_ep = ep;
        }

        let bucket_step = if state.det_ep == EpTarget::DirectMl && cfg.width_bucket_step {
            64
        } else {
            32
        };
        let (rw, rh, scale_x, scale_y) = prepare_det_input_into(
            img,
            cfg.det.max_side_len,
            bucket_step,
            &mut state.det_scratch,
        );
        let needed = 3 * rw * rh;

        let run_result = {
            let Some(det) = state.det.as_mut() else { return Err(OcrError::InvalidImage("detection session not loaded".into())); };
            let input_name = det
                .inputs()
                .first()
                .map(|o| o.name().to_string())
                .unwrap_or_else(|| "x".to_string());
            let input_view = TensorRef::from_array_view(([1usize, 3, rh, rw], &state.det_scratch[..needed]))?;
            let outputs = match (state.det_ep, state.run_opts.as_ref()) {
                (EpTarget::Cpu, Some(opts)) => {
                    det.run_with_options(ort::inputs![input_name.as_str() => input_view], opts)
                }
                _ => det.run(ort::inputs![input_name.as_str() => input_view]),
            };
            outputs.map(|out| extract_det_map(&out[0], rw, rh))
        };

        let (prob_vec, map_w, map_h) = match run_result {
            Ok(Ok(res)) => res,
            Ok(Err(e)) => return Err(e),
            Err(e) if state.det_ep == EpTarget::DirectMl => {
                if std::env::var_os("APEX_OCR_LOG").is_some() {
                    eprintln!("[apex-ocr] DirectML detect runtime fallback to CPU: {e}");
                }
                // Seamless CPU fallback if DirectML fails (e.g., driver OOM / TDR).
                let paths = resolve_model_paths(&cfg.model_dir, &cfg.language, cfg.det_tier);
                let env = get_ort_env(cfg.intra_threads)?;
                let (mut cpu_sess, _) = build_session_with_fallback(&env, &paths.det_onnx, cfg, EpTarget::Cpu)
                    .map_err(|_| e)?;
                state.det_ep = EpTarget::Cpu;
                let input_name = cpu_sess
                    .inputs()
                    .first()
                    .map(|o| o.name().to_string())
                    .unwrap_or_else(|| "x".to_string());
                let input_view =
                    TensorRef::from_array_view(([1usize, 3, rh, rw], &state.det_scratch[..needed]))?;
                let extracted = {
                    let outputs = match state.run_opts.as_ref() {
                        Some(opts) => {
                            cpu_sess.run_with_options(ort::inputs![input_name.as_str() => input_view], opts)?
                        }
                        None => cpu_sess.run(ort::inputs![input_name.as_str() => input_view])?,
                    };
                    extract_det_map(&outputs[0], rw, rh)?
                };
                state.det = Some(cpu_sess);
                extracted
            }
            Err(e) => return Err(OcrError::Ort(e)),
        };

        if cfg.sequential_sessions {
            state.det = None;
        }

        let boxes = extract_text_boxes(
            &prob_vec,
            (map_w, map_h),
            (scale_x, scale_y),
            (img.width(), img.height()),
            &cfg.det,
        );
        Ok(boxes)
    }

    /// Run width-bucketed batched CTC recognition across detected boxes.
    pub fn recognize_boxes(
        &self,
        cfg: &OcrConfig,
        img: &RgbImage,
        boxes: &[DetectedBox],
    ) -> Result<Vec<TextLine>, OcrError> {
        if boxes.is_empty() {
            return Ok(Vec::new());
        }

        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(init_state(cfg, false)?);
        }
        let Some(state) = guard.as_mut() else { return Err(OcrError::InvalidImage("OCR runtime failed to initialize".into())); };
        state.last_used = Instant::now();

        if cfg.sequential_sessions {
            state.det = None;
        }

        if state.rec.is_none() || state.rec_loaded_lang != cfg.language {
            let paths = resolve_model_paths(&cfg.model_dir, &cfg.language, cfg.det_tier);
            ensure_models_present(&paths)?;
            let env = get_ort_env(cfg.intra_threads)?;
            let (sess, ep) = build_session_with_fallback(&env, &paths.rec_onnx, cfg, state.rec_ep)?;
            state.rec_target_h = infer_rec_height(&sess).unwrap_or(cfg.rec_target_height as usize);
            state.charset = Charset::from_file(&paths.dict_txt)?;
            state.rec = Some(sess);
            state.rec_ep = ep;
            state.rec_loaded_lang = cfg.language.clone();
        }

        let target_h = state.rec_target_h;

        // Crop and pre-resize in parallel via rayon.
        let mut crops: Vec<RgbImage> = boxes
            .par_iter()
            .map(|b| {
                let crop = crop_line(img, &b.quad);
                let (cw, ch) = crop.dimensions();
                let new_w = (((cw as f32 / ch.max(1) as f32) * target_h as f32).round() as u32)
                    .clamp(8, 2048);
                if ch == target_h as u32 && cw == new_w {
                    crop
                } else {
                    let filter = if ch < target_h as u32 {
                        FilterType::CatmullRom
                    } else {
                        FilterType::Triangle
                    };
                    image::imageops::resize(&crop, new_w, target_h as u32, filter)
                }
            })
            .collect();

        // Optional 0/180 orientation classification (batched in chunks of 16 with zero-copy TensorRef).
        if cfg.enable_angle_cls
            && !crops.is_empty()
            && let Some(cls_session) = state.cls.as_mut()
        {
            let cls_input_name = cls_session
                .inputs()
                .first()
                .map(|o| o.name().to_string())
                .unwrap_or_else(|| "x".to_string());
            let cls_chunk = 16usize;
            let mut cls_buf = vec![0.0f32; cls_chunk * 3 * 48 * 192];
            for chunk in crops.chunks_mut(cls_chunk) {
                let b = chunk.len();
                let thumbs: Vec<RgbImage> = chunk
                    .par_iter()
                    .map(|c| image::imageops::resize(c, 192, 48, FilterType::Triangle))
                    .collect();
                let refs: Vec<&RgbImage> = thumbs.iter().collect();
                let needed = b * 3 * 48 * 192;
                pack_rec_batch_into(&refs, 48, 192, &mut cls_buf);
                let view = TensorRef::from_array_view(([b, 3usize, 48, 192], &cls_buf[..needed]))?;
                let out = cls_session.run(ort::inputs![cls_input_name.as_str() => view])?;
                let (_, probs) = out[0].try_extract_tensor::<f32>()?;
                for (bi, crop) in chunk.iter_mut().enumerate() {
                    let off = bi * 2;
                    if off + 1 < probs.len() && probs[off + 1] > probs[off] && probs[off + 1] > 0.85
                    {
                        *crop = image::imageops::rotate180(crop);
                    }
                }
            }
        }

        // Pair each crop with its DirectML-friendly width bucket (or exact 4px-aligned width on CPU).
        let use_bucket_ladder = state.rec_ep == EpTarget::DirectMl;
        let mut indexed_widths: Vec<(usize, usize)> = crops
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let w = c.width() as usize;
                let bw = if use_bucket_ladder {
                    snap_width_bucket(w)
                } else {
                    w.div_ceil(4) * 4
                };
                (i, bw.max(16))
            })
            .collect();
        indexed_widths.sort_by_key(|&(idx, bw)| (bw, crops[idx].width()));

        let batches = group_crops_by_width_bucket(&indexed_widths, cfg.rec_batch_size);
        let mut results: Vec<Option<(String, f32)>> = vec![None; boxes.len()];

        for (batch_w, group) in batches {
            let b_len = group.len();
            let refs: Vec<&RgbImage> = group.iter().map(|&idx| &crops[idx]).collect();
            let needed = b_len * 3 * target_h * batch_w;
            pack_rec_batch_into(&refs, target_h, batch_w, &mut state.rec_scratch);

            let run_res = {
                let Some(rec) = state.rec.as_mut() else { return Err(OcrError::InvalidImage("recognition session not loaded".into())); };
                let rec_input_name = rec
                    .inputs()
                    .first()
                    .map(|o| o.name().to_string())
                    .unwrap_or_else(|| "x".to_string());
                let input_view = TensorRef::from_array_view((
                    [b_len, 3usize, target_h, batch_w],
                    &state.rec_scratch[..needed],
                ))?;
                let outputs = match (state.rec_ep, state.run_opts.as_ref()) {
                    (EpTarget::Cpu, Some(opts)) => {
                        rec.run_with_options(ort::inputs![rec_input_name.as_str() => input_view], opts)
                    }
                    _ => rec.run(ort::inputs![rec_input_name.as_str() => input_view]),
                };
                outputs.map(|out| decode_rec_outputs(&out[0], &group, &state.charset))
            };

            let decoded = match run_res {
                Ok(Ok(d)) => d,
                Ok(Err(e)) => return Err(e),
                Err(e) if state.rec_ep == EpTarget::DirectMl => {
                    if std::env::var_os("APEX_OCR_LOG").is_some() {
                        eprintln!("[apex-ocr] DirectML rec runtime fallback to CPU: {e}");
                    }
                    // Self-heal DirectML failure by seamlessly falling back to CPU recognition.
                    let paths = resolve_model_paths(&cfg.model_dir, &cfg.language, cfg.det_tier);
                    let env = get_ort_env(cfg.intra_threads)?;
                    let (mut cpu_sess, _) =
                        build_session_with_fallback(&env, &paths.rec_onnx, cfg, EpTarget::Cpu)
                            .map_err(|_| e)?;
                    state.rec_ep = EpTarget::Cpu;
                    let rec_input_name = cpu_sess
                        .inputs()
                        .first()
                        .map(|o| o.name().to_string())
                        .unwrap_or_else(|| "x".to_string());
                    let input_view = TensorRef::from_array_view((
                        [b_len, 3usize, target_h, batch_w],
                        &state.rec_scratch[..needed],
                    ))?;
                    let d = {
                        let outputs = match state.run_opts.as_ref() {
                            Some(opts) => cpu_sess.run_with_options(
                                ort::inputs![rec_input_name.as_str() => input_view],
                                opts,
                            )?,
                            None => cpu_sess.run(ort::inputs![rec_input_name.as_str() => input_view])?,
                        };
                        decode_rec_outputs(&outputs[0], &group, &state.charset)?
                    };
                    state.rec = Some(cpu_sess);
                    d
                }
                Err(e) => return Err(OcrError::Ort(e)),
            };

            for (orig_idx, txt, conf) in decoded {
                results[orig_idx] = Some((txt, conf));
            }
        }

        if cfg.sequential_sessions {
            state.rec = None;
        }

        let mut lines = Vec::with_capacity(boxes.len());
        for (i, b) in boxes.iter().enumerate() {
            let (text, conf) = results[i].take().unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let angle_deg = compute_quad_angle_deg(&b.quad);
            lines.push(TextLine {
                text,
                confidence: conf,
                bbox: b.bbox,
                quad: b.quad,
                angle_deg,
                escalated: false,
                is_formula_candidate: false,
            });
        }
        Ok(lines)
    }
}

impl Default for OcrRuntime {
    fn default() -> Self {
        Self::new()
    }
}

fn extract_det_map(
    val: &ort::value::DynValue,
    fallback_w: usize,
    fallback_h: usize,
) -> Result<(Vec<f32>, usize, usize), OcrError> {
    let (shape, prob_slice) = val.try_extract_tensor::<f32>()?;
    let (map_h, map_w) = match shape.len() {
        4 => (shape[2] as usize, shape[3] as usize),
        3 => (shape[1] as usize, shape[2] as usize),
        2 => (shape[0] as usize, shape[1] as usize),
        _ => (fallback_h, fallback_w),
    };
    Ok((prob_slice.to_vec(), map_w, map_h))
}

fn decode_rec_outputs(
    val: &ort::value::DynValue,
    group: &[usize],
    charset: &Charset,
) -> Result<Vec<(usize, String, f32)>, OcrError> {
    let (shape, logits) = val.try_extract_tensor::<f32>()?;
    if shape.len() != 3 {
        return Err(OcrError::InvalidImage(format!(
            "unexpected recognition output rank: {:?}",
            shape
        )));
    }
    let out_b = shape[0] as usize;
    let time_steps = shape[1] as usize;
    let num_classes = shape[2] as usize;
    let sample_stride = time_steps * num_classes;

    let decoded: Vec<(usize, String, f32)> = (0..out_b.min(group.len()))
        .into_par_iter()
        .map(|bi| {
            let orig_idx = group[bi];
            let slice = &logits[bi * sample_stride..(bi + 1) * sample_stride];
            let (txt, conf) = decode_ctc_greedy(slice, time_steps, num_classes, charset);
            (orig_idx, txt, conf)
        })
        .collect();
    Ok(decoded)
}

fn resolve_ep_targets(backend: HardwareBackend) -> (EpTarget, EpTarget) {
    let dml_ok = is_directml_available();
    match backend {
        HardwareBackend::Cpu => (EpTarget::Cpu, EpTarget::Cpu),
        HardwareBackend::DirectMl => {
            if dml_ok {
                (EpTarget::DirectMl, EpTarget::DirectMl)
            } else {
                (EpTarget::Cpu, EpTarget::Cpu)
            }
        }
        HardwareBackend::Hybrid => {
            if dml_ok {
                (EpTarget::DirectMl, EpTarget::Cpu)
            } else {
                (EpTarget::Cpu, EpTarget::Cpu)
            }
        }
        HardwareBackend::Auto => {
            if dml_ok {
                // Default to Hybrid (DirectML det + CPU rec) or DirectML based on benchmark tuning.
                (EpTarget::DirectMl, EpTarget::Cpu)
            } else {
                (EpTarget::Cpu, EpTarget::Cpu)
            }
        }
    }
}

fn is_directml_available() -> bool {
    #[cfg(any(feature = "directml", target_os = "windows"))]
    {
        let avail = ort::ep::DirectML::is_available();
        let api_ok = ort::ep::directml::api().is_some();
        if std::env::var_os("APEX_OCR_LOG").is_some() {
            eprintln!("[apex-ocr] DirectML is_available={avail:?}, api_ok={api_ok}");
        }
        avail.unwrap_or(false) || api_ok
    }
    #[cfg(not(any(feature = "directml", target_os = "windows")))]
    {
        false
    }
}

fn init_state(cfg: &OcrConfig, eager_load_all: bool) -> Result<LoadedSessions, OcrError> {
    let paths = resolve_model_paths(&cfg.model_dir, &cfg.language, cfg.det_tier);
    ensure_models_present(&paths)?;

    let env = get_ort_env(cfg.intra_threads)?;
    let (want_det_ep, want_rec_ep) = resolve_ep_targets(cfg.backend);

    let (det, det_ep) = if eager_load_all {
        let (s, ep) = build_session_with_fallback(&env, &paths.det_onnx, cfg, want_det_ep)?;
        (Some(s), ep)
    } else {
        (None, want_det_ep)
    };

    let (rec, rec_ep, rec_target_h) = if eager_load_all {
        let (s, ep) = build_session_with_fallback(&env, &paths.rec_onnx, cfg, want_rec_ep)?;
        let h = infer_rec_height(&s).unwrap_or(cfg.rec_target_height as usize);
        (Some(s), ep, h)
    } else {
        (None, want_rec_ep, cfg.rec_target_height as usize)
    };

    let cls = match &paths.cls_onnx {
        Some(p) if cfg.enable_angle_cls => {
            let (s, _) = build_session_with_fallback(&env, p, cfg, EpTarget::Cpu)?;
            Some(s)
        }
        _ => None,
    };

    let charset = Charset::from_file(&paths.dict_txt)?;

    let run_opts = if cfg.enable_arena_shrinkage {
        RunOptions::new().ok().map(|mut opts| {
            let _ = opts.set("memory.enable_memory_arena_shrinkage", "cpu:0");
            opts
        })
    } else {
        None
    };

    let rec_loaded_lang = if rec.is_some() {
        cfg.language.clone()
    } else {
        String::new()
    };

    Ok(LoadedSessions {
        det,
        rec,
        cls,
        det_ep,
        rec_ep,
        rec_loaded_lang,
        charset,
        rec_target_h,
        run_opts,
        det_scratch: Vec::new(),
        rec_scratch: Vec::new(),
        last_used: Instant::now(),
    })
}

fn build_session_with_fallback(
    env: &Environment,
    path: &Path,
    cfg: &OcrConfig,
    target: EpTarget,
) -> Result<(Session, EpTarget), OcrError> {
    if target == EpTarget::DirectMl {
        match build_directml_session(env, path, cfg) {
            Ok(sess) => return Ok((sess, EpTarget::DirectMl)),
            Err(e) => {
                if std::env::var_os("APEX_OCR_LOG").is_some() {
                    eprintln!("[apex-ocr] DirectML fallback to CPU for {}: {e}", path.display());
                }
            }
        }
    }
    let cpu_sess = build_cpu_session(env, path, cfg)?;
    Ok((cpu_sess, EpTarget::Cpu))
}

#[cfg(any(feature = "directml", target_os = "windows"))]
fn build_directml_session(
    env: &Environment,
    path: &Path,
    cfg: &OcrConfig,
) -> Result<Session, OcrError> {
    use ort::ep::directml::{DeviceFilter, PerformancePreference};

    let low_vram = matches!(
        cfg.memory_budget,
        MemoryBudget::IGpu512MB | MemoryBudget::UltraLow256MB
    );

    let make_builder = || -> Result<ort::session::builder::SessionBuilder, OcrError> {
        let mut builder = Session::builder(env)?
            .with_optimization_level(GraphOptimizationLevel::Level1)
            .unwrap_or_else(|e| e.recover())
            .with_parallel_execution(false)
            .unwrap_or_else(|e| e.recover())
            .with_memory_pattern(false)
            .unwrap_or_else(|e| e.recover())
            .with_intra_threads(cfg.intra_threads.max(1))
            .unwrap_or_else(|e| e.recover())
            .with_inter_threads(1)
            .unwrap_or_else(|e| e.recover())
            .with_intra_op_spinning(false)
            .unwrap_or_else(|e| e.recover())
            .with_inter_op_spinning(false)
            .unwrap_or_else(|e| e.recover());
        if low_vram {
            builder = builder
                .with_prepacking(false)
                .unwrap_or_else(|e| e.recover());
        }
        Ok(builder)
    };

    // Prefer DeviceFilter::Gpu (DML2 API), falling back to explicit device_id(0) (DML1 API) if needed.
    let dml2 = ort::ep::DirectML::default()
        .with_device_filter(DeviceFilter::Gpu)
        .with_performance_preference(PerformancePreference::Default)
        .build()
        .error_on_failure();

    if let Ok(mut builder) = make_builder().and_then(|b| {
        b.with_execution_providers([dml2])
            .map_err(|e| OcrError::Http(format!("DML2 register failed: {e}")))
    })
        && let Ok(sess) = builder.commit_from_file(path) {
            return Ok(sess);
        }

    let dml1 = ort::ep::DirectML::default()
        .with_device_id(0)
        .build()
        .error_on_failure();
    let mut builder = make_builder()?
        .with_execution_providers([dml1])
        .map_err(|e| OcrError::Http(format!("DirectML EP registration failed: {e}")))?;
    Ok(builder.commit_from_file(path)?)
}

#[cfg(not(any(feature = "directml", target_os = "windows")))]
fn build_directml_session(
    env: &Environment,
    path: &Path,
    cfg: &OcrConfig,
) -> Result<Session, OcrError> {
    build_cpu_session(env, path, cfg)
}

fn build_cpu_session(env: &Environment, path: &Path, cfg: &OcrConfig) -> Result<Session, OcrError> {
    let low_ram = matches!(
        cfg.memory_budget,
        MemoryBudget::IGpu512MB | MemoryBudget::UltraLow256MB
    );

    // Try loading pre-optimized graph from cache for instant cold starts.
    if cfg.enable_graph_cache
        && let Some(cache_path) = optimized_cache_path(path, &cfg.model_dir) {
            if is_cache_fresh(path, &cache_path) {
                if let Ok(sess) = build_cpu_builder(env, cfg, low_ram).map(|b| b.with_optimization_level(GraphOptimizationLevel::Disable).unwrap_or_else(|e| e.recover()))
                    .and_then(|mut b| Ok(b.commit_from_file(&cache_path)?))
                {
                    return Ok(sess);
                }
                let _ = std::fs::remove_file(&cache_path);
            }

            // Otherwise optimize with Level3 and persist to cache_path.
            if let Some(parent) = cache_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let mut builder = build_cpu_builder(env, cfg, low_ram)?
                .with_optimization_level(GraphOptimizationLevel::Level3)
                .unwrap_or_else(|e| e.recover())
                .with_optimized_model_path(&cache_path)
                .unwrap_or_else(|e| e.recover());
            #[cfg(feature = "coreml")]
            {
                builder = builder
                    .with_execution_providers([ort::ep::CoreML::default().build()])
                    .unwrap_or_else(|e| e.recover());
            }
            #[cfg(feature = "cuda")]
            {
                builder = builder
                    .with_execution_providers([ort::ep::CUDA::default().build()])
                    .unwrap_or_else(|e| e.recover());
            }
            return Ok(builder.commit_from_file(path)?);
        }

    let mut builder = build_cpu_builder(env, cfg, low_ram)?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .unwrap_or_else(|e| e.recover());
    #[cfg(feature = "coreml")]
    {
        builder = builder
            .with_execution_providers([ort::ep::CoreML::default().build()])
            .unwrap_or_else(|e| e.recover());
    }
    #[cfg(feature = "cuda")]
    {
        builder = builder
            .with_execution_providers([ort::ep::CUDA::default().build()])
            .unwrap_or_else(|e| e.recover());
    }
    Ok(builder.commit_from_file(path)?)
}

fn build_cpu_builder(
    env: &Environment,
    cfg: &OcrConfig,
    low_ram: bool,
) -> Result<ort::session::builder::SessionBuilder, OcrError> {
    let mut builder = Session::builder(env)?
        .with_intra_threads(cfg.intra_threads.max(1))
        .unwrap_or_else(|e| e.recover())
        .with_inter_threads(1)
        .unwrap_or_else(|e| e.recover())
        .with_parallel_execution(false)
        .unwrap_or_else(|e| e.recover())
        .with_flush_to_zero()
        .unwrap_or_else(|e| e.recover())
        .with_intra_op_spinning(false)
        .unwrap_or_else(|e| e.recover())
        .with_inter_op_spinning(false)
        .unwrap_or_else(|e| e.recover());

    if low_ram {
        builder = builder
            .with_memory_pattern(false)
            .unwrap_or_else(|e| e.recover())
            .with_prepacking(false)
            .unwrap_or_else(|e| e.recover());
    }
    Ok(builder)
}

fn optimized_cache_path(model_path: &Path, model_dir: &Path) -> Option<PathBuf> {
    let stem = model_path.file_stem()?.to_string_lossy();
    let parent_name = model_path
        .parent()
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();
    let tag = if parent_name.is_empty() || parent_name == "models" {
        stem.to_string()
    } else {
        format!("{parent_name}_{stem}")
    };
    Some(model_dir.join("cache").join(format!("{tag}.cpu.opt.onnx")))
}

fn is_cache_fresh(src: &Path, cache: &Path) -> bool {
    let Ok(src_meta) = std::fs::metadata(src) else {
        return false;
    };
    let Ok(cache_meta) = std::fs::metadata(cache) else {
        return false;
    };
    if cache_meta.len() == 0 {
        return false;
    }
    match (src_meta.modified(), cache_meta.modified()) {
        (Ok(sm), Ok(cm)) => cm >= sm,
        _ => true,
    }
}

fn infer_rec_height(rec: &Session) -> Option<usize> {
    let input = rec.inputs().first()?;
    if let ValueType::Tensor { shape, .. } = input.dtype()
        && shape.len() == 4 && shape[2] > 0 {
            return Some(shape[2] as usize);
        }
    None
}

/// Pack cropped line images into reusable NCHW `[B, 3, target_h, batch_w]` buffer (BGR, `[-1, 1]`).
fn pack_rec_batch_into(
    imgs: &[&RgbImage],
    target_h: usize,
    batch_w: usize,
    buf: &mut Vec<f32>,
) {
    let b_len = imgs.len();
    let plane = target_h * batch_w;
    let sample_size = 3 * plane;
    let needed = b_len * sample_size;
    if buf.len() < needed {
        buf.resize(needed, 0.0);
    }

    buf[..needed]
        .par_chunks_mut(sample_size)
        .zip(imgs.par_iter())
        .for_each(|(dst, img)| {
            dst.fill(0.0);
            let (iw, ih) = img.dimensions();
            let cw = (iw as usize).min(batch_w);
            let ch = (ih as usize).min(target_h);
            let raw = img.as_raw();
            let iw_u = iw as usize;

            let (ch0, rest) = dst.split_at_mut(plane);
            let (ch1, ch2) = rest.split_at_mut(plane);

            for y in 0..ch {
                let src_row = &raw[y * iw_u * 3..(y * iw_u + cw) * 3];
                let dst_off = y * batch_w;
                for x in 0..cw {
                    let px = &src_row[x * 3..x * 3 + 3];
                    ch0[dst_off + x] = px[2] as f32 / 127.5 - 1.0;
                    ch1[dst_off + x] = px[1] as f32 / 127.5 - 1.0;
                    ch2[dst_off + x] = px[0] as f32 / 127.5 - 1.0;
                }
            }
        });
}

#[inline]
fn compute_quad_angle_deg(quad: &Quad) -> f32 {
    let dx = quad.0[1][0] - quad.0[0][0];
    let dy = quad.0[1][1] - quad.0[0][1];
    dy.atan2(dx).to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_bucketing_keeps_short_and_long_crops_separate() {
        assert_eq!(snap_width_bucket(45), 128);
        assert_eq!(snap_width_bucket(128), 128);
        assert_eq!(snap_width_bucket(129), 192);
        assert_eq!(snap_width_bucket(500), 512);

        let items = vec![
            (0, snap_width_bucket(40)),  // 128
            (1, snap_width_bucket(88)),  // 128
            (2, snap_width_bucket(110)), // 128
            (3, snap_width_bucket(450)), // 512
            (4, snap_width_bucket(480)), // 512
        ];
        let batches = group_crops_by_width_bucket(&items, 4);
        assert_eq!(batches.len(), 2);
        assert_eq!(batches[0], (128, vec![0, 1, 2]));
        assert_eq!(batches[1], (512, vec![3, 4]));
    }
}
