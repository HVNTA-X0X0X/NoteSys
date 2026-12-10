use std::io::{BufWriter, Cursor};
use std::sync::atomic::{AtomicBool, AtomicI16, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use uuid::Uuid;

const RING_CAP: usize = 65_536; // power of two (~1.5s @ 44.1 kHz)
const RING_MASK: usize = RING_CAP - 1;

/// Wait-free single-producer/single-consumer audio sample ring so the real-time `cpal`
/// callback never touches a mutex or allocates memory.
struct AudioRing {
    buf: Vec<AtomicI16>,
    write: AtomicUsize,
    read: AtomicUsize,
}

impl AudioRing {
    fn new() -> Self {
        let mut buf = Vec::with_capacity(RING_CAP);
        for _ in 0..RING_CAP {
            buf.push(AtomicI16::new(0));
        }
        Self {
            buf,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn push_sample(&self, v: i16) {
        let w = self.write.load(Ordering::Relaxed);
        let r = self.read.load(Ordering::Acquire);
        if w.wrapping_sub(r) >= RING_CAP {
            return; // drop cleanly rather than block real-time audio callback
        }
        self.buf[w & RING_MASK].store(v, Ordering::Relaxed);
        self.write.store(w.wrapping_add(1), Ordering::Release);
    }

    fn drain_into(&self, out: &mut Vec<i16>, limit: usize) {
        let mut r = self.read.load(Ordering::Relaxed);
        let w = self.write.load(Ordering::Acquire);
        let avail = w.wrapping_sub(r);
        if avail == 0 {
            return;
        }
        let take = avail.min(limit.saturating_sub(out.len()));
        out.reserve(take);
        for _ in 0..take {
            out.push(self.buf[r & RING_MASK].load(Ordering::Relaxed));
            r = r.wrapping_add(1);
        }
        self.read.store(r, Ordering::Release);
    }
}

/// Native Windows WASAPI audio recorder & player for Audio-Synced Ink.
/// Streams run on cpal's audio callback threads; capture uses a wait-free SPSC ring buffer.
pub struct AudioEngine {
    // Recording state
    recording_clip_id: Option<Uuid>,
    recording_started: Option<Instant>,
    recording_collector: Option<JoinHandle<Vec<i16>>>,
    recording_sample_rate: u32,
    recording_channels: u16,
    recording_active: Arc<AtomicBool>,
    /// Lock-free live microphone RMS (`f32::to_bits`, 0.0..=1.0) for the `ai-voice` lecture UI.
    live_rms_bits: Arc<std::sync::atomic::AtomicU32>,
    input_stream: Option<cpal::Stream>,

    // Playback state
    playing_clip_id: Option<Uuid>,
    playback_samples: Arc<Vec<f32>>,
    playback_sample_rate: u32,
    playback_channels: u16,
    playback_cursor: Arc<AtomicU64>, // frame index
    playback_active: Arc<AtomicBool>,
    /// Playback speed stored as `f32::to_bits()` (0.5x..=2.0x) so timeline timestamps stay exact.
    playback_speed_bits: Arc<std::sync::atomic::AtomicU32>,
    output_stream: Option<cpal::Stream>,

    pub last_error: Option<String>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self {
            recording_clip_id: None,
            recording_started: None,
            recording_collector: None,
            recording_sample_rate: 44_100,
            recording_channels: 1,
            recording_active: Arc::new(AtomicBool::new(false)),
            live_rms_bits: Arc::new(std::sync::atomic::AtomicU32::new(0.0_f32.to_bits())),
            input_stream: None,
            playing_clip_id: None,
            playback_samples: Arc::new(Vec::new()),
            playback_sample_rate: 44_100,
            playback_channels: 1,
            playback_cursor: Arc::new(AtomicU64::new(0)),
            playback_active: Arc::new(AtomicBool::new(false)),
            playback_speed_bits: Arc::new(std::sync::atomic::AtomicU32::new(1.0_f32.to_bits())),
            output_stream: None,
            last_error: None,
        }
    }
}

impl AudioEngine {
    pub fn is_recording(&self) -> bool {
        self.recording_clip_id.is_some()
    }

    /// Lock-free live microphone RMS in `0.0..=1.0` for the Kokonut `ai-voice` lecture bar.
    pub fn live_rms(&self) -> f32 {
        if !self.is_recording() {
            return 0.0;
        }
        f32::from_bits(self.live_rms_bits.load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub fn active_recording_id(&self) -> Option<Uuid> {
        self.recording_clip_id
    }

    pub fn current_recording_ms(&self) -> u64 {
        self.recording_started
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn is_playing(&self) -> bool {
        self.playback_active.load(Ordering::Relaxed) && self.playing_clip_id.is_some()
    }

    pub fn playing_clip_id(&self) -> Option<Uuid> {
        self.playing_clip_id
    }

    pub fn playback_position_ms(&self) -> u64 {
        let frames = self.playback_cursor.load(Ordering::Relaxed);
        let sr = self.playback_sample_rate.max(1) as u64;
        (frames * 1000) / sr
    }

    pub fn playback_duration_ms(&self) -> u64 {
        let ch = self.playback_channels.max(1) as u64;
        let frames = (self.playback_samples.len() as u64) / ch;
        let sr = self.playback_sample_rate.max(1) as u64;
        (frames * 1000) / sr
    }

    /// Start capturing microphone input via native Windows WASAPI.
    pub fn start_recording(&mut self) -> Result<Uuid, String> {
        self.stop_playback();
        self.last_error = None;

        let host = cpal::default_host();
        let device = host
            .default_input_device()
            .ok_or_else(|| "No microphone input device found.".to_string())?;
        let config = device
            .default_input_config()
            .map_err(|e| format!("Failed to read microphone config: {e}"))?;

        let sample_rate = config.sample_rate().0;
        let channels = config.channels();
        let ring = Arc::new(AudioRing::new());
        let active = Arc::new(AtomicBool::new(true));

        let limit = sample_rate as usize * channels as usize * 1200;
        let r_prod = Arc::clone(&ring);
        let a_clone = Arc::clone(&active);
        let rms_prod = Arc::clone(&self.live_rms_bits);
        rms_prod.store(0.0_f32.to_bits(), Ordering::Relaxed);
        let err_fn = |err| {
            let _ = err;
        };

        let stream = match config.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                &config.into(),
                move |data: &[f32], _| {
                    if !a_clone.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut sum_sq = 0.0_f32;
                    for &sample in data {
                        let s = sample.clamp(-1.0, 1.0);
                        sum_sq += s * s;
                        r_prod.push_sample((s * i16::MAX as f32) as i16);
                    }
                    if !data.is_empty() {
                        let rms = (sum_sq / data.len() as f32).sqrt().clamp(0.0, 1.0);
                        rms_prod.store(rms.to_bits(), Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                &config.into(),
                move |data: &[i16], _| {
                    if !a_clone.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut sum_sq = 0.0_f32;
                    for &sample in data {
                        let s = sample as f32 / i16::MAX as f32;
                        sum_sq += s * s;
                        r_prod.push_sample(sample);
                    }
                    if !data.is_empty() {
                        let rms = (sum_sq / data.len() as f32).sqrt().clamp(0.0, 1.0);
                        rms_prod.store(rms.to_bits(), Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::U16 => device.build_input_stream(
                &config.into(),
                move |data: &[u16], _| {
                    if !a_clone.load(Ordering::Relaxed) {
                        return;
                    }
                    let mut sum_sq = 0.0_f32;
                    for &sample in data {
                        let i16_s = (sample as i32 - 32768) as i16;
                        let s = i16_s as f32 / i16::MAX as f32;
                        sum_sq += s * s;
                        r_prod.push_sample(i16_s);
                    }
                    if !data.is_empty() {
                        let rms = (sum_sq / data.len() as f32).sqrt().clamp(0.0, 1.0);
                        rms_prod.store(rms.to_bits(), Ordering::Relaxed);
                    }
                },
                err_fn,
                None,
            ),
            other => {
                return Err(format!("Unsupported microphone format: {other:?}"));
            }
        }
        .map_err(|e| format!("Failed to start audio stream: {e}"))?;

        let r_cons = Arc::clone(&ring);
        let a_cons = Arc::clone(&active);
        let collector = std::thread::Builder::new()
            .name("notesys-audio-drain".into())
            .spawn(move || {
                let mut out = Vec::with_capacity(sample_rate as usize * channels as usize * 30);
                while a_cons.load(Ordering::Acquire) {
                    r_cons.drain_into(&mut out, limit);
                    if out.len() >= limit {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
                r_cons.drain_into(&mut out, limit);
                out
            })
            .ok();

        stream
            .play()
            .map_err(|e| format!("Failed to start microphone capture: {e}"))?;

        let clip_id = Uuid::new_v4();
        self.recording_clip_id = Some(clip_id);
        self.recording_started = Some(Instant::now());
        self.recording_collector = collector;
        self.recording_sample_rate = sample_rate;
        self.recording_channels = channels;
        self.recording_active = active;
        self.input_stream = Some(stream);
        Ok(clip_id)
    }

    /// Stop recording and encode captured audio as 16-bit PCM WAV bytes.
    pub fn stop_recording(&mut self) -> Option<(Uuid, Vec<u8>, u64)> {
        let clip_id = self.recording_clip_id.take()?;

        self.recording_active.store(false, Ordering::Release);
        self.live_rms_bits.store(0.0_f32.to_bits(), Ordering::Relaxed);
        self.input_stream = None;
        self.recording_started = None;

        let samples = self
            .recording_collector
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        let duration_ms = samples.len() as u64 * 1000 / (u64::from(self.recording_channels.max(1))*u64::from(self.recording_sample_rate.max(1)));
        let spec = hound::WavSpec {
            channels: self.recording_channels.max(1),
            sample_rate: self.recording_sample_rate.max(8_000),
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };

        let mut cursor = Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
        {
            let bw = BufWriter::with_capacity(32 * 1024, &mut cursor);
            if let Ok(mut writer) = hound::WavWriter::new(bw, spec) {
                let mut iw = writer.get_i16_writer(samples.len() as u32);
                for &s in &samples {
                    iw.write_sample(s);
                }
                let _ = iw.flush();
                let _ = writer.finalize();
            }
        }
        Some((clip_id, cursor.into_inner(), duration_ms))
    }

    /// Load a WAV clip from bytes and begin playback at `start_offset_ms`.
    pub fn play_wav_bytes(
        &mut self,
        clip_id: Uuid,
        wav_bytes: &[u8],
        start_offset_ms: u64,
    ) -> Result<(), String> {
        self.stop_playback();
        self.last_error = None;

        let mut reader = hound::WavReader::new(Cursor::new(wav_bytes))
            .map_err(|e| format!("Invalid WAV data: {e}"))?;
        let spec = reader.spec();
        let samples_f32: Vec<f32> = match spec.sample_format {
            hound::SampleFormat::Int => reader
                .samples::<i16>()
                .filter_map(Result::ok)
                .map(|s| s as f32 / i16::MAX as f32)
                .collect(),
            hound::SampleFormat::Float => reader.samples::<f32>().filter_map(Result::ok).collect(),
        };

        if samples_f32.is_empty() {
            return Err("Audio clip is empty.".into());
        }

        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "No audio output device found.".to_string())?;
        let out_config = device
            .default_output_config()
            .map_err(|e| format!("Audio output config error: {e}"))?;

        let out_channels = out_config.channels() as usize;
        let out_sr = out_config.sample_rate().0;
        let in_channels = spec.channels.max(1) as usize;
        let in_sr = spec.sample_rate.max(8_000);

        let arc_samples = Arc::new(samples_f32);
        let start_frame = ((start_offset_ms * in_sr as u64) / 1000)
            .min((arc_samples.len() / in_channels) as u64);
        let cursor = Arc::new(AtomicU64::new(start_frame));
        let active = Arc::new(AtomicBool::new(true));

        let s_clone = Arc::clone(&arc_samples);
        let c_clone = Arc::clone(&cursor);
        let a_clone = Arc::clone(&active);
        let sp_clone = Arc::clone(&self.playback_speed_bits);
        let sr_ratio = in_sr as f64 / out_sr.max(1) as f64;
        let mut frac_pos = start_frame as f64;

        let err_fn = |err| {
            let _ = err;
        };

        let stream = match out_config.sample_format() {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &out_config.into(),
                move |out: &mut [f32], _| {
                    let playing = a_clone.load(Ordering::Relaxed);
                    let cur_frame = c_clone.load(Ordering::Relaxed) as f64;
                    if (cur_frame - frac_pos).abs() > 4096.0 {
                        frac_pos = cur_frame;
                    }
                    let total_frames = s_clone.len() / in_channels;
                    for frame in out.chunks_mut(out_channels) {
                        if !playing {
                            frame.fill(0.0);
                            continue;
                        }
                        let idx = frac_pos as usize;
                        if idx >= total_frames {
                            a_clone.store(false, Ordering::Release);
                            frame.fill(0.0);
                            continue;
                        }
                        let frac = (frac_pos - idx as f64) as f32;
                        let idx1 = (idx + 1).min(total_frames - 1);
                        for (ch_i, sample_out) in frame.iter_mut().enumerate() {
                            let src_ch = ch_i.min(in_channels - 1);
                            let a = s_clone[idx * in_channels + src_ch];
                            let b = s_clone[idx1 * in_channels + src_ch];
                            *sample_out = a + (b - a) * frac;
                        }
                        let spd = f32::from_bits(sp_clone.load(Ordering::Relaxed)).clamp(0.5, 2.0) as f64;
                        frac_pos += sr_ratio * spd;
                    }
                    c_clone.store(frac_pos as u64, Ordering::Release);
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &out_config.into(),
                move |out: &mut [i16], _| {
                    let playing = a_clone.load(Ordering::Acquire);
                    let cur_frame = c_clone.load(Ordering::Acquire) as f64;
                    if (cur_frame - frac_pos).abs() > 4096.0 {
                        frac_pos = cur_frame;
                    }
                    let total_frames = s_clone.len() / in_channels;
                    for frame in out.chunks_mut(out_channels) {
                        if !playing {
                            frame.fill(0);
                            continue;
                        }
                        let idx = frac_pos as usize;
                        if idx >= total_frames {
                            a_clone.store(false, Ordering::Release);
                            frame.fill(0);
                            continue;
                        }
                        let frac = (frac_pos - idx as f64) as f32;
                        let idx1 = (idx + 1).min(total_frames - 1);
                        for (ch_i, sample_out) in frame.iter_mut().enumerate() {
                            let src_ch = ch_i.min(in_channels - 1);
                            let a = s_clone[idx * in_channels + src_ch];
                            let b = s_clone[idx1 * in_channels + src_ch];
                            let interp = (a + (b - a) * frac).clamp(-1.0, 1.0);
                            *sample_out = (interp * 32767.0) as i16;
                        }
                        let spd = f32::from_bits(sp_clone.load(Ordering::Relaxed)).clamp(0.5, 2.0) as f64;
                        frac_pos += sr_ratio * spd;
                    }
                    c_clone.store(frac_pos as u64, Ordering::Release);
                },
                err_fn,
                None,
            ),
            other => return Err(format!("Unsupported output audio format: {other:?}")),
        }
        .map_err(|e| format!("Failed to build audio output stream: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Failed to play audio: {e}"))?;

        self.playing_clip_id = Some(clip_id);
        self.playback_samples = arc_samples;
        self.playback_sample_rate = in_sr;
        self.playback_channels = spec.channels.max(1);
        self.playback_cursor = cursor;
        self.playback_active = active;
        self.output_stream = Some(stream);
        Ok(())
    }

    pub fn seek_ms(&self, ms: u64) {
        let frame = (ms * self.playback_sample_rate as u64) / 1000;
        let max_frame = (self.playback_samples.len() / self.playback_channels.max(1) as usize) as u64;
        self.playback_cursor
            .store(frame.min(max_frame), Ordering::Relaxed);
    }

    pub fn toggle_pause(&self) {
        let cur = self.playback_active.load(Ordering::Relaxed);
        self.playback_active.store(!cur, Ordering::Relaxed);
    }

    pub fn playback_speed(&self) -> f32 {
        f32::from_bits(self.playback_speed_bits.load(Ordering::Relaxed)).clamp(0.5, 2.0)
    }

    pub fn set_playback_speed(&self, speed: f32) {
        self.playback_speed_bits
            .store(speed.clamp(0.5, 2.0).to_bits(), Ordering::Relaxed);
    }

    /// Downsample the active playback buffer into `buckets` normalized amplitude peaks (0.0..=1.0)
    /// for rendering the visual interactive Audio Waveform Scrubber (C011/G023).
    pub fn waveform_peaks(&self, buckets: usize) -> Vec<f32> {
        let b = buckets.clamp(8, 256);
        let samples = &self.playback_samples;
        if samples.is_empty() {
            return vec![0.0; b];
        }
        let ch = self.playback_channels.max(1) as usize;
        let frames = samples.len() / ch;
        if frames == 0 {
            return vec![0.0; b];
        }
        let step = (frames / b).max(1);
        let mut peaks = Vec::with_capacity(b);
        for i in 0..b {
            let start = (i * frames / b).min(frames - 1);
            let end = ((i + 1) * frames / b).min(frames).max(start + 1);
            let stride = ((end - start) / 64).max(1);
            let mut peak = 0.0_f32;
            let mut f = start;
            while f < end {
                let s = samples[f * ch].abs();
                if s > peak { peak = s; }
                f += stride;
            }
            peaks.push(peak.clamp(0.0, 1.0));
        }
        let _ = step;
        peaks
    }

    pub fn stop_playback(&mut self) {
        self.playback_active.store(false, Ordering::Relaxed);
        self.output_stream = None;
        self.playing_clip_id = None;
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        self.recording_active.store(false, Ordering::Release);
        self.playback_active.store(false, Ordering::Release);
        self.input_stream = None;
        self.output_stream = None;
        if let Some(h) = self.recording_collector.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_ring_partial_drain_preserves_unread_samples() {
        let ring = AudioRing::new();
        for s in 1..=10i16 {
            ring.push_sample(s);
        }
        let mut first = Vec::new();
        ring.drain_into(&mut first, 4);
        assert_eq!(first, vec![1, 2, 3, 4]);

        let mut rest = Vec::new();
        ring.drain_into(&mut rest, 16);
        assert_eq!(rest, vec![5, 6, 7, 8, 9, 10]);
    }
}
