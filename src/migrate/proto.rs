//! A schema-less reader for protobuf, enough to find the readable text inside GoodNotes' index and
//! page files without knowing their schema. It never fails on odd input: anything that does not parse
//! cleanly is simply not descended into.

/// Visit every length-delimited field, depth first; `f` gets the raw bytes of the field.
pub fn walk(bytes: &[u8], depth: usize, f: &mut dyn FnMut(&[u8])) {
    if depth > 8 {
        return;
    }
    let mut p = 0usize;
    // First check the whole buffer parses as a message; if not, it is not one.
    let mut fields: Vec<(u64, &[u8])> = Vec::new();
    while p < bytes.len() {
        let Some((key, n)) = varint(&bytes[p..]) else { return };
        p += n;
        match key & 7 {
            0 => {
                let Some((_, n)) = varint(&bytes[p..]) else { return };
                p += n;
            }
            1 => p += 8,
            5 => p += 4,
            2 => {
                let Some((len, n)) = varint(&bytes[p..]) else { return };
                p += n;
                let len = len as usize;
                if p.checked_add(len).is_none_or(|e| e > bytes.len()) {
                    return;
                }
                fields.push((key >> 3, &bytes[p..p + len]));
                p += len;
            }
            _ => return,
        }
        if p > bytes.len() {
            return;
        }
    }
    for (_, v) in fields {
        f(v);
        walk(v, depth + 1, f);
    }
}

fn varint(b: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, byte) in b.iter().enumerate().take(10) {
        v |= ((byte & 0x7f) as u64) << (7 * i);
        if byte & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

const FONT_WORDS: &[&str] = &["helvetica", "arial", "times", "courier", "georgia", "verdana", "avenir", "menlo", "sf pro", "noteworthy", "chalkboard", "marker felt", "palatino"];

fn looks_like_text(s: &str) -> bool {
    let t = s.trim();
    if t.chars().count() < 3 || t.chars().count() > 2000 {
        return false;
    }
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    let printable = t.chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').count();
    if printable != t.chars().count() || letters * 100 < t.chars().count() * 55 {
        return false;
    }
    // identifiers: UUIDs, hex, file names, font names
    let lower = t.to_lowercase();
    if uuid::Uuid::parse_str(t).is_ok() || FONT_WORDS.iter().any(|w| lower == *w) || t.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return false;
    }
    // a single token needs some length to count (words are fine, "xK3" is noise)
    t.contains(char::is_whitespace) || t.chars().count() >= 6
}

/// Readable strings found anywhere in `bytes` (deduplicated, in order of appearance).
pub fn strings(bytes: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    walk(bytes, 0, &mut |v| {
        if let Ok(s) = std::str::from_utf8(v)
            && looks_like_text(s)
            && seen.insert(s.to_string())
        {
            out.push(s.trim().to_string());
        }
    });
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn field(num: u64, payload: &[u8]) -> Vec<u8> {
        let mut v = vec![];
        let mut key = (num << 3) | 2;
        while key >= 0x80 {
            v.push((key & 0x7f) as u8 | 0x80);
            key >>= 7;
        }
        v.push(key as u8);
        let mut len = payload.len();
        while len >= 0x80 {
            v.push((len & 0x7f) as u8 | 0x80);
            len >>= 7;
        }
        v.push(len as u8);
        v.extend_from_slice(payload);
        v
    }

    #[test]
    fn text_is_found_in_nested_messages_and_noise_is_ignored() {
        let inner = [field(1, b"Lecture 4: Thermodynamics"), field(2, b"550e8400-e29b-41d4-a716-446655440000"), field(3, b"Helvetica")].concat();
        let msg = [field(1, &inner), field(2, b"second block of notes"), vec![0x08, 0x96, 0x01]].concat();
        assert_eq!(strings(&msg), vec!["Lecture 4: Thermodynamics", "second block of notes"]);
    }

    #[test]
    fn garbage_never_panics() {
        for seed in 0..200u32 {
            let junk: Vec<u8> = (0..300).map(|i| (seed.wrapping_mul(2654435761).wrapping_add(i * 40503) >> 7) as u8).collect();
            let _ = strings(&junk);
        }
        assert!(strings(&[]).is_empty());
        assert!(strings(&[0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f]).is_empty());
    }
}
