//! Lightweight timing for hot paths + adaptive hardware resource budgets for low-spec laptops.
//!
//! A scope costs two clock reads (tens of nanoseconds); nothing is allocated or locked.
//! `HardwareBudget` automatically scales cache memory, GPU texture upload bursts, curve
//! tessellation, worker thread counts, and backdrop shader passes down on constrained CPUs
//! (`<= 4` logical cores) or when the user enables Low-Power Mode (`NOTESYS_LOW_POWER=1`).

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Metric {
    /// The tool-input handler: turning pointer events into ink, selection, erasing.
    ToolInput,
    /// Painting the live (in-progress) stroke.
    LivePreview,
    /// Everything that ends a stroke: undo snapshot, storing it, rebuilding the spatial index.
    Commit,
    /// Decoding or uploading page images.
    Images,
    /// Opening a notebook archive into the workspace.
    OpenNotebook,
    /// Saving a notebook snapshot in the background.
    SaveSnapshot,
    /// Full-text notebook search.
    Search,
    /// OCR recognition per page.
    OcrPage,
    /// Language translation requests.
    Translate,
}

const N: usize = 9;
const RING: usize = 64;

#[derive(Clone, Copy)]
struct SampleRing {
    samples_us: [u64; RING],
    cursor: u8,
    len: u8,
}

impl SampleRing {
    const fn new() -> Self {
        Self {
            samples_us: [0; RING],
            cursor: 0,
            len: 0,
        }
    }
}

thread_local! {
    static BUCKETS: [Cell<u64>; N] = const { [const { Cell::new(0) }; N] };
    static RINGS: [Cell<SampleRing>; N] = const { [const { Cell::new(SampleRing::new()) }; N] };
}

pub fn record(m: Metric, d: Duration) {
    let idx = m as usize;
    BUCKETS.with(|b| b[idx].set(b[idx].get() + d.as_nanos() as u64));
    let us = d.as_micros() as u64;
    RINGS.with(|r| {
        let mut ring = r[idx].get();
        ring.samples_us[ring.cursor as usize] = us;
        ring.cursor = ((ring.cursor as usize + 1) % RING) as u8;
        if (ring.len as usize) < RING {
            ring.len += 1;
        }
        r[idx].set(ring);
    });
}

/// Zero-allocation `(p50, p95, p99)` latency percentiles in microseconds over the last 64 samples.
#[allow(dead_code)]
pub fn percentiles_us(m: Metric) -> (u64, u64, u64) {
    let ring = RINGS.with(|r| r[m as usize].get());
    let len = ring.len as usize;
    if len == 0 {
        return (0, 0, 0);
    }
    let mut scratch = [0u64; RING];
    scratch[..len].copy_from_slice(&ring.samples_us[..len]);
    scratch[..len].sort_unstable();
    let idx = |pct: usize| -> usize { ((len - 1) * pct / 100).min(len - 1) };
    (scratch[idx(50)], scratch[idx(95)], scratch[idx(99)])
}

/// Time since the last `take` of this metric (and reset it).
#[allow(dead_code)]
pub fn take(m: Metric) -> Duration {
    BUCKETS.with(|b| Duration::from_nanos(b[m as usize].replace(0)))
}

/// Adds the time between creation and drop to a metric.
pub struct Scope(Metric, Instant);

pub fn scope(m: Metric) -> Scope {
    Scope(m, Instant::now())
}

impl Drop for Scope {
    fn drop(&mut self) {
        record(self.0, self.1.elapsed());
    }
}

/// 0 = uninitialized, 1 = standard, 2 = low-power / potato-laptop mode.
static LOW_POWER_STATE: AtomicU8 = AtomicU8::new(0);

/// Detect whether this machine should default to low-power resource budgets.
/// Cached logical CPU count (queried once via `OnceLock` so hot paths never issue OS syscalls).
#[inline]
pub fn logical_cores() -> usize {
    static CORES: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CORES.get_or_init(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2))
}

pub fn detect_low_power_default() -> bool {
    if let Ok(val) = std::env::var("NOTESYS_LOW_POWER") {
        let v = val.trim().to_ascii_lowercase();
        if matches!(v.as_str(), "1" | "true" | "yes" | "on") {
            return true;
        }
        if matches!(v.as_str(), "0" | "false" | "no" | "off") {
            return false;
        }
    }
    logical_cores() <= 2
}

/// Returns `true` when Low-Power / Lightweight Mode is active.
#[inline]
pub fn is_low_power() -> bool {
    match LOW_POWER_STATE.load(Ordering::Relaxed) {
        2 => true,
        1 => false,
        _ => {
            let detected = detect_low_power_default();
            let code = if detected { 2 } else { 1 };
            let _ = LOW_POWER_STATE.compare_exchange(0, code, Ordering::Relaxed, Ordering::Relaxed);
            detected
        }
    }
}

/// Explicitly toggle Low-Power / Lightweight Mode at runtime.
pub fn set_low_power(enabled: bool) {
    LOW_POWER_STATE.store(if enabled { 2 } else { 1 }, Ordering::Relaxed);
}

/// Concrete RAM, VRAM, GPU upload, and CPU worker budgets derived from hardware capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardwareBudget {
    pub low_power: bool,
    pub ink_cache_max_tiles: usize,
    pub ink_cache_uploads_per_frame: usize,
    pub ink_cache_min_strokes: usize,
    pub ink_cache_max_pixels: usize,
    pub pdf_cache_max_bytes: usize,
    pub pdf_global_cache_max_bytes: usize,
    pub pdf_uploads_per_frame: usize,
    pub pdf_max_concurrent_rasters: usize,
    pub pdf_max_bucket_px: u16,
    pub pdf_worker_parsed_cap: usize,
    pub stroke_mesh_cache_cap: usize,
    pub stroke_mesh_cache_ttl: u64,
    pub loader_threads: usize,
    pub ink_worker_threads: usize,
    pub backdrop_glass: bool,
}

impl HardwareBudget {
    pub fn for_mode(low_power: bool, logical_cores: usize) -> Self {
        if low_power {
            Self {
                low_power: true,
                ink_cache_max_tiles: 20,                  // ~20 MiB ultra-lean tile cap
                ink_cache_uploads_per_frame: 4,           // bounded frame upload time (<=2.5 ms)
                ink_cache_min_strokes: 64,                // keep small pages on vector path; switch early for dense pages
                ink_cache_max_pixels: 7_000_000,
                pdf_cache_max_bytes: 12 * 1024 * 1024,    // 12 MiB per tab
                pdf_global_cache_max_bytes: 48 * 1024 * 1024, // 48 MiB process-wide cap
                pdf_uploads_per_frame: 1,
                pdf_max_concurrent_rasters: 1,
                pdf_max_bucket_px: 1280,
                pdf_worker_parsed_cap: 1,
                stroke_mesh_cache_cap: 320,
                stroke_mesh_cache_ttl: 30,
                loader_threads: if logical_cores <= 2 { 1 } else { 2 },
                ink_worker_threads: if logical_cores <= 2 { 1 } else { 2 },
                backdrop_glass: false,
            }
        } else {
            Self {
                low_power: false,
                ink_cache_max_tiles: 36,                  // ~36 MiB lean cap (OneNote-grade RSS + smooth zoom)
                ink_cache_uploads_per_frame: 6,           // prevents pen-up frame spikes while uploading fast
                ink_cache_min_strokes: 80,                // balances tile overhead vs dense-page speed
                ink_cache_max_pixels: 9_000_000,
                pdf_cache_max_bytes: 20 * 1024 * 1024,    // 20 MiB per tab
                pdf_global_cache_max_bytes: 96 * 1024 * 1024, // 96 MiB process-wide cap
                pdf_uploads_per_frame: 2,
                pdf_max_concurrent_rasters: 1,
                pdf_max_bucket_px: 1920,
                pdf_worker_parsed_cap: 1,
                stroke_mesh_cache_cap: 640,
                stroke_mesh_cache_ttl: 45,
                loader_threads: 2,
                ink_worker_threads: (logical_cores.saturating_sub(1)).clamp(1, 2),
                backdrop_glass: true,
            }
        }
    }

    #[inline]
    pub fn current() -> Self {
        Self::for_mode(is_low_power(), logical_cores())
    }
}

/// Centralized process-wide memory pressure snapshot combining GPU PDF texture cache + CPU loader queue.
#[derive(Clone, Copy, Debug)]
pub struct MemoryPressureSnapshot {
    pub pdf_gpu_bytes: usize,
    pub loader_done_bytes: usize,
    pub total_tracked_bytes: usize,
    pub global_limit_bytes: usize,
    pub under_pressure: bool,
}

#[inline]
pub fn memory_pressure_snapshot(pdf_gpu_bytes: usize, loader_done_bytes: usize) -> MemoryPressureSnapshot {
    let limit = HardwareBudget::current().pdf_global_cache_max_bytes;
    let total = pdf_gpu_bytes.saturating_add(loader_done_bytes);
    MemoryPressureSnapshot {
        pdf_gpu_bytes,
        loader_done_bytes,
        total_tracked_bytes: total,
        global_limit_bytes: limit,
        under_pressure: total > limit,
    }
}

/// Ask the OS to reclaim unused committed working-set pages after major cache drops
/// (closing tabs, returning to Library, or minimizing). Throttled to at most once every 10s
/// so active interactive frames never pay OS memory-management overhead.
pub fn trim_working_set_throttled() {
    use std::sync::atomic::AtomicU64;
    use std::sync::OnceLock;
    static START: OnceLock<Instant> = OnceLock::new();
    static LAST_TRIM_MS: AtomicU64 = AtomicU64::new(0);

    let now_ms = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let prev = LAST_TRIM_MS.load(Ordering::Relaxed);
    if now_ms < prev.saturating_add(10_000) && prev != 0 {
        return;
    }
    if LAST_TRIM_MS
        .compare_exchange(prev, now_ms.max(1), Ordering::Relaxed, Ordering::Relaxed)
        .is_err()
    {
        return;
    }

    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        type SetProcessWorkingSetSizeFn =
            unsafe extern "system" fn(windows_sys::Win32::Foundation::HANDLE, usize, usize) -> i32;
        const KERNEL32: &[u16] = &[
            b'k' as u16, b'e' as u16, b'r' as u16, b'n' as u16, b'e' as u16, b'l' as u16,
            b'3' as u16, b'2' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
        ];
        let hmod = GetModuleHandleW(KERNEL32.as_ptr());
        if !hmod.is_null()
            && let Some(sym) = GetProcAddress(hmod, c"SetProcessWorkingSetSize".as_ptr().cast())
        {
            let f: SetProcessWorkingSetSizeFn = std::mem::transmute(sym);
            let _ = f(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_add_up_and_reset_when_taken() {
        let _ = take(Metric::Commit);
        {
            let _s = scope(Metric::Commit);
            std::thread::sleep(Duration::from_millis(2));
        }
        record(Metric::Commit, Duration::from_millis(3));
        let t = take(Metric::Commit);
        assert!(t >= Duration::from_millis(5), "{t:?}");
        assert_eq!(take(Metric::Commit), Duration::ZERO);
        assert_eq!(take(Metric::ToolInput), Duration::ZERO);
    }

    #[test]
    fn low_power_budget_strictly_reduces_memory_and_gpu_pressure() {
        let low = HardwareBudget::for_mode(true, 2);
        let norm = HardwareBudget::for_mode(false, 8);
        assert!(low.ink_cache_max_tiles < norm.ink_cache_max_tiles);
        assert!(low.pdf_cache_max_bytes < norm.pdf_cache_max_bytes);
        assert!(low.pdf_global_cache_max_bytes < norm.pdf_global_cache_max_bytes);
        assert!(low.pdf_uploads_per_frame < norm.pdf_uploads_per_frame);
        assert!(low.pdf_max_bucket_px < norm.pdf_max_bucket_px);
        assert!(low.ink_cache_uploads_per_frame < norm.ink_cache_uploads_per_frame);
        assert_eq!(low.loader_threads, 1);
        assert_eq!(low.ink_worker_threads, 1);
        assert!(!low.backdrop_glass);
    }

    #[test]
    fn zero_alloc_percentile_ring_tracks_wraparound_cleanly() {
        for i in 1..=80u64 {
            record(Metric::Search, Duration::from_micros(i * 10));
        }
        let (p50, p95, p99) = percentiles_us(Metric::Search);
        assert!(p50 > 0 && p50 <= p95 && p95 <= p99, "({p50}, {p95}, {p99})");
        assert!(p50 >= 400, "ring keeps latest 64 samples (170..800), got p50={p50}");
    }

    #[test]
    fn standard_budget_fits_onenote_ram_envelope() {
        let norm = HardwareBudget::for_mode(false, 8);
        assert!(norm.ink_cache_max_tiles <= 40);
        assert!(norm.pdf_cache_max_bytes <= 24 * 1024 * 1024);
        assert!(norm.stroke_mesh_cache_cap <= 800);
        trim_working_set_throttled();
        trim_working_set_throttled();
    }
}

/// Keep document import below the interactive UI on Windows.
pub fn lower_background_thread_priority() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}

/// Centralized frame repaint tiers evaluated once at the end of `NoteSysApp::update()`.
/// Ensures 0.0% idle CPU (`WaitMessage`) and coalesces multiple widget requests into a single
/// minimum-delay repaint call per frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepaintTier {
    /// No scheduled repaint (OS sleeps in `WaitMessage`, 0.0% CPU).
    Idle = 0,
    /// Slow background progress or auto-lock watchdog (`5000 ms`).
    Watchdog = 1,
    /// Focused text caret blink (`530 ms`).
    FocusedCaret = 2,
    /// Focus Flight clock / PDF indexing spinner (`250 ms` = 4 Hz).
    ClockOrSpinner = 3,
    /// Lecture Recorder (`ai-voice`) live waveform (`42 ms` = 24 Hz).
    VoiceWaveform = 4,
    /// Active springs, split-flaps, kinetic typography, dust particles, or active stylus + 150ms coast (`0 ms`).
    Continuous = 5,
}

impl RepaintTier {
    #[inline]
    pub const fn delay(self) -> Option<Duration> {
        match self {
            Self::Idle => None,
            Self::Watchdog => Some(Duration::from_secs(5)),
            Self::FocusedCaret => Some(Duration::from_millis(530)),
            Self::ClockOrSpinner => Some(Duration::from_millis(250)),
            Self::VoiceWaveform => Some(Duration::from_millis(42)),
            Self::Continuous => Some(Duration::ZERO),
        }
    }
}

/// Per-frame repaint accumulator. Evaluated once at the end of `NoteSysApp::update()`.
#[derive(Clone, Copy, Debug)]
pub struct RepaintBudget {
    tier: RepaintTier,
    custom_delay: Option<Duration>,
    ink_coast_until_ms: u64,
}

impl Default for RepaintBudget {
    fn default() -> Self {
        Self::new()
    }
}

impl RepaintBudget {
    pub const fn new() -> Self {
        Self {
            tier: RepaintTier::Idle,
            custom_delay: None,
            ink_coast_until_ms: 0,
        }
    }

    #[inline]
    pub fn reset_frame(&mut self) {
        self.tier = RepaintTier::Idle;
        self.custom_delay = None;
    }

    #[inline]
    pub fn request(&mut self, tier: RepaintTier) {
        if tier > self.tier {
            self.tier = tier;
        }
    }

    #[inline]
    pub fn request_after(&mut self, delay: Duration) {
        self.custom_delay = Some(match self.custom_delay {
            Some(prev) => prev.min(delay),
            None => delay,
        });
    }

    #[inline]
    pub fn effective_delay(&self) -> Option<Duration> {
        match (self.tier.delay(), self.custom_delay) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

thread_local! {
    static FRAME_REPAINT: Cell<RepaintBudget> = const { Cell::new(RepaintBudget::new()) };
    static START_MONOTONIC: std::cell::OnceCell<Instant> = const { std::cell::OnceCell::new() };
}

#[inline]
fn monotonic_ms() -> u64 {
    START_MONOTONIC.with(|s| s.get_or_init(Instant::now).elapsed().as_millis() as u64)
}

/// Reset the centralized `RepaintBudget` at the start of `NoteSysApp::update()`.
#[inline]
pub fn begin_repaint_frame() {
    let now_ms = monotonic_ms();
    FRAME_REPAINT.with(|c| {
        let mut b = c.get();
        b.reset_frame();
        if now_ms < b.ink_coast_until_ms {
            b.request(RepaintTier::Continuous);
        }
        c.set(b);
    });
}

/// Record active stylus/pointer inking, extending a 150 ms coast tail for smooth stroke finish.
#[inline]
pub fn note_ink_activity(active: bool) {
    if !active {
        return;
    }
    let until = monotonic_ms().saturating_add(150);
    FRAME_REPAINT.with(|c| {
        let mut b = c.get();
        b.ink_coast_until_ms = b.ink_coast_until_ms.max(until);
        b.request(RepaintTier::Continuous);
        c.set(b);
    });
}

/// Request a repaint tier for the current frame.
#[inline]
pub fn request_repaint_tier(tier: RepaintTier) {
    FRAME_REPAINT.with(|c| {
        let mut b = c.get();
        b.request(tier);
        c.set(b);
    });
}

/// Request a custom repaint delay for the current frame.
#[inline]
pub fn request_repaint_after(delay: Duration) {
    FRAME_REPAINT.with(|c| {
        let mut b = c.get();
        b.request_after(delay);
        c.set(b);
    });
}

/// Flush the coalesced `RepaintBudget` once at the end of `NoteSysApp::update()`.
#[inline]
pub fn flush_repaint_budget(ctx: &egui::Context) {
    let delay = FRAME_REPAINT.with(|c| c.get().effective_delay());
    if let Some(d) = delay {
        if d.is_zero() {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(d);
        }
    }
}

/// Debounces expensive corpus/notebook search scans while keeping text input immediate.
#[derive(Clone, Debug)]
pub struct SearchDebouncer {
    pending: String,
    settled: String,
    changed_at: Instant,
    delay: Duration,
}

impl Default for SearchDebouncer {
    fn default() -> Self {
        Self::new(Duration::from_millis(150))
    }
}

impl SearchDebouncer {
    pub fn new(delay: Duration) -> Self {
        Self {
            pending: String::new(),
            settled: String::new(),
            changed_at: Instant::now(),
            delay,
        }
    }

    /// Feed the latest live input `query` and return `(effective_query, remaining_wait)`.
    /// Clearing to empty or passing `immediate = true` (e.g. Enter key) commits immediately.
    pub fn poll(&mut self, query: &str, now: Instant, immediate: bool) -> (&str, Option<Duration>) {
        if query.is_empty() || immediate {
            if self.pending != query {
                self.pending.clear();
                self.pending.push_str(query);
            }
            if self.settled != query {
                self.settled.clear();
                self.settled.push_str(query);
            }
            self.changed_at = now;
            return (&self.settled, None);
        }
        if query == self.settled {
            if self.pending != query {
                self.pending.clear();
                self.pending.push_str(query);
            }
            return (&self.settled, None);
        }
        if query != self.pending {
            self.pending.clear();
            self.pending.push_str(query);
            self.changed_at = now;
            return (&self.settled, Some(self.delay));
        }
        let elapsed = now.saturating_duration_since(self.changed_at);
        if elapsed >= self.delay {
            self.settled.clear();
            self.settled.push_str(&self.pending);
            (&self.settled, None)
        } else {
            (&self.settled, Some(self.delay - elapsed))
        }
    }
}

#[cfg(test)]
mod repaint_budget_tests {
    use super::*;

    #[test]
    fn search_debouncer_waits_for_quiet_window_and_clears_immediately() {
        let t0 = Instant::now();
        let mut d = SearchDebouncer::new(Duration::from_millis(150));
        let (eff, wait) = d.poll("note", t0, false);
        assert_eq!(eff, "");
        assert_eq!(wait, Some(Duration::from_millis(150)));
        let (eff, wait) = d.poll("note", t0 + Duration::from_millis(100), false);
        assert_eq!(eff, "");
        assert_eq!(wait, Some(Duration::from_millis(50)));
        let (eff, wait) = d.poll("note", t0 + Duration::from_millis(160), false);
        assert_eq!(eff, "note");
        assert_eq!(wait, None);
        // Immediate commit on Enter / clear
        let (eff, wait) = d.poll("notesys", t0 + Duration::from_millis(170), true);
        assert_eq!(eff, "notesys");
        assert_eq!(wait, None);
        let (eff, wait) = d.poll("", t0 + Duration::from_millis(180), false);
        assert_eq!(eff, "");
        assert_eq!(wait, None);
    }

    #[test]
    fn repaint_budget_coalesces_lowest_delay_and_sleeps_when_idle() {
        let mut b = RepaintBudget::new();
        assert_eq!(b.effective_delay(), None);
        b.request(RepaintTier::FocusedCaret);
        assert_eq!(b.effective_delay(), Some(Duration::from_millis(530)));
        b.request(RepaintTier::ClockOrSpinner);
        assert_eq!(b.effective_delay(), Some(Duration::from_millis(250)));
        b.request(RepaintTier::VoiceWaveform);
        assert_eq!(b.effective_delay(), Some(Duration::from_millis(42)));
        b.request(RepaintTier::Continuous);
        assert_eq!(b.effective_delay(), Some(Duration::ZERO));
        b.reset_frame();
        assert_eq!(b.effective_delay(), None);
    }
}
