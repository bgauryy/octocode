//! Completion items and lists.

use serde_json::Value;

use super::markup::documentation;
use super::position::{Range, range};
use super::snippet::strip_snippet;
use super::uint;

/// Text that replaces a range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range,
    pub new_text: String,
}

/// What accepting a completion puts in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Insert {
    /// Text that replaces the word being typed (the client decides where it starts).
    Text(String),
    /// Text for a range the server chose (for an insert-or-replace edit, its `insert` range).
    Edit(TextEdit),
}

/// One completion item, with snippet syntax already reduced to plain text.
#[derive(Debug, Clone, PartialEq)]
pub struct Completion {
    pub label: String,
    /// The protocol's `CompletionItemKind` number (3 function, 6 variable, …).
    pub kind: Option<u32>,
    pub detail: Option<String>,
    /// Markdown; a plain-text documentation arrives as a fenced `text` block so it renders
    /// literally.
    pub documentation: Option<String>,
    pub filter_text: Option<String>,
    pub sort_text: Option<String>,
    pub insert: Insert,
    /// Edits elsewhere in the file applied with the item (an auto-import, …).
    pub additional_edits: Vec<TextEdit>,
    /// Where the caret goes, as a character offset in the inserted text: the snippet's first
    /// tab stop (`$1`, else `$0`). `None` for plain text: the caret goes after it.
    pub caret: Option<usize>,
    /// The item as the server sent it, sent back on `completionItem/resolve`.
    raw: Value,
}

impl Completion {
    /// A plain item that inserts its label (for callers' tests and placeholders).
    pub fn new(label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            raw: serde_json::json!({ "label": label }),
            insert: Insert::Text(label.clone()),
            label,
            kind: None,
            detail: None,
            documentation: None,
            filter_text: None,
            sort_text: None,
            additional_edits: Vec::new(),
            caret: None,
        }
    }

    pub(crate) fn raw(&self) -> &Value {
        &self.raw
    }
}

/// A completion answer. `incomplete` means typing further should ask the server again
/// rather than only filter these items.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Completions {
    pub incomplete: bool,
    pub items: Vec<Completion>,
}

pub(crate) fn text_edit(value: &Value) -> Option<TextEdit> {
    Some(TextEdit {
        range: range(value.get("range")?)?,
        new_text: value.get("newText")?.as_str()?.to_owned(),
    })
}

/// One completion item; `None` without a label.
pub(crate) fn completion_of(item: &Value) -> Option<Completion> {
    let label = item.get("label")?.as_str()?.to_owned();
    let text = |key: &str| Some(item.get(key)?.as_str()?.to_owned());
    let snippet = item.get("insertTextFormat").and_then(Value::as_u64) == Some(2);
    let plain = |text: String| {
        if snippet {
            strip_snippet(&text)
        } else {
            (text, None)
        }
    };
    // `insertTextFormat` covers `insertText` and the edit's `newText`, never the label.
    let insert_text = || match text("insertText") {
        Some(text) => plain(text),
        None => (label.clone(), None),
    };
    // An insert-or-replace edit is applied as an insert.
    let edit = item.get("textEdit").and_then(|edit| {
        let span = edit.get("range").or_else(|| edit.get("insert"))?;
        Some((range(span)?, edit.get("newText")?.as_str()?))
    });
    let (insert, caret) = if let Some((range, new_text)) = edit {
        let (new_text, caret) = plain(new_text.to_owned());
        (Insert::Edit(TextEdit { range, new_text }), caret)
    } else {
        let (text, caret) = insert_text();
        (Insert::Text(text), caret)
    };
    Some(Completion {
        kind: item.get("kind").and_then(uint),
        detail: text("detail").filter(|detail| !detail.is_empty()),
        documentation: documentation(item.get("documentation")),
        filter_text: text("filterText"),
        sort_text: text("sortText"),
        insert,
        additional_edits: item
            .get("additionalTextEdits")
            .and_then(Value::as_array)
            .map(|edits| edits.iter().filter_map(text_edit).collect())
            .unwrap_or_default(),
        caret,
        raw: item.clone(),
        label,
    })
}

/// A `textDocument/completion` answer: a list of items or a `CompletionList`.
pub(crate) fn completions_of(answer: &Value) -> Completions {
    let (incomplete, items) = match answer {
        Value::Array(items) => (false, Some(items)),
        Value::Object(list) => (
            list.get("isIncomplete")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            list.get("items").and_then(Value::as_array),
        ),
        _ => (false, None),
    };
    Completions {
        incomplete,
        items: items
            .map(|items| items.iter().filter_map(completion_of).collect())
            .unwrap_or_default(),
    }
}

/// A `completionItem/resolve` answer laid over the item sent: a server that leaves a field
/// out keeps the one it sent first.
pub(crate) fn resolved_of(sent: &Value, answer: &Value) -> Option<Completion> {
    let mut merged = sent.clone();
    if let (Some(merged), Some(answer)) = (merged.as_object_mut(), answer.as_object()) {
        for (key, value) in answer {
            merged.insert(key.clone(), value.clone());
        }
    }
    completion_of(&merged)
}

#[cfg(test)]
mod tests;
