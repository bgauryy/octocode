//! The `MCP` server and `ACP` client `tinyeditor` offers to coding agents: protocol, tools,
//! paging, proxy, activity log, and `ACP` sessions, with no UI.
#![forbid(unsafe_code)]

pub mod acp;
pub mod child_env;
pub mod codex;
pub mod direct;
pub mod event;
pub mod exec;
mod exec_runner;
pub mod local_ipc;
pub mod mcp;
pub mod paths;
pub mod plugin_tools;
pub mod proc_group;
pub mod proxy;
mod read_stream;
pub mod rpc;
pub mod search;
pub mod skills;
pub mod socket;
pub mod tools;
pub mod window;
pub mod workspace_mcp;

pub use crate::local_ipc::{LocalListener, LocalStream};

#[cfg(test)]
mod tests;
