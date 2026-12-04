//! User-defined Custom Paper Templates: create, edit, persist to JSON, insert, and delete.

use std::path::Path;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::archive::app_data_dir;
use super::document::{Page, PaperTemplate, PaperTheme};
use super::ink::RgbaColor;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomPaperTemplate {
    pub id: Uuid,
    pub name: String,
    pub width_mm: f32,
    pub height_mm: f32,
    pub bg_color: RgbaColor,
    pub line_color: RgbaColor,
    pub base_template: PaperTemplate,
    pub line_spacing_mm: f32,
    pub margin_left_mm: f32,
}

impl Default for CustomPaperTemplate {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            name: "Custom Ruled".to_string(),
            width_mm: 210.0,
            height_mm: 297.0,
            bg_color: RgbaColor::rgb(255, 255, 255),
            line_color: RgbaColor::rgb(205, 215, 230),
            base_template: PaperTemplate::RuledMedium,
            line_spacing_mm: 7.0,
            margin_left_mm: 26.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CustomTemplateStore {
    pub templates: Vec<CustomPaperTemplate>,
}

impl CustomTemplateStore {
    pub fn store_path() -> std::path::PathBuf {
        app_data_dir().join("custom_templates.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::store_path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::store_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, bytes).map_err(|e| e.to_string())
    }

    pub fn create(&mut self, mut tpl: CustomPaperTemplate) -> Uuid {
        tpl.id = Uuid::new_v4();
        if tpl.name.trim().is_empty() {
            tpl.name = format!("Custom {}", self.templates.len() + 1);
        }
        let id = tpl.id;
        self.templates.push(tpl);
        id
    }

    pub fn update(&mut self, tpl: CustomPaperTemplate) -> bool {
        if let Some(slot) = self.templates.iter_mut().find(|t| t.id == tpl.id) {
            *slot = tpl;
            true
        } else {
            false
        }
    }

    pub fn delete(&mut self, id: Uuid) -> bool {
        let before = self.templates.len();
        self.templates.retain(|t| t.id != id);
        self.templates.len() != before
    }

    pub fn apply_to_page(tpl: &CustomPaperTemplate, page: &mut Page) {
        page.width_mm = tpl.width_mm.clamp(40.0, 1200.0);
        page.height_mm = tpl.height_mm.clamp(40.0, 1800.0);
        page.template = tpl.base_template;
        page.theme = PaperTheme::Custom {
            background: tpl.bg_color,
            foreground: tpl.line_color,
        };
        page.bump_dirty();
    }

    pub fn build_page(tpl: &CustomPaperTemplate) -> Page {
        let mut p = Page::new(super::document::PaperSize::A4, tpl.base_template, PaperTheme::White);
        Self::apply_to_page(tpl, &mut p);
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_template_crud_and_persistence_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("custom_templates.json");
        let mut store = CustomTemplateStore::default();
        let id = store.create(CustomPaperTemplate {
            name: "Lab Grid 5mm".into(),
            width_mm: 180.0,
            height_mm: 240.0,
            bg_color: RgbaColor::rgb(252, 250, 240),
            line_color: RgbaColor::rgb(170, 185, 210),
            base_template: PaperTemplate::Grid,
            ..Default::default()
        });
        assert_eq!(store.templates.len(), 1);
        let mut updated = store.templates[0].clone();
        updated.name = "Engineering Lab".into();
        assert!(store.update(updated));
        store.save_to(&path).unwrap();

        let loaded = CustomTemplateStore::load_from(&path);
        assert_eq!(loaded.templates.len(), 1);
        assert_eq!(loaded.templates[0].name, "Engineering Lab");

        let page = CustomTemplateStore::build_page(&loaded.templates[0]);
        assert!((page.width_mm - 180.0).abs() < 0.01);
        assert!(matches!(page.theme, PaperTheme::Custom { .. }));

        let mut store2 = loaded;
        assert!(store2.delete(id));
        assert!(store2.templates.is_empty());
    }
}
