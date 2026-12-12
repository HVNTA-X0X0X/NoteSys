//! Centralized semantic colour, spacing, density, typography, radius, and elevation tokens.
//! NoteSys Blue, AMOLED Dark, Light, Graphite, Midnight, and High Contrast.

pub const DEFAULT_ACCENT_HEX: u32 = 0x007aff;
pub const FONT_SANS_REGULAR: &str = "NoteSys Sans";
pub const FONT_SANS_SEMIBOLD: &str = "NoteSys Sans SemiBold";
pub const FONT_MONO: &str = "JetBrains Mono";

/// Supported application themes. Notebook paper colours remain independent of the UI theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    DarkAmoled,
    Light,
    Graphite,
    Midnight,
    HighContrast,
}

/// Interactive density presets enforcing >= 44px hit targets on interactive controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
    Touch,
}

impl Density {
    pub const fn min_hit_target_px(self) -> f32 {
        match self {
            Self::Compact => 44.0,
            Self::Comfortable => 44.0,
            Self::Touch => 48.0,
        }
    }

    pub const fn row_height_px(self) -> f32 {
        match self {
            Self::Compact => 32.0,
            Self::Comfortable => 36.0,
            Self::Touch => 44.0,
        }
    }

    pub const fn item_gap_px(self) -> f32 {
        match self {
            Self::Compact => 4.0,
            Self::Comfortable => 8.0,
            Self::Touch => 12.0,
        }
    }
}

/// Straight-alpha sRGB colour (`0..=255` per channel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn hex(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as u8,
            g: ((hex >> 8) & 0xFF) as u8,
            b: (hex & 0xFF) as u8,
            a: 255,
        }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub const fn to_f32_array(self) -> [f32; 4] {
        [
            self.r as f32 / 255.0,
            self.g as f32 / 255.0,
            self.b as f32 / 255.0,
            self.a as f32 / 255.0,
        ]
    }

    pub fn relative_luminance(self) -> f32 {
        fn linear(channel: u8) -> f32 {
            let c = f32::from(channel) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    pub fn contrast_ratio(self, other: Self) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    pub fn meets_wcag_aa_text(self, background: Self) -> bool {
        self.contrast_ratio(background) >= 4.5
    }

    pub fn meets_wcag_aa_ui(self, background: Self) -> bool {
        self.contrast_ratio(background) >= 3.0
    }

    pub fn meets_wcag_aaa_text(self, background: Self) -> bool {
        self.contrast_ratio(background) >= 7.0
    }
}

/// Perceptual OKLCH colour specification (`l` in 0..=1, `c` >= 0, `h_deg` in degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    pub l: f32,
    pub c: f32,
    pub h_deg: f32,
}

impl Oklch {
    pub const fn new(l: f32, c: f32, h_deg: f32) -> Self {
        Self { l, c, h_deg }
    }

    /// Convert OKLCH into clamped sRGB (`Rgba`).
    pub fn to_rgba(self, alpha: u8) -> Rgba {
        let h_rad = self.h_deg.to_radians();
        let a = self.c * h_rad.cos();
        let b = self.c * h_rad.sin();

        let l_ = self.l + 0.396_337_78 * a + 0.215_803_76 * b;
        let m_ = self.l - 0.105_561_35 * a - 0.063_854_17 * b;
        let s_ = self.l - 0.089_484_18 * a - 1.291_485_5 * b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        let r_lin = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
        let g_lin = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s;
        let b_lin = -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s;

        fn encode(c: f32) -> u8 {
            let c = c.clamp(0.0, 1.0);
            let srgb = if c <= 0.003_130_8 {
                12.92 * c
            } else {
                1.055 * c.powf(1.0 / 2.4) - 0.055
            };
            (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
        }

        Rgba::rgba(encode(r_lin), encode(g_lin), encode(b_lin), alpha)
    }
}

/// Complete semantic colour palette matching DESIGN.md tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemanticPalette {
    pub app_bg: Rgba,
    pub canvas_backdrop: Rgba,
    pub panel: Rgba,
    pub sidebar: Rgba,
    pub tab_bar: Rgba,
    pub toolbar: Rgba,
    pub card: Rgba,
    pub surface_primary: Rgba,
    pub surface_secondary: Rgba,
    pub surface_elevated: Rgba,
    pub border_subtle: Rgba,
    pub border_strong: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_pressed: Rgba,
    pub selection_fill: Rgba,
    pub focus_ring: Rgba,
    pub success: Rgba,
    pub warning: Rgba,
    pub danger: Rgba,
    pub modal_scrim: Rgba,
}

impl SemanticPalette {
    pub const fn for_theme(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::DarkAmoled => Self {
                app_bg: Rgba::hex(0x000000),
                canvas_backdrop: Rgba::hex(0x000000),
                panel: Rgba::hex(0x090909),
                sidebar: Rgba::hex(0x080808),
                tab_bar: Rgba::hex(0x060606),
                toolbar: Rgba::hex(0x0c0c0c),
                card: Rgba::hex(0x111111),
                surface_primary: Rgba::hex(0x0a0a0a),
                surface_secondary: Rgba::hex(0x121212),
                surface_elevated: Rgba::hex(0x181818),
                border_subtle: Rgba::hex(0x141416),
                border_strong: Rgba::hex(0x222226),
                text_primary: Rgba::hex(0xf5f5f5),
                text_secondary: Rgba::hex(0xa3a3a3),
                text_muted: Rgba::hex(0x737373),
                accent: Rgba::hex(0x0a84ff),
                accent_hover: Rgba::hex(0x389bff),
                accent_pressed: Rgba::hex(0x006ae6),
                selection_fill: Rgba::rgba(0x0a, 0x84, 0xff, 44),
                focus_ring: Rgba::hex(0x0a84ff),
                success: Rgba::hex(0x30d158),
                warning: Rgba::hex(0xff9f0a),
                danger: Rgba::hex(0xff5a52),
                modal_scrim: Rgba::rgba(0, 0, 0, 196),
            },
            ThemeMode::Light => Self {
                app_bg: Rgba::hex(0xfafafa),
                canvas_backdrop: Rgba::hex(0xf4f4f5),
                panel: Rgba::hex(0xffffff),
                sidebar: Rgba::hex(0xf5f5f7),
                tab_bar: Rgba::hex(0xf0f0f2),
                toolbar: Rgba::hex(0xffffff),
                card: Rgba::hex(0xffffff),
                surface_primary: Rgba::hex(0xffffff),
                surface_secondary: Rgba::hex(0xf4f4f5),
                surface_elevated: Rgba::hex(0xffffff),
                border_subtle: Rgba::hex(0xc8c8d0),
                border_strong: Rgba::hex(0xaeb0ba),
                text_primary: Rgba::hex(0x09090b),
                text_secondary: Rgba::hex(0x52525b),
                text_muted: Rgba::hex(0x71717a),
                accent: Rgba::hex(0x0066e6),
                accent_hover: Rgba::hex(0x0055c4),
                accent_pressed: Rgba::hex(0x00449e),
                selection_fill: Rgba::rgba(0x00, 0x66, 0xe6, 32),
                focus_ring: Rgba::hex(0x0066e6),
                success: Rgba::hex(0x16a34a),
                warning: Rgba::hex(0xd97706),
                danger: Rgba::hex(0xdc2626),
                modal_scrim: Rgba::rgba(9, 9, 11, 110),
            },
            ThemeMode::Graphite => Self {
                app_bg: Rgba::hex(0x16171a),
                canvas_backdrop: Rgba::hex(0x16171a),
                panel: Rgba::hex(0x1c1e22),
                sidebar: Rgba::hex(0x202227),
                tab_bar: Rgba::hex(0x191b1f),
                toolbar: Rgba::hex(0x25282e),
                card: Rgba::hex(0x2b2f36),
                surface_primary: Rgba::hex(0x202227),
                surface_secondary: Rgba::hex(0x25282e),
                surface_elevated: Rgba::hex(0x2b2f36),
                border_subtle: Rgba::hex(0x23262c),
                border_strong: Rgba::hex(0x32363f),
                text_primary: Rgba::hex(0xf1f3f5),
                text_secondary: Rgba::hex(0xb4bac4),
                text_muted: Rgba::hex(0x9ea5b1),
                accent: Rgba::hex(DEFAULT_ACCENT_HEX),
                accent_hover: Rgba::hex(0x2990ff),
                accent_pressed: Rgba::hex(0x0062cc),
                selection_fill: Rgba::rgba(0x00, 0x7a, 0xff, 44),
                focus_ring: Rgba::hex(DEFAULT_ACCENT_HEX),
                success: Rgba::hex(0x34c759),
                warning: Rgba::hex(0xff9f0a),
                danger: Rgba::hex(0xff7b74),
                modal_scrim: Rgba::rgba(0, 0, 0, 150),
            },
            ThemeMode::Midnight => Self {
                app_bg: Rgba::hex(0x0a0e17),
                canvas_backdrop: Rgba::hex(0x0a0e17),
                panel: Rgba::hex(0x0f1522),
                sidebar: Rgba::hex(0x131b2c),
                tab_bar: Rgba::hex(0x0d1320),
                toolbar: Rgba::hex(0x182236),
                card: Rgba::hex(0x1d2940),
                surface_primary: Rgba::hex(0x131b2c),
                surface_secondary: Rgba::hex(0x182236),
                surface_elevated: Rgba::hex(0x1d2940),
                border_subtle: Rgba::hex(0x182133),
                border_strong: Rgba::hex(0x25334d),
                text_primary: Rgba::hex(0xf0f4fc),
                text_secondary: Rgba::hex(0xb2c0d8),
                text_muted: Rgba::hex(0x8899b5),
                accent: Rgba::hex(DEFAULT_ACCENT_HEX),
                accent_hover: Rgba::hex(0x2990ff),
                accent_pressed: Rgba::hex(0x0062cc),
                selection_fill: Rgba::rgba(0x00, 0x7a, 0xff, 46),
                focus_ring: Rgba::hex(DEFAULT_ACCENT_HEX),
                success: Rgba::hex(0x32d583),
                warning: Rgba::hex(0xfdb022),
                danger: Rgba::hex(0xff5252),
                modal_scrim: Rgba::rgba(5, 9, 18, 160),
            },
            ThemeMode::HighContrast => Self {
                app_bg: Rgba::hex(0x000000),
                canvas_backdrop: Rgba::hex(0x000000),
                panel: Rgba::hex(0x000000),
                sidebar: Rgba::hex(0x0a0a0a),
                tab_bar: Rgba::hex(0x0a0a0a),
                toolbar: Rgba::hex(0x121212),
                card: Rgba::hex(0x141414),
                surface_primary: Rgba::hex(0x0a0a0a),
                surface_secondary: Rgba::hex(0x141414),
                surface_elevated: Rgba::hex(0x1c1c1c),
                border_subtle: Rgba::hex(0xd4d4d4),
                border_strong: Rgba::hex(0xffffff),
                text_primary: Rgba::hex(0xffffff),
                text_secondary: Rgba::hex(0xebebeb),
                text_muted: Rgba::hex(0xd4d4d4),
                accent: Rgba::hex(0x3395ff),
                accent_hover: Rgba::hex(0x66b0ff),
                accent_pressed: Rgba::hex(DEFAULT_ACCENT_HEX),
                selection_fill: Rgba::rgba(0x33, 0x95, 0xff, 72),
                focus_ring: Rgba::hex(0xffe600),
                success: Rgba::hex(0x52ff91),
                warning: Rgba::hex(0xffdc40),
                danger: Rgba::hex(0xff6b6b),
                modal_scrim: Rgba::rgba(0, 0, 0, 200),
            },
        }
    }
}

pub mod spacing {
    pub const UNIT: f32 = 4.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
}

/// Intentional typography scale rooted around a 16px prose base (Section 17 & 22).
pub mod typography {
    pub const MICRO: f32 = 11.0;
    pub const CAPTION: f32 = 12.0;
    pub const CONTROL: f32 = 13.5;
    pub const BODY_UI: f32 = 14.0;
    pub const PROSE_BASE: f32 = 16.0;
    pub const SECTION_HEADING: f32 = 18.0;
    pub const PAGE_TITLE: f32 = 24.0;
    pub const DISPLAY: f32 = 28.0;

    /// All-caps optical tracking range (5% to 12% of font size).
    pub const TRACKING_CAPS_MIN: f32 = 0.05;
    pub const TRACKING_CAPS_DEFAULT: f32 = 0.08;
    pub const TRACKING_CAPS_MAX: f32 = 0.12;
}

/// Standard icon sizing on the 24x24 mask grid.
pub mod icon_size {
    pub const SM: f32 = 14.0;
    pub const MD: f32 = 16.0;
    pub const TOOLBAR: f32 = 18.0;
    pub const LG: f32 = 20.0;
    pub const XL: f32 = 24.0;
}

/// Corner radius tokens plus optical concentricity helper (`inner = outer - padding`).
pub mod radii {
    pub const CONTROL: f32 = 6.0;
    pub const CARD: f32 = 10.0;
    pub const PANEL: f32 = 12.0;
    pub const SHEET: f32 = 14.0;
    pub const PILL: f32 = 999.0;
}

/// Enforce optical concentricity on nested cards, popovers, and toolbar groups.
pub fn concentric_radius(outer: f32, padding: f32) -> f32 {
    (outer - padding).max(2.0)
}

/// Nested corner radius accounting for both container padding and outer border edge (`outer - pad - edge`).
pub fn nested_radius(outer: f32, padding: f32, edge: f32) -> f32 {
    (outer - padding - edge).max(0.0)
}

/// Outer corner radius computed from an inner element's radius, padding, and border edge.
pub fn outer_nested_radius(inner: f32, padding: f32, edge: f32) -> f32 {
    (inner + padding + edge).max(0.0)
}

/// Focus Flight map atmosphere presets (stylized vector atlas + HUD tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlightTheme {
    #[default]
    EmeraldAtlas,
    MidnightRadar,
    SunsetHorizon,
    ArcticMinimal,
}

impl FlightTheme {
    pub const ALL: [Self; 4] = [
        Self::EmeraldAtlas,
        Self::MidnightRadar,
        Self::SunsetHorizon,
        Self::ArcticMinimal,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::EmeraldAtlas => "Emerald Atlas",
            Self::MidnightRadar => "Midnight Radar",
            Self::SunsetHorizon => "Sunset Horizon",
            Self::ArcticMinimal => "Arctic Minimal",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::EmeraldAtlas => Self::MidnightRadar,
            Self::MidnightRadar => Self::SunsetHorizon,
            Self::SunsetHorizon => Self::ArcticMinimal,
            Self::ArcticMinimal => Self::EmeraldAtlas,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FlightPalette {
    pub ocean_top: Rgba,
    pub ocean_bottom: Rgba,
    pub land_base: Rgba,
    pub land_relief: Rgba,
    pub land_coast: Rgba,
    pub grid_line: Rgba,
    pub city_label: Rgba,
    pub route_done: Rgba,
    pub route_pending: Rgba,
    pub contrail: Rgba,
    pub plane_body: Rgba,
    pub plane_wing_shade: Rgba,
    pub tag_bg: Rgba,
    pub tag_fg: Rgba,
    pub tag_iata_bg: Rgba,
    pub tag_iata_fg: Rgba,
    pub hud_bg: Rgba,
    pub hud_iridescent_a: Rgba,
    pub hud_iridescent_b: Rgba,
    pub hud_fg: Rgba,
    pub hud_sub: Rgba,
    pub pill_bg: Rgba,
    pub pill_fg: Rgba,
}

impl FlightPalette {
    pub fn for_theme(theme: FlightTheme) -> Self {
        match theme {
            FlightTheme::EmeraldAtlas => Self {
                ocean_top: Rgba::hex(0x0b3a6a),
                ocean_bottom: Rgba::hex(0x07264d),
                land_base: Rgba::hex(0x2a7a5c),
                land_relief: Rgba::hex(0x3a926f),
                land_coast: Rgba::rgba(0x78, 0xd4, 0xb0, 96),
                grid_line: Rgba::rgba(255, 255, 255, 22),
                city_label: Rgba::rgba(236, 246, 255, 196),
                route_done: Rgba::hex(0x0b1018),
                route_pending: Rgba::rgba(14, 22, 34, 150),
                contrail: Rgba::rgba(210, 245, 255, 185),
                plane_body: Rgba::hex(0xf6f8fb),
                plane_wing_shade: Rgba::hex(0xcbd5e1),
                tag_bg: Rgba::hex(0x0d0f14),
                tag_fg: Rgba::hex(0xf8fafc),
                tag_iata_bg: Rgba::hex(0x7c5cff),
                tag_iata_fg: Rgba::hex(0xffffff),
                hud_bg: Rgba::rgba(12, 13, 17, 242),
                hud_iridescent_a: Rgba::rgba(125, 211, 252, 72),
                hud_iridescent_b: Rgba::rgba(167, 139, 250, 72),
                hud_fg: Rgba::hex(0xf5f5f7),
                hud_sub: Rgba::hex(0x9ca3af),
                pill_bg: Rgba::rgba(18, 20, 26, 236),
                pill_fg: Rgba::hex(0xf5f5f7),
            },
            FlightTheme::MidnightRadar => Self {
                ocean_top: Rgba::hex(0x090e1a),
                ocean_bottom: Rgba::hex(0x050811),
                land_base: Rgba::hex(0x142238),
                land_relief: Rgba::hex(0x1d314f),
                land_coast: Rgba::rgba(0x38, 0xbd, 0xf8, 86),
                grid_line: Rgba::rgba(56, 189, 248, 24),
                city_label: Rgba::rgba(186, 230, 253, 180),
                route_done: Rgba::hex(0x38bdf8),
                route_pending: Rgba::rgba(148, 163, 184, 120),
                contrail: Rgba::rgba(125, 211, 252, 200),
                plane_body: Rgba::hex(0xf8fafc),
                plane_wing_shade: Rgba::hex(0x94a3b8),
                tag_bg: Rgba::hex(0x0f172a),
                tag_fg: Rgba::hex(0xf1f5f9),
                tag_iata_bg: Rgba::hex(0x0284c7),
                tag_iata_fg: Rgba::hex(0xffffff),
                hud_bg: Rgba::rgba(18, 26, 42, 236),
                hud_iridescent_a: Rgba::rgba(56, 189, 248, 64),
                hud_iridescent_b: Rgba::rgba(129, 140, 248, 64),
                hud_fg: Rgba::hex(0xf8fafc),
                hud_sub: Rgba::hex(0x94a3b8),
                pill_bg: Rgba::rgba(30, 41, 59, 224),
                pill_fg: Rgba::hex(0xf8fafc),
            },
            FlightTheme::SunsetHorizon => Self {
                ocean_top: Rgba::hex(0x1f1c3a),
                ocean_bottom: Rgba::hex(0x2d1e40),
                land_base: Rgba::hex(0x473359),
                land_relief: Rgba::hex(0x614473),
                land_coast: Rgba::rgba(251, 146, 60, 108),
                grid_line: Rgba::rgba(253, 186, 116, 22),
                city_label: Rgba::rgba(254, 215, 170, 195),
                route_done: Rgba::hex(0xfb923c),
                route_pending: Rgba::rgba(253, 186, 116, 120),
                contrail: Rgba::rgba(254, 240, 138, 190),
                plane_body: Rgba::hex(0xfffbeb),
                plane_wing_shade: Rgba::hex(0xfed7aa),
                tag_bg: Rgba::hex(0x1e1326),
                tag_fg: Rgba::hex(0xfff7ed),
                tag_iata_bg: Rgba::hex(0xea580c),
                tag_iata_fg: Rgba::hex(0xffffff),
                hud_bg: Rgba::rgba(32, 22, 44, 236),
                hud_iridescent_a: Rgba::rgba(251, 146, 60, 74),
                hud_iridescent_b: Rgba::rgba(232, 121, 249, 64),
                hud_fg: Rgba::hex(0xfff7ed),
                hud_sub: Rgba::hex(0xfdba74),
                pill_bg: Rgba::rgba(46, 30, 62, 224),
                pill_fg: Rgba::hex(0xfff7ed),
            },
            FlightTheme::ArcticMinimal => Self {
                ocean_top: Rgba::hex(0xdde8f2),
                ocean_bottom: Rgba::hex(0xc9dae9),
                land_base: Rgba::hex(0xf4f7fa),
                land_relief: Rgba::hex(0xe6edf4),
                land_coast: Rgba::rgba(100, 116, 139, 90),
                grid_line: Rgba::rgba(71, 85, 105, 22),
                city_label: Rgba::rgba(51, 65, 85, 190),
                route_done: Rgba::hex(0x0f172a),
                route_pending: Rgba::rgba(100, 116, 139, 135),
                contrail: Rgba::rgba(59, 130, 246, 145),
                plane_body: Rgba::hex(0x1e293b),
                plane_wing_shade: Rgba::hex(0x475569),
                tag_bg: Rgba::hex(0x111827),
                tag_fg: Rgba::hex(0xf8fafc),
                tag_iata_bg: Rgba::hex(0x2563eb),
                tag_iata_fg: Rgba::hex(0xffffff),
                hud_bg: Rgba::rgba(255, 255, 255, 242),
                hud_iridescent_a: Rgba::rgba(191, 219, 254, 125),
                hud_iridescent_b: Rgba::rgba(221, 214, 254, 115),
                hud_fg: Rgba::hex(0x0f172a),
                hud_sub: Rgba::hex(0x64748b),
                pill_bg: Rgba::rgba(255, 255, 255, 232),
                pill_fg: Rgba::hex(0x0f172a),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BoardingPassPalette {
    pub shell_bg: Rgba,
    pub shell_fg: Rgba,
    pub shell_muted: Rgba,
    pub ticket_paper: Rgba,
    pub ticket_ink: Rgba,
    pub ticket_muted: Rgba,
    pub perforation: Rgba,
    pub sheen_a: Rgba,
    pub sheen_b: Rgba,
    pub sheen_c: Rgba,
    pub seat_avail: Rgba,
    pub seat_occupied: Rgba,
    pub seat_aisle: Rgba,
}

impl BoardingPassPalette {
    pub const DEFAULT: Self = Self {
        shell_bg: Rgba::hex(0x0b0b0d),
        shell_fg: Rgba::hex(0xf5f5f7),
        shell_muted: Rgba::hex(0x9a9aa3),
        ticket_paper: Rgba::hex(0xfafafa),
        ticket_ink: Rgba::hex(0x09090b),
        ticket_muted: Rgba::hex(0x63636e),
        perforation: Rgba::hex(0xd4d4d8),
        sheen_a: Rgba::rgba(167, 139, 250, 86),
        sheen_b: Rgba::rgba(96, 165, 250, 86),
        sheen_c: Rgba::rgba(244, 114, 182, 68),
        seat_avail: Rgba::hex(0x1f1f24),
        seat_occupied: Rgba::hex(0x141418),
        seat_aisle: Rgba::hex(0x0f0f12),
    };
}

/// Optical nudge (logical px) for asymmetric glyphs such as play triangles inside circles.
pub const fn optical_play_icon_offset_x(icon_size_px: f32) -> f32 {
    icon_size_px * 0.08
}

/// Obsidian + Notion fused workspace semantic tokens extracted from desktop stylesheets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObsidianNotionPalette {
    pub ribbon_bg: Rgba,
    pub sidebar_bg: Rgba,
    pub canvas_bg: Rgba,
    pub tab_bar_bg: Rgba,
    pub surface_elevated: Rgba,
    pub surface_hover: Rgba,
    pub border: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub accent_purple: Rgba,
    pub callout_bg: Rgba,
}

impl ObsidianNotionPalette {
    pub const DARK: Self = Self {
        ribbon_bg: Rgba::hex(0x080808),
        sidebar_bg: Rgba::hex(0x090909),
        canvas_bg: Rgba::hex(0x000000),
        tab_bar_bg: Rgba::hex(0x060606),
        surface_elevated: Rgba::hex(0x111111),
        surface_hover: Rgba::hex(0x181818),
        border: Rgba::hex(0x141416),
        text_primary: Rgba::hex(0xf5f5f5),
        text_secondary: Rgba::hex(0xa3a3a3),
        text_muted: Rgba::hex(0x737373),
        accent_purple: Rgba::hex(0xff5c35),
        callout_bg: Rgba::hex(0x121212),
    };

    pub const LIGHT: Self = Self {
        ribbon_bg: Rgba::hex(0xf0f0f2),
        sidebar_bg: Rgba::hex(0xf5f5f7),
        canvas_bg: Rgba::hex(0xfafafa),
        tab_bar_bg: Rgba::hex(0xf0f0f2),
        surface_elevated: Rgba::hex(0xffffff),
        surface_hover: Rgba::hex(0xebebec),
        border: Rgba::hex(0xc8c8d0),
        text_primary: Rgba::hex(0x09090b),
        text_secondary: Rgba::hex(0x52525b),
        text_muted: Rgba::hex(0x71717a),
        accent_purple: Rgba::hex(0xea4c26),
        callout_bg: Rgba::hex(0xf4f4f5),
    };

    pub const fn for_dark(dark: bool) -> Self {
        if dark {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }
}

/// Analytical Liquid Glass capsule lens tokens inspired by `masterkpg/rust-glass`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlassControlPalette {
    pub track_off: Rgba,
    pub track_slider: Rgba,
    pub track_segmented: Rgba,
    pub rest_knob: Rgba,
    pub lens_core: Rgba,
    pub rim_specular: Rgba,
    pub rim_caustic: Rgba,
    pub chromatic_cyan: Rgba,
    pub chromatic_violet: Rgba,
    pub inner_shadow: Rgba,
    pub drop_shadow: Rgba,
    pub tick_mark: Rgba,
    pub menu_bg: Rgba,
    pub menu_border: Rgba,
}

impl GlassControlPalette {
    pub const DARK: Self = Self {
        track_off: Rgba::hex(0x424248),
        track_slider: Rgba::rgba(120, 120, 128, 108),
        track_segmented: Rgba::rgba(118, 118, 128, 64),
        rest_knob: Rgba::hex(0xebebef),
        lens_core: Rgba::rgba(255, 255, 255, 34),
        rim_specular: Rgba::rgba(255, 255, 255, 210),
        rim_caustic: Rgba::rgba(205, 228, 255, 130),
        chromatic_cyan: Rgba::rgba(120, 210, 255, 76),
        chromatic_violet: Rgba::rgba(182, 148, 255, 70),
        inner_shadow: Rgba::rgba(0, 0, 0, 52),
        drop_shadow: Rgba::rgba(0, 0, 0, 96),
        tick_mark: Rgba::rgba(255, 255, 255, 78),
        menu_bg: Rgba::rgba(36, 37, 42, 240),
        menu_border: Rgba::rgba(255, 255, 255, 12),
    };

    pub const LIGHT: Self = Self {
        track_off: Rgba::hex(0xd1d1d6),
        track_slider: Rgba::rgba(120, 120, 128, 76),
        track_segmented: Rgba::rgba(118, 118, 128, 38),
        rest_knob: Rgba::hex(0xffffff),
        lens_core: Rgba::rgba(255, 255, 255, 58),
        rim_specular: Rgba::rgba(255, 255, 255, 238),
        rim_caustic: Rgba::rgba(218, 236, 255, 155),
        chromatic_cyan: Rgba::rgba(92, 188, 255, 68),
        chromatic_violet: Rgba::rgba(160, 128, 255, 62),
        inner_shadow: Rgba::rgba(0, 0, 0, 28),
        drop_shadow: Rgba::rgba(0, 0, 0, 54),
        tick_mark: Rgba::rgba(0, 0, 0, 62),
        menu_bg: Rgba::rgba(250, 250, 253, 244),
        menu_border: Rgba::rgba(0, 0, 0, 48),
    };

    pub const fn for_dark(dark: bool) -> Self {
        if dark {
            Self::DARK
        } else {
            Self::LIGHT
        }
    }
}

/// Freenotes-inspired Focus Flight theater & compact card palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlightCardPalette {
    pub ocean: Rgba,
    pub land: Rgba,
    pub highland: Rgba,
    pub coastline: Rgba,
    pub range_ring: Rgba,
    pub tag_dark: Rgba,
    pub iata_purple: Rgba,
    pub frosted_pill: Rgba,
    pub frosted_card: Rgba,
    pub frosted_ink: Rgba,
    pub frosted_muted: Rgba,
    pub arc_trail: Rgba,
    pub runway_bg: Rgba,
}

impl FlightCardPalette {
    pub const DEFAULT: Self = Self {
        ocean: Rgba::hex(0x0f2744),
        land: Rgba::hex(0x227a58),
        highland: Rgba::hex(0x2c8e64),
        coastline: Rgba::hex(0x39a576),
        range_ring: Rgba::rgba(159, 227, 255, 175),
        tag_dark: Rgba::hex(0x111318),
        iata_purple: Rgba::hex(0x8c6bff),
        frosted_pill: Rgba::rgba(220, 238, 244, 235),
        frosted_card: Rgba::rgba(230, 240, 246, 238),
        frosted_ink: Rgba::hex(0x14161b),
        frosted_muted: Rgba::hex(0x525866),
        arc_trail: Rgba::hex(0x9fe3ff),
        runway_bg: Rgba::hex(0x161922),
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_themes_meet_wcag_aa_for_primary_and_secondary_text() {
        for mode in [
            ThemeMode::Light,
            ThemeMode::Graphite,
            ThemeMode::DarkAmoled,
            ThemeMode::Midnight,
            ThemeMode::HighContrast,
        ] {
            let p = SemanticPalette::for_theme(mode);
            assert!(
                p.text_primary.meets_wcag_aa_text(p.surface_primary),
                "{mode:?} primary text failed AA on primary surface"
            );
            assert!(
                p.text_secondary.meets_wcag_aa_text(p.surface_primary),
                "{mode:?} secondary text failed AA on primary surface"
            );
            assert!(
                p.text_primary.meets_wcag_aa_text(p.app_bg),
                "{mode:?} primary text failed AA on app background"
            );
            assert!(
                p.accent.meets_wcag_aa_ui(p.surface_primary),
                "{mode:?} accent failed AA UI contrast"
            );
        }
        let hc = SemanticPalette::for_theme(ThemeMode::HighContrast);
        assert!(hc.text_primary.meets_wcag_aaa_text(hc.surface_primary));
    }

    #[test]
    fn glass_surfaces_preserve_wcag_aa_contrast_when_composited() {
        fn over(fg: Rgba, bg: Rgba) -> Rgba {
            let a = f32::from(fg.a) / 255.0;
            let inv = 1.0 - a;
            Rgba::rgb(
                (f32::from(fg.r) * a + f32::from(bg.r) * inv).round() as u8,
                (f32::from(fg.g) * a + f32::from(bg.g) * inv).round() as u8,
                (f32::from(fg.b) * a + f32::from(bg.b) * inv).round() as u8,
            )
        }
        for mode in [
            ThemeMode::Light,
            ThemeMode::Graphite,
            ThemeMode::DarkAmoled,
            ThemeMode::Midnight,
            ThemeMode::HighContrast,
        ] {
            let p = SemanticPalette::for_theme(mode);
            for (label, surf) in [("panel", p.panel), ("toolbar", p.toolbar), ("elevated", p.surface_elevated)] {
                let comp = over(surf, p.app_bg);
                assert!(
                    p.text_primary.meets_wcag_aa_text(comp),
                    "{mode:?} primary text failed AA on composited {label} surface"
                );
                assert!(
                    p.text_secondary.meets_wcag_aa_text(comp),
                    "{mode:?} secondary text failed AA on composited {label} surface"
                );
            }
        }
    }

    #[test]
    fn oklch_converts_white_black_and_brand_blue_deterministically() {
        assert_eq!(Oklch::new(0.0, 0.0, 0.0).to_rgba(255), Rgba::rgb(0, 0, 0));
        assert_eq!(Oklch::new(1.0, 0.0, 0.0).to_rgba(255), Rgba::rgb(255, 255, 255));
        let blue = Oklch::new(0.62, 0.16, 255.0).to_rgba(255);
        assert!(blue.b > blue.r && blue.b > 180);
    }

    #[test]
    fn concentric_radius_and_density_targets_hold() {
        assert!((concentric_radius(12.0, 4.0) - 8.0).abs() < 1e-5);
        assert!((concentric_radius(4.0, 8.0) - 2.0).abs() < 1e-5);
        assert!(Density::Touch.min_hit_target_px() >= 44.0);
        assert!(Density::Comfortable.min_hit_target_px() >= 32.0);
    }
}
