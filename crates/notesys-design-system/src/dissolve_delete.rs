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
