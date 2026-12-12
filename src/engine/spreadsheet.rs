//! Lightweight Anql-inspired memoized O(cells) spreadsheet formula engine for NoteSys tables.
//!
//! Evaluates `=expr` cells with dependency memoization, cycle detection (`#CYCLE!`),
//! syntax/domain error markers (`#ERR!`), cell references (`A1`, `B12`, `AA3`),
//! rectangular ranges (`A1:C10`), and Excel/Anql functions (`SUM`, `AVG`/`AVERAGE`,
//! `MIN`, `MAX`, `COUNT`, `ROUND`, `ABS`, `SQRT`, `IF`).

#[derive(Clone, Debug, PartialEq)]
enum CellVal {
    Num(f64),
    Bool(bool),
    Text(String),
    Err(&'static str),
}

#[derive(Clone, Debug)]
enum CellState {
    Visiting,
    Done(CellVal),
}

/// Result of evaluating all cells in a string table.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetEval {
    /// Display strings aligned with input `rows`.
    pub values: Vec<Vec<String>>,
    /// Numeric value per cell when computable (either parsed literal or numeric formula result).
    pub numeric: Vec<Vec<Option<f64>>>,
}

/// Evaluate every cell in `rows` with O(cells) memoization and cycle protection.
pub fn evaluate_table(rows: &[Vec<String>]) -> SheetEval {
    let n_rows = rows.len();
    let n_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut cache: Vec<Vec<Option<CellState>>> = vec![vec![None; n_cols]; n_rows];
    let mut values = Vec::with_capacity(n_rows);
    let mut numeric = Vec::with_capacity(n_rows);

    for (r, row) in rows.iter().enumerate() {
        let mut out_row = Vec::with_capacity(row.len());
        let mut num_row = Vec::with_capacity(row.len());
        for (c, raw) in row.iter().enumerate() {
            let trimmed = raw.trim();
            if trimmed.starts_with('=') {
                let val = eval_cell(rows, r, c, &mut cache);
                let num = match &val {
                    CellVal::Num(v) if v.is_finite() => Some(*v),
                    CellVal::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
                    _ => None,
                };
                out_row.push(format_val(&val));
                num_row.push(num);
            } else {
                out_row.push(raw.clone());
                num_row.push(parse_numeric_literal(trimmed));
            }
        }
        values.push(out_row);
        numeric.push(num_row);
    }

    SheetEval { values, numeric }
}

fn format_val(v: &CellVal) -> String {
    match v {
        CellVal::Num(n) => format_num(*n),
        CellVal::Bool(b) => if *b { "TRUE".into() } else { "FALSE".into() },
        CellVal::Text(s) => s.clone(),
        CellVal::Err(e) => (*e).into(),
    }
}

pub(crate) fn format_num(n: f64) -> String {
    if !n.is_finite() {
        return "#ERR!".into();
    }
    let rounded = n.round();
    if (n - rounded).abs() < 1e-9 && rounded.abs() < 1e12 {
        return format!("{}", rounded as i64);
    }
    let s = format!("{n:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_owned() }
}

pub(crate) fn parse_numeric_literal(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    let (is_pct, body) = if let Some(stripped) = t.strip_suffix('%') {
        (true, stripped.trim())
    } else {
        (false, t)
    };
    let body = body
        .strip_prefix('$')
        .or_else(|| body.strip_prefix('€'))
        .unwrap_or(body)
        .trim();
    if body.is_empty() {
        return None;
    }
    let cleaned: String = body.chars().filter(|&ch| ch != ',').collect();
    let v = cleaned.parse::<f64>().ok()?;
    if !v.is_finite() {
        return None;
    }
    Some(if is_pct { v / 100.0 } else { v })
}

fn eval_cell(
    rows: &[Vec<String>],
    r: usize,
    c: usize,
    cache: &mut [Vec<Option<CellState>>],
) -> CellVal {
    if r >= cache.len() || c >= cache[r].len() {
        return CellVal::Num(0.0);
    }
    match &cache[r][c] {
        Some(CellState::Done(v)) => return v.clone(),
        Some(CellState::Visiting) => return CellVal::Err("#CYCLE!"),
        None => {}
    }
    let raw = rows
        .get(r)
        .and_then(|row| row.get(c))
        .map(String::as_str)
        .unwrap_or("")
        .trim();

    let Some(expr) = raw.strip_prefix('=') else {
        let val = if let Some(n) = parse_numeric_literal(raw) {
            CellVal::Num(n)
        } else if raw.is_empty() {
            CellVal::Num(0.0)
        } else {
            CellVal::Text(raw.to_owned())
        };
        cache[r][c] = Some(CellState::Done(val.clone()));
        return val;
    };

    cache[r][c] = Some(CellState::Visiting);
    let mut parser = Parser::new(expr, rows, cache);
    let val = parser.eval_full();
    cache[r][c] = Some(CellState::Done(val.clone()));
    val
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    LParen,
    RParen,
    Comma,
    Colon,
    Plus,
    Minus,
    Star,
    Slash,
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
}

fn tokenize(input: &str) -> Result<Vec<Tok>, &'static str> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'(' => { out.push(Tok::LParen); i += 1; }
            b')' => { out.push(Tok::RParen); i += 1; }
            b',' => { out.push(Tok::Comma); i += 1; }
            b':' => { out.push(Tok::Colon); i += 1; }
            b'+' => { out.push(Tok::Plus); i += 1; }
            b'-' => { out.push(Tok::Minus); i += 1; }
            b'*' => { out.push(Tok::Star); i += 1; }
            b'/' => { out.push(Tok::Slash); i += 1; }
            b'=' => {
                if bytes.get(i + 1) == Some(&b'=') { i += 2; } else { i += 1; }
                out.push(Tok::Eq);
            }
            b'!' if bytes.get(i + 1) == Some(&b'=') => {
                out.push(Tok::Neq);
                i += 2;
            }
            b'<' => {
                if bytes.get(i + 1) == Some(&b'=') { out.push(Tok::Le); i += 2; }
                else if bytes.get(i + 1) == Some(&b'>') { out.push(Tok::Neq); i += 2; }
                else { out.push(Tok::Lt); i += 1; }
            }
            b'>' => {
                if bytes.get(i + 1) == Some(&b'=') { out.push(Tok::Ge); i += 2; }
                else { out.push(Tok::Gt); i += 1; }
            }
            b'"' => {
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                if i >= bytes.len() {
                    return Err("#ERR!");
                }
                let s = std::str::from_utf8(&bytes[start..i]).map_err(|_| "#ERR!")?;
                out.push(Tok::Str(s.to_owned()));
                i += 1;
            }
            b'0'..=b'9' | b'.' => {
                let start = i;
                let mut seen_dot = b == b'.';
                i += 1;
                while i < bytes.len() {
                    let ch = bytes[i];
                    if ch.is_ascii_digit() {
                        i += 1;
                    } else if ch == b'.' && !seen_dot {
                        seen_dot = true;
                        i += 1;
                    } else {
                        break;
                    }
                }
                let slice = std::str::from_utf8(&bytes[start..i]).map_err(|_| "#ERR!")?;
                let num = slice.parse::<f64>().map_err(|_| "#ERR!")?;
                out.push(Tok::Num(num));
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = i;
                i += 1;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = std::str::from_utf8(&bytes[start..i]).map_err(|_| "#ERR!")?;
                out.push(Tok::Ident(ident.to_owned()));
            }
            _ => return Err("#ERR!"),
        }
    }
    Ok(out)
}

fn parse_cell_ref(s: &str) -> Option<(usize, usize)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        i += 1;
    }
    if i == 0 || i == bytes.len() {
        return None;
    }
    let col_part = &bytes[..i];
    let row_part = std::str::from_utf8(&bytes[i..]).ok()?;
    if !row_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let row_num: usize = row_part.parse().ok()?;
    if row_num == 0 {
        return None;
    }
    let mut col_num: usize = 0;
    for &b in col_part {
        let up = b.to_ascii_uppercase();
        if !up.is_ascii_uppercase() {
            return None;
        }
        col_num = col_num.checked_mul(26)?.checked_add((up - b'A') as usize + 1)?;
    }
    Some((row_num - 1, col_num - 1))
}

struct Parser<'a> {
    toks: Vec<Tok>,
    pos: usize,
    rows: &'a [Vec<String>],
    cache: &'a mut [Vec<Option<CellState>>],
    lex_err: Option<&'static str>,
}

impl<'a> Parser<'a> {
    fn new(expr: &str, rows: &'a [Vec<String>], cache: &'a mut [Vec<Option<CellState>>]) -> Self {
        match tokenize(expr) {
            Ok(toks) => Self { toks, pos: 0, rows, cache, lex_err: None },
            Err(e) => Self { toks: Vec::new(), pos: 0, rows, cache, lex_err: Some(e) },
        }
    }

    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eval_full(&mut self) -> CellVal {
        if let Some(e) = self.lex_err {
            return CellVal::Err(e);
        }
        if self.toks.is_empty() {
            return CellVal::Text(String::new());
        }
        let val = self.parse_cmp();
        if let CellVal::Err(_) = val {
            return val;
        }
        if self.pos != self.toks.len() {
            return CellVal::Err("#ERR!");
        }
        val
    }

    fn parse_cmp(&mut self) -> CellVal {
        let left = self.parse_add();
        if let CellVal::Err(_) = left {
            return left;
        }
        let op = match self.peek() {
            Some(Tok::Eq | Tok::Neq | Tok::Lt | Tok::Le | Tok::Gt | Tok::Ge) => {
                let t = self.toks[self.pos].clone();
                self.pos += 1;
                t
            }
            _ => return left,
        };
        let right = self.parse_add();
        if let CellVal::Err(_) = right {
            return right;
        }
        match compare_vals(&left, &right, &op) {
            Ok(b) => CellVal::Bool(b),
            Err(e) => CellVal::Err(e),
        }
    }

    fn parse_add(&mut self) -> CellVal {
        let mut left = self.parse_mul();
        loop {
            if let CellVal::Err(_) = left {
                return left;
            }
            let is_plus = match self.peek() {
                Some(Tok::Plus) => true,
                Some(Tok::Minus) => false,
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_mul();
            if let CellVal::Err(_) = right {
                return right;
            }
            match (as_num(&left), as_num(&right)) {
                (Ok(a), Ok(b)) => {
                    let res = if is_plus { a + b } else { a - b };
                    left = if res.is_finite() { CellVal::Num(res) } else { CellVal::Err("#ERR!") };
                }
                _ => return CellVal::Err("#ERR!"),
            }
        }
        left
    }

    fn parse_mul(&mut self) -> CellVal {
        let mut left = self.parse_unary();
        loop {
            if let CellVal::Err(_) = left {
                return left;
            }
            let is_mul = match self.peek() {
                Some(Tok::Star) => true,
                Some(Tok::Slash) => false,
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_unary();
            if let CellVal::Err(_) = right {
                return right;
            }
            match (as_num(&left), as_num(&right)) {
                (Ok(a), Ok(b)) => {
                    if !is_mul && b.abs() < 1e-15 {
                        return CellVal::Err("#ERR!");
                    }
                    let res = if is_mul { a * b } else { a / b };
                    left = if res.is_finite() { CellVal::Num(res) } else { CellVal::Err("#ERR!") };
                }
                _ => return CellVal::Err("#ERR!"),
            }
        }
        left
    }

    fn parse_unary(&mut self) -> CellVal {
        match self.peek() {
            Some(Tok::Minus) => {
                self.pos += 1;
                let v = self.parse_unary();
                match v {
                    CellVal::Err(_) => v,
                    _ => match as_num(&v) {
                        Ok(n) => CellVal::Num(-n),
                        Err(e) => CellVal::Err(e),
                    },
                }
            }
            Some(Tok::Plus) => {
                self.pos += 1;
                self.parse_unary()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> CellVal {
        match self.toks.get(self.pos).cloned() {
            Some(Tok::Num(n)) => {
                self.pos += 1;
                CellVal::Num(n)
            }
            Some(Tok::Str(s)) => {
                self.pos += 1;
                CellVal::Text(s)
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let inner = self.parse_cmp();
                if self.peek() != Some(&Tok::RParen) {
                    return if matches!(inner, CellVal::Err(_)) { inner } else { CellVal::Err("#ERR!") };
                }
                self.pos += 1;
                inner
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                if self.peek() == Some(&Tok::LParen) {
                    self.eval_func(&name)
                } else if name.eq_ignore_ascii_case("true") {
                    CellVal::Bool(true)
                } else if name.eq_ignore_ascii_case("false") {
                    CellVal::Bool(false)
                } else if let Some((r, c)) = parse_cell_ref(&name) {
                    eval_cell(self.rows, r, c, self.cache)
                } else {
                    CellVal::Err("#ERR!")
                }
            }
            _ => CellVal::Err("#ERR!"),
        }
    }

    fn eval_func(&mut self, name: &str) -> CellVal {
        self.pos += 1; // consume '('
        let upper = name.to_ascii_uppercase();
        if upper == "IF" {
            let cond = self.parse_cmp();
            if self.peek() != Some(&Tok::Comma) {
                return if matches!(cond, CellVal::Err(_)) { cond } else { CellVal::Err("#ERR!") };
            }
            self.pos += 1;
            let then_v = self.parse_cmp();
            if self.peek() != Some(&Tok::Comma) {
                return if matches!(then_v, CellVal::Err(_)) { then_v } else { CellVal::Err("#ERR!") };
            }
            self.pos += 1;
            let else_v = self.parse_cmp();
            if self.peek() != Some(&Tok::RParen) {
                return if matches!(else_v, CellVal::Err(_)) { else_v } else { CellVal::Err("#ERR!") };
            }
            self.pos += 1;
            if let CellVal::Err(_) = cond {
                return cond;
            }
            return if is_truthy(&cond) { then_v } else { else_v };
        }

        // Collect arguments (supporting ranges A1:B5 inside aggregation functions)
        let mut items: Vec<CellVal> = Vec::new();
        if self.peek() != Some(&Tok::RParen) {
            loop {
                if let (Some(Tok::Ident(a)), Some(Tok::Colon), Some(Tok::Ident(b))) = (
                    self.toks.get(self.pos).cloned(),
                    self.toks.get(self.pos + 1).cloned(),
                    self.toks.get(self.pos + 2).cloned(),
                ) && let (Some((r0, c0)), Some((r1, c1))) = (parse_cell_ref(&a), parse_cell_ref(&b))
                {
                    self.pos += 3;
                    let (ra, rb) = (r0.min(r1), r0.max(r1));
                    let (ca, cb) = (c0.min(c1), c0.max(c1));
                    for r in ra..=rb {
                        for c in ca..=cb {
                            let raw = self.rows.get(r).and_then(|row| row.get(c)).map(String::as_str).unwrap_or("").trim();
                            if raw.is_empty() {
                                continue;
                            }
                            let cv = eval_cell(self.rows, r, c, self.cache);
                            if let CellVal::Err(_) = cv {
                                return cv;
                            }
                            items.push(cv);
                        }
                    }
                } else {
                    let arg = self.parse_cmp();
                    if let CellVal::Err(_) = arg {
                        return arg;
                    }
                    items.push(arg);
                }

                match self.peek() {
                    Some(Tok::Comma) => { self.pos += 1; }
                    Some(Tok::RParen) => break,
                    _ => return CellVal::Err("#ERR!"),
                }
            }
        }
        if self.peek() != Some(&Tok::RParen) {
            return CellVal::Err("#ERR!");
        }
        self.pos += 1;

        match upper.as_str() {
            "SUM" => {
                let mut sum = 0.0;
                for v in &items {
                    if let Some(n) = opt_num(v) {
                        sum += n;
                    }
                }
                CellVal::Num(sum)
            }
            "AVG" | "AVERAGE" => {
                let mut sum = 0.0;
                let mut cnt = 0usize;
                for v in &items {
                    if let Some(n) = opt_num(v) {
                        sum += n;
                        cnt += 1;
                    }
                }
                if cnt == 0 { CellVal::Num(0.0) } else { CellVal::Num(sum / cnt as f64) }
            }
            "MIN" => {
                let mut best: Option<f64> = None;
                for v in &items {
                    if let Some(n) = opt_num(v) {
                        best = Some(best.map_or(n, |cur| cur.min(n)));
                    }
                }
                CellVal::Num(best.unwrap_or(0.0))
            }
            "MAX" => {
                let mut best: Option<f64> = None;
                for v in &items {
                    if let Some(n) = opt_num(v) {
                        best = Some(best.map_or(n, |cur| cur.max(n)));
                    }
                }
                CellVal::Num(best.unwrap_or(0.0))
            }
            "COUNT" => {
                let cnt = items.iter().filter(|v| opt_num(v).is_some()).count();
                CellVal::Num(cnt as f64)
            }
            "ABS" => {
                let Some(first) = items.first() else { return CellVal::Err("#ERR!"); };
                match as_num(first) {
                    Ok(n) if items.len() == 1 => CellVal::Num(n.abs()),
                    _ => CellVal::Err("#ERR!"),
                }
            }
            "SQRT" => {
                let Some(first) = items.first() else { return CellVal::Err("#ERR!"); };
                match as_num(first) {
                    Ok(n) if items.len() == 1 && n >= 0.0 => CellVal::Num(n.sqrt()),
                    _ => CellVal::Err("#ERR!"),
                }
            }
            "ROUND" => {
                let Some(first) = items.first() else { return CellVal::Err("#ERR!"); };
                if items.len() > 2 {
                    return CellVal::Err("#ERR!");
                }
                let digits = match items.get(1) {
                    Some(d) => match as_num(d) {
                        Ok(v) => v.round().clamp(-6.0, 9.0) as i32,
                        Err(e) => return CellVal::Err(e),
                    },
                    None => 0,
                };
                match as_num(first) {
                    Ok(n) => {
                        let factor = 10_f64.powi(digits);
                        let res = (n * factor).round() / factor;
                        if res.is_finite() { CellVal::Num(res) } else { CellVal::Err("#ERR!") }
                    }
                    Err(e) => CellVal::Err(e),
                }
            }
            _ => CellVal::Err("#ERR!"),
        }
    }
}

fn opt_num(v: &CellVal) -> Option<f64> {
    match v {
        CellVal::Num(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

fn as_num(v: &CellVal) -> Result<f64, &'static str> {
    match v {
        CellVal::Num(n) if n.is_finite() => Ok(*n),
        CellVal::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        CellVal::Text(s) => parse_numeric_literal(s).ok_or("#ERR!"),
        CellVal::Err(e) => Err(e),
        CellVal::Num(_) => Err("#ERR!"),
    }
}

fn is_truthy(v: &CellVal) -> bool {
    match v {
        CellVal::Bool(b) => *b,
        CellVal::Num(n) => n.abs() > 1e-12,
        CellVal::Text(s) => !s.is_empty(),
        CellVal::Err(_) => false,
    }
}

fn compare_vals(a: &CellVal, b: &CellVal, op: &Tok) -> Result<bool, &'static str> {
    if let (Ok(na), Ok(nb)) = (as_num(a), as_num(b)) {
        return Ok(match op {
            Tok::Eq => (na - nb).abs() < 1e-9,
            Tok::Neq => (na - nb).abs() >= 1e-9,
            Tok::Lt => na < nb,
            Tok::Le => na <= nb,
            Tok::Gt => na > nb,
            Tok::Ge => na >= nb,
            _ => return Err("#ERR!"),
        });
    }
    let sa = format_val(a);
    let sb = format_val(b);
    Ok(match op {
        Tok::Eq => sa == sb,
        Tok::Neq => sa != sb,
        Tok::Lt => sa < sb,
        Tok::Le => sa <= sb,
        Tok::Gt => sa > sb,
        Tok::Ge => sa >= sb,
        _ => return Err("#ERR!"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_chained_formulas_and_ranges() {
        let rows = vec![
            vec!["10".into(), "=A1*2".into(), "=SUM(A1:B1)".into()],
            vec!["25".into(), "=AVG(A1:A2)".into(), "=IF(B2>15, \"High\", \"Low\")".into()],
        ];
        let eval = evaluate_table(&rows);
        assert_eq!(eval.values[0], vec!["10", "20", "30"]);
        assert_eq!(eval.numeric[0], vec![Some(10.0), Some(20.0), Some(30.0)]);
        assert_eq!(eval.values[1], vec!["25", "17.5", "High"]);
    }

    #[test]
    fn detects_cycles_and_errors_without_panicking() {
        let rows = vec![
            vec!["=B1".into(), "=A1".into(), "=10/0".into(), "=SQRT(-4)".into()],
        ];
        let eval = evaluate_table(&rows);
        assert_eq!(eval.values[0][0], "#CYCLE!");
        assert_eq!(eval.values[0][1], "#CYCLE!");
        assert_eq!(eval.values[0][2], "#ERR!");
        assert_eq!(eval.values[0][3], "#ERR!");
    }

    #[test]
    fn math_functions_and_currency_literals() {
        let rows = vec![
            vec!["$1,200".into(), "400".into(), "50%".into()],
            vec!["=MIN(A1:B1)".into(), "=MAX(A1:B1)".into(), "=COUNT(A1:C1)".into()],
            vec!["=ROUND(SQRT(2), 3)".into(), "=ABS(-42.5)".into(), "=A1*C1".into()],
        ];
        let eval = evaluate_table(&rows);
        assert_eq!(eval.values[1], vec!["400", "1200", "3"]);
        assert_eq!(eval.values[2], vec!["1.414", "42.5", "600"]);
    }
}
