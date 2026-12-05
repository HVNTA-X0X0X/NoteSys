//! Text boxes: edited in place (what you type is what the page shows). While editing, the box has
//! an accent outline, a grip to move it, handles on both sides to set its width, and one floating
//! capsule above it with size, style, alignment, colour and delete.

use super::*;
use crate::model::ink::TextAlign as Align4;
use crate::model::textlist::{self, ListKind};
use crate::ui::icons::IconKind;

#[derive(Clone)]
struct TextBoxStyle {
    font: Option<String>,
    font_size_pt: f32,
    bold: bool,
    italic: bool,
    underline: bool,
    align: Align4,
    color: RgbaColor,
    line_spacing: f32,
    letter_spacing: f32,
}

impl TextBoxStyle {
    fn from_tb(tb: &TextBox) -> Self {
        Self {
            font: tb.font.clone(),
            font_size_pt: tb.font_size_pt,
            bold: tb.bold,
            italic: tb.italic,
            underline: tb.underline,
            align: tb.align,
            color: tb.color,
            line_spacing: tb.line_spacing,
            letter_spacing: tb.letter_spacing,
        }
    }
}

/// One layout job for both display and editing, so they can never disagree.
pub(super) fn textbox_job(tb: &TextBox, px_per_mm: f32, wrap_width: f32) -> egui::text::LayoutJob {
    let st = TextBoxStyle::from_tb(tb);
    job_for(&st, &tb.text, px_per_mm, wrap_width)
}

/// Memoized galley lookup for non-editing canvas text boxes.
pub(super) fn cached_textbox_galley(
    ui: &egui::Ui,
    tb: &TextBox,
    px_per_mm: f32,
    wrap_width: f32,
) -> std::sync::Arc<egui::Galley> {
    use std::cell::RefCell;
    use std::hash::{Hash, Hasher};

    #[derive(Clone, PartialEq, Eq, Hash)]
    struct Key {
        id: Uuid,
        text_hash: u64,
        text_len: usize,
        font_hash: u64,
        size_bits: u32,
        bold: bool,
        italic: bool,
        underline: bool,
        align: u8,
        rgba: [u8; 4],
        ls_bits: u32,
        cs_bits: u32,
        ppm_bits: u32,
        wrap_bits: u32,
        dark: bool,
    }

    let mut h = rustc_hash::FxHasher::default();
    tb.text.hash(&mut h);
    let text_hash = h.finish();
    let mut fh = rustc_hash::FxHasher::default();
    tb.font.hash(&mut fh);
    let key = Key {
        id: tb.id,
        text_hash,
        text_len: tb.text.len(),
        font_hash: fh.finish(),
        size_bits: tb.font_size_pt.to_bits(),
        bold: tb.bold,
        italic: tb.italic,
        underline: tb.underline,
        align: tb.align as u8,
        rgba: [tb.color.r, tb.color.g, tb.color.b, tb.color.a],
        ls_bits: tb.line_spacing.to_bits(),
        cs_bits: tb.letter_spacing.to_bits(),
        ppm_bits: px_per_mm.to_bits(),
        wrap_bits: wrap_width.max(1.0).to_bits(),
        dark: crate::ui::theme::is_dark(),
    };

    thread_local! {
        static CACHE: RefCell<rustc_hash::FxHashMap<Key, std::sync::Arc<egui::Galley>>> = RefCell::new(rustc_hash::FxHashMap::default());
    }
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).cloned()) {
        return hit;
    }
    let g = ui.fonts(|f| f.layout_job(textbox_job(tb, px_per_mm, wrap_width)));
    CACHE.with(|c| {
        let mut map = c.borrow_mut();
        if map.len() >= 64 {
            map.clear();
        }
        map.insert(key, std::sync::Arc::clone(&g));
    });
    g
}

/// Same as [`textbox_job`] for a text that is being edited (without cloning `tb.text`).
fn job_for(tb: &TextBoxStyle, text: &str, px_per_mm: f32, wrap_width: f32) -> egui::text::LayoutJob {
    let px = (tb.font_size_pt * 0.3528 * px_per_mm).clamp(1.5, 420.0);
    let family = match &tb.font {
        Some(f) if crate::ui::theme::user_font_loaded(f) => crate::ui::theme::user_family(f),
        Some(f) => {
            crate::ui::theme::request_user_font(f);
            if tb.bold { crate::ui::theme::semibold_family() } else { egui::FontFamily::Proportional }
        }
        None if tb.bold => crate::ui::theme::semibold_family(),
        None => egui::FontFamily::Proportional,
    };
    let color = crate::engine::smoothing::ink_color(tb.color).to_egui();
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = wrap_width.max(1.0);
    job.halign = match tb.align {
        Align4::Left => egui::Align::LEFT,
        Align4::Center => egui::Align::Center,
        Align4::Right => egui::Align::RIGHT,
    };
    job.append(
        text,
        0.0,
        egui::TextFormat {
            font_id: FontId::new(px, family),
            color,
            italics: tb.italic,
            underline: if tb.underline { EguiStroke::new((px / 14.0).max(0.5), color) } else { EguiStroke::NONE },
            line_height: Some(px * 1.28 * tb.line_spacing.clamp(0.6, 3.0)),
            extra_letter_spacing: tb.letter_spacing.clamp(-2.0, 12.0) * 0.3528 * px_per_mm,
            ..Default::default()
        },
    );
    job
}

/// Canonical document-space raster scale (px/mm) for non-editing markup text boxes.
/// Laying out once at `CANONICAL_PPM` and scaling mesh vertices by `px_per_mm / CANONICAL_PPM`
/// guarantees 100% zoom-invariant line breaks and eliminates text-box reflow glitching on zoom.
pub(super) const CANONICAL_PPM: f32 = 6.0;

/// Paints a cached canonical-scale text box at any viewport `px_per_mm` with zero reflow.
pub(super) fn paint_zoom_stable_textbox(
    ui: &egui::Ui,
    painter: &egui::Painter,
    tb: &TextBox,
    box_rect: Rect,
    px_per_mm: f32,
    ink: Color32,
) {
    let canonical_pad = PAD_MM * CANONICAL_PPM;
    let canonical_wrap = (tb.width * CANONICAL_PPM - 2.0 * canonical_pad).max(1.0);
    let galley = cached_textbox_galley(ui, tb, CANONICAL_PPM, canonical_wrap);

    let scale = (px_per_mm / CANONICAL_PPM).max(0.01);
    let pad = pad_px(px_per_mm);
    let tx = match tb.align {
        Align4::Left => box_rect.left() + pad,
        Align4::Center => box_rect.center().x,
        Align4::Right => box_rect.right() - pad,
    };
    let anchor = Pos2::new(tx, box_rect.top() + pad);
    let rot_rad = tb.rotation_deg.to_radians();
    let has_rot = tb.rotation_deg.abs() >= 1e-3;
    let (sin_r, cos_r) = rot_rad.sin_cos();
    let center = box_rect.center();

    let text_shape = egui::epaint::TextShape::new(Pos2::ZERO, galley, ink);
    let mut mesh = egui::Mesh::default();
    let pixels_per_point = ui.ctx().pixels_per_point();
    let atlas_size = ui.ctx().fonts(|fonts| fonts.font_image_size());
    let mut tessellator = egui::epaint::Tessellator::new(
        pixels_per_point,
        egui::epaint::TessellationOptions::default(),
        atlas_size,
        Vec::new(),
    );
    tessellator.tessellate_shape(egui::Shape::Text(text_shape), &mut mesh);

    for vertex in &mut mesh.vertices {
        let mut pos = anchor + vertex.pos.to_vec2() * scale;
        if has_rot {
            let offset = pos - center;
            pos = center + egui::vec2(offset.x * cos_r - offset.y * sin_r, offset.x * sin_r + offset.y * cos_r);
        }
        vertex.pos = pos;
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

/// Inner padding of a text box in page-space millimetres (scales linearly with canvas zoom).
pub(super) const PAD_MM: f32 = 1.6;

/// Convert [`PAD_MM`] into screen points at `px_per_mm`.
pub(super) fn pad_px(px_per_mm: f32) -> f32 {
    (PAD_MM * px_per_mm).max(0.5)
}
/// Narrowest a text box may be, in millimetres.
const MIN_W_MM: f32 = 18.0;
/// Shortest a text box may be, in millimetres.
const MIN_H_MM: f32 = 6.0;
/// Font sizes the stepper moves through.
const SIZE_RANGE: (f32, f32) = (6.0, 96.0);
/// Height of every control in the capsule.
const CTL: f32 = 28.0;

pub(super) const SWATCHES: [[u8; 3]; 8] = [
    [28, 28, 30], [22, 125, 197], [255, 59, 48], [52, 199, 89], [255, 149, 0], [175, 82, 222], [255, 45, 146], [142, 142, 147],
];

/// A capsule button. `paint` draws its glyph in the colour it is given.
fn capsule_button(ui: &mut Ui, w: f32, active: bool, tip: &str, paint: impl FnOnce(&egui::Painter, Rect, Color32)) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, CTL), Sense::click());
    let hovered = resp.hovered() && !crate::ui::motion::touch(ui.ctx());
    let fill = if active {
        accent_color().gamma_multiply(0.16)
    } else if resp.is_pointer_button_down_on() {
        toolbar_hover().gamma_multiply(1.8)
    } else if hovered {
        toolbar_hover()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    paint(ui.painter(), rect, if active { accent_color() } else { text_primary() });
    resp.on_hover_text(tip)
}

fn glyph(p: &egui::Painter, r: Rect, col: Color32, text: &str, family: egui::FontFamily, italic: bool) {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: FontId::new(15.0, family), color: col, italics: italic, ..Default::default() });
    let galley = p.ctx().fonts(|f| f.layout_job(job));
    let mut pos = r.center() - galley.size() * 0.5;
    pos.y += 0.5;
    p.galley(pos, galley, col);
}

fn divider(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, CTL), Sense::hover());
    ui.painter().line_segment([Pos2::new(r.center().x, r.top() + 6.0), Pos2::new(r.center().x, r.bottom() - 6.0)], EguiStroke::new(1.0_f32, border_subtle()));
}

fn align_icon(a: Align4) -> IconKind {
    match a {
        Align4::Left => IconKind::AlignLeft,
        Align4::Center => IconKind::AlignCenter,
        Align4::Right => IconKind::AlignRight,
    }
}

/// The text edit's selection as char indices (start, end), or the end of the text.
fn selection(ctx: &egui::Context, edit_id: egui::Id, text: &str) -> (usize, usize) {
    match egui::TextEdit::load_state(ctx, edit_id).and_then(|s| s.cursor.char_range()) {
        Some(r) => (r.primary.index, r.secondary.index),
        None => {
            let n = text.chars().count();
            (n, n)
        }
    }
}

fn set_cursor(ctx: &egui::Context, edit_id: egui::Id, idx: usize) {
    if let Some(mut st) = egui::TextEdit::load_state(ctx, edit_id) {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(idx))));
        egui::TextEdit::store_state(ctx, edit_id, st);
    }
}

/// Three short lines with leading dots: the list button.
fn paint_list_icon(p: &egui::Painter, r: Rect, c: Color32) {
    for dy in [-5.0_f32, 0.0, 5.0] {
        p.circle_filled(Pos2::new(r.center().x - 6.0, r.center().y + dy), 1.5, c);
        p.line_segment([Pos2::new(r.center().x - 2.0, r.center().y + dy), Pos2::new(r.center().x + 7.0, r.center().y + dy)], EguiStroke::new(1.5_f32, c));
    }
}

/// Pale fills a text box can have behind it (`None` clears it).
const FILLS: [[u8; 3]; 5] = [[255, 244, 160], [200, 240, 200], [190, 222, 255], [255, 205, 220], [225, 225, 230]];

/// What the capsule asked for this frame.
#[derive(Default)]
struct CapsuleOut {
    done: bool,
    delete: bool,
    speak: bool,
    dictate: bool,
}

/// The formatting capsule. Returns its screen rect. `voice = (speaking, dictating)`.
fn show_capsule(ctx: &egui::Context, tb: &mut TextBox, tb_id: Uuid, bounds_pair: (Rect, Rect), color_open: &mut bool, voice: (bool, bool), out: &mut CapsuleOut) -> Rect {
    let (speaking, dictating) = voice;
    let (anchor, bounds) = bounds_pair;
    let area = egui::Area::new(egui::Id::new(("tb_capsule", tb_id)))
        .order(egui::Order::Tooltip)
        .fixed_pos(Pos2::new(anchor.center().x, anchor.top() - 10.0))
        .pivot(egui::Align2::CENTER_BOTTOM)
        .constrain_to(bounds)
        .show(ctx, |ui| {
            crate::ui::surfaces::frame(ui, 16, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(2.0, 4.0);
                ui.horizontal(|ui| {
                    // size
                    if capsule_button(ui, CTL, false, "Smaller", |p, r, c| {
                        p.line_segment([Pos2::new(r.center().x - 5.0, r.center().y), Pos2::new(r.center().x + 5.0, r.center().y)], EguiStroke::new(1.6_f32, c));
                    })
                    .clicked()
                    {
                        tb.font_size_pt = (tb.font_size_pt - if tb.font_size_pt > 24.0 { 2.0 } else { 1.0 }).max(SIZE_RANGE.0);
                    }
                    let (r, _) = ui.allocate_exact_size(Vec2::new(30.0, CTL), Sense::hover());
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, format!("{}", tb.font_size_pt.round() as i32), FontId::proportional(13.0), text_primary());
                    if capsule_button(ui, CTL, false, "Larger", |p, r, c| {
                        let st = EguiStroke::new(1.6_f32, c);
                        p.line_segment([Pos2::new(r.center().x - 5.0, r.center().y), Pos2::new(r.center().x + 5.0, r.center().y)], st);
                        p.line_segment([Pos2::new(r.center().x, r.center().y - 5.0), Pos2::new(r.center().x, r.center().y + 5.0)], st);
                    })
                    .clicked()
                    {
                        tb.font_size_pt = (tb.font_size_pt + if tb.font_size_pt >= 24.0 { 2.0 } else { 1.0 }).min(SIZE_RANGE.1);
                    }
                    divider(ui);
                    // style
                    if capsule_button(ui, CTL, tb.bold, "Bold", |p, r, c| glyph(p, r, c, "B", crate::ui::theme::semibold_family(), false)).clicked() {
                        tb.bold = !tb.bold;
                    }
                    if capsule_button(ui, CTL, tb.italic, "Italic", |p, r, c| glyph(p, r, c, "I", egui::FontFamily::Proportional, true)).clicked() {
                        tb.italic = !tb.italic;
                    }
                    if capsule_button(ui, CTL, tb.underline, "Underline", |p, r, c| {
                        glyph(p, r, c, "U", egui::FontFamily::Proportional, false);
                        p.line_segment([Pos2::new(r.center().x - 4.5, r.center().y + 8.0), Pos2::new(r.center().x + 4.5, r.center().y + 8.0)], EguiStroke::new(1.3_f32, c));
                    })
                    .clicked()
                    {
                        tb.underline = !tb.underline;
                    }
                    if capsule_button(ui, CTL, false, "Alignment", |p, r, c| crate::ui::icons::paint_icon(p, r.shrink(5.0), align_icon(tb.align), c)).clicked() {
                        tb.align = match tb.align {
                            Align4::Left => Align4::Center,
                            Align4::Center => Align4::Right,
                            Align4::Right => Align4::Left,
                        };
                    }
                    let edit_id = egui::Id::new(("tb_edit", tb_id));
                    let sel = selection(ctx, edit_id, &tb.text);
                    let list_kind = textlist::current_kind(&tb.text, sel);
                    if capsule_button(ui, CTL, list_kind.is_some(), "List: bullets, numbers, dashes", paint_list_icon).clicked() {
                        let (t, cur) = textlist::apply_list(&tb.text, sel, ListKind::next(list_kind));
                        tb.text = t;
                        set_cursor(ctx, edit_id, cur);
                    }
                    divider(ui);
                    // font and spacing panels
                    let pid = egui::Id::new(("tb_panel", tb_id));
                    let mut panel: u8 = ctx.data(|d| d.get_temp(pid)).unwrap_or(0);
                    if capsule_button(ui, 40.0, panel == 1, "Font", |p, r, c| glyph(p, r, c, "Aa", egui::FontFamily::Proportional, false)).clicked() {
                        panel = if panel == 1 { 0 } else { 1 };
                    }
                    if capsule_button(ui, CTL, panel == 2, "Line and letter spacing", |p, r, c| {
                        let st = EguiStroke::new(1.4_f32, c);
                        for dy in [-5.0, 0.0, 5.0] {
                            p.line_segment([Pos2::new(r.center().x - 4.0, r.center().y + dy), Pos2::new(r.center().x + 5.0, r.center().y + dy)], st);
                        }
                        p.line_segment([Pos2::new(r.center().x - 7.0, r.center().y - 6.0), Pos2::new(r.center().x - 7.0, r.center().y + 6.0)], st);
                    })
                    .clicked()
                    {
                        panel = if panel == 2 { 0 } else { 2 };
                    }
                    ctx.data_mut(|d| d.insert_temp(pid, panel));
                    divider(ui);
                    // colour
                    let col = tb.color.to_egui();
                    if capsule_button(ui, CTL, *color_open, "Text colour", |p, r, _| {
                        p.circle_filled(r.center(), 7.0, col);
                        p.circle_stroke(r.center(), 7.0, EguiStroke::new(1.0_f32, border_subtle()));
                    })
                    .clicked()
                    {
                        *color_open = !*color_open;
                    }
                    if capsule_button(ui, CTL, speaking, if speaking { "Stop reading" } else { "Read aloud" }, |p, r, c| {
                        crate::ui::icons::paint_icon(p, r.shrink(5.0), if speaking { IconKind::Stop } else { IconKind::Speaker }, c);
                    })
                    .clicked()
                    {
                        out.speak = true;
                    }
                    if capsule_button(ui, CTL, dictating, if dictating { "Stop dictation" } else { "Dictate" }, |p, r, c| {
                        crate::ui::icons::paint_icon(p, r.shrink(5.0), if dictating { IconKind::Stop } else { IconKind::Mic }, c);
                    })
                    .clicked()
                    {
                        out.dictate = true;
                    }
                    divider(ui);
                    if capsule_button(ui, CTL, false, "Delete text box", |p, r, _| crate::ui::icons::paint_icon(p, r.shrink(5.0), IconKind::Trash, ACCENT_DANGER)).clicked() {
                        out.delete = true;
                    }
                    if capsule_button(ui, CTL, false, "Done", |p, r, _| crate::ui::icons::paint_icon(p, r.shrink(5.0), IconKind::Check, accent_color())).clicked() {
                        out.done = true;
                    }
                });
                let panel: u8 = ctx.data(|d| d.get_temp(egui::Id::new(("tb_panel", tb_id)))).unwrap_or(0);
                if panel == 1 {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        let mut filter: String = ctx.data(|d| d.get_temp(egui::Id::new("tb_font_filter"))).unwrap_or_default();
                        ui.add(egui::TextEdit::singleline(&mut filter).hint_text("Search fonts").desired_width(260.0));
                        ctx.data_mut(|d| d.insert_temp(egui::Id::new("tb_font_filter"), filter));
                    });
                    let filter: String = ctx.data(|d| d.get_temp::<String>(egui::Id::new("tb_font_filter"))).unwrap_or_default().to_lowercase();
                    egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                        ui.set_min_width(280.0);
                        if ui.selectable_label(tb.font.is_none(), "NoteSys Sans (default)").clicked() {
                            tb.font = None;
                        }
                        let fonts = crate::ui::sysfonts::list();
                        if fonts.is_empty() {
                            ui.label(RichText::new("Looking for installed fonts...").color(text_muted()));
                        }
                        for f in fonts.iter().filter(|f| filter.is_empty() || f.family.to_lowercase().contains(&filter)) {
                            if ui.selectable_label(tb.font.as_deref() == Some(f.family.as_str()), &f.family).clicked() {
                                tb.font = Some(f.family.clone());
                                crate::ui::theme::request_user_font(&f.family);
                            }
                        }
                    });
                }
                if panel == 2 {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Line spacing").size(13.0).color(text_secondary()));
                        ui.add(crate::ui::widgets::LiquidSlider::new(&mut tb.line_spacing, 0.8..=2.5).step_by(0.05).fixed_decimals(2));
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Letter spacing").size(13.0).color(text_secondary()));
                        ui.add(crate::ui::widgets::LiquidSlider::new(&mut tb.letter_spacing, -1.0..=8.0).step_by(0.1).fixed_decimals(1));
                    });
                    if ui.small_button("Reset spacing").clicked() {
                        tb.line_spacing = 1.0;
                        tb.letter_spacing = 0.0;
                    }
                }
                if *color_open {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_space(4.0);
                        for c in SWATCHES {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            let rgb = Color32::from_rgb(c[0], c[1], c[2]);
                            ui.painter().circle_filled(r.center(), 8.0, rgb);
                            ui.painter().circle_stroke(r.center(), 8.0, EguiStroke::new(1.0_f32, border_subtle()));
                            let on = tb.color.r == c[0] && tb.color.g == c[1] && tb.color.b == c[2];
                            if on {
                                ui.painter().circle_stroke(r.center(), 10.5, EguiStroke::new(2.0_f32, accent_color()));
                            }
                            if resp.clicked() {
                                tb.color = RgbaColor::rgb(c[0], c[1], c[2]);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.add_space(4.0);
                        ui.label(RichText::new("Fill").size(13.0).color(text_secondary()));
                        // No fill: an empty ring with a slash.
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                        ui.painter().circle_stroke(r.center(), 8.0, EguiStroke::new(1.0_f32, border_subtle()));
                        ui.painter().line_segment([r.center() + Vec2::new(-5.0, 5.0), r.center() + Vec2::new(5.0, -5.0)], EguiStroke::new(1.2_f32, ACCENT_DANGER));
                        if tb.background.is_none() {
                            ui.painter().circle_stroke(r.center(), 10.5, EguiStroke::new(2.0_f32, accent_color()));
                        }
                        if resp.on_hover_text("No fill").clicked() {
                            tb.background = None;
                        }
                        for c in FILLS {
                            let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 8.0, Color32::from_rgb(c[0], c[1], c[2]));
                            ui.painter().circle_stroke(r.center(), 8.0, EguiStroke::new(1.0_f32, border_subtle()));
                            if tb.background.is_some_and(|b| b.r == c[0] && b.g == c[1] && b.b == c[2]) {
                                ui.painter().circle_stroke(r.center(), 10.5, EguiStroke::new(2.0_f32, accent_color()));
                            }
                            if resp.clicked() {
                                tb.background = Some(RgbaColor::rgb(c[0], c[1], c[2]));
                            }
                        }
                    });
                }
            });
        });
    area.response.rect
}

/// Returns true when the editor should close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextBoxClose {
    None,
    /// User pressed Done or Escape: exit typing mode and show handles so box can be moved/resized.
    KeepSelected,
    /// User clicked anywhere outside the text box: deselect completely.
    DeselectAll,
}

const TB_DISMISS_SUPPRESS_KEY: &str = "notesys_tb_dismiss_suppress";

pub(super) fn mark_tb_dismissed(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(TB_DISMISS_SUPPRESS_KEY), true));
}

pub(super) fn consume_tb_dismissed(ctx: &egui::Context) -> bool {
    let suppressed = ctx
        .data(|d| d.get_temp::<bool>(egui::Id::new(TB_DISMISS_SUPPRESS_KEY)))
        .unwrap_or(false);
    if suppressed && !ctx.input(|i| i.pointer.any_down()) {
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::new(TB_DISMISS_SUPPRESS_KEY)));
    }
    suppressed
}

pub(super) fn show_textbox_editor(
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    p_idx: usize,
    page_rect: Rect,
    px_per_mm: f32,
    tb_id: Uuid,
) -> TextBoxClose {
    let color_open_id = egui::Id::new(("tb_color_open", tb_id));
    let first_id = egui::Id::new(("tb_first", tb_id));
    let mut color_open: bool = ctx.data(|d| d.get_temp(color_open_id)).unwrap_or(false);
    let first: bool = ctx.data(|d| d.get_temp(first_id)).unwrap_or(true);

    let Some(tb) = app
        .open_docs
        .get_mut(tab_idx)
        .and_then(|d| d.notebook.pages.get_mut(p_idx))
        .and_then(|p| p.text_boxes.iter_mut().find(|t| t.id == tb_id))
    else {
        return TextBoxClose::DeselectAll;
    };
    // A rotated box is edited upright and turned back when editing ends.
    let rot_id = egui::Id::new(("tb_rot", tb_id));
    if first && tb.rotation_deg.abs() > 1e-3 {
        let r = tb.rotation_deg;
        ctx.data_mut(|d| d.insert_temp(rot_id, r));
        tb.rotation_deg = 0.0;
    }
    let (page_w_mm, page_h_mm) = (page_rect.width() / px_per_mm, page_rect.height() / px_per_mm);
    let origin = Pos2::new(page_rect.left() + tb.x * px_per_mm, page_rect.top() + tb.y * px_per_mm);
    let box_w = tb.width.max(MIN_W_MM) * px_per_mm;
    let edit_id = egui::Id::new(("tb_edit", tb_id));

    // ---- the editable text, exactly where it sits on the page
    let format = TextBoxStyle::from_tb(tb);
    let pad = pad_px(px_per_mm);
    let pad_i8 = pad.round().clamp(0.0, 24.0) as i8;
    let mut text = std::mem::take(&mut tb.text);
    let mut measured_h = tb.height * px_per_mm;
    let mut text_edited = false;
    let fill = tb.background.map(|b| b.to_egui());
    let has_text_input = ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }
            )
        })
    });
    let before = if has_text_input { Some(text.clone()) } else { None };
    let mut layouter = |ui: &Ui, t: &str, wrap: f32| ui.fonts(|f| f.layout_job(job_for(&format, t, px_per_mm, wrap)));
    egui::Area::new(egui::Id::new(("tb_editor", tb_id))).fixed_pos(origin).order(egui::Order::Foreground).show(ctx, |ui| {
        ui.set_width(box_w);
        if let Some(f) = fill {
            ui.painter().rect_filled(Rect::from_min_size(origin, Vec2::new(box_w, measured_h)), 3.0, f);
        }
        ui.visuals_mut().selection.bg_fill = accent_color().gamma_multiply(0.28);
        ui.visuals_mut().text_cursor.stroke = EguiStroke::new(2.0_f32, accent_color());
        // Consume Tab BEFORE TextEdit when a live inline `=` math completion is active.
        let before_caret_opt: Option<(usize, String)> = if ui.memory(|m| m.has_focus(edit_id)) {
            egui::TextEdit::load_state(ctx, edit_id)
                .and_then(|st| st.cursor.char_range())
                .filter(|r| r.primary.index == r.secondary.index)
                .map(|r| {
                    let slice: String = text.chars().take(r.primary.index).collect();
                    (r.primary.index, slice)
                })
        } else {
            None
        };
        let inline_ans = before_caret_opt
            .as_ref()
            .and_then(|(_, before_slice)| {
                crate::engine::intelligence::inline_math_suggestion(before_slice)
                    .map(|ans| (before_slice.ends_with('='), ans))
            });
        let mut accepted_inline = None;
        if let Some((needs_space, ans)) = &inline_ans
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
            && let Some((caret_c, _)) = &before_caret_opt
        {
            let ins = if *needs_space { format!(" {ans}") } else { ans.clone() };
            let byte_pos = text.char_indices().nth(*caret_c).map(|(b, _)| b).unwrap_or(text.len());
            text.insert_str(byte_pos, &ins);
            accepted_inline = Some(*caret_c + ins.chars().count());
        }
        let out = egui::TextEdit::multiline(&mut text)
            .id(edit_id)
            .layouter(&mut layouter)
            .frame(false)
            .desired_width((box_w - pad * 2.0).max(1.0) + 2.5)
            .desired_rows(1)
            .lock_focus(true)
            .hint_text(RichText::new("Type here").color(text_muted()))
            .margin(Margin::same(pad_i8))
            .show(ui);
        if let Some(new_c) = accepted_inline {
            set_cursor(ctx, edit_id, new_c);
        }
        if first {
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
        text_edited = out.response.changed() || accepted_inline.is_some();
        // Auto-shorthand `[] ` -> `[ ] ` at start of line, then continue lists on Enter.
        if out.response.changed()
            && let Some(range) = out.state.cursor.char_range()
            && range.primary.index == range.secondary.index
        {
            let cidx = range.primary.index;
            let chars: Vec<char> = text.chars().collect();
            let line_start = chars[..cidx.min(chars.len())]
                .iter()
                .rposition(|&c| c == '\n')
                .map(|p| p + 1)
                .unwrap_or(0);
            let line_prefix: String = chars[line_start..cidx.min(chars.len())].iter().collect();
            if let Some((replace_len, replacement)) = match line_prefix.as_str() {
                "[] " => Some((3usize, "[ ] ")),
                "- [] " => Some((5usize, "- [ ] ")),
                "* [] " => Some((5usize, "* [ ] ")),
                _ => None,
            } {
                let b0 = chars[..line_start].iter().map(|c| c.len_utf8()).sum::<usize>();
                let b1 = b0 + replace_len;
                text.replace_range(b0..b1, replacement);
                set_cursor(ctx, edit_id, line_start + replacement.chars().count());
            } else if let Some(prev) = before.as_deref()
                && let Some((t, cursor)) = textlist::continue_list(prev, &text, cidx)
            {
                text = t;
                set_cursor(ctx, edit_id, cursor);
            }
        }
        if let Some((_, ans)) = &inline_ans
            && accepted_inline.is_none()
            && let Some((caret_c, _)) = &before_caret_opt
        {
            let cursor_rect = out
                .galley
                .pos_from_ccursor(egui::text::CCursor::new(*caret_c))
                .translate(out.galley_pos.to_vec2());
            egui::Area::new(egui::Id::new(("tb_math_hint", tb_id)))
                .order(egui::Order::Tooltip)
                .fixed_pos(Pos2::new(cursor_rect.right() + 6.0, cursor_rect.top() - 2.0))
                .show(ctx, |ui| {
                    crate::ui::surfaces::frame(ui, 8, crate::ui::surfaces::Elevation::Pill, Margin::symmetric(8, 4), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                RichText::new(format!("= {ans}"))
                                    .size(12.0)
                                    .strong()
                                    .family(crate::ui::theme::mono_family())
                                    .color(accent_color()),
                            );
                            ui.label(RichText::new("Tab").size(10.5).color(text_muted()));
                        });
                    });
                });
        }
        // The field's own rect leaves out its margin; the box is the text plus padding all round.
        measured_h = out.galley.size().y + pad * 2.0;
    });
    ctx.data_mut(|d| d.insert_temp(first_id, false));

    let Some(tb) = app
        .open_docs
        .get_mut(tab_idx)
        .and_then(|d| d.notebook.pages.get_mut(p_idx))
        .and_then(|p| p.text_boxes.iter_mut().find(|t| t.id == tb_id))
    else {
        return TextBoxClose::DeselectAll;
    };
    tb.text = text;
    let box_rect = Rect::from_min_size(origin, Vec2::new(box_w, measured_h.max(tb.height * px_per_mm)));

    // ---- outline, side handles and the move grip (drawn above the text, interactive)
    let outline = box_rect.expand(1.0);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new(("tb_chrome", tb_id))));
    painter.rect_stroke(outline, 4.0, EguiStroke::new(1.5_f32, accent_color()), egui::StrokeKind::Middle);
    let mut moved = Vec2::ZERO;
    let (mut resized_l, mut resized_r) = (0.0f32, 0.0f32);
    for (left, c) in [(true, outline.left_center()), (false, outline.right_center())] {
        painter.circle_filled(c + Vec2::new(0.0, 1.0), 7.0, Color32::from_black_alpha(34));
        painter.circle_filled(c, 6.5, Color32::WHITE);
        painter.circle_stroke(c, 6.5, EguiStroke::new(1.5_f32, accent_color()));
        egui::Area::new(egui::Id::new(("tb_h", tb_id, left))).fixed_pos(c - Vec2::splat(13.0)).order(egui::Order::Tooltip).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            let d = resp.drag_delta().x / px_per_mm;
            if left { resized_l += d } else { resized_r += d }
        });
    }
    let mut dragging_move = false;
    {
        // Generous top move pill + bottom border drag strip so the box can be moved smoothly right after typing.
        let grip = Rect::from_center_size(Pos2::new(outline.center().x, outline.top()), Vec2::new(46.0, 16.0));
        painter.rect_filled(grip.translate(Vec2::new(0.0, 1.0)), 8.0, Color32::from_black_alpha(30));
        painter.rect_filled(grip, 8.0, accent_color());
        for dx in [-7.0_f32, 0.0, 7.0] {
            painter.circle_filled(grip.center() + Vec2::new(dx, 0.0), 1.5, Color32::WHITE);
        }
        egui::Area::new(egui::Id::new(("tb_move", tb_id))).fixed_pos(grip.min - Vec2::splat(4.0)).order(egui::Order::Tooltip).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(grip.size() + Vec2::splat(8.0), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            if resp.dragged() {
                dragging_move = true;
            }
            moved += resp.drag_delta() / px_per_mm;
        });
        let strip_w = (outline.width() - 28.0).max(24.0);
        let bottom_band = Rect::from_center_size(Pos2::new(outline.center().x, outline.bottom() + 2.0), Vec2::new(strip_w, 12.0));
        egui::Area::new(egui::Id::new(("tb_move_bot", tb_id))).fixed_pos(bottom_band.min).order(egui::Order::Tooltip).show(ctx, |ui| {
            let (_, resp) = ui.allocate_exact_size(bottom_band.size(), Sense::drag());
            if resp.hovered() || resp.dragged() {
                ctx.set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
            }
            if resp.dragged() {
                dragging_move = true;
            }
            moved += resp.drag_delta() / px_per_mm;
        });
    }

    // ---- capsule
    let mut cap = CapsuleOut::default();
    let screen = ctx.screen_rect().shrink(8.0);
    // Above the box; below it when the box is close to the top of the window.
    let above_room = outline.top() - screen.top();
    let anchor = if above_room < 90.0 { Rect::from_min_max(Pos2::new(outline.left(), outline.bottom() + 100.0), Pos2::new(outline.right(), outline.bottom() + 100.0)) } else { outline };
    let is_speaking = app.tts.is_active();
    let is_dictating = app.stt.is_active();
    let tool_rect = show_capsule(ctx, tb, tb_id, (anchor, screen), &mut color_open, (is_speaking, is_dictating), &mut cap);
    ctx.data_mut(|d| d.insert_temp(color_open_id, color_open));
    let cap_speak = cap.speak;
    let speak_slice = if cap_speak {
        let (sa, sb) = selection(ctx, edit_id, &tb.text);
        let (a, b) = (sa.min(sb), sa.max(sb));
        if a < b {
            tb.text.chars().skip(a).take(b - a).collect::<String>()
        } else {
            tb.text.clone()
        }
    } else {
        String::new()
    };

    // Ctrl/Cmd+B, I, U as in every word processor.
    let (b, i, u) = ctx.input_mut(|inp| {
        (
            inp.consume_key(egui::Modifiers::COMMAND, egui::Key::B),
            inp.consume_key(egui::Modifiers::COMMAND, egui::Key::I),
            inp.consume_key(egui::Modifiers::COMMAND, egui::Key::U),
        )
    });
    tb.bold ^= b;
    tb.italic ^= i;
    tb.underline ^= u;
    // Using the capsule must not take the caret away from the text (except in the font search box).
    let panel_open: u8 = ctx.data(|d| d.get_temp(egui::Id::new(("tb_panel", tb_id)))).unwrap_or(0);
    if panel_open != 1 && ctx.input(|inp| inp.pointer.any_released()) && ctx.input(|inp| inp.pointer.interact_pos()).is_some_and(|p| tool_rect.contains(p)) {
        ctx.memory_mut(|m| m.request_focus(edit_id));
    }

    let style_changed = (tb.font_size_pt - format.font_size_pt).abs() > 1e-3
        || (tb.line_spacing - format.line_spacing).abs() > 1e-3
        || (tb.letter_spacing - format.letter_spacing).abs() > 1e-3
        || tb.bold != format.bold
        || tb.italic != format.italic
        || tb.underline != format.underline
        || tb.align != format.align
        || tb.color != format.color
        || tb.font != format.font;

    // ---- apply drags
    if moved != Vec2::ZERO {
        tb.x = (tb.x + moved.x).clamp(0.0, (page_w_mm - tb.width).max(0.0));
        tb.y = (tb.y + moved.y).clamp(0.0, (page_h_mm - MIN_H_MM).max(0.0));
    }
    if resized_r != 0.0 {
        tb.width = (tb.width + resized_r).clamp(MIN_W_MM, (page_w_mm - tb.x).max(MIN_W_MM));
    }
    if resized_l != 0.0 {
        let new_w = (tb.width - resized_l).clamp(MIN_W_MM, (tb.x + tb.width).max(MIN_W_MM));
        tb.x += tb.width - new_w;
        tb.width = new_w;
    }
    // Never mutate stored height purely from zooming the canvas; update only when content, style, or width changed.
    if first || text_edited || style_changed || resized_l != 0.0 || resized_r != 0.0 || tb.height < MIN_H_MM {
        tb.height = (measured_h / px_per_mm).max(MIN_H_MM);
    }

    // ---- finish: Done/Esc -> exit edit to move handles; clicking anywhere outside -> full deselect
    let any_tb_drag = dragging_move || moved != Vec2::ZERO || resized_l != 0.0 || resized_r != 0.0;
    let clicked_out = !any_tb_drag
        && panel_open == 0
        && ctx.input(|i| i.pointer.primary_pressed())
        && ctx.input(|i| i.pointer.interact_pos()).is_some_and(|p| {
            !outline.expand(16.0).contains(p) && !tool_rect.expand(6.0).contains(p)
        });
    let close_reason = if clicked_out {
        TextBoxClose::DeselectAll
    } else if cap.done || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        TextBoxClose::KeepSelected
    } else {
        TextBoxClose::None
    };
    let closing = close_reason != TextBoxClose::None;
    let delete = cap.delete || (closing && tb.text.trim().is_empty());
    if closing || delete {
        ctx.data_mut(|d| {
            d.remove::<bool>(first_id);
            d.remove::<bool>(color_open_id);
        });
        ctx.memory_mut(|m| m.surrender_focus(edit_id));
    }
    if (closing || delete)
        && let Some(r) = ctx.data(|d| d.get_temp::<f32>(rot_id))
    {
        tb.rotation_deg = r;
        ctx.data_mut(|d| d.remove::<f32>(rot_id));
    }
    if clicked_out {
        mark_tb_dismissed(ctx);
    }
    let Some(doc) = app.open_docs.get_mut(tab_idx) else {
        return TextBoxClose::DeselectAll;
    };
    if text_edited || style_changed || any_tb_drag || b || i || u || delete {
        doc.dirty = true;
    }
    if delete {
        if let Some(pg) = doc.notebook.pages.get_mut(p_idx) {
            pg.text_boxes.retain(|t| t.id != tb_id);
        }
        doc.active_text_box_id = None;
        doc.lasso = Default::default();
        return TextBoxClose::DeselectAll;
    }
    if cap_speak {
        if app.tts.is_active() {
            app.tts.stop();
        } else {
            app.speak_text(&speak_slice, "Text box");
        }
    }
    if cap.dictate {
        app.toggle_dictation();
    }
    close_reason
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn textbox_scales_proportionally_on_zoom_out() {
        let tb = TextBox {
            x: 10.0,
            y: 10.0,
            width: 80.0,
            font_size_pt: 12.0,
            text: "Hello world zoom invariant layout".into(),
            ..Default::default()
        };

        let ratios: Vec<f32> = [4.0_f32, 2.0, 1.0, 0.6]
            .into_iter()
            .map(|ppm| {
                let wrap = (tb.width * ppm - 2.0 * pad_px(ppm)).max(1.0);
                let job = textbox_job(&tb, ppm, wrap);
                let px = job.sections[0].format.font_id.size;
                px / wrap
            })
            .collect();

        for r in &ratios[1..] {
            assert!((r - ratios[0]).abs() < 0.005, "zoom-out altered text/width ratio: {ratios:?}");
        }
    }
}
