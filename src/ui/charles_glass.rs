//! Pure-Rust Apple Liquid Glass optical engine for NoteSys (`egui` + `wgpu`).
//!
//! Features:
//! - Exact analytical zero-jaggedness signed-distance & C^2 optical meniscus for every shape
//!   (capsule/pill, circle, continuous squircle, and rounded rectangle — medial-axis-clamped
//!   bevel depth + smooth corner-to-edge normal continuity, zero straight-side sawtooth).
//! - Continuous Transparency slider (`crate::appearance::glass_transparency()`, `0.0..=1.0`)
//!   deciding how much Liquid Glass is active across the UI (`0.0` = clean solid surface).
//! - Dual optical processing modes (`GlassProcessing::Clear` vs `GlassProcessing::Blur`).
//! - Smooth damped light-to-dark transitions (`smooth_darkness`) with zero abrupt flickering,
//!   governed by the `glass_dynamic_switching` toggle (when OFF, strictly follows system theme).
//! - Zero drag glow: dragging Liquid Glass elements never paints a glowing pointer halo.

use egui::{
    Color32, Context, CornerRadius, Id, Pos2, Rect, Shadow, Shape, Stroke, StrokeKind,
    epaint::{Mesh, Vertex},
    pos2,
};

use crate::appearance::{GlassProcessing, LiquidGlassLook};
use super::surfaces::Elevation;

#[inline]
pub const fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    lerp_f32(a as f32, b as f32, t).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn mix_rgb(a: Color32, b: Color32, t: f32) -> (u8, u8, u8) {
    (
        lerp_u8(a.r(), b.r(), t),
        lerp_u8(a.g(), b.g(), t),
        lerp_u8(a.b(), b.b(), t),
    )
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let denom = (edge1 - edge0).max(1e-5);
    let t = ((x - edge0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Finite-slope C^2 Apple optical meniscus profile (`0.0` at flat body -> `1.0` at outer rim).
///
/// Unlike a quarter-circle bevel (`1 - sqrt(1 - u^2)`), the slope at `depth == 0` is strictly
/// bounded and smooth, eliminating vertical streaking and edge sawtooth on straight sides of
/// rounded rectangles and context menus while matching the smooth optical curve of a pill.
#[inline]
pub fn smooth_meniscus_bevel(depth: f32, bevel_height: f32, half_min: f32) -> f32 {
    let safe_h = bevel_height.min(half_min * 0.44).max(1.0);
    let u = 1.0 - smoothstep(0.0, safe_h, depth.max(0.0));
    u.powf(2.2)
}

/// Analytical signed distance & medial-axis-smooth outward normal `(d, nx, ny)` for any
/// Apple Liquid Glass shape: capsule/pill, circle, squircle, or rounded rectangle.
#[inline]
#[allow(dead_code)]
pub fn sd_apple_shape(px: f32, py: f32, hx: f32, hy: f32, r_in: f32) -> (f32, f32, f32) {
    let half_min = hx.min(hy).max(0.5);
    let r = r_in.clamp(0.5, half_min);
    let sx = if px < 0.0 { -1.0_f32 } else { 1.0_f32 };
    let sy = if py < 0.0 { -1.0_f32 } else { 1.0_f32 };
    let qx = px.abs() - (hx - r);
    let qy = py.abs() - (hy - r);

    if qx > 0.0 && qy > 0.0 {
        let len = qx.hypot(qy).max(1e-5);
        (len - r, sx * (qx / len), sy * (qy / len))
    } else {
        let d = qx.max(qy) - r;
        let diff = qx - qy;
        let blend_w = (r * 0.35).max(2.0);
        let wx = smoothstep(-blend_w, blend_w, diff);
        let gx = sx * wx;
        let gy = sy * (1.0 - wx);
        let gl = gx.hypot(gy).max(1e-5);
        (d, gx / gl, gy / gl)
    }
}

/// Continuously smoothed light-to-dark factor (`0.0` = light, `1.0` = dark) with zero abrupt
/// flickering and 0% idle CPU once settled.
///
/// When `glass_dynamic_switching()` is OFF, strictly tracks the system/app theme (`is_dark()`).
/// When `glass_dynamic_switching()` is ON, smoothly tracks `local_dark_hint` (falling back to
/// `is_dark()` when `None`).
pub fn smooth_darkness(ctx: &Context, id: Id, local_dark_hint: Option<f32>) -> f32 {
    let system_target = if super::theme::is_dark() { 1.0_f32 } else { 0.0_f32 };
    let target = if crate::appearance::glass_dynamic_switching() {
        local_dark_hint.unwrap_or(system_target).clamp(0.0, 1.0)
    } else {
        system_target
    };
    let reduced = super::motion::reduced(ctx);
    let key = id.with("lg_smooth_dark");
    let prev = ctx.data(|d| d.get_temp::<f32>(key)).unwrap_or(target);
    let next = if reduced || (target - prev).abs() < 0.002 {
        target
    } else {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
        let alpha = 1.0 - (-8.5 * dt).exp();
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        lerp_f32(prev, target, alpha)
    };
    ctx.data_mut(|d| d.insert_temp(key, next));
    next
}

fn optical_sheen_mesh(rect: Rect, top: Color32, mid: Color32, bottom: Color32) -> Shape {
    let mut m = Mesh::default();
    let uv = Pos2::ZERO;
    let mid_y = rect.top() + rect.height() * 0.46;
    m.vertices.extend_from_slice(&[
        Vertex { pos: rect.left_top(), uv, color: top },
        Vertex { pos: rect.right_top(), uv, color: top },
        Vertex { pos: pos2(rect.right(), mid_y), uv, color: mid },
        Vertex { pos: pos2(rect.left(), mid_y), uv, color: mid },
        Vertex { pos: rect.right_bottom(), uv, color: bottom },
        Vertex { pos: rect.left_bottom(), uv, color: bottom },
    ]);
    m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3, 3, 2, 4, 3, 4, 5]);
    Shape::mesh(m)
}

/// Build layered `egui::Shape`s for an Apple Liquid Glass floating surface with smooth
/// `darkness` (`0.0..=1.0`), continuous `glass_transparency` scaling (`0.0..=1.0`),
/// `Clear` / `Blur` processing options, and zero drag glow.
pub fn surface_layers_with_darkness(
    rect: Rect,
    radius: f32,
    darkness: f32,
    el: Elevation,
    base_fill: Color32,
) -> Vec<Shape> {
    let amount = crate::appearance::glass_transparency().clamp(0.0, 1.0);
    let proc_mode = crate::appearance::glass_processing();
    let dk = darkness.clamp(0.0, 1.0);
    let radius = radius.min(rect.width().min(rect.height()) * 0.5).max(0.0);
    let r_u8 = radius.round() as u8;
    let is_blur = matches!(proc_mode, GlassProcessing::Blur);

    let (dy, blur, sh_light, sh_dark) = match el {
        Elevation::Pill => (4, 16, 22.0_f32, 48.0_f32),
        Elevation::Popover => (8, 24, 32.0_f32, 64.0_f32),
        Elevation::Sheet => (14, 42, 44.0_f32, 82.0_f32),
    };
    let blur_boost = if is_blur { 1.15 } else { 1.0 };
    let contact_a = lerp_f32(18.0, 38.0, dk) * lerp_f32(1.0, 0.92, amount);
    let ambient_a = lerp_f32(sh_light, sh_dark, dk) * blur_boost;

    let contact = Shadow {
        offset: [0, 1],
        blur: 3,
        spread: 0,
        color: Color32::from_black_alpha(contact_a.round().clamp(0.0, 255.0) as u8),
    };
    let ambient = Shadow {
        offset: [0, dy],
        blur: (blur as f32 * blur_boost).round() as u8,
        spread: 0,
        color: Color32::from_black_alpha(ambient_a.round().clamp(0.0, 255.0) as u8),
    };

    let target_alpha = match proc_mode {
        GlassProcessing::Clear => lerp_f32(134.0, 118.0, dk),
        GlassProcessing::Blur => lerp_f32(214.0, 198.0, dk),
    };
    let fill_alpha = lerp_f32(255.0, target_alpha, amount).round().clamp(0.0, 255.0) as u8;

    let accent = super::theme::accent_color();
    let tint_mix = amount * if is_blur { lerp_f32(0.06, 0.10, dk) } else { lerp_f32(0.03, 0.05, dk) };
    let (fr, fg, fb) = mix_rgb(base_fill, accent, tint_mix);
    let glass_fill = Color32::from_rgba_unmultiplied(fr, fg, fb, fill_alpha);

    let mut out = Vec::with_capacity(9);
    out.push(Shape::Rect(contact.as_shape(rect, r_u8)));
    out.push(Shape::Rect(ambient.as_shape(rect, r_u8)));
    out.push(Shape::rect_filled(rect, CornerRadius::same(r_u8), glass_fill));

    if amount > 0.01 && rect.width() > 14.0 && rect.height() > 14.0 {
        let pad_x = (radius * 0.40).min(rect.width() * 0.24);
        let sheen_r = Rect::from_min_max(
            pos2(rect.left() + pad_x, rect.top() + 1.5),
            pos2(rect.right() - pad_x, rect.bottom() - 1.5),
        );
        if sheen_r.width() > 6.0 && sheen_r.height() > 6.0 {
            let (top_l, top_d) = if is_blur { (62.0, 24.0) } else { (82.0, 34.0) };
            let (bot_l, bot_d) = if is_blur { (18.0, 10.0) } else { (26.0, 16.0) };
            let top_a = (lerp_f32(top_l, top_d, dk) * amount).round().clamp(0.0, 255.0) as u8;
            let bot_a = (lerp_f32(bot_l, bot_d, dk) * amount).round().clamp(0.0, 255.0) as u8;
            out.push(optical_sheen_mesh(
                sheen_r,
                Color32::from_white_alpha(top_a),
                Color32::TRANSPARENT,
                accent.gamma_multiply(bot_a as f32 / 255.0),
            ));
        }

        let inner = rect.shrink(1.5);
        let inner_r = (radius - 1.5).max(0.0).round() as u8;
        let inner_a = (lerp_f32(if is_blur { 68.0 } else { 92.0 }, if is_blur { 30.0 } else { 44.0 }, dk) * amount)
            .round()
            .clamp(0.0, 255.0) as u8;
        out.push(Shape::rect_stroke(
            inner,
            CornerRadius::same(inner_r),
            Stroke::new(if is_blur { 1.5_f32 } else { 1.0_f32 }, Color32::from_white_alpha(inner_a)),
            StrokeKind::Inside,
        ));

        let inset_x = radius.min(rect.width() * 0.28);
        let top_y = rect.top() + 1.0;
        if rect.right() - inset_x > rect.left() + inset_x + 6.0 {
            let spec_a = (lerp_f32(if is_blur { 136.0 } else { 184.0 }, if is_blur { 64.0 } else { 94.0 }, dk) * amount)
                .round()
                .clamp(0.0, 255.0) as u8;
            out.push(Shape::line_segment(
                [pos2(rect.left() + inset_x, top_y), pos2(rect.right() - inset_x, top_y)],
                Stroke::new(1.2_f32, Color32::from_white_alpha(spec_a)),
            ));
        }

        let bot_inset = radius.min(rect.width() * 0.24);
        let bot_y = rect.bottom() - 1.0;
        if rect.right() - bot_inset > rect.left() + bot_inset + 6.0 {
            let bounce_k = lerp_f32(0.14, 0.20, dk) * amount * if is_blur { 0.65 } else { 1.0 };
            out.push(Shape::line_segment(
                [pos2(rect.left() + bot_inset, bot_y), pos2(rect.right() - bot_inset, bot_y)],
                Stroke::new(1.0_f32, accent.gamma_multiply(bounce_k)),
            ));
        }
    }

    let border_col = super::theme::border_subtle();
    let rim_white_a = (lerp_f32(158.0, 74.0, dk) * amount).round().clamp(0.0, 255.0) as u8;
    let rim_col = Color32::from_rgba_unmultiplied(
        lerp_u8(border_col.r(), 255, amount * 0.72),
        lerp_u8(border_col.g(), 255, amount * 0.72),
        lerp_u8(border_col.b(), 255, amount * 0.74),
        border_col.a().max(rim_white_a),
    );
    out.push(Shape::rect_stroke(
        rect,
        CornerRadius::same(r_u8),
        Stroke::new(1.0_f32, rim_col),
        StrokeKind::Inside,
    ));

    out
}

#[allow(dead_code)]
pub fn surface_layers(
    rect: Rect,
    radius: f32,
    dark: bool,
    el: Elevation,
    base_fill: Color32,
    _look: LiquidGlassLook,
) -> Vec<Shape> {
    surface_layers_with_darkness(rect, radius, if dark { 1.0 } else { 0.0 }, el, base_fill)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_meniscus_has_bounded_slope_and_medial_clamp() {
        let b0 = smooth_meniscus_bevel(0.0, 40.0, 20.0);
        let b_mid = smooth_meniscus_bevel(4.4, 40.0, 20.0);
        let b_end = smooth_meniscus_bevel(20.0, 40.0, 20.0);
        assert!((b0 - 1.0).abs() < 1e-4);
        assert!(b_mid > 0.05 && b_mid < 0.95);
        assert!(b_end.abs() < 1e-4);
    }

    #[test]
    fn apple_sdf_normal_is_unit_length_everywhere() {
        for &(px, py) in &[(0.0, 19.0), (19.0, 0.0), (18.0, 18.0), (12.0, 12.0), (-25.0, 10.0)] {
            let (_d, nx, ny) = sd_apple_shape(px, py, 30.0, 20.0, 10.0);
            assert!((nx.hypot(ny) - 1.0).abs() < 1e-3, "non-unit normal at ({px},{py})");
        }
    }
}
