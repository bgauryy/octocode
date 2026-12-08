//! The public MCP tool names and input contracts. Only these operations reach ACP.
use serde_json::{Map, Value, json};
use tiny_agent::rpc::RpcError;

const INSTRUCTIONS: &str = "Chat with the selected personal Tinyeditor agent profile in this workspace. Listing and loading sessions do not invoke a model. A prompt may incur charges on the selected provider account. Workspace changes and external tools require explicit consent in the editor.";

pub(super) enum Command {
    Profile,
    New,
    List,
    Load(String),
    Models(String),
    Compact { session: String, summary: String },
    SetModel { session: String, model: String },
    TranscriptPage(String),
    Prompt { session: String, text: String },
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
            "agent_session_list" => (Self::List, &[]),
            "agent_session_load" => (Self::Load(text("sessionId")?), &["sessionId"]),
            "agent_session_compact" => (
                Self::Compact {
                    session: text("sessionId")?,
                    summary: text("summary")?,
                },
                &["sessionId", "summary"],
            ),
            "agent_session_models" => (Self::Models(text("sessionId")?), &["sessionId"]),
            "agent_session_set_model" => (
                Self::SetModel {
                    session: text("sessionId")?,
                    model: text("model")?,
                },
                &["sessionId", "model"],
            ),
            "agent_transcript_page" => (Self::TranscriptPage(text("cursor")?), &["cursor"]),
            "agent_prompt" => (
                Self::Prompt {
                    session: text("sessionId")?,
                    text: text("text")?,
                },
                &["sessionId", "text"],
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
            result["tools"] = json!([
                tool(
                    "agent_profile",
                    "Describe the bound personal profile without credentials.",
                    &[],
                    true
                ),
                tool(
                    "agent_session_new",
                    "Create a workspace chat without running inference.",
                    &[],
                    false
                ),
                tool(
                    "agent_session_list",
                    "List saved chats for this workspace and account.",
                    &[],
                    true
                ),
                tool(
                    "agent_session_load",
                    "Resume a workspace chat and read its transcript without running inference.",
                    &["sessionId"],
                    true
                ),
                tool(
                    "agent_session_models",
                    "Read the loaded chat's current model and available model IDs. An unsupported selector returns supported=false. Uses no inference.",
                    &["sessionId"],
                    true
                ),
                tool(
                    "agent_session_set_model",
                    "Select an available model for the loaded idle chat. Waits for the provider's acknowledgement. Uses no inference.",
                    &["sessionId", "model"],
                    false
                ),
                tool(
                    "agent_session_compact",
                    "Shorten the loaded idle Tiny Agent chat’s model context using your supplied factual summary of earlier completed turns. Preserve goals, decisions, unresolved work and denials. Keeps the visible transcript and latest task. Uses no inference. Returns context byte counts.",
                    &["sessionId", "summary"],
                    false,
                ),
                tool(
                    "agent_transcript_page",
                    "Read a continuation from this connection's transcript without running inference.",
                    &["cursor"],
                    true
                ),
                tool(
                    "agent_prompt",
                    "Send a prompt in a loaded session and wait for the reply. This runs inference and may incur charges on the selected provider account. Workspace mutations and external tools require editor approval.",
                    &["sessionId", "text"],
                    false
                ),
                tool(
                    "agent_cancel",
                    "Cancel the pending prompt for this session.",
                    &["sessionId"],
                    false
                ),
            ]);
        }
        _ => {}
    }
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
