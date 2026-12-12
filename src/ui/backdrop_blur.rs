//! Real backdrop blur behind centered modals (Settings, Delete confirmations, Quick Look, etc.).
//!
//! Pipeline:
//! 1. On the first frame a modal opens (or if the viewport resizes / theme flips while open),
//!    requests a single framebuffer capture via `egui::ViewportCommand::Screenshot`.
//! 2. When `egui::Event::Screenshot` arrives on the next frame, downsamples 4x (anti-aliased box
//!    filter) and runs a 3-pass separable O(1) sliding-window box blur (converging to a true
//!    Gaussian blur with sigma ~ 24 px in full-res space) plus subtle Apple vibrancy saturation
//!    lift (~1 ms once per modal open, 0% idle CPU thereafter).
//! 3. Uploads the blurred image to a GPU `egui::TextureHandle` with `TextureOptions::LINEAR`
//!    for hardware bilinear upscaling across the viewport underneath the modal.
//! 4. Automatically releases the cached texture the moment all modals close.

use std::cell::RefCell;

use egui::{Color32, ColorImage, Context, Pos2, Rect, TextureHandle, TextureOptions, pos2};

struct BackdropBlurState {
    texture: Option<TextureHandle>,
    pending_capture: bool,
    wait_frames: u8,
    modal_seen_this_frame: bool,
    captured_size: [u32; 2],
    captured_ppp_bits: u32,
    captured_dark: bool,
}

impl Default for BackdropBlurState {
    fn default() -> Self {
        Self {
            texture: None,
            pending_capture: false,
            wait_frames: 0,
            modal_seen_this_frame: false,
            captured_size: [0, 0],
            captured_ppp_bits: 0,
            captured_dark: false,
        }
    }
}

thread_local! {
    static STATE: RefCell<BackdropBlurState> = RefCell::new(BackdropBlurState::default());
}

/// Call once near the top of `NoteSysApp::update` to ingest any pending framebuffer screenshot
/// and convert it into a hardware-filtered Gaussian-blurred GPU texture.
pub fn begin_frame(ctx: &Context) {
    let want_shot = STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.modal_seen_this_frame = false;
        st.pending_capture
    });
    if !want_shot {
        return;
    }

    let shot = ctx.input(|i| {
        i.events.iter().rev().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });

    if let Some(img) = shot {
        let blurred = blur_and_vibrance(&img, 4, 6);
        let tex = ctx.load_texture("notesys_modal_backdrop_blur", blurred, TextureOptions::LINEAR);
        let sz = ctx.screen_rect().size();
        let ppp_bits = ctx.pixels_per_point().to_bits();
        let dark = super::theme::is_dark();
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            st.texture = Some(tex);
            st.pending_capture = false;
            st.wait_frames = 0;
            st.captured_size = [sz.x.round().max(1.0) as u32, sz.y.round().max(1.0) as u32];
            st.captured_ppp_bits = ppp_bits;
            st.captured_dark = dark;
        });
        ctx.request_repaint();
    } else {
        STATE.with(|s| {
            let mut st = s.borrow_mut();
            st.wait_frames = st.wait_frames.saturating_add(1);
            if st.wait_frames > 8 {
                st.pending_capture = false;
                st.wait_frames = 0;
            }
        });
    }
}

/// Immediately release the cached modal backdrop blur texture (e.g. from Settings -> Clear Cache).
pub fn clear() {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.texture = None;
        st.pending_capture = false;
        st.wait_frames = 0;
        st.captured_size = [0, 0];
    });
}

/// Call once near the end of `NoteSysApp::update` to release the cached blur texture once
/// no centered modal is open.
pub fn end_frame(_ctx: &Context) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        if !st.modal_seen_this_frame {
            st.texture = None;
            st.pending_capture = false;
            st.captured_size = [0, 0];
        }
    });
}

/// Paint the real Gaussian-blurred live backdrop underneath a centered modal on `painter`.
/// Returns `true` when the live blurred texture was painted, or `false` during the single
/// 16 ms capture frame while the framebuffer screenshot is in flight.
pub fn paint(ctx: &Context, painter: &egui::Painter, screen: Rect, alpha: f32, dark: bool) -> bool {
    let cur_sz = [
        screen.width().round().max(1.0) as u32,
        screen.height().round().max(1.0) as u32,
    ];
    let cur_ppp_bits = ctx.pixels_per_point().to_bits();
    let mut need_shot = false;
    let tex_id = STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.modal_seen_this_frame = true;
        let stale = st.texture.is_none()
            || st.captured_size != cur_sz
            || st.captured_ppp_bits != cur_ppp_bits
            || st.captured_dark != dark;
        if stale && !st.pending_capture {
            st.texture = None;
            st.pending_capture = true;
            st.wait_frames = 0;
            need_shot = true;
        }
        st.texture.as_ref().map(|t| t.id())
    });

    if need_shot {
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        ctx.request_repaint();
    }

    if let Some(id) = tex_id {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        painter.image(id, screen, uv, Color32::from_white_alpha(a));
        true
    } else {
        false
    }
}

/// 4x box downsample + 3-pass separable O(1) sliding-window Gaussian blur + subtle Apple vibrancy.
fn blur_and_vibrance(src: &ColorImage, scale: usize, radius: usize) -> ColorImage {
    let sw = src.size[0];
    let sh = src.size[1];
    if sw == 0 || sh == 0 || sw.saturating_mul(sh) > src.pixels.len() {
        return ColorImage::new([1, 1], Color32::TRANSPARENT);
    }

    let step = scale.max(1);
    let dw = (sw / step).max(1);
    let dh = (sh / step).max(1);
    let len = dw * dh;
    let mut buf_a = vec![[0u32; 3]; len];
    let mut buf_b = vec![[0u32; 3]; len];

    // Step 1: Anti-aliased box downsample
    for dy in 0..dh {
        let y0 = dy * step;
        let y1 = (y0 + step).min(sh);
        for dx in 0..dw {
            let x0 = dx * step;
            let x1 = (x0 + step).min(sw);
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut cnt = 0u32;
            for sy in y0..y1 {
                let row = sy * sw;
                for sx in x0..x1 {
                    let c = src.pixels[row + sx];
                    r += c.r() as u32;
                    g += c.g() as u32;
                    b += c.b() as u32;
                    cnt += 1;
                }
            }
            let cnt = cnt.max(1);
            buf_a[dy * dw + dx] = [r / cnt, g / cnt, b / cnt];
        }
    }

    // Step 2: 3-pass separable sliding-window box blur (converges to smooth Gaussian)
    let r = radius.min(dw.min(dh).saturating_sub(1)).max(1);
    let win = (2 * r + 1) as u32;
    for _ in 0..3 {
        // Horizontal pass: buf_a -> buf_b
        for y in 0..dh {
            let row = y * dw;
            let mut sr = buf_a[row][0] * (r as u32 + 1);
            let mut sg = buf_a[row][1] * (r as u32 + 1);
            let mut sb = buf_a[row][2] * (r as u32 + 1);
            for k in 1..=r {
                let p = buf_a[row + k.min(dw - 1)];
                sr += p[0];
                sg += p[1];
                sb += p[2];
            }
            for x in 0..dw {
                buf_b[row + x] = [sr / win, sg / win, sb / win];
                let out_x = x.saturating_sub(r);
                let in_x = (x + r + 1).min(dw - 1);
                let p_out = buf_a[row + out_x];
                let p_in = buf_a[row + in_x];
                sr = sr + p_in[0] - p_out[0];
                sg = sg + p_in[1] - p_out[1];
                sb = sb + p_in[2] - p_out[2];
            }
        }
        // Vertical pass: buf_b -> buf_a
        for x in 0..dw {
            let mut sr = buf_b[x][0] * (r as u32 + 1);
            let mut sg = buf_b[x][1] * (r as u32 + 1);
            let mut sb = buf_b[x][2] * (r as u32 + 1);
            for k in 1..=r {
                let p = buf_b[k.min(dh - 1) * dw + x];
                sr += p[0];
                sg += p[1];
                sb += p[2];
            }
            for y in 0..dh {
                buf_a[y * dw + x] = [sr / win, sg / win, sb / win];
                let out_y = y.saturating_sub(r);
                let in_y = (y + r + 1).min(dh - 1);
                let p_out = buf_b[out_y * dw + x];
                let p_in = buf_b[in_y * dw + x];
                sr = sr + p_in[0] - p_out[0];
                sg = sg + p_in[1] - p_out[1];
                sb = sb + p_in[2] - p_out[2];
            }
        }
    }

    // Step 3: Subtle Apple vibrancy saturation lift (1.16x) so frosted colors stay rich
    let mut pixels = Vec::with_capacity(len);
    for [r_u, g_u, b_u] in buf_a {
        let rf = r_u as f32;
        let gf = g_u as f32;
        let bf = b_u as f32;
        let luma = 0.2126 * rf + 0.7152 * gf + 0.0722 * bf;
        let sat = 1.16_f32;
        let ro = (luma + (rf - luma) * sat).round().clamp(0.0, 255.0) as u8;
        let go = (luma + (gf - luma) * sat).round().clamp(0.0, 255.0) as u8;
        let bo = (luma + (bf - luma) * sat).round().clamp(0.0, 255.0) as u8;
        pixels.push(egui::Rgba::from_srgba_unmultiplied(ro, go, bo, 255).into());
    }

    ColorImage {
        size: [dw, dh],
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_and_vibrance_produces_smooth_downsampled_image() {
        let mut pixels = vec![Color32::BLACK; 64 * 64];
        for y in 16..48 {
            for x in 16..48 {
                pixels[y * 64 + x] = Color32::WHITE;
            }
        }
        let src = ColorImage { size: [64, 64], pixels };
        let out = blur_and_vibrance(&src, 4, 3);
        assert_eq!(out.size, [16, 16]);
        let center = out.pixels[8 * 16 + 8];
        let edge = out.pixels[0];
        assert!(center.r() > edge.r(), "center should remain brighter than outer border");
        assert!(edge.r() > 0, "blur should diffuse light softly toward outer edge");
    }
}
