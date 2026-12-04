//! Settings > Stylus > Stylus & AES 2.0 Calibration.
//!
//! One page to see what the pen is really sending and to set how the app reacts to it:
//!
//! * live telemetry: pressure at the digitizer's resolution, tilt, rotation, report rate and a
//!   lamp for every switch the pen can send, so a button that does nothing can be diagnosed;
//! * a test pad that draws with the real pressure curve;
//! * the pressure response curve, including a draggable custom Bezier;
//! * the two side buttons: which physical signal each reads (with "detect" learning), and what
//!   hold, click and double-click do;
//! * the eraser end, palm rejection mode and prediction.

use egui::{Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::engine::input::PressureCurve;
use crate::engine::pen::{ButtonSource, PalmMode, PenAction, PenPhase, PenPhysical, PressureResponse, bezier_ease, pressure_levels};

use super::icons::{IconKind, menu_row, paint_icon};
use super::state::NoteSysApp;
use super::theme::*;
use super::widgets::{group, row, segmented, switch};

/// One stroke on the test pad, positions relative to the pad's top-left.
#[derive(Debug, Clone, Default)]
pub struct PadStroke {
    pub pts: Vec<(Vec2, f32)>,
}

#[derive(Debug, Default)]
pub struct CalibrationState {
    /// Which logical button (0 or 1) is waiting to learn its physical source.
    pub learning: Option<usize>,
    pub pad: Vec<PadStroke>,
    /// Bezier handle being dragged (0 or 1).
    pub dragging: Option<usize>,
    prev_physical: PenPhysical,
}

/// The first switch that went down between `prev` and `now`.
pub fn learn_source(prev: &PenPhysical, now: &PenPhysical) -> Option<ButtonSource> {
    ButtonSource::ALL.into_iter().find(|s| s.pressed(now) && !s.pressed(prev))
}

/// Which Bezier handle (0 = first, 1 = second) is within `radius` of `pos` in a graph `rect`.
pub fn bezier_handle_at(b: [f32; 4], rect: Rect, pos: Pos2, radius: f32) -> Option<usize> {
    let to = |x: f32, y: f32| Pos2::new(rect.left() + x * rect.width(), rect.bottom() - y * rect.height());
    [to(b[0], b[1]), to(b[2], b[3])]
        .into_iter()
        .enumerate()
        .map(|(i, h)| (i, h.distance(pos)))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Position in a graph rect as curve coordinates, clamped to 0..=1 on both axes.
pub fn graph_to_curve(rect: Rect, pos: Pos2) -> (f32, f32) {
    (((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0), ((rect.bottom() - pos.y) / rect.height()).clamp(0.0, 1.0))
}

/// A human description of the digitizer's pressure resolution.
pub fn resolution_label(max: u32) -> String {
    match max {
        0 => "No native pen data yet. Touch the pen to the screen.".to_owned(),
        1024 => "1024 levels (Windows-normalised; the device's own resolution is not exposed)".to_owned(),
        m if m >= 4000 => format!("{} levels (Wacom AES 2.0 class)", pressure_levels(m)),
        m => format!("{} levels", pressure_levels(m)),
    }
}

pub fn action_icon(a: PenAction) -> IconKind {
    match a {
        PenAction::MomentaryStrokeEraser | PenAction::MomentaryPointEraser => IconKind::Eraser,
        PenAction::SmartLasso => IconKind::Lasso,
        PenAction::PanHand => IconKind::Hand,
        PenAction::ToggleLastTool => IconKind::Swap,
        PenAction::CycleFavoriteColors => IconKind::Palette,
        PenAction::QuickToolRadial => IconKind::Radial,
        PenAction::LaserPointer => IconKind::Laser,
        PenAction::Undo => IconKind::Undo,
        PenAction::Disabled => IconKind::Close,
    }
}

/// Collect pad strokes from this frame's pen points (or the pointer when no native pen is there).
fn feed_pad(ui: &Ui, app: &mut NoteSysApp, pad: Rect) {
    let hover_hit = |p: Pos2| pad.contains(p);
    if app.pen.native_seen {
        for p in app.pen_points.clone() {
            match p.phase {
                PenPhase::Down if hover_hit(p.pos) => app.calib.pad.push(PadStroke { pts: vec![(p.pos - pad.min, p.pressure)] }),
                PenPhase::Move if hover_hit(p.pos) => {
                    if let Some(s) = app.calib.pad.last_mut() {
                        s.pts.push((p.pos - pad.min, p.pressure));
                    }
                }
                _ => {}
            }
        }
    } else {
        // Mouse fallback so the pad still works without a pen.
        let (down, pressed, pos) = ui.input(|i| (i.pointer.primary_down(), i.pointer.primary_pressed(), i.pointer.interact_pos()));
        if let Some(p) = pos
            && down
            && hover_hit(p)
        {
            if pressed {
                app.calib.pad.push(PadStroke::default());
            }
            if let Some(s) = app.calib.pad.last_mut() {
                s.pts.push((p - pad.min, 0.5));
            }
        }
    }
    if app.calib.pad.len() > 60 {
        app.calib.pad.remove(0);
    }
}

fn lamp(ui: &mut Ui, label: &str, on: bool) {
    let font = FontId::proportional(11.5);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, text_primary());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 28.0, 24.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 12, if on { accent_color().gamma_multiply(0.18) } else { fill_soft() });
    p.rect_stroke(rect, 12, Stroke::new(1.0_f32, if on { accent_color() } else { Color32::TRANSPARENT }), StrokeKind::Inside);
    p.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 4.0, if on { accent_color() } else { text_muted() });
    p.galley(Pos2::new(rect.left() + 22.0, rect.center().y - galley.size().y * 0.5), galley, if on { text_primary() } else { text_secondary() });
}

fn action_combo(ui: &mut Ui, id: Id, current: &mut PenAction, momentary_only: bool) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).width(210.0).selected_text(RichText::new(current.label()).size(13.0)).show_ui(ui, |ui| {
        for a in PenAction::ALL {
            if momentary_only && !(a.is_momentary() || a == PenAction::Disabled) {
                continue;
            }
            if menu_row(ui, action_icon(a), a.label()).clicked() && *current != a {
                *current = a;
                changed = true;
                ui.close_menu();
            }
        }
    });
    changed
}

fn telemetry_card(ui: &mut Ui, app: &NoteSysApp) {
    let t = &app.pen.telemetry;
    let ph = t.physical;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        lamp(ui, "In range", ph.in_range);
        lamp(ui, "Touching", ph.in_contact);
        lamp(ui, "Barrel", ph.barrel);
        lamp(ui, "Eraser switch", ph.eraser_flag);
        lamp(ui, "Right-click", ph.second_button);
        lamp(ui, "Middle-click", ph.third_button);
        lamp(ui, "Eraser end", ph.inverted);
    });
    ui.add_space(8.0);
    // Pressure bar.
    let max = t.pressure_max.max(1);
    let frac = t.pressure_raw as f32 / max as f32;
    let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(bar, 10, fill_control());
    if frac > 0.0 {
        p.rect_filled(Rect::from_min_size(bar.min, Vec2::new((bar.width() * frac).max(10.0), bar.height())), 10, accent_color());
    }
    p.text(bar.center(), Align2::CENTER_CENTER, format!("{} / {}", t.pressure_raw, t.pressure_max), FontId::proportional(11.5), if frac > 0.5 { Color32::WHITE } else { text_primary() });
    ui.add_space(4.0);
    ui.label(RichText::new(resolution_label(t.pressure_max)).size(11.5).color(text_secondary()));
    if t.max_seen > 0 {
        ui.label(RichText::new(format!("Highest level reached: {} of {}", t.max_seen, t.pressure_max)).size(11.5).color(text_muted()));
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        // Tilt dial: the dot is the pen's lean, the ring is 60 degrees.
        let (dial, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
        let p = ui.painter();
        p.circle_stroke(dial.center(), 30.0, Stroke::new(1.0_f32, border_subtle()));
        p.circle_stroke(dial.center(), 15.0, Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
        p.hline(dial.left() + 2.0..=dial.right() - 2.0, dial.center().y, Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
        p.vline(dial.center().x, dial.top() + 2.0..=dial.bottom() - 2.0, Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.6)));
        let k = 30.0 / crate::engine::pen::MAX_TILT_DEG;
        let dot = dial.center() + Vec2::new(t.tilt_deg[0], t.tilt_deg[1]).clamp(Vec2::splat(-60.0), Vec2::splat(60.0)) * k;
        p.circle_filled(dot, 4.0, accent_color());
        ui.vertical(|ui| {
            ui.label(RichText::new(format!("Tilt  X {:+.0}\u{b0}   Y {:+.0}\u{b0}", t.tilt_deg[0], t.tilt_deg[1])).size(12.5));
            ui.label(RichText::new(format!("Rotation  {:.0}\u{b0}", t.rotation_deg)).size(12.5));
            ui.label(RichText::new(format!("Reports  {:.0} Hz   ({} per frame)", t.report_rate_hz(), t.last_batch)).size(12.5));
        });
    });
}

fn test_pad(ui: &mut Ui, app: &mut NoteSysApp) {
    let (pad, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 150.0), Sense::hover());
    feed_pad(ui, app, pad);
    let p = ui.painter().with_clip_rect(pad);
    super::preview::paint_preview_paper(&p, pad, crate::model::document::PaperTheme::White, 12);
    for s in &app.calib.pad {
        for w in s.pts.windows(2) {
            let width = 0.8 + w[1].1 * 5.5;
            p.line_segment([pad.min + w[0].0, pad.min + w[1].0], Stroke::new(width, Color32::from_rgb(28, 30, 40)));
        }
        if s.pts.len() == 1 {
            p.circle_filled(pad.min + s.pts[0].0, 1.5 + s.pts[0].1 * 3.0, Color32::from_rgb(28, 30, 40));
        }
    }
    // Hover reticle on the pad.
    if app.pen.in_range
        && !app.pen.in_contact
        && let Some(pos) = app.pen.pos
        && pad.contains(pos)
    {
        p.circle_stroke(pos, 6.0, Stroke::new(1.5_f32, accent_color()));
        p.circle_filled(pos, 1.5, accent_color());
    }
    if app.calib.pad.is_empty() {
        p.text(pad.center(), Align2::CENTER_CENTER, "Write here to test pressure, tilt and your buttons", FontId::proportional(12.5), Color32::from_gray(150));
    }
}

fn curve_editor(ui: &mut Ui, app: &mut NoteSysApp) {
    let size = 176.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click_and_drag());
    let p = ui.painter();
    p.rect_filled(rect, 12, fill_soft());
    for k in 1..4 {
        let f = k as f32 / 4.0;
        p.hline(rect.left()..=rect.right(), rect.bottom() - f * rect.height(), Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.5)));
        p.vline(rect.left() + f * rect.width(), rect.top()..=rect.bottom(), Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.5)));
    }
    let response = PressureResponse { curve: app.tools.pressure_curve, bezier: app.tools.pressure_bezier, enabled: app.tools.pressure_enabled };
    let to = |x: f32, y: f32| Pos2::new(rect.left() + x * rect.width(), rect.bottom() - y * rect.height());
    let pts: Vec<Pos2> = response.sample(48).iter().enumerate().map(|(i, y)| to(i as f32 / 48.0, *y)).collect();
    p.add(egui::Shape::line(pts, Stroke::new(2.0_f32, accent_color())));
    // Live position on the curve.
    let raw = crate::engine::pen::pressure_norm(app.pen.telemetry.pressure_raw, app.pen.telemetry.pressure_max.max(1));
    if app.pen.in_contact || raw > 0.0 {
        p.circle_filled(to(raw, response.apply(raw)), 4.5, ACCENT_DANGER);
    }
    // Bezier handles when the curve is Custom.
    if app.tools.pressure_curve == PressureCurve::Custom && app.tools.pressure_enabled {
        let b = app.tools.pressure_bezier;
        for (a, h) in [(to(0.0, 0.0), to(b[0], b[1])), (to(1.0, 1.0), to(b[2], b[3]))] {
            p.line_segment([a, h], Stroke::new(1.0_f32, text_muted()));
            p.circle_filled(h, 6.0, Color32::WHITE);
            p.circle_stroke(h, 6.0, Stroke::new(2.0_f32, accent_color()));
        }
        if resp.drag_started()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            app.calib.dragging = bezier_handle_at(b, rect, pos, 14.0);
        }
        if resp.dragged()
            && let (Some(i), Some(pos)) = (app.calib.dragging, resp.interact_pointer_pos())
        {
            let (x, y) = graph_to_curve(rect, pos);
            app.tools.pressure_bezier[i * 2] = x;
            app.tools.pressure_bezier[i * 2 + 1] = y;
        }
        if resp.drag_stopped() {
            app.calib.dragging = None;
        }
    }
    let _ = bezier_ease;
}

pub fn page(ui: &mut Ui, app: &mut NoteSysApp) {
    // Detect-learning: the next switch that goes down is assigned to the button being learned.
    if let Some(slot) = app.calib.learning {
        let now = app.pen.telemetry.physical;
        if let Some(src) = learn_source(&app.calib.prev_physical, &now) {
            let mut cfg = app.pen.cfg;
            cfg.barrel.sources[slot] = src;
            app.pen.set_config(cfg);
            app.calib.learning = None;
        }
    }
    app.calib.prev_physical = app.pen.telemetry.physical;
    if app.pen.in_range || app.calib.learning.is_some() {
        ui.ctx().request_repaint();
    }

    group(ui, "Live telemetry", "What the digitizer is sending right now.", |ui| {
        ui.add_space(8.0);
        telemetry_card(ui, app);
        ui.add_space(8.0);
    });

    group(ui, "Test pad", "Draws with your pressure curve. Hold a side button to test it.", |ui| {
        ui.add_space(8.0);
        test_pad(ui, app);
        ui.add_space(4.0);
        if super::icons::pill_button(ui, Some(IconKind::Trash), "Clear", None, fill_control(), text_primary()).clicked() {
            app.calib.pad.clear();
        }
        ui.add_space(8.0);
    });

    group(ui, "Pressure response", "Soft reacts to a light touch, Firm needs more force. Custom lets you drag the curve.", |ui| {
        row(ui, true, "Pressure sensitivity", |ui| {
            switch(ui, &mut app.tools.pressure_enabled);
        });
        row(ui, false, "Curve", |ui| {
            let mut c = app.tools.pressure_curve;
            if segmented(ui, &mut c, &[(PressureCurve::Soft, "Soft"), (PressureCurve::Linear, "Linear"), (PressureCurve::Firm, "Firm"), (PressureCurve::Custom, "Custom")]) {
                app.tools.pressure_curve = c;
            }
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            curve_editor(ui, app);
            ui.vertical(|ui| {
                ui.label(RichText::new("Tilt shading").size(12.0).color(text_muted()));
                ui.add(super::widgets::LiquidSlider::new(&mut app.tools.tilt_sensitivity, 0.0..=1.0).show_value(false));
                if app.tools.pressure_curve == PressureCurve::Custom
                    && super::icons::pill_button(ui, Some(IconKind::Undo), "Reset curve", None, fill_control(), text_primary()).clicked()
                {
                    app.tools.pressure_bezier = crate::engine::pen::DEFAULT_BEZIER;
                }
            });
        });
        ui.add_space(8.0);
    });

    let mut cfg = app.pen.cfg;
    for (i, title) in ["Button 1  \u{2022}  lower barrel", "Button 2  \u{2022}  upper barrel"].into_iter().enumerate() {
        group(ui, title, if i == 0 { "Hold works while touching or hovering." } else { "Click opens the radial palette; hold draws a lasso." }, |ui| {
            row(ui, true, "Reads", |ui| {
                let learning = app.calib.learning == Some(i);
                if super::icons::pill_button(ui, None, if learning { "Press the button\u{2026}" } else { "Detect" }, None, if learning { accent_color() } else { fill_control() }, if learning { Color32::WHITE } else { text_primary() }).clicked() {
                    app.calib.learning = if learning { None } else { Some(i) };
                }
                egui::ComboBox::from_id_salt(("btn_src", i)).selected_text(cfg.barrel.sources[i].label()).show_ui(ui, |ui| {
                    for s in ButtonSource::ALL {
                        ui.selectable_value(&mut cfg.barrel.sources[i], s, s.label());
                    }
                });
            });
            row(ui, false, "Press and hold", |ui| {
                action_combo(ui, Id::new(("btn_hold", i)), &mut cfg.barrel.buttons[i].hold, true);
            });
            row(ui, false, "Click", |ui| {
                action_combo(ui, Id::new(("btn_click", i)), &mut cfg.barrel.buttons[i].click, false);
            });
            row(ui, false, "Double-click", |ui| {
                action_combo(ui, Id::new(("btn_dbl", i)), &mut cfg.barrel.buttons[i].double, false);
            });
        });
    }
    group(ui, "Eraser end & timing", "", |ui| {
        row(ui, true, "Eraser end", |ui| {
            action_combo(ui, Id::new("eraser_end"), &mut cfg.barrel.eraser_end, true);
        });
        row(ui, false, "Clicks only while hovering", |ui| {
            switch(ui, &mut cfg.barrel.click_requires_hover);
        });
        row(ui, false, "Hold delay", |ui| {
            let mut v = cfg.barrel.hold_delay_ms as f32;
            if ui.add(super::widgets::LiquidSlider::new(&mut v, 100.0..=600.0).suffix(" ms").fixed_decimals(0)).changed() {
                cfg.barrel.hold_delay_ms = v as f64;
            }
        });
        row(ui, false, "Double-click window", |ui| {
            let mut v = cfg.barrel.double_ms as f32;
            if ui.add(super::widgets::LiquidSlider::new(&mut v, 150.0..=600.0).suffix(" ms").fixed_decimals(0)).changed() {
                cfg.barrel.double_ms = v as f64;
            }
        });
    });
    group(ui, "Palm rejection & ink", "Strict ignores a single finger beside a hovering pen but still allows a two-finger pinch.", |ui| {
        row(ui, true, "Touch while writing", |ui| {
            segmented(ui, &mut cfg.palm, &[(PalmMode::Off, "Allow"), (PalmMode::Contact, "Writing"), (PalmMode::Strict, "Strict")]);
        });
        row(ui, false, "Ink prediction", |ui| {
            ui.add(super::widgets::LiquidSlider::new(&mut cfg.predict_ms, 0.0..=16.0).suffix(" ms").fixed_decimals(0));
        });
    });
    if cfg != app.pen.cfg {
        // Strict and Contact modes also make fingers stop writing, as the older switch did.
        app.tools.strict_palm_rejection = cfg.palm != PalmMode::Off;
        app.pen.set_config(cfg);
    }
    let _ = (paint_icon as fn(&egui::Painter, Rect, IconKind, Color32), CornerRadius::same(0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn learning_picks_the_first_newly_pressed_switch() {
        let none = PenPhysical { in_range: true, ..Default::default() };
        let barrel = PenPhysical { in_range: true, barrel: true, ..Default::default() };
        assert_eq!(learn_source(&none, &barrel), Some(ButtonSource::Barrel));
        // A switch that was already down is not "new".
        assert_eq!(learn_source(&barrel, &barrel), None);
        let right = PenPhysical { in_range: true, second_button: true, ..Default::default() };
        assert_eq!(learn_source(&none, &right), Some(ButtonSource::SecondButton));
        let eraser = PenPhysical { in_range: true, barrel: true, eraser_flag: true, ..Default::default() };
        assert_eq!(learn_source(&barrel, &eraser), Some(ButtonSource::EraserFlag), "the newly added switch wins");
        assert_eq!(learn_source(&none, &none), None);
    }

    #[test]
    fn bezier_handles_are_hit_by_distance_and_nearest_wins() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        let b = [0.2, 0.8, 0.8, 0.2];
        // Handle 0 at (20, 20) screen, handle 1 at (80, 80).
        assert_eq!(bezier_handle_at(b, rect, pos2(21.0, 21.0), 10.0), Some(0));
        assert_eq!(bezier_handle_at(b, rect, pos2(79.0, 82.0), 10.0), Some(1));
        assert_eq!(bezier_handle_at(b, rect, pos2(50.0, 50.0), 10.0), None);
        // Overlapping handles: the closer one is chosen.
        let both = [0.5, 0.5, 0.52, 0.5];
        assert_eq!(bezier_handle_at(both, rect, pos2(52.0, 50.0), 10.0), Some(1));
    }

    #[test]
    fn graph_coordinates_are_clamped_and_y_points_up() {
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 100.0));
        assert_eq!(graph_to_curve(rect, pos2(10.0, 110.0)), (0.0, 0.0), "bottom-left is the origin");
        assert_eq!(graph_to_curve(rect, pos2(110.0, 10.0)), (1.0, 1.0));
        assert_eq!(graph_to_curve(rect, pos2(-50.0, 500.0)), (0.0, 0.0));
        assert_eq!(graph_to_curve(rect, pos2(60.0, 60.0)), (0.5, 0.5));
    }

    #[test]
    fn resolution_is_described_honestly() {
        assert!(resolution_label(0).contains("No native pen"));
        assert!(resolution_label(4095).contains("4096"));
        assert!(resolution_label(1024).contains("Windows-normalised"), "the 1024 fallback is not passed off as 4096");
        assert_eq!(resolution_label(255), "256 levels");
    }

    #[test]
    fn every_action_has_an_icon_and_a_label() {
        for a in PenAction::ALL {
            assert!(!a.label().is_empty());
            let _ = action_icon(a);
        }
        assert_eq!(action_icon(PenAction::MomentaryStrokeEraser), IconKind::Eraser);
        assert_eq!(action_icon(PenAction::Disabled), IconKind::Close);
    }
}
