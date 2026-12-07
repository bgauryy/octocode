//! Waiting for a plugin's agent tool, with a distinct answer for each way it can fail so a
//! caller knows whether a retry could repeat a state-changing effect.

use std::fmt;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use super::job::{JobTicket, Rejection};

/// How long an MCP caller waits for a plugin tool, queue time included.
pub const TOOL_WAIT: Duration = Duration::from_secs(15);

/// An MCP call of a plugin tool, on its way to the UI thread. `accepted` answers at once
/// (refusals included); `reply` answers when the tool ran and is dropped when the plugin stops
/// first; `ticket` withdraws the call before it starts.
pub struct ToolCall {
    pub plugin_id: String,
    pub tool_name: String,
    pub arguments: Value,
    pub ticket: JobTicket,
    pub reply: Sender<Result<String>>,
    pub accepted: Sender<Result<()>>,
}

/// Why a plugin tool call gave no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolFailure {
    /// The plugin's queue was full: the call was refused and did not run.
    Busy,
    /// The wait ran out while the call was still queued; it was withdrawn and never runs.
    NotStarted { waited: Duration },
    /// The wait ran out after the call started: it may still finish, with effects.
    Unknown { waited: Duration },
    /// The plugin's worker stopped (disable, reload, uninstall, fault, failed activation)
    /// before it answered; `started` tells whether the call had begun.
    Stopped { started: bool },
}

impl From<Rejection> for ToolFailure {
    fn from(rejection: Rejection) -> Self {
        match rejection {
            Rejection::Busy => Self::Busy,
            Rejection::Stopped => Self::Stopped { started: false },
        }
    }
}

impl fmt::Display for ToolFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => write!(
                f,
                "the plugin is busy (its queue is full); the tool did not run, so a retry is safe"
            ),
            Self::NotStarted { waited } => write!(
                f,
                "the tool waited {} s in the plugin's queue and was cancelled before it started; \
                 it did not run, so a retry is safe",
                waited.as_secs()
            ),
            Self::Unknown { waited } => write!(
                f,
                "the tool started but did not finish within {} s; its outcome is unknown, so \
                 check its effects before a retry",
                waited.as_secs()
            ),
            Self::Stopped { started: false } => write!(
                f,
                "the plugin stopped (disabled, reloaded, uninstalled or faulted) before the tool \
                 started; it did not run"
            ),
            Self::Stopped { started: true } => write!(
                f,
                "the plugin stopped while the tool ran; its outcome is unknown, so check its \
                 effects before a retry"
            ),
        }
    }
}

impl std::error::Error for ToolFailure {}

/// Waits up to `wait` for a queued tool call's answer. On timeout the call is withdrawn when it
/// has not started; a dropped answer channel means the worker stopped.
pub fn await_tool(
    answer: &Receiver<Result<String>>,
    ticket: &JobTicket,
    wait: Duration,
) -> Result<String> {
    match answer.recv_timeout(wait) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => {
            if ticket.abandon() {
                return Err(ToolFailure::NotStarted { waited: wait }.into());
            }
            // It started; it may have answered in the moment since the timeout.
            answer
                .try_recv()
                .unwrap_or_else(|_| Err(ToolFailure::Unknown { waited: wait }.into()))
        }
        Err(RecvTimeoutError::Disconnected) => Err(ToolFailure::Stopped {
            started: ticket.started(),
        }
        .into()),
    }
}
