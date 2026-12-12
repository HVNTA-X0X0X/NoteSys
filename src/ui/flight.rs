//! Stylized Focus Flight (Pomo Flight) experience inspired by Apple Maps & tactile boarding passes:
//! - Interactive 2–2 cabin seat map synced with `SeatClass`
//! - Tactile vertical boarding pass with cutout notches, dashed perforation, barcode sheen, 3D pointer tilt & flip
//! - Full-bleed procedural vector Focus Theater in 4 switchable themes (`EmeraldAtlas` default),
//!   geodesic line-draw arc, contrail motion trail, airport IATA pill tags, optional `cpal` cabin hum,
//!   and iridescent frosted telemetry card
//! - Touchdown celebration with particle burst, drawn checkmark, count-up telemetry & Passport log
//! - Monotonic deadline + zero idle CPU when settled.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui, Vec2, pos2, vec2,
};
use notesys_design_system::tokens::{
    BoardingPassPalette, FlightPalette, FlightTheme,
};

use super::grid;
use super::motion;
use super::theme::*;
use super::widgets;

mod airports;
pub use airports::{Airport, AIRPORTS};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SeatClass {
    #[default]
    Window,
    Aisle,
    Cockpit,
}

impl SeatClass {
    pub const ALL: [Self; 3] = [Self::Window, Self::Aisle, Self::Cockpit];
    pub fn label(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::Aisle => "Aisle",
            Self::Cockpit => "Cockpit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FocusIntent {
    #[default]
    Study,
    DeepWork,
    Create,
    ExamPrep,
}

impl FocusIntent {
    pub const ALL: [Self; 4] = [Self::Study, Self::DeepWork, Self::Create, Self::ExamPrep];
    pub fn label(self) -> &'static str {
        match self {
            Self::Study => "Study",
            Self::DeepWork => "Deep Work",
            Self::Create => "Create",
            Self::ExamPrep => "Exam Prep",
        }
    }
}

#[derive(Clone, Debug)]
pub struct CompletedFlight {
    pub route: String,
    pub goal: String,
    pub minutes: u16,
    pub km: u32,
}

#[derive(Clone, Copy, Debug)]
enum Phase {
    Ready,
    Flying(Instant),
    Paused(Duration),
    Landed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum SetupStage {
    #[default]
    Destination,
    SeatPicker,
    BoardingPass,
    BuckleUp,
}

const SEAT_COLS: [char; 4] = ['A', 'B', 'C', 'D'];
const SEAT_ROWS: u8 = 6;

// Thread-local cabin ambient audio stream (ONLY created when explicitly toggled ON in UI;
// keeping `Flight: Clone + Debug` and ensuring tests never touch audio hardware).
thread_local! {
    static CABIN_AUDIO_STREAM: RefCell<Option<cpal::Stream>> = const { RefCell::new(None) };
}

static CABIN_GAIN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(45);

fn set_cabin_gain(value: u8) {
    CABIN_GAIN.store(value, std::sync::atomic::Ordering::Relaxed);
}

fn start_cabin_audio() -> bool {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    CABIN_AUDIO_STREAM.with(|slot| {
        if slot.borrow().is_some() {
            return true;
        }
        let host = cpal::default_host();
        let Some(device) = host.default_output_device() else {
            return false;
        };
        let Ok(cfg) = device.default_output_config() else {
            return false;
        };
        let ch = cfg.channels().max(1) as usize;
        let sample_fmt = cfg.sample_format();
        let mut seed: u32 = 0x9E37_79B9;
        let mut brown = 0.0_f32;
        let mut next_sample = move || -> f32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let white = ((seed >> 9) as f32 / (1u32 << 23) as f32) * 2.0_f32 - 1.0_f32;
            brown = (brown + 0.025_f32 * white) / 1.025_f32;
            (brown * 0.13 * f32::from(CABIN_GAIN.load(std::sync::atomic::Ordering::Relaxed)) / 100.0).clamp(-0.08, 0.08)
        };
        let err_cb = |_err: cpal::StreamError| {};
        let stream = match sample_fmt {
            cpal::SampleFormat::F32 => device.build_output_stream(
                &cfg.into(),
                move |out: &mut [f32], _| {
                    for frame in out.chunks_mut(ch) {
                        let s = next_sample();
                        frame.fill(s);
                    }
                },
                err_cb,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                &cfg.into(),
                move |out: &mut [i16], _| {
                    for frame in out.chunks_mut(ch) {
                        let s = (next_sample() * 32767.0_f32) as i16;
                        frame.fill(s);
                    }
                },
                err_cb,
                None,
            ),
            _ => return false,
        };
        match stream {
            Ok(s) if s.play().is_ok() => {
                *slot.borrow_mut() = Some(s);
                true
            }
            _ => false,
        }
    })
}

fn stop_cabin_audio() {
    CABIN_AUDIO_STREAM.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

#[derive(Clone, Debug)]
pub struct Flight {
    departure_idx: usize,
    destination_idx: usize,
    destination: String,
    minutes: u16,
    seat: SeatClass,
    intent: FocusIntent,
    phase: Phase,
    pub pure_focus_hud: bool,
    pub log: Vec<CompletedFlight>,
    pub total_minutes: u32,
    // Enhanced UI state
    setup_stage: SetupStage,
    selected_seat_row: u8,
    selected_seat_col: char,
    flight_theme: FlightTheme,
    map_expanded: bool,
    follow_plane: bool,
    card_flipped: bool,
    give_up_confirm: bool,
    ambient_sound: bool,
    ambient_volume: u8,
    ambient_requested: bool,
    anchor: Option<Rect>,
    duration_custom: bool,
    airport_queries: [String; 2],
    touchdown_gen: u64,
    boarding_launch_at: Option<f64>,
    theme_transition_at: Option<f64>,
}

impl Default for Flight {
    fn default() -> Self {
        Self {
            departure_idx: 0,   // ZRH
            destination_idx: 27, // KIX
            destination: String::new(),
            minutes: 90,
            seat: SeatClass::Window,
            intent: FocusIntent::Study,
            phase: Phase::Ready,
            pure_focus_hud: true,
            log: Vec::new(),
            total_minutes: 0,
            setup_stage: SetupStage::Destination,
            selected_seat_row: 3,
            selected_seat_col: 'A',
            flight_theme: FlightTheme::EmeraldAtlas,
            map_expanded: false,
            follow_plane: false,
            card_flipped: false,
            give_up_confirm: false,
            ambient_sound: false,
            ambient_volume: 45,
            ambient_requested: false,
            anchor: None,
            duration_custom: false,
            airport_queries: Default::default(),
            touchdown_gen: 0,
            boarding_launch_at: None,
            theme_transition_at: None,
        }
    }
}

/// Great-circle Haversine distance in kilometres between two airports.
pub fn great_circle_km(a: Airport, b: Airport) -> u32 {
    let r = 6371.0_f32;
    let dlat = (b.lat - a.lat).to_radians();
    let dlon = (b.lon - a.lon).to_radians();
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let h = (dlat * 0.5_f32).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon * 0.5_f32).sin().powi(2);
    let c = 2.0_f32 * h.sqrt().min(1.0_f32).asin();
    (r * c).round() as u32
}

/// Interpolate a smooth great-circle coordinate `(lat, lon)` along `t in 0.0..=1.0`.
fn slerp_lat_lon(a: Airport, b: Airport, t: f32) -> (f32, f32) {
    let t = t.clamp(0.0_f32, 1.0_f32);
    let to_xyz = |lat_d: f32, lon_d: f32| -> [f32; 3] {
        let la = lat_d.to_radians();
        let lo = lon_d.to_radians();
        [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()]
    };
    let va = to_xyz(a.lat, a.lon);
    let vb = to_xyz(b.lat, b.lon);
    let dot = (va[0] * vb[0] + va[1] * vb[1] + va[2] * vb[2]).clamp(-0.9999_f32, 0.9999_f32);
    let omega = dot.acos();
    let p = if omega.abs() < 1e-3 {
        [
            va[0] + (vb[0] - va[0]) * t,
            va[1] + (vb[1] - va[1]) * t,
            va[2] + (vb[2] - va[2]) * t,
        ]
    } else {
        let sin_o = omega.sin();
        let w0 = ((1.0_f32 - t) * omega).sin() / sin_o;
        let w1 = (t * omega).sin() / sin_o;
        [
            va[0] * w0 + vb[0] * w1,
            va[1] * w0 + vb[1] * w1,
            va[2] * w0 + vb[2] * w1,
        ]
    };
    let lat = p[2].atan2((p[0] * p[0] + p[1] * p[1]).sqrt()).to_degrees();
    let lon = p[1].atan2(p[0]).to_degrees();
    (lat, lon)
}

impl Flight {
    fn duration(&self) -> Duration {
        Duration::from_secs(u64::from(self.minutes.max(1)) * 60)
    }

    pub fn is_flying(&self) -> bool {
        matches!(self.phase, Phase::Flying(_))
    }

    pub fn is_active(&self) -> bool {
        matches!(self.phase, Phase::Flying(_) | Phase::Paused(_))
    }

    pub fn is_panel_open(&self) -> bool {
        self.map_expanded
    }

    pub fn toggle_panel(&mut self) {
        self.map_expanded = !self.map_expanded;
        if self.map_expanded {
            self.pure_focus_hud = true;
        }
    }

    pub fn toolbar_anchor(&mut self, rect: Rect) {
        self.anchor = Some(rect);
    }

    pub fn countdown_seconds(&self) -> Option<u64> {
        let remaining = match self.phase {
            Phase::Flying(end) => end.saturating_duration_since(Instant::now()),
            Phase::Paused(remaining) => remaining,
            _ => return None,
        };
        Some(remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0))
    }

    pub(crate) fn select_airport(&mut self, index: usize, origin: bool) {
        if index == if origin { self.destination_idx } else { self.departure_idx } {
            std::mem::swap(&mut self.departure_idx, &mut self.destination_idx);
        } else if origin {
            self.departure_idx = index;
        } else {
            self.destination_idx = index;
        }
        if !self.duration_custom {
            self.minutes = self.suggested_minutes();
        }
    }

    fn suggested_minutes(&self) -> u16 {
        match great_circle_km(self.from_airport(), self.to_airport()) {
            0..=1100 => 25,
            1101..=2800 => 45,
            2801..=5400 => 60,
            5401..=10500 => 90,
            _ => 120,
        }
    }

    pub fn quick_start(&mut self, minutes: u16) {
        self.minutes = minutes.clamp(5, 180);
        self.pure_focus_hud = true;
        self.map_expanded = false;
        self.give_up_confirm = false;
        self.phase = Phase::Flying(Instant::now() + self.duration());
    }

    /// Select a cabin seat and keep its seat class synchronized.
    pub fn select_seat(&mut self, row: u8, col: char) {
        let r = row.clamp(1, SEAT_ROWS);
        let c = if SEAT_COLS.contains(&col) { col } else { 'A' };
        self.selected_seat_row = r;
        self.selected_seat_col = c;
        self.seat = if r <= 2 {
            SeatClass::Cockpit
        } else if matches!(c, 'A' | 'D') {
            SeatClass::Window
        } else {
            SeatClass::Aisle
        };
    }

    pub fn seat_code(&self) -> String {
        format!("{}{}", self.selected_seat_row, self.selected_seat_col)
    }

    pub fn open_theater(&mut self) {
        self.map_expanded = true;
    }

    /// Developer aid for screenshots: `NOTESYS_DEV=flight` with
    /// `NOTESYS_FLIGHT_STAGE=destination|seat|pass|live|landed|hud`.
    pub fn dev_open(&mut self, stage: &str) {
        self.map_expanded = true;
        let flying = || Phase::Flying(Instant::now() + Duration::from_secs(25 * 60));
        match stage {
            "seat" => self.setup_stage = SetupStage::SeatPicker,
            "pass" => {
                self.select_seat(4, 'A');
                self.setup_stage = SetupStage::BoardingPass;
            }
            "live" => {
                self.select_seat(4, 'A');
                self.phase = flying();
            }
            "landed" => {
                let now = Instant::now();
                self.destination = "Finish chapter 3 summary".to_owned();
                self.phase = Phase::Flying(now);
                self.arrive(now);
            }
            "hud" => {
                self.map_expanded = false;
                self.pure_focus_hud = true;
                self.phase = flying();
            }
            _ => {}
        }
    }

    pub fn cycle_theme(&mut self) -> FlightTheme {
        let next = match self.flight_theme {
            FlightTheme::EmeraldAtlas => FlightTheme::MidnightRadar,
            FlightTheme::MidnightRadar => FlightTheme::SunsetHorizon,
            FlightTheme::SunsetHorizon => FlightTheme::ArcticMinimal,
            FlightTheme::ArcticMinimal => FlightTheme::EmeraldAtlas,
        };
        self.flight_theme = next;
        next
    }

    fn flight_number(&self) -> String {
        let sum = (self.departure_idx * 137 + self.destination_idx * 311 + 6242) % 9000 + 1000;
        format!("NS{sum}")
    }

    fn from_airport(&self) -> Airport {
        AIRPORTS[self.departure_idx.min(AIRPORTS.len() - 1)]
    }

    fn to_airport(&self) -> Airport {
        AIRPORTS[self.destination_idx.min(AIRPORTS.len() - 1)]
    }

    fn route_label(&self) -> String {
        let a = self.from_airport();
        let b = self.to_airport();
        format!("{} {} → {} {}", a.code, a.city, b.code, b.city)
    }

    fn route_short(&self) -> String {
        format!("{} → {}", self.from_airport().code, self.to_airport().code)
    }

    fn arrive(&mut self, now: Instant) -> bool {
        if matches!(self.phase, Phase::Flying(end) if end <= now) {
            self.phase = Phase::Landed;
            self.give_up_confirm = false;
            self.touchdown_gen = self.touchdown_gen.wrapping_add(1).max(1);
            if self.ambient_sound {
                self.ambient_sound = false;
                stop_cabin_audio();
            }
            let km = great_circle_km(self.from_airport(), self.to_airport());
            self.total_minutes = self.total_minutes.saturating_add(u32::from(self.minutes));
            let goal = if self.destination.trim().is_empty() {
                self.intent.label().to_owned()
            } else {
                self.destination.trim().to_owned()
            };
            self.log.push(CompletedFlight {
                route: self.route_short(),
                goal,
                minutes: self.minutes,
                km,
            });
            if self.log.len() > 40 {
                self.log.remove(0);
            }
            return true;
        }
        false
    }

    pub fn tick(&mut self, _ctx: &egui::Context) -> bool {
        let now = Instant::now();
        if self.arrive(now) {
            return true;
        }
        if let Phase::Flying(end) = self.phase {
            let wake = if self.map_expanded || self.pure_focus_hud {
                Duration::from_millis(if self.map_expanded { 250 } else { 1000 })
                    .min(end.saturating_duration_since(now).max(Duration::from_millis(125)))
            } else {
                end.saturating_duration_since(now)
            };
            crate::perf::request_repaint_after(wake);
        }
        false
    }

    /// Compact Kokonut/Nexus floating island HUD *and* expandable Focus Theater overlay when opened.
    pub fn show_floating_hud(&mut self, ctx: &egui::Context) {
        if self.map_expanded {
            self.show_theater_overlay(ctx);
            return;
        }
        if self.anchor.is_some() || !self.pure_focus_hud || !self.is_active() {
            return;
        }
        let now = Instant::now();
        let remaining = match self.phase {
            Phase::Flying(end) => end.saturating_duration_since(now),
            Phase::Paused(t) => t,
            _ => return,
        };
        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
        let progress = (1.0_f32 - remaining.as_secs_f32() / self.duration().as_secs_f32()).clamp(0.0_f32, 1.0_f32);
        let km_total = great_circle_km(self.from_airport(), self.to_airport());
        let km_done = (km_total as f32 * progress).round() as u32;
        let pal = design_palette();
        let is_paused = matches!(self.phase, Phase::Paused(_));
        let status_col = if is_paused { token_color(pal.warning) } else { accent_color() };
        let mut time_buf = [0u8; 8];
        let time_str = format_mm_ss_stack(seconds, &mut time_buf);

        egui::Area::new(egui::Id::new("notesys_focus_flight_hud"))
            .anchor(Align2::RIGHT_TOP, vec2(-16.0_f32, 52.0_f32))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let resp = Frame::new()
                    .fill(token_color(pal.surface_elevated))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(12, 8))
                    .stroke(Stroke::new(1.0_f32, token_color(pal.border_strong)))
                    .shadow(egui::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: Color32::from_black_alpha(96),
                    })
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0_f32;
                        ui.horizontal(|ui| {
                            let (ring_r, _) = ui.allocate_exact_size(Vec2::splat(16.0_f32), Sense::hover());
                            let c = ring_r.center();
                            ui.painter().circle_stroke(c, 6.5_f32, Stroke::new(1.5_f32, border_subtle()));
                            ui.painter().circle_filled(c, 2.5_f32, status_col);

                            ui.label(
                                RichText::new(self.route_short())
                                    .size(12.0_f32)
                                    .family(semibold_family())
                                    .color(text_primary()),
                            );
                            ui.label(
                                RichText::new(time_str)
                                    .size(13.0_f32)
                                    .family(mono_family())
                                    .color(status_col),
                            );
                            ui.label(
                                RichText::new(format!("{km_done}/{km_total} km"))
                                    .size(11.0_f32)
                                    .family(mono_family())
                                    .color(text_muted()),
                            );

                            let ctrl_bg = token_color(pal.surface_secondary);
                            let ctrl_fg = text_primary();
                            match self.phase {
                                Phase::Flying(_) => {
                                    if hud_pill_button(ui, "Pause", ctrl_bg, ctrl_fg).clicked() {
                                        self.phase = Phase::Paused(remaining);
                                    }
                                }
                                Phase::Paused(t) => {
                                    if hud_pill_button(ui, "Resume", accent_color(), Color32::WHITE).clicked() {
                                        self.phase = Phase::Flying(now + t);
                                    }
                                }
                                _ => {}
                            }
                            if hud_pill_button(ui, "Map", ctrl_bg, ctrl_fg)
                                .on_hover_text("Expand stylized Focus Flight map")
                                .clicked()
                            {
                                self.map_expanded = true;
                            }
                            if round_hud_circle_button(ui, super::icons::IconKind::Close, ctrl_bg, text_secondary())
                                .on_hover_text("Hide floating pill (flight keeps running)")
                                .clicked()
                            {
                                self.pure_focus_hud = false;
                            }
                        });
                        ui.add_space(4.0_f32);
                        let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width().max(240.0_f32), 4.0_f32), Sense::hover());
                        ui.painter().rect_filled(bar, 2.0_f32, border_subtle());
                        let filled = Rect::from_min_size(bar.min, vec2(bar.width() * progress, bar.height()));
                        ui.painter().rect_filled(filled, 2.0_f32, status_col);
                    });
                if is_dark() {
                    top_highlight(ui.painter(), resp.response.rect, 16.0_f32, 26);
                }
            });
    }

    /// Compact Freenotes-style floating card over the canvas (live map, seat picker, boarding pass, or landing).
    fn show_theater_overlay(&mut self, ctx: &egui::Context) {
        let screen = ctx.screen_rect();
        let pal = FlightPalette::for_theme(self.flight_theme);
        let bp = BoardingPassPalette::DEFAULT;

        let work = notesys_design_system::flight_placement::Rect {
            left: screen.left(),
            top: screen.top() + 36.0,
            right: screen.right(),
            bottom: screen.bottom(),
        };
        let anchor_rect = self.anchor.map(|r| notesys_design_system::flight_placement::Rect {
            left: r.left(),
            top: r.top(),
            right: r.right(),
            bottom: r.bottom(),
        });
        let placed = notesys_design_system::flight_placement::place(work, anchor_rect, 384.0, 512.0);
        let theater_w = placed.width().max(1.0);
        let theater_h = placed.height().max(1.0);
        let modal_rect = Rect::from_min_max(pos2(placed.left, placed.top), pos2(placed.right, placed.bottom));

        let outside = ctx.input(|i| {
            i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| {
                !modal_rect.contains(p) && !self.anchor.is_some_and(|anchor| anchor.contains(p))
            })
        });
        if !ctx.memory(|m| m.any_popup_open())
            && (outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            self.map_expanded = false;
            return;
        }

        let shake = if matches!(self.phase, Phase::Landed) {
            motion::impact_shake_offset(ctx, egui::Id::new("flight_touchdown_shake"), self.touchdown_gen, 5.0_f32)
        } else {
            Vec2::ZERO
        };

        let render_rect = modal_rect.translate(shake);
        egui::Area::new(egui::Id::new("focus_flight_theater_body"))
            .order(egui::Order::Foreground)
            .fixed_pos(render_rect.min)
            .show(ctx, |ui| {
                let shell_resp = Frame::new()
                    .fill(token_color(bp.shell_bg))
                    .corner_radius(CornerRadius::same(24))
                    .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(24)))
                    .shadow(egui::Shadow {
                        offset: [0, 14],
                        blur: 36,
                        spread: 0,
                        color: Color32::from_black_alpha(128),
                    })
                    .show(ui, |ui| {
                        ui.set_min_size(vec2(theater_w, theater_h));
                        ui.set_max_size(vec2(theater_w, theater_h));
                        egui::ScrollArea::vertical()
                            .id_salt("focus_flight_theater_scroll")
                            .auto_shrink([false, false])
                            .max_height(theater_h)
                            .show(ui, |ui| {
                                ui.set_width(theater_w);
                                match self.phase {
                            Phase::Ready => match self.setup_stage {
                                SetupStage::Destination => {
                                    let (dx, alpha) = motion::directional_slide_offset(ctx, egui::Id::new("ft_stage"), 0, -1.0_f32, 16.0_f32);
                                    ui.set_opacity(alpha);
                                    let stage_top = ui.cursor().top();
                                    self.show_theater_header(ui, "FOCUS FLIGHT");
                                    ui.add_space(8.0_f32);
                                    // Explicit content rect: a nested horizontal/vertical pair would hand the card a
                                    // zero-height layout region, and floating widgets placed with `scope_builder`
                                    // move the cursor back up, which is what made this stage overlap itself.
                                    let left = ui.max_rect().left() + 16.0_f32 + dx.max(0.0_f32);
                                    let top = ui.cursor().top();
                                    let bottom = (stage_top + theater_h - 16.0_f32).max(top + 1.0_f32);
                                    let content = Rect::from_min_max(pos2(left, top), pos2(left + (theater_w - 32.0_f32).max(200.0_f32), bottom));
                                    ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                                        self.show_destination_card(ui);
                                    });
                                }
                                SetupStage::SeatPicker => {
                                    let (dx, alpha) = motion::directional_slide_offset(ctx, egui::Id::new("ft_stage"), 1, 1.0_f32, 18.0_f32);
                                    ui.set_opacity(alpha);
                                    self.show_seat_picker_stage(ctx, ui, bp, dx);
                                }
                                SetupStage::BoardingPass => {
                                    let (dx, alpha) = motion::directional_slide_offset(ctx, egui::Id::new("ft_stage"), 2, 1.0_f32, 20.0_f32);
                                    ui.set_opacity(alpha);
                                    self.show_boarding_pass_stage(ctx, ui, dx);
                                }
                                SetupStage::BuckleUp => {
                                    self.show_buckle_up_stage(ctx, ui, bp);
                                }
                            },
                            Phase::Flying(_) | Phase::Paused(_) => {
                                if self.setup_stage == SetupStage::BoardingPass && self.card_flipped {
                                    self.show_boarding_pass_stage(ctx, ui, 0.0_f32);
                                } else {
                                    self.show_live_map_stage(ctx, ui, pal, bp);
                                }
                            }
                            Phase::Landed => {
                                self.show_touchdown_stage(ctx, ui, bp);
                            }
                        }
                            });
                    });
                top_highlight(ui.painter(), shell_resp.response.rect, 24.0_f32, 24);
            });
    }

    /// Minimal flight plan: route, airports, intent, duration, goal, two toggles, one primary action.
    fn show_destination_card(&mut self, ui: &mut Ui) {
        let bp = BoardingPassPalette::DEFAULT;
        let muted = token_color(bp.shell_muted);
        let fg = token_color(bp.shell_fg);
        let well_bg = token_color(bp.seat_aisle);
        let ctrl_bg = token_color(bp.seat_avail);
        ui.spacing_mut().item_spacing.y = 0.0_f32;

        let (from_code, to_code) = (self.from_airport().code, self.to_airport().code);
        self.paint_route_hero(ui, from_code, to_code, true);
        ui.add_space(16.0_f32);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0_f32;
            let picker_w = ((ui.available_width() - 32.0_f32 - 16.0_f32) * 0.5_f32).max(96.0_f32);
            if let Some(index) = airport_picker(ui, "From", self.departure_idx, &mut self.airport_queries[0], picker_w) {
                self.select_airport(index, true);
            }
            if round_hud_circle_button(ui, super::icons::IconKind::Swap, ctrl_bg, fg)
                .on_hover_text("Swap airports")
                .clicked()
            {
                std::mem::swap(&mut self.departure_idx, &mut self.destination_idx);
            }
            if let Some(index) = airport_picker(ui, "To", self.destination_idx, &mut self.airport_queries[1], picker_w) {
                self.select_airport(index, false);
            }
        });
        ui.add_space(12.0_f32);

        let mut intent_idx = FocusIntent::ALL.iter().position(|&i| i == self.intent).unwrap_or(0);
        let intent_labels = ["Study", "Deep Work", "Create", "Exam"];
        if super::nsm::tabs(ui, egui::Id::new("flight_intent_smooth_tab"), &mut intent_idx, &intent_labels) {
            self.intent = FocusIntent::ALL[intent_idx];
        }
        ui.add_space(12.0_f32);

        // Duration: one segmented row; the chip matching the route distance carries a small dot,
        // which replaces the separate "Auto" button.
        const PRESETS: [(u16, &str); 6] = [(15, "15m"), (25, "25m"), (45, "45m"), (60, "60m"), (90, "90m"), (120, "2h")];
        let suggested = self.suggested_minutes();
        let (seg_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0_f32), Sense::hover());
        ui.painter().rect(
            seg_rect,
            CornerRadius::same(12),
            well_bg,
            Stroke::new(1.0_f32, Color32::from_white_alpha(18)),
            egui::StrokeKind::Inside,
        );
        let cell_w = (seg_rect.width() - 8.0_f32) / PRESETS.len() as f32;
        for (i, &(mins, lbl)) in PRESETS.iter().enumerate() {
            let cell = Rect::from_min_size(
                pos2(seg_rect.left() + 4.0_f32 + i as f32 * cell_w, seg_rect.top() + 4.0_f32),
                vec2(cell_w, 24.0_f32),
            );
            let mut resp = ui.interact(cell, egui::Id::new(("ff_dur", mins)), Sense::click());
            let selected = self.minutes == mins;
            if selected {
                ui.painter().rect_filled(cell, CornerRadius::same(8), accent_color());
            } else if resp.hovered() {
                ui.painter().rect_filled(cell, CornerRadius::same(8), ctrl_bg);
            }
            ui.painter().text(
                cell.center(),
                Align2::CENTER_CENTER,
                lbl,
                FontId::new(11.5_f32, mono_family()),
                if selected { Color32::WHITE } else { fg },
            );
            if mins == suggested {
                let dot = if selected { Color32::WHITE } else { accent_color() };
                ui.painter().circle_filled(pos2(cell.right() - 7.0_f32, cell.top() + 6.0_f32), 2.0_f32, dot);
                resp = resp.on_hover_text("Suggested for this route");
            }
            if resp.clicked() {
                self.minutes = mins;
                self.duration_custom = mins != suggested;
            }
        }
        ui.add_space(12.0_f32);

        Frame::new()
            .fill(well_bg)
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::symmetric(12, 8))
            .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.destination)
                        .frame(false)
                        .text_color(fg)
                        .desired_width(ui.available_width())
                        .hint_text(RichText::new("What will you finish on this flight?").color(muted)),
                );
            });
        ui.add_space(12.0_f32);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0_f32;
            if toggle_chip(ui, super::icons::IconKind::MusicNote, "Cabin audio", self.ambient_requested, ctrl_bg, fg, muted)
                .on_hover_text("Play a soft cabin hum while you focus")
                .clicked()
            {
                self.ambient_requested = !self.ambient_requested;
            }
            if toggle_chip(ui, super::icons::IconKind::Clock, "Mini HUD", self.pure_focus_hud, ctrl_bg, fg, muted)
                .on_hover_text("Show a small countdown while the theater is closed")
                .clicked()
            {
                self.pure_focus_hud = !self.pure_focus_hud;
            }
        });

        // Pin the one primary action to the bottom of the card instead of leaving a gap under it.
        let spare = ui.available_height() - BTN_HEIGHT;
        ui.add_space(spare.max(16.0_f32));
        if widgets::full_width_button(ui, Some(super::icons::IconKind::Ticket), "Choose seat", true, false).clicked() {
            self.minutes = self.minutes.clamp(15, 180);
            self.setup_stage = SetupStage::SeatPicker;
        }
    }

    /// `ZRH ···✈··· KIX` header with city names and the great-circle distance.
    fn paint_route_hero(&self, ui: &mut Ui, from_code: &str, to_code: &str, show_km: bool) {
        let bp = BoardingPassPalette::DEFAULT;
        let fg = token_color(bp.shell_fg);
        let muted = token_color(bp.shell_muted);
        let from = self.from_airport();
        let to = self.to_airport();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0_f32), Sense::hover());
        let p = ui.painter();
        let code_font = FontId::new(28.0_f32, semibold_family());
        let left = p.layout_no_wrap(from_code.to_owned(), code_font.clone(), fg);
        let right = p.layout_no_wrap(to_code.to_owned(), code_font, fg);
        let (left_w, right_w, code_h) = (left.size().x, right.size().x, left.size().y);
        p.galley(r.left_top(), left, fg);
        p.galley(pos2(r.right() - right_w, r.top()), right, fg);
        let city_y = r.top() + code_h + 2.0_f32;
        p.text(pos2(r.left(), city_y), Align2::LEFT_TOP, from.city, FontId::proportional(11.5_f32), muted);
        p.text(pos2(r.right(), city_y), Align2::RIGHT_TOP, to.city, FontId::proportional(11.5_f32), muted);

        let y = r.top() + code_h * 0.5_f32;
        let x0 = r.left() + left_w + 16.0_f32;
        let x1 = r.right() - right_w - 16.0_f32;
        if x1 - x0 > 48.0_f32 {
            let mid = (x0 + x1) * 0.5_f32;
            let dot = muted.gamma_multiply(0.7_f32);
            let mut x = x0;
            while x <= x1 {
                if (x - mid).abs() > 16.0_f32 {
                    p.circle_filled(pos2(x, y), 1.0_f32, dot);
                }
                x += 6.0_f32;
            }
            super::icons::paint_icon(p, Rect::from_center_size(pos2(mid, y), Vec2::splat(18.0_f32)), super::icons::IconKind::Airplane, accent_color());
            if show_km {
                p.text(
                    pos2(mid, y + 14.0_f32),
                    Align2::CENTER_TOP,
                    format!("{} km", great_circle_km(from, to)),
                    FontId::new(10.5_f32, mono_family()),
                    muted,
                );
            }
        }
    }

    fn show_seat_picker_stage(&mut self, _ctx: &egui::Context, ui: &mut Ui, bp: BoardingPassPalette, slide_dx: f32) {
        let ctrl_bg = token_color(bp.seat_avail);
        ui.add_space(12.0_f32);
        let (hdr_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0_f32), Sense::hover());
        let left_slot = Rect::from_min_size(pos2(hdr_rect.left() + 16.0_f32 + slide_dx.max(0.0_f32), hdr_rect.top()), Vec2::splat(32.0_f32));
        let right_slot = Rect::from_min_size(pos2(hdr_rect.right() - 48.0_f32, hdr_rect.top()), Vec2::splat(32.0_f32));
        ui.scope_builder(egui::UiBuilder::new().max_rect(left_slot), |ui| {
            if round_hud_circle_button(ui, super::icons::IconKind::ChevronLeft, ctrl_bg, token_color(bp.shell_fg)).clicked() {
                self.setup_stage = SetupStage::Destination;
            }
        });
        ui.painter().text(
            hdr_rect.center(),
            Align2::CENTER_CENTER,
            "SELECT A SEAT",
            FontId::new(11.5_f32, semibold_family()),
            token_color(bp.shell_muted),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(right_slot), |ui| {
            if round_hud_circle_button(ui, super::icons::IconKind::Close, ctrl_bg, token_color(bp.shell_fg)).clicked() {
                self.map_expanded = false;
            }
        });

        ui.add_space(8.0_f32);
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0_f32;
            ui.label(
                RichText::new(format!("Seat {}  ·  {}", self.seat_code(), self.seat.label()))
                    .size(14.0_f32)
                    .family(semibold_family())
                    .color(token_color(bp.shell_fg)),
            );
            ui.add_space(4.0_f32);
            ui.label(RichText::new("Tap a seat to change it").size(11.5_f32).color(token_color(bp.shell_muted)));
            ui.add_space(8.0_f32);
            self.paint_fuselage_seat_map(ui, true);
        });
        // One primary action, pinned to the card's bottom edge like the flight-plan stage.
        let spare = ui.available_height() - BTN_HEIGHT - 16.0_f32;
        ui.add_space(spare.max(12.0_f32));
        let row = Rect::from_min_size(pos2(ui.max_rect().left() + 16.0_f32, ui.cursor().top()), vec2((ui.available_width() - 32.0_f32).max(120.0_f32), BTN_HEIGHT));
        ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
            if widgets::full_width_button(ui, Some(super::icons::IconKind::Ticket), "Continue to boarding pass", true, false).clicked() {
                self.setup_stage = SetupStage::BoardingPass;
                self.card_flipped = false;
            }
        });
    }

    fn show_buckle_up_stage(&mut self, ctx: &egui::Context, ui: &mut Ui, bp: BoardingPassPalette) {
        let now = ctx.input(|i| i.time);
        let t0 = *self.boarding_launch_at.get_or_insert(now);
        let elapsed = (now - t0).max(0.0) as f32;
        let reduced = motion::reduced(ctx);
        let p = if reduced { 1.0_f32 } else { (elapsed / 0.95_f32).clamp(0.0_f32, 1.0_f32) };

        let full = ui.max_rect();
        let paint = ui.painter_at(full);
        paint.rect_filled(full, 0.0_f32, token_color(bp.shell_bg));

        let mid_x = full.center().x;
        let rw_top = full.top() + 56.0_f32;
        let rw_bot = full.bottom() - 108.0_f32;
        let rw = Rect::from_min_max(pos2(mid_x - 48.0_f32, rw_top), pos2(mid_x + 48.0_f32, rw_bot));
        paint.rect(
            rw,
            CornerRadius::same(16),
            token_color(bp.seat_aisle),
            Stroke::new(1.0_f32, Color32::from_white_alpha(20)),
            egui::StrokeKind::Inside,
        );
        let stripe_shift = (p * 210.0_f32) % 32.0_f32;
        let mut sy = rw.top() + stripe_shift;
        while sy < rw.bottom() - 16.0_f32 {
            paint.rect_filled(
                Rect::from_min_size(pos2(mid_x - 1.5_f32, sy), vec2(3.0_f32, 14.0_f32)),
                2.0_f32,
                Color32::from_white_alpha(120),
            );
            sy += 32.0_f32;
        }
        let ease = motion::EASE_OUT.at(p);
        let plane_y = rw.bottom() - 36.0_f32 - ease * (rw.height() * 0.72_f32);
        let plane_c = pos2(mid_x, plane_y);
        paint.line_segment(
            [pos2(mid_x, rw.bottom() - 16.0_f32), plane_c],
            Stroke::new(2.5_f32, accent_color().gamma_multiply(0.55_f32)),
        );
        paint.circle_filled(plane_c, 26.0_f32, accent_color().gamma_multiply(0.18_f32));
        paint.circle_stroke(plane_c, 26.0_f32, Stroke::new(1.0_f32, accent_color().gamma_multiply(0.42_f32)));
        let plane_r = Rect::from_center_size(plane_c, Vec2::splat(26.0_f32 + ease * 6.0_f32));
        super::icons::paint_icon(&paint, plane_r, super::icons::IconKind::Airplane, Color32::WHITE);

        paint.text(
            pos2(mid_x, full.bottom() - 64.0_f32),
            Align2::CENTER_CENTER,
            "Cleared for takeoff",
            FontId::new(16.0_f32, semibold_family()),
            token_color(bp.shell_fg),
        );
        paint.text(
            pos2(mid_x, full.bottom() - 40.0_f32),
            Align2::CENTER_CENTER,
            format!("{}  ·  Seat {}  ·  {} min", self.route_short(), self.seat_code(), self.minutes),
            FontId::new(11.5_f32, mono_family()),
            token_color(bp.shell_muted),
        );

        if p >= 1.0_f32 {
            if self.ambient_requested {
                set_cabin_gain(self.ambient_volume);
                self.ambient_sound = start_cabin_audio();
            }
            self.phase = Phase::Flying(Instant::now() + self.duration());
            self.setup_stage = SetupStage::Destination;
            self.card_flipped = false;
            self.boarding_launch_at = Some(now);
        } else {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        }
    }

    fn show_theater_header(&mut self, ui: &mut Ui, title: &str) {
        let bp = BoardingPassPalette::DEFAULT;
        ui.add_space(12.0_f32);
        let (hdr_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0_f32), Sense::hover());
        ui.painter().text(
            hdr_rect.center(),
            Align2::CENTER_CENTER,
            title,
            FontId::new(11.5_f32, semibold_family()),
            token_color(bp.shell_muted),
        );
        let close_slot = Rect::from_min_size(pos2(hdr_rect.right() - 48.0_f32, hdr_rect.top()), Vec2::splat(32.0_f32));
        ui.scope_builder(egui::UiBuilder::new().max_rect(close_slot), |ui| {
            if round_hud_circle_button(ui, super::icons::IconKind::Close, token_color(bp.seat_avail), token_color(bp.shell_fg)).clicked() {
                self.map_expanded = false;
            }
        });
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Focus Flight (Pomo Flight)")
            .id_salt("focus-flight")
            .default_open(self.is_active() || !self.log.is_empty())
            .show(ui, |ui| {
                super::surfaces::frame(ui, 16, super::surfaces::Elevation::Popover, egui::Margin::same(12), |ui| {
                    let now = Instant::now();
                    let remaining = match self.phase {
                        Phase::Ready => self.duration(),
                        Phase::Flying(end) => end.saturating_duration_since(now),
                        Phase::Paused(t) => t,
                        Phase::Landed => Duration::ZERO,
                    };
                    let total_km = great_circle_km(self.from_airport(), self.to_airport());

                    ui.horizontal_wrapped(|ui| {
                        if crate::appearance::show_notesy_mascot() {
                            notesy(ui);
                        }
                        ui.vertical(|ui| {
                            let status = match self.phase {
                                Phase::Ready => format!("Boarding Pass · {}", self.flight_number()),
                                Phase::Flying(_) => format!("In Flight · {}", self.flight_number()),
                                Phase::Paused(_) => "Holding Pattern".to_owned(),
                                Phase::Landed => "Arrived Safely".to_owned(),
                            };
                            ui.strong(status);
                            let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() > 0);
                            ui.label(
                                RichText::new(format!("{:02}:{:02}", seconds / 60, seconds % 60))
                                    .size(22.0_f32)
                                    .monospace()
                                    .strong()
                                    .color(accent_color()),
                            );
                            ui.weak(format!(
                                "{} · {} km · {} · {}",
                                self.route_label(),
                                total_km,
                                self.seat_code(),
                                self.intent.label()
                            ));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if widgets::hover_slide_button(ui, "Open Flight Theater", true).clicked() {
                                self.map_expanded = true;
                            }
                        });
                    });

                    ui.add_space(8.0_f32);
                    if matches!(self.phase, Phase::Ready) {
                        self.show_route_and_seat_picker(ui, false);
                        if !self.log.is_empty() {
                            ui.add_space(6.0_f32);
                            ui.weak(format!(
                                "Passport: {} flight(s) · {} total focus min",
                                self.log.len(),
                                self.total_minutes
                            ));
                        }
                        return;
                    }

                    let goal_lbl = if self.destination.trim().is_empty() {
                        self.intent.label()
                    } else {
                        self.destination.trim()
                    };
                    let progress = (1.0_f32 - remaining.as_secs_f32() / self.duration().as_secs_f32()).clamp(0.0_f32, 1.0_f32);
                    let flown_km = (total_km as f32 * progress).round() as u32;
                    ui.label(format!(
                        "{goal_lbl}  ·  {} ({flown_km} / {total_km} km)",
                        self.route_short()
                    ));
                    route(ui, progress, self.from_airport().code, self.to_airport().code);
                    ui.horizontal(|ui| {
                        match self.phase {
                            Phase::Flying(_) => {
                                ui.ctx().request_repaint_after(Duration::from_secs(1));
                                if ui.button("Pause").clicked() {
                                    self.phase = Phase::Paused(remaining);
                                }
                            }
                            Phase::Paused(t) if ui.button("Resume").clicked() => {
                                self.phase = Phase::Flying(now + t);
                            }
                            Phase::Paused(_) => {}
                            _ => {}
                        }
                        ui.checkbox(&mut self.pure_focus_hud, "Floating HUD");
                        if ui
                            .button(if matches!(self.phase, Phase::Landed) { "New flight" } else { "Land early" })
                            .clicked()
                        {
                            self.phase = Phase::Ready;
                            self.setup_stage = SetupStage::Destination;
                            self.card_flipped = false;
                            if self.ambient_sound {
                                self.ambient_sound = false;
                                stop_cabin_audio();
                            }
                        }
                    });
                });
            });
    }

    fn show_route_and_seat_picker(&mut self, ui: &mut Ui, in_theater: bool) {
        let now = Instant::now();
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::section_label(ui, "Route & Focus");
                ui.horizontal_wrapped(|ui| {
                    ui.label("From");
                    egui::ComboBox::from_id_salt(("flight_from_airport", in_theater))
                        .selected_text(format!("{} · {}", self.from_airport().code, self.from_airport().city))
                        .width(142.0_f32)
                        .show_ui(ui, |ui| {
                            for (i, ap) in AIRPORTS.iter().enumerate() {
                                ui.selectable_value(&mut self.departure_idx, i, format!("{} · {}", ap.code, ap.city));
                            }
                        });
                    ui.label("To");
                    egui::ComboBox::from_id_salt(("flight_to_airport", in_theater))
                        .selected_text(format!("{} · {}", self.to_airport().code, self.to_airport().city))
                        .width(142.0_f32)
                        .show_ui(ui, |ui| {
                            for (i, ap) in AIRPORTS.iter().enumerate() {
                                if i != self.departure_idx {
                                    ui.selectable_value(&mut self.destination_idx, i, format!("{} · {}", ap.code, ap.city));
                                }
                            }
                        });
                });
                ui.add_space(4.0_f32);
                ui.horizontal_wrapped(|ui| {
                    for intent in FocusIntent::ALL {
                        if ui.selectable_label(self.intent == intent, intent.label()).clicked() {
                            self.intent = intent;
                        }
                    }
                });
                ui.add_space(4.0_f32);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Goal");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.destination)
                            .desired_width(190.0_f32)
                            .hint_text("What will you finish?"),
                    );
                });
                ui.add_space(6.0_f32);
                ui.horizontal_wrapped(|ui| {
                    for preset in [15u16, 25, 45, 90] {
                        if ui.selectable_label(self.minutes == preset, format!("{preset}m")).clicked() {
                            self.minutes = preset;
                        }
                    }
                    let mut min_i = i32::from(self.minutes);
                    if widgets::stepper(ui, ("flight_dur_step", in_theater), &mut min_i, 5, 180, 5) {
                        self.minutes = min_i.clamp(5, 180) as u16;
                    }
                });
                ui.add_space(6.0_f32);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.pure_focus_hud, "Floating HUD");
                    if in_theater {
                        if widgets::hover_slide_button(ui, "Issue Boarding Pass", true).clicked() {
                            self.setup_stage = SetupStage::BoardingPass;
                            self.card_flipped = false;
                        }
                    } else if ui.button("Tear Boarding Pass & Take Off").clicked() {
                        self.phase = Phase::Flying(now + self.duration());
                    }
                });
            });

            cols[1].vertical(|ui| {
                widgets::section_label(ui, &format!("Cabin Seat · {}", self.seat.label()));
                self.paint_fuselage_seat_map(ui, in_theater);
            });
        });
    }

    fn paint_fuselage_seat_map(&mut self, ui: &mut Ui, in_theater: bool) {
        let bp = BoardingPassPalette::DEFAULT;
        let cab_w = if in_theater { 268.0_f32 } else { 236.0_f32 };
        let cab_h = if in_theater { 276.0_f32 } else { 224.0_f32 };
        let (rect, _) = ui.allocate_exact_size(vec2(cab_w, cab_h), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        let p = ui.painter();
        let cx = rect.center().x;
        let fuse_w = if in_theater { 156.0_f32 } else { 138.0_f32 };
        let half_w = fuse_w * 0.5_f32;
        let nose_y = rect.top() + 8.0_f32;
        let shoulder_y = nose_y + 48.0_f32;
        let tail_taper_y = rect.bottom() - 44.0_f32;
        let tail_y = rect.bottom() - 10.0_f32;
        let hull_fill = token_color(bp.seat_aisle);
        let hull_stroke = Stroke::new(1.2_f32, Color32::from_white_alpha(38));
        let wing_fill = token_color(bp.seat_avail);
        let stab_fill = token_color(bp.seat_occupied);
        let engine_fill = token_color(bp.seat_avail).lerp_to_gamma(Color32::WHITE, 0.06_f32);

        // Swept main wings + engine nacelles behind the fuselage
        let wing_root_top = rect.top() + rect.height() * 0.36_f32;
        let wing_root_bot = wing_root_top + 62.0_f32;
        let wing_tip_top = wing_root_top + 38.0_f32;
        let wing_tip_bot = wing_tip_top + 26.0_f32;
        for side in [-1.0_f32, 1.0_f32] {
            let wing_pts = vec![
                pos2(cx + side * (half_w - 4.0_f32), wing_root_top),
                pos2(cx + side * (cab_w * 0.49_f32), wing_tip_top),
                pos2(cx + side * (cab_w * 0.49_f32), wing_tip_bot),
                pos2(cx + side * (half_w - 4.0_f32), wing_root_bot),
            ];
            p.add(egui::Shape::convex_polygon(wing_pts, wing_fill, hull_stroke));
            // Engine nacelle pod
            let eng_x = cx + side * (half_w + 18.0_f32);
            let eng_r = Rect::from_center_size(pos2(eng_x, wing_root_top + 22.0_f32), vec2(12.0_f32, 24.0_f32));
            p.rect(eng_r, CornerRadius::same(4), engine_fill, hull_stroke, egui::StrokeKind::Inside);

            // Rear horizontal tailplane stabilizers
            let stab_top = tail_taper_y + 6.0_f32;
            let stab_pts = vec![
                pos2(cx + side * (half_w * 0.48_f32), stab_top),
                pos2(cx + side * (half_w + 28.0_f32), stab_top + 16.0_f32),
                pos2(cx + side * (half_w + 26.0_f32), stab_top + 28.0_f32),
                pos2(cx + side * (half_w * 0.28_f32), tail_y - 2.0_f32),
            ];
            p.add(egui::Shape::convex_polygon(stab_pts, stab_fill, hull_stroke));
        }

        // Tapered aerodynamic aircraft fuselage silhouette
        let mut hull = Vec::with_capacity(28);
        // Nose arc (left -> tip -> right)
        for i in 0..=10 {
            let t = i as f32 / 10.0_f32;
            let ang = std::f32::consts::PI * (1.0_f32 - t);
            let x = cx + ang.cos() * half_w;
            let y = shoulder_y - ang.sin() * (shoulder_y - nose_y);
            hull.push(pos2(x, y));
        }
        hull.push(pos2(cx + half_w, tail_taper_y));
        // Tail taper (right -> rear tip -> left)
        for i in 0..=6 {
            let t = i as f32 / 6.0_f32;
            let ang = t * std::f32::consts::PI;
            let x = cx + ang.cos() * (half_w * 0.56_f32);
            let y = tail_taper_y + ang.sin() * (tail_y - tail_taper_y);
            hull.push(pos2(x, y));
        }
        hull.push(pos2(cx - half_w, tail_taper_y));
        p.add(egui::Shape::convex_polygon(hull, hull_fill, hull_stroke));

        // Cockpit windshield panes (left & right swept glass)
        let glass_col = accent_color().gamma_multiply(0.55_f32);
        for side in [-1.0_f32, 1.0_f32] {
            let pane = vec![
                pos2(cx + side * 3.0_f32, nose_y + 12.0_f32),
                pos2(cx + side * 24.0_f32, nose_y + 20.0_f32),
                pos2(cx + side * 21.0_f32, nose_y + 29.0_f32),
                pos2(cx + side * 3.0_f32, nose_y + 23.0_f32),
            ];
            p.add(egui::Shape::convex_polygon(pane, glass_col, Stroke::new(0.8_f32, Color32::from_white_alpha(64))));
        }

        // Center aisle carpet runner
        let aisle_rect = Rect::from_min_max(
            pos2(cx - 8.0_f32, shoulder_y + 4.0_f32),
            pos2(cx + 8.0_f32, tail_taper_y - 4.0_f32),
        );
        p.rect_filled(aisle_rect, CornerRadius::same(4), Color32::from_white_alpha(10));

        let rows = SEAT_ROWS;
        let top_y = shoulder_y + 6.0_f32;
        let row_h = ((tail_taper_y - top_y - 6.0_f32) / rows as f32).min(26.0_f32);
        let seat_sz = (row_h * 0.78_f32).clamp(14.0_f32, 22.0_f32);
        let inner_r = grid::nested_radius(12.0_f32, 4.0_f32, 1.0_f32);
        let acc = accent_color();
        for r in 1..=rows {
            let cy = top_y + (r as f32 - 0.5_f32) * row_h;
            for (ci, ch) in SEAT_COLS.iter().enumerate() {
                let side_x = if ci < 2 {
                    cx - 12.0_f32 - (2 - ci) as f32 * (seat_sz + 3.0_f32) + seat_sz * 0.5_f32
                } else {
                    cx + 12.0_f32 + (ci - 2) as f32 * (seat_sz + 3.0_f32) + seat_sz * 0.5_f32
                };
                let sr = Rect::from_center_size(pos2(side_x, cy), Vec2::splat(seat_sz));
                let resp = ui.interact(sr, ui.id().with(("seat", r, *ch)), Sense::click());
                let is_sel = self.selected_seat_row == r && self.selected_seat_col == *ch;
                let occupied = !in_theater && (usize::from(r) * 7 + ci * 3) % 5 == 0 && !is_sel;
                let fill = if is_sel {
                    acc
                } else if occupied {
                    token_color(bp.seat_occupied)
                } else {
                    token_color(bp.seat_avail)
                };
                let sc = motion::tactile_scale(ui.ctx(), resp.id, resp.hovered(), resp.is_pointer_button_down_on());
                let draw_r = sr.scale_from_center(sc);
                // Sculpted seat cushion + top headrest bar
                ui.painter().rect_filled(draw_r, inner_r, fill);
                let headrest = Rect::from_min_size(
                    pos2(draw_r.left() + 3.0_f32, draw_r.top() + 1.5_f32),
                    vec2((draw_r.width() - 6.0_f32).max(4.0_f32), 3.0_f32),
                );
                ui.painter().rect_filled(headrest, CornerRadius::same(1), Color32::from_white_alpha(if is_sel { 95 } else { 32 }));
                if is_sel {
                    ui.painter().rect_stroke(draw_r.expand(2.0_f32), inner_r + 1.0_f32, Stroke::new(1.2_f32, Color32::WHITE), egui::StrokeKind::Inside);
                }
                if !occupied || is_sel {
                    ui.painter().text(
                        draw_r.center() + vec2(0.0_f32, 1.5_f32),
                        Align2::CENTER_CENTER,
                        format!("{r}{ch}"),
                        FontId::monospace((seat_sz * 0.36_f32).clamp(7.0_f32, 9.0_f32)),
                        if is_sel { Color32::WHITE } else { token_color(bp.shell_muted) },
                    );
                }
                if resp.clicked() && !occupied {
                    self.select_seat(r, *ch);
                }
            }
        }
    }

    fn show_boarding_pass_stage(&mut self, ctx: &egui::Context, ui: &mut Ui, slide_dx: f32) {
        let bp = BoardingPassPalette::DEFAULT;
        let shell_bg = token_color(bp.shell_bg);
        let from = self.from_airport();
        let to = self.to_airport();
        let max_r = ui.max_rect();
        let enter_p = motion::enter_progress(ctx, egui::Id::new("bp_stage_enter")).clamp(0.0_f32, 1.0_f32);

        let ctrl_bg = token_color(bp.seat_avail);
        ui.add_space(12.0_f32);
        let (hdr_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0_f32), Sense::hover());
        let left_slot = Rect::from_min_size(pos2(hdr_rect.left() + 16.0_f32 + slide_dx.max(0.0_f32), hdr_rect.top()), Vec2::splat(32.0_f32));
        let right_slot = Rect::from_min_size(pos2(hdr_rect.right() - 48.0_f32, hdr_rect.top()), Vec2::splat(32.0_f32));
        ui.scope_builder(egui::UiBuilder::new().max_rect(left_slot), |ui| {
            if round_hud_circle_button(ui, super::icons::IconKind::ChevronLeft, ctrl_bg, token_color(bp.shell_fg)).clicked() {
                if self.is_active() {
                    self.card_flipped = false;
                } else {
                    self.setup_stage = SetupStage::SeatPicker;
                }
            }
        });
        ui.painter().text(
            hdr_rect.center(),
            Align2::CENTER_CENTER,
            "BOARDING PASS",
            FontId::new(11.5_f32, semibold_family()),
            token_color(bp.shell_muted),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(right_slot), |ui| {
            if round_hud_circle_button(ui, super::icons::IconKind::Close, ctrl_bg, token_color(bp.shell_fg)).clicked() {
                self.map_expanded = false;
                self.card_flipped = false;
            }
        });

        ui.add_space(12.0_f32);
        // Same route header as the flight plan, with the codes arriving on split-flap tiles.
        let left_code = motion::split_flap_text(from.code, enter_p);
        let right_code = motion::split_flap_text(to.code, enter_p);
        let row = Rect::from_min_size(pos2(ui.max_rect().left() + 24.0_f32, ui.cursor().top()), vec2((ui.available_width() - 48.0_f32).max(160.0_f32), 52.0_f32));
        ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
            self.paint_route_hero(ui, &left_code, &right_code, false);
        });

        ui.add_space(10.0_f32);
        // Tactile vertical Boarding Pass card with cutouts, perforation, 3D tilt, barcode & flip.
        // Boarding happens only through the slide control below, so the ticket has one job: show the pass.
        let ticket_w = (max_r.width() - 48.0_f32).clamp(260.0_f32, 324.0_f32);
        let ticket_h = (max_r.height() - 188.0_f32).clamp(210.0_f32, 300.0_f32);
        let flip_p = motion::tween(ctx, egui::Id::new("bp_card_flip"), self.card_flipped as u8 as f32, 0.28_f32, motion::EASE_OUT);
        let (flip_sx, show_back) = motion::card_flip_scale_x(flip_p);

        ui.vertical_centered(|ui| {
            let (base_rect, resp) = ui.allocate_exact_size(vec2(ticket_w, ticket_h), Sense::click());
            if resp.clicked() {
                self.card_flipped = !self.card_flipped;
            }
            let ptr = ctx.input(|i| i.pointer.hover_pos());
            let tilt = motion::tilt_3d_spring(ctx, egui::Id::new("bp_tilt"), base_rect, ptr);
            let card_rect = Rect::from_center_size(
                base_rect.center() + vec2(tilt.x * 4.0_f32, tilt.y * 3.0_f32),
                vec2((base_rect.width() * flip_sx).max(16.0_f32), base_rect.height()),
            );
            let paint = ui.painter();
            paint.rect_filled(card_rect.translate(vec2(0.0_f32, 8.0_f32)), CornerRadius::same(20), Color32::from_black_alpha(70));
            paint.rect_filled(card_rect, CornerRadius::same(20), token_color(bp.ticket_paper));
            paint.rect_stroke(
                card_rect,
                CornerRadius::same(20),
                Stroke::new(1.0_f32, Color32::from_black_alpha(20)),
                egui::StrokeKind::Inside,
            );

            // Semicircular side notches & dashed perforation at 64% height (Kokonut NOTCH = 10.0 px)
            let perf_y = card_rect.top() + card_rect.height() * 0.64_f32;
            let notch_r = 10.0_f32;
            paint.circle_filled(pos2(card_rect.left(), perf_y), notch_r, shell_bg);
            paint.circle_filled(pos2(card_rect.right(), perf_y), notch_r, shell_bg);
            let dash_stroke = Stroke::new(1.2_f32, token_color(bp.perforation));
            let mut dx = card_rect.left() + 14.0_f32;
            while dx < card_rect.right() - 18.0_f32 {
                paint.line_segment([pos2(dx, perf_y), pos2((dx + 6.0_f32).min(card_rect.right() - 14.0_f32), perf_y)], dash_stroke);
                dx += 11.0_f32;
            }

            if flip_sx > 0.22_f32 {
                let ink = token_color(bp.ticket_ink);
                let muted = token_color(bp.ticket_muted);
                let l_col = card_rect.left() + 20.0_f32;
                let r_col = card_rect.left() + card_rect.width() * 0.56_f32;
                if !show_back {
                    let _ = r_col;
                    // Kokonut UI Boarding Pass header: Airline badge + Flight # + live Status Pill
                    let badge_c = pos2(l_col + 10.0_f32, card_rect.top() + 22.0_f32);
                    paint.circle_filled(badge_c, 10.0_f32, ink);
                    super::icons::paint_icon(paint, Rect::from_center_size(badge_c, Vec2::splat(11.0_f32)), super::icons::IconKind::Airplane, token_color(bp.ticket_paper));
                    paint.text(pos2(l_col + 26.0_f32, card_rect.top() + 22.0_f32), Align2::LEFT_CENTER, format!("NoteSys  {}", self.flight_number()), FontId::new(12.5_f32, semibold_family()), ink);

                    let bp_status = if self.is_active() {
                        super::motion_components::BpStatus::Boarding
                    } else {
                        super::motion_components::BpStatus::OnTime
                    };
                    let (st_bg, st_fg) = bp_status.colors(false);
                    let st_galley = paint.layout_no_wrap(bp_status.label().to_owned(), FontId::new(10.5_f32, semibold_family()), st_fg);
                    let st_w = st_galley.size().x + 16.0_f32;
                    let st_rect = Rect::from_min_size(pos2(card_rect.right() - 16.0_f32 - st_w, card_rect.top() + 12.0_f32), vec2(st_w, 20.0_f32));
                    paint.rect_filled(st_rect, CornerRadius::same(8), st_bg);
                    paint.text(st_rect.center(), Align2::CENTER_CENTER, bp_status.label(), FontId::new(10.5_f32, semibold_family()), st_fg);

                    // Kokonut UI 4-column split-flap grid (Gate / Boards / Seat / Duration)
                    let flap_id = egui::Id::new("kokonut_bp_flaps");
                    let mut flaps = ctx.data_mut(|d| d.get_temp::<super::motion_components::FlapTracker>(flap_id).unwrap_or_default());
                    let now_local = chrono::Local::now();
                    let board_time = now_local.format("%H:%M").to_string();
                    let gate_code = format!("B{:02}", (self.departure_idx + self.destination_idx * 3) % 36 + 1);
                    let cols = [
                        ("Gate", gate_code),
                        ("Boards", board_time),
                        ("Seat", self.seat_code()),
                        ("Duration", format!("{}m", self.minutes)),
                    ];
                    let col_w = (card_rect.width() - 40.0_f32) / 4.0_f32;
                    let grid_y = card_rect.top() + 50.0_f32;
                    let val_font = FontId::new(15.0_f32, mono_family());
                    for (ci, (lbl, val)) in cols.iter().enumerate() {
                        let fx = l_col + ci as f32 * col_w;
                        paint.text(pos2(fx, grid_y), Align2::LEFT_TOP, *lbl, FontId::proportional(10.0_f32), muted);
                        flaps.paint_flap(ctx, paint, lbl, val, pos2(fx, grid_y + 14.0_f32), &val_font, ink);
                    }
                    ctx.data_mut(|d| d.insert_temp(flap_id, flaps));

                    paint.text(
                        pos2(l_col, card_rect.top() + 104.0_f32),
                        Align2::LEFT_TOP,
                        format!("{}  ·  {} km  ·  Tap card to flip", self.intent.label(), great_circle_km(from, to)),
                        FontId::proportional(10.5_f32),
                        muted,
                    );

                    // Kokonut UI deterministic LCG barcode + passenger stamp
                    let bc_rect = Rect::from_min_max(
                        pos2(l_col, perf_y + 16.0_f32),
                        pos2(card_rect.right() - 104.0_f32, card_rect.bottom() - 14.0_f32),
                    );
                    let seed = format!("{}{}{}", self.flight_number(), from.code, to.code);
                    super::motion_components::paint_kokonut_barcode(paint, bc_rect, &seed, ink.gamma_multiply(0.90_f32));
                    paint.text(pos2(card_rect.right() - 18.0_f32, perf_y + 16.0_f32), Align2::RIGHT_TOP, "Passenger", FontId::proportional(9.5_f32), muted);
                    paint.text(pos2(card_rect.right() - 18.0_f32, perf_y + 29.0_f32), Align2::RIGHT_TOP, "Focus Pilot", FontId::new(11.5_f32, semibold_family()), ink);
                    paint.text(pos2(card_rect.right() - 18.0_f32, perf_y + 45.0_f32), Align2::RIGHT_TOP, now_local.format("%a, %d %b").to_string(), FontId::monospace(9.5_f32), muted);
                } else {
                    paint.text(pos2(l_col, card_rect.top() + 22.0_f32), Align2::LEFT_CENTER, "FLIGHT MANIFEST", FontId::new(11.5_f32, semibold_family()), muted);
                    let goal = if self.destination.trim().is_empty() { self.intent.label() } else { self.destination.trim() };
                    paint.text(pos2(l_col, card_rect.top() + 56.0_f32), Align2::LEFT_CENTER, goal, FontId::new(14.5_f32, semibold_family()), ink);
                    paint.text(pos2(l_col, card_rect.top() + 82.0_f32), Align2::LEFT_CENTER, format!("Distance: {} km great-circle", great_circle_km(from, to)), FontId::proportional(12.0_f32), muted);
                    paint.text(pos2(l_col, card_rect.top() + 104.0_f32), Align2::LEFT_CENTER, format!("Passport flights logged: {}", self.log.len()), FontId::proportional(12.0_f32), muted);
                    paint.text(pos2(card_rect.center().x, perf_y + 34.0_f32), Align2::CENTER_CENTER, "Click ticket to flip back", FontId::proportional(11.5_f32), muted);
                }
            }
        });

        ui.add_space(10.0_f32);
        // Bottom full-width `Tear & Board` pill button
        ui.vertical_centered(|ui| {
            let launch_confirmed = if self.is_active() {
                let btn_w = (max_r.width() - 48.0_f32).clamp(260.0_f32, 324.0_f32);
                let (b_rect, b_resp) = ui.allocate_exact_size(vec2(btn_w, 40.0_f32), Sense::click());
                let sc = motion::tactile_scale(ctx, b_resp.id, b_resp.hovered(), b_resp.is_pointer_button_down_on());
                let body = b_rect.scale_from_center(sc);
                ui.painter().rect_filled(body, body.height() * 0.5_f32, token_color(bp.ticket_paper));
                ui.painter().text(body.center(), Align2::CENTER_CENTER, "Return to Live Map", FontId::new(14.0_f32, semibold_family()), token_color(bp.ticket_ink));
                b_resp.clicked()
            } else {
                super::kokonut_suite::slide_to_confirm(ui, egui::Id::new("flight_bp_slide_board"), "Slide to board flight")
            };
            if launch_confirmed {
                if self.is_active() {
                    self.card_flipped = false;
                    self.setup_stage = SetupStage::Destination;
                } else {
                    self.card_flipped = false;
                    self.setup_stage = SetupStage::BuckleUp;
                    self.boarding_launch_at = Some(ctx.input(|i| i.time));
                }
            }
        });
    }

    fn show_live_map_stage(&mut self, ctx: &egui::Context, ui: &mut Ui, pal: FlightPalette, bp: BoardingPassPalette) {
        let now = Instant::now();
        let remaining = match self.phase {
            Phase::Flying(end) => end.saturating_duration_since(now),
            Phase::Paused(t) => t,
            _ => Duration::ZERO,
        };
        let paused = matches!(self.phase, Phase::Paused(_));
        let progress = (1.0_f32 - remaining.as_secs_f32() / self.duration().as_secs_f32()).clamp(0.0_f32, 1.0_f32);
        let from = self.from_airport();
        let to = self.to_airport();

        if let Some(t0) = self.boarding_launch_at {
            let elapsed = (ctx.input(|i| i.time) - t0) as f32;
            if elapsed < 0.42_f32 && !motion::reduced(ctx) {
                let (_zscale, _zalpha) = motion::zoom_through_transform(elapsed / 0.42_f32);
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
            } else {
                self.boarding_launch_at = None;
            }
        }

        let ink = token_color(bp.shell_fg);
        let muted = token_color(bp.shell_muted);
        let well_bg = token_color(bp.seat_aisle);
        let ctrl_bg = token_color(bp.seat_avail);
        let success_col = token_color(design_palette().success);
        let warn_col = status_warning();

        Frame::new()
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                // 1. Focus Flight 2.0 Header: Flight Number + Live Status Pill + Give Up / Collapse
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0_f32;
                    let (ar, _) = ui.allocate_exact_size(Vec2::splat(16.0_f32), Sense::hover());
                    super::icons::paint_icon(ui.painter(), ar, super::icons::IconKind::Airplane, accent_color());
                    ui.label(
                        RichText::new(self.flight_number())
                            .size(13.5_f32)
                            .family(semibold_family())
                            .color(ink),
                    );
                    let status_col = if paused { warn_col } else { success_col };
                    let status_txt = if paused { "PAUSED" } else { "IN FLIGHT" };
                    super::widgets::status_pill(ui, status_txt, status_col);

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if round_hud_circle_button(ui, super::icons::IconKind::Minus, ctrl_bg, ink)
                            .on_hover_text("Collapse to Mini HUD")
                            .clicked()
                        {
                            self.map_expanded = false;
                            self.pure_focus_hud = true;
                        }
                        let g_label = if self.give_up_confirm { "Confirm" } else { "Give up" };
                        let g_fill = if self.give_up_confirm { ACCENT_DANGER } else { ctrl_bg };
                        let g_fg = if self.give_up_confirm { Color32::WHITE } else { ink };
                        if hud_pill_button(ui, g_label, g_fill, g_fg).clicked() {
                            if self.give_up_confirm {
                                self.phase = Phase::Ready;
                                self.setup_stage = SetupStage::Destination;
                                self.give_up_confirm = false;
                                if self.ambient_sound {
                                    self.ambient_sound = false;
                                    stop_cabin_audio();
                                }
                            } else {
                                self.give_up_confirm = true;
                            }
                        }
                    });
                });
                ui.add_space(10.0_f32);

                // 2. Rounded Aspect-Ratio-Correct Live Route Map
                let map_w = ui.available_width().max(240.0_f32);
                let map_h = 196.0_f32;
                let (map_rect, _) = ui.allocate_exact_size(vec2(map_w, map_h), Sense::hover());
                let map_paint = ui.painter_at(map_rect);
                paint_stylized_atlas(ctx, &map_paint, map_rect, pal, from, to, progress, self.follow_plane);
                if let Some(ts) = self.theme_transition_at {
                    let dt = (ctx.input(|i| i.time) - ts) as f32;
                    if dt < 0.30_f32 && !motion::reduced(ctx) {
                        motion::shape_transition_paint(&map_paint, map_rect, dt / 0.30_f32, token_color(pal.contrail).gamma_multiply(0.28_f32));
                        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
                    } else {
                        self.theme_transition_at = None;
                    }
                }
                map_paint.rect_stroke(
                    map_rect,
                    CornerRadius::same(16),
                    Stroke::new(1.0_f32, Color32::from_white_alpha(28)),
                    egui::StrokeKind::Inside,
                );
                ui.add_space(12.0_f32);

                // 3. 4-Stage Milestone Progress Tracker (Nexus UI Order Tracking / Kokonut AI Order Status)
                let stages = ["Departed", "Cruising", "Approach", "Landed"];
                let active_stage = if progress >= 0.99 {
                    3usize
                } else if progress >= 0.75 {
                    2usize
                } else if progress >= 0.12 {
                    1usize
                } else {
                    0usize
                };
                Frame::new()
                    .fill(well_bg)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(16, 12))
                    .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                    .show(ui, |ui| {
                        let km_total = great_circle_km(from, to);
                        let km_done = motion::count_up_u32(ctx, egui::Id::new("flight_km_live"), (km_total as f32 * progress).round() as u32, 0.25_f32);
                        let pct = (progress * 100.0_f32).round() as u32;

                        // Same route header as every other stage.
                        self.paint_route_hero(ui, from.code, to.code, false);
                        ui.add_space(8.0_f32);

                        // Live milestone bar
                        let bar_w = ui.available_width().max(180.0_f32);
                        let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 28.0_f32), Sense::hover());
                        let p = ui.painter();
                        let line_y = bar_rect.top() + 8.0_f32;
                        let x0 = bar_rect.left() + 10.0_f32;
                        let x1 = bar_rect.right() - 10.0_f32;
                        p.line_segment([pos2(x0, line_y), pos2(x1, line_y)], Stroke::new(3.0_f32, Color32::from_white_alpha(26)));
                        let fill_x = x0 + (x1 - x0) * progress;
                        p.line_segment([pos2(x0, line_y), pos2(fill_x, line_y)], Stroke::new(3.0_f32, accent_color()));
                        for (si, lbl) in stages.iter().enumerate() {
                            let sx = x0 + (x1 - x0) * (si as f32 / (stages.len() - 1) as f32);
                            let reached = si <= active_stage;
                            let dot_col = if reached { accent_color() } else { Color32::from_white_alpha(64) };
                            p.circle_filled(pos2(sx, line_y), if si == active_stage { 5.0_f32 } else { 3.5_f32 }, dot_col);
                            let align = if si == 0 {
                                Align2::LEFT_BOTTOM
                            } else if si == stages.len() - 1 {
                                Align2::RIGHT_BOTTOM
                            } else {
                                Align2::CENTER_BOTTOM
                            };
                            p.text(
                                pos2(sx, bar_rect.bottom()),
                                align,
                                *lbl,
                                FontId::proportional(10.0_f32),
                                if si == active_stage { ink } else { muted },
                            );
                        }
                        ui.add_space(8.0_f32);

                        // Countdown odometer + km telemetry
                        ui.horizontal(|ui| {
                            let secs_rem = remaining.as_secs().saturating_add(u64::from(remaining.subsec_nanos() != 0));
                            super::nsm::odometer(
                                ui,
                                egui::Id::new("flight_live_odometer"),
                                secs_rem,
                                secs_rem >= 3600,
                                17.0,
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{km_done} / {km_total} km · {pct}%"))
                                        .size(11.0_f32)
                                        .family(mono_family())
                                        .color(muted),
                                );
                            });
                        });
                    });

                if self.ambient_sound {
                    ui.add_space(8.0_f32);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Cabin audio").size(11.5_f32).color(muted));
                        if ui.add(widgets::LiquidSlider::new(&mut self.ambient_volume, 0..=100).text("").suffix("%").width(140.0)).changed() {
                            set_cabin_gain(self.ambient_volume);
                        }
                    });
                }

                ui.add_space(10.0_f32);

                // 4. Centered Action Controls Row (no right-edge tooltip clipping!)
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0_f32;
                    let p_lbl = if paused { "Resume" } else { "Pause" };
                    let p_bg = if paused { accent_color() } else { ctrl_bg };
                    let p_fg = if paused { Color32::WHITE } else { ink };
                    if hud_pill_button(ui, p_lbl, p_bg, p_fg).clicked() {
                        match self.phase {
                            Phase::Flying(_) => self.phase = Phase::Paused(remaining),
                            Phase::Paused(t) => self.phase = Phase::Flying(now + t),
                            _ => {}
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0_f32;
                        let pill_accent = accent_color();
                        if squircle_hud_button(ui, "map_bp", super::icons::IconKind::Ticket, false, ctrl_bg, ink, pill_accent)
                            .on_hover_text("Boarding Pass")
                            .clicked()
                        {
                            self.setup_stage = SetupStage::BoardingPass;
                            self.card_flipped = true;
                        }
                        if squircle_hud_button(ui, "map_thm", super::icons::IconKind::PaletteFun, false, ctrl_bg, ink, pill_accent)
                            .on_hover_text("Atlas Theme")
                            .clicked()
                        {
                            self.cycle_theme();
                            self.theme_transition_at = Some(ctx.input(|i| i.time));
                        }
                        if squircle_hud_button(ui, "map_snd", super::icons::IconKind::MusicNote, self.ambient_sound, ctrl_bg, ink, pill_accent)
                            .on_hover_text("Cabin Audio")
                            .clicked()
                        {
                            if self.ambient_sound {
                                self.ambient_sound = false;
                                stop_cabin_audio();
                            } else {
                                set_cabin_gain(self.ambient_volume);
                                self.ambient_sound = start_cabin_audio();
                            }
                        }
                        if squircle_hud_button(
                            ui,
                            "map_cam",
                            if self.follow_plane { super::icons::IconKind::Compass } else { super::icons::IconKind::Globe },
                            self.follow_plane,
                            ctrl_bg,
                            ink,
                            pill_accent,
                        )
                            .on_hover_text("Follow Plane")
                            .clicked()
                        {
                            self.follow_plane = !self.follow_plane;
                        }
                    });
                });
            });
    }

    fn show_touchdown_stage(&mut self, ctx: &egui::Context, ui: &mut Ui, bp: BoardingPassPalette) {
        self.show_theater_header(ui, "TOUCHDOWN");
        let pal = design_palette();
        let green = token_color(pal.success);
        ui.add_space(48.0_f32);
        ui.vertical_centered(|ui| {
            let (check_r, _) = ui.allocate_exact_size(Vec2::splat(64.0_f32), Sense::hover());
            let p = motion::tween(ctx, egui::Id::new(("touchdown_ok", self.touchdown_gen)), 1.0_f32, 0.35_f32, motion::EASE_OUT);
            ui.painter().circle_filled(check_r.center(), 28.0_f32, green.gamma_multiply(0.18_f32));
            ui.painter().circle_stroke(check_r.center(), 28.0_f32, Stroke::new(2.0_f32, green));
            motion::paint_drawn_checkmark(ui.painter(), check_r.center(), 28.0_f32, p, green, 3.0_f32);
            motion::paint_particle_burst(ctx, ui.painter(), check_r.center(), self.touchdown_gen, accent_color(), 14);

            ui.add_space(12.0_f32);
            ui.label(RichText::new(format!("Arrived in {}", self.to_airport().city)).size(24.0_f32).family(semibold_family()).color(token_color(bp.shell_fg)));
            let km = motion::count_up_u32(ctx, egui::Id::new(("td_km", self.touchdown_gen)), great_circle_km(self.from_airport(), self.to_airport()), 0.55_f32);
            let mins = motion::count_up_u32(ctx, egui::Id::new(("td_min", self.touchdown_gen)), u32::from(self.minutes), 0.45_f32);
            ui.add_space(6.0_f32);
            ui.label(RichText::new(format!("{km} km flown  ·  {mins} focus min  ·  Seat {}", self.seat_code())).size(14.0_f32).color(token_color(bp.shell_muted)));
            if let Some(last) = self.log.last() {
                ui.add_space(24.0_f32);
                Frame::new()
                    .fill(token_color(bp.seat_aisle))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(16, 12))
                    .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(18)))
                    .show(ui, |ui| {
                        ui.set_width((ui.available_width() - 48.0_f32).max(160.0_f32));
                        ui.label(RichText::new(&last.goal).size(13.0_f32).family(semibold_family()).color(token_color(bp.shell_fg)));
                        ui.add_space(4.0_f32);
                        let hours = self.total_minutes / 60;
                        let rest = self.total_minutes % 60;
                        let flights = self.log.len();
                        let noun = if flights == 1 { "flight" } else { "flights" };
                        ui.label(
                            RichText::new(format!("Passport  ·  {flights} {noun}  ·  {hours}h {rest:02}m total"))
                                .size(11.5_f32)
                                .color(token_color(bp.shell_muted)),
                        );
                    });
            }
        });
        let spare = ui.available_height() - BTN_HEIGHT - 16.0_f32;
        ui.add_space(spare.max(16.0_f32));
        let row = Rect::from_min_size(pos2(ui.max_rect().left() + 16.0_f32, ui.cursor().top()), vec2((ui.available_width() - 32.0_f32).max(120.0_f32), BTN_HEIGHT));
        ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
            if widgets::full_width_button(ui, Some(super::icons::IconKind::Airplane), "Book next flight", true, false).clicked() {
                self.phase = Phase::Ready;
                self.setup_stage = SetupStage::Destination;
                self.card_flipped = false;
            }
        });
    }
}

/// Formats `total_secs` into `MM:SS` on a stack buffer with zero heap allocations.
fn format_mm_ss_stack(total_secs: u64, buf: &mut [u8; 8]) -> &str {
    let mins = (total_secs / 60).min(999);
    let secs = total_secs % 60;
    let len = if mins >= 100 {
        buf[0] = b'0' + ((mins / 100) % 10) as u8;
        buf[1] = b'0' + ((mins / 10) % 10) as u8;
        buf[2] = b'0' + (mins % 10) as u8;
        buf[3] = b':';
        buf[4] = b'0' + (secs / 10) as u8;
        buf[5] = b'0' + (secs % 10) as u8;
        6
    } else {
        buf[0] = b'0' + (mins / 10) as u8;
        buf[1] = b'0' + (mins % 10) as u8;
        buf[2] = b':';
        buf[3] = b'0' + (secs / 10) as u8;
        buf[4] = b'0' + (secs % 10) as u8;
        5
    };
    std::str::from_utf8(&buf[..len]).unwrap_or("00:00")
}

#[allow(dead_code)]
fn paint_dashed_circle(paint: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    const DASHES: usize = 36;
    for i in (0..DASHES).step_by(2) {
        let a0 = (i as f32 / DASHES as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / DASHES as f32) * std::f32::consts::TAU;
        let p0 = center + vec2(a0.cos(), a0.sin()) * radius;
        let p1 = center + vec2(a1.cos(), a1.sin()) * radius;
        paint.line_segment([p0, p1], Stroke::new(1.5_f32, color));
    }
}

fn round_hud_circle_button(ui: &mut Ui, icon: super::icons::IconKind, fill: Color32, fg: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0_f32), Sense::click());
    let sc = motion::tactile_scale(ui.ctx(), resp.id, resp.hovered(), resp.is_pointer_button_down_on());
    let c = rect.center();
    let rad = 15.0_f32 * sc;
    ui.painter().circle_filled(c, rad, fill.to_opaque());
    ui.painter().circle_stroke(c, rad, Stroke::new(1.0_f32, Color32::from_white_alpha(36)));
    let ir = Rect::from_center_size(c, Vec2::splat(14.0_f32 * sc));
    super::icons::paint_icon(ui.painter(), ir, icon, fg);
    resp
}

fn hud_pill_button(ui: &mut Ui, text: &str, fill: Color32, fg: Color32) -> egui::Response {
    let font = FontId::new(12.5_f32, semibold_family());
    let tw = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), fg).size().x;
    let (rect, resp) = ui.allocate_exact_size(vec2((tw + 26.0_f32).max(84.0_f32), 32.0_f32), Sense::click());
    let sc = motion::tactile_scale(ui.ctx(), resp.id, resp.hovered(), resp.is_pointer_button_down_on());
    let r = rect.scale_from_center(sc);
    ui.painter().rect(
        r,
        r.height() * 0.5_f32,
        fill,
        Stroke::new(1.0_f32, Color32::from_white_alpha(24)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font, fg);
    resp
}

/// Small icon + label pill that reads as on (accent tint) or off (plain well).
fn toggle_chip(
    ui: &mut Ui,
    icon: super::icons::IconKind,
    text: &str,
    on: bool,
    fill: Color32,
    fg: Color32,
    muted: Color32,
) -> egui::Response {
    let font = FontId::new(11.5_f32, semibold_family());
    let tw = ui.painter().layout_no_wrap(text.to_owned(), font.clone(), fg).size().x;
    let (rect, resp) = ui.allocate_exact_size(vec2(tw + 44.0_f32, 28.0_f32), Sense::click());
    let sc = motion::tactile_scale(ui.ctx(), resp.id, resp.hovered(), resp.is_pointer_button_down_on());
    let r = rect.scale_from_center(sc);
    let accent = accent_color();
    let (bg, rim, ink) = if on {
        (accent.gamma_multiply(0.22_f32), accent.gamma_multiply(0.7_f32), fg)
    } else {
        (fill, Color32::from_white_alpha(20), muted)
    };
    ui.painter().rect(r, r.height() * 0.5_f32, bg, Stroke::new(1.0_f32, rim), egui::StrokeKind::Inside);
    let icon_rect = Rect::from_center_size(pos2(r.left() + 18.0_f32, r.center().y), Vec2::splat(14.0_f32));
    super::icons::paint_icon(ui.painter(), icon_rect, icon, if on { accent } else { muted });
    ui.painter().text(pos2(r.left() + 32.0_f32, r.center().y), Align2::LEFT_CENTER, text, font, ink);
    resp
}

fn squircle_hud_button(
    ui: &mut Ui,
    salt: &str,
    icon: super::icons::IconKind,
    active: bool,
    glass: Color32,
    ink: Color32,
    accent: Color32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(36.0_f32), Sense::click());
    let sc = motion::tactile_scale(ui.ctx(), ui.id().with(salt), resp.hovered(), resp.is_pointer_button_down_on());
    let r = rect.scale_from_center(sc);
    let corner = grid::nested_radius(16.0_f32, 4.0_f32, 0.0_f32);
    let fill = if active { accent } else { glass };
    let fg = if active { Color32::WHITE } else { ink };
    ui.painter().rect(
        r,
        corner,
        fill,
        Stroke::new(1.0_f32, Color32::from_white_alpha(26)),
        egui::StrokeKind::Inside,
    );
    super::icons::paint_icon(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(18.0_f32 * sc)), icon, fg);
    resp
}

const ATLAS_W: usize = 2048;
const ATLAS_H: usize = 1024;

/// Detailed Natural Earth-style coastline polygons `(lon_deg, lat_deg)` for all continents and major islands.
const WORLD_COASTLINES: &[&[(f32, f32)]] = &[
    // North America & Central America
    &[
        (-168.0, 65.6), (-162.5, 66.8), (-166.2, 68.3), (-156.5, 71.3), (-141.0, 69.8), (-133.0, 69.4),
        (-123.5, 69.8), (-106.0, 68.8), (-94.5, 68.5), (-82.0, 66.5), (-89.5, 63.0), (-94.0, 58.8),
        (-87.0, 56.8), (-79.5, 51.5), (-77.5, 56.0), (-78.0, 62.5), (-65.0, 60.0), (-55.6, 52.0),
        (-60.0, 47.0), (-67.0, 45.0), (-70.0, 41.8), (-74.0, 40.5), (-75.8, 36.8), (-81.2, 31.0),
        (-80.2, 25.4), (-82.4, 27.8), (-84.2, 30.0), (-89.2, 29.2), (-94.5, 29.5), (-97.2, 26.0),
        (-96.2, 19.2), (-90.5, 21.3), (-87.0, 21.4), (-88.2, 16.0), (-83.4, 14.5), (-83.0, 9.8),
        (-77.5, 8.6), (-79.5, 8.9), (-85.6, 10.6), (-92.2, 14.6), (-100.0, 16.8), (-105.5, 20.6),
        (-107.2, 24.0), (-112.5, 29.5), (-114.2, 31.2), (-110.0, 23.0), (-112.5, 26.0), (-117.1, 32.5),
        (-122.5, 37.8), (-124.4, 42.8), (-124.7, 48.4), (-128.5, 52.0), (-133.0, 55.5), (-138.0, 59.2),
        (-148.0, 60.2), (-154.0, 58.0), (-162.5, 55.0), (-158.0, 59.0), (-165.0, 60.8), (-161.5, 63.5),
    ],
    // Greenland
    &[
        (-52.0, 60.0), (-43.0, 60.1), (-37.0, 65.6), (-22.0, 70.2), (-19.0, 76.5), (-12.5, 81.4),
        (-30.0, 83.4), (-52.0, 82.5), (-68.0, 79.0), (-72.0, 76.5), (-56.0, 72.5), (-53.5, 67.5),
    ],
    // Baffin & Ellesmere Arctic islands
    &[(-79.0, 73.5), (-62.0, 66.5), (-65.0, 62.5), (-76.0, 64.5), (-82.0, 70.0)],
    &[(-86.0, 82.0), (-63.0, 82.5), (-75.0, 76.5), (-90.0, 77.0)],
    // Cuba & Hispaniola
    &[(-84.9, 21.9), (-79.5, 23.1), (-74.2, 20.2), (-77.7, 19.9), (-82.5, 22.3)],
    &[(-74.4, 18.4), (-71.5, 19.8), (-68.4, 18.6), (-71.4, 17.6)],
    // Iceland
    &[(-24.2, 65.5), (-18.0, 66.2), (-13.6, 65.2), (-16.0, 63.8), (-22.5, 63.9)],
    // South America
    &[
        (-77.5, 8.6), (-75.5, 10.8), (-71.5, 12.1), (-68.0, 10.6), (-61.8, 10.6), (-55.0, 5.8),
        (-49.5, 1.2), (-44.0, -2.5), (-35.0, -5.8), (-34.8, -8.2), (-38.5, -13.0), (-41.0, -22.0),
        (-48.5, -26.5), (-53.5, -33.8), (-57.5, -35.2), (-62.0, -40.5), (-65.2, -43.5), (-67.5, -47.0),
        (-68.5, -52.5), (-66.0, -55.0), (-71.0, -55.5), (-74.8, -52.5), (-74.0, -45.5), (-73.2, -41.5),
        (-71.6, -33.0), (-70.6, -23.5), (-71.5, -17.0), (-77.2, -12.0), (-81.2, -5.0), (-79.9, -2.2),
        (-78.0, 3.0),
    ],
    // Continental Europe (Iberia -> France -> North Sea -> Scandinavia -> Black Sea -> Italy boot -> Alps)
    &[
        (-9.3, 38.7), (-9.2, 43.0), (-2.0, 43.4), (-4.6, 48.3), (2.0, 51.0), (5.5, 53.3), (8.6, 54.0),
        (8.1, 57.1), (10.6, 57.7), (12.6, 55.6), (11.5, 57.8), (5.2, 60.4), (7.5, 63.5), (15.0, 68.5),
        (25.8, 71.1), (31.0, 70.1), (41.0, 67.5), (43.5, 66.0), (35.5, 64.5), (27.5, 60.5),
        (21.5, 60.4), (24.5, 65.5), (17.5, 61.5), (18.2, 59.3), (16.5, 56.2), (13.0, 55.4),
        (19.0, 54.4), (24.0, 57.5), (27.5, 59.5), (40.0, 66.0), (60.0, 69.5), (60.0, 52.0),
        (46.0, 46.5), (39.0, 47.2), (35.5, 44.5), (30.5, 46.2), (28.0, 42.0), (29.0, 41.0),
        (26.0, 40.5), (24.0, 38.0), (22.5, 36.5), (20.5, 39.0), (19.3, 42.0), (15.5, 44.5),
        (13.8, 45.6), (12.5, 44.2), (16.5, 41.2), (18.4, 40.1), (15.8, 38.0), (13.6, 40.8),
        (10.5, 43.8), (7.6, 43.8), (3.2, 42.5), (0.2, 38.8), (-5.4, 36.0), (-8.9, 37.0),
    ],
    // Great Britain & Ireland
    &[
        (-5.6, 50.1), (-3.0, 51.4), (-5.2, 52.0), (-3.2, 53.4), (-5.0, 55.0), (-6.1, 56.8),
        (-5.0, 58.6), (-2.0, 57.7), (-1.4, 55.0), (0.3, 53.0), (1.7, 52.5), (1.4, 51.1), (-1.2, 50.7),
    ],
    &[(-10.2, 51.6), (-9.8, 54.3), (-6.1, 55.2), (-6.0, 53.3), (-6.3, 52.2), (-8.5, 51.8)],
    // Sicily & Sardinia
    &[(12.4, 37.9), (15.6, 38.2), (15.1, 36.7), (13.0, 37.4)],
    &[(8.3, 41.2), (9.7, 41.1), (9.6, 39.2), (8.4, 39.1)],
    // Africa
    &[
        (-5.8, 35.8), (3.0, 36.8), (11.0, 37.2), (11.5, 33.2), (20.0, 31.2), (32.5, 31.3),
        (34.5, 27.8), (38.5, 20.0), (43.4, 12.6), (51.3, 11.9), (49.0, 6.0), (41.5, -1.5),
        (40.5, -10.5), (35.0, -19.8), (35.5, -24.0), (31.0, -29.8), (25.6, -34.0), (18.4, -34.4),
        (15.0, -26.0), (12.0, -16.0), (13.2, -8.8), (9.4, 0.4), (8.5, 4.5), (3.4, 6.4),
        (-4.0, 5.2), (-7.8, 4.4), (-13.3, 8.5), (-17.5, 14.7), (-16.0, 21.0), (-13.2, 27.2), (-9.6, 30.4),
    ],
    // Madagascar
    &[(49.3, -12.0), (50.4, -15.5), (47.5, -24.8), (44.0, -25.2), (43.3, -21.0), (46.3, -15.6)],
    // Eurasia / Asia mainland
    &[
        (26.2, 40.0), (36.0, 41.8), (41.5, 41.6), (40.5, 46.5), (50.0, 44.5), (53.5, 38.0),
        (60.0, 52.0), (60.0, 69.5), (72.0, 72.5), (84.0, 73.5), (104.0, 77.6), (126.0, 73.5),
        (142.0, 72.5), (162.0, 69.8), (179.0, 66.5), (170.0, 60.0), (162.0, 56.0), (156.8, 51.0),
        (155.0, 60.0), (141.0, 59.2), (141.5, 53.0), (135.5, 44.0), (129.0, 40.5), (129.2, 35.1),
        (126.2, 34.8), (126.6, 37.8), (122.0, 39.5), (118.0, 38.8), (122.5, 37.3), (120.5, 34.0),
        (122.0, 31.0), (120.0, 26.0), (114.2, 22.3), (108.5, 21.4), (109.2, 13.0), (105.0, 8.6),
        (100.5, 13.5), (103.8, 1.3), (99.8, 6.4), (98.4, 10.0), (96.5, 16.5), (92.2, 21.0),
        (88.0, 22.0), (80.3, 13.1), (77.5, 8.1), (72.8, 19.0), (69.0, 22.5), (67.0, 24.8),
        (57.0, 25.4), (50.0, 29.8), (56.4, 26.2), (59.8, 22.5), (54.0, 17.0), (45.0, 12.8),
        (43.3, 12.7), (39.0, 21.5), (34.6, 28.0), (35.5, 33.8), (36.0, 36.8), (27.1, 38.4),
    ],
    // Sri Lanka & Taiwan
    &[(79.8, 9.6), (81.8, 7.6), (80.6, 6.0), (79.7, 7.2)],
    &[(121.5, 25.1), (121.9, 24.0), (120.8, 21.9), (120.1, 23.4)],
    // Japan: Hokkaido, Honshu, Kyushu
    &[(141.6, 45.4), (145.6, 43.3), (143.2, 42.0), (140.2, 41.5), (140.0, 43.8)],
    &[(141.4, 41.3), (140.8, 35.8), (138.8, 34.6), (135.2, 34.5), (131.0, 34.0), (133.5, 35.6), (137.0, 37.4), (140.0, 40.5)],
    &[(130.0, 33.8), (131.8, 33.2), (131.0, 31.1), (129.6, 32.8)],
    // Philippines: Luzon & Mindanao
    &[(120.6, 18.5), (122.4, 16.5), (123.9, 13.0), (120.2, 14.0), (119.8, 16.3)],
    &[(125.5, 9.8), (126.5, 7.2), (124.2, 5.6), (122.0, 6.9), (123.5, 8.6)],
    // Indonesia & New Guinea: Sumatra, Java, Borneo, Sulawesi, New Guinea
    &[(95.3, 5.5), (99.6, 2.5), (104.5, -1.5), (105.8, -5.8), (102.2, -4.0), (97.2, 1.5)],
    &[(105.3, -6.1), (114.4, -7.8), (114.2, -8.7), (106.0, -7.2)],
    &[(117.2, 6.9), (118.9, 4.5), (117.5, -1.5), (115.6, -3.8), (110.2, -3.0), (109.0, 1.8), (113.5, 3.3)],
    &[(125.0, 1.6), (123.0, -4.5), (119.4, -5.5), (119.0, -1.0), (121.2, 1.2)],
    &[(131.0, -1.5), (137.5, -2.0), (145.8, -5.5), (150.6, -10.5), (143.0, -9.0), (138.0, -8.2), (133.5, -4.2)],
    // Australia & Tasmania
    &[
        (129.0, -14.8), (136.5, -12.2), (136.0, -15.5), (141.0, -17.4), (142.5, -10.7), (145.6, -15.5),
        (150.5, -22.5), (153.6, -28.2), (150.0, -37.5), (144.8, -38.4), (138.5, -35.6), (135.5, -34.8),
        (129.0, -31.8), (121.9, -33.9), (115.1, -34.3), (115.8, -31.9), (113.6, -25.0), (119.5, -20.0), (122.2, -17.9),
    ],
    &[(144.7, -40.8), (148.3, -41.0), (147.2, -43.5), (145.2, -42.5)],
    // New Zealand: North & South Islands
    &[(172.7, -34.4), (178.5, -37.7), (177.9, -39.0), (175.3, -41.5), (173.8, -39.1), (174.4, -36.5)],
    &[(172.8, -40.5), (174.3, -41.6), (171.2, -44.4), (168.4, -46.6), (166.5, -46.1), (169.5, -43.0)],
];

const REAL_WORLD_LAND_PNG: &[u8] = include_bytes!("../../assets/knowledge/world-land.png");

pub(crate) fn rasterize_world_atlas(pal: FlightPalette) -> egui::ColorImage {
    let w = ATLAS_W;
    let h = ATLAS_H;
    let mut mask = vec![0u8; w * h];

    // Decode the embedded 2048x1024 Natural Earth 1:110m landmass mask for crisp real-world geography
    let decoded_ok = if let Ok(img) = image::load_from_memory(REAL_WORLD_LAND_PNG) {
        let rgba = img.to_rgba8();
        let (sw, sh) = rgba.dimensions();
        if sw > 0 && sh > 0 {
            let raw = rgba.as_raw();
            for y in 0..h {
                let sy = ((y as u64 * sh as u64) / h as u64).min(sh as u64 - 1) as usize;
                let row_off = y * w;
                let srow_off = sy * sw as usize;
                for x in 0..w {
                    let sx = ((x as u64 * sw as u64) / w as u64).min(sw as u64 - 1) as usize;
                    let alpha = raw[(srow_off + sx) * 4 + 3];
                    mask[row_off + x] = u8::from(alpha > 96);
                }
            }
            true
        } else {
            false
        }
    } else {
        false
    };

    if !decoded_ok {
        let mut xs = Vec::with_capacity(64);
        for y in 0..h {
            let lat = 90.0_f32 - (y as f32 + 0.5_f32) * (180.0_f32 / h as f32);
            xs.clear();
            for poly in WORLD_COASTLINES {
                let n = poly.len();
                if n < 3 { continue; }
                for i in 0..n {
                    let (lon0, lat0) = poly[i];
                    let (lon1, lat1) = poly[(i + 1) % n];
                    if (lat0 <= lat && lat1 > lat) || (lat1 <= lat && lat0 > lat) {
                        let t = (lat - lat0) / (lat1 - lat0);
                        let lon = lon0 + t * (lon1 - lon0);
                        xs.push(((lon + 180.0_f32) / 360.0_f32 * w as f32).clamp(0.0_f32, w as f32));
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            let row_off = y * w;
            for pair in xs.chunks_exact(2) {
                let x0 = (pair[0].floor() as isize).clamp(0, w as isize) as usize;
                let x1 = (pair[1].ceil() as isize).clamp(0, w as isize) as usize;
                for x in x0..x1 {
                    mask[row_off + x] ^= 1;
                }
            }
        }
    }

    // Sleek Dotted World Map: pure dark/black sea + subtle dark continent base + crisp circular dots.
    let sea_col = Color32::from_rgb(5, 6, 9);
    let land_base_col = Color32::from_rgb(16, 19, 25);
    let dot_bright = Color32::from_rgb(220, 225, 235);
    let dot_coast = Color32::from_rgb(138, 146, 160);
    let _ = pal;

    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let c = if mask[y * w + x] != 0 { land_base_col } else { sea_col };
            let o = (y * w + x) * 4;
            rgba[o] = c.r();
            rgba[o + 1] = c.g();
            rgba[o + 2] = c.b();
            rgba[o + 3] = 255;
        }
    }

    const CELL: usize = 5;
    let radius = 1.55_f32;
    for cy in (CELL / 2..h).step_by(CELL) {
        for cx in (CELL / 2..w).step_by(CELL) {
            let idx = cy * w + cx;
            if mask[idx] == 0 {
                continue;
            }
            let rx0 = cx.saturating_sub(4);
            let rx1 = (cx + 4).min(w - 1);
            let ry0 = cy.saturating_sub(4);
            let ry1 = (cy + 4).min(h - 1);
            let interior = mask[cy * w + rx0] != 0
                && mask[cy * w + rx1] != 0
                && mask[ry0 * w + cx] != 0
                && mask[ry1 * w + cx] != 0;
            let dot_col = if interior { dot_bright } else { dot_coast };

            let y_start = cy.saturating_sub(2);
            let y_end = (cy + 2).min(h - 1);
            let x_start = cx.saturating_sub(2);
            let x_end = (cx + 2).min(w - 1);
            for py in y_start..=y_end {
                let dy = py as f32 - cy as f32;
                for px in x_start..=x_end {
                    let dx = px as f32 - cx as f32;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let cov = (radius + 0.55_f32 - dist).clamp(0.0_f32, 1.0_f32);
                    if cov > 0.0_f32 {
                        let base = if mask[py * w + px] != 0 { land_base_col } else { sea_col };
                        let c = base.lerp_to_gamma(dot_col, cov);
                        let o = (py * w + px) * 4;
                        rgba[o] = c.r();
                        rgba[o + 1] = c.g();
                        rgba[o + 2] = c.b();
                    }
                }
            }
        }
    }
    egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)
}

fn world_atlas_texture(ctx: &egui::Context, theme: FlightTheme, pal: FlightPalette) -> egui::TextureHandle {
    let key = egui::Id::new(("flight_world_atlas_tex_v1", theme as u8));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return tex;
    }
    let img = rasterize_world_atlas(pal);
    let tex = ctx.load_texture(format!("flight_atlas_{:?}", theme), img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    tex
}

/// Drop cached 2 MiB world atlas textures whenever Focus Flight is closed.
pub fn clear_atlas_cache_if_closed(ctx: &egui::Context, open: bool) {
    if open {
        return;
    }
    ctx.data_mut(|d| {
        for theme in FlightTheme::ALL {
            let key = egui::Id::new(("flight_world_atlas_tex_v1", theme as u8));
            d.remove::<egui::TextureHandle>(key);
        }
    });
}

fn longitude_delta(a: f32, b: f32) -> f32 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

struct MapCamera {
    center_lat: f32,
    center_lon: f32,
    lon_span: f32,
    lat_span: f32,
}

impl MapCamera {
    fn new(lat: f32, lon: f32, lon_span: f32, lat_span: f32) -> Self {
        let half = lat_span * 0.5;
        Self {
            center_lat: lat.clamp(-90.0 + half, 90.0 - half),
            center_lon: longitude_delta(lon, 0.0),
            lon_span,
            lat_span,
        }
    }

    fn route(from: Airport, to: Airport) -> Self {
        let lon = from.lon + longitude_delta(to.lon, from.lon) * 0.5;
        let mut north = from.lat.max(to.lat);
        let mut south = from.lat.min(to.lat);
        let mut half_lon = longitude_delta(from.lon, lon).abs();
        for i in 1..16 {
            let (lat, lng) = slerp_lat_lon(from, to, i as f32 / 16.0);
            north = north.max(lat);
            south = south.min(lat);
            half_lon = half_lon.max(longitude_delta(lng, lon).abs());
        }
        Self::new((north + south) * 0.5, lon, (half_lon * 2.7).clamp(48.0, 360.0), ((north - south) * 1.5 + 12.0).clamp(28.0, 180.0))
    }

    fn fit_aspect(mut self, rect: Rect) -> Self {
        let aspect = (rect.width() / rect.height().max(1.0)).clamp(0.35, 3.0);
        let cos_lat = self.center_lat.to_radians().cos().clamp(0.35, 1.0);
        let needed_lat = (self.lon_span * cos_lat / aspect).clamp(18.0, 170.0);
        let needed_lon = (self.lat_span * aspect / cos_lat).clamp(24.0, 360.0);
        if needed_lat > self.lat_span {
            self.lat_span = needed_lat;
            self.lon_span = (self.lat_span * aspect / cos_lat).clamp(24.0, 360.0);
        } else {
            self.lon_span = needed_lon;
        }
        let half = self.lat_span * 0.5;
        self.center_lat = self.center_lat.clamp(-90.0 + half, 90.0 - half);
        self
    }

    fn project(&self, rect: Rect, lat: f32, lon: f32) -> Pos2 {
        pos2(
            rect.center().x + rect.width() * longitude_delta(lon, self.center_lon) / self.lon_span,
            rect.center().y - rect.height() * (lat - self.center_lat) / self.lat_span,
        )
    }
}

fn airport_picker(ui: &mut Ui, label: &str, selected: usize, query: &mut String, width: f32) -> Option<usize> {
    let mut picked = None;
    let airport = AIRPORTS[selected];
    egui::ComboBox::from_id_salt(("flight_airport", label))
        .width(width)
        .selected_text(format!("{label} · {}", airport.code))
        .show_ui(ui, |ui| {
            ui.set_min_width(196.0);
            ui.add(egui::TextEdit::singleline(query).hint_text("Code, city or country"));
            let search = query.trim();
            let mut results: Vec<_> = AIRPORTS.iter().enumerate().filter_map(|(index, airport)| {
                let score = if search.is_empty() { Some(0) } else {
                    crate::engine::fuzzy::best_match(search, [airport.code, airport.city, airport.country])
                }?;
                Some((std::cmp::Reverse(score), index))
            }).collect();
            if results.is_empty() {
                ui.weak("No matching airports");
            }
            results.sort_unstable();
            for (_, index) in results {
                let airport = AIRPORTS[index];
                if ui.selectable_label(selected == index, format!("{} · {} ({})", airport.code, airport.city, airport.country)).clicked() {
                    picked = Some(index);
                    ui.close_menu();
                }
            }
        }).response.on_hover_text(airport.city);
    if picked.is_some() {
        query.clear();
    }
    picked
}

/// Paint rasterized Natural Earth world map texture, parallax clouds, geodesic arc, contrail,
/// airplane, and dark airport IATA pills matching the reference flight map aesthetic.
#[allow(clippy::too_many_arguments)]
fn paint_stylized_atlas(
    ctx: &egui::Context,
    paint: &egui::Painter,
    rect: Rect,
    pal: FlightPalette,
    from: Airport,
    to: Airport,
    progress: f32,
    follow_plane: bool,
) {
    let ocean = Color32::from_rgb(5, 6, 9);
    let grid_col = Color32::from_white_alpha(10);
    let route_col = token_color(pal.route_done);
    let pending_col = token_color(pal.route_pending);
    let glow_col = token_color(pal.contrail);
    let badge_col = token_color(pal.tag_iata_bg);
    let tag_bg = token_color(pal.tag_bg);
    let tag_fg = token_color(pal.tag_fg);
    let badge_fg = token_color(pal.tag_iata_fg);
    let plane_top = token_color(pal.plane_body);
    let plane_shade = token_color(pal.plane_wing_shade);

    paint.rect_filled(rect, 0.0_f32, ocean);

    let (plane_lat, plane_lon) = slerp_lat_lon(from, to, progress);
    let camera = if follow_plane {
        MapCamera::new(plane_lat, plane_lon, 52.0, 32.0).fit_aspect(rect)
    } else {
        MapCamera::route(from, to).fit_aspect(rect)
    };
    let MapCamera { center_lat, center_lon, lon_span, lat_span } = camera;
    let half_lat = lat_span * 0.5;
    let project = |lat, lon| camera.project(rect, lat, lon);

    // Blit cached Natural Earth-style rasterized world map aligned to (center_lon, center_lat)
    let theme = FlightTheme::ALL
        .into_iter()
        .find(|t| FlightPalette::for_theme(*t).land_base == pal.land_base)
        .unwrap_or(FlightTheme::EmeraldAtlas);
    let tex = world_atlas_texture(ctx, theme, pal);
    let v_top = ((90.0_f32 - (center_lat + half_lat)) / 180.0_f32).clamp(0.0_f32, 1.0_f32);
    let v_bot = ((90.0_f32 - (center_lat - half_lat)) / 180.0_f32).clamp(0.0_f32, 1.0_f32);
    let mut lon0 = center_lon - lon_span * 0.5_f32;
    let mut lon1 = center_lon + lon_span * 0.5_f32;
    while lon0 < -180.0_f32 {
        lon0 += 360.0_f32;
        lon1 += 360.0_f32;
    }
    if lon1 <= 180.0_f32 {
        let u0 = (lon0 + 180.0_f32) / 360.0_f32;
        let u1 = (lon1 + 180.0_f32) / 360.0_f32;
        let uv = Rect::from_min_max(pos2(u0, v_top), pos2(u1, v_bot));
        paint.image(tex.id(), rect, uv, Color32::WHITE);
    } else {
        let split = ((180.0_f32 - lon0) / (lon1 - lon0)).clamp(0.0_f32, 1.0_f32);
        let sx = rect.left() + rect.width() * split;
        let left_r = Rect::from_min_max(rect.min, pos2(sx, rect.bottom()));
        let right_r = Rect::from_min_max(pos2(sx, rect.top()), rect.max);
        let uv_l = Rect::from_min_max(pos2((lon0 + 180.0_f32) / 360.0_f32, v_top), pos2(1.0_f32, v_bot));
        let uv_r = Rect::from_min_max(pos2(0.0_f32, v_top), pos2((lon1 - 180.0_f32) / 360.0_f32, v_bot));
        paint.image(tex.id(), left_r, uv_l, Color32::WHITE);
        paint.image(tex.id(), right_r, uv_r, Color32::WHITE);
    }

    // Subtle cartographic graticule lines
    for lon in (-160..=160).step_by(20) {
        let p0 = project(-75.0_f32, lon as f32);
        let p1 = project(75.0_f32, lon as f32);
        if (p0.x - p1.x).abs() < rect.width() * 0.8_f32 {
            paint.line_segment([p0, p1], Stroke::new(0.8_f32, grid_col));
        }
    }
    for lat in (-60..=60).step_by(20) {
        let py = rect.top() + rect.height() * (0.5_f32 - (lat as f32 - center_lat) / lat_span.max(10.0_f32));
        if py >= rect.top() && py <= rect.bottom() {
            paint.line_segment([pos2(rect.left(), py), pos2(rect.right(), py)], Stroke::new(0.8_f32, grid_col));
        }
    }

    // Geodesic arc + curved altitude lift + line-draw flown progress + contrail motion trail
    const STEPS: usize = 64;
    let arc_pts: [Pos2; STEPS + 1] = std::array::from_fn(|i| {
            let t = i as f32 / STEPS as f32;
            let (la, lo) = slerp_lat_lon(from, to, t);
            project(la, lo)
        });
    for (i, seg) in arc_pts.windows(2).enumerate() {
        if (seg[0].x - seg[1].x).abs() > rect.width() * 0.5 {
            continue;
        }
        let fraction = (progress * STEPS as f32 - i as f32).clamp(0.0, 1.0);
        let split = seg[0].lerp(seg[1], fraction);
        if fraction > 0.0 {
            paint.line_segment([seg[0], split], Stroke::new(5.0_f32, glow_col.gamma_multiply(0.30)));
            paint.line_segment([seg[0], split], Stroke::new(2.8_f32, route_col));
        }
        if fraction < 1.0 && i % 2 == 0 {
            paint.line_segment([split, seg[1]], Stroke::new(1.5_f32, pending_col));
        }
    }
    let trail_end = ((progress * STEPS as f32).floor() as usize + 1).min(arc_pts.len());
    let trail_start = trail_end.saturating_sub(10);
    if trail_end > trail_start + 1 {
        motion::paint_motion_trail(paint, &arc_pts[trail_start..trail_end], 6.5_f32, glow_col);
    }

    // Dark pill airport callout tags with vivid IATA badge (matching reference image 1)
    let p_from = arc_pts[0];
    let p_to = *arc_pts.last().unwrap_or(&p_from);
    paint_airport_pill_tag(paint, p_from, from.city, from.code, tag_bg, tag_fg, Color32::from_white_alpha(230), token_color(BoardingPassPalette::DEFAULT.ticket_ink), false);
    paint_airport_pill_tag(paint, p_to, to.city, to.code, tag_bg, tag_fg, badge_col, badge_fg, true);

    // 3D-shaded airplane silhouette along tangent
    let pos_at = |t: f32| -> Pos2 {
        let f = (t.clamp(0.0_f32, 1.0_f32)) * (STEPS as f32);
        let idx = (f.floor() as usize).min(STEPS - 1);
        let frac = f - idx as f32;
        arc_pts[idx].lerp(arc_pts[idx + 1], frac)
    };
    let plane_pos = project(plane_lat, plane_lon);
    let dir = (pos_at((progress + 0.03_f32).min(1.0_f32)) - pos_at((progress - 0.03_f32).max(0.0_f32))).normalized();
    let dir = if dir.length_sq() > 0.01_f32 { dir } else { vec2(1.0_f32, 0.0_f32) };
    let perp = vec2(-dir.y, dir.x);
    // Strictly convex decomposed airplane silhouette (fuselage + swept wings + tailplane)
    let shadow_off = vec2(3.0_f32, 7.0_f32);
    let paint_plane_part = |o: Vec2, fill: Color32, stroke: Stroke| {
        let fuse = vec![
            plane_pos + o + dir * 13.0_f32,
            plane_pos + o + dir * 4.0_f32 + perp * 2.4_f32,
            plane_pos + o - dir * 12.0_f32 + perp * 1.4_f32,
            plane_pos + o - dir * 12.0_f32 - perp * 1.4_f32,
            plane_pos + o + dir * 4.0_f32 - perp * 2.4_f32,
        ];
        let wings = [
            plane_pos + o + dir * 3.0_f32,
            plane_pos + o - dir * 3.5_f32 + perp * 12.0_f32,
            plane_pos + o - dir * 6.5_f32 + perp * 10.5_f32,
            plane_pos + o - dir * 4.2_f32,
            plane_pos + o - dir * 6.5_f32 - perp * 10.5_f32,
            plane_pos + o - dir * 3.5_f32 - perp * 12.0_f32,
        ];
        // Split wings into 2 convex triangles/quads so Shape::convex_polygon never folds!
        let w_left = vec![wings[0], wings[1], wings[2], wings[3]];
        let w_right = vec![wings[0], wings[3], wings[4], wings[5]];
        let tail = vec![
            plane_pos + o - dir * 8.0_f32,
            plane_pos + o - dir * 12.5_f32 + perp * 5.2_f32,
            plane_pos + o - dir * 13.5_f32,
            plane_pos + o - dir * 12.5_f32 - perp * 5.2_f32,
        ];
        for part in [w_left, w_right, tail, fuse] {
            paint.add(Shape::convex_polygon(part, fill, stroke));
        }
    };
    paint_plane_part(shadow_off, Color32::from_black_alpha(72), Stroke::NONE);
    paint_plane_part(Vec2::ZERO, plane_top, Stroke::new(0.9_f32, plane_shade));
}

#[allow(clippy::too_many_arguments)]
fn paint_airport_pill_tag(
    paint: &egui::Painter,
    anchor: Pos2,
    city: &str,
    code: &str,
    tag_bg: Color32,
    tag_fg: Color32,
    badge_fill: Color32,
    badge_fg: Color32,
    is_dest: bool,
) {
    paint.circle_filled(anchor, 4.5_f32, if is_dest { badge_fill } else { Color32::WHITE });
    paint.circle_stroke(anchor, 7.0_f32, Stroke::new(1.5_f32, badge_fill.gamma_multiply(0.45_f32)));

    let city_w = (city.len() as f32 * 6.8_f32).clamp(44.0_f32, 92.0_f32);
    let badge_w = 40.0_f32;
    let total_w = city_w + badge_w;
    let pill = Rect::from_center_size(anchor + vec2(0.0_f32, -22.0_f32), vec2(total_w, 24.0_f32));
    paint.rect_filled(pill, CornerRadius::same(8), tag_bg);
    let left_r = Rect::from_min_size(pill.min, vec2(city_w, pill.height()));
    let right_r = Rect::from_min_size(pos2(left_r.right(), pill.top()), vec2(badge_w, pill.height()));
    paint.rect_filled(
        right_r,
        CornerRadius { nw: 0, sw: 0, ne: 8, se: 8 },
        badge_fill,
    );
    paint.text(left_r.center(), Align2::CENTER_CENTER, city, FontId::proportional(11.0_f32), tag_fg);
    paint.text(
        right_r.center(),
        Align2::CENTER_CENTER,
        code,
        FontId::new(10.5_f32, semibold_family()),
        badge_fg,
    );
}

fn route(ui: &mut egui::Ui, progress: f32, from_code: &str, to_code: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0_f32), Sense::hover());
    let point = |t: f32| {
        pos2(
            rect.left() + 26.0_f32 + (rect.width() - 52.0_f32) * t,
            rect.bottom() - 10.0_f32 - 20.0_f32 * (std::f32::consts::PI * t).sin(),
        )
    };
    let paint = ui.painter();
    for i in 0..32 {
        let t = i as f32 / 32.0_f32;
        let stroke = Stroke::new(
            if t <= progress { 2.0_f32 } else { 1.4_f32 },
            if t <= progress { accent_color() } else { border_subtle() },
        );
        paint.line_segment([point(t), point(t + 1.0_f32 / 32.0_f32)], stroke);
    }
    paint.circle_filled(point(0.0_f32), 3.5_f32, accent_color());
    paint.circle_filled(point(1.0_f32), 3.5_f32, text_secondary());
    paint.text(point(0.0_f32) + vec2(-14.0_f32, 2.0_f32), Align2::CENTER_CENTER, from_code, FontId::monospace(10.0_f32), text_secondary());
    paint.text(point(1.0_f32) + vec2(14.0_f32, 2.0_f32), Align2::CENTER_CENTER, to_code, FontId::monospace(10.0_f32), text_secondary());

    let p = point(progress);
    let ahead = point((progress + 0.02_f32).min(1.0_f32));
    let behind = point((progress - 0.02_f32).max(0.0_f32));
    let dir = (ahead - behind).normalized();
    let perp = vec2(-dir.y, dir.x);
    paint.add(Shape::convex_polygon(
        vec![
            p + dir * 8.0_f32,
            p - dir * 6.0_f32 + perp * 5.0_f32,
            p - dir * 3.0_f32,
            p - dir * 6.0_f32 - perp * 5.0_f32,
        ],
        accent_color(),
        Stroke::NONE,
    ));
}

/// Notesy, the notebook companion. Hover lifts the sprite and a click makes it hop.
pub fn notesy(ui: &mut egui::Ui) {
    let (area, response) = ui.allocate_exact_size(Vec2::splat(58.0_f32), Sense::click());
    let ctx = ui.ctx();
    let id = egui::Id::new("notesy_mascot_texture");
    let texture = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)).or_else(|| {
        let bitmap = image::load_from_memory(include_bytes!("../../assets/illustrations/notesy.png")).ok()?.into_rgba8();
        let pixels = egui::ColorImage::from_rgba_unmultiplied(
            [bitmap.width() as usize, bitmap.height() as usize],
            bitmap.as_raw(),
        );
        let texture = ctx.load_texture("Notesy", pixels, egui::TextureOptions::LINEAR);
        ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
        Some(texture)
    });
    let target = if response.is_pointer_button_down_on() { 3.0_f32 } else if response.hovered() { -3.0_f32 } else { 0.0_f32 };
    let lift = super::motion::spring_to(ctx, response.id.with("notesy_hop"), target, 0.28_f32, 0.58_f32);
    if let Some(texture) = texture {
        let rect = Rect::from_center_size(area.center() + vec2(0.0_f32, lift), area.size());
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0_f32, 1.0_f32));
        ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Notesy"));
    response.on_hover_text("Notesy");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_fires_once_logs_passport_and_pause_never_expires() {
        let now = Instant::now();
        let mut f = Flight { phase: Phase::Flying(now + Duration::from_secs(5)), minutes: 25, ..Default::default() };
        assert!(!f.arrive(now));
        assert!(f.arrive(now + Duration::from_secs(5)));
        assert_eq!(f.log.len(), 1);
        assert_eq!(f.total_minutes, 25);
        assert!(!f.arrive(now + Duration::from_secs(6)));
        f.phase = Phase::Paused(Duration::from_secs(1));
        assert!(!f.arrive(now + Duration::from_secs(99)));
        assert!(great_circle_km(AIRPORTS[0], AIRPORTS[7]) > 9000);
    }

    #[test]
    fn expanded_airports_seat_sync_and_themes_work() {
        assert_eq!(AIRPORTS[0].code, "ZRH");
        assert_eq!(AIRPORTS[7].code, "NRT");
        assert!(AIRPORTS.iter().any(|a| a.code == "YYZ"));
        assert!(AIRPORTS.iter().any(|a| a.code == "LAS"));
        assert!(AIRPORTS.iter().any(|a| a.code == "LAX"));

        let mut f = Flight::default();
        assert_eq!(f.seat_code(), "3A");
        f.select_seat(1, 'A');
        assert_eq!(f.seat, SeatClass::Cockpit);
        assert_eq!(f.seat_code(), "1A");
        f.select_seat(5, 'C');
        assert_eq!(f.seat, SeatClass::Aisle);
        f.select_seat(6, 'D');
        assert_eq!(f.seat, SeatClass::Window);

        let initial_theme = f.flight_theme;
        let t1 = f.cycle_theme();
        assert_ne!(t1, initial_theme);
        assert_eq!(f.cycle_theme(), FlightTheme::SunsetHorizon);
        assert_eq!(f.cycle_theme(), FlightTheme::ArcticMinimal);
        assert_eq!(f.cycle_theme(), initial_theme);

        // Slerp stays smooth between endpoints.
        let (lat0, lon0) = slerp_lat_lon(AIRPORTS[12], AIRPORTS[13], 0.0);
        let (lat1, lon1) = slerp_lat_lon(AIRPORTS[12], AIRPORTS[13], 1.0);
        assert!((lat0 - AIRPORTS[12].lat).abs() < 0.05 && (lon0 - AIRPORTS[12].lon).abs() < 0.05);
        assert!((lat1 - AIRPORTS[13].lat).abs() < 0.05 && (lon1 - AIRPORTS[13].lon).abs() < 0.05);
    }

    #[test]
    fn stress_world_map_rasterizer_and_5_step_flow() {
        let t0 = Instant::now();
        let pixel_at = |img: &egui::ColorImage, lon: f32, lat: f32| -> Color32 {
            let x = (((lon + 180.0_f32) / 360.0_f32) * (ATLAS_W as f32)).round().clamp(0.0, (ATLAS_W - 1) as f32) as usize;
            let y = (((90.0_f32 - lat) / 180.0_f32) * (ATLAS_H as f32)).round().clamp(0.0, (ATLAS_H - 1) as f32) as usize;
            img.pixels[y * ATLAS_W + x]
        };
        for theme in FlightTheme::ALL {
            let pal = FlightPalette::for_theme(theme);
            let img = rasterize_world_atlas(pal);
            assert_eq!(img.size, [ATLAS_W, ATLAS_H]);
            // Verify real continental vs oceanic geography across all 4 themes
            let mid_atlantic = pixel_at(&img, -35.0, 28.0);
            let central_na = pixel_at(&img, -100.0, 42.0);
            let central_eu = pixel_at(&img, 14.0, 50.0);
            let australia = pixel_at(&img, 134.0, -25.0);
            assert_ne!(central_na, mid_atlantic, "{theme:?} North America must differ from Mid-Atlantic");
            assert_ne!(central_eu, mid_atlantic, "{theme:?} Europe must differ from Mid-Atlantic");
            assert_ne!(australia, mid_atlantic, "{theme:?} Australia must differ from Mid-Atlantic");
            let pacific = pixel_at(&img, -145.0, 0.0);
            assert_ne!(central_na, pacific, "{theme:?} Pacific ocean must differ from landmass");
        }
        println!("BENCH flight_world_atlas_4_themes: {:?}", t0.elapsed());

        // Exercise 5-step flow transitions cleanly
        let mut f = Flight::default();
        assert_eq!(f.setup_stage, SetupStage::Destination);
        f.setup_stage = SetupStage::SeatPicker;
        f.select_seat(2, 'C');
        assert_eq!(f.seat, SeatClass::Cockpit);
        f.setup_stage = SetupStage::BoardingPass;
        f.setup_stage = SetupStage::BuckleUp;
        f.quick_start(25);
        assert!(f.is_flying());
        assert!(f.pure_focus_hud);
    }

    /// Drives the real theater through egui with synthetic input: a slow mouse click (press and
    /// release in separate frames) and a touchscreen-style tap (move, press and release in one
    /// frame). Both must reach the swap button and the primary "Choose seat" action.
    #[test]
    fn theater_destination_controls_respond_to_clicks_and_taps() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1366.0, 768.0));
        let ctx = egui::Context::default();
        crate::ui::theme::apply_theme(&ctx);
        let mut time = 0.0_f64;
        let mut f = Flight::default();
        f.open_theater();
        let mut run = |f: &mut Flight, events: Vec<egui::Event>| {
            time += 1.0 / 60.0;
            let input = egui::RawInput { time: Some(time), events, screen_rect: Some(screen), ..Default::default() };
            let _ = ctx.run(input, |ctx| f.show_floating_hud(ctx));
        };
        let press = |pos: Pos2, pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Let the entrance slide settle.
        for _ in 0..60 {
            run(&mut f, vec![]);
        }

        let work = notesys_design_system::flight_placement::Rect { left: 0.0, top: 36.0, right: 1366.0, bottom: 768.0 };
        let placed = notesys_design_system::flight_placement::place(work, None, 384.0, 512.0);
        let card = Rect::from_min_max(pos2(placed.left, placed.top), pos2(placed.right, placed.bottom));

        // Swap (slow click): centred between the two airport pickers.
        let swap = pos2(card.center().x, card.top() + 140.0);
        let (from, to) = (f.departure_idx, f.destination_idx);
        run(&mut f, vec![egui::Event::PointerMoved(swap)]);
        run(&mut f, vec![press(swap, true)]);
        run(&mut f, vec![press(swap, false)]);
        assert_eq!((f.departure_idx, f.destination_idx), (to, from), "swap button must respond to a click");

        // Choose seat (tap): everything arrives in one frame, like a finger on a touchscreen.
        let cta = pos2(card.center().x, card.bottom() - 32.0);
        run(&mut f, vec![egui::Event::PointerMoved(cta), press(cta, true), press(cta, false)]);
        run(&mut f, vec![]);
        assert_eq!(f.setup_stage, SetupStage::SeatPicker, "Choose seat must respond to a tap");
        assert!(f.is_panel_open(), "the theater must stay open while choosing a seat");
    }
}
