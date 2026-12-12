//! Recursive LaTeX math expression parser, pure-vector SVG emitter (`ttf-parser`),
//! and PNG rasterizer (`resvg`) requiring no external font database or network access.

use std::fmt::Write as _;
use std::sync::OnceLock;

use image::ImageEncoder as _;

use crate::model::ink::RgbaColor;

static SANS_FONT_BYTES: &[u8] = include_bytes!("../../assets/fonts/NoteSysSans-Regular.ttf");

fn sans_face() -> Option<ttf_parser::Face<'static>> {
    ttf_parser::Face::parse(SANS_FONT_BYTES, 0).ok()
}

#[derive(Debug, Clone)]
pub struct RenderedLatexSvg {
    pub svg: String,
    pub width_px: f32,
    pub height_px: f32,
}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Char(char),
    Cmd(String),
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Sup,
    Sub,
    Amp,
    Newline,
}

fn tokenize(input: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '{' => {
                out.push(Token::LBrace);
                i += 1;
            }
            '}' => {
                out.push(Token::RBrace);
                i += 1;
            }
            '[' => {
                out.push(Token::LBracket);
                i += 1;
            }
            ']' => {
                out.push(Token::RBracket);
                i += 1;
            }
            '^' => {
                out.push(Token::Sup);
                i += 1;
            }
            '_' => {
                out.push(Token::Sub);
                i += 1;
            }
            '&' => {
                out.push(Token::Amp);
                i += 1;
            }
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    break;
                }
                let next = chars[i];
                if next == '\\' {
                    out.push(Token::Newline);
                    i += 1;
                } else if !next.is_alphabetic() {
                    out.push(Token::Cmd(next.to_string()));
                    i += 1;
                } else {
                    let start = i;
                    while i < chars.len() && chars[i].is_alphabetic() {
                        i += 1;
                    }
                    let cmd: String = chars[start..i].iter().collect();
                    out.push(Token::Cmd(cmd));
                }
            }
            other => {
                out.push(Token::Char(other));
                i += 1;
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccentKind {
    Hat,
    Bar,
    VecArrow,
    Tilde,
    Dot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BigOpKind {
    Sum,
    Integral,
    Product,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatrixKind {
    Plain,
    Paren,
    Bracket,
    Brace,
    Vert,
    Cases,
}

#[derive(Debug, Clone)]
enum MathNode {
    Row(Vec<MathNode>),
    Symbol { ch: char, italic: bool },
    Text(String),
    Frac(Box<MathNode>, Box<MathNode>),
    Sqrt { index: Option<Box<MathNode>>, inner: Box<MathNode> },
    Scripts {
        base: Box<MathNode>,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
    },
    Accent(AccentKind, Box<MathNode>),
    BigOp(BigOpKind),
    Delimited { left: String, right: String, inner: Box<MathNode> },
    Matrix { kind: MatrixKind, rows: Vec<Vec<MathNode>> },
    Space(f32),
}

const MAX_LATEX_DEPTH: usize = 64;

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.pos).cloned();
        if t.is_some() {
            self.pos += 1;
        }
        t
    }

    fn enter_depth(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_LATEX_DEPTH {
            return Err("LaTeX expression is nested too deeply".to_string());
        }
        Ok(())
    }

    fn parse_sequence(&mut self, stop_on_rbrace: bool, stop_on_right: bool) -> Result<MathNode, String> {
        self.enter_depth()?;
        let res = (|| {
        let mut items = Vec::new();
        while let Some(tok) = self.peek().cloned() {
            match tok {
                Token::RBrace if stop_on_rbrace => {
                    self.next();
                    break;
                }
                Token::Amp | Token::Newline => break,
                Token::Cmd(ref c) if c == "end" => break,
                Token::Cmd(ref c) if stop_on_right && c == "right" => break,
                _ => {
                    if let Some(atom) = self.parse_scripted_atom()? {
                        items.push(atom);
                    } else {
                        break;
                    }
                }
            }
        }
        Ok(match items.len() {
            0 => MathNode::Space(0.0),
            1 => items.into_iter().next().unwrap_or(MathNode::Space(0.0)),
            _ => MathNode::Row(items),
        })
        })();
        self.depth = self.depth.saturating_sub(1);
        res
    }

    fn parse_group_or_atom(&mut self) -> Result<MathNode, String> {
        self.enter_depth()?;
        let res = match self.peek().cloned() {
            Some(Token::LBrace) => {
                self.next();
                self.parse_sequence(true, false)
            }
            Some(_) => self.parse_atom().transpose().unwrap_or(Ok(MathNode::Space(0.0))),
            None => Err("Unexpected end of LaTeX expression".to_string()),
        };
        self.depth = self.depth.saturating_sub(1);
        res
    }

    fn parse_optional_bracket(&mut self) -> Result<Option<MathNode>, String> {
        if self.peek() != Some(&Token::LBracket) {
            return Ok(None);
        }
        self.next();
        let mut inner = Vec::new();
        while let Some(t) = self.peek().cloned() {
            if t == Token::RBracket {
                self.next();
                break;
            }
            if let Some(n) = self.parse_scripted_atom()? {
                inner.push(n);
            } else {
                break;
            }
        }
        Ok(Some(if inner.len() == 1 {
            inner.into_iter().next().unwrap_or(MathNode::Space(0.0))
        } else {
            MathNode::Row(inner)
        }))
    }

    fn parse_scripted_atom(&mut self) -> Result<Option<MathNode>, String> {
        let Some(base) = self.parse_atom()? else {
            return Ok(None);
        };
        let mut sub: Option<Box<MathNode>> = None;
        let mut sup: Option<Box<MathNode>> = None;
        loop {
            match self.peek() {
                Some(Token::Sub) => {
                    self.next();
                    sub = Some(Box::new(self.parse_group_or_atom()?));
                }
                Some(Token::Sup) => {
                    self.next();
                    sup = Some(Box::new(self.parse_group_or_atom()?));
                }
                _ => break,
            }
        }
        if sub.is_some() || sup.is_some() {
            Ok(Some(MathNode::Scripts { base: Box::new(base), sub, sup }))
        } else {
            Ok(Some(base))
        }
    }

    fn parse_raw_braced_text(&mut self) -> String {
        if self.peek() != Some(&Token::LBrace) {
            return String::new();
        }
        self.next();
        let mut s = String::new();
        let mut depth = 1usize;
        while let Some(tok) = self.next() {
            match tok {
                Token::LBrace => {
                    depth += 1;
                    s.push('{');
                }
                Token::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    s.push('}');
                }
                Token::Char(c) => s.push(c),
                Token::Cmd(c) => {
                    if c == "{" || c == "}" {
                        s.push_str(&c);
                    } else if c == "," || c == ";" {
                        s.push(' ');
                    } else {
                        s.push_str(&c);
                    }
                }
                Token::LBracket => s.push('['),
                Token::RBracket => s.push(']'),
                Token::Sup => s.push('^'),
                Token::Sub => s.push('_'),
                Token::Amp => s.push('&'),
                Token::Newline => s.push(' '),
            }
        }
        s
    }

    fn parse_delim_token(&mut self) -> String {
        match self.next() {
            Some(Token::Char('.')) => String::new(),
            Some(Token::Char(c)) => c.to_string(),
            Some(Token::LBracket) => "[".to_string(),
            Some(Token::RBracket) => "]".to_string(),
            Some(Token::Cmd(c)) => match c.as_str() {
                "{" => "{".to_string(),
                "}" => "}".to_string(),
                "|" => "|".to_string(),
                "langle" => "\u{27E8}".to_string(),
                "rangle" => "\u{27E9}".to_string(),
                _ => c,
            },
            _ => String::new(),
        }
    }

    fn parse_atom(&mut self) -> Result<Option<MathNode>, String> {
        let Some(tok) = self.next() else {
            return Ok(None);
        };
        match tok {
            Token::LBrace => Ok(Some(self.parse_sequence(true, false)?)),
            Token::RBrace => Err("Unexpected '}'".to_string()),
            Token::LBracket => Ok(Some(MathNode::Symbol { ch: '[', italic: false })),
            Token::RBracket => Ok(Some(MathNode::Symbol { ch: ']', italic: false })),
            Token::Char(c) => {
                let italic = c.is_ascii_alphabetic();
                Ok(Some(MathNode::Symbol { ch: c, italic }))
            }
            Token::Sup | Token::Sub => {
                // Orphan script with empty base
                self.pos -= 1;
                Ok(Some(MathNode::Space(0.05)))
            }
            Token::Amp | Token::Newline => {
                self.pos -= 1;
                Ok(None)
            }
            Token::Cmd(cmd) => self.parse_command(&cmd).map(Some),
        }
    }

    fn parse_command(&mut self, cmd: &str) -> Result<MathNode, String> {
        match cmd {
            "frac" | "dfrac" | "tfrac" => {
                let num = self.parse_group_or_atom()?;
                let den = self.parse_group_or_atom()?;
                Ok(MathNode::Frac(Box::new(num), Box::new(den)))
            }
            "sqrt" => {
                let idx = self.parse_optional_bracket()?;
                let inner = self.parse_group_or_atom()?;
                Ok(MathNode::Sqrt { index: idx.map(Box::new), inner: Box::new(inner) })
            }
            "sum" => Ok(MathNode::BigOp(BigOpKind::Sum)),
            "int" | "oint" => Ok(MathNode::BigOp(BigOpKind::Integral)),
            "prod" => Ok(MathNode::BigOp(BigOpKind::Product)),
            "hat" | "widehat" => Ok(MathNode::Accent(AccentKind::Hat, Box::new(self.parse_group_or_atom()?))),
            "bar" | "overline" => Ok(MathNode::Accent(AccentKind::Bar, Box::new(self.parse_group_or_atom()?))),
            "vec" | "overrightarrow" => {
                Ok(MathNode::Accent(AccentKind::VecArrow, Box::new(self.parse_group_or_atom()?)))
            }
            "tilde" | "widetilde" => {
                Ok(MathNode::Accent(AccentKind::Tilde, Box::new(self.parse_group_or_atom()?)))
            }
            "dot" => Ok(MathNode::Accent(AccentKind::Dot, Box::new(self.parse_group_or_atom()?))),
            "text" | "textrm" | "mathrm" | "mathbf" | "operatorname" => {
                Ok(MathNode::Text(self.parse_raw_braced_text()))
            }
            "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan"
            | "sinh" | "cosh" | "tanh" | "log" | "ln" | "exp" | "lim" | "sup" | "inf"
            | "max" | "min" | "det" | "dim" | "ker" | "gcd" | "arg" | "mod" => {
                Ok(MathNode::Text(cmd.to_string()))
            }
            "," => Ok(MathNode::Space(0.18)),
            ":" | ";" => Ok(MathNode::Space(0.28)),
            "!" => Ok(MathNode::Space(-0.12)),
            " " => Ok(MathNode::Space(0.32)),
            "quad" => Ok(MathNode::Space(0.75)),
            "qquad" => Ok(MathNode::Space(1.4)),
            "left" => {
                let left = self.parse_delim_token();
                let inner = self.parse_sequence(false, true)?;
                let right = if matches!(self.peek(), Some(Token::Cmd(c)) if c == "right") {
                    self.next();
                    self.parse_delim_token()
                } else {
                    String::new()
                };
                Ok(MathNode::Delimited { left, right, inner: Box::new(inner) })
            }
            "begin" => {
                let env = self.parse_raw_braced_text();
                let kind = match env.as_str() {
                    "pmatrix" => MatrixKind::Paren,
                    "bmatrix" => MatrixKind::Bracket,
                    "Bmatrix" => MatrixKind::Brace,
                    "vmatrix" | "Vmatrix" => MatrixKind::Vert,
                    "cases" => MatrixKind::Cases,
                    _ => MatrixKind::Plain,
                };
                let mut rows: Vec<Vec<MathNode>> = Vec::new();
                let mut cur_row: Vec<MathNode> = Vec::new();
                loop {
                    let cell = self.parse_sequence(false, false)?;
                    cur_row.push(cell);
                    match self.peek().cloned() {
                        Some(Token::Amp) => {
                            self.next();
                        }
                        Some(Token::Newline) => {
                            self.next();
                            rows.push(std::mem::take(&mut cur_row));
                        }
                        Some(Token::Cmd(c)) if c == "end" => {
                            self.next();
                            let _ = self.parse_raw_braced_text();
                            rows.push(cur_row);
                            break;
                        }
                        _ => {
                            rows.push(cur_row);
                            break;
                        }
                    }
                }
                Ok(MathNode::Matrix { kind, rows })
            }
            _ => {
                if let Some((ch, italic)) = command_symbol(cmd) {
                    Ok(MathNode::Symbol { ch, italic })
                } else if cmd.chars().count() == 1 && let Some(ch) = cmd.chars().next() {
                    Ok(MathNode::Symbol { ch, italic: false })
                } else {
                    Ok(MathNode::Text(cmd.to_string()))
                }
            }
        }
    }
}

fn command_symbol(cmd: &str) -> Option<(char, bool)> {
    Some(match cmd {
        "alpha" => ('\u{03B1}', true),
        "beta" => ('\u{03B2}', true),
        "gamma" => ('\u{03B3}', true),
        "delta" => ('\u{03B4}', true),
        "epsilon" | "varepsilon" => ('\u{03B5}', true),
        "zeta" => ('\u{03B6}', true),
        "eta" => ('\u{03B7}', true),
        "theta" | "vartheta" => ('\u{03B8}', true),
        "iota" => ('\u{03B9}', true),
        "kappa" => ('\u{03BA}', true),
        "lambda" => ('\u{03BB}', true),
        "mu" => ('\u{03BC}', true),
        "nu" => ('\u{03BD}', true),
        "xi" => ('\u{03BE}', true),
        "pi" | "varpi" => ('\u{03C0}', true),
        "rho" | "varrho" => ('\u{03C1}', true),
        "sigma" | "varsigma" => ('\u{03C3}', true),
        "tau" => ('\u{03C4}', true),
        "upsilon" => ('\u{03C5}', true),
        "phi" | "varphi" => ('\u{03C6}', true),
        "chi" => ('\u{03C7}', true),
        "psi" => ('\u{03C8}', true),
        "omega" => ('\u{03C9}', true),
        "Gamma" => ('\u{0393}', false),
        "Delta" => ('\u{0394}', false),
        "Theta" => ('\u{0398}', false),
        "Lambda" => ('\u{039B}', false),
        "Xi" => ('\u{039E}', false),
        "Pi" => ('\u{03A0}', false),
        "Sigma" => ('\u{03A3}', false),
        "Phi" => ('\u{03A6}', false),
        "Psi" => ('\u{03A8}', false),
        "Omega" => ('\u{03A9}', false),
        "times" => ('\u{00D7}', false),
        "div" => ('\u{00F7}', false),
        "cdot" => ('\u{22C5}', false),
        "pm" => ('\u{00B1}', false),
        "mp" => ('\u{2213}', false),
        "leq" | "le" => ('\u{2264}', false),
        "geq" | "ge" => ('\u{2265}', false),
        "neq" | "ne" => ('\u{2260}', false),
        "approx" => ('\u{2248}', false),
        "equiv" => ('\u{2261}', false),
        "infty" => ('\u{221E}', false),
        "partial" => ('\u{2202}', true),
        "nabla" => ('\u{2207}', false),
        "to" | "rightarrow" => ('\u{2192}', false),
        "leftarrow" => ('\u{2190}', false),
        "leftrightarrow" => ('\u{2194}', false),
        "Rightarrow" | "implies" => ('\u{21D2}', false),
        "Leftrightarrow" | "iff" => ('\u{21D4}', false),
        "mapsto" => ('\u{21A6}', false),
        "in" => ('\u{2208}', false),
        "notin" => ('\u{2209}', false),
        "subset" => ('\u{2282}', false),
        "subseteq" => ('\u{2286}', false),
        "cup" => ('\u{222A}', false),
        "cap" => ('\u{2229}', false),
        "forall" => ('\u{2200}', false),
        "exists" => ('\u{2203}', false),
        "emptyset" | "varnothing" => ('\u{2205}', false),
        "degree" | "circ" => ('\u{00B0}', false),
        "dots" | "ldots" | "cdots" => ('\u{2026}', false),
        "{" => ('{', false),
        "}" => ('}', false),
        "|" => ('|', false),
        "%" => ('%', false),
        "$" => ('$', false),
        "&" => ('&', false),
        "#" => ('#', false),
        "_" => ('_', false),
        _ => return None,
    })
}

/// Measured box (origin at `(0, 0)` on the math baseline; `ascent` upward, `descent` downward).
#[derive(Debug, Clone)]
struct BoxLayout {
    width: f32,
    ascent: f32,
    descent: f32,
    items: Vec<DrawOp>,
}

#[derive(Debug, Clone)]
enum DrawOp {
    FillPath(String),
    StrokePath { d: String, width: f32 },
    Line { x1: f32, y1: f32, x2: f32, y2: f32, width: f32 },
}

struct OutlineCollector {
    d: String,
    scale: f32,
    ox: f32,
    oy: f32,
    skew_x: f32,
}

impl ttf_parser::OutlineBuilder for OutlineCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        let py = -y * self.scale;
        let px = x * self.scale - py * self.skew_x + self.ox;
        let _ = write!(self.d, "M{:.2} {:.2}", px, self.oy + py);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let py = -y * self.scale;
        let px = x * self.scale - py * self.skew_x + self.ox;
        let _ = write!(self.d, "L{:.2} {:.2}", px, self.oy + py);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let py1 = -y1 * self.scale;
        let px1 = x1 * self.scale - py1 * self.skew_x + self.ox;
        let py = -y * self.scale;
        let px = x * self.scale - py * self.skew_x + self.ox;
        let _ = write!(self.d, "Q{:.2} {:.2} {:.2} {:.2}", px1, self.oy + py1, px, self.oy + py);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let py1 = -y1 * self.scale;
        let px1 = x1 * self.scale - py1 * self.skew_x + self.ox;
        let py2 = -y2 * self.scale;
        let px2 = x2 * self.scale - py2 * self.skew_x + self.ox;
        let py = -y * self.scale;
        let px = x * self.scale - py * self.skew_x + self.ox;
        let _ = write!(
            self.d,
            "C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
            px1,
            self.oy + py1,
            px2,
            self.oy + py2,
            px,
            self.oy + py
        );
    }

    fn close(&mut self) {
        self.d.push('Z');
    }
}

fn shift_op(op: &DrawOp, dx: f32, dy: f32) -> DrawOp {
    match op {
        DrawOp::FillPath(d) => DrawOp::FillPath(shift_path(d, dx, dy)),
        DrawOp::StrokePath { d, width } => DrawOp::StrokePath { d: shift_path(d, dx, dy), width: *width },
        DrawOp::Line { x1, y1, x2, y2, width } => DrawOp::Line {
            x1: x1 + dx,
            y1: y1 + dy,
            x2: x2 + dx,
            y2: y2 + dy,
            width: *width,
        },
    }
}

/// Translate absolute SVG path coordinates (`M`, `L`, `Q`, `C`, `Z`).
fn shift_path(d: &str, dx: f32, dy: f32) -> String {
    if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
        return d.to_string();
    }
    let mut out = String::with_capacity(d.len() + 16);
    let bytes = d.as_bytes();
    let mut i = 0;
    let mut num_idx = 0usize;
    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_ascii_alphabetic() {
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == ' ' {
            out.push(' ');
            i += 1;
            continue;
        }
        let start = i;
        if bytes[i] == b'-' {
            i += 1;
        }
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
            i += 1;
        }
        if i > start {
            if let Ok(v) = d[start..i].parse::<f32>() {
                let shifted = if num_idx.is_multiple_of(2) { v + dx } else { v + dy };
                let _ = write!(out, "{shifted:.2}");
                num_idx += 1;
            } else {
                out.push_str(&d[start..i]);
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }
    out
}

fn is_binary_op(ch: char) -> bool {
    matches!(
        ch,
        '+' | '-' | '=' | '<' | '>' | '\u{00D7}' | '\u{00F7}' | '\u{22C5}' | '\u{00B1}'
            | '\u{2213}' | '\u{2264}' | '\u{2265}' | '\u{2260}' | '\u{2248}' | '\u{2261}'
            | '\u{2192}' | '\u{2190}' | '\u{2194}' | '\u{21D2}' | '\u{21D4}' | '\u{2208}'
            | '\u{2209}' | '\u{2282}' | '\u{2286}' | '\u{222A}' | '\u{2229}'
    )
}

fn layout_glyph(face: Option<&ttf_parser::Face<'_>>, ch: char, em: f32, italic: bool) -> BoxLayout {
    // Fallback vector glyphs for characters that may be missing or stylized in sans fonts.
    if let Some(boxed) = fallback_vector_glyph(ch, em) {
        return boxed;
    }
    if let Some(face) = face
        && let Some(gid) = face.glyph_index(ch)
    {
        let upem = face.units_per_em().max(1) as f32;
        let scale = em / upem;
        let adv = face.glyph_hor_advance(gid).unwrap_or((upem * 0.52) as u16) as f32 * scale;
        let skew = if italic && ch.is_ascii_alphabetic() { 0.16 } else { 0.0 };
        let mut collector = OutlineCollector { d: String::new(), scale, ox: 0.0, oy: 0.0, skew_x: skew };
        let bbox = face.outline_glyph(gid, &mut collector);
        let (asc, desc) = if let Some(b) = bbox {
            ((b.y_max as f32 * scale).max(em * 0.55), (-b.y_min as f32 * scale).max(em * 0.12))
        } else {
            (em * 0.65, em * 0.12)
        };
        let mut items = Vec::new();
        if !collector.d.is_empty() {
            items.push(DrawOp::FillPath(collector.d));
        }
        let pad = if is_binary_op(ch) { em * 0.18 } else { 0.0 };
        if pad > 0.0 {
            items = items.into_iter().map(|op| shift_op(&op, pad, 0.0)).collect();
        }
        return BoxLayout { width: (adv + pad * 2.0).max(em * 0.25), ascent: asc, descent: desc, items };
    }
    // Generic fallback placeholder box if font lookup fails.
    let w = em * 0.52;
    let sw = (em * 0.07).max(0.8);
    BoxLayout {
        width: w,
        ascent: em * 0.72,
        descent: em * 0.1,
        items: vec![DrawOp::StrokePath {
            d: format!("M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}Z", sw, -em * 0.68, w - sw, -em * 0.68, w - sw, -sw, sw, -sw),
            width: sw,
        }],
    }
}

fn fallback_vector_glyph(ch: char, em: f32) -> Option<BoxLayout> {
    let sw = (em * 0.068).max(0.8);
    let mut ops = Vec::new();
    let w = match ch {
        '\u{03C0}' => {
            // pi
            let w = em * 0.62;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}",
                    w * 0.08, -em * 0.48, w * 0.92, -em * 0.48,
                    w * 0.30, -em * 0.48, w * 0.24, 0.0,
                    w * 0.68, -em * 0.48, w * 0.70, 0.0
                ),
                width: sw,
            });
            w
        }
        '\u{03B8}' => {
            // theta
            let w = em * 0.54;
            let (cx, cy, rx, ry) = (w * 0.5, -em * 0.38, w * 0.36, em * 0.34);
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}",
                    cx - rx, cy, cx - rx, cy - ry * 1.25, cx + rx, cy - ry * 1.25, cx + rx, cy,
                    cx + rx, cy + ry * 1.25, cx - rx, cy + ry * 1.25, cx - rx, cy,
                    cx - rx, cy, cx + rx, cy
                ),
                width: sw,
            });
            w
        }
        '\u{03B1}' => {
            // alpha
            let w = em * 0.62;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                    w * 0.82, -em * 0.46, w * 0.62, -em * 0.05, w * 0.35, -em * 0.02, w * 0.18, -em * 0.14,
                    w * 0.04, -em * 0.24, w * 0.08, -em * 0.48, w * 0.32, -em * 0.48,
                    w * 0.52, -em * 0.48, w * 0.66, -em * 0.10, w * 0.88, -em * 0.02
                ),
                width: sw,
            });
            w
        }
        '\u{03B2}' => {
            // beta
            let w = em * 0.56;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}L{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                    w * 0.18, em * 0.18, w * 0.26, -em * 0.68,
                    w * 0.30, -em * 0.78, w * 0.76, -em * 0.76, w * 0.74, -em * 0.56,
                    w * 0.72, -em * 0.42, w * 0.42, -em * 0.40, w * 0.36, -em * 0.40,
                    w * 0.78, -em * 0.36, w * 0.82, -em * 0.02, w * 0.24, -em * 0.02
                ),
                width: sw,
            });
            w
        }
        '\u{221E}' => {
            // infinity
            let w = em * 0.86;
            let cy = -em * 0.30;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}Z",
                    w * 0.50, cy, w * 0.32, cy - em * 0.26, w * 0.08, cy - em * 0.20, w * 0.08, cy,
                    w * 0.08, cy + em * 0.20, w * 0.32, cy + em * 0.26, w * 0.50, cy,
                    w * 0.68, cy - em * 0.26, w * 0.92, cy - em * 0.20, w * 0.92, cy,
                    w * 0.92, cy + em * 0.20, w * 0.68, cy + em * 0.26, w * 0.50, cy
                ),
                width: sw,
            });
            w
        }
        '\u{2192}' => {
            // rightarrow
            let w = em * 0.92;
            let cy = -em * 0.28;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}",
                    w * 0.14, cy, w * 0.84, cy,
                    w * 0.64, cy - em * 0.18, w * 0.86, cy, w * 0.64, cy + em * 0.18
                ),
                width: sw,
            });
            w
        }
        '\u{2264}' | '\u{2265}' => {
            // leq / geq
            let w = em * 0.80;
            let cy = -em * 0.32;
            let dir = if ch == '\u{2264}' { -1.0 } else { 1.0 };
            let cx_tip = if dir < 0.0 { w * 0.20 } else { w * 0.80 };
            let cx_end = if dir < 0.0 { w * 0.80 } else { w * 0.20 };
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}",
                    cx_end, cy - em * 0.22, cx_tip, cy, cx_end, cy + em * 0.22,
                    w * 0.20, cy + em * 0.32, w * 0.80, cy + em * 0.32
                ),
                width: sw,
            });
            w
        }
        '\u{2260}' => {
            // neq
            let w = em * 0.80;
            let cy = -em * 0.30;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}",
                    w * 0.16, cy - em * 0.10, w * 0.84, cy - em * 0.10,
                    w * 0.16, cy + em * 0.10, w * 0.84, cy + em * 0.10,
                    w * 0.68, cy - em * 0.30, w * 0.32, cy + em * 0.30
                ),
                width: sw,
            });
            w
        }
        _ => return None,
    };
    Some(BoxLayout { width: w, ascent: em * 0.72, descent: em * 0.18, items: ops })
}

fn layout_node(face: Option<&ttf_parser::Face<'_>>, node: &MathNode, em: f32) -> BoxLayout {
    match node {
        MathNode::Space(mult) => BoxLayout { width: (em * *mult).max(0.0), ascent: 0.0, descent: 0.0, items: Vec::new() },
        MathNode::Symbol { ch, italic } => layout_glyph(face, *ch, em, *italic),
        MathNode::Text(txt) => {
            let mut x = 0.0f32;
            let mut asc = em * 0.55;
            let mut desc = em * 0.10;
            let mut items = Vec::new();
            for ch in txt.chars() {
                let g = if ch == ' ' {
                    BoxLayout { width: em * 0.28, ascent: 0.0, descent: 0.0, items: Vec::new() }
                } else {
                    layout_glyph(face, ch, em, false)
                };
                for op in &g.items {
                    items.push(shift_op(op, x, 0.0));
                }
                x += g.width;
                asc = asc.max(g.ascent);
                desc = desc.max(g.descent);
            }
            BoxLayout { width: x + em * 0.10, ascent: asc, descent: desc, items }
        }
        MathNode::Row(nodes) => {
            let mut x = 0.0f32;
            let mut asc = em * 0.45;
            let mut desc = em * 0.10;
            let mut items = Vec::new();
            for n in nodes {
                let b = layout_node(face, n, em);
                for op in &b.items {
                    items.push(shift_op(op, x, 0.0));
                }
                x += b.width;
                asc = asc.max(b.ascent);
                desc = desc.max(b.descent);
            }
            BoxLayout { width: x, ascent: asc, descent: desc, items }
        }
        MathNode::Frac(num, den) => {
            let child_em = (em * 0.76).max(6.0);
            let top = layout_node(face, num, child_em);
            let bot = layout_node(face, den, child_em);
            let pad_x = em * 0.14;
            let inner_w = top.width.max(bot.width) + pad_x * 2.0;
            let axis = -em * 0.28;
            let gap = em * 0.14;
            let rule_w = (em * 0.058).max(0.8);
            let top_dy = axis - gap - top.descent;
            let bot_dy = axis + gap + bot.ascent;
            let top_dx = (inner_w - top.width) * 0.5;
            let bot_dx = (inner_w - bot.width) * 0.5;
            let mut items = Vec::new();
            for op in &top.items {
                items.push(shift_op(op, top_dx, top_dy));
            }
            items.push(DrawOp::Line {
                x1: pad_x * 0.3,
                y1: axis,
                x2: inner_w - pad_x * 0.3,
                y2: axis,
                width: rule_w,
            });
            for op in &bot.items {
                items.push(shift_op(op, bot_dx, bot_dy));
            }
            BoxLayout {
                width: inner_w,
                ascent: -(top_dy - top.ascent),
                descent: bot_dy + bot.descent,
                items,
            }
        }
        MathNode::Sqrt { index, inner } => {
            let body = layout_node(face, inner, em);
            let sw = (em * 0.062).max(0.8);
            let pad_top = em * 0.16;
            let top_y = -(body.ascent + pad_top);
            let bot_y = body.descent + em * 0.06;
            let hook_w = em * 0.52;
            let mut idx_w = 0.0f32;
            let mut items = Vec::new();
            if let Some(idx_node) = index {
                let ib = layout_node(face, idx_node, (em * 0.48).max(5.0));
                idx_w = ib.width + em * 0.08;
                let iy = top_y + (bot_y - top_y) * 0.36;
                for op in &ib.items {
                    items.push(shift_op(op, 0.0, iy));
                }
            }
            let rx0 = idx_w;
            let body_x = rx0 + hook_w + em * 0.08;
            let right_x = body_x + body.width + em * 0.08;
            let mid_y = (top_y + bot_y) * 0.45;
            let rad_path = format!(
                "M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}",
                rx0, mid_y,
                rx0 + hook_w * 0.28, mid_y,
                rx0 + hook_w * 0.55, bot_y,
                rx0 + hook_w, top_y,
                right_x, top_y
            );
            items.push(DrawOp::StrokePath { d: rad_path, width: sw });
            for op in &body.items {
                items.push(shift_op(op, body_x, 0.0));
            }
            BoxLayout {
                width: right_x + em * 0.06,
                ascent: -top_y + sw,
                descent: bot_y + sw,
                items,
            }
        }
        MathNode::BigOp(kind) => {
            let sw = (em * 0.08).max(1.0);
            let w = em * 0.85;
            let top_y = -em * 0.92;
            let bot_y = em * 0.28;
            let mut items = Vec::new();
            match kind {
                BigOpKind::Sum => {
                    items.push(DrawOp::StrokePath {
                        d: format!(
                            "M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}",
                            w * 0.88, top_y + em * 0.16,
                            w * 0.88, top_y,
                            w * 0.12, top_y,
                            w * 0.52, (top_y + bot_y) * 0.5,
                            w * 0.12, bot_y,
                            w * 0.88, bot_y
                        ),
                        width: sw,
                    });
                    items.push(DrawOp::Line { x1: w * 0.88, y1: bot_y, x2: w * 0.88, y2: bot_y - em * 0.16, width: sw });
                }
                BigOpKind::Product => {
                    items.push(DrawOp::StrokePath {
                        d: format!(
                            "M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}",
                            w * 0.08, top_y, w * 0.92, top_y,
                            w * 0.28, top_y, w * 0.28, bot_y,
                            w * 0.72, top_y, w * 0.72, bot_y
                        ),
                        width: sw,
                    });
                }
                BigOpKind::Integral => {
                    let mid_y = (top_y + bot_y) * 0.5;
                    items.push(DrawOp::StrokePath {
                        d: format!(
                            "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                            w * 0.72, top_y + em * 0.08,
                            w * 0.52, top_y - em * 0.08, w * 0.50, mid_y, w * 0.48, mid_y,
                            w * 0.46, mid_y, w * 0.44, bot_y + em * 0.08, w * 0.24, bot_y - em * 0.08
                        ),
                        width: sw,
                    });
                }
            }
            BoxLayout { width: w + em * 0.08, ascent: -top_y + sw, descent: bot_y + sw, items }
        }
        MathNode::Scripts { base, sub, sup } => {
            let b = layout_node(face, base, em);
            let script_em = (em * 0.62).max(5.5);
            let is_big = matches!(base.as_ref(), MathNode::BigOp(_));
            if is_big && !matches!(base.as_ref(), MathNode::BigOp(BigOpKind::Integral)) {
                let top_b = sup.as_ref().map(|s| layout_node(face, s, script_em));
                let bot_b = sub.as_ref().map(|s| layout_node(face, s, script_em));
                let total_w = b
                    .width
                    .max(top_b.as_ref().map_or(0.0, |x| x.width))
                    .max(bot_b.as_ref().map_or(0.0, |x| x.width));
                let mut items = Vec::new();
                let bdx = (total_w - b.width) * 0.5;
                for op in &b.items {
                    items.push(shift_op(op, bdx, 0.0));
                }
                let mut asc = b.ascent;
                let mut desc = b.descent;
                if let Some(tb) = top_b {
                    let dy = -(b.ascent + em * 0.14 + tb.descent);
                    let dx = (total_w - tb.width) * 0.5;
                    for op in &tb.items {
                        items.push(shift_op(op, dx, dy));
                    }
                    asc = -(dy - tb.ascent);
                }
                if let Some(bb) = bot_b {
                    let dy = b.descent + em * 0.14 + bb.ascent;
                    let dx = (total_w - bb.width) * 0.5;
                    for op in &bb.items {
                        items.push(shift_op(op, dx, dy));
                    }
                    desc = dy + bb.descent;
                }
                BoxLayout { width: total_w + em * 0.08, ascent: asc, descent: desc, items }
            } else {
                let mut items = b.items;
                let mut extra_w = 0.0f32;
                let mut asc = b.ascent;
                let mut desc = b.descent;
                let sx = b.width + em * 0.04;
                if let Some(sup_n) = sup {
                    let sb = layout_node(face, sup_n, script_em);
                    let dy = -(b.ascent * 0.62).max(em * 0.36);
                    for op in &sb.items {
                        items.push(shift_op(op, sx, dy));
                    }
                    extra_w = extra_w.max(sb.width);
                    asc = asc.max(-(dy - sb.ascent));
                }
                if let Some(sub_n) = sub {
                    let sb = layout_node(face, sub_n, script_em);
                    let dy = (b.descent + em * 0.24).max(em * 0.24);
                    for op in &sb.items {
                        items.push(shift_op(op, sx, dy));
                    }
                    extra_w = extra_w.max(sb.width);
                    desc = desc.max(dy + sb.descent);
                }
                BoxLayout { width: sx + extra_w, ascent: asc, descent: desc, items }
            }
        }
        MathNode::Accent(kind, inner) => {
            let b = layout_node(face, inner, em);
            let sw = (em * 0.055).max(0.75);
            let y = -(b.ascent + em * 0.14);
            let mut items = b.items;
            match kind {
                AccentKind::Bar => items.push(DrawOp::Line { x1: 0.0, y1: y, x2: b.width, y2: y, width: sw }),
                AccentKind::Hat => {
                    let h = em * 0.16;
                    items.push(DrawOp::StrokePath {
                        d: format!("M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}", b.width * 0.12, y, b.width * 0.5, y - h, b.width * 0.88, y),
                        width: sw,
                    });
                }
                AccentKind::VecArrow => {
                    let h = em * 0.12;
                    items.push(DrawOp::StrokePath {
                        d: format!(
                            "M{:.2} {:.2}L{:.2} {:.2}M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}",
                            0.0, y, b.width, y,
                            b.width * 0.72, y - h, b.width, y, b.width * 0.72, y + h
                        ),
                        width: sw,
                    });
                }
                AccentKind::Tilde => {
                    let h = em * 0.1;
                    items.push(DrawOp::StrokePath {
                        d: format!(
                            "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                            0.0, y, b.width * 0.33, y - h * 2.0, b.width * 0.67, y + h * 2.0, b.width, y
                        ),
                        width: sw,
                    });
                }
                AccentKind::Dot => {
                    let r = sw * 0.8;
                    let cx = b.width * 0.5;
                    items.push(DrawOp::FillPath(format!(
                        "M{:.2} {:.2}A{r:.2} {r:.2} 0 1 0 {:.2} {:.2}A{r:.2} {r:.2} 0 1 0 {:.2} {:.2}Z",
                        cx - r, y, cx + r, y, cx - r, y
                    )));
                }
            }
            BoxLayout { width: b.width, ascent: b.ascent + em * 0.34, descent: b.descent, items }
        }
        MathNode::Delimited { left, right, inner } => {
            let b = layout_node(face, inner, em);
            let top_y = -b.ascent;
            let bot_y = b.descent;
            let mut x = 0.0f32;
            let mut items = Vec::new();
            if !left.is_empty() {
                let d = draw_scaled_delim(left, top_y, bot_y, em);
                for op in &d.items {
                    items.push(op.clone());
                }
                x += d.width;
            }
            for op in &b.items {
                items.push(shift_op(op, x, 0.0));
            }
            x += b.width;
            if !right.is_empty() {
                let d = draw_scaled_delim(right, top_y, bot_y, em);
                for op in &d.items {
                    items.push(shift_op(op, x, 0.0));
                }
                x += d.width;
            }
            BoxLayout { width: x, ascent: b.ascent + em * 0.06, descent: b.descent + em * 0.06, items }
        }
        MathNode::Matrix { kind, rows } => {
            let mut laid: Vec<Vec<BoxLayout>> = rows
                .iter()
                .map(|r| r.iter().map(|c| layout_node(face, c, (em * 0.88).max(6.0))).collect())
                .collect();
            let ncols = laid.iter().map(|r| r.len()).max().unwrap_or(0);
            let mut col_w = vec![0.0f32; ncols];
            for r in &laid {
                for (c, cell) in r.iter().enumerate() {
                    col_w[c] = col_w[c].max(cell.width);
                }
            }
            let col_gap = em * 0.45;
            let row_gap = em * 0.30;
            let total_cell_w: f32 = col_w.iter().sum::<f32>() + col_gap * ncols.saturating_sub(1) as f32;
            let mut row_h = Vec::with_capacity(laid.len());
            for r in &laid {
                let asc = r.iter().map(|c| c.ascent).fold(em * 0.5, f32::max);
                let desc = r.iter().map(|c| c.descent).fold(em * 0.15, f32::max);
                row_h.push((asc, desc));
            }
            let total_h: f32 = row_h.iter().map(|(a, d)| a + d).sum::<f32>() + row_gap * laid.len().saturating_sub(1) as f32;
            let top_y = -total_h * 0.5 - em * 0.26;
            let bot_y = top_y + total_h;
            let (ld, rd) = match kind {
                MatrixKind::Plain => ("", ""),
                MatrixKind::Paren => ("(", ")"),
                MatrixKind::Bracket => ("[", "]"),
                MatrixKind::Brace => ("{", "}"),
                MatrixKind::Vert => ("|", "|"),
                MatrixKind::Cases => ("{", ""),
            };
            let mut items = Vec::new();
            let mut x0 = 0.0f32;
            if !ld.is_empty() {
                let d = draw_scaled_delim(ld, top_y, bot_y, em);
                items.extend(d.items);
                x0 += d.width + em * 0.08;
            }
            let mut cur_top = top_y;
            for (r_idx, r) in laid.drain(..).enumerate() {
                let (asc, desc) = row_h[r_idx];
                let base_y = cur_top + asc;
                let mut cx = x0;
                for (c_idx, cell) in r.into_iter().enumerate() {
                    let dx = cx + (col_w[c_idx] - cell.width) * 0.5;
                    for op in cell.items {
                        items.push(shift_op(&op, dx, base_y));
                    }
                    cx += col_w[c_idx] + col_gap;
                }
                cur_top += asc + desc + row_gap;
            }
            let mut end_x = x0 + total_cell_w;
            if !rd.is_empty() {
                end_x += em * 0.08;
                let d = draw_scaled_delim(rd, top_y, bot_y, em);
                for op in d.items {
                    items.push(shift_op(&op, end_x, 0.0));
                }
                end_x += d.width;
            }
            BoxLayout { width: end_x, ascent: -top_y + em * 0.06, descent: bot_y + em * 0.06, items }
        }
    }
}

fn draw_scaled_delim(delim: &str, top_y: f32, bot_y: f32, em: f32) -> BoxLayout {
    let sw = (em * 0.065).max(0.85);
    let h = (bot_y - top_y).max(em);
    let mid_y = (top_y + bot_y) * 0.5;
    let mut ops = Vec::new();
    let w = match delim {
        "(" => {
            let w = (em * 0.36).max(h * 0.14);
            ops.push(DrawOp::StrokePath {
                d: format!("M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}", w * 0.85, top_y, w * 0.05, top_y + h * 0.25, w * 0.05, bot_y - h * 0.25, w * 0.85, bot_y),
                width: sw,
            });
            w
        }
        ")" => {
            let w = (em * 0.36).max(h * 0.14);
            ops.push(DrawOp::StrokePath {
                d: format!("M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}", w * 0.15, top_y, w * 0.95, top_y + h * 0.25, w * 0.95, bot_y - h * 0.25, w * 0.15, bot_y),
                width: sw,
            });
            w
        }
        "[" => {
            let w = em * 0.32;
            ops.push(DrawOp::StrokePath {
                d: format!("M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}", w * 0.85, top_y, w * 0.20, top_y, w * 0.20, bot_y, w * 0.85, bot_y),
                width: sw,
            });
            w
        }
        "]" => {
            let w = em * 0.32;
            ops.push(DrawOp::StrokePath {
                d: format!("M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}", w * 0.15, top_y, w * 0.80, top_y, w * 0.80, bot_y, w * 0.15, bot_y),
                width: sw,
            });
            w
        }
        "{" => {
            let w = em * 0.40;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                    w * 0.85, top_y, w * 0.20, top_y, w * 0.55, mid_y, w * 0.10, mid_y,
                    w * 0.55, mid_y, w * 0.20, bot_y, w * 0.85, bot_y
                ),
                width: sw,
            });
            w
        }
        "}" => {
            let w = em * 0.40;
            ops.push(DrawOp::StrokePath {
                d: format!(
                    "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
                    w * 0.15, top_y, w * 0.80, top_y, w * 0.45, mid_y, w * 0.90, mid_y,
                    w * 0.45, mid_y, w * 0.80, bot_y, w * 0.15, bot_y
                ),
                width: sw,
            });
            w
        }
        "|" => {
            let w = em * 0.24;
            ops.push(DrawOp::Line { x1: w * 0.5, y1: top_y, x2: w * 0.5, y2: bot_y, width: sw });
            w
        }
        _ => em * 0.24,
    };
    BoxLayout { width: w, ascent: -top_y, descent: bot_y, items: ops }
}

/// Compile a LaTeX math expression into a standalone vector SVG (no `<text>` elements, safe for `resvg`).
pub fn latex_to_svg(expr: &str, color_hex: &str, em_px: f32) -> Result<RenderedLatexSvg, String> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err("LaTeX expression is empty".to_string());
    }
    static FACE: OnceLock<Option<ttf_parser::Face<'static>>> = OnceLock::new();
    let face = FACE.get_or_init(sans_face).as_ref();

    let mut parser = Parser { tokens: tokenize(trimmed), pos: 0, depth: 0 };
    let root = parser.parse_sequence(false, false)?;
    let em = em_px.clamp(12.0, 200.0);
    let boxed = layout_node(face, &root, em);
    let pad = (em * 0.28).max(4.0);
    let w = (boxed.width + pad * 2.0).max(16.0);
    let h = (boxed.ascent + boxed.descent + pad * 2.0).max(16.0);
    let baseline_y = pad + boxed.ascent;
    let ox = pad;

    let mut svg = String::with_capacity(512);
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w:.2}" height="{h:.2}" viewBox="0 0 {w:.2} {h:.2}">"#
    );
    for op in &boxed.items {
        match shift_op(op, ox, baseline_y) {
            DrawOp::FillPath(d) => {
                let _ = writeln!(svg, r#"  <path d="{d}" fill="{color_hex}"/>"#);
            }
            DrawOp::StrokePath { d, width } => {
                let _ = writeln!(
                    svg,
                    r#"  <path d="{d}" fill="none" stroke="{color_hex}" stroke-width="{width:.2}" stroke-linecap="round" stroke-linejoin="round"/>"#
                );
            }
            DrawOp::Line { x1, y1, x2, y2, width } => {
                let _ = writeln!(
                    svg,
                    r#"  <line x1="{x1:.2}" y1="{y1:.2}" x2="{x2:.2}" y2="{y2:.2}" stroke="{color_hex}" stroke-width="{width:.2}" stroke-linecap="round"/>"#
                );
            }
        }
    }
    svg.push_str("</svg>");
    Ok(RenderedLatexSvg { svg, width_px: w, height_px: h })
}

/// Render a LaTeX math expression into transparent RGBA PNG bytes plus `(width_px, height_px)`.
pub fn rasterize_latex_to_png(
    expr: &str,
    color: RgbaColor,
    scale: f32,
) -> Result<(Vec<u8>, u32, u32), String> {
    let hex = format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b);
    let rendered = latex_to_svg(expr, &hex, 42.0 * scale.clamp(0.5, 4.0))?;
    let tree = resvg::usvg::Tree::from_str(&rendered.svg, &resvg::usvg::Options::default())
        .map_err(|e| format!("SVG parse error: {e}"))?;
    let w = (rendered.width_px.ceil() as u32).clamp(16, 2048);
    let h = (rendered.height_px.ceil() as u32).clamp(16, 2048);
    let mut pm = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| "Failed to allocate raster pixmap".to_string())?;
    let t = resvg::tiny_skia::Transform::from_scale(
        w as f32 / tree.size().width().max(1.0),
        h as f32 / tree.size().height().max(1.0),
    );
    resvg::render(&tree, t, &mut pm.as_mut());

    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for p in pm.pixels() {
        let a = p.alpha();
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(&[p.red(), p.green(), p.blue(), 255]);
        } else {
            let inv = 255.0 / a as f32;
            rgba.push((p.red() as f32 * inv).min(255.0) as u8);
            rgba.push((p.green() as f32 * inv).min(255.0) as u8);
            rgba.push((p.blue() as f32 * inv).min(255.0) as u8);
            rgba.push(a);
        }
    }
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&rgba, w, h, image::ExtendedColorType::Rgba8)
        .map_err(|e| e.to_string())?;
    Ok((png, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_fraction_radical_greek_matrix_and_rasterizes_png() {
        let svg = latex_to_svg(r"\frac{-b \pm \sqrt{b^2 - 4ac}}{2a}", "#111827", 36.0)
            .expect("quadratic formula SVG");
        assert!(svg.svg.contains("<svg"));
        assert!(svg.svg.contains("<path"));
        assert!(svg.svg.contains("<line"));
        assert!(svg.width_px > svg.height_px);

        let sum_svg = latex_to_svg(r"\sum_{i=1}^{n} \alpha_i^2 = \begin{pmatrix} 1 & 2 \\ 3 & 4 \end{pmatrix}", "#000000", 32.0)
            .expect("matrix/sum SVG");
        assert!(sum_svg.svg.contains("<path"));

        let (png, w, h) = rasterize_latex_to_png(r"\int_0^\pi \sin(x)\,dx = 2", RgbaColor::rgb(20, 20, 20), 1.0)
            .expect("rasterize PNG");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(w >= 32 && h >= 16);
    }

    #[test]
    fn rejects_empty_input() {
        assert!(latex_to_svg("   ", "#000000", 32.0).is_err());
    }
}
