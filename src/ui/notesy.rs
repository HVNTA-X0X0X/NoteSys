//! Interactive, freely draggable Notesy companion with tactile throw/bounce physics,
//! quick actions, and strictly event-driven zero-idle-CPU scheduling.

use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke, Vec2,
    pos2, vec2,
};

use super::state::{AppScreen, LibrarySection, NoteSysApp};
use super::theme::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NotesyActivity {
    #[default]
    Peeking,
    ReadingBook,
    Studying,
    Flashcards,
    CoffeeBreak,
    Cheering,
    Startled,
    Napping,
    Flying,
    Dictating,
}

impl NotesyActivity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Peeking => "Peeking",
            Self::ReadingBook => "Reading a book",
            Self::Studying => "Studying & taking notes",
            Self::Flashcards => "Reviewing flashcards",
            Self::CoffeeBreak => "Coffee break",
            Self::Cheering => "Cheering you on!",
            Self::Startled => "Hey!!",
            Self::Napping => "Power napping",
            Self::Flying => "Wheee!",
            Self::Dictating => "Listening to dictation",
        }
    }
}

pub struct NotesyCompanion {
    pub activity: NotesyActivity,
    pub tucked: bool,
    pub quiet_mode: bool,
    pub snap_to_edges: bool,
    /// Free screen position (center of Notesy sprite). `None` anchors in the bottom-left corner.
    pub pos: Option<Pos2>,
    /// Damped glide velocity (px/s) after releasing a drag toss.
    pub vel: Vec2,
    pub dragging: bool,
    pub last_switch: Instant,
    pub last_interaction: Instant,
    pub last_section: LibrarySection,
    pub last_screen: AppScreen,
    pub last_toast_ts: Option<Instant>,
    pub poke_count: u8,
    pub pet_accum: f32,
    pub drag_quips: usize,
    pub speech: Option<(String, Instant, Duration)>,
}

impl Default for NotesyCompanion {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            activity: NotesyActivity::ReadingBook,
            tucked: false,
            quiet_mode: false,
            snap_to_edges: false,
            pos: None,
            vel: Vec2::ZERO,
            dragging: false,
            last_switch: now,
            last_interaction: now,
            last_section: LibrarySection::Documents,
            last_screen: AppScreen::Library,
            last_toast_ts: None,
            poke_count: 0,
            pet_accum: 0.0,
            drag_quips: 0,
            speech: Some((
                "Hey! Drag me anywhere on your screen!".into(),
                now,
                Duration::from_secs(4),
            )),
        }
    }
}

impl NotesyCompanion {
    pub fn say(&mut self, msg: impl Into<String>, secs: f32) {
        if !self.quiet_mode {
            self.speech = Some((msg.into(), Instant::now(), Duration::from_secs_f32(secs)));
        }
    }

    pub fn reset_position(&mut self) {
        self.pos = None;
        self.vel = Vec2::ZERO;
        self.dragging = false;
        self.tucked = false;
    }
}

/// Renders the freely draggable, interactive Notesy companion with zero idle CPU burn.
pub fn show_corner_companion(ctx: &egui::Context, app: &mut NoteSysApp) {
    if !crate::appearance::show_notesy_mascot() || app.presentation_mode {
        return;
    }

    let now = Instant::now();
    let (now_seconds, dt, screen) = ctx.input(|i| {
        (
            i.time as f32,
            i.stable_dt.clamp(0.001, 0.05),
            i.screen_rect(),
        )
    });
    let inking = app.active_capture.is_some() || app.pen.in_contact;
    let reduced_motion = super::motion::reduced(ctx);
    let low_power = crate::perf::is_low_power();

    // 1. React to workspace / section transitions
    if app.screen != app.notesy.last_screen || app.library_section != app.notesy.last_section {
        app.notesy.last_screen = app.screen;
        app.notesy.last_section = app.library_section;
        app.notesy.last_interaction = now;
        app.notesy.last_switch = now;
        match app.screen {
            AppScreen::Workspace => {
                app.notesy.activity = NotesyActivity::Studying;
                app.notesy.say("Locking in! Drag me aside if I'm in your way.", 3.2);
            }
            AppScreen::Library => match app.library_section {
                LibrarySection::Knowledge => {
                    app.notesy.activity = NotesyActivity::ReadingBook;
                    app.notesy.say("Connecting dots in Knowledge?", 3.0);
                }
                LibrarySection::StudyDecks => {
                    app.notesy.activity = NotesyActivity::Flashcards;
                    app.notesy.say("Flashcards or Focus Flight? You've got this.", 3.0);
                }
                LibrarySection::Documents => {
                    app.notesy.activity = NotesyActivity::Peeking;
                }
                _ => {}
            },
        }
    }

    // 2. React to fresh success toasts
    if let Some((msg, ts)) = &app.toast
        && app.notesy.last_toast_ts != Some(*ts)
    {
        app.notesy.last_toast_ts = Some(*ts);
        if super::orb::is_success_message(msg) {
            app.notesy.activity = NotesyActivity::Cheering;
            app.notesy.last_switch = now;
            app.notesy.last_interaction = now;
            app.notesy.say("Nice work! Tiny victory dance!", 2.8);
        }
    }

    // 3. Autonomous idle activity cycle (zero-cost timer check)
    if !app.notesy.dragging {
        if now.duration_since(app.notesy.last_interaction) > Duration::from_secs(600) {
            app.notesy.activity = NotesyActivity::Napping;
        } else if now.duration_since(app.notesy.last_switch) > Duration::from_secs(28) {
            app.notesy.last_switch = now;
            app.notesy.activity = match app.notesy.activity {
                NotesyActivity::Peeking => NotesyActivity::ReadingBook,
                NotesyActivity::ReadingBook => NotesyActivity::Studying,
                NotesyActivity::Studying => NotesyActivity::Flashcards,
                NotesyActivity::Flashcards => NotesyActivity::CoffeeBreak,
                _ => NotesyActivity::Peeking,
            };
        }
    }

    // 4. Expire speech bubble
    if let Some((_, start, dur)) = &app.notesy.speech
        && now.duration_since(*start) > *dur
    {
        app.notesy.speech = None;
    }

    // 5. Resolve screen position & damped throw/bounce physics
    let pad = 42.0f32;
    let min_x = (screen.left() + pad).min(screen.center().x);
    let max_x = (screen.right() - pad).max(screen.center().x);
    let min_y = (screen.top() + pad + 32.0).min(screen.center().y);
    let max_y = (screen.bottom() - pad).max(screen.center().y);
    let bottom_clearance = if app.screen == AppScreen::Workspace { 78.0 } else { 44.0 };
    let default_pos = pos2((screen.left() + 52.0).clamp(min_x, max_x), (screen.bottom() - bottom_clearance).clamp(min_y, max_y));

    let mut center = app.notesy.pos.unwrap_or(default_pos);
    let mut physics_moving = false;
    if !app.notesy.dragging && app.notesy.vel.length_sq() > 25.0 {
        center += app.notesy.vel * dt;
        // Soft bounce off screen edges
        if center.x < min_x {
            center.x = min_x;
            app.notesy.vel.x = app.notesy.vel.x.abs() * 0.45;
        } else if center.x > max_x {
            center.x = max_x;
            app.notesy.vel.x = -app.notesy.vel.x.abs() * 0.45;
        }
        if center.y < min_y {
            center.y = min_y;
            app.notesy.vel.y = app.notesy.vel.y.abs() * 0.45;
        } else if center.y > max_y {
            center.y = max_y;
            app.notesy.vel.y = -app.notesy.vel.y.abs() * 0.45;
        }
        let damping = (-7.5 * dt).exp();
        app.notesy.vel *= damping;
        if app.notesy.vel.length_sq() <= 25.0 {
            app.notesy.vel = Vec2::ZERO;
            if app.notesy.snap_to_edges {
                let d_left = (center.x - min_x).abs();
                let d_right = (max_x - center.x).abs();
                center.x = if d_left <= d_right { min_x } else { max_x };
            }
            if app.notesy.activity == NotesyActivity::Flying {
                app.notesy.activity = NotesyActivity::Cheering;
                app.notesy.last_switch = now;
            }
        } else {
            physics_moving = true;
        }
        app.notesy.pos = Some(center);
    } else {
        center = pos2(center.x.clamp(min_x, max_x), center.y.clamp(min_y, max_y));
        if app.notesy.pos.is_some() {
            app.notesy.pos = Some(center);
        }
    }

    let tex_id = egui::Id::new("notesy_mascot_texture");
    let texture = ctx
        .data(|d| d.get_temp::<egui::TextureHandle>(tex_id))
        .or_else(|| {
            let bmp = image::load_from_memory(include_bytes!("../../assets/illustrations/notesy.png"))
                .ok()?
                .into_rgba8();
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [bmp.width() as usize, bmp.height() as usize],
                bmp.as_raw(),
            );
            let tex = ctx.load_texture("Notesy", img, egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(tex_id, tex.clone()));
            Some(tex)
        });

    let hide_target = if app.notesy.tucked && !app.notesy.dragging {
        38.0
    } else if app.notesy.activity == NotesyActivity::Peeking && app.notesy.pos.is_none() {
        16.0
    } else {
        0.0
    };
    let peek_y = super::motion::spring_to(
        ctx,
        egui::Id::new("notesy_corner_peek_y"),
        hide_target,
        0.28,
        0.65,
    );
    let mut animating_this_frame = app.notesy.dragging || physics_moving || (peek_y - hide_target).abs() > 0.25;

    // Single-Area layout: avoids a second Area + extra drop-shadow tessellation pass every frame.
    let speech_text = app.notesy.speech.as_ref().map(|(s, _, _)| s.clone());
    let has_speech = speech_text.is_some();
    let area_origin = pos2(
        (center.x - 38.0).clamp(screen.left() + 8.0, (screen.right() - 84.0).max(screen.left() + 8.0)),
        (center.y - if has_speech { 88.0 } else { 38.0 } + peek_y).max(screen.top() + 40.0),
    );
    let mut start_flight = false;
    let mut open_palette = false;
    let mut quick_note = false;
    let toggle_dictate = false;
    if app.stt.is_active() {
        app.notesy.activity = NotesyActivity::Dictating;
    } else if app.notesy.activity == NotesyActivity::Dictating {
        app.notesy.activity = NotesyActivity::Studying;
    }

    egui::Area::new(egui::Id::new("notesy_corner_companion"))
        .fixed_pos(area_origin)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            if let Some(text) = speech_text {
                Frame::new()
                    .fill(bg_popover())
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, border_subtle()))
                    .show(ui, |ui| {
                        ui.set_max_width(216.0);
                        ui.label(RichText::new(text).size(12.0).color(text_primary()));
                    });
                ui.add_space(4.0);
            }
            let (area, resp) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::click_and_drag());
            let hovered = resp.hovered();

            if resp.drag_started() {
                app.notesy.dragging = true;
                app.notesy.tucked = false;
                app.notesy.vel = Vec2::ZERO;
                app.notesy.activity = NotesyActivity::Flying;
                app.notesy.last_interaction = now;
                let quips = [
                    "Wheee! Where are we going?",
                    "Careful, my bookmarks!",
                    "Taking me for a spin?",
                    "Drop me anywhere on screen!",
                ];
                let pick = quips[app.notesy.drag_quips % quips.len()];
                app.notesy.drag_quips = app.notesy.drag_quips.wrapping_add(1);
                app.notesy.say(pick, 2.2);
            }
            if resp.dragged() {
                let delta = resp.drag_delta();
                let next = pos2(
                    (center.x + delta.x).clamp(min_x, max_x),
                    (center.y + delta.y).clamp(min_y, max_y),
                );
                app.notesy.pos = Some(next);
                app.notesy.vel = (delta / dt.max(0.008)).clamp(vec2(-900.0, -900.0), vec2(900.0, 900.0));
                app.notesy.last_interaction = now;
                animating_this_frame = true;
            }
            let released = app.notesy.dragging && !super::chrome::primary_button_down(ctx);
            if resp.drag_stopped() || released {
                super::chrome::restore_arrow_cursor(ctx);
                app.notesy.dragging = false;
                app.notesy.last_interaction = now;
                app.notesy.last_switch = now;
                if app.notesy.vel.length_sq() < 2500.0 {
                    app.notesy.vel = Vec2::ZERO;
                    if app.notesy.snap_to_edges
                        && let Some(mut p) = app.notesy.pos
                    {
                        p.x = if (p.x - min_x).abs() <= (max_x - p.x).abs() { min_x } else { max_x };
                        app.notesy.pos = Some(p);
                    }
                    app.notesy.activity = NotesyActivity::Studying;
                    app.notesy.say("Comfy spot!", 1.8);
                } else {
                    animating_this_frame = true;
                }
            }

            // Petting detection (only when hovering without dragging)
            if hovered && !app.notesy.dragging {
                let dx = ctx.input(|i| i.pointer.delta().x.abs());
                app.notesy.pet_accum += dx;
                if app.notesy.pet_accum > 140.0 {
                    app.notesy.pet_accum = 0.0;
                    app.notesy.activity = NotesyActivity::Cheering;
                    app.notesy.last_switch = now;
                    app.notesy.last_interaction = now;
                    app.notesy.say("Hehe! Careful, you'll tickle my bookmarks.", 2.8);
                }
            } else {
                app.notesy.pet_accum = (app.notesy.pet_accum - 4.0).max(0.0);
            }

            if resp.double_clicked() {
                app.notesy.tucked = !app.notesy.tucked;
                app.notesy.last_interaction = now;
                if app.notesy.tucked {
                    app.notesy.say("Tucking away! Double-click to pop back.", 2.2);
                } else {
                    app.notesy.say("I'm back!", 2.0);
                }
            } else if resp.clicked() {
                app.notesy.last_interaction = now;
                app.notesy.last_switch = now;
                app.notesy.tucked = false;
                app.notesy.poke_count = app.notesy.poke_count.saturating_add(1);
                if app.notesy.poke_count >= 4 {
                    app.notesy.activity = NotesyActivity::Startled;
                    app.notesy.say("Hey! Drag me or right-click for quick tools!", 3.0);
                    app.notesy.poke_count = 0;
                } else {
                    let quips = [
                        "Need a Focus Flight or one more page?",
                        "Tip: Ctrl+K opens the Command Palette!",
                        "Drag me anywhere — I won't block your ink.",
                    ];
                    let pick = quips[(app.notesy.poke_count as usize) % quips.len()];
                    app.notesy.say(pick, 2.8);
                }
            }

            if hovered || app.notesy.dragging {
                ctx.set_cursor_icon(if app.notesy.dragging {
                    egui::CursorIcon::Grabbing
                } else {
                    egui::CursorIcon::Grab
                });
            }

            // Interactive quick-action + activity context menu
            super::widgets::clean_context_menu(&resp, "notesy_ctx", |ui| {
                ui.label(
                    RichText::new(format!("Notesy · {}", app.notesy.activity.label()))
                        .strong()
                        .color(text_primary()),
                );
                ui.separator();
                if super::widgets::cmd_row(ui, super::icons::IconKind::Airplane, "Start 25m Focus Flight", false).clicked() {
                    start_flight = true;
                    ui.close_menu();
                }
                if super::widgets::cmd_row(ui, super::icons::IconKind::Search, "Command palette (Ctrl+K)", false).clicked() {
                    open_palette = true;
                    ui.close_menu();
                }
                if super::widgets::cmd_row(ui, super::icons::IconKind::Pen, "New quick note", false).clicked() {
                    quick_note = true;
                    ui.close_menu();
                }
                ui.separator();
                for (act, lbl, line) in [
                    (NotesyActivity::ReadingBook, "Read a book", "Ooh, good chapter."),
                    (NotesyActivity::Studying, "Study with me", "Stylus ready. Let's focus!"),
                    (NotesyActivity::Flashcards, "Review flashcards", "Active recall time!"),
                    (NotesyActivity::CoffeeBreak, "Coffee break", "Fresh brew. Take a breath."),
                    (NotesyActivity::Napping, "Power nap (0% CPU)", "Zzz…"),
                ] {
                    if ui.button(lbl).clicked() {
                        app.notesy.activity = act;
                        app.notesy.last_switch = now;
                        app.notesy.say(line, 2.2);
                        ui.close_menu();
                    }
                }
                ui.separator();
                ui.checkbox(&mut app.notesy.snap_to_edges, "Snap to screen edges");
                if ui.button("Reset to bottom-left corner").clicked() {
                    app.notesy.reset_position();
                    ui.close_menu();
                }
                if ui.button(if app.notesy.tucked { "Pop out" } else { "Tuck away" }).clicked() {
                    app.notesy.tucked = !app.notesy.tucked;
                    ui.close_menu();
                }
                if ui
                    .button(if app.notesy.quiet_mode { "Enable speech bubbles" } else { "Quiet mode" })
                    .clicked()
                {
                    app.notesy.quiet_mode = !app.notesy.quiet_mode;
                    if app.notesy.quiet_mode {
                        app.notesy.speech = None;
                    }
                    ui.close_menu();
                }
            });

            // Only animate continuously during active burst or drag; hover/peek springs self-settle cleanly to 0% idle CPU.
            let burst_active = matches!(
                app.notesy.activity,
                NotesyActivity::Cheering | NotesyActivity::Startled | NotesyActivity::Flying
            ) && now.duration_since(app.notesy.last_interaction) < Duration::from_secs(4);
            let t = if reduced_motion || inking || (!burst_active && !app.notesy.dragging) {
                0.0
            } else {
                animating_this_frame = true;
                now_seconds
            };

            let hop_target = if app.notesy.dragging {
                -4.0
            } else if resp.is_pointer_button_down_on() {
                4.0
            } else if hovered {
                -6.0
            } else if burst_active && app.notesy.activity == NotesyActivity::Cheering {
                -6.0 * (t * 8.0).sin().abs()
            } else {
                0.0
            };
            let lift = super::motion::spring_to(ctx, resp.id.with("hop"), hop_target, 0.24, 0.58);
            if (lift - hop_target).abs() > 0.25 {
                animating_this_frame = true;
            }
            let stretch_x = if app.notesy.dragging { 62.0 } else { 66.0 };
            let stretch_y = if app.notesy.dragging { 70.0 } else { 66.0 };
            let wiggle_x = if burst_active && app.notesy.activity == NotesyActivity::Startled {
                (t * 28.0).sin() * 3.0
            } else {
                0.0
            };

            let sprite_rect = Rect::from_center_size(
                area.center() + vec2(wiggle_x, lift),
                vec2(stretch_x, stretch_y),
            );

            if let Some(tex) = texture {
                let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                ui.painter().image(tex.id(), sprite_rect, uv, Color32::WHITE);
            }

            // Crisp vector activity props around Notesy
            let p = ui.painter();
            match app.notesy.activity {
                NotesyActivity::ReadingBook => {
                    let bx = sprite_rect.right() - 16.0;
                    let by = sprite_rect.bottom() - 13.0;
                    p.rect_filled(Rect::from_center_size(pos2(bx, by), vec2(20.0, 13.0)), 2.5, accent_color());
                    p.line_segment([pos2(bx, by - 6.0), pos2(bx, by + 6.0)], Stroke::new(1.2_f32, Color32::WHITE));
                }
                NotesyActivity::Studying => {
                    let sx = sprite_rect.right() - 14.0;
                    let sy = sprite_rect.bottom() - 15.0;
                    p.line_segment([pos2(sx, sy), pos2(sx + 9.0, sy - 9.0)], Stroke::new(2.2_f32, accent_color()));
                    p.text(pos2(sprite_rect.right() - 6.0, sprite_rect.top() + 8.0), Align2::CENTER_CENTER, "∑", FontId::proportional(11.0), accent_color());
                }
                NotesyActivity::Flashcards => {
                    p.rect_filled(Rect::from_center_size(pos2(sprite_rect.right() - 12.0, sprite_rect.center().y), vec2(15.0, 11.0)), 2.5, ACCENT_STAR);
                    p.text(pos2(sprite_rect.right() - 12.0, sprite_rect.center().y), Align2::CENTER_CENTER, "?", FontId::proportional(9.0), Color32::BLACK);
                }
                NotesyActivity::CoffeeBreak => {
                    let mx = sprite_rect.right() - 12.0;
                    let my = sprite_rect.bottom() - 12.0;
                    p.rect_filled(Rect::from_center_size(pos2(mx, my), vec2(11.0, 10.0)), 2.5, text_secondary());
                    p.text(pos2(mx, my - 10.0), Align2::CENTER_CENTER, "~", FontId::proportional(10.0), text_muted());
                }
                NotesyActivity::Napping => {
                    p.text(pos2(sprite_rect.right() - 8.0, sprite_rect.top() + 4.0), Align2::CENTER_CENTER, "zZ", FontId::proportional(11.0), text_muted());
                }
                NotesyActivity::Cheering | NotesyActivity::Flying => {
                    p.text(pos2(sprite_rect.right() - 6.0, sprite_rect.top() + 4.0), Align2::CENTER_CENTER, "✦", FontId::proportional(13.0), ACCENT_STAR);
                }
                NotesyActivity::Startled => {
                    p.text(pos2(sprite_rect.right() - 6.0, sprite_rect.top() + 4.0), Align2::CENTER_CENTER, "!", FontId::proportional(14.0), ACCENT_DANGER);
                }
                NotesyActivity::Dictating => {
                    // Live coral soundwave bars beside redesigned Notesy while dictating
                    let st = app.stt.status();
                    let base_x = sprite_rect.right() - 18.0;
                    let base_y = sprite_rect.top() + 12.0;
                    for b in 0..4 {
                        let lvl = st.levels.get(b * 3).copied().unwrap_or(0.3);
                        let h = (4.0 + lvl * 12.0).clamp(4.0, 16.0);
                        p.rect_filled(
                            Rect::from_center_size(pos2(base_x + b as f32 * 4.5, base_y), vec2(2.6, h)),
                            1.3,
                            accent_color(),
                        );
                    }
                    animating_this_frame = true;
                }
                NotesyActivity::Peeking => {}
            }

            resp.on_hover_text(format!(
                "Notesy · {} (drag anywhere, click to chat, double-click to tuck, right-click for quick tools)",
                app.notesy.activity.label()
            ));
        });

    if toggle_dictate {
        app.toggle_dictation();
    }
    if start_flight {
        app.study.flight.quick_start(25);
        app.notesy.say("Boarding complete! 25m Focus Flight started.", 3.0);
    }
    if open_palette {
        super::command_palette::toggle(ctx);
    }
    if quick_note {
        app.create_quick_scratchpad();
    }

    // Event-driven repaint scheduling: 0% idle CPU when stationary!
    if !inking {
        if animating_this_frame && !reduced_motion {
            ctx.request_repaint_after(Duration::from_millis(if low_power { 32 } else { 16 }));
        } else if let Some((_, started, duration)) = &app.notesy.speech {
            let rem = duration.saturating_sub(now.duration_since(*started));
            ctx.request_repaint_after(rem.max(Duration::from_millis(120)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notesy_paints_the_first_library_frame_without_locking_up() {
        let _look_lock = crate::appearance::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let original = crate::appearance::get();
        crate::appearance::update(|look| look.show_notesy_mascot = true);
        let (done, painted) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = crate::bench::test_data_dir();
            let ctx = egui::Context::default();
            let mut app = NoteSysApp::with_context(&ctx, None);
            let frame = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 900.0))),
                    ..Default::default()
                },
                |ctx| show_corner_companion(ctx, &mut app),
            );
            let _ = done.send(!frame.shapes.is_empty());
        });
        let result = painted.recv_timeout(Duration::from_secs(10));
        crate::appearance::set(original);
        assert!(result.expect("Notesy must return control to the UI thread"));
    }
}
