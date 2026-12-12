//! NoteSys Dedicated Rich-Text Engine (`notesys-text`).
//!
//! GUI-independent, zero-external-dependency document-oriented text engine shared across
//! the typed document editor, notebook text boxes, and whiteboard text objects:
//! - Unicode & extended grapheme-cluster-aware cursor movement and selection
//! - Bidirectional (LTR / RTL) paragraph base-direction detection
//! - Per-span rich character formatting & paragraph styles (headings, lists, quotes, page breaks)
//! - Structured tables and inline objects (images, equations, attachments)
//! - Incremental per-paragraph dirty layout cache & automatic page pagination
//! - Lossless Markdown interoperability (`from_markdown` / `to_markdown`)
//! - Search & replace and bounded command-based Undo/Redo history

pub mod document;
pub mod grapheme;
pub mod layout;
pub mod markdown;

pub use document::{
    CharStyle, Cursor, InlineObject, Paragraph, ParagraphAlign, ParagraphKind, Selection,
    StyleRun, TextDocument, TextHistory, TextTable,
};
pub use grapheme::{
    BaseDirection, detect_base_direction, grapheme_count, next_grapheme_boundary,
    prev_grapheme_boundary,
};
pub use layout::{PageMetrics, PaginatedPage, PaginationEngine};
