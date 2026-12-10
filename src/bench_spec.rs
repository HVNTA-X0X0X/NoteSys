//! Headless workloads for the v0.41 release gates. The measurements describe CPU-side egui
//! work. Device input, GPU submission, scan-out and the native event loop require Windows.
use super::*;
use crate::model::document::{BlockKind, DatabaseRow, DatabaseSchema, PageBlock, PropValue};
use crate::model::ink::TextBox;
use crate::ui::{blocks, knowledge, motion_components as motion, state::RightDrawer};
use std::fmt::Write;
use std::path::Path;

const DT: Duration = Duration::from_micros(8_333);

fn input(time: f64, events: Vec<Event>) -> egui::RawInput {
    egui::RawInput {
        time: Some(time),
        events,
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
        ..Default::default()
    }
}

fn frame(
    ctx: &egui::Context,
    time: f64,
    events: Vec<Event>,
    draw: impl FnMut(&egui::Context),
) -> (Duration, Duration) {
    let start = Instant::now();
    let out = ctx.run(input(time, events), draw);
    let repaint = out.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |view| view.repaint_delay);
    std::hint::black_box(ctx.tessellate(out.shapes, out.pixels_per_point));
    (start.elapsed(), repaint)
}

#[cfg(target_os = "linux")]
fn process_cpu() -> Option<f64> {
    static HZ: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    let hz = (*HZ.get_or_init(|| {
        let output = std::process::Command::new("getconf").arg("CLK_TCK").output().ok()?;
        String::from_utf8(output.stdout).ok()?.trim().parse().ok()
    }))?;
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
    let mut cpu = fields.skip(11);
    Some((cpu.next()?.parse::<f64>().ok()? + cpu.next()?.parse::<f64>().ok()?) / hz)
}

#[cfg(windows)]
fn process_cpu() -> Option<f64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = || FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut a, mut b, mut kernel, mut user) = (zero(), zero(), zero(), zero());
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    (ok != 0).then(|| (ticks(kernel) + ticks(user)) as f64 * 1e-7)
}

#[cfg(not(any(windows, target_os = "linux")))]
fn process_cpu() -> Option<f64> { None }

fn cpu_percent(before: Option<f64>, wall: Instant) -> String {
    match before.zip(process_cpu()) {
        Some((start, end)) => format!("{:.2}% process CPU normalized across {} logical CPUs", (end - start) * 100.0 / (wall.elapsed().as_secs_f64() * crate::perf::logical_cores() as f64), crate::perf::logical_cores()),
        None => "process CPU unavailable".into(),
    }
}

fn rss_mb() -> Option<f64> {
    #[cfg(target_os = "linux")]
    {
        return std::fs::read_to_string("/proc/self/status")
            .ok()?
            .lines()
            .find_map(|line| line.strip_prefix("VmRSS:"))?
            .split_ascii_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .map(|kib| kib / 1024.0);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        type K32GetProcessMemoryInfoFn =
            unsafe extern "system" fn(HANDLE, *mut ProcessMemoryCounters, u32) -> i32;
        const KERNEL32: &[u16] = &[
            b'k' as u16, b'e' as u16, b'r' as u16, b'n' as u16, b'e' as u16, b'l' as u16,
            b'3' as u16, b'2' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
        ];
        let hmod = GetModuleHandleW(KERNEL32.as_ptr());
        if !hmod.is_null()
            && let Some(sym) = GetProcAddress(hmod, c"K32GetProcessMemoryInfo".as_ptr().cast())
        {
            let f: K32GetProcessMemoryInfoFn = std::mem::transmute(sym);
            let mut pmc: ProcessMemoryCounters = std::mem::zeroed();
            pmc.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
            if f(GetCurrentProcess(), &mut pmc, pmc.cb) != 0 {
                return Some(pmc.working_set_size as f64 / (1024.0 * 1024.0));
            }
        }
        None
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

fn bench_idle_burn() -> String {
    let mut rig = Rig::new(build(1, 0, 0, (0, 0)));
    for _ in 1..10 {
        let w = build(1, 0, 0, (0, 0));
        rig.app.open_docs.push(OpenDocument::new(w.notebook, w.assets));
    }
    rig.app.right_drawer = RightDrawer::Knowledge;
    let draw = |app: &mut NoteSysApp, ctx: &egui::Context| {
        crate::ui::toolbar_view::show_document_tab_bar(ctx, app);
        crate::ui::toolbar_view::show_primary_toolbar(ctx, app);
        crate::ui::toolbar_view::show_workspace_right_drawer(ctx, app);
        crate::ui::canvas::show_workspace_canvas(ctx, app);
        app.study.flight.show_floating_hud(ctx);
    };
    let _ = frame(&rig.ctx, 0.2, vec![], |ctx| draw(&mut rig.app, ctx));
    let (_, mut delay) = frame(&rig.ctx, 1.0, vec![], |ctx| draw(&mut rig.app, ctx));
    let cpu = process_cpu();
    let wall = Instant::now();
    let window = Duration::from_secs(30);
    let mut frames = 0;
    while wall.elapsed() < window {
        let rest = window.saturating_sub(wall.elapsed());
        if delay >= rest {
            std::thread::sleep(rest);
            break;
        }
        std::thread::sleep(delay.max(DT).min(rest));
        let (_, next) = frame(&rig.ctx, 1.0 + wall.elapsed().as_secs_f64(), vec![], |ctx| draw(&mut rig.app, ctx));
        delay = next;
        frames += 1;
    }
    format!("{frames} scheduled CPU-side frames in 30 seconds, {}", cpu_percent(cpu, wall))
}

fn bench_heavy_ink_canvas() -> String {
    let mut w = build(1, 10_000, 0, (0, 0));
    let page = &mut w.notebook.pages[0];
    page.text_boxes.extend((0..50).map(|i| TextBox {
        id: Uuid::new_v4(),
        x: 12.0 + (i % 4) as f32 * 48.0,
        y: 12.0 + (i / 4) as f32 * 19.0,
        width: 43.0,
        height: 18.0,
        text: format!("Box {i}: canonical text wraps on several lines."),
        ..Default::default()
    }));
    let points: usize = page.strokes.iter().map(|stroke| stroke.samples.len()).sum();
    let mut rig = Rig::new(w);
    let wall = Instant::now();
    let cpu = process_cpu();
    let mut timings = Vec::with_capacity(1200);
    let at = Pos2::new(600.0, 500.0);
    while wall.elapsed() < Duration::from_secs(10) {
        let t = wall.elapsed().as_secs_f32() * 2.4;
        let doc = rig.doc();
        doc.zoom = 1.75 - 1.25 * t.cos();
        doc.pan_x = t.sin() * 100.0;
        doc.pan_y = (t * 1.4).sin() * 100.0;
        timings.push(rig.frame(vec![Event::PointerMoved(at)]).total());
    }
    let results = Dist::from(timings);
    format!("10,000 strokes ({points} samples), 50 text boxes, 0.5–3× zoom and pan. {}. {}. Native GPU/scan-out and edit-mode reflow pending.",
        results.line("CPU UI + tessellation"), cpu_percent(cpu, wall))
}

fn pdf_fixture(path: &Path, count: usize) -> Result<(), Box<dyn std::error::Error>> {
    use lopdf::{Document, Object, Stream, dictionary};
    let mut pdf = Document::with_version("1.5");
    let pages = pdf.new_object_id();
    let font = pdf.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
    let resources = pdf.add_object(dictionary! { "Font" => dictionary! { "F1" => font } });
    let kids: Vec<Object> = (0..count).map(|i| {
        let text = (0..24).map(|row| format!("BT /F1 12 Tf 40 {} Td (Fixture page {} line {}) Tj ET\n", 740 - row * 24, i + 1, row + 1)).collect::<String>();
        let stream = pdf.add_object(Stream::new(dictionary! {}, text.into_bytes()));
        pdf.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "Contents" => stream }).into()
    }).collect();
    pdf.objects.insert(pages, dictionary! {
        "Type" => "Pages", "Count" => count as i64, "Kids" => kids, "Resources" => resources,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()]
    }.into());
    let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    pdf.trailer.set("Root", catalog);
    pdf.save(path)?;
    Ok(())
}

fn bench_pdf_indexing_concurrent() -> Result<String, Box<dyn std::error::Error>> {
    let file = test_data_dir().join("300-page-fixture.pdf");
    pdf_fixture(&file, 300)?;
    let mut rig = Rig::new(build(1, 700, 0, (0, 0)));
    rig.app.right_drawer = RightDrawer::Knowledge;
    let first = page_point(&mut rig, 36.0, 36.0);
    let cpu = process_cpu();
    let wall = Instant::now();
    rig.app.start_pdf_drop(file, &rig.ctx);
    let mut times = Vec::new();
    while rig.app.pdf_drop.is_some() && wall.elapsed() < Duration::from_secs(60) {
        let i = times.len() % 24;
        let point = first + Vec2::new((i as f32) * 1.4, (i as f32).sin());
        let events = match i {
            0 => pointer_down(point),
            23 => pointer_up(point),
            _ => vec![Event::PointerMoved(point), Event::Text("testing".into())],
        };
        let measured = rig.frame(events);
        times.push(measured.input);
        rig.app.poll_pdf_drop(&rig.ctx);
    }
    let pages = rig.app.open_docs.last().map_or(0, |doc| doc.notebook.pages.len());
    let note = format!("Opened {pages}/300 pages in {:.2}s. {}. {}. Synthetic pointer input handler only. Native stylus latency and confirmed simultaneous Knowledge text editing pending.",
        wall.elapsed().as_secs_f64(), Dist::from(times).line("Input handler"), cpu_percent(cpu, wall));
    Ok(note)
}

fn bench_knowledge_5k_blocks() -> String {
    let mut w = build(1, 0, 0, (0, 0));
    let kinds = [BlockKind::Heading, BlockKind::Paragraph, BlockKind::Code, BlockKind::Task, BlockKind::Quote, BlockKind::Bullet];
    let page = &mut w.notebook.pages[0];
    for i in 0..5000 {
        let mut block = PageBlock::new(kinds[i % kinds.len()]);
        block.text = format!("Block {i}: Molecular biology study note");
        page.blocks.push(block);
    }
    for i in 0..3 {
        let mut db = DatabaseSchema::sample(format!("Inline table {}", i + 1));
        let prop = db.properties[0].id;
        db.rows = (0..1000).map(|row| DatabaseRow::new([
            (prop, PropValue { text: format!("Study item {row}"), ..Default::default() })
        ].into())).collect();
        let mut linked = PageBlock::new(BlockKind::InlineDatabase);
        linked.database_id = Some(db.id);
        page.blocks.insert(i * 12, linked);
        w.notebook.databases.push(db);
    }
    let mut rig = Rig::new(w);
    let mut samples = Vec::with_capacity(240);
    for i in 0..240 {
        let at = egui::pos2(400.0, 264.0);
        let delta = if i % 90 < 45 { -220.0 } else { 220.0 };
        let mut events = wheel(egui::vec2(0.0, delta), false, at);
        if i == 60 {
            events.push(Event::Text("/".into()));
        }
        let (elapsed, _) = frame(&rig.ctx, 1.0 + i as f64 / 120.0, events, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| blocks::show_embedded(ui, &mut rig.app));
        });
        samples.push(elapsed);
    }
    format!("5,000 mixed blocks + three 1,000-row inline databases. {}. Full slash/filter interaction and heap allocation limit pending.", Dist::from(samples).line("CPU UI + tessellation"))
}

fn bench_knowledge_graph_2k() -> String {
    let mut rig = Rig::new(build(1, 0, 0, (0, 0)));
    for i in 0..2000 {
        let mut note = Notebook::new(format!("Graph {i}"), None, CoverStyle::NoCover, PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        note.flow_text = [1, 33, 125, 311].into_iter().map(|step| format!("[[Graph {}]] ", (i + step) % 2000)).collect();
        rig.app.knowledge_index.sync_notebook(&note);
    }
    let mut samples = Vec::with_capacity(240);
    let mut settled = None;
    for i in 0..240 {
        let now = 1.0 + i as f64 / 60.0;
        let (elapsed, repaint) = frame(&rig.ctx, now, vec![], |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| knowledge::show_live_graph_panel(ui, &mut rig.app, false));
        });
        if repaint == Duration::MAX && settled.is_none() {
            settled = Some(i as f32 / 60.0);
        }
        samples.push(elapsed);
    }
    let node_count = rig.app.knowledge_index.all_nodes().count();
    let edge_count: usize = rig.app.knowledge_index.all_nodes().map(|(id, _, _)| rig.app.knowledge_index.outgoing(id).len()).sum();
    format!("{node_count} indexed notes and {edge_count} edges. {}. First unscheduled frame: {settled:?} s simulated. Drag/slider automation and native CPU after freeze pending.",
        Dist::from(samples).line("CPU UI + tessellation"))
}

fn bench_motion_components_burst() -> String {
    let ctx = egui::Context::default();
    crate::ui::theme::apply_theme(&ctx);
    let mut selected = 0;
    let mut kokonut_tab = 0;
    let mut flip_spread = 0;
    let mut flap = motion::FlapTracker::default();
    let mut samples = Vec::with_capacity(145);
    let mut settled = None;
    let wall = Instant::now();
    let cpu = process_cpu();
    for i in 0..145 {
        let start = Instant::now();
        let now = i as f64 / 120.0;
        if i < 56 && i % 7 == 0 {
            selected = (selected + 1) % 3;
            kokonut_tab = (kokonut_tab + 1) % 3;
        }
        let (ms, repaint) = frame(&ctx, now, vec![], |ctx| {
            crate::perf::begin_repaint_frame();
            if i == 28 {
                motion::trigger_dust_delete(ctx, Rect::from_min_size(egui::pos2(350.0, 150.0), egui::vec2(220.0, 68.0)), egui::Color32::WHITE);
            }
            egui::CentralPanel::default().show(ctx, |ui| {
                motion::tab_pill(ui, "bench-spec-motion", &["Markup", "Text", "Knowledge"], &mut selected);
                crate::ui::kokonut::smooth_tab(ui, egui::Id::new("bench-kokonut-tab"), &mut kokonut_tab, &["Table", "Board", "Calendar"]);
                crate::ui::kokonut::dynamic_text(
                    ui,
                    egui::Id::new("bench-kokonut-dyn"),
                    if i < 40 { "128 words" } else { "256 words" },
                    notesys_design_system::kokonut::DynamicTextMode::Morph,
                    12.5,
                    egui::Color32::WHITE,
                );
                if i < 61 {
                    crate::ui::kokonut::ai_text_loading(ui, egui::Id::new("bench-kokonut-ai"), &["Indexing...", "Analyzing..."], false);
                }
                crate::ui::kokonut::page_flip_book(ui, egui::Id::new("bench-kokonut-flip"), &["Cover", "Page 1", "Page 2"], &mut flip_spread);
                let bg = ui.painter().add(egui::Shape::Noop);
                let hi = ui.painter().add(egui::Shape::Noop);
                let (dock, _) = ui.allocate_exact_size(egui::vec2(185.0, 34.0), egui::Sense::hover());
                let hovered = (i < 55).then(|| {
                    let rect = Rect::from_min_size(dock.min + egui::vec2((i / 4 % 4) as f32 * 43.0, 0.0), egui::vec2(42.0, 34.0));
                    motion::DockHover { rect, label: if i / 4 % 2 == 0 { "Pen" } else { "Text" }, shortcut: if i / 4 % 2 == 0 { "P" } else { "T" } }
                });
                motion::paint_morph_dock(ui, dock, bg, hi, hovered);
                flap.paint_flap(ctx, ui.painter(), "gate", if i > 24 { "D09" } else { "B01" }, egui::pos2(200.0, 208.0), &egui::FontId::monospace(14.0), egui::Color32::WHITE);
            });
            motion::paint_dust_delete_overlay(ctx);
            motion::show_lecture_voice_bar(ctx, i < 61, (now * 1000.0) as u64, 0.25, None);
            crate::perf::flush_repaint_budget(ctx);
        });
        samples.push(ms);
        if i > 61 && repaint == Duration::MAX && settled.is_none() {
            settled = Some((i - 61) as f64 * 1000.0 / 120.0);
        }
        std::thread::sleep(DT.saturating_sub(start.elapsed()));
    }
    format!("Kokonut smooth_tab, dynamic_text, ai_text_loading, page_flip, morph dock, split-flap, 1,000-grain curl-noise dissolve & ai-voice waveform. {}. {}. First idle schedule after waveform stops: {settled:?} ms.", Dist::from(samples).line("CPU UI + tessellation"), cpu_percent(cpu, wall))
}

fn bench_memory_soak_30m(seconds: u64) -> Result<String, Box<dyn std::error::Error>> {
    let mut rig = Rig::new(build(1, 0, 0, (0, 0)));
    let pdf = test_data_dir().join("soak-fixture.pdf");
    pdf_fixture(&pdf, 12)?;
    let low = rss_mb();
    let mut peak = low;
    let wall = Instant::now();
    let total = Duration::from_secs(seconds);
    let interval = total / 50;
    for i in 0..50u32 {
        let w = build(2, 30, 0, (0, 0));
        let path = test_data_dir().join("soak.notesysnote");
        crate::model::archive::save_notes_archive(&path, &w.notebook, &w.assets)?;
        let (note, assets) = crate::model::archive::load_notes_archive(&path)?;
        rig.app.open_docs.push(OpenDocument::new(note, assets));
        rig.app.active_tab = rig.app.open_docs.len() - 1;
        rig.frame(vec![]);
        rig.app.close_tab(1);
        if i < 20 {
            rig.app.study.flight.select_airport(i as usize + 1, false);
            let (note, assets) = crate::engine::pdf_io::import_pdf_file(&pdf, None, rig.app.library.active_workspace.clone())?;
            let id = note.id;
            rig.app.create_and_open_notebook(note, assets);
            rig.frame(vec![]);
            rig.app.close_tab(rig.app.active_tab);
            let file = crate::model::archive::notebook_archive_path(id);
            if file.exists() {
                std::fs::remove_file(file)?;
            }
            rig.app.library.notebooks.retain(|meta| meta.id != id);
        }
        peak = peak.into_iter().chain(rss_mb()).max_by(f64::total_cmp);
        std::thread::sleep((interval * (i + 1)).saturating_sub(wall.elapsed()));
    }
    rig.app.trim_memory_caches(&rig.ctx, true);
    rig.frame(vec![]);
    let end = rss_mb();
    let delta = low.zip(end).map(|(low, end)| end - low);
    Ok(format!("{} seconds, 50 archive open/close cycles, 20 route changes and 20 PDF imports/removals. RSS (MiB) baseline {low:?}, sampled peak {peak:?}, final {end:?}, delta {delta:?}.", wall.elapsed().as_secs()))
}

pub fn run(args: &[String]) -> i32 {
    let target = args.windows(2).find(|pair| pair[0] == "--report").map(|pair| Path::new(&pair[1]));
    let duration = args.windows(2).find(|pair| pair[0] == "--soak-seconds")
        .and_then(|pair| pair[1].parse::<u64>().ok()).unwrap_or(1800).max(1);
    let mut report = String::from("# NoteSys v0.41 headless release stress tests\n\nCPU-side egui and synthetic inputs. Windows GPU, stylus, and platform idle gates require hardware measurements.\n");
    let mut append = |title: &str, result: String| {
        let _ = writeln!(report, "\n## {title}\n\n{result}");
        println!("{title} — {result}");
        if let Some(path) = target {
            if let Err(error) = std::fs::write(path, &report) {
                eprintln!("Could not write benchmark report: {error}");
            }
        }
    };
    append("ST-1 Idle burn", bench_idle_burn());
    append("ST-2 Heavy ink canvas", bench_heavy_ink_canvas());
    append("ST-3 Concurrent 300-page PDF import", bench_pdf_indexing_concurrent().unwrap_or_else(|error| format!("Workload error: {error}")));
    append("ST-4 Knowledge 5,000 blocks", bench_knowledge_5k_blocks());
    append("ST-5 Knowledge 2,000-note graph", bench_knowledge_graph_2k());
    append("ST-6 Motion component burst", bench_motion_components_burst());
    append("ST-7 Memory soak", bench_memory_soak_30m(duration).unwrap_or_else(|error| format!("Workload error: {error}")));
    0
}
