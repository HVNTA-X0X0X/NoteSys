//! High-speed pure-Rust speech transcript post-processing adapted from Handy-0.10.2
//! (`audio_toolkit/text.rs`).
//!
//! Optimizations over upstream Handy:
//! - Single-pass precompiled alternation `OnceLock<Regex>` per built-in language tier
//!   (instead of compiling and running 13–16 separate regexes on every utterance).
//! - Stack-allocated `[usize; 64]` Wagner-Fischer Levenshtein and stack `[u8; 4]` American Soundex
//!   (removing `strsim` and `natural` crates and eliminating per-comparison heap allocations).
//! - Precomputed custom-word metadata with a single reusable `ngram_buf: String`.
//! - Single-pass `collapse_stutters` + whitespace normalization with ASCII-fast-path folding.

use std::sync::OnceLock;

use regex::Regex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputLanguageEvidence {
    UserSelected(String),
    ModelDetected(String),
    Unknown,
}

impl OutputLanguageEvidence {
    pub fn language(&self) -> Option<&str> {
        match self {
            Self::UserSelected(l) | Self::ModelDetected(l) => Some(l),
            Self::Unknown => None,
        }
    }
}

/// Computes standard 4-byte American Soundex on stack without heap allocations.
#[inline]
fn soundex_code(word: &str) -> [u8; 4] {
    let bytes = word.as_bytes();
    if bytes.is_empty() {
        return [b'0'; 4];
    }
    #[inline]
    fn digit(b: u8) -> u8 {
        match b.to_ascii_uppercase() {
            b'B' | b'F' | b'P' | b'V' => b'1',
            b'C' | b'G' | b'J' | b'K' | b'Q' | b'S' | b'X' | b'Z' => b'2',
            b'D' | b'T' => b'3',
            b'L' => b'4',
            b'M' | b'N' => b'5',
            b'R' => b'6',
            _ => 0,
        }
    }
    let mut code = [b'0'; 4];
    code[0] = bytes[0].to_ascii_uppercase();
    let mut prev = digit(bytes[0]);
    let mut out = 1usize;

    for &b in &bytes[1..] {
        let up = b.to_ascii_uppercase();
        if matches!(up, b'H' | b'W') {
            continue;
        }
        let d = digit(up);
        if d != 0 && d != prev {
            code[out] = d;
            out += 1;
            if out == 4 {
                break;
            }
        }
        prev = d;
    }
    code
}

/// Zero-allocation stack Wagner-Fischer Levenshtein for ASCII keys up to 63 bytes.
#[inline]
fn levenshtein_ascii(a: &[u8], b: &[u8]) -> usize {
    if a == b {
        return 0;
    }
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if short.len() < 64 {
        let mut row = [0usize; 64];
        for (j, slot) in row[..=short.len()].iter_mut().enumerate() {
            *slot = j;
        }
        for &lb in long {
            let mut prev_diag = row[0];
            row[0] += 1;
            for (j, &sa) in short.iter().enumerate() {
                let saved = row[j + 1];
                let cost = usize::from(lb != sa);
                row[j + 1] = (row[j + 1] + 1).min(row[j] + 1).min(prev_diag + cost);
                prev_diag = saved;
            }
        }
        row[short.len()]
    } else {
        let mut row: Vec<usize> = (0..=short.len()).collect();
        for &lb in long {
            let mut prev_diag = row[0];
            row[0] += 1;
            for (j, &sa) in short.iter().enumerate() {
                let saved = row[j + 1];
                let cost = usize::from(lb != sa);
                row[j + 1] = (row[j + 1] + 1).min(row[j] + 1).min(prev_diag + cost);
                prev_diag = saved;
            }
        }
        row[short.len()]
    }
}

fn push_match_key(dst: &mut String, word: &str) {
    for c in word.chars() {
        if c.is_alphanumeric() {
            if c.is_ascii() {
                dst.push(c.to_ascii_lowercase());
            } else {
                for lc in c.to_lowercase() {
                    dst.push(lc);
                }
            }
        }
    }
}

struct CustomWordMatchKey {
    word_index: usize,
    key: String,
    is_alpha: bool,
    soundex: [u8; 4],
}

fn build_custom_word_match_keys(word: &str, word_index: usize, out: &mut Vec<CustomWordMatchKey>) {
    let mut primary = String::with_capacity(word.len());
    push_match_key(&mut primary, word);

    if !primary.is_empty() && primary.bytes().all(|b| b.is_ascii_alphanumeric()) {
        let is_alpha = primary.bytes().all(|b| b.is_ascii_alphabetic());
        let sdx = if is_alpha { soundex_code(&primary) } else { [0; 4] };
        out.push(CustomWordMatchKey {
            word_index,
            key: primary.clone(),
            is_alpha,
            soundex: sdx,
        });
    }

    if word.contains('&') {
        let replaced = word.replace('&', " and ");
        let mut expanded = String::with_capacity(replaced.len());
        push_match_key(&mut expanded, &replaced);
        if !expanded.is_empty()
            && expanded.bytes().all(|b| b.is_ascii_alphanumeric())
            && expanded != primary
        {
            let is_alpha = expanded.bytes().all(|b| b.is_ascii_alphabetic());
            let sdx = if is_alpha { soundex_code(&expanded) } else { [0; 4] };
            out.push(CustomWordMatchKey {
                word_index,
                key: expanded,
                is_alpha,
                soundex: sdx,
            });
        }
    }
}

fn find_best_match<'a>(
    candidate: &str,
    custom_words: &'a [String],
    keys: &[CustomWordMatchKey],
    threshold: f64,
) -> Option<(&'a str, f64)> {
    if candidate.is_empty() || !candidate.bytes().all(|b| b.is_ascii_alphanumeric()) || candidate.len() > 50 {
        return None;
    }

    let cand_bytes = candidate.as_bytes();
    let cand_alpha = cand_bytes.iter().all(u8::is_ascii_alphabetic);
    let cand_sdx = if cand_alpha { soundex_code(candidate) } else { [0; 4] };

    let mut best_match: Option<&str> = None;
    let mut best_score = f64::MAX;

    for ck in keys {
        let cand_len = cand_bytes.len();
        let key_len = ck.key.len();
        let len_diff = cand_len.abs_diff(key_len) as f64;
        let max_len = cand_len.max(key_len) as f64;
        let max_allowed = (max_len * 0.25).max(2.0);
        if len_diff > max_allowed {
            continue;
        }

        let dist = levenshtein_ascii(cand_bytes, ck.key.as_bytes());
        let lev_score = if max_len > 0.0 {
            dist as f64 / max_len
        } else {
            1.0
        };
        let phonetic_match = cand_alpha && ck.is_alpha && cand_sdx == ck.soundex;
        let combined = if phonetic_match { lev_score * 0.3 } else { lev_score };

        if combined < threshold && combined < best_score {
            best_match = Some(custom_words[ck.word_index].as_str());
            best_score = combined;
        }
    }

    best_match.map(|m| (m, best_score))
}

fn push_case_preserved(dst: &mut String, original: &str, replacement: &str) {
    if original.chars().all(char::is_uppercase) {
        if replacement.is_ascii() {
            for b in replacement.bytes() {
                dst.push(b.to_ascii_uppercase() as char);
            }
        } else {
            dst.extend(replacement.chars().flat_map(char::to_uppercase));
        }
    } else if original.chars().next().is_some_and(char::is_uppercase) {
        let mut chars = replacement.chars();
        if let Some(first) = chars.next() {
            dst.extend(first.to_uppercase());
            dst.push_str(chars.as_str());
        }
    } else {
        dst.push_str(replacement);
    }
}

fn extract_punctuation(word: &str) -> (&str, &str) {
    let prefix_end = word
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(idx, _)| idx)
        .unwrap_or(word.len());
    let suffix_start = word
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(idx, c)| idx + c.len_utf8())
        .unwrap_or(0);

    let prefix = if prefix_end > 0 { &word[..prefix_end] } else { "" };
    let suffix = if suffix_start < word.len() { &word[suffix_start..] } else { "" };
    (prefix, suffix)
}

/// Applies custom dictionary word/n-gram corrections via fuzzy edit distance + Soundex matching.
pub fn apply_custom_words(text: &str, custom_words: &[String], threshold: f64) -> String {
    if custom_words.is_empty() || text.is_empty() {
        return text.to_string();
    }

    let mut keys = Vec::with_capacity(custom_words.len());
    for (idx, w) in custom_words.iter().enumerate() {
        build_custom_word_match_keys(w, idx, &mut keys);
    }
    if keys.is_empty() {
        return text.to_string();
    }

    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(text.len() + 16);
    let mut ngram_buf = String::with_capacity(64);
    let mut i = 0usize;

    while i < words.len() {
        let mut best: Option<(usize, &str, f64)> = None;

        for n in (1..=3).rev() {
            if i + n > words.len() {
                continue;
            }
            let slice = &words[i..i + n];
            if slice[..n.saturating_sub(1)]
                .iter()
                .any(|w| !extract_punctuation(w).1.is_empty())
            {
                continue;
            }
            ngram_buf.clear();
            for w in slice {
                push_match_key(&mut ngram_buf, w);
            }
            if let Some((replacement, score)) = find_best_match(&ngram_buf, custom_words, &keys, threshold)
                && best.is_none_or(|(_, _, bs)| score < bs)
            {
                best = Some((n, replacement, score));
            }
        }

        if !out.is_empty() {
            out.push(' ');
        }
        if let Some((n, replacement, _)) = best {
            let slice = &words[i..i + n];
            let (prefix, _) = extract_punctuation(slice[0]);
            let (_, suffix) = extract_punctuation(slice[n - 1]);
            out.push_str(prefix);
            push_case_preserved(&mut out, slice[0], replacement);
            out.push_str(suffix);
            i += n;
        } else {
            out.push_str(words[i]);
            i += 1;
        }
    }

    out
}

#[inline]
fn words_eq_ignore_case(a: &str, b: &str) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(b)
    } else {
        a.to_lowercase() == b.to_lowercase()
    }
}

#[cfg(test)]
/// Single-pass stutter collapse (`3+` repeats) and multi-space cleanup.
pub fn normalize_transcription_output(text: &str) -> String {
    normalize_inner(text)
}

fn normalize_inner(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut iter = text.split_whitespace().peekable();
    while let Some(head) = iter.next() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(head);
        if !head.chars().all(char::is_alphabetic) {
            continue;
        }
        if let Some(&second) = iter.peek()
            && words_eq_ignore_case(head, second)
        {
            let _ = iter.next();
            if let Some(&third) = iter.peek()
                && words_eq_ignore_case(head, third)
            {
                // 3+ repetitions: consume all consecutive duplicates and keep only `head`.
                while let Some(&next_w) = iter.peek() {
                    if words_eq_ignore_case(head, next_w) {
                        let _ = iter.next();
                    } else {
                        break;
                    }
                }
            } else {
                // Exactly 2 repetitions: keep both with original casing.
                out.push(' ');
                out.push_str(second);
            }
        }
    }
    out
}

fn opens_sentence(kept: &str) -> bool {
    kept.trim_end()
        .chars()
        .next_back()
        .is_none_or(|c| matches!(c, '.' | '!' | '?' | '…'))
}

fn push_restoring_capital(kept: &mut String, segment: &str, capital_owed: &mut bool) {
    if *capital_owed
        && let Some((index, first)) = segment.char_indices().find(|(_, c)| c.is_alphanumeric())
    {
        *capital_owed = false;
        kept.push_str(&segment[..index]);
        kept.extend(first.to_uppercase());
        kept.push_str(&segment[index + first.len_utf8()..]);
        return;
    }
    kept.push_str(segment);
}

fn remove_filler_matches_into(text: &str, pattern: &Regex, kept: &mut String) {
    kept.clear();
    let mut resume = 0usize;
    let mut capital_owed = false;

    for m in pattern.find_iter(text) {
        push_restoring_capital(kept, &text[resume..m.start()], &mut capital_owed);
        let capitalized = m.as_str().starts_with(char::is_uppercase);
        capital_owed |= capitalized && opens_sentence(kept);
        resume = m.end();
    }
    push_restoring_capital(kept, &text[resume..], &mut capital_owed);
}

// Ordered longest-before-prefix so alternation always strips suffixes/punctuation cleanly.
static UNIVERSAL_FILLERS_RE: OnceLock<Regex> = OnceLock::new();
static EN_FILLERS_RE: OnceLock<Regex> = OnceLock::new();
static DE_FILLERS_RE: OnceLock<Regex> = OnceLock::new();
static FR_FILLERS_RE: OnceLock<Regex> = OnceLock::new();

fn universal_fillers_re() -> &'static Regex {
    UNIVERSAL_FILLERS_RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:uhhh|uhh|uhm|uh|umm|ehh|ehm|ahm|hmm|hm|mmm|хм|ммм)\b[,.]?")
            .expect("valid universal filler regex")
    })
}

fn gated_fillers_re(lang: &str) -> Option<&'static Regex> {
    let base = lang.split(['-', '_']).next().unwrap_or(lang);
    match base {
        "en" => Some(EN_FILLERS_RE.get_or_init(|| {
            Regex::new(r"(?i)\b(?:um|ah|eh)\b[,.]?").expect("valid en filler regex")
        })),
        "de" => Some(DE_FILLERS_RE.get_or_init(|| {
            Regex::new(r"(?i)\b(?:ähm|äh)\b[,.]?").expect("valid de filler regex")
        })),
        "fr" => Some(FR_FILLERS_RE.get_or_init(|| {
            Regex::new(r"(?i)\beuh\b[,.]?").expect("valid fr filler regex")
        })),
        _ => None,
    }
}

/// Removes filler words using single-pass precompiled regexes (`UNIVERSAL_FILLERS_RE` + gated tier).
pub fn remove_filler_words(
    text: &str,
    language: &OutputLanguageEvidence,
    custom_filler_words: &Option<Vec<String>>,
    enabled: bool,
) -> String {
    if !enabled || text.is_empty() {
        return text.to_string();
    }

    if let Some(words) = custom_filler_words {
        if words.is_empty() {
            return text.to_string();
        }
        let mut pat = String::from(r"(?i)\b(?:");
        let mut any = false;
        for w in words {
            if w.is_empty() {
                continue;
            }
            if any {
                pat.push('|');
            }
            pat.push_str(&regex::escape(w));
            any = true;
        }
        pat.push_str(r")\b[,.]?");
        if !any {
            return text.to_string();
        }
        if let Ok(re) = Regex::new(&pat) {
            let mut out = String::with_capacity(text.len());
            remove_filler_matches_into(text, &re, &mut out);
            return out;
        }
        return text.to_string();
    }

    let mut stage1 = String::with_capacity(text.len());
    remove_filler_matches_into(text, universal_fillers_re(), &mut stage1);

    if let Some(gated) = language.language().and_then(gated_fillers_re) {
        let mut stage2 = String::with_capacity(stage1.len());
        remove_filler_matches_into(&stage1, gated, &mut stage2);
        stage2
    } else {
        stage1
    }
}

/// Full post-processing pipeline: custom words -> filler removal -> stutter/whitespace cleanup.
pub fn post_process_transcription(
    text: &str,
    language: &OutputLanguageEvidence,
    custom_words: &[String],
    custom_word_threshold: f64,
    custom_filler_words: &Option<Vec<String>>,
    remove_fillers: bool,
) -> String {
    let custom = if custom_words.is_empty() {
        text.to_string()
    } else {
        apply_custom_words(text, custom_words, custom_word_threshold)
    };
    let filtered = remove_filler_words(&custom, language, custom_filler_words, remove_fillers);
    normalize_inner(&filtered)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter_transcription_output(
        text: &str,
        language: &str,
        custom_filler_words: &Option<Vec<String>>,
    ) -> String {
        let language = OutputLanguageEvidence::UserSelected(language.to_string());
        let filtered = remove_filler_words(text, &language, custom_filler_words, true);
        normalize_inner(&filtered)
    }

    #[test]
    fn test_apply_custom_words_exact_match() {
        let result = apply_custom_words("hello world", &["Hello".into(), "World".into()], 0.5);
        assert_eq!(result, "Hello World");
    }

    #[test]
    fn test_apply_custom_words_fuzzy_match() {
        let result = apply_custom_words("helo wrold", &["hello".into(), "world".into()], 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_preserve_case_pattern() {
        let mut s = String::new();
        push_case_preserved(&mut s, "HELLO", "world");
        assert_eq!(s, "WORLD");
        s.clear();
        push_case_preserved(&mut s, "Hello", "world");
        assert_eq!(s, "World");
        s.clear();
        push_case_preserved(&mut s, "hello", "WORLD");
        assert_eq!(s, "WORLD");
    }

    #[test]
    fn test_extract_punctuation_and_unicode() {
        assert_eq!(extract_punctuation("hello"), ("", ""));
        assert_eq!(extract_punctuation("!hello?"), ("!", "?"));
        assert_eq!(extract_punctuation("...hello..."), ("...", "..."));
        assert_eq!(extract_punctuation("你好。"), ("", "。"));
        assert_eq!(extract_punctuation("「你好」"), ("「", "」"));
    }

    #[test]
    fn test_filter_filler_words_variants() {
        assert_eq!(
            filter_transcription_output("So uhm I was thinking uh about this", "en", &None),
            "So I was thinking about this"
        );
        assert_eq!(
            filter_transcription_output("UHM this is UH a test", "en", &None),
            "This is a test"
        );
        assert_eq!(
            filter_transcription_output("Well, uhm, I think, uh. that's right", "en", &None),
            "Well, I think, that's right"
        );
        assert_eq!(
            filter_transcription_output("  Uhm, so I was, uh, thinking about this  ", "en", &None),
            "So I was, thinking about this"
        );
        assert_eq!(
            filter_transcription_output("Um, so I think we should ship it.", "en", &None),
            "So I think we should ship it."
        );
        assert_eq!(
            filter_transcription_output("That works. Um, let me check.", "en", &None),
            "That works. Let me check."
        );
        assert_eq!(
            filter_transcription_output("He said, Um, not today.", "en", &None),
            "He said, not today."
        );
    }

    #[test]
    fn test_filter_stutter_collapse_cases() {
        assert_eq!(
            filter_transcription_output("w wh wh wh wh wh wh wh wh wh why", "en", &None),
            "w wh why"
        );
        assert_eq!(
            filter_transcription_output("I I I I think so so so so", "en", &None),
            "I think so"
        );
        assert_eq!(
            filter_transcription_output("Check data doc doc doc doc documentation.", "en", &None),
            "Check data doc documentation."
        );
        assert_eq!(
            filter_transcription_output("No NO no NO no", "en", &None),
            "No"
        );
        assert_eq!(
            filter_transcription_output("no no is fine", "en", &None),
            "no no is fine"
        );
    }

    #[test]
    fn test_language_gating_and_units() {
        assert_eq!(
            filter_transcription_output("um I think um this is good", "en", &None),
            "I think this is good"
        );
        assert_eq!(
            filter_transcription_output("um gato bonito", "pt-BR", &None),
            "um gato bonito"
        );
        assert_eq!(
            filter_transcription_output("ha sido un buen día", "es", &None),
            "ha sido un buen día"
        );
        assert_eq!(
            filter_transcription_output("the screw is 5 mm long", "en", &None),
            "the screw is 5 mm long"
        );
        assert_eq!(
            filter_transcription_output("äh ich glaube ähm das passt", "de", &None),
            "ich glaube das passt"
        );
        let unknown_de = remove_filler_words(
            "äh ich glaube ähm das passt",
            &OutputLanguageEvidence::Unknown,
            &None,
            true,
        );
        assert_eq!(normalize_transcription_output(&unknown_de), "äh ich glaube ähm das passt");
        let cyrillic = remove_filler_words(
            "хм я думаю ммм это работает",
            &OutputLanguageEvidence::Unknown,
            &None,
            true,
        );
        assert_eq!(normalize_transcription_output(&cyrillic), "я думаю это работает");
    }

    #[test]
    fn test_apply_custom_words_ngrams_and_soundex() {
        let res = apply_custom_words("il cui nome è Charge B, che permette", &["ChargeBee".into()], 0.5);
        assert!(res.contains("ChargeBee,") && !res.contains("Charge B"), "got {res}");

        let res = apply_custom_words("use Chat G P T for this", &["ChatGPT".into()], 0.5);
        assert!(res.contains("ChatGPT"));

        let res = apply_custom_words("Open AI GPT model", &["OpenAI".into(), "GPT".into()], 0.5);
        assert_eq!(res, "OpenAI GPT model");

        let res = apply_custom_words("CHARGE B is great", &["ChargeBee".into()], 0.5);
        assert!(res.contains("CHARGEBEE"));

        let res = apply_custom_words("using Mac Book Pro", &["MacBook Pro".into()], 0.5);
        assert_eq!(res, "using MacBook Pro");

        let res = apply_custom_words("send it to R and D for review", &["R&D".into()], 0.18);
        assert_eq!(res, "send it to R&D for review");

        let res = apply_custom_words("「Handee。」", &["Handy".into()], 0.5);
        assert_eq!(res, "「Handy。」");

        let res = apply_custom_words("你好。", &["你号".into()], 1.0);
        assert_eq!(res, "你好。");
    }

    #[test]
    fn soundex_matches_classic_phonetic_pairs() {
        assert_eq!(soundex_code("Robert"), *b"R163");
        assert_eq!(soundex_code("Rupert"), *b"R163");
        assert_eq!(soundex_code("Handee"), soundex_code("Handy"));
    }
}


/// Fast single-pass spoken punctuation normalizer (English & German) for hands-free dictation:
/// converts spoken commands like `"new paragraph"`, `"new line"`, `"period"`, `"comma"`,
/// `"question mark"`, `"exclamation mark"`, `"punkt"`, `"komma"`, `"fragezeichen"`, `"neue zeile"`
/// with zero regex compilation.
pub fn apply_spoken_punctuation(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0usize;
    while i < words.len() {
        let w = words[i];
        let low = w.to_ascii_lowercase();
        if i + 1 < words.len() {
            let next_low = words[i + 1].to_ascii_lowercase();
            let two_punct = match (low.as_str(), next_low.as_str()) {
                ("new", "paragraph") | ("neuer", "absatz") => Some("\n\n"),
                ("new", "line") | ("neue", "zeile") => Some("\n"),
                ("question", "mark") => Some("?"),
                ("exclamation", "mark" | "point") => Some("!"),
                ("full", "stop") => Some("."),
                _ => None,
            };
            if let Some(p) = two_punct {
                out.push_str(p);
                i += 2;
                continue;
            }
        }
        let one_punct = match low.as_str() {
            "period" | "punkt" => Some("."),
            "comma" | "komma" => Some(","),
            "questionmark" | "fragezeichen" => Some("?"),
            "exclamationmark" | "ausrufezeichen" => Some("!"),
            "semicolon" | "semikolon" => Some(";"),
            "colon" | "doppelpunkt" => Some(":"),
            _ => None,
        };
        if let Some(p) = one_punct {
            out.push_str(p);
            i += 1;
            continue;
        }
        if !out.is_empty() && !out.ends_with('\n') && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push_str(w);
        i += 1;
    }
    out
}
