//! Tool lookup, schema validation, and `tools/call` dispatch (built-in + `plugin__<id>__<tool>`).

mod dispatch;
mod schemas;

use serde_json::{Map, Value, json};

pub use schemas::{TOOLS, ToolSpec, validate};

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

/// `tools/list` result with built-in tools only.
pub fn list_result() -> Value {
    list_result_with(&[])
}

/// `tools/list` result merging built-in [`TOOLS`] and dynamic `plugin__<id>__<tool>` entries.
pub fn list_result_with(extra: &[DynamicToolSpec]) -> Value {
    let mut tools: Vec<Value> = TOOLS
        .iter()
        .map(|tool| {
            json!({
                "name": tool.name,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "readOnlyHint": tool.read_only,
                    "destructiveHint": tool.destructive,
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
    let client = ClientInfo::from_call_meta(params).or_else(|| session_client.cloned());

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
    Ok(match outcome {
        Ok(content) => json!({ "content": content, "isError": false }),
        Err(err) => error_result(&format!("{err:#}")),
    })
}

/// Checks a built-in `tools/call` against [`TOOLS`].
pub fn check_call(
    params: &Map<String, Value>,
) -> Result<(&'static ToolSpec, Map<String, Value>), RpcError> {
    match check_call_any(params, &[])? {
        (CheckedTarget::Builtin(spec), args) => Ok((spec, args)),
        (CheckedTarget::Plugin(d), _) => Err(RpcError::invalid_params(format!(
            "unexpected plugin tool `{}`",
            d.mcp_name()
        ))),
    }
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

    let mut known: Vec<String> = TOOLS.iter().map(|tool| tool.name.to_owned()).collect();
    for d in extra {
        known.push(d.mcp_name());
    }
    Err(RpcError::invalid_params(format!(
        "unknown tool `{name}`; tools: {}",
        known.join(", ")
    )))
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
