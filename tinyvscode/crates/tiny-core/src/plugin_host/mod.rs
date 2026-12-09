//! UI-free plugin discovery, `PLUGIN_GRANTS` consent checks, `.agent-tools.json` sync,
//! [`AppHost`] + [`PluginUiPort`] capability dispatcher, [`PluginWorker`] supervision,
//! `ToolCall` / `JobTicket` cancellation primitives, `--plugin` CLI, and `--sandbox` CLI.

pub mod app_host;
pub mod cli;
mod cli_sign;
pub mod ops;
mod ops_ext;
pub mod sandbox_cli;
pub mod tool_call;
pub mod tool_index;
pub mod triggers;
pub mod ui_port;
pub mod worker;

pub use app_host::{AppHost, inside, plugin_key, plugin_key_of, plugin_notification};
pub use ops::dispatch_call;
pub use ui_port::{NoUiPluginPort, PluginUiPort, RawPluginDiagnostic};
pub use worker::{
    Guest, JobTicket, PluginCall, PluginWorker, Rejection, Replaceable, ReplySink, Selection,
    ToolCall, ToolFailure, WORKER_QUEUE_CAPACITY, WorkerJob, WorkerReply, WorkerStats, await_tool,
};
