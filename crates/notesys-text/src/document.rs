//! Core paragraph-oriented rich-text document model, selection, tables, inline objects & undo/redo.

use std::collections::VecDeque;

use crate::grapheme::{BaseDirection, detect_base_direction, next_grapheme_boundary, prev_grapheme_boundary};

/// Per-span character styling attributes.
#[derive(Debug, Clone, PartialEq)]
pub struct CharStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub font_size_pt: f32,
    pub color_rgba: [u8; 4],
    pub link: Option<String>,
}

impl Default for CharStyle {
    fn default() -> Self {
        Self {
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            code: false,
            superscript: false,
            subscript: false,
            font_size_pt: 16.0,
            color_rgba: [17, 24, 39, 255],
            link: None,
        }
    }
}

/// Styled UTF-8 byte range `[start, end)` within a paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleRun {
    pub start: usize,
    pub end: usize,
    pub style: CharStyle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ParagraphAlign {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ParagraphKind {
    #[default]
    Body,
    Heading(u8),
    BulletItem { indent: u8 },
    NumberedItem { indent: u8, number: u32 },
    CheckItem { checked: bool, indent: u8 },
    Quote,
    CodeBlock { language: String },
    PageBreak,
}

/// Inline non-text objects embedded directly inside a paragraph flow.
#[derive(Debug, Clone, PartialEq)]
pub enum InlineObject {
    Image { asset_key: String, width_pt: f32, height_pt: f32, alt: String },
    Equation { latex: String, display_mode: bool },
    Attachment { asset_key: String, label: String },
}

/// Structured grid table stored directly in the document flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextTable {
    pub rows: Vec<Vec<String>>,
}

/// Move a byte offset to the UTF-8 boundary at or before it.
pub fn clamp_char_boundary(text: &str, offset: usize) -> usize {
    let mut byte = offset.min(text.len());
    while !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

/// Replace a byte range and shift the surviving styles to their new offsets.
pub fn splice_paragraph_utf8(paragraph: &mut Paragraph, first: usize, last: usize, replacement: &str) {
    let start = clamp_char_boundary(&paragraph.text, first.min(last));
    let end = clamp_char_boundary(&paragraph.text, first.max(last));
    let inserted_end = start + replacement.len();
    for run in &mut paragraph.runs {
        let old_start = clamp_char_boundary(&paragraph.text, run.start);
        let old_end = clamp_char_boundary(&paragraph.text, run.end);
        let before = old_start < start;
        run.start = if before { old_start } else { inserted_end + old_start.saturating_sub(end) };
        run.end = if old_end <= start {
            old_end
        } else if old_end >= end {
            inserted_end + (old_end - end)
        } else {
            start
        };
    }
    paragraph.text.replace_range(start..end, replacement);
    paragraph.runs.retain(|run| run.start < run.end);
    paragraph.touch();
}

/// Single document paragraph with monotonic `rev` so layout only reflows mutated paragraphs.
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub id: u64,
    pub rev: u64,
    pub kind: ParagraphKind,
    pub align: ParagraphAlign,
    pub direction: BaseDirection,
    pub text: String,
    pub runs: Vec<StyleRun>,
    pub inline_objects: Vec<(usize, InlineObject)>,
    pub table: Option<TextTable>,
}

impl Paragraph {
    pub fn new(id: u64, kind: ParagraphKind, text: impl Into<String>) -> Self {
        let text = text.into();
        let direction = detect_base_direction(&text);
        Self {
            id,
            rev: 1,
            kind,
            align: ParagraphAlign::Start,
            direction,
            text,
            runs: Vec::new(),
            inline_objects: Vec::new(),
            table: None,
        }
    }

    pub fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
        self.direction = detect_base_direction(&self.text);
    }

    /// Apply `style` across byte range `[start, end)` clamped to valid UTF-8 boundaries.
    pub fn apply_style(&mut self, start: usize, end: usize, style: CharStyle) {
        let a = start.min(self.text.len());
        let b = end.min(self.text.len());
        if a >= b || !self.text.is_char_boundary(a) || !self.text.is_char_boundary(b) {
            return;
        }
        self.runs.retain(|r| r.end <= a || r.start >= b);
        self.runs.push(StyleRun { start: a, end: b, style });
        self.runs.sort_by_key(|r| r.start);
        self.touch();
    }
}

/// Cursor position as `(paragraph_index, utf8_byte_offset)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Cursor {
    pub paragraph: usize,
    pub byte: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: Cursor,
    pub head: Cursor,
}

impl Selection {
    pub fn caret(cursor: Cursor) -> Self {
        Self { anchor: cursor, head: cursor }
    }

    pub fn ordered(self) -> (Cursor, Cursor) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn is_collapsed(self) -> bool {
        self.anchor == self.head
    }
}

#[derive(Debug, Clone)]
enum EditCommand {
    ReplaceParagraphs {
        before: Vec<Paragraph>,
        before_sel: Selection,
        after: Vec<Paragraph>,
        after_sel: Selection,
    },
}

const MAX_HISTORY_ENTRIES: usize = 128;

/// Bounded command-based undo/redo history for `TextDocument`.
#[derive(Debug, Default, Clone)]
pub struct TextHistory {
    undo: VecDeque<EditCommand>,
    redo: VecDeque<EditCommand>,
}

/// Independent rich-text document with grapheme cursor navigation, search/replace, and undo/redo.
#[derive(Debug, Clone)]
pub struct TextDocument {
    pub paragraphs: Vec<Paragraph>,
    pub selection: Selection,
    pub history: TextHistory,
    next_id: u64,
}

impl Default for TextDocument {
    fn default() -> Self {
        Self {
            paragraphs: vec![Paragraph::new(1, ParagraphKind::Body, "")],
            selection: Selection::default(),
            history: TextHistory::default(),
            next_id: 2,
        }
    }
}

impl TextDocument {
    pub fn from_plain_text(text: &str) -> Self {
        let mut next_id = 1u64;
        let mut paragraphs: Vec<Paragraph> = text
            .split('\n')
            .map(|line| {
                let p = Paragraph::new(next_id, ParagraphKind::Body, line.trim_end_matches('\r'));
                next_id += 1;
                p
            })
            .collect();
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::new(next_id, ParagraphKind::Body, ""));
            next_id += 1;
        }
        Self {
            paragraphs,
            selection: Selection::default(),
            history: TextHistory::default(),
            next_id,
        }
    }

    pub fn to_plain_text(&self) -> String {
        self.paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn push_paragraph(&mut self, kind: ParagraphKind, text: impl Into<String>) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        self.paragraphs.push(Paragraph::new(id, kind, text));
        self.paragraphs.len() - 1
    }

    pub fn move_left(&mut self, extend_selection: bool) {
        if self.paragraphs.is_empty() {
            return;
        }
        let cur = self.selection.head;
        let next = if cur.byte > 0 {
            let p = &self.paragraphs[cur.paragraph.min(self.paragraphs.len() - 1)];
            Cursor { paragraph: cur.paragraph, byte: prev_grapheme_boundary(&p.text, cur.byte) }
        } else if cur.paragraph > 0 {
            let pi = cur.paragraph - 1;
            Cursor { paragraph: pi, byte: self.paragraphs[pi].text.len() }
        } else {
            cur
        };
        if extend_selection {
            self.selection.head = next;
        } else {
            self.selection = Selection::caret(next);
        }
    }

    pub fn move_right(&mut self, extend_selection: bool) {
        if self.paragraphs.is_empty() {
            return;
        }
        let last_p = self.paragraphs.len().saturating_sub(1);
        let cur = self.selection.head;
        let p_idx = cur.paragraph.min(last_p);
        let p_len = self.paragraphs[p_idx].text.len();
        let next = if cur.byte < p_len {
            Cursor { paragraph: p_idx, byte: next_grapheme_boundary(&self.paragraphs[p_idx].text, cur.byte) }
        } else if p_idx < last_p {
            Cursor { paragraph: p_idx + 1, byte: 0 }
        } else {
            Cursor { paragraph: p_idx, byte: p_len }
        };
        if extend_selection {
            self.selection.head = next;
        } else {
            self.selection = Selection::caret(next);
        }
    }

    pub fn selected_text(&self) -> String {
        if self.selection.is_collapsed() || self.paragraphs.is_empty() {
            return String::new();
        }
        let (start, end) = self.selection.ordered();
        let last_p = self.paragraphs.len().saturating_sub(1);
        let p_start = start.paragraph.min(last_p);
        let p_end = end.paragraph.min(last_p);
        if p_start == p_end {
            let p = &self.paragraphs[p_start];
            let a = clamp_char_boundary(&p.text, start.byte);
            let b = clamp_char_boundary(&p.text, end.byte);
            return p.text[a..b].to_owned();
        }
        let mut out = String::new();
        for idx in p_start..=p_end {
            let p = &self.paragraphs[idx];
            if idx == p_start {
                out.push_str(&p.text[clamp_char_boundary(&p.text, start.byte)..]);
            } else if idx == p_end {
                out.push('\n');
                out.push_str(&p.text[..clamp_char_boundary(&p.text, end.byte)]);
            } else {
                out.push('\n');
                out.push_str(&p.text);
            }
        }
        out
    }

    /// Insert or replace the active selection with `inserted`, recording an undo command.
    pub fn insert_text(&mut self, inserted: &str) {
        if self.paragraphs.is_empty() {
            self.paragraphs.push(Paragraph::new(1, ParagraphKind::Body, ""));
            self.next_id = self.next_id.max(2);
        }
        let before = self.paragraphs.clone();
        let before_sel = self.selection;
        let (start, end) = self.selection.ordered();
        let p_start = start.paragraph.min(self.paragraphs.len().saturating_sub(1));
        let p_end = end.paragraph.min(self.paragraphs.len().saturating_sub(1));

        let start_byte = clamp_char_boundary(&self.paragraphs[p_start].text, start.byte);
        let end_byte = clamp_char_boundary(&self.paragraphs[p_end].text, end.byte);
        if p_start == p_end && !inserted.contains(['\n', '\r']) {
            splice_paragraph_utf8(&mut self.paragraphs[p_start], start_byte, end_byte, inserted);
            self.selection = Selection::caret(Cursor { paragraph: p_start, byte: start_byte + inserted.len() });
            self.push_history(EditCommand::ReplaceParagraphs {
                before,
                before_sel,
                after: self.paragraphs.clone(),
                after_sel: self.selection,
            });
            return;
        }

        let head_prefix = &self.paragraphs[p_start].text[..start_byte];
        let tail_suffix = &self.paragraphs[p_end].text[end_byte..];
        let combined = format!("{head_prefix}{inserted}{tail_suffix}");
        let lines: Vec<&str> = combined.split('\n').collect();
        let p0 = &mut self.paragraphs[p_start];
        p0.text = lines[0].trim_end_matches('\r').to_owned();
        p0.runs.retain(|r| r.end <= start_byte);
        p0.touch();

        if p_end > p_start {
            self.paragraphs.drain((p_start + 1)..=p_end);
        }
        let mut cursor_p = p_start;
        let mut cursor_b = start_byte + inserted.len();
        if lines.len() > 1 {
            let last_inserted = inserted.rsplit_once('\n').map_or(inserted, |(_, tail)| tail);
            for (offset, line) in lines.iter().enumerate().skip(1) {
                let id = self.next_id;
                self.next_id += 1;
                self.paragraphs.insert(
                    p_start + offset,
                    Paragraph::new(id, ParagraphKind::Body, line.trim_end_matches('\r')),
                );
            }
            cursor_p = p_start + lines.len() - 1;
            cursor_b = last_inserted.len();
        }
        self.selection = Selection::caret(Cursor {
            paragraph: cursor_p,
            byte: clamp_char_boundary(&self.paragraphs[cursor_p].text, cursor_b),
        });

        self.push_history(EditCommand::ReplaceParagraphs {
            before,
            before_sel,
            after: self.paragraphs.clone(),
            after_sel: self.selection,
        });
    }

    /// Find all occurrences of `needle` across paragraphs as `(paragraph_idx, byte_start, byte_end)`.
    pub fn find_all(&self, needle: &str, match_case: bool) -> Vec<(usize, usize, usize)> {
        if needle.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let needle_cmp = if match_case { needle.to_owned() } else { needle.to_lowercase() };
        for (pi, p) in self.paragraphs.iter().enumerate() {
            if match_case {
                for (idx, _) in p.text.match_indices(needle) {
                    hits.push((pi, idx, idx + needle.len()));
                }
            } else {
                let low = p.text.to_lowercase();
                for (idx, _) in low.match_indices(&needle_cmp) {
                    hits.push((pi, idx.min(p.text.len()), (idx + needle_cmp.len()).min(p.text.len())));
                }
            }
        }
        hits
    }

    /// Replace all exact occurrences of `needle` with `replacement` in one undoable transaction.
    pub fn replace_all(&mut self, needle: &str, replacement: &str) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let before = self.paragraphs.clone();
        let before_sel = self.selection;
        let mut count = 0usize;
        for p in &mut self.paragraphs {
            let matches = p.text.matches(needle).count();
            if matches > 0 {
                let offsets: Vec<_> = p.text.match_indices(needle).map(|(offset, _)| offset).collect();
                for offset in offsets.into_iter().rev() {
                    splice_paragraph_utf8(p, offset, offset + needle.len(), replacement);
                }
                count += matches;
            }
        }
        if count > 0 {
            self.selection = Selection::default();
            self.push_history(EditCommand::ReplaceParagraphs {
                before,
                before_sel,
                after: self.paragraphs.clone(),
                after_sel: self.selection,
            });
        }
        count
    }

    pub fn undo(&mut self) -> bool {
        let Some(cmd) = self.history.undo.pop_back() else {
            return false;
        };
        match &cmd {
            EditCommand::ReplaceParagraphs { before, before_sel, .. } => {
                self.paragraphs = before.clone();
                self.selection = *before_sel;
            }
        }
        self.history.redo.push_back(cmd);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(cmd) = self.history.redo.pop_back() else {
            return false;
        };
        match &cmd {
            EditCommand::ReplaceParagraphs { after, after_sel, .. } => {
                self.paragraphs = after.clone();
                self.selection = *after_sel;
            }
        }
        self.history.undo.push_back(cmd);
        true
    }

    fn push_history(&mut self, cmd: EditCommand) {
        self.history.undo.push_back(cmd);
        while self.history.undo.len() > MAX_HISTORY_ENTRIES {
            self.history.undo.pop_front();
        }
        self.history.redo.clear();
    }
}


#[cfg(test)]
mod utf8_regression_tests {
    use super::*;

    #[test]
    fn splicing_mid_codepoint_keeps_the_suffix_style_on_a_boundary() {
        let mut p = Paragraph::new(1, ParagraphKind::Body, "aé日z");
        p.runs.push(StyleRun { start: 3, end: 7, style: CharStyle::default() });
        splice_paragraph_utf8(&mut p, 2, 3, "🙂");
        assert_eq!(p.text, "a🙂日z");
        assert_eq!((p.runs[0].start, p.runs[0].end), (5, 9));
    }
}
