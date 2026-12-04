//! Native `.inkside` document parser, editable handwriting stroke renderer, and exporter.
//!
//! Converts `.inkside` plain-text/Markdown study sheets (YAML header `inkside: 1`, headings with
//! `{underline}`, `==highlights==`, `::: columns N`, `::: warning|note|tip`, tables, code blocks,
//! inline `$math$`, and ```` ```draw ```` circuit/flowchart blocks) into real, native, editable
//! NoteSys vector `Stroke`s, `VectorShape`s, `TextBox`es, and searchable `RecognizedInkSpan`s.
//! 100% offline and GUI-independent (`notesys-core` compatible).

use std::collections::HashMap;
use uuid::Uuid;

use crate::model::document::{CoverStyle, Notebook, Page, PaperSize, PaperTemplate, PaperTheme};
use crate::model::ink::{
    Aabb, ArrowHead, PenTool, RecognizedInkSpan, RgbaColor, ShapeKind, Stroke, StrokeSample,
    TextBox, VectorShape,
};

/// Parsed `.inkside` YAML frontmatter metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InksideHeader {
    pub version: u32,
    pub lang: String,
    pub paper: PaperTemplate,
    pub paper_size: PaperSize,
    pub accent: RgbaColor,
    pub highlight: RgbaColor,
    pub title_override: Option<String>,
}

impl Default for InksideHeader {
    fn default() -> Self {
        Self {
            version: 1,
            lang: "en".into(),
            paper: PaperTemplate::Grid,
            paper_size: PaperSize::A4,
            accent: RgbaColor::rgb(37, 99, 235),
            highlight: RgbaColor::new(253, 224, 71, 92),
            title_override: None,
        }
    }
}

fn named_color(name: &str, alpha: u8) -> RgbaColor {
    let (r, g, b) = match name.trim().to_ascii_lowercase().as_str() {
        "purple" | "violet" => (124, 58, 237),
        "teal" | "cyan" => (13, 148, 136),
        "blue" | "indigo" => (37, 99, 235),
        "green" | "emerald" => (22, 163, 74),
        "red" | "crimson" => (220, 38, 38),
        "orange" | "amber" => (234, 88, 12),
        "pink" | "rose" => (219, 39, 119),
        "yellow" | "gold" => (250, 204, 21),
        "gray" | "grey" | "slate" => (71, 85, 105),
        "black" | "ink" => (24, 28, 36),
        hex if hex.starts_with('#') && hex.len() == 7 && hex.is_ascii() => {
            let r = u8::from_str_radix(&hex[1..3], 16).unwrap_or(37);
            let g = u8::from_str_radix(&hex[3..5], 16).unwrap_or(99);
            let b = u8::from_str_radix(&hex[5..7], 16).unwrap_or(235);
            (r, g, b)
        }
        _ => (37, 99, 235),
    };
    RgbaColor::new(r, g, b, alpha)
}

fn parse_paper(name: &str) -> PaperTemplate {
    match name.trim().to_ascii_lowercase().as_str() {
        "blank" | "plain" => PaperTemplate::Blank,
        "ruled" | "lined" | "ruled-narrow" => PaperTemplate::RuledNarrow,
        "ruled-wide" | "wide" => PaperTemplate::RuledWide,
        "dotted" | "dot" => PaperTemplate::Dotted,
        "cornell" => PaperTemplate::Cornell,
        "music" => PaperTemplate::MusicStaff,
        _ => PaperTemplate::Grid,
    }
}

fn parse_paper_size(name: &str) -> PaperSize {
    match name.trim().to_ascii_lowercase().as_str() {
        "a5" => PaperSize::A5,
        "letter" | "us-letter" => PaperSize::UsLetter,
        _ => PaperSize::A4,
    }
}

/// Extract `.inkside` frontmatter (`--- ... ---`) and return `(header, body)`.
pub fn parse_header(source: &str) -> (InksideHeader, &str) {
    let trimmed = source.trim_start_matches('\u{feff}');
    let mut header = InksideHeader::default();
    let Some(after_open) = trimmed
        .strip_prefix("---\r\n")
        .or_else(|| trimmed.strip_prefix("---\n"))
    else {
        return (header, trimmed);
    };
    let Some(end_idx) = after_open.find("\n---") else {
        return (header, trimmed);
    };
    let fm = &after_open[..end_idx];
    let rest_start = end_idx + 4;
    let body = after_open
        .get(rest_start..)
        .unwrap_or("")
        .trim_start_matches(['\r', '\n']);

    for line in fm.lines() {
        let Some((k, v)) = line.split_once(':') else { continue };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim().trim_matches('"').trim_matches('\'');
        match key.as_str() {
            "inkside" => header.version = val.parse().unwrap_or(1),
            "lang" | "language" => header.lang = val.to_owned(),
            "paper" | "template" => header.paper = parse_paper(val),
            "size" | "page" => header.paper_size = parse_paper_size(val),
            "accent" | "color" => header.accent = named_color(val, 255),
            "highlight" => header.highlight = named_color(val, 92),
            "title" if !val.is_empty() => header.title_override = Some(val.to_owned()),
            _ => {}
        }
    }
    (header, body)
}

struct HandRng(u64);

impl HandRng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 & 0xFFFF) as f32 / 65535.0) * 2.0 - 1.0
    }
}

fn glyph_polylines(ch: char) -> (Vec<Vec<(f32, f32)>>, f32) {
    let base: Vec<Vec<(f32, f32)>> = match ch {
        ' ' => return (Vec::new(), 0.44),
        '\t' => return (Vec::new(), 1.3),
        'A' => vec![vec![(0.05, 1.0), (0.35, 0.0), (0.65, 1.0)], vec![(0.16, 0.65), (0.54, 0.65)]],
        'B' => vec![vec![(0.08, 0.0), (0.08, 1.0)], vec![(0.08, 0.0), (0.48, 0.06), (0.52, 0.28), (0.38, 0.48), (0.08, 0.50), (0.48, 0.54), (0.56, 0.78), (0.42, 0.98), (0.08, 1.0)]],
        'C' => vec![vec![(0.58, 0.16), (0.36, 0.02), (0.14, 0.18), (0.06, 0.52), (0.16, 0.88), (0.38, 1.0), (0.58, 0.86)]],
        'D' => vec![vec![(0.08, 0.0), (0.08, 1.0)], vec![(0.08, 0.02), (0.44, 0.08), (0.60, 0.50), (0.44, 0.94), (0.08, 1.0)]],
        'E' => vec![vec![(0.54, 0.02), (0.08, 0.02), (0.08, 1.0), (0.56, 1.0)], vec![(0.08, 0.50), (0.46, 0.50)]],
        'F' => vec![vec![(0.54, 0.02), (0.08, 0.02), (0.08, 1.0)], vec![(0.08, 0.50), (0.46, 0.50)]],
        'G' => vec![vec![(0.58, 0.16), (0.36, 0.02), (0.12, 0.18), (0.06, 0.52), (0.16, 0.88), (0.40, 1.0), (0.58, 0.84), (0.58, 0.54), (0.34, 0.54)]],
        'H' => vec![vec![(0.08, 0.0), (0.08, 1.0)], vec![(0.58, 0.0), (0.58, 1.0)], vec![(0.08, 0.50), (0.58, 0.50)]],
        'I' => vec![vec![(0.24, 0.0), (0.24, 1.0)], vec![(0.08, 0.02), (0.40, 0.02)], vec![(0.08, 0.98), (0.40, 0.98)]],
        'J' => vec![vec![(0.46, 0.02), (0.46, 0.78), (0.32, 0.98), (0.14, 0.96), (0.06, 0.82)]],
        'K' => vec![vec![(0.08, 0.0), (0.08, 1.0)], vec![(0.56, 0.02), (0.08, 0.54), (0.58, 1.0)]],
        'L' => vec![vec![(0.08, 0.0), (0.08, 1.0), (0.56, 1.0)]],
        'M' => vec![vec![(0.06, 1.0), (0.06, 0.02), (0.36, 0.62), (0.66, 0.02), (0.66, 1.0)]],
        'N' => vec![vec![(0.08, 1.0), (0.08, 0.02), (0.58, 1.0), (0.58, 0.02)]],
        'O' => vec![vec![(0.34, 0.02), (0.56, 0.18), (0.62, 0.50), (0.54, 0.86), (0.34, 1.0), (0.12, 0.86), (0.06, 0.50), (0.14, 0.16), (0.34, 0.02)]],
        'P' => vec![vec![(0.08, 1.0), (0.08, 0.02), (0.46, 0.04), (0.56, 0.24), (0.46, 0.48), (0.08, 0.50)]],
        'Q' => vec![vec![(0.34, 0.02), (0.56, 0.18), (0.62, 0.50), (0.54, 0.86), (0.34, 1.0), (0.12, 0.86), (0.06, 0.50), (0.14, 0.16), (0.34, 0.02)], vec![(0.38, 0.72), (0.64, 1.04)]],
        'R' => vec![vec![(0.08, 1.0), (0.08, 0.02), (0.46, 0.04), (0.56, 0.24), (0.46, 0.48), (0.08, 0.50), (0.58, 1.0)]],
        'S' => vec![vec![(0.54, 0.16), (0.34, 0.02), (0.12, 0.14), (0.12, 0.36), (0.34, 0.50), (0.56, 0.66), (0.52, 0.88), (0.30, 1.0), (0.08, 0.86)]],
        'T' => vec![vec![(0.04, 0.02), (0.62, 0.02)], vec![(0.33, 0.02), (0.33, 1.0)]],
        'U' => vec![vec![(0.08, 0.02), (0.08, 0.78), (0.24, 0.98), (0.44, 0.98), (0.58, 0.78), (0.58, 0.02)]],
        'V' => vec![vec![(0.06, 0.02), (0.34, 1.0), (0.62, 0.02)]],
        'W' => vec![vec![(0.04, 0.02), (0.20, 1.0), (0.38, 0.36), (0.56, 1.0), (0.72, 0.02)]],
        'X' => vec![vec![(0.06, 0.02), (0.58, 1.0)], vec![(0.58, 0.02), (0.06, 1.0)]],
        'Y' => vec![vec![(0.06, 0.02), (0.34, 0.52), (0.62, 0.02)], vec![(0.34, 0.52), (0.34, 1.0)]],
        'Z' => vec![vec![(0.06, 0.02), (0.58, 0.02), (0.06, 1.0), (0.58, 1.0)]],
        'a' => vec![vec![(0.46, 0.52), (0.28, 0.42), (0.10, 0.52), (0.06, 0.76), (0.16, 0.96), (0.34, 1.0), (0.46, 0.86), (0.46, 0.44), (0.48, 1.0)]],
        'b' => vec![vec![(0.08, 0.02), (0.08, 1.0), (0.24, 0.98), (0.46, 0.88), (0.50, 0.66), (0.38, 0.44), (0.18, 0.46), (0.08, 0.62)]],
        'c' => vec![vec![(0.48, 0.50), (0.32, 0.42), (0.14, 0.50), (0.06, 0.72), (0.16, 0.94), (0.36, 1.0), (0.50, 0.90)]],
        'd' => vec![vec![(0.48, 0.52), (0.32, 0.42), (0.12, 0.50), (0.06, 0.74), (0.16, 0.96), (0.36, 1.0), (0.48, 0.84), (0.48, 0.02), (0.48, 1.0)]],
        'e' => vec![vec![(0.06, 0.72), (0.48, 0.70), (0.48, 0.54), (0.32, 0.42), (0.14, 0.48), (0.06, 0.70), (0.16, 0.94), (0.36, 1.0), (0.50, 0.90)]],
        'f' => vec![vec![(0.44, 0.08), (0.28, 0.02), (0.18, 0.16), (0.18, 1.0)], vec![(0.04, 0.46), (0.42, 0.46)]],
        'g' => vec![vec![(0.46, 0.52), (0.28, 0.42), (0.10, 0.52), (0.06, 0.74), (0.16, 0.94), (0.36, 0.96), (0.46, 0.82), (0.46, 0.44), (0.46, 1.18), (0.34, 1.32), (0.14, 1.30), (0.06, 1.18)]],
        'h' => vec![vec![(0.08, 0.02), (0.08, 1.0), (0.08, 0.62), (0.24, 0.44), (0.42, 0.46), (0.48, 0.64), (0.48, 1.0)]],
        'i' => vec![vec![(0.16, 0.44), (0.16, 1.0)], vec![(0.16, 0.20), (0.17, 0.24)]],
        'j' => vec![vec![(0.26, 0.44), (0.26, 1.16), (0.18, 1.30), (0.06, 1.26)], vec![(0.26, 0.20), (0.27, 0.24)]],
        'k' => vec![vec![(0.08, 0.02), (0.08, 1.0)], vec![(0.46, 0.44), (0.08, 0.72), (0.48, 1.0)]],
        'l' => vec![vec![(0.14, 0.02), (0.14, 0.94), (0.26, 1.0)]],
        'm' => vec![vec![(0.06, 1.0), (0.06, 0.44), (0.06, 0.60), (0.20, 0.44), (0.32, 0.52), (0.34, 1.0), (0.34, 0.60), (0.48, 0.44), (0.62, 0.52), (0.64, 1.0)]],
        'n' => vec![vec![(0.08, 1.0), (0.08, 0.44), (0.08, 0.60), (0.24, 0.44), (0.42, 0.48), (0.48, 0.66), (0.48, 1.0)]],
        'o' => vec![vec![(0.28, 0.42), (0.46, 0.52), (0.50, 0.72), (0.42, 0.94), (0.26, 1.0), (0.10, 0.92), (0.06, 0.72), (0.12, 0.50), (0.28, 0.42)]],
        'p' => vec![vec![(0.08, 1.30), (0.08, 0.44), (0.30, 0.44), (0.48, 0.58), (0.48, 0.84), (0.30, 0.98), (0.08, 0.94)]],
        'q' => vec![vec![(0.48, 0.54), (0.30, 0.42), (0.10, 0.54), (0.08, 0.82), (0.26, 0.98), (0.48, 0.86), (0.48, 0.44), (0.48, 1.30)]],
        'r' => vec![vec![(0.08, 1.0), (0.08, 0.44), (0.08, 0.62), (0.24, 0.44), (0.42, 0.46)]],
        's' => vec![vec![(0.46, 0.50), (0.28, 0.42), (0.10, 0.50), (0.12, 0.64), (0.34, 0.72), (0.48, 0.84), (0.40, 0.98), (0.20, 1.0), (0.06, 0.92)]],
        't' => vec![vec![(0.20, 0.14), (0.20, 0.92), (0.32, 1.0), (0.44, 0.94)], vec![(0.04, 0.44), (0.42, 0.44)]],
        'u' => vec![vec![(0.08, 0.44), (0.08, 0.86), (0.22, 1.0), (0.40, 0.94), (0.48, 0.78), (0.48, 0.44), (0.48, 1.0)]],
        'v' => vec![vec![(0.06, 0.44), (0.28, 1.0), (0.50, 0.44)]],
        'w' => vec![vec![(0.04, 0.44), (0.18, 1.0), (0.34, 0.58), (0.50, 1.0), (0.64, 0.44)]],
        'x' => vec![vec![(0.06, 0.44), (0.48, 1.0)], vec![(0.48, 0.44), (0.06, 1.0)]],
        'y' => vec![vec![(0.06, 0.44), (0.26, 0.96)], vec![(0.48, 0.44), (0.14, 1.32)]],
        'z' => vec![vec![(0.06, 0.44), (0.48, 0.44), (0.06, 1.0), (0.48, 1.0)]],
        '0' => vec![vec![(0.30, 0.02), (0.50, 0.14), (0.56, 0.50), (0.48, 0.88), (0.30, 1.0), (0.12, 0.88), (0.06, 0.50), (0.12, 0.14), (0.30, 0.02)]],
        '1' => vec![vec![(0.10, 0.22), (0.32, 0.02), (0.32, 1.0)]],
        '2' => vec![vec![(0.06, 0.22), (0.24, 0.02), (0.48, 0.08), (0.52, 0.30), (0.06, 1.0), (0.56, 1.0)]],
        '3' => vec![vec![(0.08, 0.12), (0.30, 0.02), (0.50, 0.16), (0.46, 0.38), (0.24, 0.48), (0.52, 0.62), (0.52, 0.86), (0.30, 1.0), (0.06, 0.90)]],
        '4' => vec![vec![(0.42, 0.02), (0.04, 0.66), (0.58, 0.66)], vec![(0.42, 0.26), (0.42, 1.0)]],
        '5' => vec![vec![(0.52, 0.02), (0.12, 0.02), (0.08, 0.46), (0.32, 0.40), (0.52, 0.56), (0.50, 0.84), (0.32, 1.0), (0.08, 0.92)]],
        '6' => vec![vec![(0.48, 0.06), (0.22, 0.22), (0.08, 0.64), (0.16, 0.94), (0.36, 1.0), (0.52, 0.82), (0.46, 0.56), (0.26, 0.50), (0.10, 0.64)]],
        '7' => vec![vec![(0.04, 0.02), (0.54, 0.02), (0.20, 1.0)]],
        '8' => vec![vec![(0.30, 0.48), (0.10, 0.30), (0.14, 0.08), (0.30, 0.02), (0.48, 0.08), (0.50, 0.30), (0.30, 0.48), (0.08, 0.72), (0.12, 0.94), (0.30, 1.0), (0.48, 0.94), (0.52, 0.72), (0.30, 0.48)]],
        '9' => vec![vec![(0.48, 0.40), (0.28, 0.48), (0.10, 0.36), (0.12, 0.12), (0.30, 0.02), (0.48, 0.14), (0.50, 0.48), (0.38, 0.86), (0.18, 1.0)]],
        '.' => vec![vec![(0.10, 0.92), (0.16, 0.96), (0.10, 1.0)]],
        ',' => vec![vec![(0.14, 0.88), (0.16, 0.98), (0.08, 1.12)]],
        ':' => vec![vec![(0.12, 0.46), (0.15, 0.50)], vec![(0.12, 0.90), (0.15, 0.94)]],
        ';' => vec![vec![(0.12, 0.46), (0.15, 0.50)], vec![(0.14, 0.88), (0.08, 1.12)]],
        '!' => vec![vec![(0.16, 0.02), (0.16, 0.74)], vec![(0.16, 0.92), (0.18, 0.96)]],
        '?' => vec![vec![(0.08, 0.22), (0.24, 0.04), (0.44, 0.12), (0.46, 0.32), (0.26, 0.52), (0.26, 0.72)], vec![(0.26, 0.92), (0.28, 0.96)]],
        '-' | '–' | '—' => vec![vec![(0.06, 0.62), (0.48, 0.62)]],
        '+' => vec![vec![(0.06, 0.56), (0.52, 0.56)], vec![(0.29, 0.32), (0.29, 0.80)]],
        '=' => vec![vec![(0.06, 0.44), (0.52, 0.44)], vec![(0.06, 0.68), (0.52, 0.68)]],
        '/' => vec![vec![(0.46, 0.02), (0.06, 1.0)]],
        '(' => vec![vec![(0.36, 0.02), (0.14, 0.50), (0.36, 1.0)]],
        ')' => vec![vec![(0.08, 0.02), (0.30, 0.50), (0.08, 1.0)]],
        '[' => vec![vec![(0.34, 0.02), (0.12, 0.02), (0.12, 1.0), (0.34, 1.0)]],
        ']' => vec![vec![(0.10, 0.02), (0.32, 0.02), (0.32, 1.0), (0.10, 1.0)]],
        '\'' | '’' => vec![vec![(0.16, 0.06), (0.12, 0.28)]],
        '"' | '“' | '”' => vec![vec![(0.10, 0.06), (0.08, 0.28)], vec![(0.26, 0.06), (0.24, 0.28)]],
        '<' => vec![vec![(0.48, 0.26), (0.08, 0.56), (0.48, 0.86)]],
        '>' => vec![vec![(0.08, 0.26), (0.48, 0.56), (0.08, 0.86)]],
        '*' | '·' | '•' => vec![vec![(0.16, 0.50), (0.28, 0.50)], vec![(0.22, 0.42), (0.22, 0.58)]],
        '_' => vec![vec![(0.04, 1.04), (0.54, 1.04)]],
        '%' => vec![vec![(0.48, 0.04), (0.08, 1.0)], vec![(0.14, 0.16), (0.22, 0.24)], vec![(0.44, 0.80), (0.52, 0.88)]],
        '→' => vec![vec![(0.04, 0.56), (0.64, 0.56)], vec![(0.48, 0.38), (0.64, 0.56), (0.48, 0.74)]],
        'ä' => { let (mut s, adv) = glyph_polylines('a'); s.push(vec![(0.16, 0.20), (0.18, 0.24)]); s.push(vec![(0.36, 0.20), (0.38, 0.24)]); return (s, adv); }
        'ö' => { let (mut s, adv) = glyph_polylines('o'); s.push(vec![(0.16, 0.20), (0.18, 0.24)]); s.push(vec![(0.36, 0.20), (0.38, 0.24)]); return (s, adv); }
        'ü' => { let (mut s, adv) = glyph_polylines('u'); s.push(vec![(0.16, 0.20), (0.18, 0.24)]); s.push(vec![(0.36, 0.20), (0.38, 0.24)]); return (s, adv); }
        'Ä' => { let (mut s, adv) = glyph_polylines('A'); s.push(vec![(0.20, -0.14), (0.22, -0.10)]); s.push(vec![(0.46, -0.14), (0.48, -0.10)]); return (s, adv); }
        'Ö' => { let (mut s, adv) = glyph_polylines('O'); s.push(vec![(0.20, -0.14), (0.22, -0.10)]); s.push(vec![(0.46, -0.14), (0.48, -0.10)]); return (s, adv); }
        'Ü' => { let (mut s, adv) = glyph_polylines('U'); s.push(vec![(0.20, -0.14), (0.22, -0.10)]); s.push(vec![(0.46, -0.14), (0.48, -0.10)]); return (s, adv); }
        'ß' => vec![vec![(0.08, 1.0), (0.08, 0.08), (0.26, 0.02), (0.44, 0.14), (0.42, 0.34), (0.26, 0.46), (0.48, 0.62), (0.46, 0.88), (0.26, 1.0), (0.14, 0.94)]],
        'é' | 'è' | 'ê' => { let (mut s, adv) = glyph_polylines('e'); s.push(vec![(0.22, 0.26), (0.36, 0.16)]); return (s, adv); }
        'à' | 'â' => { let (mut s, adv) = glyph_polylines('a'); s.push(vec![(0.36, 0.26), (0.20, 0.16)]); return (s, adv); }
        'ç' => { let (mut s, adv) = glyph_polylines('c'); s.push(vec![(0.28, 1.0), (0.22, 1.16), (0.32, 1.20)]); return (s, adv); }
        'ñ' => { let (mut s, adv) = glyph_polylines('n'); s.push(vec![(0.12, 0.24), (0.24, 0.18), (0.36, 0.24), (0.46, 0.18)]); return (s, adv); }
        _ => vec![vec![(0.10, 0.45), (0.42, 0.45), (0.42, 0.95), (0.10, 0.95), (0.10, 0.45)]],
    };
    let adv = match ch {
        'i' | 'l' | '.' | ',' | ':' | ';' | '!' | '\'' => 0.34,
        'M' | 'W' | 'm' | 'w' | '→' => 0.78,
        c if c.is_ascii_uppercase() => 0.68,
        _ => 0.58,
    };
    (base, adv)
}

#[allow(clippy::too_many_arguments)]
fn write_handwritten_line(
    page: &mut Page,
    text: &str,
    x_start: f32,
    y_top: f32,
    max_x: f32,
    height_mm: f32,
    ink_color: RgbaColor,
    highlight_color: RgbaColor,
    accent_color: RgbaColor,
    base_width_mm: f32,
    underline: bool,
    rng: &mut HandRng,
) -> f32 {
    let mut x = x_start;
    let mut y = y_top;
    let line_step = height_mm * 1.62;
    let mut span_strokes = Vec::new();
    let mut plain_clean = String::new();
    let mut span_bounds = Aabb::empty();

    let mut segments: Vec<(String, bool, bool)> = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after_hl) = rest.strip_prefix("==")
            && let Some(end) = after_hl.find("==")
        {
            segments.push((after_hl[..end].to_owned(), true, false));
            rest = &after_hl[end + 2..];
            continue;
        }
        if let Some(after_b) = rest.strip_prefix("**")
            && let Some(end) = after_b.find("**")
        {
            segments.push((after_b[..end].to_owned(), false, true));
            rest = &after_b[end + 2..];
            continue;
        }
        let next_cut = [rest.find("=="), rest.find("**")]
            .into_iter()
            .flatten()
            .filter(|&i| i > 0)
            .min()
            .unwrap_or(rest.len());
        segments.push((rest[..next_cut].to_owned(), false, false));
        rest = &rest[next_cut..];
    }

    for (seg_text, highlighted, bold) in segments {
        for word in seg_text.split_inclusive(' ') {
            let word_w: f32 = word.chars().map(|c| glyph_polylines(c).1 * height_mm).sum();
            if x > x_start && x + word_w > max_x {
                x = x_start;
                y += line_step;
            }
            let word_x0 = x;
            let width_mm = if bold { base_width_mm * 1.45 } else { base_width_mm };
            let tool = if bold { PenTool::FountainPen } else { PenTool::BallpointPen };

            if highlighted && !word.trim().is_empty() {
                let hl_y = y + height_mm * 0.62;
                let hl = Stroke::new(
                    PenTool::Highlighter,
                    highlight_color,
                    height_mm * 1.05,
                    vec![
                        StrokeSample { x: word_x0 - 0.6, y: hl_y, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                        StrokeSample { x: word_x0 + word_w + 0.4, y: hl_y + rng.next_f32() * 0.25, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
                    ],
                );
                page.strokes.push(hl);
            }

            for ch in word.chars() {
                if ch == '$' {
                    continue;
                }
                plain_clean.push(ch);
                let (paths, adv) = glyph_polylines(ch);
                let jitter_y = rng.next_f32() * 0.16;
                let slant = -0.06 * height_mm;
                for path in paths {
                    if path.len() < 2 {
                        continue;
                    }
                    let mut samples = Vec::with_capacity(path.len());
                    for (si, (gx, gy)) in path.iter().enumerate() {
                        let px = x + gx * height_mm + (1.0 - gy) * slant + rng.next_f32() * 0.08;
                        let py = y + gy * height_mm + jitter_y + rng.next_f32() * 0.08;
                        let p = (0.55 + rng.next_f32() * 0.14).clamp(0.35, 0.92);
                        samples.push(StrokeSample {
                            x: px,
                            y: py,
                            pressure: p,
                            tilt_x: 0.0,
                            tilt_y: 0.0,
                            timestamp_ms: (si as u64) * 8,
                        });
                    }
                    let stroke = Stroke::new(tool, ink_color, width_mm, samples);
                    span_bounds = span_bounds.union(&stroke.aabb);
                    span_strokes.push(stroke.id);
                    page.strokes.push(stroke);
                }
                x += adv * height_mm;
            }
        }
    }

    if underline && x > x_start {
        let uy = y + height_mm * 1.18;
        let ul = Stroke::new(
            PenTool::FountainPen,
            accent_color,
            (base_width_mm * 1.4).max(0.55),
            vec![
                StrokeSample { x: x_start, y: uy, pressure: 0.7, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: (x_start + x) * 0.5, y: uy + rng.next_f32() * 0.2, pressure: 0.75, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 15 },
                StrokeSample { x: x.min(max_x), y: uy, pressure: 0.65, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 30 },
            ],
        );
        page.strokes.push(ul);
    }

    if !span_strokes.is_empty() && !plain_clean.trim().is_empty() {
        page.recognized_ink.push(RecognizedInkSpan {
            id: Uuid::new_v4(),
            stroke_ids: span_strokes,
            bounds: span_bounds,
            text: plain_clean.trim().to_owned(),
            is_math: text.contains('$'),
            math_solution: None,
        });
    }

    y + line_step
}

fn render_draw_block(
    page: &mut Page,
    lines: &[String],
    origin_x: f32,
    origin_y: f32,
    max_w: f32,
    accent: RgbaColor,
    rng: &mut HandRng,
) -> f32 {
    let mut box_w = max_w.min(120.0);
    let mut box_h = 62.0f32;
    let mut nodes: HashMap<String, (f32, f32, String)> = HashMap::new();
    let mut wires: Vec<Vec<String>> = Vec::new();
    let mut labels: Vec<(String, String)> = Vec::new();

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("size:") {
            let parts: Vec<f32> = rest
                .split(['x', 'X', '×'])
                .filter_map(|s| s.trim().parse::<f32>().ok())
                .collect();
            if parts.len() == 2 {
                box_w = parts[0].clamp(30.0, max_w.max(30.0));
                box_h = parts[1].clamp(24.0, 140.0);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("wire ") {
            let tokens: Vec<String> = rest.split_whitespace().map(str::to_owned).collect();
            if tokens.len() >= 2 {
                wires.push(tokens);
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("label ") {
            let Some(q0) = rest.find('"') else { continue };
            let Some(q1) = rest[q0 + 1..].find('"') else { continue };
            labels.push((rest[..q0].trim().to_owned(), rest[q0 + 1..q0 + 1 + q1].to_owned()));
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            let id = lhs.trim().to_owned();
            let (kind_part, coords_part) = rhs.split_once("at").unwrap_or((rhs, ""));
            let kind = kind_part.trim().to_owned();
            let nums: Vec<f32> = coords_part
                .trim()
                .trim_matches(|c| c == '(' || c == ')')
                .split(',')
                .filter_map(|n| n.trim().parse::<f32>().ok())
                .collect();
            let (nx, ny) = if nums.len() >= 2 {
                (nums[0], nums[1])
            } else {
                (box_w * 0.5, box_h * 0.5)
            };
            nodes.insert(id, (nx, ny, kind));
        }
    }

    let frame = VectorShape::simple(
        ShapeKind::Rectangle,
        vec![(origin_x, origin_y), (origin_x + box_w, origin_y + box_h)],
        RgbaColor::new(accent.r, accent.g, accent.b, 140),
        Some(RgbaColor::new(accent.r, accent.g, accent.b, 12)),
        0.45,
    );
    page.shapes.push(frame);

    let resolve_pt = |token: &str| -> Option<(f32, f32)> {
        if token.starts_with('(') {
            let nums: Vec<f32> = token
                .trim_matches(|c| c == '(' || c == ')')
                .split(',')
                .filter_map(|n| n.trim().parse::<f32>().ok())
                .collect();
            if nums.len() >= 2 {
                return Some((origin_x + nums[0].clamp(2.0, box_w - 2.0), origin_y + nums[1].clamp(2.0, box_h - 2.0)));
            }
        }
        let base_id = token.split('.').next().unwrap_or(token);
        nodes.get(base_id).map(|(x, y, _)| {
            (
                origin_x + x.clamp(4.0, box_w - 4.0),
                origin_y + y.clamp(4.0, box_h - 4.0),
            )
        })
    };

    for wire in wires {
        let mut merged = Vec::new();
        let mut i = 0;
        while i < wire.len() {
            if wire[i].starts_with('(') && !wire[i].ends_with(')') && i + 1 < wire.len() {
                merged.push(format!("{}{}", wire[i], wire[i + 1]));
                i += 2;
            } else {
                merged.push(wire[i].clone());
                i += 1;
            }
        }
        let pts: Vec<(f32, f32)> = merged.iter().filter_map(|t| resolve_pt(t)).collect();
        if pts.len() >= 2 {
            let mut poly = VectorShape::simple(
                ShapeKind::Polyline,
                pts,
                RgbaColor::rgb(30, 41, 59),
                None,
                0.55,
            );
            poly.end_arrow = ArrowHead::Open;
            page.shapes.push(poly);
        }
    }

    let mut node_list: Vec<(&String, &(f32, f32, String))> = nodes.iter().collect();
    node_list.sort_by_key(|(k, _)| *k);
    for (id, (nx, ny, kind)) in node_list {
        let cx = origin_x + nx.clamp(8.0, box_w - 8.0);
        let cy = origin_y + ny.clamp(6.0, box_h - 6.0);
        let shape_kind = if matches!(kind.as_str(), "ammeter" | "voltmeter" | "circle" | "node") {
            ShapeKind::Ellipse
        } else {
            ShapeKind::Rectangle
        };
        let node_shape = VectorShape::simple(
            shape_kind,
            vec![(cx - 10.0, cy - 4.5), (cx + 10.0, cy + 4.5)],
            accent,
            Some(RgbaColor::rgb(255, 255, 255)),
            0.55,
        );
        page.shapes.push(node_shape);
        let display = if kind.is_empty() { id.as_str() } else { kind.as_str() };
        let _ = write_handwritten_line(
            page,
            display,
            cx - 8.5,
            cy - 1.6,
            cx + 9.0,
            2.6,
            RgbaColor::rgb(24, 28, 36),
            RgbaColor::new(0, 0, 0, 0),
            accent,
            0.35,
            false,
            rng,
        );
    }

    let mut ly = origin_y + 4.0;
    for (target, caption) in labels {
        let (lx, y_pos) = resolve_pt(&target)
            .map(|(x, y)| ((x + 11.0).min(origin_x + box_w - 22.0), y - 1.5))
            .unwrap_or((origin_x + 4.0, ly));
        let _ = write_handwritten_line(
            page,
            &caption,
            lx,
            y_pos,
            origin_x + box_w - 2.0,
            2.5,
            accent,
            RgbaColor::new(0, 0, 0, 0),
            accent,
            0.32,
            false,
            rng,
        );
        ly += 4.5;
    }

    origin_y + box_h + 6.0
}

/// Convert `.inkside` text into a native multi-page NoteSys `Notebook` with editable pen strokes.
pub fn parse_inkside_to_notebook(
    source: &str,
    fallback_title: &str,
    folder_id: Option<Uuid>,
    workspace: &str,
) -> Notebook {
    let (header, body) = parse_header(source);
    let inferred_title = header.title_override.clone().or_else(|| {
        body.lines()
            .find_map(|l| l.trim().strip_prefix("# "))
            .map(|h| h.replace("{underline}", "").trim().to_owned())
            .filter(|s| !s.is_empty())
    });
    let title = inferred_title.unwrap_or_else(|| fallback_title.to_owned());

    let mut nb = Notebook::new(
        title,
        folder_id,
        CoverStyle::SlateBlue,
        header.paper_size,
        header.paper,
        PaperTheme::White,
    );
    nb.workspace = workspace.to_owned();
    nb.tags.push("inkside".into());
    if !header.lang.is_empty() {
        nb.frontmatter.insert("lang".into(), header.lang.clone());
    }
    nb.frontmatter.insert("inkside".into(), header.version.to_string());

    let (page_w, page_h) = (nb.pages[0].width_mm, nb.pages[0].height_mm);
    let margin_x = 16.0f32;
    let margin_top = 18.0f32;
    let bottom_limit = page_h - 18.0;
    let content_w = page_w - 2.0 * margin_x;

    let ink = RgbaColor::rgb(24, 28, 36);
    let mut rng = HandRng::new(source.len() as u64 + 1337);
    let mut page_idx = 0usize;
    let mut cur_y = margin_top;

    let mut col_count = 1usize;
    let mut col_idx = 0usize;
    let mut col_top_y = margin_top;
    let mut col_max_y = margin_top;
    let mut callout_kind: Option<String> = None;
    let mut callout_top_y = margin_top;

    let ensure_space = |nb: &mut Notebook, page_idx: &mut usize, cur_y: &mut f32, need_mm: f32| {
        if *cur_y + need_mm > bottom_limit {
            nb.pages.push(Page::new(header.paper_size, header.paper, PaperTheme::White));
            *page_idx = nb.pages.len() - 1;
            *cur_y = margin_top;
        }
    };

    let lines: Vec<&str> = body.lines().collect();
    let mut i = 0usize;
    while i < lines.len() {
        let raw = lines[i].trim_end_matches('\r');
        let trimmed = raw.trim();
        i += 1;

        let col_w = if col_count > 1 {
            (content_w - (col_count as f32 - 1.0) * 8.0) / col_count as f32
        } else {
            content_w
        };
        let x0 = margin_x + col_idx as f32 * (col_w + 8.0);
        let x1 = x0 + col_w;

        if trimmed.is_empty() {
            cur_y += 3.2;
            continue;
        }
        if trimmed == "---" || trimmed == "\\pagebreak" {
            nb.pages.push(Page::new(header.paper_size, header.paper, PaperTheme::White));
            page_idx = nb.pages.len() - 1;
            cur_y = margin_top;
            col_count = 1;
            col_idx = 0;
            continue;
        }
        if let Some(directive) = trimmed.strip_prefix(":::") {
            let dir = directive.trim().to_ascii_lowercase();
            if dir.is_empty() {
                if let Some(kind) = callout_kind.take() {
                    let accent = match kind.as_str() {
                        "warning" | "caution" => RgbaColor::rgb(220, 38, 38),
                        "tip" => RgbaColor::rgb(22, 163, 74),
                        _ => header.accent,
                    };
                    let box_sh = VectorShape::simple(
                        ShapeKind::Rectangle,
                        vec![(x0 - 2.0, callout_top_y - 2.0), (x1 + 1.0, cur_y + 1.0)],
                        accent,
                        Some(RgbaColor::new(accent.r, accent.g, accent.b, 20)),
                        0.6,
                    );
                    nb.pages[page_idx].shapes.push(box_sh);
                    cur_y += 4.5;
                } else if col_count > 1 {
                    cur_y = col_max_y.max(cur_y) + 4.0;
                    col_count = 1;
                    col_idx = 0;
                }
            } else if let Some(n_str) = dir.strip_prefix("columns") {
                col_count = n_str.trim().parse::<usize>().unwrap_or(2).clamp(2, 3);
                col_idx = 0;
                col_top_y = cur_y;
                col_max_y = cur_y;
            } else if dir == "next" || dir == "col" {
                col_max_y = col_max_y.max(cur_y);
                if col_idx + 1 < col_count {
                    col_idx += 1;
                    cur_y = col_top_y;
                }
            } else {
                callout_kind = Some(dir.clone());
                callout_top_y = cur_y;
                ensure_space(&mut nb, &mut page_idx, &mut cur_y, 14.0);
                let label = dir.to_uppercase();
                cur_y = write_handwritten_line(
                    &mut nb.pages[page_idx],
                    &label,
                    x0 + 2.0,
                    cur_y + 1.0,
                    x1 - 2.0,
                    3.4,
                    header.accent,
                    header.highlight,
                    header.accent,
                    0.5,
                    false,
                    &mut rng,
                );
            }
            continue;
        }
        if let Some(fence_lang) = trimmed.strip_prefix("```") {
            let lang = fence_lang.trim().to_ascii_lowercase();
            let mut block_lines = Vec::new();
            while i < lines.len() {
                let l = lines[i].trim_end_matches('\r');
                i += 1;
                if l.trim_start().starts_with("```") {
                    break;
                }
                block_lines.push(l.to_owned());
            }
            if lang == "draw" || lang == "diagram" || lang == "flowchart" {
                ensure_space(&mut nb, &mut page_idx, &mut cur_y, 68.0);
                cur_y = render_draw_block(
                    &mut nb.pages[page_idx],
                    &block_lines,
                    x0,
                    cur_y,
                    col_w,
                    header.accent,
                    &mut rng,
                );
            } else {
                let code_h = (block_lines.len().max(1) as f32 * 4.8 + 8.0).min(120.0);
                ensure_space(&mut nb, &mut page_idx, &mut cur_y, code_h + 4.0);
                let frame = VectorShape::simple(
                    ShapeKind::Rectangle,
                    vec![(x0, cur_y), (x1, cur_y + code_h)],
                    RgbaColor::new(100, 116, 139, 140),
                    Some(RgbaColor::new(241, 245, 249, 220)),
                    0.4,
                );
                nb.pages[page_idx].shapes.push(frame);
                nb.pages[page_idx].text_boxes.push(TextBox {
                    id: Uuid::new_v4(),
                    x: x0 + 3.0,
                    y: cur_y + 2.5,
                    width: (col_w - 6.0).max(20.0),
                    height: (code_h - 4.0).max(10.0),
                    text: block_lines.join("\n"),
                    font_size_pt: 9.5,
                    color: RgbaColor::rgb(30, 41, 59),
                    ..Default::default()
                });
                cur_y += code_h + 4.0;
            }
            if col_count > 1 {
                col_max_y = col_max_y.max(cur_y);
            }
            continue;
        }
        if trimmed.starts_with('|') && trimmed.ends_with('|') {
            let mut rows = Vec::new();
            let parse_cells = |l: &str| -> Vec<String> {
                l.trim().trim_matches('|').split('|').map(|c| c.trim().to_owned()).collect()
            };
            rows.push(parse_cells(trimmed));
            while i < lines.len() {
                let nxt = lines[i].trim();
                if nxt.starts_with('|') && nxt.ends_with('|') {
                    i += 1;
                    let cells = parse_cells(nxt);
                    let is_sep = cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
                    if !is_sep {
                        rows.push(cells);
                    }
                } else {
                    break;
                }
            }
            let ncols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let cell_w = col_w / ncols as f32;
            let row_h = 7.5f32;
            let tbl_h = rows.len() as f32 * row_h;
            ensure_space(&mut nb, &mut page_idx, &mut cur_y, tbl_h + 6.0);
            let tbl_y0 = cur_y;
            for (ri, row) in rows.iter().enumerate() {
                let ry = tbl_y0 + ri as f32 * row_h;
                nb.pages[page_idx].shapes.push(VectorShape::simple(
                    ShapeKind::Line,
                    vec![(x0, ry), (x1, ry)],
                    RgbaColor::new(71, 85, 105, 160),
                    None,
                    if ri <= 1 { 0.55 } else { 0.35 },
                ));
                for (ci, cell) in row.iter().enumerate() {
                    let cx = x0 + ci as f32 * cell_w + 1.5;
                    let _ = write_handwritten_line(
                        &mut nb.pages[page_idx],
                        cell,
                        cx,
                        ry + 1.8,
                        cx + cell_w - 2.5,
                        3.0,
                        if ri == 0 { header.accent } else { ink },
                        header.highlight,
                        header.accent,
                        if ri == 0 { 0.48 } else { 0.38 },
                        false,
                        &mut rng,
                    );
                }
            }
            nb.pages[page_idx].shapes.push(VectorShape::simple(
                ShapeKind::Line,
                vec![(x0, tbl_y0 + tbl_h), (x1, tbl_y0 + tbl_h)],
                RgbaColor::new(71, 85, 105, 160),
                None,
                0.45,
            ));
            cur_y = tbl_y0 + tbl_h + 5.0;
            continue;
        }
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=3).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            let raw_h = trimmed[hashes + 1..].trim();
            let underline = raw_h.contains("{underline}");
            let clean_h = raw_h.replace("{underline}", "").trim().to_owned();
            let (h_mm, w_mm, col) = match hashes {
                1 => (6.2, 0.68, header.accent),
                2 => (4.8, 0.55, header.accent),
                _ => (4.0, 0.48, ink),
            };
            ensure_space(&mut nb, &mut page_idx, &mut cur_y, h_mm * 2.2);
            cur_y = write_handwritten_line(
                &mut nb.pages[page_idx],
                &clean_h,
                x0,
                cur_y,
                x1,
                h_mm,
                col,
                header.highlight,
                header.accent,
                w_mm,
                underline,
                &mut rng,
            ) + 1.8;
            continue;
        }

        let (indent_x, line_text) = if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            (4.5, format!("• {rest}"))
        } else {
            (0.0, trimmed.to_owned())
        };
        ensure_space(&mut nb, &mut page_idx, &mut cur_y, 10.0);
        cur_y = write_handwritten_line(
            &mut nb.pages[page_idx],
            &line_text,
            x0 + indent_x,
            cur_y,
            x1,
            3.6,
            ink,
            header.highlight,
            header.accent,
            0.42,
            false,
            &mut rng,
        );
        if col_count > 1 {
            col_max_y = col_max_y.max(cur_y);
        }
    }

    for p in &mut nb.pages {
        p.bump_ink();
        p.bump_shape();
    }
    nb
}

/// Export a NoteSys `Notebook` into a portable `.inkside` document.
pub fn export_notebook_to_inkside(nb: &Notebook) -> String {
    let paper = match nb.default_template {
        PaperTemplate::Blank => "blank",
        PaperTemplate::RuledNarrow | PaperTemplate::RuledWide => "ruled",
        PaperTemplate::Dotted | PaperTemplate::DottedFive | PaperTemplate::DottedSeven => "dotted",
        PaperTemplate::Cornell => "cornell",
        _ => "grid",
    };
    let lang = nb.frontmatter.get("lang").map(String::as_str).unwrap_or("en");
    let mut out = format!(
        "---\ninkside: 1\nlang: {lang}\npaper: {paper}\naccent: blue\ntitle: \"{}\"\n---\n\n# {} {{underline}}\n\n",
        nb.title.replace('"', "\\\""),
        nb.title
    );

    if !nb.flow_text.trim().is_empty() {
        out.push_str(nb.flow_text.trim());
        out.push('\n');
    }

    for (pi, page) in nb.pages.iter().enumerate() {
        if pi > 0 {
            out.push_str("\n---\n\n");
        }
        for blk in &page.blocks {
            if !blk.text.trim().is_empty() {
                out.push_str(blk.text.trim());
                out.push_str("\n\n");
            }
        }
        for tb in &page.text_boxes {
            if !tb.text.trim().is_empty() {
                out.push_str(tb.text.trim());
                out.push_str("\n\n");
            }
        }
        for span in &page.recognized_ink {
            if !span.text.trim().is_empty() {
                out.push_str(span.text.trim());
                out.push('\n');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_inkside_sheet_into_editable_strokes_shapes_and_searchable_ink() {
        let sample = r#"---
inkside: 1
lang: de
paper: grid
accent: teal
highlight: blue
---
# Ohm's law {underline}
Finds $U = R \cdot I$ in a ==closed== circuit.

::: columns 2
```draw
size: 100 x 62
bat = battery at (40, 12)
r = resistor at (50, 38)
wire bat.b r.a
label bat "9V" right
```
::: next
| Größe | Einheit |
| --- | --- |
| U | Volt |
:::

::: warning
Never short-circuit a battery!
:::
"#;
        let nb = parse_inkside_to_notebook(sample, "Fallback", None, "Personal");
        assert_eq!(nb.title, "Ohm's law");
        assert_eq!(nb.default_template, PaperTemplate::Grid);
        assert!(!nb.pages[0].strokes.is_empty(), "must produce editable pen strokes");
        assert!(
            nb.pages[0].strokes.iter().any(|s| s.tool == PenTool::Highlighter),
            "==closed== must emit native highlighter stroke"
        );
        assert!(!nb.pages[0].shapes.is_empty(), "draw/table/warning must emit native vector shapes");
        assert!(
            nb.pages[0].recognized_ink.iter().any(|r| r.text.contains("Ohm")),
            "handwritten strokes must be searchable via recognized_ink"
        );

        let exported = export_notebook_to_inkside(&nb);
        assert!(exported.contains("inkside: 1"));
        assert!(exported.contains("# Ohm's law {underline}"));
    }
}
