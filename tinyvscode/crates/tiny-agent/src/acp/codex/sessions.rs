//! Persist the server's own threads in a private account/workspace-specific Codex home.
//! Only an acknowledged thread ID gets a local binding. The binding also serializes local writers.
use super::{Result, Value, json};
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};
pub(super) struct ThreadLock(File);
impl Drop for ThreadLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(super) struct Sessions {
    pub home: PathBuf,
    pub allowed: Value,
}

impl Sessions {
    pub fn open(
        scope: &Path,
        secret: &str,
        approved: &[crate::acp::ExternalMcpServer],
    ) -> Result<Self> {
        let digest = Sha256::digest(secret.as_bytes());
        let scope_id = digest
            .iter()
            .fold(String::with_capacity(64), |mut out, byte| {
                use std::fmt::Write as _;
                write!(out, "{byte:02x}").expect("writing to a String succeeds");
                out
            });
        let home = scope.join("codex").join(scope_id);
        let mut dir = fs::DirBuilder::new();
        dir.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            dir.mode(0o700);
        }
        dir.create(home.join("bindings"))?;
        ensure!(
            fs::symlink_metadata(&home)?.is_dir()
                && fs::symlink_metadata(home.join("bindings"))?.is_dir(),
            "Invalid Codex state directory"
        );
        let exe = std::env::current_exe()?;
        let socket = std::env::var_os(crate::socket::SOCKET_ENV).map(PathBuf::from);
        let allowed = crate::acp::build_mcp_servers(
            socket.as_ref().map(|_| exe.as_path()),
            socket.as_deref(),
            approved,
        );
        Ok(Self { home, allowed })
    }
    pub(super) fn path(&self, id: &str) -> Result<PathBuf> {
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "Invalid Codex thread identity"
        );
        Ok(self.home.join("bindings").join(format!("{id}.thread")))
    }
    pub fn bound(&self, id: &str) -> bool {
        self.path(id)
            .ok()
            .and_then(|p| fs::symlink_metadata(p).ok())
            .is_some_and(|m| m.is_file())
    }
    pub fn lock(&self, id: &str, create: bool) -> Result<ThreadLock> {
        let path = self.path(id)?;
        ensure!(create || self.bound(id), "Unknown Codex thread binding");
        let mut opts = File::options();
        opts.read(true).write(true).create_new(create);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            opts.mode(0o600);
        }
        let file = opts.open(path)?;
        file.try_lock()
            .context("Chat is active in another Codex client")?;
        Ok(ThreadLock(file))
    }

    pub fn config(&self, requested: &Value) -> Result<Value> {
        let mut servers = serde_json::Map::new();
        let allowed = self
            .allowed
            .as_array()
            .context("Invalid approved MCP catalog")?;
        for row in requested.as_array().into_iter().flatten() {
            let Some(item) = allowed.iter().find(|item| *item == row) else {
                continue;
            };
            let name = item["name"].as_str().context("Invalid MCP name")?;
            let mut env = serde_json::Map::new();
            for value in item["env"].as_array().into_iter().flatten() {
                env.insert(
                    value["name"]
                        .as_str()
                        .context("Invalid MCP environment")?
                        .into(),
                    value["value"].clone(),
                );
            }
            servers.insert(
                name.into(),
                json!({"command":item["command"],"args":item["args"],"env":env}),
            );
        }
        Ok(json!({"openai_base_url":"https://api.openai.com/v1","mcp_servers":servers}))
    }
}

pub(super) fn replay(thread: &Value, key: &str, secret: &str) -> super::bridge::Output {
    let mut messages = Vec::new();
    for turn in thread["turns"].as_array().into_iter().flatten() {
        for item in turn["items"].as_array().into_iter().flatten() {
            let mut chunk = |kind: &str, text: &str| {
                messages.push((super::bridge::To::Editor,json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":key,"update":{"sessionUpdate":kind,"content":{"type":"text","text":text.replace(secret,"[redacted]")}}}})));
            };
            match item["type"].as_str() {
                Some("agentMessage") => {
                    if let Some(text) = item["text"].as_str() {
                        chunk("agent_message_chunk", text);
                    }
                }
                Some("userMessage") => {
                    for block in item["content"].as_array().into_iter().flatten() {
                        if block["type"] == "text"
                            && let Some(text) = block["text"].as_str()
                        {
                            chunk("user_message_chunk", text);
                        }
                    }
                }
                Some("reasoning") => {
                    let text = item["summary"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if !text.is_empty() {
                        chunk("agent_thought_chunk", &text);
                    }
                }
                _ => {
                    if let Some(update) = super::bridge::display::tool(item, true, secret) {
                        messages.push(super::bridge::display::notify(key, &update));
                    }
                }
            }
        }
    }
    messages
}
