//! Tasteful optional Liquid Glass surface renderer inspired by `charles-liquid-glass`.
//!
//! Off by default (`appearance::liquid_glass_enabled() == false`); glass sliders and toggle
//! switches in `glass_controls.rs` remain active at all times regardless of this setting.
//! Never draws a harsh white top bar; preserves WCAG AA text contrast over dark & light themes.

use egui::{Color32, CornerRadius, Rect, Shadow, Shape, Stroke, StrokeKind};

use crate::appearance::LiquidGlassLook;
use super::surfaces::Elevation;

#[derive(Clone, Copy)]
struct GlassSpec {
    fill_alpha_dark: u8,
    fill_alpha_light: u8,
    rim_alpha_dark: u8,
    rim_alpha_light: u8,
    inner_glow_alpha: u8,
    prism_dispersion: bool,
    shadow_alpha: u8,
}

const fn look_spec(look: LiquidGlassLook) -> GlassSpec {
    match look {
        // Soft frosted veil: 5.9% white/tint veil, balanced readability
        LiquidGlassLook::FrostVeil => GlassSpec {
            fill_alpha_dark: 224,
            fill_alpha_light: 230,
            rim_alpha_dark: 26,
            rim_alpha_light: 90,
            inner_glow_alpha: 14,
            prism_dispersion: false,
            shadow_alpha: 54,
        },
        // Clear crystal: crisp low-haze bevel + subtle dual rim refraction
        LiquidGlassLook::ClearCrystal => GlassSpec {
            fill_alpha_dark: 204,
            fill_alpha_light: 214,
            rim_alpha_dark: 34,
            rim_alpha_light: 110,
            inner_glow_alpha: 20,
            prism_dispersion: false,
            shadow_alpha: 48,
        },
        // Deep dome: soft depth vignette + thicker optical rim
        LiquidGlassLook::DeepDome => GlassSpec {
            fill_alpha_dark: 218,
            fill_alpha_light: 224,
            rim_alpha_dark: 30,
            rim_alpha_light: 100,
            inner_glow_alpha: 24,
            prism_dispersion: false,
            shadow_alpha: 64,
        },
        // Prism warp: clear optical surface with subtle cyan/violet spectral rim dispersion
        LiquidGlassLook::PrismWarp => GlassSpec {
            fill_alpha_dark: 210,
            fill_alpha_light: 218,
            rim_alpha_dark: 28,
            rim_alpha_light: 95,
            inner_glow_alpha: 18,
            prism_dispersion: true,
            shadow_alpha: 56,
        },
    }
}

/// Build layered `egui::Shape`s for a tasteful Liquid Glass floating surface.
pub fn surface_layers(
    rect: Rect,
    radius: f32,
    dark: bool,
    el: Elevation,
    base_fill: Color32,
    look: LiquidGlassLook,
) -> Vec<Shape> {
    let radius = radius.min(rect.width().min(rect.height()) * 0.5).max(0.0);
    let r_u8 = radius.round() as u8;
    let spec = look_spec(look);

    let (dy, blur) = match el {
        Elevation::Pill => (5, 16),
        Elevation::Popover => (8, 22),
        Elevation::Sheet => (14, 38),
    };
    let contact = Shadow {
        offset: [0, 1],
        blur: 3,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 42 } else { 24 }),
    };
    let ambient = Shadow {
        offset: [0, dy],
        blur,
        spread: 0,
        color: Color32::from_black_alpha(spec.shadow_alpha),
    };

    let fill_alpha = if dark {
        spec.fill_alpha_dark
    } else {
        spec.fill_alpha_light
    };
    let glass_fill = Color32::from_rgba_unmultiplied(
        base_fill.r(),
        base_fill.g(),
        base_fill.b(),
        fill_alpha,
    );

    let border_col = super::theme::border_subtle();
    let rim_col = if dark {
        Color32::from_rgba_unmultiplied(
            border_col.r().saturating_add(16),
            border_col.g().saturating_add(18),
            border_col.b().saturating_add(24),
            spec.rim_alpha_dark.max(border_col.a()),
        )
    } else {
        Color32::from_white_alpha(spec.rim_alpha_light)
    };

    let mut out = Vec::with_capacity(6);
    out.push(Shape::Rect(contact.as_shape(rect, r_u8)));
    out.push(Shape::Rect(ambient.as_shape(rect, r_u8)));
    out.push(Shape::rect_filled(rect, CornerRadius::same(r_u8), glass_fill));

    // Apple Liquid Glass refractive inner ring + top-left directional specular catchlight + bottom bounce rim
    if rect.width() > 16.0 && rect.height() > 16.0 {
        let inner = rect.shrink(1.5);
        let inner_r = (radius - 1.5).max(0.0);
        let inner_col = if dark {
            Color32::from_white_alpha(spec.inner_glow_alpha.saturating_add(10))
        } else {
            Color32::from_white_alpha(spec.inner_glow_alpha.saturating_mul(2).saturating_add(24))
        };
        out.push(Shape::rect_stroke(
            inner,
            CornerRadius::same(inner_r.round() as u8),
            Stroke::new(1.0_f32, inner_col),
            StrokeKind::Inside,
        ));
        let top_spec_rect = Rect::from_min_max(
            egui::pos2(rect.left() + radius.min(rect.width() * 0.25), rect.top() + 0.5),
            egui::pos2(rect.right() - radius.min(rect.width() * 0.25), rect.top() + 2.5),
        );
        if top_spec_rect.width() > 6.0 {
            out.push(Shape::rect_filled(
                top_spec_rect,
                CornerRadius::same(1),
                Color32::from_white_alpha(if dark { 52 } else { 128 }),
            ));
        }
        let bot_bounce = Rect::from_min_max(
            egui::pos2(rect.left() + radius.min(rect.width() * 0.2), rect.bottom() - 2.0),
            egui::pos2(rect.right() - radius.min(rect.width() * 0.2), rect.bottom() - 0.5),
        );
        if bot_bounce.width() > 6.0 {
            out.push(Shape::rect_filled(
                bot_bounce,
                CornerRadius::same(1),
                super::theme::accent_color().gamma_multiply(if dark { 0.14 } else { 0.10 }),
            ));
        }
    }

    // Optional subtle spectral edge dispersion for Prism Warp.
    if spec.prism_dispersion && rect.width() > 24.0 && rect.height() > 24.0 {
        let prism_c = super::theme::accent_color().gamma_multiply(if dark { 0.14 } else { 0.18 });
        out.push(Shape::rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(r_u8),
            Stroke::new(1.0_f32, prism_c),
            StrokeKind::Inside,
        ));
    }

    out.push(Shape::rect_stroke(
        rect,
        CornerRadius::same(r_u8),
        Stroke::new(1.0_f32, rim_col),
        StrokeKind::Inside,
    ));

    out
}
