//! Answers to the requests a server sends the editor.

use serde_json::{Value, json};

/// JSON-RPC's error code for a method the receiver does not handle.
pub(super) const METHOD_NOT_FOUND: i64 = -32601;
/// Why the editor refuses an edit or a document a server asks it to apply or show.
pub(super) const UNSUPPORTED_REQUEST: &str =
    "the editor applies no changes a language server asks for";

/// The answer to a request the server sent, in the shape its method's result takes.
///
/// The client advertises none of the capabilities that make a server ask (configuration,
/// progress, dynamic registration, edits), but servers ask some anyway (rust-analyzer sends
/// `workspace/diagnostic/refresh`). Each gets the "nothing" its method allows: no settings
/// (one `null` per item, so the server keeps its defaults), no action, no applied edit. Any
/// other method is refused with `MethodNotFound`, as JSON-RPC says, rather than a `null` the
/// server may not expect.
pub(super) fn reply_to(id: &Value, method: &str, params: Option<&Value>) -> Value {
    let result = match method {
        "workspace/configuration" => {
            let items = params
                .and_then(|params| params.get("items"))
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            Value::Array(vec![Value::Null; items])
        }
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability"
        | "window/showMessageRequest"
        | "workspace/workspaceFolders"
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
