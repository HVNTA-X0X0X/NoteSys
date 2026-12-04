use crate::error::OcrError;
use crate::inference::get_ort_env;
use crate::models::{
    Seq2SeqModelPaths, canonical_iso2, resolve_translation_model_paths,
    resolve_translation_pair_paths,
};
use crate::types::{BlockKind, CancelToken, DocumentBlock, OcrPage};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{HasSelectedOutputs, OutputSelector, RunOptions, Session, SessionInputValue};
use ort::value::{DynValue, Tensor, TensorRef};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(serde::Deserialize)]
struct HfTokenizerFile {
    model: HfModel,
    #[serde(default)]
    added_tokens: Vec<HfAddedToken>,
}

#[derive(serde::Deserialize)]
struct HfAddedToken {
    id: u32,
    content: String,
    #[serde(default)]
    special: bool,
}

#[derive(serde::Deserialize)]
struct HfModel {
    #[serde(default)]
    unk_id: Option<u32>,
    vocab: HfVocab,
    #[serde(default)]
    merges: Vec<HfMergeEntry>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum HfVocab {
    Map(HashMap<String, u32>),
    Unigram(Vec<(String, f32)>),
    Objects(Vec<HfVocabObj>),
}

#[derive(serde::Deserialize)]
struct HfVocabObj {
    content: String,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum HfMergeEntry {
    Str(String),
    Pair(String, String),
}

/// Pure-Rust HuggingFace `tokenizer.json` encoder + decoder for NLLB-200
/// (supports BPE with both string and array `merges`, Unigram Viterbi fallback,
/// `Metaspace` pre-tokenization, `<0xXX>` byte fallback, and 200 FLORES-200 tags).
#[derive(Debug, Clone)]
pub struct NllbTokenizer {
    vocab: HashMap<String, u32>,
    id_to_token: Vec<String>,
    special_ids: HashSet<u32>,
    lang_tokens: HashMap<String, u32>,
    lang_token_ids: HashSet<u32>,
    merge_ranks: HashMap<(u32, u32), (u32, u32)>,
    unigram_scores: Vec<f32>,
    byte_tokens: [Option<u32>; 256],
    unk_id: u32,
    eos_id: u32,
    pad_id: u32,
}

#[inline]
fn set_id_token(id_to_token: &mut Vec<String>, id: u32, tok: String) {
    let idx = id as usize;
    if idx >= id_to_token.len() {
        id_to_token.resize_with(idx + 1, String::new);
    }
    id_to_token[idx] = tok;
}

impl NllbTokenizer {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, OcrError> {
        let file = std::fs::File::open(path.as_ref())?;
        let reader = std::io::BufReader::with_capacity(64 * 1024, file);
        let parsed: HfTokenizerFile = serde_json::from_reader(reader)?;
        Self::from_parsed(parsed)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, OcrError> {
        let parsed: HfTokenizerFile = serde_json::from_str(raw)?;
        Self::from_parsed(parsed)
    }

    fn from_parsed(parsed: HfTokenizerFile) -> Result<Self, OcrError> {
        let HfTokenizerFile {
            model,
            added_tokens,
        } = parsed;

        let mut vocab: HashMap<String, u32>;
        let mut id_to_token: Vec<String>;
        let mut special_ids: HashSet<u32> = HashSet::new();
        let mut lang_tokens: HashMap<String, u32> = HashMap::new();
        let mut lang_token_ids: HashSet<u32> = HashSet::new();
        let mut unigram_scores: Vec<f32> = Vec::new();
        let mut merge_ranks: HashMap<(u32, u32), (u32, u32)> = HashMap::new();

        match model.vocab {
            HfVocab::Map(map) => {
                let max_id = map.values().copied().max().unwrap_or(0) as usize;
                id_to_token = vec![String::new(); max_id + 1 + added_tokens.len()];
                for (tok, &id32) in &map {
                    set_id_token(&mut id_to_token, id32, tok.clone());
                    if is_control_token(tok) {
                        special_ids.insert(id32);
                    }
                    if is_flores_tag(tok) {
                        lang_tokens.insert(tok.clone(), id32);
                        lang_token_ids.insert(id32);
                    }
                }
                vocab = map;
            }
            HfVocab::Unigram(arr) => {
                vocab = HashMap::with_capacity(arr.len());
                id_to_token = vec![String::new(); arr.len() + added_tokens.len()];
                unigram_scores = Vec::with_capacity(arr.len());
                for (idx, (tok, score)) in arr.into_iter().enumerate() {
                    let id32 = idx as u32;
                    if is_control_token(&tok) {
                        special_ids.insert(id32);
                    }
                    if is_flores_tag(&tok) {
                        lang_tokens.insert(tok.clone(), id32);
                        lang_token_ids.insert(id32);
                    }
                    set_id_token(&mut id_to_token, id32, tok.clone());
                    vocab.insert(tok, id32);
                    unigram_scores.push(score);
                }
            }
            HfVocab::Objects(arr) => {
                vocab = HashMap::with_capacity(arr.len());
                id_to_token = vec![String::new(); arr.len() + added_tokens.len()];
                for (idx, item) in arr.into_iter().enumerate() {
                    let id32 = idx as u32;
                    let tok = item.content;
                    if is_control_token(&tok) {
                        special_ids.insert(id32);
                    }
                    if is_flores_tag(&tok) {
                        lang_tokens.insert(tok.clone(), id32);
                        lang_token_ids.insert(id32);
                    }
                    set_id_token(&mut id_to_token, id32, tok.clone());
                    vocab.insert(tok, id32);
                }
            }
        }

        if !model.merges.is_empty() {
            merge_ranks.reserve(model.merges.len());
            let mut merged = String::with_capacity(64);
            for (rank, entry) in model.merges.into_iter().enumerate() {
                let pair = match entry {
                    HfMergeEntry::Str(ref s) => s.split_once(' '),
                    HfMergeEntry::Pair(ref a, ref b) => Some((a.as_str(), b.as_str())),
                };
                if let Some((left, right)) = pair
                    && let (Some(&lid), Some(&rid)) = (vocab.get(left), vocab.get(right)) {
                        merged.clear();
                        merged.push_str(left);
                        merged.push_str(right);
                        if let Some(&mid) = vocab.get(&merged) {
                            merge_ranks.insert((lid, rid), (rank as u32, mid));
                        }
                    }
            }
        }

        for item in added_tokens {
            let id32 = item.id;
            if item.special || is_control_token(&item.content) {
                special_ids.insert(id32);
            }
            if is_flores_tag(&item.content) {
                lang_tokens.insert(item.content.clone(), id32);
                lang_token_ids.insert(id32);
            }
            set_id_token(&mut id_to_token, id32, item.content.clone());
            vocab.insert(item.content, id32);
        }

        if vocab.is_empty() {
            return Err(OcrError::InvalidCharset(
                "NLLB tokenizer.json contains no vocabulary entries".to_string(),
            ));
        }

        let unk_id = vocab
            .get("<unk>")
            .copied()
            .or(model.unk_id)
            .unwrap_or(1);
        let eos_id = vocab.get("</s>").copied().unwrap_or(2);
        let pad_id = vocab.get("<pad>").copied().unwrap_or(1);

        let mut byte_tokens = [None; 256];
        for b in 0u8..=255 {
            let upper = format!("<0x{b:02X}>");
            let lower = format!("<0x{b:02x}>");
            byte_tokens[b as usize] = vocab.get(&upper).or_else(|| vocab.get(&lower)).copied();
        }

        Ok(Self {
            vocab,
            id_to_token,
            special_ids,
            lang_tokens,
            lang_token_ids,
            merge_ranks,
            unigram_scores,
            byte_tokens,
            unk_id,
            eos_id,
            pad_id,
        })
    }

    /// Encode text for MarianMT / Opus-MT (`WhitespaceSplit` + `Metaspace(▁)` + `</s>`).
    pub fn encode_marian(&self, text: &str) -> Vec<i64> {
        let mut body: Vec<u32> = Vec::new();
        for word in text.split_whitespace() {
            let mut token_str = String::with_capacity(word.len() + 4);
            token_str.push('▁');
            token_str.push_str(word);
            if !self.unigram_scores.is_empty() {
                body.extend(self.encode_unigram(&token_str));
            } else if !self.merge_ranks.is_empty() {
                body.extend(self.encode_bpe(&token_str));
            } else {
                body.extend(self.encode_greedy(&token_str));
            }
        }
        if body.len() > 510 {
            body.truncate(510);
        }
        let mut out = Vec::with_capacity(body.len() + 1);
        for id in body {
            out.push(id as i64);
        }
        out.push(self.eos_id as i64);
        out
    }

    pub fn lang_id(&self, code: &str) -> Result<u32, OcrError> {
        let resolved = resolve_nllb_lang_code(code);
        if let Some(&id) = self.lang_tokens.get(&resolved) {
            return Ok(id);
        }
        if let Some(&id) = self.vocab.get(&resolved) {
            return Ok(id);
        }
        Err(OcrError::Translation(format!(
            "unsupported or missing NLLB-200 language code `{code}` (resolved to `{resolved}`)"
        )))
    }

    pub fn encode(&self, text: &str, src_lang: &str) -> Result<Vec<i64>, OcrError> {
        let src_id = self.lang_id(src_lang)?;
        let normalized = metaspace_pretokenize(text);
        if normalized.is_empty() {
            return Ok(vec![src_id as i64, self.eos_id as i64]);
        }

        let mut body: Vec<u32> = if !self.merge_ranks.is_empty() {
            self.encode_bpe(&normalized)
        } else if !self.unigram_scores.is_empty() {
            self.encode_unigram(&normalized)
        } else {
            self.encode_greedy(&normalized)
        };

        if body.len() > 510 {
            body.truncate(510);
        }

        let mut out = Vec::with_capacity(body.len() + 2);
        out.push(src_id as i64);
        for id in body {
            out.push(id as i64);
        }
        out.push(self.eos_id as i64);
        Ok(out)
    }

    fn encode_bpe(&self, normalized: &str) -> Vec<u32> {
        let mut ids: Vec<u32> = Vec::with_capacity(normalized.chars().count());
        let mut tmp = [0u8; 4];
        for ch in normalized.chars() {
            let s = ch.encode_utf8(&mut tmp);
            if let Some(&id) = self.vocab.get(s) {
                ids.push(id);
            } else {
                let mut pushed_byte = false;
                for &b in s.as_bytes() {
                    if let Some(bid) = self.byte_tokens[b as usize] {
                        ids.push(bid);
                        pushed_byte = true;
                    }
                }
                if !pushed_byte {
                    ids.push(self.unk_id);
                }
            }
        }

        while ids.len() >= 2 {
            let mut best_rank = u32::MAX;
            let mut best_pair: Option<(u32, u32)> = None;
            let mut best_merged = 0u32;

            for i in 0..(ids.len() - 1) {
                if let Some(&(rank, merged)) = self.merge_ranks.get(&(ids[i], ids[i + 1]))
                    && rank < best_rank {
                        best_rank = rank;
                        best_pair = Some((ids[i], ids[i + 1]));
                        best_merged = merged;
                    }
            }

            let Some((a, b)) = best_pair else {
                break;
            };

            let mut next: Vec<u32> = Vec::with_capacity(ids.len());
            let mut i = 0usize;
            while i < ids.len() {
                if i + 1 < ids.len() && ids[i] == a && ids[i + 1] == b {
                    next.push(best_merged);
                    i += 2;
                } else {
                    next.push(ids[i]);
                    i += 1;
                }
            }
            ids = next;
        }
        ids
    }

    fn encode_unigram(&self, normalized: &str) -> Vec<u32> {
        let len = normalized.len();
        let mut char_bounds: Vec<usize> = normalized.char_indices().map(|(i, _)| i).collect();
        char_bounds.push(len);

        let n = char_bounds.len() - 1;
        let mut best_score = vec![f32::NEG_INFINITY; n + 1];
        let mut back = vec![(0usize, self.unk_id); n + 1];
        best_score[0] = 0.0;

        for i in 0..n {
            if !best_score[i].is_finite() {
                continue;
            }
            let max_chars = 32.min(n - i);
            let mut matched_any = false;
            for l in 1..=max_chars {
                let sub = &normalized[char_bounds[i]..char_bounds[i + l]];
                if let Some(&id) = self.vocab.get(sub) {
                    let score = self
                        .unigram_scores
                        .get(id as usize)
                        .copied()
                        .unwrap_or(-10.0);
                    let cand = best_score[i] + score;
                    if cand > best_score[i + l] {
                        best_score[i + l] = cand;
                        back[i + l] = (i, id);
                        matched_any = true;
                    }
                }
            }
            if !matched_any || !best_score[i + 1].is_finite() {
                let ch = &normalized[char_bounds[i]..char_bounds[i + 1]];
                let fallback_id = self.vocab.get(ch).copied().unwrap_or(self.unk_id);
                let cand = best_score[i] - 25.0;
                if cand > best_score[i + 1] {
                    best_score[i + 1] = cand;
                    back[i + 1] = (i, fallback_id);
                }
            }
        }

        let mut rev = Vec::new();
        let mut cur = n;
        while cur > 0 {
            let (prev, id) = back[cur];
            rev.push(id);
            cur = prev;
        }
        rev.reverse();
        rev
    }

    fn encode_greedy(&self, normalized: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        let mut pos = 0usize;
        while pos < normalized.len() {
            let rest = &normalized[pos..];
            let mut found: Option<(usize, u32)> = None;
            let mut offsets: Vec<usize> = rest.char_indices().map(|(i, _)| i).take(16).collect();
            offsets.push(rest.len());
            for &end in offsets.iter().rev() {
                if end == 0 {
                    continue;
                }
                if let Some(&id) = self.vocab.get(&rest[..end]) {
                    found = Some((end, id));
                    break;
                }
            }
            if let Some((advance, id)) = found {
                ids.push(id);
                pos += advance;
            } else {
                let ch_len = rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                ids.push(self.unk_id);
                pos += ch_len;
            }
        }
        ids
    }

    pub fn decode(&self, ids: &[u32]) -> String {
        let mut out = String::new();
        let mut raw_bytes: Vec<u8> = Vec::new();

        for &id in ids {
            if id == self.pad_id
                || id == self.eos_id
                || id == self.unk_id
                || self.special_ids.contains(&id)
                || self.lang_token_ids.contains(&id)
            {
                continue;
            }
            let Some(tok) = self
                .id_to_token
                .get(id as usize)
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            if let Some(b) = parse_byte_token(tok) {
                raw_bytes.push(b);
                continue;
            }
            if !raw_bytes.is_empty() {
                out.push_str(&String::from_utf8_lossy(&raw_bytes));
                raw_bytes.clear();
            }
            out.push_str(tok);
        }
        if !raw_bytes.is_empty() {
            out.push_str(&String::from_utf8_lossy(&raw_bytes));
        }
        out.replace('▁', " ").trim().to_string()
    }
}

fn metaspace_pretokenize(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len() + 4);
    let mut prev_space = false;
    for ch in text.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space && !cleaned.is_empty() {
                cleaned.push('▁');
            }
            prev_space = true;
        } else {
            cleaned.push(ch);
            prev_space = false;
        }
    }
    if cleaned.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(cleaned.len() + 3);
    if !cleaned.starts_with('▁') {
        out.push('▁');
    }
    out.push_str(cleaned.trim_end_matches('▁'));
    out
}

fn parse_byte_token(tok: &str) -> Option<u8> {
    if tok.len() == 6 && tok.is_ascii() && (tok.starts_with("<0x") || tok.starts_with("<0X")) && tok.ends_with('>') {
        u8::from_str_radix(&tok[3..5], 16).ok()
    } else {
        None
    }
}

fn is_control_token(tok: &str) -> bool {
    matches!(tok, "<s>" | "</s>" | "<pad>" | "<unk>" | "<mask>")
}

fn is_flores_tag(tok: &str) -> bool {
    let b = tok.as_bytes();
    if b.len() != 8 || b[3] != b'_' {
        return false;
    }
    b[0..3].iter().all(|c| c.is_ascii_lowercase())
        && b[4].is_ascii_uppercase()
        && b[5..8].iter().all(|c| c.is_ascii_lowercase())
}

/// Normalize ISO 639-1 / 639-2 codes, language names, or FLORES-200 tags into FLORES-200 (`xxx_Yyyy`).
pub fn resolve_nllb_lang_code(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.len() == 8 {
        let b = trimmed.as_bytes();
        if b[3] == b'_'
            && b[0..3].iter().all(|c| c.is_ascii_alphabetic())
            && b[4..8].iter().all(|c| c.is_ascii_alphabetic())
        {
            return format!(
                "{}_{}{}",
                trimmed[0..3].to_ascii_lowercase(),
                trimmed[4..5].to_ascii_uppercase(),
                trimmed[5..8].to_ascii_lowercase()
            );
        }
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "en" | "eng" | "english" | "latin" => "eng_Latn",
        "de" | "deu" | "ger" | "german" | "deutsch" => "deu_Latn",
        "fr" | "fra" | "fre" | "french" | "francais" => "fra_Latn",
        "es" | "spa" | "spanish" | "espanol" => "spa_Latn",
        "it" | "ita" | "italian" => "ita_Latn",
        "pt" | "por" | "portuguese" => "por_Latn",
        "nl" | "nld" | "dut" | "dutch" => "nld_Latn",
        "pl" | "pol" | "polish" => "pol_Latn",
        "ru" | "rus" | "russian" | "cyrillic" => "rus_Cyrl",
        "uk" | "ukr" | "ukrainian" => "ukr_Cyrl",
        "zh" | "ch" | "chi" | "zho" | "chinese" | "zh-cn" | "zh_cn" | "zh-hans" | "zh_hans" => {
            "zho_Hans"
        }
        "zh-tw" | "zh_tw" | "zh-hant" | "zh_hant" | "chinese_cht" => "zho_Hant",
        "ja" | "jp" | "jpn" | "japanese" => "jpn_Jpan",
        "ko" | "kor" | "korean" => "kor_Hang",
        "ar" | "ara" | "arb" | "arabic" => "arb_Arab",
        "hi" | "hin" | "hindi" | "devanagari" => "hin_Deva",
        "tr" | "tur" | "turkish" => "tur_Latn",
        "vi" | "vie" | "vietnamese" => "vie_Latn",
        "th" | "tha" | "thai" => "tha_Thai",
        "id" | "ind" | "indonesian" => "ind_Latn",
        "ms" | "msa" | "zsm" | "malay" => "zsm_Latn",
        "he" | "iw" | "heb" | "hebrew" => "heb_Hebr",
        "el" | "ell" | "gre" | "greek" => "ell_Grek",
        "sv" | "swe" | "swedish" => "swe_Latn",
        "no" | "nb" | "nob" | "norwegian" => "nob_Latn",
        "nn" | "nno" | "nynorsk" => "nno_Latn",
        "da" | "dan" | "danish" => "dan_Latn",
        "fi" | "fin" | "finnish" => "fin_Latn",
        "cs" | "ces" | "cze" | "czech" => "ces_Latn",
        "ro" | "ron" | "rum" | "romanian" => "ron_Latn",
        "hu" | "hun" | "hungarian" => "hun_Latn",
        "bg" | "bul" | "bulgarian" => "bul_Cyrl",
        "sr" | "srp" | "serbian" => "srp_Cyrl",
        "hr" | "hrv" | "croatian" => "hrv_Latn",
        "sk" | "slk" | "slo" | "slovak" => "slk_Latn",
        "sl" | "slv" | "slovenian" => "slv_Latn",
        "ca" | "cat" | "catalan" => "cat_Latn",
        "fa" | "fas" | "per" | "pes" | "persian" | "farsi" => "pes_Arab",
        "ur" | "urd" | "urdu" => "urd_Arab",
        "bn" | "ben" | "bengali" => "ben_Beng",
        "ta" | "tam" | "tamil" => "tam_Taml",
        "te" | "tel" | "telugu" => "tel_Telu",
        "mr" | "mar" | "marathi" => "mar_Deva",
        "sw" | "swh" | "swa" | "swahili" => "swh_Latn",
        "tl" | "tgl" | "tagalog" => "tgl_Latn",
        "et" | "est" | "estonian" => "est_Latn",
        "lv" | "lvs" | "lav" | "latvian" => "lvs_Latn",
        "lt" | "lit" | "lithuanian" => "lit_Latn",
        "ka" | "kat" | "geo" | "georgian" => "kat_Geor",
        "hy" | "hye" | "arm" | "armenian" => "hye_Armn",
        _ => return trimmed.to_string(),
    }
    .to_string()
}

/// Detect dominant Unicode script in `text`, falling back to `fallback_ocr_lang` for Latin/other scripts.
pub fn detect_source_lang(text: &str, fallback_ocr_lang: &str) -> String {
    let mut kana = 0usize;
    let mut hangul = 0usize;
    let mut han = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut devanagari = 0usize;
    let mut hebrew = 0usize;
    let mut greek = 0usize;
    let mut thai = 0usize;

    for ch in text.chars() {
        let cp = ch as u32;
        match cp {
            0x3040..=0x30FF | 0x31F0..=0x31FF => kana += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => hangul += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            0x0400..=0x04FF => cyrillic += 1,
            0x0600..=0x06FF | 0x0750..=0x077F => arabic += 1,
            0x0900..=0x097F => devanagari += 1,
            0x0590..=0x05FF => hebrew += 1,
            0x0370..=0x03FF => greek += 1,
            0x0E00..=0x0E7F => thai += 1,
            _ => {}
        }
    }

    if kana > 0 {
        return "jpn_Jpan".to_string();
    }
    if hangul >= 2 || (hangul > 0 && hangul >= han) {
        return "kor_Hang".to_string();
    }
    if han > 0 {
        return "zho_Hans".to_string();
    }
    let best_non_cjk = [
        (cyrillic, "rus_Cyrl"),
        (arabic, "arb_Arab"),
        (devanagari, "hin_Deva"),
        (hebrew, "heb_Hebr"),
        (greek, "ell_Grek"),
        (thai, "tha_Thai"),
    ]
    .into_iter()
    .max_by_key(|(cnt, _)| *cnt);

    if let Some((cnt, code)) = best_non_cjk
        && cnt > 0 {
            return code.to_string();
        }

    resolve_nllb_lang_code(fallback_ocr_lang)
}

struct EncodedChunk {
    shape: Vec<usize>,
    hidden: Vec<f32>,
    src_len: usize,
}

#[derive(Clone, Copy)]
struct DecodeCfg {
    num_layers: usize,
    num_heads: usize,
    head_dim: usize,
    eos_token_id: i64,
}

fn build_seq2seq_cpu_session(
    path: &Path,
    intra_threads: usize,
    opt_level: GraphOptimizationLevel,
) -> Result<Session, OcrError> {
    let env = get_ort_env(intra_threads)?;
    let cpu_ep = ort::ep::CPU::default()
        .with_arena_allocator(false)
        .build();
    let mut b = Session::builder(&env)?
        .with_optimization_level(opt_level)
        .unwrap_or_else(|e| e.recover())
        .with_intra_threads(intra_threads.max(1))
        .unwrap_or_else(|e| e.recover())
        .with_inter_threads(1)
        .unwrap_or_else(|e| e.recover())
        .with_parallel_execution(false)
        .unwrap_or_else(|e| e.recover())
        .with_memory_pattern(false)
        .unwrap_or_else(|e| e.recover())
        .with_prepacking(false)
        .unwrap_or_else(|e| e.recover())
        .with_intra_op_spinning(false)
        .unwrap_or_else(|e| e.recover())
        .with_inter_op_spinning(false)
        .unwrap_or_else(|e| e.recover())
        .with_flush_to_zero()
        .unwrap_or_else(|e| e.recover())
        .with_execution_providers([cpu_ep])
        .unwrap_or_else(|e| e.recover());
    Ok(b.commit_from_file(path)?)
}

fn encode_with_loaded_encoder(
    encoder: &mut Session,
    enc_input_names: &[String],
    tokenized: &[Vec<i64>],
    cancel: Option<&CancelToken>,
) -> Result<Vec<EncodedChunk>, OcrError> {
    let mut encoded: Vec<EncodedChunk> = Vec::with_capacity(tokenized.len());
    for input_ids in tokenized {
        if cancel.is_some_and(CancelToken::is_cancelled) {
            return Err(OcrError::Cancelled);
        }
        let src_len = input_ids.len();
        let attn_mask = vec![1i64; src_len];
        let mut enc_feed: Vec<(Cow<'_, str>, SessionInputValue<'_>)> =
            Vec::with_capacity(enc_input_names.len());
        for name in enc_input_names {
            if name.contains("input_ids") {
                enc_feed.push((
                    Cow::Borrowed(name.as_str()),
                    TensorRef::from_array_view(([1usize, src_len], input_ids.as_slice()))?.into(),
                ));
            } else if name.contains("attention_mask") {
                enc_feed.push((
                    Cow::Borrowed(name.as_str()),
                    TensorRef::from_array_view(([1usize, src_len], attn_mask.as_slice()))?.into(),
                ));
            }
        }
        let out = encoder.run(enc_feed)?;
        let (sh, slice) = out[0].try_extract_tensor::<f32>()?;
        encoded.push(EncodedChunk {
            shape: sh.iter().map(|&d| d as usize).collect(),
            hidden: slice.to_vec(),
            src_len,
        });
    }
    Ok(encoded)
}

fn inspect_decoder_metadata(
    decoder: &Session,
    default_layers: usize,
) -> (
    Vec<String>,
    usize,
    String,
    Option<RunOptions<HasSelectedOutputs>>,
) {
    let dec_input_names: Vec<String> = decoder
        .inputs()
        .iter()
        .map(|o| o.name().to_string())
        .collect();
    let num_layers = dec_input_names
        .iter()
        .filter_map(|n| parse_kv_input_name(n).map(|(idx, _)| idx + 1))
        .max()
        .unwrap_or(default_layers);
    let logits_out_name = decoder
        .outputs()
        .iter()
        .find(|o| o.name().contains("logits"))
        .or_else(|| decoder.outputs().first())
        .map(|o| o.name().to_string())
        .unwrap_or_else(|| "logits".to_string());

    let has_present_decoder = decoder
        .outputs()
        .iter()
        .any(|o| o.name() == "present.0.decoder.key");
    let step_gt0_opts = if has_present_decoder {
        RunOptions::new().ok().map(|r| {
            let mut sel = OutputSelector::no_default().with(&logits_out_name);
            for i in 0..num_layers {
                sel = sel
                    .with(format!("present.{i}.decoder.key"))
                    .with(format!("present.{i}.decoder.value"));
            }
            r.with_outputs(sel)
        })
    } else {
        None
    };

    (dec_input_names, num_layers, logits_out_name, step_gt0_opts)
}

/// Fast, ultra-low-RAM (`< 350 MB` Peak RSS) offline translator for a directed
/// MarianMT / Opus-MT / FuguMT INT8 ONNX model (`~85-115 MB` on disk).
pub struct MarianPairTranslator {
    paths: Seq2SeqModelPaths,
    intra_threads: usize,
    sequential_sessions: bool,
    tokenizer: NllbTokenizer,
    encoder: Option<Session>,
    enc_input_names: Vec<String>,
    decoder: Option<Session>,
    dec_input_names: Vec<String>,
    logits_out_name: String,
    step_gt0_opts: Option<RunOptions<HasSelectedOutputs>>,
    num_layers: usize,
    num_heads: usize,
    head_dim: usize,
    decoder_start_token_id: i64,
    eos_token_id: i64,
    bad_token_ids: Vec<usize>,
}

impl MarianPairTranslator {
    pub fn load(paths: &Seq2SeqModelPaths, intra_threads: usize) -> Result<Self, OcrError> {
        for p in [&paths.encoder_onnx, &paths.decoder_onnx, &paths.tokenizer_json] {
            if !p.exists() {
                return Err(OcrError::MissingModel {
                    path: p.display().to_string(),
                });
            }
        }
        let cfg = parse_seq2seq_config(&paths.config_json, true);
        let tokenizer = NllbTokenizer::from_file(&paths.tokenizer_json)?;
        Ok(Self {
            paths: paths.clone(),
            intra_threads: intra_threads.max(1),
            sequential_sessions: true,
            tokenizer,
            encoder: None,
            enc_input_names: Vec::new(),
            decoder: None,
            dec_input_names: Vec::new(),
            logits_out_name: "logits".to_string(),
            step_gt0_opts: None,
            num_layers: cfg.layers,
            num_heads: cfg.heads,
            head_dim: cfg.head_dim,
            decoder_start_token_id: cfg.start_token_id,
            eos_token_id: cfg.eos_token_id,
            bad_token_ids: cfg.bad_token_ids,
        })
    }

    fn ensure_encoder_loaded(&mut self) -> Result<(), OcrError> {
        if self.encoder.is_some() {
            return Ok(());
        }
        if self.sequential_sessions {
            self.decoder = None;
            self.step_gt0_opts = None;
        }
        let encoder = build_seq2seq_cpu_session(
            &self.paths.encoder_onnx,
            self.intra_threads,
            GraphOptimizationLevel::Level1,
        )?;
        self.enc_input_names = encoder
            .inputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        self.encoder = Some(encoder);
        Ok(())
    }

    fn ensure_decoder_loaded(&mut self) -> Result<(), OcrError> {
        if self.decoder.is_some() {
            return Ok(());
        }
        if self.sequential_sessions {
            self.encoder = None;
        }
        let decoder = build_seq2seq_cpu_session(
            &self.paths.decoder_onnx,
            self.intra_threads,
            GraphOptimizationLevel::Level1,
        )?;
        let (dec_input_names, num_layers, logits_out_name, step_gt0_opts) =
            inspect_decoder_metadata(&decoder, self.num_layers);
        self.dec_input_names = dec_input_names;
        self.num_layers = num_layers;
        self.logits_out_name = logits_out_name;
        self.step_gt0_opts = step_gt0_opts;
        self.decoder = Some(decoder);
        Ok(())
    }

    pub fn translate_unique_chunks(
        &mut self,
        chunks: &[String],
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<String>, OcrError> {
        if chunks.is_empty() {
            return Ok(Vec::new());
        }
        let tokenized: Vec<Vec<i64>> = chunks
            .iter()
            .map(|c| self.tokenizer.encode_marian(c))
            .collect();

        self.ensure_encoder_loaded()?;
        let encoded = {
            let Some(encoder) = self.encoder.as_mut() else { return Err(OcrError::Translation("encoder session not loaded".into())); };
            encode_with_loaded_encoder(encoder, &self.enc_input_names, &tokenized, cancel)?
        };
        if self.sequential_sessions {
            self.encoder = None;
        }

        self.ensure_decoder_loaded()?;
        let cfg = DecodeCfg {
            num_layers: self.num_layers,
            num_heads: self.num_heads,
            head_dim: self.head_dim,
            eos_token_id: self.eos_token_id,
        };
        let initial_tokens = [self.decoder_start_token_id];
        let Some(decoder) = self.decoder.as_mut() else { return Err(OcrError::Translation("decoder session not loaded".into())); };
        let mut decoded = Vec::with_capacity(encoded.len());
        for enc in encoded {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(OcrError::Cancelled);
            }
            let tr = run_kv_decode(
                decoder,
                &self.dec_input_names,
                &self.logits_out_name,
                self.step_gt0_opts.as_ref(),
                cfg,
                &self.tokenizer,
                enc,
                &initial_tokens,
                &self.bad_token_ids,
            )?;
            decoded.push(tr);
        }
        Ok(decoded)
    }
}

/// Offline 200-language NLLB-200 translator powered by sequential encoder->decoder
/// KV-cached INT8 ONNX Runtime on CPU. Keeps 512 MB iGPU VRAM 100% untouched and
/// never holds encoder and decoder sessions resident in RAM simultaneously.
pub struct NllbTranslator {
    paths: Seq2SeqModelPaths,
    intra_threads: usize,
    sequential_sessions: bool,
    tokenizer: NllbTokenizer,
    encoder: Option<Session>,
    enc_input_names: Vec<String>,
    decoder: Option<Session>,
    dec_input_names: Vec<String>,
    logits_out_name: String,
    step_gt0_opts: Option<RunOptions<HasSelectedOutputs>>,
    num_layers: usize,
    num_heads: usize,
    head_dim: usize,
    decoder_start_token_id: i64,
    eos_token_id: i64,
}

impl NllbTranslator {
    pub fn load(paths: &Seq2SeqModelPaths, intra_threads: usize) -> Result<Self, OcrError> {
        for p in [&paths.encoder_onnx, &paths.decoder_onnx, &paths.tokenizer_json] {
            if !p.exists() {
                return Err(OcrError::MissingModel {
                    path: p.display().to_string(),
                });
            }
        }

        let log_enabled = std::env::var_os("APEX_OCR_LOG").is_some();
        let t0 = Instant::now();
        let cfg = parse_seq2seq_config(&paths.config_json, false);
        // Load tokenizer BEFORE any ONNX session so temporary parse buffers free immediately.
        let tokenizer = NllbTokenizer::from_file(&paths.tokenizer_json)?;

        if log_enabled {
            eprintln!(
                "[apex-ocr] nllb-200 tokenizer initialized in {:.1}ms (sequential two-pass ready)",
                t0.elapsed().as_secs_f64() * 1000.0
            );
        }

        Ok(Self {
            paths: paths.clone(),
            intra_threads: intra_threads.max(1),
            sequential_sessions: true,
            tokenizer,
            encoder: None,
            enc_input_names: Vec::new(),
            decoder: None,
            dec_input_names: Vec::new(),
            logits_out_name: "logits".to_string(),
            step_gt0_opts: None,
            num_layers: cfg.layers,
            num_heads: cfg.heads,
            head_dim: cfg.head_dim,
            decoder_start_token_id: cfg.start_token_id,
            eos_token_id: cfg.eos_token_id,
        })
    }

    fn ensure_encoder_loaded(&mut self) -> Result<(), OcrError> {
        if self.encoder.is_some() {
            return Ok(());
        }
        if self.sequential_sessions {
            self.decoder = None;
            self.step_gt0_opts = None;
        }
        let log_enabled = std::env::var_os("APEX_OCR_LOG").is_some();
        let t0 = Instant::now();
        let encoder = build_seq2seq_cpu_session(
            &self.paths.encoder_onnx,
            self.intra_threads,
            GraphOptimizationLevel::Disable,
        )?;
        self.enc_input_names = encoder
            .inputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        self.encoder = Some(encoder);
        if log_enabled {
            eprintln!(
                "[apex-ocr] nllb-200 encoder loaded in {:.1}ms",
                t0.elapsed().as_secs_f64() * 1000.0
            );
        }
        Ok(())
    }

    fn ensure_decoder_loaded(&mut self) -> Result<(), OcrError> {
        if self.decoder.is_some() {
            return Ok(());
        }
        if self.sequential_sessions {
            self.encoder = None;
        }
        let log_enabled = std::env::var_os("APEX_OCR_LOG").is_some();
        let t0 = Instant::now();
        let decoder = build_seq2seq_cpu_session(
            &self.paths.decoder_onnx,
            self.intra_threads,
            GraphOptimizationLevel::Disable,
        )?;
        let (dec_input_names, num_layers, logits_out_name, step_gt0_opts) =
            inspect_decoder_metadata(&decoder, self.num_layers);
        self.dec_input_names = dec_input_names;
        self.num_layers = num_layers;
        self.logits_out_name = logits_out_name;
        self.step_gt0_opts = step_gt0_opts;
        self.decoder = Some(decoder);
        if log_enabled {
            eprintln!(
                "[apex-ocr] nllb-200 decoder loaded in {:.1}ms (layers={}, dec_inputs={})",
                t0.elapsed().as_secs_f64() * 1000.0,
                self.num_layers,
                self.dec_input_names.len()
            );
        }
        Ok(())
    }

    fn translate_unique_chunks(
        &mut self,
        chunks: &[String],
        src_code: &str,
        tgt_code: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<String>, OcrError> {
        if chunks.is_empty() {
            return Ok(Vec::new());
        }

        let tgt_lang_id = self.tokenizer.lang_id(tgt_code)? as i64;
        let mut tokenized: Vec<Vec<i64>> = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            tokenized.push(self.tokenizer.encode(chunk, src_code)?);
        }

        self.ensure_encoder_loaded()?;
        let encoded = {
            let Some(encoder) = self.encoder.as_mut() else { return Err(OcrError::Translation("encoder session not loaded".into())); };
            encode_with_loaded_encoder(encoder, &self.enc_input_names, &tokenized, cancel)?
        };
        if self.sequential_sessions {
            self.encoder = None;
        }

        self.ensure_decoder_loaded()?;
        let cfg = DecodeCfg {
            num_layers: self.num_layers,
            num_heads: self.num_heads,
            head_dim: self.head_dim,
            eos_token_id: self.eos_token_id,
        };
        let initial_tokens = [self.decoder_start_token_id, tgt_lang_id];
        let Some(decoder) = self.decoder.as_mut() else { return Err(OcrError::Translation("decoder session not loaded".into())); };
        let mut decoded = Vec::with_capacity(encoded.len());
        for enc in encoded {
            if cancel.is_some_and(CancelToken::is_cancelled) {
                return Err(OcrError::Cancelled);
            }
            let tr = run_kv_decode(
                decoder,
                &self.dec_input_names,
                &self.logits_out_name,
                self.step_gt0_opts.as_ref(),
                cfg,
                &self.tokenizer,
                enc,
                &initial_tokens,
                &[],
            )?;
            decoded.push(tr);
        }
        Ok(decoded)
    }

    pub fn translate_text(
        &mut self,
        text: &str,
        src_lang: Option<&str>,
        tgt_lang: &str,
        fallback_ocr_lang: &str,
    ) -> Result<String, OcrError> {
        translate_text_with(
            text,
            src_lang,
            tgt_lang,
            fallback_ocr_lang,
            |s, t, unique| self.translate_unique_chunks(unique, s, t, None),
        )
    }

    pub fn translate_pages(
        &mut self,
        pages: &mut [OcrPage],
        src_lang: Option<&str>,
        tgt_lang: &str,
        fallback_ocr_lang: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<(), OcrError> {
        translate_pages_with(
            pages,
            src_lang,
            tgt_lang,
            fallback_ocr_lang,
            |s, t, unique| self.translate_unique_chunks(unique, s, t, cancel),
        )
    }

    pub fn translate_page(
        &mut self,
        page: &mut OcrPage,
        src_lang: Option<&str>,
        tgt_lang: &str,
        fallback_ocr_lang: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<(), OcrError> {
        self.translate_pages(
            std::slice::from_mut(page),
            src_lang,
            tgt_lang,
            fallback_ocr_lang,
            cancel,
        )
    }
}

/// Unified modular offline translator:
/// 1. Direct lightweight INT8 MarianMT/FuguMT pair (`translation_pairs/{src}-{tgt}`)
/// 2. Automatic 2-hop English pivot via MarianMT (`{src}-en` -> `en-{tgt}`)
/// 3. Optional universal 200-language NLLB-200 fallback (`translation_nllb200`)
/// 4. Clear, actionable `MissingModel` guidance when a language isn't downloaded yet.
pub struct OfflineTranslator {
    model_dir: PathBuf,
    intra_threads: usize,
    active_pair: Option<(String, MarianPairTranslator)>,
    nllb: Option<NllbTranslator>,
}

impl OfflineTranslator {
    pub fn new(model_dir: PathBuf, intra_threads: usize) -> Self {
        Self {
            model_dir,
            intra_threads: intra_threads.max(1),
            active_pair: None,
            nllb: None,
        }
    }

    fn run_marian_pair(
        &mut self,
        src_iso: &str,
        tgt_iso: &str,
        chunks: &[String],
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<String>, OcrError> {
        let key = format!("{src_iso}-{tgt_iso}");
        let reuse = self
            .active_pair
            .as_ref()
            .is_some_and(|(loaded_key, _)| loaded_key == &key);
        if !reuse {
            self.active_pair = None;
            let paths = resolve_translation_pair_paths(&self.model_dir, src_iso, tgt_iso);
            let loaded = MarianPairTranslator::load(&paths, self.intra_threads)?;
            self.active_pair = Some((key, loaded));
        }
        let Some((_, pair)) = self.active_pair.as_mut() else { return Err(OcrError::Translation("translation pair not loaded".into())); };
        pair.translate_unique_chunks(chunks, cancel)
    }

    fn translate_unique_chunks(
        &mut self,
        src_code: &str,
        tgt_code: &str,
        chunks: &[String],
        cancel: Option<&CancelToken>,
    ) -> Result<Vec<String>, OcrError> {
        if chunks.is_empty() {
            return Ok(Vec::new());
        }
        let src_iso = canonical_iso2(src_code);
        let tgt_iso = canonical_iso2(tgt_code);
        if src_iso == tgt_iso {
            return Ok(chunks.to_vec());
        }

        // 1. Direct lightweight MarianMT/Opus-MT/FuguMT pair.
        if resolve_translation_pair_paths(&self.model_dir, &src_iso, &tgt_iso).is_present() {
            self.nllb = None;
            return self.run_marian_pair(&src_iso, &tgt_iso, chunks, cancel);
        }

        // 2. Automatic 2-hop English pivot (e.g., FR -> EN -> DE) using installed pairs.
        if src_iso != "en"
            && tgt_iso != "en"
            && resolve_translation_pair_paths(&self.model_dir, &src_iso, "en").is_present()
            && resolve_translation_pair_paths(&self.model_dir, "en", &tgt_iso).is_present()
        {
            self.nllb = None;
            let en_chunks = self.run_marian_pair(&src_iso, "en", chunks, cancel)?;
            return self.run_marian_pair("en", &tgt_iso, &en_chunks, cancel);
        }

        // 3. Optional NLLB-200 fallback if user downloaded `--with-nllb200`.
        let nllb_paths = resolve_translation_model_paths(&self.model_dir);
        if nllb_paths.is_present() {
            self.active_pair = None;
            if self.nllb.is_none() {
                self.nllb = Some(NllbTranslator::load(&nllb_paths, self.intra_threads)?);
            }
            let Some(nllb) = self.nllb.as_mut() else { return Err(OcrError::Translation("NLLB session not loaded".into())); };
            let s_nllb = resolve_nllb_lang_code(src_code);
            let t_nllb = resolve_nllb_lang_code(tgt_code);
            return nllb.translate_unique_chunks(chunks, &s_nllb, &t_nllb, cancel);
        }

        // 4. Explain exact on-demand download command for the missing language pair.
        let hint = if src_iso == "en" || tgt_iso == "en" {
            format!(
                "translation pair `{src_iso}->{tgt_iso}` is not installed. Run `apex-ocr download --skip-ocr --translation-pair {src_iso}-{tgt_iso}` (or `--with-nllb200` for all 200 languages)"
            )
        } else {
            format!(
                "translation pair `{src_iso}->{tgt_iso}` is not installed. Run `apex-ocr download --skip-ocr --translation-pair {src_iso}-{tgt_iso}` (or `--translation-pair {src_iso}-en,en-{tgt_iso}`, or `--with-nllb200`)"
            )
        };
        Err(OcrError::MissingModel { path: hint })
    }

    pub fn translate_text(
        &mut self,
        text: &str,
        src_lang: Option<&str>,
        tgt_lang: &str,
        fallback_ocr_lang: &str,
    ) -> Result<String, OcrError> {
        translate_text_with(
            text,
            src_lang,
            tgt_lang,
            fallback_ocr_lang,
            |s, t, unique| self.translate_unique_chunks(s, t, unique, None),
        )
    }

    pub fn translate_pages(
        &mut self,
        pages: &mut [OcrPage],
        src_lang: Option<&str>,
        tgt_lang: &str,
        fallback_ocr_lang: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<(), OcrError> {
        translate_pages_with(
            pages,
            src_lang,
            tgt_lang,
            fallback_ocr_lang,
            |s, t, unique| self.translate_unique_chunks(s, t, unique, cancel),
        )
    }

    pub fn translate_page(
        &mut self,
        page: &mut OcrPage,
        src_lang: Option<&str>,
        tgt_lang: &str,
        fallback_ocr_lang: &str,
        cancel: Option<&CancelToken>,
    ) -> Result<(), OcrError> {
        self.translate_pages(
            std::slice::from_mut(page),
            src_lang,
            tgt_lang,
            fallback_ocr_lang,
            cancel,
        )
    }
}

fn translate_text_with<F>(
    text: &str,
    src_lang: Option<&str>,
    tgt_lang: &str,
    fallback_ocr_lang: &str,
    mut translate_fn: F,
) -> Result<String, OcrError>
where
    F: FnMut(&str, &str, &[String]) -> Result<Vec<String>, OcrError>,
{
    if text.trim().is_empty() {
        return Ok(text.to_string());
    }
    let src_code = match src_lang {
        Some(s) if !s.trim().is_empty() => resolve_nllb_lang_code(s),
        _ => detect_source_lang(text, fallback_ocr_lang),
    };
    let tgt_code = resolve_nllb_lang_code(tgt_lang);
    if canonical_iso2(&src_code) == canonical_iso2(&tgt_code) {
        return Ok(text.to_string());
    }

    let chunks = chunk_sentences(text, 350);
    let mut unique: Vec<String> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (_, chunk) in &chunks {
        if has_alphabetic_chars(chunk) && !seen.contains_key(chunk.as_str()) {
            let idx = unique.len();
            seen.insert(chunk.clone(), idx);
            unique.push(chunk.clone());
        }
    }

    let translated = translate_fn(&src_code, &tgt_code, &unique)?;

    let mut out_parts: Vec<String> = Vec::with_capacity(chunks.len() * 2);
    for (sep_before, chunk) in chunks {
        if !sep_before.is_empty() && !out_parts.is_empty() {
            out_parts.push(sep_before);
        }
        if let Some(&idx) = seen.get(chunk.as_str()) {
            out_parts.push(translated[idx].clone());
        } else {
            out_parts.push(chunk);
        }
    }
    Ok(out_parts.concat())
}

fn translate_pages_with<F>(
    pages: &mut [OcrPage],
    src_lang: Option<&str>,
    tgt_lang: &str,
    fallback_ocr_lang: &str,
    mut translate_fn: F,
) -> Result<(), OcrError>
where
    F: FnMut(&str, &str, &[String]) -> Result<Vec<String>, OcrError>,
{
    if pages.is_empty() {
        return Ok(());
    }
    let tgt_code = resolve_nllb_lang_code(tgt_lang);
    let tgt_iso = canonical_iso2(&tgt_code);
    let explicit_src = src_lang
        .filter(|s| !s.trim().is_empty())
        .map(resolve_nllb_lang_code);

    let mut page_srcs: Vec<String> = Vec::with_capacity(pages.len());
    for page in pages.iter() {
        let src = if let Some(ref s) = explicit_src {
            s.clone()
        } else {
            let sample: String = page
                .blocks
                .iter()
                .filter(|b| !matches!(b.kind, BlockKind::Formula { .. } | BlockKind::CodeBlock))
                .map(|b| b.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            detect_source_lang(&sample, fallback_ocr_lang)
        };
        page_srcs.push(src);
    }

    let mut group_order: Vec<String> = Vec::new();
    let mut group_chunks: HashMap<String, Vec<String>> = HashMap::new();
    let mut group_seen: HashMap<String, HashSet<String>> = HashMap::new();
    let mut page_chunk_counts: Vec<usize> = vec![0usize; pages.len()];

    for (pi, page) in pages.iter().enumerate() {
        let src_code = &page_srcs[pi];
        if canonical_iso2(src_code) == tgt_iso {
            continue;
        }
        let mut count_for_page = 0usize;
        let mut collect = |text: &str| {
            for (_, chunk) in chunk_sentences(text, 350) {
                if has_alphabetic_chars(&chunk) {
                    count_for_page += 1;
                    let seen = group_seen.entry(src_code.clone()).or_default();
                    if seen.insert(chunk.clone()) {
                        if !group_chunks.contains_key(src_code.as_str()) {
                            group_order.push(src_code.clone());
                        }
                        group_chunks
                            .entry(src_code.clone())
                            .or_default()
                            .push(chunk);
                    }
                }
            }
        };

        for blk in &page.blocks {
            match &blk.kind {
                BlockKind::Formula { .. } | BlockKind::CodeBlock => {}
                BlockKind::Heading { .. } | BlockKind::Paragraph => {
                    collect(&blk.text);
                }
                BlockKind::ListItem { .. } => {
                    let (_, body) = split_list_prefix(&blk.text);
                    if !body.trim().is_empty() && has_alphabetic_chars(body) {
                        collect(body);
                    }
                }
                BlockKind::Table { rows } => {
                    for row in rows {
                        for cell in row {
                            if has_alphabetic_chars(cell) {
                                collect(cell);
                            }
                        }
                    }
                }
            }
        }
        page_chunk_counts[pi] = count_for_page;
    }

    let t0 = Instant::now();
    let mut translated_by_src: HashMap<String, HashMap<String, String>> = HashMap::new();
    for src_code in group_order {
        if let Some(unique) = group_chunks.get(&src_code) {
            let decoded = translate_fn(&src_code, &tgt_code, unique)?;
            let mut map = HashMap::with_capacity(unique.len());
            for (orig, tr) in unique.iter().zip(decoded) {
                map.insert(orig.clone(), tr);
            }
            translated_by_src.insert(src_code, map);
        }
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let total_chunks: usize = page_chunk_counts.iter().sum();
    for (pi, page) in pages.iter_mut().enumerate() {
        let src_code = &page_srcs[pi];
        if canonical_iso2(src_code) == tgt_iso {
            continue;
        }
        let Some(tr_map) = translated_by_src.get(src_code.as_str()) else {
            continue;
        };
        for blk in &mut page.blocks {
            apply_translated_block(blk, tr_map);
            for line in &blk.lines {
                if let Some(raw) = page
                    .raw_lines
                    .iter_mut()
                    .find(|r| r.bbox == line.bbox || r.bbox.iou(&line.bbox) > 0.85)
                {
                    raw.text = line.text.clone();
                }
            }
        }
        let share = if total_chunks > 0 {
            elapsed_ms * (page_chunk_counts[pi] as f64 / total_chunks as f64)
        } else {
            0.0
        };
        page.timing.translate_ms += share;
        page.timing.total_ms += share;
    }
    Ok(())
}

fn reassemble_from_map(text: &str, map: &HashMap<String, String>) -> String {
    if text.trim().is_empty() {
        return text.to_string();
    }
    let chunks = chunk_sentences(text, 350);
    let mut out_parts: Vec<String> = Vec::with_capacity(chunks.len() * 2);
    for (sep_before, chunk) in chunks {
        if !sep_before.is_empty() && !out_parts.is_empty() {
            out_parts.push(sep_before);
        }
        if has_alphabetic_chars(&chunk)
            && let Some(tr) = map.get(chunk.as_str()) {
                out_parts.push(tr.clone());
                continue;
            }
        out_parts.push(chunk);
    }
    out_parts.concat()
}

fn apply_translated_block(blk: &mut DocumentBlock, map: &HashMap<String, String>) {
    match &mut blk.kind {
        BlockKind::Formula { .. } | BlockKind::CodeBlock => {}
        BlockKind::Heading { .. } | BlockKind::Paragraph => {
            blk.text = reassemble_from_map(&blk.text, map);
            propagate_text_to_lines(&blk.text, &mut blk.lines);
        }
        BlockKind::ListItem { .. } => {
            let (prefix, body) = split_list_prefix(&blk.text);
            if body.trim().is_empty() || !has_alphabetic_chars(body) {
                return;
            }
            let tr_body = reassemble_from_map(body, map);
            blk.text = format!("{prefix}{tr_body}");
            propagate_text_to_lines(&blk.text, &mut blk.lines);
        }
        BlockKind::Table { rows } => {
            let mut flat_cells = Vec::new();
            for row in rows.iter_mut() {
                for cell in row.iter_mut() {
                    if has_alphabetic_chars(cell) {
                        *cell = reassemble_from_map(cell, map);
                    }
                    flat_cells.push(cell.clone());
                }
            }
            blk.text = rows
                .iter()
                .map(|r| r.join(" | "))
                .collect::<Vec<_>>()
                .join("\n");
            if blk.lines.len() == flat_cells.len() {
                for (line, cell) in blk.lines.iter_mut().zip(flat_cells) {
                    line.text = cell;
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_kv_decode(
    decoder: &mut Session,
    dec_input_names: &[String],
    logits_out_name: &str,
    step_gt0_opts: Option<&RunOptions<HasSelectedOutputs>>,
    cfg: DecodeCfg,
    tokenizer: &NllbTokenizer,
    enc: EncodedChunk,
    initial_tokens: &[i64],
    bad_token_ids: &[usize],
) -> Result<String, OcrError> {
    let enc_shape = enc.shape;
    let enc_hidden = enc.hidden;
    let src_len = enc.src_len;
    let attn_mask = vec![1i64; src_len];

    let max_new_tokens = (src_len * 2 + 32).clamp(64, 512);

    let empty_kv =
        Tensor::<f32>::from_array(([1usize, cfg.num_heads, 0, cfg.head_dim], Vec::new()))?;
    let enc_mask_tensor = Tensor::from_array(([1usize, src_len], attn_mask))?;
    let use_cache_false = Tensor::from_array(([1usize], vec![false]))?;
    let use_cache_true = Tensor::from_array(([1usize], vec![true]))?;

    let mut past_dec_k: Vec<Option<DynValue>> = (0..cfg.num_layers).map(|_| None).collect();
    let mut past_dec_v: Vec<Option<DynValue>> = (0..cfg.num_layers).map(|_| None).collect();
    let mut past_enc_k: Vec<Option<DynValue>> = (0..cfg.num_layers).map(|_| None).collect();
    let mut past_enc_v: Vec<Option<DynValue>> = (0..cfg.num_layers).map(|_| None).collect();

    let has_use_cache = dec_input_names.iter().any(|n| n.contains("use_cache"));
    let has_kv_inputs = dec_input_names
        .iter()
        .any(|n| n.starts_with("past_key_values."));

    let mut generated_ids: Vec<u32> = Vec::with_capacity(max_new_tokens);
    let mut full_tokens: Vec<i64> = initial_tokens.to_vec();

    for step in 0..max_new_tokens {
        let step_tokens_slice: &[i64] = if step == 0 || !has_kv_inputs {
            &full_tokens
        } else {
            &full_tokens[full_tokens.len() - 1..]
        };

        let (next_id, next_dec_k, next_dec_v, next_enc_k, next_enc_v) = {
            // IMPORTANT: Never call `.clone()` on `TensorRef` (`ort` 2.0 `ValueRef::deref` -> `Value::clone`
            // spawns a 1-node `Identity` copy session). Build fresh views cleanly.
            let mut feed: Vec<(Cow<'_, str>, SessionInputValue<'_>)> =
                Vec::with_capacity(dec_input_names.len());
            for name in dec_input_names {
                let val: SessionInputValue<'_> = if name.contains("input_ids") {
                    TensorRef::from_array_view((
                        [1usize, step_tokens_slice.len()],
                        step_tokens_slice,
                    ))?
                    .into()
                } else if name.contains("encoder_hidden_states")
                    || name.contains("encoder_outputs")
                {
                    TensorRef::from_array_view((enc_shape.as_slice(), enc_hidden.as_slice()))?
                        .into()
                } else if name.contains("encoder_attention_mask") {
                    (&enc_mask_tensor).into()
                } else if name.contains("use_cache") {
                    if step == 0 {
                        (&use_cache_false).into()
                    } else {
                        (&use_cache_true).into()
                    }
                } else if let Some((idx, kind)) = parse_kv_input_name(name) {
                    if step == 0 {
                        (&empty_kv).into()
                    } else {
                        let cached = match kind {
                            KvKind::DecoderKey => past_dec_k.get(idx).and_then(|o| o.as_ref()),
                            KvKind::DecoderValue => past_dec_v.get(idx).and_then(|o| o.as_ref()),
                            KvKind::EncoderKey => past_enc_k.get(idx).and_then(|o| o.as_ref()),
                            KvKind::EncoderValue => past_enc_v.get(idx).and_then(|o| o.as_ref()),
                        };
                        match cached {
                            Some(v) => v.into(),
                            None => (&empty_kv).into(),
                        }
                    }
                } else {
                    continue;
                };
                feed.push((Cow::Borrowed(name.as_str()), val));
            }

            let mut out = if step > 0 && has_use_cache {
                match step_gt0_opts {
                    Some(opts) => decoder.run_with_options(feed, opts)?,
                    None => decoder.run(feed)?,
                }
            } else {
                decoder.run(feed)?
            };

            let next_id = {
                let logits_val = out.get(logits_out_name).unwrap_or(&out[0]);
                let (sh, logits) = logits_val.try_extract_tensor::<f32>()?;
                let (seq_out, vocab) = if sh.len() == 3 {
                    (sh[1] as usize, sh[2] as usize)
                } else if sh.len() == 2 {
                    (1usize, sh[1] as usize)
                } else {
                    return Err(OcrError::Translation(format!(
                        "unexpected translation logits shape: {:?}",
                        sh
                    )));
                };
                let last_row = &logits[(seq_out - 1) * vocab..seq_out * vocab];
                let mut best_i = 0usize;
                let mut best_v = f32::NEG_INFINITY;
                for (i, &v) in last_row.iter().enumerate() {
                    if bad_token_ids.contains(&i) {
                        continue;
                    }
                    if v > best_v {
                        best_v = v;
                        best_i = i;
                    }
                }
                best_i as i64
            };

            let mut ndk = Vec::with_capacity(cfg.num_layers);
            let mut ndv = Vec::with_capacity(cfg.num_layers);
            let mut nek = Vec::with_capacity(cfg.num_layers);
            let mut nev = Vec::with_capacity(cfg.num_layers);
            if has_kv_inputs {
                for i in 0..cfg.num_layers {
                    ndk.push(out.remove(format!("present.{i}.decoder.key")));
                    ndv.push(out.remove(format!("present.{i}.decoder.value")));
                    // Save encoder K/V strictly from step 0 (when `use_cache_branch=false`),
                    // because Optimum returns empty tensors for `present.*.encoder.*` on step >= 1.
                    if step == 0 {
                        nek.push(out.remove(format!("present.{i}.encoder.key")));
                        nev.push(out.remove(format!("present.{i}.encoder.value")));
                    }
                }
            }
            (next_id, ndk, ndv, nek, nev)
        };

        if has_kv_inputs {
            past_dec_k = next_dec_k;
            past_dec_v = next_dec_v;
            if step == 0 {
                past_enc_k = next_enc_k;
                past_enc_v = next_enc_v;
            }
        }

        if next_id == cfg.eos_token_id {
            break;
        }
        full_tokens.push(next_id);
        generated_ids.push(next_id as u32);

        let gl = generated_ids.len();
        let mut repeated = false;
        if gl >= 8 && generated_ids[gl - 8..].iter().all(|&t| t == generated_ids[gl - 1]) {
            generated_ids.truncate(gl - 7);
            repeated = true;
        } else {
            for p in 2..=8 {
                if gl >= 4 * p
                    && generated_ids[gl - p..] == generated_ids[gl - 2 * p..gl - p]
                    && generated_ids[gl - p..] == generated_ids[gl - 3 * p..gl - 2 * p]
                    && generated_ids[gl - p..] == generated_ids[gl - 4 * p..gl - 3 * p]
                {
                    generated_ids.truncate(gl - 3 * p);
                    repeated = true;
                    break;
                }
            }
        }
        if repeated {
            break;
        }
    }

    Ok(tokenizer.decode(&generated_ids))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KvKind {
    DecoderKey,
    DecoderValue,
    EncoderKey,
    EncoderValue,
}

fn parse_kv_input_name(name: &str) -> Option<(usize, KvKind)> {
    let rest = name.strip_prefix("past_key_values.")?;
    let mut parts = rest.split('.');
    let idx = parts.next()?.parse::<usize>().ok()?;
    let scope = parts.next()?;
    let kv = parts.next()?;
    match (scope, kv) {
        ("decoder", "key") => Some((idx, KvKind::DecoderKey)),
        ("decoder", "value") => Some((idx, KvKind::DecoderValue)),
        ("encoder", "key") => Some((idx, KvKind::EncoderKey)),
        ("encoder", "value") => Some((idx, KvKind::EncoderValue)),
        _ => None,
    }
}

struct ParsedSeq2SeqConfig {
    layers: usize,
    heads: usize,
    head_dim: usize,
    start_token_id: i64,
    eos_token_id: i64,
    bad_token_ids: Vec<usize>,
}

fn parse_seq2seq_config(path: &Path, is_marian: bool) -> ParsedSeq2SeqConfig {
    let default_cfg = if is_marian {
        ParsedSeq2SeqConfig {
            layers: 6,
            heads: 8,
            head_dim: 64,
            start_token_id: 0,
            eos_token_id: 0,
            bad_token_ids: Vec::new(),
        }
    } else {
        ParsedSeq2SeqConfig {
            layers: 12,
            heads: 16,
            head_dim: 64,
            start_token_id: 2,
            eos_token_id: 2,
            bad_token_ids: Vec::new(),
        }
    };

    let Ok(raw) = std::fs::read_to_string(path) else {
        return default_cfg;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return default_cfg;
    };

    let model_is_marian = is_marian
        || v.get("model_type")
            .and_then(|x| x.as_str())
            .is_some_and(|t| t.eq_ignore_ascii_case("marian"));

    let layers = v
        .get("decoder_layers")
        .or_else(|| v.get("decoder").and_then(|d| d.get("decoder_layers")))
        .and_then(|x| x.as_u64())
        .unwrap_or(if model_is_marian { 6 } else { 12 }) as usize;
    let heads = v
        .get("decoder_attention_heads")
        .or_else(|| {
            v.get("decoder")
                .and_then(|d| d.get("decoder_attention_heads"))
        })
        .and_then(|x| x.as_u64())
        .unwrap_or(if model_is_marian { 8 } else { 16 }) as usize;
    let d_model = v
        .get("d_model")
        .or_else(|| v.get("decoder").and_then(|d| d.get("d_model")))
        .and_then(|x| x.as_u64())
        .unwrap_or(if model_is_marian { 512 } else { 1024 }) as usize;
    let head_dim = (d_model / heads.max(1)).max(1);
    let start_token_id = v
        .get("decoder_start_token_id")
        .and_then(|x| x.as_i64())
        .unwrap_or(default_cfg.start_token_id);
    let eos_token_id = v
        .get("eos_token_id")
        .and_then(|x| x.as_i64())
        .unwrap_or(default_cfg.eos_token_id);

    let mut bad_token_ids = Vec::new();
    if model_is_marian {
        if let Some(pad) = v.get("pad_token_id").and_then(|x| x.as_u64()) {
            bad_token_ids.push(pad as usize);
        }
        if let Some(bad) = v.get("bad_words_ids").and_then(|x| x.as_array()) {
            for seq in bad {
                if let Some(first_id) = seq
                    .as_array()
                    .and_then(|a| if a.len() == 1 { a[0].as_u64() } else { None })
                {
                    let id = first_id as usize;
                    if !bad_token_ids.contains(&id) {
                        bad_token_ids.push(id);
                    }
                }
            }
        }
    }

    ParsedSeq2SeqConfig {
        layers,
        heads,
        head_dim,
        start_token_id,
        eos_token_id,
        bad_token_ids,
    }
}

fn has_alphabetic_chars(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic())
}

fn split_list_prefix(s: &str) -> (&str, &str) {
    let trimmed_start = s.trim_start();
    let leading_ws = s.len() - trimmed_start.len();
    for marker in ["- ", "* ", "• "] {
        if trimmed_start.starts_with(marker) {
            let cut = leading_ws + marker.len();
            return (&s[..cut], &s[cut..]);
        }
    }
    let bytes = trimmed_start.as_bytes();
    let mut digits = 0usize;
    while digits < bytes.len() && bytes[digits].is_ascii_digit() {
        digits += 1;
    }
    if digits > 0
        && digits + 1 < bytes.len()
        && matches!(bytes[digits], b'.' | b')')
        && bytes[digits + 1] == b' '
    {
        let cut = leading_ws + digits + 2;
        return (&s[..cut], &s[cut..]);
    }
    ("", s)
}

fn propagate_text_to_lines(translated_block: &str, lines: &mut [crate::types::TextLine]) {
    if lines.is_empty() {
        return;
    }
    if lines.len() == 1 {
        lines[0].text = translated_block.to_string();
        return;
    }

    let orig_lens: Vec<usize> = lines
        .iter()
        .map(|l| l.text.split_whitespace().count().max(1))
        .collect();
    let total_orig: usize = orig_lens.iter().sum::<usize>().max(1);
    let words: Vec<&str> = translated_block.split_whitespace().collect();
    if words.is_empty() {
        for l in lines {
            l.text.clear();
        }
        return;
    }

    let mut cursor = 0usize;
    let n = lines.len();
    for (idx, line) in lines.iter_mut().enumerate() {
        if idx == n - 1 {
            line.text = if cursor < words.len() {
                words[cursor..].join(" ")
            } else {
                String::new()
            };
        } else {
            let remaining_words = words.len().saturating_sub(cursor);
            let remaining_slots = n - idx;
            let share = ((orig_lens[idx] as f32 / total_orig as f32) * words.len() as f32)
                .round() as usize;
            let take = if remaining_words <= remaining_slots {
                remaining_words.min(1)
            } else {
                share.max(1).min(remaining_words - (remaining_slots - 1))
            };
            line.text = words[cursor..cursor + take].join(" ");
            cursor += take;
        }
    }
}

/// Split long text on paragraph/sentence boundaries (`<= max_chars` per chunk where possible),
/// keeping the delimiter separator to re-join faithfully.
fn chunk_sentences(text: &str, max_chars: usize) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut first_line = true;
    for raw_line in text.split('\n') {
        let line = raw_line.trim();
        let line_sep = if first_line { "" } else { "\n" };
        first_line = false;
        if line.is_empty() {
            continue;
        }
        if line.chars().count() <= max_chars {
            out.push((line_sep.to_string(), line.to_string()));
            continue;
        }

        let mut sentences: Vec<String> = Vec::new();
        let mut start = 0usize;
        let bytes = line.as_bytes();
        for (idx, ch) in line.char_indices() {
            let is_end = matches!(ch, '.' | '!' | '?' | '。' | '！' | '？');
            if is_end {
                let end = idx + ch.len_utf8();
                let next_ok = end == bytes.len()
                    || matches!(ch, '。' | '！' | '？')
                    || line[end..].starts_with(char::is_whitespace);
                if next_ok {
                    let s = line[start..end].trim();
                    if !s.is_empty() {
                        sentences.push(s.to_string());
                    }
                    start = end;
                }
            }
        }
        if start < line.len() {
            let tail = line[start..].trim();
            if !tail.is_empty() {
                sentences.push(tail.to_string());
            }
        }

        let mut buf = String::new();
        let mut used_line_sep = false;
        for sent in sentences {
            if !buf.is_empty() && buf.chars().count() + 1 + sent.chars().count() > max_chars {
                let sep = if !used_line_sep {
                    used_line_sep = true;
                    line_sep
                } else {
                    " "
                };
                out.push((sep.to_string(), std::mem::take(&mut buf)));
            }
            if !buf.is_empty() {
                buf.push(' ');
            }
            buf.push_str(&sent);
        }
        if !buf.is_empty() {
            let sep = if !used_line_sep { line_sep } else { " " };
            out.push((sep.to_string(), buf));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BBox, Quad, TextLine};

    #[test]
    fn resolves_flores_and_iso_codes() {
        assert_eq!(resolve_nllb_lang_code("en"), "eng_Latn");
        assert_eq!(resolve_nllb_lang_code("English"), "eng_Latn");
        assert_eq!(resolve_nllb_lang_code("DE"), "deu_Latn");
        assert_eq!(resolve_nllb_lang_code("ar"), "arb_Arab");
        assert_eq!(resolve_nllb_lang_code("zh-TW"), "zho_Hant");
        assert_eq!(resolve_nllb_lang_code("yUE_hAnt"), "yue_Hant");
        assert_eq!(resolve_nllb_lang_code("hin_Deva"), "hin_Deva");
    }

    #[test]
    fn detects_unicode_scripts_accurately() {
        assert_eq!(detect_source_lang("こんにちは世界", "english"), "jpn_Jpan");
        assert_eq!(detect_source_lang("안녕하세요", "english"), "kor_Hang");
        assert_eq!(detect_source_lang("你好世界", "english"), "zho_Hans");
        assert_eq!(detect_source_lang("Привет мир", "english"), "rus_Cyrl");
        assert_eq!(detect_source_lang("مرحبا بالعالم", "english"), "arb_Arab");
        assert_eq!(detect_source_lang("Hallo Welt", "german"), "deu_Latn");
    }

    #[test]
    fn bpe_tokenizer_handles_string_and_array_merges_and_roundtrips() {
        let json = r#"{
            "model": {
                "type": "BPE",
                "unk_id": 3,
                "vocab": {
                    "<s>": 0, "<pad>": 1, "</s>": 2, "<unk>": 3,
                    "▁": 4, "h": 5, "i": 6, "w": 7, "o": 8, "r": 9, "l": 10, "d": 11,
                    "▁h": 12, "▁hi": 13, "▁w": 14, "wo": 15, "▁wo": 16, "rl": 17, "rld": 18, "▁world": 19
                },
                "merges": [
                    "▁ h",
                    ["▁h", "i"],
                    ["w", "o"],
                    "▁ wo",
                    "r l",
                    ["rl", "d"],
                    ["▁wo", "rld"]
                ]
            },
            "added_tokens": [
                {"id": 256047, "content": "eng_Latn", "special": false},
                {"id": 256057, "content": "fra_Latn", "special": false}
            ]
        }"#;
        let tok = NllbTokenizer::from_json_str(json).unwrap();
        let ids = tok.encode("hi world", "en").unwrap();
        assert_eq!(ids, vec![256047, 13, 19, 2]);
        let decoded = tok.decode(&[2, 256057, 13, 19, 2]);
        assert_eq!(decoded, "hi world");
    }

    #[test]
    fn chunks_long_sentences_and_preserves_list_prefix_and_math() {
        let text = "First sentence is here. Second sentence follows quickly! Third paragraph?";
        let chunks = chunk_sentences(text, 35);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].1, "First sentence is here.");
        assert_eq!(chunks[1].1, "Second sentence follows quickly!");

        assert_eq!(split_list_prefix("- hello"), ("- ", "hello"));
        assert_eq!(split_list_prefix("12. itemized note"), ("12. ", "itemized note"));
        assert_eq!(split_list_prefix("Plain paragraph"), ("", "Plain paragraph"));

        let b = BBox::new(0.0, 0.0, 100.0, 20.0);
        let mut lines = vec![
            TextLine {
                text: "one two".into(),
                confidence: 0.99,
                bbox: b,
                quad: Quad::from_bbox(b),
                angle_deg: 0.0,
                escalated: false,
                is_formula_candidate: false,
            },
            TextLine {
                text: "three four".into(),
                confidence: 0.99,
                bbox: b,
                quad: Quad::from_bbox(b),
                angle_deg: 0.0,
                escalated: false,
                is_formula_candidate: false,
            },
        ];
        propagate_text_to_lines("eins zwei drei vier", &mut lines);
        assert_eq!(lines[0].text, "eins zwei");
        assert_eq!(lines[1].text, "drei vier");
    }

    #[test]
    fn unigram_tokenizer_deserializes_and_encodes() {
        let json = r#"{
            "model": {
                "unk_id": 3,
                "vocab": [
                    ["<s>", 0.0],
                    ["<pad>", 0.0],
                    ["</s>", 0.0],
                    ["<unk>", -100.0],
                    ["▁", -5.0],
                    ["▁hello", -1.2],
                    ["▁world", -1.4]
                ]
            },
            "added_tokens": [
                {"id": 7, "content": "eng_Latn", "special": false},
                {"id": 8, "content": "deu_Latn", "special": false}
            ]
        }"#;
        let tok = NllbTokenizer::from_json_str(json).unwrap();
        let ids = tok.encode("hello world", "en").unwrap();
        assert_eq!(ids, vec![7, 5, 6, 2]);
        assert_eq!(tok.decode(&[2, 8, 5, 6, 2]), "hello world");
    }

    #[test]
    fn marian_unigram_tokenizer_keeps_punctuation_ids_2_and_3() {
        let json = r#"{
            "model": {
                "unk_id": 2,
                "vocab": [
                    ["</s>", 0.0],
                    ["<unk>", 0.0],
                    [",", -2.5],
                    ["▁world", -1.4],
                    ["▁hello", -1.2]
                ]
            },
            "added_tokens": [
                {"id": 0, "content": "</s>", "special": true},
                {"id": 1, "content": "<unk>", "special": true},
                {"id": 58100, "content": "<pad>", "special": true}
            ]
        }"#;
        let tok = NllbTokenizer::from_json_str(json).unwrap();
        let ids = tok.encode_marian("hello, world");
        // No language prefix; contains `,` (id 2), `▁world` (id 3), and ends with `</s>` (id 0).
        assert_eq!(ids, vec![4, 2, 3, 0]);
        assert_eq!(tok.decode(&[58100, 4, 2, 3, 0]), "hello, world");
    }

    #[test]
    fn canonical_ocr_and_iso2_mappings() {
        use crate::models::{canonical_ocr_pack, translation_pair_hf_repos};
        assert_eq!(canonical_ocr_pack("english"), "english");
        assert_eq!(canonical_ocr_pack("French"), "latin");
        assert_eq!(canonical_ocr_pack("de"), "latin");
        assert_eq!(canonical_ocr_pack("Japanese"), "chinese");
        assert_eq!(canonical_iso2("fra_Latn"), "fr");
        assert_eq!(canonical_iso2("German"), "de");
        assert_eq!(canonical_iso2("jpn_Jpan"), "ja");
        assert_eq!(
            translation_pair_hf_repos("en", "ja")[0],
            "Kadonox/fugumt-en-ja-onnx"
        );
    }
}
