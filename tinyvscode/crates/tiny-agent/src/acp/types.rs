//! Wire types and parsers for the Agent Client Protocol (`ACP` v1).

use std::path::Path;

use anyhow::Result;
use serde_json::Value;

use crate::event::Outcome;

/// Capabilities reported by the child agent during `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AcpCapabilities {
    pub agent_name: String,
    pub agent_version: Option<String>,
    pub can_load_session: bool,
    pub can_list_sessions: bool,
    pub can_compact_session: bool,
    /// Provider-owned authentication methods (wire ID and display name).
    pub auth_methods: Vec<(String, String)>,
}

/// Summary of an earlier session returned by `session/list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub updated_at: Option<String>,
}

/// One choice offered by `session/request_permission`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: String,
}

/// Normalized `tool_call` or `tool_call_update` notification from `session/update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolUpdate {
    pub id: String,
    pub title: String,
    pub outcome: Outcome,
    pub locations: Vec<(String, Option<u32>)>,
    pub has_diff: bool,
    pub output: Option<std::sync::Arc<str>>,
}

/// Streamed events delivered from the `ACP` reader thread to the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcpEvent {
    Initialized(AcpCapabilities),
    AuthenticationRequired(String),
    Authenticated,
    SessionReady {
        session_id: String,
    },
    SessionsListed {
        sessions: Vec<SessionSummary>,
        unreadable: u64,
    },
    SessionListError(String),
    Models {
        session_id: String,
        options: Option<super::ModelOptions>,
        ack: bool,
    },
    ContextCompacted {
        session_id: String,
        result: Result<Value, String>,
    },
    ModelError {
        session_id: String,
        message: String,
    },
    UserChunk {
        session_id: String,
        text: String,
    },
    AgentChunk {
        session_id: String,
        text: String,
    },
    ThoughtChunk {
        session_id: String,
        text: String,
    },
    ToolCall {
        session_id: String,
        update: ToolUpdate,
    },
    PermissionRequest {
        request_id: u64,
        session_id: String,
        title: String,
        options: Vec<PermissionOption>,
    },
    TurnFinished {
        session_id: String,
        stop_reason: String,
        cache_read: Option<(u64, u64, u64)>,
    },
    Error(String),
    Exited(Option<String>),
}

impl AcpEvent {
    /// Updates applicable only to a session that the client has already opened.
    pub fn bound_session(&self) -> Option<&str> {
        match self {
            Self::Models { session_id, .. }
            | Self::ContextCompacted { session_id, .. }
            | Self::ModelError { session_id, .. }
            | Self::UserChunk { session_id, .. }
            | Self::AgentChunk { session_id, .. }
            | Self::ThoughtChunk { session_id, .. }
            | Self::ToolCall { session_id, .. }
            | Self::PermissionRequest { session_id, .. }
            | Self::TurnFinished { session_id, .. } => Some(session_id),
            _ => None,
        }
    }
}

/// File-system callbacks the `ACP` client serves (`fs/read_text_file` and `fs/write_text_file`).
pub trait FsAccess: Send + 'static {
    fn read_text_file(
        &mut self,
        relative_path: &str,
        line: Option<usize>,
        limit: Option<usize>,
    ) -> Result<String>;

    fn write_text_file(&mut self, relative_path: &str, content: &str) -> Result<()>;
}

pub(super) fn parse_capabilities(result: &Value) -> AcpCapabilities {
    let info = result.get("agentInfo");
    let agent_name = info
        .and_then(|v| v.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("acp-agent")
        .to_owned();
    let agent_version = info
        .and_then(|v| v.get("version"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let caps = result.get("agentCapabilities");
    let can_load_session = caps
        .and_then(|c| c.get("loadSession"))
        .or_else(|| result.get("loadSession"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let can_list_sessions = caps
        .and_then(|c| c.get("sessionCapabilities"))
        .or_else(|| result.get("sessionCapabilities"))
        .and_then(|s| s.get("list"))
        .is_some_and(|v| !v.is_null() && v != &Value::Bool(false));
    AcpCapabilities {
        agent_name,
        agent_version,
        can_load_session,
        can_list_sessions,
        can_compact_session: caps.is_some_and(|c| c["_meta"]["tinyeditor/sessionCompact"] == true),
        auth_methods: result["authMethods"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|method| {
                let id = method["id"].as_str().filter(|id| !id.is_empty())?;
                Some((
                    id.to_owned(),
                    method["name"].as_str().unwrap_or(id).to_owned(),
                ))
            })
            .collect(),
    }
}

pub(super) fn parse_session_update(params: &Value, root: &Path) -> Option<AcpEvent> {
    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let update = params.get("update")?;
    let kind = update.get("sessionUpdate").and_then(Value::as_str)?;
    match kind {
        "config_option_update" => super::models::update(session_id, update, false),
        "user_message_chunk" => {
            chunk_text(update).map(|text| AcpEvent::UserChunk { session_id, text })
        }
        "agent_message_chunk" => {
            chunk_text(update).map(|text| AcpEvent::AgentChunk { session_id, text })
        }
        "agent_thought_chunk" => {
            chunk_text(update).map(|text| AcpEvent::ThoughtChunk { session_id, text })
        }
        "tool_call" | "tool_call_update" => Some(AcpEvent::ToolCall {
            session_id,
            update: parse_tool_update(update, root)?,
        }),
        // Unknown `session/update` variants are ignored per the ACP specification.
        _ => None,
    }
}

fn chunk_text(update: &Value) -> Option<String> {
    let content = update.get("content")?;
    let text = if content.get("type").and_then(Value::as_str) == Some("text") {
        content.get("text")?.as_str()?
    } else {
        content.as_str()?
    };
    (!text.is_empty()).then(|| text.to_owned())
}

fn parse_tool_update(update: &Value, root: &Path) -> Option<ToolUpdate> {
    let id = update
        .get("toolCallId")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let title = update
        .get("title")
        .or_else(|| update.get("kind"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or_default()
        .to_owned();
    let status = update
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("in_progress");
    let outcome = match status {
        "completed" => Outcome::Ok(String::new()),
        "failed" => Outcome::Error(
            update
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("failed")
                .to_owned(),
        ),
        _ => Outcome::Running,
    };
    let mut locations = Vec::new();
    if let Some(items) = update.get("locations").and_then(Value::as_array) {
        for loc in items {
            if let Some(raw_path) = loc.get("path").and_then(Value::as_str) {
                let rel = relativize(raw_path, root);
                let line = loc
                    .get("line")
                    .and_then(Value::as_u64)
                    .and_then(|n| u32::try_from(n).ok());
                locations.push((rel, line));
            }
        }
    }
    let mut has_diff = false;
    if let Some(content) = update.get("content").and_then(Value::as_array) {
        for block in content {
            if block.get("type").and_then(Value::as_str) == Some("diff") {
                has_diff = true;
                if locations.is_empty()
                    && let Some(raw_path) = block.get("path").and_then(Value::as_str)
                {
                    locations.push((relativize(raw_path, root), None));
                }
            }
        }
    }
    // ACP content blocks are displayable. rawInput, rawOutput and non-text payloads are opaque.
    let output = update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "content" && block["content"]["type"] == "text")
        .filter_map(|block| block["content"]["text"].as_str())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    Some(ToolUpdate {
        id,
        title,
        outcome,
        locations,
        has_diff,
        output: (!output.is_empty()).then(|| output.into()),
    })
}

pub(super) fn parse_permission_request(params: &Value) -> (String, String, Vec<PermissionOption>) {
    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let title = params
        .get("toolCall")
        .and_then(|tc| tc.get("title").or_else(|| tc.get("toolCallId")))
        .and_then(Value::as_str)
        .unwrap_or("Agent requests permission")
        .to_owned();
    let options = params
        .get("options")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|opt| {
                    let option_id = opt.get("optionId").and_then(Value::as_str)?.to_owned();
                    let name = opt
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(&option_id)
                        .to_owned();
                    let kind = opt
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("allow_once")
                        .to_owned();
                    Some(PermissionOption {
                        option_id,
                        name,
                        kind,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (session_id, title, options)
}

/// Turns an absolute path inside `root` into a forward-slash relative path when possible.
pub(super) fn relativize(raw: &str, root: &Path) -> String {
    let candidate = Path::new(raw);
    if candidate.is_absolute()
        && let Ok(stripped) = candidate.strip_prefix(root)
    {
        return stripped.to_string_lossy().replace('\\', "/");
    }
    raw.replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::{Value, chunk_text};
    use serde_json::json;

    #[test]
    fn only_text_content_is_displayed() {
        let text = |content: Value| chunk_text(&json!({"content": content}));
        assert_eq!(
            text(json!({"type":"text","text":"public"})).as_deref(),
            Some("public")
        );
        assert_eq!(text(json!("legacy")).as_deref(), Some("legacy"));
        assert!(text(json!({"type":"thinking","text":"private"})).is_none());
        assert!(text(json!({"text":"unknown"})).is_none());
    }
}
