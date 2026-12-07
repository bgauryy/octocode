//! Document synchronization: how the server asked to hear about open files
//! (`textDocumentSync`), and the single edit that turns the text it has into the editor's.

use serde_json::Value;

use super::position::{Position, Range, position_of};

/// How the server wants open files kept in step (its `textDocumentSync`).
///
/// An option the server leaves out keeps what the client did before it read the option
/// (open and close sent, whole text on change, save without text): a notice a server
/// ignores costs little, while a missing `didOpen` loses its diagnostics. An option the
/// server gives, `false` and `0` included, is followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSync {
    /// Whether `didOpen` and `didClose` are sent.
    pub open_close: bool,
    pub change: ChangeKind,
    /// `None`: no `didSave` is sent.
    pub save: Option<SaveOptions>,
}

impl Default for TextSync {
    fn default() -> Self {
        Self {
            open_close: true,
            change: ChangeKind::Full,
            save: Some(SaveOptions {
                include_text: false,
            }),
        }
    }
}

/// What a `didChange` carries (`TextDocumentSyncKind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// No `didChange` at all (0).
    None,
    /// The whole new text (1).
    Full,
    /// One range edit of the text the server has (2).
    Incremental,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveOptions {
    /// Whether `didSave` carries the saved text.
    pub include_text: bool,
}

fn change_kind(value: &Value) -> Option<ChangeKind> {
    match value.as_u64()? {
        0 => Some(ChangeKind::None),
        1 => Some(ChangeKind::Full),
        2 => Some(ChangeKind::Incremental),
        _ => None,
    }
}

/// The `textDocumentSync` capability: a `TextDocumentSyncKind` number (open, close and save
/// without text are then sent) or a `TextDocumentSyncOptions` object.
pub(crate) fn text_sync_of(value: Option<&Value>) -> TextSync {
    let base = TextSync::default();
    match value {
        Some(Value::Object(options)) => TextSync {
            open_close: options
                .get("openClose")
                .and_then(Value::as_bool)
                .unwrap_or(base.open_close),
            change: options
                .get("change")
                .and_then(change_kind)
                .unwrap_or(base.change),
            save: match options.get("save") {
                Some(Value::Bool(false)) => None,
                Some(Value::Object(save)) => Some(SaveOptions {
                    include_text: save
                        .get("includeText")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                }),
                _ => base.save,
            },
        },
        Some(number) => TextSync {
            change: change_kind(number).unwrap_or(base.change),
            ..base
        },
        None => base,
    }
}

/// The one edit that turns `old` into `new`: the range of `old` between their common
/// start and common end (protocol positions, UTF-16 columns) and the text of `new` that
/// replaces it. The range never splits a character or a `\r\n`.
pub(crate) fn edit_between<'a>(old: &str, new: &'a str) -> (Range, &'a str) {
    let (old_bytes, new_bytes) = (old.as_bytes(), new.as_bytes());
    let mut start = old_bytes
        .iter()
        .zip(new_bytes)
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(start) && new.is_char_boundary(start)) {
        start -= 1;
    }
    if start > 0 && old_bytes.get(start - 1) == Some(&b'\r') && old_bytes.get(start) == Some(&b'\n')
    {
        start -= 1;
    }
    let most = old.len().min(new.len()) - start;
    let mut common_end = old_bytes
        .iter()
        .rev()
        .zip(new_bytes.iter().rev())
        .take(most)
        .take_while(|(a, b)| a == b)
        .count();
    while !(old.is_char_boundary(old.len() - common_end)
        && new.is_char_boundary(new.len() - common_end))
    {
        common_end -= 1;
    }
    let old_end = old.len() - common_end;
    if old_end > start
        && old_bytes.get(old_end - 1) == Some(&b'\r')
        && old_bytes.get(old_end) == Some(&b'\n')
    {
        // The `\n` goes into the replaced range with its `\r`.
        common_end -= 1;
    }
    let (old_end, new_end) = (old.len() - common_end, new.len() - common_end);
    let range = Range {
        start: position_at(old, start),
        end: position_at(old, old_end),
    };
    (range, new.get(start..new_end).unwrap_or_default())
}

/// The protocol position of a byte offset that is a character boundary.
fn position_at(text: &str, byte: usize) -> Position {
    let chars = text.get(..byte).map_or(0, |before| before.chars().count());
    position_of(text, chars)
}

#[cfg(test)]
mod tests;
