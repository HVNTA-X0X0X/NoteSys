#![forbid(unsafe_code)]
//! Realistic Apple-grade physics-driven dust disintegration for deleted cards & blocks.
//!
//! Zero-dependency, zero-allocation-per-frame particle simulation featuring:
//! - Value/simplex-style noisy erosion wavefront (left-to-right or radial from click origin)
//! - 800–1,400 multi-scale surface-sampled micro-particles (motes, flecks, highlight specks)
//! - Curl-noise turbulence, upward thermal buoyancy, mass-dependent air drag & rotational tumble
//! - Reversible time (`1.0 -> 0.0`) for smooth Undo reassembly

/// Grain scale category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrainKind {
    /// Fine dust mote (`1.0..1.8 px`).
    Mote,
    /// Medium surface fleck (`2.0..3.2 px`).
    Fleck,
    /// Subtle fading highlight speck (`1.2..2.2 px`).
    Highlight,
}

/// One simulated dust grain.
#[derive(Clone, Copy, Debug)]
pub struct DustGrain {
    pub origin_x: f32,
    pub origin_y: f32,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub angle: f32,
    pub angular_vel: f32,
    pub base_size: f32,
    pub size: f32,
    pub alpha: f32,
    pub drag: f32,
    pub buoyancy: f32,
    pub release_t: f32,
    pub life: f32,
    pub max_life: f32,
    pub kind: GrainKind,
    pub rgba: [u8; 4],
}

/// Pre-allocated pool of dust disintegration grains for a single deleted surface.
#[derive(Clone, Debug)]
pub struct DustDisintegration {
    pub rect: [f32; 4],
    pub grains: Vec<DustGrain>,
    pub elapsed: f32,
    pub duration: f32,
    pub reversing: bool,
    pub undoable: bool,
    pub active: bool,
}

impl DustDisintegration {
    /// Spawn 800..=1,400 surface-sampled grains across `rect = [min_x, min_y, max_x, max_y]`.
    pub fn spawn_from_rect(
        rect: [f32; 4],
        click_origin: Option<[f32; 2]>,
        palette_colors: &[[u8; 4]],
        requested_count: usize,
        seed: u64,
        undoable: bool,
    ) -> Self {
        let count = requested_count.clamp(800, 1400);
        let min_x = rect[0];
        let min_y = rect[1];
        let w = (rect[2] - rect[0]).max(8.0);
        let h = (rect[3] - rect[1]).max(8.0);
        let default_palette: [[u8; 4]; 4] = [
            [24, 24, 27, 235],
            [63, 63, 70, 210],
            [228, 228, 231, 220],
            [59, 130, 246, 200],
        ];
        let colors = if palette_colors.is_empty() {
            &default_palette[..]
        } else {
            palette_colors
        };

        let mut rng = seed ^ 0x9E37_79B9_7F4A_7C15;
        let mut next_u32 = || -> u32 {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 32) as u32
        };
        let mut next_f32 = || -> f32 { (next_u32() as f32) / (u32::MAX as f32) };

        let mut grains = Vec::with_capacity(count);
        let duration = 0.85_f32;

        for idx in 0..count {
            let u = next_f32();
            let v = next_f32();
            let ox = min_x + u * w;
            let oy = min_y + v * h;

            // Wavefront progress 0..1 modulated by 2D value noise for organic erosion.
            let base_wave = if let Some([cx, cy]) = click_origin {
                let dx = (ox - cx) / w.max(1.0);
                let dy = (oy - cy) / h.max(1.0);
                (dx * dx + dy * dy).sqrt().clamp(0.0, 1.4) / 1.4
            } else {
                u
            };
            let n = value_noise_2d(u * 6.0 + 1.3, v * 6.0 + 2.7);
            let release_t = (base_wave * 0.42 + n * 0.16).clamp(0.0, 0.52);

            let roll = idx % 10;
            let (kind, base_size, drag, buoyancy) = if roll < 6 {
                (
                    GrainKind::Mote,
                    1.0 + next_f32() * 0.8,
                    2.6 + next_f32() * 1.1,
                    -36.0 - next_f32() * 34.0,
                )
            } else if roll < 9 {
                (
                    GrainKind::Fleck,
                    2.0 + next_f32() * 1.2,
                    1.9 + next_f32() * 0.8,
                    -22.0 - next_f32() * 24.0,
                )
            } else {
                (
                    GrainKind::Highlight,
                    1.2 + next_f32() * 1.0,
                    3.0 + next_f32() * 1.2,
                    -44.0 - next_f32() * 38.0,
                )
            };

            let col = colors[idx % colors.len()];
            let vx = (next_f32() - 0.35) * 42.0;
            let vy = -12.0 - next_f32() * 28.0;
            let angular_vel = (next_f32() - 0.5) * 9.0;
            let max_life = (duration - release_t).max(0.28);

            grains.push(DustGrain {
                origin_x: ox,
                origin_y: oy,
                x: ox,
                y: oy,
                vx,
                vy,
                angle: next_f32() * core::f32::consts::TAU,
                angular_vel,
                base_size,
                size: base_size,
                alpha: 1.0,
                drag,
                buoyancy,
                release_t,
                life: 0.0,
                max_life,
                kind,
                rgba: col,
            });
        }

        Self {
            rect,
            grains,
            elapsed: 0.0,
            duration,
            reversing: false,
            undoable,
            active: true,
        }
    }

    /// Trigger smooth reverse-time reassembly (for Undo).
    pub fn trigger_reverse(&mut self) {
        self.reversing = true;
        self.active = true;
    }

    /// Erosion wavefront fraction `[0.0..1.0]` for masking the underlying card before full breakup.
    #[inline]
    pub fn wavefront_progress(&self) -> f32 {
        (self.elapsed / (self.duration * 0.6)).clamp(0.0, 1.0)
    }

    /// Step physics with zero heap allocations. Returns `true` while still animating.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.active {
            return false;
        }
        let dt = dt.clamp(0.0005, 0.05);
        if self.reversing {
            self.elapsed = (self.elapsed - dt * 1.35).max(0.0);
            let t = self.elapsed;
            for g in &mut self.grains {
                let local = ((t - g.release_t) / g.max_life).clamp(0.0, 1.0);
                // Ease-out pull back to exact origin
                let pull = 1.0 - (1.0 - local) * (1.0 - local);
                g.x = g.origin_x + (g.x - g.origin_x) * (1.0 - (dt * 14.0).min(0.95));
                g.y = g.origin_y + (g.y - g.origin_y) * (1.0 - (dt * 14.0).min(0.95));
                g.angle *= 1.0 - (dt * 12.0).min(0.95);
                g.size = g.base_size * (0.25 + 0.75 * (1.0 - pull * 0.7));
                g.alpha = 1.0 - pull * 0.85;
            }
            if self.elapsed <= 0.001 {
                self.active = false;
            }
            return self.active;
        }

        self.elapsed += dt;
        let t = self.elapsed;
        let mut i = 0;
        let mut any_alive = false;

        while i < self.grains.len() {
            let g = &mut self.grains[i];
            if t < g.release_t {
                g.alpha = 1.0;
                g.size = g.base_size;
                any_alive = true;
                i += 1;
                continue;
            }
            let age = t - g.release_t;
            let norm = (age / g.max_life).clamp(0.0, 1.0);
            if norm >= 1.0 {
                g.alpha = 0.0;
                g.size = 0.0;
                if !self.undoable {
                    self.grains.swap_remove(i);
                    continue;
                }
                i += 1;
                continue;
            }

            any_alive = true;
            let (cx, cy) = curl_noise_2d(g.x * 0.018, g.y * 0.018, t * 1.4);
            let ax = cx * 95.0 - g.drag * g.vx;
            let ay = cy * 95.0 + g.buoyancy - g.drag * g.vy;
            g.vx += ax * dt;
            g.vy += ay * dt;
            g.x += g.vx * dt;
            g.y += g.vy * dt;
            g.angle += g.angular_vel * dt;

            // Ease-out evaporation: 1 - (1 - (1 - norm))^3 -> smooth fade & shrink
            let rem = 1.0 - norm;
            let ease = 1.0 - (1.0 - rem) * (1.0 - rem);
            g.alpha = ease;
            g.size = g.base_size * (0.2 + 0.8 * ease);
            g.life = age;
            i += 1;
        }

        if !any_alive || self.elapsed >= self.duration + 0.05 {
            self.active = false;
        }
        self.active
    }
}

#[inline]
fn hash_2d(ix: i32, iy: i32) -> f32 {
    let mut n = ix.wrapping_mul(374_761_393).wrapping_add(iy.wrapping_mul(668_265_263));
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) as u32 as f32) / (u32::MAX as f32)
}

#[inline]
fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn value_noise_2d(x: f32, y: f32) -> f32 {
    let ix = x.floor() as i32;
    let iy = y.floor() as i32;
    let fx = smooth(x - ix as f32);
    let fy = smooth(y - iy as f32);
    let a = hash_2d(ix, iy);
    let b = hash_2d(ix + 1, iy);
    let c = hash_2d(ix, iy + 1);
    let d = hash_2d(ix + 1, iy + 1);
    let top = a + (b - a) * fx;
    let bot = c + (d - c) * fx;
    top + (bot - top) * fy
}

#[inline]
fn curl_noise_2d(x: f32, y: f32, t: f32) -> (f32, f32) {
    let eps = 0.05;
    let n_y1 = value_noise_2d(x + t * 0.4, y + eps);
    let n_y0 = value_noise_2d(x + t * 0.4, y - eps);
    let n_x1 = value_noise_2d(x + eps + t * 0.4, y);
    let n_x0 = value_noise_2d(x - eps + t * 0.4, y);
    let dndy = (n_y1 - n_y0) / (2.0 * eps);
    let dndx = (n_x1 - n_x0) / (2.0 * eps);
    (dndy, -dndx)
}

/// History-independent deterministic reversible dust pose for Undo trajectories.
pub mod dust_pose {
    #[derive(Clone, Copy, Debug)]
    pub struct Grain {
        pub x: f32,
        pub y: f32,
        pub drift_x: f32,
        pub drift_y: f32,
        pub curl: f32,
        pub release: f32,
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Pose {
        pub x: f32,
        pub y: f32,
        pub opacity: f32,
    }

    /// Generate release in `0..=0.85` from the erosion front and a stable seed.
    pub fn pose(grain: Grain, progress: f32) -> Pose {
        let release = grain.release.clamp(0.0, 0.85);
        let age = ((progress - release) / (1.0 - release)).clamp(0.0, 1.0);
        let travel = age * (2.0 - age);
        let curl = grain.curl * age * age * (1.0 - age);
        let remaining = 1.0 - age;
        Pose {
            x: grain.x + grain.drift_x * travel + curl,
            y: grain.y + grain.drift_y * travel - curl * 0.35,
            opacity: remaining * remaining,
        }
    }
}

// ============================================================================
// Optimized 3-Stratum Curl-Noise DustDeleteEngine (Vapor, Grain, Shimmer)
// ============================================================================

/// Origin pattern for the organic dissolution wave.
#[derive(Clone, Copy, Debug)]
pub enum WaveOrigin {
    TapPoint { x: f32, y: f32 },
    LeftToRight,
    Upward,
}

/// Three physical particle strata matching the Metal dust effect.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stratum {
    /// 1px lightweight atmospheric mist that drifts farthest.
    Vapor = 0,
    /// 2px crisp pigment grains carrying the element's true color.
    Grain = 1,
    /// Specular micro-motes that catch light and twinkle briefly.
    Shimmer = 2,
}

#[derive(Clone, Copy, Debug)]
pub struct DustConfig {
    pub max_particles: usize,
    pub wave_speed: f32,
    pub wave_band_px: f32,
    pub curl_strength: f32,
    pub curl_scale: f32,
    pub buoyancy_y: f32,
    pub drag: f32,
    pub time_scale: f32,
}

impl Default for DustConfig {
    fn default() -> Self {
        Self {
            max_particles: 16_384,
            wave_speed: 620.0,
            wave_band_px: 38.0,
            curl_strength: 145.0,
            curl_scale: 0.014,
            buoyancy_y: -38.0,
            drag: 1.85,
            time_scale: 1.0,
        }
    }
}

/// Zero-copy borrowed RGBA8 image view for the element snapshot being dissolved.
#[derive(Clone, Copy)]
pub struct RgbaView<'a> {
    pub width: usize,
    pub height: usize,
    pub pixels: &'a [u8],
}

impl<'a> RgbaView<'a> {
    pub fn new(width: usize, height: usize, pixels: &'a [u8]) -> Self {
        debug_assert_eq!(pixels.len(), width * height * 4);
        Self {
            width,
            height,
            pixels,
        }
    }
}

struct XorShift64(u64);

impl XorShift64 {
    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline]
    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 * (1.0 / (1u64 << 24) as f32)
    }

    #[inline]
    fn next_signed(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

#[inline]
fn spatial_noise(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x27D4_EB2D) ^ y.wrapping_mul(0x1656_67B1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    (h & 0xFFFF) as f32 * (1.0 / 65535.0)
}

#[inline]
fn curl_velocity(x: f32, y: f32, t: f32, scale: f32) -> (f32, f32) {
    let sx = x * scale;
    let sy = y * scale;
    let a = sx + t;
    let b = sy - 0.7 * t;
    let c = 1.7 * sx - 1.3 * sy + 1.1 * t;
    let dpsi_dy = -a.sin() * b.sin() - 0.65 * c.cos();
    let dpsi_dx = a.cos() * b.cos() + 0.85 * c.cos();
    (dpsi_dy, -dpsi_dx)
}

struct DustParticles {
    len: usize,
    cap: usize,
    x: Vec<f32>,
    y: Vec<f32>,
    vx: Vec<f32>,
    vy: Vec<f32>,
    age: Vec<f32>,
    inv_life: Vec<f32>,
    seed: Vec<f32>,
    rgba: Vec<u32>,
    stratum: Vec<u8>,
}

impl DustParticles {
    fn with_capacity(cap: usize) -> Self {
        Self {
            len: 0,
            cap,
            x: vec![0.0; cap],
            y: vec![0.0; cap],
            vx: vec![0.0; cap],
            vy: vec![0.0; cap],
            age: vec![0.0; cap],
            inv_life: vec![1.0; cap],
            seed: vec![0.0; cap],
            rgba: vec![0; cap],
            stratum: vec![0; cap],
        }
    }

    #[inline]
    fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        x: f32,
        y: f32,
        vx: f32,
        vy: f32,
        life_secs: f32,
        seed: f32,
        rgba: u32,
        stratum: Stratum,
    ) {
        if self.len >= self.cap {
            return;
        }
        let i = self.len;
        self.x[i] = x;
        self.y[i] = y;
        self.vx[i] = vx;
        self.vy[i] = vy;
        self.age[i] = 0.0;
        self.inv_life[i] = 1.0 / life_secs.max(0.05);
        self.seed[i] = seed;
        self.rgba[i] = rgba;
        self.stratum[i] = stratum as u8;
        self.len += 1;
    }

    #[inline]
    fn swap_remove(&mut self, i: usize) {
        self.len -= 1;
        let last = self.len;
        if i != last {
            self.x[i] = self.x[last];
            self.y[i] = self.y[last];
            self.vx[i] = self.vx[last];
            self.vy[i] = self.vy[last];
            self.age[i] = self.age[last];
            self.inv_life[i] = self.inv_life[last];
            self.seed[i] = self.seed[last];
            self.rgba[i] = self.rgba[last];
            self.stratum[i] = self.stratum[last];
        }
    }
}

struct ActiveDissolve {
    offset_x: f32,
    offset_y: f32,
    origin: WaveOrigin,
    wave_dist: f32,
    max_dist: f32,
    pending: Vec<PendingPixel>,
}

#[derive(Clone, Copy)]
struct PendingPixel {
    local_x: u16,
    local_y: u16,
    trigger_dist: f32,
    rgba: u32,
}

pub struct DustDeleteEngine {
    width: usize,
    height: usize,
    config: DustConfig,
    particles: DustParticles,
    dissolves: Vec<ActiveDissolve>,
    elapsed: f32,
    rng: XorShift64,
}

impl DustDeleteEngine {
    pub fn new(width: usize, height: usize, config: DustConfig) -> Self {
        Self {
            width,
            height,
            particles: DustParticles::with_capacity(config.max_particles),
            config,
            dissolves: Vec::with_capacity(8),
            elapsed: 0.0,
            rng: XorShift64(0x9E37_79B9_7F4A_7C15),
        }
    }

    #[inline]
    pub fn active_particles(&self) -> usize {
        self.particles.len
    }

    #[inline]
    pub fn is_idle(&self) -> bool {
        self.particles.len == 0 && self.dissolves.is_empty()
    }

    #[inline]
    pub fn config_mut(&mut self) -> &mut DustConfig {
        &mut self.config
    }

    pub fn clear(&mut self) {
        self.particles.clear();
        self.dissolves.clear();
    }

    /// Procedural zero-image dissolve for UI cards/elements using a 4-color palette.
    pub fn trigger_rect_dissolve(
        &mut self,
        rect_xywh: [f32; 4],
        palette: &[[u8; 4]; 4],
        origin: WaveOrigin,
        target_particles: usize,
    ) {
        let [rx, ry, rw, rh] = rect_xywh;
        let w = (rw.round() as usize).max(4);
        let h = (rh.round() as usize).max(4);
        let total_px = w * h;
        let target = target_particles.clamp(128, self.config.max_particles);
        let stride = ((total_px as f32 / target as f32).sqrt().floor() as usize).max(2);
        let est_count = (w / stride) * (h / stride);
        let mut pending = Vec::with_capacity(est_count);
        let mut max_dist = 1.0_f32;
        let band = self.config.wave_band_px;

        for y in (0..h).step_by(stride) {
            for x in (0..w).step_by(stride) {
                let col = palette[((x + y) / stride) & 3];
                let rgba = (col[0] as u32)
                    | ((col[1] as u32) << 8)
                    | ((col[2] as u32) << 16)
                    | ((col[3] as u32) << 24);
                let base_dist = match origin {
                    WaveOrigin::TapPoint { x: ox, y: oy } => {
                        (x as f32 - ox).hypot(y as f32 - oy)
                    }
                    WaveOrigin::LeftToRight => x as f32,
                    WaveOrigin::Upward => (h - 1 - y) as f32,
                };
                let jitter = (spatial_noise(x as u32, y as u32) - 0.5) * band;
                let trigger_dist = (base_dist + jitter).max(0.0);
                if trigger_dist > max_dist {
                    max_dist = trigger_dist;
                }
                pending.push(PendingPixel {
                    local_x: x as u16,
                    local_y: y as u16,
                    trigger_dist,
                    rgba,
                });
            }
        }

        if self.dissolves.len() >= 6 {
            self.dissolves.swap_remove(0);
        }
        self.dissolves.push(ActiveDissolve {
            offset_x: rx,
            offset_y: ry,
            origin,
            wave_dist: 0.0,
            max_dist,
            pending,
        });
    }

    pub fn trigger_dissolve(
        &mut self,
        snapshot: RgbaView<'_>,
        offset_x: f32,
        offset_y: f32,
        origin: WaveOrigin,
        target_particles: usize,
    ) {
        let total_px = snapshot.width * snapshot.height;
        if total_px == 0 {
            return;
        }
        let target = target_particles.clamp(256, self.config.max_particles);
        let stride = ((total_px as f32 / target as f32).sqrt().floor() as usize).max(1);
        let est_count = (snapshot.width / stride) * (snapshot.height / stride);
        let mut pending = Vec::with_capacity(est_count);
        let mut max_dist = 1.0f32;

        let w = snapshot.width;
        let h = snapshot.height;
        let band = self.config.wave_band_px;

        for y in (0..h).step_by(stride) {
            let row_base = y * w * 4;
            for x in (0..w).step_by(stride) {
                let idx = row_base + x * 4;
                if idx + 3 >= snapshot.pixels.len() {
                    continue;
                }
                let a = snapshot.pixels[idx + 3];
                if a < 18 {
                    continue;
                }
                let r = snapshot.pixels[idx] as u32;
                let g = snapshot.pixels[idx + 1] as u32;
                let b = snapshot.pixels[idx + 2] as u32;
                let rgba = r | (g << 8) | (b << 16) | ((a as u32) << 24);
                let base_dist = match origin {
                    WaveOrigin::TapPoint { x: ox, y: oy } => {
                        (x as f32 - ox).hypot(y as f32 - oy)
                    }
                    WaveOrigin::LeftToRight => x as f32,
                    WaveOrigin::Upward => (h - 1 - y) as f32,
                };
                let jitter = (spatial_noise(x as u32, y as u32) - 0.5) * band;
                let trigger_dist = (base_dist + jitter).max(0.0);
                if trigger_dist > max_dist {
                    max_dist = trigger_dist;
                }
                pending.push(PendingPixel {
                    local_x: x as u16,
                    local_y: y as u16,
                    trigger_dist,
                    rgba,
                });
            }
        }

        self.dissolves.push(ActiveDissolve {
            offset_x,
            offset_y,
            origin,
            wave_dist: 0.0,
            max_dist,
            pending,
        });
    }

    /// Advance dissolution waves and particle physics by `dt` seconds. Zero heap allocations.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.05) * self.config.time_scale;
        if dt <= 0.0 {
            return;
        }
        self.elapsed += dt;

        let wave_step = self.config.wave_speed * dt;
        let mut d_idx = 0;
        while d_idx < self.dissolves.len() {
            let d = &mut self.dissolves[d_idx];
            d.wave_dist += wave_step;
            let front = d.wave_dist;
            let ox = d.offset_x;
            let oy = d.offset_y;

            let mut p_idx = 0;
            while p_idx < d.pending.len() {
                if d.pending[p_idx].trigger_dist <= front {
                    let px = d.pending.swap_remove(p_idx);
                    let wx = ox + px.local_x as f32;
                    let wy = oy + px.local_y as f32;

                    let roll = self.rng.next_f32();
                    let (stratum, life, speed_mul) = if roll < 0.48 {
                        (Stratum::Vapor, 0.95 + self.rng.next_f32() * 0.65, 1.30)
                    } else if roll < 0.90 {
                        (Stratum::Grain, 0.70 + self.rng.next_f32() * 0.50, 0.85)
                    } else {
                        (Stratum::Shimmer, 0.55 + self.rng.next_f32() * 0.45, 1.15)
                    };

                    let (dir_x, dir_y) = match d.origin {
                        WaveOrigin::TapPoint { x: tx, y: ty } => {
                            let dx = px.local_x as f32 - tx;
                            let dy = px.local_y as f32 - ty;
                            let inv = 1.0 / (dx * dx + dy * dy + 1.0).sqrt();
                            (dx * inv, dy * inv)
                        }
                        WaveOrigin::LeftToRight => (1.0, -0.15),
                        WaveOrigin::Upward => (0.0, -1.0),
                    };

                    let burst = (32.0 + self.rng.next_f32() * 58.0) * speed_mul;
                    let vx = dir_x * burst + self.rng.next_signed() * 28.0;
                    let vy = dir_y * burst + self.rng.next_signed() * 28.0 - 12.0;

                    self.particles.push(
                        wx,
                        wy,
                        vx,
                        vy,
                        life,
                        self.rng.next_f32() * 6.283_185,
                        px.rgba,
                        stratum,
                    );
                } else {
                    p_idx += 1;
                }
            }

            if d.pending.is_empty() && d.wave_dist > d.max_dist + self.config.wave_band_px {
                self.dissolves.swap_remove(d_idx);
            } else {
                d_idx += 1;
            }
        }

        let drag_factor = (-self.config.drag * dt).exp();
        let curl_strength = self.config.curl_strength;
        let curl_scale = self.config.curl_scale;
        let buoyancy_y = self.config.buoyancy_y;
        let t = self.elapsed * 1.4;

        let mut i = 0;
        while i < self.particles.len {
            let next_age = self.particles.age[i] + dt * self.particles.inv_life[i];
            if next_age >= 1.0 {
                self.particles.swap_remove(i);
                continue;
            }
            self.particles.age[i] = next_age;

            let px = self.particles.x[i];
            let py = self.particles.y[i];
            let stratum = self.particles.stratum[i];

            let (cx, cy) = curl_velocity(px, py, t, curl_scale);
            let stratum_lift = match stratum {
                0 => 1.35,
                1 => 0.72,
                _ => 1.10,
            };

            let vx = (self.particles.vx[i] + cx * curl_strength * stratum_lift * dt) * drag_factor;
            let vy = (self.particles.vy[i] + (cy * curl_strength + buoyancy_y) * stratum_lift * dt)
                * drag_factor;

            self.particles.vx[i] = vx;
            self.particles.vy[i] = vy;
            self.particles.x[i] = px + vx * dt;
            self.particles.y[i] = py + vy * dt;

            i += 1;
        }
    }

    /// Zero-allocation particle visitor for GPU mesh batching (`egui::Mesh` quads).
    #[inline]
    pub fn for_each_render_particle(&self, mut emit: impl FnMut(f32, f32, f32, u8, u8, u8, u8)) {
        let t = self.elapsed * 14.0;
        for i in 0..self.particles.len {
            let age = self.particles.age[i];
            let one_minus = 1.0 - age;
            let mut fade = one_minus * one_minus;

            let rgba = self.particles.rgba[i];
            let mut r = (rgba & 0xFF) as u16;
            let mut g = ((rgba >> 8) & 0xFF) as u16;
            let mut b = ((rgba >> 16) & 0xFF) as u16;
            let base_a = ((rgba >> 24) & 0xFF) as f32;

            let stratum = self.particles.stratum[i];
            let size = if stratum == Stratum::Shimmer as u8 {
                let twinkle = 0.55 + 0.45 * (t + self.particles.seed[i]).sin();
                fade *= twinkle;
                r = (r + 90).min(255);
                g = (g + 90).min(255);
                b = (b + 100).min(255);
                1.6
            } else if stratum == Stratum::Vapor as u8 {
                fade *= 0.72;
                1.3
            } else {
                2.2
            };

            let alpha = (base_a * fade) as u16;
            if alpha < 4 {
                continue;
            }
            emit(
                self.particles.x[i],
                self.particles.y[i],
                size,
                r as u8,
                g as u8,
                b as u8,
                alpha.min(255) as u8,
            );
        }
    }

    pub fn render_rgba(&self, out: &mut [u8]) {
        debug_assert_eq!(out.len(), self.width * self.height * 4);
        let w = self.width as isize;
        let h = self.height as isize;
        let t = self.elapsed * 14.0;

        for i in 0..self.particles.len {
            let x = self.particles.x[i] as isize;
            let y = self.particles.y[i] as isize;
            if x < 0 || y < 0 || x >= w || y >= h {
                continue;
            }
            let age = self.particles.age[i];
            let one_minus = 1.0 - age;
            let mut fade = one_minus * one_minus;

            let rgba = self.particles.rgba[i];
            let mut r = (rgba & 0xFF) as u16;
            let mut g = ((rgba >> 8) & 0xFF) as u16;
            let mut b = ((rgba >> 16) & 0xFF) as u16;
            let base_a = ((rgba >> 24) & 0xFF) as f32;

            let stratum = self.particles.stratum[i];
            if stratum == Stratum::Shimmer as u8 {
                let twinkle = 0.55 + 0.45 * (t + self.particles.seed[i]).sin();
                fade *= twinkle;
                r = (r + 90).min(255);
                g = (g + 90).min(255);
                b = (b + 100).min(255);
            } else if stratum == Stratum::Vapor as u8 {
                fade *= 0.72;
            }

            let alpha = (base_a * fade) as u16;
            if alpha < 4 {
                continue;
            }
            blend_pixel(out, self.width, x as usize, y as usize, r, g, b, alpha);
            if stratum == Stratum::Grain as u8 && x + 1 < w && y + 1 < h {
                let soft_a = alpha >> 1;
                blend_pixel(out, self.width, (x + 1) as usize, y as usize, r, g, b, soft_a);
                blend_pixel(out, self.width, x as usize, (y + 1) as usize, r, g, b, soft_a);
            }
        }
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn blend_pixel(
    out: &mut [u8],
    width: usize,
    x: usize,
    y: usize,
    sr: u16,
    sg: u16,
    sb: u16,
    sa: u16,
) {
    let idx = (y * width + x) * 4;
    if idx + 3 >= out.len() {
        return;
    }
    let inv_a = 255 - sa;
    out[idx] = ((sr * sa + out[idx] as u16 * inv_a) >> 8) as u8;
    out[idx + 1] = ((sg * sa + out[idx + 1] as u16 * inv_a) >> 8) as u8;
    out[idx + 2] = ((sb * sa + out[idx + 2] as u16 * inv_a) >> 8) as u8;
    let da = out[idx + 3] as u16;
    out[idx + 3] = (sa + ((da * inv_a) >> 8)).min(255) as u8;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dust_pose_is_history_independent_and_has_exact_endpoints() {
        let grain = dust_pose::Grain {
            x: 3.0,
            y: 4.0,
            drift_x: 8.0,
            drift_y: -2.0,
            curl: 1.0,
            release: 0.2,
        };
        let forward = dust_pose::pose(grain, 0.5);
        let end = dust_pose::pose(grain, 1.0);
        let backward = dust_pose::pose(grain, 0.5);
        assert_eq!(forward, backward);
        assert_eq!(end.opacity, 0.0);
        assert_eq!(
            dust_pose::pose(grain, 0.0),
            dust_pose::Pose { x: 3.0, y: 4.0, opacity: 1.0 }
        );
    }

    #[test]
    fn dust_disintegration_spawns_bounded_grains_and_settles_with_undo() {
        let mut dust = DustDisintegration::spawn_from_rect(
            [100.0, 100.0, 320.0, 180.0],
            Some([140.0, 130.0]),
            &[],
            1100,
            42,
            true,
        );
        assert_eq!(dust.grains.len(), 1100);
        for _ in 0..70 {
            if !dust.step(1.0 / 60.0) {
                break;
            }
        }
        assert!(!dust.active);
        dust.trigger_reverse();
        assert!(dust.active);
        for _ in 0..90 {
            if !dust.step(1.0 / 60.0) {
                break;
            }
        }
        assert!(!dust.active);
    }
}
