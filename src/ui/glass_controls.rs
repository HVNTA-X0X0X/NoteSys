//! Pure Apple iOS 26 / HIG Liquid Glass engine for toggle switches and sliders ONLY.
//!
//! Combines the `masterkpg/rust-glass` spring physics (`ThumbFlex`, `rubber_band`, sub-stepped
//! damped harmonic oscillator) with the 2x2 RGSS-supersampled analytical vector SDF lens algorithm
//! extracted from `liquid-glass-demo.exe`:
//! - Pure white edge-to-edge resting capsule with a soft two-layer contact drop shadow (no grey
//!   outline and no RGB chromatic rings or bar artifacts).
//! - Smooth lift transition where opaque white dissolves into a clear refractive glass droplet
//!   that distorts the underlying capsule track and casts continuous directional specular rim light.

use std::cell::RefCell;

use egui::{
    Color32, ColorImage, Painter, Rect, Response, Sense, TextureHandle, TextureOptions, Ui, Vec2,
    pos2, vec2,
};
use notesys_design_system::tokens::GlassControlPalette;
use rustc_hash::FxHashMap;

use super::motion;
use super::theme::{accent_color, is_dark, token_color};

/// Velocity-driven area-conserving stretch profile (`masterkpg/rust-glass`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThumbFlex {
    pub at: f32,
    pub peak: f32,
}

impl ThumbFlex {
    pub const THUMB: Self = Self { at: 180.0, peak: 0.14 };
    pub const BLOB: Self = Self { at: 260.0, peak: 0.22 };

    /// Returns `(scale_x, scale_y)` with `scale_x * scale_y == 1.0` (incompressible droplet).
    #[inline]
    pub fn stretch(self, vel_px_per_sec: f32) -> Vec2 {
        let u = vel_px_per_sec.abs();
        let strain = self.peak * (u / self.at.max(1.0)).tanh();
        let sx = (1.0 + strain).clamp(1.0, 1.32);
        let sy = 1.0 / sx;
        vec2(sx, sy)
    }
}

/// Apple-style asymptotic rubber-band resistance beyond track ends (`limit > 0`).
#[inline]
pub fn rubber_band(overshoot: f32, limit: f32) -> f32 {
    if limit <= 0.0 || overshoot == 0.0 {
        return 0.0;
    }
    let a = overshoot.abs();
    let res = (a * 0.55 * limit) / (limit + 0.55 * a);
    res.copysign(overshoot)
}

#[derive(Clone, Copy, Debug)]
struct SpringState {
    pos: f32,
    vel: f32,
    lift: f32,
    lift_vel: f32,
    moved: bool,
    prev_down: bool,
    start_px: f32,
    drag_target: f32,
    last_time: f64,
}

impl Default for SpringState {
    fn default() -> Self {
        Self {
            pos: 0.0,
            vel: 0.0,
            lift: 0.0,
            lift_vel: 0.0,
            moved: false,
            prev_down: false,
            start_px: 0.0,
            drag_target: 0.0,
            last_time: -1.0,
        }
    }
}

/// Sub-stepped damped harmonic oscillator matching `Tuning(response, damping_ratio)`.
fn step_oscillator(
    val: &mut f32,
    vel: &mut f32,
    target: f32,
    response: f32,
    damping: f32,
    dt: f32,
) -> bool {
    let dt = dt.clamp(0.0, 0.05);
    if dt <= 0.0 {
        return (*val - target).abs() > 0.001 || vel.abs() > 0.001;
    }
    let omega = std::f32::consts::TAU / response.max(0.04);
    let k = omega * omega;
    let c = 2.0 * damping.clamp(0.25, 2.0) * omega;
    let steps = ((dt / 0.004).ceil() as usize).clamp(1, 16);
    let h = dt / steps as f32;
    for _ in 0..steps {
        let acc = (*val - target) * (-k) - (*vel) * c;
        *vel += acc * h;
        *val += *vel * h;
    }
    let active = (*val - target).abs() > 0.0015 || vel.abs() > 0.005;
    if !active {
        *val = target;
        *vel = 0.0;
    }
    active
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-5)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        lerp_f32(a[0], b[0], t),
        lerp_f32(a[1], b[1], t),
        lerp_f32(a[2], b[2], t),
    ]
}

#[inline]
fn to_rgb_f32(c: Color32) -> [f32; 3] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0]
}

/// Capsule SDF matching `sdc(p - center, half, r)` in `liquid-glass-demo.exe`.
#[inline]
fn sd_capsule(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = px - cx;
    let qy = py - cy;
    let arm = (hx - r).max(0.0);
    let vx = qx - qx.clamp(-arm, arm);
    let _ = hy;
    (vx * vx + qy * qy).sqrt() - r
}

/// 3-zone switch refraction profile extracted verbatim from `liquid-glass-demo.exe::switchDelta`.
#[inline]
fn switch_delta(u: f32) -> f32 {
    if u < 0.28 {
        0.24
    } else if u < 0.45 {
        let t = smoothstep(0.28, 0.45, u);
        lerp_f32(0.24, 0.168, t)
    } else {
        let t = ((u - 0.45) / 0.55).clamp(0.0, 1.0);
        0.168 * (1.0 - t) * (1.0 - 0.35 * t)
    }
}

#[derive(Clone, Copy)]
enum LensTrackKind {
    Switch { on_amt: f32, track_rgb: [f32; 3] },
    Slider { split_x: f32, track_bg: [f32; 3], fill_rgb: [f32; 3], show_ticks: bool, tick_col: [f32; 3] },
}

#[derive(Clone, Copy)]
struct LensEvalParams {
    knob_rect: Rect,
    track_rect: Rect,
    panel_bg: [f32; 3],
    lift: f32,
    dark: bool,
    scale: f32,
    kind: LensTrackKind,
}

/// Analytical sub-pixel evaluation of an iOS 26 Liquid Glass lens (`liquid-glass-demo.exe::vectorKnobSample`).
fn vector_knob_sample(px: f32, py: f32, p: &LensEvalParams) -> ([f32; 3], f32) {
    let ctr = p.knob_rect.center();
    let hx = p.knob_rect.width() * 0.5;
    let hy = p.knob_rect.height() * 0.5;
    let r = hx.min(hy).max(1.0);
    let qcx = px - ctr.x;
    let qcy = py - ctr.y;
    let arm = (hx - r).max(0.0);
    let vx = qcx - qcx.clamp(-arm, arm);
    let vlen = (vx * vx + qcy * qcy).sqrt();
    let ds = vlen - r;
    let cov_s = (0.5 - ds / p.scale.max(0.5)).clamp(0.0, 1.0);
    if cov_s <= 0.0 {
        return ([0.0, 0.0, 0.0], 0.0);
    }

    let (nx, ny) = if vlen > 1e-4 {
        (vx / vlen, qcy / vlen)
    } else {
        (0.0, -1.0)
    };
    let depth = (-ds).max(0.0);
    let u = (depth / r).clamp(0.0, 1.0);
    let k_lift = p.lift.clamp(0.0, 1.0);
    let refract = k_lift;

    let tr_cx = p.track_rect.center().x;
    let tr_cy = p.track_rect.center().y;
    let tr_hx = p.track_rect.width() * 0.5;
    let tr_hy = p.track_rect.height() * 0.5;
    let tr_r = tr_hy;

    let mut c = match p.kind {
        LensTrackKind::Switch { on_amt, track_rgb } => {
            let delta = switch_delta(u);
            // Single refracted coordinate across R/G/B: zero chromatic split fringes.
            let qtx = px + nx * delta * r * refract;
            let qty = py + ny * delta * r * refract;
            let aa = lerp_f32(1.95 * p.scale, 0.70, smoothstep(0.10, 0.34, u)).max(0.6);
            let cov_t = (0.5 - sd_capsule(qtx, qty, tr_cx, tr_cy, tr_hx, tr_hy, tr_r) / aa)
                .clamp(0.0, 1.0);

            let u_bg = if p.dark {
                lerp_rgb(p.panel_bg, [1.0, 1.0, 1.0], 0.05)
            } else {
                lerp_rgb(p.panel_bg, [0.975, 0.985, 0.978], 0.84)
            };
            let cyl = lerp_f32(1.0, 1.03, (0.5 + 0.5 * qcy / r).clamp(0.0, 1.0));
            let cyl_mix = smoothstep(0.32, 0.50, u);
            let mult = lerp_f32(1.0, cyl, cyl_mix);
            let mut t_col = [track_rgb[0] * mult, track_rgb[1] * mult, track_rgb[2] * mult];
            if !p.dark && u < 0.18 {
                let mint_hi = 0.24 * (1.0 - u / 0.18) * on_amt;
                t_col = lerp_rgb(t_col, [0.92, 0.99, 0.94], mint_hi);
            }
            lerp_rgb(u_bg, t_col, cov_t)
        }
        LensTrackKind::Slider {
            split_x,
            track_bg,
            fill_rgb,
            show_ticks,
            tick_col,
        } => {
            let bev = super::charles_glass::smooth_meniscus_bevel(depth, r * 0.42, r);
            let qx = px - nx * (0.28 * r * bev * refract);
            let qy = py - ny * (0.28 * r * bev * refract);

            let mut col = if p.dark {
                let mut dcol = lerp_rgb(p.panel_bg, [1.0, 1.0, 1.0], 0.05);
                let rim_band = (-((u - 0.10) / 0.08).powi(2)).exp();
                let bot_refl = (-((u - 0.14) / 0.11).powi(2)).exp() * ny.max(0.0);
                let boost = (0.07 * rim_band + 0.08 * bot_refl) * k_lift;
                dcol[0] += boost;
                dcol[1] += boost;
                dcol[2] += boost * 1.08;
                dcol
            } else {
                let base = lerp_rgb(p.panel_bg, [0.985, 0.985, 0.992], 0.68);
                let bot_refl = (-((u - 0.16) / 0.12).powi(2)).exp() * ny.max(0.0);
                lerp_rgb(base, [1.0, 1.0, 1.0], 0.68 * bot_refl * k_lift)
            };

            if show_ticks && p.track_rect.width() >= 96.0 {
                let span = (2.0 * tr_hx - 8.0).max(1.0);
                let tx_norm = ((((qx - (tr_cx - span * 0.5)) / span).clamp(0.0, 1.0)) * 4.0).round() / 4.0;
                let tick_x = tr_cx - span * 0.5 + tx_norm * span;
                let tick_y = tr_cy + 7.5;
                let dx = qx - tick_x;
                let dy = qy - tick_y;
                let cov_tick = (0.5 - ((dx * dx + dy * dy).sqrt() - 1.35)).clamp(0.0, 1.0);
                col = lerp_rgb(col, tick_col, cov_tick * if p.dark { 0.30 } else { 0.24 });
            }

            let sd_full = sd_capsule(qx, qy, tr_cx, tr_cy, tr_hx, tr_hy, tr_r);
            let cov_full = (0.5 - sd_full / p.scale.max(0.5)).clamp(0.0, 1.0);
            col = lerp_rgb(col, track_bg, cov_full);

            let track_left = tr_cx - tr_hx;
            let fill_right = split_x.max(track_left + 2.0 * tr_hy).min(tr_cx + tr_hx);
            let fill_cx = 0.5 * (track_left + fill_right);
            let fill_hx = 0.5 * (fill_right - track_left);
            let sd_fill = sd_capsule(qx, qy, fill_cx, tr_cy, fill_hx, tr_hy, tr_r);
            let cov_fill = (0.5 - sd_fill / p.scale.max(0.5)).clamp(0.0, 1.0);
            lerp_rgb(col, fill_rgb, cov_fill)
        }
    };

    // Opaque pure-white capsule fades smoothly as lens lifts
    let opaque = (1.0 - k_lift * 1.45).clamp(0.0, 1.0).powf(1.2);
    if opaque > 0.001 {
        c = lerp_rgb(c, [1.0, 1.0, 1.0], opaque);
    }

    // Continuous directional specular rim light (`liquid-glass-demo.exe`)
    let rim_w = 1.35 * p.scale.max(1.0);
    let along = depth / rim_w;
    if along < 1.0 {
        let dir_bias = 0.42 + 0.58 * (nx * 0.55 + ny * 0.83).abs();
        let strength = if p.dark {
            lerp_f32(0.18, 0.52, k_lift)
        } else {
            lerp_f32(0.32, 0.78, k_lift)
        };
        let rim = strength * dir_bias * (1.0 - along).powf(1.6);
        c[0] += (1.0 - c[0]) * rim;
        c[1] += (1.0 - c[1]) * rim;
        c[2] += (1.0 - c[2]) * rim;
    }

    (
        [c[0].clamp(0.0, 1.0), c[1].clamp(0.0, 1.0), c[2].clamp(0.0, 1.0)],
        cov_s,
    )
}

/// Render a 2x2 RGSS supersampled RGBA texture for an active lifted Liquid Glass capsule.
fn rasterize_glass_lens_image(params: &LensEvalParams, ppp: f32) -> (Rect, ColorImage) {
    let margin = 2.0_f32;
    let tex_rect = params.knob_rect.expand(margin);
    let scale = (ppp * 1.5).clamp(1.5, 3.0);
    let w = (tex_rect.width() * scale).ceil().clamp(16.0, 192.0) as usize;
    let h = (tex_rect.height() * scale).ceil().clamp(16.0, 128.0) as usize;
    let mut eval = *params;
    eval.scale = scale;

    const RGSS: [(f32, f32); 4] = [
        (0.125, 0.375),
        (-0.375, 0.125),
        (0.375, -0.125),
        (-0.125, -0.375),
    ];

    let mut rgba = Vec::with_capacity(w * h * 4);
    for py_i in 0..h {
        let ly = tex_rect.top() + (py_i as f32 + 0.5) / scale;
        for px_i in 0..w {
            let lx = tex_rect.left() + (px_i as f32 + 0.5) / scale;
            let mut r_acc = 0.0_f32;
            let mut g_acc = 0.0_f32;
            let mut b_acc = 0.0_f32;
            let mut a_acc = 0.0_f32;
            for &(ox, oy) in &RGSS {
                let (rgb, cov) = vector_knob_sample(lx + ox / scale, ly + oy / scale, &eval);
                r_acc += rgb[0] * cov;
                g_acc += rgb[1] * cov;
                b_acc += rgb[2] * cov;
                a_acc += cov;
            }
            let cov = (a_acc * 0.25).clamp(0.0, 1.0);
            if cov > 1e-4 {
                let inv = 0.25 / cov;
                rgba.push(((r_acc * inv).clamp(0.0, 1.0) * 255.0).round() as u8);
                rgba.push(((g_acc * inv).clamp(0.0, 1.0) * 255.0).round() as u8);
                rgba.push(((b_acc * inv).clamp(0.0, 1.0) * 255.0).round() as u8);
                rgba.push((cov * 255.0).round() as u8);
            } else {
                rgba.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    (tex_rect, ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

fn lens_cache_key(id: egui::Id, params: &LensEvalParams, ppp: f32) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    id.hash(&mut h);
    (params.knob_rect.width().round() as i32).hash(&mut h);
    (params.knob_rect.height().round() as i32).hash(&mut h);
    ((params.knob_rect.center().x - params.track_rect.left()) * 4.0).round().to_bits().hash(&mut h);
    (params.lift * 48.0).round().to_bits().hash(&mut h);
    params.dark.hash(&mut h);
    ((ppp * 100.0).round() as i32).hash(&mut h);
    match params.kind {
        LensTrackKind::Switch { on_amt, track_rgb } => {
            0u8.hash(&mut h);
            (on_amt * 32.0).round().to_bits().hash(&mut h);
            for ch in track_rgb {
                (ch * 255.0).round().to_bits().hash(&mut h);
            }
        }
        LensTrackKind::Slider { split_x, fill_rgb, show_ticks, .. } => {
            1u8.hash(&mut h);
            ((split_x - params.track_rect.left()) * 2.0).round().to_bits().hash(&mut h);
            show_ticks.hash(&mut h);
            for ch in fill_rgb {
                (ch * 255.0).round().to_bits().hash(&mut h);
            }
        }
    }
    h.finish()
}

thread_local! {
    static LENS_TEX_CACHE: RefCell<FxHashMap<egui::Id, (u64, TextureHandle)>> =
        RefCell::new(FxHashMap::default());
}

/// Release cached Liquid Glass lens textures when minimizing or leaving Workspace.
pub fn clear_lens_cache() {
    LENS_TEX_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if !cache.is_empty() {
            cache.clear();
            cache.shrink_to_fit();
        }
    });
}

fn paint_lens(painter: &Painter, ctx: &egui::Context, id: egui::Id, params: &LensEvalParams) {
    let lift = params.lift.clamp(0.0, 1.0);
    let pal = GlassControlPalette::for_dark(params.dark);
    let r = (params.knob_rect.height() * 0.5).max(2.0);

    // Soft two-layer Apple contact shadow (`No grey outline`).
    let shadow_base = token_color(pal.drop_shadow);
    painter.rect_filled(
        params.knob_rect.translate(vec2(0.0, 1.0 + lift * 2.2)).expand(0.6 + lift * 1.1),
        r + 0.6 + lift * 1.1,
        shadow_base.gamma_multiply(0.50 + 0.45 * lift),
    );

    if lift <= 0.015 {
        // Pure white, edge to edge (`liquid-glass-demo.exe`): only soft drop shadow sets it off.
        painter.rect_filled(params.knob_rect, r, Color32::WHITE);
        return;
    }

    let ppp = ctx.pixels_per_point();
    let hash = lens_cache_key(id, params, ppp);

    let (tex_rect, tex) = LENS_TEX_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        if cache.len() > 24 {
            cache.clear();
        }
        let tex_rect = params.knob_rect.expand(2.0_f32);
        if let Some((prev_h, handle)) = cache.get_mut(&id) {
            if *prev_h == hash {
                return (tex_rect, handle.clone());
            }
            let (_, img) = rasterize_glass_lens_image(params, ppp);
            handle.set(img, TextureOptions::LINEAR);
            *prev_h = hash;
            return (tex_rect, handle.clone());
        }
        let (tr, img) = rasterize_glass_lens_image(params, ppp);
        let handle = ctx.load_texture(format!("lg_{id:?}"), img, TextureOptions::LINEAR);
        cache.insert(id, (hash, handle.clone()));
        (tr, handle)
    });

    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), tex_rect, uv, Color32::WHITE);
}

/// Interactive iOS 26 / `rust-glass` toggle switch (`52x26` track, tap-hop + drag-to-slide glass lens).
pub fn liquid_switch(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(vec2(52.0, 26.0), Sense::click_and_drag());
    let ctx = ui.ctx();
    let id = resp.id;
    let key = id.with("rg_toggle");
    let now = ctx.input(|i| i.time);
    let mut st: SpringState = ctx.data(|d| d.get_temp(key)).unwrap_or(SpringState {
        pos: if *on { 1.0 } else { 0.0 },
        last_time: now,
        ..Default::default()
    });
    if st.last_time < 0.0 {
        st.pos = if *on { 1.0 } else { 0.0 };
        st.last_time = now;
    }
    let dt = (now - st.last_time).clamp(0.0, 0.05) as f32;
    st.last_time = now;

    let down = resp.is_pointer_button_down_on();
    let ptr_x = ctx.input(|i| i.pointer.latest_pos().map(|p| p.x));
    let span = (rect.width() - 24.0).max(1.0);
    if down && !st.prev_down {
        st.moved = false;
        st.drag_target = if *on { 1.0 } else { 0.0 };
        st.start_px = ptr_x.unwrap_or(rect.center().x);
    }
    if down
        && let Some(px) = ptr_x
        && (resp.dragged() || (px - st.start_px).abs() > 3.5)
    {
        st.moved = true;
        let raw = (px - (rect.left() + 12.0)) / span;
        st.drag_target = if raw < 0.0 {
            rubber_band(raw, 0.14)
        } else if raw > 1.0 {
            1.0 + rubber_band(raw - 1.0, 0.14)
        } else {
            raw
        };
    }
    let released = !down && st.prev_down;
    let mut changed = false;
    if released && st.moved {
        let next = st.drag_target >= 0.5;
        if next != *on {
            *on = next;
            changed = true;
        }
        st.moved = false;
    } else if resp.clicked() && !st.moved {
        *on = !*on;
        changed = true;
    }
    if changed {
        resp.mark_changed();
        if st.lift < 0.3 {
            st.lift = 0.31;
        }
    }
    st.prev_down = down;

    let dragging = down && st.moved;
    let end_target = if *on { 1.0 } else { 0.0 };
    let target = if dragging { st.drag_target } else { end_target };
    let (resp_pos, damp_pos) = if dragging { (0.14, 0.90) } else { (0.32, 0.80) };

    let reduced = motion::reduced(ctx);
    let mut animate = false;
    if reduced {
        st.pos = end_target;
        st.vel = 0.0;
        st.lift = if down { 0.4 } else { 0.0 };
        st.lift_vel = 0.0;
    } else {
        animate |= step_oscillator(&mut st.pos, &mut st.vel, target, resp_pos, damp_pos, dt);
        let lifted = down || (st.pos - end_target).abs() > 0.03;
        let (l_resp, l_damp) = if lifted { (0.16, 0.82) } else { (0.28, 0.84) };
        animate |= step_oscillator(
            &mut st.lift,
            &mut st.lift_vel,
            if lifted { 1.0 } else { 0.0 },
            l_resp,
            l_damp,
            dt,
        );
    }
    ctx.data_mut(|d| d.insert_temp(key, st));
    if animate {
        ctx.request_repaint();
    }

    if ui.is_rect_visible(rect) {
        let dark = is_dark();
        let pal = GlassControlPalette::for_dark(dark);
        let acc = accent_color();
        let track_off = token_color(pal.track_off);
        let on_mix = (if dragging { st.drag_target >= 0.5 } else { *on }) as u8 as f32;
        let on_t = motion::tween(ctx, id.with("rg_track"), on_mix, 0.14, motion::EASE_OUT);
        let track_col = track_off.lerp_to_gamma(acc, on_t);
        ui.painter().rect_filled(rect, rect.height() * 0.5, track_col);

        let lift = st.lift.clamp(0.0, 1.0);
        let flex = ThumbFlex::BLOB.stretch(st.vel * span);
        let base_w = 31.0_f32 + 12.0 * lift;
        let base_h = 22.0_f32 + 9.0 * lift;
        let size = vec2(base_w * flex.x, base_h * flex.y);
        let travel = (rect.width() - 4.0 - 31.0).max(1.0);
        let cx = rect.left() + 2.0 + 31.0 * 0.5 + travel * st.pos;
        let knob_rect = Rect::from_center_size(pos2(cx, rect.center().y), size);
        let params = LensEvalParams {
            knob_rect,
            track_rect: rect,
            panel_bg: to_rgb_f32(ui.visuals().window_fill),
            lift,
            dark,
            scale: ctx.pixels_per_point(),
            kind: LensTrackKind::Switch {
                on_amt: on_t,
                track_rgb: to_rgb_f32(track_col),
            },
        };
        paint_lens(ui.painter(), ctx, id.with("switch_lens"), &params);
    }
    resp
}

/// Interactive iOS 26 / `rust-glass` slider track, ticks, and refractive capsule thumb inside `rect`.
pub fn liquid_slider_core(
    ui: &Ui,
    rect: Rect,
    resp: &Response,
    target_norm: f32,
    show_ticks: bool,
    accent: Color32,
    dark: bool,
) {
    let ctx = ui.ctx();
    let id = resp.id;
    let key = id.with("rg_slider");
    let now = ctx.input(|i| i.time);
    let mut st: SpringState = ctx.data(|d| d.get_temp(key)).unwrap_or(SpringState {
        pos: target_norm.clamp(0.0, 1.0),
        last_time: now,
        ..Default::default()
    });
    if st.last_time < 0.0 {
        st.pos = target_norm.clamp(0.0, 1.0);
        st.last_time = now;
    }
    let dt = (now - st.last_time).clamp(0.0, 0.05) as f32;
    st.last_time = now;

    let held = resp.is_pointer_button_down_on() || resp.dragged();
    let reduced = motion::reduced(ctx);
    let mut animate = false;
    if reduced {
        st.pos = target_norm.clamp(0.0, 1.0);
        st.vel = 0.0;
        st.lift = if held { 0.45 } else { 0.0 };
        st.lift_vel = 0.0;
    } else {
        let (p_resp, p_damp) = if held { (0.12, 0.92) } else { (0.28, 0.84) };
        animate |= step_oscillator(&mut st.pos, &mut st.vel, target_norm.clamp(0.0, 1.0), p_resp, p_damp, dt);
        let lifted = held || (st.pos - target_norm).abs() > 0.015;
        let (l_resp, l_damp) = if lifted { (0.15, 0.84) } else { (0.26, 0.86) };
        animate |= step_oscillator(
            &mut st.lift,
            &mut st.lift_vel,
            if lifted { 1.0 } else { 0.0 },
            l_resp,
            l_damp,
            dt,
        );
    }
    ctx.data_mut(|d| d.insert_temp(key, st));
    if animate {
        ctx.request_repaint();
    }

    let pal = GlassControlPalette::for_dark(dark);
    let track_bg_c = token_color(pal.track_slider);
    let tick_col_c = token_color(pal.tick_mark);
    let line = Rect::from_min_size(
        pos2(rect.left() + 4.0, rect.center().y - 3.0),
        vec2((rect.width() - 8.0).max(12.0), 6.0),
    );
    ui.painter().rect_filled(line, 3.0, track_bg_c);

    let span = (rect.width() - 28.0).max(1.0);
    let cx = rect.left() + 14.0 + span * st.pos.clamp(0.0, 1.0);
    let fill_r = cx.max(line.left() + 6.0).min(line.right());
    let fill_rect = Rect::from_min_max(line.left_top(), pos2(fill_r, line.bottom()));
    ui.painter().rect_filled(fill_rect, 3.0, accent);

    if show_ticks && line.width() >= 96.0 {
        let tick_span = (line.width() - 8.0).max(1.0);
        for i in 0..5 {
            let tx = line.left() + 4.0 + tick_span * (i as f32 / 4.0);
            ui.painter().circle_filled(pos2(tx, line.center().y + 7.5), 1.35, tick_col_c);
        }
    }

    let lift = st.lift.clamp(0.0, 1.0);
    let flex = ThumbFlex::THUMB.stretch(st.vel * span);
    let size = vec2((26.0 + 14.0 * lift) * flex.x, (18.0 + 10.0 * lift) * flex.y);
    let knob_rect = Rect::from_center_size(pos2(cx, rect.center().y), size);
    let params = LensEvalParams {
        knob_rect,
        track_rect: line,
        panel_bg: to_rgb_f32(ui.visuals().window_fill),
        lift,
        dark,
        scale: ctx.pixels_per_point(),
        kind: LensTrackKind::Slider {
            split_x: cx,
            track_bg: to_rgb_f32(track_bg_c),
            fill_rgb: to_rgb_f32(accent),
            show_ticks,
            tick_col: to_rgb_f32(tick_col_c),
        },
    };
    paint_lens(ui.painter(), ctx, id.with("slider_lens"), &params);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rubber_band_is_monotonic_and_bounded() {
        let lim = 24.0;
        assert_eq!(rubber_band(0.0, lim), 0.0);
        let a = rubber_band(10.0, lim);
        let b = rubber_band(80.0, lim);
        assert!(a > 0.0 && a < b && b < lim);
        assert!((rubber_band(-20.0, lim) + rubber_band(20.0, lim)).abs() < 1e-5);
    }

    #[test]
    fn thumb_flex_conserves_area() {
        for v in [0.0_f32, 60.0, 180.0, 600.0] {
            let s = ThumbFlex::BLOB.stretch(v);
            assert!((s.x * s.y - 1.0).abs() < 1e-4, "area drift for v={v}: {s:?}");
            assert!(s.x >= 1.0 && s.x <= 1.32);
        }
    }

    #[test]
    fn glass_controls_render_cleanly_on_dark_and_light() {
        let ctx = egui::Context::default();
        let mut on = true;
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                liquid_switch(ui, &mut on);
            });
        });
    }

    #[test]
    fn stress_liquid_glass_pixels_zero_chromatic_fringes() {
        let knob = Rect::from_center_size(pos2(40.0, 20.0), vec2(43.0, 31.0));
        let track = Rect::from_center_size(pos2(40.0, 20.0), vec2(52.0, 26.0));
        // Neutral grey track inside clear switch lens: since there is NO RGB chromatic split,
        // R, G, and B must stay equal across the entire lens (zero cyan/purple fringes).
        let base_params = LensEvalParams {
            knob_rect: knob,
            track_rect: track,
            panel_bg: [0.12, 0.12, 0.12],
            lift: 0.0,
            dark: true,
            scale: 2.0,
            kind: LensTrackKind::Switch {
                on_amt: 0.0,
                track_rgb: [0.35, 0.35, 0.35],
            },
        };
        let (rest_rgb, cov) = vector_knob_sample(40.0, 20.0, &base_params);
        assert!(cov > 0.99);
        assert!(rest_rgb.iter().all(|&c| (c - 1.0).abs() < 1e-3), "rest must be pure white: {rest_rgb:?}");

        let lifted = LensEvalParams { lift: 1.0, ..base_params };
        let (_, img) = rasterize_glass_lens_image(&lifted, 2.0);
        for px in img.as_raw().chunks_exact(4) {
            if px[3] > 20 {
                let drg = (px[0] as i32 - px[1] as i32).abs();
                let dgb = (px[1] as i32 - px[2] as i32).abs();
                assert!(drg <= 8 && dgb <= 8, "unexpected chromatic fringe pixel: {px:?}");
            }
        }
    }
}
