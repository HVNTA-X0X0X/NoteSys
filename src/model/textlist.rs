//! Lists in text boxes: bullets, numbers and dashes are plain text markers at the start of a line,
//! so they survive export, search and copy/paste. Pressing Enter in a list starts the next item;
//! Enter on an empty item ends the list.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Numbered,
    Dash,
}

impl ListKind {
    /// The button cycle: off, bullets, numbers, dashes, off.
    pub fn next(current: Option<ListKind>) -> Option<ListKind> {
        match current {
            None => Some(ListKind::Bullet),
            Some(ListKind::Bullet) => Some(ListKind::Numbered),
            Some(ListKind::Numbered) => Some(ListKind::Dash),
            Some(ListKind::Dash) => None,
        }
    }

    fn marker(self, n: u32) -> String {
        match self {
            ListKind::Bullet => "\u{2022} ".to_string(),
            ListKind::Numbered => format!("{n}. "),
            ListKind::Dash => "\u{2013} ".to_string(),
        }
    }
}

/// The marker a line starts with: its kind, its length in characters and (for numbers) its value.
pub fn marker_of(line: &str) -> Option<(ListKind, usize, u32)> {
    let mut it = line.chars();
    let first = it.next()?;
    let second = it.next();
    match first {
        '\u{2022}' if second == Some(' ') => Some((ListKind::Bullet, 2, 0)),
        '\u{2013}' if second == Some(' ') => Some((ListKind::Dash, 2, 0)),
        c if c.is_ascii_digit() => {
            let digits: String = line.chars().take_while(|c| c.is_ascii_digit()).collect();
            let rest: Vec<char> = line.chars().skip(digits.len()).take(2).collect();
            if digits.len() <= 3 && rest == ['.', ' '] { Some((ListKind::Numbered, digits.len() + 2, digits.parse().ok()?)) } else { None }
        }
        _ => None,
    }
}

/// Lines as (first char index, text), split on `\n`.
fn lines_with_starts(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        out.push((start, line));
        start += line.chars().count() + 1;
    }
    out
}

/// Lines touched by the selection `(a, b)` (char indices, either order), as indices into `lines`.
fn touched(lines: &[(usize, &str)], sel: (usize, usize)) -> Vec<usize> {
    let (a, b) = (sel.0.min(sel.1), sel.0.max(sel.1));
    lines.iter().enumerate().filter(|(_, (s, l))| *s <= b && a <= s + l.chars().count()).map(|(i, _)| i).collect()
}

/// The list kind of the first line in the selection, if it has one.
pub fn current_kind(text: &str, sel: (usize, usize)) -> Option<ListKind> {
    let lines = lines_with_starts(text);
    let first = *touched(&lines, sel).first()?;
    marker_of(lines[first].1).map(|m| m.0)
}

/// Give every selected line the marker for `kind`, or strip markers when `kind` is `None`.
/// Returns the new text and where the cursor should go (the end of the last changed line).
pub fn apply_list(text: &str, sel: (usize, usize), kind: Option<ListKind>) -> (String, usize) {
    let lines = lines_with_starts(text);
    let hit = touched(&lines, sel);
    let mut out = String::new();
    let mut cursor = 0;
    let mut n = 0u32;
    for (i, (_, line)) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if hit.contains(&i) {
            let body: String = match marker_of(line) {
                Some((_, len, _)) => line.chars().skip(len).collect(),
                None => line.to_string(),
            };
            n += 1;
            if let Some(k) = kind {
                out.push_str(&k.marker(n));
            }
            out.push_str(&body);
            cursor = out.chars().count();
        } else {
            out.push_str(line);
        }
    }
    (out, cursor)
}

/// After the user typed Enter (`before` -> `after`, cursor just past the new newline), continue the
/// list: returns the text with the next marker added, or with the empty item removed.
pub fn continue_list(before: &str, after: &str, cursor: usize) -> Option<(String, usize)> {
    if cursor == 0 || after.chars().count() != before.chars().count() + 1 {
        return None;
    }
    let chars: Vec<char> = after.chars().collect();
    if chars.get(cursor - 1) != Some(&'\n') {
        return None;
    }
    let mut without = chars.clone();
    without.remove(cursor - 1);
    if without.iter().collect::<String>() != before {
        return None;
    }
    let line_start = chars[..cursor - 1].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let prev: String = chars[line_start..cursor - 1].iter().collect();
    let (kind, len, n) = marker_of(&prev)?;
    if prev.chars().count() == len {
        // Enter on an empty item: drop the marker and the newline.
        let mut rest = chars.clone();
        rest.drain(line_start..cursor);
        return Some((rest.into_iter().collect(), line_start));
    }
    let marker: Vec<char> = kind.marker(n + 1).chars().collect();
    let mut next = chars.clone();
    for (i, c) in marker.iter().enumerate() {
        next.insert(cursor + i, *c);
    }
    Some((next.into_iter().collect(), cursor + marker.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_recognised() {
        assert_eq!(marker_of("\u{2022} milk"), Some((ListKind::Bullet, 2, 0)));
        assert_eq!(marker_of("\u{2013} eggs"), Some((ListKind::Dash, 2, 0)));
        assert_eq!(marker_of("12. twelve"), Some((ListKind::Numbered, 4, 12)));
        assert_eq!(marker_of("1.5 litres"), None);
        assert_eq!(marker_of("2024. was a year").map(|m| m.0), None);
        assert_eq!(marker_of(""), None);
    }

    #[test]
    fn a_list_is_added_numbered_swapped_and_removed() {
        let (t, c) = apply_list("milk\neggs\nbread", (0, 14), Some(ListKind::Bullet));
        assert_eq!(t, "\u{2022} milk\n\u{2022} eggs\n\u{2022} bread");
        assert_eq!(c, t.chars().count());
        let (t, _) = apply_list(&t, (0, 9), Some(ListKind::Numbered));
        assert_eq!(t, "1. milk\n2. eggs\n\u{2022} bread", "only the selected lines change");
        let (t, _) = apply_list(&t, (0, 100), None);
        assert_eq!(t, "milk\neggs\nbread");
    }

    #[test]
    fn only_the_lines_the_cursor_touches_change() {
        let (t, c) = apply_list("a\nb\nc", (2, 2), Some(ListKind::Dash));
        assert_eq!(t, "a\n\u{2013} b\nc");
        assert_eq!(c, 5);
        assert_eq!(current_kind(&t, (3, 3)), Some(ListKind::Dash));
        assert_eq!(current_kind(&t, (0, 0)), None);
    }

    #[test]
    fn the_button_cycles_through_kinds() {
        let mut k = None;
        let mut seen = Vec::new();
        for _ in 0..4 {
            k = ListKind::next(k);
            seen.push(k);
        }
        assert_eq!(seen, vec![Some(ListKind::Bullet), Some(ListKind::Numbered), Some(ListKind::Dash), None]);
    }

    #[test]
    fn enter_continues_a_list_and_numbers_count_up() {
        let before = "\u{2022} milk";
        let after = "\u{2022} milk\n";
        let (t, c) = continue_list(before, after, after.chars().count()).unwrap();
        assert_eq!(t, "\u{2022} milk\n\u{2022} ");
        assert_eq!(c, t.chars().count());
        let before = "1. a\n2. b";
        let after = "1. a\n2. b\n";
        let (t, _) = continue_list(before, after, after.chars().count()).unwrap();
        assert_eq!(t, "1. a\n2. b\n3. ");
    }

    #[test]
    fn enter_in_the_middle_of_an_item_splits_it_with_a_marker() {
        let before = "\u{2022} ab";
        let after = "\u{2022} a\nb";
        let (t, c) = continue_list(before, after, 4).unwrap();
        assert_eq!(t, "\u{2022} a\n\u{2022} b");
        assert_eq!(c, 6);
    }

    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        let before = "\u{2022} milk\n\u{2022} ";
        let after = "\u{2022} milk\n\u{2022} \n";
        let (t, c) = continue_list(before, after, after.chars().count()).unwrap();
        assert_eq!(t, "\u{2022} milk\n");
        assert_eq!(c, 7);
    }

    #[test]
    fn ordinary_typing_and_plain_lines_are_left_alone() {
        assert!(continue_list("abc", "abcd", 4).is_none());
        assert!(continue_list("plain", "plain\n", 6).is_none());
        assert!(continue_list("\u{2022} a", "\u{2022} a\nb", 5).is_none(), "more than the newline changed");
    }
}
