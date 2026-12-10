use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Ui, Vec2};

use super::motion;
use super::theme::*;

/// Crisp custom-drawn vector icon kinds so Windows never falls back to missing emoji glyphs.
/// Unified stroke weight matched to UI body & heading weight.
#[allow(dead_code)]
pub const ICON_STROKE_WIDTH: f32 = 1.65;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    Home,
    Sidebar,
    Search,
    Sparkles,
    Undo,
    Redo,
    Lasso,
    Pen,
    FountainNib,
    BallpointNib,
    BrushNib,
    PencilNib,
    Highlighter,
    Eraser,
    Tape,
    /// Accessories menu (audio, ruler, zoom window).
    Accessories,
    Shapes,
    TextBox,
    Elements,
    StickyNote,
    Image,
    Laser,
    Ruler,
    Mic,
    ZoomBox,
    AddPage,
    Export,
    MoreDots,
    Present,
    SplitView,
    Folder,
    Star,
    StarFilled,
    Trash,
    Flashcards,
    Gear,
    Grid,
    List,
    Close,
    Plus,
    Bookmark,
    BookmarkFilled,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    ChevronDown,
    Minus,
    Check,
    Stop,
    Record,
    Play,
    Pause,
    Copy,
    Paste,
    Rotate,
    Hand,
    Swap,
    Palette,
    Radial,
    FinelinerNib,
    CalligraphyNib,
    /// The Procreate pen (imported brushes).
    ProcreateNib,
    Sun,
    Moon,
    Duplicate,
    Cut,
    ScaleUp,
    ScaleDown,
    FrontLayer,
    BackLayer,
    Table,
    Footnote,
    HeaderFooter,
    AlignGuides,
    NumberList,
    CheckList,
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignJustify,
    IndentIn,
    IndentOut,
    Diamond,
    Connector,
    Calendar,
    Clock,
    ReadOnly,
    Filter,
    Bell,
    Print,
    People,
    Mirror,
    Cloud,
    Page,
    Camera,
    Import,
    Speaker,
    Translate,
    Airplane,
    Rocket,
    SparkleWand,
    Coffee,
    Compass,
    Globe,
    GraphNetwork,
    DatabaseGrid,
    InfiniteCanvas,
    Terminal,
    Lightbulb,
    Flame,
    MusicNote,
    Headphones,
    PaletteFun,
    Ticket,
    Seat,
    Trophy,
    Magnet,
    Rainbow,
}

impl IconKind {
    /// Every icon, for the gallery and the drawing smoke test.
    pub const ALL: &'static [IconKind] = {
        use IconKind::*;
        &[
            Home, Sidebar, Search, Sparkles, Undo, Redo, Lasso, Pen, FountainNib, BallpointNib, BrushNib, PencilNib,
            Highlighter, Eraser, Tape, Accessories, Shapes, TextBox, Elements, StickyNote, Image, Laser, Ruler, Mic, ZoomBox, AddPage,
            Export, MoreDots, Present, SplitView, Folder, Star, StarFilled, Trash, Flashcards, Gear, Grid, List, Close,
            Plus, Bookmark, BookmarkFilled, ChevronLeft, ChevronRight, ChevronUp, ChevronDown, Minus, Check, Stop,
            Record, Play, Pause, Copy, Paste, Rotate, Hand, Swap, Palette, Radial, FinelinerNib, CalligraphyNib, ProcreateNib, Sun, Moon, Duplicate, Cut, ScaleUp,
            ScaleDown, FrontLayer, BackLayer, Table, Footnote, HeaderFooter, AlignGuides, NumberList, CheckList,
            AlignLeft, AlignCenter, AlignRight, AlignJustify, IndentIn, IndentOut, Diamond, Connector, Calendar, Clock, ReadOnly,
            Filter, Bell, Print, People, Mirror, Cloud, Page, Camera, Import, Speaker, Translate,
            Airplane, Rocket, SparkleWand, Coffee, Compass, Globe, GraphNetwork, DatabaseGrid, InfiniteCanvas, Terminal,
            Lightbulb, Flame, MusicNote, Headphones, PaletteFun, Ticket, Seat, Trophy, Magnet, Rainbow,
        ]
    };
}

struct ButtonLook {
    radius: u8,
    active_fill: Color32,
    hover_fill: Color32,
    fg: Color32,
    fg_active: Color32,
}

/// Shared icon-button core. Feedback rules (docs/MOTION.md):
///  * the pressed state shows on pointer-DOWN, not on release, and shrinks the icon to 0.96;
///  * hover / active fills fade with a short ease (never ease-in) and retarget mid-flight;
///  * hover is gated off while the user is on touch/pen (no phantom hovers);
///  * each allocated control owns its hit area, including on touch devices.
fn icon_button(ui: &mut Ui, icon: IconKind, active: bool, tooltip: &str, size: f32, look: ButtonLook) -> Response {
    let ctx = ui.ctx().clone();
    let touch = motion::touch(&ctx);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let id = resp.id;
        let hovered = resp.hovered() && !touch;
        if hovered {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let pressed = resp.is_pointer_button_down_on();
        let hov = motion::tween(&ctx, id.with("hov"), hovered as u8 as f32, 0.12, motion::EASE);
        let act = motion::tween(&ctx, id.with("act"), active as u8 as f32, 0.10, motion::EASE_OUT);
        // press: instant in, quick ease-out back
        let prs = motion::tween_move(&ctx, id.with("prs"), pressed as u8 as f32, if pressed { 0.08 } else { 0.16 }, motion::EASE_OUT);
        let painter = ui.painter();
        let r = CornerRadius::same(look.radius);
        if hov > 0.01 && act < 0.99 {
            painter.rect_filled(rect, r, look.hover_fill.gamma_multiply(hov * (1.0 - act)));
        }
        if act > 0.01 {
            painter.rect_filled(rect, r, look.active_fill.gamma_multiply(act));
        }
        if prs > 0.01 {
            painter.rect_filled(rect, r, Color32::from_black_alpha((38.0 * prs) as u8));
        }
        if act > 0.5 {
            super::theme::top_highlight(
                painter,
                rect,
                f32::from(look.radius),
                if is_dark() { 26 } else { 110 },
            );
        }
        if resp.has_focus() {
            painter.rect_stroke(
                rect.expand(1.5),
                f32::from(look.radius) + 1.5,
                egui::Stroke::new(2.0_f32, accent_color().gamma_multiply(0.85)),
                egui::StrokeKind::Outside,
            );
        }
        let fg = look.fg.lerp_to_gamma(look.fg_active, act);
        // pop: crisp critically-damped Apple tactile settle
        let now = ctx.input(|i| i.time);
        let pop_key = id.with("pop_t");
        if resp.clicked() {
            ctx.data_mut(|d| d.insert_temp(pop_key, now));
        }
        let pop = match ctx.data(|d| d.get_temp::<f64>(pop_key)) {
            Some(t0) if !motion::reduced(&ctx) && (now - t0) < 0.30 => {
                ctx.request_repaint();
                0.93 + 0.07 * super::widgets::spring_curve((now - t0) as f32, 0.24, 0.88)
            }
            _ => 1.0,
        };
        let prs_scale = motion::press_scale(&ctx, id, pressed, hovered);
        let scale = prs_scale * pop;
        let icon_rect = Rect::from_center_size(rect.center(), (rect.shrink(size * 0.22)).size() * scale);
        // The selected tool's glyph is drawn heavier, as GoodNotes does.
        let w = if act > 0.5 { super::svg_icons::active_weight() } else { super::svg_icons::default_weight() };
        super::svg_icons::with_weight(w, || paint_icon(painter, icon_rect, icon, fg));
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip));
    crate::demo::target(tooltip, resp.rect);
    resp
}

/// Interactive square toolbar button with crisp vector icon rendering.
pub fn toolbar_icon_button(ui: &mut Ui, icon: IconKind, active: bool, tooltip: &str, size: f32) -> Response {
    toolbar_icon(ui, icon, active, tooltip, size, false).on_hover_text(tooltip)
}

pub fn dock_icon_button(ui: &mut Ui, icon: IconKind, active: bool, tooltip: &str, size: f32) -> Response {
    toolbar_icon(ui, icon, active, tooltip, size, true)
}

fn toolbar_icon(ui: &mut Ui, icon: IconKind, active: bool, tooltip: &str, size: f32, dock: bool) -> Response {
    let light = !dock && toolbar_is_light();
    icon_button(
        ui,
        icon,
        active,
        tooltip,
        size,
        ButtonLook {
            radius: 12,
            active_fill: if dock { Color32::from_gray(49) } else { toolbar_active_pill() },
            hover_fill: if dock { Color32::TRANSPARENT } else if light { Color32::from_black_alpha(14) } else { Color32::from_white_alpha(26) },
            fg: if dock { Color32::from_gray(195) } else { toolbar_icon_fg() },
            fg_active: if dock { Color32::WHITE } else { toolbar_active_fg() },
        },
    )
}

/// Interactive icon button tailored to the document tab bar foreground contrast.
pub fn tab_bar_icon_button(ui: &mut Ui, icon: IconKind, active: bool, tooltip: &str, size: f32) -> Response {
    let light = tab_bar_is_light();
    let fg = tab_bar_icon_fg();
    icon_button(
        ui,
        icon,
        active,
        tooltip,
        size,
        ButtonLook {
            radius: 8,
            active_fill: if light { accent_color().gamma_multiply(0.14) } else { toolbar_active_pill() },
            hover_fill: if light { Color32::from_black_alpha(12) } else { Color32::from_white_alpha(26) },
            fg,
            fg_active: if light { accent_color() } else { toolbar_active_fg() },
        },
    ).on_hover_text(tooltip)
}

/// A toolbar icon button whose glyph keeps one colour (for destructive actions).
pub fn icon_button_tinted(ui: &mut Ui, icon: IconKind, tooltip: &str, size: f32, color: Color32) -> Response {
    icon_button(
        ui,
        icon,
        false,
        tooltip,
        size,
        ButtonLook { radius: 8, active_fill: color.gamma_multiply(0.15), hover_fill: color.gamma_multiply(0.12), fg: color, fg_active: color },
    ).on_hover_text(tooltip)
}

/// Adaptive surface icon button (used inside floating pills, light/dark panels, and library header).
pub fn dark_icon_button(ui: &mut Ui, icon: IconKind, active: bool, tooltip: &str, size: f32) -> Response {
    icon_button(
        ui,
        icon,
        active,
        tooltip,
        size,
        ButtonLook {
            radius: 12,
            // GPUI: the selected tool is a pale blue tile with a blue glyph.
            active_fill: if super::theme::is_dark() { accent_color().gamma_multiply(0.35) } else { Color32::from_rgb(0xE6, 0xEE, 0xFB) },
            hover_fill: toolbar_hover(),
            fg: icon_fg(),
            fg_active: accent_color(),
        },
    ).on_hover_text(tooltip)
}

/// Capsule button: leading icon, label and an optional trailing icon (for example a chevron).
/// 32 px high, 12 px side padding, 8 px gap: all on the grid. Returns the click response.
pub fn pill_button(ui: &mut Ui, leading: Option<IconKind>, label: &str, trailing: Option<IconKind>, fill: Color32, fg: Color32) -> Response {
    let font = egui::FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let flat = fill.a() == 0;
    let icon = 14.0_f32;
    let pad = if flat { 8.0 } else { 10.0 };
    let gap = 6.0;
    let mut w = pad * 2.0 + galley.size().x;
    if leading.is_some() {
        w += icon + gap;
    }
    if trailing.is_some() {
        w += icon + gap;
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx().clone();
        let hov = motion::tween(&ctx, resp.id.with("hov"), (resp.hovered() && !motion::touch(&ctx)) as u8 as f32, 0.12, motion::EASE);
        let prs = motion::tween_move(&ctx, resp.id.with("prs"), resp.is_pointer_button_down_on() as u8 as f32, 0.1, motion::EASE_OUT);
        let body = rect.scale_from_center(1.0 - 0.03 * prs);
        let p = ui.painter();
        p.rect_filled(body, 8, fill);
        if hov > 0.01 {
            p.rect_filled(body, 8, if flat { toolbar_hover().gamma_multiply(hov) } else { Color32::from_white_alpha((28.0 * hov) as u8) });
        }
        let mut x = body.left() + pad;
        if let Some(i) = leading {
            paint_icon(p, Rect::from_center_size(Pos2::new(x + icon * 0.5, body.center().y), Vec2::splat(icon)), i, fg);
            x += icon + gap;
        }
        p.galley(Pos2::new(x, body.center().y - galley.size().y * 0.5), galley.clone(), fg);
        x += galley.size().x + gap;
        if let Some(i) = trailing {
            paint_icon(p, Rect::from_center_size(Pos2::new(x + icon * 0.5, body.center().y), Vec2::splat(icon * 0.7)), i, fg);
        }
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));
    resp
}

/// Menu row: 32 px high, 16 px icon, 8 px gap, full width, grid padding. Use inside popups so
/// every menu item carries an icon.
pub fn menu_row(ui: &mut Ui, icon: IconKind, label: &str) -> Response {
    menu_row_tinted(ui, icon, label, None)
}

/// [`menu_row`] with an optional colour for both icon and label (destructive actions).
pub fn menu_row_tinted(ui: &mut Ui, icon: IconKind, label: &str, tint: Option<Color32>) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(160.0), MENU_ROW_HEIGHT * surface_density()), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx().clone();
        let hov = motion::tween(&ctx, resp.id.with("hov"), (resp.hovered() && !motion::touch(&ctx)) as u8 as f32, 0.10, motion::EASE);
        let prs = motion::press_scale(&ctx, resp.id, resp.is_pointer_button_down_on(), false);
        let p = ui.painter();
        if hov > 0.01 {
            p.rect_filled(rect, 8, toolbar_hover().gamma_multiply(hov));
        }
        let fg = tint.unwrap_or_else(text_primary);
        let ic_col = tint.unwrap_or_else(icon_fg);
        paint_icon(
            p,
            Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(ICON_SIZE * prs)),
            icon,
            ic_col,
        );
        p.text(Pos2::new(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(FONT_ROW), fg);
    }
    resp
}

/// The icon for a known command label, so every menu and drawer row carries one.
pub fn icon_for_label(label: &str) -> Option<IconKind> {
    use IconKind::*;
    Some(match label {
        "Insert Image onto Page..." | "Import stationery image\u{2026}" => Image,
        "Import Pages from PDF / .notes..." | "Import Pages..." | "Insert Page Before" | "Insert Page After" => AddPage,
        "+ Page" => Plus,
        "Duplicate Page" => Duplicate,
        "Rotate Page 90\u{b0}" | "Rotate 90 deg" => Rotate,
        "Export .notes Archive (ZIP)" | "Back up library..." => Export,
        "Copy LaTeX" | "Copy MathML" | "Copy Markdown" => Copy,
        "Solve & Teach Me" => Sparkles,
        "Recognize Text (OCR)" | "Recognize Page (OCR)" => Sparkles,
        "Cancel OCR" => Stop,
        "Insert as Note Text" | "Insert recognized text as a text box" => TextBox,
        "Recognize handwriting on this device" => Pen,
        "Scan Notebook" => Search,
        "Translate" | "Translate…" => Translate,
        "Dictate" | "Stop Dictation" => Mic,
        "Stamp on Page" => Elements,
        "Group ink for manual labeling" => Lasso,
        "Auto Flashcards" => Flashcards,
        "Build Mind Map" => Shapes,
        "Stop Recording" | "Stop" => Stop,
        "Close" => Close,
        "Move Up" => ChevronUp,
        "Move Down" => ChevronDown,
        "Delete Page" | "Delete Permanently" | "Move to Trash" | "Trash" | "Delete" => Trash,
        "Restore Folder" | "Restore" | "Restore..." => Undo,
        "Open Folder" | "Open" => Folder,
        "Rename" => TextBox,
        "Toggle Favorite" => Star,
        _ => return None,
    })
}

fn is_destructive(label: &str) -> bool {
    label.contains("Delete") || label.contains("Trash")
}

/// A full-width menu or drawer row for `label`, with consistent height and leading icon.
pub fn row_for(ui: &mut Ui, label: &str) -> Response {
    let ic = icon_for_label(label).unwrap_or(IconKind::Page);
    menu_row_tinted(ui, ic, label, is_destructive(label).then_some(ACCENT_DANGER))
}

/// A compact (24 px) icon button for tight rows, with the label as its tooltip.
pub fn compact_for(ui: &mut Ui, label: &str) -> Response {
    match icon_for_label(label) {
        Some(icon) if is_destructive(label) => icon_button_tinted(ui, icon, label, super::grid::COMPACT, ACCENT_DANGER),
        Some(icon) => dark_icon_button(ui, icon, false, label, super::grid::COMPACT),
        None => ui.small_button(label),
    }
}

/// The Goodnotes folder: a flat, soft-cornered folder in two tones. The back plate and its tab are
/// a shade darker than the front flap, which has a thin lighter lip along its top edge.
pub fn paint_folder_art(painter: &Painter, rect: Rect, color: [u8; 3]) {
    paint_folder_peek_art(painter, rect, color, 0.0);
}

/// Folder Peek folder art: two concentric inner document sheets peek out smoothly as `peek` goes `0..=1`.
pub fn paint_folder_peek_art(painter: &Painter, rect: Rect, color: [u8; 3], peek: f32) {
    let peek = peek.clamp(0.0, 1.0);
    let base = Color32::from_rgb(color[0], color[1], color[2]);
    let back = Color32::from_rgb(
        (color[0] as f32 * 0.78) as u8,
        (color[1] as f32 * 0.78) as u8,
        (color[2] as f32 * 0.78) as u8,
    );
    let r = (rect.height() * 0.11).round().clamp(6.0, 16.0) as u8;
    let tab = Rect::from_min_size(rect.min, Vec2::new(rect.width() * 0.40, rect.height() * 0.28));
    painter.rect_filled(tab, CornerRadius { nw: r, ne: r, sw: 0, se: 0 }, back);
    let plate = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + rect.height() * 0.12), rect.max);
    painter.rect_filled(plate, CornerRadius { nw: 0, ne: r, sw: r, se: r }, back);

    // Peeking inner sheets (subtle at rest, rise smoothly on hover)
    let sheet_r = (r.saturating_sub(4)).max(4);
    let lift_back = rect.height() * (0.04 + 0.13 * peek);
    let lift_front = rect.height() * (0.02 + 0.08 * peek);
    let back_sheet = Rect::from_min_size(
        Pos2::new(rect.left() + rect.width() * 0.14, rect.top() + rect.height() * 0.20 - lift_back),
        Vec2::new(rect.width() * 0.72, rect.height() * 0.42),
    );
    let front_sheet = Rect::from_min_size(
        Pos2::new(rect.left() + rect.width() * 0.09, rect.top() + rect.height() * 0.23 - lift_front),
        Vec2::new(rect.width() * 0.82, rect.height() * 0.44),
    );
    painter.rect_filled(back_sheet, CornerRadius::same(sheet_r), Color32::from_gray(230));
    painter.rect_filled(front_sheet, CornerRadius::same(sheet_r), Color32::from_gray(249));
    painter.rect_stroke(front_sheet, CornerRadius::same(sheet_r), egui::Stroke::new(1.0_f32, Color32::from_black_alpha(18)), egui::StrokeKind::Inside);

    // Front flap (no harsh top white lip)
    let flap = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + rect.height() * 0.27), rect.max);
    painter.rect_filled(flap, CornerRadius::same(r), base);
}

pub fn paint_icon(painter: &Painter, r: Rect, icon: IconKind, color: Color32) {
    // The NoteSys icon pack, rasterised exactly (round caps, concave and even-odd fills) and cached
    // as one texture per size. The vector catalog renderer stays for morph transitions and as a
    // fallback; hand-drawn glyphs only if neither knows the icon.
    if super::svg_icons::paint(painter, r, icon, color) {
        return;
    }
    if super::morph_icons::paint_icon_kind(painter, r, icon, color) {
        return;
    }
    super::iconset::draw(painter, r, icon, color);
}

/// Developer gallery of every icon, large and at toolbar size, in both colours.
pub fn show_gallery(ctx: &egui::Context) {
    egui::CentralPanel::default().show(ctx, |ui| {
        for row in IconKind::ALL.chunks(20) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(10.0, 4.0);
                for icon in row.iter().copied() {
                    ui.vertical(|ui| {
                        ui.set_width(56.0);
                        let (big, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                        ui.painter().rect_filled(big, 8, fill_soft());
                        paint_icon(ui.painter(), big.shrink(6.0), icon, icon_fg());
                        let (small, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                        paint_icon(ui.painter(), small, icon, accent_color());
                        ui.label(egui::RichText::new(format!("{icon:?}")).size(8.5));
                    });
                }
            });
            ui.add_space(6.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_paints_something_inside_its_box() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::splat(20.0));
        let mut bad = Vec::new();
        for icon in IconKind::ALL.iter().copied() {
            let out = ctx.run(Default::default(), |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::background());
                paint_icon(&painter, rect, icon, Color32::WHITE);
            });
            let mut bounds = Rect::NOTHING;
            for clipped in &out.shapes {
                bounds = bounds.union(clipped.shape.visual_bounding_rect());
            }
            if !bounds.is_positive() {
                bad.push(format!("{icon:?} drew nothing"));
            } else if !rect.expand(1.0).contains_rect(bounds) {
                // 1 px of overdraw is the half stroke width; more means the glyph is mis-sized.
                bad.push(format!("{icon:?} spills outside its box: {bounds:?}"));
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn icon_list_has_no_duplicates() {
        for (i, a) in IconKind::ALL.iter().enumerate() {
            assert!(!IconKind::ALL[i + 1..].contains(a), "{a:?} listed twice");
        }
    }
}
