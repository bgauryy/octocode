//! The editor's requests: definition, hover, completion, resolve and signature help.

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};

use super::{Location, REQUEST_TIMEOUT, RequestId, Server, path_of, uri};
use crate::features::{
    self, CodeActionItem, Completion, Completions, DocumentSymbolItem, Hover, Position, Range,
    Signatures, TextEdit, WorkspaceEdit, WorkspaceSymbolInfo,
};

/// How the editor indents, for a formatter (`FormattingOptions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    pub tab_size: u32,
    pub insert_spaces: bool,
}

impl FormatOptions {
    fn json(self) -> Value {
        json!({ "tabSize": self.tab_size, "insertSpaces": self.insert_spaces })
    }
}

/// `TextDocumentPositionParams` for a file and a position.
pub(super) fn at_params(path: &Path, at: Position) -> Value {
    json!({
        "textDocument": { "uri": uri(path) },
        "position": { "line": at.line, "character": at.character }
    })
}

impl Server {
    /// What the symbol at `at` is, as Markdown. `on` runs on the reader thread with the
    /// answer (`None` when the server has nothing to say there).
    pub fn hover(
        &mut self,
        path: &Path,
        at: Position,
        on: impl FnOnce(Result<Option<Hover>>) + Send + 'static,
    ) -> Result<RequestId> {
        self.call("textDocument/hover", at_params(path, at), move |answer| {
            on(answer
                .map(|value| features::hover_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    /// What may be typed at `at`. `trigger` is the character whose typing asked, if one did
    /// (else the user or a typed word asked). `on` runs on the reader thread.
    pub fn completion(
        &mut self,
        path: &Path,
        at: Position,
        trigger: Option<&str>,
        on: impl FnOnce(Result<Completions>) + Send + 'static,
    ) -> Result<RequestId> {
        let mut params = at_params(path, at);
        params["context"] = match trigger {
            Some(character) => json!({ "triggerKind": 2, "triggerCharacter": character }),
            None => json!({ "triggerKind": 1 }),
        };
        self.call("textDocument/completion", params, move |answer| {
            on(answer
                .map(|value| features::completions_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    /// Asks the server to fill in an item's details (documentation, detail, extra edits).
    /// Fields the answer leaves out keep their first values. `on` runs on the reader thread.
    pub fn resolve_completion(
        &mut self,
        item: &Completion,
        on: impl FnOnce(Result<Completion>) + Send + 'static,
    ) -> Result<RequestId> {
        let sent = item.raw().clone();
        self.call("completionItem/resolve", sent.clone(), move |answer| {
            on(answer
                .map_err(|message| anyhow!(message))
                .and_then(|value| {
                    features::resolved_of(&sent, &value)
                        .context("the language server resolved an item without a label")
                }));
        })
    }

    /// The signatures of the call around `at`, with the parameter being typed. `trigger` is
    /// the character whose typing asked, if one did. `on` runs on the reader thread.
    pub fn signature_help(
        &mut self,
        path: &Path,
        at: Position,
        trigger: Option<&str>,
        on: impl FnOnce(Result<Option<Signatures>>) + Send + 'static,
    ) -> Result<RequestId> {
        let mut params = at_params(path, at);
        params["context"] = match trigger {
            Some(character) => {
                json!({ "triggerKind": 2, "triggerCharacter": character, "isRetrigger": false })
            }
            None => json!({ "triggerKind": 1, "isRetrigger": false }),
        };
        self.call("textDocument/signatureHelp", params, move |answer| {
            on(answer
                .map(|value| features::signatures_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }
    /// Where the symbol at a position (1-based line and UTF-16 column) is defined; `None`
    /// when the server knows no definition. Waits for the answer: call it off the UI thread.
    pub fn definition(&mut self, path: &Path, line: u32, column: u32) -> Result<Option<Location>> {
        let result = self.request_within(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri(path) },
                "position": {
                    "line": line.saturating_sub(1),
                    "character": column.saturating_sub(1)
                }
            }),
            REQUEST_TIMEOUT,
        )?;
        Ok(location_of(&result))
    }

    /// [`Server::definition`] without waiting, at a protocol position: `on` runs on the
    /// reader thread with the answer, and the request can be cancelled (a definition preview
    /// the pointer has left).
    pub fn definition_with(
        &mut self,
        path: &Path,
        at: Position,
        on: impl FnOnce(Result<Option<Location>>) + Send + 'static,
    ) -> Result<RequestId> {
        self.call(
            "textDocument/definition",
            at_params(path, at),
            move |answer| {
                on(answer
                    .map(|value| location_of(&value))
                    .map_err(|message| anyhow!(message)));
            },
        )
    }

    pub fn references(
        &mut self,
        path: &Path,
        at: Position,
        on: impl FnOnce(Result<Vec<Location>>) + Send + 'static,
    ) -> Result<RequestId> {
        let mut params = at_params(path, at);
        params["context"] = json!({ "includeDeclaration": true });
        self.call("textDocument/references", params, move |answer| {
            on(answer
                .map(|value| features::locations_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    pub fn rename(
        &mut self,
        path: &Path,
        at: Position,
        new_name: &str,
        on: impl FnOnce(Result<Option<WorkspaceEdit>>) + Send + 'static,
    ) -> Result<RequestId> {
        let mut params = at_params(path, at);
        params["newName"] = json!(new_name);
        self.call("textDocument/rename", params, move |answer| {
            on(answer
                .map(|value| features::workspace_edit_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    pub fn code_actions(
        &mut self,
        path: &Path,
        range: Range,
        on: impl FnOnce(Result<Vec<CodeActionItem>>) + Send + 'static,
    ) -> Result<RequestId> {
        let diagnostics: Vec<Value> = self
            .raw_diagnostics
            .lock()
            .ok()
            .and_then(|guard| {
                Some(
                    guard
                        .get(path)?
                        .iter()
                        .filter(|diag| diagnostic_overlaps(diag, range))
                        .cloned()
                        .collect(),
                )
            })
            .unwrap_or_default();
        let params = json!({
            "textDocument": { "uri": uri(path) },
            "range": {
                "start": { "line": range.start.line, "character": range.start.character },
                "end": { "line": range.end.line, "character": range.end.character }
            },
            "context": { "diagnostics": diagnostics }
        });
        self.call("textDocument/codeAction", params, move |answer| {
            on(answer
                .map(|value| features::code_actions_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    /// The edits that format the whole file (`textDocument/formatting`).
    pub fn formatting(
        &mut self,
        path: &Path,
        options: FormatOptions,
        on: impl FnOnce(Result<Vec<TextEdit>>) + Send + 'static,
    ) -> Result<RequestId> {
        let params = json!({ "textDocument": { "uri": uri(path) }, "options": options.json() });
        self.call("textDocument/formatting", params, move |answer| {
            on(answer
                .map(|value| features::text_edits_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    /// The edits that format `range` (`textDocument/rangeFormatting`).
    pub fn range_formatting(
        &mut self,
        path: &Path,
        range: Range,
        options: FormatOptions,
        on: impl FnOnce(Result<Vec<TextEdit>>) + Send + 'static,
    ) -> Result<RequestId> {
        let params = json!({
            "textDocument": { "uri": uri(path) },
            "range": {
                "start": { "line": range.start.line, "character": range.start.character },
                "end": { "line": range.end.line, "character": range.end.character }
            },
            "options": options.json()
        });
        self.call("textDocument/rangeFormatting", params, move |answer| {
            on(answer
                .map(|value| features::text_edits_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    pub fn document_symbols(
        &mut self,
        path: &Path,
        on: impl FnOnce(Result<Vec<DocumentSymbolItem>>) + Send + 'static,
    ) -> Result<RequestId> {
        let params = json!({ "textDocument": { "uri": uri(path) } });
        self.call("textDocument/documentSymbol", params, move |answer| {
            on(answer
                .map(|value| features::document_symbols_of(&value))
                .map_err(|message| anyhow!(message)));
        })
    }

    /// Searches workspace symbols matching `query` (`workspace/symbol`).
    /// `reply` runs on the reader thread with the parsed symbols.
    pub fn workspace_symbols(
        &mut self,
        query: &str,
        reply: impl FnOnce(Result<Vec<WorkspaceSymbolInfo>>) + Send + 'static,
    ) -> Result<RequestId> {
        self.call(
            "workspace/symbol",
            json!({ "query": query }),
            move |answer| {
                reply(
                    answer
                        .map(|value| features::workspace_symbols_of(&value))
                        .map_err(|message| anyhow!(message)),
                );
            },
        )
    }
}

/// Whether a raw `Diagnostic` JSON range overlaps `asked` (inclusive for zero-width cursors).
fn diagnostic_overlaps(diag: &Value, asked: Range) -> bool {
    let Some(r) = diag.get("range").and_then(features::range) else {
        return true;
    };
    let pos_le = |a: Position, b: Position| (a.line, a.character) <= (b.line, b.character);
    pos_le(r.start, asked.end) && pos_le(asked.start, r.end)
}

/// The first place of a `textDocument/definition` answer: one location, a list of them, or
/// a list of links. A line or column past `u32` is no place.
pub(super) fn location_of(result: &Value) -> Option<Location> {
    let location = match result {
        Value::Array(list) => list.first()?,
        Value::Null => return None,
        other => other,
    };
    let target = location.get("uri").or_else(|| location.get("targetUri"))?;
    let range = location
        .get("range")
        .or_else(|| location.get("targetSelectionRange"))
        .or_else(|| location.get("targetRange"))?;
    let start = features::position(range.get("start")?)?;
    Some(Location {
        path: path_of(target.as_str()?)?,
        line: start.line.saturating_add(1),
        column: start.character.saturating_add(1),
    })
}
