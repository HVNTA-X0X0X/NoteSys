//! Opaque UI surfaces and elevation shadows.

use egui::{Color32, Frame, InnerResponse, Margin, Painter, Rect, Shadow, Shape, Ui};

// ---- floating surfaces -------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elevation {
    /// Floating toolbar pills and chips.
    Pill,
    /// Popovers and menus attached to a pill.
    Popover,
    /// Sheets and modals.
    Sheet,
}

impl Elevation {
    /// Crisp floating elevation: tight contact shadow + soft ambient shadow.
    fn shadows(self, dark: bool) -> [Shadow; 2] {
        let k = if dark { 1.9 } else { 1.0 };
        let a = |v: f32| (v * k).min(255.0) as u8;
        let (contact, ambient, dy, blur) = match self {
            Self::Pill => (24.0, 26.0, 6, 16),
            Self::Popover => (28.0, 34.0, 8, 24),
            Self::Sheet => (32.0, 48.0, 16, 44),
        };
        [
            Shadow { offset: [0, 1], blur: 3, spread: 0, color: Color32::from_black_alpha(a(contact)) },
            Shadow { offset: [0, dy], blur, spread: 0, color: Color32::from_black_alpha(a(ambient)) },
        ]
    }
}

/// Solid fill of a floating surface (pure elevated surface, respects custom card surface colour).
pub fn default_surface_fill(_dark: bool) -> Color32 {
    if let Some(c) = crate::appearance::card_bg() {
        return Color32::from_rgb(c[0], c[1], c[2]);
    }
    super::theme::token_color(super::theme::design_palette().surface_elevated)
}

fn layers(rect: Rect, radius: f32, dark: bool, el: Elevation, fill: Color32) -> [Shape; 5] {
    let radius = radius.min(rect.width().min(rect.height()) * 0.5);
    let [contact, ambient] = el.shadows(dark);
    let hairline = super::theme::border_subtle();
    let specular = if dark && rect.width() > radius * 2.0 + 4.0 {
        let y = rect.top() + 0.5;
        Shape::line_segment(
            [egui::pos2(rect.left() + radius, y), egui::pos2(rect.right() - radius, y)],
            egui::Stroke::new(1.0_f32, Color32::from_white_alpha(22)),
        )
    } else {
        Shape::Noop
    };
    [
        Shape::Rect(contact.as_shape(rect, radius as u8)),
        Shape::Rect(ambient.as_shape(rect, radius as u8)),
        Shape::rect_filled(rect, radius, fill),
        Shape::rect_stroke(
            rect,
            radius,
            egui::Stroke::new(1.0_f32, hairline),
            egui::StrokeKind::Inside,
        ),
        specular,
    ]
}

fn surface_look(el: Elevation) -> crate::appearance::SurfaceLook {
    let look = crate::appearance::get();
    match el {
        Elevation::Pill => crate::appearance::SurfaceLook::default(),
        Elevation::Popover => look.menus,
        Elevation::Sheet => look.settings,
    }
}

fn surface_fill(dark: bool, look: crate::appearance::SurfaceLook) -> Color32 {
    look.background.map_or_else(|| default_surface_fill(dark), |c| Color32::from_rgb(c[0], c[1], c[2]))
}

pub fn paint(painter: &Painter, rect: Rect, radius: f32, dark: bool, el: Elevation) {
    painter.extend(layers(rect, radius, dark, el, surface_fill(dark, surface_look(el))));
}

/// A floating surface with an opaque fill and shadow behind its contents.
pub fn frame<R>(ui: &mut Ui, radius: u8, el: Elevation, margin: Margin, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
    use crate::appearance::Corners;

    let dark = super::theme::is_dark();
    let look = surface_look(el);
    let radius = match look.corners {
        Some(Corners::Sharp) => 4,
        Some(Corners::Soft) | None => radius,
        Some(Corners::Pill) => radius.max(28),
    };
    let slot = ui.painter().add(Shape::Noop);
    let out = Frame::new().inner_margin(margin).corner_radius(radius).show(ui, |ui| {
        if el == Elevation::Pill {
            add(ui)
        } else {
            super::theme::with_surface(ui, look, add)
        }
    });
    let fill = surface_fill(dark, look);
    ui.painter().set(slot, Shape::Vec(layers(out.response.rect, radius as f32, dark, el, fill).into()));
    out
}

