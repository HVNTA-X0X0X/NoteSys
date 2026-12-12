use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;

use egui::TextureHandle;
use uuid::Uuid;

use crate::engine::audio::AudioEngine;
use crate::engine::eraser::EraserMode;
use crate::engine::intelligence::{MathSolution, MindMapNode};
use crate::engine::lasso::{LassoClipboard, LassoSelection};
use crate::engine::spatial::StrokeQuadtree;
use crate::engine::undo::UndoStack;
use crate::model::archive::{
    NotebookAssets, build_notebook_meta, load_library_index, load_notes_archive,
    notebook_archive_path, save_notes_archive,
};
use crate::model::document::{
    CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme,
};
use crate::model::ink::{PenTool, RgbaColor, ShapeKind, StrokeSample};
use crate::model::library::{Folder, LibraryIndex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppScreen {
    Library,
    Workspace,
}

/// Action dispatched by a Sileo toast button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    Undo,
    Retry,
}

/// Semantic severity/celebration category for stacked Sileo/Sonner-style toasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
    Milestone,
}

/// One toast entry inside the interactive bottom-right Sonner toast stack.
#[derive(Debug, Clone)]
pub struct ToastEntry {
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
    pub created: Instant,
    pub duration_s: f32,
    pub undo_available: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySection {
    Shared,
    Marketplace,
    Documents,
    Knowledge,
    Favorites,
    StudyDecks,
    Trash,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibrarySort {
    Created,
    Date,
    Name,
    Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryFilter {
    #[default]
    All,
    Documents,
    Folders,
}

impl LibraryFilter {
    pub fn label(self) -> &'static str {
        match self {
            LibraryFilter::All => "All",
            LibraryFilter::Documents => "Documents",
            LibraryFilter::Folders => "Folders",
        }
    }
}

impl LibrarySort {
    pub fn label(self) -> &'static str {
        match self {
            LibrarySort::Created => "Date Created",
            LibrarySort::Date => "Last Modified",
            LibrarySort::Name => "Name",
            LibrarySort::Type => "Type",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTool {
    Pen,
    Eraser,
    Highlighter,
    Shapes,
    Lasso,
    Elements,
    Image,
    TextBox,
    StickyNote,
    Tape,
    LaserPointer,
    PanHand,
    TextSelect,
    Eyedropper,
    FormatPainter,
    Snapshot,
    Hyperlink,
    Measure,
    Redact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaserMode {
    Dot,
    Ribbon,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Audio,
    Thumbnails,
    Bookmarks,
    Outline,
    Markups,
    Layers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDrawer {
    None,
    AddPage,
    PageOptions,
    ShareExport,
    SmartTools,
    ElementsLibrary,
    Settings,
    Audio,
    Knowledge,
}

/// Editor toolbar items, in default order. Prefs store indices into this list.
pub const TOOLBAR_ITEMS: [&str; 12] = ["Pen", "Eraser", "Highlighter", "Shapes", "Lasso", "Elements", "Image", "Text", "Sticky Note", "Tape", "Laser Pointer", "Accessories"];

/// Keep valid, unique indices in the given order and append any that are missing.
/// Default tool order, as in the GPUI build: lasso, pen, highlighter, eraser, text, elements,
/// image, shapes, sticky note, laser, tape, accessories.
pub const DEFAULT_TOOLBAR_ORDER: [u8; 12] = [4, 0, 2, 1, 7, 5, 6, 3, 8, 10, 9, 11];

pub fn normalize_toolbar_order(order: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for &i in order {
        if (i as usize) < TOOLBAR_ITEMS.len() && !out.contains(&i) {
            out.push(i);
        }
    }
    for i in 0..TOOLBAR_ITEMS.len() as u8 {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

#[derive(Debug, Clone, Default)]
pub struct ImportSheet {
    pub path: Option<PathBuf>,
    pub into_current: bool,
    pub position: u8,
}

/// Export sheet: 0 PDF, 1 SVG, 2 .notes archive; range 0 all, 1 current page, 2 custom.
#[derive(Debug, Clone, Default)]
pub struct ExportSheet {
    pub layers: crate::engine::pdf_io::ExportLayers,
    pub format: u8,
    pub range: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertPosition {
    Before,
    After,
    LastPage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PenCursorStyle {
    #[default]
    Circle,
    Dot,
    Crosshair,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportRangeMode {
    AllPages,
    CurrentPage,
    CustomRange,
}

/// Persistent tool configuration matching the spec's 3 quick-color slots, 3 mm width presets, etc.
#[derive(Debug, Clone)]
pub struct ToolConfig {
    pub active_tool: ActiveTool,
    pub previous_pen_tool: ActiveTool,
    /// Set when circle-to-select (or the pen's Smart Lasso button) switched to the Lasso tool: the
    /// tool to go back to once the selection has been moved and let go of, or dropped.
    pub lasso_return: Option<ActiveTool>,
    /// The Procreate pen is selected (it draws with `procreate_brush` through the pencil engine).
    pub procreate_pen: bool,
    /// The imported brush the Procreate pen draws with.
    pub procreate_brush: Option<Uuid>,
    /// Tool in use before the current one, and the tool seen last frame (for Toggle Last Tool).
    pub last_tool: ActiveTool,
    pub tool_seen: ActiveTool,

    // Pen settings
    pub pen_profile: PenTool,
    pub pen_cursor_style: PenCursorStyle,
    pub calligraphy_angle_deg: f32,
    /// Which stamp brush the Pencil tool draws with: a built-in grade or an imported Procreate brush.
    pub brush_choice: BrushChoice,
    pub pen_colors: [RgbaColor; 5],
    pub pen_color_idx: usize,
    pub pen_widths_mm: [f32; 3],
    pub pen_width_idx: usize,
    pub pen_stabilization: f32,
    /// Control points of the Custom pressure curve: [x1, y1, x2, y2].
    pub pressure_bezier: [f32; 4],
    /// 0..=1: how strongly pen tilt shapes strokes (applied when the stroke is captured).
    pub tilt_sensitivity: f32,
    pub draw_and_hold: bool,
    pub circle_to_lasso: bool,
    pub hold_snap_ms: u64,

    // Highlighter settings
    pub hl_colors: [RgbaColor; 5],
    pub hl_color_idx: usize,
    pub hl_widths_mm: [f32; 3],
    pub hl_width_idx: usize,
    pub hl_straight_line: bool,
    pub hl_stabilization: f32,

    // Eraser settings
    pub eraser_mode: EraserMode,
    pub eraser_sizes_mm: [f32; 3],
    pub eraser_size_idx: usize,
    pub eraser_auto_deselect: bool,

    // Shapes settings
    pub shape_kind: ShapeKind,
    pub shape_fill: bool,
    /// How new flowchart connectors are routed and which ends get an arrowhead (0 none, 1 end, 2 both).
    pub connector_route: crate::model::connectors::Route,
    pub connector_heads: u8,
    /// Write `=` after a handwritten expression and the answer appears next to it.
    pub math_inline: bool,

    // Tape settings
    pub tape_color: RgbaColor,
    pub tape_width_mm: f32,
    pub tape_straight: bool,

    // Sticky note color
    pub sticky_color: RgbaColor,

    // Text box defaults
    pub text_font_size: f32,
    pub text_bold: bool,
    pub text_italic: bool,
    pub text_underline: bool,

    // Laser pointer
    pub laser_mode: LaserMode,
    pub laser_color: RgbaColor,
    pub laser_style: crate::model::settings::LaserStyle,
    pub laser_fade_secs: f32,

    // Input separation / Palm rejection
    pub strict_palm_rejection: bool,
    /// Replace slides / scale / overshoot with short fades.
    pub reduce_motion: bool,
    /// Lightweight / Low-Power mode for older or low-RAM laptops.
    pub low_power: bool,
    /// Automatically upscale low-resolution imported images via Upscayl NCNN / Lanczos3.
    pub auto_upscale_images: bool,
    /// 0 = follow the system, 1 = light, 2 = dark.
    pub theme_mode: u8,
    /// In dark mode, also draw white pages dark (off by default: pages stay paper-white).
    /// Lasso selects a rectangle instead of a freehand loop.
    pub lasso_rect: bool,
    /// Easter egg (Konami code): every new stroke takes the next hue.
    pub rainbow_ink: bool,
    pub rainbow_hue: f32,
    pub konami_progress: usize,
    /// Interface size (Dynamic-Type style): scales text and layout together.
    pub ui_scale: f32,
    /// Window material (see ui::mica): backdrop kind and tint.
    pub backdrop: u8,
    pub mica_tint: f32,
    /// Handwriting clean-up level applied when a stroke is committed.
    pub ink_smoothing: crate::engine::smoothing::SmoothLevel,
    pub pressure_curve: crate::engine::input::PressureCurve,
    pub pressure_enabled: bool,
    /// Seconds after stylus activity during which finger contacts count as a palm.
    pub palm_window_s: f32,
    /// Palm rejection sensitivity: 0 low, 1 medium, 2 high (GoodNotes-style).
    pub palm_sensitivity: u8,
    /// One finger scrolls the page.
    pub finger_pans: bool,
    /// Two-finger tap = undo, three-finger tap = redo.
    pub tap_gestures: bool,

    // Custom hex input
    pub hex_input: String,
    pub show_pen_popover: bool,
    /// Snap and show alignment guides while moving objects.
    pub align_objects: bool,
    pub show_color_popover: bool,
    pub read_only: bool,
    pub lasso_filter: crate::engine::lasso::LassoFilter,
    pub show_page_number: bool,
    pub undo_redo_right: bool,
    pub accent_color: [u8; 3],
    pub vibrancy: f32,
    pub ui_font: Option<String>,
    pub writing_feel: crate::engine::smoothing_core::WritingFeel,
    /// UI display language (`None` = automatically detect OS system language).
    pub app_language: Option<String>,
    pub recognition_language: String,
    pub index_handwriting: bool,
    pub pull_to_add_page: bool,
    pub show_hover_preview: bool,
    pub default_scroll_horizontal: bool,
    pub zoom_auto_advance: bool,
    pub auto_open_imported: bool,
    pub open_docs_as_tabs: bool,
    pub page_color_mode: crate::model::settings::PageColorMode,
    pub show_annotations: bool,
    pub toolbar_order: Vec<u8>,
    pub toolbar_hidden: Vec<u8>,
}

impl Default for ToolConfig {
    fn default() -> Self {
        Self {
            active_tool: ActiveTool::Pen,
            previous_pen_tool: ActiveTool::Pen,
            lasso_return: None,
            procreate_pen: false,
            procreate_brush: None,
            last_tool: ActiveTool::Eraser,
            tool_seen: ActiveTool::Pen,
            pen_profile: PenTool::FountainPen,
            pen_cursor_style: PenCursorStyle::Circle,
            calligraphy_angle_deg: 45.0,
            brush_choice: BrushChoice::default(),
            pen_colors: [
                RgbaColor::rgb(18, 18, 22),
                RgbaColor::rgb(0, 112, 255),
                RgbaColor::rgb(255, 36, 36),
                RgbaColor::rgb(0, 180, 70),
                RgbaColor::rgb(150, 50, 255),
            ],
            pen_color_idx: 0,
            pen_widths_mm: [0.35, 0.65, 1.20],
            pen_width_idx: 1,
            pen_stabilization: 0.28,
            tilt_sensitivity: 1.0,
            pressure_bezier: crate::engine::pen::DEFAULT_BEZIER,
            draw_and_hold: true,
            circle_to_lasso: true,
            hold_snap_ms: 400,

            hl_colors: [
                RgbaColor::new(255, 224, 0, 110),
                RgbaColor::new(40, 238, 100, 100),
                RgbaColor::new(0, 190, 255, 100),
                RgbaColor::new(255, 70, 160, 100),
                RgbaColor::new(255, 140, 0, 100),
            ],
            hl_color_idx: 0,
            hl_widths_mm: [3.2, 5.5, 8.5],
            hl_width_idx: 1,
            hl_straight_line: true,
            hl_stabilization: 0.72,

            eraser_mode: EraserMode::Precision,
            eraser_sizes_mm: [3.0, 6.5, 14.0],
            eraser_size_idx: 1,
            eraser_auto_deselect: false,

            shape_kind: ShapeKind::Rectangle,
            shape_fill: false,
            connector_route: crate::model::connectors::Route::Elbow,
            connector_heads: 1,
            math_inline: true,

            tape_color: RgbaColor::rgb(245, 212, 92),
            tape_width_mm: 7.5,
            tape_straight: true,

            sticky_color: RgbaColor::rgb(255, 238, 130),

            text_font_size: 13.0,
            text_bold: false,
            text_italic: false,
            text_underline: false,

            laser_mode: LaserMode::Ribbon,
            laser_color: RgbaColor::rgb(255, 32, 56),
            laser_style: crate::model::settings::LaserStyle::Standard,
            laser_fade_secs: 1.5,

            strict_palm_rejection: true,
            reduce_motion: super::motion::os_prefers_reduced_motion(),
            low_power: crate::perf::detect_low_power_default(),
            auto_upscale_images: false,
            lasso_rect: false,
            theme_mode: 0,
            rainbow_ink: false,
            rainbow_hue: 0.0,
            konami_progress: 0,
            ui_scale: 1.0,
            backdrop: 2,
            mica_tint: 1.0,
            ink_smoothing: crate::engine::smoothing::SmoothLevel::Medium,
            pressure_curve: crate::engine::input::PressureCurve::Linear,
            pressure_enabled: true,
            palm_window_s: 0.65,
            palm_sensitivity: 1,
            finger_pans: true,
            tap_gestures: true,
            read_only: false,
            lasso_filter: crate::engine::lasso::LassoFilter::all(),
            show_page_number: true,
            undo_redo_right: false,
            accent_color: [0, 122, 255],
            vibrancy: 1.0,
            ui_font: None,
            writing_feel: Default::default(),
            app_language: None,
            recognition_language: "Auto Detect".to_string(),
            index_handwriting: true,
            pull_to_add_page: true,
            show_hover_preview: true,
            default_scroll_horizontal: false,
            zoom_auto_advance: true,
            auto_open_imported: true,
            open_docs_as_tabs: true,
            page_color_mode: crate::model::settings::PageColorMode::Normal,
            show_annotations: true,
            toolbar_order: DEFAULT_TOOLBAR_ORDER.to_vec(),
            toolbar_hidden: vec![9], // Tape: reachable from Accessories, like GPUI's toolbar

            hex_input: "#1E7DF5".into(),
            show_pen_popover: false,
            align_objects: false,
            show_color_popover: false,
        }
    }
}

impl ToolConfig {
    pub fn active_pen_color(&self) -> RgbaColor {
        self.pen_colors[self.pen_color_idx.min(self.pen_colors.len() - 1)]
    }

    pub fn active_pen_width(&self) -> f32 {
        self.pen_widths_mm[self.pen_width_idx.min(2)]
    }

    pub fn active_hl_color(&self) -> RgbaColor {
        self.hl_colors[self.hl_color_idx.min(self.hl_colors.len() - 1)]
    }

    pub fn active_hl_width(&self) -> f32 {
        self.hl_widths_mm[self.hl_width_idx.min(2)]
    }

    pub fn active_eraser_radius(&self) -> f32 {
        self.eraser_sizes_mm[self.eraser_size_idx.min(2)] * 0.5
    }
}

/// Docked Zoom Window (Precision Writing Box) state.
#[derive(Debug, Clone)]
pub struct ZoomWindowState {
    pub open: bool,
    pub page_index: usize,
    /// Top-left anchor of the magnified strip in page-space mm
    pub box_x_mm: f32,
    pub box_y_mm: f32,
    pub box_w_mm: f32,
    pub box_h_mm: f32,
    /// Magnification multiplier (2.5x to 4.0x)
    pub magnification: f32,
    /// Becomes true when user writes near the right edge, revealing the left-side auto-advance zone
    pub show_auto_advance_zone: bool,
}

impl Default for ZoomWindowState {
    fn default() -> Self {
        Self {
            open: false,
            page_index: 0,
            box_x_mm: 16.0,
            box_y_mm: 28.0,
            box_w_mm: 86.0,
            box_h_mm: 30.0,
            magnification: 3.0,
            show_auto_advance_zone: false,
        }
    }
}

/// Interactive on-canvas straightedge ruler.
#[derive(Debug, Clone)]
pub struct RulerState {
    pub visible: bool,
    pub center_mm: (f32, f32),
    pub angle_deg: f32,
    pub length_mm: f32,
}

impl Default for RulerState {
    fn default() -> Self {
        Self {
            visible: false,
            center_mm: (105.0, 120.0),
            angle_deg: 0.0,
            length_mm: 150.0,
        }
    }
}

/// Interactive circular 360-degree drafting protractor overlay.
#[derive(Debug, Clone)]
pub struct ProtractorState {
    pub visible: bool,
    pub center_mm: (f32, f32),
    pub radius_mm: f32,
    pub zero_angle_deg: f32,
    pub measure_angle_deg: Option<f32>,
}

impl Default for ProtractorState {
    fn default() -> Self {
        Self {
            visible: false,
            center_mm: (105.0, 125.0),
            radius_mm: 46.0,
            zero_angle_deg: 0.0,
            measure_angle_deg: Some(45.0),
        }
    }
}

/// Live in-progress stroke / shape / lasso / tape capture state.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ActiveStrokeCapture {
    pub page_index: usize,
    pub samples: Vec<StrokeSample>,
    pub started_at: Instant,
    pub last_moved_at: Instant,
    pub last_moved_pos: (f32, f32),
    pub snapped_shape: Option<crate::model::ink::VectorShape>,
    pub from_zoom_window: bool,
    pub feel: crate::engine::smoothing_core::FeelState,
}

/// Laser pointer fading ribbon point.
#[derive(Debug, Clone, Copy)]
pub struct LaserPoint {
    pub page_index: usize,
    pub x_mm: f32,
    pub y_mm: f32,
    pub time: Instant,
    /// First point of a new stroke: the ribbon does not join it to the previous one.
    pub new_stroke: bool,
}

/// One open document tab in the Workspace.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SaveStatus {
    #[default]
    Idle,
    Saving { rev: u64 },
    Saved { rev: u64 },
    Failed { rev: u64, error: String },
}

pub struct OpenDocument {
    pub notebook: Notebook,
    pub assets: NotebookAssets,
    pub undo: UndoStack,
    pub pdf_view: crate::engine::pdf_view::PdfView,
    pub active_page: usize,
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub dirty: bool,
    pub last_saved: Instant,
    pub saved_rev: u64,
    pub save_status: SaveStatus,
    /// Debounce bookkeeping: a cheap fingerprint of the content, when it last changed, and when the
    /// document first became unsaved.
    pub edit_fp: u64,
    pub edit_changed: Instant,
    pub dirty_since: Option<Instant>,
    pub quadtrees: Vec<Option<StrokeQuadtree>>,
    pub lasso: LassoSelection,
    pub lasso_polygon: Vec<(f32, f32)>,
    /// Alignment guides shown while a selection is dragged, and the un-snapped drag in progress.
    pub lasso_guides: Vec<crate::model::boxes::Guide>,
    pub lasso_drag: Option<(crate::model::ink::Aabb, (f32, f32))>,
    pub active_text_box_id: Option<Uuid>,
    pub active_sticky_id: Option<Uuid>,
    pub textures: HashMap<String, TextureHandle>,
    /// The egui pass in which each entry of `textures` was last drawn. Entries drawn in this pass
    /// or the one before are on screen and never evicted; the rest go least recently drawn first.
    pub texture_used: HashMap<String, u64>,
    /// Images being decoded in the background, and since when.
    pub pending_images: HashMap<String, Instant>,
    /// Images that could not be decoded, and when. They are not retried for a while: a broken
    /// file would otherwise be decoded again on every frame.
    pub failed_images: HashMap<String, Instant>,
    /// Small decodes of page backgrounds for the sidebar thumbnails, with the pass last drawn in.
    pub thumb_images: HashMap<String, (TextureHandle, u64)>,
    pub pending_thumb_images: HashMap<String, Instant>,
    pub doc_search_open: bool,
    pub doc_search_query: String,
    pub doc_search_case: bool,
    pub doc_search_word: bool,
    pub doc_search_regex: bool,
    pub doc_search_hits: Vec<crate::engine::search::SearchHit>,
    pub doc_search_idx: usize,
    pub doc_search_last: (String, bool, bool, bool, u64),
    pub doc_search_err: Option<String>,
    /// Cached fuzzy search panel results `(page_index, score, snippet)` keyed by `(query, revision)`.
    pub doc_panel_search_key: (String, u64),
    pub doc_panel_search_hits: Vec<(usize, i32, String)>,
    /// Cached markups table rows keyed by `notebook.revision`.
    pub markups_cache_rev: u64,
    pub markups_cache_rows: Vec<crate::engine::markup_io::MarkupRow>,
    /// Cached on open and refreshed on lock/unlock so `tick_auto_lock` never probes disk per frame.
    pub is_protected: bool,
    /// Reversible viewport canvas rotation in degrees (C006/F143 — never mutates stored coordinates).
    pub view_rotation_deg: f32,
    /// When `Some(y_mm)`, renders the interactive draggable Insert/Remove Vertical Space divider (C005).
    pub insert_space_divider_y: Option<f32>,
    /// When true, selecting a single stroke shows draggable centerline control-point handles (C006).
    pub stroke_node_edit: bool,
    /// Monotonic open generation for rejecting stale async completions in O(1).
    pub open_generation: u64,
    /// Page IDs still waiting for background hydration after an editable-first open.
    pub unhydrated_pages: HashSet<Uuid>,
    /// Pages explicitly modified while background hydration is in progress.
    pub locally_edited_pages: HashSet<Uuid>,
    /// Bumped on non-dirty layout updates (e.g. progressive hydration) to refresh virtualized layout.
    pub layout_version: u64,
    /// Cached O(log N) vertical page layout for large notebooks & PDFs.
    pub virtual_layout: crate::ui::canvas::viewport::VirtualPageLayout,
}

impl OpenDocument {
    pub fn refresh_search_debounced(&mut self, ctx: &egui::Context, immediate: bool) {
        let deb_id = egui::Id::new(("doc_search_debouncer", self.notebook.id));
        let query_snapshot = self.doc_search_query.clone();
        let (settled, wait) = ctx.data_mut(|d| {
            let deb = d.get_temp_mut_or_default::<crate::perf::SearchDebouncer>(deb_id);
            let (eff, w) = deb.poll(&query_snapshot, std::time::Instant::now(), immediate);
            (eff.to_owned(), w)
        });
        if let Some(w) = wait {
            crate::perf::request_repaint_after(w);
        }
        let key = (
            settled.clone(),
            self.doc_search_case,
            self.doc_search_word,
            self.doc_search_regex,
            self.notebook.revision,
        );
        if self.doc_search_last == key {
            return;
        }
        self.doc_search_last = key;
        if settled.is_empty() {
            self.doc_search_hits.clear();
            self.doc_search_idx = 0;
            self.doc_search_err = None;
            return;
        }
        let opts = crate::engine::search::SearchOpts {
            match_case: self.doc_search_case,
            whole_word: self.doc_search_word,
            regex: self.doc_search_regex,
        };
        match crate::engine::search::search_notebook(&self.notebook, &settled, opts) {
            Ok(hits) => {
                self.doc_search_hits = hits;
                self.doc_search_idx = self.doc_search_idx.min(self.doc_search_hits.len().saturating_sub(1));
                self.doc_search_err = None;
            }
            Err(e) => {
                self.doc_search_hits.clear();
                self.doc_search_idx = 0;
                self.doc_search_err = Some(e);
            }
        }
    }

    pub fn refresh_search(&mut self) {
        let key = (
            self.doc_search_query.clone(),
            self.doc_search_case,
            self.doc_search_word,
            self.doc_search_regex,
            self.notebook.revision,
        );
        if self.doc_search_last == key {
            return;
        }
        self.doc_search_last = key;
        if self.doc_search_query.is_empty() {
            self.doc_search_hits.clear();
            self.doc_search_idx = 0;
            self.doc_search_err = None;
            return;
        }
        let opts = crate::engine::search::SearchOpts {
            match_case: self.doc_search_case,
            whole_word: self.doc_search_word,
            regex: self.doc_search_regex,
        };
        match crate::engine::search::search_notebook(&self.notebook, &self.doc_search_query, opts) {
            Ok(hits) => {
                self.doc_search_hits = hits;
                self.doc_search_idx = self.doc_search_idx.min(self.doc_search_hits.len().saturating_sub(1));
                self.doc_search_err = None;
            }
            Err(e) => {
                self.doc_search_hits.clear();
                self.doc_search_idx = 0;
                self.doc_search_err = Some(e);
            }
        }
    }

    pub fn next_search_hit(&mut self) {
        if !self.doc_search_hits.is_empty() {
            self.doc_search_idx = (self.doc_search_idx + 1) % self.doc_search_hits.len();
        }
    }

    pub fn prev_search_hit(&mut self) {
        if !self.doc_search_hits.is_empty() {
            let n = self.doc_search_hits.len();
            self.doc_search_idx = (self.doc_search_idx + n - 1) % n;
        }
    }

    /// A cheap number that changes whenever the content does (counts and revision counters; no
    /// serialisation).
    fn content_fingerprint(&self) -> u64 {
        let mut h: u64 = self.notebook.revision ^ (self.notebook.pages.len() as u64) << 32;
        for p in &self.notebook.pages {
            h = h.rotate_left(5) ^ p.dirty_gen ^ p.ink_rev.wrapping_mul(31) ^ p.shape_rev.wrapping_mul(131) ^ ((p.strokes.len() + p.text_boxes.len() * 3 + p.images.len() * 7 + p.shapes.len() * 11) as u64);
            if let Some(s) = p.strokes.last() {
                h = h.rotate_left(3) ^ s.samples.len() as u64;
            }
        }
        h
    }

    /// Called every frame: notes when the content last changed, for the save debounce.
    pub fn track_edits(&mut self, now: Instant) {
        if !self.dirty {
            self.dirty_since = None;
            return;
        }
        if !self.unhydrated_pages.is_empty()
            && let Some(pg) = self.notebook.pages.get(self.active_page)
        {
            self.locally_edited_pages.insert(pg.id);
        }
        let fp = self.content_fingerprint();
        if fp != self.edit_fp {
            self.edit_fp = fp;
            self.edit_changed = now;
        }
        self.dirty_since.get_or_insert(now);
    }

    /// Save once the content has been quiet for [`SAVE_QUIET`], and in any case within
    /// [`SAVE_LONGEST`] of the first unsaved change.
    pub fn save_due(&self, now: Instant) -> bool {
        now.duration_since(self.edit_changed) >= SAVE_QUIET || self.dirty_since.is_some_and(|s| now.duration_since(s) >= SAVE_LONGEST)
    }

    pub fn new(notebook: Notebook, assets: NotebookAssets) -> Self {
        let count = notebook.pages.len();
        let saved_rev = notebook.revision;
        let is_protected = crate::model::lock::is_protected(&notebook_archive_path(notebook.id));
        Self {
            notebook,
            assets,
            undo: UndoStack::default(),
            pdf_view: Default::default(),
            active_page: 0,
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            dirty: false,
            last_saved: Instant::now(),
            saved_rev,
            save_status: SaveStatus::Saved { rev: saved_rev },
            edit_fp: 0,
            edit_changed: Instant::now(),
            dirty_since: None,
            quadtrees: vec![None; count],
            lasso: LassoSelection::default(),
            lasso_polygon: Vec::new(),
            lasso_guides: Vec::new(),
            lasso_drag: None,
            active_text_box_id: None,
            active_sticky_id: None,
            textures: HashMap::default(),
            texture_used: HashMap::default(),
            pending_images: HashMap::default(),
            failed_images: HashMap::default(),
            thumb_images: HashMap::default(),
            pending_thumb_images: HashMap::default(),
            doc_search_open: false,
            doc_search_query: String::new(),
            doc_search_case: false,
            doc_search_word: false,
            doc_search_regex: false,
            doc_search_hits: Vec::new(),
            doc_search_idx: 0,
            doc_search_last: (String::new(), false, false, false, u64::MAX),
            doc_search_err: None,
            doc_panel_search_key: (String::new(), u64::MAX),
            doc_panel_search_hits: Vec::new(),
            markups_cache_rev: u64::MAX,
            markups_cache_rows: Vec::new(),
            is_protected,
            view_rotation_deg: 0.0,
            insert_space_divider_y: None,
            stroke_node_edit: false,
            open_generation: {
                static NEXT_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                NEXT_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            },
            unhydrated_pages: HashSet::default(),
            locally_edited_pages: HashSet::default(),
            layout_version: 0,
            virtual_layout: Default::default(),
        }
    }

    /// Generation-bound request key for background decode and tile installation.
    pub fn request_key(&self) -> notesys_design_system::pending_work::RequestKey {
        notesys_design_system::pending_work::RequestKey {
            document: self.notebook.id.as_u128(),
            revision: self.notebook.revision,
            generation: self.open_generation,
        }
    }

    pub fn trash_page(&mut self, index: usize) {
        let pages = &self.notebook.pages;
        if pages.len() < 2 || index >= pages.len() { return; }
        let link_targets = pages[index].pdf_links.iter().map(|link| {
            link.target_page_index.and_then(|i| pages.get(i)).map(|p| p.id)
        }).collect();
        let page = self.notebook.pages.remove(index);
        self.notebook.deleted_pages.push(crate::model::document::DeletedPage { index, page, link_targets });
        self.notebook.remap_destinations(|n| if n == index { None } else { Some(n - usize::from(n > index)) });
        if index < self.quadtrees.len() {
            self.quadtrees.remove(index);
        }
        self.lasso.clear();
        self.go_to_page(self.active_page - usize::from(self.active_page > index));
        self.notebook.touch();
        self.dirty = true;
    }

    pub fn recover_page(&mut self, entry: usize) {
        if entry >= self.notebook.deleted_pages.len() { return; }
        let deleted = self.notebook.deleted_pages.remove(entry);
        let index = deleted.index.min(self.notebook.pages.len());
        self.notebook.remap_destinations(|n| Some(n + usize::from(n >= index)));
        self.notebook.pages.insert(index, deleted.page);
        let targets: Vec<_> = deleted.link_targets.iter().map(|target| {
            target.and_then(|id| self.notebook.pages.iter().position(|page| page.id == id))
        }).collect();
        for (link, target) in std::sync::Arc::make_mut(&mut self.notebook.pages[index].pdf_links).iter_mut().zip(targets) {
            link.target_page_index = target;
        }
        self.quadtrees.insert(index, None);
        self.lasso.clear();
        self.go_to_page(index);
        self.notebook.touch();
        self.dirty = true;
    }

    pub fn go_to_page(&mut self, target: usize) {
        self.active_page = target.min(self.notebook.pages.len().saturating_sub(1));
        if self.notebook.kind != crate::model::document::DocumentKind::Whiteboard {
            self.pan_x = 0.;
            self.pan_y = if self.notebook.scroll_direction == crate::model::document::ScrollDirection::Vertical {
                -self.notebook.pages[..self.active_page].iter().map(|p|p.effective_dimensions_mm().1 * self.zoom * super::canvas::BASE_PX_PER_MM + super::canvas::PAGE_GAP_PX).sum::<f32>()
            } else {0.};
        }
    }

    pub fn invalidate_quadtree(&mut self, page_idx: usize) {
        if !self.unhydrated_pages.is_empty()
            && let Some(pg) = self.notebook.pages.get(page_idx)
        {
            self.locally_edited_pages.insert(pg.id);
        }
        if self.quadtrees.len() <= page_idx {
            self.quadtrees.resize(self.notebook.pages.len(), None);
        }
        if let Some(slot) = self.quadtrees.get_mut(page_idx) {
            *slot = None;
        }
    }

    pub fn ensure_quadtree(&mut self, page_idx: usize) -> &StrokeQuadtree {
        if self.quadtrees.len() != self.notebook.pages.len() {
            self.quadtrees.resize(self.notebook.pages.len(), None);
        }
        let idx = page_idx.min(self.notebook.pages.len().saturating_sub(1));
        if let Some(slot) = self.quadtrees.get_mut(idx) {
            let page = &self.notebook.pages[idx];
            return slot.get_or_insert_with(|| {
                let (w, h) = page.effective_dimensions_mm();
                StrokeQuadtree::build(w, h, &page.strokes)
            });
        }
        static EMPTY_QT: std::sync::LazyLock<StrokeQuadtree> =
            std::sync::LazyLock::new(|| StrokeQuadtree::build(210.0, 297.0, &[]));
        &EMPTY_QT
    }

    /// Whether the page contains its original data and accepts edits.
    pub fn page_is_ready(&self, page_idx: usize) -> bool {
        self.notebook.pages.get(page_idx)
            .is_some_and(|page| !self.unhydrated_pages.contains(&page.id))
    }

    /// Add a stroke to a loaded page and update the spatial index in place.
    pub fn append_stroke(&mut self, page_idx: usize, stroke: crate::model::ink::Stroke) {
        if !self.page_is_ready(page_idx) {
            return;
        }
        let tree = self.quadtrees.get_mut(page_idx).and_then(|q| q.take());
        let Some(page) = self.notebook.pages.get_mut(page_idx) else { return };
        let index = page.strokes.len();
        let aabb = stroke.aabb;
        self.undo.push_stroke(page_idx, page.id, stroke.clone());
        page.strokes.push(stroke);
        page.bump_ink();
        self.notebook.touch();
        self.dirty = true;
        if let Some(mut t) = tree
            && aabb.is_valid()
            && t.covers(&aabb)
            && let Some(slot) = self.quadtrees.get_mut(page_idx)
        {
            t.insert(index, aabb);
            *slot = Some(t);
        }
    }

    pub fn push_undo_snapshot(&mut self, page_idx: usize) {
        if let Some(page) = self.notebook.pages.get(page_idx).cloned() {
            if !self.unhydrated_pages.is_empty() {
                self.locally_edited_pages.insert(page.id);
            }
            self.undo.push(page_idx, page);
            self.notebook.touch();
            self.dirty = true;
            self.invalidate_quadtree(page_idx);
        }
    }

    /// The texture for an embedded image that is drawn this frame, decoded on a background thread the
    /// first time it is asked for (None until it is ready; the canvas draws a placeholder meanwhile).
    /// Asking marks the texture as on screen, which protects it from eviction.
    pub fn resolve_image_texture(
        &mut self,
        ctx: &egui::Context,
        asset_name: &str,
    ) -> Option<TextureHandle> {
        self.image_texture(ctx, asset_name, true)
    }

    /// Starts decoding an image that will be needed soon (a page just off screen) without marking it
    /// as on screen. Starts nothing once the cache is full, so prefetching can never push out what is
    /// on screen or thrash against itself.
    pub fn prefetch_image_texture(&mut self, ctx: &egui::Context, asset_name: &str) {
        let _ = self.image_texture(ctx, asset_name, false);
    }

    /// Marks an already-uploaded image texture as drawn in this pass (no-op if it is not cached).
    pub fn mark_image_drawn(&mut self, asset_name: &str, now: u64) {
        if let Some(u) = self.texture_used.get_mut(asset_name) {
            *u = (*u).max(now);
        } else if self.textures.contains_key(asset_name) {
            self.texture_used.insert(asset_name.to_owned(), now);
        }
    }

    fn image_texture(&mut self, ctx: &egui::Context, asset_name: &str, draw: bool) -> Option<TextureHandle> {
        use crate::engine::asyncload::{Done, FULL_IMAGE_SIDE, Job, Loader};
        let now = ctx.cumulative_pass_nr();
        if let Some(tex) = self.textures.get(asset_name) {
            let tex = tex.clone();
            if draw {
                self.mark_image_drawn(asset_name, now);
            }
            return Some(tex);
        }
        if self.failed_images.get(asset_name).is_some_and(|t| t.elapsed() < IMAGE_RETRY_AFTER) {
            return None;
        }
        let _t = crate::perf::scope(crate::perf::Metric::Images);
        let id = self.notebook.id;
        // At most two textures are created per frame: uploading a large image takes a few ms.
        if let Some(used) = upload_slot(ctx, "image_uploads", 2, now) {
            let finished = Loader::global().take(|d| {
                matches!(d, Done::Image { doc, name, max_side, .. }
                    if *doc == id && name == asset_name && *max_side == FULL_IMAGE_SIDE)
            });
            if let Some(Done::Image { image, .. }) = finished.into_iter().next() {
                self.pending_images.remove(asset_name);
                let Some(image) = image else {
                    self.failed_images.insert(asset_name.to_owned(), Instant::now());
                    return None;
                };
                let img = crate::engine::pdf_view::clamp_color_image(image, crate::engine::pdf_view::MAX_GPU_TEXTURE_SIDE);
                let new_bytes = img.size[0].saturating_mul(img.size[1]).saturating_mul(4);
                self.evict_image_textures(asset_name, new_bytes, now);
                let Some(handle) = crate::engine::pdf_view::safe_load_texture(
                    ctx,
                    format!("asset_{}_{}", id, asset_name),
                    img,
                    egui::TextureOptions::LINEAR,
                ) else {
                    self.failed_images.insert(asset_name.to_owned(), Instant::now());
                    return None;
                };
                self.failed_images.remove(asset_name);
                self.textures.insert(asset_name.to_owned(), handle.clone());
                // A prefetched texture ranks after everything on screen but before older idle ones.
                self.texture_used.insert(asset_name.to_owned(), if draw { now } else { now.saturating_sub(2) });
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("image_uploads"), (now, used + 1)));
                return Some(handle);
            }
        } else {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        }
        if !draw && self.image_cache_full() {
            return None;
        }
        let stale = self.pending_images.get(asset_name).is_none_or(|t| t.elapsed() > IMAGE_RESUBMIT_AFTER);
        if stale && let Some(bytes) = self.assets.files.get_arc(asset_name) {
            self.pending_images.insert(asset_name.to_owned(), Instant::now());
            Loader::global().submit(Job::Image { doc: id, name: asset_name.to_owned(), bytes: bytes.clone(), max_side: FULL_IMAGE_SIDE });
        }
        None
    }

    fn image_cache_full(&self) -> bool {
        self.textures.len() >= MAX_TAB_IMAGE_TEXTURES
            || self.textures.values().map(texture_bytes).sum::<usize>() >= MAX_TAB_IMAGE_BYTES
    }

    /// Makes room for a `new_bytes` texture named `keep`: drops the least recently drawn textures that
    /// are not on screen. What is on screen is never dropped, even when it alone exceeds the budget
    /// (dropping it only makes it decode again next frame, an endless loop that blanks the page).
    fn evict_image_textures(&mut self, keep: &str, new_bytes: usize, now: u64) {
        let mut total: usize = self.textures.values().map(texture_bytes).sum();
        while self.textures.len() >= MAX_TAB_IMAGE_TEXTURES || total.saturating_add(new_bytes) > MAX_TAB_IMAGE_BYTES {
            let victim = self
                .textures
                .keys()
                .filter(|k| k.as_str() != keep)
                .map(|k| (self.texture_used.get(k).copied().unwrap_or(0), k))
                .filter(|(used, _)| !crate::engine::pdf_view::is_pinned(*used, now))
                .min_by_key(|(used, _)| *used)
                .map(|(_, k)| k.clone());
            let Some(victim) = victim else { break };
            if let Some(old) = self.textures.remove(&victim) {
                total = total.saturating_sub(texture_bytes(&old));
            }
            self.texture_used.remove(&victim);
        }
        let textures = &self.textures;
        self.texture_used.retain(|k, _| textures.contains_key(k));
    }

    /// A small (sidebar-size) texture of an image, decoded in the background the first time it is
    /// asked for. Marks it as drawn this pass.
    pub fn resolve_thumb_image(&mut self, ctx: &egui::Context, asset_name: &str) -> Option<egui::TextureId> {
        use crate::engine::asyncload::{Done, Job, Loader, THUMB_IMAGE_SIDE};
        let now = ctx.cumulative_pass_nr();
        if let Some((tex, used)) = self.thumb_images.get_mut(asset_name) {
            *used = (*used).max(now);
            return Some(tex.id());
        }
        if self.failed_images.get(asset_name).is_some_and(|t| t.elapsed() < IMAGE_RETRY_AFTER) {
            return None;
        }
        let id = self.notebook.id;
        if let Some(used) = upload_slot(ctx, "thumb_image_uploads", 6, now) {
            let finished = Loader::global().take(|d| {
                matches!(d, Done::Image { doc, name, max_side, .. }
                    if *doc == id && name == asset_name && *max_side == THUMB_IMAGE_SIDE)
            });
            if let Some(Done::Image { image, .. }) = finished.into_iter().next() {
                self.pending_thumb_images.remove(asset_name);
                let Some(image) = image else {
                    self.failed_images.insert(asset_name.to_owned(), Instant::now());
                    return None;
                };
                while self.thumb_images.len() >= MAX_TAB_THUMB_IMAGES {
                    let victim = self
                        .thumb_images
                        .iter()
                        .filter(|(k, (_, used))| k.as_str() != asset_name && !crate::engine::pdf_view::is_pinned(*used, now))
                        .min_by_key(|(_, (_, used))| *used)
                        .map(|(k, _)| k.clone());
                    let Some(victim) = victim else { break };
                    self.thumb_images.remove(&victim);
                }
                let handle = crate::engine::pdf_view::safe_load_texture(
                    ctx,
                    format!("asset_thumb_{}_{}", id, asset_name),
                    image,
                    egui::TextureOptions::LINEAR,
                )?;
                let tex_id = handle.id();
                self.thumb_images.insert(asset_name.to_owned(), (handle, now));
                ctx.data_mut(|d| d.insert_temp(egui::Id::new("thumb_image_uploads"), (now, used + 1)));
                return Some(tex_id);
            }
        } else {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::Continuous);
        }
        let stale = self.pending_thumb_images.get(asset_name).is_none_or(|t| t.elapsed() > IMAGE_RESUBMIT_AFTER);
        if stale && let Some(bytes) = self.assets.files.get_arc(asset_name) {
            self.pending_thumb_images.insert(asset_name.to_owned(), Instant::now());
            Loader::global().submit(Job::Image { doc: id, name: asset_name.to_owned(), bytes: bytes.clone(), max_side: THUMB_IMAGE_SIDE });
        }
        None
    }

    /// Forgets every decoded image texture of this document (memory trim, inactive tab, reload).
    pub fn clear_image_textures(&mut self) {
        self.textures.clear();
        self.textures.shrink_to_fit();
        self.texture_used.clear();
        self.texture_used.shrink_to_fit();
        self.pending_images.clear();
        self.thumb_images.clear();
        self.thumb_images.shrink_to_fit();
        self.pending_thumb_images.clear();
    }

    /// Drops every cached decode of one image (its bytes changed or it was removed).
    pub fn forget_image(&mut self, asset_name: &str) {
        self.textures.remove(asset_name);
        self.texture_used.remove(asset_name);
        self.pending_images.remove(asset_name);
        self.failed_images.remove(asset_name);
        self.thumb_images.remove(asset_name);
        self.pending_thumb_images.remove(asset_name);
    }
}

/// Per-document cap on full-size image textures (exceeded only by what is on screen at once).
const MAX_TAB_IMAGE_TEXTURES: usize = 24;
const MAX_TAB_IMAGE_BYTES: usize = 24 * 1024 * 1024;
/// Sidebar thumbnails are at most 256 px (256 KiB each), so 96 of them stay under 24 MiB.
const MAX_TAB_THUMB_IMAGES: usize = 96;
/// A decode that has not come back by then is asked for again (it may have been dropped by a full queue).
const IMAGE_RESUBMIT_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
/// A file that failed to decode is retried after this long (it may have been replaced or synced).
const IMAGE_RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(20);

fn texture_bytes(h: &TextureHandle) -> usize {
    let s = h.size();
    s[0].saturating_mul(s[1]).saturating_mul(4)
}

/// Per-frame upload budget shared by every document: `Some(used so far)` while a slot is free.
fn upload_slot(ctx: &egui::Context, key: &str, max: u8, now: u64) -> Option<u8> {
    let id = egui::Id::new(key);
    let (frame, used): (u64, u8) = ctx.data(|d| d.get_temp(id)).unwrap_or((0, 0));
    let used = if frame == now { used } else { 0 };
    (used < max).then_some(used)
}

/// Modal state for creating a customized Notebook.
#[derive(Debug, Clone)]
pub struct NewNotebookModal {
    pub open: bool,
    pub title: String,
    pub cover: CoverStyle,
    pub include_cover: bool,
    pub size: PaperSize,
    pub custom_width_mm: f32,
    pub custom_height_mm: f32,
    pub template: PaperTemplate,
    pub theme: PaperTheme,
    pub landscape: bool,
}

impl Default for NewNotebookModal {
    fn default() -> Self {
        Self {
            open: false,
            title: "Untitled Notebook".into(),
            cover: CoverStyle::Bright,
            include_cover: true,
            size: PaperSize::GoodNotesStandard,
            custom_width_mm: 210.0,
            custom_height_mm: 297.0,
            template: PaperTemplate::RuledNarrow,
            theme: PaperTheme::White,
            landscape: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct QuizQuestion {
    pub card_id: Uuid,
    pub question: String,
    pub answer: String,
    pub options: Vec<String>,
    pub correct_idx: usize,
    pub source_notebook_id: Option<Uuid>,
    pub source_page: Option<usize>,
}

/// Study / Flashcard review runtime state.
#[derive(Debug, Clone, Default)]
pub struct StudySessionState {
    pub flight: super::flight::Flight,
    pub selected_deck_id: Option<Uuid>,
    pub reviewing: bool,
    pub current_card_idx: usize,
    pub show_answer: bool,
    pub new_deck_title: String,
    pub new_card_q: String,
    pub new_card_a: String,
    pub quiz_mode: bool,
    pub quiz_questions: Vec<QuizQuestion>,
    pub quiz_idx: usize,
    pub quiz_score: usize,
    pub quiz_selected: Option<usize>,
    /// When false (default), review sessions use FSRS v4 scheduling; when true, classic SM-2.
    pub use_sm2: bool,
    /// Session-only Exam Mode (C012/F321): conceals answer layers and tape strips without mutating document content.
    pub exam_mode: bool,
}

/// Top-level native application state.
#[cfg(windows)]
type RecognitionRx = (
    Uuid,
    Uuid,
    u64,
    std::sync::mpsc::Receiver<Result<Vec<crate::model::ink::RecognizedInkSpan>, String>>,
);
type FormatPainterStyle = (
    RgbaColor,
    Option<RgbaColor>,
    f32,
    crate::model::ink::DashStyle,
    crate::model::ink::HatchPattern,
    crate::model::ink::ArrowHead,
    crate::model::ink::ArrowHead,
    f32,
);
type TextSelectionDrag = (usize, (f32, f32), (f32, f32));

pub struct NoteSysApp {
    print_files: Vec<tempfile::NamedTempFile>,
    /// Background export/print job, so rendering a long notebook never blocks the frame loop.
    /// Yields the toast to show and, for printing, the temp PDF to keep alive.
    export_worker: Option<std::thread::JoinHandle<ExportOutcome>>,
    pub backup_folder: Option<PathBuf>,
    backup_worker: Option<std::thread::JoinHandle<Result<(), String>>>,
    backup_due: Option<Instant>,
    pub screen: AppScreen,
    pub library: LibraryIndex,

    // Library browsing state
    pub library_sidebar_open: bool,
    pub library_section: LibrarySection,
    pub current_folder_id: Option<Uuid>,
    pub library_grid_view: bool,
    pub library_sort: LibrarySort,
    pub library_filter: LibraryFilter,
    pub library_search: String,
    pub move_target: Option<(Uuid, Option<Uuid>)>, // (notebook_id, selected_dest_folder_id)
    /// Library thumbnail textures keyed by notebook id (+ modified stamp so edits refresh them).
    pub settings_open: bool,
    pub settings_page: super::settings::SettingsPage,
    pub os_dark: bool,
    pub os_accent_cached: Option<[u8; 3]>,
    pub theme_applied_for: bool,
    pub lib_thumbs: HashMap<Uuid, (i64, Option<egui::TextureHandle>)>,
    thumb_pending: HashSet<(Uuid, i64)>,
    thumb_req_tx: Option<mpsc::Sender<(Uuid, i64, egui::Context)>>,
    thumb_res_rx: mpsc::Receiver<(Uuid, i64, Option<egui::ColorImage>)>,
    thumb_res_tx: mpsc::Sender<(Uuid, i64, Option<egui::ColorImage>)>,
    /// Search box text in the font pickers.
    pub font_filter: String,
    /// The local account (None until it is created on first launch).
    pub account: Option<crate::model::account::Account>,
    pub onboarding: super::onboarding::Onboarding,
    pub tour: Option<super::onboarding::Tour>,
    pub avatar_tex: Option<egui::TextureHandle>,
    pub avatar_checked: bool,
    pub started: std::time::Instant,
    pub account_sheet_name: String,
    pub shown_window: bool,
    /// The primary window handles launch requests forwarded by other processes.
    pub receives_launch_requests: bool,
    /// Rendered copies of the ink on dense pages (see `canvas::ink_layer`).
    pub ink_cache: super::canvas::InkCache,
    /// Writes notebooks and the library index on background threads.
    pub saver: crate::model::saver::Saver,
    /// Apex OCR background coordinator, memory budget, and last recognized page Markdown.
    pub ocr: crate::ocr::OcrCoordinator,
    pub ocr_budget: apex_ocr_core::MemoryBudget,
    pub last_ocr_markdown: Option<(Uuid, Uuid, String)>,
    pub ocr_download_rx: Option<mpsc::Receiver<Result<String, String>>>,
    /// Explicit user-triggered batch OCR queue `(notebook_id, page_index)`.
    pub manual_ocr_queue: std::collections::VecDeque<(Uuid, usize)>,
    /// Dedicated Settings-style Add Page sheet.
    pub add_page_open: bool,
    /// Accessible Translate service & sheet state.
    pub translate_open: bool,
    pub translate: crate::engine::translate::TranslateService,
    pub translate_from: crate::engine::translate::Lang,
    pub translate_to: crate::engine::translate::Lang,
    pub translate_source: String,
    pub translate_output: String,
    pub translate_error: Option<String>,
    pub translate_detected_from: Option<crate::engine::translate::Lang>,
    /// How long recent background saves took on the saver thread (newest last), for diagnostics.
    pub save_log: Vec<std::time::Duration>,
    pub library_writer: crate::model::saver::LibraryWriter,
    /// Where each page was drawn last frame (screen points) and the scale used; read by tests.
    pub last_page_rects: Vec<(usize, egui::Rect)>,
    pub last_px_per_mm: f32,
    /// Inline Math Assist: the last stroke count and stroke seen on each page, the line waiting for
    /// the pen to rest (notebook, page, stroke, time), and the answer whose steps are open.
    pub math_watch: HashMap<Uuid, (usize, Option<Uuid>)>,
    pub math_pending: Option<(Uuid, Uuid, Uuid, f64)>,
    pub math_teach: Option<Uuid>,
    /// Dev-only (break-ui): replace the library with worst-case synthetic data.
    pub lib_stress: bool,
    pub wide_glyphs_dirty: bool,
    pub new_folder_dialog_open: bool,
    /// Import sheet: chosen file, destination (false = new document) and insert position.
    pub import_sheet: Option<ImportSheet>,
    pub export_sheet: Option<ExportSheet>,
    /// "Export…" was chosen in the library for a notebook that opens in the background: show the
    /// export sheet once it has loaded.
    pub export_after_open: Option<Uuid>,
    pub toolbar_customize_open: bool,
    pub page_setup_open: bool,
    pub new_folder_name: String,
    pub new_folder_color: [u8; 3],
    pub new_workspace_name: String,
    pub rename_target: Option<(Uuid, bool, String)>, // (id, is_folder, buffer)
    pub lock_prompt: Option<LockPrompt>,
    pub master: crate::model::masterlock::MasterLock,
    pub auto_lock: crate::model::masterlock::AutoLock,
    pub new_notebook_modal: NewNotebookModal,

    // Workspace tabs & split-view
    pub open_docs: Vec<OpenDocument>,
    pub active_tab: usize,
    pub split_view: bool,
    pub split_tab: Option<usize>,
    pub split_ratio: f32,
    pub split_vertical: bool,
    pub split_focus_secondary: bool,

    // Chrome visibility
    pub sidebar_open: bool,
    pub sidebar_right: bool,
    pub sidebar_bookmarks_only: bool,
    pub sidebar_tab: SidebarTab,
    pub right_drawer: RightDrawer,
    /// Last open drawer: keeps its content on screen while the drawer slides closed.
    pub drawer_content: RightDrawer,
    pub presentation_mode: bool,
    /// 0 mirror entire screen, 1 mirror presenter page, 2 mirror full page.
    pub presentation_style: u8,

    // Tools & input state
    pub tools: ToolConfig,
    pub active_capture: Option<ActiveStrokeCapture>,
    pub zoom_window: ZoomWindowState,
    pub ruler: RulerState,
    pub laser_trail: Vec<LaserPoint>,
    /// Raw pen / touch / mouse tracker and this frame's resolved output.
    pub input: crate::engine::input::InputTracker,
    pub frame_input: crate::engine::input::FrameOutput,
    pub eraser_scratch: crate::engine::eraser::EraserScratch,
    pub input_last_pos: Option<egui::Pos2>,
    pub text_sessions: HashMap<Uuid, super::text_editor::EditorSession>,
    pub font_book: super::text_editor::FontBook,
    pub capture_t0: f64,
    pub clipboard: LassoClipboard,
    pub copied_page: Option<tempfile::NamedTempFile>,
    pub active_element_id: Option<Uuid>,
    pub new_element_name: String,
    pub new_element_collection: String,

    // Right drawer interactive state
    pub add_page_position: InsertPosition,
    pub export_range_mode: ExportRangeMode,
    pub export_range_text: String,
    pub goto_page_text: String,
    /// Page the Go to Page field currently points at; drives the floating preview card for one frame.
    pub goto_preview: Option<usize>,
    pub goto_dialog_open: bool,
    pub dict_lookup_open: bool,
    pub dict_lookup_query: String,
    /// Backdrop and appearance last handed to the compositor, so it is only asked on change.
    pub window_chrome_dark: Option<bool>,
    /// Native pen pipeline: running state, this frame's points, momentary tool actions, radial palette.
    pub pen: crate::engine::pen::PenSession,
    pub pen_installed: bool,
    pub pen_points: Vec<crate::engine::pen::PenPoint>,
    pub momentary: Vec<super::pen_actions::Momentary>,
    pub radial: Option<super::radial::RadialState>,
    pub calib: super::calibration::CalibrationState,
    /// Developer pen simulator clock.
    pub dev_sim_t: Option<f64>,
    pub new_outline_title: String,

    // On-device Math & Smart Tools state
    pub math_input: String,
    #[cfg(windows)]
    pub recognition: Option<RecognitionRx>,
    pub math_result: Option<MathSolution>,
    pub demo: Option<crate::demo::Demo>,
    pub mind_map: Option<MindMapNode>,
    pub text_summary_output: String,

    // Audio-synced ink engine & Handy-optimized Speech-to-Text Dictation
    pub audio: AudioEngine,
    pub attachment_video: super::knowledge_video::VideoPlayer,
    pub stt: crate::engine::stt::SttEngine,
    pub stt_partial: String,
    pub recording_doc: Option<Uuid>,

    // Study / Flashcards
    pub study: StudySessionState,
    pub filee: super::filee::Filee,
    pub links: super::links::Links,
    pub database_ui: super::database::DatabaseUiState,
    pub compass: super::canvas::instruments::CompassState,
    pub set_square: super::canvas::instruments::SetSquareState,
    pub handwriting_indexer: crate::engine::handwriting_index::HandwritingIndexer,
    pub blocks_open: bool,
    pub knowledge_open: bool,
    pub knowledge_tab: super::knowledge::KnowledgeTab,
    pub knowledge3: crate::engine::knowledge3::Knowledge3State,
    pub knowledge_vault: super::knowledge_vault::VaultUi,
    pub knowledge_index: crate::engine::knowledge::KnowledgeIndex,
    knowledge_roster: Option<u64>,
    knowledge_saved: HashMap<Uuid, chrono::DateTime<chrono::Utc>>,
    pub notesy: super::notesy::NotesyCompanion,
    pub cutout_job: Option<super::cutout::Job>,
    pub lan_collab: Option<crate::engine::collab_lan::LanCollabSession>,
    pub typed_clipboard: crate::engine::typed_clipboard::TypedClipboardBundle,

    // Toast notification banner & stacked Sileo ToastHost queue
    pub toast: Option<(String, Instant)>,
    /// The toast offers an Undo button (destructive actions: forgiveness over confirmation dialogs).
    pub toast_undo: bool,
    pub toast_stack: std::collections::VecDeque<ToastEntry>,
    pub toast_seq: u64,
    pub last_ingested_toast: Option<(String, Instant)>,
    pub sileo_toasts: crate::ui::sileo_toast::ToastHost<ToastAction>,
    pub sileo_ingested_seq: u64,

    // Pending actions (e.g. from toolbar -> canvas)
    pub pending_save_as_element: bool,
    pub comment_draft: String,

    // Step 2B: Dual pens, rich shape styling, format painter, Dial, LaTeX, Signatures, Webcam, Cropper, Markups, Text Select, Hyperlinks
    pub pen_slots: [crate::model::settings::PenSlotPreset; 2],
    pub active_pen_slot: usize,
    pub active_shape_dash: crate::model::ink::DashStyle,
    pub active_shape_hatch: crate::model::ink::HatchPattern,
    pub active_shape_start_arrow: crate::model::ink::ArrowHead,
    pub active_shape_end_arrow: crate::model::ink::ArrowHead,
    pub active_shape_opacity: f32,
    pub format_painter_style: Option<FormatPainterStyle>,
    pub dial: crate::engine::dial::DialController,
    pub signature_library: crate::model::signatures::SignatureLibrary,
    pub cloud: crate::cloud::manager::CloudManager,
    pub cloud_ui: super::cloud_page::CloudUi,
    pub task_store: crate::model::tasks::TaskStore,
    /// Cloud auto-save: the debounce queue and what the status line says.
    pub autosync: crate::cloud::autosync::AutoSync,
    pub autosync_batch: Vec<Uuid>,
    pub autosync_last_error: Option<String>,
    /// Dropped GoodNotes files being converted, and the last import report.
    pub notebook_opener: super::notebook_open::NotebookOpener,
    pub migration_rx: Option<std::sync::mpsc::Receiver<(crate::migrate::Report, Vec<crate::model::library::NotebookMeta>)>>,
    pub pdf_drop: Option<std::sync::mpsc::Receiver<super::transfer::PdfImportUpdate>>,
    pub pending_pdf_imports: std::collections::VecDeque<PathBuf>,
    pub migration_report: Option<crate::migrate::Report>,
    /// Names of the files being dragged over the window (for the drop overlay).
    pub drop_hover: Vec<String>,
    /// When the Recycling Bin was last checked for items past their 30 days.
    pub trash_checked: Option<Instant>,
    /// Watched folders are scanned once at start.
    pub watched_scanned: bool,
    pub show_signatures_modal: bool,
    pub sig_tab: u8,
    pub sig_name: String,
    pub sig_text: String,
    pub sig_font: String,
    pub sig_strokes: Vec<crate::model::ink::Stroke>,
    pub show_latex_modal: bool,
    pub latex_input: String,
    pub latex_error: Option<String>,
    pub editing_latex_image: Option<(usize, Uuid)>,
    pub webcam_modal_open: bool,
    pub webcam_selected_idx: u32,
    pub webcam_error: Option<String>,
    pub webcam_cameras: Vec<crate::engine::webcam::CameraDevice>,
    pub webcam_cameras_loaded: bool,
    pub crop_image_target: Option<(usize, Uuid, [f32; 4])>,
    pub pending_external_url: Option<String>,
    pub hyperlink_draft: Option<(usize, [f32; 4], u8, String, String)>,
    pub markup_query: crate::engine::markup_io::MarkupQuery,
    pub markup_custom_columns: Vec<String>,
    pub new_custom_col_name: String,
    pub markup_reply_draft: String,
    pub markup_selected_id: Option<(usize, Uuid)>,
    pub stamp_tag_filter: String,
    pub text_selection_drag: Option<TextSelectionDrag>,
    pub text_selection_rect: Option<(usize, [f32; 4])>,
    pub selected_pdf_text: String,
    pub selected_pdf_quads: Vec<[f32; 4]>,
    pub translate_pick_mode: bool,
    pub editing_pdf_override: Option<(usize, [f32; 4], String, String)>,
    pub snap: crate::engine::snap::SnapConfig,
    pub last_snap: Option<crate::engine::snap::SnapResult>,
    pub protractor: ProtractorState,
    pub protractor_drag_mode: u8,
    pub active_measure_kind: crate::model::measurements::MeasurementKind,
    pub measure_depth_real: f64,
    pub measure_draft_page: Option<usize>,
    pub measure_draft_points: Vec<(f32, f32)>,
    pub active_count_measurement_id: Option<Uuid>,
    pub calibration_modal_open: bool,
    pub calibration_pick_mode: bool,
    pub calibration_points: Vec<(f32, f32)>,
    pub calibration_known_len: f64,
    pub calibration_unit: crate::model::measurements::LengthUnit,
    pub new_viewport_name: String,
    pub new_layer_name: String,
    pub layer_rename_target: Option<(Uuid, String)>,
    pub redact_drag_start_mm: Option<(usize, (f32, f32))>,
    pub redact_draft_rect_mm: Option<(usize, [f32; 4])>,
    pub redact_fill_color: crate::model::ink::RgbaColor,
    pub redact_overlay_text: String,
    pub doc_builder_open: bool,
    pub doc_builder_selected: std::collections::BTreeSet<usize>,
    pub doc_builder_margins: [f32; 4],
    pub doc_builder_margin_color: crate::model::ink::RgbaColor,
    pub doc_builder_wm_text: String,
    pub doc_builder_wm_size: f32,
    pub doc_builder_wm_rot: f32,
    pub doc_builder_wm_opacity: f32,
    pub doc_builder_wm_above: bool,
    pub doc_builder_wm_color: crate::model::ink::RgbaColor,
    pub doc_builder_overlay_layer: String,
    pub pdf_ops_open: bool,
    pub redact_search_query: String,
    pub compress_quality: crate::engine::pdf_io::PdfQuality,
    pub compress_report: Option<String>,
    pub diff_partner_name: String,
    pub diff_results: Vec<crate::engine::pdf_ops::PageDiff>,
    pub diff_selected_page: usize,
    pub diff_preview_tex: Option<egui::TextureHandle>,
    pub custom_tpl_open: bool,
    pub custom_tpl_store: crate::model::custom_templates::CustomTemplateStore,
    pub custom_tpl_editing_id: Option<Uuid>,
    pub custom_tpl_name: String,
    pub custom_tpl_base: crate::model::document::PaperTemplate,
    pub custom_tpl_size: crate::model::document::PaperSize,
    pub custom_tpl_custom_w: f32,
    pub custom_tpl_custom_h: f32,
    pub custom_tpl_bg: crate::model::ink::RgbaColor,
    pub custom_tpl_line: crate::model::ink::RgbaColor,
    pub custom_tpl_line_spacing: f32,
}

/// Autosave waits for this much quiet after the last edit (a debounce), so ink is saved a moment
/// after the pen lifts instead of on a timer.
pub const SAVE_QUIET: std::time::Duration = std::time::Duration::from_millis(400);
/// ... but never longer than this from the first unsaved change, however busy the writing.
pub const SAVE_LONGEST: std::time::Duration = std::time::Duration::from_secs(3);

impl NoteSysApp {
    /// Apply a side-button event from the pen. `fallback` is where the radial palette opens when
    /// the pen position is unknown.
    pub fn apply_barrel_event(&mut self, ev: crate::engine::pen::BarrelEvent, fallback: egui::Pos2) {
        use crate::engine::pen::BarrelEvent::*;
        use super::pen_actions::{Fired, begin, end, fire};
        match ev {
            Begin(a) => begin(&mut self.tools, &mut self.momentary, a),
            End(a) => {
                // Smart Lasso: letting go of the button must not throw the selection away. While a
                // selection (or a loop still being drawn) exists the Lasso tool stays active so it
                // can be moved, resized and shown with its frame; any other tool choice ends it.
                let keep_lasso = a == crate::engine::pen::PenAction::SmartLasso
                    && self.active_doc().is_some_and(|d| !d.lasso.is_empty() || !d.lasso_polygon.is_empty());
                if keep_lasso {
                    if let Some(i) = self.momentary.iter().rposition(|m| m.action == a) {
                        self.momentary.remove(i);
                    }
                    self.tools.lasso_return = Some(self.tools.previous_pen_tool);
                    self.tools.active_tool = ActiveTool::Lasso;
                } else {
                    end(&mut self.tools, &mut self.momentary, a)
                }
            }
            Fire(a) => match fire(&mut self.tools, a) {
                Fired::OpenRadial => {
                    // Pressing the same button again closes it.
                    self.radial = match self.radial {
                        Some(_) => None,
                        None => Some(super::radial::RadialState { center: self.pen.pos.unwrap_or(fallback) }),
                    };
                }
                Fired::Undo => super::toolbar_view::perform_undo(self),
                Fired::Nothing => {}
            },
        }
    }

    /// The preferences that persist across launches.
    pub fn prefs(&self) -> crate::prefs::Prefs {
        crate::prefs::Prefs {
            backup_folder: self.backup_folder.clone(),
            theme_mode: self.tools.theme_mode,
            reduce_motion: Some(self.tools.reduce_motion),
            low_power: Some(self.tools.low_power),
            auto_upscale_images: self.tools.auto_upscale_images,
            ui_scale: self.tools.ui_scale,
            backdrop: self.tools.backdrop,
            mica_tint: self.tools.mica_tint,
            pen: self.pen.cfg,
            pressure_curve: self.tools.pressure_curve,
            pressure_bezier: self.tools.pressure_bezier,
            pressure_enabled: self.tools.pressure_enabled,
            tilt_sensitivity: self.tools.tilt_sensitivity,
            accent_color: self.tools.accent_color,
            vibrancy: self.tools.vibrancy,
            ui_font: self.tools.ui_font.clone(),
            app_language: self.tools.app_language.clone(),
            recognition_language: self.tools.recognition_language.clone(),
            writing_feel: self.tools.writing_feel,
            index_handwriting: self.tools.index_handwriting,
            compact_lzx_saves: crate::model::nsn::default_compact_lzx(),
            pull_to_add_page: self.tools.pull_to_add_page,
            show_hover_preview: self.tools.show_hover_preview,
            default_scroll_horizontal: self.tools.default_scroll_horizontal,
            zoom_auto_advance: self.tools.zoom_auto_advance,
            auto_open_imported: self.tools.auto_open_imported,
            open_docs_as_tabs: self.tools.open_docs_as_tabs,
            page_color_mode: self.tools.page_color_mode,
            show_annotations: self.tools.show_annotations,
            toolbar_order: self.tools.toolbar_order.clone(),
            toolbar_hidden: self.tools.toolbar_hidden.clone(),
            last_viewed_pages: self.notebook_opener.export_persisted_pages(),
        }
        .clamped()
    }

    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::with_context(&cc.egui_ctx, cc.storage)
    }

    /// The same app on a bare egui context (no window), for the benchmarks and tests.
    pub fn with_context(ctx: &egui::Context, storage: Option<&dyn eframe::Storage>) -> Self {
        // Notebooks saved by older versions are converted to .notesysnote asynchronously so startup never stalls.
        #[cfg(test)]
        let _ = crate::model::archive::migrate_legacy_notebooks();
        #[cfg(not(test))]
        let _ = std::thread::Builder::new()
            .name("notesys-legacy-migrate".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(|| {
                let _ = crate::model::archive::migrate_legacy_notebooks();
            });
        crate::model::brushes::load_library();
        super::theme::apply_theme(ctx);
        crate::engine::asyncload::Loader::global().set_wake(Box::new({
            let c = ctx.clone();
            move || c.request_repaint()
        }));
        let prefs = crate::prefs::Prefs::load(storage);
        let library = load_library_index();
        let (thumb_res_tx, thumb_res_rx) = mpsc::channel();
        Self {
            print_files: Vec::new(),
            export_worker: None,
            backup_folder: prefs.backup_folder.clone(),
            backup_worker: None,
            backup_due: prefs.backup_folder.as_ref().map(|_| Instant::now()),
            screen: AppScreen::Library,
            library,
            library_sidebar_open: true,
            library_section: LibrarySection::Documents,
            current_folder_id: None,
            library_grid_view: true,
            library_sort: LibrarySort::Date,
            library_filter: LibraryFilter::All,
            library_search: String::new(),
            move_target: None,
            settings_open: false,
            settings_page: Default::default(),
            os_dark: false,
            os_accent_cached: super::theme::os_accent(),
            theme_applied_for: false,
            lib_thumbs: HashMap::default(),
            thumb_pending: HashSet::default(),
            thumb_req_tx: None,
            thumb_res_rx,
            thumb_res_tx,
            font_filter: String::new(),
            account: crate::model::account::Account::load(),
            onboarding: Default::default(),
            tour: None,
            avatar_tex: None,
            avatar_checked: false,
            started: std::time::Instant::now(),
            account_sheet_name: String::new(),
            shown_window: false,
            receives_launch_requests: false,
            ink_cache: super::canvas::InkCache::new(ctx),
            save_log: Vec::new(),
            saver: crate::model::saver::Saver::new(Some(Box::new({
                let c = ctx.clone();
                move || c.request_repaint()
            }))),
            library_writer: crate::model::saver::LibraryWriter::new(),
            ocr: crate::ocr::OcrCoordinator::new(Some(std::sync::Arc::new({
                let c = ctx.clone();
                move || c.request_repaint()
            }))),
            ocr_budget: apex_ocr_core::MemoryBudget::IGpu512MB,
            last_ocr_markdown: None,
            ocr_download_rx: None,
            manual_ocr_queue: std::collections::VecDeque::new(),
            add_page_open: false,
            translate_open: false,
            translate: crate::engine::translate::TranslateService::new(Some(std::sync::Arc::new({
                let c = ctx.clone();
                move || c.request_repaint()
            }))),
            translate_from: crate::engine::translate::Lang::Auto,
            translate_to: crate::engine::translate::Lang::English,
            translate_source: String::new(),
            translate_output: String::new(),
            translate_error: None,
            translate_detected_from: None,
            last_page_rects: Vec::new(),
            last_px_per_mm: 1.0,
            math_watch: Default::default(),
            math_pending: None,
            math_teach: None,
            lib_stress: false,
            wide_glyphs_dirty: true,
            new_folder_dialog_open: false,
            import_sheet: None,
            export_sheet: None,
            export_after_open: None,
            toolbar_customize_open: false,
            page_setup_open: false,
            new_folder_name: String::new(),
            new_folder_color: [56, 182, 230],
            new_workspace_name: String::new(),
            rename_target: None,
            lock_prompt: None,
            master: crate::model::masterlock::MasterLock::load(),
            auto_lock: Default::default(),
            new_notebook_modal: NewNotebookModal::default(),
            open_docs: Vec::new(),
            active_tab: 0,
            split_view: false,
            split_tab: None,
            split_ratio: 0.5,
            split_vertical: false,
            split_focus_secondary: false,
            sidebar_open: false,
            sidebar_right: false,
            sidebar_bookmarks_only: false,
            sidebar_tab: SidebarTab::Thumbnails,
            right_drawer: RightDrawer::None,
            drawer_content: RightDrawer::None,
            presentation_mode: false,
            presentation_style: 1,
            tools: {
                let d = ToolConfig::default();
                ToolConfig {
                    theme_mode: prefs.theme_mode,
                    reduce_motion: prefs.reduce_motion.unwrap_or(d.reduce_motion),
            low_power: prefs.low_power.unwrap_or(d.low_power),
            auto_upscale_images: prefs.auto_upscale_images,
                    ui_scale: prefs.ui_scale,
                    backdrop: prefs.backdrop,
                    mica_tint: prefs.mica_tint,
                    pressure_curve: prefs.pressure_curve,
                    pressure_bezier: prefs.pressure_bezier,
                    pressure_enabled: prefs.pressure_enabled,
                    tilt_sensitivity: prefs.tilt_sensitivity,
                    accent_color: prefs.accent_color,
                    vibrancy: prefs.vibrancy,
                    ui_font: prefs.ui_font.clone(),
                    app_language: prefs.app_language.clone(),
            recognition_language: prefs.recognition_language.clone(),
                    writing_feel: prefs.writing_feel,
                    index_handwriting: prefs.index_handwriting,
                    pull_to_add_page: prefs.pull_to_add_page,
                    show_hover_preview: prefs.show_hover_preview,
                    default_scroll_horizontal: prefs.default_scroll_horizontal,
                    zoom_auto_advance: prefs.zoom_auto_advance,
                    auto_open_imported: prefs.auto_open_imported,
                    open_docs_as_tabs: prefs.open_docs_as_tabs,
                    page_color_mode: prefs.page_color_mode,
                    show_annotations: prefs.show_annotations,
                    toolbar_order: prefs.toolbar_order.clone(),
                    toolbar_hidden: prefs.toolbar_hidden.clone(),
                    ..d
                }
            },
            active_capture: None,
            zoom_window: ZoomWindowState::default(),
            ruler: RulerState::default(),
            laser_trail: Vec::new(),
            input: Default::default(),
            frame_input: Default::default(),
            eraser_scratch: Default::default(),
            input_last_pos: None,
            text_sessions: HashMap::default(),
            font_book: Default::default(),
            capture_t0: 0.0,
            clipboard: LassoClipboard::default(),
            copied_page: None,
            active_element_id: None,
            new_element_name: "My Sticker".into(),
            new_element_collection: "Custom".into(),
            add_page_position: InsertPosition::After,
            export_range_mode: ExportRangeMode::AllPages,
            export_range_text: "1-1".into(),
            goto_page_text: "1".into(),
            goto_preview: None,
            goto_dialog_open: false,
            dict_lookup_open: false,
            dict_lookup_query: String::new(),
            window_chrome_dark: None,
            pen: crate::engine::pen::PenSession::new(
                prefs.pen,
                crate::engine::pen::PressureResponse { curve: prefs.pressure_curve, bezier: prefs.pressure_bezier, enabled: prefs.pressure_enabled },
            ),
            pen_installed: false,
            pen_points: Vec::new(),
            momentary: Vec::new(),
            radial: None,
            calib: Default::default(),
            dev_sim_t: None,
            new_outline_title: String::new(),
            math_input: "2x + 5 = 17".into(),
            #[cfg(windows)]
            recognition: None,
            math_result: None,
            demo: None,
            mind_map: None,
            text_summary_output: String::new(),
            recording_doc: None,
            audio: AudioEngine::default(),
            attachment_video: Default::default(),
            stt: crate::engine::stt::SttEngine::new(Some(std::sync::Arc::new({
                let c = ctx.clone();
                move || c.request_repaint()
            }))),
            stt_partial: String::new(),
            study: StudySessionState::default(),
            filee: Default::default(),
            links: Default::default(),
            database_ui: Default::default(),
            compass: Default::default(),
            set_square: Default::default(),
            handwriting_indexer: Default::default(),
            blocks_open: false,
            knowledge_open: false,
            knowledge_tab: super::knowledge::KnowledgeTab::default(),
            knowledge3: Default::default(),
            knowledge_vault: Default::default(),
            knowledge_index: crate::engine::knowledge::KnowledgeIndex::default(),
            knowledge_roster: None,
            knowledge_saved: HashMap::default(),
            notesy: Default::default(),
            cutout_job: None,
            lan_collab: None,
            typed_clipboard: Default::default(),
            toast: None,
            toast_undo: false,
            toast_stack: std::collections::VecDeque::new(),
            toast_seq: 0,
            last_ingested_toast: None,
            sileo_toasts: crate::ui::sileo_toast::ToastHost::default(),
            sileo_ingested_seq: 0,
            pending_save_as_element: false,
            comment_draft: String::new(),
            pen_slots: [
                crate::model::settings::PenSlotPreset::default(),
                crate::model::settings::PenSlotPreset {
                    tool: crate::model::ink::PenTool::BallpointPen,
                    color: RgbaColor::rgb(30, 125, 245),
                    width_mm: 0.9,
                    grade: crate::engine::graphite::PencilGrade::Hb,
                },
            ],
            active_pen_slot: 0,
            active_shape_dash: crate::model::ink::DashStyle::Solid,
            active_shape_hatch: crate::model::ink::HatchPattern::None,
            active_shape_start_arrow: crate::model::ink::ArrowHead::None,
            active_shape_end_arrow: crate::model::ink::ArrowHead::None,
            active_shape_opacity: 1.0,
            format_painter_style: None,
            dial: crate::engine::dial::DialController::new(),
            signature_library: crate::model::signatures::SignatureLibrary::load(),
            cloud: crate::cloud::manager::CloudManager::new(&crate::cloud::cloud_dir()),
            cloud_ui: Default::default(),
            task_store: {
                crate::cloud::tasks_seal::install();
                crate::model::tasks::TaskStore::load()
            },
            autosync: Default::default(),
            autosync_batch: Vec::new(),
            autosync_last_error: None,
            notebook_opener: {
                let mut opener = super::notebook_open::NotebookOpener::default();
                opener.load_persisted_pages(&prefs.last_viewed_pages);
                opener
            },
            migration_rx: None,
            pdf_drop: None,
            pending_pdf_imports: std::collections::VecDeque::new(),
            migration_report: None,
            drop_hover: Vec::new(),
            trash_checked: None,
            watched_scanned: false,
            show_signatures_modal: false,
            sig_tab: 0,
            sig_name: "My Signature".to_string(),
            sig_text: "NoteSys User".to_string(),
            sig_font: "Georgia".to_string(),
            sig_strokes: Vec::new(),
            show_latex_modal: false,
            latex_input: r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}".to_string(),
            latex_error: None,
            editing_latex_image: None,
            webcam_modal_open: false,
            webcam_selected_idx: 0,
            webcam_error: None,
            webcam_cameras: Vec::new(),
            webcam_cameras_loaded: false,
            crop_image_target: None,
            pending_external_url: None,
            hyperlink_draft: None,
            markup_query: crate::engine::markup_io::MarkupQuery::default(),
            markup_custom_columns: vec!["Status".to_string()],
            new_custom_col_name: String::new(),
            markup_reply_draft: String::new(),
            markup_selected_id: None,
            stamp_tag_filter: String::new(),
            text_selection_drag: None,
            text_selection_rect: None,
            selected_pdf_text: String::new(),
            selected_pdf_quads: Vec::new(),
            translate_pick_mode: false,
            editing_pdf_override: None,
            snap: crate::engine::snap::SnapConfig::default(),
            last_snap: None,
            protractor: ProtractorState::default(),
            protractor_drag_mode: 0,
            active_measure_kind: crate::model::measurements::MeasurementKind::LinearLength,
            measure_depth_real: 1.0,
            measure_draft_page: None,
            measure_draft_points: Vec::new(),
            active_count_measurement_id: None,
            calibration_modal_open: false,
            calibration_pick_mode: false,
            calibration_points: Vec::new(),
            calibration_known_len: 10.0,
            calibration_unit: crate::model::measurements::LengthUnit::Meters,
            new_viewport_name: String::new(),
            new_layer_name: String::new(),
            layer_rename_target: None,
            redact_drag_start_mm: None,
            redact_draft_rect_mm: None,
            redact_fill_color: crate::model::ink::RgbaColor::rgb(18, 18, 22),
            redact_overlay_text: "REDACTED".to_string(),
            doc_builder_open: false,
            doc_builder_selected: Default::default(),
            doc_builder_margins: [10.0, 10.0, 10.0, 10.0],
            doc_builder_margin_color: crate::model::ink::RgbaColor::rgb(255, 255, 255),
            doc_builder_wm_text: "CONFIDENTIAL".to_string(),
            doc_builder_wm_size: 42.0,
            doc_builder_wm_rot: -35.0,
            doc_builder_wm_opacity: 0.18,
            doc_builder_wm_above: true,
            doc_builder_wm_color: crate::model::ink::RgbaColor::rgb(190, 30, 45),
            doc_builder_overlay_layer: "Overlay".to_string(),
            pdf_ops_open: false,
            redact_search_query: String::new(),
            compress_quality: crate::engine::pdf_io::PdfQuality::Balanced,
            compress_report: None,
            diff_partner_name: String::new(),
            diff_results: Vec::new(),
            diff_selected_page: 0,
            diff_preview_tex: None,
            custom_tpl_open: false,
            custom_tpl_store: crate::model::custom_templates::CustomTemplateStore::load(),
            custom_tpl_editing_id: None,
            custom_tpl_name: "My Custom Paper".to_string(),
            custom_tpl_base: crate::model::document::PaperTemplate::RuledMedium,
            custom_tpl_size: crate::model::document::PaperSize::A4,
            custom_tpl_custom_w: 210.0,
            custom_tpl_custom_h: 297.0,
            custom_tpl_bg: crate::model::ink::RgbaColor::rgb(255, 255, 255),
            custom_tpl_line: crate::model::ink::RgbaColor::rgb(198, 212, 232),
            custom_tpl_line_spacing: 7.0,
        }
    }

    /// Infer a semantic [`ToastKind`] from a toast message string.
    pub fn classify_toast_kind(msg: &str) -> ToastKind {
        let lower = msg.to_lowercase();
        if ["error", "failed", "cannot", "invalid", "corrupt"].iter().any(|w| lower.contains(*w)) {
            ToastKind::Error
        } else if ["warning", "warn", "low", "missing", "unavailable"].iter().any(|w| lower.contains(*w)) {
            ToastKind::Warning
        } else if ["import", "convert", "task complete", "flight complete", "landed", "unlocked"]
            .iter()
            .any(|w| lower.contains(*w))
        {
            ToastKind::Milestone
        } else if super::orb::is_success_message(msg) {
            ToastKind::Success
        } else {
            ToastKind::Info
        }
    }

    /// Enqueue a Sonner-style stacked toast and keep legacy `app.toast` mirrored.
    pub fn push_toast(&mut self, msg: impl Into<String>, kind: ToastKind) {
        let message = msg.into();
        let now = Instant::now();
        self.toast_seq = self.toast_seq.saturating_add(1);
        let duration_s = match kind {
            ToastKind::Error => 4.8,
            ToastKind::Milestone => 4.2,
            _ if self.toast_undo => 5.0,
            _ => 3.4,
        };
        let entry = ToastEntry {
            id: self.toast_seq,
            message: message.clone(),
            kind,
            created: now,
            duration_s,
            undo_available: self.toast_undo,
        };
        if self.toast_stack.len() >= 6 {
            self.toast_stack.pop_back();
        }
        self.toast_stack.push_front(entry);
        self.toast = Some((message.clone(), now));
        self.last_ingested_toast = Some((message, now));
    }

    /// Synchronize legacy `app.toast = Some(...)` writes into `toast_stack` without duplicating.
    pub fn sync_toast_stack(&mut self) {
        match (&self.toast, &self.last_ingested_toast) {
            (Some((msg, ts)), prev) if prev.as_ref() != Some(&(msg.clone(), *ts)) => {
                let kind = Self::classify_toast_kind(msg);
                self.toast_seq = self.toast_seq.saturating_add(1);
                let duration_s = if self.toast_undo { 5.0 } else if kind == ToastKind::Error { 4.8 } else { 3.4 };
                if self.toast_stack.len() >= 6 {
                    self.toast_stack.pop_back();
                }
                self.toast_stack.push_front(ToastEntry {
                    id: self.toast_seq,
                    message: msg.clone(),
                    kind,
                    created: *ts,
                    duration_s,
                    undo_available: self.toast_undo,
                });
                self.last_ingested_toast = Some((msg.clone(), *ts));
            }
            (None, Some(_)) => {
                self.last_ingested_toast = None;
            }
            _ => {}
        }
    }

    #[cfg(windows)]
    pub fn recognize_page(&mut self, ctx: egui::Context) {
        if self.recognition.is_some() { return; }
        let Some(doc) = self.active_doc() else {return};
        let Some(page) = doc.notebook.pages.get(doc.active_page) else { return };
        let ink = page.strokes.clone();
        let (tx,rx) = std::sync::mpsc::channel();
        self.recognition = Some((doc.notebook.id,page.id,doc.notebook.revision,rx));
        std::thread::spawn(move || {
            let _ = tx.send(crate::engine::recognition::recognize(&ink));
            ctx.request_repaint();
        });
    }

    #[cfg(windows)]
    pub fn finish_recognition(&mut self) {
        let Some((doc_id,page_id,revision,rx)) = &self.recognition else {return};
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Recognition worker stopped".into()),
        };
        let target = (*doc_id,*page_id,*revision);
        self.recognition = None;
        let Ok(spans) = result else { self.notify(result.unwrap_err()); return; };
        let Some(doc) = self.open_docs.iter_mut().find(|d| d.notebook.id == target.0 && d.notebook.revision == target.2) else {
            self.notify("Document changed during recognition. Run recognition again."); return;
        };
        let Some(i) = doc.notebook.pages.iter().position(|p|p.id == target.1) else {return};
        let count = spans.len();
        doc.push_undo_snapshot(i);
        doc.notebook.pages[i].recognized_ink = spans;
        doc.notebook.pages[i].bump_dirty();
        self.notify(format!("Recognized {count} handwriting groups"));
    }

    pub fn request_thumbnail(&mut self, ctx: &egui::Context, id: Uuid, stamp: i64) {
        if !self.thumb_pending.insert((id, stamp)) {
            return;
        }
        let tx = self.thumb_req_tx.get_or_insert_with(|| {
            let (req_tx, req_rx) = mpsc::channel::<(Uuid, i64, egui::Context)>();
            let res_tx = self.thumb_res_tx.clone();
            let _ = std::thread::Builder::new()
                .name("thumb-loader".into())
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                while let Ok((nb_id, ts, c)) = req_rx.recv() {
                    let img = crate::model::archive::load_first_thumbnail_png(nb_id)
                        .and_then(|bytes| image::load_from_memory(&bytes).ok())
                        .and_then(|decoded| {
                            let bounded = if decoded.width() > 512 || decoded.height() > 512 {
                                decoded.thumbnail(512, 512)
                            } else {
                                decoded
                            };
                            let rgba = bounded.to_rgba8();
                            let sz = [rgba.width() as usize, rgba.height() as usize];
                            crate::engine::pdf_view::safe_color_image_rgba(sz, rgba.as_raw())
                        });
                    if res_tx.send((nb_id, ts, img)).is_err() {
                        break;
                    }
                    c.request_repaint();
                }
            });
            req_tx
        });
        let _ = tx.send((id, stamp, ctx.clone()));
    }

    pub fn poll_thumbs(&mut self, ctx: &egui::Context) {
        while let Ok((id, stamp, img)) = self.thumb_res_rx.try_recv() {
            self.thumb_pending.remove(&(id, stamp));
            let stale = self.lib_thumbs.get(&id).is_some_and(|(existing, _)| *existing > stamp);
            if stale {
                continue;
            }
            let tex = img.and_then(|ci| {
                crate::engine::pdf_view::safe_load_texture(ctx, format!("thumb_{id}"), ci, egui::TextureOptions::LINEAR)
            });
            self.lib_thumbs.insert(id, (stamp, tex));
        }
    }

    pub fn notify(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        self.toast_undo = false;
    }

    /// Toast with an Undo button, for actions that remove the user's work.
    pub fn notify_undoable(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
        self.toast_undo = true;
    }

    /// Hand the library index to the background writer (the newest one wins; a failure is reported
    /// on a later frame by `poll_saves`). Call `library_writer.flush()` before anything reads the file.
    pub fn persist_library(&mut self) {
        // Stamp items that just went into the Recycling Bin (their 30 days start now).
        let _ = crate::cloud::trash::reconcile(&mut self.library, chrono::Utc::now());
        self.wide_glyphs_dirty = true;
        self.library_writer.write(self.library.clone());
        if self.backup_folder.is_some() && self.backup_due.is_none() {
            self.backup_due = Some(Instant::now() + std::time::Duration::from_secs(30));
        }
    }

    /// Start a background save of every open document that has unsaved changes and has waited long
    /// enough. Never while a stroke is being drawn. Costs the UI thread one snapshot per document.
    /// Release decoded image textures, full-page PDF textures, and quadtrees from inactive tabs
    /// to keep OneNote-grade RAM even with multiple PDFs/notebooks open.
    pub fn evict_inactive_tab_textures(&mut self) {
        if self.open_docs.len() <= 1 {
            return;
        }
        let active = self.active_tab;
        let secondary = if self.split_view { self.split_tab } else { None };
        let mut evicted = false;
        for (i, doc) in self.open_docs.iter_mut().enumerate() {
            if i != active && Some(i) != secondary {
                if !doc.textures.is_empty() || !doc.thumb_images.is_empty() {
                    doc.clear_image_textures();
                    evicted = true;
                }
                if doc.pdf_view.has_full_page_textures() {
                    doc.pdf_view.trim_full_pages();
                    evicted = true;
                }
                if doc.quadtrees.iter().any(|q| q.is_some()) {
                    for slot in &mut doc.quadtrees {
                        *slot = None;
                    }
                    evicted = true;
                }
            }
        }
        if evicted {
            crate::perf::trim_working_set_throttled();
        }
        let budget = crate::perf::HardwareBudget::current();
        if crate::engine::pdf_view::global_pdf_texture_bytes() > budget.pdf_global_cache_max_bytes {
            let per_tab_pressure_cap = (budget.pdf_cache_max_bytes / 2).max(4 * 1024 * 1024);
            for doc in &mut self.open_docs {
                if doc.pdf_view.total_bytes() > per_tab_pressure_cap {
                    doc.pdf_view.trim_to_budget(per_tab_pressure_cap);
                }
            }
        }
    }

    /// Release GPU & spatial caches when leaving the workspace or minimizing the window.
    pub fn trim_memory_caches(&mut self, ctx: &egui::Context, deep_minimized: bool) {
        self.evict_inactive_tab_textures();
        if deep_minimized || self.screen == AppScreen::Library {
            for doc in &mut self.open_docs {
                if !doc.textures.is_empty() || !doc.thumb_images.is_empty() {
                    doc.clear_image_textures();
                }
                if deep_minimized {
                    doc.pdf_view.clear();
                } else {
                    doc.pdf_view.trim_full_pages();
                }
                for slot in &mut doc.quadtrees {
                    *slot = None;
                }
            }
            self.ink_cache.clear();
            crate::engine::ink_chunks::clear();
            crate::engine::smoothing::stroke_cache_clear();
            super::glass_controls::clear_lens_cache();
        }
        let flight_open = self.study.flight.is_panel_open() || self.study.flight.is_active();
        super::flight::clear_atlas_cache_if_closed(ctx, flight_open);
        crate::perf::trim_working_set_throttled();
    }

    pub fn autosave_tick(&mut self, now: Instant) {
        self.evict_inactive_tab_textures();
        for d in self.open_docs.iter_mut() {
            d.track_edits(now);
        }
    }

    /// Toggle Exam Mode (C012/F321): hides all Answer/Explanation layers and re-conceals study tape
    /// strips on the active notebook for independent recall; exiting restores answers without deleting data.
    pub fn toggle_exam_mode(&mut self) {
        self.study.exam_mode = !self.study.exam_mode;
        let entering = self.study.exam_mode;
        if let Some(doc) = self.active_doc_mut() {
            crate::model::layers::set_answer_layers_visible(&mut doc.notebook, !entering);
            if entering {
                for pg in &mut doc.notebook.pages {
                    for strip in &mut pg.tape_strips {
                        strip.revealed = false;
                    }
                }
            }
            doc.notebook.touch();
        }
        self.notify(if entering {
            "Exam Mode ON — Answer layers & study tape concealed"
        } else {
            "Exam Mode OFF — Answers restored"
        });
    }

    /// Save the currently open tabs, split-screen reference, and selected study deck as a Subject Workspace (C024).
    pub fn save_subject_workspace(&mut self, name: impl Into<String>) {
        let name = name.into().trim().to_string();
        if name.is_empty() || self.open_docs.is_empty() {
            return;
        }
        let notebook_ids: Vec<Uuid> = self.open_docs.iter().map(|d| d.notebook.id).collect();
        let split_notebook_id = self
            .split_tab
            .and_then(|i| self.open_docs.get(i))
            .map(|d| d.notebook.id);
        let profile = crate::model::library::SubjectWorkspaceProfile {
            id: Uuid::new_v4(),
            name: name.clone(),
            notebook_ids,
            split_view: self.split_view,
            split_notebook_id,
            study_deck_id: self.study.selected_deck_id,
            saved_at: chrono::Utc::now(),
        };
        if let Some(slot) = self
            .library
            .subject_workspaces
            .iter_mut()
            .find(|w| w.name.eq_ignore_ascii_case(&name))
        {
            *slot = profile;
        } else {
            self.library.subject_workspaces.push(profile);
        }
        self.persist_library();
        self.notify(format!("Saved Subject Study Workspace '{name}'"));
    }

    /// Restore a saved Subject Study Workspace (tabs, split pane, and linked study deck) (C024).
    pub fn restore_subject_workspace(&mut self, workspace_id: Uuid) {
        let Some(profile) = self
            .library
            .subject_workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .cloned()
        else {
            return;
        };
        let last_idx = profile.notebook_ids.len().saturating_sub(1);
        for (i, &nb_id) in profile.notebook_ids.iter().enumerate() {
            self.open_notebook_queued(nb_id, None, i == last_idx);
        }
        self.study.selected_deck_id = profile.study_deck_id;
        if profile.split_view
            && let Some(sid) = profile.split_notebook_id
        {
            if let Some(pos) = self.open_docs.iter().position(|d| d.notebook.id == sid) {
                self.split_view = true;
                self.split_tab = Some(pos);
                self.notebook_opener.clear_pending_split();
            } else {
                self.notebook_opener.set_pending_split(Some(sid));
            }
        }
        self.notify(format!("Restored Subject Workspace '{}'", profile.name));
    }

    /// Flush deferred rich-text formatting runs from active `EditorSession`s into their notebooks.
    pub fn flush_text_sessions(&mut self) {
        for doc in &mut self.open_docs {
            if let Some(sess) = self.text_sessions.get_mut(&doc.notebook.id) {
                sess.flush_into_notebook(&mut doc.notebook);
            }
        }
    }

    /// Take a snapshot of the document and queue it for the saver thread. Edits after this call are
    /// not in the snapshot; the document is marked dirty again by them and saved next time.
    pub fn begin_background_save(&mut self, tab_idx: usize) {
        if let Some(id) = self.open_docs.get(tab_idx).map(|d| d.notebook.id)
            && let Some(sess) = self.text_sessions.get_mut(&id)
        {
            sess.flush_into_notebook(&mut self.open_docs[tab_idx].notebook);
        }
        let Some(doc) = self.open_docs.get_mut(tab_idx) else {
            return;
        };
        if !doc.unhydrated_pages.is_empty() {
            doc.dirty = true;
            return;
        }
        if let Some(meta) = self.library.notebooks.iter().find(|n| n.id == doc.notebook.id) {
            doc.notebook.folder_id = meta.folder_id;
            doc.notebook.workspace.clone_from(&meta.workspace);
            doc.notebook.favorite = meta.favorite;
            doc.notebook.trashed = meta.trashed;
        }
        let id = doc.notebook.id;
        let rev = doc.notebook.revision;
        let job = crate::model::saver::Job {
            id,
            path: notebook_archive_path(id),
            notebook: doc.notebook.clone(),
            assets: doc.assets.files.clone(),
            rev,
        };
        doc.dirty = false;
        doc.save_status = SaveStatus::Saving { rev };
        doc.last_saved = Instant::now();
        self.saver.submit(job);
    }

    /// Non-blocking manual save (`Ctrl+S`): enqueues immediately onto the single serialized `Saver`
    /// worker (<1 ms UI latency) with live status feedback and zero competing writes.
    pub fn save_open_doc_async(&mut self, tab_idx: usize) {
        if tab_idx < self.open_docs.len() {
            self.begin_background_save(tab_idx);
        }
    }

    /// Apply finished background saves (call every frame; it only takes a lock and drains a list).
    pub fn poll_saves(&mut self) {
        for outcome in self.saver.drain() {
            self.save_log.push(outcome.took);
            if self.save_log.len() > 32 {
                self.save_log.remove(0);
            }
            match outcome.result {
                Ok(saved) => {
                    if let Some(d) = self.open_docs.iter_mut().find(|d| d.notebook.id == outcome.id) {
                        d.saved_rev = d.saved_rev.max(outcome.rev);
                        // Older revisions never clear `dirty` when newer edits landed mid-save,
                        // and `save_status` never stays stuck in `Saving`.
                        if !d.dirty && d.notebook.revision <= outcome.rev {
                            d.dirty = false;
                            d.save_status = SaveStatus::Saved { rev: outcome.rev };
                        } else {
                            d.dirty = true;
                            d.save_status = SaveStatus::Idle;
                        }
                    }
                    self.merge_saved_meta(saved.meta);
                }
                Err(e) => {
                    if let Some(d) = self.open_docs.iter_mut().find(|d| d.notebook.id == outcome.id) {
                        d.dirty = true;
                        d.save_status = SaveStatus::Failed { rev: outcome.rev, error: e.clone() };
                        d.last_saved = Instant::now().checked_sub(std::time::Duration::from_secs(15)).unwrap_or_else(Instant::now);
                    }
                    self.notify(format!("Save error: {e}"));
                }
            }
        }
        if let Some(e) = self.library_writer.take_error() {
            self.notify(format!("Failed to save library: {e}"));
        }
    }

    /// Wait for queued and running background saves and apply their results.
    pub fn finish_background_saves(&mut self, timeout: std::time::Duration) {
        self.saver.wait_all(timeout);
        self.poll_saves();
    }

    fn merge_saved_meta(&mut self, mut meta: crate::model::library::NotebookMeta) {
        if let Some(existing) = self.library.notebooks.iter_mut().find(|n| n.id == meta.id) {
            meta.folder_id = existing.folder_id;
            meta.workspace.clone_from(&existing.workspace);
            meta.favorite = existing.favorite;
            meta.trashed = existing.trashed;
            meta.pos = existing.pos; // keep the card where the user put it
            *existing = meta;
        } else {
            self.library.notebooks.push(meta);
        }
        self.persist_library();
    }

    /// Save one document through the single serialized `Saver` worker and wait for durable completion
    /// (closing a tab, exporting, cloud sync, quitting). Never races with a competing caller write.
    pub fn save_open_doc(&mut self, tab_idx: usize) {
        let Some(id) = self.open_docs.get(tab_idx).map(|d| d.notebook.id) else {
            return;
        };
        self.begin_background_save(tab_idx);
        let settled = self.saver.wait_for_doc(id, std::time::Duration::from_secs(60));
        self.poll_saves();
        if !settled {
            if let Some(doc) = self.open_docs.get_mut(tab_idx) {
                doc.dirty = true;
                doc.save_status = SaveStatus::Failed {
                    rev: doc.notebook.revision,
                    error: "Save timed out waiting for worker".into(),
                };
            }
            self.notify("Save timed out — edits remain open; click Retry before closing.");
        }
    }

    pub fn finish_recording(&mut self) {
        if let Some((clip_id, wav_bytes, duration_ms)) = self.audio.stop_recording() {
            let asset_name = format!("audio_{clip_id}.wav");
            if let Some(doc) = self.open_docs.iter_mut().find(|d| Some(d.notebook.id) == self.recording_doc) {
                let num = doc.notebook.audio_clips.len() + 1;
                doc.assets.files.insert(asset_name.clone(), wav_bytes);
                doc.notebook.audio_clips.push(crate::model::document::AudioClip {
                    id: clip_id,
                    asset_name,
                    label: format!("Recording #{num}"),
                    duration_ms,
                    created_at: chrono::Utc::now(),
                    bookmarks: Vec::new(),
                });
                doc.notebook.touch();
                doc.dirty = true;
            }
            self.notify(format!(
                "Saved Audio-Synced Recording ({:.1}s) — tap synced strokes to seek!",
                duration_ms as f32 / 1000.0
            ));
        }
        self.recording_doc = None;
    }

    pub fn save_all_dirty(&mut self) {
        self.save_all_dirty_ids();
    }

    /// Save every dirty open doc locally and return the saved notebook IDs.
    pub fn save_all_dirty_ids(&mut self) -> Vec<Uuid> {
        self.flush_text_sessions();
        let mut saved_ids = Vec::new();
        let count = self.open_docs.len();
        for i in 0..count {
            let mut changed = self.open_docs[i].dirty;
            if matches!(self.open_docs[i].save_status, SaveStatus::Saving { .. }) {
                let id = self.open_docs[i].notebook.id;
                self.saver.wait_for_doc(id, std::time::Duration::from_secs(60));
                self.poll_saves();
                changed |= self.open_docs[i].dirty;
            }
            if self.open_docs[i].dirty {
                self.save_open_doc(i);
            }
            if changed && !self.open_docs[i].dirty {
                saved_ids.push(self.open_docs[i].notebook.id);
            }
        }
        saved_ids
    }

    /// Save all dirty open documents locally and overwrite their cloud copies with the latest version.
    pub fn save_all_dirty_and_push_cloud(&mut self, blocking: bool) {
        let ids = self.save_all_dirty_ids();
        super::cloud_page::push_closed_note_overwrite(self, &ids, blocking);
    }

    pub fn open_notebook_by_id(&mut self, id: Uuid, jump_to_page: Option<usize>) {
        self.open_notebook_inner(id, jump_to_page, false, true);
    }

    pub fn open_notebook_queued(&mut self, id: Uuid, jump_to_page: Option<usize>, activate_tab: bool) {
        self.open_notebook_inner(id, jump_to_page, true, activate_tab);
    }

    fn open_notebook_inner(&mut self, id: Uuid, jump_to_page: Option<usize>, queued: bool, activate_tab: bool) {
        if let Some(pos) = self.open_docs.iter().position(|d| d.notebook.id == id) {
            if !queued {
                self.notebook_opener.cancel();
            }
            if activate_tab {
                self.active_tab = pos;
                self.screen = AppScreen::Workspace;
            }
            if let Some(p) = jump_to_page {
                let max_p = self.open_docs[pos].notebook.pages.len().saturating_sub(1);
                let target = p.min(max_p);
                self.open_docs[pos].go_to_page(target);
                self.notebook_opener.remember_page(id, target);
            }
            self.flush_pending_inbox_captures(id);
            return;
        }

        let title = self
            .library
            .notebooks
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.title.clone())
            .unwrap_or_else(|| "Notebook".into());
        let path = notebook_archive_path(id);

        if super::notebook_open::NotebookOpener::should_load_async(&path) {
            if queued {
                self.notebook_opener.enqueue_batch(id, title, jump_to_page, path, activate_tab);
            } else {
                self.notebook_opener.start_async(id, title, jump_to_page, path);
            }
            return;
        }

        match self.notebook_opener.load_verified_sync(id, &title) {
            Ok((nb, assets)) => self.finish_open_notebook(nb, assets, jump_to_page, Vec::new(), activate_tab),
            Err(e) if e == crate::model::lock::ERR_LOCKED => {
                let target = jump_to_page.or_else(|| self.notebook_opener.remembered_page(id));
                self.lock_prompt = Some(LockPrompt::new(id, LockMode::Unlock { jump: target }));
            }
            Err(e) => {
                self.notify(format!("Could not open notebook: {e}"));
            }
        }
    }

    fn finish_open_notebook(
        &mut self,
        nb: Notebook,
        assets: NotebookAssets,
        requested_page: Option<usize>,
        unhydrated_pages: Vec<Uuid>,
        activate_tab: bool,
    ) {
        let id = nb.id;
        if let Some(existing_pos) = self.open_docs.iter().position(|d| d.notebook.id == id) {
            if activate_tab {
                self.active_tab = existing_pos;
                self.screen = AppScreen::Workspace;
            }
            self.flush_pending_inbox_captures(id);
            return;
        }
        let target = self.notebook_opener.resolve_target_page(id, requested_page, nb.pages.len());
        let mut doc = OpenDocument::new(nb, assets);
        for pid in unhydrated_pages {
            doc.unhydrated_pages.insert(pid);
        }
        doc.go_to_page(target);
        self.notebook_opener.remember_page(id, doc.active_page);
        let _is_large_or_streaming = !doc.unhydrated_pages.is_empty()
            || doc.notebook.pages.len() > 40
            || doc.assets.files.iter().any(|(k, v)| {
                k.to_ascii_lowercase().ends_with(".pdf") && v.len() > 16 * 1024 * 1024
            });
        self.open_docs.push(doc);
        let new_pos = self.open_docs.len() - 1;
        if activate_tab || self.open_docs.len() == 1 {
            self.active_tab = new_pos;
            self.screen = AppScreen::Workspace;
        }
        if self.notebook_opener.pending_split() == Some(id) {
            self.split_view = true;
            self.split_tab = Some(new_pos);
            self.notebook_opener.clear_pending_split();
        }
        self.flush_pending_inbox_captures(id);
        self.cloud.local.touch_recent(id, chrono::Utc::now());
        self.cloud.save_local();
    }

    fn flush_pending_inbox_captures(&mut self, id: Uuid) {
        let pending = self.notebook_opener.take_inbox_captures(id);
        if pending.is_empty() {
            return;
        }
        if let Some(doc) = self.open_docs.iter_mut().find(|d| d.notebook.id == id) {
            for cap in &pending {
                doc.notebook.flow_text =
                    crate::engine::lydie::append_quick_capture(&doc.notebook.flow_text, &cap.text, &cap.hh_mm);
            }
            doc.notebook.touch();
            doc.dirty = true;
            self.sync_knowledge_index();
            self.notify("Captured to Inbox");
        }
    }

    fn merge_hydrated_batch(&mut self, id: Uuid, pages: Vec<Page>, assets: NotebookAssets, is_final: bool) {
        let Some(doc) = self.open_docs.iter_mut().find(|d| d.notebook.id == id) else {
            return;
        };
        if !pages.is_empty() {
            let mut by_id: HashMap<Uuid, Page> = pages.into_iter().map(|p| (p.id, p)).collect();
            for (idx, page) in doc.notebook.pages.iter_mut().enumerate() {
                let Some(hydrated) = by_id.remove(&page.id) else {
                    continue;
                };
                doc.unhydrated_pages.remove(&page.id);
                let locally_edited = doc.locally_edited_pages.contains(&page.id)
                    || !page.strokes.is_empty()
                    || !page.text_boxes.is_empty()
                    || !page.shapes.is_empty()
                    || !page.images.is_empty()
                    || !page.sticky_notes.is_empty()
                    || !page.tape_strips.is_empty()
                    || !page.blocks.is_empty();
                if !locally_edited {
                    *page = hydrated;
                    if let Some(slot) = doc.quadtrees.get_mut(idx) {
                        *slot = None;
                    }
                }
            }
            doc.layout_version = doc.layout_version.wrapping_add(1);
        }
        for (k, v) in assets.files.into_iter() {
            if !doc.assets.files.contains_key(&k) {
                doc.assets.files.insert(k, v);
            }
        }
        if is_final {
            doc.unhydrated_pages.clear();
        }
    }

    fn merge_hydrated_notebook(&mut self, id: Uuid, full_nb: Notebook, full_assets: NotebookAssets) {
        self.merge_hydrated_batch(id, full_nb.pages, full_assets, true);
    }

    pub fn poll_notebook_open(&mut self, ctx: &egui::Context) {
        self.notebook_opener.set_wake_ctx(ctx);
        if let Some(doc) = self.open_docs.get(self.active_tab) {
            self.notebook_opener.remember_page(doc.notebook.id, doc.active_page);
        }
        for outcome in self.notebook_opener.poll() {
            match outcome {
                super::notebook_open::OpenOutcome::Ready {
                    expected_id: _,
                    target_page,
                    notebook,
                    assets,
                    activate_tab,
                    ..
                } => {
                    let id = notebook.id;
                    self.finish_open_notebook(*notebook, assets, target_page, Vec::new(), activate_tab);
                    if self.export_after_open == Some(id) {
                        self.export_after_open = None;
                        if self.active_doc().is_some_and(|d| d.notebook.id == id) {
                            self.export_sheet = Some(Default::default());
                            self.screen = AppScreen::Library;
                        }
                    }
                }
                super::notebook_open::OpenOutcome::Locked { id, target_page, .. } => {
                    if self.export_after_open == Some(id) {
                        self.export_after_open = None;
                    }
                    self.lock_prompt = Some(LockPrompt::new(id, LockMode::Unlock { jump: target_page }));
                }
                super::notebook_open::OpenOutcome::Failed { id, title, stage, error, .. } => {
                    if self.export_after_open == Some(id) {
                        self.export_after_open = None;
                    }
                    let dropped = self.notebook_opener.take_inbox_captures(id);
                    if !dropped.is_empty() {
                        self.notify(format!("Could not open {title} for Quick Capture ([{}]): {error}", stage.as_str()));
                    } else {
                        self.notify(format!("Could not open {title} ([{}]): {error}", stage.as_str()));
                    }
                }
            }
        }
        let thumb = self
            .notebook_opener
            .pending_notebook_id()
            .and_then(|pid| self.lib_thumbs.get(&pid).and_then(|(_, t)| t.as_ref()))
            .cloned();
        self.notebook_opener.show_hud(ctx, thumb.as_ref());
    }

    /// Read the printed text on a page (pictures, scans, PDF pages) in the background via Apex OCR
    /// and keep it as searchable text. Nothing leaves this computer.
    pub fn start_ocr(&mut self, page_index: usize) {
        self.start_ocr_mode(self.active_tab, page_index, false);
    }

    fn start_ocr_mode(&mut self, tab_index: usize, page_index: usize, silent: bool) {
        if self.ocr.is_busy() {
            if silent {
                return;
            }
            self.ocr.cancel();
        }
        let Some(doc) = self.open_docs.get(tab_index) else { return };
        let Some(page) = doc.notebook.pages.get(page_index) else { return };
        let (nb_id, page_id, width_mm, height_mm) = (doc.notebook.id, page.id, page.width_mm, page.height_mm);
        let mut single_page = page.clone();
        single_page.template = crate::model::document::PaperTemplate::Blank;
        single_page.theme = crate::model::document::PaperTheme::White;
        let mut needed_files = crate::model::archive::AssetMap::default();
        if let Some(ref k) = single_page.pdf_asset
            && let Some(bytes) = doc.assets.files.get_arc(k)
        {
            needed_files.insert_arc(k.clone(), bytes.clone());
        }
        for img in &single_page.images {
            if let Some(bytes) = doc.assets.files.get_arc(&img.asset_name) {
                needed_files.insert_arc(img.asset_name.clone(), bytes.clone());
            }
        }
        single_page.template = crate::model::document::PaperTemplate::Blank;
        let mut nb = crate::model::document::Notebook::new(
            doc.notebook.title.clone(),
            doc.notebook.folder_id,
            doc.notebook.cover,
            crate::model::document::PaperSize::A4,
            crate::model::document::PaperTemplate::Blank,
            crate::model::document::PaperTheme::White,
        );
        nb.id = nb_id;
        nb.pages = vec![single_page];
        let assets = crate::model::archive::NotebookAssets { files: needed_files };
        let language = self.tools.recognition_language.clone();
        let req = crate::ocr::OcrRequest {
            notebook_id: nb_id,
            page_id,
            page_size_mm: (width_mm, height_mm),
            language,
            budget: self.ocr_budget,
            timeout: crate::ocr::DEFAULT_OCR_TIMEOUT,
            input: crate::ocr::OcrInput::RenderNotebookPage {
                notebook: Box::new(nb),
                assets,
                page_index: 0,
                render_width_px: if silent { 1280 } else { 1800 },
            },
        };
        if let Err(e) = self.ocr.submit(req) {
            if !silent {
                self.notify(format!("Could not start OCR: {e}"));
            }
        } else if !silent {
            self.notify("Reading the text on this page\u{2026}");
        }
    }

    /// Explicitly queue all pages of the active notebook for manual OCR when requested by the user.
    pub fn start_manual_ocr_all_pages(&mut self) {
        let Some(doc) = self.open_docs.get(self.active_tab) else { return };
        let nb_id = doc.notebook.id;
        let total = doc.notebook.pages.len();
        if total == 0 {
            return;
        }
        self.manual_ocr_queue.clear();
        for idx in 0..total {
            self.manual_ocr_queue.push_back((nb_id, idx));
        }
        if let Some((id, first_page)) = self.manual_ocr_queue.pop_front()
            && let Some(tab) = self.open_docs.iter().position(|d| d.notebook.id == id)
        {
            self.start_ocr_mode(tab, first_page, false);
            self.notify(format!("Running OCR on {total} pages\u{2026}"));
        }
    }

    /// Cancel any active or queued manual OCR jobs.
    pub fn cancel_manual_ocr(&mut self) {
        self.manual_ocr_queue.clear();
        self.ocr.cancel();
        self.notify("OCR cancelled");
    }

    pub fn rename_knowledge_note(&mut self, id: Uuid, old: &str, new: &str) {
        use crate::engine::knowledge::{links_to, update_notebook_links};
        let workspace = &self.library.active_workspace;
        let visible = || self.library.notebooks.iter().filter(|meta| &meta.workspace == workspace && !meta.trashed);
        if new.is_empty() || new.contains(['[', ']', '|', '#', '\n', '\r']) {
            self.notify("Use a note title without brackets, #, or |.");
            return;
        }
        if visible().any(|meta| meta.id != id && meta.title.eq_ignore_ascii_case(new)) {
            self.notify("A note with that title already exists in this workspace.");
            return;
        }
        let ambiguous = visible().any(|meta| meta.id != id && meta.title.eq_ignore_ascii_case(old));
        let open_index = self.open_docs.iter().position(|doc| doc.notebook.id == id);
        let Some(open_index) = open_index else { return };
        if !visible().any(|meta| meta.id == id && !meta.locked) {
            self.notify("Open an unlocked note in this workspace to rename it.");
            return;
        }
        if !self.saver.wait_all(std::time::Duration::from_secs(5)) {
            self.notify("Note saves are still running. Try renaming again in a moment.");
            return;
        }
        self.poll_saves();
        let candidates: Vec<_> = self.library.notebooks.iter()
            .filter(|meta| meta.workspace == self.library.active_workspace && !meta.trashed && !meta.locked && !ambiguous)
            .filter(|meta| meta.id == id || self.open_docs.iter().any(|doc| doc.notebook.id == meta.id)
                || links_to(&meta.search_corpus, old))
            .map(|meta| meta.id).collect();
        self.flush_text_sessions();
        self.open_docs[open_index].notebook.title = new.to_owned();
        self.open_docs[open_index].notebook.touch();
        self.open_docs[open_index].dirty = true;
        self.save_open_doc(open_index);
        if self.open_docs[open_index].dirty {
            self.open_docs[open_index].notebook.title = old.to_owned();
            return;
        }
        if ambiguous {
            self.notify(format!("Renamed to {new}. Links to the shared old title still point to the other note."));
            return;
        }

        let mut updated = 0;
        let mut failure = None;
        for candidate in candidates {
            if let Some(doc) = self.open_docs.iter_mut().find(|doc| doc.notebook.id == candidate) {
                if update_notebook_links(&mut doc.notebook, old, new) {
                    doc.notebook.touch();
                    doc.dirty = true;
                    self.text_sessions.remove(&candidate);
                    updated += 1;
                }
                continue;
            }
            let path = notebook_archive_path(candidate);
            let result = (|| {
                let (mut note, assets) = load_notes_archive(&path)?;
                if update_notebook_links(&mut note, old, new) {
                    note.touch();
                    let size = crate::model::archive::save_notes_archive_incremental(&path, &note, &assets.files, None)?;
                    Ok::<_, String>(Some(build_notebook_meta(&note, size)))
                } else {
                    Ok(None)
                }
            })();
            match result {
                Ok(Some(meta)) => {
                    self.merge_saved_meta(meta);
                    updated += 1;
                }
                Ok(None) => {}
                Err(error) => { failure.get_or_insert(error); }
            }
        }
        self.sync_knowledge_index();
        if let Some(error) = failure {
            self.notify(format!("Renamed to {new} and updated {updated} notes. Some saved links could not be updated: {error}"));
        } else {
            self.notify(format!("Renamed to {new} and updated links in {updated} notes."));
        }
    }

    /// Index saved text for closed notes and live text for open notes in the current workspace.
    pub fn sync_knowledge_index(&mut self) {
        use std::hash::{Hash, Hasher};

        let workspace = &self.library.active_workspace;
        let visible = || self.library.notebooks.iter().filter(|meta| {
            !meta.trashed && !meta.locked && &meta.workspace == workspace
        });
        let mut hash = rustc_hash::FxHasher::default();
        workspace.hash(&mut hash);
        for meta in visible() {
            meta.id.hash(&mut hash);
            meta.title.hash(&mut hash);
        }
        let roster = hash.finish();
        if self.knowledge_roster != Some(roster) {
            self.knowledge_roster = Some(roster);
            self.knowledge_index = Default::default();
            self.knowledge_saved.clear();
            for meta in visible() {
                self.knowledge_index.register_library_notebook(meta.id, &meta.title);
            }
        }
        for meta in visible() {
            if let Some(doc) = self.open_docs.iter().find(|d| d.notebook.id == meta.id) {
                self.knowledge_saved.remove(&meta.id);
                self.knowledge_index.sync_notebook(&doc.notebook);
            } else if self.knowledge_saved.get(&meta.id) != Some(&meta.modified_at) {
                self.knowledge_index.sync_saved_notebook(meta.id, &meta.title, &meta.search_corpus);
                self.knowledge_saved.insert(meta.id, meta.modified_at);
            }
        }
    }

    /// Open the Translate sheet, optionally pre-populating text and triggering translation.
    pub fn open_translate(&mut self, initial_text: Option<String>) {
        self.translate_open = true;
        if self.translate_from == crate::engine::translate::Lang::Auto {
            let guessed = crate::engine::translate::Lang::from_recognition_name(&self.tools.recognition_language);
            if guessed != crate::engine::translate::Lang::Auto && guessed != self.translate_to {
                self.translate_from = guessed;
            }
        }
        if let Some(txt) = initial_text {
            let trimmed = txt.trim().to_string();
            if !trimmed.is_empty() {
                self.translate_source = trimmed.clone();
                self.translate_error = None;
                let _ = self.translate.submit(trimmed, self.translate_from, self.translate_to);
            }
        } else if self.translate_source.is_empty() && !self.selected_pdf_text.trim().is_empty() {
            let trimmed = self.selected_pdf_text.trim().to_string();
            self.translate_source = trimmed.clone();
            self.translate_error = None;
            let _ = self.translate.submit(trimmed, self.translate_from, self.translate_to);
        }
    }

    pub fn poll_translate(&mut self) {
        let Some(outcome) = self.translate.poll() else { return };
        self.translate_detected_from = outcome.detected_from;
        match outcome.result {
            Ok(txt) => {
                self.translate_output = txt;
                self.translate_error = None;
                if outcome.offline_fallback {
                    self.notify("Translated via offline phrase glossary");
                }
            }
            Err(e) => {
                self.translate_error = Some(e);
            }
        }
    }

    pub fn cancel_ocr(&mut self) {
        if self.ocr.is_busy() {
            self.ocr.cancel();
            self.notify("Cancelled text recognition");
        }
    }

    /// Toggle Speech-to-Text voice dictation (Handy-adapted pure-Rust pipeline).
    pub fn toggle_dictation(&mut self) {
        if self.stt.is_active() {
            self.stt.stop();
            self.notify("Stopping dictation\u{2026}");
            return;
        }
        // Avoid mic contention with audio-synced recording.
        if self.audio.is_recording() {
            self.finish_recording();
        }
        self.stt_partial.clear();
        let lang = self
            .tools
            .recognition_language
            .split(['-', '_'])
            .next()
            .unwrap_or("en")
            .to_ascii_lowercase();
        let cfg = crate::engine::stt::SttConfig {
            language: lang,
            custom_words: crate::engine::stt::dictation_custom_words(),
            remove_fillers: crate::engine::stt::dictation_remove_fillers(),
            ..Default::default()
        };
        if let Err(e) = self.stt.start(cfg) {
            self.notify(format!("Dictation unavailable: {e}"));
        }
    }

    /// Drain finalized and partial transcripts from the background STT engine.
    pub fn poll_stt(&mut self) {
        use crate::engine::stt::SttEvent;
        for ev in self.stt.poll_events() {
            match ev {
                SttEvent::Partial(text) => {
                    self.stt_partial = text;
                }
                SttEvent::Final(tr) => {
                    self.stt_partial.clear();
                    crate::engine::stt::record_dictation_history(&tr.text);
                    self.insert_dictated_text(&tr.text);
                }
                SttEvent::Error(e) => {
                    self.stt_partial.clear();
                    self.notify(format!("Dictation: {e}"));
                }
                SttEvent::Stopped => {
                    self.stt_partial.clear();
                }
            }
        }
    }

    fn insert_dictated_text(&mut self, phrase: &str) {
        let trimmed = phrase.trim();
        if trimmed.is_empty() {
            return;
        }
        let tab_idx = self.active_tab;
        let Some(doc) = self.open_docs.get_mut(tab_idx) else {
            return;
        };
        if doc.notebook.kind == crate::model::document::DocumentKind::TextDocument {
            let doc_id = doc.notebook.id;
            if let Some(sess) = self.text_sessions.get_mut(&doc_id) {
                sess.insert_dictated(&mut doc.notebook, trimmed);
            } else {
                let mut append = String::new();
                if let Some(last) = doc.notebook.flow_text.chars().next_back()
                    && !last.is_whitespace()
                    && !trimmed.starts_with([',', '.', '!', '?', ';', ':'])
                {
                    append.push(' ');
                }
                append.push_str(trimmed);
                doc.notebook.flow_text.push_str(&append);
                doc.notebook.flow_attrs = crate::engine::richtext::encode_runs(
                    &vec![crate::engine::richtext::CharStyle::default(); crate::engine::richtext::char_len(&doc.notebook.flow_text)],
                );
            }
            doc.notebook.touch();
            doc.dirty = true;
            return;
        }

        let p_idx = doc.active_page;
        let active_tb_id = doc.active_text_box_id;
        doc.push_undo_snapshot(p_idx);
        let Some(page) = self.open_docs[tab_idx].notebook.pages.get_mut(p_idx) else {
            return;
        };
        if let Some(tb_id) = active_tb_id
            && let Some(tb) = page.text_boxes.iter_mut().find(|t| t.id == tb_id)
        {
            if let Some(last) = tb.text.chars().next_back()
                && !last.is_whitespace()
                && !trimmed.starts_with([',', '.', '!', '?', ';', ':'])
            {
                tb.text.push(' ');
            }
            tb.text.push_str(trimmed);
        } else {
            let y_next = page
                .text_boxes
                .iter()
                .map(|t| t.y + t.height + 6.0)
                .fold(28.0f32, f32::max)
                .min((page.height_mm - 28.0).max(28.0));
            let tb = crate::model::ink::TextBox {
                id: Uuid::new_v4(),
                x: 24.0,
                y: y_next,
                width: (page.width_mm - 48.0).max(60.0),
                height: 16.0,
                text: trimmed.to_string(),
                font_size_pt: 12.0,
                color: crate::model::ink::RgbaColor::rgb(28, 28, 30),
                ..Default::default()
            };
            let new_id = tb.id;
            page.text_boxes.push(tb);
            self.open_docs[tab_idx].active_text_box_id = Some(new_id);
        }
        self.open_docs[tab_idx].notebook.touch();
        self.open_docs[tab_idx].dirty = true;
    }

    /// Take finished OCR or model download results (call every frame).
    pub fn poll_ocr(&mut self) {
        if let Some(rx) = &self.ocr_download_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.ocr_download_rx = None;
                    match res {
                        Ok(msg) => self.notify(msg),
                        Err(e) => self.notify(format!("OCR model download failed: {e}")),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ocr_download_rx = None;
                }
            }
        }

        let Some(outcome) = self.ocr.poll() else { return };
        let has_more_batch = !self.manual_ocr_queue.is_empty();
        match outcome.result {
            Ok(out) => {
                let n = out.spans.len();
                if std::env::var_os("NOTESYS_OCR_IMAGE").is_some() {
                    eprintln!(
                        "OCR ({}, {:.1} ms): {n} lines; first: {:?}; last: {:?}",
                        out.backend,
                        out.total_ms,
                        out.spans.first().map(|s| &s.text),
                        out.spans.last().map(|s| &s.text)
                    );
                }
                if !out.markdown.trim().is_empty() {
                    self.last_ocr_markdown = Some((outcome.notebook_id, outcome.page_id, out.markdown));
                }
                if let Some(doc) = self.open_docs.iter_mut().find(|d| d.notebook.id == outcome.notebook_id)
                    && let Some(p) = doc.notebook.pages.iter_mut().find(|p| p.id == outcome.page_id)
                {
                    let filtered: Vec<_> = out
                        .spans
                        .into_iter()
                        .filter(|sp| {
                            if !crate::ocr::is_plausible_ocr_line(&sp.text, sp.confidence) {
                                return false;
                            }
                            let cx = (sp.bounds.min_x + sp.bounds.max_x) * 0.5;
                            let cy = (sp.bounds.min_y + sp.bounds.max_y) * 0.5;
                            let covered_by_native = p.pdf_text_spans.iter().any(|nat| {
                                let h = if nat.height_mm > 0.0 { nat.height_mm } else { (nat.font_size_pt * 0.38).max(2.5) };
                                let w = if nat.width_mm > 0.0 { nat.width_mm } else { (nat.text.len() as f32 * nat.font_size_pt * 0.22).max(3.0) };
                                cx >= nat.x_mm - 1.5 && cx <= nat.x_mm + w + 1.5 && cy >= nat.y_mm - 1.5 && cy <= nat.y_mm + h + 1.5
                            });
                            !covered_by_native
                        })
                        .collect();
                    p.ocr_spans = filtered;
                    doc.notebook.touch();
                    doc.dirty = true;
                    if doc.doc_search_open {
                        doc.refresh_search();
                    }
                }
                if !has_more_batch {
                    self.notify(if n == 0 {
                        "No printed text was found on this page".to_string()
                    } else if n == 1 {
                        "Found 1 line of text; the page is now searchable".to_string()
                    } else {
                        format!("Found {n} lines of text; the page is now searchable")
                    });
                } else if let Some((nb_id, p_idx)) = self.manual_ocr_queue.pop_front()
                    && let Some(tab_idx) = self.open_docs.iter().position(|d| d.notebook.id == nb_id)
                {
                    self.start_ocr_mode(tab_idx, p_idx, true);
                }
            }
            Err(crate::ocr::OcrServiceError::Cancelled) => {
                self.manual_ocr_queue.clear();
            }
            Err(e) => {
                self.manual_ocr_queue.clear();
                self.notify(format!("Text recognition failed: {e}"));
            }
        }
    }

    /// A notebook's file was replaced by a sync: show the new content in its open tab (if it has
    /// unsaved edits they are kept and saved over it, as the file on disk has been merged already).
    pub fn reload_open_notebook(&mut self, id: Uuid) {
        let Some(pos) = self.open_docs.iter().position(|d| d.notebook.id == id) else { return };
        if self.open_docs[pos].dirty {
            self.notify("This notebook changed in the cloud while you were editing; your edits are kept and will be saved on top");
            return;
        }
        if let Ok((nb, assets)) = load_notes_archive(&notebook_archive_path(id)) {
            let page = self.open_docs[pos].active_page.min(nb.pages.len().saturating_sub(1));
            let mut doc = OpenDocument::new(nb, assets);
            doc.go_to_page(page);
            self.open_docs[pos] = doc;
        }
    }

    /// Delete what has been in the Recycling Bin for 30 days. Cheap; called now and then.
    pub fn purge_expired_trash(&mut self) {
        self.trash_checked = Some(Instant::now());
        let expired = crate::cloud::trash::reconcile(&mut self.library, chrono::Utc::now());
        if expired.notebooks.is_empty() && expired.folders.is_empty() {
            self.persist_library();
            return;
        }
        for id in &expired.notebooks {
            let archive = notebook_archive_path(*id);
            let _ = crate::model::recovery::clear(&archive);
            let _ = std::fs::remove_file(archive);
            self.cloud.trash_remote(*id);
            self.cloud.local.forget_notebook(*id);
        }
        self.library.notebooks.retain(|n| !expired.notebooks.contains(&n.id));
        self.library.folders.retain(|f| !expired.folders.contains(&f.id));
        self.open_docs.retain(|d| !expired.notebooks.contains(&d.notebook.id));
        self.active_tab = self.active_tab.min(self.open_docs.len().saturating_sub(1));
        self.cloud.save_local();
        self.persist_library();
        let gone = expired.notebooks.len() + expired.folders.len();
        let item_word = if gone == 1 { "item" } else { "items" };
        self.notify(format!("{gone} {item_word} deleted after 30 days in the Recycling Bin"));
    }

    /// Re-lock notebooks that have been idle past the Document Privacy timeout and close their
    /// tabs. Called every frame; cheap.
    pub fn tick_auto_lock(&mut self, had_user_input: bool) {
        // Activity in a protected, open notebook keeps it unlocked (no per-frame disk I/O).
        if had_user_input
            && let Some(doc) = self.open_docs.get(self.active_tab)
            && doc.is_protected
        {
            self.auto_lock.touch(&notebook_archive_path(doc.notebook.id));
        }
        if self.auto_lock.is_empty() {
            return;
        }
        let minutes = self.master.privacy().auto_lock_minutes;
        // A notebook that is open but not frontmost is still counted as idle.
        for path in self.auto_lock.expire(minutes) {
            let before = self.open_docs.len();
            self.open_docs.retain(|d| notebook_archive_path(d.notebook.id) != path);
            if self.open_docs.len() != before {
                self.active_tab = self.active_tab.min(self.open_docs.len().saturating_sub(1));
                if self.open_docs.is_empty() {
                    self.screen = AppScreen::Library;
                }
            }
        }
    }

    /// Every notebook file in the library (for re-encrypting on a password change).
    pub fn all_notebook_paths(&self) -> Vec<std::path::PathBuf> {
        self.library.notebooks.iter().map(|m| notebook_archive_path(m.id)).collect()
    }

    /// After a lock, unlock, or password change: bring the library entry in line with the file.
    /// A locked notebook leaves no searchable text in the plaintext library index and no cached
    /// thumbnail; an unlocked one gets both back.
    pub fn refresh_lock_meta(&mut self, id: Uuid) {
        let path = notebook_archive_path(id);
        let protected = crate::model::lock::is_protected(&path);
        for doc in &mut self.open_docs {
            if doc.notebook.id == id {
                doc.is_protected = protected;
            }
        }
        self.lib_thumbs.remove(&id);
        let rebuilt = if protected { None } else { load_notes_archive(&path).ok().map(|(nb, _)| build_notebook_meta(&nb, std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0))) };
        if let Some(m) = self.library.notebooks.iter_mut().find(|m| m.id == id) {
            m.locked = protected;
            match rebuilt {
                Some(fresh) => m.search_corpus = fresh.search_corpus,
                None => m.search_corpus.clear(),
            }
            m.file_size_bytes = std::fs::metadata(&path).map(|x| x.len()).unwrap_or(m.file_size_bytes);
        }
        self.persist_library();
    }

    pub fn create_and_open_notebook(&mut self, mut nb: Notebook, assets: NotebookAssets) {
        nb.workspace = self.library.active_workspace.clone();
        let path = notebook_archive_path(nb.id);
        let asset_bytes: usize = assets.files.iter().map(|(_, v)| v.len()).sum();
        let _has_large_pdf = assets
            .files
            .iter()
            .any(|(k, v)| k.to_ascii_lowercase().ends_with(".pdf") && v.len() > 16 * 1024 * 1024);
        let async_initial_save = cfg!(not(test)) && (nb.is_pdf_document || asset_bytes >= 256 * 1024);
        if async_initial_save {
            let _id = nb.id;
            let _has_pdf = nb.pages.iter().any(|p| p.pdf_page_index.is_some());
            let _page_count = nb.pages.len();
            let mut meta = build_notebook_meta(&nb, asset_bytes as u64);
            meta.workspace = nb.workspace.clone();
            self.library.notebooks.push(meta);
            self.persist_library();
            let mut doc = OpenDocument::new(nb, assets);
            doc.dirty = true;
            self.open_docs.push(doc);
            let tab_idx = self.open_docs.len() - 1;
            self.active_tab = tab_idx;
            self.screen = AppScreen::Workspace;
            self.save_open_doc_async(tab_idx);
            return;
        }
        match save_notes_archive(&path, &nb, &assets) {
            Ok(size) => {
                let meta = build_notebook_meta(&nb, size);
                self.library.notebooks.push(meta);
                self.persist_library();
                self.open_docs.push(OpenDocument::new(nb, assets));
                self.active_tab = self.open_docs.len() - 1;
                self.screen = AppScreen::Workspace;
            }
            Err(e) => {
                self.notify(format!("Failed to create notebook: {e}"));
            }
        }
    }

    pub fn create_quick_scratchpad(&mut self) {
        let nb = Notebook::quick_scratchpad(self.current_folder_id);
        self.create_and_open_notebook(nb, NotebookAssets::default());
        self.notify("Created Quick Scratchpad");
    }

    pub fn create_folder(&mut self, name: String) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut f = Folder::new(trimmed, self.current_folder_id);
        f.color = self.new_folder_color;
        f.workspace = self.library.active_workspace.clone();
        self.library.folders.push(f);
        self.persist_library();
    }


    /// Import a Procreate `.brush` / `.brushset` and select the first brush it contains.
    pub fn import_brush_file(&mut self, path: &std::path::Path) {
        match crate::model::brushes::import_file(path) {
            Ok(rep) if !rep.added.is_empty() => {
                if let Some((id, _)) = rep.added.first() {
                    self.tools.procreate_brush = Some(*id);
                    self.tools.procreate_pen = true;
                    self.tools.active_tool = ActiveTool::Pen;
                    self.tools.pen_profile = PenTool::Pencil;
                }
                let skipped = if rep.skipped.is_empty() { String::new() } else { format!(", {} skipped", rep.skipped.len()) };
                self.notify(format!("Imported {} brush{}{}", rep.added.len(), if rep.added.len() == 1 { "" } else { "es" }, skipped));
            }
            Ok(_) => self.notify("No brushes found in that file"),
            Err(e) => self.notify(format!("Brush import failed: {e}")),
        }
    }

    /// A file given on the command line or forwarded by a second launch. A `.notes` notebook that
    /// is already in the library is opened as it is; anything else is imported like a dropped file.
    pub fn open_file_argument(&mut self, path: PathBuf) {
        if path.extension().and_then(|s| s.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("notes") || e.eq_ignore_ascii_case("notesysnote")) {
            if let Some(id) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                && self.library.notebooks.iter().any(|m| m.id == id)
            {
                self.open_notebook_by_id(id, None);
                return;
            }
            if cfg!(not(test))
                && std::fs::metadata(&path).map(|m| m.len() >= 256 * 1024).unwrap_or(false)
            {
                self.pending_pdf_imports.push_back(path);
                self.notify("Importing notebook in background…");
                return;
            }
            match load_notes_archive(&path) {
                Ok((nb, assets)) => {
                    if self.library.notebooks.iter().any(|m| m.id == nb.id) {
                        self.open_notebook_by_id(nb.id, None);
                    } else {
                        self.create_and_open_notebook(nb, assets);
                        self.notify("Opened notebook");
                    }
                }
                Err(e) => self.notify(format!("Could not open {}: {e}", path.display())),
            }
            return;
        }
        self.import_file_from_path(path);
    }

    /// Open the files a second launch forwarded and bring this window to the front.
    pub fn poll_instance_requests(&mut self, ctx: &egui::Context) {
        if !self.receives_launch_requests {
            return;
        }
        let now = ctx.input(|i| i.time);
        let key = egui::Id::new("instance_poll_at");
        let last: f64 = ctx.data(|d| d.get_temp(key)).unwrap_or(0.0);
        if now - last < 0.4 {
            return;
        }
        ctx.data_mut(|d| d.insert_temp(key, now));
        for req in crate::single_instance::take_requests() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            for p in req.paths {
                self.open_file_argument(p);
            }
        }
    }

    pub fn import_file_from_path(&mut self, path: PathBuf) {
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();

        match ext.as_str() {
            "brush" | "brushset" => self.import_brush_file(&path),
            "docx" | "pptx" => {
                match crate::engine::office::import_with_assets(&path, ext == "docx", self.current_folder_id) {
                    Ok((mut nb, assets)) => {
                        nb.workspace = self.library.active_workspace.clone();
                        self.create_and_open_notebook(nb, assets);
                        self.notify("Imported editable Office document");
                    }
                    Err(e) => self.notify(format!("Office import failed: {e}")),
                }
            }
            "odt" | "epub" | "doc" | "xml" => {
                let res = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| match ext.as_str() {
                    "odt" => crate::engine::wordcraft::import_odt(&b),
                    "epub" => crate::engine::wordcraft_formats::import_epub(&b),
                    "doc" => crate::engine::wordcraft_formats::import_doc_binary(&b),
                    _ => crate::engine::wordcraft_formats::import_wordml2003(&String::from_utf8_lossy(&b)),
                });
                match res {
                    Ok((flat, wd)) => {
                        let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported Document");
                        let mut nb = crate::model::document::Notebook::new_text_document(title, self.current_folder_id);
                        nb.workspace = self.library.active_workspace.clone();
                        nb.flow_text = flat;
                        nb.flow_attrs.clear();
                        nb.word_data = wd;
                        self.create_and_open_notebook(nb, NotebookAssets::default());
                        self.notify(format!("Imported .{ext} document"));
                    }
                    Err(e) => self.notify(format!("Import failed: {e}")),
                }
            }
            "pdf" => {
                if cfg!(test) {
                    match crate::engine::pdf_io::import_pdf_file(
                        &path,
                        self.current_folder_id,
                        self.library.active_workspace.clone(),
                    ) {
                        Ok((nb, assets)) => {
                            let pcount = nb.pages.len();
                            let lcount: usize = nb.pages.iter().map(|p| p.pdf_links.len()).sum();
                            self.create_and_open_notebook(nb, assets);
                            self.notify(format!("Imported PDF ({pcount} pages, {lcount} links)"));
                        }
                        Err(e) => self.notify(e),
                    }
                } else {
                    self.pending_pdf_imports.push_back(path);
                    self.notify("Importing PDF in background…");
                }
            }
            "notes" | "notesysnote" => {
                if cfg!(not(test))
                    && std::fs::metadata(&path).map(|m| m.len() >= 256 * 1024).unwrap_or(false)
                {
                    self.pending_pdf_imports.push_back(path);
                    self.notify("Importing notebook in background…");
                } else {
                    match load_notes_archive(&path) {
                        Ok((mut nb, assets)) => {
                            nb.id = Uuid::new_v4();
                            nb.folder_id = self.current_folder_id;
                            self.create_and_open_notebook(nb, assets);
                            self.notify("Imported .notes archive");
                        }
                        Err(e) => self.notify(format!("Import failed: {e}")),
                    }
                }
            }
            "png" | "jpg" | "jpeg" => {
                // A picture opens as a page that is just the picture: no paper around it.
                match crate::engine::formats::import_any_document(&path, self.current_folder_id, &self.library.active_workspace) {
                    Ok((nb, assets)) => {
                        self.create_and_open_notebook(nb, assets);
                        self.notify("Imported image");
                    }
                    Err(e) => self.notify(e),
                }
            }
            _ => {
                match crate::engine::formats::import_any_document(&path, self.current_folder_id, &self.library.active_workspace) {
                    Ok((nb, assets)) => {
                        let title = nb.title.clone();
                        self.create_and_open_notebook(nb, assets);
                        self.notify(format!("Imported {title}"));
                    }
                    Err(e) => self.notify(e),
                }
            }
        }
    }

    pub fn switch_pen_slot(&mut self, slot: usize) {
        let s = slot.min(1);
        let prev = self.active_pen_slot.min(1);
        self.pen_slots[prev] = crate::model::settings::PenSlotPreset {
            tool: self.tools.pen_profile,
            color: self.tools.active_pen_color(),
            width_mm: self.tools.active_pen_width(),
            grade: {
                let BrushChoice::Builtin(g) = self.tools.brush_choice;
                g
            },
        };
        self.active_pen_slot = s;
        let next = self.pen_slots[s].clone();
        self.tools.pen_profile = next.tool;
        self.tools.procreate_pen = false;
        let c_idx = self.tools.pen_color_idx.min(self.tools.pen_colors.len().saturating_sub(1));
        self.tools.pen_colors[c_idx] = next.color;
        let w_idx = self.tools.pen_width_idx.min(2);
        self.tools.pen_widths_mm[w_idx] = next.width_mm;
        if next.tool == crate::model::ink::PenTool::Pencil {
            self.tools.brush_choice = BrushChoice::Builtin(next.grade);
        }
    }

    pub fn apply_dial_actions(&mut self, actions: Vec<crate::engine::dial::DialAction>) {
        use crate::engine::dial::DialAction;
        for act in actions {
            match act {
                DialAction::ModeChanged(m) => self.notify(format!("Dial: {}", m.label())),
                DialAction::AdjustThickness(d) => {
                    let i = self.tools.pen_width_idx.min(2);
                    self.tools.pen_widths_mm[i] = (self.tools.pen_widths_mm[i] + d).clamp(0.2, 8.0);
                }
                DialAction::AdjustOpacity(d) => {
                    self.active_shape_opacity = (self.active_shape_opacity + d).clamp(0.1, 1.0);
                }
                DialAction::AdjustGridSpacing(d) => {
                    self.snap.grid_spacing_mm = (self.snap.grid_spacing_mm + d).clamp(2.0, 25.0);
                    self.snap.show_grid = true;
                }
                DialAction::AdjustZoom(d) => {
                    if let Some(doc) = self.active_doc_mut() {
                        doc.zoom = (doc.zoom + d).clamp(0.35, 3.5);
                    }
                }
                DialAction::Undo => {
                    super::toolbar_view::perform_undo(self);
                }
                DialAction::Redo => {
                    super::toolbar_view::perform_redo(self);
                }
            }
        }
    }

    /// Map a screen coordinate (e.g. from drag-and-drop) into `(page_index, x_mm, y_mm)` on the active canvas.
    pub fn screen_pos_to_page_mm(&self, pos: egui::Pos2) -> Option<(usize, f32, f32)> {
        let ppm = self.last_px_per_mm;
        if ppm <= 0.0 {
            return None;
        }
        for &(p_idx, rect) in &self.last_page_rects {
            if rect.contains(pos) {
                return Some((p_idx, (pos.x - rect.left()) / ppm, (pos.y - rect.top()) / ppm));
            }
        }
        None
    }

    /// Insert raw image bytes onto the active page (or a specific dropped page/position) and
    /// immediately select it so rotate / maximize / minimize / scale handles appear right away.
    pub fn insert_image_bytes_into_active_page(
        &mut self,
        bytes: Vec<u8>,
        ext: &str,
        drop_mm: Option<(usize, f32, f32)>,
        stagger_idx: usize,
    ) -> bool {
        if self.open_docs.is_empty() || bytes.is_empty() {
            return false;
        }
        let clean_ext = match ext.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => "jpg",
            "tif" | "tiff" => "tiff",
            _ => "png",
        };
        // Re-encode unsupported/exotic formats (webp/bmp/gif) to PNG if needed; verify image decodes cleanly.
        let decoded = image::load_from_memory(&bytes);
        let (final_bytes, final_ext, aspect) = match decoded {
            Ok(im) => {
                let aspect = im.height().max(1) as f32 / im.width().max(1) as f32;
                if matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff") {
                    (bytes, clean_ext, aspect)
                } else {
                    use image::ImageEncoder;
                    let rgba = im.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let mut png = Vec::new();
                    if image::codecs::png::PngEncoder::new(&mut png)
                        .write_image(&rgba, w, h, image::ExtendedColorType::Rgba8)
                        .is_ok()
                    {
                        (png, "png", aspect)
                    } else {
                        return false;
                    }
                }
            }
            Err(_) => return false,
        };

        let tab = self.active_tab;
        let Some(doc) = self.open_docs.get_mut(tab) else {
            return false;
        };
        let p_idx = drop_mm
            .map(|(p, _, _)| p)
            .unwrap_or(doc.active_page)
            .min(doc.notebook.pages.len().saturating_sub(1));
        let Some((page_w, page_h)) = doc.notebook.pages.get(p_idx).map(|pg| pg.effective_dimensions_mm()) else {
            return false;
        };

        // Size cleanly to ~46% of page width, clamped so tall images stay inside the page.
        let mut w_mm = (page_w * 0.46).clamp(48.0, 120.0);
        let mut h_mm = w_mm * aspect;
        let max_h = (page_h * 0.72).max(40.0);
        if h_mm > max_h {
            h_mm = max_h;
            w_mm = (h_mm / aspect.max(0.05)).clamp(20.0, (page_w * 0.88).max(40.0));
        }

        let offset = (stagger_idx as f32) * 6.0;
        let (x, y) = if let Some((_, dx, dy)) = drop_mm {
            (
                (dx - w_mm * 0.5 + offset).clamp(4.0, (page_w - w_mm - 4.0).max(4.0)),
                (dy - h_mm * 0.5 + offset).clamp(4.0, (page_h - h_mm - 4.0).max(4.0)),
            )
        } else {
            (
                ((page_w - w_mm) * 0.5 + offset).clamp(6.0, (page_w - w_mm - 6.0).max(6.0)),
                ((page_h - h_mm) * 0.38 + offset).clamp(6.0, (page_h - h_mm - 6.0).max(6.0)),
            )
        };

        let img_id = Uuid::new_v4();
        let asset_name = format!("img_{img_id}.{final_ext}");
        let layer_id = doc.notebook.active_layer_id;
        doc.push_undo_snapshot(p_idx);
        doc.assets.files.insert(asset_name.clone(), final_bytes);
        if let Some(page) = doc.notebook.pages.get_mut(p_idx) {
            page.images.push(crate::model::ink::PageImage {
                id: img_id,
                asset_name,
                x,
                y,
                width: w_mm,
                height: h_mm,
                rotation_deg: 0.0,
                layer_id,
                ..Default::default()
            });
            // Auto-select the newly inserted/pasted image so rotate, maximize, minimize, and scale handles appear immediately!
            doc.active_text_box_id = None;
            doc.active_sticky_id = None;
            doc.lasso = crate::engine::lasso::LassoSelection {
                page_index: p_idx,
                image_ids: vec![img_id],
                bounds: Some(crate::model::ink::Aabb::from_rect(x, y, w_mm, h_mm)),
                ..Default::default()
            };
            doc.notebook.touch();
            doc.dirty = true;
            return true;
        }
        false
    }

    /// Insert a text snippet (from drag-and-drop `.txt`/`.md` or OS clipboard paste) onto the active canvas page.
    pub fn insert_text_box_into_active_page(
        &mut self,
        text: String,
        drop_mm: Option<(usize, f32, f32)>,
    ) -> bool {
        let trimmed = text.trim();
        if self.open_docs.is_empty() || trimmed.is_empty() {
            return false;
        }
        let tab = self.active_tab;
        let Some(doc) = self.open_docs.get_mut(tab) else {
            return false;
        };
        let p_idx = drop_mm
            .map(|(p, _, _)| p)
            .unwrap_or(doc.active_page)
            .min(doc.notebook.pages.len().saturating_sub(1));
        let Some((page_w, page_h)) = doc.notebook.pages.get(p_idx).map(|pg| pg.effective_dimensions_mm()) else {
            return false;
        };
        let width = (page_w * 0.55).clamp(64.0, 140.0);
        let height = 28.0_f32;
        let (x, y) = if let Some((_, dx, dy)) = drop_mm {
            (
                (dx - width * 0.5).clamp(8.0, (page_w - width - 8.0).max(8.0)),
                (dy - height * 0.5).clamp(8.0, (page_h - height - 8.0).max(8.0)),
            )
        } else {
            (((page_w - width) * 0.5).max(12.0), 32.0)
        };
        let id = Uuid::new_v4();
        let layer_id = doc.notebook.active_layer_id;
        doc.push_undo_snapshot(p_idx);
        if let Some(page) = doc.notebook.pages.get_mut(p_idx) {
            page.text_boxes.push(crate::model::ink::TextBox {
                id,
                x,
                y,
                width,
                height,
                text: trimmed.to_string(),
                font_size_pt: self.tools.text_font_size,
                color: self.tools.active_pen_color(),
                bold: self.tools.text_bold,
                italic: self.tools.text_italic,
                underline: self.tools.text_underline,
                layer_id,
                ..Default::default()
            });
            doc.lasso = Default::default();
            doc.active_text_box_id = Some(id);
            doc.notebook.touch();
            doc.dirty = true;
            return true;
        }
        false
    }

    /// Paste an image (screenshot/copied picture) or plain text directly from the OS system clipboard
    /// onto the active page. Pasted images are auto-selected with rotate/maximize/minimize/scale handles.
    pub fn paste_system_clipboard_into_active_page(&mut self) -> bool {
        let Ok(mut cb) = arboard::Clipboard::new() else {
            return false;
        };
        if let Ok(img) = cb.get_image()
            && img.width > 0
            && img.height > 0
        {
            use image::ImageEncoder;
            let mut png = Vec::new();
            if image::codecs::png::PngEncoder::new(&mut png)
                .write_image(
                    img.bytes.as_ref(),
                    img.width as u32,
                    img.height as u32,
                    image::ExtendedColorType::Rgba8,
                )
                .is_ok()
                && self.insert_image_bytes_into_active_page(png, "png", None, 0)
            {
                self.notify("Pasted image — drag handles to scale, rotate, maximize, or minimize");
                return true;
            }
        }
        if let Ok(txt) = cb.get_text()
            && !txt.trim().is_empty()
            && self.insert_text_box_into_active_page(txt, None)
        {
            self.notify("Pasted text box onto page");
            return true;
        }
        false
    }

    pub fn insert_image_into_active_page(&mut self) {
        if self.open_docs.is_empty() {
            return;
        }
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "tiff", "tif"])
            .pick_file()
        else {
            return;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            self.notify("Failed to read image file");
            return;
        };
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("png")
            .to_lowercase();
        if self.insert_image_bytes_into_active_page(bytes, &ext, None, 0) {
            self.notify("Image inserted — drag handles to scale, rotate, maximize, or minimize");
        } else {
            self.notify("Unsupported or corrupted image file");
        }
    }

    /// Insert the pages of a PDF or `.notes` file into the open notebook.
    pub fn import_pages_from_path(&mut self, path: PathBuf, at: InsertPosition) {
        if self.open_docs.is_empty() {
            return;
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let loaded = if ext == "pdf" {
            crate::engine::pdf_io::import_pdf_file(&path, None, self.library.active_workspace.clone())
        } else if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "gif") {
            crate::engine::formats::import_any_document(&path, None, &self.library.active_workspace)
        } else {
            load_notes_archive(&path)
        };
        match loaded {
            Ok((mut src_nb, src_assets)) => {
                let count = src_nb.pages.len();
                if let Some(doc) = self.open_docs.get_mut(self.active_tab) {
                    let insert_at = match at {
                        InsertPosition::Before => doc.active_page,
                        InsertPosition::After => (doc.active_page + 1).min(doc.notebook.pages.len()),
                        InsertPosition::LastPage => doc.notebook.pages.len(),
                    };
                    doc.notebook.remap_destinations(|n|Some(if n>=insert_at {n+count} else {n}));
                    src_nb.remap_destinations(|n|(n<count).then_some(n+insert_at));
                    let prefix = Uuid::new_v4();
                    let rename = |key: &str|format!("{prefix}_{key}");
                    let mut clips = HashMap::default();
                    let mut caption_names = HashMap::default();
                    for mut clip in src_nb.audio_clips {
                        let id = Uuid::new_v4();
                        clips.insert(clip.id,id);
                        caption_names.insert(crate::engine::transcript::asset_name(clip.id),
                            crate::engine::transcript::asset_name(id));
                        clip.id = id;
                        clip.asset_name = rename(&clip.asset_name);
                        doc.notebook.audio_clips.push(clip);
                    }
                    doc.notebook.outline.extend(src_nb.outline);
                    for (i, mut p) in src_nb.pages.into_iter().enumerate() {
                        if p.pdf_page_index.is_some() {
                            p.pdf_asset = Some(rename(p.pdf_asset.as_deref().unwrap_or("source.pdf")));
                        }
                        p.background_asset = p.background_asset.as_deref().map(rename);
                        for image in &mut p.images { image.asset_name = rename(&image.asset_name); }
                        for stroke in &mut p.strokes {
                            stroke.audio_clip_id = stroke.audio_clip_id.and_then(|id|clips.get(&id).copied());
                        }
                        p.id = Uuid::new_v4();
                        doc.notebook.pages.insert(insert_at + i, p);
                        doc.quadtrees.insert(insert_at + i, None);
                    }
                    for (k, v) in src_assets.files {
                        let target = caption_names.remove(&k).unwrap_or_else(|| rename(&k));
                        doc.assets.files.insert(target, v);
                    }
                    doc.notebook.touch();
                    doc.dirty = true;
                    // Show what was just added (a picture page, a few PDF pages), not the page we left.
                    doc.go_to_page(insert_at);
                }
                let page_word = if count == 1 { "page" } else { "pages" };
                self.notify(format!("Imported {count} {page_word} into notebook"));
            }
            Err(e) => self.notify(format!("Import pages failed: {e}")),
        }
    }

    pub fn copy_active_page(&mut self) {
        let Some(doc) = self.active_doc() else { return };
        let index = doc.active_page;
        let mut page = doc.notebook.pages[index].clone();
        for link in std::sync::Arc::make_mut(&mut page.pdf_links) {
            link.target_page_index = link.target_page_index.filter(|&target| target == index).map(|_| 0);
        }
        let mut copy = Notebook::new("Copied page", None, CoverStyle::NoCover, page.paper_size(), page.template, page.theme);
        let mut keys: HashSet<String> = page.images.iter().map(|image| image.asset_name.clone()).collect();
        keys.extend(page.background_asset.clone());
        if page.pdf_page_index.is_some() { keys.insert(page.pdf_asset.clone().unwrap_or_else(|| "source.pdf".into())); }
        for clip in &doc.notebook.audio_clips {
            if page.strokes.iter().any(|stroke| stroke.audio_clip_id == Some(clip.id)) {
                keys.insert(clip.asset_name.clone());
                keys.insert(crate::engine::transcript::asset_name(clip.id));
                copy.audio_clips.push(clip.clone());
            }
        }
        copy.pages = vec![page];
        let assets = NotebookAssets { files: doc.assets.files.iter().filter(|(k, _)| keys.contains(*k)).map(|(k,v)| (k.clone(),v.clone())).collect() };
        let result = (|| {
            let file = tempfile::Builder::new().suffix(".notes").tempfile().map_err(|e| e.to_string())?;
            save_notes_archive(file.path(), &copy, &assets)?;
            Ok::<_, String>(file)
        })();
        match result {
            Ok(file) => { self.copied_page = Some(file); self.notify("Page copied. Use Add Page to paste it."); }
            Err(e) => self.notify(format!("Could not copy page: {e}")),
        }
    }

    /// Add a picture as a page of its own (works in notebooks and in marked-up PDFs alike).
    pub fn insert_image_page(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "tif", "tiff", "bmp", "gif"]).pick_file() else { return };
        let pos = self.add_page_position;
        self.import_pages_from_path(path, pos);
    }

    pub fn insert_blank_page(&mut self, pos: InsertPosition, template: PaperTemplate, theme: PaperTheme) {
        let Some(doc) = self.open_docs.get_mut(self.active_tab) else {
            return;
        };
        let (w, h) = doc
            .notebook
            .pages
            .get(doc.active_page)
            .map(|p| (p.width_mm, p.height_mm))
            .unwrap_or_else(|| doc.notebook.default_size.dimensions_mm());
        let mut page = Page::new(doc.notebook.default_size, template, theme);
        page.width_mm = w;
        page.height_mm = h;

        let idx = match pos {
            InsertPosition::Before => doc.active_page,
            InsertPosition::After => (doc.active_page + 1).min(doc.notebook.pages.len()),
            InsertPosition::LastPage => doc.notebook.pages.len(),
        };
        doc.notebook.remap_destinations(|n|Some(if n>=idx {n+1} else {n}));
        doc.notebook.pages.insert(idx, page);
        doc.quadtrees.insert(idx, None);
        doc.go_to_page(idx);
        doc.notebook.touch();
        doc.dirty = true;
    }

    pub fn active_doc(&self) -> Option<&OpenDocument> {
        self.open_docs.get(self.active_tab)
    }

    pub fn active_doc_mut(&mut self) -> Option<&mut OpenDocument> {
        self.open_docs.get_mut(self.active_tab)
    }

    pub fn close_tab(&mut self, idx: usize) {
        if idx >= self.open_docs.len() {
            return;
        }
        if self.recording_doc == Some(self.open_docs[idx].notebook.id) { self.finish_recording(); }
        // A save of this document may be running: let it land (and report a failure) before closing.
        let closing = self.open_docs[idx].notebook.id;
        if let Some(mut sess) = self.text_sessions.remove(&closing) {
            let before_rev = self.open_docs[idx].notebook.revision;
            sess.flush_into_notebook(&mut self.open_docs[idx].notebook);
            if self.open_docs[idx].notebook.revision != before_rev {
                self.open_docs[idx].dirty = true;
            }
        }
        let was_dirty = self.open_docs[idx].dirty;
        self.saver.settle(closing, std::time::Duration::from_secs(60));
        self.poll_saves();
        if self.open_docs[idx].dirty {
            self.save_open_doc(idx);
            if self.open_docs[idx].dirty { return; }
        }
        crate::engine::asyncload::Loader::global().cancel_doc(closing);
        let closed_pages: Vec<Uuid> = self.open_docs[idx].notebook.pages.iter().map(|p| p.id).collect();
        self.open_docs.remove(idx);
        self.ink_cache.evict_pages(&closed_pages);
        crate::engine::ink_chunks::evict_pages(&closed_pages);
        self.saver.forget(closing);
        crate::perf::trim_working_set_throttled();
        if was_dirty {
            super::cloud_page::push_closed_note_overwrite(self, &[closing], false);
        }
        self.active_capture = None;
        if self.open_docs.is_empty() {
            self.ink_cache.clear();
            crate::engine::ink_chunks::clear();
            self.screen = AppScreen::Library;
            self.presentation_mode = false;
            self.zoom_window.open = false;
            self.split_view = false;
            self.split_focus_secondary = false;
            self.split_tab = None;
            self.active_tab = 0;
        } else {
            if idx < self.active_tab { self.active_tab -= 1; }
            self.active_tab = self.active_tab.min(self.open_docs.len() - 1);
            self.split_tab = self.split_tab.and_then(|i| (i != idx).then(|| i - usize::from(i > idx)));
            if self.split_tab.is_none() {
                self.split_view = false;
                self.split_focus_secondary = false;
            }
        }
    }

    pub fn export_active_vector_pdf(&mut self) {
        self.export_rendered_pages(false, Default::default());
    }

    pub fn export_rendered_pages(&mut self, png: bool, layers: crate::engine::pdf_io::ExportLayers) {
        let Some(doc) = self.open_docs.get(self.active_tab) else {
            return;
        };
        let total = doc.notebook.pages.len();
        let indices: Vec<usize> = match self.export_range_mode {
            ExportRangeMode::AllPages => (0..total).collect(),
            ExportRangeMode::CurrentPage => vec![doc.active_page.min(total.saturating_sub(1))],
            ExportRangeMode::CustomRange => parse_page_range(&self.export_range_text, total),
        };
        if indices.is_empty() {
            self.notify("No valid pages in range");
            return;
        }
        let (label, ext) = match (png, indices.len()) {
            (true, 1) => ("PNG image", "png"),
            (true, _) => ("PNG images in ZIP", "zip"),
            _ => ("Vector PDF", "pdf"),
        };
        let base = doc.notebook.title.replace(['/', '\\', ':'], "_");
        let notebook = doc.notebook.clone();
        let assets = doc.assets.clone();
        if self.export_busy() {
            return;
        }
        let Some(path) = rfd::FileDialog::new().set_file_name(format!("{base}.{ext}"))
            .add_filter(label, &[ext]).save_file() else { return };
        self.spawn_export(&format!("Exporting {label}…"), move || {
            let result = (|| -> Result<(), String> {
                use std::io::Write;
                let dir = path.parent().ok_or("Invalid output folder")?;
                let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
                if png {
                    let render = |i| crate::engine::pdf_io::render_page_png(&notebook, &assets, i, 1800, layers);
                    if indices.len() == 1 {
                        tmp.write_all(&render(indices[0])?).map_err(|e| e.to_string())?;
                    } else {
                        let mut archive = zip::ZipWriter::new(tmp.as_file_mut());
                        for &i in &indices {
                            archive.start_file(format!("page-{:04}.png", i + 1), zip::write::SimpleFileOptions::default()
                                .compression_method(zip::CompressionMethod::Stored)).map_err(|e| e.to_string())?;
                            archive.write_all(&render(i)?).map_err(|e| e.to_string())?;
                        }
                        archive.finish().map_err(|e| e.to_string())?;
                    }
                } else {
                    crate::engine::pdf_io::export_pdf_layers(tmp.path(), &notebook, &assets, &indices, layers)?;
                }
                tmp.persist(path).map_err(|e| e.to_string())?;
                Ok(())
            })();
            match result {
                Ok(()) => {
                    let n = indices.len();
                    let page_word = if n == 1 { "page" } else { "pages" };
                    Ok((format!("Exported {n} {page_word} as {label}"), None))
                }
                Err(e) => Err(format!("Export failed: {e}")),
            }
        });
    }

    /// Export pages as SVG (the same page-selection rules as PDF export). One page -> save file;
    /// several -> pick a folder and write `<title>_p<N>.svg` for each.
    pub fn export_active_svg(&mut self) {
        let Some(doc) = self.open_docs.get(self.active_tab) else {
            return;
        };
        let total = doc.notebook.pages.len();
        let indices: Vec<usize> = match self.export_range_mode {
            ExportRangeMode::AllPages => (0..total).collect(),
            ExportRangeMode::CurrentPage => vec![doc.active_page.min(total.saturating_sub(1))],
            ExportRangeMode::CustomRange => parse_page_range(&self.export_range_text, total),
        };
        if indices.is_empty() {
            self.notify("No valid pages in range");
            return;
        }
        let base = doc.notebook.title.replace(['/', '\\', ':'], "_");
        let write = |path: std::path::PathBuf, page: &crate::model::document::Page| {
            std::fs::write(path, crate::engine::svg_io::page_to_svg(page, true)).map_err(|e| e.to_string())
        };
        if indices.len() == 1 {
            let Some(path) = rfd::FileDialog::new().set_file_name(format!("{base}.svg")).add_filter("SVG", &["svg"]).save_file() else {
                return;
            };
            match write(path, &doc.notebook.pages[indices[0]]) {
                Ok(()) => self.notify("Exported SVG"),
                Err(e) => self.notify(format!("SVG export failed: {e}")),
            }
        } else {
            let Some(dir) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            let mut ok = 0;
            for &i in &indices {
                if write(dir.join(format!("{base}_p{}.svg", i + 1)), &doc.notebook.pages[i]).is_ok() {
                    ok += 1;
                }
            }
            let page_word = if ok == 1 { "page" } else { "pages" };
            self.notify(format!("Exported {ok} SVG {page_word}"));
        }
    }

    pub fn export_active_xopp(&mut self) {
        let Some(doc) = self.active_doc() else {
            self.notify("Open a document first");
            return;
        };
        let bytes = match crate::engine::xopp::export_notebook_to_xopp_bytes(&doc.notebook) {
            Ok(b) => b,
            Err(e) => {
                self.notify(format!("Xournal++ export failed: {e}"));
                return;
            }
        };
        let default_name = format!("{}.xopp", doc.notebook.title.replace(['/', '\\', ':'], "_"));
        let Some(dest) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("Xournal++ document", &["xopp"])
            .save_file()
        else {
            return;
        };
        match crate::model::archive::write_file_atomically(&dest, &bytes) {
            Ok(()) => self.notify(format!("Exported {}", dest.display())),
            Err(e) => self.notify(format!("Xournal++ export failed: {e}")),
        }
    }

    /// Export the pages on a worker thread and hand the PDF to the print handler; a long notebook
    /// used to freeze the window for seconds while it was rendered on the UI thread.
    pub fn print_pages(&mut self, all: bool) {
        if self.export_busy() {
            return;
        }
        let Some(doc) = self.active_doc() else { return };
        let pages: Vec<usize> = if all { (0..doc.notebook.pages.len()).collect() } else { vec![doc.active_page] };
        let notebook = doc.notebook.clone();
        let assets = doc.assets.clone();
        self.spawn_export("Preparing pages for printing…", move || {
            let fail = |e: String| format!("Printing failed: {e}");
            let pdf = tempfile::Builder::new().prefix("NoteSys-print-").suffix(".pdf").tempfile().map_err(|e| fail(e.to_string()))?;
            crate::engine::pdf_io::export_notebook_to_pdf(pdf.path(), &notebook, &assets, &pages).map_err(fail)?;
            notesys_print::print_pdf(pdf.path()).map_err(fail)?;
            Ok(("Sent PDF to the print handler".to_owned(), Some(pdf)))
        });
    }

    /// True (and tells the user) while an export or print job is still running.
    fn export_busy(&mut self) -> bool {
        if self.export_worker.is_some() {
            self.notify("Another export is still running");
            return true;
        }
        false
    }

    /// Run a slow export on a worker thread; `job` returns the toast text (or an error toast).
    fn spawn_export(&mut self, busy: &str, job: impl FnOnce() -> ExportOutcome + Send + 'static) {
        match std::thread::Builder::new().name("notesys-export".into()).spawn(job) {
            Ok(handle) => {
                self.export_worker = Some(handle);
                self.notify(busy.to_owned());
            }
            Err(error) => self.notify(format!("Export failed: {error}")),
        }
    }

    pub fn poll_exports(&mut self) {
        if self.export_worker.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = self.export_worker.take()
        {
            match job.join().unwrap_or_else(|_| Err("Export failed: the worker stopped unexpectedly".into())) {
                Ok((message, keep)) => {
                    if let Some(file) = keep {
                        self.print_files.push(file);
                    }
                    self.notify(message);
                }
                Err(message) => self.notify(message),
            }
        } else if self.export_worker.is_some() {
            crate::perf::request_repaint_tier(crate::perf::RepaintTier::ClockOrSpinner);
        }
    }

    pub fn set_backup_folder(&mut self, folder: Option<PathBuf>) {
        self.backup_folder = folder;
        self.backup_due = self.backup_folder.as_ref().map(|_| Instant::now());
    }

    pub fn tick_backup(&mut self, ctx: &egui::Context) {
        use std::time::Duration;
        if self.backup_worker.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = self.backup_worker.take()
        {
            let result = job.join().unwrap_or_else(|_| Err("Backup worker stopped".into()));
            if let Err(message) = result {
                self.notify(format!("Automatic backup failed: {message}"));
                self.backup_due = self.backup_folder.as_ref().map(|_| Instant::now() + Duration::from_secs(300));
            }
        }
        if self.backup_worker.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }
        let (Some(folder), Some(due)) = (&self.backup_folder, self.backup_due) else { return };
        if due > Instant::now() {
            ctx.request_repaint_after(due.saturating_duration_since(Instant::now()));
            return;
        }
        let path = folder.join(format!("NoteSys-{}.zip", chrono::Local::now().format("%Y-%m-%d")));
        self.backup_due = None;
        self.library_writer.flush();
        self.backup_worker = Some(std::thread::spawn(move || crate::model::backup::backup_library(&path).map(|_| ())));
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    pub fn backup_library_dialog(&mut self) {
        self.save_all_dirty();
        self.persist_library();
        self.library_writer.flush();
        let stamp = chrono::Local::now().format("%Y-%m-%d").to_string();
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("NoteSys-backup-{stamp}.zip"))
            .add_filter("NoteSys backup", &["zip"])
            .save_file()
        else {
            return;
        };
        match crate::model::backup::backup_library(&path) {
            Ok(s) => self.notify(format!("Backed up {} files ({:.1} MB)", s.files, s.bytes as f64 / 1_048_576.0)),
            Err(e) => self.notify(format!("Backup failed: {e}")),
        }
    }

    pub fn restore_library_dialog(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("NoteSys backup", &["zip"]).pick_file() else {
            return;
        };
        // Validate & preview backup contents safely before overwriting user files (C003).
        match crate::model::backup::preview_backup(&path) {
            Ok(prev) => {
                self.save_all_dirty();
                let _ = self.saver.wait_all(std::time::Duration::from_secs(30));
                self.poll_saves();
                self.library_writer.flush();
                match crate::model::backup::restore_library(&path) {
                    Ok(s) => {
                        self.open_docs.clear();
                        self.library = load_library_index();
                        self.screen = AppScreen::Library;
                        self.notify(format!(
                            "Verified & restored {} notebook(s) ({} files, {:.1} MB) from backup",
                            prev.notebook_count,
                            s.files,
                            prev.total_bytes as f64 / 1_048_576.0
                        ));
                    }
                    Err(e) => self.notify(format!("Restore failed: {e}")),
                }
            }
            Err(e) => self.notify(format!("Backup validation failed: {e}")),
        }
    }

    pub fn export_image_format(
        &mut self,
        fmt: crate::engine::formats::ImageExportFormat,
        layers: crate::engine::pdf_io::ExportLayers,
    ) {
        let Some(doc) = self.open_docs.get(self.active_tab) else {
            return;
        };
        let total = doc.notebook.pages.len();
        let indices: Vec<usize> = match self.export_range_mode {
            ExportRangeMode::AllPages => (0..total).collect(),
            ExportRangeMode::CurrentPage => vec![doc.active_page.min(total.saturating_sub(1))],
            ExportRangeMode::CustomRange => parse_page_range(&self.export_range_text, total),
        };
        if indices.is_empty() {
            self.notify("No valid pages in range");
            return;
        }
        let base = doc.notebook.title.replace(['/', '\\', ':'], "_");
        let notebook = doc.notebook.clone();
        let assets = doc.assets.clone();
        if self.export_busy() {
            return;
        }
        let busy = format!("Exporting {}…", fmt.label());
        if indices.len() == 1 {
            let ext = fmt.ext();
            let Some(path) = rfd::FileDialog::new()
                .set_file_name(format!("{base}.{ext}"))
                .add_filter(fmt.label(), &[ext])
                .save_file()
            else {
                return;
            };
            self.spawn_export(&busy, move || {
                crate::engine::pdf_io::render_page_png(&notebook, &assets, indices[0], 1800, layers)
                    .and_then(|png| image::load_from_memory(&png).map_err(|e| e.to_string()))
                    .and_then(|dyn_img| crate::engine::formats::encode_image_bytes(&dyn_img, fmt))
                    .and_then(|bytes| std::fs::write(&path, bytes).map_err(|e| e.to_string()))
                    .map(|()| (format!("Exported {}", fmt.label()), None))
                    .map_err(|e| format!("Export failed: {e}"))
            });
        } else {
            let Some(dir) = rfd::FileDialog::new().pick_folder() else {
                return;
            };
            self.spawn_export(&busy, move || {
                crate::engine::formats::export_pages_as_images(&notebook, &assets, &indices, 1800, fmt, layers, &dir)
                    .map(|paths| (format!("Exported {} {} files", paths.len(), fmt.label()), None))
                    .map_err(|e| format!("Export failed: {e}"))
            });
        }
    }

    pub fn export_text_reviews_file(&mut self, markdown: bool) {
        let Some(doc) = self.open_docs.get(self.active_tab) else {
            return;
        };
        let ext = if markdown { "md" } else { "txt" };
        let base = doc.notebook.title.replace(['/', '\\', ':'], "_");
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{base}_reviews.{ext}"))
            .add_filter("Text Reviews", &[ext])
            .save_file()
        else {
            return;
        };
        let content = crate::engine::formats::export_text_reviews(&doc.notebook, markdown);
        match std::fs::write(&path, content) {
            Ok(()) => self.notify("Exported text reviews"),
            Err(e) => self.notify(format!("Export reviews failed: {e}")),
        }
    }

    pub fn export_active_notes_archive(&mut self) {
        self.save_open_doc(self.active_tab);
        let Some(doc) = self.open_docs.get(self.active_tab) else {
            return;
        };
        let default_name = format!("{}.notes", doc.notebook.title.replace(['/', '\\', ':'], "_"));
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("NoteSys note", &["notesysnote", "notes"])
            .save_file()
        else {
            return;
        };
        match save_notes_archive(&path, &doc.notebook, &doc.assets) {
            Ok(_) => {
                let id = doc.notebook.id;
                if !self.library.shared_copies.contains(&id) {
                    self.library.shared_copies.push(id);
                    self.persist_library();
                }
                self.notify("Saved shareable notebook copy");
            }
            Err(e) => self.notify(format!("Export failed: {e}")),
        }
    }
}

/// Result of a background export: the toast to show plus, for printing, the temp PDF the print
/// handler still reads; `Err` carries the complete error toast.
type ExportOutcome = Result<(String, Option<tempfile::NamedTempFile>), String>;

pub fn parse_page_range(spec: &str, total: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for part in spec.split(',') {
        let p = part.trim();
        if let Some((a, b)) = p.split_once('-') {
            if let (Ok(s), Ok(e)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) {
                let lo = s.min(e).max(1);
                let hi = s.max(e).min(total);
                for n in lo..=hi {
                    out.push(n - 1);
                }
            }
        } else if let Ok(n) = p.parse::<usize>()
            && n >= 1
            && n <= total
        {
            out.push(n - 1);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[cfg(test)]
mod toolbar_order_tests {
    use super::*;

    #[test]
    fn deleted_page_is_recoverable_after_archive_round_trip() {
        let mut nb = Notebook::quick_scratchpad(None);
        nb.pages.push(Page::new(PaperSize::A4, PaperTemplate::MusicStaff, PaperTheme::Cream));
        let id = nb.pages[1].id;
        let mut doc = OpenDocument::new(nb, NotebookAssets::default());
        doc.trash_page(1);
        assert_eq!(doc.notebook.pages.len(), 1);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recovery.notes");
        save_notes_archive(&path, &doc.notebook, &doc.assets).unwrap();
        let (nb, assets) = load_notes_archive(&path).unwrap();
        let mut reopened = OpenDocument::new(nb, assets);
        reopened.recover_page(0);
        assert_eq!(reopened.active_page, 1);
        assert_eq!(reopened.notebook.pages[1].id, id);
        assert_eq!(reopened.notebook.pages[1].template, PaperTemplate::MusicStaff);
        assert!(reopened.notebook.deleted_pages.is_empty());
    }

    #[test]
    fn toolbar_order_repairs_itself() {
        assert_eq!(normalize_toolbar_order(&[]), (0..12).collect::<Vec<u8>>());
        assert_eq!(normalize_toolbar_order(&[3, 3, 99, 0]), vec![3, 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11]);
    }
}

/// What the password sheet is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum LockMode {
    /// Open a locked notebook; optionally jump to a page afterwards.
    Unlock { jump: Option<usize> },
    /// Put a password on an unlocked notebook.
    Set,
    /// Take the password off (needs the current one).
    Remove,
    /// Replace the password (needs the current one).
    Change,
}

#[derive(Debug, Clone)]
pub struct LockPrompt {
    pub id: Uuid,
    pub mode: LockMode,
    pub old: String,
    pub pw: String,
    pub pw2: String,
    pub hint: String,
    pub error: String,
}

impl LockPrompt {
    pub fn new(id: Uuid, mode: LockMode) -> Self {
        Self { id, mode, old: String::new(), pw: String::new(), pw2: String::new(), hint: String::new(), error: String::new() }
    }
}

/// The brush behind the Pencil tool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BrushChoice {
    Builtin(crate::engine::graphite::PencilGrade),
}

impl Default for BrushChoice {
    fn default() -> Self {
        BrushChoice::Builtin(crate::engine::graphite::PencilGrade::Hb)
    }
}

impl ToolConfig {
    /// Stamp the selected brush onto a stroke drawn with the Pencil tool.
    pub fn apply_brush(&self, stroke: &mut crate::model::ink::Stroke) {
        if stroke.tool != PenTool::Pencil {
            return;
        }
        // The Procreate pen draws with its brush; a brush deleted from the library falls back to HB
        // instead of vanishing.
        if self.procreate_pen
            && let Some(id) = self.procreate_brush.filter(|id| crate::model::brushes::contains(*id))
        {
            stroke.brush = Some(id);
            return;
        }
        let BrushChoice::Builtin(g) = self.brush_choice;
        stroke.pencil_grade = g;
    }
}

#[cfg(test)]
mod export_worker_tests {
    use super::*;

    #[test]
    fn background_export_reports_its_result_and_rejects_overlapping_jobs() {
        let _ = crate::bench::test_data_dir();
        let ctx = egui::Context::default();
        let mut app = NoteSysApp::with_context(&ctx, None);
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        app.spawn_export("Working…", move || {
            let _ = go_rx.recv();
            let tmp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
            Ok(("Exported 3 pages as Vector PDF".to_owned(), Some(tmp)))
        });
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("Working…"));
        // A second request while the first is running is refused instead of queued or blocked.
        assert!(app.export_busy());
        app.poll_exports();
        assert!(app.export_worker.is_some(), "an unfinished job must stay pending, never be joined");
        go_tx.send(()).ok();
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while app.export_worker.is_some() && Instant::now() < deadline {
            app.poll_exports();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(app.export_worker.is_none());
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("Exported 3 pages as Vector PDF"));
        assert_eq!(app.print_files.len(), 1, "the print temp file must outlive the job");

        app.spawn_export("Working…", || Err("Export failed: disk full".into()));
        while app.export_worker.is_some() {
            app.poll_exports();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("Export failed: disk full"));
    }
}

#[cfg(test)]
mod save_debounce_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_loading_page_remains_unavailable_until_its_original_replaces_it() {
        let mut d = OpenDocument::new(Notebook::quick_scratchpad(None), NotebookAssets::default());
        let page_id = d.notebook.pages[0].id;
        d.unhydrated_pages.insert(page_id);
        assert!(!d.page_is_ready(0));
        assert!(!d.page_is_ready(1));
        d.unhydrated_pages.remove(&page_id);
        assert!(d.page_is_ready(0));
    }

    #[test]
    fn a_save_waits_for_a_quiet_moment_but_never_longer_than_three_seconds() {
        let mut d = OpenDocument::new(Notebook::quick_scratchpad(None), NotebookAssets::default());
        let t0 = Instant::now();
        // nothing unsaved: never due for a save by itself (the caller checks `dirty`)
        d.track_edits(t0);
        assert!(d.dirty_since.is_none());
        d.dirty = true;
        d.track_edits(t0);
        assert!(!d.save_due(t0 + Duration::from_millis(100)), "too soon after the edit");
        assert!(d.save_due(t0 + Duration::from_millis(450)), "quiet for 400 ms");
        // keep editing: every change restarts the quiet period
        d.notebook.pages[0].ink_rev += 1;
        d.track_edits(t0 + Duration::from_millis(300));
        assert!(!d.save_due(t0 + Duration::from_millis(600)));
        d.notebook.pages[0].ink_rev += 1;
        d.track_edits(t0 + Duration::from_millis(2900));
        assert!(!d.save_due(t0 + Duration::from_millis(2950)), "still being edited");
        assert!(d.save_due(t0 + Duration::from_millis(3050)), "the 3 s cap forces a save during continuous writing");
    }

    #[test]
    fn open_doc_starts_saved_and_keeps_edits_in_ram_until_closed() {
        let _ = crate::bench::test_data_dir();
        let ctx = egui::Context::default();
        let mut app = NoteSysApp::with_context(&ctx, None);
        let mut d = OpenDocument::new(Notebook::quick_scratchpad(None), NotebookAssets::default());
        assert_eq!(d.save_status, SaveStatus::Saved { rev: d.notebook.revision });
        let nb_id = d.notebook.id;
        d.dirty = true;
        d.notebook.touch();
        app.open_docs.push(d);
        app.autosave_tick(Instant::now() + Duration::from_secs(30));
        // Open doc stays dirty in RAM without spawning an eager background save.
        assert!(app.open_docs[0].dirty);
        assert!(matches!(app.open_docs[0].save_status, SaveStatus::Saved { .. }));
        app.close_tab(0);
        assert!(app.open_docs.is_empty());
        assert!(notebook_archive_path(nb_id).exists());
    }

    #[test]
    fn evict_inactive_tab_textures_clears_pdf_and_quadtrees_without_images() {
        let _ = crate::bench::test_data_dir();
        let ctx = egui::Context::default();
        let mut app = NoteSysApp::with_context(&ctx, None);
        let mut d0 = OpenDocument::new(Notebook::quick_scratchpad(None), NotebookAssets::default());
        let mut d1 = OpenDocument::new(Notebook::quick_scratchpad(None), NotebookAssets::default());
        d0.ensure_quadtree(0);
        d1.ensure_quadtree(0);
        assert!(d0.textures.is_empty() && d0.quadtrees[0].is_some());
        assert!(d1.quadtrees[0].is_some());
        app.open_docs.push(d0);
        app.open_docs.push(d1);
        app.active_tab = 1;
        app.evict_inactive_tab_textures();
        assert!(app.open_docs[0].quadtrees[0].is_none(), "inactive tab quadtree evicted even when doc.textures is empty");
        assert!(app.open_docs[1].quadtrees[0].is_some(), "active tab quadtree preserved");
    }
}
