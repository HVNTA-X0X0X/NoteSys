//! Reusable custom signature library (cursive stroke signatures, font-rendered typed
//! signatures, and imported signature images) stored in `signatures.json`.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::ink::{PageImage, RgbaColor, Stroke};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SignatureKind {
    Cursive {
        strokes: Vec<Stroke>,
    },
    FontGenerated {
        text: String,
        font_family: String,
        italic: bool,
        color: RgbaColor,
    },
    ImportedImage {
        png_bytes: Vec<u8>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignaturePreset {
    pub id: Uuid,
    pub name: String,
    pub width_mm: f32,
    pub height_mm: f32,
    pub created_at: DateTime<Utc>,
    pub payload: SignatureKind,
}

impl SignaturePreset {
    pub fn from_strokes(name: impl Into<String>, strokes: Vec<Stroke>) -> Self {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for st in &strokes {
            min_x = min_x.min(st.aabb.min_x);
            min_y = min_y.min(st.aabb.min_y);
            max_x = max_x.max(st.aabb.max_x);
            max_y = max_y.max(st.aabb.max_y);
        }
        let (dx, dy) = if min_x.is_finite() { (-min_x, -min_y) } else { (0.0, 0.0) };
        let w = if max_x.is_finite() { (max_x - min_x).max(8.0) } else { 42.0 };
        let h = if max_y.is_finite() { (max_y - min_y).max(6.0) } else { 16.0 };
        let mut norm = strokes;
        for st in &mut norm {
            st.translate(dx, dy);
        }
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            width_mm: w,
            height_mm: h,
            created_at: Utc::now(),
            payload: SignatureKind::Cursive { strokes: norm },
        }
    }

    pub fn from_font(name: impl Into<String>, text: impl Into<String>, font_family: impl Into<String>, color: RgbaColor) -> Self {
        let t = text.into();
        let w = (t.chars().count().max(3) as f32 * 5.2).clamp(24.0, 110.0);
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            width_mm: w,
            height_mm: 16.0,
            created_at: Utc::now(),
            payload: SignatureKind::FontGenerated {
                text: t,
                font_family: font_family.into(),
                italic: true,
                color,
            },
        }
    }

    pub fn from_image_png(name: impl Into<String>, png_bytes: Vec<u8>, aspect_w_over_h: f32) -> Self {
        let h = 18.0f32;
        let w = (h * aspect_w_over_h.clamp(0.4, 8.0)).clamp(16.0, 120.0);
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            width_mm: w,
            height_mm: h,
            created_at: Utc::now(),
            payload: SignatureKind::ImportedImage { png_bytes },
        }
    }

    /// Place a copy of this signature onto `page` centered around `(cx_mm, cy_mm)`.
    pub fn stamp_onto_page(
        &self,
        page: &mut super::document::Page,
        assets: &mut super::archive::AssetMap,
        cx_mm: f32,
        cy_mm: f32,
    ) {
        let ox = (cx_mm - self.width_mm * 0.5).max(1.0);
        let oy = (cy_mm - self.height_mm * 0.5).max(1.0);
        match &self.payload {
            SignatureKind::Cursive { strokes } => {
                for st in strokes {
                    let mut copy = st.clone();
                    copy.id = Uuid::new_v4();
                    copy.translate(ox, oy);
                    page.strokes.push(copy);
                }
                page.bump_ink();
            }
            SignatureKind::FontGenerated { text, font_family, italic, color } => {
                page.text_boxes.push(super::ink::TextBox {
                    id: Uuid::new_v4(),
                    x: ox,
                    y: oy,
                    width: self.width_mm,
                    height: self.height_mm,
                    text: text.clone(),
                    font_size_pt: 20.0,
                    color: *color,
                    italic: *italic,
                    font: Some(font_family.clone()),
                    ..Default::default()
                });
                page.bump_dirty();
            }
            SignatureKind::ImportedImage { png_bytes } => {
                let asset_name = format!("sig_{}.png", Uuid::new_v4());
                assets.insert(asset_name.clone(), png_bytes.clone());
                page.images.push(PageImage {
                    id: Uuid::new_v4(),
                    asset_name,
                    x: ox,
                    y: oy,
                    width: self.width_mm,
                    height: self.height_mm,
                    ..Default::default()
                });
                page.bump_dirty();
            }
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SignatureLibrary {
    #[serde(default)]
    pub items: Vec<SignaturePreset>,
}

impl SignatureLibrary {
    pub fn default_path() -> PathBuf {
        super::archive::app_data_dir().join("signatures.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::default_path())
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::write(path, json).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::{Page, PaperSize, PaperTemplate, PaperTheme};
    use crate::model::ink::{PenTool, StrokeSample};

    #[test]
    fn signature_library_round_trips_and_stamps_all_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("signatures.json");
        let s = Stroke::new(
            PenTool::FountainPen,
            RgbaColor::rgb(10, 20, 40),
            0.8,
            vec![
                StrokeSample { x: 10.0, y: 20.0, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 40.0, y: 28.0, pressure: 0.6, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 20 },
            ],
        );
        let mut lib = SignatureLibrary::default();
        lib.items.push(SignaturePreset::from_strokes("Handwritten", vec![s]));
        lib.items.push(SignaturePreset::from_font("Formal", "A. Turing", "Georgia", RgbaColor::rgb(0, 0, 0)));
        lib.items.push(SignaturePreset::from_image_png("Scan", vec![0x89, 0x50, 0x4E, 0x47], 2.5));
        lib.save_to(&path).unwrap();

        let loaded = SignatureLibrary::load_from(&path);
        assert_eq!(loaded.items.len(), lib.items.len());
        for (a, b) in loaded.items.iter().zip(&lib.items) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.name, b.name);
        }

        let mut page = Page::new(PaperSize::A4, PaperTemplate::Blank, PaperTheme::White);
        let mut assets = crate::model::archive::AssetMap::default();
        for p in &loaded.items {
            p.stamp_onto_page(&mut page, &mut assets, 80.0, 100.0);
        }
        assert_eq!(page.strokes.len(), 1);
        assert_eq!(page.text_boxes.len(), 1);
        assert_eq!(page.images.len(), 1);
    }
}
