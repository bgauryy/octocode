//! Tool lookup, schema validation, and `tools/call` dispatch (built-in + `plugin__<id>__<tool>`).

mod debug_schema;
mod dispatch;
mod ocr;
mod schemas;
mod validate;

use serde_json::{Map, Value, json};

pub(crate) use dispatch::parse_ask_prompt;
pub use ocr::OCR_SOURCE;
pub use schemas::{TOOLS, ToolSpec};
pub use validate::validate;

use crate::plugin_tools::{DynamicToolSpec, split_mcp_plugin_tool};
use crate::rpc::RpcError;
use crate::search::Pages;
use crate::window::{CallContext, CancelToken, ClientInfo, Window};

/// Resolved target of a validated `tools/call`.
#[derive(Debug, Clone)]
pub enum CheckedTarget {
    Builtin(&'static ToolSpec),
    Plugin(DynamicToolSpec),
}

/// Built-in tool named `name`.
pub fn find(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// The `host_offered` built-ins `window` offers, in [`TOOLS`] order.
pub fn offered(window: &impl Window) -> Vec<&'static str> {
    TOOLS
        .iter()
        .filter(|tool| tool.host_offered && window.offers(tool.name))
        .map(|tool| tool.name)
        .collect()
}

fn listed(tool: &ToolSpec, offered: &[&str]) -> bool {
    !tool.host_offered || offered.contains(&tool.name)
}

/// `tools/list` result merging built-in [`TOOLS`] (a `host_offered` one only when in `offered`)
/// and dynamic `plugin__<id>__<tool>` entries.
pub fn list_result_with(extra: &[DynamicToolSpec], offered: &[&str]) -> Value {
    let mut tools: Vec<Value> = TOOLS
        .iter()
        .filter(|tool| listed(tool, offered))
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "readOnlyHint": tool.read_only,
                    "destructiveHint": tool.destructive,
                    "idempotentHint": tool.idempotent,
                    "openWorldHint": tool.open_world,
                },
            })
        })
        .collect();
    for dyn_tool in extra {
        if find(&dyn_tool.mcp_name()).is_none()
            && split_mcp_plugin_tool(&dyn_tool.mcp_name()).is_some()
        {
            tools.push(dyn_tool.to_mcp_entry());
        }
    }
    json!({ "tools": tools })
}

/// Runs one `tools/call` against `window` (built-in or `plugin__<id>__<tool>`).
pub fn call(
    window: &mut impl Window,
    pages: &mut Pages,
    params: &Map<String, Value>,
    session_client: Option<&ClientInfo>,
) -> Result<Value, RpcError> {
    call_cancellable(window, pages, params, session_client, CancelToken::new())
}

/// Runs one `tools/call` against `window` with an explicit [`CancelToken`].
pub fn call_cancellable(
    window: &mut impl Window,
    pages: &mut Pages,
    params: &Map<String, Value>,
    session_client: Option<&ClientInfo>,
    cancel: CancelToken,
) -> Result<Value, RpcError> {
    let dynamic = window.plugin_tools();
    let (target, args) = check_call_any(params, &dynamic)?;
    if let CheckedTarget::Builtin(spec) = &target
        && spec.host_offered
        && !window.offers(spec.name)
    {
        return Err(unknown_tool(spec.name, &dynamic, &offered(window)));
    }
    let client = match params.get("_meta") {
        Some(meta)
            if meta
                .get("io.modelcontextprotocol/protocolVersion")
                .is_some() =>
        {
            meta.get("io.modelcontextprotocol/clientInfo")
                .and_then(ClientInfo::from_value)
        }
        _ => ClientInfo::from_call_meta(params).or_else(|| session_client.cloned()),
    };

    let outcome = match target {
        CheckedTarget::Builtin(spec) => {
            let context = CallContext {
                tool: spec.name,
                client,
                cancel,
            };
            dispatch::run(window, pages, &context, &args)
        }
        CheckedTarget::Plugin(dyn_spec) => {
            let context = CallContext {
                tool: "plugin_tool",
                client,
                cancel,
            };
            window
                .plugin_tool(&context, &dyn_spec.plugin_id, &dyn_spec.tool_name, &args)
                .map(|val| match val {
                    Value::String(s) => vec![text_content(&s)],
                    other => vec![json_content(&other)],
                })
        }
    };
    let modern = crate::mcp::version::mode(&Value::Null, "tools/call", params).unwrap_or(false);
    let mut reply = match outcome {
        Ok(content) => json!({ "content": content, "isError": false }),
        Err(err) => error_result(&format!("{err:#}")),
    };
    if modern {
        reply["resultType"] = json!("complete");
    }
    Ok(reply)
}

/// Checks a `tools/call` against built-in [`TOOLS`] and dynamic `extra` plugin tools.
pub fn check_call_any(
    params: &Map<String, Value>,
    extra: &[DynamicToolSpec],
) -> Result<(CheckedTarget, Map<String, Value>), RpcError> {
    let name = match params.get("name") {
        Some(Value::String(name)) => name.as_str(),
        Some(_) => return Err(RpcError::invalid_params("`name` must be a string")),
        None => return Err(RpcError::invalid_params("tools/call needs `name`")),
    };
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(arguments) => arguments.clone(),
    };
    if let Some(spec) = find(name) {
        validate(&(spec.schema)(), &arguments, "arguments")
            .map_err(|msg| RpcError::invalid_params(format!("{}: {msg}", spec.name)))?;
        let Value::Object(map) = arguments else {
            return Err(RpcError::invalid_params("arguments must be an object"));
        };
        return Ok((CheckedTarget::Builtin(spec), map));
    }
    if split_mcp_plugin_tool(name).is_some()
        && let Some(dyn_spec) = extra.iter().find(|d| d.mcp_name() == name)
    {
        validate(&dyn_spec.input_schema, &arguments, "arguments")
            .map_err(|msg| RpcError::invalid_params(format!("{name}: {msg}")))?;
        let Value::Object(map) = arguments else {
            return Err(RpcError::invalid_params("arguments must be an object"));
        };
        return Ok((CheckedTarget::Plugin(dyn_spec.clone()), map));
    }

    Err(unknown_tool(name, extra, &[]))
}

fn unknown_tool(name: &str, extra: &[DynamicToolSpec], offered: &[&str]) -> RpcError {
    let mut known: Vec<String> = TOOLS
        .iter()
        .filter(|tool| listed(tool, offered))
        .map(|tool| tool.name.to_owned())
        .collect();
    for d in extra {
        known.push(d.mcp_name());
    }
    RpcError::invalid_params(format!(
        "unknown tool `{name}`; tools: {}",
        known.join(", ")
    ))
}

/// Runs an internal system-only `_tinyeditor/notify` modal prompt on the editor window socket.
/// Never exposed in `tools/list` or `tools/call`.
pub fn system_notify(
    window: &mut impl Window,
    params: &Map<String, Value>,
    session_client: Option<&ClientInfo>,
    cancel: CancelToken,
) -> Result<Value, RpcError> {
    let val = Value::Object(params.clone());
    validate(&schemas::system_notify_schema(), &val, "params")
        .map_err(|msg| RpcError::invalid_params(format!("_tinyeditor/notify: {msg}")))?;
    let call_ctx = CallContext {
        tool: "notify",
        client: ClientInfo::from_call_meta(params).or_else(|| session_client.cloned()),
        cancel,
    };
    let reply = match dispatch::run_notify(window, &call_ctx, params) {
        Ok(items) => json!({ "content": items, "isError": false }),
        Err(err) => error_result(&format!("{err:#}")),
    };
    Ok(reply)
}

/// A tool result with `isError: true` and one text.
pub fn error_result(text: &str) -> Value {
    json!({ "content": [text_content(text)], "isError": true })
}

pub(super) fn text_content(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

pub(super) fn json_content(value: &Value) -> Value {
    text_content(&value.to_string())
}
