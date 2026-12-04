//! Universal Math & STEM OCR module for `apex-ocr-core`.
//!
//! Handles every branch of mathematics and STEM:
//! - Arithmetic, Algebra & Polynomials
//! - Calculus, Series & Differential Equations (`\int`, `\oint`, `\frac{d}{dx}`, `\partial`, `\nabla`, `\lim`)
//! - Linear Algebra, Matrices, Determinants & Piecewise Systems (`bmatrix`, `pmatrix`, `vmatrix`, `cases`, `aligned`)
//! - Trigonometry & Hyperbolic functions
//! - Set Theory, Logic & Number Systems (`\forall`, `\exists`, `\in`, `\mathbb{R,N,Z,Q,C}`)
//! - Probability & Statistics (`\mathbb{E}`, `\operatorname{Var}`, `\binom`, `\mathcal{N}`)
//! - Chemistry & Stoichiometry (formulas, isotopes, reaction arrows `\rightarrow` / `\rightleftharpoons`, `\Delta H`)
//! - Physics, Vectors & Quantum (`\vec{F}`, `\hbar`, `\epsilon_0`, `\mu_0`, SI units)
//! - Geometry & Number Theory (`\angle`, `\triangle`, `\perp`, `\parallel`, `\pmod`)

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MathDomain {
    ArithmeticAlgebra,
    CalculusDiffEq,
    LinearAlgebraMatrix,
    SetTheoryLogic,
    ProbabilityStats,
    Trigonometry,
    Chemistry,
    PhysicsVectors,
    GeometryNumberTheory,
}

pub fn classify_math_domain(text: &str) -> MathDomain {
    let t = text.trim();
    if t.contains("\\begin{bmatrix}")
        || t.contains("\\begin{pmatrix}")
        || t.contains("\\begin{vmatrix}")
        || t.contains("\\det")
        || t.contains("det(")
        || t.contains("rank(")
        || t.contains("tr(")
    {
        return MathDomain::LinearAlgebraMatrix;
    }
    if t.contains('⇌')
        || t.contains("\\rightleftharpoons")
        || t.contains("pH")
        || t.contains("pKa")
        || t.contains("mol")
        || looks_like_chemistry_reaction(t)
    {
        return MathDomain::Chemistry;
    }
    if [
        "\\int", "\\iint", "\\iiint", "\\oint", "\\lim", "\\partial", "\\nabla", "∫", "∬", "∮",
        "∂", "∇", "dy/dx", "d/dx", "dt", "dx",
    ]
    .iter()
    .any(|k| t.contains(k))
    {
        return MathDomain::CalculusDiffEq;
    }
    if [
        "\\forall", "\\exists", "\\in", "\\notin", "\\subset", "\\subseteq", "\\cup", "\\cap",
        "\\implies", "\\iff", "\\neg", "\\land", "\\lor", "\\mathbb{", "∀", "∃", "∈", "∉", "⊂",
        "⊆", "∪", "∩", "∅", "⇒", "⇔", "¬", "∧", "∨", "ℝ", "ℕ", "ℤ", "ℚ", "ℂ",
    ]
    .iter()
    .any(|k| t.contains(k))
    {
        return MathDomain::SetTheoryLogic;
    }
    if [
        "\\binom", "Var(", "Cov(", "E[", "\\mathbb{E}", "P(", "σ", "\\sigma", "\\mu", "χ²",
        "\\chi^2", "\\mathcal{N}",
    ]
    .iter()
    .any(|k| t.contains(k))
    {
        return MathDomain::ProbabilityStats;
    }
    if [
        "\\sin", "\\cos", "\\tan", "\\cot", "\\sec", "\\csc", "\\arcsin", "\\arccos", "\\arctan",
        "sin(", "cos(", "tan(", "sinh(", "cosh(", "tanh(",
    ]
    .iter()
    .any(|k| t.contains(k))
    {
        return MathDomain::Trigonometry;
    }
    if [
        "\\vec{", "\\hat{", "\\hbar", "ℏ", "ε₀", "μ₀", "\\epsilon_0", "\\mu_0", "Ω", "\\Omega",
        "m/s", "N·m", "J/mol",
    ]
    .iter()
    .any(|k| t.contains(k))
    {
        return MathDomain::PhysicsVectors;
    }
    if ["∠", "△", "⊥", "∥", "≡", "\\angle", "\\triangle", "\\perp", "\\parallel", "\\pmod", "mod "]
        .iter()
        .any(|k| t.contains(k))
    {
        return MathDomain::GeometryNumberTheory;
    }
    MathDomain::ArithmeticAlgebra
}

fn looks_like_chemistry_reaction(t: &str) -> bool {
    let has_arrow = t.contains("->")
        || t.contains("<=>")
        || t.contains('→')
        || t.contains('⇌')
        || t.contains("\\to")
        || t.contains("\\rightarrow");
    if !has_arrow {
        return false;
    }
    t.split_whitespace().any(is_chemical_formula_token)
}

fn is_chemical_formula_token(raw: &str) -> bool {
    let tok = raw.trim_matches(|c: char| matches!(c, '(' | ')' | ',' | '.' | ';' | '+' | '-' | '·'));
    if tok.len() < 2 || tok.len() > 24 {
        return false;
    }
    let bytes = tok.as_bytes();
    if !bytes[0].is_ascii_uppercase() {
        return false;
    }
    let has_digit = tok.chars().any(|c| c.is_ascii_digit() || "₀₁₂₃₄₅₆₇₈₉".contains(c));
    let all_valid = tok
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "()[]₀₁₂₃₄₅₆₇₈₉⁺⁻+-".contains(c));
    has_digit && all_valid && tok.chars().any(|c| c.is_ascii_uppercase())
}

pub fn is_formula_text(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() {
        return false;
    }
    if [
        "\\frac", "\\dfrac", "\\sqrt", "\\sum", "\\int", "\\iint", "\\oint", "\\prod", "\\lim",
        "\\begin{", "\\alpha", "\\beta", "\\gamma", "\\theta", "\\lambda", "\\sigma", "\\Delta",
        "\\Sigma", "\\Omega", "\\vec", "\\hat", "\\cdot", "\\times", "\\partial", "\\nabla",
        "\\forall", "\\exists", "\\mathbb{", "\\binom", "\\rightarrow", "\\rightleftharpoons",
    ]
    .iter()
    .any(|cmd| t.contains(cmd))
    {
        return true;
    }

    let math_chars = [
        '=', '∑', '∫', '∬', '∭', '∮', '∏', '√', '∛', '±', '∓', '≤', '≥', '≠', '≈', '≡', '∝',
        '∞', '∈', '∉', '⊂', '⊆', '⊃', '⊇', '∪', '∩', '∅', '∀', '∃', '¬', '∧', '∨', '→', '←',
        '↔', '⇒', '⇔', '⇌', '∂', '∇', '×', '÷', '·', '⊥', '∥', '∠', '△', 'ℏ',
        'ℝ', 'ℕ', 'ℤ', 'ℚ', 'ℂ',
        'α', 'β', 'γ', 'δ', 'ε', 'ζ', 'η', 'θ', 'κ', 'λ', 'μ', 'ν', 'ξ', 'π', 'ρ', 'σ', 'τ',
        'φ', 'χ', 'ψ', 'ω', 'Γ', 'Δ', 'Θ', 'Λ', 'Ξ', 'Π', 'Σ', 'Φ', 'Ψ', 'Ω',
        '^', '²', '³', '⁴', '₀', '₁', '₂', '₃',
    ];
    let math_count = t.chars().filter(|c| math_chars.contains(c)).count();
    let has_rel = t.contains('=')
        || t.contains('≈')
        || t.contains('≡')
        || t.contains('≤')
        || t.contains('≥')
        || t.contains('≠')
        || t.contains("<=")
        || t.contains(">=")
        || t.contains("!=");
    let has_chem = looks_like_chemistry_reaction(t);
    let has_math_fn = [
        "sin(", "cos(", "tan(", "cot(", "sec(", "csc(", "sinh(", "cosh(", "tanh(", "arcsin(",
        "arccos(", "arctan(", "ln(", "log(", "log_", "exp(", "lim", "det(", "rank(", "tr(",
        "Var(", "Cov(", "E[", "P(", "gcd(", "lcm(", "mod ", "f(x)", "g(x)", "h(x)", "dy/dx",
        "d/dx", "pH", "pKa", "sqrt(",
    ]
    .iter()
    .any(|f| t.contains(f));
    let word_count = t.split_whitespace().count();
    let prose_words = t
        .split_whitespace()
        .filter(|w| {
            let clean = w.trim_matches(|c: char| !c.is_alphabetic());
            clean.chars().count() >= 4
                && clean.chars().all(|c| c.is_alphabetic())
                && !matches!(
                    clean.to_ascii_lowercase().as_str(),
                    "sqrt" | "frac" | "cosh" | "sinh" | "tanh" | "arcsin" | "arccos" | "arctan"
                        | "rank" | "span" | "null" | "grad" | "curl" | "const" | "true" | "false"
                )
        })
        .count();

    has_chem
        || (math_count >= 2 && prose_words <= 2)
        || (has_math_fn && prose_words <= 2 && word_count <= 12)
        || (has_rel
            && word_count <= 11
            && prose_words <= 2
            && t.chars().any(|c| c.is_ascii_digit() || "^_/*+-()[]{}".contains(c)))
}

pub fn reconstruct_multiline_math(lines: &[&str]) -> Option<String> {
    if lines.len() < 2 {
        return None;
    }
    let trimmed: Vec<&str> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    if trimmed.len() < 2 {
        return None;
    }

    let matrix_env = if trimmed.iter().all(|l| l.starts_with('[') && l.ends_with(']')) {
        Some(("bmatrix", '[', ']'))
    } else if trimmed.iter().all(|l| l.starts_with('(') && l.ends_with(')')) {
        Some(("pmatrix", '(', ')'))
    } else if trimmed.iter().all(|l| l.starts_with('|') && l.ends_with('|') && l.len() >= 3) {
        Some(("vmatrix", '|', '|'))
    } else {
        None
    };

    if let Some((env, open, close)) = matrix_env {
        let mut parsed_rows: Vec<Vec<String>> = Vec::with_capacity(trimmed.len());
        for row in &trimmed {
            let inner = row[open.len_utf8()..row.len() - close.len_utf8()].trim();
            let cells: Vec<String> = inner
                .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
                .filter(|c| !c.is_empty())
                .map(text_to_canonical_latex)
                .collect();
            if cells.len() < 2 {
                parsed_rows.clear();
                break;
            }
            parsed_rows.push(cells);
        }
        if parsed_rows.len() >= 2 {
            let body = parsed_rows
                .iter()
                .map(|r| r.join(" & "))
                .collect::<Vec<_>>()
                .join(" \\\\ ");
            return Some(format!("\\begin{{{env}}} {body} \\end{{{env}}}"));
        }
    }

    if trimmed[0].contains('{')
        && (trimmed[0].contains("if ") || trimmed[1].contains("if ") || trimmed[1].contains("otherwise") || trimmed[1].contains("falls "))
    {
        let (lhs, first_case) = match trimmed[0].split_once('{') {
            Some((l, r)) => (l.trim(), r.trim()),
            None => ("", trimmed[0]),
        };
        let mut cases = Vec::with_capacity(trimmed.len());
        if !first_case.is_empty() {
            cases.push(format_case_row(first_case));
        }
        for row in &trimmed[1..] {
            cases.push(format_case_row(row.trim_start_matches('{').trim()));
        }
        let body = cases.join(" \\\\ ");
        return if lhs.is_empty() {
            Some(format!("\\begin{{cases}} {body} \\end{{cases}}"))
        } else {
            Some(format!("{} \\begin{{cases}} {body} \\end{{cases}}", text_to_canonical_latex(lhs)))
        };
    }

    if trimmed.iter().all(|l| l.contains('=')) {
        let aligned_rows: Vec<String> = trimmed
            .iter()
            .map(|l| {
                if let Some((left, right)) = l.split_once('=') {
                    format!("{} &= {}", text_to_canonical_latex(left.trim()), text_to_canonical_latex(right.trim()))
                } else {
                    text_to_canonical_latex(l)
                }
            })
            .collect();
        return Some(format!("\\begin{{aligned}} {} \\end{{aligned}}", aligned_rows.join(" \\\\ ")));
    }

    None
}

fn format_case_row(row: &str) -> String {
    for kw in [" if ", " for ", " falls ", " wenn ", " si "] {
        if let Some((expr, cond)) = row.split_once(kw) {
            return format!(
                "{} & \\text{{{}}} {}",
                text_to_canonical_latex(expr.trim()),
                kw.trim(),
                text_to_canonical_latex(cond.trim())
            );
        }
    }
    text_to_canonical_latex(row)
}

pub fn text_to_canonical_latex(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return s;
    }
    let is_chem = looks_like_chemistry_reaction(&s);

    for (open, close) in [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")] {
        if s.len() > open.len() + close.len() && s.starts_with(open) && s.ends_with(close) {
            s = s[open.len()..s.len() - close.len()].trim().to_string();
        }
    }

    const UNI_MAP: &[(&str, &str)] = &[
        ("∬", "\\iint "),
        ("∭", "\\iiint "),
        ("∮", "\\oint "),
        ("∫", "\\int "),
        ("∑", "\\sum "),
        ("∏", "\\prod "),
        ("√", "\\sqrt"),
        ("±", "\\pm "),
        ("∓", "\\mp "),
        ("≤", "\\le "),
        ("≥", "\\ge "),
        ("≠", "\\ne "),
        ("≈", "\\approx "),
        ("≡", "\\equiv "),
        ("∝", "\\propto "),
        ("∞", "\\infty "),
        ("∈", "\\in "),
        ("∉", "\\notin "),
        ("⊆", "\\subseteq "),
        ("⊇", "\\supseteq "),
        ("⊂", "\\subset "),
        ("⊃", "\\supset "),
        ("∪", "\\cup "),
        ("∩", "\\cap "),
        ("∅", "\\emptyset "),
        ("∀", "\\forall "),
        ("∃", "\\exists "),
        ("¬", "\\neg "),
        ("∧", "\\land "),
        ("∨", "\\lor "),
        ("⇌", "\\rightleftharpoons "),
        ("⇔", "\\Leftrightarrow "),
        ("⇒", "\\Rightarrow "),
        ("↔", "\\leftrightarrow "),
        ("→", "\\rightarrow "),
        ("←", "\\leftarrow "),
        ("∂", "\\partial "),
        ("∇", "\\nabla "),
        ("×", "\\times "),
        ("÷", "\\div "),
        ("·", "\\cdot "),
        ("⊥", "\\perp "),
        ("∥", "\\parallel "),
        ("∠", "\\angle "),
        ("△", "\\triangle "),
        ("ℏ", "\\hbar "),
        ("ℝ", "\\mathbb{R}"),
        ("ℕ", "\\mathbb{N}"),
        ("ℤ", "\\mathbb{Z}"),
        ("ℚ", "\\mathbb{Q}"),
        ("ℂ", "\\mathbb{C}"),
        ("α", "\\alpha "),
        ("β", "\\beta "),
        ("γ", "\\gamma "),
        ("δ", "\\delta "),
        ("ε", "\\epsilon "),
        ("ζ", "\\zeta "),
        ("η", "\\eta "),
        ("θ", "\\theta "),
        ("κ", "\\kappa "),
        ("λ", "\\lambda "),
        ("μ", "\\mu "),
        ("ν", "\\nu "),
        ("ξ", "\\xi "),
        ("π", "\\pi "),
        ("ρ", "\\rho "),
        ("σ", "\\sigma "),
        ("τ", "\\tau "),
        ("φ", "\\phi "),
        ("χ", "\\chi "),
        ("ψ", "\\psi "),
        ("ω", "\\omega "),
        ("Γ", "\\Gamma "),
        ("Δ", "\\Delta "),
        ("Θ", "\\Theta "),
        ("Λ", "\\Lambda "),
        ("Ξ", "\\Xi "),
        ("Π", "\\Pi "),
        ("Σ", "\\Sigma "),
        ("Φ", "\\Phi "),
        ("Ψ", "\\Psi "),
        ("Ω", "\\Omega "),
        ("²", "^2"),
        ("³", "^3"),
        ("⁴", "^4"),
        ("⁰", "^0"),
        ("¹", "^1"),
        ("₀", "_0"),
        ("₁", "_1"),
        ("₂", "_2"),
        ("₃", "_3"),
        ("₄", "_4"),
        ("₅", "_5"),
        ("₆", "_6"),
        ("₇", "_7"),
        ("₈", "_8"),
        ("₉", "_9"),
    ];
    for &(uni, tex) in UNI_MAP {
        if s.contains(uni) {
            s = s.replace(uni, tex);
        }
    }

    for (bad, good) in [
        ("<=>", if is_chem { "\\rightleftharpoons " } else { "\\Leftrightarrow " }),
        ("=>", "\\Rightarrow "),
        ("->", if is_chem { "\\rightarrow " } else { "\\to " }),
        ("<=", "\\le "),
        (">=", "\\ge "),
        ("!=", "\\ne "),
        ("+/-", "\\pm "),
        ("...", "\\dots "),
    ] {
        if s.contains(bad) {
            s = s.replace(bad, good);
        }
    }

    while let Some(pos) = s.find("sqrt(") {
        if pos > 0 && s.as_bytes()[pos - 1] == b'\\' {
            break;
        }
        let after = &s[pos + 5..];
        let Some(close) = after.find(')') else { break };
        let inner = &after[..close];
        s = format!("{}\\sqrt{{{inner}}}{}", &s[..pos], &after[close + 1..]);
    }

    if is_chem {
        let converted: Vec<String> = s
            .split_whitespace()
            .map(|tok| {
                if is_chemical_formula_token(tok) {
                    format_chemical_token_latex(tok)
                } else {
                    tok.to_owned()
                }
            })
            .collect();
        s = converted.join(" ");
    }

    for op in [
        "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh", "sin", "cos", "tan", "cot", "sec",
        "csc", "log", "ln", "exp", "lim", "det", "max", "min", "sup", "inf", "gcd",
    ] {
        for wrap in ["\\mathrm", "\\text", "\\operatorname"] {
            let pat = format!("{wrap}{{{op}}}");
            if s.contains(&pat) {
                s = s.replace(&pat, &format!("\\{op}"));
            }
        }
        let bare = format!("{op}(");
        let mac = format!("\\{op}(");
        if s.contains(&bare) && !s.contains(&mac) {
            s = s.replace(&bare, &mac);
        }
    }

    crate::seq2seq::normalize_math_latex(&s)
}

fn format_chemical_token_latex(tok: &str) -> String {
    let mut out = String::from("\\mathrm{");
    let chars: Vec<char> = tok.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_ascii_digit() && i > 0 && (chars[i - 1].is_ascii_alphabetic() || chars[i - 1] == ')') {
            out.push('_');
            out.push(ch);
        } else {
            out.push(ch);
        }
        i += 1;
    }
    out.push('}');
    out
}

pub fn wrap_inline_math(paragraph: &str) -> String {
    if paragraph.contains('$') || paragraph.contains("\\(") || paragraph.len() < 5 {
        return paragraph.to_owned();
    }
    if paragraph.contains("://") || paragraph.contains('@') {
        return paragraph.to_owned();
    }
    let tokens: Vec<&str> = paragraph.split_whitespace().collect();
    if tokens.len() < 3 {
        return paragraph.to_owned();
    }

    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    while i < tokens.len() {
        if i + 2 < tokens.len()
            && matches!(tokens[i + 1], "=" | "≈" | "≤" | "≥" | "≠" | "→" | "⇌" | "->")
            && is_inline_math_atom(tokens[i])
            && is_inline_math_atom(tokens[i + 2])
        {
            let mut end = i + 3;
            while end + 1 < tokens.len()
                && matches!(tokens[end], "+" | "-" | "*" | "/" | "·" | "×" | "=" | "→" | "->")
                && is_inline_math_atom(tokens[end + 1])
            {
                end += 2;
            }
            let raw_expr = tokens[i..end].join(" ");
            let (expr_core, trail_punct) = strip_trailing_sentence_punct(&raw_expr);
            let tex = text_to_canonical_latex(expr_core);
            out.push(format!("${tex}${trail_punct}"));
            i = end;
        } else {
            out.push(tokens[i].to_owned());
            i += 1;
        }
    }
    out.join(" ")
}

fn is_inline_math_atom(tok: &str) -> bool {
    let clean = tok.trim_matches(|c: char| matches!(c, ',' | '.' | ';' | ':'));
    if clean.is_empty() || clean.len() > 24 {
        return false;
    }
    if clean.len() == 1 && clean.chars().all(|c| c.is_alphabetic() || c.is_ascii_digit()) {
        return true;
    }
    clean.chars().any(|c| {
        c.is_ascii_digit()
            || matches!(
                c,
                '^' | '_' | '(' | ')' | '/' | '+' | '-' | '*' | '²' | '³' | '√' | 'π' | 'α' | 'β'
                    | 'θ' | 'λ' | 'Δ' | 'Σ' | 'Ω'
            )
    })
}

fn strip_trailing_sentence_punct(s: &str) -> (&str, &str) {
    if let Some(last) = s.chars().last()
        && matches!(last, '.' | ',' | ';' | ':')
    {
        let cut = s.len() - last.len_utf8();
        return (&s[..cut], &s[cut..]);
    }
    (s, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_all_math_domains_matrices_chemistry_and_inline_wrapping() {
        assert_eq!(classify_math_domain("∫_0^∞ e^{-x^2} dx"), MathDomain::CalculusDiffEq);
        assert_eq!(classify_math_domain("∀x ∈ ℝ, x² ≥ 0"), MathDomain::SetTheoryLogic);
        assert_eq!(classify_math_domain("2 H2 + O2 -> 2 H2O"), MathDomain::Chemistry);
        assert_eq!(classify_math_domain(r"\begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix}"), MathDomain::LinearAlgebraMatrix);

        let mat = reconstruct_multiline_math(&["[1 2]", "[3 4]"]).unwrap();
        assert_eq!(mat, r"\begin{bmatrix} 1 & 2 \\ 3 & 4 \end{bmatrix}");

        let sys = reconstruct_multiline_math(&["x + y = 5", "2x - y = 1"]).unwrap();
        assert!(sys.contains("\\begin{aligned}") && sys.contains("x + y &= 5"));

        let chem = text_to_canonical_latex("2 H2 + O2 -> 2 H2O");
        assert!(chem.contains("\\mathrm{H_2}") && chem.contains("\\rightarrow") && chem.contains("\\mathrm{H_2O}"));

        let calc = text_to_canonical_latex("∀x ∈ ℝ: sqrt(x² + 1) ≥ 1");
        assert!(calc.contains("\\forall") && calc.contains("\\mathbb{R}") && calc.contains("\\sqrt{x^2 + 1}"));

        let inline = wrap_inline_math("Einstein showed E = mc^2 in relativity.");
        assert_eq!(inline, "Einstein showed $E = mc^2$ in relativity.");
    }
}
