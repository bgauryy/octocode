//! What a plugin worker is asked to do, what it answers, and the ticket that lets a caller
//! withdraw a queued job before it starts.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Sender;

use anyhow::Result;
use serde_json::Value;
use tiny_plugin::{ViewItem, ViewNode};

use crate::shell::menu::PluginCall;

/// A discrete job: each takes one of the worker's queue slots and runs once, in order.
/// Replaceable state (snapshot events, view refreshes) goes through
/// [`super::PluginWorker::send_coalesced`] and [`super::PluginWorker::refresh_view`] instead.
pub enum WorkerJob {
    RunCommand {
        command: String,
        context: String,
        title: String,
    },
    RunMenuItem {
        command: String,
        context: String,
        title: String,
        call: PluginCall,
    },
    Event {
        kind: String,
        payload_json: String,
    },
    Notification {
        plugin_name: String,
        key: String,
        button: String,
    },
    AgentTool {
        tool_name: String,
        arguments: Value,
        /// Withdrawn by the caller when it stops waiting; checked when the job is dequeued.
        ticket: JobTicket,
        reply: Sender<Result<String>>,
    },
}

impl WorkerJob {
    /// What the user would call this job in a notice: the command's title, or the job kind.
    pub fn label(&self) -> String {
        match self {
            Self::RunCommand { title, .. } | Self::RunMenuItem { title, .. } => title.clone(),
            Self::Event { kind, .. } => format!("event {kind}"),
            Self::Notification { button, .. } => format!("notification button {button}"),
            Self::AgentTool { tool_name, .. } => format!("tool {tool_name}"),
        }
    }
}

/// Why a job did not enter a worker's queue. The job never runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    /// Every queue slot is taken; the caller may try again later.
    Busy,
    /// The worker was stopped (disable, reload, uninstall, fault) or its plugin is not running.
    Stopped,
}

/// What a worker sends back to the UI thread, inside `Msg::PluginWork` with its generation.
pub enum WorkerReply {
    /// A palette command's output, for an output tab.
    Output {
        title: String,
        result: Result<String>,
    },
    /// What a menu entry's command returned.
    Result {
        title: String,
        call: PluginCall,
        result: Result<String>,
    },
    /// A legacy (`api = 2..4`) view's items.
    View {
        view: String,
        result: Result<Vec<ViewItem>>,
    },
    /// A `manifest_version = 1` view's node tree.
    Nodes {
        view: String,
        result: Result<Vec<ViewNode>>,
    },
    /// What the plugin's notification handler returned after a button click.
    Notice {
        plugin_name: String,
        result: Result<String>,
    },
    /// The worker stopped after repeated guest errors.
    Faulted(String),
}

/// Counts of what a worker took, refused, ran and skipped; for notices and tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkerStats {
    /// Discrete jobs that entered the queue.
    pub accepted: u64,
    /// Discrete jobs refused because the queue was full.
    pub rejected: u64,
    /// Discrete jobs the guest ran.
    pub executed: u64,
    /// Discrete jobs withdrawn by their caller before they started.
    pub abandoned: u64,
}

const QUEUED: u8 = 0;
const STARTED: u8 = 1;
const ABANDONED: u8 = 2;

/// Shared by a caller and its queued job: exactly one of "the worker started it" and "the
/// caller withdrew it" happens.
#[derive(Clone, Default)]
pub struct JobTicket(Arc<AtomicU8>);

impl JobTicket {
    /// The worker is about to run the job; `false` when the caller withdrew it first.
    pub(super) fn start(&self) -> bool {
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
