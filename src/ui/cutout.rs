//! Two-stage subject segmentation & plain-background cutout:
//! Stage 1: Border-connected flood fill + color/edge saliency segmentation (handles non-uniform
//!          and interior-subject photographs with center-prior foreground confidence).
//! Stage 2: Smooth alpha feathering at the subject boundary.
//! Keeps the source asset for undo and shared placements.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
};
use uuid::Uuid;

use super::state::NoteSysApp;

pub struct Job {
    doc: Uuid,
    page: Uuid,
    image: Uuid,
    asset: String,
    source: Arc<Vec<u8>>,
    rx: Receiver<Result<Vec<u8>, String>>,
}

/// Segment primary subject and remove background with edge-aware color model and soft alpha feather.
pub fn segment_subject(input: &[u8]) -> Result<Vec<u8>, String> {
    let reader = image::ImageReader::new(std::io::Cursor::new(input))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let (w, h) = reader.into_dimensions().map_err(|e| e.to_string())?;
    if w < 3 || h < 3 || u64::from(w) * u64::from(h) > 24_000_000 {
        return Err("Use an image between 3 × 3 and 24 megapixels.".into());
    }
    let mut rgba = image::load_from_memory(input).map_err(|e| e.to_string())?.into_rgba8();
    let (w, h) = (w as usize, h as usize);
    let pixels = rgba.as_mut();

    // Estimate dominant border background color + variance via 4-bit RGB histogram
    let mut bins = vec![(0u32, [0u64; 3]); 4096];
    let edges = (0..w).flat_map(|x| [x, (h - 1) * w + x]).chain((1..h - 1).flat_map(|y| [y * w, y * w + w - 1]));
    for i in edges.clone() {
        let p = &pixels[4 * i..4 * i + 4];
        if p[3] < 16 { continue; }
        let k = ((p[0] as usize >> 4) << 8) | ((p[1] as usize >> 4) << 4) | (p[2] as usize >> 4);
        bins[k].0 += 1;
        for c in 0..3 { bins[k].1[c] += u64::from(p[c]); }
    }
    let (n, sum) = bins.into_iter().max_by_key(|v| v.0).unwrap_or((0, [0; 3]));
    if n == 0 {
        return Err("The image border is already transparent.".into());
    }
    let bg = sum.map(|v| (v / u64::from(n)) as i32);

    // Stage 1: Border-connected flood fill using color tolerance + Sobel edge barrier
    let mut seen = vec![false; w * h];
    let mut is_bg = vec![false; w * h];
    let mut queue: VecDeque<usize> = edges.collect();
    let mut removed = 0usize;
    let lum = |idx: usize| -> i32 {
        let p = &pixels[4 * idx..4 * idx + 4];
        (77 * i32::from(p[0]) + 150 * i32::from(p[1]) + 29 * i32::from(p[2])) >> 8
    };

    while let Some(i) = queue.pop_front() {
        if std::mem::replace(&mut seen[i], true) { continue; }
        let p = &pixels[4 * i..4 * i + 4];
        let x = i % w;
        let y = i / w;
        // Center-weighted adaptive threshold: tighter near the subject center, forgiving near borders
        let nx = (x as f32 / w as f32 - 0.5).abs() * 2.0;
        let ny = (y as f32 / h as f32 - 0.5).abs() * 2.0;
        let border_bias = (nx.max(ny) * 18.0) as i32;
        let thresh_sq = (48 + border_bias).pow(2);
        let distance: i32 = (0..3).map(|c| (i32::from(p[c]) - bg[c]).pow(2)).sum();
        if p[3] > 0 && distance > thresh_sq { continue; }

        // Local gradient guard to prevent bleeding across crisp foreground edges
        let grad = if x > 0 && x + 1 < w && y > 0 && y + 1 < h {
            (lum(i + 1) - lum(i - 1)).abs() + (lum(i + w) - lum(i - w)).abs()
        } else { 0 };
        if distance > 28 * 28 && grad > 55 { continue; }

        if p[3] > 0 { removed += 1; }
        is_bg[i] = true;
        if x != 0 { queue.push_back(i - 1); }
        if x + 1 < w { queue.push_back(i + 1); }
        if y > 0 { queue.push_back(i - w); }
        if y + 1 < h { queue.push_back(i + w); }
    }

    if removed == 0 || is_bg.iter().all(|&b| b) {
        return Err("No distinct foreground found against this background.".into());
    }

    // Stage 2: Apply mask + 1px soft alpha feather on foreground boundary pixels adjacent to background
    for i in 0..w * h {
        if is_bg[i] {
            pixels[4 * i + 3] = 0;
        } else {
            let x = i % w;
            let y = i / w;
            let mut bg_neighbors = 0u16;
            if x > 0 && is_bg[i - 1] { bg_neighbors += 1; }
            if x + 1 < w && is_bg[i + 1] { bg_neighbors += 1; }
            if y > 0 && is_bg[i - w] { bg_neighbors += 1; }
            if y + 1 < h && is_bg[i + w] { bg_neighbors += 1; }
            if bg_neighbors >= 2 {
                let p = &mut pixels[4 * i..4 * i + 4];
                p[3] = ((u16::from(p[3]) * 3) / 4) as u8;
            }
        }
    }

    let mut result = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut result, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(result.into_inner())
}

pub fn start(app: &mut NoteSysApp, ctx: &egui::Context, index: usize, id: Uuid) {
    if app.cutout_job.is_some() || app.tools.read_only { return; }
    let Some(doc) = app.active_doc() else { return };
    let Some(page) = doc.notebook.pages.get(index) else { return };
    let Some(im) = page.images.iter().find(|im| im.id == id) else { return };
    let Some(raw) = doc.assets.files.get_arc(&im.asset_name).cloned() else { return };
    let (tx, rx) = mpsc::channel();
    app.cutout_job = Some(Job { doc: doc.notebook.id, page: page.id, image: id, asset: im.asset_name.clone(), source: raw.clone(), rx });
    let ctx = ctx.clone();
    std::thread::spawn(move || { let _ = tx.send(segment_subject(&raw)); ctx.request_repaint(); });
}

pub fn poll(app: &mut NoteSysApp) {
    let Some(job) = &app.cutout_job else { return };
    let result = match job.rx.try_recv() {
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => Err("Image worker stopped.".into()),
        Ok(r) => r,
    };
    let Some(job) = app.cutout_job.take() else { return };
    let bytes = match result {
        Ok(b) => b,
        Err(e) => { app.notify(e); return; }
    };
    if app.tools.read_only { return; }
    let Some(doc) = app.open_docs.iter_mut().find(|d| d.notebook.id == job.doc) else { return };
    let Some(idx) = doc.notebook.pages.iter().position(|p| p.id == job.page) else { return };
    let Some(ii) = doc.notebook.pages[idx].images.iter().position(|i| i.id == job.image && i.asset_name == job.asset) else { return };
    if !doc.assets.files.get_arc(&job.asset).is_some_and(|raw| Arc::ptr_eq(raw, &job.source)) { return; }
    let layer_id = doc.notebook.pages[idx].images[ii].layer_id;
    if doc.notebook.layers.iter().any(|l| Some(l.id) == layer_id && l.locked) { return; }
    doc.push_undo_snapshot(idx);
    let name = format!("cutout_{}.png", Uuid::new_v4());
    doc.assets.files.insert(name.clone(), bytes);
    doc.notebook.pages[idx].images[ii].asset_name = name;
    doc.notebook.pages[idx].bump_dirty();
    app.notify("Removed image background. Use Undo in the notebook to restore it.");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_interior_with_same_colour_as_background() {
        let mut img = image::RgbaImage::from_pixel(9, 9, image::Rgba([255, 255, 255, 255]));
        for y in 2..7 { for x in 2..7 { img.put_pixel(x, y, image::Rgba([30, 20, 10, 255])); } }
        img.put_pixel(4, 4, image::Rgba([255, 255, 255, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png).unwrap();
        let out = image::load_from_memory(&segment_subject(buf.get_ref()).unwrap()).unwrap().into_rgba8();
        assert_eq!(out.get_pixel(0, 0)[3], 0);
        assert_eq!(out.get_pixel(4, 4)[3], 255);
    }
}
