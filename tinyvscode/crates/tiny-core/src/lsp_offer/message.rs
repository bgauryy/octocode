//! What an editor and its file's language server say to each other, through the app.

use std::sync::Arc;

use tiny_lsp::{
    CodeActionItem, Completion, Completions, DocumentSymbolItem, FormatOptions, Hover,
    InlayHintItem, Location, NavTarget, Position, Signatures, TextEdit, WorkspaceEdit,
};

/// What the editor asks a language server about. Each `at` is a character index into the
/// request's text.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Semantic {
        start_line: u32,
        end_line: u32,
    },
    /// What the symbol at `at` is.
    Hover {
        at: usize,
    },
    /// The first lines of where the symbol at `at` is defined (Cmd+hover).
    Preview {
        at: usize,
    },
    /// Go to where the symbol at `at` is defined (Cmd+click).
    GoTo {
        at: usize,
    },
    /// What may be typed at `at`; `trigger` is the typed character that asked, if one did.
    Completion {
        at: usize,
        trigger: Option<String>,
    },
    /// The details of a suggestion the server left out of its list.
    Resolve(Box<Completion>),
    /// The signature of the call around `at`.
    Signature {
        at: usize,
        trigger: Option<String>,
    },
    /// All references to the symbol at `at` (`Shift+F12`).
    References {
        at: usize,
    },
    /// Extended semantic jump (`TypeDefinition`, `Implementation`, `Declaration`) at `at`.
    Navigate {
        target: NavTarget,
        at: usize,
    },
    /// Viewport-bounded `textDocument/inlayHint` query across `[start_line..end_line]`.
    InlayHints {
        start_line: u32,
        end_line: u32,
    },
    /// Rename the symbol at `at` to `new_name`.
    Rename {
        at: usize,
        new_name: String,
    },
    /// Code actions / quick fixes overlapping `start..end` (`Cmd/Ctrl+.`).
    CodeAction {
        start: usize,
        end: usize,
    },
    /// Hierarchical / flat outline symbols of the file (`textDocument/documentSymbol`).
    DocumentSymbols,
    /// The edits that format the file, or the characters `range` of it.
    Format {
        range: Option<(usize, usize)>,
        options: FormatOptions,
    },
}

/// Zero-copy conversion into `Arc<str>` for `Arc<str>`, `String`, `&String`, and `&str`.
pub trait IntoSharedStr {
    fn into_shared_str(self) -> Arc<str>;
}

impl IntoSharedStr for Arc<str> {
    fn into_shared_str(self) -> Arc<str> {
        self
    }
}

impl IntoSharedStr for String {
    fn into_shared_str(self) -> Arc<str> {
        Arc::from(self)
    }
}

impl IntoSharedStr for &String {
    fn into_shared_str(self) -> Arc<str> {
        Arc::from(self.as_str())
    }
}

impl IntoSharedStr for &str {
    fn into_shared_str(self) -> Arc<str> {
        Arc::from(self)
    }
}

/// A question with its number and the text it is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub seq: u64,
    /// The editor's text snapshot (`Arc<str>`, `O(1)` clone) when it asked: the worker tells
    /// the server this text first if needed. Empty for a resolve.
    pub text: Arc<str>,
    /// Pre-resolved `O(groups)` UTF-16 LSP `(start, optional_end)` position(s) from `PieceBuffer`.
    pub resolved: Option<(Position, Option<Position>)>,
    pub ask: Ask,
}

impl Ask {
    /// Pre-resolves character offset(s) into UTF-16 [`Position`]s using `pos_of`.
    pub fn resolve_positions(
        &self,
        pos_of: impl Fn(usize) -> Position,
    ) -> Option<(Position, Option<Position>)> {
        match *self {
            Self::Hover { at }
            | Self::Preview { at }
            | Self::GoTo { at }
            | Self::Completion { at, .. }
            | Self::Signature { at, .. }
            | Self::References { at }
            | Self::Navigate { at, .. }
            | Self::Rename { at, .. } => Some((pos_of(at), None)),
            Self::CodeAction { start, end }
            | Self::Format {
                range: Some((start, end)),
                ..
            } => Some((pos_of(start), Some(pos_of(end)))),
            Self::Resolve(_)
            | Self::DocumentSymbols
            | Self::Semantic { .. }
            | Self::InlayHints { .. }
            | Self::Format { range: None, .. } => None,
        }
    }
}

/// A server's answer, for the request of the same `seq`.
#[derive(Debug)]
pub enum Answer {
    Semantic(Vec<tiny_lsp::SemanticToken>),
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
    Locations {
        target: NavTarget,
        locations: Vec<Location>,
    },
    InlayHints(Vec<InlayHintItem>),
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
