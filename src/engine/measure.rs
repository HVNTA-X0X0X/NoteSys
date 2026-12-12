//! Geometric scale math, measurement evaluation, calibration, and caption formatting.

use crate::model::document::Page;
use crate::model::measurements::{LengthUnit, Measurement, MeasurementKind, PageScale};

/// Pick the active `PageScale` for a point on `page`: matching `ScaleViewport` first, else `page.scale`.
pub fn effective_scale(page: &Page, pt_mm: (f32, f32)) -> &PageScale {
    for vp in page.scale_viewports.iter().rev() {
        let [x0, y0, x1, y1] = vp.rect_mm;
        let (min_x, max_x) = (x0.min(x1), x0.max(x1));
        let (min_y, max_y) = (y0.min(y1), y0.max(y1));
        if pt_mm.0 >= min_x && pt_mm.0 <= max_x && pt_mm.1 >= min_y && pt_mm.1 <= max_y {
            return &vp.scale;
        }
    }
    &page.scale
}

pub fn polyline_length_mm(pts: &[(f32, f32)], closed: bool) -> f64 {
    if pts.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for w in pts.windows(2) {
        let (dx, dy) = ((w[1].0 - w[0].0) as f64, (w[1].1 - w[0].1) as f64);
        sum += (dx * dx + dy * dy).sqrt();
    }
    if closed && pts.len() >= 3 {
        let first = pts[0];
        let last = pts[pts.len() - 1];
        let (dx, dy) = ((first.0 - last.0) as f64, (first.1 - last.1) as f64);
        sum += (dx * dx + dy * dy).sqrt();
    }
    sum
}

pub fn rect_area_mm2(a: (f32, f32), b: (f32, f32)) -> f64 {
    ((b.0 - a.0).abs() as f64) * ((b.1 - a.1).abs() as f64)
}

/// Shoelace formula for arbitrary simple polygon vertices in page-space millimeters.
pub fn polygon_area_mm2(pts: &[(f32, f32)]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for i in 0..pts.len() {
        let j = (i + 1) % pts.len();
        sum += (pts[i].0 as f64) * (pts[j].1 as f64) - (pts[j].0 as f64) * (pts[i].1 as f64);
    }
    0.5 * sum.abs()
}

/// Geometric anchor point in page-space millimeters (for captions and leader lines).
pub fn measurement_anchor_mm(m: &Measurement) -> (f32, f32) {
    if m.points.is_empty() {
        return (0.0, 0.0);
    }
    if m.points.len() == 2 {
        return (
            (m.points[0].0 + m.points[1].0) * 0.5,
            (m.points[0].1 + m.points[1].1) * 0.5,
        );
    }
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    for &(x, y) in &m.points {
        sx += x;
        sy += y;
    }
    let n = m.points.len() as f32;
    (sx / n, sy / n)
}

pub fn format_scaled_value(value: f64, kind: MeasurementKind, unit: LengthUnit, precision: u8) -> String {
    let p = (precision as usize).min(6);
    match kind {
        MeasurementKind::LinearLength | MeasurementKind::PolylineLength | MeasurementKind::Perimeter => {
            format!("{value:.p$} {}", unit.suffix())
        }
        MeasurementKind::PolygonArea | MeasurementKind::RectangleArea => {
            format!("{value:.p$} {}\u{00b2}", unit.suffix())
        }
        MeasurementKind::Volume => {
            format!("{value:.p$} {}\u{00b3}", unit.suffix())
        }
        MeasurementKind::Count => {
            let n = value.round() as usize;
            if n == 1 {
                "1 count".to_string()
            } else {
                format!("{n} counts")
            }
        }
    }
}

/// Evaluate numeric value (in calibrated real units) and display caption for a `Measurement`.
pub fn evaluate_measurement(page: &Page, m: &Measurement) -> (f64, String) {
    let anchor = measurement_anchor_mm(m);
    let scale = effective_scale(page, anchor);
    let k = scale.real_units_per_mm.max(1e-9);
    let value = match m.kind {
        MeasurementKind::LinearLength => {
            if m.points.len() >= 2 {
                polyline_length_mm(&m.points[..2], false) * k
            } else {
                0.0
            }
        }
        MeasurementKind::PolylineLength => polyline_length_mm(&m.points, false) * k,
        MeasurementKind::Perimeter => polyline_length_mm(&m.points, true) * k,
        MeasurementKind::RectangleArea => {
            if m.points.len() >= 2 {
                rect_area_mm2(m.points[0], m.points[1]) * k * k
            } else {
                0.0
            }
        }
        MeasurementKind::PolygonArea => {
            if m.points.len() == 2 {
                rect_area_mm2(m.points[0], m.points[1]) * k * k
            } else {
                polygon_area_mm2(&m.points) * k * k
            }
        }
        MeasurementKind::Volume => {
            let area_mm2 = if m.points.len() == 2 {
                rect_area_mm2(m.points[0], m.points[1])
            } else {
                polygon_area_mm2(&m.points)
            };
            area_mm2 * k * k * m.depth_real.max(0.0)
        }
        MeasurementKind::Count => m.points.len() as f64,
    };

    let auto = format_scaled_value(value, m.kind, scale.unit, scale.precision);
    let caption = match m.custom_caption.as_deref().map(str::trim) {
        Some(c) if !c.is_empty() => format!("{c}: {auto}"),
        _ => auto,
    };
    (value, caption)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::RgbaColor;
    use crate::model::measurements::ScaleViewport;

    #[test]
    fn preset_and_two_point_calibration_math() {
        let cal = PageScale::from_two_points((0.0, 0.0), (50.0, 0.0), 10.0, LengthUnit::Meters, Some("Site"))
            .expect("valid two-point calibration");
        assert!((cal.real_units_per_mm - 0.2).abs() < 1e-9);
        assert_eq!(cal.name, "Site");
        assert!(PageScale::presets().len() >= 10);
    }

    #[test]
    fn measurement_kinds_and_viewport_scale_override() {
        let mut page = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        page.scale = PageScale {
            name: "1:100".into(),
            real_units_per_mm: 0.1,
            unit: LengthUnit::Meters,
            precision: 2,
        };
        page.scale_viewports.push(ScaleViewport {
            id: uuid::Uuid::new_v4(),
            name: "Detail".into(),
            rect_mm: [100.0, 100.0, 180.0, 180.0],
            scale: PageScale {
                name: "Detail 1:10".into(),
                real_units_per_mm: 0.01,
                unit: LengthUnit::Meters,
                precision: 2,
            },
        });

        let line = Measurement::new(MeasurementKind::LinearLength, vec![(10.0, 10.0), (30.0, 10.0)], RgbaColor::rgb(200, 0, 0));
        let (v_line, cap_line) = evaluate_measurement(&page, &line);
        assert!((v_line - 2.0).abs() < 1e-6);
        assert_eq!(cap_line, "2.00 m");

        // Inside viewport uses 0.01 m/mm -> 20mm = 0.20 m
        let vp_line = Measurement::new(MeasurementKind::LinearLength, vec![(110.0, 110.0), (130.0, 110.0)], RgbaColor::rgb(200, 0, 0));
        let (v_vp, cap_vp) = evaluate_measurement(&page, &vp_line);
        assert!((v_vp - 0.2).abs() < 1e-6);
        assert_eq!(cap_vp, "0.20 m");

        let mut poly = Measurement::new(
            MeasurementKind::PolygonArea,
            vec![(0.0, 0.0), (20.0, 0.0), (20.0, 30.0), (0.0, 30.0)],
            RgbaColor::rgb(0, 120, 200),
        );
        poly.custom_caption = Some("Room A".into());
        let (v_area, cap_area) = evaluate_measurement(&page, &poly);
        assert!((v_area - 6.0).abs() < 1e-6);
        assert_eq!(cap_area, "Room A: 6.00 m\u{00b2}");

        let mut vol = Measurement::new(
            MeasurementKind::Volume,
            vec![(0.0, 0.0), (20.0, 30.0)],
            RgbaColor::rgb(0, 120, 200),
        );
        vol.depth_real = 2.5;
        let (v_vol, cap_vol) = evaluate_measurement(&page, &vol);
        assert!((v_vol - 15.0).abs() < 1e-6);
        assert_eq!(cap_vol, "15.00 m\u{00b3}");

        let cnt = Measurement::new(
            MeasurementKind::Count,
            vec![(5.0, 5.0), (15.0, 15.0), (25.0, 25.0)],
            RgbaColor::rgb(200, 100, 0),
        );
        let (v_cnt, cap_cnt) = evaluate_measurement(&page, &cnt);
        assert!((v_cnt - 3.0).abs() < 1e-6);
        assert_eq!(cap_cnt, "3 counts");
    }
}
