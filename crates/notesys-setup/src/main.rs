//! NoteSys Setup: installs NoteSys (or removes it, when run as Uninstall.exe or with
//! `--uninstall`). The window uses the same look as the app.
//!
//! Command line: `--silent` (or `/S`) runs without a window, `--uninstall`, `--dir <folder>`,
//! `--no-shell` (skip shortcuts and the Windows registry entry, for portable copies).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[allow(dead_code)]
#[path = "../../../src/brand.rs"]
mod brand;
#[allow(dead_code)]
#[path = "../../../src/cloud/services.rs"]
mod services;
mod install;
mod payload;
mod platform;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use egui::{Align2, Color32, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use install::{Layout, Options, Step};

/// The program carried by this Setup (empty in a development build that was not packed).
fn load_payload() -> Vec<u8> {
    std::env::current_exe().ok().and_then(|p| payload::read_payload(&p).ok().flatten()).unwrap_or_default()
}

const ACCENT: Color32 = Color32::from_rgb(0x16, 0x7D, 0xC5);
const INK: Color32 = Color32::from_rgb(0x12, 0x14, 0x1C);
const GREEN: Color32 = Color32::from_rgb(0x34, 0xC7, 0x59);
const RED: Color32 = Color32::from_rgb(0xE5, 0x45, 0x3A);
const TEXT: Color32 = Color32::from_rgb(0x11, 0x12, 0x16);
const MUTED: Color32 = Color32::from_rgb(0x6B, 0x6F, 0x7B);
const WIN_W: f32 = 780.0;
const WIN_H: f32 = 520.0;
const TITLE_H: f32 = 32.0;
const SIDE_W: f32 = 264.0;

fn semibold() -> FontFamily {
    FontFamily::Name("semibold".into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Install,
    Uninstall,
}

const PRIVACY_MD: &str = include_str!("../../../PRIVACY.md");
const TERMS_MD: &str = include_str!("../../../TERMS.md");

#[derive(Clone, PartialEq)]
enum Page {
    Welcome,
    Terms,
    Options,
    Cloud,
    Working,
    Done,
    Failed(String),
}

enum Msg {
    Step(Step, f32),
    Finished(Result<(), String>),
}

struct Setup {
    mode: Mode,
    page: Page,
    dir_text: String,
    opts: Options,
    terms_accepted: bool,
    terms_tab: u8,
    launch_after: bool,
    payload: std::sync::Arc<Vec<u8>>,
    rx: Option<Receiver<Msg>>,
    step: Step,
    target: f32,
    shown: f32,
    done_steps: Vec<Step>,
    layout: Layout,
    /// Which services are installed on this computer (checked when the cloud page opens).
    cloud_installed: Vec<(services::Service, bool)>,
}

fn parse_args() -> (Mode, bool, Option<PathBuf>, bool, bool) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x.eq_ignore_ascii_case(a));
    let me_name = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase())).unwrap_or_default();
    let mode = if has("--uninstall") || has("/uninstall") || me_name.starts_with("uninstall") { Mode::Uninstall } else { Mode::Install };
    let dir = args.iter().position(|a| a.eq_ignore_ascii_case("--dir")).and_then(|i| args.get(i + 1)).map(PathBuf::from);
    (mode, has("--silent") || has("/S"), dir, has("--no-shell"), has("--no-associate"))
}

fn start_dir(mode: Mode, given: Option<PathBuf>) -> PathBuf {
    if let Some(d) = given {
        return d;
    }
    if mode == Mode::Uninstall
        // Run as Uninstall.exe from the install folder: that folder is the one to remove.
        && let Some(parent) = std::env::current_exe().ok().and_then(|p| p.parent().map(|p| p.to_path_buf()))
        && parent.join(install::EXE_NAME).exists()
    {
        return parent;
    }
    platform::registered_install_dir().unwrap_or_else(install::default_install_dir)
}

fn main() -> eframe::Result<()> {
    let (mode, silent, dir, no_shell, no_associate) = parse_args();
    let payload = std::sync::Arc::new(if mode == Mode::Install { load_payload() } else { Vec::new() });
    let layout = Layout::resolve(start_dir(mode, dir));
    let mut opts = Options {
        shell: !no_shell,
        associate: !no_associate,
        ..Default::default()
    };
    // `--cloud dropbox,onedrive` picks cloud services for a silent install (ids: icloud, google, onedrive, dropbox, proton).
    let args: Vec<String> = std::env::args().collect();
    if let Some(list) = args.iter().position(|a| a.eq_ignore_ascii_case("--cloud")).and_then(|i| args.get(i + 1)) {
        opts.cloud = services::choices_from_json(&format!("[{}]", list.split(',').map(|x| format!("\"{}\"", x.trim())).collect::<Vec<_>>().join(",")));
    }

    if silent {
        let mut say = |s: Step, _p: f32| println!("{}", if mode == Mode::Install { s.install_label() } else { s.uninstall_label() });
        let r = match mode {
            Mode::Install => install::install(&layout, &opts, &payload, &mut say),
            Mode::Uninstall => install::uninstall(&layout, &opts, &mut say),
        };
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }

    let icon = brand::window_icon();
    let title = match mode {
        Mode::Install => format!("{} Setup", brand::APP_DISPLAY_TITLE),
        Mode::Uninstall => format!("Uninstall {}", brand::APP_DISPLAY_TITLE),
    };
    let make_native = |renderer: eframe::Renderer, wgpu_backends: eframe::wgpu::Backends| {
        #[allow(unused_mut)]
        let mut opts = eframe::NativeOptions {
            renderer,
            viewport: egui::ViewportBuilder::default()
                .with_title(title.clone())
                .with_inner_size([WIN_W, WIN_H])
                .with_resizable(false)
                .with_maximize_button(false)
                .with_decorations(false)
                .with_icon(std::sync::Arc::new(icon.clone())),
            centered: true,
            ..Default::default()
        };
        #[cfg(target_os = "windows")]
        if renderer == eframe::Renderer::Wgpu {
            opts.wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
                present_mode: eframe::wgpu::PresentMode::AutoVsync,
                desired_maximum_frame_latency: None,
                on_surface_error: std::sync::Arc::new(|err| match err {
                    eframe::wgpu::SurfaceError::Lost | eframe::wgpu::SurfaceError::Outdated => {
                        eframe::egui_wgpu::SurfaceErrorAction::RecreateSurface
                    }
                    _ => eframe::egui_wgpu::SurfaceErrorAction::SkipFrame,
                }),
                wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
                    eframe::egui_wgpu::WgpuSetupCreateNew {
                        instance_descriptor: eframe::wgpu::InstanceDescriptor {
                            backends: wgpu_backends,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                ),
                ..Default::default()
            };
        }
        opts
    };
    let run_setup = |renderer: eframe::Renderer, wgpu_backends: eframe::wgpu::Backends| {
        let payload = payload.clone();
        let layout = layout.clone();
        let opts = opts.clone();
        eframe::run_native(
            "NoteSys Setup",
            make_native(renderer, wgpu_backends),
            Box::new(move |cc| {
                install_fonts(&cc.egui_ctx);
                let mut style = (*cc.egui_ctx.style()).clone();
                style.visuals = egui::Visuals::light();
                style.visuals.override_text_color = Some(TEXT);
                style.visuals.selection.bg_fill = ACCENT;
                style.visuals.widgets.inactive.corner_radius = 10.into();
                style.visuals.widgets.hovered.corner_radius = 10.into();
                style.visuals.widgets.active.corner_radius = 10.into();
                cc.egui_ctx.set_style(style);
                Ok(Box::new(Setup {
                    mode,
                    page: if mode == Mode::Install { Page::Welcome } else { Page::Options },
                    dir_text: layout.install_dir.to_string_lossy().into_owned(),
                    opts,
                    terms_accepted: false,
                    terms_tab: 0,
                    launch_after: true,
                    payload,
                    rx: None,
                    step: Step::Files,
                    target: 0.0,
                    shown: 0.0,
                    done_steps: Vec::new(),
                    layout,
                    cloud_installed: Vec::new(),
                }))
            }),
        )
    };
    #[cfg(target_os = "windows")]
    {
        let primary_backends =
            eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
        match run_setup(eframe::Renderer::Wgpu, primary_backends) {
            Ok(()) => Ok(()),
            Err(_) => run_setup(eframe::Renderer::Glow, eframe::wgpu::Backends::empty()),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        run_setup(eframe::Renderer::Glow, eframe::wgpu::Backends::empty())
    }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("sans".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../../assets/fonts/NoteSysSans-Regular.ttf"))));
    fonts.font_data.insert("semi".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../../assets/fonts/NoteSysSans-SemiBold.ttf"))));
    fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "sans".into());
    fonts.families.insert(semibold(), vec!["semi".into(), "sans".into()]);
    ctx.set_fonts(fonts);
}

impl Setup {
    fn start(&mut self, ctx: &egui::Context) {
        let layout = if self.mode == Mode::Install { Layout::resolve(PathBuf::from(self.dir_text.trim())) } else { self.layout.clone() };
        self.layout = layout.clone();
        let opts = self.opts.clone();
        let mode = self.mode;
        let payload = self.payload.clone();
        let (tx, rx) = channel();
        self.rx = Some(rx);
        self.page = Page::Working;
        self.target = 0.0;
        self.shown = 0.0;
        self.done_steps.clear();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut last: Option<Step> = None;
            let mut report = |s: Step, p: f32| {
                // A short pause per step so each one is visible; the whole install stays under two seconds.
                if last != Some(s) {
                    std::thread::sleep(Duration::from_millis(260));
                    last = Some(s);
                }
                let _ = tx.send(Msg::Step(s, p));
                ctx.request_repaint();
            };
            let result = match mode {
                Mode::Install => install::install(&layout, &opts, &payload, &mut report),
                Mode::Uninstall => install::uninstall(&layout, &opts, &mut report),
            };
            let _ = tx.send(Msg::Finished(result));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        let msgs: Vec<Msg> = std::iter::from_fn(|| rx.try_recv().ok()).collect();
        for m in msgs {
            match m {
                Msg::Step(s, p) => {
                    if s != self.step && !self.done_steps.contains(&self.step) {
                        self.done_steps.push(self.step);
                    }
                    self.step = s;
                    self.target = (step_index(s) as f32 + p.clamp(0.0, 1.0)) / 6.0;
                }
                Msg::Finished(Ok(())) => {
                    self.target = 1.0;
                    self.page = Page::Done;
                    self.rx = None;
                }
                Msg::Finished(Err(e)) => {
                    self.page = Page::Failed(e);
                    self.rx = None;
                }
            }
        }
    }
}

fn step_index(s: Step) -> usize {
    match s {
        Step::Files => 0,
        Step::Folders => 1,
        Step::Cloud => 2,
        Step::Shortcuts => 3,
        Step::Register => 4,
        Step::Done => 5,
    }
}

impl eframe::App for Setup {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        if self.rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::WHITE)).show(ctx, |ui| {
            let full = ui.max_rect();
            self.title_bar(ui, full);
            let side = Rect::from_min_max(Pos2::new(full.left(), full.top() + TITLE_H), Pos2::new(full.left() + SIDE_W, full.bottom()));
            self.side_panel(ui, side);
            let body = Rect::from_min_max(Pos2::new(side.right(), full.top() + TITLE_H), full.max);
            self.body(ui, body);
            ui.painter().rect_stroke(full, 0, Stroke::new(1.0_f32, Color32::from_black_alpha(60)), egui::StrokeKind::Inside);
        });
    }
}

impl Setup {
    fn title_bar(&mut self, ui: &mut egui::Ui, full: Rect) {
        let bar = Rect::from_min_size(full.min, Vec2::new(full.width(), TITLE_H));
        ui.painter().rect_filled(bar, 0, INK);
        let drag = ui.interact(Rect::from_min_max(bar.min, Pos2::new(bar.right() - 96.0, bar.bottom())), ui.id().with("drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        brand::paint_emblem(ui.painter(), Rect::from_center_size(Pos2::new(bar.left() + 20.0, bar.center().y), Vec2::splat(18.0)));
        let title = if self.mode == Mode::Install { "NoteSys Setup" } else { "Uninstall NoteSys" };
        ui.painter().text(Pos2::new(bar.left() + 36.0, bar.center().y), Align2::LEFT_CENTER, title, FontId::proportional(13.0), Color32::from_gray(210));
        let busy = self.page == Page::Working;
        for i in 0..2 {
            let r = Rect::from_min_size(Pos2::new(bar.right() - 96.0 + i as f32 * 48.0, bar.top()), Vec2::new(48.0, TITLE_H));
            let disabled = busy && i == 1;
            let resp = ui.interact(r, ui.id().with(("tb", i)), if disabled { Sense::hover() } else { Sense::click() });
            if resp.hovered() && !disabled {
                ui.painter().rect_filled(r, 0, if i == 1 { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { Color32::from_white_alpha(24) });
            }
            let ink = if disabled { Color32::from_gray(90) } else { Color32::WHITE };
            let (c, st) = (r.center(), Stroke::new(1.2_f32, ink));
            if i == 0 {
                ui.painter().line_segment([c - Vec2::new(5.0, 0.0), c + Vec2::new(5.0, 0.0)], st);
            } else {
                ui.painter().line_segment([c - Vec2::splat(5.0), c + Vec2::splat(5.0)], st);
                ui.painter().line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], st);
            }
            if resp.clicked() {
                ui.ctx().send_viewport_cmd(if i == 0 { egui::ViewportCommand::Minimized(true) } else { egui::ViewportCommand::Close });
            }
        }
    }

    fn side_panel(&self, ui: &mut egui::Ui, r: Rect) {
        let p = ui.painter();
        let mut mesh = egui::epaint::Mesh::default();
        let v = |pos: Pos2, c: Color32| egui::epaint::Vertex { pos, uv: Pos2::ZERO, color: c };
        let (top, bottom) = (Color32::from_rgb(0x22, 0x26, 0x34), Color32::from_rgb(0x0A, 0x0C, 0x12));
        mesh.vertices.extend([v(r.left_top(), top), v(r.right_top(), top), v(r.right_bottom(), bottom), v(r.left_bottom(), bottom)]);
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        p.add(egui::Shape::mesh(mesh));
        let cx = r.center().x;
        brand::paint_emblem(p, Rect::from_center_size(Pos2::new(cx, r.top() + 92.0), Vec2::splat(104.0)));
        p.text(Pos2::new(cx, r.top() + 176.0), Align2::CENTER_CENTER, "NoteSys", FontId::new(30.0, semibold()), brand::tokens::IVORY);
        p.text(Pos2::new(cx, r.top() + 204.0), Align2::CENTER_CENTER, "Notes, ink and study", FontId::proportional(14.0), Color32::from_rgb(0xAA, 0xB0, 0xC4));
        let mut y = r.top() + 262.0;
        for line in ["Private. Stays on this PC.", "Made for pen and touch.", "Hundreds of paper templates."] {
            p.circle_filled(Pos2::new(r.left() + 28.0, y), 3.0, ACCENT);
            p.text(Pos2::new(r.left() + 42.0, y), Align2::LEFT_CENTER, line, FontId::proportional(13.5), Color32::from_rgb(0xD5, 0xD9, 0xE6));
            y += 30.0;
        }
        p.text(Pos2::new(cx, r.bottom() - 22.0), Align2::CENTER_CENTER, format!("Version {}", install::VERSION), FontId::proportional(12.5), Color32::from_rgb(0x8A, 0x90, 0xA6));
    }

    fn body(&mut self, ui: &mut egui::Ui, r: Rect) {
        let inner = r.shrink2(Vec2::new(40.0, 34.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
        let ctx = ui.ctx().clone();
        let btn_row = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - 44.0), inner.max);
        match self.page.clone() {
            Page::Welcome => {
                heading(&mut child, "Welcome to NoteSys", "This will install NoteSys on your computer. It takes a few seconds.");
                child.add_space(10.0);
                for (head, body) in [
                    ("Your notes stay yours", "Notebooks, your profile and settings are saved in Documents\\NoteSys, never uploaded."),
                    ("Nothing to sign up for", "You create a local account the first time NoteSys opens."),
                    ("Easy to remove", "Uninstall from Windows Settings, and choose whether to keep your notebooks."),
                ] {
                    child.add_space(10.0);
                    child.label(RichText::new(head).size(16.0).family(semibold()));
                    child.label(RichText::new(body).size(14.0).color(MUTED));
                }
                if self.payload.is_empty() {
                    child.add_space(14.0);
                    child.label(RichText::new("Development build: this Setup has not been packed with NoteSys yet (see notesys-pack).").size(13.5).color(RED));
                }
                if buttons(ui, btn_row, None, Some("Next"), !self.payload.is_empty()) == Action::Primary {
                    self.page = Page::Terms;
                }
            }
            Page::Terms => {
                heading(&mut child, "Privacy Policy & Terms", "Please review and accept NoteSys's Privacy Policy and Terms of Service to continue.");
                child.add_space(6.0);
                child.horizontal(|ui| {
                    if ui.selectable_label(self.terms_tab == 0, "Terms of Service").clicked() {
                        self.terms_tab = 0;
                    }
                    if ui.selectable_label(self.terms_tab == 1, "Privacy Policy").clicked() {
                        self.terms_tab = 1;
                    }
                });
                child.add_space(4.0);
                egui::Frame::new()
                    .fill(Color32::from_rgb(0xF6, 0xF7, 0xFA))
                    .corner_radius(10)
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xE2, 0xE4, 0xEA)))
                    .inner_margin(egui::Margin::same(10))
                    .show(&mut child, |ui| {
                        ui.set_width(inner.width() - 20.0);
                        egui::ScrollArea::vertical().id_salt("setup_terms_scroll").max_height(190.0).show(ui, |ui| {
                            let body = if self.terms_tab == 0 { TERMS_MD } else { PRIVACY_MD };
                            ui.add(egui::Label::new(RichText::new(body).size(12.0).color(TEXT)).wrap());
                        });
                    });
                child.add_space(8.0);
                check(&mut child, &mut self.terms_accepted, "I have read and accept the Privacy Policy and Terms of Service");
                match buttons(ui, btn_row, Some("Back"), Some("Accept & Next"), self.terms_accepted) {
                    Action::Secondary => self.page = Page::Welcome,
                    Action::Primary => self.page = Page::Options,
                    _ => {}
                }
            }
            Page::Options if self.mode == Mode::Install => {
                heading(&mut child, "Choose how to install", "NoteSys goes in this folder. Your notebooks are kept separately in Documents.");
                child.add_space(14.0);
                child.label(RichText::new("Install folder").size(13.5).color(MUTED));
                child.horizontal(|ui| {
                    let w = ui.available_width() - 100.0;
                    egui::Frame::new().fill(Color32::from_rgb(0xF4, 0xF5, 0xF8)).corner_radius(10).stroke(Stroke::new(1.0_f32, Color32::from_rgb(0xE2, 0xE4, 0xEA))).inner_margin(egui::Margin::symmetric(10, 2)).show(ui, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.dir_text).frame(false).desired_width(w - 24.0).font(FontId::proportional(14.5)).margin(egui::Margin::symmetric(0, 6)));
                    });
                    if ui.add(egui::Button::new(RichText::new("Browse\u{2026}").color(ACCENT)).corner_radius(16).min_size(Vec2::new(84.0, 32.0))).clicked()
                        && let Some(p) = rfd::FileDialog::new().set_directory(PathBuf::from(self.dir_text.trim())).pick_folder()
                    {
                        self.dir_text = install::dir_from_picked(p).to_string_lossy().into_owned();
                    }
                });
                let problem = install::validate_dir(std::path::Path::new(self.dir_text.trim())).err();
                if let Some(p) = &problem {
                    child.label(RichText::new(p).size(13.0).color(RED));
                }
                child.add_space(14.0);
                check(&mut child, &mut self.opts.start_menu, "Add NoteSys to the Start menu");
                check(&mut child, &mut self.opts.desktop, "Put a shortcut on the desktop");
                check(&mut child, &mut self.opts.associate, "Open .notes notebooks with NoteSys");
                check(&mut child, &mut self.launch_after, "Open NoteSys when Setup finishes");
                child.add_space(10.0);
                child.label(RichText::new(format!("Your notebooks: {}", self.layout.user_data.display())).size(13.0).color(MUTED));
                match buttons(ui, btn_row, Some("Back"), Some("Next"), problem.is_none()) {
                    Action::Secondary => self.page = Page::Terms,
                    Action::Primary => {
                        let w = services::Where::real();
                        self.cloud_installed = services::Service::ALL.into_iter().map(|s| (s, install::is_service_installed(s, &w))).collect();
                        self.page = Page::Cloud;
                    }
                    _ => {}
                }
            }
            Page::Cloud => {
                heading(&mut child, "Save your notes to the cloud?", "Pick the services you use. Setup installs the ones this PC does not have yet (with winget) and notes are saved to Documents\\NoteSys and to a NoteSys folder in each.");
                child.add_space(8.0);
                for (svc, installed) in self.cloud_installed.clone() {
                    let mut on = self.opts.cloud.contains(&svc);
                    let label = if installed { format!("{}  (on this PC)", svc.name()) } else { format!("{}  (will be installed)", svc.name()) };
                    check(&mut child, &mut on, &label);
                    if on && !self.opts.cloud.contains(&svc) {
                        self.opts.cloud.push(svc);
                    } else if !on {
                        self.opts.cloud.retain(|s| *s != svc);
                    }
                }
                child.add_space(8.0);
                child.label(RichText::new("Installing an app can take a minute and may ask Windows for permission. Open each app once and sign in: NoteSys starts saving there by itself. Skip all to keep notes on this PC only.").size(13.0).color(MUTED));
                match buttons(ui, btn_row, Some("Back"), Some("Install"), true) {
                    Action::Secondary => self.page = Page::Options,
                    Action::Primary => self.start(&ctx),
                    _ => {}
                }
            }
            Page::Options => {
                heading(&mut child, "Remove NoteSys?", "This removes the program, its shortcuts and its entry in Windows Settings.");
                child.add_space(18.0);
                child.label(RichText::new(format!("Program folder: {}", self.layout.install_dir.display())).size(13.5).color(MUTED));
                child.add_space(14.0);
                egui::Frame::new().fill(Color32::from_rgb(0xFD, 0xF0, 0xEE)).corner_radius(12).inner_margin(egui::Margin::same(14)).show(&mut child, |ui| {
                    ui.set_width(inner.width() - 28.0);
                    check(ui, &mut self.opts.delete_user_data, "Also delete my notebooks, profile and settings");
                    ui.label(RichText::new(format!("Everything in {} will be erased and cannot be recovered. Leave this off to keep your notes for later.", self.layout.user_data.display())).size(13.0).color(MUTED));
                });
                match buttons(ui, btn_row, Some("Cancel"), Some("Uninstall"), true) {
                    Action::Secondary => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Action::Primary => self.start(&ctx),
                    _ => {}
                }
            }
            Page::Working => {
                let verb = if self.mode == Mode::Install { "Installing NoteSys" } else { "Removing NoteSys" };
                heading(&mut child, verb, "Please wait. This only takes a moment.");
                child.add_space(24.0);
                self.shown += (self.target - self.shown) * 0.12;
                let (bar, _) = child.allocate_exact_size(Vec2::new(inner.width(), 8.0), Sense::hover());
                child.painter().rect_filled(bar, 4, Color32::from_rgb(0xE6, 0xE8, 0xEE));
                child.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * self.shown.clamp(0.0, 1.0), bar.height())), 4, ACCENT);
                child.add_space(20.0);
                let order: &[Step] = if self.mode == Mode::Install { &[Step::Files, Step::Folders, Step::Cloud, Step::Shortcuts, Step::Register] } else { &[Step::Shortcuts, Step::Register, Step::Files, Step::Folders] };
                for s in order {
                    let finished = self.done_steps.contains(s);
                    let current = *s == self.step && !finished;
                    child.horizontal(|ui| {
                        let (m, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        if finished {
                            ui.painter().circle_filled(m.center(), 8.0, GREEN);
                            ui.painter().text(m.center(), Align2::CENTER_CENTER, "\u{2713}", FontId::proportional(11.0), Color32::WHITE);
                        } else if current {
                            ui.painter().circle_stroke(m.center(), 8.0, Stroke::new(2.0_f32, ACCENT));
                        } else {
                            ui.painter().circle_stroke(m.center(), 8.0, Stroke::new(1.5_f32, Color32::from_rgb(0xD0, 0xD3, 0xDC)));
                        }
                        let label = if self.mode == Mode::Install { s.install_label() } else { s.uninstall_label() };
                        ui.label(RichText::new(label).size(15.0).color(if finished || current { TEXT } else { MUTED }));
                    });
                    child.add_space(4.0);
                }
            }
            Page::Done => {
                let (mark, _) = child.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                child.painter().circle_filled(mark.center(), 28.0, GREEN);
                child.painter().text(mark.center(), Align2::CENTER_CENTER, "\u{2713}", FontId::new(30.0, semibold()), Color32::WHITE);
                child.add_space(10.0);
                let (t, d) = if self.mode == Mode::Install { ("NoteSys is ready", format!("Installed in {}.", self.layout.install_dir.display())) } else { ("NoteSys was removed", if self.opts.delete_user_data { "Your notebooks were deleted too.".to_string() } else { format!("Your notebooks are still in {}.", self.layout.user_data.display()) }) };
                heading(&mut child, t, &d);
                if self.mode == Mode::Install {
                    child.add_space(16.0);
                    check(&mut child, &mut self.launch_after, "Open NoteSys now");
                    child.add_space(6.0);
                    child.label(RichText::new(format!("Your notebooks live in {}. Back that folder up to keep them safe.", self.layout.user_data.display())).size(13.0).color(MUTED));
                    for line in install::read_cloud_report(&self.layout) {
                        child.add_space(4.0);
                        child.label(RichText::new(line).size(13.0).color(MUTED));
                    }
                }
                if buttons(ui, btn_row, None, Some("Finish"), true) == Action::Primary {
                    if self.mode == Mode::Install && self.launch_after {
                        platform::launch(&self.layout.exe());
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Page::Failed(msg) => {
                let (mark, _) = child.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                child.painter().circle_filled(mark.center(), 28.0, RED);
                child.painter().text(mark.center(), Align2::CENTER_CENTER, "!", FontId::new(30.0, semibold()), Color32::WHITE);
                child.add_space(10.0);
                heading(&mut child, "That did not work", &msg);
                match buttons(ui, btn_row, Some("Close"), Some("Try again"), true) {
                    Action::Secondary => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                    Action::Primary => self.start(&ctx),
                    _ => {}
                }
            }
        }
    }
}

fn heading(ui: &mut egui::Ui, title: &str, sub: &str) {
    ui.label(RichText::new(title).size(28.0).family(semibold()));
    ui.add_space(2.0);
    ui.label(RichText::new(sub).size(15.0).color(MUTED));
}

fn check(ui: &mut egui::Ui, on: &mut bool, label: &str) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().min(520.0), 32.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let box_r = Rect::from_center_size(Pos2::new(rect.left() + 11.0, rect.center().y), Vec2::splat(20.0));
    if *on {
        ui.painter().rect_filled(box_r, 6, ACCENT);
        ui.painter().text(box_r.center(), Align2::CENTER_CENTER, "\u{2713}", FontId::proportional(14.0), Color32::WHITE);
    } else {
        ui.painter().rect_stroke(box_r, 6, Stroke::new(1.6_f32, Color32::from_rgb(0xB8, 0xBC, 0xC8)), egui::StrokeKind::Inside);
    }
    ui.painter().text(Pos2::new(rect.left() + 30.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(15.0), TEXT);
}

#[derive(PartialEq, Eq)]
enum Action {
    None,
    Primary,
    Secondary,
}

/// Pill buttons at the bottom right: optional "Back"-style text button and the main action.
fn buttons(ui: &mut egui::Ui, row: Rect, secondary: Option<&str>, primary: Option<&str>, enabled: bool) -> Action {
    let mut action = Action::None;
    let mut right = row.right();
    if let Some(label) = primary {
        let r = Rect::from_min_size(Pos2::new(right - 140.0, row.bottom() - 40.0), Vec2::new(140.0, 40.0));
        let resp = ui.interact(r, ui.id().with(("primary", label)), if enabled { Sense::click() } else { Sense::hover() });
        let fill = if !enabled { ACCENT.gamma_multiply(0.35) } else if resp.is_pointer_button_down_on() { ACCENT.gamma_multiply(0.82) } else if resp.hovered() { ACCENT.gamma_multiply(0.92) } else { ACCENT };
        ui.painter().rect_filled(r, 20, fill);
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::new(16.0, semibold()), Color32::WHITE);
        if resp.clicked() {
            action = Action::Primary;
        }
        right -= 152.0;
    }
    if let Some(label) = secondary {
        let r = Rect::from_min_size(Pos2::new(right - 100.0, row.bottom() - 40.0), Vec2::new(100.0, 40.0));
        let resp = ui.interact(r, ui.id().with(("secondary", label)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, 20, Color32::from_rgb(0xEE, 0xF0, 0xF5));
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, label, FontId::proportional(16.0), ACCENT);
        if resp.clicked() {
            action = Action::Secondary;
        }
    }
    action
}
