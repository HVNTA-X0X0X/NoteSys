//! Page scale calibration, multi-viewport scale regions, and vector measurement annotations.

use std::collections::HashMap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ink::{Aabb, AnnotationReply, RgbaColor};

/// Real-world unit displayed by measurements on a calibrated page.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum LengthUnit {
    #[default]
    Millimeters,
    Centimeters,
    Meters,
    Kilometers,
    Inches,
    Feet,
    Yards,
}

impl LengthUnit {
    pub const ALL: [LengthUnit; 7] = [
        Self::Millimeters,
        Self::Centimeters,
        Self::Meters,
        Self::Kilometers,
        Self::Inches,
        Self::Feet,
        Self::Yards,
    ];

    pub fn suffix(self) -> &'static str {
        match self {
            Self::Millimeters => "mm",
            Self::Centimeters => "cm",
            Self::Meters => "m",
            Self::Kilometers => "km",
            Self::Inches => "in",
            Self::Feet => "ft",
            Self::Yards => "yd",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Millimeters => "Millimeters (mm)",
            Self::Centimeters => "Centimeters (cm)",
            Self::Meters => "Meters (m)",
            Self::Kilometers => "Kilometers (km)",
            Self::Inches => "Inches (in)",
            Self::Feet => "Feet (ft)",
            Self::Yards => "Yards (yd)",
        }
    }
}

/// Calibrated scale converting page-space millimeters into real-world units.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PageScale {
    pub name: String,
    pub real_units_per_mm: f64,
    pub unit: LengthUnit,
    pub precision: u8,
}

impl Default for PageScale {
    fn default() -> Self {
        Self {
            name: "1:1 (mm)".to_string(),
            real_units_per_mm: 1.0,
            unit: LengthUnit::Millimeters,
            precision: 2,
        }
    }
}

impl PageScale {
    pub fn presets() -> Vec<PageScale> {
        vec![
            Self::default(),
            Self { name: "1:1 (cm)".into(), real_units_per_mm: 0.1, unit: LengthUnit::Centimeters, precision: 2 },
            Self { name: "1:10 (m)".into(), real_units_per_mm: 0.01, unit: LengthUnit::Meters, precision: 2 },
            Self { name: "1:20 (m)".into(), real_units_per_mm: 0.02, unit: LengthUnit::Meters, precision: 2 },
            Self { name: "1:50 (m)".into(), real_units_per_mm: 0.05, unit: LengthUnit::Meters, precision: 2 },
            Self { name: "1:100 (m)".into(), real_units_per_mm: 0.1, unit: LengthUnit::Meters, precision: 2 },
            Self { name: "1:200 (m)".into(), real_units_per_mm: 0.2, unit: LengthUnit::Meters, precision: 2 },
            Self { name: "1:1 (in)".into(), real_units_per_mm: 1.0 / 25.4, unit: LengthUnit::Inches, precision: 2 },
            Self { name: "1/4\" = 1'".into(), real_units_per_mm: 1.0 / 6.35, unit: LengthUnit::Feet, precision: 2 },
            Self { name: "1/8\" = 1'".into(), real_units_per_mm: 1.0 / 3.175, unit: LengthUnit::Feet, precision: 2 },
            Self { name: "1\" = 10'".into(), real_units_per_mm: 10.0 / 25.4, unit: LengthUnit::Feet, precision: 2 },
        ]
    }

    /// Calibrate scale from two known page points (in mm) separated by `known_real_len`.
    pub fn from_two_points(
        p1_mm: (f32, f32),
        p2_mm: (f32, f32),
        known_real_len: f64,
        unit: LengthUnit,
        name: Option<&str>,
    ) -> Option<Self> {
        let dist_mm = ((p2_mm.0 - p1_mm.0) as f64).hypot((p2_mm.1 - p1_mm.1) as f64);
        if dist_mm < 0.05 || !known_real_len.is_finite() || known_real_len <= 0.0 {
            return None;
        }
        Some(Self {
            name: name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("Calibrated ({known_real_len:.2} {})", unit.suffix())),
            real_units_per_mm: known_real_len / dist_mm,
            unit,
            precision: 2,
        })
    }
}

/// Optional localized scale region on a page (e.g., an enlarged detail inset with its own scale).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ScaleViewport {
    pub id: Uuid,
    pub name: String,
    /// `[min_x_mm, min_y_mm, max_x_mm, max_y_mm]`
    pub rect_mm: [f32; 4],
    pub scale: PageScale,
}

impl Default for ScaleViewport {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Detail Viewport".to_string(),
            rect_mm: [0.0, 0.0, 80.0, 80.0],
            scale: PageScale::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum MeasurementKind {
    #[default]
    LinearLength,
    PolylineLength,
    Perimeter,
    PolygonArea,
    RectangleArea,
    Volume,
    Count,
}

impl MeasurementKind {
    pub const ALL: [MeasurementKind; 7] = [
        Self::LinearLength,
        Self::PolylineLength,
        Self::Perimeter,
        Self::PolygonArea,
        Self::RectangleArea,
        Self::Volume,
        Self::Count,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LinearLength => "Length",
            Self::PolylineLength => "Polyline Length",
            Self::Perimeter => "Perimeter",
            Self::PolygonArea => "Polygon Area",
            Self::RectangleArea => "Rectangle Area",
            Self::Volume => "Volume",
            Self::Count => "Count",
        }
    }
}

/// Vector measurement annotation stored in page-space millimeters.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Measurement {
    pub id: Uuid,
    pub kind: MeasurementKind,
    pub points: Vec<(f32, f32)>,
    pub depth_real: f64,
    pub color: RgbaColor,
    pub stroke_width_mm: f32,
    pub opacity: f32,
    pub show_caption: bool,
    pub custom_caption: Option<String>,
    pub leader_anchor_mm: Option<(f32, f32)>,
    pub author: String,
    pub layer_id: Option<Uuid>,
    pub replies: Vec<AnnotationReply>,
    pub custom_fields: HashMap<String, String>,
    pub created_at: DateTime<Utc>,
}

impl Default for Measurement {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: MeasurementKind::LinearLength,
            points: Vec::new(),
            depth_real: 1.0,
            color: RgbaColor::rgb(217, 70, 39),
            stroke_width_mm: 0.45,
            opacity: 1.0,
            show_caption: true,
            custom_caption: None,
            leader_anchor_mm: None,
            author: String::new(),
            layer_id: None,
            replies: Vec::new(),
            custom_fields: HashMap::new(),
            created_at: Utc::now(),
        }
    }
}

impl Measurement {
    pub fn new(kind: MeasurementKind, points: Vec<(f32, f32)>, color: RgbaColor) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            points,
            color,
            created_at: Utc::now(),
            ..Self::default()
        }
    }

    pub fn bounding_box(&self) -> Aabb {
        let mut box_mm = Aabb::empty();
        for &(x, y) in &self.points {
            box_mm.expand_point(x, y, 2.0);
        }
        if let Some((lx, ly)) = self.leader_anchor_mm {
            box_mm.expand_point(lx, ly, 4.0);
        }
        box_mm
    }
}
