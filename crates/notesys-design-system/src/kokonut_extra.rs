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

// ================================================================================================
// `flick-card` — exact port of Kokonut UI "Flick Card" v2.0.0
// Original: @dorianbaffier, https://kokonutui.com, github.com/kokonut-labs/kokonutui (MIT License).
// Same constants, spring, release projection, slop, sampling window and CSS hover-tilt easing.
// ================================================================================================

/// Degrees of turn per px of drag.
pub const FLICK_DEG_PER_PX: f32 = 0.6;
/// Spring that lands the card on a face, in degrees and seconds.
pub const FLICK_STIFFNESS: f32 = 170.0;
pub const FLICK_DAMPING: f32 = 20.0;
/// How far ahead (in seconds of release velocity) the landing face is picked.
pub const FLICK_PROJECTION: f32 = 0.22;
/// A release faster than this (deg/s) always turns at least one face.
pub const FLICK_SPEED: f32 = 450.0;
/// Never spin more than this many half turns from one flick.
pub const FLICK_MAX_HALF_TURNS: f32 = 6.0;
/// Movement below this (px) is a click, not a drag.
pub const FLICK_DRAG_SLOP: f32 = 4.0;
/// How far the card lifts toward the viewer at 90°, in px.
pub const FLICK_LIFT: f32 = 36.0;
/// Hover pre-tilt toward the pointer, in degrees.
pub const FLICK_TILT: f32 = 6.0;
/// Card thickness: stacked slices between the two faces.
pub const FLICK_THICKNESS: f32 = 6.0;
pub const FLICK_SLICES: usize = 7;
pub const FLICK_SUBSTEP: f32 = 1.0 / 240.0;
/// Release velocity is read from the last this-many ms of the drag.
pub const FLICK_VELOCITY_WINDOW_MS: f64 = 80.0;
/// CSS perspective of the card root, in px.
pub const FLICK_PERSPECTIVE: f32 = 1100.0;
/// Hover tilt transition: `duration-500 ease-[cubic-bezier(0.23,1,0.32,1)]`.
pub const FLICK_TILT_DURATION_S: f64 = 0.5;
pub const FLICK_TILT_EASE: [f32; 4] = [0.23, 1.0, 0.32, 1.0];

/// Z depth of each edge slice: `-THICKNESS / 2 + THICKNESS * (i + 0.5) / SLICES`.
#[inline]
pub fn flick_slice_depth(i: usize) -> f32 {
    -FLICK_THICKNESS / 2.0 + FLICK_THICKNESS * (i as f32 + 0.5) / FLICK_SLICES as f32
}

/// JavaScript `Math.round` (halves round toward +∞), so `-90°` lands exactly like the original.
#[inline]
fn js_round(x: f32) -> f32 {
    (x + 0.5).floor()
}

/// `sideOf`: true when `angle` shows the back face.
#[inline]
pub fn flick_side_of(angle: f32) -> bool {
    (js_round(angle / 180.0) as i64).rem_euclid(2) == 1
}

/// `nearestFace`: the closest multiple of 180°.
#[inline]
pub fn flick_nearest_face(angle: f32) -> f32 {
    js_round(angle / 180.0) * 180.0
}

/// `"y"` spins left and right like a coin, `"x"` tumbles top over bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FlickAxis {
    #[default]
    Y,
    X,
}

/// What a pointer move did to the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlickMove {
    /// This pointer does not hold the card: the caller applies the hover tilt instead.
    NotHeld,
    /// Still inside the drag slop: nothing moves yet.
    WithinSlop,
    /// The drag just began: the caller resets the hover tilt to flat.
    DragStarted,
    /// The card follows the pointer one to one.
    Dragged,
}

/// Everything the renderer derives from the angle (the original `render()`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlickPose {
    pub angle: f32,
    pub sin: f32,
    pub turn: f32,
    pub facing: f32,
    /// `translateZ(turn * LIFT)`.
    pub lift: f32,
    /// Floor shadow `scale(narrow, soft)` (axis y) and opacity.
    pub shadow_narrow: f32,
    pub shadow_soft: f32,
    pub shadow_opacity: f32,
    /// Light band opacity and shade opacity.
    pub band_opacity: f32,
    pub shade_opacity: f32,
    /// Light band shift as a fraction of its own size (`sin * 140%`).
    pub band_shift: f32,
    pub back_visible: bool,
}

/// The card's spring and pointer simulation (`Sim` in the original), GUI-independent.
#[derive(Clone, Copy, Debug)]
pub struct FlickCardSim {
    pub angle: f32,
    pub velocity: f32,
    pub target: f32,
    /// The spring is animating (`raf != 0`).
    pub running: bool,
    /// The first frame after `settle()` only stamps the clock, like `s.last = performance.now()`.
    fresh: bool,
    /// A pointer holds the card (`pointerId !== null`).
    pub held: bool,
    pub dragging: bool,
    start_x: f32,
    start_y: f32,
    start_angle: f32,
    samples: [(f64, f32); 8],
    sample_len: u8,
    /// The side the card reports (`isFlipped`).
    pub flipped: bool,
    /// Controlled cards only ask for a turn; `follow()` applies the parent's answer.
    pub controlled: bool,
}

impl Default for FlickCardSim {
    fn default() -> Self {
        Self::new(false)
    }
}

impl FlickCardSim {
    pub const fn new(flipped: bool) -> Self {
        let angle = if flipped { 180.0 } else { 0.0 };
        Self {
            angle,
            velocity: 0.0,
            target: angle,
            running: false,
            fresh: false,
            held: false,
            dragging: false,
            start_x: 0.0,
            start_y: 0.0,
            start_angle: 0.0,
            samples: [(0.0, 0.0); 8],
            sample_len: 0,
            flipped,
            controlled: false,
        }
    }

    /// Advance the spring by one frame. Returns true while it still needs frames.
    pub fn step(&mut self, frame_dt: f32) -> bool {
        if !self.running || self.dragging {
            return false;
        }
        if self.fresh {
            self.fresh = false;
            return true;
        }
        let dt = frame_dt.clamp(0.0, 0.05);
        let n = (dt / FLICK_SUBSTEP).ceil().max(1.0) as usize;
        let h = dt / n as f32;
        for _ in 0..n {
            let force = -FLICK_STIFFNESS * (self.angle - self.target) - FLICK_DAMPING * self.velocity;
            self.velocity += force * h;
            self.angle += self.velocity * h;
        }
        if (self.angle - self.target).abs() < 0.05 && self.velocity.abs() < 0.5 {
            // Settled: park on 0 or 180 so the numbers never grow, then sleep.
            self.park();
            self.running = false;
            return false;
        }
        true
    }

    fn park(&mut self) {
        self.target = if flick_side_of(self.target) { 180.0 } else { 0.0 };
        self.angle = self.target;
        self.velocity = 0.0;
    }

    fn settle(&mut self, reduce_motion: bool) {
        if reduce_motion {
            // Reduced motion: no spin, land on the face at once.
            self.running = false;
            self.fresh = false;
            self.park();
            return;
        }
        if !self.running {
            self.running = true;
            self.fresh = true;
        }
    }

    /// Point the spring at a face. Returns `Some(side)` when this turns the card over.
    pub fn aim(&mut self, target: f32, reduce_motion: bool) -> Option<bool> {
        self.target = target;
        let next = flick_side_of(target);
        let changed = if next != self.flipped {
            if !self.controlled {
                self.flipped = next;
            }
            Some(next)
        } else {
            None
        };
        self.settle(reduce_motion);
        changed
    }

    /// Turn one face in `direction` (+1 or -1) from where the card is heading.
    pub fn flip_by(&mut self, direction: f32, reduce_motion: bool) -> Option<bool> {
        self.aim(flick_nearest_face(self.target) + 180.0 * direction, reduce_motion)
    }

    /// Controlled cards: follow the parent's `flipped` when it disagrees with where the card lands,
    /// swinging a refused turn back the way it came.
    pub fn follow(&mut self, flipped: bool, reduce_motion: bool) {
        self.flipped = flipped;
        if self.dragging || flick_side_of(self.target) == flipped {
            return;
        }
        let face = flick_nearest_face(self.angle);
        self.target = if flick_side_of(face) == flipped {
            face
        } else {
            face + if self.angle < face { -180.0 } else { 180.0 }
        };
        self.settle(reduce_motion);
    }

    fn push_sample(&mut self, t_ms: f64, angle: f32) {
        let len = self.sample_len as usize;
        if len < self.samples.len() {
            self.samples[len] = (t_ms, angle);
            self.sample_len += 1;
        } else {
            self.samples.copy_within(1.., 0);
            self.samples[len - 1] = (t_ms, angle);
        }
    }

    /// Primary button down on the card. One pointer at a time: a second one is ignored.
    pub fn pointer_down(&mut self, x: f32, y: f32, t_ms: f64) -> bool {
        if self.held {
            return false;
        }
        self.held = true;
        self.start_x = x;
        self.start_y = y;
        self.start_angle = self.angle;
        self.dragging = false;
        self.sample_len = 0;
        self.push_sample(t_ms, self.angle);
        true
    }

    pub fn pointer_move(&mut self, x: f32, y: f32, t_ms: f64, axis: FlickAxis) -> FlickMove {
        if !self.held {
            return FlickMove::NotHeld;
        }
        let dx = x - self.start_x;
        let dy = y - self.start_y;
        let mut result = FlickMove::Dragged;
        if !self.dragging {
            if dx.hypot(dy) < FLICK_DRAG_SLOP {
                return FlickMove::WithinSlop;
            }
            self.dragging = true;
            self.running = false;
            self.fresh = false;
            self.velocity = 0.0;
            result = FlickMove::DragStarted;
        }
        // One to one: the card stays under the finger.
        self.angle = self.start_angle + if axis == FlickAxis::Y { dx } else { -dy } * FLICK_DEG_PER_PX;
        self.push_sample(t_ms, self.angle);
        result
    }

    /// Release (or cancel) the holding pointer. `pushed` says whether the press landed on the half
    /// that a click pushes away (right half for `y`, top half for `x`). Returns `Some(side)` on a turn.
    pub fn pointer_up(&mut self, t_ms: f64, cancelled: bool, pushed: bool, reduce_motion: bool) -> Option<bool> {
        if !self.held {
            return None;
        }
        self.held = false;
        if !self.dragging {
            if cancelled {
                return None;
            }
            // A click pushes the half you pressed away from you.
            return self.flip_by(if pushed { 1.0 } else { -1.0 }, reduce_motion);
        }
        self.dragging = false;
        let velocity = if cancelled { 0.0 } else { self.release_velocity(t_ms) };
        let from = flick_nearest_face(self.start_angle);
        let mut target = flick_nearest_face(self.angle + velocity * FLICK_PROJECTION);
        if velocity.abs() > FLICK_SPEED && target == from {
            target = from + 180.0 * velocity.signum();
        }
        let limit = FLICK_MAX_HALF_TURNS * 180.0;
        target = target.clamp(from - limit, from + limit);
        self.velocity = velocity;
        self.aim(target, reduce_motion)
    }

    /// Degrees per second over the last `VELOCITY_WINDOW` ms of the drag.
    pub fn release_velocity(&self, now_ms: f64) -> f32 {
        let len = self.sample_len as usize;
        let Some(&last) = self.samples[..len].last() else {
            return 0.0;
        };
        if now_ms - last.0 > FLICK_VELOCITY_WINDOW_MS {
            return 0.0;
        }
        let Some(&first) = self.samples[..len].iter().find(|p| last.0 - p.0 <= FLICK_VELOCITY_WINDOW_MS) else {
            return 0.0;
        };
        if last.0 <= first.0 {
            return 0.0;
        }
        ((f64::from(last.1 - first.1) / (last.0 - first.0)) * 1000.0) as f32
    }

    pub fn back_visible(&self) -> bool {
        flick_side_of(self.angle)
    }

    pub fn pose(&self) -> FlickPose {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let turn = sin.abs();
        let facing = cos.abs();
        FlickPose {
            angle: self.angle,
            sin,
            turn,
            facing,
            lift: turn * FLICK_LIFT,
            shadow_narrow: 0.16 + 0.84 * facing,
            shadow_soft: 1.0 - turn * 0.12,
            shadow_opacity: 1.0 - turn * 0.45,
            band_opacity: turn * 0.12,
            shade_opacity: turn * 0.14,
            band_shift: sin * 1.4,
            back_visible: flick_side_of(self.angle),
        }
    }
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` timing function evaluated at progress `t` (0..=1).
pub fn css_cubic_bezier(curve: [f32; 4], t: f32) -> f32 {
    let [x1, y1, x2, y2] = curve;
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return t;
    }
    let bez = |p1: f32, p2: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * p1 + 3.0 * u * s * s * p2 + s * s * s
    };
    let dbez = |p1: f32, p2: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * p1 + 6.0 * u * s * (p2 - p1) + 3.0 * s * s * (1.0 - p2)
    };
    // Newton first (fast), bisection as the fallback, as browsers do.
    let mut s = t;
    for _ in 0..8 {
        let err = bez(x1, x2, s) - t;
        if err.abs() < 1e-6 {
            return bez(y1, y2, s);
        }
        let d = dbez(x1, x2, s);
        if d.abs() < 1e-6 {
            break;
        }
        s -= err / d;
    }
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    s = t;
    for _ in 0..32 {
        let x = bez(x1, x2, s);
        if (x - t).abs() < 1e-6 {
            break;
        }
        if x < t {
            lo = s;
        } else {
            hi = s;
        }
        s = 0.5 * (lo + hi);
    }
    bez(y1, y2, s)
}

/// The hover pre-tilt with its CSS transition: every new target restarts a 500 ms
/// `cubic-bezier(0.23,1,0.32,1)` ease from wherever the tilt currently is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlickTilt {
    from: [f32; 2],
    to: [f32; 2],
    start_s: f64,
}

impl FlickTilt {
    /// Aim the tilt at normalized pointer `(x, y)` in -1..=1 (0,0 = flat).
    pub fn set(&mut self, x: f32, y: f32, now_s: f64, reduce_motion: bool) {
        if self.to == [x, y] {
            return;
        }
        self.from = if reduce_motion { [x, y] } else { self.value(now_s) };
        self.to = [x, y];
        self.start_s = now_s;
    }

    /// Current normalized tilt.
    pub fn value(&self, now_s: f64) -> [f32; 2] {
        let p = ((now_s - self.start_s) / FLICK_TILT_DURATION_S).clamp(0.0, 1.0) as f32;
        let e = css_cubic_bezier(FLICK_TILT_EASE, p);
        [self.from[0] + (self.to[0] - self.from[0]) * e, self.from[1] + (self.to[1] - self.from[1]) * e]
    }

    /// `(rotateX, rotateY)` in degrees: `rotateX(-y * TILT) rotateY(x * TILT)`.
    pub fn degrees(&self, now_s: f64) -> (f32, f32) {
        let [x, y] = self.value(now_s);
        (-y * FLICK_TILT, x * FLICK_TILT)
    }

    pub fn animating(&self, now_s: f64) -> bool {
        self.from != self.to && now_s - self.start_s < FLICK_TILT_DURATION_S
    }
}

/// The deterministic QR-like code: three finder squares and seeded modules (`buildQrPath`).
/// Bit `x` of row `y` is set when module (x, y) is dark.
pub fn flick_qr_rows(seed: u32) -> [u32; 21] {
    const SIZE: usize = 21;
    let mut state = u64::from(seed);
    let mut random = || {
        state = (state * 16_807) % 2_147_483_647;
        state as f64 / 2_147_483_647.0
    };
    let far = SIZE - 7;
    let in_finder = |x: usize, y: usize| (x < 8 && y < 8) || (x + 1 >= far && y < 8) || (x < 8 && y + 1 >= far);
    let finder_cell = |x: usize, y: usize| {
        let fx = if x >= far { x - far } else { x };
        let fy = if y >= far { y - far } else { y };
        if fx > 6 || fy > 6 {
            return false;
        }
        fx.abs_diff(3).max(fy.abs_diff(3)) != 2
    };
    let mut rows = [0_u32; SIZE];
    for (y, row) in rows.iter_mut().enumerate() {
        for x in 0..SIZE {
            let on = if in_finder(x, y) { finder_cell(x, y) } else { random() > 0.52 };
            if on {
                *row |= 1 << x;
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flick_card_matches_the_original_rules() {
        // JS rounding: -90° rounds toward +∞ (front), 90° to the back.
        assert!(!flick_side_of(-90.0));
        assert!(flick_side_of(90.0));
        assert!(flick_side_of(-180.0));
        assert_eq!(flick_nearest_face(-90.0), 0.0);
        assert!((flick_slice_depth(0) - (-3.0 + 3.0 / 7.0)).abs() < 1e-6);
        assert!((flick_slice_depth(6) - (3.0 - 3.0 / 7.0)).abs() < 1e-6);
        assert!((flick_slice_depth(3)).abs() < 1e-6, "the middle slice sits at z = 0");

        // A click on the right half pushes it away: one face forward, then it settles parked at 180.
        let mut sim = FlickCardSim::new(false);
        assert!(sim.pointer_down(200.0, 100.0, 0.0));
        assert_eq!(sim.pointer_move(202.0, 101.0, 10.0, FlickAxis::Y), FlickMove::WithinSlop);
        assert_eq!(sim.pointer_up(20.0, false, true, false), Some(true));
        assert_eq!(sim.target, 180.0);
        let mut frames = 0;
        while sim.step(1.0 / 60.0) {
            frames += 1;
            assert!(frames < 600, "the spring must settle");
        }
        assert_eq!((sim.angle, sim.velocity, sim.flipped), (180.0, 0.0, true));
        // A click on the left half turns it back the other way: 180 → 0 via -180 parking.
        sim.pointer_down(10.0, 10.0, 1000.0);
        assert_eq!(sim.pointer_up(1010.0, false, false, false), Some(false));
        assert_eq!(sim.target, 0.0);

        // A slow drag past 90° lands on the back; a fast short flick always turns one face.
        let mut sim = FlickCardSim::new(false);
        sim.pointer_down(0.0, 0.0, 0.0);
        assert_eq!(sim.pointer_move(5.0, 0.0, 16.0, FlickAxis::Y), FlickMove::DragStarted);
        for i in 2..=10 {
            sim.pointer_move(i as f32 * 20.0, 0.0, 400.0 + f64::from(i) * 100.0, FlickAxis::Y);
        }
        assert!((sim.angle - 120.0).abs() < 1e-3);
        assert_eq!(sim.pointer_up(2000.0, false, true, false), Some(true), "held still: velocity 0, nearest face 180");
        let mut sim = FlickCardSim::new(false);
        sim.pointer_down(0.0, 0.0, 0.0);
        sim.pointer_move(10.0, 0.0, 10.0, FlickAxis::Y);
        sim.pointer_move(20.0, 0.0, 20.0, FlickAxis::Y);
        let v = sim.release_velocity(20.0);
        assert!((v - 600.0).abs() < 1.0, "6° in 10 ms = 600°/s, got {v}");
        assert_eq!(sim.pointer_up(20.0, false, true, false), Some(true));
        assert_eq!(sim.target, 180.0);
        // Cancelled drags never fling.
        let mut sim = FlickCardSim::new(false);
        sim.pointer_down(0.0, 0.0, 0.0);
        sim.pointer_move(30.0, 0.0, 10.0, FlickAxis::Y);
        assert_eq!(sim.pointer_up(11.0, true, true, false), None);
        assert_eq!(sim.target, 0.0);
        // Huge flings are capped at six half turns.
        let mut sim = FlickCardSim::new(false);
        sim.pointer_down(0.0, 0.0, 0.0);
        sim.pointer_move(10.0, 0.0, 1.0, FlickAxis::Y);
        sim.pointer_move(4000.0, 0.0, 2.0, FlickAxis::Y);
        sim.pointer_up(2.0, false, true, false);
        assert!(sim.target <= 1080.0);

        // Reduced motion lands at once; controlled cards swing a refused turn back.
        let mut sim = FlickCardSim::new(false);
        sim.flip_by(1.0, true);
        assert_eq!((sim.angle, sim.running), (180.0, false));
        let mut sim = FlickCardSim::new(false);
        sim.controlled = true;
        assert_eq!(sim.flip_by(1.0, false), Some(true));
        assert!(!sim.flipped, "a controlled card only asks");
        sim.step(1.0 / 60.0);
        sim.step(1.0 / 60.0);
        sim.follow(false, false);
        assert_eq!(sim.target, 0.0);
    }

    #[test]
    fn flick_tilt_easing_and_qr_are_deterministic() {
        assert_eq!(css_cubic_bezier(FLICK_TILT_EASE, 0.0), 0.0);
        assert_eq!(css_cubic_bezier(FLICK_TILT_EASE, 1.0), 1.0);
        let mid = css_cubic_bezier(FLICK_TILT_EASE, 0.5);
        assert!(mid > 0.85 && mid < 1.0, "ease-out-quint-like curve, got {mid}");
        assert!((css_cubic_bezier([0.0, 0.0, 1.0, 1.0], 0.3) - 0.3).abs() < 1e-4, "linear stays linear");

        let mut tilt = FlickTilt::default();
        tilt.set(1.0, -1.0, 0.0, false);
        assert!(tilt.animating(0.25));
        assert!(!tilt.animating(0.5));
        assert_eq!(tilt.degrees(1.0), (6.0, 6.0));
        tilt.set(0.0, 0.0, 1.0, true);
        assert_eq!(tilt.value(1.0), [0.0, 0.0]);

        let rows = flick_qr_rows(4182);
        assert_eq!(rows, flick_qr_rows(4182));
        // Finder pattern rows: 1111111 at the top-left and top-right corners.
        assert_eq!(rows[0] & 0x7F, 0x7F);
        assert_eq!((rows[0] >> 14) & 0x7F, 0x7F);
        assert_eq!(rows[1] & 0x7F, 0b100_0001);
        assert_eq!(rows[7] & 0xFF, 0, "separator row");
        assert_ne!(rows, flick_qr_rows(77));
    }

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
