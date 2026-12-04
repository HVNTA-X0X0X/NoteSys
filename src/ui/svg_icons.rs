//! The GPUI build's icon set, drawn in egui.
//!
//! The same SVG files the GPUI front end embeds are rasterised here (resvg), cached per size, and
//! painted as a white alpha mask tinted with the requested colour. An egui icon that has an SVG
//! twin is therefore the same artwork as in the GPUI app.

use std::cell::RefCell;
use rustc_hash::FxHashMap;

use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions};

use super::icons::IconKind;

macro_rules! svgs {
    ($($name:literal),* $(,)?) => {
        const SVGS_SHARP: &[(&str, &str)] = &[ $(($name, include_str!(concat!("../../assets/icons/", $name, ".svg")))),* ];
        /// The same icons with their corners rounded off (`tools/soften_icons.py`).
        const SVGS_SOFT: &[(&str, &str)] = &[ $(($name, include_str!(concat!("../../assets/icons_soft/", $name, ".svg")))),* ];
    };
}
svgs!(
    "accessories", "add_element", "add_page", "align_center", "align_left", "align_right", "arrow_right", "book", "check",
    "chevron_down", "chevron_right", "close", "cloud", "cloud_off", "copy", "cut", "elements", "eraser", "export", "eye",
    "filter", "folder", "gear", "grid", "highlighter", "home", "image", "import", "info", "laser", "lasso", "list", "lock",
    "lock_open", "mic", "minus", "more", "move", "notebook", "pages_view", "paste", "pen", "pen_ball", "pen_brush",
    "pen_crayon", "pen_fountain", "pen_liner", "pen_pencil", "pen_water", "pencil", "plus", "rect_select", "redo", "search",
    "shape_arrow", "shape_ellipse", "shape_hexagon", "shape_line", "shape_rect", "shape_triangle", "shapes", "share",
    "sidebar", "speaker", "star", "star_outline", "sticky", "store", "template", "text_box", "text_doc", "trash", "undo", "users",
    "whiteboard", "window"
);

// Variant number is part of the texture key so switching Appearance is immediate.
fn icon_variant() -> u8 {
    if super::theme::is_dark() && crate::appearance::styles().2 == crate::appearance::DarkFlavour::HighContrast {
        2
    } else {
        u8::from(crate::appearance::icon_soft())
    }
}

macro_rules! dooicons {
    ($($name:literal),* $(,)?) => {
        fn dooicon(name: &str, variant: u8) -> Option<&'static str> {
            match name {
                $($name => Some(match variant {
                    2 => include_str!(concat!("../../assets/icons_dooicons/contrast/", $name, ".svg")),
                    1 => include_str!(concat!("../../assets/icons_dooicons/duo/", $name, ".svg")),
                    _ => include_str!(concat!("../../assets/icons_dooicons/stroke/", $name, ".svg")),
                }),)*
                _ => None,
            }
        }
    };
}
dooicons!(
    "add_page", "ballpoint_nib", "bookmark", "brush_nib", "check", "chevron_down", "chevron_left", "chevron_right",
    "chevron_up", "close", "cloud", "copy", "cut", "elements", "eraser", "export",
    "folder", "fountain_nib", "gear", "graph", "grid", "highlighter", "home", "image",
    "import", "laser", "lasso", "link", "list", "lock", "mic", "minus",
    "moon", "more_dots", "page", "paste", "pen", "pencil_nib", "plus", "print",
    "redo", "ruler", "search", "shapes", "sidebar", "sparkles", "star", "sticky_note",
    "sun", "table", "tape", "text_box", "trash", "undo", "vault", "zoom_box",
);

fn svg_for(name: &str, variant: u8) -> Option<&'static str> {
    let doo_name = match name {
        "pen_fountain" => "fountain_nib",
        "pen_ball" => "ballpoint_nib",
        "pen_pencil" => "pencil_nib",
        "pen_brush" => "brush_nib",
        "more" => "more_dots",
        "sticky" => "sticky_note",
        "notebook" => "page",
        "star_outline" => "star",
        "rect_select" => "zoom_box",
        "share" => "export",
        other => other,
    };
    (name != "star").then(|| dooicon(doo_name, variant)).flatten().or_else(|| {
        table().iter().find(|(id, _)| *id == name).map(|(_, svg)| *svg)
    })
}

/// The icon table the user chose (Appearance > Icons).
fn table() -> &'static [(&'static str, &'static str)] {
    if crate::appearance::icon_soft() { SVGS_SOFT } else { SVGS_SHARP }
}

/// The embedded SVG corresponding to an egui icon.
fn twin(icon: IconKind) -> Option<&'static str> {
    use IconKind as I;
    match icon {
        I::Home => Some("home"),
        I::Moon => Some("moon"),
        I::Sun => Some("sun"),
        I::Bookmark => Some("bookmark"),
        I::Print => Some("print"),
        I::Ruler => Some("ruler"),
        I::Sparkles => Some("sparkles"),
        I::Sidebar => Some("sidebar"),
        I::Search => Some("search"),
        I::Undo => Some("undo"),
        I::Redo => Some("redo"),
        I::Lasso => Some("lasso"),
        I::Pen => Some("pen"),
        I::FountainNib => Some("pen_fountain"),
        I::BallpointNib => Some("pen_ball"),
        I::BrushNib => Some("pen_brush"),
        I::PencilNib => Some("pen_pencil"),
        I::FinelinerNib => Some("pen_liner"),
        I::CalligraphyNib => Some("pen_water"),
        I::ProcreateNib => Some("pen_crayon"),
        I::Highlighter => Some("highlighter"),
        I::Eraser => Some("eraser"),
        I::Shapes => Some("shapes"),
        I::TextBox => Some("text_box"),
        I::Elements => Some("elements"),
        I::StickyNote => Some("sticky"),
        I::Image => Some("image"),
        I::Laser => Some("laser"),
        I::Mic => Some("mic"),
        I::Speaker => Some("speaker"),
        I::AddPage => Some("add_page"),
        I::Export => Some("share"),
        I::MoreDots => Some("more"),
        I::Folder => Some("folder"),
        I::Star => Some("star_outline"),
        I::StarFilled => Some("star"),
        I::Trash => Some("trash"),
        I::Gear => Some("gear"),
        I::Grid => Some("grid"),
        I::List => Some("list"),
        I::Close => Some("close"),
        I::Plus => Some("plus"),
        I::Minus => Some("minus"),
        I::Check => Some("check"),
        I::ChevronRight => Some("chevron_right"),
        I::ChevronLeft => Some("chevron_left"),
        I::ChevronDown => Some("chevron_down"),
        I::ChevronUp => Some("chevron_up"),
        I::Copy | I::Duplicate => Some("copy"),
        I::Paste => Some("paste"),
        I::Cut => Some("cut"),
        I::Cloud => Some("cloud"),
        I::Import => Some("import"),
        I::Filter => Some("filter"),
        I::People => Some("users"),
        I::Present => Some("window"),
        I::SplitView => Some("pages_view"),
        I::Hand => Some("move"),
        I::ZoomBox => Some("rect_select"),
        I::Tape => Some("accessories"),
        I::AlignLeft => Some("align_left"),
        I::AlignCenter => Some("align_center"),
        I::AlignRight => Some("align_right"),
        I::ReadOnly => Some("eye"),
        I::Page => Some("notebook"),
        _ => None,
    }
}

thread_local! {
    static CACHE: RefCell<FxHashMap<(&'static str, u32, u16), TextureHandle>> = RefCell::new(FxHashMap::default());
    static WEIGHT: std::cell::Cell<u16> = const { std::cell::Cell::new(DEFAULT_WEIGHT) };
}

/// Stroke weight of icons, in percent of the drawn SVGs. GoodNotes' glyphs are a little heavier
/// than the stock outline set, and the selected tool is heavier still.
pub const DEFAULT_WEIGHT: u16 = 100;
pub const ACTIVE_WEIGHT: u16 = 124;

/// Stroke weight for ordinary icons and for the selected tool, with the user's weight setting applied.
pub fn default_weight() -> u16 {
    crate::appearance::icon_percent()
}
pub fn active_weight() -> u16 {
    (crate::appearance::icon_percent() as u32 * ACTIVE_WEIGHT as u32 / 100) as u16
}

/// Run `f` with icons drawn at `pct` percent stroke weight.
pub fn with_weight<R>(pct: u16, f: impl FnOnce() -> R) -> R {
    let old = WEIGHT.with(|w| w.replace(pct));
    let r = f();
    WEIGHT.with(|w| w.set(old));
    r
}

/// `svg` with every `stroke-width="N"` scaled by `pct` percent.
pub fn weighted(svg: &str, pct: u16) -> std::borrow::Cow<'_, str> {
    if pct == 100 {
        return std::borrow::Cow::Borrowed(svg);
    }
    const KEY: &str = "stroke-width=\"";
    let mut out = String::with_capacity(svg.len() + 16);
    let mut rest = svg;
    while let Some(i) = rest.find(KEY) {
        out.push_str(&rest[..i + KEY.len()]);
        rest = &rest[i + KEY.len()..];
        let end = rest.find('"').unwrap_or(rest.len());
        match rest[..end].parse::<f32>() {
            Ok(w) => out.push_str(&format!("{:.2}", w * pct as f32 / 100.0)),
            Err(_) => out.push_str(&rest[..end]),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

/// Rasterise `svg` into a white-alpha mask `px` pixels square.
pub fn mask(svg: &str, px: u32) -> Option<ColorImage> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
    let mut pm = resvg::tiny_skia::Pixmap::new(px, px)?;
    let size = tree.size();
    let t = resvg::tiny_skia::Transform::from_scale(px as f32 / size.width(), px as f32 / size.height());
    resvg::render(&tree, t, &mut pm.as_mut());
    let px_a: Vec<Color32> = pm.pixels().iter().map(|p| Color32::from_rgba_premultiplied(p.alpha(), p.alpha(), p.alpha(), p.alpha())).collect();
    Some(ColorImage { size: [px as usize, px as usize], pixels: px_a })
}

/// Paint a named SVG (a file from `assets/icons`) directly.
pub fn paint_named(painter: &Painter, r: Rect, name: &'static str, color: Color32) -> bool {
    let ppp = painter.ctx().pixels_per_point();
    let side = r.width().min(r.height());
    let px = ((side * ppp).ceil() as u32).max(8).div_ceil(4) * 4;
    let weight = WEIGHT.with(|w| w.get());
    let variant = icon_variant();
    let key = (name, px, weight | (u16::from(variant) << 14));
    let tex = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(t) = c.get(&key) {
            return Some(t.clone());
        }
        // Evict stale icon variants immediately and cap total cached icon masks to keep VRAM/RAM lean.
        let variant_bits = u16::from(variant) << 14;
        if c.len() >= 160 {
            c.retain(|&(_, _, flags), _| (flags & (0b11 << 14)) == variant_bits);
            if c.len() >= 160 {
                c.clear();
            }
        }
        let svg = svg_for(name, variant)?;
        let img = mask(&weighted(svg, weight), px)?;
        let t = painter.ctx().load_texture(format!("svg-icon-{name}-{px}-{}", key.2), img, TextureOptions::LINEAR);
        c.insert(key, t.clone());
        Some(t)
    });
    let Some(tex) = tex else { return false };
    let square = Rect::from_center_size(r.center(), egui::Vec2::splat(side));
    painter.image(tex.id(), square, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), color);
    true
}

/// Paint `icon` from its SVG twin. Returns false when the icon has none (caller draws its own).
pub fn paint(painter: &Painter, r: Rect, icon: IconKind, color: Color32) -> bool {
    twin(icon).is_some_and(|name| paint_named(painter, r, name, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stroke_weight_scales_every_width() {
        let svg = r#"<svg stroke-width="1.6"><path stroke-width="1.2"/></svg>"#;
        assert_eq!(weighted(svg, 100), svg);
        let heavy = weighted(svg, 150);
        assert!(heavy.contains("stroke-width=\"2.40\"") && heavy.contains("stroke-width=\"1.80\""), "{heavy}");
        assert!(mask(&weighted(SVGS_SHARP[0].1, ACTIVE_WEIGHT), 48).is_some());
    }

    #[test]
    fn every_embedded_svg_rasterises_to_visible_ink() {
        for (name, svg) in SVGS_SHARP.iter().chain(SVGS_SOFT.iter()) {
            let img = mask(svg, 48).unwrap_or_else(|| panic!("{name} failed to parse"));
            assert!(img.pixels.iter().any(|p| p.a() > 100), "{name} drew nothing");
        }
    }

    #[test]
    fn mapped_icons_point_at_embedded_files() {
        for icon in IconKind::ALL {
            if let Some(name) = twin(*icon) {
                for variant in 0..=2 {
                    let svg = svg_for(name, variant).unwrap_or_else(|| panic!("{icon:?} -> {name} missing"));
                    let raster = mask(svg, 48).unwrap_or_else(|| panic!("{name} variant {variant} failed to parse"));
                    assert!(raster.pixels.iter().any(|pixel| pixel.a() > 100), "{name} variant {variant} drew nothing");
                }
            }
        }
    }
}
