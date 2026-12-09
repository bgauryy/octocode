//! The standalone UI-free agent engine of `tinyeditor`, structured in seven acyclic domains:
//! - [`wire`]: `JSON-RPC 2.0` line framing, `LocalStream`/`LocalListener`, and socket discovery.
//! - [`sandbox`]: Scrubbed environments, process groups, `ExecGovernor` `QoS`, and confined skills.
//! - [`workspace`]: Editor [`window::Window`] port, streaming CAS revisions, paging, and `ChangesetTracker`.
//! - [`mcp`]: `MCP` server, workspace/plugin tools, stdio proxy, Streamable HTTP, and loopback relay.
//! - [`acp`]: `ACP` v1 client, supervised `codex` `app-server` adapter, and `--agent-mcp` orchestrator.
//! - [`agent`]: Native Rust coding agent (`context` → `providers` → `governance` → `tools` → `server`).
//! - [`cli`]: Thin inbound CLI entrypoints and profile launchers.
#![forbid(unsafe_code)]

pub mod acp;
pub mod agent;
pub mod cli;
pub mod mcp;
pub mod sandbox;
pub mod wire;
pub mod workspace;

pub use acp::codex;
pub use agent as direct;
pub use cli::{
    connect as connect_cli, launch, login, manage as manage_cli, orchestrator as agent_mcp,
    workspace_mcp as workspace_mcp_cli, workspace_providers,
};
pub use mcp::{
    config as workspace_mcp, http as remote_mcp, plugin_tools, proxy, relay as mcp_relay, tools,
};
pub(crate) use sandbox::exec_runner;
pub use sandbox::{env as child_env, exec, proc_group, skills};
pub use tiny_config::ipc::{self as local_ipc, LocalListener, LocalStream, socket};
pub use wire::rpc;
pub use workspace::{a2a, changeset, event, memory, paths, search, usage, window};

#[cfg(test)]
mod tests;
