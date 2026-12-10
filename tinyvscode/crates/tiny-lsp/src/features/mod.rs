//! The typed side of hover, completion and signature help: protocol positions and the
//! conversions to and from the editor's character indices, the server's capabilities, and
//! parsers that turn each answer's JSON into plain values. Nothing here talks to a server;
//! [`crate::Server`] sends the requests and hands the answers to these parsers.

mod completion;
mod inlay;
mod markup;
mod position;
pub mod refactor;
mod signature;
mod snippet;
mod sync;
mod workspace_symbol;

pub use completion::{Completion, Completions, Insert, TextEdit};
pub(crate) use completion::{completions_of, resolved_of};
pub(crate) use inlay::inlay_hints_of;
pub use inlay::{InlayHintItem, InlayHintKind};
pub use markup::Hover;
pub(crate) use markup::hover_of;
pub use position::{Position, Range, char_index_of, position_of, utf16_column};
pub(crate) use position::{position, range};
pub use refactor::{
    CodeActionItem, DocumentSymbolItem, NavTarget, RefactorCapabilities, WorkspaceEdit,
    apply_text_edits,
};
pub(crate) use refactor::{
    code_actions_of, document_symbols_of, locations_of, refactor_capabilities_of, text_edits_of,
    workspace_edit_of,
};
pub(crate) use signature::signatures_of;
pub use signature::{Signature, Signatures};
pub use snippet::{SNIPPET_VARIABLES, strip_snippet};
pub(crate) use sync::edit_between;
pub use sync::{ChangeKind, SaveOptions, TextSync};
pub use workspace_symbol::WorkspaceSymbolInfo;
pub(crate) use workspace_symbol::workspace_symbols_of;

use serde_json::Value;

/// What the server said it can do in its `initialize` answer. A feature it did not name is
/// never asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent LSP server capability booleans advertised in initialize"
)]
pub struct Capabilities {
    pub semantic: Option<crate::SemanticOptions>,
    pub hover: bool,
    pub definition: bool,
    pub workspace_symbol: bool,
    pub inlay_hint: bool,
    pub completion: Option<CompletionOptions>,
    pub signature_help: Option<SignatureOptions>,
    /// How open files are kept in step with the server.
    pub text_sync: TextSync,
    pub refactor: RefactorCapabilities,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletionOptions {
    /// Characters that open the list when typed (`.`, `:`, …).
    pub trigger_characters: Vec<String>,
    /// Whether the server fills in an item's details on `completionItem/resolve`.
    pub resolve: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignatureOptions {
    /// Characters that open signature help when typed (`(`, `,`, …).
    pub trigger_characters: Vec<String>,
    /// Characters that ask again while it is open.
    pub retrigger_characters: Vec<String>,
}

fn uint(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok()
}

fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|item| Some(item.as_str()?.to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

/// A provider named as `true` or as an options object.
fn provided(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(on)) => *on,
        Some(Value::Object(_)) => true,
        _ => false,
    }
}

/// The `capabilities` of an `initialize` answer.
pub(crate) fn capabilities_of(answer: &Value) -> Capabilities {
    let Some(capabilities) = answer.get("capabilities") else {
        return Capabilities::default();
    };
    Capabilities {
        semantic: capabilities
            .get("semanticTokensProvider")
            .and_then(crate::SemanticOptions::parse),
        hover: provided(capabilities.get("hoverProvider")),
        definition: provided(capabilities.get("definitionProvider")),
        workspace_symbol: provided(capabilities.get("workspaceSymbolProvider")),
        inlay_hint: provided(capabilities.get("inlayHintProvider")),
        completion: capabilities
            .get("completionProvider")
            .filter(|options| options.is_object())
            .map(|options| CompletionOptions {
                trigger_characters: strings(options.get("triggerCharacters")),
                resolve: options
                    .get("resolveProvider")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            }),
        signature_help: capabilities
            .get("signatureHelpProvider")
            .filter(|options| options.is_object())
            .map(|options| SignatureOptions {
                trigger_characters: strings(options.get("triggerCharacters")),
                retrigger_characters: strings(options.get("retriggerCharacters")),
            }),
        text_sync: sync::text_sync_of(capabilities.get("textDocumentSync")),
        refactor: refactor_capabilities_of(capabilities),
    }
}

#[cfg(test)]
mod tests;
