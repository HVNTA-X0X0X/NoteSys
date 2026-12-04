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

const THUMB_BUCKET_MAX: u16 = 256;
const THUMB_CACHE_MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub struct PdfView {
    textures: VecDeque<(Key, TextureHandle, usize)>,
    thumb_textures: VecDeque<(Key, TextureHandle, usize)>,
    pending: HashMap<Key, Instant>,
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
        self.textures.clear();
        self.thumb_textures.clear();
        self.pending.clear();
    }

    /// Release high-resolution canvas PDF textures while keeping sidebar thumbnails warm.
    pub fn trim_full_pages(&mut self) {
        self.textures.clear();
        self.pending.clear();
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

    fn insert_capped(
        deque: &mut VecDeque<(Key, TextureHandle, usize)>,
        key: Key,
        tex: TextureHandle,
        bytes: usize,
        max_bytes: usize,
    ) {
        deque.retain(|(k, _, _)| *k != key);
        deque.push_front((key, tex, bytes));
        let mut total = 0;
        let mut keep = 0;
        for (i, (_, _, b)) in deque.iter().enumerate() {
            total += b;
            if total <= max_bytes {
                keep = i + 1;
            }
        }
        deque.truncate(keep.max(1));
    }

    fn promote_match(
        deque: &mut VecDeque<(Key, TextureHandle, usize)>,
        name: &str,
        index: usize,
        pixels: Option<u16>,
        color_mode: PageColorMode,
    ) -> Option<TextureHandle> {
        let pos = deque.iter().position(|(k, _, _)| {
            k.1 == index
                && k.3 == color_mode
                && pixels.is_none_or(|p| k.2 == p)
                && k.0 == name
        })?;
        if pos == 0 {
            return Some(deque[0].1.clone());
        }
        let entry = deque.remove(pos)?;
        let tex = entry.1.clone();
        deque.push_front(entry);
        Some(tex)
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
        let index = page.pdf_page_index?;
        let name = page.pdf_asset.as_deref().unwrap_or("source.pdf");
        let budget = crate::perf::HardwareBudget::current();
        let pixels = bucket(side, budget.pdf_max_bucket_px);
        let is_thumb = pixels <= THUMB_BUCKET_MAX;

        // Collect anything that finished for this document (lock-free fast exit when empty).
        let finished = Loader::global().take(|d| matches!(d, Done::PdfPage { doc: d2, .. } if *d2 == doc));
        for d in finished {
            if let Done::PdfPage { asset, index, pixels, color_mode: cm, image, .. } = d {
                let k: Key = (asset, index, pixels, cm);
                self.pending.remove(&k);
                if let Some(img) = image {
                    let bytes = img.size[0] * img.size[1] * 4;
                    let tex = ctx.load_texture(format!("pdf-{}-{index}-{pixels}-{cm:?}", k.0), img, TextureOptions::LINEAR);
                    if pixels <= THUMB_BUCKET_MAX {
                        Self::insert_capped(&mut self.thumb_textures, k, tex, bytes, THUMB_CACHE_MAX_BYTES);
                    } else {
                        Self::insert_capped(&mut self.textures, k, tex, bytes, budget.pdf_cache_max_bytes);
                    }
                }
            }
        }

        // Exact hit lookup in the dedicated tier first (sidebar thumbnails NEVER evicted by full canvas pages).
        if is_thumb {
            if let Some(tex) = Self::promote_match(&mut self.thumb_textures, name, index, Some(pixels), color_mode) {
                return Some(tex);
            }
        } else if let Some(tex) = Self::promote_match(&mut self.textures, name, index, Some(pixels), color_mode) {
            return Some(tex);
        }

        // Request render if not in flight.
        let key: Key = (name.to_owned(), index, pixels, color_mode);
        let stale = self.pending.get(&key).is_none_or(|t| t.elapsed().as_secs_f32() > 3.0);
        if stale && let Some(bytes) = assets.files.get_arc(name) {
            self.pending.insert(key, Instant::now());
            Loader::global().submit(Job::PdfPage {
                doc,
                asset: name.to_owned(),
                bytes: bytes.clone(),
                index,
                pixels,
                color_mode,
            });
        }

        // Stand in with another resolution (prefer full-res cache then thumb cache so pages never blink white).
        Self::promote_match(&mut self.textures, name, index, None, color_mode)
            .or_else(|| Self::promote_match(&mut self.thumb_textures, name, index, None, color_mode))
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
            PdfView::insert_capped(&mut pv.thumb_textures, k, mk_tex(&format!("t{i}"), 16), 256 * 256 * 4, THUMB_CACHE_MAX_BYTES);
        }
        // Loading huge full-resolution pages into `textures` must leave every thumbnail intact.
        for i in 0..8 {
            let k: Key = ("source.pdf".into(), i, 1920, PageColorMode::Normal);
            PdfView::insert_capped(&mut pv.textures, k, mk_tex(&format!("f{i}"), 16), 20 * 1024 * 1024, 24 * 1024 * 1024);
        }
        assert_eq!(pv.thumb_textures.len(), 24);
        assert!(PdfView::promote_match(&mut pv.thumb_textures, "source.pdf", 0, Some(256), PageColorMode::Normal).is_some());
    }
}
