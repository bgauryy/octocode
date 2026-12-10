//! The person's MCP servers for a CLI session, launched the way the Tiny Agent launches
//! them: through `tinyeditor --mcp-server <id>`, which reads each server's credentials itself,
//! so no key is written to a CLI's command line or config.
use tiny_core::agent::acp::ExternalMcpServer;
use tiny_core::agent::launch::{granted, revision, server_connector};
use tiny_core::config::{AuthKind, McpTransport};

use crate::app::App;

impl App {
    /// Every `[mcp.servers]` entry with `enabled = true`, when `[cli_chat] mcp_servers`
    /// allows it.
    pub(super) fn cli_mcp_servers(&mut self) -> Vec<ExternalMcpServer> {
        if !self.config.cli_chat.mcp_servers {
            return Vec::new();
        }
        let Ok(exe) = std::env::current_exe() else {
            return Vec::new();
        };
        let mut servers = Vec::new();
        for (id, spec) in &self.config.mcp.servers {
            // As for a named profile: only a server switched on in Settings, never one whose
            // `enabled` was left out of the file.
            if !granted(None, id, spec) || spec.enabled != Some(true) {
                continue;
            }
            let mut connector = server_connector(&exe, &self.home, id, spec);
            // A remote server keyed by an environment variable goes through the same local
            // relay the Tiny Agent keeps for it.
            if spec.transport == McpTransport::StreamableHttp && spec.auth == AuthKind::Env {
                let key = format!("{id}:{}", revision(spec));
                let relay = match self.agent.acp.relays.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        match tiny_core::agent::mcp_relay::Relay::start(
                            &self.home,
                            id.clone(),
                            spec.clone(),
                        ) {
                            Ok(relay) => entry.insert(relay),
                            Err(_) => continue,
                        }
                    }
                };
                connector.env.push((
                    "TINYEDITOR_MCP_RELAY".into(),
                    relay.endpoint.to_string_lossy().into_owned(),
                ));
            }
            servers.push(connector);
        }
        servers
    }
}
