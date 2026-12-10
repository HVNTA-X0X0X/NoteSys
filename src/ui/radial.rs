//! The quick-tool radial palette that opens at the pen tip.
//!
//! Eight tools sit around a ring. Hovering (or touching) a wedge highlights it; tapping selects
//! it and closes the palette. The geometry is pure and tested; `show` draws it as a Mica surface.

use egui::{Align2, Color32, Context, Id, Order, Pos2, Rect, Sense, Vec2};

use super::icons::{IconKind, paint_icon};
use super::state::{ActiveTool, NoteSysApp};
use super::theme::*;

pub const RADIAL_TOOLS: [(ActiveTool, IconKind, &str); 8] = [
    (ActiveTool::Pen, IconKind::Pen, "Pen"),
    (ActiveTool::Highlighter, IconKind::Highlighter, "Highlighter"),
    (ActiveTool::Eraser, IconKind::Eraser, "Eraser"),
    (ActiveTool::Lasso, IconKind::Lasso, "Lasso"),
    (ActiveTool::Shapes, IconKind::Shapes, "Shapes"),
    (ActiveTool::TextBox, IconKind::TextBox, "Text box"),
    (ActiveTool::LaserPointer, IconKind::Laser, "Laser pointer"),
    (ActiveTool::PanHand, IconKind::Hand, "Pan"),
];

pub const OUTER_R: f32 = 104.0;
pub const INNER_R: f32 = 36.0;

#[derive(Debug, Clone, Copy)]
pub struct RadialState {
    pub center: Pos2,
}

/// Which wedge `p` is over, or `None` inside the hub or outside the ring. Wedge 0 is centred
/// straight up and wedges run clockwise.
pub fn wedge_at(center: Pos2, p: Pos2, inner: f32, outer: f32, n: usize) -> Option<usize> {
    let d = p - center;
    let r = d.length();
    if r < inner || r > outer || n == 0 {
        return None;
    }
    // Angle clockwise from "up".
    let mut a = d.x.atan2(-d.y);
    if a < 0.0 {
        a += std::f32::consts::TAU;
    }
    let step = std::f32::consts::TAU / n as f32;
    Some((((a + step * 0.5) / step) as usize) % n)
}

/// Centre of wedge `i` at radius `r`.
pub fn wedge_center(center: Pos2, i: usize, r: f32, n: usize) -> Pos2 {
    let a = std::f32::consts::TAU * i as f32 / n as f32;
    center + Vec2::new(a.sin(), -a.cos()) * r
}

/// Keep the palette fully on screen when the pen is near an edge.
pub fn clamp_center(center: Pos2, screen: Rect) -> Pos2 {
    let m = OUTER_R + 8.0;
    Pos2::new(center.x.clamp(screen.left() + m, (screen.right() - m).max(screen.left() + m)), center.y.clamp(screen.top() + m, (screen.bottom() - m).max(screen.top() + m)))
}

pub fn show(ctx: &Context, app: &mut NoteSysApp) {
    let Some(state) = app.radial else { return };
    let id = Id::new("quick_tool_radial");
    let t = super::motion::popover_progress(ctx, id, true).clamp(0.0, 1.06);
    let center = clamp_center(state.center, ctx.screen_rect());
    let scale = 0.82 + 0.18 * t.min(1.0);
    let (inner, outer) = (INNER_R * scale, OUTER_R * scale);
    let n = RADIAL_TOOLS.len();

    // Selection follows the pen while it hovers, the pointer otherwise.
    let aim = if app.pen.in_range { app.pen.pos } else { ctx.input(|i| i.pointer.hover_pos()) };
    let hovered = aim.and_then(|p| wedge_at(center, p, inner, outer, n));
    let mut chosen: Option<usize> = None;
    let mut dismiss = ctx.input(|i| i.key_pressed(egui::Key::Escape));

    egui::Area::new(id).order(Order::Tooltip).fixed_pos(center - Vec2::splat(OUTER_R + 4.0)).show(ctx, |ui| {
        ui.set_opacity(t.min(1.0));
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat((OUTER_R + 4.0) * 2.0), Sense::click());
        let painter = ui.painter();
        let dark = is_dark();
        // Body: a circular Mica surface with a hub.
        super::surfaces::paint(painter, Rect::from_center_size(center, Vec2::splat(outer * 2.0)), outer, dark, super::surfaces::Elevation::Popover);
        painter.circle_filled(center, inner, fill_soft());
        for (i, (tool, icon, _)) in RADIAL_TOOLS.iter().enumerate() {
            let c = wedge_center(center, i, (inner + outer) * 0.5, n);
            let active = app.tools.active_tool == *tool;
            let hot = hovered == Some(i);
            let cell = Rect::from_center_size(c, Vec2::splat(40.0));
            if hot {
                painter.circle_filled(c, 24.0, accent_color());
            } else if active {
                painter.circle_filled(c, 24.0, toolbar_active_pill());
            }
            paint_icon(painter, cell.shrink(9.0), *icon, if hot { Color32::WHITE } else if active { accent_color() } else { icon_fg() });
        }
        // Hub: the label of what is aimed at (or the current tool).
        let label = hovered.map(|i| RADIAL_TOOLS[i].2).or_else(|| RADIAL_TOOLS.iter().find(|r| r.0 == app.tools.active_tool).map(|r| r.2)).unwrap_or("Tools");
        painter.text(center, Align2::CENTER_CENTER, label, egui::FontId::proportional(11.5), text_primary());
        if resp.clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            match wedge_at(center, p, inner, outer, n) {
                Some(i) => chosen = Some(i),
                None if (p - center).length() > outer => dismiss = true,
                None => {}
            }
        }
        let wheel_y = ctx.input(|i| i.raw_scroll_delta.y);
        if wheel_y.abs() > 1.0 {
            let acts = app.dial.on_rotate_deg(wheel_y * 0.25);
            app.apply_dial_actions(acts);
        }
        let _ = rect;
    });
    // Surface Dial property strip anchored directly beneath the radial ring
    let mut keep_for_dial = false;
    let dial_pos = clamp_center(center + Vec2::new(0.0, outer + 28.0), ctx.screen_rect());
    egui::Area::new(Id::new("radial_dial_strip"))
        .order(egui::Order::Foreground)
        .fixed_pos(dial_pos - Vec2::new(108.0, 16.0))
        .show(ctx, |ui| {
            super::surfaces::frame(ui, 12, super::surfaces::Elevation::Popover, egui::Margin::symmetric(8, 4), |ui| {
                ui.horizontal(|ui| {
                    let lbl = if app.dial.available {
                        format!("Dial: {}", app.dial.active_mode.label())
                    } else {
                        format!("Dial ({})", app.dial.active_mode.label())
                    };
                    if ui.small_button(lbl).clicked() {
                        let a = app.dial.cycle_mode();
                        app.apply_dial_actions(vec![a]);
                        keep_for_dial = true;
                    }
                    if ui.small_button("-").clicked() {
                        let acts = app.dial.on_rotate_deg(-10.0);
                        app.apply_dial_actions(acts);
                        keep_for_dial = true;
                    }
                    if ui.small_button("+").clicked() {
                        let acts = app.dial.on_rotate_deg(10.0);
                        app.apply_dial_actions(acts);
                        keep_for_dial = true;
                    }
                });
            });
        });
    if keep_for_dial {
        return;
    }
    // A tap anywhere outside the ring dismisses it.
    if ctx.input(|i| i.pointer.any_pressed())
        && let Some(p) = ctx.input(|i| i.pointer.interact_pos())
        && (p - center).length() > OUTER_R + 4.0
    {
        dismiss = true;
    }
    if let Some(i) = chosen {
        let tool = RADIAL_TOOLS[i].0;
        app.tools.lasso_return = None;
        app.tools.active_tool = tool;
        if matches!(tool, ActiveTool::Pen | ActiveTool::Highlighter) {
            app.tools.previous_pen_tool = tool;
        }
        app.radial = None;
    } else if dismiss {
        app.radial = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    const C: Pos2 = Pos2::new(200.0, 200.0);

    #[test]
    fn wedges_run_clockwise_from_straight_up() {
        let at = |dx: f32, dy: f32| wedge_at(C, pos2(C.x + dx, C.y + dy), INNER_R, OUTER_R, 8);
        assert_eq!(at(0.0, -70.0), Some(0), "up");
        assert_eq!(at(70.0, 0.0), Some(2), "right");
        assert_eq!(at(0.0, 70.0), Some(4), "down");
        assert_eq!(at(-70.0, 0.0), Some(6), "left");
        assert_eq!(at(50.0, -50.0), Some(1), "up-right");
        assert_eq!(at(-50.0, -50.0), Some(7), "up-left");
    }

    #[test]
    fn the_hub_and_the_outside_select_nothing() {
        assert_eq!(wedge_at(C, C, INNER_R, OUTER_R, 8), None);
        assert_eq!(wedge_at(C, pos2(C.x + 10.0, C.y), INNER_R, OUTER_R, 8), None);
        assert_eq!(wedge_at(C, pos2(C.x, C.y - 200.0), INNER_R, OUTER_R, 8), None);
        assert_eq!(wedge_at(C, pos2(1.0, 1.0), INNER_R, OUTER_R, 0), None);
    }

    #[test]
    fn every_wedge_centre_maps_back_to_its_own_wedge() {
        for i in 0..8 {
            let c = wedge_center(C, i, (INNER_R + OUTER_R) * 0.5, 8);
            assert_eq!(wedge_at(C, c, INNER_R, OUTER_R, 8), Some(i));
        }
        // The seam between two wedges belongs to exactly one of them, never none.
        for k in 0..360 {
            let a = (k as f32).to_radians();
            let p = C + vec2(a.sin(), -a.cos()) * 70.0;
            assert!(wedge_at(C, p, INNER_R, OUTER_R, 8).is_some(), "angle {k}");
        }
    }

    #[test]
    fn the_palette_stays_on_screen_near_edges() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        let c = clamp_center(pos2(2.0, 598.0), screen);
        assert!(c.x >= OUTER_R && c.y <= 600.0 - OUTER_R);
        assert_eq!(clamp_center(pos2(400.0, 300.0), screen), pos2(400.0, 300.0));
        // A screen smaller than the palette cannot panic.
        let tiny = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        let _ = clamp_center(pos2(50.0, 50.0), tiny);
    }

    #[test]
    fn the_palette_offers_the_everyday_tools_once_each() {
        for (i, a) in RADIAL_TOOLS.iter().enumerate() {
            assert!(!RADIAL_TOOLS[i + 1..].iter().any(|b| b.0 == a.0), "{:?} listed twice", a.0);
        }
        assert!(RADIAL_TOOLS.iter().any(|r| r.0 == ActiveTool::Eraser) && RADIAL_TOOLS.iter().any(|r| r.0 == ActiveTool::Lasso));
    }
}
