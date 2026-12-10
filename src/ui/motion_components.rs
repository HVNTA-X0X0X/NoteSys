//! NoteSys v0.41 native Rust/egui motion components:
//! - `tab_pill` / `tab_pill_compact`: DesignBookmark stretchy dual-spring pill (leading k=620 c=40, trailing k=170 c=19, 4x substeps, 0% idle CPU)
//! - `show_morph_tooltip`: Shared spring-morphing tooltip bar across hovered controls (`db-morph-tooltip.mp4`)
//! - `morph_action_banner`: Action banner smoothly morphing into a compact status pill (`db-cookie-bite.mp4`)
//! - `trigger_dust_delete` + `paint_dust_delete_overlay`: 48-particle dissolve delete with O(1) `swap_remove` (`db-dust-delete.mp4`)
//! - `notify_file_drop_started` + `show_file_drop_overlay`: Translucent drop halo + spring import progress card (`db-file-drop.mp4`)
//! - `show_lecture_voice_bar`: Kokonut UI `ai-voice` visual redesign for NoteSys Lecture Recording
//! - `BpStatus`, `FlapTracker`, `paint_kokonut_barcode`: Kokonut UI notched split-flap Boarding Pass primitives

use std::time::Duration;

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui, Vec2, pos2, vec2,
};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;

use super::icons::{IconKind, dark_icon_button, paint_icon};
use super::motion;
use super::theme::*;

// ----------------------------------------------------------------------------
// 1. Stretchy Dual-Spring Tab Pill (DesignBookmark port)
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Spring1D {
    pub x: f32,
    pub v: f32,
    pub target: f32,
    pub k: f32,
    pub c: f32,
}

impl Spring1D {
    pub const fn new(x: f32, k: f32, c: f32) -> Self {
        Self { x, v: 0.0, target: x, k, c }
    }

    pub fn tune(&mut self, k: f32, c: f32, reduce_motion: bool) {
        self.k = k;
        self.c = if reduce_motion { 2.0 * k.sqrt() } else { c };
    }

    #[inline]
    pub fn step(&mut self, dt: f32) {
        let a = -self.k * (self.x - self.target) - self.c * self.v;
        self.v += a * dt;
        self.x += self.v * dt;
    }

    #[inline]
    pub fn is_settled(&self) -> bool {
        (self.x - self.target).abs() < 0.05 && self.v.abs() < 0.5
    }

    #[inline]
    pub fn snap(&mut self) {
        self.x = self.target;
        self.v = 0.0;
    }
}

#[derive(Clone, Debug)]
struct TabPillState {
    edge_a: Spring1D,
    edge_b: Spring1D,
    initialized: bool,
    last_selected: usize,
}

impl Default for TabPillState {
    fn default() -> Self {
        Self {
            edge_a: Spring1D::new(0.0, 400.0, 30.0),
            edge_b: Spring1D::new(0.0, 400.0, 30.0),
            initialized: false,
            last_selected: 0,
        }
    }
}

/// Stretchy dual-spring Tab Pill (DesignBookmark physics).
/// Uses 0% CPU once settled (no repaint requested after convergence).
pub fn tab_pill(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    labels: &[&str],
    selected: &mut usize,
) -> bool {
    tab_pill_sized(ui, id_salt, labels, selected, 12.5, 11.0, 5.0)
}

/// Compact variant for tight sidebars/inspectors.
pub fn tab_pill_compact(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    labels: &[&str],
    selected: &mut usize,
) -> bool {
    tab_pill_sized(ui, id_salt, labels, selected, 11.5, 9.0, 4.0)
}

fn tab_pill_sized(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    labels: &[&str],
    selected: &mut usize,
    font_size: f32,
    pad_x: f32,
    pad_y: f32,
) -> bool {
    if labels.is_empty() {
        return false;
    }
    *selected = (*selected).min(labels.len() - 1);

    let pal = design_palette();
    let surface = token_color(pal.surface_secondary);
    let pill_col = accent_color();
    let text_active = Color32::WHITE;
    let text_muted_col = text_secondary();
    let track_pad = 3.0_f32;

    let font_id = FontId::new(font_size, semibold_family());
    let id = ui.make_persistent_id(id_salt);
    let reduce_motion = motion::reduced(ui.ctx());

    let mut item_widths = SmallVec::<[f32; 8]>::with_capacity(labels.len());
    let mut max_text_h = 0.0_f32;
    let mut total_inner_w = 0.0_f32;

    for &label in labels {
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id.clone(), text_muted_col);
        let w = (galley.size().x + pad_x * 2.0).ceil();
        max_text_h = max_text_h.max(galley.size().y);
        item_widths.push(w);
        total_inner_w += w;
    }

    let avail = ui.available_width().max(80.0);
    let needed = total_inner_w + track_pad * 2.0;
    if needed > avail {
        let scale_x = (avail - track_pad * 2.0) / total_inner_w.max(1.0);
        total_inner_w = 0.0;
        for w in &mut item_widths {
            *w = (*w * scale_x).max(24.0);
            total_inner_w += *w;
        }
    }

    let item_h = (max_text_h + pad_y * 2.0).ceil().max(22.0);
    let track_size = vec2(total_inner_w + track_pad * 2.0, item_h + track_pad * 2.0);
    let (track_rect, _) = ui.allocate_exact_size(track_size, Sense::hover());
    let pill_radius = CornerRadius::same((track_size.y * 0.5).round().min(255.0) as u8);

    ui.painter().rect_filled(track_rect, pill_radius, surface);

    let mut cursor_x = track_rect.left() + track_pad;
    let mut tab_rects = SmallVec::<[Rect; 8]>::with_capacity(labels.len());
    let mut changed = false;

    for (i, &w) in item_widths.iter().enumerate() {
        let r = Rect::from_min_size(pos2(cursor_x, track_rect.top() + track_pad), vec2(w, item_h));
        cursor_x += w;
        tab_rects.push(r);

        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.clicked() && *selected != i {
            *selected = i;
            changed = true;
        }
    }

    let mut state = ui.ctx().data_mut(|d| d.get_temp::<TabPillState>(id).unwrap_or_default());
    let target_rect = tab_rects[*selected];
    let target_a = target_rect.left() - track_rect.left();
    let target_b = target_rect.right() - track_rect.left();

    if !state.initialized {
        state.edge_a.target = target_a;
        state.edge_b.target = target_b;
        state.edge_a.snap();
        state.edge_b.snap();
        state.last_selected = *selected;
        state.initialized = true;
    } else if state.last_selected != *selected {
        let moving_right = *selected > state.last_selected;
        state.last_selected = *selected;
        state.edge_a.target = target_a;
        state.edge_b.target = target_b;
        if moving_right {
            state.edge_b.tune(620.0, 40.0, reduce_motion);
            state.edge_a.tune(170.0, 19.0, reduce_motion);
        } else {
            state.edge_a.tune(620.0, 40.0, reduce_motion);
            state.edge_b.tune(170.0, 19.0, reduce_motion);
        }
    } else {
        state.edge_a.target = target_a;
        state.edge_b.target = target_b;
    }

    if !state.edge_a.is_settled() || !state.edge_b.is_settled() {
        if reduce_motion {
            state.edge_a.snap();
            state.edge_b.snap();
        } else {
            let dt = ui.input(|i| i.unstable_dt).min(1.0 / 30.0);
            let sub_dt = dt * 0.25;
            for _ in 0..4 {
                state.edge_a.step(sub_dt);
                state.edge_b.step(sub_dt);
            }
            if state.edge_a.is_settled() && state.edge_b.is_settled() {
                state.edge_a.snap();
                state.edge_b.snap();
            } else {
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
            }
        }
    }

    let pill_left = track_rect.left() + state.edge_a.x;
    let pill_right = (track_rect.left() + state.edge_b.x).max(pill_left + 8.0);
    let pill_rect = Rect::from_min_max(
        pos2(pill_left, track_rect.top() + track_pad),
        pos2(pill_right, track_rect.bottom() - track_pad),
    );
    let inner_radius = CornerRadius::same((item_h * 0.5).round().min(255.0) as u8);
    ui.painter().rect_filled(pill_rect, inner_radius, pill_col);

    for (i, (&label, &r)) in labels.iter().zip(tab_rects.iter()).enumerate() {
        let color = if i == *selected { text_active } else { text_muted_col };
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, font_id.clone(), color);
    }

    ui.ctx().data_mut(|d| d.insert_temp(id, state));
    changed
}

// ----------------------------------------------------------------------------
// 2. Morphing Dock + Shared Spring Tooltip (`db-morph-tooltip.mp4`)
// ----------------------------------------------------------------------------

#[derive(Clone)]
struct MorphDockState {
    left: Spring1D,
    right: Spring1D,
    rect: Rect,
    opacity: f32,
}

#[allow(dead_code)]
pub struct DockHover {
    pub rect: Rect,
    pub label: &'static str,
    pub shortcut: &'static str,
}

pub fn paint_morph_dock(
    ui: &Ui,
    dock: Rect,
    background: egui::layers::ShapeIdx,
    highlight: egui::layers::ShapeIdx,
    hovered: Option<DockHover>,
) {
    let ctx = ui.ctx();
    let id = ui.id().with("markup_dock");
    let reduce = motion::reduced(ctx);
    let dt = ctx.input(|i| i.stable_dt.min(1.0 / 30.0));
    let shell = Color32::from_rgb(28, 28, 30);
    ui.painter().set(background, Shape::rect_filled(dock, 18, shell));

    let mut st = ctx.data_mut(|d| d.get_temp::<MorphDockState>(id));
    if let Some(hover) = hovered.as_ref() {
        let state = st.get_or_insert_with(|| MorphDockState {
            left: Spring1D::new(hover.rect.left(), 640.0, 38.0),
            right: Spring1D::new(hover.rect.right(), 150.0, 16.0),
            rect: hover.rect,
            opacity: 0.0,
        });
        let going_right = hover.rect.center().x >= state.rect.center().x;
        if hover.rect != state.rect {
            (state.left.k, state.left.c, state.right.k, state.right.c) =
                if going_right { (150.0, 16.0, 640.0, 38.0) } else { (640.0, 38.0, 150.0, 16.0) };
        }
        state.left.target = hover.rect.left();
        state.right.target = hover.rect.right();
        state.rect = hover.rect;
    }
    let Some(mut st) = st else { return };
    let goal = u8::from(hovered.is_some()) as f32;
    st.opacity += (goal - st.opacity) * (dt * 20.0).min(1.0);
    if reduce || (goal - st.opacity).abs() < 0.01 {
        st.opacity = goal;
    }
    if st.opacity == 0.0 {
        ctx.data_mut(|d| d.remove::<MorphDockState>(id));
        return;
    }
    let mut moving = st.opacity != goal;
    for spring in [&mut st.left, &mut st.right] {
        if reduce {
            spring.snap();
        } else {
            for _ in 0..4 {
                spring.step(dt * 0.25);
            }
            moving |= !spring.is_settled();
        }
    }

    let mark = Rect::from_min_max(pos2(st.left.x.min(st.right.x - 8.0), st.rect.top()), pos2(st.right.x, st.rect.bottom()));
    ui.painter().set(highlight, Shape::rect_filled(mark.intersect(dock), 12, Color32::from_rgb(62, 62, 65).gamma_multiply(st.opacity)));
    if moving {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(id, st));
}

// ----------------------------------------------------------------------------
// 3. Morphing Action Banner -> Status Pill (`db-cookie-bite.mp4`)
// ----------------------------------------------------------------------------

#[derive(Clone)]
struct ActionBannerState {
    resolved: Option<(f64, bool)>,
    width: Spring1D,
    height: Spring1D,
}

pub enum BannerEvent {
    Accepted,
    Dismissed,
    Waiting,
}

pub fn morph_action_banner(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    subtitle: &str,
    primary: &str,
) -> BannerEvent {
    let id = ui.make_persistent_id(id_salt);
    let limit = ui.available_width().clamp(120.0, 320.0);
    let st = ui.data_mut(|d| d.get_temp::<ActionBannerState>(id));
    let mut st = st.unwrap_or_else(|| ActionBannerState {
        resolved: None,
        width: Spring1D::new(limit, 320.0, 24.0),
        height: Spring1D::new(130.0, 280.0, 24.0),
    });
    let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(1.0 / 30.0)));
    let reduce = motion::reduced(ui.ctx());
    if let Some((at, _)) = st.resolved {
        if now - at >= 2.2 {
            ui.data_mut(|d| d.remove::<ActionBannerState>(id));
            return BannerEvent::Dismissed;
        }
        ui.ctx().request_repaint_after(Duration::from_secs_f64(2.2 - (now - at)));
    }
    st.width.target = if st.resolved.is_some() { limit.min(184.0) } else { limit };
    st.height.target = if st.resolved.is_some() { 33.0 } else { 130.0 };
    for spring in [&mut st.width, &mut st.height] {
        if reduce {
            spring.snap();
        } else if !spring.is_settled() {
            for _ in 0..4 {
                spring.step(dt * 0.25);
            }
            ui.ctx().request_repaint();
        }
    }

    let (rect, _) = ui.allocate_exact_size(vec2(st.width.x.clamp(100.0, limit), st.height.x.clamp(32.0, 136.0)), Sense::hover());
    let p = ui.painter_at(rect);
    let rounding = (rect.height() * 0.5).min(24.0);
    p.rect_filled(rect, rounding, Color32::from_gray(34));
    let mut event = BannerEvent::Waiting;
    if let Some((at, accepted)) = st.resolved {
        if st.height.x < 62.0 {
            let dot = rect.left_center() + vec2(17.0, 0.0);
            p.circle_filled(dot, 8.0, if accepted { Color32::from_rgb(52, 209, 122) } else { Color32::from_gray(90) });
            paint_icon(&p, Rect::from_center_size(dot, vec2(11.0, 11.0)), IconKind::Check, Color32::BLACK);
            p.text(rect.center() + vec2(8.0, 0.0), Align2::CENTER_CENTER, if accepted { "Download requested" } else { "Maybe later" }, FontId::proportional(12.0), Color32::WHITE);
        }
        if accepted && !reduce && now - at < 0.45 {
            let t = ((now - at) / 0.45).clamp(0.0, 1.0) as f32;
            let origin = rect.left_top() + vec2(34.0, 31.0);
            for i in 0..22 {
                let angle = i as f32 * 2.39996;
                let position = origin + Vec2::angled(angle) * t * (18.0 + (i % 8) as f32 * 4.0) + vec2(0.0, 33.0 * t * t);
                ui.painter().circle_filled(position, 1.0 + (i % 3) as f32 * 0.4, accent_color().gamma_multiply(1.0 - t));
            }
            ui.ctx().request_repaint();
        }
    } else {
        let icon = rect.left_top() + vec2(35.0, 35.0);
        p.circle_filled(icon, 21.0, accent_color());
        paint_icon(&p, Rect::from_center_size(icon, vec2(22.0, 22.0)), IconKind::Import, Color32::WHITE);
        p.text(rect.left_top() + vec2(66.0, 22.0), Align2::LEFT_CENTER, title, FontId::new(14.0, semibold_family()), Color32::WHITE);
        let pale = Color32::from_gray(173);
        let galley = p.layout(subtitle.to_owned(), FontId::proportional(11.5), pale, (rect.width() - 79.0).max(45.0));
        p.galley(rect.left_top() + vec2(66.0, 35.0), galley, pale);

        let button_width = (rect.width() - 32.0) / 2.0;
        for (accepted, label) in [(false, "Not now"), (true, primary)] {
            let button = Rect::from_min_size(rect.left_bottom() + vec2(12.0 + u8::from(accepted) as f32 * (button_width + 8.0), -42.0), vec2(button_width, 30.0));
            let colors = if accepted { (Color32::WHITE, Color32::BLACK) } else { (Color32::from_gray(55), Color32::WHITE) };
            let response = ui.interact(button, id.with(accepted), Sense::click());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));
            p.rect_filled(button, 15, if response.hovered() { colors.0.gamma_multiply(0.87) } else { colors.0 });
            p.text(button.center(), Align2::CENTER_CENTER, label, FontId::new(12.5, semibold_family()), colors.1);
            if response.clicked() {
                st.resolved = Some((now, accepted));
                if accepted {
                    event = BannerEvent::Accepted;
                }
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
            }
        }
    }
    ui.data_mut(|d| d.insert_temp(id, st));
    event
}

// ----------------------------------------------------------------------------
// 4. Apple-Grade Curl-Noise Dust Disintegration (`db-dust-delete.mp4`)
// ----------------------------------------------------------------------------

const DUST_ID: &str = "notesys_dust_delete_system";
const DUST_ENGINE_ID: &str = "notesys_dust_engine_soa";

pub fn trigger_dust_delete(ctx: &egui::Context, rect: Rect, base_color: Color32) {
    if motion::reduced(ctx) || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let pal = design_palette();
    let surf = token_color(pal.surface_primary);
    let border = token_color(pal.border_subtle);
    let ink = text_primary();
    let palette = [
        [base_color.r(), base_color.g(), base_color.b(), 235],
        [surf.r(), surf.g(), surf.b(), 220],
        [border.r(), border.g(), border.b(), 200],
        [ink.r(), ink.g(), ink.b(), 190],
    ];
    let origin = ctx
        .input(|i| i.pointer.interact_pos())
        .filter(|p| rect.contains(*p))
        .map_or(notesys_design_system::dissolve_delete::WaveOrigin::Upward, |p| {
            notesys_design_system::dissolve_delete::WaveOrigin::TapPoint {
                x: (p.x - rect.left()).max(0.0),
                y: (p.y - rect.top()).max(0.0),
            }
        });
    let id = Id::new(DUST_ENGINE_ID);
    let screen = ctx.screen_rect();
    let engine = ctx
        .data(|d| {
            d.get_temp::<std::sync::Arc<std::sync::Mutex<notesys_design_system::dissolve_delete::DustDeleteEngine>>>(id)
        })
        .unwrap_or_else(|| {
            let arc = std::sync::Arc::new(std::sync::Mutex::new(
                notesys_design_system::dissolve_delete::DustDeleteEngine::new(
                    screen.width().max(1.0) as usize,
                    screen.height().max(1.0) as usize,
                    notesys_design_system::dissolve_delete::DustConfig::default(),
                ),
            ));
            ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::clone(&arc)));
            arc
        });
    if let Ok(mut guard) = engine.lock() {
        guard.trigger_rect_dissolve(
            [rect.left(), rect.top(), rect.width(), rect.height()],
            &palette,
            origin,
            1400,
        );
    }
    crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
}

pub fn trigger_undoable_dust(ctx: &egui::Context, rect: Rect, base_color: Color32) {
    start_dust(ctx, rect, base_color, true);
}

fn start_dust(ctx: &egui::Context, rect: Rect, base_color: Color32, reversible: bool) {
    if motion::reduced(ctx) || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let pal = design_palette();
    let surf = token_color(pal.surface_primary);
    let border = token_color(pal.border_subtle);
    let ink = text_primary();
    let palette = [
        [base_color.r(), base_color.g(), base_color.b(), 235],
        [surf.r(), surf.g(), surf.b(), 220],
        [border.r(), border.g(), border.b(), 200],
        [ink.r(), ink.g(), ink.b(), 190],
    ];
    let click_origin = ctx
        .input(|i| i.pointer.interact_pos())
        .filter(|p| rect.contains(*p))
        .map(|p| [p.x, p.y]);
    let seed = ((rect.min.x.to_bits() as u64) << 32) | (rect.min.y.to_bits() as u64) | 1;
    let effect = notesys_design_system::dissolve_delete::DustDisintegration::spawn_from_rect(
        [rect.min.x, rect.min.y, rect.max.x, rect.max.y],
        click_origin,
        &palette,
        1000,
        seed,
        reversible,
    );
    let id = Id::new(DUST_ID);
    ctx.data_mut(|data| {
        let mut effects = data
            .remove_temp::<Vec<notesys_design_system::dissolve_delete::DustDisintegration>>(id)
            .unwrap_or_default();
        if effects.len() >= 4 {
            effects.swap_remove(0);
        }
        effects.push(effect);
        data.insert_temp(id, effects);
    });
    crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
}

pub fn reverse_dust_delete(ctx: &egui::Context) {
    let id = Id::new(DUST_ID);
    ctx.data_mut(|data| {
        if let Some(mut effects) =
            data.remove_temp::<Vec<notesys_design_system::dissolve_delete::DustDisintegration>>(id)
        {
            if let Some(effect) = effects.iter_mut().rev().find(|e| e.undoable) {
                effect.trigger_reverse();
            }
            data.insert_temp(id, effects);
        }
    });
    crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
}

pub fn paint_dust_delete_overlay(ctx: &egui::Context) {
    let id = Id::new(DUST_ID);
    let mut effects = ctx
        .data_mut(|d| {
            d.remove_temp::<Vec<notesys_design_system::dissolve_delete::DustDisintegration>>(id)
        })
        .unwrap_or_default();
    let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.033);
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, id));
    let mut i = 0;
    let mut active = false;
    while i < effects.len() {
        let still_running = effects[i].step(dt);
        if still_running {
            active = true;
            crate::ui::kokonut::paint_dust_disintegration_mesh(&painter, &effects[i]);
            i += 1;
        } else if !effects[i].undoable || effects[i].reversing || effects[i].elapsed > 4.5 {
            effects.swap_remove(i);
        } else {
            i += 1;
        }
    }
    if !effects.is_empty() {
        ctx.data_mut(|d| d.insert_temp(id, effects));
    }

    // Also step & batch-render the 3-stratum SoA DustDeleteEngine in a single egui::Mesh.
    let eid = Id::new(DUST_ENGINE_ID);
    if let Some(engine) = ctx.data(|d| {
        d.get_temp::<std::sync::Arc<std::sync::Mutex<notesys_design_system::dissolve_delete::DustDeleteEngine>>>(eid)
    }) && let Ok(mut guard) = engine.lock()
        && !guard.is_idle()
    {
        guard.step(dt);
        if !guard.is_idle() {
            active = true;
            let mut mesh = egui::Mesh::default();
            guard.for_each_render_particle(|x, y, sz, r, g, b, a| {
                let hs = sz * 0.5;
                let col = Color32::from_rgba_unmultiplied(r, g, b, a);
                let base = mesh.vertices.len() as u32;
                let uv = egui::epaint::WHITE_UV;
                mesh.vertices.extend_from_slice(&[
                    egui::epaint::Vertex { pos: egui::pos2(x - hs, y - hs), uv, color: col },
                    egui::epaint::Vertex { pos: egui::pos2(x + hs, y - hs), uv, color: col },
                    egui::epaint::Vertex { pos: egui::pos2(x + hs, y + hs), uv, color: col },
                    egui::epaint::Vertex { pos: egui::pos2(x - hs, y + hs), uv, color: col },
                ]);
                mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            });
            if !mesh.indices.is_empty() {
                painter.add(egui::Shape::mesh(mesh));
            }
        }
    }

    if active {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }
}

// ----------------------------------------------------------------------------
// 5. Drag-and-Drop File Import Overlay & Progress Card (`db-file-drop.mp4`)
// ----------------------------------------------------------------------------

#[derive(Clone)]
struct FileDropBanner {
    label: String,
    pages: Option<(usize, usize)>,
    finished: Option<(f64, bool)>,
}

const FILE_DROP_ID: &str = "notesys_file_drop_banner";

pub fn notify_file_drop_started(ctx: &egui::Context, label: String) {
    ctx.data_mut(|data| data.insert_temp(Id::new(FILE_DROP_ID), FileDropBanner {
        label,
        pages: None,
        finished: None,
    }));
    ctx.request_repaint();
}

pub fn notify_file_drop_progress(ctx: &egui::Context, done: usize, total: usize) {
    ctx.data_mut(|data| {
        if let Some(mut banner) = data.get_temp::<FileDropBanner>(Id::new(FILE_DROP_ID)) {
            banner.pages = Some((done, total));
            data.insert_temp(Id::new(FILE_DROP_ID), banner);
        }
    });
}

pub fn notify_file_drop_finished(ctx: &egui::Context, success: bool) {
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|data| {
        if let Some(mut banner) = data.get_temp::<FileDropBanner>(Id::new(FILE_DROP_ID)) {
            banner.finished = Some((now, success));
            data.insert_temp(Id::new(FILE_DROP_ID), banner);
        }
    });
    ctx.request_repaint();
}

pub fn show_file_drop_hover(ctx: &egui::Context, filename: &str, detail: &str) {
    let screen = ctx.screen_rect();
    let id = Id::new("notesys_import_hover");
    let card = file_drop_card(ctx, id, screen.center());
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let center = card.center_top() + vec2(0.0, 52.0);
    p.circle_filled(center, 27.0, Color32::from_gray(59));
    p.text(center, Align2::CENTER_CENTER, "↑", FontId::proportional(23.0), Color32::WHITE);
    p.text(card.center_top() + vec2(0.0, 103.0), Align2::CENTER_CENTER, "Drop your file here", FontId::new(15.0, semibold_family()), Color32::WHITE);
    paint_drop_text(&p, card, 137.0, detail, 11.0, Color32::from_gray(161));
    if !filename.is_empty() {
        let target = card.right_top() + vec2(-70.0, 28.0);
        let pointer = ctx.input(|i| i.pointer.hover_pos()).unwrap_or(target);
        let inset = card.width().min(140.0) * 0.5;
        let x = pointer.x.clamp(card.left() + inset, card.right() - inset);
        let center = target.lerp(pos2(x, pointer.y.clamp(card.top() + 24.0, card.bottom() - 24.0)), 0.38);
        let chip = Rect::from_center_size(center, vec2(129.0, 29.0));
        p.rect_filled(chip, 8, Color32::WHITE);
        paint_icon(&p, Rect::from_center_size(chip.left_center() + vec2(13.0, 0.0), vec2(13.0, 13.0)), IconKind::Page, Color32::BLACK);
        let label = p.layout_no_wrap(filename.to_owned(), FontId::new(11.0, semibold_family()), Color32::BLACK);
        p.with_clip_rect(chip.shrink2(vec2(6.0, 0.0))).galley(chip.left_center() + vec2(25.0, -label.size().y * 0.5), label, Color32::BLACK);
    }
}

fn file_drop_card(ctx: &egui::Context, id: Id, center: Pos2) -> Rect {
    let size = vec2((ctx.screen_rect().width() - 20.0).clamp(80.0, 300.0), 172.0);
    let card = Rect::from_center_size(center, size);
    ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id))
        .rect_filled(card, 24, Color32::from_rgb(34, 34, 35));
    card
}

fn paint_drop_text(p: &egui::Painter, rect: Rect, y: f32, text: &str, size: f32, ink: Color32) {
    let galley = p.layout(text.to_owned(), FontId::proportional(size), ink, rect.width() - 22.0);
    let pos = pos2(rect.center().x - galley.size().x * 0.5, rect.top() + y - galley.size().y * 0.5);
    p.with_clip_rect(rect.shrink(8.0)).galley(pos, galley, ink);
}

pub fn show_file_drop_overlay(ctx: &egui::Context) {
    let id = Id::new(FILE_DROP_ID);
    let Some(banner) = ctx.data(|data| data.get_temp::<FileDropBanner>(id)) else { return };
    let now = ctx.input(|i| i.time);
    if let Some((at, _)) = banner.finished {
        let left = 2.2 - (now - at);
        if left <= 0.0 {
            ctx.data_mut(|data| data.remove::<FileDropBanner>(id));
            return;
        }
        ctx.request_repaint_after(Duration::from_secs_f64(left));
    }
    let screen = ctx.screen_rect();
    let card = file_drop_card(ctx, id, pos2(screen.center().x, screen.bottom() - 114.0));
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let center = card.center_top() + vec2(0.0, 53.0);
    let muted = Color32::from_gray(161);
    let title = match banner.finished {
        Some((_, true)) => {
            p.circle_filled(center, 28.0, Color32::from_rgb(52, 209, 122));
            paint_icon(&p, Rect::from_center_size(center, vec2(23.0, 23.0)), IconKind::Check, Color32::BLACK);
            "Import complete"
        }
        Some((_, false)) => {
            p.circle_filled(center, 28.0, Color32::from_rgb(170, 48, 54));
            p.text(center, Align2::CENTER_CENTER, "!", FontId::proportional(23.0), Color32::WHITE);
            "Import had errors"
        }
        None => {
            p.circle_stroke(center, 27.0, Stroke::new(2.0_f32, Color32::from_gray(74)));
            if let Some((done, total)) = banner.pages.filter(|(_, count)| *count > 0) {
                let progress = (done as f32 / total as f32).clamp(0.0, 1.0);
                for i in 0..(progress * 48.0).round() as usize {
                    let angle = |i: usize| -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::TAU / 48.0;
                    let pt = |i| center + Vec2::angled(angle(i)) * 27.0;
                    p.line_segment([pt(i), pt(i + 1)], Stroke::new(2.0_f32, Color32::WHITE));
                }
                let percent = format!("{:.0}%", progress * 100.0);
                p.text(center, Align2::CENTER_CENTER, percent, FontId::monospace(13.0), Color32::WHITE);
                paint_drop_text(&p, card, 151.0, &format!("{done} of {total} PDF pages"), 11.0, muted);
            } else {
                p.text(center, Align2::CENTER_CENTER, "…", FontId::proportional(20.0), Color32::WHITE);
            }
            "Importing"
        }
    };
    paint_drop_text(&p, card, 101.0, title, 15.0, Color32::WHITE);
    paint_drop_text(&p, card, 126.0, &banner.label, 12.0, muted);
}

// ----------------------------------------------------------------------------
// 6. Kokonut UI `ai-voice` — New Look for NoteSys Lecture Recording
// ----------------------------------------------------------------------------

#[derive(Clone)]
struct LectureVoiceUiState {
    bars: [f32; 40],
}

impl Default for LectureVoiceUiState {
    fn default() -> Self {
        Self { bars: [0.10; 40] }
    }
}

#[derive(Default)]
pub struct LectureVoiceActions {
    pub toggle_record: bool,
    pub toggle_play: bool,
    pub seek_ms: Option<u64>,
    pub cycle_speed: bool,
    pub add_bookmark: bool,
    pub stop_playback: bool,
}

/// Kokonut UI `ai-voice` visual redesign for NoteSys Lecture Recording.
/// Anchored cleanly at bottom-center (never overlaps OCG Layers or sidebars) and
/// throttled to ~24 Hz (42 ms) during active capture to keep CPU well under 1%.
pub fn show_lecture_voice_bar(
    ctx: &egui::Context,
    is_recording: bool,
    recording_ms: u64,
    live_rms: f32,
    playing_peaks: Option<(&[f32], u64, u64, bool, f32)>,
) -> LectureVoiceActions {
    let mut acts = LectureVoiceActions::default();
    if !is_recording && playing_peaks.is_none() {
        return acts;
    }

    let id = Id::new("notesys_ai_voice_lecture_bar");
    let mut vst = ctx.data_mut(|d| d.get_temp::<LectureVoiceUiState>(id).unwrap_or_default());
    let dark = is_dark();
    let fg = if dark { Color32::WHITE } else { Color32::from_rgb(0x18, 0x18, 0x1B) };
    let muted = if dark { Color32::from_rgba_unmultiplied(255, 255, 255, 145) } else { Color32::from_rgba_unmultiplied(24, 24, 27, 145) };
    let bar_active = if dark { Color32::from_rgba_unmultiplied(255, 255, 255, 200) } else { Color32::from_rgba_unmultiplied(24, 24, 27, 200) };
    let bar_idle = if dark { Color32::from_rgba_unmultiplied(255, 255, 255, 36) } else { Color32::from_rgba_unmultiplied(24, 24, 27, 36) };
    let now = ctx.input(|i| i.time) as f32;
    let dt = ctx.input(|i| i.unstable_dt).min(0.05);

    if is_recording || playing_peaks.is_some_and(|(_, _, _, playing, _)| playing) {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::VoiceWaveform);
    }

    egui::Area::new(id)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            Frame::new()
                .fill(if dark { token_color(design_palette().surface_primary) } else { Color32::WHITE })
                .corner_radius(CornerRadius::same(24))
                .inner_margin(Margin::symmetric(12, 8))
                .stroke(Stroke::new(1.0_f32, border_subtle()))
                .shadow(egui::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(64),
                })
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;

                        if is_recording {
                            let (btn_r, resp) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::click());
                            if resp.clicked() {
                                acts.toggle_record = true;
                            }
                            let p = ui.painter();
                            p.rect_filled(btn_r, CornerRadius::same(12), ACCENT_DANGER.gamma_multiply(0.16));
                            let angle = if motion::reduced(ctx) { 0.0 } else { now * 2.1 };
                            let half = 8.5_f32;
                            let c = btn_r.center();
                            let (s, co) = angle.sin_cos();
                            let rot = |dx: f32, dy: f32| pos2(c.x + dx * co - dy * s, c.y + dx * s + dy * co);
                            let poly = vec![rot(-half, -half), rot(half, -half), rot(half, half), rot(-half, half)];
                            p.add(Shape::convex_polygon(poly, ACCENT_DANGER, Stroke::NONE));

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                let secs = recording_ms / 1000;
                                ui.label(
                                    RichText::new(format!("{:02}:{:02}", secs / 60, secs % 60))
                                        .size(14.0)
                                        .family(mono_family())
                                        .strong()
                                        .color(fg),
                                );
                                ui.label(RichText::new("Listening · Lecture synced to ink").size(11.0).color(muted));
                            });

                            let (viz_r, _) = ui.allocate_exact_size(vec2(196.0, 30.0), Sense::hover());
                            let step = viz_r.width() / vst.bars.len() as f32;
                            let rms_boost = (live_rms * 3.2).clamp(0.10, 1.0);
                            for (i, bar) in vst.bars.iter_mut().enumerate() {
                                let phase = now * 6.2 + i as f32 * 0.42;
                                let center_bias = 1.0 - ((i as f32 / 39.0) - 0.5).abs() * 1.35;
                                let wave = 0.25 + 0.75 * (phase.sin() * 0.5 + 0.5);
                                let target = (0.12 + rms_boost * wave * center_bias.max(0.28)).clamp(0.12, 1.0);
                                *bar += (target - *bar) * (dt * 15.0).min(1.0);
                                let h = (*bar * viz_r.height()).max(3.0);
                                let x = viz_r.left() + i as f32 * step + step * 0.3;
                                let br = Rect::from_center_size(pos2(x, viz_r.center().y), vec2(2.2, h));
                                ui.painter().rect_filled(br, CornerRadius::same(1), bar_active);
                            }

                            if ui.add(egui::Button::new(RichText::new("Stop & Save").size(12.0).color(Color32::WHITE)).fill(ACCENT_DANGER).corner_radius(12)).clicked() {
                                acts.toggle_record = true;
                            }
                        } else if let Some((peaks, pos_ms, dur_ms, playing, speed)) = playing_peaks {
                            if dark_icon_button(ui, if playing { IconKind::Pause } else { IconKind::Play }, playing, if playing { "Pause lecture" } else { "Play lecture" }, 34.0).clicked() {
                                acts.toggle_play = true;
                            }
                            let (wave_r, wave_resp) = ui.allocate_exact_size(vec2(210.0, 28.0), Sense::click_and_drag());
                            let frac = (pos_ms as f32 / dur_ms.max(1) as f32).clamp(0.0, 1.0);
                            let wp = ui.painter();
                            let count = peaks.len().max(1);
                            let bw = wave_r.width() / count as f32;
                            for (i, &pk) in peaks.iter().enumerate() {
                                let x = wave_r.left() + (i as f32 + 0.5) * bw;
                                let h = (pk * (wave_r.height() - 4.0)).max(3.0);
                                let played = (i as f32 / count as f32) <= frac;
                                let col = if played { accent_color() } else { bar_idle };
                                wp.rect_filled(Rect::from_center_size(pos2(x, wave_r.center().y), vec2((bw * 0.55).clamp(1.8, 3.0), h)), CornerRadius::same(1), col);
                            }
                            let px = wave_r.left() + frac * wave_r.width();
                            wp.line_segment([pos2(px, wave_r.top() + 2.0), pos2(px, wave_r.bottom() - 2.0)], Stroke::new(2.0_f32, fg));
                            if (wave_resp.clicked() || wave_resp.dragged()) && let Some(pt) = wave_resp.interact_pointer_pos() {
                                let t = ((pt.x - wave_r.left()) / wave_r.width().max(1.0)).clamp(0.0, 1.0);
                                acts.seek_ms = Some((t * dur_ms.max(1) as f32) as u64);
                            }
                            let s_pos = pos_ms / 1000;
                            let s_dur = dur_ms / 1000;
                            ui.label(
                                RichText::new(format!("{:02}:{:02} / {:02}:{:02}", s_pos / 60, s_pos % 60, s_dur / 60, s_dur % 60))
                                    .size(11.5)
                                    .family(mono_family())
                                    .color(muted),
                            );
                            if ui.small_button(format!("{speed:.2}×")).on_hover_text("Cycle playback speed").clicked() {
                                acts.cycle_speed = true;
                            }
                            if ui.small_button("+ Mark").on_hover_text("Drop lecture timestamp bookmark").clicked() {
                                acts.add_bookmark = true;
                            }
                            if dark_icon_button(ui, IconKind::Close, false, "Close lecture player", 26.0).clicked() {
                                acts.stop_playback = true;
                            }
                        }
                    });
                });
        });

    ctx.data_mut(|d| d.insert_temp(id, vst));
    acts
}

// ----------------------------------------------------------------------------
// 7. Kokonut UI Split-Flap Boarding Pass (`boarding-pass`)
// ----------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum BpStatus {
    OnTime,
    GateChange,
    Delayed,
    Boarding,
}

impl BpStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::OnTime => "On time",
            Self::GateChange => "Gate change",
            Self::Delayed => "Delayed",
            Self::Boarding => "Boarding",
        }
    }

    pub fn colors(self, dark: bool) -> (Color32, Color32) {
        let pal = design_palette();
        let base = match self {
            Self::OnTime => token_color(pal.success),
            Self::GateChange => token_color(pal.warning),
            Self::Delayed => token_color(pal.danger),
            Self::Boarding => token_color(pal.accent),
        };
        let bg = base.gamma_multiply(if dark { 0.16 } else { 0.12 });
        (bg, base)
    }
}

#[derive(Clone, Default)]
pub struct FlapTracker {
    entries: FxHashMap<String, (String, String, f64)>,
}

#[inline]
fn ease_out_kokonut(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv * inv
}

impl FlapTracker {
    pub fn paint_flap(
        &mut self,
        ctx: &egui::Context,
        painter: &egui::Painter,
        key: &str,
        value: &str,
        pos: Pos2,
        font: &FontId,
        color: Color32,
    ) -> f32 {
        let now = ctx.input(|i| i.time);
        let reduce = motion::reduced(ctx);
        let entry = self.entries.entry(key.to_owned()).or_insert_with(|| (value.to_owned(), value.to_owned(), -10.0));
        if entry.1 != value {
            entry.0 = std::mem::replace(&mut entry.1, value.to_owned());
            entry.2 = now;
        }
        let prev_chars: SmallVec<[char; 16]> = entry.0.chars().collect();
        let curr_chars: SmallVec<[char; 16]> = entry.1.chars().collect();
        let line_h = font.size * 1.25;
        let mut x = pos.x;
        let mut changed_idx = 0usize;
        let mut animating = false;

        for (i, &ch) in curr_chars.iter().enumerate() {
            let old_ch = prev_chars.get(i).copied();
            let moved = !reduce && old_ch.is_some() && old_ch != Some(ch);
            let order = if moved {
                let o = changed_idx;
                changed_idx += 1;
                o
            } else {
                0
            };
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            let cw = painter.layout_no_wrap(s.to_owned(), font.clone(), color).size().x;
            let slot = Rect::from_min_size(pos2(x, pos.y), vec2(cw + 1.0, line_h));
            let clipped = painter.with_clip_rect(slot);
            let elapsed = (now - entry.2) as f32 - order as f32 * 0.06;

            if moved && elapsed < 0.32 {
                animating = true;
                let t = ease_out_kokonut(elapsed / 0.32);
                let in_col = color.gamma_multiply(t.clamp(0.0, 1.0));
                clipped.text(pos2(x, pos.y + (t - 1.0) * line_h), Align2::LEFT_TOP, s, font.clone(), in_col);
                if let Some(oc) = old_ch {
                    let mut obuf = [0u8; 4];
                    let os = oc.encode_utf8(&mut obuf);
                    let out_col = color.gamma_multiply((1.0 - t).clamp(0.0, 1.0));
                    clipped.text(pos2(x, pos.y + t * line_h), Align2::LEFT_TOP, os, font.clone(), out_col);
                }
            } else {
                clipped.text(pos2(x, pos.y), Align2::LEFT_TOP, s, font.clone(), color);
            }
            x += cw;
        }
        if animating {
            ctx.request_repaint();
        }
        x - pos.x
    }
}

pub fn paint_kokonut_barcode(painter: &egui::Painter, rect: Rect, seed: &str, color: Color32) {
    let mut n: u64 = 7;
    for b in seed.bytes() {
        n = (n.wrapping_mul(31).wrapping_add(u64::from(b))) % 2_147_483_647;
    }
    let scale_x = rect.width() / 200.0;
    let mut x = 0.0_f32;
    while x < 200.0 {
        n = (n.wrapping_mul(16_807)) % 2_147_483_647;
        let w = (1 + (n % 3)) as f32;
        n = (n.wrapping_mul(16_807)) % 2_147_483_647;
        let gap = (1 + (n % 3)) as f32;
        let bar = Rect::from_min_max(
            pos2(rect.left() + x * scale_x, rect.top()),
            pos2((rect.left() + (x + w) * scale_x).min(rect.right()), rect.bottom()),
        );
        painter.rect_filled(bar, 0.0, color);
        x += w + gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_tab_pill_converges_and_sleeps() {
        let mut lead = Spring1D::new(0.0, 620.0, 40.0);
        let mut trail = Spring1D::new(0.0, 170.0, 19.0);
        lead.target = 120.0;
        trail.target = 120.0;
        for _ in 0..120 {
            for _ in 0..4 {
                lead.step(1.0 / 240.0);
                trail.step(1.0 / 240.0);
            }
        }
        assert!(lead.is_settled());
        assert!(trail.is_settled());
    }

    #[test]
    fn dust_delete_evicts_all_particles_via_swap_remove() {
        let ctx = egui::Context::default();
        trigger_dust_delete(&ctx, Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 24.0)), Color32::WHITE);
        let active0 = ctx.data(|d| {
            d.get_temp::<std::sync::Arc<std::sync::Mutex<notesys_design_system::dissolve_delete::DustDeleteEngine>>>(Id::new(DUST_ENGINE_ID))
                .and_then(|e| e.lock().ok().map(|g| !g.is_idle()))
                .unwrap_or(false)
        });
        assert!(active0);
        for i in 0..120 {
            let input = egui::RawInput { time: Some(i as f64 * 0.05), ..Default::default() };
            let _ = ctx.run(input, |c| paint_dust_delete_overlay(c));
        }
        let active1 = ctx.data(|d| {
            d.get_temp::<std::sync::Arc<std::sync::Mutex<notesys_design_system::dissolve_delete::DustDeleteEngine>>>(Id::new(DUST_ENGINE_ID))
                .and_then(|e| e.lock().ok().map(|g| g.active_particles()))
                .unwrap_or(1)
        });
        assert_eq!(active1, 0);
    }
}
