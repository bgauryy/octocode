//! The public MCP tool names and input contracts. Only these operations reach ACP.
use serde_json::{Map, Value, json};

use crate::rpc::RpcError;

const INSTRUCTIONS: &str = "Create, load, or fork a session before `agent_prompt` (only `agent_prompt` runs inference; mutations need consent). Coordinate peers and DAG via `agent_a2a`/`agent_tasks`; brief subagents with explicit `plan`, `goals`, measurable `kpis`, and `path:line`/doc `references`.";

pub(super) enum Command {
    Profile,
    New,
    Fork(String),
    List,
    Load(String),
    Models(String),
    Compact { session: String, summary: String },
    Permissions { session: String, payload: Value },
    Tasks(Value),
    A2A(Value),
    SetModel { session: String, model: String },
    TranscriptPage(String),
    Prompt { session: String, blocks: Vec<Value> },
    Cancel(String),
}

impl Command {
    pub(super) fn parse(p: &Map<String, Value>) -> Result<Self, RpcError> {
        let name = p
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::invalid_params("Expected a tool name"))?;
        let empty = Map::new();
        let args = match p.get("arguments") {
            None => &empty,
            Some(Value::Object(args)) => args,
            Some(_) => return Err(RpcError::invalid_params("Expected arguments object")),
        };
        let text = |field| {
            args.get(field)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| RpcError::invalid_params(format!("Expected nonempty {field}")))
        };
        let (command, fields): (_, &[_]) = match name {
            "agent_profile" => (Self::Profile, &[]),
            "agent_session_new" => (Self::New, &[]),
            "agent_session_fork" => (Self::Fork(text("sessionId")?), &["sessionId"]),
            "agent_session_list" => (Self::List, &[]),
            "agent_session_load" => (Self::Load(text("sessionId")?), &["sessionId"]),
            "agent_session_compact" => (
                Self::Compact {
                    session: text("sessionId")?,
                    summary: text("summary")?,
                },
                &["sessionId", "summary"],
            ),
            "agent_session_permissions" => {
                let session = text("sessionId")?;
                let mut payload = json!({
                    "action": args.get("action").and_then(Value::as_str).unwrap_or("get")
                });
                if let Some(mode) = args.get("mode") {
                    let s = mode
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| RpcError::invalid_params("Expected text `mode`"))?;
                    payload["mode"] = json!(s);
                }
                if let Some(glob) = args.get("glob") {
                    let s = glob
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| RpcError::invalid_params("Expected text `glob`"))?;
                    payload["glob"] = json!(s);
                }
                (
                    Self::Permissions { session, payload },
                    &["sessionId", "action", "mode", "glob"],
                )
            }
            "agent_session_models" => (Self::Models(text("sessionId")?), &["sessionId"]),
            "agent_session_set_model" => (
                Self::SetModel {
                    session: text("sessionId")?,
                    model: text("model")?,
                },
                &["sessionId", "model"],
            ),
            "agent_transcript_page" => (Self::TranscriptPage(text("cursor")?), &["cursor"]),
            "agent_tasks" => (
                Self::Tasks(Value::Object(args.clone())),
                &[
                    "action", "tasks", "taskId", "status", "owner", "path", "summary",
                ],
            ),
            "agent_a2a" => {
                crate::tools::validate(
                    &crate::a2a::peer_schema(),
                    &Value::Object(args.clone()),
                    "arguments",
                )
                .map_err(RpcError::invalid_params)?;
                return Ok(Self::A2A(Value::Object(args.clone())));
            }
            "agent_prompt" => (
                parse_prompt_cmd(args, text("sessionId")?, text("text")?)?,
                &["sessionId", "text", "images"],
            ),
            "agent_cancel" => (Self::Cancel(text("sessionId")?), &["sessionId"]),
            _ => return Err(RpcError::invalid_params("Unknown agent tool")),
        };
        if args.keys().any(|key| !fields.contains(&key.as_str())) {
            return Err(RpcError::invalid_params("Unexpected tool argument"));
        }
        Ok(command)
    }
}

fn parse_prompt_cmd(
    args: &Map<String, Value>,
    session: String,
    prompt_text: String,
) -> Result<Command, RpcError> {
    let mut blocks = Vec::new();
    if let Some(imgs) = args.get("images") {
        let arr = imgs
            .as_array()
            .ok_or_else(|| RpcError::invalid_params("`images` must be an array"))?;
        for img in arr {
            let mime = img
                .get("mimeType")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| RpcError::invalid_params("Image requires `mimeType`"))?;
            let data = img
                .get("data")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| RpcError::invalid_params("Image requires base64 `data`"))?;
            blocks.push(json!({"type": "image", "mimeType": mime, "data": data}));
        }
    }
    blocks.push(json!({"type": "text", "text": Value::String(prompt_text)}));
    Ok(Command::Prompt { session, blocks })
}

pub(super) fn describe(method: &str, result: &mut Value) {
    match method {
        "initialize" => {
            result["serverInfo"]["name"] = json!("tinyeditor-agent");
            result["instructions"] = json!(INSTRUCTIONS);
        }
        "server/discover" => {
            result["_meta"]["io.modelcontextprotocol/serverInfo"]["name"] =
                json!("tinyeditor-agent");
            result["instructions"] = json!(INSTRUCTIONS);
        }
        "tools/list" => {
            result["tools"] = tools_list();
        }
        _ => {}
    }
}

fn tools_list() -> Value {
    json!([
        tool(
            "agent_profile",
            "Bound profile metadata and configured models.",
            &[],
            true
        ),
        tool("agent_session_new", "New workspace session.", &[], false),
        tool(
            "agent_session_fork",
            "Fork loaded idle `sessionId` (shares cached prefix).",
            &["sessionId"],
            false
        ),
        tool("agent_session_list", "List saved sessions.", &[], true),
        tool(
            "agent_session_load",
            "Load session transcript and usage.",
            &["sessionId"],
            true
        ),
        tool(
            "agent_session_models",
            "Active and available session models.",
            &["sessionId"],
            true
        ),
        tool(
            "agent_session_set_model",
            "Set model on loaded idle session.",
            &["sessionId", "model"],
            false
        ),
        tool(
            "agent_session_compact",
            "Checkpoint earlier turns of idle session (`summary`).",
            &["sessionId", "summary"],
            false,
        ),
        json!({
            "name": "agent_session_permissions",
            "description": "Get or update session permission policy.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "sessionId": {"type": "string", "minLength": 1},
                    "action": {"type": "string", "enum": ["get", "set_mode", "allow_glob", "deny_glob", "guard_glob", "clear"]},
                    "mode": {"type": "string", "enum": ["prompt", "auto_edit", "read_only"]},
                    "glob": {"type": "string", "minLength": 1}
                },
                "required": ["sessionId"],
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false}
        }),
        tool(
            "agent_transcript_page",
            "Next transcript page (`cursor`).",
            &["cursor"],
            true
        ),
        json!({
            "name": "agent_tasks",
            "description": "Shared persistent repo task DAG: `set`(tasks[]), `claim`(taskId, owner), `update`(taskId, status, opt summary), `changed`(path), `status`, or `clear`.",
            "inputSchema": {
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": {"type": "string", "enum": ["set", "claim", "update", "changed", "status", "clear"]},
                    "tasks": {"type": "array", "maxItems": 64, "items": crate::a2a::task_item_schema()},
                    "taskId": {"type": "string", "minLength": 1},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed", "failed", "stale"]},
                    "owner": {"type": "string", "minLength": 1},
                    "path": {"type": "string", "minLength": 1},
                    "summary": {"type": "string"}
                },
                "additionalProperties": false
            },
            "annotations": {"readOnlyHint": false}
        }),
        json!({
            "name": "agent_a2a",
            "description": "Shared repo A2A peer hub: `peers`(opt status/task/paths), `send`(to|'*', kind, summary; request needs goals+kpis), `inbox`(opt ack/after), or `reply` (DAG ops -> `agent_tasks`).",
            "inputSchema": crate::a2a::peer_schema(),
            "annotations": {"readOnlyHint": false}
        }),
        prompt_tool_spec(),
        tool(
            "agent_cancel",
            "Cancel active prompt.",
            &["sessionId"],
            false
        ),
    ])
}

fn prompt_tool_spec() -> Value {
    json!({
        "name": "agent_prompt",
        "description": "Run `text` prompt (plus optional `images`) on loaded `sessionId` (returns reply + usage).",
        "inputSchema": {
            "type": "object",
            "required": ["sessionId", "text"],
            "additionalProperties": false,
            "properties": {
                "sessionId": {"type": "string", "minLength": 1},
                "text": {"type": "string", "minLength": 1},
                "images": {
                    "type": "array",
                    "maxItems": 8,
                    "items": {
                        "type": "object",
                        "required": ["mimeType", "data"],
                        "additionalProperties": false,
                        "properties": {
                            "mimeType": {"type": "string", "enum": ["image/png", "image/jpeg", "image/webp", "image/gif"]},
                            "data": {"type": "string", "minLength": 1}
                        }
                    }
                }
            }
        },
        "annotations": {"readOnlyHint": false}
    })
}

fn tool(name: &str, description: &str, fields: &[&str], read_only: bool) -> Value {
    let properties: Map<String, Value> = fields
        .iter()
        .map(|field| ((*field).to_owned(), json!({"type":"string","minLength":1})))
        .collect();
    json!({
        "name":name, "description":description,
        "inputSchema":{"type":"object","properties":properties,"required":fields,"additionalProperties":false},
        "annotations":{"readOnlyHint":read_only}
    })
}
