use egui::{Color32, Id, Pos2, Rect, Sense, Stroke, Ui, Vec2};

#[derive(Clone, Copy)]
struct Viewport {
    center: Pos2,
    zoom: f32,
}

pub fn project(latitude: f64, longitude: f64) -> Option<Pos2> {
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude))
        .then(|| egui::pos2(((longitude + 180.0) / 360.0) as f32, ((90.0 - latitude) / 180.0) as f32))
}

pub fn show<'a>(
    ui: &mut Ui,
    pins: impl Iterator<Item = (Pos2, &'a str, &'a str, Option<Color32>, Option<&'a str>)>,
    center: Option<Pos2>,
    default_zoom: Option<f32>,
    tiles: Option<&(std::path::PathBuf, std::path::PathBuf)>,
) -> Option<usize> {
    use super::theme::*;
    let texture_id = Id::new("knowledge_world_land");
    let texture = ui.data(|data| data.get_temp::<egui::TextureHandle>(texture_id)).or_else(|| {
        let image = image::load_from_memory(include_bytes!("../../assets/knowledge/world-land.png")).ok()?.into_rgba8();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize], image.as_raw(),
        );
        let texture = ui.ctx().load_texture("World land", image, egui::TextureOptions::LINEAR);
        ui.data_mut(|data| data.insert_temp(texture_id, texture.clone()));
        Some(texture)
    })?;
    let id = ui.id().with(("world_view", tiles));
    let default = Viewport {
        center: center.map(|pos| if tiles.is_some() { super::map_tiles::mercator(pos) } else { pos }).unwrap_or(egui::pos2(0.5, 0.5)),
        zoom: default_zoom.map_or(1.0, |zoom| 2.0_f32.powf(zoom.clamp(0.0, 6.0))),
    };
    let mut view = ui.data(|data| data.get_temp::<Viewport>(id)).unwrap_or(default);
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("−").clicked() { view.zoom /= 1.5; }
        if ui.small_button("+").clicked() { view.zoom *= 1.5; }
        if ui.small_button("Reset map").clicked() { view = default; }
        ui.weak("Drag to pan");
    });
    view.zoom = view.zoom.clamp(1.0, 64.0);
    let width = ui.available_width().clamp(160.0, 1100.0);
    let (rect, background) = ui.allocate_exact_size(Vec2::new(width, if tiles.is_some() { width.min(580.0) } else { width / 2.0 }), Sense::drag());
    if background.dragged() {
        view.center -= ui.input(|input| input.pointer.delta()) / (rect.size() * view.zoom);
    }
    let half = 0.5 / view.zoom;
    view.center.x = view.center.x.clamp(half, 1.0 - half);
    view.center.y = view.center.y.clamp(half, 1.0 - half);
    let uv = Rect::from_center_size(view.center, Vec2::splat(2.0 * half));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, fill_soft());
    if let Some((root, source)) = tiles {
        let count = super::map_tiles::paint(ui, rect, uv, root, source, view.zoom);
        if count == 0 { ui.weak("No local tiles found at this zoom."); }
    } else {
        painter.image(texture.id(), rect, uv, text_muted().gamma_multiply(0.60));
    }
    let mut result = None;
    let mut count = 0;
    for (index, (position, title, details, color, icon)) in pins.enumerate() {
        count += 1;
        let position = if tiles.is_some() { super::map_tiles::mercator(position) } else { position };
        if !uv.contains(position) { continue; }
        let offset = (position - uv.min) / uv.size();
        let at = rect.min + offset * rect.size();
        let hit = ui.interact(Rect::from_center_size(at, Vec2::splat(16.0)).intersect(rect), id.with(index), Sense::click())
            .on_hover_text(format!("{title}\n{details}"));
        let glyph = icon.filter(|icon| !icon.is_empty()).map(|icon| match icon {
            "landmark" => "▥".into(), "utensils" => "◆".into(), "star" => "★".into(),
            "home" | "house" => "⌂".into(), "flag" => "⚑".into(),
            name => name.chars().next().map_or_else(String::new, |letter| letter.to_uppercase().collect()),
        });
        let radius = if glyph.is_some() { 8.0 } else if hit.hovered() { 7.0 } else { 4.5 };
        painter.circle(at, radius, color.unwrap_or_else(accent_color), Stroke::new(1.0_f32, bg_panel()));
        if let Some(glyph) = glyph {
            painter.text(at, egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(10.0), Color32::WHITE);
        }
        if hit.clicked() { result = Some(index); }
    }
    if count == 0 { ui.weak("Set a marker coordinates property with latitude and longitude."); }
    if tiles.is_none() { ui.weak("Made with Natural Earth"); }
    ui.data_mut(|data| data.insert_temp(id, view));
    result
}

pub fn marker_color(value: &str) -> Option<Color32> {
    let value = value.trim().to_ascii_lowercase();
    Some(match value.as_str() {
        "red" => Color32::from_rgb(180, 48, 52), "green" => Color32::from_rgb(32, 120, 75),
        "blue" => Color32::from_rgb(36, 99, 176), "orange" => Color32::from_rgb(168, 86, 30),
        "purple" => Color32::from_rgb(109, 60, 157),
        value => {
            let hex = value.strip_prefix('#').filter(|value| value.len() == 6)?;
            let value = u32::from_str_radix(hex, 16).ok()?;
            Color32::from_rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_rejects_invalid_positions() {
        assert_eq!(project(0.0, 0.0), Some(egui::pos2(0.5, 0.5)));
        assert_eq!(project(90.0, 180.0), Some(egui::pos2(1.0, 0.0)));
        assert!(project(f64::NAN, 0.0).is_none());
        assert!(project(0.0, 181.0).is_none());
    }
}
