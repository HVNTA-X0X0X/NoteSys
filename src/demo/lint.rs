//! Layout checks for the bars and menus: the mistakes a designer would screenshot and send back.
//!
//! egui records the rectangle of every widget it lays out. After a frame has been drawn these checks
//! read those rectangles for one layer (a floating bar, a panel) and report, in words:
//!
//! * **clipped**: a control that is not fully inside its bar;
//! * **off the centre line**: a control whose centre is more than a pixel from the row's centre
//!   line (the bug where a 38 pt icon button hung lower than the checkbox beside it);
//! * **overlap**: two controls on top of each other.
//!
//! The same checks run on every frame of a recorded demo (a failing frame fails the recording) and in
//! the unit tests below on every tool's bar.

use egui::{Context, Id, LayerId, Order, Rect};

/// What a control looks like to the checks.
#[derive(Debug, Clone, Copy)]
pub struct Control {
    pub rect: Rect,
}

/// Rows with fewer controls than this are not checked for a centre line.
const MIN_ROW: usize = 3;
/// Smaller than this is a divider or a hit-area sliver, not a control.
const MIN_SIDE: f32 = 12.0;
/// How far a control's centre may sit from the row's centre line, in points.
pub const LEVEL_TOLERANCE: f32 = 1.0;

/// The interactive controls egui laid out in `layer` this pass.
pub fn controls(ctx: &Context, layer: LayerId) -> Vec<Control> {
    ctx.viewport(|v| {
        v.this_pass
            .widgets
            .get_layer(layer)
            .filter(|w| w.sense.interactive() && w.rect.width() >= MIN_SIDE && w.rect.height() >= MIN_SIDE)
            .map(|w| Control { rect: w.rect })
            .collect()
    })
}

/// The layer of a named `egui::Area`.
pub fn area_layer(id: &'static str) -> LayerId {
    LayerId::new(Order::Foreground, Id::new(id))
}

/// Check a horizontal row of controls inside `bar`. `name` says which bar in the messages.
pub fn check_row(name: &str, controls: &[Control], bar: Rect) -> Vec<String> {
    let mut out = Vec::new();
    for c in controls {
        if !bar.expand(0.5).contains_rect(c.rect) {
            out.push(format!("{name}: the {:.0}x{:.0} control at x={:.0} sticks out of its bar by {:.1} pt (bar {:.0}..{:.0} x {:.0}..{:.0})", c.rect.width(), c.rect.height(), c.rect.center().x, overshoot(c.rect, bar), bar.left(), bar.right(), bar.top(), bar.bottom()));
        }
    }
    if controls.len() >= MIN_ROW {
        let mut ys: Vec<f32> = controls.iter().map(|c| c.rect.center().y).collect();
        ys.sort_by(|a, b| a.total_cmp(b));
        let median = ys[ys.len() / 2];
        for c in controls {
            let off = (c.rect.center().y - median).abs();
            if off > LEVEL_TOLERANCE {
                out.push(format!("{name}: the {:.0}x{:.0} control at x={:.0} is {:.1} pt off the row's centre line (row centre y={:.1}, its centre y={:.1})", c.rect.width(), c.rect.height(), c.rect.center().x, off, median, c.rect.center().y));
            }
        }
    }
    for (i, a) in controls.iter().enumerate() {
        for b in &controls[i + 1..] {
            let inter = a.rect.intersect(b.rect);
            // One control inside another (a button and its hit area) is not an overlap; a partial one is.
            let nested = a.rect.expand(1.0).contains_rect(b.rect) || b.rect.expand(1.0).contains_rect(a.rect);
            if inter.width() > 1.0 && inter.height() > 1.0 && !nested {
                out.push(format!("{name}: two controls overlap at x={:.0}", inter.center().x));
            }
        }
    }
    out
}

fn overshoot(r: Rect, bar: Rect) -> f32 {
    (bar.left() - r.left()).max(r.right() - bar.right()).max(bar.top() - r.top()).max(r.bottom() - bar.bottom()).max(0.0)
}

/// Check the floating tool bar (the pill under the toolbar), if it is on screen this pass.
pub fn check_tool_pill(ctx: &Context) -> Vec<String> {
    let id = "floating_tool_properties_pill";
    let Some(bar) = ctx.memory(|m| m.area_rect(Id::new(id))) else { return Vec::new() };
    // The pill's own frame has a few points of margin; controls must sit inside the bar's rectangle.
    check_row("tool bar", &controls(ctx, area_layer(id)), bar)
}

/// Check the main toolbar's single row of tool buttons.
pub fn check_toolbar(ctx: &Context) -> Vec<String> {
    let layer = LayerId::new(Order::Middle, Id::new("primary_toolbar"));
    let Some(bar) = ctx.memory(|m| m.area_rect(Id::new("primary_toolbar"))) else { return Vec::new() };
    check_row("toolbar", &controls(ctx, layer), bar)
}

/// Everything checked on a frame.
pub fn check_frame(ctx: &Context) -> Vec<String> {
    let mut v = check_tool_pill(ctx);
    v.extend(check_toolbar(ctx));
    v
}

/// How a frame divides its colour (the 60-30-10 rule): the neutral ground, the chrome (toolbar / tab
/// bar) and the accent, as fractions of all pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Balance {
    pub neutral: f32,
    pub chrome: f32,
    pub accent: f32,
}

fn near(a: [u8; 3], b: egui::Color32, tol: f32) -> bool {
    let d = |x: u8, y: u8| (x as f32 - y as f32).powi(2);
    (d(a[0], b.r()) + d(a[1], b.g()) + d(a[2], b.b())).sqrt() <= tol
}

/// Measure an RGB image (packed r,g,b bytes) against the current chrome and accent colours.
pub fn balance(rgb: &[u8], chrome: &[egui::Color32], accent: egui::Color32) -> Balance {
    let n = (rgb.len() / 3).max(1) as f32;
    let (mut c, mut a) = (0usize, 0usize);
    for px in rgb.as_chunks::<3>().0 {
        let p = [px[0], px[1], px[2]];
        if near(p, accent, 48.0) {
            a += 1;
        } else if chrome.iter().any(|&k| near(p, k, 40.0)) {
            c += 1;
        }
    }
    let (chrome, accent) = (c as f32 / n, a as f32 / n);
    Balance { neutral: 1.0 - chrome - accent, chrome, accent }
}

/// The accent should stay the smallest share: past this it stops being an accent.
pub const ACCENT_MAX: f32 = 0.20;

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Vec2};

    fn c(x: f32, y: f32, w: f32, h: f32) -> Control {
        Control { rect: Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h)) }
    }

    #[test]
    fn a_levelled_row_passes() {
        let bar = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 46.0));
        let row = [c(8.0, 4.0, 38.0, 38.0), c(50.0, 4.0, 60.0, 38.0), c(114.0, 8.0, 30.0, 30.0), c(148.0, 4.0, 38.0, 38.0)];
        assert!(check_row("bar", &row, bar).is_empty());
    }

    #[test]
    fn the_bug_from_the_screenshots_is_caught() {
        // A short checkbox first, taller icon buttons after it: the old pill's layout.
        let bar = Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 50.0));
        let row = [c(8.0, 4.0, 90.0, 18.0), c(104.0, 6.0, 38.0, 38.0), c(146.0, 6.0, 38.0, 38.0), c(188.0, 6.0, 38.0, 38.0)];
        let issues = check_row("bar", &row, bar);
        assert!(issues.iter().any(|i| i.contains("off the row's centre line")), "{issues:?}");
    }

    #[test]
    fn a_clipped_or_overlapping_control_is_caught() {
        let bar = Rect::from_min_size(Pos2::ZERO, Vec2::new(200.0, 46.0));
        let row = [c(8.0, 4.0, 38.0, 38.0), c(40.0, 4.0, 38.0, 38.0), c(170.0, 4.0, 38.0, 38.0)];
        let issues = check_row("bar", &row, bar);
        assert!(issues.iter().any(|i| i.contains("overlap")), "{issues:?}");
        assert!(issues.iter().any(|i| i.contains("sticks out")), "{issues:?}");
    }

    /// Every tool's floating bar on a real frame of the real app: no control off the line, clipped
    /// or overlapping, in light and in dark.
    #[test]
    fn every_tool_bar_in_the_real_app_is_levelled() {
        use crate::ui::state::ActiveTool;
        let _ = crate::bench::test_data_dir();
        let ctx = egui::Context::default();
        let mut app = crate::ui::state::NoteSysApp::with_context(&ctx, None);
        let nb = crate::model::document::Notebook::new("Lint", None, crate::model::document::CoverStyle::NoCover, crate::model::document::PaperSize::A4, crate::model::document::PaperTemplate::Dotted, crate::model::document::PaperTheme::White);
        app.library.notebooks.clear();
        app.open_docs.push(crate::ui::state::OpenDocument::new(nb, Default::default()));
        app.screen = crate::ui::state::AppScreen::Workspace;
        let mut time = 0.0;
        let mut problems = Vec::new();
        for dark in [false, true] {
            crate::ui::theme::set_dark(dark);
            for tool in [ActiveTool::Pen, ActiveTool::Highlighter, ActiveTool::Eraser, ActiveTool::Tape, ActiveTool::Shapes, ActiveTool::StickyNote, ActiveTool::TextBox, ActiveTool::LaserPointer, ActiveTool::Measure, ActiveTool::Lasso] {
                app.tools.active_tool = tool;
                let mut found = Vec::new();
                for _ in 0..4 {
                    time += 0.05;
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
                        time: Some(time),
                        ..Default::default()
                    };
                    let app = &mut app;
                    let _ = ctx.run(raw, |ctx| {
                        crate::ui::toolbar_view::show_document_tab_bar(ctx, app);
                        crate::ui::toolbar_view::show_primary_toolbar(ctx, app);
                        crate::ui::sidebar_view::show_workspace_sidebar(ctx, app);
                        crate::ui::toolbar_view::show_workspace_right_drawer(ctx, app);
                        crate::ui::canvas::show_workspace_canvas(ctx, app);
                        found = check_frame(ctx);
                    });
                }
                for f in found {
                    problems.push(format!("{} / {tool:?}: {f}", if dark { "dark" } else { "light" }));
                }
            }
        }
        crate::ui::theme::set_dark(false);
        assert!(problems.is_empty(), "layout problems:\n{}", problems.join("\n"));
    }

    #[test]
    fn the_balance_meter_counts_shares() {
        use egui::Color32;
        let accent = Color32::from_rgb(10, 132, 255);
        let navy = Color32::from_rgb(56, 97, 165);
        let mut img = Vec::new();
        for i in 0..100 {
            let c = if i < 10 { accent } else if i < 40 { navy } else { Color32::from_rgb(250, 250, 250) };
            img.extend_from_slice(&[c.r(), c.g(), c.b()]);
        }
        let b = balance(&img, &[navy], accent);
        assert!((b.accent - 0.10).abs() < 0.001 && (b.chrome - 0.30).abs() < 0.001 && (b.neutral - 0.60).abs() < 0.001, "{b:?}");
        assert!(b.accent <= ACCENT_MAX);
    }
}
