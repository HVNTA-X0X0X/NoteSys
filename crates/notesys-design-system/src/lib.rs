//! NoteSys Centralized Design System.
//!
//! Framework-independent semantic tokens, OKLCH/WCAG contrast utilities, tabular numerical
//! presentation, Slidshift/Typogram layout & typography presets, Shotreel keyframe timelines,
//! DesignBookmark local resource catalogs, and analytical spring/curve motion physics.

pub mod command_morph;
pub mod dissolve_delete;
pub mod flight_placement;
pub mod kokonut;
pub mod kokonut_extra;
pub mod layouts;
pub mod morph_icon;
pub mod motion;
pub mod nsm;
#[allow(unused_imports)]
pub use nsm as nsminimal;
pub mod numbers;
pub mod pending_work;
pub mod resources;
pub mod timeline;
pub mod tokens;
