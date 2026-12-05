use crate::error::OcrError;
use crate::inference::get_ort_env;
use image::{Rgb, RgbImage, imageops::FilterType};
use ort::session::builder::GraphOptimizationLevel;
use ort::session::{OutputSelector, RunOptions, Session, SessionInputValue};
use ort::value::{DynValue, Tensor, TensorRef};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone)]
enum DecoderMode {
    ByteLevel,
    Metaspace { replacement: char },
    WordPiece { prefix: String },
    Generic,
}

/// Pure-Rust HuggingFace `tokenizer.json` output decoder (supports BPE ByteLevel, Unigram Metaspace, WordPiece).
#[derive(Debug, Clone)]
pub struct HfTokenizerDecoder {
    id_to_token: HashMap<u32, String>,
    special_ids: HashSet<u32>,
    mode: DecoderMode,
    byte_decoder: HashMap<char, u8>,
}

impl HfTokenizerDecoder {
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, OcrError> {
        let raw = std::fs::read_to_string(path.as_ref())?;
        Self::from_json_str(&raw)
    }

    pub fn from_json_str(raw: &str) -> Result<Self, OcrError> {
        let root: serde_json::Value = serde_json::from_str(raw)?;
        let mut id_to_token = HashMap::new();
        let mut special_ids = HashSet::new();

        if let Some(vocab) = root.get("model").and_then(|m| m.get("vocab")) {
            match vocab {
                serde_json::Value::Object(map) => {
                    for (tok, id_val) in map {
                        if let Some(id) = id_val.as_u64() {
                            id_to_token.insert(id as u32, tok.clone());
                        }
                    }
                }
                serde_json::Value::Array(arr) => {
                    for (idx, item) in arr.iter().enumerate() {
                        if let Some(pair) = item.as_array() {
                            if let Some(tok) = pair.first().and_then(|v| v.as_str()) {
                                id_to_token.insert(idx as u32, tok.to_string());
                            }
                        } else if let Some(tok) = item.get("content").and_then(|v| v.as_str()) {
                            id_to_token.insert(idx as u32, tok.to_string());
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some(added) = root.get("added_tokens").and_then(|v| v.as_array()) {
            for item in added {
                if let (Some(id), Some(content)) = (
                    item.get("id").and_then(|v| v.as_u64()),
                    item.get("content").and_then(|v| v.as_str()),
                ) {
                    let id32 = id as u32;
                    id_to_token.insert(id32, content.to_string());
                    if item
                        .get("special")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                    {
                        special_ids.insert(id32);
                    }
                }
            }
        }

        if id_to_token.is_empty() {
            return Err(OcrError::InvalidCharset(
                "tokenizer.json contains no vocabulary entries".to_string(),
            ));
        }

        let mode = detect_decoder_mode(root.get("decoder"));
        let byte_decoder = build_gpt2_byte_decoder();

        Ok(Self {
            id_to_token,
            special_ids,
            mode,
            byte_decoder,
        })
    }

    pub fn decode(&self, ids: &[u32], skip_special: bool) -> String {
        let mut pieces: Vec<&str> = Vec::with_capacity(ids.len());
        for &id in ids {
            if skip_special && self.special_ids.contains(&id) {
                continue;
            }
            if let Some(tok) = self.id_to_token.get(&id) {
                pieces.push(tok.as_str());
            }
        }

        match &self.mode {
            DecoderMode::ByteLevel => {
                let joined: String = pieces.concat();
                let mut bytes = Vec::with_capacity(joined.len());
                for ch in joined.chars() {
                    if let Some(&b) = self.byte_decoder.get(&ch) {
                        bytes.push(b);
                    } else {
                        let mut tmp = [0u8; 4];
                        bytes.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                    }
                }
                String::from_utf8_lossy(&bytes).trim().to_string()
            }
            DecoderMode::Metaspace { replacement } => {
                let joined: String = pieces.concat();
                joined.replace(*replacement, " ").trim().to_string()
            }
            DecoderMode::WordPiece { prefix } => {
                let mut out = String::new();
                for piece in pieces {
                    if let Some(rest) = piece.strip_prefix(prefix.as_str()) {
                        out.push_str(rest);
                    } else {
                        if !out.is_empty() {
                            out.push(' ');
                        }
                        out.push_str(piece);
                    }
                }
                out.trim().to_string()
            }
            DecoderMode::Generic => {
                let joined: String = pieces.concat();
                if joined.contains('Ġ') || joined.contains('Ċ') {
                    let mut bytes = Vec::with_capacity(joined.len());
                    for ch in joined.chars() {
                        if let Some(&b) = self.byte_decoder.get(&ch) {
                            bytes.push(b);
                        } else {
                            let mut tmp = [0u8; 4];
                            bytes.extend_from_slice(ch.encode_utf8(&mut tmp).as_bytes());
                        }
                    }
                    String::from_utf8_lossy(&bytes).trim().to_string()
                } else if joined.contains('▁') {
                    joined.replace('▁', " ").trim().to_string()
                } else {
                    pieces.join(" ").replace(" </w>", "").replace("</w>", "").trim().to_string()
                }
            }
        }
    }
}

fn detect_decoder_mode(dec: Option<&serde_json::Value>) -> DecoderMode {
    let Some(d) = dec else {
        return DecoderMode::Generic;
    };
    if let Some(ty) = d.get("type").and_then(|v| v.as_str()) {
        match ty {
            "ByteLevel" => return DecoderMode::ByteLevel,
            "Metaspace" => {
                let rep = d
                    .get("replacement")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.chars().next())
                    .unwrap_or('▁');
                return DecoderMode::Metaspace { replacement: rep };
            }
            "WordPiece" => {
                let prefix = d
                    .get("prefix")
                    .and_then(|v| v.as_str())
                    .unwrap_or("##")
                    .to_string();
                return DecoderMode::WordPiece { prefix };
            }
            "Sequence" => {
                if let Some(arr) = d.get("decoders").and_then(|v| v.as_array()) {
                    for sub in arr {
                        let m = detect_decoder_mode(Some(sub));
                        if !matches!(m, DecoderMode::Generic) {
                            return m;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    DecoderMode::Generic
}

/// Inverse of HuggingFace / OpenAI GPT-2 `bytes_to_unicode()`.
fn build_gpt2_byte_decoder() -> HashMap<char, u8> {
    let mut bs: Vec<u8> = Vec::with_capacity(256);
    for b in b'!'..=b'~' {
        bs.push(b);
    }
    for b in 0xA1u8..=0xACu8 {
        bs.push(b);
    }
    for b in 0xAEu8..=0xFFu8 {
        bs.push(b);
    }
    let mut cs: Vec<u32> = bs.iter().map(|&b| b as u32).collect();
    let mut n = 0u32;
    for b in 0u16..=255 {
        let bu = b as u8;
        if !bs.contains(&bu) {
            bs.push(bu);
            cs.push(256 + n);
            n += 1;
        }
    }
    let mut map = HashMap::with_capacity(256);
    for (b, c) in bs.into_iter().zip(cs) {
        if let Some(ch) = char::from_u32(c) {
            map.insert(ch, b);
        }
    }
    map
}

/// Generation hyperparameters parsed from `config.json`.
#[derive(Debug, Clone, Copy)]
pub struct VisionSeq2SeqConfig {
    pub decoder_start_token_id: i64,
    pub eos_token_id: i64,
    pub pad_token_id: i64,
    pub image_size: u32,
    pub num_layers: usize,
    pub num_heads: usize,
    pub head_dim: usize,
}

impl VisionSeq2SeqConfig {
    pub fn from_file_or_default(
        path: &Path,
        default_start: i64,
        default_eos: i64,
        default_pad: i64,
    ) -> Self {
        let fallback = Self {
            decoder_start_token_id: default_start,
            eos_token_id: default_eos,
            pad_token_id: default_pad,
            image_size: 384,
            num_layers: 6,
            num_heads: 8,
            head_dim: 64,
        };
        let Ok(raw) = std::fs::read_to_string(path) else {
            return fallback;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return fallback;
        };
        let dec = v.get("decoder");

        let start = v
            .get("decoder_start_token_id")
            .and_then(|x| x.as_i64())
            .or_else(|| dec.and_then(|d| d.get("decoder_start_token_id")).and_then(|x| x.as_i64()))
            .unwrap_or(default_start);

        let eos = extract_token_id(v.get("eos_token_id"))
            .or_else(|| extract_token_id(dec.and_then(|d| d.get("eos_token_id"))))
            .unwrap_or(default_eos);

        let pad = extract_token_id(v.get("pad_token_id"))
            .or_else(|| extract_token_id(dec.and_then(|d| d.get("pad_token_id"))))
            .unwrap_or(default_pad);

        let img_size = v
            .get("encoder")
            .and_then(|e| e.get("image_size"))
            .and_then(|s| s.as_u64().or_else(|| s.get("height").and_then(|h| h.as_u64())))
            .unwrap_or(384) as u32;

        let num_layers = dec
            .and_then(|d| d.get("decoder_layers").or_else(|| d.get("num_hidden_layers")))
            .or_else(|| v.get("decoder_layers"))
            .and_then(|x| x.as_u64())
            .unwrap_or(6) as usize;
        let num_heads = dec
            .and_then(|d| d.get("decoder_attention_heads").or_else(|| d.get("num_attention_heads")))
            .or_else(|| v.get("decoder_attention_heads"))
            .and_then(|x| x.as_u64())
            .unwrap_or(8) as usize;
        let d_model = dec
            .and_then(|d| d.get("d_model").or_else(|| d.get("hidden_size")))
            .or_else(|| v.get("d_model"))
            .and_then(|x| x.as_u64())
            .unwrap_or((num_heads * 64) as u64) as usize;
        let head_dim = (d_model / num_heads.max(1)).max(1);

        Self {
            decoder_start_token_id: start,
            eos_token_id: eos,
            pad_token_id: pad,
            image_size: img_size.max(64),
            num_layers: num_layers.max(1),
            num_heads: num_heads.max(1),
            head_dim,
        }
    }
}

fn extract_token_id(v: Option<&serde_json::Value>) -> Option<i64> {
    let val = v?;
    if let Some(i) = val.as_i64() {
        Some(i)
    } else if let Some(arr) = val.as_array() {
        arr.first().and_then(|x| x.as_i64())
    } else {
        None
    }
}

/// Local offline VisionEncoderDecoder ONNX session (powers both Pix2Text MFR LaTeX and TrOCR Handwriting).
pub struct VisionSeq2SeqSession {
    encoder: Session,
    decoder: Session,
    tokenizer: HfTokenizerDecoder,
    pub cfg: VisionSeq2SeqConfig,
}

impl VisionSeq2SeqSession {
    pub fn load(
        encoder_onnx: &Path,
        decoder_onnx: &Path,
        tokenizer_json: &Path,
        config_json: &Path,
        intra_threads: usize,
        default_tokens: (i64, i64, i64),
    ) -> Result<Self, OcrError> {
        let (default_start, default_eos, default_pad) = default_tokens;
        for p in [encoder_onnx, decoder_onnx, tokenizer_json] {
            if !p.exists() {
                return Err(OcrError::MissingModel {
                    path: p.display().to_string(),
                });
            }
        }
        let log_enabled = std::env::var_os("APEX_OCR_LOG").is_some();
        let t_load = std::time::Instant::now();
        let env = get_ort_env(intra_threads)?;
        let build = |p: &Path, threads: usize| -> Result<Session, OcrError> {
            let mut b = Session::builder(&env)?
                .with_optimization_level(GraphOptimizationLevel::Level1)
                .unwrap_or_else(|e| e.recover())
                .with_intra_threads(threads.max(1))
                .unwrap_or_else(|e| e.recover())
                .with_inter_threads(1)
                .unwrap_or_else(|e| e.recover())
                .with_parallel_execution(false)
                .unwrap_or_else(|e| e.recover())
                .with_flush_to_zero()
                .unwrap_or_else(|e| e.recover());
            Ok(b.commit_from_file(p)?)
        };

        let encoder = build(encoder_onnx, intra_threads)?;
        let decoder = build(decoder_onnx, intra_threads)?;
        if log_enabled {
            let enc_in: Vec<_> = encoder.inputs().iter().map(|i| i.name()).collect();
            let dec_in: Vec<_> = decoder.inputs().iter().map(|i| i.name()).collect();
            eprintln!(
                "[apex-ocr] seq2seq loaded {} ({:.1}ms) enc_in={enc_in:?} dec_in={dec_in:?}",
                encoder_onnx.display(),
                t_load.elapsed().as_secs_f64() * 1000.0
            );
        }
        let tokenizer = HfTokenizerDecoder::from_file(tokenizer_json)?;
        let cfg = VisionSeq2SeqConfig::from_file_or_default(
            config_json,
            default_start,
            default_eos,
            default_pad,
        );

        Ok(Self {
            encoder,
            decoder,
            tokenizer,
            cfg,
        })
    }

    pub fn generate(
        &mut self,
        crop: &RgbImage,
        max_new_tokens: usize,
        preserve_aspect_with_white_pad: bool,
    ) -> Result<String, OcrError> {
        let log_enabled = std::env::var_os("APEX_OCR_LOG").is_some();
        let t_gen = std::time::Instant::now();
        let size = self.cfg.image_size;
        let pixel_values = prepare_deit_input(crop, size, preserve_aspect_with_white_pad);
        let sz = size as usize;

        // 1. Encode image pixels -> encoder_hidden_states [1, seq, dim].
        let enc_input_name = self
            .encoder
            .inputs()
            .first()
            .map(|o| o.name().to_string())
            .unwrap_or_else(|| "pixel_values".to_string());

        let t_enc = std::time::Instant::now();
        let (enc_shape, enc_hidden) = {
            let view = TensorRef::from_array_view(([1usize, 3, sz, sz], pixel_values.as_slice()))?;
            let out = self
                .encoder
                .run(ort::inputs![enc_input_name.as_str() => view])?;
            let (sh, slice) = out[0].try_extract_tensor::<f32>()?;
            let dims: Vec<usize> = sh.iter().map(|&d| d as usize).collect();
            (dims, slice.to_vec())
        };
        let enc_ms = t_enc.elapsed().as_secs_f64() * 1000.0;

        let enc_seq_len = if enc_shape.len() >= 2 { enc_shape[1] } else { 1 };
        let enc_mask_tensor =
            Tensor::from_array(([1usize, enc_seq_len], vec![1i64; enc_seq_len]))?;
        let use_cache_false = Tensor::from_array(([1usize], vec![false]))?;
        let use_cache_true = Tensor::from_array(([1usize], vec![true]))?;

        // Inspect decoder inputs/outputs once: auto-enable O(N) KV-cache when decoder exposes `past_key_values.*`.
        let dec_input_names: Vec<String> = self
            .decoder
            .inputs()
            .iter()
            .map(|o| o.name().to_string())
            .collect();
        let logits_out_name = self
            .decoder
            .outputs()
            .first()
            .map(|o| o.name().to_string())
            .unwrap_or_else(|| "logits".to_string());
        let has_use_cache = dec_input_names.iter().any(|n| n.contains("use_cache"));
        let detected_layers = dec_input_names
            .iter()
            .filter_map(|n| parse_seq2seq_kv_name(n).map(|(i, _)| i + 1))
            .max()
            .unwrap_or(0);
        let has_kv_inputs = detected_layers > 0
            && self
                .decoder
                .outputs()
                .iter()
                .any(|o| o.name() == "present.0.decoder.key");
        let num_layers = if detected_layers > 0 {
            detected_layers
        } else {
            self.cfg.num_layers
        };

        let empty_kv = Tensor::<f32>::from_array((
            [1usize, self.cfg.num_heads, 0, self.cfg.head_dim],
            Vec::new(),
        ))?;
        let mut past_dec_k: Vec<Option<DynValue>> = (0..num_layers).map(|_| None).collect();
        let mut past_dec_v: Vec<Option<DynValue>> = (0..num_layers).map(|_| None).collect();
        let mut past_enc_k: Vec<Option<DynValue>> = (0..num_layers).map(|_| None).collect();
        let mut past_enc_v: Vec<Option<DynValue>> = (0..num_layers).map(|_| None).collect();

        // On step >= 1 with merged Optimum KV-cache, only request logits + decoder present K/V.
        let step_gt0_opts = if has_kv_inputs && has_use_cache {
            let mut sel = OutputSelector::no_default().with(logits_out_name.clone());
            for i in 0..num_layers {
                sel = sel
                    .with(format!("present.{i}.decoder.key"))
                    .with(format!("present.{i}.decoder.value"));
            }
            RunOptions::new().ok().map(|r| r.with_outputs(sel))
        } else if !has_kv_inputs {
            RunOptions::new()
                .ok()
                .map(|r| r.with_outputs(OutputSelector::no_default().with(logits_out_name.clone())))
        } else {
            None
        };

        let mut tokens: Vec<i64> = vec![self.cfg.decoder_start_token_id];
        let mut generated_ids: Vec<u32> = Vec::with_capacity(max_new_tokens);
        let mut attn_ones: Vec<i64> = vec![1i64];

        for step in 0..max_new_tokens {
            let step_tokens: &[i64] = if step == 0 || !has_kv_inputs {
                tokens.as_slice()
            } else {
                &tokens[tokens.len() - 1..]
            };
            let cur_len = tokens.len();

            // IMPORTANT: Never call `.clone()` on a `TensorRef` (`ValueRef` derefs to `Value::clone()`,
            // which invokes `ort`'s internal 1-node `Identity` device-copy session). Construct fresh views directly.
            let mut feed: Vec<(Cow<'_, str>, SessionInputValue<'_>)> =
                Vec::with_capacity(dec_input_names.len());
            for name in &dec_input_names {
                let val: SessionInputValue<'_> = if name.contains("input_ids") {
                    TensorRef::from_array_view(([1usize, step_tokens.len()], step_tokens))?.into()
                } else if name.contains("encoder_hidden_states") || name.contains("encoder_outputs")
                {
                    TensorRef::from_array_view((enc_shape.as_slice(), enc_hidden.as_slice()))?.into()
                } else if name.contains("encoder_attention_mask") {
                    (&enc_mask_tensor).into()
                } else if name.contains("attention_mask") {
                    TensorRef::from_array_view(([1usize, cur_len], attn_ones.as_slice()))?.into()
                } else if name.contains("use_cache") {
                    if step == 0 || !has_kv_inputs {
                        (&use_cache_false).into()
                    } else {
                        (&use_cache_true).into()
                    }
                } else if has_kv_inputs
                    && let Some((idx, kind)) = parse_seq2seq_kv_name(name)
                {
                    if step == 0 {
                        (&empty_kv).into()
                    } else {
                        let cached = match kind {
                            SeqKvKind::DecoderKey => past_dec_k.get(idx).and_then(|o| o.as_ref()),
                            SeqKvKind::DecoderValue => past_dec_v.get(idx).and_then(|o| o.as_ref()),
                            SeqKvKind::EncoderKey => past_enc_k.get(idx).and_then(|o| o.as_ref()),
                            SeqKvKind::EncoderValue => past_enc_v.get(idx).and_then(|o| o.as_ref()),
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

            let (next_id, next_dec_k, next_dec_v, next_enc_k, next_enc_v) = {
                let mut out = if step > 0 || !has_kv_inputs {
                    match step_gt0_opts.as_ref() {
                        Some(opts) => self.decoder.run_with_options(feed, opts)?,
                        None => self.decoder.run(feed)?,
                    }
                } else {
                    self.decoder.run(feed)?
                };
                let next_id = {
                    let logits_val = out.get(logits_out_name.as_str()).unwrap_or(&out[0]);
                    let (sh, logits) = logits_val.try_extract_tensor::<f32>()?;
                    let (seq_out, vocab) = if sh.len() == 3 {
                        (sh[1] as usize, sh[2] as usize)
                    } else if sh.len() == 2 {
                        (1usize, sh[1] as usize)
                    } else {
                        return Err(OcrError::InvalidImage(format!(
                            "unexpected seq2seq decoder logits shape: {:?}",
                            sh
                        )));
                    };
                    let last_row = &logits[(seq_out - 1) * vocab..seq_out * vocab];
                    let mut best_i = 0usize;
                    let mut best_v = f32::NEG_INFINITY;
                    for (i, &v) in last_row.iter().enumerate() {
                        if v > best_v {
                            best_v = v;
                            best_i = i;
                        }
                    }
                    best_i as i64
                };

                let mut ndk = Vec::new();
                let mut ndv = Vec::new();
                let mut nek = Vec::new();
                let mut nev = Vec::new();
                if has_kv_inputs {
                    ndk.reserve(num_layers);
                    ndv.reserve(num_layers);
                    for i in 0..num_layers {
                        ndk.push(out.remove(format!("present.{i}.decoder.key")));
                        ndv.push(out.remove(format!("present.{i}.decoder.value")));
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

            if next_id == self.cfg.eos_token_id {
                break;
            }
            tokens.push(next_id);
            attn_ones.push(1i64);
            generated_ids.push(next_id as u32);

            // Guard against degenerate token repetition loops without cutting off valid LaTeX `}}}`.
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

        let decoded = self.tokenizer.decode(&generated_ids, true);
        if log_enabled {
            eprintln!(
                "[apex-ocr] seq2seq gen: enc={enc_ms:.1}ms total={:.1}ms steps={} out={decoded:?}",
                t_gen.elapsed().as_secs_f64() * 1000.0,
                generated_ids.len()
            );
        }
        Ok(decoded)
    }
}

/// Resize to `size x size` RGB normalized `(px / 255.0 - 0.5) / 0.5` (`DeiTImageProcessor`).
fn prepare_deit_input(img: &RgbImage, size: u32, pad_extreme_aspect: bool) -> Vec<f32> {
    let (w, h) = img.dimensions();
    let working = if pad_extreme_aspect && w > 0 && h > 0 {
        // Keep aspect ratio within at most 2.5:1 via white padding so tall fractions/wide equations stay legible.
        let max_ratio = 2.5f32;
        if (w as f32) > (h as f32) * max_ratio {
            let target_h = ((w as f32) / max_ratio).ceil() as u32;
            let mut canvas = RgbImage::from_pixel(w, target_h, Rgb([255, 255, 255]));
            let y_off = (target_h.saturating_sub(h)) / 2;
            image::imageops::overlay(&mut canvas, img, 0, y_off as i64);
            std::borrow::Cow::Owned(canvas)
        } else if (h as f32) > (w as f32) * max_ratio {
            let target_w = ((h as f32) / max_ratio).ceil() as u32;
            let mut canvas = RgbImage::from_pixel(target_w, h, Rgb([255, 255, 255]));
            let x_off = (target_w.saturating_sub(w)) / 2;
            image::imageops::overlay(&mut canvas, img, x_off as i64, 0);
            std::borrow::Cow::Owned(canvas)
        } else {
            std::borrow::Cow::Borrowed(img)
        }
    } else {
        std::borrow::Cow::Borrowed(img)
    };

    let resized = if working.width() == size && working.height() == size {
        working
    } else {
        std::borrow::Cow::Owned(image::imageops::resize(
            &*working,
            size,
            size,
            FilterType::CatmullRom,
        ))
    };

    let plane = (size * size) as usize;
    let mut tensor = vec![0.0f32; 3 * plane];
    let (ch_r, rest) = tensor.split_at_mut(plane);
    let (ch_g, ch_b) = rest.split_at_mut(plane);

    for (i, px) in resized.as_raw().as_chunks::<3>().0.iter().enumerate() {
        ch_r[i] = px[0] as f32 / 127.5 - 1.0;
        ch_g[i] = px[1] as f32 / 127.5 - 1.0;
        ch_b[i] = px[2] as f32 / 127.5 - 1.0;
    }
    tensor
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SeqKvKind {
    DecoderKey,
    DecoderValue,
    EncoderKey,
    EncoderValue,
}

fn parse_seq2seq_kv_name(name: &str) -> Option<(usize, SeqKvKind)> {
    let rest = name.strip_prefix("past_key_values.")?;
    let mut parts = rest.split('.');
    let idx = parts.next()?.parse::<usize>().ok()?;
    let scope = parts.next()?;
    let kv = parts.next()?;
    match (scope, kv) {
        ("decoder", "key") => Some((idx, SeqKvKind::DecoderKey)),
        ("decoder", "value") => Some((idx, SeqKvKind::DecoderValue)),
        ("encoder", "key") => Some((idx, SeqKvKind::EncoderKey)),
        ("encoder", "value") => Some((idx, SeqKvKind::EncoderValue)),
        _ => None,
    }
}

/// Normalize & repair common math-OCR LaTeX artifacts (operator macros, spacing, balanced braces
/// and `\left`/`\right` delimiters) so equations render cleanly in NoteSys and Markdown.
pub fn normalize_math_latex(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    // Strip redundant outer math delimiters emitted by some VLM/seq2seq models.
    for (open, close) in [("$$", "$$"), ("\\[", "\\]"), ("\\(", "\\)"), ("$", "$")] {
        if s.len() > open.len() + close.len() && s.starts_with(open) && s.ends_with(close) {
            s = s[open.len()..s.len() - close.len()].trim().to_string();
        }
    }
    // Canonicalize `\mathrm{sin}` / `\text{log}` -> `\sin`, `\log`, etc.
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
    }
    // Normalize common ASCII fallback operators inside math mode.
    for (bad, good) in [
        ("<=>", "\\Leftrightarrow "),
        ("=>", "\\Rightarrow "),
        ("->", "\\to "),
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
    // Collapse repeated spaces.
    let mut cleaned = String::with_capacity(s.len());
    let mut prev_sp = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_sp {
                cleaned.push(' ');
                prev_sp = true;
            }
        } else {
            cleaned.push(ch);
            prev_sp = false;
        }
    }
    let mut out = cleaned.trim().to_string();
    // Balance unescaped `{` and `}` so truncated outputs never break LaTeX renderers.
    let mut depth = 0isize;
    let mut prev_bs = false;
    for ch in out.chars() {
        if !prev_bs {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
            }
        }
        prev_bs = ch == '\\' && !prev_bs;
    }
    while depth > 0 {
        out.push('}');
        depth -= 1;
    }
    // Balance unmatched `\left` without `\right`.
    let left_cnt = out.matches("\\left").count();
    let right_cnt = out.matches("\\right").count();
    for _ in right_cnt..left_cnt {
        out.push_str(" \\right.");
    }
    out
}


/// Single-graph ONNX math formula recognizer (`PP-FormulaNet_plus-M` / `PP-FormulaNet-L`).
pub struct FormulaNetSession {
    session: Session,
    tokenizer: HfTokenizerDecoder,
    input_name: String,
    channels: usize,
    image_size: u32,
}

impl FormulaNetSession {
    pub fn load(
        model_onnx: &Path,
        tokenizer_json: &Path,
        intra_threads: usize,
    ) -> Result<Self, OcrError> {
        for p in [model_onnx, tokenizer_json] {
            if !p.exists() {
                return Err(OcrError::MissingModel {
                    path: p.display().to_string(),
                });
            }
        }
        let env = get_ort_env(intra_threads)?;
        let session = Session::builder(&env)?
            .with_optimization_level(GraphOptimizationLevel::Level1)
            .unwrap_or_else(|e| e.recover())
            .with_intra_threads(intra_threads.max(1))
            .unwrap_or_else(|e| e.recover())
            .with_inter_threads(1)
            .unwrap_or_else(|e| e.recover())
            .with_parallel_execution(false)
            .unwrap_or_else(|e| e.recover())
            .with_flush_to_zero()
            .unwrap_or_else(|e| e.recover())
            .commit_from_file(model_onnx)?;

        let input_name = session
            .inputs()
            .first()
            .map(|o| o.name().to_string())
            .unwrap_or_else(|| "x".to_string());
        let channels = session
            .inputs()
            .first()
            .and_then(|i| i.dtype().tensor_shape())
            .and_then(|sh| sh.get(1).copied())
            .filter(|&c| c == 1 || c == 3)
            .unwrap_or(1) as usize;
        let image_size = session
            .inputs()
            .first()
            .and_then(|i| i.dtype().tensor_shape())
            .and_then(|sh| sh.get(2).copied())
            .filter(|&s| (128..=1024).contains(&s))
            .unwrap_or(384) as u32;

        let tokenizer = HfTokenizerDecoder::from_file(tokenizer_json)?;
        Ok(Self {
            session,
            tokenizer,
            input_name,
            channels,
            image_size,
        })
    }

    pub fn generate_batch(&mut self, crops: &[&RgbImage]) -> Result<Vec<String>, OcrError> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }
        let b = crops.len();
        let sz = self.image_size as usize;
        let plane = self.channels * sz * sz;
        let mut buf = Vec::with_capacity(b * plane);
        for crop in crops {
            if self.channels == 1 {
                buf.extend_from_slice(&prepare_gray_formula_input(crop, self.image_size));
            } else {
                buf.extend_from_slice(&prepare_deit_input(crop, self.image_size, true));
            }
        }
        let view = TensorRef::from_array_view(([b, self.channels, sz, sz], buf.as_slice()))?;
        let out = self
            .session
            .run(ort::inputs![self.input_name.as_str() => view])?;
        let (sh, ids_i64) = out[0].try_extract_tensor::<i64>()?;
        let seq_len = if sh.len() >= 2 { sh[1] as usize } else { ids_i64.len() / b.max(1) };

        let mut results = Vec::with_capacity(b);
        for row_idx in 0..b {
            let start = row_idx * seq_len;
            let end = (start + seq_len).min(ids_i64.len());
            let mut ids = Vec::with_capacity(end.saturating_sub(start));
            for &id in &ids_i64[start..end] {
                if id <= 2 {
                    if !ids.is_empty() && id == 2 {
                        break;
                    }
                    continue;
                }
                ids.push(id as u32);
            }
            let decoded = self.tokenizer.decode(&ids, true);
            results.push(normalize_math_latex(&decoded));
        }
        Ok(results)
    }

    pub fn generate(&mut self, crop: &RgbImage) -> Result<String, OcrError> {
        Ok(self.generate_batch(&[crop])?.into_iter().next().unwrap_or_default())
    }
}

fn prepare_gray_formula_input(img: &RgbImage, size: u32) -> Vec<f32> {
    let (w, h) = img.dimensions();
    let max_dim = w.max(h).max(1);
    let scale = size as f32 / max_dim as f32;
    let rw = ((w as f32 * scale).round() as u32).clamp(1, size);
    let rh = ((h as f32 * scale).round() as u32).clamp(1, size);
    let resized = image::imageops::resize(img, rw, rh, FilterType::CatmullRom);
    let ox = (size - rw) / 2;
    let oy = (size - rh) / 2;

    let sz = size as usize;
    let mut out = vec![1.0f32; sz * sz];
    for y in 0..rh {
        for x in 0..rw {
            let p = resized.get_pixel(x, y).0;
            let luma = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.0;
            out[(oy + y) as usize * sz + (ox + x) as usize] = (luma - 0.5) / 0.5;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_unigram_metaspace_and_skips_special() {
        let json = r#"{
            "model": {
                "type": "Unigram",
                "vocab": [["<s>", 0.0], ["<pad>", 0.0], ["</s>", 0.0], ["▁Hello", -1.0], ["▁world", -1.2], ["!", -2.0]]
            },
            "added_tokens": [
                {"id": 0, "content": "<s>", "special": true},
                {"id": 1, "content": "<pad>", "special": true},
                {"id": 2, "content": "</s>", "special": true}
            ],
            "decoder": {"type": "Metaspace", "replacement": "▁"}
        }"#;
        let dec = HfTokenizerDecoder::from_json_str(json).unwrap();
        assert_eq!(dec.decode(&[0, 3, 4, 5, 2], true), "Hello world!");
    }

    #[test]
    fn decodes_bpe_bytelevel_latex_tokens() {
        let json = r#"{
            "model": {
                "type": "BPE",
                "vocab": {"<s>": 0, "</s>": 2, "\\frac": 10, "{a}": 11, "Ġ+Ġ": 12, "b": 13}
            },
            "added_tokens": [
                {"id": 0, "content": "<s>", "special": true},
                {"id": 2, "content": "</s>", "special": true}
            ],
            "decoder": {"type": "ByteLevel"}
        }"#;
        let dec = HfTokenizerDecoder::from_json_str(json).unwrap();
        assert_eq!(dec.decode(&[0, 10, 11, 12, 13, 2], true), "\\frac{a} + b");
    }

    #[test]
    fn normalizes_math_latex_operators_braces_and_kv_names() {
        assert_eq!(
            normalize_math_latex(r"$$ \mathrm{sin}(x) + \frac{a}{b <= c $$"),
            r"\sin(x) + \frac{a}{b \le c}"
        );
        assert_eq!(
            normalize_math_latex(r"\left( x^2 + 1"),
            r"\left( x^2 + 1 \right."
        );
        assert_eq!(
            parse_seq2seq_kv_name("past_key_values.3.decoder.key"),
            Some((3, SeqKvKind::DecoderKey))
        );
        assert_eq!(
            parse_seq2seq_kv_name("past_key_values.0.encoder.value"),
            Some((0, SeqKvKind::EncoderValue))
        );
    }
}
