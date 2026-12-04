use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Axis-aligned bounding box in pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl BBox {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    #[inline]
    pub fn from_xyxy(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        let min_x = x1.min(x2);
        let min_y = y1.min(y2);
        let max_x = x1.max(x2);
        let max_y = y1.max(y2);
        Self {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
        }
    }

    #[inline]
    pub fn from_quad(quad: &Quad) -> Self {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &[px, py] in &quad.0 {
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
        }
        Self {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
        }
    }

    #[inline]
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    #[inline]
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    #[inline]
    pub fn center_x(&self) -> f32 {
        self.x + self.width * 0.5
    }

    #[inline]
    pub fn center_y(&self) -> f32 {
        self.y + self.height * 0.5
    }

    #[inline]
    pub fn area(&self) -> f32 {
        self.width.max(0.0) * self.height.max(0.0)
    }

    #[inline]
    pub fn union(&self, other: &Self) -> Self {
        let x1 = self.x.min(other.x);
        let y1 = self.y.min(other.y);
        let x2 = self.right().max(other.right());
        let y2 = self.bottom().max(other.bottom());
        Self::new(x1, y1, (x2 - x1).max(0.0), (y2 - y1).max(0.0))
    }

    #[inline]
    pub fn intersection_area(&self, other: &Self) -> f32 {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = self.right().min(other.right());
        let y2 = self.bottom().min(other.bottom());
        (x2 - x1).max(0.0) * (y2 - y1).max(0.0)
    }

    #[inline]
    pub fn iou(&self, other: &Self) -> f32 {
        let inter = self.intersection_area(other);
        if inter <= 0.0 {
            return 0.0;
        }
        let denom = self.area() + other.area() - inter;
        if denom <= 0.0 { 0.0 } else { inter / denom }
    }
}

/// Four-point polygon ordered clockwise from top-left: `[tl, tr, br, bl]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quad(pub [[f32; 2]; 4]);

impl Quad {
    #[inline]
    pub fn from_bbox(b: BBox) -> Self {
        Self([
            [b.x, b.y],
            [b.right(), b.y],
            [b.right(), b.bottom()],
            [b.x, b.bottom()],
        ])
    }

    #[inline]
    pub fn width(&self) -> f32 {
        let dx = self.0[1][0] - self.0[0][0];
        let dy = self.0[1][1] - self.0[0][1];
        (dx * dx + dy * dy).sqrt()
    }

    #[inline]
    pub fn height(&self) -> f32 {
        let dx = self.0[3][0] - self.0[0][0];
        let dy = self.0[3][1] - self.0[0][1];
        (dx * dx + dy * dy).sqrt()
    }
}

/// Word/fragment span inside a line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextSpan {
    pub text: String,
    pub confidence: f32,
    pub bbox: BBox,
}

/// A single recognized line of text with geometry and confidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextLine {
    pub text: String,
    pub confidence: f32,
    pub bbox: BBox,
    pub quad: Quad,
    pub angle_deg: f32,
    pub escalated: bool,
    pub is_formula_candidate: bool,
}

/// Semantic role of a reconstructed document block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BlockKind {
    Heading { level: u8 },
    Paragraph,
    ListItem { ordered: bool, indent: u8 },
    Table { rows: Vec<Vec<String>> },
    Formula { latex: Option<String> },
    CodeBlock,
}

/// A logical block of recognized content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentBlock {
    pub kind: BlockKind,
    pub bbox: BBox,
    pub text: String,
    pub confidence: f32,
    pub lines: Vec<TextLine>,
    pub needs_escalation: bool,
}

/// Why a region was flagged for optional Tier-2 VLM escalation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EscalationReason {
    LowConfidence,
    MathFormula,
    ComplexTable,
    HandwritingOrNoise,
}

/// Region flagged for optional Tier-2 escalation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EscalationCandidate {
    pub block_index: usize,
    pub bbox: BBox,
    pub reason: EscalationReason,
    pub confidence: f32,
    pub hint_text: String,
}

/// Input image preset controlling deterministic preprocessing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrPreset {
    #[default]
    Auto,
    Screenshot,
    Document,
    Whiteboard,
    Handwriting,
}

/// Detection model size/speed tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetTier {
    /// ~4.5 MB PP-OCRv4 mobile detector (fast, low RAM, ideal for note-taking apps).
    #[default]
    Mobile,
    /// ~84 MB PP-OCRv5 server detector (maximum recall on dense tiny text, higher RAM/latency).
    Server,
}

/// Execution provider backend selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HardwareBackend {
    /// Automatically select the fastest safe backend for this machine.
    #[default]
    Auto,
    /// Run both detection and recognition on Windows DirectML (iGPU/GPU).
    DirectMl,
    /// Run detection on DirectML iGPU and recognition on CPU (minimizes VRAM churn).
    Hybrid,
    /// Run all models on CPU.
    Cpu,
}

/// Resource & VRAM budget preset (tuned for 512 MB iGPUs and embedded note-taking apps).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryBudget {
    /// Tuned for 512 MB shared-VRAM iGPUs: max_side=640, batch=4, arena shrinkage, caches on.
    #[default]
    IGpu512MB,
    /// Ultra-lean 256 MB mode: max_side=512, batch=2, sequential det->rec session residency.
    UltraLow256MB,
    /// Balanced desktop preset: max_side=768, batch=6.
    Balanced,
    /// Maximum recall on dense pages: max_side=960, batch=8.
    MaxQuality,
}

/// Per-stage latency breakdown in milliseconds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TimingReport {
    pub preprocess_ms: f64,
    pub detect_ms: f64,
    pub recognize_ms: f64,
    pub layout_ms: f64,
    pub escalate_ms: f64,
    #[serde(default)]
    pub translate_ms: f64,
    pub total_ms: f64,
}

impl TimingReport {
    pub fn accumulate(&mut self, other: &Self) {
        self.preprocess_ms += other.preprocess_ms;
        self.detect_ms += other.detect_ms;
        self.recognize_ms += other.recognize_ms;
        self.layout_ms += other.layout_ms;
        self.escalate_ms += other.escalate_ms;
        self.translate_ms += other.translate_ms;
        self.total_ms += other.total_ms;
    }
}

/// OCR result for a single page/image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrPage {
    pub page_index: usize,
    pub width: u32,
    pub height: u32,
    pub skew_angle_deg: f32,
    pub detected_preset: OcrPreset,
    pub blocks: Vec<DocumentBlock>,
    pub raw_lines: Vec<TextLine>,
    pub escalation_candidates: Vec<EscalationCandidate>,
    pub timing: TimingReport,
}

/// Complete multi-page document OCR output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrDocument {
    pub pages: Vec<OcrPage>,
    pub markdown: String,
    pub plain_text: String,
    pub total_timing: TimingReport,
}

/// Cooperative cancellation token for note-app background jobs.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }
}

/// DBNet detection hyperparameters.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DetConfig {
    pub max_side_len: u32,
    pub bin_thresh: f32,
    pub box_thresh: f32,
    pub unclip_ratio: f32,
    pub min_box_size: f32,
    pub max_candidates: usize,
}

impl Default for DetConfig {
    fn default() -> Self {
        Self {
            max_side_len: 1024,
            bin_thresh: 0.35,
            box_thresh: 0.62,
            unclip_ratio: 1.38,
            min_box_size: 6.0,
            max_candidates: 1000,
        }
    }
}

/// Configuration for `ApexOcr`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrConfig {
    pub model_dir: PathBuf,
    pub language: String,
    pub det_tier: DetTier,
    pub backend: HardwareBackend,
    pub memory_budget: MemoryBudget,
    pub preset: OcrPreset,
    pub det: DetConfig,
    pub rec_batch_size: usize,
    pub rec_target_height: u32,
    pub intra_threads: usize,
    pub enable_angle_cls: bool,
    pub enable_arena_shrinkage: bool,
    pub enable_graph_cache: bool,
    pub enable_result_cache: bool,
    pub sequential_sessions: bool,
    pub width_bucket_step: bool,
    pub escalation_confidence_threshold: f32,
    pub enable_tier2_escalation: bool,
    pub enable_offline_math: bool,
    pub enable_offline_handwriting: bool,
    pub enable_spellcheck: bool,
    pub pdf_render_scale: f32,
    pub strip_repeated_headers_footers: bool,
    pub translate_from: Option<String>,
    pub translate_to: Option<String>,
}

impl OcrConfig {
    /// Construct a configuration tuned for a specific VRAM/RAM budget preset.
    pub fn with_budget(budget: MemoryBudget) -> Self {
        let mut cfg = Self::default();
        cfg.apply_budget(budget);
        cfg
    }

    /// Apply a `MemoryBudget` preset to `det.max_side_len`, batching, and memory flags.
    pub fn apply_budget(&mut self, budget: MemoryBudget) {
        self.memory_budget = budget;
        match budget {
            MemoryBudget::IGpu512MB => {
                self.det.max_side_len = 1024;
                self.rec_batch_size = 4;
                self.enable_arena_shrinkage = true;
                self.enable_graph_cache = true;
                self.enable_result_cache = true;
                self.sequential_sessions = false;
                self.width_bucket_step = true;
            }
            MemoryBudget::UltraLow256MB => {
                self.det.max_side_len = 512;
                self.rec_batch_size = 2;
                self.enable_arena_shrinkage = true;
                self.enable_graph_cache = true;
                self.enable_result_cache = true;
                self.sequential_sessions = true;
                self.width_bucket_step = true;
            }
            MemoryBudget::Balanced => {
                self.det.max_side_len = 1152;
                self.rec_batch_size = 6;
                self.enable_arena_shrinkage = true;
                self.enable_graph_cache = true;
                self.enable_result_cache = true;
                self.sequential_sessions = false;
                self.width_bucket_step = true;
            }
            MemoryBudget::MaxQuality => {
                self.det.max_side_len = 1280;
                self.rec_batch_size = 8;
                self.enable_arena_shrinkage = false;
                self.enable_graph_cache = true;
                self.enable_result_cache = true;
                self.sequential_sessions = false;
                self.width_bucket_step = true;
            }
        }
    }
}

impl Default for OcrConfig {
    fn default() -> Self {
        let default_threads = std::thread::available_parallelism()
            .map(|n| n.get().min(4))
            .unwrap_or(2);
        let det = DetConfig {
            max_side_len: 1024,
            ..Default::default()
        };
        Self {
            model_dir: crate::models::default_model_dir(),
            language: "english".to_string(),
            det_tier: DetTier::Mobile,
            backend: HardwareBackend::Auto,
            memory_budget: MemoryBudget::IGpu512MB,
            preset: OcrPreset::Auto,
            det,
            rec_batch_size: 4,
            rec_target_height: 48,
            intra_threads: default_threads,
            enable_angle_cls: false,
            enable_arena_shrinkage: true,
            enable_graph_cache: true,
            enable_result_cache: true,
            sequential_sessions: false,
            width_bucket_step: true,
            escalation_confidence_threshold: 0.78,
            enable_tier2_escalation: false,
            enable_offline_math: true,
            enable_offline_handwriting: true,
            enable_spellcheck: true,
            pdf_render_scale: 2.0,
            strip_repeated_headers_footers: true,
            translate_from: None,
            translate_to: None,
        }
    }
}
