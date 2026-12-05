//! Section 18: Deterministic, locale-aware numerical and filename presentation.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NumberLocale {
    #[default]
    EnUs,
    DeCh,
    DeDe,
    FrCh,
}

impl NumberLocale {
    pub const fn thousands_sep(self) -> &'static str {
        match self {
            Self::EnUs => ",",
            Self::DeCh => "\u{2019}", // Swiss apostrophe
            Self::DeDe => ".",
            Self::FrCh => "\u{202F}", // Narrow no-break space
        }
    }

    pub const fn decimal_sep(self) -> char {
        match self {
            Self::EnUs | Self::DeCh => '.',
            Self::DeDe | Self::FrCh => ',',
        }
    }
}

/// Format a signed integer with locale thousands separators without altering underlying data.
pub fn format_grouped_int(value: i64, locale: NumberLocale) -> String {
    let neg = value < 0;
    let digits = value.unsigned_abs().to_string();
    let sep = locale.thousands_sep();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push_str(sep);
        }
        out.push(ch);
    }
    out
}

/// Format a floating-point number with consistent decimal precision and locale separators.
pub fn format_decimal(value: f64, decimals: usize, locale: NumberLocale) -> String {
    if !value.is_finite() {
        return "—".into();
    }
    let precision = decimals.min(12);
    let formatted = format!("{:.*}", precision, value.abs());
    let (whole, frac) = formatted
        .split_once('.')
        .map_or((formatted.as_str(), ""), |(w, f)| (w, f));
    let sep = locale.thousands_sep();
    let mut out = String::with_capacity(formatted.len() + whole.len() / 3 + 2);
    if value.is_sign_negative() && value != 0.0 {
        out.push('-');
    }
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push_str(sep);
        }
        out.push(ch);
    }
    if !frac.is_empty() {
        out.push(locale.decimal_sep());
        out.push_str(frac);
    }
    out
}

/// Format a ratio in `0.0..=1.0` as a consistent percentage with unit (e.g. `75.0%`).
pub fn format_percent(ratio: f64, decimals: usize, locale: NumberLocale) -> String {
    format!("{}%", format_decimal(ratio * 100.0, decimals, locale))
}

/// Format byte sizes with clear binary units (`B`, `KiB`, `MiB`, `GiB`).
pub fn format_bytes(bytes: u64, locale: NumberLocale) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{} B", format_grouped_int(bytes as i64, locale))
    } else if b < MIB {
        format!("{} KiB", format_decimal(b / KIB, 1, locale))
    } else if b < GIB {
        format!("{} MiB", format_decimal(b / MIB, 2, locale))
    } else {
        format!("{} GiB", format_decimal(b / GIB, 2, locale))
    }
}

/// Fixed-width tabular clock duration (`MM:SS` or `HH:MM:SS`) so timers never jitter.
pub fn format_duration_clock(total_seconds: u64) -> String {
    let hours = total_seconds / 3600;
    let mins = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Middle-truncate long filenames while keeping the extension visible
/// (e.g. `lecture_notes_thermodynamics_2026.nsn` -> `lecture_no…2026.nsn`).
pub fn middle_truncate(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars < 4 {
        return text.to_owned();
    }
    let ext_len = text
        .rsplit_once('.')
        .map(|(_, ext)| ext.chars().count() + 1)
        .filter(|&len| len > 1 && len + 3 < max_chars)
        .unwrap_or(0);
    let tail_len = if ext_len > 0 {
        (ext_len + 4).min(max_chars / 2)
    } else {
        (max_chars - 1) / 2
    };
    let head_len = max_chars.saturating_sub(tail_len + 1);
    let mut out = String::with_capacity(text.len());
    for &c in &chars[..head_len] {
        out.push(c);
    }
    out.push('…');
    for &c in &chars[chars.len() - tail_len..] {
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_formatting_and_clocks_are_deterministic() {
        assert_eq!(format_grouped_int(1_250_000, NumberLocale::EnUs), "1,250,000");
        assert_eq!(format_grouped_int(1_250_000, NumberLocale::DeCh), "1\u{2019}250\u{2019}000");
        assert_eq!(format_decimal(1234.5, 2, NumberLocale::DeDe), "1.234,50");
        assert_eq!(format_percent(0.875, 1, NumberLocale::EnUs), "87.5%");
        assert_eq!(format_bytes(1_572_864, NumberLocale::EnUs), "1.50 MiB");
        assert_eq!(format_duration_clock(125), "02:05");
        assert_eq!(format_duration_clock(3661), "01:01:01");
    }

    #[test]
    fn middle_truncate_preserves_extensions() {
        let s = middle_truncate("lecture_notes_thermodynamics_2026.notesysnote", 24);
        assert!(s.ends_with(".notesysnote"));
        assert!(s.contains('…'));
        assert!(s.chars().count() <= 24);
    }
}
