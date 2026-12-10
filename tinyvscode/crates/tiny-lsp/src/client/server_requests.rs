//! `initialize` payload construction and answers to the requests a server sends the editor.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::uri;

/// JSON-RPC's error code for a method the receiver does not handle.
pub(super) const METHOD_NOT_FOUND: i64 = -32601;
/// Why the editor refuses an edit or a document a server asks it to apply or show.
pub(super) const UNSUPPORTED_REQUEST: &str =
    "the editor applies no changes a language server asks for";

pub(super) const VSCODE_WEB_SERVERS: [&str; 3] = [
    "vscode-html-language-server",
    "vscode-css-language-server",
    "vscode-json-language-server",
];

fn needs_snippet_for_completion(program: &Path) -> bool {
    program
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| VSCODE_WEB_SERVERS.contains(&s))
}

pub(super) fn build_initialize_params(
    program: &Path,
    root: &Path,
    workspace_folders: &[(PathBuf, String)],
) -> (Vec<Value>, Value) {
    let root_uri = uri(root);
    let name = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folders_json: Vec<Value> = if workspace_folders.is_empty() {
        vec![json!({ "uri": root_uri, "name": name })]
    } else {
        workspace_folders
            .iter()
            .map(|(p, n)| json!({ "uri": uri(p), "name": n }))
            .collect()
    };
    let formats = json!(["markdown", "plaintext"]);
    let snippet_support = needs_snippet_for_completion(program);
    let params = json!({
        "processId": std::process::id(),
        "rootUri": root_uri,
        "workspaceFolders": folders_json,
        "capabilities": {
            "general": {"positionEncodings": ["utf-16"]},
            "window": {"workDoneProgress": true, "showDocument": {"support": true}},
            "workspace": {
                "workspaceFolders": true,
                "workspaceEdit": { "documentChanges": true },
                "symbol": {},
                "inlayHint": { "refreshSupport": true },
                "semanticTokens": {"refreshSupport": true}
            },
            "textDocument": {
                "publishDiagnostics": {},
                "semanticTokens": {
                    "requests": {"range": true, "full": true},
                    "tokenTypes": ["namespace", "type", "class", "enum", "interface", "struct", "typeParameter", "parameter", "variable", "property", "enumMember", "event", "function", "method", "macro", "keyword", "modifier", "comment", "string", "number", "regexp", "operator", "decorator"],
                    "tokenModifiers": [], "formats": ["relative"],
                    "overlappingTokenSupport": false, "multilineTokenSupport": false
                },
                "declaration": {},
                "definition": {},
                "typeDefinition": {},
                "implementation": {},
                "inlayHint": {},
                "references": {},
                "rename": { "prepareSupport": true },
                "codeAction": {},
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                "synchronization": { "didSave": true },
                "hover": { "contentFormat": formats },
                "completion": {
                    "completionItem": {
                        "snippetSupport": snippet_support,
                        "documentationFormat": formats,
                        "resolveSupport": {
                            "properties": ["documentation", "detail", "additionalTextEdits"]
                        }
                    },
                    "contextSupport": true
                },
                "signatureHelp": {
                    "signatureInformation": {
                        "documentationFormat": formats,
                        "parameterInformation": { "labelOffsetSupport": true },
                        "activeParameterSupport": true
                    },
                    "contextSupport": true
                }
            }
        }
    });
    (folders_json, params)
}

/// The answer to a request the server sent, in the shape its method's result takes.
///
/// The client advertises none of the capabilities that make a server ask (configuration,
/// progress, dynamic registration, edits), but servers ask some anyway (rust-analyzer sends
/// `workspace/diagnostic/refresh`). Each gets the "nothing" its method allows: no settings
/// (one `null` per item, so the server keeps its defaults), no action, no applied edit. Any
/// other method is refused with `MethodNotFound`, as JSON-RPC says, rather than a `null` the
/// server may not expect.
pub(super) fn reply_to(
    id: &Value,
    method: &str,
    params: Option<&Value>,
    workspace_folders: &[Value],
) -> Value {
    let result = match method {
        "workspace/configuration" => {
            let items = params
                .and_then(|params| params.get("items"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Value::Array(vec![Value::Null; items])
        }
        "workspace/workspaceFolders" => Value::Array(workspace_folders.to_vec()),
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability"
        | "window/showMessageRequest"
        | "workspace/codeLens/refresh"
        | "workspace/diagnostic/refresh"
        | "workspace/foldingRange/refresh"
        | "workspace/inlayHint/refresh"
        | "workspace/inlineValue/refresh"
        | "workspace/semanticTokens/refresh" => Value::Null,
        "workspace/applyEdit" => json!({ "applied": false, "failureReason": UNSUPPORTED_REQUEST }),
        "window/showDocument" => json!({ "success": false }),
        _ => {
            return json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": METHOD_NOT_FOUND, "message": format!("{method} is not supported") }
            });
        }
    };
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}
