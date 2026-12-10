//! Layer 5 — Thin inbound CLI entrypoints and profile launchers (`--agent-api`, `--agents`,
//! `--agent-login`, `--agent-terminal`, `--mcp-server`, `--workspace-mcp-server`).

pub mod connect;
pub mod headless;
pub mod launch;
pub mod login;
pub mod manage;
pub mod orchestrator;
pub mod workspace_mcp;
pub mod workspace_providers;
