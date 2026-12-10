//! Native NoteSysIcons 24x24 vector renderer & Morphicons Procrustes spring morphing.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Color32, Id, Painter, Pos2, Rect, Stroke, epaint::PathShape};
use notesys_design_system::morph_icon::{
    MorphPlan, MorphSpring, PolySubpath, Pt, Sampled, SpringPreset, interp_polar,
    resample_svg_paths, snapshot_sampled,
};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use super::notesys_icons_catalog::{IconProfileStyle, NoteSysIconDef, by_id};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NoteSysIconProfile {
    pub style: IconProfileStyle,
    pub stroke_weight: f32,
    pub tone_opacity: f32,
}

impl Default for NoteSysIconProfile {
    fn default() -> Self {
        Self {
            style: IconProfileStyle::Outline,
            stroke_weight: 1.65,
            tone_opacity: 0.26,
        }
    }
}

impl NoteSysIconProfile {
    pub fn export_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn import_json(raw: &str) -> Result<Self, serde_json::Error> {
        let mut p: Self = serde_json::from_str(raw)?;
        p.stroke_weight = p.stroke_weight.clamp(1.2, 2.7);
        p.tone_opacity = p.tone_opacity.clamp(0.05, 1.0);
        Ok(p)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LayerKind {
    Ink,
    Tint,
    Fill,
}

thread_local! {
    static PATH_CACHE: RefCell<FxHashMap<(&'static str, LayerKind), Rc<Vec<PolySubpath>>>> = RefCell::new(FxHashMap::default());
    static SAMPLED_CACHE: RefCell<FxHashMap<&'static str, Rc<Vec<Sampled>>>> = RefCell::new(FxHashMap::default());
    static PLAN_CACHE: RefCell<FxHashMap<(&'static str, &'static str), Rc<MorphPlan>>> = RefCell::new(FxHashMap::default());
    static SPRING_STATE: RefCell<FxHashMap<(Id, &'static str, &'static str), MorphAnimEntry>> = RefCell::new(FxHashMap::default());
    static MORPH_BUFS: RefCell<Vec<Vec<f64>>> = RefCell::new(Vec::new());
    static POS_SCRATCH: RefCell<Vec<Pos2>> = RefCell::new(Vec::with_capacity(64));
}

const MORPH_SAMPLE_COUNT: usize = 64;

struct MorphAnimEntry {
    active: bool,
    last_time: f64,
    spring: MorphSpring,
    active_plan: Option<Rc<MorphPlan>>,
}

fn transform_subpaths(paths: &[&str], tx: f32, ty: f32, sc: f32) -> Vec<PolySubpath> {
    let sampled = resample_svg_paths(paths, tx, ty, sc, 32);
    sampled
        .into_iter()
        .map(|s| PolySubpath {
            pts: s
                .pts
                .chunks_exact(2)
                .map(|c| Pt::new(c[0] as f32, c[1] as f32))
                .collect(),
            closed: s.closed,
        })
        .collect()
}

fn cached_sampled_ink(icon_id: &'static str) -> Option<Rc<Vec<Sampled>>> {
    SAMPLED_CACHE.with(|cache| {
        if let Some(hit) = cache.borrow().get(icon_id) {
            return Some(Rc::clone(hit));
        }
        let def = by_id(icon_id)?;
        let subs = if !def.ink_paths.is_empty() {
            resample_svg_paths(
                def.ink_paths,
                def.ink_transform.0,
                def.ink_transform.1,
                def.ink_transform.2,
                MORPH_SAMPLE_COUNT,
            )
        } else {
            resample_svg_paths(
                def.fill_paths,
                def.fill_transform.0,
                def.fill_transform.1,
                def.fill_transform.2,
                MORPH_SAMPLE_COUNT,
            )
        };
        let rc = Rc::new(subs);
        cache.borrow_mut().insert(icon_id, Rc::clone(&rc));
        Some(rc)
    })
}

/// Emit a stroked polyline while splitting acute miter corners (`dot < -0.707`) into round
/// cap dots so `epaint` can never shoot a diagonal straight-line miter spike across the screen.
fn paint_clean_stroke_polyline(
    painter: &Painter,
    raw_pts: &[Pos2],
    closed: bool,
    stroke_w: f32,
    color: Color32,
) {
    if raw_pts.len() < 2 {
        return;
    }
    let mut pts: Vec<Pos2> = Vec::with_capacity(raw_pts.len() + usize::from(closed));
    for &p in raw_pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        if let Some(&prev) = pts.last()
            && (p.x - prev.x).hypot(p.y - prev.y) < 0.15
        {
            continue;
        }
        pts.push(p);
    }
    if pts.len() < 2 {
        return;
    }
    if closed {
        if let (Some(&first), Some(&last)) = (pts.first(), pts.last())
            && (first.x - last.x).hypot(first.y - last.y) >= 0.15
        {
            pts.push(first);
        }
    }

    let stroke = Stroke::new(stroke_w, color);
    let mut run_start = 0usize;
    for i in 1..(pts.len() - 1) {
        let a = pts[i - 1];
        let b = pts[i];
        let c = pts[i + 1];
        let (dx1, dy1) = (b.x - a.x, b.y - a.y);
        let (dx2, dy2) = (c.x - b.x, c.y - b.y);
        let l1 = dx1.hypot(dy1);
        let l2 = dx2.hypot(dy2);
        if l1 > 1e-3 && l2 > 1e-3 {
            let dot = (dx1 * dx2 + dy1 * dy2) / (l1 * l2);
            if dot < -0.707 {
                if i + 1 - run_start >= 2 {
                    painter.add(PathShape::line(pts[run_start..=i].to_vec(), stroke));
                }
                painter.circle_filled(b, stroke_w * 0.5, color);
                run_start = i;
            }
        }
    }
    if pts.len() - run_start >= 2 {
        if closed && run_start == 0 {
            pts.pop();
            if pts.len() >= 2 {
                painter.add(PathShape::closed_line(pts, stroke));
            }
        } else {
            painter.add(PathShape::line(pts[run_start..].to_vec(), stroke));
        }
    }
}

fn cached_layer_subpaths(def: &NoteSysIconDef, kind: LayerKind) -> Rc<Vec<PolySubpath>> {
    PATH_CACHE.with(|cache| {
        let mut map = cache.borrow_mut();
        if let Some(hit) = map.get(&(def.id, kind)) {
            return Rc::clone(hit);
        }
        let paths = match kind {
            LayerKind::Ink => {
                if !def.ink_paths.is_empty() {
                    transform_subpaths(def.ink_paths, def.ink_transform.0, def.ink_transform.1, def.ink_transform.2)
                } else {
                    transform_subpaths(def.fill_paths, def.fill_transform.0, def.fill_transform.1, def.fill_transform.2)
                }
            }
            LayerKind::Tint => {
                transform_subpaths(def.tint_paths, def.tint_transform.0, def.tint_transform.1, def.tint_transform.2)
            }
            LayerKind::Fill => {
                transform_subpaths(def.fill_paths, def.fill_transform.0, def.fill_transform.1, def.fill_transform.2)
            }
        };
        let rc = Rc::new(paths);
        map.insert((def.id, kind), Rc::clone(&rc));
        rc
    })
}

fn cached_morph_plan(from_id: &'static str, to_id: &'static str) -> Option<Rc<MorphPlan>> {
    PLAN_CACHE.with(|cache| {
        if let Some(plan) = cache.borrow().get(&(from_id, to_id)) {
            return Some(Rc::clone(plan));
        }
        let a_subs = cached_sampled_ink(from_id)?;
        let b_subs = cached_sampled_ink(to_id)?;
        let plan = Rc::new(MorphPlan::build(&a_subs, &b_subs));
        cache.borrow_mut().insert((from_id, to_id), Rc::clone(&plan));
        Some(plan)
    })
}

/// Render a static NoteSysIcons vector glyph into `rect` using the requested profile.
pub fn paint_notesys_icon(
    painter: &Painter,
    rect: Rect,
    icon_id: &str,
    color: Color32,
    tint_color: Color32,
    profile: &NoteSysIconProfile,
) {
    let Some(def) = by_id(icon_id) else {
        return;
    };
    let scale = (rect.width().min(rect.height())) / 24.0;
    let origin = rect.center() - egui::vec2(12.0 * scale, 12.0 * scale);
    let clamp_pt = |p: Pt| -> Pos2 {
        let raw = origin + egui::vec2(p.x * scale, p.y * scale);
        Pos2::new(
            raw.x.clamp(rect.left(), rect.right()),
            raw.y.clamp(rect.top(), rect.bottom()),
        )
    };
    let stroke_w = match profile.style {
        IconProfileStyle::Contrast => (profile.stroke_weight * 1.22).clamp(1.2, 2.7),
        _ => profile.stroke_weight.clamp(1.2, 2.7),
    } * (scale.max(0.6));

    // Duotone / Soft secondary tint layer
    if matches!(profile.style, IconProfileStyle::Duotone | IconProfileStyle::Soft) && !def.tint_paths.is_empty() {
        let tint_alpha = if profile.style == IconProfileStyle::Soft {
            (profile.tone_opacity * 0.7).clamp(0.05, 1.0)
        } else {
            profile.tone_opacity.clamp(0.05, 1.0)
        };
        let fill_col = tint_color.gamma_multiply(tint_alpha);
        let subs = cached_layer_subpaths(def, LayerKind::Tint);
        for s in subs.iter() {
            if s.pts.len() >= 3 {
                let pts: Vec<Pos2> = s.pts.iter().copied().map(clamp_pt).collect();
                painter.add(PathShape::convex_polygon(pts, fill_col, Stroke::NONE));
            }
        }
    }

    if !def.fill_paths.is_empty() && def.ink_paths.is_empty() {
        let subs = cached_layer_subpaths(def, LayerKind::Fill);
        for s in subs.iter() {
            if s.pts.len() >= 3 {
                let pts: Vec<Pos2> = s.pts.iter().copied().map(clamp_pt).collect();
                painter.add(PathShape::convex_polygon(pts, color, Stroke::NONE));
            }
        }
        return;
    }

    let subs = cached_layer_subpaths(def, LayerKind::Ink);
    let clipped = painter.with_clip_rect(rect.expand(stroke_w * 2.5));
    for s in subs.iter() {
        if s.pts.len() >= 2 {
            let pts: Vec<Pos2> = s.pts.iter().copied().map(clamp_pt).collect();
            paint_clean_stroke_polyline(&clipped, &pts, s.closed, stroke_w, color);
        }
    }
}

/// Map `IconKind` to its canonical NoteSysIcons catalog id without heap allocation.
pub fn icon_kind_id(icon: super::icons::IconKind) -> Option<&'static str> {
    use super::icons::IconKind as I;
    Some(match icon {
        I::Home => "home",
        I::Sidebar => "sidebar",
        I::Search => "search",
        I::Sparkles => "sparkles",
        I::Undo => "undo",
        I::Redo => "redo",
        I::Lasso => "lasso",
        I::Pen => "pen",
        I::FountainNib => "fountain-nib",
        I::BallpointNib => "ballpoint-nib",
        I::BrushNib => "brush-nib",
        I::PencilNib => "pencil-nib",
        I::Highlighter => "highlighter",
        I::Eraser => "eraser",
        I::Tape => "tape",
        I::Accessories => "accessories",
        I::Shapes => "shapes",
        I::TextBox => "text-box",
        I::Elements => "elements",
        I::StickyNote => "sticky-note",
        I::Image => "image",
        I::Laser => "laser",
        I::Ruler => "ruler",
        I::Mic => "mic",
        I::ZoomBox => "zoom-box",
        I::AddPage => "add-page",
        I::Export => "export",
        I::MoreDots => "more-dots",
        I::Present => "present",
        I::SplitView => "split-view",
        I::Folder => "folder",
        I::Star => "star",
        I::StarFilled => "star-filled",
        I::Trash => "trash",
        I::Flashcards => "flashcards",
        I::Gear => "gear",
        I::Grid => "grid",
        I::List => "list",
        I::Close => "close",
        I::Plus => "plus",
        I::Bookmark => "bookmark",
        I::BookmarkFilled => "bookmark-filled",
        I::ChevronLeft => "chevron-left",
        I::ChevronRight => "chevron-right",
        I::ChevronUp => "chevron-up",
        I::ChevronDown => "chevron-down",
        I::Minus => "minus",
        I::Check => "check",
        I::Stop => "stop",
        I::Record => "record",
        I::Play => "play",
        I::Pause => "pause",
        I::Copy => "copy",
        I::Paste => "paste",
        I::Rotate => "rotate",
        I::Hand => "hand",
        I::Swap => "swap",
        I::Palette => "palette",
        I::FinelinerNib => "fineliner-nib",
        I::CalligraphyNib => "calligraphy-nib",
        I::ProcreateNib => "procreate-nib",
        I::Sun => "sun",
        I::Moon => "moon",
        I::Cut => "cut",
        I::ScaleUp => "scale-up",
        I::ScaleDown => "scale-down",
        I::Table => "table",
        I::AlignGuides => "align-guides",
        I::AlignLeft => "align-left",
        I::AlignCenter => "align-center",
        I::AlignRight => "align-right",
        I::AlignJustify => "align-justify",
        I::IndentIn => "indent-in",
        I::IndentOut => "indent-out",
        I::NumberList => "number-list",
        I::CheckList => "check-list",
        I::Duplicate => "duplicate",
        I::FrontLayer => "front-layer",
        I::BackLayer => "back-layer",
        I::Footnote => "footnote",
        I::HeaderFooter => "header-footer",
        I::Radial => "radial",
        I::Diamond => "diamond",
        I::Connector => "connector",
        I::Calendar => "calendar",
        I::Clock => "clock",
        I::ReadOnly => "read-only",
        I::Filter => "filter",
        I::Bell => "bell",
        I::Print => "print",
        I::People => "people",
        I::Mirror => "mirror",
        I::Cloud => "cloud",
        I::Page => "page",
        I::Camera => "camera",
        I::Import => "import",
        I::Speaker => "speaker",
        I::Translate => "translate",
        I::Airplane => "airplane",
        I::Rocket => "rocket",
        I::SparkleWand => "sparkle-wand",
        I::Coffee => "coffee",
        I::Compass => "compass",
        I::Globe => "globe",
        I::GraphNetwork => "graph-network",
        I::DatabaseGrid => "database-grid",
        I::InfiniteCanvas => "infinite-canvas",
        I::Terminal => "terminal",
        I::Lightbulb => "lightbulb",
        I::Flame => "flame",
        I::MusicNote => "music-note",
        I::Headphones => "headphones",
        I::PaletteFun => "palette-fun",
        I::Ticket => "ticket",
        I::Seat => "seat",
        I::Trophy => "trophy",
        I::Magnet => "magnet",
        I::Rainbow => "rainbow",
    })
}

pub fn active_icon_profile() -> NoteSysIconProfile {
    let style = match crate::appearance::icon_pack_style() {
        crate::appearance::IconPackStyle::Outline => IconProfileStyle::Outline,
        crate::appearance::IconPackStyle::Duotone => IconProfileStyle::Duotone,
        crate::appearance::IconPackStyle::Soft => IconProfileStyle::Soft,
        crate::appearance::IconPackStyle::Contrast => IconProfileStyle::Contrast,
    };
    let weight = (1.65_f32 * (crate::appearance::icon_percent() as f32 / 100.0)).clamp(1.2, 2.7);
    NoteSysIconProfile {
        style,
        stroke_weight: weight,
        tone_opacity: 0.25,
    }
}

/// Paint any `IconKind` present in the 143-icon NoteSysIcons catalog using the active profile.
pub fn paint_icon_kind(painter: &Painter, rect: Rect, icon: super::icons::IconKind, color: Color32) -> bool {
    let Some(id) = icon_kind_id(icon) else {
        return false;
    };
    if by_id(id).is_none() {
        return false;
    }
    let profile = active_icon_profile();
    paint_notesys_icon(painter, rect, id, color, super::theme::accent_color(), &profile);
    true
}

/// Render an interruptible Morphicons Procrustes + polar-space transition between `from_id` and `to_id`.
pub fn paint_morph_icon(
    ui: &egui::Ui,
    rect: Rect,
    id: Id,
    from_id: &'static str,
    to_id: &'static str,
    active: bool,
    color: Color32,
    preset: SpringPreset,
) {
    let reduced = super::motion::reduced(ui.ctx());
    let now = ui.ctx().input(|i| i.time);
    let (progress, moving, plan_opt) = SPRING_STATE.with(|map| {
        let mut m = map.borrow_mut();
        let entry = m.entry((id, from_id, to_id)).or_insert_with(|| MorphAnimEntry {
            active,
            last_time: now,
            spring: MorphSpring::at(1.0),
            active_plan: None,
        });
        if entry.active != active {
            entry.active = active;
            let dst_id = if active { to_id } else { from_id };
            let src_id = if active { from_id } else { to_id };
            if !reduced && entry.spring.x > 0.02 && entry.spring.x < 0.98 {
                if let (Some(prev_plan), Some(dst_subs)) =
                    (entry.active_plan.as_ref(), cached_sampled_ink(dst_id))
                {
                    let mid = snapshot_sampled(prev_plan, entry.spring.x);
                    entry.active_plan = Some(Rc::new(MorphPlan::build(&mid, &dst_subs)));
                } else {
                    entry.active_plan = cached_morph_plan(src_id, dst_id);
                }
            } else {
                entry.active_plan = cached_morph_plan(src_id, dst_id);
            }
            entry.spring.start(reduced);
        }
        let dt = (now - entry.last_time).max(0.0) as f32;
        entry.last_time = now;
        let still_moving = entry.spring.step(dt, preset, reduced);
        (entry.spring.x, still_moving, entry.active_plan.clone())
    });

    if moving {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }

    let profile = active_icon_profile();
    let tint = super::theme::accent_color();
    if !moving || progress >= 0.999 {
        let target_id = if active { to_id } else { from_id };
        paint_notesys_icon(ui.painter(), rect, target_id, color, tint, &profile);
        return;
    }

    if let Some(plan) = plan_opt
        && !plan.items.is_empty()
    {
        let scale = (rect.width().min(rect.height())) / 24.0;
        let origin = rect.center() - egui::vec2(12.0 * scale, 12.0 * scale);
        let stroke_w = match profile.style {
            IconProfileStyle::Contrast => (profile.stroke_weight * 1.22).clamp(1.2, 2.7),
            _ => profile.stroke_weight.clamp(1.2, 2.7),
        } * (scale.max(0.6));
        let clipped = ui.painter().with_clip_rect(rect.expand(stroke_w * 2.5));
        MORPH_BUFS.with(|buf_cell| {
            POS_SCRATCH.with(|pos_cell| {
                let mut bufs = buf_cell.borrow_mut();
                if bufs.len() < plan.items.len() {
                    bufs.resize(plan.items.len(), Vec::new());
                }
                interp_polar(&plan, progress, &mut bufs[..plan.items.len()]);
                let mut screen_pts = pos_cell.borrow_mut();
                for (it, pts) in plan.items.iter().zip(bufs.iter()) {
                    if pts.len() < 4 {
                        continue;
                    }
                    screen_pts.clear();
                    for c in pts.chunks_exact(2) {
                        if !c[0].is_finite() || !c[1].is_finite() {
                            continue;
                        }
                        let raw = origin + egui::vec2(c[0] as f32 * scale, c[1] as f32 * scale);
                        screen_pts.push(Pos2::new(
                            raw.x.clamp(rect.left() - 2.0, rect.right() + 2.0),
                            raw.y.clamp(rect.top() - 2.0, rect.bottom() + 2.0),
                        ));
                    }
                    paint_clean_stroke_polyline(&clipped, &screen_pts, it.closed, stroke_w, color);
                }
            });
        });
        return;
    }

    let t = (progress as f32).clamp(0.0, 1.0);
    let out_rect = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.16 * t));
    let in_rect = Rect::from_center_size(rect.center(), rect.size() * (0.84 + 0.16 * t));
    let (src_id, dst_id) = if active { (from_id, to_id) } else { (to_id, from_id) };
    paint_notesys_icon(ui.painter(), out_rect, src_id, color.gamma_multiply(1.0 - t), tint.gamma_multiply(1.0 - t), &profile);
    paint_notesys_icon(ui.painter(), in_rect, dst_id, color.gamma_multiply(t), tint.gamma_multiply(t), &profile);
}

/// Morph between any two `IconKind` variants using NoteSys Icons + Procrustes spring interpolation.
#[allow(dead_code)]
pub fn paint_morph_icon_kind(
    ui: &egui::Ui,
    rect: Rect,
    id: Id,
    from: super::icons::IconKind,
    to: super::icons::IconKind,
    active: bool,
    color: Color32,
) {
    if let (Some(fid), Some(tid)) = (icon_kind_id(from), icon_kind_id(to)) {
        paint_morph_icon(ui, rect, id, fid, tid, active, color, SpringPreset::SNAPPY);
    } else {
        let icon = if active { to } else { from };
        let _ = paint_icon_kind(ui.painter(), rect, icon, color);
    }
}
