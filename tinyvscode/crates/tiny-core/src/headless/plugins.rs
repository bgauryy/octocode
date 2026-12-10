//! Headless `manifest_version = 1` plugin runner backed by [`AppHost`], [`NoUiPluginPort`], and
//! [`PluginWorker`].

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use tiny_config::{Config, Store};
use tiny_git::Repo;
use tiny_plugin::{Permission, Plugin};

use crate::plugin_host::tool_index::{plugins_stamp, reconcile_agent_tools_index};
use crate::plugin_host::triggers::{DiscoveredPlugin, PluginRuntimeState, discover_plugins};
use crate::plugin_host::{
    AppHost, JobTicket, NoUiPluginPort, PluginWorker, ToolCall, ToolFailure, WorkerJob, WorkerReply,
};

struct HeadlessPlugin {
    disc: DiscoveredPlugin,
    cancel: Arc<AtomicBool>,
    worker: Option<PluginWorker>,
    faulted: Arc<Mutex<Option<String>>>,
}

impl HeadlessPlugin {
    fn from_discovered(disc: DiscoveredPlugin) -> Self {
        Self {
            disc,
            cancel: Arc::new(AtomicBool::new(false)),
            worker: None,
            faulted: Arc::new(Mutex::new(None)),
        }
    }

    fn same_install(&self, other: &DiscoveredPlugin) -> bool {
        self.disc.dir == other.dir
            && self.disc.manifest_sha256 == other.manifest_sha256
            && self.disc.package_sha256 == other.package_sha256
            && self.disc.trust == other.trust
            && self.disc.has_wasm == other.has_wasm
            && self.disc.initial_state == other.initial_state
    }

    fn is_enabled(&self) -> bool {
        matches!(
            self.disc.initial_state,
            PluginRuntimeState::Active | PluginRuntimeState::PendingTrigger
        )
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.stop();
        }
    }
}

impl Drop for HeadlessPlugin {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Discovers and executes consented `manifest_version = 1` plugin agent tools in `--headless` mode.
pub(super) struct HeadlessPluginHost {
    home: PathBuf,
    plugins_dir: PathBuf,
    root: PathBuf,
    restricted: bool,
    config: Arc<RwLock<Config>>,
    store: Option<Arc<Store>>,
    repo: Option<Repo>,
    plugins: Vec<HeadlessPlugin>,
    last_stamp: u128,
    next_gen: u64,
    discovered_once: bool,
}

impl HeadlessPluginHost {
    pub(super) fn new(
        home: PathBuf,
        root: PathBuf,
        restricted: bool,
        config: Config,
        store: Option<Arc<Store>>,
    ) -> Self {
        let plugins_dir =
            crate::app_env("PLUGINS").map_or_else(|| home.join("plugins"), PathBuf::from);
        let repo = Repo::discover_as(&root, restricted).ok();
        let trusted = config.plugins.trusted_keys.clone();
        if plugins_dir.is_dir() {
            let _ = reconcile_agent_tools_index(&home, &plugins_dir, &trusted, store.as_deref());
        }
        let mut host = Self {
            home,
            plugins_dir,
            root,
            restricted,
            config: Arc::new(RwLock::new(config)),
            store,
            repo,
            plugins: Vec::new(),
            last_stamp: 0,
            next_gen: 1,
            discovered_once: false,
        };
        if host.plugins_dir.is_dir() {
            host.refresh();
        }
        host
    }

    fn refresh_if_changed(&mut self) {
        let current = plugins_stamp(&self.home, &self.plugins_dir);
        if !self.discovered_once || current != self.last_stamp {
            self.refresh();
        }
    }

    fn refresh(&mut self) {
        let trusted = self
            .config
            .read()
            .map(|c| c.plugins.trusted_keys.clone())
            .unwrap_or_default();
        let (discovered, _) = discover_plugins(&self.plugins_dir, &trusted, self.store.as_deref());
        let mut previous = std::mem::take(&mut self.plugins);
        for disc in discovered {
            let kept = previous
                .iter()
                .position(|p| p.disc.manifest.id == disc.manifest.id)
                .map(|at| previous.swap_remove(at));
            let entry = match kept {
                Some(existing) if existing.same_install(&disc) => existing,
                Some(mut replaced) => {
                    replaced.stop();
                    HeadlessPlugin::from_discovered(disc)
                }
                None => HeadlessPlugin::from_discovered(disc),
            };
            self.plugins.push(entry);
        }
        for mut gone in previous {
            gone.stop();
        }
        self.last_stamp = plugins_stamp(&self.home, &self.plugins_dir);
        self.discovered_once = true;
    }

    pub(super) fn handle_tool_call(&mut self, call: ToolCall) {
        let ToolCall {
            plugin_id,
            tool_name,
            arguments,
            ticket,
            reply,
            accepted,
        } = call;
        let queued = self.queue_tool(&plugin_id, &tool_name, arguments, ticket, reply);
        let _ = accepted.send(queued);
    }

    fn queue_tool(
        &mut self,
        plugin_id: &str,
        tool_name: &str,
        arguments: Value,
        ticket: JobTicket,
        reply: Sender<Result<String>>,
    ) -> Result<()> {
        self.refresh_if_changed();
        let index = self
            .plugins
            .iter()
            .position(|p| p.disc.manifest.id == plugin_id)
            .ok_or_else(|| anyhow!("plugin `{plugin_id}` is not installed"))?;
        let plugin = &self.plugins[index];
        if !plugin.is_enabled() {
            bail!("plugin `{plugin_id}` is not enabled or awaits permission approval");
        }
        if let Some(err) = plugin
            .faulted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
        {
            bail!("plugin `{plugin_id}` stopped after repeated errors: {err}");
        }
        let manifest = &plugin.disc.manifest;
        if manifest.manifest_version.is_none() {
            bail!("plugin `{plugin_id}` is not a manifest_version = 1 plugin");
        }
        if !manifest.permissions.contains(&Permission::Agent) {
            bail!("plugin `{plugin_id}` does not hold `agent` permission");
        }
        let Some(tool_spec) = manifest.agent.tool.iter().find(|t| t.name == tool_name) else {
            bail!("plugin `{plugin_id}` has no MCP tool `{tool_name}`");
        };
        if self.restricted && !tool_spec.read_only {
            bail!(
                "restricted_workspace: plugin `{plugin_id}` tool `{tool_name}` is not `read_only` \
                 and cannot run in an untrusted workspace"
            );
        }
        if !plugin.disc.has_wasm {
            bail!("plugin `{plugin_id}` has no WebAssembly module to run `{tool_name}`");
        }
        self.ensure_worker(index)?;
        let worker = self.plugins[index]
            .worker
            .as_ref()
            .expect("invariant: ensure_worker populates worker");
        worker
            .send(WorkerJob::AgentTool {
                tool_name: tool_name.to_owned(),
                arguments,
                ticket,
                reply,
            })
            .map_err(|rejection| anyhow!(ToolFailure::from(rejection)))
    }

    fn ensure_worker(&mut self, index: usize) -> Result<()> {
        if self.plugins[index].worker.is_some() {
            return Ok(());
        }
        let entry = &mut self.plugins[index];
        let dir = entry.disc.dir.clone();
        let manifest = &entry.disc.manifest;
        let host = AppHost {
            plugin: manifest.id.clone(),
            dir: Some(dir.clone()),
            root: self.root.clone(),
            scratch_dir: self.home.join("run").join("net"),
            cancel: Arc::clone(&entry.cancel),
            restricted: self.restricted,
            permissions: manifest.permissions.clone(),
            host_permissions: manifest.host_permissions.clone(),
            repo: self.repo.clone(),
            store: self.store.clone(),
            config: Arc::clone(&self.config),
            ui: Arc::new(NoUiPluginPort),
            unkeyed: 0,
        };
        let plugin = Plugin::from_folder(&dir, Box::new(host))?;
        let generation = self.next_gen;
        self.next_gen = self.next_gen.saturating_add(1);
        let fault_slot = Arc::clone(&entry.faulted);
        let worker = PluginWorker::spawn(
            manifest.id.clone(),
            generation,
            plugin,
            Arc::new(move |_id, _generation, reply| {
                if let WorkerReply::Faulted(err) = reply {
                    *fault_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(err);
                }
            }),
        );
        entry.worker = Some(worker);
        Ok(())
    }

    pub(super) fn shutdown(&mut self) {
        for plugin in &mut self.plugins {
            plugin.stop();
        }
    }
}

impl Drop for HeadlessPluginHost {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_only_update_retires_headless_worker() {
        let scratch =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.octocode/tmp/plugin-reload");
        std::fs::create_dir_all(&scratch).unwrap();
        let temp = tempfile::tempdir_in(scratch).unwrap();
        let package = temp.path().join("demo");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("plugin.toml"),
            "manifest_version = 1\nid = \"demo\"\nname = \"Demo\"\nversion = \"1.0.0\"\ndescription = \"Reload test\"\n").unwrap();
        std::fs::write(package.join("plugin.wasm"), b"old guest").unwrap();
        let (mut before, errors) = discover_plugins(temp.path(), &[], None);
        assert!(errors.is_empty(), "{errors:?}");
        let running = HeadlessPlugin::from_discovered(before.remove(0));
        let (unchanged, _) = discover_plugins(temp.path(), &[], None);
        assert!(running.same_install(&unchanged[0]));
        std::fs::write(package.join("plugin.wasm"), b"new guest").unwrap();
        let (after, errors) = discover_plugins(temp.path(), &[], None);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(running.disc.manifest_sha256, after[0].manifest_sha256);
        assert!(!running.same_install(&after[0]));
    }
}
