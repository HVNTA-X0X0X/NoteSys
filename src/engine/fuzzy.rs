//! Typo-tolerant text matching.
//!
//! Port of the matching strategy used by viveNotes' `FuzzyMatcher` (used with the author's
//! permission). Every whitespace-separated term must match; each term takes the best of
//! substring > typo-in-word-prefix > subsequence-within-one-word. Free subsequence across a whole
//! block is deliberately not used because on prose it matches nearly everything.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchSpan {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct TextMatch {
    pub score: i32,
    #[allow(dead_code)]
    pub spans: Vec<MatchSpan>,
}

const SUBSTRING: i32 = 100;
const TYPO: i32 = 60;
const SUBSEQUENCE: i32 = 30;
const WORD_START_BONUS: i32 = 25;
const WHOLE_WORD_BONUS: i32 = 10;
const TYPO_PENALTY: i32 = 12;
const SPREAD_PENALTY: i32 = 2;
const SUBSEQUENCE_FLOOR: i32 = 10;
const HEAD_BONUS: i32 = 10;
const HEAD_FALLOFF: i32 = 8;

type QueryTerms = smallvec::SmallVec<[smallvec::SmallVec<[char; 16]>; 4]>;

fn parse_query_terms(query: &str) -> QueryTerms {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return QueryTerms::new();
    }
    if trimmed.is_ascii() {
        trimmed
            .split_ascii_whitespace()
            .map(|t| t.bytes().map(|b| b.to_ascii_lowercase() as char).collect())
            .collect()
    } else {
        trimmed
            .to_lowercase()
            .split_whitespace()
            .map(|t| t.chars().collect())
            .collect()
    }
}

const ASCII_ALNUM_LUT: [u64; 256] = {
    let mut lut = [0u64; 256];
    let mut i = 0usize;
    while i < 256 {
        let b = i as u8;
        let lower = if b >= b'A' && b <= b'Z' { b + 32 } else { b };
        lut[i] = if lower >= b'a' && lower <= b'z' {
            1u64 << (lower - b'a')
        } else if lower >= b'0' && lower <= b'9' {
            1u64 << (26 + (lower - b'0'))
        } else {
            0
        };
        i += 1;
    }
    lut
};

#[inline(always)]
fn ascii_alnum_bit(b: u8) -> u64 {
    ASCII_ALNUM_LUT[b as usize]
}

fn fuzzy_match_terms(terms: &QueryTerms, text: &str) -> Option<TextMatch> {
    use std::cell::RefCell;
    if terms.is_empty() || text.is_empty() {
        return None;
    }
    if text.is_ascii() {
        let mut text_mask = 0u64;
        let (chunks, rem) = text.as_bytes().as_chunks::<4>();
        for &[b0, b1, b2, b3] in chunks {
            text_mask |= ASCII_ALNUM_LUT[b0 as usize]
                | ASCII_ALNUM_LUT[b1 as usize]
                | ASCII_ALNUM_LUT[b2 as usize]
                | ASCII_ALNUM_LUT[b3 as usize];
        }
        for &b in rem {
            text_mask |= ASCII_ALNUM_LUT[b as usize];
        }
        for term in terms {
            if term.iter().all(|c| c.is_ascii()) {
                let missing = term
                    .iter()
                    .filter(|&&c| {
                        let bit = ascii_alnum_bit(c as u8);
                        bit != 0 && (text_mask & bit) == 0
                    })
                    .count() as i32;
                if missing > typo_budget(term.len()) {
                    return None;
                }
            }
        }
    }
    thread_local! {
        static HAY_SCRATCH: RefCell<(Vec<char>, Vec<MatchSpan>)> = const { RefCell::new((Vec::new(), Vec::new())) };
    }
    HAY_SCRATCH.with(|cell| {
        let mut guard = cell.borrow_mut();
        let (ref mut hay, ref mut words) = *guard;
        hay.clear();
        words.clear();
        if text.is_ascii() {
            hay.reserve(text.len());
            hay.extend(text.bytes().map(|b| b.to_ascii_lowercase() as char));
        } else {
            for ch in text.chars() {
                if ch.is_ascii() {
                    hay.push(ch.to_ascii_lowercase());
                } else {
                    hay.extend(ch.to_lowercase());
                }
            }
        }
        fill_words_in(hay, words);

        let mut total = 0;
        let mut spans: Vec<MatchSpan> = Vec::with_capacity(terms.len());
        for term in terms {
            let hit = match_term(term, hay, words)?;
            total += hit.score;
            spans.extend(hit.spans);
        }
        let earliest = spans.iter().map(|s| s.start).min().unwrap_or(0) as i32;
        total += (HEAD_BONUS - earliest / HEAD_FALLOFF).max(0);
        Some(TextMatch { score: total, spans: merged(spans) })
    })
}

/// Score `query` against `text` (case-insensitive). `None` when any term is absent.
pub fn fuzzy_match(query: &str, text: &str) -> Option<TextMatch> {
    let terms = parse_query_terms(query);
    fuzzy_match_terms(&terms, text)
}

/// Best score across several fields (title, body, tags...), or `None` if none match.
pub fn best_match<'a>(query: &str, fields: impl IntoIterator<Item = &'a str>) -> Option<i32> {
    let terms = parse_query_terms(query);
    if terms.is_empty() {
        return None;
    }
    fields
        .into_iter()
        .filter_map(|f| fuzzy_match_terms(&terms, f))
        .map(|m| m.score)
        .max()
}

fn match_term(term: &[char], hay: &[char], words: &[MatchSpan]) -> Option<TextMatch> {
    substring(term, hay, words)
        .or_else(|| typo(term, hay, words))
        .or_else(|| subsequence_in_word(term, hay, words))
}

fn find_from(hay: &[char], term: &[char], from: usize) -> Option<usize> {
    if term.is_empty() || hay.len() < term.len() {
        return None;
    }
    (from..=hay.len() - term.len()).find(|&i| hay[i..i + term.len()] == *term)
}

fn substring(term: &[char], hay: &[char], words: &[MatchSpan]) -> Option<TextMatch> {
    let first = find_from(hay, term, 0)?;
    let (mut best, mut best_score) = (first, score_substring(term.len(), first, words));
    let mut next = find_from(hay, term, first + 1);
    while let Some(at) = next {
        let sc = score_substring(term.len(), at, words);
        if sc > best_score {
            best = at;
            best_score = sc;
        }
        next = find_from(hay, term, at + 1);
    }
    Some(TextMatch { score: best_score, spans: vec![MatchSpan { start: best, end: best + term.len() }] })
}

fn score_substring(len: usize, at: usize, words: &[MatchSpan]) -> i32 {
    let idx = words.partition_point(|w| w.end <= at);
    let word = words.get(idx).filter(|w| at >= w.start && at < w.end);
    let starts = word.is_some_and(|w| w.start == at);
    let whole = word.is_some_and(|w| w.start == at && w.end - w.start == len);
    SUBSTRING + if starts { WORD_START_BONUS } else { 0 } + if whole { WHOLE_WORD_BONUS } else { 0 }
}

fn typo_budget(len: usize) -> i32 {
    match len {
        0..=3 => 0,
        4..=6 => 1,
        _ => 2,
    }
}

fn typo(term: &[char], hay: &[char], words: &[MatchSpan]) -> Option<TextMatch> {
    let budget = typo_budget(term.len());
    if budget == 0 {
        return None;
    }
    let mut best: Option<(MatchSpan, i32)> = None;
    let mut prev = Vec::new();
    let mut cur = Vec::new();
    for w in words {
        if let Some(d) = prefix_distance(term, hay, w, budget, &mut prev, &mut cur)
            && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((*w, d));
                if d == 0 {
                    break;
                }
            }
    }
    let (w, d) = best?;
    let covered = (w.end - w.start).min(term.len() + d as usize);
    Some(TextMatch { score: TYPO - TYPO_PENALTY * d, spans: vec![MatchSpan { start: w.start, end: w.start + covered }] })
}

/// Bounded Levenshtein from `term` to the closest prefix of the word; abandons once out of budget.
fn prefix_distance(
    term: &[char],
    hay: &[char],
    w: &MatchSpan,
    budget: i32,
    prev: &mut Vec<i32>,
    cur: &mut Vec<i32>,
) -> Option<i32> {
    let cols = w.end - w.start;
    prev.clear();
    prev.extend(0..=cols as i32);
    cur.resize(cols + 1, 0);
    for row in 1..=term.len() {
        cur[0] = row as i32;
        let mut row_best = cur[0];
        for col in 1..=cols {
            let sub = i32::from(term[row - 1] != hay[w.start + col - 1]);
            cur[col] = (prev[col] + 1).min(cur[col - 1] + 1).min(prev[col - 1] + sub);
            row_best = row_best.min(cur[col]);
        }
        if row_best > budget {
            return None;
        }
        std::mem::swap(prev, cur);
    }
    let best = (1..=cols).map(|c| prev[c]).min()?;
    (best <= budget).then_some(best)
}

fn subsequence_in_word(term: &[char], hay: &[char], words: &[MatchSpan]) -> Option<TextMatch> {
    for w in words {
        if w.end - w.start < term.len() {
            continue;
        }
        let (mut at, mut idx, mut first) = (w.start, 0usize, None);
        while at < w.end && idx < term.len() {
            if hay[at] == term[idx] {
                first.get_or_insert(at);
                idx += 1;
            }
            at += 1;
        }
        if idx == term.len() && let Some(f) = first {
            let spread = (at - f - term.len()) as i32;
            return Some(TextMatch {
                score: (SUBSEQUENCE - spread * SPREAD_PENALTY).max(SUBSEQUENCE_FLOOR),
                spans: vec![MatchSpan { start: f, end: at }],
            });
        }
    }
    None
}

fn fill_words_in(text: &[char], words: &mut Vec<MatchSpan>) {
    let mut start: Option<usize> = None;
    for (i, c) in text.iter().enumerate() {
        if c.is_ascii_alphanumeric() || (!c.is_ascii() && c.is_alphanumeric()) {
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            words.push(MatchSpan { start: s, end: i });
        }
    }
    if let Some(s) = start {
        words.push(MatchSpan { start: s, end: text.len() });
    }
}

fn merged(mut spans: Vec<MatchSpan>) -> Vec<MatchSpan> {
    spans.sort_unstable_by_key(|s| s.start);
    let mut out: Vec<MatchSpan> = Vec::new();
    for s in spans {
        match out.last_mut() {
            Some(l) if s.start <= l.end => l.end = l.end.max(s.end),
            _ => out.push(s),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_typo_and_subsequence_tiers() {
        let sub = fuzzy_match("cat", "concatenate cat").unwrap();
        assert!(sub.score >= SUBSTRING);
        assert_eq!(sub.spans[0].start, 12, "prefers the word-start occurrence");
        assert!(fuzzy_match("contn", "a container ship").unwrap().score < SUBSTRING);
        assert!(fuzzy_match("cntr", "the container").is_some());
        assert!(fuzzy_match("abc", "a big cat").is_none(), "no free subsequence across words");
        assert!(fuzzy_match("physics notes", "notes on physics").is_some());
        assert!(fuzzy_match("physics zebra", "notes on physics").is_none());
    }
}
