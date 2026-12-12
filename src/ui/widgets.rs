//! Apple-style controls: iOS switch, segmented control with a springing selection pill, and
//! bouncy (underdamped spring) text entrances.

use egui::{Color32, FontId, Pos2, Rect, Response, RichText, Sense, Ui, Vec2};

use super::motion;
use super::theme::*;

/// Apple animated toggle switch with label (powered by `glass_controls`).
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    ui.horizontal(|ui| {
        let resp = super::glass_controls::liquid_switch(ui, on);
        ui.add_space(6.0);
        let wrap = if label.len() > 28 {
            egui::TextWrapMode::Wrap
        } else {
            egui::TextWrapMode::Extend
        };
        ui.add(egui::Label::new(RichText::new(label).size(FONT_ROW).color(text_primary())).wrap_mode(wrap).selectable(false));
        resp
    })
    .inner
}

/// Borderless Apple segmented control with spring-gliding neutral pill and crisp readable contrast.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, items: &[(T, &str)]) -> bool {
    if items.is_empty() {
        return false;
    }
    let mut changed = false;
    let seg_h = 28.0 * surface_density();
    let font = FontId::proportional(FONT_SECTION);
    let widths: Vec<f32> = items
        .iter()
        .map(|(_, l)| ui.fonts(|f| f.layout_no_wrap((*l).to_string(), font.clone(), Color32::WHITE).size().x) + 18.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total, seg_h + 4.0), Sense::hover());
    ui.painter().rect_filled(rect, 8.0, seg_track());

    let mut x = rect.left() + 2.0;
    let mut cells = Vec::with_capacity(items.len());
    for w in &widths {
        cells.push(Rect::from_min_size(Pos2::new(x, rect.top() + 2.0), Vec2::new(*w, seg_h)));
        x += w;
    }

    let sel = items.iter().position(|(v, _)| v == value).unwrap_or(0);
    let pill_id = ui.id().with("seg_pill");
    let px = motion::spring_to(
        ui.ctx(),
        pill_id.with("x"),
        cells[sel].left(),
        motion::FEEL_GLIDE.response(),
        motion::FEEL_GLIDE.ratio(),
    );
    let pw = motion::spring_to(
        ui.ctx(),
        pill_id.with("w"),
        widths[sel],
        motion::FEEL_GLIDE.response(),
        motion::FEEL_GLIDE.ratio(),
    );
    let pill = Rect::from_min_size(Pos2::new(px, rect.top() + 2.0), Vec2::new(pw, seg_h));
    ui.painter().add(
        egui::Shadow {
            offset: [0, 1],
            blur: 3,
            spread: 0,
            color: Color32::from_black_alpha(if is_dark() { 68 } else { 22 }),
        }
        .as_shape(pill, 6),
    );
    ui.painter().rect_filled(pill, 6.0, seg_pill());
    ui.painter().rect_stroke(
        pill,
        6.0,
        egui::Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.45)),
        egui::StrokeKind::Inside,
    );
    top_highlight(ui.painter(), pill, 6.0, if is_dark() { 28 } else { 150 });

    for (i, (v, label)) in items.iter().enumerate() {
        let r = cells[i];
        let resp = ui.interact(r, pill_id.with(i), Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let active = *v == *value;
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            *label,
            font.clone(),
            if active { text_primary() } else { text_secondary() },
        );
        if resp.has_focus() {
            ui.painter().rect_stroke(
                r.expand(1.0),
                7.0,
                egui::Stroke::new(2.0_f32, accent_color().gamma_multiply(0.85)),
                egui::StrokeKind::Outside,
            );
        }
        if resp.clicked() && *v != *value {
            *value = *v;
            changed = true;
        }
    }
    changed
}

/// Underdamped spring step response (0 -> 1, overshooting): Apple-style bounce.
/// `response` ~ seconds to first reach the target, `zeta` < 1 bounces.
pub fn spring_curve(t: f32, response: f32, zeta: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let w = std::f32::consts::TAU / response.max(0.05);
    let wd = w * (1.0 - zeta * zeta).sqrt();
    1.0 - (-zeta * w * t).exp() * ((wd * t).cos() + zeta * w / wd * (wd * t).sin())
}

/// Clean static display/heading label (no distracting word-by-word bounce).
pub fn bouncy_label(ui: &mut Ui, _id_src: &str, text: &str, size: f32, color: Color32, family: egui::FontFamily) -> Response {
    let font = FontId::new(size, family);
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, color, extra_letter_spacing: tracking_for(size), ..Default::default() });
    ui.label(job)
}

/// Bare Apple animated Liquid Glass switch (no label) for grouped-list rows.
pub fn switch(ui: &mut Ui, on: &mut bool) -> Response {
    super::glass_controls::liquid_switch(ui, on)
}

/// Inset-grouped list section: compact header, rounded GoodNotes card, hairline-separated rows, optional footnote.
pub fn group(ui: &mut Ui, header: &str, footer: &str, rows: impl FnOnce(&mut Ui)) {
    if header.is_empty() {
        ui.add_space(4.0);
    }
    if !header.is_empty() {
        ui.add_space(12.0);
        all_caps_label(ui, header, 11.0, text_muted());
        ui.add_space(4.0);
    }
    let grp = egui::Frame::new()
        .fill(card_fill())
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(16, 0))
        .stroke(egui::Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            rows(ui);
        });
    if is_dark() {
        top_highlight(ui.painter(), grp.response.rect, 12.0, 16);
    }
    if !footer.is_empty() {
        ui.add_space(4.0);
        ui.label(RichText::new(footer).size(11.5).color(text_muted()));
    }
}

/// Standard NoteSys content card.
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    card_selected(ui, false, add);
}

/// Selectable NoteSys card: highlights border and fill when `selected` is true.
pub fn card_selected(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui)) {
    let resp = egui::Frame::new()
        .fill(if selected { sidebar_active() } else { card_fill() })
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .stroke(egui::Stroke::new(
            1.0_f32,
            if selected { accent_color() } else { border_subtle() },
        ))
        .show(ui, add);
    if selected {
        ui.painter().rect_stroke(
            resp.response.rect.expand(1.0),
            13.0,
            egui::Stroke::new(2.0_f32, accent_color().gamma_multiply(0.22)),
            egui::StrokeKind::Outside,
        );
    }
    if is_dark() {
        top_highlight(ui.painter(), resp.response.rect, 12.0, if selected { 26 } else { 14 });
    }
}

/// One list row: label on the left, `right` content on the right; hairline above unless first.
pub fn row<R>(ui: &mut Ui, first: bool, label: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    row_icon(ui, first, None, label, right)
}

/// List row with optional leading icon, consistent `FONT_ROW` typography and `ROW_HEIGHT`.
pub fn row_icon<R>(
    ui: &mut Ui,
    first: bool,
    icon: Option<super::icons::IconKind>,
    label: &str,
    right: impl FnOnce(&mut Ui) -> R,
) -> R {
    if !first {
        let y = ui.cursor().top();
        let x0 = ui.min_rect().left() + if icon.is_some() { 30.0 } else { 0.0 };
        ui.painter().hline(x0..=ui.max_rect().right(), y, egui::Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
    }
    let h = ROW_HEIGHT * surface_density();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    if let Some(ic) = icon {
        let (ir, _) = child.allocate_exact_size(Vec2::splat(ICON_SIZE), Sense::hover());
        super::icons::paint_icon(child.painter(), ir, ic, text_secondary());
        child.add_space(6.0);
    }
    child.label(RichText::new(label).size(FONT_ROW).color(text_primary()));
    child.add_space(8.0);
    child
        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.push_id(label, right).inner
        })
        .inner
}

/// Navigation row (label, value, chevron) -> clicked.
pub fn nav_row(ui: &mut Ui, first: bool, label: &str, value: &str) -> bool {
    nav_row_icon(ui, first, None, label, value)
}

/// Navigation row with optional leading icon, consistent `FONT_ROW` typography and hover tween.
pub fn nav_row_icon(ui: &mut Ui, first: bool, icon: Option<super::icons::IconKind>, label: &str, value: &str) -> bool {
    let hit = Rect::from_min_size(ui.next_widget_position(), Vec2::new(ui.available_width(), ROW_HEIGHT * surface_density()));
    row_icon(ui, first, icon, label, |ui| {
        let (cr, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        super::svg_icons::paint_named(ui.painter(), cr, "chevron_right", text_muted());
        if !value.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(value).size(FONT_ROW).color(text_muted()));
        }
    });
    let resp = ui.interact(hit, ui.id().with(("navhit", label)), Sense::click());
    let hov = motion::tween(ui.ctx(), resp.id.with("nhov"), (resp.hovered() && !motion::touch(ui.ctx())) as u8 as f32, 0.12, motion::EASE);
    if hov > 0.01 {
        ui.painter().rect_filled(hit.shrink2(Vec2::new(-6.0, 2.0)), 8.0, toolbar_hover().gamma_multiply(hov));
    }
    resp.clicked()
}

/// Checkmark row (single-choice lists like Sensitivity: Low / Medium / High).
pub fn check_row(ui: &mut Ui, first: bool, label: &str, checked: bool) -> bool {
    let hit = Rect::from_min_size(ui.next_widget_position(), Vec2::new(ui.available_width(), ROW_HEIGHT * surface_density()));
    row(ui, first, label, |ui| {
        if checked {
            let (cr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            super::svg_icons::paint_named(ui.painter(), cr, "check", accent_color());
        }
    });
    let resp = ui.interact(hit, ui.id().with(("chk", label)), Sense::click());
    let hov = motion::tween(ui.ctx(), resp.id.with("chov"), (resp.hovered() && !motion::touch(ui.ctx())) as u8 as f32, 0.12, motion::EASE);
    if hov > 0.01 {
        ui.painter().rect_filled(hit.shrink2(Vec2::new(-6.0, 2.0)), 8.0, toolbar_hover().gamma_multiply(hov));
    }
    resp.clicked()
}

/// Trailing mark of a [`menu_item`].
#[derive(Clone, Copy, PartialEq)]
pub enum Trail {
    None,
    Chevron,
    Check(bool),
}

/// One popover row: optional leading icon, a title with an optional grey subtitle, and a
/// trailing check or chevron. Rows share a group card and are separated by hairlines.
pub fn menu_item(ui: &mut Ui, first: bool, icon: Option<super::icons::IconKind>, title: &str, subtitle: Option<&str>, trail: Trail) -> Response {
    const LEAD: f32 = 30.0;
    if !first {
        let y = ui.cursor().top();
        let x0 = ui.min_rect().left() + if icon.is_some() { LEAD } else { 0.0 };
        ui.painter().hline(x0..=ui.max_rect().right(), y, egui::Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
    }
    let h = (if subtitle.is_some() { 46.0 } else { MENU_ROW_HEIGHT }) * surface_density();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    let hov = motion::tween(ui.ctx(), resp.id.with("menu_hover"), (resp.hovered() && !motion::touch(ui.ctx())) as u8 as f32, 0.12, motion::EASE);
    let prs = motion::press_scale(ui.ctx(), resp.id, resp.is_pointer_button_down_on(), false);
    if hov > 0.01 {
        ui.painter().rect_filled(rect, 8.0, toolbar_hover().gamma_multiply(hov));
    }
    let mut x = rect.left() + 2.0;
    if let Some(ic) = icon {
        let r = Rect::from_center_size(Pos2::new(rect.left() + 12.0, rect.center().y), Vec2::splat(ICON_SIZE * prs));
        super::icons::paint_icon(ui.painter(), r, ic, text_primary());
        x += LEAD;
    }
    let trail_space = if matches!(trail, Trail::None) { 8.0 } else { 24.0 };
    let max_w = (rect.right() - trail_space - x).max(20.0);
    let title_font = egui::FontId::proportional(FONT_ROW);
    let shown = fit_text(ui, title, &title_font, max_w);
    match subtitle {
        Some(sub) => {
            let sub_font = egui::FontId::proportional(FONT_SUBTITLE);
            let sub_shown = fit_text(ui, sub, &sub_font, max_w);
            ui.painter().text(Pos2::new(x, rect.center().y - 8.0), egui::Align2::LEFT_CENTER, shown, title_font, text_primary());
            ui.painter().text(Pos2::new(x, rect.center().y + 9.0), egui::Align2::LEFT_CENTER, sub_shown, sub_font, text_muted());
        }
        None => {
            ui.painter().text(Pos2::new(x, rect.center().y), egui::Align2::LEFT_CENTER, shown, title_font, text_primary());
        }
    }
    let tr = Rect::from_center_size(Pos2::new(rect.right() - 10.0, rect.center().y), Vec2::splat(15.0));
    match trail {
        Trail::Chevron => super::icons::paint_icon(ui.painter(), tr, super::icons::IconKind::ChevronRight, text_muted()),
        Trail::Check(true) => super::icons::paint_icon(ui.painter(), tr, super::icons::IconKind::Check, accent_color()),
        _ => {}
    }
    resp
}

/// `text` cut to fit `max_w` with an ellipsis (never mid-glyph, never silently clipped).
pub fn fit_text(ui: &Ui, text: &str, font: &egui::FontId, max_w: f32) -> String {
    let width = |s: &str| ui.painter().layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x;
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand: String = chars[..mid].iter().collect::<String>().trim_end().to_string() + "\u{2026}";
        if width(&cand) <= max_w { lo = mid } else { hi = mid - 1 }
    }
    chars[..lo].iter().collect::<String>().trim_end().to_string() + "\u{2026}"
}

/// Uppercase text layout job applying 5%..12% optical tracking.
pub fn all_caps_job(text: &str, size: f32, tracking_ratio: f32, color: Color32, semibold: bool) -> egui::text::LayoutJob {
    let clamped = tracking_ratio.clamp(
        notesys_design_system::tokens::typography::TRACKING_CAPS_MIN,
        notesys_design_system::tokens::typography::TRACKING_CAPS_MAX,
    );
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &text.to_uppercase(),
        0.0_f32,
        egui::TextFormat {
            font_id: FontId::new(size, if semibold { semibold_family() } else { egui::FontFamily::Proportional }),
            color,
            extra_letter_spacing: caps_tracking_for(size, clamped),
            ..Default::default()
        },
    );
    job
}

/// Compact uppercase section/eyebrow label with optical all-caps tracking (5%..12%).
pub fn all_caps_label(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    let job = all_caps_job(
        text,
        size,
        notesys_design_system::tokens::typography::TRACKING_CAPS_DEFAULT,
        color,
        true,
    );
    ui.add(egui::Label::new(job).selectable(false))
}

/// Small tracked uppercase section label above a group.
pub fn section_label(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    all_caps_label(ui, text, FONT_SUBTITLE, text_secondary());
    ui.add_space(4.0);
}

/// Result of a modal [`sheet`].
#[derive(Default, Clone, Copy)]
pub struct SheetOut {
    pub cancel: bool,
    pub done: bool,
}

/// An iPad-style modal sheet: dimmed scrim, a rounded surface and a `Cancel | title | Done`
/// header. Clicking the scrim cancels.
pub fn sheet(ctx: &egui::Context, id: &str, title: &str, done_label: &str, width: f32, max_h: f32, add: impl FnOnce(&mut Ui)) -> SheetOut {
    let mut out = SheetOut::default();
    let screen = ctx.screen_rect();
    let width = width.min(screen.width() - 32.0);
    let max_h = max_h.min(screen.height() - 32.0);
    let dark = is_dark();
    super::surfaces::paint_modal_backdrop_blur(ctx, egui::Id::new(id), dark);
    let modal = egui::Modal::new(egui::Id::new(id))
        .frame(egui::Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(if dark { 80 } else { 32 }))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, egui::Margin::symmetric(20, 16), |ui| {
                ui.set_width(width - 40.0);
                ui.horizontal(|ui| {
                    ui.set_height(32.0);
                    let header = ui.max_rect();
                    if ui.add(egui::Button::new(RichText::new("Cancel").size(FONT_ROW).color(accent_color())).frame(false)).clicked() {
                        out.cancel = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !done_label.is_empty() && ui.add(egui::Button::new(RichText::new(done_label).size(FONT_ROW).color(accent_color()).strong()).frame(false)).clicked() {
                            out.done = true;
                        }
                        ui.painter().text(header.center(), egui::Align2::CENTER_CENTER, title, FontId::new(FONT_SHEET_TITLE, semibold_family()), text_primary());
                    });
                });
                ui.add_space(8.0);
                egui::ScrollArea::vertical().max_height(max_h - 68.0).auto_shrink([false, true]).show(ui, add);
            });
        });
    super::motion::pop_layer(ctx, modal.response.layer_id, egui::Id::new((id, "enter")), screen.center(), 0.94);
    if modal.should_close() && !ctx.memory(|m| m.any_popup_open()) && !ctx.wants_keyboard_input() {
        out.cancel = true;
    }
    out
}

/// Settings-format modal sheet matching `settings::show_settings_sheet`:
/// centered title, accent `Done` action on the top-right, rounded `mica::frame(24)`,
/// scrollable inset-grouped body, zero OS/blue titlebar.
pub fn settings_sheet(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    done_label: &str,
    width: f32,
    max_h: f32,
    add: impl FnOnce(&mut Ui),
) -> SheetOut {
    let mut out = SheetOut::default();
    let screen = ctx.screen_rect();
    let width = width.min(screen.width() - 32.0);
    let max_h = max_h.min(screen.height() - 40.0);
    let dark = is_dark();
    super::surfaces::paint_modal_backdrop_blur(ctx, egui::Id::new(id), dark);
    let modal = egui::Modal::new(egui::Id::new(id))
        .frame(egui::Frame::NONE)
        .backdrop_color(Color32::from_black_alpha(if dark { 80 } else { 32 }))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 24, super::surfaces::Elevation::Sheet, egui::Margin::symmetric(20, 16), |ui| {
                ui.set_width(width - 40.0);
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    let header = ui.max_rect();
                    ui.painter().text(header.center(), egui::Align2::CENTER_CENTER, title, FontId::new(FONT_SHEET_TITLE, semibold_family()), text_primary());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let lbl = if done_label.is_empty() { "Done" } else { done_label };
                        if ui.add(egui::Button::new(RichText::new(lbl).size(FONT_SHEET_TITLE).strong().color(accent_color())).frame(false)).clicked() {
                            out.done = true;
                        }
                    });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .max_height((max_h - 68.0).max(200.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(width - 40.0);
                        add(ui);
                        ui.add_space(12.0);
                    });
            });
        });
    super::motion::pop_layer(ctx, modal.response.layer_id, egui::Id::new((id, "enter")), screen.center(), 0.94);
    if modal.should_close() && !ctx.memory(|m| m.any_popup_open()) && !ctx.wants_keyboard_input() {
        out.cancel = true;
    }
    out
}

/// Consistent pill action button (`BTN_HEIGHT` tall, `FONT_BUTTON`, optional leading icon, spring press).
pub fn action_button(ui: &mut Ui, icon: Option<super::icons::IconKind>, label: &str, primary: bool) -> Response {
    action_button_colored(ui, icon, label, primary, false)
}

/// Full-width consistent action button (`BTN_HEIGHT` tall, `FONT_BUTTON`, optional leading icon).
pub fn full_width_button(ui: &mut Ui, icon: Option<super::icons::IconKind>, label: &str, primary: bool, danger: bool) -> Response {
    let w = ui.available_width().max(120.0);
    action_button_sized(ui, icon, label, Vec2::new(w, BTN_HEIGHT), primary, danger)
}

pub fn action_button_colored(ui: &mut Ui, icon: Option<super::icons::IconKind>, label: &str, primary: bool, danger: bool) -> Response {
    let font = FontId::new(FONT_BUTTON, semibold_family());
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::WHITE).size().x;
    let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
    let w = (text_w + icon_w + 24.0).max(76.0);
    action_button_sized(ui, icon, label, Vec2::new(w, BTN_HEIGHT), primary, danger)
}

fn action_button_sized(ui: &mut Ui, icon: Option<super::icons::IconKind>, label: &str, size: Vec2, primary: bool, danger: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx().clone();
        let hov = motion::tween(&ctx, resp.id.with("bhov"), (resp.hovered() && !motion::touch(&ctx)) as u8 as f32, 0.12, motion::EASE);
        let prs = motion::press_scale(&ctx, resp.id, resp.is_pointer_button_down_on(), false);
        let body = rect.scale_from_center(prs);
        let base_fill = if danger {
            ACCENT_DANGER
        } else if primary {
            accent_color()
        } else {
            fill_control()
        };
        let fill = if primary || danger {
            base_fill.gamma_multiply(1.0 + 0.08 * hov)
        } else {
            base_fill.lerp_to_gamma(toolbar_hover(), hov)
        };
        let fg = if primary || danger { Color32::WHITE } else { text_primary() };
        let rim = if primary || danger {
            Color32::from_white_alpha(32)
        } else {
            border_subtle().lerp_to_gamma(token_color(design_palette().border_strong), hov)
        };
        ui.painter().rect(body, 8.0, fill, egui::Stroke::new(1.0_f32, rim), egui::StrokeKind::Inside);
        if is_dark() {
            top_highlight(ui.painter(), body, 8.0, if primary || danger { 32 } else { 16 });
        }
        let font = FontId::new(FONT_BUTTON, if primary || danger { semibold_family() } else { egui::FontFamily::Proportional });
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
        let total_w = galley.size().x + if icon.is_some() { 22.0 } else { 0.0 };
        let mut x = body.center().x - total_w * 0.5;
        if let Some(ic) = icon {
            let ir = Rect::from_center_size(Pos2::new(x + 8.0, body.center().y), Vec2::splat(16.0));
            super::icons::paint_icon(ui.painter(), ir, ic, fg);
            x += 22.0;
        }
        ui.painter().galley(Pos2::new(x, body.center().y - galley.size().y * 0.5), galley, fg);
    }
    resp
}

/// Clean frameless dropdown picker matching NoteSys button/menu sizing & icons.
pub fn dropdown<T: PartialEq + Copy>(ui: &mut Ui, id_salt: impl std::hash::Hash, selected_label: &str, value: &mut T, items: &[(T, &str)]) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(RichText::new(selected_label).size(FONT_BUTTON))
        .height(260.0)
        .show_ui(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (v, lbl) in items {
                let on = *v == *value;
                if menu_item(ui, false, None, lbl, None, Trail::Check(on)).clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    changed
}

#[inline]
fn ctx_menu_scale(ui: &Ui) -> f32 {
    if ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::new("notesys_compact_ctx_menu")).unwrap_or(false)) {
        0.65
    } else {
        1.0
    }
}

pub fn cmd_row_svg(ui: &mut Ui, svg: &'static str, label: &str, danger: bool) -> Response {
    let s = ctx_menu_scale(ui);
    let row_h = (MENU_ROW_HEIGHT * surface_density() * s).max(22.0);
    let min_w = 180.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(min_w), row_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = motion::hover_fade(ui.ctx(), resp.id.with("cmd_hov"), resp.hovered());
        let nudge_x = if s < 0.9 { hov * 2.5 } else { 0.0 };
        if hov > 0.01 {
            ui.painter().rect_filled(rect.shrink2(Vec2::new(3.0 * s, 1.0)), 7.0 * s + 1.0, toolbar_hover().gamma_multiply(hov));
        }
        let col = if danger { ACCENT_DANGER } else { text_primary() };
        let icon_sz = (ICON_SIZE * (0.72 + 0.28 * s)).max(12.0);
        let font_sz = (FONT_ROW * (0.76 + 0.24 * s)).max(11.0);
        let ir = Rect::from_center_size(Pos2::new(rect.left() + 14.0 * s + 4.0 + nudge_x, rect.center().y), Vec2::splat(icon_sz));
        super::svg_icons::paint_named(ui.painter(), ir, svg, col);
        ui.painter().text(Pos2::new(rect.left() + 30.0 * s + 6.0 + nudge_x, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(font_sz), col);
    }
    resp
}

pub fn cmd_row(ui: &mut Ui, icon: super::icons::IconKind, label: &str, danger: bool) -> Response {
    let s = ctx_menu_scale(ui);
    let row_h = (MENU_ROW_HEIGHT * surface_density() * s).max(22.0);
    let min_w = 180.0 * s;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(min_w), row_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let hov = motion::hover_fade(ui.ctx(), resp.id.with("cmd_hov"), resp.hovered());
        let nudge_x = if s < 0.9 { hov * 2.5 } else { 0.0 };
        if hov > 0.01 {
            ui.painter().rect_filled(rect.shrink2(Vec2::new(3.0 * s, 1.0)), 7.0 * s + 1.0, toolbar_hover().gamma_multiply(hov));
        }
        let col = if danger { ACCENT_DANGER } else { text_primary() };
        let icon_sz = (ICON_SIZE * (0.72 + 0.28 * s)).max(12.0);
        let font_sz = (FONT_ROW * (0.76 + 0.24 * s)).max(11.0);
        let ir = Rect::from_center_size(Pos2::new(rect.left() + 14.0 * s + 4.0 + nudge_x, rect.center().y), Vec2::splat(icon_sz));
        super::icons::paint_icon(ui.painter(), ir, icon, col);
        ui.painter().text(Pos2::new(rect.left() + 30.0 * s + 6.0 + nudge_x, rect.center().y), egui::Align2::LEFT_CENTER, label, FontId::proportional(font_sz), col);
    }
    resp
}

pub fn menu_title(ui: &mut Ui, title: &str) {
    let s = ctx_menu_scale(ui);
    let row_h = ((MENU_ROW_HEIGHT * surface_density() + 4.0) * s).max(22.0);
    let min_w = 180.0 * s;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(min_w), row_h), Sense::hover());
    ui.painter().hline(
        (rect.left() + 8.0 * s)..=(rect.right() - 8.0 * s),
        rect.bottom(),
        egui::Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.7)),
    );
    let font_sz = (FONT_ROW * (0.76 + 0.24 * s)).max(11.0);
    let text_rect = Rect::from_min_max(Pos2::new(rect.left() + 10.0 * s, rect.top()), Pos2::new(rect.right() - 10.0 * s, rect.bottom()));
    ui.painter().with_clip_rect(text_rect).text(
        Pos2::new(text_rect.left(), rect.center().y),
        egui::Align2::LEFT_CENTER,
        title,
        FontId::new(font_sz, super::theme::semibold_family()),
        text_primary(),
    );
}

/// An iOS-style alert: title, message and two buttons. Returns `Some(true)` for the confirm
/// button, `Some(false)` for cancel, `None` while it stays open.
pub fn alert(ctx: &egui::Context, id: &str, title: &str, message: &str, confirm: &str, danger: bool) -> Option<bool> {
    let mut result = None;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new((id, "scrim"))).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        ui.allocate_rect(screen, Sense::click());
        ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(if is_dark() { 120 } else { 56 }));
    });
    egui::Window::new(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .frame(egui::Frame::NONE)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 16, super::surfaces::Elevation::Sheet, egui::Margin::symmetric(16, 16), |ui| {
                ui.set_width(280.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(title).strong().size(15.0).color(text_primary()));
                    ui.add_space(4.0);
                    ui.label(RichText::new(message).size(12.0).color(text_secondary()));
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let w = (ui.available_width() - 8.0) / 2.0;
                    if ui.add_sized(Vec2::new(w, 34.0), egui::Button::new(RichText::new("Cancel").color(accent_color()))).clicked() {
                        result = Some(false);
                    }
                    let col = if danger { ACCENT_DANGER } else { accent_color() };
                    if ui.add_sized(Vec2::new(w, 34.0), egui::Button::new(RichText::new(confirm).color(Color32::WHITE).strong()).fill(col)).clicked() {
                        result = Some(true);
                    }
                });
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        result = Some(false);
    }
    result
}

/// Apple iOS 26/27 animated slider ported from `liquid-glass-demo`:
///  * Clean vector track capsule (gray base + accent fill with semicircular end cap) & optional 5 tick dots.
///  * At rest: crisp white pill (`28x18` pt) with soft drop shadow.
///  * Dragged or clicked: lifts into a clear 4x-supersampled refractive glass lens (`1.40x` scale)
///    that stretches horizontally with velocity and refracts the active/inactive track + ticks underneath.
pub struct LiquidSlider<'a, T: egui::emath::Numeric> {
    value: &'a mut T,
    range: std::ops::RangeInclusive<T>,
    suffix: &'a str,
    fixed_decimals: Option<usize>,
    step: Option<f64>,
    logarithmic: bool,
    show_value: bool,
    text: Option<String>,
    show_ticks: bool,
    width: Option<f32>,
}

impl<'a, T: egui::emath::Numeric> LiquidSlider<'a, T> {
    pub fn new(value: &'a mut T, range: std::ops::RangeInclusive<T>) -> Self {
        Self {
            value,
            range,
            suffix: "",
            fixed_decimals: None,
            step: None,
            logarithmic: false,
            show_value: true,
            text: None,
            show_ticks: true,
            width: None,
        }
    }

    pub fn suffix(mut self, suffix: &'a str) -> Self {
        self.suffix = suffix;
        self
    }

    pub fn fixed_decimals(mut self, decimals: usize) -> Self {
        self.fixed_decimals = Some(decimals);
        self
    }

    pub fn step_by(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    pub fn logarithmic(mut self, logarithmic: bool) -> Self {
        self.logarithmic = logarithmic;
        self
    }

    pub fn show_value(mut self, show_value: bool) -> Self {
        self.show_value = show_value;
        self
    }

    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    #[allow(dead_code)]
    pub fn ticks(mut self, show_ticks: bool) -> Self {
        self.show_ticks = show_ticks;
        self
    }

    #[allow(dead_code)]
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    fn to_norm(&self, v: f64) -> f32 {
        let min = self.range.start().to_f64();
        let max = self.range.end().to_f64();
        if (max - min).abs() < 1e-12 {
            return 0.0;
        }
        if self.logarithmic && min > 0.0 && max > min {
            ((v.clamp(min, max).ln() - min.ln()) / (max.ln() - min.ln())).clamp(0.0, 1.0) as f32
        } else {
            ((v - min) / (max - min)).clamp(0.0, 1.0) as f32
        }
    }

    fn denormalize(&self, t: f32) -> f64 {
        let min = self.range.start().to_f64();
        let max = self.range.end().to_f64();
        let t = (t as f64).clamp(0.0, 1.0);
        let mut v = if self.logarithmic && min > 0.0 && max > min {
            (min.ln() + t * (max.ln() - min.ln())).exp()
        } else {
            min + t * (max - min)
        };
        if let Some(step) = self.step
            && step > 0.0
        {
            v = ((v / step).round() * step).clamp(min, max);
        }
        v.clamp(min, max)
    }

    fn format_value(&self) -> String {
        let v = self.value.to_f64();
        let dec = self.fixed_decimals.unwrap_or(if T::INTEGRAL { 0 } else { 2 });
        if dec == 0 {
            format!("{:.0}{}", v.round(), self.suffix)
        } else {
            format!("{v:.dec$}{}", self.suffix)
        }
    }
}

impl<T: egui::emath::Numeric> egui::Widget for LiquidSlider<'_, T> {
    fn ui(self, ui: &mut Ui) -> Response {
        let formatted = if self.show_value {
            self.format_value()
        } else {
            String::new()
        };

        let track_w = self.width.unwrap_or_else(|| ui.spacing().slider_width.clamp(108.0, 240.0));
        let outer = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(track_w, 24.0), Sense::click_and_drag());
            let mut target = self.to_norm(self.value.to_f64());

            if resp.clicked() {
                resp.request_focus();
            }
            if (resp.dragged() || resp.clicked())
                && let Some(pos) = resp.interact_pointer_pos().or_else(|| ui.ctx().pointer_latest_pos())
            {
                let usable_left = rect.left() + 14.0;
                let usable_span = (rect.width() - 28.0).max(1.0);
                let next_t = ((pos.x - usable_left) / usable_span).clamp(0.0, 1.0);
                let next_v = T::from_f64(self.denormalize(next_t));
                if next_v != *self.value {
                    *self.value = next_v;
                    target = self.to_norm(next_v.to_f64());
                    resp.mark_changed();
                }
            }
            if resp.has_focus() {
                let min = self.range.start().to_f64();
                let max = self.range.end().to_f64();
                let inc = self.step.unwrap_or_else(|| if T::INTEGRAL { 1.0 } else { (max - min).abs() * 0.05 }).max(1e-6);
                let mut cur = self.value.to_f64();
                let mut kb_changed = false;
                ui.ctx().input(|i| {
                    if i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowUp) {
                        cur = (cur + inc).clamp(min, max);
                        kb_changed = true;
                    } else if i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowDown) {
                        cur = (cur - inc).clamp(min, max);
                        kb_changed = true;
                    } else if i.key_pressed(egui::Key::Home) {
                        cur = min;
                        kb_changed = true;
                    } else if i.key_pressed(egui::Key::End) {
                        cur = max;
                        kb_changed = true;
                    }
                });
                if kb_changed {
                    let next_v = T::from_f64(cur);
                    if next_v != *self.value {
                        *self.value = next_v;
                        target = self.to_norm(next_v.to_f64());
                        resp.mark_changed();
                    }
                }
            }

            if ui.is_rect_visible(rect) {
                super::glass_controls::liquid_slider_core(
                    ui,
                    rect,
                    &resp,
                    target,
                    self.show_ticks,
                    accent_color(),
                    is_dark(),
                );
            }

            if !formatted.is_empty() {
                ui.label(RichText::new(&formatted).size(FONT_SUBTITLE).family(mono_family()).color(text_secondary()));
            }
            if let Some(ref lbl) = self.text {
                ui.label(RichText::new(lbl).size(FONT_SECTION).color(text_secondary()));
            }
            resp
        });
        outer.inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liquid_switch_and_slider_work_across_material_modes() {
        let _lock = crate::appearance::TEST_LOCK.lock().unwrap();
        let prev = crate::appearance::get();
        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx);
        let mut on = false;
        let mut val = 0.5_f32;
        let mut log_val = 1.2_f32;

        for mode in [
            crate::appearance::MaterialMode::Glass,
            crate::appearance::MaterialMode::Clear,
            crate::appearance::MaterialMode::Blur,
            crate::appearance::MaterialMode::None,
        ] {
            crate::appearance::update(|a| a.material = mode);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    switch(ui, &mut on);
                    toggle(ui, &mut on, "Smooth ink");
                    ui.add(LiquidSlider::new(&mut val, 0.0..=1.0).suffix("%").fixed_decimals(0));
                    ui.add(LiquidSlider::new(&mut log_val, 0.15..=6.0).logarithmic(true).show_value(false));
                });
            });
        }
        crate::appearance::set(prev);
    }
}

// -----------------------------------------------------------------------------------------------
// Beautiful UI-inspired native primitives (cool neutral surfaces, 1px hairlines, tight radii)
// -----------------------------------------------------------------------------------------------

/// Compact rounded chip (6 px radius) for tools, tags, and filter states.
pub fn tool_chip(ui: &mut Ui, label: &str, active: bool) -> Response {
    let fill = if active {
        Color32::from_rgba_unmultiplied(accent_color().r(), accent_color().g(), accent_color().b(), if is_dark() { 48 } else { 26 })
    } else {
        card_fill()
    };

    let text_col = if active { accent_color() } else { text_primary() };
    let border = if active { accent_color().gamma_multiply(0.45) } else { border_subtle() };
    ui.add(
        egui::Button::new(RichText::new(label).size(FONT_SUBTITLE).color(text_col))
            .fill(fill)
            .stroke(egui::Stroke::new(1.0_f32, border))
            .corner_radius(egui::CornerRadius::same(8)),
    )
}

/// Restrained semantic status pill (neutral / accent / success / warning / danger) with all-caps tracking.
pub fn status_pill(ui: &mut Ui, text: &str, color: Color32) {
    let bg = color.gamma_multiply(if is_dark() { 0.16 } else { 0.10 });
    let pill_r = super::grid::nested_radius(12.0_f32, 4.0_f32, 1.0_f32).round() as u8;
    let upper = text.to_uppercase();
    let font = FontId::new(10.5_f32, semibold_family());
    let tw = ui.painter().layout_no_wrap(upper.clone(), font.clone(), color).size().x;
    let (rect, _) = ui.allocate_exact_size(Vec2::new((tw + 16.0).max(40.0), 22.0), Sense::hover());
    ui.painter().rect(
        rect,
        egui::CornerRadius::same(pill_r),
        bg,
        egui::Stroke::new(1.0_f32, color.gamma_multiply(0.36)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, upper, font, color);
}

/// A softly tinted inset for related controls with nested corner geometry.
pub fn context_card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let inner_r = super::grid::nested_radius(16.0_f32, 4.0_f32, 1.0_f32).round() as u8;
    egui::Frame::new()
        .fill(card_fill())
        .stroke(egui::Stroke::new(1.0_f32, border_subtle()))
        .corner_radius(egui::CornerRadius::same(inner_r))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| ui.vertical(add).inner)
}


/// Enforce optical concentricity on nested cards, popovers, and toolbar groups:
/// `inner_radius = outer_radius - padding`, clamped to a clean minimum.
pub fn concentric_radius(outer: f32, padding: f32) -> f32 {
    notesys_design_system::tokens::concentric_radius(outer, padding)
}

/// Middle-truncate long filenames or identifiers while preserving their suffix/extension
/// (e.g. `lecture_notes_thermodynamics_2026.nsn` -> `lecture_no…2026.nsn`).
pub fn middle_truncate(text: &str, max_chars: usize) -> String {
    notesys_design_system::numbers::middle_truncate(text, max_chars)
}

#[cfg(test)]
mod geometry_text_tests {
    use super::*;

    #[test]
    fn concentric_radius_and_middle_truncate_preserve_expectations() {
        assert!((concentric_radius(12.0, 4.0) - 8.0).abs() < 1e-5);
        assert!((concentric_radius(4.0, 8.0) - 2.0).abs() < 1e-5);
        let short = middle_truncate("lecture_notes_thermodynamics_2026.nsn", 20);
        assert!(short.ends_with(".nsn"));
        assert!(short.contains('…'));
        assert!(short.chars().count() <= 20);
        assert_eq!(middle_truncate("short.nsn", 20), "short.nsn");
    }
}

pub fn tab(ui: &mut Ui, title: &str, active: bool) -> egui::Response {
    let ctx = ui.ctx();
    let id = ui.make_persistent_id(("workspace_tab", title));
    let accent = accent_color();
    let active_t = super::motion::tween(ctx, id.with("act"), active as u8 as f32, 0.16, super::motion::EASE_OUT);
    let hover_prev = ctx.data(|d| d.get_temp::<bool>(id.with("hov"))).unwrap_or(false);
    let press_prev = ctx.data(|d| d.get_temp::<bool>(id.with("prs"))).unwrap_or(false);
    let hover_t = super::motion::hover_fade(ctx, id.with("hf"), hover_prev);
    let _scale = super::motion::tactile_scale(ctx, id, hover_prev, press_prev);

    let color = text_secondary().lerp_to_gamma(text_primary(), active_t.max(hover_t * 0.6));
    let base_bg = card_fill().to_opaque().lerp_to_gamma(accent, 0.24);
    let alpha = ((active_t * 255.0).max(hover_t * 72.0)).round().clamp(0.0, 255.0) as u8;
    let background = Color32::from_rgba_unmultiplied(base_bg.r(), base_bg.g(), base_bg.b(), alpha);

    let tab_stroke = if active {
        egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.40))
    } else {
        egui::Stroke::NONE
    };
    let resp = ui.add(
        egui::Button::new(egui::RichText::new(title).color(color))
            .fill(background)
            .corner_radius(egui::CornerRadius::same(8))
            .stroke(tab_stroke)
            .min_size(Vec2::new(0.0, 28.0)),
    );
    ui.ctx().data_mut(|d| {
        d.insert_temp(id.with("hov"), resp.hovered());
        d.insert_temp(id.with("prs"), resp.is_pointer_button_down_on());
    });
    resp
}

// ---------------------------------------------------------------------------------------------
// 30-micro-interaction suite (hover slide, border fill, pulse/bounce, checkbox/radio,
// accordion, stepper, progress ring, theme morph pill, favorite burst, status action, skeleton)
// ---------------------------------------------------------------------------------------------

/// Button action lifecycle state for [`status_action_button`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonActionState {
    Idle,
    Loading,
    Success,
    Error(u64),
}

/// Primary pill button whose right arrow slides smoothly (`+4px`) on hover (#1 Hover Slide / #19 Next Step).
pub fn hover_slide_button(ui: &mut Ui, label: &str, primary: bool) -> Response {
    let font = FontId::new(FONT_BUTTON, semibold_family());
    let tw = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new((tw + 48.0).max(96.0), BTN_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let hov = motion::hover_fade(ctx, resp.id.with("hslide"), resp.hovered());
        let sc = motion::tactile_scale(ctx, resp.id.with("hs_sc"), resp.hovered(), resp.is_pointer_button_down_on());
        let body = rect.scale_from_center(sc);
        let fill = if primary {
            accent_color().gamma_multiply(1.0 + 0.08 * hov)
        } else {
            fill_control().lerp_to_gamma(toolbar_hover(), hov)
        };
        let fg = if primary { Color32::WHITE } else { text_primary() };
        let rim = if primary { Color32::from_white_alpha(32) } else { border_subtle() };
        ui.painter().rect(body, body.height() * 0.5, fill, egui::Stroke::new(1.0_f32, rim), egui::StrokeKind::Inside);
        let text_x = body.center().x - 8.0 - hov * 2.0;
        ui.painter().text(Pos2::new(text_x, body.center().y), egui::Align2::CENTER_CENTER, label, font, fg);
        let arrow_x = text_x + tw * 0.5 + 11.0 + hov * 5.0;
        let cy = body.center().y;
        let stroke = egui::Stroke::new(1.6_f32, fg);
        ui.painter().line_segment([Pos2::new(arrow_x - 4.0, cy), Pos2::new(arrow_x + 4.0, cy)], stroke);
        ui.painter().line_segment([Pos2::new(arrow_x + 1.0, cy - 3.0), Pos2::new(arrow_x + 4.0, cy)], stroke);
        ui.painter().line_segment([Pos2::new(arrow_x + 1.0, cy + 3.0), Pos2::new(arrow_x + 4.0, cy)], stroke);
    }
    resp
}

/// Outlined pill button whose accent fill sweeps smoothly from left to right on hover (#2 Border Fill).
pub fn border_fill_button(ui: &mut Ui, label: &str) -> Response {
    let font = FontId::new(FONT_BUTTON, semibold_family());
    let tw = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new((tw + 32.0).max(88.0), BTN_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let hov = motion::tween(ctx, resp.id.with("bfill"), (resp.hovered() && !motion::touch(ctx)) as u8 as f32, 0.18, motion::EASE_OUT);
        let sc = motion::tactile_scale(ctx, resp.id.with("bf_sc"), resp.hovered(), resp.is_pointer_button_down_on());
        let body = rect.scale_from_center(sc);
        let radius = body.height() * 0.5;
        let acc = accent_color();
        ui.painter().rect_filled(body, radius, fill_control());
        if hov > 0.01 {
            let wipe = Rect::from_min_max(body.min, Pos2::new(body.left() + body.width() * hov, body.bottom()));
            let clipped = ui.painter().with_clip_rect(wipe);
            clipped.rect_filled(body, radius, acc);
        }
        ui.painter().rect_stroke(body, radius, egui::Stroke::new(1.25_f32, acc), egui::StrokeKind::Inside);
        let fg = text_primary().lerp_to_gamma(Color32::WHITE, hov);
        ui.painter().text(body.center(), egui::Align2::CENTER_CENTER, label, font, fg);
    }
    resp
}

/// Circular icon button with subtle concentric aura pulse when active or hovered (#3 Icon Pulse).
pub fn icon_pulse_button(ui: &mut Ui, id_salt: impl std::hash::Hash, icon: super::icons::IconKind, active: bool) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let hov = motion::hover_fade(ctx, id.with("ip_h"), resp.hovered());
        let act = motion::spring_spec_to(ctx, id.with("ip_a"), active as u8 as f32, motion::SPRING_OVERSHOOT);
        let sc = motion::tactile_scale(ctx, id.with("ip_s"), resp.hovered(), resp.is_pointer_button_down_on());
        let acc = accent_color();
        if act > 0.02 || hov > 0.02 {
            let ring_r = rect.height() * (0.48 + 0.10 * act + 0.04 * hov);
            ui.painter().circle_filled(rect.center(), ring_r, acc.gamma_multiply(0.14 * act.max(hov * 0.6)));
        }
        let circle_r = rect.height() * 0.44 * sc;
        let fill = if active { acc } else { fill_control().lerp_to_gamma(toolbar_hover(), hov) };
        ui.painter().circle_filled(rect.center(), circle_r, fill);
        let fg = if active { Color32::WHITE } else { text_primary() };
        let ir = Rect::from_center_size(rect.center(), Vec2::splat(16.0 * sc));
        super::icons::paint_icon(ui.painter(), ir, icon, fg);
    }
    resp
}

/// Square concentric icon button with playful vertical bounce on click (#4 Icon Bounce).
pub fn icon_bounce_button(ui: &mut Ui, id_salt: impl std::hash::Hash, icon: super::icons::IconKind, active: bool) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let bounce_t = motion::spring_spec_to(ctx, id.with("ib_act"), active as u8 as f32, motion::SPRING_OVERSHOOT);
        let dy = -(bounce_t * std::f32::consts::PI).sin().abs() * 3.0;
        let sc = motion::tactile_scale(ctx, id.with("ib_sc"), resp.hovered(), resp.is_pointer_button_down_on());
        let box_r = rect.scale_from_center(sc).translate(Vec2::new(0.0, dy * 0.35));
        let corner = super::grid::nested_radius(12.0_f32, 4.0_f32, 0.0_f32);
        let fill = if active { accent_color() } else { fill_control() };
        ui.painter().rect_filled(box_r, corner, fill);
        let ir = Rect::from_center_size(box_r.center() + Vec2::new(0.0, dy * 0.65), Vec2::splat(16.0));
        super::icons::paint_icon(ui.painter(), ir, icon, if active { Color32::WHITE } else { text_primary() });
    }
    resp
}

/// Animated checkbox with concentric square frame and progressive `paint_drawn_checkmark` (#6 Checkbox).
pub fn animated_checkbox(ui: &mut Ui, checked: &mut bool, label: &str) -> Response {
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        if resp.clicked() {
            *checked = !*checked;
        }
        if ui.is_rect_visible(rect) {
            let ctx = ui.ctx();
            let prog = motion::tween(ctx, resp.id.with("chk_p"), *checked as u8 as f32, 0.16, motion::EASE_OUT);
            let sc = motion::tactile_scale(ctx, resp.id.with("chk_s"), resp.hovered(), resp.is_pointer_button_down_on());
            let box_rect = rect.scale_from_center(sc);
            let r = super::grid::nested_radius(10.0_f32, 4.0_f32, 1.0_f32);
            let fill = fill_control().lerp_to_gamma(accent_color(), prog);
            let stroke_col = border_subtle().lerp_to_gamma(accent_color(), prog.max(0.25));
            ui.painter().rect_filled(box_rect, r, fill);
            ui.painter().rect_stroke(box_rect, r, egui::Stroke::new(1.2_f32, stroke_col), egui::StrokeKind::Inside);
            if prog > 0.04 {
                motion::paint_drawn_checkmark(ui.painter(), box_rect.center(), 11.0, prog, Color32::WHITE, 1.8_f32);
            }
        }
        if !label.is_empty() {
            let lbl_resp = ui.add(egui::Label::new(RichText::new(label).size(FONT_ROW).color(text_primary())).sense(Sense::click()).selectable(false));
            if lbl_resp.clicked() {
                *checked = !*checked;
            }
        }
        resp
    }).inner
}

/// Tactile radio button with spring-grown inner core (#7 Radio Button).
pub fn radio_button(ui: &mut Ui, selected: bool, label: &str) -> Response {
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
        if ui.is_rect_visible(rect) {
            let ctx = ui.ctx();
            let t = motion::spring_spec_to(ctx, resp.id.with("rad_t"), selected as u8 as f32, motion::SPRING_SNAPPY);
            let sc = motion::tactile_scale(ctx, resp.id.with("rad_s"), resp.hovered(), resp.is_pointer_button_down_on());
            let c = rect.center();
            let outer_r = 9.0 * sc;
            let ring_col = border_subtle().lerp_to_gamma(accent_color(), t.max(0.2));
            ui.painter().circle_filled(c, outer_r, fill_control());
            ui.painter().circle_stroke(c, outer_r, egui::Stroke::new(1.5_f32, ring_col));
            if t > 0.04 {
                ui.painter().circle_filled(c, (4.8 * t * sc).max(0.5), accent_color());
            }
        }
        if !label.is_empty() {
            ui.add(egui::Label::new(RichText::new(label).size(FONT_ROW).color(text_primary())).selectable(false));
        }
        resp
    }).inner
}

/// Smoothly rotating chevron disclosure section with nested-corner card wrapper (Animated Accordion).
pub fn accordion<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    default_open: bool,
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let id = ui.make_persistent_id(id_salt);
    let ctx = ui.ctx().clone();
    let state_key = id.with("acc_open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(state_key)).unwrap_or(default_open);
    let header_resp = ui.horizontal(|ui| {
        let w = ui.available_width().max(120.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
        if resp.clicked() {
            open = !open;
            ctx.data_mut(|d| d.insert_temp(state_key, open));
        }
        let open_t = motion::tween(&ctx, id.with("acc_t"), open as u8 as f32, 0.20, motion::EASE_OUT);
        if ui.is_rect_visible(rect) {
            let hov = motion::hover_fade(&ctx, id.with("acc_h"), resp.hovered());
            let r = super::grid::nested_radius(12.0_f32, 4.0_f32, 0.0_f32);
            if hov > 0.01 {
                ui.painter().rect_filled(rect, r, toolbar_hover().gamma_multiply(hov * 0.7));
            }
            ui.painter().text(
                Pos2::new(rect.left() + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::new(FONT_SECTION, semibold_family()),
                text_primary(),
            );
            // Chevron rotates smoothly from right (0 rad) to down (pi/2)
            let ang = open_t * std::f32::consts::FRAC_PI_2;
            let cc = Pos2::new(rect.right() - 14.0, rect.center().y);
            let rot = |v: Vec2| -> Pos2 { Pos2::new(cc.x + v.x * ang.cos() - v.y * ang.sin(), cc.y + v.x * ang.sin() + v.y * ang.cos()) };
            let st = egui::Stroke::new(1.5_f32, text_secondary());
            ui.painter().line_segment([rot(Vec2::new(-2.5, -4.0)), rot(Vec2::new(2.5, 0.0))], st);
            ui.painter().line_segment([rot(Vec2::new(2.5, 0.0)), rot(Vec2::new(-2.5, 4.0))], st);
        }
        (resp, open_t)
    }).inner;
    let open_t = header_resp.1;
    if open_t <= 0.02 && !open {
        return None;
    }
    let mut out = None;
    ui.indent(id.with("acc_indent"), |ui| {
        ui.set_opacity(open_t.clamp(0.0, 1.0));
        out = Some(body(ui));
    });
    out
}

/// Numeric `- value +` stepper pill with tactile button detents (#23 Stepper).
pub fn stepper(ui: &mut Ui, id_salt: impl std::hash::Hash, value: &mut i32, min: i32, max: i32, step: i32) -> bool {
    let id = ui.make_persistent_id(id_salt);
    let mut changed = false;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(108.0, 30.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let r = rect.height() * 0.5;
        ui.painter().rect_filled(rect, r, fill_control());
        ui.painter().rect_stroke(rect, r, egui::Stroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
        let dec_r = Rect::from_min_size(rect.min, Vec2::new(32.0, rect.height()));
        let inc_r = Rect::from_min_size(Pos2::new(rect.right() - 32.0, rect.top()), Vec2::new(32.0, rect.height()));
        let dec_resp = ui.interact(dec_r, id.with("dec"), Sense::click());
        let inc_resp = ui.interact(inc_r, id.with("inc"), Sense::click());
        if dec_resp.clicked() && *value > min {
            *value = (*value - step).max(min);
            changed = true;
        }
        if inc_resp.clicked() && *value < max {
            *value = (*value + step).min(max);
            changed = true;
        }
        let d_col = if *value > min { text_primary() } else { text_muted() };
        let i_col = if *value < max { text_primary() } else { text_muted() };
        ui.painter().text(dec_r.center(), egui::Align2::CENTER_CENTER, "−", FontId::new(14.0, semibold_family()), d_col);
        ui.painter().text(inc_r.center(), egui::Align2::CENTER_CENTER, "+", FontId::new(14.0, semibold_family()), i_col);
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            value.to_string(),
            FontId::new(FONT_BUTTON, semibold_family()),
            text_primary(),
        );
    }
    changed
}

/// Circular progress ring with animated arc sweep and centered percentage (#24 Progress Ring).
pub fn progress_ring(ui: &mut Ui, progress: f32, diameter: f32, color: Color32) {
    let p = progress.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let c = rect.center();
    let r = (diameter * 0.42).max(6.0);
    let stroke_w = (diameter * 0.11).clamp(2.0, 4.5);
    ui.painter().circle_stroke(c, r, egui::Stroke::new(stroke_w, border_subtle()));
    if p > 0.005 {
        let steps = ((p * 28.0).ceil() as usize).max(4);
        let start = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let ang = start + (i as f32 / steps as f32) * p * std::f32::consts::TAU;
                Pos2::new(c.x + ang.cos() * r, c.y + ang.sin() * r)
            })
            .collect();
        ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(stroke_w, color)));
    }
    if diameter >= 28.0 {
        ui.painter().text(
            c,
            egui::Align2::CENTER_CENTER,
            format!("{}%", (p * 100.0).round() as i32),
            FontId::new((diameter * 0.25).clamp(8.5, 13.0), semibold_family()),
            text_primary(),
        );
    }
}

/// Sun <-> Moon theme toggle capsule pill using `paint_morph_icon` (#30 Theme Toggle).
pub fn theme_toggle_pill(ui: &mut Ui, dark: &mut bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(52.0, 28.0), Sense::click());
    if resp.clicked() {
        *dark = !*dark;
    }
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let t = motion::tween(ctx, resp.id.with("tt_dark"), *dark as u8 as f32, 0.22, motion::EASE_OUT);
        let acc = accent_color();
        let track = fill_control().lerp_to_gamma(acc, t * 0.85);
        ui.painter().rect_filled(rect, rect.height() * 0.5, track);
        let pad = 3.0;
        let thumb_d = rect.height() - pad * 2.0;
        let travel = rect.width() - pad * 2.0 - thumb_d;
        let cx = rect.left() + pad + thumb_d * 0.5 + travel * t;
        let c = Pos2::new(cx, rect.center().y);
        ui.painter().circle_filled(c, thumb_d * 0.5, Color32::WHITE);
        let icon_col = text_primary().lerp_to_gamma(acc, t);
        motion::paint_morph_icon(ui.painter(), c, thumb_d * 0.65, t, motion::MorphIconKind::SunToMoon, icon_col);
    }
    resp
}

/// Interactive favorite star button with spring overshoot & particle burst on star (#29 Favorite).
pub fn favorite_star(ui: &mut Ui, id_salt: impl std::hash::Hash, starred: &mut bool) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
    let burst_key = id.with("fav_burst");
    if resp.clicked() {
        *starred = !*starred;
        if *starred {
            let gen_n = ui.ctx().data(|d| d.get_temp::<u64>(burst_key)).unwrap_or(0).saturating_add(1);
            ui.ctx().data_mut(|d| d.insert_temp(burst_key, gen_n));
        }
    }
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let burst_gen = ctx.data(|d| d.get_temp::<u64>(burst_key)).unwrap_or(0);
        let act = motion::spring_spec_to(ctx, id.with("fav_t"), *starred as u8 as f32, motion::SPRING_OVERSHOOT);
        let warn_col = token_color(design_palette().warning);
        let col = text_muted().lerp_to_gamma(warn_col, act);
        motion::paint_particle_burst(ctx, ui.painter(), rect.center(), burst_gen, warn_col, 10);
        let sc = (0.88 + 0.16 * act).max(0.8);
        let r = 8.0 * sc;
        let mut pts = Vec::with_capacity(10);
        for i in 0..10 {
            let ang = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
            let rad = if i % 2 == 0 { r } else { r * 0.44 };
            pts.push(Pos2::new(rect.center().x + ang.cos() * rad, rect.center().y + ang.sin() * rad));
        }
        if *starred {
            ui.painter().add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
        } else {
            pts.push(pts[0]);
            ui.painter().add(egui::Shape::line(pts, egui::Stroke::new(1.4_f32, col)));
        }
    }
    resp
}

/// Multi-state action pill showing Idle label, Loading typing dots, Success drawn checkmark,
/// or Error shake (#26 Loading / #27 Success / #28 Error).
pub fn status_action_button(ui: &mut Ui, id_salt: impl std::hash::Hash, label: &str, state: ButtonActionState) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let font = FontId::new(FONT_BUTTON, semibold_family());
    let tw = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new((tw + 36.0).max(108.0), BTN_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let ctx = ui.ctx();
        let shake_x = match state {
            ButtonActionState::Error(gen_n) => motion::shake_offset(ctx, id.with("sab_err"), gen_n),
            _ => 0.0,
        };
        let sc = motion::tactile_scale(ctx, id.with("sab_sc"), resp.hovered(), resp.is_pointer_button_down_on());
        let body = rect.scale_from_center(sc).translate(Vec2::new(shake_x, 0.0));
        let (fill, fg) = match state {
            ButtonActionState::Idle | ButtonActionState::Loading => (accent_color(), Color32::WHITE),
            ButtonActionState::Success => (token_color(design_palette().success), Color32::WHITE),
            ButtonActionState::Error(_) => (ACCENT_DANGER, Color32::WHITE),
        };
        ui.painter().rect_filled(body, body.height() * 0.5, fill);
        match state {
            ButtonActionState::Idle => {
                ui.painter().text(body.center(), egui::Align2::CENTER_CENTER, label, font, fg);
            }
            ButtonActionState::Loading => {
                motion::paint_typing_dots(ctx, ui.painter(), body.center(), 2.8, fg, true);
            }
            ButtonActionState::Success => {
                let p = motion::tween(ctx, id.with("sab_ok"), 1.0, 0.22, motion::EASE_OUT);
                motion::paint_drawn_checkmark(ui.painter(), body.center(), 14.0, p, fg, 2.0_f32);
            }
            ButtonActionState::Error(_) => {
                ui.painter().text(body.center(), egui::Align2::CENTER_CENTER, "Try again", font, fg);
            }
        }
    }
    resp
}

/// Shimmering skeleton rectangle placeholder honoring Reduced Motion.
pub fn skeleton_rect(ui: &mut Ui, size: Vec2, corner_r: u8) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let base = fill_control();
        let hi = Color32::from_white_alpha(if is_dark() { 26 } else { 110 });
        motion::paint_skeleton_shimmer(ui.ctx(), ui.painter(), rect, corner_r, base, hi);
    }
}

/// Shimmering skeleton card matching library card geometry with nested corners.
pub fn skeleton_card(ui: &mut Ui, size: Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let outer_r: u8 = 12;
    let pad: u8 = 8;
    let inner_r = super::grid::nested_radius(outer_r as f32, pad as f32, 0.0_f32).round() as u8;
    ui.painter().rect_filled(rect, egui::CornerRadius::same(outer_r), card_fill());
    let base = fill_control();
    let hi = Color32::from_white_alpha(if is_dark() { 26 } else { 110 });
    let cover = Rect::from_min_size(
        Pos2::new(rect.left() + pad as f32, rect.top() + pad as f32),
        Vec2::new((rect.width() - pad as f32 * 2.0).max(20.0), (rect.height() * 0.56).max(24.0)),
    );
    motion::paint_skeleton_shimmer(ui.ctx(), ui.painter(), cover, inner_r, base, hi);
    let bar1 = Rect::from_min_size(
        Pos2::new(cover.left(), cover.bottom() + 10.0),
        Vec2::new((cover.width() * 0.72).max(16.0), 10.0),
    );
    motion::paint_skeleton_shimmer(ui.ctx(), ui.painter(), bar1, 4, base, hi);
    let bar2 = Rect::from_min_size(
        Pos2::new(cover.left(), bar1.bottom() + 6.0),
        Vec2::new((cover.width() * 0.45).max(12.0), 8.0),
    );
    motion::paint_skeleton_shimmer(ui.ctx(), ui.painter(), bar2, 4, base, hi);
}

/// Crisp, scrollbar-free right-click context menu backed by `Elevation::Popover`.
/// Opens on secondary-click, clamps to viewport, closes on `ui.close_menu()`, Escape, or outside click.
pub fn clean_context_menu(resp: &egui::Response, id_salt: impl std::hash::Hash, add: impl FnOnce(&mut Ui)) {
    let ctx = resp.ctx.clone();
    let menu_id = resp.id.with(id_salt);
    let pos_id = menu_id.with("pos");
    let spring_id = menu_id.with("bounce_spring");

    if resp.secondary_clicked() {
        let pos = ctx
            .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()))
            .unwrap_or(resp.rect.center());
        // Apple Liquid Glass critically-damped spring pop (runs identically even when transparency == 0%)
        let mut s_scale = super::kit_widgets::Spring1D::new(0.84, 580.0, 26.0);
        s_scale.velocity = 1.9;
        let mut s_dy = super::kit_widgets::Spring1D::new(-7.0, 520.0, 24.0);
        s_dy.velocity = 34.0;
        ctx.data_mut(|d| {
            d.insert_temp(pos_id, pos);
            d.insert_temp(spring_id, (s_scale, s_dy));
        });
        ctx.memory_mut(|m| m.open_popup(menu_id));
    }

    if !ctx.memory(|m| m.is_popup_open(menu_id)) {
        return;
    }

    let reduced = super::motion::reduced(&ctx);
    let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.033);
    let (mut s_scale, mut s_dy) = ctx
        .data(|d| d.get_temp::<(super::kit_widgets::Spring1D, super::kit_widgets::Spring1D)>(spring_id))
        .unwrap_or_else(|| (super::kit_widgets::Spring1D::new(1.0, 580.0, 26.0), super::kit_widgets::Spring1D::new(0.0, 520.0, 24.0)));
    if reduced {
        s_scale.value = 1.0;
        s_dy.value = 0.0;
    } else if s_scale.step(1.0, dt) | s_dy.step(0.0, dt) {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }
    ctx.data_mut(|d| d.insert_temp(spring_id, (s_scale, s_dy)));

    let anchor = ctx.data(|d| d.get_temp::<Pos2>(pos_id)).unwrap_or(resp.rect.center());
    let bounce_pos = Pos2::new(anchor.x, anchor.y + s_dy.value);
    let alpha = ((s_scale.value - 0.84) / 0.16).clamp(0.0, 1.0);
    let compact_flag = egui::Id::new("notesys_compact_ctx_menu");
    ctx.data_mut(|d| d.insert_temp(compact_flag, true));

    // Strictly non-blocking foreground Area: never blocks clicks on other elements outside its rect.
    let area = egui::Area::new(menu_id.with("area"))
        .order(egui::Order::Foreground)
        .fixed_pos(bounce_pos)
        .constrain_to(ctx.screen_rect().shrink(8.0))
        .show(&ctx, |ui| {
            ui.set_opacity(alpha);
            let sc = &mut ui.style_mut().spacing.scroll;
            sc.bar_width = 0.0;
            sc.bar_inner_margin = 0.0;
            sc.bar_outer_margin = 0.0;
            sc.floating_width = 0.0;
            sc.floating_allocated_width = 0.0;
            ui.style_mut().spacing.item_spacing.y = 1.0;
            super::surfaces::frame(
                ui,
                16,
                super::surfaces::Elevation::Popover,
                egui::Margin::symmetric(4, 4),
                |ui| {
                    ui.set_min_width(160.0);
                    ui.set_max_width(204.0);
                    add(ui);
                },
            )
            .response
        });
    ctx.data_mut(|d| {
        d.insert_temp(compact_flag, false);
    });
    if !reduced && (s_scale.value - 1.0).abs() > 0.002 {
        let sc = s_scale.value.clamp(0.82, 1.06);
        let pivot = area.response.rect.left_top();
        let trans = pivot.to_vec2() * (1.0 - sc);
        ctx.transform_layer_shapes(area.response.layer_id, egui::emath::TSTransform::new(trans, sc));
    }

    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let clicked_outside = ctx.input(|i| i.pointer.any_pressed())
        && !ctx.pointer_interact_pos().is_some_and(|p| area.response.rect.contains(p))
        && !resp.secondary_clicked();
    if escape || clicked_outside {
        ctx.memory_mut(|m| m.close_popup());
    }
}

#[cfg(test)]
mod caps_and_micro_tests {
    use super::*;

    #[test]
    fn all_caps_job_uppercases_and_tracks_in_range() {
        let job = all_caps_job("Boarding Pass", 12.0, 0.08, Color32::WHITE, true);
        assert_eq!(job.text, "BOARDING PASS");
        let fmt = &job.sections[0].format;
        assert!((fmt.extra_letter_spacing - 12.0 * 0.08).abs() < 1e-4);

        let clamped = all_caps_job("hi", 10.0, 0.40, Color32::WHITE, false);
        let clamped_sp = clamped.sections[0].format.extra_letter_spacing;
        assert!(clamped_sp >= 10.0 * 0.05 && clamped_sp <= 10.0 * 0.12 + 1e-4);
    }
}
