//! NoteSys core: the document model and the egui-free engine.
//!
//! The source files live in the legacy crate's `src/model` and `src/engine` and are compiled here
//! by path, so there is a single copy. Modules that need egui (input, pen, pdf_view, the egui
//! painter in `smoothing`) are not part of the core.

#[path = "../../../src/model/mod.rs"]
pub mod model;
pub mod engine;
