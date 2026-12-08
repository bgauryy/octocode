//! Discover workspace definitions without executing them. Bind each consent to a revision.
use super::{Catalog, ExternalMcpServer, State, binding, client};
use crate::workspace_mcp::{WorkspaceServer, inspect};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Mutex,
};

pub(super) const CONNECT: &str = "connect_workspace_mcp";

#[derive(Default)]
pub(super) struct Servers {
    pub(super) available: BTreeMap<String, WorkspaceServer>,
    connected: BTreeSet<String>,
}
impl Servers {
    pub(super) fn definition(&self) -> Option<Value> {
        let ids: Vec<_> = self
            .available
            .keys()
            .filter(|id| !self.connected.contains(*id))
            .collect();
        if ids.is_empty() {
            return None;
        }
        Some(json!({"type":"function","function":{"name":CONNECT,
            "description":"Connect a declared workspace MCP server for this turn when its tools are needed. The user reviews its command or URL before launch. Use its advertised tools in a subsequent request.",
            "parameters":{"type":"object","properties":{"server":{"type":"string","enum":ids}},"required":["server"],"additionalProperties":false}
        }}))
    }
}
impl Catalog {
    pub(in crate::direct) fn discover_workspace(
        &mut self,
        cwd: &Path,
        update: &mut super::super::workspace_tools::HostUpdate,
    ) -> Result<()> {
        let (servers, notices) = match inspect(cwd) {
            Ok(catalog) => (catalog.servers, catalog.notices),
            Err(_) => (
                Vec::new(),
                vec!["Could not read workspace MCP configuration.".into()],
            ),
        };
        for notice in notices {
            update(
                json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":format!("{notice}\n")}}),
            )?;
        }
        self.workspace.available = servers
            .into_iter()
            .map(|server| (server.id.clone(), server))
            .collect();
        Ok(())
    }
    pub(in crate::direct) fn workspace_connections(&self) -> usize {
        self.workspace.connected.len()
    }
    fn workspace_server(&self, name: &str) -> Option<&str> {
        let server = self
            .tools
            .get(name)
            .map(|tool| tool.server.as_str())
            .or_else(|| self.skills.server(name))?;
        server.strip_prefix("workspace/")
    }
    pub(in crate::direct) fn is_workspace_call(&self, name: &str) -> bool {
        name == CONNECT || self.workspace_server(name).is_some()
    }
    pub(in crate::direct) fn workspace_call(
        &mut self,
        name: &str,
        args: &Value,
        cwd: &Path,
        state: &Mutex<State>,
    ) -> Result<Value> {
        let id = if name == CONNECT {
            ensure!(
                args.as_object().is_some_and(|args| args.len() == 1),
                "Expected one workspace server ID"
            );
            args["server"]
                .as_str()
                .context("Select a workspace MCP server")?
        } else {
            self.workspace_server(name)
                .context("Unknown workspace MCP tool")?
        };
        let id = id.to_owned();
        let expected = self
            .workspace
            .available
            .get(&id)
            .context("Unknown workspace MCP server")?;
        ensure!(
            inspect(cwd)?
                .servers
                .iter()
                .any(|server| server.id == id && server.revision == expected.revision),
            "Workspace MCP configuration changed. Start a new turn to review it."
        );
        binding::authorize(state)?;
        if name != CONNECT {
            return self.call(name, args, state);
        }
        ensure!(
            !self.workspace.connected.contains(&id),
            "Server already connected this turn"
        );
        let origin = format!("workspace/{id}");
        let wrapper = ExternalMcpServer {
            name: origin.clone(),
            command: std::env::current_exe()?
                .to_str()
                .context("Invalid Tinyeditor executable path")?
                .into(),
            args: vec![
                "--workspace-mcp-server".into(),
                id.clone(),
                expected.revision.clone(),
                cwd.to_str().context("Invalid workspace path")?.into(),
            ],
            env: Vec::new(),
        };
        let mut peer = client::Client::start(&wrapper, cwd)?;
        peer.http = expected.http;
        let previous_bytes = self.bytes;
        if let Err(error) = self.register(peer, &origin, state) {
            // Discard a partial, paginated catalog before another server can occupy its slot.
            self.tools.retain(|_, tool| tool.server != origin);
            self.bytes = previous_bytes;
            return Err(error);
        }
        self.workspace.connected.insert(id);
        Ok(
            json!({"content":[{"type":"text","text":format!("Connected {origin}. Its advertised tools are available for this turn.")}]}),
        )
    }
}
