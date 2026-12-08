//! The `MCP` server and `ACP` client `tinyeditor` offers to coding agents: protocol, tools,
//! paging, proxy, activity log, and `ACP` sessions, with no UI.
#![forbid(unsafe_code)]

pub mod acp;
pub mod event;
pub mod exec;
mod exec_runner;
pub mod mcp;
pub mod paths;
pub mod plugin_tools;
pub mod proc_group;
pub mod proxy;
pub mod rpc;
pub mod search;
pub mod socket;
pub mod tools;
pub mod window;

#[cfg(test)]
mod tests;
