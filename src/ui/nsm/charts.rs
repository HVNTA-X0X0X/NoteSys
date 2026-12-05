//! NSM UI Native Vector Analytics & Chart Engine.
//!
//! Deeply interlaced with NSM UI's shared surface spine (`paint_nsm_surface`), semantic palette,
//! zero-allocation `StackBuf<N>` formatting, `SmallVec` geometry buffers, and strict 4 px radii.

use egui::{
    Align2, Color32, CornerRadius, FontId, Frame, Id, Margin, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui, Vec2, pos2, vec2,
};

use super::StackBuf;
use crate::ui::theme::{
    accent_color, border_subtle, design_palette, is_dark, mono_family, semibold_family, text_muted,
    text_primary, text_secondary, token_color, top_highlight,
};

#[inline]
fn chart_card<R>(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    body: impl FnOnce(&mut Ui) -> R,
) -> R {
    let pal = design_palette();
    let resp = Frame::new()
        .fill(token_color(pal.surface_primary))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .stroke(Stroke::new(1.0_f32, token_color(pal.border_subtle)))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(title)
                        .size(13.0)
                        .family(semibold_family())
                        .color(text_primary()),
                );
                if let Some(sub) = subtitle {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(sub)
                                .size(11.0)
                                .family(mono_family())
                                .color(text_muted()),
                        );
                    });
                }
            });
            ui.add_space(8.0);
            body(ui)
        });
    if is_dark() {
        top_highlight(ui.painter(), resp.response.rect, 12.0, 18);
    }
    resp.inner
}

#[inline]
fn series_palette(idx: usize) -> Color32 {
    let pal = design_palette();
    match idx % 5 {
        0 => accent_color(),
        1 => token_color(pal.success),
        2 => token_color(pal.warning),
        3 => token_color(pal.danger),
        _ => text_secondary(),
    }
}

/// Area Chart Card with filled bands, grid hairlines, and zero-alloc hover crosshair inspection.
#[allow(dead_code)]
pub fn area_chart_card(
    ui: &mut Ui,
    id: Id,
    title: &str,
    subtitle: Option<&str>,
    values: &[f32],
    labels: &[&str],
) {
    let _ = id;
    chart_card(ui, title, subtitle, |ui| {
        let w = ui.available_width().max(160.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 112.0), Sense::hover());
        if !ui.is_rect_visible(rect) || values.is_empty() {
            return;
        }
        let p = ui.painter();
        let plot = Rect::from_min_max(
            pos2(rect.left() + 4.0, rect.top() + 8.0),
            pos2(rect.right() - 4.0, rect.bottom() - 18.0),
        );
        for g in 0..=2 {
            let gy = plot.top() + plot.height() * (g as f32 / 2.0);
            p.hline(plot.x_range(), gy, Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.55)));
        }

        let max_v = values.iter().copied().fold(0.0_f32, f32::max).max(1e-4);
        let n = values.len();
        let mut pts: smallvec::SmallVec<[Pos2; 64]> = smallvec::SmallVec::with_capacity(n);
        for (i, &v) in values.iter().enumerate() {
            let t = if n == 1 { 0.5 } else { i as f32 / (n - 1) as f32 };
            pts.push(pos2(
                plot.left() + t * plot.width(),
                plot.bottom() - (v.max(0.0) / max_v) * plot.height(),
            ));
        }
        let col = accent_color();
        for seg in pts.windows(2) {
            p.add(Shape::convex_polygon(
                vec![seg[0], seg[1], pos2(seg[1].x, plot.bottom()), pos2(seg[0].x, plot.bottom())],
                col.gamma_multiply(0.16),
                Stroke::NONE,
            ));
            p.line_segment([seg[0], seg[1]], Stroke::new(2.0_f32, col));
        }
        if n == 1 {
            p.circle_filled(pts[0], 3.0, col);
        }

        if let Some(pos) = resp.hover_pos()
            && plot.contains(pos)
        {
            use std::fmt::Write as _;
            let norm = ((pos.x - plot.left()) / plot.width().max(1.0)).clamp(0.0, 1.0);
            let idx = ((norm * (n.saturating_sub(1) as f32)).round() as usize).min(n - 1);
            let pt = pts[idx];
            p.vline(pt.x, plot.y_range(), Stroke::new(1.0_f32, col.gamma_multiply(0.5)));
            p.circle_filled(pt, 4.0, col);
            p.circle_stroke(pt, 4.0, Stroke::new(1.5_f32, Color32::WHITE));
            let mut tbuf = StackBuf::<40>::new();
            let lbl = labels.get(idx).copied().unwrap_or("");
            if lbl.is_empty() {
                let _ = write!(tbuf, "{:.1}", values[idx]);
            } else {
                let _ = write!(tbuf, "{lbl}: {:.1}", values[idx]);
            }
            p.text(
                pos2(pt.x.clamp(plot.left() + 36.0, plot.right() - 36.0), plot.top() - 2.0),
                Align2::CENTER_TOP,
                tbuf.as_str(),
                FontId::new(10.5, mono_family()),
                text_primary(),
            );
        }
        if let Some(&first) = labels.first() {
            p.text(pos2(plot.left(), rect.bottom() - 2.0), Align2::LEFT_BOTTOM, first, FontId::new(10.0, mono_family()), text_muted());
        }
        if labels.len() > 1 && let Some(&last) = labels.last() {
            p.text(pos2(plot.right(), rect.bottom() - 2.0), Align2::RIGHT_BOTTOM, last, FontId::new(10.0, mono_family()), text_muted());
        }
    });
}

/// Multi-series Line Chart Card with zero heap Vec allocations.
#[allow(dead_code)]
pub fn line_chart_card(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    primary: (&str, &[f32]),
    secondary: Option<(&str, &[f32])>,
) {
    chart_card(ui, title, subtitle, |ui| {
        let w = ui.available_width().max(160.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 104.0), Sense::hover());
        if !ui.is_rect_visible(rect) || primary.1.is_empty() {
            return;
        }
        let p = ui.painter();
        let plot = rect.shrink2(vec2(4.0, 12.0));
        let mut max_v = primary.1.iter().copied().fold(0.0_f32, f32::max);
        if let Some((_, s2)) = secondary {
            max_v = max_v.max(s2.iter().copied().fold(0.0_f32, f32::max));
        }
        let max_v = max_v.max(1e-4);
        for g in 0..=2 {
            let gy = plot.top() + plot.height() * (g as f32 / 2.0);
            p.hline(plot.x_range(), gy, Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.5)));
        }
        let draw_series = |vals: &[f32], col: Color32| {
            let n = vals.len();
            if n == 0 {
                return;
            }
            let pt_at = |i: usize, v: f32| {
                let t = if n == 1 { 0.5 } else { i as f32 / (n - 1) as f32 };
                pos2(plot.left() + t * plot.width(), plot.bottom() - (v.max(0.0) / max_v) * plot.height())
            };
            let mut prev = pt_at(0, vals[0]);
            for (i, &v) in vals.iter().enumerate().skip(1) {
                let cur = pt_at(i, v);
                p.line_segment([prev, cur], Stroke::new(2.0_f32, col));
                prev = cur;
            }
            p.circle_filled(prev, 3.5, col);
        };
        draw_series(primary.1, series_palette(0));
        if let Some((_, s2)) = secondary {
            draw_series(s2, series_palette(1));
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(RichText::new(primary.0).size(10.5).family(mono_family()).color(series_palette(0)));
            if let Some((lbl2, _)) = secondary {
                ui.label(RichText::new(lbl2).size(10.5).family(mono_family()).color(series_palette(1)));
            }
        });
    });
}

/// Horizontal ranked Bar List Card with zero-alloc `StackBuf` values.
#[allow(dead_code)]
pub fn bar_list_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, items: &[(&str, f32)]) {
    chart_card(ui, title, subtitle, |ui| {
        if items.is_empty() {
            ui.label(RichText::new("No data yet").size(12.0).color(text_muted()));
            return;
        }
        let max_v = items.iter().map(|(_, v)| *v).fold(0.0_f32, f32::max).max(1e-4);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (idx, &(label, val)) in items.iter().take(6).enumerate() {
                use std::fmt::Write as _;
                let frac = (val.max(0.0) / max_v).clamp(0.0, 1.0);
                let col = series_palette(idx);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 24.0), Sense::hover());
                let p = ui.painter();
                let hov_boost = if resp.hovered() { 0.30 } else { 0.22 };
                p.rect_filled(r, CornerRadius::same(4), border_subtle().gamma_multiply(0.35));
                let fill_r = Rect::from_min_size(r.min, vec2((r.width() * frac).max(4.0), r.height()));
                p.rect_filled(fill_r, CornerRadius::same(4), col.gamma_multiply(hov_boost));
                p.text(pos2(r.left() + 8.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.0), text_primary());
                let mut vbuf = StackBuf::<16>::new();
                let _ = write!(vbuf, "{:.0}", val);
                p.text(pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, vbuf.as_str(), FontId::new(11.5, mono_family()), text_secondary());
            }
        });
    });
}

/// Combo Chart Card (vertical columns + overlaid trend line, zero heap Vec allocations).
#[allow(dead_code)]
pub fn combo_chart_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, bars: &[f32], trend: &[f32]) {
    chart_card(ui, title, subtitle, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 104.0), Sense::hover());
        if !ui.is_rect_visible(rect) || bars.is_empty() {
            return;
        }
        let p = ui.painter();
        let plot = rect.shrink2(vec2(4.0, 8.0));
        let max_v = bars.iter().chain(trend.iter()).copied().fold(0.0_f32, f32::max).max(1e-4);
        let n = bars.len();
        let slot_w = plot.width() / n as f32;
        let bar_w = (slot_w * 0.56).clamp(4.0, 24.0);
        for (i, &v) in bars.iter().enumerate() {
            let bh = (v.max(0.0) / max_v) * plot.height();
            let cx = plot.left() + (i as f32 + 0.5) * slot_w;
            let br = Rect::from_min_max(pos2(cx - bar_w * 0.5, plot.bottom() - bh), pos2(cx + bar_w * 0.5, plot.bottom()));
            p.rect_filled(br, CornerRadius::same(4), series_palette(0).gamma_multiply(0.42));
        }
        if trend.len() >= 2 {
            let tn = trend.len();
            let pt_at = |i: usize, v: f32| {
                let t = i as f32 / (tn - 1) as f32;
                pos2(
                    plot.left() + (t * (n.saturating_sub(1) as f32) + 0.5) * slot_w,
                    plot.bottom() - (v.max(0.0) / max_v) * plot.height(),
                )
            };
            let mut prev = pt_at(0, trend[0]);
            for (i, &v) in trend.iter().enumerate().skip(1) {
                let cur = pt_at(i, v);
                p.line_segment([prev, cur], Stroke::new(2.0_f32, series_palette(1)));
                prev = cur;
            }
        }
    });
}

/// Activity Contributions Heatmap Card (7-row × N-week intensity matrix).
#[allow(dead_code)]
pub fn contributions_heatmap_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, daily_counts: &[u32]) {
    chart_card(ui, title, subtitle, |ui| {
        let weeks = (daily_counts.len().div_ceil(7)).clamp(8, 24);
        let gap = 3.0_f32;
        let cell = ((ui.available_width().max(140.0) - gap * (weeks as f32 - 1.0)) / weeks as f32).clamp(6.0, 14.0);
        let (rect, _) = ui.allocate_exact_size(
            vec2(weeks as f32 * cell + (weeks.saturating_sub(1) as f32) * gap, 7.0 * cell + 6.0 * gap),
            Sense::hover(),
        );
        if !ui.is_rect_visible(rect) {
            return;
        }
        let max_c = daily_counts.iter().copied().max().unwrap_or(1).max(1) as f32;
        let p = ui.painter();
        let base_col = border_subtle().gamma_multiply(0.45);
        let acc = accent_color();
        for w in 0..weeks {
            for d in 0..7 {
                let c = daily_counts.get(w * 7 + d).copied().unwrap_or(0);
                let fill = if c == 0 { base_col } else { acc.gamma_multiply((c as f32 / max_c).clamp(0.22, 1.0)) };
                p.rect_filled(
                    Rect::from_min_size(pos2(rect.left() + w as f32 * (cell + gap), rect.top() + d as f32 * (cell + gap)), Vec2::splat(cell)),
                    CornerRadius::same(2),
                    fill,
                );
            }
        }
    });
}

/// Radial Donut Chart Card with zero-alloc `StackBuf` center total and legend.
#[allow(dead_code)]
pub fn donut_chart_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, slices: &[(&str, f32)]) {
    chart_card(ui, title, subtitle, |ui| {
        use std::fmt::Write as _;
        let total: f32 = slices.iter().map(|(_, v)| v.max(0.0)).sum();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            let diam = 88.0_f32;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(diam), Sense::hover());
            let p = ui.painter();
            let center = rect.center();
            let rad = diam * 0.38;
            let stroke_w = 10.0_f32;
            p.circle_stroke(center, rad, Stroke::new(stroke_w, border_subtle().gamma_multiply(0.45)));
            if total > 1e-4 {
                let mut angle = -core::f32::consts::FRAC_PI_2;
                for (idx, &(_, val)) in slices.iter().enumerate() {
                    let frac = (val.max(0.0) / total).clamp(0.0, 1.0);
                    if frac <= 0.005 { continue; }
                    let sweep = frac * core::f32::consts::TAU;
                    let segs = ((sweep * 10.0).ceil() as usize).clamp(3, 36);
                    let col = series_palette(idx);
                    let mut prev = pos2(center.x + angle.cos() * rad, center.y + angle.sin() * rad);
                    for s in 1..=segs {
                        let a = angle + sweep * (s as f32 / segs as f32);
                        let cur = pos2(center.x + a.cos() * rad, center.y + a.sin() * rad);
                        p.line_segment([prev, cur], Stroke::new(stroke_w, col));
                        prev = cur;
                    }
                    angle += sweep;
                }
            }
            let mut tbuf = StackBuf::<16>::new();
            let _ = write!(tbuf, "{:.0}", total);
            p.text(center, Align2::CENTER_CENTER, tbuf.as_str(), FontId::new(14.0, mono_family()), text_primary());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (idx, &(lbl, val)) in slices.iter().take(5).enumerate() {
                    ui.horizontal(|ui| {
                        let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dr.center(), 3.5, series_palette(idx));
                        ui.label(RichText::new(lbl).size(11.5).color(text_secondary()));
                        let mut vbuf = StackBuf::<16>::new();
                        let _ = write!(vbuf, "{:.0}", val);
                        ui.label(RichText::new(vbuf.as_str()).size(11.0).family(mono_family()).color(text_primary()));
                    });
                }
            });
        });
    });
}

/// Multi-axis Radar Chart Card (e.g., Subject Mastery Radar).
#[allow(dead_code)]
pub fn radar_chart_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, axes: &[(&str, f32)]) {
    chart_card(ui, title, subtitle, |ui| {
        if axes.len() < 3 {
            ui.label(RichText::new("Add at least 3 subjects for radar view").size(12.0).color(text_muted()));
            return;
        }
        let diam = 136.0_f32;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(diam), diam), Sense::hover());
        if !ui.is_rect_visible(rect) { return; }
        let p = ui.painter();
        let center = rect.center();
        let rad = 46.0_f32;
        let n = axes.len();
        let grid_stroke = Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.55));
        for ring in 1..=3 {
            let r = rad * (ring as f32 / 3.0);
            for i in 0..n {
                let a0 = -core::f32::consts::FRAC_PI_2 + (i as f32 / n as f32) * core::f32::consts::TAU;
                let a1 = -core::f32::consts::FRAC_PI_2 + (((i + 1) % n) as f32 / n as f32) * core::f32::consts::TAU;
                p.line_segment(
                    [pos2(center.x + a0.cos() * r, center.y + a0.sin() * r), pos2(center.x + a1.cos() * r, center.y + a1.sin() * r)],
                    grid_stroke,
                );
            }
        }
        let mut poly: smallvec::SmallVec<[Pos2; 8]> = smallvec::SmallVec::with_capacity(n);
        for (i, &(lbl, val)) in axes.iter().enumerate() {
            let a = -core::f32::consts::FRAC_PI_2 + (i as f32 / n as f32) * core::f32::consts::TAU;
            let (ca, sa) = (a.cos(), a.sin());
            p.line_segment([center, pos2(center.x + ca * rad, center.y + sa * rad)], Stroke::new(1.0_f32, border_subtle().gamma_multiply(0.45)));
            let k = val.clamp(0.05, 1.0);
            poly.push(pos2(center.x + ca * rad * k, center.y + sa * rad * k));
            p.text(pos2(center.x + ca * (rad + 14.0), center.y + sa * (rad + 14.0)), Align2::CENTER_CENTER, lbl, FontId::new(10.0, mono_family()), text_muted());
        }
        let col = accent_color();
        for i in 0..n {
            let next = (i + 1) % n;
            p.add(Shape::convex_polygon(vec![center, poly[i], poly[next]], col.gamma_multiply(0.22), Stroke::NONE));
            p.line_segment([poly[i], poly[next]], Stroke::new(1.8_f32, col));
        }
    });
}

/// Scatter Plot Card.
#[allow(dead_code)]
pub fn scatter_chart_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, points: &[(f32, f32)], x_label: &str, y_label: &str) {
    chart_card(ui, title, subtitle, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(160.0), 104.0), Sense::hover());
        if !ui.is_rect_visible(rect) { return; }
        let p = ui.painter();
        let plot = Rect::from_min_max(pos2(rect.left() + 6.0, rect.top() + 8.0), pos2(rect.right() - 6.0, rect.bottom() - 18.0));
        p.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0_f32, border_subtle()));
        p.line_segment([plot.left_top(), plot.left_bottom()], Stroke::new(1.0_f32, border_subtle()));
        let col = accent_color();
        for &(x, y) in points.iter().take(128) {
            p.circle_filled(pos2(plot.left() + x.clamp(0.0, 1.0) * plot.width(), plot.bottom() - y.clamp(0.0, 1.0) * plot.height()), 3.2, col.gamma_multiply(0.8));
        }
        p.text(pos2(plot.left(), rect.bottom() - 2.0), Align2::LEFT_BOTTOM, y_label, FontId::new(10.0, mono_family()), text_muted());
        p.text(pos2(plot.right(), rect.bottom() - 2.0), Align2::RIGHT_BOTTOM, x_label, FontId::new(10.0, mono_family()), text_muted());
    });
}

/// Funnel Conversion Chart Card with zero-alloc `StackBuf` stage labels.
#[allow(dead_code)]
pub fn funnel_chart_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, stages: &[(&str, f32)]) {
    chart_card(ui, title, subtitle, |ui| {
        if stages.is_empty() { return; }
        let top_v = stages.iter().map(|(_, v)| *v).fold(0.0_f32, f32::max).max(1e-4);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (idx, &(lbl, val)) in stages.iter().take(5).enumerate() {
                use std::fmt::Write as _;
                let frac = (val.max(0.0) / top_v).clamp(0.12, 1.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(120.0), 22.0), Sense::hover());
                let p = ui.painter();
                let bar = Rect::from_center_size(r.center(), vec2(r.width() * frac, r.height()));
                let col = series_palette(idx);
                super::paint_nsm_surface(p, bar, 4, col.gamma_multiply(0.24), col.gamma_multiply(0.45), 14, false);
                let mut fbuf = StackBuf::<48>::new();
                let _ = write!(fbuf, "{lbl} · {:.0}", val);
                p.text(r.center(), Align2::CENTER_CENTER, fbuf.as_str(), FontId::new(11.0, mono_family()), text_primary());
            }
        });
    });
}

/// Sankey / Flow Diagram Card (zero heap Vec allocation).
#[allow(dead_code)]
pub fn sankey_chart_card(ui: &mut Ui, title: &str, subtitle: Option<&str>, flows: &[(&str, &str, f32)]) {
    chart_card(ui, title, subtitle, |ui| {
        if flows.is_empty() { return; }
        let max_v = flows.iter().map(|(_, _, v)| *v).fold(0.0_f32, f32::max).max(1e-4);
        let h = (flows.len().min(5) as f32 * 26.0 + 12.0).max(64.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(180.0), h), Sense::hover());
        if !ui.is_rect_visible(rect) { return; }
        let p = ui.painter();
        let left_x = rect.left() + 76.0;
        let right_x = rect.right() - 76.0;
        for (i, &(src, dst, val)) in flows.iter().take(5).enumerate() {
            let y = rect.top() + 16.0 + i as f32 * 24.0;
            let thick = (2.0 + (val.max(0.0) / max_v) * 8.0).clamp(2.0, 10.0);
            p.line_segment([pos2(left_x, y), pos2(right_x, y)], Stroke::new(thick, series_palette(i).gamma_multiply(0.32)));
            p.text(pos2(left_x - 6.0, y), Align2::RIGHT_CENTER, src, FontId::proportional(11.0), text_secondary());
            p.text(pos2(right_x + 6.0, y), Align2::LEFT_CENTER, dst, FontId::proportional(11.0), text_primary());
        }
    });
}

/// Live Uptime / Autosave Latency Sparkline Card with zero-alloc `StackBuf` subtitle.
#[allow(dead_code)]
pub fn uptime_sparkline_card(ui: &mut Ui, title: &str, samples_ms: &[f32], budget_ms: f32) {
    use std::fmt::Write as _;
    let avg = if samples_ms.is_empty() { 0.0 } else { samples_ms.iter().sum::<f32>() / samples_ms.len() as f32 };
    let mut sbuf = StackBuf::<48>::new();
    let _ = write!(sbuf, "avg {avg:.1} ms · budget {budget_ms:.0} ms");
    chart_card(ui, title, Some(sbuf.as_str()), |ui| {
        let count = samples_ms.len().clamp(12, 32);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width().max(140.0), 32.0), Sense::hover());
        if !ui.is_rect_visible(rect) { return; }
        let pal = design_palette();
        let p = ui.painter();
        let gap = 2.0_f32;
        let bar_w = ((rect.width() - gap * (count as f32 - 1.0)) / count as f32).max(2.0);
        let max_ms = budget_ms.max(samples_ms.iter().copied().fold(0.0_f32, f32::max)).max(1.0);
        for i in 0..count {
            let val = samples_ms.get(i).copied().unwrap_or(0.0);
            let col = if samples_ms.get(i).is_none() { border_subtle().gamma_multiply(0.45) }
                else if val > budget_ms { token_color(pal.danger) }
                else if val > budget_ms * 0.75 { token_color(pal.warning) }
                else { token_color(pal.success) };
            let bh = if samples_ms.get(i).is_none() { 6.0 } else { ((val / max_ms) * rect.height()).clamp(6.0, rect.height()) };
            let x = rect.left() + i as f32 * (bar_w + gap);
            p.rect_filled(Rect::from_min_max(pos2(x, rect.bottom() - bh), pos2(x + bar_w, rect.bottom())), CornerRadius::same(2), col);
        }
    });
}
