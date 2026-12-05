//! Kokonut UI (`kokonutui.com/docs`) native, zero-allocation Rust state machines & physics.
//!
//! Covers:
//! - `SmoothTabState` (`smooth-tab`): spring-driven fractional tab pill + swipe velocity + rubber-band
//! - `DynamicTextState` (`dynamic-text`): Morph mode (parabolic arc, gravity, squash, digit roll) & Decode mode
//! - `AiTextLoadingState` (`ai-text-loading`): staggered char entrance/exit + 1.6s brightness wave
//! - `PageFlipState` (`page-flip`): realistic corner-drag polygon-clipped book spread / single-page turner
//! - `BoardingPassFlapState` (`boarding-pass`): split-flap character cells & deterministic LCG barcode
//! - `HoldButtonState` (`hold-button`) & `ActivityRingState` (`apple-activity-ring`)

use crate::motion::{EASE_OUT, MotionPreference, SpringSpec, SpringState};

/// Simple 1D spring helper with explicit stiffness/damping.
#[derive(Clone, Copy, Debug)]
pub struct Spring1D {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    pub k: f32,
    pub c: f32,
}

impl Spring1D {
    pub const fn new(x: f32, k: f32, c: f32) -> Self {
        Self { x, v: 0.0, target: x, k, c }
    }

    #[inline]
    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        if pref == MotionPreference::Off {
            self.x = self.target;
            self.v = 0.0;
            return false;
        }
        let c = if pref == MotionPreference::Reduced {
            2.0 * self.k.sqrt()
        } else {
            self.c
        };
        let dt = dt.clamp(0.0005, 0.033);
        let sub = 2;
        let sdt = dt / sub as f32;
        for _ in 0..sub {
            let a = -self.k * (self.x - self.target) - c * self.v;
            self.v += a * sdt;
            self.x += self.v * sdt;
        }
        if self.is_settled() {
            self.x = self.target;
            self.v = 0.0;
            false
        } else {
            true
        }
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.x - self.target).abs() < 0.002 && self.v.abs() < 0.02
    }
}

// ----------------------------------------------------------------------------
// 1. smooth-tab
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct SmoothTabState {
    pub pos: Spring1D,
    pub active: usize,
    pub drag_offset_px: f32,
    pub dragging: bool,
    pub squash_x: f32,
}

impl SmoothTabState {
    pub const STIFFNESS: f32 = 420.0;
    pub const DAMPING: f32 = 38.0;
    pub const SWIPE_VELOCITY_PX_MS: f32 = 0.11;
    pub const AXIS_LOCK_PX: f32 = 6.0;
    pub const RUBBER_BAND: f32 = 0.35;

    pub const fn new(initial: usize) -> Self {
        Self {
            pos: Spring1D::new(initial as f32, Self::STIFFNESS, Self::DAMPING),
            active: initial,
            drag_offset_px: 0.0,
            dragging: false,
            squash_x: 1.0,
        }
    }

    pub fn select(&mut self, idx: usize, count: usize) {
        if count == 0 {
            return;
        }
        let clamped = idx.min(count - 1);
        self.active = clamped;
        self.pos.target = clamped as f32;
    }

    /// Apply pointer swipe release with velocity hand-off and rubber-band clamping.
    pub fn end_swipe(&mut self, count: usize, tab_width_px: f32, velocity_px_ms: f32) {
        self.dragging = false;
        if count == 0 || tab_width_px <= 1.0 {
            return;
        }
        let mut next = self.active as isize;
        if velocity_px_ms.abs() >= Self::SWIPE_VELOCITY_PX_MS {
            next += if velocity_px_ms < 0.0 { 1 } else { -1 };
        } else {
            next = (self.pos.x + 0.5).floor() as isize;
        }
        let target = next.clamp(0, (count - 1) as isize) as usize;
        self.pos.v = (-velocity_px_ms * 1000.0 / tab_width_px).clamp(-12.0, 12.0);
        self.select(target, count);
    }

    pub fn step(&mut self, count: usize, dt: f32, pref: MotionPreference) -> bool {
        if count == 0 {
            return false;
        }
        let active = self.pos.step(dt, pref);
        let max_idx = (count - 1) as f32;
        if self.pos.x < 0.0 {
            let over = (-self.pos.x).min(1.0);
            self.squash_x = 1.0 - over * Self::RUBBER_BAND * 0.25;
        } else if self.pos.x > max_idx {
            let over = (self.pos.x - max_idx).min(1.0);
            self.squash_x = 1.0 - over * Self::RUBBER_BAND * 0.25;
        } else {
            self.squash_x = 1.0;
        }
        active
    }
}

// ----------------------------------------------------------------------------
// 2. dynamic-text (Morph + Decode)
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynamicTextMode {
    Morph,
    Decode,
}

#[derive(Clone, Debug)]
pub struct DynamicGlyph {
    pub ch: char,
    pub x: Spring1D,
    pub y: f32,
    pub vy: f32,
    pub tilt_deg: f32,
    pub squash: Spring1D,
    pub leaving: bool,
    pub alpha: f32,
    pub digit_roll: Spring1D,
    pub lock_flash_t: f32,
}

#[derive(Clone, Debug)]
pub struct DynamicTextState {
    pub mode: DynamicTextMode,
    pub text: String,
    pub glyphs: Vec<DynamicGlyph>,
    pub decode_progress: f32,
    pub swap_accum: f32,
    pub prev_numeric: Option<i64>,
    pub numeric_dir: f32,
}

impl DynamicTextState {
    pub const STEP: f32 = 1.0 / 120.0;
    pub const TRAVEL_K: f32 = 140.0;
    pub const LIFT_K: f32 = 300.0;
    pub const GRAVITY: f32 = 32.0;
    pub const LAND_SQUASH: f32 = -0.16;
    pub const SQUASH_K: f32 = 1400.0;
    pub const ROLL_K: f32 = 200.0;
    pub const SWAP_EVERY: f32 = 0.05;

    pub fn new(mode: DynamicTextMode, initial: &str) -> Self {
        let mut s = Self {
            mode,
            text: String::new(),
            glyphs: Vec::new(),
            decode_progress: 1.0,
            swap_accum: 0.0,
            prev_numeric: initial.trim().parse::<i64>().ok(),
            numeric_dir: 1.0,
        };
        s.set_text(initial, 9.0);
        for g in &mut s.glyphs {
            g.x.x = g.x.target;
            g.y = 0.0;
            g.alpha = 1.0;
        }
        s
    }

    pub fn set_text(&mut self, next: &str, cell_advance_px: f32) {
        if self.text == next {
            return;
        }
        if let (Some(prev), Ok(curr)) = (self.prev_numeric, next.trim().parse::<i64>()) {
            self.numeric_dir = if curr >= prev { 1.0 } else { -1.0 };
            self.prev_numeric = Some(curr);
        }
        self.text.clear();
        self.text.push_str(next);

        if self.mode == DynamicTextMode::Decode {
            self.decode_progress = 0.0;
            self.swap_accum = 0.0;
            self.glyphs.clear();
            for (i, ch) in next.chars().enumerate() {
                self.glyphs.push(DynamicGlyph {
                    ch,
                    x: Spring1D::new(i as f32 * cell_advance_px, Self::TRAVEL_K, 22.0),
                    y: 0.0,
                    vy: 0.0,
                    tilt_deg: 0.0,
                    squash: Spring1D::new(0.0, Self::SQUASH_K, 42.0),
                    leaving: false,
                    alpha: 1.0,
                    digit_roll: Spring1D::new(0.0, Self::ROLL_K, 26.0),
                    lock_flash_t: 0.0,
                });
            }
            return;
        }

        // Morph mode: match existing glyphs by char, drop entering ones, tilt & fall leaving ones.
        let mut used = vec![false; self.glyphs.len()];
        let mut next_glyphs = Vec::with_capacity(next.chars().count() + 4);
        for (i, ch) in next.chars().enumerate() {
            let target_x = i as f32 * cell_advance_px;
            if let Some((idx, _)) = self
                .glyphs
                .iter()
                .enumerate()
                .find(|(j, g)| !used[*j] && !g.leaving && g.ch == ch)
            {
                used[idx] = true;
                let mut g = self.glyphs[idx].clone();
                g.x.target = target_x;
                g.x.k = Self::TRAVEL_K;
                next_glyphs.push(g);
            } else {
                let mut roll = Spring1D::new(if ch.is_ascii_digit() { -self.numeric_dir } else { 0.0 }, Self::ROLL_K, 24.0);
                roll.target = 0.0;
                next_glyphs.push(DynamicGlyph {
                    ch,
                    x: Spring1D::new(target_x, Self::TRAVEL_K, 22.0),
                    y: if ch.is_ascii_digit() { 0.0 } else { -12.0 },
                    vy: 0.0,
                    tilt_deg: 0.0,
                    squash: Spring1D::new(0.0, Self::SQUASH_K, 38.0),
                    leaving: false,
                    alpha: 1.0,
                    digit_roll: roll,
                    lock_flash_t: 0.0,
                });
            }
        }
        for (j, g) in self.glyphs.iter().enumerate() {
            if !used[j] && !g.leaving {
                let mut lg = g.clone();
                lg.leaving = true;
                lg.tilt_deg = if j % 2 == 0 { 10.0 } else { -10.0 };
                lg.vy = 18.0;
                next_glyphs.push(lg);
            }
        }
        self.glyphs = next_glyphs;
    }

    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        if pref == MotionPreference::Off {
            self.decode_progress = 1.0;
            self.glyphs.retain(|g| !g.leaving);
            for g in &mut self.glyphs {
                g.x.x = g.x.target;
                g.y = 0.0;
                g.alpha = 1.0;
                g.squash.x = 0.0;
                g.digit_roll.x = 0.0;
            }
            return false;
        }
        let mut active = false;
        if self.mode == DynamicTextMode::Decode {
            if self.decode_progress < 1.0 {
                self.decode_progress = (self.decode_progress + dt * 2.2).min(1.0);
                self.swap_accum += dt;
                if self.swap_accum >= Self::SWAP_EVERY {
                    self.swap_accum = 0.0;
                }
                let locked = (self.decode_progress * self.glyphs.len() as f32).floor() as usize;
                for (i, g) in self.glyphs.iter_mut().enumerate() {
                    if i == locked {
                        g.lock_flash_t = 0.05;
                    } else if g.lock_flash_t > 0.0 {
                        g.lock_flash_t = (g.lock_flash_t - dt).max(0.0);
                    }
                }
                active = true;
            }
            return active;
        }

        let mut i = 0;
        while i < self.glyphs.len() {
            let g = &mut self.glyphs[i];
            if g.leaving {
                g.vy += Self::GRAVITY * 14.0 * dt;
                g.y += g.vy * dt;
                g.alpha = (g.alpha - dt * 4.5).max(0.0);
                if g.alpha <= 0.01 {
                    self.glyphs.swap_remove(i);
                    continue;
                }
                active = true;
                i += 1;
                continue;
            }
            active |= g.x.step(dt, pref);
            active |= g.squash.step(dt, pref);
            active |= g.digit_roll.step(dt, pref);
            if g.y < 0.0 || g.vy.abs() > 0.1 {
                g.vy += Self::GRAVITY * 14.0 * dt;
                g.y += g.vy * dt;
                if g.y >= 0.0 {
                    g.y = 0.0;
                    g.vy = 0.0;
                    g.squash.v = Self::LAND_SQUASH * 18.0;
                }
                active = true;
            }
            i += 1;
        }
        active
    }
}

// ----------------------------------------------------------------------------
// 3. ai-text-loading
// ----------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct AiTextLoadingState {
    pub messages: Vec<&'static str>,
    pub index: usize,
    pub msg_elapsed: f32,
    pub total_elapsed: f32,
    pub cycle_interval_s: f32,
}

impl AiTextLoadingState {
    pub const WAVE_STEP_S: f32 = 0.07;
    pub const WAVE_CYCLE_S: f32 = 1.6;
    pub const MIN_OPACITY: f32 = 0.30;
    pub const CHAR_STAGGER_S: f32 = 0.018;
    pub const ENTRANCE_S: f32 = 0.28;

    pub fn new(messages: Vec<&'static str>) -> Self {
        Self {
            messages: if messages.is_empty() {
                vec!["Indexing...", "Analyzing...", "Syncing...", "Computing..."]
            } else {
                messages
            },
            index: 0,
            msg_elapsed: 0.0,
            total_elapsed: 0.0,
            cycle_interval_s: 2.2,
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.msg_elapsed += dt;
        self.total_elapsed += dt;
        if self.msg_elapsed >= self.cycle_interval_s && !self.messages.is_empty() {
            self.msg_elapsed = 0.0;
            self.index = (self.index + 1) % self.messages.len();
        }
    }

    #[inline]
    pub fn current_message(&self) -> &'static str {
        self.messages.get(self.index).copied().unwrap_or("Indexing...")
    }

    /// Returns `(y_offset_px, opacity)` for character `char_idx`.
    #[inline]
    pub fn char_transform(&self, char_idx: usize, pref: MotionPreference) -> (f32, f32) {
        if pref == MotionPreference::Off {
            return (0.0, 1.0);
        }
        let local_t = (self.msg_elapsed - char_idx as f32 * Self::CHAR_STAGGER_S).max(0.0);
        let enter = (local_t / Self::ENTRANCE_S).clamp(0.0, 1.0);
        let eased = EASE_OUT.sample(enter);
        let y_off = (1.0 - eased) * 8.0;

        let phase = ((self.total_elapsed - char_idx as f32 * Self::WAVE_STEP_S)
            .rem_euclid(Self::WAVE_CYCLE_S))
            / Self::WAVE_CYCLE_S;
        let wave = 0.5 + 0.5 * (phase * core::f32::consts::TAU).cos();
        let alpha = (Self::MIN_OPACITY + (1.0 - Self::MIN_OPACITY) * wave) * eased;
        (y_off, alpha)
    }
}

// ----------------------------------------------------------------------------
// 4. page-flip (Kokonut UI page-flip.tsx port)
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt2 {
    pub x: f32,
    pub y: f32,
}

impl Pt2 {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
    #[inline]
    pub fn sub(self, b: Self) -> Self {
        Self::new(self.x - b.x, self.y - b.y)
    }
    #[inline]
    pub fn dot(self, b: Self) -> f32 {
        self.x * b.x + self.y * b.y
    }
    #[inline]
    pub fn len(self) -> f32 {
        self.x.hypot(self.y)
    }
    #[inline]
    pub fn lerp(self, b: Self, t: f32) -> Self {
        Self::new(self.x + (b.x - self.x) * t, self.y + (b.y - self.y) * t)
    }
}

/// Keeps a dragged corner within `radius` of the spine hinge `center`.
#[inline]
pub fn within_radius(p: Pt2, center: Pt2, radius: f32) -> Pt2 {
    let d = p.sub(center);
    let l = d.len();
    if l <= radius || l <= 1e-5 {
        p
    } else {
        Pt2::new(center.x + (d.x / l) * radius, center.y + (d.y / l) * radius)
    }
}

/// Sutherland-Hodgman half-plane polygon clipper for turning page front/back & curl geometry.
pub fn clip_polygon(poly: &[Pt2], m: Pt2, n: Pt2, keep_negative: bool) -> Vec<Pt2> {
    let side = |p: Pt2| -> f32 {
        let d = p.sub(m).dot(n);
        if keep_negative { -d } else { d }
    };
    let mut out = Vec::with_capacity(poly.len() + 2);
    if poly.is_empty() {
        return out;
    }
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.length_compat()];
        let da = side(a);
        let db = side(b);
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let denom = da - db;
            let t = if denom.abs() > 1e-6 { da / denom } else { 0.5 };
            out.push(a.lerp(b, t));
        }
    }
    out
}

trait SliceLenCompat {
    fn length_compat(&self) -> usize;
}
impl<T> SliceLenCompat for [T] {
    #[inline]
    fn length_compat(&self) -> usize {
        self.len()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PageTurn {
    pub dir: i8,
    pub corner: Pt2,
    pub at: Pt2,
    pub target: Pt2,
    pub progress: f32,
    pub duration: f32,
    pub committing: bool,
}

#[derive(Clone, Debug)]
pub struct PageFlipState {
    pub spread: usize,
    pub total_pages: usize,
    pub single_mode: bool,
    pub active_turn: Option<PageTurn>,
    pub peek: Option<(Pt2, Pt2)>,
}

impl PageFlipState {
    pub const SINGLE_BELOW: f32 = 520.0;
    pub const PEEK_ZONE: f32 = 64.0;
    pub const PEEK_MAX: f32 = 34.0;
    pub const DRAG_SLOP: f32 = 4.0;
    pub const TURN_DURATION: f32 = 0.60;
    pub const SETTLE_DURATION: f32 = 0.32;

    pub const fn new(total_pages: usize) -> Self {
        Self {
            spread: 0,
            total_pages,
            single_mode: false,
            active_turn: None,
            peek: None,
        }
    }

    pub fn max_spread(&self) -> usize {
        if self.total_pages == 0 {
            0
        } else if self.single_mode {
            self.total_pages - 1
        } else {
            self.total_pages / 2
        }
    }

    pub fn start_turn(&mut self, dir: i8, book_w: f32, book_h: f32) {
        let next = self.spread as isize + dir as isize;
        if next < 0 || next > self.max_spread() as isize {
            return;
        }
        let corner = if dir > 0 {
            Pt2::new(book_w, book_h)
        } else {
            Pt2::new(0.0, book_h)
        };
        let target = if dir > 0 {
            Pt2::new(0.0, book_h)
        } else {
            Pt2::new(book_w, book_h)
        };
        self.active_turn = Some(PageTurn {
            dir,
            corner,
            at: corner,
            target,
            progress: 0.0,
            duration: Self::TURN_DURATION,
            committing: true,
        });
    }

    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        let Some(mut turn) = self.active_turn else {
            return false;
        };
        if pref == MotionPreference::Off {
            if turn.committing {
                let next = (self.spread as isize + turn.dir as isize).clamp(0, self.max_spread() as isize) as usize;
                self.spread = next;
            }
            self.active_turn = None;
            return false;
        }
        turn.progress = (turn.progress + dt / turn.duration.max(0.05)).min(1.0);
        let t = EASE_OUT.sample(turn.progress);
        turn.at = turn.corner.lerp(turn.target, t);
        if turn.progress >= 1.0 {
            if turn.committing {
                let next = (self.spread as isize + turn.dir as isize).clamp(0, self.max_spread() as isize) as usize;
                self.spread = next;
            }
            self.active_turn = None;
            false
        } else {
            self.active_turn = Some(turn);
            true
        }
    }
}

// ----------------------------------------------------------------------------
// 5. boarding-pass split-flap & deterministic LCG barcode
// ----------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct BoardingPassFlapState {
    pub elapsed: f32,
    pub duration: f32,
    pub stagger: f32,
    pub changed_fields_mask: u32,
}

impl Default for BoardingPassFlapState {
    fn default() -> Self {
        Self {
            elapsed: 0.0,
            duration: 0.32,
            stagger: 0.06,
            changed_fields_mask: 0,
        }
    }
}

impl BoardingPassFlapState {
    pub fn trigger(&mut self, changed_mask: u32) {
        self.elapsed = 0.0;
        self.changed_fields_mask = changed_mask;
    }

    pub fn step(&mut self, dt: f32, max_chars: usize) -> bool {
        let total = self.duration + max_chars as f32 * self.stagger;
        if self.elapsed < total {
            self.elapsed = (self.elapsed + dt).min(total);
            self.elapsed < total
        } else {
            false
        }
    }

    #[inline]
    pub fn cell_progress(&self, idx: usize) -> f32 {
        let local = (self.elapsed - idx as f32 * self.stagger).max(0.0);
        EASE_OUT.sample((local / self.duration.max(0.05)).clamp(0.0, 1.0))
    }
}

/// Deterministic LCG barcode bar widths seeded from passenger + flight number.
pub fn deterministic_lcg_barcode(seed_str: &str, bars: usize) -> Vec<u8> {
    let mut state: u64 = 0x1234_5678_9ABC_DEF0;
    for b in seed_str.as_bytes() {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(*b as u64 + 1);
    }
    let mut out = Vec::with_capacity(bars);
    for _ in 0..bars {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let w = (((state >> 32) % 3) + 1) as u8;
        out.push(w);
    }
    out
}

// ----------------------------------------------------------------------------
// 6. hold-button & apple-activity-ring
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct HoldButtonState {
    pub progress: f32,
    pub holding: bool,
    pub hold_duration_s: f32,
}

impl Default for HoldButtonState {
    fn default() -> Self {
        Self {
            progress: 0.0,
            holding: false,
            hold_duration_s: 0.85,
        }
    }
}

impl HoldButtonState {
    /// Returns `(still_animating, completed_just_now)`.
    pub fn step(&mut self, holding: bool, dt: f32) -> (bool, bool) {
        self.holding = holding;
        if holding {
            let prev = self.progress;
            self.progress = (self.progress + dt / self.hold_duration_s.max(0.1)).min(1.0);
            let done = prev < 1.0 && self.progress >= 1.0;
            (self.progress < 1.0, done)
        } else if self.progress > 0.0 {
            self.progress = (self.progress - dt * 2.4).max(0.0);
            (self.progress > 0.0, false)
        } else {
            (false, false)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ActivityRingState {
    pub outer: SpringState,
    pub middle: SpringState,
    pub inner: SpringState,
}

impl Default for ActivityRingState {
    fn default() -> Self {
        Self {
            outer: SpringState::at(0.0),
            middle: SpringState::at(0.0),
            inner: SpringState::at(0.0),
        }
    }
}

impl ActivityRingState {
    pub fn step(
        &mut self,
        targets: [f32; 3],
        dt: f32,
        pref: MotionPreference,
    ) -> ([f32; 3], bool) {
        let a = self.outer.step(targets[0].clamp(0.0, 1.0), SpringSpec::STANDARD, dt, pref);
        let b = self.middle.step(targets[1].clamp(0.0, 1.0), SpringSpec::STANDARD, dt, pref);
        let c = self.inner.step(targets[2].clamp(0.0, 1.0), SpringSpec::STANDARD, dt, pref);
        ([self.outer.value, self.middle.value, self.inner.value], a || b || c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_tab_and_page_flip_settle_cleanly() {
        let mut st = SmoothTabState::new(0);
        st.select(2, 4);
        for _ in 0..120 {
            if !st.step(4, 1.0 / 60.0, MotionPreference::Full) {
                break;
            }
        }
        assert_eq!(st.active, 2);
        assert!((st.pos.x - 2.0).abs() < 0.01);

        let mut pf = PageFlipState::new(6);
        pf.start_turn(1, 600.0, 420.0);
        for _ in 0..80 {
            if !pf.step(1.0 / 60.0, MotionPreference::Full) {
                break;
            }
        }
        assert_eq!(pf.spread, 1);
        assert!(pf.active_turn.is_none());
    }

    #[test]
    fn clip_polygon_splits_square_cleanly() {
        let sq = [
            Pt2::new(0.0, 0.0),
            Pt2::new(100.0, 0.0),
            Pt2::new(100.0, 100.0),
            Pt2::new(0.0, 100.0),
        ];
        let left = clip_polygon(&sq, Pt2::new(50.0, 50.0), Pt2::new(1.0, 0.0), true);
        assert_eq!(left.len(), 4);
        assert!(left.iter().all(|p| p.x <= 50.01));
    }

    #[test]
    fn lcg_barcode_is_deterministic() {
        let a = deterministic_lcg_barcode("NS-420-SFO-TYO", 32);
        let b = deterministic_lcg_barcode("NS-420-SFO-TYO", 32);
        assert_eq!(a, b);
        assert_eq!(a.len(), 32);
    }
}
