//! Pure-Rust Speech-to-Text (STT) engine adapted from `Handy-0.10.2`, running completely
//! off the UI/render path with deterministic RAII cancellation and teardown.
//!
//! Architecture:
//! - [`vad`]: zero-allocation circular-ring [`SmoothedVad`], [`AdaptiveEnergyVad`], and optional
//!   [`SileroOnnxVad`] (`ort 2.0`).
//! - [`visualizer`]: zero-allocation in-place radix-2 512-pt FFT producing 16 logarithmic bands.
//! - [`chunking`]: Handy's pause-aware 30–40 s chunker & script-aware transcript joiner.
//! - [`text`]: optimized filler removal, stack Levenshtein + Soundex custom dictionary, and stutter cleanup.
//! - [`capture`]: wait-free SPSC `cpal` mic capture -> 16 kHz resampler -> [`CaptureSink`].
//! - [`WinRtSpeechRecognizer`] (Windows out-of-the-box continuous dictation) + [`OnnxSttBackend`]
//!   (`rayon`-parallelized 80-bin Log-Mel STFT + local ONNX CTC ASR inference when weights exist).

pub mod capture;
pub mod chunking;
pub mod text;
pub mod vad;
pub mod visualizer;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ort::session::Session;
use ort::value::TensorRef;
use rayon::prelude::*;
use thiserror::Error;

use capture::{CaptureVad, MicCapture, VadPolicy, VisualizerLevels};
use chunking::{Chunker, join_transcripts};
use text::{OutputLanguageEvidence, post_process_transcription};
use vad::{
    AdaptiveEnergyVad, SileroOnnxVad, SmoothedVad, SpeechScorer, VAD_FRAME_SAMPLES, VAD_ONSET_MS,
    VAD_PREFILL_MS, VAD_STREAMING_HANGOVER_MS, WHISPER_SAMPLE_RATE, frames_for_duration_ms,
};
use visualizer::VISUALIZER_BUCKETS;

/// Structured error type for speech-to-text initialization, capture, and decoding.
#[derive(Debug, Error)]
pub enum SttError {
    #[error("dictation is already active")]
    AlreadyActive,
    #[error("no microphone input device available")]
    NoInputDevice,
    #[error("microphone configuration error: {0}")]
    AudioConfig(String),
    #[error("voice activity detector error: {0}")]
    Vad(#[from] vad::VadError),
    #[error("speech recognition backend error: {0}")]
    Backend(String),
    #[error("no offline ONNX ASR model installed and OS dictation unavailable")]
    NoBackend,
    #[error("dictation cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SttPhase {
    #[default]
    Idle,
    Listening,
    Transcribing,
    Failed,
}

#[derive(Debug, Clone, Default)]
pub struct SttStatus {
    pub phase: SttPhase,
    pub elapsed_ms: u64,
    pub backend_name: String,
    pub speech_detected: bool,
    pub levels: [f32; VISUALIZER_BUCKETS],
    pub partial_text: String,
    pub last_error: Option<String>,
}

impl SttStatus {
    pub fn is_active(&self) -> bool {
        matches!(self.phase, SttPhase::Listening | SttPhase::Transcribing)
    }
}

#[derive(Debug, Clone)]
pub struct SttTranscript {
    pub text: String,
    #[cfg(test)]
    pub raw_text: String,
    #[cfg(test)]
    pub language: Option<String>,
    #[cfg(test)]
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
pub enum SttEvent {
    Partial(String),
    Final(SttTranscript),
    Error(String),
    Stopped,
}

#[derive(Debug, Clone)]
pub struct SttConfig {
    pub language: String,
    pub custom_words: Vec<String>,
    pub custom_word_threshold: f64,
    pub remove_fillers: bool,
    pub custom_filler_words: Option<Vec<String>>,
    pub model_dir: Option<PathBuf>,
}

impl Default for SttConfig {
    fn default() -> Self {
        Self {
            language: "en".to_string(),
            custom_words: vec!["NoteSys".to_string()],
            custom_word_threshold: 0.35,
            remove_fillers: true,
            custom_filler_words: None,
            model_dir: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SttCancelToken {
    flag: Arc<AtomicBool>,
}

impl SttCancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

/// Pluggable Speech-to-Text decoder operating on 16 kHz mono PCM chunks.
pub trait SttBackend: Send + Sync {
    fn name(&self) -> &str;
    fn transcribe(
        &self,
        pcm_16k: &[f32],
        cfg: &SttConfig,
        cancel: &SttCancelToken,
    ) -> Result<(String, Option<String>), SttError>;
}

// ============================================================================
// Pure-Rust Rayon-Parallel 80-bin Log-Mel Spectrogram Feature Extractor
// ============================================================================

const MEL_N_FFT: usize = 512;
const MEL_WIN_LEN: usize = 400;
const MEL_HOP_LEN: usize = 160;
const MEL_BINS: usize = 80;

struct MelTables {
    hann: [f32; MEL_WIN_LEN],
    bitrev: [usize; MEL_N_FFT],
    twiddles: Vec<(f32, f32)>,
    filters: Vec<Vec<(usize, f32)>>,
}

fn hz_to_mel_slaney(hz: f32) -> f32 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = (6.4f32).ln() / 27.0;
    if hz >= min_log_hz {
        min_log_mel + (hz / min_log_hz).ln() / logstep
    } else {
        hz / f_sp
    }
}

fn mel_to_hz_slaney(mel: f32) -> f32 {
    let f_sp = 200.0 / 3.0;
    let min_log_hz = 1000.0;
    let min_log_mel = min_log_hz / f_sp;
    let logstep = (6.4f32).ln() / 27.0;
    if mel >= min_log_mel {
        min_log_hz * ((mel - min_log_mel) * logstep).exp()
    } else {
        mel * f_sp
    }
}

fn mel_tables() -> &'static MelTables {
    static TABLES: OnceLock<MelTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut hann = [0.0f32; MEL_WIN_LEN];
        for (i, w) in hann.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / MEL_WIN_LEN as f32).cos());
        }
        let bits = MEL_N_FFT.trailing_zeros();
        let mut bitrev = [0usize; MEL_N_FFT];
        for (i, slot) in bitrev.iter_mut().enumerate() {
            *slot = i.reverse_bits() >> (usize::BITS - bits);
        }
        let mut twiddles = Vec::with_capacity(MEL_N_FFT);
        let mut half = 1usize;
        while half < MEL_N_FFT {
            let step = -std::f32::consts::PI / half as f32;
            for k in 0..half {
                let (s, c) = (step * k as f32).sin_cos();
                twiddles.push((c, s));
            }
            half <<= 1;
        }

        let n_freqs = MEL_N_FFT / 2 + 1;
        let m_low = hz_to_mel_slaney(0.0);
        let m_high = hz_to_mel_slaney(WHISPER_SAMPLE_RATE as f32 * 0.5);
        let mut mel_hz = Vec::with_capacity(MEL_BINS + 2);
        for m in 0..=(MEL_BINS + 1) {
            let mel = m_low + (m_high - m_low) * (m as f32 / (MEL_BINS + 1) as f32);
            mel_hz.push(mel_to_hz_slaney(mel));
        }

        let mut filters = Vec::with_capacity(MEL_BINS);
        for m in 0..MEL_BINS {
            let f_left = mel_hz[m];
            let f_center = mel_hz[m + 1];
            let f_right = mel_hz[m + 2];
            let enorm = 2.0 / (f_right - f_left).max(1e-6);
            let mut sparse = Vec::new();
            for k in 0..n_freqs {
                let freq = k as f32 * WHISPER_SAMPLE_RATE as f32 / MEL_N_FFT as f32;
                let lower = (freq - f_left) / (f_center - f_left).max(1e-6);
                let upper = (f_right - freq) / (f_right - f_center).max(1e-6);
                let w = lower.min(upper).max(0.0) * enorm;
                if w > 1e-6 {
                    sparse.push((k, w));
                }
            }
            filters.push(sparse);
        }

        MelTables {
            hann,
            bitrev,
            twiddles,
            filters,
        }
    })
}

/// Computes an 80-bin Log-Mel spectrogram (`[MEL_BINS x num_frames]` row-major `[mel * frames + t]`)
/// in parallel across time frames via `rayon`.
pub fn compute_log_mel_spectrogram(pcm_16k: &[f32]) -> (Vec<f32>, usize) {
    if pcm_16k.len() < MEL_WIN_LEN {
        return (vec![0.0; MEL_BINS], 1);
    }
    let tables = mel_tables();
    let num_frames = (pcm_16k.len() - MEL_WIN_LEN) / MEL_HOP_LEN + 1;
    let n_freqs = MEL_N_FFT / 2 + 1;

    // Parallel per-frame STFT -> sparse Slaney Mel projection.
    let frame_mels: Vec<[f32; MEL_BINS]> = (0..num_frames)
        .into_par_iter()
        .map(|t| {
            let start = t * MEL_HOP_LEN;
            let frame = &pcm_16k[start..start + MEL_WIN_LEN];
            let mut re = [0.0f32; MEL_N_FFT];
            let mut im = [0.0f32; MEL_N_FFT];
            for i in 0..MEL_WIN_LEN {
                re[tables.bitrev[i]] = frame[i] * tables.hann[i];
            }

            let mut tw_base = 0usize;
            let mut half = 1usize;
            while half < MEL_N_FFT {
                let step = half << 1;
                let tw = &tables.twiddles[tw_base..tw_base + half];
                for block in (0..MEL_N_FFT).step_by(step) {
                    for (k, &(wr, wi)) in tw.iter().enumerate() {
                        let i0 = block + k;
                        let i1 = i0 + half;
                        let xr = re[i1];
                        let xi = im[i1];
                        let tr = xr * wr - xi * wi;
                        let ti = xr * wi + xi * wr;
                        re[i1] = re[i0] - tr;
                        im[i1] = im[i0] - ti;
                        re[i0] += tr;
                        im[i0] += ti;
                    }
                }
                tw_base += half;
                half = step;
            }

            let mut power = [0.0f32; MEL_N_FFT / 2 + 1];
            for k in 0..n_freqs {
                power[k] = re[k] * re[k] + im[k] * im[k];
            }

            let mut mels = [0.0f32; MEL_BINS];
            for (m, sparse) in tables.filters.iter().enumerate() {
                let mut sum = 0.0f32;
                for &(bin, w) in sparse {
                    sum += power[bin] * w;
                }
                mels[m] = sum.max(1e-10).log10();
            }
            mels
        })
        .collect();

    let max_val = frame_mels
        .iter()
        .flat_map(|row| row.iter().copied())
        .fold(f32::NEG_INFINITY, f32::max);
    let floor = max_val - 8.0;

    let mut out = vec![0.0f32; MEL_BINS * num_frames];
    for (t, frame) in frame_mels.iter().enumerate() {
        for (m, &val) in frame.iter().enumerate() {
            out[m * num_frames + t] = (val.max(floor) + 4.0) * 0.25;
        }
    }
    (out, num_frames)
}

// ============================================================================
// Local ONNX ASR Backend (ort 2.0 + CTC greedy decode)
// ============================================================================

pub fn default_stt_model_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("NOTESYS_STT_MODEL_DIR") {
        return PathBuf::from(dir);
    }
    crate::model::archive::app_data_dir().join("stt").join("models")
}

fn find_onnx_model_files(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    if !dir.is_dir() {
        return None;
    }
    let model = ["model.onnx", "asr.onnx", "encoder.onnx"]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())?;
    let tokens = ["tokens.txt", "vocab.txt"]
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())?;
    Some((model, tokens))
}

fn greedy_ctc_decode(logits: &[f32], num_steps: usize, vocab_size: usize, vocab: &[String]) -> String {
    if num_steps == 0 || vocab_size == 0 || logits.len() < num_steps * vocab_size {
        return String::new();
    }
    let mut out = String::new();
    let mut prev_id: Option<usize> = None;
    for t in 0..num_steps {
        let row = &logits[t * vocab_size..(t + 1) * vocab_size];
        let mut best_id = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (id, &v) in row.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_id = id;
            }
        }
        // Blank ID 0 and repeats are suppressed per CTC rules.
        if best_id != 0 && prev_id != Some(best_id)
            && let Some(tok) = vocab.get(best_id)
        {
            if let Some(rest) = tok.strip_prefix('\u{2581}') {
                if !out.is_empty() {
                    out.push(' ');
                }
                out.push_str(rest);
            } else {
                out.push_str(tok);
            }
        }
        prev_id = Some(best_id);
    }
    out.trim().to_string()
}

/// Offline local ONNX ASR model backend (`ort 2.0`), active whenever `model.onnx` + `tokens.txt`
/// exist in `NOTESYS_STT_MODEL_DIR` or `<app_data_dir>/stt/models`.
pub struct OnnxSttBackend {
    session: Mutex<Session>,
    vocab: Vec<String>,
}

impl OnnxSttBackend {
    pub fn try_load(model_dir: Option<&Path>) -> Result<Option<Self>, SttError> {
        let base = model_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(default_stt_model_dir);
        let Some((model_path, tokens_path)) = find_onnx_model_files(&base) else {
            return Ok(None);
        };
        let tokens_raw = std::fs::read_to_string(&tokens_path)
            .map_err(|e| SttError::Backend(format!("failed reading STT vocab: {e}")))?;
        let vocab: Vec<String> = tokens_raw
            .lines()
            .map(|line| line.split_whitespace().next().unwrap_or("").to_string())
            .collect();
        let env = ort::init()
            .with_name("notesys-stt")
            .with_telemetry(false)
            .build()
            .map_err(|e| SttError::Backend(e.to_string()))?;
        let session = Session::builder(&env)
            .map_err(|e| SttError::Backend(e.to_string()))?
            .with_intra_threads(2)
            .map_err(|e| SttError::Backend(e.to_string()))?
            .commit_from_file(&model_path)
            .map_err(|e| SttError::Backend(e.to_string()))?;
        Ok(Some(Self {
            session: Mutex::new(session),
            vocab,
        }))
    }
}

impl SttBackend for OnnxSttBackend {
    fn name(&self) -> &str {
        "ONNX Local ASR"
    }

    fn transcribe(
        &self,
        pcm_16k: &[f32],
        _cfg: &SttConfig,
        cancel: &SttCancelToken,
    ) -> Result<(String, Option<String>), SttError> {
        if cancel.is_cancelled() {
            return Err(SttError::Cancelled);
        }
        if pcm_16k.is_empty() {
            return Ok((String::new(), None));
        }
        let (mel, num_frames) = compute_log_mel_spectrogram(pcm_16k);
        if cancel.is_cancelled() {
            return Err(SttError::Cancelled);
        }
        let mut guard = self
            .session
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let input_name = guard
            .inputs()
            .first()
            .map(|i| i.name().to_string())
            .unwrap_or_else(|| "input_features".to_string());
        let tensor = TensorRef::from_array_view(([1usize, MEL_BINS, num_frames], mel.as_slice()))
            .map_err(|e| SttError::Backend(e.to_string()))?;
        let outputs = guard
            .run(ort::inputs![input_name.as_str() => tensor])
            .map_err(|e| SttError::Backend(e.to_string()))?;
        let (shape, logits) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| SttError::Backend(e.to_string()))?;
        let dims: Vec<usize> = shape.iter().map(|&d| d.max(0) as usize).collect();
        let (steps, vocab_size) = match dims.as_slice() {
            [_, t, v] => (*t, *v),
            [t, v] => (*t, *v),
            _ => return Err(SttError::Backend("unexpected ONNX ASR output tensor rank".into())),
        };
        Ok((greedy_ctc_decode(logits, steps, vocab_size, &self.vocab), None))
    }
}

// ============================================================================
// Orchestrator Engine + WinRT Continuous Dictation
// ============================================================================

struct SharedSttState {
    status: Mutex<SttStatus>,
    levels: Arc<VisualizerLevels>,
    speech_detected: Arc<AtomicBool>,
    session_gen: AtomicU64,
}

impl Default for SharedSttState {
    fn default() -> Self {
        Self {
            status: Mutex::new(SttStatus::default()),
            levels: Arc::new(VisualizerLevels::default()),
            speech_detected: Arc::new(AtomicBool::new(false)),
            session_gen: AtomicU64::new(0),
        }
    }
}

fn build_vad(model_dir: Option<&Path>) -> CaptureVad {
    let dir = model_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(default_stt_model_dir);
    let silero_path = dir.join("silero_vad.onnx");
    let inner: Box<dyn vad::VoiceActivityDetector> = if silero_path.is_file() {
        match SileroOnnxVad::load(&silero_path, 0.45) {
            Ok(v) => Box::new(v),
            Err(_) => Box::new(AdaptiveEnergyVad::new(VAD_FRAME_SAMPLES, 0.35)),
        }
    } else {
        Box::new(AdaptiveEnergyVad::new(VAD_FRAME_SAMPLES, 0.35))
    };

    let prefill = frames_for_duration_ms(VAD_PREFILL_MS, VAD_FRAME_SAMPLES);
    let stream_hang = frames_for_duration_ms(VAD_STREAMING_HANGOVER_MS, VAD_FRAME_SAMPLES);
    let onset = frames_for_duration_ms(VAD_ONSET_MS, VAD_FRAME_SAMPLES);
    let smoothed = Box::new(SmoothedVad::new(inner, prefill, stream_hang, onset));
    CaptureVad::new(smoothed, stream_hang)
}

fn make_chunk_scorer(model_dir: Option<PathBuf>) -> chunking::MakeScorer {
    Box::new(move || {
        let dir = model_dir.clone().unwrap_or_else(default_stt_model_dir);
        let silero_path = dir.join("silero_vad.onnx");
        if silero_path.is_file()
            && let Ok(v) = SileroOnnxVad::load(&silero_path, 0.45)
        {
            return Ok(Box::new(v) as Box<dyn SpeechScorer>);
        }
        Ok(Box::new(AdaptiveEnergyVad::new(VAD_FRAME_SAMPLES, 0.35)) as Box<dyn SpeechScorer>)
    })
}

/// Decodes an entire speech clip using pause-aware [`Chunker`] + Handy [`text`] post-processing.
#[cfg(test)]
pub fn transcribe_pcm_with_backend(
    pcm_16k: &[f32],
    backend: &dyn SttBackend,
    cfg: &SttConfig,
    cancel: &SttCancelToken,
) -> Result<SttTranscript, SttError> {
    if pcm_16k.is_empty() {
        return Ok(SttTranscript {
            raw_text: String::new(),
            text: String::new(),
            language: Some(cfg.language.clone()),
            duration_ms: 0,
        });
    }
    let duration_ms = (pcm_16k.len() as u64 * 1000) / WHISPER_SAMPLE_RATE as u64;
    let mut chunker = Chunker::new(make_chunk_scorer(cfg.model_dir.clone()));
    let mut chunks = chunker.push(pcm_16k.to_vec());
    chunks.extend(chunker.finish());

    let mut raw_parts = Vec::with_capacity(chunks.len());
    let mut detected_lang: Option<String> = None;
    for chunk in chunks {
        if cancel.is_cancelled() {
            return Err(SttError::Cancelled);
        }
        let (part, lang) = backend.transcribe(&chunk, cfg, cancel)?;
        if detected_lang.is_none() {
            detected_lang = lang;
        }
        if !part.trim().is_empty() {
            raw_parts.push(part);
        }
    }

    let raw_text = join_transcripts(&raw_parts);
    let evidence = if let Some(lang) = &detected_lang {
        OutputLanguageEvidence::ModelDetected(lang.clone())
    } else if !cfg.language.is_empty() {
        OutputLanguageEvidence::UserSelected(cfg.language.clone())
    } else {
        OutputLanguageEvidence::Unknown
    };
    let text = post_process_transcription(
        &raw_text,
        &evidence,
        &cfg.custom_words,
        cfg.custom_word_threshold,
        &cfg.custom_filler_words,
        cfg.remove_fillers,
    );

    Ok(SttTranscript {
        raw_text,
        text,
        language: detected_lang.or_else(|| Some(cfg.language.clone())),
        duration_ms,
    })
}

/// Non-blocking Speech-to-Text engine coordinating live microphone capture, FFT waveform metering,
/// pause-aware chunking, post-processing, and deterministic RAII worker cleanup.
#[derive(Clone, Debug)]
pub struct DictationHistoryEntry {
    pub timestamp: String,
    pub text: String,
}

static STT_REMOVE_FILLERS: AtomicBool = AtomicBool::new(true);
static STT_CUSTOM_WORDS: std::sync::OnceLock<Mutex<Vec<String>>> = std::sync::OnceLock::new();
static STT_HISTORY: std::sync::OnceLock<Mutex<std::collections::VecDeque<DictationHistoryEntry>>> = std::sync::OnceLock::new();

pub fn dictation_remove_fillers() -> bool {
    STT_REMOVE_FILLERS.load(Ordering::Relaxed)
}

pub fn set_dictation_remove_fillers(v: bool) {
    STT_REMOVE_FILLERS.store(v, Ordering::Relaxed);
}

pub fn dictation_custom_words() -> Vec<String> {
    STT_CUSTOM_WORDS
        .get_or_init(|| Mutex::new(vec!["NoteSys".to_owned(), "Notesy".to_owned(), "Matura".to_owned()]))
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_dictation_custom_words(words: Vec<String>) {
    if let Ok(mut g) = STT_CUSTOM_WORDS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
    {
        *g = words;
    }
}

pub fn record_dictation_history(text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    if let Ok(mut q) = STT_HISTORY
        .get_or_init(|| Mutex::new(std::collections::VecDeque::with_capacity(20)))
        .lock()
    {
        if q.len() >= 20 {
            q.pop_back();
        }
        q.push_front(DictationHistoryEntry {
            timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
            text: trimmed.to_owned(),
        });
    }
}

pub fn recent_dictation_history() -> Vec<DictationHistoryEntry> {
    STT_HISTORY
        .get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
        .lock()
        .map(|q| q.iter().cloned().collect())
        .unwrap_or_default()
}

pub fn clear_dictation_history() {
    if let Ok(mut q) = STT_HISTORY
        .get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
        .lock()
    {
        q.clear();
    }
}

pub struct SttEngine {
    shared: Arc<SharedSttState>,
    events_rx: Mutex<Option<mpsc::Receiver<SttEvent>>>,
    stop_flag: Arc<AtomicBool>,
    cancel_token: Mutex<SttCancelToken>,
    worker: Mutex<Option<JoinHandle<()>>>,
    custom_backend: Option<Arc<dyn SttBackend>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for SttEngine {
    fn default() -> Self {
        Self::new(None)
    }
}

impl SttEngine {
    pub fn new(wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        Self::create(None, wake)
    }

    /// Creates an engine pinned to an injected [`SttBackend`] (used by tests and custom pipelines).
    #[cfg(test)]
    pub fn with_backend(
        backend: Arc<dyn SttBackend>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        Self::create(Some(backend), wake)
    }

    fn create(
        custom_backend: Option<Arc<dyn SttBackend>>,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        Self {
            shared: Arc::new(SharedSttState::default()),
            events_rx: Mutex::new(None),
            stop_flag: Arc::new(AtomicBool::new(false)),
            cancel_token: Mutex::new(SttCancelToken::new()),
            worker: Mutex::new(None),
            custom_backend,
            wake,
        }
    }

    pub fn is_active(&self) -> bool {
        self.shared
            .status
            .lock()
            .map(|s| s.is_active())
            .unwrap_or(false)
    }

    pub fn status(&self) -> SttStatus {
        let mut snap = self
            .shared
            .status
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        snap.levels = self.shared.levels.load();
        snap.speech_detected = self.shared.speech_detected.load(Ordering::Acquire);
        snap
    }

    pub fn poll_events(&self) -> Vec<SttEvent> {
        let mut out = Vec::new();
        if let Ok(guard) = self.events_rx.lock()
            && let Some(rx) = &*guard
        {
            while let Ok(ev) = rx.try_recv() {
                out.push(ev);
            }
        }
        out
    }

    pub fn start(&self, cfg: SttConfig) -> Result<(), SttError> {
        if self.is_active() {
            return Err(SttError::AlreadyActive);
        }
        self.join_previous_worker();

        let (tx, rx) = mpsc::channel();
        if let Ok(mut guard) = self.events_rx.lock() {
            *guard = Some(rx);
        }

        let cancel = SttCancelToken::new();
        if let Ok(mut cguard) = self.cancel_token.lock() {
            *cguard = cancel.clone();
        }
        self.stop_flag.store(false, Ordering::Release);
        self.shared.speech_detected.store(false, Ordering::Release);
        self.shared.levels.clear();
        let sgen = self.shared.session_gen.fetch_add(1, Ordering::AcqRel) + 1;

        let onnx_backend = OnnxSttBackend::try_load(cfg.model_dir.as_deref())?;
        let backend_choice: Option<Arc<dyn SttBackend>> = if let Some(b) = &self.custom_backend {
            Some(Arc::clone(b))
        } else {
            onnx_backend.map(|b| Arc::new(b) as Arc<dyn SttBackend>)
        };

        let backend_name = if let Some(b) = &backend_choice {
            b.name().to_string()
        } else if cfg!(windows) {
            "Windows Speech Dictation".to_string()
        } else {
            return Err(SttError::NoBackend);
        };

        if let Ok(mut st) = self.shared.status.lock() {
            *st = SttStatus {
                phase: SttPhase::Listening,
                elapsed_ms: 0,
                backend_name: backend_name.clone(),
                speech_detected: false,
                levels: [0.0; VISUALIZER_BUCKETS],
                partial_text: String::new(),
                last_error: None,
            };
        }

        let ctx = WorkerCtx {
            sgen,
            cfg,
            shared: Arc::clone(&self.shared),
            stop_flag: Arc::clone(&self.stop_flag),
            cancel,
            tx,
            wake: self.wake.clone(),
        };

        let handle = std::thread::Builder::new()
            .name("notesys-stt-worker".into())
            .spawn(move || run_stt_worker(ctx, backend_choice))
            .map_err(|e| SttError::Backend(format!("failed to start STT worker thread: {e}")))?;

        if let Ok(mut wguard) = self.worker.lock() {
            *wguard = Some(handle);
        }
        Ok(())
    }

    /// Requests graceful stop: stops capturing and finalizes pending speech decoding.
    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::Release);
    }

    /// Cancels capture and decoding immediately and discards pending audio.
    pub fn cancel(&self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Ok(c) = self.cancel_token.lock() {
            c.cancel();
        }
    }

    fn join_previous_worker(&self) {
        let handle = self.worker.lock().ok().and_then(|mut g| g.take());
        if let Some(h) = handle {
            let _ = h.join();
        }
    }
}

impl Drop for SttEngine {
    fn drop(&mut self) {
        self.cancel();
        self.join_previous_worker();
    }
}

struct WorkerCtx {
    sgen: u64,
    cfg: SttConfig,
    shared: Arc<SharedSttState>,
    stop_flag: Arc<AtomicBool>,
    cancel: SttCancelToken,
    tx: mpsc::Sender<SttEvent>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl WorkerCtx {
    fn trigger_wake(&self) {
        if let Some(w) = &self.wake {
            w();
        }
    }

    fn finish_idle(&self, err: Option<String>) {
        self.shared.levels.clear();
        if self.shared.session_gen.load(Ordering::Acquire) == self.sgen
            && let Ok(mut st) = self.shared.status.lock()
        {
            st.phase = if err.is_some() { SttPhase::Failed } else { SttPhase::Idle };
            st.last_error = err.clone();
            st.partial_text.clear();
        }
        if let Some(e) = err {
            let _ = self.tx.send(SttEvent::Error(e));
        }
        let _ = self.tx.send(SttEvent::Stopped);
        self.trigger_wake();
    }
}

fn run_stt_worker(ctx: WorkerCtx, backend: Option<Arc<dyn SttBackend>>) {
    if let Some(backend) = backend {
        run_chunked_pcm_session(&ctx, backend.as_ref());
        return;
    }

    #[cfg(windows)]
    {
        run_winrt_dictation_session(&ctx);
    }

    #[cfg(not(windows))]
    {
        ctx.finish_idle(Some(SttError::NoBackend.to_string()));
    }
}

fn run_chunked_pcm_session(ctx: &WorkerCtx, backend: &dyn SttBackend) {
    let cfg = &ctx.cfg;
    let shared = &ctx.shared;
    let stop_flag = &ctx.stop_flag;
    let cancel = &ctx.cancel;
    let tx = &ctx.tx;
    let (pcm_tx, pcm_rx) = mpsc::channel::<Vec<f32>>();
    let vad = build_vad(cfg.model_dir.as_deref());
    let mut mic = match MicCapture::start(
        vad,
        VadPolicy::Streaming,
        Arc::clone(&shared.levels),
        Arc::clone(&shared.speech_detected),
        Some(pcm_tx),
    ) {
        Ok(m) => m,
        Err(e) => {
            ctx.finish_idle(Some(e.to_string()));
            return;
        }
    };

    let started = Instant::now();
    let mut chunker = Chunker::new(make_chunk_scorer(cfg.model_dir.clone()));
    let mut raw_parts: Vec<String> = Vec::new();
    let mut detected_lang: Option<String> = None;

    let evidence_for = |lang: Option<&str>| {
        if let Some(l) = lang {
            OutputLanguageEvidence::ModelDetected(l.to_string())
        } else if !cfg.language.is_empty() {
            OutputLanguageEvidence::UserSelected(cfg.language.clone())
        } else {
            OutputLanguageEvidence::Unknown
        }
    };

    while !stop_flag.load(Ordering::Acquire) && !cancel.is_cancelled() {
        while let Ok(frame) = pcm_rx.try_recv() {
            for chunk in chunker.push(frame) {
                if cancel.is_cancelled() {
                    break;
                }
                if let Ok((part, lang)) = backend.transcribe(&chunk, cfg, cancel) {
                    if detected_lang.is_none() {
                        detected_lang = lang;
                    }
                    if !part.trim().is_empty() {
                        raw_parts.push(part);
                        let joined = join_transcripts(&raw_parts);
                        let processed = post_process_transcription(
                            &joined,
                            &evidence_for(detected_lang.as_deref()),
                            &cfg.custom_words,
                            cfg.custom_word_threshold,
                            &cfg.custom_filler_words,
                            cfg.remove_fillers,
                        );
                        if let Ok(mut st) = shared.status.lock() {
                            st.partial_text = processed.clone();
                        }
                        let _ = tx.send(SttEvent::Partial(processed));
                    }
                }
            }
        }
        if shared.session_gen.load(Ordering::Acquire) == ctx.sgen
            && let Ok(mut st) = shared.status.lock()
        {
            st.elapsed_ms = started.elapsed().as_millis() as u64;
        }
        ctx.trigger_wake();
        std::thread::sleep(Duration::from_millis(35));
    }

    let cap = mic.stop();
    if cancel.is_cancelled() {
        ctx.finish_idle(None);
        return;
    }

    while let Ok(frame) = pcm_rx.try_recv() {
        for chunk in chunker.push(frame) {
            if let Ok((part, lang)) = backend.transcribe(&chunk, cfg, cancel) {
                if detected_lang.is_none() {
                    detected_lang = lang;
                }
                if !part.trim().is_empty() {
                    raw_parts.push(part);
                }
            }
        }
    }

    if let Some(ref c) = cap
        && c.input_silent
        && chunker.samples() == 0
    {
        ctx.finish_idle(Some(
            "Microphone input was completely silent (check mute or input device).".into(),
        ));
        return;
    }
    let _tail_note = cap.and_then(|c| c.tail_report).map(|r| {
        (
            r.withheld_frames,
            r.withheld_voiced_frames,
            r.in_speech,
            r.onset_counter,
            r.hangover_counter,
        )
    });

    if let Ok(mut st) = shared.status.lock() {
        st.phase = SttPhase::Transcribing;
    }
    ctx.trigger_wake();

    for chunk in chunker.finish() {
        if cancel.is_cancelled() {
            ctx.finish_idle(None);
            return;
        }
        match backend.transcribe(&chunk, cfg, cancel) {
            Ok((part, lang)) => {
                if detected_lang.is_none() {
                    detected_lang = lang;
                }
                if !part.trim().is_empty() {
                    raw_parts.push(part);
                }
            }
            Err(SttError::Cancelled) => {
                ctx.finish_idle(None);
                return;
            }
            Err(e) => {
                ctx.finish_idle(Some(e.to_string()));
                return;
            }
        }
    }

    let raw_text = join_transcripts(&raw_parts);
    let processed = post_process_transcription(
        &raw_text,
        &evidence_for(detected_lang.as_deref()),
        &cfg.custom_words,
        cfg.custom_word_threshold,
        &cfg.custom_filler_words,
        cfg.remove_fillers,
    );
    if !processed.is_empty() {
        let _ = tx.send(SttEvent::Final(SttTranscript {
            text: processed,
            #[cfg(test)]
            raw_text,
            #[cfg(test)]
            language: detected_lang.or_else(|| Some(cfg.language.clone())),
            #[cfg(test)]
            duration_ms: started.elapsed().as_millis() as u64,
        }));
    }
    ctx.finish_idle(None);
}

#[cfg(windows)]
fn run_winrt_dictation_session(ctx: &WorkerCtx) {
    let cfg = &ctx.cfg;
    let shared = &ctx.shared;
    let stop_flag = &ctx.stop_flag;
    let cancel = &ctx.cancel;
    let tx = &ctx.tx;
    let finish_idle = |err: Option<String>| ctx.finish_idle(err);
    let trigger_wake = || ctx.trigger_wake();
    let sgen = ctx.sgen;
    use windows::Foundation::TypedEventHandler;
    use windows::Media::SpeechRecognition::{
        SpeechContinuousRecognitionCompletedEventArgs,
        SpeechContinuousRecognitionResultGeneratedEventArgs, SpeechContinuousRecognitionSession,
        SpeechRecognitionResultStatus, SpeechRecognizer,
    };
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

    struct MtaGuard(bool);
    impl Drop for MtaGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: matches successful RoInitialize on this worker thread.
                unsafe { RoUninitialize() };
            }
        }
    }

    // SAFETY: Initialize WinRT MTA once per worker thread.
    let init_hr = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let _mta = MtaGuard(init_hr.is_ok());

    let recognizer = match SpeechRecognizer::new() {
        Ok(r) => r,
        Err(e) => {
            finish_idle(Some(format!(
                "Windows Speech Recognition unavailable ({e}). Install an offline ONNX model in {} or enable Speech Recognition in Windows Settings.",
                default_stt_model_dir().display()
            )));
            return;
        }
    };

    if let Ok(comp) = recognizer.CompileConstraintsAsync().and_then(|op| op.get()) {
        if let Ok(status) = comp.Status()
            && status != SpeechRecognitionResultStatus::Success
        {
            finish_idle(Some(format!("Windows Speech grammar failed ({status:?})")));
            return;
        }
    } else {
        finish_idle(Some("Failed to initialize Windows Speech constraints".into()));
        return;
    }

    let Ok(session) = recognizer.ContinuousRecognitionSession() else {
        finish_idle(Some("Failed to open Windows continuous speech session".into()));
        return;
    };

    // Start lightweight FFT microphone meter in parallel so live waveform stays animated while speaking.
    let vad = build_vad(cfg.model_dir.as_deref());
    let mut mic = MicCapture::start(
        vad,
        VadPolicy::Streaming,
        Arc::clone(&shared.levels),
        Arc::clone(&shared.speech_detected),
        None,
    )
    .ok();

    let cfg_res = cfg.clone();
    let tx_res = tx.clone();
    let shared_res = Arc::clone(shared);
    let result_handler = TypedEventHandler::<
        SpeechContinuousRecognitionSession,
        SpeechContinuousRecognitionResultGeneratedEventArgs,
    >::new(move |_, args| {
        if let Some(arg) = args.as_ref()
            && let Ok(res) = arg.Result()
            && let Ok(raw_h) = res.Text()
        {
            let raw = raw_h.to_string_lossy();
            let evidence = if cfg_res.language.is_empty() {
                OutputLanguageEvidence::Unknown
            } else {
                OutputLanguageEvidence::UserSelected(cfg_res.language.clone())
            };
            let clean = post_process_transcription(
                &raw,
                &evidence,
                &cfg_res.custom_words,
                cfg_res.custom_word_threshold,
                &cfg_res.custom_filler_words,
                cfg_res.remove_fillers,
            );
            if !clean.is_empty() {
                shared_res.speech_detected.store(true, Ordering::Release);
                if let Ok(mut st) = shared_res.status.lock() {
                    st.partial_text = clean.clone();
                }
                let _ = tx_res.send(SttEvent::Final(SttTranscript {
                    text: clean,
                    #[cfg(test)]
                    raw_text: raw,
                    #[cfg(test)]
                    language: Some(cfg_res.language.clone()),
                    #[cfg(test)]
                    duration_ms: 0,
                }));
            }
        }
        Ok(())
    });

    let completed_flag = Arc::new(AtomicBool::new(false));
    let completed_err: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let cf = Arc::clone(&completed_flag);
    let ce = Arc::clone(&completed_err);
    let completed_handler = TypedEventHandler::<
        SpeechContinuousRecognitionSession,
        SpeechContinuousRecognitionCompletedEventArgs,
    >::new(move |_, args| {
        if let Some(arg) = args.as_ref()
            && let Ok(status) = arg.Status()
            && status != SpeechRecognitionResultStatus::Success
            && status != SpeechRecognitionResultStatus::UserCanceled
            && let Ok(mut g) = ce.lock()
        {
            *g = Some(match status {
                SpeechRecognitionResultStatus::MicrophoneUnavailable => {
                    "Microphone unavailable".to_string()
                }
                SpeechRecognitionResultStatus::NetworkFailure => {
                    "Windows Online Speech Recognition network error (or Speech disabled in Windows Settings)".to_string()
                }
                other => format!("Speech recognition ended: {other:?}"),
            });
        }
        cf.store(true, Ordering::Release);
        Ok(())
    });

    let _tok_res = session.ResultGenerated(&result_handler).ok();
    let _tok_cmp = session.Completed(&completed_handler).ok();

    if let Err(e) = session.StartAsync().and_then(|op| op.get()) {
        if let Some(mut m) = mic.take() {
            let _ = m.stop();
        }
        finish_idle(Some(format!(
            "Could not start Windows dictation ({e}). Ensure Settings > Privacy & Security > Speech > Online speech recognition is enabled or place an ONNX ASR model in {}.",
            default_stt_model_dir().display()
        )));
        return;
    }

    let started = Instant::now();
    while !stop_flag.load(Ordering::Acquire)
        && !cancel.is_cancelled()
        && !completed_flag.load(Ordering::Acquire)
    {
        if shared.session_gen.load(Ordering::Acquire) == sgen
            && let Ok(mut st) = shared.status.lock()
        {
            st.elapsed_ms = started.elapsed().as_millis() as u64;
        }
        trigger_wake();
        std::thread::sleep(Duration::from_millis(45));
    }

    if cancel.is_cancelled() {
        if let Ok(op) = session.CancelAsync() {
            let _ = op.get();
        }
    } else if !completed_flag.load(Ordering::Acquire)
        && let Ok(op) = session.StopAsync()
    {
        let _ = op.get();
    }
    if let Some(mut m) = mic.take() {
        let _ = m.stop();
    }
    let _ = recognizer.Close();
    let err = completed_err.lock().ok().and_then(|mut g| g.take());
    finish_idle(err);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockSttBackend {
        response: String,
        detected_lang: Option<String>,
    }

    impl SttBackend for MockSttBackend {
        fn name(&self) -> &str {
            "MockStt"
        }

        fn transcribe(
            &self,
            _pcm_16k: &[f32],
            _cfg: &SttConfig,
            cancel: &SttCancelToken,
        ) -> Result<(String, Option<String>), SttError> {
            if cancel.is_cancelled() {
                return Err(SttError::Cancelled);
            }
            Ok((self.response.clone(), self.detected_lang.clone()))
        }
    }

    #[test]
    fn end_to_end_pipeline_postprocesses_mock_transcript() {
        let backend = MockSttBackend {
            response: "Uhm, Charge B I I I I think R and D works".to_string(),
            detected_lang: Some("en".to_string()),
        };
        let cfg = SttConfig {
            custom_words: vec!["ChargeBee".to_string(), "R&D".to_string()],
            ..Default::default()
        };
        let pcm = vec![0.1f32; WHISPER_SAMPLE_RATE as usize * 2];
        let cancel = SttCancelToken::new();

        let tr = transcribe_pcm_with_backend(&pcm, &backend, &cfg, &cancel).unwrap();
        assert_eq!(tr.duration_ms, 2000);
        assert_eq!(tr.language.as_deref(), Some("en"));
        assert!(tr.raw_text.contains("Charge B"));
        assert_eq!(tr.text, "ChargeBee I think R&D works");
    }

    #[test]
    fn stt_engine_with_backend_lifecycle_is_safe() {
        let backend = Arc::new(MockSttBackend {
            response: "hello notesys".to_string(),
            detected_lang: Some("en".to_string()),
        });
        let engine = SttEngine::with_backend(backend, None);
        assert!(!engine.is_active());
        if engine.start(SttConfig::default()).is_ok() {
            assert_eq!(engine.status().backend_name, "MockStt");
            engine.cancel();
        }
    }

    #[test]
    fn ctc_greedy_decoder_collapses_blanks_and_repeats() {
        let vocab: Vec<String> = vec![
            "<blk>", "\u{2581}hello", "o", "\u{2581}world",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        // Steps: blk, hello, hello, blk, o, world
        let logits = vec![
            5.0, 0.0, 0.0, 0.0,
            0.0, 5.0, 0.0, 0.0,
            0.0, 5.0, 0.0, 0.0,
            5.0, 0.0, 0.0, 0.0,
            0.0, 0.0, 5.0, 0.0,
            0.0, 0.0, 0.0, 5.0,
        ];
        assert_eq!(greedy_ctc_decode(&logits, 6, 4, &vocab), "helloo world");
    }

    #[test]
    fn log_mel_spectrogram_has_expected_dimensions_and_finite_values() {
        let pcm: Vec<f32> = (0..16_000)
            .map(|i| (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 16_000.0).sin() * 0.25)
            .collect();
        let (mel, frames) = compute_log_mel_spectrogram(&pcm);
        assert_eq!(frames, (16_000 - MEL_WIN_LEN) / MEL_HOP_LEN + 1);
        assert_eq!(mel.len(), MEL_BINS * frames);
        assert!(mel.iter().all(|v| v.is_finite()));
    }

    #[test]
    #[ignore]
    fn bench_stt_hotpaths() {
        use std::hint::black_box;
        use crate::engine::stt::vad::VoiceActivityDetector;
        use crate::engine::stt::visualizer::AudioVisualiser;
        let inner = Box::new(AdaptiveEnergyVad::new(VAD_FRAME_SAMPLES, 0.35));
        let mut smoothed = SmoothedVad::new(inner, 15, 52, 2);
        let speech: Vec<f32> = (0..VAD_FRAME_SAMPLES)
            .map(|i| (2.0 * std::f32::consts::PI * 300.0 * i as f32 / 16_000.0).sin() * 0.3)
            .collect();

        let t0 = Instant::now();
        let mut speech_cnt = 0usize;
        for _ in 0..10_000 {
            if smoothed.push_frame(black_box(&speech)).unwrap().is_speech() {
                speech_cnt += 1;
            }
        }
        let vad_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let mut vis = AudioVisualiser::new(16_000, 512, 400.0, 4000.0);
        let t1 = Instant::now();
        let mut acc = 0.0f32;
        for _ in 0..10_000 {
            if let Some(b) = vis.feed(black_box(&speech)) {
                acc += b[0];
            }
        }
        let vis_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let custom_words = vec![
            "NoteSys".into(),
            "ChargeBee".into(),
            "ChatGPT".into(),
            "OpenAI".into(),
            "MacBook Pro".into(),
            "R&D".into(),
        ];
        let lang = OutputLanguageEvidence::UserSelected("en".into());
        let sample_txt = "Uhm, so I I I I think Charge B and Chat G P T in notesys for R and D worked well um today.";
        let t2 = Instant::now();
        let mut bytes = 0usize;
        for _ in 0..5_000 {
            let out = post_process_transcription(black_box(sample_txt), &lang, &custom_words, 0.4, &None, true);
            bytes += out.len();
        }
        let text_ms = t2.elapsed().as_secs_f64() * 1000.0;

        let clip_5s: Vec<f32> = (0..16_000 * 5)
            .map(|i| (2.0 * std::f32::consts::PI * 330.0 * i as f32 / 16_000.0).sin() * 0.25)
            .collect();
        let t3 = Instant::now();
        let (mel, mel_frames) = compute_log_mel_spectrogram(black_box(&clip_5s));
        let mel_ms = t3.elapsed().as_secs_f64() * 1000.0;

        println!(
            "STT hotpaths: SmoothedVad 10k={vad_ms:.2}ms (speech={speech_cnt}) | AudioVisualiser 10k={vis_ms:.2}ms (acc={acc:.2}) | text::post_process 5k={text_ms:.2}ms (bytes={bytes}) | log_mel 5s={mel_ms:.2}ms ({mel_frames} frames, len={})",
            mel.len()
        );
    }
}
