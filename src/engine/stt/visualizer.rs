//! Zero-allocation pure-Rust 16-band logarithmic FFT spectrum visualizer
//! adapted from Handy-0.10.2 (`audio_toolkit/audio/visualizer.rs`).
//!
//! Replaces `rustfft` and per-frame heap allocations with a precomputed in-place
//! radix-2 Cooley-Tukey 512-point FFT, precomputed Hann window + twiddle tables,
//! direct squared-magnitude power (no `sqrt`), and a stack-allocated `[f32; 16]`
//! band array.

/// Default spectrum FFT window size at 16 kHz (32 ms, ~31 Hz refresh).
pub const VISUALIZER_WINDOW: usize = 512;
/// Fixed frequency band count matching the Handy-style compact waveform bar.
pub const VISUALIZER_BUCKETS: usize = 16;

const DB_MIN: f32 = -68.0;
const DB_MAX: f32 = -30.0;
const GAIN: f32 = 1.3;
const CURVE_POWER: f32 = 0.7;

/// Real-time logarithmic spectrum analyzer producing 16 normalized bands in `0.0..=1.0`.
pub struct AudioVisualiser {
    window: Vec<f32>,
    bitrev: Vec<usize>,
    twiddles: Vec<(f32, f32)>,
    bucket_ranges: [(usize, usize); VISUALIZER_BUCKETS],
    re: Vec<f32>,
    im: Vec<f32>,
    noise_floor: [f32; VISUALIZER_BUCKETS],
    ring: Vec<f32>,
    ring_head: usize,
    ring_len: usize,
    window_size: usize,
    inv_window: f32,
}

impl AudioVisualiser {
    /// Creates a new analyzer. `window_size` must be a power of two (`>= 64`).
    pub fn new(sample_rate: u32, window_size: usize, freq_min: f32, freq_max: f32) -> Self {
        let win = window_size.max(64).next_power_of_two();
        let bits = win.trailing_zeros();

        let window: Vec<f32> = (0..win)
            .map(|i| 0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / win as f32).cos()))
            .collect();

        let bitrev: Vec<usize> = (0..win)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();

        // Precompute twiddle factors for stages 2, 4, 8, ..., win.
        // Total entries = 1 + 2 + 4 + ... + win/2 = win - 1.
        let mut twiddles = Vec::with_capacity(win);
        let mut half = 1usize;
        while half < win {
            let step = -std::f32::consts::PI / half as f32;
            for k in 0..half {
                let (s, c) = (step * k as f32).sin_cos();
                twiddles.push((c, s));
            }
            half <<= 1;
        }

        let nyquist = sample_rate as f32 * 0.5;
        let fmin = freq_min.min(nyquist);
        let fmax = freq_max.min(nyquist);
        let half_bins = win / 2;
        let mut bucket_ranges = [(0usize, 1usize); VISUALIZER_BUCKETS];

        for (b, slot) in bucket_ranges.iter_mut().enumerate() {
            let log_start = (b as f32 / VISUALIZER_BUCKETS as f32).powi(2);
            let log_end = ((b + 1) as f32 / VISUALIZER_BUCKETS as f32).powi(2);
            let start_hz = fmin + (fmax - fmin) * log_start;
            let end_hz = fmin + (fmax - fmin) * log_end;

            let start_bin = ((start_hz * win as f32) / sample_rate as f32) as usize;
            let mut end_bin = ((end_hz * win as f32) / sample_rate as f32) as usize;
            if end_bin <= start_bin {
                end_bin = start_bin + 1;
            }
            let sb = start_bin.min(half_bins.saturating_sub(1));
            let eb = end_bin.clamp(sb + 1, half_bins);
            *slot = (sb, eb);
        }

        Self {
            window,
            bitrev,
            twiddles,
            bucket_ranges,
            re: vec![0.0; win],
            im: vec![0.0; win],
            noise_floor: [-40.0; VISUALIZER_BUCKETS],
            ring: vec![0.0; (win * 4).next_power_of_two()],
            ring_head: 0,
            ring_len: 0,
            window_size: win,
            inv_window: 1.0 / win as f32,
        }
    }

    /// Feeds PCM samples (16 kHz mono) into a zero-shift circular ring buffer and returns 16
    /// normalized spectrum bands when at least one full FFT window has accumulated.
    pub fn feed(&mut self, samples: &[f32]) -> Option<[f32; VISUALIZER_BUCKETS]> {
        let cap = self.ring.len();
        if self.ring_len + samples.len() > cap {
            let new_cap = (self.ring_len + samples.len()).next_power_of_two();
            let mut next = vec![0.0; new_cap];
            let mask = cap - 1;
            for i in 0..self.ring_len {
                next[i] = self.ring[(self.ring_head + i) & mask];
            }
            self.ring = next;
            self.ring_head = 0;
        }
        let mask = self.ring.len() - 1;
        let write_start = (self.ring_head + self.ring_len) & mask;
        for (i, &s) in samples.iter().enumerate() {
            self.ring[(write_start + i) & mask] = s;
        }
        self.ring_len += samples.len();

        let n = self.window_size;
        if self.ring_len < n {
            return None;
        }

        let mut sum = 0.0f32;
        for i in 0..n {
            sum += self.ring[(self.ring_head + i) & mask];
        }
        let mean = sum * self.inv_window;

        for (i, &rev) in self.bitrev.iter().enumerate() {
            self.re[rev] = (self.ring[(self.ring_head + i) & mask] - mean) * self.window[i];
            self.im[rev] = 0.0;
        }

        // Iterative in-place radix-2 Cooley-Tukey FFT.
        let mut tw_base = 0usize;
        let mut half = 1usize;
        while half < n {
            let step = half << 1;
            let tw = &self.twiddles[tw_base..tw_base + half];
            for block in (0..n).step_by(step) {
                for (k, &(wr, wi)) in tw.iter().enumerate() {
                    let i0 = block + k;
                    let i1 = i0 + half;
                    let xr = self.re[i1];
                    let xi = self.im[i1];
                    let tr = xr * wr - xi * wi;
                    let ti = xr * wi + xi * wr;
                    self.re[i1] = self.re[i0] - tr;
                    self.im[i1] = self.im[i0] - ti;
                    self.re[i0] += tr;
                    self.im[i0] += ti;
                }
            }
            tw_base += half;
            half = step;
        }

        let mut raw = [0.0f32; VISUALIZER_BUCKETS];
        let log_win = self.inv_window.log10();
        for (bucket_idx, &(start_bin, end_bin)) in self.bucket_ranges.iter().enumerate() {
            let mut power_sum = 0.0f32;
            for bin in start_bin..end_bin {
                let r = self.re[bin];
                let m = self.im[bin];
                power_sum += r * r + m * m;
            }
            let avg_power = power_sum / (end_bin - start_bin) as f32;
            // 20*log10(sqrt(avg_power)/N) == 10*log10(avg_power) + 20*log10(1/N) without sqrt().
            let db = if avg_power > 1e-12 {
                10.0 * avg_power.log10() + 20.0 * log_win
            } else {
                -80.0
            };

            if db < self.noise_floor[bucket_idx] + 10.0 {
                const NOISE_ALPHA: f32 = 0.001;
                self.noise_floor[bucket_idx] =
                    NOISE_ALPHA * db + (1.0 - NOISE_ALPHA) * self.noise_floor[bucket_idx];
            }

            let normalized = ((db - DB_MIN) / (DB_MAX - DB_MIN)).clamp(0.0, 1.0);
            raw[bucket_idx] = (normalized * GAIN).powf(CURVE_POWER).clamp(0.0, 1.0);
        }

        let mut smoothed = raw;
        for i in 1..(VISUALIZER_BUCKETS - 1) {
            smoothed[i] = raw[i] * 0.7 + raw[i - 1] * 0.15 + raw[i + 1] * 0.15;
        }

        // O(1) zero-shift advance preserving trailing samples for continuity.
        self.ring_head = (self.ring_head + n) & mask;
        self.ring_len -= n;
        Some(smoothed)
    }

    pub fn reset(&mut self) {
        self.ring_head = 0;
        self.ring_len = 0;
        self.noise_floor.fill(-40.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_input_yields_zero_bands_and_waits_for_full_window() {
        let mut vis = AudioVisualiser::new(16_000, VISUALIZER_WINDOW, 400.0, 4000.0);
        assert!(vis.feed(&[0.0; 256]).is_none());
        let bands = vis.feed(&[0.0; 256]).expect("512 samples completes window");
        assert!(bands.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn tone_concentrates_energy_in_expected_band() {
        let mut vis = AudioVisualiser::new(16_000, VISUALIZER_WINDOW, 400.0, 4000.0);
        let low_tone: Vec<f32> = (0..512)
            .map(|i| (2.0 * std::f32::consts::PI * 650.0 * i as f32 / 16_000.0).sin() * 0.4)
            .collect();
        let high_tone: Vec<f32> = (0..512)
            .map(|i| (2.0 * std::f32::consts::PI * 3000.0 * i as f32 / 16_000.0).sin() * 0.4)
            .collect();

        let low_bands = vis.feed(&low_tone).expect("low window");
        let high_bands = vis.feed(&high_tone).expect("high window");

        let low_peak = low_bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();
        let high_peak = high_bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap();

        assert!(low_bands[low_peak] > 0.25, "expected visible peak: {low_bands:?}");
        assert!(high_bands[high_peak] > 0.25, "expected visible peak: {high_bands:?}");
        assert!(
            high_peak > low_peak,
            "3 kHz peak ({high_peak}) should sit above 650 Hz peak ({low_peak})"
        );
    }

    #[test]
    fn excess_samples_are_preserved_across_calls() {
        let mut vis = AudioVisualiser::new(16_000, VISUALIZER_WINDOW, 400.0, 4000.0);
        assert!(vis.feed(&[0.01; 700]).is_some());
        // 700 - 512 = 188 remaining; 324 more reaches 512.
        assert!(vis.feed(&[0.01; 323]).is_none());
        assert!(vis.feed(&[0.01; 1]).is_some());
    }
}
