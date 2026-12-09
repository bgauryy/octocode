//! Explicit discovery and capability inspection of the saved personal MCP wrapper.
use anyhow::{Result, ensure};
use std::path::Path;
use tiny_core::config::{AuthKind, McpServerSpec};

pub(super) fn server(home: &Path, id: &str, spec: &McpServerSpec) -> Result<String> {
    ensure!(
        spec.env.is_empty(),
        "Migrate legacy environment values in Credentials before testing this server"
    );
    if spec.enabled != Some(true) && (!spec.env_refs.is_empty() || spec.auth != AuthKind::None) {
        anyhow::bail!("Enable this saved server before testing it with a credential");
    }
    tiny_core::agent::direct::probe_server(
        home,
        id,
        &crate::agent::connections::revision(spec),
        spec.api_key_env.as_deref(),
        spec.transport == tiny_core::config::McpTransport::StreamableHttp,
    )
}
