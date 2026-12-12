//! Hand-drawn style empty-state illustrations (line art in deep teal over pale blue fills).
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, epaint::PathShape};

use super::theme::is_dark;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Search,
    Outline,
    Bookmarks,
}

fn ink() -> Color32 {
    if is_dark() { Color32::from_rgb(150, 205, 195) } else { Color32::from_rgb(31, 86, 80) }
}
fn tint() -> Color32 {
    if is_dark() { Color32::from_rgb(40, 56, 72) } else { Color32::from_rgb(226, 237, 250) }
}

fn quad(p: &Painter, pts: [Pos2; 4], fill: Color32) {
    p.add(Shape::Path(PathShape::convex_polygon(pts.to_vec(), fill, Stroke::new(2.0_f32, ink()))));
}

fn curve(p: &Painter, a: Pos2, c: Pos2, b: Pos2) {
    let pts: Vec<Pos2> = (0..=16)
        .map(|i| {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            Pos2::new(u * u * a.x + 2.0 * u * t * c.x + t * t * b.x, u * u * a.y + 2.0 * u * t * c.y + t * t * b.y)
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(2.0_f32, ink())));
}

/// Draw `art` centred in `rect` (designed on a 240 x 200 canvas).
pub fn paint(p: &Painter, rect: Rect, art: Art) {
    let asset: Option<(&str, &[u8])> = match art {
        Art::Outline => Some(("outline", include_bytes!("../../assets/illustrations/outline.png"))),
        Art::Search => Some(("search", include_bytes!("../../assets/illustrations/search.png"))),
        Art::Bookmarks => None,
    };
    if let Some((name, bytes)) = asset.filter(|_| !is_dark()) {
        let ctx = p.ctx();
        let id = egui::Id::new(("empty_art", name));
        let texture = ctx.data_mut(|d| d.get_temp::<egui::TextureHandle>(id)).or_else(|| {
            let bitmap = image::load_from_memory(bytes).ok()?.to_rgba8();
            let image = egui::ColorImage::from_rgba_unmultiplied([bitmap.width() as usize, bitmap.height() as usize], bitmap.as_raw());
            let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
            Some(texture)
        });
        if let Some(texture) = texture {
            let dims = texture.size_vec2();
            let scale = (rect.width() / dims.x).min(rect.height() / dims.y);
            p.image(texture.id(), Rect::from_center_size(rect.center(), dims * scale), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            return;
        }
    }
    let s = (rect.width() / 240.0).min(rect.height() / 200.0);
    let o = rect.center() - Vec2::new(120.0, 100.0) * s;
    let at = |x: f32, y: f32| Pos2::new(o.x + x * s, o.y + y * s);
    let stroke = Stroke::new(2.0_f32, ink());
    match art {
        Art::Search | Art::Outline => {
            for (dx, dy) in [(0.0, 0.0), (14.0, 12.0), (28.0, 24.0)] {
                quad(p, [at(60.0 + dx, 50.0 + dy), at(130.0 + dx, 50.0 + dy), at(130.0 + dx, 120.0 + dy), at(60.0 + dx, 120.0 + dy)], if dx > 20.0 { Color32::WHITE } else { tint() });
            }
            for y in [96.0, 108.0, 120.0] {
                p.line_segment([at(98.0, y), at(142.0, y)], Stroke::new(1.5_f32, ink()));
            }
            p.circle_stroke(at(142.0, 70.0), 6.0 * s, stroke);
            curve(p, at(136.0, 76.0), at(120.0, 90.0), at(104.0, 84.0));
        }
        Art::Bookmarks => {
            quad(p, [at(80.0, 44.0), at(160.0, 44.0), at(160.0, 150.0), at(80.0, 150.0)], tint());
            p.add(Shape::Path(PathShape::convex_polygon(vec![at(130.0, 44.0), at(150.0, 44.0), at(150.0, 78.0), at(140.0, 70.0), at(130.0, 78.0)], Color32::from_rgb(235, 87, 87), stroke)));
            for y in [96.0, 110.0, 124.0] {
                p.line_segment([at(94.0, y), at(146.0, y)], Stroke::new(1.5_f32, ink()));
            }
        }
    }
}
