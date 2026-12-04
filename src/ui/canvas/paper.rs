//! Canvas submodule (split from the former canvas_view.rs).

use super::*;

#[derive(Clone)]
struct CachedPaper {
    mesh: egui::Mesh,
    texts: Vec<(Pos2, String, f32)>,
}

fn push_quad(mesh: &mut egui::Mesh, a: Pos2, b: Pos2, width: f32, color: Color32) {
    let d = b - a;
    let len = d.length();
    if len <= 1e-4 {
        return;
    }
    let hw = width * 0.5;
    let n = Vec2::new(-d.y, d.x) * (hw / len);
    let base = mesh.vertices.len() as u32;
    let uv = egui::epaint::WHITE_UV;
    mesh.vertices.push(egui::epaint::Vertex { pos: a + n, uv, color });
    mesh.vertices.push(egui::epaint::Vertex { pos: a - n, uv, color });
    mesh.vertices.push(egui::epaint::Vertex { pos: b - n, uv, color });
    mesh.vertices.push(egui::epaint::Vertex { pos: b + n, uv, color });
    mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn push_dot(mesh: &mut egui::Mesh, center: Pos2, r: f32, color: Color32) {
    let base = mesh.vertices.len() as u32;
    let uv = egui::epaint::WHITE_UV;
    if r <= 1.25 {
        mesh.vertices.push(egui::epaint::Vertex { pos: center + Vec2::new(-r, -r), uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: center + Vec2::new(r, -r), uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: center + Vec2::new(r, r), uv, color });
        mesh.vertices.push(egui::epaint::Vertex { pos: center + Vec2::new(-r, r), uv, color });
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    } else {
        mesh.vertices.push(egui::epaint::Vertex { pos: center, uv, color });
        const SIDES: usize = 8;
        for i in 0..SIDES {
            let ang = std::f32::consts::TAU * (i as f32 / SIDES as f32);
            let (s, c) = ang.sin_cos();
            mesh.vertices.push(egui::epaint::Vertex { pos: center + Vec2::new(c * r, s * r), uv, color });
        }
        for i in 0..SIDES as u32 {
            let next = (i + 1) % (SIDES as u32);
            mesh.indices.extend_from_slice(&[base, base + 1 + i, base + 1 + next]);
        }
    }
}

fn build_cached_paper(
    template: crate::model::document::PaperTemplate,
    w_mm: f32,
    h_mm: f32,
    px_per_mm: f32,
    line_c: Color32,
    margin_c: Color32,
) -> std::sync::Arc<CachedPaper> {
    use crate::model::templates::{Prim, geometry};
    let light_w = (0.32 * px_per_mm).clamp(0.6, 2.0);
    let heavy_w = (0.45 * px_per_mm).clamp(0.8, 2.2);
    let mut mesh = egui::Mesh::default();
    let mut texts = Vec::new();
    let p = |x: f32, y: f32| Pos2::new(x * px_per_mm, y * px_per_mm);
    for prim in geometry(template, w_mm, h_mm).iter() {
        match prim {
            Prim::Line { a, b, heavy } => {
                let (w, c) = if *heavy { (heavy_w, margin_c) } else { (light_w, line_c) };
                push_quad(&mut mesh, p(a.0, a.1), p(b.0, b.1), w, c);
            }
            Prim::Rect { min, max, heavy } => {
                let (w, c) = if *heavy { (heavy_w, margin_c) } else { (light_w, line_c) };
                let p0 = p(min.0, min.1);
                let p1 = p(max.0, max.1);
                let (x0, x1) = (p0.x.min(p1.x), p0.x.max(p1.x));
                let (y0, y1) = (p0.y.min(p1.y), p0.y.max(p1.y));
                let hw = w * 0.5;
                push_quad(&mut mesh, Pos2::new(x0 - hw, y0), Pos2::new(x1 + hw, y0), w, c);
                push_quad(&mut mesh, Pos2::new(x0 - hw, y1), Pos2::new(x1 + hw, y1), w, c);
                push_quad(&mut mesh, Pos2::new(x0, y0 - hw), Pos2::new(x0, y1 + hw), w, c);
                push_quad(&mut mesh, Pos2::new(x1, y0 - hw), Pos2::new(x1, y1 + hw), w, c);
            }
            Prim::Dot { p: c, r } => {
                push_dot(&mut mesh, p(c.0, c.1), (r * px_per_mm).clamp(0.7, 2.0), line_c);
            }
            Prim::Text { p: at, s, size } => {
                let px = size * px_per_mm;
                if px >= 6.5 {
                    texts.push((p(at.0, at.1), s.clone(), px.min(24.0)));
                }
            }
        }
    }
    std::sync::Arc::new(CachedPaper { mesh, texts })
}

/// Render a page's paper template: every renderer draws the shared geometry in `model::templates`.
pub fn paint_page_template(painter: &egui::Painter, page: &Page, rect: Rect, px_per_mm: f32) {
    use std::cell::RefCell;
    type Key = (crate::model::document::PaperTemplate, [u8; 4], [u8; 4], u32, u32, u32);
    thread_local! {
        static CACHE: RefCell<std::collections::VecDeque<(Key, std::sync::Arc<CachedPaper>)>> = const { RefCell::new(std::collections::VecDeque::new()) };
    }
    let (w_mm, h_mm) = page.effective_dimensions_mm();
    let theme = page.theme;
    let line_c = theme.line_color().to_egui();
    let margin_c = theme.margin_color().to_egui();
    let key: Key = (
        page.template,
        line_c.to_array(),
        margin_c.to_array(),
        w_mm.to_bits(),
        h_mm.to_bits(),
        px_per_mm.to_bits(),
    );
    let cached = CACHE.with(|c| {
        let mut list = c.borrow_mut();
        if let Some(pos) = list.iter().position(|(k, _)| *k == key)
            && let Some(entry) = list.remove(pos)
        {
            let arc = entry.1.clone();
            list.push_back(entry);
            return arc;
        }
        let arc = build_cached_paper(page.template, w_mm, h_mm, px_per_mm, line_c, margin_c);
        if list.len() >= 48 {
            list.pop_front();
        }
        list.push_back((key, arc.clone()));
        arc
    });
    if !cached.mesh.vertices.is_empty() {
        let off = rect.min.to_vec2();
        let mut mesh = egui::epaint::Mesh {
            indices: cached.mesh.indices.clone(),
            vertices: Vec::with_capacity(cached.mesh.vertices.len()),
            texture_id: cached.mesh.texture_id,
        };
        for v in &cached.mesh.vertices {
            let mut tv = *v;
            tv.pos += off;
            mesh.vertices.push(tv);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    if !cached.texts.is_empty() {
        let off = rect.min.to_vec2();
        for (at, s, px) in &cached.texts {
            painter.text(*at + off, Align2::LEFT_CENTER, s, FontId::proportional(*px), margin_c);
        }
    }
}

/// Live vector paper preview for the Custom Paper Templates editor: draws paper drop shadow,
/// custom background fill, custom template lines scaled with `line_spacing_mm`, and custom ink colour.
pub fn paint_custom_paper_preview(
    painter: &egui::Painter,
    rect: Rect,
    tpl: &crate::model::custom_templates::CustomPaperTemplate,
) {
    use crate::model::document::PaperTemplate;
    let bg = tpl.bg_color.to_egui();
    let line_c = tpl.line_color.to_egui();
    let w_mm = tpl.width_mm.max(40.0);
    let h_mm = tpl.height_mm.max(40.0);
    let px_per_mm = (rect.width() / w_mm).min(rect.height() / h_mm);
    let paper_rect = Rect::from_center_size(rect.center(), Vec2::new(w_mm * px_per_mm, h_mm * px_per_mm));

    // Soft paper drop shadow + crisp sheet fill
    painter.rect_filled(paper_rect.expand(2.0).translate(Vec2::new(0.0, 4.0)), CornerRadius::same(8), Color32::from_black_alpha(38));
    painter.rect_filled(paper_rect, CornerRadius::same(8), bg);
    painter.rect_stroke(paper_rect, CornerRadius::same(8), EguiStroke::new(1.0_f32, Color32::from_black_alpha(28)), egui::StrokeKind::Inside);

    let clip = painter.with_clip_rect(paper_rect.shrink(1.0));
    let step_mm = tpl.line_spacing_mm.clamp(1.0, 40.0);
    let step_px = (step_mm * px_per_mm).max(3.5);
    let stroke_w = (0.35 * px_per_mm).clamp(0.7, 1.6);
    let st = EguiStroke::new(stroke_w, line_c);
    let margin_st = EguiStroke::new((0.5 * px_per_mm).clamp(0.9, 2.0), Color32::from_rgba_unmultiplied(225, 110, 120, line_c.a()));

    match tpl.base_template {
        PaperTemplate::Blank => {}
        PaperTemplate::Dotted => {
            let r = (0.38 * px_per_mm).clamp(0.7, 1.8);
            let mut y = paper_rect.top() + step_px;
            while y < paper_rect.bottom() - step_px * 0.4 {
                let mut x = paper_rect.left() + step_px;
                while x < paper_rect.right() - step_px * 0.4 {
                    clip.circle_filled(Pos2::new(x, y), r, line_c);
                    x += step_px;
                }
                y += step_px;
            }
        }
        PaperTemplate::Grid => {
            let mut y = paper_rect.top() + step_px;
            while y < paper_rect.bottom() {
                clip.line_segment([Pos2::new(paper_rect.left(), y), Pos2::new(paper_rect.right(), y)], st);
                y += step_px;
            }
            let mut x = paper_rect.left() + step_px;
            while x < paper_rect.right() {
                clip.line_segment([Pos2::new(x, paper_rect.top()), Pos2::new(x, paper_rect.bottom())], st);
                x += step_px;
            }
        }
        PaperTemplate::RuledNarrow | PaperTemplate::RuledWide | PaperTemplate::LegalPad => {
            let mut y = paper_rect.top() + (22.0 * px_per_mm).max(step_px * 2.0);
            while y < paper_rect.bottom() - step_px * 0.4 {
                clip.line_segment([Pos2::new(paper_rect.left(), y), Pos2::new(paper_rect.right(), y)], st);
                y += step_px;
            }
            let mx = paper_rect.left() + tpl.margin_left_mm.clamp(8.0, (w_mm * 0.4).max(8.0)) * px_per_mm;
            clip.line_segment([Pos2::new(mx, paper_rect.top()), Pos2::new(mx, paper_rect.bottom())], margin_st);
        }
        _ => {
            // Render exact shared template geometry scaled cleanly to the custom dimensions.
            let built = build_cached_paper(tpl.base_template, w_mm, h_mm, px_per_mm, line_c, margin_st.color);
            let off = paper_rect.min.to_vec2();
            if !built.mesh.vertices.is_empty() {
                let mut m = built.mesh.clone();
                for v in &mut m.vertices {
                    v.pos += off;
                }
                clip.add(egui::Shape::mesh(m));
            }
            for (at, s, px) in &built.texts {
                clip.text(*at + off, Align2::LEFT_CENTER, s, FontId::proportional(*px), margin_st.color);
            }
        }
    }
}

pub(super) fn paint_pdf_layer(
    painter: &egui::Painter,
    page: &Page,
    rect: Rect,
    px_per_mm: f32,
    text_fallback: bool,
    pointer_click: (Option<Pos2>, bool),
    clicked_target: &mut Option<usize>,
) {
    let (pointer, clicked) = pointer_click;
    let text_color = match page.theme {
        crate::model::document::PaperTheme::Dark => Color32::from_rgb(230, 232, 238),
        _ => Color32::from_rgb(28, 32, 40),
    };
    for span in page.pdf_text_spans.iter().filter(|_| text_fallback) {
        let pos = Pos2::new(
            rect.left() + span.x_mm * px_per_mm,
            rect.top() + span.y_mm * px_per_mm,
        );
        let px = (span.font_size_pt * 0.3527 * px_per_mm).clamp(1.5, 220.0);
        painter.text(pos, Align2::LEFT_TOP, &span.text, FontId::proportional(px), text_color);
    }

    for link in page.pdf_links.iter() {
        let lr = Rect::from_min_max(
            Pos2::new(
                rect.left() + link.rect.min_x * px_per_mm,
                rect.top() + link.rect.min_y * px_per_mm,
            ),
            Pos2::new(
                rect.left() + link.rect.max_x * px_per_mm,
                rect.top() + link.rect.max_y * px_per_mm,
            ),
        );
        let hovered = pointer.map(|p| lr.contains(p)).unwrap_or(false);
        if hovered {
            painter.rect_filled(
                lr,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(10, 132, 255, 48),
            );
            painter.rect_stroke(
                lr,
                CornerRadius::same(2),
                EguiStroke::new(1.0_f32, accent_color()),
                egui::StrokeKind::Inside,
            );
            if clicked && let Some(target) = link.target_page_index {
                *clicked_target = Some(target);
            }
        } else {
            painter.line_segment(
                [Pos2::new(lr.left(), lr.bottom()), Pos2::new(lr.right(), lr.bottom())],
                EguiStroke::new(0.8_f32, Color32::from_rgba_unmultiplied(10, 132, 255, 120)),
            );
        }
    }
}

#[derive(Clone)]
struct CachedShapePath {
    pts: Vec<(f32, f32)>,
    closed: bool,
    fill: bool,
    tris: Vec<[usize; 3]>,
    hatch: Vec<((f32, f32), (f32, f32))>,
    dash_segs: Option<Vec<Vec<(f32, f32)>>>,
}

fn shape_geom_hash(shape: &VectorShape) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::mem::discriminant(&shape.kind).hash(&mut h);
    shape.points.len().hash(&mut h);
    for &(x, y) in &shape.points {
        x.to_bits().hash(&mut h);
        y.to_bits().hash(&mut h);
    }
    shape.stroke_width_mm.to_bits().hash(&mut h);
    shape.fill_color.is_some().hash(&mut h);
    std::mem::discriminant(&shape.dash).hash(&mut h);
    std::mem::discriminant(&shape.hatch).hash(&mut h);
    std::mem::discriminant(&shape.start_arrow).hash(&mut h);
    std::mem::discriminant(&shape.end_arrow).hash(&mut h);
    h.finish()
}

pub fn paint_vector_shape(
    painter: &egui::Painter,
    shape: &VectorShape,
    origin: Pos2,
    px_per_mm: f32,
    selected: bool,
) {
    use crate::model::ink::{DashStyle, HatchPattern, ShapeKind};
    use crate::model::shapes::{apply_dash, handles, hatch_lines, outline, triangulate};
    if shape.points.len() < 2 {
        return;
    }
    let to_scr = |p: (f32, f32)| Pos2::new(origin.x + p.0 * px_per_mm, origin.y + p.1 * px_per_mm);
    let op = shape.opacity.clamp(0.05, 1.0);
    let w_px = (shape.stroke_width_mm * px_per_mm).max(1.2);
    let stroke_col = crate::engine::smoothing::ink_color(shape.stroke_color).to_egui().gamma_multiply(op);
    let stroke = EguiStroke::new(w_px, stroke_col);
    let fill = shape.fill_color.map(|c| crate::engine::smoothing::ink_color(c).to_egui().gamma_multiply(op));
    let has_fill = fill.is_some();

    type ShapeCacheEntry = ((Uuid, u64), std::sync::Arc<Vec<CachedShapePath>>);
    thread_local! {
        static SHAPE_CACHE: std::cell::RefCell<std::collections::VecDeque<ShapeCacheEntry>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    }
    let key = (shape.id, shape_geom_hash(shape));
    let cached_paths = SHAPE_CACHE.with(|c| {
        let mut list = c.borrow_mut();
        if let Some(pos) = list.iter().position(|(k, _)| *k == key)
            && let Some(entry) = list.remove(pos)
        {
            let paths = std::sync::Arc::clone(&entry.1);
            list.push_back(entry);
            return paths;
        }
        let built: Vec<CachedShapePath> = outline(shape)
            .into_iter()
            .enumerate()
            .map(|(path_idx, path)| {
                let tris = if has_fill && path.fill && path.pts.len() >= 3 {
                    triangulate(&path.pts)
                } else {
                    Vec::new()
                };
                let hatch = if shape.hatch != HatchPattern::None && path.closed && path.pts.len() >= 3 {
                    hatch_lines(&path.pts, shape.hatch, 2.8)
                } else {
                    Vec::new()
                };
                let dash_segs = if path_idx == 0 && shape.dash != DashStyle::Solid {
                    Some(apply_dash(&path.pts, path.closed, shape.dash, shape.stroke_width_mm))
                } else {
                    None
                };
                CachedShapePath { pts: path.pts, closed: path.closed, fill: path.fill, tris, hatch, dash_segs }
            })
            .collect();
        let arc = std::sync::Arc::new(built);
        if list.len() >= 96 {
            list.pop_front();
        }
        list.push_back((key, std::sync::Arc::clone(&arc)));
        arc
    });

    for path in cached_paths.iter() {
        let pts: Vec<Pos2> = path.pts.iter().map(|&p| to_scr(p)).collect();
        if path.fill && let Some(fc) = fill && pts.len() >= 3 {
            let mut mesh = egui::epaint::Mesh::default();
            mesh.vertices.reserve(pts.len());
            mesh.indices.reserve(path.tris.len() * 3);
            for p in &pts {
                mesh.colored_vertex(*p, fc);
            }
            for t in &path.tris {
                mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
            }
            painter.add(EguiShape::mesh(mesh));
        }
        if !path.hatch.is_empty() {
            let h_stroke = EguiStroke::new((w_px * 0.55).clamp(0.7, 2.0), stroke_col.gamma_multiply(0.7));
            for &(ha, hb) in &path.hatch {
                painter.line_segment([to_scr(ha), to_scr(hb)], h_stroke);
            }
        }
        if let Some(segs) = &path.dash_segs {
            for seg in segs {
                if seg.len() >= 2 {
                    painter.add(EguiShape::line(seg.iter().map(|&p| to_scr(p)).collect(), stroke));
                }
            }
        } else {
            let mut line = pts;
            if path.closed && let Some(f) = line.first().copied() {
                line.push(f);
            }
            painter.add(EguiShape::line(line, stroke));
        }
    }
    if matches!(
        shape.kind,
        ShapeKind::Rectangle
            | ShapeKind::Circle
            | ShapeKind::Ellipse
            | ShapeKind::Triangle
            | ShapeKind::Polygon
            | ShapeKind::Pentagon
            | ShapeKind::Hexagon
            | ShapeKind::Diamond
            | ShapeKind::Parallelogram
            | ShapeKind::Terminator
            | ShapeKind::CloudedRectangle
            | ShapeKind::CalloutBox
            | ShapeKind::SpeechBubble
    ) && let Some(txt) = shape.callout_text.as_deref()
        && !txt.trim().is_empty()
    {
        let r = if matches!(shape.kind, ShapeKind::CalloutBox | ShapeKind::SpeechBubble) && shape.points.len() >= 2 {
            Rect::from_two_pos(to_scr(shape.points[0]), to_scr(shape.points[1]))
        } else if let Some(path) = cached_paths.iter().find(|p| p.closed && !p.pts.is_empty()) {
            let (mut x0, mut y0) = (f32::INFINITY, f32::INFINITY);
            let (mut x1, mut y1) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
            for &(px, py) in &path.pts {
                x0 = x0.min(px);
                y0 = y0.min(py);
                x1 = x1.max(px);
                y1 = y1.max(py);
            }
            Rect::from_two_pos(to_scr((x0, y0)), to_scr((x1, y1)))
        } else {
            Rect::NOTHING
        };
        if r.width() > 4.0 && r.height() > 4.0 {
            let font_px = (10.5 * 0.3527 * px_per_mm).clamp(1.5, 96.0);
            let wrap_w = (r.width() - 8.0).max(12.0);
            let galley = painter.fonts(|f| f.layout(txt.to_owned(), FontId::proportional(font_px), stroke_col, wrap_w));
            let clip_p = painter.with_clip_rect(r.intersect(painter.clip_rect()));
            let pos = Pos2::new(
                r.left() + (r.width() - galley.size().x) * 0.5,
                r.top() + (r.height() - galley.size().y) * 0.5,
            );
            clip_p.galley(pos, galley, stroke_col);
        }
    }
    if selected {
        for h in handles(shape) {
            let p = to_scr(h.pos);
            let is_mid = matches!(h.role, crate::model::shapes::HandleRole::Mid(_));
            painter.circle_filled(p, if is_mid { 3.5 } else { 4.5 }, Color32::WHITE);
            painter.circle_stroke(p, if is_mid { 3.5 } else { 4.5 }, EguiStroke::new(1.6_f32, accent_color()));
        }
    }
}

pub(super) fn paint_ruler(
    painter: &egui::Painter,
    ruler: &crate::ui::state::RulerState,
    origin: Pos2,
    px_per_mm: f32,
) {
    let rad = ruler.angle_deg.to_radians();
    let dir = Vec2::new(rad.cos(), rad.sin());
    let norm = Vec2::new(-rad.sin(), rad.cos());
    let c = Pos2::new(
        origin.x + ruler.center_mm.0 * px_per_mm,
        origin.y + ruler.center_mm.1 * px_per_mm,
    );
    let half_l = ruler.length_mm * 0.5 * px_per_mm;
    let half_w = 10.0 * px_per_mm;

    let corners = vec![
        c - dir * half_l - norm * half_w,
        c + dir * half_l - norm * half_w,
        c + dir * half_l + norm * half_w,
        c - dir * half_l + norm * half_w,
    ];
    painter.add(EguiShape::convex_polygon(
        corners.clone(),
        Color32::from_rgba_unmultiplied(45, 52, 66, 175),
        EguiStroke::new(1.5_f32, Color32::from_rgb(160, 185, 220)),
    ));

    // Tick marks every 5 mm
    let total_mm = ruler.length_mm as i32;
    for mm in (-total_mm / 2..=total_mm / 2).step_by(5) {
        let pos_edge = c + dir * (mm as f32 * px_per_mm) - norm * half_w;
        let tick_len = if mm % 10 == 0 { 4.5 } else { 2.5 } * px_per_mm;
        painter.line_segment(
            [pos_edge, pos_edge + norm * tick_len],
            EguiStroke::new(1.0_f32, Color32::from_rgb(230, 236, 248)),
        );
    }
    painter.text(
        c,
        Align2::CENTER_CENTER,
        format!("{:.0}° (Press R to rotate)", ruler.angle_deg),
        FontId::proportional(11.0),
        Color32::WHITE,
    );
}

/// The laser trail: one ribbon per stroke, so lifting the pen and writing elsewhere leaves a gap.
pub(super) fn paint_laser_trail(
    painter: &egui::Painter,
    trail: &[LaserPoint],
    page_idx: usize,
    origin: Pos2,
    px_per_mm: f32,
    mode: LaserMode,
    color: Color32,
) {
    paint_laser_trail_styled(
        painter,
        trail,
        page_idx,
        origin,
        px_per_mm,
        (mode, color, crate::model::settings::LaserStyle::Standard),
        1.5,
    );
}

/// The laser trail with explicit style (`Standard` / `WhiteburnGlow`) and fade duration.
pub(super) fn paint_laser_trail_styled(
    painter: &egui::Painter,
    trail: &[LaserPoint],
    page_idx: usize,
    origin: Pos2,
    px_per_mm: f32,
    appearance: (LaserMode, Color32, crate::model::settings::LaserStyle),
    fade_secs: f32,
) {
    let mut start = 0;
    for i in 1..=trail.len() {
        if i == trail.len() || trail[i].new_stroke {
            paint_laser_run(painter, &trail[start..i], page_idx, origin, px_per_mm, appearance, fade_secs);
            start = i;
        }
    }
}

fn paint_laser_run(
    painter: &egui::Painter,
    trail: &[LaserPoint],
    page_idx: usize,
    origin: Pos2,
    px_per_mm: f32,
    appearance: (LaserMode, Color32, crate::model::settings::LaserStyle),
    fade_secs: f32,
) {
    let (mode, color, style) = appearance;
    use crate::model::settings::LaserStyle;
    use egui::epaint::Vertex;
    let life = fade_secs.clamp(0.4, 6.0);
    let now = Instant::now();
    // (screen pos, remaining life 0..1)
    let mut pts: Vec<(Pos2, f32)> = trail
        .iter()
        .filter(|p| p.page_index == page_idx)
        .filter_map(|p| {
            let age = now.duration_since(p.time).as_secs_f32();
            (age < life).then(|| (Pos2::new(origin.x + p.x_mm * px_per_mm, origin.y + p.y_mm * px_per_mm), 1.0 - age / life))
        })
        .collect();
    if pts.is_empty() {
        return;
    }

    if mode == LaserMode::Ribbon && pts.len() >= 2 {
        // De-jitter + round the path (a light 3-point smoothing, then Chaikin corner cutting)
        for _ in 0..2 {
            let mut out = Vec::with_capacity(pts.len() * 2);
            out.push(pts[0]);
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                out.push((a.0 + (b.0 - a.0) * 0.25, a.1 + (b.1 - a.1) * 0.25));
                out.push((a.0 + (b.0 - a.0) * 0.75, a.1 + (b.1 - a.1) * 0.75));
            }
            if let Some(&end) = pts.last() { out.push(end); }
            pts = out;
        }
        // One continuous strip per layer: no per-segment alpha overlap (no beading), tapering tail.
        let n = pts.len();
        let whiteburn = style == LaserStyle::WhiteburnGlow;
        let core = if whiteburn {
            Color32::WHITE
        } else {
            Color32::from_rgb(
                (color.r() as f32 + (255.0 - color.r() as f32) * 0.5) as u8,
                (color.g() as f32 + (255.0 - color.g() as f32) * 0.5) as u8,
                (color.b() as f32 + (255.0 - color.b() as f32) * 0.5) as u8,
            )
        };
        let layers: [(f32, f32, Color32); 3] = if whiteburn {
            [(36.0, 0.36, color), (14.0, 0.96, color), (5.5, 1.0, core)]
        } else {
            [(26.0, 0.30, color), (11.0, 0.95, color), (4.0, 1.0, core)]
        };
        for (base_w, base_a, col) in layers {
            let mut mesh = egui::Mesh::default();
            for i in 0..n {
                let (p, life) = pts[i];
                let prev = pts[i.saturating_sub(1)].0;
                let next = pts[(i + 1).min(n - 1)].0;
                let t = next - prev;
                let nrm = if t.length() > 1e-4 { Vec2::new(-t.y, t.x).normalized() } else { Vec2::Y };
                let taper = life.powf(0.8);
                let half = base_w * 0.5 * (0.2 + 0.8 * taper);
                let a = (base_a * life.powf(0.9) * 255.0) as u8;
                let c = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), a);
                let f = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 0);
                let b0 = mesh.vertices.len() as u32;
                for (off, cc) in [(half + 0.8, f), (half * 0.6, c), (-half * 0.6, c), (-half - 0.8, f)] {
                    mesh.vertices.push(Vertex { pos: p + nrm * off, uv: Pos2::ZERO, color: cc });
                }
                if i > 0 {
                    for k in 0..3u32 {
                        let (p0, p1, c0, c1) = (b0 - 4 + k, b0 - 3 + k, b0 + k, b0 + k + 1);
                        mesh.indices.extend_from_slice(&[p0, p1, c0, p1, c1, c0]);
                    }
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    } else if pts.len() >= 2 {
        let tail_pts: Vec<Pos2> = pts.iter().map(|p| p.0).collect();
        super::super::motion::paint_motion_trail(painter, &tail_pts, 4.5_f32, color);
    }

    // Head: breathing glow + hot centre
    let Some(&(tip, fade)) = pts.last() else { return };
    let t_sec = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f32()).unwrap_or(0.0);
    let pulse = 1.0 + 0.12 * (t_sec * 6.0).sin();
    let a = |k: f32| ((fade * k) * 255.0) as u8;
    if style == LaserStyle::WhiteburnGlow {
        for (r, k) in [(42.0, 0.10), (30.0, 0.22), (20.0, 0.42), (13.0, 0.75)] {
            painter.circle_filled(tip, r * pulse, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a(k)));
        }
        painter.circle_filled(tip, 8.0, Color32::from_rgba_unmultiplied(255, 240, 210, a(0.95)));
        painter.circle_filled(tip, 4.5, Color32::from_rgba_unmultiplied(255, 255, 255, a(1.0)));
    } else {
        for (r, k) in [(30.0, 0.08), (22.0, 0.16), (15.0, 0.30), (10.0, 0.60)] {
            painter.circle_filled(tip, r * pulse, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a(k)));
        }
        painter.circle_filled(tip, 6.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a(1.0)));
        painter.circle_filled(tip, 3.0, Color32::from_rgba_unmultiplied(255, 255, 255, a(1.0)));
    }
}


/// Repeat board stationery over just the visible world coordinates in either direction.
pub(super) fn paint_board_template(p: &egui::Painter, page: &Page, origin: Pos2, visible: Rect, scale: f32) {
    if page.template == PaperTemplate::Blank {
        return;
    }
    let dotted = page.template == PaperTemplate::Dotted;
    let grid = page.template == PaperTemplate::Grid;
    let step = (if dotted { 6. } else if grid { 5. } else { page.template.line_spacing_mm() }) * scale;
    let color = page.theme.line_color().to_egui();
    let line_w = (0.32 * scale).clamp(0.6, 2.);
    let dot_r = (0.35 * scale).clamp(0.7, 2.);
    let start_x = visible.left() - (visible.left() - origin.x).rem_euclid(step);
    let start_y = visible.top() - (visible.top() - origin.y).rem_euclid(step);
    let rows = (visible.height() / step).ceil() as usize + 2;
    let cols = (visible.width() / step).ceil() as usize + 2;
    let mut mesh = egui::Mesh::default();
    if dotted {
        let verts_per_dot = if dot_r <= 1.25 { 4 } else { 9 };
        let idxs_per_dot = if dot_r <= 1.25 { 6 } else { 24 };
        mesh.vertices.reserve(rows * cols * verts_per_dot);
        mesh.indices.reserve(rows * cols * idxs_per_dot);
        for j in 0..rows {
            let y = start_y + j as f32 * step;
            for i in 0..cols {
                push_dot(&mut mesh, Pos2::new(start_x + i as f32 * step, y), dot_r, color);
            }
        }
    } else {
        let line_count = rows + if grid { cols } else { 0 };
        mesh.vertices.reserve(line_count * 4);
        mesh.indices.reserve(line_count * 6);
        for j in 0..rows {
            let y = start_y + j as f32 * step;
            push_quad(&mut mesh, Pos2::new(visible.left(), y), Pos2::new(visible.right(), y), line_w, color);
        }
        if grid {
            for i in 0..cols {
                let x = start_x + i as f32 * step;
                push_quad(&mut mesh, Pos2::new(x, visible.top()), Pos2::new(x, visible.bottom()), line_w, color);
            }
        }
    }
    p.add(EguiShape::mesh(mesh));
}
