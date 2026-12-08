//! What an editor and its file's language server say to each other, through the app.

use std::sync::Arc;

use tiny_lsp::{
    CodeActionItem, Completion, Completions, DocumentSymbolItem, FormatOptions, Hover, Location,
    Signatures, TextEdit, WorkspaceEdit,
};

/// What the editor asks a language server about. Each `at` is a character index into the
/// request's text.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    /// What the symbol at `at` is.
    Hover { at: usize },
    /// The first lines of where the symbol at `at` is defined (Cmd+hover).
    Preview { at: usize },
    /// Go to where the symbol at `at` is defined (Cmd+click).
    GoTo { at: usize },
    /// What may be typed at `at`; `trigger` is the typed character that asked, if one did.
    Completion { at: usize, trigger: Option<String> },
    /// The details of a suggestion the server left out of its list.
    Resolve(Box<Completion>),
    /// The signature of the call around `at`.
    Signature { at: usize, trigger: Option<String> },
    /// All references to the symbol at `at` (`Shift+F12`).
    References { at: usize },
    /// Rename the symbol at `at` to `new_name`.
    Rename { at: usize, new_name: String },
    /// Code actions / quick fixes overlapping `start..end` (`Cmd/Ctrl+.`).
    CodeAction { start: usize, end: usize },
    /// Hierarchical / flat outline symbols of the file (`textDocument/documentSymbol`).
    DocumentSymbols,
    /// The edits that format the file, or the characters `range` of it.
    Format {
        range: Option<(usize, usize)>,
        options: FormatOptions,
    },
}

/// A question with its number and the text it is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub seq: u64,
    /// The editor's text when it asked: the worker tells the server this text first. Empty
    /// for a resolve, which is about a suggestion and not a place.
    pub text: String,
    pub ask: Ask,
}

/// A server's answer, for the request of the same `seq`.
#[derive(Debug)]
pub enum Answer {
    Hover(Option<Hover>),
    /// Markdown with the definition's first lines.
    Preview(Option<String>),
    /// Where Cmd+click goes; the app opens it as Go to Definition does.
    GoTo(anyhow::Result<Option<Location>>),
    Completion(Completions),
    /// The item with its details; `None` when the server could not give them.
    Resolved(Option<Completion>),
    Signature(Option<Signatures>),
    References(Vec<Location>),
    Rename(anyhow::Result<Option<WorkspaceEdit>>),
    CodeAction(Vec<CodeActionItem>),
    DocumentSymbols(Vec<DocumentSymbolItem>),
    Format(anyhow::Result<Vec<TextEdit>>),
}

/// What travels between an editor and its file's server, through the app.
#[derive(Debug)]
pub enum Event {
    Ask(Request),
    Answer { seq: u64, answer: Answer },
}

/// Where an editor's requests go: the app's message channel.
pub type Sink = Arc<dyn Fn(Request) + Send + Sync>;
