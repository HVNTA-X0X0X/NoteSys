//! Canvas submodule (split from the former canvas_view.rs).

use super::*;

/// Resolve this frame's raw pen / touch / mouse events once, before any widget consumes them.
pub(super) fn pump_input(ctx: &egui::Context, app: &mut NoteSysApp) {
    use crate::engine::input::EventMeta;
    use std::cell::RefCell;

    stroke_cache_begin_frame();
    crate::engine::ink_chunks::begin_frame();
    app.ink_cache.begin_frame();

    thread_local! {
        static PUMP_SCRATCH: RefCell<(Vec<egui::Event>, Vec<EventMeta>)> = const { RefCell::new((Vec::new(), Vec::new())) };
    }

    let (time, dt) = PUMP_SCRATCH.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (ref mut events, ref mut meta) = *guard;
        events.clear();
        meta.clear();
        let (time, dt) = ctx.input(|i| {
            events.extend_from_slice(&i.raw.events);
            (i.time, i.unstable_dt)
        });
        meta.resize(events.len(), EventMeta::default());

        if app.pen.native_seen {
            for p in &app.pen_points {
                app.pen.native_pen_ids.insert(p.id as u64);
            }
            let pen_active = app.pen.in_range || app.pen.in_contact;
            let mut w = 0usize;
            for r in 0..events.len() {
                if !crate::engine::pen::is_pen_duplicate(&events[r], &app.pen.native_pen_ids, pen_active) {
                    if w != r {
                        events.swap(w, r);
                        meta.swap(w, r);
                    }
                    w += 1;
                }
            }
            events.truncate(w);
            meta.truncate(w);
            let (native, hover_t) = crate::engine::pen::points_to_events(&app.pen_points);
            if let Some(t) = hover_t {
                app.input.note_pen_presence(t);
            }
            for (ev, m) in native {
                events.push(ev);
                meta.push(m);
            }
        }
        (time, dt)
    });

    let area = ctx.available_rect();
    let mut cfg = InputConfig {
        finger_draws: !app.tools.strict_palm_rejection,
        palm_window_s: match app.tools.palm_sensitivity { 0 => 0.3, 2 => 1.1, _ => 0.65 },
        finger_pans: app.tools.finger_pans,
        pan_hysteresis_px: match app.tools.palm_sensitivity { 0 => 4.0, 2 => 14.0, _ => 8.0 },
        palm: app.pen.cfg.palm,
        pen_in_range: app.pen.in_range,
        pen_in_contact: app.pen.in_contact,
        contact_mm: crate::engine::pen_native::touch_contact_mm,
    };
    if !app.pen.native_seen {
        // Without a native pen there is no hover signal; keep the timing-based palm window only.
        cfg.pen_in_range = false;
        cfg.pen_in_contact = false;
    }
    let hit_ok = |p: Pos2| -> bool {
        area.contains(p)
            && ctx
                .layer_id_at(p)
                .map(|l| l.order == egui::Order::Background)
                .unwrap_or(true)
    };
    let out = PUMP_SCRATCH.with(|cell| {
        let guard = cell.borrow();
        app.input.process_with_meta(&guard.0, &guard.1, time, dt, cfg, &hit_ok)
    });
    if out.gesture.is_some() {
        ctx.request_repaint();
    }
    if out.animating {
        ctx.request_repaint_after(std::time::Duration::from_millis(8));
    }
    let taps = out.tap_fingers;
    app.frame_input = out;
    if app.tools.tap_gestures && !app.input.is_multi_touch() {
        match taps {
            2 => perform_undo(app),
            3 => perform_redo(app),
            _ => {}
        }
    }
}

/// Zoom keeping the screen point `anchor` fixed (pinch centre / cursor).
pub(super) fn zoom_about(doc: &mut crate::ui::state::OpenDocument, factor: f32, anchor: Pos2, viewport: Rect, top_margin: f32) {
    zoom_about_ex(doc, factor, anchor, viewport, top_margin, false);
}

/// Sum of fixed non-scaling `PAGE_GAP_PX` offsets above the page row under `anchor_y`.
fn row_gap_y_at(doc: &crate::ui::state::OpenDocument, anchor_y: f32, viewport: Rect, top_margin: f32) -> f32 {
    if doc.notebook.scroll_direction != ScrollDirection::Vertical
        || doc.notebook.kind == DocumentKind::Whiteboard
        || doc.virtual_layout.rows.is_empty()
    {
        return 0.0;
    }
    let content_y = anchor_y - (viewport.top() + top_margin + doc.pan_y);
    let idx = doc
        .virtual_layout
        .rows
        .partition_point(|r| r.y_bottom < content_y)
        .min(doc.virtual_layout.rows.len() - 1);
    idx as f32 * PAGE_GAP_PX
}

/// Zoom keeping `anchor` (mouse cursor or pinch midpoint) pixel-locked in screen space.
pub(super) fn zoom_about_ex(doc: &mut crate::ui::state::OpenDocument, factor: f32, anchor: Pos2, viewport: Rect, top_margin: f32, soft: bool) {
    const LO: f32 = 0.25;
    const HI: f32 = 8.0;
    let old = doc.zoom;
    let new = if soft {
        let beyond = if factor > 1.0 && old >= HI { old / HI } else if factor < 1.0 && old <= LO { LO / old } else { 1.0 };
        let f = if beyond > 1.0 { 1.0 + (factor - 1.0) / (1.0 + (beyond - 1.0) * 6.0 + 2.0) } else { factor };
        (old * f).clamp(LO * 0.7, HI * 1.35)
    } else {
        (old * factor).clamp(LO, HI)
    };
    let r = new / old;
    let ox = viewport.center().x;
    let oy = viewport.top() + top_margin + row_gap_y_at(doc, anchor.y, viewport, top_margin);
    doc.pan_x = (anchor.x - ox) - r * ((anchor.x - ox) - doc.pan_x);
    doc.pan_y = (anchor.y - oy) - r * ((anchor.y - oy) - doc.pan_y);
    doc.zoom = new;
}

/// After a pinch ends beyond the limits, a critically-damped spring (velocity carried across
/// frames, interruptible by the next pinch) eases the zoom back to 25%..800%.
pub(super) fn settle_zoom(ctx: &egui::Context, doc: &mut crate::ui::state::OpenDocument, viewport: Rect, top_margin: f32) {
    let target = doc.zoom.clamp(0.25, 8.0);
    let key = egui::Id::new(("zoom_spring", doc.notebook.id));
    if (doc.zoom - target).abs() < 1e-3 {
        ctx.data_mut(|d| d.remove::<crate::ui::motion::Spring>(key));
        return;
    }
    let mut sp: crate::ui::motion::Spring = ctx
        .data(|d| d.get_temp(key))
        .unwrap_or(crate::ui::motion::Spring { value: doc.zoom, velocity: 0.0 });
    if crate::ui::motion::reduced(ctx) {
        sp = crate::ui::motion::Spring::new(target);
    } else {
        sp.step(target, 0.32, 1.0, ctx.input(|i| i.stable_dt).min(0.05));
    }
    let new = if (sp.value - target).abs() < 1e-3 { target } else { sp.value };
    let factor = new / doc.zoom;
    zoom_about_ex(doc, factor, viewport.center(), viewport, top_margin, true);
    doc.zoom = new;
    ctx.data_mut(|d| d.insert_temp(key, sp));
    ctx.request_repaint();
}


/// Scroll limits for a document (screen px of pan), from the previous frame's layout.
#[derive(Clone, Copy)]
pub(super) struct PanBounds {
    pub x: f32,
    pub y_lo: f32,
    pub y_hi: f32,
}

/// The vertical scroll limits last published for `doc`: (lowest pan_y, highest pan_y).
pub(super) fn scroll_limits(ctx: &egui::Context, doc: &crate::ui::state::OpenDocument) -> Option<(f32, f32)> {
    ctx.data(|d| d.get_temp::<PanBounds>(bounds_key(doc))).map(|b| (b.y_lo, b.y_hi))
}

fn bounds_key(doc: &crate::ui::state::OpenDocument) -> egui::Id {
    egui::Id::new(("pan_bounds", doc.notebook.id))
}

/// Pan with a rubber band: inside the limits it is 1:1, beyond them each extra pixel moves less
/// (the further past, the stiffer). Whiteboards are unbounded.
pub(super) fn apply_pan(ctx: &egui::Context, doc: &mut crate::ui::state::OpenDocument, dx: f32, dy: f32) {
    let b: Option<PanBounds> = ctx.data(|d| d.get_temp(bounds_key(doc)));
    let Some(b) = b else {
        doc.pan_x += dx;
        doc.pan_y += dy;
        return;
    };
    // Rubber band with a hard asymptote: overshoot o = R * (1 - e^(-raw / R)). The pixels the
    // finger has travelled past the edge ("raw") are recovered from the current overshoot, so the
    // content always moves less than the finger and never passes R, however hard you push.
    const R: f32 = 110.0;
    let resist = |pos: f32, delta: f32, lo: f32, hi: f32| -> f32 {
        let over_now = if pos > hi { pos - hi } else if pos < lo { lo - pos } else { 0.0 };
        let (edge, dir) = if pos >= hi || (pos + delta > hi) { (hi, 1.0f32) } else if pos <= lo || (pos + delta < lo) { (lo, -1.0f32) } else { return pos + delta };
        // signed overshoot toward `dir`; delta along dir
        let along = delta * dir;
        let raw_now = if over_now > 0.0 { -R * (1.0 - (over_now / R).min(0.999)).ln() } else { 0.0 };
        // pixels already used up to reach the edge from inside count fully
        let from_inside = if over_now <= 0.0 { ((pos + delta) - edge) * dir } else { along };
        let raw_next = (raw_now + from_inside).max(0.0);
        let over_next = R * (1.0 - (-raw_next / R).exp());
        edge + dir * over_next
    };
    doc.pan_x = resist(doc.pan_x, dx, -b.x, b.x);
    doc.pan_y = resist(doc.pan_y, dy, b.y_lo, b.y_hi);
}

/// Spring the pan back inside its limits once the user lets go (critically damped, interruptible).
pub(super) fn settle_pan(ctx: &egui::Context, doc: &mut crate::ui::state::OpenDocument) {
    let Some(b) = ctx.data(|d| d.get_temp::<PanBounds>(bounds_key(doc))) else { return };
    let id = bounds_key(doc);
    let tx = doc.pan_x.clamp(-b.x, b.x);
    let ty = doc.pan_y.clamp(b.y_lo, b.y_hi);
    let mut sx: crate::ui::motion::Spring = ctx.data(|d| d.get_temp(id.with("sx"))).unwrap_or(crate::ui::motion::Spring::new(doc.pan_x));
    let mut sy: crate::ui::motion::Spring = ctx.data(|d| d.get_temp(id.with("sy"))).unwrap_or(crate::ui::motion::Spring::new(doc.pan_y));
    let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.05);
    let mut moving = false;
    if (doc.pan_x - tx).abs() > 0.05 {
        sx.value = doc.pan_x;
        if crate::ui::motion::reduced(ctx) { sx = crate::ui::motion::Spring::new(tx); } else { sx.step(tx, 0.4, 1.0, dt); }
        doc.pan_x = sx.value;
        moving = true;
    } else {
        sx = crate::ui::motion::Spring::new(doc.pan_x);
    }
    if (doc.pan_y - ty).abs() > 0.05 {
        sy.value = doc.pan_y;
        if crate::ui::motion::reduced(ctx) { sy = crate::ui::motion::Spring::new(ty); } else { sy.step(ty, 0.4, 1.0, dt); }
        doc.pan_y = sy.value;
        moving = true;
    } else {
        sy = crate::ui::motion::Spring::new(doc.pan_y);
    }
    ctx.data_mut(|d| {
        d.insert_temp(id.with("sx"), sx);
        d.insert_temp(id.with("sy"), sy);
    });
    if moving {
        ctx.request_repaint();
    }
}

/// Precomputed row in `VirtualPageLayout` (offsets relative to document top).
#[derive(Clone, Copy, Debug)]
pub struct VirtualRow {
    pub y_top: f32,
    pub y_bottom: f32,
    pub row_w: f32,
    pub a: usize,
    pub a_w: f32,
    pub a_h: f32,
    pub b: Option<(usize, f32, f32)>,
}

/// O(log N) virtualized vertical page layout cache keyed by `(revision, layout_version, page_count, layout_mode, px_per_mm_bits)`.
#[derive(Default, Clone)]
pub struct VirtualPageLayout {
    key: (u64, u64, usize, crate::model::document::PageLayoutMode, u32),
    rows: Vec<VirtualRow>,
    pub total_content_h: f32,
    pub max_row_w: f32,
}

impl VirtualPageLayout {
    pub fn ensure(
        &mut self,
        pages: &[crate::model::document::Page],
        revision: u64,
        layout_version: u64,
        layout_mode: crate::model::document::PageLayoutMode,
        px_per_mm: f32,
    ) {
        let key = (revision, layout_version, pages.len(), layout_mode, px_per_mm.to_bits());
        if self.key == key && (!pages.is_empty() || self.rows.is_empty()) {
            return;
        }
        self.key = key;
        self.rows.clear();
        self.total_content_h = 0.0;
        self.max_row_w = 0.0;
        if pages.is_empty() {
            return;
        }
        let spread_gap = PAGE_GAP_PX * 0.5;
        let pairs = layout_mode.layout_row_pairs(pages.len());
        let total_rows = pairs.len();
        self.rows.reserve(total_rows);
        let mut cursor_y = 0.0f32;
        for (ri, (a, b_opt)) in pairs.into_iter().enumerate() {
            let (wa, ha) = pages[a].effective_dimensions_mm();
            let a_w = wa * px_per_mm;
            let a_h = ha * px_per_mm;
            let (row_w, row_h, b) = match b_opt {
                Some(b_idx) => {
                    let (wb, hb) = pages[b_idx].effective_dimensions_mm();
                    let bw = wb * px_per_mm;
                    let bh = hb * px_per_mm;
                    (a_w + bw + spread_gap, a_h.max(bh), Some((b_idx, bw, bh)))
                }
                None => (a_w, a_h, None),
            };
            self.max_row_w = self.max_row_w.max(row_w);
            self.total_content_h += row_h + if ri + 1 < total_rows { PAGE_GAP_PX } else { 0.0 };
            self.rows.push(VirtualRow {
                y_top: cursor_y,
                y_bottom: cursor_y + row_h,
                row_w,
                a,
                a_w,
                a_h,
                b,
            });
            cursor_y += row_h + PAGE_GAP_PX;
        }
    }

    pub fn visible_page_rects(
        &self,
        viewport_rect: Rect,
        top_margin: f32,
        pan_x: f32,
        pan_y: f32,
        overscan_px: f32,
        out: &mut Vec<(usize, Rect)>,
    ) {
        out.clear();
        if self.rows.is_empty() {
            return;
        }
        let origin_y = viewport_rect.top() + top_margin + pan_y;
        let vis_y_min = viewport_rect.top() - overscan_px - origin_y;
        let vis_y_max = viewport_rect.bottom() + overscan_px - origin_y;
        let spread_gap = PAGE_GAP_PX * 0.5;
        let start = self.rows.partition_point(|r| r.y_bottom < vis_y_min);
        for r in &self.rows[start..] {
            if r.y_top > vis_y_max {
                break;
            }
            let y = origin_y + r.y_top;
            let mut cx = viewport_rect.center().x - r.row_w * 0.5 + pan_x;
            out.push((r.a, Rect::from_min_size(Pos2::new(cx, y), Vec2::new(r.a_w, r.a_h))));
            if let Some((b_idx, bw, bh)) = r.b {
                cx += r.a_w + spread_gap;
                out.push((b_idx, Rect::from_min_size(Pos2::new(cx, y), Vec2::new(bw, bh))));
            }
        }
        if out.is_empty() {
            let fallback_idx = start.min(self.rows.len() - 1);
            let r = &self.rows[fallback_idx];
            let y = origin_y + r.y_top;
            let mut cx = viewport_rect.center().x - r.row_w * 0.5 + pan_x;
            out.push((r.a, Rect::from_min_size(Pos2::new(cx, y), Vec2::new(r.a_w, r.a_h))));
            if let Some((b_idx, bw, bh)) = r.b {
                cx += r.a_w + spread_gap;
                out.push((b_idx, Rect::from_min_size(Pos2::new(cx, y), Vec2::new(bw, bh))));
            }
        }
    }
}

pub(super) fn render_document_viewport(
    ui: &mut Ui,
    ctx: &egui::Context,
    app: &mut NoteSysApp,
    tab_idx: usize,
    viewport_rect: Rect,
    interactive_primary: bool,
) {
    let Some(doc_kind) = app.open_docs.get(tab_idx).map(|d| d.notebook.kind) else {
        return;
    };
    if doc_kind == DocumentKind::TextDocument {
        show_text_document_editor(ui, app, tab_idx);
        return;
    }

    // Allocate interactive canvas response
    let response = ui.allocate_rect(viewport_rect, Sense::click_and_drag());
    let painter = ui.painter_at(viewport_rect);

    let top_margin = if app.presentation_mode { 18.0 } else { 62.0 };

    // Two-finger pinch + pan (touch). Anchored at the pinch centre; never draws.
    let pinch = if interactive_primary { app.frame_input.pinch } else { None };
    let mt = pinch;
    let mut zoomed_this_frame = false;
    if let Some(pc) = pinch
        && viewport_rect.contains(pc.center)
    {
        if let Some(doc) = app.open_docs.get_mut(tab_idx) {
            if (pc.zoom - 1.0).abs() > 1e-4 {
                zoom_about_ex(doc, pc.zoom, pc.center, viewport_rect, top_margin, true);
                zoomed_this_frame = true;
            }
            doc.pan_x += pc.translation.x;
            doc.pan_y += pc.translation.y;
            let bid = bounds_key(doc);
            ctx.data_mut(|d| {
                d.remove::<crate::ui::motion::Spring>(bid.with("sx"));
                d.remove::<crate::ui::motion::Spring>(bid.with("sy"));
            });
        }
    } else {
        // Accept mouse-wheel / trackpad scroll anywhere over the canvas (including Page 0 before focus/hover sticks).
        // NOTE: `ctx.layer_id_at` takes the egui context lock, so it must never run inside an
        // `ctx.input(..)` closure (egui's lock is not re-entrant: doing so froze NoteSys on open).
        let pointer_over_canvas = response.hovered() || {
            let hover = ctx.input(|i| i.pointer.hover_pos());
            hover.is_some_and(|p| {
                viewport_rect.contains(p)
                    && ctx.layer_id_at(p).is_none_or(|l| l.order == egui::Order::Background)
            })
        };
        let (scroll_delta, ctrl_down, zoom_delta, dt) = ctx.input(|i| {
            let sd = if i.smooth_scroll_delta != Vec2::ZERO {
                i.smooth_scroll_delta
            } else {
                i.raw_scroll_delta
            };
            (
                sd,
                i.modifiers.ctrl || i.modifiers.command,
                i.zoom_delta(),
                i.stable_dt.clamp(0.001, 0.05),
            )
        });
        let anchor = response
            .hover_pos()
            .or_else(|| ctx.input(|i| i.pointer.hover_pos()))
            .unwrap_or(viewport_rect.center());
        if let Some(doc) = app.open_docs.get_mut(tab_idx) {
            let wheel_key = egui::Id::new(("canvas_wheel_target", doc.notebook.id));
            if pointer_over_canvas && zoom_delta != 1.0 {
                let bid = bounds_key(doc);
                ctx.data_mut(|d| {
                    d.remove::<Vec2>(wheel_key);
                    d.remove::<crate::ui::motion::Spring>(bid.with("sx"));
                    d.remove::<crate::ui::motion::Spring>(bid.with("sy"));
                });
                zoom_about(doc, zoom_delta, anchor, viewport_rect, top_margin);
                zoomed_this_frame = true;
            } else if pointer_over_canvas && ctrl_down && scroll_delta.y.abs() > 0.1 {
                let bid = bounds_key(doc);
                ctx.data_mut(|d| {
                    d.remove::<Vec2>(wheel_key);
                    d.remove::<crate::ui::motion::Spring>(bid.with("sx"));
                    d.remove::<crate::ui::motion::Spring>(bid.with("sy"));
                });
                let factor = (1.0 + scroll_delta.y * 0.0025).clamp(0.8, 1.25);
                zoom_about(doc, factor, anchor, viewport_rect, top_margin);
                zoomed_this_frame = true;
            } else if pointer_over_canvas && scroll_delta != Vec2::ZERO {
                if doc.notebook.scroll_direction == ScrollDirection::Horizontal
                    && doc.notebook.kind != DocumentKind::Whiteboard
                {
                    if scroll_delta.y < -25.0 || scroll_delta.x < -25.0 {
                        doc.active_page =
                            (doc.active_page + 1).min(doc.notebook.pages.len().saturating_sub(1));
                    } else if scroll_delta.y > 25.0 || scroll_delta.x > 25.0 {
                        doc.active_page = doc.active_page.saturating_sub(1);
                    }
                } else if crate::ui::motion::reduced(ctx) {
                    apply_pan(ctx, doc, scroll_delta.x, scroll_delta.y);
                } else {
                    let mut target = ctx
                        .data(|d| d.get_temp::<Vec2>(wheel_key))
                        .unwrap_or(Vec2::new(doc.pan_x, doc.pan_y));
                    if (target.x - doc.pan_x).abs() > 520.0 || (target.y - doc.pan_y).abs() > 520.0 {
                        target = Vec2::new(doc.pan_x, doc.pan_y);
                    }
                    target += scroll_delta * 1.18;
                    if let Some(b) = ctx.data(|d| d.get_temp::<PanBounds>(bounds_key(doc))) {
                        target.x = target.x.clamp(-b.x, b.x);
                        target.y = target.y.clamp(b.y_lo, b.y_hi);
                    }
                    ctx.data_mut(|d| d.insert_temp(wheel_key, target));
                    let alpha = 1.0 - (-20.0 * dt).exp();
                    apply_pan(ctx, doc, (target.x - doc.pan_x) * alpha, (target.y - doc.pan_y) * alpha);
                    ctx.request_repaint();
                }
            } else if let Some(target) = ctx.data(|d| d.get_temp::<Vec2>(wheel_key)) {
                let dx = target.x - doc.pan_x;
                let dy = target.y - doc.pan_y;
                if dx.abs() > 0.35 || dy.abs() > 0.35 {
                    let alpha = 1.0 - (-20.0 * dt).exp();
                    apply_pan(ctx, doc, dx * alpha, dy * alpha);
                    ctx.request_repaint();
                } else {
                    ctx.data_mut(|d| d.remove::<Vec2>(wheel_key));
                }
            }
        }
    }

    // Pinch released past a limit: spring back (no hard stop, no jump)
    if interactive_primary && mt.is_none() && let Some(doc) = app.open_docs.get_mut(tab_idx) {
        settle_zoom(ctx, doc, viewport_rect, top_margin);
    }

    // Released outside the scroll limits: spring back (never fight an active zoom with stale bounds)
    let pan_input_active = zoomed_this_frame
        || app.frame_input.pan != Vec2::ZERO
        || mt.is_some()
        || (response.hovered() && ctx.input(|i| i.smooth_scroll_delta != Vec2::ZERO))
        || response.dragged();
    if interactive_primary && !pan_input_active && let Some(doc) = app.open_docs.get_mut(tab_idx) {
        settle_pan(ctx, doc);
    }

    // One-finger pan (+ momentum) from the input tracker
    let space_held = ctx.input(|i| i.key_down(egui::Key::Space));
    if interactive_primary && app.frame_input.pan != Vec2::ZERO && mt.is_none() {
        let d = app.frame_input.pan;
        if let Some(doc) = app.open_docs.get_mut(tab_idx) {
            apply_pan(ctx, doc, d.x, d.y);
        }
    }

    // Middle-mouse / right-mouse drag pan
    let mid_or_sec_drag = response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary);
    if mid_or_sec_drag && let Some(doc) = app.open_docs.get_mut(tab_idx) {
        let d = response.drag_delta();
        apply_pan(ctx, doc, d.x, d.y);
    }
    let alt_held = ctx.input(|i| i.modifiers.alt);

    // Virtualized page rects in screen space (O(log N) binary search over cached rows, zero per-frame O(N) scan)
    thread_local! {
        static PAGE_RECTS_SCRATCH: std::cell::RefCell<Vec<(usize, Rect)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let (zoom, pan_x, pan_y, scroll_dir, active_page, layout_content_h, layout_max_w, px_per_mm, mut page_rects) = {
        let doc = &mut app.open_docs[tab_idx];
        let zoom = doc.zoom;
        let pan_x = doc.pan_x;
        let pan_y = doc.pan_y;
        let scroll_dir = doc.notebook.scroll_direction;
        let layout_mode = doc.notebook.layout_mode;
        let active_page = doc.active_page;
        let px_per_mm = BASE_PX_PER_MM * if zoom.is_finite() { zoom.clamp(0.1, 10.0) } else { 1.0 };
        let mut rects = PAGE_RECTS_SCRATCH.with(|c| std::mem::take(&mut *c.borrow_mut()));
        rects.clear();
        let (content_h, max_w) = match scroll_dir {
            ScrollDirection::Vertical => {
                doc.virtual_layout.ensure(
                    &doc.notebook.pages,
                    doc.notebook.revision,
                    doc.layout_version,
                    layout_mode,
                    px_per_mm,
                );
                doc.virtual_layout.visible_page_rects(
                    viewport_rect,
                    top_margin,
                    pan_x,
                    pan_y,
                    viewport_rect.height() * 2.0,
                    &mut rects,
                );
                (doc.virtual_layout.total_content_h, doc.virtual_layout.max_row_w)
            }
            ScrollDirection::Horizontal => {
                if !doc.notebook.pages.is_empty() {
                    let idx = active_page.min(doc.notebook.pages.len() - 1);
                    let (w_mm, h_mm) = doc.notebook.pages[idx].effective_dimensions_mm();
                    let w_px = w_mm * px_per_mm;
                    let h_px = h_mm * px_per_mm;
                    let left = viewport_rect.center().x - w_px * 0.5 + pan_x;
                    let top = viewport_rect.top() + top_margin + pan_y;
                    rects.push((idx, Rect::from_min_size(Pos2::new(left, top), Vec2::new(w_px, h_px))));
                }
                (0.0, 0.0)
            }
        };
        (zoom, pan_x, pan_y, scroll_dir, active_page, content_h, max_w, px_per_mm, rects)
    };
    let _ = (zoom, pan_x, pan_y, active_page);

    // Publish this frame's scroll limits (used next frame by apply_pan / settle_pan)
    {
        let doc = &app.open_docs[tab_idx];
        let key = bounds_key(doc);
        if scroll_dir == ScrollDirection::Vertical && doc.notebook.kind != DocumentKind::Whiteboard {
            let content_h = layout_content_h;
            let max_w = layout_max_w;
            let hi = 24.0;
            let lo = -(content_h - (viewport_rect.height() - top_margin - 70.0)).max(0.0) - hi * 0.0;
            let bx = ((max_w - viewport_rect.width()) * 0.5).max(0.0) + 60.0;
            ctx.data_mut(|d| d.insert_temp(key, PanBounds { x: bx, y_lo: lo.min(hi), y_hi: hi }));
        } else {
            ctx.data_mut(|d| d.remove::<PanBounds>(key));
        }
    }

    // Track which page is closest to viewport center in vertical scroll mode
    if scroll_dir == ScrollDirection::Vertical && !page_rects.is_empty() {
        let vc_y = viewport_rect.center().y;
        if let Some((best_idx, _)) = page_rects
            .iter()
            .min_by(|a, b| (a.1.center().y - vc_y).abs().total_cmp(&(b.1.center().y - vc_y).abs()))
            && let Some(doc) = app.open_docs.get_mut(tab_idx)
        {
            doc.active_page = *best_idx;
        }
    }

    app.last_page_rects.clone_from(&page_rects);
    app.last_px_per_mm = px_per_mm;

    // Handle active drawing / erasing / lasso / text / sticky / element stamping BEFORE painting
    // pages so every incoming pen/mouse sample renders on the exact same frame (zero +1 frame lag).
    if interactive_primary && !mid_or_sec_drag {
        let _t = crate::perf::scope(crate::perf::Metric::ToolInput);
        if app.open_docs[tab_idx].unhydrated_pages.is_empty() {
            handle_canvas_tool_input(ctx, app, tab_idx, &page_rects, px_per_mm, &response, viewport_rect, space_held);
        } else {
            let doc = &app.open_docs[tab_idx];
            let ready: Vec<_> = page_rects.iter().copied()
                .filter(|(index, _)| doc.page_is_ready(*index)).collect();
            if doc.page_is_ready(doc.active_page) || !ready.is_empty() {
                handle_canvas_tool_input(ctx, app, tab_idx, &ready, px_per_mm, &response, viewport_rect, space_held);
            }
        }
    }

    // Render all visible pages using Quadtree spatial culling
    let mut clicked_pdf_link_target: Option<usize> = None;
    let mut clicked_hyperlink: Option<crate::model::ink::HyperlinkTarget> = None;
    type DoubleClickedImage = (usize, Uuid, Option<String>, Option<[f32; 4]>);
    let mut double_clicked_image: Option<DoubleClickedImage> = None;
    let mut clicked_image_select: Option<(usize, Uuid, Aabb)> = None;
    let mut clicked_audio_stroke: Option<(Uuid, u64)> = None;
    let mut clicked_tape_toggle: Option<(usize, Uuid)> = None;
    let mut clicked_smart_field: Option<(usize, Uuid)> = None;
    let pointer_pos = response.hover_pos().or_else(|| ctx.pointer_latest_pos());
    thread_local! {
        static VIS_SCRATCH: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mut vis_stroke_scratch = VIS_SCRATCH.with(|c| std::mem::take(&mut *c.borrow_mut()));
    let mut offscreen_prefetch_budget = 2usize;
    if !page_rects.is_empty() {
        let mut min_p = usize::MAX;
        let mut max_p = 0usize;
        for &(idx, r) in &page_rects {
            if r.intersects(viewport_rect.expand(40.0)) {
                min_p = min_p.min(idx);
                max_p = max_p.max(idx);
            }
        }
        if min_p <= max_p {
            let doc_id = app.open_docs[tab_idx].notebook.id;
            crate::engine::asyncload::Loader::global().set_doc_window(doc_id, min_p, max_p, interactive_primary);
        }
    }

    for &(page_idx, page_rect) in &page_rects {
        let board = doc_kind == DocumentKind::Whiteboard;
        if !board && !page_rect.intersects(viewport_rect.expand(40.0)) {
            // Prefetch immediately adjacent pages (visible_pages ± 2) so scrolling stays tear-free without decoding far ahead.
            if offscreen_prefetch_budget > 0 && page_rect.intersects(viewport_rect.expand(viewport_rect.height() * 2.0)) {
                offscreen_prefetch_budget -= 1;
                let side = page_rect.width().max(page_rect.height()) * ctx.pixels_per_point();
                let doc = &mut app.open_docs[tab_idx];
                thread_local! {
                    static MISSING_IMG_SCRATCH: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
                }
                MISSING_IMG_SCRATCH.with(|cell| {
                    let mut names = cell.borrow_mut();
                    names.clear();
                    for im in &doc.notebook.pages[page_idx].images {
                        if !doc.textures.contains_key(&im.asset_name) {
                            names.push(im.asset_name.clone());
                        }
                    }
                    for n in names.iter() {
                        doc.prefetch_image_texture(ctx, n);
                    }
                });
                let doc_id = doc.notebook.id;
                let _ = doc.pdf_view.texture_with_color_priority(ctx, doc_id, &doc.notebook.pages[page_idx], &doc.assets, side, app.tools.page_color_mode, 1);
                let rev = doc.notebook.revision;
                let page = &doc.notebook.pages[page_idx];
                app.ink_cache.prefetch(ctx, page, px_per_mm, page.theme == crate::model::document::PaperTheme::Dark, rev);
            }
            continue;
        }

        if !app.open_docs[tab_idx].page_is_ready(page_idx) {
            let visible = page_rect.intersect(viewport_rect);
            if visible.is_positive() {
                painter.rect_filled(page_rect, 8.0, card_fill());
                painter.text(visible.center(), egui::Align2::CENTER_CENTER,
                    "Loading page…", crate::ui::nsm::role_font(notesys_design_system::nsm::TypeRole::Body),
                    crate::ui::theme::text_muted());
            }
            continue;
        }

        // Single-pass pre-resolve using a reusable TLS buffer (zero Vec allocation per frame).
        {
            thread_local! {
                static VISIBLE_IMG_SCRATCH: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
            }
            let doc = &mut app.open_docs[tab_idx];
            let now = ctx.cumulative_pass_nr();
            VISIBLE_IMG_SCRATCH.with(|cell| {
                let mut names = cell.borrow_mut();
                names.clear();
                for im in &doc.notebook.pages[page_idx].images {
                    // Cached and on screen: mark it drawn so the cache never evicts it.
                    match doc.texture_used.get_mut(&im.asset_name) {
                        Some(used) if doc.textures.contains_key(&im.asset_name) => *used = (*used).max(now),
                        _ => names.push(im.asset_name.clone()),
                    }
                }
                for asset in names.iter() {
                    let _ = doc.resolve_image_texture(ctx, asset);
                }
            });
        }

        let doc = &mut app.open_docs[tab_idx];
        let paper_texture = if let Some(key) = doc.notebook.pages[page_idx].background_asset.as_deref() {
            match (doc.textures.get(key), doc.texture_used.get_mut(key)) {
                (Some(tex), Some(used)) => {
                    *used = (*used).max(ctx.cumulative_pass_nr());
                    Some(tex.clone())
                }
                _ => {
                    let owned = key.to_owned();
                    doc.resolve_image_texture(ctx, &owned)
                }
            }
        } else {
            None
        };
        let doc_id = doc.notebook.id;
        let pdf_texture = doc.pdf_view.texture_with_color(ctx, doc_id, &doc.notebook.pages[page_idx], &doc.assets,
            page_rect.width().max(page_rect.height()) * ctx.pixels_per_point(), app.tools.page_color_mode);

        // Compute visible page-space AABB for culling
        let vis = if board { viewport_rect } else { page_rect.intersect(viewport_rect) };
        let cull_aabb = Aabb {
            min_x: (vis.left() - page_rect.left()) / px_per_mm - 8.0,
            min_y: (vis.top() - page_rect.top()) / px_per_mm - 8.0,
            max_x: (vis.right() - page_rect.left()) / px_per_mm + 8.0,
            max_y: (vis.bottom() - page_rect.top()) / px_per_mm + 8.0,
        };

        let doc = &app.open_docs[tab_idx];
        let page = &doc.notebook.pages[page_idx];
        crate::engine::smoothing::set_dark_ink(page.theme == crate::model::document::PaperTheme::Dark);
        // Strokes to draw as vectors: found lazily, because a cached page does not need a quadtree.
        vis_stroke_scratch.clear();

        let base_bg = page.margin_fill.unwrap_or_else(|| page.theme.bg_color()).to_egui();
        let proc_bg = app.tools.page_color_mode.process_rgb([base_bg.r(), base_bg.g(), base_bg.b()]);
        let paper_fill = Color32::from_rgb(proc_bg[0], proc_bg[1], proc_bg[2]);
        if !board {
            // soft, layered Apple-style sheet shadow and paper fill
            for (grow, dy, a) in [(14.0, 10.0, 10u8), (8.0, 6.0, 14), (3.0, 2.0, 22)] {
                painter.rect_filled(
                    page_rect.expand(grow * 0.5).translate(Vec2::new(0.0, dy)),
                    CornerRadius::same((3.0 + grow) as u8),
                    Color32::from_black_alpha(a),
                );
            }
            painter.rect_filled(page_rect, CornerRadius::same(2), paper_fill);
        }

        let page_painter = painter.with_clip_rect(vis);

        // 1. Paper Template Lines
        if board {
            painter.rect_filled(viewport_rect, 0., paper_fill);
            paint_board_template(&page_painter, page, page_rect.min, viewport_rect, px_per_mm);
        } else {
            paint_page_template(&page_painter, page, page_rect, px_per_mm);
        }
        super::measurement_tools::paint_grid_overlay(&page_painter, page, page_rect, px_per_mm, &app.snap);

        // 2. Imported PDF Text Layer & Interactive Hyperlinks
        if let Some(tex) = &pdf_texture {
            crate::engine::pdf_view::paint_turned(&page_painter, tex.id(), page_rect, page.rotation_deg, Color32::WHITE);
        }
        if let Some(tex) = &paper_texture {
            crate::engine::pdf_view::paint_turned(&page_painter, tex.id(), page_rect, page.rotation_deg, Color32::WHITE);
        }
        paint_pdf_layer(
            &page_painter,
            page,
            page_rect,
            px_per_mm,
            pdf_texture.is_none(),
            (pointer_pos, response.clicked()),
            &mut clicked_pdf_link_target,
        );
        super::document_tools::paint_watermarks(&page_painter, page, page_rect, px_per_mm, false);

        // 3. Embedded Images (with full rotation & UV crop support + click-to-select)
        for img in &page.images {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, img.layer_id) {
                continue;
            }
            let geo = crate::model::boxes::BoxGeo::from_xywh(
                img.x,
                img.y,
                img.width.max(8.0),
                img.height.max(8.0),
                img.rotation_deg,
            );
            let r = Rect::from_min_size(
                Pos2::new(
                    page_rect.left() + img.x * px_per_mm,
                    page_rect.top() + img.y * px_per_mm,
                ),
                Vec2::new(img.width * px_per_mm, img.height * px_per_mm),
            );
            let corners_scr = geo.corners().map(|p| {
                Pos2::new(page_rect.left() + p.0 * px_per_mm, page_rect.top() + p.1 * px_per_mm)
            });
            if let Some(tex) = doc.textures.get(&img.asset_name) {
                let uv = img
                    .crop_uv
                    .map(|u| Rect::from_min_max(Pos2::new(u[0], u[1]), Pos2::new(u[2], u[3])))
                    .unwrap_or_else(|| Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));
                if img.rotation_deg.abs() < 1e-3 {
                    page_painter.image(tex.id(), r, uv, Color32::WHITE);
                } else {
                    let mut mesh = egui::epaint::Mesh::with_texture(tex.id());
                    let uvs = [uv.left_top(), uv.right_top(), uv.right_bottom(), uv.left_bottom()];
                    for (pos_c, uv_c) in corners_scr.into_iter().zip(uvs) {
                        mesh.vertices.push(egui::epaint::Vertex {
                            pos: pos_c,
                            uv: uv_c,
                            color: Color32::WHITE,
                        });
                    }
                    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                    page_painter.add(EguiShape::mesh(mesh));
                }
            } else {
                let mut outline = corners_scr.to_vec();
                outline.push(corners_scr[0]);
                page_painter.add(EguiShape::line(outline, EguiStroke::new(1.0_f32, border_subtle())));
            }
            let hit_img = pointer_pos.is_some_and(|pos| {
                let mm = ((pos.x - page_rect.left()) / px_per_mm, (pos.y - page_rect.top()) / px_per_mm);
                geo.contains(mm)
            });
            if interactive_primary && hit_img {
                if response.double_clicked() {
                    double_clicked_image = Some((page_idx, img.id, img.latex_source.clone(), img.crop_uv));
                } else if response.clicked_by(egui::PointerButton::Primary)
                    && matches!(
                        app.tools.active_tool,
                        ActiveTool::Lasso | ActiveTool::PanHand | ActiveTool::Image | ActiveTool::TextBox
                    )
                    && doc.active_text_box_id.is_none()
                    && !textbox::consume_tb_dismissed(ctx)
                {
                    let (mn, mx) = geo.aabb();
                    clicked_image_select = Some((
                        page_idx,
                        img.id,
                        Aabb { min_x: mn.0, min_y: mn.1, max_x: mx.0, max_y: mx.1 },
                    ));
                }
            }
            let single_img_sel = doc.lasso.page_index == page_idx
                && doc.lasso.image_ids == [img.id]
                && doc.lasso.stroke_ids.is_empty()
                && doc.lasso.shape_ids.is_empty()
                && doc.lasso.text_ids.is_empty()
                && doc.lasso.sticky_ids.is_empty();
            if doc.lasso.page_index == page_idx && doc.lasso.image_ids.contains(&img.id) && !single_img_sel {
                let mut outline = corners_scr.to_vec();
                outline.push(corners_scr[0]);
                page_painter.add(EguiShape::line(outline, EguiStroke::new(2.0_f32, accent_color())));
            }
        }

        if app.tools.show_annotations {
        // Text box backgrounds sit beneath ink so handwriting stays crisp over them.
        for tb in &page.text_boxes {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, tb.layer_id) {
                continue;
            }
            if doc.active_text_box_id == Some(tb.id) {
                continue;
            }
            if let Some(bg) = tb.background {
                let fill = crate::engine::smoothing::ink_color(bg).to_egui();
                let r = Rect::from_min_size(
                    Pos2::new(page_rect.left() + tb.x * px_per_mm, page_rect.top() + tb.y * px_per_mm),
                    Vec2::new(tb.width * px_per_mm, tb.height * px_per_mm),
                );
                if tb.rotation_deg.abs() < 1e-3 {
                    page_painter.rect_filled(r, CornerRadius::same(4), fill);
                } else {
                    let corners: Vec<Pos2> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                        .iter()
                        .map(|(sx, sy)| {
                            let d = crate::model::boxes::rot((sx * r.width() * 0.5, sy * r.height() * 0.5), tb.rotation_deg);
                            Pos2::new(r.center().x + d.0, r.center().y + d.1)
                        })
                        .collect();
                    page_painter.add(EguiShape::convex_polygon(corners, fill, egui::Stroke::NONE));
                }
            }
        }

        let has_lasso_strokes = doc.lasso.page_index == page_idx && !doc.lasso.stroke_ids.is_empty();

        // Dense pages: draw the ink as cached tiles, plus any strokes added since as vectors.
        let layers_filtering = !doc.notebook.layers.is_empty()
            && (doc.notebook.focus_layer_id.is_some() || doc.notebook.layers.iter().any(|l| !l.visible));
        let ink_blocked = board
            || layers_filtering
            || app.audio.is_playing()
            || (doc.lasso.page_index == page_idx && !doc.lasso.stroke_ids.is_empty());
        let draw_res = app.ink_cache.draw(ctx, &page_painter, page, page_rect, vis, px_per_mm, page.theme == crate::model::document::PaperTheme::Dark, doc.notebook.revision, ink_blocked);
        let chunked_drew_all = matches!(draw_res, ink_layer::Drawn::Vector)
            && !board
            && !app.audio.is_playing();
        if chunked_drew_all {
            let selected_ids: Option<rustc_hash::FxHashSet<Uuid>> = has_lasso_strokes
                .then(|| doc.lasso.stroke_ids.iter().copied().collect());
            crate::engine::ink_chunks::draw_page_vector_pass(
                &page_painter,
                page.id,
                &page.strokes,
                &doc.notebook.layers,
                doc.notebook.focus_layer_id,
                page_rect.left_top(),
                px_per_mm,
                page.theme == crate::model::document::PaperTheme::Dark,
                &cull_aabb,
                selected_ids.as_ref(),
            );
        } else {
            match draw_res {
                ink_layer::Drawn::Tiles { tail_start } => {
                    if tail_start < page.strokes.len() {
                        vis_stroke_scratch.extend((tail_start..page.strokes.len()).filter(|i| page.strokes[*i].aabb.intersects(&cull_aabb)));
                    }
                }
                ink_layer::Drawn::Vector => {
                    if let Some(qt) = doc.quadtrees.get(page_idx).and_then(|q| q.as_ref()) {
                        qt.query(&cull_aabb, &mut vis_stroke_scratch);
                        vis_stroke_scratch.sort_unstable();
                        vis_stroke_scratch.dedup();
                    } else {
                        // Build quadtree on demand on the next frame; cull by AABB in O(n) right now without reallocating a quadtree mid-zoom.
                        vis_stroke_scratch.extend((0..page.strokes.len()).filter(|&i| page.strokes[i].aabb.intersects(&cull_aabb)));
                    }
                }
            }
        }
        let visible_stroke_indices = vis_stroke_scratch.as_slice();
        let use_lod = matches!(draw_res, ink_layer::Drawn::Vector)
            && !ink_blocked
            && px_per_mm < 2.2
            && visible_stroke_indices.len() >= 150;
        let selected_ids: Option<rustc_hash::FxHashSet<Uuid>> = (!visible_stroke_indices.is_empty() && has_lasso_strokes)
            .then(|| doc.lasso.stroke_ids.iter().copied().collect());

        // 4. HIGHLIGHTER UNDERLAY PASS (z_layer == 0, rendered BENEATH opaque ink!)
        for &si in visible_stroke_indices {
            if let Some(stroke) = page.strokes.get(si)
                && stroke.tool == PenTool::Highlighter
                && crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, stroke.layer_id)
            {
                let selected =
                    selected_ids.as_ref().is_some_and(|set| set.contains(&stroke.id));
                if use_lod && !selected {
                    crate::engine::smoothing::paint_stroke_lod(&page_painter, stroke, page_rect.left_top(), px_per_mm);
                } else {
                    paint_stroke(&page_painter, stroke, page_rect.left_top(), px_per_mm, selected);
                }
            }
        }

        // 5. OPAQUE PEN STROKES PASS (Fountain, Ballpoint, Brush, Pencil)
        let active_audio_pos = if app.audio.is_playing() {
            Some((app.audio.playing_clip_id(), app.audio.playback_position_ms()))
        } else {
            None
        };
        for &si in visible_stroke_indices {
            if let Some(stroke) = page.strokes.get(si)
                && stroke.tool != PenTool::Highlighter
                && crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, stroke.layer_id)
            {
                let selected =
                    selected_ids.as_ref().is_some_and(|set| set.contains(&stroke.id));
                let synced_glow = active_audio_pos
                    .and_then(|(cid, pos)| {
                        if cid == stroke.audio_clip_id
                            && let Some(off) = stroke.audio_offset_ms
                        {
                            Some(pos.abs_diff(off) < 1200)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(false);
                // While a recording plays, use the shared `smart_ink::replay_progress_at_ms` engine
                // so ink written later in the recording smoothly reveals as the playhead reaches it.
                let replay_alpha = active_audio_pos.and_then(|(cid_opt, pos)| {
                    let cid = cid_opt?;
                    if stroke.audio_clip_id == Some(cid) {
                        let frac = crate::engine::smart_ink::replay_progress_at_ms(stroke, cid, pos);
                        if frac < 0.99 {
                            let target_a = (48.0 + (f32::from(stroke.color.a) - 48.0).max(0.0) * frac)
                                .round()
                                .clamp(48.0, 255.0) as u8;
                            return Some(target_a);
                        }
                    }
                    None
                });
                if let Some(alpha) = replay_alpha {
                    let mut faint = stroke.clone();
                    faint.color = faint.color.with_alpha(alpha);
                    paint_stroke_uncached(&page_painter, &faint, page_rect.left_top(), px_per_mm, false);
                } else if use_lod && !(selected || synced_glow) {
                    crate::engine::smoothing::paint_stroke_lod(
                        &page_painter,
                        stroke,
                        page_rect.left_top(),
                        px_per_mm,
                    );
                } else {
                    paint_stroke(
                        &page_painter,
                        stroke,
                        page_rect.left_top(),
                        px_per_mm,
                        selected || synced_glow,
                    );
                }
            }
        }

        // 6. Geometric Vector Shapes
        for shape in &page.shapes {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, shape.layer_id) {
                continue;
            }
            let selected =
                doc.lasso.page_index == page_idx && doc.lasso.shape_ids.contains(&shape.id);
            // Shapes far off screen are not drawn (their handles and outline are within the margin).
            if !selected && !shape.aabb().intersects(&cull_aabb) {
                continue;
            }
            paint_vector_shape(&page_painter, shape, page_rect.left_top(), px_per_mm, selected);
        }

        // Alignment guides while a selection is being dragged.
        if doc.lasso.page_index == page_idx {
            let o = page_rect.left_top();
            for g in &doc.lasso_guides {
                let (a, b) = if g.vertical { ((g.at, g.from), (g.at, g.to)) } else { ((g.from, g.at), (g.to, g.at)) };
                page_painter.line_segment(
                    [Pos2::new(o.x + a.0 * px_per_mm, o.y + a.1 * px_per_mm), Pos2::new(o.x + b.0 * px_per_mm, o.y + b.1 * px_per_mm)],
                    egui::Stroke::new(1.0_f32, ACCENT_DANGER.gamma_multiply(0.85)),
                );
            }
        }

        // 7. Rich Text Boxes (display pass): stacked by z, rotated about their centre.
        let paint_tb = |tb: &TextBox| {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, tb.layer_id) {
                return;
            }
            if doc.active_text_box_id == Some(tb.id) {
                return;
            }
            let r = Rect::from_min_size(
                Pos2::new(page_rect.left() + tb.x * px_per_mm, page_rect.top() + tb.y * px_per_mm),
                Vec2::new(tb.width * px_per_mm, tb.height * px_per_mm),
            );
            let ink = crate::engine::smoothing::ink_color(tb.color).to_egui();
            if tb.rotation_deg.abs() < 1e-3 {
                let clip_p = page_painter.with_clip_rect(r.expand(2.0).intersect(page_painter.clip_rect()));
                textbox::paint_zoom_stable_textbox(ui, &clip_p, tb, r, px_per_mm, ink);
            } else {
                textbox::paint_zoom_stable_textbox(ui, &page_painter, tb, r, px_per_mm, ink);
            }
            if !tb.comments.is_empty() {
                let d = crate::model::boxes::rot((r.width() * 0.5 - 6.0, -r.height() * 0.5 + 6.0), tb.rotation_deg);
                page_painter.circle_filled(Pos2::new(r.center().x + d.0, r.center().y + d.1), (1.4 * px_per_mm).clamp(2.0, 5.0), accent_color());
            }
        };
        if page.text_boxes.len() <= 1 {
            if let Some(tb) = page.text_boxes.first() {
                paint_tb(tb);
            }
        } else {
            let mut order: Vec<&TextBox> = page.text_boxes.iter().collect();
            order.sort_by_key(|t| t.z);
            for tb in order {
                paint_tb(tb);
            }
        }

        // 8. Sticky Notes (display pass)
        let sn_pad = (1.6 * px_per_mm).max(0.5);
        for sn in &page.sticky_notes {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, sn.layer_id) {
                continue;
            }
            let is_editing = doc.active_sticky_id == Some(sn.id);
            if !is_editing {
                let r = Rect::from_min_size(
                    Pos2::new(
                        page_rect.left() + sn.x * px_per_mm,
                        page_rect.top() + sn.y * px_per_mm,
                    ),
                    Vec2::new(sn.width * px_per_mm, sn.height * px_per_mm),
                );
                page_painter.rect_filled(
                    r.translate(Vec2::new(1.5, 2.5)),
                    CornerRadius::same(4),
                    Color32::from_black_alpha(55),
                );
                page_painter.rect_filled(r, CornerRadius::same(4), sn.color.to_egui());
                let font_px = (10.5 * 0.3527 * px_per_mm).clamp(1.5, 96.0);
                let sn_col = Color32::from_rgb(32, 32, 38);
                let sn_clip = page_painter.with_clip_rect(r.intersect(page_painter.clip_rect()));
                let mut body_top = r.top() + sn_pad;
                if !sn.title.trim().is_empty() {
                    let title_px = (font_px * 1.05).clamp(2.0, 96.0);
                    let t_galley = ui.fonts(|f| {
                        f.layout(
                            sn.title.clone(),
                            FontId::new(title_px, semibold_family()),
                            sn_col,
                            (r.width() - 2.0 * sn_pad).max(1.0),
                        )
                    });
                    let th = t_galley.size().y;
                    sn_clip.galley(Pos2::new(r.left() + sn_pad, body_top), t_galley, sn_col);
                    body_top += th + (1.0 * px_per_mm).max(2.0);
                    sn_clip.hline(
                        (r.left() + sn_pad)..=(r.right() - sn_pad),
                        body_top - 1.0,
                        EguiStroke::new(0.8_f32, sn_col.gamma_multiply(0.22)),
                    );
                }
                let galley = ui.fonts(|f| {
                    f.layout(
                        sn.text.clone(),
                        FontId::proportional(font_px),
                        sn_col,
                        (r.width() - 2.0 * sn_pad).max(1.0),
                    )
                });
                sn_clip.galley(
                    Pos2::new(r.left() + sn_pad, body_top),
                    galley,
                    sn_col,
                );
                if !sn.comments.is_empty() {
                    page_painter.circle_filled(
                        Pos2::new(r.right() - (2.0 * px_per_mm).clamp(2.5, 7.0), r.bottom() - (2.0 * px_per_mm).clamp(2.5, 7.0)),
                        (1.6 * px_per_mm).clamp(2.0, 6.0),
                        Color32::from_rgb(40, 88, 165),
                    );
                }
            }
        }

        // 9. Study Occlusion Tape Strips
        for strip in &page.tape_strips {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, strip.layer_id) {
                continue;
            }
            if strip.points.len() < 2 {
                continue;
            }
            let pts: Vec<Pos2> = strip
                .points
                .iter()
                .map(|&(x, y)| Pos2::new(page_rect.left() + x * px_per_mm, page_rect.top() + y * px_per_mm))
                .collect();
            let w_px = (strip.width_mm * px_per_mm).max(1.0);
            if strip.revealed {
                // Translucent ghost outline when revealed
                let ghost = strip.color.with_alpha(55).to_egui();
                page_painter.add(EguiShape::line(pts, EguiStroke::new(w_px, ghost)));
            } else {
                // Opaque removable occlusion strip
                page_painter.add(EguiShape::line(
                    pts,
                    EguiStroke::new(w_px, strip.color.to_egui()),
                ));
            }
        }
        } // end show_annotations

        super::selection_tools::paint_page_markups_and_links(
            &page_painter,
            page_idx,
            page,
            (&doc.notebook.layers, doc.notebook.focus_layer_id),
            (page_rect, px_per_mm),
            app,
        );

        // The marks stay after the search panel is closed, until the query is cleared: you can read the page.
        if !doc.doc_search_query.is_empty() && !doc.doc_search_hits.is_empty() {
            let ac = accent_color();
            let focus_pulse = super::super::motion::spring_to(
                ctx,
                egui::Id::new(("search_hit_pop", doc.notebook.id, doc.doc_search_idx)),
                1.0,
                0.24,
                0.68,
            );
            for (hi, hit) in doc.doc_search_hits.iter().enumerate() {
                if hit.page_index != page_idx {
                    continue;
                }
                if let Some([x0, y0, x1, y1]) = hit.rect_mm {
                    let hr = Rect::from_min_max(
                        Pos2::new(page_rect.left() + x0 * px_per_mm, page_rect.top() + y0 * px_per_mm),
                        Pos2::new(page_rect.left() + x1 * px_per_mm, page_rect.top() + y1 * px_per_mm),
                    )
                    .expand(1.5);
                    let active = hi == doc.doc_search_idx;
                    if active {
                        let pop_r = hr.expand(1.0 + 1.5 * focus_pulse);
                        page_painter.rect_filled(pop_r, CornerRadius::same(4), ac.gamma_multiply(0.32));
                        page_painter.rect_stroke(pop_r, CornerRadius::same(4), EguiStroke::new(2.2_f32, ac), egui::StrokeKind::Outside);
                    } else {
                        page_painter.rect_filled(hr, CornerRadius::same(4), ac.gamma_multiply(0.18));
                        page_painter.rect_stroke(hr, CornerRadius::same(4), EguiStroke::new(1.1_f32, ac.gamma_multiply(0.65)), egui::StrokeKind::Outside);
                    }
                }
            }
        }

        // 10. Live In-Progress Stroke / Shape / Tape Preview
        if let Some(cap) = &app.active_capture
            && cap.page_index == page_idx
        {
            if let Some(snapped) = &cap.snapped_shape {
                paint_vector_shape(&page_painter, snapped, page_rect.left_top(), px_per_mm, true);
            } else if app.tools.active_tool == ActiveTool::Shapes
                && cap.samples.len() >= 2
                && let (Some(&first), Some(&last)) = (cap.samples.first(), cap.samples.last())
            {
                let preview_shape = if app.tools.shape_kind == ShapeKind::Connector {
                    crate::model::connectors::preview(page, (first.x, first.y), (last.x, last.y), app.tools.connector_route, app.tools.connector_heads, app.tools.active_pen_color(), app.tools.active_pen_width())
                } else {
                    make_shape_from_drag(
                        app.tools.shape_kind,
                        (first.x, first.y),
                        (last.x, last.y),
                        app.tools.active_pen_color(),
                        app.tools.shape_fill,
                        app.tools.active_pen_width(),
                    )
                };
                paint_vector_shape(&page_painter, &preview_shape, page_rect.left_top(), px_per_mm, false);
            } else if app.tools.active_tool == ActiveTool::Tape && cap.samples.len() >= 2 {
                let pts: Vec<Pos2> = cap
                    .samples
                    .iter()
                    .map(|s| Pos2::new(page_rect.left() + s.x * px_per_mm, page_rect.top() + s.y * px_per_mm))
                    .collect();
                page_painter.add(EguiShape::line(
                    pts,
                    EguiStroke::new(
                        (app.tools.tape_width_mm * px_per_mm).max(1.0),
                        app.tools.tape_color.to_egui(),
                    ),
                ));
            } else if !cap.samples.is_empty() {
                let (tool, color, width) = if app.tools.active_tool == ActiveTool::Highlighter {
                    (
                        PenTool::Highlighter,
                        app.tools.active_hl_color(),
                        app.tools.active_hl_width(),
                    )
                } else {
                    (
                        app.tools.pen_profile,
                        app.tools.active_pen_color(),
                        app.tools.active_pen_width(),
                    )
                };
                // Zero-clone real-time handwriting preview: pass `&cap.samples` directly plus
                // one optional predicted nib sample so ink sits instantaneously under the stylus.
                let predicted = if app.pen.in_contact
                    && let Some(pred) = app.pen.predicted()
                    && let Some(last) = cap.samples.last().copied()
                {
                    let (px, py) = ((pred.x - page_rect.left()) / px_per_mm, (pred.y - page_rect.top()) / px_per_mm);
                    let (pdx, pdy) = (px - last.x, py - last.y);
                    (pdx * pdx + pdy * pdy > 0.0025).then_some(
                        crate::model::ink::StrokeSample {
                            x: px,
                            y: py,
                            timestamp_ms: last.timestamp_ms + app.pen.cfg.predict_ms as u64,
                            ..last
                        },
                    )
                } else {
                    None
                };
                let _t = crate::perf::scope(crate::perf::Metric::LivePreview);
                let crate::ui::state::BrushChoice::Builtin(pencil_grade) = app.tools.brush_choice;
                let brush_id = (tool == PenTool::Pencil && app.tools.procreate_pen)
                    .then_some(app.tools.procreate_brush)
                    .flatten()
                    .filter(|id| crate::model::brushes::contains(*id));
                crate::engine::smoothing::paint_live_samples_fast(
                    &page_painter,
                    &cap.samples,
                    predicted,
                    tool,
                    color,
                    width,
                    pencil_grade,
                    brush_id,
                    page_rect.left_top(),
                    px_per_mm,
                );
            }
        }

        // 11. Active Lasso Polygon & Bounding Box
        if !doc.lasso_polygon.is_empty() && doc.active_page == page_idx {
            let pts: Vec<Pos2> = doc
                .lasso_polygon
                .iter()
                .map(|&(x, y)| Pos2::new(page_rect.left() + x * px_per_mm, page_rect.top() + y * px_per_mm))
                .collect();
            page_painter.add(EguiShape::line(pts, EguiStroke::new(1.6_f32, accent_color())));
        }
        // A single selected text box, sticky note, or image has its own dedicated handles instead.
        let single_text = doc.lasso.text_ids.len() == 1 && doc.lasso.stroke_ids.is_empty() && doc.lasso.shape_ids.is_empty() && doc.lasso.sticky_ids.is_empty() && doc.lasso.image_ids.is_empty();
        let single_sticky = doc.lasso.sticky_ids.len() == 1 && doc.lasso.stroke_ids.is_empty() && doc.lasso.shape_ids.is_empty() && doc.lasso.text_ids.is_empty() && doc.lasso.image_ids.is_empty();
        let single_image = doc.lasso.image_ids.len() == 1 && doc.lasso.stroke_ids.is_empty() && doc.lasso.shape_ids.is_empty() && doc.lasso.text_ids.is_empty() && doc.lasso.sticky_ids.is_empty();
        if doc.lasso.page_index == page_idx
            && !single_text
            && !single_sticky
            && !single_image
            && let Some(bounds) = doc.lasso.bounds
        {
            let b_rect = Rect::from_min_max(
                Pos2::new(
                    page_rect.left() + bounds.min_x * px_per_mm,
                    page_rect.top() + bounds.min_y * px_per_mm,
                ),
                Pos2::new(
                    page_rect.left() + bounds.max_x * px_per_mm,
                    page_rect.top() + bounds.max_y * px_per_mm,
                ),
            );
            page_painter.rect_stroke(
                b_rect.expand(4.0),
                CornerRadius::same(4),
                EguiStroke::new(1.8_f32, accent_color()),
                egui::StrokeKind::Outside,
            );
            // Corner handles
            for corner in [
                b_rect.left_top(),
                b_rect.right_top(),
                b_rect.left_bottom(),
                b_rect.right_bottom(),
            ] {
                page_painter.circle_filled(corner, 5.0, Color32::WHITE);
                page_painter.circle_stroke(corner, 5.0, EguiStroke::new(1.6_f32, accent_color()));
            }
        }

        // 12. Zoom Window Viewfinder Frame overlay on main page
        if app.zoom_window.open && app.zoom_window.page_index == page_idx && !app.presentation_mode {
            let z = &app.zoom_window;
            let zr = Rect::from_min_size(
                Pos2::new(
                    page_rect.left() + z.box_x_mm * px_per_mm,
                    page_rect.top() + z.box_y_mm * px_per_mm,
                ),
                Vec2::new(z.box_w_mm * px_per_mm, z.box_h_mm * px_per_mm),
            );
            page_painter.rect_filled(
                zr,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(10, 132, 255, 26),
            );
            page_painter.rect_stroke(
                zr,
                CornerRadius::same(4),
                EguiStroke::new(2.0_f32, accent_color()),
                egui::StrokeKind::Outside,
            );
        }

        // 13b. Graphical Music Staves & Chemistry Molecule Diagrams (C022/G047)
        for obj in &page.canvas_notations {
            if !crate::model::layers::is_layer_visible(&doc.notebook.layers, doc.notebook.focus_layer_id, obj.layer_id) {
                continue;
            }
            let r = Rect::from_min_size(
                Pos2::new(page_rect.left() + obj.x * px_per_mm, page_rect.top() + obj.y * px_per_mm),
                Vec2::new(obj.width * px_per_mm, obj.height * px_per_mm),
            );
            page_painter.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 232));
            page_painter.rect_stroke(r, 6.0, EguiStroke::new(1.0_f32, border_subtle()), egui::StrokeKind::Inside);
            let obj_painter = page_painter.with_clip_rect(r.intersect(page_painter.clip_rect()));
            match &obj.kind {
                crate::model::document::CanvasNotationKind::MusicStaff(staff) => {
                    let ink = Color32::from_rgb(28, 28, 32);
                    let pad_x = (r.width() * 0.06).max(2.0);
                    let line_gap = (r.height() * 0.11).clamp(1.5, 14.0);
                    let top_line = r.center().y - line_gap * 2.0;
                    let stroke_w = (line_gap * 0.16).clamp(0.6, 1.4);
                    for i in 0..5 {
                        let y = top_line + i as f32 * line_gap;
                        obj_painter.line_segment(
                            [Pos2::new(r.left() + pad_x, y), Pos2::new(r.right() - pad_x, y)],
                            EguiStroke::new(stroke_w, ink),
                        );
                    }
                    let clef_txt = match staff.clef {
                        crate::engine::notation::Clef::Treble => "𝄞",
                        crate::engine::notation::Clef::Bass => "𝄢",
                        crate::engine::notation::Clef::Alto => "𝄡",
                    };
                    obj_painter.text(
                        Pos2::new(r.left() + pad_x + (3.0 * px_per_mm).max(2.0), top_line + line_gap * 2.0),
                        Align2::CENTER_CENTER,
                        clef_txt,
                        FontId::proportional((line_gap * 3.2).clamp(4.0, 36.0)),
                        ink,
                    );
                    let n_notes = staff.notes.len().max(1) as f32;
                    let lead_x = (8.0 * px_per_mm).max(4.0);
                    let usable_w = (r.width() - pad_x * 2.0 - lead_x).max(4.0);
                    for (ni, note) in staff.notes.iter().enumerate() {
                        let nx = r.left() + pad_x + lead_x + ((ni as f32 + 0.5) / n_notes) * usable_w;
                        let diatonic = match note.step {
                            crate::engine::notation::PitchStep::C => 0,
                            crate::engine::notation::PitchStep::D => 1,
                            crate::engine::notation::PitchStep::E => 2,
                            crate::engine::notation::PitchStep::F => 3,
                            crate::engine::notation::PitchStep::G => 4,
                            crate::engine::notation::PitchStep::A => 5,
                            crate::engine::notation::PitchStep::B => 6,
                        } + i32::from(note.octave) * 7;
                        // E4 (diatonic 30) sits on bottom line (top_line + 4 * line_gap)
                        let steps_above_e4 = (diatonic - 30) as f32;
                        let ny = (top_line + 4.0 * line_gap) - steps_above_e4 * (line_gap * 0.5);
                        let nr = (line_gap * 0.42).clamp(1.2, 6.0);
                        let hollow = matches!(
                            note.duration,
                            crate::engine::notation::NoteDuration::Whole | crate::engine::notation::NoteDuration::Half
                        );
                        if hollow {
                            obj_painter.circle_stroke(Pos2::new(nx, ny), nr, EguiStroke::new((stroke_w * 1.4).max(0.8), ink));
                        } else {
                            obj_painter.circle_filled(Pos2::new(nx, ny), nr, ink);
                        }
                        if note.duration != crate::engine::notation::NoteDuration::Whole {
                            obj_painter.line_segment(
                                [Pos2::new(nx + nr, ny), Pos2::new(nx + nr, ny - line_gap * 2.8)],
                                EguiStroke::new(stroke_w * 1.2, ink),
                            );
                        }
                        if note.alter != 0 {
                            let acc = if note.alter > 0 { "♯" } else { "♭" };
                            obj_painter.text(
                                Pos2::new(nx - nr * 2.0, ny),
                                Align2::CENTER_CENTER,
                                acc,
                                FontId::proportional((line_gap * 1.3).clamp(3.0, 18.0)),
                                ink,
                            );
                        }
                    }
                }
                crate::model::document::CanvasNotationKind::ChemMolecule { title, atoms, bonds } => {
                    let ink = Color32::from_rgb(28, 32, 42);
                    obj_painter.text(
                        Pos2::new(r.left() + (2.0 * px_per_mm).max(1.5), r.top() + (2.0 * px_per_mm).max(1.5)),
                        Align2::LEFT_TOP,
                        title,
                        FontId::proportional((3.0 * px_per_mm).clamp(2.0, 18.0)),
                        text_muted(),
                    );
                    let pos_of = |a: &crate::model::document::ChemAtomNode| {
                        Pos2::new(r.left() + r.width() * a.nx, r.top() + r.height() * a.ny)
                    };
                    let bond_off = (0.65 * px_per_mm).clamp(0.8, 3.0);
                    let bond_w = (0.4 * px_per_mm).clamp(0.7, 1.8);
                    for bond in bonds {
                        if let (Some(a), Some(b)) = (atoms.get(bond.a), atoms.get(bond.b)) {
                            let (pa, pb) = (pos_of(a), pos_of(b));
                            let dir = pb - pa;
                            let len = dir.length().max(1.0);
                            let perp = Vec2::new(-dir.y / len, dir.x / len) * bond_off;
                            match bond.order {
                                2 => {
                                    obj_painter.line_segment([pa + perp, pb + perp], EguiStroke::new(bond_w, ink));
                                    obj_painter.line_segment([pa - perp, pb - perp], EguiStroke::new(bond_w, ink));
                                }
                                3 => {
                                    obj_painter.line_segment([pa, pb], EguiStroke::new(bond_w * 0.9, ink));
                                    obj_painter.line_segment([pa + perp * 1.4, pb + perp * 1.4], EguiStroke::new(bond_w * 0.9, ink));
                                    obj_painter.line_segment([pa - perp * 1.4, pb - perp * 1.4], EguiStroke::new(bond_w * 0.9, ink));
                                }
                                _ => {
                                    obj_painter.line_segment([pa, pb], EguiStroke::new(bond_w, ink));
                                }
                            }
                        }
                    }
                    let atom_r = (2.6 * px_per_mm).clamp(2.5, 12.0);
                    let atom_font = (3.3 * px_per_mm).clamp(2.5, 16.0);
                    for atom in atoms {
                        let p = pos_of(atom);
                        obj_painter.circle_filled(p, atom_r, Color32::WHITE);
                        obj_painter.text(p, Align2::CENTER_CENTER, &atom.symbol, FontId::proportional(atom_font), ink);
                    }
                }
            }
        }

        // 13c. Interactive Smart Paper Form Fields (C023/G048)
        for sf in &page.smart_fields {
            let r = Rect::from_min_size(
                Pos2::new(page_rect.left() + sf.x * px_per_mm, page_rect.top() + sf.y * px_per_mm),
                Vec2::new(sf.width * px_per_mm, sf.height * px_per_mm),
            );
            page_painter.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(245, 247, 252, 225));
            page_painter.rect_stroke(r, 6.0, EguiStroke::new(1.0_f32, accent_color().gamma_multiply(0.6)), egui::StrokeKind::Inside);
            let txt = match &sf.kind {
                crate::model::document::SmartFieldKind::Checkbox { checked } => {
                    format!("{} {}", if *checked { "☑" } else { "☐" }, sf.label)
                }
                crate::model::document::SmartFieldKind::TextInput { value } => {
                    if value.is_empty() { format!("{}: ___", sf.label) } else { format!("{}: {value}", sf.label) }
                }
                crate::model::document::SmartFieldKind::DateField { iso_date } => {
                    format!("📅 {}: {}", sf.label, iso_date)
                }
                crate::model::document::SmartFieldKind::StudyTimer { target_secs, elapsed_secs, running } => {
                    let rem = target_secs.saturating_sub(*elapsed_secs);
                    format!("{} {}: {:02}:{:02}", if *running { "⏱" } else { "⏸" }, sf.label, rem / 60, rem % 60)
                }
            };
            let sf_clip = page_painter.with_clip_rect(r.intersect(page_painter.clip_rect()));
            sf_clip.text(
                Pos2::new(r.left() + (2.0 * px_per_mm).max(1.5), r.center().y),
                Align2::LEFT_CENTER,
                txt,
                FontId::proportional((3.2 * px_per_mm).clamp(2.0, 20.0)),
                Color32::from_rgb(28, 30, 38),
            );
            if interactive_primary
                && response.clicked_by(egui::PointerButton::Primary)
                && pointer_pos.is_some_and(|p| r.contains(p))
            {
                clicked_smart_field = Some((page_idx, sf.id));
            }
        }

        // 13. Interactive Straightedge Ruler & Protractor overlays
        if app.ruler.visible && doc.active_page == page_idx {
            paint_ruler(&page_painter, &app.ruler, page_rect.left_top(), px_per_mm);
        }
        if app.tools.show_annotations {
            super::measurement_tools::paint_measurements(&page_painter, &doc.notebook, page, page_idx, page_rect, px_per_mm, app);
        }
        super::document_tools::paint_watermarks(&page_painter, page, page_rect, px_per_mm, true);
        super::document_tools::paint_redactions(&page_painter, page, page_idx, page_rect, px_per_mm, app);
        if doc.active_page == page_idx {
            if app.protractor.visible {
                super::measurement_tools::paint_protractor(&page_painter, &app.protractor, page_rect.left_top(), px_per_mm);
            }
            super::measurement_tools::paint_snap_reticle(&page_painter, app.last_snap, page_rect.left_top(), px_per_mm);
        }

        // 14. Laser Pointer Trail (configurable fade & Standard / WhiteburnGlow style)
        paint_laser_trail_styled(
            &page_painter,
            &app.laser_trail,
            page_idx,
            page_rect.left_top(),
            px_per_mm,
            (app.tools.laser_mode, app.tools.laser_color.to_egui(), app.tools.laser_style),
            app.tools.laser_fade_secs,
        );

        // Eraser / Pen visual cursor reticle
        if interactive_primary
            && app.tools.active_tool == ActiveTool::Eraser
            && let Some(pos) = pointer_pos
            && vis.contains(pos)
        {
            let rad_px = (app.tools.active_eraser_radius() * px_per_mm).max(4.0);
            page_painter.circle_stroke(
                pos,
                rad_px,
                EguiStroke::new(1.5_f32, Color32::from_rgb(235, 86, 78)),
            );
        } else if interactive_primary
            && app.tools.show_hover_preview
            && matches!(app.tools.active_tool, ActiveTool::Pen | ActiveTool::Highlighter | ActiveTool::Shapes)
            && let Some(pos) = pointer_pos
            && vis.contains(pos)
        {
            use crate::ui::state::PenCursorStyle as C;
            let (w_mm, col) = if app.tools.active_tool == ActiveTool::Highlighter {
                (app.tools.active_hl_width(), app.tools.active_hl_color().to_egui())
            } else {
                (app.tools.active_pen_width(), app.tools.active_pen_color().to_egui())
            };
            let ink_col = col.gamma_multiply(0.85);
            match app.tools.pen_cursor_style {
                C::Circle => {
                    let r = (w_mm * 0.5 * px_per_mm).clamp(2.5, 28.0);
                    page_painter.circle_stroke(pos, r + 0.8, EguiStroke::new(1.0_f32, Color32::WHITE.gamma_multiply(0.55)));
                    page_painter.circle_stroke(pos, r, EguiStroke::new(1.2_f32, ink_col));
                }
                C::Dot => {
                    let r = (w_mm * 0.5 * px_per_mm).clamp(2.0, 12.0);
                    page_painter.circle_filled(pos, r, ink_col);
                }
                C::Crosshair => {
                    let arm = 5.5_f32;
                    let stroke = EguiStroke::new(1.2_f32, ink_col);
                    page_painter.line_segment([Pos2::new(pos.x - arm, pos.y), Pos2::new(pos.x + arm, pos.y)], stroke);
                    page_painter.line_segment([Pos2::new(pos.x, pos.y - arm), Pos2::new(pos.x, pos.y + arm)], stroke);
                }
                C::System => {}
            }
        }

        // Check click on Occlusion Tape strip or Audio-Synced Stroke
        if interactive_primary && response.clicked()
            && let Some(pos) = pointer_pos
            && vis.contains(pos)
        {
            let x_mm = (pos.x - page_rect.left()) / px_per_mm;
            let y_mm = (pos.y - page_rect.top()) / px_per_mm;

            // Tap occlusion tape to reveal/hide unless currently drawing with Tape tool
            for strip in &page.tape_strips {
                if strip.contains_point(x_mm, y_mm) {
                    clicked_tape_toggle = Some((page_idx, strip.id));
                    break;
                }
            }

            // Tap custom page/external hyperlink (triggers page jump or external-URL confirmation)
            if clicked_tape_toggle.is_none()
                && app.tools.active_tool != ActiveTool::Hyperlink
            {
                for hl in &page.hyperlinks {
                    if x_mm >= hl.rect_mm[0] && x_mm <= hl.rect_mm[2] && y_mm >= hl.rect_mm[1] && y_mm <= hl.rect_mm[3] {
                        clicked_hyperlink = Some(hl.target.clone());
                        break;
                    }
                }
            }

            // Tap audio-synced stroke while audio playback is active (or Alt+click) via shared Smart Ink engine.
            if app.audio.playing_clip_id().is_some() || alt_held {
                clicked_audio_stroke = crate::engine::smart_ink::stroke_audio_target(&page.strokes, (x_mm, y_mm), 3.5);
            }
        }
    }

    crate::engine::smoothing::set_dark_ink(false);

    if interactive_primary
        && (app.compass.active || app.set_square.active)
        && let Some(active_p) = app.open_docs.get(tab_idx).map(|d| d.active_page)
        && let Some((_, active_rect)) = page_rects.iter().find(|(pi, _)| *pi == active_p)
    {
        super::instruments::show_drafting_instruments(ui, app, tab_idx, active_p, *active_rect, px_per_mm);
    }

    // Apply clicked custom Hyperlink (internal page jump OR mandatory security confirmation for external URL)
    if let Some(target) = clicked_hyperlink {
        match target {
            crate::model::ink::HyperlinkTarget::Page(target_p) => {
                if let Some(doc) = app.open_docs.get_mut(tab_idx) {
                    let max_p = doc.notebook.pages.len().saturating_sub(1);
                    doc.go_to_page(target_p.min(max_p));
                }
            }
            crate::model::ink::HyperlinkTarget::ExternalUrl(url) => {
                app.pending_external_url = Some(url);
            }
        }
    }

    // Single-clicked image selects it so rotate / maximize / minimize / scale handles appear immediately.
    if let Some((p_idx, img_id, bounds)) = clicked_image_select
        && double_clicked_image.is_none()
        && let Some(doc) = app.open_docs.get_mut(tab_idx)
    {
        doc.active_text_box_id = None;
        doc.active_sticky_id = None;
        doc.lasso = crate::engine::lasso::LassoSelection {
            page_index: p_idx,
            image_ids: vec![img_id],
            bounds: Some(bounds),
            ..Default::default()
        };
    }

    // Double-clicked image opens LaTeX re-editor (if generated equation) or interactive UV Cropper
    if let Some((p_idx, img_id, latex_src, cur_uv)) = double_clicked_image {
        if let Some(src) = latex_src {
            app.latex_input = src;
            app.latex_error = None;
            app.editing_latex_image = Some((p_idx, img_id));
            app.show_latex_modal = true;
        } else {
            app.crop_image_target = Some((p_idx, img_id, cur_uv.unwrap_or([0.0, 0.0, 1.0, 1.0])));
        }
    }

    // Apply clicked PDF internal hyperlink jump!
    if let Some(target_p) = clicked_pdf_link_target {
        let jumped = app.open_docs.get_mut(tab_idx).map(|doc| {
            let max_p = doc.notebook.pages.len().saturating_sub(1);
            doc.go_to_page(target_p.min(max_p));
            doc.active_page + 1
        });
        if let Some(p_num) = jumped {
            app.notify(format!("Jumped to Page {p_num}"));
        }
    }

    // Toggle clicked Interactive Smart Paper Field (Checkbox or StudyTimer) (C023)
    if let Some((p_idx, fid)) = clicked_smart_field
        && let Some(doc) = app.open_docs.get_mut(tab_idx)
        && let Some(sf) = doc.notebook.pages.get_mut(p_idx).and_then(|p| p.smart_fields.iter_mut().find(|f| f.id == fid))
    {
        match &mut sf.kind {
            crate::model::document::SmartFieldKind::Checkbox { checked } => *checked = !*checked,
            crate::model::document::SmartFieldKind::StudyTimer { running, .. } => *running = !*running,
            _ => {}
        }
        doc.notebook.touch();
        doc.dirty = true;
    }

    // Apply clicked Occlusion Tape reveal toggle
    if let Some((p_idx, strip_id)) = clicked_tape_toggle
        && app.tools.active_tool != ActiveTool::Tape
        && let Some(doc) = app.open_docs.get_mut(tab_idx)
        && let Some(strip) = doc.notebook.pages[p_idx]
            .tape_strips
            .iter_mut()
            .find(|s| s.id == strip_id)
    {
        strip.revealed = !strip.revealed;
        doc.dirty = true;
    }

    // Apply Audio-Synced Ink seek when tapping a synced stroke!
    if let Some((clip_id, offset_ms)) = clicked_audio_stroke {
        if app.audio.playing_clip_id() == Some(clip_id) {
            app.audio.seek_ms(offset_ms);
            app.notify(format!("Jumped audio to {:.1}s", offset_ms as f32 / 1000.0));
        } else if let Some(asset_name) = app.open_docs[tab_idx]
            .notebook
            .audio_clips
            .iter()
            .find(|c| c.id == clip_id)
            .map(|c| c.asset_name.clone())
            && let Some(bytes) = app.open_docs[tab_idx].assets.files.get(&asset_name).cloned()
        {
            match app.audio.play_wav_bytes(clip_id, &bytes, offset_ms) {
                Ok(()) => app.notify(format!("Playing synced audio at {:.1}s", offset_ms as f32 / 1000.0)),
                Err(e) => app.notify(e),
            }
        }
    }

    // Prune laser points older than configured fade duration
    let now = Instant::now();
    let max_fade = app.tools.laser_fade_secs.clamp(0.4, 6.0);
    app.laser_trail
        .retain(|pt| now.duration_since(pt.time).as_secs_f32() < max_fade);
    if !app.laser_trail.is_empty() {
        ctx.request_repaint();
    }

    // Render inline editors for active TextBox or StickyNote + Lasso Floating Action Menu
    if interactive_primary {
        show_active_textbox_and_sticky_editors(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_lasso_floating_menu(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_shape_handles(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_stroke_control_nodes(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_interactive_smart_ink_overlays(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_textbox_handles(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_sticky_handles(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_image_handles(ctx, app, tab_idx, &page_rects, px_per_mm);
        show_math_inline(ctx, app, tab_idx, &page_rects, px_per_mm);
    }
    vis_stroke_scratch.clear();
    if vis_stroke_scratch.capacity() > 16_384 {
        vis_stroke_scratch.shrink_to(4096);
    }
    VIS_SCRATCH.with(|c| *c.borrow_mut() = vis_stroke_scratch);
    page_rects.clear();
    if page_rects.capacity() > 4096 {
        page_rects.shrink_to(1024);
    }
    PAGE_RECTS_SCRATCH.with(|c| *c.borrow_mut() = page_rects);
}

#[cfg(test)]
mod virtual_layout_tests {
    use super::*;
    use crate::model::document::{Page, PageLayoutMode, PaperSize, PaperTemplate, PaperTheme};

    #[test]
    fn virtual_page_layout_matches_naive_rects_and_culls_500_pages() {
        let pages: Vec<Page> = (0..500)
            .map(|_| Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White))
            .collect();
        let mut vlayout = VirtualPageLayout::default();
        let px_per_mm = BASE_PX_PER_MM;
        vlayout.ensure(&pages, 1, 0, PageLayoutMode::default(), px_per_mm);

        let viewport = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(1280.0, 800.0));
        let top_margin = 48.0;
        let pan_y = -45_000.0;
        let mut out = Vec::new();
        vlayout.visible_page_rects(viewport, top_margin, 0.0, pan_y, 800.0, &mut out);

        assert!(!out.is_empty());
        assert!(out.len() <= 10, "expected culled virtualized slice, got {} pages", out.len());

        // Verify exact geometry match against naive full-document vertical accumulation.
        let mut expected_y = viewport.top() + top_margin + pan_y;
        for (idx, p) in pages.iter().enumerate() {
            let (w_mm, h_mm) = p.effective_dimensions_mm();
            let w_px = w_mm * px_per_mm;
            let h_px = h_mm * px_per_mm;
            if let Some((_, got_rect)) = out.iter().find(|(i, _)| *i == idx) {
                let expected_x = viewport.center().x - w_px * 0.5;
                assert!((got_rect.left() - expected_x).abs() < 0.01);
                assert!((got_rect.top() - expected_y).abs() < 0.01);
                assert!((got_rect.width() - w_px).abs() < 0.01);
                assert!((got_rect.height() - h_px).abs() < 0.01);
            }
            expected_y += h_px + PAGE_GAP_PX;
        }
    }
}
