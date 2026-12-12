//! NSM UI — NoteSys's Single Unified, Interlaced Native Rust/`egui` UI System.
//!
//! All four design disciplines are interlaced inside every primitive via a shared surface,
//! spring-physics, honest-state, and keyboard-focus spine (`paint_ns_surface` + `paint_focus_ring`):
//! - **Honest state & accessibility:** explicit 4-tier elevation, truthful `ControlStatus` / `FieldValidity`,
//!   visible 2 px keyboard focus rings, zero fabricated progress, zero AI branding.
//! - **Tactile spring physics:** closed-form framerate-independent springs (`SpringState`), `0.97` press
//!   compression, proximity magnification (`tool_dock`), rolling figures (`stat_card`, `odometer`),
//!   and fluid progress (`liquid_progress`) with zero idle GPU wakeups once settled.
//! - **AMOLED / neutral craft:** strictly achromatic dark & light neutrals, 1 px hairline borders,
//!   dark-mode top specular catchlights, strict 4 px concentric radii, swipe `tabs`, and `page_flip`.
//! - **Structured desktop density:** 5-step `TypeRole` (`NoteSysSans` + `JetBrainsMono` tabular figures),
//!   spring-animated 3 px active rails (`nav_item`), inline keycaps, `breadcrumb`, `dropzone`, and Data Grid.

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, Response, RichText, Sense,
    Stroke, Ui, Vec2, pos2, vec2,
};
pub use notesys_design_system::kokonut::DynamicTextMode;
use notesys_design_system::motion::{MotionPreference, SpringSpec, SpringState};
pub use notesys_design_system::nsm::{
    ButtonSize, ControlStatus, FieldValidity, TypeRole,
};
use notesys_design_system::nsm::{
    ChecklistRingState, LiquidGaugeState, MagnifyDockState, OdometerClockState,
    RollingNumberState, SloshSliderState,
};

pub mod charts;
pub mod motion;

pub use charts::*;
pub use motion::*;
#[allow(unused_imports)]
pub use notesys_design_system::kokonut_extra::FlickAxis;
#[allow(unused_imports)]
pub use super::folder_3d_peek::{Folder3DOutput, Folder3DState, PeekCardItem, paint_interactive_folder, paint_static_folder};
#[allow(unused_imports)]
pub use super::kokonut::{
    bento_card, paint_dust_disintegration_mesh, smooth_tab, smooth_tab_compact,
};
#[allow(unused_imports)]
pub use super::kokonut_suite::{
    FLICK_CARD_H, FLICK_CARD_W, FlickCardResponse, FlickPassContent, flick_card,
    flick_card_sized, flick_pass_number, split_flap_board,
};

use super::icons::{IconKind, paint_icon};
use super::kokonut;
use super::motion as ui_motion;
use super::theme::{
    accent_color, border_subtle, card_fill, design_palette, fill_control, is_dark, mono_family,
    semibold_family, sidebar_active, text_muted, text_primary, text_secondary, token_color,
    top_highlight,
};
use crate::perf::{RepaintTier, request_repaint_tier};

#[inline]
pub(crate) fn motion_pref(ui: &Ui) -> MotionPreference {
    if ui_motion::reduced(ui.ctx()) {
        MotionPreference::Reduced
    } else {
        MotionPreference::Full
    }
}

/// Zero-allocation ASCII case-insensitive substring match (avoids `.to_ascii_lowercase()` heap churn).
#[inline]
pub(crate) fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let hb = haystack.as_bytes();
        let nb = needle_lower.as_bytes();
        if nb.len() > hb.len() {
            return false;
        }
        hb.windows(nb.len())
            .any(|w| w.iter().zip(nb).all(|(&a, &b)| a.to_ascii_lowercase() == b))
    } else {
        haystack.to_ascii_lowercase().contains(needle_lower)
    }
}

pub(crate) fn frame_dt(ui: &Ui) -> f32 {
    ui.input(|i| i.stable_dt).clamp(0.001, 0.033)
}

/// Zero-allocation stack string formatter for per-frame UI counters, percentages, and badges.
pub(crate) struct StackBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> StackBuf<N> {
    #[inline]
    pub(crate) const fn new() -> Self {
        Self { buf: [0; N], len: 0 }
    }

    #[inline]
    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.buf[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> std::fmt::Write for StackBuf<N> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let avail = N.saturating_sub(self.len);
        let bytes = s.as_bytes();
        let copy_len = bytes.len().min(avail);
        if copy_len > 0 {
            // Never split a multi-byte UTF-8 sequence when truncating at buffer boundary.
            let mut end = copy_len;
            while end > 0 && !s.is_char_boundary(end) {
                end -= 1;
            }
            self.buf[self.len..self.len + end].copy_from_slice(&bytes[..end]);
            self.len += end;
        }
        Ok(())
    }
}

/// Shared accessible 2 px keyboard focus ring drawn consistently across interactive NSM UI controls.
#[inline]
pub(crate) fn paint_nsm_focus_ring(painter: &egui::Painter, rect: Rect, radius: f32) {
    painter.rect_stroke(
        rect.expand(1.5),
        radius + 1.5,
        Stroke::new(2.0_f32, accent_color().gamma_multiply(0.85)),
        egui::StrokeKind::Outside,
    );
}

/// Shared NSM UI surface renderer: 1 px hairline rim + dark-mode top specular catchlight +
/// optional keyboard focus ring so every control shares the exact same physical material.
#[inline]
pub(crate) fn paint_nsm_surface(
    painter: &egui::Painter,
    rect: Rect,
    radius: u8,
    fill: Color32,
    border: Color32,
    specular_alpha: u8,
    focused: bool,
) {
    painter.rect(
        rect,
        CornerRadius::same(radius),
        fill,
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    let _ = specular_alpha;
    if focused {
        paint_nsm_focus_ring(painter, rect, f32::from(radius));
    }
}

/// Resolve an `egui::FontId` from a BoardUI `TypeRole`.
#[allow(dead_code)]
#[inline]
pub fn role_font(role: TypeRole) -> FontId {
    let family = if role.is_mono() {
        mono_family()
    } else if role.is_semibold() {
        semibold_family()
    } else {
        egui::FontFamily::Proportional
    };
    FontId::new(role.size_px(), family)
}

/// Unified NSM UI button semantic variant.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// Tactile NSM UI button (`0.97` spring press, 1 px hairline border, specular rim).
pub fn button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    icon: Option<IconKind>,
    label: &str,
    variant: ButtonVariant,
    height: f32,
) -> Response {
    let pal = design_palette();
    let font = FontId::new(
        if height <= 28.0 { 11.5 } else { 12.5 },
        if matches!(variant, ButtonVariant::Primary | ButtonVariant::Danger) {
            semibold_family()
        } else {
            egui::FontFamily::Proportional
        },
    );
    let text_w = if label.is_empty() {
        0.0
    } else {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font.clone(), text_primary())
            .size()
            .x
    };
    let icon_w = if icon.is_some() { 16.0 } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() { 6.0 } else { 0.0 };
    let pad_x = if label.is_empty() { 8.0 } else { 12.0 };
    let desired = vec2((text_w + icon_w + gap + pad_x * 2.0).max(height), height);

    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    resp.widget_info(|| {
        let accessible_label = if !label.is_empty() {
            label.to_owned()
        } else {
            icon.map_or_else(|| "Action".to_owned(), |icon| format!("{icon:?}"))
        };
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), accessible_label)
    });
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let bid = ui.id().with(id_salt);
        let hov = ui_motion::hover_fade(ctx, bid.with("hov"), resp.hovered());
        let sc = ui_motion::tactile_scale(
            ctx,
            bid.with("sc"),
            resp.hovered(),
            resp.is_pointer_button_down_on(),
        );
        let body = rect.scale_from_center(sc);
        let radius = if height <= 28.0 { 8.0_f32 } else { 12.0_f32 };

        let (fill, border, fg) = match variant {
            ButtonVariant::Primary => (
                accent_color().gamma_multiply(1.0 + 0.08 * hov),
                token_color(pal.border_subtle),
                Color32::WHITE,
            ),
            ButtonVariant::Danger => (
                token_color(pal.danger).gamma_multiply(1.0 + 0.08 * hov),
                token_color(pal.border_subtle),
                Color32::WHITE,
            ),
            ButtonVariant::Secondary => (
                fill_control().lerp_to_gamma(token_color(pal.surface_elevated), hov),
                token_color(pal.border_subtle).lerp_to_gamma(token_color(pal.border_strong), hov),
                text_primary(),
            ),
            ButtonVariant::Ghost => {
                let bg = if hov > 0.01 {
                    if is_dark() {
                        Color32::from_white_alpha((18.0 * hov) as u8)
                    } else {
                        Color32::from_black_alpha((12.0 * hov) as u8)
                    }
                } else {
                    Color32::TRANSPARENT
                };
                let bd = if hov > 0.01 {
                    token_color(pal.border_subtle)
                } else {
                    Color32::TRANSPARENT
                };
                (bg, bd, text_secondary().lerp_to_gamma(text_primary(), hov))
            }
        };

        let (fill, border, fg) = if ui.is_enabled() {
            (fill, border, fg)
        } else {
            (fill.gamma_multiply(0.35), border.gamma_multiply(0.4), text_muted())
        };
        let p = ui.painter();
        if fill != Color32::TRANSPARENT || border != Color32::TRANSPARENT {
            p.rect(
                body,
                radius,
                fill,
                Stroke::new(1.0_f32, border),
                egui::StrokeKind::Inside,
            );
            if is_dark() && ui.is_enabled()
                && matches!(
                    variant,
                    ButtonVariant::Primary | ButtonVariant::Secondary | ButtonVariant::Danger
                )
            {
                top_highlight(
                    p,
                    body,
                    radius,
                    if matches!(variant, ButtonVariant::Primary) { 36 } else { 18 },
                );
            }
        }

        let content_w = icon_w + gap + text_w;
        let mut x = body.center().x - content_w * 0.5;
        if let Some(ic) = icon {
            let ir = Rect::from_center_size(pos2(x + 8.0, body.center().y), Vec2::splat(14.0));
            paint_icon(p, ir, ic, fg);
            x += icon_w + gap;
        }
        if !label.is_empty() {
            p.text(pos2(x, body.center().y), Align2::LEFT_CENTER, label, font, fg);
        }
        if resp.has_focus() {
            paint_nsm_focus_ring(p, body, radius);
        }
    }
    resp
}

/// BoardUI Sidebar Quick Search trigger bar with inline `Ctrl+K` keycap badge.
pub fn search_trigger(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    placeholder: &str,
    shortcut: &str,
) -> Response {
    let pal = design_palette();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let sid = ui.id().with(id_salt);
        let hov = ui_motion::hover_fade(ctx, sid.with("hov"), resp.hovered());
        let sc = ui_motion::press_scale(ctx, sid.with("prs"), resp.is_pointer_button_down_on(), false);
        let body = rect.scale_from_center(sc);
        let bg = token_color(pal.surface_secondary).lerp_to_gamma(token_color(pal.surface_elevated), hov);
        let bd = token_color(pal.border_subtle).lerp_to_gamma(token_color(pal.border_strong), hov);
        let p = ui.painter();
        paint_nsm_surface(p, body, 12, bg, bd, (12.0 + 10.0 * hov) as u8, resp.has_focus());
        let icon_r = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(14.0));
        paint_icon(p, icon_r, IconKind::Search, text_muted().lerp_to_gamma(text_primary(), hov));
        p.text(
            pos2(rect.left() + 34.0, rect.center().y),
            Align2::LEFT_CENTER,
            placeholder,
            FontId::proportional(12.5),
            text_muted().lerp_to_gamma(text_secondary(), hov),
        );
        let kbd_font = FontId::new(10.0, mono_family());
        let kbd_w = (shortcut.chars().count() as f32 * 6.2 + 10.0).max(24.0);
        let kbd_r = Rect::from_min_size(
            pos2(rect.right() - kbd_w - 6.0, rect.center().y - 10.0),
            vec2(kbd_w, 20.0),
        );
        p.rect(
            kbd_r,
            CornerRadius::same(4),
            token_color(pal.surface_primary),
            Stroke::new(1.0_f32, token_color(pal.border_subtle)),
            egui::StrokeKind::Inside,
        );
        p.text(kbd_r.center(), Align2::CENTER_CENTER, shortcut, kbd_font, text_secondary());
    }
    resp
}

/// BoardUI Sidebar navigation item with active 3 px accent rail, spring hover, and optional counter badge.
pub fn nav_item(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    icon: IconKind,
    label: &str,
    active: bool,
    badge_count: Option<usize>,
) -> Response {
    let pal = design_palette();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let nid = ui.id().with(id_salt);
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let hov = ui_motion::hover_fade(ctx, nid.with("hov"), resp.hovered() && !active);
        let sc = ui_motion::press_scale(ctx, nid.with("prs"), resp.is_pointer_button_down_on(), false);
        let body = rect.scale_from_center(sc);
        let p = ui.painter();

        if active {
            p.rect(
                body,
                CornerRadius::same(12),
                sidebar_active(),
                Stroke::new(1.0_f32, accent_color().gamma_multiply(0.32)),
                egui::StrokeKind::Inside,
            );
            if is_dark() {
                top_highlight(p, body, 12.0, 22);
            }
            let rail = Rect::from_min_size(
                pos2(body.left() + 4.0, body.center().y - 8.0),
                vec2(3.0, 16.0),
            );
            p.rect_filled(rail, 2.0_f32, accent_color());
        } else if hov > 0.01 {
            let fill = if is_dark() {
                Color32::from_white_alpha((14.0 * hov) as u8)
            } else {
                Color32::from_black_alpha((10.0 * hov) as u8)
            };
            p.rect_filled(body, CornerRadius::same(12), fill);
        }

        let icon_r = Rect::from_center_size(pos2(body.left() + 24.0, body.center().y), Vec2::splat(18.0));
        let icon_col = if active {
            accent_color()
        } else {
            text_secondary().lerp_to_gamma(text_primary(), hov)
        };
        paint_icon(p, icon_r, icon, icon_col);

        let text_col = if active {
            text_primary()
        } else {
            text_secondary().lerp_to_gamma(text_primary(), hov.max(0.45))
        };
        let label_font = FontId::new(14.0, if active { semibold_family() } else { egui::FontFamily::Proportional });
        p.text(pos2(body.left() + 44.0, body.center().y), Align2::LEFT_CENTER, label, label_font, text_col);

        if let Some(count) = badge_count.filter(|&c| c > 0) {
            use std::fmt::Write as _;
            let mut cbuf = StackBuf::<8>::new();
            let count_txt = if count > 999 {
                "999+"
            } else {
                let _ = write!(cbuf, "{count}");
                cbuf.as_str()
            };
            let c_font = FontId::new(10.5, mono_family());
            let cw = (count_txt.len() as f32 * 6.5 + 12.0).max(24.0);
            let cr = Rect::from_min_size(pos2(body.right() - cw - 8.0, body.center().y - 10.0), vec2(cw, 20.0));
            let c_bg = if active {
                accent_color().gamma_multiply(0.18)
            } else {
                token_color(pal.surface_secondary)
            };
            let c_bd = if active {
                accent_color().gamma_multiply(0.30)
            } else {
                token_color(pal.border_subtle)
            };
            p.rect(
                cr,
                CornerRadius::same(8),
                c_bg,
                Stroke::new(1.0_f32, c_bd),
                egui::StrokeKind::Inside,
            );
            p.text(
                cr.center(),
                Align2::CENTER_CENTER,
                count_txt,
                c_font,
                if active { accent_color() } else { text_muted() },
            );
        }
        if resp.has_focus() {
            paint_nsm_focus_ring(p, body, 12.0);
        }
    }
    resp
}

/// Honest UI grouped container (`Frame` / `Card`) with 1 px hairline border, optional header & footer.
#[allow(dead_code)]
pub fn card<R>(
    ui: &mut Ui,
    header: Option<&str>,
    footer: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let pal = design_palette();
    if let Some(h) = header.filter(|s| !s.is_empty()) {
        ui.add_space(8.0);
        super::widgets::all_caps_label(ui, h, 11.0, text_muted());
        ui.add_space(4.0);
    }
    let inner = Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, add);
    if is_dark() {
        top_highlight(ui.painter(), inner.response.rect, 12.0, 18);
    }
    if let Some(f) = footer.filter(|s| !s.is_empty()) {
        ui.add_space(4.0);
        ui.label(RichText::new(f).size(11.5).color(text_muted()));
    }
    inner.inner
}

/// Honest UI form field wrapper: consistent label, control slot, hint, and validation feedback.
#[allow(dead_code)]
pub fn field<R>(
    ui: &mut Ui,
    label: &str,
    hint: Option<&str>,
    validity: FieldValidity,
    feedback: Option<&str>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let pal = design_palette();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.label(RichText::new(label).size(12.5).family(semibold_family()).color(text_primary()));
        let border = token_color(validity.border_color(pal));
        let out = Frame::new()
            .fill(token_color(pal.surface_secondary))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0_f32, border))
            .show(ui, control)
            .inner;
        if let Some(msg) = feedback.filter(|s| !s.is_empty()) {
            let col = match validity {
                FieldValidity::Invalid => token_color(pal.danger),
                FieldValidity::Warning => token_color(pal.warning),
                FieldValidity::Valid => token_color(pal.success),
                FieldValidity::Neutral => text_muted(),
            };
            ui.label(RichText::new(msg).size(11.5).color(col));
        } else if let Some(h) = hint.filter(|s| !s.is_empty()) {
            ui.label(RichText::new(h).size(11.5).color(text_muted()));
        }
        out
    })
    .inner
}

/// Honest UI zero-slop Empty State card with optional single Von Restorff primary action.
pub fn empty_state(
    ui: &mut Ui,
    icon: IconKind,
    title: &str,
    description: &str,
    cta_label: Option<&str>,
) -> bool {
    let pal = design_palette();
    let mut clicked = false;
    Frame::new()
        .fill(token_color(pal.surface_primary))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(20))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                let (badge, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                ui.painter().circle_filled(badge.center(), 20.0, token_color(pal.surface_secondary));
                ui.painter().circle_stroke(badge.center(), 20.0, Stroke::new(1.0_f32, token_color(pal.border_subtle)));
                paint_icon(ui.painter(), Rect::from_center_size(badge.center(), Vec2::splat(18.0)), icon, text_secondary());
                ui.add_space(8.0);
                ui.label(RichText::new(title).size(14.0).family(semibold_family()).color(text_primary()));
                ui.add_space(4.0);
                ui.label(RichText::new(description).size(12.0).color(text_muted()));
                if let Some(cta) = cta_label {
                    ui.add_space(12.0);
                    if button(ui, ("empty_cta", title), None, cta, ButtonVariant::Primary, 32.0).clicked() {
                        clicked = true;
                    }
                }
            });
        });
    clicked
}

/// BoardUI fused Button Group with concentric 4 px radii and hairline seams.
#[allow(dead_code)]
pub fn button_group<T: Copy + PartialEq>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    value: &mut T,
    items: &[(T, &str)],
) -> bool {
    if items.is_empty() {
        return false;
    }
    let pal = design_palette();
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut changed = false;
    let total_w = ui
        .available_width()
        .min(items.len() as f32 * 96.0)
        .max(items.len() as f32 * 52.0);
    let (rect, group_resp) = ui.allocate_exact_size(vec2(total_w, 32.0), Sense::hover());

    let inner = rect.shrink(4.0);
    let cell_w = inner.width() / items.len() as f32;
    let mut active_idx = items.iter().position(|(v, _)| *v == *value).unwrap_or(0);

    let mut hovered_idx = None;
    let mut any_focused = group_resp.has_focus();
    for (i, (item_val, _)) in items.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(inner.left() + i as f32 * cell_w, inner.top()),
            vec2(cell_w, inner.height()),
        );
        let resp = ui.interact(cell, ui.id().with((&id_salt, i)), Sense::click());
        if resp.hovered() {
            hovered_idx = Some(i);
        }
        any_focused |= resp.has_focus();
        if resp.clicked() {
            resp.request_focus();
            if *value != *item_val {
                *value = *item_val;
                active_idx = i;
                changed = true;
            }
        }
    }

    if any_focused {
        let count = items.len();
        let mut next_idx = active_idx;
        ui.ctx().input(|i| {
            if i.key_pressed(egui::Key::ArrowRight) {
                next_idx = (active_idx + 1) % count;
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                next_idx = (active_idx + count - 1) % count;
            }
        });
        if next_idx != active_idx {
            *value = items[next_idx].0;
            active_idx = next_idx;
            changed = true;
        }
    }

    let spring_id = ui.id().with((&id_salt, "nsm_grp_spring"));
    let mut pill_spring = ui
        .ctx()
        .data_mut(|d| d.get_temp::<SpringState>(spring_id).unwrap_or_else(|| SpringState::at(active_idx as f32)));
    if pill_spring.step(active_idx as f32, SpringSpec::QUICK, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(spring_id, pill_spring));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        paint_nsm_surface(
            p,
            rect,
            12,
            token_color(pal.surface_secondary),
            token_color(pal.border_subtle),
            0,
            any_focused,
        );

        if let Some(hi) = hovered_idx
            && hi != active_idx
        {
            let hcell = Rect::from_min_size(
                pos2(inner.left() + hi as f32 * cell_w, inner.top()),
                vec2(cell_w, inner.height()),
            );
            p.rect_filled(
                hcell,
                CornerRadius::same(8),
                if is_dark() {
                    Color32::from_white_alpha(10)
                } else {
                    Color32::from_black_alpha(8)
                },
            );
        }

        let pill_x = inner.left() + pill_spring.value.clamp(0.0, (items.len() - 1) as f32) * cell_w;
        let pill_rect = Rect::from_min_size(pos2(pill_x, inner.top()), vec2(cell_w, inner.height()));
        paint_nsm_surface(
            p,
            pill_rect,
            8,
            token_color(pal.surface_elevated),
            token_color(pal.border_strong),
            22,
            false,
        );

        for (i, (_, label)) in items.iter().enumerate() {
            let cell = Rect::from_min_size(
                pos2(inner.left() + i as f32 * cell_w, inner.top()),
                vec2(cell_w, inner.height()),
            );
            let selected = i == active_idx;
            p.text(
                cell.center(),
                Align2::CENTER_CENTER,
                *label,
                FontId::new(
                    12.0,
                    if selected {
                        semibold_family()
                    } else {
                        egui::FontFamily::Proportional
                    },
                ),
                if selected { text_primary() } else { text_secondary() },
            );
        }
    }
    changed
}

/// BoardUI multi-segment Stage Bar (storage / task completion / focus split).
pub fn stage_bar(ui: &mut Ui, segments: &[(f32, Color32)], height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height.max(6.0)), Sense::hover());
    let p = ui.painter();
    let r = (rect.height() * 0.5).min(4.0);
    p.rect_filled(rect, r, border_subtle());
    let total: f32 = segments.iter().map(|(v, _)| v.max(0.0)).sum::<f32>().max(1e-5);
    let mut x = rect.left();
    for (i, (val, col)) in segments.iter().enumerate() {
        let w = (val.max(0.0) / total) * rect.width();
        if w <= 0.5 {
            continue;
        }
        let gap = if i + 1 < segments.len() && w > 4.0 { 2.0 } else { 0.0 };
        let seg_r = Rect::from_min_size(pos2(x, rect.top()), vec2((w - gap).max(1.0), rect.height()));
        p.rect_filled(seg_r, r, *col);
        x += w;
    }
}

/// BoardUI + Nexus UI rolling KPI Stat Card with tabular monospace figure and delta badge.
pub fn stat_card(
    ui: &mut Ui,
    id: Id,
    title: &str,
    target_value: f32,
    suffix: &str,
    delta_label: Option<&str>,
    progress: Option<f32>,
) {
    let pal = design_palette();
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| {
        d.get_temp::<RollingNumberState>(id)
            .unwrap_or_else(|| RollingNumberState::new(target_value))
    });
    if state.step(target_value, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let resp = Frame::new()
        .fill(card_fill())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).size(11.5).color(text_muted()));
                if let Some(delta) = delta_label {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let col = if delta.starts_with('-') {
                            token_color(pal.danger)
                        } else {
                            token_color(pal.success)
                        };
                        super::widgets::status_pill(ui, delta, col);
                    });
                }
            });
            ui.add_space(4.0);
            {
                use std::fmt::Write as _;
                let mut vbuf = StackBuf::<48>::new();
                let _ = write!(vbuf, "{}{}", state.display_i64(), suffix);
                ui.label(
                    RichText::new(vbuf.as_str())
                        .font(FontId::new(22.0, mono_family()))
                        .color(text_primary()),
                );
            }
            if let Some(p_val) = progress {
                ui.add_space(8.0);
                let cl = p_val.clamp(0.0, 1.0);
                stage_bar(ui, &[(cl, accent_color()), ((1.0 - cl).max(0.0), border_subtle())], 6.0);
            }
        });
    if is_dark() {
        top_highlight(ui.painter(), resp.response.rect, 12.0, 18);
    }
}

/// Nexus UI dual-wave Liquid Gauge pill (storage / indexing / export progress).
#[allow(dead_code)]
pub fn liquid_progress(ui: &mut Ui, id: Id, label: &str, fraction: f32) {
    let pal = design_palette();
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 32.0), Sense::hover());

    let pointer_tilt = resp
        .hover_pos()
        .map(|p| ((p.x - rect.center().x) / (rect.width() * 0.5).max(1.0)).clamp(-1.0, 1.0))
        .unwrap_or(0.0);

    let mut state = ui.ctx().data_mut(|d| {
        d.get_temp::<LiquidGaugeState>(id)
            .unwrap_or_else(|| LiquidGaugeState::new(fraction))
    });
    if state.step(fraction, pointer_tilt, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let fill_frac = state.level.value.clamp(0.0, 1.0);
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(12),
        token_color(pal.surface_secondary),
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    );

    let fill_w = (rect.width() - 4.0) * fill_frac;
    if fill_w > 2.0 {
        let wave_h = state.wave_offset_px(0.5, 1.5);
        let fill_r = Rect::from_min_size(
            pos2(
                rect.left() + 2.0,
                (rect.top() + 2.0 + wave_h * 0.25).clamp(rect.top() + 2.0, rect.bottom() - 4.0),
            ),
            vec2(fill_w, (rect.height() - 4.0).max(4.0)),
        );
        p.rect_filled(fill_r, CornerRadius::same(8), accent_color().gamma_multiply(0.32));
    }

    let pct = (fill_frac * 100.0).round() as u32;
    p.text(
        pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        text_primary(),
    );
    {
        use std::fmt::Write as _;
        let mut pbuf = StackBuf::<8>::new();
        let _ = write!(pbuf, "{pct}%");
        p.text(
            pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            pbuf.as_str(),
            FontId::new(11.5, mono_family()),
            accent_color(),
        );
    }
}

/// Nexus UI proximity-magnified floating dock (`Magnify Dock` / `Glow Dock`).
/// Returns the clicked item index, if any.
#[allow(dead_code)]
pub fn tool_dock<const N: usize>(
    ui: &mut Ui,
    id: Id,
    items: &[(IconKind, &str, bool); N],
) -> Option<usize> {
    let pal = design_palette();
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let base_slot = 36.0_f32;
    let gap = 6.0_f32;
    let pad = 8.0_f32;
    let dock_w = pad * 2.0 + N as f32 * base_slot + (N.saturating_sub(1)) as f32 * gap;
    let (dock_rect, _) = ui.allocate_exact_size(vec2(dock_w, 48.0), Sense::hover());

    let mut centers = [0.0_f32; N];
    for (i, c) in centers.iter_mut().enumerate() {
        *c = dock_rect.left() + pad + base_slot * 0.5 + i as f32 * (base_slot + gap);
    }

    let pointer_x = ui
        .input(|i| i.pointer.hover_pos())
        .filter(|pos| dock_rect.expand2(vec2(24.0, 20.0)).contains(*pos))
        .map(|pos| pos.x);

    let mut state = ui.ctx().data_mut(|d| {
        d.get_temp::<MagnifyDockState<N>>(id)
            .unwrap_or_else(|| MagnifyDockState::new(1.28, 92.0))
    });
    if state.step(&centers, pointer_x, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let p = ui.painter();
    p.rect(
        dock_rect,
        CornerRadius::same(16),
        token_color(pal.surface_elevated),
        Stroke::new(1.0_f32, token_color(pal.border_strong)),
        egui::StrokeKind::Inside,
    );
    if is_dark() {
        top_highlight(p, dock_rect, 16.0, 26);
    }

    let mut clicked = None;
    for (i, (icon, tip, active)) in items.iter().enumerate() {
        let sc = state.scales[i].value;
        let sz = base_slot * sc;
        let lift = (sc - 1.0) * 18.0;
        let center = pos2(centers[i], dock_rect.center().y - lift);
        let item_rect = Rect::from_center_size(center, Vec2::splat(sz));
        let resp = ui.interact(item_rect, id.with(("dock_item", i)), Sense::click());
        let fill = if *active {
            accent_color().gamma_multiply(0.22)
        } else if resp.hovered() {
            token_color(pal.surface_secondary)
        } else {
            Color32::TRANSPARENT
        };
        let bd = if *active {
            accent_color().gamma_multiply(0.50)
        } else if resp.hovered() {
            token_color(pal.border_subtle)
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            p.rect(
                item_rect,
                CornerRadius::same(12),
                fill,
                Stroke::new(1.0_f32, bd),
                egui::StrokeKind::Inside,
            );
        }
        let icon_fg = if *active { accent_color() } else { text_primary() };
        paint_icon(p, Rect::from_center_size(center, Vec2::splat(18.0 * sc)), *icon, icon_fg);
        if *active {
            p.circle_filled(pos2(centers[i], dock_rect.bottom() - 4.0), 2.0, accent_color());
        }
        if resp.on_hover_text(*tip).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Nexus UI Slosh / Wake Slider with spring-lagged fill and tactile thumb expansion.
#[allow(dead_code)]
pub fn slosh_slider_demo(
    ui: &mut Ui,
    id: Id,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);
    let pal = design_palette();
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);

    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 28.0), Sense::click_and_drag());
    let mut changed = false;
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let pad = 10.0;
        let t = ((pos.x - (rect.left() + pad)) / (rect.width() - pad * 2.0).max(1.0)).clamp(0.0, 1.0);
        let next = min + t * span;
        if (next - *value).abs() > 1e-5 {
            *value = next;
            changed = true;
        }
    }
    let norm = ((*value - min) / span).clamp(0.0, 1.0);
    let mut st = ui
        .ctx()
        .data_mut(|d| d.get_temp::<SloshSliderState>(id).unwrap_or_else(|| SloshSliderState::new(norm)));
    if st.step(norm, resp.dragged(), resp.hovered(), dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, st));

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let pad = 10.0;
        let track_y = rect.center().y;
        let track_l = rect.left() + pad;
        let track_r = rect.right() - pad;
        let track_w = (track_r - track_l).max(1.0);
        let track_rect = Rect::from_min_max(pos2(track_l, track_y - 3.0), pos2(track_r, track_y + 3.0));
        p.rect(
            track_rect,
            CornerRadius::same(4),
            token_color(pal.surface_secondary),
            Stroke::new(1.0_f32, token_color(pal.border_subtle)),
            egui::StrokeKind::Inside,
        );
        let fill_x = track_l + track_w * st.value.value.clamp(0.0, 1.0);
        let wake_h = (3.0 + st.wake_tilt.value.abs() * 1.6).min(5.0);
        let fill_rect = Rect::from_min_max(pos2(track_l, track_y - wake_h), pos2(fill_x.max(track_l + 4.0), track_y + wake_h));
        p.rect_filled(fill_rect, CornerRadius::same(4), accent_color());

        let thumb_r = 7.5 * st.thumb_scale.value;
        let thumb_c = pos2(fill_x, track_y);
        p.circle_filled(thumb_c, thumb_r, Color32::WHITE);
        p.circle_stroke(thumb_c, thumb_r, Stroke::new(1.2_f32, accent_color().gamma_multiply(0.85)));
    }
    changed
}

/// Honest UI explicit status indicator badge (never fabricates loading or optimistic state).
#[allow(dead_code)]
pub fn status_badge(ui: &mut Ui, status: ControlStatus, label: &str) {
    let pal = design_palette();
    let col = match status {
        ControlStatus::Idle => text_secondary(),
        ControlStatus::Loading => accent_color(),
        ControlStatus::Success => token_color(pal.success),
        ControlStatus::Error => token_color(pal.danger),
    };
    let reduced = motion_pref(ui) != MotionPreference::Full;
    let pulse = if status == ControlStatus::Loading && !reduced {
        request_repaint_tier(RepaintTier::ClockOrSpinner);
        let t = ui.ctx().input(|i| i.time) as f32;
        0.55 + 0.45 * (t * 4.2).sin().abs()
    } else {
        1.0
    };
    Frame::new()
        .fill(col.gamma_multiply(if is_dark() { 0.14 } else { 0.10 }))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 2))
        .stroke(Stroke::new(1.0_f32, col.gamma_multiply(0.32)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                if status == ControlStatus::Loading && !reduced {
                    ui.painter().circle_filled(dot_r.center(), 4.2, col.gamma_multiply(0.24 * pulse));
                }
                ui.painter().circle_filled(dot_r.center(), 3.0, col.gamma_multiply(pulse));
                ui.label(RichText::new(label).size(11.5).family(mono_family()).color(col));
            });
        });
}

/// BoardUI interactive Breadcrumb trail. Returns clicked crumb index, if any.
#[allow(dead_code)]
pub fn breadcrumb(ui: &mut Ui, segments: &[&str]) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let last = segments.len().saturating_sub(1);
        for (i, seg) in segments.iter().enumerate() {
            let is_last = i == last;
            let text_col = if is_last { text_primary() } else { text_muted() };
            let resp = ui.add(
                egui::Label::new(
                    RichText::new(*seg)
                        .size(12.5)
                        .family(if is_last { semibold_family() } else { egui::FontFamily::Proportional })
                        .color(text_col),
                )
                .sense(if is_last { Sense::hover() } else { Sense::click() }),
            );
            if !is_last && resp.clicked() {
                clicked = Some(i);
            }
            if !is_last {
                let (cr, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                paint_icon(ui.painter(), cr, IconKind::ChevronRight, text_muted());
            }
        }
    });
    clicked
}

/// BoardUI "Close Button — the little ×, done properly": tactile 28×28 vector close trigger.
pub fn close_button(ui: &mut Ui, id_salt: impl std::hash::Hash, tip: &str) -> Response {
    button(ui, id_salt, Some(IconKind::Close), "", ButtonVariant::Ghost, ButtonSize::Sm.height_px())
        .on_hover_text(tip)
}

/// BoardUI square icon-only button (`Icon Button`) with 1 px hairline and tactile press.
#[allow(dead_code)]
pub fn icon_button(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    icon: IconKind,
    active: bool,
    size: ButtonSize,
    tip: &str,
) -> Response {
    let variant = if active { ButtonVariant::Primary } else { ButtonVariant::Secondary };
    button(ui, id_salt, Some(icon), "", variant, size.height_px()).on_hover_text(tip)
}

/// BoardUI single or centered-label content divider (`Divider`).
pub fn divider(ui: &mut Ui, label: Option<&str>) {
    let h = if label.is_some() { 18.0 } else { 8.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let y = rect.center().y;
    let p = ui.painter();
    let stroke = Stroke::new(1.0_f32, border_subtle());
    if let Some(txt) = label.filter(|s| !s.is_empty()) {
        let font = FontId::proportional(11.0);
        let tw = p.layout_no_wrap(txt.to_owned(), font.clone(), text_muted()).size().x;
        let gap = tw * 0.5 + 10.0;
        let cx = rect.center().x;
        if cx - gap > rect.left() {
            p.line_segment([pos2(rect.left(), y), pos2(cx - gap, y)], stroke);
        }
        if cx + gap < rect.right() {
            p.line_segment([pos2(cx + gap, y), pos2(rect.right(), y)], stroke);
        }
        p.text(rect.center(), Align2::CENTER_CENTER, txt, font, text_muted());
    } else {
        p.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke);
    }
}

/// BoardUI / Honest UI Meter with explicit threshold color (neutral -> warning -> danger).
#[allow(dead_code)]
pub fn meter(ui: &mut Ui, label: &str, value_label: &str, fraction: f32) {
    let pal = design_palette();
    let f = fraction.clamp(0.0, 1.0);
    let fill_col = if f >= 0.90 {
        token_color(pal.danger)
    } else if f >= 0.75 {
        token_color(pal.warning)
    } else {
        accent_color()
    };
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            ui.label(RichText::new(label).size(12.0).color(text_secondary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(value_label).size(11.5).family(mono_family()).color(text_primary()));
            });
        });
        stage_bar(ui, &[(f, fill_col), ((1.0 - f).max(0.0), border_subtle())], 6.0);
    });
}

/// Honest UI explicit Task Row (Completed / Running / Failed with retry / Queued).
#[allow(dead_code)]
pub fn task_row(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    status: ControlStatus,
    detail: Option<&str>,
) -> bool {
    let pal = design_palette();
    let mut retry_clicked = false;
    let (dot_col, status_txt) = match status {
        ControlStatus::Idle => (text_muted(), "Queued"),
        ControlStatus::Loading => (accent_color(), "Running"),
        ControlStatus::Success => (token_color(pal.success), "Done"),
        ControlStatus::Error => (token_color(pal.danger), "Failed"),
    };
    Frame::new()
        .fill(token_color(pal.surface_primary))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_filled(dr.center(), 3.5, dot_col);
                ui.label(RichText::new(title).size(13.0).color(text_primary()));
                if let Some(d) = detail {
                    ui.label(RichText::new(d).size(11.5).color(text_muted()));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if status == ControlStatus::Error
                        && button(ui, ("retry", id_salt), None, "Try again", ButtonVariant::Secondary, 24.0).clicked()
                    {
                        retry_clicked = true;
                    }
                    ui.label(RichText::new(status_txt).size(11.0).family(mono_family()).color(dot_col));
                });
            });
        });
    retry_clicked
}

/// BoardUI Dropzone (`Drag and drop to upload or select`) with hover/active accent hairline.
#[allow(dead_code)]
pub fn dropzone(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    headline: &str,
    hint: &str,
    dragging_over: bool,
) -> Response {
    let pal = design_palette();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(180.0), 88.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let active = dragging_over || resp.hovered();
        let dz_id = ui.id().with(id_salt);
        let glow = ui_motion::hover_fade(ui.ctx(), dz_id.with("glow"), active);
        let sc = ui_motion::press_scale(ui.ctx(), dz_id.with("prs"), resp.is_pointer_button_down_on(), false);
        let body = rect.scale_from_center(sc);
        let base_bg = token_color(pal.surface_secondary).lerp_to_gamma(token_color(pal.surface_elevated), glow);
        let bg = if dragging_over {
            base_bg.lerp_to_gamma(accent_color(), 0.14)
        } else {
            base_bg
        };
        let bd = token_color(pal.border_strong).lerp_to_gamma(accent_color(), if dragging_over { 0.85 } else { 0.45 * glow });
        let p = ui.painter();
        paint_nsm_surface(p, body, 12, bg, bd, (14.0 + 14.0 * glow) as u8, resp.has_focus());
        let ir = Rect::from_center_size(pos2(body.center().x, body.top() + 26.0), Vec2::splat(20.0));
        paint_icon(p, ir, IconKind::Import, text_secondary().lerp_to_gamma(accent_color(), glow));
        p.text(
            pos2(body.center().x, body.top() + 50.0),
            Align2::CENTER_CENTER,
            headline,
            FontId::new(13.0, semibold_family()),
            text_primary(),
        );
        p.text(
            pos2(body.center().x, body.top() + 68.0),
            Align2::CENTER_CENTER,
            hint,
            FontId::proportional(11.5),
            text_muted(),
        );
    }
    resp
}

/// Nexus UI Animated Odometer Countdown (`MM:SS` or `HH:MM:SS` with spring digit roll).
#[allow(dead_code)]
pub fn odometer(
    ui: &mut Ui,
    id: Id,
    total_secs: u64,
    show_hours: bool,
    font_size: f32,
) {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<OdometerClockState>(id).unwrap_or_else(|| OdometerClockState::new(total_secs)));
    if state.step(total_secs, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let start = if show_hours { 0 } else { 2 };
    let font = FontId::new(font_size, mono_family());
    let cell_w = (font_size * 0.72).max(14.0);
    let cell_h = (font_size * 1.35).max(24.0);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for i in start..6 {
            if i > start && i % 2 == 0 {
                ui.label(RichText::new(":").font(font.clone()).color(text_muted()));
            }
            let (rect, _) = ui.allocate_exact_size(vec2(cell_w, cell_h), Sense::hover());
            let p = ui.painter();
            p.rect(
                rect,
                CornerRadius::same(4),
                token_color(pal.surface_secondary),
                Stroke::new(1.0_f32, token_color(pal.border_subtle)),
                egui::StrokeKind::Inside,
            );
            let v = state.digits[i].value.clamp(0.0, 9.0);
            let d_lo = v.floor() as u8;
            let frac = v - v.floor();
            let clip = p.with_clip_rect(rect);
            let mut buf = [b'0' + d_lo];
            let s_lo = std::str::from_utf8(&buf).unwrap_or("0");
            clip.text(
                pos2(rect.center().x, rect.center().y - frac * cell_h),
                Align2::CENTER_CENTER,
                s_lo,
                font.clone(),
                text_primary(),
            );
            if frac > 0.02 {
                buf[0] = b'0' + ((d_lo + 1) % 10);
                let s_hi = std::str::from_utf8(&buf).unwrap_or("0");
                clip.text(
                    pos2(rect.center().x, rect.center().y + (1.0 - frac) * cell_h),
                    Align2::CENTER_CENTER,
                    s_hi,
                    font.clone(),
                    text_primary(),
                );
            }
        }
    });
}

/// Kokonut UI Onboarding Checklist header with spring progress ring.
#[allow(dead_code)]
pub fn checklist_ring(ui: &mut Ui, id: Id, title: &str, done: usize, total: usize) {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let init = if total == 0 { 1.0 } else { done.min(total) as f32 / total as f32 };
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<ChecklistRingState>(id).unwrap_or_else(|| ChecklistRingState::new(init)));
    if state.step(done, total, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        super::widgets::progress_ring(ui, state.progress.value.clamp(0.0, 1.0), 22.0, accent_color());
        ui.label(RichText::new(title).size(13.5).family(semibold_family()).color(text_primary()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            {
                use std::fmt::Write as _;
                let mut rbuf = StackBuf::<32>::new();
                let _ = write!(rbuf, "{done}/{total}");
                ui.label(
                    RichText::new(rbuf.as_str())
                        .size(11.5)
                        .family(mono_family())
                        .color(text_muted()),
                );
            }
        });
    });
}

/// Kokonut UI floating Unsaved Changes bar (`N unsaved changes · Revert · Save changes`).
/// Returns `Some(true)` on Save, `Some(false)` on Revert.
#[allow(dead_code)]
pub fn unsaved_bar(ui: &mut Ui, id_salt: impl std::hash::Hash, edited_count: usize) -> Option<bool> {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let sp_id = ui.id().with((&id_salt, "nsm_unsaved_reveal"));
    let mut reveal = ui.ctx().data_mut(|d| {
        d.get_temp::<SpringState>(sp_id)
            .unwrap_or_else(|| SpringState::at(if edited_count > 0 { 1.0 } else { 0.0 }))
    });
    if reveal.step(if edited_count > 0 { 1.0 } else { 0.0 }, SpringSpec::QUICK, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(sp_id, reveal));
    let vis = reveal.value.clamp(0.0, 1.0);
    if edited_count == 0 && vis < 0.02 {
        return None;
    }

    let pal = design_palette();
    let mut action = None;
    ui.scope(|ui| {
        ui.set_opacity(vis);
        let resp = Frame::new()
            .fill(token_color(pal.surface_elevated))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(12, 8))
            .stroke(Stroke::new(1.0_f32, token_color(pal.border_strong)))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    use std::fmt::Write as _;
                    let mut ubuf = StackBuf::<40>::new();
                    let label = if edited_count == 1 {
                        "1 unsaved change"
                    } else {
                        let _ = write!(ubuf, "{edited_count} unsaved changes");
                        ubuf.as_str()
                    };
                    status_badge(ui, ControlStatus::Idle, label);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if button(ui, (&id_salt, "save"), None, "Save changes", ButtonVariant::Primary, 28.0).clicked() {
                            action = Some(true);
                        }
                        if button(ui, (&id_salt, "revert"), None, "Revert", ButtonVariant::Ghost, 28.0).clicked() {
                            action = Some(false);
                        }
                    });
                });
            });
        if is_dark() {
            top_highlight(ui.painter(), resp.response.rect, 12.0, (24.0 * vis) as u8);
        }
    });
    action
}

/// BoardUI Command Palette keyboard shortcut legend footer (`↑↓ Navigate · ↵ Run · Esc Close`).
pub fn command_palette_footer(ui: &mut Ui, result_count: usize) {
    ui.add_space(4.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(
        egui::Rangef::new(r.left(), r.right()),
        ui.cursor().top(),
        Stroke::new(1.0_f32, border_subtle()),
    );
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        keycap(ui, "↑↓");
        ui.label(RichText::new("Navigate").size(11.0).color(text_muted()));
        ui.add_space(4.0);
        keycap(ui, "↵");
        ui.label(RichText::new("Run").size(11.0).color(text_muted()));
        ui.add_space(4.0);
        keycap(ui, "ESC");
        ui.label(RichText::new("Close").size(11.0).color(text_muted()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            {
                use std::fmt::Write as _;
                let mut ibuf = StackBuf::<24>::new();
                let _ = write!(ibuf, "{result_count} items");
                ui.label(
                    RichText::new(ibuf.as_str())
                        .size(10.5)
                        .family(mono_family())
                        .color(text_muted()),
                );
            }
        });
    });
}

/// Unified spring-driven sliding pill tabs (swipe + click + keyboard Left/Right + specular catchlight).
#[inline]
pub fn tabs(ui: &mut Ui, id: Id, selected: &mut usize, labels: &[&str]) -> bool {
    kokonut::smooth_tab(ui, id, selected, labels)
}

pub fn tabs_compact(ui: &mut Ui, id: Id, selected: &mut usize, labels: &[&str], max_width: f32) -> bool {
    kokonut::smooth_tab_compact(ui, id, selected, labels, max_width)
}

/// Unified press-and-hold confirmation button for destructive actions.
#[inline]
pub fn hold_button(ui: &mut Ui, id: Id, label: &str, fill_color: Color32) -> bool {
    kokonut::hold_button(ui, id, label, fill_color)
}

/// Unified rounded shortcut keycap (`[Ctrl+K]`, `[ESC]`, `[↵]`).
#[inline]
pub fn keycap(ui: &mut Ui, text: &str) {
    kokonut::keycap_badge(ui, text);
}

/// Unified dynamic text transition readout (morph / decode, zero-allocation steady state).
#[inline]
pub fn dynamic_text(
    ui: &mut Ui,
    id: Id,
    text: &str,
    mode: DynamicTextMode,
    font_size: f32,
    color: Color32,
) {
    kokonut::dynamic_text(ui, id, text, mode, font_size, color);
}

/// Unified truthful background activity ticker (`Syncing...`, `Indexing...`) — zero AI branding.
#[inline]
pub fn status_ticker(ui: &mut Ui, id: Id, messages: &[&'static str], show_elapsed: bool) {
    kokonut::ai_text_loading(ui, id, messages, show_elapsed);
}

/// Unified concentric multi-ring activity gauge.
#[inline]
pub fn activity_ring(ui: &mut Ui, id: Id, targets: [f32; 3], diameter: f32) {
    kokonut::apple_activity_ring(ui, id, targets, diameter);
}

/// Unified interactive spread page-flip reading viewer.
#[inline]
pub fn page_flip(ui: &mut Ui, id: Id, pages: &[&str], current_spread: &mut usize) {
    kokonut::page_flip_book(ui, id, pages, current_spread);
}

/// Unified shared refractive Liquid Slider (keyboard arrows/Home/End + logarithmic + step support).
#[allow(dead_code)]
#[inline]
pub fn slider<'a, T: egui::emath::Numeric>(
    value: &'a mut T,
    range: std::ops::RangeInclusive<T>,
) -> super::widgets::LiquidSlider<'a, T> {
    super::widgets::LiquidSlider::new(value, range)
}

/// Unified shared Liquid Switch for immediate-effect settings.
#[allow(dead_code)]
#[inline]
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    super::widgets::switch(ui, on)
}

/// An editable date with a month popover. Existing text remains editable and is
/// preserved when the calendar is dismissed.
pub fn date_field(ui: &mut Ui, id: Id, label: &str, value: &mut String) -> bool {
    use chrono::{Datelike, Days, Local, Months, NaiveDate};

    let mut changed = false;
    ui.push_id(id, |ui| {
        ui.horizontal(|ui| {
            let today = Local::now().date_naive();
            let selected = NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok();
            let day_focus_id = id.with("focus_calendar_day");
            let calendar = ui.menu_button("Calendar", |ui| {
                let month_id = id.with("visible_month");
                let initial = selected.unwrap_or(today);
                let Some(initial_month) = initial.with_day(1) else { return };
                let mut month = ui.data(|data| data.get_temp::<NaiveDate>(month_id))
                    .unwrap_or(initial_month);
                ui.set_min_width(244.0);
                ui.horizontal(|ui| {
                    let prev = button(ui, id.with("previous_month"), Some(IconKind::ChevronLeft), "",
                        ButtonVariant::Ghost, 28.0).on_hover_text("Previous month");
                    let next = button(ui, id.with("next_month"), Some(IconKind::ChevronRight), "",
                        ButtonVariant::Ghost, 28.0).on_hover_text("Next month");
                    if prev.clicked() && let Some(date) = month.checked_sub_months(Months::new(1)) {
                        month = date;
                    }
                    if next.clicked() && let Some(date) = month.checked_add_months(Months::new(1)) {
                        month = date;
                    }
                    {
                        use std::fmt::Write as _;
                        let mut mb = StackBuf::<32>::new();
                        let _ = write!(mb, "{}", month.format("%B %Y"));
                        ui.label(RichText::new(mb.as_str()).strong());
                    }
                });
                ui.data_mut(|data| data.insert_temp(month_id, month));
                let focus_day = ui.data_mut(|data| {
                    let day = data.get_temp::<NaiveDate>(day_focus_id);
                    data.remove::<NaiveDate>(day_focus_id);
                    day
                });

                let leading = i64::from(month.weekday().num_days_from_monday());
                egui::Grid::new(id.with("month_grid"))
                    .spacing(vec2(4.0, 4.0))
                    .show(ui, |ui| {
                        for weekday in ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"] {
                            ui.label(RichText::new(weekday).size(10.0).color(text_muted()));
                        }
                        ui.end_row();
                        for row in 0..6 {
                            for column in 0..7 {
                                let offset = row * 7 + column - leading;
                                let day = (offset >= 0)
                                    .then(|| month.checked_add_days(Days::new(offset as u64)))
                                    .flatten()
                                    .filter(|day| day.month() == month.month());
                                if let Some(day) = day {
                                    let variant = if selected == Some(day) {
                                        ButtonVariant::Primary
                                    } else if day == today {
                                        ButtonVariant::Secondary
                                    } else {
                                        ButtonVariant::Ghost
                                    };
                                    let mut day_buf = StackBuf::<4>::new();
                                    {
                                        use std::fmt::Write as _;
                                        let _ = write!(day_buf, "{}", day.day());
                                    }
                                    let response = button(ui, (id, day), None, day_buf.as_str(),
                                        variant, 28.0).on_hover_ui(|ui| {
                                        use std::fmt::Write as _;
                                        let mut db = StackBuf::<16>::new();
                                        let _ = write!(db, "{:04}-{:02}-{:02}", day.year(), day.month(), day.day());
                                        ui.label(db.as_str());
                                    });
                                    if focus_day == Some(day) {
                                        response.request_focus();
                                    }
                                    if response.has_focus() {
                                        use egui::{Key, Modifiers};
                                        let navigation = ui.input_mut(|i| {
                                            if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                                                day.checked_sub_days(Days::new(1))
                                            } else if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                                                day.checked_add_days(Days::new(1))
                                            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                                                day.checked_sub_days(Days::new(7))
                                            } else if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                                                day.checked_add_days(Days::new(7))
                                            } else if i.consume_key(Modifiers::NONE, Key::PageUp) {
                                                day.checked_sub_months(Months::new(1))
                                            } else if i.consume_key(Modifiers::NONE, Key::PageDown) {
                                                day.checked_add_months(Months::new(1))
                                            } else {
                                                None
                                            }
                                        });
                                        if let Some(target) = navigation && let Some(next_month) = target.with_day(1) {
                                            ui.data_mut(|data| {
                                                data.insert_temp(day_focus_id, target);
                                                data.insert_temp(month_id, next_month);
                                            });
                                            ui.ctx().request_repaint();
                                        }
                                    }
                                    if response.clicked() {
                                        use std::fmt::Write as _;
                                        let mut db = StackBuf::<16>::new();
                                        let _ = write!(db, "{:04}-{:02}-{:02}", day.year(), day.month(), day.day());
                                        changed = value.as_str() != db.as_str();
                                        if changed {
                                            value.clear();
                                            value.push_str(db.as_str());
                                        }
                                        ui.close_menu();
                                    }
                                } else {
                                    ui.allocate_space(vec2(28.0, 28.0));
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
            if calendar.response.clicked() {
                let month_id = id.with("visible_month");
                let initial = selected.unwrap_or(today);
                if let Some(month) = initial.with_day(1) {
                    ui.data_mut(|data| {
                        data.insert_temp(month_id, month);
                        data.insert_temp(day_focus_id, initial);
                    });
                }
            }
            let input = ui.add(egui::TextEdit::singleline(value)
                .hint_text("YYYY-MM-DD")
                .desired_width(ui.available_width().clamp(32.0, 96.0)));
            input.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label));
            changed |= input.changed();
            let invalid = !value.trim().is_empty()
                && NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").is_err();
            if invalid {
                input.on_hover_text("Enter a valid date in YYYY-MM-DD format.");
            }
        });
    });
    changed
}

/// Notebook pagination with a stretchable selection, pointer scrub, and a bounded release fling.
pub fn pagination(ui: &mut Ui, id: Id, current: usize, total: usize) -> Option<usize> {
    if total < 2 {
        return None;
    }
    let current = current.clamp(1, total);
    let compact = ui.available_width() < 272.0;
    let count = if ui.available_width() >= 176.0 { 5 } else { 3 };
    let count = count.min(total);
    let first = current.saturating_sub(count / 2).clamp(1, total - count + 1);
    let mut chosen = None;
    ui.push_id(id, |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.add_enabled_ui(current > 1, |ui| {
                button(ui, id.with("previous"), Some(IconKind::ChevronLeft), "",
                    ButtonVariant::Ghost, 28.0).on_hover_text("Previous page")
            }).inner.clicked() {
                chosen = Some(current - 1);
            }

            let cell = if compact { 20.0 } else { 36.0 };
            let (track, response) = ui.allocate_exact_size(vec2(cell * count as f32, 32.0), Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, ui.is_enabled(),
                format!("Page {current} of {total}")));
            let drag_id = id.with("scrub");
            let mut scrub = ui.data(|data| data.get_temp::<(f32, f32)>(drag_id));
            if response.dragged() {
                let delta = response.drag_delta().x / cell;
                let last = scrub.unwrap_or((0.0, 0.0));
                scrub = Some((delta, ((delta - last.0) / frame_dt(ui)).clamp(-20.0, 20.0)));
            }
            if response.drag_stopped() {
                if let Some((offset, velocity)) = scrub.take() {
                    let travel = offset + (velocity * 0.08).clamp(-2.0, 2.0);
                    chosen = Some((current as f32 + travel).round() as usize).map(|page| page.clamp(1, total));
                }
            } else if response.clicked() && let Some(point) = response.interact_pointer_pos() {
                let index = ((point.x - track.left()) / cell).floor() as usize;
                chosen = Some(first + index.min(count - 1));
            }
            ui.data_mut(|data| {
                if let Some(scrub) = scrub {
                    data.insert_temp(drag_id, scrub);
                } else {
                    data.remove::<(f32, f32)>(drag_id);
                }
            });
            if response.has_focus() {
                use egui::{Key, Modifiers};
                let key_target = ui.input_mut(|input| {
                    if input.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                        Some(current.saturating_sub(1).max(1))
                    } else if input.consume_key(Modifiers::NONE, Key::ArrowRight) {
                        Some(current.saturating_add(1).min(total))
                    } else if input.consume_key(Modifiers::NONE, Key::Home) {
                        Some(1)
                    } else if input.consume_key(Modifiers::NONE, Key::End) {
                        Some(total)
                    } else {
                        None
                    }
                });
                chosen = key_target.or(chosen);
            }
            let (position, flow) = if let Some((offset, velocity)) = scrub {
                ((current as f32 + offset).clamp(first as f32 - 0.15, (first + count - 1) as f32 + 0.15), velocity)
            } else {
                (chosen.unwrap_or(current) as f32, 0.0)
            };
            let spring_id = id.with("liquid_edges");
            let mut edges = ui.data(|data| data.get_temp::<(SpringState, SpringState)>(spring_id))
                .unwrap_or((SpringState::at(current as f32 - 0.41), SpringState::at(current as f32 + 0.41)));
            let dt = frame_dt(ui);
            let pref = motion_pref(ui);
            let trailing = (flow * 0.028).clamp(-0.38, 0.38);
            let left = edges.0.step(position - 0.41 + trailing.min(0.0), SpringSpec::QUICK, dt, pref);
            let right = edges.1.step(position + 0.41 + trailing.max(0.0), SpringSpec::QUICK, dt, pref);
            if left || right {
                request_repaint_tier(RepaintTier::Continuous);
            }
            ui.data_mut(|data| data.insert_temp(spring_id, edges));
            let x = |page: f32| track.left() + (page - first as f32 + 0.5) * cell;
            let painter = ui.painter();
            paint_nsm_surface(painter, track, 12, fill_control(), border_subtle(), 16, response.has_focus());
            let blob = Rect::from_min_max(
                pos2(x(edges.0.value.min(edges.1.value)), track.top() + 3.0),
                pos2(x(edges.0.value.max(edges.1.value)), track.bottom() - 3.0),
            ).intersect(track.shrink(2.0));
            if blob.is_positive() {
                painter.rect_filled(blob, 12.0, accent_color());
            }
            for page in first..first + count {
                let location = pos2(x(page as f32), track.center().y);
                let color = if blob.contains(location) { Color32::WHITE } else { text_primary() };
                if compact {
                    painter.circle_filled(location, 2.5, color);
                } else {
                    use std::fmt::Write as _;
                    let mut pbuf = StackBuf::<16>::new();
                    let _ = write!(pbuf, "{page}");
                    painter.text(location, Align2::CENTER_CENTER, pbuf.as_str(),
                        role_font(TypeRole::MonoCaption), color);
                }
            }
            if ui.add_enabled_ui(current < total, |ui| {
                button(ui, id.with("next"), Some(IconKind::ChevronRight), "",
                    ButtonVariant::Ghost, 28.0).on_hover_text("Next page")
            }).inner.clicked() {
                chosen = Some(current + 1);
            }
        });
    });
    chosen
}

/// Resize a split workspace with pointer drag or focused keyboard controls.
pub fn splitter(ui: &mut Ui, id: Id, rect: Rect, top_to_bottom: bool, span: f32, ratio: &mut f32) {
    let extra = if top_to_bottom { vec2(0.0, 4.0) } else { vec2(4.0, 0.0) };
    let response = ui.interact(rect.expand2(extra), id, Sense::click_and_drag());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Slider, ui.is_enabled(), "Resize split view")
    });
    let engaged = response.hovered() || response.dragged();
    if engaged {
        ui.ctx().set_cursor_icon(if top_to_bottom {
            egui::CursorIcon::ResizeVertical
        } else {
            egui::CursorIcon::ResizeHorizontal
        });
    }
    if response.double_clicked() {
        *ratio = 0.5;
    } else if response.dragged() {
        let delta = response.drag_delta();
        let offset = if top_to_bottom { delta.y } else { delta.x };
        *ratio = (*ratio + offset / span.max(1.0)).clamp(0.15, 0.85);
    }
    if response.has_focus() {
        let (decrease, increase) = if top_to_bottom {
            (egui::Key::ArrowUp, egui::Key::ArrowDown)
        } else {
            (egui::Key::ArrowLeft, egui::Key::ArrowRight)
        };
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, decrease) {
                *ratio = (*ratio - 0.025).max(0.15);
            }
            if input.consume_key(egui::Modifiers::NONE, increase) {
                *ratio = (*ratio + 0.025).min(0.85);
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
                *ratio = 0.15;
            }
            if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
                *ratio = 0.85;
            }
        });
    }

    let target = if response.dragged() { 1.0 } else if engaged || response.has_focus() { 0.55 } else { 0.0 };
    let spring_id = id.with("grip_spring");
    let mut spring = ui.data(|data| data.get_temp::<SpringState>(spring_id))
        .unwrap_or_else(|| SpringState::at(0.0));
    if spring.step(target, SpringSpec::QUICK, frame_dt(ui), motion_pref(ui)) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.data_mut(|data| data.insert_temp(spring_id, spring));
    let intensity = spring.value.clamp(0.0, 1.0);
    let length = 26.0 + 20.0 * intensity;
    let width = 3.0 + 2.0 * intensity;
    let grip = Rect::from_center_size(rect.center(),
        if top_to_bottom { vec2(length, width) } else { vec2(width, length) });
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, border_subtle());
    painter.rect_filled(grip, 4.0, text_muted().lerp_to_gamma(accent_color(), intensity));
    if response.has_focus() {
        paint_nsm_focus_ring(painter, grip, 4.0);
    }
}

// =================================================================================================
// Complete Unified NSM UI Desktop Control Library (Honest + BoardUI + Nexus + Kokonut Parity)
// =================================================================================================

#[allow(dead_code)]
pub fn alert_banner(ui: &mut Ui, id_salt: impl std::hash::Hash, status: ControlStatus, title: &str, detail: &str, dismissible: bool) -> bool {
    let pal = design_palette();
    let accent = match status {
        ControlStatus::Idle => text_secondary(),
        ControlStatus::Loading => accent_color(),
        ControlStatus::Success => token_color(pal.success),
        ControlStatus::Error => token_color(pal.danger),
    };
    let mut dismissed = false;
    Frame::new()
        .fill(accent.gamma_multiply(if is_dark() { 0.12 } else { 0.08 }))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, accent.gamma_multiply(0.35)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).size(12.5).family(semibold_family()).color(text_primary()));
                    if !detail.is_empty() { ui.label(RichText::new(detail).size(11.5).color(text_secondary())); }
                });
                if dismissible {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if close_button(ui, ("alert_dismiss", id_salt), "Dismiss").clicked() { dismissed = true; }
                    });
                }
            });
        });
    dismissed
}

#[allow(dead_code)]
pub fn aspect_ratio<R>(ui: &mut Ui, width: f32, aspect_w_over_h: f32, add: impl FnOnce(&mut Ui, Rect) -> R) -> R {
    let w = width.max(24.0);
    let h = (w / aspect_w_over_h.max(0.1)).max(24.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| add(ui, rect)).inner
}

#[allow(dead_code)]
pub fn checkbox(ui: &mut Ui, id_salt: impl std::hash::Hash, checked: &mut bool, label: &str) -> Response {
    let pal = design_palette();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, mut r) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *checked, label));
        if r.clicked() || (r.has_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space))) {
            *checked = !*checked;
            r.mark_changed();
        }
        if ui.is_rect_visible(rect) {
            let cid = ui.id().with((&id_salt, "nsm_chk_sp"));
            let mut sp = ui.ctx().data_mut(|d| {
                d.get_temp::<SpringState>(cid)
                    .unwrap_or_else(|| SpringState::at(if *checked { 1.0 } else { 0.0 }))
            });
            if sp.step(if *checked { 1.0 } else { 0.0 }, SpringSpec::QUICK, frame_dt(ui), motion_pref(ui)) {
                request_repaint_tier(RepaintTier::Continuous);
            }
            ui.ctx().data_mut(|d| d.insert_temp(cid, sp));
            let k = sp.value.clamp(0.0, 1.0);
            let sc = ui_motion::press_scale(ui.ctx(), cid.with("prs"), r.is_pointer_button_down_on(), false);
            let body = rect.scale_from_center(sc);
            let p = ui.painter();
            let bg = token_color(pal.surface_secondary).lerp_to_gamma(accent_color(), k);
            let bd = token_color(pal.border_strong).lerp_to_gamma(accent_color(), k);
            paint_nsm_surface(p, body, 4, bg, bd, (24.0 * k) as u8, r.has_focus());
            if k > 0.15 {
                let icon_r = body.shrink(3.0).scale_from_center(0.65 + 0.35 * k);
                paint_icon(p, icon_r, IconKind::Check, Color32::WHITE.gamma_multiply(k));
            }
        }
        if !label.is_empty() && ui.add(egui::Label::new(RichText::new(label).size(12.5).color(text_primary())).sense(Sense::click())).clicked() {
            *checked = !*checked;
            r.mark_changed();
        }
        let _ = id_salt;
        r
    }).inner
}

#[allow(dead_code)]
pub fn radio_group<T: Copy + PartialEq>(ui: &mut Ui, id_salt: impl std::hash::Hash, value: &mut T, options: &[(T, &str, &str)]) -> bool {
    if options.is_empty() { return false; }
    let pal = design_palette();
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (i, &(opt_val, title, desc)) in options.iter().enumerate() {
                let selected = *value == opt_val;
                let resp = Frame::new()
                    .fill(if selected { sidebar_active() } else { token_color(pal.surface_primary) })
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, if selected { accent_color().gamma_multiply(0.55) } else { token_color(pal.border_subtle) }))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                            ui.painter().circle_stroke(dot_r.center(), 7.0, Stroke::new(1.5_f32, if selected { accent_color() } else { token_color(pal.border_strong) }));
                            if selected { ui.painter().circle_filled(dot_r.center(), 3.8, accent_color()); }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(title).size(12.5).family(if selected { semibold_family() } else { egui::FontFamily::Proportional }).color(text_primary()));
                                if !desc.is_empty() { ui.label(RichText::new(desc).size(11.0).color(text_muted())); }
                            });
                        });
                    }).response.interact(Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, ui.is_enabled(), selected, title));
                if resp.has_focus() {
                    paint_nsm_focus_ring(ui.painter(), resp.rect, 8.0);
                    ui.input_mut(|inp| {
                        if inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) { *value = options[(i + 1) % options.len()].0; changed = true; }
                        else if inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) { *value = options[if i == 0 { options.len() - 1 } else { i - 1 }].0; changed = true; }
                    });
                }
                if resp.clicked() && !selected { *value = opt_val; changed = true; }
            }
        });
    });
    changed
}

#[allow(dead_code)]
pub fn number_field(ui: &mut Ui, id_salt: impl std::hash::Hash, value: &mut f32, range: std::ops::RangeInclusive<f32>, step: f32, suffix: &str) -> bool {
    let (min, max) = (*range.start(), *range.end());
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.add_enabled_ui(*value > min + 1e-4, |ui| button(ui, "dec", Some(IconKind::Minus), "", ButtonVariant::Secondary, 28.0).on_hover_text("Decrease")).inner.clicked() {
                *value = (*value - step).clamp(min, max); changed = true;
            }
            {
                use std::fmt::Write as _;
                let mut nb = StackBuf::<24>::new();
                if (step - step.round()).abs() < 1e-4 { let _ = write!(nb, "{:.0}{suffix}", *value); } else { let _ = write!(nb, "{:.1}{suffix}", *value); }
                let (vr, vresp) = ui.allocate_exact_size(vec2(64.0, 28.0), Sense::click());
                let pal = design_palette();
                paint_nsm_surface(ui.painter(), vr, 8, token_color(pal.surface_secondary), token_color(pal.border_subtle), 0, vresp.has_focus());
                ui.painter().text(vr.center(), Align2::CENTER_CENTER, nb.as_str(), FontId::new(12.0, mono_family()), text_primary());
                if vresp.has_focus() {
                    ui.input_mut(|inp| {
                        if inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) { *value = (*value + step).clamp(min, max); changed = true; }
                        else if inp.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) { *value = (*value - step).clamp(min, max); changed = true; }
                    });
                }
            }
            if ui.add_enabled_ui(*value < max - 1e-4, |ui| button(ui, "inc", Some(IconKind::Plus), "", ButtonVariant::Secondary, 28.0).on_hover_text("Increase")).inner.clicked() {
                *value = (*value + step).clamp(min, max); changed = true;
            }
        });
    });
    changed
}

#[allow(dead_code)]
pub fn otp_field(ui: &mut Ui, id: Id, code: &mut String, digits: usize) -> bool {
    let digits = digits.clamp(4, 8);
    let pal = design_palette();
    let mut changed = false;
    let resp = ui.horizontal(|ui| {
        let te = ui.add(egui::TextEdit::singleline(code).id(id.with("otp_raw")).char_limit(digits).desired_width(digits as f32 * 36.0).font(FontId::new(16.0, mono_family())).hint_text("000000"));
        changed = te.changed();
        te
    }).inner;
    let needs_clean = code.len() > digits || !code.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    if needs_clean {
        let mut sbuf = StackBuf::<8>::new();
        for ch in code.chars().filter(|c| c.is_ascii_alphanumeric()).take(digits) {
            use std::fmt::Write as _;
            let _ = write!(sbuf, "{}", ch.to_ascii_uppercase());
        }
        code.clear();
        code.push_str(sbuf.as_str());
        changed = true;
    }
    let mut slots = ['\0'; 8];
    let mut filled = 0usize;
    for ch in code.chars().take(digits) {
        slots[filled] = ch;
        filled += 1;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for i in 0..digits {
            let (sr, _) = ui.allocate_exact_size(vec2(28.0, 32.0), Sense::hover());
            let active = resp.has_focus() && i == filled.min(digits - 1);
            paint_nsm_surface(ui.painter(), sr, 8, token_color(pal.surface_secondary), if active { accent_color() } else { token_color(pal.border_subtle) }, if active { 18 } else { 0 }, active);
            if i < filled {
                let mut cb = [0u8; 4];
                ui.painter().text(sr.center(), Align2::CENTER_CENTER, slots[i].encode_utf8(&mut cb), FontId::new(14.0, mono_family()), text_primary());
            }
        }
    });
    changed
}

#[allow(dead_code)]
pub fn time_field(ui: &mut Ui, id_salt: impl std::hash::Hash, hour: &mut u8, minute: &mut u8) -> bool {
    let (mut h_f, mut m_f) = (f32::from(*hour), f32::from(*minute));
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if number_field(ui, "hr", &mut h_f, 0.0..=23.0, 1.0, "h") { *hour = (h_f.round() as u8).min(23); changed = true; }
            ui.label(RichText::new(":").size(13.0).family(mono_family()).color(text_muted()));
            if number_field(ui, "min", &mut m_f, 0.0..=55.0, 5.0, "m") { *minute = (m_f.round() as u8).min(59); changed = true; }
        });
    });
    changed
}

#[allow(dead_code)]
pub fn input_group(ui: &mut Ui, id_salt: impl std::hash::Hash, prefix: IconKind, value: &mut String, hint: &str, width: f32) -> Response {
    let pal = design_palette();
    Frame::new()
        .fill(token_color(pal.surface_secondary))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 4))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), ir, prefix, text_muted());
                let mut resp = ui.add(egui::TextEdit::singleline(value).frame(false).hint_text(hint).desired_width((width - 48.0).max(80.0)));
                if !value.is_empty() && close_button(ui, ("in_clr", id_salt), "Clear").clicked() { value.clear(); resp.mark_changed(); }
                resp
            }).inner
        }).inner
}

#[allow(dead_code)]
pub fn autocomplete(ui: &mut Ui, id_salt: impl std::hash::Hash, value: &mut String, suggestions: &[&str], hint: &str) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        let resp = input_group(ui, "ac_in", IconKind::Search, value, hint, ui.available_width().min(280.0));
        changed |= resp.changed();
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            let mut nbuf = StackBuf::<64>::new();
            for ch in trimmed.chars() {
                use std::fmt::Write as _;
                let _ = write!(nbuf, "{}", ch.to_ascii_lowercase());
            }
            let needle = nbuf.as_str();
            let mut matches: smallvec::SmallVec<[&str; 5]> = smallvec::SmallVec::new();
            for &s in suggestions {
                if matches.len() >= 5 {
                    break;
                }
                if contains_ascii_ci(s, needle) && !s.eq_ignore_ascii_case(trimmed) {
                    matches.push(s);
                }
            }
            if !matches.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for (i, m) in matches.iter().enumerate() {
                        if button(ui, ("ac_pick", i), None, m, ButtonVariant::Secondary, 24.0).clicked() { *value = (*m).to_owned(); changed = true; }
                    }
                });
            }
        }
    });
    changed
}

#[allow(dead_code)]
pub fn token_input(ui: &mut Ui, id_salt: impl std::hash::Hash, tags: &mut Vec<String>, draft: &mut String, hint: &str) -> bool {
    let mut changed = false;
    let pal = design_palette();
    ui.push_id(id_salt, |ui| {
        Frame::new()
            .fill(token_color(pal.surface_secondary))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(8, 4))
            .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                    let mut remove_idx = None;
                    for (i, tag) in tags.iter().enumerate() {
                        Frame::new().fill(accent_color().gamma_multiply(0.14)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(8, 2)).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.label(RichText::new(tag).size(11.5).family(mono_family()).color(accent_color()));
                                if button(ui, ("rm_tok", i), Some(IconKind::Close), "", ButtonVariant::Ghost, 18.0).clicked() { remove_idx = Some(i); }
                            });
                        });
                    }
                    if let Some(ri) = remove_idx { tags.remove(ri); changed = true; }
                    let te = ui.add(egui::TextEdit::singleline(draft).frame(false).hint_text(hint).desired_width(110.0));
                    if te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let t = draft.trim().to_owned();
                        if !t.is_empty() && !tags.iter().any(|x| x.eq_ignore_ascii_case(&t)) { tags.push(t); draft.clear(); changed = true; }
                    }
                });
            });
    });
    changed
}

#[allow(dead_code)]
pub fn fieldset<R>(ui: &mut Ui, legend: &str, description: Option<&str>, add: impl FnOnce(&mut Ui) -> R) -> R {
    card(ui, Some(legend), description, add)
}

#[allow(dead_code)]
pub fn skeleton(ui: &mut Ui, size: Vec2, radius: u8) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) { return; }
    let reduced = motion_pref(ui) != MotionPreference::Full;
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(radius), border_subtle().gamma_multiply(0.45));
    if !reduced {
        request_repaint_tier(RepaintTier::ClockOrSpinner);
        let t = (ui.ctx().input(|i| i.time) as f32 * 0.9).fract();
        let band_w = (rect.width() * 0.35).max(20.0);
        let bx = rect.left() - band_w + (rect.width() + band_w * 2.0) * t;
        let band = Rect::from_min_size(pos2(bx, rect.top()), vec2(band_w, rect.height())).intersect(rect);
        if band.is_positive() { p.rect_filled(band, CornerRadius::same(radius), Color32::from_white_alpha(if is_dark() { 14 } else { 32 })); }
    }
}

#[allow(dead_code)]
pub fn spinner(ui: &mut Ui, diameter: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter.max(12.0)), Sense::hover());
    if !ui.is_rect_visible(rect) { return; }
    let reduced = motion_pref(ui) != MotionPreference::Full;
    let p = ui.painter();
    let c = rect.center();
    let rad = (diameter * 0.38).max(4.0);
    p.circle_stroke(c, rad, Stroke::new(2.0_f32, border_subtle()));
    let start = if reduced { -core::f32::consts::FRAC_PI_2 } else { request_repaint_tier(RepaintTier::ClockOrSpinner); ui.ctx().input(|i| i.time) as f32 * 5.0 };
    let stroke = Stroke::new(2.0_f32, accent_color());
    let mut prev = pos2(c.x + start.cos() * rad, c.y + start.sin() * rad);
    for k in 1..=14 {
        let a = start + core::f32::consts::PI * 1.1 * (k as f32 / 14.0);
        let cur = pos2(c.x + a.cos() * rad, c.y + a.sin() * rad);
        p.line_segment([prev, cur], stroke);
        prev = cur;
    }
}

#[allow(dead_code)]
pub fn carousel(ui: &mut Ui, id: Id, count: usize, item_w: f32, render_item: impl Fn(&mut Ui, usize)) {
    if count == 0 { return; }
    let off_id = id.with("carousel_idx");
    let mut start = ui.ctx().data(|d| d.get_temp::<usize>(off_id)).unwrap_or(0).min(count - 1);
    let visible = ((ui.available_width() / (item_w + 8.0)).floor() as usize).clamp(1, count);
    ui.horizontal(|ui| {
        if ui.add_enabled_ui(start > 0, |ui| button(ui, (id, "c_prev"), Some(IconKind::ChevronLeft), "", ButtonVariant::Ghost, 28.0)).inner.clicked() { start = start.saturating_sub(1); }
        for i in start..(start + visible).min(count) {
            ui.allocate_ui_with_layout(vec2(item_w, 112.0), egui::Layout::top_down(egui::Align::Min), |ui| { render_item(ui, i); });
        }
        if ui.add_enabled_ui(start + visible < count, |ui| button(ui, (id, "c_next"), Some(IconKind::ChevronRight), "", ButtonVariant::Ghost, 28.0)).inner.clicked() { start = (start + 1).min(count.saturating_sub(visible)); }
    });
    ui.ctx().data_mut(|d| d.insert_temp(off_id, start));
}

#[allow(dead_code)]
pub fn tree_view(ui: &mut Ui, id: Id, items: &[(usize, &str, bool)], selected: Option<usize>) -> Option<usize> {
    let mut clicked = None;
    ui.push_id(id, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (idx, &(depth, label, is_folder)) in items.iter().enumerate() {
                ui.horizontal(|ui| {
                    if depth > 0 { ui.add_space(depth as f32 * 14.0); }
                    if button(ui, ("tv", idx), Some(if is_folder { IconKind::Folder } else { IconKind::Page }), label, if selected == Some(idx) { ButtonVariant::Secondary } else { ButtonVariant::Ghost }, 26.0).clicked() {
                        clicked = Some(idx);
                    }
                });
            }
        });
    });
    clicked
}

#[allow(dead_code)]
pub fn density_picker(ui: &mut Ui, id_salt: impl std::hash::Hash, ui_scale: &mut f32) -> bool {
    let mut tier: u8 = if *ui_scale <= 0.94 { 0 } else if *ui_scale >= 1.08 { 2 } else { 1 };
    if button_group(ui, id_salt, &mut tier, &[(0u8, "Compact"), (1, "Default"), (2, "Spacious")]) {
        *ui_scale = match tier { 0 => 0.90, 2 => 1.12, _ => 1.00 };
        true
    } else { false }
}

#[allow(dead_code)]
pub fn link_button(ui: &mut Ui, id_salt: impl std::hash::Hash, icon: Option<IconKind>, label: &str) -> Response {
    button(ui, ("lnk", id_salt), icon, label, ButtonVariant::Ghost, 26.0)
}

#[allow(dead_code)]
pub fn avatar_group(ui: &mut Ui, initials: &[char], radius: f32) {
    if initials.is_empty() { return; }
    let shown = initials.len().min(5);
    let step = radius * 1.45;
    let (rect, _) = ui.allocate_exact_size(vec2(radius * 2.0 + (shown.saturating_sub(1) as f32) * step, radius * 2.0), Sense::hover());
    let p = ui.painter();
    let pal = design_palette();
    for (i, &ch) in initials.iter().take(shown).enumerate() {
        let c = pos2(rect.left() + radius + i as f32 * step, rect.center().y);
        let fill = match i % 3 { 0 => accent_color(), 1 => token_color(pal.success), _ => token_color(pal.surface_elevated) };
        p.circle_filled(c, radius, fill);
        p.circle_stroke(c, radius, Stroke::new(1.5_f32, token_color(pal.surface_primary)));
        let mut buf = [0u8; 4];
        p.text(c, Align2::CENTER_CENTER, ch.encode_utf8(&mut buf), FontId::new(radius * 0.9, semibold_family()), Color32::WHITE);
    }
}

#[allow(dead_code)]
pub fn copy_button(ui: &mut Ui, id: Id, text: &str, label: &str) -> bool {
    let now = ui.ctx().input(|i| i.time);
    let copied = now < ui.ctx().data(|d| d.get_temp::<f64>(id)).unwrap_or(0.0);
    if copied { request_repaint_tier(RepaintTier::ClockOrSpinner); }
    if button(ui, (id, "cp"), Some(if copied { IconKind::Check } else { IconKind::Copy }), if copied { "Copied" } else { label }, if copied { ButtonVariant::Primary } else { ButtonVariant::Secondary }, 28.0).clicked() {
        ui.ctx().copy_text(text.to_owned());
        ui.ctx().data_mut(|d| d.insert_temp(id, now + 1.5));
        true
    } else { false }
}

#[allow(dead_code)]
pub fn star_rating(ui: &mut Ui, id_salt: impl std::hash::Hash, rating: &mut u8, max_stars: u8) -> bool {
    let mut changed = false;
    let pal = design_palette();
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for i in 1..=max_stars.clamp(3, 5) {
                let on = *rating >= i;
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                paint_icon(ui.painter(), r.shrink(3.0), if on { IconKind::StarFilled } else { IconKind::Star }, if on { token_color(pal.warning) } else { text_muted() });
                if resp.clicked() { *rating = i; changed = true; }
            }
        });
    });
    changed
}

#[allow(dead_code)]
pub fn password_strength(ui: &mut Ui, password: &str) {
    let mut score: u8 = 0;
    if password.len() >= 8 { score += 1; }
    if password.len() >= 12 { score += 1; }
    if password.chars().any(|c| c.is_ascii_uppercase()) && password.chars().any(|c| c.is_ascii_lowercase()) { score += 1; }
    if password.chars().any(|c| c.is_ascii_digit() || !c.is_ascii_alphanumeric()) { score += 1; }
    let pal = design_palette();
    let (lbl, col) = match score { 0..=1 => ("Weak", token_color(pal.danger)), 2 => ("Fair", token_color(pal.warning)), 3 => ("Good", accent_color()), _ => ("Strong", token_color(pal.success)) };
    let frac = (f32::from(score) / 4.0).clamp(0.05, 1.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Strength").size(11.0).color(text_muted()));
        ui.label(RichText::new(lbl).size(11.0).family(mono_family()).color(col));
    });
    stage_bar(ui, &[(frac, col), ((1.0 - frac).max(0.0), border_subtle())], 6.0);
}

#[allow(dead_code)]
pub fn slide_to_confirm(ui: &mut Ui, id: Id, label: &str, fill_col: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().clamp(180.0, 320.0), 36.0), Sense::click_and_drag());
    let mut sp = ui.ctx().data(|d| d.get_temp::<SpringState>(id)).unwrap_or_else(|| SpringState::at(0.0));
    let mut confirmed = false;
    if resp.dragged() && let Some(pos) = resp.interact_pointer_pos() {
        let drag_t = ((pos.x - (rect.left() + 18.0)) / (rect.width() - 36.0).max(1.0)).clamp(0.0, 1.0);
        sp.value = drag_t;
        sp.velocity = 0.0;
    } else {
        if resp.drag_stopped() && sp.value >= 0.90 {
            confirmed = true;
        }
        if sp.step(0.0, SpringSpec::QUICK, frame_dt(ui), motion_pref(ui)) {
            request_repaint_tier(RepaintTier::Continuous);
        }
    }
    let progress = sp.value.clamp(0.0, 1.0);
    ui.ctx().data_mut(|d| d.insert_temp(id, sp));
    if ui.is_rect_visible(rect) {
        let pal = design_palette();
        let p = ui.painter();
        paint_nsm_surface(p, rect, 12, token_color(pal.surface_secondary), token_color(pal.border_subtle), 0, resp.has_focus());
        if progress > 0.01 { p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * progress, rect.height())), CornerRadius::same(12), fill_col.gamma_multiply(0.30)); }
        p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::new(12.0, semibold_family()), text_secondary());
        let kr = Rect::from_center_size(pos2(rect.left() + 18.0 + progress * (rect.width() - 36.0), rect.center().y), Vec2::splat(28.0));
        paint_nsm_surface(p, kr, 8, fill_col, Color32::from_white_alpha(40), 28, false);
        paint_icon(p, kr.shrink(6.0), IconKind::ChevronRight, Color32::WHITE);
    }
    confirmed
}

#[allow(dead_code)]
pub fn swatch_fan(ui: &mut Ui, id_salt: impl std::hash::Hash, colors: &[Color32], selected: &mut usize) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (i, &col) in colors.iter().enumerate() {
                let is_sel = *selected == i;
                let (r, resp) = ui.allocate_exact_size(vec2(24.0, if is_sel { 32.0 } else { 26.0 }), Sense::click());
                ui.painter().rect_filled(r, CornerRadius::same(8), col);
                ui.painter().rect_stroke(r, CornerRadius::same(8), Stroke::new(if is_sel { 2.0_f32 } else { 1.0_f32 }, if is_sel { Color32::WHITE } else { border_subtle() }), egui::StrokeKind::Inside);
                if resp.clicked() && !is_sel { *selected = i; changed = true; }
            }
        });
    });
    changed
}

#[allow(dead_code)]
pub fn detent_dial(ui: &mut Ui, id: Id, value: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str) -> bool {
    let _ = id;
    let (min, max) = (*range.start(), *range.end());
    let span = (max - min).max(1e-5);
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().clamp(140.0, 220.0), 32.0), Sense::click_and_drag());
    if (resp.clicked() || resp.dragged()) && let Some(pos) = resp.interact_pointer_pos() {
        *value = (min + ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0) * span).round().clamp(min, max);
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let pal = design_palette();
        let p = ui.painter();
        paint_nsm_surface(p, rect, 8, token_color(pal.surface_secondary), token_color(pal.border_subtle), 0, resp.has_focus());
        for i in 0..=16usize {
            let x = rect.left() + 8.0 + (i as f32 / 16.0) * (rect.width() - 16.0);
            let h = if i % 4 == 0 { 12.0 } else { 6.0 };
            p.vline(x, (rect.bottom() - h - 2.0)..=(rect.bottom() - 2.0), Stroke::new(1.0_f32, text_muted().gamma_multiply(0.55)));
        }
        let nx = rect.left() + 8.0 + ((*value - min) / span).clamp(0.0, 1.0) * (rect.width() - 16.0);
        p.vline(nx, (rect.top() + 3.0)..=(rect.bottom() - 3.0), Stroke::new(2.0_f32, accent_color()));
        {
            use std::fmt::Write as _;
            let mut db = StackBuf::<16>::new();
            let _ = write!(db, "{:.0}{suffix}", *value);
            p.text(pos2(rect.right() - 8.0, rect.top() + 9.0), Align2::RIGHT_CENTER, db.as_str(), FontId::new(10.5, mono_family()), text_primary());
        }
    }
    changed
}

#[allow(dead_code)]
pub fn before_after(ui: &mut Ui, id: Id, split: &mut f32, left_label: &str, right_label: &str) -> bool {
    let _ = id;
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), 48.0), Sense::click_and_drag());
    if (resp.clicked() || resp.dragged()) && let Some(pos) = resp.interact_pointer_pos() {
        *split = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.1, 0.9);
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let pal = design_palette();
        let p = ui.painter();
        let sx = rect.left() + split.clamp(0.1, 0.9) * rect.width();
        p.rect_filled(Rect::from_min_max(rect.min, pos2(sx, rect.bottom())), CornerRadius::same(8), token_color(pal.surface_secondary));
        p.rect_filled(Rect::from_min_max(pos2(sx, rect.top()), rect.max), CornerRadius::same(8), accent_color().gamma_multiply(0.14));
        p.rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
        p.vline(sx, rect.y_range(), Stroke::new(2.0_f32, accent_color()));
        p.circle_filled(pos2(sx, rect.center().y), 6.0, accent_color());
        p.text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, left_label, FontId::new(11.0, mono_family()), text_secondary());
        p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, right_label, FontId::new(11.0, mono_family()), text_primary());
    }
    changed
}

#[allow(dead_code)]
pub fn shortcut_keyboard(ui: &mut Ui, lit_keys: &[&str]) {
    let pal = design_palette();
    let rows: [&[&str]; 3] = [
        &["ESC", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
        &["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P"],
        &["CTRL", "ALT", "SHIFT", "K", "S", "F", "Z", "L", "H"],
    ];
    Frame::new().fill(token_color(pal.surface_secondary)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(8)).stroke(Stroke::new(1.0_f32, border_subtle())).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for row in rows {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    for &k in row {
                        let lit = lit_keys.iter().any(|x| x.eq_ignore_ascii_case(k));
                        let (kr, _) = ui.allocate_exact_size(vec2(if k.len() > 2 { 44.0 } else { 26.0 }, 24.0), Sense::hover());
                        paint_nsm_surface(ui.painter(), kr, 4, if lit { accent_color().gamma_multiply(0.22) } else { token_color(pal.surface_primary) }, if lit { accent_color() } else { token_color(pal.border_subtle) }, if lit { 20 } else { 0 }, false);
                        ui.painter().text(kr.center(), Align2::CENTER_CENTER, k, FontId::new(10.0, mono_family()), if lit { accent_color() } else { text_secondary() });
                    }
                });
            }
        });
    });
}

#[allow(dead_code)]
pub fn timeline(ui: &mut Ui, steps: &[(&str, &str)], active_step: usize) {
    let pal = design_palette();
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, &(title, sub)) in steps.iter().enumerate() {
            let col = if i < active_step { token_color(pal.success) } else if i == active_step { accent_color() } else { border_subtle() };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (dr, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                ui.painter().circle_filled(dr.center(), if i == active_step { 5.0 } else { 3.5 }, col);
                ui.label(RichText::new(title).size(12.0).family(if i == active_step { semibold_family() } else { egui::FontFamily::Proportional }).color(if i <= active_step { text_primary() } else { text_muted() }));
                if !sub.is_empty() { ui.label(RichText::new(sub).size(11.0).family(mono_family()).color(text_muted())); }
            });
        }
    });
}

#[allow(dead_code)]
pub fn notification_center(ui: &mut Ui, entries: &[(ControlStatus, &str, &str)]) {
    if entries.is_empty() {
        empty_state(ui, IconKind::Check, "All caught up", "Recent local saves, exports, and sync events appear here.", None);
        return;
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (i, &(st, title, detail)) in entries.iter().take(6).enumerate() {
            let _ = task_row(ui, ("notif_c", i), title, st, if detail.is_empty() { None } else { Some(detail) });
        }
    });
}

/// Unified NSM UI outline scroll-index scrubber (re-exported from internal physics backend).
#[inline]
pub fn scroll_index(ui: &mut Ui, id: Id, norm: &mut f32, ticks: usize) -> bool {
    super::kokonut_suite::scroll_index(ui, id, norm, ticks)
}

/// Unified NSM UI morphing status island pill.
#[allow(dead_code)]
#[inline]
pub fn status_island(
    ui: &mut Ui,
    id: Id,
    mode: notesys_design_system::kokonut_extra::IslandMode,
    text: &str,
) -> Response {
    super::kokonut_suite::status_island(ui, id, mode, text)
}
