//! User-customizable Keyboard Shortcuts & Conflict Detector (C004 / F057 / F129).

use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum KeyAction {
    CommandPalette,
    QuickCapture,
    Save,
    Undo,
    Redo,
    PageLocalUndo,
    Find,
    GoToPage,
    PenTool,
    EraserTool,
    HighlighterTool,
    LassoTool,
    TextBoxTool,
    ShapesTool,
    ToggleExamMode,
    RotateCanvasLeft,
    RotateCanvasRight,
    ResetCanvasRotation,
}

impl KeyAction {
    pub const ALL: &'static [KeyAction] = &[
        Self::CommandPalette,
        Self::QuickCapture,
        Self::Save,
        Self::Undo,
        Self::Redo,
        Self::PageLocalUndo,
        Self::Find,
        Self::GoToPage,
        Self::PenTool,
        Self::EraserTool,
        Self::HighlighterTool,
        Self::LassoTool,
        Self::TextBoxTool,
        Self::ShapesTool,
        Self::ToggleExamMode,
        Self::RotateCanvasLeft,
        Self::RotateCanvasRight,
        Self::ResetCanvasRotation,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CommandPalette => "Open Command Palette",
            Self::QuickCapture => "Quick Capture Sheet",
            Self::Save => "Save Document",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::PageLocalUndo => "Undo on Active Page Only",
            Self::Find => "Find in Document",
            Self::GoToPage => "Go to Page",
            Self::PenTool => "Select Pen Tool",
            Self::EraserTool => "Select Eraser Tool",
            Self::HighlighterTool => "Select Highlighter Tool",
            Self::LassoTool => "Select Lasso Tool",
            Self::TextBoxTool => "Select Text Box Tool",
            Self::ShapesTool => "Select Shapes Tool",
            Self::ToggleExamMode => "Toggle Exam Mode",
            Self::RotateCanvasLeft => "Rotate Canvas View -15°",
            Self::RotateCanvasRight => "Rotate Canvas View +15°",
            Self::ResetCanvasRotation => "Reset Canvas View Rotation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: String,
}

impl KeyCombo {
    pub fn new(ctrl: bool, shift: bool, alt: bool, key: &str) -> Self {
        Self { ctrl, shift, alt, key: key.to_ascii_uppercase() }
    }

    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl { parts.push("Ctrl"); }
        if self.shift { parts.push("Shift"); }
        if self.alt { parts.push("Alt"); }
        parts.push(&self.key);
        parts.join("+")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeybindingMap {
    pub bindings: BTreeMap<KeyAction, KeyCombo>,
}

impl Default for KeybindingMap {
    fn default() -> Self {
        let mut bindings = BTreeMap::new();
        bindings.insert(KeyAction::CommandPalette, KeyCombo::new(true, false, false, "K"));
        bindings.insert(KeyAction::QuickCapture, KeyCombo::new(true, true, false, "N"));
        bindings.insert(KeyAction::Save, KeyCombo::new(true, false, false, "S"));
        bindings.insert(KeyAction::Undo, KeyCombo::new(true, false, false, "Z"));
        bindings.insert(KeyAction::Redo, KeyCombo::new(true, false, false, "Y"));
        bindings.insert(KeyAction::PageLocalUndo, KeyCombo::new(true, false, true, "Z"));
        bindings.insert(KeyAction::Find, KeyCombo::new(true, false, false, "F"));
        bindings.insert(KeyAction::GoToPage, KeyCombo::new(true, false, false, "G"));
        bindings.insert(KeyAction::PenTool, KeyCombo::new(false, false, false, "P"));
        bindings.insert(KeyAction::EraserTool, KeyCombo::new(false, false, false, "E"));
        bindings.insert(KeyAction::HighlighterTool, KeyCombo::new(false, false, false, "H"));
        bindings.insert(KeyAction::LassoTool, KeyCombo::new(false, false, false, "L"));
        bindings.insert(KeyAction::TextBoxTool, KeyCombo::new(false, false, false, "T"));
        bindings.insert(KeyAction::ShapesTool, KeyCombo::new(false, false, false, "S"));
        bindings.insert(KeyAction::ToggleExamMode, KeyCombo::new(true, true, false, "E"));
        bindings.insert(KeyAction::RotateCanvasLeft, KeyCombo::new(false, false, true, "Q"));
        bindings.insert(KeyAction::RotateCanvasRight, KeyCombo::new(false, false, true, "E"));
        bindings.insert(KeyAction::ResetCanvasRotation, KeyCombo::new(false, false, true, "0"));
        Self { bindings }
    }
}

impl KeybindingMap {
    pub fn conflicts(&self) -> Vec<(KeyAction, KeyAction, String)> {
        let mut out = Vec::new();
        let items: Vec<_> = self.bindings.iter().collect();
        for i in 0..items.len() {
            for j in (i + 1)..items.len() {
                if items[i].1 == items[j].1 {
                    out.push((*items[i].0, *items[j].0, items[i].1.display()));
                }
            }
        }
        out
    }

    pub fn load_default_file() -> Self {
        let p = super::archive::app_data_dir().join("keybindings.json");
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save_default_file(&self) -> Result<(), String> {
        let p = super::archive::app_data_dir().join("keybindings.json");
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        super::archive::write_file_atomically(&p, json.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_keybindings_have_zero_conflicts_and_detect_duplicates() {
        let mut km = KeybindingMap::default();
        assert!(km.conflicts().is_empty());
        km.bindings.insert(KeyAction::Redo, KeyCombo::new(true, false, false, "Z"));
        assert_eq!(km.conflicts().len(), 1);
    }
}
