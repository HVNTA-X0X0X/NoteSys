//! NoteSys v0.5.1 Brand Identity: architectural geometric "N" monogram + precision ink-spark
//! on an obsidian squircle tile.
//!
//! Single source of truth in unit-square coordinates: titlebar emblem, splash screen, window icon,
//! 7-size Windows `.ico`, 1024 px `.png`, and production `.svg` are all derived from the exact
//! same convex geometry so they never drift apart.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, epaint::PathShape};

pub mod tokens {
    use egui::Color32;
    pub const INK_TOP: Color32 = Color32::from_rgb(24, 24, 30);
    pub const INK_BOTTOM: Color32 = Color32::from_rgb(9, 9, 12);
    pub const IVORY: Color32 = Color32::from_rgb(246, 244, 238);
    /// Signature NoteSys v0.5.1 luminous coral spark node.
    pub const DROP: Color32 = Color32::from_rgb(255, 92, 53);
    pub const FOLD_SHADE: Color32 = Color32::from_rgb(196, 194, 188);
}

pub const APP_NAME: &str = "NoteSys";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const APP_DISPLAY_TITLE: &str = concat!("NoteSys v", env!("CARGO_PKG_VERSION"));
pub const TILE_RADIUS: f32 = 0.225;

fn glyph_polys() -> Vec<(Vec<[f32; 2]>, Color32)> {
    vec![
        (vec![[0.24, 0.23], [0.37, 0.23], [0.37, 0.77], [0.24, 0.77]], tokens::IVORY),
        (vec![[0.63, 0.39], [0.76, 0.39], [0.76, 0.77], [0.63, 0.77]], tokens::IVORY),
        (vec![[0.57, 0.56], [0.63, 0.61], [0.63, 0.77], [0.55, 0.67]], tokens::FOLD_SHADE),
        (vec![[0.24, 0.23], [0.37, 0.23], [0.76, 0.77], [0.63, 0.77]], tokens::IVORY),
        (vec![[0.63, 0.23], [0.76, 0.23], [0.76, 0.35], [0.63, 0.35]], tokens::DROP),
    ]
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)).round() as u8
}

#[inline]
fn tile_color(y_norm: f32) -> Color32 {
    let t = y_norm.clamp(0.0, 1.0);
    Color32::from_rgb(
        lerp_u8(tokens::INK_TOP.r(), tokens::INK_BOTTOM.r(), t),
        lerp_u8(tokens::INK_TOP.g(), tokens::INK_BOTTOM.g(), t),
        lerp_u8(tokens::INK_TOP.b(), tokens::INK_BOTTOM.b(), t),
    )
}

#[inline]
fn inside_rounded_square(x: f32, y: f32) -> bool {
    let r = TILE_RADIUS;
    let dx = (x - 0.5).abs() - (0.5 - r);
    let dy = (y - 0.5).abs() - (0.5 - r);
    if dx <= 0.0 && dy <= 0.0 { return true; }
    if dx > 0.0 && dy > 0.0 { return dx * dx + dy * dy <= r * r; }
    dx <= r && dy <= r
}

#[inline]
fn inside_convex(poly: &[[f32; 2]], x: f32, y: f32) -> bool {
    let n = poly.len();
    if n < 3 { return false; }
    let (mut pos, mut neg) = (false, false);
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let cross = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        if cross > 1e-6 { pos = true; } else if cross < -1e-6 { neg = true; }
        if pos && neg { return false; }
    }
    true
}

pub fn paint_emblem(painter: &Painter, rect: Rect) {
    let side = rect.width().min(rect.height());
    let sq = Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
    let r = (side * TILE_RADIUS).round();
    painter.rect_filled(sq, r, tile_color(0.45));
    painter.rect_stroke(sq, r, Stroke::new((side * 0.025).clamp(0.8, 2.0), Color32::from_white_alpha(26)), egui::StrokeKind::Inside);
    let map = |pt: [f32; 2]| Pos2::new(sq.left() + pt[0] * side, sq.top() + pt[1] * side);
    for (poly, col) in glyph_polys() {
        let pts: Vec<Pos2> = poly.into_iter().map(map).collect();
        painter.add(Shape::Path(PathShape::convex_polygon(pts, col, Stroke::NONE)));
    }
}

pub fn rasterize(size: u32) -> Vec<u8> {
    let polys = glyph_polys();
    let n = size.max(1) as usize;
    let mut buf = vec![0u8; n * n * 4];
    const SUB: usize = 4;
    let (inv_sub, inv_n) = (1.0 / (SUB * SUB) as f32, 1.0 / n as f32);
    for py in 0..n {
        for px in 0..n {
            let (mut ra, mut ga, mut ba, mut aa) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for sy in 0..SUB {
                let y = (py as f32 + (sy as f32 + 0.5) / SUB as f32) * inv_n;
                for sx in 0..SUB {
                    let x = (px as f32 + (sx as f32 + 0.5) / SUB as f32) * inv_n;
                    if !inside_rounded_square(x, y) { continue; }
                    let mut col = tile_color(y);
                    if (x - 0.5).abs().max((y - 0.5).abs()) > 0.482 {
                        col = Color32::from_rgb(col.r().saturating_add(16), col.g().saturating_add(16), col.b().saturating_add(20));
                    }
                    for (poly, pcol) in &polys {
                        if inside_convex(poly, x, y) { col = *pcol; }
                    }
                    ra += col.r() as f32; ga += col.g() as f32; ba += col.b() as f32; aa += 255.0;
                }
            }
            let idx = (py * n + px) * 4;
            if aa > 0.5 {
                let samples = aa / 255.0;
                buf[idx] = (ra / samples).round().clamp(0.0, 255.0) as u8;
                buf[idx + 1] = (ga / samples).round().clamp(0.0, 255.0) as u8;
                buf[idx + 2] = (ba / samples).round().clamp(0.0, 255.0) as u8;
                buf[idx + 3] = (aa * inv_sub).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    buf
}

pub fn window_icon() -> egui::IconData {
    let size = 64;
    egui::IconData { rgba: rasterize(size), width: size, height: size }
}

pub fn svg() -> String {
    let hex = |c: Color32| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
    let mut s = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"512\" height=\"512\" viewBox=\"0 0 512 512\">\n\
         <defs><linearGradient id=\"ns-tile\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">\
         <stop offset=\"0%\" stop-color=\"{}\"/><stop offset=\"100%\" stop-color=\"{}\"/></linearGradient></defs>\n\
         <rect x=\"4\" y=\"4\" width=\"504\" height=\"504\" rx=\"114\" fill=\"url(#ns-tile)\" stroke=\"#FFFFFF\" stroke-opacity=\"0.10\" stroke-width=\"4\"/>\n",
        hex(tokens::INK_TOP), hex(tokens::INK_BOTTOM),
    );
    for (poly, col) in glyph_polys() {
        let pts: String = poly.iter().map(|p| format!("{:.1},{:.1}", p[0] * 512.0, p[1] * 512.0)).collect::<Vec<_>>().join(" ");
        s.push_str(&format!("  <polygon points=\"{pts}\" fill=\"{}\"/>\n", hex(col)));
    }
    s.push_str("</svg>\n");
    s
}

fn png(size: u32) -> Result<Vec<u8>, String> {
    let rgba = rasterize(size);
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(encoder, &rgba, size, size, image::ExtendedColorType::Rgba8).map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn ico() -> Result<Vec<u8>, String> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let mut images = Vec::with_capacity(SIZES.len());
    for s in SIZES { images.push(png(s)?); }
    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6u32 + (SIZES.len() as u32) * 16;
    for (&s, data) in SIZES.iter().zip(&images) {
        let dim = if s >= 256 { 0u8 } else { s as u8 };
        out.extend_from_slice(&[dim, dim, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in images { out.extend_from_slice(&data); }
    Ok(out)
}

pub fn export_assets(dir: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("notesys.svg"), svg()).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("notesys-1024.png"), png(1024)?).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("notesys.ico"), ico()?).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn px(buf: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }
    #[test]
    fn tile_is_round_and_glyph_is_ivory_with_coral_spark() {
        let n = 128;
        let b = rasterize(n);
        assert_eq!(px(&b, n, 0, 0)[3], 0);
        assert_eq!(px(&b, n, n / 2, 3)[3], 255);
        let f = n as f32;
        let pillar = px(&b, n, (0.30 * f) as u32, (0.50 * f) as u32);
        assert!(pillar[0] > 230 && pillar[1] > 225 && pillar[3] == 255);
        let spark = px(&b, n, (0.70 * f) as u32, (0.29 * f) as u32);
        assert!(spark[0] > 220 && spark[1] < 130 && spark[3] == 255);
    }
    #[test]
    fn svg_and_ico_are_well_formed_and_unbranded() {
        let s = svg();
        assert!(s.starts_with("<svg") && s.trim_end().ends_with("</svg>"));
        assert!(!s.to_lowercase().contains("folio"));
        let ico = ico().unwrap();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);
    }
    #[test]
    fn glyph_polys_are_convex_and_inside_the_tile() {
        for (poly, _) in glyph_polys() {
            for p in &poly { assert!(inside_rounded_square(p[0], p[1])); }
            let n = poly.len() as f32;
            let (cx, cy) = (poly.iter().map(|p| p[0]).sum::<f32>() / n, poly.iter().map(|p| p[1]).sum::<f32>() / n);
            assert!(inside_convex(&poly, cx, cy));
        }
    }
}
