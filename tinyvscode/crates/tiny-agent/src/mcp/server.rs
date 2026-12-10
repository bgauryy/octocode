//! Shared MCP method dispatch for the proxy and the live workspace connection.
use std::io::{self, BufRead, BufReader, Read, Write};

use serde_json::{Map, Value, json};

use crate::plugin_tools::DynamicToolSpec;
use crate::rpc::{self, Incoming, METHOD_NOT_FOUND, RpcError};
use crate::search::Pages;
use crate::tools;
use crate::window::{CancelToken, ClientInfo, Window};

use super::version;

/// Versions supported by the legacy initialize handshake, newest first.
pub const SUPPORTED_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub const MODERN_VERSION: &str = "2026-07-28";

/// The server's name in `initialize`.
pub const SERVER_NAME: &str = "tinyeditor";

/// Private window-socket method for host consent dialogs (`--agent-mcp`, `--workspace-skills`).
/// Never advertised or reachable via `tools/call`.
pub const SYSTEM_NOTIFY_METHOD: &str = "_tinyeditor/notify";

const INSTRUCTIONS: &str = "Root-relative paths, 1-based lines. Start with `context`; use `lsp` for symbols/navigation/refactoring previews and `diagnostics` before a build. Use `read`/`search`/`edit`/`write` (`expectedRevision` from `read`) for live unsaved tabs, `open` for files/diffs, and `a2a` to coordinate peers/tasks.";

/// The version to answer with: the client's when supported, else the newest supported.
pub fn negotiate(requested: Option<&str>) -> &'static str {
    SUPPORTED_VERSIONS
        .iter()
        .copied()
        .find(|v| Some(*v) == requested)
        .unwrap_or(SUPPORTED_VERSIONS[0])
}

/// What to do with one incoming message.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// Send this message.
    Reply(Value),
    /// Send nothing (a notification, or a response to nothing this side asked).
    Silent,
    /// Run or forward this `tools/call`; `params` is the request's params object.
    Call {
        id: Value,
        params: Map<String, Value>,
    },
}

/// Answers every method except `tools/call` (built-in tools only).
pub fn answer_common(message: Incoming) -> Step {
    answer_common_with(message, &[], &[])
}

/// Answers every method except `tools/call`, merging `extra` dynamic plugin tools and the
/// `offered` host-dependent built-ins into `tools/list`.
pub fn answer_common_with(message: Incoming, extra: &[DynamicToolSpec], offered: &[&str]) -> Step {
    let (id, method, params) = match message {
        Incoming::Request { id, method, params } => (id, method, params),
        Incoming::Notification { .. } | Incoming::Response(_) => return Step::Silent,
        Incoming::Invalid { id, error } => return Step::Reply(rpc::error_response(id, &error)),
    };
    let params = match rpc::params_object(params.as_ref()) {
        Ok(params) => params,
        Err(error) => return Step::Reply(rpc::error_response(id, &error)),
    };
    let modern = match version::mode(&id, &method, &params) {
        Ok(mode) => mode,
        Err(response) => return Step::Reply(response),
    };
    let result = match method.as_str() {
        "server/discover" => Ok(json!({
            "supportedVersions":version::versions(), "capabilities":{"tools":{"listChanged":false}},
            "_meta":{"io.modelcontextprotocol/serverInfo":{"name":SERVER_NAME,"version":env!("CARGO_PKG_VERSION")}},
            "instructions":INSTRUCTIONS
        })),
        "initialize" => initialize(&params),
        "ping" | "logging/setLevel" => Ok(json!({})),
        "resources/list" => Ok(json!({ "resources": [] })),
        "resources/templates/list" => Ok(json!({ "resourceTemplates": [] })),
        "prompts/list" => Ok(json!({ "prompts": [] })),
        "completion/complete" => Ok(json!({ "completion": { "values": [], "hasMore": false } })),
        "tools/list" => Ok(tools::list_result_with(extra, offered)),
        "tools/call" => return Step::Call { id, params },
        other => Err(RpcError::new(
            METHOD_NOT_FOUND,
            format!("method not found: {other}"),
        )),
    };
    Step::Reply(match result {
        Ok(mut result) => {
            if modern {
                result["resultType"] = json!("complete");
                if matches!(method.as_str(), "tools/list" | "server/discover") {
                    // The live window owns its plugin list and authorization can change between calls.
                    result["cacheScope"] = json!("private");
                    result["ttlMs"] = json!(0);
                }
            }
            rpc::response(id, result)
        }
        Err(error) => rpc::error_response(id, &error),
    })
}

fn initialize(params: &Map<String, Value>) -> Result<Value, RpcError> {
    let requested = match params.get("protocolVersion") {
        None => None,
        Some(Value::String(version)) => Some(version.as_str()),
        Some(_) => {
            return Err(RpcError::invalid_params(
                "`protocolVersion` must be a string",
            ));
        }
    };
    Ok(json!({
        "protocolVersion": negotiate(requested),
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    }))
}

/// The client named by an `initialize` message (`params.clientInfo`), if `message` is one.
/// `Some(None)` for an `initialize` that names none; `None` for any other message.
pub fn initialize_client(message: &Incoming) -> Option<Option<ClientInfo>> {
    match message {
        Incoming::Request { method, params, .. } if method == "initialize" => Some(
            params
                .as_ref()
                .and_then(|p| p.get("clientInfo"))
                .and_then(ClientInfo::from_value),
        ),
        _ => None,
    }
}

/// The state of one connection: its kept search result, and the client of an `initialize` sent
/// on it directly (through the proxy, the client comes with each call instead).
#[derive(Debug, Default)]
pub struct Session {
    pages: Pages,
    client: Option<ClientInfo>,
}

impl Session {
    /// The reply to one line, if any.
    pub fn answer(&mut self, line: &str, window: &mut impl Window) -> Option<Value> {
        self.answer_cancellable(line, window, CancelToken::new())
    }

    /// The reply to one line with an explicit [`CancelToken`] for `tools/call`.
    pub fn answer_cancellable(
        &mut self,
        line: &str,
        window: &mut impl Window,
        cancel: CancelToken,
    ) -> Option<Value> {
        let message = rpc::parse(line);
        if let Incoming::Request { id, method, params } = &message
            && method == SYSTEM_NOTIFY_METHOD
        {
            let map = match rpc::params_object(params.as_ref()) {
                Ok(map) => map,
                Err(error) => return Some(rpc::error_response(id.clone(), &error)),
            };
            return Some(
                match tools::system_notify(window, &map, self.client.as_ref(), cancel) {
                    Ok(result) => rpc::response(id.clone(), result),
                    Err(error) => rpc::error_response(id.clone(), &error),
                },
            );
        }
        if let Some(client) = initialize_client(&message) {
            self.client = client;
        }
        let dynamic = window.plugin_tools();
        match answer_common_with(message, &dynamic, &tools::offered(window)) {
            Step::Reply(reply) => Some(reply),
            Step::Silent => None,
            Step::Call { id, params } => Some(
                match tools::call_cancellable(
                    window,
                    &mut self.pages,
                    &params,
                    self.client.as_ref(),
                    cancel,
                ) {
                    Ok(result) => rpc::response(id, result),
                    Err(error) => rpc::error_response(id, &error),
                },
            ),
        }
    }

    /// Answers every line of `reader` on `writer` until the end of the input.
    pub fn serve(
        &mut self,
        reader: &mut impl BufRead,
        writer: &mut impl Write,
        window: &mut impl Window,
    ) -> io::Result<()> {
        while let Some(line) = rpc::read_line(reader)? {
            if let Some(reply) = self.answer(&line, window) {
                rpc::write_message(writer, &reply)?;
            }
        }
        Ok(())
    }
}

/// Extracts the target request ID from an MCP `notifications/cancelled` (`params.requestId`)
/// or JSON-RPC `$/cancelRequest` (`params.id`) notification. Returns `Some(None)` when the
/// notification cancels the active call without naming a `requestId`.
pub fn cancel_request_id(line: &str) -> Option<Option<Value>> {
    let Incoming::Notification { method, params } = rpc::parse(line) else {
        return None;
    };
    match method.as_str() {
        "notifications/cancelled" => {
            let id = params
                .as_ref()
                .and_then(|p| p.get("requestId"))
                .filter(|v| !v.is_null())
                .cloned();
            Some(id)
        }
        "$/cancelRequest" => {
            let id = params
                .as_ref()
                .and_then(|p| p.get("id"))
                .filter(|v| !v.is_null())
                .cloned();
            Some(id)
        }
        _ => None,
    }
}

/// Matches JSON-RPC request IDs across exact JSON values or stringified integer equivalents.
pub fn request_ids_match(a: &Value, b: &Value) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (Value::Number(n), Value::String(s)) | (Value::String(s), Value::Number(n)) => {
            n.to_string() == *s
        }
        _ => false,
    }
}

/// The window side of one accepted generic stream: answers until the peer closes it.
pub fn serve_connection<S: Read + Write>(stream: S, window: &mut impl Window) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut session = Session::default();
    while let Some(line) = rpc::read_line(&mut reader)? {
        if let Some(reply) = session.answer(&line, window) {
            rpc::write_message(reader.get_mut(), &reply)?;
        }
    }
    Ok(())
}
