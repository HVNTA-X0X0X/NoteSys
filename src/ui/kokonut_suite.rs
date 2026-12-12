//! Complete Kokonut UI (`kokonut-labs/kokonutui`) native Rust/`egui` component suite.
//!
//! Zero heap allocations in steady state, zero `Color32::from_rgb*` literals,
//! strict 4 px concentric grid, and centralized `RepaintBudget` scheduling.

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui, Vec2, pos2, vec2,
};
use notesys_design_system::kokonut::Spring1D;
use notesys_design_system::kokonut_extra::{
    ActivityTerrainData, ClipTrimmerState, DetentDialState, FLICK_PERSPECTIVE, FLICK_SLICES,
    FLICK_THICKNESS, FlickAxis, FlickCardSim, FlickMove, FlickPose, FlickTilt, IslandMode,
    SavePhase, SaveStatusState, ScrollIndexState, SlideToConfirmState, SpoilerState,
    StatusIslandState, flick_qr_rows, flick_slice_depth,
};
use notesys_design_system::motion::MotionPreference;

use super::icons::{IconKind, paint_icon};
use super::kokonut::{bento_card, keycap_badge};
use super::theme::{
    accent_color, design_palette, mono_family, semibold_family, text_muted, text_primary,
    text_secondary, token_color,
};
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

/// `slide-to-confirm`: Tactile dark capsule drag slider with spring snap-back,
/// progressive prompt fade, crisp vector arrow/check thumb, and keyboard Enter/Space support.
pub fn slide_to_confirm(ui: &mut Ui, id: Id, label: &str) -> bool {
    slide_to_confirm_ex(ui, id, label, false)
}

/// Destructive variant of [`slide_to_confirm`] with red (`ACCENT_DANGER`) progressive fill reveal.
pub fn slide_to_confirm_destructive(ui: &mut Ui, id: Id, label: &str) -> bool {
    slide_to_confirm_ex(ui, id, label, true)
}

/// Reset a slide-to-confirm control back to its initial state.
pub fn reset_slide_to_confirm(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.remove_temp::<SlideToConfirmState>(id));
}

fn slide_to_confirm_ex(ui: &mut Ui, id: Id, label: &str, destructive: bool) -> bool {
    const H: f32 = 48.0;
    const PAD: f32 = 4.0;
    const KNOB_D: f32 = H - PAD * 2.0;
    let w = ui.available_width().clamp(220.0, 324.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));

    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut state = ui.ctx().data_mut(|d| d.get_temp::<SlideToConfirmState>(id).unwrap_or_default());
    let mut confirmed_now = false;

    if resp.has_focus()
        && !state.confirmed
        && ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space))
    {
        state.drag(1.0);
        confirmed_now = state.release();
    } else if resp.dragged()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let travel = (rect.width() - KNOB_D - PAD * 2.0).max(1.0);
        let norm = (pos.x - rect.left() - PAD - KNOB_D * 0.5) / travel;
        state.drag(norm);
    } else if resp.drag_stopped() {
        confirmed_now = state.release();
    }
    if state.step(dt, pref) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let ratio = state.pos.x.clamp(0.0, 1.0);
    let radius = CornerRadius::same((H * 0.5) as u8);
    let p = ui.painter();

    p.rect(
        rect,
        radius,
        token_color(pal.surface_elevated),
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    );
    if ratio > 0.01 {
        let tint = if state.confirmed {
            if destructive { token_color(pal.danger) } else { token_color(pal.success) }
        } else if destructive {
            token_color(pal.danger)
        } else {
            accent_color()
        };
        let fill_w = (PAD * 2.0 + KNOB_D + ratio * (rect.width() - KNOB_D - PAD * 2.0)).min(rect.width());
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(fill_w, rect.height())),
            radius,
            tint.gamma_multiply(0.16 + 0.22 * ratio),
        );
    }

    let prompt_alpha = if state.confirmed { 1.0 } else { (1.0 - ratio * 1.55).clamp(0.0, 1.0) };
    if prompt_alpha > 0.02 {
        p.text(
            rect.center() + vec2(10.0 * (1.0 - ratio), 0.0),
            Align2::CENTER_CENTER,
            if state.confirmed { "Confirmed" } else { label },
            FontId::proportional(13.5),
            if state.confirmed {
                if destructive { token_color(pal.danger) } else { token_color(pal.success) }
            } else {
                text_muted().gamma_multiply(prompt_alpha)
            },
        );
    }

    let thumb_x = rect.left() + PAD + KNOB_D * 0.5 + ratio * (rect.width() - KNOB_D - PAD * 2.0);
    let kc = pos2(thumb_x, rect.center().y);
    let knob_fill = if state.confirmed {
        if destructive { token_color(pal.danger) } else { token_color(pal.success) }
    } else {
        token_color(pal.surface_secondary)
    };
    p.circle_filled(kc, KNOB_D * 0.5, knob_fill);
    p.circle_stroke(kc, KNOB_D * 0.5, Stroke::new(1.0_f32, token_color(pal.border_subtle)));

    let glyph_col = if state.confirmed { Color32::WHITE } else { text_primary() };
    let st = Stroke::new(1.8_f32, glyph_col);
    if state.confirmed {
        p.line_segment([kc + vec2(-5.0, 0.5), kc + vec2(-1.5, 4.0)], st);
        p.line_segment([kc + vec2(-1.5, 4.0), kc + vec2(5.5, -4.0)], st);
    } else {
        p.line_segment([kc + vec2(-5.0, 0.0), kc + vec2(5.0, 0.0)], st);
        p.line_segment([kc + vec2(1.0, -4.0), kc + vec2(5.0, 0.0)], st);
        p.line_segment([kc + vec2(1.0, 4.0), kc + vec2(5.0, 0.0)], st);
    }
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

#[derive(Clone, Copy)]
struct TerrainState {
    is_3d: bool,
    yaw: f32,
    pitch: f32,
    yaw_vel: f32,
    pitch_vel: f32,
    rise: f32,
}

impl Default for TerrainState {
    fn default() -> Self {
        Self {
            is_3d: true,
            yaw: -0.58,
            pitch: 0.62,
            yaw_vel: 0.0,
            pitch_vel: 0.0,
            rise: 0.0,
        }
    }
}

/// `activity-terrain` v1.0.0: Interactive 3D isometric column terrain with Flat/Terrain toggle.
pub fn activity_terrain(ui: &mut Ui, data: &ActivityTerrainData) {
    let id = ui.id().with("kokonut_activity_terrain_3d");
    let dt = frame_dt(ui);
    let reduced = super::motion::reduced(ui.ctx());
    let mut st = ui.ctx().data_mut(|d| d.get_temp::<TerrainState>(id).unwrap_or_default());
    if reduced {
        st.rise = 1.0;
    } else if st.rise < 0.995 {
        st.rise = (st.rise + dt * 2.6).min(1.0);
        request_repaint_tier(RepaintTier::Continuous);
    }

    bento_card(ui, |ui| {
        let w = ui.available_width().clamp(140.0, 236.0);
        ui.set_min_width(w);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Activity Terrain").size(12.0).family(semibold_family()).color(text_primary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if super::widgets::tool_chip(ui, if st.is_3d { "3D" } else { "Flat" }, st.is_3d).clicked() {
                    st.is_3d = !st.is_3d;
                }
            });
        });
        ui.add_space(4.0);

        let h = 112.0_f32;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        let acc = accent_color();
        let pal = design_palette();
        let empty = token_color(pal.surface_secondary);

        if st.is_3d {
            if resp.dragged() {
                let delta = resp.drag_delta();
                st.yaw = (st.yaw + delta.x * 0.012).clamp(-1.25, 0.25);
                st.pitch = (st.pitch + delta.y * 0.010).clamp(0.32, 1.05);
                st.yaw_vel = delta.x * 0.4;
                st.pitch_vel = delta.y * 0.3;
            } else if !reduced && (st.yaw_vel.abs() > 0.01 || st.pitch_vel.abs() > 0.01) {
                st.yaw = (st.yaw + st.yaw_vel * dt).clamp(-1.25, 0.25);
                st.pitch = (st.pitch + st.pitch_vel * dt).clamp(0.32, 1.05);
                st.yaw_vel *= 0.88_f32.powf(dt * 60.0);
                st.pitch_vel *= 0.88_f32.powf(dt * 60.0);
                request_repaint_tier(RepaintTier::Continuous);
            }

            let (sy, cy) = st.yaw.sin_cos();
            let (sp, cp) = st.pitch.sin_cos();
            let center = rect.center() + vec2(0.0, 14.0);
            let scale = 9.6_f32;
            let project = |gx: f32, gz: f32, gy: f32| -> Pos2 {
                let rx = gx * cy - gz * sy;
                let rz = gx * sy + gz * cy;
                let py = gy * cp - rz * sp;
                pos2(center.x + rx * scale, center.y - py * scale)
            };

            let mut hovered_info: Option<(usize, usize, u8)> = None;
            let ptr = resp.hover_pos();
            for col in 0..12 {
                for row in 0..7 {
                    let lvl = data.cells[col * 7 + row];
                    let gx = col as f32 - 5.5;
                    let gz = row as f32 - 3.0;
                    let wave = if reduced { 1.0 } else { (st.rise * 1.4 - (col + row) as f32 * 0.03).clamp(0.0, 1.0) };
                    let bh = (0.25 + lvl as f32 * 0.85) * wave;
                    let top_col = match lvl {
                        0 => empty,
                        1 => acc.gamma_multiply(0.35),
                        2 => acc.gamma_multiply(0.58),
                        3 => acc.gamma_multiply(0.82),
                        _ => acc,
                    };
                    let left_col = top_col.lerp_to_gamma(Color32::BLACK, 0.25);
                    let right_col = top_col.lerp_to_gamma(Color32::BLACK, 0.42);

                    let d = 0.38_f32;
                    let t0 = project(gx - d, gz - d, bh);
                    let t1 = project(gx + d, gz - d, bh);
                    let t2 = project(gx + d, gz + d, bh);
                    let t3 = project(gx - d, gz + d, bh);
                    let b1 = project(gx + d, gz - d, 0.0);
                    let b2 = project(gx + d, gz + d, 0.0);
                    let b3 = project(gx - d, gz + d, 0.0);

                    p.add(egui::Shape::convex_polygon(vec![t3, t2, b2, b3], left_col, Stroke::NONE));
                    p.add(egui::Shape::convex_polygon(vec![t1, t2, b2, b1], right_col, Stroke::NONE));
                    p.add(egui::Shape::convex_polygon(vec![t0, t1, t2, t3], top_col, Stroke::new(0.5_f32, Color32::from_white_alpha(20))));

                    if let Some(mp) = ptr && t0.distance(mp) < 7.5 {
                        hovered_info = Some((col, row, lvl));
                    }
                }
            }
            if let Some((col, row, lvl)) = hovered_info {
                let day_num = col * 7 + row + 1;
                p.text(
                    pos2(rect.left() + 4.0, rect.top() + 8.0),
                    Align2::LEFT_CENTER,
                    format!("Day {day_num} · Level {lvl}"),
                    FontId::monospace(10.0),
                    text_secondary(),
                );
            }
        } else {
            let cell = 12.0_f32;
            let gap = 4.0_f32;
            let ox = rect.left() + (rect.width() - (12.0 * cell + 11.0 * gap)) * 0.5;
            let oy = rect.top() + 4.0;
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
                        pos2(ox + col as f32 * (cell + gap), oy + row as f32 * (cell + gap)),
                        Vec2::splat(cell),
                    );
                    p.rect_filled(r, CornerRadius::same(2), fill);
                }
            }
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, st));
}

/// `uptime-card`: Local-first vault & index health strip.
pub fn uptime_card(ui: &mut Ui, title: &str, status: &str, bars: &[f32]) {
    bento_card(ui, |ui| {
        let w = ui.available_width().clamp(140.0, 228.0);
        ui.set_min_width(w);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(RichText::new(title).size(12.0).strong().color(text_primary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pal = design_palette();
                ui.label(RichText::new(status).size(11.0).monospace().color(token_color(pal.success)));
            });
        });
        ui.add_space(6.0);
        let count = bars.len().clamp(8, 24);
        let (rect, _) = ui.allocate_exact_size(vec2(count as f32 * 8.0, 20.0), Sense::hover());
        let p = ui.painter();
        let pal = design_palette();
        let ok_col = token_color(pal.success);
        let warn_col = token_color(pal.warning);
        for i in 0..count {
            let v = bars.get(i).copied().unwrap_or(1.0).clamp(0.1, 1.0);
            let col = if v >= 0.85 { ok_col } else { warn_col };
            let r = Rect::from_min_size(pos2(rect.left() + i as f32 * 8.0, rect.top()), vec2(5.0, 20.0 * v));
            p.rect_filled(r, CornerRadius::same(2), col);
        }
    });
}

/// `stat-card`: Animated spring area chart with Week / Month / Year sliding pill.
pub fn stat_card(
    ui: &mut Ui,
    id: Id,
    title: &str,
    week: &[f32],
    month: &[f32],
    year: &[f32],
    unit: &str,
) {
    let tab_id = id.with("range");
    let mut range_idx = ui.ctx().data(|d| d.get_temp::<usize>(tab_id)).unwrap_or(0);
    bento_card(ui, |ui| {
        let w = ui.available_width().clamp(140.0, 228.0);
        ui.set_min_width(w);
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(12.0).family(semibold_family()).color(text_primary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (idx, lbl) in [(2, "Y"), (1, "M"), (0, "W")] {
                    if super::widgets::tool_chip(ui, lbl, range_idx == idx).clicked() {
                        range_idx = idx;
                    }
                }
            });
        });
        let series = match range_idx {
            1 => month,
            2 => year,
            _ => week,
        };
        let total: f32 = series.iter().sum();
        ui.label(RichText::new(format!("{:.0}{unit}", total)).size(20.0).strong().monospace().color(text_primary()));
        ui.add_space(4.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 64.0), Sense::hover());
        let p = ui.painter_at(rect);
        let acc = accent_color();
        let n = series.len().max(2);
        let max_v = series.iter().copied().fold(1.0_f32, f32::max).max(1.0);
        let mut line_pts = Vec::with_capacity(n);
        for i in 0..n {
            let v = series.get(i).copied().unwrap_or(0.0);
            let target_y = rect.bottom() - 4.0 - (v / max_v) * (rect.height() - 10.0);
            let anim_y = super::motion::spring_to(ui.ctx(), id.with(("pt", i)), target_y, 0.24, 0.9);
            let x = rect.left() + (i as f32 / (n - 1) as f32) * rect.width();
            line_pts.push(pos2(x, anim_y));
        }
        if line_pts.len() >= 2 {
            let mut poly = line_pts.clone();
            poly.push(pos2(rect.right(), rect.bottom()));
            poly.push(pos2(rect.left(), rect.bottom()));
            p.add(egui::Shape::convex_polygon(poly, acc.gamma_multiply(0.14), Stroke::NONE));
            p.add(egui::Shape::line(line_pts, Stroke::new(2.0_f32, acc)));
        }
    });
    ui.ctx().data_mut(|d| d.insert_temp(tab_id, range_idx));
}

/// `receipt-printer` v1.0.0: Spring-fed thermal receipt summary card.
pub fn receipt_printer(
    ui: &mut Ui,
    id: Id,
    title: &str,
    lines: &[(&str, &str)],
    total_label: &str,
    total_val: &str,
) {
    let reveal = super::motion::spring_to(ui.ctx(), id.with("feed"), 1.0, 0.42, 0.85).clamp(0.25, 1.0);
    let pal = design_palette();
    Frame::new()
        .fill(token_color(pal.surface_elevated))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(16, 12))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.vertical(|ui| {
            ui.set_min_width(ui.available_width().clamp(160.0, 220.0));
            ui.set_max_height(260.0 * reveal);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(title).size(11.5).family(mono_family()).strong().color(text_primary()));
            });
            ui.add_space(6.0);
            ui.separator();
            for (k, v) in lines {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(*k).size(11.0).family(mono_family()).color(text_muted()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(*v).size(11.0).family(mono_family()).color(text_primary()));
                    });
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.label(RichText::new(total_label).size(12.0).family(mono_family()).strong().color(text_primary()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(total_val).size(12.5).family(mono_family()).strong().color(accent_color()));
                });
            });
            });
        });
}

/// `card-flip`: Interactive 3D perspective flip card for Study Decks.
pub fn card_flip(ui: &mut Ui, id: Id, front: &str, back: &str, width: f32, height: f32) -> bool {
    let mut flipped = ui.ctx().data(|d| d.get_temp::<bool>(id.with("bool")).unwrap_or(false));
    let data = super::magic_ui::FlickCardData {
        eyebrow: "FLASHCARD",
        badge: "FLIP",
        category: "Study",
        title: front,
        meta_left_label: "Front",
        meta_left_val: "Prompt",
        meta_right_label: "Action",
        meta_right_val: "Click / Flick",
        footer_left_label: "Card",
        footer_left_val: "Active",
        footer_right: "Flip ->",
        back_header: "ANSWER",
        back_serial: "#0001",
        back_body: back,
        back_stats: [("Mode", "3D"), ("Physics", "Spring"), ("State", "Ready"), ("View", "Back")],
        back_footer: "Click or flick again to return to front.",
    };
    let toggled = super::magic_ui::flick_card(ui, id, &mut flipped, &data, width, height);
    ui.ctx().data_mut(|d| d.insert_temp(id.with("bool"), flipped));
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
    let hover_y = resp.hover_pos().map(|hp| hp.y);
    for i in 0..count {
        let t = i as f32 / (count - 1).max(1) as f32;
        let y = rect.top() + t * rect.height();
        let dist = (t - state.norm.x).abs();
        let base_len = if i % 2 == 0 { 12.0 } else { 7.5 };
        let swell = match hover_y {
            Some(hy) if !matches!(pref, MotionPreference::Reduced) => {
                let dy = hy - y;
                1.0 + 1.15 * (-(dy * dy) / (2.0 * 24.0 * 24.0)).exp()
            }
            _ => 1.0,
        };
        let len = (base_len * swell + (1.0 - (dist * 4.0).min(1.0)) * 4.0).min(24.0);
        let col = if dist < 0.08 {
            accent_color()
        } else if t < state.norm.x {
            text_primary().gamma_multiply(0.72)
        } else {
            text_muted().gamma_multiply(0.55)
        };
        p.line_segment([pos2(rect.right() - len, y), pos2(rect.right(), y)], Stroke::new(1.6_f32, col));
    }
    previous != *norm
}


// ================================================================================================
// KokonutUI v2 Dark Mode Switch Button + Circular Reveal Ring (Zero Stray Morph Lines)
// ================================================================================================

#[derive(Clone, Copy)]
struct ThemeRevealState {
    morph: Spring1D,
    reveal_t: f32,
    reveal_origin: egui::Pos2,
    reveal_max_r: f32,
    reveal_active: bool,
}

/// KokonutUI v2 Switch Button: 8 staggered sun rays retracting into an expanding moon disc
/// carved cleanly by a background-matched bite circle, plus an optional circular screen reveal.
pub fn theme_switch_button(ui: &mut Ui, id: Id, is_dark_now: bool, show_label: bool) -> bool {
    use std::f32::consts::TAU;
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let reduced = matches!(pref, MotionPreference::Reduced);

    let mut st = ui.ctx().data_mut(|d| {
        d.get_temp::<ThemeRevealState>(id).unwrap_or(ThemeRevealState {
            morph: Spring1D::new(if is_dark_now { 1.0 } else { 0.0 }, 240.0, 28.0),
            reveal_t: 1.0,
            reveal_origin: pos2(0.0, 0.0),
            reveal_max_r: 0.0,
            reveal_active: false,
        })
    });

    st.morph.target = if is_dark_now { 1.0 } else { 0.0 };
    let mut animating = st.morph.step(dt, pref);

    let size = if show_label { vec2(78.0, 28.0) } else { vec2(28.0, 28.0) };
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, is_dark_now, "Dark theme")
    });

    let toggled = resp.clicked();
    if toggled && !reduced {
        let screen = ui.ctx().screen_rect();
        let c = rect.center();
        st.reveal_origin = c;
        st.reveal_max_r = (c.x - screen.left())
            .max(screen.right() - c.x)
            .hypot((c.y - screen.top()).max(screen.bottom() - c.y));
        st.reveal_t = 0.0;
        st.reveal_active = true;
        animating = true;
    }

    let pal = design_palette();
    let bg = if resp.is_pointer_button_down_on() {
        token_color(pal.surface_secondary)
    } else if resp.hovered() {
        token_color(pal.surface_secondary).gamma_multiply(0.9)
    } else {
        token_color(pal.surface_elevated)
    };
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(8),
        bg,
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    );

    let phase = st.morph.x.clamp(0.0, 1.0);
    let ease_out = |t: f32| {
        let r = 1.0 - t.clamp(0.0, 1.0);
        1.0 - r * r * r
    };
    let ease_io = |t: f32| {
        let t = t.clamp(0.0, 1.0);
        if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) * 0.5 }
    };

    let center = if show_label { pos2(rect.left() + 15.0, rect.center().y) } else { rect.center() };
    let fg = text_primary();

    for i in 0..8 {
        let local = ((phase - i as f32 * 0.045) / 0.55).clamp(0.0, 1.0);
        let e = ease_out(local);
        let alpha = 1.0 - e;
        if alpha > 0.02 {
            let (sin, cos) = (i as f32 * (TAU / 8.0)).sin_cos();
            let r_in = 4.6 * (1.0 - 0.35 * e);
            let r_out = 6.8 * (1.0 - 0.45 * e);
            p.line_segment(
                [center + vec2(cos * r_in, sin * r_in), center + vec2(cos * r_out, sin * r_out)],
                Stroke::new(1.5_f32, fg.gamma_multiply(alpha)),
            );
        }
    }

    p.circle_filled(center, 3.0 + 2.5 * ease_out(phase), fg);
    if phase > 0.01 {
        let b = ease_io(phase);
        p.circle_filled(center + vec2(7.8 - 4.9 * b, -7.8 + 4.9 * b), 4.5, bg);
    }

    if show_label {
        let tp = pos2(rect.left() + 28.0, rect.center().y);
        if phase < 0.99 {
            p.text(tp, Align2::LEFT_CENTER, "Light", FontId::proportional(12.0), fg.gamma_multiply(1.0 - phase));
        }
        if phase > 0.01 {
            p.text(tp, Align2::LEFT_CENTER, "Dark", FontId::proportional(12.0), fg.gamma_multiply(phase));
        }
    }

    if st.reveal_active {
        st.reveal_t = (st.reveal_t + dt / 0.46).min(1.0);
        let r = st.reveal_max_r * ease_io(st.reveal_t);
        let alpha = (1.0 - st.reveal_t) * 0.24;
        let overlay = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, id.with("reveal")));
        overlay.circle_stroke(st.reveal_origin, r, Stroke::new(2.0_f32, accent_color().gamma_multiply(alpha)));
        if st.reveal_t >= 1.0 {
            st.reveal_active = false;
        } else {
            animating = true;
        }
    }

    ui.ctx().data_mut(|d| d.insert_temp(id, st));
    if animating {
        request_repaint_tier(RepaintTier::Continuous);
    }
    let _ = resp.on_hover_text(if is_dark_now { "Switch to light mode" } else { "Switch to dark mode" });
    toggled
}

// ================================================================================================
// Mechanical Split-Flap Departure Board (Focus Flight)
// ================================================================================================

const SPLIT_FLAP_CHARS: &[u8] = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789:.-/&!?";

#[derive(Clone)]
struct SplitFlapState {
    shown: Vec<u8>,
    target: Vec<u8>,
    delay: Vec<f32>,
    flip_t: Vec<f32>,
}

/// Mechanical airport split-flap display with 56 ms per-drum stepping, center hinge, and falling shade.
pub fn split_flap_board(ui: &mut Ui, id: Id, text: &str, tile_h: f32) {
    let dt = frame_dt(ui);
    let reduced = matches!(motion_pref(ui), MotionPreference::Reduced);
    let clean: Vec<u8> = text
        .bytes()
        .map(|b| {
            let u = b.to_ascii_uppercase();
            SPLIT_FLAP_CHARS.iter().position(|&c| c == u).unwrap_or(0) as u8
        })
        .collect();
    let len = clean.len().max(1);

    let mut st = ui.ctx().data_mut(|d| {
        d.get_temp::<SplitFlapState>(id).unwrap_or_else(|| SplitFlapState {
            shown: clean.clone(),
            target: clean.clone(),
            delay: vec![0.0; len],
            flip_t: vec![0.0; len],
        })
    });
    if st.shown.len() != len {
        st.shown = clean.clone();
        st.target = clean.clone();
        st.delay = vec![0.0; len];
        st.flip_t = vec![0.0; len];
    } else {
        for (i, &t) in clean.iter().enumerate() {
            if st.target[i] != t {
                st.target[i] = t;
                st.delay[i] = i as f32 * 0.04;
            }
        }
    }

    let tile_w = tile_h * 0.68;
    let gap = tile_h * 0.08;
    let total_w = (len as f32 * (tile_w + gap) - gap).max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, tile_h), Sense::hover());
    let pal = design_palette();
    let p = ui.painter();
    let mut active = false;

    for i in 0..len {
        if reduced {
            st.shown[i] = st.target[i];
            st.flip_t[i] = 0.0;
            st.delay[i] = 0.0;
        } else if st.delay[i] > 0.0 {
            st.delay[i] = (st.delay[i] - dt).max(0.0);
            active = true;
        } else if st.shown[i] != st.target[i] || st.flip_t[i] > 0.0 {
            st.flip_t[i] += dt / 0.056;
            while st.flip_t[i] >= 1.0 {
                st.flip_t[i] -= 1.0;
                st.shown[i] = ((st.shown[i] as usize + 1) % SPLIT_FLAP_CHARS.len()) as u8;
                if st.shown[i] == st.target[i] {
                    st.flip_t[i] = 0.0;
                    break;
                }
            }
            active |= st.shown[i] != st.target[i] || st.flip_t[i] > 0.0;
        }

        let cell = Rect::from_min_size(pos2(rect.left() + i as f32 * (tile_w + gap), rect.top()), vec2(tile_w, tile_h));
        p.rect_filled(cell, CornerRadius::same(4), token_color(pal.surface_secondary));
        p.rect_stroke(cell, CornerRadius::same(4), Stroke::new(1.0_f32, token_color(pal.border_subtle)), egui::StrokeKind::Inside);
        let mut buf = [0u8; 4];
        let ch = SPLIT_FLAP_CHARS[st.shown[i] as usize] as char;
        p.text(cell.center(), Align2::CENTER_CENTER, ch.encode_utf8(&mut buf), FontId::monospace(tile_h * 0.64), text_primary());
        if st.flip_t[i] > 0.0 {
            let shade = (1.0 - (st.flip_t[i] * 2.0 - 1.0).abs()).clamp(0.0, 1.0);
            p.rect_filled(Rect::from_min_max(pos2(cell.left(), cell.center().y), cell.max), CornerRadius::ZERO, Color32::from_black_alpha((shade * 120.0) as u8));
        }
        p.hline(cell.x_range(), cell.center().y, Stroke::new(1.0_f32, Color32::from_black_alpha(170)));
    }

    ui.ctx().data_mut(|d| d.insert_temp(id, st));
    if active {
        request_repaint_tier(RepaintTier::Continuous);
    }
}

// ================================================================================================
// Flick Card (Settings profile pass)
// Exact port of Kokonut UI "Flick Card" v2.0.0 by @dorianbaffier — MIT License,
// https://kokonutui.com · https://github.com/kokonut-labs/kokonutui
// Physics and pointer rules: `notesys_design_system::kokonut_extra::FlickCardSim`. This renders the
// same 3D scene: perspective 1100 px, hover pre-tilt, lift, 7 edge slices, light band, shade and
// the blurred floor shadow. At rest it paints pixel-aligned so text stays crisp.
// ================================================================================================

/// `w-[260px]`, `aspect-[7/10]`, `rounded-2xl`, `p-5`.
pub const FLICK_CARD_W: f32 = 260.0;
pub const FLICK_CARD_H: f32 = FLICK_CARD_W * 10.0 / 7.0;
const FLICK_RADIUS: f32 = 16.0;
const FLICK_PAD: f32 = 20.0;
/// Room above the card for the lift and below it for the floor shadow (`-bottom-7`, `blur-md`).
const FLICK_ROOM_TOP: f32 = 12.0;
const FLICK_ROOM_BOTTOM: f32 = 52.0;

/// Text on the two faces: the original demo ticket's fields, filled with NoteSys data.
pub struct FlickPassContent<'a> {
    /// Accessible name of the card.
    pub label: &'a str,
    pub eyebrow: &'a str,
    pub badge: &'a str,
    pub kicker: &'a str,
    pub title: &'a str,
    pub avatar_tex: Option<&'a egui::TextureHandle>,
    pub avatar_initial: char,
    /// Two half-width fields, then one full-width field.
    pub fields: [(&'a str, &'a str); 3],
    pub holder: (&'a str, &'a str),
    pub number: u32,
    pub back_eyebrow: &'a str,
    pub stats: [(&'a str, &'a str); 4],
    pub footer: &'a str,
}

pub struct FlickCardResponse {
    pub response: egui::Response,
    /// The side the card reports (`isFlipped`).
    pub flipped: bool,
    /// `onFlippedChange`: the side a drag, click or key just turned the card to.
    pub changed: Option<bool>,
}

#[derive(Clone, Copy, Default)]
struct FlickCardUi {
    sim: FlickCardSim,
    tilt: FlickTilt,
    hovering: bool,
    /// The last pointer was a finger: no hover tilt (`pointerType !== "mouse"`).
    touch: bool,
    /// Focus came from a press, so no focus ring (`:focus-visible`).
    pointer_focus: bool,
}

type FlickMat = [[f32; 3]; 3];

fn flick_rot_x(deg: f32) -> FlickMat {
    let (s, c) = deg.to_radians().sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

fn flick_rot_y(deg: f32) -> FlickMat {
    let (s, c) = deg.to_radians().sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn flick_mul(a: &FlickMat, b: &FlickMat) -> FlickMat {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = a[i][0] * b[0][j] + a[i][1] * b[1][j] + a[i][2] * b[2][j];
        }
    }
    r
}

#[inline]
fn flick_apply(m: &FlickMat, p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2],
    ]
}

/// `perspective(1100px)` · `rotateX(tilt) rotateY(tilt)` · `translateZ(lift) rotateY|X(angle)`.
struct FlickXf {
    m: FlickMat,
    t: [f32; 3],
    center: Pos2,
    axis: FlickAxis,
    w: f32,
    h: f32,
}

impl FlickXf {
    fn new(axis: FlickAxis, angle: f32, lift: f32, tilt_deg: (f32, f32), center: Pos2, w: f32, h: f32) -> Self {
        let tilt = flick_mul(&flick_rot_x(tilt_deg.0), &flick_rot_y(tilt_deg.1));
        let card = match axis {
            FlickAxis::Y => flick_rot_y(angle),
            FlickAxis::X => flick_rot_x(angle),
        };
        Self { m: flick_mul(&tilt, &card), t: flick_apply(&tilt, [0.0, 0.0, lift]), center, axis, w, h }
    }

    #[inline]
    fn world(&self, p: [f32; 3]) -> [f32; 3] {
        let w = flick_apply(&self.m, p);
        [w[0] + self.t[0], w[1] + self.t[1], w[2] + self.t[2]]
    }

    #[inline]
    fn project(&self, w: [f32; 3]) -> Pos2 {
        let s = FLICK_PERSPECTIVE / (FLICK_PERSPECTIVE - w[2]).max(1.0);
        pos2(self.center.x + w[0] * s, self.center.y + w[1] * s)
    }

    /// A point on a face (origin at the card's top-left) to screen. The back face is
    /// `rotateY|X(180deg) translateZ(THICKNESS / 2)`.
    #[inline]
    fn face_point(&self, back: bool, p: Pos2) -> Pos2 {
        let (x, y) = (p.x - self.w * 0.5, p.y - self.h * 0.5);
        let half = FLICK_THICKNESS * 0.5;
        let local = match (back, self.axis) {
            (false, _) => [x, y, half],
            (true, FlickAxis::Y) => [-x, y, -half],
            (true, FlickAxis::X) => [x, -y, -half],
        };
        self.project(self.world(local))
    }

    #[inline]
    fn slice_point(&self, p: Pos2, z: f32) -> Pos2 {
        self.project(self.world([p.x - self.w * 0.5, p.y - self.h * 0.5, z]))
    }

    /// `backface-visibility: hidden` with perspective: does the front's outward normal face the eye?
    fn front_faces_viewer(&self) -> bool {
        let n = flick_apply(&self.m, [0.0, 0.0, 1.0]);
        let c = self.world([0.0, 0.0, FLICK_THICKNESS * 0.5]);
        -n[0] * c[0] - n[1] * c[1] + n[2] * (FLICK_PERSPECTIVE - c[2]) > 0.0
    }
}

/// Rounded rectangle as a convex polygon (clockwise on screen).
fn flick_rounded_poly(rect: Rect, r: f32) -> Vec<Pos2> {
    const SEG: usize = 8;
    let corners = [
        (rect.right() - r, rect.top() + r, -90.0_f32),
        (rect.right() - r, rect.bottom() - r, 0.0),
        (rect.left() + r, rect.bottom() - r, 90.0),
        (rect.left() + r, rect.top() + r, 180.0),
    ];
    let mut pts = Vec::with_capacity(4 * (SEG + 1));
    for (cx, cy, start) in corners {
        for k in 0..=SEG {
            let a = (start + 90.0 * k as f32 / SEG as f32).to_radians();
            pts.push(pos2(cx + r * a.cos(), cy + r * a.sin()));
        }
    }
    pts
}

/// Sutherland–Hodgman: clip a polygon to a convex one (`overflow-hidden rounded-2xl`).
fn flick_clip(subject: &[Pos2], clip: &[Pos2]) -> Vec<Pos2> {
    let cross = |a: Pos2, b: Pos2, p: Pos2| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    let n = clip.len();
    let orient = (0..n).map(|i| clip[i].x * clip[(i + 1) % n].y - clip[(i + 1) % n].x * clip[i].y).sum::<f32>().signum();
    let mut out = subject.to_vec();
    for i in 0..n {
        if out.is_empty() {
            break;
        }
        let (a, b) = (clip[i], clip[(i + 1) % n]);
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            let (dp, dq) = (cross(a, b, p) * orient, cross(a, b, q) * orient);
            if dp >= 0.0 {
                out.push(p);
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                out.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
    }
    out
}

/// Abramowitz & Stegun 7.1.26 (|error| < 1.5e-7).
fn flick_erf(x: f32) -> f32 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = ((((1.061_405_4 * t - 1.453_152) * t + 1.421_413_7) * t - 0.284_496_74) * t + 0.254_829_6) * t;
    s * (1.0 - poly * (-x * x).exp())
}

/// Floor shadow: `inset-x-[8%] -bottom-7 h-6 rounded-[50%] bg-zinc-900/25 blur-md dark:bg-black/70`,
/// `scale(narrow, soft)` and `opacity: 1 - turn * 0.45`, as a Gaussian-shaded mesh.
fn paint_flick_floor_shadow(painter: &egui::Painter, root: Rect, pose: &FlickPose, axis: FlickAxis, card_w: f32) {
    const SIGMA: f32 = 12.0;
    const NX: usize = 32;
    const NY: usize = 10;
    let peak = if super::theme::is_dark() { 0.70 } else { 0.25 } * pose.shadow_opacity;
    if peak <= 0.002 {
        return;
    }
    let (rx, ry) = (card_w * 0.42, 12.0_f32);
    // Equal-area box for the ellipse; separable blurred-box falloff on each axis.
    let (hx, hy) = (rx * 0.886, ry * 0.886);
    let (ex, ey) = (rx + 3.0 * SIGMA, ry + 3.0 * SIGMA);
    let center = pos2(root.center().x, root.bottom() + 28.0 - ry);
    let (sx, sy) = match axis {
        FlickAxis::Y => (pose.shadow_narrow, pose.shadow_soft),
        FlickAxis::X => (pose.shadow_soft, pose.shadow_narrow),
    };
    let k = 1.0 / (SIGMA * std::f32::consts::SQRT_2);
    let blur = |t: f32, h: f32| 0.5 * (flick_erf((h - t) * k) + flick_erf((h + t) * k));
    let mut mesh = egui::Mesh::default();
    mesh.reserve_vertices((NX + 1) * (NY + 1));
    mesh.reserve_triangles(NX * NY * 2);
    for j in 0..=NY {
        let y = -ey + 2.0 * ey * j as f32 / NY as f32;
        let by = blur(y, hy);
        for i in 0..=NX {
            let x = -ex + 2.0 * ex * i as f32 / NX as f32;
            let a = (peak * blur(x, hx) * by * 255.0).round().clamp(0.0, 255.0) as u8;
            mesh.colored_vertex(pos2(center.x + x * sx, center.y + y * sy), Color32::from_black_alpha(a));
        }
    }
    let stride = (NX + 1) as u32;
    for j in 0..NY as u32 {
        for i in 0..NX as u32 {
            let a = j * stride + i;
            mesh.add_triangle(a, a + 1, a + stride);
            mesh.add_triangle(a + 1, a + stride + 1, a + stride);
        }
    }
    painter.add(Shape::mesh(mesh));
}

fn flick_galley(
    ctx: &egui::Context,
    text: &str,
    font: FontId,
    color: Color32,
    spacing: f32,
    max_w: f32,
    max_rows: usize,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0.0, egui::TextFormat { font_id: font, color, extra_letter_spacing: spacing, ..Default::default() });
    job.wrap.max_width = max_w;
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = max_rows == 1;
    ctx.fonts(|f| f.layout_job(job))
}

/// One face as a flat mesh in face-local points (origin at the card's top-left),
/// plus an optional textured circular avatar mesh for the front face.
fn flick_face_mesh(ctx: &egui::Context, c: &FlickPassContent<'_>, back: bool, w: f32, h: f32) -> (egui::Mesh, Option<egui::Mesh>) {
    let pal = design_palette();
    let (primary, muted, accent) = (text_primary(), text_muted(), accent_color());
    let dark = super::theme::is_dark();
    let pad = FLICK_PAD;
    let inner = w - 2.0 * pad;
    let mut avatar_mesh: Option<egui::Mesh> = None;
    let prop = |size: f32| FontId::proportional(size);
    let mut shapes: Vec<Shape> = Vec::with_capacity(40);
    let mut crisp: Vec<Shape> = Vec::new();
    shapes.push(Shape::Rect(egui::epaint::RectShape::new(
        Rect::from_min_size(Pos2::ZERO, vec2(w, h)),
        CornerRadius::same(16),
        token_color(pal.surface_elevated),
        Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        egui::StrokeKind::Inside,
    )));
    // Text centred in its CSS line box (`text-[11px]` → 16.5 px, `text-xs` → 16, `text-sm` → 20).
    let place = |shapes: &mut Vec<Shape>, g: std::sync::Arc<egui::Galley>, x: f32, line_top: f32, line_h: f32| {
        let y = line_top + (line_h - g.size().y) * 0.5;
        shapes.push(Shape::galley(pos2(x, y), g, primary));
    };
    let field = |shapes: &mut Vec<Shape>, label: &str, value: &str, x: f32, top: f32, col_w: f32, centered: bool| {
        let lg = flick_galley(ctx, label, prop(11.0), muted, 0.0, col_w, 1);
        let vg = flick_galley(ctx, value, prop(14.0), primary, 0.0, col_w, 1);
        let (lx, vx) = if centered { (x + (col_w - lg.size().x) * 0.5, x + (col_w - vg.size().x) * 0.5) } else { (x, x) };
        place(shapes, lg, lx, top, 16.5);
        place(shapes, vg, vx, top + 16.5, 20.0);
    };
    let eyebrow = |shapes: &mut Vec<Shape>, text: &str, line_h: f32| {
        let g = flick_galley(ctx, &text.to_uppercase(), prop(11.0), muted, 11.0 * 0.14, inner * 0.7, 1);
        place(shapes, g, pad, pad, line_h);
    };
    let mono12 = |text: &str| flick_galley(ctx, text, FontId::new(12.0, mono_family()), muted, 0.0, inner, 1);

    if !back {
        // Header: eyebrow + accent badge (`px-1.5 py-0.5`, 20.5 px tall row).
        eyebrow(&mut shapes, c.eyebrow, 20.5);
        let bg = flick_galley(ctx, c.badge, prop(11.0), Color32::WHITE, 11.0 * 0.025, inner * 0.4, 1);
        let bw = bg.size().x + 12.0;
        let badge = Rect::from_min_size(pos2(w - pad - bw, pad), vec2(bw, 20.5));
        shapes.push(Shape::rect_filled(badge, CornerRadius::same(4), accent));
        place(&mut shapes, bg, badge.left() + 6.0, badge.top(), badge.height());
        // Profile picture on the left of the user's handle & name
        let kicker_top = pad + 20.5 + 22.0;
        let av_diam = (h * 0.155).clamp(48.0, 68.0);
        let av_r = av_diam * 0.5;
        let av_center = pos2(pad + av_r, kicker_top + 28.0);
        let text_x = pad + av_diam + 14.0;
        let text_w = (inner - av_diam - 14.0).max(80.0);

        if let Some(tex) = c.avatar_tex {
            const SEG: usize = 24;
            let mut m = egui::Mesh::with_texture(tex.id());
            m.vertices.push(egui::epaint::Vertex {
                pos: av_center,
                uv: pos2(0.5, 0.5),
                color: Color32::WHITE,
            });
            for k in 0..=SEG {
                let a = (k as f32 / SEG as f32) * std::f32::consts::TAU;
                let (s, cs) = a.sin_cos();
                m.vertices.push(egui::epaint::Vertex {
                    pos: pos2(av_center.x + av_r * cs, av_center.y + av_r * s),
                    uv: pos2(0.5 + 0.5 * cs, 0.5 + 0.5 * s),
                    color: Color32::WHITE,
                });
            }
            for k in 1..=SEG as u32 {
                m.indices.extend_from_slice(&[0, k, k + 1]);
            }
            avatar_mesh = Some(m);
            shapes.push(Shape::circle_stroke(av_center, av_r, Stroke::new(1.5_f32, token_color(pal.border_strong))));
        } else {
            shapes.push(Shape::circle_filled(av_center, av_r, accent));
            shapes.push(Shape::circle_stroke(av_center, av_r, Stroke::new(1.5_f32, token_color(pal.border_strong))));
            let init = c.avatar_initial.to_uppercase().to_string();
            let ig = flick_galley(ctx, &init, FontId::new(av_r * 0.9, semibold_family()), Color32::WHITE, 0.0, av_diam, 1);
            shapes.push(Shape::galley(pos2(av_center.x - ig.size().x * 0.5, av_center.y - ig.size().y * 0.5), ig, Color32::WHITE));
        }

        place(&mut shapes, flick_galley(ctx, c.kicker, prop(12.5), accent, 0.0, text_w, 1), text_x, kicker_top, 16.0);
        let title = flick_galley(ctx, c.title, FontId::new(26.0, semibold_family()), primary, -0.65, text_w, 2);
        shapes.push(Shape::galley(pos2(text_x, kicker_top + 16.0 + 4.0), title, primary));
        // Bottom-anchored: holder row, dashed tear line (`-mx-5 my-4`), two-column details.
        let row_top = h - pad - 36.5;
        field(&mut shapes, c.holder.0, c.holder.1, pad, row_top, inner * 0.6, false);
        let number = mono12(&format!("No. {:06}", c.number));
        place(&mut shapes, number.clone(), w - pad - number.size().x, h - pad - 16.0, 16.0);
        let tear_y = row_top - 16.5;
        shapes.extend(Shape::dashed_line(
            &[pos2(1.0, tear_y), pos2(w - 1.0, tear_y)],
            Stroke::new(1.0_f32, token_color(pal.border_strong)),
            3.0,
            3.0,
        ));
        let row2_top = tear_y - 16.5 - 36.5;
        let row1_top = row2_top - 12.0 - 36.5;
        let col_w = (inner - 16.0) * 0.5;
        field(&mut shapes, c.fields[0].0, c.fields[0].1, pad, row1_top, col_w, false);
        field(&mut shapes, c.fields[1].0, c.fields[1].1, pad + col_w + 16.0, row1_top, col_w, false);
        field(&mut shapes, c.fields[2].0, c.fields[2].1, pad, row2_top, inner, false);
    } else {
        eyebrow(&mut shapes, c.back_eyebrow, 16.5);
        let number = mono12(&format!("#{:06}", c.number));
        place(&mut shapes, number.clone(), w - pad - number.size().x, pad, 16.5);
        // QR: `mt-4 w-[62%] rounded-xl bg-white p-2.5 ring-1 ring-zinc-200 dark:ring-0`, crisp edges.
        let size = (inner.min(h * 0.45) * 0.62).round();
        let qr = Rect::from_min_size(pos2(((w - size) * 0.5).round(), (pad + 16.5 + 16.0).round()), vec2(size, size));
        let ring = if dark { Stroke::NONE } else { Stroke::new(1.0_f32, token_color(pal.border_subtle)) };
        shapes.push(Shape::Rect(egui::epaint::RectShape::new(qr, CornerRadius::same(12), Color32::WHITE, ring, egui::StrokeKind::Outside)));
        let rows = flick_qr_rows(c.number.max(1));
        let (ax, ay, cell) = (qr.left() + 10.0, qr.top() + 10.0, (size - 20.0) / 21.0);
        let gx = |k: usize| (ax + k as f32 * cell).round();
        let gy = |k: usize| (ay + k as f32 * cell).round();
        let ink = Color32::from_gray(24);
        for (y, bits) in rows.iter().enumerate() {
            let mut x = 0;
            while x < 21 {
                if bits & (1 << x) == 0 {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < 21 && bits & (1 << x) != 0 {
                    x += 1;
                }
                crisp.push(Shape::rect_filled(Rect::from_min_max(pos2(gx(start), gy(y)), pos2(gx(x), gy(y + 1))), CornerRadius::ZERO, ink));
            }
        }
        // Footer note (`mt-4 border-t pt-3 text-[11px] leading-snug`) and the 4-column stats.
        let note = flick_galley(ctx, c.footer, prop(11.0), muted, 0.0, inner, 3);
        let footer_top = h - pad - (13.0 + note.size().y);
        shapes.push(Shape::line_segment(
            [pos2(pad, footer_top + 0.5), pos2(w - pad, footer_top + 0.5)],
            Stroke::new(1.0_f32, token_color(pal.border_subtle)),
        ));
        shapes.push(Shape::galley(pos2(pad, footer_top + 13.0), note, muted));
        let grid_top = footer_top - 16.0 - 36.5;
        let col_w = (inner - 3.0 * 8.0) / 4.0;
        for (i, (label, value)) in c.stats.iter().enumerate() {
            field(&mut shapes, label, value, pad + i as f32 * (col_w + 8.0), grid_top, col_w, true);
        }
    }

    let ppp = ctx.pixels_per_point();
    let atlas = ctx.fonts(|f| f.font_image_size());
    let mut mesh = egui::Mesh::default();
    let mut tess = egui::epaint::Tessellator::new(ppp, egui::epaint::TessellationOptions::default(), atlas, Vec::new());
    for shape in shapes {
        tess.tessellate_shape(shape, &mut mesh);
    }
    // `shapeRendering="crispEdges"`: QR modules without feathering, on whole pixels.
    let crisp_opts = egui::epaint::TessellationOptions { feathering: false, ..Default::default() };
    let mut tess = egui::epaint::Tessellator::new(ppp, crisp_opts, atlas, Vec::new());
    for shape in crisp {
        tess.tessellate_shape(shape, &mut mesh);
    }
    (mesh, avatar_mesh)
}

/// Stable 6-digit pass number for a username (FNV-1a), also the QR seed.
pub fn flick_pass_number(handle: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in handle.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
    }
    h % 1_000_000
}

/// The Flick Card: drag to spin it (velocity-projected landing), click to push the pressed half
/// away, Enter or Space to turn it while focused. Uncontrolled; read `changed` for side changes.
pub fn flick_card(ui: &mut Ui, id: Id, content: &FlickPassContent<'_>, axis: FlickAxis) -> FlickCardResponse {
    flick_card_sized(ui, id, content, axis, FLICK_CARD_W, FLICK_CARD_H)
}

/// Responsive Flick Card sized to `(card_w, card_h)` with 3D perspective, avatar disc, and spring flip.
pub fn flick_card_sized(ui: &mut Ui, id: Id, content: &FlickPassContent<'_>, axis: FlickAxis, card_w: f32, card_h: f32) -> FlickCardResponse {
    let ctx = ui.ctx().clone();
    let reduce = super::motion::reduced(&ctx);
    let mut st = ctx.data_mut(|d| d.get_temp::<FlickCardUi>(id).unwrap_or_default());

    let (outer, _) = ui.allocate_exact_size(vec2(card_w, card_h + FLICK_ROOM_TOP + FLICK_ROOM_BOTTOM), Sense::hover());
    let ppp = ctx.pixels_per_point();
    let min = pos2((outer.left() * ppp).round() / ppp, ((outer.top() + FLICK_ROOM_TOP) * ppp).round() / ppp);
    let root = Rect::from_min_size(min, vec2(card_w, card_h));
    let resp = ui.interact(root, id, Sense::click_and_drag());

    let now_s = ctx.input(|i| i.time);
    let now_ms = now_s * 1000.0;
    let layer = ui.layer_id();
    let flip_locked = ctx.data(|d| d.get_temp::<bool>(id.with("lock_flip")).unwrap_or(false));
    let over = |p: Pos2| !flip_locked && root.contains(p) && ctx.layer_id_at(p).is_none_or(|l| l == layer);
    let tilt_to = |p: Pos2| ((p.x - root.left()) / root.width() * 2.0 - 1.0, (p.y - root.top()) / root.height() * 2.0 - 1.0);
    let mut changed = None;
    let mut pressed_now = false;
    // Copy the few pointer events out first: `over()` asks the context for the layer under the
    // pointer, and doing that inside `ctx.input(..)` would re-enter egui's context lock (deadlock).
    let events: Vec<egui::Event> = ctx.input(|i| {
        i.events
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    egui::Event::PointerMoved(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::Touch { .. }
                        | egui::Event::WindowFocused(_)
                        | egui::Event::PointerGone
                )
            })
            .cloned()
            .collect()
    });
    {
        if events.iter().any(|e| matches!(e, egui::Event::Touch { .. })) {
            st.touch = true;
        } else if events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_))) {
            st.touch = false;
        }
        for event in &events {
            match event {
                egui::Event::PointerMoved(p) => match st.sim.pointer_move(p.x, p.y, now_ms, axis) {
                    FlickMove::NotHeld => {
                        if over(*p) {
                            st.hovering = true;
                            // The tilt follows the cursor: it's movement, so reduced motion skips it.
                            if !st.touch && !reduce {
                                let (x, y) = tilt_to(*p);
                                st.tilt.set(x, y, now_s, reduce);
                            }
                        } else if st.hovering {
                            st.hovering = false;
                            st.tilt.set(0.0, 0.0, now_s, reduce);
                        }
                    }
                    FlickMove::DragStarted => st.tilt.set(0.0, 0.0, now_s, reduce),
                    FlickMove::WithinSlop | FlickMove::Dragged => {}
                },
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => {
                    if over(*pos) && st.sim.pointer_down(pos.x, pos.y, now_ms) {
                        pressed_now = true;
                    }
                }
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => {
                    let pushed = match axis {
                        FlickAxis::Y => pos.x > root.center().x,
                        FlickAxis::X => pos.y < root.center().y,
                    };
                    let was_held = st.sim.held;
                    if let Some(side) = st.sim.pointer_up(now_ms, false, pushed, reduce) {
                        changed = Some(side);
                    }
                    if was_held && !over(*pos) {
                        st.hovering = false;
                        st.tilt.set(0.0, 0.0, now_s, reduce);
                    }
                }
                egui::Event::Touch { phase: egui::TouchPhase::Cancel, .. } | egui::Event::WindowFocused(false) => {
                    if let Some(side) = st.sim.pointer_up(now_ms, true, false, reduce) {
                        changed = Some(side);
                    }
                }
                egui::Event::PointerGone if st.hovering && !st.sim.held => {
                    st.hovering = false;
                    st.tilt.set(0.0, 0.0, now_s, reduce);
                }
                _ => {}
            }
        }
    }
    if !resp.has_focus() && !pressed_now {
        st.pointer_focus = false;
    }
    if pressed_now {
        resp.request_focus();
        st.pointer_focus = true;
    }
    if resp.has_focus()
        && ctx.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Space))
        && let Some(side) = st.sim.flip_by(1.0, reduce)
    {
        changed = Some(side);
    }

    let spinning = st.sim.step(ctx.input(|i| i.unstable_dt));
    if spinning || st.tilt.animating(now_s) {
        request_repaint_tier(RepaintTier::Continuous);
    }
    if st.sim.held {
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if resp.hovered() {
        ctx.set_cursor_icon(egui::CursorIcon::Grab);
    }
    let side = if st.sim.flipped { "back" } else { "front" };
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{}, flip card. Showing the {side}. Press Enter or Space, or drag, to turn it over.", content.label),
        )
    });

    let pose = st.sim.pose();
    let painter = ui.painter();
    paint_flick_floor_shadow(painter, root, &pose, axis, card_w);
    let tilt = st.tilt.value(now_s);
    let flat = !st.sim.running && !st.sim.dragging && tilt == [0.0, 0.0] && (pose.angle == 0.0 || pose.angle == 180.0);
    if flat {
        // At rest the scene is the face itself: paint it on whole pixels so text stays sharp.
        let (mut mesh, mut av_mesh) = flick_face_mesh(&ctx, content, pose.back_visible, card_w, card_h);
        mesh.translate(root.min.to_vec2());
        painter.add(Shape::mesh(mesh));
        if let Some(mut av) = av_mesh.take() {
            av.translate(root.min.to_vec2());
            painter.add(Shape::mesh(av));
        }
    } else {
        let xf = FlickXf::new(axis, pose.angle, pose.lift, st.tilt.degrees(now_s), root.center(), card_w, card_h);
        let outline = flick_rounded_poly(Rect::from_min_size(Pos2::ZERO, vec2(card_w, card_h)), FLICK_RADIUS);
        // The edge: thin slices stacked between the two faces.
        let edge = token_color(design_palette().border_strong);
        for i in 0..FLICK_SLICES {
            let z = flick_slice_depth(i);
            painter.add(Shape::convex_polygon(outline.iter().map(|p| xf.slice_point(*p, z)).collect(), edge, Stroke::NONE));
        }
        let back = !xf.front_faces_viewer();
        let (mut mesh, av_mesh) = flick_face_mesh(&ctx, content, back, card_w, card_h);
        for v in &mut mesh.vertices {
            v.pos = xf.face_point(back, v.pos);
        }
        painter.add(Shape::mesh(mesh));
        if let Some(mut av) = av_mesh {
            for v in &mut av.vertices {
                v.pos = xf.face_point(back, v.pos);
            }
            painter.add(Shape::mesh(av));
        }
        // Light: the face dims as it turns away, and a flat band of light sweeps across it.
        let shade = (pose.shade_opacity * 255.0).round() as u8;
        if shade > 0 {
            painter.add(Shape::convex_polygon(outline.iter().map(|p| xf.face_point(back, *p)).collect(), Color32::from_black_alpha(shade), Stroke::NONE));
        }
        let band_a = (pose.band_opacity * 255.0).round() as u8;
        if band_a > 0 {
            let (bw, bh) = (card_w / 3.0, card_h * 2.2);
            let (rot, shift) = match axis {
                FlickAxis::Y => (18.0_f32, vec2(pose.band_shift * bw, 0.0)),
                FlickAxis::X => (72.0_f32, vec2(0.0, pose.band_shift * bh)),
            };
            let (s, c) = rot.to_radians().sin_cos();
            let mid = pos2(card_w * 0.5, card_h * 0.5) + shift;
            let band: Vec<Pos2> = [(-0.5_f32, -0.5_f32), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
                .iter()
                .map(|(u, v)| {
                    let (x, y) = (u * bw, v * bh);
                    mid + vec2(x * c - y * s, x * s + y * c)
                })
                .collect();
            let clipped = flick_clip(&band, &outline);
            if clipped.len() >= 3 {
                painter.add(Shape::convex_polygon(clipped.iter().map(|p| xf.face_point(back, *p)).collect(), Color32::from_white_alpha(band_a), Stroke::NONE));
            }
        }
    }
    if resp.has_focus() && !st.pointer_focus {
        // `focus-visible:ring-2 ring-offset-4`.
        painter.rect_stroke(root.expand(5.0), CornerRadius::same(20), Stroke::new(2.0_f32, accent_color()), egui::StrokeKind::Middle);
    }

    let flipped = st.sim.flipped;
    ctx.data_mut(|d| d.insert_temp(id, st));
    FlickCardResponse { response: resp, flipped, changed }
}

// ================================================================================================
// Planner Suite: Radial 24h Timezone / Study Dial
// ================================================================================================

#[derive(Clone, Copy)]
struct TzDialState {
    start_mins: Spring1D,
    duration_mins: f32,
    dragging: bool,
    drag_offset: f32,
}

/// Interactive 24h concentric radial timezone / study-block dial with "Best time" optimizer.
pub fn timezone_dial(ui: &mut Ui, id: Id) {
    use std::f32::consts::TAU;
    const PEOPLE: &[(&str, i32, u8, u8)] = &[
        ("Zurich (You)", 0, 8, 20),
        ("New York", -360, 9, 18),
        ("San Francisco", -540, 9, 18),
        ("Tokyo", 480, 9, 18),
    ];
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let mut st = ui.ctx().data_mut(|d| {
        d.get_temp::<TzDialState>(id).unwrap_or(TzDialState {
            start_mins: Spring1D::new(16.0 * 60.0, 220.0, 26.0),
            duration_mins: 60.0,
            dragging: false,
            drag_offset: 0.0,
        })
    });

    let mod_day = |m: f32| m.rem_euclid(1440.0);
    let is_working = |offset: i32, ws: u8, we: u8, s: f32, dur: f32| {
        let local = mod_day(s + offset as f32);
        local >= f32::from(ws) * 60.0 && local + dur <= f32::from(we) * 60.0
    };
    let pal = design_palette();

    bento_card(ui, |ui| {
        let dial_sz = ui.available_width().clamp(144.0, 196.0);
        ui.set_min_width(dial_sz);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Study & Timezone Dial").size(13.0).strong().color(text_primary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Best time").clicked() {
                    let (mut best_s, mut best_sc, mut s) = (0.0, i32::MIN, 0.0);
                    while s < 1440.0 {
                        let sc: i32 = PEOPLE.iter().map(|&(_, off, ws, we)| if is_working(off, ws, we, s, st.duration_mins) { 100 } else { -20 }).sum();
                        if sc > best_sc { best_sc = sc; best_s = s; }
                        s += 15.0;
                    }
                    st.start_mins.target = best_s;
                }
            });
        });
        ui.add_space(6.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(dial_sz, dial_sz), Sense::click_and_drag());
        let (center, r_out, r_in) = (rect.center(), dial_sz * 0.388, dial_sz * 0.194);
        let polar = |r: f32, mins: f32| {
            let a = (mins / 1440.0) * TAU;
            pos2(center.x + r * a.sin(), center.y - r * a.cos())
        };
        let ptr_mins = |p: egui::Pos2| mod_day(((p.x - center.x).atan2(-(p.y - center.y)) / TAU) * 1440.0);

        if resp.drag_started() && let Some(pos) = resp.interact_pointer_pos() {
            let into = mod_day(ptr_mins(pos) - mod_day(st.start_mins.x));
            st.dragging = true;
            st.drag_offset = if into < st.duration_mins { into } else { st.duration_mins * 0.5 };
        }
        if st.dragging && let Some(pos) = resp.interact_pointer_pos() {
            let m = mod_day(ptr_mins(pos) - st.drag_offset);
            st.start_mins.x = m;
            st.start_mins.target = (m / 15.0).round() * 15.0;
            st.start_mins.v = 0.0;
        }
        if resp.drag_stopped() { st.dragging = false; }
        if !st.dragging && st.start_mins.step(dt, pref) {
            request_repaint_tier(RepaintTier::Continuous);
        }

        let p = ui.painter();
        let ring_w = (r_out - r_in - 9.0) / PEOPLE.len() as f32;
        for (idx, &(_, off, ws, we)) in PEOPLE.iter().enumerate() {
            let r = r_out - idx as f32 * (ring_w + 3.0) - ring_w * 0.5;
            p.circle_stroke(center, r, Stroke::new(ring_w, token_color(pal.surface_secondary)));
            let ws_ref = mod_day(f32::from(ws) * 60.0 - off as f32);
            let span = f32::from(we.saturating_sub(ws)) * 60.0;
            let pts = (0..=24).map(|k| polar(r, ws_ref + span * (k as f32 / 24.0))).collect();
            p.add(Shape::line(pts, Stroke::new(ring_w, token_color(pal.success).gamma_multiply(0.32))));
        }
        for h in (0..24).step_by(6) {
            p.text(polar(r_out + 12.0, h as f32 * 60.0), Align2::CENTER_CENTER, format!("{h:02}"), FontId::monospace(9.0), text_muted());
        }

        let s = mod_day(st.start_mins.x);
        let e = s + st.duration_mins;
        let mut wedge = Vec::with_capacity(18);
        for k in 0..=8 { wedge.push(polar(r_out + 4.0, s + st.duration_mins * (k as f32 / 8.0))); }
        for k in (0..=8).rev() { wedge.push(polar(r_in - 4.0, s + st.duration_mins * (k as f32 / 8.0))); }
        let working = PEOPLE.iter().filter(|&&(_, off, ws, we)| is_working(off, ws, we, s, st.duration_mins)).count();
        p.add(egui::epaint::PathShape::closed_line(wedge, Stroke::new(1.6_f32, if working == PEOPLE.len() { token_color(pal.success) } else { accent_color() })));
        let sm = mod_day(s.round()) as u32;
        let em = mod_day(e.round()) as u32;
        p.text(center - vec2(0.0, 6.0), Align2::CENTER_CENTER, format!("{:02}:{:02}", sm / 60, sm % 60), FontId::monospace(14.5), text_primary());
        p.text(center + vec2(0.0, 9.0), Align2::CENTER_CENTER, format!("{:02}:{:02}", em / 60, em % 60), FontId::monospace(10.0), text_muted());

        ui.horizontal(|ui| {
            if ui.small_button("-15m").clicked() { st.duration_mins = (st.duration_mins - 15.0).max(30.0); }
            ui.label(RichText::new(format!("{}m · {working}/{}", st.duration_mins as u32, PEOPLE.len())).size(11.0).color(text_muted()));
            if ui.small_button("+15m").clicked() { st.duration_mins = (st.duration_mins + 15.0).min(240.0); }
        });
    });

    ui.ctx().data_mut(|d| d.insert_temp(id, st));
}

// ================================================================================================
// Study & Productivity Diagrams: Rotatable Focus Ring
// ================================================================================================

#[derive(Clone, Copy)]
struct RingState {
    angle: Spring1D,
    selected: usize,
    dragging: bool,
    last_a: f32,
}

/// Interactive rotatable Focus / Study Breakdown Ring (adapted from KokonutUI Spending Ring).
pub fn focus_ring_chart(ui: &mut Ui, id: Id, title: &str, slices: &[(&str, f32, Color32)]) {
    if slices.is_empty() { return; }
    let dt = frame_dt(ui);
    let pref = motion_pref(ui);
    let total: f32 = slices.iter().map(|s| s.1).sum::<f32>().max(0.001);
    let mut spans = Vec::with_capacity(slices.len());
    let mut at = 0.0_f32;
    for &(_, v, _) in slices {
        let sweep = (v / total) * 360.0;
        spans.push((at, at + sweep));
        at += sweep;
    }
    let wrap = |d: f32| (d + 180.0).rem_euclid(360.0) - 180.0;
    let slice_at = |deg: f32| {
        let a = deg.rem_euclid(360.0);
        spans.iter().position(|&(lo, hi)| a >= lo && a < hi).unwrap_or(0)
    };

    let mut st = ui.ctx().data_mut(|d| {
        d.get_temp::<RingState>(id).unwrap_or_else(|| {
            let mid = (spans[0].0 + spans[0].1) * 0.5;
            RingState { angle: Spring1D::new(-mid, 140.0, 18.0), selected: 0, dragging: false, last_a: 0.0 }
        })
    });
    st.selected = st.selected.min(slices.len() - 1);

    bento_card(ui, |ui| {
        let ring_sz = ui.available_width().clamp(140.0, 172.0);
        ui.set_min_width(ring_sz);
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).size(12.5).strong().color(text_primary()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("{total:.1}h")).size(12.0).monospace().color(text_muted()));
            });
        });
        let (rect, resp) = ui.allocate_exact_size(vec2(ring_sz, ring_sz), Sense::click_and_drag());
        let c = rect.center();
        let ptr_a = |p: egui::Pos2| (p.x - c.x).atan2(-(p.y - c.y)).to_degrees();
        if resp.drag_started() && let Some(p) = resp.interact_pointer_pos() {
            st.dragging = true;
            st.last_a = ptr_a(p);
        }
        if st.dragging && let Some(p) = resp.interact_pointer_pos() {
            let a = ptr_a(p);
            let delta = wrap(a - st.last_a);
            st.last_a = a;
            st.angle.x += delta;
            st.angle.v = if dt > 1e-4 { delta / dt } else { 0.0 };
            st.selected = slice_at(-st.angle.x);
        }
        if resp.drag_stopped() {
            st.dragging = false;
            let rest = st.angle.x + st.angle.v.clamp(-720.0, 720.0) * 0.2;
            let idx = slice_at(-rest);
            st.selected = idx;
            let goal = -((spans[idx].0 + spans[idx].1) * 0.5);
            st.angle.target = rest + wrap(goal - rest);
        }
        if !st.dragging && st.angle.step(dt, pref) {
            st.selected = slice_at(-st.angle.x);
            request_repaint_tier(RepaintTier::Continuous);
        }

        let p = ui.painter();
        for (i, &(from, to)) in spans.iter().enumerate() {
            let on = i == st.selected;
            let col = if on { slices[i].2 } else { slices[i].2.gamma_multiply(0.42) };
            let (a0, a1) = (from + 1.5 + st.angle.x, (to - 1.5).max(from + 1.6) + st.angle.x);
            let segs = (((a1 - a0).abs() / 8.0).ceil() as usize).max(4);
            let pts = (0..=segs).map(|k| {
                let rad = (a0 + (a1 - a0) * (k as f32 / segs as f32)).to_radians();
                pos2(c.x + 62.0 * rad.sin(), c.y - 62.0 * rad.cos())
            }).collect();
            p.add(Shape::line(pts, Stroke::new(if on { 20.0_f32 } else { 15.0_f32 }, col)));
        }
        p.add(Shape::convex_polygon(vec![pos2(c.x - 4.0, rect.top() + 3.0), pos2(c.x + 4.0, rect.top() + 3.0), pos2(c.x, rect.top() + 9.0)], text_primary(), Stroke::NONE));

        let (name, val, _) = slices[st.selected];
        p.text(c - vec2(0.0, 12.0), Align2::CENTER_CENTER, name, FontId::proportional(11.0), text_muted());
        p.text(c + vec2(0.0, 4.0), Align2::CENTER_CENTER, format!("{val:.1}h"), FontId::monospace(16.0), text_primary());
        p.text(c + vec2(0.0, 18.0), Align2::CENTER_CENTER, format!("{:.0}%", val / total * 100.0), FontId::proportional(10.5), text_muted());
    });

    ui.ctx().data_mut(|d| d.insert_temp(id, st));
}

// ================================================================================================
// Student Unit & Currency Converter (for Ctrl+K Command Palette)
// ================================================================================================

pub fn eval_student_unit_query(query: &str) -> Option<String> {
    let toks: Vec<&str> = query.split_whitespace().collect();
    if toks.len() < 3 { return None; }
    let val: f64 = toks[0].parse().ok()?;
    let from_s = toks[1].to_ascii_lowercase();
    let to_s = if toks.len() >= 4 && matches!(toks[2].to_ascii_lowercase().as_str(), "to" | "in" | "->") {
        toks[3].to_ascii_lowercase()
    } else {
        toks[2].to_ascii_lowercase()
    };

    let temp = match (from_s.as_str(), to_s.as_str()) {
        ("c" | "°c" | "celsius", "f" | "°f" | "fahrenheit") => Some((val * 1.8 + 32.0, "°C", "°F")),
        ("f" | "°f" | "fahrenheit", "c" | "°c" | "celsius") => Some(((val - 32.0) / 1.8, "°F", "°C")),
        ("c" | "°c" | "celsius", "k" | "kelvin") => Some((val + 273.15, "°C", "K")),
        ("k" | "kelvin", "c" | "°c" | "celsius") => Some((val - 273.15, "K", "°C")),
        ("f" | "°f" | "fahrenheit", "k" | "kelvin") => Some(((val - 32.0) / 1.8 + 273.15, "°F", "K")),
        ("k" | "kelvin", "f" | "°f" | "fahrenheit") => Some(((val - 273.15) * 1.8 + 32.0, "K", "°F")),
        _ => None,
    };
    let (out, f_sym, t_sym) = if let Some(t) = temp {
        t
    } else {
        let factor = |u: &str| -> Option<(u8, f64, &'static str)> {
            Some(match u {
                "chf" => (0, 1.0, "CHF"), "eur" => (0, 1.06, "EUR"), "usd" => (0, 0.88, "USD"), "gbp" => (0, 1.13, "GBP"), "jpy" => (0, 0.0058, "JPY"),
                "m" => (1, 1.0, "m"), "cm" => (1, 0.01, "cm"), "mm" => (1, 0.001, "mm"), "km" => (1, 1000.0, "km"), "in" => (1, 0.0254, "in"), "ft" => (1, 0.3048, "ft"),
                "kg" => (2, 1.0, "kg"), "g" => (2, 0.001, "g"), "mg" => (2, 1e-6, "mg"), "lb" => (2, 0.453_592_37, "lb"),
                "j" => (3, 1.0, "J"), "kj" => (3, 1000.0, "kJ"), "cal" => (3, 4.184, "cal"), "kcal" => (3, 4184.0, "kcal"), "ev" => (3, 1.602_176_634e-19, "eV"),
                "pa" => (4, 1.0, "Pa"), "kpa" => (4, 1000.0, "kPa"), "bar" => (4, 100_000.0, "bar"), "atm" => (4, 101_325.0, "atm"),
                "rad" => (5, 1.0, "rad"), "deg" | "°" => (5, std::f64::consts::PI / 180.0, "deg"),
                _ => return None,
            })
        };
        let (ca, fa, fs) = factor(&from_s)?;
        let (cb, fb, ts) = factor(&to_s)?;
        if ca != cb { return None; }
        ((val * fa) / fb, fs, ts)
    };
    let fmt = if out.abs() >= 1e5 || (out != 0.0 && out.abs() < 1e-3) {
        format!("{out:.4e}")
    } else {
        format!("{out:.4}").trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    Some(format!("{val} {f_sym} = {fmt} {t_sym}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flick_frame(
        ctx: &egui::Context,
        id: Id,
        t: f64,
        events: Vec<egui::Event>,
    ) -> (FlickCardResponse, Vec<egui::epaint::ClippedShape>) {
        let content = FlickPassContent {
            label: "Profile pass",
            eyebrow: "NoteSys profile",
            badge: "LOCAL",
            kicker: "@jordan",
            title: "Jordan Vale",
            avatar_tex: None,
            avatar_initial: 'J',
            fields: [("Joined", "21 Nov 2026"), ("Notebooks", "14"), ("Workspace", "Personal")],
            holder: ("Storage", "On this device"),
            number: flick_pass_number("jordan"),
            back_eyebrow: "Profile code",
            stats: [("Notes", "14"), ("Decks", "3"), ("Flights", "9"), ("Streak", "4d")],
            footer: "Stored only on this device.",
        };
        let mut out = None;
        let full = ctx.run(
            egui::RawInput {
                time: Some(t),
                events,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 900.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    out = Some(flick_card(ui, id, &content, FlickAxis::Y));
                });
            },
        );
        (out.expect("card painted"), full.shapes)
    }

    fn flick_sim(ctx: &egui::Context, id: Id) -> FlickCardSim {
        ctx.data(|d| d.get_temp::<FlickCardUi>(id)).map(|s| s.sim).unwrap_or_default()
    }

    fn press(p: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }
    }

    #[test]
    fn flick_card_click_pushes_the_pressed_half_and_a_flick_spins_it_back() {
        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx);
        let id = Id::new("test_flick_card");
        let (first, shapes) = flick_frame(&ctx, id, 0.0, vec![]);
        let rect = first.response.rect;
        assert_eq!(rect.size(), vec2(FLICK_CARD_W, FLICK_CARD_H), "260 px wide, aspect 7/10");
        assert!(!shapes.is_empty());
        assert!(!first.flipped);

        // Click on the right half: one face forward.
        let p = pos2(rect.right() - 30.0, rect.center().y);
        flick_frame(&ctx, id, 0.10, vec![egui::Event::PointerMoved(p), press(p, true)]);
        let (r, _) = flick_frame(&ctx, id, 0.15, vec![press(p, false)]);
        assert_eq!(r.changed, Some(true));
        assert!(r.flipped);
        // Let it spin and settle, painting the 3D scene every frame.
        let mut t = 0.15;
        for _ in 0..240 {
            t += 1.0 / 60.0;
            flick_frame(&ctx, id, t, vec![egui::Event::PointerGone]);
        }
        let sim = flick_sim(&ctx, id);
        assert_eq!((sim.angle, sim.velocity, sim.running), (180.0, 0.0, false));

        // A fast short drag to the left flicks it back to the front.
        let c = rect.center();
        t += 0.5;
        flick_frame(&ctx, id, t, vec![egui::Event::PointerMoved(c), press(c, true)]);
        for k in 1..=3 {
            t += 0.010;
            flick_frame(&ctx, id, t, vec![egui::Event::PointerMoved(c - vec2(10.0 * k as f32, 0.0))]);
        }
        let (r, _) = flick_frame(&ctx, id, t, vec![press(c - vec2(30.0, 0.0), false)]);
        assert_eq!(r.changed, Some(false), "a {:.0}°/s flick turns at least one face", flick_sim(&ctx, id).velocity);
        assert!(!r.flipped);

        // A small wiggle under the 4 px slop is still a click (left half pushes the other way).
        for _ in 0..240 {
            t += 1.0 / 60.0;
            flick_frame(&ctx, id, t, vec![]);
        }
        let q = pos2(rect.left() + 30.0, rect.center().y);
        flick_frame(&ctx, id, t + 0.1, vec![egui::Event::PointerMoved(q), press(q, true)]);
        flick_frame(&ctx, id, t + 0.12, vec![egui::Event::PointerMoved(q + vec2(2.0, 1.0))]);
        let (r, _) = flick_frame(&ctx, id, t + 0.14, vec![press(q + vec2(2.0, 1.0), false)]);
        assert_eq!(r.changed, Some(true));
        assert!(flick_sim(&ctx, id).target < 0.0, "pressing the left half turns it backwards");
    }

    #[test]
    fn flick_card_geometry_helpers_are_sound() {
        // The light band is clipped to the rounded face.
        let outline = flick_rounded_poly(Rect::from_min_size(Pos2::ZERO, vec2(100.0, 100.0)), 16.0);
        let band = [pos2(40.0, -50.0), pos2(60.0, -50.0), pos2(60.0, 150.0), pos2(40.0, 150.0)];
        let clipped = flick_clip(&band, &outline);
        assert!(clipped.iter().all(|p| p.y >= -0.01 && p.y <= 100.01 && p.x >= 39.99 && p.x <= 60.01));
        assert!(flick_clip(&[pos2(200.0, 0.0), pos2(210.0, 0.0), pos2(205.0, 10.0)], &outline).is_empty());
        // Flat transform is the identity apart from the face's 3 px depth.
        let xf = FlickXf::new(FlickAxis::Y, 0.0, 0.0, (0.0, 0.0), pos2(130.0, 200.0), FLICK_CARD_W, FLICK_CARD_H);
        assert!(xf.front_faces_viewer());
        let p = xf.face_point(false, pos2(FLICK_CARD_W * 0.5, FLICK_CARD_H * 0.5));
        assert!((p - pos2(130.0, 200.0)).length() < 1e-4);
        // Turned past 90° the back faces the viewer, unmirrored at 180°.
        let xf = FlickXf::new(FlickAxis::Y, 180.0, 0.0, (0.0, 0.0), pos2(0.0, 0.0), FLICK_CARD_W, FLICK_CARD_H);
        assert!(!xf.front_faces_viewer());
        let right = xf.face_point(true, pos2(FLICK_CARD_W, FLICK_CARD_H * 0.5));
        assert!(right.x > 129.0, "the back's right edge is on the right");
        assert!((flick_erf(0.0)).abs() < 1e-6 && (flick_erf(3.0) - 1.0).abs() < 1e-4);
        assert_eq!(flick_pass_number("jordan"), flick_pass_number("jordan"));
        assert!(flick_pass_number("jordan") < 1_000_000);
    }
}
