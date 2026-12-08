//! Tool lookup, schema validation, and `tools/call` dispatch (built-in + `plugin__<id>__<tool>`).

mod schemas;

use std::collections::HashSet;

use anyhow::{Result, bail};
use serde_json::{Map, Value, json};

pub use schemas::{TOOLS, ToolSpec, validate};

use crate::paths::check_relative;
use crate::plugin_tools::{DynamicToolSpec, split_mcp_plugin_tool};
use crate::rpc::RpcError;
use crate::search::Pages;
use crate::window::{
    Button, CallContext, CancelToken, ClientInfo, DISMISSED, DiagnosticsQuery, Edit, LspAction,
    LspQuery, Notice, SearchQuery, Window,
};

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
                "annotations": { "readOnlyHint": tool.read_only },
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

struct Args(Map<String, Value>);

impl Args {
    fn string(&self, key: &str) -> String {
        self.opt_string(key).unwrap_or_default()
    }

    fn opt_string(&self, key: &str) -> Option<String> {
        self.0.get(key).and_then(Value::as_str).map(str::to_owned)
    }

    fn flag(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    fn number(&self, key: &str) -> Option<usize> {
        self.0
            .get(key)
            .and_then(Value::as_u64)
            .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
    }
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
            run(window, pages, &context, &args)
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

fn text_content(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn json_content(value: &Value) -> Value {
    text_content(&value.to_string())
}

fn checked_path(args: &Args, key: &str) -> Result<String> {
    let path = args.string(key);
    check_relative(&path)?;
    Ok(path)
}

fn checked_opt_path(args: &Args, key: &str) -> Result<Option<String>> {
    match args.opt_string(key) {
        Some(p) => {
            check_relative(&p)?;
            Ok(Some(p))
        }
        None => Ok(None),
    }
}

fn run(
    window: &mut impl Window,
    pages: &mut Pages,
    call: &CallContext,
    map: &Map<String, Value>,
) -> Result<Vec<Value>> {
    let args = Args(map.clone());
    Ok(match call.tool {
        "read" => {
            let path = checked_path(&args, "path")?;
            let (line, limit) = (args.number("line"), args.number("limit"));
            let result = window.read(call, &path, line, limit)?;
            let start = line.unwrap_or(1);
            let count = result.text.split_inclusive('\n').count();
            let mut head = json!({
                "path": path, "line": start, "lines": count,
                "totalLines": result.total_lines, "unsaved": result.unsaved,
                "revision": result.revision,
            });
            if count > 0 && start.saturating_add(count) <= result.total_lines {
                head["nextLine"] = json!(start + count);
            }
            vec![json_content(&head), text_content(&result.text)]
        }
        "search" => {
            let query = SearchQuery {
                text: args.string("text"),
                path: checked_opt_path(&args, "path")?,
                regex: args.flag("regex"),
                whole_word: args.flag("wholeWord"),
                match_case: args.flag("matchCase"),
            };
            vec![json_content(&pages.page(
                window,
                call,
                query,
                args.number("offset"),
                args.number("limit"),
            )?)]
        }
        "edit" => {
            let path = checked_path(&args, "path")?;
            let edit = Edit {
                old_text: args.string("oldText"),
                new_text: args.string("newText"),
                expected_revision: args.opt_string("expectedRevision"),
            };
            vec![text_content(&done(
                "Edited",
                &path,
                &window.edit(call, &path, &edit)?,
            ))]
        }
        "write" => {
            let path = checked_path(&args, "path")?;
            let expected = args.opt_string("expectedRevision");
            vec![text_content(&done(
                "Wrote",
                &path,
                &window.write(call, &path, &args.string("content"), expected.as_deref())?,
            ))]
        }
        "context" => vec![json_content(&window.context(call)?)],
        "open" => {
            let path = checked_path(&args, "path")?;
            vec![text_content(&done(
                "Opened",
                &path,
                &window.open(call, &path, args.number("line"), args.flag("diff"))?,
            ))]
        }
        "notify" => {
            let notice = parse_notice(map)?;
            let button = match window.notify(call, &notice)? {
                None => DISMISSED.to_owned(),
                Some(id) if notice.buttons.iter().any(|b| b.id == id) => id,
                Some(id) => {
                    bail!("the window answered with `{id}`, which is not one of the buttons")
                }
            };
            vec![json_content(&json!({ "button": button }))]
        }
        "diagnostics" => {
            let query = DiagnosticsQuery {
                path: checked_opt_path(&args, "path")?,
                severity: args.opt_string("severity"),
                offset: args.number("offset").unwrap_or(0),
                limit: args.number("limit").unwrap_or(100).clamp(1, 500),
            };
            vec![json_content(&window.diagnostics(call, &query)?)]
        }
        "lsp" => {
            let query = parse_lsp_query(&args)?;
            vec![json_content(&window.lsp(call, &query)?)]
        }
        other => bail!("tool `{other}` has no handler"),
    })
}

fn parse_lsp_query(args: &Args) -> Result<LspQuery> {
    let action = match args.string("action").as_str() {
        "symbols" => LspAction::Symbols,
        "definition" => LspAction::Definition,
        "hover" => LspAction::Hover,
        other => bail!("unsupported `lsp` action `{other}`"),
    };
    let path = checked_opt_path(args, "path")?;
    let line = args.number("line");
    let column = args.number("column");
    if matches!(action, LspAction::Definition | LspAction::Hover)
        && (path.is_none() || line.is_none() || column.is_none())
    {
        bail!(
            "`lsp` action `{}` requires `path`, `line`, and `column`",
            args.string("action")
        );
    }
    Ok(LspQuery {
        action,
        query: args.opt_string("query"),
        path,
        line,
        column,
        limit: args.number("limit").unwrap_or(100).clamp(1, 500),
    })
}

fn done(verb: &str, path: &str, note: &str) -> String {
    if note.is_empty() {
        format!("{verb} {path}.")
    } else {
        format!("{verb} {path}. {note}")
    }
}

fn parse_notice(map: &Map<String, Value>) -> Result<Notice> {
    let args = Args(map.clone());
    let mut seen = HashSet::new();
    let mut buttons = Vec::new();
    for button in map
        .get("buttons")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let field = |key| {
            button
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let (id, label) = (field("id"), field("label"));
        if id == DISMISSED {
            bail!(
                "a button id must not be `{DISMISSED}`, which means the user closed the notification"
            );
        }
        if !seen.insert(id.clone()) {
            bail!("button id `{id}` is given twice");
        }
        buttons.push(Button { id, label });
    }
    Ok(Notice {
        title: args.string("title"),
        body: args.opt_string("body"),
        buttons,
    })
}
