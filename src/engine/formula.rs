//! A typed, local database expression evaluator shared by databases and vault views.

use std::cmp::Ordering;
use std::sync::LazyLock;

use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use regex::Regex;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Empty,
    Bool(bool),
    Number(f64),
    Text(String),
    Link(String, String),
    Styled(Box<Value>, Vec<String>),
    List(Vec<Value>),
    Date(NaiveDate),
    DateRange(NaiveDate, NaiveDate),
    Instant(DateTime<Utc>),
    TimeRange(DateTime<Utc>, DateTime<Utc>),
}

impl Value {
    pub fn display(&self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Bool(value) => value.to_string(),
            Self::Number(value) => value.to_string(),
            Self::Text(value) | Self::Link(value, _) => value.clone(),
            Self::Styled(value, _) => value.display(),
            Self::List(values) => values.iter().map(Self::display).collect::<Vec<_>>().join(", "),
            Self::Date(date) => date.to_string(),
            Self::DateRange(start, end) => format!("{start} → {end}"),
            Self::Instant(value) => value.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true),
            Self::TimeRange(start, end) => format!("{} → {}", start.to_rfc3339(), end.to_rfc3339()),
        }
    }

    fn number(&self) -> Result<f64, String> {
        match self {
            Self::Number(value) => Ok(*value),
            Self::Bool(value) => Ok(f64::from(*value)),
            Self::Text(text) => text.parse::<f64>().ok().filter(|value| value.is_finite()).ok_or_else(|| "Expected a number".into()),
            Self::Empty => Ok(0.0),
            _ => Err("Expected a number".into()),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Self::Empty => false,
            Self::Bool(value) => *value,
            Self::Number(value) => *value != 0.0,
            Self::Text(value) | Self::Link(value, _) => !value.is_empty(),
            Self::Styled(value, _) => value.truthy(),
            Self::List(value) => !value.is_empty(),
            Self::Date(_) | Self::DateRange(..) | Self::Instant(_) | Self::TimeRange(..) => true,
        }
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Date(a), Self::Date(b)) => a.cmp(b),
            (Self::Instant(a), Self::Instant(b)) => a.cmp(b),
            (Self::Bool(a), Self::Bool(b)) => a.cmp(b),
            _ => self.display().cmp(&other.display()),
        }
    }

    fn date(&self) -> Result<NaiveDate, String> {
        match self {
            Self::Date(date) => return Ok(*date),
            Self::Instant(value) => return Ok(value.date_naive()),
            _ => {}
        }
        NaiveDate::parse_from_str(&self.display(), "%Y-%m-%d").map_err(|_| "Expected a date in YYYY-MM-DD format".into())
    }
    pub fn parse_date(text: &str) -> Option<Self> {
        DateTime::parse_from_rfc3339(text).or_else(|_| DateTime::parse_from_str(text, "%Y-%m-%dT%H:%M%#z"))
            .ok().map(|date| Self::Instant(date.to_utc()))
            .or_else(|| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok().map(Self::Date))
    }

    fn datetime(&self) -> Result<DateTime<Utc>, String> {
        match self {
            Self::Instant(value) => Ok(*value),
            Self::Text(text) => Self::parse_date(text).ok_or("Expected an ISO date or timestamp")?.datetime(),
            _ => self.date()?.and_hms_opt(0, 0, 0).map(|date| date.and_utc()).ok_or_else(|| "Date is out of range".into()),
        }
    }

}

#[derive(Debug)]
enum Node {
    Literal(Value),
    Identifier(String),
    List(Vec<Self>),
    Call(String, Vec<Self>),
    Unary(String, Box<Self>),
    Binary(String, Box<Self>, Box<Self>),
}

pub struct Formula(Node);

static TOKEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r#"[0-9]+(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?|\.[0-9]+|[\p{L}_][\p{L}\p{N}_]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|==|!=|>=|<=|&&|\|\||[+*/%^\-<>=!.,()\[\]]"#,
).expect("valid formula lexer"));

impl Formula {
    pub fn parse(source: &str) -> Result<Self, String> {
        if source.len() > 8192 { return Err("Formula is too long".into()); }
        let mut tokens = Vec::new();
        let mut source = source.trim_start();
        while !source.is_empty() {
            let token = TOKEN.find(source).filter(|token| token.start() == 0)
                .ok_or_else(|| format!("Unexpected character '{}'", source.chars().next().unwrap_or_default()))?;
            tokens.push(token.as_str());
            if tokens.len() > 256 { return Err("Formula has too many terms".into()); }
            source = source[token.end()..].trim_start();
        }
        let mut parser = Parser { tokens: &tokens };
        let result = parser.expression(0, 0)?;
        if !parser.tokens.is_empty() { return Err("Unexpected token after expression".into()); }
        Ok(Self(result))
    }

    pub fn evaluate(&self, property: &dyn Fn(&str) -> Option<Value>) -> Result<Value, String> {
        let mut budget = 16000;
        eval(&self.0, property, &mut budget)
    }
}

struct Parser<'a> {
    tokens: &'a [&'a str],
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &'a str { self.tokens.first().copied().unwrap_or("") }
    fn next(&mut self) -> &'a str {
        let next = self.peek();
        if !next.is_empty() { self.tokens = &self.tokens[1..]; }
        next
    }

    fn expect(&mut self, token: &str) -> Result<(), String> {
        if self.next() == token { Ok(()) } else { Err(format!("Expected {token}")) }
    }

    fn args(&mut self, closer: &str, depth: usize) -> Result<Vec<Node>, String> {
        let mut terms = Vec::new();
        if self.peek() != closer {
            loop {
                terms.push(self.expression(0, depth + 1)?);
                if self.peek() != "," { break; }
                self.next();
            }
        }
        self.expect(closer)?;
        Ok(terms)
    }

    fn expression(&mut self, precedence: u8, depth: usize) -> Result<Node, String> {
        if depth >= 48 { return Err("Formula is nested too deeply".into()); }
        let token = self.next();
        let mut left = match token {
            "" => return Err("Expected an expression".into()),
            "!" | "-" | "+" | "not" => Node::Unary(token.into(), Box::new(self.expression(8, depth + 1)?)),
            "(" => {
                let expr = self.expression(0, depth + 1)?;
                self.expect(")")?;
                expr
            }
            "[" => Node::List(self.args("]", depth)?),
            "true" => Node::Literal(Value::Bool(true)),
            "false" => Node::Literal(Value::Bool(false)),
            "null" => Node::Literal(Value::Empty),
            text if text.starts_with(['"', '\'']) => {
                let mut chars = text[1..text.len() - 1].chars();
                let mut decoded = String::new();
                while let Some(ch) = chars.next() {
                    decoded.push(if ch == '\\' {
                        match chars.next() { Some('n') => '\n', Some('t') => '\t', Some(ch) => ch, None => '\\' }
                    } else { ch });
                }
                Node::Literal(Value::Text(decoded))
            }
            number if number.parse::<f64>().is_ok() => Node::Literal(finite(number.parse().unwrap_or_default())?),
            name if ident(name) && self.peek() == "(" => {
                self.next();
                Node::Call(name.into(), self.args(")", depth)?)
            }
            name if ident(name) => Node::Identifier(name.into()),
            _ => return Err(format!("Unexpected token {token}")),
        };
        loop {
            let operator = self.peek();
            if operator == "." {
                self.next();
                let member = self.next();
                if !ident(member) { return Err("Expected a property or function name".into()); }
                if self.peek() == "(" {
                    self.next();
                    let mut arguments = vec![left];
                    arguments.extend(self.args(")", depth)?);
                    left = Node::Call(member.into(), arguments);
                } else if let Node::Identifier(name) = &mut left {
                    name.push('.');
                    name.push_str(member);
                } else {
                    return Err("Expected a qualified property".into());
                }
                continue;
            }
            let priority = match operator {
                "or" | "||" => 1,
                "and" | "&&" => 2,
                "==" | "=" | "!=" => 3,
                ">" | ">=" | "<" | "<=" => 4,
                "+" | "-" => 5,
                "*" | "/" | "%" => 6,
                "^" => 7,
                _ => break,
            };
            if priority < precedence { break; }
            self.next();
            let right = self.expression(priority + u8::from(operator != "^"), depth + 1)?;
            left = Node::Binary(operator.into(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }
}

fn ident(name: &str) -> bool { name.starts_with(|ch: char| ch.is_alphabetic() || ch == '_') }

fn finite(value: f64) -> Result<Value, String> {
    value.is_finite().then_some(Value::Number(value)).ok_or_else(|| "Result is not finite".into())
}

fn eval(node: &Node, property: &dyn Fn(&str) -> Option<Value>, budget: &mut usize) -> Result<Value, String> {
    *budget = budget.checked_sub(1).ok_or("Formula exceeded its operation limit")?;
    Ok(match node {
        Node::Literal(value) => value.clone(),
        Node::Identifier(name) => property(name).unwrap_or(Value::Empty),
        Node::List(terms) => Value::List(terms.iter().map(|node| eval(node, property, budget)).collect::<Result<_, _>>()?),
        Node::Unary(op, term) => {
            let term = eval(term, property, budget)?;
            match op.as_str() {
                "!" | "not" => Value::Bool(!term.truthy()),
                "-" => finite(-term.number()?)?,
                _ => finite(term.number()?)?,
            }
        }
        Node::Binary(op, a, b) => {
            let a = eval(a, property, budget)?;
            match op.as_str() {
                "and" | "&&" => Value::Bool(a.truthy() && eval(b, property, budget)?.truthy()),
                "or" | "||" => Value::Bool(a.truthy() || eval(b, property, budget)?.truthy()),
                op => binary(op, a, eval(b, property, budget)?)?,
            }
        }
        Node::Call(name, args) => {
            match (name.as_str(), args.as_slice()) {
                ("if", [condition, yes, no]) => {
                    let branch = if eval(condition, property, budget)?.truthy() { yes } else { no };
                    eval(branch, property, budget)?
                }
                ("ifs", terms) if terms.len() >= 2 => {
                    let mut cases = terms.chunks_exact(2);
                    for case in cases.by_ref() {
                        if eval(&case[0], property, budget)?.truthy() {
                            return eval(&case[1], property, budget);
                        }
                    }
                    match cases.remainder() {
                        [fallback] => eval(fallback, property, budget)?,
                        _ => Value::Empty,
                    }
                }
                ("and", args) => {
                    for arg in args { if !eval(arg, property, budget)?.truthy() { return Ok(Value::Bool(false)); } }
                    Value::Bool(true)
                }
                ("or", args) => {
                    for arg in args { if eval(arg, property, budget)?.truthy() { return Ok(Value::Bool(true)); } }
                    Value::Bool(false)
                }
                ("let", [Node::Identifier(variable), value, rest]) => {
                    let value = eval(value, property, budget)?;
                    eval(rest, &|key| if key == variable { Some(value.clone()) } else { property(key) }, budget)?
                }
                ("lets", terms) if terms.len() >= 3 && terms.len() % 2 == 1 => {
                    let (last, assignments) = terms.split_last().ok_or("Expected bindings")?;
                    let mut bindings = std::collections::HashMap::new();
                    for pair in assignments.chunks_exact(2) {
                        let Node::Identifier(key) = &pair[0] else { return Err("Expected a variable name".into()) };
                        let value = eval(&pair[1], &|name| bindings.get(name).cloned().or_else(|| property(name)), budget)?;
                        bindings.insert(key.as_str(), value);
                    }
                    eval(last, &|name| bindings.get(name).cloned().or_else(|| property(name)), budget)?
                }
                (name @ ("map" | "filter" | "some" | "every" | "find" | "findIndex"), [items, expression]) => {
                    let Value::List(items) = eval(items, property, budget)? else { return Err("Expected a list".into()) };
                    let mut result = Vec::new();
                    for (index, item) in items.into_iter().enumerate() {
                        let value = eval(expression, &|key| match key {
                            "current" => Some(item.clone()),
                            "index" => Some(Value::Number(index as f64)),
                            _ => property(key),
                        }, budget)?;
                        match name {
                            "map" => result.push(value),
                            "filter" if value.truthy() => result.push(item),
                            "find" if value.truthy() => return Ok(item),
                            "findIndex" if value.truthy() => return Ok(Value::Number(index as f64)),
                            "some" if value.truthy() => return Ok(Value::Bool(true)),
                            "every" if !value.truthy() => return Ok(Value::Bool(false)),
                            _ => {}
                        }
                    }
                    match name { "some" => Value::Bool(false), "every" => Value::Bool(true), "find" => Value::Empty, "findIndex" => Value::Number(-1.0), _ => Value::List(result) }
                }
                ("flatMap", [items, expression]) => {
                    let Value::List(items) = eval(items, property, budget)? else { return Err("Expected a list".into()) };
                    let mut result = Vec::new();
                    for (index, item) in items.into_iter().enumerate() {
                        let value = eval(expression, &|key| match key {
                            "current" => Some(item.clone()),
                            "index" => Some(Value::Number(index as f64)),
                            _ => property(key),
                        }, budget)?;
                        match value {
                            Value::List(values) => result.extend(values),
                            other => result.push(other),
                        }
                        if result.len() > 8192 { return Err("Formula produced too many items".into()); }
                    }
                    Value::List(result)
                }
                ("sort", [items, expression]) => {
                    let Value::List(items) = eval(items, property, budget)? else { return Err("Expected a list".into()) };
                    let mut keyed = Vec::with_capacity(items.len());
                    for (index, item) in items.into_iter().enumerate() {
                        let key_val = eval(expression, &|key| match key {
                            "current" => Some(item.clone()),
                            "index" => Some(Value::Number(index as f64)),
                            _ => property(key),
                        }, budget)?;
                        keyed.push((key_val, item));
                    }
                    keyed.sort_by(|(a, _), (b, _)| a.compare(b));
                    Value::List(keyed.into_iter().map(|(_, item)| item).collect())
                }
                ("reduce", [items, expression, initial]) => {
                    let Value::List(items) = eval(items, property, budget)? else { return Err("Expected a list".into()) };
                    let mut acc = eval(initial, property, budget)?;
                    for (index, item) in items.into_iter().enumerate() {
                        let next_acc = acc.clone();
                        acc = eval(expression, &|key| match key {
                            "accumulator" => Some(next_acc.clone()),
                            "current" => Some(item.clone()),
                            "index" => Some(Value::Number(index as f64)),
                            _ => property(key),
                        }, budget)?;
                    }
                    acc
                }
                ("count", [items, expression]) => {
                    let Value::List(items) = eval(items, property, budget)? else { return Err("Expected a list".into()) };
                    let mut total = 0usize;
                    for (index, item) in items.into_iter().enumerate() {
                        if eval(expression, &|key| match key {
                            "current" => Some(item.clone()),
                            "index" => Some(Value::Number(index as f64)),
                            _ => property(key),
                        }, budget)?.truthy() {
                            total += 1;
                        }
                    }
                    Value::Number(total as f64)
                }
                _ => {
                    let args = args.iter().map(|arg| eval(arg, property, budget)).collect::<Result<Vec<_>, _>>()?;
                    call(name, &args, property)?
                }
            }
        }
    })
}

fn binary(op: &str, a: Value, b: Value) -> Result<Value, String> {
    match op {
        "+" if matches!(a, Value::Text(_) | Value::Link(..) | Value::Styled(..)) || matches!(b, Value::Text(_) | Value::Link(..) | Value::Styled(..)) => Ok(Value::Text(a.display() + &b.display())),
        "+" => finite(a.number()? + b.number()?),
        "-" => finite(a.number()? - b.number()?),
        "*" => finite(a.number()? * b.number()?),
        "/" => finite(a.number()? / b.number()?),
        "%" => finite(a.number()? % b.number()?),
        "^" => finite(a.number()?.powf(b.number()?)),
        _ => {
            let order = a.compare(&b);
            Ok(Value::Bool(match op {
                "==" | "=" => a == b || a.display() == b.display(),
                "!=" => a != b && a.display() != b.display(),
                ">" => order.is_gt(),
                ">=" => order.is_ge(),
                "<" => order.is_lt(),
                "<=" => order.is_le(),
                _ => return Err("Unsupported operator".into()),
            }))
        }
    }
}

fn formula_regex(pattern: &str) -> Result<regex::Regex, String> {
    if pattern.len() > 8192 { return Err("Regex pattern is too long".into()); }
    regex::RegexBuilder::new(pattern).size_limit(256 * 1024)
        .build().map_err(|error| error.to_string())
}

pub(crate) const ROW_ID_CONTEXT: &str = "\0database_row_id";

fn call(name: &str, args: &[Value], property: &dyn Fn(&str) -> Option<Value>) -> Result<Value, String> {
    Ok(match (name, args) {
        ("hasTag" | "hasLink", [_, query]) => {
            let key = if name == "hasTag" { "file.tags" } else { "file.links" };
            let query = query.display();
            Value::Bool(matches!(property(key), Some(Value::List(items)) if items.iter().any(|item| {
                let item = item.display();
                item.trim_start_matches('#').eq_ignore_ascii_case(query.trim_start_matches('#'))
            })))
        }
        ("inFolder", [_, query]) => {
            let path = property("file.folder").unwrap_or(Value::Empty).display();
            let folder = query.display();
            let folder = folder.trim_matches('/');
            Value::Bool(folder.is_empty() || path.eq_ignore_ascii_case(folder)
                || path.to_lowercase().starts_with(&(folder.to_lowercase() + "/")))
        }
        ("prop", [name]) => property(&name.display()).unwrap_or(Value::Empty),
        ("id", []) => property(ROW_ID_CONTEXT).ok_or("id() is available in a database row formula.")?,
        ("pi", []) => Value::Number(std::f64::consts::PI),
        ("e", []) => Value::Number(std::f64::consts::E),
        ("empty", [value]) => Value::Bool(!value.truthy()),
        ("not", [value]) => Value::Bool(!value.truthy()),
        ("link", [label, url]) => Value::Link(label.display(), url.display()),
        ("style", [value, tags @ ..]) => Value::Styled(Box::new(value.clone()), tags.iter().map(Value::display).collect()),
        ("unstyle", [Value::Styled(value, _)]) => value.as_ref().clone(),
        ("unstyle", [value]) => value.clone(),
        ("formatNumber", [value, args @ ..]) if args.len() <= 2 => {
            let style = args.first().map_or_else(|| "number".to_owned(), Value::display);
            let precision = args.get(1).map_or(Ok(2.0), Value::number)?.clamp(0.0, 12.0) as usize;
            let value = value.number()?;
            let (prefix, suffix, factor) = match style.as_str() {
                "number" | "comma" => ("", "", 1.0),
                "percent" => ("", "%", 100.0),
                "usd" | "dollar" => ("$", "", 1.0),
                "eur" | "euro" => ("€", "", 1.0),
                "gbp" | "pound" => ("£", "", 1.0),
                "chf" => ("CHF ", "", 1.0),
                "jpy" | "yen" => ("¥", "", 1.0),
                "cad" => ("CA$", "", 1.0),
                "aud" => ("A$", "", 1.0),
                "cny" => ("CN¥", "", 1.0),
                "inr" => ("₹", "", 1.0),
                "krw" => ("₩", "", 1.0),
                _ => return Err(format!("Unsupported number format: {style}")),
            };
            let magnitude = (value * factor).abs();
            if !magnitude.is_finite() || magnitude >= 1e21 { return Err("Number is outside the formatting range".into()); }
            let formatted = format!("{magnitude:.precision$}");
            let (whole, fraction) = formatted.split_once('.').map_or((formatted.as_str(), ""), |(whole, _)| (whole, &formatted[whole.len()..]));
            let mut result = format!("{}{prefix}", if value.is_sign_negative() { "-" } else { "" });
            for (index, digit) in whole.chars().enumerate() {
                if style != "number" && index > 0 && (whole.len() - index).is_multiple_of(3) { result.push(','); }
                result.push(digit);
            }
            result.push_str(fraction);
            result.push_str(suffix);
            Value::Text(result)
        }
        ("format" | "toString", [value]) => Value::Text(value.display()),
        ("toNumber" | "number", [value]) => finite(value.number()?)?,
        ("round", [value]) => finite(value.number()?.round())?,
        ("round", [value, decimals]) => {
            let scale = 10_f64.powi(decimals.number()?.clamp(-100.0, 100.0) as i32);
            finite((value.number()? * scale).round() / scale)?
        }
        ("toFixed", [value, decimals]) => Value::Text(format!("{:.*}", decimals.number()?.clamp(0.0, 20.0) as usize, value.number()?)),
        ("floor", [value]) => finite(value.number()?.floor())?,
        ("ceil", [value]) => finite(value.number()?.ceil())?,
        ("abs", [value]) => finite(value.number()?.abs())?,
        ("sqrt", [value]) => finite(value.number()?.sqrt())?,
        ("pow", [a, b]) => finite(a.number()?.powf(b.number()?))?,
        ("mod", [a, b]) => finite(a.number()? % b.number()?)?,
        ("length" | "len", [value]) => Value::Number(match value { Value::List(list) => list.len(), value => value.display().chars().count() } as f64),
        ("lower", [value]) => Value::Text(value.display().to_lowercase()),
        ("upper", [value]) => Value::Text(value.display().to_uppercase()),
        ("trim", [value]) => Value::Text(value.display().trim().into()),
        ("padStart" | "padEnd", [text, width] | [text, width, _]) => {
            let text = text.display();
            let width = width.number()?.max(0.0) as usize;
            let pattern = args.get(2).map_or_else(|| " ".to_owned(), Value::display);
            let length = width.saturating_sub(text.chars().count());
            if length.saturating_mul(4).saturating_add(text.len()) > 256 * 1024 {
                return Err("Formula text exceeds the output limit".into());
            }
            let pad: String = pattern.chars().cycle().take(length).collect();
            Value::Text(if name == "padStart" { pad + &text } else { text + &pad })
        }
        ("sign", [value]) => {
            let value = value.number()?;
            Value::Number(if value == 0.0 { 0.0 } else { value.signum() })
        }
        ("ln", [value]) => finite(value.number()?.ln())?,
        ("log10", [value]) => finite(value.number()?.log10())?,
        ("log2", [value]) => finite(value.number()?.log2())?,
        ("exp", [value]) => finite(value.number()?.exp())?,
        ("contains" | "includes", [Value::List(list), value]) => Value::Bool(list.contains(value)),
        ("contains" | "includes", [text, value]) => Value::Bool(text.display().contains(&value.display())),
        ("startsWith", [text, value]) => Value::Bool(text.display().starts_with(&value.display())),
        ("endsWith", [text, value]) => Value::Bool(text.display().ends_with(&value.display())),
        ("replace" | "replaceAll", [text, pattern, replacement]) => {
            let regex = formula_regex(&pattern.display())?;
            let text = text.display();
            let replacement = replacement.display().replace("$&", "${0}");
            let markers = replacement.bytes().filter(|byte| *byte == b'$').count();
            let mut output = String::new();
            let mut end = 0;
            let count = if name == "replace" { 1 } else { usize::MAX };
            for captures in regex.captures_iter(&text).take(count) {
                let matched = captures.get(0).expect("a capture includes the entire match");
                output.push_str(&text[end..matched.start()]);
                if output.len().saturating_add(replacement.len())
                    .saturating_add(markers.saturating_mul(matched.len())) > 256 * 1024
                {
                    return Err("Formula text exceeds the output limit".into());
                }
                captures.expand(&replacement, &mut output);
                end = matched.end();
            }
            output.push_str(&text[end..]);
            if output.len() > 256 * 1024 {
                return Err("Formula text exceeds the output limit".into());
            }
            Value::Text(output)
        }
        ("split", [text, sep]) => Value::List(text.display().split(&sep.display()).map(|value| Value::Text(value.into())).collect()),
        ("join", [Value::List(list), sep]) => Value::Text(list.iter().map(Value::display).collect::<Vec<_>>().join(&sep.display())),
        ("concat", args) if args.iter().all(|arg| matches!(arg, Value::List(_))) => {
            Value::List(args.iter().flat_map(|arg| if let Value::List(list) = arg { list.as_slice() } else { &[] }).cloned().collect())
        }
        ("concat", args) => Value::Text(args.iter().map(Value::display).collect::<String>()),
        ("first", [Value::List(list)]) => list.first().cloned().unwrap_or(Value::Empty),
        ("last", [Value::List(list)]) => list.last().cloned().unwrap_or(Value::Empty),
        ("at", [Value::List(list), index]) => {
            let index = index.number()? as isize;
            let index = if index < 0 { list.len().checked_sub(index.unsigned_abs()) } else { Some(index as usize) };
            index.and_then(|index| list.get(index)).cloned().unwrap_or(Value::Empty)
        }
        ("flat", [Value::List(items)]) => {
            let mut output = Vec::new();
            for item in items {
                match item {
                    Value::List(values) => output.extend(values.iter().cloned()),
                    item => output.push(item.clone()),
                }
                if output.len() > 8192 { return Err("Formula produced too many items".into()); }
            }
            Value::List(output)
        }
        ("slice" | "substring", [value, start] | [value, start, _]) => {
            let get_range = |len: usize| -> Result<std::ops::Range<usize>, String> {
                let bound = |value: &Value| value.number().map(|n| {
                    let n = n as isize;
                    if n < 0 { len.saturating_sub(n.unsigned_abs()) } else { (n as usize).min(len) }
                });
                let start = bound(start)?;
                let end = args.get(2).map_or(Ok(len), bound)?;
                Ok(start..end.max(start))
            };
            match value {
                Value::List(items) => Value::List(items[get_range(items.len())?].to_vec()),
                item => {
                    let text = item.display();
                    let range = get_range(text.chars().count())?;
                    Value::Text(text.chars().skip(range.start).take(range.len()).collect())
                }
            }
        }
        ("test" | "match", [text, pattern]) => {
            let regex = formula_regex(&pattern.display())?;
            let text = text.display();
            if name == "test" {
                Value::Bool(regex.is_match(&text))
            } else {
                Value::List(regex.find_iter(&text).take(8192).map(|item| Value::Text(item.as_str().into())).collect())
            }
        }
        ("repeat", [text, count]) => {
            let text = text.display();
            let count = count.number()?.max(0.0) as usize;
            if text.is_empty() { return Ok(Value::Text(text)); }
            if text.len().saturating_mul(count) > 256 * 1024 {
                return Err("Formula text exceeds the output limit".into());
            }
            Value::Text(text.repeat(count))
        }
        ("unique", [Value::List(list)]) => {
            let mut output = Vec::new();
            for item in list { if !output.contains(item) { output.push(item.clone()); } }
            Value::List(output)
        }
        ("sort", [Value::List(list)]) => {
            let mut output = list.clone();
            output.sort_by(Value::compare);
            Value::List(output)
        }
        ("reverse", [Value::List(list)]) => Value::List(list.iter().rev().cloned().collect()),
        ("sum" | "mean" | "average" | "median" | "min" | "max", args) => {
            let items = match args { [Value::List(list)] => list.as_slice(), _ => args };
            let mut numbers = items.iter().map(Value::number).collect::<Result<Vec<_>, _>>()?;
            if numbers.is_empty() { Value::Empty } else {
                let sum: f64 = numbers.iter().sum();
                finite(match name {
                    "sum" => sum,
                    "mean" | "average" => sum / numbers.len() as f64,
                    "median" => {
                        numbers.sort_unstable_by(f64::total_cmp);
                        let middle = numbers.len() / 2;
                        (numbers[middle] + numbers[(numbers.len() - 1) / 2]) / 2.0
                    }
                    "min" => numbers.into_iter().fold(f64::INFINITY, f64::min),
                    _ => numbers.into_iter().fold(f64::NEG_INFINITY, f64::max),
                })?
            }
        }
        ("today", []) => Value::Date(chrono::Local::now().date_naive()),
        ("now", []) => Value::Instant(Utc::now()),
        ("date", [Value::Date(_) | Value::Instant(_)]) => Value::Number(f64::from(args[0].date()?.day())),
        ("date" | "parseDate", [value]) => match value {
            Value::Date(_) | Value::Instant(_) => value.clone(),
            value => Value::parse_date(&value.display()).ok_or("Expected an ISO date or timestamp")?,
        },
        ("week", [value]) => Value::Number(f64::from(value.date()?.iso_week().week())),
        ("year", [value]) => Value::Number(f64::from(value.date()?.year())),
        ("month", [value]) => Value::Number(f64::from(value.date()?.month())),
        ("day", [value]) => Value::Number(f64::from(value.date()?.weekday().number_from_monday())),
        ("hour", [value]) => Value::Number(f64::from(value.datetime()?.hour())),
        ("minute", [value]) => Value::Number(f64::from(value.datetime()?.minute())),
        ("timestamp", [value]) => Value::Number(value.datetime()?.timestamp_millis() as f64),
        ("fromTimestamp", [value]) => Value::Instant(DateTime::from_timestamp_millis(value.number()? as i64).ok_or("Timestamp is out of range")?),
        ("dateRange", [a, b]) => {
            if matches!(a, Value::Instant(_)) || matches!(b, Value::Instant(_)) {
                Value::TimeRange(a.datetime()?, b.datetime()?)
            } else {
                Value::DateRange(a.date()?, b.date()?)
            }
        }
        ("dateStart" | "dateEnd", [value]) => match value {
            Value::DateRange(start, end) => Value::Date(if name == "dateStart" { *start } else { *end }),
            Value::TimeRange(start, end) => Value::Instant(if name == "dateStart" { *start } else { *end }),
            Value::Date(_) | Value::Instant(_) => value.clone(),
            value => Value::Date(value.date()?),
        },
        ("dateAdd" | "dateSubtract", [value, count, unit]) => {
            let count = count.number()? * if name == "dateSubtract" { -1.0 } else { 1.0 };
            let unit = unit.display();
            let timestamp = value.datetime()?;
            let adjusted = match unit.as_str() {
                "month" | "months" | "quarter" | "quarters" | "year" | "years" => {
                    let months = count * f64::from(calendar_months(&unit));
                    if months.abs() > 1_000_000.0 { return Err("Date adjustment is out of range".into()); }
                    let duration = chrono::Months::new(months.abs() as u32);
                    if months < 0.0 { timestamp.checked_sub_months(duration) } else { timestamp.checked_add_months(duration) }
                }
                _ => timestamp.checked_add_signed(Duration::seconds(seconds(count, &unit)?)),
            }.ok_or("Date is out of range")?;
            if matches!(value, Value::Date(_)) && matches!(unit.as_str(), "day" | "days" | "week" | "weeks" | "month" | "months" | "quarter" | "quarters" | "year" | "years") {
                Value::Date(adjusted.date_naive())
            } else {
                Value::Instant(adjusted)
            }
        }
        ("dateBetween", [a, b, unit]) => {
            let unit = unit.display();
            let (a, b) = (a.datetime()?, b.datetime()?);
            let result = match unit.as_str() {
                "months" | "month" | "quarter" | "quarters" | "years" | "year" => {
                    let (earlier, later, sign) = if a < b { (a, b, -1) } else { (b, a, 1) };
                    let mut months = (later.year() - earlier.year()) * 12 + later.month() as i32 - earlier.month() as i32;
                    if earlier.checked_add_months(chrono::Months::new(months as u32)).is_some_and(|date| date > later) {
                        months -= 1;
                    }
                    i64::from(sign * (months / calendar_months(&unit)))
                }
                _ => (a - b).num_seconds() / seconds(1.0, &unit)?,
            };
            Value::Number(result as f64)
        }
        ("formatDate", [value, style]) => {
            let fmt = datetime_format(&style.display());
            let parsed: Vec<_> = chrono::format::StrftimeItems::new(&fmt).collect();
            if parsed.contains(&chrono::format::Item::Error) { return Err("Invalid date format".into()); }
            Value::Text(value.datetime()?.format_with_items(parsed.iter()).to_string())
        }
        ("cbrt", [value]) => finite(value.number()?.cbrt())?,
        ("sin", [value]) => finite(value.number()?.sin())?,
        ("cos", [value]) => finite(value.number()?.cos())?,
        ("tan", [value]) => finite(value.number()?.tan())?,
        ("asin", [value]) => finite(value.number()?.asin())?,
        ("acos", [value]) => finite(value.number()?.acos())?,
        ("atan", [value]) => finite(value.number()?.atan())?,
        ("atan2", [y, x]) => finite(y.number()?.atan2(x.number()?))?,
        ("trunc", [value]) => finite(value.number()?.trunc())?,
        ("clamp", [v, lo, hi]) => finite(v.number()?.clamp(lo.number()?, hi.number()?))?,
        ("log", [value, base]) => finite(value.number()?.log(base.number()?))?,
        ("toBoolean" | "boolean", [value]) => Value::Bool(value.truthy()),
        ("trimStart", [value]) => Value::Text(value.display().trim_start().into()),
        ("trimEnd", [value]) => Value::Text(value.display().trim_end().into()),
        ("capitalize", [value]) => {
            let text = value.display();
            let mut chars = text.chars();
            let out = match chars.next() {
                Some(first) => first.to_uppercase().to_string() + &chars.as_str().to_lowercase(),
                None => String::new(),
            };
            Value::Text(out)
        }
        ("indexOf", [haystack, needle]) => {
            let h = haystack.display();
            let n = needle.display();
            let idx = h.find(&n).map_or(-1_isize, |byte| h[..byte].chars().count() as isize);
            Value::Number(idx as f64)
        }
        ("lastIndexOf", [haystack, needle]) => {
            let h = haystack.display();
            let n = needle.display();
            let idx = h.rfind(&n).map_or(-1_isize, |byte| h[..byte].chars().count() as isize);
            Value::Number(idx as f64)
        }
        ("extract", [text, pattern]) => {
            let regex = formula_regex(&pattern.display())?;
            let text = text.display();
            match regex.captures(&text) {
                Some(caps) => Value::Text(
                    caps.get(1).or_else(|| caps.get(0)).map_or("", |m| m.as_str()).to_owned(),
                ),
                None => Value::Empty,
            }
        }
        ("count", [Value::List(list)]) => Value::Number(list.len() as f64),
        ("compact", [Value::List(list)]) => Value::List(list.iter().filter(|v| v.truthy()).cloned().collect()),
        ("coalesce" | "ifEmpty", args) => args.iter().find(|v| v.truthy()).cloned().unwrap_or(Value::Empty),
        ("equal", [a, b]) => Value::Bool(a == b || a.display() == b.display()),
        ("unequal", [a, b]) => Value::Bool(a != b && a.display() != b.display()),
        ("second", [value]) => Value::Number(f64::from(value.datetime()?.second())),
        ("dayOfYear", [value]) => Value::Number(f64::from(value.date()?.ordinal())),
        ("quarter", [value]) => Value::Number(f64::from((value.date()?.month() - 1) / 3 + 1)),
        ("isBefore", [a, b]) => Value::Bool(a.datetime()? < b.datetime()?),
        ("isAfter", [a, b]) => Value::Bool(a.datetime()? > b.datetime()?),
        ("isSame", [a, b, unit]) => {
            let (da, db) = (a.datetime()?, b.datetime()?);
            let same = match unit.display().as_str() {
                "year" | "years" => da.year() == db.year(),
                "month" | "months" => da.year() == db.year() && da.month() == db.month(),
                "day" | "days" => da.date_naive() == db.date_naive(),
                "hour" | "hours" => da.date_naive() == db.date_naive() && da.hour() == db.hour(),
                "minute" | "minutes" => {
                    da.date_naive() == db.date_naive() && da.hour() == db.hour() && da.minute() == db.minute()
                }
                other => return Err(format!("Unsupported date unit: {other}")),
            };
            Value::Bool(same)
        }
        _ => return Err(format!("Unsupported call: {name}")),
    })
}

fn datetime_format(format: &str) -> String {
    const TOKENS: &[(&str, &str)] = &[
        ("YYYY","%Y"), ("MMMM","%B"), ("MMM","%b"), ("dddd","%A"), ("ddd","%a"),
        ("MM","%m"), ("DD","%d"), ("HH","%H"), ("hh","%I"), ("mm","%M"), ("ss","%S"),
        ("YY","%y"), ("Y","%Y"), ("M","%-m"), ("D","%-d"), ("H","%-H"), ("h","%-I"),
        ("A","%p"), ("a","%P"), ("X","%s"),
    ];
    let mut result = String::new();
    let mut rest = format;
    while !rest.is_empty() {
        if let Some(literal) = rest.strip_prefix('[').and_then(|text| text.split_once(']')) {
            result.push_str(&literal.0.replace('%', "%%"));
            rest = literal.1;
        } else if let Some((key, replacement)) = TOKENS.iter().find(|(key, _)| rest.starts_with(key)) {
            result.push_str(replacement);
            rest = &rest[key.len()..];
        } else if let Some(ch) = rest.chars().next() {
            result.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    result
}

fn calendar_months(unit: &str) -> i32 {
    match unit {
        "year" | "years" => 12,
        "quarter" | "quarters" => 3,
        _ => 1,
    }
}

fn seconds(count: f64, unit: &str) -> Result<i64, String> {
    let scale = match unit {
        "seconds" | "second" => 1.0, "minutes" | "minute" => 60.0,
        "hours" | "hour" => 3600.0, "days" | "day" => 86400.0, "weeks" | "week" => 604800.0,
        _ => return Err(format!("Unsupported date unit: {unit}")),
    };
    let span = count * scale;
    if !span.is_finite() || span.abs() > 86_400_000_000.0 { return Err("Date adjustment is out of range".into()); }
    Ok(span as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formula(text: &str) -> Value {
        Formula::parse(text).unwrap().evaluate(&|name| (name == "Mark").then_some(Value::Number(4.75))).unwrap()
    }

    #[test]
    fn time_arithmetic_and_text_padding_are_deterministic() {
        assert_eq!(formula(r#"timestamp(dateAdd(fromTimestamp(0), 2, "hours"))"#), Value::Number(7200000.0));
        assert_eq!(formula(r#"formatDate(parseDate("2024-02-29T14:05:00Z"), "MMMM D, YYYY [at] h:mm A")"#).display(),
                   "February 29, 2024 at 2:05 PM");
        assert_eq!(formula(r#"padStart("42", 5, "0")"#).display(), "00042");
    }

    #[test]
    fn supports_calendar_date_parts_quarters_and_database_identity() {
        assert_eq!(formula(r#"date(parseDate("2023-07-10T17:35Z"))"#), Value::Number(10.0));
        assert_eq!(formula(r#"week(parseDate("2021-01-01"))"#), Value::Number(53.0));
        assert_eq!(formula(r#"dateAdd(parseDate("2024-01-31"), 1, "quarters")"#).display(), "2024-04-30");
        assert_eq!(formula(r#"dateBetween(parseDate("2024-10-01"), parseDate("2024-01-01"), "quarters")"#), Value::Number(3.0));
        assert_eq!(Formula::parse("id()").unwrap().evaluate(&|name| (name == ROW_ID_CONTEXT).then(|| Value::Text("row".into()))).unwrap().display(), "row");
    }

    #[test]
    fn replaces_regex_matches_and_expands_capture_groups() {
        assert_eq!(formula(r#""a12 b34".replace("[0-9]+", "x")"#).display(), "ax b34");
        assert_eq!(formula(r#""a12 b34".replaceAll("([a-z])([0-9]+)", "$2:$1")"#).display(), "12:a 34:b");
        assert_eq!(formula(r#""a12".replace("[0-9]+", "[$&]")"#).display(), "a[12]");
    }

    #[test]
    fn multi_variable_formulas_support_lists_regex_and_date_ranges() {
        assert_eq!(formula(r#"lets(a, [[1], [2, 3]].flat(), b, a.slice(1), sum(b))"#), Value::Number(5.0));
        assert_eq!(formula(r#""quiz-123".test("[0-9]+")"#), Value::Bool(true));
        assert_eq!(formula(r#"dateRange(parseDate("2024-01-01"), parseDate("2024-01-31")).dateEnd().dateAdd(1, "months")"#).display(), "2024-02-29");
    }

    #[test]
    fn nested_functions_use_typed_values_and_lazy_branches() {
        assert_eq!(formula(r#"if(prop("Mark") >= 4, round((prop("Mark") + 0.1) * 2, 1), 1 / 0)"#), Value::Number(9.7));
        assert_eq!(formula(r#"let(n, [1, 2, 3].filter(current > 1), sum(n.map(current ^ 2)))"#), Value::Number(13.0));
        assert_eq!(formula(r#"dateAdd(parseDate("2024-02-28"), 1, "days").formatDate("DD.MM.YYYY")"#).display(), "29.02.2024");
    }

    #[test]
    fn supports_notion_formula_2_higher_order_math_text_and_dates() {
        assert_eq!(formula(r#"[1, 2, 3].reduce(accumulator + current * 2, 0)"#), Value::Number(12.0));
        assert_eq!(formula(r#"["bb", "a", "ccc"].sort(length(current)).join(",")"#).display(), "a,bb,ccc");
        assert_eq!(formula(r#"[1, 2, 3, 4].count(current % 2 == 0)"#), Value::Number(2.0));
        assert_eq!(formula(r#"extract("INV-2026-42", "INV-([0-9]+)")"#).display(), "2026");
        assert_eq!(formula(r#"capitalize("nOtEsYs")"#).display(), "Notesys");
        assert_eq!(formula(r#"quarter(parseDate("2026-11-30"))"#), Value::Number(4.0));
        assert_eq!(formula(r#"isSame(parseDate("2026-11-30"), parseDate("2026-11-01"), "month")"#), Value::Bool(true));
        assert_eq!(formula(r#"clamp(15, 0, 10)"#), Value::Number(10.0));
    }


    #[test]
    fn formula_conformance_covers_empty_invalid_props_dates_and_errors() {
        assert_eq!(formula(r#"empty(prop("NonExistent"))"#), Value::Bool(true));
        assert_eq!(formula(r#"coalesce(prop("Missing"), "", "fallback")"#).display(), "fallback");
        assert_eq!(formula(r#"compact([0, "", false, 1, "ok"]).length()"#), Value::Number(2.0));
        assert_eq!(formula(r#"equal("abc", "abc") && unequal("abc", "xyz")"#), Value::Bool(true));
        assert_eq!(formula(r#"isBefore(parseDate("2025-01-01"), parseDate("2026-01-01"))"#), Value::Bool(true));
        assert_eq!(formula(r#"isAfter(parseDate("2026-01-01"), parseDate("2025-01-01"))"#), Value::Bool(true));
        assert_eq!(formula(r#"formatNumber(1234.5, "chf", 2)"#).display(), "CHF 1,234.50");
        assert!(Formula::parse(r#"parseDate("not-a-date")"#).unwrap().evaluate(&|_| None).is_err());
        assert!(Formula::parse(r#"unknownFn(1)"#).unwrap().evaluate(&|_| None).is_err());
        assert!(Formula::parse(r#"isSame(parseDate("2026-01-01"), parseDate("2026-01-02"), "fortnights")"#).unwrap().evaluate(&|_| None).is_err());
        assert!(Formula::parse(r#"formatNumber(10, "bogus")"#).unwrap().evaluate(&|_| None).is_err());
    }

    #[test]
    fn malformed_formulas_fail_without_guessing() {
        assert!(Formula::parse("1 + @").is_err());
        assert!(Formula::parse(&"!".repeat(200)).is_err());
        assert!(Formula::parse("1 / 0").unwrap().evaluate(&|_| None).is_err());
    }
}
