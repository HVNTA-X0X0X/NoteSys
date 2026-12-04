//! App settings that are not tied to a document: the Document Editing and Stylus & Palm
//! Rejection pages of the settings sheet. Saved as `settings.json` in the app data folder.
//! (The master password and its privacy options live in `masterlock`.)

#[cfg(test)]
use std::fs;

use serde::{Deserialize, Serialize};

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scrolling {
    Horizontal,
    Vertical,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolPosition {
    Top,
    Bottom,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoRedoPosition {
    Left,
    Right,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensitivity {
    Low,
    Medium,
    High,
}

#[cfg(test)]
impl Sensitivity {
    /// Radius in mm around the pen within which touch is ignored while it hovers.
    pub fn palm_radius_mm(self) -> f32 {
        match self {
            Sensitivity::Low => 12.0,
            Sensitivity::Medium => 22.0,
            Sensitivity::High => 36.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageColorMode {
    #[default]
    Normal,
    InvertDark,
    Sepia,
    HighContrast,
    CustomTint([u8; 3]),
}

impl PageColorMode {
    /// Transform an opaque RGB triple in place according to this viewing mode.
    #[inline]
    pub fn process_rgb(self, rgb: [u8; 3]) -> [u8; 3] {
        let [r, g, b] = rgb;
        match self {
            PageColorMode::Normal => [r, g, b],
            PageColorMode::InvertDark => {
                // Soft dark charcoal floor (#1C1D22) preserving ink legibility without pure black crush.
                let inv = |v: u8| -> u8 {
                    let i = 255u16.saturating_sub(v as u16);
                    ((28 + (i * 222) / 255).min(250)) as u8
                };
                [inv(r), inv(g), inv(b)]
            }
            PageColorMode::Sepia => {
                let lum = (77 * r as u32 + 150 * g as u32 + 29 * b as u32) >> 8;
                let tr = ((lum * 250) / 255 + 14).min(255) as u8;
                let tg = ((lum * 224) / 255 + 10).min(248) as u8;
                let tb = ((lum * 182) / 255 + 4).min(230) as u8;
                [tr, tg, tb]
            }
            PageColorMode::HighContrast => {
                let hc = |v: u8| -> u8 {
                    let s = ((v as i32 - 128) * 180) / 100 + 128;
                    s.clamp(0, 255) as u8
                };
                [hc(r), hc(g), hc(b)]
            }
            PageColorMode::CustomTint([tr, tg, tb]) => [
                ((r as u16 * tr as u16) / 255) as u8,
                ((g as u16 * tg as u16) / 255) as u8,
                ((b as u16 * tb as u16) / 255) as u8,
            ],
        }
    }

    /// Apply this mode to straight-alpha RGBA pixel bytes in place.
    #[cfg(test)]
    pub fn apply_lut_rgba(self, rgba: &mut [u8]) {
        if self == PageColorMode::Normal {
            return;
        }
        match self {
            PageColorMode::Normal => {}
            PageColorMode::InvertDark | PageColorMode::HighContrast => {
                let mut lut = [0u8; 256];
                for (i, slot) in lut.iter_mut().enumerate() {
                    *slot = self.process_rgb([i as u8, 0, 0])[0];
                }
                for px in rgba.as_chunks_mut::<4>().0 {
                    px[0] = lut[px[0] as usize];
                    px[1] = lut[px[1] as usize];
                    px[2] = lut[px[2] as usize];
                }
            }
            PageColorMode::Sepia | PageColorMode::CustomTint(_) => {
                for px in rgba.as_chunks_mut::<4>().0 {
                    let [r, g, b] = self.process_rgb([px[0], px[1], px[2]]);
                    px[0] = r;
                    px[1] = g;
                    px[2] = b;
                }
            }
        }
    }
}

#[cfg(test)]
fn default_true() -> bool {
    true
}

#[cfg(test)]
fn default_laser_fade() -> f32 {
    1.2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaserStyle {
    #[default]
    Standard,
    WhiteburnGlow,
}

impl LaserStyle {
    pub const ALL: [LaserStyle; 2] = [Self::Standard, Self::WhiteburnGlow];
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard Trail",
            Self::WhiteburnGlow => "Whiteburn Glow",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PenSlotPreset {
    pub tool: super::ink::PenTool,
    pub color: super::ink::RgbaColor,
    pub width_mm: f32,
    pub grade: crate::engine::graphite::PencilGrade,
}

impl Default for PenSlotPreset {
    fn default() -> Self {
        Self {
            tool: super::ink::PenTool::FountainPen,
            color: super::ink::RgbaColor::rgb(18, 18, 22),
            width_mm: 0.65,
            grade: crate::engine::graphite::PencilGrade::Hb,
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Document Editing
    pub automatic_screen_lock: bool,
    pub status_bar: bool,
    pub pull_to_add_page: bool,
    pub show_page_number: bool,
    pub scrolling: Scrolling,
    pub show_hover_preview: bool,
    pub tool_position: ToolPosition,
    pub undo_redo_position: UndoRedoPosition,
    pub zoom_window_auto_advance: bool,
    pub auto_open_imported: bool,
    pub open_documents_as_tabs: bool,
    // Page Viewing & Annotations
    #[serde(default)]
    pub page_color_mode: PageColorMode,
    #[serde(default = "default_true")]
    pub show_annotations: bool,
    // Laser Pointer
    #[serde(default)]
    pub laser_style: LaserStyle,
    #[serde(default = "default_laser_fade")]
    pub laser_fade_secs: f32,
    // Stylus & Palm Rejection
    pub single_finger_panning: bool,
    pub palm_sensitivity: Sensitivity,
    // Writing Aids
    pub spellcheck: bool,
    // Language and handwriting recognition
    pub recognition_language: String,
    pub index_handwriting: bool,
}

/// Languages offered for handwriting recognition ("Auto Detect" first).
#[cfg(test)]
pub const RECOGNITION_LANGUAGES: [&str; 11] = ["Auto Detect", "Deutsch", "English (UK)", "English (US)", "Espa\u{f1}ol", "Fran\u{e7}ais", "Italiano", "Nederlands", "Portugu\u{ea}s (Brasil)", "Portugu\u{ea}s (Portugal)", "T\u{fc}rk\u{e7}e"];

#[cfg(test)]
impl Default for Settings {
    fn default() -> Self {
        Self {
            automatic_screen_lock: true,
            status_bar: true,
            pull_to_add_page: true,
            show_page_number: true,
            scrolling: Scrolling::Vertical,
            show_hover_preview: true,
            tool_position: ToolPosition::Top,
            undo_redo_position: UndoRedoPosition::Left,
            zoom_window_auto_advance: true,
            auto_open_imported: true,
            open_documents_as_tabs: true,
            page_color_mode: PageColorMode::Normal,
            show_annotations: true,
            laser_style: LaserStyle::Standard,
            laser_fade_secs: 1.2,
            single_finger_panning: true,
            palm_sensitivity: Sensitivity::Medium,
            spellcheck: true,
            recognition_language: RECOGNITION_LANGUAGES[0].to_string(),
            index_handwriting: true,
        }
    }
}

#[cfg(test)]
impl Settings {
    pub(crate) fn load_from(path: &std::path::Path) -> Self {
        fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub(crate) fn save_to(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json).map_err(|e| e.to_string())?;
        fs::rename(&tmp, path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_reference_screens() {
        let s = Settings::default();
        assert!(s.show_page_number && s.show_hover_preview && s.zoom_window_auto_advance);
        assert_eq!(s.palm_sensitivity, Sensitivity::Medium);
        assert_eq!(s.tool_position, ToolPosition::Top);
        assert_eq!(s.undo_redo_position, UndoRedoPosition::Left);
    }

    #[test]
    fn round_trips_through_disk_and_tolerates_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let s = Settings {
            scrolling: Scrolling::Horizontal,
            palm_sensitivity: Sensitivity::High,
            ..Default::default()
        };
        s.save_to(&p).unwrap();
        assert_eq!(Settings::load_from(&p), s);
        // an older file with only one field still loads, other values default
        fs::write(&p, br#"{"show_page_number": false}"#).unwrap();
        let old = Settings::load_from(&p);
        assert!(!old.show_page_number && old.status_bar);
        // garbage falls back to defaults rather than crashing
        fs::write(&p, b"{{{").unwrap();
        assert_eq!(Settings::load_from(&p), Settings::default());
    }

    #[test]
    fn recognition_language_defaults_to_auto_and_is_one_of_the_offered_choices() {
        let s = Settings::default();
        assert_eq!(s.recognition_language, "Auto Detect");
        assert!(RECOGNITION_LANGUAGES.contains(&s.recognition_language.as_str()));
        assert!(s.index_handwriting);
        let mut seen = std::collections::HashSet::new();
        assert!(RECOGNITION_LANGUAGES.iter().all(|l| seen.insert(*l)), "no duplicates");
    }

    #[test]
    fn palm_radius_grows_with_sensitivity() {
        assert!(Sensitivity::Low.palm_radius_mm() < Sensitivity::Medium.palm_radius_mm());
        assert!(Sensitivity::Medium.palm_radius_mm() < Sensitivity::High.palm_radius_mm());
    }

    #[test]
    fn page_color_mode_processes_rgb_and_lut_consistently() {
        let white = [255u8, 255, 255];
        let dark = PageColorMode::InvertDark.process_rgb(white);
        assert!(dark[0] < 40 && dark[1] < 40 && dark[2] < 40);
        let sepia = PageColorMode::Sepia.process_rgb(white);
        assert!(sepia[0] > sepia[1] && sepia[1] > sepia[2]);
        let mut rgba = vec![255, 255, 255, 255, 10, 20, 30, 128];
        PageColorMode::InvertDark.apply_lut_rgba(&mut rgba);
        assert_eq!(&rgba[0..3], &dark);
        assert_eq!(rgba[3], 255);
        assert_eq!(rgba[7], 128);
    }

    #[test]
    fn legacy_settings_files_with_unknown_fields_still_load_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        fs::write(&p, br#"{"spellcheck": true, "legacy_extra_flag": true}"#).unwrap();
        let loaded = Settings::load_from(&p);
        assert!(loaded.spellcheck);
    }
}
