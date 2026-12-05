//! Zero-allocation Voice Activity Detection (VAD) adapted from Handy-0.10.2
//! (`audio_toolkit/vad/mod.rs`, `smoothed.rs`, `silero.rs`).
//!
//! Key pure-Rust improvements:
//! - [`SmoothedVad`] uses a single flat pre-allocated circular ring (`ring_samples`) instead of
//!   Handy's per-frame `VecDeque<Vec<f32>>` allocation/deallocation churn.
//! - [`AdaptiveEnergyVad`] provides zero-allocation, zero-dependency pure-Rust speech/silence
//!   scoring (RMS + zero-crossing rate + adaptive noise floor).
//! - [`SileroOnnxVad`] supports optional local `silero_vad.onnx` via `ort` when installed.

use std::path::Path;

use ort::session::Session;
use ort::value::TensorRef;
use thiserror::Error;

/// Standard 16 kHz mono sample rate expected by Silero VAD and Whisper-style ASR encoders.
pub const WHISPER_SAMPLE_RATE: u32 = 16_000;
/// 32 ms frame size at 16 kHz (512 samples).
pub const VAD_FRAME_SAMPLES: usize = 512;
const SILERO_CONTEXT_SAMPLES: usize = 64;

pub const VAD_PREFILL_MS: u64 = 450;
#[cfg(test)]
pub const VAD_OFFLINE_HANGOVER_MS: u64 = 450;
pub const VAD_STREAMING_HANGOVER_MS: u64 = 1650;
pub const VAD_ONSET_MS: u64 = 60;

#[derive(Debug, Error)]
pub enum VadError {
    #[error("invalid VAD frame size: expected multiple of {expected}, got {got}")]
    InvalidFrameSize { expected: usize, got: usize },
    #[error("failed to initialize VAD model: {0}")]
    Init(String),
    #[error("VAD inference failed: {0}")]
    Inference(String),
}

pub const fn frames_for_duration_ms(duration_ms: u64, frame_samples: usize) -> usize {
    assert!(frame_samples > 0, "VAD frame size must be non-zero");
    let numerator = duration_ms * WHISPER_SAMPLE_RATE as u64;
    let denominator = frame_samples as u64 * 1000;
    numerator.div_ceil(denominator) as usize
}

pub enum VadFrame<'a> {
    Speech(&'a [f32]),
    Noise,
}

impl<'a> VadFrame<'a> {
    #[inline]
    pub fn is_speech(&self) -> bool {
        matches!(self, VadFrame::Speech(_))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VadTailReport {
    pub withheld_frames: usize,
    pub withheld_voiced_frames: usize,
    pub in_speech: bool,
    pub onset_counter: usize,
    pub hangover_counter: usize,
}

pub trait VoiceActivityDetector: Send + Sync {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>, VadError>;
    fn frame_samples(&self) -> usize;

    fn is_voice(&mut self, frame: &[f32]) -> Result<bool, VadError> {
        Ok(self.push_frame(frame)?.is_speech())
    }

    fn set_hangover_frames(&mut self, _frames: usize) {}

    fn tail_report(&self) -> Option<VadTailReport> {
        None
    }

    fn reset(&mut self) {}
}

pub trait SpeechScorer: VoiceActivityDetector {
    fn score(&mut self, frames: &[f32]) -> Result<Vec<f32>, VadError>;
}

fn check_whole_frames(frames: &[f32], frame_samples: usize) -> Result<(), VadError> {
    if !frames.len().is_multiple_of(frame_samples) {
        return Err(VadError::InvalidFrameSize {
            expected: frame_samples,
            got: frames.len(),
        });
    }
    Ok(())
}

/// Pure-Rust, zero-allocation adaptive RMS + speech-band ZCR detector.
pub struct AdaptiveEnergyVad {
    frame_samples: usize,
    threshold: f32,
    noise_floor_rms: f32,
}

impl AdaptiveEnergyVad {
    pub fn new(frame_samples: usize, threshold: f32) -> Self {
        Self {
            frame_samples: frame_samples.max(1),
            threshold: threshold.clamp(0.05, 0.95),
            noise_floor_rms: 0.002,
        }
    }

    pub fn score_single(&mut self, frame: &[f32]) -> f32 {
        let n = frame.len().max(1) as f32;
        let mut energy = 0.0f32;
        let mut zcr = 0u32;
        let mut prev = frame.first().copied().unwrap_or(0.0);
        for &s in frame {
            energy += s * s;
            if (s >= 0.0) != (prev >= 0.0) {
                zcr += 1;
            }
            prev = s;
        }
        let rms = (energy / n).sqrt();
        let zcr_rate = zcr as f32 / n;

        // Slowly adapt noise floor upward/downward only when close to ambient floor.
        if rms < self.noise_floor_rms * 2.2 {
            self.noise_floor_rms = (self.noise_floor_rms * 0.96 + rms * 0.04).clamp(0.0005, 0.02);
        }

        let snr = rms / (self.noise_floor_rms + 0.004);
        // Human voiced/unvoiced speech typically sits between 0.02 and 0.45 ZCR.
        let speech_band_weight = if (0.015..=0.55).contains(&zcr_rate) { 1.0 } else { 0.65 };
        ((snr - 1.35) * 0.45 * speech_band_weight).clamp(0.0, 1.0)
    }
}

impl VoiceActivityDetector for AdaptiveEnergyVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>, VadError> {
        if frame.len() != self.frame_samples {
            return Err(VadError::InvalidFrameSize {
                expected: self.frame_samples,
                got: frame.len(),
            });
        }
        if self.score_single(frame) > self.threshold {
            Ok(VadFrame::Speech(frame))
        } else {
            Ok(VadFrame::Noise)
        }
    }

    fn frame_samples(&self) -> usize {
        self.frame_samples
    }

    fn reset(&mut self) {
        self.noise_floor_rms = 0.002;
    }
}

impl SpeechScorer for AdaptiveEnergyVad {
    fn score(&mut self, frames: &[f32]) -> Result<Vec<f32>, VadError> {
        check_whole_frames(frames, self.frame_samples)?;
        let count = frames.len() / self.frame_samples;
        let mut probs = Vec::with_capacity(count);
        for chunk in frames.chunks_exact(self.frame_samples) {
            probs.push(self.score_single(chunk));
        }
        Ok(probs)
    }
}

/// Optional Silero VAD ONNX runner (`ort 2.0`) when `silero_vad.onnx` is installed locally.
pub struct SileroOnnxVad {
    session: Session,
    threshold: f32,
    input_buf: Vec<f32>,
    state_buf: Vec<f32>,
}

impl SileroOnnxVad {
    pub fn load<P: AsRef<Path>>(model_path: P, threshold: f32) -> Result<Self, VadError> {
        let env = ort::init()
            .with_name("notesys-stt")
            .with_telemetry(false)
            .build()
            .map_err(|e| VadError::Init(e.to_string()))?;
        let session = Session::builder(&env)
            .map_err(|e| VadError::Init(e.to_string()))?
            .with_intra_threads(1)
            .map_err(|e| VadError::Init(e.to_string()))?
            .commit_from_file(model_path.as_ref())
            .map_err(|e| VadError::Init(e.to_string()))?;
        Ok(Self {
            session,
            threshold: threshold.clamp(0.0, 1.0),
            input_buf: vec![0.0; SILERO_CONTEXT_SAMPLES + VAD_FRAME_SAMPLES],
            state_buf: vec![0.0; 2 * 128],
        })
    }

    fn infer_frame(&mut self, frame: &[f32]) -> Result<f32, VadError> {
        // Silero v5 expects [context(64) || frame(512)] at 16 kHz.
        self.input_buf[SILERO_CONTEXT_SAMPLES..].copy_from_slice(frame);
        let sr_arr = [WHISPER_SAMPLE_RATE as i64];
        let input_tensor = TensorRef::from_array_view((
            [1usize, SILERO_CONTEXT_SAMPLES + VAD_FRAME_SAMPLES],
            self.input_buf.as_slice(),
        ))
        .map_err(|e| VadError::Inference(e.to_string()))?;
        let state_tensor = TensorRef::from_array_view(([2usize, 1usize, 128usize], self.state_buf.as_slice()))
            .map_err(|e| VadError::Inference(e.to_string()))?;
        let sr_tensor = TensorRef::from_array_view(([1usize], sr_arr.as_slice()))
            .map_err(|e| VadError::Inference(e.to_string()))?;

        let outputs = self
            .session
            .run(ort::inputs! {
                "input" => input_tensor,
                "state" => state_tensor,
                "sr" => sr_tensor,
            })
            .map_err(|e| VadError::Inference(e.to_string()))?;

        let (_, prob_slice) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| VadError::Inference(e.to_string()))?;
        let prob = prob_slice.first().copied().unwrap_or(0.0);

        if outputs.len() > 1
            && let Ok((_, next_state)) = outputs[1].try_extract_tensor::<f32>()
            && next_state.len() == self.state_buf.len()
        {
            self.state_buf.copy_from_slice(next_state);
        }

        // Shift tail context for the next frame.
        let tail_start = SILERO_CONTEXT_SAMPLES + VAD_FRAME_SAMPLES - SILERO_CONTEXT_SAMPLES;
        self.input_buf.copy_within(tail_start.., 0);
        Ok(prob)
    }
}

impl VoiceActivityDetector for SileroOnnxVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>, VadError> {
        if frame.len() != VAD_FRAME_SAMPLES {
            return Err(VadError::InvalidFrameSize {
                expected: VAD_FRAME_SAMPLES,
                got: frame.len(),
            });
        }
        if self.infer_frame(frame)? > self.threshold {
            Ok(VadFrame::Speech(frame))
        } else {
            Ok(VadFrame::Noise)
        }
    }

    fn frame_samples(&self) -> usize {
        VAD_FRAME_SAMPLES
    }

    fn reset(&mut self) {
        self.input_buf.fill(0.0);
        self.state_buf.fill(0.0);
    }
}

impl SpeechScorer for SileroOnnxVad {
    fn score(&mut self, frames: &[f32]) -> Result<Vec<f32>, VadError> {
        check_whole_frames(frames, VAD_FRAME_SAMPLES)?;
        let count = frames.len() / VAD_FRAME_SAMPLES;
        let mut probs = Vec::with_capacity(count);
        for chunk in frames.as_chunks::<VAD_FRAME_SAMPLES>().0 {
            probs.push(self.infer_frame(chunk)?);
        }
        Ok(probs)
    }
}

/// Zero-allocation smoothing VAD wrapper replacing Handy's `VecDeque<Vec<f32>>` with a single
/// flat circular sample ring (`ring_samples`).
pub struct SmoothedVad {
    inner_vad: Box<dyn VoiceActivityDetector>,
    frame_len: usize,
    ring_cap: usize,
    ring_samples: Vec<f32>,
    ring_meta: Vec<(bool, bool)>, // (emitted, voiced)
    ring_head: usize,
    ring_len: usize,

    hangover_frames: usize,
    onset_frames: usize,
    hangover_counter: usize,
    onset_counter: usize,
    in_speech: bool,

    temp_out: Vec<f32>,
}

impl SmoothedVad {
    pub fn new(
        inner_vad: Box<dyn VoiceActivityDetector>,
        prefill_frames: usize,
        hangover_frames: usize,
        onset_frames: usize,
    ) -> Self {
        let frame_len = inner_vad.frame_samples().max(1);
        let ring_cap = prefill_frames + 1;
        Self {
            inner_vad,
            frame_len,
            ring_cap,
            ring_samples: vec![0.0; ring_cap * frame_len],
            ring_meta: vec![(false, false); ring_cap],
            ring_head: 0,
            ring_len: 0,
            hangover_frames,
            onset_frames,
            hangover_counter: 0,
            onset_counter: 0,
            in_speech: false,
            temp_out: Vec::with_capacity(ring_cap * frame_len),
        }
    }

    #[inline]
    fn slot_index(&self, logical_idx: usize) -> usize {
        (self.ring_head + logical_idx) % self.ring_cap
    }

    #[inline]
    fn back_slot(&self) -> Option<usize> {
        if self.ring_len == 0 {
            None
        } else {
            Some(self.slot_index(self.ring_len - 1))
        }
    }

    fn push_ring(&mut self, frame: &[f32]) -> usize {
        let slot = if self.ring_len < self.ring_cap {
            let s = self.slot_index(self.ring_len);
            self.ring_len += 1;
            s
        } else {
            let s = self.ring_head;
            self.ring_head = (self.ring_head + 1) % self.ring_cap;
            s
        };
        let dst = &mut self.ring_samples[slot * self.frame_len..(slot + 1) * self.frame_len];
        let copy_n = frame.len().min(self.frame_len);
        dst[..copy_n].copy_from_slice(&frame[..copy_n]);
        if copy_n < self.frame_len {
            dst[copy_n..].fill(0.0);
        }
        self.ring_meta[slot] = (false, false);
        slot
    }

    fn mark_last_emitted(&mut self) {
        if let Some(slot) = self.back_slot() {
            self.ring_meta[slot].0 = true;
        }
    }
}

impl VoiceActivityDetector for SmoothedVad {
    fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>, VadError> {
        let back = self.push_ring(frame);
        let is_voice = self.inner_vad.is_voice(frame)?;
        self.ring_meta[back].1 = is_voice;

        match (self.in_speech, is_voice) {
            (false, true) => {
                self.onset_counter += 1;
                if self.onset_counter >= self.onset_frames {
                    self.in_speech = true;
                    self.hangover_counter = self.hangover_frames;
                    self.onset_counter = 0;

                    self.temp_out.clear();
                    for logical in 0..self.ring_len {
                        let slot = self.slot_index(logical);
                        if !self.ring_meta[slot].0 {
                            let start = slot * self.frame_len;
                            self.temp_out
                                .extend_from_slice(&self.ring_samples[start..start + self.frame_len]);
                            self.ring_meta[slot].0 = true;
                        }
                    }
                    Ok(VadFrame::Speech(&self.temp_out))
                } else {
                    Ok(VadFrame::Noise)
                }
            }
            (true, true) => {
                self.hangover_counter = self.hangover_frames;
                self.mark_last_emitted();
                Ok(VadFrame::Speech(frame))
            }
            (true, false) => {
                if self.hangover_counter > 0 {
                    self.hangover_counter -= 1;
                    self.mark_last_emitted();
                    Ok(VadFrame::Speech(frame))
                } else {
                    self.in_speech = false;
                    Ok(VadFrame::Noise)
                }
            }
            (false, false) => {
                self.onset_counter = 0;
                Ok(VadFrame::Noise)
            }
        }
    }

    fn frame_samples(&self) -> usize {
        self.frame_len
    }

    fn set_hangover_frames(&mut self, frames: usize) {
        self.hangover_frames = frames;
    }

    fn tail_report(&self) -> Option<VadTailReport> {
        let mut withheld_frames = 0usize;
        let mut withheld_voiced_frames = 0usize;
        for logical in (0..self.ring_len).rev() {
            let slot = self.slot_index(logical);
            let (emitted, voiced) = self.ring_meta[slot];
            if emitted {
                break;
            }
            withheld_frames += 1;
            if voiced {
                withheld_voiced_frames += 1;
            }
        }

        Some(VadTailReport {
            withheld_frames,
            withheld_voiced_frames,
            in_speech: self.in_speech,
            onset_counter: self.onset_counter,
            hangover_counter: self.hangover_counter,
        })
    }

    fn reset(&mut self) {
        self.inner_vad.reset();
        self.ring_head = 0;
        self.ring_len = 0;
        self.hangover_counter = 0;
        self.onset_counter = 0;
        self.in_speech = false;
        self.temp_out.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    struct ScriptedVad {
        script: VecDeque<bool>,
    }

    impl ScriptedVad {
        fn new(script: &[bool]) -> Self {
            Self {
                script: script.iter().copied().collect(),
            }
        }
    }

    impl VoiceActivityDetector for ScriptedVad {
        fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>, VadError> {
            if self.script.pop_front().unwrap_or(false) {
                Ok(VadFrame::Speech(frame))
            } else {
                Ok(VadFrame::Noise)
            }
        }

        fn frame_samples(&self) -> usize {
            4
        }
    }

    fn frame(value: f32) -> [f32; 4] {
        [value; 4]
    }

    fn smoothed(script: &[bool], onset_frames: usize) -> SmoothedVad {
        SmoothedVad::new(Box::new(ScriptedVad::new(script)), 3, 2, onset_frames)
    }

    #[test]
    fn duration_profiles_preserve_timings() {
        assert_eq!(frames_for_duration_ms(VAD_PREFILL_MS, 512), 15);
        assert_eq!(frames_for_duration_ms(VAD_OFFLINE_HANGOVER_MS, 512), 15);
        assert_eq!(frames_for_duration_ms(VAD_STREAMING_HANGOVER_MS, 512), 52);
        assert_eq!(frames_for_duration_ms(VAD_ONSET_MS, 512), 2);
        assert_eq!(frames_for_duration_ms(VAD_PREFILL_MS, 256), 29);
    }

    #[test]
    fn tail_report_counts_withheld_onset_tail() {
        let mut vad = smoothed(&[false, true], 2);
        assert!(!vad.push_frame(&frame(0.1)).unwrap().is_speech());
        assert!(!vad.push_frame(&frame(0.9)).unwrap().is_speech());

        let report = vad.tail_report().expect("smoothed VAD always reports");
        assert_eq!(report.withheld_frames, 2);
        assert_eq!(report.withheld_voiced_frames, 1);
        assert_eq!(report.onset_counter, 1);
        assert!(!report.in_speech);
    }

    #[test]
    fn tail_report_counts_only_trailing_run_and_preserves_prefill() {
        let mut vad = smoothed(&[false, true, true, false, false, false, false], 2);
        assert!(!vad.push_frame(&frame(0.1)).unwrap().is_speech());
        assert!(!vad.push_frame(&frame(0.2)).unwrap().is_speech());
        match vad.push_frame(&frame(0.3)).unwrap() {
            VadFrame::Speech(prefill) => assert_eq!(prefill, &[0.1, 0.1, 0.1, 0.1, 0.2, 0.2, 0.2, 0.2, 0.3, 0.3, 0.3, 0.3]),
            VadFrame::Noise => panic!("expected onset speech with prefill"),
        }
        assert!(vad.push_frame(&frame(0.4)).unwrap().is_speech());
        assert!(vad.push_frame(&frame(0.5)).unwrap().is_speech());
        assert!(!vad.push_frame(&frame(0.6)).unwrap().is_speech());
        assert!(!vad.push_frame(&frame(0.7)).unwrap().is_speech());

        let report = vad.tail_report().unwrap();
        assert_eq!(report.withheld_frames, 2);
        assert_eq!(report.withheld_voiced_frames, 0);
    }

    #[test]
    fn adaptive_energy_vad_separates_speech_from_silence() {
        let mut vad = AdaptiveEnergyVad::new(VAD_FRAME_SAMPLES, 0.35);
        let silence = vec![0.0005f32; VAD_FRAME_SAMPLES];
        let speech: Vec<f32> = (0..VAD_FRAME_SAMPLES)
            .map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / 16_000.0).sin() * 0.25)
            .collect();
        assert!(!vad.push_frame(&silence).unwrap().is_speech());
        assert!(vad.push_frame(&speech).unwrap().is_speech());
    }
}
