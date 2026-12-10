//! Wait-free `cpal` microphone capture, pure-Rust 16 kHz resampler, and
//! Handy-adapted `CaptureSink` + `VadPolicy`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::SttError;
use super::vad::{VadFrame, VadTailReport, VoiceActivityDetector, VAD_FRAME_SAMPLES, WHISPER_SAMPLE_RATE};
use super::visualizer::{AudioVisualiser, VISUALIZER_BUCKETS, VISUALIZER_WINDOW};

const RING_CAP: usize = 65_536; // power of two (~4 s @ 16 kHz / ~1.4 s @ 44.1 kHz)
const RING_MASK: usize = RING_CAP - 1;

/// Lock-free single-producer/single-consumer ring buffer for `f32` audio samples.
pub struct FloatSpscRing {
    buf: Vec<AtomicU32>,
    write: AtomicUsize,
    read: AtomicUsize,
}

impl FloatSpscRing {
    pub fn new() -> Self {
        let mut buf = Vec::with_capacity(RING_CAP);
        for _ in 0..RING_CAP {
            buf.push(AtomicU32::new(0));
        }
        Self {
            buf,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    #[inline]
    pub fn push(&self, sample: f32) {
        let w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        if w.wrapping_sub(r) >= RING_CAP {
            return;
        }
        self.buf[w & RING_MASK].store(sample.to_bits(), Ordering::Relaxed);
        self.write.store(w.wrapping_add(1), Ordering::Release);
    }

    pub fn drain_into(&self, out: &mut Vec<f32>, max_batch: usize) -> usize {
        let mut r = self.read.load(Ordering::Relaxed);
        let w = self.write.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r).min(max_batch);
        if avail == 0 {
            return 0;
        }
        out.reserve(avail);
        for _ in 0..avail {
            let bits = self.buf[r & RING_MASK].load(Ordering::Relaxed);
            out.push(f32::from_bits(bits));
            r = r.wrapping_add(1);
        }
        self.read.store(r, Ordering::Release);
        avail
    }
}

/// Lock-free 16-band spectrum levels shared between capture thread and UI.
pub struct VisualizerLevels {
    bands: [AtomicU32; VISUALIZER_BUCKETS],
}

impl Default for VisualizerLevels {
    fn default() -> Self {
        Self {
            bands: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }
}

impl VisualizerLevels {
    pub fn store(&self, vals: &[f32; VISUALIZER_BUCKETS]) {
        for (slot, &v) in self.bands.iter().zip(vals.iter()) {
            slot.store(v.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn load(&self) -> [f32; VISUALIZER_BUCKETS] {
        std::array::from_fn(|i| f32::from_bits(self.bands[i].load(Ordering::Relaxed)))
    }

    pub fn clear(&self) {
        for slot in &self.bands {
            slot.store(0, Ordering::Relaxed);
        }
    }
}

/// Streaming pure-Rust mono downmix + linear resampler to 16 kHz.
pub struct Resampler16k {
    src_rate: u32,
    channels: usize,
    pos: f64,
    step: f64,
    mono_scratch: Vec<f32>,
}

impl Resampler16k {
    pub fn new(src_rate: u32, channels: u16) -> Self {
        let sr = src_rate.max(1);
        Self {
            src_rate: sr,
            channels: (channels as usize).max(1),
            pos: 0.0,
            step: sr as f64 / WHISPER_SAMPLE_RATE as f64,
            mono_scratch: Vec::with_capacity(4096),
        }
    }

    pub fn process(&mut self, interleaved: &[f32], out_16k: &mut Vec<f32>) {
        if interleaved.is_empty() {
            return;
        }
        let ch = self.channels;
        let frames = interleaved.len() / ch;
        if frames == 0 {
            return;
        }
        if self.src_rate == WHISPER_SAMPLE_RATE && ch == 1 {
            out_16k.extend_from_slice(interleaved);
            return;
        }

        // Preserve last sample of previous block for seamless boundary interpolation.
        let prev_last = self.mono_scratch.last().copied();
        self.mono_scratch.clear();
        if let Some(last) = prev_last {
            self.mono_scratch.push(last);
        } else {
            self.pos = 0.0;
        }

        let inv_ch = 1.0 / ch as f32;
        if ch == 1 {
            self.mono_scratch.extend_from_slice(&interleaved[..frames]);
        } else {
            self.mono_scratch.reserve(frames);
            for frame in interleaved.chunks_exact(ch) {
                let sum: f32 = frame.iter().copied().sum();
                self.mono_scratch.push(sum * inv_ch);
            }
        }

        if self.src_rate == WHISPER_SAMPLE_RATE {
            let start = usize::from(prev_last.is_some());
            out_16k.extend_from_slice(&self.mono_scratch[start..]);
            return;
        }

        let n = self.mono_scratch.len();
        if n < 2 {
            return;
        }
        let max_idx = (n - 1) as f64;
        while self.pos < max_idx {
            let idx = self.pos as usize;
            let frac = (self.pos - idx as f64) as f32;
            let s0 = self.mono_scratch[idx];
            let s1 = self.mono_scratch[idx + 1];
            out_16k.push(s0 + (s1 - s0) * frac);
            self.pos += self.step;
        }
        // Carry fractional offset relative to the retained last sample.
        self.pos -= (n - 1) as f64;
        if self.pos < 0.0 {
            self.pos = 0.0;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VadPolicy {
    Disabled,
    Streaming,
}

pub struct CaptureVad {
    pub detector: Box<dyn VoiceActivityDetector>,
    pub streaming_hangover_frames: usize,
}

impl CaptureVad {
    pub fn new(
        detector: Box<dyn VoiceActivityDetector>,
        streaming_hangover_frames: usize,
    ) -> Self {
        Self {
            detector,
            streaming_hangover_frames,
        }
    }

    pub fn hangover_for(&self, policy: VadPolicy) -> usize {
        match policy {
            VadPolicy::Streaming | VadPolicy::Disabled => self.streaming_hangover_frames,
        }
    }
}

pub struct CapturedAudio {
    pub input_silent: bool,
    pub tail_report: Option<VadTailReport>,
}

/// Sink consuming 16 kHz mono frames from capture and feeding FFT spectrum + VAD gating.
pub struct CaptureSink {
    vad: CaptureVad,
    policy: VadPolicy,
    visualizer: AudioVisualiser,
    levels: Arc<VisualizerLevels>,
    speech_detected: Arc<AtomicBool>,
    heard_sound: bool,
    saw_any_chunk: bool,
}

impl CaptureSink {
    pub fn new(
        mut vad: CaptureVad,
        policy: VadPolicy,
        levels: Arc<VisualizerLevels>,
        speech_detected: Arc<AtomicBool>,
    ) -> Self {
        if policy != VadPolicy::Disabled {
            let hangover = vad.hangover_for(policy);
            vad.detector.set_hangover_frames(hangover);
            vad.detector.reset();
        }
        Self {
            vad,
            policy,
            visualizer: AudioVisualiser::new(WHISPER_SAMPLE_RATE, VISUALIZER_WINDOW, 400.0, 4000.0),
            levels,
            speech_detected,
            heard_sound: false,
            saw_any_chunk: false,
        }
    }

    pub fn process_frame(&mut self, frame: &[f32], on_speech: &mut impl FnMut(&[f32])) {
        self.saw_any_chunk = true;
        if !self.heard_sound && frame.iter().any(|&s| s.abs() > 1e-6) {
            self.heard_sound = true;
        }
        if let Some(bands) = self.visualizer.feed(frame) {
            self.levels.store(&bands);
        }

        if self.policy == VadPolicy::Disabled {
            on_speech(frame);
            return;
        }

        let mut padded = [0.0f32; VAD_FRAME_SAMPLES];
        let input = if frame.len() == VAD_FRAME_SAMPLES {
            frame
        } else {
            let n = frame.len().min(VAD_FRAME_SAMPLES);
            padded[..n].copy_from_slice(&frame[..n]);
            &padded[..]
        };

        match self
            .vad
            .detector
            .push_frame(input)
            .unwrap_or(VadFrame::Speech(input))
        {
            VadFrame::Speech(speech) => {
                self.speech_detected.store(true, Ordering::Release);
                on_speech(speech);
            }
            VadFrame::Noise => {}
        }
    }

    pub fn finish(mut self) -> CapturedAudio {
        self.visualizer.reset();
        let tail_report = if self.policy != VadPolicy::Disabled {
            self.vad.detector.tail_report()
        } else {
            None
        };
        CapturedAudio {
            input_silent: self.saw_any_chunk && !self.heard_sound,
            tail_report,
        }
    }
}

/// Active `cpal` mic capture handle with deterministic RAII stop + thread join on `Drop`.
pub struct MicCapture {
    active: Arc<AtomicBool>,
    stream: Option<cpal::Stream>,
    worker: Option<JoinHandle<CapturedAudio>>,
}

impl MicCapture {
    pub fn start(
        vad: CaptureVad,
        policy: VadPolicy,
        levels: Arc<VisualizerLevels>,
        speech_detected: Arc<AtomicBool>,
        on_speech_tx: Option<mpsc::Sender<Vec<f32>>>,
    ) -> Result<Self, SttError> {
        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or(SttError::NoInputDevice)?;
        let config = device
            .default_input_config()
            .map_err(|e| SttError::AudioConfig(format!("failed to read mic config: {e}")))?;

        let sample_rate = config.sample_rate().0;
        let channels = config.channels();
        let ring = Arc::new(FloatSpscRing::new());
        let active = Arc::new(AtomicBool::new(true));

        let r_prod = Arc::clone(&ring);
        let a_prod = Arc::clone(&active);
        let err_fn = |_| {};

        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.into(),
                move |data: &[f32], _| {
                    if !a_prod.load(Ordering::Relaxed) {
                        return;
                    }
                    for &s in data {
                        r_prod.push(s);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.into(),
                move |data: &[i16], _| {
                    if !a_prod.load(Ordering::Relaxed) {
                        return;
                    }
                    let inv = 1.0 / i16::MAX as f32;
                    for &s in data {
                        r_prod.push(s as f32 * inv);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                &config.into(),
                move |data: &[u16], _| {
                    if !a_prod.load(Ordering::Relaxed) {
                        return;
                    }
                    for &s in data {
                        r_prod.push((s as f32 - 32768.0) / 32768.0);
                    }
                },
                err_fn,
                None,
            ),
            other => {
                return Err(SttError::AudioConfig(format!("unsupported microphone format: {other:?}")));
            }
        }
        .map_err(|e| SttError::AudioConfig(format!("failed to open microphone stream: {e}")))?;

        let r_cons = Arc::clone(&ring);
        let a_cons = Arc::clone(&active);
        let frame_samples = vad.detector.frame_samples().max(1);
        let worker = std::thread::Builder::new()
            .name("notesys-stt-capture".into())
            .spawn(move || {
                let mut resampler = Resampler16k::new(sample_rate, channels);
                let mut sink =
                    CaptureSink::new(vad, policy, levels, speech_detected);
                let mut raw_buf = Vec::with_capacity(4096);
                let mut pcm_16k = Vec::with_capacity(frame_samples * 4);

                let mut emit = |speech: &[f32]| {
                    if let Some(tx) = &on_speech_tx {
                        let _ = tx.send(speech.to_vec());
                    }
                };

                while a_cons.load(Ordering::Acquire) {
                    raw_buf.clear();
                    r_cons.drain_into(&mut raw_buf, 8192);
                    if !raw_buf.is_empty() {
                        resampler.process(&raw_buf, &mut pcm_16k);
                        let mut offset = 0;
                        while offset + frame_samples <= pcm_16k.len() {
                            sink.process_frame(&pcm_16k[offset..offset + frame_samples], &mut emit);
                            offset += frame_samples;
                        }
                        if offset > 0 {
                            pcm_16k.drain(..offset);
                        }
                    } else {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }

                // Drain trailing samples on shutdown.
                raw_buf.clear();
                r_cons.drain_into(&mut raw_buf, 16_384);
                if !raw_buf.is_empty() {
                    resampler.process(&raw_buf, &mut pcm_16k);
                }
                if !pcm_16k.is_empty() {
                    for chunk in pcm_16k.chunks(frame_samples) {
                        sink.process_frame(chunk, &mut emit);
                    }
                }
                sink.finish()
            })
            .map_err(|e| SttError::AudioConfig(format!("failed to spawn capture worker: {e}")))?;

        stream
            .play()
            .map_err(|e| SttError::AudioConfig(format!("failed to start microphone stream: {e}")))?;

        Ok(Self {
            active,
            stream: Some(stream),
            worker: Some(worker),
        })
    }

    pub fn stop(&mut self) -> Option<CapturedAudio> {
        self.active.store(false, Ordering::Release);
        self.stream.take();
        self.worker.take().and_then(|h| h.join().ok())
    }
}

impl Drop for MicCapture {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(test)]
    use crate::engine::stt::vad::{
        AdaptiveEnergyVad, SmoothedVad, VAD_ONSET_MS, VAD_PREFILL_MS,
        VAD_STREAMING_HANGOVER_MS, frames_for_duration_ms,
    };

    #[test]
    fn resampler_converts_48khz_stereo_to_16khz_mono() {
        let mut resampler = Resampler16k::new(48_000, 2);
        // 4800 stereo frames = 0.1 s at 48 kHz -> ~1600 samples at 16 kHz.
        let mut stereo = Vec::with_capacity(4800 * 2);
        for i in 0..4800 {
            let s = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 48_000.0).sin() * 0.5;
            stereo.push(s);
            stereo.push(s);
        }
        let mut out = Vec::new();
        resampler.process(&stereo, &mut out);
        assert!(
            (1595..=1605).contains(&out.len()),
            "expected ~1600 samples, got {}",
            out.len()
        );
    }

    #[test]
    fn capture_sink_detects_digital_silence_and_passes_speech() {
        let prefill = frames_for_duration_ms(VAD_PREFILL_MS, VAD_FRAME_SAMPLES);
        let streaming = frames_for_duration_ms(VAD_STREAMING_HANGOVER_MS, VAD_FRAME_SAMPLES);
        let onset = frames_for_duration_ms(VAD_ONSET_MS, VAD_FRAME_SAMPLES);

        let inner = Box::new(AdaptiveEnergyVad::new(VAD_FRAME_SAMPLES, 0.3));
        let smoothed = Box::new(SmoothedVad::new(inner, prefill, streaming, onset));
        let vad = CaptureVad::new(smoothed, streaming);

        let levels = Arc::new(VisualizerLevels::default());
        let speech_flag = Arc::new(AtomicBool::new(false));
        let mut sink = CaptureSink::new(vad, VadPolicy::Streaming, Arc::clone(&levels), Arc::clone(&speech_flag));

        let silence = [0.0f32; VAD_FRAME_SAMPLES];
        let mut emitted = Vec::new();
        sink.process_frame(&silence, &mut |f| emitted.extend_from_slice(f));
        assert!(emitted.is_empty());

        let speech: Vec<f32> = (0..VAD_FRAME_SAMPLES)
            .map(|i| (2.0 * std::f32::consts::PI * 240.0 * i as f32 / 16_000.0).sin() * 0.35)
            .collect();
        for _ in 0..5 {
            sink.process_frame(&speech, &mut |f| emitted.extend_from_slice(f));
        }
        assert!(speech_flag.load(Ordering::Acquire));
        assert!(!emitted.is_empty());

        let cap = sink.finish();
        assert!(!cap.input_silent);
        assert!(cap.tail_report.is_some());
    }
}
