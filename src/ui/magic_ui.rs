//! Magic UI (`magicui.design`) + Kokonut UI 3D Flick Card native Rust/`egui` components.
//!
//! - `paint_progressive_blur`: Multi-band cubic-eased edge blur/fade for scroll viewports
//! - `animated_theme_toggler`: NoteSys `sun` <-> `moon` morph toggle with circular view-transition ripple
//! - `blur_fade`: Staggered ease-out reveal with opacity, upward drift & soft frosted halo (0% idle CPU)
//! - `shimmer_button`: Capsule primary CTA with hover/press diagonal specular shimmer sweep (0% idle CPU)
//! - `flick_card`: 3D perspective Y-axis flip card with edge thickness bevel, diagonal glass sheen & FSRS/ticket layout

use std::f32::consts::PI;

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
    pos2, vec2,
};
use notesys_design_system::kokonut::Spring1D;
use notesys_design_system::kokonut_extra::CardFlipState;
use notesys_design_system::motion::MotionPreference;

use super::icons::{IconKind, paint_icon};
use super::theme::{
    accent_color, design_palette, mono_family, semibold_family, text_muted, text_primary,
    text_secondary, token_color,
};
use crate::perf::{RepaintTier, request_repaint_tier};

#[inline]
fn motion_pref(ui: &Ui) -> MotionPreference {
    if super::motion::reduced(ui.ctx()) {
        MotionPreference::Reduced
    } else {
        MotionPreference::Full
    }
}

#[inline]
fn frame_dt(ui: &Ui) -> f32 {
    ui.input(|i| i.stable_dt).clamp(0.001, 0.033)
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let r = 1.0 - t.clamp(0.0, 1.0);
    1.0 - r * r * r
}

#[inline]
fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

// ================================================================================================
// 1. Progressive Blur (`magicui.design/docs/components/progressive-blur`)
// ================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurEdge {
    Top,
    Bottom,
    Left,
    Right,
}

/// Paint a 6-band cubic-eased progressive blur/fade scrim along one edge of a scroll container.
pub fn paint_progressive_blur(
    painter: &egui::Painter,
    viewport: Rect,
    edge: BlurEdge,
    surface_bg: Color32,
    depth: f32,
) {
    if depth <= 1.0 || !viewport.is_positive() {
        return;
    }
    const BANDS: usize = 6;
    for i in 0..BANDS {
        let t0 = i as f32 / BANDS as f32;
        let t1 = (i + 1) as f32 / BANDS as f32;
        // Strongest opacity at the outer edge (t=0), fading smoothly to 0 at t=1.
        let mid = (t0 + t1) * 0.5;
        let strength = (1.0 - mid).powi(2) * 0.92;
        let col = surface_bg.gamma_multiply(strength);
        let d0 = t0 * depth;
        let d1 = t1 * depth;
        let band_rect = match edge {
            BlurEdge::Top => Rect::from_min_max(
                pos2(viewport.left(), viewport.top() + d0),
                pos2(viewport.right(), (viewport.top() + d1).min(viewport.bottom())),
            ),
            BlurEdge::Bottom => Rect::from_min_max(
                pos2(viewport.left(), (viewport.bottom() - d1).max(viewport.top())),
                pos2(viewport.right(), viewport.bottom() - d0),
            ),
            BlurEdge::Left => Rect::from_min_max(
                pos2(viewport.left() + d0, viewport.top()),
                pos2((viewport.left() + d1).min(viewport.right()), viewport.bottom()),
            ),
            BlurEdge::Right => Rect::from_min_max(
                pos2((viewport.right() - d1).max(viewport.left()), viewport.top()),
                pos2(viewport.right() - d0, viewport.bottom()),
            ),
        };
        if band_rect.is_positive() {
            painter.rect_filled(band_rect, CornerRadius::ZERO, col);
        }
    }
}

// ================================================================================================
// 2. Animated Theme Toggler (`magicui.design/docs/components/animated-theme-toggler`)
// ================================================================================================

#[derive(Clone, Copy)]
struct ThemeTogglerState {
    press_scale: Spring1D,
}

impl Default for ThemeTogglerState {
    fn default() -> Self {
        Self {
            press_scale: Spring1D::new(1.0, 520.0, 34.0),
        }
    }
}

/// Magic UI Animated Theme Toggler backed by NoteSys `morph_icons` (`sun` <-> `moon`),
/// tactile press spring, and full-window circular view-transition ripple (0% idle CPU).
pub fn animated_theme_toggler(
    ui: &mut Ui,
    id: Id,
    is_dark_now: bool,
    show_label: bool,
) -> bool {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let reduced = matches!(pref, MotionPreference::Reduced);

    let size = if show_label { vec2(84.0, 28.0) } else { vec2(28.0, 28.0) };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, is_dark_now, "Toggle theme")
    });

    let mut st = ui
        .ctx()
        .data_mut(|d| d.get_temp::<ThemeTogglerState>(id).unwrap_or_default());
    st.press_scale.target = if resp.is_pointer_button_down_on() { 0.94 } else { 1.0 };
    let mut animating = st.press_scale.step(dt, pref);

    let toggled = resp.clicked();
    if toggled && !reduced {
        trigger_theme_reveal(ui.ctx(), rect.center(), !is_dark_now);
        animating = true;
    }

    let pal = design_palette();
    let bg = if resp.is_pointer_button_down_on() {
        token_color(pal.surface_secondary)
    } else if resp.hovered() {
        token_color(pal.surface_secondary).gamma_multiply(0.92)
    } else {
        token_color(pal.surface_elevated)
    };
    let draw_rect = Rect::from_center_size(
        rect.center(),
        rect.size() * st.press_scale.x.clamp(0.9, 1.04),
    );
    ui.painter().rect(
        draw_rect,
        CornerRadius::same(8),
        bg,
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    );

    // KokonutUI SwitchButton v2.0.0: 8 staggered sun rays (0..315 deg), disc scale 1.0 <-> 1.8,
    // and translating crescent moon bite (EASE_OUT / EASE_IN_OUT).
    let icon_center = if show_label {
        pos2(draw_rect.left() + 14.0, draw_rect.center().y)
    } else {
        draw_rect.center()
    };
    let morph_t = super::motion::tween(ui.ctx(), id.with("kokonut_sw_t"), is_dark_now as u8 as f32, 0.38, super::motion::EASE_OUT);
    let p = ui.painter();
    let fg = text_primary();
    let s = 16.0 / 24.0;
    // Central disc scales 4.75 -> 4.75 * 1.8 in dark mode
    let disc_r = 4.75 * s * (1.0 + 0.80 * morph_t);
    p.circle_filled(icon_center, disc_r, fg);
    // Crescent moon bite slides in from (+10, -10) -> (0, 0) in 24px space
    if morph_t > 0.04 {
        let bite_off = (1.0 - morph_t) * 10.0 * s;
        let bite_c = pos2(icon_center.x + 5.0 * s + bite_off, icon_center.y - 5.0 * s - bite_off);
        p.circle_filled(bite_c, 7.5 * s * morph_t, bg);
    }
    // 8 staggered rays retracting one after another (0..315 deg)
    let ray_vis = (1.0 - morph_t * 1.35).clamp(0.0, 1.0);
    if ray_vis > 0.02 {
        for idx in 0..8 {
            let deg = (idx as f32) * 45.0;
            let rad = deg.to_radians();
            let stagger = ((1.0 - morph_t) * 1.45 - (idx as f32) * 0.055).clamp(0.0, 1.0);
            let r0 = 7.5 * s;
            let r1 = (7.5 + 2.5 * stagger) * s;
            let a = pos2(icon_center.x + r0 * rad.cos(), icon_center.y + r0 * rad.sin());
            let b = pos2(icon_center.x + r1 * rad.cos(), icon_center.y + r1 * rad.sin());
            p.line_segment([a, b], Stroke::new(1.5_f32, fg.gamma_multiply(stagger)));
        }
    }

    if show_label {
        ui.painter().text(
            pos2(draw_rect.left() + 28.0, draw_rect.center().y),
            Align2::LEFT_CENTER,
            if is_dark_now { "Dark" } else { "Light" },
            FontId::proportional(12.0),
            text_primary(),
        );
    }

    ui.ctx().data_mut(|d| d.insert_temp(id, st));
    if animating {
        request_repaint_tier(RepaintTier::Continuous);
    }
    let _ = resp.on_hover_text(if is_dark_now {
        "Switch to light mode"
    } else {
        "Switch to dark mode"
    });
    toggled
}

#[derive(Clone, Copy)]
struct ThemeRevealState {
    active: bool,
    t: f32,
    origin: Pos2,
    max_r: f32,
    to_dark: bool,
}

fn theme_reveal_id() -> Id {
    Id::new("notesys_circular_theme_reveal")
}

/// Start a smooth circular expanding dark/light mode reveal radiating outward from `origin`.
pub fn trigger_theme_reveal(ctx: &egui::Context, origin: Pos2, to_dark: bool) {
    if super::motion::reduced(ctx) {
        return;
    }
    let screen = ctx.screen_rect();
    let max_r = (origin.x - screen.left())
        .max(screen.right() - origin.x)
        .hypot((origin.y - screen.top()).max(screen.bottom() - origin.y))
        .max(64.0);
    ctx.data_mut(|d| {
        d.insert_temp(
            theme_reveal_id(),
            ThemeRevealState {
                active: true,
                t: 0.0,
                origin,
                max_r,
                to_dark,
            },
        );
    });
    request_repaint_tier(RepaintTier::Continuous);
}

/// Paint the expanding circular dark/light mode reveal overlay at the top of the frame (0% idle CPU).
pub fn paint_theme_reveal_overlay(ctx: &egui::Context) {
    let Some(mut st) = ctx.data(|d| d.get_temp::<ThemeRevealState>(theme_reveal_id())) else {
        return;
    };
    if !st.active {
        return;
    }
    let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
    st.t = (st.t + dt / 0.50).min(1.0);
    let e = ease_in_out_cubic(st.t);
    let r = (st.max_r * e).max(2.0);
    let fade = (1.0 - st.t).powf(1.35);

    let overlay = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::new("notesys_theme_reveal_layer"),
    ));

    // Expanding circular wash of the chosen mode growing out from the theme button
    let wash_col = if st.to_dark {
        Color32::from_black_alpha((150.0 * fade).round().clamp(0.0, 255.0) as u8)
    } else {
        Color32::from_white_alpha((165.0 * fade).round().clamp(0.0, 255.0) as u8)
    };
    overlay.circle_filled(st.origin, r, wash_col);

    // Crisp luminous leading wave ring along the expanding circle perimeter
    let ring_col = if st.to_dark {
        accent_color().gamma_multiply(0.55 * fade)
    } else {
        Color32::from_white_alpha((210.0 * fade).round().clamp(0.0, 255.0) as u8)
    };
    overlay.circle_stroke(st.origin, r, Stroke::new(2.5_f32, ring_col));

    if st.t >= 1.0 {
        ctx.data_mut(|d| d.remove::<ThemeRevealState>(theme_reveal_id()));
    } else {
        ctx.data_mut(|d| d.insert_temp(theme_reveal_id(), st));
        request_repaint_tier(RepaintTier::Continuous);
    }
}

// ================================================================================================
// 3. Blur Fade (`magicui.design/docs/components/blur-fade`)
// ================================================================================================

/// Magic UI BlurFade entrance wrapper: staggered ease-out opacity + upward slide + soft halo.
/// Reaches 0% idle CPU as soon as the 280 ms entrance settles.
pub fn blur_fade<R>(
    ui: &mut Ui,
    id: Id,
    delay_secs: f32,
    y_offset: f32,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let reduced = matches!(motion_pref(ui), MotionPreference::Reduced);
    let now = ui.ctx().input(|i| i.time);
    let start_t = ui.ctx().data_mut(|d| {
        *d.get_temp_mut_or_insert_with(id, || now)
    });
    let elapsed = (now - start_t) as f32 - delay_secs.max(0.0);
    let raw_t = if reduced {
        1.0
    } else if elapsed <= 0.0 {
        request_repaint_tier(RepaintTier::Continuous);
        0.0
    } else if elapsed < 0.28 {
        request_repaint_tier(RepaintTier::Continuous);
        elapsed / 0.28
    } else {
        1.0
    };
    let e = ease_out_cubic(raw_t);
    let dy = (1.0 - e) * y_offset;
    let out = ui.scope(|ui| {
        ui.set_opacity(e.clamp(0.0, 1.0));
        if dy.abs() > 0.2 {
            ui.add_space(dy.max(0.0));
        }
        add_contents(ui)
    });
    if e < 0.98 && !reduced {
        let halo_alpha = (1.0 - e) * 0.14;
        let pal = design_palette();
        ui.painter().rect_filled(
            out.response.rect.expand(4.0 * (1.0 - e)),
            CornerRadius::same(12),
            token_color(pal.surface_primary).gamma_multiply(halo_alpha),
        );
    }
    out.inner
}

// ================================================================================================
// 4. Shimmer Button (`magicui.design/docs/components/shimmer-button`)
// ================================================================================================

#[derive(Clone, Copy, Default)]
struct ShimmerBtnState {
    beam_t: f32,
    was_hovered: bool,
}

/// Magic UI Shimmer Button: tactile capsule primary CTA with a diagonal specular beam sweep
/// triggered on hover/press (never spinning continuously while idle).
pub fn shimmer_button(
    ui: &mut Ui,
    id: Id,
    icon: Option<IconKind>,
    label: &str,
    height: f32,
) -> egui::Response {
    let dt = frame_dt(ui);
    let reduced = matches!(motion_pref(ui), MotionPreference::Reduced);
    let font_id = FontId::new(12.5, semibold_family());
    let text_galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, Color32::WHITE);
    let pad_x = 14.0_f32;
    let icon_w = if icon.is_some() { 18.0 } else { 0.0 };
    let w = (text_galley.size().x + pad_x * 2.0 + icon_w).max(height);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());

    let mut st = ui
        .ctx()
        .data_mut(|d| d.get_temp::<ShimmerBtnState>(id).unwrap_or_default());
    let hovered = resp.hovered();
    if hovered && !st.was_hovered && !reduced {
        st.beam_t = 0.0;
    }
    st.was_hovered = hovered;
    if !reduced && (st.beam_t < 1.0 && (hovered || st.beam_t > 0.0)) {
        st.beam_t = (st.beam_t + dt / 0.55).min(1.0);
        if st.beam_t < 1.0 {
            request_repaint_tier(RepaintTier::Continuous);
        }
    } else if reduced {
        st.beam_t = 1.0;
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, st));

    if ui.is_rect_visible(rect) {
        let press_scale = if resp.is_pointer_button_down_on() { 0.97 } else { 1.0 };
        let r = Rect::from_center_size(rect.center(), rect.size() * press_scale);
        let fill = if resp.is_pointer_button_down_on() {
            accent_color().gamma_multiply(0.92)
        } else if hovered {
            accent_color().lerp_to_gamma(Color32::WHITE, 0.08)
        } else {
            accent_color()
        };
        let corner = CornerRadius::same((height * 0.5).round().min(24.0) as u8);
        let p = ui.painter();
        p.rect_filled(r, corner, fill);
        p.rect_stroke(
            r,
            corner,
            Stroke::new(1.0_f32, Color32::WHITE.gamma_multiply(0.22)),
            egui::StrokeKind::Inside,
        );

        // Diagonal specular shimmer beam while hovering
        if st.beam_t > 0.0 && st.beam_t < 1.0 {
            let x_mid = r.left() - r.height() + (r.width() + r.height() * 2.0) * ease_out_cubic(st.beam_t);
            let bw = 22.0_f32;
            let skew = r.height() * 0.45;
            let poly = vec![
                pos2(x_mid - bw * 0.5, r.bottom()),
                pos2(x_mid + bw * 0.5, r.bottom()),
                pos2(x_mid + bw * 0.5 + skew, r.top()),
                pos2(x_mid - bw * 0.5 + skew, r.top()),
            ];
            let clipped = p.with_clip_rect(r);
            clipped.add(Shape::convex_polygon(
                poly,
                Color32::WHITE.gamma_multiply(0.24),
                Stroke::NONE,
            ));
        }

        let content_w = text_galley.size().x + icon_w;
        let mut cx = r.center().x - content_w * 0.5;
        if let Some(ic) = icon {
            paint_icon(
                p,
                Rect::from_center_size(pos2(cx + 6.0, r.center().y), Vec2::splat(13.0)),
                ic,
                Color32::WHITE,
            );
            cx += icon_w;
        }
        p.galley(
            pos2(cx, r.center().y - text_galley.size().y * 0.5),
            text_galley,
            Color32::WHITE,
        );
    }
    resp
}

// ================================================================================================
// 5. Kokonut UI 3D Flick Card (`flick_card`)
// ================================================================================================

pub struct FlickCardData<'a> {
    pub eyebrow: &'a str,
    pub badge: &'a str,
    pub category: &'a str,
    pub title: &'a str,
    pub meta_left_label: &'a str,
    pub meta_left_val: &'a str,
    pub meta_right_label: &'a str,
    pub meta_right_val: &'a str,
    pub footer_left_label: &'a str,
    pub footer_left_val: &'a str,
    pub footer_right: &'a str,
    pub back_header: &'a str,
    pub back_serial: &'a str,
    pub back_body: &'a str,
    pub back_stats: [(&'a str, &'a str); 4],
    pub back_footer: &'a str,
}

fn perspective_quad_points(rect: Rect, angle_rad: f32) -> [Pos2; 4] {
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();
    let half_w = (rect.width() * 0.5) * cos_a.abs().max(0.06);
    let half_h = rect.height() * 0.5;
    let tilt = 0.055 * sin_a;
    let left_scale = (1.0 - tilt).max(0.85);
    let right_scale = (1.0 + tilt).max(0.85);
    let cx = rect.center().x;
    let cy = rect.center().y;
    let tl = pos2(cx - half_w, cy - half_h * left_scale);
    let tr = pos2(cx + half_w, cy - half_h * right_scale);
    let br = pos2(cx + half_w, cy + half_h * right_scale);
    let bl = pos2(cx - half_w, cy + half_h * left_scale);
    [tl, tr, br, bl]
}

fn paint_dashed_hline(painter: &egui::Painter, x0: f32, x1: f32, y: f32, color: Color32) {
    let dash = 5.0_f32;
    let gap = 4.0_f32;
    let mut x = x0;
    while x < x1 {
        let nx = (x + dash).min(x1);
        painter.line_segment([pos2(x, y), pos2(nx, y)], Stroke::new(1.0_f32, color));
        x += dash + gap;
    }
}

/// Interactive 3D perspective Flick Card matching Kokonut UI's card-flip aesthetic:
/// click or horizontal flick/drag to flip with physical edge bevel and diagonal glass sheen.
pub fn flick_card(
    ui: &mut Ui,
    id: Id,
    flipped: &mut bool,
    data: &FlickCardData<'_>,
    width: f32,
    height: f32,
) -> bool {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<CardFlipState>(id).unwrap_or_default());
    if state.flipped != *flipped && state.angle.v.abs() < 0.02 {
        state.flipped = *flipped;
        state.angle.target = if *flipped { 1.0 } else { 0.0 };
    }

    let (outer, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
    let mut toggled = false;
    if resp.clicked() || (resp.drag_stopped() && resp.drag_delta().x.abs() > 14.0) {
        state.toggle();
        *flipped = state.flipped;
        toggled = true;
    }
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let progress = state.angle.x.clamp(0.0, 1.0);
    let theta = progress * PI;
    let cos_a = theta.cos();
    let sin_a = theta.sin().abs();
    let is_back = state.shows_back();
    let pal = design_palette();
    let surface_front = token_color(pal.surface_primary);
    let surface_back = token_color(pal.surface_secondary);
    let face_col = if is_back { surface_back } else { surface_front };
    let border_col = if is_back {
        accent_color().gamma_multiply(0.45)
    } else {
        token_color(pal.border_subtle)
    };

    let p = ui.painter();
    let [tl, tr, br, bl] = perspective_quad_points(outer, theta);

    // Subtle soft drop shadow beneath elevated 3D card
    let shadow_shift = vec2(0.0, 6.0);
    p.add(Shape::convex_polygon(
        vec![tl + shadow_shift, tr + shadow_shift, br + shadow_shift, bl + shadow_shift],
        Color32::BLACK.gamma_multiply(0.18 * cos_a.abs().max(0.25)),
        Stroke::NONE,
    ));

    // Physical 3D card edge thickness bevel visible during mid-flip
    let edge_px = 7.0 * sin_a;
    if edge_px > 0.6 {
        let edge_col = face_col.lerp_to_gamma(Color32::WHITE, 0.14);
        if cos_a >= 0.0 {
            let e_tl = pos2(tl.x - edge_px, tl.y);
            let e_bl = pos2(bl.x - edge_px, bl.y);
            p.add(Shape::convex_polygon(vec![e_tl, tl, bl, e_bl], edge_col, Stroke::NONE));
        } else {
            let e_tr = pos2(tr.x + edge_px, tr.y);
            let e_br = pos2(br.x + edge_px, br.y);
            p.add(Shape::convex_polygon(vec![tr, e_tr, e_br, br], edge_col, Stroke::NONE));
        }
    }

    // Face body (rounded when nearly flat, perspective quad while rotating)
    let card_rect = Rect::from_min_max(
        pos2(tl.x.min(bl.x), tl.y.min(tr.y)),
        pos2(tr.x.max(br.x), br.y.max(bl.y)),
    );
    if sin_a < 0.12 {
        p.rect(
            card_rect,
            CornerRadius::same(16),
            face_col,
            Stroke::new(1.0_f32, border_col),
            egui::StrokeKind::Inside,
        );
    } else {
        p.add(Shape::convex_polygon(
            vec![tl, tr, br, bl],
            face_col,
            Stroke::new(1.0_f32, border_col),
        ));
    }

    // Diagonal glass specular sheen sweeping during rotation or hover
    if sin_a > 0.08 {
        let sheen_x = card_rect.left() + card_rect.width() * (0.2 + 0.55 * progress);
        let sw = (card_rect.width() * 0.24).max(16.0);
        let sheen_poly = vec![
            pos2(sheen_x - sw * 0.5, card_rect.bottom()),
            pos2(sheen_x + sw * 0.5, card_rect.bottom()),
            pos2((sheen_x + sw * 0.85).min(card_rect.right()), card_rect.top()),
            pos2((sheen_x - sw * 0.15).max(card_rect.left()), card_rect.top()),
        ];
        p.with_clip_rect(card_rect).add(Shape::convex_polygon(
            sheen_poly,
            Color32::WHITE.gamma_multiply(0.08 * sin_a),
            Stroke::NONE,
        ));
    }

    // Card typography & interior content (fades cleanly near 90° edge-on)
    let content_alpha = ((cos_a.abs() - 0.18) / 0.82).clamp(0.0, 1.0);
    if content_alpha > 0.04 && card_rect.width() > 48.0 {
        let inner = card_rect.shrink2(vec2(20.0 * cos_a.abs().max(0.2), 18.0));
        let cp = p.with_clip_rect(card_rect.shrink(4.0));
        let fg_main = text_primary().gamma_multiply(content_alpha);
        let fg_sec = text_secondary().gamma_multiply(content_alpha);
        let fg_muted = text_muted().gamma_multiply(content_alpha);
        let acc = accent_color().gamma_multiply(content_alpha);

        if !is_back {
            // Front Face
            cp.text(
                pos2(inner.left(), inner.top() + 8.0),
                Align2::LEFT_CENTER,
                data.eyebrow,
                FontId::new(11.0, mono_family()),
                fg_muted,
            );
            let badge_rect = Rect::from_min_size(pos2(inner.right() - 44.0, inner.top()), vec2(44.0, 22.0));
            cp.rect_filled(badge_rect, CornerRadius::same(8), acc);
            cp.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                data.badge,
                FontId::new(11.0, semibold_family()),
                Color32::WHITE.gamma_multiply(content_alpha),
            );

            cp.text(
                pos2(inner.left(), inner.top() + 44.0),
                Align2::LEFT_CENTER,
                data.category,
                FontId::new(12.0, semibold_family()),
                acc,
            );
            let title_galley = cp.layout(
                data.title.to_owned(),
                FontId::new(20.0, semibold_family()),
                fg_main,
                inner.width().max(80.0),
            );
            cp.galley(pos2(inner.left(), inner.top() + 60.0), title_galley, fg_main);

            let meta_y = inner.bottom() - 96.0;
            let col2_x = inner.left() + inner.width() * 0.52;
            cp.text(pos2(inner.left(), meta_y), Align2::LEFT_CENTER, data.meta_left_label, FontId::proportional(11.0), fg_muted);
            cp.text(pos2(inner.left(), meta_y + 18.0), Align2::LEFT_CENTER, data.meta_left_val, FontId::new(13.5, semibold_family()), fg_main);
            cp.text(pos2(col2_x, meta_y), Align2::LEFT_CENTER, data.meta_right_label, FontId::proportional(11.0), fg_muted);
            cp.text(pos2(col2_x, meta_y + 18.0), Align2::LEFT_CENTER, data.meta_right_val, FontId::new(13.5, semibold_family()), fg_main);

            paint_dashed_hline(&cp, inner.left(), inner.right(), inner.bottom() - 52.0, token_color(pal.border_subtle).gamma_multiply(content_alpha));

            cp.text(pos2(inner.left(), inner.bottom() - 32.0), Align2::LEFT_CENTER, data.footer_left_label, FontId::proportional(11.0), fg_muted);
            cp.text(pos2(inner.left(), inner.bottom() - 14.0), Align2::LEFT_CENTER, data.footer_left_val, FontId::new(13.0, semibold_family()), fg_main);
            cp.text(pos2(inner.right(), inner.bottom() - 14.0), Align2::RIGHT_CENTER, data.footer_right, FontId::new(11.5, mono_family()), fg_sec);
        } else {
            // Back Face
            cp.text(
                pos2(inner.left(), inner.top() + 8.0),
                Align2::LEFT_CENTER,
                data.back_header,
                FontId::new(11.0, mono_family()),
                acc,
            );
            cp.text(
                pos2(inner.right(), inner.top() + 8.0),
                Align2::RIGHT_CENTER,
                data.back_serial,
                FontId::new(11.0, mono_family()),
                fg_muted,
            );

            let body_galley = cp.layout(
                data.back_body.to_owned(),
                FontId::new(17.5, semibold_family()),
                fg_main,
                inner.width().max(80.0),
            );
            let body_y = (inner.center().y - body_galley.size().y * 0.5 - 16.0).max(inner.top() + 34.0);
            cp.galley(pos2(inner.left(), body_y), body_galley, fg_main);

            let stats_y = inner.bottom() - 78.0;
            let col_w = inner.width() / 4.0;
            for (idx, (lbl, val)) in data.back_stats.iter().enumerate() {
                let cx = inner.left() + col_w * (idx as f32 + 0.5);
                cp.text(pos2(cx, stats_y), Align2::CENTER_CENTER, *lbl, FontId::proportional(11.0), fg_muted);
                cp.text(pos2(cx, stats_y + 18.0), Align2::CENTER_CENTER, *val, FontId::new(13.5, semibold_family()), fg_main);
            }

            cp.hline(inner.left()..=inner.right(), inner.bottom() - 36.0, Stroke::new(1.0_f32, token_color(pal.border_subtle).gamma_multiply(content_alpha)));
            cp.text(
                pos2(inner.left(), inner.bottom() - 16.0),
                Align2::LEFT_CENTER,
                data.back_footer,
                FontId::proportional(11.5),
                fg_muted,
            );
        }
    }

    let _ = Mesh::default(); // keep Mesh import clean for future custom quad shaders
    toggled
}
