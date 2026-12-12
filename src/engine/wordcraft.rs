//! Unified Pure-Rust WordCraft / MS Word 2026 Block-Flow Rich Document Engine for NoteSys v0.5.2.
//!
//! Zero new external crate dependencies, single-pass low-allocation algorithms, full `.notesysnote`
//! persistence via [`WordDocumentData`], unified rich `Vec<DocBlock>` flow, automatic overflow
//! pagination with keep-with-next & page-bottom footnotes, OMML math export, native Vector PDF 1.4
//! with embedded raster images & vector charts, and OpenDocument Text (`.odt`) export.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{Cursor, Write as _};

use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::engine::pagesetup::PageSetup;
use crate::engine::richtext::{
    AttrRuns, BOLD, CharStyle, FlowMeta, ITALIC, STRIKE, UNDERLINE, char_len,
    decode_runs, encode_runs, u32_rgb,
};
use crate::model::archive::NotebookAssets;

// ============================================================================
// 1. AutoFormat-as-you-type (Smart Quotes, Dashes, Ellipses, Symbols)
// ============================================================================

#[inline]
pub fn smart_quote(prev: Option<char>, c: char) -> Option<&'static str> {
    let opening = prev.is_none_or(|p| {
        p.is_whitespace()
            || "([{<\u{2014}\u{2013}\u{00AB}\u{2039}\u{201E}\u{201A}".contains(p)
            || (c == '"' && p == '\u{2018}')
            || (c == '\'' && p == '\u{201C}')
    });
    match c {
        '"' => Some(if opening { "\u{201C}" } else { "\u{201D}" }),
        '\'' => Some(if opening { "\u{2018}" } else { "\u{2019}" }),
        _ => None,
    }
}

pub fn apply_autoformat_pass(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut changed = false;
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut in_code = false;

    while i < n {
        if bytes[i] == b'`' {
            in_code = !in_code;
            out.push('`');
            i += 1;
            continue;
        }
        if !in_code {
            let rest = &text[i..];
            if rest.starts_with("---") {
                out.push('\u{2014}');
                i += 3;
                changed = true;
                continue;
            }
            if rest.starts_with("--") {
                out.push('\u{2013}');
                i += 2;
                changed = true;
                continue;
            }
            if rest.starts_with("...") {
                out.push('\u{2026}');
                i += 3;
                changed = true;
                continue;
            }
            if rest.starts_with("(c)") || rest.starts_with("(C)") {
                out.push('\u{00A9}');
                i += 3;
                changed = true;
                continue;
            }
            if rest.starts_with("(r)") || rest.starts_with("(R)") {
                out.push('\u{00AE}');
                i += 3;
                changed = true;
                continue;
            }
            if rest.starts_with("(tm)") || rest.starts_with("(TM)") {
                out.push('\u{2122}');
                i += 4;
                changed = true;
                continue;
            }
            if rest.starts_with("->") {
                out.push('\u{2192}');
                i += 2;
                changed = true;
                continue;
            }
            if rest.starts_with("<-") {
                out.push('\u{2190}');
                i += 2;
                changed = true;
                continue;
            }
            let Some(ch) = rest.chars().next() else { break; };
            if ch == '"' || ch == '\'' {
                let prev = out.chars().next_back();
                if let Some(q) = smart_quote(prev, ch) {
                    out.push_str(q);
                    i += ch.len_utf8();
                    changed = true;
                    continue;
                }
            }
        }
        let Some(ch) = text[i..].chars().next() else { break };
        out.push(ch);
        i += ch.len_utf8();
    }

    changed.then_some(out)
}

// ============================================================================
// 2. Per-Paragraph Properties + Custom Tab Stops with Leaders
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabLeader {
    #[default]
    None,
    Dots,
    Dashes,
    Underscore,
}

impl TabLeader {
    pub const ALL: [Self; 4] = [Self::None, Self::Dots, Self::Dashes, Self::Underscore];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::None => "None", Self::Dots => "Dots (…)", Self::Dashes => "Dashes (—)", Self::Underscore => "Line (_)" }
    }
    #[inline]
    pub const fn glyph(self) -> &'static str {
        match self { Self::None => "    ", Self::Dots => " ………… ", Self::Dashes => " ──── ", Self::Underscore => " ____ " }
    }
    #[inline]
    pub const fn ooxml_val(self) -> &'static str {
        match self { Self::None => "none", Self::Dots => "dot", Self::Dashes => "hyphen", Self::Underscore => "underscore" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabStop {
    pub pos_mm: f32,
    /// 0 Left, 1 Center, 2 Right, 3 Decimal.
    pub align: u8,
    pub leader: TabLeader,
}

impl Default for TabStop {
    fn default() -> Self {
        Self { pos_mm: 140.0, align: 2, leader: TabLeader::Dots }
    }
}

impl TabStop {
    #[inline]
    pub const fn align_label(align: u8) -> &'static str {
        match align { 1 => "Center", 2 => "Right", 3 => "Decimal", _ => "Left" }
    }
    #[inline]
    pub const fn ooxml_align(align: u8) -> &'static str {
        match align { 1 => "center", 2 => "right", 3 => "decimal", _ => "left" }
    }
}

/// Computes exact leader/space fill string so `after_seg` aligns pixel-accurately to `target_x_px`
/// according to `align` (`0=Left, 1=Center, 2=Right, 3=Decimal`).
pub fn compute_tab_fill_px(
    before_w_px: f32,
    after_w_px: f32,
    decimal_prefix_w_px: Option<f32>,
    target_x_px: f32,
    align: u8,
    leader: TabLeader,
    glyph_w_px: f32,
) -> String {
    let desired_start = match align {
        1 => target_x_px - after_w_px * 0.5,
        2 => target_x_px - after_w_px,
        3 => target_x_px - decimal_prefix_w_px.unwrap_or(after_w_px),
        _ => target_x_px,
    };
    let gap_px = (desired_start - before_w_px).max(glyph_w_px.max(4.0));
    let ch = match leader {
        TabLeader::None => ' ',
        TabLeader::Dots => '.',
        TabLeader::Dashes => '-',
        TabLeader::Underscore => '_',
    };
    let count = ((gap_px / glyph_w_px.max(2.5)).round() as usize).clamp(1, 140);
    if leader == TabLeader::None {
        " ".repeat(count)
    } else if count <= 2 {
        " ".repeat(count)
    } else {
        let mut s = String::with_capacity(count + 2);
        s.push(' ');
        for _ in 0..(count - 2) { s.push(ch); }
        s.push(' ');
        s
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParaProps {
    /// None = inherit document alignment; Some(0..=3) = Left, Center, Right, Justify.
    pub align: Option<u8>,
    pub space_before_pt: f32,
    pub space_after_pt: Option<f32>,
    pub indent_left_mm: f32,
    pub indent_right_mm: f32,
    pub first_line_mm: f32,
    pub keep_with_next: bool,
    pub page_break_before: bool,
    pub quote_bar: bool,
    /// Heading level: 0 = Body/Normal, 1..=3 = Heading 1..3, 4 = Title, 5 = Code.
    pub heading_level: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tab_stops: Vec<TabStop>,
}

impl ParaProps {
    pub fn is_default(&self) -> bool {
        self.align.is_none()
            && self.space_before_pt == 0.0
            && self.space_after_pt.is_none()
            && self.indent_left_mm == 0.0
            && self.indent_right_mm == 0.0
            && self.first_line_mm == 0.0
            && !self.keep_with_next
            && !self.page_break_before
            && !self.quote_bar
            && self.heading_level == 0
            && self.tab_stops.is_empty()
    }
}

// ============================================================================
// 3. Structured Editable Grid Tables (H + V Merge/Split, Column Weights, Formulas)
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocTableStyle {
    #[default]
    Modern,
    Grid,
    Minimal,
    Accent,
}

impl DocTableStyle {
    pub const ALL: [Self; 4] = [Self::Modern, Self::Grid, Self::Minimal, Self::Accent];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Modern => "Modern", Self::Grid => "Grid", Self::Minimal => "Minimal", Self::Accent => "Accent" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocTable {
    pub id: u32,
    pub caption: String,
    pub style: DocTableStyle,
    pub header_row: bool,
    pub banded_rows: bool,
    pub rows: Vec<Vec<String>>,
    /// Horizontal OOXML `gridSpan` per cell: `0` = covered by left neighbor, `1` = normal, `2..` = merged.
    pub col_spans: Vec<Vec<u8>>,
    /// Vertical OOXML `vMerge` per cell: `0` = covered by upper neighbor (`Continue`), `1` = normal, `2..` = `Restart` spanning N rows.
    pub row_spans: Vec<Vec<u8>>,
    /// Proportional column width weights.
    pub col_weights: Vec<f32>,
}

impl Default for DocTable {
    fn default() -> Self {
        Self::new(1, 3, 3)
    }
}

impl DocTable {
    pub fn new(id: u32, r: usize, c: usize) -> Self {
        let r = r.clamp(1, 32);
        let c = c.clamp(1, 12);
        let mut rows = Vec::with_capacity(r);
        for ri in 0..r {
            let mut row = Vec::with_capacity(c);
            for ci in 0..c {
                row.push(if ri == 0 { format!("Column {}", ci + 1) } else { String::new() });
            }
            rows.push(row);
        }
        Self {
            id,
            caption: format!("Table {id}"),
            style: DocTableStyle::Modern,
            header_row: true,
            banded_rows: true,
            rows,
            col_spans: vec![vec![1u8; c]; r],
            row_spans: vec![vec![1u8; c]; r],
            col_weights: vec![1.0; c],
        }
    }

    pub fn col_count(&self) -> usize {
        self.rows.first().map_or(0, Vec::len)
    }

    pub fn ensure_grid_invariants(&mut self) {
        let cols = self.col_count().max(1);
        if self.col_weights.len() != cols {
            self.col_weights.resize(cols, 1.0);
        }
        for w in &mut self.col_weights {
            if !w.is_finite() || *w < 0.35 { *w = 0.35; } else if *w > 4.0 { *w = 4.0; }
        }
        if self.col_spans.len() != self.rows.len() {
            self.col_spans.resize_with(self.rows.len(), || vec![1u8; cols]);
        }
        for sr in &mut self.col_spans {
            if sr.len() != cols { sr.resize(cols, 1); }
        }
        if self.row_spans.len() != self.rows.len() {
            self.row_spans.resize_with(self.rows.len(), || vec![1u8; cols]);
        }
        for sr in &mut self.row_spans {
            if sr.len() != cols { sr.resize(cols, 1); }
        }
    }

    #[inline]
    pub fn span_at(&self, row: usize, col: usize) -> u8 {
        self.col_spans.get(row).and_then(|r| r.get(col)).copied().unwrap_or(1)
    }

    #[inline]
    pub fn row_span_at(&self, row: usize, col: usize) -> u8 {
        self.row_spans.get(row).and_then(|r| r.get(col)).copied().unwrap_or(1)
    }

    pub fn add_row(&mut self) {
        let cols = self.col_count().max(1);
        if self.rows.len() < 48 {
            self.rows.push(vec![String::new(); cols]);
            self.col_spans.push(vec![1u8; cols]);
            self.row_spans.push(vec![1u8; cols]);
            self.ensure_grid_invariants();
        }
    }

    pub fn delete_last_row(&mut self) {
        if self.rows.len() > 1 {
            self.rows.pop();
            self.col_spans.pop();
            self.row_spans.pop();
            let nr = self.rows.len();
            for r in 0..nr {
                for c in 0..self.row_spans[r].len() {
                    let max_rs = (nr - r) as u8;
                    if self.row_spans[r][c] > max_rs {
                        self.row_spans[r][c] = max_rs;
                    }
                }
            }
        }
    }

    pub fn add_col(&mut self) {
        let cols = self.col_count();
        if cols < 12 {
            for (ri, row) in self.rows.iter_mut().enumerate() {
                row.push(if ri == 0 { format!("Column {}", cols + 1) } else { String::new() });
            }
            self.ensure_grid_invariants();
            for sr in &mut self.col_spans { if sr.len() < cols + 1 { sr.push(1); } }
            for sr in &mut self.row_spans { if sr.len() < cols + 1 { sr.push(1); } }
            if self.col_weights.len() < cols + 1 { self.col_weights.push(1.0); }
        }
    }

    pub fn delete_last_col(&mut self) {
        let cols = self.col_count();
        if cols > 1 {
            for row in &mut self.rows { row.pop(); }
            for sr in &mut self.col_spans {
                sr.pop();
                for ci in 0..sr.len() {
                    let max_s = (sr.len() - ci) as u8;
                    if sr[ci] > max_s { sr[ci] = max_s; }
                }
            }
            for sr in &mut self.row_spans { sr.pop(); }
            self.col_weights.pop();
        }
    }

    pub fn merge_right(&mut self, row: usize, col: usize) -> bool {
        self.ensure_grid_invariants();
        let cols = self.col_count();
        if row >= self.rows.len() || col >= cols { return false; }
        let s = self.col_spans[row][col] as usize;
        if s == 0 || col + s >= cols { return false; }
        let next_col = col + s;
        let next_span = self.col_spans[row][next_col].max(1) as usize;
        let absorbed = std::mem::take(&mut self.rows[row][next_col]);
        if !absorbed.trim().is_empty() {
            if !self.rows[row][col].trim().is_empty() { self.rows[row][col].push(' '); }
            self.rows[row][col].push_str(absorbed.trim());
        }
        self.col_spans[row][col] = (s + next_span).min(cols - col) as u8;
        for c in next_col..(next_col + next_span).min(cols) {
            self.col_spans[row][c] = 0;
        }
        true
    }

    /// Merges cell `(row, col)` vertically with the cell directly below it (OOXML `vMerge`).
    pub fn merge_down(&mut self, row: usize, col: usize) -> bool {
        self.ensure_grid_invariants();
        let nr = self.rows.len();
        let cols = self.col_count();
        if row >= nr || col >= cols { return false; }
        let rs = self.row_spans[row][col] as usize;
        if rs == 0 || row + rs >= nr { return false; }
        let next_row = row + rs;
        let next_rs = self.row_spans[next_row][col].max(1) as usize;
        let absorbed = std::mem::take(&mut self.rows[next_row][col]);
        if !absorbed.trim().is_empty() {
            if !self.rows[row][col].trim().is_empty() { self.rows[row][col].push(' '); }
            self.rows[row][col].push_str(absorbed.trim());
        }
        self.row_spans[row][col] = (rs + next_rs).min(nr - row) as u8;
        for r in next_row..(next_row + next_rs).min(nr) {
            self.row_spans[r][col] = 0;
        }
        true
    }

    pub fn split_cell(&mut self, row: usize, col: usize) -> bool {
        self.ensure_grid_invariants();
        let nr = self.rows.len();
        let cols = self.col_count();
        if row >= nr || col >= cols { return false; }
        let cs = self.col_spans[row][col] as usize;
        let rs = self.row_spans[row][col] as usize;
        if cs <= 1 && rs <= 1 { return false; }
        for r in row..(row + rs.max(1)).min(nr) {
            for c in col..(col + cs.max(1)).min(cols) {
                self.col_spans[r][c] = 1;
                self.row_spans[r][c] = 1;
            }
        }
        true
    }

    pub fn adjust_col_weight(&mut self, col: usize, delta: f32) {
        self.ensure_grid_invariants();
        if let Some(w) = self.col_weights.get_mut(col) {
            *w = (*w + delta).clamp(0.4, 3.5);
        }
    }

    pub fn display_cell(&self, row: usize, col: usize) -> String {
        let raw = self.rows.get(row).and_then(|r| r.get(col)).map(String::as_str).unwrap_or("");
        let trimmed = raw.trim();
        let Some(expr) = trimmed.strip_prefix('=') else { return raw.to_owned(); };
        match self.eval_formula(expr.trim(), row, col, 0) {
            Some(v) => format_number(v),
            None => raw.to_owned(),
        }
    }

    fn cell_num(&self, row: usize, col: usize, depth: u8) -> Option<f64> {
        if depth > 6 { return None; }
        let raw = self.rows.get(row)?.get(col)?.trim();
        if let Some(expr) = raw.strip_prefix('=') { self.eval_formula(expr.trim(), row, col, depth + 1) } else { parse_cell_f64(raw) }
    }

    fn eval_formula(&self, expr: &str, row: usize, col: usize, depth: u8) -> Option<f64> {
        let up = expr.to_ascii_uppercase();
        if let Some(open) = up.find('(')
            && up.ends_with(')')
        {
            let func = up[..open].trim();
            let arg = up[open + 1..up.len() - 1].trim();
            let vals: Vec<f64> = match arg {
                "ABOVE" => (0..row).filter_map(|r| self.cell_num(r, col, depth)).collect(),
                "LEFT" => (0..col).filter_map(|c| self.cell_num(row, c, depth)).collect(),
                "RIGHT" => ((col + 1)..self.col_count()).filter_map(|c| self.cell_num(row, c, depth)).collect(),
                "BELOW" => ((row + 1)..self.rows.len()).filter_map(|r| self.cell_num(r, col, depth)).collect(),
                range if range.contains(':') => {
                    let (a, b) = range.split_once(':')?;
                    let (r0, c0) = parse_a1(a.trim())?;
                    let (r1, c1) = parse_a1(b.trim())?;
                    let mut v = Vec::new();
                    for r in r0.min(r1)..=r0.max(r1) {
                        for c in c0.min(c1)..=c0.max(c1) {
                            if let Some(n) = self.cell_num(r, c, depth) { v.push(n); }
                        }
                    }
                    v
                }
                _ => arg.split(',').filter_map(|tok| self.eval_atom(tok.trim(), depth)).collect(),
            };
            return match func {
                "SUM" => Some(vals.iter().sum()),
                "AVERAGE" | "AVG" => (!vals.is_empty()).then(|| vals.iter().sum::<f64>() / vals.len() as f64),
                "COUNT" => Some(vals.len() as f64),
                "MIN" => vals.into_iter().reduce(f64::min),
                "MAX" => vals.into_iter().reduce(f64::max),
                "PRODUCT" => (!vals.is_empty()).then(|| vals.iter().product()),
                _ => None,
            };
        }
        for op in ['+', '-', '*', '/'] {
            if let Some(pos) = up.rfind(op) && pos > 0 {
                let lhs = self.eval_atom(up[..pos].trim(), depth)?;
                let rhs = self.eval_atom(up[pos + 1..].trim(), depth)?;
                return match op {
                    '+' => Some(lhs + rhs),
                    '-' => Some(lhs - rhs),
                    '*' => Some(lhs * rhs),
                    '/' => (rhs.abs() > 1e-12).then_some(lhs / rhs),
                    _ => None,
                };
            }
        }
        self.eval_atom(&up, depth)
    }

    fn eval_atom(&self, tok: &str, depth: u8) -> Option<f64> {
        if let Some((r, c)) = parse_a1(tok) { self.cell_num(r, c, depth) } else { parse_cell_f64(tok) }
    }
}

fn parse_cell_f64(raw: &str) -> Option<f64> {
    let clean = raw.trim().trim_start_matches(['$', '€', '£', 'C', 'H', 'F', ' ']).trim_end_matches('%');
    if clean.is_empty() { return None; }
    if clean.contains(',') && !clean.contains('.') { clean.replace(',', ".").parse::<f64>().ok() } else { clean.replace([',', '\'', ' '], "").parse::<f64>().ok() }
}

fn parse_a1(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let split = bytes.iter().position(|b| b.is_ascii_digit())?;
    if split == 0 || split >= bytes.len() { return None; }
    let mut col = 0usize;
    for &b in &bytes[..split] {
        if !b.is_ascii_alphabetic() { return None; }
        col = col * 26 + ((b.to_ascii_uppercase() - b'A') as usize + 1);
    }
    let row = s[split..].parse::<usize>().ok()?;
    if row == 0 || col == 0 { return None; }
    Some((row - 1, col - 1))
}

fn format_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e12 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

// ============================================================================
// 4. Native Charts, Form Content Controls, Image Wrap & Unified `DocBlock`
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageWrap {
    #[default]
    Inline,
    FloatLeft,
    FloatRight,
}

impl ImageWrap {
    pub const ALL: [Self; 3] = [Self::Inline, Self::FloatLeft, Self::FloatRight];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Inline => "Inline", Self::FloatLeft => "Float Left", Self::FloatRight => "Float Right" }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartKind {
    #[default]
    Bar,
    Line,
    Pie,
}

impl ChartKind {
    pub const ALL: [Self; 3] = [Self::Bar, Self::Line, Self::Pie];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Bar => "Bar", Self::Line => "Line", Self::Pie => "Pie" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocChart {
    pub id: u32,
    pub kind: ChartKind,
    pub title: String,
    pub categories: Vec<String>,
    pub values: Vec<f64>,
}

impl Default for DocChart {
    fn default() -> Self {
        Self::sample(1)
    }
}

impl DocChart {
    pub fn sample(id: u32) -> Self {
        Self {
            id,
            kind: ChartKind::Bar,
            title: "Quarterly Performance".to_owned(),
            categories: vec!["Q1".into(), "Q2".into(), "Q3".into(), "Q4".into()],
            values: vec![42.0, 68.0, 54.0, 89.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormControlKind {
    Checkbox { checked: bool },
    Dropdown { options: Vec<String>, selected: usize },
    DatePicker { iso_date: String },
    TextField { value: String, placeholder: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocFormControl {
    pub id: u32,
    pub label: String,
    pub kind: FormControlKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DocEmbeddedKind {
    Image { asset_key: String, width_pct: f32, caption: String },
    Equation { latex: String, caption: String, numbered: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocEmbeddedObject {
    pub id: u32,
    pub kind: DocEmbeddedKind,
}

/// First-class unified Block-Flow node. Every paragraph carries its own per-character `AttrRuns`!
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SmartArtKind {
    #[default]
    Process,
    Cycle,
    Hierarchy,
    Matrix,
}

impl SmartArtKind {
    pub const ALL: [Self; 4] = [Self::Process, Self::Cycle, Self::Hierarchy, Self::Matrix];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Process => "Process", Self::Cycle => "Cycle", Self::Hierarchy => "Hierarchy", Self::Matrix => "Matrix" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocSmartArt {
    pub id: u32,
    pub kind: SmartArtKind,
    pub title: String,
    pub nodes: Vec<String>,
}

impl Default for DocSmartArt {
    fn default() -> Self { Self::sample(1) }
}

impl DocSmartArt {
    pub fn sample(id: u32) -> Self {
        Self {
            id,
            kind: SmartArtKind::Process,
            title: "Workflow".to_owned(),
            nodes: vec!["Research".into(), "Draft".into(), "Review".into(), "Publish".into()],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WordArtStyle {
    #[default]
    Shadow,
    Outline,
    AccentBanner,
    EditorialSerif,
}

impl WordArtStyle {
    pub const ALL: [Self; 4] = [Self::Shadow, Self::Outline, Self::AccentBanner, Self::EditorialSerif];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Shadow => "Shadow", Self::Outline => "Outline", Self::AccentBanner => "Banner", Self::EditorialSerif => "Editorial" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocWordArt {
    pub id: u32,
    pub text: String,
    pub style: WordArtStyle,
    pub size_pt: u8,
}

impl Default for DocWordArt {
    fn default() -> Self { Self::sample(1) }
}

impl DocWordArt {
    pub fn sample(id: u32) -> Self {
        Self { id, text: "Executive Summary".to_owned(), style: WordArtStyle::Shadow, size_pt: 28 }
    }
}

/// Character-level cross-paragraph selection spanning from `(anchor_block, anchor_char)`
/// to `(focus_block, focus_char)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrossBlockSelection {
    pub anchor_block: usize,
    pub anchor_char: usize,
    pub focus_block: usize,
    pub focus_char: usize,
}

impl CrossBlockSelection {
    #[inline]
    pub fn ordered(self) -> ((usize, usize), (usize, usize)) {
        let a = (self.anchor_block, self.anchor_char);
        let b = (self.focus_block, self.focus_char);
        if a <= b { (a, b) } else { (b, a) }
    }

    #[inline]
    pub fn spans_multiple_blocks(self) -> bool {
        self.anchor_block != self.focus_block
    }

    /// Extracts the exact character-level substring across all spanned blocks.
    pub fn extract_text(self, blocks: &[DocBlock]) -> String {
        let ((b0, c0), (b1, c1)) = self.ordered();
        let mut out = String::new();
        for bi in b0..=b1.min(blocks.len().saturating_sub(1)) {
            if bi > b0 { out.push('\n'); }
            if let Some(DocBlock::Paragraph { text, .. }) = blocks.get(bi) {
                let len = char_len(text);
                let s = if bi == b0 { c0.min(len) } else { 0 };
                let e = if bi == b1 { c1.min(len) } else { len };
                if s < e {
                    out.extend(text.chars().skip(s).take(e - s));
                }
            }
        }
        out
    }

    /// Deletes the exact spanned characters across paragraphs and merges the first and last paragraph seamlessly.
    pub fn delete_and_merge(self, blocks: &mut Vec<DocBlock>) -> (usize, usize) {
        let ((b0, c0), (b1, c1)) = self.ordered();
        if b0 >= blocks.len() || b1 >= blocks.len() { return (0, 0); }
        if b0 == b1 {
            if let Some(DocBlock::Paragraph { text, runs, .. }) = blocks.get_mut(b0) {
                let len = char_len(text);
                let (a, b) = (c0.min(len), c1.min(len));
                if a < b {
                    let mut pa = decode_runs(runs, len);
                    crate::engine::richtext::replace_range(text, &mut pa, a, b, "", CharStyle::default());
                    *runs = encode_runs(&pa);
                }
                return (b0, a);
            }
            return (b0, 0);
        }

        // Extract surviving prefix of b0 and surviving suffix of b1
        let (pref_t, pref_a) = match blocks.get(b0) {
            Some(DocBlock::Paragraph { text, runs, .. }) => {
                let len = char_len(text);
                let cut = c0.min(len);
                let a = decode_runs(runs, len);
                (text.chars().take(cut).collect::<String>(), a[..cut].to_vec())
            }
            _ => (String::new(), Vec::new()),
        };
        let (suff_t, suff_a) = match blocks.get(b1) {
            Some(DocBlock::Paragraph { text, runs, .. }) => {
                let len = char_len(text);
                let cut = c1.min(len);
                let a = decode_runs(runs, len);
                (text.chars().skip(cut).collect::<String>(), a[cut..].to_vec())
            }
            _ => (String::new(), Vec::new()),
        };
        let join_pos = char_len(&pref_t);
        if let Some(DocBlock::Paragraph { text, runs, .. }) = blocks.get_mut(b0) {
            let mut merged_a = pref_a;
            merged_a.extend(suff_a);
            *text = format!("{pref_t}{suff_t}");
            *runs = encode_runs(&merged_a);
        }
        blocks.drain((b0 + 1)..=b1);
        (b0, join_pos)
    }

    /// Applies character formatting `f` across the exact spanned character range across multiple paragraphs.
    pub fn format_range(self, blocks: &mut [DocBlock], f: impl Fn(&mut CharStyle)) {
        let ((b0, c0), (b1, c1)) = self.ordered();
        for bi in b0..=b1.min(blocks.len().saturating_sub(1)) {
            if let Some(DocBlock::Paragraph { text, runs, .. }) = blocks.get_mut(bi) {
                let len = char_len(text);
                let mut pa = decode_runs(runs, len);
                let s = if bi == b0 { c0.min(len) } else { 0 };
                let e = if bi == b1 { c1.min(len) } else { len };
                if s < e {
                    crate::engine::richtext::modify_range(&mut pa, s, e, &f);
                    *runs = encode_runs(&pa);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DocBlock {
    Paragraph {
        id: u32,
        text: String,
        #[serde(default)]
        runs: AttrRuns,
        #[serde(default)]
        props: ParaProps,
    },
    Table(DocTable),
    Image {
        id: u32,
        asset_key: String,
        width_pct: f32,
        align: u8,
        #[serde(default)]
        wrap: ImageWrap,
        #[serde(default)]
        side_note: String,
        caption: String,
    },
    Equation {
        id: u32,
        latex: String,
        caption: String,
        numbered: bool,
    },
    Chart(DocChart),
    SmartArt(DocSmartArt),
    WordArt(DocWordArt),
    FormControl(DocFormControl),
    PageBreak {
        id: u32,
    },
    SectionBreak {
        id: u32,
        next_page: bool,
        landscape: Option<bool>,
        columns: Option<u8>,
    },
}

impl DocBlock {
    #[inline]
    pub fn id(&self) -> u32 {
        match self {
            Self::Paragraph { id, .. }
            | Self::Image { id, .. }
            | Self::Equation { id, .. }
            | Self::PageBreak { id }
            | Self::SectionBreak { id, .. } => *id,
            Self::Table(t) => t.id,
            Self::Chart(c) => c.id,
            Self::SmartArt(s) => s.id,
            Self::WordArt(w) => w.id,
            Self::FormControl(f) => f.id,
        }
    }

    #[inline]
    pub fn heading_level(&self) -> u8 {
        match self {
            Self::Paragraph { text, props, .. } => {
                if props.heading_level > 0 {
                    props.heading_level
                } else {
                    let t = text.trim_start();
                    if t.starts_with("# ") { 1 }
                    else if t.starts_with("## ") { 2 }
                    else if t.starts_with("### ") { 3 }
                    else { 0 }
                }
            }
            _ => 0,
        }
    }
}

// ============================================================================
// 5. LaTeX -> OOXML OMML (<m:oMath>) Clean-Room Converter
// ============================================================================

fn xml_esc_math(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

fn read_braced(s: &str) -> (&str, &str) {
    let t = s.trim_start();
    if let Some(rest) = t.strip_prefix('{') {
        let mut depth = 1usize;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return (&rest[..idx], &rest[idx + 1..]);
                    }
                }
                _ => {}
            }
        }
        (rest, "")
    } else if let Some(ch) = t.chars().next() {
        (&t[..ch.len_utf8()], &t[ch.len_utf8()..])
    } else {
        ("", "")
    }
}

fn omml_run(s: &str) -> String {
    if s.is_empty() { String::new() } else { format!("<m:r><m:t>{}</m:t></m:r>", xml_esc_math(s)) }
}

fn latex_expr_to_omml_inner(expr: &str, depth: u8) -> String {
    if depth > 8 {
        return omml_run(expr);
    }
    let mut out = String::with_capacity(expr.len() * 3);
    let mut rest = expr.trim();
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut String| {
        if !plain.is_empty() {
            out.push_str(&omml_run(plain));
            plain.clear();
        }
    };

    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix(r"\frac") {
            flush(&mut plain, &mut out);
            let (num, r1) = read_braced(after);
            let (den, r2) = read_braced(r1);
            let _ = write!(
                out,
                "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
                latex_expr_to_omml_inner(num, depth + 1),
                latex_expr_to_omml_inner(den, depth + 1)
            );
            rest = r2;
            continue;
        }
        if let Some(after) = rest.strip_prefix(r"\sqrt") {
            flush(&mut plain, &mut out);
            let (arg, r1) = read_braced(after);
            let _ = write!(
                out,
                "<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{}</m:e></m:rad>",
                latex_expr_to_omml_inner(arg, depth + 1)
            );
            rest = r1;
            continue;
        }
        if let Some(after_bs) = rest.strip_prefix('\\') {
            let cmd_len = after_bs.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
            let cmd = &after_bs[..cmd_len];
            let sym = match cmd {
                "alpha" => "α", "beta" => "β", "gamma" => "γ", "delta" => "δ", "Delta" => "Δ",
                "epsilon" => "ε", "theta" => "θ", "lambda" => "λ", "mu" => "μ", "pi" => "π",
                "sigma" => "σ", "Sigma" => "Σ", "omega" => "ω", "Omega" => "Ω", "phi" => "φ",
                "sum" => "∑", "int" => "∫", "prod" => "∏", "infty" => "∞", "pm" => "±",
                "times" => "×", "cdot" => "·", "neq" => "≠", "leq" => "≤", "geq" => "≥",
                "approx" => "≈", "to" | "rightarrow" => "→", "partial" => "∂", "nabla" => "∇",
                _ => "",
            };
            if !sym.is_empty() {
                plain.push_str(sym);
                rest = &after_bs[cmd_len..];
                continue;
            } else if cmd_len > 0 {
                rest = &after_bs[cmd_len..];
                continue;
            }
        }
        if rest.starts_with('^') || rest.starts_with('_') {
            let is_sup = rest.starts_with('^');
            let base = plain.pop().map(|c| c.to_string()).unwrap_or_default();
            flush(&mut plain, &mut out);
            let (arg, r1) = read_braced(&rest[1..]);
            let inner = latex_expr_to_omml_inner(arg, depth + 1);
            if is_sup {
                let _ = write!(out, "<m:sSup><m:e>{}</m:e><m:sup>{inner}</m:sup></m:sSup>", omml_run(&base));
            } else {
                let _ = write!(out, "<m:sSub><m:e>{}</m:e><m:sub>{inner}</m:sub></m:sSub>", omml_run(&base));
            }
            rest = r1;
            continue;
        }
        let Some(ch) = rest.chars().next() else { break; };
        if !matches!(ch, '{' | '}') {
            plain.push(ch);
        }
        rest = &rest[ch.len_utf8()..];
    }
    flush(&mut plain, &mut out);
    out
}

/// Converts a LaTeX math string into native OOXML `<m:oMathPara><m:oMath>…</m:oMath></m:oMathPara>`.
pub fn latex_to_omml(latex: &str) -> String {
    format!("<m:oMathPara><m:oMath>{}</m:oMath></m:oMathPara>", latex_expr_to_omml_inner(latex, 0))
}

// ============================================================================
// 6. Automatic Overflow Pagination Solver + Page-Bottom Footnotes
// ============================================================================

/// One block (or split sub-slice of a tall Table / long Paragraph) placed on a physical page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageBlockSlice {
    pub block_idx: usize,
    /// For split tables: `(start_row, end_row_exclusive)` on this page. `start_row > 0` repeats header row 0!
    pub row_range: Option<(usize, usize)>,
    /// For split long paragraphs: `(start_visual_line, end_visual_line_exclusive)` on this page.
    pub line_range: Option<(usize, usize)>,
}

impl PageBlockSlice {
    #[inline]
    pub const fn whole(block_idx: usize) -> Self {
        Self { block_idx, row_range: None, line_range: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageSlice {
    pub block_indices: Vec<usize>,
    /// True vertical column-fill buckets with mid-block split slices!
    pub column_slices: Vec<Vec<PageBlockSlice>>,
    pub landscape: bool,
    pub columns: u8,
    pub footnotes: Vec<(String, String)>,
}

pub fn collect_footnote_defs(blocks: &[DocBlock]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for blk in blocks {
        if let DocBlock::Paragraph { text, .. } = blk
            && let Some(rest) = text.trim_start().strip_prefix("[^")
            && let Some((id, body)) = rest.split_once("]:")
        {
            let clean_id = id.trim();
            if !clean_id.is_empty() { map.insert(clean_id.to_owned(), body.trim().to_owned()); }
        }
    }
    map
}

fn paragraph_line_metrics(blk: &DocBlock, col_w_px: f32, meta: &FlowMeta, setup: &PageSetup, zoom: f32) -> (usize, f32, f32) {
    let base_pt = f32::from(meta.default_size_pt.clamp(8, 28));
    if let DocBlock::Paragraph { text, props, .. } = blk {
        let hl = blk.heading_level();
        let sz_px = match hl {
            1 => (base_pt + 7.0) * 1.333 * zoom,
            2 => (base_pt + 4.0) * 1.333 * zoom,
            3 => (base_pt + 2.0) * 1.333 * zoom,
            4 => (base_pt + 12.0) * 1.333 * zoom,
            _ => base_pt * 1.333 * zoom,
        };
        let line_h = sz_px * 1.28 * meta.line_spacing.clamp(1.0, 2.4);
        let ind = (props.indent_left_mm + props.indent_right_mm) * 3.78 * zoom;
        let eff_w = (col_w_px - ind).max(80.0);
        let cpl = ((eff_w / (sz_px * 0.54)).floor() as usize).max(12);
        let lines = text.split('\n').map(|l| (l.chars().count().max(1)).div_ceil(cpl)).sum::<usize>().max(1);
        let extra = props.space_before_pt * zoom + props.space_after_pt.unwrap_or(setup.para_after_pt) * 0.65 * zoom + 6.0;
        (lines, line_h, extra)
    } else {
        (1, 20.0, 0.0)
    }
}

fn estimate_block_height_px(blk: &DocBlock, body_w_px: f32, meta: &FlowMeta, setup: &PageSetup, zoom: f32) -> f32 {
    match blk {
        DocBlock::Paragraph { .. } => {
            let (lines, lh, extra) = paragraph_line_metrics(blk, body_w_px, meta, setup, zoom);
            lines as f32 * lh + extra
        }
        DocBlock::Table(t) => 46.0 + (t.rows.len().max(1) as f32) * 30.0,
        DocBlock::Image { width_pct, .. } => (body_w_px * width_pct.clamp(0.2, 1.0) * 0.56).clamp(110.0, 380.0) + 48.0,
        DocBlock::Equation { .. } => 84.0,
        DocBlock::Chart(_) => 210.0,
        DocBlock::SmartArt(_) => 152.0,
        DocBlock::WordArt(w) => (f32::from(w.size_pt) * 1.6 * zoom).clamp(48.0, 120.0) + 28.0,
        DocBlock::FormControl(_) => 44.0,
        DocBlock::PageBreak { .. } | DocBlock::SectionBreak { .. } => 0.0,
    }
}

/// Automatically paginates `blocks` into physical pages honoring:
/// - **Mid-Table Page Splitting** (splits tall tables across pages & repeats header row 0 automatically!)
/// - **Mid-Paragraph Page Splitting** with **Widow/Orphan Control** (`>= 2` lines kept on both pages!)
/// - True vertical column fill (`column_slices`), `SectionBreak`, `PageBreak`, `keep_with_next`, & bottom footnotes!
pub fn paginate_blocks(
    blocks: &[DocBlock],
    body_h_px: f32,
    body_w_px: f32,
    meta: &FlowMeta,
    setup: &PageSetup,
    zoom: f32,
) -> Vec<PageSlice> {
    let mut cur_land = setup.landscape;
    let mut cur_cols = setup.columns().clamp(1, 3);
    let make_page = |land: bool, cols: u8| PageSlice {
        block_indices: Vec::new(),
        column_slices: vec![Vec::new(); cols as usize],
        landscape: land,
        columns: cols,
        footnotes: Vec::new(),
    };
    if blocks.is_empty() {
        return vec![make_page(cur_land, cur_cols)];
    }

    let fn_defs = collect_footnote_defs(blocks);
    let max_h = body_h_px.max(200.0);
    let mut pages: Vec<PageSlice> = vec![make_page(cur_land, cur_cols)];
    let mut cur_col = 0usize;
    let mut used_h = 0.0_f32;

    let advance_col_or_page = |pages: &mut Vec<PageSlice>, cur_col: &mut usize, used_h: &mut f32, cur_land: bool, cur_cols: u8| {
        if *cur_col + 1 < cur_cols as usize {
            *cur_col += 1;
            *used_h = 0.0;
        } else {
            pages.push(make_page(cur_land, cur_cols));
            *cur_col = 0;
            *used_h = 0.0;
        }
    };

    for (bi, blk) in blocks.iter().enumerate() {
        if matches!(blk, DocBlock::PageBreak { .. }) {
            let Some(pg) = pages.last_mut() else { continue };
            pg.block_indices.push(bi);
            let col_idx = cur_col.min(pg.column_slices.len().saturating_sub(1));
            pg.column_slices[col_idx].push(PageBlockSlice::whole(bi));
            pages.push(make_page(cur_land, cur_cols));
            cur_col = 0;
            used_h = 0.0;
            continue;
        }
        if let DocBlock::SectionBreak { next_page, landscape, columns, .. } = *blk {
            let Some(pg) = pages.last_mut() else { continue };
            pg.block_indices.push(bi);
            let col_idx = cur_col.min(pg.column_slices.len().saturating_sub(1));
            pg.column_slices[col_idx].push(PageBlockSlice::whole(bi));
            if let Some(l) = landscape { cur_land = l; }
            if let Some(c) = columns { cur_cols = c.clamp(1, 3); }
            if next_page || pages.last().is_some_and(|p| !p.block_indices.is_empty()) {
                pages.push(make_page(cur_land, cur_cols));
                cur_col = 0;
                used_h = 0.0;
            }
            continue;
        }

        let col_w = (body_w_px / (cur_cols as f32)).max(100.0);

        // 1. Mid-Table Page Splitting with automatic Repeating Header Row!
        if let DocBlock::Table(tbl) = blk {
            let row_h = 30.0_f32;
            let header_chrome = 50.0_f32;
            let total_rows = tbl.rows.len();
            let full_h = header_chrome + (total_rows as f32) * row_h;
            if full_h > max_h && total_rows > 3 {
                let mut r_cursor = 0usize;
                while r_cursor < total_rows {
                    let rem_h = max_h - used_h;
                    let repeat_hdr_h = if r_cursor > 0 && tbl.header_row { row_h } else { 0.0 };
                    let fit_rows = (((rem_h - header_chrome - repeat_hdr_h) / row_h).floor() as isize).max(0) as usize;
                    if fit_rows < 2 && used_h > 0.0 {
                        advance_col_or_page(&mut pages, &mut cur_col, &mut used_h, cur_land, cur_cols);
                        continue;
                    }
                    let take = fit_rows.max(2).min(total_rows - r_cursor);
                    let r_end = r_cursor + take;
                    let Some(pg) = pages.last_mut() else { break };
                    if !pg.block_indices.contains(&bi) { pg.block_indices.push(bi); }
                    let ci = cur_col.min(pg.column_slices.len() - 1);
                    pg.column_slices[ci].push(PageBlockSlice { block_idx: bi, row_range: Some((r_cursor, r_end)), line_range: None });
                    used_h += header_chrome + repeat_hdr_h + (take as f32) * row_h;
                    r_cursor = r_end;
                    if r_cursor < total_rows {
                        advance_col_or_page(&mut pages, &mut cur_col, &mut used_h, cur_land, cur_cols);
                    }
                }
                continue;
            }
        }

        // 2. Mid-Paragraph Page Splitting with Widow/Orphan Control (>= 2 lines on each side)!
        if let DocBlock::Paragraph { props, .. } = blk {
            let (total_lines, lh, extra) = paragraph_line_metrics(blk, col_w, meta, setup, zoom);
            let full_h = total_lines as f32 * lh + extra;
            if props.page_break_before && pages.last().is_some_and(|p| !p.block_indices.is_empty()) {
                pages.push(make_page(cur_land, cur_cols));
                cur_col = 0;
                used_h = 0.0;
            }
            if total_lines >= 6 && used_h + full_h > max_h {
                let min_wo: usize = if setup.widow_orphan { 2 } else { 1 };
                let mut l_cursor = 0usize;
                while l_cursor < total_lines {
                    let rem_h = max_h - used_h;
                    let fit_lines = ((rem_h / lh).floor() as isize).max(0) as usize;
                    let remaining = total_lines - l_cursor;
                    if fit_lines < min_wo && used_h > 0.0 {
                        advance_col_or_page(&mut pages, &mut cur_col, &mut used_h, cur_land, cur_cols);
                        continue;
                    }
                    let mut take = fit_lines.max(min_wo).min(remaining);
                    // Avoid stranding a single widow line on the next page
                    if remaining > take && remaining - take < min_wo && take > min_wo {
                        take = remaining - min_wo;
                    }
                    let l_end = l_cursor + take;
                    let Some(pg) = pages.last_mut() else { break };
                    if !pg.block_indices.contains(&bi) { pg.block_indices.push(bi); }
                    let ci = cur_col.min(pg.column_slices.len() - 1);
                    let lr = if l_cursor == 0 && l_end == total_lines { None } else { Some((l_cursor, l_end)) };
                    pg.column_slices[ci].push(PageBlockSlice { block_idx: bi, row_range: None, line_range: lr });
                    used_h += take as f32 * lh + if l_end == total_lines { extra } else { 8.0 };
                    l_cursor = l_end;
                    if l_cursor < total_lines {
                        advance_col_or_page(&mut pages, &mut cur_col, &mut used_h, cur_land, cur_cols);
                    }
                }
                continue;
            }
        }

        // 3. Standard atomic block placement with keep_with_next & widow_orphan padding
        let h = estimate_block_height_px(blk, col_w, meta, setup, zoom);
        let widow_pad = if setup.widow_orphan { 24.0 } else { 0.0 };
        let kwn_extra = if (matches!(blk, DocBlock::Paragraph { props, .. } if props.keep_with_next) || blk.heading_level() > 0)
            && let Some(next_b) = blocks.get(bi + 1)
        {
            estimate_block_height_px(next_b, col_w, meta, setup, zoom).min(110.0)
        } else {
            0.0
        };

        if used_h > 0.0 && used_h + h + kwn_extra + widow_pad > max_h {
            advance_col_or_page(&mut pages, &mut cur_col, &mut used_h, cur_land, cur_cols);
        }

        let Some(pg) = pages.last_mut() else { continue };
        pg.block_indices.push(bi);
        let bucket_idx = cur_col.min(pg.column_slices.len().saturating_sub(1));
        pg.column_slices[bucket_idx].push(PageBlockSlice::whole(bi));
        used_h += h;

        if !fn_defs.is_empty()
            && let DocBlock::Paragraph { text, .. } = blk
            && !text.trim_start().starts_with("[^")
        {
            let mut rest = text.as_str();
            while let Some(pos) = rest.find("[^") {
                let after = &rest[pos + 2..];
                if let Some(end) = after.find(']') {
                    let fid = after[..end].trim();
                    if let Some(body) = fn_defs.get(fid) && !pg.footnotes.iter().any(|(id, _)| id == fid) {
                        pg.footnotes.push((fid.to_owned(), body.clone()));
                    }
                    rest = &after[end + 1..];
                } else { break; }
            }
        }
    }
    pages
}

// ============================================================================
// 7. Citations & Bibliography (APA 7, MLA 9, Chicago, IEEE, Harvard)
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CitationStyle {
    #[default]
    Apa7,
    Mla9,
    Chicago,
    Ieee,
    Harvard,
}

impl CitationStyle {
    pub const ALL: [Self; 5] = [Self::Apa7, Self::Mla9, Self::Chicago, Self::Ieee, Self::Harvard];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Apa7 => "APA 7th", Self::Mla9 => "MLA 9th", Self::Chicago => "Chicago", Self::Ieee => "IEEE", Self::Harvard => "Harvard" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CitationSource {
    pub id: u32,
    pub author: String,
    pub title: String,
    pub year: String,
    pub publisher: String,
    pub url: String,
}

impl Default for CitationSource {
    fn default() -> Self {
        Self { id: 1, author: String::new(), title: String::new(), year: String::new(), publisher: String::new(), url: String::new() }
    }
}

impl CitationSource {
    #[inline]
    pub fn surname(&self) -> &str {
        let a = self.author.trim();
        if let Some((last, _)) = a.split_once(',') { last.trim() } else { a.split_whitespace().last().unwrap_or("Anon") }
    }

    pub fn format_inline(&self, style: CitationStyle, index_1based: usize) -> String {
        let last = self.surname();
        let yr = if self.year.trim().is_empty() { "n.d." } else { self.year.trim() };
        match style {
            CitationStyle::Apa7 | CitationStyle::Harvard => format!("({last}, {yr})"),
            CitationStyle::Mla9 => format!("({last})"),
            CitationStyle::Chicago => format!("({last} {yr})"),
            CitationStyle::Ieee => format!("[{index_1based}]"),
        }
    }

    pub fn format_bib_entry(&self, style: CitationStyle, index_1based: usize) -> String {
        let author = if self.author.trim().is_empty() { "Anonymous" } else { self.author.trim() };
        let yr = if self.year.trim().is_empty() { "n.d." } else { self.year.trim() };
        let title = self.title.trim();
        let pub_part = if self.publisher.trim().is_empty() { String::new() } else { format!(" {}.", self.publisher.trim()) };
        let url_part = if self.url.trim().is_empty() { String::new() } else { format!(" {}", self.url.trim()) };
        match style {
            CitationStyle::Apa7 => format!("{author} ({yr}). {title}.{pub_part}{url_part}"),
            CitationStyle::Mla9 => format!("{author}. \"{title}.\"{pub_part} {yr}.{url_part}"),
            CitationStyle::Chicago => format!("{author}. {yr}. {title}.{pub_part}{url_part}"),
            CitationStyle::Ieee => format!("[{index_1based}] {author}, \"{title},\"{pub_part} {yr}.{url_part}"),
            CitationStyle::Harvard => format!("{author} ({yr}) {title}.{pub_part}{url_part}"),
        }
    }
}

pub fn format_bibliography(sources: &[CitationSource], style: CitationStyle) -> String {
    if sources.is_empty() { return String::new(); }
    let mut ordered: Vec<&CitationSource> = sources.iter().collect();
    if style != CitationStyle::Ieee {
        ordered.sort_by(|a, b| cmp_ascii_icase(a.surname(), b.surname()).then_with(|| a.year.cmp(&b.year)));
    }
    let mut out = String::with_capacity(ordered.len() * 96 + 16);
    out.push_str("\nReferences\n");
    for (pos, src) in ordered.into_iter().enumerate() {
        out.push_str(&src.format_bib_entry(style, pos + 1));
        out.push('\n');
    }
    out
}

#[inline]
fn cmp_ascii_icase(a: &str, b: &str) -> std::cmp::Ordering {
    a.bytes().map(|x| x.to_ascii_lowercase()).cmp(b.bytes().map(|x| x.to_ascii_lowercase()))
}

// ============================================================================
// 8. Comments, Track Changes (Inline Word Diff + Per-Hunk Accept/Reject)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DocComment {
    pub id: u32,
    pub author: String,
    pub anchor_excerpt: String,
    pub body: String,
    pub timestamp: String,
    pub resolved: bool,
    pub char_offset: usize,
    pub block_id: u32,
}

impl Default for DocComment {
    fn default() -> Self {
        Self { id: 1, author: "Author".to_owned(), anchor_excerpt: String::new(), body: String::new(), timestamp: String::new(), resolved: false, char_offset: 0, block_id: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionKind { Insert, Delete, Replace }

impl RevisionKind {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Insert => "Inserted", Self::Delete => "Deleted", Self::Replace => "Changed" }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkupMode {
    #[default]
    AllMarkup,
    SimpleMarkup,
    NoMarkup,
    Original,
}

impl MarkupMode {
    pub const ALL: [Self; 4] = [Self::AllMarkup, Self::SimpleMarkup, Self::NoMarkup, Self::Original];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::AllMarkup => "All Markup", Self::SimpleMarkup => "Simple", Self::NoMarkup => "No Markup", Self::Original => "Original" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedRevision {
    pub id: u32,
    pub line_idx: usize,
    pub author: String,
    pub kind: RevisionKind,
    pub before: String,
    pub after: String,
    pub timestamp: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InlineDiffOp<'a> {
    Equal(&'a str),
    Delete(&'a str),
    Insert(&'a str),
}

pub fn inline_word_diff<'a>(old: &'a str, new: &'a str) -> Vec<InlineDiffOp<'a>> {
    if old == new {
        return if old.is_empty() { Vec::new() } else { vec![InlineDiffOp::Equal(old)] };
    }
    let a: Vec<&'a str> = old.split_inclusive(char::is_whitespace).collect();
    let b: Vec<&'a str> = new.split_inclusive(char::is_whitespace).collect();
    let mut pref = 0usize;
    while pref < a.len() && pref < b.len() && a[pref] == b[pref] { pref += 1; }
    let mut a_end = a.len();
    let mut b_end = b.len();
    while a_end > pref && b_end > pref && a[a_end - 1] == b[b_end - 1] { a_end -= 1; b_end -= 1; }

    let mut out = Vec::with_capacity(a.len() + b.len());
    for &tok in &a[..pref] { out.push(InlineDiffOp::Equal(tok)); }
    for &tok in &a[pref..a_end] { out.push(InlineDiffOp::Delete(tok)); }
    for &tok in &b[pref..b_end] { out.push(InlineDiffOp::Insert(tok)); }
    for &tok in &a[a_end..] { out.push(InlineDiffOp::Equal(tok)); }
    out
}

pub fn compare_documents(baseline: &str, revised: &str, author: &str, timestamp: &str) -> Vec<TrackedRevision> {
    if baseline == revised { return Vec::new(); }
    let old_lines: Vec<&str> = baseline.lines().collect();
    let new_lines: Vec<&str> = revised.lines().collect();
    let mut pref = 0usize;
    while pref < old_lines.len() && pref < new_lines.len() && old_lines[pref] == new_lines[pref] { pref += 1; }
    let mut old_end = old_lines.len();
    let mut new_end = new_lines.len();
    while old_end > pref && new_end > pref && old_lines[old_end - 1] == new_lines[new_end - 1] { old_end -= 1; new_end -= 1; }

    let mid_old = &old_lines[pref..old_end];
    let mid_new = &new_lines[pref..new_end];
    let pairs = mid_old.len().max(mid_new.len());
    let mut out = Vec::with_capacity(pairs.min(64));
    let mut next_id = 1u32;

    for k in 0..pairs {
        let line_idx = pref + k;
        match (mid_old.get(k).copied(), mid_new.get(k).copied()) {
            (Some(a), Some(b)) if a != b => {
                out.push(TrackedRevision { id: next_id, line_idx, author: author.to_owned(), kind: RevisionKind::Replace, before: a.to_owned(), after: b.to_owned(), timestamp: timestamp.to_owned() });
                next_id += 1;
            }
            (None, Some(b)) if !b.is_empty() => {
                out.push(TrackedRevision { id: next_id, line_idx, author: author.to_owned(), kind: RevisionKind::Insert, before: String::new(), after: b.to_owned(), timestamp: timestamp.to_owned() });
                next_id += 1;
            }
            (Some(a), None) if !a.is_empty() => {
                out.push(TrackedRevision { id: next_id, line_idx, author: author.to_owned(), kind: RevisionKind::Delete, before: a.to_owned(), after: String::new(), timestamp: timestamp.to_owned() });
                next_id += 1;
            }
            _ => {}
        }
    }
    out
}

pub fn accept_single_revision(baseline: &str, rev: &TrackedRevision) -> String {
    let mut lines: Vec<String> = baseline.lines().map(str::to_owned).collect();
    match rev.kind {
        RevisionKind::Replace => { if let Some(slot) = lines.get_mut(rev.line_idx) { *slot = rev.after.clone(); } }
        RevisionKind::Insert => { let at = rev.line_idx.min(lines.len()); lines.insert(at, rev.after.clone()); }
        RevisionKind::Delete => { if rev.line_idx < lines.len() { lines.remove(rev.line_idx); } }
    }
    lines.join("\n")
}

pub fn reject_single_revision(current: &str, rev: &TrackedRevision) -> String {
    let mut lines: Vec<String> = current.lines().map(str::to_owned).collect();
    match rev.kind {
        RevisionKind::Replace => { if let Some(slot) = lines.get_mut(rev.line_idx) { *slot = rev.before.clone(); } }
        RevisionKind::Insert => { if rev.line_idx < lines.len() { lines.remove(rev.line_idx); } }
        RevisionKind::Delete => { let at = rev.line_idx.min(lines.len()); lines.insert(at, rev.before.clone()); }
    }
    lines.join("\n")
}

// ============================================================================
// 9. WCAG 2.1 Contrast & Structural Accessibility Checker
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A11ySeverity { Error, Warning, Tip }

impl A11ySeverity {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Error => "Error", Self::Warning => "Warning", Self::Tip => "Tip" }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessibilityIssue {
    pub severity: A11ySeverity,
    pub rule: &'static str,
    pub detail: String,
    pub line_1based: usize,
}

#[inline]
fn rel_luminance(rgb: [u8; 3]) -> f32 {
    let ch = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(rgb[0]) + 0.7152 * ch(rgb[1]) + 0.0722 * ch(rgb[2])
}

#[inline]
pub fn wcag_contrast(fg: [u8; 3], bg: [u8; 3]) -> f32 {
    let l1 = rel_luminance(fg);
    let l2 = rel_luminance(bg);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

pub fn check_accessibility(text: &str, title: &str) -> Vec<AccessibilityIssue> {
    check_accessibility_with_runs(text, &[], [255, 255, 255], title)
}

pub fn check_accessibility_with_runs(text: &str, attrs: &[CharStyle], paper_rgb: [u8; 3], title: &str) -> Vec<AccessibilityIssue> {
    let mut issues = Vec::new();
    if title.trim().is_empty() || title.trim().eq_ignore_ascii_case("untitled document") {
        issues.push(AccessibilityIssue { severity: A11ySeverity::Warning, rule: "Missing Document Title", detail: "Give the document a descriptive title for screen readers and PDF export.".to_owned(), line_1based: 1 });
    }
    let mut low_contrast_reported = false;
    for st in attrs {
        if st.color != 0 && !low_contrast_reported {
            let fg = u32_rgb(st.color);
            let bg = if st.bg != 0 { u32_rgb(st.bg) } else { paper_rgb };
            let min_ratio = if st.size_pt >= 18 { 3.0 } else { 4.5 };
            let ratio = wcag_contrast(fg, bg);
            if ratio < min_ratio {
                issues.push(AccessibilityIssue { severity: A11ySeverity::Error, rule: "Low Text Contrast (WCAG AA)", detail: format!("Custom text color has contrast {ratio:.1}:1 against background (minimum {min_ratio:.1}:1)."), line_1based: 1 });
                low_contrast_reported = true;
            }
        }
    }
    let mut blank_run = 0usize;
    let mut has_heading = false;
    let mut prev_h_level = 0usize;
    let mut line_count = 0usize;
    for (idx, line) in text.lines().enumerate() {
        let ln = idx + 1;
        line_count += 1;
        let t = line.trim();
        if t.is_empty() {
            blank_run += 1;
            if blank_run == 3 {
                issues.push(AccessibilityIssue { severity: A11ySeverity::Warning, rule: "Repeated Blank Paragraphs", detail: format!("3+ empty lines near line {ln}; use Paragraph Spacing instead of Enter."), line_1based: ln });
            }
            continue;
        }
        blank_run = 0;
        let h_level = t.bytes().take_while(|&b| b == b'#').count();
        if h_level > 0 && h_level <= 6 && t.as_bytes().get(h_level) == Some(&b' ') {
            has_heading = true;
            if prev_h_level > 0 && h_level > prev_h_level + 1 {
                issues.push(AccessibilityIssue { severity: A11ySeverity::Warning, rule: "Skipped Heading Level", detail: format!("Jumped from H{prev_h_level} to H{h_level} at line {ln}."), line_1based: ln });
            }
            prev_h_level = h_level;
        }
        let mut alpha_cnt = 0usize;
        let mut all_upper = true;
        for c in t.chars() {
            if c.is_alphabetic() { alpha_cnt += 1; if !c.is_uppercase() { all_upper = false; } }
        }
        if alpha_cnt >= 28 && all_upper {
            issues.push(AccessibilityIssue { severity: A11ySeverity::Tip, rule: "Long All-Caps Passage", detail: format!("Line {ln} is all uppercase ({alpha_cnt} letters); sentence case reads faster."), line_1based: ln });
        }
        if (t.contains("https://") || t.contains("http://")) && !t.contains("](") {
            issues.push(AccessibilityIssue { severity: A11ySeverity::Tip, rule: "Bare URL", detail: format!("Line {ln} contains a raw URL; consider adding descriptive link text."), line_1based: ln });
        }
        if issues.len() >= 100 { break; }
    }
    if line_count >= 12 && !has_heading {
        issues.push(AccessibilityIssue { severity: A11ySeverity::Tip, rule: "No Headings Found", detail: "Long documents benefit from H1/H2 headings for Navigation Pane & TOC.".to_owned(), line_1based: 1 });
    }
    issues
}

// ============================================================================
// 10. Mail Merge Engine (CSV Recipients + «Field» Replacement + Batch Merge)
// ============================================================================

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailMergeTable {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl MailMergeTable {
    pub fn sample() -> Self {
        Self::from_csv("FirstName,LastName,Email,Company\nAlex,Rivera,alex@example.com,Helvetia Lab\nLina,Keller,lina@example.com,Zurich Studio\nMarco,Weber,marco@example.com,Alpine Audio")
    }

    pub fn from_csv(csv: &str) -> Self {
        let mut lines = csv.lines().filter(|l| !l.trim().is_empty());
        let Some(hdr_line) = lines.next() else { return Self::default(); };
        let headers = parse_csv_row(hdr_line);
        let mut rows = Vec::new();
        for line in lines {
            let mut row = parse_csv_row(line);
            row.resize(headers.len(), String::new());
            rows.push(row);
        }
        Self { headers, rows }
    }

    /// Evaluates Word Mail Merge `{{IF Field == "Value" THEN "TrueText" ELSE "FalseText"}}` rules
    /// plus `«Field»` and `{{Field}}` placeholders for record `record_idx`.
    pub fn render_record(&self, template: &str, record_idx: usize) -> String {
        let Some(row) = self.rows.get(record_idx) else { return template.to_owned(); };
        let mut out = eval_merge_if_rules(template, &self.headers, row);
        let mut tok = String::with_capacity(32);
        for (i, hdr) in self.headers.iter().enumerate() {
            let val = row.get(i).map(String::as_str).unwrap_or("");
            tok.clear(); tok.push('\u{00AB}'); tok.push_str(hdr); tok.push('\u{00BB}');
            if out.contains(tok.as_str()) { out = out.replace(tok.as_str(), val); }
            tok.clear(); tok.push_str("{{"); tok.push_str(hdr); tok.push_str("}}");
            if out.contains(tok.as_str()) { out = out.replace(tok.as_str(), val); }
        }
        out
    }

    pub fn filtered_indices(&self, filter_col: Option<usize>, filter_query: &str, sort_col: Option<usize>, ascending: bool) -> Vec<usize> {
        let q = filter_query.trim().to_ascii_lowercase();
        let mut idxs: Vec<usize> = (0..self.rows.len())
            .filter(|&ri| {
                if q.is_empty() { return true; }
                let row = &self.rows[ri];
                match filter_col {
                    Some(ci) => row.get(ci).is_some_and(|v| v.to_ascii_lowercase().contains(&q)),
                    None => row.iter().any(|v| v.to_ascii_lowercase().contains(&q)),
                }
            })
            .collect();
        if let Some(sc) = sort_col {
            idxs.sort_by(|&a, &b| {
                let va = self.rows[a].get(sc).map(String::as_str).unwrap_or("");
                let vb = self.rows[b].get(sc).map(String::as_str).unwrap_or("");
                let ord = cmp_ascii_icase(va, vb);
                if ascending { ord } else { ord.reverse() }
            });
        }
        idxs
    }

    pub fn merge_indices(&self, template: &str, indices: &[usize]) -> String {
        if indices.is_empty() { return template.to_owned(); }
        let mut out = String::with_capacity(template.len() * indices.len());
        for (k, &idx) in indices.iter().enumerate() {
            if k > 0 { out.push_str("\n\x0C\n"); }
            out.push_str(&self.render_record(template, idx));
        }
        out
    }

    pub fn merge_all(&self, template: &str) -> String {
        if self.rows.is_empty() { return template.to_owned(); }
        let mut out = String::with_capacity(template.len() * self.rows.len());
        for idx in 0..self.rows.len() {
            if idx > 0 { out.push_str("\n\x0C\n"); }
            out.push_str(&self.render_record(template, idx));
        }
        out
    }
}

fn eval_merge_if_rules(template: &str, headers: &[String], row: &[String]) -> String {
    if !template.contains("{{IF ") {
        return template.to_owned();
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(pos) = rest.find("{{IF ") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 5..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[pos..]);
            return out;
        };
        let expr = &after[..end];
        if let Some((cond_part, branches)) = expr.split_once(" THEN ") {
            let (t_branch, f_branch) = branches.split_once(" ELSE ").unwrap_or((branches, ""));
            let (lhs, op_ne, rhs) = if let Some((l, r)) = cond_part.split_once("!=") {
                (l.trim(), true, r.trim().trim_matches('"'))
            } else if let Some((l, r)) = cond_part.split_once("==") {
                (l.trim(), false, r.trim().trim_matches('"'))
            } else if let Some((l, r)) = cond_part.split_once('=') {
                (l.trim(), false, r.trim().trim_matches('"'))
            } else {
                (cond_part.trim(), false, "")
            };
            let val = headers
                .iter()
                .position(|h| h.eq_ignore_ascii_case(lhs))
                .and_then(|i| row.get(i))
                .map(String::as_str)
                .unwrap_or("");
            let matched = if rhs.is_empty() { !val.trim().is_empty() } else { val.trim().eq_ignore_ascii_case(rhs) };
            let cond_ok = if op_ne { !matched } else { matched };
            let chosen = if cond_ok { t_branch } else { f_branch }.trim().trim_matches('"');
            out.push_str(chosen);
        } else {
            out.push_str(&rest[pos..pos + 5 + end + 2]);
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn parse_csv_row(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') { cur.push('"'); chars.next(); }
                else { in_quotes = !in_quotes; }
            }
            ',' | ';' if !in_quotes => { cells.push(cur.trim().to_owned()); cur.clear(); }
            _ => cur.push(ch),
        }
    }
    cells.push(cur.trim().to_owned());
    cells
}

// ============================================================================
// 11. Native Multi-Page Vector PDF 1.4 Exporter (With REAL Raster Image XObjects,
//     Rasterized LaTeX Equations, Vector Charts, Bold/Italic/Color Runs & Columns!)
// ============================================================================

/// Encodes UTF-8 text into PDF WinAnsiEncoding (`Windows-1252`) string literal bytes, preserving
/// German (`äöüÄÖÜß`), French (`éèêëàâçîïôùûœ`), typographic dashes/quotes (`—–“”‘’…•€©®™`).
fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        let b: Option<u8> = match ch {
            '(' => { out.push_str("\\("); continue; }
            ')' => { out.push_str("\\)"); continue; }
            '\\' => { out.push_str("\\\\"); continue; }
            c if c.is_ascii() && (c as u32) >= 32 => { out.push(c); continue; }
            '\u{20AC}' => Some(0x80), // €
            '\u{2026}' => Some(0x85), // …
            '\u{2018}' => Some(0x91), // ‘
            '\u{2019}' => Some(0x92), // ’
            '\u{201C}' => Some(0x93), // “
            '\u{201D}' => Some(0x94), // ”
            '\u{2022}' => Some(0x95), // •
            '\u{2013}' => Some(0x96), // –
            '\u{2014}' => Some(0x97), // —
            '\u{2122}' => Some(0x99), // ™
            '\u{0152}' => Some(0x8C), // Œ
            '\u{0153}' => Some(0x9C), // œ
            c if (c as u32) >= 0xA0 && (c as u32) <= 0xFF => Some(c as u8), // Latin-1: äöüÄÖÜßéèêàç©®§°±
            _ => Some(b' '),
        };
        if let Some(byte) = b {
            let _ = write!(out, "\\{:03o}", byte);
        }
    }
    out
}

struct PdfImageXObj {
    name: String,
    width: u32,
    height: u32,
    compressed_rgb: Vec<u8>,
}

fn decode_rgb_for_pdf(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 { return None; }
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for px in img.pixels() {
        let a = px[3] as f32 / 255.0;
        let inv = 1.0 - a;
        rgb.push((px[0] as f32 * a + 255.0 * inv).round() as u8);
        rgb.push((px[1] as f32 * a + 255.0 * inv).round() as u8);
        rgb.push((px[2] as f32 * a + 255.0 * inv).round() as u8);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&rgb).ok()?;
    let compressed = enc.finish().ok()?;
    Some((w, h, compressed))
}

/// Generates a standards-compliant multi-page PDF 1.4 with WinAnsiEncoding (DE/FR/EN),
/// real mid-line mixed per-run styling (Bold/Italic/Underline/Color), page-bottom footnotes,
/// embedded RGB image XObjects, rasterized LaTeX equations, vector charts, tables & columns.
pub fn export_text_document_pdf(
    title: &str,
    text: &str,
    meta: &FlowMeta,
    setup: &PageSetup,
    word_data: &WordDocumentData,
    assets: &NotebookAssets,
) -> Vec<u8> {
    let (w_mm, h_mm) = setup.paper_mm();
    let pt = |mm: f32| mm * 72.0 / 25.4;
    let pw = pt(w_mm);
    let ph = pt(h_mm);
    let mg = setup.safe_margins_mm();
    let (m_top, m_right, m_bot, m_left) = (pt(mg[0]), pt(mg[1]), pt(mg[2]), pt(mg[3]));
    let col_cnt = setup.columns() as usize;
    let col_gap = 18.0_f32;
    let body_w = (pw - m_left - m_right).max(120.0);
    let col_w = ((body_w - col_gap * (col_cnt.saturating_sub(1) as f32)) / col_cnt as f32).max(90.0);
    let font_pt = f32::from(meta.default_size_pt.clamp(8, 24));
    let lead_pt = (font_pt * 1.28 * meta.line_spacing.clamp(1.0, 2.4)).max(11.0);

    let fn_defs = collect_footnote_defs(&word_data.blocks);
    let mut images: Vec<PdfImageXObj> = Vec::new();
    let mut pages_ops: Vec<String> = vec![String::with_capacity(2048)];
    let mut page_fns: Vec<Vec<(String, String)>> = vec![Vec::new()];
    let mut cur_col = 0usize;
    let mut y = ph - m_top - font_pt;

    let advance_slot = |pages: &mut Vec<String>, pfns: &mut Vec<Vec<(String, String)>>, cur_col: &mut usize, y: &mut f32, need_h: f32| {
        let fn_reserve = pfns.last().map_or(0.0, |v| if v.is_empty() { 0.0 } else { 18.0 + v.len() as f32 * 12.0 });
        if *y - need_h < m_bot + 10.0 + fn_reserve {
            if *cur_col + 1 < col_cnt {
                *cur_col += 1;
                *y = ph - m_top - font_pt;
            } else {
                pages.push(String::with_capacity(2048));
                pfns.push(Vec::new());
                *cur_col = 0;
                *y = ph - m_top - font_pt;
            }
        }
    };

    let emit_para = |pages: &mut Vec<String>, pfns: &mut Vec<Vec<(String, String)>>, cur_col: &mut usize, y: &mut f32, raw: &str, runs: &[(u32, CharStyle)], pp: &ParaProps| {
        if pp.page_break_before && pages.last().is_some_and(|p| !p.is_empty()) {
            pages.push(String::with_capacity(2048));
            pfns.push(Vec::new());
            *cur_col = 0;
            *y = ph - m_top - font_pt;
        }
        // Track footnote references on the current page
        if !fn_defs.is_empty() && !raw.trim_start().starts_with("[^") {
            let mut rest = raw;
            while let Some(pos) = rest.find("[^") {
                let after = &rest[pos + 2..];
                if let Some(end) = after.find(']') {
                    let fid = after[..end].trim();
                    if let Some(fbody) = fn_defs.get(fid)
                        && let Some(slot) = pfns.last_mut()
                        && !slot.iter().any(|(id, _)| id == fid)
                    {
                        slot.push((fid.to_owned(), fbody.clone()));
                    }
                    rest = &after[end + 1..];
                } else {
                    break;
                }
            }
        }

        *y -= pp.space_before_pt.clamp(0.0, 48.0);
        let indent_l = pt(pp.indent_left_mm.clamp(0.0, 50.0));
        let indent_r = pt(pp.indent_right_mm.clamp(0.0, 50.0));
        let eff_w = (col_w - indent_l - indent_r).max(60.0);

        let trimmed = raw.trim_start();
        let (content, strip_chars, sz, force_bold) = if pp.heading_level == 1 || trimmed.starts_with("# ") {
            let c = trimmed.strip_prefix("# ").unwrap_or(trimmed);
            (c, char_len(raw).saturating_sub(char_len(c)), (font_pt + 7.0).min(24.0), true)
        } else if pp.heading_level == 2 || trimmed.starts_with("## ") {
            let c = trimmed.strip_prefix("## ").unwrap_or(trimmed);
            (c, char_len(raw).saturating_sub(char_len(c)), (font_pt + 4.0).min(20.0), true)
        } else if pp.heading_level == 3 || trimmed.starts_with("### ") {
            let c = trimmed.strip_prefix("### ").unwrap_or(trimmed);
            (c, char_len(raw).saturating_sub(char_len(c)), (font_pt + 2.0).min(17.0), true)
        } else if pp.heading_level == 4 {
            (trimmed, char_len(raw).saturating_sub(char_len(trimmed)), (font_pt + 11.0).min(28.0), true)
        } else {
            (raw, 0, font_pt, false)
        };

        let leader = pp.tab_stops.first().map(|t| t.leader.glyph()).unwrap_or("    ");
        let full_attrs = decode_runs(runs, char_len(raw));
        let step_h = (sz * 1.28 * meta.line_spacing.clamp(1.0, 2.4)).max(lead_pt);
        if content.trim().is_empty() {
            advance_slot(pages, pfns, cur_col, y, step_h);
            *y -= step_h;
            return;
        }

        // Build styled words so bold/italic/color/underline switch cleanly mid-line!
        let mut styled_words: Vec<(String, CharStyle)> = Vec::new();
        let mut cur_word = String::new();
        let mut cur_style = CharStyle::default();
        for (ci, ch) in content.chars().enumerate() {
            let st = full_attrs.get(strip_chars + ci).copied().unwrap_or_default();
            if ch == '\t' {
                if !cur_word.is_empty() {
                    styled_words.push((std::mem::take(&mut cur_word), cur_style));
                }
                styled_words.push((leader.to_owned(), st));
            } else if ch.is_whitespace() {
                if !cur_word.is_empty() {
                    styled_words.push((std::mem::take(&mut cur_word), cur_style));
                }
            } else {
                if cur_word.is_empty() { cur_style = st; }
                cur_word.push(ch);
            }
        }
        if !cur_word.is_empty() {
            styled_words.push((cur_word, cur_style));
        }

        let align = pp.align.unwrap_or(meta.align);
        let cpl = ((eff_w / (sz * 0.52)).floor() as usize).clamp(16, 160);
        let mut lines: Vec<Vec<(String, CharStyle)>> = vec![Vec::new()];
        let mut line_chars = 0usize;
        for (w, st) in styled_words {
            let wl = w.chars().count();
            if line_chars > 0 && line_chars + 1 + wl > cpl {
                lines.push(Vec::new());
                line_chars = 0;
            }
            if line_chars > 0 { line_chars += 1; }
            line_chars += wl;
            if let Some(cur_line) = lines.last_mut() { cur_line.push((w, st)); }
        }

        for line_words in lines {
            advance_slot(pages, pfns, cur_col, y, step_h);
            let x_col = m_left + (*cur_col as f32) * (col_w + col_gap) + indent_l;
            let total_chars: usize = line_words.iter().map(|(w, _)| w.chars().count()).sum::<usize>() + line_words.len().saturating_sub(1);
            let est_w = (total_chars as f32) * sz * 0.50;
            let mut x = match align {
                1 => x_col + ((eff_w - est_w) * 0.5).max(0.0),
                2 => x_col + (eff_w - est_w).max(0.0),
                _ => x_col,
            };
            let Some(st_ops) = pages.last_mut() else { return };
            if pp.quote_bar {
                let _ = writeln!(st_ops, "q 0.35 0.50 0.78 RG 2 w {:.2} {:.2} m {:.2} {:.2} l S Q", x_col - 6.0, *y - 2.0, x_col - 6.0, *y + sz);
            }
            // Merge adjacent words with identical style into one PDF BT..ET segment
            let mut wi = 0usize;
            while wi < line_words.len() {
                let run_st = line_words[wi].1;
                let mut seg = String::new();
                while wi < line_words.len() && line_words[wi].1 == run_st {
                    if !seg.is_empty() { seg.push(' '); }
                    seg.push_str(&line_words[wi].0);
                    wi += 1;
                }
                if wi < line_words.len() { seg.push(' '); }
                let run_sz = if run_st.size_pt > 0 { f32::from(run_st.size_pt.clamp(7, 36)) } else { sz };
                let fkey = match (force_bold || run_st.has(BOLD), run_st.has(ITALIC)) {
                    (true, true) => "/F4",
                    (true, false) => "/F2",
                    (false, true) => "/F3",
                    (false, false) => "/F1",
                };
                let (cr, cg, cb) = if run_st.color != 0 {
                    let c = u32_rgb(run_st.color);
                    (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0)
                } else {
                    (0.1, 0.1, 0.12)
                };
                let seg_w = (seg.chars().count() as f32) * run_sz * 0.50;
                if run_st.bg != 0 {
                    let bg = u32_rgb(run_st.bg);
                    let _ = writeln!(st_ops, "q {:.3} {:.3} {:.3} rg {:.2} {:.2} {:.2} {:.2} re f Q", bg[0] as f32 / 255.0, bg[1] as f32 / 255.0, bg[2] as f32 / 255.0, x, *y - 2.0, seg_w, run_sz + 3.0);
                }
                let _ = writeln!(st_ops, "q {cr:.3} {cg:.3} {cb:.3} rg BT {fkey} {run_sz:.1} Tf {:.2} {:.2} Td ({}) Tj ET Q", x, *y, pdf_escape(&seg));
                if run_st.has(UNDERLINE) {
                    let _ = writeln!(st_ops, "q {cr:.3} {cg:.3} {cb:.3} RG 0.7 w {:.2} {:.2} m {:.2} {:.2} l S Q", x, *y - 1.5, x + seg_w, *y - 1.5);
                }
                if run_st.has(STRIKE) {
                    let _ = writeln!(st_ops, "q {cr:.3} {cg:.3} {cb:.3} RG 0.7 w {:.2} {:.2} m {:.2} {:.2} l S Q", x, *y + run_sz * 0.32, x + seg_w, *y + run_sz * 0.32);
                }
                x += seg_w;
            }
            *y -= step_h;
        }
        *y -= pp.space_after_pt.unwrap_or(setup.para_after_pt).clamp(0.0, 36.0) * 0.5;
    };

    let emit_table = |pages: &mut Vec<String>, pfns: &mut Vec<Vec<(String, String)>>, cur_col: &mut usize, y: &mut f32, tbl: &DocTable| {
        let row_h = (font_pt + 8.0).max(18.0);
        let cols = tbl.col_count().max(1);
        let w_sum: f32 = if tbl.col_weights.len() == cols { tbl.col_weights.iter().sum::<f32>().max(0.1) } else { cols as f32 };
        if !tbl.caption.trim().is_empty() {
            emit_para(pages, pfns, cur_col, y, &tbl.caption, &[], &ParaProps { heading_level: 3, ..Default::default() });
        }
        for (ri, _row) in tbl.rows.iter().enumerate() {
            advance_slot(pages, pfns, cur_col, y, row_h);
            let x0 = m_left + (*cur_col as f32) * (col_w + col_gap);
            let Some(st) = pages.last_mut() else { return };
            if ri == 0 && tbl.header_row {
                let _ = writeln!(st, "q 0.93 0.94 0.96 rg {:.2} {:.2} {:.2} {:.2} re f Q", x0, *y - 4.0, col_w, row_h);
            }
            let _ = writeln!(st, "q 0.75 0.75 0.78 RG 0.6 w {:.2} {:.2} {:.2} {:.2} re S Q", x0, *y - 4.0, col_w, row_h);
            let mut cx = x0;
            for ci in 0..cols {
                let span = tbl.span_at(ri, ci);
                let rspan = tbl.row_span_at(ri, ci);
                let cw = col_w * (tbl.col_weights.get(ci).copied().unwrap_or(1.0) / w_sum);
                if span == 0 || rspan == 0 { cx += cw; continue; }
                let val = tbl.display_cell(ri, ci);
                let fkey = if ri == 0 && tbl.header_row { "/F2" } else { "/F1" };
                let _ = writeln!(st, "BT {fkey} {:.1} Tf {:.2} {:.2} Td ({}) Tj ET", (font_pt - 1.0).max(8.5), cx + 4.0, *y + 1.0, pdf_escape(&val));
                cx += cw;
            }
            *y -= row_h;
        }
        *y -= 8.0;
    };

    let emit_chart = |pages: &mut Vec<String>, pfns: &mut Vec<Vec<(String, String)>>, cur_col: &mut usize, y: &mut f32, ch: &DocChart| {
        let ch_h = 128.0_f32;
        advance_slot(pages, pfns, cur_col, y, ch_h + 24.0);
        let x0 = m_left + (*cur_col as f32) * (col_w + col_gap);
        let top_y = *y;
        let Some(st) = pages.last_mut() else { return };
        let _ = writeln!(st, "q 0.1 0.1 0.12 rg BT /F2 11 Tf {:.2} {:.2} Td ({}) Tj ET Q", x0, top_y, pdf_escape(&ch.title));
        let box_bot = top_y - ch_h;
        let _ = writeln!(st, "q 0.97 0.97 0.98 rg {:.2} {:.2} {:.2} {:.2} re f 0.82 0.82 0.85 RG 0.6 w {:.2} {:.2} {:.2} {:.2} re S Q", x0, box_bot, col_w, ch_h - 16.0, x0, box_bot, col_w, ch_h - 16.0);
        let max_v = ch.values.iter().copied().fold(1.0_f64, f64::max).max(1e-6);
        let n = ch.values.len().max(1);
        let slot_w = (col_w - 24.0) / n as f32;
        for (i, &val) in ch.values.iter().enumerate() {
            let frac = (val.max(0.0) / max_v) as f32;
            let bh = frac * (ch_h - 46.0);
            let bx = x0 + 12.0 + i as f32 * slot_w + slot_w * 0.18;
            let bw = (slot_w * 0.64).max(6.0);
            let _ = writeln!(st, "q 0.18 0.44 0.82 rg {:.2} {:.2} {:.2} {:.2} re f Q", bx, box_bot + 16.0, bw, bh);
            if let Some(cat) = ch.categories.get(i) {
                let _ = writeln!(st, "q 0.35 0.35 0.4 rg BT /F1 8 Tf {:.2} {:.2} Td ({}) Tj ET Q", bx, box_bot + 5.0, pdf_escape(cat));
            }
        }
        *y = box_bot - 14.0;
    };

    let mut place_image_bytes = |pages: &mut Vec<String>, pfns: &mut Vec<Vec<(String, String)>>, cur_col: &mut usize, y: &mut f32, bytes: &[u8], max_w: f32, max_h: f32, caption: &str| {
        if let Some((iw, ih, comp)) = decode_rgb_for_pdf(bytes) {
            let idx = images.len() + 1;
            let name = format!("Im{idx}");
            let scale = (max_w / iw as f32).min(max_h / ih as f32).min(1.0);
            let dw = (iw as f32 * scale).max(24.0);
            let dh = (ih as f32 * scale).max(16.0);
            advance_slot(pages, pfns, cur_col, y, dh + 24.0);
            let x0 = m_left + (*cur_col as f32) * (col_w + col_gap) + ((col_w - dw) * 0.5).max(0.0);
            let by = *y - dh;
            let Some(st) = pages.last_mut() else { return };
            let _ = writeln!(st, "q {dw:.2} 0 0 {dh:.2} {x0:.2} {by:.2} cm /{name} Do Q");
            images.push(PdfImageXObj { name, width: iw, height: ih, compressed_rgb: comp });
            *y = by - 12.0;
            if !caption.trim().is_empty() {
                emit_para(pages, pfns, cur_col, y, caption, &[], &ParaProps { align: Some(1), ..Default::default() });
            }
        }
    };

    if !word_data.blocks.is_empty() {
        for blk in &word_data.blocks {
            match blk {
                DocBlock::Paragraph { text: pt_str, runs, props, .. } => {
                    emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, pt_str, runs, props);
                }
                DocBlock::Table(tbl) => emit_table(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, tbl),
                DocBlock::Image { asset_key, width_pct, caption, .. } => {
                    if let Some(arc_bytes) = assets.files.get(asset_key) {
                        place_image_bytes(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, arc_bytes, col_w * width_pct.clamp(0.25, 1.0), 320.0, caption);
                    } else if !caption.trim().is_empty() {
                        emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, caption, &[], &ParaProps { align: Some(1), ..Default::default() });
                    }
                }
                DocBlock::Equation { latex, caption, .. } => {
                    let ink_col = crate::model::ink::RgbaColor::rgb(26, 28, 34);
                    if let Ok((png, _, _)) = crate::engine::latex_svg::rasterize_latex_to_png(latex, ink_col, 1.4) {
                        place_image_bytes(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, &png, col_w * 0.78, 96.0, caption);
                    } else {
                        emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, &format!("Equation: {latex}"), &[], &ParaProps { align: Some(1), quote_bar: true, ..Default::default() });
                    }
                }
                DocBlock::Chart(ch) => emit_chart(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, ch),
                DocBlock::SmartArt(sa) => {
                    let line = format!("{}: {}", sa.title, sa.nodes.join(" -> "));
                    emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, &line, &[], &ParaProps { align: Some(1), quote_bar: true, ..Default::default() });
                }
                DocBlock::WordArt(wa) => {
                    emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, &wa.text, &[], &ParaProps { align: Some(1), heading_level: 4, ..Default::default() });
                }
                DocBlock::FormControl(fc) => {
                    let line = match &fc.kind {
                        FormControlKind::Checkbox { checked } => format!("[{}] {}", if *checked { "x" } else { " " }, fc.label),
                        FormControlKind::Dropdown { options, selected } => format!("{}: {}", fc.label, options.get(*selected).map(String::as_str).unwrap_or("")),
                        FormControlKind::DatePicker { iso_date } => format!("{}: {iso_date}", fc.label),
                        FormControlKind::TextField { value, placeholder } => format!("{}: {}", fc.label, if value.is_empty() { placeholder } else { value }),
                    };
                    emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, &line, &[], &ParaProps::default());
                }
                DocBlock::PageBreak { .. } | DocBlock::SectionBreak { next_page: true, .. } => {
                    pages_ops.push(String::with_capacity(2048));
                    page_fns.push(Vec::new());
                    cur_col = 0;
                    y = ph - m_top - font_pt;
                }
                DocBlock::SectionBreak { next_page: false, .. } => {}
            }
        }
    } else {
        for (pi, raw_line) in text.split('\n').enumerate() {
            if raw_line.contains('\x0C') || raw_line.trim() == "────────────────────────────────────────" {
                pages_ops.push(String::with_capacity(2048));
                page_fns.push(Vec::new());
                cur_col = 0;
                y = ph - m_top - font_pt;
                continue;
            }
            let pp = word_data.para_props.get(&pi).cloned().unwrap_or_default();
            emit_para(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, raw_line, &[], &pp);
        }
        for tbl in &word_data.tables {
            emit_table(&mut pages_ops, &mut page_fns, &mut cur_col, &mut y, tbl);
        }
    }

    let total_pages = pages_ops.len().max(1);
    let today = chrono::Local::now().format("%-d %B %Y").to_string();
    let first_img_obj = 7usize;
    let first_page_obj = first_img_obj + images.len();

    let mut xobj_res = String::new();
    for (idx, im) in images.iter().enumerate() {
        let _ = write!(xobj_res, "/{} {} 0 R ", im.name, first_img_obj + idx);
    }
    let xobj_dict = if xobj_res.is_empty() { String::new() } else { format!(" /XObject << {xobj_res}>>") };

    let mut pdf = Vec::with_capacity(16384);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets: Vec<usize> = vec![0];

    let push_text_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, num: usize, body: &str| {
        offsets.push(pdf.len());
        let _ = write!(&mut VecWriter(pdf), "{num} 0 obj\n{body}\nendobj\n");
    };

    push_text_obj(&mut pdf, &mut offsets, 1, "<< /Type /Catalog /Pages 2 0 R >>");
    let kid_refs: Vec<String> = (0..total_pages).map(|pi| format!("{} 0 R", first_page_obj + pi * 2)).collect();
    push_text_obj(&mut pdf, &mut offsets, 2, &format!("<< /Type /Pages /Count {total_pages} /Kids [{}] >>", kid_refs.join(" ")));
    push_text_obj(&mut pdf, &mut offsets, 3, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    push_text_obj(&mut pdf, &mut offsets, 4, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
    push_text_obj(&mut pdf, &mut offsets, 5, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique /Encoding /WinAnsiEncoding >>");
    push_text_obj(&mut pdf, &mut offsets, 6, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-BoldOblique /Encoding /WinAnsiEncoding >>");

    for (idx, im) in images.iter().enumerate() {
        let num = first_img_obj + idx;
        offsets.push(pdf.len());
        let hdr = format!(
            "{num} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            im.width, im.height, im.compressed_rgb.len()
        );
        pdf.extend_from_slice(hdr.as_bytes());
        pdf.extend_from_slice(&im.compressed_rgb);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }

    for (pi, body_ops) in pages_ops.iter().enumerate() {
        let page_num = first_page_obj + pi * 2;
        let cont_num = page_num + 1;
        push_text_obj(
            &mut pdf,
            &mut offsets,
            page_num,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >>{xobj_dict} >> /Contents {cont_num} 0 R >>"
            ),
        );
        let mut st = String::with_capacity(body_ops.len() + 512);
        if setup.page_border > 0 {
            let lw = if setup.page_border == 2 { 1.8 } else { 0.8 };
            let _ = writeln!(st, "q 0.45 0.45 0.45 RG {lw} w 24 24 {:.2} {:.2} re S Q", pw - 48.0, ph - 48.0);
        }
        if !setup.watermark.trim().is_empty() {
            let _ = writeln!(st, "q 0.88 0.88 0.88 rg BT /F2 48 Tf {:.2} {:.2} Td ({}) Tj ET Q", pw * 0.22, ph * 0.48, pdf_escape(setup.watermark.trim()));
        }
        let hdr_tmpl = setup.header_for_page(pi + 1);
        if !hdr_tmpl.trim().is_empty() {
            let hdr = PageSetup::expand(hdr_tmpl, pi + 1, total_pages, title, &today);
            let _ = writeln!(st, "q 0.45 0.45 0.45 rg BT /F1 9 Tf {:.2} {:.2} Td ({}) Tj ET Q", m_left, ph - m_top * 0.55, pdf_escape(&hdr));
        }
        let ftr_tmpl = setup.footer_for_page(pi + 1);
        if !ftr_tmpl.trim().is_empty() {
            let ftr = PageSetup::expand(ftr_tmpl, pi + 1, total_pages, title, &today);
            let _ = writeln!(st, "q 0.45 0.45 0.45 rg BT /F1 9 Tf {:.2} {:.2} Td ({}) Tj ET Q", m_left, m_bot * 0.45, pdf_escape(&ftr));
        }
        // Page-bottom footnotes rendered above the footer margin
        if let Some(fns) = page_fns.get(pi) && !fns.is_empty() {
            let mut fy = m_bot + (fns.len() as f32) * 11.5 + 8.0;
            let _ = writeln!(st, "q 0.55 0.55 0.58 RG 0.6 w {:.2} {:.2} m {:.2} {:.2} l S Q", m_left, fy + 6.0, m_left + body_w * 0.35, fy + 6.0);
            for (fid, fbody) in fns {
                let _ = writeln!(st, "q 0.25 0.25 0.28 rg BT /F1 8.5 Tf {:.2} {:.2} Td ({}. {}) Tj ET Q", m_left, fy - 4.0, pdf_escape(fid), pdf_escape(fbody));
                fy -= 11.5;
            }
        }
        st.push_str(body_ops);
        push_text_obj(&mut pdf, &mut offsets, cont_num, &format!("<< /Length {} >>\nstream\n{}endstream", st.len(), st));
    }

    let xref_pos = pdf.len();
    let total_objs = offsets.len();
    let mut tail = format!("xref\n0 {total_objs}\n0000000000 65535 f \n");
    for &off in &offsets[1..] { let _ = writeln!(tail, "{off:010} 00000 n "); }
    let _ = write!(tail, "trailer\n<< /Size {total_objs} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n");
    pdf.extend_from_slice(tail.as_bytes());
    pdf
}

struct VecWriter<'a>(&'a mut Vec<u8>);
impl std::fmt::Write for VecWriter<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.extend_from_slice(s.as_bytes());
        Ok(())
    }
}

// ============================================================================
// 12. OpenDocument Text (`.odt`) Exporter (ODF 1.2 Pure Rust)
// ============================================================================

pub fn export_odt(title: &str, text: &str, word_data: &WordDocumentData) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // ODF spec requires `mimetype` as the first uncompressed entry
    zip.start_file("mimetype", stored).map_err(|e| e.to_string())?;
    zip.write_all(b"application/vnd.oasis.opendocument.text").map_err(|e| e.to_string())?;

    let mut body = String::with_capacity(4096);
    if !word_data.blocks.is_empty() {
        for blk in &word_data.blocks {
            match blk {
                DocBlock::Paragraph { text: pt, props, .. } => {
                    let hl = blk.heading_level();
                    if hl > 0 && hl <= 3 {
                        let clean = pt.trim_start_matches('#').trim_start();
                        let _ = write!(body, "<text:h text:outline-level=\"{hl}\">{}</text:h>", xml_esc_math(clean));
                    } else {
                        let st = if props.quote_bar { " text:style-name=\"Quotations\"" } else { "" };
                        let _ = write!(body, "<text:p{st}>{}</text:p>", xml_esc_math(pt));
                    }
                }
                DocBlock::Table(tbl) => {
                    let cols = tbl.col_count().max(1);
                    body.push_str("<table:table>");
                    let _ = write!(body, "<table:table-column table:number-columns-repeated=\"{cols}\"/>");
                    for (ri, row) in tbl.rows.iter().enumerate() {
                        body.push_str("<table:table-row>");
                        for ci in 0..row.len() {
                            if tbl.span_at(ri, ci) == 0 || tbl.row_span_at(ri, ci) == 0 { continue; }
                            let val = tbl.display_cell(ri, ci);
                            let _ = write!(body, "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>", xml_esc_math(&val));
                        }
                        body.push_str("</table:table-row>");
                    }
                    body.push_str("</table:table>");
                }
                DocBlock::Equation { latex, .. } => {
                    let _ = write!(body, "<text:p>Equation: {}</text:p>", xml_esc_math(latex));
                }
                DocBlock::Image { caption, .. } => {
                    let _ = write!(body, "<text:p>[Image: {}]</text:p>", xml_esc_math(caption));
                }
                DocBlock::Chart(ch) => {
                    let _ = write!(body, "<text:p>[Chart: {}]</text:p>", xml_esc_math(&ch.title));
                }
                DocBlock::SmartArt(sa) => {
                    let _ = write!(body, "<text:p>{}: {}</text:p>", xml_esc_math(&sa.title), xml_esc_math(&sa.nodes.join(" → ")));
                }
                DocBlock::WordArt(wa) => {
                    let _ = write!(body, "<text:h text:outline-level=\"1\">{}</text:h>", xml_esc_math(&wa.text));
                }
                DocBlock::FormControl(fc) => {
                    let _ = write!(body, "<text:p>[Field: {}]</text:p>", xml_esc_math(&fc.label));
                }
                DocBlock::PageBreak { .. } | DocBlock::SectionBreak { next_page: true, .. } => {
                    body.push_str("<text:p text:style-name=\"PageBreak\"/>");
                }
                DocBlock::SectionBreak { next_page: false, .. } => {}
            }
        }
    } else {
        for line in text.lines() {
            let _ = write!(body, "<text:p>{}</text:p>", xml_esc_math(line));
        }
    }

    let content_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
         xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
         xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
         xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" \
         xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" office:version=\"1.2\">\
         <office:automatic-styles><style:style style:name=\"PageBreak\" style:family=\"paragraph\"><style:paragraph-properties fo:break-before=\"page\"/></style:style></office:automatic-styles>\
         <office:body><office:text>{body}</office:text></office:body></office:document-content>"
    );
    let meta_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <office:document-meta xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" office:version=\"1.2\">\
         <office:meta><dc:title>{}</dc:title></office:meta></office:document-meta>",
        xml_esc_math(title)
    );
    let manifest_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
        <manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.2\">\
        <manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/>\
        <manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\"/>\
        <manifest:file-entry manifest:full-path=\"meta.xml\" manifest:media-type=\"text/xml\"/>\
        </manifest:manifest>";

    for (name, xml) in [("content.xml", content_xml.as_str()), ("meta.xml", meta_xml.as_str()), ("META-INF/manifest.xml", manifest_xml)] {
        zip.start_file(name, deflated).map_err(|e| e.to_string())?;
        zip.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Pure-Rust OpenDocument Text (`.odt`) importer reading `<text:h>`, `<text:p>`, and `<table:table>`
/// directly into unified `WordDocumentData.blocks` + `flow_text`.
pub fn import_odt(bytes: &[u8]) -> Result<(String, WordDocumentData), String> {
    use std::io::Read as _;
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Invalid ODT archive: {e}"))?;
    let mut content_xml = String::new();
    zip.by_name("content.xml")
        .map_err(|_| "ODT archive missing content.xml".to_owned())?
        .take(32 * 1024 * 1024)
        .read_to_string(&mut content_xml)
        .map_err(|e| e.to_string())?;
    let doc = roxmltree::Document::parse(&content_xml).map_err(|e| format!("ODT XML error: {e}"))?;
    let mut wd = WordDocumentData::default();
    if let Some(body_text) = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "text") {
        for child in body_text.children().filter(|n| n.is_element()) {
            match child.tag_name().name() {
                "h" => {
                    let lvl = child.attributes().find(|a| a.name() == "outline-level").and_then(|a| a.value().parse::<u8>().ok()).unwrap_or(1).clamp(1, 3);
                    let txt: String = child.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
                    let id = wd.alloc_id();
                    wd.blocks.push(DocBlock::Paragraph {
                        id,
                        text: txt,
                        runs: Vec::new(),
                        props: ParaProps { heading_level: lvl, ..Default::default() },
                    });
                }
                "p" => {
                    let is_pb = child.attributes().any(|a| a.name() == "style-name" && a.value() == "PageBreak");
                    let txt: String = child.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
                    if is_pb && txt.trim().is_empty() {
                        let id = wd.alloc_id();
                        wd.blocks.push(DocBlock::PageBreak { id });
                    } else {
                        let id = wd.alloc_id();
                        wd.blocks.push(DocBlock::Paragraph { id, text: txt, runs: Vec::new(), props: ParaProps::default() });
                    }
                }
                "table" => {
                    let mut rows_out: Vec<Vec<String>> = Vec::new();
                    for tr in child.children().filter(|n| n.is_element() && n.tag_name().name() == "table-row") {
                        let mut r = Vec::new();
                        for tc in tr.children().filter(|n| n.is_element() && n.tag_name().name() == "table-cell") {
                            let cell_txt: String = tc.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect();
                            r.push(cell_txt);
                        }
                        if !r.is_empty() { rows_out.push(r); }
                    }
                    if !rows_out.is_empty() {
                        let cols = rows_out.iter().map(Vec::len).max().unwrap_or(1).clamp(1, 12);
                        for r in &mut rows_out { r.resize(cols, String::new()); }
                        let tid = wd.alloc_id();
                        let mut tbl = DocTable::new(tid, rows_out.len(), cols);
                        tbl.rows = rows_out;
                        tbl.ensure_grid_invariants();
                        wd.blocks.push(DocBlock::Table(tbl));
                    }
                }
                _ => {}
            }
        }
    }
    if wd.blocks.is_empty() {
        let id = wd.alloc_id();
        wd.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
    }
    let flat = wd.flatten_blocks_to_flow();
    Ok((flat, wd))
}

// ============================================================================
// 12b. Multi-Level Hierarchical Lists, Cross-References, Table of Authorities & Envelopes
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListScheme {
    #[default]
    Decimal,
    Hierarchical, // 1.1., 1.1.1.
    LowerAlpha,   // a., b., c.
    LowerRoman,   // i., ii., iii.
}

impl ListScheme {
    pub const ALL: [Self; 4] = [Self::Decimal, Self::Hierarchical, Self::LowerAlpha, Self::LowerRoman];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Decimal => "1. 2. 3.", Self::Hierarchical => "1.1.1.", Self::LowerAlpha => "a. b. c.", Self::LowerRoman => "i. ii. iii." }
    }
}

pub fn to_lower_roman(mut n: usize) -> String {
    let table = [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut out = String::new();
    for &(v, sym) in &table {
        while n >= v { out.push_str(sym); n -= v; }
    }
    out
}

/// Computes the next list prefix when pressing Enter or clicking Numbered List on block `prev_text`.
pub fn next_list_marker(prev_text: &str, indent_mm: f32, scheme: ListScheme) -> Option<String> {
    let t = prev_text.trim_start();
    if t.starts_with("• ") || t.starts_with("◦ ") || t.starts_with("▪ ") {
        let depth = (indent_mm / 10.0).round() as usize;
        return Some(match depth % 3 { 0 => "• ", 1 => "◦ ", _ => "▪ " }.to_owned());
    }
    if t.starts_with("[ ] ") || t.starts_with("[x] ") {
        return Some("[ ] ".to_owned());
    }
    // Match `1. `, `1.1. `, `a. `, `i. `
    if let Some((head, _)) = t.split_once(". ") {
        if head.chars().all(|c| c.is_ascii_digit() || c == '.') && !head.is_empty() {
            if let Some((prefix, last)) = head.rsplit_once('.')
                && let Ok(n) = last.parse::<usize>()
            {
                return Some(format!("{prefix}.{}. ", n + 1));
            }
            if let Ok(n) = head.parse::<usize>() {
                let depth = (indent_mm / 10.0).round() as usize;
                if scheme == ListScheme::Hierarchical && depth > 0 {
                    return Some(format!("{n}.1. "));
                }
                return Some(format!("{}. ", n + 1));
            }
        }
        if head.len() == 1 && head.as_bytes()[0].is_ascii_lowercase() {
            let next_c = ((head.as_bytes()[0] - b'a' + 1) % 26 + b'a') as char;
            return Some(format!("{next_c}. "));
        }
        if head.chars().all(|c| matches!(c, 'i' | 'v' | 'x' | 'l' | 'c')) && !head.is_empty() {
            // Count roman value simply for i..xxx
            let mut val = 0usize;
            for ch in head.chars() {
                val += match ch { 'i' => 1, 'v' => 5, 'x' => 10, 'l' => 50, _ => 100 };
            }
            return Some(format!("{}. ", to_lower_roman(val + 1)));
        }
    }
    None
}

pub fn format_list_marker(index_1based: usize, indent_mm: f32, scheme: ListScheme) -> String {
    let depth = (indent_mm / 10.0).round() as usize;
    match scheme {
        ListScheme::Decimal => format!("{index_1based}. "),
        ListScheme::Hierarchical => {
            if depth == 0 { format!("{index_1based}. ") }
            else if depth == 1 { format!("1.{index_1based}. ") }
            else { format!("1.1.{index_1based}. ") }
        }
        ListScheme::LowerAlpha => format!("{}. ", (((index_1based.saturating_sub(1)) % 26) as u8 + b'a') as char),
        ListScheme::LowerRoman => format!("{}. ", to_lower_roman(index_1based.max(1))),
    }
}

/// Collects live Cross-Reference targets (Headings, Bookmarks, Tables, Figures, Equations) across `blocks`.
pub fn collect_cross_ref_targets(blocks: &[DocBlock]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut eq_n = 0usize;
    for blk in blocks {
        match blk {
            DocBlock::Paragraph { text, .. } => {
                let hl = blk.heading_level();
                if hl > 0 {
                    let clean = text.trim_start_matches('#').trim();
                    if !clean.is_empty() {
                        out.push((format!("Heading {hl}: {clean}"), format!("(see Section \u{201C}{clean}\u{201D})")));
                    }
                }
                for (bm, _) in extract_bookmarks(text) {
                    out.push((format!("Bookmark #{bm}"), format!("(see #{bm})")));
                }
            }
            DocBlock::Table(t) => {
                out.push((format!("Table: {}", t.caption), format!("(see {})", t.caption)));
            }
            DocBlock::Image { caption, .. } if !caption.trim().is_empty() => {
                out.push((format!("Figure: {caption}"), format!("(see {caption})")));
            }
            DocBlock::Equation { caption, numbered, .. } => {
                if *numbered { eq_n += 1; }
                let lbl = if caption.trim().is_empty() { format!("Equation ({eq_n})") } else { caption.clone() };
                out.push((lbl.clone(), format!("(see {lbl})")));
            }
            _ => {}
        }
    }
    out
}

/// Generates a legal/academic Table of Authorities from `[toa:Citation]` markers (`References > Table of Authorities`).
pub fn generate_table_of_authorities(text: &str) -> String {
    let mut map: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(pos) = rest.find("[toa:") {
            let after = &rest[pos + 5..];
            if let Some(end) = after.find(']') {
                let cite = after[..end].trim();
                if !cite.is_empty() { map.entry(cite).or_default().push(i + 1); }
                rest = &after[end + 1..];
            } else { break; }
        }
    }
    if map.is_empty() {
        return "Table of Authorities\n(No citations marked — use References › Mark Citation)".to_owned();
    }
    let mut out = String::from("Table of Authorities\n");
    for (cite, lines) in map {
        let _ = write!(out, "  {cite} ………… ");
        for (k, ln) in lines.into_iter().enumerate() {
            if k > 0 { out.push_str(", "); }
            let _ = write!(out, "l.{ln}");
        }
        out.push('\n');
    }
    out
}

/// Builds a formatted Envelope or Mailing Label block (`Mailings > Envelopes / Labels`).
pub fn envelope_text(sender: &str, recipient: &str) -> String {
    format!("{}\n\n\t\t\t{}\n", sender.trim(), recipient.trim().replace('\n', "\n\t\t\t"))
}

// ============================================================================
// 13. View Modes, Style Sets, Helpers & Persisted WordDocumentData
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocViewMode {
    #[default]
    PrintLayout,
    WebLayout,
    ReadMode,
    Outline,
    Draft,
}

impl DocViewMode {
    pub const ALL: [Self; 5] = [Self::PrintLayout, Self::WebLayout, Self::ReadMode, Self::Outline, Self::Draft];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::PrintLayout => "Print Layout", Self::WebLayout => "Web Layout", Self::ReadMode => "Read Mode", Self::Outline => "Outline", Self::Draft => "Draft" }
    }
}

/// Curated MS Word 2026 Document Theme palettes (`Design > Themes / Colors`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocTheme {
    #[default]
    Office,
    Swiss,
    Editorial,
    Botanical,
    Slate,
    Monochrome,
}

impl DocTheme {
    pub const ALL: [Self; 6] = [Self::Office, Self::Swiss, Self::Editorial, Self::Botanical, Self::Slate, Self::Monochrome];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Office => "Office",
            Self::Swiss => "Swiss",
            Self::Editorial => "Editorial",
            Self::Botanical => "Botanical",
            Self::Slate => "Slate",
            Self::Monochrome => "Monochrome",
        }
    }
    #[inline]
    pub const fn colors(self) -> ([u8; 3], [u8; 3]) {
        match self {
            Self::Office => ([31, 78, 140], [0, 122, 255]),
            Self::Swiss => ([24, 24, 27], [220, 38, 38]),
            Self::Editorial => ([110, 44, 34], [180, 83, 56]),
            Self::Botanical => ([38, 88, 62], [68, 138, 98]),
            Self::Slate => ([44, 62, 86], [76, 118, 168]),
            Self::Monochrome => ([24, 24, 28], [96, 96, 104]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DocStyleSet {
    #[default]
    Modern,
    Academic,
    Editorial,
    Minimal,
    Swiss,
}

impl DocStyleSet {
    pub const ALL: [Self; 5] = [Self::Modern, Self::Academic, Self::Editorial, Self::Minimal, Self::Swiss];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Modern => "Modern", Self::Academic => "Academic", Self::Editorial => "Editorial", Self::Minimal => "Minimal", Self::Swiss => "Swiss" }
    }
    #[inline]
    pub const fn defaults(self) -> (u8, f32, f32, [f32; 4]) {
        match self {
            Self::Modern => (11, 1.15, 8.0, [25.4; 4]),
            Self::Academic => (12, 2.0, 0.0, [25.4; 4]),
            Self::Editorial => (11, 1.4, 10.0, [28.0, 32.0, 28.0, 32.0]),
            Self::Minimal => (11, 1.25, 6.0, [20.0; 4]),
            Self::Swiss => (10, 1.2, 6.0, [18.0, 20.0, 18.0, 20.0]),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EditingMode {
    #[default]
    Editing,
    Reviewing,
    Viewing,
}

impl EditingMode {
    pub const ALL: [Self; 3] = [Self::Editing, Self::Reviewing, Self::Viewing];
    #[inline]
    pub const fn label(self) -> &'static str {
        match self { Self::Editing => "Editing", Self::Reviewing => "Reviewing", Self::Viewing => "Viewing" }
    }
}

pub fn table_of_figures_text(text: &str) -> String {
    let mut out = String::from("\nTable of Figures\n");
    let mut found = false;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("Figure ") || t.starts_with("Table ") || t.starts_with("Equation ") {
            let _ = writeln!(out, "{t}  (line {})", i + 1);
            found = true;
        }
    }
    if !found { out.push_str("(No captions found — use References › Insert Caption)\n"); }
    out
}

pub fn generate_index_text(text: &str) -> String {
    let mut map: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, line) in text.lines().enumerate() {
        let mut rest = line;
        while let Some(pos) = rest.find("[index:") {
            let after = &rest[pos + 7..];
            if let Some(end) = after.find(']') {
                let term = after[..end].trim();
                if !term.is_empty() { map.entry(term).or_default().push(i + 1); }
                rest = &after[end + 1..];
            } else { break; }
        }
    }
    if map.is_empty() { return "\nIndex\n(No marked entries — use References › Mark Entry)\n".to_owned(); }
    let mut out = String::from("\nIndex\n");
    for (term, lines) in map {
        let _ = write!(out, "  {term} ………… ");
        for (k, n) in lines.into_iter().enumerate() {
            if k > 0 { out.push_str(", "); }
            let _ = write!(out, "l.{n}");
        }
        out.push('\n');
    }
    out
}

pub fn extract_bookmarks(text: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut char_pos = 0usize;
    for line in text.split_inclusive('\n') {
        if let Some(pos) = line.find("[#") {
            let after = &line[pos + 2..];
            if let Some(end) = after.find(']') {
                let name = after[..end].trim();
                if !name.is_empty() { out.push((name.to_owned(), char_pos + line[..pos].chars().count())); }
            }
        }
        char_pos += line.chars().count();
    }
    out
}

pub fn sort_lines_alpha(slice: &str, ascending: bool) -> String {
    let mut lines: Vec<&str> = slice.lines().collect();
    lines.sort_by(|a, b| {
        let ord = cmp_ascii_icase(a.trim(), b.trim());
        if ascending { ord } else { ord.reverse() }
    });
    lines.join("\n")
}

pub fn lookup_synonyms(word: &str) -> &'static [&'static str] {
    match word.trim().to_ascii_lowercase().as_str() {
        "important" => &["crucial", "essential", "significant", "vital", "pivotal", "key"],
        "big" | "large" => &["substantial", "extensive", "considerable", "major", "vast"],
        "small" => &["compact", "minimal", "modest", "concise", "subtle", "minor"],
        "good" => &["effective", "strong", "reliable", "solid", "compelling", "clear"],
        "bad" => &["flawed", "weak", "adverse", "inadequate", "problematic"],
        "fast" | "quick" => &["rapid", "swift", "responsive", "immediate", "efficient"],
        "slow" => &["gradual", "deliberate", "sluggish", "measured", "delayed"],
        "show" | "shows" => &["demonstrate", "illustrate", "reveal", "indicate", "highlight"],
        "make" | "create" => &["construct", "produce", "develop", "generate", "establish"],
        "use" | "using" => &["utilize", "employ", "apply", "leverage", "adopt"],
        "change" => &["modify", "transform", "adjust", "refine", "shift", "revise"],
        "think" => &["consider", "conclude", "propose", "evaluate", "assess"],
        "help" => &["assist", "support", "facilitate", "enable", "contribute"],
        "problem" => &["challenge", "issue", "obstacle", "constraint", "limitation"],
        "result" => &["outcome", "finding", "consequence", "effect", "conclusion"],
        "new" => &["novel", "modern", "recent", "emerging", "contemporary"],
        "clear" => &["lucid", "explicit", "transparent", "coherent", "precise"],
        "many" => &["numerous", "several", "multiple", "diverse", "abundant"],
        "start" | "begin" => &["initiate", "commence", "launch", "establish", "open"],
        "end" | "finish" => &["conclude", "complete", "finalize", "terminate", "resolve"],
        _ => &[],
    }
}

pub const QUICK_SYMBOLS: &[(&str, &str)] = &[
    ("©", "Copyright"), ("®", "Registered"), ("™", "Trademark"), ("§", "Section"),
    ("¶", "Pilcrow"), ("—", "Em dash"), ("–", "En dash"), ("…", "Ellipsis"),
    ("±", "Plus-minus"), ("≠", "Not equal"), ("≤", "Less/equal"), ("≥", "Greater/equal"),
    ("×", "Multiply"), ("÷", "Divide"), ("→", "Right arrow"), ("↔", "Double arrow"),
    ("∞", "Infinity"), ("π", "Pi"), ("Δ", "Delta"), ("∑", "Summation"),
    ("€", "Euro"), ("£", "Pound"), ("°", "Degree"), ("•", "Bullet"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WordDocumentData {
    #[serde(default)]
    pub theme: DocTheme,
    pub style_set: DocStyleSet,
    pub citation_style: CitationStyle,
    pub sources: Vec<CitationSource>,
    pub comments: Vec<DocComment>,
    pub track_changes: bool,
    pub markup_mode: MarkupMode,
    pub baseline_text: Option<String>,
    pub read_only: bool,
    pub mail_csv: String,
    pub para_props: BTreeMap<usize, ParaProps>,
    pub tables: Vec<DocTable>,
    pub objects: Vec<DocEmbeddedObject>,
    /// Unified Native Block-Flow Document Tree (every paragraph carries its own per-character `AttrRuns`!).
    pub blocks: Vec<DocBlock>,
    /// Lossless third-party OOXML parts preserved across `.docx` import/export round-trips.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub passthrough_parts: BTreeMap<String, Vec<u8>>,
    pub next_id: u32,
}

impl WordDocumentData {
    pub fn is_default(&self) -> bool {
        self.theme == DocTheme::Office
            && self.style_set == DocStyleSet::Modern
            && self.passthrough_parts.is_empty()
            && self.citation_style == CitationStyle::Apa7
            && self.sources.is_empty()
            && self.comments.is_empty()
            && !self.track_changes
            && self.markup_mode == MarkupMode::AllMarkup
            && self.baseline_text.is_none()
            && !self.read_only
            && self.mail_csv.is_empty()
            && self.para_props.is_empty()
            && self.tables.is_empty()
            && self.objects.is_empty()
            && self.blocks.is_empty()
    }

    pub fn alloc_id(&mut self) -> u32 {
        self.next_id = self.next_id.max(1) + 1;
        self.next_id
    }

    /// Hydrates `blocks` from `flow_text` + `flow_attrs` + legacy tables/objects, preserving every per-character style run!
    pub fn ensure_blocks_with_attrs(&mut self, flow_text: &str, flow_attrs: &[(u32, CharStyle)]) {
        if !self.blocks.is_empty() {
            return;
        }
        let total_chars = char_len(flow_text);
        let flat_attrs = decode_runs(flow_attrs, total_chars);
        let mut cursor = 0usize;
        for (idx, line) in flow_text.split('\n').enumerate() {
            let line_chars = char_len(line);
            let slice_end = (cursor + line_chars).min(flat_attrs.len());
            let runs = if cursor < slice_end {
                encode_runs(&flat_attrs[cursor..slice_end])
            } else {
                Vec::new()
            };
            cursor = (cursor + line_chars + 1).min(flat_attrs.len());

            if line.contains('\x0C') || line.trim() == "────────────────────────────────────────" {
                let id = self.alloc_id();
                self.blocks.push(DocBlock::PageBreak { id });
                continue;
            }
            let id = self.alloc_id();
            let props = self.para_props.get(&idx).cloned().unwrap_or_default();
            self.blocks.push(DocBlock::Paragraph { id, text: line.to_owned(), runs, props });
        }
        if self.blocks.is_empty() {
            let id = self.alloc_id();
            self.blocks.push(DocBlock::Paragraph { id, text: String::new(), runs: Vec::new(), props: ParaProps::default() });
        }
        for mut tbl in std::mem::take(&mut self.tables) {
            tbl.ensure_grid_invariants();
            self.blocks.push(DocBlock::Table(tbl));
        }
        for obj in std::mem::take(&mut self.objects) {
            match obj.kind {
                DocEmbeddedKind::Image { asset_key, width_pct, caption } => {
                    self.blocks.push(DocBlock::Image {
                        id: obj.id, asset_key, width_pct, align: 1, wrap: ImageWrap::Inline, side_note: String::new(), caption,
                    });
                }
                DocEmbeddedKind::Equation { latex, caption, numbered } => {
                    self.blocks.push(DocBlock::Equation { id: obj.id, latex, caption, numbered });
                }
            }
        }
    }

    pub fn ensure_blocks(&mut self, flow_text: &str) {
        self.ensure_blocks_with_attrs(flow_text, &[]);
    }

    /// Projects `blocks` back to flat `(flow_text, flat_attrs)` preserving per-character `CharStyle` runs!
    pub fn flatten_blocks_with_attrs(&self) -> (String, Vec<CharStyle>) {
        let mut out = String::with_capacity(self.blocks.len() * 64);
        let mut attrs = Vec::with_capacity(self.blocks.len() * 64);
        let mut first = true;
        for blk in &self.blocks {
            if !first {
                out.push('\n');
                attrs.push(CharStyle::default());
            }
            first = false;
            match blk {
                DocBlock::Paragraph { text, runs, .. } => {
                    let n = char_len(text);
                    out.push_str(text);
                    attrs.extend(decode_runs(runs, n));
                }
                DocBlock::PageBreak { .. } | DocBlock::SectionBreak { next_page: true, .. } => {
                    out.push('\x0C');
                    attrs.push(CharStyle::default());
                }
                DocBlock::SectionBreak { next_page: false, .. } => {}
                DocBlock::Table(t) => {
                    if !t.caption.trim().is_empty() {
                        let n = char_len(&t.caption);
                        out.push_str(&t.caption);
                        attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                    }
                }
                DocBlock::Image { caption, .. } => {
                    if !caption.trim().is_empty() {
                        let n = char_len(caption);
                        out.push_str(caption);
                        attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                    }
                }
                DocBlock::Equation { latex, .. } => {
                    let s = format!("$${latex}$$");
                    let n = char_len(&s);
                    out.push_str(&s);
                    attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                }
                DocBlock::Chart(ch) => {
                    let n = char_len(&ch.title);
                    out.push_str(&ch.title);
                    attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                }
                DocBlock::SmartArt(sa) => {
                    let s = format!("{}: {}", sa.title, sa.nodes.join(" → "));
                    let n = char_len(&s);
                    out.push_str(&s);
                    attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                }
                DocBlock::WordArt(wa) => {
                    let n = char_len(&wa.text);
                    out.push_str(&wa.text);
                    attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                }
                DocBlock::FormControl(fc) => {
                    let n = char_len(&fc.label);
                    out.push_str(&fc.label);
                    attrs.extend(std::iter::repeat_n(CharStyle::default(), n));
                }
            }
        }
        (out, attrs)
    }

    pub fn flatten_blocks_to_flow(&self) -> String {
        self.flatten_blocks_with_attrs().0
    }

    pub fn insert_block_after(&mut self, after_idx: usize, block: DocBlock) -> usize {
        let at = (after_idx + 1).min(self.blocks.len());
        self.blocks.insert(at, block);
        at
    }

    pub fn move_block(&mut self, idx: usize, delta: isize) -> Option<usize> {
        let target = idx as isize + delta;
        if idx < self.blocks.len() && target >= 0 && (target as usize) < self.blocks.len() {
            let t = target as usize;
            self.blocks.swap(idx, t);
            Some(t)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordDrawer {
    None,
    Comments,
    Reviewing,
    Accessibility,
    Sources,
    MailMerge,
    Compare,
    Thesaurus,
    Paragraph,
    CrossRef,
    Envelopes,
}

#[derive(Clone, Debug)]
pub struct WordCraftState {
    pub view_mode: DocViewMode,
    pub editing_mode: EditingMode,
    pub active_block_idx: usize,
    pub active_sel: (usize, usize),
    /// Multi-block Shift+Click selection `(start_block, end_block)`.
    pub block_range_sel: Option<(usize, usize)>,
    /// True character-level cross-paragraph mouse drag selection.
    pub cross_sel: Option<CrossBlockSelection>,
    /// Active drag start `(block_idx, char_offset)` while primary mouse button is held across paragraphs.
    pub drag_origin: Option<(usize, usize)>,
    pub mail_filter_query: String,
    pub mail_sort_col: Option<usize>,
    pub mail_sort_asc: bool,
    pub active_comment_nav: usize,
    pub active_change_nav: usize,
    pub typing_style: Option<CharStyle>,
    pub focus_block_req: Option<(usize, usize)>,
    pub last_type_snap_t: f64,
    pub side_by_side: bool,
    pub split_pane: bool,
    pub list_scheme: ListScheme,
    pub envelope_sender: String,
    pub envelope_recipient: String,
    pub block_undo: std::collections::VecDeque<(Vec<DocBlock>, usize)>,
    pub block_redo: Vec<(Vec<DocBlock>, usize)>,
    pub collapsed_outline_ids: Vec<u32>,
    pub focus_mode: bool,
    pub show_ruler: bool,
    pub show_gridlines: bool,
    pub show_nav_pane: bool,
    pub show_invisibles: bool,
    pub smart_autoformat: bool,
    pub drawer: WordDrawer,
    pub format_painter: Option<CharStyle>,
    pub draft_src_author: String,
    pub draft_src_title: String,
    pub draft_src_year: String,
    pub draft_src_pub: String,
    pub draft_comment: String,
    pub compare_text: String,
    pub mail_table: MailMergeTable,
    pub mail_table_sig: u64,
    pub mail_preview: bool,
    pub mail_record: usize,
    pub hf_editor_open: bool,
    pub thesaurus_word: String,
}

impl Default for WordCraftState {
    fn default() -> Self {
        Self {
            view_mode: DocViewMode::PrintLayout,
            editing_mode: EditingMode::Editing,
            active_block_idx: 0,
            active_sel: (0, 0),
            block_range_sel: None,
            cross_sel: None,
            drag_origin: None,
            mail_filter_query: String::new(),
            mail_sort_col: None,
            mail_sort_asc: true,
            active_comment_nav: 0,
            active_change_nav: 0,
            typing_style: None,
            focus_block_req: None,
            last_type_snap_t: 0.0,
            side_by_side: false,
            split_pane: false,
            list_scheme: ListScheme::Decimal,
            envelope_sender: "Your Name\nStreet 1\n8000 Zürich".to_owned(),
            envelope_recipient: "Recipient Name\nCompany\nCity".to_owned(),
            block_undo: std::collections::VecDeque::new(),
            block_redo: Vec::new(),
            collapsed_outline_ids: Vec::new(),
            focus_mode: false,
            show_ruler: true,
            show_gridlines: false,
            show_nav_pane: false,
            show_invisibles: false,
            smart_autoformat: true,
            drawer: WordDrawer::None,
            format_painter: None,
            draft_src_author: String::new(),
            draft_src_title: String::new(),
            draft_src_year: String::new(),
            draft_src_pub: String::new(),
            draft_comment: String::new(),
            compare_text: String::new(),
            mail_table: MailMergeTable::sample(),
            mail_table_sig: 0,
            mail_preview: false,
            mail_record: 0,
            hf_editor_open: false,
            thesaurus_word: String::new(),
        }
    }
}

impl WordCraftState {
    pub fn push_block_undo(&mut self, blocks: &[DocBlock]) {
        self.block_undo.push_back((blocks.to_vec(), self.active_block_idx));
        while self.block_undo.len() > 100 {
            self.block_undo.pop_front();
        }
        self.block_redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_blocks_preserve_rich_runs_and_auto_paginate_with_footnotes() {
        let mut wd = WordDocumentData::default();
        let text = "# Chapter 1\nBody with note[^1]\n[^1]: Footnote detail";
        let mut attrs = vec![CharStyle::default(); char_len(text)];
        attrs[0].flags = BOLD;
        let runs = encode_runs(&attrs);
        wd.ensure_blocks_with_attrs(text, &runs);
        assert_eq!(wd.blocks.len(), 3);
        let (flat_t, flat_a) = wd.flatten_blocks_with_attrs();
        assert_eq!(flat_t, text);
        assert!(flat_a[0].has(BOLD));

        let pages = paginate_blocks(&wd.blocks, 600.0, 500.0, &FlowMeta::default(), &PageSetup::default(), 1.0);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].footnotes.len(), 1);
        assert_eq!(pages[0].footnotes[0].0, "1");
    }

    #[test]
    fn omml_table_vmerge_odt_and_pdf_with_charts_work() {
        let omml = latex_to_omml(r"\frac{\alpha^2 + 1}{\sqrt{\beta_0}}");
        assert!(omml.contains("<m:f>") && omml.contains("<m:rad>") && omml.contains("<m:sSup>") && omml.contains("<m:sSub>"));

        let mut t = DocTable::new(1, 3, 3);
        assert!(t.merge_right(0, 0));
        assert!(t.merge_down(1, 0));
        assert_eq!(t.row_span_at(1, 0), 2);
        assert_eq!(t.row_span_at(2, 0), 0);
        assert!(t.split_cell(1, 0));

        let mut wd = WordDocumentData::default();
        wd.ensure_blocks("# Report\nHello world");
        let cid = wd.alloc_id();
        wd.blocks.push(DocBlock::Chart(DocChart::sample(cid)));
        let odt = export_odt("Report", "", &wd).unwrap();
        assert!(odt.starts_with(b"PK"));
        let (odt_txt, odt_wd) = import_odt(&odt).unwrap();
        assert!(odt_txt.contains("Hello world") && !odt_wd.blocks.is_empty());
        assert!(pdf_escape("Zürich — naïve €").contains("\\374") && pdf_escape("Zürich — naïve €").contains("\\227"));
        let pdf = export_text_document_pdf("Report", "", &FlowMeta::default(), &PageSetup::default(), &wd, &NotebookAssets::default());
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));

        // Verify mid-table splitting + cross-paragraph char selection + pixel-exact tab fill!
        let mut big_tbl = DocTable::new(9, 25, 2);
        let pages = paginate_blocks(&[DocBlock::Table(big_tbl.clone())], 360.0, 480.0, &FlowMeta::default(), &PageSetup::default(), 1.0);
        assert!(pages.len() >= 2 && pages[0].column_slices[0][0].row_range.is_some());
        big_tbl.rows[1][0] = "42".into();

        let mut blks = vec![
            DocBlock::Paragraph { id: 1, text: "Hello alpha beta".into(), runs: Vec::new(), props: Default::default() },
            DocBlock::Paragraph { id: 2, text: "gamma delta world".into(), runs: Vec::new(), props: Default::default() },
        ];
        let cs = CrossBlockSelection { anchor_block: 0, anchor_char: 6, focus_block: 1, focus_char: 11 };
        assert_eq!(cs.extract_text(&blks), "alpha beta\ngamma delta");
        let (nb, nc) = cs.delete_and_merge(&mut blks);
        assert_eq!((nb, nc), (0, 6));
        assert_eq!(blks.len(), 1);
        if let DocBlock::Paragraph { text, .. } = &blks[0] { assert_eq!(text, "Hello  world"); }

        let fill = compute_tab_fill_px(40.0, 30.0, None, 200.0, 2, TabLeader::Dots, 5.0);
        assert!(fill.contains('.') && fill.len() >= 10);
    }
}
