use egui::{Color32, CornerRadius, Margin, Shadow, Stroke, Style, Visuals};

// Signature GoodNotes-inspired dark palette extracted from the reference screenshots
pub const BG_PILL_DARK: Color32 = Color32::from_rgb(40, 40, 44);

// Unified UI typography & spacing tokens (consistent across all menus, rows, buttons, and sheets)
pub const FONT_SHEET_TITLE: f32 = 16.0;
pub const FONT_ROW: f32 = 13.5;
pub const FONT_BUTTON: f32 = 12.5;
pub const FONT_SECTION: f32 = 12.5;
pub const FONT_SUBTITLE: f32 = 11.5;
pub const ROW_HEIGHT: f32 = 38.0;
pub const MENU_ROW_HEIGHT: f32 = 34.0;
pub const BTN_HEIGHT: f32 = 32.0;
pub const ICON_SIZE: f32 = 17.0;



static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn app_is_dark() -> bool {
    DARK.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn is_dark() -> bool {
    surface_palette().map_or_else(app_is_dark, |palette| palette.foreground == Color32::WHITE)
}

#[derive(Clone, Copy)]
struct SurfacePalette {
    background: Color32,
    foreground: Color32,
}

impl SurfacePalette {
    fn new(rgb: [u8; 3]) -> Self {
        let background = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
        let foreground = if luminance(background) > 0.179 { Color32::BLACK } else { Color32::WHITE };
        Self { background, foreground }
    }

    fn tint(self, amount: f32) -> Color32 {
        self.background.lerp_to_gamma(self.foreground, amount)
    }

    fn readable(self, color: Color32) -> Color32 {
        let bg = luminance(self.background) + 0.05;
        for blend in [0.0, 0.22, 0.44, 0.66, 0.88, 1.0] {
            let candidate = color.lerp_to_gamma(self.foreground, blend);
            let fg = luminance(candidate) + 0.05;
            if bg.max(fg) >= 4.5 * bg.min(fg) {
                return candidate;
            }
        }
        self.foreground
    }
}

fn luminance(color: Color32) -> f32 {
    let linear = egui::Rgba::from(color);
    linear.r() * 0.2126 + linear.g() * 0.7152 + linear.b() * 0.0722
}

/// Filter out surface color overrides that clash with the active light/dark interface mode
/// (e.g. an AMOLED black menu/settings override when the user switches to Light Mode).
pub fn effective_surface_bg(opt: Option<[u8; 3]>) -> Option<[u8; 3]> {
    let rgb = opt?;
    let lum = luminance(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
    if !app_is_dark() && lum < 0.25 {
        return None;
    }
    if app_is_dark() && lum > 0.50 {
        return None;
    }
    Some(rgb)
}

#[derive(Clone, Copy)]
struct SurfaceStyle {
    palette: Option<SurfacePalette>,
    density: f32,
    accent: Option<Color32>,
}

thread_local! {
    static SURFACE: std::cell::Cell<SurfaceStyle> = const {
        std::cell::Cell::new(SurfaceStyle { palette: None, density: 1.0, accent: None })
    };
}

fn surface_palette() -> Option<SurfacePalette> {
    SURFACE.with(|surface| surface.get().palette)
}

pub fn surface_density() -> f32 {
    SURFACE.with(|surface| surface.get().density)
}

pub fn with_surface<R>(
    ui: &mut egui::Ui,
    surface: crate::appearance::SurfaceLook,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    struct Restore(SurfaceStyle);
    impl Drop for Restore {
        fn drop(&mut self) {
            SURFACE.with(|surface| surface.set(self.0));
        }
    }
    let app = crate::appearance::get();
    let palette = surface
        .background
        .map(SurfacePalette::new)
        .or_else(surface_palette);
    let density = surface.density.unwrap_or(app.density).factor();
    let accent = surface.accent.map(|[r, g, b]| Color32::from_rgb(r, g, b));
    let previous = SURFACE.with(|current| current.replace(SurfaceStyle { palette, density, accent }));
    let _restore = Restore(previous);
    let style = ui.style_mut();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0) * density;
    style.spacing.button_padding = egui::vec2(12.0, 6.0) * density;
    style.spacing.interact_size.y = 30.0 * density;
    let radius = match surface.corners.unwrap_or(app.corners) {
        crate::appearance::Corners::Sharp => 4,
        crate::appearance::Corners::Soft => 10,
        crate::appearance::Corners::Pill => 18,
    };
    let visuals = &mut style.visuals;
    visuals.menu_corner_radius = CornerRadius::same(radius);
    visuals.window_stroke = Stroke::NONE;
    visuals.hyperlink_color = accent_color();
    visuals.selection.bg_fill = sidebar_active();
    visuals.selection.stroke.color = accent_color();
    if let Some(palette) = palette {
        visuals.dark_mode = is_dark();
        visuals.window_fill = palette.background;
        visuals.panel_fill = palette.background;
        visuals.extreme_bg_color = fill_control();
        visuals.faint_bg_color = fill_soft();
    }
    let widgets = &mut visuals.widgets;
    for (widget, fill) in [
        (&mut widgets.noninteractive, fill_soft()),
        (&mut widgets.inactive, fill_control()),
        (&mut widgets.hovered, fill_control().lerp_to_gamma(text_primary(), 0.08)),
        (&mut widgets.active, sidebar_active()),
        (&mut widgets.open, sidebar_active()),
    ] {
        widget.corner_radius = CornerRadius::same(radius);
        widget.bg_stroke = Stroke::NONE;
        if let Some(palette) = palette {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.fg_stroke.color = palette.foreground;
        }
    }
    add(ui)
}
pub fn set_dark(on: bool) {
    DARK.store(on, std::sync::atomic::Ordering::Relaxed);
}
/// Tests that flip the global light/dark or accent take this first, so they cannot interleave.
#[cfg(test)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn pick(light: (u8, u8, u8), dark: (u8, u8, u8)) -> Color32 {
    if !is_dark() {
        return Color32::from_rgb(light.0, light.1, light.2);
    }
    let c = flavour(dark);
    Color32::from_rgb(c.0, c.1, c.2)
}

/// The dark flavour (Appearance): surfaces, which are the very dark values, are lifted or tinted; text and
/// icons (light values) are left alone. AMOLED is the colours as written.
fn flavour(c: (u8, u8, u8)) -> (u8, u8, u8) {
    use crate::appearance::DarkFlavour;
    let lum = c.0 as u32 + c.1 as u32 + c.2 as u32;
    if lum > 260 {
        return c;
    }
    let f = |v: u8, k: f32, add: f32| (v as f32 * k + add).round().clamp(0.0, 255.0) as u8;
    match crate::appearance::styles().2 {
        DarkFlavour::Amoled | DarkFlavour::HighContrast => c,
        DarkFlavour::Soft => (f(c.0, 0.55, 26.0), f(c.1, 0.55, 26.0), f(c.2, 0.55, 29.0)),
        DarkFlavour::Midnight => (f(c.0, 0.8, 6.0), f(c.1, 0.85, 12.0), f(c.2, 0.9, 30.0)),
    }
}
/// Convert OKLCH `(L in 0..1, C in 0..0.4, hue degrees)` to gamut-clamped `Color32`.
pub fn oklch(l: f32, c: f32, degrees: f32) -> Color32 {
    let [r, g, b] = oklch_rgb(l, c, degrees);
    Color32::from_rgb(r, g, b)
}

/// Concentric radius helper so nested containers keep visually parallel corners (`outer - pad`, clamped to 4px grid).
pub const fn concentric_radius(outer: u8, pad: u8) -> CornerRadius {
    let raw = outer.saturating_sub(pad);
    let snapped = if raw <= 2 { raw } else { ((raw + 2) / 4) * 4 };
    CornerRadius::same(snapped)
}

/// Active semantic palette from the centralized `notesys-design-system` crate.
pub fn design_palette() -> notesys_design_system::tokens::SemanticPalette {
    use crate::appearance::DarkFlavour;
    use notesys_design_system::tokens::{SemanticPalette, ThemeMode};
    let mode = if !is_dark() {
        ThemeMode::Light
    } else {
        match crate::appearance::styles().2 {
            DarkFlavour::Amoled => ThemeMode::DarkAmoled,
            DarkFlavour::Soft => ThemeMode::Graphite,
            DarkFlavour::Midnight => ThemeMode::Midnight,
            DarkFlavour::HighContrast => ThemeMode::HighContrast,
        }
    };
    SemanticPalette::for_theme(mode)
}

/// Resolve OKLCH tokens via the centralized `notesys-design-system` crate.
fn oklch_rgb(l: f32, c: f32, degrees: f32) -> [u8; 3] {
    let c = notesys_design_system::tokens::Oklch::new(l, c, degrees).to_rgba(255);
    [c.r, c.g, c.b]
}

#[allow(dead_code)]
fn oklch_pair(light: (f32, f32, f32), dark: (f32, f32, f32)) -> Color32 {
    if !is_dark() {
        let [r, g, b] = oklch_rgb(light.0, light.1, light.2);
        Color32::from_rgb(r, g, b)
    } else {
        let [r, g, b] = oklch_rgb(dark.0, dark.1, dark.2);
        let (r, g, b) = flavour((r, g, b));
        Color32::from_rgb(r, g, b)
    }
}

pub fn token_color(rgb: notesys_design_system::tokens::Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(rgb.r, rgb.g, rgb.b, rgb.a)
}

pub fn bg_library_sidebar() -> Color32 {
    if let Some(c) = effective_surface_bg(crate::appearance::sidebar_bg()) {
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    token_color(design_palette().sidebar)
}
pub fn bg_library_main() -> Color32 {
    if let Some(c) = effective_surface_bg(crate::appearance::home_bg()) {
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    token_color(design_palette().app_bg)
}
pub fn bg_canvas_backdrop() -> Color32 {
    if let Some(c) = crate::appearance::backdrop() {
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    token_color(design_palette().canvas_backdrop)
}
pub fn bg_panel() -> Color32 { token_color(design_palette().panel) }
pub fn bg_popover() -> Color32 {
    if let Some(c) = effective_surface_bg(crate::appearance::card_bg()) {
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    token_color(design_palette().surface_elevated)
}
static ACCENT_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(notesys_design_system::tokens::DEFAULT_ACCENT_HEX);
pub fn set_accent_rgb(rgb: [u8; 3]) {
    let packed = ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | (rgb[2] as u32);
    ACCENT_RGB.store(packed, std::sync::atomic::Ordering::Relaxed);
}
static VIBRANCY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3F80_0000); // 1.0f32
pub fn set_vibrancy(v: f32) {
    VIBRANCY.store(v.clamp(0.4, 2.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}
pub fn vibrancy() -> f32 {
    f32::from_bits(VIBRANCY.load(std::sync::atomic::Ordering::Relaxed))
}
/// Scale a colour's saturation by `k` (1.0 = unchanged), keeping hue and brightness.
pub fn saturate(c: Color32, k: f32) -> Color32 {
    let (r, g, b) = (c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    if mx <= 0.0 || (mx - mn) < 1e-4 {
        return c;
    }
    let s = ((mx - mn) / mx * k).clamp(0.0, 1.0);
    let new_mn = mx * (1.0 - s);
    let f = |x: f32| ((new_mn + (x - mn) / (mx - mn) * (mx - new_mn)) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), c.a())
}
/// The accent colour the user picked, with the interface vibrancy applied.
pub fn accent_color() -> Color32 {
    let v = ACCENT_RGB.load(std::sync::atomic::Ordering::Relaxed);
    let color = SURFACE.with(|surface| surface.get().accent).unwrap_or_else(|| {
        let rgb = Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8);
        saturate(rgb, vibrancy())
    });
    surface_palette().map_or(color, |palette| palette.readable(color))
}

/// Scale a colour's brightness.
fn scaled(c: Color32, k: f32) -> Color32 {
    let f = |x: u8| (x as f32 * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}
/// The editor's top bars follow the accent colour: a deep tint of it in light mode and a near-black
/// wash of it in dark mode.
pub fn toolbar_bg() -> Color32 {
    let style = crate::appearance::styles().0;
    if style == crate::appearance::BarStyle::White {
        return token_color(design_palette().toolbar);
    }
    bar_color(style, if is_dark() { Color32::BLACK } else { Color32::from_rgb(0x38, 0x61, 0xA5) }, 0.62, 0.20)
}
pub fn tab_bar_bg() -> Color32 {
    use crate::appearance::BarStyle;
    let st = crate::appearance::styles().1;
    if st == BarStyle::White {
        return token_color(design_palette().tab_bar);
    }
    bar_color(st, if is_dark() { Color32::BLACK } else { Color32::from_rgb(0x20, 0x48, 0x80) }, 0.45, 0.14)
}
/// A top bar in the chosen style. `navy` is the default look; `light_k` / `dark_k` say how much of the
/// accent the Accent style keeps in light and dark mode.
fn bar_color(style: crate::appearance::BarStyle, navy: Color32, light_k: f32, dark_k: f32) -> Color32 {
    use crate::appearance::BarStyle;
    match style {
        BarStyle::Navy => navy,
        BarStyle::Accent => scaled(accent_color(), if is_dark() { dark_k } else { light_k }),
        BarStyle::White => if is_dark() { Color32::from_rgb(28, 28, 30) } else { Color32::from_rgb(248, 248, 250) },
        BarStyle::Black => Color32::from_rgb(10, 10, 12),
    }
}
/// Whether the toolbar is light (so its icons and labels must be dark).
pub fn toolbar_is_light() -> bool {
    !is_dark() && crate::appearance::styles().0 == crate::appearance::BarStyle::White
}
/// Whether the document tab bar is light (so its labels and chrome buttons must be dark).
pub fn tab_bar_is_light() -> bool {
    !is_dark() && crate::appearance::styles().1 == crate::appearance::BarStyle::White
}
pub fn tab_bar_icon_fg() -> Color32 {
    if tab_bar_is_light() { token_color(design_palette().text_primary) } else { Color32::WHITE }
}
pub fn tab_active_bg() -> Color32 {
    if is_dark() {
        token_color(design_palette().surface_elevated)
    } else if tab_bar_is_light() {
        token_color(design_palette().surface_primary)
    } else if crate::appearance::styles().1 == crate::appearance::BarStyle::Navy {
        Color32::from_rgb(0x38, 0x61, 0xA5)
    } else {
        lighten(tab_bar_bg(), 0.16)
    }
}
fn lighten(c: Color32, t: f32) -> Color32 {
    let f = |v: u8| (v as f32 + (255.0 - v as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}
/// The selected top-bar tool: accent-tinted pill in NSM UI light and dark modes so foreground accent stays high-contrast.
pub fn toolbar_active_pill() -> Color32 {
    if toolbar_is_light() || is_dark() {
        return accent_color().gamma_multiply(0.18);
    }
    Color32::WHITE
}
pub fn toolbar_icon_fg() -> Color32 {
    if toolbar_is_light() { token_color(design_palette().text_primary) } else { Color32::WHITE }
}
pub fn toolbar_active_fg() -> Color32 {
    if toolbar_is_light() || is_dark() {
        return accent_color();
    }
    toolbar_bg()
}
pub fn sidebar_active() -> Color32 {
    let a = accent_color();
    if let Some(palette) = surface_palette() {
        return palette.background.lerp_to_gamma(a, 0.20);
    }
    token_color(design_palette().surface_elevated).lerp_to_gamma(a, 0.16)
}
pub fn text_primary() -> Color32 {
    surface_palette().map_or_else(|| token_color(design_palette().text_primary), |palette| palette.foreground)
}
pub fn text_secondary() -> Color32 {
    surface_palette().map_or_else(|| token_color(design_palette().text_secondary), |palette| palette.readable(palette.tint(0.75)))
}
pub fn text_muted() -> Color32 {
    surface_palette().map_or_else(|| token_color(design_palette().text_muted), |palette| palette.readable(palette.tint(0.60)))
}
pub fn border_subtle() -> Color32 { token_color(design_palette().border_subtle) }
pub fn toolbar_hover() -> Color32 { if is_dark() { Color32::from_white_alpha(20) } else { Color32::from_black_alpha(14) } }
/// Raised card / popover surface.
pub fn card_fill() -> Color32 {
    if let Some(palette) = surface_palette() {
        return palette.tint(0.055);
    }
    if let Some(c) = crate::appearance::card_bg() {
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    token_color(design_palette().card)
}
/// Soft control fill (inputs, pills inside cards).
pub fn fill_soft() -> Color32 {
    surface_palette().map_or_else(|| token_color(design_palette().surface_secondary), |palette| palette.tint(0.08))
}
pub fn fill_control() -> Color32 {
    surface_palette().map_or_else(|| token_color(design_palette().surface_secondary).lerp_to_gamma(text_primary(), 0.04), |palette| palette.tint(0.13))
}
/// Icon / glyph colour on bars.
pub fn icon_fg() -> Color32 {
    surface_palette().map_or_else(text_primary, |palette| palette.foreground)
}
/// Segmented-control track and selected pill.
pub fn seg_track() -> Color32 {
    surface_palette().map_or_else(
        || token_color(design_palette().surface_secondary),
        |palette| palette.tint(0.10),
    )
}
pub fn seg_pill() -> Color32 {
    surface_palette().map_or_else(
        || {
            if is_dark() {
                token_color(design_palette().surface_elevated)
            } else {
                Color32::WHITE
            }
        },
        |palette| palette.tint(0.22),
    )
}

pub const ACCENT_DANGER: Color32 = Color32::from_rgb(255, 59, 48);
pub const ACCENT_SUCCESS: Color32 = Color32::from_rgb(52, 199, 89);
pub const ACCENT_STAR: Color32 = Color32::from_rgb(248, 198, 56);

/// High-contrast semantic status text for light & dark themes.
pub fn status_success_text() -> Color32 {
    pick((28, 128, 68), (140, 215, 170))
}
/// Warning / caution / medium-difficulty accent.
pub fn status_warning() -> Color32 {
    pick((180, 110, 30), (210, 140, 55))
}
/// Quiz option highlight fills (paired with white foreground text).
pub fn quiz_correct_fill() -> Color32 {
    Color32::from_rgb(38, 128, 76)
}
pub fn quiz_wrong_fill() -> Color32 {
    Color32::from_rgb(168, 48, 46)
}
/// Floating pill active chip fill & foreground (high contrast on light Mica & dark surfaces).
pub fn pill_active_bg() -> Color32 {
    if is_dark() {
        token_color(design_palette().surface_elevated)
    } else {
        accent_color()
    }
}
pub fn pill_active_fg() -> Color32 {
    Color32::WHITE
}
/// Locked-notebook cover scrim & padlock icon color.
pub fn locked_scrim() -> Color32 {
    if is_dark() {
        Color32::from_rgba_unmultiplied(18, 18, 22, 188)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 184)
    }
}
pub fn locked_scrim_icon() -> Color32 {
    pick((0x3C, 0x3C, 0x43), (225, 225, 232))
}


/// Initial theme: fonts + visuals for the current mode.
pub fn apply_theme(ctx: &egui::Context) {
    ctx.set_fonts(base_font_definitions());
    apply_visuals(ctx);
}

#[cfg_attr(not(windows), allow(dead_code))]
/// A DWORD as Windows stores colours (`0xAABBGGRR`) to `[r, g, b]`.
pub fn abgr_to_rgb(v: u32) -> [u8; 3] {
    [(v & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, ((v >> 16) & 0xFF) as u8]
}

/// The accent colour chosen in Windows Settings, when it can be read.
pub fn os_accent() -> Option<[u8; 3]> {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        static KEY: OnceLock<Vec<u16>> = OnceLock::new();
        static VAL: OnceLock<Vec<u16>> = OnceLock::new();
        let key = KEY.get_or_init(|| "Software\\Microsoft\\Windows\\DWM\0".encode_utf16().collect());
        let val = VAL.get_or_init(|| "AccentColor\0".encode_utf16().collect());
        let mut data: u32 = 0;
        let mut size: u32 = 4;
        // SAFETY: valid NUL-terminated UTF-16 strings; data/size describe a DWORD out-buffer.
        let rc = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut u32 as *mut _, &mut size) };
        (rc == 0).then(|| abgr_to_rgb(data))
    }
    #[cfg(not(windows))]
    None
}

/// Windows "Choose your default app mode" (Settings > Personalization > Colors).
pub fn os_prefers_dark() -> bool {
    #[cfg(windows)]
    {
        use std::sync::OnceLock;
        use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        static KEY: OnceLock<Vec<u16>> = OnceLock::new();
        static VAL: OnceLock<Vec<u16>> = OnceLock::new();
        let key = KEY.get_or_init(|| "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0".encode_utf16().collect());
        let val = VAL.get_or_init(|| "AppsUseLightTheme\0".encode_utf16().collect());
        let mut data: u32 = 1;
        let mut size: u32 = 4;
        // SAFETY: valid NUL-terminated UTF-16 strings; data/size describe a DWORD out-buffer.
        let rc = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut data as *mut u32 as *mut _, &mut size)
        };
        rc == 0 && data == 0
    }
    #[cfg(not(windows))]
    false
}

/// (Re)build the egui style for the current light / dark mode.
pub fn apply_visuals(ctx: &egui::Context) {
    let look = crate::appearance::get();
    // Corner roundness and density from Appearance. Soft + Comfortable are the defaults the app shipped with.
    let (rw, rn): (u8, u8) = match look.corners {
        crate::appearance::Corners::Sharp => (4, 3),
        crate::appearance::Corners::Soft => (12, 8),
        crate::appearance::Corners::Pill => (18, 12),
    };
    let dens = look.density.factor();
    let mut visuals = if is_dark() { Visuals::dark() } else { Visuals::light() };
    visuals.window_fill = bg_popover();
    visuals.override_text_color = None;
    visuals.panel_fill = bg_library_main();
    visuals.faint_bg_color = fill_soft();
    visuals.extreme_bg_color = card_fill();
    let pal = design_palette();
    let hairline = Stroke::new(1.0_f32, token_color(pal.border_subtle));
    let hairline_strong = Stroke::new(1.0_f32, token_color(pal.border_strong));

    visuals.window_corner_radius = CornerRadius::same(rw);
    visuals.menu_corner_radius = CornerRadius::same(rw);
    visuals.window_stroke = hairline;
    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: if is_dark() { 24 } else { 28 },
        spread: 0,
        color: Color32::from_black_alpha(if is_dark() { 96 } else { 28 }),
    };
    visuals.popup_shadow = visuals.window_shadow;
    let ac = accent_color();
    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(ac.r(), ac.g(), ac.b(), 44);
    visuals.selection.stroke = Stroke::new(1.0_f32, ac);

    visuals.widgets.noninteractive.bg_fill = bg_panel();
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, text_primary());
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(rn);

    visuals.widgets.inactive.bg_fill = fill_control();
    visuals.widgets.inactive.weak_bg_fill = fill_control();
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text_primary());
    visuals.widgets.inactive.bg_stroke = hairline;
    visuals.widgets.inactive.corner_radius = CornerRadius::same(rw);

    let hov = if is_dark() {
        token_color(pal.surface_elevated)
    } else {
        token_color(pal.surface_secondary)
    };
    visuals.widgets.hovered.bg_fill = hov;
    visuals.widgets.hovered.weak_bg_fill = hov;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text_primary());
    visuals.widgets.hovered.bg_stroke = hairline_strong;
    visuals.widgets.hovered.corner_radius = CornerRadius::same(rw);

    // Pressed = crisp accent tint without layout-jittering expansion
    let act = if is_dark() {
        bg_popover().lerp_to_gamma(ac, 0.28)
    } else {
        Color32::WHITE.lerp_to_gamma(ac, 0.16)
    };
    visuals.widgets.active.bg_fill = act;
    visuals.widgets.active.weak_bg_fill = act;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, text_primary());
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ac.gamma_multiply(0.75));
    visuals.widgets.active.corner_radius = CornerRadius::same(rw);
    visuals.widgets.open.bg_fill = act;
    visuals.widgets.open.weak_bg_fill = act;
    visuals.widgets.open.bg_stroke = hairline_strong;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, text_primary());
    visuals.widgets.open.corner_radius = CornerRadius::same(rw);

    let mut style = Style {
        visuals,
        animation_time: 0.12,
        text_styles: [
            (egui::TextStyle::Small, egui::FontId::new(FONT_SUBTITLE, egui::FontFamily::Proportional)),
            (egui::TextStyle::Body, egui::FontId::new(FONT_ROW, egui::FontFamily::Proportional)),
            (egui::TextStyle::Button, egui::FontId::new(FONT_BUTTON, egui::FontFamily::Proportional)),
            (egui::TextStyle::Heading, egui::FontId::new(20.0, egui::FontFamily::Proportional)),
            (egui::TextStyle::Monospace, egui::FontId::new(12.5, egui::FontFamily::Monospace)),
        ]
        .into(),
        ..Style::default()
    };
    style.spacing.item_spacing = egui::vec2(8.0 * dens, 6.0 * dens);
    style.spacing.button_padding = egui::vec2(12.0 * dens, 6.0 * dens);
    style.spacing.slider_width = 112.0 * dens;
    style.spacing.menu_margin = Margin::same(8);
    style.spacing.interact_size.y = 30.0 * dens;
    style.spacing.window_margin = Margin::same(12);
    style.interaction.tooltip_delay = 0.45;
    style.interaction.show_tooltips_only_when_still = true;
    style.visuals.widgets.active.expansion = 0.0;
    style.visuals.widgets.hovered.expansion = 0.0;
    ctx.set_style(style);
}


/// Vertical two-colour gradient fill (gives bars and pills depth instead of flat colour).
pub fn vgradient(painter: &egui::Painter, rect: egui::Rect, top: Color32, bottom: Color32) {
    use egui::epaint::{Mesh, Vertex};
    let mut m = Mesh::default();
    let uv = egui::Pos2::ZERO;
    m.vertices.push(Vertex { pos: rect.left_top(), uv, color: top });
    m.vertices.push(Vertex { pos: rect.right_top(), uv, color: top });
    m.vertices.push(Vertex { pos: rect.right_bottom(), uv, color: bottom });
    m.vertices.push(Vertex { pos: rect.left_bottom(), uv, color: bottom });
    m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(m));
}

/// Soft drop shadow cast below a bar, drawn above panels but beneath floating UI.
pub fn bar_shadow(ctx: &egui::Context, bar: egui::Rect, id: &str) {
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::new(id)));
    let r = egui::Rect::from_min_max(egui::pos2(bar.left(), bar.bottom()), egui::pos2(bar.right(), bar.bottom() + 12.0));
    vgradient(&p, r, Color32::from_black_alpha(34), Color32::TRANSPARENT);
}


// ---------------------------------------------------------------------------------------------
// Typography (Apple-style): a San-Francisco-like system face, size-specific tracking
// ---------------------------------------------------------------------------------------------

/// NoteSys Sans (SIL OFL 1.1, assets/fonts/LICENSE-NoteSysSans-OFL.txt): clean humanist grotesque face.
/// Apple's San Francisco itself is licensed for Apple platforms only and cannot be bundled.
pub const NOTESYS_SANS_TTF: &[u8] = include_bytes!("../../assets/fonts/NoteSysSans-Regular.ttf");
/// SemiBold cut: headings, card titles, buttons.
pub const NOTESYS_SANS_SEMI_TTF: &[u8] = include_bytes!("../../assets/fonts/NoteSysSans-SemiBold.ttf");

/// Folders searched for SF Pro files (kept out of the source tree and shipped beside the exe):
/// `fonts/` next to the exe and `%LOCALAPPDATA%/NoteSys/fonts/`.
pub fn sf_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(d) = exe.parent()
    {
        dirs.push(d.join("fonts"));
    }
    if let Some(d) = dirs::data_local_dir() {
        dirs.push(d.join("NoteSys").join("fonts"));
        dirs.push(d.join("FolioNotes").join("fonts"));
    }
    dirs
}


/// Family used for semibold UI text (SF Pro Text Semibold) and display titles (SF Pro Display
/// Semibold). Both use the bundled NoteSys Sans family by default.
pub fn semibold_family() -> egui::FontFamily {
    egui::FontFamily::Name("sf-semibold".into())
}
pub fn display_family() -> egui::FontFamily {
    egui::FontFamily::Name("sf-display".into())
}

static WIDE_GLYPHS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// True when `s` contains characters the Latin UI fonts cannot draw (CJK, Arabic, Hebrew, Thai...).
pub fn needs_wide_glyphs(s: &str) -> bool {
    s.chars().any(|c| {
        let u = c as u32;
        u > 0x024F && !(0x2000..=0x2BFF).contains(&u) && !(0x1F000..=0x1FAFF).contains(&u) && !(0xFE00..=0xFE0F).contains(&u)
    })
}

pub fn wide_glyphs_loaded() -> bool {
    WIDE_GLYPHS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Request CJK / Arabic / Hebrew fallback fonts (loaded from the OS only when a title needs them,
/// so everyone else keeps the small-memory path).
pub fn enable_wide_glyphs() {
    WIDE_GLYPHS.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn wide_fallback_files() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    let win = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    for f in [
        "segoeui.ttf",
        "tahoma.ttf",
        "Nirmala.ttc",
        "NirmalaUI.ttf",
        "leelawui.ttf",
        "ebrima.ttf",
        "YuGothM.ttc",
        "msyh.ttc",
        "msjh.ttc",
        "malgun.ttf",
        "simsun.ttc",
    ] {
        v.push(std::path::PathBuf::from(&win).join("Fonts").join(f));
    }
    for f in [
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansArabic-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansHebrew-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansBengali-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansTamil-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansTelugu-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansGujarati-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansGurmukhi-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSansEthiopic-Regular.ttf",
        "/System/Library/Fonts/PingFang.ttc",
    ] {
        v.push(std::path::PathBuf::from(f));
    }
    v
}

/// Base font set shared by the app theme and the text editor's font book:
/// SF Pro Text for UI (if present), NoteSys Sans as the bundled fallback.
/// Fonts the user picked (the app font and the families used by text boxes), by name.
static USER_FONTS: std::sync::Mutex<Vec<(String, std::sync::Arc<Vec<u8>>)>> = std::sync::Mutex::new(Vec::new());
static UI_FONT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// The egui family that draws `family` (a name from [`super::sysfonts`]), when it is loaded.
pub fn user_family(family: &str) -> egui::FontFamily {
    egui::FontFamily::Name(format!("user:{family}").into())
}

pub fn user_font_loaded(family: &str) -> bool {
    USER_FONTS.lock().map(|l| l.iter().any(|(n, _)| n == family)).unwrap_or(false)
}

/// Read a system font's file into the font set. Returns true when it was newly added, which means
/// the caller must hand egui a fresh [`base_font_definitions`].
pub fn load_user_font(family: &str) -> bool {
    if user_font_loaded(family) {
        return false;
    }
    if FAILED_FONTS.lock().map(|l| l.iter().any(|f| f == family)).unwrap_or(false) {
        return false;
    }
    let fail = |f: &str| {
        // The scan may not have finished yet: only give up once it has produced a list.
        if !super::sysfonts::list().is_empty()
            && let Ok(mut l) = FAILED_FONTS.lock()
            && !l.iter().any(|existing| existing == f)
        {
            l.push(f.to_string());
        }
        false
    };
    let Some(path) = super::sysfonts::path_of(family) else { return fail(family) };
    let Ok(bytes) = std::fs::read(path) else { return fail(family) };
    if let Ok(mut l) = USER_FONTS.lock() {
        l.push((family.to_string(), std::sync::Arc::new(bytes)));
        return true;
    }
    false
}

/// Choose the font the whole interface is drawn in (`None` is NoteSys Sans).
pub fn set_ui_font(family: Option<String>) {
    if let Ok(mut f) = UI_FONT.lock() {
        *f = family;
    }
}

static PENDING_FONTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static FAILED_FONTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Ask for a family to be loaded before the next frame (text boxes call this while drawing).
pub fn request_user_font(family: &str) {
    if FAILED_FONTS.lock().map(|f| f.iter().any(|x| x == family)).unwrap_or(false) {
        return;
    }
    if let Ok(mut p) = PENDING_FONTS.lock()
        && !p.iter().any(|f| f == family) {
            p.push(family.to_string());
        }
}

/// Load every requested font. True when egui needs a fresh font set.
pub fn take_pending_fonts() -> bool {
    let wanted: Vec<String> = PENDING_FONTS.lock().map(|mut p| std::mem::take(&mut *p)).unwrap_or_default();
    wanted.iter().fold(false, |any, f| load_user_font(f) | any)
}

pub fn ui_font() -> Option<String> {
    UI_FONT.lock().ok().and_then(|f| f.clone())
}

pub fn base_font_definitions() -> egui::FontDefinitions {
    use std::sync::Arc;
    use egui::{FontData, FontFamily};
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert("NoteSysSans".into(), Arc::new(FontData::from_static(NOTESYS_SANS_TTF)));
    defs.font_data.insert("NoteSysSansSemi".into(), Arc::new(FontData::from_static(NOTESYS_SANS_SEMI_TTF)));
    let defaults: Vec<String> = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    // One typeface for the whole app: NoteSys Sans, then egui's defaults for any missing glyph.
    for (family, primary) in [
        (FontFamily::Proportional, "NoteSysSans"),
        (semibold_family(), "NoteSysSansSemi"),
        (display_family(), "NoteSysSansSemi"),
    ] {
        let mut list: Vec<String> = vec![primary.into()];
        list.extend(defaults.iter().cloned());
        defs.families.insert(family, list);
    }
    if wide_glyphs_loaded() {
        let mut names = Vec::new();
        for (i, path) in wide_fallback_files().into_iter().enumerate() {
            if let Ok(bytes) = std::fs::read(&path) {
                let n = format!("Wide{i}");
                defs.font_data.insert(n.clone(), Arc::new(FontData::from_owned(bytes)));
                names.push(n);
            }
        }
        for fam in [FontFamily::Proportional, semibold_family(), display_family()] {
            if let Some(list) = defs.families.get_mut(&fam) {
                list.extend(names.iter().cloned());
            }
        }
    }
    // Fonts the user picked: each one is its own family (falling back to the app font), and the
    // chosen interface font goes first in every interface family.
    if let Ok(list) = USER_FONTS.lock() {
        for (name, bytes) in list.iter() {
            let key = format!("user:{name}");
            defs.font_data.insert(key.clone(), Arc::new(FontData::from_owned(bytes.as_ref().clone())));
            let mut fallback: Vec<String> = vec![key.clone(), "NoteSysSans".into()];
            fallback.extend(defaults.iter().cloned());
            defs.families.insert(FontFamily::Name(key.clone().into()), fallback);
        }
        if let Some(ui) = ui_font() {
            let key = format!("user:{ui}");
            if list.iter().any(|(n, _)| *n == ui) {
                for fam in [FontFamily::Proportional, semibold_family(), display_family()] {
                    if let Some(l) = defs.families.get_mut(&fam) {
                        l.insert(0, key.clone());
                    }
                }
            }
        }
    }
    defs.font_data.insert("JBMono".into(), Arc::new(FontData::from_static(MONO_TTF)));
    defs.families.insert(mono_family(), vec!["JBMono".into(), "NoteSysSans".into()]);
    defs
}

/// Optical tracking: big text tightens, small text opens up (Apple's size-specific tracking).
pub fn tracking_for(size: f32) -> f32 {
    match size {
        s if s >= 34.0 => -0.022 * s,
        s if s >= 24.0 => -0.016 * s,
        s if s >= 18.0 => -0.010 * s,
        s if s >= 14.0 => 0.0,
        s if s >= 12.0 => 0.006 * s,
        s => 0.012 * s,
    }
}

/// All-caps letter spacing (5% to 12% of font size) for labels, kickers, and ticket metadata.
pub fn caps_tracking_for(size: f32, ratio: f32) -> f32 {
    use notesys_design_system::tokens::typography::{TRACKING_CAPS_MAX, TRACKING_CAPS_MIN};
    size * ratio.clamp(TRACKING_CAPS_MIN, TRACKING_CAPS_MAX)
}

/// Top-edge specular catchlight disabled: clean uniform 1px hairline borders only.
#[inline]
pub fn top_highlight(_painter: &egui::Painter, _rect: egui::Rect, _radius: f32, _alpha: u8) {}

/// JetBrains Mono (SIL OFL, assets/fonts/LICENSE-JetBrainsMono-OFL.txt): raw, typewriter-like
/// metadata labels next to the SF Pro display type.
pub const MONO_TTF: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");
pub fn mono_family() -> egui::FontFamily {
    egui::FontFamily::Name("jb-mono".into())
}

#[cfg(test)]
mod font_tests {
    use super::*;

    #[test]
    fn notesys_sans_loads_and_is_the_one_ui_typeface() {
        let ctx = egui::Context::default();
        ctx.set_fonts(base_font_definitions());
        let mut widths = Vec::new();
        let _ = ctx.run(Default::default(), |ctx| {
            for fam in [egui::FontFamily::Proportional, semibold_family(), display_family()] {
                let g = ctx.fonts(|f| f.layout_no_wrap("Notes a l 0 \u{201c}hi\u{201d}".into(), egui::FontId::new(20.0, fam), Color32::WHITE));
                widths.push(g.size().x);
            }
        });
        assert!(widths.iter().all(|w| *w > 40.0), "{widths:?}");
        // SemiBold is a different cut, so the same text is wider than Regular.
        assert!(widths[1] > widths[0], "{widths:?}");
        // The families put NoteSys Sans first.
        let defs = base_font_definitions();
        assert_eq!(defs.families[&egui::FontFamily::Proportional][0], "NoteSysSans");
        assert_eq!(defs.families[&semibold_family()][0], "NoteSysSansSemi");
        assert!(defs.font_data.contains_key("NoteSysSans"));
    }

    #[test]
    fn the_embedded_fonts_carry_the_notesys_name_and_the_licence_ships_with_them() {
        for bytes in [NOTESYS_SANS_TTF, NOTESYS_SANS_SEMI_TTF] {
            assert!(bytes.len() > 100_000);
            // The family name is stored as UTF-16BE in the name table.
            let needle: Vec<u8> = "NoteSys Sans".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
            assert!(bytes.windows(needle.len()).any(|w| w == needle.as_slice()), "renamed");
        }
        let lic = include_str!("../../assets/fonts/LICENSE-NoteSysSans-OFL.txt");
        assert!(lic.contains("SIL OPEN FONT LICENSE") && lic.contains("Inter Project Authors"));
    }
}

#[cfg(test)]
mod accent_tests {
    use super::*;

    #[test]
    fn windows_colour_words_decode_to_rgb() {
        assert_eq!(abgr_to_rgb(0xFF_C5_7D_16), [0x16, 0x7D, 0xC5]);
        assert_eq!(abgr_to_rgb(0), [0, 0, 0]);
    }

    #[test]
    fn saturate_keeps_hue_and_brightness_and_leaves_greys_alone() {
        let c = Color32::from_rgb(100, 140, 200);
        let up = saturate(c, 1.5);
        assert_eq!(up.b(), 200, "brightest channel unchanged");
        assert!(up.r() < c.r(), "least channel drops as saturation rises");
        assert!(up.g() < c.g() && up.g() > up.r(), "hue order kept");
        assert_eq!(saturate(c, 1.0), c);
        let grey = Color32::from_rgb(120, 120, 120);
        assert_eq!(saturate(grey, 2.0), grey);
        let down = saturate(c, 0.5);
        assert!(down.r() > c.r());
    }

    #[test]
    fn light_toolbar_stays_neutral_and_dark_chrome_stays_dark() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _look = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::appearance::set(crate::appearance::Appearance::default());
        set_dark(false);
        set_accent_rgb([0, 122, 255]);
        let light = toolbar_bg();
        set_accent_rgb([200, 40, 40]);
        let red = toolbar_bg();
        assert_eq!(red, light, "default light white toolbar stays accent-independent");
        assert!(toolbar_is_light() && tab_bar_is_light());
        crate::appearance::update(|a| a.toolbar = crate::appearance::BarStyle::Navy);
        assert_eq!(toolbar_bg(), Color32::from_rgb(0x38, 0x61, 0xA5));
        set_dark(true);
        let dark = toolbar_bg();
        assert!(dark.r() < 60 && dark.g() < 60 && dark.b() < 60, "{dark:?}");
        assert!(bg_library_main().r() < bg_library_sidebar().r());
        assert!(bg_library_sidebar().r() < card_fill().r());
        set_dark(false);
        crate::appearance::set(crate::appearance::Appearance::default());
        set_accent_rgb([0, 122, 255]);
    }

    #[test]
    fn effective_surface_bg_filters_clashing_overrides() {
        let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_dark(false);
        assert_eq!(effective_surface_bg(Some([0, 0, 0])), None);
        assert_eq!(effective_surface_bg(Some([250, 250, 250])), Some([250, 250, 250]));
        set_dark(true);
        assert_eq!(effective_surface_bg(Some([255, 255, 255])), None);
        assert_eq!(effective_surface_bg(Some([10, 10, 14])), Some([10, 10, 14]));
        set_dark(false);
    }
}
