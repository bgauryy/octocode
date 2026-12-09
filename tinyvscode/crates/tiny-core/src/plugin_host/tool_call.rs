//! UI-free plugin worker queue tickets, stats, rejection reasons, and MCP `ToolCall` futures.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

/// Why a discrete plugin worker job did not enter a worker's queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// Every queue slot is taken; the caller may try again later.
    Busy,
    /// The worker was stopped (disable, reload, uninstall, fault) or its plugin is not running.
    Stopped,
}

/// Counts of what a plugin worker took, refused, ran and skipped; for notices and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkerStats {
    pub accepted: u64,
    pub rejected: u64,
    pub executed: u64,
    pub abandoned: u64,
}

const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const ABANDONED: u8 = 2;

/// Shared by a caller and its queued job: exactly one of `start` and `abandon` wins.
#[derive(Clone, Default)]
pub struct JobTicket(Arc<AtomicU8>);

impl JobTicket {
    /// Marks the job as started by the worker; returns `false` if the caller withdrew it first.
    pub fn start(&self) -> bool {
        self.0
            .compare_exchange(QUEUED, STARTED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Withdraws a job that has not started; `true` when it now never runs.
    pub fn abandon(&self) -> bool {
        self.0
            .compare_exchange(QUEUED, ABANDONED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// Whether the worker started the job.
    pub fn started(&self) -> bool {
        self.0.load(Ordering::Acquire) == STARTED
    }
}

/// How long an MCP caller waits for a plugin tool, queue time included.
pub const TOOL_WAIT: Duration = Duration::from_secs(15);

/// An MCP call of a plugin tool routed to the active workspace owner.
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
    Busy,
    NotStarted { waited: Duration },
    Unknown { waited: Duration },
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

/// Waits up to `wait` for a queued tool call's answer, withdrawing it if still unstarted on timeout.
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
