use thiserror::Error;

/// Errors returned by `apex-ocr-core`.
#[derive(Debug, Error)]
pub enum OcrError {
    #[error("operation cancelled")]
    Cancelled,

    #[error("invalid image input: {0}")]
    InvalidImage(String),

    #[error("image decoding/encoding error: {0}")]
    Image(#[from] image::ImageError),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("ONNX Runtime error: {0}")]
    Ort(#[from] ort::Error),

    #[error("model asset missing at `{path}` — run `apex-ocr download` or configure `OcrConfig::model_dir`")]
    MissingModel { path: String },

    #[error("invalid charset dictionary: {0}")]
    InvalidCharset(String),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("HTTP/escalation error: {0}")]
    Http(String),

    #[error("translation error: {0}")]
    Translation(String),
}
