//! Unicode grapheme-cluster boundary navigation and BiDi base-direction detection.

/// Base reading direction for a paragraph (Unicode BiDi heuristic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BaseDirection {
    #[default]
    Ltr,
    Rtl,
}

#[inline]
fn is_extending_mark(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x0300..=0x036F
        | 0x0483..=0x0489
        | 0x0591..=0x05BD
        | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7
        | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670
        | 0x1AB0..=0x1AFF
        | 0x1DC0..=0x1DFF
        | 0x20D0..=0x20FF
        | 0xFE00..=0xFE0F
        | 0xFE20..=0xFE2F
        | 0x1F3FB..=0x1F3FF
        | 0xE0100..=0xE01EF
    )
}

#[inline]
fn is_regional_indicator(ch: char) -> bool {
    matches!(ch as u32, 0x1F1E6..=0x1F1FF)
}

/// Advance from byte index `byte_pos` to the next grapheme-cluster boundary in `s`.
pub fn next_grapheme_boundary(s: &str, byte_pos: usize) -> usize {
    if byte_pos >= s.len() {
        return s.len();
    }
    let mut i = byte_pos;
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    let Some(first) = s[i..].chars().next() else {
        return s.len();
    };
    i += first.len_utf8();

    if first == '\r' && s[i..].starts_with('\n') {
        return i + 1;
    }

    if is_regional_indicator(first)
        && let Some(second) = s[i..].chars().next()
        && is_regional_indicator(second)
    {
        i += second.len_utf8();
    }

    loop {
        let Some(next) = s[i..].chars().next() else {
            break;
        };
        if is_extending_mark(next) {
            i += next.len_utf8();
        } else if next == '\u{200D}' {
            i += next.len_utf8();
            if let Some(joined) = s[i..].chars().next() {
                i += joined.len_utf8();
            }
        } else {
            break;
        }
    }
    i
}

/// Move backward from `byte_pos` to the previous grapheme-cluster boundary in `s`.
pub fn prev_grapheme_boundary(s: &str, byte_pos: usize) -> usize {
    let target = byte_pos.min(s.len());
    if target == 0 {
        return 0;
    }
    let mut prev = 0usize;
    let mut cur = 0usize;
    while cur < target {
        prev = cur;
        let next = next_grapheme_boundary(s, cur);
        if next <= cur {
            break;
        }
        cur = next;
    }
    prev
}

/// Count visual grapheme clusters in `s` (accurate for decomposed accents, emoji ZWJ, CRLF).
pub fn grapheme_count(s: &str) -> usize {
    let mut count = 0usize;
    let mut pos = 0usize;
    while pos < s.len() {
        let next = next_grapheme_boundary(s, pos);
        if next <= pos {
            break;
        }
        count += 1;
        pos = next;
    }
    count
}

/// Detect the Unicode BiDi base direction from the first strong directional character.
pub fn detect_base_direction(s: &str) -> BaseDirection {
    for ch in s.chars() {
        let cp = ch as u32;
        if matches!(
            cp,
            0x0590..=0x05FF
            | 0x0600..=0x06FF
            | 0x0750..=0x077F
            | 0x08A0..=0x08FF
            | 0xFB50..=0xFDFF
            | 0xFE70..=0xFEFF
        ) {
            return BaseDirection::Rtl;
        }
        if ch.is_alphabetic() {
            return BaseDirection::Ltr;
        }
    }
    BaseDirection::Ltr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grapheme_navigation_handles_multilingual_combining_marks_zwj_and_bidi() {
        let de = "u\u{0308}ber café niño";
        assert_eq!(next_grapheme_boundary(de, 0), 3);
        assert_eq!(prev_grapheme_boundary(de, 3), 0);
        assert_eq!(grapheme_count("u\u{0308}"), 1);

        let scientist = "👩\u{200D}🔬";
        assert_eq!(grapheme_count(scientist), 1);
        assert_eq!(next_grapheme_boundary(scientist, 0), scientist.len());
        assert_eq!(prev_grapheme_boundary(scientist, scientist.len()), 0);

        assert_eq!(next_grapheme_boundary("a\r\nb", 1), 3);
        assert_eq!(detect_base_direction("Zürich 2026"), BaseDirection::Ltr);
        assert_eq!(detect_base_direction("مرحبا بالعالم"), BaseDirection::Rtl);
        assert_eq!(detect_base_direction("שלום עולם"), BaseDirection::Rtl);
    }
}
