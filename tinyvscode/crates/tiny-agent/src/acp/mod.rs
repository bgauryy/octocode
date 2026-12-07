//! Client for the Agent Client Protocol (`ACP` v1) over child-process `stdio`.
//!
//! Starts the configured agent command (`[agent] protocol = "acp"`), sends `initialize` and
//! `session/new` (wiring `tinyeditor --mcp` as an `MCP` server so the agent gets `search`,
//! `edit`, `open`, `context`, and `notify` too), streams `session/update` chunks and tool
//! calls, and serves `fs/read_text_file`, `fs/write_text_file`, and `session/request_permission`.

mod types;
mod worker;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};

pub use types::{
    AcpCapabilities, AcpEvent, FsAccess, PermissionOption, SessionSummary, ToolUpdate,
};
use worker::{PendingKind, Shared, read_stderr, read_stdout, split_command};

/// Parameters used to launch an `ACP` agent child process for one workspace root.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// Command line from `[agent] command` (for example `"cursor-agent acp"`).
    pub command: String,
    /// Workspace root folder (`cwd` of the child process and `session/new`).
    pub root: PathBuf,
    /// Absolute path to the running `tinyeditor` executable for `--mcp`, when available.
    pub proxy_exe: Option<PathBuf>,
    /// Window `MCP` socket path (`TINYEDITOR_SOCKET`), when listening.
    pub socket: Option<PathBuf>,
}

/// Handle to a running `ACP` child agent. Dropping it closes `stdin` and terminates the child.
pub struct AcpClient {
    child: Child,
    root: PathBuf,
    mcp_servers: Value,
    shared: Arc<Mutex<Shared>>,
}

impl AcpClient {
    /// Spawns the `ACP` child process and immediately sends the `initialize` request.
    pub fn spawn(
        options: SpawnOptions,
        mut fs: Box<dyn FsAccess>,
        on_event: impl Fn(AcpEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let Some((program, args)) = split_command(&options.command) else {
            bail!("`[agent] command` is empty");
        };
        let mut cmd = Command::new(&program);
        cmd.args(&args)
            .current_dir(&options.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(sock) = &options.socket {
            cmd.env("TINYEDITOR_SOCKET", sock);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("could not start ACP agent `{program}`"))?;
        let stdin = child.stdin.take().context("missing child stdin")?;
        let stdout = child.stdout.take().context("missing child stdout")?;
        let stderr = child.stderr.take().context("missing child stderr")?;

        let shared = Arc::new(Mutex::new(Shared {
            stdin: Some(stdin),
            next_id: 1,
            pending: HashMap::new(),
            permissions: HashMap::new(),
            next_perm: 0,
            stderr_tail: VecDeque::new(),
        }));

        {
            let shared_err = Arc::clone(&shared);
            std::thread::spawn(move || read_stderr(stderr, &shared_err));
        }
        {
            let shared_out = Arc::clone(&shared);
            let root = options.root.clone();
            let emit: Arc<dyn Fn(AcpEvent) + Send + Sync> = Arc::new(on_event);
            std::thread::spawn(move || {
                read_stdout(stdout, &root, &shared_out, fs.as_mut(), emit.as_ref());
            });
        }

        let mcp_servers =
            build_mcp_servers(options.proxy_exe.as_deref(), options.socket.as_deref());
        let client = Self {
            child,
            root: options.root,
            mcp_servers,
            shared,
        };
        client.send_initialize()?;
        Ok(client)
    }

    fn send_initialize(&self) -> Result<()> {
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": {
                    "readTextFile": true,
                    "writeTextFile": true
                }
            },
            "clientInfo": {
                "name": "tinyeditor",
                "version": env!("CARGO_PKG_VERSION")
            }
        });
        let ok =
            self.shared.lock().ok().is_some_and(|mut g| {
                g.send_request("initialize", &params, PendingKind::Initialize)
            });
        if !ok {
            bail!("could not write ACP `initialize` request");
        }
        Ok(())
    }

    /// Starts a fresh `ACP` session (`session/new`) wired to this window's `MCP` server.
    pub fn new_session(&self) -> Result<()> {
        let params = json!({
            "cwd": self.root.to_string_lossy(),
            "mcpServers": self.mcp_servers,
        });
        let ok =
            self.shared.lock().ok().is_some_and(|mut g| {
                g.send_request("session/new", &params, PendingKind::SessionNew)
            });
        if !ok {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }

    /// Requests the agent's saved sessions for this workspace (`session/list`).
    pub fn list_sessions(&self) -> Result<()> {
        let params = json!({ "cwd": self.root.to_string_lossy() });
        let ok =
            self.shared.lock().ok().is_some_and(|mut g| {
                g.send_request("session/list", &params, PendingKind::SessionList)
            });
        if !ok {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }

    /// Resumes an earlier session (`session/load`).
    pub fn load_session(&self, session_id: &str) -> Result<()> {
        let params = json!({
            "sessionId": session_id,
            "cwd": self.root.to_string_lossy(),
            "mcpServers": self.mcp_servers,
        });
        let ok = self.shared.lock().ok().is_some_and(|mut g| {
            g.send_request(
                "session/load",
                &params,
                PendingKind::SessionLoad {
                    session_id: session_id.to_owned(),
                },
            )
        });
        if !ok {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }

    /// Sends a user prompt turn (`session/prompt`) on `session_id`.
    pub fn prompt(&self, session_id: &str, text: &str) -> Result<()> {
        let params = json!({
            "sessionId": session_id,
            "prompt": [{ "type": "text", "text": text }],
        });
        let ok = self.shared.lock().ok().is_some_and(|mut g| {
            g.send_request(
                "session/prompt",
                &params,
                PendingKind::Prompt {
                    session_id: session_id.to_owned(),
                },
            )
        });
        if !ok {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }

    /// Sends a `session/cancel` notification for an in-flight prompt turn.
    pub fn cancel(&self, session_id: &str) -> Result<()> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": "session/cancel",
            "params": { "sessionId": session_id },
        });
        let ok = self
            .shared
            .lock()
            .ok()
            .is_some_and(|mut g| g.send_raw(&msg));
        if !ok {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }

    /// Answers a pending `session/request_permission` (`Some(option_id)` or `None` when cancelled).
    pub fn answer_permission(&self, request_id: u64, option_id: Option<&str>) -> Result<()> {
        let Ok(mut guard) = self.shared.lock() else {
            bail!("ACP state poisoned");
        };
        let Some(rpc_id) = guard.permissions.remove(&request_id) else {
            return Ok(());
        };
        let outcome = match option_id {
            Some(chosen) => json!({ "outcome": "selected", "optionId": chosen }),
            None => json!({ "outcome": "cancelled" }),
        };
        let reply = crate::rpc::response(rpc_id, json!({ "outcome": outcome }));
        if !guard.send_raw(&reply) {
            bail!("ACP agent connection is closed");
        }
        Ok(())
    }
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.stdin.take();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn build_mcp_servers(proxy_exe: Option<&Path>, socket: Option<&Path>) -> Value {
    let Some(exe) = proxy_exe else {
        return json!([]);
    };
    let mut env = Vec::new();
    if let Some(sock) = socket {
        env.push(json!({
            "name": "TINYEDITOR_SOCKET",
            "value": sock.to_string_lossy(),
        }));
    }
    json!([{
        "name": "tinyeditor",
        "command": exe.to_string_lossy(),
        "args": ["--mcp"],
        "env": env,
    }])
}
