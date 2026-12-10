//! Structured tool-card detail: ACP `diff` content and a `swarm` call's live worker rows.
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;

use super::relativize;

/// One ACP v1 `ToolCallContent::Diff` item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDiff {
    /// Workspace-relative when the agent sent a path inside the root.
    pub path: String,
    /// `None` for a file the call created.
    pub old_text: Option<Arc<str>>,
    pub new_text: Arc<str>,
}

/// One subagent of a running `swarm` call (`_meta["tinyeditor/swarm"].workers[]`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SwarmWorker {
    pub id: String,
    pub role: String,
    /// `research`, `context` or `worktree`.
    pub mode: String,
    /// `queued`, `running`, `completed`, `incomplete` or `failed`.
    pub status: String,
    pub model: Option<String>,
    pub elapsed_ms: u64,
    pub rounds: u64,
    pub last_action: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub tool_calls: u64,
    /// Unix milliseconds when the worker started; `elapsed_ms` stops at completion.
    pub started_at: Option<u64>,
    /// The worker's latest calls, oldest first (at most 20).
    pub trail: Vec<WorkerStep>,
    /// What the worker was asked to do; present on the settled (journaled) frame.
    pub brief: Option<WorkerBrief>,
}

/// One call in a worker's trail: its public summary, outcome and time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkerStep {
    pub tool: String,
    pub summary: String,
    /// `completed` or `failed`.
    pub status: String,
    pub elapsed_ms: u64,
}

/// A worker's brief: plan, goals, measurable KPIs and `path:line` references.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WorkerBrief {
    pub plan: String,
    pub goals: String,
    pub kpis: Vec<String>,
    pub references: Vec<String>,
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn trail(row: &Value) -> Vec<WorkerStep> {
    row["trail"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|step| WorkerStep {
            tool: step["tool"].as_str().unwrap_or_default().to_owned(),
            summary: step["summary"].as_str().unwrap_or_default().to_owned(),
            status: step["status"].as_str().unwrap_or_default().to_owned(),
            elapsed_ms: step["elapsedMs"].as_u64().unwrap_or(0),
        })
        .collect()
}

fn brief(row: &Value) -> Option<WorkerBrief> {
    let brief = row.get("brief").filter(|b| b.is_object())?;
    Some(WorkerBrief {
        plan: brief["plan"].as_str().unwrap_or_default().to_owned(),
        goals: brief["goals"].as_str().unwrap_or_default().to_owned(),
        kpis: strings(&brief["kpis"]),
        references: strings(&brief["references"]),
    })
}

pub(super) fn diffs(update: &Value, root: &Path) -> Vec<ToolDiff> {
    update["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "diff")
        .filter_map(|block| {
            Some(ToolDiff {
                path: relativize(block["path"].as_str()?, root),
                old_text: block["oldText"].as_str().map(Into::into),
                new_text: block["newText"].as_str()?.into(),
            })
        })
        .collect()
}

pub(super) fn workers(update: &Value) -> Option<Arc<[SwarmWorker]>> {
    let rows = update["_meta"][crate::acp::SWARM_PROGRESS]["workers"].as_array()?;
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let some_text = |row: &Value, key: &str| {
        row[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    Some(
        rows.iter()
            .map(|row| SwarmWorker {
                id: text(row, "id"),
                role: text(row, "role"),
                mode: text(row, "mode"),
                status: text(row, "status"),
                model: some_text(row, "model"),
                elapsed_ms: row["elapsedMs"].as_u64().unwrap_or(0),
                rounds: row["rounds"].as_u64().unwrap_or(0),
                last_action: some_text(row, "lastAction"),
                input_tokens: row["inputTokens"].as_u64(),
                output_tokens: row["outputTokens"].as_u64(),
                cache_read_tokens: row["cacheReadTokens"].as_u64(),
                cache_write_tokens: row["cacheWriteTokens"].as_u64(),
                tool_calls: row["toolCalls"].as_u64().unwrap_or(0),
                started_at: row["startedAt"].as_u64(),
                trail: trail(row),
                brief: brief(row),
            })
            .collect(),
    )
}

/// Live totals of a running turn (`_tinyeditor/turn_usage`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LiveUsage {
    pub model: Option<String>,
    pub elapsed_ms: u64,
    pub model_requests: u64,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub active_subagents: u64,
    /// The last request's whole prompt, and the window when a source states it.
    pub context_used: Option<u64>,
    pub context_size: Option<u64>,
}

pub(super) fn live_usage(update: &Value) -> LiveUsage {
    LiveUsage {
        model: update["model"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        elapsed_ms: update["elapsedMs"].as_u64().unwrap_or(0),
        model_requests: update["modelRequests"].as_u64().unwrap_or(0),
        input_tokens: update["inputTokens"].as_u64(),
        output_tokens: update["outputTokens"].as_u64(),
        cache_read_tokens: update["cacheReadTokens"].as_u64(),
        cache_write_tokens: update["cacheWriteTokens"].as_u64(),
        active_subagents: update["activeSubagents"].as_u64().unwrap_or(0),
        context_used: update["contextUsed"].as_u64(),
        context_size: update["contextSize"].as_u64().filter(|size| *size > 0),
    }
}
