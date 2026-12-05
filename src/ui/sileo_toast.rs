//! Native Sileo-inspired toast host for egui 0.31.
//! Original Rust implementation wired to NoteSys commands, toast history, and `perf` repaint scheduler.

use std::time::Duration;

use egui::{Align, Color32, Context, Frame, Id, Margin, Order, Rect, RichText, Stroke, Vec2};

const MAX_VISIBLE: usize = 4;
const ENTER_SECS: f64 = 0.20;
const EXIT_SECS: f64 = 0.15;
const HEADER_HEIGHT: f32 = 32.0;
const MAX_BODY_HEIGHT: f32 = 96.0;
const GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Info,
    Success,
    Warning,
    Error,
    Pending,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "Information",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
            Self::Pending => "In progress",
        }
    }
}

#[derive(Debug)]
pub struct Notice<A> {
    /// A process-local ID. Pending operations must use IDs unique to their generation.
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    pub body: Option<String>,
    pub action: Option<(String, A)>,
}

#[derive(Debug)]
pub enum Push<A> {
    Added,
    /// Preserve this notice in the caller's history and surface it via the existing inbox.
    Full(Notice<A>),
    Duplicate(Notice<A>),
}

pub struct Colors {
    pub surface: Color32,
    pub border: Color32,
    pub text: Color32,
    pub secondary: Color32,
    pub neutral: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub error: Color32,
}

impl Colors {
    pub fn from_theme() -> Self {
        use super::theme::{accent_color, design_palette, token_color};
        let pal = design_palette();
        Self {
            surface: token_color(pal.surface_elevated),
            border: token_color(pal.border_subtle),
            text: token_color(pal.text_primary),
            secondary: token_color(pal.text_secondary),
            neutral: accent_color(),
            success: token_color(pal.success),
            warning: token_color(pal.warning),
            error: token_color(pal.danger),
        }
    }

    fn accent(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Success => self.success,
            Kind::Warning => self.warning,
            Kind::Error => self.error,
            Kind::Info | Kind::Pending => self.neutral,
        }
    }
}

fn ease_out(t: f64) -> f32 {
    let remaining = 1.0 - t.clamp(0.0, 1.0);
    (1.0 - remaining * remaining * remaining) as f32
}

fn ease_in(t: f64) -> f32 {
    let phase = t.clamp(0.0, 1.0);
    (phase * phase * phase) as f32
}

/// Analytic damped spring. Runtime work is constant per moving card with no allocations.
#[derive(Default)]
struct Spring {
    value: f32,
    velocity: f32,
}

impl Spring {
    fn update(&mut self, target: f32, dt: f32, reduced: bool) -> bool {
        if reduced || ((self.value - target).abs() < 0.001 && self.velocity.abs() < 0.01) {
            self.value = target;
            self.velocity = 0.0;
            return false;
        }

        // Damping ratio around 0.75 produces one small overshoot from rest.
        const DAMPING: f32 = 16.5;
        const FREQUENCY: f32 = 14.55;
        let delta = self.value - target;
        let b = (self.velocity + DAMPING * delta) / FREQUENCY;
        let dt = dt.clamp(0.0, 0.25);
        let decay = (-DAMPING * dt).exp();
        let (sin, cos) = (FREQUENCY * dt).sin_cos();
        let wave = delta * cos + b * sin;
        self.velocity = decay * (FREQUENCY * (-delta * sin + b * cos) - DAMPING * wave);
        self.value = target + decay * wave;
        true
    }
}

struct Card<A> {
    notice: Notice<A>,
    a11y_label: String,
    entered: f64,
    last_frame: f64,
    expires: Option<f64>,
    paused_at: Option<f64>,
    leaving: Option<(f64, f32)>,
    expanded: bool,
    spring: Spring,
}

impl<A> Card<A> {
    fn new(notice: Notice<A>, now: f64) -> Self {
        let expires = lifetime(&notice).map(|secs| now + ENTER_SECS + secs);
        let a11y_label = format!("{}: {}", notice.kind.label(), notice.title);
        Self {
            notice,
            a11y_label,
            entered: now,
            last_frame: now,
            expires,
            paused_at: None,
            leaving: None,
            expanded: false,
            spring: Spring::default(),
        }
    }

    fn entrance(&self, now: f64, reduced: bool) -> f32 {
        if reduced { 1.0 } else { ease_out((now - self.entered) / ENTER_SECS) }
    }

    fn dismiss(&mut self, now: f64, reduced: bool) {
        let from = self.entrance(now, reduced);
        self.leaving.get_or_insert((now, from));
    }

    fn done(&self, now: f64, reduced: bool) -> bool {
        self.leaving.is_some_and(|(started, _)| reduced || now - started >= EXIT_SECS)
    }

    fn pause_for_interaction(&mut self, now: f64, interacting: bool) {
        if interacting {
            self.paused_at.get_or_insert(now);
        } else if let Some(start) = self.paused_at.take()
            && let Some(deadline) = &mut self.expires
        {
            *deadline += (now - start).max(0.0);
        }
    }
}

fn lifetime<A>(notice: &Notice<A>) -> Option<f64> {
    // Actionable, warning, error, and pending notices are explicitly dismissed or resolved.
    if notice.action.is_some() {
        return None;
    }
    match notice.kind {
        Kind::Info => Some(4.0),
        Kind::Success => Some(3.0),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event<A> {
    Action { id: u64, value: A },
}

pub struct ToastHost<A> {
    cards: Vec<Card<A>>,
}

impl<A> Default for ToastHost<A> {
    fn default() -> Self {
        Self { cards: Vec::with_capacity(MAX_VISIBLE) }
    }
}

impl<A> ToastHost<A> {
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn push(&mut self, notice: Notice<A>, now: f64) -> Push<A> {
        if self.cards.iter().any(|c| c.notice.id == notice.id) {
            return Push::Duplicate(notice);
        }
        if self.cards.len() >= MAX_VISIBLE {
            return Push::Full(notice);
        }
        self.cards.push(Card::new(notice, now));
        Push::Added
    }

    /// Use operation IDs that include the generation. A late or duplicate result returns false.
    pub fn resolve(&mut self, replacement: Notice<A>, now: f64) -> bool {
        let Some(card) = self.cards.iter_mut().find(|c| {
            c.notice.id == replacement.id
                && c.notice.kind == Kind::Pending
                && c.leaving.is_none()
        }) else {
            return false;
        };
        if replacement.kind == Kind::Pending {
            return false;
        }
        card.a11y_label = format!("{}: {}", replacement.kind.label(), replacement.title);
        card.notice = replacement;
        card.paused_at = None;
        card.expires = lifetime(&card.notice).map(|secs| now + secs);
        true
    }
}

impl<A: Copy> ToastHost<A> {
    /// Call once per frame with a stable host ID and a safe viewport rect above document status UI.
    /// Forward returned actions through the app's command dispatcher after drawing.
    pub fn show(
        &mut self,
        ctx: &Context,
        host_id: Id,
        safe: Rect,
        colors: &Colors,
        reduced: bool,
    ) -> Option<Event<A>> {
        if self.cards.is_empty() {
            return None;
        }
        let ppp = ctx.pixels_per_point();
        let (now, pointer) = ctx.input(|i| (i.time, i.pointer.hover_pos()));
        self.cards.retain(|card| !card.done(now, reduced));
        if self.cards.is_empty() {
            return None;
        }

        if safe.width() < 80.0 || safe.height() < HEADER_HEIGHT + 12.0 {
            return None;
        }
        let snap_px = |v: f32| (v * ppp).round() / ppp.max(1.0);
        let width = (safe.width() - 24.0).min(354.0);
        let mut cursor_y = safe.bottom() - 10.0;
        let mut active = false;
        let mut next_timer: Option<f64> = None;
        let mut action = None;

        for card in self.cards.iter_mut().rev() {
            let elapsed = now - card.entered;
            let phase = if let Some((start, from)) = card.leaving {
                active |= !reduced;
                from * (1.0 - ease_in((now - start) / EXIT_SECS))
            } else {
                active |= !reduced && elapsed < ENTER_SECS;
                card.entrance(now, reduced)
            };
            let id = host_id.with(card.notice.id);
            let body_id = id.with("body");
            let dt = (now - card.last_frame).max(0.0) as f32;
            card.last_frame = now;
            let can_expand = card.notice.body.is_some() || card.notice.action.is_some();
            let target = f32::from(card.expanded && can_expand && card.leaving.is_none());
            active |= card.spring.update(target, dt, reduced);
            let body_height = (MAX_BODY_HEIGHT * card.spring.value)
                .max(0.0)
                .min((cursor_y - safe.top() - HEADER_HEIGHT - GAP).max(0.0));
            if cursor_y - HEADER_HEIGHT < safe.top() {
                break;
            }

            let mut expand_clicked = false;
            let mut dismiss_clicked = false;
            let mut clicked_action = None;
            let mut focused = false;
            let radius: u8 = if card.spring.value >= 0.5 { 12 } else { 16 };
            let rect = Rect::from_min_size(
                egui::pos2(
                    snap_px(safe.right() - width - 12.0),
                    snap_px(cursor_y - HEADER_HEIGHT - body_height),
                ),
                Vec2::new(width, HEADER_HEIGHT + body_height),
            );
            let max_offset = (safe.bottom() - rect.bottom() - 1.0).max(0.0);
            let visual_offset_y = if reduced { 0.0 } else { ((1.0 - phase) * 8.0).min(max_offset) };

            egui::Area::new(id)
                .order(Order::Foreground)
                .fixed_pos(rect.min + Vec2::new(0.0, visual_offset_y))
                .interactable(card.leaving.is_none())
                .show(ctx, |ui| {
                    ui.set_clip_rect(safe);
                    ui.set_width(width);
                    ui.set_opacity(phase);
                    Frame::new()
                        .fill(colors.surface)
                        .stroke(Stroke::new(1.0_f32, colors.border))
                        .corner_radius(egui::CornerRadius::same(radius))
                        .inner_margin(Margin::symmetric(8, 4))
                        .shadow(egui::Shadow {
                            offset: [0, 8],
                            blur: 24,
                            spread: 0,
                            color: Color32::from_black_alpha(if super::theme::is_dark() { 96 } else { 28 }),
                        })
                        .show(ui, |ui| {
                            ui.set_min_size(Vec2::new(width - 18.0, HEADER_HEIGHT + body_height - 10.0));
                            ui.horizontal(|ui| {
                                ui.set_min_height(HEADER_HEIGHT - 10.0);
                                let (mark, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                                ui.painter().circle_filled(mark.center(), 3.0, colors.accent(card.notice.kind));
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    let close = super::nsm::close_button(ui, ("toast_x", card.notice.id), "Dismiss notification");
                                    dismiss_clicked = close.clicked();
                                    focused |= close.has_focus();
                                    if can_expand {
                                        let text = if card.expanded { "Less" } else { "More" };
                                        let toggle = super::nsm::button(
                                            ui,
                                            ("toast_more", card.notice.id),
                                            None,
                                            text,
                                            super::nsm::ButtonVariant::Ghost,
                                            24.0,
                                        );
                                        expand_clicked = toggle.clicked();
                                        focused |= toggle.has_focus();
                                    }
                                    ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                                        let label_resp = ui.add(
                                            egui::Label::new(RichText::new(&card.notice.title).color(colors.text)).truncate(),
                                        );
                                        let a11y = card.a11y_label.as_str();
                                        label_resp
                                            .on_hover_text(&card.notice.title)
                                            .widget_info(|| egui::WidgetInfo::labeled(
                                                egui::WidgetType::Label,
                                                true,
                                                a11y,
                                            ));
                                    });
                                });
                            });
                            if body_height > 1.0 {
                                ui.set_max_height(HEADER_HEIGHT + body_height);
                                let body_clip = Rect::from_min_max(
                                    ui.cursor().min,
                                    egui::pos2(rect.right() - 8.0, rect.bottom() + visual_offset_y - 4.0),
                                );
                                ui.set_clip_rect(ui.clip_rect().intersect(body_clip));
                                let exposed = card.expanded && card.spring.value >= 0.9 && card.leaving.is_none();
                                ui.add_enabled_ui(exposed, |ui| {
                                    egui::ScrollArea::vertical()
                                        .id_salt(body_id)
                                        .auto_shrink([false, true])
                                        .max_height((body_height - 4.0).max(1.0))
                                        .show(ui, |ui| {
                                            ui.label(
                                                RichText::new(card.notice.kind.label())
                                                    .small()
                                                    .color(colors.accent(card.notice.kind)),
                                            );
                                            if let Some(body) = &card.notice.body {
                                                ui.label(RichText::new(body).color(colors.secondary));
                                            }
                                            if let Some((title, value)) = &card.notice.action {
                                                let button = ui.button(title);
                                                focused |= button.has_focus();
                                                if button.clicked() {
                                                    clicked_action = Some(*value);
                                                }
                                            }
                                        });
                                });
                            }
                        });
                });

            if expand_clicked {
                card.expanded = !card.expanded;
                active = true;
            }
            if clicked_action.is_some() && action.is_none() {
                action = clicked_action.map(|value| Event::Action { id: card.notice.id, value });
            }
            if card.leaving.is_none() {
                let hovered = pointer.is_some_and(|pos| rect.contains(pos));
                card.pause_for_interaction(now, hovered || focused || card.expanded);
                let due = card.paused_at.is_none() && card.expires.is_some_and(|t| t <= now);
                if dismiss_clicked || clicked_action.is_some() || due {
                    card.dismiss(now, reduced);
                    active = true;
                } else if card.paused_at.is_none()
                    && let Some(deadline) = card.expires
                {
                    next_timer = Some(next_timer.map_or(deadline, |old| old.min(deadline)));
                }
            }
            cursor_y = rect.top() - GAP;
        }

        if active {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        } else if let Some(deadline) = next_timer {
            crate::perf::request_repaint_after(Duration::from_secs_f64((deadline - now).clamp(0.001, 10.0)));
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::{Card, Kind, Notice, Push, Spring, ToastHost, ease_in, ease_out};

    fn notice(id: u64, kind: Kind) -> Notice<u8> {
        Notice { id, kind, title: "Saved".into(), body: None, action: None }
    }

    #[test]
    fn headless_host_renders_all_states_without_leaving_safe_viewport() {
        use egui::{Color32, Context, Id, RawInput, Rect, pos2, vec2};
        let ctx = Context::default();
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(560.0, 440.0));
        let safe = area.shrink(24.0);
        let colors = super::Colors {
            surface: Color32::WHITE,
            border: Color32::GRAY,
            text: Color32::BLACK,
            secondary: Color32::DARK_GRAY,
            neutral: Color32::BLUE,
            success: Color32::GREEN,
            warning: Color32::YELLOW,
            error: Color32::RED,
        };
        let mut host = ToastHost::default();
        let mut n = notice(1, Kind::Success);
        n.body = Some("Document is safely saved.".into());
        host.push(n, 0.0);
        host.cards[0].expanded = true;
        for (time, reduced) in [(0.0, false), (0.016, false), (0.25, false), (0.28, true)] {
            let output = ctx.run(RawInput { screen_rect: Some(area), time: Some(time), ..RawInput::default() }, |ctx| {
                assert_eq!(host.show(ctx, Id::new("test-toast"), safe, &colors, reduced), None);
            });
            if time > 0.2 {
                assert!(!output.shapes.is_empty());
                assert!(output.shapes.iter().all(|primitive| safe.contains_rect(primitive.clip_rect)));
            }
        }
    }

    #[test]
    fn phase_curves_are_not_linear() {
        assert!(ease_out(0.5) > 0.5);
        assert!(ease_in(0.5) < 0.5);
        assert_eq!(ease_in(1.0), 1.0);
        assert_eq!(ease_out(0.0), 0.0);
    }

    #[test]
    fn spring_overshoots_slightly_and_settles() {
        let mut spring = Spring::default();
        let mut peak = 0.0_f32;
        for _ in 0..180 {
            spring.update(1.0, 1.0 / 120.0, false);
            peak = peak.max(spring.value);
        }
        assert!(peak > 1.01 && peak < 1.05, "{peak}");
        assert!(!spring.update(1.0, 1.0 / 120.0, false));
        assert!(!spring.update(0.0, 1.0 / 120.0, true));
        assert_eq!(spring.value, 0.0);
    }

    #[test]
    fn resolving_keeps_identity_and_ignores_stale_or_duplicate_results() {
        let mut host = ToastHost::default();
        assert!(matches!(host.push(notice(42, Kind::Pending), 0.0), Push::Added));
        assert!(!host.resolve(notice(41, Kind::Success), 1.0));
        assert!(host.resolve(notice(42, Kind::Success), 1.0));
        assert!(!host.resolve(notice(42, Kind::Error), 1.2));
        assert_eq!(host.cards[0].expires, Some(4.0));
    }

    #[test]
    fn pausing_does_not_reset_lifetime_and_errors_persist() {
        let mut card = Card::new(notice(1, Kind::Success), 0.0);
        card.pause_for_interaction(2.0, true);
        card.pause_for_interaction(5.0, true);
        card.pause_for_interaction(6.0, false);
        assert_eq!(card.expires, Some(7.2));
        let error = Card::new(notice(2, Kind::Error), 0.0);
        assert_eq!(error.expires, None);
    }

    #[test]
    fn host_has_an_explicit_capacity_and_handles_early_dismissal() {
        let mut host = ToastHost::default();
        for id in 1..=4 {
            assert!(matches!(host.push(notice(id, Kind::Warning), 0.0), Push::Added));
        }
        assert!(matches!(host.push(notice(4, Kind::Error), 0.0), Push::Duplicate(_)));
        assert!(matches!(host.push(notice(5, Kind::Error), 0.0), Push::Full(_)));
        host.cards[0].dismiss(0.05, false);
        assert!(!host.cards[0].done(0.1, false));
        assert!(host.cards[0].done(0.3, false));
    }
}
