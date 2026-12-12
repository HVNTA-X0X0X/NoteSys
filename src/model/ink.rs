use std::collections::HashMap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

fn de_f32_or_null<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<f32>::deserialize(deserializer)?.unwrap_or(0.0))
}

/// Axis-Aligned Bounding Box in page-space millimeters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Aabb {
    #[serde(deserialize_with = "de_f32_or_null")]
    pub min_x: f32,
    #[serde(deserialize_with = "de_f32_or_null")]
    pub min_y: f32,
    #[serde(deserialize_with = "de_f32_or_null")]
    pub max_x: f32,
    #[serde(deserialize_with = "de_f32_or_null")]
    pub max_y: f32,
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            min_x: f32::INFINITY,
            min_y: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            max_y: f32::NEG_INFINITY,
        }
    }

    pub fn from_point(x: f32, y: f32, pad: f32) -> Self {
        Self {
            min_x: x - pad,
            min_y: y - pad,
            max_x: x + pad,
            max_y: y + pad,
        }
    }

    pub fn from_rect(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            min_x: x.min(x + w),
            min_y: y.min(y + h),
            max_x: x.max(x + w),
            max_y: y.max(y + h),
        }
    }

    pub fn expand_point(&mut self, x: f32, y: f32, pad: f32) {
        self.min_x = self.min_x.min(x - pad);
        self.min_y = self.min_y.min(y - pad);
        self.max_x = self.max_x.max(x + pad);
        self.max_y = self.max_y.max(y + pad);
    }

    pub fn union(&self, other: &Aabb) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    pub fn merge(&mut self, other: &Aabb) {
        *self = self.union(other);
    }

    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }

    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    pub fn width(&self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }

    pub fn height(&self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }

    pub fn center(&self) -> (f32, f32) {
        (
            (self.min_x + self.max_x) * 0.5,
            (self.min_y + self.max_y) * 0.5,
        )
    }

    pub fn is_valid(&self) -> bool {
        self.min_x <= self.max_x && self.min_y <= self.max_y && self.min_x.is_finite()
    }
}

/// RGBA color stored as 0..=255 bytes.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    /// Dark-paper policy (from nebo-rs `HslColorInversionPolicy`): flip lightness into a readable
    /// range while keeping hue, so black ink turns off-white and coloured ink stays coloured.
    pub fn adapt_for_dark(self) -> Self {
        let (r, g, b) = (self.r as f32 / 255.0, self.g as f32 / 255.0, self.b as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) * 0.5;
        let d = max - min;
        let (mut h, mut sat) = (0.0f32, 0.0f32);
        if d > 1e-6 {
            sat = d / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6);
            h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } * 60.0;
        }
        let nl = (1.0 - l).clamp(0.18, 0.92);
        if sat > 0.15 {
            sat = (sat * 1.05).min(1.0);
        }
        let c = (1.0 - (2.0 * nl - 1.0).abs()) * sat;
        let hp = h / 60.0;
        let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
        let (r1, g1, b1) = match hp as u32 { 0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x), 3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x) };
        let m = nl - c * 0.5;
        let to8 = |v: f32| ((v + m).clamp(0.0, 1.0) * 255.0).round() as u8;
        Self { r: to8(r1), g: to8(g1), b: to8(b1), a: self.a }
    }

    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    #[cfg(feature = "egui")]
    pub fn to_egui(self) -> egui::Color32 {
        egui::Color32::from_rgba_unmultiplied(self.r, self.g, self.b, self.a)
    }

    #[cfg(feature = "egui")]
    pub fn from_egui(c: egui::Color32) -> Self {
        let [r, g, b, a] = c.to_srgba_unmultiplied();
        Self { r, g, b, a }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn from_hex(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        if s.len() == 6 && s.is_ascii() {
            let r = u8::from_str_radix(&s[0..2], 16).ok()?;
            let g = u8::from_str_radix(&s[2..4], 16).ok()?;
            let b = u8::from_str_radix(&s[4..6], 16).ok()?;
            Some(Self::rgb(r, g, b))
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PenTool {
    FountainPen,
    BallpointPen,
    BrushPen,
    Pencil,
    /// Technical fineliner: one constant, hairline-to-fine width regardless of pressure, speed or tilt.
    Fineliner,
    /// Chisel nib: width follows stroke direction relative to a fixed 45 degree nib angle.
    Calligraphy,
    Highlighter,
}

impl PenTool {
    pub fn label(self) -> &'static str {
        match self {
            PenTool::FountainPen => "Fountain Pen",
            PenTool::BallpointPen => "Ballpoint Pen",
            PenTool::BrushPen => "Brush Pen",
            PenTool::Pencil => "Pencil",
            PenTool::Fineliner => "Technical Fineliner",
            PenTool::Calligraphy => "Calligraphy Pen",
            PenTool::Highlighter => "Highlighter",
        }
    }

    pub fn is_highlighter(self) -> bool {
        matches!(self, PenTool::Highlighter)
    }

    pub fn default_z_layer(self) -> i32 {
        match self {
            PenTool::Highlighter => 0,
            _ => 10,
        }
    }
}

/// Single sampled point along a vector stroke in page-space millimeters.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct StrokeSample {
    pub x: f32,
    pub y: f32,
    /// Normalized pressure in 0.0..=1.0
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub timestamp_ms: u64,
}

impl Default for StrokeSample {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 }
    }
}

fn is_default_pencil_grade(g: &crate::engine::graphite::PencilGrade) -> bool {
    *g == crate::engine::graphite::PencilGrade::default()
}

/// Immutable vector stroke stored in page-space coordinates (millimeters).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Stroke {
    pub id: Uuid,
    pub tool: PenTool,
    pub color: RgbaColor,
    pub base_width_mm: f32,
    pub z_layer: i32,
    pub aabb: Aabb,
    /// Shared immutable-by-default sample buffer: cloning a stroke (undo snapshots) is O(1).
    pub samples: std::sync::Arc<Vec<StrokeSample>>,
    /// Which pencil this was drawn with (only meaningful for `PenTool::Pencil`). Older files
    /// without the field load as HB.
    #[serde(default, skip_serializing_if = "is_default_pencil_grade")]
    pub pencil_grade: crate::engine::graphite::PencilGrade,
    /// An imported (Procreate) brush, by library id. Takes precedence over `pencil_grade`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brush: Option<Uuid>,
    /// Optional audio recording ID & millisecond offset when drawn during audio recording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_clip_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_offset_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

impl Default for Stroke {
    fn default() -> Self {
        Self::new(PenTool::BallpointPen, RgbaColor::rgb(20, 20, 24), 0.5, Vec::new())
    }
}

impl Stroke {
    pub fn new(
        tool: PenTool,
        color: RgbaColor,
        base_width_mm: f32,
        samples: Vec<StrokeSample>,
    ) -> Self {
        let color = if tool.is_highlighter() && color.a > 120 {
            color.with_alpha(92) // ~36% translucent underlay
        } else {
            color
        };
        let mut s = Self {
            id: Uuid::new_v4(),
            tool,
            color,
            base_width_mm,
            z_layer: tool.default_z_layer(),
            aabb: Aabb::empty(),
            samples: std::sync::Arc::new(samples),
            pencil_grade: Default::default(),
            brush: None,
            audio_clip_id: None,
            audio_offset_ms: None,
            group_id: None,
            layer_id: None,
        };
        s.recompute_aabb();
        s
    }

    pub fn recompute_aabb(&mut self) {
        let mut aabb = Aabb::empty();
        let pad = self.base_width_mm * 1.3 + 0.5;
        for pt in self.samples.iter() {
            aabb.expand_point(pt.x, pt.y, pad);
        }
        self.aabb = aabb;
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        for pt in std::sync::Arc::make_mut(&mut self.samples).iter_mut() {
            pt.x += dx;
            pt.y += dy;
        }
        self.recompute_aabb();
    }

    pub fn transform(&mut self, cx: f32, cy: f32, scale_x: f32, scale_y: f32, angle_rad: f32) {
        let (sin_a, cos_a) = angle_rad.sin_cos();
        for pt in std::sync::Arc::make_mut(&mut self.samples).iter_mut() {
            let rx = (pt.x - cx) * scale_x;
            let ry = (pt.y - cy) * scale_y;
            pt.x = cx + rx * cos_a - ry * sin_a;
            pt.y = cy + rx * sin_a + ry * cos_a;
        }
        let avg_scale = (scale_x.abs() + scale_y.abs()) * 0.5;
        self.base_width_mm = (self.base_width_mm * avg_scale).clamp(0.1, 30.0);
        self.recompute_aabb();
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShapeKind {
    Line,
    Arrow,
    /// An arrow with a head at each end.
    DoubleArrow,
    Rectangle,
    Circle,
    Ellipse,
    Triangle,
    Polygon,
    /// Tool kinds: dragging one out makes a regular `Polygon` of five or six sides.
    Pentagon,
    Hexagon,
    /// Flowchart tool kinds: dragging one out stores a `Polygon` (decision, data, start/end).
    Diamond,
    Parallelogram,
    Terminator,
    /// Three points on the arc: start, a point on its middle, end.
    Arc,
    /// Box corners plus the tail tip: `[min, max, tip]`.
    SpeechBubble,
    /// Flowchart connector (a routed polyline) with an arrowhead at its end, at both ends, or none.
    /// It is also the tool kind: dragging one out glues its ends to the shapes it starts and ends on.
    Connector,
    ConnectorBoth,
    ConnectorPlain,
    /// Scalloped revision-cloud rectangle `[min, max]`.
    CloudedRectangle,
    /// Open multi-vertex polyline `[p0, p1, ...]`.
    Polyline,
    /// Rectangular callout box with leader tail `[min, max, tip]`.
    CalloutBox,
}

impl ShapeKind {
    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Line => "Line",
            ShapeKind::Arrow => "Arrow",
            ShapeKind::Rectangle => "Rectangle",
            ShapeKind::Circle => "Circle",
            ShapeKind::Ellipse => "Ellipse",
            ShapeKind::Triangle => "Triangle",
            ShapeKind::Polygon => "Polygon",
            ShapeKind::DoubleArrow => "Double arrow",
            ShapeKind::Pentagon => "Pentagon",
            ShapeKind::Hexagon => "Hexagon",
            ShapeKind::Diamond => "Decision",
            ShapeKind::Parallelogram => "Data",
            ShapeKind::Terminator => "Start / End",
            ShapeKind::Arc => "Arc",
            ShapeKind::SpeechBubble => "Speech bubble",
            ShapeKind::Connector => "Connector",
            ShapeKind::ConnectorBoth => "Two-way connector",
            ShapeKind::ConnectorPlain => "Connector without arrow",
            ShapeKind::CloudedRectangle => "Cloud",
            ShapeKind::Polyline => "Polyline",
            ShapeKind::CalloutBox => "Callout",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DashStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
}

impl DashStyle {
    pub const ALL: [DashStyle; 4] = [Self::Solid, Self::Dashed, Self::Dotted, Self::DashDot];
    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Dashed => "Dashed",
            Self::Dotted => "Dotted",
            Self::DashDot => "Dash-Dot",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum HatchPattern {
    #[default]
    None,
    Diagonal45,
    Diagonal135,
    CrossHatch,
    Horizontal,
    Vertical,
    Dots,
}

impl HatchPattern {
    pub const ALL: [HatchPattern; 7] = [
        Self::None,
        Self::Diagonal45,
        Self::Diagonal135,
        Self::CrossHatch,
        Self::Horizontal,
        Self::Vertical,
        Self::Dots,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "No Hatch",
            Self::Diagonal45 => "Diag 45\u{00b0}",
            Self::Diagonal135 => "Diag 135\u{00b0}",
            Self::CrossHatch => "Cross",
            Self::Horizontal => "Horizontal",
            Self::Vertical => "Vertical",
            Self::Dots => "Dotted",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ArrowHead {
    #[default]
    None,
    Open,
    Closed,
    Diamond,
    Circle,
    Slash,
}

impl ArrowHead {
    pub const ALL: [ArrowHead; 6] = [Self::None, Self::Open, Self::Closed, Self::Diamond, Self::Circle, Self::Slash];
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Open => "Open",
            Self::Closed => "Closed",
            Self::Diamond => "Diamond",
            Self::Circle => "Circle",
            Self::Slash => "Slash",
        }
    }
}

/// Threaded annotation reply shared across markups, shapes, measurements, and notes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AnnotationReply {
    pub id: Uuid,
    pub author: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
}

fn default_one() -> f32 {
    1.0
}

/// Clean geometric vector shape (either drawn with Shapes tool or snapped via Draw & Hold).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorShape {
    pub id: Uuid,
    pub kind: ShapeKind,
    /// Control points in page-space mm:
    /// - Line / Arrow: [start, end]
    /// - Rectangle / Ellipse / Circle / CloudedRectangle: [top_left, bottom_right]
    /// - Triangle / Polygon / Polyline: vertices
    /// - CalloutBox / SpeechBubble: [min, max, tip]
    pub points: Vec<(f32, f32)>,
    pub stroke_color: RgbaColor,
    pub fill_color: Option<RgbaColor>,
    pub stroke_width_mm: f32,
    #[serde(default)]
    pub dash: DashStyle,
    #[serde(default)]
    pub hatch: HatchPattern,
    #[serde(default)]
    pub start_arrow: ArrowHead,
    #[serde(default)]
    pub end_arrow: ArrowHead,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub callout_text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<AnnotationReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
    #[serde(default)]
    pub author: String,
}

impl Default for VectorShape {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: ShapeKind::Line,
            points: Vec::new(),
            stroke_color: RgbaColor::rgb(20, 22, 26),
            fill_color: None,
            stroke_width_mm: 0.7,
            dash: DashStyle::Solid,
            hatch: HatchPattern::None,
            start_arrow: ArrowHead::None,
            end_arrow: ArrowHead::None,
            opacity: 1.0,
            callout_text: None,
            replies: Vec::new(),
            layer_id: None,
            author: String::new(),
        }
    }
}

impl VectorShape {
    pub fn simple(
        kind: ShapeKind,
        points: Vec<(f32, f32)>,
        stroke_color: RgbaColor,
        fill_color: Option<RgbaColor>,
        stroke_width_mm: f32,
    ) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            points,
            stroke_color,
            fill_color,
            stroke_width_mm,
            ..Default::default()
        }
    }
    #[allow(dead_code)]
    pub fn aabb(&self) -> Aabb {
        let mut a = Aabb::empty();
        let pad = self.stroke_width_mm + 1.0;
        for &(x, y) in &self.points {
            a.expand_point(x, y, pad);
        }
        a
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        for p in &mut self.points {
            p.0 += dx;
            p.1 += dy;
        }
    }

    pub fn transform(&mut self, cx: f32, cy: f32, scale_x: f32, scale_y: f32, angle_rad: f32) {
        let (sin_a, cos_a) = angle_rad.sin_cos();
        for p in &mut self.points {
            let rx = (p.0 - cx) * scale_x;
            let ry = (p.1 - cy) * scale_y;
            p.0 = cx + rx * cos_a - ry * sin_a;
            p.1 = cy + rx * sin_a + ry * cos_a;
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Comment attached to a sticky note or text box.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommentEntry {
    pub id: Uuid,
    pub author: String,
    pub body: String,
    pub timestamp: String,
}

/// Layered rich text box positioned freely on a page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextBox {
    pub id: Uuid,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub text: String,
    pub font_size_pt: f32,
    pub color: RgbaColor,
    pub background: Option<RgbaColor>,
    pub bold: bool,
    pub italic: bool,
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub align: TextAlign,
    #[serde(default)]
    pub comments: Vec<CommentEntry>,
    /// Clockwise rotation about the box centre, degrees.
    #[serde(default)]
    pub rotation_deg: f32,
    /// Stacking order among text boxes: higher is drawn on top.
    #[serde(default)]
    pub z: i32,
    /// A font family installed on the computer; `None` is the app font.
    #[serde(default)]
    pub font: Option<String>,
    /// Line height as a multiple of the normal one (1.0).
    #[serde(default = "default_line_spacing")]
    pub line_spacing: f32,
    /// Extra space between letters, in points.
    #[serde(default)]
    pub letter_spacing: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
    /// Optional audio recording link so clicking a typed note seeks the lecture recording (C011/G023).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_clip_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_offset_ms: Option<u64>,
}

impl Default for TextBox {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 18.0,
            text: String::new(),
            font_size_pt: 14.0,
            color: RgbaColor::rgb(20, 22, 26),
            background: None,
            bold: false,
            italic: false,
            underline: false,
            align: TextAlign::Left,
            comments: Vec::new(),
            rotation_deg: 0.0,
            z: 0,
            font: None,
            line_spacing: 1.0,
            letter_spacing: 0.0,
            layer_id: None,
            audio_clip_id: None,
            audio_offset_ms: None,
        }
    }
}

fn default_line_spacing() -> f32 {
    1.0
}

impl TextBox {
    /// Bounding box of the box, including its rotation about the centre.
    #[allow(dead_code)]
    pub fn aabb(&self) -> Aabb {
        let a = self.rotation_deg.rem_euclid(360.0);
        if a.abs() < 0.01 {
            return Aabb::from_rect(self.x, self.y, self.width, self.height);
        }
        let (s, c) = a.to_radians().sin_cos();
        let (w, h) = (self.width * c.abs() + self.height * s.abs(), self.width * s.abs() + self.height * c.abs());
        let (cx, cy) = (self.x + self.width * 0.5, self.y + self.height * 0.5);
        Aabb::from_rect(cx - w * 0.5, cy - h * 0.5, w, h)
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

/// Colored sticky note with optional comment thread.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StickyNote {
    pub id: Uuid,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub color: RgbaColor,
    #[serde(default)]
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub comments: Vec<CommentEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

impl Default for StickyNote {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            x: 0.0,
            y: 0.0,
            width: 54.0,
            height: 44.0,
            color: RgbaColor::rgb(255, 235, 120),
            title: String::new(),
            text: String::new(),
            collapsed: false,
            comments: Vec::new(),
            layer_id: None,
        }
    }
}

impl StickyNote {
    #[allow(dead_code)]
    pub fn aabb(&self) -> Aabb {
        Aabb::from_rect(self.x, self.y, self.width, self.height)
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

/// On-device recognized handwriting span (Smart Ink) linking stroke IDs to searchable/editable text.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecognizedInkSpan {
    pub id: Uuid,
    pub stroke_ids: Vec<Uuid>,
    pub bounds: Aabb,
    pub text: String,
    pub is_math: bool,
    #[serde(default)]
    pub math_solution: Option<String>,
}

/// A line of printed text found on a picture or scanned page by OCR, searchable like PDF text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OcrSpan {
    pub text: String,
    pub bounds: Aabb,
    /// Mean confidence of the characters, 0..1.
    #[serde(default)]
    pub confidence: f32,
}

/// An answer Math Assist wrote next to a handwritten expression.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MathResult {
    pub id: Uuid,
    /// The strokes of the expression; if any of them goes, the answer goes too.
    pub source_ids: Vec<Uuid>,
    /// The strokes of the answer (empty when it is a text box instead).
    pub result_ids: Vec<Uuid>,
    #[serde(default)]
    pub text_box: Option<Uuid>,
    pub expr: String,
    pub answer: String,
    pub steps: Vec<String>,
    #[serde(default)]
    pub check: Vec<String>,
    /// Where the answer is on the page, mm.
    pub bounds: Aabb,
}

/// Pasted or inserted raster image on a page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageImage {
    pub id: Uuid,
    /// Relative asset key inside `assets/` (e.g. `img_<uuid>.png`)
    pub asset_name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub rotation_deg: f32,
    /// Optional normalized UV crop rect `[u0, v0, u1, v1]` in `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop_uv: Option<[f32; 4]>,
    /// Original LaTeX expression when generated by the equation editor (allows re-editing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latex_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

impl Default for PageImage {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            asset_name: String::new(),
            x: 0.0,
            y: 0.0,
            width: 60.0,
            height: 60.0,
            rotation_deg: 0.0,
            crop_uv: None,
            latex_source: None,
            layer_id: None,
        }
    }
}

impl PageImage {
    #[allow(dead_code)]
    pub fn aabb(&self) -> Aabb {
        Aabb::from_rect(self.x, self.y, self.width, self.height)
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        self.x += dx;
        self.y += dy;
    }
}

/// PDF text markup kind (highlight, underline, strikeout, squiggly underline).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TextMarkupKind {
    Highlight,
    Underline,
    Strikeout,
    Squiggly,
}

impl TextMarkupKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Highlight => "Highlight",
            Self::Underline => "Underline",
            Self::Strikeout => "Strikeout",
            Self::Squiggly => "Squiggly",
        }
    }
}

/// Text review markup bound to page quad rectangles `[x0, y0, x1, y1]` in mm.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextMarkup {
    pub id: Uuid,
    pub kind: TextMarkupKind,
    pub quads_mm: Vec<[f32; 4]>,
    pub color: RgbaColor,
    #[serde(default = "default_one")]
    pub opacity: f32,
    #[serde(default)]
    pub text_excerpt: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub author: String,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replies: Vec<AnnotationReply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub custom_fields: HashMap<String, String>,
}

impl TextMarkup {
    pub fn aabb(&self) -> Aabb {
        let mut a = Aabb::empty();
        for &[x0, y0, x1, y1] in &self.quads_mm {
            a.expand_point(x0, y0, 0.5);
            a.expand_point(x1, y1, 0.5);
        }
        a
    }
}

/// Direct inline PDF text replacement mask + edited string.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PdfTextOverride {
    pub id: Uuid,
    pub rect_mm: [f32; 4],
    pub original_text: String,
    pub replacement_text: String,
    pub font_size_pt: f32,
    pub color: RgbaColor,
    pub bg_color: RgbaColor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HyperlinkTarget {
    Page(usize),
    ExternalUrl(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PageHyperlink {
    pub id: Uuid,
    pub rect_mm: [f32; 4],
    #[serde(default)]
    pub label: String,
    pub target: HyperlinkTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

/// Study occlusion tape strip placed over definitions/diagrams.
/// Tapping a strip toggles `revealed` so users can self-test.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TapeStrip {
    pub id: Uuid,
    pub points: Vec<(f32, f32)>,
    pub width_mm: f32,
    pub color: RgbaColor,
    pub revealed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_id: Option<Uuid>,
}

impl Default for TapeStrip {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            points: Vec::new(),
            width_mm: 5.0,
            color: RgbaColor::rgb(255, 224, 90),
            revealed: false,
            layer_id: None,
        }
    }
}

impl TapeStrip {
    pub fn translate(&mut self, dx: f32, dy: f32) {
        for (x, y) in &mut self.points { *x += dx; *y += dy; }
    }

    #[allow(dead_code)]
    pub fn aabb(&self) -> Aabb {
        let mut a = Aabb::empty();
        let pad = self.width_mm * 0.6 + 1.0;
        for &(x, y) in &self.points {
            a.expand_point(x, y, pad);
        }
        a
    }

    pub fn contains_point(&self, px: f32, py: f32) -> bool {
        let half = self.width_mm * 0.6 + 1.5;
        if self.points.len() == 1 {
            let (x, y) = self.points[0];
            return ((px - x).powi(2) + (py - y).powi(2)).sqrt() <= half;
        }
        for w in self.points.windows(2) {
            if dist_point_to_segment(px, py, w[0].0, w[0].1, w[1].0, w[1].1) <= half {
                return true;
            }
        }
        false
    }
}

pub fn dist_point_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;
    if len_sq < 1e-8 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = ax + t * dx;
    let proj_y = ay + t * dy;
    ((px - proj_x).powi(2) + (py - proj_y).powi(2)).sqrt()
}


#[cfg(test)]
mod dark_ink_tests {
    use super::*;

    #[test]
    fn black_ink_becomes_light_and_hue_is_kept() {
        let k = RgbaColor::rgb(0, 0, 0).adapt_for_dark();
        assert!(k.r > 200 && k.g > 200 && k.b > 200, "{k:?}");
        let red = RgbaColor::rgb(220, 30, 30).adapt_for_dark();
        assert!(red.r > red.g && red.r > red.b, "still red-ish: {red:?}");
        assert_eq!(RgbaColor::new(10, 20, 30, 99).adapt_for_dark().a, 99);
    }
}


#[cfg(test)]
mod hex_utf8_safety_tests {
    use super::*;

    #[test]
    fn from_hex_rejects_non_ascii_without_panicking() {
        assert_eq!(RgbaColor::from_hex("#a€bc"), None);
        assert_eq!(RgbaColor::from_hex("#äöü"), None);
        assert_eq!(RgbaColor::from_hex("#1A2b3C"), Some(RgbaColor::rgb(0x1A, 0x2B, 0x3C)));
    }
}
