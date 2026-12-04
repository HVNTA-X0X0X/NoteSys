use crate::models::canonical_ocr_pack;
use crate::types::{BlockKind, DocumentBlock};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

static DEFAULT_SPELL_EN: OnceLock<SpellCorrector> = OnceLock::new();
static DEFAULT_SPELL_DE: OnceLock<SpellCorrector> = OnceLock::new();
static DEFAULT_SPELL_FR: OnceLock<SpellCorrector> = OnceLock::new();
static DEFAULT_SPELL_ES: OnceLock<SpellCorrector> = OnceLock::new();
static DEFAULT_SPELL_LATIN: OnceLock<SpellCorrector> = OnceLock::new();

/// Unicode-aware SymSpell-style delete-neighborhood OCR spell-corrector with OCR-confusion weighting.
#[derive(Debug, Clone)]
pub struct SpellCorrector {
    /// Word (lowercased Unicode) -> rank (lower rank = higher frequency).
    words: HashMap<String, u32>,
    /// Delete variant (up to edit distance 2) -> candidate dictionary words.
    deletes: HashMap<String, Vec<String>>,
    max_edit_distance: usize,
}

fn load_wordlist_into(sc: &mut SpellCorrector, raw: &str, rank_offset: u32) {
    for (rank, line) in raw.lines().enumerate() {
        let w = line.trim().to_lowercase();
        if w.chars().count() >= 2 && w.chars().all(|c| c.is_alphabetic()) {
            sc.insert_word(&w, rank_offset.saturating_add(rank as u32));
        }
    }
}

impl SpellCorrector {
    pub fn default_english() -> &'static Self {
        DEFAULT_SPELL_EN.get_or_init(|| {
            let mut sc = Self::new(2);
            load_wordlist_into(&mut sc, include_str!("wordlist_en.txt"), 0);
            sc
        })
    }

    pub fn default_german() -> &'static Self {
        DEFAULT_SPELL_DE.get_or_init(|| {
            let mut sc = Self::new(2);
            load_wordlist_into(&mut sc, include_str!("wordlist_de.txt"), 0);
            sc
        })
    }

    pub fn default_french() -> &'static Self {
        DEFAULT_SPELL_FR.get_or_init(|| {
            let mut sc = Self::new(2);
            load_wordlist_into(&mut sc, include_str!("wordlist_fr.txt"), 0);
            sc
        })
    }

    pub fn default_spanish() -> &'static Self {
        DEFAULT_SPELL_ES.get_or_init(|| {
            let mut sc = Self::new(2);
            load_wordlist_into(&mut sc, include_str!("wordlist_es.txt"), 0);
            sc
        })
    }

    /// Combined EN + DE + FR + ES Latin dictionary for multilingual / bilingual European notes.
    pub fn default_multilingual_latin() -> &'static Self {
        DEFAULT_SPELL_LATIN.get_or_init(|| {
            let mut sc = Self::new(2);
            load_wordlist_into(&mut sc, include_str!("wordlist_en.txt"), 0);
            load_wordlist_into(&mut sc, include_str!("wordlist_de.txt"), 0);
            load_wordlist_into(&mut sc, include_str!("wordlist_fr.txt"), 0);
            load_wordlist_into(&mut sc, include_str!("wordlist_es.txt"), 0);
            sc
        })
    }

    /// Select the safe built-in spell-corrector for `language`.
    /// Returns `None` for non-Latin scripts (CJK, Arabic, Cyrillic, Greek, Indic, Thai) so
    /// Latin dictionaries never corrupt non-Latin OCR output.
    pub fn for_language(language: &str) -> Option<&'static Self> {
        let lower = language.trim().to_ascii_lowercase();
        if matches!(lower.as_str(), "de" | "deu" | "ger" | "german" | "deutsch" | "deu_latn") {
            return Some(Self::default_german());
        }
        if matches!(
            lower.as_str(),
            "fr" | "fra" | "fre" | "french" | "francais" | "français" | "fra_latn"
        ) {
            return Some(Self::default_french());
        }
        if matches!(
            lower.as_str(),
            "es" | "spa" | "spanish" | "espanol" | "español" | "spa_latn"
        ) {
            return Some(Self::default_spanish());
        }
        match canonical_ocr_pack(&lower).as_str() {
            "english" => Some(Self::default_english()),
            "latin" => Some(Self::default_multilingual_latin()),
            _ => None,
        }
    }

    pub fn new(max_edit_distance: usize) -> Self {
        Self {
            words: HashMap::new(),
            deletes: HashMap::new(),
            max_edit_distance: max_edit_distance.clamp(1, 2),
        }
    }

    /// Add custom domain/note-taking vocabulary (given top priority).
    pub fn add_custom_words(&mut self, custom: &[&str]) {
        for &w in custom {
            let clean = w.trim().to_lowercase();
            if clean.chars().count() >= 2 {
                self.insert_word(&clean, 0);
            }
        }
    }

    fn insert_word(&mut self, word: &str, rank: u32) {
        if self.words.contains_key(word) {
            return;
        }
        self.words.insert(word.to_string(), rank);
        let variants = generate_deletes(word, self.max_edit_distance);
        for v in variants {
            let list = self.deletes.entry(v).or_default();
            if list.len() < 16 {
                list.push(word.to_string());
            }
        }
    }

    /// Correct OCR slips in a line of text when safe to do so.
    ///
    /// Skips high-confidence lines (`>= 0.96`) unless a digit-in-alpha OCR confusion
    /// (e.g. `rec0gnize`, `docurnent`) is spotted. Never modifies URLs, identifiers,
    /// acronyms, numbers, or capitalized proper nouns without a clear OCR-confusion match.
    pub fn correct_line(&self, text: &str, line_confidence: f32) -> String {
        if text.is_empty() {
            return String::new();
        }
        let mut out = String::with_capacity(text.len());
        for (idx, raw_tok) in text.split(' ').enumerate() {
            if idx > 0 {
                out.push(' ');
            }
            out.push_str(&self.correct_token(raw_tok, line_confidence));
        }
        out
    }

    fn correct_token(&self, raw_tok: &str, line_confidence: f32) -> String {
        if raw_tok.chars().count() < 3 {
            return raw_tok.to_string();
        }
        // Skip URLs, emails, paths, snake_case, hyphens, math expressions.
        if raw_tok.contains("://")
            || raw_tok.contains('@')
            || raw_tok.contains('/')
            || raw_tok.contains('\\')
            || raw_tok.contains('_')
            || raw_tok.contains('-')
            || raw_tok.contains('^')
            || raw_tok.contains('=')
        {
            return raw_tok.to_string();
        }

        let start_byte = raw_tok
            .char_indices()
            .find(|&(_, c)| c.is_alphanumeric())
            .map(|(i, _)| i)
            .unwrap_or(raw_tok.len());
        let end_byte = raw_tok
            .char_indices()
            .rev()
            .find(|&(_, c)| c.is_alphanumeric())
            .map(|(i, c)| i + c.len_utf8())
            .unwrap_or(0);
        if start_byte >= end_byte {
            return raw_tok.to_string();
        }

        let prefix = &raw_tok[..start_byte];
        let core = &raw_tok[start_byte..end_byte];
        let suffix = &raw_tok[end_byte..];

        let char_len = core.chars().count();
        if char_len < 3 || !core.chars().all(is_latin_alnum) {
            return raw_tok.to_string();
        }

        let digit_count = core.chars().filter(|c| c.is_ascii_digit()).count();
        if digit_count >= 2 || core.chars().all(|c| !c.is_alphabetic()) {
            return raw_tok.to_string();
        }

        let upper_count = core.chars().filter(|c| c.is_uppercase()).count();
        if upper_count >= 2 {
            return raw_tok.to_string();
        }
        let is_title_case =
            upper_count == 1 && core.chars().next().is_some_and(|c| c.is_uppercase());

        let lower_raw = core.to_lowercase();
        if self.words.contains_key(&lower_raw) && digit_count == 0 {
            return raw_tok.to_string();
        }

        let ocr_norm = normalize_ocr_confusions(&lower_raw, &self.words);
        let had_ocr_glitch = ocr_norm != lower_raw;
        if had_ocr_glitch && self.words.contains_key(&ocr_norm) {
            return format!("{prefix}{}{suffix}", apply_case(&ocr_norm, is_title_case));
        }

        if line_confidence >= 0.96 && !had_ocr_glitch {
            return raw_tok.to_string();
        }
        if is_title_case && !had_ocr_glitch {
            return raw_tok.to_string();
        }

        if let Some(best) = self.lookup_best(&ocr_norm, if char_len <= 4 { 1 } else { 2 }) {
            return format!("{prefix}{}{suffix}", apply_case(&best, is_title_case));
        }

        raw_tok.to_string()
    }

    fn lookup_best(&self, query: &str, max_dist: usize) -> Option<String> {
        let mut candidates: HashSet<&str> = HashSet::new();
        if let Some(w) = self.words.get_key_value(query) {
            return Some(w.0.clone());
        }
        if let Some(list) = self.deletes.get(query) {
            for c in list {
                candidates.insert(c.as_str());
            }
        }
        let q_deletes = generate_deletes(query, max_dist);
        for d in &q_deletes {
            if let Some(w) = self.words.get_key_value(d.as_str()) {
                candidates.insert(w.0.as_str());
            }
            if let Some(list) = self.deletes.get(d.as_str()) {
                for c in list {
                    candidates.insert(c.as_str());
                }
            }
        }

        let q_chars = query.chars().count();
        let mut best_word: Option<&str> = None;
        let mut best_score = (f32::INFINITY, u32::MAX);

        for cand in candidates {
            if cand.chars().count().abs_diff(q_chars) > max_dist {
                continue;
            }
            let dist = damerau_levenshtein_ocr(query, cand);
            if dist <= max_dist as f32 {
                let rank = self.words.get(cand).copied().unwrap_or(10_000);
                let score = (dist, rank);
                if score < best_score {
                    best_score = score;
                    best_word = Some(cand);
                }
            }
        }
        best_word.map(|s| s.to_string())
    }
}

/// Apply spell-correction across a page's semantic blocks (skipping Formula & CodeBlock).
pub fn apply_spellcheck_to_blocks(blocks: &mut [DocumentBlock], corrector: &SpellCorrector) {
    for blk in blocks {
        match &mut blk.kind {
            BlockKind::Formula { .. } | BlockKind::CodeBlock => continue,
            BlockKind::Table { rows } => {
                if blk.confidence < 0.96 {
                    for row in rows.iter_mut() {
                        for cell in row.iter_mut() {
                            *cell = corrector.correct_line(cell, blk.confidence);
                        }
                    }
                }
                for l in &mut blk.lines {
                    l.text = corrector.correct_line(&l.text, l.confidence);
                }
            }
            _ => {
                blk.text = corrector.correct_line(&blk.text, blk.confidence);
                for l in &mut blk.lines {
                    l.text = corrector.correct_line(&l.text, l.confidence);
                }
            }
        }
    }
}

#[inline]
fn is_latin_alnum(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c as u32, 0x00C0..=0x024F)
}

fn normalize_ocr_confusions(s: &str, words: &HashMap<String, u32>) -> String {
    let mut out = s
        .replace('0', "o")
        .replace('1', "i")
        .replace('5', "s");
    for (pat, rep) in [("rn", "m"), ("vv", "w"), ("cl", "d")] {
        if out.contains(pat) {
            let alt = out.replace(pat, rep);
            if words.contains_key(&alt) {
                out = alt;
            }
        }
    }
    out
}

fn apply_case(word: &str, title_case: bool) -> String {
    if !title_case {
        return word.to_string();
    }
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => {
            let mut out = first.to_uppercase().to_string();
            out.push_str(chars.as_str());
            out
        }
        None => String::new(),
    }
}

fn generate_deletes(word: &str, max_dist: usize) -> HashSet<String> {
    let mut out = HashSet::new();
    let chars: Vec<char> = word.chars().collect();
    if chars.len() <= 2 {
        return out;
    }
    for i in 0..chars.len() {
        let mut s = String::with_capacity(word.len());
        for (j, &c) in chars.iter().enumerate() {
            if j != i {
                s.push(c);
            }
        }
        if s.chars().count() >= 2 {
            out.insert(s);
        }
    }
    if max_dist >= 2 && chars.len() >= 4 {
        let first_round: Vec<String> = out.iter().cloned().collect();
        for w1 in first_round {
            let c1: Vec<char> = w1.chars().collect();
            for i in 0..c1.len() {
                let mut s = String::with_capacity(w1.len());
                for (j, &c) in c1.iter().enumerate() {
                    if j != i {
                        s.push(c);
                    }
                }
                if s.chars().count() >= 2 {
                    out.insert(s);
                }
            }
        }
    }
    out
}

fn damerau_levenshtein_ocr(a: &str, b: &str) -> f32 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let m = ac.len();
    let n = bc.len();
    let mut dp = vec![vec![0.0f32; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i as f32;
    }
    for j in 0..=n {
        dp[0][j] = j as f32;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = if ac[i - 1] == bc[j - 1] {
                0.0
            } else if is_ocr_lookalike(ac[i - 1], bc[j - 1]) {
                0.5
            } else {
                1.0
            };
            let del = dp[i - 1][j] + 1.0;
            let ins = dp[i][j - 1] + 1.0;
            let sub = dp[i - 1][j - 1] + cost;
            let mut best = del.min(ins).min(sub);
            if i > 1 && j > 1 && ac[i - 1] == bc[j - 2] && ac[i - 2] == bc[j - 1] {
                best = best.min(dp[i - 2][j - 2] + 0.75);
            }
            dp[i][j] = best;
        }
    }
    dp[m][n]
}

fn is_ocr_lookalike(a: char, b: char) -> bool {
    matches!(
        (a, b),
        ('o', '0') | ('0', 'o')
            | ('i', 'l') | ('l', 'i')
            | ('i', '1') | ('1', 'i')
            | ('l', '1') | ('1', 'l')
            | ('c', 'e') | ('e', 'c')
            | ('u', 'v') | ('v', 'u')
            | ('a', 'ä') | ('ä', 'a')
            | ('o', 'ö') | ('ö', 'o')
            | ('u', 'ü') | ('ü', 'u')
            | ('e', 'é') | ('é', 'e')
            | ('e', 'è') | ('è', 'e')
            | ('a', 'à') | ('à', 'a')
            | ('n', 'ñ') | ('ñ', 'n')
            | ('c', 'ç') | ('ç', 'c')
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixes_ocr_confusions_and_typos_while_preserving_identifiers() {
        let sc = SpellCorrector::default_english();
        assert_eq!(sc.correct_line("Th1s docurnent has 123 items.", 0.90), "This document has 123 items.");
        assert_eq!(sc.correct_line("Visit https://example.com and run ONNX", 0.85), "Visit https://example.com and run ONNX");
    }

    #[test]
    fn multilingual_spellcheck_supports_german_french_spanish_and_skips_cjk() {
        let de = SpellCorrector::for_language("deutsch").unwrap();
        assert_eq!(de.correct_line("die gle1chung und größe", 0.88), "die gleichung und größe");
        let fr = SpellCorrector::for_language("français").unwrap();
        assert_eq!(fr.correct_line("une équat1on simple", 0.88), "une équation simple");
        let es = SpellCorrector::for_language("español").unwrap();
        assert_eq!(es.correct_line("una ecuac1ón simple", 0.88), "una ecuación simple");
        assert!(SpellCorrector::for_language("japanese").is_none());
        assert!(SpellCorrector::for_language("arabic").is_none());
        assert!(SpellCorrector::for_language("russian").is_none());
    }
}
