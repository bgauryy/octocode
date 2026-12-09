//! Wire types and parsers for the Agent Client Protocol (`ACP` v1).

mod tool;
use std::path::Path;
use tool::parse_tool_update;

use anyhow::Result;
use serde_json::Value;

use crate::event::Outcome;

/// Capabilities reported by the child agent during `initialize`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent ACP v1 capability flags advertised by the agent"
)]
pub struct AcpCapabilities {
    pub agent_name: String,
    pub agent_version: Option<String>,
    pub can_load_session: bool,
    pub can_list_sessions: bool,
    pub can_compact_session: bool,
    pub can_manage_permissions: bool,
    /// Provider-owned authentication methods (wire ID and display name).
    pub auth_methods: Vec<(String, String)>,
}

/// Summary of an earlier session returned by `session/list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub updated_at: Option<String>,
    pub updated_at_unix: Option<u64>,
}

/// Distinguishes a tool-consent request from a structured `ask` user question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PromptKind {
    #[default]
    Permission,
    Question,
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
    pub request: Option<std::sync::Arc<str>>,
    pub output: Option<std::sync::Arc<str>>,
}

impl ToolUpdate {
    /// ACP detail updates often omit status, so keep an existing outcome until a final update.
    pub fn inherit(&mut self, previous: &Self) {
        if self.outcome == Outcome::Running {
            self.outcome.clone_from(&previous.outcome);
        }
        if self.title.is_empty() {
            self.title.clone_from(&previous.title);
        }
        if self.locations.is_empty() {
            self.locations.clone_from(&previous.locations);
        }
        if self.request.is_none() {
            self.request.clone_from(&previous.request);
        }
        if self.output.is_none() {
            self.output.clone_from(&previous.output);
        }
        self.has_diff |= previous.has_diff;
    }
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
    Modes {
        session_id: String,
        options: Option<super::ModeOptions>,
        ack: bool,
    },
    CachePolicies {
        session_id: String,
        options: Option<super::ModeOptions>,
        ack: bool,
    },
    PermissionsUpdated {
        session_id: String,
        result: Result<Value, String>,
    },
    ContextCompacted {
        session_id: String,
        result: Result<Value, String>,
    },
    Checkpoint {
        session_id: String,
        bytes: Option<(u64, u64)>,
    },
    ModelError {
        session_id: String,
        message: String,
    },
    Usage {
        session_id: String,
        report: Box<crate::usage::TurnUsage>,
    },
    UserChunk {
        session_id: String,
        text: String,
    },
    AgentChunk {
        session_id: String,
        text: String,
    },
    Image {
        session_id: String,
        bytes: Option<std::sync::Arc<[u8]>>,
    },
    ThoughtChunk {
        session_id: String,
        text: String,
    },
    Plan {
        session_id: String,
        entries: Vec<super::PlanEntry>,
        outcome: super::PlanOutcome,
    },
    ToolCall {
        session_id: String,
        update: ToolUpdate,
    },
    PermissionRequest {
        request_id: u64,
        session_id: String,
        kind: PromptKind,
        title: String,
        options: Vec<PermissionOption>,
    },
    TurnFinished {
        session_id: String,
        stop_reason: String,
        usage: Option<Box<crate::usage::TurnUsage>>,
    },
    Error(String),
    Exited(Option<String>),
}

impl AcpEvent {
    /// Updates applicable only to a session that the client has already opened.
    pub fn bound_session(&self) -> Option<&str> {
        match self {
            Self::Models { session_id, .. }
            | Self::Modes { session_id, .. }
            | Self::CachePolicies { session_id, .. }
            | Self::PermissionsUpdated { session_id, .. }
            | Self::ContextCompacted { session_id, .. }
            | Self::Checkpoint { session_id, .. }
            | Self::ModelError { session_id, .. }
            | Self::Usage { session_id, .. }
            | Self::UserChunk { session_id, .. }
            | Self::AgentChunk { session_id, .. }
            | Self::Image { session_id, .. }
            | Self::ThoughtChunk { session_id, .. }
            | Self::Plan { session_id, .. }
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
        can_manage_permissions: caps
            .is_some_and(|c| c["_meta"]["tinyeditor/sessionPermissions"] == true),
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
        "plan" => super::plan::parse(session_id, update),
        "config_option_update" => super::models::update(session_id.clone(), update, false)
            .or_else(|| super::models::mode_update(session_id.clone(), update, false))
            .or_else(|| super::models::cache_update(session_id, update, false)),
        "user_message_chunk" if update["content"]["type"] != "image" => {
            chunk_text(update).map(|text| AcpEvent::UserChunk { session_id, text })
        }
        "agent_message_chunk" | "user_message_chunk" if update["content"]["type"] == "image" => {
            Some(super::image::parse(session_id, &update["content"]))
        }
        "agent_message_chunk" => {
            chunk_text(update).map(|text| AcpEvent::AgentChunk { session_id, text })
        }
        super::CHECKPOINT_UPDATE => {
            let bytes: Option<(u64, u64)> = serde_json::from_value(update["bytes"].clone()).ok()?;
            bytes
                .is_none_or(|(before, after)| before > after)
                .then_some(AcpEvent::Checkpoint { session_id, bytes })
        }
        crate::usage::HISTORY_UPDATE => {
            crate::usage::TurnUsage::from_metadata(update).map(|report| AcpEvent::Usage {
                session_id,
                report: Box::new(report),
            })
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

pub(super) fn parse_permission_request(
    params: &Value,
) -> (String, PromptKind, String, Vec<PermissionOption>) {
    let session_id = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let kind = if params["_meta"]["tinyeditor/promptKind"] == "ask" {
        PromptKind::Question
    } else {
        PromptKind::Permission
    };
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
    (session_id, kind, title, options)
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
