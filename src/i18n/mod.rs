//! NoteSys Internationalization & Localization Engine (57 BCP-47 locales across 50 languages).
//!
//! Features:
//! - Automatic OS system language detection on Windows (Registry `LocaleName` / `NOTESYS_LANG`)
//!   and Unix/Linux/macOS (`LC_ALL` / `LC_MESSAGES` / `LANG` / `LANGUAGE`), with regional fallback.
//! - Official Unicode CLDR cardinal plural categories (`Zero`, `One`, `Two`, `Few`, `Many`, `Other`).
//! - Regional number & date formatting (US `1,000.50` / `MM/DD/YYYY`, UK `DD/MM/YYYY`,
//!   Germany `1.000,50` / `DD.MM.YYYY`, Switzerland `1'000.50` / `DD.MM.YYYY` with zero `ß`,
//!   France `1 000,50`, Japan/China/Korea `YYYY/MM/DD`, etc.).
//! - RTL layout mirroring (`ar`, `he`, `ur`, `fa`), directional navigation chevrons, and tall-script
//!   line-height / wide-glyph fallback triggers.

pub mod catalog;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

pub use catalog::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Locale {
    EnUs = 0,
    EnGb = 1,
    ZhCn = 2,
    ZhTw = 3,
    ZhHk = 4,
    EsEs = 5,
    EsMx = 6,
    Es419 = 7,
    Ar = 8,
    FrFr = 9,
    FrCa = 10,
    DeDe = 11,
    DeCh = 12,
    Ja = 13,
    Ko = 14,
    PtBr = 15,
    PtPt = 16,
    Hi = 17,
    Id = 18,
    Ru = 19,
    Tr = 20,
    Vi = 21,
    Th = 22,
    Bn = 23,
    Ur = 24,
    Ms = 25,
    Fil = 26,
    It = 27,
    Nl = 28,
    Sv = 29,
    Nb = 30,
    Da = 31,
    Fi = 32,
    El = 33,
    Ca = 34,
    Pl = 35,
    Uk = 36,
    Ro = 37,
    Cs = 38,
    Hu = 39,
    Bg = 40,
    Hr = 41,
    Sr = 42,
    Sk = 43,
    Sl = 44,
    Ta = 45,
    Te = 46,
    Mr = 47,
    Gu = 48,
    Pa = 49,
    Fa = 50,
    He = 51,
    Sw = 52,
    Ha = 53,
    Am = 54,
    Af = 55,
    Kk = 56,
}

impl Locale {
    pub const ALL: [Self; 57] = [
        Self::EnUs, Self::EnGb, Self::ZhCn, Self::ZhTw, Self::ZhHk,
        Self::EsEs, Self::EsMx, Self::Es419, Self::Ar, Self::FrFr,
        Self::FrCa, Self::DeDe, Self::DeCh, Self::Ja, Self::Ko,
        Self::PtBr, Self::PtPt, Self::Hi, Self::Id, Self::Ru,
        Self::Tr, Self::Vi, Self::Th, Self::Bn, Self::Ur,
        Self::Ms, Self::Fil, Self::It, Self::Nl, Self::Sv,
        Self::Nb, Self::Da, Self::Fi, Self::El, Self::Ca,
        Self::Pl, Self::Uk, Self::Ro, Self::Cs, Self::Hu,
        Self::Bg, Self::Hr, Self::Sr, Self::Sk, Self::Sl,
        Self::Ta, Self::Te, Self::Mr, Self::Gu, Self::Pa,
        Self::Fa, Self::He, Self::Sw, Self::Ha, Self::Am,
        Self::Af, Self::Kk,
    ];

    fn from_index(idx: u8) -> Self {
        Self::ALL.get(usize::from(idx)).copied().unwrap_or(Self::EnUs)
    }

    /// Canonical BCP-47 tag stored in Preferences and `.notesysnote` manifests.
    pub fn bcp47(self) -> &'static str {
        match self {
            Self::EnUs => "en-US",
            Self::EnGb => "en-GB",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::ZhHk => "zh-HK",
            Self::EsEs => "es-ES",
            Self::EsMx => "es-MX",
            Self::Es419 => "es-419",
            Self::Ar => "ar",
            Self::FrFr => "fr-FR",
            Self::FrCa => "fr-CA",
            Self::DeDe => "de-DE",
            Self::DeCh => "de-CH",
            Self::Ja => "ja",
            Self::Ko => "ko",
            Self::PtBr => "pt-BR",
            Self::PtPt => "pt-PT",
            Self::Hi => "hi",
            Self::Id => "id",
            Self::Ru => "ru",
            Self::Tr => "tr",
            Self::Vi => "vi",
            Self::Th => "th",
            Self::Bn => "bn",
            Self::Ur => "ur",
            Self::Ms => "ms",
            Self::Fil => "fil",
            Self::It => "it",
            Self::Nl => "nl",
            Self::Sv => "sv",
            Self::Nb => "nb",
            Self::Da => "da",
            Self::Fi => "fi",
            Self::El => "el",
            Self::Ca => "ca",
            Self::Pl => "pl",
            Self::Uk => "uk",
            Self::Ro => "ro",
            Self::Cs => "cs",
            Self::Hu => "hu",
            Self::Bg => "bg",
            Self::Hr => "hr",
            Self::Sr => "sr",
            Self::Sk => "sk",
            Self::Sl => "sl",
            Self::Ta => "ta",
            Self::Te => "te",
            Self::Mr => "mr",
            Self::Gu => "gu",
            Self::Pa => "pa",
            Self::Fa => "fa",
            Self::He => "he",
            Self::Sw => "sw",
            Self::Ha => "ha",
            Self::Am => "am",
            Self::Af => "af",
            Self::Kk => "kk",
        }
    }

    /// Native endonym + English disambiguator shown in the Language selector.
    pub fn native_name(self) -> &'static str {
        match self {
            Self::EnUs => "English (United States)",
            Self::EnGb => "English (United Kingdom)",
            Self::ZhCn => "中文（简体） · Chinese (Simplified)",
            Self::ZhTw => "中文（繁體，台灣） · Chinese (Traditional, TW)",
            Self::ZhHk => "中文（繁體，香港） · Chinese (Traditional, HK)",
            Self::EsEs => "Español (España)",
            Self::EsMx => "Español (México)",
            Self::Es419 => "Español (Latinoamérica)",
            Self::Ar => "العربية · Arabic",
            Self::FrFr => "Français (France)",
            Self::FrCa => "Français (Canada)",
            Self::DeDe => "Deutsch (Deutschland)",
            Self::DeCh => "Deutsch (Schweiz)",
            Self::Ja => "日本語 · Japanese",
            Self::Ko => "한국어 · Korean",
            Self::PtBr => "Português (Brasil)",
            Self::PtPt => "Português (Portugal)",
            Self::Hi => "हिन्दी · Hindi",
            Self::Id => "Bahasa Indonesia",
            Self::Ru => "Русский · Russian",
            Self::Tr => "Türkçe · Turkish",
            Self::Vi => "Tiếng Việt · Vietnamese",
            Self::Th => "ไทย · Thai",
            Self::Bn => "বাংলা · Bengali",
            Self::Ur => "اردو · Urdu",
            Self::Ms => "Bahasa Melayu · Malay",
            Self::Fil => "Filipino / Tagalog",
            Self::It => "Italiano · Italian",
            Self::Nl => "Nederlands · Dutch",
            Self::Sv => "Svenska · Swedish",
            Self::Nb => "Norsk (Bokmål) · Norwegian",
            Self::Da => "Dansk · Danish",
            Self::Fi => "Suomi · Finnish",
            Self::El => "Ελληνικά · Greek",
            Self::Ca => "Català · Catalan",
            Self::Pl => "Polski · Polish",
            Self::Uk => "Українська · Ukrainian",
            Self::Ro => "Română · Romanian",
            Self::Cs => "Čeština · Czech",
            Self::Hu => "Magyar · Hungarian",
            Self::Bg => "Български · Bulgarian",
            Self::Hr => "Hrvatski · Croatian",
            Self::Sr => "Српски · Serbian",
            Self::Sk => "Slovenčina · Slovak",
            Self::Sl => "Slovenščina · Slovenian",
            Self::Ta => "தமிழ் · Tamil",
            Self::Te => "తెలుగు · Telugu",
            Self::Mr => "मराठी · Marathi",
            Self::Gu => "ગુજરાતી · Gujarati",
            Self::Pa => "ਪੰਜਾਬੀ · Punjabi",
            Self::Fa => "فارسی · Persian",
            Self::He => "עברית · Hebrew",
            Self::Sw => "Kiswahili · Swahili",
            Self::Ha => "Hausa",
            Self::Am => "አማርኛ · Amharic",
            Self::Af => "Afrikaans",
            Self::Kk => "Қазақша · Kazakh",
        }
    }

    /// True for Right-to-Left scripts (Arabic, Hebrew, Urdu, Persian) requiring mirrored UI layout.
    pub fn is_rtl(self) -> bool {
        matches!(self, Self::Ar | Self::He | Self::Ur | Self::Fa)
    }

    /// True when the locale needs extended system fallback fonts beyond Latin NoteSys Sans.
    pub fn needs_wide_fonts(self) -> bool {
        matches!(
            self,
            Self::ZhCn | Self::ZhTw | Self::ZhHk | Self::Ja | Self::Ko
            | Self::Ar | Self::Ur | Self::Fa | Self::He
            | Self::Hi | Self::Mr | Self::Bn | Self::Ta | Self::Te | Self::Gu | Self::Pa
            | Self::Th | Self::Am | Self::Ru | Self::Uk | Self::Bg | Self::Sr | Self::Kk | Self::El
        )
    }

    /// Extra vertical breathing room for tall diacritics/vowels (Arabic, Thai, Indic, Ethiopic).
    #[allow(dead_code)]
    pub fn line_height_factor(self) -> f32 {
        match self {
            Self::Ar | Self::Ur | Self::Fa | Self::Th | Self::Hi | Self::Mr | Self::Bn
            | Self::Ta | Self::Te | Self::Gu | Self::Pa | Self::Am => 1.25,
            Self::ZhCn | Self::ZhTw | Self::ZhHk | Self::Ja | Self::Ko => 1.15,
            _ => 1.0,
        }
    }

    /// Parse any BCP-47 / POSIX tag (`"de_CH.UTF-8"`, `"zh-Hant-HK"`, `"es-AR"`, `"tl-PH"`, `"nb-NO"`)
    /// into the closest supported NoteSys [`Locale`].
    pub fn from_bcp47(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("C") || trimmed.eq_ignore_ascii_case("POSIX") {
            return None;
        }
        // Strip POSIX encoding (`.UTF-8`) and modifier (`@euro`), take first item from `LANGUAGE` lists (`de_CH:de:en`).
        let first = trimmed.split(':').next().unwrap_or(trimmed);
        let no_enc = first.split('.').next().unwrap_or(first);
        let no_mod = no_enc.split('@').next().unwrap_or(no_enc);
        let norm = no_mod.replace('_', "-").to_ascii_lowercase();
        let parts: Vec<&str> = norm.split('-').filter(|s| !s.is_empty()).collect();
        let lang = *parts.first()?;
        let sub1 = parts.get(1).copied().unwrap_or("");
        let sub2 = parts.get(2).copied().unwrap_or("");
        let region = if sub2.len() == 2 || sub2 == "419" { sub2 } else { sub1 };

        let matched = match lang {
            "en" => match region {
                "gb" | "uk" | "au" | "nz" | "ie" | "za" | "in" | "sg" => Self::EnGb,
                _ => Self::EnUs,
            },
            "zh" => {
                if region == "hk" || region == "mo" {
                    Self::ZhHk
                } else if region == "tw" || sub1 == "hant" {
                    Self::ZhTw
                } else {
                    Self::ZhCn
                }
            }
            "es" => match region {
                "mx" => Self::EsMx,
                "419" | "ar" | "bo" | "cl" | "co" | "cr" | "cu" | "do" | "ec" | "gt" | "hn"
                | "ni" | "pa" | "pe" | "pr" | "py" | "sv" | "uy" | "ve" | "us" => Self::Es419,
                _ => Self::EsEs,
            },
            "ar" => Self::Ar,
            "fr" => match region {
                "ca" => Self::FrCa,
                _ => Self::FrFr,
            },
            "de" => match region {
                "ch" | "li" => Self::DeCh,
                _ => Self::DeDe,
            },
            "ja" | "jp" => Self::Ja,
            "ko" => Self::Ko,
            "pt" => match region {
                "pt" | "ao" | "mz" | "cv" | "gw" | "st" | "tl" => Self::PtPt,
                _ => Self::PtBr,
            },
            "hi" => Self::Hi,
            "id" | "in" => Self::Id,
            "ru" => Self::Ru,
            "tr" => Self::Tr,
            "vi" => Self::Vi,
            "th" => Self::Th,
            "bn" => Self::Bn,
            "ur" => Self::Ur,
            "ms" => Self::Ms,
            "fil" | "tl" => Self::Fil,
            "it" => Self::It,
            "nl" => Self::Nl,
            "sv" => Self::Sv,
            "no" | "nb" | "nn" => Self::Nb,
            "da" => Self::Da,
            "fi" => Self::Fi,
            "el" => Self::El,
            "ca" => Self::Ca,
            "pl" => Self::Pl,
            "uk" => Self::Uk,
            "ro" => Self::Ro,
            "cs" => Self::Cs,
            "hu" => Self::Hu,
            "bg" => Self::Bg,
            "hr" => Self::Hr,
            "sr" => Self::Sr,
            "sk" => Self::Sk,
            "sl" => Self::Sl,
            "ta" => Self::Ta,
            "te" => Self::Te,
            "mr" => Self::Mr,
            "gu" => Self::Gu,
            "pa" => Self::Pa,
            "fa" => Self::Fa,
            "he" | "iw" => Self::He,
            "sw" => Self::Sw,
            "ha" => Self::Ha,
            "am" => Self::Am,
            "af" => Self::Af,
            "kk" => Self::Kk,
            _ => return None,
        };
        Some(matched)
    }

    /// Official Unicode CLDR cardinal plural category for integer `n`.
    pub fn plural_category(self, n: u64) -> PluralCategory {
        match self {
            // Invariant languages (no grammatical plural inflection)
            Self::ZhCn | Self::ZhTw | Self::ZhHk | Self::Ja | Self::Ko
            | Self::Id | Self::Ms | Self::Vi | Self::Th | Self::Tr | Self::Kk => PluralCategory::Other,

            // Arabic (6 CLDR forms)
            Self::Ar => {
                let m100 = n % 100;
                if n == 0 {
                    PluralCategory::Zero
                } else if n == 1 {
                    PluralCategory::One
                } else if n == 2 {
                    PluralCategory::Two
                } else if (3..=10).contains(&m100) {
                    PluralCategory::Few
                } else if (11..=99).contains(&m100) {
                    PluralCategory::Many
                } else {
                    PluralCategory::Other
                }
            }

            // East & South Slavic (Russian, Ukrainian, Croatian, Serbian)
            Self::Ru | Self::Uk | Self::Hr | Self::Sr => {
                let (m10, m100) = (n % 10, n % 100);
                if m10 == 1 && m100 != 11 {
                    PluralCategory::One
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    PluralCategory::Few
                } else {
                    PluralCategory::Many
                }
            }

            // Polish
            Self::Pl => {
                let (m10, m100) = (n % 10, n % 100);
                if n == 1 {
                    PluralCategory::One
                } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                    PluralCategory::Few
                } else {
                    PluralCategory::Many
                }
            }

            // Czech & Slovak
            Self::Cs | Self::Sk => match n {
                1 => PluralCategory::One,
                2..=4 => PluralCategory::Few,
                _ => PluralCategory::Other,
            },

            // Slovenian
            Self::Sl => match n % 100 {
                1 => PluralCategory::One,
                2 => PluralCategory::Two,
                3 | 4 => PluralCategory::Few,
                _ => PluralCategory::Other,
            },

            // Romanian
            Self::Ro => {
                if n == 1 {
                    PluralCategory::One
                } else if n == 0 || (1..=19).contains(&(n % 100)) {
                    PluralCategory::Few
                } else {
                    PluralCategory::Other
                }
            }

            // Hebrew
            Self::He => match n {
                1 => PluralCategory::One,
                2 => PluralCategory::Two,
                _ => PluralCategory::Other,
            },

            // French, Portuguese (BR), Hindi, Bengali, Gujarati, Punjabi, Persian, Amharic: 0 and 1 are `One`
            Self::FrFr | Self::FrCa | Self::PtBr | Self::Hi | Self::Bn | Self::Gu | Self::Pa | Self::Fa | Self::Am => {
                if n <= 1 { PluralCategory::One } else { PluralCategory::Other }
            }

            // Standard Germanic / Romance / Baltic / African / Filipino
            _ => {
                if n == 1 { PluralCategory::One } else { PluralCategory::Other }
            }
        }
    }

    /// Regional thousands & decimal separators (e.g. `(',', '.')` in US, `('.', ',')` in DE,
    /// `('\'', '.')` in Switzerland `de-CH`, `('\u{202f}', ',')` in France).
    pub fn number_separators(self) -> (char, char) {
        match self {
            Self::DeCh => ('\'', '.'),
            Self::DeDe | Self::EsEs | Self::It | Self::Nl | Self::Da | Self::Tr | Self::Vi
            | Self::Id | Self::Ro | Self::Hr | Self::Sr | Self::Sl | Self::El | Self::Ca
            | Self::PtBr | Self::PtPt => ('.', ','),
            Self::FrFr | Self::FrCa | Self::Pl | Self::Ru | Self::Uk | Self::Cs | Self::Sk
            | Self::Hu | Self::Fi | Self::Sv | Self::Nb | Self::Bg | Self::Kk | Self::Af => ('\u{00a0}', ','),
            _ => (',', '.'),
        }
    }

    /// Format an integer with authentic regional thousands grouping (e.g. `1'000` in `de-CH`).
    pub fn format_integer(self, value: u64) -> String {
        let (sep, _) = self.number_separators();
        let s = value.to_string();
        if s.len() <= 3 {
            return s;
        }
        let mut out = String::with_capacity(s.len() + s.len() / 3);
        let rem = s.len() % 3;
        if rem > 0 {
            out.push_str(&s[..rem]);
        }
        for chunk in s.as_bytes()[rem..].chunks(3) {
            if !out.is_empty() {
                out.push(sep);
            }
            if let Ok(part) = std::str::from_utf8(chunk) {
                out.push_str(part);
            }
        }
        out
    }

    /// Format a decimal number with `decimals` fractional digits using regional separators.
    pub fn format_decimal(self, value: f64, decimals: usize) -> String {
        let (_, dec) = self.number_separators();
        let neg = value.is_sign_negative() && value != 0.0;
        let abs = value.abs();
        let raw = format!("{abs:.decimals$}");
        let mut out = if neg { String::from("-") } else { String::new() };
        if let Some((int_part, frac_part)) = raw.split_once('.') {
            if let Ok(iv) = int_part.parse::<u64>() {
                out.push_str(&self.format_integer(iv));
            } else {
                out.push_str(int_part);
            }
            out.push(dec);
            out.push_str(frac_part);
        } else if let Ok(iv) = raw.parse::<u64>() {
            out.push_str(&self.format_integer(iv));
        } else {
            out.push_str(&raw);
        }
        out
    }

    /// Format a calendar date according to regional convention (never hardcoded US order).
    pub fn format_date_short(self, year: i32, month: u32, day: u32) -> String {
        match self {
            Self::EnUs | Self::Fil => format!("{month:02}/{day:02}/{year:04}"),
            Self::DeDe | Self::DeCh | Self::Ru | Self::Uk | Self::Pl | Self::Cs | Self::Sk
            | Self::Sl | Self::Hr | Self::Sr | Self::Ro | Self::Bg | Self::Tr | Self::Fi
            | Self::Nb | Self::Da | Self::Kk => format!("{day:02}.{month:02}.{year:04}"),
            Self::ZhCn | Self::ZhTw | Self::ZhHk | Self::Ja | Self::Ko => {
                format!("{year:04}/{month:02}/{day:02}")
            }
            Self::Sv | Self::FrCa | Self::Hu | Self::Af => format!("{year:04}-{month:02}-{day:02}"),
            _ => format!("{day:02}/{month:02}/{year:04}"),
        }
    }

    /// Map this UI locale cleanly to a default Apex OCR recognition language tag.
    #[allow(dead_code)]
    pub fn ocr_language_tag(self) -> &'static str {
        self.bcp47()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

static SYSTEM_LOCALE: OnceLock<Locale> = OnceLock::new();
static ACTIVE_LOCALE: AtomicU8 = AtomicU8::new(u8::MAX);

/// Detect the operating system's current UI language once (cached).
pub fn system_locale() -> Locale {
    *SYSTEM_LOCALE.get_or_init(detect_system_locale)
}

fn detect_system_locale() -> Locale {
    // 1. Explicit developer / LQA override (`NOTESYS_LANG=de-CH` or `ar` or `ja`).
    if let Ok(override_tag) = std::env::var("NOTESYS_LANG")
        && let Some(loc) = Locale::from_bcp47(&override_tag)
    {
        return loc;
    }

    // 2. Native Windows Registry `HKCU\Control Panel\International\LocaleName` (zero extra deps).
    #[cfg(windows)]
    if let Some(tag) = read_windows_user_locale()
        && let Some(loc) = Locale::from_bcp47(&tag)
    {
        return loc;
    }

    // 3. POSIX / macOS / Linux environment variables.
    for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(val) = std::env::var(var)
            && let Some(loc) = Locale::from_bcp47(&val)
        {
            return loc;
        }
    }

    Locale::EnUs
}

#[cfg(windows)]
fn read_windows_user_locale() -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let subkey: Vec<u16> = "Control Panel\\International\0".encode_utf16().collect();
    let valname: Vec<u16> = "LocaleName\0".encode_utf16().collect();
    let mut buf = [0u16; 96];
    let mut byte_len = (buf.len() * 2) as u32;
    // SAFETY: subkey and valname are NUL-terminated UTF-16; RegGetValueW guarantees NUL termination.
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            valname.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut _,
            &mut byte_len,
        )
    };
    if rc != 0 || byte_len < 2 {
        return None;
    }
    let units = (byte_len as usize / 2).min(buf.len());
    let end = buf[..units].iter().position(|&c| c == 0).unwrap_or(units);
    String::from_utf16(&buf[..end]).ok()
}

/// Apply user's language preference (`None` or `"auto"` follows the OS system language automatically).
pub fn set_preference(pref: Option<&str>) {
    let resolved = pref
        .filter(|s| !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case("auto"))
        .and_then(Locale::from_bcp47)
        .unwrap_or_else(system_locale);
    ACTIVE_LOCALE.store(resolved as u8, Ordering::Relaxed);
}

/// Currently active NoteSys UI locale (automatically initialized from OS language on first call).
#[inline]
pub fn active() -> Locale {
    let raw = ACTIVE_LOCALE.load(Ordering::Relaxed);
    if raw == u8::MAX {
        let sys = system_locale();
        ACTIVE_LOCALE.store(sys as u8, Ordering::Relaxed);
        sys
    } else {
        Locale::from_index(raw)
    }
}

/// True when the active UI locale reads Right-to-Left (`ar`, `he`, `ur`, `fa`).
#[inline]
pub fn is_rtl() -> bool {
    active().is_rtl()
}

/// Look up a localized string for the currently active locale.
#[inline]
pub fn t(key: Key) -> &'static str {
    catalog::lookup(active(), key)
}

/// Direction-aware Back button label (`‹ Back` in LTR, `› رجوع` in RTL).
pub fn back_label() -> String {
    let word = t(Key::Back);
    if is_rtl() {
        format!("› {word}")
    } else {
        format!("‹ {word}")
    }
}

/// Full-sentence localized template with `{count}` placeholder (no string concatenation!).
pub fn fmt_open_tabs(count: usize) -> String {
    t(Key::OpenTabsTemplate).replace("{count}", &active().format_integer(count as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_57_locales_complete_and_swiss_german_has_zero_eszett() {
        assert_eq!(Locale::ALL.len(), 57);
        let keys = [
            Key::Documents, Key::Knowledge, Key::Studio, Key::ProductivitySuite, Key::Utilities,
            Key::Favorites, Key::Shared, Key::Trash, Key::StudyDecks, Key::Marketplace,
            Key::Search, Key::Settings, Key::Done, Key::Back, Key::Appearance,
            Key::DocumentPrivacy, Key::StylusPalm, Key::DocumentEditing, Key::BackupWorkspaces,
            Key::CloudSync, Key::AppLanguage, Key::DocumentLanguage, Key::HandwritingRecognition,
            Key::Troubleshooting, Key::Account, Key::Automatic, Key::Light, Key::Dark,
            Key::OpenTabsTemplate, Key::SystemDefault,
        ];
        for loc in Locale::ALL {
            assert_eq!(Locale::from_bcp47(loc.bcp47()), Some(loc), "roundtrip {}", loc.bcp47());
            for k in keys {
                let s = catalog::lookup(loc, k);
                assert!(!s.trim().is_empty(), "{loc:?} {k:?} is empty");
                if loc == Locale::DeCh {
                    assert!(!s.contains('ß'), "de-CH must never contain ß: {s}");
                }
            }
        }
    }

    #[test]
    fn bcp47_and_posix_system_locale_matching_handles_dialects() {
        assert_eq!(Locale::from_bcp47("de_CH.UTF-8"), Some(Locale::DeCh));
        assert_eq!(Locale::from_bcp47("de-DE"), Some(Locale::DeDe));
        assert_eq!(Locale::from_bcp47("de-AT"), Some(Locale::DeDe));
        assert_eq!(Locale::from_bcp47("en-GB"), Some(Locale::EnGb));
        assert_eq!(Locale::from_bcp47("en-AU"), Some(Locale::EnGb));
        assert_eq!(Locale::from_bcp47("zh-Hant-HK"), Some(Locale::ZhHk));
        assert_eq!(Locale::from_bcp47("zh-Hant-TW"), Some(Locale::ZhTw));
        assert_eq!(Locale::from_bcp47("zh-Hans-CN"), Some(Locale::ZhCn));
        assert_eq!(Locale::from_bcp47("es-MX"), Some(Locale::EsMx));
        assert_eq!(Locale::from_bcp47("es-AR"), Some(Locale::Es419));
        assert_eq!(Locale::from_bcp47("fr_CA.UTF-8"), Some(Locale::FrCa));
        assert_eq!(Locale::from_bcp47("pt-PT"), Some(Locale::PtPt));
        assert_eq!(Locale::from_bcp47("pt-BR"), Some(Locale::PtBr));
        assert_eq!(Locale::from_bcp47("tl-PH"), Some(Locale::Fil));
        assert_eq!(Locale::from_bcp47("no-NO"), Some(Locale::Nb));
        assert_eq!(Locale::from_bcp47("ar-SA"), Some(Locale::Ar));
        assert_eq!(Locale::from_bcp47("C"), None);
    }

    #[test]
    fn cldr_plurals_and_regional_formatting_are_accurate() {
        assert_eq!(Locale::Ar.plural_category(0), PluralCategory::Zero);
        assert_eq!(Locale::Ar.plural_category(1), PluralCategory::One);
        assert_eq!(Locale::Ar.plural_category(2), PluralCategory::Two);
        assert_eq!(Locale::Ar.plural_category(5), PluralCategory::Few);
        assert_eq!(Locale::Ar.plural_category(25), PluralCategory::Many);
        assert_eq!(Locale::Ar.plural_category(100), PluralCategory::Other);

        assert_eq!(Locale::Ru.plural_category(1), PluralCategory::One);
        assert_eq!(Locale::Ru.plural_category(2), PluralCategory::Few);
        assert_eq!(Locale::Ru.plural_category(5), PluralCategory::Many);
        assert_eq!(Locale::Ru.plural_category(11), PluralCategory::Many);
        assert_eq!(Locale::Ru.plural_category(21), PluralCategory::One);

        assert_eq!(Locale::EnUs.format_decimal(1234.5, 2), "1,234.50");
        assert_eq!(Locale::DeDe.format_decimal(1234.5, 2), "1.234,50");
        assert_eq!(Locale::DeCh.format_decimal(1234.5, 2), "1'234.50");
        assert_eq!(Locale::EnUs.format_date_short(2026, 3, 4), "03/04/2026");
        assert_eq!(Locale::EnGb.format_date_short(2026, 3, 4), "04/03/2026");
        assert_eq!(Locale::DeCh.format_date_short(2026, 3, 4), "04.03.2026");
        assert_eq!(Locale::Ja.format_date_short(2026, 3, 4), "2026/03/04");
        assert!(Locale::Ar.is_rtl() && Locale::He.is_rtl() && Locale::Ur.is_rtl() && Locale::Fa.is_rtl());
        assert!(!Locale::DeCh.is_rtl());
    }
}
