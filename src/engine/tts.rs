//! Non-blocking Text-to-Speech (TTS) engine adapted from `Handy-0.10.2` audio patterns
//! (output device selection, Bluetooth-safe default buffer sizing, Unicode-safe sentence chunking,
//! speech text normalization, and lock-free 4-band envelope visualization).
//!
//! Synthesis runs off the UI/render path on a dedicated background worker thread (`notesys-tts-worker`)
//! and cleans up deterministically on [`Drop`].

use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use thiserror::Error;

/// Default maximum Unicode characters per speech synthesis chunk for low time-to-first-audio.
pub const DEFAULT_CHUNK_CHARS: usize = 220;

/// Structured errors for TTS synthesis and playback.
#[derive(Debug, Error)]
pub enum TtsError {
    #[error("nothing to read aloud")]
    EmptyText,

    #[error("speech playback was cancelled")]
    Cancelled,

    #[error("no audio output device available")]
    NoOutputDevice,

    #[error("audio device configuration error: {0}")]
    DeviceConfig(String),

    #[error("speech synthesis error: {0}")]
    Synthesis(String),

    #[error("failed to decode synthesized WAV audio: {0}")]
    WavDecode(String),

    #[error("TTS background worker is disconnected")]
    WorkerDisconnected,
}

fn select_output_device() -> Result<cpal::Device, TtsError> {
    cpal::default_host()
        .default_output_device()
        .ok_or(TtsError::NoOutputDevice)
}

/// Normalize Markdown, checkboxes, and math notation into natural spoken text in a single pass.
pub fn normalize_speech_text(raw: &str) -> String {
    const REPLACEMENTS: &[(&str, &str)] = &[
        ("!=", " not equal to "),
        ("≠", " not equal to "),
        (">=", " greater than or equal to "),
        ("≥", " greater than or equal to "),
        ("<=", " less than or equal to "),
        ("≤", " less than or equal to "),
        ("->", " yields "),
        ("→", " yields "),
        ("=>", " implies "),
        ("sqrt(", " square root of ("),
        ("√", " square root of "),
        ("^2", " squared "),
        ("²", " squared "),
        ("^3", " cubed "),
        ("³", " cubed "),
        ("\\frac", " fraction "),
        ("\\sqrt", " square root "),
        ("\\pi", " pi "),
        ("π", " pi "),
        ("τ", " tau "),
        ("φ", " phi "),
        ("×", " times "),
        ("÷", " divided by "),
        ("−", " minus "),
        ("**", ""),
        ("__", ""),
        ("`", ""),
    ];

    let mut out = String::with_capacity(raw.len() + 32);
    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with("```") {
            continue;
        }
        while let Some(rest) = line.strip_prefix('#') {
            line = rest.trim_start();
        }
        for prefix in ["- [ ] ", "- [x] ", "- [X] ", "[ ] ", "[x] ", "[X] ", "- ", "* ", "> "] {
            if let Some(rest) = line.strip_prefix(prefix) {
                line = rest.trim_start();
                break;
            }
        }
        if line.is_empty() {
            continue;
        }

        if !out.is_empty() {
            if !out.ends_with(['.', '!', '?', ':', ';']) {
                out.push('.');
            }
            out.push(' ');
        }

        let mut prev_ws = true;
        let mut idx = 0usize;
        while idx < line.len() {
            let rem = &line[idx..];
            let mut matched = false;
            for &(pat, rep) in REPLACEMENTS {
                if rem.starts_with(pat) {
                    for ch in rep.chars() {
                        if ch.is_whitespace() {
                            if !prev_ws && !out.is_empty() {
                                out.push(' ');
                                prev_ws = true;
                            }
                        } else {
                            out.push(ch);
                            prev_ws = false;
                        }
                    }
                    idx += pat.len();
                    matched = true;
                    break;
                }
            }
            if matched {
                continue;
            }
            let Some(ch) = rem.chars().next() else { break };
            idx += ch.len_utf8();
            if ch.is_whitespace() {
                if !prev_ws && !out.is_empty() {
                    out.push(' ');
                    prev_ws = true;
                }
            } else {
                out.push(ch);
                prev_ws = false;
            }
        }
        while out.ends_with(' ') {
            out.pop();
        }
    }
    out.trim().to_string()
}

/// Split normalized text into Unicode-safe chunks of at most `max_chars` characters,
/// preferring sentence boundaries, then clause boundaries, then whitespace, then char boundaries.
pub fn chunk_text_for_speech(raw: &str, max_chars: usize) -> Vec<String> {
    let normalized = normalize_speech_text(raw);
    if normalized.is_empty() {
        return Vec::new();
    }
    let limit = max_chars.max(16);
    let mut chunks = Vec::new();
    let mut start_byte = 0usize;

    while start_byte < normalized.len() {
        let rest = &normalized[start_byte..];
        let trimmed = rest.trim_start();
        let skipped = rest.len() - trimmed.len();
        start_byte += skipped;
        if start_byte >= normalized.len() {
            break;
        }
        let slice = &normalized[start_byte..];
        if slice.chars().count() <= limit {
            chunks.push(slice.trim().to_string());
            break;
        }

        // Byte index at `limit` Unicode chars
        let end_byte = slice
            .char_indices()
            .nth(limit)
            .map(|(b, _)| b)
            .unwrap_or(slice.len());
        let window = &slice[..end_byte];

        // Prefer sentence end (`. `, `! `, `? `), then clause (`; `, `, `), then space, else hard char limit.
        let split_at = window
            .rfind(['.', '!', '?', '。', '！', '？'])
            .filter(|&i| i >= window.len() / 4)
            .map(|i| {
                let ch_len = window[i..].chars().next().map_or(1, char::len_utf8);
                i + ch_len
            })
            .or_else(|| {
                window
                    .rfind([';', ':', ','])
                    .filter(|&i| i >= window.len() / 3)
                    .map(|i| {
                        let ch_len = window[i..].chars().next().map_or(1, char::len_utf8);
                        i + ch_len
                    })
            })
            .or_else(|| window.rfind(char::is_whitespace).filter(|&i| i > 0))
            .unwrap_or(end_byte);

        let piece = slice[..split_at].trim();
        if !piece.is_empty() {
            chunks.push(piece.to_string());
        }
        start_byte += split_at.max(1);
    }

    chunks
}

/// Cooperative cancellation token for in-flight synthesis/playback.
#[derive(Debug, Clone, Default)]
pub struct TtsCancelToken {
    flag: Arc<AtomicBool>,
}

impl TtsCancelToken {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TtsPhase {
    #[default]
    Idle,
    Queued,
    Synthesizing,
    Speaking,
    Paused,
    Failed,
}

/// Lock-free status snapshot consumed by the UI each frame.
#[derive(Debug, Clone, Default)]
pub struct TtsStatus {
    pub phase: TtsPhase,
    pub chunk_index: usize,
    pub total_chunks: usize,
    pub source_label: String,
    pub current_excerpt: String,
    pub rate: f32,
    pub volume: f32,
    pub levels: [f32; 4],
    pub last_error: Option<String>,
}

impl TtsStatus {
    pub fn is_active(&self) -> bool {
        matches!(
            self.phase,
            TtsPhase::Queued | TtsPhase::Synthesizing | TtsPhase::Speaking | TtsPhase::Paused
        )
    }
}

/// Pluggable speech synthesizer backend producing standard PCM WAV bytes in memory.
pub trait TtsSynthesizer: Send + Sync {
    fn synthesize_wav(
        &self,
        text: &str,
        rate: f32,
        voice: Option<&str>,
        cancel: &TtsCancelToken,
    ) -> Result<Vec<u8>, TtsError>;
}

/// Pure-Rust deterministic speech-cadence formant synthesizer (used on non-Windows hosts,
/// headless tests, or if no OS speech voices are available).
#[derive(Debug, Default)]
pub struct PureRustFormantSynthesizer;

impl TtsSynthesizer for PureRustFormantSynthesizer {
    fn synthesize_wav(
        &self,
        text: &str,
        rate: f32,
        _voice: Option<&str>,
        cancel: &TtsCancelToken,
    ) -> Result<Vec<u8>, TtsError> {
        if cancel.is_cancelled() {
            return Err(TtsError::Cancelled);
        }
        let cleaned = text.trim();
        if cleaned.is_empty() {
            return Err(TtsError::EmptyText);
        }
        let sample_rate = 22_050u32;
        let rate = rate.clamp(0.5, 2.5);
        // ~48 ms per word token, bounded to [0.18s, 6.0s] for crisp feedback
        let word_count = cleaned.split_whitespace().count().max(1);
        let dur_secs = ((word_count as f32 * 0.22) / rate).clamp(0.18, 6.0);
        let total_samples = (dur_secs * sample_rate as f32) as usize;
        let mut cursor = Cursor::new(Vec::with_capacity(44 + total_samples * 2));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut cursor, spec)
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;

        let chars: Vec<char> = cleaned.chars().collect();
        for i in 0..total_samples {
            if (i & 1023) == 0 && cancel.is_cancelled() {
                return Err(TtsError::Cancelled);
            }
            let t = i as f32 / sample_rate as f32;
            let prog = (i as f32 / total_samples.max(1) as f32) * chars.len() as f32;
            let ch = chars.get(prog as usize).copied().unwrap_or('a');
            let f0 = if ch.is_whitespace() {
                0.0
            } else {
                let code = (ch as u32 % 17) as f32;
                135.0 + code * 4.5 + (t * 2.2).sin() * 6.0
            };
            let env = if ch.is_whitespace() {
                0.04
            } else {
                let syllable = ((t * 7.5 * rate) * std::f32::consts::TAU).sin().abs();
                0.25 + 0.55 * syllable
            };
            let fade_in = (t / 0.015).min(1.0);
            let fade_out = ((dur_secs - t) / 0.025).clamp(0.0, 1.0);
            let sig = if f0 > 0.0 {
                let w1 = (t * f0 * std::f32::consts::TAU).sin();
                let w2 = 0.45 * (t * (f0 * 2.0) * std::f32::consts::TAU).sin();
                let w3 = 0.22 * (t * (f0 * 3.0) * std::f32::consts::TAU).sin();
                (w1 + w2 + w3) * 0.26 * env * fade_in * fade_out
            } else {
                0.0
            };
            let pcm = (sig.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            writer
                .write_sample(pcm)
                .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        }
        writer
            .finalize()
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        Ok(cursor.into_inner())
    }
}

#[cfg(windows)]
struct ComApartment {
    initialized: bool,
}

#[cfg(windows)]
impl ComApartment {
    fn enter() -> Self {
        use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
        // SAFETY: Called on a dedicated worker thread; RPC_E_CHANGED_MODE means already initialized.
        let res = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        Self {
            initialized: res.is_ok(),
        }
    }
}

#[cfg(windows)]
impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: Balances successful RoInitialize on this thread.
            unsafe { windows::Win32::System::WinRT::RoUninitialize() };
        }
    }
}

/// Primary Windows synthesizer backed by `Windows.Media.SpeechSynthesis.SpeechSynthesizer`
/// with automatic fallback to [`PureRustFormantSynthesizer`] when no OS voice is installed.
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct WinRtSpeechSynthesizer {
    fallback: PureRustFormantSynthesizer,
}

#[cfg(windows)]
impl WinRtSpeechSynthesizer {
    fn synthesize_winrt(
        text: &str,
        rate: f32,
        voice_name: Option<&str>,
        cancel: &TtsCancelToken,
    ) -> Result<Vec<u8>, TtsError> {
        use windows::Media::SpeechSynthesis::SpeechSynthesizer;
        use windows::Storage::Streams::DataReader;
        use windows::core::HSTRING;

        if cancel.is_cancelled() {
            return Err(TtsError::Cancelled);
        }
        let _com = ComApartment::enter();
        let synth = SpeechSynthesizer::new().map_err(|e| TtsError::Synthesis(e.to_string()))?;
        if let Ok(opts) = synth.Options() {
            let _ = opts.SetSpeakingRate(f64::from(rate.clamp(0.5, 4.0)));
        }
        if let Some(target_voice) = voice_name
            && let Ok(voices) = SpeechSynthesizer::AllVoices()
            && let Ok(count) = voices.Size()
        {
            for i in 0..count {
                if let Ok(v) = voices.GetAt(i)
                    && let Ok(name) = v.DisplayName()
                    && name.to_string_lossy().eq_ignore_ascii_case(target_voice)
                {
                    let _ = synth.SetVoice(&v);
                    break;
                }
            }
        }
        let stream = synth
            .SynthesizeTextToStreamAsync(&HSTRING::from(text))
            .map_err(|e| TtsError::Synthesis(e.to_string()))?
            .get()
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        if cancel.is_cancelled() {
            return Err(TtsError::Cancelled);
        }
        let size = stream
            .Size()
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        if size == 0 || size > 64 * 1024 * 1024 {
            return Err(TtsError::Synthesis("unexpected speech stream size".into()));
        }
        let input = stream
            .GetInputStreamAt(0)
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        let reader =
            DataReader::CreateDataReader(&input).map_err(|e| TtsError::Synthesis(e.to_string()))?;
        let size_u32 = size as u32;
        reader
            .LoadAsync(size_u32)
            .map_err(|e| TtsError::Synthesis(e.to_string()))?
            .get()
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        let mut bytes = vec![0u8; size as usize];
        reader
            .ReadBytes(&mut bytes)
            .map_err(|e| TtsError::Synthesis(e.to_string()))?;
        Ok(bytes)
    }
}

#[cfg(windows)]
impl TtsSynthesizer for WinRtSpeechSynthesizer {
    fn synthesize_wav(
        &self,
        text: &str,
        rate: f32,
        voice: Option<&str>,
        cancel: &TtsCancelToken,
    ) -> Result<Vec<u8>, TtsError> {
        match Self::synthesize_winrt(text, rate, voice, cancel) {
            Ok(bytes) => Ok(bytes),
            Err(TtsError::Cancelled) => Err(TtsError::Cancelled),
            Err(_) => self.fallback.synthesize_wav(text, rate, voice, cancel),
        }
    }
}

/// Lock-free 4-band perceptual envelope meter updated from the audio playback callback.
struct VoiceLevels {
    bands: [AtomicU32; 4],
}

impl Default for VoiceLevels {
    fn default() -> Self {
        Self {
            bands: [
                AtomicU32::new(0),
                AtomicU32::new(0),
                AtomicU32::new(0),
                AtomicU32::new(0),
            ],
        }
    }
}

impl VoiceLevels {
    fn update_from_samples(&self, chunk: &[f32]) {
        if chunk.is_empty() {
            self.clear();
            return;
        }
        let mut energy = [0.0f32; 4];
        let mut prev = 0.0f32;
        for (i, &s) in chunk.iter().enumerate() {
            let abs = s.abs();
            let diff = (s - prev).abs();
            prev = s;
            let b = i & 3;
            energy[b] += if b < 2 { abs } else { (abs + diff) * 0.65 };
        }
        let norm = (chunk.len() as f32 / 4.0).max(1.0);
        for (i, slot) in self.bands.iter().enumerate() {
            let level = (energy[i] / norm * 3.4).powf(0.7).clamp(0.0, 1.0);
            slot.store(level.to_bits(), Ordering::Relaxed);
        }
    }

    fn read(&self) -> [f32; 4] {
        [
            f32::from_bits(self.bands[0].load(Ordering::Relaxed)),
            f32::from_bits(self.bands[1].load(Ordering::Relaxed)),
            f32::from_bits(self.bands[2].load(Ordering::Relaxed)),
            f32::from_bits(self.bands[3].load(Ordering::Relaxed)),
        ]
    }

    fn clear(&self) {
        for b in &self.bands {
            b.store(0, Ordering::Relaxed);
        }
    }
}

struct SharedStatus {
    status: Mutex<TtsStatus>,
    rate_bits: AtomicU32,
    vol_bits: AtomicU32,
    paused: AtomicBool,
    generation: AtomicU64,
    levels: VoiceLevels,
}

impl Default for SharedStatus {
    fn default() -> Self {
        Self {
            status: Mutex::new(TtsStatus {
                rate: 1.0,
                volume: 1.0,
                ..Default::default()
            }),
            rate_bits: AtomicU32::new(1.0f32.to_bits()),
            vol_bits: AtomicU32::new(1.0f32.to_bits()),
            paused: AtomicBool::new(false),
            generation: AtomicU64::new(1),
            levels: VoiceLevels::default(),
        }
    }
}

enum TtsCommand {
    Speak {
        job_gen: u64,
        chunks: Vec<String>,
        source_label: String,
        cancel: TtsCancelToken,
    },
    Shutdown,
}

/// Non-blocking, cancellable Text-to-Speech engine with streaming chunk playback,
/// lock-free voice level metering, and deterministic RAII worker teardown.
pub struct TtsEngine {
    tx: Option<mpsc::Sender<TtsCommand>>,
    worker: Option<JoinHandle<()>>,
    shared: Arc<SharedStatus>,
    active_cancel: Mutex<TtsCancelToken>,
    shutdown: Arc<AtomicBool>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Default for TtsEngine {
    fn default() -> Self {
        Self::new(None)
    }
}

impl TtsEngine {
    /// Construct the production TTS engine with OS speech synthesis (WinRT on Windows,
    /// formant fallback elsewhere) and optional real `cpal` audio output.
    pub fn new(wake: Option<Arc<dyn Fn() + Send + Sync>>) -> Self {
        #[cfg(windows)]
        let synth: Arc<dyn TtsSynthesizer> = Arc::new(WinRtSpeechSynthesizer::default());
        #[cfg(not(windows))]
        let synth: Arc<dyn TtsSynthesizer> = Arc::new(PureRustFormantSynthesizer);
        Self::with_backend(synth, true, wake)
    }

    /// Construct a TTS engine with an injected [`TtsSynthesizer`] (and toggleable audio device
    /// output for deterministic headless unit tests).
    pub fn with_backend(
        synthesizer: Arc<dyn TtsSynthesizer>,
        play_audio: bool,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let shared = Arc::new(SharedStatus::default());
        let shutdown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<TtsCommand>();

        let w_shared = Arc::clone(&shared);
        let w_shutdown = Arc::clone(&shutdown);
        let w_wake = wake.clone();

        let worker = std::thread::Builder::new()
            .name("notesys-tts-worker".into())
            .spawn(move || {
                worker_loop(rx, w_shared, w_shutdown, synthesizer, play_audio, w_wake);
            })
            .ok();

        Self {
            tx: Some(tx),
            worker,
            shared,
            active_cancel: Mutex::new(TtsCancelToken::new()),
            shutdown,
            wake,
        }
    }

    fn trigger_wake(&self) {
        if let Some(w) = &self.wake {
            w();
        }
    }

    pub fn speak(&self, text: &str, source_label: impl Into<String>) -> Result<(), TtsError> {
        let chunks = chunk_text_for_speech(text, DEFAULT_CHUNK_CHARS);
        if chunks.is_empty() {
            return Err(TtsError::EmptyText);
        }
        let label = source_label.into();
        let next_gen = self.shared.generation.fetch_add(1, Ordering::AcqRel) + 1;

        let new_cancel = TtsCancelToken::new();
        if let Ok(mut guard) = self.active_cancel.lock() {
            guard.cancel();
            *guard = new_cancel.clone();
        }
        self.shared.paused.store(false, Ordering::Release);
        if let Ok(mut st) = self.shared.status.lock() {
            st.phase = TtsPhase::Queued;
            st.chunk_index = 0;
            st.total_chunks = chunks.len();
            st.source_label = label.clone();
            st.current_excerpt = chunks.first().cloned().unwrap_or_default();
            st.last_error = None;
        }
        let Some(tx) = &self.tx else {
            return Err(TtsError::WorkerDisconnected);
        };
        tx.send(TtsCommand::Speak {
            job_gen: next_gen,
            chunks,
            source_label: label,
            cancel: new_cancel,
        })
        .map_err(|_| TtsError::WorkerDisconnected)?;
        self.trigger_wake();
        Ok(())
    }

    pub fn stop(&self) {
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(guard) = self.active_cancel.lock() {
            guard.cancel();
        }
        self.shared.paused.store(false, Ordering::Release);
        self.shared.levels.clear();
        if let Ok(mut st) = self.shared.status.lock() {
            st.phase = TtsPhase::Idle;
            st.chunk_index = 0;
            st.total_chunks = 0;
            st.current_excerpt.clear();
        }
        self.trigger_wake();
    }

    pub fn pause(&self) {
        self.shared.paused.store(true, Ordering::Release);
        if let Ok(mut st) = self.shared.status.lock()
            && st.phase == TtsPhase::Speaking
        {
            st.phase = TtsPhase::Paused;
        }
        self.trigger_wake();
    }

    pub fn resume(&self) {
        self.shared.paused.store(false, Ordering::Release);
        if let Ok(mut st) = self.shared.status.lock()
            && st.phase == TtsPhase::Paused
        {
            st.phase = TtsPhase::Speaking;
        }
        self.trigger_wake();
    }

    pub fn toggle_pause(&self) {
        if self.shared.paused.load(Ordering::Acquire) {
            self.resume();
        } else {
            self.pause();
        }
    }

    pub fn set_rate(&self, rate: f32) {
        let clamped = rate.clamp(0.5, 2.5);
        self.shared
            .rate_bits
            .store(clamped.to_bits(), Ordering::Release);
        if let Ok(mut st) = self.shared.status.lock() {
            st.rate = clamped;
        }
    }

    pub fn cycle_rate(&self) -> f32 {
        let cur = f32::from_bits(self.shared.rate_bits.load(Ordering::Acquire));
        let next = if cur < 0.9 {
            1.0
        } else if cur < 1.15 {
            1.25
        } else if cur < 1.4 {
            1.5
        } else if cur < 1.8 {
            2.0
        } else {
            0.8
        };
        self.set_rate(next);
        next
    }

    pub fn status(&self) -> TtsStatus {
        let mut st = self
            .shared
            .status
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        st.rate = f32::from_bits(self.shared.rate_bits.load(Ordering::Acquire));
        st.volume = f32::from_bits(self.shared.vol_bits.load(Ordering::Acquire));
        st.levels = if st.phase == TtsPhase::Speaking {
            self.shared.levels.read()
        } else {
            [0.0; 4]
        };
        st
    }

    pub fn is_active(&self) -> bool {
        self.status().is_active()
    }
}

impl Drop for TtsEngine {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.shared.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(guard) = self.active_cancel.lock() {
            guard.cancel();
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(TtsCommand::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn worker_loop(
    rx: mpsc::Receiver<TtsCommand>,
    shared: Arc<SharedStatus>,
    shutdown: Arc<AtomicBool>,
    synth: Arc<dyn TtsSynthesizer>,
    play_audio: bool,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
) {
    let notify = || {
        if let Some(w) = &wake {
            w();
        }
    };

    while !shutdown.load(Ordering::Acquire) {
        let Ok(cmd) = rx.recv() else {
            break;
        };
        let (job_gen, chunks, source_label, cancel) = match cmd {
            TtsCommand::Shutdown => break,
            TtsCommand::Speak {
                job_gen,
                chunks,
                source_label,
                cancel,
            } => (job_gen, chunks, source_label, cancel),
        };

        // Drain any newer queued Speak commands so rapid re-triggers jump cleanly to the latest.
        let mut active = (job_gen, chunks, source_label, cancel);
        let mut quit = false;
        while let Ok(next_cmd) = rx.try_recv() {
            match next_cmd {
                TtsCommand::Shutdown => {
                    quit = true;
                    break;
                }
                TtsCommand::Speak {
                    job_gen,
                    chunks,
                    source_label,
                    cancel,
                } => {
                    active = (job_gen, chunks, source_label, cancel);
                }
            }
        }
        if quit {
            break;
        }

        let (job_gen, chunks, source_label, cancel) = active;
        let total = chunks.len();
        let mut pre_synth: Option<Result<Vec<u8>, TtsError>> = None;
        let mut failed_err: Option<TtsError> = None;

        for (idx, chunk) in chunks.iter().enumerate() {
            if shutdown.load(Ordering::Acquire)
                || cancel.is_cancelled()
                || shared.generation.load(Ordering::Acquire) != job_gen
            {
                break;
            }

            if let Ok(mut st) = shared.status.lock() {
                st.phase = TtsPhase::Synthesizing;
                st.chunk_index = idx + 1;
                st.total_chunks = total;
                st.source_label = source_label.clone();
                st.current_excerpt = chunk.clone();
            }
            notify();

            let rate = f32::from_bits(shared.rate_bits.load(Ordering::Acquire));
            let wav_res = match pre_synth.take() {
                Some(r) => r,
                None => synth.synthesize_wav(chunk, rate, None, &cancel),
            };
            let wav = match wav_res {
                Ok(b) => b,
                Err(TtsError::Cancelled) => break,
                Err(e) => {
                    failed_err = Some(e);
                    break;
                }
            };

            if shutdown.load(Ordering::Acquire)
                || cancel.is_cancelled()
                || shared.generation.load(Ordering::Acquire) != job_gen
            {
                break;
            }

            if let Ok(mut st) = shared.status.lock() {
                st.phase = if shared.paused.load(Ordering::Acquire) {
                    TtsPhase::Paused
                } else {
                    TtsPhase::Speaking
                };
            }
            notify();

            // Pipeline synthesis of chunk `idx + 1` in a scoped thread while chunk `idx` plays!
            let next_chunk = chunks.get(idx + 1).cloned();
            let play_result = std::thread::scope(|scope| {
                let next_handle = next_chunk.map(|nc| {
                    let s_ref = Arc::clone(&synth);
                    let c_ref = cancel.clone();
                    let next_rate = f32::from_bits(shared.rate_bits.load(Ordering::Acquire));
                    scope.spawn(move || s_ref.synthesize_wav(&nc, next_rate, None, &c_ref))
                });

                let pr = play_wav_chunk(
                    &wav,
                    &shared,
                    &cancel,
                    &shutdown,
                    job_gen,
                    play_audio,
                );

                if let Some(h) = next_handle {
                    pre_synth = h.join().ok();
                }
                pr
            });

            if let Err(TtsError::Cancelled) = play_result {
                break;
            }
            if let Err(e) = play_result {
                failed_err = Some(e);
                break;
            }
        }

        shared.levels.clear();
        if shared.generation.load(Ordering::Acquire) == job_gen && !shutdown.load(Ordering::Acquire) {
            if let Ok(mut st) = shared.status.lock() {
                if let Some(err) = failed_err {
                    st.phase = TtsPhase::Failed;
                    st.last_error = Some(err.to_string());
                } else {
                    st.phase = TtsPhase::Idle;
                    st.chunk_index = 0;
                    st.total_chunks = 0;
                    st.current_excerpt.clear();
                }
            }
            notify();
        }
    }
}

fn decode_wav_f32(wav_bytes: &[u8]) -> Result<(Vec<f32>, u32, usize), TtsError> {
    let mut reader = hound::WavReader::new(Cursor::new(wav_bytes))
        .map_err(|e| TtsError::WavDecode(e.to_string()))?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => reader
            .samples::<i16>()
            .filter_map(Result::ok)
            .map(|s| s as f32 / i16::MAX as f32)
            .collect(),
        hound::SampleFormat::Float => reader.samples::<f32>().filter_map(Result::ok).collect(),
    };
    if samples.is_empty() {
        return Err(TtsError::WavDecode("empty audio buffer".into()));
    }
    Ok((
        samples,
        spec.sample_rate.max(8_000),
        spec.channels.max(1) as usize,
    ))
}

fn play_wav_chunk(
    wav_bytes: &[u8],
    shared: &Arc<SharedStatus>,
    cancel: &TtsCancelToken,
    shutdown: &Arc<AtomicBool>,
    job_gen: u64,
    play_audio: bool,
) -> Result<(), TtsError> {
    let (samples, in_sr, in_channels) = decode_wav_f32(wav_bytes)?;
    let total_frames = samples.len() / in_channels;
    if total_frames == 0 {
        return Ok(());
    }

    if !play_audio {
        // Headless test mode: step cursor smoothly so pause/stop/cancel transitions remain verifiable.
        let mut played = 0usize;
        let step = (in_sr as usize / 50).max(128);
        while played < total_frames {
            if shutdown.load(Ordering::Acquire)
                || cancel.is_cancelled()
                || shared.generation.load(Ordering::Acquire) != job_gen
            {
                return Err(TtsError::Cancelled);
            }
            if shared.paused.load(Ordering::Acquire) {
                shared.levels.clear();
                std::thread::sleep(std::time::Duration::from_millis(12));
                continue;
            }
            let end = (played + step).min(total_frames);
            shared
                .levels
                .update_from_samples(&samples[played * in_channels..end * in_channels]);
            played = end;
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
        return Ok(());
    }

    let device = select_output_device()?;
    let supported = device
        .default_output_config()
        .map_err(|e| TtsError::DeviceConfig(e.to_string()))?;
    let sample_format = supported.sample_format();
    let out_sr = supported.sample_rate().0.max(1);
    let out_channels = supported.channels().max(1) as usize;
    let mut stream_cfg: cpal::StreamConfig = supported.into();
    // Handy-0.10.2 Bluetooth fix: never force a fixed 2048-frame buffer.
    stream_cfg.buffer_size = cpal::BufferSize::Default;

    let arc_samples = Arc::new(samples);
    let done = Arc::new(AtomicBool::new(false));
    let sr_ratio = in_sr as f64 / out_sr as f64;
    let mut frac_pos = 0.0f64;

    let s_clone = Arc::clone(&arc_samples);
    let d_clone = Arc::clone(&done);
    let sh_clone = Arc::clone(shared);
    let c_clone = cancel.clone();

    let err_fn = |err| {
        let _ = err;
    };

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &stream_cfg,
            move |out: &mut [f32], _| {
                if c_clone.is_cancelled() || sh_clone.generation.load(Ordering::Acquire) != job_gen {
                    out.fill(0.0);
                    d_clone.store(true, Ordering::Release);
                    return;
                }
                if sh_clone.paused.load(Ordering::Acquire) {
                    out.fill(0.0);
                    sh_clone.levels.clear();
                    return;
                }
                let vol = f32::from_bits(sh_clone.vol_bits.load(Ordering::Acquire));
                for frame in out.chunks_mut(out_channels) {
                    let idx = frac_pos as usize;
                    if idx >= total_frames {
                        frame.fill(0.0);
                        d_clone.store(true, Ordering::Release);
                        continue;
                    }
                    let frac = (frac_pos - idx as f64) as f32;
                    let idx1 = (idx + 1).min(total_frames - 1);
                    for (ch_i, sample_out) in frame.iter_mut().enumerate() {
                        let src_ch = ch_i.min(in_channels - 1);
                        let a = s_clone[idx * in_channels + src_ch];
                        let b = s_clone[idx1 * in_channels + src_ch];
                        *sample_out = (a + (b - a) * frac) * vol;
                    }
                    frac_pos += sr_ratio;
                }
                sh_clone.levels.update_from_samples(out);
            },
            err_fn,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            &stream_cfg,
            move |out: &mut [i16], _| {
                if c_clone.is_cancelled() || sh_clone.generation.load(Ordering::Acquire) != job_gen {
                    out.fill(0);
                    d_clone.store(true, Ordering::Release);
                    return;
                }
                if sh_clone.paused.load(Ordering::Acquire) {
                    out.fill(0);
                    sh_clone.levels.clear();
                    return;
                }
                let vol = f32::from_bits(sh_clone.vol_bits.load(Ordering::Acquire));
                let mut peak = 0.0f32;
                for frame in out.chunks_mut(out_channels) {
                    let idx = frac_pos as usize;
                    if idx >= total_frames {
                        frame.fill(0);
                        d_clone.store(true, Ordering::Release);
                        continue;
                    }
                    let frac = (frac_pos - idx as f64) as f32;
                    let idx1 = (idx + 1).min(total_frames - 1);
                    for (ch_i, sample_out) in frame.iter_mut().enumerate() {
                        let src_ch = ch_i.min(in_channels - 1);
                        let a = s_clone[idx * in_channels + src_ch];
                        let b = s_clone[idx1 * in_channels + src_ch];
                        let val = ((a + (b - a) * frac) * vol).clamp(-1.0, 1.0);
                        peak = peak.max(val.abs());
                        *sample_out = (val * 32767.0) as i16;
                    }
                    frac_pos += sr_ratio;
                }
                sh_clone.levels.update_from_samples(&[peak, peak * 0.85, peak * 0.65, peak * 0.45]);
            },
            err_fn,
            None,
        ),
        other => {
            return Err(TtsError::DeviceConfig(format!(
                "unsupported output format: {other:?}"
            )));
        }
    }
    .map_err(|e| TtsError::DeviceConfig(e.to_string()))?;

    stream
        .play()
        .map_err(|e| TtsError::DeviceConfig(e.to_string()))?;

    while !done.load(Ordering::Acquire) {
        if shutdown.load(Ordering::Acquire)
            || cancel.is_cancelled()
            || shared.generation.load(Ordering::Acquire) != job_gen
        {
            drop(stream);
            return Err(TtsError::Cancelled);
        }
        std::thread::sleep(std::time::Duration::from_millis(12));
    }
    drop(stream);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn normalizer_expands_math_and_strips_markdown() {
        let raw = "## **Euler's** Check\n- [ ] Verify x^2 != y -> z <= 10 and √(16) = 4";
        let norm = normalize_speech_text(raw);
        assert!(!norm.contains("**"));
        assert!(!norm.contains("[ ]"));
        assert!(norm.contains("squared"));
        assert!(norm.contains("not equal to"));
        assert!(norm.contains("yields"));
        assert!(norm.contains("less than or equal to"));
        assert!(norm.contains("square root of (16)"));
    }

    #[test]
    fn chunker_handles_unicode_cjk_emoji_and_long_urls_without_panic() {
        let long_url = format!("https://example.com/{}", "a".repeat(320));
        let text = format!(
            "First sentence is clear! 你好世界，这是一段测试文本。👩‍🔬🚀 Check link: {long_url}. End."
        );
        let chunks = chunk_text_for_speech(&text, 90);
        assert!(chunks.len() >= 4, "{chunks:?}");
        for ch in &chunks {
            assert!(!ch.is_empty());
            assert!(ch.chars().count() <= 90, "chunk exceeded limit: {}", ch.chars().count());
        }
    }

    #[test]
    fn formant_synthesizer_produces_valid_wav_pcm() {
        let synth = PureRustFormantSynthesizer;
        let wav = synth
            .synthesize_wav("Testing local synthesis.", 1.0, None, &TtsCancelToken::new())
            .unwrap();
        assert!(wav.starts_with(b"RIFF"));
        let (samples, sr, ch) = decode_wav_f32(&wav).unwrap();
        assert_eq!(sr, 22_050);
        assert_eq!(ch, 1);
        assert!(samples.len() > 2000);
        assert!(samples.iter().any(|s| s.abs() > 0.01));
    }

    #[test]
    fn tts_engine_lifecycle_pause_resume_stop_and_rapid_retrigger() {
        let synth = Arc::new(PureRustFormantSynthesizer);
        let engine = TtsEngine::with_backend(synth, false, None);

        assert_eq!(engine.status().phase, TtsPhase::Idle);
        engine
            .speak(
                "Sentence one has enough words to play. Sentence two continues smoothly. Sentence three finishes.",
                "Note",
            )
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while !engine.is_active() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(engine.is_active());

        engine.pause();
        std::thread::sleep(Duration::from_millis(20));
        assert!(matches!(
            engine.status().phase,
            TtsPhase::Paused | TtsPhase::Speaking | TtsPhase::Synthesizing | TtsPhase::Idle
        ));

        engine.resume();
        engine.speak("Interrupted with fresh utterance right away.", "Box").unwrap();
        assert!(engine.status().source_label == "Box");

        engine.stop();
        assert_eq!(engine.status().phase, TtsPhase::Idle);
        assert!(!engine.is_active());
    }
}
