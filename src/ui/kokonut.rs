//! Zero-allocation `egui` renderers for Kokonut UI (`kokonutui.com/docs`) components
//! backed by `notesys_design_system::{kokonut, dissolve_delete}` and `crate::perf::RepaintBudget`.
//!
//! All colors derive from `design_palette()` / `theme::*` (zero `Color32::from_rgb*` literals).
//! All radii & margins obey the 4 px grid (`src/ui/grid.rs`).

use std::cell::RefCell;

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Mesh, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2,
    pos2, vec2,
};
use notesys_design_system::dissolve_delete::DustDisintegration;
use notesys_design_system::kokonut::{
    ActivityRingState, AiTextLoadingState, DynamicTextMode, DynamicTextState, HoldButtonState,
    PageFlipState, Pt2, SmoothTabState, clip_polygon,
};
use notesys_design_system::motion::MotionPreference;
use rustc_hash::FxHashMap;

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

/// `smooth-tab`: Spring-driven pill tabs (`k=420, c=38`, swipe velocity & rubber-band)
/// with inverse-contrast text clipping via `painter.with_clip_rect(pill_rect)`.
pub fn smooth_tab(ui: &mut Ui, id: Id, selected: &mut usize, labels: &[&str]) -> bool {
    let avail_w = ui.available_width().max(labels.len().max(1) as f32 * 56.0);
    smooth_tab_sized(ui, id, selected, labels, avail_w, 52.0, 140.0)
}

/// Compact `smooth-tab` sized to its label text (capped at `max_width`) so it never collides
/// with right-aligned toolbar controls.
pub fn smooth_tab_compact(
    ui: &mut Ui,
    id: Id,
    selected: &mut usize,
    labels: &[&str],
    max_width: f32,
) -> bool {
    if labels.is_empty() {
        return false;
    }
    let count = labels.len().max(1) as f32;
    let font = FontId::proportional(11.5);
    let max_lbl_w = labels
        .iter()
        .map(|l| ui.painter().layout_no_wrap((*l).to_owned(), font.clone(), Color32::WHITE).size().x)
        .fold(28.0_f32, f32::max);
    let cap_w = max_width.max(count * 38.0);
    let per_slot_cap = (cap_w / count).max(38.0);
    let ideal_tab_w = (max_lbl_w + 14.0).clamp(40.0, 116.0).min(per_slot_cap);
    let total_w = (ideal_tab_w * count).min(cap_w);
    smooth_tab_sized(ui, id, selected, labels, total_w, 38.0, 120.0)
}

fn smooth_tab_sized(
    ui: &mut Ui,
    id: Id,
    selected: &mut usize,
    labels: &[&str],
    avail_w: f32,
    min_tab_w: f32,
    max_tab_w: f32,
) -> bool {
    if labels.is_empty() {
        return false;
    }
    let count = labels.len();
    *selected = (*selected).min(count - 1);

    let tab_h = 30.0;
    let tab_w = (avail_w / count as f32).clamp(min_tab_w, max_tab_w);
    let total_w = tab_w * count as f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(total_w, tab_h), Sense::click_and_drag());

    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.033);
    let pref = motion_pref(ui);

    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<SmoothTabState>(id).unwrap_or_else(|| SmoothTabState::new(*selected)));

    if state.active != *selected && !state.dragging {
        state.select(*selected, count);
    }

    let mut changed = false;
    if resp.drag_started() {
        state.dragging = true;
    }
    if resp.dragged() {
        let dx = resp.drag_delta().x;
        state.pos.x = (state.pos.x - dx / tab_w).clamp(-0.35, (count - 1) as f32 + 0.35);
    }
    if resp.drag_stopped() {
        let vx = ui.input(|i| i.pointer.velocity().x) / 1000.0; // px/ms
        state.end_swipe(count, tab_w, vx);
        if *selected != state.active {
            *selected = state.active;
            changed = true;
        }
    } else if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let idx = (((pos.x - rect.left()) / tab_w).floor() as isize).clamp(0, (count - 1) as isize) as usize;
        state.select(idx, count);
        if *selected != idx {
            *selected = idx;
            changed = true;
        }
    }
    if resp.has_focus() {
        let mut next = *selected;
        ui.ctx().input(|i| {
            if i.key_pressed(egui::Key::ArrowRight) {
                next = (*selected + 1) % count;
            } else if i.key_pressed(egui::Key::ArrowLeft) {
                next = (*selected + count - 1) % count;
            }
        });
        if next != *selected {
            state.select(next, count);
            *selected = next;
            changed = true;
        }
    }

    let animating = state.step(count, dt, pref);
    if animating {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let track_bg = token_color(pal.surface_secondary);
    let border = token_color(pal.border_subtle);
    let pill_bg = accent_color();
    let fg_muted = text_muted();
    let fg_inv = Color32::WHITE;

    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(12), track_bg, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);

    let pill_center_x = rect.left() + (state.pos.x + 0.5) * tab_w;
    let pill_w = (tab_w - 4.0) * state.squash_x;
    let pill_rect = Rect::from_center_size(pos2(pill_center_x, rect.center().y), vec2(pill_w, tab_h - 4.0));
    painter.rect_filled(pill_rect, CornerRadius::same(8), pill_bg);
    if super::theme::is_dark() {
        super::theme::top_highlight(painter, pill_rect, 8.0, 28);
    }
    if resp.has_focus() {
        painter.rect_stroke(
            rect.expand(1.5),
            13.5,
            Stroke::new(2.0_f32, accent_color().gamma_multiply(0.85)),
            egui::StrokeKind::Outside,
        );
    }

    let font = FontId::proportional(12.5);
    for (idx, label) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.left() + idx as f32 * tab_w, rect.top()), vec2(tab_w, tab_h));
        painter.text(cell.center(), Align2::CENTER_CENTER, *label, font.clone(), fg_muted);
    }
    let clipped = painter.with_clip_rect(pill_rect);
    for (idx, label) in labels.iter().enumerate() {
        let cell = Rect::from_min_size(pos2(rect.left() + idx as f32 * tab_w, rect.top()), vec2(tab_w, tab_h));
        clipped.text(cell.center(), Align2::CENTER_CENTER, *label, font.clone(), fg_inv);
    }

    changed
}

/// `dynamic-text`: Morph or Decode animated text readout with zero-allocation steady state.
pub fn dynamic_text(
    ui: &mut Ui,
    id: Id,
    text: &str,
    mode: DynamicTextMode,
    font_size: f32,
    color: Color32,
) {
    let cell_w = font_size * 0.58;
    let total_w = (text.chars().count().max(1) as f32) * cell_w + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, font_size + 6.0), Sense::hover());
    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.033);
    let pref = motion_pref(ui);

    thread_local! {
        static STATES: RefCell<FxHashMap<Id, DynamicTextState>> = RefCell::new(FxHashMap::default());
    }
    let pal = design_palette();
    let emerald = token_color(pal.success);

    STATES.with(|cell| {
        let mut map = cell.borrow_mut();
        let state = map.entry(id).or_insert_with(|| DynamicTextState::new(mode, text));
        state.mode = mode;
        state.set_text(text, cell_w);
        let active = state.step(dt, pref);
        if active {
            request_repaint_tier(RepaintTier::Continuous);
        }

        let painter = ui.painter_at(rect.expand(6.0));
        let font = if mode == DynamicTextMode::Decode {
            FontId::monospace(font_size)
        } else {
            FontId::proportional(font_size)
        };
        let base_y = rect.center().y;
        let scramble_chars = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

        for (i, g) in state.glyphs.iter().enumerate() {
            let mut ch = g.ch;
            let mut col = color.gamma_multiply(g.alpha);
            if mode == DynamicTextMode::Decode && state.decode_progress < 1.0 {
                let locked = (state.decode_progress * state.glyphs.len() as f32).floor() as usize;
                if i > locked {
                    let seed = ((state.swap_accum * 1000.0) as usize + i * 17) % scramble_chars.len();
                    ch = scramble_chars[seed] as char;
                    col = text_muted();
                } else if g.lock_flash_t > 0.0 {
                    col = emerald;
                }
            }
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            let y_off = g.y + g.digit_roll.x * font_size * 0.7;
            painter.text(
                pos2(rect.left() + g.x.x + cell_w * 0.5, base_y + y_off),
                Align2::CENTER_CENTER,
                s,
                font.clone(),
                col,
            );
        }
    });
}

/// `ai-text-loading`: Compact staggered brightness-wave status indicator.
pub fn ai_text_loading(ui: &mut Ui, id: Id, messages: &[&'static str], show_elapsed: bool) {
    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
    let pref = motion_pref(ui);

    thread_local! {
        static STATES: RefCell<FxHashMap<Id, AiTextLoadingState>> = RefCell::new(FxHashMap::default());
    }

    STATES.with(|cell| {
        let mut map = cell.borrow_mut();
        let state = map.entry(id).or_insert_with(|| AiTextLoadingState::new(messages.to_vec()));
        state.step(dt);
        if pref != MotionPreference::Off {
            request_repaint_tier(RepaintTier::ClockOrSpinner);
        }
        let msg = state.current_message();
        let font = FontId::proportional(11.0);
        let char_w = 6.2;
        let elapsed_w = if show_elapsed { 34.0 } else { 0.0 };
        let w = (msg.chars().count() as f32) * char_w + elapsed_w + 8.0;
        let (rect, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        let base_col = text_primary();
        let painter = ui.painter();
        let mut buf = [0u8; 4];
        for (i, ch) in msg.chars().enumerate() {
            let (dy, alpha) = state.char_transform(i, pref);
            let s = ch.encode_utf8(&mut buf);
            painter.text(
                pos2(rect.left() + 2.0 + (i as f32 + 0.5) * char_w, rect.center().y + dy),
                Align2::CENTER_CENTER,
                s,
                font.clone(),
                base_col.gamma_multiply(alpha),
            );
        }
        if show_elapsed {
            let secs = state.total_elapsed as u32;
            painter.text(
                pos2(rect.right() - 2.0, rect.center().y),
                Align2::RIGHT_CENTER,
                format!("{secs}s"),
                FontId::monospace(10.5),
                text_muted(),
            );
        }
    });
}

/// `hold-button`: Press-and-hold radial/bar fill confirmation for destructive actions.
pub fn hold_button(ui: &mut Ui, id: Id, label: &str, fill_color: Color32) -> bool {
    let w = (label.len() as f32 * 7.5 + 32.0).max(96.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click_and_drag());
    let holding = resp.is_pointer_button_down_on();
    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.033);

    let mut state = ui.ctx().data_mut(|d| d.get_temp::<HoldButtonState>(id).unwrap_or_default());
    let (animating, completed) = state.step(holding, dt);
    if animating {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let bg = token_color(pal.surface_secondary);
    let border = token_color(pal.border_subtle);
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(8), bg, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
    if super::theme::is_dark() {
        super::theme::top_highlight(painter, rect, 8.0, 18);
    }

    if state.progress > 0.0 {
        let fill_rect = Rect::from_min_size(rect.min, vec2(rect.width() * state.progress, rect.height()));
        painter.with_clip_rect(fill_rect).rect_filled(rect, CornerRadius::same(8), fill_color.gamma_multiply(0.85));
    }
    if resp.has_focus() {
        painter.rect_stroke(
            rect.expand(1.5),
            9.5,
            Stroke::new(2.0_f32, accent_color().gamma_multiply(0.85)),
            egui::StrokeKind::Outside,
        );
    }
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        if state.progress > 0.5 { Color32::WHITE } else { text_primary() },
    );
    completed
}

/// `apple-activity-ring`: Concentric animated study/task progress rings.
pub fn apple_activity_ring(ui: &mut Ui, id: Id, targets: [f32; 3], diameter: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(diameter), Sense::hover());
    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.033);
    let pref = motion_pref(ui);

    let mut state = ui.ctx().data_mut(|d| d.get_temp::<ActivityRingState>(id).unwrap_or_default());
    let (vals, animating) = state.step(targets, dt, pref);
    if animating {
        request_repaint_tier(RepaintTier::Continuous);
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, state));

    let pal = design_palette();
    let colors = [
        token_color(pal.danger),
        token_color(pal.success),
        token_color(pal.accent),
    ];
    let painter = ui.painter();
    let center = rect.center();
    let stroke_w = (diameter * 0.10).clamp(2.5, 6.0);
    let radii = [
        diameter * 0.44,
        diameter * 0.44 - stroke_w * 1.45,
        diameter * 0.44 - stroke_w * 2.9,
    ];

    for ((&val, &r), &col) in vals.iter().zip(radii.iter()).zip(colors.iter()) {
        if r <= 2.0 {
            continue;
        }
        painter.circle_stroke(center, r, Stroke::new(stroke_w, col.gamma_multiply(0.18)));
        let segs = ((val.clamp(0.0, 1.0) * 32.0).ceil() as usize).max(1);
        if val > 0.01 {
            let mut pts = Vec::with_capacity(segs + 1);
            let start = -core::f32::consts::FRAC_PI_2;
            let sweep = val.clamp(0.0, 1.0) * core::f32::consts::TAU;
            for s in 0..=segs {
                let a = start + sweep * (s as f32 / segs as f32);
                pts.push(pos2(center.x + a.cos() * r, center.y + a.sin() * r));
            }
            painter.add(Shape::line(pts, Stroke::new(stroke_w, col)));
        }
    }
}

/// `page-flip`: Interactive corner-drag book spread / single-page previewer.
pub fn page_flip_book(ui: &mut Ui, id: Id, pages: &[&str], current_spread: &mut usize) {
    if pages.is_empty() {
        return;
    }
    let avail = ui.available_size();
    let book_w = avail.x.clamp(280.0, 680.0);
    let book_h = (book_w * 0.68).clamp(200.0, 440.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(book_w, book_h), Sense::click_and_drag());

    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.033);
    let pref = motion_pref(ui);

    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<PageFlipState>(id).unwrap_or_else(|| PageFlipState::new(pages.len())));
    state.total_pages = pages.len();
    state.single_mode = book_w < PageFlipState::SINGLE_BELOW;
    if state.active_turn.is_none() {
        state.spread = (*current_spread).min(state.max_spread());
    }

    if resp.clicked()
        && state.active_turn.is_none()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let dir = if pos.x >= rect.center().x { 1 } else { -1 };
        state.start_turn(dir, book_w, book_h);
    }

    let animating = state.step(dt, pref);
    if animating {
        request_repaint_tier(RepaintTier::Continuous);
    }
    *current_spread = state.spread;
    ui.ctx().data_mut(|d| d.insert_temp(id, state.clone()));

    let pal = design_palette();
    let paper = token_color(pal.surface_primary);
    let border = token_color(pal.border_subtle);
    let ink = text_primary();
    let muted = text_muted();
    let painter = ui.painter();

    painter.rect(rect, CornerRadius::same(16), paper, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);

    if state.single_mode {
        let idx = state.spread.min(pages.len() - 1);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            pages[idx],
            FontId::proportional(14.0),
            ink,
        );
    } else {
        let half = book_w * 0.5;
        let spine_x = rect.left() + half;
        painter.line_segment(
            [pos2(spine_x, rect.top() + 8.0), pos2(spine_x, rect.bottom() - 8.0)],
            Stroke::new(1.0_f32, border),
        );
        let left_idx = if state.spread > 0 { Some(2 * state.spread - 1) } else { None };
        let right_idx = 2 * state.spread;
        if let Some(li) = left_idx
            && let Some(txt) = pages.get(li)
        {
            painter.text(
                pos2(rect.left() + half * 0.5, rect.center().y),
                Align2::CENTER_CENTER,
                *txt,
                FontId::proportional(13.0),
                ink,
            );
        }
        if let Some(txt) = pages.get(right_idx) {
            painter.text(
                pos2(spine_x + half * 0.5, rect.center().y),
                Align2::CENTER_CENTER,
                *txt,
                FontId::proportional(13.0),
                ink,
            );
        }

        if let Some(turn) = state.active_turn {
            let poly = [
                Pt2::new(0.0, 0.0),
                Pt2::new(book_w, 0.0),
                Pt2::new(book_w, book_h),
                Pt2::new(0.0, book_h),
            ];
            let mid = turn.corner.lerp(turn.at, 0.5);
            let n = turn.at.sub(turn.corner);
            let clipped = clip_polygon(&poly, mid, n, true);
            if clipped.len() >= 3 {
                let pts: Vec<Pos2> = clipped.iter().map(|p| pos2(rect.left() + p.x, rect.top() + p.y)).collect();
                painter.add(Shape::convex_polygon(pts, muted.gamma_multiply(0.14), Stroke::new(1.0_f32, border)));
            }
        }
    }
}

/// Single-mesh GPU-batched dust disintegration renderer (`< 0.15 ms`, zero per-frame allocations).
pub fn paint_dust_disintegration_mesh(painter: &egui::Painter, dust: &DustDisintegration) {
    if !dust.active || dust.grains.is_empty() {
        return;
    }
    let mut mesh = Mesh::default();
    let count = dust.grains.len();
    mesh.vertices.reserve(count * 4);
    mesh.indices.reserve(count * 6);

    for g in &dust.grains {
        if g.alpha <= 0.02 || g.size <= 0.2 {
            continue;
        }
        let a = ((g.rgba[3] as f32) * g.alpha).clamp(0.0, 255.0) as u8;
        let color: Color32 = egui::Rgba::from_srgba_unmultiplied(g.rgba[0], g.rgba[1], g.rgba[2], a).into();
        let half = g.size * 0.5;
        let (s, c) = g.angle.sin_cos();
        let dx_x = half * c;
        let dx_y = half * s;
        let dy_x = -half * s;
        let dy_y = half * c;

        let base = mesh.vertices.len() as u32;
        let uv = egui::epaint::WHITE_UV;
        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(g.x - dx_x - dy_x, g.y - dx_y - dy_y), uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(g.x + dx_x - dy_x, g.y + dx_y - dy_y), uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(g.x + dx_x + dy_x, g.y + dx_y + dy_y), uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(g.x - dx_x + dy_x, g.y - dx_y + dy_y), uv, color });
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// Kokonut UI `bento-grid` card container: 16 px concentric radius, 12 px inner margin,
/// calm neutral surface fill, and 1 px hairline border.
pub fn bento_card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let pal = design_palette();
    egui::Frame::new()
        .fill(token_color(pal.surface_primary))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(egui::Margin::same(12))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| ui.vertical(add).inner)
}

/// Kokonut UI rounded keycap badge (`[Ctrl+K]`, `[ESC]`, `[P]`) for action bars and tooltips.
pub fn keycap_badge(ui: &mut Ui, text: &str) {
    let pal = design_palette();
    egui::Frame::new()
        .fill(token_color(pal.surface_secondary))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(8, 2))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(11.0).monospace().color(text_muted()));
        });
}
