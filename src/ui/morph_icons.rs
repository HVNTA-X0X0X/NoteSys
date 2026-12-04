//! Native NoteSysIcons 24x24 vector renderer & Morphicons Procrustes spring morphing.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Color32, Id, Painter, Pos2, Rect, Stroke, epaint::PathShape};
use notesys_design_system::morph_icon::{
    MorphPlan, MorphSpring, PolySubpath, Pt, SpringPreset, flatten_svg_path,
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
    static PLAN_CACHE: RefCell<FxHashMap<(&'static str, &'static str), Rc<MorphPlan>>> = RefCell::new(FxHashMap::default());
    static SPRING_STATE: RefCell<FxHashMap<(Id, &'static str, &'static str), (bool, f64, MorphSpring)>> = RefCell::new(FxHashMap::default());
    static PT_SCRATCH: RefCell<Vec<Pt>> = RefCell::new(Vec::with_capacity(64));
    static POS_SCRATCH: RefCell<Vec<Pos2>> = RefCell::new(Vec::with_capacity(64));
}

fn transform_subpaths(paths: &[&str], tx: f32, ty: f32, sc: f32) -> Vec<PolySubpath> {
    let mut out = Vec::new();
    for d in paths {
        let mut subs = flatten_svg_path(d);
        if (sc - 1.0).abs() > 1e-4 || tx.abs() > 1e-4 || ty.abs() > 1e-4 {
            for s in &mut subs {
                for p in &mut s.pts {
                    p.x = p.x * sc + tx;
                    p.y = p.y * sc + ty;
                }
            }
        }
        out.extend(subs);
    }
    out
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
        let a_def = by_id(from_id)?;
        let b_def = by_id(to_id)?;
        let a_subs = cached_layer_subpaths(a_def, LayerKind::Ink);
        let b_subs = cached_layer_subpaths(b_def, LayerKind::Ink);
        let plan = Rc::new(MorphPlan::build(&a_subs, &b_subs, 64));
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
    for s in subs.iter() {
        if s.pts.len() >= 2 {
            let pts: Vec<Pos2> = s.pts.iter().copied().map(clamp_pt).collect();
            let shape = if s.closed {
                PathShape::closed_line(pts, Stroke::new(stroke_w, color))
            } else {
                PathShape::line(pts, Stroke::new(stroke_w, color))
            };
            painter.add(shape);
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
        _ => return None,
    })
}

fn active_icon_profile() -> NoteSysIconProfile {
    let style = if super::theme::is_dark()
        && crate::appearance::styles().2 == crate::appearance::DarkFlavour::HighContrast
    {
        IconProfileStyle::Contrast
    } else if crate::appearance::icon_soft() {
        IconProfileStyle::Soft
    } else {
        IconProfileStyle::Duotone
    };
    let weight = (1.65_f32 * (crate::appearance::get().icon_weight.percent() as f32 / 100.0)).clamp(1.2, 2.7);
    NoteSysIconProfile {
        style,
        stroke_weight: weight,
        tone_opacity: 0.24,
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
    let target = if active { 1.0 } else { 0.0 };
    let (t, moving) = SPRING_STATE.with(|map| {
        let mut m = map.borrow_mut();
        let entry = m.entry((id, from_id, to_id)).or_insert_with(|| {
            (active, now, MorphSpring::at(target))
        });
        if entry.0 != active {
            entry.0 = active;
            entry.2.set_target(target, reduced);
        }
        let dt = (now - entry.1).max(0.0) as f32;
        entry.1 = now;
        let still_moving = entry.2.step(dt, preset, reduced);
        (entry.2.value, still_moving)
    });

    if moving {
        crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
    }

    let profile = active_icon_profile();
    if t <= 0.001 {
        paint_notesys_icon(ui.painter(), rect, from_id, color, super::theme::accent_color(), &profile);
        return;
    }
    if t >= 0.999 {
        paint_notesys_icon(ui.painter(), rect, to_id, color, super::theme::accent_color(), &profile);
        return;
    }

    let Some(plan) = cached_morph_plan(from_id, to_id) else {
        let pick = if t >= 0.5 { to_id } else { from_id };
        paint_notesys_icon(ui.painter(), rect, pick, color, color, &profile);
        return;
    };

    let scale = (rect.width().min(rect.height())) / 24.0;
    let origin = rect.center() - egui::vec2(12.0 * scale, 12.0 * scale);
    let stroke_w = profile.stroke_weight * scale.max(0.6);

    PT_SCRATCH.with(|pt_cell| {
        POS_SCRATCH.with(|pos_cell| {
            let mut pt_buf = pt_cell.borrow_mut();
            let mut pos_buf = pos_cell.borrow_mut();
            for sub in &plan.subpaths {
                sub.sample(t, &mut pt_buf);
                pos_buf.clear();
                pos_buf.extend(
                    pt_buf
                        .iter()
                        .map(|p| origin + egui::vec2(p.x * scale, p.y * scale)),
                );
                if pos_buf.len() >= 2 {
                    let shape = if sub.closed {
                        PathShape::closed_line(pos_buf.clone(), Stroke::new(stroke_w, color))
                    } else {
                        PathShape::line(pos_buf.clone(), Stroke::new(stroke_w, color))
                    };
                    ui.painter().add(shape);
                }
            }
        });
    });
}
