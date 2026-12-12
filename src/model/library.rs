use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::document::{CoverStyle, DocumentKind, PaperSize, PaperTemplate, PaperTheme};
use super::ink::{Stroke, TextAlign, TextBox, VectorShape};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub id: Uuid,
    pub name: String,
    #[serde(default = "default_workspace")]
    pub workspace: String,
    pub parent_id: Option<Uuid>,
    pub color: [u8; 3],
    pub favorite: bool,
    pub trashed: bool,
    pub created_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
    /// Free position on the library canvas (world units); None = auto-placed.
    #[serde(default)]
    pub pos: Option<(f32, f32)>,
}

fn default_workspace() -> String {
    "Personal".into()
}

impl Folder {
    pub fn new(name: impl Into<String>, parent_id: Option<Uuid>) -> Self {
        let now = Utc::now();
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            workspace: default_workspace(),
            parent_id,
            color: [245, 163, 58], // the Goodnotes orange folder
            favorite: false,
            trashed: false,
            created_at: now,
            modified_at: now,
            pos: None,
        }
    }
}

/// Lightweight summary stored in library_index.json for instant library startup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotebookMeta {
    pub id: Uuid,
    pub title: String,
    #[serde(default)]
    pub kind: DocumentKind,
    #[serde(default = "default_workspace")]
    pub workspace: String,
    pub folder_id: Option<Uuid>,
    pub cover: CoverStyle,
    pub default_size: PaperSize,
    pub default_template: PaperTemplate,
    pub default_theme: PaperTheme,
    pub page_count: usize,
    pub bookmarked_pages: Vec<usize>,
    pub favorite: bool,
    pub trashed: bool,
    pub is_pdf_document: bool,
    pub created_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
    pub file_size_bytes: u64,
    pub tags: Vec<String>,
    /// Cached searchable text snippet for instant global search.
    #[serde(default)]
    pub search_corpus: String,
    /// Free position on the library canvas (world units); None = auto-placed.
    #[serde(default)]
    pub pos: Option<(f32, f32)>,
    /// Protected by a password. A locked notebook's thumbnail and searchable text are never
    /// stored in the (plaintext) library index.
    #[serde(default)]
    pub locked: bool,
}

/// Reusable Element (sticker/stamp) saved from lassoed strokes, shapes, or text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ElementItem {
    #[serde(default)]
    pub tape: Vec<crate::model::ink::TapeStrip>,
    #[serde(default)]
    pub images: Vec<crate::model::ink::PageImage>,
    #[serde(default)]
    pub image_assets: std::collections::HashMap<String, Vec<u8>>,
    #[serde(default)]
    pub sticky_notes: Vec<crate::model::ink::StickyNote>,
    pub id: Uuid,
    pub name: String,
    pub collection: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub is_stamp: bool,
    pub strokes: Vec<Stroke>,
    pub shapes: Vec<VectorShape>,
    pub text_boxes: Vec<TextBox>,
    pub width_mm: f32,
    pub height_mm: f32,
}

/// Spaced-Repetition Flashcard (backward-compatible SM-2 + FSRS v4 scheduling and source anchors).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Flashcard {
    pub id: Uuid,
    pub question_text: String,
    pub answer_text: String,
    pub question_strokes: Vec<Stroke>,
    pub answer_strokes: Vec<Stroke>,
    pub ease_factor: f32,
    pub interval_days: f32,
    pub repetitions: u32,
    pub next_review: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_notebook_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_page: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_block_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_excerpt_hash: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wrong_options: Vec<String>,
    /// FSRS memory stability in days (0.0 for new cards).
    #[serde(default)]
    pub stability: f32,
    /// FSRS item difficulty in 1.0..=10.0 (0.0 for uninitialized cards).
    #[serde(default)]
    pub difficulty: f32,
    #[serde(default)]
    pub lapses: u32,
    #[serde(default)]
    pub suspended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_reviewed_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occlusion_masks: Vec<OcclusionMask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloze_index: Option<u8>,
}

/// Normalized rectangle hiding part of a diagram/image on a flashcard (RemNote Image Occlusion).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcclusionMask {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    #[serde(default)]
    pub label: String,
}

impl Flashcard {
    pub fn new(question_text: impl Into<String>, answer_text: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            question_text: question_text.into(),
            answer_text: answer_text.into(),
            question_strokes: Vec::new(),
            answer_strokes: Vec::new(),
            ease_factor: 2.5,
            interval_days: 0.0,
            repetitions: 0,
            next_review: Utc::now(),
            source_notebook_id: None,
            source_page: None,
            source_block_id: None,
            source_excerpt_hash: None,
            wrong_options: Vec::new(),
            stability: 0.0,
            difficulty: 0.0,
            lapses: 0,
            suspended: false,
            last_reviewed_at: None,
            occlusion_masks: Vec::new(),
            cloze_index: None,
        }
    }

    /// Create a bidirectional card pair (Forward Q→A and Reverse A→Q) with independent FSRS schedules (C012/F271).
    pub fn bidirectional_pair(
        front: impl Into<String>,
        back: impl Into<String>,
        source_notebook_id: Option<Uuid>,
        source_page: Option<usize>,
    ) -> [Self; 2] {
        let f = front.into();
        let b = back.into();
        let hash = Some(crate::engine::provenance::content_hash64(&format!("{f}
{b}")));
        let mut forward = Self::new(f.clone(), b.clone());
        forward.source_notebook_id = source_notebook_id;
        forward.source_page = source_page;
        forward.source_excerpt_hash = hash;
        let mut reverse = Self::new(b, f);
        reverse.source_notebook_id = source_notebook_id;
        reverse.source_page = source_page;
        reverse.source_excerpt_hash = hash;
        [forward, reverse]
    }

    /// Grade recall quality: 0 = Again, 1 = Hard, 2 = Good, 3 = Easy.
    pub fn grade(&mut self, quality: u8) {
        let now = Utc::now();
        match quality {
            0 => {
                self.repetitions = 0;
                self.interval_days = 0.0;
                self.ease_factor = (self.ease_factor - 0.2).max(1.3);
                self.next_review = now + Duration::minutes(10);
            }
            1 => {
                self.interval_days = (self.interval_days * 1.2).max(0.5);
                self.ease_factor = (self.ease_factor - 0.15).max(1.3);
                self.next_review = now + Duration::hours((self.interval_days * 24.0) as i64);
            }
            2 => {
                self.repetitions += 1;
                self.interval_days = match self.repetitions {
                    1 => 1.0,
                    2 => 6.0,
                    _ => self.interval_days * self.ease_factor,
                };
                self.next_review = now + Duration::hours((self.interval_days * 24.0) as i64);
            }
            _ => {
                self.repetitions += 1;
                self.ease_factor = (self.ease_factor + 0.15).min(3.5);
                self.interval_days = match self.repetitions {
                    1 => 4.0,
                    2 => 10.0,
                    _ => self.interval_days * self.ease_factor * 1.3,
                };
                self.next_review = now + Duration::hours((self.interval_days * 24.0) as i64);
            }
        }
    }

    pub fn is_due(&self) -> bool {
        !self.suspended && self.next_review <= Utc::now()
    }

    /// True when the linked source block/excerpt has changed since this card was anchored.
    pub fn is_source_modified(&self, current_source_hash: u64) -> bool {
        self.source_excerpt_hash.is_some_and(|saved| saved != current_source_hash)
    }

    /// FSRS power-law retrievability `R(t, S) = (1 + t / (9 * S))^-1` in `0.0..=1.0`.
    pub fn retrievability(&self, elapsed_days: f32) -> f32 {
        if self.stability <= 0.0 {
            return 0.0;
        }
        let t = elapsed_days.max(0.0);
        (1.0 + t / (9.0 * self.stability)).powi(-1)
    }

    /// FSRS v4 active-recall scheduler (0 = Again, 1 = Hard, 2 = Good, 3 = Easy).
    /// Keeps review history independent of note content and avoids streak pressure.
    pub fn grade_fsrs(&mut self, quality: u8, elapsed_days: f32, desired_retention: f32) {
        let now = Utc::now();
        let rating = quality.min(3);
        let retention = desired_retention.clamp(0.70, 0.97);
        // Standard FSRS initial stability (days) by first rating.
        const INIT_S: [f32; 4] = [0.4, 0.9, 2.4, 5.8];

        if self.stability <= 0.0 {
            self.stability = INIT_S[rating as usize];
            self.difficulty = (6.8 - 1.15 * f32::from(rating)).clamp(1.0, 10.0);
            if rating == 0 {
                self.lapses += 1;
                self.repetitions = 0;
            } else {
                self.repetitions = 1;
            }
        } else {
            let r = self.retrievability(elapsed_days);
            // Mean-reverting difficulty update.
            let delta_d = match rating {
                0 => 1.4,
                1 => 0.55,
                2 => -0.10,
                _ => -0.85,
            };
            self.difficulty = (self.difficulty + delta_d).clamp(1.0, 10.0);
            if rating == 0 {
                self.lapses += 1;
                self.repetitions = 0;
                self.stability = (self.stability * 0.32).clamp(0.25, 36500.0);
            } else {
                self.repetitions += 1;
                let hard_penalty = if rating == 1 { 0.72 } else { 1.0 };
                let easy_bonus = if rating == 3 { 1.32 } else { 1.0 };
                let factor = (11.0 - self.difficulty)
                    * self.stability.powf(-0.18)
                    * ((1.0 - r).mul_add(0.95, 0.15))
                    * hard_penalty
                    * easy_bonus;
                self.stability = (self.stability * (1.0 + factor.max(0.15))).clamp(0.5, 36500.0);
            }
        }

        // Solve `R(interval, S) = retention` -> `interval = 9 * S * (1 / retention - 1)`.
        self.interval_days = if rating == 0 {
            0.0
        } else {
            (9.0 * self.stability * (1.0 / retention - 1.0)).clamp(0.5, 36500.0)
        };
        self.last_reviewed_at = Some(now);
        self.next_review = if rating == 0 {
            now + Duration::minutes(10)
        } else {
            now + Duration::hours((self.interval_days * 24.0).round() as i64)
        };
    }
}

#[cfg(test)]
mod fsrs_tests {
    use super::*;

    #[test]
    fn fsrs_scheduler_grows_stability_handles_lapses_and_detects_source_edits() {
        let mut card = Flashcard::new("What is the 1st law of thermodynamics?", "ΔU = Q - W");
        card.source_excerpt_hash = Some(42);
        assert!(!card.is_source_modified(42));
        assert!(card.is_source_modified(99));

        card.grade_fsrs(2, 0.0, 0.9); // Good
        let s1 = card.stability;
        assert!(s1 > 1.0 && card.interval_days >= 1.0);

        card.grade_fsrs(2, card.interval_days, 0.9); // Good on time
        assert!(card.stability > s1);

        let before_lapse = card.stability;
        card.grade_fsrs(0, card.interval_days, 0.9); // Lapse
        assert!(card.stability < before_lapse);
        assert_eq!(card.lapses, 1);

        card.suspended = true;
        assert!(!card.is_due());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlashcardDeck {
    pub id: Uuid,
    pub title: String,
    pub cards: Vec<Flashcard>,
    pub created_at: DateTime<Utc>,
}

impl FlashcardDeck {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            cards: Vec::new(),
            created_at: Utc::now(),
        }
    }
}

/// Exam preparation & active-recall statistics.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ExamStats {
    pub total_reviewed: u64,
    pub total_correct: u64,
    pub streak_days: u32,
}

/// Top-level persisted library catalog.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryIndex {
    #[serde(default)]
    pub shared_copies: Vec<Uuid>,
    #[serde(default = "default_workspaces")]
    pub workspaces: Vec<String>,
    #[serde(default = "default_workspace")]
    pub active_workspace: String,
    pub folders: Vec<Folder>,
    pub notebooks: Vec<NotebookMeta>,
    #[serde(default)]
    pub elements: Vec<ElementItem>,
    #[serde(default)]
    pub flashcard_decks: Vec<FlashcardDeck>,
    #[serde(default)]
    pub exam_stats: ExamStats,
    /// When each notebook / folder in the Recycling Bin was put there (they are deleted for good
    /// 30 days later). Kept here, not on the items, so older libraries and the file format are untouched.
    #[serde(default)]
    pub trashed_at: std::collections::HashMap<Uuid, DateTime<Utc>>,
    /// Saved Subject Study Workspaces (C024/F330): remember notebooks, split reference pane, and study deck per subject.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subject_workspaces: Vec<SubjectWorkspaceProfile>,
}

/// Persisted subject-oriented study layout referencing existing notebooks and study decks (C024).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SubjectWorkspaceProfile {
    pub id: Uuid,
    pub name: String,
    pub notebook_ids: Vec<Uuid>,
    #[serde(default)]
    pub split_view: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_notebook_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub study_deck_id: Option<Uuid>,
    pub saved_at: DateTime<Utc>,
}

fn default_workspaces() -> Vec<String> {
    vec!["Personal".into(), "School".into(), "Work".into()]
}

impl LibraryIndex {
    pub fn seed_defaults() -> Self {
        let mut idx = Self {
            workspaces: default_workspaces(),
            active_workspace: default_workspace(),
            ..Default::default()
        };
        // Default reusable Elements (stickers)
        idx.elements = default_elements();

        // Starter Flashcard deck
        let mut deck = FlashcardDeck::new("Quick Study Deck");
        deck.cards.push(Flashcard::new(
            "What is the time complexity of Quadtree spatial hit-testing?",
            "O(log n) average time for bounding-box culling and eraser intersection tests.",
        ));
        deck.cards.push(Flashcard::new(
            "How does the Highlighter layer render relative to pen ink?",
            "In a dedicated translucent underlay pass beneath opaque pen strokes so text contrast stays crisp.",
        ));
        idx.flashcard_decks.push(deck);
        idx
    }
}

fn default_elements() -> Vec<ElementItem> {
    use super::ink::{RgbaColor, ShapeKind};
    vec![
        ElementItem {
            id: Uuid::new_v4(),
            name: "Callout Box".into(),
            collection: "Shapes & Callouts".into(),
            tags: vec!["callout".into(), "note".into()],
            shapes: vec![VectorShape::simple(ShapeKind::Rectangle, vec![(0.0, 0.0), (50.0, 22.0)], RgbaColor::rgb(35, 110, 210), Some(RgbaColor::new(35, 110, 210, 32)), 0.7)],
            text_boxes: vec![TextBox {
                id: Uuid::new_v4(),
                x: 3.0,
                y: 4.0,
                width: 44.0,
                height: 14.0,
                text: "Key Note".into(),
                font_size_pt: 12.0,
                color: RgbaColor::rgb(25, 65, 130),
                bold: true,
                ..Default::default()
            }],
            width_mm: 50.0,
            height_mm: 22.0,
            ..Default::default()
        },
        ElementItem {
            id: Uuid::new_v4(),
            name: "Right Arrow".into(),
            collection: "Shapes & Callouts".into(),
            tags: vec!["arrow".into(), "diagram".into()],
            shapes: vec![VectorShape::simple(ShapeKind::Arrow, vec![(0.0, 6.0), (32.0, 6.0)], RgbaColor::rgb(220, 60, 60), None, 0.85)],
            width_mm: 32.0,
            height_mm: 12.0,
            ..Default::default()
        },
        ElementItem {
            id: Uuid::new_v4(),
            name: "Important Badge".into(),
            collection: "Study Stamps".into(),
            tags: vec!["stamp".into(), "review".into()],
            is_stamp: true,
            shapes: vec![VectorShape::simple(ShapeKind::Rectangle, vec![(0.0, 0.0), (34.0, 12.0)], RgbaColor::rgb(215, 75, 45), Some(RgbaColor::new(255, 220, 195, 180)), 0.6)],
            text_boxes: vec![TextBox {
                id: Uuid::new_v4(),
                x: 3.0,
                y: 2.0,
                width: 28.0,
                height: 8.0,
                text: "IMPORTANT".into(),
                font_size_pt: 10.0,
                color: RgbaColor::rgb(185, 40, 25),
                bold: true,
                align: TextAlign::Center,
                ..Default::default()
            }],
            width_mm: 34.0,
            height_mm: 12.0,
            ..Default::default()
        },
        ElementItem {
            id: Uuid::new_v4(),
            name: "Equation Frame".into(),
            collection: "Equations & Math".into(),
            tags: vec!["math".into(), "frame".into()],
            shapes: vec![VectorShape::simple(ShapeKind::Rectangle, vec![(0.0, 0.0), (54.0, 18.0)], RgbaColor::rgb(70, 140, 90), Some(RgbaColor::new(225, 248, 232, 160)), 0.65)],
            text_boxes: vec![TextBox {
                id: Uuid::new_v4(),
                x: 4.0,
                y: 3.0,
                width: 46.0,
                height: 12.0,
                text: "E = mc^2".into(),
                font_size_pt: 13.0,
                color: RgbaColor::rgb(20, 80, 40),
                bold: true,
                italic: true,
                align: TextAlign::Center,
                ..Default::default()
            }],
            width_mm: 54.0,
            height_mm: 18.0,
            ..Default::default()
        },
    ]
}


/// Parse RemNote/Anki-style cloze deletions (`{{c1::answer}}` or `{{c1::answer::hint}}`)
/// from a note sentence into individual active-recall `Flashcard`s.
pub fn parse_cloze_cards(source: &str, source_nb: Option<Uuid>, source_page: Option<usize>) -> Vec<Flashcard> {
    let mut clozes: Vec<(u8, String, Option<String>)> = Vec::new();
    let mut rest = source;
    while let Some(start) = rest.find("{{c") {
        let after = &rest[start + 3..];
        let Some(end) = after.find("}}") else { break };
        let inner = &after[..end];
        if let Some((num_s, body)) = inner.split_once("::")
            && let Ok(idx) = num_s.trim().parse::<u8>()
        {
            let (ans, hint) = match body.split_once("::") {
                Some((a, h)) => (a.trim().to_owned(), Some(h.trim().to_owned())),
                None => (body.trim().to_owned(), None),
            };
            if !ans.is_empty() {
                clozes.push((idx, ans, hint));
            }
        }
        rest = &after[end + 2..];
    }
    let mut seen_indices = Vec::new();
    for (idx, _, _) in &clozes {
        if !seen_indices.contains(idx) {
            seen_indices.push(*idx);
        }
    }
    let mut cards = Vec::with_capacity(seen_indices.len());
    for target_idx in seen_indices {
        let mut q = String::new();
        let mut answers = Vec::new();
        let mut scan = source;
        while let Some(start) = scan.find("{{c") {
            q.push_str(&scan[..start]);
            let after = &scan[start + 3..];
            let Some(end) = after.find("}}") else {
                q.push_str(&scan[start..]);
                scan = "";
                break;
            };
            let inner = &after[..end];
            if let Some((num_s, body)) = inner.split_once("::")
                && let Ok(idx) = num_s.trim().parse::<u8>()
            {
                let (ans, hint) = match body.split_once("::") {
                    Some((a, h)) => (a.trim(), Some(h.trim())),
                    None => (body.trim(), None),
                };
                if idx == target_idx {
                    answers.push(ans.to_owned());
                    match hint {
                        Some(h) if !h.is_empty() => q.push_str(&format!("[{h}]")),
                        _ => q.push_str("[…]"),
                    }
                } else {
                    q.push_str(ans);
                }
            }
            scan = &after[end + 2..];
        }
        q.push_str(scan);
        let mut card = Flashcard::new(q, answers.join(" · "));
        card.cloze_index = Some(target_idx);
        card.source_notebook_id = source_nb;
        card.source_page = source_page;
        cards.push(card);
    }
    cards
}

#[cfg(test)]
mod cloze_tests {
    use super::*;

    #[test]
    fn parses_cloze_deletions_with_hints_into_active_recall_cards() {
        let cards = parse_cloze_cards(
            "In photosynthesis, {{c1::chloroplasts::organelle}} convert light into {{c2::ATP}}.",
            None,
            Some(3),
        );
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].question_text, "In photosynthesis, [organelle] convert light into ATP.");
        assert_eq!(cards[0].answer_text, "chloroplasts");
        assert_eq!(cards[1].question_text, "In photosynthesis, chloroplasts convert light into […].");
        assert_eq!(cards[1].answer_text, "ATP");
    }
}
