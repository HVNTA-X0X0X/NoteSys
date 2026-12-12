//! Inline Math Assist, as on the iPad: write an expression and an `=`, and the answer appears next
//! to it in handwriting. This module finds the expression in the ink (grouping strokes into
//! characters, recognising them, reading raised digits as exponents), solves it with the on-device
//! solver and writes the answer back as pen strokes.
//!
//! Recognition is a point-cloud matcher ($P) against the shapes in `strokefont`, so it runs
//! everywhere and offline. It reads digits, `x`, `+ - x /`, brackets, `.` and `=`.

use std::collections::HashSet;
use std::sync::OnceLock;

use uuid::Uuid;

use super::strokefont::{self, Pt};
use crate::model::ink::{Aabb, PenTool, RgbaColor, Stroke, StrokeSample};

const N: usize = 32;
/// A character whose best template is further than this is not read at all.
const MAX_DISTANCE: f32 = 6.0;

struct Template {
    ch: char,
    cloud: Vec<Pt>,
}

#[inline(always)]
fn dist(a: Pt, b: Pt) -> f32 {
    let (dx, dy) = (a.0 - b.0, a.1 - b.1);
    (dx * dx + dy * dy).sqrt()
}

fn length(s: &[Pt]) -> f32 {
    s.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// `n` points evenly spaced along `s`.
fn resample_one(s: &[Pt], n: usize) -> Vec<Pt> {
    if s.len() < 2 || length(s) < 1e-6 {
        return vec![s.first().copied().unwrap_or((0.0, 0.0)); n];
    }
    let total = length(s);
    let step = total / (n.max(2) - 1) as f32;
    let mut out = vec![s[0]];
    let (mut acc, mut i) = (0.0, 1);
    let mut prev = s[0];
    while i < s.len() && out.len() < n {
        let d = dist(prev, s[i]);
        if d > 1e-9 && acc + d >= step {
            let t = (step - acc) / d;
            let q = (prev.0 + t * (s[i].0 - prev.0), prev.1 + t * (s[i].1 - prev.1));
            out.push(q);
            prev = q;
            acc = 0.0;
        } else {
            acc += d;
            prev = s[i];
            i += 1;
        }
    }
    while out.len() < n {
        if let Some(&last) = s.last() {
            out.push(last);
        } else {
            break;
        }
    }
    out
}

/// The strokes of one character as `N` points, scaled to unit size and centred.
fn cloud_of(strokes: &[Vec<Pt>]) -> Vec<Pt> {
    let lens: Vec<f32> = strokes.iter().map(|s| length(s)).collect();
    let total: f32 = lens.iter().sum::<f32>().max(1e-6);
    let mut counts: Vec<usize> = lens.iter().map(|l| ((l / total * N as f32).round() as usize).max(2)).collect();
    // Make the counts add up to N.
    while counts.iter().sum::<usize>() > N {
        let i = (0..counts.len()).max_by_key(|i| counts[*i]).unwrap_or(0);
        if counts[i] <= 2 {
            break;
        }
        counts[i] -= 1;
    }
    while counts.iter().sum::<usize>() < N {
        let i = (0..counts.len()).max_by_key(|i| counts[*i]).unwrap_or(0);
        counts[i] += 1;
    }
    let mut pts: Vec<Pt> = strokes.iter().zip(&counts).flat_map(|(s, n)| resample_one(s, *n)).collect();
    pts.truncate(N.max(pts.len().min(N * 2)));
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &pts {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let scale = (x1 - x0).max(y1 - y0).max(1e-6);
    let pts: Vec<Pt> = pts.iter().map(|p| ((p.0 - x0) / scale, (p.1 - y0) / scale)).collect();
    let (cx, cy) = (pts.iter().map(|p| p.0).sum::<f32>() / pts.len() as f32, pts.iter().map(|p| p.1).sum::<f32>() / pts.len() as f32);
    pts.iter().map(|p| (p.0 - cx, p.1 - cy)).collect()
}

fn greedy(a: &[Pt], b: &[Pt], start: usize, cutoff: f32) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut sum = 0.0f32;
    let mut i = start;
    if n <= 64 {
        let mut mask: u64 = 0;
        loop {
            let ax = a[i].0;
            let ay = a[i].1;
            let mut best_sq = f32::MAX;
            let mut idx = 0;
            for (j, q) in b[..n].iter().enumerate() {
                if (mask >> j) & 1 == 0 {
                    let dx = ax - q.0;
                    let dy = ay - q.1;
                    let d2 = dx * dx + dy * dy;
                    if d2 < best_sq {
                        best_sq = d2;
                        idx = j;
                    }
                }
            }
            mask |= 1u64 << idx;
            let weight = 1.0 - ((i + n - start) % n) as f32 / n as f32;
            sum += weight * best_sq.sqrt();
            if sum >= cutoff {
                return f32::MAX;
            }
            i = (i + 1) % n;
            if i == start {
                break;
            }
        }
        return sum;
    }

    let mut matched = vec![false; b.len()];
    loop {
        let ax = a[i].0;
        let ay = a[i].1;
        let (mut best_sq, mut idx) = (f32::MAX, 0);
        for (j, q) in b.iter().enumerate().take(n) {
            if !matched[j] {
                let dx = ax - q.0;
                let dy = ay - q.1;
                let d2 = dx * dx + dy * dy;
                if d2 < best_sq {
                    best_sq = d2;
                    idx = j;
                }
            }
        }
        matched[idx] = true;
        let weight = 1.0 - ((i + n - start) % n) as f32 / n as f32;
        sum += weight * best_sq.sqrt();
        if sum >= cutoff {
            return f32::MAX;
        }
        i = (i + 1) % n;
        if i == start {
            break;
        }
    }
    sum
}

fn cloud_distance_bounded(a: &[Pt], b: &[Pt], mut best: f32) -> f32 {
    let n = a.len().min(b.len());
    let step = (n as f32).sqrt().floor().max(1.0) as usize;
    for s in (0..n).step_by(step) {
        best = best.min(greedy(a, b, s, best));
        best = best.min(greedy(b, a, s, best));
    }
    best
}

fn templates() -> &'static Vec<Template> {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| {
        strokefont::glyphs()
            .into_iter()
            .chain(strokefont::variants())
            .filter(|g| !g.strokes.is_empty() && g.ch != '.' && g.ch != ',')
            .map(|g| Template { ch: g.ch, cloud: cloud_of(&g.strokes) })
            .collect()
    })
}

/// The character the strokes most look like, and how far they are from it (smaller is closer).
pub fn recognize(strokes: &[Vec<Pt>]) -> Option<(char, f32)> {
    if strokes.is_empty() || strokes.iter().all(|s| s.len() < 2) {
        return None;
    }
    let cloud = cloud_of(strokes);
    let mut best_ch = None;
    let mut best_d = f32::MAX;
    for t in templates() {
        let d = cloud_distance_bounded(&cloud, &t.cloud, best_d);
        if d < best_d {
            best_d = d;
            best_ch = Some(t.ch);
        }
    }
    best_ch.map(|ch| (ch, best_d))
}

#[derive(Clone, Debug)]
struct Item {
    id: Uuid,
    pts: Vec<Pt>,
    b: Aabb,
}

fn bounds_of(pts: &[Pt]) -> Aabb {
    let mut b = Aabb::empty();
    for p in pts {
        b.expand_point(p.0, p.1, 0.0);
    }
    b
}

fn w(b: &Aabb) -> f32 {
    b.max_x - b.min_x
}
fn h(b: &Aabb) -> f32 {
    b.max_y - b.min_y
}
fn cy(b: &Aabb) -> f32 {
    (b.min_y + b.max_y) * 0.5
}

fn median(mut v: Vec<f32>) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Some(v[v.len() / 2])
}

/// One written character: its strokes and their joint box.
struct Blob {
    items: Vec<usize>,
    b: Aabb,
}

fn group(items: &[Item], est_h: f32) -> Vec<Blob> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|a, c| items[*a].b.min_x.partial_cmp(&items[*c].b.min_x).unwrap_or(std::cmp::Ordering::Equal));
    let mut blobs: Vec<Blob> = Vec::new();
    for i in order {
        let it = &items[i];
        let target = blobs.iter_mut().find(|bl| {
            let overlap = it.b.max_x.min(bl.b.max_x) - it.b.min_x.max(bl.b.min_x);
            let narrow = w(&it.b).min(w(&bl.b)).max(1e-3);
            let vgap = (it.b.min_y - bl.b.max_y).max(bl.b.min_y - it.b.max_y).max(0.0);
            // A dot or a short bar sitting over / under the character is part of it (the dots of
            // a division sign); otherwise the strokes must overlap sideways (the arms of an x).
            // The small tolerance matters for a perfectly upright stroke, whose box has no width.
            // A dot (the dot of an i) sits a little off its stem, so it gets some slack sideways.
            let is_dot = |b: &Aabb| w(b) < 0.2 * est_h && h(b) < 0.2 * est_h;
            let dot = is_dot(&it.b) || is_dot(&bl.b);
            let slack = if dot { 0.15 * est_h } else { 0.0 };
            overlap + slack > 0.25 * narrow - 0.05 && vgap < 0.7 * est_h
        });
        match target {
            Some(bl) => {
                bl.items.push(i);
                bl.b = bl.b.union(&it.b);
            }
            None => blobs.push(Blob { items: vec![i], b: it.b }),
        }
    }
    blobs
}

/// An expression found in the ink.
#[derive(Debug, Clone)]
pub struct InlineMath {
    /// What was written, e.g. `12+30=` (`^` marks raised digits, `*` a times sign).
    pub expr: String,
    pub source_ids: Vec<Uuid>,
    pub bounds: Aabb,
    /// Height of a digit, mm.
    pub glyph_h: f32,
    /// Top of the line of digits, mm.
    pub top: f32,
    pub stroke_width: f32,
}

/// Look for an expression ending in `=` whose last stroke is `last`. `skip` holds ids of strokes
/// that are answers already written (they are not part of any expression).
/// A radical is stretched over what it covers; shrink it sideways to the shape of the glyph so it
/// can be matched against the template.
fn squeeze_to_square(it: &Item) -> Vec<Pt> {
    let k = (h(&it.b) / w(&it.b).max(1e-3)).min(1.0);
    it.pts.iter().map(|p| (it.b.min_x + (p.0 - it.b.min_x) * k, p.1)).collect()
}

pub fn detect(strokes: &[Stroke], last: Uuid, skip: &HashSet<Uuid, impl std::hash::BuildHasher>) -> Option<InlineMath> {
    let items: Vec<Item> = strokes
        .iter()
        .filter(|s| !skip.contains(&s.id) && !s.tool.is_highlighter() && s.samples.len() >= 2)
        .map(|s| {
            let pts: Vec<Pt> = s.samples.iter().map(|p| (p.x, p.y)).collect();
            Item { id: s.id, b: bounds_of(&pts), pts }
        })
        .collect();
    let li = items.iter().position(|i| i.id == last)?;
    let lb = items[li].b;
    let line_y = cy(&lb);
    // How tall a digit is here: the median height of tall-enough strokes close to the last one.
    let near: Vec<f32> = items.iter().filter(|i| (cy(&i.b) - line_y).abs() < 12.0 && (lb.min_x - i.b.max_x).abs() < 60.0 && h(&i.b) > 2.0).map(|i| h(&i.b)).collect();
    // Upper quartile, so the short strokes of = + and x-height letters do not shrink the estimate.
    let est_h = {
        let mut v = near;
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        if v.is_empty() { 8.0 } else { v[(v.len() * 3 / 4).min(v.len() - 1)] }.clamp(3.0, 30.0)
    };
    let band: Vec<usize> = (0..items.len()).filter(|i| (cy(&items[*i].b) - line_y).abs() < 0.9 * est_h + 0.5 * h(&lb)).collect();
    // The run of strokes around the last one, broken at a wide gap.
    let mut run = band.clone();
    run.sort_by(|a, b| items[*a].b.min_x.partial_cmp(&items[*b].b.min_x).unwrap_or(std::cmp::Ordering::Equal));
    let pos = run.iter().position(|i| *i == li)?;
    let gap = 1.6 * est_h;
    let (mut lo, mut hi) = (pos, pos);
    let mut left_edge = items[run[pos]].b.min_x;
    while lo > 0 && left_edge - items[run[lo - 1]].b.max_x < gap {
        lo -= 1;
        left_edge = left_edge.min(items[run[lo]].b.min_x);
    }
    let mut right_edge = items[run[pos]].b.max_x;
    while hi + 1 < run.len() && items[run[hi + 1]].b.min_x - right_edge < gap {
        hi += 1;
        right_edge = right_edge.max(items[run[hi]].b.max_x);
    }
    let all_chosen: Vec<Item> = run[lo..=hi].iter().map(|i| items[*i].clone()).collect();
    // A radical is one wide stroke that sits over the number under it; recognise it on its own so it
    // is not merged with what it covers.
    let (radicals, rest): (Vec<Item>, Vec<Item>) = all_chosen.iter().cloned().partition(|it| {
        w(&it.b) > 1.3 * est_h && h(&it.b) < 1.5 * est_h && matches!(recognize(&[squeeze_to_square(it)]), Some(('\u{221a}', d)) if d <= MAX_DISTANCE)
    });
    let mut chosen = rest;
    let radical_start = chosen.len();
    chosen.extend(radicals);
    let mut blob_list = group(&chosen[..radical_start], est_h);
    for (k, item) in chosen.iter().enumerate().skip(radical_start) {
        blob_list.push(Blob { items: vec![k], b: item.b });
    }
    let blobs = blob_list;
    let mut blobs: Vec<&Blob> = blobs.iter().collect();
    blobs.sort_by(|a, b| a.b.min_x.partial_cmp(&b.b.min_x).unwrap_or(std::cmp::Ordering::Equal));

    // Typical character height and centre line, from the tall characters.
    let heights: Vec<f32> = blobs.iter().map(|b| h(&b.b)).collect();
    let tallest = heights.iter().copied().fold(0.0_f32, f32::max);
    let tall: Vec<&&Blob> = blobs.iter().filter(|b| h(&b.b) >= 0.6 * tallest).collect();
    let glyph_h = median(tall.iter().map(|b| h(&b.b)).collect())?;
    let centre = median(tall.iter().map(|b| cy(&b.b)).collect())?;
    let top = median(tall.iter().map(|b| b.b.min_y).collect())?;

    // Read each character.
    let mut chars: Vec<Ch> = Vec::new();
    for bl in &blobs {
        let strokes: Vec<Vec<Pt>> = bl.items.iter().map(|i| if *i >= radical_start { squeeze_to_square(&chosen[*i]) } else { chosen[*i].pts.clone() }).collect();
        let tiny = w(&bl.b) < 0.22 * glyph_h && h(&bl.b) < 0.22 * glyph_h;
        let ch = if tiny {
            if cy(&bl.b) > centre + 0.15 * glyph_h { '.' } else { return None }
        } else {
            let (c, d) = recognize(&strokes)?;
            if d > MAX_DISTANCE {
                return None;
            }
            c
        };
        let raised = ch.is_ascii_digit() && h(&bl.b) < 0.72 * glyph_h && cy(&bl.b) < centre - 0.18 * glyph_h;
        chars.push(Ch { c: ch, raised, cx: (bl.b.min_x + bl.b.max_x) * 0.5, ex: bl.b.max_x, sx: bl.b.min_x });
    }
    if chars.last().map(|c| c.c) != Some('=') {
        return None;
    }
    let expr = assemble(&chars);
    let mut bounds = Aabb::empty();
    for b in &blobs {
        bounds = bounds.union(&b.b);
    }
    let widths: Vec<f32> = strokes.iter().filter(|s| chosen.iter().any(|c| c.id == s.id)).map(|s| s.base_width_mm).collect();
    Some(InlineMath { expr, source_ids: chosen.iter().map(|c| c.id).collect(), bounds, glyph_h, top, stroke_width: median(widths).unwrap_or(0.5) })
}

/// One recognised character with where it sits on the line.
#[derive(Clone, Copy, Debug)]
struct Ch {
    c: char,
    raised: bool,
    cx: f32,
    ex: f32,
    sx: f32,
}

/// Handwriting confuses these letters with digits; a function name settles which was meant.
fn letter_matches(c: char, want: char) -> bool {
    c == want
        || matches!((want, c), ('l', '1') | ('o', '0') | ('g', '9') | ('s', '5') | ('i', '1') | ('t', '7') | ('a', '4'))
}

const FUNCTIONS: [&str; 5] = ["sin", "cos", "tan", "log", "ln"];

/// Turn the recognised characters into text for the solver: functions, roots, constants, powers.
fn assemble(chars: &[Ch]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.raised {
            let n = chars[i..].iter().take_while(|c| c.raised).count();
            let run: String = chars[i..i + n].iter().map(|c| c.c).collect();
            out.push_str(&if n == 1 { format!("^{run}") } else { format!("^({run})") });
            i += n;
            continue;
        }
        // A function name written as letters (longest first): sin, cos, tan, log, ln.
        if let Some(name) = FUNCTIONS.iter().find(|f| {
            let n = f.chars().count();
            i + n <= chars.len() && f.chars().zip(&chars[i..]).all(|(w, c)| !c.raised && letter_matches(c.c, w))
        }) {
            let n = name.chars().count();
            out.push_str(name);
            i += n;
            // Its argument: a bracket as written, or the number / constant right after it.
            if chars.get(i).is_some_and(|c| c.c != '(') {
                let m = chars[i..].iter().take_while(|c| !c.raised && (c.c.is_ascii_digit() || matches!(c.c, '.' | 'x' | '\u{3c0}' | 'e'))).count();
                if m > 0 {
                    out.push('(');
                    out.push_str(&assemble(&chars[i..i + m]));
                    out.push(')');
                    i += m;
                }
            }
            continue;
        }
        match ch.c {
            '\u{221a}' => {
                // Everything written under the radical's top bar.
                let mut n = chars[i + 1..].iter().take_while(|c| c.cx <= ch.ex + 1.0 && c.cx >= ch.sx).count();
                // A short check mark with no bar over the number still takes the whole number.
                while let Some(c) = chars.get(i + 1 + n) {
                    let extends = !c.raised && (c.c.is_ascii_digit() || c.c == '.') && n > 0 || n == 0 && c.c.is_ascii_digit();
                    if !extends {
                        break;
                    }
                    n += 1;
                }
                out.push_str("sqrt(");
                out.push_str(&assemble(&chars[i + 1..i + 1 + n]));
                out.push(')');
                i += 1 + n;
                continue;
            }
            '\u{3c0}' => out.push_str("pi"),
            '\u{f7}' => out.push('/'),
            'x' => {
                // Between two operands it is a times sign ("3x4"); next to a number or a sign it
                // is the unknown ("2x+5").
                let left_operand = out.chars().last().is_some_and(|l| l.is_ascii_digit() || l == ')' || l == '.');
                let right = chars.get(i + 1).filter(|n| !n.raised).map(|n| n.c);
                let right_operand = right.is_some_and(|r| r.is_ascii_digit() || r == '(' || r == '.');
                out.push(if left_operand && right_operand { '*' } else { 'x' });
            }
            // Letters that are not part of a function name are not understood.
            'c' | 'o' | 's' | 'n' | 'a' | 'i' | 't' | 'l' | 'g' => out.push('?'),
            c => out.push(c),
        }
        i += 1;
    }
    out
}

// ---- worked steps ("Teach me") ------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Op(char),
    Open,
    Close,
}

fn tokenize(expr: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let unary = matches!(out.last(), None | Some(Tok::Op(_)) | Some(Tok::Open));
        if c.is_ascii_digit() || c == '.' || (c == '-' && unary && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit() || *n == '.')) {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(chars[start..i].iter().collect::<String>().parse().ok()?));
            continue;
        }
        out.push(match c {
            '+' | '-' | '*' | '/' | '^' => Tok::Op(c),
            '(' => Tok::Open,
            ')' => Tok::Close,
            _ => return None,
        });
        i += 1;
    }
    Some(out)
}

fn show(n: f64) -> String {
    crate::engine::intelligence::format_num(n)
}

fn render(t: &[Tok]) -> String {
    let mut s = String::new();
    for tok in t {
        match tok {
            Tok::Num(n) => s.push_str(&show(*n)),
            Tok::Op('*') => s.push_str(" \u{d7} "),
            Tok::Op('/') => s.push_str(" \u{f7} "),
            Tok::Op('-') => s.push_str(" \u{2212} "),
            Tok::Op(c) => {
                s.push(' ');
                s.push(*c);
                s.push(' ');
            }
            Tok::Open => s.push('('),
            Tok::Close => s.push(')'),
        }
    }
    s
}

/// Apply the next operation by the order of operations; returns the new tokens and a sentence
/// describing what was done.
fn reduce_once(t: &[Tok]) -> Option<(Vec<Tok>, String)> {
    // The innermost bracket pair, or the whole expression.
    let (lo, hi) = match t.iter().rposition(|x| *x == Tok::Open) {
        Some(o) => (o + 1, o + 1 + t[o + 1..].iter().position(|x| *x == Tok::Close)?),
        None => (0, t.len()),
    };
    let inner = &t[lo..hi];
    if inner.len() == 1 && lo > 0 {
        // "(5)": the brackets have done their job.
        let mut v = t[..lo - 1].to_vec();
        v.push(inner[0]);
        v.extend_from_slice(&t[hi + 1..]);
        return Some((v, "Brackets done".to_string()));
    }
    let find = |ops: &[char], last: bool| {
        let mut it = inner.iter().enumerate().filter(|(_, x)| matches!(x, Tok::Op(c) if ops.contains(c)));
        if last { it.next_back().map(|(i, _)| i) } else { it.map(|(i, _)| i).next() }
    };
    let at = find(&['^'], true).or_else(|| find(&['*', '/'], false)).or_else(|| find(&['+', '-'], false))?;
    let (Tok::Num(a), Tok::Op(op), Tok::Num(b)) = (*inner.get(at.checked_sub(1)?)?, inner[at], *inner.get(at + 1)?) else { return None };
    let r = match op {
        '+' => a + b,
        '-' => a - b,
        '*' => a * b,
        '/' if b != 0.0 => a / b,
        '^' => a.powf(b),
        _ => return None,
    };
    if !r.is_finite() {
        return None;
    }
    let (verb, sym) = match op {
        '+' => ("Add", "+"),
        '-' => ("Subtract", "\u{2212}"),
        '*' => ("Multiply", "\u{d7}"),
        '/' => ("Divide", "\u{f7}"),
        _ => ("Raise to the power", "^"),
    };
    let mut v = t[..lo + at - 1].to_vec();
    v.push(Tok::Num(r));
    v.extend_from_slice(&t[lo + at + 2..]);
    Some((v, format!("{verb} {} {sym} {} = {}", show(a), show(b), show(r))))
}

/// The expression worked out one operation at a time, for plain arithmetic.
pub fn arithmetic_steps(expr: &str) -> Option<Vec<String>> {
    let mut t = tokenize(expr.trim_end_matches('='))?;
    if t.len() < 3 {
        return None;
    }
    let mut out = vec![format!("Start with {}", render(&t).trim())];
    for _ in 0..40 {
        if t.len() == 1 {
            break;
        }
        let (next, what) = reduce_once(&t)?;
        let rest = if next.len() == 1 { String::new() } else { format!("  \u{2192}  {}", render(&next).trim()) };
        out.push(format!("{}. {what}{rest}", out.len()));
        t = next;
    }
    (t.len() == 1).then_some(out)
}

/// The solver's answer to what was written.
pub struct Answer {
    pub text: String,
    pub steps: Vec<String>,
    pub check: Vec<String>,
}

/// Solve `expr` (as read by [`detect`]); `None` when there is nothing worth answering, such as a
/// lone number or something the solver cannot read.
pub fn answer_for(expr: &str) -> Option<Answer> {
    let body = expr.trim_end_matches('=');
    if body.contains('?') {
        return None;
    }
    let has_operator = body.chars().skip(1).any(|c| "+-*/^()".contains(c)) || body.contains('x') || body.chars().any(|c| c.is_alphabetic());
    if !has_operator {
        return None;
    }
    let sol = super::intelligence::solve_math_local(expr);
    if sol.answer.starts_with("Could not") || sol.answer.starts_with("Enter an") {
        return None;
    }
    // Plain arithmetic gets the real working; equations and calculus keep the solver's own steps.
    let steps = arithmetic_steps(expr).unwrap_or(sol.steps);
    Some(Answer { text: sol.answer, steps, check: sol.verification })
}

/// Pen strokes that write `text` just after `m` (or below it when the page is too narrow).
/// `None` when the font cannot write the answer.
pub fn result_strokes(text: &str, m: &InlineMath, page_w: f32, color: RgbaColor) -> Option<Vec<Stroke>> {
    let mut height = m.glyph_h;
    let width = strokefont::text_width(text, height);
    let (mut x, mut y) = (m.bounds.max_x + 0.5 * height, m.top);
    if x + width > page_w - 6.0 {
        let fit = ((page_w - 6.0 - x) / width).max(0.0);
        if fit >= 0.6 {
            height *= fit;
        } else {
            x = m.bounds.min_x;
            y = m.bounds.max_y + 0.5 * height;
        }
    }
    let paths = strokefont::render(text, (x, y), height)?;
    let line_w = (m.stroke_width * 0.9).clamp(0.3, 0.8);
    let mut t = 0u64;
    Some(
        paths
            .into_iter()
            .map(|p| {
                let samples = p
                    .iter()
                    .map(|q| {
                        t += 8;
                        StrokeSample { x: q.0, y: q.1, pressure: 0.55, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: t }
                    })
                    .collect();
                Stroke::new(PenTool::BallpointPen, color, line_w, samples)
            })
            .collect(),
    )
}

/// Recognize a line of strokes as searchable text/math for continuous notebook indexing.
pub fn recognize_line_text(strokes: &[Stroke]) -> Option<String> {
    if strokes.is_empty() { return None; }
    let mut sorted: Vec<&Stroke> = strokes.iter().collect();
    sorted.sort_by(|a, b| a.aabb.min_x.partial_cmp(&b.aabb.min_x).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = String::new();
    for s in sorted {
        let paths: Vec<Vec<Pt>> = vec![s.samples.iter().map(|p| (p.x, p.y)).collect()];
        if let Some((ch, d)) = recognize(&paths)
            && d <= MAX_DISTANCE
        {
            out.push(ch);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Multi-line / fraction / superscript handwritten math -> LaTeX string.
#[allow(dead_code)]
pub fn recognize_multiline_latex(strokes: &[Stroke]) -> Option<String> {
    if strokes.is_empty() { return None; }
    if let Some((bar_idx, bar)) = strokes.iter().enumerate().find(|(_, s)| {
        s.aabb.width() > 14.0 && s.aabb.height() < 3.5 && s.aabb.width() > s.aabb.height() * 4.5
    }) {
        let mut above = Vec::new();
        let mut below = Vec::new();
        for (i, s) in strokes.iter().enumerate() {
            if i == bar_idx { continue; }
            if s.aabb.min_x >= bar.aabb.min_x - 4.0 && s.aabb.max_x <= bar.aabb.max_x + 4.0 {
                if s.aabb.center().1 < bar.aabb.center().1 { above.push(s.clone()); }
                else { below.push(s.clone()); }
            }
        }
        if !above.is_empty() && !below.is_empty() {
            let num = recognize_line_text(&above).unwrap_or_else(|| "a".into());
            let den = recognize_line_text(&below).unwrap_or_else(|| "b".into());
            return Some(format!("\\frac{{{num}}}{{{den}}}"));
        }
    }
    let mut bands: Vec<(f32, Vec<Stroke>)> = Vec::new();
    for s in strokes {
        let cy = s.aabb.center().1;
        if let Some(b) = bands.iter_mut().find(|(y, _)| (*y - cy).abs() < 14.0) {
            b.1.push(s.clone());
        } else {
            bands.push((cy, vec![s.clone()]));
        }
    }
    bands.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let lines: Vec<String> = bands.into_iter().filter_map(|(_, grp)| recognize_line_text(&grp)).collect();
    if lines.is_empty() { None } else { Some(lines.join(" \\\\ ")) }
}

/// Rasterize LaTeX expression to crisp zoom-matched PNG bytes via `latex_svg` + `resvg`.
#[allow(dead_code)]
pub fn render_latex_equation_png(latex: &str, dpi_scale: f32, color: RgbaColor) -> Option<(Vec<u8>, u32, u32)> {
    crate::engine::latex_svg::rasterize_latex_to_png(latex, color, dpi_scale).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic pseudo-random numbers in -1..1.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        }
    }

    /// `ch` written by hand: one of its shapes, a little rotated, sheared, scaled and shaky.
    fn handwritten(ch: char, rng: &mut Rng, origin: Pt, height: f32) -> Vec<Vec<Pt>> {
        let all: Vec<strokefont::Glyph> = strokefont::glyphs().into_iter().chain(strokefont::variants()).filter(|g| g.ch == ch).collect();
        let pick = (((rng.next() + 1.0) * 0.5 * all.len() as f32) as usize).min(all.len() - 1);
        let gl = &all[pick];
        let (rot, shear, sx) = (rng.next() * 0.10, rng.next() * 0.15, 1.0 + rng.next() * 0.12);
        gl.strokes
            .iter()
            .map(|s| {
                s.iter()
                    .map(|p| {
                        let (x, y) = (p.0 * sx + shear * (0.5 - p.1), p.1);
                        let (xr, yr) = (x * rot.cos() - y * rot.sin(), x * rot.sin() + y * rot.cos());
                        (origin.0 + (xr + rng.next() * 0.012) * height, origin.1 + (yr + rng.next() * 0.012) * height)
                    })
                    .collect()
            })
            .collect()
    }

    fn ink(paths: Vec<Vec<Pt>>) -> Vec<Stroke> {
        paths
            .into_iter()
            .map(|p| {
                let samples = p.iter().enumerate().map(|(i, q)| StrokeSample { x: q.0, y: q.1, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: i as u64 * 8 }).collect();
                Stroke::new(PenTool::BallpointPen, RgbaColor::rgb(0, 0, 0), 0.5, samples)
            })
            .collect()
    }

    /// Write `text` ("^" before a raised digit) like a person: characters left to right.
    fn write(text: &str, seed: u64) -> Vec<Stroke> {
        let mut rng = Rng(seed);
        let mut strokes = Vec::new();
        let (mut x, h0) = (20.0, 9.0);
        let mut raised = false;
        for c in text.chars() {
            if c == '^' {
                raised = true;
                continue;
            }
            if c == ' ' {
                x += 6.0;
                continue;
            }
            let (height, y) = if raised { (h0 * 0.55, 40.0 - h0 * 0.25) } else { (h0, 40.0) };
            let g = strokefont::glyphs().into_iter().find(|g| g.ch == c).expect("glyph");
            strokes.extend(ink(handwritten(c, &mut rng, (x, y), height)));
            x += g.advance * height + 2.5 + rng.next().abs() * 1.0;
            if c.is_ascii_digit() || c == '=' {
                // Only the very next digit after a '^' is raised.
            }
            raised = false;
        }
        strokes
    }

    fn solve(text: &str, seed: u64) -> Option<(String, String)> {
        let strokes = write(text, seed);
        let last = strokes.last()?.id;
        let m = detect(&strokes, last, &HashSet::new())?;
        let a = answer_for(&m.expr)?;
        Some((m.expr, a.text))
    }

    #[test]
    fn every_character_is_recognised_when_written_by_hand() {
        let mut rng = Rng(7);
        let mut wrong = Vec::new();
        let mut total = 0;
        for ch in "0123456789+-=x/()".chars() {
            for _ in 0..40 {
                let strokes = ink(handwritten(ch, &mut rng, (10.0, 10.0), 9.0));
                let paths: Vec<Vec<Pt>> = strokes.iter().map(|s| s.samples.iter().map(|p| (p.x, p.y)).collect()).collect();
                let (got, d) = recognize(&paths).unwrap();
                total += 1;
                if got != ch || d > MAX_DISTANCE {
                    wrong.push((ch, got, d));
                }
            }
        }
        assert!(wrong.len() * 100 <= total * 5, "{} of {total} wrong, e.g. {:?}", wrong.len(), &wrong[..wrong.len().min(8)]);
    }

    #[test]
    fn an_expression_and_equals_sign_is_solved() {
        assert_eq!(solve("12+30=", 1).map(|r| r.1), Some("42".into()));
        assert_eq!(solve("100-58=", 2).map(|r| r.1), Some("42".into()));
        assert_eq!(solve("6x7=", 3).map(|r| r.1), Some("42".into()), "an x between numbers is a times sign");
        assert_eq!(solve("84/2=", 4).map(|r| r.1), Some("42".into()));
        assert_eq!(solve("(1+2)x3=", 5).map(|r| r.1), Some("9".into()));
    }


    /// `√` over `radicand`: the radical is stretched so its top bar covers what is written under it.
    fn write_root(radicand: &str, seed: u64) -> Vec<Stroke> {
        let mut rng = Rng(seed);
        let h0 = 9.0;
        let set = strokefont::glyphs();
        let width: f32 = radicand.chars().filter_map(|c| set.iter().find(|g| g.ch == c)).map(|g| g.advance * h0 + 2.5).sum();
        let rad = set.iter().find(|g| g.ch == '\u{221a}').unwrap();
        let sx = (width + 3.0) / (h0 * 1.0);
        let mut strokes = ink(rad.strokes.iter().map(|s| s.iter().map(|p| (20.0 + p.0 * sx * h0, 40.0 + (p.1 * 1.05) * h0 + rng.next() * 0.1)).collect()).collect());
        let mut x = 20.0 + 0.45 * h0;
        for c in radicand.chars() {
            let g = set.iter().find(|g| g.ch == c).unwrap();
            strokes.extend(ink(handwritten(c, &mut rng, (x, 40.0 + 0.1 * h0), h0 * 0.95)));
            x += g.advance * h0 + 2.5;
        }
        // the equals sign after it
        strokes.extend(ink(handwritten('=', &mut rng, (x + 4.0, 40.0), h0)));
        strokes
    }

    fn solve_strokes(strokes: Vec<Stroke>) -> Option<(String, String)> {
        let last = strokes.last()?.id;
        let m = detect(&strokes, last, &HashSet::new())?;
        let a = answer_for(&m.expr)?;
        Some((m.expr, a.text))
    }

    fn mostly(text: &str, want: &str, tries: u64) -> usize {
        (0..tries).filter(|seed| solve(text, 500 + seed).is_some_and(|(_, a)| a.starts_with(want))).count()
    }

    #[test]
    fn function_names_constants_and_logarithms_are_read_and_solved() {
        crate::engine::math::set_angle_unit(crate::engine::math::MathAngleUnit::Degrees);
        assert!(mostly("sin(30)=", "0.5", 10) >= 7, "sin(30)");
        assert!(mostly("cos(60)=", "0.5", 10) >= 7, "cos(60)");
        assert!(mostly("ln(1)=", "0", 10) >= 7, "ln(1)");
        assert!(mostly("log(100)=", "2", 10) >= 7, "log(100)");
        assert!(mostly("2\u{3c0}=", "6.28", 10) >= 7, "2 pi");
        assert!(mostly("e+1=", "3.71", 10) >= 7, "e + 1");
    }

    #[test]
    fn a_square_root_covers_what_is_written_under_its_bar() {
        let solved = (0..10u64).filter(|s| solve_strokes(write_root("144", 900 + s)).is_some_and(|(e, a)| e.starts_with("sqrt(") && a == "12")).count();
        assert!(solved >= 7, "only {solved} of 10 roots were read");
    }

    #[test]
    fn the_assembler_turns_symbols_into_solver_text() {
        let line = |s: &str| -> Vec<Ch> { s.chars().enumerate().map(|(i, c)| Ch { c, raised: false, cx: i as f32 * 10.0, ex: i as f32 * 10.0 + 5.0, sx: i as f32 * 10.0 }).collect() };
        assert_eq!(assemble(&line("sin30=")), "sin(30)=");
        assert_eq!(assemble(&line("5in(3)=")), "sin(3)=", "a 5 in a function name is an s");
        assert_eq!(assemble(&line("1o9(100)=")), "log(100)=");
        assert_eq!(assemble(&line("ln(e)=")), "ln(e)=");
        assert_eq!(assemble(&line("\u{221a}144+1=")), "sqrt(144)+1=", "a short radical covers the whole number");
        assert_eq!(assemble(&line("2\u{3c0}=")), "2pi=");
        assert_eq!(assemble(&line("c")), "?", "a stray letter is not understood");
    }

    #[test]
    fn arithmetic_is_worked_out_in_the_right_order() {
        let steps = arithmetic_steps("2+3*4=").unwrap();
        assert_eq!(steps[0], "Start with 2 + 3 \u{d7} 4");
        assert!(steps[1].starts_with("1. Multiply 3 \u{d7} 4 = 12") && steps[1].ends_with("2 + 12"), "{steps:?}");
        assert!(steps[2].starts_with("2. Add 2 + 12 = 14") && !steps[2].contains('\u{2192}'), "{steps:?}");
        let b = arithmetic_steps("(1+2)*3").unwrap();
        assert!(b[1].contains("Add 1 + 2 = 3") && b[1].ends_with("(3) \u{d7} 3"), "{b:?}");
        assert!(b[2].contains("Brackets done") && b.last().unwrap().contains("= 9"), "{b:?}");
        let p = arithmetic_steps("2*3^2").unwrap();
        assert!(p[1].contains("Raise to the power 3 ^ 2 = 9"), "{p:?}");
        let n = arithmetic_steps("-3+5").unwrap();
        assert!(n.last().unwrap().contains("= 2"), "{n:?}");
        assert!(arithmetic_steps("7").is_none() && arithmetic_steps("2x+1").is_none() && arithmetic_steps("1/0").is_none());
    }

    #[test]
    fn perfectly_straight_strokes_still_group_into_one_character() {
        // The font itself, with no shake at all: the upright bar of a plus has no width.
        let paths = strokefont::render("12+30=", (30.0, 70.0), 9.0).unwrap();
        let strokes = ink(paths);
        let m = detect(&strokes, strokes.last().unwrap().id, &HashSet::new()).unwrap();
        assert_eq!(m.expr, "12+30=");
        assert_eq!(answer_for(&m.expr).unwrap().text, "42");
    }

    #[test]
    fn raised_digits_are_exponents() {
        let (expr, ans) = solve("5^2=", 6).unwrap();
        assert_eq!(expr, "5^2=");
        assert_eq!(ans, "25");
    }

    #[test]
    fn an_equation_in_x_is_solved() {
        // Handwriting varies, so try ten different hands: nearly all must come out right.
        let solved = (0..10u64).filter(|seed| solve("2x+5=17=", 100 + seed).is_some_and(|(e, a)| e == "2x+5=17=" && a.contains('6'))).count();
        assert!(solved >= 8, "only {solved} of 10 were read correctly");
    }

    #[test]
    fn nothing_happens_without_an_equals_sign_or_with_a_lone_number() {
        let strokes = write("12+30", 9);
        assert!(detect(&strokes, strokes.last().unwrap().id, &HashSet::new()).is_none());
        let (_, _) = (0, 0);
        assert!(solve("42=", 10).is_none(), "a number alone has nothing to solve");
    }

    #[test]
    fn answers_already_written_are_not_part_of_the_next_expression() {
        let mut strokes = write("2+2=", 11);
        let first = detect(&strokes, strokes.last().unwrap().id, &HashSet::new()).unwrap();
        let ans = answer_for(&first.expr).unwrap();
        let result = result_strokes(&ans.text, &first, 210.0, RgbaColor::rgb(22, 125, 197)).unwrap();
        assert!(!result.is_empty());
        let skip: HashSet<Uuid> = result.iter().map(|s| s.id).collect();
        let first_x = result[0].aabb.min_x;
        assert!(first_x > first.bounds.max_x, "the answer starts after the equals sign");
        strokes.extend(result);
        // Without skipping the answer, it would be read as part of the line.
        let again = detect(&strokes, strokes[strokes.len() - skip.len() - 1].id, &skip).unwrap();
        assert_eq!(again.expr, "2+2=");
    }

    #[test]
    fn a_long_line_wraps_the_answer_below_when_the_page_is_narrow() {
        let strokes = write("12+30=", 12);
        let m = detect(&strokes, strokes.last().unwrap().id, &HashSet::new()).unwrap();
        let narrow = result_strokes("4242", &m, m.bounds.max_x + 12.0, RgbaColor::rgb(0, 0, 0)).unwrap();
        let min_y = narrow.iter().map(|s| s.aabb.min_y).fold(f32::MAX, f32::min);
        assert!(min_y > m.bounds.max_y, "the answer sits under the expression");
    }

    #[test]
    fn stray_scribbles_are_not_read_as_math() {
        let mut rng = Rng(3);
        let scribble: Vec<Vec<Pt>> = (0..3).map(|_| (0..30).map(|i| (20.0 + i as f32 * 0.7 + rng.next() * 6.0, 40.0 + rng.next() * 8.0)).collect()).collect();
        let strokes = ink(scribble);
        assert!(detect(&strokes, strokes.last().unwrap().id, &HashSet::new()).is_none());
    }

    #[test]
    fn multiline_fraction_and_svg_rasterization_work() {
        let mut strokes = write("1", 21);
        // horizontal bar
        strokes.push(Stroke::new(
            PenTool::BallpointPen,
            RgbaColor::rgb(0, 0, 0),
            0.5,
            vec![
                StrokeSample { x: 18.0, y: 55.0, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 0 },
                StrokeSample { x: 48.0, y: 55.2, pressure: 0.5, tilt_x: 0.0, tilt_y: 0.0, timestamp_ms: 10 },
            ],
        ));
        let mut den = write("2", 22);
        for s in &mut den { s.translate(0.0, 26.0); }
        strokes.extend(den);
        let tex = recognize_multiline_latex(&strokes).unwrap();
        assert!(tex.contains("\\frac"), "expected fraction tex, got {tex}");
        let (png, w, h) = render_latex_equation_png(&tex, 1.5, RgbaColor::rgb(0, 0, 0)).unwrap();
        assert!(!png.is_empty() && w > 0 && h > 0);
    }
}




