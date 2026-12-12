//! Native Rust real-time local Autocorrect Engine for NoteSys v0.5.1 (Meboki Deep Parity).
//!
//! Architecture fused from Meboki's precision-first proofreading pipeline and re-engineered for
//! zero-allocation hot-path Rust execution:
//! - Sentence-cached `AutocorrectPipeline` (in-memory only, zero disk persistence).
//! - Precision-first `CodeDetector` (strong/weak line heuristics so code, JSON, LaTeX & logs are untouched).
//! - Zero-regex `ProtectedTokens` scanner (fenced/inline code, `$math$`, `[[wikilinks]]`, URLs, emails,
//!   `@mentions`, `#tags`, paths, `snake_case`, `camelCase`).
//! - Bidirectional US <-> UK `SpellingVariant` guard (`colour`/`color`, `organise`/`organize`, etc.).
//! - Direct O(1) typo table + Damerau-Levenshtein + American Soundex fuzzy dictionary fallback
//!   for arbitrary typos + English grammar/article rules (`a apple` -> `an apple`, `they was` -> `they were`,
//!   repeated words, spacing, standalone `i`).

use std::ops::Range;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use rustc_hash::{FxHashMap, FxHashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EnglishVariant {
    Us,
    Uk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckLevel {
    Light,
    Standard,
    Thorough,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FixCategory {
    Spelling,
    Grammar,
    Clarity,
    Punctuation,
    Rewrite,
}

impl FixCategory {
    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Spelling => "Spelling",
            Self::Grammar => "Grammar",
            Self::Clarity => "Clarity",
            Self::Punctuation => "Punctuation",
            Self::Rewrite => "Rewrite",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CheckOptions {
    pub enabled: bool,
    pub variant: EnglishVariant,
    pub level: CheckLevel,
    pub casual: bool,
    pub protect_tokens: bool,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            variant: EnglishVariant::Us,
            level: CheckLevel::Standard,
            casual: false,
            protect_tokens: true,
        }
    }
}

static AC_ENABLED: AtomicBool = AtomicBool::new(true);
static AC_UK_VARIANT: AtomicBool = AtomicBool::new(false);
static AC_LEVEL: AtomicU8 = AtomicU8::new(1);
static AC_CASUAL: AtomicBool = AtomicBool::new(false);

pub fn global_options() -> CheckOptions {
    CheckOptions {
        enabled: AC_ENABLED.load(Relaxed),
        variant: if AC_UK_VARIANT.load(Relaxed) { EnglishVariant::Uk } else { EnglishVariant::Us },
        level: match AC_LEVEL.load(Relaxed) {
            0 => CheckLevel::Light,
            2 => CheckLevel::Thorough,
            _ => CheckLevel::Standard,
        },
        casual: AC_CASUAL.load(Relaxed),
        protect_tokens: true,
    }
}

pub fn set_global_options(opts: CheckOptions) {
    AC_ENABLED.store(opts.enabled, Relaxed);
    AC_UK_VARIANT.store(opts.variant == EnglishVariant::Uk, Relaxed);
    AC_LEVEL.store(
        match opts.level {
            CheckLevel::Light => 0,
            CheckLevel::Standard => 1,
            CheckLevel::Thorough => 2,
        },
        Relaxed,
    );
    AC_CASUAL.store(opts.casual, Relaxed);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFix {
    pub range: Range<usize>,
    pub original: String,
    pub replacement: String,
    pub category: FixCategory,
    pub reason: &'static str,
}

// ============================================================================
// 1. Precision-First Code Detector
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CodeVerdict {
    pub code_chars: usize,
    pub total_chars: usize,
    pub code_lines: usize,
    pub lines: usize,
    pub strong_lines: usize,
}

impl CodeVerdict {
    #[inline]
    pub fn is_code(self) -> bool {
        if self.lines == 0 || self.total_chars == 0 {
            return false;
        }
        let min_strong = if self.lines == 1 { 1 } else { 2 };
        self.strong_lines >= min_strong
            && self.code_chars >= 24
            && self.code_chars * 10 >= self.total_chars * 4
            && self.code_lines * 2 >= self.lines
    }
}

pub fn detect_code(text: &str) -> CodeVerdict {
    let mut v = CodeVerdict::default();
    let mut in_fence = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        v.lines += 1;
        v.total_chars += line.len();
        if line.starts_with("```") {
            in_fence = !in_fence;
            v.strong_lines += 1;
            v.code_lines += 1;
            v.code_chars += line.len();
            continue;
        }
        if in_fence || is_strong_code_line(line) {
            v.strong_lines += 1;
            v.code_lines += 1;
            v.code_chars += line.len();
        } else if is_weak_code_line(line) {
            v.code_lines += 1;
            v.code_chars += line.len();
        }
    }
    v
}

fn is_strong_code_line(l: &str) -> bool {
    l.starts_with("//")
        || l.starts_with("#include")
        || l.starts_with("use ")
        || l.starts_with("fn ")
        || l.starts_with("pub fn ")
        || l.starts_with("struct ")
        || l.starts_with("impl ")
        || l.starts_with("import ")
        || l.starts_with("export ")
        || l.starts_with("const ")
        || l.starts_with("let ")
        || l.starts_with("def ")
        || l.starts_with("class ")
        || l.starts_with("SELECT ")
        || l.starts_with("$ ")
        || l.ends_with('{')
        || l == "}"
        || l == "};"
        || l == "});"
        || (l.starts_with('"') && l.contains("\": "))
        || (l.starts_with('<') && l.ends_with('>') && !l.contains(' '))
}

fn is_weak_code_line(l: &str) -> bool {
    if l.ends_with('.') && l.split_whitespace().count() >= 5 {
        return false;
    }
    l.ends_with(';') || l.contains("->") || l.contains("::") || l.contains("=>")
}

// ============================================================================
// 2. Protected Token Scanner (Zero-Regex Linear Pass)
// ============================================================================

pub fn protected_ranges(text: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;

    while i < n {
        if i + 3 <= n && &bytes[i..i + 3] == b"```" {
            let start = i;
            i += 3;
            i = if let Some(rel) = text[i..].find("```") { i + rel + 3 } else { n };
            ranges.push(start..i);
            continue;
        }
        if bytes[i] == b'`' {
            let start = i;
            i += 1;
            while i < n && bytes[i] != b'`' && bytes[i] != b'\n' {
                i += 1;
            }
            if i < n && bytes[i] == b'`' {
                i += 1;
                ranges.push(start..i);
            }
            continue;
        }
        if bytes[i] == b'$' {
            let dbl = i + 1 < n && bytes[i + 1] == b'$';
            let delim = if dbl { "$$" } else { "$" };
            let start = i;
            let body = i + delim.len();
            if body < n && let Some(rel) = text[body..].find(delim) {
                let end = body + rel + delim.len();
                if dbl || !text[body..body + rel].contains('\n') {
                    ranges.push(start..end);
                    i = end;
                    continue;
                }
            }
        }
        if i + 2 <= n && &bytes[i..i + 2] == b"[[" {
            let start = i;
            if let Some(rel) = text[i + 2..].find("]]") {
                i = i + 2 + rel + 2;
                ranges.push(start..i);
                continue;
            }
        }
        i += 1;
    }

    let mut tok_start = None;
    for (idx, ch) in text.char_indices() {
        if ch.is_whitespace() {
            if let Some(s) = tok_start.take() && is_protected_token(&text[s..idx]) {
                ranges.push(s..idx);
            }
        } else if tok_start.is_none() {
            tok_start = Some(idx);
        }
    }
    if let Some(s) = tok_start && is_protected_token(&text[s..]) {
        ranges.push(s..n);
    }
    ranges.sort_by_key(|r| r.start);
    ranges
}

fn is_protected_token(raw: &str) -> bool {
    let tok = raw.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '"' | '\''));
    if tok.len() < 2 {
        return false;
    }
    let low = tok.to_ascii_lowercase();
    if low.starts_with("http://")
        || low.starts_with("https://")
        || low.starts_with("www.")
        || low.starts_with("ftp://")
        || tok.starts_with('@')
        || tok.starts_with('#')
        || tok.starts_with("~/")
        || tok.starts_with("./")
        || tok.starts_with('/')
    {
        return true;
    }
    if let Some(at) = tok.find('@') && at > 0 && tok[at + 1..].contains('.') {
        return true;
    }
    if tok.contains('_') || (tok.contains('/') && tok.chars().all(|c| c.is_ascii_alphanumeric() || "/._-~".contains(c))) {
        return true;
    }
    let mut seen_lower = false;
    for ch in tok.chars().skip(1) {
        if ch.is_ascii_lowercase() {
            seen_lower = true;
        } else if ch.is_ascii_uppercase() && seen_lower {
            return true;
        }
    }
    if let Some((_, ext)) = tok.rsplit_once('.')
        && matches!(
            ext.to_ascii_lowercase().as_str(),
            "rs" | "ts" | "tsx" | "js" | "py" | "swift" | "md" | "json" | "toml" | "yaml" | "pdf" | "docx" | "svg" | "png" | "com" | "org" | "io" | "dev" | "ch"
        )
    {
        return true;
    }
    false
}

#[inline]
fn touches_protected(range: &Range<usize>, protected: &[Range<usize>]) -> bool {
    protected.iter().any(|p| p.start < range.end && range.start < p.end)
}

// ============================================================================
// 3. Bidirectional US <-> UK SpellingVariant Guard
// ============================================================================

const UK_US_STEMS: &[(&str, &str)] = &[
    ("grey", "gray"), ("colour", "color"), ("favour", "favor"), ("honour", "honor"), ("labour", "labor"),
    ("neighbour", "neighbor"), ("behaviour", "behavior"), ("centre", "center"), ("metre", "meter"),
    ("litre", "liter"), ("theatre", "theater"), ("organis", "organiz"), ("recognis", "recogniz"),
    ("realis", "realiz"), ("programme", "program"), ("cheque", "check"), ("tyre", "tire"),
    ("aluminium", "aluminum"), ("defence", "defense"), ("offence", "offense"), ("licence", "license"),
    ("practis", "practic"), ("maths", "math"), ("artefact", "artifact"), ("judgement", "judgment"),
    ("ageing", "aging"), ("fulfil", "fulfill"), ("learnt", "learned"), ("spelt", "spelled"),
    ("cancelled", "canceled"), ("travelled", "traveled"), ("modelling", "modeling"),
];

pub fn is_variant_pair(a: &str, b: &str) -> bool {
    let (la, lb) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    if la == lb {
        return true;
    }
    UK_US_STEMS.iter().any(|&(uk, us)| {
        (la.starts_with(uk) && lb.starts_with(us)) || (la.starts_with(us) && lb.starts_with(uk))
    })
}

// ============================================================================
// 4. Static Lexicon + Damerau-Levenshtein & Soundex Fuzzy Dictionary
// ============================================================================

const TYPO_TABLE: &[(&str, &str)] = &[
    ("teh", "the"), ("hte", "the"), ("adn", "and"), ("nad", "and"), ("taht", "that"), ("thta", "that"),
    ("wiht", "with"), ("wtih", "with"), ("waht", "what"), ("whta", "what"), ("becuase", "because"),
    ("becasue", "because"), ("beacuse", "because"), ("recieve", "receive"), ("recieved", "received"),
    ("recieving", "receiving"), ("acheive", "achieve"), ("acheived", "achieved"), ("seperate", "separate"),
    ("seperated", "separated"), ("definately", "definitely"), ("definatly", "definitely"), ("occured", "occurred"),
    ("occuring", "occurring"), ("occurence", "occurrence"), ("untill", "until"), ("thier", "their"),
    ("freind", "friend"), ("wierd", "weird"), ("beleive", "believe"), ("belive", "believe"), ("adress", "address"),
    ("accomodate", "accommodate"), ("begining", "beginning"), ("calender", "calendar"), ("commitee", "committee"),
    ("concious", "conscious"), ("enviroment", "environment"), ("enviromental", "environmental"), ("existance", "existence"), ("foriegn", "foreign"),
    ("goverment", "government"), ("grammer", "grammar"), ("independant", "independent"), ("knowlege", "knowledge"),
    ("knoweldge", "knowledge"), ("langauge", "language"), ("languge", "language"), ("maintenence", "maintenance"),
    ("neccessary", "necessary"), ("necesary", "necessary"), ("noticable", "noticeable"), ("parrallel", "parallel"),
    ("persistant", "persistent"), ("posession", "possession"), ("priviledge", "privilege"), ("pronounciation", "pronunciation"),
    ("publically", "publicly"), ("realy", "really"), ("refered", "referred"), ("relevent", "relevant"),
    ("rythm", "rhythm"), ("succesful", "successful"), ("sucessful", "successful"), ("suprise", "surprise"),
    ("tommorow", "tomorrow"), ("tomorow", "tomorrow"), ("truely", "truly"), ("wether", "whether"),
    ("writting", "writing"), ("documnet", "document"), ("docuemnt", "document"), ("notebok", "notebook"),
    ("chemestry", "chemistry"), ("physiks", "physics"), ("mathemathics", "mathematics"),
    ("thermodinamics", "thermodynamics"), ("algoritm", "algorithm"), ("algorithim", "algorithm"),
    ("equasion", "equation"), ("didnt", "didn't"), ("dont", "don't"), ("doesnt", "doesn't"),
    ("cant", "can't"), ("wont", "won't"), ("isnt", "isn't"), ("arent", "aren't"), ("wasnt", "wasn't"),
    ("werent", "weren't"), ("shouldnt", "shouldn't"), ("wouldnt", "wouldn't"), ("couldnt", "couldn't"),
    ("havent", "haven't"), ("hasnt", "hasn't"), ("im", "I'm"), ("ive", "I've"), ("youre", "you're"), ("theyre", "they're"),
    ("udn", "und"), ("dieseer", "dieser"), ("nciht", "nicht"), ("nihct", "nicht"), ("wiederr", "wieder"),
    ("vieleicht", "vielleicht"), ("standart", "Standard"),
];

const CORE_DICTIONARY: &str = "\
about above across after again against almost alone along already also always among another answer appear around \
because become before behind being believe below beside between beyond both bring build built business \
called cannot careful center certain change chapter character clear close collect college common compare complete \
concept conclusion condition consider contain continue control copy correct could country course create current \
decide decision describe design develop different difficult discover discuss divide document during \
each early earth effect effort either electric element energy enough entire equal equation especially even every \
example exercise experience explain express \
factor family famous father feel field figure final follow force form formula forward found free friend from front function \
general given government group grow \
happen having health heard heart heavy history however human \
idea important include increase indeed independent individual industry information inside instead interest into \
knowledge \
language large later learn least leave length letter level light likely listen little local \
machine major material matter measure member memory method middle might minute modern moment money month morning movement music \
nation natural necessary neither never night nothing notice number \
object observe often once only open order other outside over \
paper paragraph particular party pattern people perhaps period person picture place plan planet point possible power \
prepare present pressure probably problem process produce program project property provide public purpose \
question quick quite \
reach reaction reason receive recent recognize record reduce region relation remember report represent require research \
result return right river round \
school science second section seem sense sentence separate series serve several should show side similar simple since \
single small social solution something sometimes sound space special specific standard start state statement still \
structure student study subject substance suggest support surface system \
table taken teach temperature theory therefore these thing think though thought through together toward \
under understand unit until upon usually \
value various velocity very voice volume \
water weather whether which while whole whose without woman wonder world write writing written \
chemistry physics mathematics biology history philosophy literature economy psychology sociology \
thermodynamics enthalpy entropy equilibrium catalyst molecule electron proton neutron photon \
derivative integral function matrix vector theorem proof hypothesis experiment variable constant";

struct FuzzyDict {
    known: FxHashSet<&'static str>,
    by_soundex: FxHashMap<[u8; 4], Vec<&'static str>>,
}

fn fuzzy_dict() -> &'static FuzzyDict {
    static DICT: OnceLock<FuzzyDict> = OnceLock::new();
    DICT.get_or_init(|| {
        let mut known = FxHashSet::default();
        let mut by_soundex: FxHashMap<[u8; 4], Vec<&'static str>> = FxHashMap::default();
        for w in CORE_DICTIONARY.split_whitespace() {
            if known.insert(w) {
                by_soundex.entry(soundex_code(w)).or_default().push(w);
            }
        }
        for &(_, v) in TYPO_TABLE {
            if v.chars().all(|c| c.is_ascii_lowercase()) && known.insert(v) {
                by_soundex.entry(soundex_code(v)).or_default().push(v);
            }
        }
        FuzzyDict { known, by_soundex }
    })
}

#[inline]
fn soundex_code(word: &str) -> [u8; 4] {
    let bytes = word.as_bytes();
    if bytes.is_empty() {
        return [b'0'; 4];
    }
    #[inline]
    fn digit(b: u8) -> u8 {
        match b.to_ascii_uppercase() {
            b'B' | b'F' | b'P' | b'V' => b'1',
            b'C' | b'G' | b'J' | b'K' | b'Q' | b'S' | b'X' | b'Z' => b'2',
            b'D' | b'T' => b'3',
            b'L' => b'4',
            b'M' | b'N' => b'5',
            b'R' => b'6',
            _ => 0,
        }
    }
    let mut code = [b'0'; 4];
    code[0] = bytes[0].to_ascii_uppercase();
    let mut prev = digit(bytes[0]);
    let mut out = 1usize;
    for &b in &bytes[1..] {
        let up = b.to_ascii_uppercase();
        if matches!(up, b'H' | b'W') {
            continue;
        }
        let d = digit(up);
        if d != 0 && d != prev {
            code[out] = d;
            out += 1;
            if out == 4 {
                break;
            }
        }
        prev = d;
    }
    code
}

/// Zero-allocation stack Damerau-Levenshtein distance for words up to 47 ASCII bytes.
#[inline]
fn damerau_levenshtein(a: &[u8], b: &[u8]) -> usize {
    let (m, n) = (a.len(), b.len());
    if m == 0 { return n; }
    if n == 0 { return m; }
    if m.abs_diff(n) > 2 || m >= 48 || n >= 48 {
        return 99;
    }
    let mut prev2 = [0usize; 48];
    let mut prev1 = [0usize; 48];
    let mut curr = [0usize; 48];
    for j in 0..=n {
        prev1[j] = j;
    }
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut d = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(prev2[j - 2] + 1);
            }
            curr[j] = d;
        }
        prev2[..=n].copy_from_slice(&prev1[..=n]);
        prev1[..=n].copy_from_slice(&curr[..=n]);
    }
    prev1[n]
}

fn suggest_fuzzy(low: &str) -> Option<&'static str> {
    if low.len() < 5 || !low.is_ascii() {
        return None;
    }
    let dict = fuzzy_dict();
    if dict.known.contains(low) {
        return None;
    }
    let sx = soundex_code(low);
    let bucket = dict.by_soundex.get(&sx)?;
    let max_dist = if low.len() >= 8 { 2 } else { 1 };
    let mut best: Option<(&'static str, usize)> = None;
    for &cand in bucket {
        if cand.len().abs_diff(low.len()) > max_dist {
            continue;
        }
        let d = damerau_levenshtein(low.as_bytes(), cand.as_bytes());
        if d <= max_dist && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((cand, d));
        }
    }
    best.map(|(w, _)| w)
}

fn match_case(orig: &str, repl: &str) -> String {
    if orig.chars().all(|c| !c.is_alphabetic() || c.is_uppercase()) && orig.len() > 1 {
        return repl.to_uppercase();
    }
    if orig.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut chars = repl.chars();
        if let Some(first) = chars.next() {
            let mut out = String::with_capacity(repl.len());
            for u in first.to_uppercase() {
                out.push(u);
            }
            out.push_str(chars.as_str());
            return out;
        }
    }
    repl.to_owned()
}

pub struct AutocorrectPipeline {
    pub options: CheckOptions,
    lexicon: FxHashMap<&'static str, &'static str>,
    ignored: FxHashSet<String>,
    sentence_cache: FxHashMap<(u64, u8, u8, bool), Vec<TextFix>>,
}

impl Default for AutocorrectPipeline {
    fn default() -> Self {
        let mut lexicon = FxHashMap::with_capacity_and_hasher(TYPO_TABLE.len(), Default::default());
        for &(k, v) in TYPO_TABLE {
            if k != v {
                lexicon.insert(k, v);
            }
        }
        Self {
            options: CheckOptions::default(),
            lexicon,
            ignored: FxHashSet::default(),
            sentence_cache: FxHashMap::default(),
        }
    }
}

impl AutocorrectPipeline {
    pub fn ignore_word(&mut self, word: &str) {
        self.ignored.insert(word.to_ascii_lowercase());
        self.sentence_cache.clear();
    }

    #[inline]
    pub fn fingerprint(text: &str) -> u64 {
        Self::hash_str(text) ^ ((text.len() as u64).rotate_left(23))
    }

    #[inline]
    fn hash_str(s: &str) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for &b in s.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        h
    }

    pub fn check(&mut self, text: &str) -> Vec<TextFix> {
        if !self.options.enabled || text.trim().is_empty() || detect_code(text).is_code() {
            return Vec::new();
        }
        let protected = if self.options.protect_tokens {
            protected_ranges(text)
        } else {
            Vec::new()
        };
        let mut fixes = Vec::new();
        let var_code = match self.options.variant {
            EnglishVariant::Us => 0u8,
            EnglishVariant::Uk => 1u8,
        };
        let lvl_code = match self.options.level {
            CheckLevel::Light => 0u8,
            CheckLevel::Standard => 1u8,
            CheckLevel::Thorough => 2u8,
        };

        let mut span_start = 0usize;
        for (idx, ch) in text.char_indices() {
            if matches!(ch, '\n' | '.' | '!' | '?') {
                let end = idx + ch.len_utf8();
                self.check_span(text, span_start..end, var_code, lvl_code, &protected, &mut fixes);
                span_start = end;
            }
        }
        if span_start < text.len() {
            self.check_span(text, span_start..text.len(), var_code, lvl_code, &protected, &mut fixes);
        }
        if self.sentence_cache.len() > 2048 {
            self.sentence_cache.clear();
        }
        fixes
    }

    fn check_span(
        &mut self,
        full: &str,
        span: Range<usize>,
        var_code: u8,
        lvl_code: u8,
        protected: &[Range<usize>],
        out: &mut Vec<TextFix>,
    ) {
        let slice = &full[span.clone()];
        if slice.trim().is_empty() || slice.len() > 3000 {
            return;
        }
        let key = (Self::hash_str(slice), var_code, lvl_code, self.options.casual);
        let rel_fixes = if let Some(cached) = self.sentence_cache.get(&key) {
            cached.clone()
        } else {
            let computed = self.analyze_sentence(slice);
            self.sentence_cache.insert(key, computed.clone());
            computed
        };
        for mut f in rel_fixes {
            f.range.start += span.start;
            f.range.end += span.start;
            if self.options.protect_tokens && touches_protected(&f.range, protected) {
                continue;
            }
            if is_variant_pair(&f.original, &f.replacement) {
                continue;
            }
            if self.ignored.contains(&f.original.to_ascii_lowercase()) {
                continue;
            }
            out.push(f);
        }
    }

    fn analyze_sentence<'a>(&self, sentence: &'a str) -> Vec<TextFix> {
        let mut out = Vec::new();
        let mut prev_word: Option<(Range<usize>, &'a str)> = None;
        let mut word_start: Option<usize> = None;

        for (idx, ch) in sentence.char_indices() {
            if ch.is_alphabetic() || ch == '\'' {
                if word_start.is_none() {
                    word_start = Some(idx);
                }
            } else if let Some(ws) = word_start.take() {
                self.check_word(sentence, ws..idx, &mut prev_word, &mut out);
            }
        }
        if let Some(ws) = word_start {
            self.check_word(sentence, ws..sentence.len(), &mut prev_word, &mut out);
        }

        let lead = sentence.len() - sentence.trim_start().len();
        let bytes = sentence.as_bytes();
        let mut i = lead;
        while i + 1 < bytes.len() {
            if bytes[i] == b' ' && bytes[i + 1] == b' ' {
                let start = i;
                while i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
                if self.options.level != CheckLevel::Light {
                    out.push(TextFix {
                        range: start..i,
                        original: sentence[start..i].to_owned(),
                        replacement: " ".to_owned(),
                        category: FixCategory::Punctuation,
                        reason: "Extra space",
                    });
                }
            } else {
                i += 1;
            }
        }
        for (idx, ch) in sentence.char_indices() {
            if idx > lead && matches!(ch, ',' | '.' | ';' | '!' | '?') && bytes[idx - 1] == b' ' {
                let (start, end) = (idx - 1, idx + ch.len_utf8());
                out.push(TextFix {
                    range: start..end,
                    original: sentence[start..end].to_owned(),
                    replacement: ch.to_string(),
                    category: FixCategory::Punctuation,
                    reason: "Space before punctuation",
                });
            }
        }
        out
    }

    fn check_word<'a>(
        &self,
        sentence: &'a str,
        range: Range<usize>,
        prev_word: &mut Option<(Range<usize>, &'a str)>,
        out: &mut Vec<TextFix>,
    ) {
        let word = &sentence[range.clone()];

        if let Some((prev_r, prev_w)) = prev_word.as_ref() {
            let between = &sentence[prev_r.end..range.start];
            if between == " " {
                // 1. Doubled word ("the the") — zero-allocation ASCII comparison
                if prev_w.len() >= 2 && prev_w.eq_ignore_ascii_case(word) {
                    out.push(TextFix {
                        range: prev_r.start..range.end,
                        original: sentence[prev_r.start..range.end].to_owned(),
                        replacement: (*prev_w).to_owned(),
                        category: FixCategory::Grammar,
                        reason: "Repeated word",
                    });
                    *prev_word = Some((range, word));
                    return;
                }
                // 2. Grammar & agreement checks (Standard / Thorough)
                if self.options.level != CheckLevel::Light {
                    if prev_w.eq_ignore_ascii_case("a")
                        && word.len() >= 3
                        && matches!(word.as_bytes()[0].to_ascii_lowercase(), b'a' | b'e' | b'i' | b'o' | b'u')
                        && !word.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("uni") || p.eq_ignore_ascii_case("use"))
                    {
                        out.push(TextFix {
                            range: prev_r.clone(),
                            original: (*prev_w).to_owned(),
                            replacement: match_case(prev_w, "an"),
                            category: FixCategory::Grammar,
                            reason: "Use 'an' before vowel sound",
                        });
                    } else if prev_w.eq_ignore_ascii_case("they") && word.eq_ignore_ascii_case("was") {
                        out.push(TextFix {
                            range: range.clone(),
                            original: word.to_owned(),
                            replacement: match_case(word, "were"),
                            category: FixCategory::Grammar,
                            reason: "Subject-verb agreement",
                        });
                        *prev_word = Some((range, word));
                        return;
                    }
                }
            }
        }

        // 3. Standalone lowercase "i" -> "I"
        if word == "i" && !self.options.casual {
            out.push(TextFix {
                range: range.clone(),
                original: "i".to_owned(),
                replacement: "I".to_owned(),
                category: FixCategory::Grammar,
                reason: "Capitalize pronoun I",
            });
            *prev_word = Some((range, word));
            return;
        }

        // 4. Direct O(1) typo table (zero allocation on lowercase words!)
        let all_lower_ascii = word.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'');
        let lookup_res = if all_lower_ascii {
            self.lexicon.get(word).copied()
        } else {
            let low = word.to_ascii_lowercase();
            self.lexicon.get(low.as_str()).copied()
        };
        if let Some(target) = lookup_res {
            let repl = match_case(word, target);
            if repl != word {
                out.push(TextFix {
                    range: range.clone(),
                    original: word.to_owned(),
                    replacement: repl,
                    category: FixCategory::Spelling,
                    reason: "Spelling typo",
                });
            }
            *prev_word = Some((range, word));
            return;
        }

        // 5. Soundex + Damerau-Levenshtein dictionary fallback (lowercase ASCII prose words)
        if self.options.level != CheckLevel::Light
            && all_lower_ascii
            && let Some(cand) = suggest_fuzzy(word)
        {
            out.push(TextFix {
                range: range.clone(),
                original: word.to_owned(),
                replacement: cand.to_owned(),
                category: FixCategory::Spelling,
                reason: "Dictionary match",
            });
        }

        *prev_word = Some((range, word));
    }

    pub fn apply_fix(text: &mut String, fix: &TextFix) -> bool {
        if fix.range.end <= text.len()
            && text.is_char_boundary(fix.range.start)
            && text.is_char_boundary(fix.range.end)
            && &text[fix.range.clone()] == fix.original
        {
            text.replace_range(fix.range.clone(), &fix.replacement);
            return true;
        }
        false
    }

    pub fn apply_all(text: &mut String, fixes: &[TextFix]) -> usize {
        let mut sorted: Vec<&TextFix> = fixes.iter().collect();
        sorted.sort_by(|a, b| b.range.start.cmp(&a.range.start));
        let (mut last_start, mut applied) = (usize::MAX, 0);
        for f in sorted {
            if f.range.end <= last_start && Self::apply_fix(text, f) {
                last_start = f.range.start;
                applied += 1;
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_typos_grammar_and_fuzzy_dictionary_while_protecting_code_and_variants() {
        let mut pipe = AutocorrectPipeline::default();
        let mut text = "I recieve a apple and teh teh colour with informatoin https://teh.dev/recieve `teh` [[teh]].".to_owned();
        let fixes = pipe.check(&text);
        assert!(fixes.iter().any(|f| f.original == "recieve" && f.replacement == "receive"));
        assert!(fixes.iter().any(|f| f.original == "a" && f.replacement == "an"));
        assert!(fixes.iter().any(|f| f.original == "informatoin" && f.replacement == "information"));
        assert!(!fixes.iter().any(|f| f.original.contains("colour")));
        assert!(AutocorrectPipeline::apply_all(&mut text, &fixes) >= 3);
        assert!(text.contains("https://teh.dev/recieve") && text.contains("[[teh]]"));
    }

    #[test]
    fn code_detector_skips_code_blocks() {
        let mut pipe = AutocorrectPipeline::default();
        assert!(pipe.check("pub fn main() {\n    let teh = 42;\n    // recieve\n}\n").is_empty());
    }
}
