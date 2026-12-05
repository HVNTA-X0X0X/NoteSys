use crate::error::OcrError;
use crate::models::{resolve_formulanet_model_paths, resolve_handwriting_model_paths, resolve_math_model_paths};
use crate::seq2seq::{FormulaNetSession, VisionSeq2SeqSession};
use crate::types::EscalationReason;
use std::path::PathBuf;
use std::sync::Mutex;

/// Pluggable Tier-2 escalation backend (offline local ONNX math/handwriting or remote OpenAI VLM).
pub trait Tier2Escalator: Send + Sync {
    fn name(&self) -> &str;
    fn escalate_region(
        &self,
        crop_png: &[u8],
        reason: EscalationReason,
        hint_text: &str,
    ) -> Result<String, OcrError>;
    fn unload(&self) {}
}

/// Default offline no-op escalator: keeps Tier-1 text and preserves escalation candidate metadata.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopEscalator;

impl Tier2Escalator for NoopEscalator {
    fn name(&self) -> &str {
        "noop"
    }

    fn escalate_region(
        &self,
        _crop_png: &[u8],
        _reason: EscalationReason,
        hint_text: &str,
    ) -> Result<String, OcrError> {
        Ok(hint_text.to_string())
    }
}

/// 100% offline local ONNX escalator powered by:
/// - `breezedeus/pix2text-mfr-1.5` for complex LaTeX mathematical formulas (`MathFormula`).
/// - `Xenova/trocr-base-handwritten` (INT8 quantized) for cursive/messy handwriting (`HandwritingOrNoise`, `LowConfidence`).
///
/// Sessions are lazily loaded only when needed and released on `unload()`.
pub struct LocalOfflineEscalator {
    model_dir: PathBuf,
    intra_threads: usize,
    enable_math: bool,
    enable_handwriting: bool,
    formulanet_session: Mutex<Option<FormulaNetSession>>,
    math_session: Mutex<Option<VisionSeq2SeqSession>>,
    hw_session: Mutex<Option<VisionSeq2SeqSession>>,
}

impl LocalOfflineEscalator {
    pub fn new(
        model_dir: PathBuf,
        intra_threads: usize,
        enable_math: bool,
        enable_handwriting: bool,
    ) -> Self {
        Self {
            model_dir,
            intra_threads: intra_threads.max(1),
            enable_math,
            enable_handwriting,
            formulanet_session: Mutex::new(None),
            math_session: Mutex::new(None),
            hw_session: Mutex::new(None),
        }
    }

    pub fn has_formulanet_models(&self) -> bool {
        self.enable_math && resolve_formulanet_model_paths(&self.model_dir).is_present()
    }

    pub fn has_math_models(&self) -> bool {
        self.enable_math
            && (resolve_formulanet_model_paths(&self.model_dir).is_present()
                || resolve_math_model_paths(&self.model_dir).is_present())
    }

    pub fn has_handwriting_models(&self) -> bool {
        self.enable_handwriting && resolve_handwriting_model_paths(&self.model_dir).is_present()
    }
}

impl Tier2Escalator for LocalOfflineEscalator {
    fn name(&self) -> &str {
        "local-offline"
    }

    fn escalate_region(
        &self,
        crop_png: &[u8],
        reason: EscalationReason,
        hint_text: &str,
    ) -> Result<String, OcrError> {
        match reason {
            EscalationReason::MathFormula => {
                if self.has_formulanet_models() {
                    let rgb = image::load_from_memory(crop_png)?.to_rgb8();
                    let mut guard = self
                        .formulanet_session
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if guard.is_none() {
                        let paths = resolve_formulanet_model_paths(&self.model_dir);
                        *guard = Some(FormulaNetSession::load(
                            &paths.model_onnx,
                            &paths.tokenizer_json,
                            self.intra_threads,
                        )?);
                    }
                    if let Some(sess) = guard.as_mut() {
                        let latex = sess.generate(&rgb)?;
                        if !latex.trim().is_empty() {
                            return Ok(latex);
                        }
                    }
                }
                if self.enable_math && resolve_math_model_paths(&self.model_dir).is_present() {
                    let rgb = image::load_from_memory(crop_png)?.to_rgb8();
                    let mut guard = self
                        .math_session
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if guard.is_none() {
                        let paths = resolve_math_model_paths(&self.model_dir);
                        *guard = Some(VisionSeq2SeqSession::load(
                            &paths.encoder_onnx,
                            &paths.decoder_onnx,
                            &paths.tokenizer_json,
                            &paths.config_json,
                            self.intra_threads,
                            (1, 2, 0),
                        )?);
                    }
                    if let Some(sess) = guard.as_mut() {
                        let raw_latex = sess.generate(&rgb, 192, true)?;
                        let latex = crate::seq2seq::normalize_math_latex(&raw_latex);
                        if !latex.trim().is_empty() {
                            return Ok(latex);
                        }
                    }
                }
                let canonical = crate::math::text_to_canonical_latex(hint_text);
                Ok(if canonical.trim().is_empty() {
                    hint_text.to_string()
                } else {
                    canonical
                })
            }
            EscalationReason::HandwritingOrNoise | EscalationReason::LowConfidence => {
                if !self.has_handwriting_models() {
                    return Ok(hint_text.to_string());
                }
                let rgb = image::load_from_memory(crop_png)?.to_rgb8();
                let mut guard = self
                    .hw_session
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if guard.is_none() {
                    let paths = resolve_handwriting_model_paths(&self.model_dir);
                    *guard = Some(VisionSeq2SeqSession::load(
                        &paths.encoder_onnx,
                        &paths.decoder_onnx,
                        &paths.tokenizer_json,
                        &paths.config_json,
                        self.intra_threads,
                        (2, 2, 1),
                    )?);
                }
                let Some(sess) = guard.as_mut() else {
                    return Ok(hint_text.to_string());
                };
                let text = sess.generate(&rgb, 96, false)?;
                let cleaned = text.trim().trim_end_matches(" ,").trim().to_string();
                if cleaned.is_empty() {
                    Ok(hint_text.to_string())
                } else {
                    Ok(cleaned)
                }
            }
            EscalationReason::ComplexTable => Ok(hint_text.to_string()),
        }
    }

    fn unload(&self) {
        if let Ok(mut g) = self.formulanet_session.lock() {
            *g = None;
        }
        if let Ok(mut g) = self.math_session.lock() {
            *g = None;
        }
        if let Ok(mut g) = self.hw_session.lock() {
            *g = None;
        }
    }
}

/// OpenAI-compatible multimodal `/v1/chat/completions` escalator (compatible with Unlimited-OCR
/// served via vLLM/SGLang, Ollama, or LM Studio).
#[cfg(feature = "http")]
pub struct OpenAiVlmEscalator {
    endpoint_url: String,
    model: String,
    api_key: Option<String>,
    agent: ureq::Agent,
}

#[cfg(feature = "http")]
impl OpenAiVlmEscalator {
    pub fn new(
        base_url: impl Into<String>,
        model: impl Into<String>,
        api_key: Option<String>,
    ) -> Self {
        let base = base_url.into().trim_end_matches('/').to_string();
        let endpoint_url = if base.ends_with("/chat/completions") {
            base
        } else if base.ends_with("/v1") {
            format!("{base}/chat/completions")
        } else {
            format!("{base}/v1/chat/completions")
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(60)))
            .build()
            .into();
        Self {
            endpoint_url,
            model: model.into(),
            api_key,
            agent,
        }
    }
}

#[cfg(feature = "http")]
impl Tier2Escalator for OpenAiVlmEscalator {
    fn name(&self) -> &str {
        "openai-vlm"
    }

    fn escalate_region(
        &self,
        crop_png: &[u8],
        reason: EscalationReason,
        hint_text: &str,
    ) -> Result<String, OcrError> {
        let b64 = encode_base64(crop_png);
        let data_uri = format!("data:image/png;base64,{b64}");

        let prompt = match reason {
            EscalationReason::MathFormula => format!(
                "Transcribe ONLY the mathematical expression or equation in this image as clean LaTeX (wrap display math in $$...$$). No commentary. Draft OCR hint: `{hint_text}`"
            ),
            EscalationReason::ComplexTable => format!(
                "Transcribe ONLY this table as clean GitHub-Flavored Markdown table syntax. No commentary. Draft OCR hint: `{hint_text}`"
            ),
            EscalationReason::HandwritingOrNoise | EscalationReason::LowConfidence => format!(
                "Accurately transcribe ONLY the text in this cropped note image. Preserve formatting. No commentary. Draft OCR hint: `{hint_text}`"
            ),
        };

        let body = serde_json::json!({
            "model": self.model,
            "temperature": 0.0,
            "max_tokens": 512,
            "messages": [{
                "role": "user",
                "content": [
                    { "type": "text", "text": prompt },
                    { "type": "image_url", "image_url": { "url": data_uri } }
                ]
            }]
        });

        let mut req = self.agent.post(&self.endpoint_url);
        if let Some(ref key) = self.api_key {
            req = req.header("Authorization", &format!("Bearer {key}"));
        }

        let mut resp = req
            .send_json(&body)
            .map_err(|e| OcrError::Http(format!("VLM escalation request failed: {e}")))?;

        let parsed: serde_json::Value = resp
            .body_mut()
            .read_json()
            .map_err(|e| OcrError::Http(format!("VLM response JSON parse failed: {e}")))?;

        let content = parsed["choices"][0]["message"]["content"]
            .as_str()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| OcrError::Http("VLM returned empty content".to_string()))?;

        Ok(content)
    }
}

#[cfg(feature = "http")]
fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 0x3F] as char);
        out.push(TABLE[(n >> 12) & 0x3F] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(n >> 6) & 0x3F] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[n & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}
