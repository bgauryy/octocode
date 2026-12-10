//! Client for the Agent Client Protocol (`ACP` v1) over child-process `stdio`.
//!
//! Starts the configured agent command (`[agent] protocol = "acp"`), sends `initialize` and
//! `session/new` (wiring `tinyeditor --mcp` as an `MCP` server), streams `session/update`
//! chunks and tool calls, and serves `fs/*`, `terminal/*` (via [`ExecGovernor`]), and
//! `session/request_permission`.

pub mod codex;
mod compact;
pub use compact::checkpoint_label;
pub(crate) use compact::{CHECKPOINT_UPDATE, COMPACTION_UPDATE, RETRY_UPDATE, TURN_USAGE_UPDATE};
mod fs;
mod image;
mod listing;
pub(crate) mod mcp_catalog;
pub(crate) use listing::updated_at;
pub(crate) use mcp_catalog::build_mcp_servers;
pub use mcp_catalog::{editor_servers, reserved_editor_server};
mod models;
mod negotiation;
mod outbox;
pub use models::{ModeOptions, ModelOptions};
mod permissions;
mod plan;
mod sessions;
pub use plan::{PlanEntry, PlanOutcome, PlanPriority, PlanStatus, TaskRef};
pub use sessions::SessionHit;
mod terminals;
mod types;
mod usage;
mod worker;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};

use crate::exec::{BuildSemaphore, ExecGovernor};
/// Explicitly displayable text describing a tool request. Opaque vendor inputs stay private.
pub const PUBLIC_TOOL_REQUEST: &str = "tinyeditor/publicToolRequest";
/// `_meta` key of a running `swarm` call's live worker rows on its `tool_call_update`.
pub const SWARM_PROGRESS: &str = "tinyeditor/swarm";

use fs::split_command;
pub use types::{
    AcpCapabilities, AcpEvent, FsAccess, LiveUsage, PermissionOption, PromptKind, SessionSummary,
    SwarmWorker, ToolDiff, ToolMetadata, ToolStatus, ToolUpdate, WorkerBrief, WorkerStep,
};
use worker::{PendingKind, Shared, read_stderr, read_stdout};

/// User-configured external `MCP` server entry (`[mcp.servers.<name>]`) forwarded to `ACP` sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalMcpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Parameters used to launch an `ACP` agent child process for one workspace root.
#[derive(Debug, Clone)]
pub struct SpawnOptions {
    /// Command line from `[agent] command` (for example `"cursor-agent acp"`).
    pub command: String,
    /// Exact arguments for a named profile. Legacy command lines use the existing parser.
    pub args: Option<Vec<String>>,
    /// Only these additional process variables pass through to this adapter.
    pub pass_env: Vec<String>,
    /// Workspace root folder (`cwd` of the child process and `session/new`).
    pub root: PathBuf,
    /// Absolute path to the running `tinyeditor` executable for `--mcp`, when available.
    pub proxy_exe: Option<PathBuf>,
    /// Window `MCP` socket path (`TINYEDITOR_SOCKET`), when listening.
    pub socket: Option<PathBuf>,
    /// Whether `terminal/*` execution is permitted (`false` in restricted folders).
    pub allow_terminal: bool,
    /// Counting semaphore cap for concurrent heavy build commands (`cargo`, `tsc`, `pytest`, …).
    pub max_concurrent_builds: usize,
    /// Idle-output stall timeout before killing a silent `terminal/*` process group.
    pub exec_idle_timeout: Duration,
    /// Optional shared [`BuildSemaphore`] throttled across multiple windows/sessions.
    pub build_semaphore: Option<Arc<BuildSemaphore>>,
    /// Additional external `MCP` servers appended after `"tinyeditor"` in `session/new` & `session/load`.
    pub external_mcp_servers: Vec<ExternalMcpServer>,
    /// Variables for the agent process and every `terminal/*` command it runs (a worktree
    /// sandbox's `PORT_BASE`, `TMPDIR` and `CARGO_TARGET_DIR`); a command's own `env` wins.
    pub env: Vec<(String, String)>,
}

impl SpawnOptions {
    /// Convenience constructor with sensible `ExecGovernor` defaults (`2` build slots, `120 s` idle timeout).
    pub fn new(command: impl Into<String>, root: PathBuf, allow_terminal: bool) -> Self {
        Self {
            command: command.into(),
            args: None,
            pass_env: Vec::new(),
            root,
            proxy_exe: None,
            socket: None,
            allow_terminal,
            max_concurrent_builds: 2,
            exec_idle_timeout: Duration::from_mins(2),
            build_semaphore: None,
            external_mcp_servers: Vec::new(),
            env: Vec::new(),
        }
    }
}

/// Handle to a running `ACP` child agent. Dropping it closes `stdin` and terminates the child
/// process group plus any active `terminal/*` subprocesses.
pub struct AcpClient {
    child: Child,
    root: PathBuf,
    allow_terminal: bool,
    mcp_servers: Value,
    governor: Option<ExecGovernor>,
    shared: Arc<Mutex<Shared>>,
}

impl AcpClient {
    /// Spawns the `ACP` child process and immediately sends the `initialize` request.
    pub fn spawn(
        options: SpawnOptions,
        mut fs: Box<dyn FsAccess>,
        on_event: impl Fn(AcpEvent) + Send + Sync + 'static,
    ) -> Result<Self> {
        let launch = options.args.map_or_else(
            || split_command(&options.command),
            |args| Some((options.command.clone(), args)),
        );
        let Some((program, args)) = launch else {
            bail!("`[agent] command` is empty");
        };
        let mut cmd = Command::new(&program);
        crate::proc_group::own_group(&mut cmd);
        cmd.args(&args)
            .current_dir(&options.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        crate::child_env::baseline(&mut cmd);
        for key in &options.pass_env {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        cmd.envs(options.env.iter().map(|(k, v)| (k, v)));
        if let Some(sock) = &options.socket {
            cmd.env("TINYEDITOR_SOCKET", sock);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("could not start ACP agent `{program}`"))?;
        let stdin = child.stdin.take().context("missing child stdin")?;
        let stdout = child.stdout.take().context("missing child stdout")?;
        let stderr = child.stderr.take().context("missing child stderr")?;

        let governor = options.allow_terminal.then(|| {
            let sem = options
                .build_semaphore
                .unwrap_or_else(|| BuildSemaphore::new(options.max_concurrent_builds));
            ExecGovernor::with_env(sem, options.exec_idle_timeout, options.env.clone())
        });

        let shared = Arc::new(Mutex::new(Shared {
            stdin: Some(outbox::Outbox::start(stdin)),
            next_id: 1,
            prompt_capabilities: negotiation::PromptCapabilities::default(),
            pending: HashMap::new(),
            permissions: HashMap::new(),
            next_perm: 0,
            listing: None,
            stderr_tail: VecDeque::new(),
        }));

        {
            let shared_err = Arc::clone(&shared);
            std::thread::spawn(move || read_stderr(stderr, &shared_err));
        }
        {
            let shared_out = Arc::clone(&shared);
            let root = options.root.clone();
            let gov_out = governor.clone();
            let emit: Arc<dyn Fn(AcpEvent) + Send + Sync> = Arc::new(on_event);
            std::thread::spawn(move || {
                read_stdout(
                    stdout,
                    &root,
                    &shared_out,
                    fs.as_mut(),
                    gov_out.as_ref(),
                    emit.as_ref(),
                );
            });
        }

        let mcp_servers = build_mcp_servers(
            options.proxy_exe.as_deref(),
            options.socket.as_deref(),
            &options.external_mcp_servers,
        );
        let client = Self {
            child,
            root: options.root,
            allow_terminal: options.allow_terminal,
            mcp_servers,
            governor,
            shared,
        };
        client.send_initialize()?;
        Ok(client)
    }

    /// Process identifier of the running `ACP` child process.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    fn send_initialize(&self) -> Result<()> {
        let mut caps = json!({
            "fs": {
                "readTextFile": true,
                "writeTextFile": true
            }
        });
        if self.allow_terminal {
            caps["terminal"] = Value::Bool(true);
        }
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": caps,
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

    /// Requests the authentication method the user chose from this agent's advertised methods.
    pub fn authenticate(&self, method_id: &str) -> Result<()> {
        let ok = self.shared.lock().ok().is_some_and(|mut g| {
            g.send_request(
                "authenticate",
                &json!({"methodId":method_id}),
                PendingKind::Authenticate,
            )
        });
        anyhow::ensure!(ok, "ACP agent connection is closed");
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
        self.prompt_blocks(session_id, &[json!({ "type": "text", "text": text })])
    }

    /// Sends structured content blocks (`text`, `image`, `document`, `resource`) on `session_id`.
    pub fn prompt_blocks(&self, session_id: &str, blocks: &[Value]) -> Result<()> {
        self.shared
            .lock()
            .map_err(|_| anyhow::anyhow!("ACP state unavailable"))?
            .prompt_capabilities
            .validate(blocks)?;
        let params = json!({
            "sessionId": session_id,
            "prompt": blocks,
        });
        let ok = self.shared.lock().ok().is_some_and(|mut g| {
            g.send_request(
                "session/prompt",
                &params,
                PendingKind::Prompt {
                    session_id: session_id.to_owned(),
                    context: None,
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
}

impl AcpClient {
    /// Terminate this local agent and its subprocesses. The reader reports the actual exit.
    pub fn disconnect(&mut self) -> Result<()> {
        crate::proc_group::kill_group(self.child.id());
        self.child.kill()?;
        Ok(())
    }
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.shared.lock() {
            guard.stdin.take();
        }
        if let Some(gov) = &self.governor {
            gov.kill_all();
        }
        let _ = self.disconnect();
        let _ = self.child.wait();
    }
}
