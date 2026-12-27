//! The MCP handler: `tools/list` answers the composed listing and
//! `tools/call` runs the shared runtime. Validation, execution, response
//! shaping and error projection are the runtime's; this adapter only
//! carries requests in and results out.
use super::listing::Listing;
use super::progress::McpPeer;
use super::protocol::{
    LATEST_2025_VERSION, PROTOCOL_VERSION_META_KEY, ProgressToken, RpcError, SERVER_INFO_META_KEY,
    SUPPORTED_VERSIONS, Tool, V_2026_07_28,
};
use super::resources;
use super::warm::Warm;
use crate::cli::ToolPackage;
use octocode_contract_types::ErrorCode;
use octocode_native::runtime::error::McpResult;
use octocode_native::runtime::{Channel, RuntimeError, ToolRuntime};
use octocode_runtime_base::security::scrub_error_text;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio_util::sync::CancellationToken;

pub(super) struct Handler {
    runtime: Arc<ToolRuntime>,
    warm: Arc<Warm>,
    tools: Vec<Tool>,
    instructions: String,
    discovery: String,
    signatures: Option<Vec<Tool>>,
    capabilities: Value,
    server_info: Value,
    server_meta: Value,
    negotiated_version: Mutex<Option<String>>,
    next_request: AtomicU64,
}

impl Handler {
    pub(super) fn new(
        runtime: Arc<ToolRuntime>,
        warm: Arc<Warm>,
        listing: Listing,
        signatures: bool,
    ) -> Result<Self, String> {
        let instructions = listing.instructions;
        let discovery = listing.discovery;
        let tools = listing
            .tools
            .into_iter()
            .map(|tool| {
                serde_json::from_value::<Tool>(tool)
                    .map_err(|error| format!("Invalid tool definition: {error}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        // Server identity is interface-owned: the contract carries tool
        // guidance, not the server's name or title; the version carries the
        // contract's fingerprint as build metadata.
        // Tools never change while connected: advertise `listChanged: false`.
        let capabilities = json!({
            "tools": { "listChanged": false },
            "resources": {},
        });
        let server_info = json!({
            "name": "octocode-mcp",
            "title": "Octocode MCP",
            "version": crate::cli::build_version(),
        });
        let server_meta = json!({
            SERVER_INFO_META_KEY: server_info,
        });
        Ok(Self {
            runtime,
            warm,
            signatures: signatures.then(|| tools.iter().map(super::signatures::project).collect()),
            tools,
            instructions,
            discovery,
            capabilities,
            server_info,
            server_meta,
            negotiated_version: Mutex::new(None),
            next_request: AtomicU64::new(1),
        })
    }

    /// Handle one JSON-RPC 2.0 request and return its `result` value or an [`RpcError`].
    pub(super) async fn handle_request(
        &self,
        method: &str,
        params: Value,
        peer: &McpPeer,
        cancelled: CancellationToken,
    ) -> Result<Value, RpcError> {
        let meta_version = params
            .get("_meta")
            .and_then(|meta| meta.get(PROTOCOL_VERSION_META_KEY))
            .and_then(Value::as_str);
        let with_meta = match meta_version {
            Some(version) => uses_response_meta(version),
            None => self
                .negotiated_version
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_deref()
                .is_some_and(uses_response_meta),
        };

        match method {
            "initialize" => {
                let Some(requested) = params.get("protocolVersion").and_then(Value::as_str) else {
                    return Err(RpcError::invalid_params(
                        "Missing or invalid protocolVersion",
                    ));
                };
                let negotiated = if SUPPORTED_VERSIONS.contains(&requested) {
                    requested
                } else {
                    LATEST_2025_VERSION
                };
                *self
                    .negotiated_version
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(negotiated.to_owned());
                let init_meta =
                    meta_version.map_or_else(|| uses_response_meta(negotiated), uses_response_meta);
                let result = json!({
                    "protocolVersion": negotiated,
                    "capabilities": self.capabilities,
                    "serverInfo": self.server_info,
                    "instructions": self.discovery,
                });
                Ok(self.attach_meta(result, init_meta, false))
            }
            "server/discover" => Ok(json!({
                "supportedVersions": SUPPORTED_VERSIONS,
                "capabilities": self.capabilities,
                "instructions": self.discovery,
                "_meta": self.server_meta,
            })),
            "ping" => Ok(self.attach_meta(json!({}), with_meta, false)),
            "tools/list" => {
                ensure_no_cursor(&params)?;
                let tools = self.signatures.as_ref().unwrap_or(&self.tools);
                Ok(self.attach_meta(json!({ "tools": tools }), with_meta, true))
            }
            "resources/list" => {
                ensure_no_cursor(&params)?;
                let tools = self.tools.iter().map(|tool| tool.name.as_str());
                Ok(self.attach_meta(
                    json!({ "resources": resources::list(tools) }),
                    with_meta,
                    true,
                ))
            }
            "resources/templates/list" => {
                ensure_no_cursor(&params)?;
                let tools = self.tools.iter().map(|tool| tool.name.as_str());
                Ok(self.attach_meta(
                    json!({ "resourceTemplates": resources::templates(tools) }),
                    with_meta,
                    true,
                ))
            }
            "resources/read" => {
                let Some(uri) = params.get("uri").and_then(Value::as_str) else {
                    return Err(RpcError::invalid_params("Missing uri"));
                };
                let Some(contents) = resources::read(uri, &self.tools, &self.instructions) else {
                    return Err(RpcError::resource_not_found(format!(
                        "Resource {uri} not found"
                    )));
                };
                Ok(self.attach_meta(json!({ "contents": [contents] }), with_meta, false))
            }
            "tools/call" => self.call_tool(params, peer, cancelled, with_meta).await,
            other => Err(RpcError::method_not_found(other)),
        }
    }

    async fn call_tool(
        &self,
        params: Value,
        peer: &McpPeer,
        cancelled: CancellationToken,
        with_meta: bool,
    ) -> Result<Value, RpcError> {
        let bad_call = || {
            RpcError::invalid_params(
                "tools/call takes a tool name and an arguments object: send \"arguments\":{\"queries\":[...]}",
            )
        };
        let Value::Object(mut obj) = params else {
            return Err(bad_call());
        };
        let Some(Value::String(name)) = obj.remove("name") else {
            return Err(bad_call());
        };
        let input = obj.remove("arguments").unwrap_or_default();
        if !input.is_null() && !input.is_object() {
            return Err(bad_call());
        }
        // A name no tool bears is a protocol error. A tool the server knows
        // but does not list (gated by a setting or a tool list) goes to the
        // runtime's admission, which refuses it with an error naming the
        // setting to change: "not found" would read as a connection fault.
        if !ToolPackage::Research.owns(&name) {
            return Err(RpcError::invalid_params(format!("Tool {name} not found")));
        }
        // A request that names a progress token is told its call's progress.
        let token = obj
            .get_mut("_meta")
            .and_then(|meta| meta.get_mut("progressToken"))
            .and_then(|raw| serde_json::from_value::<ProgressToken>(raw.take()).ok());
        drop(obj);
        let reply = super::progress::relayed(token, peer, self.run(&name, input, cancelled))
            .await
            .map_err(|error| protocol_error(&name, &error))?;
        Ok(self.attach_meta(tool_result(reply), with_meta, true))
    }

    /// Attach 2026-07-28 response metadata (and `"resultType": "complete"` where
    /// applicable) to a JSON result object.
    fn attach_meta(&self, mut result: Value, with_meta: bool, complete: bool) -> Value {
        if with_meta && let Some(obj) = result.as_object_mut() {
            if complete {
                obj.insert("resultType".into(), Value::String("complete".into()));
            }
            obj.insert("_meta".into(), self.server_meta.clone());
        }
        result
    }

    /// Run one call to completion: on the warm server when it runs there,
    /// else in this process. A cancelled call is cancelled where it runs,
    /// which unwinds its work. Both paths use [`super::reply::reply`].
    async fn run(
        &self,
        tool: &str,
        input: Value,
        cancelled: CancellationToken,
    ) -> Result<McpResult, RuntimeError> {
        if let Some(served) = self.warm.call(tool, &input, &cancelled).await {
            return served;
        }
        // Served here, not by the warm server: what the call grows this
        // process by and frees goes back to the system after it.
        let call = octocode_engine::memory::CALLS.start();
        let request = format!("mcp-{}", self.next_request.fetch_add(1, Ordering::Relaxed));
        let admission = self.runtime.admit_with(request.clone(), None);
        let query = crate::cli::lean::projection_query(tool, &input);
        let result = match admission {
            Ok(admission) => {
                let execution =
                    self.runtime
                        .execute(admission, tool.to_owned(), input, Channel::Mcp);
                tokio::pin!(execution);
                tokio::select! {
                    result = &mut execution => result,
                    () = cancelled.cancelled() => {
                        self.runtime.requests.cancel(&request);
                        execution.await
                    }
                }
            }
            Err(error) => Err(error),
        };
        let tool = tool.to_owned();
        let reply = super::reply::off_reactor(move || super::reply::reply(&tool, result, &query))
            .await
            .unwrap_or_else(|| Err(RuntimeError::cancelled()));
        // The last running call that grew the process releases, after its
        // reply is built and without delaying it.
        if call.ended() {
            drop(tokio::task::spawn_blocking(
                octocode_engine::memory::release_freed_memory,
            ));
        }
        reply
    }
}

pub(super) fn tool_result(McpResult { text, is_error }: McpResult) -> Value {
    let mut result = json!({
        "content": [{ "type": "text" }],
        "isError": is_error,
    });
    result["content"][0]["text"] = Value::String(text);
    result
}

/// A cancelled request or a closing runtime is the only call that fails as
/// a protocol error; its message is scrubbed like every other.
fn protocol_error(tool: &str, error: &RuntimeError) -> RpcError {
    let message = if error.code == ErrorCode::Cancelled {
        "Request cancelled".to_owned()
    } else {
        format!(
            "Tool {tool} failed to execute: {}",
            scrub_error_text(&error.message)
        )
    };
    RpcError::internal_error(message)
}

/// Whether `version` is a dated MCP protocol version (`YYYY-...`) at or after
/// `2026-07-28`; `"draft-*"` strings start with letters and never match.
pub(super) fn uses_response_meta(version: &str) -> bool {
    version
        .as_bytes()
        .get(..4)
        .is_some_and(|year| year.iter().all(u8::is_ascii_digit))
        && version >= V_2026_07_28
}

fn ensure_no_cursor(params: &Value) -> Result<(), RpcError> {
    match params.get("cursor") {
        None | Some(Value::Null) => Ok(()),
        Some(Value::String(cursor)) if cursor.is_empty() => Ok(()),
        Some(Value::String(_)) => Err(RpcError::invalid_params("Unknown cursor")),
        Some(_) => Err(RpcError::invalid_params("Invalid cursor")),
    }
}
