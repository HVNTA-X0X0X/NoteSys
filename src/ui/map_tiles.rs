use std::path::{Component, Path, PathBuf};

use egui::{Color32, Id, Pos2, Rect, Ui, Vec2};
use rustc_hash::FxHashMap;

#[derive(Clone)]
struct TileEntry {
    texture: Option<egui::TextureHandle>,
    last_used: u64,
}

#[derive(Clone, Default)]
struct Cache {
    source: PathBuf,
    frame: u64,
    textures: FxHashMap<(u32, u32, u32), TileEntry>,
}

const MAX_CACHED_TILES: usize = 96;
const EVICT_TO_TILES: usize = 72;
const MAX_DECODES_PER_FRAME: usize = 2;

pub fn template(root: &Path, source: &str) -> Option<PathBuf> {
    if source.contains(':') || !source.contains("{z}") || !source.contains("{x}") || !source.contains("{y}") { return None; }
    let relative = Path::new(source);
    if relative.components().all(|part| matches!(part, Component::Normal(_))) {
        Some(root.join(relative))
    } else { None }
}

pub fn mercator(pos: Pos2) -> Pos2 {
    let lat = ((0.5 - pos.y) * 180.0).clamp(-85.05113, 85.05113).to_radians();
    Pos2::new(pos.x, (0.5 - lat.tan().asinh() / std::f32::consts::TAU).clamp(0.0, 1.0))
}

pub fn paint(ui: &Ui, rect: Rect, visible: Rect, root: &Path, source: &Path, zoom: f32) -> usize {
    let id = Id::new("offline_map_tile_cache");
    let mut cache = ui.data_mut(|data| data.remove_temp::<Cache>(id))
        .filter(|cache| cache.source == source)
        .unwrap_or_else(|| Cache { source: source.to_owned(), frame: 0, textures: FxHashMap::default() });
    cache.frame = cache.frame.wrapping_add(1);
    let now_frame = cache.frame;
    let painter = ui.painter_at(rect);
    let template = source.to_string_lossy();
    let native = (rect.width() * zoom / 256.0).log2().ceil().clamp(0.0, 18.0) as u32;
    let mut drawn = 0;
    let mut decoded_this_frame = 0usize;
    let mut pending_decode = false;
    for z in native.saturating_sub(6)..=native {
        let side = 1_u32 << z;
        let n = side as f32;
        let bounds = |low: f32, high: f32| (low * n).floor() as u32..=((high * n).ceil() as u32).min(side).saturating_sub(1);
        for y in bounds(visible.top(), visible.bottom()) {
            for x in bounds(visible.left(), visible.right()) {
                let key = (z, x, y);
                if let Some(entry) = cache.textures.get_mut(&key) {
                    entry.last_used = now_frame;
                    if let Some(texture) = &entry.texture {
                        let world = Vec2::new(x as f32 / n, y as f32 / n);
                        let at = rect.min + (world - visible.min.to_vec2()) * rect.size() / visible.size();
                        let size = rect.size() / visible.size() / n;
                        painter.image(texture.id(), Rect::from_min_size(at, size),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                        drawn += 1;
                    }
                    continue;
                }
                if decoded_this_frame >= MAX_DECODES_PER_FRAME {
                    pending_decode = true;
                    continue;
                }
                decoded_this_frame += 1;
                if cache.textures.len() >= MAX_CACHED_TILES {
                    // Evict least-recently-used entries instead of clearing the entire cache.
                    let mut by_age: Vec<((u32, u32, u32), u64)> = cache.textures.iter().map(|(&k, v)| (k, v.last_used)).collect();
                    by_age.sort_unstable_by_key(|&(_, age)| age);
                    let to_drop = by_age.len().saturating_sub(EVICT_TO_TILES);
                    for (drop_k, _) in by_age.into_iter().take(to_drop) {
                        cache.textures.remove(&drop_k);
                    }
                }
                let decoded = (|| -> Option<egui::TextureHandle> {
                    let candidate = PathBuf::from(template.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string()));
                    let tile = crate::engine::mounted_vault::file_in_vault(root, &candidate).ok()?;
                    let file = std::fs::File::open(tile).ok()?;
                    if file.metadata().ok()?.len() > 2 * 1024 * 1024 { return None; }
                    let mut reader = image::ImageReader::new(std::io::BufReader::new(file)).with_guessed_format().ok()?;
                    let mut limits = image::Limits::default();
                    limits.max_image_width = Some(1024);
                    limits.max_image_height = Some(1024);
                    limits.max_alloc = Some(8 * 1024 * 1024);
                    reader.limits(limits);
                    let buffer = reader.decode().ok()?.into_rgba8();
                    let pixels = egui::ColorImage::from_rgba_unmultiplied([buffer.width() as usize, buffer.height() as usize], buffer.as_raw());
                    Some(ui.ctx().load_texture(format!("map {z}/{x}/{y}"), pixels, egui::TextureOptions::LINEAR))
                })();
                if let Some(texture) = &decoded {
                    let world = Vec2::new(x as f32 / n, y as f32 / n);
                    let at = rect.min + (world - visible.min.to_vec2()) * rect.size() / visible.size();
                    let size = rect.size() / visible.size() / n;
                    painter.image(texture.id(), Rect::from_min_size(at, size),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                    drawn += 1;
                }
                cache.textures.insert(key, TileEntry { texture: decoded, last_used: now_frame });
            }
        }
    }
    if pending_decode {
        ui.ctx().request_repaint();
    }
    ui.data_mut(|data| data.insert_temp(id, cache));
    drawn
}

#[test]
fn only_relative_tile_patterns_are_accepted() {
    let root = Path::new("vault");
    assert_eq!(template(root, "atlas/{z}/{x}/{y}.png"), Some(root.join("atlas/{z}/{x}/{y}.png")));
    assert!(template(root, "../{z}/{x}/{y}.png").is_none());
    assert!(template(root, "https://example.test/{z}/{x}/{y}.png").is_none());
    let center = mercator(Pos2::new(0.5, 0.5));
    assert_eq!(center, Pos2::new(0.5, 0.5));
}
