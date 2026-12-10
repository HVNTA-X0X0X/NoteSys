//! Inline Math Assist on the canvas: notices when you stop writing, recognizes expressions
//! off the UI thread so ink writing never stalls, writes the answer after `=` in blue
//! handwriting, and offers a "Teach me" chip that opens the steps.

use std::cell::RefCell;
use rustc_hash::FxHashSet as HashSet;
use std::sync::mpsc;

use super::*;
use crate::engine::mathink::{self, Answer, InlineMath};
use crate::model::ink::MathResult;

const ANSWER: RgbaColor = RgbaColor { r: 22, g: 125, b: 197, a: 255 };
/// How long the pen must rest after a stroke before the page is read (Doherty threshold).
const IDLE_SECS: f64 = 0.42;

struct MathWorkerReq {
    nb_id: Uuid,
    page_id: Uuid,
    last_stroke: Uuid,
    ink_rev: u64,
    strokes: Vec<Stroke>,
    skip: HashSet<Uuid>,
}

struct MathWorkerRes {
    nb_id: Uuid,
    page_id: Uuid,
    ink_rev: u64,
    detected: Option<(InlineMath, Answer)>,
}

struct MathWorker {
    tx: mpsc::Sender<MathWorkerReq>,
    rx: mpsc::Receiver<MathWorkerRes>,
}

impl MathWorker {
    fn spawn() -> Option<Self> {
        let (req_tx, req_rx) = mpsc::channel::<MathWorkerReq>();
        let (res_tx, res_rx) = mpsc::channel::<MathWorkerRes>();
        std::thread::Builder::new()
            .name("notesys-math-inline".into())
            .spawn(move || {
                while let Ok(mut req) = req_rx.recv() {
                    // Drain to latest request so stale ink bursts never queue up.
                    while let Ok(newer) = req_rx.try_recv() {
                        req = newer;
                    }
                    let detected = mathink::detect(&req.strokes, req.last_stroke, &req.skip)
                        .and_then(|m| mathink::answer_for(&m.expr).map(|ans| (m, ans)));
                    if res_tx
                        .send(MathWorkerRes {
                            nb_id: req.nb_id,
                            page_id: req.page_id,
                            ink_rev: req.ink_rev,
                            detected,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self { tx: req_tx, rx: res_rx })
    }
}

thread_local! {
    static WORKER: RefCell<Option<MathWorker>> = const { RefCell::new(None) };
}

fn with_worker<R>(f: impl FnOnce(&mut MathWorker) -> R) -> Option<R> {
    WORKER.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.is_none() {
            *slot = MathWorker::spawn();
        }
        slot.as_mut().map(f)
    })
}

/// Take an answer off the page (its strokes or text box and its record).
fn remove_result(page: &mut Page, id: Uuid) {
    let Some(i) = page.math_results.iter().position(|r| r.id == id) else { return };
    let r = page.math_results.remove(i);
    let gone: HashSet<Uuid> = r.result_ids.into_iter().collect();
    page.strokes.retain(|s| !gone.contains(&s.id));
    if let Some(tb) = r.text_box {
        page.text_boxes.retain(|t| t.id != tb);
    }
}

/// Drop answers whose expression was changed or erased. True when something was removed.
fn prune(page: &mut Page) -> bool {
    if page.math_results.is_empty() {
        return false;
    }
    let present: HashSet<Uuid> = page.strokes.iter().map(|s| s.id).collect();
    let stale: Vec<Uuid> = page
        .math_results
        .iter()
        .filter(|r| !r.source_ids.iter().all(|id| present.contains(id)))
        .map(|r| r.id)
        .collect();
    for id in &stale {
        remove_result(page, *id);
    }
    !stale.is_empty()
}

/// Queue math stroke detection onto the background worker (zero UI stall).
fn queue_solve_line(app: &NoteSysApp, doc_i: usize, page_id: Uuid, last: Uuid) {
    let Some(doc) = app.open_docs.get(doc_i) else { return };
    let Some(page) = doc.notebook.pages.iter().find(|p| p.id == page_id) else { return };
    let skip: HashSet<Uuid> = page
        .math_results
        .iter()
        .flat_map(|r| r.result_ids.iter().copied())
        .collect();
    let req = MathWorkerReq {
        nb_id: doc.notebook.id,
        page_id,
        last_stroke: last,
        ink_rev: page.ink_rev,
        strokes: page.strokes.clone(),
        skip,
    };
    with_worker(|w| {
        let _ = w.tx.send(req);
    });
}

/// Apply completed background math results if the page's ink revision has not changed.
fn poll_worker(ctx: &egui::Context, app: &mut NoteSysApp) {
    let mut ready = Vec::new();
    with_worker(|w| {
        while let Ok(res) = w.rx.try_recv() {
            ready.push(res);
        }
    });
    if ready.is_empty() {
        return;
    }
    for res in ready {
        let Some((m, ans)) = res.detected else { continue };
        let Some(doc_i) = app.open_docs.iter().position(|d| d.notebook.id == res.nb_id) else {
            continue;
        };
        let doc = &mut app.open_docs[doc_i];
        let Some(pi) = doc.notebook.pages.iter().position(|p| p.id == res.page_id) else {
            continue;
        };
        if doc.notebook.pages[pi].ink_rev != res.ink_rev {
            continue;
        }
        let page = &doc.notebook.pages[pi];
        let same: HashSet<Uuid> = m.source_ids.iter().copied().collect();
        if page
            .math_results
            .iter()
            .any(|r| r.answer == ans.text && r.source_ids.iter().copied().collect::<HashSet<_>>() == same)
        {
            continue;
        }
        let (page_w, _) = page.effective_dimensions_mm();
        doc.push_undo_snapshot(pi);
        let page = &mut doc.notebook.pages[pi];
        let old: Vec<Uuid> = page
            .math_results
            .iter()
            .filter(|r| r.source_ids.iter().any(|id| same.contains(id)))
            .map(|r| r.id)
            .collect();
        for id in old {
            remove_result(page, id);
        }
        let mut record = MathResult {
            id: Uuid::new_v4(),
            source_ids: m.source_ids.clone(),
            result_ids: Vec::new(),
            text_box: None,
            expr: m.expr.clone(),
            answer: ans.text.clone(),
            steps: ans.steps,
            check: ans.check,
            bounds: m.bounds,
        };
        match mathink::result_strokes(&ans.text, &m, page_w, ANSWER) {
            Some(strokes) => {
                let mut b = crate::model::ink::Aabb::empty();
                for s in &strokes {
                    b = b.union(&s.aabb);
                }
                record.bounds = b;
                record.result_ids = strokes.iter().map(|s| s.id).collect();
                page.strokes.extend(strokes);
            }
            None => {
                let id = Uuid::new_v4();
                let pt = m.glyph_h / 0.3528 * 0.8;
                let (x, y) = (m.bounds.max_x + 0.5 * m.glyph_h, m.top);
                page.text_boxes.push(TextBox {
                    id,
                    x,
                    y,
                    width: (ans.text.chars().count() as f32 * m.glyph_h * 0.55 + 6.0)
                        .clamp(24.0, (page_w - x - 4.0).max(24.0)),
                    height: m.glyph_h * 1.4,
                    text: ans.text,
                    font_size_pt: pt,
                    color: ANSWER,
                    ..Default::default()
                });
                record.text_box = Some(id);
                record.bounds = crate::model::ink::Aabb {
                    min_x: x,
                    min_y: y,
                    max_x: x + 20.0,
                    max_y: y + m.glyph_h,
                };
            }
        }
        page.math_results.push(record);
        doc.invalidate_quadtree(pi);
        doc.notebook.touch();
        doc.dirty = true;
        ctx.request_repaint();
    }
}

/// Watches for new handwriting and answers it when the pen has been still for a moment.
fn tick(ctx: &egui::Context, app: &mut NoteSysApp, tab_idx: usize) {
    poll_worker(ctx, app);
    if !app.tools.math_inline {
        app.math_pending = None;
        return;
    }
    let doc = &app.open_docs[tab_idx];
    let nb_id = doc.notebook.id;
    let rev_key = {
        let mut h = doc.notebook.revision;
        for p in &doc.notebook.pages {
            h = h.rotate_left(7) ^ (p.strokes.len() as u64) ^ p.ink_rev;
        }
        (nb_id, doc.notebook.pages.len(), h)
    };
    thread_local! {
        static LAST_KEY: std::cell::Cell<Option<(Uuid, usize, u64)>> = const { std::cell::Cell::new(None) };
    }
    let doc_unchanged = LAST_KEY.with(|c| {
        let prev = c.get();
        if prev == Some(rev_key) {
            true
        } else {
            c.set(Some(rev_key));
            false
        }
    });
    if doc_unchanged && app.math_pending.is_none() {
        return;
    }

    let now = ctx.input(|i| i.time);
    // 1. Notice ink that was added since the last frame.
    if !doc_unchanged {
        let mut newest: Option<(Uuid, usize, Option<Uuid>, bool)> = None;
        for p in &app.open_docs[tab_idx].notebook.pages {
            let len = p.strokes.len();
            let last = p.strokes.last().map(|s| s.id);
            let is_ans = p
                .strokes
                .last()
                .is_some_and(|s| p.math_results.iter().any(|r| r.result_ids.contains(&s.id)));
            let prev = app.math_watch.insert(p.id, (len, last));
            if let (Some((prev_len, _)), Some(id)) = (prev, last)
                && len > prev_len
                && prev != Some((len, last))
                && !is_ans
            {
                newest = Some((p.id, len, Some(id), is_ans));
            }
        }
        if let Some((page_id, _, Some(id), _)) = newest {
            app.math_pending = Some((nb_id, page_id, id, now));
        }
    }
    // 2. Once the pen has rested, queue off-thread detection.
    if let Some((nb, page_id, stroke, t)) = app.math_pending {
        if app.active_capture.is_some() {
            app.math_pending = Some((nb, page_id, stroke, now));
        } else if now - t >= IDLE_SECS {
            app.math_pending = None;
            if let Some(i) = app.open_docs.iter().position(|d| d.notebook.id == nb) {
                queue_solve_line(app, i, page_id, stroke);
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
    // 3. Answers whose expression was erased or edited go away with it.
    if !doc_unchanged {
        let doc = &mut app.open_docs[tab_idx];
        let mut changed = false;
        for i in 0..doc.notebook.pages.len() {
            if prune(&mut doc.notebook.pages[i]) {
                doc.invalidate_quadtree(i);
                doc.notebook.pages[i].bump_ink();
                changed = true;
            }
        }
        if changed {
            doc.notebook.touch();
            doc.dirty = true;
        }
    }
}

/// The per-frame entry: the idle logic, the "?" chips and the Teach me card.
pub(super) fn show_math_inline(ctx: &egui::Context, app: &mut NoteSysApp, tab_idx: usize, page_rects: &[(usize, Rect)], ppm: f32) {
    tick(ctx, app, tab_idx);
    let mut open_card: Option<Uuid> = app.math_teach;
    let mut chip_pos: Option<(Uuid, Pos2)> = None;
    for (pi, rect) in page_rects {
        let Some(page) = app.open_docs[tab_idx].notebook.pages.get(*pi) else { continue };
        for r in &page.math_results {
            let c = Pos2::new(rect.left() + (r.bounds.max_x + 3.0) * ppm + 11.0, rect.top() + r.bounds.min_y * ppm + 11.0);
            if open_card == Some(r.id) {
                chip_pos = Some((r.id, c));
            }
            let hit = Rect::from_center_size(c, Vec2::splat(24.0));
            let id = egui::Id::new(("math_chip", r.id));
            let (hovered, clicked) = egui::Area::new(id).fixed_pos(hit.min).order(egui::Order::Foreground).show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(hit.size(), Sense::click());
                (resp.hovered(), resp.clicked())
            }).inner;
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("math_chip_paint")));
            let on = open_card == Some(r.id);
            painter.circle_filled(c, 10.0, if on { accent_color() } else { Color32::WHITE });
            painter.circle_stroke(c, 10.0, EguiStroke::new(1.5_f32, accent_color()));
            painter.text(c, egui::Align2::CENTER_CENTER, "?", FontId::new(13.0, crate::ui::theme::semibold_family()), if on { Color32::WHITE } else { accent_color() });
            if hovered {
                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if clicked {
                open_card = if on { None } else { Some(r.id) };
                if open_card.is_some() {
                    chip_pos = Some((r.id, c));
                }
            }
        }
    }
    app.math_teach = open_card;
    let Some((rid, anchor)) = chip_pos.filter(|(id, _)| open_card == Some(*id)) else { return };
    let Some(result) = app.open_docs[tab_idx].notebook.pages.iter().flat_map(|p| p.math_results.iter()).find(|r| r.id == rid).cloned() else {
        app.math_teach = None;
        return;
    };
    let mut close = false;
    let mut remove = false;
    let screen = ctx.screen_rect().shrink(8.0);
    let area = egui::Area::new(egui::Id::new("math_teach_card")).order(egui::Order::Tooltip).fixed_pos(Pos2::new(anchor.x - 12.0, anchor.y + 20.0)).constrain_to(screen).show(ctx, |ui| {
        crate::ui::surfaces::frame(ui, 16, crate::ui::surfaces::Elevation::Pill, Margin::same(16), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new("Teach me").size(13.0).color(text_muted()));
            ui.label(RichText::new(format!("{} {}", result.expr, result.answer)).size(20.0).family(crate::ui::theme::semibold_family()).color(text_primary()));
            ui.add_space(8.0);
            for step in &result.steps {
                ui.label(RichText::new(step).size(14.0).color(text_secondary()));
                ui.add_space(2.0);
            }
            if !result.check.is_empty() {
                ui.add_space(6.0);
                for c in &result.check {
                    ui.label(RichText::new(c).size(13.0).color(text_muted()));
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("Remove answer").color(ACCENT_DANGER)).frame(false)).clicked() {
                    remove = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("Done").color(accent_color()).strong()).frame(false)).clicked() {
                        close = true;
                    }
                });
            });
        });
    });
    crate::ui::motion::pop_layer(ctx, area.response.layer_id, egui::Id::new(("math_teach_pop", rid)), anchor, 0.95);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    if remove {
        let doc = &mut app.open_docs[tab_idx];
        if let Some(pi) = doc.notebook.pages.iter().position(|p| p.math_results.iter().any(|r| r.id == rid)) {
            doc.push_undo_snapshot(pi);
            remove_result(&mut doc.notebook.pages[pi], rid);
            doc.invalidate_quadtree(pi);
            doc.notebook.touch();
            doc.dirty = true;
        }
        close = true;
    }
    if close {
        app.math_teach = None;
    }
}
