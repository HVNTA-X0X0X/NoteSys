//! Non-blocking on-demand language translation service.
//!
//! Runs translation queries on a dedicated worker thread with latest-wins draining so the canvas
//! and UI thread never stall. Online queries use `cloud::http` (WinHTTP on Windows) against
//! MyMemory's public translation endpoint (no API key required) with a 4-second timeout; when
//! offline or unreachable, it falls back cleanly to a built-in bilingual phrase & word lexicon.

use std::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Auto,
    English,
    German,
    French,
    Spanish,
    Italian,
    Portuguese,
    Dutch,
    Polish,
    Russian,
    Japanese,
    Korean,
    Chinese,
    Arabic,
    Turkish,
}

impl Lang {
    pub const ALL_SOURCE: &'static [Lang] = &[
        Self::Auto,
        Self::English,
        Self::German,
        Self::French,
        Self::Spanish,
        Self::Italian,
        Self::Portuguese,
        Self::Dutch,
        Self::Polish,
        Self::Russian,
        Self::Japanese,
        Self::Korean,
        Self::Chinese,
        Self::Arabic,
        Self::Turkish,
    ];

    pub const ALL_TARGET: &'static [Lang] = &[
        Self::English,
        Self::German,
        Self::French,
        Self::Spanish,
        Self::Italian,
        Self::Portuguese,
        Self::Dutch,
        Self::Polish,
        Self::Russian,
        Self::Japanese,
        Self::Korean,
        Self::Chinese,
        Self::Arabic,
        Self::Turkish,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Auto => "autodetect",
            Self::English => "en",
            Self::German => "de",
            Self::French => "fr",
            Self::Spanish => "es",
            Self::Italian => "it",
            Self::Portuguese => "pt",
            Self::Dutch => "nl",
            Self::Polish => "pl",
            Self::Russian => "ru",
            Self::Japanese => "ja",
            Self::Korean => "ko",
            Self::Chinese => "zh-CN",
            Self::Arabic => "ar",
            Self::Turkish => "tr",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto Detect",
            Self::English => "English",
            Self::German => "German",
            Self::French => "French",
            Self::Spanish => "Spanish",
            Self::Italian => "Italian",
            Self::Portuguese => "Portuguese",
            Self::Dutch => "Dutch",
            Self::Polish => "Polish",
            Self::Russian => "Russian",
            Self::Japanese => "Japanese",
            Self::Korean => "Korean",
            Self::Chinese => "Chinese",
            Self::Arabic => "Arabic",
            Self::Turkish => "Turkish",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        let low = code.trim().to_ascii_lowercase();
        let base = low.split(['-', '_']).next().unwrap_or("");
        match base {
            "en" => Some(Self::English),
            "de" => Some(Self::German),
            "fr" => Some(Self::French),
            "es" => Some(Self::Spanish),
            "it" => Some(Self::Italian),
            "pt" => Some(Self::Portuguese),
            "nl" => Some(Self::Dutch),
            "pl" => Some(Self::Polish),
            "ru" => Some(Self::Russian),
            "ja" | "jp" => Some(Self::Japanese),
            "ko" => Some(Self::Korean),
            "zh" => Some(Self::Chinese),
            "ar" => Some(Self::Arabic),
            "tr" => Some(Self::Turkish),
            "auto" | "autodetect" => Some(Self::Auto),
            _ => None,
        }
    }

    pub fn from_recognition_name(name: &str) -> Self {
        let low = name.to_ascii_lowercase();
        if low.contains("deutsch") || low.contains("german") {
            Self::German
        } else if low.contains("fran") || low.contains("french") {
            Self::French
        } else if low.contains("espa") || low.contains("spanish") {
            Self::Spanish
        } else if low.contains("ital") {
            Self::Italian
        } else if low.contains("portug") {
            Self::Portuguese
        } else if low.contains("neder") || low.contains("dutch") {
            Self::Dutch
        } else if low.contains("pol") {
            Self::Polish
        } else if low.contains("russ") {
            Self::Russian
        } else if low.contains("japan") {
            Self::Japanese
        } else if low.contains("kore") {
            Self::Korean
        } else if low.contains("chin") {
            Self::Chinese
        } else if low.contains("arab") {
            Self::Arabic
        } else if low.contains("t\u{fc}rk") || low.contains("turk") {
            Self::Turkish
        } else if low.contains("english") {
            Self::English
        } else {
            Self::Auto
        }
    }
}

/// Zero-allocation heuristic source-language detector using Unicode scripts, diacritics, and stopwords.
pub fn detect_source_lang(text: &str) -> Lang {
    let mut cyrillic = 0u32;
    let mut hiragana_katakana = 0u32;
    let mut hangul = 0u32;
    let mut cjk = 0u32;
    let mut arabic = 0u32;

    let mut de_marks = 0u32;
    let mut fr_marks = 0u32;
    let mut es_marks = 0u32;
    let mut pt_marks = 0u32;
    let mut pl_marks = 0u32;
    let mut tr_marks = 0u32;

    for ch in text.chars() {
        match ch {
            '\u{0400}'..='\u{04FF}' => cyrillic += 1,
            '\u{3040}'..='\u{30FF}' => hiragana_katakana += 1,
            '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}' => hangul += 1,
            '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' => cjk += 1,
            '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}' => arabic += 1,
            'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü' | 'ß' => de_marks += 3,
            'à' | 'â' | 'ç' | 'è' | 'é' | 'ê' | 'ë' | 'î' | 'ï' | 'ô' | 'ù' | 'û' | 'œ' | 'À' | 'É' | 'È' => {
                fr_marks += 2;
            }
            'ñ' | '¿' | '¡' | 'Ñ' | 'á' | 'í' | 'ó' | 'ú' => es_marks += 2,
            'ã' | 'õ' | 'Ã' | 'Õ' => pt_marks += 4,
            'ą' | 'ć' | 'ę' | 'ł' | 'ń' | 'ś' | 'ź' | 'ż' | 'Ą' | 'Ć' | 'Ę' | 'Ł' | 'Ń' | 'Ś' | 'Ź' | 'Ż' => {
                pl_marks += 4;
            }
            'ğ' | 'ş' | 'ı' | 'İ' | 'Ğ' | 'Ş' => tr_marks += 4,
            _ => {}
        }
    }

    if hiragana_katakana > 0 {
        return Lang::Japanese;
    }
    if hangul > 0 {
        return Lang::Korean;
    }
    if cjk > 0 {
        return Lang::Chinese;
    }
    if cyrillic > 0 {
        return Lang::Russian;
    }
    if arabic > 0 {
        return Lang::Arabic;
    }

    let mut de_score = de_marks;
    let mut fr_score = fr_marks;
    let mut es_score = es_marks;
    let mut it_score = 0u32;
    let mut pt_score = pt_marks;
    let mut nl_score = 0u32;
    let mut pl_score = pl_marks;
    let mut tr_score = tr_marks;
    let mut en_score = 0u32;

    for raw in text.split(|c: char| !c.is_alphabetic() && c != '\'') {
        if raw.is_empty() {
            continue;
        }
        let mut buf = [0u8; 32];
        let mut len = 0usize;
        let mut ascii_only = true;
        for ch in raw.chars() {
            let lc = if ch.is_ascii_alphabetic() {
                ch.to_ascii_lowercase() as u8
            } else {
                ascii_only = false;
                break;
            };
            if len < buf.len() {
                buf[len] = lc;
                len += 1;
            }
        }
        if !ascii_only {
            // Check exact UTF-8 German/French/Polish common words quickly
            let low = raw.to_lowercase();
            match low.as_str() {
                "für" | "über" | "können" | "müssen" | "straße" | "größe" => de_score += 4,
                "être" | "français" | "très" | "après" | "voilà" | "déjà" => fr_score += 4,
                "está" | "están" | "más" | "también" | "español" | "mañana" => es_score += 4,
                "não" | "então" | "você" | "português" | "também" => pt_score += 4,
                "się" | "już" | "może" | "żeby" | "właśnie" => pl_score += 4,
                "için" | "değil" | "teşekkür" | "günaydın" | "merhaba" => tr_score += 4,
                _ => {}
            }
            continue;
        }
        let w = match std::str::from_utf8(&buf[..len]) {
            Ok(s) => s,
            Err(_) => continue,
        };
        if matches!(w, "the" | "and" | "is" | "are" | "was" | "were" | "have" | "has" | "with" | "this" | "that" | "from" | "you" | "your" | "not" | "for") {
            en_score += 3;
        }
        if matches!(w, "der" | "die" | "das" | "und" | "ist" | "sind" | "ein" | "eine" | "einer" | "eines" | "nicht" | "mit" | "auf" | "auch" | "ich" | "wir" | "wie" | "vom" | "zum" | "zur" | "aus" | "bei" | "aber" | "oder" | "hallo" | "guten") {
            de_score += 3;
        }
        if matches!(w, "le" | "la" | "les" | "des" | "une" | "est" | "sont" | "et" | "avec" | "pour" | "dans" | "que" | "qui" | "pas" | "vous" | "nous" | "je" | "bonjour" | "merci" | "mais") {
            fr_score += 3;
        }
        if matches!(w, "el" | "los" | "las" | "una" | "es" | "son" | "con" | "para" | "por" | "como" | "pero" | "hola" | "gracias" | "buenos" | "sobre") {
            es_score += 3;
        }
        if matches!(w, "il" | "lo" | "gli" | "del" | "della" | "che" | "sono" | "non" | "per" | "con" | "come" | "ciao" | "grazie" | "buongiorno" | "questo" | "questa") {
            it_score += 3;
        }
        if matches!(w, "os" | "as" | "uma" | "com" | "para" | "em" | "como" | "mas" | "obrigado" | "ola" | "bom" | "voce") {
            pt_score += 3;
        }
        if matches!(w, "het" | "een" | "van" | "dat" | "met" | "zijn" | "voor" | "niet" | "op" | "ook" | "maar" | "hallo" | "dank") {
            nl_score += 3;
        }
        if matches!(w, "nie" | "jest" | "tak" | "oraz" | "jak" | "dla" | "czy" | "czesc" | "dziekuje") {
            pl_score += 3;
        }
        if matches!(w, "ve" | "bir" | "bu" | "icin" | "ile" | "ama" | "merhaba" | "evet") {
            tr_score += 3;
        }
    }

    let candidates = [
        (Lang::English, en_score),
        (Lang::German, de_score),
        (Lang::French, fr_score),
        (Lang::Spanish, es_score),
        (Lang::Italian, it_score),
        (Lang::Portuguese, pt_score),
        (Lang::Dutch, nl_score),
        (Lang::Polish, pl_score),
        (Lang::Turkish, tr_score),
    ];
    let mut best = (Lang::English, 0u32);
    for (lang, score) in candidates {
        if score > best.1 {
            best = (lang, score);
        }
    }
    best.0
}

#[derive(Debug, Clone)]
pub struct TranslateRequest {
    pub id: u64,
    pub text: String,
    pub from: Lang,
    pub to: Lang,
}

#[derive(Debug, Clone)]
pub struct TranslateOutcome {
    pub id: u64,
    pub result: Result<String, String>,
    pub offline_fallback: bool,
    pub detected_from: Option<Lang>,
}

pub struct TranslateService {
    tx: mpsc::Sender<TranslateRequest>,
    rx: mpsc::Receiver<TranslateOutcome>,
    next_id: u64,
    in_flight_id: Option<u64>,
}

impl TranslateService {
    pub fn new(wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<TranslateRequest>();
        let (res_tx, res_rx) = mpsc::channel::<TranslateOutcome>();
        let _ = std::thread::Builder::new()
            .name("notesys-translate".into())
            .spawn(move || {
                let mut cache: rustc_hash::FxHashMap<(Lang, Lang, String), (String, bool, Option<Lang>)> =
                    rustc_hash::FxHashMap::default();
                while let Ok(mut req) = req_rx.recv() {
                    while let Ok(newer) = req_rx.try_recv() {
                        req = newer;
                    }
                    let cache_key = (req.from, req.to, req.text.trim().to_string());
                    let (result, offline_fallback, detected_from) =
                        if let Some((cached, off, det)) = cache.get(&cache_key) {
                            (Ok(cached.clone()), *off, *det)
                        } else {
                            let res = translate_blocking(&req.text, req.from, req.to);
                            if let Ok(ref translated) = res.0 {
                                if cache.len() >= 512 {
                                    cache.clear();
                                }
                                cache.insert(cache_key, (translated.clone(), res.1, res.2));
                            }
                            res
                        };
                    if res_tx
                        .send(TranslateOutcome {
                            id: req.id,
                            result,
                            offline_fallback,
                            detected_from,
                        })
                        .is_err()
                    {
                        break;
                    }
                    if let Some(ref w) = wake {
                        w();
                    }
                }
            });
        Self {
            tx: req_tx,
            rx: res_rx,
            next_id: 1,
            in_flight_id: None,
        }
    }

    pub fn is_busy(&self) -> bool {
        self.in_flight_id.is_some()
    }

    pub fn submit(&mut self, text: impl Into<String>, from: Lang, to: Lang) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.in_flight_id = Some(id);
        let _ = self.tx.send(TranslateRequest {
            id,
            text: text.into(),
            from,
            to,
        });
        id
    }

    pub fn poll(&mut self) -> Option<TranslateOutcome> {
        let mut latest = None;
        while let Ok(out) = self.rx.try_recv() {
            latest = Some(out);
        }
        if let Some(ref out) = latest
            && self.in_flight_id == Some(out.id)
        {
            self.in_flight_id = None;
        }
        latest
    }
}

pub fn build_gtx_url(text: &str, from: Lang, to: Lang) -> String {
    let q = crate::cloud::url_encode(text);
    let src = if from == Lang::Auto { "auto" } else { from.code() };
    let tl = to.code();
    format!("https://translate.googleapis.com/translate_a/single?client=gtx&sl={src}&tl={tl}&dt=t&q={q}")
}

pub fn parse_gtx_json(body: &str) -> Result<(String, Option<Lang>), String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("Invalid GTX translation response: {e}"))?;
    let segments = v
        .get(0)
        .and_then(|s| s.as_array())
        .ok_or_else(|| "Translation response missing segments".to_string())?;
    let mut out = String::new();
    for seg in segments {
        if let Some(piece) = seg.get(0).and_then(|p| p.as_str()) {
            out.push_str(piece);
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return Err("Translation service returned empty result".to_string());
    }
    let detected = v.get(2).and_then(|d| d.as_str()).and_then(Lang::from_code);
    Ok((trimmed.to_string(), detected))
}

pub fn build_mymemory_url(text: &str, from: Lang, to: Lang) -> String {
    let q = crate::cloud::url_encode(text);
    let resolved = if from == Lang::Auto {
        detect_source_lang(text)
    } else {
        from
    };
    let pair = crate::cloud::url_encode(&format!("{}|{}", resolved.code(), to.code()));
    format!("https://api.mymemory.translated.net/get?q={q}&langpair={pair}")
}

pub fn parse_mymemory_json(body: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(body).map_err(|e| format!("Invalid translation response: {e}"))?;
    let status = v.get("responseStatus").and_then(|s| s.as_u64()).unwrap_or(200);
    let translated = v
        .get("responseData")
        .and_then(|d| d.get("translatedText"))
        .and_then(|t| t.as_str())
        .map(str::trim)
        .unwrap_or("");
    if status != 200 || translated.is_empty() {
        let details = v
            .get("responseDetails")
            .and_then(|d| d.as_str())
            .unwrap_or("Translation service returned no result");
        return Err(details.to_string());
    }
    Ok(translated.to_string())
}

fn offline_glossary_lookup(text: &str, to: Lang) -> Option<String> {
    let low = text.trim().to_ascii_lowercase();
    if low.is_empty() || low.split_whitespace().count() > 3 {
        return None;
    }
    const ENTRIES: &[(&str, &str, &str, &str, &str)] = &[
        ("hello", "Hallo", "Bonjour", "Hola", "Ciao"),
        ("thank you", "Danke", "Merci", "Gracias", "Grazie"),
        ("thanks", "Danke", "Merci", "Gracias", "Grazie"),
        ("please", "Bitte", "S'il vous plait", "Por favor", "Per favore"),
        ("yes", "Ja", "Oui", "Si", "Si"),
        ("no", "Nein", "Non", "No", "No"),
        ("page", "Seite", "Page", "Pagina", "Pagina"),
        ("notes", "Notizen", "Notes", "Notas", "Note"),
        ("note", "Notiz", "Note", "Nota", "Nota"),
        ("summary", "Zusammenfassung", "Resume", "Resumen", "Riepilogo"),
        ("example", "Beispiel", "Exemple", "Ejemplo", "Esempio"),
        ("equation", "Gleichung", "Equation", "Ecuacion", "Equazione"),
        ("definition", "Definition", "Definition", "Definicion", "Definizione"),
        ("chapter", "Kapitel", "Chapitre", "Capitulo", "Capitolo"),
        ("today", "Heute", "Aujourd'hui", "Hoy", "Oggi"),
        ("good morning", "Guten Morgen", "Bonjour", "Buenos dias", "Buongiorno"),
        ("good evening", "Guten Abend", "Bonsoir", "Buenas tardes", "Buonasera"),
        ("homework", "Hausaufgabe", "Devoirs", "Tarea", "Compiti"),
        ("exam", "Prufung", "Examen", "Examen", "Esame"),
        ("question", "Frage", "Question", "Pregunta", "Domanda"),
        ("answer", "Antwort", "Reponse", "Respuesta", "Risposta"),
        ("important", "Wichtig", "Important", "Importante", "Importante"),
    ];
    for &(en, de, fr, es, it) in ENTRIES {
        let matched = low == en
            || low.eq_ignore_ascii_case(de)
            || low.eq_ignore_ascii_case(fr)
            || low.eq_ignore_ascii_case(es)
            || low.eq_ignore_ascii_case(it);
        if matched {
            let out = match to {
                Lang::English => en,
                Lang::German => de,
                Lang::French => fr,
                Lang::Spanish => es,
                Lang::Italian => it,
                _ => return None,
            };
            return Some(out.to_string());
        }
    }
    None
}

fn split_translation_chunks(text: &str, max_bytes: usize) -> Vec<String> {
    if text.len() <= max_bytes {
        return vec![text.to_string()];
    }
    let mut chunks = Vec::new();
    let mut current = String::new();
    for para in text.split('\n') {
        let p = para.trim();
        if p.is_empty() {
            if !current.is_empty() {
                current.push('\n');
            }
            continue;
        }
        if !current.is_empty() && current.len() + p.len() < max_bytes {
            current.push('\n');
            current.push_str(p);
            continue;
        }
        if !current.is_empty() {
            chunks.push(std::mem::take(&mut current));
        }
        if p.len() <= max_bytes {
            current.push_str(p);
        } else {
            for word in p.split_whitespace() {
                if !current.is_empty() && current.len() + word.len() + 1 > max_bytes {
                    chunks.push(std::mem::take(&mut current));
                }
                if word.len() > max_bytes {
                    for ch in word.chars() {
                        if current.len() + ch.len_utf8() > max_bytes && !current.is_empty() {
                            chunks.push(std::mem::take(&mut current));
                        }
                        current.push(ch);
                    }
                } else {
                    if !current.is_empty() {
                        current.push(' ');
                    }
                    current.push_str(word);
                }
            }
        }
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    chunks
}

fn translate_gtx_chunk(chunk: &str, from: Lang, to: Lang) -> Result<(String, Option<Lang>), String> {
    let url = build_gtx_url(chunk, from, to);
    let mut req = crate::cloud::http::HttpRequest::get(url);
    req.timeout_secs = 4;
    let resp = crate::cloud::http::default_client()
        .send(&req)
        .map_err(|e| format!("Network error: {e}"))?;
    if resp.status >= 400 {
        return Err(format!("GTX HTTP {}", resp.status));
    }
    parse_gtx_json(&resp.text())
}

fn translate_mymemory_chunk(chunk: &str, from: Lang, to: Lang) -> (Result<String, String>, bool) {
    let url = build_mymemory_url(chunk, from, to);
    let mut req = crate::cloud::http::HttpRequest::get(url);
    req.timeout_secs = 4;
    match crate::cloud::http::default_client().send(&req) {
        Ok(resp) if resp.status < 400 => match parse_mymemory_json(&resp.text()) {
            Ok(translated) => (Ok(translated), false),
            Err(e) => {
                if let Some(off) = offline_glossary_lookup(chunk, to) {
                    (Ok(off), true)
                } else {
                    (Err(e), false)
                }
            }
        },
        Ok(resp) => {
            if let Some(off) = offline_glossary_lookup(chunk, to) {
                (Ok(off), true)
            } else {
                (Err(format!("Translation service returned HTTP {}", resp.status)), false)
            }
        }
        Err(_) => {
            if let Some(off) = offline_glossary_lookup(chunk, to) {
                (Ok(off), true)
            } else {
                (Err("Offline: connect to the internet to translate longer passages.".to_string()), true)
            }
        }
    }
}

fn translate_blocking(text: &str, from: Lang, to: Lang) -> (Result<String, String>, bool, Option<Lang>) {
    let _perf = crate::perf::scope(crate::perf::Metric::Translate);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return (Err("Enter text to translate.".to_string()), false, None);
    }
    let guessed_src = if from == Lang::Auto {
        detect_source_lang(trimmed)
    } else {
        from
    };
    if from != Lang::Auto && from == to {
        return (Ok(trimmed.to_string()), false, Some(from));
    }

    // 1. Primary path: Google GTX (auto-detects accurately, supports long blocks in 1 request).
    let gtx_chunks = split_translation_chunks(trimmed, 1800);
    let mut gtx_out = Vec::with_capacity(gtx_chunks.len());
    let mut detected = if from == Lang::Auto { Some(guessed_src) } else { None };
    let mut gtx_ok = true;
    for chunk in gtx_chunks {
        match translate_gtx_chunk(&chunk, from, to) {
            Ok((part, gtx_det)) => {
                if from == Lang::Auto && gtx_det.is_some() {
                    detected = gtx_det;
                }
                gtx_out.push(part);
            }
            Err(_) => {
                gtx_ok = false;
                break;
            }
        }
    }
    if gtx_ok && !gtx_out.is_empty() {
        return (Ok(gtx_out.join("\n")), false, detected);
    }

    // 2. Fallback: MyMemory with resolved non-Auto source lang so it never emits `en|en`.
    let resolved_src = detected.unwrap_or(guessed_src);
    if resolved_src == to {
        return (Ok(trimmed.to_string()), false, Some(resolved_src));
    }
    let chunks = split_translation_chunks(trimmed, 420);
    let mut out = Vec::with_capacity(chunks.len());
    let mut used_offline = false;
    for chunk in chunks {
        let (res, offline) = translate_mymemory_chunk(&chunk, resolved_src, to);
        used_offline |= offline;
        match res {
            Ok(part) => out.push(part),
            Err(err) => return (Err(err), used_offline, detected),
        }
    }
    (Ok(out.join(" ")), used_offline, detected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_mymemory_url_and_parses_json() {
        let url = build_mymemory_url("Hello world", Lang::English, Lang::German);
        assert!(url.contains("langpair=en%7Cde"), "{url}");
        assert!(url.contains("q=Hello%20world"), "{url}");

        let ok = r#"{"responseData":{"translatedText":"Hallo Welt"},"responseStatus":200}"#;
        assert_eq!(parse_mymemory_json(ok).unwrap(), "Hallo Welt");

        let bad = r#"{"responseData":{"translatedText":""},"responseStatus":403,"responseDetails":"Limit"}"#;
        assert!(parse_mymemory_json(bad).is_err());
    }

    #[test]
    fn detects_common_scripts_and_european_languages() {
        assert_eq!(detect_source_lang("Das ist ein gutes Beispiel für die Note."), Lang::German);
        assert_eq!(detect_source_lang("Bonjour, c'est une très bonne journée."), Lang::French);
        assert_eq!(detect_source_lang("Hola amigo, ¿cómo está usted mañana?"), Lang::Spanish);
        assert_eq!(detect_source_lang("Привет мир, как дела"), Lang::Russian);
        assert_eq!(detect_source_lang("こんにちは世界"), Lang::Japanese);
        assert_eq!(detect_source_lang("你好世界"), Lang::Chinese);
        assert_eq!(detect_source_lang("مرحبا بالعالم"), Lang::Arabic);
        assert_eq!(detect_source_lang("The quick brown fox jumps over the lazy dog."), Lang::English);
    }

    #[test]
    fn mymemory_auto_detect_uses_detected_language_not_en() {
        let de_url = build_mymemory_url("Das ist gut für dich", Lang::Auto, Lang::English);
        assert!(de_url.contains("langpair=de%7Cen"), "{de_url}");
        let ru_url = build_mymemory_url("Привет мир", Lang::Auto, Lang::English);
        assert!(ru_url.contains("langpair=ru%7Cen"), "{ru_url}");
    }

    #[test]
    fn parses_google_gtx_response_and_detected_lang() {
        let sample = r#"[[["Hello world","Hallo Welt",null,null,10],[" How are you?"," Wie geht es dir?",null,null,10]],null,"de"]"#;
        let (text, det) = parse_gtx_json(sample).unwrap();
        assert_eq!(text, "Hello world How are you?");
        assert_eq!(det, Some(Lang::German));
        let url = build_gtx_url("Hallo Welt", Lang::Auto, Lang::English);
        assert!(url.contains("client=gtx") && url.contains("sl=auto") && url.contains("tl=en"));
    }

    #[test]
    fn offline_glossary_handles_common_terms_and_recognition_lang() {
        assert_eq!(offline_glossary_lookup("Summary", Lang::German).as_deref(), Some("Zusammenfassung"));
        assert_eq!(offline_glossary_lookup("Zusammenfassung", Lang::English).as_deref(), Some("summary"));
        assert_eq!(Lang::from_recognition_name("Deutsch"), Lang::German);
        assert_eq!(Lang::from_recognition_name("Auto Detect"), Lang::Auto);
    }

    #[test]
    fn splits_long_passages_into_safe_chunks() {
        let long = vec!["paragraph word".repeat(35); 6].join("\n\n");
        let chunks = split_translation_chunks(&long, 420);
        assert!(chunks.len() > 2);
        assert!(chunks.iter().all(|c| c.len() <= 420));
    }
}
