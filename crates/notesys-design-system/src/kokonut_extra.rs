//! Extended Kokonut UI (`kokonut-labs/kokonutui`) continuous-velocity physics & state machines.
//!
//! Zero-dependency, zero-allocation pure-Rust state machines for:
//! - `Spring2D`: coupled 2D spring (magnetic hover, 3D tilt, popover origin, drag hand-off)
//! - `StatusIslandState` (`status-island`), `SaveStatusState` (`save-status`)
//! - `SlideToConfirmState` (`slide-to-confirm`), `CardFlipState` (`card-flip`), `CardStackState` (`card-stack`)
//! - `DetentDialState` (`detent-dial`), `SpoilerState` (`spoiler-text`), `ClipTrimmerState` (`clip-trimmer`)
//! - `ActivityTerrainData` (`activity-terrain`), `ScrollIndexState` (`scroll-index`)

use crate::kokonut::Spring1D;
use crate::motion::MotionPreference;

/// Coupled 2D spring for magnetic hover, 3D tilt, and velocity-preserving drags.
#[derive(Clone, Copy, Debug)]
pub struct Spring2D {
    pub x: Spring1D,
    pub y: Spring1D,
}

impl Spring2D {
    pub const fn new(x: f32, y: f32, k: f32, c: f32) -> Self {
        Self {
            x: Spring1D::new(x, k, c),
            y: Spring1D::new(y, k, c),
        }
    }

    #[inline]
    pub fn set_target(&mut self, tx: f32, ty: f32) {
        self.x.target = tx;
        self.y.target = ty;
    }

    #[inline]
    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        let a = self.x.step(dt, pref);
        let b = self.y.step(dt, pref);
        a || b
    }
}

/// `status-island` modes with spring-morphed dimensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandMode {
    Compact,
    Saving,
    Saved,
    Recording,
    Flight,
}

impl IslandMode {
    #[inline]
    pub const fn target_size(self) -> [f32; 2] {
        match self {
            Self::Compact => [136.0, 28.0],
            Self::Saving => [164.0, 30.0],
            Self::Saved => [148.0, 30.0],
            Self::Recording => [216.0, 32.0],
            Self::Flight => [232.0, 32.0],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StatusIslandState {
    pub mode: IslandMode,
    pub size: Spring2D,
}

impl Default for StatusIslandState {
    fn default() -> Self {
        let [w, h] = IslandMode::Compact.target_size();
        Self {
            mode: IslandMode::Compact,
            size: Spring2D::new(w, h, 420.0, 36.0),
        }
    }
}

impl StatusIslandState {
    pub fn set_mode(&mut self, mode: IslandMode) {
        if self.mode != mode {
            self.mode = mode;
            let [w, h] = mode.target_size();
            self.size.set_target(w, h);
        }
    }

    #[inline]
    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        self.size.step(dt, pref)
    }
}

/// `save-status` / `save-button` state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SavePhase {
    #[default]
    Clean,
    Dirty,
    Saving,
    Saved,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SaveStatusState {
    pub phase: SavePhase,
    pub timer_s: f32,
}

impl SaveStatusState {
    pub fn sync(&mut self, dirty: bool, saving: bool, dt: f32) -> bool {
        if saving {
            self.phase = SavePhase::Saving;
            self.timer_s = 0.0;
            return true;
        }
        if dirty {
            self.phase = SavePhase::Dirty;
            self.timer_s = 0.0;
            return false;
        }
        if self.phase == SavePhase::Saving {
            self.phase = SavePhase::Saved;
            self.timer_s = 1.8;
            return true;
        }
        if self.phase == SavePhase::Saved {
            self.timer_s = (self.timer_s - dt).max(0.0);
            if self.timer_s <= 0.0 {
                self.phase = SavePhase::Clean;
                return false;
            }
            return true;
        }
        false
    }
}

/// `slide-to-confirm`: drag progress `[0.0..1.0]` with spring snap-back below `0.85`.
#[derive(Clone, Copy, Debug)]
pub struct SlideToConfirmState {
    pub pos: Spring1D,
    pub dragging: bool,
    pub confirmed: bool,
}

impl Default for SlideToConfirmState {
    fn default() -> Self {
        Self {
            pos: Spring1D::new(0.0, 380.0, 32.0),
            dragging: false,
            confirmed: false,
        }
    }
}

impl SlideToConfirmState {
    pub const THRESHOLD: f32 = 0.85;

    pub fn drag(&mut self, normalized_x: f32) {
        self.dragging = true;
        let clamped = normalized_x.clamp(0.0, 1.0);
        self.pos.x = clamped;
        self.pos.target = clamped;
    }

    /// Release drag. Returns `true` if confirmed on this release.
    pub fn release(&mut self) -> bool {
        self.dragging = false;
        if self.pos.x >= Self::THRESHOLD {
            self.pos.target = 1.0;
            self.confirmed = true;
            true
        } else {
            self.pos.target = 0.0;
            false
        }
    }

    pub fn reset(&mut self) {
        self.confirmed = false;
        self.dragging = false;
        self.pos.target = 0.0;
    }

    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        if self.dragging {
            false
        } else {
            self.pos.step(dt, pref)
        }
    }
}

/// `card-flip`: 3D perspective card flip `[0.0..PI]`.
#[derive(Clone, Copy, Debug)]
pub struct CardFlipState {
    pub angle: Spring1D,
    pub flipped: bool,
}

impl Default for CardFlipState {
    fn default() -> Self {
        Self {
            angle: Spring1D::new(0.0, 260.0, 26.0),
            flipped: false,
        }
    }
}

impl CardFlipState {
    pub fn toggle(&mut self) {
        self.flipped = !self.flipped;
        self.angle.target = if self.flipped { core::f32::consts::PI } else { 0.0 };
    }

    #[inline]
    pub fn scale_x(&self) -> f32 {
        self.angle.x.cos().abs().max(0.04)
    }

    #[inline]
    pub fn shows_back(&self) -> bool {
        self.angle.x > core::f32::consts::FRAC_PI_2
    }

    #[inline]
    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        self.angle.step(dt, pref)
    }
}

/// `card-stack` / `carousel-cards`: layered deck index + spring offset.
#[derive(Clone, Copy, Debug)]
pub struct CardStackState {
    pub index: usize,
    pub offset: Spring1D,
}

impl Default for CardStackState {
    fn default() -> Self {
        Self {
            index: 0,
            offset: Spring1D::new(0.0, 320.0, 30.0),
        }
    }
}

impl CardStackState {
    pub fn next(&mut self, count: usize) {
        if count > 0 {
            self.index = (self.index + 1) % count;
            self.offset.x = 1.0;
            self.offset.target = 0.0;
        }
    }

    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        self.offset.step(dt, pref)
    }
}

/// `detent-dial`: notched rotary dial with spring snap to nearest detent.
#[derive(Clone, Copy, Debug)]
pub struct DetentDialState {
    pub angle_deg: Spring1D,
    pub step_deg: f32,
}

impl DetentDialState {
    pub fn new(initial_deg: f32, step_deg: f32) -> Self {
        let step = step_deg.max(1.0);
        Self {
            angle_deg: Spring1D::new(initial_deg, 460.0, 34.0),
            step_deg: step,
        }
    }

    pub fn set_raw(&mut self, raw_deg: f32) {
        let snapped = (raw_deg / self.step_deg).round() * self.step_deg;
        self.angle_deg.target = snapped;
    }

    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        self.angle_deg.step(dt, pref)
    }
}

/// `spoiler-text`: tap-to-reveal dissolve progress `[0.0..1.0]`.
#[derive(Clone, Copy, Debug)]
pub struct SpoilerState {
    pub revealed: bool,
    pub progress: Spring1D,
}

impl Default for SpoilerState {
    fn default() -> Self {
        Self {
            revealed: false,
            progress: Spring1D::new(0.0, 300.0, 30.0),
        }
    }
}

impl SpoilerState {
    pub fn toggle(&mut self) {
        self.revealed = !self.revealed;
        self.progress.target = if self.revealed { 1.0 } else { 0.0 };
    }

    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        self.progress.step(dt, pref)
    }
}

/// `clip-trimmer`: dual-handle normalized `[start, end]` range `[0.0..1.0]`.
#[derive(Clone, Copy, Debug)]
pub struct ClipTrimmerState {
    pub start: f32,
    pub end: f32,
    pub playhead: f32,
    pub min_span: f32,
}

impl Default for ClipTrimmerState {
    fn default() -> Self {
        Self {
            start: 0.0,
            end: 1.0,
            playhead: 0.0,
            min_span: 0.05,
        }
    }
}

impl ClipTrimmerState {
    pub fn set_start(&mut self, s: f32) {
        self.start = s.clamp(0.0, (self.end - self.min_span).max(0.0));
        if self.playhead < self.start {
            self.playhead = self.start;
        }
    }

    pub fn set_end(&mut self, e: f32) {
        self.end = e.clamp((self.start + self.min_span).min(1.0), 1.0);
        if self.playhead > self.end {
            self.playhead = self.end;
        }
    }
}

/// `activity-terrain`: 7x12 study/activity heatmap intensity grid (`0..=4`).
#[derive(Clone, Copy, Debug)]
pub struct ActivityTerrainData {
    pub cells: [u8; 84],
}

impl Default for ActivityTerrainData {
    fn default() -> Self {
        Self { cells: [0; 84] }
    }
}

impl ActivityTerrainData {
    pub fn from_counts(notes: usize, backlinks: usize, tasks_done: usize, flight_mins: usize) -> Self {
        let mut cells = [0u8; 84];
        let total = notes + backlinks + tasks_done * 2 + (flight_mins / 15);
        for (i, cell) in cells.iter_mut().enumerate() {
            let hash = ((i as u32).wrapping_mul(2_654_435_761) ^ (total as u32).wrapping_mul(374_761_393)) >> 28;
            let bias = if i >= 72 && total > 0 { 1 } else { 0 };
            *cell = (((hash as usize + bias) % 5) as u8).min(4);
        }
        Self { cells }
    }
}

/// `scroll-index`: normalized scroll position with spring magnification.
#[derive(Clone, Copy, Debug)]
pub struct ScrollIndexState {
    pub norm: Spring1D,
    pub hover_norm: Option<f32>,
}

impl Default for ScrollIndexState {
    fn default() -> Self {
        Self {
            norm: Spring1D::new(0.0, 420.0, 38.0),
            hover_norm: None,
        }
    }
}

impl ScrollIndexState {
    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> bool {
        self.norm.step(dt, pref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_flip_and_slide_to_confirm_settle_cleanly() {
        let mut cf = CardFlipState::default();
        assert!(!cf.shows_back());
        cf.toggle();
        for _ in 0..120 {
            if !cf.step(1.0 / 60.0, MotionPreference::Full) {
                break;
            }
        }
        assert!(cf.shows_back());
        assert!((cf.scale_x() - 1.0).abs() < 0.02);

        let mut sc = SlideToConfirmState::default();
        sc.drag(0.40);
        assert!(!sc.release());
        assert!(!sc.confirmed);
        sc.drag(0.90);
        assert!(sc.release());
        assert!(sc.confirmed);
    }

    #[test]
    fn status_island_and_detent_dial_converge() {
        let mut si = StatusIslandState::default();
        si.set_mode(IslandMode::Recording);
        for _ in 0..100 {
            if !si.step(1.0 / 60.0, MotionPreference::Full) {
                break;
            }
        }
        assert!((si.size.x.x - 216.0).abs() < 0.2);

        let mut dial = DetentDialState::new(0.0, 15.0);
        dial.set_raw(41.0);
        for _ in 0..100 {
            if !dial.step(1.0 / 60.0, MotionPreference::Full) {
                break;
            }
        }
        assert!((dial.angle_deg.x - 45.0).abs() < 0.2);
    }
}
