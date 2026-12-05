//! The save indicator on a document tab: a small thinking orb while the notebook is being saved (and
//! sent to the cloud), then a green circle with a check mark when it is done.
//!
//! The orb is drawn from circles only (a glossy sphere with three soft blobs orbiting inside it and a
//! breathing glow), so it stays crisp at 16 pt and costs a handful of shapes per frame.

use egui::{Color32, Context, Id, Painter, Rect, Stroke, Vec2};
use uuid::Uuid;

/// The orb's side, in points.
pub const SIZE: f32 = 16.0;

/// What a tab shows for its notebook.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Indicator {
    Idle,
    Thinking,
    /// Seconds since the save finished.
    Done(f32),
}

#[derive(Clone, Copy, Default)]
struct Memory {
    was_busy: bool,
    done_at: Option<f64>,
}

/// Turn "is it busy now" into Thinking / Done / Idle, remembering when the work finished.
pub fn indicator(ctx: &Context, notebook: Uuid, busy: bool) -> Indicator {
    let now = ctx.input(|i| i.time);
    let id = Id::new(("save_orb", notebook));
    let mut m: Memory = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if busy {
        m.was_busy = true;
        m.done_at = None;
    } else if m.was_busy {
        m.was_busy = false;
        m.done_at = Some(now);
    }
    ctx.data_mut(|d| d.insert_temp(id, m));
    let a_secs = crate::appearance::get().check_seconds as f64;
    classify_for(busy, m.done_at.map(|t| now - t), a_secs)
}

fn classify_for(busy: bool, since_done: Option<f64>, shown: f64) -> Indicator {
    if busy {
        Indicator::Thinking
    } else {
        match since_done {
            Some(s) if s < shown => Indicator::Done(s as f32),
            _ => Indicator::Idle,
        }
    }
}

/// Blend `a` toward `b` by `t` (0 = a, 1 = b), keeping it opaque.
fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// The orb's three colours, all derived from the accent: a deep core, the accent, a light tint.
pub fn palette(accent: Color32) -> (Color32, Color32, Color32) {
    (blend(accent, Color32::BLACK, 0.82), accent, blend(accent, Color32::WHITE, 0.55))
}

fn mul(c: Color32, a: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * a.clamp(0.0, 1.0)) as u8)
}

/// The thinking orb at `rect` (any size; designed for 16 pt), `t` in seconds.
pub fn paint_thinking(p: &Painter, rect: Rect, t: f32, accent: Color32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    // Breathing glow outside the sphere.
    let breathe = 0.5 + 0.5 * (t * 2.4).sin();
    p.circle_filled(c, r * (1.0 + 0.10 * breathe), mul(accent, 0.18 + 0.12 * breathe));
    // The sphere: dark core with a lighter lower rim.
    let (core, mid, light) = palette(accent);
    p.circle_filled(c, r * 0.86, core);
    // Three blobs orbit at different speeds and radii; each is a soft stack of circles.
    for (i, (speed, orbit, size)) in [(1.7_f32, 0.34_f32, 0.36_f32), (-2.3, 0.26, 0.30), (2.9, 0.40, 0.24)].into_iter().enumerate() {
        let a = t * speed + i as f32 * 2.1;
        let pos = c + Vec2::new(a.cos(), a.sin()) * (r * orbit);
        for (k, (s, al)) in [(1.0_f32, 0.28_f32), (0.72, 0.42), (0.44, 0.7)].into_iter().enumerate() {
            let tint = if (i + k) % 2 == 0 { mid } else { light };
            p.circle_filled(pos, r * size * s, mul(tint, al));
        }
    }
    // Specular highlight and a thin rim.
    p.circle_filled(c + Vec2::new(-r * 0.30, -r * 0.34), r * 0.17, Color32::from_white_alpha(120));
    p.circle_stroke(c, r * 0.86, Stroke::new(1.0_f32, mul(Color32::WHITE, 0.28)));
}

/// The green circle with a check mark; `since` is seconds since it appeared (it pops in, then rests).
pub fn paint_done(p: &Painter, rect: Rect, since: f32) {
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;
    // Springs in with the app's playful preset (a little overshoot), then rests.
    let mut sp = super::motion::Motion::at(0.0);
    sp.step(1.0, super::motion::PLAYFUL, since.max(0.0));
    let pop = sp.x;
    let fade_out = ((crate::appearance::get().check_seconds - since) / 0.4).clamp(0.0, 1.0);
    let rr = r * pop.max(0.05);
    let green = Color32::from_rgb(52, 199, 89);
    p.circle_filled(c, rr * 1.08, mul(green, 0.22 * fade_out));
    p.circle_filled(c, rr * 0.92, mul(green, fade_out));
    // The check: two strokes, drawn progressively so it "writes" itself.
    let draw = ((since - 0.08) / 0.28).clamp(0.0, 1.0);
    let pts = [c + Vec2::new(-0.30, 0.02) * rr * 2.0, c + Vec2::new(-0.10, 0.22) * rr * 2.0, c + Vec2::new(0.28, -0.20) * rr * 2.0];
    let first = pts[0].lerp(pts[1], (draw * 2.0).min(1.0));
    let stroke = Stroke::new((rr * 0.24).max(1.4), mul(Color32::WHITE, fade_out));
    p.line_segment([pts[0], first], stroke);
    if draw > 0.5 {
        let second = pts[1].lerp(pts[2], (draw * 2.0 - 1.0).min(1.0));
        p.line_segment([pts[1], second], stroke);
    }
}

/// Whether a notification reports something that worked (it gets the green check).
pub fn is_success_message(msg: &str) -> bool {
    let m = msg.trim_start().to_lowercase();
    let failed = ["fail", "could not", "cannot", "can't", "error", "not found", "unable", "nothing"].iter().any(|w| m.contains(w))
        || m.starts_with("no ")
        || m.contains(" not ")
        || m.contains('\u{2026}'); // "Reading..." is work in progress, not news
    !failed && (m.contains('\u{2713}') || ["saved", "connected", "copied", "exported", "imported", "synced", "done", "added", "restored", "found "].iter().any(|w| m.starts_with(w) || m.contains(&format!(" {w}"))))
}

/// Draw the indicator in `rect` for this state (nothing when idle).
pub fn paint(ctx: &Context, p: &Painter, rect: Rect, state: Indicator, accent: Color32) {
    match state {
        Indicator::Idle => {}
        Indicator::Thinking => {
            paint_thinking(p, rect, ctx.input(|i| i.time) as f32, accent);
            ctx.request_repaint();
        }
        Indicator::Done(s) => {
            paint_done(p, rect, s);
            ctx.request_repaint();
        }
    }
}

/// A compact orb widget stays clean without stale helpers.
#[cfg(test)]
const DONE_SHOWN_SECS: f64 = 2.2;

#[cfg(test)]
fn classify(busy: bool, since_done: Option<f64>) -> Indicator {
    classify_for(busy, since_done, DONE_SHOWN_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;

    #[test]
    fn the_orb_wears_the_accent() {
        for accent in [Color32::from_rgb(10, 132, 255), Color32::from_rgb(255, 95, 0), Color32::from_rgb(52, 199, 89), Color32::from_rgb(175, 82, 222)] {
            let (core, mid, light) = palette(accent);
            let lum = |c: Color32| c.r() as u32 * 3 + c.g() as u32 * 6 + c.b() as u32;
            assert!(lum(core) < lum(mid) && lum(mid) < lum(light), "dark core, accent, light tint for {accent:?}");
            assert_eq!(mid, accent);
            // The hue is the accent's: the strongest channel of the accent is the strongest of its tints.
            let top = |c: Color32| [c.r(), c.g(), c.b()].iter().enumerate().max_by_key(|(_, v)| **v).map(|(i, _)| i);
            assert_eq!(top(core), top(accent), "core of {accent:?}");
        }
    }

    #[test]
    fn only_good_news_gets_the_check() {
        for ok in ["Saved .notes archive", "Connected & saved to OneDrive \u{2713}", "Share link for Maths copied", "Exported PDF", "Found 3 line(s) of text; the page is now searchable"] {
            assert!(is_success_message(ok), "{ok}");
        }
        for bad in ["Could not start winget: x", "OneDrive: 2 synced, 1 failed", "Text recognition failed: boom", "No printed text was found on this page", "Reading the text on this page\u{2026}"] {
            assert!(!is_success_message(bad), "{bad}");
        }
    }

    #[test]
    fn busy_becomes_done_then_idle() {
        assert_eq!(classify(true, None), Indicator::Thinking);
        assert_eq!(classify(true, Some(0.1)), Indicator::Thinking, "new work hides the check");
        assert!(matches!(classify(false, Some(0.5)), Indicator::Done(_)));
        assert_eq!(classify(false, Some(DONE_SHOWN_SECS + 0.1)), Indicator::Idle);
        assert_eq!(classify(false, None), Indicator::Idle);
    }

    #[test]
    fn the_state_machine_remembers_across_frames() {
        let ctx = Context::default();
        let id = Uuid::new_v4();
        let run = |busy: bool, time: f64| {
            let raw = egui::RawInput { time: Some(time), ..Default::default() };
            let mut out = Indicator::Idle;
            let _ = ctx.run(raw, |ctx| out = indicator(ctx, id, busy));
            out
        };
        assert_eq!(run(false, 0.0), Indicator::Idle);
        assert_eq!(run(true, 0.1), Indicator::Thinking);
        assert!(matches!(run(false, 0.2), Indicator::Done(_)));
        assert!(matches!(run(false, 1.0), Indicator::Done(_)));
        assert_eq!(run(false, 3.0), Indicator::Idle);
    }

    #[test]
    fn drawing_never_panics_at_odd_sizes() {
        let ctx = Context::default();
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            for s in [1.0_f32, 8.0, 16.0, 64.0] {
                let r = Rect::from_center_size(Pos2::new(50.0, 50.0), Vec2::splat(s));
                paint_thinking(&p, r, 1.3, Color32::from_rgb(10, 132, 255));
                for since in [0.0, 0.1, 0.5, 2.0, 2.3] {
                    paint_done(&p, r, since);
                }
            }
        });
    }
}
