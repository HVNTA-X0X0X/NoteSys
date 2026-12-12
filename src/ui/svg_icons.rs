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

include!(concat!(env!("OUT_DIR"), "/notesys_svg_pack.rs"));

// Variant number (0=Outline, 1=Duotone, 2=Soft, 3=Contrast) is part of the texture key so switching Appearance is immediate.
fn icon_variant() -> u8 {
    crate::appearance::icon_pack_style().code()
}

fn notesys_slug(name: &str) -> &str {
    match name {
        "pen_fountain" => "fountain-nib",
        "pen_ball" => "ballpoint-nib",
        "pen_pencil" => "pencil-nib",
        "pen_brush" => "brush-nib",
        "pen_liner" => "fineliner-nib",
        "pen_water" => "calligraphy-nib",
        "pen_crayon" => "procreate-nib",
        "more" | "more_dots" => "more-dots",
        "sticky" | "sticky_note" => "sticky-note",
        "star_outline" => "star",
        "star" => "star-filled",
        "add_element" => "add-element",
        "add_page" => "add-page",
        "align_center" => "align-center",
        "align_left" => "align-left",
        "align_right" => "align-right",
        "arrow_right" => "arrow-right",
        "chevron_down" => "chevron-down",
        "chevron_left" => "chevron-left",
        "chevron_right" => "chevron-right",
        "chevron_up" => "chevron-up",
        "cloud_off" => "cloud-off",
        "lock_open" => "lock-open",
        "pages_view" => "pages-view",
        "rect_select" => "rect-select",
        "shape_arrow" => "shape-arrow",
        "shape_ellipse" => "shape-ellipse",
        "shape_hexagon" => "shape-hexagon",
        "shape_line" => "shape-line",
        "shape_rect" => "shape-rectangle",
        "shape_triangle" => "shape-triangle",
        "text_box" => "text-box",
        "text_doc" => "text-document",
        "users" => "people",
        "zoom_box" => "zoom-box",
        other => other,
    }
}

macro_rules! dooicons {
    ($($name:literal),* $(,)?) => {
        #[allow(dead_code)]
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
    if let Some(svg) = notesys_pack_svg(notesys_slug(name), variant) {
        return Some(svg);
    }
    table().iter().find(|(id, _)| *id == name).map(|(_, svg)| *svg)
}

/// Which part of an icon to rasterise. NoteSys pack icons have an ink layer (`#182532`) and, in
/// the Duotone and Soft styles, a tone layer (`#477B70` at 25 % opacity) drawn in the accent colour.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Layer {
    All,
    Ink,
    Tone,
}

const PACK_INK: &str = "#182532";
const PACK_TONE: &str = "#477B70";

/// `svg` reduced to one layer (the pack marks every tone element with `opacity="0.25"`).
fn layer_svg(svg: &str, layer: Layer) -> std::borrow::Cow<'_, str> {
    match layer {
        Layer::All => std::borrow::Cow::Borrowed(svg),
        Layer::Ink => std::borrow::Cow::Owned(svg.replace("opacity=\"0.25\"", "opacity=\"0\"")),
        Layer::Tone => std::borrow::Cow::Owned(
            svg.replace(&format!("color=\"{PACK_INK}\""), &format!("color=\"{PACK_INK}\" opacity=\"0\""))
                .replace(&format!("fill=\"{PACK_INK}\""), "fill=\"none\"")
                .replace(&format!("stroke=\"{PACK_INK}\""), "stroke=\"none\"")
                .replace("opacity=\"0.25\"", "opacity=\"1\""),
        ),
    }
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
        I::Tape => Some("tape"),
        I::Accessories => Some("accessories"),
        I::AlignLeft => Some("align_left"),
        I::AlignCenter => Some("align_center"),
        I::AlignRight => Some("align_right"),
        I::ReadOnly => Some("eye"),
        I::Page => Some("notebook"),
        _ => None,
    }
}

/// Rasterised icon masks: (name, pixel size, weight | style << 14, layer) -> (texture, last pass used).
type MaskCache = FxHashMap<(&'static str, u32, u16, Layer), (TextureHandle, u64)>;

/// Enough for every icon on screen at two sizes and both weights; beyond it the least recently
/// drawn masks go (never a wholesale clear, which made every icon re-rasterise on the next frame).
const MASK_CACHE_CAP: usize = 384;

thread_local! {
    static CACHE: RefCell<MaskCache> = RefCell::new(FxHashMap::default());
    /// 0 = the user's icon weight (Appearance), otherwise an explicit percentage (`with_weight`).
    static WEIGHT: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
}

/// Stroke weight of the selected tool's icon, in percent of the user's icon weight: the selected
/// tool is drawn heavier, as GoodNotes does.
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

/// The cached mask of one layer of `svg`, rasterised `px` pixels square.
fn layer_mask(ctx: &egui::Context, name: &'static str, svg: &str, px: u32, flags: u16, layer: Layer) -> Option<TextureHandle> {
    let now = ctx.cumulative_pass_nr();
    let key = (name, px, flags, layer);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some((t, used)) = c.get_mut(&key) {
            *used = now;
            return Some(t.clone());
        }
        if c.len() >= MASK_CACHE_CAP {
            // Drop the least recently drawn quarter, never anything drawn in this pass.
            let mut ages: Vec<u64> = c.values().map(|(_, used)| *used).filter(|&u| u < now).collect();
            ages.sort_unstable();
            if let Some(&cutoff) = ages.get(ages.len() / 4) {
                c.retain(|_, (_, used)| *used > cutoff || *used >= now);
            }
        }
        let weight = flags & 0x3FFF;
        let img = mask(&weighted(&layer_svg(svg, layer), weight), px)?;
        let t = ctx.load_texture(format!("svg-icon-{name}-{px}-{flags}-{layer:?}"), img, TextureOptions::LINEAR);
        c.insert(key, (t.clone(), now));
        Some(t)
    })
}

/// Paint an SVG icon into `r`: crisp (one mask pixel per screen pixel, snapped to the pixel grid),
/// tone layer first in `tone` when the style has one, then the ink in `color`.
fn paint_svg(painter: &Painter, r: Rect, name: &'static str, svg: &str, color: Color32, tone: Option<Color32>) -> bool {
    let ctx = painter.ctx();
    let ppp = ctx.pixels_per_point();
    let side = r.width().min(r.height());
    if !(side.is_finite() && side > 0.5) {
        return false;
    }
    let px = ((side * ppp).round() as u32).clamp(8, 512);
    let weight = match WEIGHT.with(|w| w.get()) {
        0 => default_weight(),
        w => w,
    }
    .min(0x3FFF);
    let flags = weight | (u16::from(icon_variant()) << 14);
    let draw = px as f32 / ppp;
    let c = r.center();
    let min = Pos2::new(((c.x - draw * 0.5) * ppp).round() / ppp, ((c.y - draw * 0.5) * ppp).round() / ppp);
    let square = Rect::from_min_size(min, egui::Vec2::splat(draw));
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    let has_tone = svg.contains(PACK_TONE);
    match tone {
        Some(tone) if has_tone => {
            if let Some(t) = layer_mask(ctx, name, svg, px, flags, Layer::Tone) {
                painter.image(t.id(), square, uv, tone);
            }
            let Some(ink) = layer_mask(ctx, name, svg, px, flags, Layer::Ink) else { return false };
            painter.image(ink.id(), square, uv, color);
        }
        _ => {
            let layer = if has_tone { Layer::Ink } else { Layer::All };
            let Some(t) = layer_mask(ctx, name, svg, px, flags, layer) else { return false };
            painter.image(t.id(), square, uv, color);
        }
    }
    true
}

/// The tone colour for the active icon style: the accent colour, faint (Duotone, Soft) or none.
fn tone_color() -> Option<Color32> {
    match icon_variant() {
        1 => Some(super::theme::accent_color().gamma_multiply(0.25)),
        2 => Some(super::theme::accent_color().gamma_multiply(0.175)),
        _ => None,
    }
}

/// Paint a named SVG directly: the NoteSys pack icon of that name, else the file from `assets/icons`.
pub fn paint_named(painter: &Painter, r: Rect, name: &'static str, color: Color32) -> bool {
    let variant = icon_variant();
    if let Some(svg) = notesys_pack_svg(notesys_slug(name), variant) {
        return paint_svg(painter, r, name, svg, color, tone_color());
    }
    match svg_for(name, variant) {
        Some(svg) => paint_svg(painter, r, name, svg, color, None),
        None => false,
    }
}

/// Paint `icon` from the NoteSys icon pack (its SVG twin when the pack has no such icon).
/// Returns false when there is neither (caller draws its own).
pub fn paint(painter: &Painter, r: Rect, icon: IconKind, color: Color32) -> bool {
    if let Some(slug) = super::morph_icons::icon_kind_id(icon)
        && let Some(svg) = notesys_pack_svg(slug, icon_variant())
    {
        return paint_svg(painter, r, slug, svg, color, tone_color());
    }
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
    fn every_icon_comes_from_the_notesys_pack_in_every_style() {
        for icon in IconKind::ALL {
            let slug = super::super::morph_icons::icon_kind_id(*icon).unwrap_or_else(|| panic!("{icon:?} has no NoteSys id"));
            for variant in 0..=3u8 {
                let svg = notesys_pack_svg(slug, variant).unwrap_or_else(|| panic!("{icon:?} -> {slug} missing in style {variant}"));
                let ink = mask(&layer_svg(svg, if svg.contains(PACK_TONE) { Layer::Ink } else { Layer::All }), 48)
                    .unwrap_or_else(|| panic!("{slug} style {variant} ink failed to parse"));
                assert!(ink.pixels.iter().any(|p| p.a() > 100), "{slug} style {variant}: ink drew nothing");
                if svg.contains(PACK_TONE) {
                    let tone = mask(&layer_svg(svg, Layer::Tone), 48).unwrap_or_else(|| panic!("{slug} tone failed to parse"));
                    assert!(tone.pixels.iter().any(|p| p.a() > 100), "{slug} style {variant}: tone drew nothing");
                }
            }
        }
    }

    #[test]
    fn layers_split_ink_from_tone() {
        let svg = notesys_pack_svg("star-filled", 1).expect("duotone star");
        let ink = mask(&layer_svg(svg, Layer::Ink), 48).expect("ink");
        let tone = mask(&layer_svg(svg, Layer::Tone), 48).expect("tone");
        // Just above the star's top point (12, 3 in the 24 grid) only the tone tile is drawn.
        let above_star = 6 * 48 + 24;
        assert_eq!(ink.pixels[above_star].a(), 0, "ink layer has no tile");
        assert!(tone.pixels[above_star].a() > 200, "tone layer is drawn at full strength (tinted later)");
        let centre = 24 * 48 + 24;
        assert!(ink.pixels[centre].a() > 200, "the filled star is solid in the middle");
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
