//! The files the server is told are open, and their text, as the server asked to hear
//! about them ([`TextSync`](crate::features::TextSync)).

use std::path::Path;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{Server, uri};
use crate::features::{ChangeKind, Range, edit_between};

/// An open file as the server knows it.
pub(super) struct Document {
    /// The version the server was last told; the protocol wants it to grow.
    pub(super) version: i32,
    /// The text the server has; with [`ChangeKind::None`], the editor's latest text (the
    /// server is told nothing until a save that includes it).
    pub(super) text: String,
}

fn range_json(range: Range) -> Value {
    json!({
        "start": { "line": range.start.line, "character": range.start.character },
        "end": { "line": range.end.line, "character": range.end.character }
    })
}

impl Server {
    /// Tells the server a file is open, with its text (unless it asked for no open and
    /// close notices). `language` is the protocol's name for the language (`rust`,
    /// `typescript`, …).
    ///
    /// A file opened again counts its versions on from where it was closed.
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
                text: text.to_owned(),
            },
        );
        Ok(())
    }

    /// Tells the server an open file's new text, the way it asked: one range edit of the
    /// text it has (positions in UTF-16 units), the whole text, or nothing. The version
    /// grows with each notice sent; the same text again sends nothing. When the notice
    /// cannot be sent the server keeps its text and the next change is computed from it.
    pub fn change(&mut self, path: &Path, text: &str) -> Result<()> {
        let Some(document) = self.documents.get(path) else {
            bail!("{} is not open in the language server", path.display());
        };
        if document.text == text {
            return Ok(());
        }
        let change = match self.capabilities.text_sync.change {
            ChangeKind::None => {
                if let Some(document) = self.documents.get_mut(path) {
                    text.clone_into(&mut document.text);
                }
                return Ok(());
            }
            ChangeKind::Full => json!({ "text": text }),
            ChangeKind::Incremental => {
                let (range, replacement) = edit_between(&document.text, text);
                json!({ "range": range_json(range), "text": replacement })
            }
        };
        let version = document.version.saturating_add(1);
        self.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": uri(path), "version": version },
                "contentChanges": [change]
            }),
        )?;
        if let Some(document) = self.documents.get_mut(path) {
            document.version = version;
            text.clone_into(&mut document.text);
        }
        Ok(())
    }

    /// Tells the server a file was saved, with its text when the server asked for it;
    /// nothing when it asked for no save notices. The text is the one last given to
    /// [`Server::open`] or [`Server::change`].
    pub fn save(&self, path: &Path) -> Result<()> {
        let Some(options) = self.capabilities.text_sync.save else {
            return Ok(());
        };
        let mut params = json!({ "textDocument": { "uri": uri(path) } });
        if options.include_text
            && let Some(document) = self.documents.get(path)
        {
            params["text"] = Value::from(document.text.as_str());
        }
        self.notify("textDocument/didSave", params)
    }

    /// Forgets an open file, and tells the server unless it asked for no open and close
    /// notices.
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

    /// The version the server was last told for an open file: what a
    /// [`publishDiagnostics`](super::OnDiagnostics) version is compared with.
    pub fn version(&self, path: &Path) -> Option<i32> {
        self.documents.get(path).map(|document| document.version)
    }
}
