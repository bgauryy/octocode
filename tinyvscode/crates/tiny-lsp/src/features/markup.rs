//! Hover answers and documentation as Markdown.

use serde_json::Value;

use super::position::{Range, range};

/// A hover answer as Markdown, with the span it is about when the server named one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hover {
    pub markdown: String,
    pub range: Option<Range>,
}

/// A fenced code block that no backtick run in `value` can close early.
fn fenced(language: &str, value: &str) -> String {
    let mut longest = 0usize;
    let mut run = 0usize;
    for c in value.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest.max(2) + 1);
    let language: String = language
        .chars()
        .filter(|c| *c != '`' && !c.is_whitespace())
        .collect();
    format!(
        "{fence}{language}\n{}\n{fence}",
        value.trim_end_matches('\n')
    )
}

/// Markdown for a `MarkupContent` (or anything with `kind` and `value`); plain text is put
/// in a fenced `text` block so it renders literally.
fn markup(value: &Value) -> Option<String> {
    let text = value.get("value")?.as_str()?;
    if text.trim().is_empty() {
        return None;
    }
    Some(match value.get("kind").and_then(Value::as_str) {
        Some("markdown") => text.to_owned(),
        _ => fenced("text", text),
    })
}

/// A completion's or signature's `documentation`: a string (plain text) or `MarkupContent`.
pub(super) fn documentation(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.trim().is_empty() => Some(fenced("text", text)),
        object @ Value::Object(_) => markup(object),
        _ => None,
    }
}

/// One `MarkedString` (Markdown string, or `{language, value}` code) or `MarkupContent`.
fn hover_part(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.trim().is_empty() => Some(text.clone()),
        Value::Object(object) if object.contains_key("kind") => markup(value),
        Value::Object(object) => {
            let code = object.get("value")?.as_str()?;
            if code.trim().is_empty() {
                return None;
            }
            let language = object.get("language").and_then(Value::as_str);
            Some(fenced(language.unwrap_or(""), code))
        }
        _ => None,
    }
}

/// A `textDocument/hover` answer; `None` for no answer or empty contents.
pub(crate) fn hover_of(answer: &Value) -> Option<Hover> {
    let contents = answer.get("contents")?;
    let parts: Vec<String> = match contents {
        Value::Array(list) => list.iter().filter_map(hover_part).collect(),
        other => hover_part(other).into_iter().collect(),
    };
    if parts.is_empty() {
        return None;
    }
    Some(Hover {
        markdown: parts.join("\n\n---\n\n"),
        range: answer.get("range").and_then(range),
    })
}

#[cfg(test)]
mod tests;
