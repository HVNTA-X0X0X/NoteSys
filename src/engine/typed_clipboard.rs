//! Unified Cross-Editor Typed Clipboard Bundle (C010 / G050 / F329):
//! Carries mixed ink strokes, vector shapes, rich text blocks, equations, and embedded images
//! between Canvas, Text Documents, and Knowledge Boards with safe plain-text fallback.

use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::document::PageBlock;
use crate::model::ink::{PageImage, StickyNote, Stroke, TextBox, VectorShape};

pub const CLIPBOARD_MAGIC: &str = "NOTESYS_CLIP_V1:";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TypedClipboardBundle {
    pub version: u32,
    #[serde(default)]
    pub strokes: Vec<Stroke>,
    #[serde(default)]
    pub shapes: Vec<VectorShape>,
    #[serde(default)]
    pub text_boxes: Vec<TextBox>,
    #[serde(default)]
    pub sticky_notes: Vec<StickyNote>,
    #[serde(default)]
    pub images: Vec<PageImage>,
    #[serde(default)]
    pub blocks: Vec<PageBlock>,
    #[serde(default)]
    pub equations: Vec<String>,
    #[serde(default)]
    pub plain_text: String,
    #[serde(default)]
    pub image_blobs: HashMap<String, Vec<u8>>,
}

impl TypedClipboardBundle {
    pub fn new() -> Self {
        Self { version: 1, ..Default::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty()
            && self.shapes.is_empty()
            && self.text_boxes.is_empty()
            && self.sticky_notes.is_empty()
            && self.images.is_empty()
            && self.blocks.is_empty()
            && self.equations.is_empty()
            && self.plain_text.is_empty()
    }

    /// Re-allocate fresh UUIDs on every copied item so pasting never collides with originals.
    pub fn with_fresh_ids(&self) -> Self {
        let mut copy = self.clone();
        for s in &mut copy.strokes { s.id = Uuid::new_v4(); }
        for sh in &mut copy.shapes { sh.id = Uuid::new_v4(); }
        for tb in &mut copy.text_boxes { tb.id = Uuid::new_v4(); }
        for sn in &mut copy.sticky_notes { sn.id = Uuid::new_v4(); }
        for im in &mut copy.images { im.id = Uuid::new_v4(); }
        for b in &mut copy.blocks { b.id = Uuid::new_v4(); }
        copy
    }

    /// Derive readable plain-text fallback for pasting into external apps or plain text fields.
    pub fn to_plain_text_fallback(&self) -> String {
        if !self.plain_text.is_empty() {
            return self.plain_text.clone();
        }
        let mut parts: Vec<String> = Vec::new();
        for tb in &self.text_boxes {
            if !tb.text.trim().is_empty() { parts.push(tb.text.trim().to_string()); }
        }
        for sn in &self.sticky_notes {
            if !sn.text.trim().is_empty() { parts.push(sn.text.trim().to_string()); }
        }
        for b in &self.blocks {
            if !b.text.trim().is_empty() { parts.push(b.text.trim().to_string()); }
        }
        for eq in &self.equations {
            if !eq.trim().is_empty() { parts.push(format!("$${}$$", eq.trim())); }
        }
        parts.join("\n\n")
    }

    pub fn encode(&self) -> Result<String, String> {
        let json = serde_json::to_string(self).map_err(|e| e.to_string())?;
        Ok(format!("{CLIPBOARD_MAGIC}{json}"))
    }

    pub fn decode(raw: &str) -> Option<Self> {
        let json = raw.strip_prefix(CLIPBOARD_MAGIC)?;
        if json.len() > 64 * 1024 * 1024 {
            return None;
        }
        serde_json::from_str::<Self>(json).ok().filter(|b| b.version == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_preserves_mixed_bundle_and_generates_fresh_ids() {
        let mut bundle = TypedClipboardBundle::new();
        let tb = TextBox { text: "Maxwell's equations".into(), ..Default::default() };
        let orig_id = tb.id;
        bundle.text_boxes.push(tb);
        bundle.equations.push(r"\nabla \cdot E = \rho / \varepsilon_0".into());
        let encoded = bundle.encode().unwrap();
        let decoded = TypedClipboardBundle::decode(&encoded).unwrap().with_fresh_ids();
        assert_ne!(decoded.text_boxes[0].id, orig_id);
        assert!(decoded.to_plain_text_fallback().contains("Maxwell's equations"));
    }
}
