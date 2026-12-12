//! NSM UI UI: Unified Design System Core uniting Nexus UI physics, Honest UI state integrity,
//! BoardUI dashboard rigor, and Kokonut UI hairline craft.
//!
//! Pure, GUI-independent Rust with zero heap allocations in steady-state frame updates.

use crate::motion::{MotionPreference, SpringSpec, SpringState};
use crate::tokens::{Rgba, SemanticPalette, typography};

/// BoardUI 5-step typography ladder mapped to NoteSys optical tracking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeRole {
    Display,
    Title,
    Headline,
    Body,
    MonoCaption,
}

impl TypeRole {
    #[inline]
    pub const fn size_px(self) -> f32 {
        match self {
            Self::Display => typography::DISPLAY,
            Self::Title => typography::PAGE_TITLE,
            Self::Headline => typography::SECTION_HEADING,
            Self::Body => typography::BODY_UI,
            Self::MonoCaption => typography::MICRO,
        }
    }

    #[inline]
    pub const fn is_mono(self) -> bool {
        matches!(self, Self::MonoCaption)
    }

    #[inline]
    pub const fn is_semibold(self) -> bool {
        matches!(self, Self::Display | Self::Title | Self::Headline)
    }
}

/// Honest UI explicit surface elevation tiers (strictly derived from `SemanticPalette`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceTier {
    /// Level 0: Root canvas & window backdrop (`#000000` on AMOLED).
    Canvas,
    /// Level 1: Navigation rails, sidebars, primary workspace panels.
    Base,
    /// Level 2: Cards, grouped settings frames, recessed tracks.
    Raised,
    /// Level 3: Popovers, command palette, floating docks, sheets.
    Overlay,
}

impl SurfaceTier {
    #[inline]
    pub const fn fill(self, pal: SemanticPalette) -> Rgba {
        match self {
            Self::Canvas => pal.app_bg,
            Self::Base => pal.surface_primary,
            Self::Raised => pal.card,
            Self::Overlay => pal.surface_elevated,
        }
    }

    #[inline]
    pub const fn border(self, pal: SemanticPalette) -> Rgba {
        match self {
            Self::Canvas | Self::Base | Self::Raised => pal.border_subtle,
            Self::Overlay => pal.border_strong,
        }
    }
}

/// Honest UI explicit interactive control status (components never fabricate progress).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ControlStatus {
    #[default]
    Idle,
    Loading,
    Success,
    Error,
}

/// Honest UI form field validation state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FieldValidity {
    #[default]
    Neutral,
    Valid,
    Warning,
    Invalid,
}

impl FieldValidity {
    #[inline]
    pub const fn border_color(self, pal: SemanticPalette) -> Rgba {
        match self {
            Self::Neutral => pal.border_subtle,
            Self::Valid => pal.success,
            Self::Warning => pal.warning,
            Self::Invalid => pal.danger,
        }
    }
}

/// Honest UI overlay responsibility taxonomy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OverlayRole {
    /// Focused blocking or destructive decision requiring explicit confirmation.
    Dialog,
    /// Side panel, inspector, or multi-page settings drawer.
    Sheet,
    /// Contextual control menu anchored to a trigger.
    Popover,
    /// Passive transient feedback that does not steal focus.
    Toast,
}

/// Kokonut / NSM UI optical concentric inner radius snapped to the 4 px grid (minimum 4 px).
#[inline]
pub const fn concentric_inner_4px(outer: u8, pad: u8) -> u8 {
    let raw = outer.saturating_sub(pad);
    if raw <= 4 {
        4
    } else {
        ((raw + 2) / 4) * 4
    }
}

/// Nexus UI proximity-magnified floating dock physics (`Magnify Dock` / `Glow Dock`).
///
/// Computes smooth cosine proximity lift across `N` items and integrates each item's
/// scale with an analytical damped spring so mid-flight interruptions preserve momentum.
#[derive(Debug, Clone, Copy)]
pub struct MagnifyDockState<const N: usize> {
    pub scales: [SpringState; N],
    pub max_scale: f32,
    pub influence_px: f32,
}

impl<const N: usize> MagnifyDockState<N> {
    pub const fn new(max_scale: f32, influence_px: f32) -> Self {
        Self {
            scales: [SpringState::at(1.0); N],
            max_scale,
            influence_px,
        }
    }

    /// Compute target scale for an item at `item_center_x` given an optional pointer X coordinate.
    #[inline]
    pub fn target_scale_for(&self, item_center_x: f32, pointer_x: Option<f32>) -> f32 {
        let Some(px) = pointer_x else {
            return 1.0;
        };
        let dist = (px - item_center_x).abs();
        let radius = self.influence_px.max(1.0);
        if dist >= radius {
            return 1.0;
        }
        let norm = dist / radius;
        let bell = 0.5 * (1.0 + (std::f32::consts::PI * norm).cos());
        1.0 + (self.max_scale - 1.0).max(0.0) * bell
    }

    /// Advance all item springs analytically. Returns `true` while any item is still moving.
    pub fn step(
        &mut self,
        item_centers_x: &[f32; N],
        pointer_x: Option<f32>,
        dt: f32,
        pref: MotionPreference,
    ) -> bool {
        let spec = SpringSpec::new(0.20, 0.14);
        let mut active = false;
        for i in 0..N {
            let target = self.target_scale_for(item_centers_x[i], pointer_x);
            active |= self.scales[i].step(target, spec, dt, pref);
        }
        active
    }
}

/// Nexus UI / BoardUI rolling KPI figure spring (`Pulse Dashboard KPIs`).
#[derive(Debug, Clone, Copy)]
pub struct RollingNumberState {
    pub spring: SpringState,
}

impl RollingNumberState {
    pub const fn new(initial: f32) -> Self {
        Self {
            spring: SpringState::at(initial),
        }
    }

    #[inline]
    pub fn step(&mut self, target: f32, dt: f32, pref: MotionPreference) -> bool {
        self.spring.step(target, SpringSpec::STANDARD, dt, pref)
    }

    #[inline]
    pub fn display_i64(&self) -> i64 {
        self.spring.value.round() as i64
    }
}

/// Nexus UI dual-wave liquid progress/storage gauge (`Liquid Gauge`).
#[derive(Debug, Clone, Copy)]
pub struct LiquidGaugeState {
    pub level: SpringState,
    pub tilt: SpringState,
    pub phase_rad: f32,
}

impl LiquidGaugeState {
    pub const fn new(initial_fraction: f32) -> Self {
        Self {
            level: SpringState::at(initial_fraction),
            tilt: SpringState::at(0.0),
            phase_rad: 0.0,
        }
    }

    /// Advance fill level, slosh tilt, and ambient wave phase. Returns `true` if repaint needed.
    pub fn step(
        &mut self,
        target_fraction: f32,
        pointer_tilt: f32,
        dt: f32,
        pref: MotionPreference,
    ) -> bool {
        let clamped = target_fraction.clamp(0.0, 1.0);
        let tilt_clamped = pointer_tilt.clamp(-1.0, 1.0);
        let moving_level = self.level.step(clamped, SpringSpec::PLAYFUL, dt, pref);
        let moving_tilt = self.tilt.step(tilt_clamped, SpringSpec::STANDARD, dt, pref);
        if matches!(pref, MotionPreference::Full)
            && (moving_level || moving_tilt || tilt_clamped.abs() > 0.01)
        {
            self.phase_rad = (self.phase_rad + dt.clamp(0.0, 0.05) * 3.4) % std::f32::consts::TAU;
            true
        } else {
            moving_level || moving_tilt
        }
    }

    /// Height offset (px) of the liquid crest at normalized horizontal position `u in 0..=1`.
    #[inline]
    pub fn wave_offset_px(&self, u: f32, amplitude_px: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        let primary = (u * std::f32::consts::TAU + self.phase_rad).sin();
        let secondary = (u * std::f32::consts::TAU * 1.6 - self.phase_rad * 1.35).cos() * 0.45;
        let slosh = (u - 0.5) * self.tilt.value * amplitude_px * 1.8;
        (primary + secondary) * amplitude_px + slosh
    }
}

/// Motion-Design & Stageshow timing discipline: fast micro-feedback, decisive exits (70% of enter),
/// and distance-duration scaling so large movements never feel rushed and short ones never drag.
pub mod choreography {
    pub const MICRO_S: f32 = 0.10;
    pub const CONTROL_S: f32 = 0.15;
    pub const ICON_S: f32 = 0.18;
    pub const CARD_S: f32 = 0.24;
    pub const MODAL_S: f32 = 0.30;
    pub const EXIT_RATIO: f32 = 0.70;

    #[inline]
    pub fn exit_s(enter_s: f32) -> f32 {
        (enter_s * EXIT_RATIO).clamp(0.06, 0.35)
    }

    #[inline]
    pub fn distance_scaled_s(base_s: f32, distance_px: f32) -> f32 {
        let d = distance_px.abs();
        let factor = if d <= 50.0 {
            0.80
        } else if d >= 400.0 {
            1.60
        } else {
            0.80 + ((d - 50.0) / 350.0) * 0.80
        };
        (base_s * factor).clamp(0.08, 0.55)
    }
}

/// Nexus UI velocity-reactive Slosh / Wake Slider state.
#[derive(Debug, Clone, Copy)]
pub struct SloshSliderState {
    pub value: SpringState,
    pub wake_tilt: SpringState,
    pub thumb_scale: SpringState,
}

impl SloshSliderState {
    pub const fn new(initial_norm: f32) -> Self {
        Self {
            value: SpringState::at(initial_norm),
            wake_tilt: SpringState::at(0.0),
            thumb_scale: SpringState::at(1.0),
        }
    }

    pub fn step(
        &mut self,
        target_norm: f32,
        dragging: bool,
        hovered: bool,
        dt: f32,
        pref: MotionPreference,
    ) -> bool {
        let clamped = target_norm.clamp(0.0, 1.0);
        let prev = self.value.value;
        let moving = self.value.step(
            clamped,
            if dragging { SpringSpec::QUICK } else { SpringSpec::STANDARD },
            dt,
            pref,
        );
        let vel_tilt = ((self.value.value - prev) / dt.max(0.008)).clamp(-1.5, 1.5) * 0.45;
        let wake_active = self.wake_tilt.step(
            if dragging { vel_tilt } else { 0.0 },
            SpringSpec::PLAYFUL,
            dt,
            pref,
        );
        let thumb_target = if dragging {
            1.14
        } else if hovered {
            1.06
        } else {
            1.0
        };
        let thumb_active = self.thumb_scale.step(thumb_target, SpringSpec::QUICK, dt, pref);
        moving || wake_active || thumb_active
    }
}

/// Honest UI neutral surface tone options (`Gray` / `Pure`, `Slate`, `Mauve`, `Sage`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NeutralTone {
    #[default]
    Pure,
    Slate,
    Mauve,
    Sage,
}

/// Honest UI signature accent presets (`Blue`, `Orange`, `Mint`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AccentPreset {
    #[default]
    Blue,
    Orange,
    Mint,
}

impl AccentPreset {
    #[inline]
    pub const fn rgba(self) -> Rgba {
        match self {
            Self::Blue => Rgba::hex(0x0a84ff),
            Self::Orange => Rgba::hex(0xf97316),
            Self::Mint => Rgba::hex(0x10b981),
        }
    }
}

/// BoardUI 3-step control sizing (`Sm` / `Md` / `Lg`), strictly snapped to the 4 px grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ButtonSize {
    Sm,
    #[default]
    Md,
    Lg,
}

impl ButtonSize {
    #[inline]
    pub const fn height_px(self) -> f32 {
        match self {
            Self::Sm => 28.0,
            Self::Md => 32.0,
            Self::Lg => 36.0,
        }
    }
}

/// Nexus UI animated rolling odometer countdown/timer state (`MM:SS` or `HH:MM:SS` spring digits).
#[derive(Debug, Clone, Copy)]
pub struct OdometerClockState {
    pub digits: [SpringState; 6],
}

impl OdometerClockState {
    pub const fn new(total_secs: u64) -> Self {
        let d = Self::split_digits(total_secs);
        Self {
            digits: [
                SpringState::at(d[0]),
                SpringState::at(d[1]),
                SpringState::at(d[2]),
                SpringState::at(d[3]),
                SpringState::at(d[4]),
                SpringState::at(d[5]),
            ],
        }
    }

    #[inline]
    pub const fn split_digits(total_secs: u64) -> [f32; 6] {
        let whole_hours = total_secs / 3600;
        let hours = if whole_hours > 99 { 99 } else { whole_hours };
        let mins = (total_secs / 60) % 60;
        let secs = total_secs % 60;
        [
            (hours / 10) as f32,
            (hours % 10) as f32,
            (mins / 10) as f32,
            (mins % 10) as f32,
            (secs / 10) as f32,
            (secs % 10) as f32,
        ]
    }

    pub fn step(&mut self, total_secs: u64, dt: f32, pref: MotionPreference) -> bool {
        let targets = Self::split_digits(total_secs);
        let spec = SpringSpec::new(0.18, 0.08);
        let mut active = false;
        for i in 0..6 {
            active |= self.digits[i].step(targets[i], spec, dt, pref);
        }
        active
    }
}

/// Kokonut UI Onboarding Checklist completion ring spring.
#[derive(Debug, Clone, Copy)]
pub struct ChecklistRingState {
    pub progress: SpringState,
}

impl ChecklistRingState {
    pub const fn new(initial: f32) -> Self {
        Self {
            progress: SpringState::at(initial),
        }
    }

    pub fn step(&mut self, done: usize, total: usize, dt: f32, pref: MotionPreference) -> bool {
        let target = if total == 0 {
            1.0
        } else {
            (done.min(total) as f32) / (total as f32)
        };
        self.progress.step(target, SpringSpec::STANDARD, dt, pref)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::ThemeMode;

    #[test]
    fn magnify_dock_peaks_under_pointer_and_settles_cleanly() {
        let mut dock = MagnifyDockState::<5>::new(1.36, 96.0);
        let centers = [40.0, 88.0, 136.0, 184.0, 232.0];
        for _ in 0..90 {
            dock.step(&centers, Some(136.0), 1.0 / 60.0, MotionPreference::Full);
        }
        assert!(dock.scales[2].value > 1.32);
        assert!(dock.scales[2].value > dock.scales[1].value);
        assert!(dock.scales[1].value > dock.scales[0].value);
        let mut active = true;
        for _ in 0..120 {
            active = dock.step(&centers, None, 1.0 / 60.0, MotionPreference::Full);
        }
        assert!(!active);
        assert!((dock.scales[2].value - 1.0).abs() < 0.01);
    }

    #[test]
    fn rolling_number_and_liquid_gauge_converge_and_respect_reduced_motion() {
        let mut num = RollingNumberState::new(0.0);
        assert!(!num.step(42.0, 0.016, MotionPreference::Off));
        assert_eq!(num.display_i64(), 42);

        let mut gauge = LiquidGaugeState::new(0.2);
        for _ in 0..120 {
            gauge.step(0.75, 0.0, 1.0 / 60.0, MotionPreference::Full);
        }
        assert!((gauge.level.value - 0.75).abs() < 0.02);
        assert!(gauge.wave_offset_px(0.25, 2.0).is_finite());
    }

    #[test]
    fn honest_surface_tiers_and_concentric_grid_hold_for_amoled() {
        let pal = SemanticPalette::for_theme(ThemeMode::DarkAmoled);
        assert_eq!(SurfaceTier::Canvas.fill(pal), Rgba::rgb(0, 0, 0));
        assert!(SurfaceTier::Base.fill(pal).r > SurfaceTier::Canvas.fill(pal).r);
        assert!(SurfaceTier::Raised.fill(pal).r > SurfaceTier::Base.fill(pal).r);
        assert!(SurfaceTier::Overlay.fill(pal).r > SurfaceTier::Raised.fill(pal).r);
        assert_eq!(concentric_inner_4px(16, 4), 12);
        assert_eq!(concentric_inner_4px(12, 4), 8);
        assert_eq!(concentric_inner_4px(8, 8), 4);
    }

    #[test]
    fn odometer_clock_slosh_slider_and_checklist_ring_settle_deterministically() {
        let mut odo = OdometerClockState::new(0);
        for _ in 0..120 {
            odo.step(3661, 1.0 / 60.0, MotionPreference::Full);
        }
        assert!((odo.digits[1].value - 1.0).abs() < 0.02);
        assert!((odo.digits[3].value - 1.0).abs() < 0.02);
        assert!((odo.digits[5].value - 1.0).abs() < 0.02);

        let mut slosh = SloshSliderState::new(0.2);
        for _ in 0..120 {
            slosh.step(0.8, false, false, 1.0 / 60.0, MotionPreference::Full);
        }
        assert!((slosh.value.value - 0.8).abs() < 0.02);

        let mut ring = ChecklistRingState::new(0.0);
        assert!(!ring.step(3, 4, 0.016, MotionPreference::Off));
        assert!((ring.progress.value - 0.75).abs() < 1e-5);
        assert!(choreography::exit_s(0.24) < 0.24);
        assert!(choreography::distance_scaled_s(0.20, 400.0) > choreography::distance_scaled_s(0.20, 50.0));
        assert_eq!(ButtonSize::Md.height_px(), 32.0);
    }
}
