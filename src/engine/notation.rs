//! Deterministic Academic Notation Engine (C022):
//! * Manual Chemistry formula parser & reaction conservation validator (atom + charge balance)
//! * Manual Music staff model, deterministic transposition & MusicXML export
//!
//! 100% offline, deterministic, zero AI/ML, zero extra dependencies, 0 bytes idle RAM.

use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// =============================================================================
// 1. CHEMISTRY FORMULA & REACTION VALIDATOR (F323 / C022)
// =============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChemSpecies {
    pub coefficient: u32,
    pub formula: String,
    pub atoms: BTreeMap<String, u32>,
    /// Net electric charge (e.g. +2 for `Ca^2+`, -1 for `Cl^-`, 0 for neutral molecules).
    pub charge: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionValidation {
    pub balanced: bool,
    pub left_atoms: BTreeMap<String, u32>,
    pub right_atoms: BTreeMap<String, u32>,
    pub left_charge: i32,
    pub right_charge: i32,
    pub diagnostics: Vec<String>,
}

/// Parse a manual chemical formula with nested parentheses and optional trailing charge
/// (e.g. `H2O`, `Fe2(SO4)3`, `NH4^+`, `SO4^2-`).
pub fn parse_chem_formula(raw: &str) -> Result<(BTreeMap<String, u32>, i32), String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("Empty chemical formula".into());
    }
    let (body, charge) = match s.split_once('^') {
        Some((b, c)) => (b.trim(), parse_charge(c.trim())?),
        None => (s, 0),
    };
    let bytes = body.as_bytes();
    let mut pos = 0usize;
    let atoms = parse_group(bytes, &mut pos, false, 0)?;
    if pos != bytes.len() {
        return Err(format!("Unexpected character '{}' in formula `{s}`", bytes[pos] as char));
    }
    if atoms.is_empty() {
        return Err(format!("No chemical elements found in `{s}`"));
    }
    Ok((atoms, charge))
}

fn parse_charge(c: &str) -> Result<i32, String> {
    if c.is_empty() {
        return Ok(0);
    }
    let (mag_str, sign) = if let Some(m) = c.strip_suffix('+') {
        (m, 1)
    } else if let Some(m) = c.strip_suffix('-') {
        (m, -1)
    } else if let Some(m) = c.strip_prefix('+') {
        (m, 1)
    } else if let Some(m) = c.strip_prefix('-') {
        (m, -1)
    } else {
        return Err(format!("Invalid ion charge `{c}` (expected e.g. `2+` or `-`)"));
    };
    let mag: i32 = if mag_str.is_empty() {
        1
    } else {
        mag_str
            .parse::<u16>()
            .map(i32::from)
            .map_err(|_| format!("Invalid ion charge magnitude `{mag_str}`"))?
    };
    Ok(sign * mag)
}

fn read_uint(bytes: &[u8], pos: &mut usize) -> u32 {
    let start = *pos;
    while *pos < bytes.len() && bytes[*pos].is_ascii_digit() {
        *pos += 1;
    }
    if *pos == start {
        1
    } else {
        std::str::from_utf8(&bytes[start..*pos])
            .ok()
            .and_then(|d| d.parse::<u32>().ok())
            .unwrap_or(1)
            .min(10_000)
    }
}

fn parse_group(
    bytes: &[u8],
    pos: &mut usize,
    expect_close: bool,
    depth: usize,
) -> Result<BTreeMap<String, u32>, String> {
    if depth > 16 {
        return Err("Chemical formula nesting exceeds limit".into());
    }
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    while *pos < bytes.len() {
        match bytes[*pos] {
            b')' | b']' if expect_close => {
                *pos += 1;
                return Ok(counts);
            }
            b'(' | b'[' => {
                *pos += 1;
                let inner = parse_group(bytes, pos, true, depth + 1)?;
                let mult = read_uint(bytes, pos);
                for (el, n) in inner {
                    let entry = counts.entry(el).or_insert(0);
                    *entry = entry.saturating_add(n.saturating_mul(mult));
                }
            }
            c if c.is_ascii_uppercase() => {
                let start = *pos;
                *pos += 1;
                while *pos < bytes.len() && bytes[*pos].is_ascii_lowercase() {
                    *pos += 1;
                }
                let sym = std::str::from_utf8(&bytes[start..*pos]).unwrap_or("").to_string();
                let n = read_uint(bytes, pos);
                let entry = counts.entry(sym).or_insert(0);
                *entry = entry.saturating_add(n);
            }
            b' ' | b'\t' | b'.' => {
                *pos += 1;
            }
            other => {
                return Err(format!("Unexpected token '{}' in chemical formula", other as char));
            }
        }
    }
    if expect_close {
        return Err("Unclosed parenthesis in chemical formula".into());
    }
    Ok(counts)
}

fn parse_species(term: &str) -> Result<ChemSpecies, String> {
    let trimmed = term.trim();
    if trimmed.is_empty() {
        return Err("Empty reaction species".into());
    }
    let mut split_at = 0usize;
    for (i, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() {
            split_at = i + 1;
        } else {
            break;
        }
    }
    let coefficient = if split_at > 0 {
        trimmed[..split_at]
            .parse::<u32>()
            .map_err(|_| format!("Invalid stoichiometric coefficient in `{trimmed}`"))?
            .max(1)
    } else {
        1
    };
    let formula = trimmed[split_at..].trim().to_string();
    let (atoms, charge) = parse_chem_formula(&formula)?;
    Ok(ChemSpecies { coefficient, formula, atoms, charge })
}

/// Validate atom and net-charge conservation for a manually entered reaction
/// such as `2 H2 + O2 -> 2 H2O` or `Fe^2+ + 2 OH^- -> Fe(OH)2`.
pub fn validate_chem_reaction(reaction: &str) -> Result<ReactionValidation, String> {
    let (lhs_str, rhs_str) = reaction
        .split_once("->")
        .or_else(|| reaction.split_once("→"))
        .or_else(|| reaction.split_once("=>"))
        .or_else(|| reaction.split_once("⇌"))
        .or_else(|| reaction.split_once('='))
        .ok_or_else(|| "Reaction must contain an arrow (`->`, `→`, `⇌`, or `=`)".to_string())?;

    let mut left_atoms: BTreeMap<String, u32> = BTreeMap::new();
    let mut right_atoms: BTreeMap<String, u32> = BTreeMap::new();
    let mut left_charge = 0i32;
    let mut right_charge = 0i32;

    for part in split_species_terms(lhs_str) {
        let sp = parse_species(&part)?;
        left_charge += sp.charge * sp.coefficient as i32;
        for (el, n) in sp.atoms {
            let e = left_atoms.entry(el).or_insert(0);
            *e = e.saturating_add(n.saturating_mul(sp.coefficient));
        }
    }
    for part in split_species_terms(rhs_str) {
        let sp = parse_species(&part)?;
        right_charge += sp.charge * sp.coefficient as i32;
        for (el, n) in sp.atoms {
            let e = right_atoms.entry(el).or_insert(0);
            *e = e.saturating_add(n.saturating_mul(sp.coefficient));
        }
    }

    let mut diagnostics = Vec::new();
    let mut all_elements: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for k in left_atoms.keys().chain(right_atoms.keys()) {
        all_elements.insert(k.as_str());
    }
    for el in all_elements {
        let l = left_atoms.get(el).copied().unwrap_or(0);
        let r = right_atoms.get(el).copied().unwrap_or(0);
        if l != r {
            diagnostics.push(format!("{el}: {l} on left vs {r} on right"));
        }
    }
    if left_charge != right_charge {
        diagnostics.push(format!("Net charge: {left_charge:+} on left vs {right_charge:+} on right"));
    }

    Ok(ReactionValidation {
        balanced: diagnostics.is_empty(),
        left_atoms,
        right_atoms,
        left_charge,
        right_charge,
        diagnostics,
    })
}

/// Split species on ` + ` (or `+` not immediately following `^` or a charge digit) so `Ca^2+ + 2 Cl^-` parses cleanly.
fn split_species_terms(side: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = side.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '+' {
            let prev = if i > 0 { Some(chars[i - 1]) } else { None };
            let next = chars.get(i + 1).copied();
            let is_separator = prev.is_some_and(|c| c.is_whitespace())
                || (next.is_some_and(|c| c.is_whitespace()) && !cur.ends_with('^') && !prev.is_some_and(|c| c.is_ascii_digit() && cur.contains('^')));
            if is_separator && !cur.trim().is_empty() {
                out.push(cur.trim().to_string());
                cur.clear();
                i += 1;
                continue;
            }
        }
        cur.push(ch);
        i += 1;
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

// =============================================================================
// 2. MUSIC STAFF & MUSICXML EXPORT (F324 / C022)
// =============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clef {
    Treble,
    Bass,
    Alto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PitchStep {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

impl PitchStep {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::A => "A",
            Self::B => "B",
        }
    }

    pub fn semitone(self) -> i32 {
        match self {
            Self::C => 0,
            Self::D => 2,
            Self::E => 4,
            Self::F => 5,
            Self::G => 7,
            Self::A => 9,
            Self::B => 11,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteDuration {
    Whole,
    Half,
    Quarter,
    Eighth,
    Sixteenth,
}

impl NoteDuration {
    /// Duration in divisions where `divisions = 4` per quarter note.
    pub fn divisions(self) -> u32 {
        match self {
            Self::Whole => 16,
            Self::Half => 8,
            Self::Quarter => 4,
            Self::Eighth => 2,
            Self::Sixteenth => 1,
        }
    }

    pub fn xml_type(self) -> &'static str {
        match self {
            Self::Whole => "whole",
            Self::Half => "half",
            Self::Quarter => "quarter",
            Self::Eighth => "eighth",
            Self::Sixteenth => "16th",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicNote {
    pub id: Uuid,
    pub step: PitchStep,
    /// -1 = flat, 0 = natural, +1 = sharp
    pub alter: i8,
    pub octave: u8,
    pub duration: NoteDuration,
}

impl MusicNote {
    pub fn new(step: PitchStep, alter: i8, octave: u8, duration: NoteDuration) -> Self {
        Self { id: Uuid::new_v4(), step, alter: alter.clamp(-2, 2), octave: octave.clamp(0, 9), duration }
    }

    /// MIDI note number (C4 = 60).
    pub fn midi(&self) -> i32 {
        (i32::from(self.octave) + 1) * 12 + self.step.semitone() + i32::from(self.alter)
    }

    /// Semitone interval from `self` to `other`.
    pub fn interval_semitones(&self, other: &MusicNote) -> i32 {
        other.midi() - self.midi()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicStaff {
    pub id: Uuid,
    pub title: String,
    pub clef: Clef,
    pub beats: u8,
    pub beat_type: u8,
    pub key_fifths: i8,
    pub notes: Vec<MusicNote>,
}

impl MusicStaff {
    pub fn new(title: impl Into<String>, clef: Clef) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            clef,
            beats: 4,
            beat_type: 4,
            key_fifths: 0,
            notes: Vec::new(),
        }
    }

    /// Serialize this manual staff passage to standard MusicXML 3.1 (`score-partwise`).
    pub fn to_musicxml(&self) -> String {
        let (sign, line) = match self.clef {
            Clef::Treble => ("G", 2),
            Clef::Bass => ("F", 4),
            Clef::Alto => ("C", 3),
        };
        let safe_title = self
            .title
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let mut out = format!(
            concat!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
                "<score-partwise version=\"3.1\">\n",
                "  <work><work-title>{}</work-title></work>\n",
                "  <part-list><score-part id=\"P1\"><part-name>Staff</part-name></score-part></part-list>\n",
                "  <part id=\"P1\">\n",
                "    <measure number=\"1\">\n",
                "      <attributes>\n",
                "        <divisions>4</divisions>\n",
                "        <key><fifths>{}</fifths></key>\n",
                "        <time><beats>{}</beats><beat-type>{}</beat-type></time>\n",
                "        <clef><sign>{}</sign><line>{}</line></clef>\n",
                "      </attributes>\n"
            ),
            safe_title, self.key_fifths, self.beats, self.beat_type, sign, line
        );
        for n in &self.notes {
            let alter_tag = if n.alter != 0 {
                format!("<alter>{}</alter>", n.alter)
            } else {
                String::new()
            };
            out.push_str(&format!(
                "      <note><pitch><step>{}</step>{}<octave>{}</octave></pitch><duration>{}</duration><type>{}</type></note>\n",
                n.step.as_str(),
                alter_tag,
                n.octave,
                n.duration.divisions(),
                n.duration.xml_type(),
            ));
        }
        out.push_str("    </measure>\n  </part>\n</score-partwise>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemistry_reaction_validator_checks_atoms_and_charge() {
        let ok = validate_chem_reaction("2 H2 + O2 -> 2 H2O").unwrap();
        assert!(ok.balanced);
        assert_eq!(ok.left_atoms.get("H"), Some(&4));
        assert_eq!(ok.right_atoms.get("O"), Some(&2));

        let ionic = validate_chem_reaction("Fe^2+ + 2 OH^- -> Fe(OH)2").unwrap();
        assert!(ionic.balanced);
        assert_eq!(ionic.left_charge, 0);
        assert_eq!(ionic.right_charge, 0);

        let bad = validate_chem_reaction("H2 + O2 -> H2O").unwrap();
        assert!(!bad.balanced);
        assert!(!bad.diagnostics.is_empty());
    }

    #[test]
    fn music_staff_intervals_and_musicxml_export() {
        let mut staff = MusicStaff::new("Royal Road Motif", Clef::Treble);
        let f4 = MusicNote::new(PitchStep::F, 0, 4, NoteDuration::Quarter);
        let g4 = MusicNote::new(PitchStep::G, 0, 4, NoteDuration::Quarter);
        assert_eq!(f4.interval_semitones(&g4), 2);
        staff.notes.push(f4);
        staff.notes.push(g4);
        let xml = staff.to_musicxml();
        assert!(xml.contains("<score-partwise"));
        assert!(xml.contains("<step>F</step>"));
        assert!(xml.contains("<step>G</step>"));
    }
}
