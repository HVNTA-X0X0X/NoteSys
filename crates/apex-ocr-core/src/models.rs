use crate::error::OcrError;
use crate::types::DetTier;
use std::path::{Path, PathBuf};

/// Paths to Tier-1 ONNX model files and character dictionary on disk.
#[derive(Debug, Clone)]
pub struct ModelPaths {
    pub det_onnx: PathBuf,
    pub rec_onnx: PathBuf,
    pub dict_txt: PathBuf,
    pub cls_onnx: Option<PathBuf>,
}

/// Paths to local VisionEncoderDecoder ONNX models (used for offline Math LaTeX & Handwriting).
#[derive(Debug, Clone)]
pub struct Seq2SeqModelPaths {
    pub encoder_onnx: PathBuf,
    pub decoder_onnx: PathBuf,
    pub tokenizer_json: PathBuf,
    pub config_json: PathBuf,
}

impl Seq2SeqModelPaths {
    pub fn is_present(&self) -> bool {
        [
            &self.encoder_onnx,
            &self.decoder_onnx,
            &self.tokenizer_json,
        ]
        .into_iter()
        .all(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0))
    }
}


/// Paths to single-graph `PP-FormulaNet_plus-M` ONNX math recognition model.
#[derive(Debug, Clone)]
pub struct FormulaNetModelPaths {
    pub model_onnx: PathBuf,
    pub tokenizer_json: PathBuf,
}

impl FormulaNetModelPaths {
    pub fn is_present(&self) -> bool {
        [&self.model_onnx, &self.tokenizer_json]
            .into_iter()
            .all(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0))
    }
}

/// Returns `true` when `pack` is a PP-OCRv3 script pack (`arabic`, `hindi`, `tamil`, `telugu`).
pub fn is_v3_only_pack(pack: &str) -> bool {
    matches!(pack, "arabic" | "hindi" | "tamil" | "telugu")
}

/// Default per-user cache directory for lightweight OCR models.
pub fn default_model_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local).join("apex-ocr").join("models");
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return PathBuf::from(profile)
                .join(".cache")
                .join("apex-ocr")
                .join("models");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
            return PathBuf::from(xdg).join("apex-ocr").join("models");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".cache")
                .join("apex-ocr")
                .join("models");
        }
    }
    PathBuf::from(".apex-ocr-models")
}

/// All downloadable Tier-1 OCR recognition packs hosted in `monkt/paddleocr-onnx`.
pub const AVAILABLE_OCR_PACKS: &[(&str, &str)] = &[
    ("english", "English (PP-OCRv5, ~7.5 MB)"),
    (
        "latin",
        "35+ Latin/European languages: DE, FR, ES, IT, PT, NL, PL, SV, TR, VI, ID, etc. (PP-OCRv5, ~7.5 MB)",
    ),
    (
        "chinese",
        "Chinese (Simplified/Traditional), Japanese (Kanji/Kana), Pinyin + English (PP-OCRv5, ~80 MB)",
    ),
    ("korean", "Korean Hangul + English (PP-OCRv5, ~14 MB)"),
    ("eslav", "Cyrillic: Russian, Ukrainian, Bulgarian, Belarusian, Serbian (PP-OCRv5, ~7.5 MB)"),
    ("greek", "Greek alphabet + math symbols (PP-OCRv5, ~7.5 MB)"),
    ("thai", "Thai script (PP-OCRv5, ~7.5 MB)"),
    ("arabic", "Arabic, Persian/Farsi, Urdu, Pashto, Kurdish (PP-OCRv3, ~8.6 MB)"),
    ("hindi", "Devanagari: Hindi, Marathi, Nepali, Sanskrit (PP-OCRv3, ~8.6 MB)"),
    ("tamil", "Tamil script (PP-OCRv3, ~8 MB)"),
    ("telugu", "Telugu script (PP-OCRv3, ~8 MB)"),
];

/// Default 4-language bidirectional EN <-> FR / DE / JA translation pairs.
pub const STARTER_TRANSLATION_PAIRS: &[(&str, &str)] = &[
    ("en", "fr"),
    ("fr", "en"),
    ("en", "de"),
    ("de", "en"),
    ("en", "ja"),
    ("ja", "en"),
];

/// Popular additional Opus-MT / MarianMT language pairs downloadable on demand (`~85-115 MB` each).
pub const EXTRA_TRANSLATION_PAIRS: &[(&str, &str, &str)] = &[
    ("en", "es", "English -> Spanish"),
    ("es", "en", "Spanish -> English"),
    ("en", "it", "English -> Italian"),
    ("it", "en", "Italian -> English"),
    ("en", "zh", "English -> Chinese"),
    ("zh", "en", "Chinese -> English"),
    ("en", "ru", "English -> Russian"),
    ("ru", "en", "Russian -> English"),
    ("en", "ar", "English -> Arabic"),
    ("ar", "en", "Arabic -> English"),
    ("en", "nl", "English -> Dutch"),
    ("nl", "en", "Dutch -> English"),
    ("en", "sv", "English -> Swedish"),
    ("sv", "en", "Swedish -> English"),
    ("en", "hi", "English -> Hindi"),
    ("hi", "en", "Hindi -> English"),
    ("en", "uk", "English -> Ukrainian"),
    ("uk", "en", "Ukrainian -> English"),
    ("fr", "de", "French -> German (direct, or uses EN pivot if omitted)"),
    ("de", "fr", "German -> French (direct, or uses EN pivot if omitted)"),
];

/// Map user-supplied language names/ISO codes to the canonical PaddleOCR pack folder in `languages/`.
pub fn canonical_ocr_pack(language: &str) -> String {
    let raw_lower = language.trim().to_ascii_lowercase().replace('_', "-");
    let primary = raw_lower.split('-').next().unwrap_or(raw_lower.as_str());
    let candidate = match raw_lower.as_str() {
        "zh-cn" | "zh-tw" | "zh-hk" | "zh-hans" | "zh-hant" | "auto detect" | "all installed scripts (multi-language)" => raw_lower.as_str(),
        _ => primary,
    };
    match candidate {
        "en" | "eng" | "english" | "eng_latn" => "english".to_string(),
        "fr" | "fra" | "fre" | "french" | "francais" | "français" | "fra_latn" | "de" | "deu"
        | "ger" | "german" | "deutsch" | "deu_latn" | "es" | "spa" | "spanish" | "espanol"
        | "español" | "spa_latn" | "it" | "ita" | "italian" | "italiano" | "ita_latn" | "pt"
        | "por" | "portuguese" | "português" | "por_latn" | "nl" | "nld" | "dut" | "dutch"
        | "nederlands" | "nld_latn" | "pl" | "pol" | "polish" | "polski" | "pol_latn" | "sv"
        | "swe" | "swedish" | "svenska" | "swe_latn" | "da" | "dan" | "danish" | "dansk"
        | "dan_latn" | "fi" | "fin" | "finnish" | "suomi" | "fin_latn" | "no" | "nb" | "nob"
        | "nn" | "nno" | "nor" | "norwegian" | "norsk" | "nob_latn" | "nno_latn" | "cs" | "ces"
        | "cze" | "czech" | "čeština" | "ces_latn" | "ro" | "ron" | "rum" | "romanian"
        | "română" | "ron_latn" | "hu" | "hun" | "hungarian" | "magyar" | "hun_latn" | "tr"
        | "tur" | "turkish" | "türkçe" | "tur_latn" | "vi" | "vie" | "vietnamese" | "tiếng việt"
        | "vie_latn" | "id" | "ind" | "indonesian" | "bahasa indonesia" | "ind_latn" | "ms"
        | "msa" | "may" | "malay" | "ca" | "cat" | "catalan" | "català" | "cat_latn" | "hr"
        | "hrv" | "croatian" | "hrv_latn" | "bs" | "bos" | "bosnian" | "sq" | "sqi" | "alb"
        | "albanian" | "is" | "isl" | "ice" | "icelandic" | "cy" | "cym" | "wel" | "welsh"
        | "ga" | "gle" | "irish" | "af" | "afr" | "afrikaans" | "uz" | "uzb" | "uzbek" | "sk"
        | "slk" | "slo" | "slovak" | "slk_latn" | "sl" | "slv" | "slovenian" | "slv_latn" | "et"
        | "est" | "estonian" | "est_latn" | "lv" | "lav" | "lvs" | "latvian" | "lvs_latn" | "lt"
        | "lit" | "lithuanian" | "lit_latn" | "sw" | "swa" | "swh" | "swahili" | "swh_latn"
        | "fil" | "filipino" | "tl" | "tgl" | "tagalog" | "tgl_latn" | "latin" | "multilingual" | "multi" => {
            "latin".to_string()
        }
        "ja" | "jp" | "jpn" | "japan" | "japanese" | "日本語" | "jpn_jpan" | "zh" | "ch" | "chi"
        | "zho" | "chinese" | "中文" | "zh-cn" | "zh_cn" | "zh-tw" | "zh_tw" | "zh-hans"
        | "zh_hans" | "zh-hant" | "zh_hant" | "zho_hans" | "zho_hant" => "chinese".to_string(),
        "ko" | "kor" | "korean" | "한국어" | "kor_hang" => "korean".to_string(),
        "ar" | "ara" | "arb" | "arabic" | "العربية" | "arb_arab" | "fa" | "fas" | "per" | "pes"
        | "persian" | "farsi" | "pes_arab" | "ur" | "urd" | "urdu" | "urd_arab" => {
            "arabic".to_string()
        }
        "ru" | "rus" | "russian" | "русский" | "rus_cyrl" | "uk" | "ukr" | "ukrainian"
        | "українська" | "ukr_cyrl" | "be" | "bel" | "belarusian" | "bg" | "bul" | "bulgarian"
        | "bul_cyrl" | "sr" | "srp" | "serbian" | "srp_cyrl" | "cyrillic" | "eslav" => {
            "eslav".to_string()
        }
        "el" | "ell" | "gre" | "greek" | "ελληνικά" | "ell_grek" => "greek".to_string(),
        "hi" | "hin" | "hindi" | "हिन्दी" | "hin_deva" | "mr" | "mar" | "marathi" | "mar_deva"
        | "ne" | "nep" | "nepali" | "sa" | "san" | "sanskrit" | "devanagari" => {
            "hindi".to_string()
        }
        "az" | "aze" | "azerbaijani" | "eu" | "eus" | "basque" | "gl" | "glg" | "galician"
        | "mt" | "mlt" | "maltese" | "eo" | "epo" | "esperanto" | "la" | "lat" | "ha" | "hau"
        | "hausa" | "yo" | "yor" | "yoruba" | "so" | "som" | "somali" | "jv" | "jav"
        | "javanese" | "su" | "sun" | "sundanese" | "lb" | "ltz" | "luxembourgish" | "oc"
        | "occitan" | "br" | "bre" | "breton" | "gd" | "gla" | "scottish gaelic" => {
            "latin".to_string()
        }
        "mk" | "mkd" | "macedonian" | "kk" | "kaz" | "kazakh" | "ky" | "kir" | "kyrgyz"
        | "tg" | "tgk" | "tajik" | "mn" | "mon" | "mongolian" => "eslav".to_string(),
        "ps" | "pus" | "pashto" | "ku" | "kur" | "kurdish" | "sd" | "snd" | "sindhi"
        | "ug" | "uig" | "uyghur" => "arabic".to_string(),
        "bho" | "bhojpuri" | "mai" | "maithili" | "kok" | "konkani" | "hi-in" => {
            "hindi".to_string()
        }
        "ta" | "tam" | "tamil" | "தமிழ்" | "tam_taml" => "tamil".to_string(),
        "te" | "tel" | "telugu" | "తెలుగు" | "tel_telu" => "telugu".to_string(),
        "th" | "tha" | "thai" | "ไทย" | "tha_thai" => "thai".to_string(),
        "yue" | "cantonese" | "zh-hk" | "zh-mo" => "chinese".to_string(),
        "auto" | "all" | "auto detect" | "all installed scripts (multi-language)" => {
            "latin".to_string()
        }
        other => other.to_string(),
    }
}

/// Normalize language names, ISO-639-1/2 codes, or FLORES-200 tags into canonical ISO-2 pair tags (`en`, `fr`, `de`, `ja`, ...).
pub fn canonical_iso2(code: &str) -> String {
    match code.trim().to_ascii_lowercase().as_str() {
        "en" | "eng" | "english" | "eng_latn" => "en".to_string(),
        "fr" | "fra" | "fre" | "french" | "francais" | "fra_latn" => "fr".to_string(),
        "de" | "deu" | "ger" | "german" | "deutsch" | "deu_latn" => "de".to_string(),
        "ja" | "jp" | "jpn" | "jap" | "japan" | "japanese" | "jpn_jpan" => "ja".to_string(),
        "es" | "spa" | "spanish" | "espanol" | "spa_latn" => "es".to_string(),
        "it" | "ita" | "italian" | "ita_latn" => "it".to_string(),
        "pt" | "por" | "portuguese" | "por_latn" => "pt".to_string(),
        "nl" | "nld" | "dut" | "dutch" | "nld_latn" => "nl".to_string(),
        "pl" | "pol" | "polish" | "pol_latn" => "pl".to_string(),
        "ru" | "rus" | "russian" | "rus_cyrl" => "ru".to_string(),
        "uk" | "ukr" | "ukrainian" | "ukr_cyrl" => "uk".to_string(),
        "zh" | "ch" | "chi" | "zho" | "chinese" | "zh-cn" | "zh_cn" | "zh-tw" | "zh_tw"
        | "zh-hans" | "zh_hans" | "zh-hant" | "zh_hant" | "zho_hans" | "zho_hant" => {
            "zh".to_string()
        }
        "ko" | "kor" | "korean" | "kor_hang" => "ko".to_string(),
        "ar" | "ara" | "arb" | "arabic" | "arb_arab" => "ar".to_string(),
        "hi" | "hin" | "hindi" | "hin_deva" => "hi".to_string(),
        "tr" | "tur" | "turkish" | "tur_latn" => "tr".to_string(),
        "vi" | "vie" | "vietnamese" | "vie_latn" => "vi".to_string(),
        "th" | "tha" | "thai" | "tha_thai" => "th".to_string(),
        "id" | "ind" | "indonesian" | "ind_latn" => "id".to_string(),
        "he" | "iw" | "heb" | "hebrew" | "heb_hebr" => "he".to_string(),
        "el" | "ell" | "gre" | "greek" | "ell_grek" => "el".to_string(),
        "sv" | "swe" | "swedish" | "swe_latn" => "sv".to_string(),
        "no" | "nb" | "nob" | "nn" | "nno" | "norwegian" | "nob_latn" | "nno_latn" => {
            "no".to_string()
        }
        "da" | "dan" | "danish" | "dan_latn" => "da".to_string(),
        "fi" | "fin" | "finnish" | "fin_latn" => "fi".to_string(),
        "cs" | "ces" | "cze" | "czech" | "ces_latn" => "cs".to_string(),
        "ro" | "ron" | "rum" | "romanian" | "ron_latn" => "ro".to_string(),
        "hu" | "hun" | "hungarian" | "hun_latn" => "hu".to_string(),
        "bg" | "bul" | "bulgarian" | "bul_cyrl" => "bg".to_string(),
        "ca" | "cat" | "catalan" | "cat_latn" => "ca".to_string(),
        "fa" | "fas" | "per" | "pes" | "persian" | "farsi" | "pes_arab" => "fa".to_string(),
        "ur" | "urd" | "urdu" | "urd_arab" => "ur".to_string(),
        other => other.to_string(),
    }
}

/// Resolve expected model file paths for a given directory, language pack, and detector tier.
pub fn resolve_model_paths(model_dir: &Path, language: &str, det_tier: DetTier) -> ModelPaths {
    let lang = canonical_ocr_pack(language);
    let lang_dir = model_dir.join("languages").join(&lang);
    let det_mobile = model_dir.join("det_mobile.onnx");
    let det_server = model_dir.join("det_v5.onnx");
    let det_legacy = model_dir.join("det.onnx");
    let det_onnx = match det_tier {
        DetTier::Mobile => {
            if det_mobile.exists() || (!det_server.exists() && !det_legacy.exists()) {
                det_mobile
            } else if det_legacy.exists() {
                det_legacy
            } else {
                det_server
            }
        }
        DetTier::Server => {
            if det_server.exists() || !det_mobile.exists() {
                det_server
            } else {
                det_mobile
            }
        }
    };
    let cls_candidate = model_dir.join("cls.onnx");
    ModelPaths {
        det_onnx,
        rec_onnx: lang_dir.join("rec.onnx"),
        dict_txt: lang_dir.join("dict.txt"),
        cls_onnx: cls_candidate.exists().then_some(cls_candidate),
    }
}

/// Resolve offline Pix2Text MFR 1.5 Math-to-LaTeX ONNX paths.
pub fn resolve_math_model_paths(model_dir: &Path) -> Seq2SeqModelPaths {
    let dir = model_dir.join("math");
    let merged = dir.join("decoder_model_merged.onnx");
    let decoder_onnx = if merged.exists() {
        merged
    } else {
        dir.join("decoder_model.onnx")
    };
    Seq2SeqModelPaths {
        encoder_onnx: dir.join("encoder_model.onnx"),
        decoder_onnx,
        tokenizer_json: dir.join("tokenizer.json"),
        config_json: dir.join("config.json"),
    }
}

/// Resolve offline INT8 quantized TrOCR-base-handwritten ONNX paths (`Xenova/trocr-base-handwritten`).
/// Automatically prefers the KV-cached `decoder_model_merged_quantized.onnx` when present.
pub fn resolve_handwriting_model_paths(model_dir: &Path) -> Seq2SeqModelPaths {
    let dir = model_dir.join("handwriting_base");
    let merged = dir.join("decoder_model_merged_quantized.onnx");
    let legacy = dir.join("decoder_model_quantized.onnx");
    let decoder_onnx = if merged.exists() || !legacy.exists() {
        merged
    } else {
        legacy
    };
    Seq2SeqModelPaths {
        encoder_onnx: dir.join("encoder_model_quantized.onnx"),
        decoder_onnx,
        tokenizer_json: dir.join("tokenizer.json"),
        config_json: dir.join("config.json"),
    }
}

/// Resolve optional neural layout detector ONNX path (PP-DocLayout-L INT8 / PP-DocLayoutV3).
pub fn resolve_layout_model_path(model_dir: &Path) -> PathBuf {
    model_dir.join("layout").join("pp_doclayout.onnx")
}

/// Resolve offline NLLB-200 distilled 600M INT8 translation ONNX paths (`Xenova/nllb-200-distilled-600M`).
pub fn resolve_translation_model_paths(model_dir: &Path) -> Seq2SeqModelPaths {
    let dir = model_dir.join("translation_nllb200");
    Seq2SeqModelPaths {
        encoder_onnx: dir.join("encoder_model_quantized.onnx"),
        decoder_onnx: dir.join("decoder_model_merged_quantized.onnx"),
        tokenizer_json: dir.join("tokenizer.json"),
        config_json: dir.join("config.json"),
    }
}

/// Verify that required Tier-1 model files exist and are non-empty.
pub fn ensure_models_present(paths: &ModelPaths) -> Result<(), OcrError> {
    for p in [&paths.det_onnx, &paths.rec_onnx, &paths.dict_txt] {
        let meta = std::fs::metadata(p).map_err(|_| OcrError::MissingModel {
            path: p.display().to_string(),
        })?;
        if meta.len() == 0 {
            return Err(OcrError::MissingModel {
                path: p.display().to_string(),
            });
        }
    }
    Ok(())
}

/// Resolve lightweight per-pair MarianMT/Opus-MT INT8 ONNX translation paths (`translation_pairs/{src}-{tgt}`).
pub fn resolve_translation_pair_paths(
    model_dir: &Path,
    src: &str,
    tgt: &str,
) -> Seq2SeqModelPaths {
    let s = canonical_iso2(src);
    let t = canonical_iso2(tgt);
    let dir = model_dir.join("translation_pairs").join(format!("{s}-{t}"));
    Seq2SeqModelPaths {
        encoder_onnx: dir.join("encoder_model_quantized.onnx"),
        decoder_onnx: dir.join("decoder_model_merged_quantized.onnx"),
        tokenizer_json: dir.join("tokenizer.json"),
        config_json: dir.join("config.json"),
    }
}

/// Candidate HuggingFace ONNX repositories for a directed language pair `src -> tgt`.
pub fn translation_pair_hf_repos(src: &str, tgt: &str) -> Vec<String> {
    let s = canonical_iso2(src);
    let t = canonical_iso2(tgt);
    match (s.as_str(), t.as_str()) {
        ("en", "ja") => vec![
            "Kadonox/fugumt-en-ja-onnx".to_string(),
            "Xenova/opus-mt-en-jap".to_string(),
        ],
        ("ja", "en") => vec![
            "Xenova/opus-mt-ja-en".to_string(),
            "onnx-community/opus-mt-ja-en".to_string(),
        ],
        ("en", "fr") => vec!["Xenova/opus-mt-en-fr".to_string()],
        ("fr", "en") => vec!["Xenova/opus-mt-fr-en".to_string()],
        ("en", "de") => vec!["Xenova/opus-mt-en-de".to_string()],
        ("de", "en") => vec!["Xenova/opus-mt-de-en".to_string()],
        _ => vec![
            format!("Xenova/opus-mt-{s}-{t}"),
            format!("onnx-community/opus-mt-{s}-{t}"),
        ],
    }
}

/// List installed Tier-1 OCR recognition packs (`languages/<pack>`).
pub fn list_installed_ocr_packs(model_dir: &Path) -> Vec<String> {
    let lang_root = model_dir.join("languages");
    let Ok(rd) = std::fs::read_dir(&lang_root) else {
        return Vec::new();
    };
    let mut packs: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let dir = e.path();
            let rec_ok = std::fs::metadata(dir.join("rec.onnx")).is_ok_and(|m| m.len() > 0);
            let dict_ok = std::fs::metadata(dir.join("dict.txt")).is_ok_and(|m| m.len() > 0);
            if rec_ok && dict_ok {
                e.file_name().into_string().ok()
            } else {
                None
            }
        })
        .collect();
    packs.sort();
    packs
}

/// List installed lightweight MarianMT translation pairs (`translation_pairs/<src>-<tgt>`).
pub fn list_installed_translation_pairs(model_dir: &Path) -> Vec<String> {
    let root = model_dir.join("translation_pairs");
    let Ok(rd) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut pairs: Vec<String> = rd
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let (s, t) = name.split_once('-')?;
            if resolve_translation_pair_paths(model_dir, s, t).is_present() {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    pairs.sort();
    pairs
}

/// Download URLs for a language pack (PP-OCRv4 mobile ~4.5MB or PP-OCRv5 server ~84MB det + rec).
pub fn model_urls(
    language: &str,
    det_tier: DetTier,
) -> (Vec<String>, Vec<String>, Vec<String>, Vec<String>) {
    let lang = canonical_ocr_pack(language);
    let det_urls = match det_tier {
        DetTier::Mobile => vec![
            "https://huggingface.co/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_det_infer.onnx".to_string(),
            "https://huggingface.co/monkt/paddleocr-onnx/resolve/main/detection/v3/det.onnx".to_string(),
        ],
        DetTier::Server => vec![
            "https://huggingface.co/monkt/paddleocr-onnx/resolve/main/detection/v5/det.onnx".to_string(),
            "https://huggingface.co/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_det_server_infer.onnx".to_string(),
        ],
    };
    let rec_urls = vec![
        format!("https://huggingface.co/monkt/paddleocr-onnx/resolve/main/languages/{lang}/rec.onnx"),
        "https://huggingface.co/SWHL/RapidOCR/resolve/main/PP-OCRv4/ch_PP-OCRv4_rec_infer.onnx".to_string(),
    ];
    let dict_urls = vec![
        format!("https://huggingface.co/monkt/paddleocr-onnx/resolve/main/languages/{lang}/dict.txt"),
    ];
    let cls_urls = vec![
        "https://huggingface.co/SWHL/RapidOCR/resolve/main/PP-OCRv1/ch_ppocr_mobile_v2.0_cls_infer.onnx".to_string(),
    ];
    (det_urls, rec_urls, dict_urls, cls_urls)
}

#[cfg(feature = "http")]
pub fn download_models(
    model_dir: &Path,
    language: &str,
    det_tier: DetTier,
    include_cls: bool,
    force: bool,
) -> Result<ModelPaths, OcrError> {
    let lang = canonical_ocr_pack(language);
    let lang_dir = model_dir.join("languages").join(&lang);
    std::fs::create_dir_all(&lang_dir)?;

    let det_path = match det_tier {
        DetTier::Mobile => model_dir.join("det_mobile.onnx"),
        DetTier::Server => model_dir.join("det_v5.onnx"),
    };
    let rec_path = lang_dir.join("rec.onnx");
    let dict_path = lang_dir.join("dict.txt");
    let cls_path = model_dir.join("cls.onnx");

    let (det_urls, rec_urls, dict_urls, cls_urls) = model_urls(&lang, det_tier);

    download_first_valid(&det_urls, &det_path, force)?;
    download_first_valid(&rec_urls, &rec_path, force)?;
    download_first_valid(&dict_urls, &dict_path, force)?;
    let cls_onnx = if include_cls {
        download_first_valid(&cls_urls, &cls_path, force)?;
        Some(cls_path)
    } else {
        cls_path.exists().then_some(cls_path)
    };

    Ok(ModelPaths {
        det_onnx: det_path,
        rec_onnx: rec_path,
        dict_txt: dict_path,
        cls_onnx,
    })
}


/// Resolve offline `PP-FormulaNet_plus-M` single-graph ONNX math recognition paths.
pub fn resolve_formulanet_model_paths(model_dir: &Path) -> FormulaNetModelPaths {
    let dir = model_dir.join("math_formulanet");
    FormulaNetModelPaths {
        model_onnx: dir.join("PP-FormulaNet_plus-M.onnx"),
        tokenizer_json: dir.join("tokenizer.json"),
    }
}

/// Download all 11 official multilingual OCR packs (50+ languages) + detector + angle cls.
#[cfg(feature = "http")]
pub fn download_all_ocr_packs(
    model_dir: &Path,
    det_tier: DetTier,
    include_cls: bool,
    force: bool,
) -> Result<usize, OcrError> {
    let mut installed = 0usize;
    for &(pack, _) in AVAILABLE_OCR_PACKS {
        download_models(model_dir, pack, det_tier, include_cls && installed == 0, force)?;
        installed += 1;
    }
    Ok(installed)
}

/// Download `PP-FormulaNet_plus-M` ONNX math recognition model (Apache 2.0).
#[cfg(feature = "http")]
pub fn download_formulanet_models(
    model_dir: &Path,
    force: bool,
) -> Result<FormulaNetModelPaths, OcrError> {
    let paths = resolve_formulanet_model_paths(model_dir);
    download_first_valid(
        &[
            "https://huggingface.co/opendatalab/MinerU-4_models_onnx/resolve/main/MFR/pp_formulanet_plus_m/PP-FormulaNet_plus-M.onnx".to_string(),
            "https://huggingface.co/seeyuer/pp-formulanet-plus-m-optimized/resolve/main/PP-FormulaNet_plus-M.onnx".to_string(),
        ],
        &paths.model_onnx,
        force,
    )?;
    download_first_valid(
        &[
            "https://huggingface.co/ningpp/PP-FormulaNet-L-ONNX/resolve/main/tokenizer.json".to_string(),
            "https://huggingface.co/breezedeus/pix2text-mfr-1.5/resolve/main/tokenizer.json".to_string(),
        ],
        &paths.tokenizer_json,
        force,
    )?;
    Ok(paths)
}

/// Download offline Pix2Text MFR 1.5 Math-to-LaTeX ONNX models (~114 MB total).
#[cfg(feature = "http")]
pub fn download_math_models(model_dir: &Path, force: bool) -> Result<Seq2SeqModelPaths, OcrError> {
    let paths = resolve_math_model_paths(model_dir);
    let base = "https://huggingface.co/breezedeus/pix2text-mfr-1.5/resolve/main";
    download_first_valid(
        &[format!("{base}/encoder_model.onnx")],
        &paths.encoder_onnx,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/decoder_model.onnx")],
        &paths.decoder_onnx,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/tokenizer.json")],
        &paths.tokenizer_json,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/config.json")],
        &paths.config_json,
        force,
    )?;
    Ok(paths)
}

/// Download offline INT8 quantized TrOCR-base-handwritten ONNX models (`Xenova/trocr-base-handwritten`).
#[cfg(feature = "http")]
pub fn download_handwriting_models(
    model_dir: &Path,
    force: bool,
) -> Result<Seq2SeqModelPaths, OcrError> {
    let paths = resolve_handwriting_model_paths(model_dir);
    let base = "https://huggingface.co/Xenova/trocr-base-handwritten/resolve/main";
    download_first_valid(
        &[format!("{base}/onnx/encoder_model_quantized.onnx")],
        &paths.encoder_onnx,
        force,
    )?;
    download_first_valid(
        &[
            format!("{base}/onnx/decoder_model_merged_quantized.onnx"),
            format!("{base}/onnx/decoder_model_quantized.onnx"),
        ],
        &paths.decoder_onnx,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/tokenizer.json")],
        &paths.tokenizer_json,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/config.json")],
        &paths.config_json,
        force,
    )?;
    Ok(paths)
}


/// Download optional neural document-layout detector ONNX (~34 MB INT8 PP-DocLayout-L, Apache 2.0).
#[cfg(feature = "http")]
pub fn download_layout_model(model_dir: &Path, force: bool) -> Result<PathBuf, OcrError> {
    let path = resolve_layout_model_path(model_dir);
    download_first_valid(
        &[
            "https://huggingface.co/Ralutet/PP-DocLayout-L-onnx-int8/resolve/main/pp-doclayout-l.onnx".to_string(),
            "https://huggingface.co/blue-guardrails/pp-doclayout-v3-onnx/resolve/main/onnx/inference.onnx".to_string(),
        ],
        &path,
        force,
    )?;
    Ok(path)
}

/// Download a lightweight per-pair MarianMT/Opus-MT INT8 ONNX model (`~85-115 MB`).
#[cfg(feature = "http")]
pub fn download_translation_pair(
    model_dir: &Path,
    src: &str,
    tgt: &str,
    force: bool,
) -> Result<Seq2SeqModelPaths, OcrError> {
    let s = canonical_iso2(src);
    let t = canonical_iso2(tgt);
    if s == t {
        return Err(OcrError::Translation(format!(
            "source and target languages are identical (`{s}`)"
        )));
    }
    let paths = resolve_translation_pair_paths(model_dir, &s, &t);
    if !force && paths.is_present() {
        return Ok(paths);
    }

    let repos = translation_pair_hf_repos(&s, &t);
    let mut last_err = None;
    for (idx, repo) in repos.iter().enumerate() {
        let base = format!("https://huggingface.co/{repo}/resolve/main");
        let attempt_force = force || idx > 0;
        let step = download_first_valid(
            &[format!("{base}/onnx/encoder_model_quantized.onnx")],
            &paths.encoder_onnx,
            attempt_force,
        )
        .and_then(|_| {
            download_first_valid(
                &[format!("{base}/onnx/decoder_model_merged_quantized.onnx")],
                &paths.decoder_onnx,
                attempt_force,
            )
        })
        .and_then(|_| {
            download_first_valid(
                &[format!("{base}/tokenizer.json")],
                &paths.tokenizer_json,
                attempt_force,
            )
        })
        .and_then(|_| {
            download_first_valid(
                &[format!("{base}/config.json")],
                &paths.config_json,
                attempt_force,
            )
        });
        match step {
            Ok(()) => return Ok(paths),
            Err(e) => {
                last_err = Some(e);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| {
        OcrError::Http(format!("no translation repository available for `{s}-{t}`"))
    }))
}

/// Download the 6 lightweight starter translation pairs for English, French, German, and Japanese.
#[cfg(feature = "http")]
pub fn download_starter_translation_pairs(
    model_dir: &Path,
    force: bool,
) -> Result<Vec<(String, Seq2SeqModelPaths)>, OcrError> {
    let mut out = Vec::with_capacity(STARTER_TRANSLATION_PAIRS.len());
    for &(src, tgt) in STARTER_TRANSLATION_PAIRS {
        let paths = download_translation_pair(model_dir, src, tgt, force)?;
        out.push((format!("{src}-{tgt}"), paths));
    }
    Ok(out)
}

/// Download offline INT8 quantized NLLB-200 distilled 600M ONNX models (200 languages).
#[cfg(feature = "http")]
pub fn download_translation_models(
    model_dir: &Path,
    force: bool,
) -> Result<Seq2SeqModelPaths, OcrError> {
    let paths = resolve_translation_model_paths(model_dir);
    let base = "https://huggingface.co/Xenova/nllb-200-distilled-600M/resolve/main";
    download_first_valid(
        &[format!("{base}/onnx/encoder_model_quantized.onnx")],
        &paths.encoder_onnx,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/onnx/decoder_model_merged_quantized.onnx")],
        &paths.decoder_onnx,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/tokenizer.json")],
        &paths.tokenizer_json,
        force,
    )?;
    download_first_valid(
        &[format!("{base}/config.json")],
        &paths.config_json,
        force,
    )?;
    Ok(paths)
}

#[cfg(feature = "http")]
fn download_first_valid(urls: &[String], dest: &Path, force: bool) -> Result<(), OcrError> {
    if !force && dest.exists() && std::fs::metadata(dest).is_ok_and(|m| m.len() > 0) {
        return Ok(());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(900)))
        .build()
        .into();

    let mut last_err = String::new();
    for url in urls {
        match agent.get(url).call() {
            Ok(mut resp) => {
                const MAX_MODEL_BYTES: u64 = 700 * 1024 * 1024;
                let tmp = dest.with_extension("part");
                let written = {
                    let mut reader = std::io::Read::take(resp.body_mut().as_reader(), MAX_MODEL_BYTES + 1);
                    let mut file = std::fs::File::create(&tmp)?;
                    std::io::copy(&mut reader, &mut file)?
                };
                if written > MAX_MODEL_BYTES {
                    let _ = std::fs::remove_file(&tmp);
                    last_err = format!("asset from {url} exceeded 700 MiB safety limit");
                    continue;
                }
                let size = written;
                if size == 0 {
                    let _ = std::fs::remove_file(&tmp);
                    last_err = format!("empty response from {url}");
                    continue;
                }
                // Verify optional pinned SHA-256 sidecar (`<file>.sha256`) before trusting downloaded weights.
                let pin_path = dest.with_extension("sha256");
                if let Ok(actual) = sha256_file_hex(&tmp) {
                    if let Ok(expected_raw) = std::fs::read_to_string(&pin_path) {
                        let expected = expected_raw.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
                        if !expected.is_empty() && actual != expected {
                            let _ = std::fs::remove_file(&tmp);
                            last_err = format!("SHA-256 mismatch for {url}: expected {expected}, got {actual}");
                            continue;
                        }
                    } else {
                        let _ = std::fs::write(&pin_path, format!("{actual}  {url}
"));
                    }
                }
                if dest.exists() {
                    let _ = std::fs::remove_file(dest);
                }
                std::fs::rename(&tmp, dest)?;
                return Ok(());
            }
            Err(e) => {
                last_err = format!("{url}: {e}");
            }
        }
    }

    Err(OcrError::Http(format!(
        "failed to download asset `{}`: {last_err}",
        dest.display()
    )))
}

/// Self-contained pure-Rust SHA-256 digest (zero extra crate dependencies) for ONNX model verification.
pub fn sha256_file_hex(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
        0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let compress = |h: &mut [u32; 8], block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        let dlt = [a, b, c, d, e, f, g, hh];
        for i in 0..8 { h[i] = h[i].wrapping_add(dlt[i]); }
    };
    let mut file = std::fs::File::open(path)?;
    let mut buf = [0u8; 64 * 1024];
    let mut block = [0u8; 64];
    let mut blen = 0usize;
    let mut total_bits = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 { break; }
        total_bits = total_bits.wrapping_add((n as u64) * 8);
        let mut off = 0;
        while off < n {
            let take = (64 - blen).min(n - off);
            block[blen..blen + take].copy_from_slice(&buf[off..off + take]);
            blen += take;
            off += take;
            if blen == 64 {
                compress(&mut h, &block);
                blen = 0;
            }
        }
    }
    block[blen] = 0x80;
    blen += 1;
    if blen > 56 {
        block[blen..64].fill(0);
        compress(&mut h, &block);
        blen = 0;
    }
    block[blen..56].fill(0);
    block[56..64].copy_from_slice(&total_bits.to_be_bytes());
    compress(&mut h, &block);
    Ok(h.iter().map(|w| format!("{w:08x}")).collect())
}
