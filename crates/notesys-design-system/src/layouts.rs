//! Slidshift coordinated layout presets & Typogram reusable document typography styles.

/// Coordinated document/presentation layout presets (Section 5 — Slidshift).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutPreset {
    TitlePage,
    SectionDivider,
    TwoColumn,
    FullWidth,
    ImageWithExplanation,
    ComparisonTable,
    Timeline,
    StatisticalOverview,
    DiagramFocus,
    KeyConceptSummary,
    QuestionAnswer,
    AcademicRevisionSheet,
}

impl LayoutPreset {
    pub const ALL: [Self; 12] = [
        Self::TitlePage,
        Self::SectionDivider,
        Self::TwoColumn,
        Self::FullWidth,
        Self::ImageWithExplanation,
        Self::ComparisonTable,
        Self::Timeline,
        Self::StatisticalOverview,
        Self::DiagramFocus,
        Self::KeyConceptSummary,
        Self::QuestionAnswer,
        Self::AcademicRevisionSheet,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::TitlePage => "Title Page",
            Self::SectionDivider => "Section Divider",
            Self::TwoColumn => "Two-Column Content",
            Self::FullWidth => "Full-Width Content",
            Self::ImageWithExplanation => "Image with Explanation",
            Self::ComparisonTable => "Comparison Table",
            Self::Timeline => "Timeline",
            Self::StatisticalOverview => "Statistical Overview",
            Self::DiagramFocus => "Diagram Focus",
            Self::KeyConceptSummary => "Key Concept Summary",
            Self::QuestionAnswer => "Question & Answer",
            Self::AcademicRevisionSheet => "Academic Revision Sheet",
        }
    }

    /// Compute consistent editorial regions `[x, y, w, h]` inside a `(page_w, page_h)` frame.
    pub fn regions(self, page_w: f32, page_h: f32) -> Vec<LayoutRegion> {
        let margin = (page_w.min(page_h) * 0.08).clamp(12.0, 48.0);
        let gap = (margin * 0.5).max(8.0);
        let inner_w = (page_w - 2.0 * margin).max(1.0);
        let inner_h = (page_h - 2.0 * margin).max(1.0);
        let header_h = (inner_h * 0.14).clamp(24.0, 72.0);
        let body_y = margin + header_h + gap;
        let body_h = (inner_h - header_h - gap).max(1.0);

        match self {
            Self::TitlePage => vec![
                LayoutRegion::new("title", margin, margin + inner_h * 0.30, inner_w, inner_h * 0.22),
                LayoutRegion::new("subtitle", margin, margin + inner_h * 0.54, inner_w * 0.80, inner_h * 0.14),
            ],
            Self::SectionDivider => vec![
                LayoutRegion::new("section_number", margin, margin + inner_h * 0.34, inner_w * 0.25, inner_h * 0.12),
                LayoutRegion::new("section_title", margin, margin + inner_h * 0.48, inner_w, inner_h * 0.18),
            ],
            Self::TwoColumn | Self::QuestionAnswer => {
                let col_w = (inner_w - gap) * 0.5;
                vec![
                    LayoutRegion::new("header", margin, margin, inner_w, header_h),
                    LayoutRegion::new("left", margin, body_y, col_w, body_h),
                    LayoutRegion::new("right", margin + col_w + gap, body_y, col_w, body_h),
                ]
            }
            Self::ImageWithExplanation => {
                let media_w = (inner_w - gap) * 0.58;
                let text_w = inner_w - gap - media_w;
                vec![
                    LayoutRegion::new("header", margin, margin, inner_w, header_h),
                    LayoutRegion::new("media", margin, body_y, media_w, body_h),
                    LayoutRegion::new("explanation", margin + media_w + gap, body_y, text_w, body_h),
                ]
            }
            Self::StatisticalOverview => {
                let stat_h = (body_h * 0.28).max(24.0);
                let col_w = (inner_w - 2.0 * gap) / 3.0;
                vec![
                    LayoutRegion::new("header", margin, margin, inner_w, header_h),
                    LayoutRegion::new("kpi_1", margin, body_y, col_w, stat_h),
                    LayoutRegion::new("kpi_2", margin + col_w + gap, body_y, col_w, stat_h),
                    LayoutRegion::new("kpi_3", margin + 2.0 * (col_w + gap), body_y, col_w, stat_h),
                    LayoutRegion::new("detail", margin, body_y + stat_h + gap, inner_w, (body_h - stat_h - gap).max(1.0)),
                ]
            }
            Self::AcademicRevisionSheet => {
                let cue_w = (inner_w - gap) * 0.30;
                let notes_w = inner_w - gap - cue_w;
                let summary_h = (body_h * 0.22).max(24.0);
                let main_h = (body_h - summary_h - gap).max(1.0);
                vec![
                    LayoutRegion::new("header", margin, margin, inner_w, header_h),
                    LayoutRegion::new("cues", margin, body_y, cue_w, main_h),
                    LayoutRegion::new("notes", margin + cue_w + gap, body_y, notes_w, main_h),
                    LayoutRegion::new("summary", margin, body_y + main_h + gap, inner_w, summary_h),
                ]
            }
            _ => vec![
                LayoutRegion::new("header", margin, margin, inner_w, header_h),
                LayoutRegion::new("body", margin, body_y, inner_w, body_h),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutRegion {
    pub role: &'static str,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LayoutRegion {
    pub const fn new(role: &'static str, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { role, x, y, w, h }
    }
}

/// Reusable semantic document text styles (Section 6 — Typogram).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextStyleRole {
    Title,
    Subtitle,
    Heading1,
    Heading2,
    Heading3,
    Heading4,
    Heading5,
    Heading6,
    Body,
    Caption,
    Footnote,
    Quote,
    Code,
    Math,
}

/// OpenType & variable-font typography parameters for native text shaping.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyleSpec {
    pub role: TextStyleRole,
    pub font_family: String,
    pub size_pt: f32,
    pub weight: u16,
    pub italic: bool,
    pub line_height_mult: f32,
    pub letter_spacing_em: f32,
    pub space_after_pt: f32,
    pub ligatures: bool,
    pub tabular_nums: bool,
    pub stylistic_set: Option<u8>,
}

/// Document-level style sheet whose edits propagate cleanly across every linked text element.
#[derive(Debug, Clone)]
pub struct TextStyleSheet {
    pub styles: Vec<TextStyleSpec>,
}

impl Default for TextStyleSheet {
    fn default() -> Self {
        let sans = "NoteSysSans";
        let mono = "JetBrainsMono";
        let mk = |role, fam: &str, size_pt, weight, italic, line_height_mult, space_after_pt, tabular_nums| TextStyleSpec {
            role,
            font_family: fam.into(),
            size_pt,
            weight,
            italic,
            line_height_mult,
            letter_spacing_em: 0.0,
            space_after_pt,
            ligatures: true,
            tabular_nums,
            stylistic_set: None,
        };
        Self {
            styles: vec![
                mk(TextStyleRole::Title, sans, 28.0, 600, false, 1.2, 12.0, false),
                mk(TextStyleRole::Subtitle, sans, 18.0, 400, false, 1.3, 10.0, false),
                mk(TextStyleRole::Heading1, sans, 22.0, 600, false, 1.25, 8.0, false),
                mk(TextStyleRole::Heading2, sans, 18.0, 600, false, 1.3, 6.0, false),
                mk(TextStyleRole::Heading3, sans, 15.5, 600, false, 1.35, 4.0, false),
                mk(TextStyleRole::Heading4, sans, 14.0, 600, false, 1.35, 4.0, false),
                mk(TextStyleRole::Heading5, sans, 13.0, 600, false, 1.35, 3.0, false),
                mk(TextStyleRole::Heading6, sans, 12.0, 600, false, 1.35, 3.0, false),
                mk(TextStyleRole::Body, sans, 16.0, 400, false, 1.5, 8.0, false),
                mk(TextStyleRole::Caption, sans, 12.0, 400, false, 1.35, 4.0, true),
                mk(TextStyleRole::Footnote, sans, 11.0, 400, false, 1.35, 3.0, true),
                mk(TextStyleRole::Quote, sans, 15.5, 400, true, 1.5, 8.0, false),
                mk(TextStyleRole::Code, mono, 13.5, 400, false, 1.45, 6.0, true),
                mk(TextStyleRole::Math, sans, 15.5, 400, true, 1.4, 6.0, true),
            ],
        }
    }
}

impl TextStyleSheet {
    pub fn get(&self, role: TextStyleRole) -> Option<&TextStyleSpec> {
        self.styles.iter().find(|s| s.role == role)
    }

    pub fn update_family_for_prose(&mut self, family: &str) {
        for style in &mut self.styles {
            if style.role != TextStyleRole::Code {
                style.font_family = family.to_owned();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_layout_presets_fit_within_page_bounds() {
        for preset in LayoutPreset::ALL {
            let regions = preset.regions(210.0, 297.0);
            assert!(!regions.is_empty());
            for r in regions {
                assert!(r.x >= 0.0 && r.y >= 0.0);
                assert!(r.x + r.w <= 210.01 && r.y + r.h <= 297.01);
            }
        }
        let mut sheet = TextStyleSheet::default();
        assert_eq!(sheet.get(TextStyleRole::Body).unwrap().size_pt, 16.0);
        sheet.update_family_for_prose("IBM Plex Sans");
        assert_eq!(sheet.get(TextStyleRole::Heading1).unwrap().font_family, "IBM Plex Sans");
        assert_eq!(sheet.get(TextStyleRole::Code).unwrap().font_family, "JetBrainsMono");
    }
}
