//! Raw pointer / touch / stylus input tracking.
//!
//! egui's built-in `Response::dragged()` waits for a drag threshold, collapses every pointer
//! move in a frame into one position, and cannot tell a finger from a pen. For an ink app that
//! means a late stroke start, missing samples, no pressure and fingers drawing while pinching.
//!
//! `InputTracker` instead consumes the raw `egui::Event` stream once per frame and produces:
//!   * a `GestureFrame` for the (single) contact that should draw / erase / select, containing
//!     *every* sample received this frame (high-rate stylus data) with pressure,
//!   * a `pan` delta for one-finger scrolling (with momentum after release),
//!   * cancellation when a second finger lands (pinch / zoom) or a palm touches while the
//!     stylus is down — so zooming with fingers can never leave stray ink.

use std::collections::HashMap;

use egui::{Event, Pos2, TouchPhase, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Finger,
    Pen,
}

#[derive(Debug, Clone, Copy)]
pub struct InputPoint {
    pub pos: Pos2,
    pub tilt: [f32; 2],
    /// Normalised stylus pressure 0..1 when the device reports it.
    pub pressure: Option<f32>,
    /// Seconds (egui time), spread across the frame for per-sample timing.
    pub t: f64,
}

#[derive(Debug, Clone)]
pub struct GestureFrame {
    #[allow(dead_code)]
    pub kind: PointerKind,
    /// True on the first frame this gesture produces output.
    pub started: bool,
    pub start_pos: Pos2,
    pub points: Vec<InputPoint>,
    pub ended: bool,
    /// Gesture was aborted (second finger, palm, OS cancel): discard, do not commit.
    pub cancelled: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Pinch {
    pub center: Pos2,
    pub zoom: f32,
    pub translation: Vec2,
}

#[derive(Debug, Default, Clone)]
pub struct FrameOutput {
    pub gesture: Option<GestureFrame>,
    /// One-finger pan delta (screen px) incl. momentum.
    pub pan: Vec2,
    /// Two-or-more-finger pinch / pan from the *accepted* fingers only (palms and fingers that
    /// land while the pen is down are excluded, unlike egui's own multi-touch).
    pub pinch: Option<Pinch>,
    /// Number of fingers in a quick tap (2 = undo, 3 = redo), 0 if none this frame.
    pub tap_fingers: u8,
    /// A pan is being driven by a finger or momentum (keep repainting).
    pub animating: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct InputConfig {
    /// Fingers may draw (palm rejection off). When false fingers only pan / pinch.
    pub finger_draws: bool,
    /// Finger contacts landing within this many seconds of stylus activity are palms.
    pub palm_window_s: f64,
    /// One finger may scroll the page (GoodNotes "Single Finger Panning").
    pub finger_pans: bool,
    /// A finger must travel this far before it starts panning (rejects resting-palm jitter).
    pub pan_hysteresis_px: f32,
    /// How strictly touch is suppressed around the pen.
    pub palm: super::pen::PalmMode,
    /// The pen is hovering within detection range, or touching.
    pub pen_in_range: bool,
    pub pen_in_contact: bool,
    /// Contact size in mm of a touch pointer, when the platform reports it.
    pub contact_mm: fn(u64) -> Option<(f32, f32)>,
}

impl InputConfig {
    /// Config with no native pen information (tests, platforms without it).
    #[cfg(test)]
    pub fn basic(finger_draws: bool, palm_window_s: f64, finger_pans: bool, pan_hysteresis_px: f32) -> Self {
        Self { finger_draws, palm_window_s, finger_pans, pan_hysteresis_px, palm: super::pen::PalmMode::Contact, pen_in_range: false, pen_in_contact: false, contact_mm: |_| None }
    }
}

/// Extra information carried by a synthetic event: the pen's tilt and its hardware time.
#[derive(Debug, Clone, Copy, Default)]
pub struct EventMeta {
    pub tilt: Option<[f32; 2]>,
    /// Seconds on the egui clock.
    pub t: Option<f64>,
}

/// Stylus pressure response curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PressureCurve {
    #[default]
    Linear,
    Soft,
    Firm,
    Exponential,
    /// User-drawn cubic Bezier (see `engine::pen::bezier_ease`).
    Custom,
}

impl PressureCurve {
    pub const ALL: [PressureCurve; 5] = [Self::Linear, Self::Soft, Self::Firm, Self::Exponential, Self::Custom];
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Linear",
            Self::Soft => "Soft (light touch)",
            Self::Firm => "Firm (heavy hand)",
            Self::Exponential => "Exponential (wide range)",
            Self::Custom => "Custom curve",
        }
    }
}

/// Map raw 0..1 stylus force through the chosen curve. Disabled -> neutral constant width.
pub fn map_pressure(raw: f32, curve: PressureCurve, enabled: bool) -> f32 {
    map_pressure_with(raw, curve, enabled, super::pen::DEFAULT_BEZIER)
}

/// As [`map_pressure`], with the control points used by [`PressureCurve::Custom`].
pub fn map_pressure_with(raw: f32, curve: PressureCurve, enabled: bool, bezier: [f32; 4]) -> f32 {
    if !enabled {
        return 0.5;
    }
    // A 2% floor keeps the faintest touch visible.
    let p = raw.clamp(0.02, 1.0);
    super::pen::PressureResponse { curve, bezier, enabled: true }.apply(p)
}

/// Fingers must be down this long before an ink stroke begins (so a pinch never inks).
const FINGER_COMMIT_DELAY_S: f64 = 0.07;

#[derive(Debug, Clone)]
struct Active {
    kind: PointerKind,
    id: Option<u64>,
    start_pos: Pos2,
    start_t: f64,
    /// Finger stroke waiting out the commit delay.
    pending: bool,
    /// Finger contact that only pans.
    pan_only: bool,
    emitted_start: bool,
    last_pos: Pos2,
    buffered: Vec<InputPoint>,
    travel: f32,
    pan_started: bool,
    pending_pan: Vec2,
}

#[derive(Debug, Clone)]
struct TapTrack {
    start_t: f64,
    max_fingers: u8,
    down: u8,
    origin: HashMap<u64, Pos2>,
    moved: bool,
}

#[derive(Debug, Default)]
pub struct InputTracker {
    touches: HashMap<u64, PointerKind>,
    ignored: Vec<u64>,
    active: Option<Active>,
    mouse_down: bool,
    multi: bool,
    pub pen_seen: bool,
    mouse_seen: bool,
    finger_pos: HashMap<u64, Pos2>,
    pinch_prev: Option<(Pos2, f32, usize)>,
    fling: Vec2,
    pan_velocity_sample: Vec2,
    /// Recent (time, delta) pan samples for a release velocity that reflects the last ~100 ms.
    pan_hist: Vec<(f64, Vec2)>,
    last_start: Pos2,
    last_pen_t: f64,
    tap: Option<TapTrack>,
    last_kind: Option<PointerKind>,
    /// When each finger landed, for recognising a two-finger gesture next to a hovering pen.
    finger_start: HashMap<u64, f64>,
    /// Fingers ignored only because a lone touch beside a hovering pen looks like a hand.
    provisional: Vec<u64>,
}

impl InputTracker {
    pub fn is_multi_touch(&self) -> bool {
        self.multi
    }

    /// A finger (not a pen) is on the screen right now.
    pub fn finger_down(&self) -> bool {
        self.touches.values().any(|k| *k == PointerKind::Finger)
    }

    /// A native pen is hovering: remember it so a hand landing next to it is a palm.
    pub fn note_pen_presence(&mut self, t: f64) {
        self.pen_seen = true;
        self.last_pen_t = t;
    }

#[cfg(test)]
    pub fn process(
        &mut self,
        events: &[Event],
        time: f64,
        dt: f32,
        cfg: InputConfig,
        hit_ok: &dyn Fn(Pos2) -> bool,
    ) -> FrameOutput {
        self.process_with_meta(events, &[], time, dt, cfg, hit_ok)
    }

    /// As [`process`](Self::process), with per-event metadata (indexed like `events`).
    pub fn process_with_meta(
        &mut self,
        events: &[Event],
        meta: &[EventMeta],
        time: f64,
        dt: f32,
        cfg: InputConfig,
        hit_ok: &dyn Fn(Pos2) -> bool,
    ) -> FrameOutput {
        let mut out = FrameOutput::default();
        let mut pts: Vec<InputPoint> = Vec::new();
        let mut started = false;
        let mut ended = false;
        let mut cancelled = false;
        let mut start_kind = PointerKind::Mouse;
        let mut start_pos = Pos2::ZERO;
        let mut pan = Vec2::ZERO;

        let frame_has_touch = events.iter().any(|e| matches!(e, Event::Touch { .. }));
        let n = events.len().max(1) as f64;
        let dt = dt.clamp(0.001, 0.1) as f64;
        // Spread timestamps over the frame so velocity-based width stays meaningful.
        let ts = |idx: usize| time - dt * (1.0 - (idx as f64 + 1.0) / n);

        for (idx, ev) in events.iter().enumerate() {
            let m = meta.get(idx).copied().unwrap_or_default();
            let t = m.t.unwrap_or_else(|| ts(idx));
            match ev {
                Event::Touch { id, phase, pos, force, .. } => {
                    let id = id.0;
                    match phase {
                        TouchPhase::Start => {
                            let kind = if is_stylus(id, *force) {
                                self.pen_seen = true;
                                PointerKind::Pen
                            } else {
                                PointerKind::Finger
                            };
                            self.touches.insert(id, kind);
                            if kind == PointerKind::Finger {
                                self.finger_pos.insert(id, *pos);
                                // Palm rejection around the pen (hover and contact), except a pinch.
                                let recent: smallvec::SmallVec<[u64; 8]> = self
                                    .finger_start
                                    .iter()
                                    .filter(|(k, t0)| **k != id && self.touches.get(*k) == Some(&PointerKind::Finger) && t - **t0 <= super::pen::PINCH_WINDOW_S)
                                    .map(|(k, _)| *k)
                                    .collect();
                                self.finger_start.insert(id, t);
                                if super::pen::reject_new_finger(cfg.palm, cfg.pen_in_range, cfg.pen_in_contact, (cfg.contact_mm)(id), recent.len()) {
                                    if cfg.pen_in_range && !cfg.pen_in_contact {
                                        self.provisional.push(id);
                                    }
                                    self.ignored.push(id);
                                    continue;
                                }
                                // Two fingers together beside a hovering pen: the first was only
                                // provisionally ignored, so give it back.
                                for other in recent {
                                    if self.provisional.contains(&other) {
                                        self.provisional.retain(|p| *p != other);
                                        self.ignored.retain(|p| *p != other);
                                    }
                                }
                            }
                            if kind == PointerKind::Pen {
                                self.last_pen_t = t;
                            } else if cfg.palm_window_s > 0.0
                                && (self.pen_seen || self.mouse_seen)
                                && t - self.last_pen_t < cfg.palm_window_s
                            {
                                // Hand landing right after the stylus lifted (or while a pen that
                                // reports as a mouse is hovering): palm, not a finger.
                                self.ignored.push(id);
                                continue;
                            } else if self.active.as_ref().is_some_and(|a| matches!(a.kind, PointerKind::Pen | PointerKind::Mouse)) {
                                // Anything touching while the stylus is writing is a resting hand.
                                self.ignored.push(id);
                                continue;
                            }
                            if kind == PointerKind::Finger {
                                let tr = self.tap.get_or_insert_with(|| TapTrack {
                                    start_t: t,
                                    max_fingers: 0,
                                    down: 0,
                                    origin: HashMap::new(),
                                    moved: false,
                                });
                                tr.down += 1;
                                tr.max_fingers = tr.max_fingers.max(tr.down);
                                tr.origin.insert(id, *pos);
                            }

                            let pen_down = self.touches.values().any(|k| *k == PointerKind::Pen);
                            if kind == PointerKind::Finger && pen_down {
                                // Palm resting while writing.
                                self.ignored.push(id);
                                continue;
                            }
                            if kind == PointerKind::Pen {
                                // Stylus wins over every finger contact.
                                self.ignored.extend(
                                    self.touches
                                        .iter()
                                        .filter(|(k, v)| **k != id && **v == PointerKind::Finger)
                                        .map(|(&k, _)| k),
                                );
                                if let Some(a) = &self.active
                                    && a.kind == PointerKind::Finger
                                {
                                    if a.emitted_start {
                                        cancelled = true;
                                        ended = true;
                                    }
                                    self.active = None;
                                }
                            }

                            let live_fingers = self
                                .touches
                                .iter()
                                .filter(|(k, v)| **v == PointerKind::Finger && !self.ignored.contains(k))
                                .count();
                            if kind == PointerKind::Finger && live_fingers >= 4 {
                                // A whole hand on the glass: ignore every contact.
                                for &k in self.touches.keys() {
                                    if !self.ignored.contains(&k) {
                                        self.ignored.push(k);
                                    }
                                }
                                if let Some(a) = self.active.take()
                                    && a.emitted_start
                                {
                                    cancelled = true;
                                    ended = true;
                                }
                                self.multi = true;
                                continue;
                            }
                            if kind == PointerKind::Finger && live_fingers >= 2 {
                                // Pinch / two-finger pan: kill any finger stroke in progress.
                                self.multi = true;
                                if let Some(a) = self.active.take()
                                    && a.emitted_start
                                {
                                    cancelled = true;
                                    ended = true;
                                }
                                continue;
                            }
                            if self.multi || self.active.is_some() || !hit_ok(*pos) {
                                continue;
                            }
                            self.fling = Vec2::ZERO;
                            let pan_only = kind == PointerKind::Finger && !cfg.finger_draws;
                            self.active = Some(Active {
                                kind,
                                id: Some(id),
                                start_pos: *pos,
                                start_t: t,
                                pending: kind == PointerKind::Finger && !pan_only,
                                pan_only,
                                emitted_start: false,
                                last_pos: *pos,
                                buffered: Vec::new(),
                                travel: 0.0,
                                pan_started: false,
                                pending_pan: Vec2::ZERO,
                            });
                            let pt = InputPoint { pos: *pos, pressure: force.map(norm_force), tilt: m.tilt.unwrap_or_else(|| pen_tilt(id)), t };
                            if kind == PointerKind::Pen {
                                started = true;
                                start_kind = kind;
                                start_pos = *pos;
                                pts.push(pt);
                                if let Some(a) = self.active.as_mut() {
                                    a.emitted_start = true;
                                }
                            } else if let Some(a) = self.active.as_mut() {
                                a.buffered.push(pt);
                            }
                        }
                        TouchPhase::Move => {
                            if self.touches.get(&id) == Some(&PointerKind::Finger) && !self.ignored.contains(&id) {
                                self.finger_pos.insert(id, *pos);
                            }
                            if self.touches.get(&id) == Some(&PointerKind::Pen) {
                                self.last_pen_t = t;
                            }
                            if let Some(tr) = self.tap.as_mut()
                                && let Some(o) = tr.origin.get(&id)
                                && o.distance(*pos) > 14.0
                            {
                                tr.moved = true;
                            }
                            if self.multi || self.ignored.contains(&id) {
                                continue;
                            }
                            if let Some(a) = self.active.as_mut()
                                && a.id == Some(id)
                            {
                                let pt = InputPoint { pos: *pos, pressure: force.map(norm_force), tilt: m.tilt.unwrap_or_else(|| pen_tilt(id)), t };
                                if a.pan_only {
                                    let d = *pos - a.last_pos;
                                    if cfg.finger_pans {
                                        a.travel += d.length();
                                        a.pending_pan += d;
                                        if !a.pan_started && a.travel >= cfg.pan_hysteresis_px {
                                            a.pan_started = true;
                                        }
                                        if a.pan_started {
                                            let step = a.pending_pan;
                                            a.pending_pan = Vec2::ZERO;
                                            pan += step;
                                            self.pan_velocity_sample = step / dt as f32;
                                            self.pan_hist.push((t, step));
                                            self.pan_hist.retain(|(ht, _)| t - ht <= 0.10);
                                        }
                                    }
                                } else if a.pending {
                                    a.buffered.push(pt);
                                } else {
                                    pts.push(pt);
                                }
                                a.last_pos = *pos;
                            }
                        }
                        TouchPhase::End | TouchPhase::Cancel => {
                            if self.touches.get(&id) == Some(&PointerKind::Pen) {
                                self.last_pen_t = t;
                            }
                            if self.touches.get(&id) == Some(&PointerKind::Finger)
                                && let Some(tr) = self.tap.as_mut()
                            {
                                tr.down = tr.down.saturating_sub(1);
                                if tr.down == 0 {
                                    let tr = self.tap.take().unwrap();
                                    if !tr.moved
                                        && tr.max_fingers >= 2
                                        && t - tr.start_t < 0.3
                                        && !matches!(phase, TouchPhase::Cancel)
                                    {
                                        out.tap_fingers = tr.max_fingers.min(3);
                                    }
                                }
                            }
                            self.touches.remove(&id);
                            self.finger_pos.remove(&id);
                            self.finger_start.remove(&id);
                            self.provisional.retain(|p| *p != id);
                            self.ignored.retain(|i| *i != id);
                            if let Some(a) = self.active.as_ref()
                                && a.id == Some(id)
                            {
                                let a = self.active.take().unwrap();
                                let is_cancel = matches!(phase, TouchPhase::Cancel);
                                if a.pan_only && !a.pan_started {
                                    self.pan_hist.clear();
                                } else if a.pan_only {
                                    // Velocity handoff: average over the last ~100 ms, not the last frame.
                                    let span = self.pan_hist.first().map(|(ht, _)| (t - ht).max(0.016)).unwrap_or(0.016);
                                    let total: Vec2 = self.pan_hist.iter().map(|(_, d)| *d).fold(Vec2::ZERO, |a, b| a + b);
                                    self.fling = if self.pan_hist.is_empty() { self.pan_velocity_sample } else { total / span as f32 };
                                    self.pan_hist.clear();
                                } else if a.pending && !self.multi && !is_cancel {
                                    // Quick finger tap / flick under the delay: commit as a whole.
                                    started = true;
                                    start_kind = a.kind;
                                    start_pos = a.start_pos;
                                    pts.extend(a.buffered.iter().copied());
                                    ended = true;
                                } else if (a.emitted_start || a.pending)
                                    && a.emitted_start {
                                        ended = true;
                                        cancelled = is_cancel;
                                        if !is_cancel {
                                            pts.push(InputPoint { pos: *pos, pressure: force.map(norm_force), tilt: m.tilt.unwrap_or_else(|| pen_tilt(id)), t });
                                        }
                                    }
                            }
                            if self.touches.is_empty() {
                                self.multi = false;
                                self.tap = None;
                                self.ignored.clear();
                            }
                        }
                    }
                }
                Event::PointerMoved(pos) if !frame_has_touch && self.touches.is_empty() => {
                    self.mouse_seen = true;
                    self.last_pen_t = t;
                    if self.mouse_down
                        && let Some(a) = self.active.as_mut()
                        && a.kind == PointerKind::Mouse
                    {
                        pts.push(InputPoint { pos: *pos, pressure: None, tilt: [0.; 2], t });
                        a.last_pos = *pos;
                    }
                }
                Event::PointerButton { pos, button, pressed, .. }
                    if *button == egui::PointerButton::Primary
                        && !frame_has_touch
                        && self.touches.is_empty() =>
                {
                    self.mouse_seen = true;
                    self.last_pen_t = t;
                    if *pressed {
                        if hit_ok(*pos) && self.active.is_none() {
                            self.mouse_down = true;
                            self.active = Some(Active {
                                kind: PointerKind::Mouse,
                                id: None,
                                start_pos: *pos,
                                start_t: t,
                                pending: false,
                                pan_only: false,
                                emitted_start: true,
                                last_pos: *pos,
                                buffered: Vec::new(),
                                travel: 0.0,
                                pan_started: false,
                                pending_pan: Vec2::ZERO,
                            });
                            started = true;
                            start_kind = PointerKind::Mouse;
                            start_pos = *pos;
                            pts.push(InputPoint { pos: *pos, pressure: None, tilt: [0.; 2], t });
                        }
                    } else if self.mouse_down {
                        self.mouse_down = false;
                        if let Some(a) = self.active.take()
                            && a.kind == PointerKind::Mouse
                        {
                            pts.push(InputPoint { pos: *pos, pressure: None, tilt: [0.; 2], t });
                            ended = true;
                        }
                    }
                }
                Event::PointerGone if !frame_has_touch && self.mouse_down => {
                    self.mouse_down = false;
                    if self.active.take().is_some() {
                        ended = true;
                    }
                }
                _ => {}
            }
        }

        // Finger stroke that waited out the commit delay (no second finger arrived): start inking.
        if let Some(a) = self.active.as_mut()
            && a.pending
            && !self.multi
            && time - a.start_t >= FINGER_COMMIT_DELAY_S
        {
            a.pending = false;
            a.emitted_start = true;
            started = true;
            start_kind = a.kind;
            start_pos = a.start_pos;
            let mut buf = std::mem::take(&mut a.buffered);
            buf.append(&mut pts);
            pts = buf;
        }
        if self.active.as_ref().is_some_and(|a| a.pending) {
            out.animating = true;
        }

        // Momentum after a one-finger pan.
        // Apple's scroll deceleration: velocity *= 0.998 per millisecond (rate ~2.0 / s), so a
        // flick travels v * 0.5 s - the projected resting point.
        if self.touches.is_empty() && self.fling.length() > 20.0 {
            pan += self.fling * dt as f32;
            self.fling *= (-2.0 * dt as f32).exp();
            out.animating = true;
        } else if self.touches.is_empty() {
            self.fling = Vec2::ZERO;
        }
        if self.active.as_ref().is_some_and(|a| a.pan_only) {
            out.animating = true;
        }

        // Pinch / two-finger pan from accepted fingers only
        let pen_active = self.active.as_ref().is_some_and(|a| matches!(a.kind, PointerKind::Pen | PointerKind::Mouse))
            || self.touches.values().any(|k| *k == PointerKind::Pen);
        let fingers: Vec<Pos2> = self
            .finger_pos
            .iter()
            .filter(|(k, _)| !self.ignored.contains(k))
            .map(|(_, p)| *p)
            .collect();
        if fingers.len() >= 2 && !pen_active {
            let n = fingers.len() as f32;
            let c = Pos2::new(fingers.iter().map(|p| p.x).sum::<f32>() / n, fingers.iter().map(|p| p.y).sum::<f32>() / n);
            let spread = fingers.iter().map(|p| p.distance(c)).sum::<f32>() / n;
            if let Some((pc, ps, pn)) = self.pinch_prev
                && pn == fingers.len()
                && ps > 4.0
            {
                out.pinch = Some(Pinch { center: c, zoom: spread / ps, translation: c - pc });
            }
            self.pinch_prev = Some((c, spread, fingers.len()));
        } else {
            self.pinch_prev = None;
        }

        out.pan = pan;
        if started || !pts.is_empty() || ended || cancelled {
            if started {
                self.last_start = start_pos;
                self.last_kind = Some(start_kind);
            }
            let kind = if started {
                start_kind
            } else {
                self.active.as_ref().map(|a| a.kind).or(self.last_kind).unwrap_or(start_kind)
            };
            let sp = if started {
                start_pos
            } else {
                self.active.as_ref().map(|a| a.start_pos).unwrap_or(self.last_start)
            };
            out.gesture = Some(GestureFrame {
                kind,
                started,
                start_pos: sp,
                points: pts,
                ended,
                cancelled,
            });
        }
        out
    }
}

/// Stylus pressure curve: slightly soft at low force so light strokes stay thin and smooth.
#[cfg(all(windows, not(test)))]
fn is_stylus(id: u64, _: Option<f32>) -> bool {
    use windows_sys::Win32::UI::{Input::Pointer::GetPointerType, WindowsAndMessaging::PT_PEN};
    let mut kind = 0;
    // Touch screens can report force too. Unknown Windows contacts take the finger path.
    unsafe { GetPointerType(id as u32, &mut kind) != 0 && kind == PT_PEN }
}

#[cfg(any(not(windows), test))]
fn is_stylus(_: u64, force: Option<f32>) -> bool { force.is_some() }

#[cfg(windows)]
fn pen_tilt(id: u64) -> [f32; 2] {
    use windows_sys::Win32::UI::Input::Pointer::{GetPointerPenInfo, POINTER_PEN_INFO};
    let mut info = std::mem::MaybeUninit::<POINTER_PEN_INFO>::uninit();
    unsafe {
        if GetPointerPenInfo(id as u32, info.as_mut_ptr()) != 0 {
            let info = info.assume_init();
            return [info.tiltX as f32, info.tiltY as f32];
        }
    }
    [0.; 2]
}
#[cfg(not(windows))]
fn pen_tilt(_: u64) -> [f32; 2] { [0.; 2] }

pub fn norm_force(f: f32) -> f32 {
    f.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{TouchDeviceId, TouchId};

    fn touch(id: u64, phase: TouchPhase, x: f32, y: f32, force: Option<f32>) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(0),
            id: TouchId(id),
            phase,
            pos: Pos2::new(x, y),
            force,
        }
    }
    const OK: fn(Pos2) -> bool = |_| true;
    fn cfg(finger: bool) -> InputConfig {
        InputConfig::basic(finger, 0.65, true, 8.0)
    }

    #[test]
    fn a_pen_touch_is_not_a_finger_so_strict_palm_rejection_cannot_block_it() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, Some(0.6))], 1.0, 0.016, cfg(false), &OK);
        assert!(!t.finger_down(), "a stylus contact (touch with force) is not a finger");
        t.process(&[touch(1, TouchPhase::End, 10.0, 10.0, Some(0.0))], 1.1, 0.016, cfg(false), &OK);
        t.process(&[touch(2, TouchPhase::Start, 50.0, 50.0, None)], 2.0, 0.016, cfg(false), &OK);
        assert!(t.finger_down(), "a bare touch is a finger");
    }

    #[test]
    fn pen_draws_instantly_with_every_sample_and_pressure() {
        let mut t = InputTracker::default();
        let ev = vec![
            touch(1, TouchPhase::Start, 10.0, 10.0, Some(0.2)),
            touch(1, TouchPhase::Move, 12.0, 11.0, Some(0.5)),
            touch(1, TouchPhase::Move, 14.0, 12.0, Some(0.8)),
        ];
        let o = t.process(&ev, 1.0, 0.016, cfg(false), &OK);
        let g = o.gesture.unwrap();
        assert_eq!(g.kind, PointerKind::Pen);
        assert!(g.started);
        assert_eq!(g.points.len(), 3);
        assert_eq!(g.points[2].pressure, Some(0.8));
        let o = t.process(&[touch(1, TouchPhase::End, 15.0, 12.0, Some(0.0))], 1.016, 0.016, cfg(false), &OK);
        assert!(o.gesture.unwrap().ended);
    }

    #[test]
    fn two_finger_pinch_never_draws_even_when_fingers_may_draw() {
        let mut t = InputTracker::default();
        let o = t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, None)], 1.0, 0.016, cfg(true), &OK);
        assert!(o.gesture.is_none(), "finger stroke must wait out the commit delay");
        let ev = vec![
            touch(2, TouchPhase::Start, 50.0, 10.0, None),
            touch(1, TouchPhase::Move, 5.0, 10.0, None),
            touch(2, TouchPhase::Move, 60.0, 10.0, None),
        ];
        let o = t.process(&ev, 1.03, 0.016, cfg(true), &OK);
        assert!(o.gesture.is_none());
        let o = t.process(&[touch(1, TouchPhase::Move, 4.0, 10.0, None)], 1.2, 0.016, cfg(true), &OK);
        assert!(o.gesture.is_none());
        t.process(&[touch(1, TouchPhase::End, 4.0, 10.0, None), touch(2, TouchPhase::End, 60.0, 10.0, None)], 1.3, 0.016, cfg(true), &OK);
        assert!(!t.is_multi_touch());
    }

    #[test]
    fn strict_mode_finger_only_pans() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, None)], 1.0, 0.016, cfg(false), &OK);
        let o = t.process(&[touch(1, TouchPhase::Move, 10.0, 30.0, None)], 1.016, 0.016, cfg(false), &OK);
        assert!(o.gesture.is_none());
        assert!((o.pan.y - 20.0).abs() < 1e-3);
    }

    #[test]
    fn palm_is_ignored_while_pen_is_down() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, Some(0.5))], 1.0, 0.016, cfg(true), &OK);
        let o = t.process(
            &[touch(2, TouchPhase::Start, 200.0, 200.0, None), touch(2, TouchPhase::Move, 210.0, 220.0, None), touch(1, TouchPhase::Move, 20.0, 10.0, Some(0.6))],
            1.016, 0.016, cfg(true), &OK,
        );
        let g = o.gesture.unwrap();
        assert!(!g.cancelled);
        assert_eq!(g.points.len(), 1);
        assert_eq!(o.pan, Vec2::ZERO);
    }

    #[test]
    fn mouse_draws_without_drag_threshold() {
        let mut t = InputTracker::default();
        let ev = vec![
            Event::PointerMoved(Pos2::new(5.0, 5.0)),
            Event::PointerButton { pos: Pos2::new(5.0, 5.0), button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() },
            Event::PointerMoved(Pos2::new(6.0, 5.0)),
            Event::PointerMoved(Pos2::new(7.0, 5.0)),
        ];
        let g = t.process(&ev, 1.0, 0.016, cfg(false), &OK).gesture.unwrap();
        assert_eq!(g.kind, PointerKind::Mouse);
        assert_eq!(g.points.len(), 3);
    }

    #[test]
    fn finger_right_after_pen_lift_is_a_palm() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, Some(0.5))], 1.0, 0.016, cfg(true), &OK);
        t.process(&[touch(1, TouchPhase::End, 12.0, 10.0, Some(0.0))], 1.1, 0.016, cfg(true), &OK);
        t.process(&[touch(2, TouchPhase::Start, 300.0, 300.0, None)], 1.2, 0.016, cfg(true), &OK);
        let o = t.process(&[touch(2, TouchPhase::Move, 310.0, 320.0, None)], 1.4, 0.016, cfg(true), &OK);
        assert!(o.gesture.is_none());
        // After the window a finger is a finger again.
        t.process(&[touch(2, TouchPhase::End, 310.0, 320.0, None)], 1.5, 0.016, cfg(true), &OK);
        t.process(&[touch(3, TouchPhase::Start, 50.0, 50.0, None)], 2.5, 0.016, cfg(true), &OK);
        let o = t.process(&[], 2.6, 0.016, cfg(true), &OK);
        assert!(o.gesture.is_some());
    }

    #[test]
    fn two_and_three_finger_taps_report_count() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, None), touch(2, TouchPhase::Start, 60.0, 10.0, None)], 1.0, 0.016, cfg(false), &OK);
        let o = t.process(&[touch(1, TouchPhase::End, 10.0, 10.0, None), touch(2, TouchPhase::End, 60.0, 10.0, None)], 1.1, 0.016, cfg(false), &OK);
        assert_eq!(o.tap_fingers, 2);
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, None), touch(2, TouchPhase::Start, 60.0, 10.0, None), touch(3, TouchPhase::Start, 110.0, 10.0, None)], 2.0, 0.016, cfg(false), &OK);
        let o = t.process(&[touch(1, TouchPhase::End, 10.0, 10.0, None), touch(2, TouchPhase::End, 60.0, 10.0, None), touch(3, TouchPhase::End, 110.0, 10.0, None)], 2.1, 0.016, cfg(false), &OK);
        assert_eq!(o.tap_fingers, 3);
    }

    #[test]
    fn pressure_curves_shape_response() {
        assert!(map_pressure(0.25, PressureCurve::Soft, true) > map_pressure(0.25, PressureCurve::Linear, true));
        assert!(map_pressure(0.25, PressureCurve::Firm, true) < map_pressure(0.25, PressureCurve::Linear, true));
        assert_eq!(map_pressure(0.9, PressureCurve::Linear, false), 0.5);
    }

    #[test]
    fn palm_cannot_pan_or_pinch_while_pen_is_down() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, Some(0.4))], 1.0, 0.016, cfg(false), &OK);
        // two palm contacts land and drag
        let ev = vec![
            touch(2, TouchPhase::Start, 300.0, 300.0, None),
            touch(3, TouchPhase::Start, 340.0, 320.0, None),
            touch(2, TouchPhase::Move, 300.0, 380.0, None),
            touch(3, TouchPhase::Move, 340.0, 400.0, None),
            touch(1, TouchPhase::Move, 20.0, 10.0, Some(0.5)),
        ];
        let o = t.process(&ev, 1.016, 0.016, cfg(false), &OK);
        assert_eq!(o.pan, Vec2::ZERO);
        assert!(o.pinch.is_none());
        assert!(o.gesture.is_some_and(|g| !g.cancelled));
    }

    #[test]
    fn mouse_hover_counts_as_pen_proximity_for_palm_window() {
        let mut t = InputTracker::default();
        // pen that reports as a mouse: hover moves, then the hand lands
        t.process(&[Event::PointerMoved(Pos2::new(5.0, 5.0))], 1.0, 0.016, cfg(false), &OK);
        t.process(&[touch(9, TouchPhase::Start, 200.0, 200.0, None)], 1.2, 0.016, cfg(false), &OK);
        let o = t.process(&[touch(9, TouchPhase::Move, 200.0, 260.0, None)], 1.25, 0.016, cfg(false), &OK);
        assert_eq!(o.pan, Vec2::ZERO, "palm landing during pen hover must not scroll");
    }

    #[test]
    fn finger_pan_needs_hysteresis_and_can_be_disabled() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, None)], 5.0, 0.016, cfg(false), &OK);
        let o = t.process(&[touch(1, TouchPhase::Move, 10.0, 14.0, None)], 5.016, 0.016, cfg(false), &OK);
        assert_eq!(o.pan, Vec2::ZERO, "4 px jitter is not a pan");
        let o = t.process(&[touch(1, TouchPhase::Move, 10.0, 30.0, None)], 5.032, 0.016, cfg(false), &OK);
        assert!((o.pan.y - 20.0).abs() < 1e-3, "no lost distance once the pan begins: {:?}", o.pan);
        let mut off = cfg(false);
        off.finger_pans = false;
        let mut t2 = InputTracker::default();
        t2.process(&[touch(1, TouchPhase::Start, 10.0, 10.0, None)], 6.0, 0.016, off, &OK);
        let o = t2.process(&[touch(1, TouchPhase::Move, 10.0, 90.0, None)], 6.016, 0.016, off, &OK);
        assert_eq!(o.pan, Vec2::ZERO);
    }

    #[test]
    fn own_pinch_reports_zoom_and_whole_hand_is_ignored() {
        let mut t = InputTracker::default();
        t.process(&[touch(1, TouchPhase::Start, 100.0, 100.0, None), touch(2, TouchPhase::Start, 200.0, 100.0, None)], 8.0, 0.016, cfg(false), &OK);
        t.process(&[], 8.016, 0.016, cfg(false), &OK);
        let o = t.process(&[touch(1, TouchPhase::Move, 80.0, 100.0, None), touch(2, TouchPhase::Move, 220.0, 100.0, None)], 8.032, 0.016, cfg(false), &OK);
        let p = o.pinch.expect("pinch");
        assert!(p.zoom > 1.3, "{}", p.zoom);
        let mut h = InputTracker::default();
        let ev: Vec<Event> = (0..5).map(|i| touch(i, TouchPhase::Start, 50.0 + i as f32 * 30.0, 50.0, None)).collect();
        let o = h.process(&ev, 9.0, 0.016, cfg(true), &OK);
        assert!(o.gesture.is_none() && o.pinch.is_none());
    }

    // ---- native pen end to end ------------------------------------------------------------

    mod native {
        use super::*;
        use crate::engine::pen::{self, PalmMode, PenConfig, PenPacket, PenPhysical, PenSession, PressureResponse};

        fn pk(t: f64, x: f32, y: f32, raw: u32, contact: bool, tilt: [f32; 2]) -> PenPacket {
            PenPacket {
                pointer_id: 9,
                pos_px: [x, y],
                pressure_raw: raw,
                pressure_max: 4095,
                tilt_deg: tilt,
                rotation_deg: 0.0,
                time_ms: t,
                physical: PenPhysical { in_range: true, in_contact: contact, ..Default::default() },
            }
        }

        fn frame(tr: &mut InputTracker, session: &mut PenSession, packets: &[PenPacket], now: f64) -> FrameOutput {
            let (points, _) = session.ingest(packets, now, 1.0);
            let cfg = cfg(session);
            let (native, hover_t) = pen::points_to_events(&points);
            if let Some(t) = hover_t {
                tr.note_pen_presence(t);
            }
            let (events, meta): (Vec<_>, Vec<_>) = native.into_iter().unzip();
            tr.process_with_meta(&events, &meta, now, 1.0 / 60.0, cfg, &|_| true)
        }

        fn cfg(session: &PenSession) -> InputConfig {
            InputConfig { palm: PalmMode::Strict, pen_in_range: session.in_range, pen_in_contact: session.in_contact, ..InputConfig::basic(false, 0.65, true, 8.0) }
        }

        #[test]
        fn every_coalesced_report_reaches_the_stroke_with_its_tilt_and_pressure() {
            let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
            let mut tr = InputTracker::default();
            // Eight reports in one frame (a 240 Hz pen at 30 fps), each leaning a bit more.
            let packets: Vec<PenPacket> = (0..8).map(|i| pk(1000.0 + i as f64 * 4.0, 100.0 + i as f32 * 5.0, 80.0, 500 * (i + 1), true, [i as f32 * 5.0, -(i as f32)])).collect();
            let out = frame(&mut tr, &mut s, &packets, 5.0);
            let g = out.gesture.expect("a gesture");
            assert!(g.started && !g.ended);
            assert_eq!(g.points.len(), 8, "no report is dropped or merged");
            assert!(g.points.windows(2).all(|w| w[0].t < w[1].t), "hardware order and time are kept");
            assert_eq!(g.points[3].tilt, [15.0, -3.0], "tilt rides on each sample");
            assert!((g.points[7].pressure.unwrap() - 4000.0 / 4095.0).abs() < 1e-5, "raw pressure goes through unchanged");
            assert_eq!(g.kind, PointerKind::Pen);
        }

        #[test]
        fn hover_makes_no_ink_but_the_pen_lift_ends_the_stroke() {
            let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
            let mut tr = InputTracker::default();
            let out = frame(&mut tr, &mut s, &[pk(0.0, 50.0, 50.0, 0, false, [0.0; 2]), pk(4.0, 52.0, 50.0, 0, false, [0.0; 2])], 1.0);
            assert!(out.gesture.is_none(), "hovering never draws");
            let out = frame(&mut tr, &mut s, &[pk(8.0, 54.0, 50.0, 900, true, [0.0; 2]), pk(12.0, 60.0, 50.0, 1200, true, [0.0; 2])], 1.02);
            assert!(out.gesture.as_ref().is_some_and(|g| g.started));
            let out = frame(&mut tr, &mut s, &[pk(16.0, 64.0, 50.0, 0, false, [0.0; 2])], 1.04);
            assert!(out.gesture.is_some_and(|g| g.ended), "lifting the pen ends the stroke");
        }

        fn finger(id: u64, phase: TouchPhase, x: f32, y: f32) -> Event {
            Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(id), phase, pos: Pos2::new(x, y), force: None }
        }

        #[test]
        fn a_lone_finger_beside_a_hovering_pen_is_a_palm_but_two_together_pinch() {
            let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
            let mut tr = InputTracker::default();
            frame(&mut tr, &mut s, &[pk(0.0, 10.0, 10.0, 0, false, [0.0; 2])], 1.0);
            assert!(s.in_range && !s.in_contact);
            let c = cfg(&s);
            // One finger lands and drags: ignored, so it neither draws nor pans.
            let ev = [finger(1, TouchPhase::Start, 300.0, 300.0), finger(1, TouchPhase::Move, 340.0, 340.0)];
            let out = tr.process(&ev, 1.1, 1.0 / 60.0, c, &|_| true);
            assert!(out.gesture.is_none() && out.pan == Vec2::ZERO, "a single finger beside the pen does nothing");
            tr.process(&[finger(1, TouchPhase::End, 340.0, 340.0)], 1.2, 1.0 / 60.0, c, &|_| true);

            // Two fingers landing together: a pinch gets through.
            let mut tr = InputTracker::default();
            tr.process(&[finger(1, TouchPhase::Start, 200.0, 300.0), finger(2, TouchPhase::Start, 300.0, 300.0)], 2.0, 1.0 / 60.0, c, &|_| true);
            assert!(tr.is_multi_touch(), "two fingers together form a multi-touch gesture");
            let out = tr.process(&[finger(1, TouchPhase::Move, 180.0, 300.0), finger(2, TouchPhase::Move, 320.0, 300.0)], 2.02, 1.0 / 60.0, c, &|_| true);
            assert!(out.pinch.is_some_and(|p| p.zoom > 1.0), "and it zooms");
        }

        #[test]
        fn touch_is_ignored_entirely_while_the_nib_is_down() {
            let mut s = PenSession::new(PenConfig::default(), PressureResponse::default());
            let mut tr = InputTracker::default();
            frame(&mut tr, &mut s, &[pk(0.0, 10.0, 10.0, 800, true, [0.0; 2])], 1.0);
            assert!(s.in_contact);
            let c = cfg(&s);
            tr.process(&[finger(1, TouchPhase::Start, 200.0, 300.0), finger(2, TouchPhase::Start, 300.0, 300.0)], 1.01, 1.0 / 60.0, c, &|_| true);
            assert!(!tr.is_multi_touch(), "not even two fingers pinch while writing");
        }

        #[test]
        fn with_palm_rejection_off_touch_behaves_as_before() {
            let mut s = PenSession::new(PenConfig { palm: PalmMode::Off, ..Default::default() }, PressureResponse::default());
            let mut tr = InputTracker::default();
            frame(&mut tr, &mut s, &[pk(0.0, 10.0, 10.0, 0, false, [0.0; 2])], 1.0);
            let c = InputConfig { palm: PalmMode::Off, pen_in_range: true, ..InputConfig::basic(false, 0.0, true, 8.0) };
            let out = tr.process(&[finger(1, TouchPhase::Start, 300.0, 300.0), finger(1, TouchPhase::Move, 380.0, 300.0)], 2.0, 1.0 / 60.0, c, &|_| true);
            assert!(out.pan.length() > 0.0 || out.gesture.is_some(), "touch still works when rejection is off");
        }

        #[test]
        fn duplicate_egui_pen_events_are_filtered_out() {
            let ids: std::collections::HashSet<u64> = [9u64].into_iter().collect();
            let pen_touch = Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(9), phase: TouchPhase::Move, pos: Pos2::ZERO, force: Some(0.5) };
            let finger_touch = finger(4, TouchPhase::Move, 0.0, 0.0);
            assert!(pen::is_pen_duplicate(&pen_touch, &ids, false));
            assert!(!pen::is_pen_duplicate(&finger_touch, &ids, true), "real fingers are kept");
            assert!(pen::is_pen_duplicate(&Event::PointerMoved(Pos2::ZERO), &ids, true), "mouse copy dropped while the pen is near");
            assert!(!pen::is_pen_duplicate(&Event::PointerMoved(Pos2::ZERO), &ids, false), "a real mouse works when the pen is away");
        }
    }
}
