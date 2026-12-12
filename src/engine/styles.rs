//! Paragraph styles for text documents.
//!
//! The document stores character formatting only (`CharStyle` runs). A named style such as
//! "Heading 2" is applied as a fixed *signature* of size, weight, colour, font and background, and
//! recognised again by reading the paragraph's first character. That keeps the saved format
//! unchanged (every existing document still opens) while giving the outline, the table of
//! contents, and the DOCX and Markdown exporters real semantic styles to work with.
//!
//! The signatures are unique, so a paragraph is never mistaken for another style.

use super::richtext::{BOLD, CharStyle, ITALIC, lines_in, rgb_u32};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParaStyle {
    Normal,
    Title,
    Subtitle,
    /// Heading level 1..=6.
    Heading(u8),
    Quote,
    Callout,
    Code,
    /// A row of a table: `| cell | cell |`. Consecutive rows form one table.
    Table,
}

impl ParaStyle {
    /// Every style, in the order the style picker lists them.
    pub const ALL: [ParaStyle; 13] = [
        ParaStyle::Normal,
        ParaStyle::Title,
        ParaStyle::Subtitle,
        ParaStyle::Heading(1),
        ParaStyle::Heading(2),
        ParaStyle::Heading(3),
        ParaStyle::Heading(4),
        ParaStyle::Heading(5),
        ParaStyle::Heading(6),
        ParaStyle::Quote,
        ParaStyle::Callout,
        ParaStyle::Code,
        ParaStyle::Table,
    ];

    pub fn label(self) -> String {
        match self {
            Self::Normal => "Normal".into(),
            Self::Title => "Title".into(),
            Self::Subtitle => "Subtitle".into(),
            Self::Heading(n) => format!("Heading {n}"),
            Self::Quote => "Blockquote".into(),
            Self::Callout => "Callout Box".into(),
            Self::Code => "Code Block".into(),
            Self::Table => "Table".into(),
        }
    }

    /// The name of the matching Word style.
    pub fn word_id(self) -> String {
        match self {
            Self::Normal => "Normal".into(),
            Self::Title => "Title".into(),
            Self::Subtitle => "Subtitle".into(),
            Self::Heading(n) => format!("Heading{n}"),
            Self::Quote => "Quote".into(),
            Self::Callout => "Callout".into(),
            Self::Code => "Code".into(),
            Self::Table => "NoteSysTable".into(),
        }
    }

    pub fn from_word_id(id: &str) -> Option<Self> {
        Some(match id {
            "Normal" | "BodyText" => Self::Normal,
            "Title" => Self::Title,
            "Subtitle" => Self::Subtitle,
            "Quote" | "IntenseQuote" | "BlockText" => Self::Quote,
            "Callout" => Self::Callout,
            "Code" | "HTMLPreformatted" => Self::Code,
            "NoteSysTable" => Self::Table,
            h if h.starts_with("Heading") => {
                let n: u8 = h[7..].parse().ok()?;
                if (1..=6).contains(&n) { Self::Heading(n) } else { return None }
            }
            _ => return None,
        })
    }

    /// Heading depth for outlines: Title is 0, Heading n is n, anything else has none.
    pub fn outline_level(self) -> Option<u8> {
        match self {
            Self::Title => Some(0),
            Self::Heading(n) => Some(n),
            _ => None,
        }
    }

    /// Formatting applied to a paragraph of this style.
    pub fn signature(self) -> CharStyle {
        let c = |r, g, b| rgb_u32([r, g, b]);
        let (size_pt, flags, color, font, bg) = match self {
            Self::Normal => (0, 0, 0, 0, 0),
            Self::Title => (28, BOLD, c(31, 78, 140), 0, 0),
            Self::Subtitle => (16, ITALIC, c(84, 110, 150), 0, 0),
            Self::Heading(1) => (20, BOLD, c(31, 78, 140), 0, 0),
            Self::Heading(2) => (16, BOLD, c(46, 116, 181), 0, 0),
            Self::Heading(3) => (13, BOLD, c(84, 110, 150), 0, 0),
            Self::Heading(4) => (12, BOLD, c(96, 120, 150), 0, 0),
            Self::Heading(5) => (11, BOLD, c(120, 134, 156), 0, 0),
            Self::Heading(_) => (11, BOLD | ITALIC, c(120, 134, 156), 0, 0),
            Self::Quote => (0, ITALIC, c(96, 104, 120), 0, 0),
            Self::Callout => (0, 0, c(30, 70, 120), 0, c(225, 236, 250)),
            Self::Code => (10, 0, c(170, 40, 90), 1, c(238, 240, 245)),
            Self::Table => (10, 0, c(60, 70, 92), 1, c(244, 246, 250)),
        };
        CharStyle { flags, size_pt, font, color, bg, spacing: 0 }
    }

    /// Recognise a style from one character's formatting. Extra formatting on top (for example
    /// an underline) does not hide the style; only a changed size, colour or font does.
    pub fn classify(c: &CharStyle) -> Self {
        Self::ALL
            .into_iter()
            .filter(|s| *s != Self::Normal)
            .find(|s| {
                let sig = s.signature();
                c.size_pt == sig.size_pt && c.color == sig.color && c.font == sig.font && c.bg == sig.bg && (c.flags & (BOLD | ITALIC)) == (sig.flags & (BOLD | ITALIC))
            })
            .unwrap_or(Self::Normal)
    }
}

/// One paragraph: char range `[start, end)` and its style.
#[derive(Debug, Clone, PartialEq)]
pub struct Paragraph {
    pub start: usize,
    pub end: usize,
    pub style: ParaStyle,
}

/// Split the text into paragraphs (one per line) with their styles.
pub fn paragraphs(text: &str, attrs: &[CharStyle]) -> Vec<Paragraph> {
    lines_in(text, 0, usize::MAX / 2)
        .into_iter()
        .map(|(a, b)| {
            let style = if a < b { attrs.get(a).map(ParaStyle::classify).unwrap_or(ParaStyle::Normal) } else { ParaStyle::Normal };
            Paragraph { start: a, end: b, style }
        })
        .collect()
}

/// A heading in the document outline.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineEntry {
    /// 0 = Title, 1..=6 = headings.
    pub level: u8,
    pub title: String,
    /// Char index of the heading's first character, for jumping to it.
    pub start: usize,
}

pub fn outline(text: &str, attrs: &[CharStyle]) -> Vec<OutlineEntry> {
    let chars: Vec<char> = text.chars().collect();
    paragraphs(text, attrs)
        .into_iter()
        .filter_map(|p| {
            let level = p.style.outline_level()?;
            let title: String = chars[p.start..p.end.min(chars.len())].iter().collect::<String>().trim().to_owned();
            (!title.is_empty()).then_some(OutlineEntry { level, title, start: p.start })
        })
        .collect()
}

/// Hierarchical numbers for outline entries ("1", "1.1", "1.2", "2" ...). The Title is unnumbered.
pub fn number_outline(entries: &[OutlineEntry]) -> Vec<String> {
    let mut counters = [0u32; 6];
    entries
        .iter()
        .map(|e| {
            if e.level == 0 {
                return String::new();
            }
            let l = (e.level as usize - 1).min(5);
            counters[l] += 1;
            for c in counters.iter_mut().skip(l + 1) {
                *c = 0;
            }
            // A heading deeper than any seen so far still gets a sensible number.
            let upto: Vec<String> = counters[..=l].iter().map(|c| c.max(&1).to_string()).collect();
            upto.join(".")
        })
        .collect()
}

/// The text of a table of contents for `entries`: one line per heading, indented by depth.
pub fn toc_text(entries: &[OutlineEntry]) -> String {
    let nums = number_outline(entries);
    let mut out = String::new();
    for (e, n) in entries.iter().zip(&nums) {
        if e.level == 0 {
            continue;
        }
        out.push_str(&"    ".repeat(e.level as usize - 1));
        out.push_str(n);
        out.push_str("  ");
        out.push_str(&e.title);
        out.push('\n');
    }
    out
}

// ---- tables ------------------------------------------------------------------------------------

/// Cells of one table row line: `| a | b |` gives `["a", "b"]`. `\|` is a literal bar.
pub fn parse_table_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').filter(|_| !t.ends_with("\\|")).unwrap_or(t);
    let mut cells = vec![String::new()];
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&'|') => {
                if let Some(c) = cells.last_mut() { c.push('|'); }
                it.next();
            }
            '|' => cells.push(String::new()),
            c => if let Some(cell) = cells.last_mut() { cell.push(c); },
        }
    }
    cells.into_iter().map(|c| c.trim().to_owned()).collect()
}

/// True for the `| --- | :---: |` line that marks the row above it as the header.
pub fn is_separator_row(cells: &[String]) -> bool {
    !cells.is_empty() && cells.iter().all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':')) && c.contains('-'))
}

/// A table of `rows` x `cols` as aligned text lines: a header, its separator and empty rows.
pub fn new_table_text(rows: usize, cols: usize) -> String {
    let (rows, cols) = (rows.clamp(1, 50), cols.clamp(1, 12));
    let cell = |s: &str| format!(" {s:<10} ");
    let line = |f: &dyn Fn(usize) -> String| format!("|{}|", (0..cols).map(f).collect::<Vec<_>>().join("|"));
    let mut out = vec![line(&|c| cell(&format!("Column {}", c + 1)))];
    out.push(line(&|_| format!(" {} ", "-".repeat(10))));
    for _ in 1..rows {
        out.push(line(&|_| cell("")));
    }
    out.join("\n")
}

// ---- footnotes ---------------------------------------------------------------------------------

/// A footnote definition: the paragraph `[^id]: text`.
#[derive(Debug, Clone, PartialEq)]
pub struct FootnoteDef {
    pub id: String,
    pub text: String,
    /// Index of its paragraph in [`paragraphs`].
    pub paragraph: usize,
}

fn def_head(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("[^")?;
    let end = rest.find("]:")?;
    let id = &rest[..end];
    (!id.is_empty() && !id.contains(['[', ']', ' '])).then(|| (id, rest[end + 2..].trim_start()))
}

pub fn footnote_defs(text: &str) -> Vec<FootnoteDef> {
    text.split('\n')
        .enumerate()
        .filter_map(|(i, l)| def_head(l).map(|(id, t)| FootnoteDef { id: id.to_owned(), text: t.to_owned(), paragraph: i }))
        .collect()
}

/// The lowest number not yet used by a numeric footnote id.
pub fn next_footnote_number(text: &str) -> u32 {
    let used: std::collections::HashSet<u32> = footnote_defs(text).iter().filter_map(|d| d.id.parse().ok()).collect();
    (1..=u32::MAX).find(|n| !used.contains(n)).unwrap_or(u32::MAX)
}

/// Words, characters (with and without spaces), sentences, paragraphs and reading time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Counts {
    pub words: usize,
    pub chars: usize,
    pub chars_no_spaces: usize,
    pub sentences: usize,
    pub paragraphs: usize,
    pub reading_minutes: f32,
}

pub fn counts(text: &str) -> Counts {
    let words = text.split_whitespace().count();
    // A sentence ends at . ! or ? followed by whitespace or the end; runs of terminators count once.
    let chars: Vec<char> = text.chars().collect();
    let mut sentences = 0;
    let mut i = 0;
    while i < chars.len() {
        if matches!(chars[i], '.' | '!' | '?' | '\u{2026}') {
            let mut j = i;
            while j + 1 < chars.len() && matches!(chars[j + 1], '.' | '!' | '?' | '"' | '\u{201d}' | ')') {
                j += 1;
            }
            if j + 1 >= chars.len() || chars[j + 1].is_whitespace() {
                sentences += 1;
            }
            i = j + 1;
        } else {
            i += 1;
        }
    }
    // Text that stops without a terminator still holds a final sentence.
    if words > 0 && !text.trim_end().ends_with(['.', '!', '?', '\u{2026}', '"', '\u{201d}', ')']) {
        sentences += 1;
    }
    Counts {
        words,
        chars: chars.len(),
        chars_no_spaces: chars.iter().filter(|c| !c.is_whitespace()).count(),
        sentences,
        paragraphs: text.split('\n').filter(|l| !l.trim().is_empty()).count(),
        reading_minutes: words as f32 / 230.0,
    }
}

/// "3 min read", "< 1 min read".
pub fn reading_time_label(minutes: f32) -> String {
    if minutes < 0.5 { "< 1 min read".into() } else { format!("{} min read", minutes.round().max(1.0) as u32) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(parts: &[(&str, ParaStyle)]) -> (String, Vec<CharStyle>) {
        let mut text = String::new();
        let mut attrs = Vec::new();
        for (i, (s, style)) in parts.iter().enumerate() {
            if i > 0 {
                text.push('\n');
                attrs.push(CharStyle::default());
            }
            text.push_str(s);
            attrs.extend(s.chars().map(|_| style.signature()));
        }
        (text, attrs)
    }

    #[test]
    fn every_style_is_recognised_from_its_own_signature() {
        for s in ParaStyle::ALL {
            assert_eq!(ParaStyle::classify(&s.signature()), s, "{s:?}");
        }
    }

    #[test]
    fn signatures_are_unique() {
        for (i, a) in ParaStyle::ALL.iter().enumerate() {
            for b in &ParaStyle::ALL[i + 1..] {
                assert_ne!(a.signature(), b.signature(), "{a:?} and {b:?} share a signature");
            }
        }
    }

    #[test]
    fn extra_character_formatting_does_not_hide_the_style() {
        let mut c = ParaStyle::Heading(2).signature();
        c.flags |= crate::engine::richtext::UNDERLINE;
        assert_eq!(ParaStyle::classify(&c), ParaStyle::Heading(2));
        c.size_pt = 17;
        assert_eq!(ParaStyle::classify(&c), ParaStyle::Normal, "a different size is a different style");
        assert_eq!(ParaStyle::classify(&CharStyle::default()), ParaStyle::Normal);
    }

    #[test]
    fn word_style_ids_round_trip() {
        for s in ParaStyle::ALL {
            assert_eq!(ParaStyle::from_word_id(&s.word_id()), Some(s), "{s:?}");
        }
        assert_eq!(ParaStyle::from_word_id("Heading7"), None);
        assert_eq!(ParaStyle::from_word_id("Heading0"), None);
        assert_eq!(ParaStyle::from_word_id("SomethingElse"), None);
    }

    #[test]
    fn the_outline_lists_headings_in_order_with_char_positions() {
        let (t, a) = doc(&[("My Report", ParaStyle::Title), ("Intro", ParaStyle::Heading(1)), ("body text", ParaStyle::Normal), ("Detail", ParaStyle::Heading(2)), ("Next", ParaStyle::Heading(1))]);
        let o = outline(&t, &a);
        assert_eq!(o.iter().map(|e| (e.level, e.title.as_str())).collect::<Vec<_>>(), vec![(0, "My Report"), (1, "Intro"), (2, "Detail"), (1, "Next")]);
        let chars: Vec<char> = t.chars().collect();
        for e in &o {
            assert!(chars[e.start..].iter().collect::<String>().starts_with(&e.title), "{e:?} points at its own text");
        }
        assert!(outline("no headings here", &[CharStyle::default(); 16]).is_empty());
        assert!(outline("", &[]).is_empty());
    }

    #[test]
    fn numbering_restarts_under_each_parent() {
        let mk = |l| OutlineEntry { level: l, title: "x".into(), start: 0 };
        let e = [mk(0), mk(1), mk(2), mk(2), mk(3), mk(1), mk(2)];
        assert_eq!(number_outline(&e), vec!["", "1", "1.1", "1.2", "1.2.1", "2", "2.1"]);
        // Skipping a level (an H3 straight under an H1) still produces a valid number.
        assert_eq!(number_outline(&[mk(1), mk(3)]), vec!["1", "1.1.1"]);
    }

    #[test]
    fn the_table_of_contents_is_indented_and_numbered_and_skips_the_title() {
        let (t, a) = doc(&[("Title", ParaStyle::Title), ("One", ParaStyle::Heading(1)), ("Sub", ParaStyle::Heading(2)), ("Two", ParaStyle::Heading(1))]);
        assert_eq!(toc_text(&outline(&t, &a)), "1  One\n    1.1  Sub\n2  Two\n");
    }

    #[test]
    fn counts_cover_words_sentences_paragraphs_and_reading_time() {
        let c = counts("Hello world. How are you? Fine!\n\nSecond paragraph here");
        assert_eq!(c.words, 9);
        assert_eq!(c.sentences, 4, "three terminated sentences plus the unterminated tail");
        assert_eq!(c.paragraphs, 2);
        assert!(c.chars > c.chars_no_spaces);
        assert!((c.reading_minutes - 9.0 / 230.0).abs() < 1e-6);
        assert_eq!(counts("Wait... what?!").sentences, 2, "runs of punctuation end one sentence");
        assert_eq!(counts("Version 3.14 is out.").sentences, 1, "a decimal point is not a sentence end");
        let empty = counts("");
        assert_eq!((empty.words, empty.sentences, empty.paragraphs), (0, 0, 0));
    }

    #[test]
    fn table_rows_parse_with_escaped_bars_and_ragged_edges() {
        assert_eq!(parse_table_row("| a | b |"), vec!["a", "b"]);
        assert_eq!(parse_table_row("a | b"), vec!["a", "b"], "outer bars are optional");
        assert_eq!(parse_table_row("| x \\| y | z |"), vec!["x | y", "z"], "an escaped bar stays in the cell");
        assert_eq!(parse_table_row("|  |  |"), vec!["", ""], "empty cells are kept");
        assert!(is_separator_row(&parse_table_row("| --- | :---: | ---: |")));
        assert!(!is_separator_row(&parse_table_row("| a | --- |")));
        assert!(!is_separator_row(&parse_table_row("| | |")));
    }

    #[test]
    fn a_new_table_has_a_header_a_separator_and_the_requested_rows() {
        let t = new_table_text(4, 3);
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 5, "header, separator, 3 body rows");
        assert_eq!(parse_table_row(lines[0]).len(), 3);
        assert!(is_separator_row(&parse_table_row(lines[1])));
        assert!(lines.iter().all(|l| l.chars().count() == lines[0].chars().count()), "columns line up in monospace");
        assert_eq!(new_table_text(0, 99).lines().next().map(|l| parse_table_row(l).len()), Some(12), "sizes are clamped");
    }

    #[test]
    fn footnote_definitions_are_found_and_numbered() {
        let t = "Body[^1] and more[^note].\n[^1]: First note.\nplain\n[^note]: Named note  ";
        let d = footnote_defs(t);
        assert_eq!(d.iter().map(|d| (d.id.as_str(), d.text.as_str(), d.paragraph)).collect::<Vec<_>>(), vec![("1", "First note.", 1), ("note", "Named note  ", 3)]);
        assert_eq!(next_footnote_number(t), 2);
        assert_eq!(next_footnote_number(""), 1);
        assert_eq!(next_footnote_number("[^1]: a\n[^2]: b\n[^4]: d"), 3, "fills gaps");
        assert!(footnote_defs("[^]: nothing\n[^a b]: nope\n[^1] no colon").is_empty());
    }

    #[test]
    fn reading_time_labels_are_friendly() {
        assert_eq!(reading_time_label(0.1), "< 1 min read");
        assert_eq!(reading_time_label(0.8), "1 min read");
        assert_eq!(reading_time_label(4.4), "4 min read");
    }
}
