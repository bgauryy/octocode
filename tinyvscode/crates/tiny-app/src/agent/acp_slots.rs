//! Parallel `AgentSandbox` worktree slots (`<= 4`) sharing one cross-agent [`BuildSemaphore`]
//! (`T10` / `V5`) and forwarding `[mcp.servers.<name>]` (`T9` / `V7`).

use std::sync::Arc;

use anyhow::{Result, bail};
use tiny_agent::acp::{AcpClient, AcpEvent, ExternalMcpServer, SpawnOptions};
use tiny_agent::exec::BuildSemaphore;
use tiny_config::McpConfig;
use tiny_git::{AgentSandbox, MAX_SANDBOXES_PER_REPO};

use super::DEFAULT_AGENT_COMMAND;
use crate::app::{App, Msg};

/// One isolated `AgentSandbox` worktree `ACP` session running alongside the root slot.
pub(crate) struct WorktreeAgentSlot {
    pub sandbox: AgentSandbox,
    pub _client: AcpClient,
}

pub(crate) fn external_mcp_from_config(mcp: &McpConfig) -> Vec<ExternalMcpServer> {
    mcp.servers
        .iter()
        .filter(|(name, spec)| name.as_str() != "tinyeditor" && !spec.command.trim().is_empty())
        .map(|(name, spec)| ExternalMcpServer {
            name: name.clone(),
            command: spec.command.clone(),
            args: spec.args.clone(),
            env: spec
                .env
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
        .collect()
}

impl App {
    /// Creates a new isolated `AgentSandbox` worktree (`<= 4`) and spawns a dedicated `ACP`
    /// agent inside it sharing this workspace's [`BuildSemaphore`].
    pub(crate) fn spawn_worktree_acp_slot(&mut self) -> Result<usize> {
        if self.restricted {
            bail!("Trust this folder before starting a worktree agent");
        }
        if self.agent.acp.worktree_slots.len() >= MAX_SANDBOXES_PER_REPO {
            bail!("Maximum {MAX_SANDBOXES_PER_REPO} parallel worktree agents reached");
        }
        let sandbox = AgentSandbox::create(&self.home, &self.root, None)?;
        let sem: Arc<BuildSemaphore> = self
            .agent
            .shared_build_semaphore(self.config.agent.max_concurrent_builds);
        let bridge = self.agent.make_sandbox_bridge(
            self.home.clone(),
            &sandbox.worktree_path,
            self.config.exclude_globs.clone(),
            self.tx.clone(),
            self.ctx.clone(),
        );
        let command = self
            .config
            .agent
            .command
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_AGENT_COMMAND.to_owned());
        let options = SpawnOptions {
            command,
            root: sandbox.worktree_path.clone(),
            proxy_exe: std::env::current_exe().ok(),
            socket: self.agent.socket().map(std::path::Path::to_owned),
            allow_terminal: true,
            max_concurrent_builds: self.config.agent.max_concurrent_builds,
            exec_idle_timeout: std::time::Duration::from_secs(
                self.config.agent.exec_idle_timeout_secs,
            ),
            build_semaphore: Some(sem),
            external_mcp_servers: external_mcp_from_config(&self.config.mcp),
            // The sandbox's own ports, temp folder and build output, for the agent and its commands.
            env: sandbox
                .env_vars()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        };
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        let client = AcpClient::spawn(options, Box::new(bridge), move |ev: AcpEvent| {
            let _ = tx.send(Msg::Acp(ev));
            ctx.request_repaint();
        })?;
        self.agent.acp.worktree_slots.push(WorktreeAgentSlot {
            sandbox,
            _client: client,
        });
        let new_slot = self.agent.acp.worktree_slots.len();
        self.agent.acp.active_slot = new_slot;
        Ok(new_slot)
    }
}
