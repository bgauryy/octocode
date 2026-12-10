//! A client for language servers: diagnostics, "go to definition", hover, completion and
//! signature help.
//!
//! A language server is a program the user has installed (rust-analyzer, gopls, …). This
//! crate starts one, speaks the Language Server Protocol with it over its standard input and
//! output (JSON-RPC messages, each behind a `Content-Length` header), tells it which files
//! are open and what they contain, collects the problems it reports, and asks it where a
//! symbol is defined, what a symbol is (hover), what may be typed next (completion, with
//! `completionItem/resolve`) and which call's argument is being typed (signature help).
//! Superseded requests are cancelled (`$/cancelRequest`). Nothing else of the protocol is
//! used.
//!
//! `definition` waits for its answer. Hover, completion, resolve and signature help do not:
//! the reader thread hands each answer to a callback, so a slow answer never holds up the
//! caller. Their typed answers and the position helpers live in [`features`].
//!
//! A language server runs the project's own code (build scripts, macros). The caller starts
//! one only for a folder the user trusts.
//!
//! Getting a server onto the machine is three UI-free modules: [`catalog`] (the servers the
//! editor knows, compiled in from `catalog.toml`, with install recipes and SHA-256-pinned
//! release assets), [`detect`] (find an installed server, rank a project's languages, plan
//! "use", "install" or "missing tool" offers) and [`install`] (run a recipe into
//! `~/.tinyeditor/servers/<server>/` on a background thread, with progress, output lines and
//! cancel).
#![forbid(unsafe_code)]

pub mod catalog;
mod client;
pub mod dap;
pub mod detect;
pub mod features;
pub mod install;
mod process;
pub use process::which;
#[cfg(test)]
mod test_dir;

pub use client::{
    Diagnostic, EditDelta, EventInbox, FormatOptions, Location, OnDiagnostics, OnExit, OnRefresh,
    OnServerEvent, ProgressCancel, REQUEST_TIMEOUT, RequestId, START_TIMEOUT, SemanticOptions,
    SemanticToken, Server, ServerEvent, ServerReply, Severity, join_command, path_of, quote_word,
    split_command, uri,
};
pub use features::{
    Capabilities, ChangeKind, CodeActionItem, Completion, CompletionOptions, Completions,
    DocumentSymbolItem, Hover, InlayHintItem, InlayHintKind, Insert, NavTarget, Position, Range,
    RefactorCapabilities, SaveOptions, Signature, SignatureOptions, Signatures, TextEdit, TextSync,
    WorkspaceEdit, WorkspaceSymbolInfo, apply_text_edits, char_index_of, position_of, utf16_column,
};
