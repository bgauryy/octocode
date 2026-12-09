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

pub(in crate::agent) const CONNECT: &str = "connect_workspace_mcp";

#[derive(Default)]
pub(super) struct Servers {
    pub(super) available: BTreeMap<String, WorkspaceServer>,
    connected: BTreeSet<String>,
}
impl Servers {
    pub(super) fn disconnected(&self) -> impl Iterator<Item = &String> {
        self.available
            .keys()
            .filter(|id| !self.connected.contains(*id))
    }
}
impl Catalog {
    pub(in crate::agent) fn discover_workspace(
        &mut self,
        cwd: &Path,
        update: &mut super::super::HostUpdate,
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
    fn workspace_server(&self, name: &str) -> Option<&str> {
        let server = self
            .tools
            .get(name)
            .map(|tool| tool.server.as_str())
            .or_else(|| self.skills.server(name))?;
        server.strip_prefix("workspace/")
    }
    pub(in crate::agent) fn is_workspace_call(&self, name: &str) -> bool {
        name == CONNECT || self.workspace_server(name).is_some()
    }
    pub(in crate::agent) fn workspace_call(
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
            return self.invoke(name, args, state);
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
        if let Err(error) = self.register(peer, &origin, &wrapper.args[2], state) {
            // Discard a partial, paginated catalog before another server can occupy its slot.
            self.receipts.remove_server(&origin);
            self.server_instructions.remove(&origin);
            self.tools.retain(|_, tool| tool.server != origin);
            self.bytes = previous_bytes;
            return Err(error);
        }
        self.workspace.connected.insert(id);
        Ok(
            json!({"content":[{"type":"text","text":format!("Connected {origin}. Use mcp with type=list to find its tools this turn.")}]}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_servers_are_listed_without_connecting_them() {
        let mut catalog = Catalog::default();
        catalog.workspace.available.insert(
            "docs".into(),
            WorkspaceServer {
                id: "docs".into(),
                revision: "v1".into(),
                preview: "Reviewed workspace server".into(),
                http: false,
            },
        );
        assert_eq!(
            catalog.list_mcp(&json!({})).unwrap()["servers"],
            json!([{"server":"workspace/docs","connected":false}])
        );
        assert_eq!(
            catalog.mcp_connect_args(&json!({"server":"workspace/docs"})),
            Some(json!({"server":"docs"}))
        );
        assert_eq!(
            catalog.mcp_connect_args(&json!({"server":"docs"})),
            Some(json!({"server":"docs"}))
        );
        let call = json!({"server":"workspace/docs","tool":"lookup"});
        assert!(
            catalog
                .resolve_mcp(&call)
                .unwrap_err()
                .to_string()
                .contains("List this workspace server")
        );
        catalog.workspace.connected.insert("docs".into());
        catalog.connected_servers.insert("workspace/docs".into());
        assert_eq!(
            catalog.list_mcp(&json!({})).unwrap()["servers"],
            json!([{"server":"workspace/docs","connected":true}])
        );
        assert!(catalog.mcp_connect_args(&call).is_none());
    }
}
