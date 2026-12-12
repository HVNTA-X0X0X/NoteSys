//! Every look-and-feel option in one place: colours, density, type, motion, and the splash screen.
//!
//! The values live in one struct so a whole look can be saved under a name, exported to a small file and
//! imported again. The live copy is a global (read by the theme, the motion code and the splash each
//! frame; a revision counter says when to re-apply), and it is saved to `appearance.json` next to the
//! cloud settings (never inside a notebook).

use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BarStyle {
    Navy,
    /// A deep tone of the accent colour.
    Accent,
    /// NSM UI tonal chrome following the active light/dark palette (default).
    #[default]
    White,
    Black,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum DarkFlavour {
    /// Pure black surfaces (default; saves power on OLED screens).
    #[default]
    Amoled,
    /// Soft dark grey: easier on the eyes in a lit room.
    Soft,
    /// Dark blue-black.
    Midnight,
    HighContrast,
}

/// Optical processing style for Apple Liquid Glass surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum GlassProcessing {
    /// Crisp high-refraction clear optical glass with minimal interior veil.
    #[default]
    Clear,
    /// Frosted optical diffusion glass with softer broader specular rim.
    Blur,
}

impl GlassProcessing {
    pub const fn code(self) -> u8 {
        match self {
            Self::Clear => 0,
            Self::Blur => 1,
        }
    }

    pub const fn from_code(c: u8) -> Self {
        match c {
            1 => Self::Blur,
            _ => Self::Clear,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum LiquidGlassLook {
    #[default]
    FrostVeil,
    ClearCrystal,
    DeepDome,
    PrismWarp,
}

impl LiquidGlassLook {
    pub const ALL: [Self; 4] = [
        Self::FrostVeil,
        Self::ClearCrystal,
        Self::DeepDome,
        Self::PrismWarp,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::FrostVeil => "Frost Veil",
            Self::ClearCrystal => "Clear Crystal",
            Self::DeepDome => "Deep Dome",
            Self::PrismWarp => "Prism Warp",
        }
    }

    pub const fn code(self) -> u8 {
        match self {
            Self::FrostVeil => 0,
            Self::ClearCrystal => 1,
            Self::DeepDome => 2,
            Self::PrismWarp => 3,
        }
    }

    pub const fn from_code(c: u8) -> Self {
        match c {
            1 => Self::ClearCrystal,
            2 => Self::DeepDome,
            3 => Self::PrismWarp,
            _ => Self::FrostVeil,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
    Spacious,
}

impl Density {
    /// Multiplier for spacing and control height.
    pub fn factor(self) -> f32 {
        match self {
            Density::Compact => 0.85,
            Density::Comfortable => 1.0,
            Density::Spacious => 1.18,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Corners {
    Sharp,
    #[default]
    Soft,
    Pill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum IconWeight {
    Light,
    #[default]
    Regular,
    Bold,
}

impl IconWeight {
    /// Stroke weight in percent of the drawn SVGs (see `svg_icons`).
    pub fn percent(self) -> u16 {
        match self {
            IconWeight::Light => 88,
            IconWeight::Regular => 100,
            IconWeight::Bold => 122,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum IconShape {
    /// The original geometry.
    Sharp,
    /// Corners rounded off (default).
    #[default]
    Soft,
}

/// Official 4-variant NoteSysIcons pack style (`contrast`, `duotone`, `outline`, `soft`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum IconPackStyle {
    Outline,
    #[default]
    Duotone,
    Soft,
    Contrast,
}

impl IconPackStyle {
    pub const ALL: [Self; 4] = [Self::Outline, Self::Duotone, Self::Soft, Self::Contrast];

    #[inline]
    pub const fn code(self) -> u8 {
        match self {
            Self::Outline => 0,
            Self::Duotone => 1,
            Self::Soft => 2,
            Self::Contrast => 3,
        }
    }

    #[inline]
    pub const fn from_code(code: u8) -> Self {
        match code {
            0 => Self::Outline,
            2 => Self::Soft,
            3 => Self::Contrast,
            _ => Self::Duotone,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Outline => "Outline",
            Self::Duotone => "Duotone",
            Self::Soft => "Soft",
            Self::Contrast => "Contrast",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MotionLevel {
    /// Springs, slides and scales.
    #[default]
    Full,
    /// No slides, scales or bounces; short fades only.
    Reduced,
    /// Everything snaps.
    Off,
}

/// Surface material for floating pills, popovers, sheets, and toolbars.
/// Solid opaque tonal surfaces by default (legacy Glass/Clear/Blur variants kept for config compatibility).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum MaterialMode {
    Glass,
    Clear,
    Blur,
    /// Solid opaque tonal surfaces (0 MB backdrop VRAM).
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum HomeGridDensity {
    Compact,
    #[default]
    Standard,
    Large,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SplashStyle {
    /// The card grows into the home screen.
    #[default]
    Morph,
    /// The card fades out where it is.
    Fade,
    /// No splash.
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SplashTiming {
    Snappy,
    #[default]
    Default,
    Slow,
}

impl SplashTiming {
    /// (hold, morph, tail) in seconds.
    pub fn seconds(self) -> (f32, f32, f32) {
        match self {
            SplashTiming::Snappy => (0.55, 0.6, 0.3),
            SplashTiming::Default => (1.0, 0.9, 0.5),
            SplashTiming::Slow => (1.6, 1.3, 0.7),
        }
    }
}

/// How the launch splash looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SplashLook {
    pub style: SplashStyle,
    pub timing: SplashTiming,
    /// Card colour (top). AMOLED black by default.
    pub background: [u8; 3],
    /// A second colour: the card fades from `background` to this at its foot.
    pub background_foot: Option<[u8; 3]>,
    /// Glow, edge, shadow and progress bar: the app accent unless set here.
    pub accent: Option<[u8; 3]>,
    pub title: String,
    pub tagline: String,
    pub title_color: [u8; 3],
    pub show_version: bool,
    pub show_progress: bool,
    pub show_glow: bool,
    /// The icon lands on the title bar's icon (true) or stays in the middle of the screen.
    pub icon_to_title_bar: bool,
    /// Corner radius of the card, in points (0 = square, 90 = circle-ish).
    pub corner: f32,
}

impl Default for SplashLook {
    fn default() -> Self {
        Self {
            style: SplashStyle::Morph,
            timing: SplashTiming::Default,
            background: [0, 0, 0],
            background_foot: None,
            accent: None,
            title: "NoteSys".into(),
            tagline: "Handwriting, study and ideas.".into(),
            title_color: [247, 244, 236],
            show_version: true,
            show_progress: true,
            show_glow: true,
            icon_to_title_bar: true,
            corner: 40.0,
        }
    }
}

impl SplashLook {
    pub fn preset(name: &str) -> Option<SplashLook> {
        let base = SplashLook::default();
        Some(match name {
            "AMOLED" => base,
            "Paper" => SplashLook { background: [250, 249, 246], background_foot: Some([234, 230, 220]), title_color: [30, 30, 34], ..base },
            "Midnight" => SplashLook { background: [8, 12, 30], background_foot: Some([14, 24, 56]), ..base },
            "Minimal" => SplashLook { tagline: String::new(), show_version: false, show_glow: false, show_progress: false, ..base },
            _ => return None,
        })
    }
    pub const PRESETS: [&'static str; 4] = ["AMOLED", "Paper", "Midnight", "Minimal"];
}

/// Independent styling for app menus and Settings sheets. Unset values follow the app look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SurfaceLook {
    pub background: Option<[u8; 3]>,
    pub accent: Option<[u8; 3]>,
    pub corners: Option<Corners>,
    pub density: Option<Density>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    // colour
    pub toolbar: BarStyle,
    pub tab_bar: BarStyle,
    pub dark_flavour: DarkFlavour,
    /// Colour around the page; `None` = the theme's own.
    pub canvas_backdrop: Option<[u8; 3]>,
    /// Optional homescreen background override (`None` = theme default).
    pub home_bg: Option<[u8; 3]>,
    /// Optional sidebar background override (`None` = theme default).
    pub sidebar_bg: Option<[u8; 3]>,
    /// Optional card / sheet surface override (`None` = theme default).
    pub card_bg: Option<[u8; 3]>,
    pub menus: SurfaceLook,
    pub settings: SurfaceLook,
    /// Homescreen notebook grid card sizing.
    pub home_grid: HomeGridDensity,
    /// Homescreen grid column count (`0` = automatic responsive columns, `2..=6` = fixed).
    pub home_columns: u8,
    /// Show the interactive Notesy paper mascot in the homescreen & empty states.
    pub show_notesy_mascot: bool,
    /// Switch to dark between these hours (24 h clock) when `schedule` is on.
    pub schedule: bool,
    pub dark_from_hour: u8,
    pub dark_to_hour: u8,
    // layout
    pub density: Density,
    pub left_handed: bool,
    // type and icons
    /// Scale of the whole interface (0.85 to 1.5), separate from page zoom.
    pub ui_scale: f32,
    pub corners: Corners,
    pub icon_weight: IconWeight,
    pub icon_shape: IconShape,
    pub icon_pack_style: IconPackStyle,
    // motion and feedback
    pub motion: MotionLevel,
    /// 0.5 = twice as fast, 1.5 = slower.
    pub motion_time_scale: f32,
    pub material: MaterialMode,
    /// Optional tasteful Liquid Glass surfaces (controlled by `glass_transparency` slider).
    pub liquid_glass_enabled: bool,
    pub liquid_glass_look: LiquidGlassLook,
    /// 0.0..=1.0 Transparency slider controlling how much Liquid Glass is used in the UI (`0.0` = Off).
    pub glass_transparency: f32,
    /// Optical processing mode: `Clear` or `Blur`.
    pub glass_processing: GlassProcessing,
    /// When `true`, Liquid Glass smoothly adapts light/dark polarity to underlying content;
    /// when `false` (default), it strictly follows the system/app theme.
    pub glass_dynamic_switching: bool,
    /// 0.0..=1.5 Optical lens refraction strength for Glass/Clear.
    pub glass_refraction: f32,
    /// 0.0..=1.0 Legacy frost/tint balance (kept for config compatibility).
    pub glass_tint: f32,
    pub save_orb: bool,
    pub check_seconds: f32,
    pub splash: SplashLook,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            toolbar: BarStyle::White,
            tab_bar: BarStyle::White,
            dark_flavour: DarkFlavour::Amoled,
            canvas_backdrop: None,
            home_bg: None,
            sidebar_bg: None,
            card_bg: None,
            menus: SurfaceLook::default(),
            settings: SurfaceLook::default(),
            home_grid: HomeGridDensity::Standard,
            home_columns: 0,
            show_notesy_mascot: true,
            schedule: false,
            dark_from_hour: 19,
            dark_to_hour: 7,
            density: Density::Comfortable,
            left_handed: false,
            ui_scale: 1.0,
            corners: Corners::Soft,
            icon_weight: IconWeight::Regular,
            icon_shape: IconShape::Soft,
            icon_pack_style: IconPackStyle::Duotone,
            motion: MotionLevel::Full,
            motion_time_scale: 1.0,
            material: MaterialMode::None,
            liquid_glass_enabled: true,
            liquid_glass_look: LiquidGlassLook::ClearCrystal,
            glass_transparency: 0.72,
            glass_processing: GlassProcessing::Clear,
            glass_dynamic_switching: false,
            glass_refraction: 1.0,
            glass_tint: 0.28,
            save_orb: true,
            check_seconds: 2.2,
            splash: SplashLook::default(),
        }
    }
}

impl Appearance {
    /// Pull values into their valid ranges (a hand-edited file must not break the UI).
    pub fn sanitized(mut self) -> Self {
        self.ui_scale = self.ui_scale.clamp(0.85, 1.5);
        self.motion_time_scale = self.motion_time_scale.clamp(0.5, 1.5);
        self.glass_transparency = self.glass_transparency.clamp(0.0, 1.0);
        self.liquid_glass_enabled = self.glass_transparency > 0.005;
        self.glass_refraction = self.glass_refraction.clamp(0.0, 1.5);
        self.glass_tint = self.glass_tint.clamp(0.0, 1.0);
        self.check_seconds = self.check_seconds.clamp(0.5, 6.0);
        self.dark_from_hour %= 24;
        self.dark_to_hour %= 24;
        self.home_columns = if self.home_columns == 0 { 0 } else { self.home_columns.clamp(2, 6) };
        self.splash.corner = self.splash.corner.clamp(0.0, 90.0);
        if let Some((end, _)) = self.splash.title.char_indices().nth(40) {
            self.splash.title.truncate(end);
        }
        if let Some((end, _)) = self.splash.tagline.char_indices().nth(80) {
            self.splash.tagline.truncate(end);
        }
        self
    }

    /// Whether `hour` (0..24) falls in the dark part of the schedule.
    #[cfg(test)]
    pub fn is_dark_hour(&self, hour: u8) -> bool {
        let (from, to) = (self.dark_from_hour, self.dark_to_hour);
        if from == to {
            false
        } else if from < to {
            hour >= from && hour < to
        } else {
            hour >= from || hour < to
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Appearance, String> {
        serde_json::from_str::<Appearance>(text).map(Appearance::sanitized).map_err(|e| format!("not a NoteSys look: {e}"))
    }
}

/// Tests that change the live look take this first (the look is process-wide).
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

// ---- the live copy -------------------------------------------------------------------------------

fn cell() -> &'static RwLock<(Appearance, u64)> {
    static CELL: OnceLock<RwLock<(Appearance, u64)>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new((Appearance::default(), 0)))
}

/// A copy of the current look.
pub fn get() -> Appearance {
    cell().read().map(|g| g.0.clone()).unwrap_or_default()
}

/// Zero-allocation read of the `Copy` surface look (`menus` when `is_menu`, else `settings`).
/// Avoids cloning `Appearance` and its heap `String`s inside `surfaces::frame` / `surfaces::paint`.
#[inline]
pub fn surface_look(is_menu: bool) -> SurfaceLook {
    cell()
        .read()
        .map(|g| if is_menu { g.0.menus } else { g.0.settings })
        .unwrap_or_default()
}

/// Bumps whenever the look changes; callers re-apply when it differs from the one they last saw.
pub fn revision() -> u64 {
    cell().read().map(|g| g.1).unwrap_or(0)
}

// Cheap copies of the values the motion code reads on every animated widget, every frame.
static MOTION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static TIME_SCALE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000); // 1.0f32

/// Full / Reduced / Off, without cloning the whole look.
pub fn motion_level() -> MotionLevel {
    match MOTION.load(std::sync::atomic::Ordering::Relaxed) {
        1 => MotionLevel::Reduced,
        2 => MotionLevel::Off,
        _ => MotionLevel::Full,
    }
}

static ICON_SOFT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static ICON_PACK_STYLE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
static ICON_PCT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(100);
static STYLES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(2 | (2 << 2));
static BACKDROP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static MATERIAL: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(3);
static GLASS_REFRACTION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000); // 1.0f32
static GLASS_TINT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3EB3_3333); // 0.35f32
static HOME_BG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static SIDEBAR_BG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static CARD_BG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static HOME_GRID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
static HOME_COLS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static SHOW_NOTESY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static LIQUID_GLASS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static LIQUID_GLASS_LOOK: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);
static GLASS_TRANSPARENCY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F38_51EC); // 0.72f32
static GLASS_PROCESSING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0); // Clear
static GLASS_DYNAMIC_SWITCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn liquid_glass_enabled() -> bool {
    LIQUID_GLASS_ON.load(std::sync::atomic::Ordering::Relaxed) && glass_transparency() > 0.005
}

/// 0.0..=1.0 amount of Apple Liquid Glass active in the UI (driven by the Transparency slider).
pub fn glass_transparency() -> f32 {
    f32::from_bits(GLASS_TRANSPARENCY.load(std::sync::atomic::Ordering::Relaxed)).clamp(0.0, 1.0)
}

pub fn glass_processing() -> GlassProcessing {
    GlassProcessing::from_code(GLASS_PROCESSING.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn glass_dynamic_switching() -> bool {
    GLASS_DYNAMIC_SWITCH.load(std::sync::atomic::Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn liquid_glass_look() -> LiquidGlassLook {
    LiquidGlassLook::from_code(LIQUID_GLASS_LOOK.load(std::sync::atomic::Ordering::Relaxed))
}

/// Current surface material mode, lock-free for every frame (always solid non-glass).
pub fn material() -> MaterialMode {
    let _ = MATERIAL.load(std::sync::atomic::Ordering::Relaxed);
    MaterialMode::None
}

fn unpack_rgb(v: u32) -> Option<[u8; 3]> {
    (v >> 24 != 0).then_some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

fn pack_rgb(c: Option<[u8; 3]>) -> u32 {
    c.map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).unwrap_or(0)
}

pub fn home_bg() -> Option<[u8; 3]> {
    unpack_rgb(HOME_BG.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn sidebar_bg() -> Option<[u8; 3]> {
    unpack_rgb(SIDEBAR_BG.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn card_bg() -> Option<[u8; 3]> {
    unpack_rgb(CARD_BG.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn home_grid() -> HomeGridDensity {
    match HOME_GRID.load(std::sync::atomic::Ordering::Relaxed) {
        0 => HomeGridDensity::Compact,
        2 => HomeGridDensity::Large,
        _ => HomeGridDensity::Standard,
    }
}

pub fn home_columns() -> u8 {
    HOME_COLS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn show_notesy_mascot() -> bool {
    SHOW_NOTESY.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn glass_refraction() -> f32 {
    f32::from_bits(GLASS_REFRACTION.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn glass_tint() -> f32 {
    f32::from_bits(GLASS_TINT.load(std::sync::atomic::Ordering::Relaxed))
}

/// Icons drawn from the softened set?
pub fn icon_soft() -> bool {
    ICON_SOFT.load(std::sync::atomic::Ordering::Relaxed)
}
/// Active NoteSysIcons 4-style variant (Outline / Duotone / Soft / Contrast), lock-free.
pub fn icon_pack_style() -> IconPackStyle {
    IconPackStyle::from_code(ICON_PACK_STYLE.load(std::sync::atomic::Ordering::Relaxed))
}
/// Stroke weight of icons in percent (88 / 100 / 122).
pub fn icon_percent() -> u16 {
    ICON_PCT.load(std::sync::atomic::Ordering::Relaxed)
}
/// (toolbar, tab bar, dark flavour), cheaply.
pub fn styles() -> (BarStyle, BarStyle, DarkFlavour) {
    let v = STYLES.load(std::sync::atomic::Ordering::Relaxed);
    let bar = |n: u32| match n { 1 => BarStyle::Accent, 2 => BarStyle::White, 3 => BarStyle::Black, _ => BarStyle::Navy };
    (bar(v & 3), bar((v >> 2) & 3), match (v >> 4) & 3 { 1 => DarkFlavour::Soft, 2 => DarkFlavour::Midnight, 3 => DarkFlavour::HighContrast, _ => DarkFlavour::Amoled })
}
/// The canvas backdrop override, if any.
pub fn backdrop() -> Option<[u8; 3]> {
    let v = BACKDROP.load(std::sync::atomic::Ordering::Relaxed);
    (v >> 24 != 0).then_some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

/// Animation durations are multiplied by this.
pub fn time_scale() -> f32 {
    f32::from_bits(TIME_SCALE.load(std::sync::atomic::Ordering::Relaxed))
}

/// Replace the look (no-op, and no revision bump, when nothing changed).
pub fn set(a: Appearance) {
    let a = a.sanitized();
    if let Ok(mut g) = cell().write()
        && g.0 != a
    {
        MOTION.store(match a.motion { MotionLevel::Full => 0, MotionLevel::Reduced => 1, MotionLevel::Off => 2 }, std::sync::atomic::Ordering::Relaxed);
        TIME_SCALE.store(a.motion_time_scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
        ICON_SOFT.store(a.icon_shape == IconShape::Soft, std::sync::atomic::Ordering::Relaxed);
        ICON_PACK_STYLE.store(a.icon_pack_style.code(), std::sync::atomic::Ordering::Relaxed);
        ICON_PCT.store(a.icon_weight.percent(), std::sync::atomic::Ordering::Relaxed);
        let bar = |b: BarStyle| match b { BarStyle::Navy => 0u32, BarStyle::Accent => 1, BarStyle::White => 2, BarStyle::Black => 3 };
        STYLES.store(bar(a.toolbar) | bar(a.tab_bar) << 2 | match a.dark_flavour { DarkFlavour::Amoled => 0u32, DarkFlavour::Soft => 1, DarkFlavour::Midnight => 2, DarkFlavour::HighContrast => 3 } << 4, std::sync::atomic::Ordering::Relaxed);
        BACKDROP.store(pack_rgb(a.canvas_backdrop), std::sync::atomic::Ordering::Relaxed);
        HOME_BG.store(pack_rgb(a.home_bg), std::sync::atomic::Ordering::Relaxed);
        SIDEBAR_BG.store(pack_rgb(a.sidebar_bg), std::sync::atomic::Ordering::Relaxed);
        CARD_BG.store(pack_rgb(a.card_bg), std::sync::atomic::Ordering::Relaxed);
        HOME_GRID.store(match a.home_grid { HomeGridDensity::Compact => 0, HomeGridDensity::Standard => 1, HomeGridDensity::Large => 2 }, std::sync::atomic::Ordering::Relaxed);
        HOME_COLS.store(a.home_columns, std::sync::atomic::Ordering::Relaxed);
        SHOW_NOTESY.store(a.show_notesy_mascot, std::sync::atomic::Ordering::Relaxed);
        MATERIAL.store(3, std::sync::atomic::Ordering::Relaxed);
        LIQUID_GLASS_ON.store(a.liquid_glass_enabled, std::sync::atomic::Ordering::Relaxed);
        LIQUID_GLASS_LOOK.store(a.liquid_glass_look.code(), std::sync::atomic::Ordering::Relaxed);
        GLASS_TRANSPARENCY.store(a.glass_transparency.to_bits(), std::sync::atomic::Ordering::Relaxed);
        GLASS_PROCESSING.store(a.glass_processing.code(), std::sync::atomic::Ordering::Relaxed);
        GLASS_DYNAMIC_SWITCH.store(a.glass_dynamic_switching, std::sync::atomic::Ordering::Relaxed);
        GLASS_REFRACTION.store(a.glass_refraction.to_bits(), std::sync::atomic::Ordering::Relaxed);
        GLASS_TINT.store(a.glass_tint.to_bits(), std::sync::atomic::Ordering::Relaxed);
        g.0 = a;
        g.1 += 1;
    }
}

#[cfg(test)]
pub fn update(f: impl FnOnce(&mut Appearance)) {
    let mut a = get();
    f(&mut a);
    set(a);
}

// ---- files -----------------------------------------------------------------------------------------

pub fn file_in(dir: &Path) -> PathBuf {
    dir.join("appearance.json")
}

pub fn load_from(dir: &Path) -> Appearance {
    std::fs::read_to_string(file_in(dir)).ok().and_then(|t| Appearance::from_json(&t).ok()).unwrap_or_default()
}

pub fn save_to(dir: &Path, a: &Appearance) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = file_in(dir).with_extension("tmp");
    std::fs::write(&tmp, a.to_json())?;
    std::fs::rename(&tmp, file_in(dir))
}

/// Named looks ("Study", "Meeting", "Drawing", ...), kept in `looks.json` beside the live look.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Looks {
    pub items: Vec<(String, Appearance)>,
}

impl Looks {
    pub fn load(dir: &Path) -> Looks {
        std::fs::read_to_string(dir.join("looks.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("looks.json"), serde_json::to_string_pretty(self).unwrap_or_default())
    }
    /// Save (or replace) a look under `name`.
    pub fn put(&mut self, name: &str, a: Appearance) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        match self.items.iter_mut().find(|(n, _)| n == name) {
            Some(e) => e.1 = a,
            None => self.items.push((name.chars().take(32).collect(), a)),
        }
    }
    pub fn remove(&mut self, name: &str) {
        self.items.retain(|(n, _)| n != name);
    }
    pub fn get(&self, name: &str) -> Option<Appearance> {
        self.items.iter().find(|(n, _)| n == name).map(|(_, a)| a.clone())
    }
}

/// The folder the look files live in (the cloud settings folder, inside the user's NoteSys folder).
pub fn dir() -> PathBuf {
    crate::model::archive::app_data_dir().join("look")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_and_settings_looks_are_independent_and_backward_compatible() {
        let old = Appearance::from_json(r#"{"density":"Compact"}"#).unwrap();
        assert_eq!(old.menus, SurfaceLook::default());
        assert_eq!(old.settings, SurfaceLook::default());

        let mut look = old;
        look.menus = SurfaceLook {
            background: Some([23, 30, 66]),
            accent: Some([48, 182, 233]),
            corners: Some(Corners::Sharp),
            density: Some(Density::Spacious),
        };
        look.settings.background = Some([243, 231, 206]);
        assert_eq!(Appearance::from_json(&look.to_json()).unwrap(), look);
    }

    #[test]
    fn defaults_survive_a_round_trip_and_unknown_files_fall_back() {
        let a = Appearance::default();
        assert_eq!(Appearance::from_json(&a.to_json()).unwrap(), a);
        assert!(Appearance::from_json("not json").is_err());
        // Missing fields take their defaults, so an old file keeps working after an update.
        let partial = Appearance::from_json(r#"{"density":"Compact"}"#).unwrap();
        assert_eq!(partial.density, Density::Compact);
        assert_eq!(partial.motion, MotionLevel::Full);
    }

    #[test]
    fn hand_edited_values_are_pulled_into_range() {
        let a = Appearance::from_json(r#"{"ui_scale":9.0,"motion_time_scale":0.0,"check_seconds":99,"dark_from_hour":30}"#).unwrap();
        assert_eq!((a.ui_scale, a.motion_time_scale, a.check_seconds, a.dark_from_hour), (1.5, 0.5, 6.0, 6));
        let long = Appearance { splash: SplashLook { title: "x".repeat(100), ..Default::default() }, ..Default::default() }.sanitized();
        assert_eq!(long.splash.title.len(), 40);
    }

    #[test]
    fn the_dark_schedule_handles_overnight_ranges() {
        let a = Appearance { dark_from_hour: 19, dark_to_hour: 7, ..Default::default() };
        assert!(a.is_dark_hour(22) && a.is_dark_hour(3) && a.is_dark_hour(19));
        assert!(!a.is_dark_hour(7) && !a.is_dark_hour(12) && !a.is_dark_hour(18));
        let day = Appearance { dark_from_hour: 9, dark_to_hour: 17, ..Default::default() };
        assert!(day.is_dark_hour(9) && day.is_dark_hour(16) && !day.is_dark_hour(17) && !day.is_dark_hour(2));
        let same = Appearance { dark_from_hour: 5, dark_to_hour: 5, ..Default::default() };
        assert!(!same.is_dark_hour(5), "an empty range is never dark");
    }

    #[test]
    fn the_live_copy_bumps_its_revision_only_on_change() {
        let _l = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = revision();
        let cur = get();
        set(cur.clone());
        assert_eq!(revision(), before, "setting the same look is not a change");
        update(|a| a.density = if cur.density == Density::Compact { Density::Spacious } else { Density::Compact });
        assert_eq!(revision(), before + 1);
        set(cur);
    }

    #[test]
    fn looks_are_saved_by_name_replaced_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut l = Looks::default();
        l.put("Study", Appearance { density: Density::Compact, ..Default::default() });
        l.put("Drawing", Appearance { left_handed: true, ..Default::default() });
        l.put("Study", Appearance { density: Density::Spacious, ..Default::default() });
        l.put("  ", Appearance::default());
        assert_eq!(l.items.len(), 2);
        assert_eq!(l.get("Study").unwrap().density, Density::Spacious);
        l.save(dir.path()).unwrap();
        let back = Looks::load(dir.path());
        assert_eq!(back, l);
        let mut back = back;
        back.remove("Drawing");
        assert!(back.get("Drawing").is_none());
        let a = Appearance { corners: Corners::Pill, ..Default::default() };
        save_to(dir.path(), &a).unwrap();
        assert_eq!(load_from(dir.path()), a);
    }

    #[test]
    fn splash_presets_exist_and_differ() {
        for n in SplashLook::PRESETS {
            assert!(SplashLook::preset(n).is_some(), "{n}");
        }
        assert_ne!(SplashLook::preset("Paper"), SplashLook::preset("AMOLED"));
        assert!(SplashLook::preset("nope").is_none());
        let (h, m, t) = SplashTiming::Snappy.seconds();
        let (h2, m2, t2) = SplashTiming::Slow.seconds();
        assert!(h + m + t < h2 + m2 + t2);
    }
}
