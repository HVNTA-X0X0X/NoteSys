//! The startup splash: the emblem, the name and how much work is in this build. Shown over the
//! first moments of the app, then it fades.

use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Vec2};

use super::state::NoteSysApp;
use super::theme::semibold_family;

/// How the app opens, FL Studio style, with no window resizing at all: the window is created
/// maximised, borderless and transparent, so the desktop shows through everywhere. The icon appears
/// on a rounded card in the middle of the screen, holds for a moment, then that card itself grows
/// (drawn inside the window, one frame at a time) until it fills the screen while the icon travels
/// to its place in the home screen. The home screen is only drawn once the card covers everything,
/// then the card fades off it. The operating system never sees a resize, so nothing can flicker.
const HOLD: f32 = 1.0;
const MORPH: f32 = 0.9;
const TAIL: f32 = 0.5;
/// Seconds from the first frame until the app is fully shown.
pub const DURATION: f32 = HOLD + MORPH + TAIL;
/// Side of the card at rest, in points.
pub const CARD: f32 = 440.0;

/// Whether the window-morph splash is used. Screenshot and developer runs skip it.
pub fn enabled() -> bool {
    // A recorded demo shows the splash only in the splash story.
    if let Some(story) = crate::demo::story_name() {
        return story == "splash";
    }
    std::env::var_os("NOTESYS_NOSPLASH").is_none() && std::env::var_os("NOTESYS_DEV").is_none() && crate::appearance::get().splash.style != crate::appearance::SplashStyle::None
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * u * (u * (u * 6.0 - 15.0) + 10.0)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_pos(a: Pos2, b: Pos2, t: f32) -> Pos2 {
    Pos2::new(lerp(a.x, b.x, t), lerp(a.y, b.y, t))
}

/// Morph progress 0..1 at time `t`.
fn progress(t: f32) -> f32 {
    let (hold, morph, _) = timing();
    ((t - hold) / morph).clamp(0.0, 1.0)
}

/// (hold, morph, tail) in seconds from the user's timing preset (Appearance > Splash screen).
pub fn timing() -> (f32, f32, f32) {
    crate::appearance::get().splash.timing.seconds()
}

/// Seconds from the first frame until the app is fully shown, for the chosen timing.
pub fn duration() -> f32 {
    let (h, m, t) = timing();
    h + m + t
}

/// The card's rectangle at time `t` inside `screen`: the small centred card growing to the whole screen.
pub fn card_rect(screen: Rect, t: f32) -> Rect {
    let e = if crate::appearance::get().splash.style == crate::appearance::SplashStyle::Fade { 0.0 } else { smooth(progress(t)) };
    let small = Rect::from_center_size(screen.center(), Vec2::splat(CARD.min(screen.width().min(screen.height()) * 0.8)));
    Rect::from_min_max(lerp_pos(small.min, screen.min, e), lerp_pos(small.max, screen.max, e))
}

/// While the card does not yet cover the screen, the home screen stays undrawn: it would show
/// around the card.
pub fn hides_app(t: f32) -> bool {
    use crate::appearance::SplashStyle;
    let (hold, morph, _) = timing();
    // A fading card leaves the home screen visible around it as soon as the hold is over.
    enabled() && t < if crate::appearance::get().splash.style == SplashStyle::Fade { hold } else { hold + morph }
}

/// Whether the splash is still on screen (the window background stays transparent meanwhile).
pub fn active(t: f32) -> bool {
    enabled() && t < duration()
}

/// Exact emblem rectangle at time `t`, interpolating from the splash center to `target`
/// (the titlebar emblem rect) with zero offset error when `u == 1.0`.
pub fn emblem_rect(screen: Rect, target: Rect, icon_to_title_bar: bool, appear: f32, e: f32) -> Rect {
    let centre = Pos2::new(screen.center().x, screen.center().y - 40.0);
    let home = if icon_to_title_bar { target.center() } else { centre };
    let target_size = if icon_to_title_bar { target.width() } else { 150.0 };
    let pos = lerp_pos(centre, home, e);
    let size = lerp(150.0 * (0.8 + 0.2 * appear), target_size, e);
    Rect::from_center_size(pos, Vec2::splat(size))
}

/// Opacity of the splash title, tagline, version, and loading bar: always fades out in sync
/// with the splash background (`fade`) so nothing pops or lingers after the card fades.
pub fn text_alpha(fade_style: bool, appear: f32, u: f32, fade: f32) -> f32 {
    if fade_style {
        (appear * fade).clamp(0.0, 1.0)
    } else {
        (appear * (1.0 - smooth((u * 1.15).clamp(0.0, 1.0))) * fade).clamp(0.0, 1.0)
    }
}

pub fn show(ctx: &egui::Context, app: &NoteSysApp) {
    let t = app.started.elapsed().as_secs_f32();
    if !active(t) {
        return;
    }
    ctx.request_repaint();
    let look = crate::appearance::get().splash;
    let (hold, morph, tail) = timing();
    let fade_style = look.style == crate::appearance::SplashStyle::Fade;
    let reduced = super::motion::reduced(ctx) || crate::appearance::motion_level() != crate::appearance::MotionLevel::Full;
    // Reduced motion: no growing card; a plain full-screen fade.
    let u = if fade_style { 0.0 } else { progress(t) };
    let e = smooth(u);
    let appear = (t / 0.4).clamp(0.0, 1.0);
    let appear = 1.0 - (1.0 - appear).powi(3);
    // The card is solid until the home screen is drawn, then fades away over TAIL.
    let solid_until = if fade_style { hold } else { hold + morph };
    let fade_len = if fade_style { morph + tail } else { tail };
    let fade = if t < solid_until { 1.0 } else { 1.0 - smooth((t - solid_until) / fade_len) };
    let screen = ctx.screen_rect();
    let card = if reduced && !fade_style { screen } else { card_rect(screen, t) };
    let radius = if reduced && !fade_style { 0.0 } else { lerp(look.corner, 0.0, smooth(u * 1.25)) };
    let scale_in = if reduced { 1.0 } else { lerp(0.9, 1.0, appear) };
    let card = if t < hold { Rect::from_center_size(card.center(), card.size() * scale_in) } else { card };
    let card_alpha = if reduced { 1.0 } else { appear } * fade;
    let titlebar_target = ctx
        .data(|d| d.get_temp::<Rect>(egui::Id::new("titlebar_emblem_rect")))
        .unwrap_or_else(|| super::chrome::library_emblem_rect(screen));
    egui::Area::new(egui::Id::new("splash")).order(egui::Order::Tooltip).fixed_pos(screen.min).show(ctx, |ui| {
        ui.set_clip_rect(screen);
        let (_rect, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        let pal = palette();
        let a = (card_alpha.clamp(0.0, 1.0) * 255.0) as u8;
        // A soft shadow while the card floats over the desktop; gone as it reaches the edges.
        let lift = 1.0 - e;
        if lift > 0.01 {
            ui.painter().add(egui::Shadow { offset: [0, 12], blur: 48, spread: 0, color: Color32::from_rgba_unmultiplied(pal.accent.r() / 3, pal.accent.g() / 3, pal.accent.b() / 3, (110.0 * lift * card_alpha) as u8) }.as_shape(card, radius));
        }
        // The card: a vertical gradient clipped to rounded corners (drawn as a mesh per row band).
        let top = with_alpha(pal.top, a);
        let bottom = with_alpha(pal.bottom, a);
        paint_gradient_card(ui.painter(), card, radius, top, bottom);
        // A hairline in the accent while the card floats; it goes as the card becomes the screen.
        if lift > 0.02 {
            ui.painter().rect_stroke(card, radius, egui::Stroke::new(1.5_f32, with_alpha(pal.accent, (120.0 * lift * card_alpha) as u8)), egui::StrokeKind::Inside);
        }

        // A soft pulse behind the icon while it waits.
        let c = card.center();
        let pulse = ((t * 2.2).sin() * 0.5 + 0.5) * (1.0 - e);
        if look.show_glow {
            ui.painter().circle_filled(Pos2::new(c.x, c.y - 40.0), 92.0 + 12.0 * pulse, with_alpha(pal.accent, (70.0 * appear * (1.0 - e).powi(3) * fade) as u8));
        }

        // The icon: centred on the card, then travelling to the exact pixel rect of the titlebar icon.
        let emblem = emblem_rect(screen, titlebar_target, look.icon_to_title_bar, appear, e);
        let icon_alpha = appear * if t < solid_until { 1.0 } else { fade };
        ui.scope(|ui| {
            ui.set_opacity(icon_alpha.clamp(0.0, 1.0));
            crate::brand::paint_emblem(ui.painter(), emblem);
        });

        // Name, tagline, version, and progress bar: always fade out smoothly with the background.
        let text_a = text_alpha(fade_style, appear, u, fade);
        if text_a > 0.01 {
            let sc = screen.center();
            let ivory = with_alpha(pal.title, (255.0 * text_a) as u8);
            let dim = with_alpha(pal.dim, (255.0 * text_a) as u8);
            let max_w = card.width().min(CARD) - 40.0;
            if !look.title.is_empty() {
                ui.painter().text(Pos2::new(sc.x, sc.y + 62.0), Align2::CENTER_CENTER, fit(&look.title, 38.0, max_w), FontId::new(38.0, semibold_family()), ivory);
            }
            if !look.tagline.is_empty() {
                let full_tag = fit(&look.tagline, 14.0, max_w);
                let vis_tag = if super::motion::reduced(ctx) || u >= 0.72 {
                    full_tag.as_str()
                } else {
                    super::motion::typewriter_str(&full_tag, (u / 0.72_f32).clamp(0.0_f32, 1.0_f32))
                };
                ui.painter().text(Pos2::new(sc.x, sc.y + 96.0_f32), Align2::CENTER_CENTER, vis_tag, FontId::proportional(14.0), dim);
            }
            if look.show_progress {
                let bar = Rect::from_center_size(Pos2::new(sc.x, sc.y + 132.0), Vec2::new(150.0, 3.0));
                ui.painter().rect_filled(bar, 2, with_alpha(pal.track, (60.0 * text_a) as u8));
                let p = (t / hold).clamp(0.0, 1.0);
                ui.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * p, bar.height())), 2, with_alpha(pal.accent, (255.0 * text_a) as u8));
            }
            if look.show_version {
                ui.painter().text(Pos2::new(sc.x, card.bottom() - 18.0), Align2::CENTER_CENTER, crate::brand::APP_VERSION, FontId::proportional(11.5), dim);
            }
        }
    });
}

/// Colours of the splash for the current theme: it follows light / dark mode and the accent colour
/// chosen in Settings, so the card melts into the home screen that appears behind it.
struct Palette {
    top: Color32,
    bottom: Color32,
    title: Color32,
    dim: Color32,
    track: Color32,
    accent: Color32,
}

fn tint(base: (u8, u8, u8), accent: Color32, t: f32) -> Color32 {
    let m = |b: u8, a: u8| (b as f32 * (1.0 - t) + a as f32 * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(base.0, accent.r()), m(base.1, accent.g()), m(base.2, accent.b()))
}

fn palette() -> Palette {
    let look = crate::appearance::get().splash;
    let app_accent = super::theme::accent_color();
    let accent = look.accent.map(|c| Color32::from_rgb(c[0], c[1], c[2])).unwrap_or(app_accent);
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let top = rgb(look.background);
    // By default only a whisper of the accent warms the foot of an AMOLED card; a chosen foot colour wins.
    let bottom = match look.background_foot {
        Some(f) => rgb(f),
        None if look.background == [0, 0, 0] => tint((0, 0, 0), accent, 0.12),
        None => top,
    };
    let lum = |c: Color32| c.r() as u32 * 3 + c.g() as u32 * 6 + c.b() as u32;
    let light_card = lum(top) > 1400;
    Palette {
        top,
        bottom,
        title: rgb(look.title_color),
        dim: if light_card { Color32::from_rgb(110, 114, 126) } else { Color32::from_rgb(140, 146, 166) },
        track: if light_card { Color32::BLACK } else { Color32::WHITE },
        accent,
    }
}

/// `text` cut with an ellipsis so it fits `max_w` at `size` (a long tagline must not spill off the card).
fn fit(text: &str, size: f32, max_w: f32) -> String {
    let per_char = size * 0.52;
    let max_chars = ((max_w / per_char).floor() as usize).max(4);
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut t: String = text.chars().take(max_chars - 1).collect();
        t.push('\u{2026}');
        t
    }
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// A rounded rectangle filled with a top-to-bottom gradient.
fn paint_gradient_card(p: &egui::Painter, r: Rect, radius: f32, top: Color32, bottom: Color32) {
    let radius = radius.min(r.width() / 2.0).min(r.height() / 2.0).max(0.0);
    let mix = |y: f32| {
        let k = ((y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k) as u8;
        Color32::from_rgba_unmultiplied(m(top.r(), bottom.r()), m(top.g(), bottom.g()), m(top.b(), bottom.b()), m(top.a(), bottom.a()))
    };
    // Outline of the rounded rectangle, then a triangle fan from the centre with per-vertex colour.
    let mut pts: Vec<Pos2> = Vec::new();
    let steps = if radius < 0.5 { 1 } else { 12 };
    let corners = [
        (Pos2::new(r.right() - radius, r.top() + radius), -std::f32::consts::FRAC_PI_2),
        (Pos2::new(r.right() - radius, r.bottom() - radius), 0.0),
        (Pos2::new(r.left() + radius, r.bottom() - radius), std::f32::consts::FRAC_PI_2),
        (Pos2::new(r.left() + radius, r.top() + radius), std::f32::consts::PI),
    ];
    for (c, a0) in corners {
        for i in 0..=steps {
            let a = a0 + std::f32::consts::FRAC_PI_2 * i as f32 / steps as f32;
            pts.push(Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin()));
        }
    }
    let mut mesh = egui::epaint::Mesh::default();
    let centre = r.center();
    mesh.vertices.push(egui::epaint::Vertex { pos: centre, uv: Pos2::ZERO, color: mix(centre.y) });
    for q in &pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *q, uv: Pos2::ZERO, color: mix(q.y) });
    }
    let n = pts.len() as u32;
    for i in 0..n {
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % n]);
    }
    p.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_grows_from_a_small_centred_square_to_the_whole_screen_without_jumps() {
        let _look = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::appearance::set(crate::appearance::Appearance::default());
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1032.0));
        let start = card_rect(screen, 0.0);
        assert_eq!(start.center(), screen.center());
        assert!((start.width() - CARD).abs() < 0.01 && (start.height() - CARD).abs() < 0.01);
        assert_eq!(card_rect(screen, HOLD), start, "it holds still until the morph begins");
        assert_eq!(card_rect(screen, HOLD + MORPH), screen, "and ends exactly on the screen");
        // Never shrinks, never overshoots, and no step between frames (60 fps) is more than a few percent.
        let mut prev = start;
        let mut t = 0.0;
        while t < DURATION {
            let r = card_rect(screen, t);
            assert!(r.width() >= prev.width() - 0.01 && r.width() <= screen.width() + 0.01);
            assert!(screen.expand(0.01).contains_rect(r));
            assert!(r.width() - prev.width() < screen.width() * 0.05, "jump at {t}: {} -> {}", prev.width(), r.width());
            prev = r;
            t += 1.0 / 60.0;
        }
    }

    #[test]
    fn the_curve_is_gentle_at_both_ends() {
        assert_eq!(smooth(0.0), 0.0);
        assert_eq!(smooth(1.0), 1.0);
        assert!(smooth(0.05) < 0.002, "starts from rest");
        assert!(smooth(0.95) > 0.998, "arrives at rest");
        let mut last = 0.0;
        for i in 0..=100 {
            let v = smooth(i as f32 / 100.0);
            assert!(v >= last);
            last = v;
        }
    }

    #[test]
    fn the_home_screen_is_hidden_exactly_while_the_card_is_not_full_screen() {
        let _look = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::appearance::set(crate::appearance::Appearance::default());
        if !enabled() {
            return; // run with NOTESYS_NOSPLASH/NOTESYS_DEV set: nothing to check
        }
        assert!(hides_app(0.0) && hides_app(HOLD + MORPH - 0.01));
        assert!(!hides_app(HOLD + MORPH + 0.01));
        assert!(active(DURATION - 0.01) && !active(DURATION + 0.01));
    }

    #[test]
    fn the_default_card_is_amoled_black_and_wears_the_accent() {
        let _lock = super::super::theme::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _look = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::appearance::set(crate::appearance::Appearance::default());
        let p = palette();
        assert_eq!(p.top, Color32::BLACK);
        assert!(p.bottom.r() < 60 && p.bottom.g() < 60 && p.bottom.b() < 60, "{:?}", p.bottom);
        assert_eq!(p.accent, super::super::theme::accent_color());
        assert!(p.title.r() > 200, "light title on black");
        assert_eq!(with_alpha(Color32::from_rgb(1, 2, 3), 9).a(), 9);
    }

    #[test]
    fn a_custom_look_changes_colours_text_timing_and_style() {
        let _look = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut splash = crate::appearance::SplashLook::preset("Paper").unwrap();
        splash.accent = Some([255, 95, 0]);
        splash.timing = crate::appearance::SplashTiming::Snappy;
        let a = crate::appearance::Appearance {
            splash,
            ..crate::appearance::Appearance::default()
        };
        crate::appearance::set(a);
        let p = palette();
        assert!(p.top.r() > 240 && p.track == Color32::BLACK, "a paper card is light and gets dark text colours");
        assert_eq!(p.accent, Color32::from_rgb(255, 95, 0));
        assert!(duration() < DURATION, "snappy is shorter than the default");
        let mut a = crate::appearance::get();
        a.splash.style = crate::appearance::SplashStyle::Fade;
        crate::appearance::set(a.clone());
        assert!(hides_app(0.1) && !hides_app(a.splash.timing.seconds().0 + 0.05), "a fade shows the app once the hold is over");
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1600.0, 900.0));
        assert_eq!(card_rect(screen, 0.0), card_rect(screen, 2.0), "a fading card does not grow");
        a.splash.style = crate::appearance::SplashStyle::None;
        crate::appearance::set(a);
        assert!(!enabled() || crate::demo::story_name().is_some(), "style None switches the splash off");
        crate::appearance::set(crate::appearance::Appearance::default());
    }

    #[test]
    fn a_long_tagline_is_cut_to_fit() {
        let long = "x".repeat(200);
        let cut = fit(&long, 14.0, 300.0);
        assert!(cut.chars().count() < 60 && cut.ends_with('\u{2026}'));
        assert_eq!(fit("short", 14.0, 300.0), "short");
    }

    #[test]
    fn splash_emblem_lands_on_exact_titlebar_icon_rect() {
        let screen = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1920.0, 1080.0));
        let target = super::super::chrome::library_emblem_rect(screen);
        let landed = emblem_rect(screen, target, true, 1.0, 1.0);
        assert!((landed.center().x - target.center().x).abs() < 1e-4, "x mismatch: {:?} vs {:?}", landed, target);
        assert!((landed.center().y - target.center().y).abs() < 1e-4, "y mismatch: {:?} vs {:?}", landed, target);
        assert!((landed.width() - target.width()).abs() < 1e-4 && (landed.height() - target.height()).abs() < 1e-4);
    }

    #[test]
    fn splash_text_and_progress_fade_with_background() {
        assert!((text_alpha(true, 1.0, 0.0, 1.0) - 1.0).abs() < 1e-4);
        assert!((text_alpha(true, 1.0, 0.0, 0.4) - 0.4).abs() < 1e-4);
        assert_eq!(text_alpha(true, 1.0, 0.0, 0.0), 0.0);
        assert!(text_alpha(false, 1.0, 0.5, 1.0) < text_alpha(false, 1.0, 0.2, 1.0));
        assert_eq!(text_alpha(false, 1.0, 0.2, 0.0), 0.0);
    }
}
