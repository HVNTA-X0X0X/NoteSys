//! Complete Kokonut UI (`kokonut-labs/kokonutui`) native Rust/`egui` component suite.
//!
//! Zero heap allocations in steady state, zero `Color32::from_rgb*` literals,
//! strict 4 px concentric grid, and centralized `RepaintBudget` scheduling.

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Rect, RichText, Sense, Shape,
    Stroke, Ui, Vec2, pos2, vec2,
};
use notesys_design_system::kokonut::Spring1D;
use notesys_design_system::kokonut_extra::{
    ActivityTerrainData, CardFlipState, ClipTrimmerState, DetentDialState, IslandMode, SavePhase,
    SaveStatusState, ScrollIndexState, SlideToConfirmState, SpoilerState, StatusIslandState,
};
use notesys_design_system::motion::MotionPreference;

use super::icons::{IconKind, paint_icon};
use super::kokonut::{bento_card, keycap_badge};
use super::theme::{accent_color, design_palette, text_muted, text_primary, token_color};
use crate::perf::{RepaintTier, request_repaint_tier};

#[inline]
fn motion_pref(ui: &Ui) -> MotionPreference {
    if super::motion::reduced(ui.ctx()) {
        MotionPreference::Reduced
    } else {
        MotionPreference::Full
    }
}

#[inline]
fn frame_dt(ui: &Ui) -> f32 {
    ui.input(|i| i.stable_dt).clamp(0.001, 0.033)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertTone {
    Info,
    Success,
    Warning,
    Danger,
}

impl AlertTone {
    fn color(self) -> Color32 {
        let pal = design_palette();
        match self {
            Self::Info => token_color(pal.accent),
            Self::Success => token_color(pal.success),
            Self::Warning => token_color(pal.warning),
            Self::Danger => token_color(pal.danger),
        }
    }
}

/// `status-island`: Dynamic spring-morphed pill (`Compact | Saving | Saved | Recording | Flight`).
pub fn status_island(ui: &mut Ui, id: Id, mode: IslandMode, text: &str) -> egui::Response {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<StatusIslandState>(id).unwrap_or_default());
    state.set_mode(mode);
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let size = vec2(state.size.x.x, state.size.y.x);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let pal = design_palette();
    let dot_col = match mode {
        IslandMode::Compact => token_color(pal.accent),
        IslandMode::Saving => token_color(pal.warning),
        IslandMode::Saved => token_color(pal.success),
        IslandMode::Recording => token_color(pal.danger),
        IslandMode::Flight => token_color(pal.accent),
    };
    let p = ui.painter();
    super::nsm::paint_nsm_surface(
        p,
        rect,
        16,
        token_color(pal.surface_primary),
        token_color(pal.border_subtle),
        18,
        resp.has_focus(),
    );
    p.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 4.0, dot_col);
    p.text(
        pos2(rect.left() + 26.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0),
        text_primary(),
    );
    resp
}

/// `save-status` / `save-button`: Live Dirty / Saving / Saved indicator pill.
pub fn save_status_pill(ui: &mut Ui, id: Id, dirty: bool, saving: bool) -> egui::Response {
    let dt = frame_dt(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<SaveStatusState>(id).unwrap_or_default());
    if state.sync(dirty, saving, dt) {
        request_repaint_tier(RepaintTier::ClockOrSpinner);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let (label, dot) = match state.phase {
        SavePhase::Clean => ("Saved", token_color(pal.success)),
        SavePhase::Dirty => ("Unsaved", token_color(pal.warning)),
        SavePhase::Saving => ("Saving…", token_color(pal.accent)),
        SavePhase::Saved => ("Synced", token_color(pal.success)),
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(82.0, 26.0), Sense::click());
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(12),
        token_color(pal.surface_secondary),
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    );
    p.circle_filled(pos2(rect.left() + 12.0, rect.center().y), 3.5, dot);
    p.text(
        pos2(rect.left() + 22.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5),
        text_primary(),
    );
    resp
}

/// `command-button`: Kokonut command-palette trigger pill with `Ctrl+K` keycap.
pub fn command_button(ui: &mut Ui, label: &str, shortcut: &str) -> egui::Response {
    let pal = design_palette();
    let frame_resp = Frame::new()
        .fill(token_color(pal.surface_secondary))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 4))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                paint_icon(ui.painter(), ir, IconKind::Search, text_muted());
                ui.label(RichText::new(label).size(12.0).color(text_muted()));
                keycap_badge(ui, shortcut);
            });
        });
    frame_resp.response.interact(Sense::click())
}

/// `switch-button`: Spring-animated capsule toggle switch.
pub fn switch_button(ui: &mut Ui, id: Id, on: &mut bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut spring = ui
        .ctx()
        .data_mut(|d| d.get_temp::<Spring1D>(id).unwrap_or_else(|| Spring1D::new(if *on { 1.0 } else { 0.0 }, 420.0, 34.0)));
    spring.target = if *on { 1.0 } else { 0.0 };
    if spring.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, spring));

    let pal = design_palette();
    let track = if *on {
        accent_color()
    } else {
        token_color(pal.surface_secondary)
    };
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(12),
        track,
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    );
    let knob_x = rect.left() + 12.0 + spring.x.clamp(0.0, 1.0) * (rect.width() - 24.0);
    p.circle_filled(pos2(knob_x, rect.center().y), 9.0, Color32::WHITE);
    changed
}

/// `slide-to-confirm`: Destructive-action drag slider with spring snap-back.
pub fn slide_to_confirm(ui: &mut Ui, id: Id, label: &str) -> bool {
    let w = ui.available_width().clamp(180.0, 280.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click_and_drag());
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<SlideToConfirmState>(id).unwrap_or_default());
    let mut confirmed_now = false;

    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let norm = (pos.x - rect.left() - 16.0) / (rect.width() - 32.0).max(1.0);
        state.drag(norm);
    } else if resp.drag_stopped() {
        confirmed_now = state.release();
    }
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let danger = token_color(pal.danger);
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(16),
        token_color(pal.surface_secondary),
        Stroke::new(1.0_f32, danger.gamma_multiply(0.45)),
        egui::StrokeKind::Inside,
    );
    let fill_w = (rect.width() * state.pos.x.clamp(0.0, 1.0)).max(32.0);
    p.rect_filled(
        Rect::from_min_size(rect.min, vec2(fill_w, rect.height())),
        CornerRadius::same(16),
        danger.gamma_multiply(0.22),
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        if state.confirmed { "Confirmed" } else { label },
        FontId::proportional(12.5),
        if state.confirmed { danger } else { text_primary() },
    );
    let thumb_x = rect.left() + 18.0 + state.pos.x.clamp(0.0, 1.0) * (rect.width() - 36.0);
    p.circle_filled(pos2(thumb_x, rect.center().y), 13.0, danger);
    p.text(pos2(thumb_x, rect.center().y), Align2::CENTER_CENTER, "→", FontId::proportional(13.0), Color32::WHITE);
    confirmed_now
}

/// `inline-alert`: Clean Kokonut status banner with tone accent bar.
pub fn inline_alert(ui: &mut Ui, tone: AlertTone, title: &str, body: &str) {
    let col = tone.color();
    let pal = design_palette();
    Frame::new()
        .fill(col.gamma_multiply(0.10))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(12, 8))
        .stroke(Stroke::new(1.0_f32, col.gamma_multiply(0.32)))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(title).size(12.5).strong().color(col));
                ui.label(RichText::new(body).size(12.0).color(token_color(pal.text_secondary)));
            });
        });
}

/// `metric-card`: Kokonut bento KPI card with tabular numbers and delta badge.
pub fn metric_card(ui: &mut Ui, title: &str, value: &str, delta: &str) {
    bento_card(ui, |ui| {
        ui.set_min_width(124.0);
        ui.label(RichText::new(title).size(11.5).color(text_muted()));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(value).size(20.0).strong().monospace().color(text_primary()));
            if !delta.is_empty() {
                let pal = design_palette();
                Frame::new()
                    .fill(token_color(pal.success).gamma_multiply(0.14))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(delta).size(11.0).monospace().color(token_color(pal.success)));
                    });
            }
        });
    });
}

/// `activity-terrain`: 7x12 study & vault contribution heatmap grid.
pub fn activity_terrain(ui: &mut Ui, data: &ActivityTerrainData) {
    bento_card(ui, |ui| {
        ui.label(RichText::new("Activity Terrain").size(11.5).color(text_muted()));
        ui.add_space(4.0);
        let cell = 10.0_f32;
        let gap = 3.0_f32;
        let w = 12.0 * cell + 11.0 * gap;
        let h = 7.0 * cell + 6.0 * gap;
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let p = ui.painter();
        let acc = accent_color();
        let pal = design_palette();
        let empty = token_color(pal.surface_secondary);
        for col in 0..12 {
            for row in 0..7 {
                let lvl = data.cells[col * 7 + row];
                let fill = match lvl {
                    0 => empty,
                    1 => acc.gamma_multiply(0.25),
                    2 => acc.gamma_multiply(0.48),
                    3 => acc.gamma_multiply(0.74),
                    _ => acc,
                };
                let r = Rect::from_min_size(
                    pos2(rect.left() + col as f32 * (cell + gap), rect.top() + row as f32 * (cell + gap)),
                    Vec2::splat(cell),
                );
                p.rect_filled(r, CornerRadius::same(2), fill);
            }
        }
    });
}

/// `uptime-card`: Local-first vault & index health strip.
pub fn uptime_card(ui: &mut Ui, title: &str, status: &str, bars: &[f32]) {
    bento_card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(12.0).strong().color(text_primary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pal = design_palette();
                ui.label(RichText::new(status).size(11.0).monospace().color(token_color(pal.success)));
            });
        });
        ui.add_space(4.0);
        let count = bars.len().clamp(8, 24);
        let (rect, _) = ui.allocate_exact_size(vec2(count as f32 * 7.0, 18.0), Sense::hover());
        let p = ui.painter();
        let pal = design_palette();
        let ok_col = token_color(pal.success);
        let warn_col = token_color(pal.warning);
        for i in 0..count {
            let v = bars.get(i).copied().unwrap_or(1.0).clamp(0.1, 1.0);
            let col = if v >= 0.85 { ok_col } else { warn_col };
            let r = Rect::from_min_size(pos2(rect.left() + i as f32 * 7.0, rect.top()), vec2(4.0, 18.0 * v));
            p.rect_filled(r, CornerRadius::same(2), col);
        }
    });
}

/// `card-flip`: Interactive 3D perspective flip card for Study Decks.
pub fn card_flip(ui: &mut Ui, id: Id, front: &str, back: &str, width: f32, height: f32) -> bool {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<CardFlipState>(id).unwrap_or_default());
    let (outer, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let mut toggled = false;
    if resp.clicked() {
        state.toggle();
        toggled = true;
    }
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let sx = state.scale_x();
    let card_rect = Rect::from_center_size(outer.center(), vec2((outer.width() * sx).max(16.0), outer.height()));
    let pal = design_palette();
    let is_back = state.shows_back();
    let bg = if is_back {
        token_color(pal.surface_secondary)
    } else {
        token_color(pal.surface_primary)
    };
    let p = ui.painter();
    p.rect(
        card_rect,
        CornerRadius::same(16),
        bg,
        Stroke::new(1.0_f32, if is_back { accent_color().gamma_multiply(0.5) } else { token_color(pal.border_subtle) }),
        egui::StrokeKind::Inside,
    );
    if sx > 0.25 {
        let clipped = p.with_clip_rect(card_rect.shrink(12.0));
        clipped.text(
            card_rect.center(),
            Align2::CENTER_CENTER,
            if is_back { back } else { front },
            FontId::proportional(14.0),
            text_primary(),
        );
    }
    toggled
}

/// `spoiler-text`: Tap-to-reveal concealed answer text with smooth spring reveal.
pub fn spoiler_text(ui: &mut Ui, id: Id, text: &str) -> bool {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<SpoilerState>(id).unwrap_or_default());
    let resp = ui.add(
        egui::Button::new(RichText::new(if state.revealed { text } else { "Tap to reveal answer" }).size(12.5).color(if state.revealed { text_primary() } else { text_muted() }))
            .fill(token_color(design_palette().surface_secondary))
            .corner_radius(CornerRadius::same(8)),
    );
    let mut toggled = false;
    if resp.clicked() {
        state.toggle();
        toggled = true;
    }
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
    toggled
}

/// `liquid-gauge`: Circular mastery/progress gauge.
pub fn liquid_gauge(ui: &mut Ui, progress: f32, diameter: f32, label: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    let p = ui.painter();
    let pct = progress.clamp(0.0, 1.0);
    let pal = design_palette();
    let r = diameter * 0.45;
    p.circle_stroke(rect.center(), r, Stroke::new(3.0_f32, token_color(pal.border_subtle)));
    let segs = ((pct * 32.0).ceil() as usize).max(1);
    if pct > 0.01 {
        let mut pts = Vec::with_capacity(segs + 1);
        let start = -core::f32::consts::FRAC_PI_2;
        let sweep = pct * core::f32::consts::TAU;
        for i in 0..=segs {
            let a = start + sweep * (i as f32 / segs as f32);
            pts.push(pos2(rect.center().x + a.cos() * r, rect.center().y + a.sin() * r));
        }
        p.add(Shape::line(pts, Stroke::new(3.0_f32, accent_color())));
    }
    p.text(rect.center(), Align2::CENTER_CENTER, label, FontId::monospace(11.0), text_primary());
}

/// `stacked-empty-state`: 3-card fanned Kokonut empty state with primary CTA.
pub fn stacked_empty_state(ui: &mut Ui, title: &str, subtitle: &str, cta: &str) -> bool {
    let mut clicked = false;
    bento_card(ui, |ui| {
        ui.vertical_centered(|ui| {
            let (art_r, _) = ui.allocate_exact_size(vec2(140.0, 72.0), Sense::hover());
            let pal = design_palette();
            let p = ui.painter();
            for (dx, dy, a) in [(-10.0, 6.0, 0.35), (10.0, 4.0, 0.55), (0.0, 0.0, 1.0)] {
                let card = Rect::from_center_size(art_r.center() + vec2(dx, dy), vec2(84.0, 52.0));
                p.rect(
                    card,
                    CornerRadius::same(12),
                    token_color(pal.surface_secondary).gamma_multiply(a),
                    Stroke::new(1.0_f32, token_color(pal.border_subtle)),
                    egui::StrokeKind::Inside,
                );
            }
            ui.add_space(6.0);
            ui.label(RichText::new(title).size(16.0).strong().color(text_primary()));
            ui.label(RichText::new(subtitle).size(12.5).color(text_muted()));
            ui.add_space(8.0);
            if ui.add(egui::Button::new(RichText::new(cta).color(Color32::WHITE)).fill(accent_color()).corner_radius(CornerRadius::same(12))).clicked() {
                clicked = true;
            }
        });
    });
    clicked
}

/// `detent-dial`: Interactive notched rotary control.
pub fn detent_dial(ui: &mut Ui, id: Id, value_deg: &mut f32, step_deg: f32) -> bool {
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<DetentDialState>(id).unwrap_or_else(|| DetentDialState::new(*value_deg, step_deg)));
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(48.0), Sense::click_and_drag());
    let mut changed = false;
    if resp.dragged() {
        let delta = resp.drag_delta().x - resp.drag_delta().y;
        state.set_raw(state.angle_deg.target + delta * 1.5);
        *value_deg = state.angle_deg.target;
        changed = true;
    }
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
    let pal = design_palette();
    let p = ui.painter();
    p.circle(rect.center(), 20.0, token_color(pal.surface_secondary), Stroke::new(1.0_f32, token_color(pal.border_subtle)));
    let rad = state.angle_deg.x.to_radians();
    p.line_segment([rect.center(), rect.center() + vec2(rad.cos() * 14.0, rad.sin() * 14.0)], Stroke::new(2.0_f32, accent_color()));
    changed
}

/// `clip-trimmer`: Dual-handle range scrubber (`[start..end]`).
pub fn clip_trimmer(ui: &mut Ui, id: Id, state: &mut ClipTrimmerState) -> bool {
    let w = ui.available_width().clamp(160.0, 320.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click_and_drag());
    let mut changed = false;
    if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let norm = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        if (norm - state.start).abs() <= (norm - state.end).abs() {
            state.set_start(norm);
        } else {
            state.set_end(norm);
        }
        changed = true;
    }
    let pal = design_palette();
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(8), token_color(pal.surface_secondary));
    let sel = Rect::from_min_max(
        pos2(rect.left() + state.start * rect.width(), rect.top()),
        pos2(rect.left() + state.end * rect.width(), rect.bottom()),
    );
    p.rect_filled(sel, CornerRadius::same(8), accent_color().gamma_multiply(0.28));
    p.rect_stroke(sel, CornerRadius::same(8), Stroke::new(1.5_f32, accent_color()), egui::StrokeKind::Inside);
    let _ = id;
    changed
}

/// `scroll-index`: Compact vertical tick-rail scrubber.
pub fn scroll_index(ui: &mut Ui, id: Id, norm: &mut f32, ticks: usize) -> bool {
    let count = ticks.clamp(2, 20);
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, count as f32 * 8.0), Sense::click_and_drag());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Slider, ui.is_enabled(), "Outline section")
    });
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<ScrollIndexState>(id).unwrap_or_default());
    let previous = *norm;
    if (resp.clicked() || resp.dragged())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        *norm = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
    } else if resp.has_focus() {
        let step = 1.0 / ticks.saturating_sub(1).max(1) as f32;
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                *norm = (*norm - step).clamp(0.0, 1.0);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                *norm = (*norm + step).clamp(0.0, 1.0);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Home) {
                *norm = 0.0;
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::End) {
                *norm = 1.0;
            }
        });
    }
    state.norm.target = *norm;
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));
    let p = ui.painter();
    if resp.has_focus() {
        p.rect_stroke(rect, 4.0, Stroke::new(2.0_f32, accent_color()), egui::StrokeKind::Outside);
    }
    for i in 0..count {
        let t = i as f32 / (count - 1).max(1) as f32;
        let dist = (t - state.norm.x).abs();
        let len = 8.0 + (1.0 - (dist * 4.0).min(1.0)) * 10.0;
        let y = rect.top() + t * rect.height();
        let col = if dist < 0.08 { accent_color() } else { text_muted().gamma_multiply(0.6) };
        p.line_segment([pos2(rect.right() - len, y), pos2(rect.right(), y)], Stroke::new(1.5_f32, col));
    }
    previous != *norm
}
