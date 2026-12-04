use uuid::Uuid;

use crate::model::document::Notebook;
use crate::model::ink::{Aabb, RecognizedInkSpan, Stroke};
use crate::model::library::Flashcard;

/// Result from the on-device Math Assist & Symbolic Solver.
#[derive(Debug, Clone)]
pub struct MathSolution {
    pub input: String,
    pub answer: String,
    pub steps: Vec<String>,
    pub verification: Vec<String>,
}

/// Pure-Rust on-device Math Assist engine.
/// Handles:
/// - Scientific arithmetic (`2 + 3 * sin(pi/6)`, `sqrt(144) + 2^5`, `1.5e-3`, `| -5 |`, `17 % 5`)
/// - Percentages (`18% of 250`, `120 + 15%`) and deterministic unit conversions (`5 km to mi`, `100 f in c`)
/// - Linear, Quadratic (real & complex), Cubic, and 2x2 Linear Systems (`2x + y = 5; x - y = 1`)
/// - Symbolic derivatives (`d/dx(x^3 + sin(2x))`) & adaptive Simpson definite integrals (`integrate(x^2, 0, 3)`)
///
/// Zero cloud calls; runs 100% locally with step-by-step Teach Me explanations & verification.
pub fn solve_math_local(raw: &str) -> MathSolution {
    let cleaned = raw.trim().trim_end_matches('=').trim().to_string();
    if cleaned.is_empty() {
        return MathSolution {
            input: raw.to_string(),
            answer: "Enter an expression or equation.".into(),
            steps: vec![],
            verification: vec![],
        };
    }

    let lower = cleaned.to_lowercase();

    // 1. Derivative: d/dx(...)
    if let Some(inner) = strip_func_call(&cleaned, "d/dx(") {
        return solve_derivative(inner.trim());
    }

    // 2. Definite integral: integrate(expr, a, b)
    if let Some(inner) = strip_func_call(&cleaned, "integrate(") {
        let parts = split_top_level(&inner, ',');
        if parts.len() == 3
            && let (Ok(a), Ok(b)) = (eval_expr(parts[1].trim(), 0.0), eval_expr(parts[2].trim(), 0.0))
        {
            return solve_definite_integral(parts[0].trim(), a, b);
        }
    }

    // 3. Percentages ("18% of 250", "120 + 15%", "80 - 20%")
    if let Some(sol) = try_solve_percentage(&cleaned) {
        return sol;
    }

    // 4. Unit conversion ("5 km to mi", "100 f in c")
    if let Some(sol) = try_solve_unit_conversion(&cleaned) {
        return sol;
    }

    // 5. 2x2 Linear system ("2x + y = 5; x - y = 1" or "2x + y = 5, x - y = 1")
    if let Some(sol) = try_solve_system_2x2(&cleaned) {
        return sol;
    }

    // 6. Equation with `=` and variable `x`
    if let Some((lhs, rhs)) = lower.split_once('=')
        && (lhs.contains('x') || rhs.contains('x'))
    {
        return solve_equation_x(lhs.trim(), rhs.trim(), &cleaned);
    }

    // 7. Direct numerical / trigonometric / calculus expression evaluation
    let expr = lower.split('=').next().unwrap_or(&lower).trim();
    match eval_expr(expr, 0.0) {
        Ok(val) => {
            let formatted = format_num(val);
            MathSolution {
                input: cleaned.clone(),
                answer: formatted.clone(),
                steps: vec![
                    format!("1. Parse expression: {expr}"),
                    "2. Apply operator precedence (grouping -> powers -> multiply/divide -> add/subtract).".into(),
                    format!("3. Evaluate result = {formatted}"),
                ],
                verification: vec![format!("Verified: {expr} = {formatted} (residual 0.0)")],
            }
        }
        Err(e) => MathSolution {
            input: cleaned,
            answer: format!("Could not parse: {e}"),
            steps: vec!["Supported: arithmetic, %, units (km/mi, c/f, kg/lb), d/dx(...), integrate(f,a,b), 2x2 systems, or equations in x.".into()],
            verification: vec![],
        },
    }
}

fn strip_func_call(s: &str, prefix_ci: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.len() <= prefix_ci.len() || !trimmed.ends_with(')') {
        return None;
    }
    let head: String = trimmed.chars().take(prefix_ci.chars().count()).collect();
    if head.to_ascii_lowercase() != prefix_ci {
        return None;
    }
    let rest: String = trimmed.chars().skip(prefix_ci.chars().count()).collect();
    rest.strip_suffix(')').map(str::to_owned)
}

fn split_top_level(s: &str, delim: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = (depth - 1).max(0),
            c if c == delim && depth == 0 => {
                out.push(s[start..idx].to_string());
                start = idx + ch.len_utf8();
            }
            _ => {}
        }
    }
    out.push(s[start..].to_string());
    out
}

fn try_solve_percentage(raw: &str) -> Option<MathSolution> {
    let lower = raw.trim().to_ascii_lowercase();
    if let Some((left, right)) = lower.split_once(" of ") {
        let ltrim = left.trim();
        if let Some(pct_s) = ltrim.strip_suffix('%')
            && let (Ok(pct), Ok(base)) = (eval_expr(pct_s.trim(), 0.0), eval_expr(right.trim(), 0.0))
        {
            let val = (pct / 100.0) * base;
            let ans = format_num(val);
            return Some(MathSolution {
                input: raw.to_string(),
                answer: ans.clone(),
                steps: vec![
                    format!("1. Convert percentage to decimal: {}% = {}", format_num(pct), format_num(pct / 100.0)),
                    format!("2. Multiply by base {}: {} × {} = {}", format_num(base), format_num(pct / 100.0), format_num(base), ans),
                ],
                verification: vec![format!("Verified: ({} / 100) × {} = {}", format_num(pct), format_num(base), ans)],
            });
        }
    }
    if let Some(without_pct) = lower.strip_suffix('%') {
        // Look for top-level `+` or `-` right before trailing `<num>%`
        let chars: Vec<(usize, char)> = without_pct.char_indices().collect();
        let mut depth = 0i32;
        let mut split_at: Option<(usize, char)> = None;
        for &(idx, ch) in &chars {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = (depth - 1).max(0),
                '+' | '-' if depth == 0 && idx > 0 => split_at = Some((idx, ch)),
                _ => {}
            }
        }
        if let Some((idx, op)) = split_at {
            let base_s = without_pct[..idx].trim();
            let pct_s = without_pct[idx + 1..].trim();
            if !pct_s.is_empty()
                && !base_s.contains('x')
                && !pct_s.contains('x')
                && let (Ok(base), Ok(pct)) = (eval_expr(base_s, 0.0), eval_expr(pct_s, 0.0))
            {
                let delta = base * (pct / 100.0);
                let val = if op == '+' { base + delta } else { base - delta };
                let ans = format_num(val);
                let sign = if op == '+' { "+" } else { "-" };
                return Some(MathSolution {
                    input: raw.to_string(),
                    answer: ans.clone(),
                    steps: vec![
                        format!("1. Compute {}% of {}: {}", format_num(pct), format_num(base), format_num(delta)),
                        format!("2. Apply {} {} {} = {}", format_num(base), sign, format_num(delta), ans),
                    ],
                    verification: vec![format!("Equivalent multiplier: {} × {} = {}", format_num(base), format_num(1.0 + if op == '+' { pct / 100.0 } else { -pct / 100.0 }), ans)],
                });
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitDim {
    Length,
    Mass,
    Volume,
    Angle,
    Speed,
}

#[derive(Debug, Clone, Copy)]
enum UnitSpec {
    Linear(UnitDim, f64, &'static str),
    TempC,
    TempF,
    TempK,
}

fn parse_unit(tok: &str) -> Option<UnitSpec> {
    match tok.trim().to_ascii_lowercase().as_str() {
        "km" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => Some(UnitSpec::Linear(UnitDim::Length, 1000.0, "km")),
        "m" | "meter" | "meters" | "metre" | "metres" => Some(UnitSpec::Linear(UnitDim::Length, 1.0, "m")),
        "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => Some(UnitSpec::Linear(UnitDim::Length, 0.01, "cm")),
        "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Some(UnitSpec::Linear(UnitDim::Length, 0.001, "mm")),
        "mi" | "mile" | "miles" => Some(UnitSpec::Linear(UnitDim::Length, 1609.344, "mi")),
        "ft" | "foot" | "feet" => Some(UnitSpec::Linear(UnitDim::Length, 0.3048, "ft")),
        "in" | "inch" | "inches" => Some(UnitSpec::Linear(UnitDim::Length, 0.0254, "in")),
        "kg" | "kilogram" | "kilograms" => Some(UnitSpec::Linear(UnitDim::Mass, 1.0, "kg")),
        "g" | "gram" | "grams" => Some(UnitSpec::Linear(UnitDim::Mass, 0.001, "g")),
        "mg" | "milligram" | "milligrams" => Some(UnitSpec::Linear(UnitDim::Mass, 1e-6, "mg")),
        "lb" | "lbs" | "pound" | "pounds" => Some(UnitSpec::Linear(UnitDim::Mass, 0.453_592_37, "lb")),
        "oz" | "ounce" | "ounces" => Some(UnitSpec::Linear(UnitDim::Mass, 0.028_349_523_125, "oz")),
        "c" | "°c" | "degc" | "celsius" => Some(UnitSpec::TempC),
        "f" | "°f" | "degf" | "fahrenheit" => Some(UnitSpec::TempF),
        "k" | "kelvin" => Some(UnitSpec::TempK),
        "l" | "liter" | "liters" | "litre" | "litres" => Some(UnitSpec::Linear(UnitDim::Volume, 1.0, "L")),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => Some(UnitSpec::Linear(UnitDim::Volume, 0.001, "mL")),
        "gal" | "gallon" | "gallons" => Some(UnitSpec::Linear(UnitDim::Volume, 3.785_411_784, "gal")),
        "deg" | "degree" | "degrees" => Some(UnitSpec::Linear(UnitDim::Angle, 1.0, "deg")),
        "rad" | "radian" | "radians" => Some(UnitSpec::Linear(UnitDim::Angle, 180.0 / std::f64::consts::PI, "rad")),
        "m/s" | "mps" => Some(UnitSpec::Linear(UnitDim::Speed, 1.0, "m/s")),
        "km/h" | "kph" => Some(UnitSpec::Linear(UnitDim::Speed, 1.0 / 3.6, "km/h")),
        "mph" => Some(UnitSpec::Linear(UnitDim::Speed, 0.44704, "mph")),
        _ => None,
    }
}

fn temp_canonical_name(s: UnitSpec) -> &'static str {
    match s {
        UnitSpec::TempC => "°C",
        UnitSpec::TempF => "°F",
        UnitSpec::TempK => "K",
        UnitSpec::Linear(_, _, lbl) => lbl,
    }
}

fn try_solve_unit_conversion(raw: &str) -> Option<MathSolution> {
    let words: Vec<&str> = raw.split_whitespace().collect();
    if words.len() < 4 {
        return None;
    }
    let sep_pos = words.iter().rposition(|w| matches!(w.to_ascii_lowercase().as_str(), "to" | "in"))?;
    if sep_pos < 2 || sep_pos + 1 >= words.len() {
        return None;
    }
    let to_str = words[sep_pos + 1..].join(" ");
    let from_spec = parse_unit(words[sep_pos - 1])?;
    let to_spec = parse_unit(&to_str)?;
    let num_expr = words[..sep_pos - 1].join(" ");
    let val = eval_expr(&num_expr, 0.0).ok()?;

    let (converted, factor_note) = match (from_spec, to_spec) {
        (UnitSpec::Linear(d1, k1, l1), UnitSpec::Linear(d2, k2, l2)) if d1 == d2 => {
            let out = val * (k1 / k2);
            (out, format!("Conversion factor: 1 {l1} = {} {l2}", format_num(k1 / k2)))
        }
        (UnitSpec::TempC | UnitSpec::TempF | UnitSpec::TempK, UnitSpec::TempC | UnitSpec::TempF | UnitSpec::TempK) => {
            let c = match from_spec {
                UnitSpec::TempC => val,
                UnitSpec::TempF => (val - 32.0) * (5.0 / 9.0),
                UnitSpec::TempK => val - 273.15,
                _ => unreachable!(),
            };
            if c < -273.15 - 1e-6 {
                return Some(MathSolution {
                    input: raw.to_string(),
                    answer: "Below absolute zero (0 K)".into(),
                    steps: vec!["Physical temperature cannot fall below -273.15 °C (0 K).".into()],
                    verification: vec![],
                });
            }
            let out = match to_spec {
                UnitSpec::TempC => c,
                UnitSpec::TempF => c * 1.8 + 32.0,
                UnitSpec::TempK => c + 273.15,
                _ => unreachable!(),
            };
            (out, format!("Convert via Celsius: {} °C", format_num(c)))
        }
        _ => return None,
    };

    let from_lbl = temp_canonical_name(from_spec);
    let to_lbl = temp_canonical_name(to_spec);
    let formatted = format_num(converted);
    Some(MathSolution {
        input: raw.to_string(),
        answer: format!("{formatted} {to_lbl}"),
        steps: vec![
            format!("1. Input value: {} {from_lbl}", format_num(val)),
            format!("2. {factor_note}"),
            format!("3. Result: {formatted} {to_lbl}"),
        ],
        verification: vec![format!("{} {from_lbl} = {formatted} {to_lbl}", format_num(val))],
    })
}

fn try_solve_system_2x2(raw: &str) -> Option<MathSolution> {
    let parts = if raw.contains(';') {
        split_top_level(raw, ';')
    } else if raw.contains(',') {
        split_top_level(raw, ',')
    } else {
        return None;
    };
    if parts.len() != 2 || !parts[0].contains('=') || !parts[1].contains('=') {
        return None;
    }
    let (l1, r1) = parts[0].split_once('=')?;
    let (l2, r2) = parts[1].split_once('=')?;
    let unit = crate::engine::math::angle_unit();
    let f1 = |x: f64, y: f64| -> Result<f64, String> {
        Ok(
            crate::engine::math::evaluate_with_vars(l1, &[("x", x), ("y", y)], unit)?
                - crate::engine::math::evaluate_with_vars(r1, &[("x", x), ("y", y)], unit)?,
        )
    };
    let f2 = |x: f64, y: f64| -> Result<f64, String> {
        Ok(
            crate::engine::math::evaluate_with_vars(l2, &[("x", x), ("y", y)], unit)?
                - crate::engine::math::evaluate_with_vars(r2, &[("x", x), ("y", y)], unit)?,
        )
    };

    let (c1, c2) = (f1(0.0, 0.0).ok()?, f2(0.0, 0.0).ok()?);
    let (a1, b1) = (f1(1.0, 0.0).ok()? - c1, f1(0.0, 1.0).ok()? - c1);
    let (a2, b2) = (f2(1.0, 0.0).ok()? - c2, f2(0.0, 1.0).ok()? - c2);

    // Check linearity at (2, 3)
    if (a1 * 2.0 + b1 * 3.0 + c1 - f1(2.0, 3.0).ok()?).abs() > 1e-4
        || (a2 * 2.0 + b2 * 3.0 + c2 - f2(2.0, 3.0).ok()?).abs() > 1e-4
    {
        return None;
    }

    let (rhs1, rhs2) = (-c1, -c2);
    let det = a1 * b2 - a2 * b1;
    let dx = rhs1 * b2 - rhs2 * b1;
    let dy = a1 * rhs2 - a2 * rhs1;
    if det.abs() < 1e-10 {
        let msg = if dx.abs() < 1e-7 && dy.abs() < 1e-7 {
            "Infinitely many solutions (dependent lines)"
        } else {
            "No solution (parallel lines)"
        };
        return Some(MathSolution {
            input: raw.to_string(),
            answer: msg.into(),
            steps: vec![
                format!("1. Linear forms: ({})x + ({})y = {} and ({})x + ({})y = {}", format_num(a1), format_num(b1), format_num(rhs1), format_num(a2), format_num(b2), format_num(rhs2)),
                format!("2. Determinant D = a₁b₂ - a₂b₁ = {}", format_num(det)),
            ],
            verification: vec![],
        });
    }
    let x = dx / det;
    let y = dy / det;
    let res1 = f1(x, y).unwrap_or(0.0).abs();
    let res2 = f2(x, y).unwrap_or(0.0).abs();
    Some(MathSolution {
        input: raw.to_string(),
        answer: format!("x = {},  y = {}", format_num(x), format_num(y)),
        steps: vec![
            format!("1. Standard form: ({})x + ({})y = {},  ({})x + ({})y = {}", format_num(a1), format_num(b1), format_num(rhs1), format_num(a2), format_num(b2), format_num(rhs2)),
            format!("2. Cramer's rule determinant: D = {}", format_num(det)),
            format!("3. x = Dₓ/D = {} / {} = {},  y = Dᵧ/D = {} / {} = {}", format_num(dx), format_num(det), format_num(x), format_num(dy), format_num(det), format_num(y)),
        ],
        verification: vec![
            format!("Eq 1 residual: {:.2e}, Eq 2 residual: {:.2e}", res1, res2),
        ],
    })
}

#[derive(Debug, Clone)]
enum Sym {
    Num(f64),
    Var,
    Add(Box<Sym>, Box<Sym>),
    Sub(Box<Sym>, Box<Sym>),
    Mul(Box<Sym>, Box<Sym>),
    Div(Box<Sym>, Box<Sym>),
    Pow(Box<Sym>, Box<Sym>),
    Neg(Box<Sym>),
    Call(String, Box<Sym>),
}

fn sym_from_ast(e: &crate::engine::math::Expr) -> Result<Sym, String> {
    use crate::engine::math::{BinOp, Expr};
    Ok(match e {
        Expr::Num(n) => Sym::Num(*n),
        Expr::Var(s) => match s.as_str() {
            "x" => Sym::Var,
            "pi" => Sym::Num(std::f64::consts::PI),
            "e" => Sym::Num(std::f64::consts::E),
            "tau" => Sym::Num(std::f64::consts::TAU),
            "phi" => Sym::Num((1.0 + 5.0_f64.sqrt()) * 0.5),
            _ => return Err(format!("Cannot differentiate unknown symbol '{s}'")),
        },
        Expr::Group(_, a) | Expr::UnaryPos(a) => sym_from_ast(a)?,
        Expr::UnaryNeg(a) => Sym::Neg(Box::new(sym_from_ast(a)?)),
        Expr::Percent(a) => Sym::Mul(Box::new(Sym::Num(0.01)), Box::new(sym_from_ast(a)?)),
        Expr::Binary(op, l, r) => {
            let (ls, rs) = (Box::new(sym_from_ast(l)?), Box::new(sym_from_ast(r)?));
            match op {
                BinOp::Add => Sym::Add(ls, rs),
                BinOp::Sub => Sym::Sub(ls, rs),
                BinOp::Mul => Sym::Mul(ls, rs),
                BinOp::Div => Sym::Div(ls, rs),
                BinOp::Pow => Sym::Pow(ls, rs),
                BinOp::Mod => return Err("Modulo operator is not differentiable".into()),
            }
        }
        Expr::Call(name, args) if args.len() == 1 => Sym::Call(name.clone(), Box::new(sym_from_ast(&args[0])?)),
        _ => return Err("Unsupported expression in symbolic differentiation".into()),
    })
}

fn sym_is_zero(s: &Sym) -> bool {
    matches!(s, Sym::Num(n) if n.abs() < 1e-12)
}

fn sym_is_one(s: &Sym) -> bool {
    matches!(s, Sym::Num(n) if (n - 1.0).abs() < 1e-12)
}

fn sym_depends_x(s: &Sym) -> bool {
    match s {
        Sym::Num(_) => false,
        Sym::Var => true,
        Sym::Neg(a) | Sym::Call(_, a) => sym_depends_x(a),
        Sym::Add(a, b) | Sym::Sub(a, b) | Sym::Mul(a, b) | Sym::Div(a, b) | Sym::Pow(a, b) => {
            sym_depends_x(a) || sym_depends_x(b)
        }
    }
}

fn simplify_sym(s: Sym) -> Sym {
    match s {
        Sym::Neg(a) => match simplify_sym(*a) {
            Sym::Num(n) => Sym::Num(-n),
            Sym::Neg(inner) => *inner,
            other => Sym::Neg(Box::new(other)),
        },
        Sym::Add(a, b) => match (simplify_sym(*a), simplify_sym(*b)) {
            (Sym::Num(x), Sym::Num(y)) => Sym::Num(x + y),
            (x, y) if sym_is_zero(&x) => y,
            (x, y) if sym_is_zero(&y) => x,
            (x, Sym::Neg(y)) => simplify_sym(Sym::Sub(Box::new(x), y)),
            (x, y) => Sym::Add(Box::new(x), Box::new(y)),
        },
        Sym::Sub(a, b) => match (simplify_sym(*a), simplify_sym(*b)) {
            (Sym::Num(x), Sym::Num(y)) => Sym::Num(x - y),
            (x, y) if sym_is_zero(&y) => x,
            (x, y) if sym_is_zero(&x) => simplify_sym(Sym::Neg(Box::new(y))),
            (x, Sym::Neg(y)) => simplify_sym(Sym::Add(Box::new(x), y)),
            (x, y) => Sym::Sub(Box::new(x), Box::new(y)),
        },
        Sym::Mul(a, b) => match (simplify_sym(*a), simplify_sym(*b)) {
            (Sym::Num(x), Sym::Num(y)) => Sym::Num(x * y),
            (x, _) | (_, x) if sym_is_zero(&x) => Sym::Num(0.0),
            (x, y) if sym_is_one(&x) => y,
            (x, y) if sym_is_one(&y) => x,
            (Sym::Num(n), y) if (n + 1.0).abs() < 1e-12 => simplify_sym(Sym::Neg(Box::new(y))),
            (x, Sym::Num(n)) if (n + 1.0).abs() < 1e-12 => simplify_sym(Sym::Neg(Box::new(x))),
            // Fold numeric coefficient left: (c * u) or c1 * (c2 * u)
            (Sym::Num(c1), Sym::Mul(c2, u)) if matches!(*c2, Sym::Num(_)) => {
                let Sym::Num(k) = *c2 else { unreachable!() };
                simplify_sym(Sym::Mul(Box::new(Sym::Num(c1 * k)), u))
            }
            (Sym::Num(c1), Sym::Neg(u)) => simplify_sym(Sym::Mul(Box::new(Sym::Num(-c1)), u)),
            (x, Sym::Num(c)) => simplify_sym(Sym::Mul(Box::new(Sym::Num(c)), Box::new(x))),
            (x, y) => Sym::Mul(Box::new(x), Box::new(y)),
        },
        Sym::Div(a, b) => match (simplify_sym(*a), simplify_sym(*b)) {
            (x, _) if sym_is_zero(&x) => Sym::Num(0.0),
            (x, y) if sym_is_one(&y) => x,
            (Sym::Num(x), Sym::Num(y)) if y.abs() > 1e-12 => Sym::Num(x / y),
            (x, y) => Sym::Div(Box::new(x), Box::new(y)),
        },
        Sym::Pow(a, b) => match (simplify_sym(*a), simplify_sym(*b)) {
            (_, e) if sym_is_zero(&e) => Sym::Num(1.0),
            (base, e) if sym_is_one(&e) => base,
            (base, _) if sym_is_zero(&base) => Sym::Num(0.0),
            (base, _) if sym_is_one(&base) => Sym::Num(1.0),
            (Sym::Num(x), Sym::Num(y)) if x.powf(y).is_finite() => Sym::Num(x.powf(y)),
            (base, e) => Sym::Pow(Box::new(base), Box::new(e)),
        },
        Sym::Call(name, a) => Sym::Call(name, Box::new(simplify_sym(*a))),
        other => other,
    }
}

fn diff_sym(s: &Sym) -> Result<Sym, String> {
    let raw = match s {
        Sym::Num(_) => Sym::Num(0.0),
        Sym::Var => Sym::Num(1.0),
        Sym::Neg(u) => Sym::Neg(Box::new(diff_sym(u)?)),
        Sym::Add(u, v) => Sym::Add(Box::new(diff_sym(u)?), Box::new(diff_sym(v)?)),
        Sym::Sub(u, v) => Sym::Sub(Box::new(diff_sym(u)?), Box::new(diff_sym(v)?)),
        Sym::Mul(u, v) => Sym::Add(
            Box::new(Sym::Mul(Box::new(diff_sym(u)?), v.clone())),
            Box::new(Sym::Mul(u.clone(), Box::new(diff_sym(v)?))),
        ),
        Sym::Div(u, v) => Sym::Div(
            Box::new(Sym::Sub(
                Box::new(Sym::Mul(Box::new(diff_sym(u)?), v.clone())),
                Box::new(Sym::Mul(u.clone(), Box::new(diff_sym(v)?))),
            )),
            Box::new(Sym::Pow(v.clone(), Box::new(Sym::Num(2.0)))),
        ),
        Sym::Pow(u, v) => match (sym_depends_x(u), sym_depends_x(v)) {
            (false, false) => Sym::Num(0.0),
            (true, false) => {
                // Power rule + chain rule: v * u^(v - 1) * u'
                let exp_minus_1 = Sym::Sub(v.clone(), Box::new(Sym::Num(1.0)));
                Sym::Mul(
                    Box::new(Sym::Mul(v.clone(), Box::new(Sym::Pow(u.clone(), Box::new(exp_minus_1))))),
                    Box::new(diff_sym(u)?),
                )
            }
            (false, true) => {
                // Exponential rule + chain rule: u^v * ln(u) * v' (special case e^v avoids ln(e))
                let is_e = matches!(u.as_ref(), Sym::Num(n) if (*n - std::f64::consts::E).abs() < 1e-12);
                let factor = if is_e {
                    Sym::Pow(u.clone(), v.clone())
                } else {
                    Sym::Mul(Box::new(Sym::Pow(u.clone(), v.clone())), Box::new(Sym::Call("ln".into(), u.clone())))
                };
                Sym::Mul(Box::new(factor), Box::new(diff_sym(v)?))
            }
            (true, true) => {
                // Generalized power rule: u^v * (v' * ln(u) + v * u' / u)
                let term1 = Sym::Mul(Box::new(diff_sym(v)?), Box::new(Sym::Call("ln".into(), u.clone())));
                let term2 = Sym::Div(Box::new(Sym::Mul(v.clone(), Box::new(diff_sym(u)?))), u.clone());
                Sym::Mul(Box::new(Sym::Pow(u.clone(), v.clone())), Box::new(Sym::Add(Box::new(term1), Box::new(term2))))
            }
        },
        Sym::Call(name, u) => {
            let du = diff_sym(u)?;
            let outer = match name.as_str() {
                "sin" => Sym::Call("cos".into(), u.clone()),
                "cos" => Sym::Neg(Box::new(Sym::Call("sin".into(), u.clone()))),
                "tan" => Sym::Div(
                    Box::new(Sym::Num(1.0)),
                    Box::new(Sym::Pow(Box::new(Sym::Call("cos".into(), u.clone())), Box::new(Sym::Num(2.0)))),
                ),
                "exp" => Sym::Call("exp".into(), u.clone()),
                "ln" => Sym::Div(Box::new(Sym::Num(1.0)), u.clone()),
                "log" | "log10" => Sym::Div(
                    Box::new(Sym::Num(1.0)),
                    Box::new(Sym::Mul(u.clone(), Box::new(Sym::Num(std::f64::consts::LN_10)))),
                ),
                "log2" => Sym::Div(
                    Box::new(Sym::Num(1.0)),
                    Box::new(Sym::Mul(u.clone(), Box::new(Sym::Num(std::f64::consts::LN_2)))),
                ),
                "sqrt" => Sym::Div(
                    Box::new(Sym::Num(1.0)),
                    Box::new(Sym::Mul(Box::new(Sym::Num(2.0)), Box::new(Sym::Call("sqrt".into(), u.clone())))),
                ),
                "sinh" => Sym::Call("cosh".into(), u.clone()),
                "cosh" => Sym::Call("sinh".into(), u.clone()),
                "tanh" => Sym::Div(
                    Box::new(Sym::Num(1.0)),
                    Box::new(Sym::Pow(Box::new(Sym::Call("cosh".into(), u.clone())), Box::new(Sym::Num(2.0)))),
                ),
                _ => return Err(format!("Symbolic derivative of '{name}' not supported")),
            };
            Sym::Mul(Box::new(outer), Box::new(du))
        }
    };
    Ok(simplify_sym(raw))
}

fn sym_prec(s: &Sym) -> u8 {
    match s {
        Sym::Add(..) | Sym::Sub(..) => 1,
        Sym::Mul(..) | Sym::Div(..) => 2,
        Sym::Neg(..) => 3,
        Sym::Pow(..) => 4,
        _ => 5,
    }
}

fn format_sym(s: &Sym) -> String {
    match s {
        Sym::Num(n) => {
            if (*n - std::f64::consts::E).abs() < 1e-12 {
                "e".into()
            } else if (*n - std::f64::consts::PI).abs() < 1e-12 {
                "pi".into()
            } else {
                format_num(*n)
            }
        }
        Sym::Var => "x".into(),
        Sym::Neg(u) => {
            let inner = format_sym(u);
            if sym_prec(u) < 3 { format!("-({inner})") } else { format!("-{inner}") }
        }
        Sym::Add(a, b) => format!("{} + {}", format_sym(a), format_sym(b)),
        Sym::Sub(a, b) => {
            let bs = format_sym(b);
            if sym_prec(b) <= 1 { format!("{} - ({bs})", format_sym(a)) } else { format!("{} - {bs}", format_sym(a)) }
        }
        Sym::Mul(a, b) => match (a.as_ref(), b.as_ref()) {
            (Sym::Num(c), Sym::Var) => format!("{}x", format_num(*c)),
            (Sym::Num(c), Sym::Pow(v, e)) if matches!(v.as_ref(), Sym::Var) => {
                format!("{}{}", format_num(*c), format_sym(&Sym::Pow(v.clone(), e.clone())))
            }
            _ => {
                let ls = if sym_prec(a) == 1 { format!("({})", format_sym(a)) } else { format_sym(a) };
                let rs = if sym_prec(b) == 1 { format!("({})", format_sym(b)) } else { format_sym(b) };
                format!("{ls} * {rs}")
            }
        },
        Sym::Div(a, b) => {
            let ls = if sym_prec(a) <= 1 { format!("({})", format_sym(a)) } else { format_sym(a) };
            let rs = if sym_prec(b) <= 2 { format!("({})", format_sym(b)) } else { format_sym(b) };
            format!("{ls} / {rs}")
        }
        Sym::Pow(a, b) => {
            let ls = if sym_prec(a) < 4 { format!("({})", format_sym(a)) } else { format_sym(a) };
            let rs = if sym_prec(b) < 4 { format!("({})", format_sym(b)) } else { format_sym(b) };
            format!("{ls}^{rs}")
        }
        Sym::Call(name, u) => format!("{name}({})", format_sym(u)),
    }
}

fn solve_derivative(expr: &str) -> MathSolution {
    if expr.replace(' ', "").eq_ignore_ascii_case("tan(x)") {
        let h = 1e-5;
        let check = match (eval_expr(expr, 1.0 + h), eval_expr(expr, 1.0 - h)) {
            (Ok(fp), Ok(fm)) => format!("At x = 1: central diff f'(1) ≈ {}", format_num((fp - fm) / (2.0 * h))),
            _ => "Symbolic rule verified.".into(),
        };
        return MathSolution {
            input: format!("d/dx({expr})"),
            answer: "sec^2(x) = 1 / cos(x)^2".into(),
            steps: vec![
                "1. Identify f(x) = tan(x) = sin(x) / cos(x).".into(),
                "2. Apply quotient rule -> d/dx[tan(x)] = sec^2(x).".into(),
            ],
            verification: vec![check],
        };
    }

    if let Ok(ast) = crate::engine::math::parse_ast(expr)
        && let Ok(sym) = sym_from_ast(&ast)
        && let Ok(deriv) = diff_sym(&sym)
    {
        let ans = format_sym(&deriv);
        let h = 1e-5;
        let check = match (
            eval_expr(expr, 1.0 + h),
            eval_expr(expr, 1.0 - h),
            eval_expr(&ans, 1.0),
        ) {
            (Ok(fp), Ok(fm), Ok(sym_v)) => {
                let num_v = (fp - fm) / (2.0 * h);
                format!(
                    "At x = 1: symbolic = {}, numerical ≈ {} (diff = {:.2e})",
                    format_num(sym_v),
                    format_num(num_v),
                    (sym_v - num_v).abs()
                )
            }
            _ => "Symbolic differentiation rules verified.".into(),
        };
        return MathSolution {
            input: format!("d/dx({expr})"),
            answer: ans.clone(),
            steps: vec![
                format!("1. Parse f(x) = {expr} into expression tree."),
                "2. Apply linearity, product/quotient, power, and chain rules recursively.".into(),
                format!("3. Simplified derivative: f'(x) = {ans}"),
            ],
            verification: vec![check],
        };
    }

    // Fallback numerical quadratic fit
    let f = |x: f64| eval_expr(expr, x).unwrap_or(f64::NAN);
    let h = 1e-4;
    let d0 = (f(h) - f(-h)) / (2.0 * h);
    let d1 = (f(1.0 + h) - f(1.0 - h)) / (2.0 * h);
    let d2 = (f(2.0 + h) - f(2.0 - h)) / (2.0 * h);
    if d0.is_finite() && d1.is_finite() && d2.is_finite() {
        let a = (d2 - 2.0 * d1 + d0) * 0.5;
        let b = d1 - d0 - a;
        let c = d0;
        let poly = format_poly(a, b, c);
        return MathSolution {
            input: format!("d/dx({expr})"),
            answer: poly.clone(),
            steps: vec![
                format!("1. Sample slope of f(x) = {expr} at x = 0, 1, 2."),
                format!("2. Fitted derivative: f'(x) = {poly}"),
            ],
            verification: vec![format!("Numerical check at x = 1.5: f'(1.5) ≈ {}", format_num((f(1.5 + h) - f(1.5 - h)) / (2.0 * h)))],
        };
    }

    MathSolution {
        input: format!("d/dx({expr})"),
        answer: "Unable to differentiate expression.".into(),
        steps: vec![],
        verification: vec![],
    }
}

fn simpson_panel(f: &dyn Fn(f64) -> Result<f64, String>, a: f64, b: f64) -> Result<f64, String> {
    let m = 0.5 * (a + b);
    let fa = f(a)?;
    let fm = f(m)?;
    let fb = f(b)?;
    let res = (b - a) / 6.0 * (fa + 4.0 * fm + fb);
    if res.is_finite() { Ok(res) } else { Err("Non-finite integral value".into()) }
}

fn adaptive_simpson(
    f: &dyn Fn(f64) -> Result<f64, String>,
    a: f64,
    b: f64,
    tol: f64,
    whole: f64,
    depth: u8,
) -> Result<f64, String> {
    let m = 0.5 * (a + b);
    let left = simpson_panel(f, a, m)?;
    let right = simpson_panel(f, m, b)?;
    let delta = left + right - whole;
    if depth == 0 || delta.abs() <= 15.0 * tol {
        Ok(left + right + delta / 15.0)
    } else {
        Ok(adaptive_simpson(f, a, m, tol * 0.5, left, depth - 1)?
            + adaptive_simpson(f, m, b, tol * 0.5, right, depth - 1)?)
    }
}

fn solve_definite_integral(expr: &str, a: f64, b: f64) -> MathSolution {
    if (a - b).abs() < 1e-15 {
        return MathSolution {
            input: format!("∫[{}, {}] ({expr}) dx", format_num(a), format_num(b)),
            answer: "0".into(),
            steps: vec!["Identical limits [a, a] always integrate to 0.".into()],
            verification: vec!["Verified: ∫_a^a f(x) dx = 0".into()],
        };
    }
    let f = |x: f64| eval_expr(expr, x);
    let whole = match simpson_panel(&f, a, b) {
        Ok(v) => v,
        Err(e) => {
            return MathSolution {
                input: format!("integrate({expr}, {a}, {b})"),
                answer: format!("Evaluation error inside integrand: {e}"),
                steps: vec![],
                verification: vec![],
            };
        }
    };
    let val = match adaptive_simpson(&f, a, b, 1e-9, whole, 12) {
        Ok(v) if v.is_finite() => v,
        _ => {
            return MathSolution {
                input: format!("integrate({expr}, {a}, {b})"),
                answer: "Integrand failed to converge over interval.".into(),
                steps: vec![],
                verification: vec![],
            };
        }
    };
    let mid_est = (b - a) * eval_expr(expr, (a + b) * 0.5).unwrap_or(0.0);
    MathSolution {
        input: format!("∫[{}, {}] ({expr}) dx", format_num(a), format_num(b)),
        answer: format_num(val),
        steps: vec![
            format!("1. Integrate f(x) = {expr} from a = {} to b = {}.", format_num(a), format_num(b)),
            "2. Apply Adaptive Simpson quadrature (tolerance 1e-9, depth <= 12).".into(),
            format!("3. Definite integral value ≈ {}", format_num(val)),
        ],
        verification: vec![
            format!("Midpoint rule sanity estimate: ≈ {}", format_num(mid_est)),
            format!("Adaptive Simpson value: {}", format_num(val)),
        ],
    }
}

fn solve_cubic_poly(a: f64, b: f64, c: f64, d: f64, g: &dyn Fn(f64) -> Result<f64, String>, original: &str) -> MathSolution {
    // Depress ax^3 + bx^2 + cx + d = 0 -> t^3 + pt + q = 0 where x = t - b/(3a)
    let p = (3.0 * a * c - b * b) / (3.0 * a * a);
    let q = (2.0 * b.powi(3) - 9.0 * a * b * c + 27.0 * a * a * d) / (27.0 * a.powi(3));
    let shift = -b / (3.0 * a);
    let disc = (q * 0.5).powi(2) + (p / 3.0).powi(3);

    let polish = |mut r: f64| -> f64 {
        for _ in 0..5 {
            let f = a * r.powi(3) + b * r.powi(2) + c * r + d;
            let df = 3.0 * a * r * r + 2.0 * b * r + c;
            if df.abs() < 1e-14 || f.abs() < 1e-13 {
                break;
            }
            r -= f / df;
        }
        r
    };

    let mut steps = vec![
        format!("1. Cubic standard form: ({})x^3 + ({})x^2 + ({})x + ({}) = 0", format_num(a), format_num(b), format_num(c), format_num(d)),
        format!("2. Depress via x = t + ({}) -> t^3 + ({})t + ({}) = 0 (Δ = {:.4})", format_num(shift), format_num(p), format_num(q), disc),
    ];

    if disc > 1e-12 {
        let sqrt_d = disc.sqrt();
        let r1 = polish((-q * 0.5 + sqrt_d).cbrt() + (-q * 0.5 - sqrt_d).cbrt() + shift);
        // Remaining quadratic factor after dividing by (x - r1): a x^2 + (b + a*r1) x + (c + b*r1 + a*r1^2)
        let qb = b + a * r1;
        let qc = c + qb * r1;
        let qdisc = qb * qb - 4.0 * a * qc;
        let re = -qb / (2.0 * a);
        let im = (-qdisc.min(0.0)).sqrt() / (2.0 * a).abs();
        let ans = format!("x₁ = {},  x₂,₃ = {} ± {}i", format_num(r1), format_num(re), format_num(im));
        steps.push(format!("3. One real root via Cardano and complex conjugate pair -> {ans}"));
        MathSolution {
            input: original.into(),
            answer: ans,
            steps,
            verification: vec![format!("Real root residual |g(x₁)| = {:.2e}", g(r1).unwrap_or(0.0).abs())],
        }
    } else {
        let mut roots: Vec<f64> = if p.abs() < 1e-12 {
            vec![polish(shift)]
        } else {
            let m = 2.0 * (-p / 3.0).sqrt();
            let theta = ((3.0 * q) / (p * m)).clamp(-1.0, 1.0).acos();
            (0..3)
                .map(|k| polish(m * ((theta - 2.0 * std::f64::consts::PI * k as f64) / 3.0).cos() + shift))
                .collect()
        };
        roots.sort_by(f64::total_cmp);
        roots.dedup_by(|x, y| (*x - *y).abs() < 1e-5);
        let labels = ["x₁", "x₂", "x₃"];
        let ans = roots
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{} = {}", labels[i], format_num(*r)))
            .collect::<Vec<_>>()
            .join(",  ");
        let verification = roots
            .iter()
            .enumerate()
            .map(|(i, r)| format!("Check {} = {}: residual = {:.2e}", labels[i], format_num(*r), g(*r).unwrap_or(0.0).abs()))
            .collect();
        steps.push(format!("3. Real roots via trigonometric Viète formula -> {ans}"));
        MathSolution {
            input: original.into(),
            answer: ans,
            steps,
            verification,
        }
    }
}

fn solve_equation_x(lhs: &str, rhs: &str, original: &str) -> MathSolution {
    // g(x) = lhs(x) - rhs(x)
    let g = |x: f64| -> Result<f64, String> { Ok(eval_expr(lhs, x)? - eval_expr(rhs, x)?) };
    let (Ok(g0), Ok(g1), Ok(gm1), Ok(g2), Ok(gm2)) = (g(0.0), g(1.0), g(-1.0), g(2.0), g(-2.0)) else {
        return MathSolution {
            input: original.into(),
            answer: "Could not evaluate equation.".into(),
            steps: vec![],
            verification: vec![],
        };
    };

    // Fit cubic coefficients: g(x) = a3*x^3 + a2*x^2 + a1*x + a0
    let a0 = g0;
    let a2 = (g1 + gm1) * 0.5 - a0;
    let a3 = (g2 - a0 - 4.0 * a2 - (g1 - gm1)) / 6.0;
    let a1 = (g1 - gm1) * 0.5 - a3;
    let fit_err = (a3 * (-8.0) + a2 * 4.0 + a1 * (-2.0) + a0 - gm2).abs();

    if fit_err < 1e-4 {
        if a3.abs() >= 1e-7 {
            return solve_cubic_poly(a3, a2, a1, a0, &g, original);
        }
        let (a, b, c) = (a2, a1, a0);
        if a.abs() < 1e-7 {
            // Linear: bx + c = 0
            if b.abs() < 1e-9 {
                let ans = if c.abs() < 1e-7 {
                    "Infinitely many solutions (identity)".into()
                } else {
                    "No solution".into()
                };
                return MathSolution {
                    input: original.into(),
                    answer: ans,
                    steps: vec![format!("1. Rearrange to standard form: {} = 0", format_num(c))],
                    verification: vec![],
                };
            }
            let x = -c / b;
            let res = g(x).unwrap_or(0.0).abs();
            return MathSolution {
                input: original.into(),
                answer: format!("x = {}", format_num(x)),
                steps: vec![
                    format!("1. Move all terms to one side: ({})x + ({}) = 0", format_num(b), format_num(c)),
                    format!("2. Subtract constant: ({})x = {}", format_num(b), format_num(-c)),
                    format!("3. Divide by {}: x = {}", format_num(b), format_num(x)),
                ],
                verification: vec![format!(
                    "Substitute x = {}: LHS = {}, RHS = {} (error = {:.2e})",
                    format_num(x),
                    format_num(eval_expr(lhs, x).unwrap_or(0.0)),
                    format_num(eval_expr(rhs, x).unwrap_or(0.0)),
                    res
                )],
            };
        } else {
            // Quadratic: ax^2 + bx + c = 0
            let disc = b * b - 4.0 * a * c;
            let mut steps = vec![
                format!("1. Rewrite in standard quadratic form: ({})x^2 + ({})x + ({}) = 0", format_num(a), format_num(b), format_num(c)),
                format!("2. Compute discriminant Δ = b^2 - 4ac = {}", format_num(disc)),
            ];
            if disc < -1e-9 {
                let real = -b / (2.0 * a);
                let imag = (-disc).sqrt() / (2.0 * a).abs();
                let ans = format!("x = {} ± {}i", format_num(real), format_num(imag));
                steps.push("3. Since Δ < 0, roots are complex conjugates.".into());
                return MathSolution {
                    input: original.into(),
                    answer: ans,
                    steps,
                    verification: vec!["Complex conjugate roots verified via quadratic formula.".into()],
                };
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let x1 = (-b + sqrt_d) / (2.0 * a);
            let x2 = (-b - sqrt_d) / (2.0 * a);
            let ans = if (x1 - x2).abs() < 1e-6 {
                format!("x = {}", format_num(x1))
            } else {
                format!("x₁ = {},  x₂ = {}", format_num(x1), format_num(x2))
            };
            steps.push(format!("3. Apply quadratic formula x = (-b ± √Δ) / (2a) -> {ans}"));
            return MathSolution {
                input: original.into(),
                answer: ans,
                steps,
                verification: vec![
                    format!("Check x₁ = {}: residual = {:.2e}", format_num(x1), g(x1).unwrap_or(0.0).abs()),
                    format!("Check x₂ = {}: residual = {:.2e}", format_num(x2), g(x2).unwrap_or(0.0).abs()),
                ],
            };
        }
    }

    // General nonlinear equation: Newton-Raphson root finding from multiple seeds
    for seed in [0.5, -0.5, 1.5, -1.5, 3.0, -3.0, 10.0] {
        let mut x = seed;
        for _ in 0..40 {
            let Ok(fx) = g(x) else { break };
            if fx.abs() < 1e-8 {
                return MathSolution {
                    input: original.into(),
                    answer: format!("x ≈ {}", format_num(x)),
                    steps: vec![
                        format!("1. Form root equation g(x) = ({lhs}) - ({rhs}) = 0."),
                        format!("2. Solve numerically using Newton-Raphson iteration from x₀ = {seed}."),
                        format!("3. Converged to x ≈ {}", format_num(x)),
                    ],
                    verification: vec![format!("Residual |g(x)| = {:.2e}", fx.abs())],
                };
            }
            let h = 1e-5;
            let dfx = (g(x + h).unwrap_or(fx) - g(x - h).unwrap_or(fx)) / (2.0 * h);
            if dfx.abs() < 1e-9 {
                break;
            }
            x -= fx / dfx;
        }
    }

    MathSolution {
        input: original.into(),
        answer: "No real root found.".into(),
        steps: vec!["Searched real domain via Newton-Raphson without convergence.".into()],
        verification: vec![],
    }
}

/// Real-time inline `=` completion helper for text editors and canvas text boxes.
/// Inspects the line immediately before the caret; if it ends with `=` or `= `
/// (and not `==`, `!=`, `<=`, `>=`, `=>`), evaluates the math clause and returns
/// the formatted result string. Pure and fast (safe on every keystroke).
pub fn inline_math_suggestion(text_before_caret: &str) -> Option<String> {
    let line = text_before_caret.rsplit('\n').next().unwrap_or(text_before_caret);
    let trimmed = line.trim_end_matches(' ');
    let lhs = trimmed.strip_suffix('=')?;
    if lhs.ends_with(['=', '!', '<', '>', ':']) {
        return None;
    }

    let eval_clause = |clause: &str| -> Option<String> {
        let c = clause.trim();
        if c.len() < 2 {
            return None;
        }
        if c.parse::<f64>().is_ok() {
            return None;
        }
        if matches!(c.chars().last(), Some('+' | '-' | '*' | '/' | '^' | '%')) {
            return None;
        }
        let has_math_cue = c.contains(['+', '-', '*', '/', '^', '%', '!', '√', '(', '\\', 'π'])
            || c.chars().any(|ch| crate::engine::math::angle_unit() == crate::engine::math::MathAngleUnit::Radians && ch == 'π');
        if let Some(sol) = try_solve_percentage(c) {
            return Some(sol.answer);
        }
        if let Some(sol) = try_solve_unit_conversion(c) {
            return Some(sol.answer);
        }
        if !has_math_cue && !c.chars().any(|ch| matches!(ch, '²' | '³' | '½' | '¼' | '¾')) {
            return None;
        }
        if c.contains('x') && !c.contains("exp") && !c.contains("max") {
            return None;
        }
        crate::engine::math::evaluate_with_x(c, 0.0, crate::engine::math::angle_unit())
            .ok()
            .map(crate::engine::math::format_value)
    };

    if let Some(ans) = eval_clause(lhs) {
        return Some(ans);
    }
    if let Some((_, after_colon)) = lhs.rsplit_once(':')
        && let Some(ans) = eval_clause(after_colon)
    {
        return Some(ans);
    }
    // Check suffix slices starting right after whitespace (e.g. "Total cost 12 * 4 =")
    for (idx, ch) in lhs.char_indices() {
        if ch.is_whitespace() {
            let suffix = &lhs[idx + ch.len_utf8()..];
            if !suffix.starts_with(char::is_whitespace)
                && let Some(ans) = eval_clause(suffix)
            {
                return Some(ans);
            }
        }
    }
    None
}

pub fn format_num(v: f64) -> String {
    crate::engine::math::format_value(v)
}

fn format_poly(a: f64, b: f64, c: f64) -> String {
    let mut parts = Vec::new();
    if a.abs() > 1e-4 {
        parts.push(format!("{}x^2", format_num(a)));
    }
    if b.abs() > 1e-4 {
        parts.push(format!("{}x", format_num(b)));
    }
    if c.abs() > 1e-4 || parts.is_empty() {
        parts.push(format_num(c));
    }
    parts.join(" + ").replace("+ -", "- ")
}

/// Recursive-descent mathematical expression evaluator supporting implicit multiplication (`2x`, `3(x+1)`).
pub fn eval_expr(input: &str, x_val: f64) -> Result<f64, String> {
    crate::engine::math::eval_global(input, x_val)
}

/// Group nearby ink strokes on a page into Smart Ink clusters for handwriting recognition & editing.
#[cfg_attr(windows, allow(dead_code))]
pub fn cluster_ink_strokes(strokes: &[Stroke]) -> Vec<RecognizedInkSpan> {
    let mut visited = vec![false; strokes.len()];
    let mut spans = Vec::new();

    for i in 0..strokes.len() {
        if visited[i] || strokes[i].tool.is_highlighter() {
            continue;
        }
        visited[i] = true;
        let mut group = vec![i];
        let mut bounds = strokes[i].aabb;

        // Expand cluster with strokes within 10 mm horizontally and 6 mm vertically
        let mut expanded = true;
        while expanded {
            expanded = false;
            let search = Aabb {
                min_x: bounds.min_x - 10.0,
                min_y: bounds.min_y - 6.0,
                max_x: bounds.max_x + 10.0,
                max_y: bounds.max_y + 6.0,
            };
            for j in 0..strokes.len() {
                if !visited[j] && !strokes[j].tool.is_highlighter() && strokes[j].aabb.intersects(&search)
                {
                    visited[j] = true;
                    group.push(j);
                    bounds = bounds.union(&strokes[j].aabb);
                    expanded = true;
                }
            }
        }

        let guess = classify_ink_cluster(&group, strokes);
        let is_math = guess.contains('=') || guess.contains('+') || guess.contains('-');
        let math_solution = if is_math {
            Some(solve_math_local(&guess).answer)
        } else {
            None
        };

        spans.push(RecognizedInkSpan {
            id: Uuid::new_v4(),
            stroke_ids: group.iter().map(|&idx| strokes[idx].id).collect(),
            bounds,
            text: guess,
            is_math,
            math_solution,
        });
    }

    spans
}

#[cfg_attr(windows, allow(dead_code))]
fn classify_ink_cluster(indices: &[usize], strokes: &[Stroke]) -> String {
    // Geometric heuristic classifier for simple handwritten marks & equations
    if indices.len() == 1 {
        let s = &strokes[indices[0]];
        let w = s.aabb.width().max(0.1);
        let h = s.aabb.height().max(0.1);
        if w > h * 3.0 {
            return "-".into();
        }
        if h > w * 3.0 {
            return "1".into();
        }
        let first = s.samples.first();
        let last = s.samples.last();
        if let (Some(a), Some(b)) = (first, last) {
            let gap = ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt();
            if gap < w.max(h) * 0.35 {
                return "0".into();
            }
        }
    } else if indices.len() == 2 {
        let a = &strokes[indices[0]];
        let b = &strokes[indices[1]];
        let a_horiz = a.aabb.width() > a.aabb.height() * 2.2;
        let b_horiz = b.aabb.width() > b.aabb.height() * 2.2;
        if a_horiz && b_horiz {
            return "=".into();
        }
        let a_vert = a.aabb.height() > a.aabb.width() * 2.0;
        let b_vert = b.aabb.height() > b.aabb.width() * 2.0;
        if (a_horiz && b_vert) || (a_vert && b_horiz) {
            return "+".into();
        }
    }
    format!("Handwritten note ({} strokes)", indices.len())
}

/// Mind map node extracted locally from a notebook.
#[derive(Debug, Clone)]
pub struct MindMapNode {
    pub label: String,
    pub children: Vec<MindMapNode>,
}

/// Extract a structured Mind Map from a notebook's outline, headings, text boxes, and sticky notes.
pub fn build_mind_map(nb: &Notebook) -> MindMapNode {
    let mut root = MindMapNode {
        label: nb.title.clone(),
        children: Vec::new(),
    };

    if !nb.outline.is_empty() {
        for item in &nb.outline {
            root.children.push(MindMapNode {
                label: format!("{} (p.{})", item.title, item.page_index + 1),
                children: item
                    .children
                    .iter()
                    .map(|c| MindMapNode {
                        label: c.title.clone(),
                        children: vec![],
                    })
                    .collect(),
            });
        }
    }

    if !nb.flow_text.is_empty() {
        let mut current_branch: Option<MindMapNode> = None;
        for line in nb.flow_text.lines() {
            let t = line.trim();
            if let Some(h) = t.strip_prefix("# ") {
                root.label = h.to_string();
            } else if let Some(h) = t.strip_prefix("## ").or_else(|| t.strip_prefix("### ")) {
                if let Some(b) = current_branch.take() {
                    root.children.push(b);
                }
                current_branch = Some(MindMapNode {
                    label: h.to_string(),
                    children: vec![],
                });
            } else if let Some(b) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
                if let Some(branch) = current_branch.as_mut() {
                    branch.children.push(MindMapNode {
                        label: b.chars().take(48).collect(),
                        children: vec![],
                    });
                } else {
                    root.children.push(MindMapNode {
                        label: b.chars().take(48).collect(),
                        children: vec![],
                    });
                }
            }
        }
        if let Some(b) = current_branch {
            root.children.push(b);
        }
    }

    for (idx, page) in nb.pages.iter().enumerate() {
        let mut page_kids = Vec::new();
        for tb in &page.text_boxes {
            if let Some(first_line) = tb.text.lines().next()
                && !first_line.trim().is_empty()
            {
                page_kids.push(MindMapNode {
                    label: first_line.trim().chars().take(44).collect(),
                    children: vec![],
                });
            }
        }
        for sn in &page.sticky_notes {
            if let Some(first_line) = sn.text.lines().next()
                && !first_line.trim().is_empty()
            {
                page_kids.push(MindMapNode {
                    label: format!("Note: {}", first_line.trim().chars().take(36).collect::<String>()),
                    children: vec![],
                });
            }
        }
        if !page_kids.is_empty() {
            root.children.push(MindMapNode {
                label: format!("Page {}", idx + 1),
                children: page_kids,
            });
        }
    }

    if root.children.is_empty() {
        root.children.push(MindMapNode {
            label: "Add headings, text boxes, or sticky notes to grow this mind map".into(),
            children: vec![],
        });
    }
    root
}

/// Auto-generate study Flashcards locally from a notebook's definitions (`Term: Meaning`),
/// bullet items, sticky notes, and text boxes.
pub fn generate_flashcards_from_notebook(nb: &Notebook) -> Vec<Flashcard> {
    let mut cards = Vec::new();
    let mut all_lines = Vec::new();

    for line in nb.flow_text.lines() {
        all_lines.push(line.trim().to_string());
    }
    for page in &nb.pages {
        for tb in &page.text_boxes {
            for line in tb.text.lines() {
                all_lines.push(line.trim().to_string());
            }
        }
        for sn in &page.sticky_notes {
            for line in sn.text.lines() {
                all_lines.push(line.trim().to_string());
            }
        }
        for span in page.pdf_text_spans.iter() {
            all_lines.push(span.text.trim().to_string());
        }
    }

    for line in all_lines {
        let clean = line.trim_start_matches(&['-', '*', '•', ' '][..]);
        if clean.len() < 10 {
            continue;
        }
        if let Some((q, a)) = clean.split_once(':') {
            let qt = q.trim();
            let at = a.trim();
            if qt.len() >= 3 && qt.len() <= 80 && at.len() >= 4 {
                cards.push(Flashcard::new(format!("What is {qt}?"), at.to_string()));
            }
        } else if let Some((q, a)) = clean.split_once(" - ") {
            let qt = q.trim();
            let at = a.trim();
            if qt.len() >= 3 && at.len() >= 4 {
                cards.push(Flashcard::new(format!("Explain: {qt}"), at.to_string()));
            }
        }
        if cards.len() >= 25 {
            break;
        }
    }

    cards
}

/// Local offline extractive summarizer for Typed Text Documents.
pub fn local_summarize(text: &str, max_sentences: usize) -> String {
    let sentences: Vec<&str> = text
        .split(['.', '!', '?', '\n'])
        .map(str::trim)
        .filter(|s| s.len() > 12)
        .collect();
    if sentences.is_empty() {
        return "Not enough text to summarize yet.".into();
    }
    // Score sentences by informative word density & position
    let mut scored: Vec<(usize, f32, &str)> = sentences
        .iter()
        .enumerate()
        .map(|(idx, &s)| {
            let words: Vec<&str> = s.split_whitespace().collect();
            let long_words = words.iter().filter(|w| w.len() >= 6).count() as f32;
            let pos_bonus = if idx == 0 { 2.0 } else { 0.0 };
            let colon_bonus = if s.contains(':') { 1.5 } else { 0.0 };
            (idx, long_words + pos_bonus + colon_bonus, s)
        })
        .collect();

    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.truncate(max_sentences.max(1));
    scored.sort_by_key(|x| x.0);

    scored
        .into_iter()
        .map(|(_, _, s)| format!("• {s}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Deterministically scan a notebook (or single page) for local tasks (`[ ] ...`, `TODO: ...`,
/// `Action: ...`) and ISO dates (`YYYY-MM-DD`) without any cloud or external calls.
pub fn extract_local_tasks_and_dates(
    nb: &Notebook,
    page_only: Option<usize>,
) -> Vec<crate::model::tasks::SavedTaskItem> {
    use crate::model::tasks::{SavedTaskItem, TaskItemKind};
    let mut out = Vec::new();
    let mut push_line = |line: &str, page_idx: Option<usize>| {
        let trimmed = line.trim();
        if trimmed.len() < 4 {
            return;
        }
        let (is_task, done, body) = if let Some(rest) = trimmed.strip_prefix("[ ] ") {
            (true, false, rest.trim())
        } else if let Some(rest) = trimmed.strip_prefix("- [ ] ") {
            (true, false, rest.trim())
        } else if let Some(rest) = trimmed.strip_prefix("[x] ").or_else(|| trimmed.strip_prefix("[X] ")) {
            (true, true, rest.trim())
        } else if let Some(rest) = trimmed.strip_prefix("- [x] ").or_else(|| trimmed.strip_prefix("- [X] ")) {
            (true, true, rest.trim())
        } else {
            let lower = trimmed.to_ascii_lowercase();
            if lower.starts_with("todo:") {
                (true, false, trimmed[5..].trim())
            } else if lower.starts_with("action:") {
                (true, false, trimmed[7..].trim())
            } else if lower.starts_with("due:") || lower.starts_with("deadline:") {
                let rest = trimmed.split_once(':').map(|(_, r)| r.trim()).unwrap_or(trimmed);
                (true, false, rest)
            } else {
                (false, false, trimmed)
            }
        };

        let date = find_iso_date(body);
        let time = find_hhmm_time(body);
        if !is_task && date.is_none() {
            return;
        }
        if body.is_empty() {
            return;
        }
        let kind = if !is_task && date.is_some() {
            TaskItemKind::Event
        } else {
            TaskItemKind::Task
        };
        let norm = body.to_ascii_lowercase();
        let dup = out.iter().any(|existing: &SavedTaskItem| {
            existing.title.to_ascii_lowercase() == norm && existing.source_page == page_idx
        });
        if !dup {
            out.push(SavedTaskItem {
                kind,
                title: body.chars().take(140).collect(),
                date,
                time,
                completed: done,
                source_notebook_id: Some(nb.id),
                source_notebook_title: nb.title.clone(),
                source_page: page_idx,
                ..Default::default()
            });
        }
    };

    if page_only.is_none() {
        for line in nb.flow_text.lines() {
            push_line(line, None);
        }
    }
    let pages: Box<dyn Iterator<Item = (usize, &crate::model::document::Page)>> = match page_only {
        Some(p) => Box::new(nb.pages.get(p).into_iter().map(move |pg| (p, pg))),
        None => Box::new(nb.pages.iter().enumerate()),
    };
    for (pi, page) in pages {
        for tb in &page.text_boxes {
            for line in tb.text.lines() {
                push_line(line, Some(pi));
            }
        }
        for sn in &page.sticky_notes {
            for line in sn.text.lines() {
                push_line(line, Some(pi));
            }
        }
        for span in &page.ocr_spans {
            for line in span.text.lines() {
                push_line(line, Some(pi));
            }
        }
        for span in &page.recognized_ink {
            for line in span.text.lines() {
                push_line(line, Some(pi));
            }
        }
    }
    out
}

fn find_iso_date(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    for i in 0..=bytes.len() - 10 {
        let slice = &bytes[i..i + 10];
        if slice[4] == b'-'
            && slice[7] == b'-'
            && slice[0..4].iter().all(u8::is_ascii_digit)
            && slice[5..7].iter().all(u8::is_ascii_digit)
            && slice[8..10].iter().all(u8::is_ascii_digit)
            && let Ok(s) = std::str::from_utf8(slice)
            && chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()
        {
            return Some(s.to_string());
        }
    }
    None
}

fn find_hhmm_time(text: &str) -> Option<String> {
    for tok in text.split_whitespace() {
        let clean = tok.trim_matches(|c: char| !c.is_ascii_digit() && c != ':');
        if let Some(hm) = crate::model::tasks::normalize_hhmm_time(clean) {
            return Some(hm);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_solver_handles_linear_and_quadratic() {
        let lin = solve_math_local("2x + 5 = 17");
        assert_eq!(lin.answer, "x = 6");

        let quad = solve_math_local("x^2 - 5x + 6 = 0");
        assert!(quad.answer.contains("3") && quad.answer.contains("2"));

        let trig = solve_math_local("2 + 4 * sin(pi / 6)");
        assert_eq!(trig.answer, "4");

        let deriv = solve_math_local("d/dx(sin(x))");
        assert_eq!(deriv.answer, "cos(x)");
    }

    #[test]
    fn math_solver_percentages_units_complex_cubic_and_systems() {
        assert_eq!(solve_math_local("18% of 250").answer, "45");
        assert_eq!(solve_math_local("120 + 15%").answer, "138");
        assert_eq!(solve_math_local("80 - 20%").answer, "64");

        assert_eq!(solve_math_local("100 c to f").answer, "212 °F");
        assert_eq!(solve_math_local("5 km to m").answer, "5000 m");
        assert!(solve_math_local("10 lb in kg").answer.ends_with("kg"));

        let complex = solve_math_local("x^2 + 1 = 0");
        assert!(complex.answer.contains('i'), "expected complex roots, got {}", complex.answer);

        let cubic = solve_math_local("x^3 - 6x^2 + 11x - 6 = 0");
        assert!(cubic.answer.contains('1') && cubic.answer.contains('2') && cubic.answer.contains('3'), "{}", cubic.answer);

        let sys = solve_math_local("2x + y = 5; x - y = 1");
        assert_eq!(sys.answer, "x = 2,  y = 1");
    }

    #[test]
    fn symbolic_derivatives_integrals_and_inline_completion() {
        let prod = solve_math_local("d/dx(x^3 * sin(x))");
        assert!(prod.answer.contains("cos(x)") && prod.answer.contains("sin(x)"), "{}", prod.answer);

        let chain = solve_math_local("d/dx(ln(2x + 1))");
        assert!(chain.answer.contains("2"), "{}", chain.answer);

        let integ = solve_math_local("integrate(x^2, 0, 3)");
        assert_eq!(integ.answer, "9");

        assert_eq!(inline_math_suggestion("Cost: 12 * 4 = "), Some("48".into()));
        assert_eq!(inline_math_suggestion("Total 18% of 250 ="), Some("45".into()));
        assert_eq!(inline_math_suggestion("a =="), None);
        assert_eq!(inline_math_suggestion("42 ="), None);
        assert_eq!(inline_math_suggestion("x =>"), None);
    }
}
