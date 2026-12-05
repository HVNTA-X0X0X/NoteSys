//! Live on-canvas drafting instruments: interactive Compass (pivot needle + adjustable radius +
//! live arc ink emission) and 30-60-90 / 45-45-90 Set Squares (translucent triangles with mm ticks
//! and bevel-edge pen snapping).

use egui::{Color32, FontId, Pos2, Rect, Sense, Shape as EguiShape, Stroke as EguiStroke, Ui, Vec2};

use crate::model::ink::{PenTool, Stroke, StrokeSample};
use crate::ui::state::NoteSysApp;
use crate::ui::theme::accent_color;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetSquareKind {
    /// 30° / 60° / 90° triangle
    Deg30_60_90,
    /// 45° / 45° / 90° isosceles triangle
    Deg45_45_90,
}

#[derive(Clone, Debug)]
pub struct CompassState {
    pub active: bool,
    pub pivot_mm: (f32, f32),
    pub radius_mm: f32,
    pub angle_rad: f32,
    pub drawing_arc: bool,
    pub arc_points_mm: Vec<(f32, f32)>,
}

impl Default for CompassState {
    fn default() -> Self {
        Self {
            active: false,
            pivot_mm: (105.0, 120.0),
            radius_mm: 32.0,
            angle_rad: 0.0,
            drawing_arc: false,
            arc_points_mm: Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SetSquareState {
    pub active: bool,
    pub kind: SetSquareKind,
    pub origin_mm: (f32, f32),
    pub angle_rad: f32,
    pub leg_mm: f32,
}

impl Default for SetSquareState {
    fn default() -> Self {
        Self {
            active: false,
            kind: SetSquareKind::Deg30_60_90,
            origin_mm: (85.0, 150.0),
            angle_rad: 0.0,
            leg_mm: 75.0,
        }
    }
}

impl SetSquareState {
    /// Returns the three triangle vertices `[right_angle, base_end, height_end]` in page mm.
    pub fn vertices_mm(&self) -> [(f32, f32); 3] {
        let base_len = self.leg_mm;
        let height_len = match self.kind {
            SetSquareKind::Deg45_45_90 => self.leg_mm,
            SetSquareKind::Deg30_60_90 => self.leg_mm * 1.732_050_8,
        };
        let (s, c) = self.angle_rad.sin_cos();
        let (ox, oy) = self.origin_mm;
        let p0 = (ox, oy);
        let p1 = (ox + base_len * c, oy + base_len * s);
        let p2 = (ox + height_len * s, oy - height_len * c);
        [p0, p1, p2]
    }

    /// Snap a pen coordinate `(x_mm, y_mm)` to the closest triangle edge when within `thresh_mm`.
    pub fn snap_point_mm(&self, pt: (f32, f32), thresh_mm: f32) -> (f32, f32) {
        if !self.active {
            return pt;
        }
        let v = self.vertices_mm();
        let edges = [(v[0], v[1]), (v[1], v[2]), (v[2], v[0])];
        let mut best = pt;
        let mut best_d = thresh_mm;
        for (a, b) in edges {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len2 = dx * dx + dy * dy;
            if len2 < 1e-6 { continue; }
            let t = (((pt.0 - a.0) * dx + (pt.1 - a.1) * dy) / len2).clamp(0.0, 1.0);
            let proj = (a.0 + t * dx, a.1 + t * dy);
            let (pdx, pdy) = (pt.0 - proj.0, pt.1 - proj.1);
            let d = (pdx * pdx + pdy * pdy).sqrt();
            if d < best_d {
                best_d = d;
                best = proj;
            }
        }
        best
    }
}

/// Draw interactive Compass & Set Square drafting instruments over the active page and handle drags.
pub fn show_drafting_instruments(
    ui: &mut Ui,
    app: &mut NoteSysApp,
    doc_idx: usize,
    page_idx: usize,
    page_rect: Rect,
    px_per_mm: f32,
) {
    let to_screen = |mm: (f32, f32)| -> Pos2 {
        Pos2::new(page_rect.left() + mm.0 * px_per_mm, page_rect.top() + mm.1 * px_per_mm)
    };
    let to_mm = |p: Pos2| -> (f32, f32) {
        ((p.x - page_rect.left()) / px_per_mm.max(0.01), (p.y - page_rect.top()) / px_per_mm.max(0.01))
    };

    // 1. Live Set Square
    if app.set_square.active {
        let pts_mm = app.set_square.vertices_mm();
        let pts_px: Vec<Pos2> = pts_mm.iter().copied().map(to_screen).collect();
        let ac = accent_color();
        let painter = ui.painter();
        painter.add(EguiShape::convex_polygon(
            pts_px.clone(),
            Color32::from_rgba_unmultiplied(ac.r(), ac.g(), ac.b(), 26),
            EguiStroke::new(1.5_f32, Color32::from_rgba_unmultiplied(ac.r(), ac.g(), ac.b(), 190)),
        ));
        // Ruler ticks along base edge p0 -> p1
        let (dpx, dpy) = (pts_px[1].x - pts_px[0].x, pts_px[1].y - pts_px[0].y);
        let len_px = (dpx * dpx + dpy * dpy).sqrt().max(1.0);
        let (ux, uy) = (dpx / len_px, dpy / len_px);
        let (nx, ny) = (uy, -ux);
        let (tmx, tmy) = (pts_mm[1].0 - pts_mm[0].0, pts_mm[1].1 - pts_mm[0].1);
        let total_mm = (tmx * tmx + tmy * tmy).sqrt().floor() as i32;
        for mm in (0..=total_mm).step_by(5) {
            let dist_px = mm as f32 * px_per_mm;
            let tick_len = if mm % 10 == 0 { 9.0 } else { 5.0 };
            let base = Pos2::new(pts_px[0].x + ux * dist_px, pts_px[0].y + uy * dist_px);
            painter.line_segment([base, Pos2::new(base.x + nx * tick_len, base.y + ny * tick_len)], EguiStroke::new(1.0_f32, ac));
        }

        // Move handle at centroid
        let centroid = Pos2::new(
            (pts_px[0].x + pts_px[1].x + pts_px[2].x) / 3.0,
            (pts_px[0].y + pts_px[1].y + pts_px[2].y) / 3.0,
        );
        let move_rect = Rect::from_center_size(centroid, Vec2::splat(24.0));
        let move_resp = ui.interact(move_rect, ui.id().with("setsquare_move"), Sense::drag());
        painter.circle(centroid, 10.0, Color32::from_rgba_unmultiplied(24, 26, 34, 180), EguiStroke::new(1.4_f32, ac));
        if move_resp.dragged() {
            let d = move_resp.drag_delta();
            app.set_square.origin_mm.0 += d.x / px_per_mm;
            app.set_square.origin_mm.1 += d.y / px_per_mm;
        }

        // Rotate handle at base end p1
        let rot_rect = Rect::from_center_size(pts_px[1], Vec2::splat(22.0));
        let rot_resp = ui.interact(rot_rect, ui.id().with("setsquare_rot"), Sense::drag());
        painter.circle_filled(pts_px[1], 6.0, ac);
        if rot_resp.dragged()
            && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
        {
            let pm = to_mm(pos);
            let (ox, oy) = app.set_square.origin_mm;
            app.set_square.angle_rad = (pm.1 - oy).atan2(pm.0 - ox);
            let (ldx, ldy) = (pm.0 - ox, pm.1 - oy);
            app.set_square.leg_mm = (ldx * ldx + ldy * ldy).sqrt().clamp(25.0, 220.0);
        }
        let deg = (app.set_square.angle_rad.to_degrees().rem_euclid(360.0)).round();
        painter.text(
            centroid + Vec2::new(0.0, 18.0),
            egui::Align2::CENTER_TOP,
            format!("{} · {deg}°", if app.set_square.kind == SetSquareKind::Deg30_60_90 { "30-60-90" } else { "45-45-90" }),
            FontId::proportional(11.0),
            ac,
        );
    }

    // 2. Live Compass
    if app.compass.active {
        let pivot = to_screen(app.compass.pivot_mm);
        let r_px = app.compass.radius_mm * px_per_mm;
        let tip = Pos2::new(
            pivot.x + r_px * app.compass.angle_rad.cos(),
            pivot.y + r_px * app.compass.angle_rad.sin(),
        );
        let ac = accent_color();
        let painter = ui.painter();

        painter.circle_stroke(pivot, r_px, EguiStroke::new(1.0_f32, Color32::from_rgba_unmultiplied(ac.r(), ac.g(), ac.b(), 70)));
        painter.line_segment([pivot, tip], EguiStroke::new(2.0_f32, ac));
        painter.text(
            Pos2::new((pivot.x + tip.x) * 0.5, (pivot.y + tip.y) * 0.5 - 12.0),
            egui::Align2::CENTER_BOTTOM,
            format!("r = {:.1} mm", app.compass.radius_mm),
            FontId::proportional(11.5),
            ac,
        );

        // Pivot drag handle
        let piv_resp = ui.interact(Rect::from_center_size(pivot, Vec2::splat(22.0)), ui.id().with("compass_pivot"), Sense::drag());
        painter.circle(pivot, 6.0, Color32::WHITE, EguiStroke::new(1.6_f32, ac));
        if piv_resp.dragged() {
            let d = piv_resp.drag_delta();
            app.compass.pivot_mm.0 += d.x / px_per_mm;
            app.compass.pivot_mm.1 += d.y / px_per_mm;
        }

        // Drawing sweep handle on pencil tip
        let tip_resp = ui.interact(Rect::from_center_size(tip, Vec2::splat(24.0)), ui.id().with("compass_tip"), Sense::drag());
        painter.circle_filled(tip, 7.0, ac);
        if tip_resp.dragged()
            && let Some(pos) = ui.input(|i| i.pointer.latest_pos())
        {
            let m = to_mm(pos);
            let (px, py) = app.compass.pivot_mm;
            let angle = (m.1 - py).atan2(m.0 - px);
            if ui.input(|i| i.modifiers.shift) {
                let (rdx, rdy) = (m.0 - px, m.1 - py);
                app.compass.radius_mm = (rdx * rdx + rdy * rdy).sqrt().clamp(4.0, 200.0);
            } else {
                app.compass.drawing_arc = true;
                app.compass.angle_rad = angle;
                let pt = (px + app.compass.radius_mm * angle.cos(), py + app.compass.radius_mm * angle.sin());
                app.compass.arc_points_mm.push(pt);
                if app.compass.arc_points_mm.len() >= 2 {
                    let pts_px: Vec<Pos2> = app.compass.arc_points_mm.iter().copied().map(to_screen).collect();
                    painter.add(EguiShape::line(pts_px, EguiStroke::new(2.0_f32, ac)));
                }
            }
        }
        if tip_resp.drag_stopped() && app.compass.drawing_arc {
            app.compass.drawing_arc = false;
            let pts = std::mem::take(&mut app.compass.arc_points_mm);
            if pts.len() >= 2 {
                let c = app.tools.active_pen_color();
                let w = app.tools.active_pen_width().max(0.45);
                let samples: Vec<StrokeSample> = pts.into_iter().map(|(x, y)| StrokeSample { x, y, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }).collect();
                let mut stroke = Stroke::new(PenTool::BallpointPen, c, w, samples);
                stroke.layer_id = app.open_docs[doc_idx].notebook.active_layer_id;
                app.open_docs[doc_idx].push_undo_snapshot(page_idx);
                app.open_docs[doc_idx].notebook.pages[page_idx].strokes.push(stroke);
                app.open_docs[doc_idx].notebook.pages[page_idx].bump_ink();
                app.open_docs[doc_idx].dirty = true;
            }
        }
    }
}
