//! The `ocr` tool's request and the host's answer.

use serde_json::Value;

/// Query arguments for the read-only `ocr` tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrQuery {
    /// Root-relative path of the image.
    pub path: String,
    /// BCP-47 languages to recognize; empty lets the recognizer choose.
    pub languages: Vec<String>,
    /// Immutable recognition artifact to page without recognizing again.
    pub snapshot: Option<String>,
}

/// Every line the host's recognizer found, before paging and wrapping.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct OcrLines {
    /// Recognizer id (`apple-vision`).
    pub engine: String,
    #[serde(default)]
    pub snapshot: Option<String>,
    /// The languages asked for; empty when the recognizer chose them.
    pub languages: Vec<String>,
    /// `{text, confidence, box}` objects in reading order.
    pub lines: Vec<Value>,
}
