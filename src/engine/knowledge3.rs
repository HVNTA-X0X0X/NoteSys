//! Pure-Rust Knowledge 3.0 Engine:
//! Fuses AstroCortex (3D Universe + Anatomical Brain + Record Studio + Daily Journal),
//! AFFiNE BlockSuite (Dual Page/Edgeless Canvas + Frames + Mindmap), and xTiles (Visual Tile Boards)
//! with NoteSys Knowledge 2.0.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::engine::fuzzy::fuzzy_match;

// ================================================================================================
// 1. AstroCortex 3D Universe, Anatomical Brain & Record Studio
// ================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CortexViewMode {
    Universe,
    Brain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CortexFormation {
    Galaxy,
    Brain,
    Grid,
    Wheel,
    Sphere,
    Shells,
    Clusters,
    Folders,
    Stream,
    Chord,
    Bars,
}

impl CortexFormation {
    pub const FORMS: [Self; 8] = [
        Self::Galaxy, Self::Brain, Self::Grid, Self::Wheel,
        Self::Sphere, Self::Shells, Self::Clusters, Self::Folders,
    ];
    pub const ANSWERS: [Self; 3] = [Self::Stream, Self::Chord, Self::Bars];

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Galaxy => "Galaxy",
            Self::Brain => "Brain",
            Self::Grid => "Grid",
            Self::Wheel => "Wheel",
            Self::Sphere => "Sphere",
            Self::Shells => "Shells",
            Self::Clusters => "Clusters",
            Self::Folders => "Folders",
            Self::Stream => "Stream",
            Self::Chord => "Chord",
            Self::Bars => "Bars",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CortexColorAxis {
    Space,
    MemoryTier,
    Centrality,
}

impl CortexColorAxis {
    pub const ALL: [Self; 3] = [Self::Space, Self::MemoryTier, Self::Centrality];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Space => "Space",
            Self::MemoryTier => "Tier",
            Self::Centrality => "Hub",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CortexSizeAxis {
    Centrality,
    Uniform,
}

impl CortexSizeAxis {
    pub const ALL: [Self; 2] = [Self::Centrality, Self::Uniform];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Centrality => "Hub",
            Self::Uniform => "Uniform",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrainLobe {
    Frontal,
    Parietal,
    Temporal,
    Occipital,
    Cerebellum,
    Brainstem,
}

impl BrainLobe {
    pub const ALL: &[Self] = &[
        Self::Frontal,
        Self::Parietal,
        Self::Temporal,
        Self::Occipital,
        Self::Cerebellum,
        Self::Brainstem,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Frontal => "Frontal",
            Self::Parietal => "Parietal",
            Self::Temporal => "Temporal",
            Self::Occipital => "Occipital",
            Self::Cerebellum => "Cerebellum",
            Self::Brainstem => "Brainstem",
        }
    }

    pub fn center(self) -> [f32; 3] {
        match self {
            Self::Frontal => [0.0, 26.0, 95.0],
            Self::Parietal => [0.0, 72.0, -18.0],
            Self::Temporal => [82.0, -12.0, 8.0],
            Self::Occipital => [0.0, 14.0, -108.0],
            Self::Cerebellum => [0.0, -68.0, -82.0],
            Self::Brainstem => [0.0, -108.0, -24.0],
        }
    }

    pub fn radii(self) -> [f32; 3] {
        match self {
            Self::Frontal => [92.0, 68.0, 76.0],
            Self::Parietal => [96.0, 58.0, 68.0],
            Self::Temporal => [42.0, 44.0, 66.0],
            Self::Occipital => [74.0, 48.0, 52.0],
            Self::Cerebellum => [66.0, 36.0, 42.0],
            Self::Brainstem => [24.0, 54.0, 24.0],
        }
    }
}

#[derive(Clone, Debug)]
pub struct GalaxyCluster {
    pub id: usize,
    pub name: String,
    pub color_idx: u8,
    pub note_count: usize,
    pub center_universe: [f32; 3],
    pub lobe: BrainLobe,
}

#[derive(Clone, Debug)]
pub struct StarNode {
    pub id: usize,
    pub notebook_id: Option<Uuid>,
    pub title: String,
    pub cluster: usize,
    pub pos_universe: [f32; 3],
    pub pos_brain: [f32; 3],
    pub birth_norm: f32,
    pub size: f32,
    pub flash: f32,
    pub centrality: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct DustParticle {
    pub cluster: usize,
    pub pos_universe: [f32; 3],
    pub pos_brain: [f32; 3],
    pub birth_norm: f32,
    pub size: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct SynapseLink {
    pub a: usize,
    pub b: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct CameraPose {
    pub target: [f32; 3],
    pub distance: f32,
    pub azim: f32,
    pub elev: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AspectFormat {
    Vertical9x16,
    Square1x1,
    Wide16x9,
}

impl AspectFormat {
    pub const ALL: &[Self] = &[Self::Vertical9x16, Self::Square1x1, Self::Wide16x9];
    pub fn label(self) -> &'static str {
        match self {
            Self::Vertical9x16 => "9:16",
            Self::Square1x1 => "1:1",
            Self::Wide16x9 => "16:9",
        }
    }
    pub fn sub(self) -> &'static str {
        match self {
            Self::Vertical9x16 => "TikTok · Reels · Shorts",
            Self::Square1x1 => "Instagram feed",
            Self::Wide16x9 => "YouTube · X · LinkedIn",
        }
    }
    pub fn dims(self) -> (u32, u32) {
        match self {
            Self::Vertical9x16 => (1080, 1920),
            Self::Square1x1 => (1080, 1080),
            Self::Wide16x9 => (1920, 1080),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordScene {
    BigBangToBrain,
    WatchItGrow,
    UniverseOrbit,
    BrainOrbit,
}

impl RecordScene {
    pub const ALL: &[Self] = &[
        Self::BigBangToBrain,
        Self::WatchItGrow,
        Self::UniverseOrbit,
        Self::BrainOrbit,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::BigBangToBrain => "Big Bang -> Brain",
            Self::WatchItGrow => "Watch it grow",
            Self::UniverseOrbit => "Universe orbit",
            Self::BrainOrbit => "Brain orbit",
        }
    }
    pub fn sub(self) -> &'static str {
        match self {
            Self::BigBangToBrain => "Your notes burst into a universe, then fold into a brain.",
            Self::WatchItGrow => "Every note lights up in the order you wrote it.",
            Self::UniverseOrbit => "A slow flight around your galaxies.",
            Self::BrainOrbit => "Your mind, as an actual brain.",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecordExportResult {
    pub output_dir: PathBuf,
    pub frame_count: usize,
    pub mp4_path: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug)]
pub struct ProjectedItem {
    pub depth: f32,
    pub sx: f32,
    pub sy: f32,
    pub scale: f32,
    pub is_star: bool,
    pub index: usize,
}

#[derive(Clone, Debug)]
pub struct RecordStudio {
    pub open: bool,
    pub format: AspectFormat,
    pub scene: RecordScene,
    pub seconds: u8,
    pub caption: String,
    pub playing: bool,
    pub progress: f32,
    pub last_export_msg: Option<String>,
    pub last_export_dir: Option<PathBuf>,
}

impl Default for RecordStudio {
    fn default() -> Self {
        Self {
            open: false,
            format: AspectFormat::Vertical9x16,
            scene: RecordScene::BigBangToBrain,
            seconds: 12,
            caption: "my second brain".to_owned(),
            playing: false,
            progress: 0.0,
            last_export_msg: None,
            last_export_dir: None,
        }
    }
}

pub struct CortexEngine {
    pub mode: CortexViewMode,
    pub formation: CortexFormation,
    pub prev_formation: CortexFormation,
    pub form_t: f32,
    pub show_links: bool,
    pub show_labels: bool,
    pub show_controls: bool,
    pub node_scale: f32,
    pub glow_strength: f32,
    pub orbit_speed: f32,
    pub color_axis: CortexColorAxis,
    pub size_axis: CortexSizeAxis,
    pub timelapse_playing: bool,
    pub timelapse_speed: f32,
    pub csr_graph: crate::engine::memory_graph::CsrKnowledgeGraph,
    pub morph_t: f32,
    pub morph_target: f32,
    pub intro_t: f32,
    pub grow_t: f32,
    pub camera: CameraPose,
    pub target_camera: Option<CameraPose>,
    pub rot_vel_azim: f32,
    pub rot_vel_elev: f32,
    pub auto_rotate: bool,
    pub selected_star: Option<usize>,
    pub hovered_star: Option<usize>,
    pub isolated_cluster: Option<usize>,
    pub spotlight_open: bool,
    pub spotlight_query: String,
    pub spotlight_cursor: usize,
    pub pinned_titles: Vec<String>,
    pub clusters: Vec<GalaxyCluster>,
    pub stars: Vec<StarNode>,
    pub dust: Vec<DustParticle>,
    pub links: Vec<SynapseLink>,
    pub record: RecordStudio,
    pub source_sig: u64,
    /// Reusable depth-sort buffer `(depth, is_star, index)` to avoid per-frame allocations.
    pub scratch_order: Vec<(f32, bool, usize)>,
    /// Reusable zero-alloc projected items buffer for `project_scene`.
    pub proj_items: Vec<ProjectedItem>,
    /// Reusable screen-space coordinates per star index `[sx, sy, depth, scale]`.
    pub star_screen: Vec<Option<[f32; 4]>>,
}

impl Default for CortexEngine {
    fn default() -> Self {
        let mut eng = Self {
            mode: CortexViewMode::Universe,
            formation: CortexFormation::Galaxy,
            prev_formation: CortexFormation::Galaxy,
            form_t: 1.0,
            show_links: true,
            show_labels: true,
            show_controls: false,
            node_scale: 1.0,
            glow_strength: 1.0,
            orbit_speed: 1.0,
            color_axis: CortexColorAxis::Space,
            size_axis: CortexSizeAxis::Centrality,
            timelapse_playing: false,
            timelapse_speed: 1.0,
            csr_graph: crate::engine::memory_graph::CsrKnowledgeGraph::default(),
            morph_t: 0.0,
            morph_target: 0.0,
            intro_t: 1.0,
            grow_t: 1.0,
            camera: Self::mode_view(CortexViewMode::Universe),
            target_camera: None,
            rot_vel_azim: 0.0,
            rot_vel_elev: 0.0,
            auto_rotate: true,
            selected_star: None,
            hovered_star: None,
            isolated_cluster: None,
            spotlight_open: false,
            spotlight_query: String::new(),
            spotlight_cursor: 0,
            pinned_titles: Vec::new(),
            clusters: Vec::new(),
            stars: Vec::new(),
            dust: Vec::new(),
            links: Vec::new(),
            record: RecordStudio::default(),
            source_sig: 0,
            scratch_order: Vec::with_capacity(2048),
            proj_items: Vec::with_capacity(2048),
            star_screen: Vec::with_capacity(512),
        };
        eng.rebuild_from_notes(&[], &[]);
        eng
    }
}

#[inline]
fn hash_u64(mut x: u64) -> u64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^ (x >> 33)
}

#[inline]
fn rand01(seed: u64) -> f32 {
    ((hash_u64(seed) >> 40) as f32) / 16_777_215.0
}

#[inline]
fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) * 0.5
    }
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let t = 1.0 - t.clamp(0.0, 1.0);
    1.0 - t * t * t
}

impl CortexEngine {
    pub fn mode_view(mode: CortexViewMode) -> CameraPose {
        match mode {
            CortexViewMode::Universe => CameraPose {
                target: [0.0, 0.0, 0.0],
                distance: 620.0,
                azim: 0.45,
                elev: 0.42,
            },
            CortexViewMode::Brain => CameraPose {
                target: [0.0, -12.0, 0.0],
                distance: 460.0,
                azim: -1.0,
                elev: 0.24,
            },
        }
    }

    pub fn set_mode(&mut self, mode: CortexViewMode, reduced_motion: bool) {
        self.mode = mode;
        let next_form = if mode == CortexViewMode::Brain { CortexFormation::Brain } else { CortexFormation::Galaxy };
        self.set_formation(next_form, reduced_motion);
    }

    pub fn set_formation(&mut self, next: CortexFormation, reduced_motion: bool) {
        if self.formation != next {
            self.prev_formation = self.formation;
            self.formation = next;
            self.form_t = if reduced_motion { 1.0 } else { 0.0 };
        }
        self.mode = if next == CortexFormation::Brain { CortexViewMode::Brain } else { CortexViewMode::Universe };
        self.morph_target = if next == CortexFormation::Brain { 1.0 } else { 0.0 };
        let goal = match next {
            CortexFormation::Brain => Self::mode_view(CortexViewMode::Brain),
            CortexFormation::Chord
            | CortexFormation::Wheel
            | CortexFormation::Grid
            | CortexFormation::Folders
            | CortexFormation::Stream
            | CortexFormation::Bars => CameraPose {
                target: [0.0, 0.0, 0.0],
                distance: 540.0,
                azim: 0.0,
                elev: 0.06,
            },
            CortexFormation::Sphere | CortexFormation::Shells | CortexFormation::Clusters => CameraPose {
                target: [0.0, 0.0, 0.0],
                distance: 490.0,
                azim: 0.55,
                elev: 0.26,
            },
            CortexFormation::Galaxy => Self::mode_view(CortexViewMode::Universe),
        };
        if reduced_motion {
            self.morph_t = self.morph_target;
            self.camera = goal;
            self.target_camera = None;
        } else {
            self.target_camera = Some(goal);
        }
    }

    #[inline]
    pub fn formation_pos(
        form: CortexFormation,
        idx: usize,
        total: usize,
        cluster: usize,
        cluster_count: usize,
        birth_norm: f32,
        pos_u: [f32; 3],
        pos_b: [f32; 3],
    ) -> [f32; 3] {
        let cc = cluster_count.max(1) as f32;
        let tot = total.max(1) as f32;
        let u = idx as f32 / tot;
        match form {
            CortexFormation::Galaxy => pos_u,
            CortexFormation::Brain => pos_b,
            CortexFormation::Chord => {
                let sector = std::f32::consts::TAU / cc;
                let local = rand01(idx as u64 * 131 + 7);
                let angle = (cluster as f32) * sector + local * sector * 0.82;
                let rad = 165.0 + (rand01(idx as u64 * 257 + 19) - 0.5) * 18.0;
                [rad * angle.cos(), rad * angle.sin(), (local - 0.5) * 12.0]
            }
            CortexFormation::Wheel => {
                let angle = birth_norm * std::f32::consts::TAU;
                let rad = 52.0 + ((cluster as f32 + 0.5) / cc) * 135.0 + (rand01(idx as u64 * 97 + 3) - 0.5) * 10.0;
                [rad * angle.cos(), rad * angle.sin(), 0.0]
            }
            CortexFormation::Grid => {
                let cols = (cluster_count as f32).sqrt().ceil().max(1.0) as usize;
                let rows = cluster_count.div_ceil(cols).max(1);
                let gx = (cluster % cols) as f32;
                let gy = (cluster / cols) as f32;
                let cell_w = 340.0 / cols as f32;
                let cell_h = 250.0 / rows as f32;
                let jx = (rand01(idx as u64 * 53 + 11) - 0.5) * (cell_w * 0.78);
                let jy = (rand01(idx as u64 * 89 + 23) - 0.5) * (cell_h * 0.78);
                [-170.0 + (gx + 0.5) * cell_w + jx, 125.0 - (gy + 0.5) * cell_h + jy, 0.0]
            }
            CortexFormation::Stream => {
                let x = (birth_norm - 0.5) * 380.0;
                let env = 18.0 + 72.0 * (birth_norm * std::f32::consts::PI).sin().powi(2) + 26.0 * (birth_norm * 13.0).sin().abs();
                let lane = ((cluster as f32 + 0.5) / cc - 0.5) * env * 2.0;
                let jitter = (rand01(idx as u64 * 173 + 5) - 0.5) * 22.0;
                [x, lane + jitter, (rand01(idx as u64 * 199 + 9) - 0.5) * 16.0]
            }
            CortexFormation::Sphere => {
                let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
                let y = 1.0 - 2.0 * ((idx as f32 + 0.5) / tot);
                let r = (1.0 - y * y).max(0.0).sqrt();
                let theta = golden * idx as f32;
                [165.0 * r * theta.cos(), 165.0 * y, 165.0 * r * theta.sin()]
            }
            CortexFormation::Shells => {
                // Concentric nested spherical shells grouped by cluster (MindCorpus Shells form)
                let golden = std::f32::consts::PI * (3.0 - 5.0_f32.sqrt());
                let y = 1.0 - 2.0 * ((idx as f32 + 0.5) / tot);
                let r = (1.0 - y * y).max(0.0).sqrt();
                let theta = golden * idx as f32;
                let shell_r = 55.0 + ((cluster as f32 + 0.5) / cc) * 145.0;
                [shell_r * r * theta.cos(), shell_r * y, shell_r * r * theta.sin()]
            }
            CortexFormation::Clusters => {
                // Tight spherical cluster orbs arranged in a 3D constellation (MindCorpus Clusters form)
                let ring_a = (cluster as f32 / cc) * std::f32::consts::TAU;
                let ring_r = if cluster == 0 { 0.0 } else { 138.0 };
                let cx = ring_r * ring_a.cos();
                let cy = (ring_a * 2.0).sin() * 44.0;
                let cz = ring_r * ring_a.sin();
                let u1 = rand01(idx as u64 * 149 + 17) * std::f32::consts::TAU;
                let u2 = (rand01(idx as u64 * 263 + 31) * 2.0 - 1.0).acos();
                let orb_r = 12.0 + 36.0 * rand01(idx as u64 * 353 + 7).cbrt();
                [cx + orb_r * u2.sin() * u1.cos(), cy + orb_r * u2.cos(), cz + orb_r * u2.sin() * u1.sin()]
            }
            CortexFormation::Folders => {
                // Horizontal folder rows (chronological timeline lanes per space — MindCorpus Folders form)
                let lane_h = 260.0 / cc;
                let y = 126.0 - (cluster as f32 + 0.5) * lane_h + (rand01(idx as u64 * 67 + 3) - 0.5) * (lane_h * 0.56);
                let x = (birth_norm - 0.5) * 370.0;
                [x, y, 0.0]
            }
            CortexFormation::Bars => {
                let bin = ((birth_norm * 10.0).floor() as usize).min(9);
                let x = -165.0 + bin as f32 * 36.0 + (rand01(idx as u64 * 71 + 13) - 0.5) * 22.0;
                let stack_h = 28.0 + ((bin * 17 + cluster * 13) % 7) as f32 * 22.0;
                let y = -115.0 + rand01(idx as u64 * 109 + 29) * stack_h + (u * 35.0);
                [x, y.min(135.0), 0.0]
            }
        }
    }

    pub fn shortest_bridge(&self, src: usize, dst: usize) -> Option<Vec<usize>> {
        self.csr_graph.shortest_path(src, dst)
    }

    pub fn rebuild_from_notes(
        &mut self,
        notes: &[(Option<Uuid>, String, String)], // (id, title, cluster_name)
        edges: &[(usize, usize)],
    ) {
        self.clusters.clear();
        self.stars.clear();
        self.dust.clear();
        self.links.clear();

        let fallback_clusters = [
            "Journal", "Code", "Startup", "Ideas", "Design", "Books",
            "Neuroscience", "Philosophy", "Health", "Music",
        ];

        let mut cluster_map: BTreeMap<String, usize> = BTreeMap::new();
        let mut items: Vec<(Option<Uuid>, String, usize)> = Vec::new();
        if notes.is_empty() {
            for (ci, name) in fallback_clusters.iter().enumerate() {
                cluster_map.insert((*name).to_owned(), ci);
                for k in 0..8 {
                    items.push((None, format!("{name} Note {}", k + 1), ci));
                }
            }
        } else {
            for (id, title, cname) in notes {
                let key = if cname.trim().is_empty() { "Notes".to_owned() } else { cname.clone() };
                let next_idx = cluster_map.len();
                let ci = *cluster_map.entry(key).or_insert(next_idx);
                items.push((*id, title.clone(), ci));
            }
        }

        let num_c = cluster_map.len().max(1);
        let mut counts = vec![0usize; num_c];
        for &(_, _, ci) in &items {
            if ci < counts.len() {
                counts[ci] += 1;
            }
        }
        let mut ordered: Vec<(String, usize)> = cluster_map.into_iter().collect();
        ordered.sort_by_key(|(_, idx)| *idx);
        for (name, ci) in ordered {
            let angle = (ci as f32 / num_c as f32) * std::f32::consts::TAU;
            let ring = 145.0 + 105.0 * rand01(ci as u64 * 97 + 13);
            let cy = (rand01(ci as u64 * 193 + 7) - 0.5) * 120.0;
            self.clusters.push(GalaxyCluster {
                id: ci,
                name,
                color_idx: (ci % 10) as u8,
                note_count: counts[ci],
                center_universe: [ring * angle.cos(), cy, ring * angle.sin()],
                lobe: BrainLobe::ALL[ci % BrainLobe::ALL.len()],
            });
        }

        let total_stars = items.len().max(1);
        for (idx, (id, title, ci)) in items.into_iter().enumerate() {
            let c = &self.clusters[ci];
            let s0 = idx as u64 * 1009 + 17;
            let arm = (idx % 3) as f32 * (std::f32::consts::TAU / 3.0);
            let r = 12.0 + 72.0 * rand01(s0 + 1).sqrt();
            let theta = arm + r * 0.045 + (rand01(s0 + 2) - 0.5) * 0.6;
            let uy = (rand01(s0 + 3) - 0.5) * 26.0;
            let pos_universe = [
                c.center_universe[0] + r * theta.cos(),
                c.center_universe[1] + uy,
                c.center_universe[2] + r * theta.sin(),
            ];
            let pos_brain = Self::sample_brain_point(c.lobe, s0 + 50, ci);
            self.stars.push(StarNode {
                id: idx,
                notebook_id: id,
                title,
                cluster: ci,
                pos_universe,
                pos_brain,
                birth_norm: idx as f32 / total_stars as f32,
                size: 2.2 + 1.8 * rand01(s0 + 4),
                flash: 0.0,
                centrality: 0.0,
            });
        }

        // Ambient nebula dust (~1,400 particles for crisp 60-120 Hz single-mesh splatting)
        let dust_total = 1400usize;
        self.dust.reserve(dust_total);
        for di in 0..dust_total {
            let ci = di % self.clusters.len();
            let c = &self.clusters[ci];
            let s0 = di as u64 * 7919 + 331;
            let arm = (di % 3) as f32 * (std::f32::consts::TAU / 3.0);
            let r = 6.0 + 96.0 * rand01(s0 + 1).powf(0.65);
            let theta = arm + r * 0.05 + (rand01(s0 + 2) - 0.5) * 1.1;
            let uy = (rand01(s0 + 3) - 0.5) * 34.0;
            let pos_universe = [
                c.center_universe[0] + r * theta.cos(),
                c.center_universe[1] + uy,
                c.center_universe[2] + r * theta.sin(),
            ];
            let pos_brain = Self::sample_brain_point(c.lobe, s0 + 99, ci);
            self.dust.push(DustParticle {
                cluster: ci,
                pos_universe,
                pos_brain,
                birth_norm: di as f32 / dust_total as f32,
                size: 0.9 + 1.2 * rand01(s0 + 4),
            });
        }

        if edges.is_empty() && self.stars.len() > 1 {
            for i in 0..self.stars.len() {
                let target = (i * 7 + 3) % self.stars.len();
                if target != i {
                    self.links.push(SynapseLink { a: i, b: target });
                }
            }
        } else {
            for &(a, b) in edges {
                if a < self.stars.len() && b < self.stars.len() && a != b {
                    self.links.push(SynapseLink { a, b });
                }
            }
        }
        let edge_pairs: Vec<(usize, usize)> = self.links.iter().map(|l| (l.a, l.b)).collect();
        self.csr_graph = crate::engine::memory_graph::CsrKnowledgeGraph::from_edges(
            self.stars.len(),
            &edge_pairs,
            true,
        );
        let pr = self.csr_graph.pagerank(18);
        let max_pr = pr.iter().copied().fold(0.0_f32, f32::max).max(1e-6);
        for (i, star) in self.stars.iter_mut().enumerate() {
            let norm = (pr.get(i).copied().unwrap_or(0.0) / max_pr).clamp(0.0, 1.0);
            star.centrality = norm;
            star.size = 2.8 + norm * 3.6;
        }
    }

    fn sample_brain_point(lobe: BrainLobe, seed: u64, cluster_idx: usize) -> [f32; 3] {
        let mut center = lobe.center();
        if lobe == BrainLobe::Temporal {
            center[0] *= if cluster_idx % 2 == 0 { 1.0 } else { -1.0 };
        } else if lobe != BrainLobe::Brainstem {
            let side = if rand01(seed + 11) > 0.5 { 1.0 } else { -1.0 };
            center[0] += side * (16.0 + 22.0 * rand01(seed + 12));
        }
        let rad = lobe.radii();
        let u = rand01(seed + 1) * std::f32::consts::TAU;
        let v = (rand01(seed + 2) * 2.0 - 1.0).acos();
        let shell = 0.55 + 0.45 * rand01(seed + 3).cbrt();
        // Cortical gyri/sulci fold modulation
        let fold = 1.0 + 0.08 * (u * 5.0).sin() * (v * 4.0).cos();
        [
            center[0] + rad[0] * shell * fold * v.sin() * u.cos(),
            center[1] + rad[1] * shell * fold * v.cos(),
            center[2] + rad[2] * shell * fold * v.sin() * u.sin(),
        ]
    }

    /// Step morph/camera/inertia/record animation. Returns `true` if a repaint is needed next frame.
    pub fn step(&mut self, dt: f32, reduced_motion: bool) -> bool {
        let dt = dt.clamp(0.0, 0.05);
        let mut animating = false;

        if self.record.open && self.record.playing {
            let dur = (self.record.seconds as f32).max(1.0);
            self.record.progress = (self.record.progress + dt / dur) % 1.0;
            self.apply_record_frame(self.record.progress);
            return true;
        }

        if (self.morph_t - self.morph_target).abs() > 0.001 {
            if reduced_motion { self.morph_t = self.morph_target; }
            else { self.morph_t += (self.morph_target - self.morph_t) * (dt * 6.0).min(1.0); animating = true; }
        } else {
            self.morph_t = self.morph_target;
        }
        if self.form_t < 1.0 {
            if reduced_motion { self.form_t = 1.0; }
            else { self.form_t = (self.form_t + dt * 2.4).min(1.0); animating = true; }
        }
        if self.timelapse_playing {
            if reduced_motion {
                self.grow_t = 1.0;
                self.timelapse_playing = false;
            } else {
                self.grow_t = (self.grow_t + dt * 0.14 * self.timelapse_speed.clamp(0.5, 4.0)).min(1.0);
                if self.grow_t >= 1.0 { self.timelapse_playing = false; } else { animating = true; }
            }
        }

        if let Some(goal) = self.target_camera {
            if reduced_motion {
                self.camera = goal;
                self.target_camera = None;
            } else {
                let alpha = (dt * 6.5).min(1.0);
                for k in 0..3 {
                    self.camera.target[k] += (goal.target[k] - self.camera.target[k]) * alpha;
                }
                self.camera.distance += (goal.distance - self.camera.distance) * alpha;
                self.camera.azim += (goal.azim - self.camera.azim) * alpha;
                self.camera.elev += (goal.elev - self.camera.elev) * alpha;
                let done = (self.camera.distance - goal.distance).abs() < 0.6
                    && (self.camera.azim - goal.azim).abs() < 0.004
                    && (self.camera.elev - goal.elev).abs() < 0.004;
                if done {
                    self.camera = goal;
                    self.target_camera = None;
                } else {
                    animating = true;
                }
            }
        } else {
            let target_cam = Self::mode_view(self.mode);
            if self.selected_star.is_none() && (self.camera.distance - target_cam.distance).abs() > 0.5 {
                self.camera.distance += (target_cam.distance - self.camera.distance) * (dt * 5.0).min(1.0);
                animating = true;
            }
        }

        if self.rot_vel_azim.abs() > 0.002 || self.rot_vel_elev.abs() > 0.002 {
            self.camera.azim += self.rot_vel_azim * dt;
            self.camera.elev = (self.camera.elev + self.rot_vel_elev * dt).clamp(-1.35, 1.35);
            let decay = (-dt * 5.0).exp();
            self.rot_vel_azim *= decay;
            self.rot_vel_elev *= decay;
            animating = true;
        } else {
            self.rot_vel_azim = 0.0;
            self.rot_vel_elev = 0.0;
        }

        if self.auto_rotate && !reduced_motion && self.target_camera.is_none()
            && matches!(self.formation, CortexFormation::Galaxy | CortexFormation::Brain | CortexFormation::Sphere | CortexFormation::Shells | CortexFormation::Clusters)
        {
            self.camera.azim += dt * 0.14 * self.orbit_speed.clamp(0.0, 3.0);
            if self.orbit_speed > 0.01 { animating = true; }
        }

        for s in &mut self.stars {
            if s.flash > 0.005 {
                s.flash = (s.flash - dt * 1.4).max(0.0);
                animating = true;
            }
        }
        animating
    }

    pub fn fly_to_star(&mut self, idx: usize, reduced_motion: bool) {
        let Some(star) = self.stars.get(idx) else { return };
        self.selected_star = Some(idx);
        self.auto_rotate = false;
        self.rot_vel_azim = 0.0;
        self.rot_vel_elev = 0.0;
        let p = self.interpolated_pos(star.pos_universe, star.pos_brain);
        let azim = p[0].atan2(p[2].max(1.0).copysign(p[2]));
        let goal = CameraPose {
            target: p,
            distance: 230.0,
            azim,
            elev: 0.25,
        };
        if reduced_motion {
            self.camera = goal;
            self.target_camera = None;
        } else {
            self.target_camera = Some(goal);
        }
        self.stars[idx].flash = 1.0;
    }

    pub fn star_connections(&self, idx: usize) -> (Vec<usize>, Vec<usize>) {
        let mut outgoing = Vec::new();
        let mut backlinks = Vec::new();
        for l in &self.links {
            if l.a == idx {
                outgoing.push(l.b);
            } else if l.b == idx {
                backlinks.push(l.a);
            }
        }
        (outgoing, backlinks)
    }

    pub fn spotlight_matches(&self, query: &str, limit: usize) -> Vec<usize> {
        let q = query.trim();
        let mut scored: Vec<(i32, usize)> = self
            .stars
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                if q.is_empty() {
                    Some((0, i))
                } else {
                    fuzzy_match(q, &s.title).map(|m| (m.score, i))
                }
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().take(limit).map(|(_, i)| i).collect()
    }

    /// Port of AstroCortex `IQ.apply(scene, t)` choreography for Record Studio.
    pub fn apply_record_frame(&mut self, t: f32) {
        let t = t.clamp(0.0, 1.0);
        let u_view = Self::mode_view(CortexViewMode::Universe);
        let b_view = Self::mode_view(CortexViewMode::Brain);
        match self.record.scene {
            RecordScene::BigBangToBrain => {
                let intro = (t / 0.30).clamp(0.0, 1.0);
                self.intro_t = ease_out_cubic(intro);
                let n = ((t - 0.50) / 0.26).clamp(0.0, 1.0);
                let o = ease_in_out_cubic(n);
                self.morph_t = o;
                self.grow_t = 1.0;
                self.camera.distance = (0.40 + 0.60 * self.intro_t) * u_view.distance * (1.0 - o) + b_view.distance * o;
                self.camera.elev = (u_view.elev + 0.30 * (1.0 - self.intro_t)) * (1.0 - o) + b_view.elev * o;
                self.camera.azim = u_view.azim - 1.0 + t * 2.1;
            }
            RecordScene::WatchItGrow => {
                self.intro_t = 1.0;
                self.morph_t = 0.0;
                self.grow_t = ease_out_cubic(t);
                self.camera = u_view;
                self.camera.azim = u_view.azim + t * std::f32::consts::TAU * 0.35;
            }
            RecordScene::UniverseOrbit => {
                self.intro_t = 1.0;
                self.morph_t = 0.0;
                self.grow_t = 1.0;
                self.camera = u_view;
                self.camera.azim = u_view.azim + t * std::f32::consts::TAU;
            }
            RecordScene::BrainOrbit => {
                self.intro_t = 1.0;
                self.morph_t = 1.0;
                self.grow_t = 1.0;
                self.camera = b_view;
                self.camera.azim = b_view.azim + t * std::f32::consts::TAU;
            }
        }
    }

    pub fn flash_matching(&mut self, query: &str) -> usize {
        let q = query.trim().to_ascii_lowercase();
        let mut hits = 0usize;
        for s in &mut self.stars {
            if !q.is_empty() && s.title.to_ascii_lowercase().contains(&q) {
                s.flash = 1.0;
                hits += 1;
            }
        }
        hits
    }

    #[inline]
    pub fn interpolated_pos(&self, u: [f32; 3], b: [f32; 3]) -> [f32; 3] {
        if (self.intro_t - 1.0).abs() < 1e-6 {
            if self.morph_t <= 0.0 {
                return u;
            }
            if self.morph_t >= 1.0 {
                return b;
            }
        }
        let t = ease_in_out_cubic(self.morph_t);
        let s = self.intro_t;
        [
            (u[0] + (b[0] - u[0]) * t) * s,
            (u[1] + (b[1] - u[1]) * t) * s,
            (u[2] + (b[2] - u[2]) * t) * s,
        ]
    }

    /// Project a 3D world point to `(screen_x, screen_y, depth, scale)` inside `viewport = [x0, y0, w, h]`.
    pub fn project(&self, world: [f32; 3], viewport: [f32; 4]) -> Option<[f32; 4]> {
        let (sin_a, cos_a) = self.camera.azim.sin_cos();
        let (sin_e, cos_e) = self.camera.elev.sin_cos();
        let cam_x = self.camera.target[0] + self.camera.distance * cos_e * sin_a;
        let cam_y = self.camera.target[1] + self.camera.distance * sin_e;
        let cam_z = self.camera.target[2] + self.camera.distance * cos_e * cos_a;

        // Forward vector from camera to target
        let fx = self.camera.target[0] - cam_x;
        let fy = self.camera.target[1] - cam_y;
        let fz = self.camera.target[2] - cam_z;
        let fl = (fx * fx + fy * fy + fz * fz).sqrt().max(1e-5);
        let (fx, fy, fz) = (fx / fl, fy / fl, fz / fl);

        // Right = normalize(cross(forward, up(0,1,0)))
        let rx = -fz;
        let rz = fx;
        let rl = (rx * rx + rz * rz).sqrt().max(1e-5);
        let (rx, rz) = (rx / rl, rz / rl);

        // Camera Up = cross(right, forward)
        let ux = -rz * fy;
        let uy = rz * fx - rx * fz;
        let uz = rx * fy;

        let dx = world[0] - cam_x;
        let dy = world[1] - cam_y;
        let dz = world[2] - cam_z;

        let depth = dx * fx + dy * fy + dz * fz;
        if depth <= 20.0 {
            return None;
        }
        let px = dx * rx + dz * rz;
        let py = dx * ux + dy * uy + dz * uz;
        let fov_scale = viewport[3].min(viewport[2]) * 1.15;
        let sx = viewport[0] + viewport[2] * 0.5 + (px / depth) * fov_scale;
        let sy = viewport[1] + viewport[3] * 0.5 - (py / depth) * fov_scale;
        Some([sx, sy, depth, (fov_scale / depth).clamp(0.15, 4.0)])
    }

    /// Zero-allocation scene projection: computes camera basis once and populates `star_screen` and
    /// depth-sorted `proj_items` (back-to-front) without heap allocations in steady state.
    pub fn project_scene(&mut self, viewport: [f32; 4]) {
        let (sin_a, cos_a) = self.camera.azim.sin_cos();
        let (sin_e, cos_e) = self.camera.elev.sin_cos();
        let cam_x = self.camera.target[0] + self.camera.distance * cos_e * sin_a;
        let cam_y = self.camera.target[1] + self.camera.distance * sin_e;
        let cam_z = self.camera.target[2] + self.camera.distance * cos_e * cos_a;

        let fx = self.camera.target[0] - cam_x;
        let fy = self.camera.target[1] - cam_y;
        let fz = self.camera.target[2] - cam_z;
        let fl = (fx * fx + fy * fy + fz * fz).sqrt().max(1e-5);
        let (fx, fy, fz) = (fx / fl, fy / fl, fz / fl);

        let rx = -fz;
        let rz = fx;
        let rl = (rx * rx + rz * rz).sqrt().max(1e-5);
        let (rx, rz) = (rx / rl, rz / rl);

        let ux = -rz * fy;
        let uy = rz * fx - rx * fz;
        let uz = rx * fy;

        let cx = viewport[0] + viewport[2] * 0.5;
        let cy = viewport[1] + viewport[3] * 0.5;
        let fov_scale = viewport[3].min(viewport[2]) * 1.15;
        let min_x = viewport[0] - 40.0;
        let max_x = viewport[0] + viewport[2] + 40.0;
        let min_y = viewport[1] - 40.0;
        let max_y = viewport[1] + viewport[3] + 40.0;

        self.proj_items.clear();
        self.star_screen.resize(self.stars.len(), None);
        for s in &mut self.star_screen {
            *s = None;
        }

        let t_form = ease_in_out_cubic(self.form_t);
        let s_intro = self.intro_t;
        let cc = self.clusters.len().max(1);
        let form_now = self.formation;
        let form_prev = self.prev_formation;

        let resolve_pt = |idx: usize, total: usize, cl: usize, birth: f32, u: [f32; 3], b: [f32; 3]| -> [f32; 3] {
            let dst = Self::formation_pos(form_now, idx, total, cl, cc, birth, u, b);
            if t_form >= 0.999 || form_prev == form_now {
                [dst[0] * s_intro, dst[1] * s_intro, dst[2] * s_intro]
            } else {
                let src = Self::formation_pos(form_prev, idx, total, cl, cc, birth, u, b);
                [
                    (src[0] + (dst[0] - src[0]) * t_form) * s_intro,
                    (src[1] + (dst[1] - src[1]) * t_form) * s_intro,
                    (src[2] + (dst[2] - src[2]) * t_form) * s_intro,
                ]
            }
        };

        let dust_total = self.dust.len().max(1);
        for (i, d) in self.dust.iter().enumerate() {
            if d.birth_norm > self.grow_t {
                continue;
            }
            let w = resolve_pt(i, dust_total, d.cluster, d.birth_norm, d.pos_universe, d.pos_brain);
            let dx = w[0] - cam_x;
            let dy = w[1] - cam_y;
            let dz = w[2] - cam_z;
            let depth = dx * fx + dy * fy + dz * fz;
            if depth <= 20.0 {
                continue;
            }
            let px = dx * rx + dz * rz;
            let py = dx * ux + dy * uy + dz * uz;
            let sx = cx + (px / depth) * fov_scale;
            let sy = cy - (py / depth) * fov_scale;
            if sx < min_x || sx > max_x || sy < min_y || sy > max_y {
                continue;
            }
            self.proj_items.push(ProjectedItem {
                depth,
                sx,
                sy,
                scale: (fov_scale / depth).clamp(0.15, 4.0),
                is_star: false,
                index: i,
            });
        }

        let star_total = self.stars.len().max(1);
        for (i, s) in self.stars.iter().enumerate() {
            if s.birth_norm > self.grow_t {
                continue;
            }
            let w = resolve_pt(i, star_total, s.cluster, s.birth_norm, s.pos_universe, s.pos_brain);
            let dx = w[0] - cam_x;
            let dy = w[1] - cam_y;
            let dz = w[2] - cam_z;
            let depth = dx * fx + dy * fy + dz * fz;
            if depth <= 20.0 {
                continue;
            }
            let px = dx * rx + dz * rz;
            let py = dx * ux + dy * uy + dz * uz;
            let sx = cx + (px / depth) * fov_scale;
            let sy = cy - (py / depth) * fov_scale;
            let sc = (fov_scale / depth).clamp(0.15, 4.0);
            self.star_screen[i] = Some([sx, sy, depth, sc]);
            if sx < min_x || sx > max_x || sy < min_y || sy > max_y {
                continue;
            }
            self.proj_items.push(ProjectedItem {
                depth,
                sx,
                sy,
                scale: sc,
                is_star: true,
                index: i,
            });
        }

        self.proj_items.sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth));
    }

    /// Render the Record Studio sequence into anti-aliased RGBA PNG frames using `rayon` and optionally
    /// mux to MP4 when `ffmpeg` is available on `PATH`.
    pub fn export_record_sequence(
        &self,
        out_dir: &Path,
        fps: u32,
        scale_div: u32,
    ) -> Result<RecordExportResult, String> {
        use rayon::prelude::*;

        std::fs::create_dir_all(out_dir).map_err(|e| format!("create_dir_all: {e}"))?;
        let (full_w, full_h) = self.record.format.dims();
        let div = scale_div.max(1);
        let w = (full_w / div).max(120);
        let h = (full_h / div).max(120);
        let fps = fps.clamp(12, 60);
        let total_frames = ((self.record.seconds as u32).max(1) * fps) as usize;

        const PAL: [[u8; 3]; 10] = [
            [78, 224, 198],
            [255, 134, 92],
            [194, 132, 255],
            [104, 178, 255],
            [246, 196, 98],
            [255, 108, 132],
            [136, 232, 138],
            [154, 142, 255],
            [96, 214, 246],
            [214, 224, 232],
        ];

        (0..total_frames).into_par_iter().try_for_each(|frame_idx| -> Result<(), String> {
            let mut sim = CortexEngine {
                mode: self.mode,
                morph_t: self.morph_t,
                morph_target: self.morph_target,
                intro_t: self.intro_t,
                grow_t: self.grow_t,
                camera: self.camera,
                target_camera: None,
                rot_vel_azim: 0.0,
                rot_vel_elev: 0.0,
                auto_rotate: false,
                selected_star: None,
                hovered_star: None,
                isolated_cluster: self.isolated_cluster,
                spotlight_open: false,
                spotlight_query: String::new(),
                spotlight_cursor: 0,
                pinned_titles: Vec::new(),
                clusters: self.clusters.clone(),
                stars: self.stars.clone(),
                dust: self.dust.clone(),
                links: self.links.clone(),
                record: self.record.clone(),
                source_sig: self.source_sig,
                scratch_order: Vec::new(),
                proj_items: Vec::with_capacity(self.stars.len() + self.dust.len()),
                star_screen: Vec::with_capacity(self.stars.len()),
                ..Default::default()
            };
            let t = if total_frames <= 1 {
                1.0
            } else {
                frame_idx as f32 / (total_frames - 1) as f32
            };
            sim.apply_record_frame(t);
            sim.project_scene([0.0, 0.0, w as f32, h as f32]);

            let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
            for px in buf.chunks_exact_mut(4) {
                px[0] = 7;
                px[1] = 10;
                px[2] = 16;
                px[3] = 255;
            }

            let add_blend = |buf: &mut [u8], x: i32, y: i32, col: [u8; 3], a: f32| {
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    return;
                }
                let off = ((y as usize) * (w as usize) + (x as usize)) * 4;
                let a = a.clamp(0.0, 1.0);
                buf[off] = (buf[off] as f32 + col[0] as f32 * a).min(255.0) as u8;
                buf[off + 1] = (buf[off + 1] as f32 + col[1] as f32 * a).min(255.0) as u8;
                buf[off + 2] = (buf[off + 2] as f32 + col[2] as f32 * a).min(255.0) as u8;
            };

            let draw_disc = |buf: &mut [u8], cx: f32, cy: f32, rad: f32, col: [u8; 3], alpha: f32| {
                let r_i = rad.ceil() as i32;
                let ix = cx.round() as i32;
                let iy = cy.round() as i32;
                let r2 = (rad * rad).max(0.25);
                for dy in -r_i..=r_i {
                    for dx in -r_i..=r_i {
                        let d2 = (dx * dx + dy * dy) as f32;
                        if d2 <= r2 {
                            let falloff = (1.0 - d2 / r2).powf(0.8);
                            add_blend(buf, ix + dx, iy + dy, col, alpha * falloff);
                        }
                    }
                }
            };

            for item in &sim.proj_items {
                let cluster = if item.is_star {
                    sim.stars[item.index].cluster
                } else {
                    sim.dust[item.index].cluster
                };
                let cidx = sim.clusters.get(cluster).map(|c| c.color_idx).unwrap_or(0) as usize;
                let col = PAL[cidx % PAL.len()];
                let depth_alpha = (1.0 - (item.depth - 140.0) / 980.0).clamp(0.20, 1.0);
                if item.is_star {
                    let s = &sim.stars[item.index];
                    let r = (s.size * item.scale * 0.65).clamp(1.2, 6.0);
                    draw_disc(&mut buf, item.sx, item.sy, r * 2.1, col, depth_alpha * 0.22);
                    draw_disc(&mut buf, item.sx, item.sy, r, [242, 248, 255], depth_alpha * 0.90);
                } else {
                    let d = &sim.dust[item.index];
                    let r = (d.size * item.scale * 0.45).clamp(0.8, 2.5);
                    draw_disc(&mut buf, item.sx, item.sy, r, col, depth_alpha * 0.35);
                }
            }

            let file_path = out_dir.join(format!("frame_{frame_idx:04}.png"));
            let img = image::RgbaImage::from_raw(w, h, buf)
                .ok_or_else(|| "failed to build RgbaImage".to_owned())?;
            img.save(&file_path).map_err(|e| format!("save {}: {e}", file_path.display()))
        })?;

        let mp4_out = out_dir.join("notesys_cortex.mp4");
        let pattern = out_dir.join("frame_%04d.png");
        let mp4_path = match std::process::Command::new("ffmpeg")
            .args([
                "-y",
                "-framerate",
                &fps.to_string(),
                "-i",
                &pattern.to_string_lossy(),
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                &mp4_out.to_string_lossy(),
            ])
            .output()
        {
            Ok(out) if out.status.success() && mp4_out.exists() => Some(mp4_out),
            _ => None,
        };

        Ok(RecordExportResult {
            output_dir: out_dir.to_path_buf(),
            frame_count: total_frames,
            mp4_path,
        })
    }
}

// ================================================================================================
// 2. AstroCortex Daily Journal & Mood Analytics
// ================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum JournalPeriod {
    Morning,
    Evening,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalCheckIn {
    pub date: String, // YYYY-MM-DD
    pub period: JournalPeriod,
    pub mood: f32, // 0.0 (heavy day) .. 1.0 (bright day)
    pub emotions: Vec<String>,
    pub impacts: Vec<String>,
    pub note: String,
}

pub const JOURNAL_EMOTIONS: &[&str] = &[
    "Grateful", "Calm", "Focused", "Hopeful", "Motivated", "Happy", "Proud",
    "Content", "Inspired", "Loved", "Tired", "Stressed",
];

pub const JOURNAL_IMPACTS: &[&str] = &[
    "Health", "Fitness", "Self-care", "Hobbies", "Identity", "Spirituality",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JournalStore {
    pub entries: Vec<JournalCheckIn>,
    pub active_date: String,
    pub active_period: JournalPeriod,
    #[serde(default)]
    pub day_offset: i32,
}

const DAILY_QUOTES: &[(&str, &str)] = &[
    ("While we wait for life, life passes.", "Seneca"),
    ("You have power over your mind — not outside events.", "Marcus Aurelius"),
    ("Simplicity is about subtracting the obvious and adding the meaningful.", "John Maeda"),
    ("What we pay attention to becomes our world.", "William James"),
    ("Small daily improvements over time lead to stunning results.", "Robin Sharma"),
    ("Write it down so your mind can be free to think.", "David Allen"),
    ("Clarity precedes mastery.", "Robin Sharma"),
];

impl Default for JournalStore {
    fn default() -> Self {
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        Self {
            entries: vec![
                JournalCheckIn {
                    date: (chrono::Local::now() - chrono::Duration::days(7)).format("%Y-%m-%d").to_string(),
                    period: JournalPeriod::Morning,
                    mood: 0.78,
                    emotions: vec!["Focused".into(), "Grateful".into()],
                    impacts: vec!["Health".into(), "Self-care".into()],
                    note: "Training and an early night.".into(),
                },
            ],
            active_date: today,
            active_period: JournalPeriod::Morning,
            day_offset: 0,
        }
    }
}

impl JournalStore {
    pub fn shift_day(&mut self, delta: i32) {
        self.day_offset = (self.day_offset + delta).clamp(-3650, 365);
        let d = chrono::Local::now() + chrono::Duration::days(self.day_offset as i64);
        self.active_date = d.format("%Y-%m-%d").to_string();
    }

    pub fn select_today(&mut self) {
        self.day_offset = 0;
        self.active_date = chrono::Local::now().format("%Y-%m-%d").to_string();
    }

    pub fn daily_quote(&self) -> (&'static str, &'static str) {
        let idx = (self.day_offset.unsigned_abs() as usize
            + self.active_date.bytes().map(|b| b as usize).sum::<usize>())
            % DAILY_QUOTES.len();
        DAILY_QUOTES[idx]
    }

    pub fn one_week_ago(&self) -> Option<&JournalCheckIn> {
        let base = chrono::NaiveDate::parse_from_str(&self.active_date, "%Y-%m-%d")
            .unwrap_or_else(|_| chrono::Local::now().date_naive());
        let target = (base - chrono::Duration::days(7)).format("%Y-%m-%d").to_string();
        self.entries
            .iter()
            .find(|e| e.date == target && e.period == self.active_period)
            .or_else(|| self.entries.iter().find(|e| e.date == target))
    }

    pub fn current_or_insert_mut(&mut self) -> &mut JournalCheckIn {
        let date = self.active_date.clone();
        let period = self.active_period;
        if let Some(pos) = self.entries.iter().position(|e| e.date == date && e.period == period) {
            return &mut self.entries[pos];
        }
        self.entries.push(JournalCheckIn {
            date,
            period,
            mood: 0.55,
            emotions: Vec::new(),
            impacts: Vec::new(),
            note: String::new(),
        });
        let last = self.entries.len() - 1;
        &mut self.entries[last]
    }

    pub fn streak_days(&self) -> usize {
        let mut dates: Vec<&str> = self.entries.iter().map(|e| e.date.as_str()).collect();
        dates.sort_unstable();
        dates.dedup();
        dates.len()
    }

    pub fn most_felt(&self) -> Vec<(String, usize)> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for e in &self.entries {
            for em in &e.emotions {
                *counts.entry(em.clone()).or_insert(0) += 1;
            }
        }
        let mut out: Vec<(String, usize)> = counts.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.truncate(4);
        out
    }

    pub fn last_30_moods(&self) -> Vec<f32> {
        let mut out: Vec<f32> = self.entries.iter().rev().take(30).map(|e| e.mood.clamp(0.0, 1.0)).collect();
        out.reverse();
        if out.is_empty() {
            out.push(0.5);
        }
        out
    }

    pub fn save_to(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }
}

// ================================================================================================
// 3. AFFiNE BlockSuite Dual Page / Edgeless Canvas + Frames + Connectors + Brush + Mindmap
// ================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgelessViewMode {
    Page,
    Edgeless,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShapeKind {
    Rect,
    RoundedRect,
    Ellipse,
    Diamond,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum EdgelessBlockKind {
    #[default]
    Note,
    Sticky,
    Shape(ShapeKind),
    Callout,
    Code,
    Checklist,
    Bookmark,
    Table,
    Latex,
    Divider,
}

impl EdgelessBlockKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Sticky => "Sticky",
            Self::Shape(ShapeKind::Rect) => "Rect",
            Self::Shape(ShapeKind::RoundedRect) => "Card",
            Self::Shape(ShapeKind::Ellipse) => "Ellipse",
            Self::Shape(ShapeKind::Diamond) => "Diamond",
            Self::Shape(ShapeKind::Triangle) => "Triangle",
            Self::Callout => "Callout",
            Self::Code => "Code",
            Self::Checklist => "Checklist",
            Self::Bookmark => "Bookmark",
            Self::Table => "Table",
            Self::Latex => "LaTeX",
            Self::Divider => "Divider",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ConnectorStyle {
    Straight,
    Orthogonal,
    #[default]
    Curved,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EdgelessConnector {
    pub id: u64,
    pub from_id: u64,
    pub to_id: u64,
    pub style: ConnectorStyle,
    pub arrow_end: bool,
    pub label: String,
    pub color_idx: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EdgelessStroke {
    pub id: u64,
    pub points: Vec<[f32; 2]>,
    pub width: f32,
    pub color_idx: u8,
    pub highlighter: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum EdgelessTool {
    #[default]
    Select,
    Hand,
    Note,
    Sticky,
    Shape,
    Frame,
    Connector,
    Brush,
    Highlighter,
    Mindmap,
}

impl EdgelessTool {
    pub const ALL: &[Self] = &[
        Self::Select,
        Self::Hand,
        Self::Note,
        Self::Sticky,
        Self::Shape,
        Self::Frame,
        Self::Connector,
        Self::Brush,
        Self::Highlighter,
        Self::Mindmap,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Hand => "Hand",
            Self::Note => "Note",
            Self::Sticky => "Sticky",
            Self::Shape => "Shape",
            Self::Frame => "Frame",
            Self::Connector => "Connect",
            Self::Brush => "Brush",
            Self::Highlighter => "Highlight",
            Self::Mindmap => "Mindmap",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum MindmapLayout {
    #[default]
    Right,
    Left,
    Balance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EdgelessBlock {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub show_in_page: bool,
    pub show_in_edgeless: bool,
    pub frame_id: Option<u64>,
    pub color_idx: u8,
    #[serde(default)]
    pub kind: EdgelessBlockKind,
    #[serde(default)]
    pub checklist: Vec<(String, bool)>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub linked_notebook: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EdgelessFrame {
    pub id: u64,
    pub title: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub order: usize,
    #[serde(default)]
    pub color_idx: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MindmapNode {
    pub id: u64,
    pub parent: Option<u64>,
    pub label: String,
    pub x: f32,
    pub y: f32,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub color_idx: u8,
}

#[derive(Clone, Debug)]
pub struct EdgelessSnapshot {
    pub frames: Vec<EdgelessFrame>,
    pub blocks: Vec<EdgelessBlock>,
    pub connectors: Vec<EdgelessConnector>,
    pub strokes: Vec<EdgelessStroke>,
    pub mindmap: Vec<MindmapNode>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EdgelessWorkspace {
    pub mode: EdgelessViewMode,
    pub pan: [f32; 2],
    pub zoom: f32,
    pub next_id: u64,
    pub frames: Vec<EdgelessFrame>,
    pub blocks: Vec<EdgelessBlock>,
    #[serde(default)]
    pub connectors: Vec<EdgelessConnector>,
    #[serde(default)]
    pub strokes: Vec<EdgelessStroke>,
    pub mindmap: Vec<MindmapNode>,
    #[serde(default)]
    pub mindmap_layout: MindmapLayout,
    #[serde(default = "default_true")]
    pub snap_to_grid: bool,
    #[serde(skip)]
    pub tool: EdgelessTool,
    #[serde(skip)]
    pub active_shape: Option<ShapeKind>,
    #[serde(skip)]
    pub selected_ids: Vec<u64>,
    #[serde(skip)]
    pub selected_mindmap_id: Option<u64>,
    #[serde(skip)]
    pub pending_connector_from: Option<u64>,
    #[serde(skip)]
    pub present_frame_idx: Option<usize>,
    #[serde(skip)]
    pub target_pan: Option<[f32; 2]>,
    #[serde(skip)]
    pub target_zoom: Option<f32>,
    #[serde(skip)]
    pub undo_stack: Vec<EdgelessSnapshot>,
    #[serde(skip)]
    pub redo_stack: Vec<EdgelessSnapshot>,
}

fn default_true() -> bool {
    true
}

impl Default for EdgelessWorkspace {
    fn default() -> Self {
        let mut ws = Self {
            mode: EdgelessViewMode::Edgeless,
            pan: [0.0, 0.0],
            zoom: 1.0,
            next_id: 20,
            frames: vec![
                EdgelessFrame { id: 1, title: "01 · Core Thesis".into(), x: 40.0, y: 40.0, w: 320.0, h: 270.0, order: 0, color_idx: 0 },
                EdgelessFrame { id: 2, title: "02 · Synthesis & Mindmap".into(), x: 400.0, y: 40.0, w: 340.0, h: 270.0, order: 1, color_idx: 2 },
            ],
            blocks: vec![
                EdgelessBlock {
                    id: 3,
                    title: "Dual Page ↔ Edgeless".into(),
                    body: "Every block lives in one tree and renders in both linear Page Mode and infinite Edgeless Mode.".into(),
                    x: 56.0,
                    y: 88.0,
                    w: 288.0,
                    h: 112.0,
                    show_in_page: true,
                    show_in_edgeless: true,
                    frame_id: Some(1),
                    color_idx: 0,
                    kind: EdgelessBlockKind::Note,
                    checklist: Vec::new(),
                    tags: vec!["architecture".into()],
                    collapsed: false,
                    linked_notebook: None,
                },
                EdgelessBlock {
                    id: 4,
                    title: "Spatial Frames".into(),
                    body: "Frames group whiteboard cards into ordered presentation slides without leaving the canvas.".into(),
                    x: 416.0,
                    y: 88.0,
                    w: 300.0,
                    h: 112.0,
                    show_in_page: true,
                    show_in_edgeless: true,
                    frame_id: Some(2),
                    color_idx: 1,
                    kind: EdgelessBlockKind::Callout,
                    checklist: Vec::new(),
                    tags: vec!["canvas".into()],
                    collapsed: false,
                    linked_notebook: None,
                },
            ],
            connectors: vec![EdgelessConnector {
                id: 9,
                from_id: 3,
                to_id: 4,
                style: ConnectorStyle::Curved,
                arrow_end: true,
                label: "links".into(),
                color_idx: 3,
            }],
            strokes: Vec::new(),
            mindmap: vec![
                MindmapNode { id: 5, parent: None, label: "Knowledge 3.0".into(), x: 160.0, y: 390.0, collapsed: false, color_idx: 0 },
                MindmapNode { id: 6, parent: Some(5), label: "AstroCortex 3D".into(), x: 380.0, y: 340.0, collapsed: false, color_idx: 1 },
                MindmapNode { id: 7, parent: Some(5), label: "Spatial Canvas".into(), x: 380.0, y: 390.0, collapsed: false, color_idx: 2 },
                MindmapNode { id: 8, parent: Some(5), label: "Tile Boards".into(), x: 380.0, y: 440.0, collapsed: false, color_idx: 3 },
            ],
            mindmap_layout: MindmapLayout::Right,
            snap_to_grid: true,
            tool: EdgelessTool::Select,
            active_shape: Some(ShapeKind::RoundedRect),
            selected_ids: Vec::new(),
            selected_mindmap_id: Some(5),
            pending_connector_from: None,
            present_frame_idx: None,
            target_pan: None,
            target_zoom: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        };
        ws.layout_mindmap();
        ws
    }
}

impl EdgelessWorkspace {
    pub fn push_undo(&mut self) {
        if self.undo_stack.len() >= 64 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(EdgelessSnapshot {
            frames: self.frames.clone(),
            blocks: self.blocks.clone(),
            connectors: self.connectors.clone(),
            strokes: self.strokes.clone(),
            mindmap: self.mindmap.clone(),
        });
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else { return false };
        self.redo_stack.push(EdgelessSnapshot {
            frames: std::mem::replace(&mut self.frames, prev.frames),
            blocks: std::mem::replace(&mut self.blocks, prev.blocks),
            connectors: std::mem::replace(&mut self.connectors, prev.connectors),
            strokes: std::mem::replace(&mut self.strokes, prev.strokes),
            mindmap: std::mem::replace(&mut self.mindmap, prev.mindmap),
        });
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else { return false };
        self.undo_stack.push(EdgelessSnapshot {
            frames: std::mem::replace(&mut self.frames, next.frames),
            blocks: std::mem::replace(&mut self.blocks, next.blocks),
            connectors: std::mem::replace(&mut self.connectors, next.connectors),
            strokes: std::mem::replace(&mut self.strokes, next.strokes),
            mindmap: std::mem::replace(&mut self.mindmap, next.mindmap),
        });
        true
    }

    pub fn step_camera(&mut self, dt: f32, reduced_motion: bool) -> bool {
        let mut moving = false;
        let alpha = if reduced_motion { 1.0 } else { (dt.clamp(0.0, 0.05) * 10.0).min(1.0) };
        if let Some(tp) = self.target_pan {
            self.pan[0] += (tp[0] - self.pan[0]) * alpha;
            self.pan[1] += (tp[1] - self.pan[1]) * alpha;
            if (tp[0] - self.pan[0]).abs() < 0.5 && (tp[1] - self.pan[1]).abs() < 0.5 {
                self.pan = tp;
                self.target_pan = None;
            } else {
                moving = true;
            }
        }
        if let Some(tz) = self.target_zoom {
            self.zoom += (tz - self.zoom) * alpha;
            if (tz - self.zoom).abs() < 0.002 {
                self.zoom = tz;
                self.target_zoom = None;
            } else {
                moving = true;
            }
        }
        moving
    }

    pub fn zoom_at(&mut self, factor: f32, screen_pt: [f32; 2], viewport_origin: [f32; 2]) {
        let old_zoom = self.zoom.max(0.15);
        let new_zoom = (old_zoom * factor).clamp(0.25, 3.0);
        let wx = (screen_pt[0] - viewport_origin[0] - self.pan[0]) / old_zoom;
        let wy = (screen_pt[1] - viewport_origin[1] - self.pan[1]) / old_zoom;
        self.zoom = new_zoom;
        self.pan[0] = screen_pt[0] - viewport_origin[0] - wx * new_zoom;
        self.pan[1] = screen_pt[1] - viewport_origin[1] - wy * new_zoom;
        self.target_pan = None;
        self.target_zoom = None;
    }

    pub fn move_frame_with_children(&mut self, frame_id: u64, dx: f32, dy: f32) {
        let Some(fi) = self.frames.iter().position(|f| f.id == frame_id) else { return };
        let fx0 = self.frames[fi].x;
        let fy0 = self.frames[fi].y;
        let fx1 = fx0 + self.frames[fi].w;
        let fy1 = fy0 + self.frames[fi].h;
        self.frames[fi].x += dx;
        self.frames[fi].y += dy;
        for b in &mut self.blocks {
            let cx = b.x + b.w * 0.5;
            let cy = b.y + b.h * 0.5;
            if b.frame_id == Some(frame_id) || (cx >= fx0 && cx <= fx1 && cy >= fy0 && cy <= fy1) {
                b.frame_id = Some(frame_id);
                b.x += dx;
                b.y += dy;
            }
        }
    }

    pub fn present_step(&mut self, delta: isize, viewport_size: [f32; 2]) -> Option<usize> {
        if self.frames.is_empty() {
            self.present_frame_idx = None;
            return None;
        }
        let len = self.frames.len() as isize;
        let cur = self.present_frame_idx.unwrap_or(0) as isize;
        let next = (cur + delta).rem_euclid(len) as usize;
        self.present_frame_idx = Some(next);
        let f = &self.frames[next];
        let fit_w = (viewport_size[0] * 0.78) / f.w.max(120.0);
        let fit_h = (viewport_size[1] * 0.72) / f.h.max(120.0);
        let z = fit_w.min(fit_h).clamp(0.4, 2.2);
        let cx = f.x + f.w * 0.5;
        let cy = f.y + f.h * 0.5;
        self.target_zoom = Some(z);
        self.target_pan = Some([viewport_size[0] * 0.5 - cx * z, viewport_size[1] * 0.5 - cy * z]);
        Some(next)
    }

    pub fn add_connector(&mut self, from_id: u64, to_id: u64, style: ConnectorStyle) -> Option<u64> {
        if from_id == to_id {
            return None;
        }
        self.push_undo();
        let id = self.next_id;
        self.next_id += 1;
        self.connectors.push(EdgelessConnector {
            id,
            from_id,
            to_id,
            style,
            arrow_end: true,
            label: String::new(),
            color_idx: (id % 6) as u8,
        });
        Some(id)
    }

    pub fn add_frame(&mut self, title: String, x: f32, y: f32) -> u64 {
        self.push_undo();
        let id = self.next_id;
        self.next_id += 1;
        let order = self.frames.len();
        self.frames.push(EdgelessFrame {
            id,
            title,
            x,
            y,
            w: 340.0,
            h: 260.0,
            order,
            color_idx: (id % 6) as u8,
        });
        id
    }

    pub fn add_mindmap_child(&mut self, parent_id: u64, label: String) -> u64 {
        self.push_undo();
        let id = self.next_id;
        self.next_id += 1;
        if let Some(p) = self.mindmap.iter_mut().find(|n| n.id == parent_id) {
            p.collapsed = false;
        }
        self.mindmap.push(MindmapNode {
            id,
            parent: Some(parent_id),
            label,
            x: 0.0,
            y: 0.0,
            collapsed: false,
            color_idx: (id % 6) as u8,
        });
        self.selected_mindmap_id = Some(id);
        self.layout_mindmap();
        id
    }

    pub fn add_mindmap_sibling(&mut self, node_id: u64, label: String) -> u64 {
        let parent = self.mindmap.iter().find(|n| n.id == node_id).and_then(|n| n.parent);
        match parent {
            Some(pid) => self.add_mindmap_child(pid, label),
            None => self.add_mindmap_child(node_id, label),
        }
    }

    pub fn toggle_mindmap_collapse(&mut self, node_id: u64) {
        if let Some(n) = self.mindmap.iter_mut().find(|n| n.id == node_id) {
            n.collapsed = !n.collapsed;
        }
    }

    pub fn delete_mindmap_subtree(&mut self, node_id: u64) {
        if self.mindmap.iter().any(|n| n.id == node_id && n.parent.is_none()) {
            return; // Keep root
        }
        self.push_undo();
        let mut to_remove = vec![node_id];
        let mut cursor = 0;
        while cursor < to_remove.len() {
            let cur = to_remove[cursor];
            cursor += 1;
            for n in &self.mindmap {
                if n.parent == Some(cur) {
                    to_remove.push(n.id);
                }
            }
        }
        self.mindmap.retain(|n| !to_remove.contains(&n.id));
        self.layout_mindmap();
    }

    pub fn is_mindmap_node_visible(&self, node_id: u64) -> bool {
        let mut cur = self.mindmap.iter().find(|n| n.id == node_id).and_then(|n| n.parent);
        let mut guard = 0;
        while let Some(pid) = cur {
            guard += 1;
            if guard > 128 {
                break;
            }
            if let Some(p) = self.mindmap.iter().find(|n| n.id == pid) {
                if p.collapsed {
                    return false;
                }
                cur = p.parent;
            } else {
                break;
            }
        }
        true
    }

    pub fn layout_mindmap(&mut self) {
        let roots: Vec<u64> = self.mindmap.iter().filter(|n| n.parent.is_none()).map(|n| n.id).collect();
        for rid in roots {
            let Some((rx, ry)) = self.mindmap.iter().find(|n| n.id == rid).map(|n| (n.x, n.y)) else {
                continue;
            };
            self.layout_subtree(rid, rx, ry, self.mindmap_layout);
        }
    }

    fn subtree_height(&self, id: u64) -> f32 {
        let node = self.mindmap.iter().find(|n| n.id == id);
        if node.is_some_and(|n| n.collapsed) {
            return 48.0;
        }
        let children: Vec<u64> = self.mindmap.iter().filter(|n| n.parent == Some(id)).map(|n| n.id).collect();
        if children.is_empty() {
            48.0
        } else {
            children.iter().map(|&c| self.subtree_height(c)).sum::<f32>().max(48.0)
        }
    }

    fn layout_subtree(&mut self, parent_id: u64, px: f32, py: f32, layout: MindmapLayout) {
        let is_collapsed = self.mindmap.iter().find(|n| n.id == parent_id).is_some_and(|n| n.collapsed);
        if is_collapsed {
            return;
        }
        let children: Vec<u64> = self.mindmap.iter().filter(|n| n.parent == Some(parent_id)).map(|n| n.id).collect();
        if children.is_empty() {
            return;
        }

        let is_root = self.mindmap.iter().find(|n| n.id == parent_id).is_some_and(|n| n.parent.is_none());
        if layout == MindmapLayout::Balance && is_root && children.len() > 1 {
            let mid = children.len().div_ceil(2);
            self.layout_branch(&children[..mid], px, py, 1.0, MindmapLayout::Right);
            self.layout_branch(&children[mid..], px, py, -1.0, MindmapLayout::Left);
        } else {
            let dir = if layout == MindmapLayout::Left { -1.0 } else { 1.0 };
            self.layout_branch(&children, px, py, dir, layout);
        }
    }

    fn layout_branch(&mut self, children: &[u64], px: f32, py: f32, dir: f32, layout: MindmapLayout) {
        let heights: Vec<f32> = children.iter().map(|&c| self.subtree_height(c)).collect();
        let total_h: f32 = heights.iter().sum();
        let mut cursor_y = py - total_h * 0.5;
        for (i, &cid) in children.iter().enumerate() {
            let h = heights[i];
            let cy = cursor_y + h * 0.5;
            let cx = px + dir * 210.0;
            if let Some(n) = self.mindmap.iter_mut().find(|n| n.id == cid) {
                n.x = cx;
                n.y = cy;
            }
            self.layout_subtree(cid, cx, cy, layout);
            cursor_y += h;
        }
    }

    pub fn add_block(&mut self, title: String, body: String) -> u64 {
        self.add_block_kind(title, body, EdgelessBlockKind::Note, None)
    }

    pub fn add_block_kind(
        &mut self,
        title: String,
        body: String,
        kind: EdgelessBlockKind,
        pos: Option<[f32; 2]>,
    ) -> u64 {
        self.push_undo();
        let id = self.next_id;
        self.next_id += 1;
        let offset = (self.blocks.len() % 5) as f32 * 28.0;
        let [x, y] = pos.unwrap_or([80.0 + offset, 120.0 + offset]);
        let (w, h) = match kind {
            EdgelessBlockKind::Sticky => (220.0, 180.0),
            EdgelessBlockKind::Shape(_) => (180.0, 120.0),
            EdgelessBlockKind::Divider => (320.0, 44.0),
            _ => (280.0, 130.0),
        };
        let checklist = if kind == EdgelessBlockKind::Checklist {
            vec![("First task".into(), false), ("Follow up".into(), false)]
        } else {
            Vec::new()
        };
        self.blocks.push(EdgelessBlock {
            id,
            title,
            body,
            x,
            y,
            w,
            h,
            show_in_page: true,
            show_in_edgeless: true,
            frame_id: None,
            color_idx: (id % 6) as u8,
            kind,
            checklist,
            tags: Vec::new(),
            collapsed: false,
            linked_notebook: None,
        });
        id
    }
}

// ================================================================================================
// 4. xTiles Visual Tile-Board Engine (Multi-Space, Weekly, Kanban, Quick Inbox)
// ================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TilePriority {
    Low,
    #[default]
    Medium,
    High,
}

impl TilePriority {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Normal",
            Self::High => "Urgent",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum KanbanStatus {
    #[default]
    Backlog,
    InProgress,
    Done,
}

impl KanbanStatus {
    pub const ALL: &[Self] = &[Self::Backlog, Self::InProgress, Self::Done];
    pub fn label(self) -> &'static str {
        match self {
            Self::Backlog => "Backlog",
            Self::InProgress => "In Progress",
            Self::Done => "Done",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TileViewMode {
    #[default]
    Board,
    Weekly,
    Kanban,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum TileItem {
    Text(String),
    Task { text: String, done: bool },
    Link { label: String, target: String },
    Progress { label: String, pct: f32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TileCard {
    pub id: u64,
    pub column: usize,
    pub title: String,
    pub color_idx: u8,
    pub collapsed: bool,
    pub items: Vec<TileItem>,
    #[serde(default)]
    pub priority: TilePriority,
    #[serde(default)]
    pub due_day: Option<u8>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub status: KanbanStatus,
    #[serde(default)]
    pub linked_notebook: Option<Uuid>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TileSpace {
    pub id: u64,
    pub name: String,
    pub columns: Vec<String>,
    pub cards: Vec<TileCard>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TileBoard {
    pub spaces: Vec<TileSpace>,
    pub active_space: usize,
    #[serde(default)]
    pub view_mode: TileViewMode,
    #[serde(default)]
    pub inbox: Vec<String>,
    #[serde(default)]
    pub next_id: u64,
    #[serde(skip)]
    pub search_query: String,
    #[serde(skip)]
    pub tag_filter: Option<String>,
}

impl Default for TileBoard {
    fn default() -> Self {
        Self {
            spaces: vec![
                TileSpace {
                    id: 1,
                    name: "Command Center".into(),
                    columns: vec!["Inbox & Capture".into(), "Active Projects".into(), "Research & Links".into()],
                    cards: vec![
                        TileCard {
                            id: 2,
                            column: 0,
                            title: "Quick Focus".into(),
                            color_idx: 0,
                            collapsed: false,
                            items: vec![
                                TileItem::Task { text: "Review Morning Journal check-in".into(), done: false },
                                TileItem::Task { text: "Organize Universe clusters".into(), done: true },
                            ],
                            priority: TilePriority::High,
                            due_day: Some(0),
                            tags: vec!["daily".into()],
                            pinned: true,
                            status: KanbanStatus::InProgress,
                            linked_notebook: None,
                        },
                        TileCard {
                            id: 3,
                            column: 1,
                            title: "NoteSys Knowledge 3.0".into(),
                            color_idx: 1,
                            collapsed: false,
                            items: vec![
                                TileItem::Text("Modular visual tiles + dual Page/Edgeless canvas + 3D Brain.".into()),
                                TileItem::Progress { label: "v0.5.0 Parity".into(), pct: 0.92 },
                                TileItem::Link { label: "Open Edgeless Canvas".into(), target: "edgeless".into() },
                            ],
                            priority: TilePriority::High,
                            due_day: Some(2),
                            tags: vec!["engineering".into()],
                            pinned: false,
                            status: KanbanStatus::InProgress,
                            linked_notebook: None,
                        },
                        TileCard {
                            id: 4,
                            column: 2,
                            title: "Reading Queue".into(),
                            color_idx: 2,
                            collapsed: false,
                            items: vec![
                                TileItem::Text("Local-first CRDTs & spatial hypertext".into()),
                            ],
                            priority: TilePriority::Low,
                            due_day: Some(4),
                            tags: vec!["research".into()],
                            pinned: false,
                            status: KanbanStatus::Backlog,
                            linked_notebook: None,
                        },
                    ],
                },
                TileSpace {
                    id: 5,
                    name: "Weekly Sprint".into(),
                    columns: vec!["Goals".into(), "Deep Work".into(), "Shipped".into()],
                    cards: Vec::new(),
                },
            ],
            active_space: 0,
            view_mode: TileViewMode::Board,
            inbox: vec!["Synthesize AstroCortex notes into weekly review".into()],
            next_id: 10,
            search_query: String::new(),
            tag_filter: None,
        }
    }
}

impl TileBoard {
    pub fn space(&self) -> &TileSpace {
        let idx = self.active_space.min(self.spaces.len().saturating_sub(1));
        &self.spaces[idx]
    }

    pub fn space_mut(&mut self) -> &mut TileSpace {
        let idx = self.active_space.min(self.spaces.len().saturating_sub(1));
        &mut self.spaces[idx]
    }

    pub fn add_space(&mut self, name: String) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.spaces.push(TileSpace {
            id,
            name,
            columns: vec!["To Do".into(), "Doing".into(), "Done".into()],
            cards: Vec::new(),
        });
        self.active_space = self.spaces.len() - 1;
        self.active_space
    }

    pub fn add_card(&mut self, column: usize, title: String) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let sp = self.space_mut();
        let col = column.min(sp.columns.len().saturating_sub(1));
        sp.cards.push(TileCard {
            id,
            column: col,
            title,
            color_idx: (id % 8) as u8,
            collapsed: false,
            items: vec![TileItem::Task { text: "New action item".into(), done: false }],
            priority: TilePriority::Medium,
            due_day: None,
            tags: Vec::new(),
            pinned: false,
            status: KanbanStatus::Backlog,
            linked_notebook: None,
        });
        id
    }

    pub fn move_card_col(&mut self, card_id: u64, delta: isize) {
        let sp = self.space_mut();
        let max_col = sp.columns.len().saturating_sub(1) as isize;
        if let Some(c) = sp.cards.iter_mut().find(|c| c.id == card_id) {
            c.column = (c.column as isize + delta).clamp(0, max_col) as usize;
        }
    }

    pub fn promote_inbox_item(&mut self, idx: usize, col: usize, due_day: Option<u8>) -> Option<u64> {
        if idx >= self.inbox.len() {
            return None;
        }
        let text = self.inbox.remove(idx);
        let id = self.next_id;
        self.next_id += 1;
        let sp = self.space_mut();
        let col = col.min(sp.columns.len().saturating_sub(1));
        sp.cards.push(TileCard {
            id,
            column: col,
            title: text,
            color_idx: (id % 8) as u8,
            collapsed: false,
            items: vec![TileItem::Task { text: "Complete captured task".into(), done: false }],
            priority: TilePriority::Medium,
            due_day,
            tags: vec!["inbox".into()],
            pinned: false,
            status: KanbanStatus::Backlog,
            linked_notebook: None,
        });
        Some(id)
    }

    pub fn card_task_progress(card: &TileCard) -> (usize, usize) {
        let mut done = 0usize;
        let mut total = 0usize;
        for it in &card.items {
            if let TileItem::Task { done: d, .. } = it {
                total += 1;
                if *d {
                    done += 1;
                }
            }
        }
        (done, total)
    }
}

// ================================================================================================
// 5. Combined Knowledge 3.0 State & Atomic Persistence
// ================================================================================================

#[derive(Serialize, Deserialize)]
struct PersistedKnowledge3 {
    journal: JournalStore,
    edgeless: EdgelessWorkspace,
    tiles: TileBoard,
}

#[derive(Default)]
pub struct Knowledge3State {
    pub cortex: CortexEngine,
    pub journal: JournalStore,
    pub edgeless: EdgelessWorkspace,
    pub tiles: TileBoard,
    pub search_query: String,
    pub journal_loaded: bool,
    pub loaded: bool,
    pub dirty: bool,
}

impl Knowledge3State {
    pub fn storage_path() -> Option<PathBuf> {
        dirs::data_local_dir().map(|d| d.join("NoteSys").join("knowledge3.json"))
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.journal_loaded = true;
        if let Some(path) = Self::storage_path() {
            let _ = self.load_from_path(&path);
        }
    }

    pub fn save_if_dirty(&mut self) {
        if !self.dirty {
            return;
        }
        if let Some(path) = Self::storage_path() && self.save_to_path(&path).is_ok() {
            self.dirty = false;
        }
    }

    pub fn save_to_path(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        let payload = PersistedKnowledge3 {
            journal: self.journal.clone(),
            edgeless: self.edgeless.clone(),
            tiles: self.tiles.clone(),
        };
        let json = serde_json::to_string_pretty(&payload).map_err(|e| format!("serialize: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("write tmp: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("rename: {e}"))?;
        Ok(())
    }

    pub fn load_from_path(&mut self, path: &Path) -> Result<(), String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
        let parsed: PersistedKnowledge3 = serde_json::from_str(&raw).map_err(|e| format!("parse: {e}"))?;
        self.journal = parsed.journal;
        self.edgeless = parsed.edgeless;
        self.tiles = parsed.tiles;
        self.edgeless.layout_mindmap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cortex_builds_galaxies_and_projects_inside_viewport() {
        let mut c = CortexEngine::default();
        assert!(!c.clusters.is_empty());
        assert!(!c.stars.is_empty());
        assert_eq!(c.dust.len(), 1400);
        c.set_mode(CortexViewMode::Brain, true);
        assert_eq!(c.morph_t, 1.0);
        let p = c.interpolated_pos(c.stars[0].pos_universe, c.stars[0].pos_brain);
        assert_eq!(p, c.stars[0].pos_brain);
        let proj = c.project([0.0, 0.0, 0.0], [0.0, 0.0, 800.0, 600.0]);
        assert!(proj.is_some());
        c.project_scene([0.0, 0.0, 800.0, 600.0]);
        assert!(!c.proj_items.is_empty());
        assert_eq!(c.star_screen.len(), c.stars.len());
    }

    #[test]
    fn cortex_fly_to_spotlight_connections_and_png_export() {
        let mut c = CortexEngine::default();
        let hits = c.spotlight_matches("Idea", 8);
        assert!(!hits.is_empty());
        c.fly_to_star(hits[0], true);
        assert_eq!(c.selected_star, Some(hits[0]));
        assert!(c.target_camera.is_none());
        let (out, inc) = c.star_connections(0);
        assert!(!out.is_empty() || !inc.is_empty());

        let tmp = tempfile::tempdir().unwrap();
        c.record.seconds = 1;
        let res = c.export_record_sequence(tmp.path(), 12, 8).unwrap();
        assert_eq!(res.frame_count, 12);
        assert!(tmp.path().join("frame_0000.png").exists());
        assert!(tmp.path().join("frame_0011.png").exists());
    }

    #[test]
    fn record_studio_big_bang_to_brain_completes_morph() {
        let mut c = CortexEngine::default();
        c.record.scene = RecordScene::BigBangToBrain;
        c.apply_record_frame(0.0);
        assert_eq!(c.morph_t, 0.0);
        c.apply_record_frame(1.0);
        assert!((c.morph_t - 1.0).abs() < 1e-4);
        assert!((c.intro_t - 1.0).abs() < 1e-4);
    }

    #[test]
    fn journal_tracks_streaks_most_felt_and_week_lookback() {
        let mut j = JournalStore::default();
        j.current_or_insert_mut().emotions.push("Focused".into());
        assert!(j.streak_days() >= 2);
        assert_eq!(j.most_felt()[0].0, "Focused");
        assert!(!j.last_30_moods().is_empty());
        assert!(j.one_week_ago().is_some());
        j.shift_day(-1);
        assert_eq!(j.day_offset, -1);
        j.select_today();
        assert_eq!(j.day_offset, 0);
    }

    #[test]
    fn edgeless_connectors_frames_mindmap_and_undo_work() {
        let mut ws = EdgelessWorkspace::default();
        let bid = ws.add_block("Test".into(), "Body".into());
        assert!(ws.blocks.iter().any(|b| b.id == bid));
        let conn = ws.add_connector(3, bid, ConnectorStyle::Orthogonal);
        assert!(conn.is_some());

        let before_x = ws.blocks.iter().find(|b| b.id == 3).unwrap().x;
        ws.move_frame_with_children(1, 50.0, 25.0);
        let after_x = ws.blocks.iter().find(|b| b.id == 3).unwrap().x;
        assert!((after_x - before_x - 50.0).abs() < 1e-3);

        let child = ws.add_mindmap_child(5, "New Branch".into());
        assert!(ws.is_mindmap_node_visible(child));
        ws.toggle_mindmap_collapse(5);
        assert!(!ws.is_mindmap_node_visible(child));
        ws.mindmap_layout = MindmapLayout::Balance;
        ws.layout_mindmap();

        assert!(ws.present_step(0, [1200.0, 800.0]).is_some());
        assert!(ws.undo());
        assert!(ws.redo());
    }

    #[test]
    fn tiles_spaces_inbox_and_atomic_persistence_roundtrip() {
        let mut tb = TileBoard::default();
        let sp_idx = tb.add_space("Launch".into());
        assert_eq!(sp_idx, 2);
        let cid = tb.add_card(0, "Sprint".into());
        tb.move_card_col(cid, 1);
        assert_eq!(tb.space().cards.iter().find(|c| c.id == cid).unwrap().column, 1);
        let promoted = tb.promote_inbox_item(0, 0, Some(1));
        assert!(promoted.is_some());

        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("knowledge3.json");
        let mut st = Knowledge3State::default();
        st.tiles = tb;
        st.journal.current_or_insert_mut().note = "Persisted".into();
        st.save_to_path(&path).unwrap();

        let mut loaded = Knowledge3State::default();
        loaded.load_from_path(&path).unwrap();
        assert_eq!(loaded.tiles.spaces.len(), 3);
        assert_eq!(loaded.journal.current_or_insert_mut().note, "Persisted");
    }
}
