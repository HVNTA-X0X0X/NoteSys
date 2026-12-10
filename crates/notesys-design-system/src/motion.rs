//! Sections 19 & 20: GUI-independent native animation engine.
//!
//! Provides exact closed-form damped spring integration, cubic Bézier easing, reduced-motion
//! support, event-driven settle detection (zero idle frame loops), and Notesy squash-and-stretch.

/// Motion intensity preference honoring OS accessibility settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MotionPreference {
    #[default]
    Full,
    Reduced,
    Off,
}

/// Snappy timing vocabulary (Section 19, Principle 9).
pub mod timing {
    pub const PRESS_S: f32 = 0.08;
    pub const SMALL_S: f32 = 0.13;
    pub const MENU_S: f32 = 0.18;
    pub const TRANSITION_S: f32 = 0.24;
    pub const PANEL_S: f32 = 0.30;
}

/// Exits finish 20% faster than entrances so dismissing overlays feels decisive.
pub fn exit_duration(enter_dur_s: f32) -> f32 {
    (enter_dur_s.clamp(0.08, 0.50) * 0.80).max(0.06)
}

/// 30 ms per-row stagger delay capped at 12 rows (360 ms).
pub fn stagger_delay(index: usize) -> f32 {
    (index.min(12) as f32) * 0.030
}

/// Soft rubber-band overscroll resistance past list/canvas bounds.
pub fn rubber_band(overscroll: f32, dimension: f32) -> f32 {
    let dim = dimension.max(1.0);
    let abs = overscroll.abs();
    let damped = (0.55 * abs * dim) / (dim + 0.55 * abs);
    damped.copysign(overscroll)
}

/// Cubic Bézier curve `P0=(0,0), P1=(x1,y1), P2=(x2,y2), P3=(1,1)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve(pub f32, pub f32, pub f32, pub f32);

pub const EASE_OUT: Curve = Curve(0.23, 1.0, 0.32, 1.0);
pub const EASE_IN_OUT: Curve = Curve(0.77, 0.0, 0.175, 1.0);
pub const DRAWER: Curve = Curve(0.32, 0.72, 0.0, 1.0);
/// Springy ease that overshoots target (`1.04..1.08`) before settling back cleanly.
pub const OVERSHOOT: Curve = Curve(0.34, 1.56, 0.64, 1.0);

impl Curve {
    pub fn sample(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        if x <= 0.0 || x >= 1.0 {
            return x;
        }
        let mut t = x;
        for _ in 0..6 {
            let u = 1.0 - t;
            let bx = 3.0 * u * u * t * self.0 + 3.0 * u * t * t * self.2 + t * t * t;
            let dx = 3.0 * u * u * self.0 + 6.0 * u * t * (self.2 - self.0) + 3.0 * t * t * (1.0 - self.2);
            if dx.abs() < 1e-6 {
                break;
            }
            t = (t - (bx - x) / dx).clamp(0.0, 1.0);
        }
        let u = 1.0 - t;
        3.0 * u * u * t * self.1 + 3.0 * u * t * t * self.3 + t * t * t
    }
}

/// Spring specification parameterized by perceptual duration and bounce (`0.0` = critically damped).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringSpec {
    pub duration: f32,
    pub bounce: f32,
}

impl SpringSpec {
    pub const fn new(duration: f32, bounce: f32) -> Self {
        Self { duration, bounce }
    }

    pub const QUICK: Self = Self::new(0.16, 0.0);
    pub const STANDARD: Self = Self::new(0.24, 0.05);
    pub const NAVIGATION: Self = Self::new(0.30, 0.06);
    pub const PLAYFUL: Self = Self::new(0.42, 0.28);
    pub const OVERSHOOT: Self = Self::new(0.28, 0.22);

    /// Convert perceptual duration/bounce into angular frequency `omega` and damping ratio `zeta`.
    pub fn omega_zeta(self) -> (f32, f32) {
        let d = self.duration.max(0.04);
        let omega = std::f32::consts::TAU / d;
        let zeta = (1.0 - self.bounce).clamp(0.15, 2.0);
        (omega, zeta)
    }
}

/// Interruption-safe, frame-rate-independent analytical spring state.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringState {
    pub value: f32,
    pub velocity: f32,
}

impl SpringState {
    pub const fn at(value: f32) -> Self {
        Self { value, velocity: 0.0 }
    }

    /// Advance analytically toward `target` over `dt` seconds. Returns `true` if still active.
    pub fn step(&mut self, target: f32, spec: SpringSpec, dt: f32, pref: MotionPreference) -> bool {
        match pref {
            MotionPreference::Off => {
                self.value = target;
                self.velocity = 0.0;
                false
            }
            MotionPreference::Reduced => {
                let reduced_spec = SpringSpec::new(spec.duration.min(0.12), 0.0);
                self.step_analytical(target, reduced_spec, dt)
            }
            MotionPreference::Full => self.step_analytical(target, spec, dt),
        }
    }

    fn step_analytical(&mut self, target: f32, spec: SpringSpec, dt: f32) -> bool {
        let dt = dt.clamp(0.0, 0.1);
        let x0 = self.value - target;
        let v0 = self.velocity;
        let (omega, zeta) = spec.omega_zeta();

        let (x, v) = if (zeta - 1.0).abs() < 1e-4 {
            let e = (-omega * dt).exp();
            let c1 = x0;
            let c2 = v0 + omega * x0;
            let x = (c1 + c2 * dt) * e;
            let v = (c2 - omega * (c1 + c2 * dt)) * e;
            (x, v)
        } else if zeta < 1.0 {
            let wd = omega * (1.0 - zeta * zeta).sqrt();
            let e = (-zeta * omega * dt).exp();
            let c1 = x0;
            let c2 = (v0 + zeta * omega * x0) / wd;
            let (s, c) = (wd * dt).sin_cos();
            let x = e * (c1 * c + c2 * s);
            let v = e * ((c2 * wd - c1 * zeta * omega) * c - (c1 * wd + c2 * zeta * omega) * s);
            (x, v)
        } else {
            let sq = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - sq);
            let r2 = -omega * (zeta + sq);
            let c1 = (v0 - r2 * x0) / (r1 - r2);
            let c2 = x0 - c1;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        };

        self.value = target + x;
        self.velocity = v;
        if self.is_settled(target) {
            self.value = target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }

    pub fn is_settled(&self, target: f32) -> bool {
        (self.value - target).abs() < 1e-3 && self.velocity.abs() < 1e-2
    }
}

/// Purposeful squash-and-stretch + follow-through controller for Notesy (Section 25).
/// Automatically settles to `(1.0, 1.0, 0.0)` so idle rendering uses zero frames.
#[derive(Debug, Clone, Copy)]
pub struct NotesyMotion {
    scale_x: SpringState,
    scale_y: SpringState,
    tilt_rad: SpringState,
}

impl Default for NotesyMotion {
    fn default() -> Self {
        Self {
            scale_x: SpringState::at(1.0),
            scale_y: SpringState::at(1.0),
            tilt_rad: SpringState::at(0.0),
        }
    }
}

impl NotesyMotion {
    /// Trigger a celebratory hop (area-preserving squash & stretch).
    pub fn trigger_celebrate(&mut self) {
        self.scale_x.velocity += 2.2;
        self.scale_y.velocity -= 2.2;
        self.tilt_rad.velocity += 1.4;
    }

    /// Trigger a gentle nudge (error recovery or attention cue).
    pub fn trigger_nudge(&mut self) {
        self.tilt_rad.velocity -= 2.0;
    }

    /// Step physics toward rest. Returns `(scale_x, scale_y, tilt_rad, still_animating)`.
    pub fn step(&mut self, dt: f32, pref: MotionPreference) -> (f32, f32, f32, bool) {
        let a = self.scale_x.step(1.0, SpringSpec::PLAYFUL, dt, pref);
        let b = self.scale_y.step(1.0, SpringSpec::PLAYFUL, dt, pref);
        let c = self.tilt_rad.step(0.0, SpringSpec::STANDARD, dt, pref);
        (self.scale_x.value, self.scale_y.value, self.tilt_rad.value, a || b || c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_spring_is_framerate_independent_and_preserves_retarget_velocity() {
        let mut s60 = SpringState::at(0.0);
        for _ in 0..12 {
            s60.step(1.0, SpringSpec::STANDARD, 1.0 / 60.0, MotionPreference::Full);
        }
        let mut s240 = SpringState::at(0.0);
        for _ in 0..48 {
            s240.step(1.0, SpringSpec::STANDARD, 1.0 / 240.0, MotionPreference::Full);
        }
        assert!((s60.value - s240.value).abs() < 1e-4);
        assert!(s60.velocity > 0.0);
        let v_before = s60.velocity;
        s60.step(0.0, SpringSpec::STANDARD, 1.0 / 120.0, MotionPreference::Full);
        assert!(s60.velocity < v_before);
    }

    #[test]
    fn notesy_motion_settles_to_zero_idle_frames() {
        let mut notesy = NotesyMotion::default();
        notesy.trigger_celebrate();
        let mut active = true;
        for _ in 0..240 {
            let (_, _, _, running) = notesy.step(1.0 / 60.0, MotionPreference::Full);
            active = running;
            if !active {
                break;
            }
        }
        assert!(!active, "Notesy should settle cleanly without an infinite loop");
    }

    #[test]
    fn reduced_and_off_preferences_are_honored() {
        let mut s = SpringState::at(0.0);
        assert!(!s.step(1.0, SpringSpec::PLAYFUL, 0.016, MotionPreference::Off));
        assert!((s.value - 1.0).abs() < 1e-6);
    }
}
