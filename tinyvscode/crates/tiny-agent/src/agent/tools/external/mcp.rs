//! Stable model operations for MCP. Provider declarations never include per-server schemas.
use super::{Catalog, State, workspace::CONNECT};
use crate::acp::mcp_catalog::EDITOR;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, sync::Mutex};

const PAGE: usize = 8;

impl Catalog {
    pub(in crate::agent) fn needs_workspace_connection(&self, args: &Value) -> bool {
        self.workspace_server_id(args)
            .is_some_and(|id| self.workspace.disconnected().any(|pending| pending == id))
    }

    fn canonical_server<'a>(&self, raw: &'a str) -> std::borrow::Cow<'a, str> {
        if self.connected_servers.contains(raw) || raw == EDITOR || raw.starts_with("workspace/") {
            std::borrow::Cow::Borrowed(raw)
        } else if self.workspace.available.contains_key(raw) {
            std::borrow::Cow::Owned(format!("workspace/{raw}"))
        } else {
            std::borrow::Cow::Borrowed(raw)
        }
    }

    fn workspace_server_id<'a>(&self, args: &'a Value) -> Option<&'a str> {
        let raw = args["server"].as_str()?;
        if let Some(id) = raw.strip_prefix("workspace/") {
            return self.workspace.available.contains_key(id).then_some(id);
        }
        (!self.connected_servers.contains(raw)
            && raw != EDITOR
            && self.workspace.available.contains_key(raw))
        .then_some(raw)
    }

    pub(in crate::agent) fn workspace_revision(&self, args: &Value) -> Option<&str> {
        let id = self.workspace_server_id(args)?;
        Some(self.workspace.available.get(id)?.revision.as_str())
    }

    pub(in crate::agent) fn mcp_connect_args(&self, args: &Value) -> Option<Value> {
        self.needs_workspace_connection(args)
            .then(|| json!({"server":self.workspace_server_id(args)}))
    }

    pub(in crate::agent) fn mcp_connect_and_list(
        &mut self,
        args: &Value,
        cwd: &Path,
        state: &Mutex<State>,
    ) -> Result<Value> {
        if let Some(connect) = self.mcp_connect_args(args) {
            self.workspace_call(CONNECT, &connect, cwd, state)?;
        }
        self.list_mcp(args)
    }

    pub(in crate::agent) fn list_mcp(&self, args: &Value) -> Result<Value> {
        let query = args["query"].as_str().unwrap_or("").to_lowercase();
        let offset = usize::try_from(args["offset"].as_u64().unwrap_or(0))?;
        if let Some(raw_server) = args["server"].as_str() {
            let server_cow = self.canonical_server(raw_server);
            let server = server_cow.as_ref();
            let mut tools: BTreeMap<&str, &Value> = self
                .tools
                .values()
                .filter(|tool| tool.server == server)
                .map(|tool| (tool.name.as_str(), &tool.definition))
                .collect();
            for (name, definition) in self.skills.operations(server) {
                tools.entry(name).or_insert(definition);
            }
            ensure!(
                self.connected_servers.contains(server) || (server == EDITOR && !tools.is_empty()),
                "Unknown MCP server"
            );
            let matches = tools.into_iter().filter_map(|(name, definition)| {
                let function = &definition["function"];
                matches_query(&query, name, &function["description"]).then_some((name, function))
            });
            let mut result = page(
                "tools",
                offset,
                matches,
                |(name, f)| json!({"name":name,"description":f["description"],"inputSchema":f["parameters"],"revision":self.tools.values().find(|tool| tool.server == server && tool.name == name).map(|tool| &tool.revision)}),
            );
            if let Some(inst) = self.server_instructions.get(server) {
                result["instructions"] = json!(inst);
            }
            if let Some(revision) = self.workspace_revision(args) {
                result["serverRevision"] = json!(revision);
            }
            Ok(result)
        } else {
            let mut servers: BTreeMap<_, _> = self
                .connected_servers
                .iter()
                .map(|id| (id.clone(), true))
                .collect();
            if self.tools.values().any(|tool| tool.peer.is_none()) {
                servers.insert(EDITOR.to_owned(), true);
            }
            for id in self.workspace.disconnected() {
                servers.insert(format!("workspace/{id}"), false);
            }
            let matches = servers
                .into_iter()
                .filter(|(id, _)| matches_query(&query, id, &Value::Null));
            Ok(page("servers", offset, matches, |(id, connected)| {
                let mut row = json!({"server":id,"connected":connected});
                if let Some(inst) = self.server_instructions.get(&id) {
                    row["instructions"] = json!(inst);
                }
                row
            }))
        }
    }

    pub(in crate::agent) fn resolve_mcp(&self, args: &Value) -> Result<&str> {
        let raw_server = args["server"].as_str().context("Missing MCP server")?;
        let server_cow = self.canonical_server(raw_server);
        let server = server_cow.as_ref();
        let tool = args["tool"].as_str().context("Missing MCP tool")?;
        ensure!(
            !self.needs_workspace_connection(args),
            "List this workspace server's tools before calling it"
        );
        self.tools
            .iter()
            .find(|(_, t)| t.server == server && t.name == tool)
            .map(|(key, _)| key.as_str())
            .or_else(|| self.skills.resolve(server, tool))
            .context("Unknown tool on this MCP server")
    }

    pub(in crate::agent) fn validate_mcp(&self, name: &str, args: &Value) -> Result<()> {
        let schema = self
            .tools
            .get(name)
            .map(|tool| &tool.definition)
            .or_else(|| self.skills.definition(name))
            .context("Unknown MCP tool")?;
        crate::tools::validate(&schema["function"]["parameters"], args, "arguments")
            .map_err(anyhow::Error::msg)
    }
}

fn matches_query(query: &str, name: &str, description: &Value) -> bool {
    let text = format!("{name} {}", description.as_str().unwrap_or("")).to_lowercase();
    query.split_whitespace().all(|term| text.contains(term))
}

fn page<T>(
    field: &str,
    offset: usize,
    rows: impl Iterator<Item = T>,
    render: impl Fn(T) -> Value,
) -> Value {
    let mut matches = rows.skip(offset);
    let values: Vec<_> = matches.by_ref().take(PAGE).map(render).collect();
    let next = offset + values.len();
    let mut output = json!({(field):values});
    if matches.next().is_some() {
        output["nextOffset"] = json!(next);
    }
    output
}
