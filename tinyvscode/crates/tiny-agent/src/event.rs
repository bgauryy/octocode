//! Recorded agent steps (`MCP` tool calls and `ACP` tool updates), newest first.
//!
//! Events hold metadata only (who called, which tool, workspace-relative path, line, whether a
//! diff can be opened, and outcome) — never file contents — and stay bounded in memory.

use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

/// Maximum number of agent events kept in memory per window.
pub const MAX_EVENTS: usize = 256;

/// Outcome of one agent tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Still running (for an in-flight `ACP` tool call).
    Running,
    /// The turn ended before the agent reported its final tool status.
    Unconfirmed,
    /// Succeeded, with an optional short summary.
    Ok(String),
    /// Failed with an error message.
    Error(String),
}

/// One recorded agent step shown in the Activity view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEvent {
    /// Stable identifier (`MCP` sequence or `ACP` `toolCallId`).
    pub id: String,
    /// UTC `HH:MM:SS` wall timestamp when recorded.
    pub time_hms: String,
    /// Client name from the `MCP` or `ACP` handshake (for example `claude-code`).
    pub client: String,
    /// Tool name or `ACP` tool title.
    pub tool: String,
    /// Workspace-relative file path, when the call names one.
    pub path: Option<String>,
    /// 1-based line number, when known.
    pub line: Option<u32>,
    /// Whether clicking the row can open the file's diff (`edit`, `write`, or `ACP` diff).
    pub has_diff: bool,
    /// Status or result summary.
    pub outcome: Outcome,
}

impl AgentEvent {
    /// Builds an event stamped with the current UTC `HH:MM:SS`.
    pub fn now(
        id: impl Into<String>,
        client: impl Into<String>,
        tool: impl Into<String>,
        outcome: Outcome,
    ) -> Self {
        Self {
            id: id.into(),
            time_hms: utc_hms_now(),
            client: client.into(),
            tool: tool.into(),
            path: None,
            line: None,
            has_diff: false,
            outcome,
        }
    }

    /// Attaches a workspace-relative path, optional 1-based line, and diff flag.
    #[must_use]
    pub fn with_target(mut self, path: impl Into<String>, line: Option<u32>, diff: bool) -> Self {
        self.path = Some(path.into());
        self.line = line;
        self.has_diff = diff;
        self
    }
}

/// Bounded newest-first ring of [`AgentEvent`] rows.
#[derive(Debug, Clone, Default)]
pub struct ActivityLog {
    events: VecDeque<AgentEvent>,
}

impl ActivityLog {
    /// Appends a new event at the front (newest first), evicting the oldest past [`MAX_EVENTS`].
    pub fn record(&mut self, event: AgentEvent) {
        if self.events.len() >= MAX_EVENTS {
            self.events.pop_back();
        }
        self.events.push_front(event);
    }

    /// Updates an existing event with the same `id` in place (preserving its timestamp and
    /// earlier target when the update omits one), or inserts at the front if unseen.
    pub fn upsert(&mut self, mut event: AgentEvent) {
        if let Some(existing) = self.events.iter_mut().find(|row| row.id == event.id) {
            event.time_hms.clone_from(&existing.time_hms);
            if event.path.is_none() {
                event.path = existing.path.take();
                event.line = existing.line;
            }
            event.has_diff |= existing.has_diff;
            *existing = event;
            return;
        }
        self.record(event);
    }

    /// Closes a pending row whose provider exited or finished the turn without a final status.
    pub fn mark_unconfirmed(&mut self, id: &str) {
        if let Some(row) = self.events.iter_mut().find(|row| row.id == id)
            && row.outcome == Outcome::Running
        {
            row.outcome = Outcome::Unconfirmed;
        }
    }

    /// Newest-first iterator over recorded events.
    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, AgentEvent> {
        self.events.iter()
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn clear(&mut self) {
        self.events.clear();
    }
}

impl<'a> IntoIterator for &'a ActivityLog {
    type Item = &'a AgentEvent;
    type IntoIter = std::collections::vec_deque::Iter<'a, AgentEvent>;

    fn into_iter(self) -> Self::IntoIter {
        self.events.iter()
    }
}

/// Current UTC wall clock formatted as `HH:MM:SS`.
pub fn utc_hms_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let day_secs = secs % 86_400;
    let hours = day_secs / 3_600;
    let minutes = (day_secs % 3_600) / 60;
    let seconds = day_secs % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}
