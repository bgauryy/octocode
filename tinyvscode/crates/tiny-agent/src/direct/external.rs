//! Only personally approved Tinyeditor wrapper commands may populate this turn's MCP catalog.
mod client;
#[cfg(test)]
mod tests;
use super::{MAX_CONTEXT_BYTES, State, binding};
use crate::acp::ExternalMcpServer;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Mutex,
};

#[derive(Default)]
pub(super) struct Catalog {
    servers: Vec<client::Client>,
    tools: BTreeMap<String, Tool>,
    bytes: usize,
}

struct Tool {
    index: usize,
    server: String,
    name: String,
    definition: Value,
}

fn function_name(server: &str, name: &str) -> String {
    let raw = format!("mcp__{server}__{name}");
    let mut hash = Sha256::new();
    hash.update(server.as_bytes());
    hash.update([0]);
    hash.update(name.as_bytes());
    let hash = hash.finalize();
    let mut safe = raw
        .chars()
        .take(43)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    safe.push('_');
    for byte in &hash[..10] {
        write!(safe, "{byte:02x}").expect("writing to a String succeeds");
    }
    safe
}

impl Catalog {
    pub fn connect(
        servers: &[ExternalMcpServer],
        cwd: &Path,
        state: &Mutex<State>,
    ) -> Result<Self> {
        let exe = std::env::current_exe()?;
        let mut catalog = Self::default();
        for spec in servers {
            ensure!(
                Path::new(&spec.command) == exe
                    && spec.args.len() == 4
                    && spec.args[0] == "--mcp-server"
                    && spec.args[1] == spec.name
                    && spec
                        .env
                        .iter()
                        .all(|(name, _)| name == "TINYEDITOR_MCP_RELAY"),
                "Unrecognized MCP wrapper"
            );
            binding::authorize(state)?;
            let peer = client::Client::start(spec, cwd)?;
            catalog.register(peer, &spec.name, state)?;
        }
        Ok(catalog)
    }

    fn register(
        &mut self,
        mut peer: client::Client,
        server: &str,
        state: &Mutex<State>,
    ) -> Result<()> {
        let result=peer.request("initialize",json!({"protocolVersion":crate::mcp::SUPPORTED_VERSIONS[0],"capabilities":{},"clientInfo":{"name":"tinyeditor","version":env!("CARGO_PKG_VERSION")}}),state)?;
        ensure!(
            result["protocolVersion"]
                .as_str()
                .is_some_and(|v| crate::mcp::SUPPORTED_VERSIONS.contains(&v)),
            "Unsupported MCP protocol"
        );
        peer.notify("notifications/initialized", state)?;
        if !result["capabilities"]["tools"].is_object() {
            return Ok(());
        }
        let mut seen = BTreeSet::new();
        let mut params = json!({});
        loop {
            binding::authorize(state)?;
            let page = peer.request("tools/list", params, state)?;
            for tool in page["tools"].as_array().context("Invalid MCP tools list")? {
                self.insert(server, tool)?;
            }
            let Some(cursor) = page["nextCursor"].as_str() else {
                break;
            };
            ensure!(
                !cursor.is_empty() && seen.insert(cursor.to_owned()),
                "Invalid MCP tool list continuation"
            );
            self.bytes += cursor.len();
            ensure!(
                self.bytes <= MAX_CONTEXT_BYTES / 2,
                "MCP tool catalogs exceed the model context allowance"
            );
            params = json!({"cursor":cursor});
        }
        self.servers.push(peer);
        Ok(())
    }

    fn insert(&mut self, server: &str, tool: &Value) -> Result<()> {
        let name = tool["name"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            .context("Invalid MCP tool name")?;
        let schema = &tool["inputSchema"];
        ensure!(
            schema.is_object() && schema["type"] == "object",
            "Unsupported MCP tool input schema"
        );
        let key = function_name(server, name);
        let description = format!(
            "MCP server {server}, tool {name}. {}",
            tool["description"].as_str().unwrap_or_default()
        );
        let definition = json!({"type":"function","function":{"name":key,"description":description,"parameters":schema}});
        self.bytes += definition.to_string().len();
        ensure!(
            self.bytes <= MAX_CONTEXT_BYTES / 2,
            "MCP tool catalogs exceed the model context allowance"
        );
        ensure!(!self.tools.contains_key(&key), "Duplicate MCP tool name");
        self.tools.insert(
            key,
            Tool {
                index: self.servers.len(),
                server: server.into(),
                name: name.into(),
                definition,
            },
        );
        Ok(())
    }

    pub fn definitions(&self) -> impl Iterator<Item = Value> + '_ {
        self.tools.values().map(|t| t.definition.clone())
    }
    pub fn target(&self, name: &str, args: &Value) -> Option<String> {
        self.tools
            .get(name)
            .map(|t| format!("MCP server {} · {}\nArguments: {args}", t.server, t.name))
    }
    pub fn call(&mut self, name: &str, args: &Value, state: &Mutex<State>) -> Result<Value> {
        let tool = self
            .tools
            .get(name)
            .context("Unadvertised external MCP tool")?;
        ensure!(args.is_object(), "MCP tool arguments must be an object");
        binding::authorize(state)?;
        self.servers[tool.index].request(
            "tools/call",
            json!({"name":tool.name,"arguments":args}),
            state,
        )
    }
}
