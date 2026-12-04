//! NoteSys identity: the emblem, its colour tokens and every raster / vector form of it.
//!
//! The emblem is defined once, as geometry in a unit square, and everything else is derived from
//! that single source so the title bar mark, the window icon, the Windows `.ico` and the SVG can
//! never drift apart:
//!
//! * an ink-coloured squircle tile,
//! * an ivory sheet of paper with two ruled lines,
//! * one line of handwriting in the accent blue.
//!
//! No external graphics crate is used. The rasteriser is a small exact-coverage supersampler,
//! which is plenty for icon sizes and keeps the dependency list unchanged.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, epaint::PathShape};

/// Brand colour tokens. UI chrome keeps using the theme module; these are the identity colours.
pub mod tokens {
    use egui::Color32;
    /// Tile colour: a blue-black with a trace of indigo so it never reads as flat black.
    pub const INK_TOP: Color32 = Color32::from_rgb(34, 38, 52);
    pub const INK_BOTTOM: Color32 = Color32::from_rgb(14, 16, 24);
    /// The "N": warm ivory, the same family as the Ivory paper theme.
    pub const IVORY: Color32 = Color32::from_rgb(247, 244, 236);
    /// The ink drop. Matches the app accent so the mark and the UI share one blue.
    pub const DROP: Color32 = Color32::from_rgb(10, 132, 255);
}

pub const APP_NAME: &str = "NoteSys";
pub const APP_VERSION: &str = "0.5.0";
pub const APP_DISPLAY_TITLE: &str = "NoteSys v0.5.0";

/// Corner radius of the tile as a fraction of its side (a little under the iOS 22.37% squircle,
/// because we draw a circular-arc rounded rectangle, not a superellipse).
pub const TILE_RADIUS: f32 = 0.225;

/// One filled convex polygon of the glyph.
type Piece = (Vec<[f32; 2]>, Color32);

/// Light grey of the ruled lines on the page.
const RULE: Color32 = Color32::from_rgb(201, 204, 214);

/// A rounded rectangle as one convex polygon.
fn rounded_rect(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<[f32; 2]> {
    let steps = 10;
    let mut pts = Vec::new();
    for (cx, cy, a0) in [(x1 - r, y0 + r, -90.0_f32), (x1 - r, y1 - r, 0.0), (x0 + r, y1 - r, 90.0), (x0 + r, y0 + r, 180.0)] {
        for i in 0..=steps {
            let a = (a0 + 90.0 * i as f32 / steps as f32).to_radians();
            pts.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    }
    pts
}

/// A thick line segment with round ends, as one convex polygon.
fn capsule(a: (f32, f32), b: (f32, f32), w: f32) -> Vec<[f32; 2]> {
    let r = w * 0.5;
    let ang = (b.1 - a.1).atan2(b.0 - a.0);
    let steps = 8;
    let mut pts = Vec::new();
    for i in 0..=steps {
        let t = ang - std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / steps as f32;
        pts.push([b.0 + r * t.cos(), b.1 + r * t.sin()]);
    }
    for i in 0..=steps {
        let t = ang + std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / steps as f32;
        pts.push([a.0 + r * t.cos(), a.1 + r * t.sin()]);
    }
    pts
}

fn cubic(p: [(f32, f32); 4], t: f32) -> (f32, f32) {
    let u = 1.0 - t;
    let f = |a: f32, b: f32, c: f32, d: f32| u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d;
    (f(p[0].0, p[1].0, p[2].0, p[3].0), f(p[0].1, p[1].1, p[2].1, p[3].1))
}

/// The glyph in unit space, `(0,0)` top-left, `(1,1)` bottom-right.
///
/// A sheet of paper with two ruled lines and a line of handwriting in the accent blue: a notes app,
/// readable at a glance and at 16 px. Pieces are drawn in this order (later ones sit on top).
fn glyph_polys() -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    // The page.
    out.push((rounded_rect(0.246, 0.18, 0.754, 0.82, 0.074), tokens::IVORY));
    // Two ruled lines.
    for y in [0.371, 0.488] {
        out.push((capsule((0.328 + 0.018, y), (0.672 - 0.018, y), 0.036), RULE));
    }
    // The handwriting: two cubic segments, drawn as round-ended capsules so the stroke has round joins.
    let c1 = [(0.328, 0.645), (0.398, 0.559), (0.449, 0.703), (0.516, 0.629)];
    let c2 = [(0.516, 0.629), (0.582, 0.555), (0.609, 0.563), (0.672, 0.609)];
    let mut pts: Vec<(f32, f32)> = Vec::new();
    for c in [c1, c2] {
        for i in 0..=14 {
            pts.push(cubic(c, i as f32 / 14.0));
        }
    }
    for w in pts.windows(2) {
        out.push((capsule(w[0], w[1], 0.043), tokens::DROP));
    }
    out
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// Paint the emblem into `rect` (the tile fills the rect). Used by the title bar, library header
/// and About page.
pub fn paint_emblem(painter: &Painter, rect: Rect) {
    let s = rect.width().min(rect.height());
    let r = Rect::from_min_size(rect.center() - egui::vec2(s, s) * 0.5, egui::vec2(s, s));
    let pt = |p: [f32; 2]| Pos2::new(r.left() + p[0] * s, r.top() + p[1] * s);
    // Tile: rounded-rect outline as a triangle fan whose vertex colours follow the vertical gradient.
    let radius = TILE_RADIUS * s;
    let outline = rounded_outline(r, radius);
    let mut mesh = egui::epaint::Mesh::default();
    let vertex = |p: Pos2| egui::epaint::Vertex { pos: p, uv: Pos2::ZERO, color: lerp(tokens::INK_TOP, tokens::INK_BOTTOM, ((p.y - r.top()) / s).clamp(0.0, 1.0)) };
    mesh.vertices.push(vertex(r.center()));
    for p in &outline {
        mesh.vertices.push(vertex(*p));
    }
    let n = outline.len() as u32;
    for i in 0..n {
        mesh.indices.extend_from_slice(&[0, 1 + i, 1 + (i + 1) % n]);
    }
    painter.add(Shape::mesh(mesh));
    // 1px hairline so the tile reads on dark surfaces.
    painter.rect_stroke(r, radius, Stroke::new((s / 128.0).max(0.75), Color32::from_white_alpha(28)), egui::StrokeKind::Inside);
    for (poly, color) in glyph_polys() {
        let pts: Vec<Pos2> = poly.iter().map(|p| pt(*p)).collect();
        painter.add(Shape::Path(PathShape::convex_polygon(pts, color, Stroke::NONE)));
    }
}

/// Outline of a rounded rectangle, clockwise from the top edge, with enough arc segments to look
/// perfectly round at any icon size.
pub(crate) fn rounded_outline(r: Rect, radius: f32) -> Vec<Pos2> {
    let segs = ((radius * 0.8).ceil() as usize).clamp(6, 24);
    let mut pts = Vec::with_capacity(segs * 4 + 4);
    let corners = [
        (Pos2::new(r.right() - radius, r.top() + radius), -std::f32::consts::FRAC_PI_2),
        (Pos2::new(r.right() - radius, r.bottom() - radius), 0.0),
        (Pos2::new(r.left() + radius, r.bottom() - radius), std::f32::consts::FRAC_PI_2),
        (Pos2::new(r.left() + radius, r.top() + radius), std::f32::consts::PI),
    ];
    for (c, start) in corners {
        for i in 0..=segs {
            let a = start + std::f32::consts::FRAC_PI_2 * i as f32 / segs as f32;
            pts.push(Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin()));
        }
    }
    pts
}

// ---------------------------------------------------------------------------------------------
// Rasteriser
// ---------------------------------------------------------------------------------------------

fn inside_rounded_square(x: f32, y: f32) -> bool {
    let r = TILE_RADIUS;
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return false;
    }
    let cx = x.clamp(r, 1.0 - r);
    let cy = y.clamp(r, 1.0 - r);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r
}

fn inside_convex(poly: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut sign = 0.0_f32;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let cross = (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]);
        if cross.abs() < 1e-9 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

fn sample(x: f32, y: f32, polys: &[Piece]) -> Option<Color32> {
    if !inside_rounded_square(x, y) {
        return None;
    }
    // Later pieces are drawn on top.
    if let Some((_, c)) = polys.iter().rev().find(|(p, _)| inside_convex(p, x, y)) {
        return Some(*c);
    }
    Some(lerp(tokens::INK_TOP, tokens::INK_BOTTOM, y))
}

/// Straight-alpha RGBA bytes of the emblem at `size` x `size` (4x4 supersampling).
pub fn rasterize(size: u32) -> Vec<u8> {
    const SS: u32 = 4;
    let polys = glyph_polys();
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for py in 0..size {
        for px in 0..size {
            let (mut r, mut g, mut b, mut a) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let x = (px as f32 + (sx as f32 + 0.5) / SS as f32) / size as f32;
                    let y = (py as f32 + (sy as f32 + 0.5) / SS as f32) / size as f32;
                    if let Some(c) = sample(x, y, &polys) {
                        r += c.r() as f32;
                        g += c.g() as f32;
                        b += c.b() as f32;
                        a += 1.0;
                    }
                }
            }
            if a == 0.0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let n = (SS * SS) as f32;
                out.extend_from_slice(&[(r / a).round() as u8, (g / a).round() as u8, (b / a).round() as u8, (a / n * 255.0).round() as u8]);
            }
        }
    }
    out
}

/// Window / taskbar icon.
pub fn window_icon() -> egui::IconData {
    const SIZE: u32 = 256;
    egui::IconData { rgba: rasterize(SIZE), width: SIZE, height: SIZE }
}

// ---------------------------------------------------------------------------------------------
// Export: SVG, PNG and Windows ICO
// ---------------------------------------------------------------------------------------------

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// The emblem as a standalone SVG document (1024 x 1024 viewBox).
pub fn svg() -> String {
    let k = 1024.0_f32;
    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1024 1024\" width=\"1024\" height=\"1024\" role=\"img\" aria-label=\"{APP_NAME}\">\n"
    ));
    s.push_str(&format!(
        "  <defs><linearGradient id=\"tile\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"1\" stop-color=\"{}\"/></linearGradient></defs>\n",
        hex(tokens::INK_TOP),
        hex(tokens::INK_BOTTOM)
    ));
    s.push_str(&format!("  <rect width=\"1024\" height=\"1024\" rx=\"{:.2}\" fill=\"url(#tile)\"/>\n", TILE_RADIUS * k));
    for (poly, color) in glyph_polys() {
        let pts: Vec<String> = poly.iter().map(|p| format!("{:.2},{:.2}", p[0] * k, p[1] * k)).collect();
        s.push_str(&format!("  <polygon points=\"{}\" fill=\"{}\"/>\n", pts.join(" "), hex(color)));
    }
    s.push_str("</svg>\n");
    s
}

fn png(size: u32) -> Result<Vec<u8>, String> {
    use image::ImageEncoder;
    let mut buf = Vec::new();
    image::codecs::png::PngEncoder::new(&mut buf)
        .write_image(&rasterize(size), size, size, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

/// A multi-resolution `.ico` whose images are PNG-compressed (supported since Windows Vista).
pub fn ico() -> Result<Vec<u8>, String> {
    const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];
    let images: Vec<Vec<u8>> = SIZES.iter().map(|s| png(*s)).collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(SIZES.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * SIZES.len() as u32;
    for (size, data) in SIZES.iter().zip(&images) {
        out.push(if *size >= 256 { 0 } else { *size as u8 });
        out.push(if *size >= 256 { 0 } else { *size as u8 });
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for data in images {
        out.extend_from_slice(&data);
    }
    Ok(out)
}

/// Write `notesys.svg`, `notesys-1024.png` and `notesys.ico` into `dir`.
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

    /// Regenerates assets/brand (run with `cargo test -p notesys write_brand_assets -- --ignored`).
    #[test]
    #[ignore]
    fn write_brand_assets() {
        export_assets(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/brand")).unwrap();
    }

    fn px(buf: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn tile_is_round_and_glyph_is_ivory() {
        let n = 128;
        let b = rasterize(n);
        assert_eq!(px(&b, n, 0, 0)[3], 0, "outer corner must be transparent");
        assert_eq!(px(&b, n, n / 2, 3)[3], 255, "top edge centre is opaque");
        let f = n as f32;
        // The page is ivory, the ruled line grey, the handwriting the accent blue.
        let page = px(&b, n, (0.5 * f) as u32, (0.28 * f) as u32);
        assert!(page[0] > 230 && page[1] > 225 && page[3] == 255, "page is ivory, got {page:?}");
        let rule = px(&b, n, (0.5 * f) as u32, (0.371 * f) as u32);
        assert!(rule[0] > 180 && rule[0] < 220 && rule[2] > 190, "ruled line is grey, got {rule:?}");
        let ink = px(&b, n, (0.328 * f) as u32, (0.645 * f) as u32);
        assert!(ink[2] > 200 && ink[0] < 40, "handwriting is blue, got {ink:?}");
    }

    #[test]
    fn svg_and_ico_are_well_formed_and_unbranded() {
        let s = svg();
        assert!(s.starts_with("<svg") && s.trim_end().ends_with("</svg>"));
        assert!(!s.to_lowercase().contains("folio"));
        let ico = ico().unwrap();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);
        // First directory entry points at a PNG.
        let off = u32::from_le_bytes([ico[18], ico[19], ico[20], ico[21]]) as usize;
        assert_eq!(&ico[off..off + 4], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn glyph_polys_are_convex_and_inside_the_tile() {
        for (poly, _) in glyph_polys() {
            for p in &poly {
                assert!(inside_rounded_square(p[0], p[1]));
            }
            // Centroid is inside its own polygon.
            let n = poly.len() as f32;
            let (cx, cy) = (poly.iter().map(|p| p[0]).sum::<f32>() / n, poly.iter().map(|p| p[1]).sum::<f32>() / n);
            assert!(inside_convex(&poly, cx, cy));
        }
    }
}
