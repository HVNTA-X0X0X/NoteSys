//! First launch: create the local account, then an interactive tour that has the user try the real
//! tools in a real notebook. Also the shared avatar painter used by the library header and the
//! account page.

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use super::state::{ActiveTool, NoteSysApp};
use super::theme::{accent_color, is_dark, semibold_family, text_muted, text_primary, text_secondary};
use crate::model::account::{self, Account};

pub struct Onboarding {
    pub step: u8,
    pub done: bool,
    pub terms_accepted: bool,
    pub name: String,
    pub username: String,
    pub username_touched: bool,
    pub avatar: Option<Vec<u8>>,
    pub avatar_tex: Option<egui::TextureHandle>,
    pub error: Option<String>,
}

impl Default for Onboarding {
    fn default() -> Self {
        // Middle ground: land straight in the Library so first-time users can open/annotate a PDF
        // immediately, while Profile Setup and the Interactive Tour remain one click away.
        Self {
            step: 0,
            done: true,
            terms_accepted: false,
            name: String::new(),
            username: String::new(),
            username_touched: false,
            avatar: None,
            avatar_tex: None,
            error: None,
        }
    }
}

/// Username suggestion from a display name: lowercase letters and digits only.
pub fn suggest_username(name: &str) -> String {
    let s: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
    s.chars().take(account::USERNAME_MAX).collect()
}

/// A picture as an egui texture, or `None` if it cannot be decoded.
pub fn texture_from_png(ctx: &egui::Context, name: &str, png: &[u8]) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let ci = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture(name, ci, egui::TextureOptions::LINEAR))
}

/// A round picture: the texture clipped to a circle (a textured triangle fan).
pub fn paint_circle_image(painter: &egui::Painter, center: Pos2, r: f32, tex: &egui::TextureHandle) {
    let n = 64;
    let mut mesh = egui::epaint::Mesh::with_texture(tex.id());
    let v = |p: Pos2, uv: Pos2| egui::epaint::Vertex { pos: p, uv, color: Color32::WHITE };
    mesh.vertices.push(v(center, Pos2::new(0.5, 0.5)));
    for i in 0..=n {
        let a = std::f32::consts::TAU * i as f32 / n as f32;
        let (c, s) = (a.cos(), a.sin());
        mesh.vertices.push(v(Pos2::new(center.x + r * c, center.y + r * s), Pos2::new(0.5 + 0.5 * c, 0.5 + 0.5 * s)));
    }
    for i in 0..n as u32 {
        mesh.indices.extend_from_slice(&[0, 1 + i, 2 + i]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// BoardUI / NSM UI account avatar: circular image or monogram initial on accent with 1 px hairline ring.
pub fn paint_avatar(painter: &egui::Painter, center: Pos2, r: f32, tex: Option<&egui::TextureHandle>, initial: char) {
    match tex {
        Some(t) => paint_circle_image(painter, center, r, t),
        None => {
            painter.circle_filled(center, r, accent_color());
            painter.text(center, Align2::CENTER_CENTER, initial.to_string(), FontId::new(r * 0.95, semibold_family()), Color32::WHITE);
        }
    }
    painter.circle_stroke(center, r, Stroke::new(1.0_f32, Color32::from_white_alpha(if is_dark() { 36 } else { 48 })));
}

/// Load the saved picture into a texture once.
pub fn ensure_avatar(ctx: &egui::Context, app: &mut NoteSysApp) {
    if app.avatar_checked || app.account.is_none() {
        return;
    }
    app.avatar_checked = true;
    if let Some(png) = account::load_avatar_from(&account::profile_dir()) {
        app.avatar_tex = texture_from_png(ctx, "account-avatar", &png);
    }
}

fn pick_picture() -> Option<Vec<u8>> {
    let path = rfd::FileDialog::new().add_filter("Pictures", &["png", "jpg", "jpeg"]).pick_file()?;
    std::fs::read(path).ok()
}

fn primary_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), if enabled { Sense::click() } else { Sense::hover() });
    let fill = if !enabled {
        accent_color().gamma_multiply(0.35)
    } else if resp.is_pointer_button_down_on() {
        accent_color().gamma_multiply(0.82)
    } else if resp.hovered() {
        accent_color().gamma_multiply(0.92)
    } else {
        accent_color()
    };
    ui.painter().rect_filled(rect, 23, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::new(18.0, semibold_family()), Color32::WHITE);
    resp
}

/// A text field with a visible rounded frame that turns accent-coloured while focused.
fn field(ui: &mut egui::Ui, text: &mut String, hint: &str, prefix: Option<&str>) -> egui::Response {
    let id = ui.next_auto_id();
    let focused = ui.memory(|m| m.has_focus(id.with("edit")));
    let stroke = if focused { Stroke::new(2.0_f32, accent_color()) } else { Stroke::NONE };
    let frame = egui::Frame::new().fill(if is_dark() { Color32::from_rgb(38, 38, 42) } else { Color32::from_rgb(0xF4, 0xF5, 0xF8) }).corner_radius(12).stroke(stroke).inner_margin(egui::Margin::symmetric(12, 4));
    frame
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if let Some(p) = prefix {
                    ui.label(RichText::new(p).size(18.0).color(text_muted()));
                }
                ui.add(egui::TextEdit::singleline(text).id(id.with("edit")).hint_text(hint).font(FontId::proportional(18.0)).frame(false).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(0, 8)))
            })
            .inner
        })
        .inner
}

fn backdrop(ui: &mut egui::Ui, rect: Rect) {
    let (top, bottom) = if is_dark() { (Color32::from_rgb(12, 14, 22), Color32::BLACK) } else { (Color32::from_rgb(226, 236, 252), Color32::from_rgb(250, 250, 252)) };
    let mut mesh = egui::epaint::Mesh::default();
    let v = |p: Pos2, c: Color32| egui::epaint::Vertex { pos: p, uv: Pos2::ZERO, color: c };
    mesh.vertices.extend([v(rect.left_top(), top), v(rect.right_top(), top), v(rect.right_bottom(), bottom), v(rect.left_bottom(), bottom)]);
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// The first-run screens. Does nothing once the account exists and the last step is dismissed.
pub fn show(ctx: &egui::Context, app: &mut NoteSysApp) {
    if app.onboarding.done {
        return;
    }
    if app.account.is_some() && app.onboarding.step < 2 {
        app.onboarding.done = true;
        return;
    }
    // Wait for the splash screen to finish first.
    if app.started.elapsed().as_secs_f32() < super::splash::DURATION {
        return;
    }
    let screen = ctx.screen_rect();
    let card_w = 520.0_f32.min(screen.width() - 32.0);
    egui::Area::new(egui::Id::new("onboarding_root")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ctx, |ui| {
        ui.set_clip_rect(screen);
        let (rect, _) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
        backdrop(ui, rect);
        let top = (screen.center().y - 290.0).max(screen.top() + 16.0);
        let card = Rect::from_min_size(Pos2::new(screen.center().x - card_w * 0.5, top), Vec2::new(card_w, 100.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(card.with_max_y(screen.bottom() - 16.0)));
        egui::Frame::new()
            .fill(if is_dark() { Color32::from_rgb(20, 20, 22) } else { Color32::WHITE })
            .corner_radius(28)
            .inner_margin(egui::Margin::same(32))
            .shadow(egui::Shadow { offset: [0, 18], blur: 48, spread: 0, color: Color32::from_black_alpha(60) })
            .show(&mut child, |ui| {
                ui.set_width(card_w - 64.0_f32);
                let (dx, slide_alpha) = super::motion::directional_slide_offset(
                    ctx,
                    egui::Id::new("onboarding_step_slide"),
                    app.onboarding.step as usize,
                    1.0_f32,
                    22.0_f32,
                );
                ui.set_opacity(slide_alpha);
                ui.horizontal(|ui| {
                    if dx > 0.2 {
                        ui.add_space(dx);
                    }
                    ui.vertical(|ui| {
                        ui.set_width((card_w - 64.0_f32 - dx.abs()).max(180.0_f32));
                        match app.onboarding.step {
                            0 => step_welcome(ui, app),
                            1 => step_account(ui, ctx, app),
                            _ => step_ready(ui, ctx, app),
                        }
                    });
                });
            });
    });
}

fn step_welcome(ui: &mut egui::Ui, app: &mut NoteSysApp) {
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(112.0), Sense::hover());
        crate::brand::paint_emblem(ui.painter(), r);
        ui.add_space(16.0);
        ui.label(RichText::new("Welcome to NoteSys").size(32.0).family(semibold_family()).color(text_primary()));
        ui.add_space(4.0);
        ui.label(RichText::new("Handwriting, study and ideas in one private notebook.").size(16.0).color(text_secondary()));
    });
    ui.add_space(22.0);
    for (svg, head, body) in [
        ("lock", "Private by design", "Everything is saved on this computer, in Documents\\NoteSys. No account needed; cloud sync is optional and goes straight to your own service."),
        ("pen", "Made for a stylus", "Pressure, tilt, barrel buttons and palm rejection, with fountain, ballpoint, brush and pencil."),
        ("notebook", "Built for learning", "Math help, flashcards, searchable handwriting and hundreds of paper templates."),
    ] {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            super::svg_icons::paint_named(ui.painter(), r, svg, accent_color());
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(head).size(17.0).family(semibold_family()).color(text_primary()));
                ui.label(RichText::new(body).size(14.0).color(text_secondary()));
            });
        });
        ui.add_space(10.0);
    }
    ui.add_space(8.0);
    ui.checkbox(
        &mut app.onboarding.terms_accepted,
        RichText::new("I accept the NoteSys Privacy Policy & Terms of Service (MIT, 100% local-first)")
            .size(13.0)
            .color(text_secondary()),
    );
    ui.add_space(8.0);
    if primary_button(ui, "Get started", app.onboarding.terms_accepted).clicked() && app.onboarding.terms_accepted {
        app.onboarding.step = 1;
    }
}

fn step_account(ui: &mut egui::Ui, ctx: &egui::Context, app: &mut NoteSysApp) {
    ui.vertical_centered(|ui| {
        ui.label(RichText::new("Create your account").size(28.0).family(semibold_family()).color(text_primary()));
        ui.label(RichText::new("It stays on this computer. Nobody else can see it.").size(15.0).color(text_secondary()));
        ui.add_space(18.0);
        let (r, resp) = ui.allocate_exact_size(Vec2::splat(112.0), Sense::click());
        let initial = account::clean_name(&app.onboarding.name).ok().and_then(|n| n.chars().next()).unwrap_or('N');
        paint_avatar(ui.painter(), r.center(), 56.0, app.onboarding.avatar_tex.as_ref(), initial);
        ui.painter().circle_filled(r.right_bottom() - Vec2::new(14.0, 14.0), 17.0, accent_color());
        super::svg_icons::paint_named(ui.painter(), Rect::from_center_size(r.right_bottom() - Vec2::new(14.0, 14.0), Vec2::splat(20.0)), "image", Color32::WHITE);
        if resp.on_hover_text("Choose a profile picture").clicked()
            && let Some(bytes) = pick_picture() {
                match account::avatar_png(&bytes) {
                    Some(png) => {
                        app.onboarding.avatar_tex = texture_from_png(ctx, "onboarding-avatar", &png);
                        app.onboarding.avatar = Some(bytes);
                        app.onboarding.error = None;
                    }
                    None => app.onboarding.error = Some("That file is not a picture we can read (use PNG or JPG).".into()),
                }
            }
        ui.label(RichText::new("Profile picture (optional)").size(13.0).color(text_muted()));
    });
    ui.add_space(16.0);
    ui.label(RichText::new("Your name").size(14.0).color(text_secondary()));
    let name_resp = field(ui, &mut app.onboarding.name, "Ada Lovelace", None);
    if name_resp.changed() && !app.onboarding.username_touched {
        app.onboarding.username = suggest_username(&app.onboarding.name);
    }
    ui.add_space(10.0);
    ui.label(RichText::new("Username").size(14.0).color(text_secondary()));
    let r = field(ui, &mut app.onboarding.username, "ada", Some("@"));
    if r.changed() {
        app.onboarding.username_touched = true;
    }
    ui.add_space(4.0);
    ui.label(RichText::new("Your username and the date you joined are set now and can never be changed.").size(13.0).color(text_muted()));
    let name_ok = account::clean_name(&app.onboarding.name);
    let user_ok = account::clean_username(&app.onboarding.username);
    let problem = match (&name_ok, &user_ok, app.onboarding.name.is_empty() || app.onboarding.username.is_empty()) {
        (_, _, true) => None,
        (Err(e), _, _) => Some(e.to_string()),
        (_, Err(e), _) => Some(e.to_string()),
        _ => None,
    };
    if let Some(p) = problem.or_else(|| app.onboarding.error.clone()) {
        ui.add_space(4.0);
        ui.label(RichText::new(p).size(13.5).color(Color32::from_rgb(0xE5, 0x45, 0x3A)));
    }
    ui.add_space(14.0);
    if primary_button(ui, "Create account", name_ok.is_ok() && user_ok.is_ok()).clicked() {
        match Account::new(&app.onboarding.name, &app.onboarding.username, chrono::Utc::now()) {
            Ok(acct) => {
                let saved = acct.save();
                let dir = account::profile_dir();
                let pic = match &app.onboarding.avatar {
                    Some(b) => account::save_avatar_to(&dir, b),
                    None => Ok(()),
                };
                match saved.and(pic) {
                    Ok(()) => {
                        app.account = Some(acct);
                        app.avatar_tex = app.onboarding.avatar_tex.take();
                        app.avatar_checked = true;
                        app.onboarding.step = 2;
                        app.onboarding.error = None;
                    }
                    Err(e) => app.onboarding.error = Some(e.to_string()),
                }
            }
            Err(e) => app.onboarding.error = Some(e.to_string()),
        }
    }
}

fn step_ready(ui: &mut egui::Ui, ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(acct) = app.account.clone() else { return };
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(96.0), Sense::hover());
        paint_avatar(ui.painter(), r.center(), 48.0, app.avatar_tex.as_ref(), acct.initial());
        ui.add_space(12.0);
        ui.label(RichText::new(format!("You're in, {}", acct.name)).size(28.0).family(semibold_family()).color(text_primary()));
        ui.label(RichText::new(format!("@{}  \u{b7}  joined {}", acct.username, acct.joined.with_timezone(&chrono::Local).format("%-d %B %Y"))).size(15.0).color(text_secondary()));
        ui.add_space(14.0);
        ui.label(RichText::new("Take a two-minute tour: you will try every tool in a real notebook.").size(15.0).color(text_secondary()));
    });
    ui.add_space(18.0);
    if primary_button(ui, "Start the tour", true).clicked() {
        app.onboarding.done = true;
        start_tour(ctx, app);
    }
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        if ui.add(egui::Button::new(RichText::new("Skip for now").size(15.0).color(accent_color())).frame(false)).clicked() {
            app.onboarding.done = true;
            finish_intro(app);
        }
    });
}

fn finish_intro(app: &mut NoteSysApp) {
    if let Some(a) = &mut app.account {
        a.intro_done = true;
        let _ = a.save();
    }
}

// ---- the interactive tour -------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Goal {
    Write,
    Style,
    Highlight,
    Erase,
    Select,
    TypeText,
    Shape,
    AddPage,
    Sidebar,
    DarkMode,
}

const STEPS: [(Goal, &str, &str); 10] = [
    (Goal::Write, "Write something", "Pick the Pen (top bar) and write a word with your stylus, finger or mouse."),
    (Goal::Style, "Change the ink", "Tap another colour or thickness in the pen strip under the top bar."),
    (Goal::Highlight, "Highlight", "Choose the Highlighter, the marker icon next to the pen."),
    (Goal::Erase, "Erase", "Choose the Eraser and rub out part of your writing."),
    (Goal::Select, "Select and move", "Use the Lasso, or simply circle your writing with the pen. Then drag it to move it."),
    (Goal::TypeText, "Type text", "Choose the T tool, tap the page, type a sentence, then tap outside the box."),
    (Goal::Shape, "Draw a shape", "Choose Shapes and drag on the page. Try the flowchart shapes at the end of the strip."),
    (Goal::AddPage, "Add a page", "Tap the page+ button at the right of the top bar."),
    (Goal::Sidebar, "Browse your pages", "Tap the sidebar button at the far left to show page thumbnails and the outline."),
    (Goal::DarkMode, "Make it yours", "Tap the moon at the top right to switch to dark mode. Accent colours live in Settings."),
];

#[derive(Clone, Copy, Default)]
struct Base {
    strokes: usize,
    texts: usize,
    shapes: usize,
    pages: usize,
    color: usize,
    width: usize,
    theme: u8,
    sidebar: bool,
}

pub struct Tour {
    step: usize,
    base: Base,
}

fn counts(app: &NoteSysApp) -> Base {
    let mut b = Base { color: app.tools.pen_color_idx, width: app.tools.pen_width_idx, theme: app.tools.theme_mode, sidebar: app.sidebar_open, ..Default::default() };
    if let Some(d) = app.active_doc() {
        let p = &d.notebook.pages;
        b.strokes = p.iter().map(|x| x.strokes.len()).sum();
        b.texts = p.iter().map(|x| x.text_boxes.iter().filter(|t| !t.text.trim().is_empty()).count()).sum();
        b.shapes = p.iter().map(|x| x.shapes.len()).sum();
        b.pages = p.len();
    }
    b
}

fn reached(goal: Goal, app: &NoteSysApp, base: &Base) -> bool {
    let now = counts(app);
    match goal {
        Goal::Write => now.strokes > base.strokes,
        Goal::Style => now.color != base.color || now.width != base.width,
        Goal::Highlight => app.tools.active_tool == ActiveTool::Highlighter,
        Goal::Erase => now.strokes < base.strokes || app.tools.active_tool == ActiveTool::Eraser && app.active_capture.is_some(),
        Goal::Select => app.active_doc().is_some_and(|d| !d.lasso.is_empty()),
        Goal::TypeText => now.texts > base.texts,
        Goal::Shape => now.shapes > base.shapes,
        Goal::AddPage => now.pages > base.pages,
        Goal::Sidebar => now.sidebar != base.sidebar,
        Goal::DarkMode => now.theme != base.theme,
    }
}

/// Open a fresh "Welcome" notebook and begin the tour in it.
pub fn start_tour(_ctx: &egui::Context, app: &mut NoteSysApp) {
    use crate::model::archive::NotebookAssets;
    use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
    let mut nb = Notebook::new("Welcome to NoteSys", None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Dotted, PaperTheme::White);
    let name = app.account.as_ref().map(|a| a.name.clone()).unwrap_or_default();
    if let Some(page) = nb.pages.first_mut() {
        page.text_boxes.push(crate::model::ink::TextBox {
            id: uuid::Uuid::new_v4(),
            x: 18.0,
            y: 18.0,
            width: 174.0,
            height: 30.0,
            text: format!("Welcome, {name}!\nThis page is yours to experiment on. Follow the tips below."),
            font_size_pt: 16.0,
            color: crate::model::ink::RgbaColor::rgb(20, 22, 26),
            line_spacing: 1.2,
            ..Default::default()
        });
    }
    app.create_and_open_notebook(nb, NotebookAssets::default());
    app.sidebar_open = false;
    app.tools.active_tool = ActiveTool::Pen;
    app.tour = Some(Tour { step: 0, base: counts(app) });
}

/// The coach card at the bottom of the editor while the tour runs.
pub fn show_tour(ctx: &egui::Context, app: &mut NoteSysApp) {
    let Some(tour) = &app.tour else { return };
    let (step, base) = (tour.step, tour.base);
    if app.screen != super::state::AppScreen::Workspace {
        return;
    }
    let (goal, title, body) = STEPS[step.min(STEPS.len() - 1)];
    let done = reached(goal, app, &base);
    let screen = ctx.screen_rect();
    let mut advance = false;
    let mut end = false;
    egui::Area::new(egui::Id::new("tour_card")).order(egui::Order::Tooltip).fixed_pos(Pos2::new(screen.center().x, screen.bottom() - 24.0)).pivot(Align2::CENTER_BOTTOM).show(ctx, |ui| {
        egui::Frame::new()
            .fill(if is_dark() { Color32::from_rgb(28, 28, 30) } else { Color32::WHITE })
            .corner_radius(20)
            .inner_margin(egui::Margin::symmetric(20, 16))
            .shadow(egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(70) })
            .stroke(Stroke::new(if done { 2.0_f32 } else { 0.0 }, Color32::from_rgb(0x34, 0xC7, 0x59)))
            .show(ui, |ui| {
                ui.set_width(460.0_f32.min(screen.width() - 40.0));
                ui.horizontal(|ui| {
                    for i in 0..STEPS.len() {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(if i == step { 22.0 } else { 8.0 }, 8.0), Sense::hover());
                        ui.painter().rect_filled(r, 4, if i <= step { accent_color() } else { text_muted().gamma_multiply(0.4) });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} of {}", step + 1, STEPS.len())).size(13.0).color(text_muted()));
                    });
                });
                ui.add_space(8.0);
                ui.label(RichText::new(if done { format!("\u{2713} {title}") } else { title.to_string() }).size(20.0).family(semibold_family()).color(if done { Color32::from_rgb(0x34, 0xC7, 0x59) } else { text_primary() }));
                ui.label(RichText::new(body).size(15.0).color(text_secondary()));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("End tour").size(14.0).color(text_muted())).frame(false)).clicked() {
                        end = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let last = step + 1 >= STEPS.len();
                        let label = if done { if last { "Finish" } else { "Next" } } else { "Skip step" };
                        let btn = egui::Button::new(RichText::new(label).size(15.0).color(if done { Color32::WHITE } else { accent_color() })).fill(if done { accent_color() } else { Color32::TRANSPARENT }).corner_radius(16).min_size(Vec2::new(96.0, 32.0));
                        if ui.add(btn).clicked() {
                            advance = true;
                        }
                    });
                });
            });
    });
    // Moving on is automatic a moment after the goal is reached.
    if done {
        ctx.request_repaint_after(std::time::Duration::from_millis(900));
        let since: Option<f64> = ctx.data(|d| d.get_temp(egui::Id::new("tour_done_at")));
        let now = ctx.input(|i| i.time);
        match since {
            None => ctx.data_mut(|d| d.insert_temp(egui::Id::new("tour_done_at"), now)),
            Some(t) if now - t > 1.6 => advance = true,
            _ => {}
        }
    } else {
        ctx.data_mut(|d| d.remove::<f64>(egui::Id::new("tour_done_at")));
    }
    if end {
        app.tour = None;
        finish_intro(app);
        app.notify("Tour ended. Replay it any time from Settings > Account.");
    } else if advance {
        ctx.data_mut(|d| d.remove::<f64>(egui::Id::new("tour_done_at")));
        if step + 1 >= STEPS.len() {
            app.tour = None;
            finish_intro(app);
            app.notify("You're ready. Enjoy NoteSys!");
        } else {
            let base = counts(app);
            app.tour = Some(Tour { step: step + 1, base });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_are_suggested_from_the_name() {
        assert_eq!(suggest_username("Ada Lovelace"), "adalovelace");
        assert_eq!(suggest_username("  Zo\u{eb} O'Brien-Smith 3 "), "zoobriensmith3");
        assert!(account::clean_username(&suggest_username("Ada Lovelace")).is_ok());
        assert_eq!(suggest_username(&"x".repeat(60)).len(), account::USERNAME_MAX);
        assert_eq!(suggest_username("\u{1f600}"), "");
    }

    #[test]
    fn every_tour_step_has_distinct_text() {
        let mut titles: Vec<&str> = STEPS.iter().map(|s| s.1).collect();
        titles.sort();
        titles.dedup();
        assert_eq!(titles.len(), STEPS.len());
        assert!(STEPS.iter().all(|s| !s.2.is_empty()));
    }
}
