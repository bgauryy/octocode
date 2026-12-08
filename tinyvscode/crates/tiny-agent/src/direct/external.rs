//! Only personally approved Tinyeditor wrapper commands may populate this turn's MCP catalog.
mod client;
mod negotiation;
mod skills;
#[cfg(test)]
mod tests;
mod workspace;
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
    skills: skills::Registry,
    workspace: workspace::Servers,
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
        http_servers: &[String],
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
            let mut peer = client::Client::start(spec, cwd)?;
            peer.http = http_servers.contains(&spec.name);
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
        let result = peer.negotiate(state)?;
        let skills = peer.modern
            && result["capabilities"]["resources"].is_object()
            && result["capabilities"]["extensions"]["io.modelcontextprotocol/skills"].is_object();
        if !result["capabilities"]["tools"].is_object() {
            if skills {
                self.skills.register(server, self.servers.len());
                self.servers.push(peer);
            }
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
        if skills {
            self.skills.register(server, self.servers.len());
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
        self.tools
            .values()
            .map(|t| t.definition.clone())
            .chain(self.skills.definitions())
            .chain(self.workspace.definition())
    }
    pub fn is_skill(&self, name: &str) -> bool {
        self.skills.has(name)
    }
    pub fn target(&self, name: &str, args: &Value) -> Option<String> {
        if name == workspace::CONNECT {
            let id = args["server"].as_str()?;
            return self
                .workspace
                .available
                .get(id)
                .map(|server| server.preview.clone());
        }
        if let Some(title) = self.skills.target(name, args) {
            return Some(title);
        }
        self.tools
            .get(name)
            .map(|t| format!("MCP server {} · {}\nArguments: {args}", t.server, t.name))
    }
    pub fn call(&mut self, name: &str, args: &Value, state: &Mutex<State>) -> Result<Value> {
        if self.skills.has(name) {
            return self.skills.call(name, args, &mut self.servers, state);
        }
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

/// Explicit settings inspection of a pinned personal MCP wrapper. Only the first tool page is read.
pub fn probe_server(
    home: &Path,
    id: &str,
    revision: &str,
    key_env: Option<&str>,
    http: bool,
) -> Result<String> {
    let spec = ExternalMcpServer {
        name: id.to_owned(),
        command: std::env::current_exe()?.to_string_lossy().into_owned(),
        args: vec![
            "--test-mcp-server".to_owned(),
            id.to_owned(),
            revision.to_owned(),
            home.to_string_lossy().into_owned(),
        ],
        env: key_env
            .into_iter()
            .filter_map(|key| std::env::var(key).ok().map(|v| (key.to_owned(), v)))
            .collect(),
    };
    let mut peer = client::Client::start(&spec, home)?;
    peer.http = http;
    let state = Mutex::new(State::default());
    let result = peer.negotiate(&state)?;
    let caps = result["capabilities"]
        .as_object()
        .context("Invalid MCP capabilities")?;
    let protocol = if peer.modern {
        crate::mcp::MODERN_VERSION
    } else {
        result["protocolVersion"]
            .as_str()
            .context("Missing MCP protocol version")?
    };
    let known = ["tools", "resources", "prompts", "logging", "completions"]
        .into_iter()
        .filter(|key| caps.contains_key(*key))
        .collect::<Vec<_>>()
        .join(", ");
    let mut description = format!("MCP {protocol} · capabilities: {known}");
    if caps.get("tools").is_some_and(Value::is_object) {
        let reply = peer.raw_request(
            "tools/list",
            json!({}),
            &state,
            Some(std::time::Instant::now() + std::time::Duration::from_secs(8)),
        )?;
        let page = reply
            .get("result")
            .context("MCP tool listing was refused")?;
        ensure!(
            !peer.modern || page.get("resultType").is_none_or(|kind| kind == "complete"),
            "Unsupported MCP result type"
        );
        let count = page["tools"]
            .as_array()
            .context("Invalid tools list")?
            .len();
        write!(&mut description, " · {count} tools")?;
        if page["nextCursor"].is_string() {
            description.push_str(" on the first page");
        }
    }
    Ok(description)
}
