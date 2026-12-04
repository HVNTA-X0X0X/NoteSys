use crate::error::OcrError;
use std::path::Path;

/// Character dictionary mapping PaddleOCR CTC class indices to strings.
#[derive(Debug, Clone)]
pub struct Charset {
    tokens: Vec<String>,
}

impl std::str::FromStr for Charset {
    type Err = OcrError;

    fn from_str(content: &str) -> Result<Self, Self::Err> {
        let mut tokens: Vec<String> = content
            .lines()
            .map(|l| l.trim_end_matches('\r').to_string())
            .collect();
        // Drop empty trailing lines that sometimes appear at EOF while keeping intentional single-space lines.
        while tokens.last().is_some_and(|s| s.is_empty()) {
            tokens.pop();
        }
        if tokens.is_empty() {
            return Err(OcrError::InvalidCharset("dictionary file is empty".to_string()));
        }
        Ok(Self { tokens })
    }
}

impl Charset {
    /// Load dictionary from a UTF-8 `dict.txt` file (one token per line).
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, OcrError> {
        let content = std::fs::read_to_string(path.as_ref())?;
        content.parse()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// Map a CTC class index (`0` = blank, `1..=len` = dictionary, `len + 1` = trailing space).
    #[inline]
    pub fn token_for_index(&self, idx: usize, num_classes: usize) -> Option<&str> {
        if idx == 0 {
            return None;
        }
        let dict_idx = idx - 1;
        if dict_idx < self.tokens.len() {
            Some(self.tokens[dict_idx].as_str())
        } else if num_classes == self.tokens.len() + 2 && idx == num_classes - 1 {
            Some(" ")
        } else {
            None
        }
    }
}

/// Greedy CTC decoder for `[time_steps, num_classes]` logits or probabilities.
///
/// Automatically detects whether each time step is already normalized as probabilities
/// (`sum ≈ 1.0`, `min >= 0.0`) vs raw logits (applies softmax probability only for the argmax).
pub fn decode_ctc_greedy(
    data: &[f32],
    time_steps: usize,
    num_classes: usize,
    charset: &Charset,
) -> (String, f32) {
    if time_steps == 0 || num_classes == 0 || data.len() < time_steps * num_classes {
        return (String::new(), 0.0);
    }

    let mut text = String::with_capacity(time_steps / 2);
    let mut prev_idx: Option<usize> = None;
    let mut conf_sum = 0.0f64;
    let mut conf_count = 0usize;

    // Inspect first time step to determine if model already outputs softmax probabilities.
    let first_row = &data[0..num_classes];
    let mut min_v = f32::INFINITY;
    let mut sum_v = 0.0f32;
    for &v in first_row {
        min_v = min_v.min(v);
        sum_v += v;
    }
    let already_probs = min_v >= -1e-4 && (sum_v - 1.0).abs() < 1e-2;

    for t in 0..time_steps {
        let row = &data[t * num_classes..(t + 1) * num_classes];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (c, &v) in row.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = c;
            }
        }

        if best_idx != 0 && prev_idx != Some(best_idx)
            && let Some(tok) = charset.token_for_index(best_idx, num_classes) {
                let prob = if already_probs {
                    best_val.clamp(0.0, 1.0)
                } else {
                    let mut exp_sum = 0.0f64;
                    for &v in row {
                        exp_sum += ((v - best_val) as f64).exp();
                    }
                    (1.0 / exp_sum) as f32
                };
                text.push_str(tok);
                conf_sum += prob as f64;
                conf_count += 1;
            }
        prev_idx = Some(best_idx);
    }

    let avg_conf = if conf_count > 0 {
        (conf_sum / conf_count as f64) as f32
    } else {
        0.0
    };
    (postprocess_line_text(&text), avg_conf)
}

/// Lightweight deterministic cleanup preserving math symbols, code punctuation, and spacing.
pub fn postprocess_line_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.trim().chars() {
        match ch {
            '\u{FB00}' => {
                out.push_str("ff");
                prev_space = false;
            }
            '\u{FB01}' => {
                out.push_str("fi");
                prev_space = false;
            }
            '\u{FB02}' => {
                out.push_str("fl");
                prev_space = false;
            }
            '\u{FB03}' => {
                out.push_str("ffi");
                prev_space = false;
            }
            '\u{FB04}' => {
                out.push_str("ffl");
                prev_space = false;
            }
            '\u{00A0}' | ' ' => {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            }
            other => {
                out.push(other);
                prev_space = false;
            }
        }
    }
    // A visual RTL line may carry a long Latin product name or number on its left.
    let left_starts_with_number = out.chars().find(|c| c.is_alphanumeric()).is_some_and(|c| c.is_ascii_digit());
    let rightmost_letter_is_rtl = out.chars().rev().find(|c| c.is_alphabetic()).is_some_and(is_rtl_char);
    if is_rtl_dominant(&out) || (left_starts_with_number && rightmost_letter_is_rtl) {
        reorder_rtl_visual_to_logical(&out)
    } else {
        out
    }
}

#[inline]
fn is_rtl_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0590..=0x05FF
        | 0x0600..=0x06FF
        | 0x0700..=0x074F
        | 0x0750..=0x077F
        | 0x0780..=0x07BF
        | 0x08A0..=0x08FF
        | 0xFB50..=0xFDFF
        | 0xFE70..=0xFEFF
    )
}

pub fn is_rtl_dominant(s: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for ch in s.chars() {
        if is_rtl_char(ch) {
            rtl += 1;
        } else if ch.is_alphabetic() {
            ltr += 1;
        }
    }
    rtl > 0 && rtl >= ltr
}

pub fn reorder_rtl_visual_to_logical(visual: &str) -> String {
    let mut chars: Vec<char> = visual.chars().collect();
    chars.reverse();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_alphanumeric() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_alphanumeric()
                    || (matches!(chars[i], '.' | ',' | ':' | '-' | '/')
                        && i + 1 < chars.len()
                        && chars[i + 1].is_ascii_alphanumeric()))
            {
                i += 1;
            }
            chars[start..i].reverse();
        } else {
            i += 1;
        }
    }
    for ch in &mut chars {
        *ch = match *ch {
            '(' => ')',
            ')' => '(',
            '[' => ']',
            ']' => '[',
            _ => *ch,
        };
    }
    chars.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_decodes_blanks_repeats_and_trailing_space() {
        let charset: Charset = "a\nb\nc\n".parse().unwrap();
        // dict.len() = 3; num_classes = 5 => 0: blank, 1: 'a', 2: 'b', 3: 'c', 4: ' '
        let num_classes = 5;
        // Sequence indices: [1 ('a'), 1 ('a'), 0 (blank), 1 ('a'), 4 (' '), 2 ('b'), 3 ('c')]
        let seq = [1, 1, 0, 1, 4, 2, 3];
        let mut probs = vec![0.01f32; seq.len() * num_classes];
        for (t, &cls) in seq.iter().enumerate() {
            probs[t * num_classes + cls] = 0.96;
        }
        let (text, conf) = decode_ctc_greedy(&probs, seq.len(), num_classes, &charset);
        assert_eq!(text, "aa bc");
        assert!(conf > 0.9);
    }

    #[test]
    fn ctc_decodes_unnormalized_logits() {
        let charset: Charset = "h\ni\n".parse().unwrap();
        let num_classes = 3;
        let logits = vec![
            -2.0, 5.0, -1.0, // 'h'
            4.0, -1.0, -1.0, // blank
            -2.0, -1.0, 6.0, // 'i'
        ];
        let (text, conf) = decode_ctc_greedy(&logits, 3, num_classes, &charset);
        assert_eq!(text, "hi");
        assert!(conf > 0.95);
    }

    #[test]
    fn reorders_rtl_arabic_while_preserving_embedded_digits() {
        // In visual left-to-right order, Arabic glyphs read right-to-left (`ابحرم`) while
        // embedded LTR numbers (`2026`) and Latin tokens (`NoteSys`) read left-to-right.
        assert_eq!(postprocess_line_text("2026 ابحرم"), "مرحبا 2026");
        assert_eq!(postprocess_line_text("3.14 NoteSys ابحرم"), "مرحبا NoteSys 3.14");
        assert_eq!(postprocess_line_text("(2026) ابحرم"), "مرحبا (2026)");
    }
}
