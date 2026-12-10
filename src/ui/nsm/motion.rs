//! NSM UI Kinetic Typography, Procedural Ambient Backdrops & Interactive Motion Primitives.
//!
//! Deeply interlaced with `super::paint_nsm_surface`, `super::paint_nsm_focus_ring`,
//! `super::StackBuf`, and closed-form springs with zero `format!()` heap churn.

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, RichText, Sense, Stroke, Ui,
    pos2, vec2,
};
use notesys_design_system::motion::{MotionPreference, SpringSpec, SpringState};

use super::{StackBuf, frame_dt, motion_pref, paint_nsm_surface};
use crate::perf::{RepaintTier, request_repaint_tier};
use crate::ui::motion as ui_motion;
use crate::ui::theme::{
    accent_color, border_subtle, design_palette, is_dark, mono_family, semibold_family, text_muted,
    text_primary, text_secondary, token_color, top_highlight,
};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KineticTextStyle {
    SplitFlap,
    Spoiler,
    MarkerSweep,
    Typewriter,
    Encrypted,
    Glitch,
    Highlight,
    Pressure,
    Squiggly,
}

#[allow(dead_code)]
pub fn kinetic_text(ui: &mut Ui, id: Id, text: &str, style: KineticTextStyle, font_size: f32) -> bool {
    let reduced = motion_pref(ui) != MotionPreference::Full;
    match style {
        KineticTextStyle::SplitFlap => {
            let pal = design_palette();
            let font = FontId::new(font_size, mono_family());
            let cell_w = (font_size * 0.72).max(14.0);
            let cell_h = (font_size * 1.40).max(24.0);
            let mut clicked = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for ch in text.chars().take(16) {
                    if ch == ' ' { ui.add_space(6.0); continue; }
                    let (r, resp) = ui.allocate_exact_size(vec2(cell_w, cell_h), Sense::click());
                    clicked |= resp.clicked();
                    let p = ui.painter();
                    paint_nsm_surface(p, r, 4, token_color(pal.surface_secondary), token_color(pal.border_subtle), 12, resp.has_focus());
                    p.hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, Color32::from_black_alpha(48)));
                    let mut buf = [0u8; 4];
                    p.text(r.center(), Align2::CENTER_CENTER, ch.encode_utf8(&mut buf), font.clone(), text_primary());
                }
            });
            clicked
        }
        KineticTextStyle::Spoiler => {
            let rev_id = id.with("spoiler_rev");
            let mut revealed = ui.ctx().data(|d| d.get_temp::<bool>(rev_id)).unwrap_or(false);
            let font = FontId::proportional(font_size);
            let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), text_primary());
            let (r, resp) = ui.allocate_exact_size(galley.size() + vec2(12.0, 6.0), Sense::click());
            if resp.clicked() {
                revealed = !revealed;
                ui.ctx().data_mut(|d| d.insert_temp(rev_id, revealed));
            }
            let p = ui.painter();
            if revealed {
                paint_nsm_surface(p, r, 4, accent_color().gamma_multiply(0.10), accent_color().gamma_multiply(0.28), 0, resp.has_focus());
                p.text(r.center(), Align2::CENTER_CENTER, text, font, text_primary());
            } else {
                paint_nsm_surface(p, r, 4, token_color(design_palette().surface_elevated), border_subtle(), 12, resp.has_focus());
                let dots = ((r.width() / 8.0) as usize).clamp(3, 24);
                for k in 0..dots {
                    let x = r.left() + 6.0 + k as f32 * ((r.width() - 12.0) / dots.max(1) as f32);
                    p.circle_filled(pos2(x, r.center().y + if k % 2 == 0 { -2.0 } else { 2.0 }), 1.4, text_muted().gamma_multiply(0.7));
                }
            }
            resp.on_hover_text(if revealed { "Click to conceal" } else { "Click to reveal" })
                .clicked()
        }
        KineticTextStyle::MarkerSweep | KineticTextStyle::Highlight => {
            let font = FontId::new(font_size, semibold_family());
            let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), text_primary());
            let (r, resp) = ui.allocate_exact_size(galley.size() + vec2(8.0, 4.0), Sense::hover());
            let hov = ui_motion::hover_fade(ui.ctx(), id.with("mk_hov"), resp.hovered());
            let k = if reduced { 1.0 } else { 0.85 + 0.15 * hov };
            let hl = Rect::from_min_size(pos2(r.left(), r.bottom() - r.height() * 0.42), vec2(r.width() * k, r.height() * 0.38));
            ui.painter().rect_filled(hl, CornerRadius::same(4), accent_color().gamma_multiply(0.24));
            ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font, text_primary());
            false
        }
        KineticTextStyle::Encrypted => {
            let font = FontId::new(font_size, mono_family());
            let (r, resp) = ui.allocate_exact_size(vec2((text.len().max(4) as f32 * font_size * 0.62).min(260.0), font_size + 6.0), Sense::hover());
            if resp.hovered() || reduced {
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, text, font, text_secondary());
            } else {
                const GLYPHS: &[u8] = b"*#@%&$+=";
                use std::fmt::Write as _;
                let mut ebuf = StackBuf::<64>::new();
                for (i, b) in text.bytes().take(64).enumerate() {
                    let ch = if b.is_ascii_whitespace() { ' ' } else { GLYPHS[(i * 7 + b as usize) % GLYPHS.len()] as char };
                    let _ = write!(ebuf, "{ch}");
                }
                ui.painter().text(r.left_center(), Align2::LEFT_CENTER, ebuf.as_str(), font, text_secondary());
            }
            false
        }
        KineticTextStyle::Squiggly => {
            let font = FontId::proportional(font_size);
            let galley = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), text_primary());
            let (r, _) = ui.allocate_exact_size(galley.size() + vec2(4.0, 6.0), Sense::hover());
            let p = ui.painter();
            p.text(pos2(r.left() + 2.0, r.top() + 1.0), Align2::LEFT_TOP, text, font, text_primary());
            let steps = ((r.width() / 4.0) as usize).clamp(4, 64);
            let mut prev = pos2(r.left(), r.bottom() - 2.0);
            for s in 1..=steps {
                let t = s as f32 / steps as f32;
                let cur = pos2(r.left() + t * r.width(), r.bottom() - 2.0 + (t * steps as f32 * 1.4).sin() * 1.5);
                p.line_segment([prev, cur], Stroke::new(1.2_f32, accent_color()));
                prev = cur;
            }
            false
        }
        KineticTextStyle::Typewriter | KineticTextStyle::Glitch | KineticTextStyle::Pressure => {
            ui.label(
                RichText::new(text)
                    .size(font_size)
                    .family(if matches!(style, KineticTextStyle::Typewriter) { mono_family() } else { semibold_family() })
                    .color(text_primary()),
            );
            false
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackdropStyle {
    #[default]
    DotField,
    TopoContours,
    FlowField,
    BackgroundPaths,
    Halftone,
    BorderBeam,
    Spotlight,
    GridBoxes,
}

#[allow(dead_code)]
pub fn paint_ambient_backdrop(painter: &egui::Painter, rect: Rect, style: BackdropStyle, time_s: f32, reduced_motion: bool) {
    let t = if reduced_motion { 0.0 } else { time_s * 0.35 };
    let ink = if is_dark() { Color32::from_white_alpha(18) } else { Color32::from_black_alpha(14) };
    let acc = accent_color().gamma_multiply(if is_dark() { 0.16 } else { 0.10 });
    let clip = painter.with_clip_rect(rect);
    match style {
        BackdropStyle::DotField | BackdropStyle::Halftone => {
            let step = 18.0_f32;
            let cols = (rect.width() / step).ceil() as usize;
            let rows = (rect.height() / step).ceil() as usize;
            for r in 0..rows.min(28) {
                for c in 0..cols.min(48) {
                    let x = rect.left() + c as f32 * step + 9.0;
                    let y = rect.top() + r as f32 * step + 9.0;
                    let rad = if style == BackdropStyle::Halftone { 1.0 + 1.2 * ((x - rect.center().x).abs() / rect.width().max(1.0)) } else { 1.1 };
                    clip.circle_filled(pos2(x, y), rad, ink);
                }
            }
        }
        BackdropStyle::TopoContours | BackdropStyle::FlowField | BackdropStyle::BackgroundPaths => {
            for band in 0..6 {
                let y0 = rect.top() + rect.height() * (0.15 + band as f32 * 0.14);
                let col = if band % 2 == 0 { ink } else { acc };
                let mut prev = pos2(rect.left(), y0 + (band as f32 * 0.9 + t).sin() * 10.0);
                for i in 1..=20 {
                    let u = i as f32 / 20.0;
                    let cur = pos2(rect.left() + u * rect.width(), y0 + (u * 5.0 + band as f32 * 0.9 + t).sin() * 10.0);
                    clip.line_segment([prev, cur], Stroke::new(1.0_f32, col));
                    prev = cur;
                }
            }
        }
        BackdropStyle::BorderBeam => {
            clip.rect_stroke(rect.shrink(1.0), CornerRadius::same(12), Stroke::new(1.5_f32, acc), egui::StrokeKind::Inside);
        }
        BackdropStyle::Spotlight => {
            clip.circle_filled(pos2(rect.center().x, rect.top() + rect.height() * 0.25), rect.width() * 0.35, acc.gamma_multiply(0.45));
        }
        BackdropStyle::GridBoxes => {
            let step = 24.0_f32;
            let mut x = rect.left();
            while x < rect.right() { clip.vline(x, rect.y_range(), Stroke::new(1.0_f32, ink.gamma_multiply(0.6))); x += step; }
            let mut y = rect.top();
            while y < rect.bottom() { clip.hline(rect.x_range(), y, Stroke::new(1.0_f32, ink.gamma_multiply(0.6))); y += step; }
        }
    }
}

#[allow(dead_code)]
pub fn flip_card(ui: &mut Ui, id: Id, flipped: &mut bool, front: impl FnOnce(&mut Ui), back: impl FnOnce(&mut Ui)) {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut sp = ui.ctx().data_mut(|d| d.get_temp::<SpringState>(id).unwrap_or_else(|| SpringState::at(if *flipped { 1.0 } else { 0.0 })));
    if sp.step(if *flipped { 1.0 } else { 0.0 }, SpringSpec::STANDARD, dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, sp));
    let t = sp.value.clamp(0.0, 1.0);
    let show_back = t >= 0.5;
    let vis = ((t - 0.5).abs() * 2.0).clamp(0.25, 1.0);
    let pal = design_palette();
    ui.scope(|ui| {
        ui.set_opacity(vis);
        let resp = Frame::new()
            .fill(token_color(pal.surface_primary))
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::same(20))
            .stroke(Stroke::new(1.0_f32, if show_back { accent_color().gamma_multiply(0.45) } else { token_color(pal.border_subtle) }))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if show_back { back(ui); } else { front(ui); }
            });
        if is_dark() { top_highlight(ui.painter(), resp.response.rect, 16.0, 20); }
        if resp.response.interact(Sense::click()).clicked() { *flipped = !*flipped; }
    });
}

#[allow(dead_code)]
pub fn card_stack(ui: &mut Ui, id: Id, index: &mut usize, total: usize, render_top: impl FnOnce(&mut Ui, usize)) {
    if total == 0 { return; }
    *index = (*index).min(total - 1);
    let pal = design_palette();
    let w = ui.available_width().max(200.0);
    if total > 1 {
        let (peek, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
        let bg_r = Rect::from_min_max(pos2(peek.left() + 12.0, peek.top()), pos2(peek.right() - 12.0, peek.bottom() + 6.0));
        paint_nsm_surface(ui.painter(), bg_r, 12, token_color(pal.surface_secondary), border_subtle(), 0, false);
    }
    let resp = Frame::new()
        .fill(token_color(pal.surface_primary))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, border_subtle()))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            render_top(ui, *index);
        });
    if is_dark() { top_highlight(ui.painter(), resp.response.rect, 12.0, 18); }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if super::button(ui, (id, "prev"), None, "Prev", super::ButtonVariant::Ghost, 24.0).clicked() {
            *index = if *index == 0 { total - 1 } else { *index - 1 };
        }
        {
            use std::fmt::Write as _;
            let mut cbuf = StackBuf::<24>::new();
            let _ = write!(cbuf, "{} / {total}", *index + 1);
            ui.label(RichText::new(cbuf.as_str()).size(11.0).family(mono_family()).color(text_muted()));
        }
        if super::button(ui, (id, "next"), None, "Next", super::ButtonVariant::Ghost, 24.0).clicked() {
            *index = (*index + 1) % total;
        }
    });
}

#[allow(dead_code)]
pub fn scroll_progress_bar(ui: &mut Ui, fraction: f32) {
    let f = fraction.clamp(0.0, 1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 4.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 2.0, border_subtle().gamma_multiply(0.45));
    if f > 0.005 {
        p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width() * f, rect.height())), 2.0, accent_color());
    }
}

#[allow(dead_code)]
pub fn wave_trimmer(ui: &mut Ui, id: Id, peaks: &[f32], start_norm: &mut f32, end_norm: &mut f32, playhead_norm: &mut f32) -> bool {
    let _ = id;
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 44.0), Sense::click_and_drag());
    if (resp.clicked() || resp.dragged()) && let Some(pos) = resp.interact_pointer_pos() {
        let t = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        if (t - *start_norm).abs() < 0.06 { *start_norm = t.min(*end_norm - 0.05).clamp(0.0, 0.95); }
        else if (t - *end_norm).abs() < 0.06 { *end_norm = t.max(*start_norm + 0.05).clamp(0.05, 1.0); }
        else { *playhead_norm = t; }
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let pal = design_palette();
        let p = ui.painter();
        paint_nsm_surface(p, rect, 8, token_color(pal.surface_secondary), border_subtle(), 0, resp.has_focus());
        let n = peaks.len().clamp(16, 64);
        let step = (rect.width() - 12.0) / n as f32;
        for i in 0..n {
            let amp = peaks.get(i).copied().unwrap_or_else(|| 0.25 + 0.55 * ((i as f32 * 0.7).sin().abs()));
            let in_sel = (i as f32 / n as f32) >= *start_norm && (i as f32 / n as f32) <= *end_norm;
            let col = if in_sel { accent_color() } else { text_muted().gamma_multiply(0.45) };
            let bh = (amp.clamp(0.1, 1.0) * (rect.height() - 12.0)).max(4.0);
            let x = rect.left() + 6.0 + i as f32 * step;
            p.rect_filled(Rect::from_center_size(pos2(x + step * 0.5, rect.center().y), vec2((step * 0.55).max(2.0), bh)), 1.5, col);
        }
        p.vline(rect.left() + *start_norm * rect.width(), rect.y_range(), Stroke::new(2.0_f32, token_color(pal.warning)));
        p.vline(rect.left() + *end_norm * rect.width(), rect.y_range(), Stroke::new(2.0_f32, token_color(pal.warning)));
        p.vline(rect.left() + *playhead_norm * rect.width(), rect.y_range(), Stroke::new(1.5_f32, text_primary()));
    }
    changed
}

#[allow(dead_code)]
pub fn photo_adjuster(ui: &mut Ui, id: Id, focal: &mut (f32, f32), angle_deg: &mut f32) -> bool {
    let mut changed = false;
    let (rect, resp) = ui.allocate_exact_size(vec2(144.0, 92.0), Sense::click_and_drag());
    if (resp.clicked() || resp.dragged()) && let Some(pos) = resp.interact_pointer_pos() {
        focal.0 = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        focal.1 = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let pal = design_palette();
        let p = ui.painter();
        paint_nsm_surface(p, rect, 8, token_color(pal.surface_secondary), border_subtle(), 0, resp.has_focus());
        for k in [1.0 / 3.0, 2.0 / 3.0] {
            p.vline(rect.left() + rect.width() * k, rect.y_range(), Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.5)));
            p.hline(rect.x_range(), rect.top() + rect.height() * k, Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.5)));
        }
        let fp = pos2(rect.left() + focal.0 * rect.width(), rect.top() + focal.1 * rect.height());
        p.circle_stroke(fp, 7.0, Stroke::new(2.0_f32, accent_color()));
        p.circle_filled(fp, 2.5, accent_color());
    }
    ui.add_space(4.0);
    if ui.add(super::slider(angle_deg, -45.0..=45.0).step_by(1.0).fixed_decimals(0).suffix("°").width(144.0)).changed() {
        changed = true;
    }
    let _ = id;
    changed
}

#[allow(dead_code)]
pub fn streak_badge(ui: &mut Ui, days: u32) {
    use std::fmt::Write as _;
    let pal = design_palette();
    let col = if days > 0 { token_color(pal.warning) } else { text_muted() };
    let mut sbuf = StackBuf::<20>::new();
    let _ = write!(sbuf, "{days}d streak");
    Frame::new()
        .fill(col.gamma_multiply(0.14))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(8, 2))
        .stroke(Stroke::new(1.0_f32, col.gamma_multiply(0.32)))
        .show(ui, |ui| {
            ui.label(RichText::new(sbuf.as_str()).size(11.5).family(mono_family()).color(col));
        });
}

#[allow(dead_code)]
pub fn console_log_view(ui: &mut Ui, id: Id, lines: &[&str]) {
    let pal = design_palette();
    Frame::new()
        .fill(token_color(pal.surface_secondary))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(8))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt(id).max_height(120.0).show(ui, |ui| {
                for &line in lines {
                    let col = if line.starts_with('+') { token_color(pal.success) }
                        else if line.starts_with('-') { token_color(pal.danger) }
                        else { text_secondary() };
                    ui.label(RichText::new(line).size(11.0).family(mono_family()).color(col));
                }
            });
        });
}
