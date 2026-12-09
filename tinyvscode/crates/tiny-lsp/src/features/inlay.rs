//! Typed LSP `textDocument/inlayHint` items (`Type` and `Parameter` hints) for a line range.

use serde_json::Value;

use super::position::{Position, position};
use super::uint;

/// What kind of annotation an inlay hint carries (`LSP` `InlayHintKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlayHintKind {
    /// `1`: An inferred type annotation (`: usize`, `-> Result<T>`).
    Type,
    /// `2`: A call-site parameter name (`radix:`).
    Parameter,
    /// Unspecified or vendor-specific hint kind.
    #[default]
    Other,
}

/// One parsed `InlayHint` anchored at a 0-based UTF-16 [`Position`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlayHintItem {
    pub position: Position,
    pub label: String,
    pub kind: InlayHintKind,
    pub padding_left: bool,
    pub padding_right: bool,
}

/// Parses a `textDocument/inlayHint` JSON result (`InlayHint[]` or `null`), joining both plain
/// string labels and `InlayHintLabelPart[]` arrays into trimmed single-line text.
pub(crate) fn inlay_hints_of(value: &Value) -> Vec<InlayHintItem> {
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(pos) = item.get("position").and_then(position) else {
            continue;
        };
        let Some(raw_label) = item.get("label").and_then(extract_label) else {
            continue;
        };
        let label = raw_label.trim().to_owned();
        if label.is_empty() || label.chars().any(char::is_control) {
            continue;
        }
        let kind = match item.get("kind").and_then(uint) {
            Some(1) => InlayHintKind::Type,
            Some(2) => InlayHintKind::Parameter,
            _ => InlayHintKind::Other,
        };
        let padding_left = item
            .get("paddingLeft")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let padding_right = item
            .get("paddingRight")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        out.push(InlayHintItem {
            position: pos,
            label,
            kind,
            padding_left,
            padding_right,
        });
    }
    out.sort_by_key(|h| (h.position.line, h.position.character));
    out
}

fn extract_label(label: &Value) -> Option<String> {
    match label {
        Value::String(s) => Some(s.clone()),
        Value::Array(parts) => {
            let mut joined = String::new();
            for part in parts {
                if let Some(val) = part.get("value").and_then(Value::as_str) {
                    joined.push_str(val);
                }
            }
            (!joined.is_empty()).then_some(joined)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
