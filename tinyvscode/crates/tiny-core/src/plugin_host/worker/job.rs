//! What a plugin worker is asked to do, what it answers, and the ticket that lets a caller
//! withdraw a queued job before it starts.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use anyhow::Result;
use serde_json::Value;
use tiny_plugin::{MenuPlace, ResultMode, ViewItem, ViewNode};

pub use crate::plugin_host::tool_call::{JobTicket, Rejection, WorkerStats};

/// The text selected in the editor when its menu opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub text: String,
    /// Where it is in the file, in characters from the start.
    pub range: (usize, usize),
}

/// What a plugin's menu entry was chosen on, handed to the plugin with its command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginCall {
    pub place: MenuPlace,
    /// Relative to the folder.
    pub path: Option<PathBuf>,
    pub line: Option<u32>,
    pub end_line: Option<u32>,
    pub selection: Option<Selection>,
    pub result: ResultMode,
}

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

/// What a worker sends back to its reply sink, tagged with the plugin ID and worker generation.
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
