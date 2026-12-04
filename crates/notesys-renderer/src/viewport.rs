//! Resolution-independent 2D viewport transforms and AABB visibility culling.

/// Axis-aligned bounding box in page or screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect2D {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl Rect2D {
    pub const fn new(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Self {
        Self { min_x, min_y, max_x, max_y }
    }

    pub const fn from_xywh(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { min_x: x, min_y: y, max_x: x + w, max_y: y + h }
    }

    pub fn width(self) -> f32 {
        (self.max_x - self.min_x).max(0.0)
    }

    pub fn height(self) -> f32 {
        (self.max_y - self.min_y).max(0.0)
    }

    pub fn is_empty(self) -> bool {
        self.max_x <= self.min_x || self.max_y <= self.min_y
    }

    pub fn expand(self, margin: f32) -> Self {
        Self {
            min_x: self.min_x - margin,
            min_y: self.min_y - margin,
            max_x: self.max_x + margin,
            max_y: self.max_y + margin,
        }
    }

    pub fn intersects(self, other: Self) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min_x: self.min_x.min(other.min_x),
            min_y: self.min_y.min(other.min_y),
            max_x: self.max_x.max(other.max_x),
            max_y: self.max_y.max(other.max_y),
        }
    }

    pub fn area(self) -> f32 {
        self.width() * self.height()
    }
}

/// Camera mapping document page coordinates (mm) to physical pixels (px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport2D {
    pub origin_page: [f32; 2],
    pub zoom_px_per_unit: f32,
    pub dpi_scale: f32,
    pub surface_size_px: [f32; 2],
}

impl Viewport2D {
    pub fn page_to_px(self, pt: [f32; 2]) -> [f32; 2] {
        let scale = self.zoom_px_per_unit * self.dpi_scale;
        [
            (pt[0] - self.origin_page[0]) * scale,
            (pt[1] - self.origin_page[1]) * scale,
        ]
    }

    pub fn px_to_page(self, px: [f32; 2]) -> [f32; 2] {
        let scale = (self.zoom_px_per_unit * self.dpi_scale).max(1e-4);
        [
            self.origin_page[0] + px[0] / scale,
            self.origin_page[1] + px[1] / scale,
        ]
    }

    /// Visible rectangle in page coordinates for O(visible) culling.
    pub fn visible_page_rect(self) -> Rect2D {
        let tl = self.px_to_page([0.0, 0.0]);
        let br = self.px_to_page(self.surface_size_px);
        Rect2D::new(tl[0], tl[1], br[0], br[1])
    }

    /// Quantized zoom bucket (power-of-sqrt(2) steps) so smooth pinching reuses cached tiles.
    pub fn zoom_bucket(self) -> i16 {
        let effective = (self.zoom_px_per_unit * self.dpi_scale).max(0.05);
        (effective.log2() * 2.0).round() as i16
    }
}
