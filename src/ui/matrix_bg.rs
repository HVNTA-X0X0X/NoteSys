#![forbid(unsafe_code)]
//! Lightweight GPU-atlas Matrix Trail background for the Documents/PDF selection screen.
//!
//! Uses a single pre-baked `128x8` 5x7 glyph atlas texture and batches all active glyphs into
//! one `egui::Mesh` per frame (0% CPU when not on the Documents screen or under reduced motion).

use std::time::Duration;

use egui::{
    Color32, ColorImage, Context, Id, Mesh, Painter, Rect, TextureHandle, TextureOptions,
    epaint::Vertex, pos2,
};

const CELL_W: f32 = 18.0;
const CELL_H: f32 = 22.0;

/// Compact 5x7 bitmap glyphs (16 Matrix-style hex/symbol characters).
const GLYPHS: [[u8; 7]; 16] = [
    [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E], // 0
    [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E], // 1
    [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F], // 2
    [0x1F, 0x02, 0x04, 0x06, 0x01, 0x11, 0x0E], // 3
    [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02], // 4
    [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E], // 5
    [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E], // 6
    [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08], // 7
    [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E], // 8
    [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C], // 9
    [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11], // A
    [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E], // B
    [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E], // C
    [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C], // D
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F], // E
    [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10], // F
];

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
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }

    #[inline]
    fn next_glyph(&mut self) -> u8 {
        (self.next_u64() & 0x0F) as u8
    }
}

#[derive(Clone, Copy)]
struct Cell {
    glyph: u8,
    rain_energy: f32,
    trail_energy: f32,
}

#[derive(Clone, Copy)]
struct RainDrop {
    y: f32,
    speed: f32,
}

#[derive(Clone, Copy)]
struct TrailNode {
    x: f32,
    y: f32,
    life: f32,
}

pub struct MatrixBgState {
    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
    drops: Vec<RainDrop>,
    trail_nodes: Vec<TrailNode>,
    last_cursor: Option<(f32, f32)>,
    last_time: f64,
    rng: XorShift64,
    atlas: Option<TextureHandle>,
    mesh: Mesh,
}

impl Default for MatrixBgState {
    fn default() -> Self {
        Self {
            cols: 0,
            rows: 0,
            cells: Vec::new(),
            drops: Vec::new(),
            trail_nodes: Vec::with_capacity(256),
            last_cursor: None,
            last_time: -1.0,
            rng: XorShift64(0x9E37_79B9_7F4A_7C15),
            atlas: None,
            mesh: Mesh::default(),
        }
    }
}

impl MatrixBgState {
    fn ensure_atlas(&mut self, ctx: &Context) -> &TextureHandle {
        self.atlas.get_or_insert_with(|| {
            // 16 glyphs, each 8px wide x 8px tall -> 128x8 RGBA texture
            let w = 16 * 8;
            let h = 8;
            let mut pixels = vec![Color32::TRANSPARENT; w * h];
            for (g_idx, glyph) in GLYPHS.iter().enumerate() {
                for (gy, &bits) in glyph.iter().enumerate() {
                    for gx in 0..5 {
                        if (bits & (1 << (4 - gx))) != 0 {
                            let px = g_idx * 8 + 1 + gx;
                            let py = gy;
                            pixels[py * w + px] = Color32::WHITE;
                        }
                    }
                }
            }
            ctx.load_texture(
                "notesys_matrix_glyph_atlas",
                ColorImage {
                    size: [w, h],
                    pixels,
                },
                TextureOptions::NEAREST,
            )
        })
    }

    fn resize_grid(&mut self, cols: usize, rows: usize) {
        if self.cols == cols && self.rows == rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;
        self.cells.clear();
        self.cells.reserve(cols * rows);
        for _ in 0..(cols * rows) {
            self.cells.push(Cell {
                glyph: self.rng.next_glyph(),
                rain_energy: 0.0,
                trail_energy: 0.0,
            });
        }
        self.drops.clear();
        self.drops.reserve(cols);
        for _ in 0..cols {
            self.drops.push(RainDrop {
                y: self.rng.next_f32() * rows.max(1) as f32,
                speed: 7.0 + self.rng.next_f32() * 11.0,
            });
        }
    }

    fn push_cursor_segment(&mut self, from: (f32, f32), to: (f32, f32)) {
        let dx = to.0 - from.0;
        let dy = to.1 - from.1;
        let dist = (dx * dx + dy * dy).sqrt();
        if dist < 0.5 && self.trail_nodes.len() > 4 {
            return;
        }
        let steps = (dist / 10.0).ceil().clamp(1.0, 12.0) as usize;
        for i in 0..=steps {
            if self.trail_nodes.len() >= 256 {
                break;
            }
            let t = i as f32 / steps as f32;
            self.trail_nodes.push(TrailNode {
                x: (from.0 + dx * t) / CELL_W,
                y: (from.1 + dy * t) / CELL_H,
                life: 1.0,
            });
        }
    }

    fn step_and_paint(&mut self, ctx: &Context, painter: &Painter, rect: Rect) {
        if super::motion::reduced(ctx) || rect.width() < 32.0 || rect.height() < 32.0 {
            return;
        }

        let cols = ((rect.width() / CELL_W).ceil() as usize).clamp(8, 120);
        let rows = ((rect.height() / CELL_H).ceil() as usize).clamp(6, 72);
        self.resize_grid(cols, rows);

        let now = ctx.input(|i| i.time);
        let dt = if self.last_time < 0.0 {
            0.016
        } else {
            ((now - self.last_time) as f32).clamp(0.0, 0.05)
        };
        self.last_time = now;

        let pointer_local = ctx.input(|i| {
            i.pointer
                .hover_pos()
                .filter(|p| rect.contains(*p))
                .map(|p| (p.x - rect.left(), p.y - rect.top()))
        });
        if let Some(pos) = pointer_local {
            let prev = self.last_cursor.unwrap_or(pos);
            self.push_cursor_segment(prev, pos);
            self.last_cursor = Some(pos);
        } else {
            self.last_cursor = None;
        }

        // Advance rain streams
        for (col, drop) in self.drops.iter_mut().enumerate() {
            drop.y += drop.speed * dt;
            if drop.y >= rows as f32 {
                drop.y -= rows as f32;
                drop.speed = 7.0 + self.rng.next_f32() * 11.0;
            }
            let row = drop.y as usize;
            if row < rows {
                let cell = &mut self.cells[row * cols + col];
                cell.rain_energy = 1.0;
                cell.glyph = self.rng.next_glyph();
            }
        }

        // Trail impulses with O(1) swap_remove
        let radius = 3.8_f32;
        let radius_sq = radius * radius;
        let r_ceil = radius.ceil() as isize;
        let mut i = 0;
        while i < self.trail_nodes.len() {
            let node = &mut self.trail_nodes[i];
            node.life -= dt * 2.5;
            if node.life <= 0.0 {
                self.trail_nodes.swap_remove(i);
                continue;
            }
            let cx = node.x as isize;
            let cy = node.y as isize;
            let min_x = (cx - r_ceil).max(0) as usize;
            let max_x = (cx + r_ceil).min(cols as isize - 1) as usize;
            let min_y = (cy - r_ceil).max(0) as usize;
            let max_y = (cy + r_ceil).min(rows as isize - 1) as usize;
            for row in min_y..=max_y {
                let dy = row as f32 - node.y;
                let row_offset = row * cols;
                for col in min_x..=max_x {
                    let dx = col as f32 - node.x;
                    let dist_sq = dx * dx + dy * dy;
                    if dist_sq <= radius_sq {
                        let falloff = 1.0 - (dist_sq / radius_sq).sqrt();
                        let boost = falloff * node.life;
                        let cell = &mut self.cells[row_offset + col];
                        if boost > cell.trail_energy {
                            cell.trail_energy = boost;
                        }
                    }
                }
            }
            i += 1;
        }

        let rain_decay = (-dt * 2.2).exp();
        let trail_decay = (-dt * 3.0).exp();
        for cell in &mut self.cells {
            cell.rain_energy *= rain_decay;
            cell.trail_energy *= trail_decay;
            if cell.trail_energy > 0.35 && (self.rng.next_u64() & 0x3F) == 0 {
                cell.glyph = self.rng.next_glyph();
            }
        }

        let tex_id = self.ensure_atlas(ctx).id();
        let dark = super::theme::is_dark();
        let accent = super::theme::accent_color();
        let (ar, ag, ab) = (accent.r() as f32, accent.g() as f32, accent.b() as f32);
        let max_alpha = if dark { 84.0_f32 } else { 48.0_f32 };

        self.mesh.clear();
        self.mesh.texture_id = tex_id;

        for row in 0..rows {
            let row_offset = row * cols;
            let py0 = rect.top() + row as f32 * CELL_H + 4.0;
            let py1 = py0 + 14.0;
            for col in 0..cols {
                let cell = self.cells[row_offset + col];
                let intensity = (cell.rain_energy * 0.38 + cell.trail_energy).min(1.0);
                if intensity < 0.04 {
                    continue;
                }
                let core = (cell.trail_energy - 0.62).max(0.0) * 2.4;
                let r = (ar + (255.0 - ar) * core).clamp(0.0, 255.0) as u8;
                let g = (ag + (255.0 - ag) * core).clamp(0.0, 255.0) as u8;
                let b = (ab + (255.0 - ab) * core).clamp(0.0, 255.0) as u8;
                let a = (intensity * max_alpha).clamp(0.0, 255.0) as u8;
                let color = Color32::from_rgba_unmultiplied(r, g, b, a);

                let px0 = rect.left() + col as f32 * CELL_W + 4.0;
                let px1 = px0 + 10.0;
                let u0 = (cell.glyph as f32 * 8.0 + 1.0) / 128.0;
                let u1 = (cell.glyph as f32 * 8.0 + 6.0) / 128.0;
                let v0 = 0.0_f32;
                let v1 = 7.0 / 8.0;

                let base = self.mesh.vertices.len() as u32;
                self.mesh.vertices.extend_from_slice(&[
                    Vertex { pos: pos2(px0, py0), uv: pos2(u0, v0), color },
                    Vertex { pos: pos2(px1, py0), uv: pos2(u1, v0), color },
                    Vertex { pos: pos2(px1, py1), uv: pos2(u1, v1), color },
                    Vertex { pos: pos2(px0, py1), uv: pos2(u0, v1), color },
                ]);
                self.mesh
                    .indices
                    .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }

        if !self.mesh.indices.is_empty() {
            painter.with_clip_rect(rect).add(egui::Shape::mesh(self.mesh.clone()));
        }

        if !super::motion::reduced(ctx) {
            if !self.trail_nodes.is_empty() {
                crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
            } else {
                crate::perf::request_repaint_after(Duration::from_millis(33));
            }
        }
    }
}

/// Paint the optimized Matrix Trail background inside `rect` (Documents selection screen).
pub fn paint_documents_matrix_bg(ctx: &Context, painter: &Painter, rect: Rect) {
    let id = Id::new("notesys_documents_matrix_bg");
    let state = ctx
        .data(|d| d.get_temp::<std::sync::Arc<std::sync::Mutex<MatrixBgState>>>(id))
        .unwrap_or_else(|| {
            let arc = std::sync::Arc::new(std::sync::Mutex::new(MatrixBgState::default()));
            ctx.data_mut(|d| d.insert_temp(id, std::sync::Arc::clone(&arc)));
            arc
        });
    if let Ok(mut guard) = state.lock() {
        guard.step_and_paint(ctx, painter, rect);
    }
}
