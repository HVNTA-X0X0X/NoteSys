#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brand;
mod i18n;
mod appearance;
mod cloud;
mod demo;
mod perf;
mod single_instance;
mod engine;
mod migrate;
mod model;
mod ocr;
mod prefs;
mod tooling;
mod ui;

use std::time::Instant;

use eframe::egui;
use egui::Vec2;

use engine::lasso::paste_clipboard;
use ui::canvas::show_workspace_canvas;
use ui::library_view::show_library_screen;
use ui::sidebar_view::show_workspace_sidebar;
use ui::state::{ActiveTool, AppScreen, NoteSysApp};
use ui::toolbar_view::{
    perform_redo, perform_undo, show_document_tab_bar, show_primary_toolbar,
    show_workspace_right_drawer,
};

fn preferred_renderer() -> eframe::Renderer {
    match std::env::var("NOTESYS_RENDERER")
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "glow" | "opengl" | "gl" => eframe::Renderer::Glow,
        _ => eframe::Renderer::Wgpu,
    }
}

fn native_options(
    msaa: u16,
    renderer: eframe::Renderer,
    wgpu_backends: eframe::wgpu::Backends,
) -> eframe::NativeOptions {
    eframe::NativeOptions {
        renderer,
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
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
                    #[cfg(target_os = "windows")]
                    instance_descriptor: eframe::wgpu::InstanceDescriptor {
                        backends: wgpu_backends,
                        ..Default::default()
                    },
                    power_preference: eframe::wgpu::PowerPreference::from_env().unwrap_or_else(|| {
                        if perf::is_low_power() {
                            eframe::wgpu::PowerPreference::LowPower
                        } else {
                            eframe::wgpu::PowerPreference::HighPerformance
                        }
                    }),
                    device_descriptor: std::sync::Arc::new(|adapter| {
                        let info = adapter.get_info();
                        if std::env::var_os("NOTESYS_TRACE_STARTUP").is_some() {
                            eprintln!("[wgpu] adapter={:?} backend={:?}", info.name, info.backend);
                        }
                        let base_limits = if info.backend == eframe::wgpu::Backend::Gl {
                            eframe::wgpu::Limits::downlevel_webgl2_defaults()
                        } else {
                            eframe::wgpu::Limits::default()
                        };
                        eframe::wgpu::DeviceDescriptor {
                            label: Some("notesys wgpu device"),
                            required_features: eframe::wgpu::Features::default(),
                            required_limits: eframe::wgpu::Limits {
                                max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d.min(8192),
                                ..base_limits
                            },
                            memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
                        }
                    }),
                    ..Default::default()
                },
            ),
            ..Default::default()
        },
        viewport: egui::ViewportBuilder::default()
            .with_title(brand::APP_DISPLAY_TITLE)
            .with_icon(std::sync::Arc::new(brand::window_icon()))
            .with_visible(false)
            // With the morph splash the window opens maximised and transparent and the splash card is
            // drawn (and grown) inside it, so the window itself is never resized while it plays.
            .with_inner_size(if demo::enabled() { demo::window_size() } else { [1200.0, 932.0] }) // 900 of content below the 32 px custom title bar
            .with_maximized(ui::splash::enabled())
            .with_min_inner_size([920.0, 620.0])
            .with_drag_and_drop(true)
            .with_decorations(false)
            // Transparent framebuffer is only needed during startup splash animation.
            .with_transparent(ui::splash::enabled()),
        // 4x hardware MSAA for the smoothest vector ink edges.
        multisampling: msaa,
        // The morph splash opens maximised; a remembered size would defeat it.
        persist_window: !ui::splash::enabled(),
        ..Default::default()
    }
}

/// Developer aid for screenshots and demos: `NOTESYS_DEV=material` opens Settings > Material;
/// `NOTESYS_THEME=light|dark` forces the theme.
fn apply_dev_overrides(app: &mut NoteSysApp) {
    if std::env::var("NOTESYS_DEV").is_ok() {
        app.onboarding.done = true;
        app.tour = None;
    }
    if let Ok(v) = std::env::var("NOTESYS_ACCENT") {
        let c: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if c.len() == 3 {
            app.tools.accent_color = [c[0], c[1], c[2]];
        }
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("calib") {
        app.settings_open = true;
        app.settings_page = ui::settings::SettingsPage::Calibration;
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("settings") {
        if app.account.is_none() {
            // In-memory demo profile for screenshots; never written to disk by this override.
            app.account = Some(model::account::Account {
                name: "Jordan Vale".into(),
                username: "jordan".into(),
                joined: chrono::Utc::now(),
                intro_done: true,
                tag: String::new(),
                signature_strokes: Vec::new(),
            });
        }
        app.settings_open = true;
        app.settings_page = ui::settings::SettingsPage::Main;
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("cloud") {
        app.settings_open = true;
        app.settings_page = ui::settings::SettingsPage::Cloud;
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("flight") {
        let stage = std::env::var("NOTESYS_FLIGHT_STAGE").unwrap_or_default();
        app.study.flight.dev_open(&stage);
    }
    // Dev: an empty library gets one notebook so the editor can be shown.
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("editor") && app.library.notebooks.is_empty() {
        let nb = model::document::Notebook::new("Demo", None, model::document::CoverStyle::Navy, model::document::PaperSize::A4, model::document::PaperTemplate::Dotted, model::document::PaperTheme::White);
        app.create_and_open_notebook(nb, Default::default());
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("editor")
        && let Some(id) = app.library.notebooks.first().map(|n| n.id)
    {
        app.open_notebook_by_id(id, None);
        app.tools.show_pen_popover = std::env::var("NOTESYS_POPOVER").is_ok();
        match std::env::var("NOTESYS_SHEET").as_deref() {
            Ok("toolbar") => app.toolbar_customize_open = true,
            Ok("export") => app.export_sheet = Some(Default::default()),
            Ok("import") => ui::sheets::open_import(app, true),
            _ => {}
        }
        app.right_drawer = match std::env::var("NOTESYS_DRAWER").as_deref() {
            Ok("audio") => ui::state::RightDrawer::Audio,
            Ok("add") => ui::state::RightDrawer::AddPage,
            Ok("share") => ui::state::RightDrawer::ShareExport,
            Ok("opts") => ui::state::RightDrawer::PageOptions,
            Ok("math") | Ok("tools") => ui::state::RightDrawer::SmartTools,
            _ => ui::state::RightDrawer::None,
        };
        if let Some(n) = std::env::var("NOTESYS_PAGES").ok().and_then(|v| v.parse::<usize>().ok()) {
            use model::document::{PaperTemplate, PaperTheme};
            for i in 1..n {
                app.insert_blank_page(ui::state::InsertPosition::LastPage, PaperTemplate::ALL[i % PaperTemplate::ALL.len()], PaperTheme::White);
            }
        }
        // Dev: write an expression onto the first page as handwriting, as if just written.
        if let Ok(expr) = std::env::var("NOTESYS_MATH")
            && let Some(doc) = app.open_docs.get_mut(app.active_tab)
            && let Some(paths) = engine::strokefont::render(&expr, (30.0, 70.0), 9.0)
        {
            let strokes: Vec<model::ink::Stroke> = paths
                .into_iter()
                .map(|p| {
                    let samples = p.iter().enumerate().map(|(i, q)| model::ink::StrokeSample { x: q.0, y: q.1, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 8 }).collect();
                    model::ink::Stroke::new(model::ink::PenTool::BallpointPen, model::ink::RgbaColor::rgb(20, 22, 26), 0.5, samples)
                })
                .collect();
            if let Some(last) = strokes.last().map(|s| s.id) {
                let page_id = doc.notebook.pages[0].id;
                doc.notebook.pages[0].strokes.extend(strokes);
                app.math_pending = Some((doc.notebook.id, page_id, last, 0.0));
            }
        }
        if std::env::var("NOTESYS_SHAPES").is_ok()
            && let Some(doc) = app.open_docs.get_mut(app.active_tab)
        {
            use model::ink::{RgbaColor, ShapeKind, VectorShape};
            let mk = |kind, pts: &[(f32, f32)], fill: bool, color: RgbaColor| VectorShape::simple(
                kind,
                pts.to_vec(),
                color,
                fill.then(|| color.with_alpha(60)),
                0.7,
            );
            let blue = RgbaColor::rgb(10, 100, 220);
            let red = RgbaColor::rgb(210, 50, 50);
            let green = RgbaColor::rgb(20, 150, 90);
            let hex = model::shapes::regular_polygon_in_box((30.0, 150.0), (70.0, 190.0), 6);
            let arc = mk(ShapeKind::Arc, &[(90.0, 190.0), (120.0, 150.0), (150.0, 190.0)], false, red);
            let arc_id = arc.id;
            let shapes = vec![
                mk(ShapeKind::SpeechBubble, &[(30.0, 105.0), (100.0, 135.0), (50.0, 152.0)], true, green),
                mk(ShapeKind::DoubleArrow, &[(110.0, 110.0), (170.0, 130.0)], false, blue),
                mk(ShapeKind::Polygon, &hex, true, blue),
                arc,
                mk(ShapeKind::Triangle, &[(165.0, 150.0), (185.0, 190.0), (145.0, 190.0)], true, red),
            ];
            let bounds = shapes[3].aabb();
            doc.notebook.pages[0].shapes.extend(shapes);
            doc.lasso.page_index = 0;
            doc.lasso.shape_ids = vec![arc_id];
            doc.lasso.bounds = Some(bounds);
        }
        if std::env::var("NOTESYS_TB").is_ok()
            && let Some(doc) = app.open_docs.get_mut(app.active_tab)
        {
            use model::ink::{RgbaColor, TextBox};
            let mk = |x: f32, y: f32, text: &str, rot: f32, z: i32| TextBox {
                id: uuid::Uuid::new_v4(), x, y, width: 70.0, height: 22.0, text: text.into(), font_size_pt: 14.0,
                color: RgbaColor::rgb(20, 20, 30), rotation_deg: rot, z, ..Default::default()
            };
            let a = mk(40.0, 100.0, "Box A (behind)", 0.0, 0);
            let b = mk(60.0, 110.0, "Box B on top, rotated", 18.0, 1);
            let sel = b.id;
            let (mn, mx) = model::boxes::BoxGeo::from_xywh(b.x, b.y, b.width, b.height, b.rotation_deg).aabb();
            doc.notebook.pages[0].text_boxes.extend([a, b]);
            doc.lasso.page_index = 0;
            if std::env::var("NOTESYS_TB").as_deref() == Ok("edit") {
                doc.active_text_box_id = Some(sel);
            }
            if std::env::var("NOTESYS_TB").as_deref() != Ok("edit") {
                doc.lasso.text_ids = vec![sel];
                doc.lasso.bounds = Some(model::ink::Aabb { min_x: mn.0, min_y: mn.1, max_x: mx.0, max_y: mx.1 });
            }
        }
        if std::env::var("NOTESYS_SIDEBAR").is_ok() {
            app.sidebar_open = true;
        }
        // Dev: put a picture on the first page and read it with OCR, as if "Recognize Text" was chosen.
        if let Ok(path) = std::env::var("NOTESYS_OCR_IMAGE")
            && let Ok(bytes) = std::fs::read(&path)
            && let Some(doc) = app.open_docs.get_mut(app.active_tab)
        {
            let (pw, _) = (doc.notebook.pages[0].width_mm, doc.notebook.pages[0].height_mm);
            let (iw, ih) = image::load_from_memory(&bytes).map(|i| (i.width() as f32, i.height() as f32)).unwrap_or((1240.0, 700.0));
            doc.assets.files.insert("img_ocr_demo.png".into(), bytes);
            doc.notebook.pages[0].images.push(model::ink::PageImage { asset_name: "img_ocr_demo.png".into(), x: 0.0, y: 10.0, width: pw, height: pw * ih / iw, ..Default::default() });
            doc.dirty = true;
            app.start_ocr(0);
        }
        // Dev: convert a file as if it had been dropped on the window.
        if let Ok(list) = std::env::var("NOTESYS_CONVERT") {
            app.start_migration(list.split(';').filter(|f| !f.is_empty()).map(std::path::PathBuf::from).collect());
        }
        if let Ok(list) = std::env::var("NOTESYS_BRUSHES") {
            for f in list.split(';').filter(|f| !f.is_empty()) {
                app.import_brush_file(std::path::Path::new(f));
            }
        }
        match std::env::var("NOTESYS_TOOL").as_deref() {
            Ok("pencil") => {
                app.tools.active_tool = ActiveTool::Pen;
                app.tools.pen_profile = model::ink::PenTool::Pencil;
            }
            Ok("procreate") => {
                app.tools.active_tool = ActiveTool::Pen;
                app.tools.pen_profile = model::ink::PenTool::Pencil;
                app.tools.procreate_pen = true;
                app.tools.procreate_brush = model::brushes::list().first().map(|(i, _)| *i);
            }
            Ok("brush") => {
                app.tools.active_tool = ActiveTool::Pen;
                app.tools.pen_profile = model::ink::PenTool::BrushPen;
            }
            Ok("eraser") => app.tools.active_tool = ActiveTool::Eraser,
            Ok("shapes") => app.tools.active_tool = ActiveTool::Shapes,
            Ok("highlighter") => app.tools.active_tool = ActiveTool::Highlighter,
            _ => {}
        }
    }
    if matches!(std::env::var("NOTESYS_DEV").as_deref(), Ok("text") | Ok("textdoc")) {
        let mut nb = model::document::Notebook::new_text_document("Sample document", None);
        if std::env::var("NOTESYS_DEV").as_deref() == Ok("textdoc") {
            use engine::styles::ParaStyle;
            let parts: [(&str, ParaStyle); 12] = [
                ("Field Notes", ParaStyle::Title),
                ("A short walk through the method.", ParaStyle::Subtitle),
                ("Introduction", ParaStyle::Heading(1)),
                ("Notes are best when they are short and easy to find again. This is body text. It has three sentences. Here is the last one.", ParaStyle::Normal),
                ("Method", ParaStyle::Heading(2)),
                ("Remember to cite sources.", ParaStyle::Callout),
                ("let answer = 42;", ParaStyle::Code),
                ("| Tool | Use |", ParaStyle::Table),
                ("| --- | --- |", ParaStyle::Table),
                ("| Pen | Draw and write |", ParaStyle::Table),
                ("A claim with a source.[^1]", ParaStyle::Normal),
                ("[^1]: The source of the claim.", ParaStyle::Normal),
            ];
            nb.page_setup.header = "{title}".into();
            nb.page_setup.footer = "Page {page} of {pages}".into();
            let (mut text, mut attrs) = (String::new(), Vec::new());
            for (i, (s, st)) in parts.iter().enumerate() {
                if i > 0 {
                    text.push('\n');
                    attrs.push(Default::default());
                }
                text.push_str(s);
                attrs.extend(s.chars().map(|_| st.signature()));
            }
            nb.flow_text = text;
            nb.flow_attrs = engine::richtext::encode_runs(&attrs);
        }
        app.create_and_open_notebook(nb, model::archive::NotebookAssets::default());
    }
    match std::env::var("NOTESYS_SECTION").as_deref() {
        Ok("favorites") => app.library_section = ui::state::LibrarySection::Favorites,
        Ok("trash") => app.library_section = ui::state::LibrarySection::Trash,
        _ => {}
    }
    if std::env::var("NOTESYS_VIEW").as_deref() == Ok("list") {
        app.library_grid_view = false;
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("newfolder") {
        app.new_folder_dialog_open = true;
    }
    if std::env::var("NOTESYS_DEV").as_deref() == Ok("newnb") {
        app.new_notebook_modal = Default::default();
        app.new_notebook_modal.open = true;
        if let Some(i) = std::env::var("NOTESYS_NBTMPL").ok().and_then(|v| v.parse::<usize>().ok()) {
            app.new_notebook_modal.template = model::document::PaperTemplate::ALL[i % model::document::PaperTemplate::ALL.len()];
        }
        app.new_notebook_modal.landscape = std::env::var("NOTESYS_LAND").is_ok();
    }
    if std::env::var("NOTESYS_DRAWER").as_deref() == Ok("pageopts") {
        app.right_drawer = ui::state::RightDrawer::PageOptions;
        app.drawer_content = ui::state::RightDrawer::PageOptions;
    }
    if let Some(v) = std::env::var("NOTESYS_TINT").ok().and_then(|v| v.parse::<f32>().ok()) {
        app.tools.mica_tint = v.clamp(0.0, 1.0);
    }
    match std::env::var("NOTESYS_THEME").as_deref() {
        Ok("light") => app.tools.theme_mode = 1,
        Ok("dark") => app.tools.theme_mode = 2,
        _ => {}
    }
}

fn env_pensim() -> &'static Option<String> {
    static VAL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    VAL.get_or_init(|| std::env::var("NOTESYS_PENSIM").ok())
}

fn env_dev_mode() -> &'static Option<String> {
    static VAL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    VAL.get_or_init(|| std::env::var("NOTESYS_DEV").ok())
}

/// Developer pen simulator: `NOTESYS_PENSIM=hover|draw|radial|eraser|calib`. It feeds a 250 Hz
/// stream of packets through the same queue the Windows layer uses, so the reticle, strokes,
/// barrel buttons and telemetry can be seen without a digitizer.
fn dev_pen_sim(app: &mut NoteSysApp, ctx: &egui::Context) {
    use engine::pen::{PenPacket, PenPhysical};
    let Some(script) = env_pensim().as_deref() else { return };
    let now = ctx.input(|i| i.time);
    let ppp = ctx.pixels_per_point();
    let from = app.dev_sim_t.unwrap_or(now - 0.016);
    app.dev_sim_t = Some(now);
    let mut t = from;
    let mut packets = Vec::new();
    while t < now {
        t += 0.004;
        let (pos, contact, raw, tilt, barrel, eraser) = match script {
            "draw" | "calib" => {
                let u = ((t - 2.0) / 2.5).clamp(0.0, 1.0) as f32;
                let drawing = (2.0..4.5).contains(&t);
                let x = 500.0 + u * 380.0;
                let y = 470.0 + (u * 9.0).sin() * 54.0;
                let pr = (u * std::f32::consts::PI).sin().powf(0.7);
                (egui::pos2(x, y), drawing, if drawing { (pr * 4095.0) as u32 } else { 0 }, [32.0 + u * 14.0, -20.0 + u * 8.0], false, false)
            }
            "radial" => (egui::pos2(680.0, 470.0), false, 0, [20.0, -10.0], false, (2.0..2.15).contains(&t)),
            "eraser" => (egui::pos2(680.0, 470.0), false, 0, [20.0, -10.0], t > 2.0, false),
            _ => (egui::pos2(680.0, 470.0), false, 0, [28.0, -18.0], false, false),
        };
        packets.push(PenPacket {
            pointer_id: 1,
            pos_px: [pos.x * ppp, pos.y * ppp],
            pressure_raw: raw,
            pressure_max: 4095,
            tilt_deg: tilt,
            rotation_deg: 0.0,
            time_ms: t * 1000.0 + 5_000_000.0,
            physical: PenPhysical { in_range: true, in_contact: contact, barrel, eraser_flag: eraser, ..Default::default() },
        });
    }
    engine::pen_native::inject(packets);
    ctx.request_repaint();
}

fn install_crash_log_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let ts = chrono::Utc::now().to_rfc3339();
        let thread = std::thread::current();
        let tname = thread.name().unwrap_or("unnamed");
        let entry = format!("PANIC [{ts}] on thread `{tname}`: {info}\n\n{bt}\n\n");
        let data_dir = model::archive::app_data_dir();
        let _ = std::fs::create_dir_all(&data_dir);
        for name in ["notesys_crash.log", "crash.log"] {
            let log_path = data_dir.join(name);
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
            {
                use std::io::Write as _;
                let _ = file.write_all(entry.as_bytes());
            }
        }
        let _ = std::fs::write("notesys_crash.log", &entry);
        prev(info);
    }));
}

fn main() -> eframe::Result<()> {
    install_crash_log_hook();
    // `notesys --export-brand <dir>` / `--soften-icons` / `--set-registrations` / `--make-demo`.
    let raw_cli: Vec<String> = std::env::args().skip(1).collect();
    if raw_cli.first().is_some_and(|arg| arg == "--bench-all") {
        let code = bench::run_spec(&raw_cli[1..]);
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }
    ui::sysfonts::start_scan();
    if let Some(code) = tooling::try_run_cli(&raw_cli) {
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == "--export-brand") {
        let dir = args.next().map(std::path::PathBuf::from).unwrap_or_else(|| "assets/brand".into());
        match brand::export_assets(&dir) {
            Ok(()) => println!("wrote emblem assets to {}", dir.display()),
            Err(e) => {
                eprintln!("export failed: {e}");
                std::process::exit(1);
            }
        }
        return Ok(());
    }
    // `--new-window [uuid|path]` launches a standalone secondary window bypassing single-instance forwarding.
    let new_window = std::env::args_os().any(|a| a == "--new-window");
    // Files or notebook IDs passed on the command line (a double-clicked .notes file, "Open with").
    let raw_args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with("--"))
        .collect();
    let files: Vec<std::path::PathBuf> = raw_args.iter().map(std::path::PathBuf::from).collect();
    let _instance = if new_window {
        None
    } else {
        match single_instance::acquire() {
            Some(g) => Some(g),
            None => {
                // NoteSys is already running: pass the files to it and quit.
                single_instance::forward(&files);
                return Ok(());
            }
        }
    };
    // The morph splash sets the window size itself: forget the size an older version remembered.
    if ui::splash::enabled()
        && let Some(path) = eframe::storage_dir("NoteSys").map(|d| d.join("app.ron"))
        && let Ok(text) = std::fs::read_to_string(&path)
    {
        let kept: Vec<&str> = text.lines().filter(|l| !l.trim_start().starts_with("\"window\":")).collect();
        if kept.len() != text.lines().count() {
            let _ = std::fs::write(&path, kept.join("\n") + "\n");
        }
    }
    let run = |msaa: u16, renderer: eframe::Renderer, wgpu_backends: eframe::wgpu::Backends| {
        eframe::run_native(
            "NoteSys",
            native_options(msaa, renderer, wgpu_backends),
            Box::new(|cc| {
                // Recommended by egui 0.31: prevents phantom endless repaint loops on layout shifts.
                cc.egui_ctx.options_mut(|o| {
                    o.repaint_on_widget_change = false;
                });
                if !new_window {
                    single_instance::watch(cc.egui_ctx.clone());
                    engine::global_hotkey::start(cc.egui_ctx.clone());
                }
                let mut look = std::env::var_os("NOTESYS_LOOK")
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|t| appearance::Appearance::from_json(&t).ok())
                    .unwrap_or_else(|| appearance::load_from(&appearance::dir()));
                let mut app = NoteSysApp::new(cc);
                let look_path = appearance::dir().join("appearance.json");
                let resolved_scale = if look_path.exists() {
                    look.ui_scale
                } else if (look.ui_scale - 1.0).abs() > 0.001 {
                    look.ui_scale
                } else {
                    app.tools.ui_scale
                }
                .clamp(0.85, 1.5);
                look.ui_scale = resolved_scale;
                app.tools.ui_scale = resolved_scale;
                appearance::set(look.clone());
                cc.egui_ctx.set_zoom_factor(resolved_scale);
                ui::theme::apply_visuals(&cc.egui_ctx);
                let init_rev = appearance::revision();
                let init_sig: u64 = {
                    use std::hash::{Hash, Hasher};
                    let mut h = rustc_hash::FxHasher::default();
                    (
                        look.toolbar,
                        look.tab_bar,
                        look.dark_flavour,
                        look.canvas_backdrop,
                        look.density,
                        look.corners,
                        look.icon_weight,
                        look.icon_shape,
                        look.material,
                        look.left_handed,
                        look.ui_scale.to_bits(),
                    )
                        .hash(&mut h);
                    (look.liquid_glass_enabled, look.liquid_glass_look).hash(&mut h);
                    h.finish()
                };
                cc.egui_ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("appearance_applied"), true);
                    d.insert_temp(egui::Id::new("appearance_rev"), init_rev);
                    d.insert_temp(egui::Id::new("appearance_visual_sig"), init_sig);
                    d.insert_temp(
                        egui::Id::new("appearance_schedule_hour"),
                        (look.schedule, look.dark_from_hour, look.dark_to_hour),
                    );
                });
                app.receives_launch_requests = !new_window;
                apply_dev_overrides(&mut app);
                app.demo = demo::Demo::from_env();
                for arg in &raw_args {
                    if let Ok(id) = uuid::Uuid::parse_str(arg) {
                        app.open_notebook_by_id(id, None);
                    } else {
                        app.open_file_argument(std::path::PathBuf::from(arg));
                    }
                }
                Ok(Box::new(app))
            }),
        )
    };
    let trace_startup = std::env::var_os("NOTESYS_TRACE_STARTUP").is_some();
    let proc_t0 = Instant::now();
    let primary = preferred_renderer();
    let primary_backends = eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
    if trace_startup {
        eprintln!("[startup +{:.1} ms] launching renderer={primary:?} backends={primary_backends:?}", proc_t0.elapsed().as_secs_f32() * 1000.0);
    }
    // Prefer WGPU DX12 on Windows (with Glow fallback) so AMD/NVIDIA/Intel drivers
    // don't spin in Vulkan ICDs or crash in OpenGL while keeping 0x MSAA (feathered stroke edges already anti-alias).
    match run(0, primary, primary_backends) {
        Ok(()) => Ok(()),
        Err(eframe::Error::NoGlutinConfigs(..)) => {
            if trace_startup {
                eprintln!("[startup +{:.1} ms] fallback -> Glow (0x MSAA)", proc_t0.elapsed().as_secs_f32() * 1000.0);
            }
            run(0, eframe::Renderer::Glow, eframe::wgpu::Backends::empty())
        }
        Err(err) if primary == eframe::Renderer::Wgpu => {
            if trace_startup {
                eprintln!("[startup +{:.1} ms] WGPU init failed ({err}); fallback -> Glow (0x MSAA)", proc_t0.elapsed().as_secs_f32() * 1000.0);
            }
            run(0, eframe::Renderer::Glow, eframe::wgpu::Backends::empty())
        }
        Err(e) => Err(e),
    }
}

impl NoteSysApp {
    /// Light / dark and the accent colour, from the settings (or Windows). Runs before anything is
    /// drawn, the splash included, so the splash already wears the user's theme.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        // Appearance (colours, density, corners, scale): re-apply when it changed, and load it on the first frame.
        {
            let key = egui::Id::new("appearance_applied");
            if ctx.data(|d| d.get_temp::<bool>(key)).is_none() {
                // NOTESYS_LOOK=<file.json> (recordings, tests) loads that look instead of the saved one, and never saves.
                let look = std::env::var_os("NOTESYS_LOOK").and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| appearance::Appearance::from_json(&t).ok());
                appearance::set(look.unwrap_or_else(|| appearance::load_from(&appearance::dir())));
                ctx.data_mut(|d| d.insert_temp(key, true));
            }
            let (now, any_down) = ctx.input(|i| (i.time, i.pointer.any_down()));
            let rev = appearance::revision();
            let rkey = egui::Id::new("appearance_rev");
            let vkey = egui::Id::new("appearance_visual_sig");
            let skey = egui::Id::new("appearance_pending_save_at");
            if ctx.data(|d| d.get_temp::<u64>(rkey)) != Some(rev) {
                ctx.data_mut(|d| d.insert_temp(rkey, rev));
                let look = appearance::get();
                // Hash/compare only chrome & theme fields with zero heap allocation so live edits stay fast.
                let visual_sig: u64 = {
                    use std::hash::{Hash, Hasher};
                    let mut h = rustc_hash::FxHasher::default();
                    (
                        look.toolbar,
                        look.tab_bar,
                        look.dark_flavour,
                        look.canvas_backdrop,
                        look.density,
                        look.corners,
                        look.icon_weight,
                        look.icon_shape,
                        look.material,
                        look.left_handed,
                        look.ui_scale.to_bits(),
                    )
                        .hash(&mut h);
                    (look.liquid_glass_enabled, look.liquid_glass_look).hash(&mut h);
                    h.finish()
                };
                let prev_sig = ctx.data(|d| d.get_temp::<u64>(vkey));
                let is_user_edit = prev_sig.is_some();
                if prev_sig != Some(visual_sig) {
                    ctx.data_mut(|d| d.insert_temp(vkey, visual_sig));
                    self.tools.ui_scale = look.ui_scale;
                    if (ctx.zoom_factor() - look.ui_scale).abs() > 0.001 {
                        ctx.set_zoom_factor(look.ui_scale);
                    }
                    ui::theme::apply_visuals(ctx);
                }
                ui::motion::set_reduced(ctx, self.tools.reduce_motion || look.motion != appearance::MotionLevel::Full);
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new("appearance_schedule_hour"), (look.schedule, look.dark_from_hour, look.dark_to_hour));
                    if is_user_edit {
                        d.insert_temp(skey, now + 0.35);
                    }
                });
            }
            if std::env::var_os("NOTESYS_LOOK").is_none()
                && let Some(due) = ctx.data(|d| d.get_temp::<f64>(skey))
            {
                if !any_down && now >= due {
                    ctx.data_mut(|d| d.remove::<f64>(skey));
                    let look = appearance::get();
                    let _ = appearance::save_to(&appearance::dir(), &look);
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(120));
                }
            }
        }
        thread_local! {
            static LAST_OS_POLL: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
        }
        let poll_os_due = LAST_OS_POLL.with(|cell| {
            let now = std::time::Instant::now();
            if cell.get().is_none_or(|prev| now.duration_since(prev) >= std::time::Duration::from_secs(5)) {
                cell.set(Some(now));
                true
            } else {
                false
            }
        });
        if poll_os_due {
            self.os_accent_cached = ui::theme::os_accent();
        }
        let sched = ctx
            .data(|d| d.get_temp::<(bool, u8, u8)>(egui::Id::new("appearance_schedule_hour")))
            .unwrap_or((false, 20, 7));
        let want_dark = match self.tools.theme_mode {
            _ if sched.0 => {
                use chrono::Timelike;
                let h = chrono::Local::now().hour() as u8;
                if sched.1 <= sched.2 { h >= sched.1 && h < sched.2 } else { h >= sched.1 || h < sched.2 }
            }
            1 => false,
            2 => true,
            _ => {
                if poll_os_due {
                    self.os_dark = ui::theme::os_prefers_dark();
                }
                self.os_dark
            }
        };
        let wanted = ui::theme::saturate(egui::Color32::from_rgb(self.tools.accent_color[0], self.tools.accent_color[1], self.tools.accent_color[2]), self.tools.vibrancy.clamp(0.4, 2.0));
        let accent_changed = ui::theme::accent_color() != wanted;
        ui::theme::set_vibrancy(self.tools.vibrancy);
        ui::theme::set_accent_rgb(self.tools.accent_color);
        if want_dark != ui::theme::is_dark() || self.theme_applied_for != want_dark || accent_changed {
            ui::theme::set_dark(want_dark);
            ui::theme::apply_visuals(ctx);
            self.theme_applied_for = want_dark;
        }
    }
}

impl eframe::App for NoteSysApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        struct FrameBudgetGuard<'a>(&'a egui::Context);
        impl Drop for FrameBudgetGuard<'_> {
            fn drop(&mut self) {
                perf::flush_repaint_budget(self.0);
            }
        }
        perf::begin_repaint_frame();
        let _budget_guard = FrameBudgetGuard(ctx);
        ui::knowledge_vault::confirm_close(ctx, &mut self.knowledge_vault);
        // The splash clock starts with the first frame, not with process start.
        if !self.shown_window {
            self.started = std::time::Instant::now();
        }
        demo::begin_frame(ctx, self);
        self.sync_theme(ctx);
        // While the splash card is still growing, only the card is drawn: the home screen would
        // show around it. The window stays hidden until this first frame is ready (no white flash).
        if ui::splash::hides_app(self.started.elapsed().as_secs_f32()) {
            ui::splash::show(ctx, self);
            if !self.shown_window {
                self.shown_window = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                if std::env::var_os("NOTESYS_TRACE_STARTUP").is_some() {
                    eprintln!("[startup] first visible splash frame emitted");
                }
            }
            return;
        }
        // Visibility watchdog: guarantee the window becomes visible even when splash is disabled.
        if !self.shown_window {
            self.shown_window = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            if std::env::var_os("NOTESYS_TRACE_STARTUP").is_some() {
                eprintln!("[startup] first usable interactive frame emitted");
            }
        }
        self.poll_instance_requests(ctx);
        // Zero-CPU/GPU minimized mode: while minimized and not recording audio, skip all UI
        // layout, canvas tessellation, and GPU draw calls; trim caches on minimize edge.
        thread_local! {
            static WAS_MINIMIZED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        let is_minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if self.shown_window && !self.audio.is_recording() && is_minimized {
            if !WAS_MINIMIZED.with(|c| c.replace(true)) {
                self.trim_memory_caches(ctx, true);
            }
            self.poll_saves();
            if self.saver.any_busy() {
                perf::request_repaint_after(ui::state::SAVE_QUIET);
            }
            return;
        }
        WAS_MINIMIZED.with(|c| c.set(false));
        #[cfg(windows)]
        self.finish_recognition();
        let typing_hot = ui::knowledge::track_typing(ctx);
        let inking_hot = self.active_capture.is_some() || self.pen.in_contact;
        let interactive_hot = typing_hot || inking_hot;
        // Defer connector work until typing or the active stroke settles.
        if !interactive_hot && let Some(doc) = self.active_doc_mut() {
            let conn_sig = {
                let mut h = doc.notebook.revision;
                for p in &doc.notebook.pages {
                    if !p.connector_links.is_empty() {
                        h = h.rotate_left(9) ^ (p.shapes.len() as u64) ^ p.shape_rev ^ (p.connector_links.len() as u64);
                    }
                }
                (doc.notebook.id, doc.notebook.pages.len(), h)
            };
            thread_local! {
                static LAST_CONN: std::cell::Cell<Option<(uuid::Uuid, usize, u64)>> = const { std::cell::Cell::new(None) };
            }
            let dirty_conn = LAST_CONN.with(|c| {
                if c.get() == Some(conn_sig) {
                    false
                } else {
                    c.set(Some(conn_sig));
                    true
                }
            });
            if dirty_conn {
                for i in 0..doc.notebook.pages.len() {
                    if crate::model::connectors::reroute_page(&mut doc.notebook.pages[i]) {
                        doc.notebook.pages[i].bump_shape();
                        doc.invalidate_quadtree(i);
                        doc.dirty = true;
                    }
                }
            }
        }
        if self.audio.is_recording() && self.audio.current_recording_ms() >= 1_200_000 { self.finish_recording(); }
        ui::chrome::handle_window_resize(ctx, interactive_hot);
        let had_user_input = ctx.input(|i| !i.events.is_empty() || i.pointer.any_down() || i.pointer.any_pressed()) || self.pen.in_contact;
        self.attachment_video.tick();
        if !inking_hot {
            self.tick_auto_lock(had_user_input);
            if !self.auto_lock.is_empty() {
                // Idle auto-lock timer needs periodic wake-ups only while active.
                perf::request_repaint_tier(perf::RepaintTier::Watchdog);
            }
        }
        if env_dev_mode().as_deref() == Some("icons") {
            ui::icons::show_gallery(ctx);
            return;
        }

        // ---- native pen pipeline: hover, coalesced samples, side buttons ----
        dev_pen_sim(self, ctx);
        if !self.pen_installed {
            self.pen_installed = true;
            engine::pen_native::install(frame, ctx);
        }
        {
            let now = ctx.input(|i| i.time);
            self.pen.response = engine::pen::PressureResponse {
                curve: self.tools.pressure_curve,
                bezier: self.tools.pressure_bezier,
                enabled: self.tools.pressure_enabled,
            };
            let packets = engine::pen_native::drain();
            let (points, events) = self.pen.ingest(&packets, now, ctx.pixels_per_point());
            self.pen_points = points;
            let fallback = ctx.screen_rect().center();
            for ev in events {
                self.apply_barrel_event(ev, fallback);
            }
            ui::pen_actions::track_tool(&mut self.tools, &self.momentary);
            if !self.pen_points.is_empty() || self.active_capture.is_some() {
                // Immediate next-frame scheduling while ink is actively flowing + 150 ms coast tail.
                perf::note_ink_activity(true);
            } else if self.pen.in_contact || self.pen.barrel.is_down(0) || self.pen.barrel.is_down(1) {
                perf::note_ink_activity(true);
            } else if self.pen.in_range {
                // Stationary hover moves arrive via WM_POINTERUPDATE; only wake occasionally for range timeout.
                perf::request_repaint_after(std::time::Duration::from_millis(180));
            }
        }

        // Skip font scanning, wide-glyph checks, and window chrome sync while ink is actively flowing
        // so stylus frames stay locked at sub-2ms CPU latency.
        if !interactive_hot {
        // Motion context: reduced-motion preference and touch/pen vs mouse (gates hover effects,
        // grows hit targets). Theme already synced at the top of `update`.
        perf::set_low_power(self.tools.low_power);
        engine::upscayl::set_auto_upscale_enabled(self.tools.auto_upscale_images);
        i18n::set_preference(self.tools.app_language.as_deref());
        ui::motion::set_reduced(
            ctx,
            self.tools.reduce_motion
                || self.tools.low_power
                || appearance::get().motion != appearance::MotionLevel::Full,
        );
        // The interface font, and any font a text box asked for: (re)build egui's font set.
        {
            let mut refresh = false;
            if ui::theme::ui_font().as_deref() != self.tools.ui_font.as_deref() {
                if let Some(f) = &self.tools.ui_font {
                    ui::theme::load_user_font(f);
                }
                ui::theme::set_ui_font(self.tools.ui_font.clone());
                refresh = true;
            }
            // The font scan runs in the background: keep trying until the chosen font is found.
            if let Some(f) = &self.tools.ui_font
                && !ui::theme::user_font_loaded(f) {
                    refresh |= ui::theme::load_user_font(f);
                }
            refresh |= ui::theme::take_pending_fonts();
            if refresh {
                ctx.set_fonts(ui::theme::base_font_definitions());
                self.font_book.reset();
                ctx.request_repaint();
            }
        }
        // Titles in scripts the Latin UI fonts lack (CJK, Arabic, Hebrew...): load fallbacks once.
        if !ui::theme::wide_glyphs_loaded()
            && (self.wide_glyphs_dirty || i18n::active().needs_wide_fonts() || (cfg!(debug_assertions) && self.lib_stress))
        {
            self.wide_glyphs_dirty = false;
            let needs = i18n::active().needs_wide_fonts()
                || self.library.notebooks.iter().any(|n| ui::theme::needs_wide_glyphs(&n.title))
                || self.library.folders.iter().any(|f| ui::theme::needs_wide_glyphs(&f.name))
                || cfg!(debug_assertions) && self.lib_stress;
            if needs {
                ui::theme::enable_wide_glyphs();
                ctx.set_fonts(ui::theme::base_font_definitions());
                self.font_book.reset();
            }
        }
        let dark = ui::theme::is_dark();
        if self.window_chrome_dark != Some(dark) {
            ui::chrome::apply_window_style(frame, dark);
            self.window_chrome_dark = Some(dark);
        }
        }
        // NB: read input first, write context data after - never take the data lock inside an
        // `input` closure (deadlock).
        let (saw_touch, saw_mouse) = ctx.input(|i| {
            (
                i.raw.events.iter().any(|e| matches!(e, egui::Event::Touch { .. })),
                i.raw.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_))),
            )
        });
        if saw_touch {
            ui::motion::set_touch(ctx, true);
        } else if saw_mouse {
            ui::motion::set_touch(ctx, false);
        }

        // Handle rich drag-and-drop use cases:
        // 1) Images (files or dragged browser bytes) dropped onto an open canvas page -> place at drop position & auto-select with rotate/scale/maximize/minimize handles.
        // 2) .txt / .md dropped onto an open canvas page -> insert editable TextBox at drop position.
        // 3) .pdf dropped onto an open canvas page with Shift held -> append PDF pages into active notebook (otherwise import as new PDF notebook).
        // 4) .brush / .brushset -> install custom brushes immediately.
        // 5) Folders with .obsidian (or dropped on Knowledge) -> mount live Obsidian Vault in unified Knowledge.
        // 6) .goodnotes / Office / archives / folders -> background converter or native importer.
        let has_drops = ctx.input(|i| !i.raw.dropped_files.is_empty());
        if has_drops {
            let (dropped_files, drop_pos, shift_held) = ctx.input(|i| {
                (
                    i.raw.dropped_files.clone(),
                    i.pointer.latest_pos(),
                    i.modifiers.shift,
                )
            });
            let on_canvas = self.screen == AppScreen::Workspace
                && self
                    .active_doc()
                    .is_some_and(|d| d.notebook.kind != crate::model::document::DocumentKind::TextDocument);
            let drop_mm = on_canvas.then(|| drop_pos.and_then(|p| self.screen_pos_to_page_mm(p))).flatten();

            let drop_name = if let [file] = dropped_files.as_slice() {
                file.path.as_ref().and_then(|path| path.file_name()).map_or_else(|| file.name.clone(), |name| name.to_string_lossy().into_owned())
            } else {
                format!("{} files", dropped_files.len())
            };
            let mut convert_paths = Vec::new();
            let mut other_paths = Vec::new();
            let mut canvas_img_count = 0usize;

            for f in dropped_files {
                // Support in-memory dragged bytes (e.g., images dragged straight from a web browser)
                if f.path.is_none()
                    && let Some(raw) = f.bytes.as_ref()
                    && on_canvas
                {
                    let ext = std::path::Path::new(&f.name)
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("png");
                    if self.insert_image_bytes_into_active_page(raw.to_vec(), ext, drop_mm, canvas_img_count) {
                        canvas_img_count += 1;
                    }
                    continue;
                }
                let Some(path) = f.path else { continue };
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();

                // Case A: Image dropped onto open canvas page -> embed directly at drop spot & select handles
                if on_canvas && matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "gif") {
                    if let Ok(bytes) = std::fs::read(&path)
                        && self.insert_image_bytes_into_active_page(bytes, &ext, drop_mm, canvas_img_count)
                    {
                        canvas_img_count += 1;
                        continue;
                    }
                }

                // Case B: Plain text / Markdown dropped onto open canvas page -> insert editable TextBox
                if on_canvas && matches!(ext.as_str(), "txt" | "md" | "markdown") {
                    if let Ok(meta) = std::fs::metadata(&path)
                        && meta.len() <= 256 * 1024
                        && let Ok(text) = std::fs::read_to_string(&path)
                        && self.insert_text_box_into_active_page(text, drop_mm)
                    {
                        self.notify(format!("Dropped '{}' as Text Box on page", path.file_name().unwrap_or_default().to_string_lossy()));
                        continue;
                    }
                }

                // Case C: PDF dropped onto open canvas while holding Shift -> append pages to current notebook
                if on_canvas && ext == "pdf" && shift_held {
                    self.import_pages_from_path(path, ui::state::InsertPosition::After);
                    continue;
                }

                // Case D: Brush files install immediately from any screen
                if matches!(ext.as_str(), "brush" | "brushset") {
                    self.import_brush_file(&path);
                    continue;
                }

                // Case E: Obsidian folder (or folder dropped while in Knowledge) -> mount directly in Knowledge Vault
                if path.is_dir()
                    && (path.join(".obsidian").is_dir()
                        || (self.screen == AppScreen::Library && self.library_section == ui::state::LibrarySection::Knowledge))
                {
                    other_paths.push(path);
                    continue;
                }

                if !path.join(".obsidian").is_dir() && ui::transfer::is_conversion_input(&path) {
                    convert_paths.push(path);
                } else {
                    other_paths.push(path);
                }
            }

            let single_pdf = !shift_held && convert_paths.is_empty()
                && other_paths.as_slice().first().is_some_and(|path| {
                    other_paths.len() == 1 && path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                });
            if single_pdf {
                self.start_pdf_drop(other_paths.remove(0), ctx);
            }
            let track_conversion = !convert_paths.is_empty() && self.migration_rx.is_none() && self.pdf_drop.is_none();
            if track_conversion {
                ui::motion_components::notify_file_drop_started(ctx, drop_name.clone());
            }
            if canvas_img_count > 0 {
                self.notify(format!(
                    "Dropped {} image(s) onto page — drag handles to scale, rotate, maximize, or minimize",
                    canvas_img_count
                ));
            }
            if !convert_paths.is_empty() {
                self.start_migration(convert_paths);
            }
            for path in other_paths {
                if path.is_dir() {
                    match self.knowledge_vault.mount_dropped_folder(path) {
                        Ok(()) => {
                            self.screen = AppScreen::Library;
                            self.library_section = ui::state::LibrarySection::Knowledge;
                            ui::knowledge::open_vault(ctx);
                        }
                        Err(error) => self.notify(error),
                    }
                } else {
                    self.import_file_from_path(path);
                }
            }
        }
        self.poll_migration(ctx);
        self.poll_pdf_drop(ctx);
        self.poll_notebook_open(ctx);

        if self.study.flight.tick(ctx) { self.notify("Focus flight complete. Welcome back!"); }
        if self.migration_rx.is_some() {
            perf::request_repaint_after(std::time::Duration::from_millis(200));
        }

        if !inking_hot {
            // Global keyboard shortcuts when not typing in a text field
            if !self.settings_open && !self.knowledge_open && !self.filee.open && !self.new_notebook_modal.open && !self.toolbar_customize_open
                && self.import_sheet.is_none() && self.export_sheet.is_none() && !self.page_setup_open
                && !self.add_page_open && !self.translate_open
                && !self.new_folder_dialog_open && self.rename_target.is_none() && self.move_target.is_none() {
                handle_shortcuts(ctx, self);
            }

            // Poll completed manual/close saves and prune inactive-tab caches (edits stay in RAM while open).
            self.poll_saves();
            self.autosave_tick(Instant::now());
            if self.saver.any_busy() {
                perf::request_repaint_after(ui::state::SAVE_QUIET);
            }
            ui::cloud_page::tick(self, ctx);
            self.poll_ocr();
            self.poll_translate();
            self.poll_stt();
            let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
            if !minimized {
                if self.stt.is_active() {
                    perf::request_repaint_after(std::time::Duration::from_millis(100));
                } else if self.ocr.is_busy()
                    || self.ocr_download_rx.is_some()
                    || self.translate.is_busy()
                    || self.notebook_opener.is_busy()
                {
                    perf::request_repaint_tier(perf::RepaintTier::ClockOrSpinner);
                }
            }
            if self.trash_checked.is_none_or(|t| t.elapsed().as_secs() > 3600) {
                self.purge_expired_trash();
            }
            if !self.watched_scanned && self.started.elapsed().as_secs() > 4 {
                self.watched_scanned = true;
                ui::cloud_page::scan_watched(self);
            }

            self.tick_backup(ctx);
            self.poll_exports();
        }

        thread_local! {
            static LAST_SCREEN: std::cell::Cell<Option<AppScreen>> = const { std::cell::Cell::new(None) };
            static FLIGHT_WAS_OPEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        let prev_screen = LAST_SCREEN.with(|c| c.replace(Some(self.screen)));
        if prev_screen == Some(AppScreen::Workspace) && self.screen == AppScreen::Library {
            self.trim_memory_caches(ctx, false);
        }
        let flight_open = self.study.flight.is_panel_open() || self.study.flight.is_active();
        let prev_flight = FLIGHT_WAS_OPEN.with(|c| c.replace(flight_open));
        if prev_flight && !flight_open {
            ui::flight::clear_atlas_cache_if_closed(ctx, false);
        }

        // Render active screen
        match self.screen {
            AppScreen::Library => show_library_screen(ctx, self),
            AppScreen::Workspace => {
                if self.open_docs.is_empty() {
                    self.screen = AppScreen::Library;
                    show_library_screen(ctx, self);
                } else {
                    show_document_tab_bar(ctx, self);
                    show_primary_toolbar(ctx, self);
                    show_workspace_sidebar(ctx, self);
                    show_workspace_right_drawer(ctx, self);
                    show_workspace_canvas(ctx, self);
                }
            }
        }

        ui::cutout::poll(self);
        self.filee.show(ctx);
        ui::links::Links::show(self, ctx);
        ui::knowledge::show_sheet(ctx, self);
        ui::blocks::show(ctx, self);
        ui::database::show_window(ctx, self);
        ui::notesy::show_corner_companion(ctx, self);
        self.study.flight.show_floating_hud(ctx);
        ui::command_palette::show(ctx, self);
        if !ctx.wants_keyboard_input() && ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::Slash)) {
            ui::help_faqs::open();
        }
        ui::help_faqs::show(ctx, self);
        if engine::global_hotkey::take_triggered() {
            ui::drafts_capture::open(ctx);
        }
        ui::drafts_capture::show(ctx, self);
        ui::notation_sheet::show(ctx, self);
        ui::time_machine::show(ctx, self);
        ui::advanced_modals::show(ctx, self);
        ui::radial::show(ctx, self);
        ui::settings::show_settings_sheet(ctx, self);
        ui::sheets::show_import_sheet(ctx, self);
        ui::sheets::show_export_sheet(ctx, self);
        ui::sheets::show_toolbar_customize(ctx, self);
        ui::sheets::show_page_setup(ctx, self);
        ui::toolbar_view::show_add_page_sheet(ctx, self);
        ui::translate::show_translate_sheet(ctx, self);
        ui::canvas::step2d::show_custom_templates_modal(ctx, self);

        if !self.shown_window {
            // The splash clock starts with the first frame, not with process start.
            self.started = std::time::Instant::now();
        }
        ui::onboarding::ensure_avatar(ctx, self);
        ui::onboarding::show(ctx, self);
        ui::onboarding::show_tour(ctx, self);

        // Render transient toast banner & v0.41 motion overlays (dust-delete + file-drop progress)
        show_toast_banner(ctx, self);
        ui::motion_components::paint_dust_delete_overlay(ctx);
        ui::kit_widgets::finish_travelling_tooltip(ctx);
        ui::motion_components::show_file_drop_overlay(ctx);
        ui::transfer::show_drop_overlay(ctx, self);
        ui::transfer::show_report(ctx, self);
        // The splash covers everything for the first moments (and keeps the window hidden until
        // the first frame is ready, so there is no white flash).
        ui::splash::show(ctx, self);
        demo::end_frame(ctx, self);
        if !self.shown_window {
            self.shown_window = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        }
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        // The splash floats over the desktop. The workspace uses an opaque theme colour.
        if ui::splash::active(self.started.elapsed().as_secs_f32()) {
            [0.0; 4]
        } else {
            visuals.panel_fill.to_opaque().to_normalized_gamma_f32()
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.prefs().save(storage);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.stt.cancel();
        self.audio.stop_playback();
        self.finish_recording();
        self.save_all_dirty_and_push_cloud(true);
        self.finish_background_saves(std::time::Duration::from_secs(5));
        self.persist_library();
    }
}

fn handle_shortcuts(ctx: &egui::Context, app: &mut NoteSysApp) {
    if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::F11)) {
        let fullscreen = ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
    }
    let wants_kb = ctx.wants_keyboard_input();

    ctx.input(|i| {
        if i.key_pressed(egui::Key::Escape) {
            if app.presentation_mode {
                app.presentation_mode = false;
            }
            if app.stt.is_active() {
                app.stt.cancel();
            }
            app.tools.show_pen_popover = false;
            app.tools.show_color_popover = false;
            app.translate_pick_mode = false;
        }
    });

    // Konami code easter egg (up up down down left right left right B A): rainbow ink.
    if !wants_kb {
        use egui::Key::*;
        const SEQ: [egui::Key; 10] = [ArrowUp, ArrowUp, ArrowDown, ArrowDown, ArrowLeft, ArrowRight, ArrowLeft, ArrowRight, B, A];
        let pressed: smallvec::SmallVec<[egui::Key; 4]> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, repeat: false, .. } => Some(*key),
                    _ => None,
                })
                .collect()
        });
        for k in pressed {
            if SEQ[app.tools.konami_progress] == k {
                app.tools.konami_progress += 1;
                if app.tools.konami_progress == SEQ.len() {
                    app.tools.konami_progress = 0;
                    app.tools.rainbow_ink = !app.tools.rainbow_ink;
                    let on = app.tools.rainbow_ink;
                    app.notify(if on { "Rainbow ink unlocked - every stroke gets a new hue" } else { "Rainbow ink off" });
                }
            } else {
                app.tools.konami_progress = usize::from(SEQ[0] == k);
            }
        }
    }

    if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::K)) {
        ui::command_palette::toggle(ctx);
        return;
    }

    if app.screen != AppScreen::Workspace {
        return;
    }

    let (ctrl, shift, key_z, key_y, key_s, key_m, key_f, key_g, key_d, key_v, key_left, key_right) = ctx.input(|i| {
        (
            i.modifiers.ctrl || i.modifiers.command,
            i.modifiers.shift,
            i.key_pressed(egui::Key::Z),
            i.key_pressed(egui::Key::Y),
            i.key_pressed(egui::Key::S),
            i.key_pressed(egui::Key::M),
            i.key_pressed(egui::Key::F),
            i.key_pressed(egui::Key::G),
            i.key_pressed(egui::Key::D),
            i.key_pressed(egui::Key::V),
            i.key_pressed(egui::Key::ArrowLeft),
            i.key_pressed(egui::Key::ArrowRight),
        )
    });

    if ctrl && ctx.input(|i| i.key_pressed(egui::Key::Comma)) {
        app.settings_open = !app.settings_open;
        return;
    }

    if ctrl && shift && ctx.input(|i| i.key_pressed(egui::Key::N)) {
        ui::drafts_capture::open(ctx);
        return;
    }

    if ctrl && ctx.input(|i| i.key_pressed(egui::Key::K)) {
        ui::command_palette::toggle(ctx);
        return;
    }

    if ctrl && shift && ctx.input(|i| i.key_pressed(egui::Key::T)) {
        app.open_translate(None);
        return;
    }

    if ctrl && shift && key_m {
        app.toggle_dictation();
        return;
    }

    if ctrl && key_s {
        app.save_open_doc_async(app.active_tab);
        app.notify("Saving…");
        return;
    }

    // Familiar tab shortcuts (Jakob's law: it works like every browser and editor): Ctrl+W closes the
    // tab, Ctrl+Tab / Ctrl+Shift+Tab move between tabs.
    let (key_w, key_tab) = ctx.input(|i| (i.key_pressed(egui::Key::W), i.key_pressed(egui::Key::Tab)));
    if ctrl && key_w && !app.open_docs.is_empty() {
        app.close_tab(app.active_tab);
        return;
    }
    if ctrl && key_tab && app.open_docs.len() > 1 {
        let n = app.open_docs.len();
        app.active_tab = if shift { (app.active_tab + n - 1) % n } else { (app.active_tab + 1) % n };
        return;
    }

    if ctrl && key_f {
        if let Some(doc) = app.active_doc_mut() {
            doc.doc_search_open = !doc.doc_search_open;
        }
        #[cfg(windows)]
        if app.active_doc().is_some_and(|doc| doc.doc_search_open
            && doc.notebook.pages.get(doc.active_page).is_some_and(|page|
                !page.strokes.is_empty() && page.recognized_ink.is_empty()))
        {
            app.recognize_page(ctx.clone());
        }
        return;
    }

    if ctrl && key_g {
        app.goto_dialog_open = !app.goto_dialog_open;
        return;
    }

    if ctrl && shift && key_d {
        app.dict_lookup_open = !app.dict_lookup_open;
        return;
    }

    if wants_kb {
        return;
    }

    if ctrl && key_z {
        if shift {
            perform_redo(app);
        } else {
            perform_undo(app);
        }
        return;
    }
    if ctrl && key_y {
        perform_redo(app);
        return;
    }
    if ctrl && key_v {
        let has_internal = !app.clipboard.tape.is_empty()
            || !app.clipboard.strokes.is_empty()
            || !app.clipboard.shapes.is_empty()
            || !app.clipboard.text_boxes.is_empty()
            || !app.clipboard.sticky_notes.is_empty()
            || !app.clipboard.images.is_empty();
        // Ctrl+Shift+V always pastes from OS system clipboard; Ctrl+V checks OS clipboard image first when no internal lasso selection exists (or if OS clipboard holds a fresh image).
        let pasted_os = if shift || !has_internal {
            app.paste_system_clipboard_into_active_page()
        } else {
            false
        };
        if !pasted_os && has_internal {
            let clip = app.clipboard.clone();
            if let Some(doc) = app.active_doc_mut()
                && doc.active_page < doc.notebook.pages.len()
            {
                let p = doc.active_page;
                doc.push_undo_snapshot(p);
                doc.lasso = paste_clipboard(&clip, p, &mut doc.notebook.pages[p], 6.0, &mut doc.assets);
                doc.invalidate_quadtree(p);
            }
            app.tools.active_tool = ActiveTool::Lasso;
        }
        return;
    }

    // Single-key tool shortcuts
    let (kp, ke, kh, kl, kt, ks) = ctx.input(|i| {
        (
            i.key_pressed(egui::Key::P),
            i.key_pressed(egui::Key::E),
            i.key_pressed(egui::Key::H),
            i.key_pressed(egui::Key::L),
            i.key_pressed(egui::Key::T),
            i.key_pressed(egui::Key::S),
        )
    });

    if kp {
        app.tools.active_tool = ActiveTool::Pen;
        app.tools.previous_pen_tool = ActiveTool::Pen;
    } else if ke {
        app.tools.active_tool = ActiveTool::Eraser;
    } else if kh {
        app.tools.active_tool = ActiveTool::Highlighter;
        app.tools.previous_pen_tool = ActiveTool::Highlighter;
    } else if kl {
        app.tools.active_tool = ActiveTool::Lasso;
    } else if kt {
        app.tools.active_tool = ActiveTool::TextBox;
    } else if ks {
        app.tools.active_tool = ActiveTool::Shapes;
    }

    if key_left && let Some(doc) = app.active_doc_mut() {
        doc.go_to_page(doc.active_page.saturating_sub(1));
    }
    if key_right && let Some(doc) = app.active_doc_mut() {
        doc.go_to_page(doc.active_page + 1);
    }
}

/// Native Sileo-inspired toast host (bottom-right, max 4 visible, spring body expansion,
/// hover/focus timer pause, zero-allocation rendering, and Undo/Retry action dispatch).
fn show_toast_banner(ctx: &egui::Context, app: &mut NoteSysApp) {
    use ui::sileo_toast::{Colors, Event, Kind, Notice, Push};
    use ui::state::{ToastAction, ToastKind};

    app.sync_toast_stack();
    let now = ctx.input(|i| i.time);

    // Push any newly ingested toast entries into the Sileo ToastHost.
    for entry in app.toast_stack.iter().rev() {
        if entry.id <= app.sileo_ingested_seq {
            continue;
        }
        let kind = match entry.kind {
            ToastKind::Success | ToastKind::Milestone => Kind::Success,
            ToastKind::Warning => Kind::Warning,
            ToastKind::Error => Kind::Error,
            ToastKind::Info => Kind::Info,
        };
        let notice = Notice {
            id: entry.id,
            kind,
            title: entry.message.clone(),
            body: None,
            action: entry.undo_available.then(|| ("Undo".to_owned(), ToastAction::Undo)),
        };
        match app.sileo_toasts.push(notice, now) {
            Push::Added | Push::Duplicate(_) => {
                app.sileo_ingested_seq = app.sileo_ingested_seq.max(entry.id);
            }
            Push::Full(_) => {
                // Keep in toast_stack until space frees up or user dismisses.
                break;
            }
        }
    }

    if app.sileo_toasts.is_empty() {
        app.toast_stack.clear();
        app.toast = None;
        app.last_ingested_toast = None;
        app.toast_undo = false;
        return;
    }

    let safe = ctx.screen_rect().shrink2(Vec2::new(12.0, 36.0));
    let colors = Colors::from_theme();
    let reduced = ui::motion::reduced(ctx);
    if let Some(Event::Action { value: ToastAction::Undo, .. }) =
        app.sileo_toasts.show(ctx, egui::Id::new("sileo_toast_host"), safe, &colors, reduced)
    {
        ui::motion_components::reverse_dust_delete(ctx);
        perform_undo(app);
        app.toast_stack.clear();
        app.toast = None;
        app.last_ingested_toast = None;
        app.toast_undo = false;
    }
}

#[cfg_attr(not(test), allow(dead_code))]
mod bench;

#[cfg(test)]
mod integration_tests {
    use crate::engine::gestures::{is_closed_loop, recognize_shape};
    use crate::engine::lasso::{
        copy_selection, paste_clipboard, select_in_polygon, selection_to_element,
        translate_selection,
    };
    use crate::engine::pdf_io::{export_notebook_to_pdf, import_pdf_file};
    use crate::engine::spatial::StrokeQuadtree;
    use crate::model::archive::{NotebookAssets, load_notes_archive, save_notes_archive};
    use crate::model::document::{CoverStyle, Notebook, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{Aabb, PenTool, RgbaColor, ShapeKind, Stroke as InkStroke, StrokeSample, TextBox};
    use crate::model::library::Flashcard;
    use uuid::Uuid;

    #[test]
    fn notes_zip_archive_round_trip_and_structure() {
        let mut nb = Notebook::new(
            "Archive Test",
            None,
            CoverStyle::Navy,
            PaperSize::A4,
            PaperTemplate::Cornell,
            PaperTheme::Cream,
        );
        nb.pages[0].strokes.push(InkStroke::new(
            PenTool::FountainPen,
            RgbaColor::rgb(20, 40, 120),
            0.65,
            vec![
                StrokeSample { x: 20.0, y: 30.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 60.0, y: 45.0, pressure: 0.8, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 40 },
            ],
        ));
        let mut assets = NotebookAssets::default();
        assets.files.insert("sample.bin".into(), vec![1, 2, 3, 4]);

        let tmp = std::env::temp_dir().join(format!("notesys_test_{}.notes", Uuid::new_v4()));
        let size = save_notes_archive(&tmp, &nb, &assets).expect("save archive");
        assert!(size > 100);

        // Inspect ZIP entries directly for exact spec compliance
        let file = std::fs::File::open(&tmp).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        assert!(zip.by_name("manifest.json").is_ok());
        let page_entry = format!("pages/{}.json", nb.pages[0].id);
        let thumb_entry = format!("thumbnails/{}.png", nb.pages[0].id);
        assert!(zip.by_name(&page_entry).is_ok());
        assert!(zip.by_name(&thumb_entry).is_ok());
        assert!(zip.by_name("assets/sample.bin").is_ok());
        drop(zip);

        let (loaded, loaded_assets) = load_notes_archive(&tmp).expect("load archive");
        assert_eq!(loaded.title, "Archive Test");
        assert_eq!(loaded.pages.len(), 1);
        assert_eq!(loaded.pages[0].strokes.len(), 1);
        assert_eq!(loaded_assets.files.get("sample.bin"), Some(&vec![1, 2, 3, 4]));
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn vector_pdf_export_and_reimport_round_trip() {
        let mut nb = Notebook::new(
            "Vector PDF Test",
            None,
            CoverStyle::Kraft,
            PaperSize::UsLetter,
            PaperTemplate::RuledNarrow,
            PaperTheme::White,
        );
        nb.pages[0].strokes.push(InkStroke::new(
            PenTool::Highlighter,
            RgbaColor::new(255, 232, 72, 92),
            5.0,
            vec![
                StrokeSample { x: 20.0, y: 40.0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 100.0, y: 40.0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 50 },
            ],
        ));
        nb.pages[0].strokes.push(InkStroke::new(
            PenTool::FountainPen,
            RgbaColor::rgb(15, 25, 45),
            0.55,
            vec![
                StrokeSample { x: 20.0, y: 40.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 40.0, y: 50.0, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 20 },
                StrokeSample { x: 70.0, y: 38.0, pressure: 0.8, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 40 },
                StrokeSample { x: 95.0, y: 46.0, pressure: 0.4, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 60 },
            ],
        ));
        nb.pages[0].text_boxes.push(TextBox {
            id: Uuid::new_v4(),
            x: 25.0,
            y: 80.0,
            width: 120.0,
            height: 20.0,
            text: "NoteSys Vector Curve Export".into(),
            font_size_pt: 12.0,
            color: RgbaColor::rgb(20, 20, 20),
            bold: true,
            ..Default::default()
        });

        let pdf_path = std::env::temp_dir().join(format!("notesys_vec_{}.pdf", Uuid::new_v4()));
        export_notebook_to_pdf(&pdf_path, &nb, &NotebookAssets::default(), &[0]).expect("export vector pdf");

        let (reimported, assets) = import_pdf_file(&pdf_path, None, "Personal".into()).expect("import pdf");
        assert_eq!(reimported.pages.len(), 1);
        assert!((reimported.pages[0].width_mm - 215.9).abs() < 1.0);
        assert!(assets.files.contains_key("source.pdf"));
        let _ = std::fs::remove_file(&pdf_path);
    }

    #[test]
    fn quadtree_handles_12000_strokes_with_fast_culling() {
        let mut strokes = Vec::with_capacity(12_000);
        for i in 0..12_000 {
            let x = (i % 120) as f32 * 1.7 + 2.0;
            let y = (i / 120) as f32 * 2.8 + 2.0;
            strokes.push(InkStroke::new(
                PenTool::BallpointPen,
                RgbaColor::rgb(0, 0, 0),
                0.4,
                vec![
                    StrokeSample { x, y, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                    StrokeSample { x: x + 0.8, y: y + 0.6, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
                ],
            ));
        }
        let tree = StrokeQuadtree::build(210.0, 297.0, &strokes);
        let small_query = Aabb::from_rect(50.0, 50.0, 10.0, 10.0);
        let mut hits = Vec::new();
        tree.query(&small_query, &mut hits);
        assert!(!hits.is_empty());
        assert!(hits.len() < 250, "Quadtree must cull off-screen strokes; got {}", hits.len());
    }

    #[test]
    fn gesture_recognizers_line_circle_scribble_and_lasso() {
        // Straight line
        let line: Vec<StrokeSample> = (0..15)
            .map(|i| StrokeSample {
                x: 10.0 + i as f32 * 4.0,
                y: 20.0 + (i as f32 * 0.1).sin() * 0.4,
                pressure: 0.5,
                tilt_x: 0.0,
                tilt_y: 0.0,
                timestamp_ms: i * 10,
            })
            .collect();
        let snapped_line = recognize_shape(&line, RgbaColor::rgb(0, 0, 0), 0.5).expect("line");
        assert_eq!(snapped_line.kind, ShapeKind::Line);

        // Circle
        let circle: Vec<StrokeSample> = (0..=36)
            .map(|i| {
                let ang = (i as f32 / 36.0) * std::f32::consts::TAU;
                StrokeSample {
                    x: 80.0 + ang.cos() * 22.0,
                    y: 80.0 + ang.sin() * 22.0,
                    pressure: 0.5,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    timestamp_ms: i * 10,
                }
            })
            .collect();
        assert!(is_closed_loop(&circle));
        let snapped_circle = recognize_shape(&circle, RgbaColor::rgb(0, 0, 0), 0.5).expect("circle");
        assert_eq!(snapped_circle.kind, ShapeKind::Circle);
    }

    #[test]
    fn lasso_select_translate_copy_paste_and_element() {
        let mut nb = Notebook::quick_scratchpad(None);
        let page = &mut nb.pages[0];
        page.strokes.push(InkStroke::new(
            PenTool::FountainPen,
            RgbaColor::rgb(0, 0, 0),
            0.5,
            vec![
                StrokeSample { x: 50.0, y: 50.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 60.0, y: 60.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
            ],
        ));
        let poly = vec![(40.0, 40.0), (75.0, 40.0), (75.0, 75.0), (40.0, 75.0)];
        let mut sel = select_in_polygon(0, page, &poly,&crate::engine::spatial::StrokeQuadtree::build(page.width_mm,page.height_mm,&page.strokes));
        assert_eq!(sel.stroke_ids.len(), 1);
        translate_selection(&mut sel, page, 10.0, 5.0);
        assert!((page.strokes[0].samples[0].x - 60.0).abs() < 0.01);

        let clip = copy_selection(&sel, page,&NotebookAssets::default());
        let pasted = paste_clipboard(&clip, 0, page, 5.0,&mut NotebookAssets::default());
        assert_eq!(pasted.stroke_ids.len(), 1);
        assert_eq!(page.strokes.len(), 2);

        let elem = selection_to_element(&sel, page, "Test Sticker".into(), "Custom".into(), &NotebookAssets::default()).unwrap();
        assert_eq!(elem.strokes.len(), 1);
    }

    #[test]
    fn flashcard_sm2_scheduling_advances_intervals() {
        let mut card = Flashcard::new("Q", "A");
        card.grade(2); // Good -> 1 day
        assert!((card.interval_days - 1.0).abs() < 0.01);
        card.grade(2); // Good -> 6 days
        assert!((card.interval_days - 6.0).abs() < 0.01);
        card.grade(0); // Again -> reset
        assert_eq!(card.repetitions, 0);
    }

    #[test]
    fn sync_theme_never_deadlocks_on_first_frame() {
        let _lock = crate::appearance::TEST_LOCK.lock().unwrap();
        let prev = crate::appearance::get();
        let ctx = egui::Context::default();
        let mut app = super::NoteSysApp::with_context(&ctx, None);
        let _ = ctx.run(egui::RawInput { time: Some(0.1), ..Default::default() }, |ctx| {
            app.sync_theme(ctx);
        });
        crate::appearance::update(|a| a.splash.title = "Check".into());
        let _ = ctx.run(egui::RawInput { time: Some(0.2), ..Default::default() }, |ctx| {
            app.sync_theme(ctx);
        });
        crate::appearance::set(prev);
    }
}
