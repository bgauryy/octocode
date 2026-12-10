//! Only personally approved Tinyeditor wrapper commands may populate this turn's MCP catalog.
mod client;
mod mcp;
mod negotiation;
mod policy;
mod prompt_catalog;
pub(in crate::agent) mod receipts;
mod skills;
#[cfg(test)]
mod tests;
pub(in crate::agent) mod workspace;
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
pub(in crate::agent) struct Catalog {
    servers: Vec<client::Client>,
    connected_servers: BTreeSet<String>,
    server_instructions: BTreeMap<String, String>,
    tools: BTreeMap<String, Tool>,
    bytes: usize,
    skills: skills::Registry,
    receipts: receipts::Receipts,
    workspace: workspace::Servers,
    /// Host-offered built-ins (`ocr`) the editor's `tools/list` named.
    editor_offered: Vec<String>,
}

struct Tool {
    peer: Option<usize>,
    server: String,
    name: String,
    raw_description: String,
    revision: String,
    read_only: bool,
    idempotent: bool,
    definition: Value,
}

pub(super) fn clean_mcp_text(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect::<String>()
        .trim()
        .to_owned()
}

pub(super) fn tool_revision(binding: &str, definition: &Value) -> String {
    let mut hash = Sha256::new();
    hash.update(binding.as_bytes());
    hash.update([0]);
    hash.update(definition.to_string().as_bytes());
    hex::encode(hash.finalize())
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
    safe.push_str(&hex::encode(&hash[..10]));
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
            catalog.register(peer, &spec.name, &spec.args[2], state)?;
        }
        Ok(catalog)
    }

    fn register(
        &mut self,
        mut peer: client::Client,
        server: &str,
        revision: &str,
        state: &Mutex<State>,
    ) -> Result<()> {
        let result = peer.negotiate(state)?;
        if let Some(inst) = result["instructions"]
            .as_str()
            .map(clean_mcp_text)
            .filter(|s| !s.is_empty())
        {
            let capped: String = inst.chars().take(8 * 1024).collect();
            self.bytes += capped.len();
            ensure!(
                self.bytes <= MAX_CONTEXT_BYTES / 2,
                "MCP tool catalogs exceed the model context allowance"
            );
            self.server_instructions.insert(server.to_owned(), capped);
        }
        let skills = peer.modern
            && result["capabilities"]["resources"].is_object()
            && result["capabilities"]["extensions"]["io.modelcontextprotocol/skills"].is_object();
        if !result["capabilities"]["tools"].is_object() {
            self.connected_servers.insert(server.to_owned());
            if skills {
                self.skills
                    .register(server, self.servers.len(), &mut self.receipts, revision);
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
                self.insert(server, tool, Some(self.servers.len()), revision)?;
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
            self.skills
                .register(server, self.servers.len(), &mut self.receipts, revision);
        }
        self.connected_servers.insert(server.to_owned());
        self.servers.push(peer);
        Ok(())
    }

    fn insert(
        &mut self,
        server: &str,
        tool: &Value,
        peer: Option<usize>,
        revision: &str,
    ) -> Result<()> {
        let name = tool["name"]
            .as_str()
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            .context("Invalid MCP tool name")?;
        let schema = &tool["inputSchema"];
        ensure!(
            schema.is_object() && schema["type"] == "object",
            "Unsupported MCP tool input schema"
        );
        let key = if peer.is_some() {
            function_name(server, name)
        } else if name.len() <= 64
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        {
            name.to_owned()
        } else {
            // Reserve a provider-safe plugin namespace distinct from external MCP aliases.
            let hashed = function_name(server, name);
            format!("plugin__{}", &hashed[hashed.len() - 20..])
        };
        let raw_desc = clean_mcp_text(tool["description"].as_str().unwrap_or_default());
        let read_only = tool["annotations"]["readOnlyHint"].as_bool() == Some(true);
        let idempotent = tool["annotations"]["idempotentHint"].as_bool() != Some(false);
        let definition = json!({"type":"function","function":{"name":key,"description":&raw_desc,"parameters":schema}});
        self.bytes += definition.to_string().len();
        ensure!(
            self.bytes <= MAX_CONTEXT_BYTES / 2,
            "MCP tool catalogs exceed the model context allowance"
        );
        ensure!(!self.tools.contains_key(&key), "Duplicate MCP tool name");
        let rev_digest = tool_revision(revision, &definition);
        if peer.is_some() {
            self.receipts.insert_digest(&key, server, name, &rev_digest);
        }
        self.tools.insert(
            key,
            Tool {
                peer,
                server: server.into(),
                name: name.into(),
                raw_description: raw_desc,
                revision: rev_digest,
                read_only,
                idempotent,
                definition,
            },
        );
        Ok(())
    }

    /// Records the host-offered built-ins (`ocr`) the editor listed; restricted turns read only this.
    pub fn register_editor_offered(&mut self, list: &Value) {
        self.editor_offered = list["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry["name"].as_str())
            .filter(|name| crate::tools::find(name).is_some_and(|spec| spec.host_offered))
            .map(str::to_owned)
            .collect();
    }

    /// Whether the editor offers the host-dependent built-in `name` on this machine.
    pub fn editor_offers(&self, name: &str) -> bool {
        self.editor_offered.iter().any(|offered| offered == name)
    }

    pub fn register_editor(&mut self, list: &Value) -> Result<()> {
        self.register_editor_offered(list);
        for entry in list["tools"]
            .as_array()
            .context("Invalid editor tool catalog")?
        {
            if entry["name"]
                .as_str()
                .and_then(crate::plugin_tools::split_mcp_plugin_tool)
                .is_some()
            {
                self.insert(crate::acp::mcp_catalog::EDITOR, entry, None, "")?;
            }
        }
        Ok(())
    }

    pub fn editor_name(&self, name: &str) -> Option<&str> {
        self.tools
            .get(name)
            .filter(|tool| tool.peer.is_none())
            .map(|tool| tool.name.as_str())
    }

    pub fn is_skill(&self, name: &str) -> bool {
        self.skills.has(name)
    }

    pub(in crate::agent) fn tool_revision(&self, name: &str) -> Option<&str> {
        self.tools
            .get(name)
            .map(|t| t.revision.as_str())
            .or_else(|| self.receipts.revision(name))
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
        if let Some(plugin) = self.editor_name(name) {
            return Some(format!("Editor plugin {plugin}\nArguments: {args}"));
        }
        self.tools
            .get(name)
            .map(|t| format!("MCP server {} · {}\nArguments: {args}", t.server, t.name))
    }
    pub fn invoke(&mut self, name: &str, args: &Value, state: &Mutex<State>) -> Result<Value> {
        if self.skills.has(name) {
            return self.skills.call(name, args, &mut self.servers, state);
        }
        let tool = self
            .tools
            .get(name)
            .context("Unadvertised external MCP tool")?;
        ensure!(args.is_object(), "MCP tool arguments must be an object");
        binding::authorize(state)?;
        self.servers[tool.peer.context("Expected an external MCP tool")?].request(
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
