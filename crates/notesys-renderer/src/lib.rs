//! NoteSys GUI-Independent Document Renderer Core.
//!
//! Owns the rendering architecture shared between the existing raster/GL path and the
//! WGPU/Iced custom widget backend (Section 4 of NoteSys Master Specification):
//! - Resolution-independent viewport transforms & visibility culling
//! - Incremental dirty-region tracking (never redraw an entire notebook for one stroke)
//! - Bounded LRU tile cache with strict memory cap and dirty-rect invalidation
//! - Hardware-agnostic vector/image/PDF/text display list
//! - Event-driven frame scheduler (60/120 Hz budget, near-zero idle redraws) & device-loss recovery

pub mod commands;
pub mod dirty;
pub mod tiles;
pub mod viewport;
