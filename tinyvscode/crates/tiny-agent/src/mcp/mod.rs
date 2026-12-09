//! Layer 3 — `MCP` protocol server, workspace & plugin tools, concurrent stdio proxy,
//! Streamable HTTP (`2024-11-05`..`2026-07-28`), loopback token relay, and `mcp.json` discovery.

pub mod config;
pub mod http;
mod local;
pub mod plugin_tools;
pub mod proxy;
pub mod relay;
mod server;
pub mod skills_server;
pub mod tools;
pub mod version;

pub use local::serve_local;
#[cfg(unix)]
pub use local::serve_unix;
pub use server::{
    MODERN_VERSION, SERVER_NAME, SUPPORTED_VERSIONS, SYSTEM_NOTIFY_METHOD, Session, Step,
    answer_common, answer_common_with, cancel_request_id, initialize_client, negotiate,
    request_ids_match, serve_connection,
};
