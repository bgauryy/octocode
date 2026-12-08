//! The files the server is told are open, and their text, as the server asked to hear
//! about them ([`TextSync`](crate::features::TextSync)).
//!
//! When the server supports [`ChangeKind::Incremental`] and does not ask for full text on
//! `didSave`, [`Server::change_delta`] forwards pre-recorded [`EditDelta`]s directly in
//! `O(edit_len)` with zero duplicate `String` copies in [`Document`].

use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{Server, uri};
use crate::features::{ChangeKind, Position, Range, edit_between};

/// Pre-computed UTF-16 incremental edit emitted by `PieceBuffer` at edit time (`O(edit_len)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditDelta {
    pub range: Range,
    pub replacement: Arc<str>,
}

/// An open file as the server knows it.
pub(super) struct Document {
    /// The version the server was last told; the protocol wants it to grow.
    pub(super) version: i32,
    /// Retained document text when needed (`ChangeKind::Full`, `ChangeKind::None`, `save.include_text`,
    /// or legacy [`Server::change`] callers); `None` on zero-copy incremental `change_delta` streams.
    pub(super) text: Option<String>,
    /// A change could not be queued, so the server's copy misses it: the next change sends
    /// the whole text, and a range edit alone cannot be sent until then.
    pub(super) stale: bool,
}

fn range_json(range: Range) -> Value {
    json!({
        "start": { "line": range.start.line, "character": range.start.character },
        "end": { "line": range.end.line, "character": range.end.character }
    })
}

/// Byte offset in `text` for an LSP UTF-16 [`Position`], matching [`crate::features::char_index_of`].
fn byte_index_of(text: &str, pos: Position) -> usize {
    let mut byte = 0usize;
    let mut chars = text.chars().peekable();
    let mut line = 0u32;
    while line < pos.line {
        match chars.next() {
            Some('\n') => {
                byte += 1;
                line += 1;
            }
            Some('\r') => {
                byte += 1;
                if chars.peek() == Some(&'\n') {
                    chars.next();
                    byte += 1;
                }
                line += 1;
            }
            Some(c) => byte += c.len_utf8(),
            None => return byte,
        }
    }
    let mut units = 0usize;
    let wanted = pos.character as usize;
    for c in chars {
        if matches!(c, '\n' | '\r') || units + c.len_utf16() > wanted {
            break;
        }
        units += c.len_utf16();
        byte += c.len_utf8();
    }
    byte
}

/// Applies sequential LSP UTF-16 [`EditDelta`]s in array order to a retained document buffer.
fn apply_edit_deltas(text: &mut String, deltas: &[EditDelta]) {
    for delta in deltas {
        let start = byte_index_of(text, delta.range.start);
        let end = byte_index_of(text, delta.range.end).max(start);
        text.replace_range(start..end, &delta.replacement);
    }
}

/// Updates a retained document text slot from either `fallback_text` or sequential `deltas`.
fn update_retained_text(
    slot: &mut Option<String>,
    deltas: &[EditDelta],
    fallback_text: Option<&str>,
) {
    if let Some(text) = fallback_text {
        let target = slot.get_or_insert_with(String::new);
        text.clone_into(target);
    } else if let Some(existing) = slot.as_mut() {
        apply_edit_deltas(existing, deltas);
    }
}

impl Server {
    fn needs_retained_text(&self) -> bool {
        self.capabilities.text_sync.change != ChangeKind::Incremental
            || self
                .capabilities
                .text_sync
                .save
                .is_some_and(|s| s.include_text)
    }

    /// Opens `path` on an incremental server without cloning `text` into `Document` (`0` full-buffer copies).
    pub fn open_zero_copy(&mut self, path: &Path, language: &str, text: &str) -> Result<()> {
        let version = self
            .closed_versions
            .get(path)
            .map_or(1, |last| last.saturating_add(1));
        if self.capabilities.text_sync.open_close {
            self.notify(
                "textDocument/didOpen",
                json!({ "textDocument": {
                    "uri": uri(path), "languageId": language, "version": version, "text": text
                }}),
            )?;
        }
        self.closed_versions.remove(path);
        let retained = self.needs_retained_text().then(|| text.to_owned());
        self.documents.insert(
            path.to_owned(),
            Document {
                version,
                text: retained,
                stale: false,
            },
        );
        Ok(())
    }

    /// Tells the server a file is open, with its text (unless it asked for no open and
    /// close notices). `language` is the protocol's name for the language (`rust`,
    /// `typescript`, …).
    pub fn open(&mut self, path: &Path, language: &str, text: &str) -> Result<()> {
        let version = self
            .closed_versions
            .get(path)
            .map_or(1, |last| last.saturating_add(1));
        if self.capabilities.text_sync.open_close {
            self.notify(
                "textDocument/didOpen",
                json!({ "textDocument": {
                    "uri": uri(path), "languageId": language, "version": version, "text": text
                }}),
            )?;
        }
        self.closed_versions.remove(path);
        self.documents.insert(
            path.to_owned(),
            Document {
                version,
                text: Some(text.to_owned()),
                stale: false,
            },
        );
        Ok(())
    }

    /// Sends pre-recorded [`EditDelta`]s in `O(edit_len)` without full-buffer diffing or `String` clones.
    pub fn change_delta(
        &mut self,
        path: &Path,
        deltas: &[EditDelta],
        fallback_text: Option<&str>,
    ) -> Result<()> {
        let Some(document) = self.documents.get(path) else {
            bail!("{} is not open in the language server", path.display());
        };
        if document.stale {
            // Range edits would apply to text the server never got; only the whole text fixes it.
            return match fallback_text {
                Some(text) => self.change(path, text),
                None => bail!(
                    "{} needs its whole text sent to the language server again",
                    path.display()
                ),
            };
        }
        if deltas.is_empty() {
            return match fallback_text {
                Some(text) if document.text.as_deref() != Some(text) => self.change(path, text),
                _ => Ok(()),
            };
        }
        match self.capabilities.text_sync.change {
            ChangeKind::None => {
                if let Some(doc) = self.documents.get_mut(path) {
                    update_retained_text(&mut doc.text, deltas, fallback_text);
                }
                return Ok(());
            }
            ChangeKind::Full => {
                if let Some(text) = fallback_text {
                    return self.change(path, text);
                }
                let Some(mut updated) = document.text.clone() else {
                    bail!("full-sync language server requires document text");
                };
                apply_edit_deltas(&mut updated, deltas);
                return self.change(path, &updated);
            }
            ChangeKind::Incremental => {}
        }
        let changes: Vec<Value> = deltas
            .iter()
            .map(|d| json!({ "range": range_json(d.range), "text": &*d.replacement }))
            .collect();
        let version = document.version.saturating_add(1);
        let sent = self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri(path), "version": version },
                "contentChanges": changes,
            }),
        );
        self.mark_stale_on_error(path, sent)?;
        let keep_text = self.needs_retained_text();
        if let Some(doc) = self.documents.get_mut(path) {
            doc.version = version;
            if keep_text {
                update_retained_text(&mut doc.text, deltas, fallback_text);
            } else {
                doc.text = None;
            }
        }
        Ok(())
    }

    /// Tells the server an open file's new text, the way it asked: one range edit of the
    /// text it has (positions in UTF-16 units), the whole text, or nothing.
    pub fn change(&mut self, path: &Path, text: &str) -> Result<()> {
        let Some(document) = self.documents.get(path) else {
            bail!("{} is not open in the language server", path.display());
        };
        if !document.stale && document.text.as_deref() == Some(text) {
            return Ok(());
        }
        let change = match self.capabilities.text_sync.change {
            ChangeKind::None => {
                if let Some(doc) = self.documents.get_mut(path) {
                    doc.text = Some(text.to_owned());
                }
                return Ok(());
            }
            ChangeKind::Full => json!({ "text": text }),
            ChangeKind::Incremental if document.stale => json!({ "text": text }),
            ChangeKind::Incremental => match document.text.as_deref() {
                Some(prev) => {
                    let (range, replacement) = edit_between(prev, text);
                    json!({ "range": range_json(range), "text": replacement })
                }
                None => json!({ "text": text }),
            },
        };
        let version = document.version.saturating_add(1);
        let sent = self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri(path), "version": version },
                "contentChanges": [change]
            }),
        );
        self.mark_stale_on_error(path, sent)?;
        if let Some(doc) = self.documents.get_mut(path) {
            doc.version = version;
            doc.stale = false;
            let slot = doc.text.get_or_insert_with(String::new);
            text.clone_into(slot);
        }
        Ok(())
    }

    /// Tells the server a file was saved, with its text when the server asked for it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let Some(options) = self.capabilities.text_sync.save else {
            return Ok(());
        };
        let mut params = json!({ "textDocument": { "uri": uri(path) } });
        if options.include_text
            && let Some(text) = self.documents.get(path).and_then(|d| d.text.as_deref())
        {
            params["text"] = Value::from(text);
        }
        self.notify("textDocument/didSave", params)
    }

    /// Forgets an open file, and tells the server unless it asked for no open and close notices.
    pub fn close(&mut self, path: &Path) -> Result<()> {
        if let Ok(mut guard) = self.raw_diagnostics.lock() {
            guard.remove(path);
        }
        let Some(document) = self.documents.remove(path) else {
            return Ok(());
        };
        self.closed_versions
            .insert(path.to_owned(), document.version);
        if !self.capabilities.text_sync.open_close {
            return Ok(());
        }
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri(path) } }),
        )
    }

    pub fn is_open(&self, path: &Path) -> bool {
        self.documents.contains_key(path)
    }

    /// Whether `path` missed a change and waits for its whole text ([`Server::change`]).
    pub fn needs_full_text(&self, path: &Path) -> bool {
        self.documents.get(path).is_some_and(|doc| doc.stale)
    }

    /// Passes `sent` through; a change that was not queued leaves the server's copy behind.
    fn mark_stale_on_error(&mut self, path: &Path, sent: Result<()>) -> Result<()> {
        if sent.is_err()
            && let Some(doc) = self.documents.get_mut(path)
        {
            doc.stale = true;
        }
        sent
    }

    pub fn version(&self, path: &Path) -> Option<i32> {
        self.documents.get(path).map(|document| document.version)
    }

    /// Whether `path` is currently tracked in zero-copy incremental mode (`0` retained `String` bytes).
    pub fn has_zero_retained_text(&self, path: &Path) -> bool {
        self.documents.get(path).is_some_and(|d| d.text.is_none())
    }
}
