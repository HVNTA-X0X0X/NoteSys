//! Preferences that survive a restart: appearance and window material.
//!
//! Stored as one JSON string in eframe's key/value storage. Every field has a default and is
//! clamped on load, so an old or hand-edited file can never produce an unusable UI.

use serde::{Deserialize, Serialize};

const KEY: &str = "notesys_prefs_v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub backup_folder: Option<std::path::PathBuf>,
    /// 0 = follow Windows, 1 = light, 2 = dark.
    pub theme_mode: u8,
    /// `None` follows the operating system's reduced-motion setting.
    pub reduce_motion: Option<bool>,
    pub low_power: Option<bool>,
    pub auto_upscale_images: bool,
    pub ui_scale: f32,
    /// Stylus: side buttons, palm rejection, prediction.
    pub pen: crate::engine::pen::PenConfig,
    pub pressure_curve: crate::engine::input::PressureCurve,
    pub pressure_bezier: [f32; 4],
    pub pressure_enabled: bool,
    pub tilt_sensitivity: f32,
    /// Window material: 0 = Mica, 1 = Mica Alt, 2 = Solid.
    pub backdrop: u8,
    /// How much of the theme colour is laid over the backdrop: 0 = pure Mica, 1 = solid.
    pub mica_tint: f32,
    /// User-selectable NoteSys accent color (sRGB).
    pub accent_color: [u8; 3],
    /// Colour vibrancy of the interface: 1.0 = as designed, above = more saturated.
    pub vibrancy: f32,
    /// The interface font (a family installed on the computer); `None` is NoteSys Sans.
    pub ui_font: Option<String>,
    /// How incoming pen samples are smoothed.
    pub writing_feel: crate::engine::smoothing_core::WritingFeel,
    /// Handwriting recognition language ("Auto Detect" or a language name) and indexing switch.
    /// UI display language BCP-47 tag (`None` = automatically match OS system language).
    #[serde(default)]
    pub app_language: Option<String>,
    pub recognition_language: String,
    pub index_handwriting: bool,
    #[serde(default = "default_true_pref")]
    pub auto_ocr_pdf: bool,
    #[serde(default = "default_true_pref")]
    pub compact_lzx_saves: bool,
    /// GoodNotes Document Editing preferences.
    pub pull_to_add_page: bool,
    pub show_hover_preview: bool,
    pub default_scroll_horizontal: bool,
    pub zoom_auto_advance: bool,
    pub auto_open_imported: bool,
    pub open_docs_as_tabs: bool,
    #[serde(default)]
    pub page_color_mode: crate::model::settings::PageColorMode,
    #[serde(default = "default_true_pref")]
    pub show_annotations: bool,
    /// Editor toolbar: item indices in display order, and which are hidden.
    pub toolbar_order: Vec<u8>,
    pub toolbar_hidden: Vec<u8>,
    /// Last-viewed page index per notebook UUID string, persisted across restarts.
    #[serde(default)]
    pub last_viewed_pages: std::collections::BTreeMap<String, usize>,
}

fn default_true_pref() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            backup_folder: None,
            theme_mode: 0,
            reduce_motion: None,
            low_power: None,
            auto_upscale_images: false,
            ui_scale: 1.0,
            pen: Default::default(),
            pressure_curve: Default::default(),
            pressure_bezier: crate::engine::pen::DEFAULT_BEZIER,
            pressure_enabled: true,
            tilt_sensitivity: 1.0,
            backdrop: 2,
            mica_tint: 1.0,
            accent_color: [0, 122, 255],
            vibrancy: 1.0,
            ui_font: None,
            writing_feel: Default::default(),
            app_language: None,
            recognition_language: "Auto Detect".to_string(),
            index_handwriting: true,
            auto_ocr_pdf: true,
            compact_lzx_saves: true,
            pull_to_add_page: true,
            show_hover_preview: true,
            default_scroll_horizontal: false,
            zoom_auto_advance: true,
            auto_open_imported: true,
            open_docs_as_tabs: true,
            page_color_mode: Default::default(),
            show_annotations: true,
            toolbar_order: crate::ui::state::DEFAULT_TOOLBAR_ORDER.to_vec(),
            toolbar_hidden: vec![9],
            last_viewed_pages: std::collections::BTreeMap::new(),
        }
    }
}

impl Prefs {
    pub fn clamped(mut self) -> Self {
        let fix = |v: f32, lo: f32, hi: f32, d: f32| if v.is_finite() { v.clamp(lo, hi) } else { d };
        // Older builds bound the upper barrel button to Smart Lasso (and a click to the radial
        // palette). That made the pen's eraser button switch to the lasso, so it is now an eraser.
        for b in self.pen.barrel.buttons.iter_mut() {
            if b.hold == crate::engine::pen::PenAction::SmartLasso {
                b.hold = crate::engine::pen::PenAction::MomentaryStrokeEraser;
                if b.click == crate::engine::pen::PenAction::QuickToolRadial {
                    b.click = crate::engine::pen::PenAction::Disabled;
                }
            }
        }
        self.vibrancy = fix(self.vibrancy, 0.4, 2.0, 1.0);
        self.theme_mode = self.theme_mode.min(2);
        self.ui_scale = fix(self.ui_scale, 0.85, 1.4, 1.0);
        for v in self.pressure_bezier.iter_mut() {
            *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
        }
        self.tilt_sensitivity = fix(self.tilt_sensitivity, 0.0, 1.0, 1.0);
        self.pen.predict_ms = fix(self.pen.predict_ms, 0.0, 24.0, 8.0);
        self.backdrop = self.backdrop.min(2);
        self.mica_tint = fix(self.mica_tint, 0.0, 1.0, 0.25);
        // The previous factory order is treated as "never customised" and moves to the new default.
        if self.toolbar_order == (0..crate::ui::state::TOOLBAR_ITEMS.len() as u8).collect::<Vec<u8>>() {
            self.toolbar_order = crate::ui::state::DEFAULT_TOOLBAR_ORDER.to_vec();
        }
        self.toolbar_order = crate::ui::state::normalize_toolbar_order(&self.toolbar_order);
        if self.toolbar_order == crate::ui::state::DEFAULT_TOOLBAR_ORDER.to_vec() && self.toolbar_hidden.is_empty() {
            self.toolbar_hidden = vec![9];
        }
        self.toolbar_hidden.retain(|i| (*i as usize) < crate::ui::state::TOOLBAR_ITEMS.len());
        while self.last_viewed_pages.len() > 256 {
            if let Some(first_key) = self.last_viewed_pages.keys().next().cloned() {
                self.last_viewed_pages.remove(&first_key);
            } else {
                break;
            }
        }
        self
    }

    pub fn load(storage: Option<&dyn eframe::Storage>) -> Self {
        storage
            .and_then(|s| s.get_string(KEY))
            .and_then(|j| serde_json::from_str::<Prefs>(&j).ok())
            .unwrap_or_default()
            .clamped()
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        if let Ok(j) = serde_json::to_string(self) {
            storage.set_string(KEY, j);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_lasso_binding_on_the_barrel_button_becomes_an_eraser_on_load() {
        use crate::engine::pen::{ButtonBinding, PenAction};
        let mut p = Prefs::default();
        p.pen.barrel.buttons[1] = ButtonBinding { hold: PenAction::SmartLasso, click: PenAction::QuickToolRadial, double: PenAction::Disabled };
        let p = p.clamped();
        assert_eq!(p.pen.barrel.buttons[1].hold, PenAction::MomentaryStrokeEraser);
        assert_eq!(p.pen.barrel.buttons[1].click, PenAction::Disabled);
    }

    #[test]
    fn round_trips_through_json() {
        let p = Prefs { theme_mode: 2, mica_tint: 0.6, backdrop: 1, reduce_motion: Some(true), ..Prefs::default() };
        let back: Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn missing_fields_take_defaults_and_bad_values_are_clamped() {
        let p: Prefs = serde_json::from_str(r#"{"mica_tint": 9.0, "theme_mode": 7, "backdrop": 9}"#).unwrap();
        let p = p.clamped();
        assert_eq!(p.mica_tint, 1.0);
        assert_eq!(p.backdrop, 2);
        assert_eq!(p.theme_mode, 2);
        assert!(Prefs { ui_scale: f32::NAN, ..Prefs::default() }.clamped().ui_scale == 1.0);
    }

    #[test]
    fn old_glass_preferences_are_ignored_not_fatal() {
        let p: Prefs = serde_json::from_str(r#"{"glass_clarity": 0.1, "glass_refraction": 0.9, "ui_scale": 1.2}"#).unwrap();
        assert_eq!(p.ui_scale, 1.2);
        assert_eq!(p.mica_tint, Prefs::default().mica_tint);
    }

    #[test]
    fn pen_settings_survive_a_round_trip_and_bad_values_are_repaired() {
        use crate::engine::pen::{ButtonSource, PenAction};
        let mut p = Prefs::default();
        p.pen.barrel.buttons[0].hold = PenAction::PanHand;
        p.pen.barrel.sources[1] = ButtonSource::ThirdButton;
        p.pressure_bezier = [0.1, 0.9, 0.7, 1.0];
        let back: Prefs = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        let bad: Prefs = serde_json::from_str(r#"{"pressure_bezier": [5.0, -2.0, 0.5, 0.5], "pen": {"predict_ms": 9000.0}}"#).unwrap();
        let bad = bad.clamped();
        assert_eq!(bad.pressure_bezier, [1.0, 0.0, 0.5, 0.5]);
        assert_eq!(bad.pen.predict_ms, 24.0);
        // Missing pen settings fall back to the documented defaults.
        let old: Prefs = serde_json::from_str(r#"{"theme_mode": 1}"#).unwrap();
        assert_eq!(old.pen, crate::engine::pen::PenConfig::default());
    }

    #[test]
    fn garbage_json_falls_back_to_defaults() {
        assert!(serde_json::from_str::<Prefs>("not json").is_err());
    }
}


#[cfg(test)]
mod low_power_pref_tests {
    use super::*;

    #[test]
    fn low_power_pref_defaults_to_none_and_roundtrips_cleanly() {
        assert_eq!(Prefs::default().low_power, None);
        let legacy: Prefs = serde_json::from_str(r#"{"theme_mode":1}"#).unwrap();
        assert_eq!(legacy.low_power, None);
        let p = Prefs { low_power: Some(true), ..Prefs::default() };
        let encoded = serde_json::to_string(&p).unwrap();
        let decoded: Prefs = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.low_power, Some(true));
    }
}
