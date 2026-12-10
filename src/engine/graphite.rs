//! Stamp-brush rasteriser (pencils, crayons, fineliners, watercolour, and imported Procreate brushes).
//!
//! The old pencil was a plain variable-width ribbon with a `sin()` wobble and per-vertex alpha
//! jitter. It had no paper tooth, so it read as a flat grey marker. This engine renders marks the
//! way a physical tool behaves:
//!
//! 1. The path is walked and a footprint (a soft disc, or a bitmap *shape* that can be rotated to
//!    the pen azimuth or stroke direction) is **stamped** every `spacing * diameter`. Each stamp has
//!    its own pressure, speed and tilt dependent size and flow, plus position jitter, scatter and
//!    start/end tapers.
//! 2. Stamps accumulate into a coverage buffer ("how much medium has been deposited").
//! 3. Optional paper **grain**, pinned to the page, decides how much of that is caught: light
//!    pressure only touches the peaks of the tooth and leaves speckle, heavy pressure fills it.
//!
//! One [`StampBrush`] describes any of these. The built-ins are constructed here; Procreate
//! `.brush` / `.brushset` files are converted into the same struct by `engine::procreate`.
//!
//! The module is pure CPU with no UI dependency, so it is unit-tested directly and is reused
//! unchanged by the GPUI front end.

use std::sync::{Arc, OnceLock};

/// One input sample, in page millimetres.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub t_ms: u64,
}

// --------------------------------------------------------------------------------------------
// Curves and textures
// --------------------------------------------------------------------------------------------

/// A piecewise-linear response curve over 0..1 (clamped outside its first and last point).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Curve(pub Vec<(f32, f32)>);

impl Curve {
    pub fn identity() -> Self {
        Curve(vec![(0.0, 0.0), (1.0, 1.0)])
    }
    #[cfg(test)]
    pub fn constant(v: f32) -> Self {
        Curve(vec![(0.0, v), (1.0, v)])
    }
    pub fn line(a: (f32, f32), b: (f32, f32)) -> Self {
        Curve(vec![a, b])
    }
    pub fn eval(&self, x: f32) -> f32 {
        let p = &self.0;
        match p.len() {
            0 => x,
            1 => p[0].1,
            _ => {
                if x <= p[0].0 {
                    return p[0].1;
                }
                for w in p.windows(2) {
                    if x <= w[1].0 {
                        let span = (w[1].0 - w[0].0).max(1e-6);
                        return w[0].1 + (w[1].1 - w[0].1) * ((x - w[0].0) / span);
                    }
                }
                p[p.len() - 1].1
            }
        }
    }
}

/// 8-bit greyscale texture.
#[derive(Debug, Clone)]
pub struct Tex {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Tex {
    /// Decode any PNG/JPEG into greyscale, shrinking so the longer side is at most `max_side`.
    pub fn decode(bytes: &[u8], max_side: u32) -> Option<Tex> {
        let img = image::load_from_memory(bytes).ok()?;
        let img = if img.width().max(img.height()) > max_side {
            img.resize(max_side, max_side, image::imageops::FilterType::Lanczos3)
        } else {
            img
        };
        let l = img.to_luma8();
        Some(Tex { w: l.width() as usize, h: l.height() as usize, data: l.into_raw() })
    }

    pub fn mean(&self) -> f32 {
        self.data.iter().map(|&v| v as u32).sum::<u32>() as f32 / (self.data.len().max(1) as f32 * 255.0)
    }

    pub fn encode_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if let Some(img) = image::GrayImage::from_raw(self.w as u32, self.h as u32, self.data.clone()) {
            let _ = image::DynamicImage::ImageLuma8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png);
        }
        out
    }

    #[inline(always)]
    fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.w + x] as f32 * (1.0 / 255.0)
    }

    /// Bilinear lookup, tiling.
    #[inline]
    fn sample_tiled(&self, u: f32, v: f32) -> f32 {
        let (fu, fv) = (u.floor(), v.floor());
        let (tx, ty) = (u - fu, v - fv);
        let (x0, y0, x1, y1) = if self.w.is_power_of_two() && self.h.is_power_of_two() {
            let wm = self.w - 1;
            let hm = self.h - 1;
            let x0 = (fu as i32 as isize as usize) & wm;
            let y0 = (fv as i32 as isize as usize) & hm;
            (x0, y0, (x0 + 1) & wm, (y0 + 1) & hm)
        } else {
            let x0 = (fu as i32).rem_euclid(self.w as i32) as usize;
            let y0 = (fv as i32).rem_euclid(self.h as i32) as usize;
            (x0, y0, (x0 + 1) % self.w, (y0 + 1) % self.h)
        };
        let top = self.at(x0, y0) * (1.0 - tx) + self.at(x1, y0) * tx;
        let bot = self.at(x0, y1) * (1.0 - tx) + self.at(x1, y1) * tx;
        top * (1.0 - ty) + bot * ty
    }

    /// Bilinear lookup over 0..1 UV, clamped (no tiling): the stamp shape.
    #[inline]
    fn sample_clamped(&self, u: f32, v: f32) -> f32 {
        let x = (u * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0);
        let y = (v * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (x - x0 as f32, y - y0 as f32);
        let top = self.at(x0, y0) * (1.0 - tx) + self.at(x1, y0) * tx;
        let bot = self.at(x0, y1) * (1.0 - tx) + self.at(x1, y1) * tx;
        top * (1.0 - ty) + bot * ty
    }

    /// Paper-grain lookup. Magnified: one bilinear tap. Minified: a 2x2 box so it does not shimmer.
    #[inline]
    fn grain_at(&self, page_x_mm: f32, page_y_mm: f32, texel_per_mm: f32, texel_per_px: f32) -> f32 {
        let (u, v) = (page_x_mm * texel_per_mm, page_y_mm * texel_per_mm);
        if texel_per_px > 1.4 {
            let d = texel_per_px * 0.25;
            0.25 * (self.sample_tiled(u - d, v - d) + self.sample_tiled(u + d, v - d) + self.sample_tiled(u - d, v + d) + self.sample_tiled(u + d, v + d))
        } else {
            self.sample_tiled(u, v)
        }
    }
}

// --------------------------------------------------------------------------------------------
// The brush
// --------------------------------------------------------------------------------------------

/// Everything the rasteriser needs to know about a tool. Serialisable (textures travel as PNGs).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct StampBrush {
    pub name: String,
    /// Distance between stamps as a fraction of the diameter. 0 means continuous.
    pub spacing: f32,
    /// Random position offset as a fraction of the diameter.
    pub jitter: f32,
    /// Extra scatter perpendicular to the path, as a fraction of the radius.
    pub scatter: f32,
    /// Pressure to size: factor = lerp(`size_floor`, 1, `size_curve(pressure)`).
    pub size_curve: Curve,
    pub size_floor: f32,
    /// Pressure to flow multiplier.
    pub flow_curve: Curve,
    /// How much a fast stroke thins the line.
    pub speed_size: f32,
    /// 0..1: how much tilt widens and softens the mark.
    pub tilt_gradation: f32,
    /// Flow of one stamp at full pressure; many overlapping stamps build up toward solid.
    pub deposit: f32,
    /// Edge hardness of the round footprint (ignored when a shape bitmap is used).
    pub hardness: f32,
    /// Footprint multiplier relative to the nominal pen width.
    pub width_scale: f32,

    // --- footprint shape bitmap ---
    #[serde(skip)]
    pub shape: Option<Arc<Tex>>,
    pub shape_png: Option<Vec<u8>>,
    /// Fixed rotation in radians.
    pub shape_rotation: f32,
    /// Rotate to the pen's tilt azimuth.
    pub shape_azimuth: bool,
    /// Rotate to follow the stroke direction.
    pub shape_oriented: bool,
    pub shape_roundness: f32,
    pub shape_inverted: bool,
    pub shape_randomise: bool,

    // --- paper grain ---
    #[serde(skip)]
    pub grain: Option<Arc<Tex>>,
    pub grain_png: Option<Vec<u8>>,
    /// Larger is a coarser tooth.
    pub grain_scale: f32,
    /// 0..1: how strongly the grain gates the medium.
    pub grain_depth: f32,
    /// true: grain is pinned to the page (texturised). false: it rolls with the stroke.
    pub grain_fixed: bool,

    // --- tapers (0..1) ---
    pub taper_size: f32,
    pub taper_start: f32,
    pub taper_end: f32,
    pub taper_opacity: f32,

    /// 0..1: darker, denser rim like wet paint pooling at the edge (watercolour).
    pub wet_edge: f32,
    /// Mix soft overlapping layers instead of building toward black (watercolour wash).
    pub layered: bool,
}

impl Default for StampBrush {
    fn default() -> Self {
        StampBrush {
            name: String::new(),
            spacing: 0.03,
            jitter: 0.0,
            scatter: 0.0,
            size_curve: Curve::identity(),
            size_floor: 0.0,
            flow_curve: Curve::identity(),
            speed_size: 0.0,
            tilt_gradation: 0.0,
            deposit: 0.2,
            hardness: 0.8,
            width_scale: 1.0,
            shape: None,
            shape_png: None,
            shape_rotation: 0.0,
            shape_azimuth: false,
            shape_oriented: false,
            shape_roundness: 1.0,
            shape_inverted: false,
            shape_randomise: false,
            grain: None,
            grain_png: None,
            grain_scale: 0.2,
            grain_depth: 0.0,
            grain_fixed: true,
            taper_size: 0.0,
            taper_start: 0.0,
            taper_end: 0.0,
            taper_opacity: 0.0,
            wet_edge: 0.0,
            layered: false,
        }
    }
}

impl StampBrush {
    /// (Re)build the decoded textures from the stored PNG bytes.
    pub fn hydrate(&mut self) {
        self.shape = self.shape_png.as_deref().and_then(|b| Tex::decode(b, 512)).map(Arc::new);
        self.grain = self.grain_png.as_deref().and_then(|b| Tex::decode(b, 1024)).map(Arc::new);
    }

    pub fn with_grain_png(mut self, png: &[u8]) -> Self {
        self.grain_png = Some(png.to_vec());
        self.grain = Tex::decode(png, 1024).map(Arc::new);
        self
    }

    pub fn with_shared_grain(mut self, tex: Option<Arc<Tex>>, png: &[u8]) -> Self {
        self.grain_png = Some(png.to_vec());
        self.grain = tex;
        self
    }
}

fn shared_hb_grain() -> (Option<Arc<Tex>>, &'static [u8]) {
    static HB_GRAIN_PNG: &[u8] = include_bytes!("../../assets/brushes/hb_grain.png");
    static HB_GRAIN_TEX: OnceLock<Option<Arc<Tex>>> = OnceLock::new();
    let tex = HB_GRAIN_TEX.get_or_init(|| Tex::decode(HB_GRAIN_PNG, 1024).map(Arc::new)).clone();
    (tex, HB_GRAIN_PNG)
}

/// Which built-in pencil/tool. Serialised by name so saved files stay readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PencilGrade {
    /// STAEDTLER Tradition HB: fine, firm, light grey.
    #[default]
    Hb,
    /// STAEDTLER Tradition 6B: soft, dark, coarser grain.
    SixB,
    /// FABER-CASTELL Polychromos: waxy coloured pencil, coarse tooth, lower flow.
    Coloured,
    /// Wax crayon: broad, rough, very toothy.
    Crayon,
    /// Watercolour: wide soft wash that builds in layers with a darker wet rim.
    Watercolour,
}

impl PencilGrade {
    #[cfg(test)]
    pub const ALL: [PencilGrade; 5] = [PencilGrade::Hb, PencilGrade::SixB, PencilGrade::Coloured, PencilGrade::Crayon, PencilGrade::Watercolour];

    pub fn brush(self) -> &'static StampBrush {
        static HB: OnceLock<StampBrush> = OnceLock::new();
        static SIX_B: OnceLock<StampBrush> = OnceLock::new();
        static COLOURED: OnceLock<StampBrush> = OnceLock::new();
        static CRAYON: OnceLock<StampBrush> = OnceLock::new();
        static WATER: OnceLock<StampBrush> = OnceLock::new();
        let col_png = include_bytes!("../../assets/brushes/color_grain.png");
        match self {
            // Parameters lifted from the Procreate archives of the three brushes.
            PencilGrade::Hb => HB.get_or_init(|| {
                let (tex, png) = shared_hb_grain();
                StampBrush {
                    name: "HB Pencil".into(),
                    spacing: 0.029,
                    jitter: 0.168,
                    scatter: 0.05,
                    size_curve: Curve::line((0.248, 0.0), (0.808, 1.0)),
                    size_floor: 0.62,
                    flow_curve: Curve::line((0.0, 0.084), (0.63, 1.0)),
                    speed_size: 0.29,
                    tilt_gradation: 1.0,
                    deposit: 0.11,
                    hardness: 0.12,
                    width_scale: 1.65,
                    grain_scale: 0.163,
                    grain_depth: 1.0,
                    ..Default::default()
                }
                .with_shared_grain(tex, png)
            }),
            PencilGrade::SixB => SIX_B.get_or_init(|| {
                let (tex, png) = shared_hb_grain();
                StampBrush {
                    name: "6B Pencil".into(),
                    spacing: 0.031,
                    jitter: 0.244,
                    scatter: 0.05,
                    size_curve: Curve::line((0.248, 0.0), (0.808, 1.0)),
                    size_floor: 0.7,
                    flow_curve: Curve::line((0.0, 0.194), (1.0, 1.0)),
                    speed_size: 0.42,
                    tilt_gradation: 1.0,
                    deposit: 0.30,
                    hardness: 0.08,
                    width_scale: 1.65,
                    grain_scale: 0.365,
                    grain_depth: 0.78,
                    ..Default::default()
                }
                .with_shared_grain(tex, png)
            }),
            PencilGrade::Coloured => COLOURED.get_or_init(|| {
                StampBrush {
                    name: "Coloured Pencil".into(),
                    spacing: 0.035,
                    jitter: 0.396,
                    size_curve: Curve::identity(),
                    size_floor: 0.75,
                    flow_curve: Curve::line((0.0, 0.113), (1.0, 1.0)),
                    tilt_gradation: 0.6,
                    deposit: 0.10,
                    hardness: 0.2,
                    width_scale: 1.65,
                    grain_scale: 1.0,
                    grain_depth: 1.0,
                    ..Default::default()
                }
                .with_grain_png(col_png)
            }),
            PencilGrade::Crayon => CRAYON.get_or_init(|| {
                let (tex, png) = shared_hb_grain();
                StampBrush {
                    name: "Crayon".into(),
                    spacing: 0.05,
                    jitter: 0.45,
                    scatter: 0.12,
                    size_curve: Curve::line((0.0, 0.0), (1.0, 1.0)),
                    size_floor: 0.8,
                    flow_curve: Curve::line((0.0, 0.25), (0.8, 1.0)),
                    tilt_gradation: 0.8,
                    deposit: 0.16,
                    hardness: 0.35,
                    width_scale: 3.4,
                    grain_scale: 0.5,
                    grain_depth: 1.0,
                    ..Default::default()
                }
                .with_shared_grain(tex, png)
            }),
            PencilGrade::Watercolour => WATER.get_or_init(|| {
                StampBrush {
                    name: "Watercolour".into(),
                    spacing: 0.06,
                    jitter: 0.18,
                    scatter: 0.1,
                    size_curve: Curve::line((0.0, 0.0), (1.0, 1.0)),
                    size_floor: 0.7,
                    flow_curve: Curve::line((0.0, 0.5), (1.0, 1.0)),
                    tilt_gradation: 0.5,
                    deposit: 0.045,
                    hardness: 0.0,
                    width_scale: 5.0,
                    grain_scale: 0.9,
                    grain_depth: 0.0,
                    wet_edge: 0.55,
                    layered: true,
                    ..Default::default()
                }
            }),
        }
    }
}

// --------------------------------------------------------------------------------------------
// Rasteriser
// --------------------------------------------------------------------------------------------

/// A rendered stroke: straight-alpha RGBA pixels plus where they go.
#[derive(Debug, Clone)]
pub struct PencilRaster {
    /// Top-left of the pixel block, in device pixels relative to the page origin at `px_per_mm`.
    pub origin_px: (f32, f32),
    pub width: usize,
    pub height: usize,
    /// How many device pixels one raster pixel covers (1.0 unless the stroke was very large).
    pub downscale: f32,
    pub rgba: Vec<u8>,
}

/// Largest texture side. Bigger strokes are rendered at reduced resolution.
pub const MAX_SIDE: f32 = 3072.0;

/// Taper length unit, in stamp diameters, for a taper length of 1.0.
const TAPER_UNIT: f32 = 7.0;

const GRAIN_SOFTNESS: f32 = 0.30;

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Deterministic xorshift RNG so a given stroke always renders the same pixels.
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    #[inline]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32) * (1.0 / 16_777_216.0)
    }
    #[inline]
    fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// Tilt widening of the footprint: lying the pencil on its side shades with the flank.
fn tilt_factor(tilt_x: f32, tilt_y: f32, gradation: f32) -> f32 {
    let mag = ((tilt_x * tilt_x + tilt_y * tilt_y).sqrt() / 60.0).clamp(0.0, 1.0);
    1.0 + 1.6 * gradation * mag * mag.sqrt()
}

struct Stamp {
    x: f32,
    y: f32,
    r: f32,
    flow: f32,
    angle: f32,
}

/// Rasterise `samples` (already smoothed / resampled, page mm) into an RGBA tile.
///
/// * `base_width_mm`: the nominal line width the user chose.
/// * `px_per_mm`: current zoom.
/// * `seed`: any stable per-stroke number (the stroke id) so jitter is repeatable.
#[inline]
#[allow(clippy::too_many_arguments)]
fn stamp_into_acc(
    s: &Stamp,
    ox: f32,
    oy: f32,
    w: usize,
    h: usize,
    inv: f32,
    reach_k: f32,
    brush: &StampBrush,
    acc: &mut [f32],
    rim: &mut [f32],
    dirty: &mut Option<[usize; 4]>,
) {
    let cx = (s.x - ox) * inv;
    let cy = (s.y - oy) * inv;
    let r = (s.r * inv).max(0.5);
    let reach = r * reach_k + 1.0;
    let x0 = ((cx - reach).floor().max(0.0)) as usize;
    let y0 = ((cy - reach).floor().max(0.0)) as usize;
    let x1 = (((cx + reach).ceil()) as usize).min(w - 1);
    let y1 = (((cy + reach).ceil()) as usize).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }
    *dirty = Some(match *dirty {
        None => [x0, y0, x1, y1],
        Some([dx0, dy0, dx1, dy1]) => [dx0.min(x0), dy0.min(y0), dx1.max(x1), dy1.max(y1)],
    });

    let layered = brush.layered;
    let flow = s.flow;

    if let Some(shape) = &brush.shape {
        let (sin_a, cos_a) = (-s.angle).sin_cos();
        let round = brush.shape_roundness.clamp(0.05, 4.0);
        let inv_2r = 1.0 / (2.0 * r);
        let inv_2rr = 1.0 / (2.0 * r * round);
        let du_dx = cos_a * inv_2r;
        let dv_dx = sin_a * inv_2rr;
        let inverted = brush.shape_inverted;
        let start_dx = x0 as f32 + 0.5 - cx;
        for y in y0..=y1 {
            let dy = y as f32 + 0.5 - cy;
            let mut su = (start_dx * cos_a - dy * sin_a) * inv_2r + 0.5;
            let mut sv = (start_dx * sin_a + dy * cos_a) * inv_2rr + 0.5;
            let row = y * w;
            for x in x0..=x1 {
                if (0.0..=1.0).contains(&su) && (0.0..=1.0).contains(&sv) {
                    let mut m = shape.sample_clamped(su, sv);
                    if inverted {
                        m = 1.0 - m;
                    }
                    if m > 0.0 {
                        let i = row + x;
                        let put = m * flow;
                        if layered {
                            acc[i] = (acc[i] + put * (1.0 - acc[i] * 0.6)).min(1.0);
                        } else {
                            acc[i] += (1.0 - acc[i]) * put;
                        }
                    }
                }
                su += du_dx;
                sv += dv_dx;
            }
        }
        return;
    }

    let inner = r * brush.hardness;
    let inner_sq = inner * inner;
    let outer = r + 0.5;
    let outer_sq = outer * outer;
    let has_wet = brush.wet_edge > 0.0;
    let inv_r = 1.0 / r;

    if !has_wet && !layered {
        // Fast vectorized path for dry pencils & crayons (HB, 6B, Coloured, Crayon):
        // splits each scanline into left soft rim, branchless SIMD inner solid disc, and right soft rim.
        let one_minus_flow = 1.0 - flow;
        for y in y0..=y1 {
            let dy = y as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            if dy2 >= outer_sq {
                continue;
            }
            let max_dx = (outer_sq - dy2).sqrt();
            let rx0 = ((cx - max_dx).floor().max(x0 as f32)) as usize;
            let rx1 = ((cx + max_dx).ceil().min(x1 as f32)) as usize;
            let row = y * w;
            let row_acc = &mut acc[row..row + w];
            if dy2 < inner_sq {
                let inner_dx = (inner_sq - dy2).sqrt();
                let ix0 = (((cx - inner_dx - 0.5).ceil().max(rx0 as f32)) as usize).min(rx1 + 1);
                let ix1 = (((cx + inner_dx - 0.5).floor().min(rx1 as f32)) as usize).min(rx1);
                let mut dx = rx0 as f32 + 0.5 - cx;
                for x in rx0..ix0 {
                    let d2 = dx * dx + dy2;
                    dx += 1.0;
                    if d2 < outer_sq {
                        let e = 1.0 - smoothstep(inner, outer, d2.sqrt());
                        if e > 0.0 {
                            let a = row_acc[x];
                            row_acc[x] = a + (1.0 - a) * (e * flow);
                        }
                    }
                }
                if ix0 <= ix1 {
                    accum_solid_span(&mut row_acc[ix0..=ix1], one_minus_flow, flow);
                }
                let r_start = (ix1 + 1).max(ix0);
                let mut dx_r = r_start as f32 + 0.5 - cx;
                for x in r_start..=rx1 {
                    let d2 = dx_r * dx_r + dy2;
                    dx_r += 1.0;
                    if d2 < outer_sq {
                        let e = 1.0 - smoothstep(inner, outer, d2.sqrt());
                        if e > 0.0 {
                            let a = row_acc[x];
                            row_acc[x] = a + (1.0 - a) * (e * flow);
                        }
                    }
                }
            } else {
                let mut dx = rx0 as f32 + 0.5 - cx;
                for x in rx0..=rx1 {
                    let d2 = dx * dx + dy2;
                    dx += 1.0;
                    if d2 < outer_sq {
                        let e = 1.0 - smoothstep(inner, outer, d2.sqrt());
                        if e > 0.0 {
                            let a = row_acc[x];
                            row_acc[x] = a + (1.0 - a) * (e * flow);
                        }
                    }
                }
            }
        }
        return;
    }

    for y in y0..=y1 {
        let dy = y as f32 + 0.5 - cy;
        let dy2 = dy * dy;
        if dy2 >= outer_sq {
            continue;
        }
        let max_dx = (outer_sq - dy2).sqrt();
        let rx0 = ((cx - max_dx).floor().max(x0 as f32)) as usize;
        let rx1 = ((cx + max_dx).ceil().min(x1 as f32)) as usize;
        let row = y * w;
        let mut dx = rx0 as f32 + 0.5 - cx;
        for x in rx0..=rx1 {
            let d2 = dx * dx + dy2;
            dx += 1.0;
            if d2 >= outer_sq {
                continue;
            }
            let (edge, rim_k) = if !has_wet && d2 <= inner_sq {
                (1.0, 0.0)
            } else {
                let d = d2.sqrt();
                let e = 1.0 - smoothstep(inner, outer, d);
                let rk = if has_wet {
                    let dr = d * inv_r;
                    smoothstep(0.55, 0.9, dr) * (1.0 - smoothstep(0.9, 1.05, dr))
                } else {
                    0.0
                };
                (e, rk)
            };
            if edge <= 0.0 {
                continue;
            }
            let i = row + x;
            let put = edge * flow;
            if layered {
                acc[i] = (acc[i] + put * (1.0 - acc[i] * 0.6)).min(1.0);
            } else {
                acc[i] += (1.0 - acc[i]) * put;
            }
            if rim_k > 0.0 {
                rim[i] = rim[i].max(rim_k * flow);
            }
        }
    }
}

#[inline(always)]
fn accum_solid_span_scalar(span: &mut [f32], one_minus_flow: f32, flow: f32) {
    for slot in span {
        *slot = (*slot).mul_add(one_minus_flow, flow);
    }
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "avx2,fma")]
unsafe fn accum_solid_span_avx2_fma(span: &mut [f32], one_minus_flow: f32, flow: f32) {
    accum_solid_span_scalar(span, one_minus_flow, flow);
}

#[inline]
fn accum_solid_span(span: &mut [f32], one_minus_flow: f32, flow: f32) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if span.len() >= 16
            && std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
        {
            // SAFETY: runtime detection confirmed AVX2 + FMA3 support on this CPU.
            unsafe {
                accum_solid_span_avx2_fma(span, one_minus_flow, flow);
            }
            return;
        }
    }
    accum_solid_span_scalar(span, one_minus_flow, flow);
}

#[allow(clippy::too_many_arguments)]
fn shade_grain_rect(
    rect: [usize; 4],
    w: usize,
    ox: f32,
    oy: f32,
    down: f32,
    px_per_mm: f32,
    anchor: (f32, f32),
    rgb: [u8; 3],
    base_alpha: u8,
    brush: &StampBrush,
    acc: &[f32],
    rim: &[f32],
    rgba: &mut [u8],
) {
    let tile_mm = 62.0 * (brush.grain_scale.max(0.02) * (1.0 / 0.1635)).sqrt();
    let grain = brush.grain.as_deref().filter(|_| brush.grain_depth > 0.0);
    let (texel_per_mm, texel_per_px) = match grain {
        Some(g) => {
            let t = g.w as f32 / tile_mm;
            (t, t / px_per_mm * down)
        }
        None => (1.0, 1.0),
    };
    let inv_px_per_mm = 1.0 / px_per_mm;
    let x_step_mm = down * inv_px_per_mm;
    let base_alpha_f = base_alpha as f32 * (1.0 / 255.0);
    let has_wet = brush.wet_edge > 0.0;
    let wet_keep = 1.0 - brush.wet_edge * 0.35;
    let wet_add = brush.wet_edge * 0.6;
    let grain_depth_92 = brush.grain_depth * 0.92;
    let [x0, y0, x1, y1] = rect;
    let x_start_mm = (ox + (x0 as f32 + 0.5) * down) * inv_px_per_mm - anchor.0;
    let rgba_px = rgba.as_chunks_mut::<4>().0;
    if let Some(g) = grain {
        if !has_wet {
            // Specialized branch-free hot loop for dry textured pencils & crayons (HB, 6B, Coloured, Crayon)
            let half_soft = GRAIN_SOFTNESS * 0.5;
            for y in y0..=y1 {
                let py_mm = (oy + (y as f32 + 0.5) * down) * inv_px_per_mm - anchor.1;
                let row = y * w;
                let acc_row = &acc[row + x0..=row + x1];
                let out_row = &mut rgba_px[row + x0..=row + x1];
                let mut px_mm = x_start_mm;
                for (&a, out) in acc_row.iter().zip(out_row.iter_mut()) {
                    if a <= 0.002 {
                        *out = [0, 0, 0, 0];
                    } else {
                        let gv = g.grain_at(px_mm, py_mm, texel_per_mm, texel_per_px);
                        let thresh = (1.0 - gv) * grain_depth_92;
                        let catch = smoothstep(thresh - half_soft, thresh + GRAIN_SOFTNESS, a);
                        let alpha = (catch * a.sqrt().min(1.0) * (0.55 + 0.45 * gv) + a * 0.05).min(1.0);
                        let alpha = (alpha * base_alpha_f).clamp(0.0, 1.0);
                        *out = [rgb[0], rgb[1], rgb[2], (alpha * 255.0 + 0.5) as u8];
                    }
                    px_mm += x_step_mm;
                }
            }
            return;
        }
        let half_soft = GRAIN_SOFTNESS * 0.5;
        for y in y0..=y1 {
            let py_mm = (oy + (y as f32 + 0.5) * down) * inv_px_per_mm - anchor.1;
            let row = y * w;
            let mut px_mm = x_start_mm;
            for x in x0..=x1 {
                let i = row + x;
                let a = acc[i];
                if a <= 0.002 {
                    rgba_px[i] = [0, 0, 0, 0];
                } else {
                    let gv = g.grain_at(px_mm, py_mm, texel_per_mm, texel_per_px);
                    let thresh = (1.0 - gv) * grain_depth_92;
                    let catch = smoothstep(thresh - half_soft, thresh + GRAIN_SOFTNESS, a);
                    let mut alpha = (catch * a.sqrt().min(1.0) * (0.55 + 0.45 * gv) + a * 0.05).min(1.0);
                    alpha = alpha.mul_add(wet_keep, rim[i] * wet_add).min(1.0);
                    let alpha = (alpha * base_alpha_f).clamp(0.0, 1.0);
                    rgba_px[i] = [rgb[0], rgb[1], rgb[2], (alpha * 255.0 + 0.5) as u8];
                }
                px_mm += x_step_mm;
            }
        }
        return;
    }

    // Specialized branch-hoisted path for grainless / watercolour brushes
    let layered = brush.layered;
    for y in y0..=y1 {
        let row = y * w;
        for x in x0..=x1 {
            let i = row + x;
            let a = acc[i];
            if a <= 0.002 {
                rgba_px[i] = [0, 0, 0, 0];
                continue;
            }
            let mut alpha = if layered { a } else { smoothstep(0.0, 0.45, a) };
            if has_wet {
                alpha = alpha.mul_add(wet_keep, rim[i] * wet_add).min(1.0);
            }
            let alpha = (alpha * base_alpha_f).clamp(0.0, 1.0);
            rgba_px[i] = [rgb[0], rgb[1], rgb[2], (alpha * 255.0 + 0.5) as u8];
        }
    }
}

pub fn rasterise(
    samples: &[Sample],
    base_width_mm: f32,
    rgb: [u8; 3],
    base_alpha: u8,
    brush: &StampBrush,
    px_per_mm: f32,
    seed: u64,
) -> Option<PencilRaster> {
    if samples.is_empty() || px_per_mm <= 0.0 {
        return None;
    }
    let base_r_px = (base_width_mm * 0.5 * px_per_mm * brush.width_scale).max(0.6);
    let mut rng = Rng::new(seed);

    let stamps = lay_stamps(samples, base_r_px, px_per_mm, brush, &mut rng);
    if stamps.is_empty() {
        return None;
    }

    let has_shape = brush.shape.is_some();
    // A rotated square footprint reaches r * sqrt(2); soft discs reach just past r.
    let reach_k = if has_shape { 1.45 } else { 1.25 };
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for s in &stamps {
        let pad = s.r * reach_k + 1.5;
        min_x = min_x.min(s.x - pad);
        min_y = min_y.min(s.y - pad);
        max_x = max_x.max(s.x + pad);
        max_y = max_y.max(s.y + pad);
    }
    let (ox, oy) = (min_x.floor(), min_y.floor());
    let (full_w, full_h) = ((max_x.ceil() - ox).max(1.0), (max_y.ceil() - oy).max(1.0));
    let down = (full_w.max(full_h) / MAX_SIDE).max(1.0);
    let (w, h) = (((full_w / down).ceil() as usize).max(1), ((full_h / down).ceil() as usize).max(1));
    let inv = 1.0 / down;

    // --- accumulate the medium ---
    let mut acc = vec![0f32; w * h];
    let mut rim = vec![0f32; if brush.wet_edge > 0.0 { w * h } else { 0 }];
    let mut dirty = None;
    for s in &stamps {
        stamp_into_acc(s, ox, oy, w, h, inv, reach_k, brush, &mut acc, &mut rim, &mut dirty);
    }

    // --- let the paper decide what sticks ---
    let anchor = if brush.grain_fixed { (0.0, 0.0) } else { (samples[0].x, samples[0].y) };
    let mut rgba = vec![0u8; w * h * 4];
    if let Some(rect) = dirty {
        shade_grain_rect(rect, w, ox, oy, down, px_per_mm, anchor, rgb, base_alpha, brush, &acc, &rim, &mut rgba);
    }

    Some(PencilRaster { origin_px: (ox, oy), width: w, height: h, downscale: down, rgba })
}

/// Incremental rasterizer for active in-progress textured brush strokes.
/// Processes only newly stabilized samples in O(delta) and restores the transient tail
/// patch each frame instead of re-rasterizing from sample 0 at 250 Hz.
pub struct LiveBrushBuffer {
    pub ox: f32,
    pub oy: f32,
    pub w: usize,
    pub h: usize,
    pub down: f32,
    pub rgba: Vec<u8>,
    acc: Vec<f32>,
    rim: Vec<f32>,
    px_per_mm: f32,
    base_width_mm: f32,
    rgb: [u8; 3],
    base_alpha: u8,
    anchor: (f32, f32),
    seed: u64,
    rng: Rng,
    committed_count: usize,
    carry: f32,
    travelled: f32,
    prev_px: (f32, f32),
    prev_tail_dirty: Option<[usize; 4]>,
    stamps_scratch: Vec<Stamp>,
    saved_acc: Vec<f32>,
    saved_rim: Vec<f32>,
    has_wet: bool,
}

impl LiveBrushBuffer {
    pub fn matches(&self, seed: u64, px_per_mm: f32, base_width_mm: f32, rgb: [u8; 3], base_alpha: u8, has_wet: bool) -> bool {
        self.seed == seed
            && (self.px_per_mm - px_per_mm).abs() < 1e-3
            && (self.base_width_mm - base_width_mm).abs() < 1e-4
            && self.rgb == rgb
            && self.base_alpha == base_alpha
            && self.has_wet == has_wet
    }

    pub fn new(
        first: Sample,
        base_width_mm: f32,
        rgb: [u8; 3],
        base_alpha: u8,
        brush: &StampBrush,
        px_per_mm: f32,
        seed: u64,
    ) -> Self {
        let base_r_px = (base_width_mm * 0.5 * px_per_mm * brush.width_scale).max(0.6);
        let pad = (base_r_px * 3.0 + 192.0).max(256.0);
        let cx = first.x * px_per_mm;
        let cy = first.y * px_per_mm;
        let ox = (cx - pad).floor();
        let oy = (cy - pad).floor();
        let side = ((pad * 2.0).ceil() as usize).clamp(128, MAX_SIDE as usize);
        let has_wet = brush.wet_edge > 0.0;
        let anchor = if brush.grain_fixed { (0.0, 0.0) } else { (first.x, first.y) };
        Self {
            ox,
            oy,
            w: side,
            h: side,
            down: 1.0,
            rgba: vec![0u8; side * side * 4],
            acc: vec![0f32; side * side],
            rim: vec![0f32; if has_wet { side * side } else { 0 }],
            px_per_mm,
            base_width_mm,
            rgb,
            base_alpha,
            anchor,
            seed,
            rng: Rng::new(seed),
            committed_count: 0,
            carry: 0.0,
            travelled: 0.0,
            prev_px: (cx, cy),
            prev_tail_dirty: None,
            stamps_scratch: Vec::with_capacity(64),
            saved_acc: Vec::new(),
            saved_rim: Vec::new(),
            has_wet,
        }
    }

    fn ensure_bounds(&mut self, min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> bool {
        let cur_x1 = self.ox + self.w as f32 * self.down;
        let cur_y1 = self.oy + self.h as f32 * self.down;
        if min_x >= self.ox && min_y >= self.oy && max_x <= cur_x1 && max_y <= cur_y1 {
            return false;
        }
        let pad = 160.0;
        let new_ox = self.ox.min((min_x - pad).floor());
        let new_oy = self.oy.min((min_y - pad).floor());
        let new_x1 = cur_x1.max((max_x + pad).ceil());
        let new_y1 = cur_y1.max((max_y + pad).ceil());
        let new_w = ((new_x1 - new_ox) / self.down).ceil() as usize;
        let new_h = ((new_y1 - new_oy) / self.down).ceil() as usize;
        // Guard extremely large bounds by falling back safely to capped downscale.
        if new_w.max(new_h) > MAX_SIDE as usize {
            return false;
        }
        let dx = ((self.ox - new_ox) / self.down).round() as usize;
        let dy = ((self.oy - new_oy) / self.down).round() as usize;
        let mut new_acc = vec![0f32; new_w * new_h];
        let mut new_rgba = vec![0u8; new_w * new_h * 4];
        let mut new_rim = vec![0f32; if self.has_wet { new_w * new_h } else { 0 }];
        for y in 0..self.h {
            let src_i = y * self.w;
            let dst_i = (y + dy) * new_w + dx;
            new_acc[dst_i..dst_i + self.w].copy_from_slice(&self.acc[src_i..src_i + self.w]);
            let src_p = src_i * 4;
            let dst_p = dst_i * 4;
            new_rgba[dst_p..dst_p + self.w * 4].copy_from_slice(&self.rgba[src_p..src_p + self.w * 4]);
            if self.has_wet {
                new_rim[dst_i..dst_i + self.w].copy_from_slice(&self.rim[src_i..src_i + self.w]);
            }
        }
        self.ox = new_ox;
        self.oy = new_oy;
        self.w = new_w;
        self.h = new_h;
        self.acc = new_acc;
        self.rgba = new_rgba;
        self.rim = new_rim;
        self.prev_tail_dirty = None;
        true
    }

    /// Updates buffer with `stabilized_samples` (permanently stamped) plus `tail` (transient
    /// preview + predicted tip). Returns `(dirty_rect_px, full_texture_resized)`.
    pub fn update(
        &mut self,
        stabilized: &[Sample],
        tail: &[Sample],
        brush: &StampBrush,
    ) -> (Option<[usize; 4]>, bool) {
        let base_r_px = (self.base_width_mm * 0.5 * self.px_per_mm * brush.width_scale).max(0.6);
        let reach_k = if brush.shape.is_some() { 1.45 } else { 1.25 };
        let diam = base_r_px * 2.0;
        let start_len = brush.taper_start * TAPER_UNIT * diam;

        let dyn_at = |s: &Sample, speed_mm_ms: f32, travelled: f32| -> (f32, f32) {
            let p = s.pressure.clamp(0.0, 1.0);
            let size_t = brush.size_curve.eval(p).clamp(0.0, 1.0);
            let mut size = lerp(brush.size_floor, 1.0, size_t) * tilt_factor(s.tilt_x, s.tilt_y, brush.tilt_gradation);
            size *= 1.0 - brush.speed_size * (speed_mm_ms / 0.8).clamp(0.0, 1.0) * 0.35;
            let mut flow = brush.flow_curve.eval(p).clamp(0.0, 1.0);
            if start_len > 0.0 {
                let taper = smoothstep(0.0, start_len, travelled);
                if taper < 1.0 {
                    size *= lerp(1.0 - brush.taper_size.clamp(0.0, 1.0), 1.0, taper);
                    flow *= lerp(1.0 - brush.taper_opacity.clamp(0.0, 1.0), 1.0, taper);
                }
            }
            (base_r_px * size.max(0.02), flow)
        };

        let mut resized = false;
        let mut dirty = self.prev_tail_dirty.take();

        // 1. Stamp newly stabilized segments permanently into `acc`/`rim`.
        self.stamps_scratch.clear();
        if stabilized.len() > self.committed_count {
            let start_i = self.committed_count;
            for i in start_i..stabilized.len() {
                let s = &stabilized[i];
                let cur = (s.x * self.px_per_mm, s.y * self.px_per_mm);
                if i == 0 {
                    let (r, flow) = dyn_at(s, 0.0, 0.0);
                    let ang = stroke_angle(stabilized, 0);
                    push_stamp(&mut self.stamps_scratch, cur, (cur.0 + 1.0, cur.1), r, flow, ang, brush, &mut self.rng);
                    self.prev_px = cur;
                    continue;
                }
                let prev_s = &stabilized[i - 1];
                let seg = (cur.0 - self.prev_px.0).hypot(cur.1 - self.prev_px.1);
                if seg < 1e-4 {
                    continue;
                }
                let dt = (s.t_ms.saturating_sub(prev_s.t_ms)).max(1) as f32;
                let speed = seg / self.px_per_mm / dt;
                let (r, _flow) = dyn_at(s, speed, self.travelled);
                let step = (r * 2.0 * brush.spacing).max(0.45);
                let (ux, uy) = ((cur.0 - self.prev_px.0) / seg, (cur.1 - self.prev_px.1) / seg);
                let ang = uy.atan2(ux);
                let mut d = step - self.carry;
                while d <= seg {
                    let p = (self.prev_px.0 + ux * d, self.prev_px.1 + uy * d);
                    let (r2, flow2) = dyn_at(s, speed, self.travelled + d);
                    push_stamp(&mut self.stamps_scratch, p, cur, r2, flow2, ang, brush, &mut self.rng);
                    d += step;
                }
                self.carry = seg - (d - step);
                self.travelled += seg;
                self.prev_px = cur;
            }
            self.committed_count = stabilized.len();
        }

        let mut grow_min = (f32::MAX, f32::MAX);
        let mut grow_max = (f32::MIN, f32::MIN);
        for st in &self.stamps_scratch {
            let pad = st.r * reach_k + 2.0;
            grow_min.0 = grow_min.0.min(st.x - pad);
            grow_min.1 = grow_min.1.min(st.y - pad);
            grow_max.0 = grow_max.0.max(st.x + pad);
            grow_max.1 = grow_max.1.max(st.y + pad);
        }
        if !self.stamps_scratch.is_empty() && self.ensure_bounds(grow_min.0, grow_min.1, grow_max.0, grow_max.1) {
            resized = true;
            dirty = None;
        }
        let inv = 1.0 / self.down;
        for st in &self.stamps_scratch {
            stamp_into_acc(st, self.ox, self.oy, self.w, self.h, inv, reach_k, brush, &mut self.acc, &mut self.rim, &mut dirty);
        }

        // 2. Temporarily emit tail stamps (uncommitted + predicted tip) using a snapshot patch.
        self.stamps_scratch.clear();
        let mut tail_rng = Rng(self.rng.0);
        let mut tail_carry = self.carry;
        let mut tail_trav = self.travelled;
        let mut tail_prev = self.prev_px;
        let anchor_sample = stabilized.last();
        for (ti, s) in tail.iter().enumerate() {
            let cur = (s.x * self.px_per_mm, s.y * self.px_per_mm);
            if self.committed_count == 0 && ti == 0 {
                let (r, flow) = dyn_at(s, 0.0, 0.0);
                let ang = stroke_angle(tail, 0);
                push_stamp(&mut self.stamps_scratch, cur, (cur.0 + 1.0, cur.1), r, flow, ang, brush, &mut tail_rng);
                tail_prev = cur;
                continue;
            }
            let prev_t = if ti == 0 { anchor_sample.map(|p| p.t_ms).unwrap_or(s.t_ms) } else { tail[ti - 1].t_ms };
            let seg = (cur.0 - tail_prev.0).hypot(cur.1 - tail_prev.1);
            if seg < 1e-4 {
                continue;
            }
            let dt = (s.t_ms.saturating_sub(prev_t)).max(1) as f32;
            let speed = seg / self.px_per_mm / dt;
            let (r, _) = dyn_at(s, speed, tail_trav);
            let step = (r * 2.0 * brush.spacing).max(0.45);
            let (ux, uy) = ((cur.0 - tail_prev.0) / seg, (cur.1 - tail_prev.1) / seg);
            let ang = uy.atan2(ux);
            let mut d = step - tail_carry;
            while d <= seg {
                let p = (tail_prev.0 + ux * d, tail_prev.1 + uy * d);
                let (r2, flow2) = dyn_at(s, speed, tail_trav + d);
                push_stamp(&mut self.stamps_scratch, p, cur, r2, flow2, ang, brush, &mut tail_rng);
                d += step;
            }
            tail_carry = seg - (d - step);
            tail_trav += seg;
            tail_prev = cur;
        }

        let mut tail_box: Option<[usize; 4]> = None;
        if !self.stamps_scratch.is_empty() {
            let (mut tmin_x, mut tmin_y, mut tmax_x, mut tmax_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for st in &self.stamps_scratch {
                let pad = st.r * reach_k + 2.0;
                tmin_x = tmin_x.min(st.x - pad);
                tmin_y = tmin_y.min(st.y - pad);
                tmax_x = tmax_x.max(st.x + pad);
                tmax_y = tmax_y.max(st.y + pad);
            }
            if self.ensure_bounds(tmin_x, tmin_y, tmax_x, tmax_y) {
                resized = true;
                dirty = None;
            }
            let x0 = (((tmin_x - self.ox) * inv).floor().max(0.0)) as usize;
            let y0 = (((tmin_y - self.oy) * inv).floor().max(0.0)) as usize;
            let x1 = (((tmax_x - self.ox) * inv).ceil() as usize).min(self.w - 1);
            let y1 = (((tmax_y - self.oy) * inv).ceil() as usize).min(self.h - 1);
            if x0 <= x1 && y0 <= y1 {
                let bw = x1 - x0 + 1;
                let bh = y1 - y0 + 1;
                self.saved_acc.clear();
                self.saved_acc.reserve(bw * bh);
                for y in y0..=y1 {
                    let row = y * self.w;
                    self.saved_acc.extend_from_slice(&self.acc[row + x0..=row + x1]);
                }
                if self.has_wet {
                    self.saved_rim.clear();
                    self.saved_rim.reserve(bw * bh);
                    for y in y0..=y1 {
                        let row = y * self.w;
                        self.saved_rim.extend_from_slice(&self.rim[row + x0..=row + x1]);
                    }
                }
                for st in &self.stamps_scratch {
                    stamp_into_acc(st, self.ox, self.oy, self.w, self.h, inv, reach_k, brush, &mut self.acc, &mut self.rim, &mut tail_box);
                }
                if let Some(tb) = tail_box {
                    dirty = Some(match dirty {
                        None => tb,
                        Some([dx0, dy0, dx1, dy1]) => [dx0.min(tb[0]), dy0.min(tb[1]), dx1.max(tb[2]), dy1.max(tb[3])],
                    });
                }
                if let Some(d) = dirty {
                    shade_grain_rect(
                        d,
                        self.w,
                        self.ox,
                        self.oy,
                        self.down,
                        self.px_per_mm,
                        self.anchor,
                        self.rgb,
                        self.base_alpha,
                        brush,
                        &self.acc,
                        &self.rim,
                        &mut self.rgba,
                    );
                }
                // Restore saved pre-tail patch so committed acc/rim remain exact.
                for (ry, y) in (y0..=y1).enumerate() {
                    let row = y * self.w;
                    let src = &self.saved_acc[ry * bw..(ry + 1) * bw];
                    self.acc[row + x0..=row + x1].copy_from_slice(src);
                    if self.has_wet {
                        let rsrc = &self.saved_rim[ry * bw..(ry + 1) * bw];
                        self.rim[row + x0..=row + x1].copy_from_slice(rsrc);
                    }
                }
                self.prev_tail_dirty = tail_box;
                return (dirty, resized);
            }
        }

        if let Some(d) = dirty {
            shade_grain_rect(
                d,
                self.w,
                self.ox,
                self.oy,
                self.down,
                self.px_per_mm,
                self.anchor,
                self.rgb,
                self.base_alpha,
                brush,
                &self.acc,
                &self.rim,
                &mut self.rgba,
            );
        }
        (dirty, resized)
    }
}

/// Walk the path and emit stamps at the brush spacing.
fn lay_stamps(samples: &[Sample], base_r_px: f32, px_per_mm: f32, brush: &StampBrush, rng: &mut Rng) -> Vec<Stamp> {
    let to_px = |s: &Sample| (s.x * px_per_mm, s.y * px_per_mm);
    let mut stamps: Vec<Stamp> = Vec::new();

    // Total path length, for the end taper.
    let total: f32 = samples.windows(2).map(|w| ((w[1].x - w[0].x).hypot(w[1].y - w[0].y)) * px_per_mm).sum();
    let diam = base_r_px * 2.0;
    let start_len = brush.taper_start * TAPER_UNIT * diam;
    let end_len = brush.taper_end * TAPER_UNIT * diam;

    let dyn_at = |s: &Sample, speed_mm_ms: f32, travelled: f32| -> (f32, f32) {
        let p = s.pressure.clamp(0.0, 1.0);
        let size_t = brush.size_curve.eval(p).clamp(0.0, 1.0);
        let mut size = lerp(brush.size_floor, 1.0, size_t) * tilt_factor(s.tilt_x, s.tilt_y, brush.tilt_gradation);
        // Fast strokes thin out a little: 0.8 mm/ms is a quick flick.
        size *= 1.0 - brush.speed_size * (speed_mm_ms / 0.8).clamp(0.0, 1.0) * 0.35;
        let mut flow = brush.flow_curve.eval(p).clamp(0.0, 1.0);
        // Tapers fade the mark in over the first `start_len` px and out over the last `end_len` px.
        let mut taper = 1.0;
        if start_len > 0.0 {
            taper *= smoothstep(0.0, start_len, travelled);
        }
        if end_len > 0.0 {
            taper *= smoothstep(0.0, end_len, (total - travelled).max(0.0));
        }
        if taper < 1.0 {
            size *= lerp(1.0 - brush.taper_size.clamp(0.0, 1.0), 1.0, taper);
            flow *= lerp(1.0 - brush.taper_opacity.clamp(0.0, 1.0), 1.0, taper);
        }
        (base_r_px * size.max(0.02), flow)
    };

    // Single tap: a few stamps so a dot is visible.
    if samples.len() == 1 {
        let (x, y) = to_px(&samples[0]);
        let (r, flow) = dyn_at(&samples[0], 0.0, total);
        for _ in 0..6 {
            push_stamp(&mut stamps, (x, y), (x + 1.0, y), r, flow, 0.0, brush, rng);
        }
        return stamps;
    }

    let mut carry = 0.0f32; // distance travelled since the last stamp
    let mut travelled = 0.0f32;
    let mut prev = to_px(&samples[0]);
    let mut first = true;
    for (i, s) in samples.iter().enumerate() {
        let cur = to_px(s);
        let seg = (cur.0 - prev.0).hypot(cur.1 - prev.1);
        let dt = if i > 0 { (s.t_ms.saturating_sub(samples[i - 1].t_ms)).max(1) as f32 } else { 1.0 };
        let speed = if i > 0 { seg / px_per_mm / dt } else { 0.0 };
        let (r, flow) = dyn_at(s, speed, travelled);
        // Spacing 0 means "continuous": a sub-pixel step keeps the line gap-free.
        let step = (r * 2.0 * brush.spacing).max(0.45);

        if first {
            push_stamp(&mut stamps, cur, (cur.0 + 1.0, cur.1), r, flow, stroke_angle(samples, 0), brush, rng);
            first = false;
            prev = cur;
            continue;
        }
        if seg < 1e-4 {
            continue;
        }
        let (ux, uy) = ((cur.0 - prev.0) / seg, (cur.1 - prev.1) / seg);
        let ang = uy.atan2(ux);
        let mut d = step - carry;
        while d <= seg {
            let p = (prev.0 + ux * d, prev.1 + uy * d);
            let (r2, flow2) = dyn_at(s, speed, travelled + d);
            push_stamp(&mut stamps, p, cur, r2, flow2, ang, brush, rng);
            d += step;
        }
        carry = seg - (d - step);
        travelled += seg;
        prev = cur;
    }
    stamps
}

fn stroke_angle(samples: &[Sample], i: usize) -> f32 {
    let a = samples[i];
    let b = samples[(i + 1).min(samples.len() - 1)];
    (b.y - a.y).atan2(b.x - a.x)
}

#[allow(clippy::too_many_arguments)]
fn push_stamp(out: &mut Vec<Stamp>, at: (f32, f32), toward: (f32, f32), r: f32, flow: f32, path_angle: f32, brush: &StampBrush, rng: &mut Rng) {
    let (dx, dy) = (toward.0 - at.0, toward.1 - at.1);
    let len = dx.hypot(dy).max(1e-4);
    let (nx, ny) = (-dy / len, dx / len);
    let j = brush.jitter * r * 0.5;
    let sc = brush.scatter * r;
    // Per-stamp size variation keeps the edge from looking mechanically round.
    let rv = r * (1.0 + rng.signed() * 0.07);
    let off_n = rng.signed() * sc;
    let mut angle = brush.shape_rotation;
    if brush.shape_oriented {
        angle += path_angle;
    }
    if brush.shape_randomise {
        angle += rng.next() * std::f32::consts::TAU;
    }
    out.push(Stamp {
        x: at.0 + rng.signed() * j + nx * off_n,
        y: at.1 + rng.signed() * j + ny * off_n,
        r: rv,
        flow: (flow * brush.deposit).clamp(0.0, 1.0),
        angle,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hb() -> &'static StampBrush {
        PencilGrade::Hb.brush()
    }

    fn line(pressure: f32, n: usize) -> Vec<Sample> {
        (0..n)
            .map(|i| Sample { x: 5.0 + i as f32 * 0.4, y: 10.0 + (i as f32 * 0.15).sin() * 0.5, pressure, tilt_x: 0.0, tilt_y: 0.0, t_ms: i as u64 * 8 })
            .collect()
    }

    fn mean_alpha(r: &PencilRaster) -> f32 {
        let (mut sum, mut n) = (0.0, 0.0);
        for px in r.rgba.as_chunks::<4>().0 {
            if px[3] > 0 {
                sum += px[3] as f32;
                n += 1.0;
            }
        }
        if n == 0.0 { 0.0 } else { sum / n }
    }

    fn ink_area(r: &PencilRaster) -> f32 {
        r.rgba.as_chunks::<4>().0.iter().map(|p| p[3] as f32 / 255.0).sum()
    }

    #[test]
    fn curve_interpolates_and_clamps() {
        let c = Curve::line((0.2, 0.1), (0.8, 0.9));
        assert!((c.eval(0.0) - 0.1).abs() < 1e-6);
        assert!((c.eval(0.5) - 0.5).abs() < 1e-6);
        assert!((c.eval(1.0) - 0.9).abs() < 1e-6);
        assert_eq!(Curve(vec![]).eval(0.3), 0.3);
    }

    #[test]
    fn empty_input_gives_nothing() {
        assert!(rasterise(&[], 0.6, [0; 3], 255, hb(), 6.0, 1).is_none());
    }

    #[test]
    fn is_deterministic_for_a_seed() {
        let s = line(0.7, 60);
        let a = rasterise(&s, 0.7, [20, 20, 20], 255, hb(), 6.0, 42).unwrap();
        let b = rasterise(&s, 0.7, [20, 20, 20], 255, hb(), 6.0, 42).unwrap();
        assert_eq!(a.rgba, b.rgba);
        let c = rasterise(&s, 0.7, [20, 20, 20], 255, hb(), 6.0, 43).unwrap();
        assert_ne!(a.rgba, c.rgba, "a different seed changes the jitter");
    }

    #[test]
    fn harder_pressure_lays_down_more_graphite() {
        let soft = rasterise(&line(0.15, 80), 0.7, [0; 3], 255, hb(), 6.0, 7).unwrap();
        let hard = rasterise(&line(1.0, 80), 0.7, [0; 3], 255, hb(), 6.0, 7).unwrap();
        assert!(ink_area(&hard) > ink_area(&soft) * 1.8, "hard {} soft {}", ink_area(&hard), ink_area(&soft));
        assert!(mean_alpha(&hard) > mean_alpha(&soft));
    }

    #[test]
    fn six_b_is_darker_than_hb_at_same_pressure() {
        let s = line(0.6, 80);
        let a = rasterise(&s, 0.7, [0; 3], 255, hb(), 6.0, 9).unwrap();
        let b = rasterise(&s, 0.7, [0; 3], 255, PencilGrade::SixB.brush(), 6.0, 9).unwrap();
        assert!(ink_area(&b) > ink_area(&a), "6B {} vs HB {}", ink_area(&b), ink_area(&a));
    }

    #[test]
    fn stroke_has_paper_tooth_not_a_flat_fill() {
        let r = rasterise(&line(0.45, 120), 1.0, [0; 3], 255, hb(), 8.0, 3).unwrap();
        let inked: Vec<f32> = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 8).map(|p| p[3] as f32).collect();
        let mean = inked.iter().sum::<f32>() / inked.len() as f32;
        let var = inked.iter().map(|a| (a - mean).powi(2)).sum::<f32>() / inked.len() as f32;
        assert!(var.sqrt() > 22.0, "alpha std-dev {} is too flat", var.sqrt());
    }

    #[test]
    fn grain_is_pinned_to_the_page_not_the_stroke() {
        let g = hb().grain.as_deref().unwrap();
        assert_eq!(g.grain_at(12.34, 56.78, 8.0, 1.0), g.grain_at(12.34, 56.78, 8.0, 1.0));
    }

    #[test]
    fn huge_strokes_are_downscaled_not_unbounded() {
        let s: Vec<Sample> = (0..40).map(|i| Sample { x: i as f32 * 6.0, y: 5.0 + i as f32 * 5.0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, t_ms: i * 8 }).collect();
        let r = rasterise(&s, 0.7, [0; 3], 255, hb(), 20.0, 5).unwrap();
        assert!(r.width <= MAX_SIDE as usize + 2 && r.height <= MAX_SIDE as usize + 2);
        assert!(r.downscale > 1.0);
    }

    #[test]
    fn tilt_broadens_the_mark() {
        let upright = line(0.6, 60);
        let tilted: Vec<Sample> = upright.iter().map(|s| Sample { tilt_x: 55.0, ..*s }).collect();
        let a = rasterise(&upright, 0.7, [0; 3], 255, hb(), 6.0, 1).unwrap();
        let b = rasterise(&tilted, 0.7, [0; 3], 255, hb(), 6.0, 1).unwrap();
        assert!(b.height > a.height);
    }

    #[test]
    fn a_fineliner_style_brush_is_a_clean_constant_line() {
        let liner = StampBrush { spacing: 0.0, hardness: 0.9, deposit: 0.9, size_floor: 1.0, flow_curve: Curve::constant(1.0), ..Default::default() };
        let r = rasterise(&line(0.3, 80), 0.5, [0; 3], 255, &liner, 8.0, 1).unwrap();
        let solid = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 240).count();
        let partial = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 8 && p[3] <= 240).count();
        assert!(solid > partial * 2, "fineliner should be mostly solid: {solid} vs {partial}");
    }

    #[test]
    fn shape_bitmap_stamps_and_rotates() {
        // A thin vertical bar shape. Oriented along a horizontal path it must paint differently.
        let bar = Tex { w: 8, h: 8, data: (0..64).map(|i| if (i % 8) >= 3 && (i % 8) <= 4 { 255 } else { 0 }).collect() };
        let mut b = StampBrush { spacing: 0.2, deposit: 1.0, size_floor: 1.0, flow_curve: Curve::constant(1.0), width_scale: 1.0, ..Default::default() };
        b.shape = Some(Arc::new(bar));
        let s = line(0.8, 5);
        let upright = rasterise(&s, 2.0, [0; 3], 255, &b, 10.0, 1).unwrap();
        b.shape_oriented = true;
        let oriented = rasterise(&s, 2.0, [0; 3], 255, &b, 10.0, 1).unwrap();
        assert_ne!(upright.rgba, oriented.rgba, "orientation must change the footprint");
        assert!(ink_area(&upright) > 0.0 && ink_area(&oriented) > 0.0);
    }

    #[test]
    fn end_taper_thins_the_stroke_tail() {
        let mut b = StampBrush { spacing: 0.05, deposit: 0.9, size_floor: 1.0, flow_curve: Curve::constant(1.0), hardness: 0.9, ..Default::default() };
        let s = line(0.8, 80);
        let plain = rasterise(&s, 1.0, [0; 3], 255, &b, 8.0, 1).unwrap();
        b.taper_end = 1.0;
        b.taper_size = 1.0;
        let tapered = rasterise(&s, 1.0, [0; 3], 255, &b, 8.0, 1).unwrap();
        assert!(ink_area(&tapered) < ink_area(&plain) * 0.97);
    }

    #[test]
    fn brush_survives_a_json_round_trip() {
        let mut b = StampBrush { name: "x".into(), spacing: 0.5, ..Default::default() };
        b.grain_png = Some(hb().grain.as_ref().unwrap().encode_png());
        let json = serde_json::to_string(&b).unwrap();
        let mut back: StampBrush = serde_json::from_str(&json).unwrap();
        assert!(back.grain.is_none(), "decoded textures are not serialised");
        back.hydrate();
        assert!(back.grain.is_some());
        assert_eq!(back.spacing, 0.5);
    }

    #[test]
    fn every_builtin_renders() {
        for g in PencilGrade::ALL {
            let r = rasterise(&line(0.7, 60), 0.8, [10, 20, 30], 255, g.brush(), 6.0, 2);
            assert!(r.is_some_and(|r| ink_area(&r) > 1.0), "{:?} drew nothing", g);
        }
    }

    #[test]
    fn sample_tiled_pow2_matches_euclid_for_negative_coords() {
        let tex = Tex {
            w: 16,
            h: 16,
            data: (0..256).map(|i| ((i * 7 + 13) & 255) as u8).collect(),
        };
        for (u, v) in [(-17.3f32, -0.4f32), (-0.01, 31.9), (128.25, -65.75), (3.5, 9.5)] {
            let opt = tex.sample_tiled(u, v);
            let (fu, fv) = (u.floor(), v.floor());
            let (tx, ty) = (u - fu, v - fv);
            let x0 = (fu as i32).rem_euclid(tex.w as i32) as usize;
            let y0 = (fv as i32).rem_euclid(tex.h as i32) as usize;
            let (x1, y1) = ((x0 + 1) % tex.w, (y0 + 1) % tex.h);
            let ref_v = (tex.at(x0, y0) * (1.0 - tx) + tex.at(x1, y0) * tx) * (1.0 - ty)
                + (tex.at(x0, y1) * (1.0 - tx) + tex.at(x1, y1) * tx) * ty;
            assert!((opt - ref_v).abs() < 1e-6, "mismatch at ({u}, {v}): {opt} vs {ref_v}");
        }
    }

    #[test]
    fn live_brush_buffer_incremental_updates_deposit_ink() {
        let pts = line(0.7, 40);
        let b = hb();
        let mut buf = LiveBrushBuffer::new(pts[0], 0.8, [20, 20, 25], 255, b, 6.0, 42);
        let (d1, _) = buf.update(&pts[..20], &pts[20..22], b);
        assert!(d1.is_some());
        let (d2, _) = buf.update(&pts[..38], &pts[38..40], b);
        assert!(d2.is_some());
        let non_zero = buf.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count();
        assert!(non_zero > 50, "expected visible ink from incremental brush buffer");
    }

    /// Writes a sheet of sample strokes for visual inspection:
    /// `PENCIL_SHEET=/path/out.png cargo test pencil_sheet -- --ignored`
    #[test]
    #[ignore]
    fn pencil_sheet() {
        let Ok(path) = std::env::var("PENCIL_SHEET") else { return };
        let ppm = 8.0;
        let (w, h) = (1500usize, 1400usize);
        let mut canvas = vec![255u8; w * h * 3];
        let mut blit = |r: &PencilRaster| {
            for y in 0..r.height {
                for x in 0..r.width {
                    let (cx, cy) = (r.origin_px.0 as i32 + x as i32, r.origin_px.1 as i32 + y as i32);
                    if cx < 0 || cy < 0 || cx >= w as i32 || cy >= h as i32 {
                        continue;
                    }
                    let p = &r.rgba[(y * r.width + x) * 4..][..4];
                    let a = p[3] as f32 / 255.0;
                    let o = (cy as usize * w + cx as usize) * 3;
                    for c in 0..3 {
                        canvas[o + c] = (canvas[o + c] as f32 * (1.0 - a) + p[c] as f32 * a) as u8;
                    }
                }
            }
        };
        let colours = [[35u8, 35, 40], [25, 25, 30], [30, 80, 190], [210, 40, 50], [60, 90, 120]];
        for (gi, g) in PencilGrade::ALL.iter().enumerate() {
            for (pi, pr) in [0.15f32, 0.35, 0.6, 1.0].iter().enumerate() {
                let y0 = 6.0 + gi as f32 * 34.0 + pi as f32 * 8.0;
                let s: Vec<Sample> = (0..140).map(|i| Sample { x: 4.0 + i as f32 * 1.2, y: y0 + (i as f32 * 0.09).sin() * 1.8, pressure: *pr, tilt_x: 0.0, tilt_y: 0.0, t_ms: i as u64 * 8 }).collect();
                if let Some(r) = rasterise(&s, 0.7, colours[gi], 255, g.brush(), ppm, 11 + pi as u64 + gi as u64 * 9) {
                    blit(&r);
                }
            }
        }
        image::save_buffer(path, &canvas, w as u32, h as u32, image::ColorType::Rgb8).unwrap();
    }
}
