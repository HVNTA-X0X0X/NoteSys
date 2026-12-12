//! Pen pipeline core: everything about a stylus that does not depend on the operating system.
//!
//! The Windows layer (`pen_win`) turns `WM_POINTER` messages into [`PenPacket`]s. This module
//! turns packets into what the app needs:
//!
//! * [`parse_pointer_flags`]: the `POINTER_FLAG_*` / `PEN_FLAG_*` bits as named states;
//! * [`PressureResponse`]: raw digitizer pressure (up to 4096 levels on AES 2.0) through the
//!   user's response curve, including a custom cubic Bezier;
//! * [`predict`]: where the nib is about to be, so ink can lead the pen by a few milliseconds;
//! * [`BarrelTracker`]: both side buttons with hold, click and double-click bindings;
//! * [`is_palm_contact`]: touch contact size against a palm threshold;
//! * [`PenSession`]: the running state (range, contact, hover, buttons) plus the live telemetry
//!   the calibration panel shows.
//!
//! Keeping this free of Win32 means every rule here is unit-tested on any platform.

use std::collections::VecDeque;

use egui::Pos2;
use serde::{Deserialize, Serialize};

use super::input::PressureCurve;

pub use super::pen_types::*;

// ---- Pressure response -------------------------------------------------------------------------

/// The user's pressure curve. `Custom` uses the cubic Bezier through (0,0), `bezier` and (1,1),
/// with `bezier = [x1, y1, x2, y2]` exactly as in CSS `cubic-bezier()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PressureResponse {
    pub curve: PressureCurve,
    pub bezier: [f32; 4],
    pub enabled: bool,
}

impl Default for PressureResponse {
    fn default() -> Self {
        Self { curve: PressureCurve::Linear, bezier: DEFAULT_BEZIER, enabled: true }
    }
}

/// A gentle ease: close to linear with a slightly soft start.
pub const DEFAULT_BEZIER: [f32; 4] = [0.30, 0.20, 0.70, 0.80];

/// Evaluate the Bezier easing at `x` (0..=1).
pub fn bezier_ease(b: [f32; 4], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let (x1, y1, x2, y2) = (b[0].clamp(0.0, 1.0), b[1].clamp(0.0, 1.0), b[2].clamp(0.0, 1.0), b[3].clamp(0.0, 1.0));
    let cx = |t: f32| 3.0 * (1.0 - t).powi(2) * t * x1 + 3.0 * (1.0 - t) * t * t * x2 + t * t * t;
    let cy = |t: f32| 3.0 * (1.0 - t).powi(2) * t * y1 + 3.0 * (1.0 - t) * t * t * y2 + t * t * t;
    // x(t) is monotonic for x1, x2 in 0..=1, so bisection converges.
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..28 {
        let mid = 0.5 * (lo + hi);
        if cx(mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cy(0.5 * (lo + hi)).clamp(0.0, 1.0)
}

impl PressureResponse {
    /// Map normalised pressure (0..=1) through the curve. Disabled pressure is a constant 0.5 so
    /// strokes have a single width.
    pub fn apply(&self, raw: f32) -> f32 {
        if !self.enabled {
            return 0.5;
        }
        let p = raw.clamp(0.0, 1.0);
        match self.curve {
            PressureCurve::Linear => p,
            PressureCurve::Soft => p.sqrt(),
            PressureCurve::Firm => p * p,
            PressureCurve::Exponential => p.powf(2.5),
            PressureCurve::Custom => bezier_ease(self.bezier, p),
        }
        .clamp(0.0, 1.0)
    }

    /// The curve sampled at `n + 1` points for drawing a graph.
    pub fn sample(&self, n: usize) -> Vec<f32> {
        (0..=n).map(|i| self.apply(i as f32 / n as f32)).collect()
    }
}

// ---- Prediction --------------------------------------------------------------------------------

/// A timestamped position, used for prediction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub pos: [f32; 2],
    pub t_ms: f64,
}

/// Predict where the nib will be `ahead_ms` after the last sample.
///
/// Velocity comes from the last two segments (least squares over three points), acceleration is
/// damped, and the displacement is capped so a sudden stop or reversal never shoots ink far past
/// the pen. Fewer than two samples, or a stale track (> 50 ms gap), predicts nothing.
pub fn predict(history: &[Track], ahead_ms: f32) -> Option<[f32; 2]> {
    if ahead_ms <= 0.0 || history.len() < 2 {
        return None;
    }
    let n = history.len();
    let last = history[n - 1];
    let prev = history[n - 2];
    let dt = (last.t_ms - prev.t_ms) as f32;
    if dt <= 0.0 || dt > 50.0 {
        return None;
    }
    let v_last = [(last.pos[0] - prev.pos[0]) / dt, (last.pos[1] - prev.pos[1]) / dt];
    let v = if n >= 3 {
        let p0 = history[n - 3];
        let dt0 = (prev.t_ms - p0.t_ms) as f32;
        if dt0 > 0.0 && dt0 <= 50.0 {
            let v_prev = [(prev.pos[0] - p0.pos[0]) / dt0, (prev.pos[1] - p0.pos[1]) / dt0];
            // Smooth the velocity, then add a damped share of the acceleration.
            let acc = [(v_last[0] - v_prev[0]) / ((dt + dt0) * 0.5), (v_last[1] - v_prev[1]) / ((dt + dt0) * 0.5)];
            [v_last[0] + acc[0] * dt * 0.35, v_last[1] + acc[1] * dt * 0.35]
        } else {
            v_last
        }
    } else {
        v_last
    };
    let mut d = [v[0] * ahead_ms, v[1] * ahead_ms];
    // Never lead by more than 1.5 recorded segments of travel (direct sqrtss avoids hypot slow path).
    let (sdx, sdy) = (last.pos[0] - prev.pos[0], last.pos[1] - prev.pos[1]);
    let seg = (sdx * sdx + sdy * sdy).sqrt();
    let cap = (seg * 1.5).max(0.0);
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if len > cap && len > 0.0 {
        let k = cap / len;
        d = [d[0] * k, d[1] * k];
    }
    // A reversal (new velocity against the previous one) predicts nothing.
    if n >= 3 {
        let p0 = history[n - 3];
        let before = [prev.pos[0] - p0.pos[0], prev.pos[1] - p0.pos[1]];
        let now = [last.pos[0] - prev.pos[0], last.pos[1] - prev.pos[1]];
        if before[0] * now[0] + before[1] * now[1] < 0.0 {
            return None;
        }
    }
    Some([last.pos[0] + d[0], last.pos[1] + d[1]])
}

// ---- Barrel buttons ----------------------------------------------------------------------------

/// Which physical signal a logical side button reads. Pens differ: the lower button is almost
/// always `Barrel`, the upper is `EraserFlag` on many AES pens and a right/middle click on others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ButtonSource {
    Barrel,
    EraserFlag,
    SecondButton,
    ThirdButton,
}

impl ButtonSource {
    pub const ALL: [ButtonSource; 4] = [ButtonSource::Barrel, ButtonSource::EraserFlag, ButtonSource::SecondButton, ButtonSource::ThirdButton];

    pub fn label(self) -> &'static str {
        match self {
            Self::Barrel => "Barrel switch",
            Self::EraserFlag => "Eraser switch",
            Self::SecondButton => "Right-click",
            Self::ThirdButton => "Middle-click",
        }
    }

    pub fn pressed(self, p: &PenPhysical) -> bool {
        match self {
            Self::Barrel => p.barrel,
            Self::EraserFlag => p.eraser_flag,
            Self::SecondButton => p.second_button,
            Self::ThirdButton => p.third_button,
        }
    }
}

/// What a button (or the eraser end) can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PenAction {
    MomentaryStrokeEraser,
    MomentaryPointEraser,
    SmartLasso,
    PanHand,
    ToggleLastTool,
    CycleFavoriteColors,
    QuickToolRadial,
    LaserPointer,
    Undo,
    Disabled,
}

impl PenAction {
    pub const ALL: [PenAction; 10] = [
        PenAction::MomentaryStrokeEraser,
        PenAction::MomentaryPointEraser,
        PenAction::SmartLasso,
        PenAction::PanHand,
        PenAction::ToggleLastTool,
        PenAction::CycleFavoriteColors,
        PenAction::QuickToolRadial,
        PenAction::LaserPointer,
        PenAction::Undo,
        PenAction::Disabled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::MomentaryStrokeEraser => "Momentary Stroke Eraser",
            Self::MomentaryPointEraser => "Momentary Point Eraser",
            Self::SmartLasso => "Smart Lasso",
            Self::PanHand => "Pan / Hand Tool",
            Self::ToggleLastTool => "Toggle Last Tool",
            Self::CycleFavoriteColors => "Cycle Favorite Colors",
            Self::QuickToolRadial => "Quick-Tool Radial Menu",
            Self::LaserPointer => "Laser Pointer",
            Self::Undo => "Undo",
            Self::Disabled => "Disabled",
        }
    }

    /// Momentary actions switch tool while held and restore the previous tool on release.
    pub fn is_momentary(self) -> bool {
        matches!(self, Self::MomentaryStrokeEraser | Self::MomentaryPointEraser | Self::SmartLasso | Self::PanHand | Self::LaserPointer)
    }
}

/// What one side button does for each gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ButtonBinding {
    /// Press and hold (tip touching or hovering). Momentary actions run while the button is down.
    pub hold: PenAction,
    /// Short press and release.
    pub click: PenAction,
    /// Two short presses in quick succession.
    pub double: PenAction,
}

impl ButtonBinding {
    /// With only a hold action the button reacts the instant it is pressed.
    pub fn hold_only(&self) -> bool {
        self.click == PenAction::Disabled && self.double == PenAction::Disabled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarrelConfig {
    pub sources: [ButtonSource; 2],
    pub buttons: [ButtonBinding; 2],
    /// What the eraser end of the pen does (`Disabled` leaves it to Windows).
    pub eraser_end: PenAction,
    /// Press must be released within this to count as a click.
    pub click_ms: f64,
    /// With both hold and click bound, hold starts after this long.
    pub hold_delay_ms: f64,
    /// Second press within this of the first is a double-click.
    pub double_ms: f64,
    /// Clicks only count while hovering, so a button pressed mid-stroke never fires one.
    pub click_requires_hover: bool,
}

impl Default for BarrelConfig {
    fn default() -> Self {
        Self {
            sources: [ButtonSource::Barrel, ButtonSource::EraserFlag],
            buttons: [
                // Lower barrel: momentary eraser.
                ButtonBinding { hold: PenAction::MomentaryPointEraser, click: PenAction::Disabled, double: PenAction::Disabled },
                // Upper barrel: also an eraser (whole stroke). Nothing is bound to a click, so a
                // press starts erasing at once and a stray tap can never switch tools.
                ButtonBinding { hold: PenAction::MomentaryStrokeEraser, click: PenAction::Disabled, double: PenAction::Disabled },
            ],
            eraser_end: PenAction::MomentaryStrokeEraser,
            click_ms: 250.0,
            hold_delay_ms: 220.0,
            double_ms: 320.0,
            click_requires_hover: true,
        }
    }
}

/// Something the app should do because of a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarrelEvent {
    /// A momentary action starts (button went down or the hold delay elapsed).
    Begin(PenAction),
    /// A momentary action ends (button released).
    End(PenAction),
    /// A one-shot action fires (click, double-click).
    Fire(PenAction),
}

#[derive(Debug, Clone, Copy, Default)]
struct BtnState {
    down: bool,
    down_at: f64,
    hover_at_press: bool,
    hold_active: bool,
    pending_click_at: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct BarrelTracker {
    pub cfg: BarrelConfig,
    st: [BtnState; 2],
    eraser_end_down: bool,
}

impl BarrelTracker {
    pub fn new(cfg: BarrelConfig) -> Self {
        Self { cfg, st: [BtnState::default(); 2], eraser_end_down: false }
    }

    /// Feed the current physical state. `now_ms` must be non-decreasing.
    pub fn update(&mut self, now_ms: f64, p: &PenPhysical) -> Vec<BarrelEvent> {
        let mut out = Vec::new();
        for i in 0..2 {
            let binding = self.cfg.buttons[i];
            let pressed = p.in_range && self.cfg.sources[i].pressed(p);
            let s = &mut self.st[i];
            if pressed && !s.down {
                s.down = true;
                s.down_at = now_ms;
                s.hover_at_press = !p.in_contact;
                s.hold_active = false;
                if binding.hold != PenAction::Disabled && binding.hold_only() {
                    s.hold_active = true;
                    out.push(BarrelEvent::Begin(binding.hold));
                }
            } else if !pressed && s.down {
                s.down = false;
                if s.hold_active {
                    s.hold_active = false;
                    out.push(BarrelEvent::End(binding.hold));
                } else if now_ms - s.down_at <= self.cfg.click_ms && (s.hover_at_press || !self.cfg.click_requires_hover) {
                    if binding.double != PenAction::Disabled {
                        match s.pending_click_at.take() {
                            Some(t) if now_ms - t <= self.cfg.double_ms => out.push(BarrelEvent::Fire(binding.double)),
                            _ => s.pending_click_at = Some(now_ms),
                        }
                    } else if binding.click != PenAction::Disabled {
                        out.push(BarrelEvent::Fire(binding.click));
                    }
                }
            }
        }
        // Eraser end (inverted pen).
        let inv = p.in_range && p.inverted;
        if self.cfg.eraser_end != PenAction::Disabled {
            if inv && !self.eraser_end_down {
                out.push(BarrelEvent::Begin(self.cfg.eraser_end));
            } else if !inv && self.eraser_end_down {
                out.push(BarrelEvent::End(self.cfg.eraser_end));
            }
        }
        self.eraser_end_down = inv;
        out.extend(self.tick(now_ms));
        out
    }

    /// Resolve timers: a hold that has outlasted its delay, a single click whose double-click
    /// window has closed. Call this every frame even without pen packets.
    pub fn tick(&mut self, now_ms: f64) -> Vec<BarrelEvent> {
        let mut out = Vec::new();
        for i in 0..2 {
            let binding = self.cfg.buttons[i];
            let s = &mut self.st[i];
            if s.down && !s.hold_active && binding.hold != PenAction::Disabled && now_ms - s.down_at >= self.cfg.hold_delay_ms {
                s.hold_active = true;
                out.push(BarrelEvent::Begin(binding.hold));
            }
            if let Some(t) = s.pending_click_at
                && now_ms - t > self.cfg.double_ms
            {
                s.pending_click_at = None;
                if binding.click != PenAction::Disabled {
                    out.push(BarrelEvent::Fire(binding.click));
                }
            }
        }
        out
    }

    /// Pen left detection range: end anything held.
    pub fn release_all(&mut self) -> Vec<BarrelEvent> {
        let mut out = Vec::new();
        for i in 0..2 {
            let hold = self.cfg.buttons[i].hold;
            let s = &mut self.st[i];
            if s.hold_active {
                out.push(BarrelEvent::End(hold));
            }
            *s = BtnState::default();
        }
        if self.eraser_end_down && self.cfg.eraser_end != PenAction::Disabled {
            out.push(BarrelEvent::End(self.cfg.eraser_end));
        }
        self.eraser_end_down = false;
        out
    }

    /// Whether button `i` is currently down (for the calibration lamps).
    pub fn is_down(&self, i: usize) -> bool {
        self.st.get(i).is_some_and(|s| s.down)
    }
}

// ---- Palm rejection ----------------------------------------------------------------------------

/// A touch contact larger than this is a palm or a fist, never a fingertip (millimetres).
pub const PALM_MIN_DIAMETER_MM: f32 = 16.0;

pub fn is_palm_contact(width_mm: f32, height_mm: f32) -> bool {
    width_mm.max(height_mm) >= PALM_MIN_DIAMETER_MM
}

/// How strictly touch is suppressed around the pen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PalmMode {
    /// Touch works normally.
    Off,
    /// Touch is ignored while the pen touches the glass.
    Contact,
    /// Touch is ignored while the pen is hovering or touching, except a two-finger gesture.
    Strict,
}

/// Window within which two fingers landing count as one pinch/pan gesture.
pub const PINCH_WINDOW_S: f64 = 0.20;

/// Decide whether a newly landed finger should be ignored.
///
/// `other_fingers_recent` is the number of other fingers that landed within
/// [`PINCH_WINDOW_S`] and are still down.
pub fn reject_new_finger(mode: PalmMode, pen_in_range: bool, pen_in_contact: bool, contact_mm: Option<(f32, f32)>, other_fingers_recent: usize) -> bool {
    if contact_mm.is_some_and(|(w, h)| is_palm_contact(w, h)) && mode != PalmMode::Off {
        return true;
    }
    match mode {
        PalmMode::Off => false,
        PalmMode::Contact => pen_in_contact,
        PalmMode::Strict => {
            if pen_in_contact {
                true
            } else if pen_in_range {
                // A pinch needs two fingertips together; one finger beside a hovering pen is a hand.
                other_fingers_recent == 0
            } else {
                false
            }
        }
    }
}

// ---- Bridge to the touch tracker ---------------------------------------------------------------

/// True for an egui event that duplicates what the native pen stream already delivers: touches
/// from a known pen pointer, and mouse events while the pen is near (the pen can double as one).
pub fn is_pen_duplicate(e: &egui::Event, pen_ids: &std::collections::HashSet<u64>, pen_active: bool) -> bool {
    match e {
        egui::Event::Touch { id, .. } => pen_ids.contains(&id.0),
        egui::Event::PointerMoved(_) | egui::Event::PointerButton { .. } | egui::Event::PointerGone => pen_active,
        _ => false,
    }
}

/// Turn native pen points into touch events for the tracker. Hover points make no event (they
/// are returned separately as `hover_t`). Each event carries tilt and the hardware time, and its
/// `force` is the raw 0..=1 pressure: the response curve is applied once, downstream.
pub fn points_to_events(points: &[PenPoint]) -> (Vec<(egui::Event, super::input::EventMeta)>, Option<f64>) {
    let mut out = Vec::with_capacity(points.len());
    let mut hover_t = None;
    for p in points {
        let phase = match p.phase {
            PenPhase::Down => egui::TouchPhase::Start,
            PenPhase::Move => egui::TouchPhase::Move,
            PenPhase::Up => egui::TouchPhase::End,
            PenPhase::Hover => {
                hover_t = Some(p.t);
                continue;
            }
        };
        out.push((
            egui::Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(p.id as u64), phase, pos: p.pos, force: Some(p.pressure_raw) },
            super::input::EventMeta { tilt: Some(p.tilt_deg), t: Some(p.t) },
        ));
    }
    (out, hover_t)
}

// ---- Session -----------------------------------------------------------------------------------

/// Phase of a pen point handed to the ink pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PenPhase {
    Hover,
    Down,
    Move,
    Up,
}

/// One pen point in egui logical coordinates, ready for the stroke pipeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PenPoint {
    pub id: u32,
    pub pos: Pos2,
    /// Pressure after the user's response curve, 0..=1.
    pub pressure: f32,
    /// Raw normalised pressure before the curve.
    pub pressure_raw: f32,
    pub tilt_deg: [f32; 2],
    /// Seconds, on the egui clock.
    pub t: f64,
    pub phase: PenPhase,
}

/// Live numbers for the calibration panel.
#[derive(Debug, Clone, Default)]
pub struct Telemetry {
    pub pressure_raw: u32,
    pub pressure_max: u32,
    /// Largest raw pressure seen this session; `pressure_levels(max_seen)` is how many distinct
    /// levels the pen has demonstrated.
    pub max_seen: u32,
    pub tilt_deg: [f32; 2],
    pub rotation_deg: f32,
    pub physical: PenPhysical,
    pub packets_total: u64,
    /// Packets that arrived in the latest frame (more than one means coalescing at work).
    pub last_batch: usize,
    recent_ms: VecDeque<f64>,
}

impl Telemetry {
    /// Reports per second, from the hardware timestamps of the last second of packets.
    pub fn report_rate_hz(&self) -> f32 {
        let (Some(first), Some(last)) = (self.recent_ms.front(), self.recent_ms.back()) else { return 0.0 };
        let span = last - first;
        if self.recent_ms.len() < 3 || span <= 0.0 {
            return 0.0;
        }
        ((self.recent_ms.len() - 1) as f64 / span * 1000.0) as f32
    }

    fn record(&mut self, p: &PenPacket) {
        self.pressure_raw = p.pressure_raw;
        self.pressure_max = p.pressure_max;
        self.max_seen = self.max_seen.max(p.pressure_raw);
        self.tilt_deg = p.tilt_deg;
        self.rotation_deg = p.rotation_deg;
        self.physical = p.physical;
        self.packets_total += 1;
        self.recent_ms.push_back(p.time_ms);
        while self.recent_ms.front().is_some_and(|t| p.time_ms - t > 1000.0) {
            self.recent_ms.pop_front();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PenConfig {
    pub barrel: BarrelConfig,
    pub palm: PalmMode,
    /// Milliseconds the ink leads the pen by. 0 turns prediction off.
    pub predict_ms: f32,
}

impl Default for PenConfig {
    fn default() -> Self {
        Self { barrel: BarrelConfig::default(), palm: PalmMode::Strict, predict_ms: 8.0 }
    }
}

/// How long after the last packet the pen is still considered present.
const PRESENCE_TIMEOUT_S: f64 = 0.35;

/// Running pen state. Owned by the app; fed once per frame with the packets drained from the
/// native layer.
#[derive(Debug)]
pub struct PenSession {
    pub cfg: PenConfig,
    pub barrel: BarrelTracker,
    pub response: PressureResponse,
    pub telemetry: Telemetry,
    pub in_range: bool,
    pub in_contact: bool,
    /// Latest hover/contact position, logical points.
    pub pos: Option<Pos2>,
    last_packet_s: f64,
    /// hardware ms minus egui ms, from the newest packet: puts egui-clock timers on the hardware clock.
    hw_offset_ms: f64,
    track: VecDeque<Track>,
    /// Whether the native stream has delivered anything recently (so egui's own pen events are
    /// redundant and are dropped).
    pub native_seen: bool,
    /// Pointer ids that have come from the native pen (egui's copies of these are dropped).
    pub native_pen_ids: std::collections::HashSet<u64>,
}

impl PenSession {
    pub fn new(cfg: PenConfig, response: PressureResponse) -> Self {
        Self {
            barrel: BarrelTracker::new(cfg.barrel),
            cfg,
            response,
            telemetry: Telemetry::default(),
            in_range: false,
            in_contact: false,
            pos: None,
            last_packet_s: f64::NEG_INFINITY,
            hw_offset_ms: 0.0,
            track: VecDeque::new(),
            native_seen: false,
            native_pen_ids: Default::default(),
        }
    }

    pub fn set_config(&mut self, cfg: PenConfig) {
        self.cfg = cfg;
        self.barrel.cfg = cfg.barrel;
    }

    /// Process one frame of packets. `now_s` is the egui clock, `ppp` the points-to-pixels ratio.
    /// Returns ink points (coalesced, in order) and button events.
    pub fn ingest(&mut self, packets: &[PenPacket], now_s: f64, ppp: f32) -> (Vec<PenPoint>, Vec<BarrelEvent>) {
        let mut points = Vec::with_capacity(packets.len() + 1);
        let mut events = Vec::new();
        self.telemetry.last_batch = packets.len();
        let newest_ms = packets.last().map(|p| p.time_ms).unwrap_or(0.0);
        for p in packets {
            self.native_seen = true;
            self.last_packet_s = now_s;
            self.hw_offset_ms = newest_ms - now_s * 1000.0;
            self.telemetry.record(p);
            let was_contact = self.in_contact;
            self.in_range = p.physical.in_range;
            self.in_contact = p.physical.in_contact && p.physical.in_range;
            let pos = Pos2::new(p.pos_px[0] / ppp, p.pos_px[1] / ppp);
            self.pos = Some(pos);
            let raw = pressure_norm(p.pressure_raw, p.pressure_max);
            let phase = match (was_contact, self.in_contact) {
                (false, true) => PenPhase::Down,
                (true, true) => PenPhase::Move,
                (true, false) => PenPhase::Up,
                (false, false) => PenPhase::Hover,
            };
            // Hardware time to the egui clock: samples are placed relative to the newest one.
            let t = now_s - (newest_ms - p.time_ms).max(0.0) / 1000.0;
            points.push(PenPoint {
                id: p.pointer_id,
                pos,
                pressure: self.response.apply(raw),
                pressure_raw: raw,
                tilt_deg: p.tilt_deg,
                t,
                phase,
            });
            self.track.push_back(Track { pos: [pos.x, pos.y], t_ms: p.time_ms });
            while self.track.len() > 4 {
                self.track.pop_front();
            }
            if !self.in_range {
                events.extend(self.barrel.release_all());
                self.track.clear();
            } else {
                events.extend(self.barrel.update(p.time_ms, &p.physical));
            }
        }
        // Timers need a clock even with no packets: use the egui clock.
        events.extend(self.barrel.tick(now_s * 1000.0 + self.hw_offset_ms));
        // The pen has gone quiet: treat it as out of range.
        if self.in_range && now_s - self.last_packet_s > PRESENCE_TIMEOUT_S {
            self.in_range = false;
            self.in_contact = false;
            events.extend(self.barrel.release_all());
            self.track.clear();
        }
        if now_s - self.last_packet_s > 2.0 {
            self.native_seen = false;
        }
        (points, events)
    }

    /// The predicted next position in logical points, if prediction is on and the track is live.
    pub fn predicted(&self) -> Option<Pos2> {
        let mut hist = [Track { pos: [0.0, 0.0], t_ms: 0.0 }; 4];
        let mut len = 0usize;
        for &sample in self.track.iter().take(4) {
            hist[len] = sample;
            len += 1;
        }
        predict(&hist[..len], self.cfg.predict_ms).map(|p| Pos2::new(p[0], p[1]))
    }

#[cfg(test)]
    /// Should touch be ignored right now, given the current palm mode.
    pub fn suppress_touch(&self) -> bool {
        match self.cfg.palm {
            PalmMode::Off => false,
            PalmMode::Contact => self.in_contact,
            PalmMode::Strict => self.in_range || self.in_contact,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn physical(contact: bool, barrel: bool, eraser: bool) -> PenPhysical {
        PenPhysical { in_range: true, in_contact: contact, barrel, eraser_flag: eraser, ..Default::default() }
    }

    fn packet(t_ms: f64, x: f32, y: f32, raw: u32, ph: PenPhysical) -> PenPacket {
        PenPacket { pointer_id: 7, pos_px: [x, y], pressure_raw: raw, pressure_max: 4095, tilt_deg: [10.0, -5.0], rotation_deg: 0.0, time_ms: t_ms, physical: ph }
    }

    // ---- flags ---------------------------------------------------------------------------

    #[test]
    fn pointer_flags_decode_to_named_states() {
        let p = parse_pointer_flags(POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON, PEN_FLAG_BARREL);
        assert!(p.in_range && p.in_contact && p.barrel && !p.eraser_flag && !p.inverted);
        let hover = parse_pointer_flags(POINTER_FLAG_INRANGE, PEN_FLAG_ERASER | PEN_FLAG_INVERTED);
        assert!(hover.in_range && !hover.in_contact && hover.eraser_flag && hover.inverted);
        assert_eq!(parse_pointer_flags(0, 0), PenPhysical::default());
        assert!(parse_pointer_flags(POINTER_FLAG_SECONDBUTTON, 0).second_button);
        assert!(parse_pointer_flags(POINTER_FLAG_THIRDBUTTON, 0).third_button);
    }

    // ---- pressure ------------------------------------------------------------------------

    #[test]
    fn a_4096_level_pen_resolves_every_level() {
        assert_eq!(pressure_levels(4095), AES_PRESSURE_LEVELS);
        let mut seen = std::collections::BTreeSet::new();
        for raw in 0..=4095u32 {
            seen.insert((pressure_norm(raw, 4095) * 1_000_000.0) as u32);
        }
        assert_eq!(seen.len(), 4096, "each raw level maps to its own normalised value");
        assert_eq!(pressure_norm(0, 4095), 0.0);
        assert_eq!(pressure_norm(4095, 4095), 1.0);
        assert_eq!(pressure_norm(9999, 4095), 1.0, "out of range clamps");
        assert_eq!(pressure_norm(5, 0), 0.0, "unknown maximum is safe");
        // The 1024-level Windows fallback normalises to the same range.
        assert!((pressure_norm(512, 1024) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn every_curve_keeps_its_endpoints_and_stays_monotonic() {
        for curve in [PressureCurve::Linear, PressureCurve::Soft, PressureCurve::Firm, PressureCurve::Exponential, PressureCurve::Custom] {
            let r = PressureResponse { curve, ..Default::default() };
            assert!(r.apply(0.0).abs() < 1e-3, "{curve:?} starts at 0");
            assert!((r.apply(1.0) - 1.0).abs() < 1e-3, "{curve:?} ends at 1");
            let mut prev = 0.0;
            for v in r.sample(100) {
                assert!(v + 1e-4 >= prev, "{curve:?} monotonic");
                prev = v;
            }
        }
    }

    #[test]
    fn soft_is_above_linear_and_firm_below() {
        let at = |c| PressureResponse { curve: c, ..Default::default() }.apply(0.3);
        assert!(at(PressureCurve::Soft) > at(PressureCurve::Linear));
        assert!(at(PressureCurve::Firm) < at(PressureCurve::Linear));
    }

    #[test]
    fn custom_bezier_follows_its_control_points() {
        // The identity easing is a straight line.
        for x in [0.0, 0.25, 0.5, 0.9, 1.0] {
            assert!((bezier_ease([1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0], x) - x).abs() < 1e-3);
        }
        // Pulling the first control point up makes light pressure respond strongly...
        let boosted = bezier_ease([0.1, 0.9, 0.7, 1.0], 0.2);
        // ...and pulling it down makes light pressure respond weakly.
        let damped = bezier_ease([0.5, 0.0, 0.9, 0.3], 0.2);
        assert!(boosted > 0.5 && damped < 0.1, "{boosted} {damped}");
        // Control points outside 0..=1 cannot break it.
        assert!(bezier_ease([-5.0, 9.0, 5.0, -9.0], 0.5).is_finite());
        let r = PressureResponse { curve: PressureCurve::Custom, bezier: [0.1, 0.9, 0.7, 1.0], enabled: true };
        assert!(r.apply(0.2) > 0.5);
    }

    #[test]
    fn disabled_pressure_is_a_constant() {
        let r = PressureResponse { enabled: false, ..Default::default() };
        assert_eq!(r.apply(0.0), 0.5);
        assert_eq!(r.apply(1.0), 0.5);
    }

    // ---- prediction ----------------------------------------------------------------------

    fn tr(x: f32, y: f32, t: f64) -> Track {
        Track { pos: [x, y], t_ms: t }
    }

    #[test]
    fn prediction_extends_steady_motion() {
        let h = [tr(0.0, 0.0, 0.0), tr(4.0, 0.0, 4.0), tr(8.0, 0.0, 8.0)];
        let p = predict(&h, 8.0).unwrap();
        assert!(p[0] > 8.0 && p[0] <= 8.0 + 8.0 * 1.5 * 1.0, "leads the pen: {p:?}");
        assert!(p[1].abs() < 1e-4);
    }

    #[test]
    fn prediction_never_overshoots_wildly() {
        let h = [tr(0.0, 0.0, 0.0), tr(1.0, 0.0, 4.0), tr(40.0, 0.0, 8.0)];
        let p = predict(&h, 20.0).unwrap();
        assert!(p[0] - 40.0 <= 39.0 * 1.5 + 1e-3, "capped by recent travel: {p:?}");
    }

    #[test]
    fn prediction_declines_when_it_cannot_be_trusted() {
        assert!(predict(&[], 8.0).is_none());
        assert!(predict(&[tr(0.0, 0.0, 0.0)], 8.0).is_none());
        assert!(predict(&[tr(0.0, 0.0, 0.0), tr(1.0, 0.0, 100.0)], 8.0).is_none(), "stale gap");
        assert!(predict(&[tr(0.0, 0.0, 0.0), tr(1.0, 0.0, 4.0)], 0.0).is_none(), "off");
        // A hard reversal predicts nothing.
        assert!(predict(&[tr(0.0, 0.0, 0.0), tr(10.0, 0.0, 4.0), tr(5.0, 0.0, 8.0)], 8.0).is_none());
        // Stationary pen stays put.
        let p = predict(&[tr(3.0, 3.0, 0.0), tr(3.0, 3.0, 4.0), tr(3.0, 3.0, 8.0)], 8.0).unwrap();
        assert_eq!(p, [3.0, 3.0]);
    }

    // ---- barrel buttons ------------------------------------------------------------------

    fn run(t: &mut BarrelTracker, script: &[(f64, PenPhysical)]) -> Vec<(f64, BarrelEvent)> {
        let mut out = Vec::new();
        for (now, p) in script {
            for e in t.update(*now, p) {
                out.push((*now, e));
            }
        }
        out
    }

    #[test]
    fn lower_button_is_an_immediate_momentary_eraser_while_touching_or_hovering() {
        for contact in [false, true] {
            let mut t = BarrelTracker::new(BarrelConfig::default());
            let ev = run(&mut t, &[(0.0, physical(contact, false, false)), (10.0, physical(contact, true, false)), (500.0, physical(contact, true, false)), (510.0, physical(contact, false, false))]);
            assert_eq!(
                ev,
                vec![(10.0, BarrelEvent::Begin(PenAction::MomentaryPointEraser)), (510.0, BarrelEvent::End(PenAction::MomentaryPointEraser))],
                "contact={contact}"
            );
        }
    }

    /// The old "hold = lasso, click = radial" binding, to exercise the hold/click machinery.
    fn lasso_cfg() -> BarrelConfig {
        let mut c = BarrelConfig::default();
        c.buttons[1] = ButtonBinding { hold: PenAction::SmartLasso, click: PenAction::QuickToolRadial, double: PenAction::Disabled };
        c
    }

    #[test]
    fn default_barrel_buttons_are_both_erasers_and_never_a_lasso() {
        let c = BarrelConfig::default();
        for b in c.buttons {
            assert!(matches!(b.hold, PenAction::MomentaryPointEraser | PenAction::MomentaryStrokeEraser), "{:?}", b.hold);
            assert_eq!(b.click, PenAction::Disabled, "a tap must not switch tools");
        }
        assert_ne!(c.eraser_end, PenAction::SmartLasso);
        // A press on either button erases at once.
        for physical_down in [physical(false, true, false), physical(false, false, true)] {
            let mut t = BarrelTracker::new(BarrelConfig::default());
            let ev = run(&mut t, &[(0.0, physical_down)]);
            assert!(matches!(ev.as_slice(), [(_, BarrelEvent::Begin(PenAction::MomentaryPointEraser | PenAction::MomentaryStrokeEraser))]), "{ev:?}");
        }
        // The same signal on both buttons (a single-button pen) still never produces a lasso.
        let mut t = BarrelTracker::new(BarrelConfig::default());
        let ev = run(&mut t, &[(0.0, physical(false, true, true))]);
        assert!(ev.iter().all(|(_, e)| !matches!(e, BarrelEvent::Begin(PenAction::SmartLasso))), "{ev:?}");
    }

    #[test]
    fn upper_button_hold_is_a_lasso_and_a_quick_press_is_the_radial_menu() {
        // Hold past the delay.
        let mut t = BarrelTracker::new(lasso_cfg());
        let mut ev = run(&mut t, &[(0.0, physical(false, false, true)), (100.0, physical(false, false, true))]);
        assert!(ev.is_empty(), "nothing before the hold delay");
        ev.extend(t.tick(250.0).into_iter().map(|e| (250.0, e)));
        assert_eq!(ev, vec![(250.0, BarrelEvent::Begin(PenAction::SmartLasso))]);
        assert_eq!(run(&mut t, &[(600.0, physical(false, false, false))]), vec![(600.0, BarrelEvent::End(PenAction::SmartLasso))]);

        // Quick press while hovering.
        let mut t = BarrelTracker::new(lasso_cfg());
        let ev = run(&mut t, &[(0.0, physical(false, false, true)), (120.0, physical(false, false, false))]);
        assert_eq!(ev, vec![(120.0, BarrelEvent::Fire(PenAction::QuickToolRadial))]);
    }

    #[test]
    fn a_click_mid_stroke_does_not_fire() {
        let mut t = BarrelTracker::new(lasso_cfg());
        let ev = run(&mut t, &[(0.0, physical(true, false, true)), (100.0, physical(true, false, false))]);
        assert!(ev.is_empty(), "click_requires_hover keeps strokes safe: {ev:?}");
        let mut cfg = lasso_cfg();
        cfg.click_requires_hover = false;
        let mut t = BarrelTracker::new(cfg);
        let ev = run(&mut t, &[(0.0, physical(true, false, true)), (100.0, physical(true, false, false))]);
        assert_eq!(ev, vec![(100.0, BarrelEvent::Fire(PenAction::QuickToolRadial))]);
    }

    #[test]
    fn double_click_fires_once_and_a_lone_click_waits_out_the_window() {
        let mut cfg = BarrelConfig::default();
        cfg.buttons[0] = ButtonBinding { hold: PenAction::Disabled, click: PenAction::ToggleLastTool, double: PenAction::Undo };
        let mut t = BarrelTracker::new(cfg);
        let ev = run(
            &mut t,
            &[(0.0, physical(false, true, false)), (50.0, physical(false, false, false)), (150.0, physical(false, true, false)), (200.0, physical(false, false, false))],
        );
        assert_eq!(ev, vec![(200.0, BarrelEvent::Fire(PenAction::Undo))], "double fires, the single is swallowed");
        assert!(t.tick(1000.0).is_empty(), "no stray single click afterwards");

        let mut t = BarrelTracker::new(cfg);
        let mut ev = run(&mut t, &[(0.0, physical(false, true, false)), (50.0, physical(false, false, false))]);
        assert!(ev.is_empty(), "single click is held back for the double-click window");
        ev.extend(t.tick(500.0).into_iter().map(|e| (500.0, e)));
        assert_eq!(ev, vec![(500.0, BarrelEvent::Fire(PenAction::ToggleLastTool))]);
    }

    #[test]
    fn buttons_are_remappable_to_any_source() {
        let cfg = BarrelConfig {
            sources: [ButtonSource::SecondButton, ButtonSource::ThirdButton],
            ..Default::default()
        };
        let mut t = BarrelTracker::new(cfg);
        let right = PenPhysical { in_range: true, second_button: true, ..Default::default() };
        assert_eq!(run(&mut t, &[(0.0, right)]), vec![(0.0, BarrelEvent::Begin(PenAction::MomentaryPointEraser))]);
        // The old source no longer does anything.
        let mut t = BarrelTracker::new(cfg);
        assert!(run(&mut t, &[(0.0, physical(false, true, false))]).is_empty());
    }

    #[test]
    fn the_eraser_end_and_leaving_range_clean_up() {
        let mut t = BarrelTracker::new(BarrelConfig::default());
        let inv = PenPhysical { in_range: true, inverted: true, ..Default::default() };
        let ev = run(&mut t, &[(0.0, inv), (50.0, PenPhysical { in_range: true, ..Default::default() })]);
        assert_eq!(ev, vec![(0.0, BarrelEvent::Begin(PenAction::MomentaryStrokeEraser)), (50.0, BarrelEvent::End(PenAction::MomentaryStrokeEraser))]);
        // Holding the eraser button then walking away must not leave the eraser stuck on.
        let mut t = BarrelTracker::new(BarrelConfig::default());
        run(&mut t, &[(0.0, physical(false, true, false))]);
        assert_eq!(t.release_all(), vec![BarrelEvent::End(PenAction::MomentaryPointEraser)]);
        assert!(!t.is_down(0));
    }

    #[test]
    fn disabling_the_eraser_end_leaves_it_to_the_system() {
        let cfg = BarrelConfig {
            eraser_end: PenAction::Disabled,
            ..Default::default()
        };
        let mut t = BarrelTracker::new(cfg);
        let inv = PenPhysical { in_range: true, inverted: true, ..Default::default() };
        assert!(run(&mut t, &[(0.0, inv)]).is_empty());
    }

    // ---- palm ----------------------------------------------------------------------------

    #[test]
    fn contact_size_separates_fingers_from_palms() {
        assert!(!is_palm_contact(9.0, 11.0));
        assert!(is_palm_contact(12.0, 22.0));
        assert!(is_palm_contact(30.0, 30.0));
    }

    #[test]
    fn strict_rejection_blocks_single_touches_near_the_pen_but_allows_a_pinch() {
        use PalmMode::*;
        // Pen touching: nothing gets through, not even two fingers.
        assert!(reject_new_finger(Strict, true, true, None, 1));
        // Pen hovering: a lone finger is a hand, but a second finger arriving together is a pinch.
        assert!(reject_new_finger(Strict, true, false, None, 0));
        assert!(!reject_new_finger(Strict, true, false, None, 1));
        // Pen gone: touch is normal.
        assert!(!reject_new_finger(Strict, false, false, None, 0));
        // Contact mode ignores touch only while the nib is down.
        assert!(!reject_new_finger(Contact, true, false, None, 0));
        assert!(reject_new_finger(Contact, true, true, None, 0));
        // Off lets everything through, even big contacts.
        assert!(!reject_new_finger(Off, true, true, Some((30.0, 30.0)), 0));
        // A palm-sized contact is rejected even with no pen around.
        assert!(reject_new_finger(Strict, false, false, Some((25.0, 25.0)), 3));
    }

    // ---- session -------------------------------------------------------------------------

    #[test]
    fn session_converts_coalesced_packets_to_ordered_points() {
        let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
        let packets: Vec<PenPacket> = (0..8)
            .map(|i| packet(1000.0 + i as f64 * 4.0, 200.0 + i as f32 * 3.0, 100.0, 1000 + i * 400, physical(true, false, false)))
            .collect();
        let (pts, _) = s.ingest(&packets, 10.0, 2.0);
        assert_eq!(pts.len(), 8, "every coalesced packet becomes a point");
        assert_eq!(pts[0].phase, PenPhase::Down);
        assert!(pts[1..].iter().all(|p| p.phase == PenPhase::Move));
        // Physical pixels become logical points.
        assert_eq!(pts[0].pos, Pos2::new(100.0, 50.0));
        // Timestamps are ordered and end at "now".
        assert!(pts.windows(2).all(|w| w[0].t < w[1].t));
        assert!((pts.last().unwrap().t - 10.0).abs() < 1e-9);
        // 4 ms apart is a 250 Hz digitizer.
        assert!((s.telemetry.report_rate_hz() - 250.0).abs() < 1.0, "{}", s.telemetry.report_rate_hz());
        assert_eq!(s.telemetry.last_batch, 8);
        assert!(s.in_contact && s.in_range && s.native_seen);
        // Pressure is carried at full resolution and tilt passes through.
        assert!((pts[1].pressure_raw - 1400.0 / 4095.0).abs() < 1e-6);
        assert_eq!(pts[0].tilt_deg, [10.0, -5.0]);
    }

    #[test]
    fn session_tracks_hover_down_up_and_leave() {
        let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
        let (p, _) = s.ingest(&[packet(0.0, 10.0, 10.0, 0, physical(false, false, false))], 1.0, 1.0);
        assert_eq!(p[0].phase, PenPhase::Hover);
        assert!(s.in_range && !s.in_contact && s.suppress_touch(), "strict mode suppresses touch while hovering");
        let (p, _) = s.ingest(&[packet(10.0, 11.0, 10.0, 800, physical(true, false, false))], 1.01, 1.0);
        assert_eq!(p[0].phase, PenPhase::Down);
        let (p, _) = s.ingest(&[packet(20.0, 12.0, 10.0, 0, physical(false, false, false))], 1.02, 1.0);
        assert_eq!(p[0].phase, PenPhase::Up);
        let gone = PenPhysical::default();
        let (_, ev) = s.ingest(&[packet(30.0, 12.0, 10.0, 0, gone)], 1.03, 1.0);
        assert!(!s.in_range && !s.suppress_touch());
        assert!(ev.is_empty());
    }

    #[test]
    fn a_pen_that_goes_quiet_is_treated_as_gone_and_releases_its_buttons() {
        let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
        let (_, ev) = s.ingest(&[packet(0.0, 1.0, 1.0, 0, physical(false, true, false))], 1.0, 1.0);
        assert_eq!(ev, vec![BarrelEvent::Begin(PenAction::MomentaryPointEraser)]);
        let (_, ev) = s.ingest(&[], 2.0, 1.0);
        assert!(!s.in_range);
        assert_eq!(ev, vec![BarrelEvent::End(PenAction::MomentaryPointEraser)], "the eraser is never left stuck on");
        let (_, _) = s.ingest(&[], 5.0, 1.0);
        assert!(!s.native_seen, "native stream considered dormant after a few seconds");
    }

    #[test]
    fn hold_timers_run_on_the_hardware_clock_even_with_no_new_packets() {
        let pc = PenConfig {
            barrel: lasso_cfg(),
            ..Default::default()
        };
        let mut s = PenSession::new(pc, PressureResponse::default());
        // Hardware clock far from the egui clock: 9,000,000 ms vs 1 s.
        let (_, ev) = s.ingest(&[packet(9_000_000.0, 1.0, 1.0, 0, physical(false, false, true))], 1.0, 1.0);
        assert!(ev.is_empty(), "pressed just now: no hold yet");
        // 300 ms later by the egui clock, a frame with no packets: the hold delay has elapsed.
        let (_, ev) = s.ingest(&[], 1.3, 1.0);
        assert_eq!(ev, vec![BarrelEvent::Begin(PenAction::SmartLasso)]);
    }

    #[test]
    fn session_applies_the_pressure_curve_and_tracks_the_highest_level_seen() {
        let r = PressureResponse { curve: PressureCurve::Firm, ..Default::default() };
        let mut s = PenSession::new(PenConfig::default(), r);
        let (pts, _) = s.ingest(&[packet(0.0, 0.0, 0.0, 2048, physical(true, false, false)), packet(4.0, 1.0, 0.0, 4095, physical(true, false, false))], 1.0, 1.0);
        assert!((pts[0].pressure - (2048.0 / 4095.0f32).powi(2)).abs() < 1e-5);
        assert_eq!(s.telemetry.max_seen, 4095);
    }

    #[test]
    fn session_predicts_ahead_of_a_moving_pen() {
        let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
        let packets: Vec<PenPacket> = (0..4).map(|i| packet(i as f64 * 4.0, 100.0 + i as f32 * 6.0, 50.0, 2000, physical(true, false, false))).collect();
        s.ingest(&packets, 1.0, 1.0);
        let p = s.predicted().unwrap();
        assert!(p.x > 118.0, "{p:?}");
        let mut off = PenSession::new(PenConfig { predict_ms: 0.0, ..Default::default() }, PressureResponse::default());
        off.ingest(&packets, 1.0, 1.0);
        assert!(off.predicted().is_none());
    }
}
