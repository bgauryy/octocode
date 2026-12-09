//! Launch and reconnect ACP children inside an existing isolated worktree.
use super::{AcpCapabilities, AcpClient, AcpEvent, AcpPhase, AgentSandbox, App, Receiver, Result};
use crate::agent::connections::Launch;
use anyhow::bail;
use std::{path::Path, sync::mpsc::channel};
use tiny_core::agent::acp::SpawnOptions;

impl App {
    /// Restart only the child process. The listener, file locks, session and draft remain owned by the slot.
    pub(crate) fn reconnect_worktree_chat(&mut self, slot: usize) -> Result<()> {
        anyhow::ensure!(
            !self.restricted,
            "Trust this folder before reconnecting a worktree agent"
        );
        let index = slot
            .checked_sub(1)
            .ok_or_else(|| anyhow::anyhow!("Expected a worktree slot"))?;
        let state = self
            .agent
            .acp
            .worktree_slots
            .get(index)
            .ok_or_else(|| anyhow::anyhow!("Unknown worktree slot"))?;
        if state.client.is_some() {
            return Ok(());
        }
        let (sandbox, bridge, socket) = (
            state.sandbox.clone(),
            state.bridge.clone(),
            state.listener.primary_socket().map(Path::to_owned),
        );
        let (client, rx) = self.spawn_sandbox_process(&sandbox, bridge, socket)?;
        let state = &mut self.agent.acp.worktree_slots[index];
        state.client = Some(client);
        state.rx = rx;
        state.capabilities = AcpCapabilities::default();
        state.models = None;
        state.modes = None;
        state.cache_policies = None;
        state.phase = AcpPhase::Starting;
        Ok(())
    }

    pub(super) fn spawn_sandbox_process(
        &mut self,
        sandbox: &AgentSandbox,
        bridge: crate::agent::Bridge,
        socket: Option<std::path::PathBuf>,
    ) -> Result<(AcpClient, Receiver<AcpEvent>)> {
        let (program, args, pass_env) = match self.agent_launch()? {
            Launch::Structured {
                program,
                args,
                pass_env,
            } => (program, args, pass_env),
            Launch::Terminal(program, args) if self.current_profile_name().is_none() => {
                (program, Some(args), Vec::new())
            }
            Launch::Terminal(..) => bail!("Select a structured agent for worktree chat"),
        };
        let servers = self.managed_mcp_servers()?;
        let sem = self
            .agent
            .shared_build_semaphore(self.config.agent.max_concurrent_builds);
        let relay_env = crate::agent::connections::relay_environment(&servers);
        let options = SpawnOptions {
            command: program,
            args,
            pass_env,
            root: sandbox.worktree_path.clone(),
            proxy_exe: std::env::current_exe().ok(),
            socket,
            allow_terminal: true,
            max_concurrent_builds: self.config.agent.max_concurrent_builds,
            exec_idle_timeout: std::time::Duration::from_secs(
                self.config.agent.exec_idle_timeout_secs,
            ),
            build_semaphore: Some(sem),
            external_mcp_servers: servers,
            // The sandbox's own ports, temp folder and build output, for the agent and its commands.
            env: sandbox
                .env_vars()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .chain(relay_env)
                .collect(),
        };
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let client = AcpClient::spawn(options, Box::new(bridge), move |event| {
            let _ = tx.send(event);
            ctx.request_repaint();
        })?;
        Ok((client, rx))
    }
}
