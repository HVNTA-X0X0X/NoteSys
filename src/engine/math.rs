//! Math engine: recursive-descent AST parser & evaluator with LaTeX/Unicode
//! preprocessing, scientific notation, grouping brackets, `|expr|` abs, `%` modulo/percent,
//! implicit multiplication, continued-fraction approximation, and AST-based LaTeX / MathML.
//!
//! Ported from the nebo-rs project (MIT licence) and adapted to NoteSys.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MathAngleUnit {
    #[default]
    Radians,
    Degrees,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MathApproximation {
    #[default]
    Decimal,
    Truncated,
    Fraction,
}

static DEGREES: AtomicBool = AtomicBool::new(false);
static APPROX: AtomicU8 = AtomicU8::new(0);

pub fn set_angle_unit(u: MathAngleUnit) {
    DEGREES.store(u == MathAngleUnit::Degrees, Ordering::Relaxed);
}
pub fn angle_unit() -> MathAngleUnit {
    if DEGREES.load(Ordering::Relaxed) { MathAngleUnit::Degrees } else { MathAngleUnit::Radians }
}
pub fn set_approximation(a: MathApproximation) {
    APPROX.store(a as u8, Ordering::Relaxed);
}
pub fn approximation() -> MathApproximation {
    match APPROX.load(Ordering::Relaxed) {
        1 => MathApproximation::Truncated,
        2 => MathApproximation::Fraction,
        _ => MathApproximation::Decimal,
    }
}

/// Format a number using the global approximation setting (4 decimals).
pub fn format_value(v: f64) -> String {
    format_number(v, approximation(), 4)
}

/// Evaluate with the global angle unit.
pub fn eval_global(expr: &str, x: f64) -> Result<f64, String> {
    evaluate_with_x(expr, x, angle_unit())
}

pub fn format_number(v: f64, approximation: MathApproximation, decimal_places: usize) -> String {
    if !v.is_finite() {
        return if v.is_nan() { "NaN".into() } else if v.is_sign_negative() { "-Infinity".into() } else { "Infinity".into() };
    }
    if (v - v.round()).abs() < 1e-10 && v.abs() < 1e14 {
        let rounded = v.round();
        let int_v = if rounded == 0.0 { 0 } else { rounded as i64 };
        return format!("{int_v}");
    }
    match approximation {
        MathApproximation::Fraction => {
            if let Some((num, den)) = approximate_fraction(v, 10_000) {
                return format!("{num}/{den}");
            }
            trim_decimal(v, decimal_places)
        }
        MathApproximation::Truncated => {
            let factor = 10f64.powi(decimal_places as i32);
            let truncated = (v * factor).trunc() / factor;
            trim_decimal(truncated, decimal_places)
        }
        MathApproximation::Decimal => trim_decimal(v, decimal_places),
    }
}

fn trim_decimal(v: f64, places: usize) -> String {
    let s = format!("{v:.places$}");
    if s.contains('.') {
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed == "-0" { "0".to_string() } else { trimmed.to_string() }
    } else if s == "-0" {
        "0".to_string()
    } else {
        s
    }
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.max(1)
}

/// Rational approximation via continued-fraction convergents, reduced by GCD.
fn approximate_fraction(v: f64, max_den: i64) -> Option<(i64, i64)> {
    if !v.is_finite() || v.abs() > 1e12 || max_den < 2 {
        return None;
    }
    let sign = if v < 0.0 { -1 } else { 1 };
    let target = v.abs();
    let mut r = target;
    let (mut p_prev, mut p_cur) = (0i64, 1i64);
    let (mut q_prev, mut q_cur) = (1i64, 0i64);
    let mut best: Option<(i64, i64, f64)> = None;

    for _ in 0..48 {
        let a = r.floor();
        if !a.is_finite() || a > max_den as f64 * 16.0 {
            break;
        }
        let ai = a as i64;
        let Some(next_p) = ai.checked_mul(p_cur).and_then(|m| m.checked_add(p_prev)) else { break };
        let Some(next_q) = ai.checked_mul(q_cur).and_then(|m| m.checked_add(q_prev)) else { break };
        if next_q > max_den {
            // Try best semiconvergent within max_den
            if q_cur > 0 {
                let k = (max_den - q_prev) / q_cur;
                if k > 0
                    && let (Some(sp), Some(sq)) = (
                        k.checked_mul(p_cur).and_then(|m| m.checked_add(p_prev)),
                        k.checked_mul(q_cur).and_then(|m| m.checked_add(q_prev)),
                    )
                    && sq >= 2
                {
                    let err = (target - sp as f64 / sq as f64).abs();
                    if err < 1e-8 && best.is_none_or(|b| err < b.2) {
                        best = Some((sp, sq, err));
                    }
                }
            }
            break;
        }
        p_prev = p_cur;
        p_cur = next_p;
        q_prev = q_cur;
        q_cur = next_q;
        if q_cur >= 2 {
            let err = (target - p_cur as f64 / q_cur as f64).abs();
            if err < 1e-8 && best.is_none_or(|b| err < b.2) {
                best = Some((p_cur, q_cur, err));
            }
        }
        let frac = r - a;
        if frac.abs() < 1e-12 {
            break;
        }
        r = 1.0 / frac;
    }

    best.map(|(p, q, _)| {
        let g = gcd_i64(p, q);
        (sign * (p / g), q / g)
    })
}

fn extract_balanced_group(chars: &[char], start: usize, open: char, close: char) -> Option<(String, usize)> {
    if chars.get(start) != Some(&open) {
        return None;
    }
    let mut depth = 0usize;
    let mut buf = String::new();
    let mut i = start;
    while i < chars.len() {
        let c = chars[i];
        if c == open {
            if depth > 0 {
                buf.push(c);
            }
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some((buf, i + 1));
            }
            buf.push(c);
        } else {
            buf.push(c);
        }
        i += 1;
    }
    None
}

fn extract_latex_arg(chars: &[char], mut idx: usize) -> Option<(String, usize)> {
    while idx < chars.len() && chars[idx].is_whitespace() {
        idx += 1;
    }
    if chars.get(idx) == Some(&'{') {
        extract_balanced_group(chars, idx, '{', '}')
    } else if idx < chars.len() {
        Some((chars[idx].to_string(), idx + 1))
    } else {
        None
    }
}

fn unicode_super_digit(c: char) -> Option<char> {
    match c {
        '⁰' => Some('0'),
        '¹' => Some('1'),
        '²' => Some('2'),
        '³' => Some('3'),
        '⁴' => Some('4'),
        '⁵' => Some('5'),
        '⁶' => Some('6'),
        '⁷' => Some('7'),
        '⁸' => Some('8'),
        '⁹' => Some('9'),
        '⁻' => Some('-'),
        _ => None,
    }
}

fn unicode_vulgar_fraction(c: char) -> Option<(i32, i32)> {
    Some(match c {
        '½' => (1, 2),
        '⅓' => (1, 3),
        '⅔' => (2, 3),
        '¼' => (1, 4),
        '¾' => (3, 4),
        '⅕' => (1, 5),
        '⅖' => (2, 5),
        '⅗' => (3, 5),
        '⅘' => (4, 5),
        '⅙' => (1, 6),
        '⅚' => (5, 6),
        '⅛' => (1, 8),
        '⅜' => (3, 8),
        '⅝' => (5, 8),
        '⅞' => (7, 8),
        _ => return None,
    })
}

fn preprocess_pass(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 16);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            if let Some(&next_ch) = chars.get(i + 1)
                && matches!(next_ch, '{' | '}' | '|' | ',' | ' ')
            {
                match next_ch {
                    '{' => out.push('{'),
                    '}' => out.push('}'),
                    '|' => out.push('|'),
                    _ => out.push(' '),
                }
                i += 2;
                continue;
            }
            let mut j = i + 1;
            while j < chars.len() && chars[j].is_ascii_alphabetic() {
                j += 1;
            }
            let cmd: String = chars[i + 1..j].iter().collect();
            match cmd.as_str() {
                "left" | "right" => {
                    i = j;
                    continue;
                }
                "cdot" | "times" => {
                    out.push('*');
                    i = j;
                    continue;
                }
                "div" => {
                    out.push('/');
                    i = j;
                    continue;
                }
                "pi" | "tau" | "phi" => {
                    out.push_str(&cmd);
                    if chars.get(j).is_some_and(|ch| ch.is_ascii_alphanumeric()) {
                        out.push(' ');
                    }
                    i = j;
                    continue;
                }
                "frac" => {
                    if let Some((num, after_num)) = extract_latex_arg(&chars, j)
                        && let Some((den, after_den)) = extract_latex_arg(&chars, after_num)
                    {
                        out.push_str(&format!("(({num})/({den}))"));
                        i = after_den;
                        continue;
                    }
                }
                "sqrt" => {
                    let mut idx = j;
                    while idx < chars.len() && chars[idx].is_whitespace() {
                        idx += 1;
                    }
                    if chars.get(idx) == Some(&'[')
                        && let Some((deg, after_deg)) = extract_balanced_group(&chars, idx, '[', ']')
                        && let Some((rad, after_rad)) = extract_latex_arg(&chars, after_deg)
                    {
                        out.push_str(&format!("root(({rad}),({deg}))"));
                        i = after_rad;
                        continue;
                    }
                    if let Some((rad, after_rad)) = extract_latex_arg(&chars, j) {
                        out.push_str(&format!("sqrt({rad})"));
                        i = after_rad;
                        continue;
                    }
                }
                _ if !cmd.is_empty() => {
                    out.push_str(&cmd);
                    i = j;
                    continue;
                }
                _ => {}
            }
        }
        if let Some((n, d)) = unicode_vulgar_fraction(c) {
            let needs_mul = out
                .chars()
                .last()
                .is_some_and(|p| p.is_alphanumeric() || matches!(p, ')' | ']' | '}' | '!' | '%'));
            if needs_mul {
                out.push('*');
            }
            out.push_str(&format!("({n}/{d})"));
            i += 1;
            continue;
        }
        if unicode_super_digit(c).is_some() {
            let mut j = i;
            let mut sup = String::new();
            let mut has_digit = false;
            while j < chars.len() {
                if let Some(d) = unicode_super_digit(chars[j]) {
                    if d.is_ascii_digit() {
                        has_digit = true;
                    }
                    sup.push(d);
                    j += 1;
                } else {
                    break;
                }
            }
            if has_digit {
                out.push_str(&format!("^({sup})"));
                i = j;
                continue;
            }
        }
        match c {
            '−' => out.push('-'),
            '×' | '·' => out.push('*'),
            '÷' => out.push('/'),
            'τ' => out.push_str(" tau "),
            'φ' => out.push_str(" phi "),
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

fn preprocess_input(input: &str) -> String {
    let mut cur = input.to_string();
    for _ in 0..4 {
        let next = preprocess_pass(&cur);
        if next == cur {
            break;
        }
        cur = next;
    }
    cur
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Mod,
    PostfixPercent,
    Caret,
    Bang,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LPipe,
    RPipe,
    Comma,
}

fn is_constant_ident(name: &str) -> bool {
    matches!(name, "pi" | "e" | "tau" | "phi" | "x" | "y")
}

fn tokenize(s: &str) -> Result<Vec<Token>, String> {
    let pre = preprocess_input(s);
    let mut raw = Vec::new();
    let chars: Vec<char> = pre.chars().collect();
    let mut i = 0;
    let mut pipe_depth = 0usize;
    let mut expect_operand = true;

    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || c == '.' {
            let start = i;
            let mut saw_digit = false;
            let mut saw_dot = false;
            while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == '.' && !saw_dot)) {
                if chars[i] == '.' {
                    saw_dot = true;
                } else {
                    saw_digit = true;
                }
                i += 1;
            }
            if !saw_digit {
                return Err("Unexpected '.'".to_string());
            }
            if matches!(chars.get(i), Some('e' | 'E')) {
                let exp_sign_digit = matches!(chars.get(i + 1), Some(d) if d.is_ascii_digit())
                    || (matches!(chars.get(i + 1), Some('+' | '-'))
                        && matches!(chars.get(i + 2), Some(d) if d.is_ascii_digit()));
                if exp_sign_digit {
                    i += 1;
                    if matches!(chars.get(i), Some('+' | '-')) {
                        i += 1;
                    }
                    while i < chars.len() && chars[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let slice: String = chars[start..i].iter().collect();
            let num: f64 = slice.parse().map_err(|_| format!("Invalid number '{slice}'"))?;
            raw.push(Token::Num(num));
            expect_operand = false;
            continue;
        }
        if c.is_alphabetic() || c == 'π' || c == '√' {
            if c == 'π' {
                raw.push(Token::Ident("pi".to_string()));
                expect_operand = false;
                i += 1;
                continue;
            }
            if c == '√' {
                raw.push(Token::Ident("sqrt".to_string()));
                expect_operand = true;
                i += 1;
                continue;
            }
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let ident = chars[start..i].iter().collect::<String>().to_lowercase();
            let is_call = chars.get(i).is_some_and(|ch| *ch == '(');
            expect_operand = !is_constant_ident(&ident) && is_call;
            raw.push(Token::Ident(ident));
            continue;
        }
        match c {
            '+' => {
                raw.push(Token::Plus);
                expect_operand = true;
            }
            '-' | '−' => {
                raw.push(Token::Minus);
                expect_operand = true;
            }
            '*' | '×' | '·' => {
                raw.push(Token::Star);
                expect_operand = true;
            }
            '/' | '÷' => {
                raw.push(Token::Slash);
                expect_operand = true;
            }
            '^' => {
                raw.push(Token::Caret);
                expect_operand = true;
            }
            '!' => {
                raw.push(Token::Bang);
                expect_operand = false;
            }
            '%' => {
                raw.push(Token::Mod); // resolved below based on next token
                expect_operand = false;
            }
            '(' => {
                raw.push(Token::LParen);
                expect_operand = true;
            }
            ')' => {
                raw.push(Token::RParen);
                expect_operand = false;
            }
            '[' => {
                raw.push(Token::LBracket);
                expect_operand = true;
            }
            ']' => {
                raw.push(Token::RBracket);
                expect_operand = false;
            }
            '{' => {
                raw.push(Token::LBrace);
                expect_operand = true;
            }
            '}' => {
                raw.push(Token::RBrace);
                expect_operand = false;
            }
            '|' => {
                if pipe_depth > 0 && !expect_operand {
                    raw.push(Token::RPipe);
                    pipe_depth -= 1;
                    expect_operand = false;
                } else {
                    raw.push(Token::LPipe);
                    pipe_depth += 1;
                    expect_operand = true;
                }
            }
            ',' => {
                raw.push(Token::Comma);
                expect_operand = true;
            }
            _ => return Err(format!("Unexpected character '{c}'")),
        }
        i += 1;
    }

    // Disambiguate '%' -> binary Mod when followed by a primary expression, else PostfixPercent.
    for idx in 0..raw.len() {
        if raw[idx] == Token::Mod {
            let starts_rhs = matches!(
                raw.get(idx + 1),
                Some(
                    Token::Num(_)
                        | Token::Ident(_)
                        | Token::LParen
                        | Token::LBracket
                        | Token::LBrace
                        | Token::LPipe
                )
            );
            if !starts_rhs {
                raw[idx] = Token::PostfixPercent;
            }
        }
    }

    // Insert implicit multiplication tokens (e.g., "2x", "3(4+1)", "2pi", "2|-3|").
    let mut expanded = Vec::with_capacity(raw.len());
    for tok in raw {
        if let Some(prev) = expanded.last() {
            let prev_ends_val = matches!(
                prev,
                Token::Num(_)
                    | Token::RParen
                    | Token::RBracket
                    | Token::RBrace
                    | Token::RPipe
                    | Token::Bang
                    | Token::PostfixPercent
            );
            let prev_const = matches!(prev, Token::Ident(name) if is_constant_ident(name));
            let next_starts_val = matches!(
                &tok,
                Token::Ident(_) | Token::LParen | Token::LBracket | Token::LBrace | Token::LPipe
            );
            let closing_then_num = matches!(
                (prev, &tok),
                (
                    Token::RParen
                        | Token::RBracket
                        | Token::RBrace
                        | Token::RPipe
                        | Token::Bang
                        | Token::PostfixPercent,
                    Token::Num(_)
                )
            );
            if (prev_ends_val && next_starts_val) || closing_then_num || (prev_const && matches!(&tok, Token::LParen | Token::LBracket | Token::LBrace | Token::LPipe | Token::Num(_))) {
                expanded.push(Token::Star);
            }
        }
        expanded.push(tok);
    }
    Ok(expanded)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupKind {
    Paren,
    Bracket,
    Brace,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Expr {
    Num(f64),
    Var(String),
    UnaryPos(Box<Expr>),
    UnaryNeg(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Factorial(Box<Expr>),
    Percent(Box<Expr>),
    Abs(Box<Expr>),
    Group(GroupKind, Box<Expr>),
    Call(String, Vec<Expr>),
}

const MAX_MATH_DEPTH: usize = 64;

struct AstParser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl AstParser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        if self.pos < self.tokens.len() {
            let t = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn enter_depth(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_MATH_DEPTH {
            return Err("Expression is nested too deeply".to_string());
        }
        Ok(())
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        self.enter_depth()?;
        let res = (|| {
        let mut left = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Plus => {
                    self.next();
                    left = Expr::Binary(BinOp::Add, Box::new(left), Box::new(self.parse_term()?));
                }
                Token::Minus => {
                    self.next();
                    left = Expr::Binary(BinOp::Sub, Box::new(left), Box::new(self.parse_term()?));
                }
                _ => break,
            }
        }
        Ok(left)
        })();
        self.depth = self.depth.saturating_sub(1);
        res
    }

    fn parse_term(&mut self) -> Result<Expr, String> {
        let mut left = self.parse_power()?;
        while let Some(tok) = self.peek() {
            match tok {
                Token::Star => {
                    self.next();
                    left = Expr::Binary(BinOp::Mul, Box::new(left), Box::new(self.parse_power()?));
                }
                Token::Slash => {
                    self.next();
                    left = Expr::Binary(BinOp::Div, Box::new(left), Box::new(self.parse_power()?));
                }
                Token::Mod => {
                    self.next();
                    left = Expr::Binary(BinOp::Mod, Box::new(left), Box::new(self.parse_power()?));
                }
                _ => break,
            }
        }
        Ok(left)
    }

    fn parse_power(&mut self) -> Result<Expr, String> {
        self.enter_depth()?;
        let res = (|| {
            let base = self.parse_unary()?;
            if matches!(self.peek(), Some(Token::Caret)) {
                self.next();
                let exp = self.parse_power()?;
                Ok(Expr::Binary(BinOp::Pow, Box::new(base), Box::new(exp)))
            } else {
                Ok(base)
            }
        })();
        self.depth = self.depth.saturating_sub(1);
        res
    }

    fn parse_unary(&mut self) -> Result<Expr, String> {
        self.enter_depth()?;
        let res = match self.peek() {
            Some(Token::Plus) => {
                self.next();
                Ok(Expr::UnaryPos(Box::new(self.parse_unary()?)))
            }
            Some(Token::Minus) => {
                self.next();
                Ok(Expr::UnaryNeg(Box::new(self.parse_unary()?)))
            }
            _ => self.parse_postfix(),
        };
        self.depth = self.depth.saturating_sub(1);
        res
    }

    fn parse_postfix(&mut self) -> Result<Expr, String> {
        let mut node = self.parse_primary()?;
        loop {
            match self.peek() {
                Some(Token::Bang) => {
                    self.next();
                    node = Expr::Factorial(Box::new(node));
                }
                Some(Token::PostfixPercent) => {
                    self.next();
                    node = Expr::Percent(Box::new(node));
                }
                _ => break,
            }
        }
        Ok(node)
    }

    fn parse_primary(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Token::Num(n)) => Ok(Expr::Num(n)),
            Some(Token::LParen) => {
                let v = self.parse_expr()?;
                if !matches!(self.next(), Some(Token::RParen)) {
                    return Err("Missing closing ')'".to_string());
                }
                Ok(Expr::Group(GroupKind::Paren, Box::new(v)))
            }
            Some(Token::LBracket) => {
                let v = self.parse_expr()?;
                if !matches!(self.next(), Some(Token::RBracket)) {
                    return Err("Missing closing ']'".to_string());
                }
                Ok(Expr::Group(GroupKind::Bracket, Box::new(v)))
            }
            Some(Token::LBrace) => {
                let v = self.parse_expr()?;
                if !matches!(self.next(), Some(Token::RBrace)) {
                    return Err("Missing closing '}'".to_string());
                }
                Ok(Expr::Group(GroupKind::Brace, Box::new(v)))
            }
            Some(Token::LPipe) => {
                let v = self.parse_expr()?;
                if !matches!(self.next(), Some(Token::RPipe)) {
                    return Err("Missing closing '|'".to_string());
                }
                Ok(Expr::Abs(Box::new(v)))
            }
            Some(Token::Ident(name)) => {
                if matches!(self.peek(), Some(Token::LParen)) {
                    self.next();
                    let mut args = Vec::new();
                    if !matches!(self.peek(), Some(Token::RParen)) {
                        args.push(self.parse_expr()?);
                        while matches!(self.peek(), Some(Token::Comma)) {
                            self.next();
                            args.push(self.parse_expr()?);
                        }
                    }
                    if !matches!(self.next(), Some(Token::RParen)) {
                        return Err(format!("Missing ')' after function '{name}'"));
                    }
                    Ok(Expr::Call(name, args))
                } else {
                    Ok(Expr::Var(name))
                }
            }
            other => Err(format!("Unexpected token: {other:?}")),
        }
    }
}

pub(crate) fn parse_ast(expr: &str) -> Result<Expr, String> {
    let tokens = tokenize(expr)?;
    if tokens.is_empty() {
        return Err("Empty expression".to_string());
    }
    let mut parser = AstParser { tokens, pos: 0, depth: 0 };
    let ast = parser.parse_expr()?;
    if parser.pos < parser.tokens.len() {
        return Err("Unexpected trailing tokens".to_string());
    }
    Ok(ast)
}

fn ensure_finite(v: f64, ctx: &str) -> Result<f64, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("Non-finite result in {ctx}"))
    }
}

fn factorial_checked(v: f64) -> Result<f64, String> {
    if !v.is_finite() || v < 0.0 || (v - v.round()).abs() > 1e-9 || v > 170.0 {
        return Err("Factorial requires integer in 0..=170".to_string());
    }
    let n = v.round() as u64;
    let mut acc = 1.0f64;
    for k in 2..=n {
        acc *= k as f64;
    }
    ensure_finite(acc, "factorial")
}

fn npr_val(n: f64, r: f64) -> Result<f64, String> {
    if !n.is_finite() || !r.is_finite() || n < 0.0 || r < 0.0 || (n - n.round()).abs() > 1e-9 || (r - r.round()).abs() > 1e-9 {
        return Err("nPr requires non-negative integers".to_string());
    }
    let (ni, ri) = (n.round() as u64, r.round() as u64);
    if ri > ni {
        return Err("r cannot exceed n in nPr".to_string());
    }
    let mut acc = 1.0f64;
    for k in (ni - ri + 1)..=ni {
        acc *= k as f64;
        if !acc.is_finite() {
            return Err("nPr overflow".to_string());
        }
    }
    Ok(acc)
}

fn ncr_val(n: f64, r: f64) -> Result<f64, String> {
    if !n.is_finite() || !r.is_finite() || n < 0.0 || r < 0.0 || (n - n.round()).abs() > 1e-9 || (r - r.round()).abs() > 1e-9 {
        return Err("nCr requires non-negative integers".to_string());
    }
    let (ni, ri) = (n.round() as u64, r.round() as u64);
    if ri > ni {
        return Err("r cannot exceed n in nCr".to_string());
    }
    let k = ri.min(ni - ri);
    let mut acc = 1.0f64;
    for i in 1..=k {
        acc = acc * (ni - k + i) as f64 / i as f64;
        if !acc.is_finite() {
            return Err("nCr overflow".to_string());
        }
    }
    Ok(acc.round())
}

fn eval_func(name: &str, args: &[f64], angle_unit: MathAngleUnit) -> Result<f64, String> {
    let to_rad = |a: f64| match angle_unit {
        MathAngleUnit::Radians => a,
        MathAngleUnit::Degrees => a.to_radians(),
    };
    let from_rad = |r: f64| match angle_unit {
        MathAngleUnit::Radians => r,
        MathAngleUnit::Degrees => r.to_degrees(),
    };
    let val = match (name, args) {
        ("sin", [a]) => Ok(to_rad(*a).sin()),
        ("cos", [a]) => Ok(to_rad(*a).cos()),
        ("tan", [a]) => {
            let r = to_rad(*a);
            if r.cos().abs() < 1e-12 {
                return Err("tan undefined at odd multiples of 90° / π/2".into());
            }
            Ok(r.tan())
        }
        ("sec", [a]) => {
            let c = to_rad(*a).cos();
            if c.abs() < 1e-12 {
                return Err("sec undefined where cos(θ) = 0".into());
            }
            Ok(1.0 / c)
        }
        ("csc", [a]) => {
            let s = to_rad(*a).sin();
            if s.abs() < 1e-12 {
                return Err("csc undefined where sin(θ) = 0".into());
            }
            Ok(1.0 / s)
        }
        ("cot", [a]) => {
            let r = to_rad(*a);
            if r.sin().abs() < 1e-12 {
                return Err("cot undefined where sin(θ) = 0".into());
            }
            Ok(r.cos() / r.sin())
        }
        ("asin", [a]) => {
            if a.abs() > 1.0 + 1e-12 {
                return Err("asin input must be in [-1, 1]".into());
            }
            Ok(from_rad(a.clamp(-1.0, 1.0).asin()))
        }
        ("acos", [a]) => {
            if a.abs() > 1.0 + 1e-12 {
                return Err("acos input must be in [-1, 1]".into());
            }
            Ok(from_rad(a.clamp(-1.0, 1.0).acos()))
        }
        ("atan", [a]) => Ok(from_rad(a.atan())),
        ("atan2", [y, x]) => Ok(from_rad(y.atan2(*x))),
        ("sinh", [a]) => Ok(a.sinh()),
        ("cosh", [a]) => Ok(a.cosh()),
        ("tanh", [a]) => Ok(a.tanh()),
        ("asinh", [a]) => Ok(a.asinh()),
        ("acosh", [a]) => {
            if *a < 1.0 {
                return Err("acosh input must be >= 1".into());
            }
            Ok(a.acosh())
        }
        ("atanh", [a]) => {
            if a.abs() >= 1.0 {
                return Err("atanh input must satisfy |x| < 1".into());
            }
            Ok(a.atanh())
        }
        ("sqrt", [a]) => {
            if *a < 0.0 {
                return Err("sqrt requires non-negative input".into());
            }
            Ok(a.sqrt())
        }
        ("cbrt", [a]) => Ok(a.cbrt()),
        ("root", [x, n]) => {
            if n.abs() < 1e-12 {
                return Err("root degree cannot be zero".into());
            }
            let r = *n;
            if *x < 0.0 {
                if (r - r.round()).abs() < 1e-9 && (r.round() as i64).abs() % 2 == 1 {
                    Ok(-(-*x).powf(1.0 / r))
                } else {
                    Err("Even or fractional root of negative number is not real".into())
                }
            } else {
                Ok(x.powf(1.0 / r))
            }
        }
        ("pow", [a, b]) => Ok(a.powf(*b)),
        ("hypot", [a, b]) => Ok(a.hypot(*b)),
        ("mod", [a, b]) => {
            if b.abs() < 1e-15 {
                return Err("Modulo by zero".into());
            }
            Ok(a % b)
        }
        ("gcd", [a, b]) => {
            if (a - a.round()).abs() > 1e-9 || (b - b.round()).abs() > 1e-9 || a.abs() > 1e15 || b.abs() > 1e15 {
                return Err("gcd requires integers within 64-bit range".into());
            }
            Ok(gcd_i64(a.round() as i64, b.round() as i64) as f64)
        }
        ("lcm", [a, b]) => {
            if (a - a.round()).abs() > 1e-9 || (b - b.round()).abs() > 1e-9 || a.abs() > 1e9 || b.abs() > 1e9 {
                return Err("lcm requires integers".into());
            }
            let (ai, bi) = ((a.round() as i64).abs(), (b.round() as i64).abs());
            if ai == 0 || bi == 0 {
                Ok(0.0)
            } else {
                let g = gcd_i64(ai, bi);
                ai.checked_div(g)
                    .and_then(|q| q.checked_mul(bi))
                    .map(|v| v as f64)
                    .ok_or_else(|| "lcm overflow".to_string())
            }
        }
        ("ncr" | "choose", [n, r]) => ncr_val(*n, *r),
        ("npr", [n, r]) => npr_val(*n, *r),
        ("abs", [a]) => Ok(a.abs()),
        ("sign" | "sgn", [a]) => Ok(if *a > 0.0 { 1.0 } else if *a < 0.0 { -1.0 } else { 0.0 }),
        ("clamp", [x, lo, hi]) => {
            if !lo.is_finite() || !hi.is_finite() || lo > hi {
                return Err("clamp bounds must be finite with lower <= upper".into());
            }
            Ok(x.clamp(*lo, *hi))
        }
        ("deg", [r]) => Ok(r.to_degrees()),
        ("rad", [d]) => Ok(d.to_radians()),
        ("ln", [a]) => {
            if *a <= 0.0 {
                return Err("ln requires positive input".into());
            }
            Ok(a.ln())
        }
        ("log" | "log10", [a]) => {
            if *a <= 0.0 {
                return Err("log requires positive input".into());
            }
            Ok(a.log10())
        }
        ("log2", [a]) => {
            if *a <= 0.0 {
                return Err("log2 requires positive input".into());
            }
            Ok(a.log2())
        }
        ("exp", [a]) => Ok(a.exp()),
        ("floor", [a]) => Ok(a.floor()),
        ("ceil", [a]) => Ok(a.ceil()),
        ("round", [a]) => Ok(a.round()),
        ("min", slice) if !slice.is_empty() => Ok(slice.iter().copied().fold(f64::INFINITY, f64::min)),
        ("max", slice) if !slice.is_empty() => Ok(slice.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
        ("sum", slice) if !slice.is_empty() => Ok(slice.iter().sum()),
        ("avg" | "mean", slice) if !slice.is_empty() => Ok(slice.iter().sum::<f64>() / slice.len() as f64),
        ("median", slice) if !slice.is_empty() => {
            let mut v = slice.to_vec();
            v.sort_unstable_by(f64::total_cmp);
            let mid = v.len() / 2;
            Ok(if v.len() % 2 == 1 { v[mid] } else { (v[mid - 1] + v[mid]) * 0.5 })
        }
        _ => Err(format!("Unsupported function '{name}' with {} argument(s)", args.len())),
    }?;
    ensure_finite(val, name)
}

fn eval_ast_vars(expr: &Expr, vars: &[(&str, f64)], angle_unit: MathAngleUnit) -> Result<f64, String> {
    let val = match expr {
        Expr::Num(n) => *n,
        Expr::UnaryPos(inner) => eval_ast_vars(inner, vars, angle_unit)?,
        Expr::UnaryNeg(inner) => -eval_ast_vars(inner, vars, angle_unit)?,
        Expr::Abs(inner) => eval_ast_vars(inner, vars, angle_unit)?.abs(),
        Expr::Group(_, inner) => eval_ast_vars(inner, vars, angle_unit)?,
        Expr::Factorial(inner) => factorial_checked(eval_ast_vars(inner, vars, angle_unit)?)?,
        Expr::Percent(inner) => eval_ast_vars(inner, vars, angle_unit)? * 0.01,
        Expr::Var(name) => {
            if let Some((_, v)) = vars.iter().find(|(k, _)| *k == name.as_str()) {
                *v
            } else {
                match name.as_str() {
                    "pi" => std::f64::consts::PI,
                    "e" => std::f64::consts::E,
                    "tau" => std::f64::consts::TAU,
                    "phi" => (1.0 + 5.0_f64.sqrt()) * 0.5,
                    _ => return Err(format!("Unknown identifier '{name}'")),
                }
            }
        }
        Expr::Call(name, arg_exprs) => {
            let mut vals = Vec::with_capacity(arg_exprs.len());
            for a in arg_exprs {
                vals.push(eval_ast_vars(a, vars, angle_unit)?);
            }
            eval_func(name, &vals, angle_unit)?
        }
        Expr::Binary(op, l, r) => {
            let lv = eval_ast_vars(l, vars, angle_unit)?;
            let rv = eval_ast_vars(r, vars, angle_unit)?;
            match op {
                BinOp::Add => lv + rv,
                BinOp::Sub => lv - rv,
                BinOp::Mul => lv * rv,
                BinOp::Div => {
                    if rv.abs() < 1e-15 {
                        return Err("Division by zero".to_string());
                    }
                    lv / rv
                }
                BinOp::Mod => {
                    if rv.abs() < 1e-15 {
                        return Err("Modulo by zero".to_string());
                    }
                    lv % rv
                }
                BinOp::Pow => lv.powf(rv),
            }
        }
    };
    ensure_finite(val, "evaluation")
}

pub fn evaluate_with_x(expr: &str, x_val: f64, angle_unit: MathAngleUnit) -> Result<f64, String> {
    let ast = parse_ast(expr)?;
    eval_ast_vars(&ast, &[("x", x_val)], angle_unit)
}

pub(crate) fn evaluate_with_vars(expr: &str, vars: &[(&str, f64)], angle_unit: MathAngleUnit) -> Result<f64, String> {
    let ast = parse_ast(expr)?;
    eval_ast_vars(&ast, vars, angle_unit)
}

fn unwrap_group(mut e: &Expr) -> &Expr {
    while let Expr::Group(_, inner) = e {
        e = inner;
    }
    e
}

fn prec_of(e: &Expr) -> u8 {
    match e {
        Expr::Binary(BinOp::Add | BinOp::Sub, _, _) => 1,
        Expr::Binary(BinOp::Mul | BinOp::Div | BinOp::Mod, _, _) => 2,
        Expr::UnaryPos(_) | Expr::UnaryNeg(_) => 3,
        Expr::Binary(BinOp::Pow, _, _) => 4,
        _ => 5,
    }
}

fn ast_to_latex(e: &Expr) -> String {
    match e {
        Expr::Num(n) => format_number(*n, MathApproximation::Decimal, 6),
        Expr::Var(s) => match s.as_str() {
            "pi" => "\\pi".to_string(),
            "tau" => "\\tau".to_string(),
            "phi" => "\\phi".to_string(),
            other => other.to_string(),
        },
        Expr::UnaryPos(a) => format!("+{}", ast_to_latex(a)),
        Expr::UnaryNeg(a) => {
            let s = ast_to_latex(a);
            if prec_of(a) < 3 { format!("-({s})") } else { format!("-{s}") }
        }
        Expr::Factorial(a) => {
            let s = ast_to_latex(a);
            if prec_of(a) < 4 { format!("({s})!") } else { format!("{s}!") }
        }
        Expr::Percent(a) => format!("{}\\%", ast_to_latex(a)),
        Expr::Abs(a) => format!("\\left|{}\\right|", ast_to_latex(unwrap_group(a))),
        Expr::Group(GroupKind::Paren, a) => format!("({})", ast_to_latex(a)),
        Expr::Group(GroupKind::Bracket, a) => format!("[{}]", ast_to_latex(a)),
        Expr::Group(GroupKind::Brace, a) => format!("\\{{{}\\}}", ast_to_latex(a)),
        Expr::Call(name, args) => match (name.as_str(), args.as_slice()) {
            ("sqrt", [a]) => format!("\\sqrt{{{}}}", ast_to_latex(unwrap_group(a))),
            ("cbrt", [a]) => format!("\\sqrt[3]{{{}}}", ast_to_latex(unwrap_group(a))),
            ("root", [x, n]) => format!("\\sqrt[{}]{{{}}}", ast_to_latex(unwrap_group(n)), ast_to_latex(unwrap_group(x))),
            ("abs", [a]) => format!("\\left|{}\\right|", ast_to_latex(unwrap_group(a))),
            (f @ ("sin" | "cos" | "tan" | "sec" | "csc" | "cot" | "sinh" | "cosh" | "tanh" | "ln" | "log"), [a]) => {
                format!("\\{f}\\left({}\\right)", ast_to_latex(unwrap_group(a)))
            }
            _ => {
                let joined = args.iter().map(ast_to_latex).collect::<Vec<_>>().join(", ");
                format!("\\mathrm{{{name}}}({joined})")
            }
        },
        Expr::Binary(op, l, r) => match op {
            BinOp::Div => format!("\\frac{{{}}}{{{}}}", ast_to_latex(unwrap_group(l)), ast_to_latex(unwrap_group(r))),
            BinOp::Pow => {
                let ls = ast_to_latex(l);
                let lb = if prec_of(l) < 4 && !matches!(l.as_ref(), Expr::Group(..)) {
                    format!("({ls})")
                } else {
                    ls
                };
                format!("{lb}^{{{}}}", ast_to_latex(unwrap_group(r)))
            }
            BinOp::Add => format!("{} + {}", ast_to_latex(l), ast_to_latex(r)),
            BinOp::Sub => format!("{} - {}", ast_to_latex(l), ast_to_latex(r)),
            BinOp::Mul => {
                let ls = if prec_of(l) == 1 { format!("({})", ast_to_latex(l)) } else { ast_to_latex(l) };
                let rs = if prec_of(r) == 1 { format!("({})", ast_to_latex(r)) } else { ast_to_latex(r) };
                format!("{ls} \\cdot {rs}")
            }
            BinOp::Mod => format!("{} \\bmod {}", ast_to_latex(l), ast_to_latex(r)),
        },
    }
}

/// Formats an expression string into clean LaTeX.
pub fn to_latex(expr: &str) -> String {
    if let Ok(ast) = parse_ast(expr) {
        return ast_to_latex(&ast);
    }
    let mut out = preprocess_input(expr).trim().to_string();
    out = out.replace('*', " \\cdot ");
    out = out.replace("pi", "\\pi ");
    out = out.replace("sqrt(", "\\sqrt{");
    if out.contains("\\sqrt{") {
        let mut res = String::with_capacity(out.len());
        let mut depth = 0usize;
        let chars: Vec<char> = out.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if out[i..].starts_with("\\sqrt{") {
                res.push_str("\\sqrt{");
                depth += 1;
                i += 6;
                continue;
            }
            let c = chars[i];
            if c == ')' && depth > 0 {
                res.push('}');
                depth -= 1;
            } else {
                res.push(c);
            }
            i += 1;
        }
        out = res;
    }
    out
}

fn escape_xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Serialize a parsed mathematical `Expr` AST into standard Presentation MathML (C022/F247).
pub(crate) fn ast_to_mathml(e: &Expr) -> String {
    match e {
        Expr::Num(n) => format!("<mn>{}</mn>", format_number(*n, MathApproximation::Decimal, 6)),
        Expr::Var(s) => match s.as_str() {
            "pi" => "<mi>\u{03C0}</mi>".to_string(),
            "tau" => "<mi>\u{03C4}</mi>".to_string(),
            "phi" => "<mi>\u{03C6}</mi>".to_string(),
            other => format!("<mi>{}</mi>", escape_xml_text(other)),
        },
        Expr::UnaryPos(a) => format!("<mrow><mo>+</mo>{}</mrow>", ast_to_mathml(a)),
        Expr::UnaryNeg(a) => format!("<mrow><mo>-</mo>{}</mrow>", ast_to_mathml(a)),
        Expr::Factorial(a) => format!("<mrow>{}<mo>!</mo></mrow>", ast_to_mathml(a)),
        Expr::Percent(a) => format!("<mrow>{}<mo>%</mo></mrow>", ast_to_mathml(a)),
        Expr::Abs(a) => format!("<mrow><mo>|</mo>{}<mo>|</mo></mrow>", ast_to_mathml(unwrap_group(a))),
        Expr::Group(kind, a) => {
            let (l, r) = match kind {
                GroupKind::Paren => ("(", ")"),
                GroupKind::Bracket => ("[", "]"),
                GroupKind::Brace => ("{", "}"),
            };
            format!("<mrow><mo>{l}</mo>{}<mo>{r}</mo></mrow>", ast_to_mathml(a))
        }
        Expr::Call(name, args) => match (name.as_str(), args.as_slice()) {
            ("sqrt", [a]) => format!("<msqrt>{}</msqrt>", ast_to_mathml(unwrap_group(a))),
            ("cbrt", [a]) => format!("<mroot>{}<mn>3</mn></mroot>", ast_to_mathml(unwrap_group(a))),
            ("root", [x, n]) => format!("<mroot>{}{}</mroot>", ast_to_mathml(unwrap_group(x)), ast_to_mathml(unwrap_group(n))),
            ("abs", [a]) => format!("<mrow><mo>|</mo>{}<mo>|</mo></mrow>", ast_to_mathml(unwrap_group(a))),
            _ => {
                let inner = args.iter().map(ast_to_mathml).collect::<Vec<_>>().join("<mo>,</mo>");
                format!("<mrow><mi>{}</mi><mo>(</mo>{inner}<mo>)</mo></mrow>", escape_xml_text(name))
            }
        },
        Expr::Binary(op, l, r) => match op {
            BinOp::Div => format!("<mfrac>{}{}</mfrac>", ast_to_mathml(unwrap_group(l)), ast_to_mathml(unwrap_group(r))),
            BinOp::Pow => format!("<msup>{}{}</msup>", ast_to_mathml(l), ast_to_mathml(unwrap_group(r))),
            BinOp::Add => format!("<mrow>{}<mo>+</mo>{}</mrow>", ast_to_mathml(l), ast_to_mathml(r)),
            BinOp::Sub => format!("<mrow>{}<mo>-</mo>{}</mrow>", ast_to_mathml(l), ast_to_mathml(r)),
            BinOp::Mul => format!("<mrow>{}<mo>\u{00D7}</mo>{}</mrow>", ast_to_mathml(l), ast_to_mathml(r)),
            BinOp::Mod => format!("<mrow>{}<mo>mod</mo>{}</mrow>", ast_to_mathml(l), ast_to_mathml(r)),
        },
    }
}

/// Formats an expression string into Presentation MathML.
pub fn to_mathml(expr: &str) -> String {
    if let Ok(ast) = parse_ast(expr) {
        return format!(
            "<math xmlns=\"http://www.w3.org/1998/Math/MathML\">{}</math>",
            ast_to_mathml(&ast)
        );
    }
    let escaped = escape_xml_text(expr);
    format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>{escaped}</mi></mrow></math>"
    )
}

/// Convert a manually entered mathematical expression into standalone Presentation MathML (C022).
pub fn expr_to_mathml(expr: &str) -> Result<String, String> {
    let ast = parse_ast(expr)?;
    Ok(format!(
        r#"<math xmlns="http://www.w3.org/1998/Math/MathML">{}</math>"#,
        ast_to_mathml(&ast)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_factorial_and_implicit_multiplication() {
        assert_eq!(evaluate_with_x("2^3 + sqrt(16) * 3 - 5!", 0.0, MathAngleUnit::Radians), Ok(-100.0));
        assert_eq!(evaluate_with_x("3(4+1)", 0.0, MathAngleUnit::Radians), Ok(15.0));
        assert_eq!(evaluate_with_x("2x + 1", 4.0, MathAngleUnit::Radians), Ok(9.0));
        let v = evaluate_with_x("2pi", 0.0, MathAngleUnit::Radians).unwrap();
        assert!((v - std::f64::consts::TAU).abs() < 1e-12);
    }

    #[test]
    fn degrees_mode_and_fractions() {
        let v = evaluate_with_x("sin(30) + cos(60)", 0.0, MathAngleUnit::Degrees).unwrap();
        assert!((v - 1.0).abs() < 1e-9);
        assert_eq!(format_number(0.75, MathApproximation::Fraction, 4), "3/4");
        assert_eq!(format_number(2.0 / 3.0, MathApproximation::Truncated, 3), "0.666");
        assert!(to_latex("sqrt(16) * pi").contains("\\sqrt{16}"));
    }

    #[test]
    fn scientific_notation_and_euler_constant_distinction() {
        let sci = evaluate_with_x("1.5e-3 * 2e3", 0.0, MathAngleUnit::Radians).unwrap();
        assert!((sci - 3.0).abs() < 1e-12);
        let euler = evaluate_with_x("2e", 0.0, MathAngleUnit::Radians).unwrap();
        assert!((euler - 2.0 * std::f64::consts::E).abs() < 1e-12);
        let big = evaluate_with_x("6.022E+2 + 1", 0.0, MathAngleUnit::Radians).unwrap();
        assert!((big - 603.2).abs() < 1e-12);
    }

    #[test]
    fn brackets_abs_modulo_and_unicode_latex_support() {
        assert_eq!(evaluate_with_x("[(2 + 3) * {4 - 1}]", 0.0, MathAngleUnit::Radians), Ok(15.0));
        assert_eq!(evaluate_with_x("||-5| - 8| + 2|-3|", 0.0, MathAngleUnit::Radians), Ok(9.0));
        assert_eq!(evaluate_with_x("17 % 5 + 50% * 20", 0.0, MathAngleUnit::Radians), Ok(12.0));
        assert_eq!(evaluate_with_x(r"\frac{3}{4} + 4½ * 2", 0.0, MathAngleUnit::Radians), Ok(4.75));
        assert_eq!(evaluate_with_x("2³ + 4⁻² * 16", 0.0, MathAngleUnit::Radians), Ok(9.0));
        assert!((evaluate_with_x("phi^2 - phi - 1", 0.0, MathAngleUnit::Radians).unwrap()).abs() < 1e-12);
        assert_eq!(evaluate_with_x(r"\sqrt[3]{27} + ncr(5, 2) + gcd(24, 18)", 0.0, MathAngleUnit::Radians), Ok(19.0));
    }

    #[test]
    fn continued_fraction_and_domain_guards() {
        assert_eq!(format_number(1.0 / 7.0, MathApproximation::Fraction, 4), "1/7");
        assert_eq!(format_number(-355.0 / 113.0, MathApproximation::Fraction, 6), "-355/113");
        assert!(evaluate_with_x("sqrt(-1)", 0.0, MathAngleUnit::Radians).is_err());
        assert!(evaluate_with_x("ln(0)", 0.0, MathAngleUnit::Radians).is_err());
        assert!(evaluate_with_x("1 / 0", 0.0, MathAngleUnit::Radians).is_err());
        assert!(evaluate_with_x("10 % 0", 0.0, MathAngleUnit::Radians).is_err());
        assert!(evaluate_with_x("asin(2)", 0.0, MathAngleUnit::Radians).is_err());
        assert_eq!(to_latex("(a+1)/b"), "\\frac{a + 1}{b}");
        assert!(to_mathml("sqrt(x/2)").contains("<mfrac>"));
    }
}
