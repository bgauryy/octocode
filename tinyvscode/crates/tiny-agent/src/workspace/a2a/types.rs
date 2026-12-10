//! Lean A2A wire types (`PeerCard`, `A2AMessage`, `MessageKind`, `ReplyOutcome`) and flat
//! `validate.rs`-compatible JSON Schema shared across Direct, Workspace MCP, and Orchestrator MCP.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::dag::task_item_schema;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerStatus {
    #[default]
    Available,
    Busy,
    Blocked,
}

impl PeerStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::Busy => "busy",
            Self::Blocked => "blocked",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerCard {
    pub id: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub worktree: String,
    pub status: PeerStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    pub updated_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Request,
    Reply,
    Finding,
    Handoff,
    Blocker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyOutcome {
    Completed,
    Partial,
    Failed,
    Rejected,
    Canceled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2AMessage {
    pub id: u64,
    pub context_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    pub from: String,
    pub to: String,
    pub kind: MessageKind,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kpis: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
    #[serde(default)]
    pub reply_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<ReplyOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default)]
    pub acked_by: Vec<String>,
    #[serde(default)]
    pub delivered_to: Vec<String>,
    pub created_at: u64,
}

impl A2AMessage {
    #[must_use]
    pub fn matches_recipient(&self, peer_id: &str) -> bool {
        self.from != peer_id && (self.to == "*" || self.to == peer_id)
    }

    #[must_use]
    pub fn is_unread_for(&self, peer_id: &str) -> bool {
        self.matches_recipient(peer_id) && !self.acked_by.iter().any(|p| p == peer_id)
    }

    #[must_use]
    pub fn public_json(&self) -> Value {
        let mut out = json!({
            "id": self.id,
            "contextId": self.context_id,
            "from": self.from,
            "to": self.to,
            "kind": self.kind,
            "summary": self.summary,
            "replyRequired": self.reply_required,
            "createdAt": self.created_at,
        });
        if let Some(tid) = &self.task_id {
            out["taskId"] = json!(tid);
        }
        if let Some(plan) = &self.plan {
            out["plan"] = json!(plan);
        }
        if let Some(goals) = &self.goals {
            out["goals"] = json!(goals);
        }
        if !self.kpis.is_empty() {
            out["kpis"] = json!(self.kpis);
        }
        if !self.references.is_empty() {
            out["references"] = json!(self.references);
        }
        if let Some(parent) = self.reply_to {
            out["replyTo"] = json!(parent);
        }
        if let Some(outcome) = self.outcome {
            out["outcome"] = json!(outcome);
        }
        out
    }
}

/// Flat JSON Schema (`validate.rs` + OpenAI/Anthropic/Gemini strict-compatible) for the `a2a` tool.
#[must_use]
pub fn schema() -> Value {
    let str_list = |max: usize| {
        json!({
            "type": "array",
            "maxItems": max,
            "items": { "type": "string", "minLength": 1 }
        })
    };
    json!({
        "type": "object",
        "required": ["action"],
        "additionalProperties": false,
        "properties": {
            "action": {
                "type": "string",
                "enum": ["peers", "send", "inbox", "reply", "tasks"]
            },
            "status": {
                "type": "string",
                "enum": ["available", "busy", "blocked"]
            },
            "task": { "type": "string", "minLength": 1 },
            "paths": str_list(16),
            "to": { "type": "string", "minLength": 1 },
            "kind": {
                "type": "string",
                "enum": ["request", "finding", "handoff", "blocker"]
            },
            "summary": { "type": "string", "minLength": 1 },
            "plan": { "type": "string", "minLength": 1 },
            "goals": { "type": "string", "minLength": 1 },
            "kpis": str_list(12),
            "references": str_list(16),
            "replyRequired": { "type": "boolean" },
            "contextId": { "type": "string", "minLength": 1 },
            "taskId": { "type": "string", "minLength": 1 },
            "expectedRevision": {"type":"string","minLength":1},
            "key": { "type": "string", "minLength": 1 },
            "after": { "type": "integer", "minimum": 0 },
            "ack": { "type": "boolean" },
            "replyTo": { "type": "integer", "minimum": 1 },
            "outcome": {
                "type": "string",
                "enum": ["completed", "partial", "failed", "rejected", "canceled"]
            },
            "taskAction": {
                "type": "string",
                "enum": ["status", "set", "claim", "update", "changed", "clear"]
            },
            "taskStatus": {
                "type": "string",
                "enum": ["pending", "in_progress", "completed", "failed", "stale"]
            },
            "owner": { "type": "string", "minLength": 1 },
            "path": { "type": "string", "minLength": 1 },
            "tasks": {
                "type": "array",
                "maxItems": 64,
                "items": task_item_schema()
            }
        }
    })
}

/// Peer-only A2A schema (`peers`, `send`, `inbox`, `reply`) for surfaces like `--agent-mcp` that
/// expose a dedicated `agent_tasks` tool, saving ~1.1 KB of duplicate `tasks[]` schema.
#[must_use]
pub fn peer_schema() -> Value {
    let mut full = schema();
    if let Some(props) = full["properties"].as_object_mut() {
        props["action"] = json!({"type": "string", "enum": ["peers", "send", "inbox", "reply"]});
        for k in ["taskAction", "taskStatus", "owner", "path", "tasks"] {
            props.remove(k);
        }
    }
    full
}
