//! On-demand PDF backgrounds, rendered on a background thread (`asyncload`). A small cache of screen
//! textures per open tab, bounded by adaptive memory budgets (`crate::perf::HardwareBudget`). While
//! a page is still rendering, a texture of the same page at another resolution stands in, so
//! scrolling never shows a blank page where one was drawn.
use crate::engine::asyncload::{Done, Job, Loader};
use crate::model::{archive::NotebookAssets, document::Page, settings::PageColorMode};
use egui::{Context, TextureHandle, TextureOptions};
use std::collections::VecDeque;
use rustc_hash::FxHashMap as HashMap;
use std::time::Instant;
use uuid::Uuid;

type Key = (String, usize, u16, PageColorMode);
/// A cached texture: its key, handle, size in bytes, and the egui pass it was last drawn in.
type Entry = (Key, TextureHandle, usize, u64);

/// A texture drawn in this pass or the one before is on screen and is never evicted, whatever the
/// byte budget says: evicting it would only make it render again next frame (an endless
/// render/evict loop that pinned two cores and made pages blink on high-DPI screens).
#[inline]
pub(crate) fn is_pinned(last_pass: u64, now: u64) -> bool {
    last_pass.saturating_add(1) >= now
}

const THUMB_BUCKET_MAX: u16 = 256;
const THUMB_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_GPU_TEXTURE_SIDE: usize = 4096;

/// Guard every PDF page or embedded image before creating a GPU texture.
pub fn validate_and_clamp_rgba(
    mut width: u32,
    mut height: u32,
    max_tex_dim: u32,
) -> Option<(u32, u32)> {
    if width == 0 || height == 0 || max_tex_dim == 0 {
        return None;
    }
    let max_dim = max_tex_dim.min(MAX_GPU_TEXTURE_SIDE as u32);
    let longest = width.max(height);
    if longest > max_dim {
        let scale = max_dim as f32 / longest as f32;
        width = ((width as f32 * scale).round() as u32).max(1);
        height = ((height as f32 * scale).round() as u32).max(1);
    }
    Some((width, height))
}

/// Validate non-zero dimensions, pixel count, and clamp any `ColorImage` exceeding `max_side`.
pub fn try_prepare_gpu_image(img: egui::ColorImage, max_side: usize) -> Option<egui::ColorImage> {
    let [w, h] = img.size;
    if w == 0 || h == 0 || max_side == 0 || w.checked_mul(h) != Some(img.pixels.len()) {
        return None;
    }
    let (nw_u, nh_u) = validate_and_clamp_rgba(
        w.min(u32::MAX as usize) as u32,
        h.min(u32::MAX as usize) as u32,
        max_side.min(u32::MAX as usize) as u32,
    )?;
    let (nw, nh) = (nw_u as usize, nh_u as usize);
    if nw == w && nh == h {
        return Some(img);
    }
    let mut pixels = Vec::with_capacity(nw.saturating_mul(nh));
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            let sx = (x * w / nw).min(w - 1);
            pixels.push(img.pixels[sy * w + sx]);
        }
    }
    Some(egui::ColorImage { size: [nw, nh], pixels })
}

/// Construct a validated, clamped `ColorImage` from raw unmultiplied RGBA bytes.
pub fn safe_color_image_rgba(size: [usize; 2], rgba: &[u8]) -> Option<egui::ColorImage> {
    let [w, h] = size;
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|px| px.checked_mul(4)) != Some(rgba.len()) {
        return None;
    }
    let img = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
    try_prepare_gpu_image(img, MAX_GPU_TEXTURE_SIDE)
}

/// Upload an image to the GPU only after validating non-zero dimensions, stride, and max side.
pub fn safe_load_texture(
    ctx: &Context,
    name: impl Into<String>,
    img: egui::ColorImage,
    options: TextureOptions,
) -> Option<TextureHandle> {
    let checked = try_prepare_gpu_image(img, MAX_GPU_TEXTURE_SIDE)?;
    Some(ctx.load_texture(name, checked, options))
}

/// Downsample any `ColorImage` exceeding `max_side` on either axis before GPU texture upload.
pub fn clamp_color_image(img: egui::ColorImage, max_side: usize) -> egui::ColorImage {
    let [w, h] = img.size;
    if w <= max_side && h <= max_side || w == 0 || h == 0 || max_side == 0 {
        return img;
    }
    let scale = (max_side as f32 / w as f32).min(max_side as f32 / h as f32);
    let nw = ((w as f32 * scale).round() as usize).clamp(1, max_side);
    let nh = ((h as f32 * scale).round() as usize).clamp(1, max_side);
    let mut pixels = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            let sx = (x * w / nw).min(w - 1);
            pixels.push(img.pixels[sy * w + sx]);
        }
    }
    egui::ColorImage { size: [nw, nh], pixels }
}

#[derive(Default)]
pub struct PdfView {
    textures: VecDeque<Entry>,
    thumb_textures: VecDeque<Entry>,
    /// Renders in flight: when they were asked for, and whether for a page on screen (the result is
    /// pinned when it arrives) or only as a prefetch.
    pending: HashMap<Key, (Instant, bool)>,
    failed_pages: HashMap<Key, (Instant, u8)>,
    /// The latest egui pass in which this view was asked for a texture.
    pass: u64,
}

static GLOBAL_PDF_TEX_BYTES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Total decoded PDF texture bytes currently resident across all open tabs.
pub fn global_pdf_texture_bytes() -> usize {
    GLOBAL_PDF_TEX_BYTES.load(std::sync::atomic::Ordering::Relaxed)
}

fn add_global_pdf_bytes(n: usize) {
    if n > 0 {
        GLOBAL_PDF_TEX_BYTES.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
    }
}

fn sub_global_pdf_bytes(n: usize) {
    if n > 0 {
        // Saturating subtract via a CAS loop: `try_update` needs Rust 1.95 (MSRV is 1.92) and
        // `fetch_update` is deprecated on newer toolchains, so neither is used here.
        use std::sync::atomic::Ordering::Relaxed;
        let mut cur = GLOBAL_PDF_TEX_BYTES.load(Relaxed);
        while let Err(actual) = GLOBAL_PDF_TEX_BYTES.compare_exchange_weak(cur, cur.saturating_sub(n), Relaxed, Relaxed) {
            cur = actual;
        }
    }
}

impl Drop for PdfView {
    fn drop(&mut self) {
        self.clear();
    }
}

fn bucket(side: f32, max_bucket: u16) -> u16 {
    let raw = if side <= 256.0 {
        256
    } else if side <= 768.0 {
        768
    } else if side <= 1536.0 {
        1536
    } else {
        2560
    };
    raw.min(max_bucket)
}

/// Texture coordinates for the corners (top-left, top-right, bottom-right, bottom-left) of a page
/// background turned clockwise by `rotation_deg`.
pub fn turned_uvs(rotation_deg: u16) -> [egui::Pos2; 4] {
    use egui::Pos2;
    let base = [Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)];
    let k = ((rotation_deg % 360) / 90) as usize;
    [0, 1, 2, 3].map(|i| base[(i + 4 - k) % 4])
}

/// Draw a page background (a PDF page or a picture) in `rect`, turned clockwise by `rotation_deg`
/// (0, 90, 180 or 270). `rect` is the turned page's shape, so for 90 and 270 the texture is drawn
/// sideways into it: only the texture coordinates change, nothing is resampled.
pub fn paint_turned(painter: &egui::Painter, tex: egui::TextureId, rect: egui::Rect, rotation_deg: u16, tint: egui::Color32) {
    use egui::epaint::{Mesh, Vertex};
    let uv = turned_uvs(rotation_deg);
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom()];
    let mut mesh = Mesh::with_texture(tex);
    for (i, pos) in corners.iter().enumerate() {
        mesh.vertices.push(Vertex { pos: *pos, uv: uv[i], color: tint });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

impl PdfView {
    /// Release all cached GPU textures for this tab immediately.
    pub fn clear(&mut self) {
        for (_, _, b, _) in self.textures.drain(..) {
            sub_global_pdf_bytes(b);
        }
        for (_, _, b, _) in self.thumb_textures.drain(..) {
            sub_global_pdf_bytes(b);
        }
        self.pending.clear();
        self.failed_pages.clear();
    }

    /// Release high-resolution canvas PDF textures while keeping sidebar thumbnails warm.
    pub fn trim_full_pages(&mut self) {
        for (_, _, b, _) in self.textures.drain(..) {
            sub_global_pdf_bytes(b);
        }
        self.pending.clear();
    }

    /// Total GPU texture bytes held by this tab's `PdfView`.
    pub fn total_bytes(&self) -> usize {
        self.textures.iter().map(|e| e.2).sum::<usize>() + self.thumb_textures.iter().map(|e| e.2).sum::<usize>()
    }

    /// Evict least-recently-used full-page textures down to `max_bytes` (never the ones on screen).
    pub fn trim_to_budget(&mut self, max_bytes: usize) {
        let now = self.pass;
        let mut total: usize = self.textures.iter().map(|e| e.2).sum();
        Self::evict_unpinned(&mut self.textures, &mut total, max_bytes, now);
    }

    /// Drop least-recently-used entries that are not on screen until `total <= max_bytes`.
    fn evict_unpinned(deque: &mut VecDeque<Entry>, total: &mut usize, max_bytes: usize, now: u64) {
        while *total > max_bytes {
            let Some(pos) = deque.iter().rposition(|e| !is_pinned(e.3, now)) else {
                break;
            };
            if let Some((_, _, b, _)) = deque.remove(pos) {
                *total = total.saturating_sub(b);
                sub_global_pdf_bytes(b);
            }
        }
    }

    #[inline]
    pub fn has_full_page_textures(&self) -> bool {
        !self.textures.is_empty()
    }

    #[inline]
    #[allow(dead_code)]
    pub fn has_any_textures(&self) -> bool {
        !self.textures.is_empty() || !self.thumb_textures.is_empty()
    }

    /// Insert a fresh texture (counted as used in pass `last_used`) and evict least-recently-used
    /// entries that are not on screen in pass `now` until the deque fits `max_bytes`. On-screen
    /// textures always stay, so the cache may exceed its budget by the visible working set instead
    /// of thrashing.
    fn insert_capped(
        deque: &mut VecDeque<Entry>,
        key: Key,
        tex: TextureHandle,
        bytes: usize,
        max_bytes: usize,
        last_used: u64,
        now: u64,
    ) {
        let mut removed = 0usize;
        deque.retain(|(k, _, b, _)| {
            if *k == key {
                removed = removed.saturating_add(*b);
                false
            } else {
                true
            }
        });
        sub_global_pdf_bytes(removed);
        deque.push_front((key, tex, bytes, last_used));
        add_global_pdf_bytes(bytes);
        let mut total: usize = deque.iter().map(|e| e.2).sum();
        Self::evict_unpinned(deque, &mut total, max_bytes, now);
    }

    /// Find a cached texture, move it to the front (most recently used) and, when `mark` is set,
    /// record that it is drawn in that pass (pinning it against eviction).
    fn promote_match(
        deque: &mut VecDeque<Entry>,
        name: &str,
        index: usize,
        pixels: Option<u16>,
        color_mode: PageColorMode,
        mark: Option<u64>,
    ) -> Option<TextureHandle> {
        let pos = deque.iter().position(|(k, _, _, _)| {
            k.1 == index
                && k.3 == color_mode
                && pixels.is_none_or(|p| k.2 == p)
                && k.0 == name
        })?;
        let mut entry = deque.remove(pos)?;
        if let Some(now) = mark {
            entry.3 = entry.3.max(now);
        }
        let tex = entry.1.clone();
        deque.push_front(entry);
        Some(tex)
    }

    /// Whether a prefetched page rendered at `pixels` (longest side; `aspect` = short / long side)
    /// fits in `cap` beside the textures drawn or prefetched in the last few passes.
    fn prefetch_fits(&self, pixels: u16, aspect: f32, cap: usize, now: u64) -> bool {
        let recent: usize = self.textures.iter().filter(|e| e.3.saturating_add(3) >= now).map(|e| e.2).sum();
        let px = f32::from(pixels);
        let estimate = (px * px * aspect.clamp(0.1, 1.0) * 4.0) as usize;
        recent.saturating_add(estimate) <= cap
    }

    /// The texture to draw for `page` now, asking for a better one in the background if needed.
    pub fn texture(&mut self, ctx: &Context, doc: Uuid, page: &Page, assets: &NotebookAssets, side: f32) -> Option<TextureHandle> {
        self.texture_with_color(ctx, doc, page, assets, side, PageColorMode::Normal)
    }

    pub fn texture_with_color(
        &mut self,
        ctx: &Context,
        doc: Uuid,
        page: &Page,
        assets: &NotebookAssets,
        side: f32,
        color_mode: PageColorMode,
    ) -> Option<TextureHandle> {
        self.texture_with_color_priority(ctx, doc, page, assets, side, color_mode, 0)
    }

    pub fn texture_with_color_priority(
        &mut self,
        ctx: &Context,
        doc: Uuid,
        page: &Page,
        assets: &NotebookAssets,
        side: f32,
        color_mode: PageColorMode,
        priority: u8,
    ) -> Option<TextureHandle> {
        let index = page.pdf_page_index?;
        let name = page.pdf_asset.as_deref().unwrap_or("source.pdf");
        let budget = crate::perf::HardwareBudget::current();
        let pixels = bucket(side, budget.pdf_max_bucket_px);
        let is_thumb = pixels <= THUMB_BUCKET_MAX;
        let now = ctx.cumulative_pass_nr();
        self.pass = self.pass.max(now);
        // Priority 0 means "drawn this frame" and pins the texture. A prefetch (priority > 0) only
        // keeps it recent: unpinned, but evicted after textures nobody asked for lately.
        let on_screen = priority == 0;
        let soft = now.saturating_sub(2);
        let mark = Some(if on_screen { now } else { soft });

        // Collect at most `pdf_uploads_per_frame` finished pages for this doc so GPU texture uploads never spike frame time.
        let (finished, has_more) = Loader::global().take_limited(
            |d| matches!(d, Done::PdfPage { doc: d2, .. } if *d2 == doc),
            budget.pdf_uploads_per_frame.max(1),
        );
        if has_more {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        }
        let pressure = crate::perf::memory_pressure_snapshot(
            global_pdf_texture_bytes(),
            Loader::global().done_bytes(),
        );
        let effective_tab_cap = if pressure.under_pressure {
            (budget.pdf_cache_max_bytes / 2).max(2 * 1024 * 1024)
        } else {
            budget.pdf_cache_max_bytes
        };
        for d in finished {
            if let Done::PdfPage { asset, index, pixels, color_mode: cm, image, cancelled, .. } = d {
                let k: Key = (asset, index, pixels, cm);
                let wanted_on_screen = self.pending.remove(&k).is_some_and(|(_, s)| s);
                let last_used = if wanted_on_screen { now } else { soft };
                if cancelled {
                    // Dropped unrendered (out of view / queue full): not a failure, ask again when needed.
                    continue;
                }
                if let Some(img) = image
                    && let Some(tex) = safe_load_texture(ctx, format!("pdf-{}-{index}-{pixels}-{cm:?}", k.0), img, TextureOptions::LINEAR)
                {
                    self.failed_pages.remove(&k);
                    let [tw, th] = tex.size();
                    let bytes = tw.saturating_mul(th).saturating_mul(4);
                    if pixels <= THUMB_BUCKET_MAX {
                        Self::insert_capped(&mut self.thumb_textures, k, tex, bytes, THUMB_CACHE_MAX_BYTES, last_used, now);
                    } else {
                        Self::insert_capped(&mut self.textures, k, tex, bytes, effective_tab_cap, last_used, now);
                    }
                } else {
                    let entry = self.failed_pages.entry(k).or_insert((Instant::now(), 0));
                    entry.0 = Instant::now();
                    entry.1 = entry.1.saturating_add(1);
                }
            }
        }

        // Exact hit lookup in the dedicated tier first (sidebar thumbnails NEVER evicted by full canvas pages).
        if is_thumb {
            if let Some(tex) = Self::promote_match(&mut self.thumb_textures, name, index, Some(pixels), color_mode, mark) {
                return Some(tex);
            }
        } else if let Some(tex) = Self::promote_match(&mut self.textures, name, index, Some(pixels), color_mode, mark) {
            return Some(tex);
        }

        // Request render if not in flight and not in failure backoff.
        let key: Key = (name.to_owned(), index, pixels, color_mode);
        let retry_allowed = match self.failed_pages.get(&key) {
            None => true,
            Some((_, attempts)) if *attempts >= 3 => false,
            Some((t, attempts)) => {
                let backoff = if *attempts == 1 { 5.0 } else { 15.0 };
                t.elapsed().as_secs_f32() > backoff
            }
        };
        // Dropped jobs are reported back (`cancelled`), so this is only a safety net: a heavy vector
        // page can take seconds to rasterize, and asking again sooner would render it twice.
        const RESUBMIT_AFTER_S: f32 = 8.0;
        if on_screen && let Some(p) = self.pending.get_mut(&key) {
            p.1 = true; // a prefetch in flight is now wanted on screen: pin it when it lands
        }
        let stale = self.pending.get(&key).is_none_or(|(t, _)| t.elapsed().as_secs_f32() > RESUBMIT_AFTER_S);
        let in_flight_same_tier = self
            .pending
            .iter()
            .filter(|(k, (t, _))| (k.2 <= THUMB_BUCKET_MAX) == is_thumb && t.elapsed().as_secs_f32() <= RESUBMIT_AFTER_S)
            .count();
        let tier_cap = if is_thumb { 2 } else { 3 };
        // A prefetch only starts when its page fits beside what is on screen and what was prefetched
        // lately. Otherwise it would be evicted soon after it lands and asked for again: an endless
        // render loop that kept a CPU core busy while NoteSys sat idle on a PDF.
        let fits = on_screen || is_thumb || {
            let (w, h) = page.effective_dimensions_mm();
            self.prefetch_fits(pixels, w.min(h) / w.max(h).max(1.0), effective_tab_cap, now)
        };
        if retry_allowed
            && stale
            && fits
            && in_flight_same_tier < tier_cap
            && let Some(bytes) = assets.files.get_arc(name)
        {
            self.pending.insert(key, (Instant::now(), on_screen));
            let eff_prio = if is_thumb { priority.max(2) } else { priority };
            Loader::global().submit_prioritized(
                Job::PdfPage {
                    doc,
                    asset: name.to_owned(),
                    bytes: bytes.clone(),
                    index,
                    pixels,
                    color_mode,
                },
                eff_prio,
            );
        }

        // Stand in with another resolution (prefer full-res cache then thumb cache so pages never blink white).
        Self::promote_match(&mut self.textures, name, index, None, color_mode, mark)
            .or_else(|| Self::promote_match(&mut self.thumb_textures, name, index, None, color_mode, mark))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_background_is_drawn_with_turned_texture_coordinates() {
        let t = |d| turned_uvs(d).map(|p| (p.x, p.y));
        assert_eq!(t(0), [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]);
        assert_eq!(t(90), [(0.0, 1.0), (0.0, 0.0), (1.0, 0.0), (1.0, 1.0)]);
        assert_eq!(t(180), [(1.0, 1.0), (0.0, 1.0), (0.0, 0.0), (1.0, 0.0)]);
        assert_eq!(t(270), [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (0.0, 0.0)]);
        assert_eq!(t(360), t(0));
    }

    #[test]
    fn bucket_respects_low_power_cap() {
        assert_eq!(bucket(2400.0, 1536), 1536);
        assert_eq!(bucket(2400.0, 2560), 2560);
        assert_eq!(bucket(600.0, 1536), 768);
        assert_eq!(bucket(180.0, 1536), 256);
    }

    #[test]
    fn stress_pdf_view_thumbnails_never_evicted_by_full_page() {
        let ctx = egui::Context::default();
        let mut pv = PdfView::default();
        let mk_tex = |name: &str, side: usize| {
            ctx.load_texture(name, egui::ColorImage::new([side, side], egui::Color32::WHITE), TextureOptions::LINEAR)
        };
        for i in 0..24 {
            let k: Key = ("source.pdf".into(), i, 256, PageColorMode::Normal);
            PdfView::insert_capped(&mut pv.thumb_textures, k, mk_tex(&format!("t{i}"), 16), 256 * 256 * 4, THUMB_CACHE_MAX_BYTES, 10, 10);
        }
        // Loading huge full-resolution pages into `textures` must leave every thumbnail intact.
        for i in 0..8 {
            let k: Key = ("source.pdf".into(), i, 1920, PageColorMode::Normal);
            PdfView::insert_capped(&mut pv.textures, k, mk_tex(&format!("f{i}"), 16), 20 * 1024 * 1024, 24 * 1024 * 1024, 10 + i as u64 * 5, 10 + i as u64 * 5);
        }
        assert_eq!(pv.thumb_textures.len(), 24);
        assert!(PdfView::promote_match(&mut pv.thumb_textures, "source.pdf", 0, Some(256), PageColorMode::Normal, None).is_some());
    }

    #[test]
    fn on_screen_textures_are_never_evicted_by_the_byte_budget() {
        // Two visible 10 MB pages plus an arriving prefetch must not push a visible page out (that
        // caused an endless render/evict loop on high-DPI screens).
        let ctx = egui::Context::default();
        let mut pv = PdfView::default();
        let tex = |n: &str| ctx.load_texture(n, egui::ColorImage::new([4, 4], egui::Color32::WHITE), TextureOptions::LINEAR);
        let key = |i: usize| -> Key { ("source.pdf".into(), i, 1536, PageColorMode::Normal) };
        let mb10 = 10 * 1024 * 1024;
        let cap = 12 * 1024 * 1024;
        PdfView::insert_capped(&mut pv.textures, key(0), tex("a"), mb10, cap, 100, 100);
        PdfView::insert_capped(&mut pv.textures, key(1), tex("b"), mb10, cap, 100, 100);
        assert_eq!(pv.textures.len(), 2, "both pages were drawn this pass");
        // Next pass: both are drawn again, then a prefetched third page arrives.
        assert!(PdfView::promote_match(&mut pv.textures, "source.pdf", 0, Some(1536), PageColorMode::Normal, Some(101)).is_some());
        assert!(PdfView::promote_match(&mut pv.textures, "source.pdf", 1, Some(1536), PageColorMode::Normal, Some(101)).is_some());
        PdfView::insert_capped(&mut pv.textures, key(2), tex("c"), mb10, cap, 101, 101);
        assert_eq!(pv.textures.len(), 3);
        // Later only page 1 stays on screen: the budget evicts the pages that left it.
        assert!(PdfView::promote_match(&mut pv.textures, "source.pdf", 1, Some(1536), PageColorMode::Normal, Some(110)).is_some());
        pv.pass = 110;
        pv.trim_to_budget(cap);
        assert_eq!(pv.textures.len(), 1);
        assert_eq!(pv.textures[0].0.1, 1);
        pv.clear();
    }

    #[test]
    fn a_prefetch_that_cannot_stay_cached_is_never_started() {
        // Before: a prefetched page landed, was evicted two frames later, and was prefetched again,
        // forever (a CPU core busy while NoteSys sat idle on a PDF on a high-DPI screen).
        let ctx = egui::Context::default();
        let mut pv = PdfView::default();
        let tex = |n: &str| ctx.load_texture(n, egui::ColorImage::new([4, 4], egui::Color32::WHITE), TextureOptions::LINEAR);
        let key = |i: usize| -> Key { ("source.pdf".into(), i, 1920, PageColorMode::Normal) };
        let cap = 20 * 1024 * 1024;
        let page_bytes = 1920 * 1484 * 4; // ~11 MB, a landscape-ish page at the 1920 bucket
        PdfView::insert_capped(&mut pv.textures, key(0), tex("visible"), page_bytes, cap, 200, 200);
        assert!(!pv.prefetch_fits(1920, 1484.0 / 1920.0, cap, 200), "no room beside the visible page");
        assert!(pv.prefetch_fits(768, 0.77, cap, 200), "a small page still fits");
        // Once the visible page is long gone, its bytes no longer block prefetching.
        assert!(pv.prefetch_fits(1920, 1484.0 / 1920.0, cap, 210));
        // A page prefetched lately counts against the room, so two prefetches cannot evict each other.
        let mut pv2 = PdfView::default();
        PdfView::insert_capped(&mut pv2.textures, key(1), tex("prefetched"), page_bytes, cap, 298, 300);
        assert!(!pv2.prefetch_fits(1920, 1484.0 / 1920.0, cap, 300));
        pv.clear();
        pv2.clear();
    }

    #[test]
    fn validate_and_clamp_rgba_guards_zero_stride_and_4k_cap() {
        assert_eq!(validate_and_clamp_rgba(0, 100, 8192), None);
        assert_eq!(validate_and_clamp_rgba(100, 0, 8192), None);
        assert_eq!(validate_and_clamp_rgba(8000, 4000, 8192), Some((4096, 2048)));
        assert!(safe_color_image_rgba([0, 10], &[]).is_none());
        assert!(safe_color_image_rgba([2, 2], &[0u8; 12]).is_none());
        let ok = safe_color_image_rgba([2, 2], &[255u8; 16]).expect("valid 2x2 RGBA");
        assert_eq!(ok.size, [2, 2]);
    }
}
