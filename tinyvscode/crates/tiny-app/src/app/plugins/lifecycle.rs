//! Plugin discovery (merged into the running list), post-Frame-1 lazy Wasm activation, and the
//! one activation path every first use goes through.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use tiny_core::plugin::{Placement, Plugin};

use super::super::App;
use super::super::msg::Msg;
use super::super::tabs::Tab;
use super::LoadedPlugin;
use crate::editor::highlight::Registry;
use crate::host::triggers::{
    DiscoveredPlugin, PluginRuntimeState, discover_plugins, wants_post_frame_activation,
};
use crate::host::worker::PluginWorker;

impl App {
    /// Scans `plugin.toml` manifests and signatures off the UI thread without compiling Wasm.
    pub(crate) fn load_plugins(&self) {
        let dir = self.plugins_dir();
        let trusted = self.config.plugins.trusted_keys.clone();
        let store = self.store.clone();
        self.spawn(move || {
            let (discovered, errors) = discover_plugins(&dir, &trusted, store.as_deref());
            Msg::Plugins(discovered, errors)
        });
    }

    /// Applies discovered manifests, rebuilds languages/LSPs/MCP tool index, and activates
    /// startup plugins once Frame 1 has painted.
    pub(crate) fn on_plugins(
        &mut self,
        discovered: Vec<DiscoveredPlugin>,
        errors: &[(PathBuf, String)],
    ) {
        self.merge_discovered(discovered);
        self.reapply_active_bisect();
        self.rebuild_plugin_contributions();
        self.sync_agent_tools_index();
        self.plugin_updates.last_stamp =
            crate::host::tool_index::plugins_stamp(&self.home, &self.plugins_dir());
        for call in std::mem::take(&mut self.plugin_updates.after_rescan) {
            crate::agent::handle_call(self, call);
        }

        if let Some((path, err)) = errors.first() {
            self.notify(
                format!("Plugin {} did not load: {err}", path.display()),
                true,
            );
        }
        if self.post_first_frame_done {
            self.activate_startup_plugins();
        }
        if !std::mem::replace(&mut self.plugins_loaded, true)
            && let Some(path) = self.tabs.get(self.active_tab).and_then(Tab::path)
        {
            let path = path.to_owned();
            self.offer_highlighting(&path);
        }
        if !std::mem::replace(&mut self.lsp_planned, true) {
            self.plan_lsp_offers();
        }
    }

    /// Replaces the plugin list with `discovered`, keeping the running instance of every plugin
    /// whose install and standing did not change. A replaced plugin's instance is retired; work
    /// it had waiting moves to its replacement when that is enabled. Plugins no longer installed
    /// are retired and their diagnostics cleared.
    fn merge_discovered(&mut self, discovered: Vec<DiscoveredPlugin>) {
        let mut previous = std::mem::take(&mut self.plugins);
        let mut wake = Vec::new();
        for disc in discovered {
            let old = previous
                .iter()
                .position(|p| p.id == disc.manifest.id)
                .map(|at| previous.swap_remove(at));
            let entry = match old {
                Some(kept) if kept.same_install(&disc) => kept,
                Some(mut replaced) => {
                    let carried = replaced.retire();
                    let mut fresh = LoadedPlugin::from_discovered(disc);
                    if fresh.is_enabled() && fresh.has_wasm && carried.has_work() {
                        fresh.pending = carried;
                        wake.push(fresh.id.clone());
                    }
                    fresh
                }
                None => LoadedPlugin::from_discovered(disc),
            };
            self.plugins.push(entry);
        }
        for mut gone in previous {
            drop(gone.retire());
            self.clear_plugin_diagnostics(&gone.id);
        }
        for id in wake {
            if let Some(index) = self.plugins.iter().position(|p| p.id == id) {
                self.ensure_plugin_active(index);
            }
        }
    }

    /// Rebuilds syntax grammars and LSP catalog entries from enabled plugins.
    pub(super) fn rebuild_plugin_contributions(&mut self) {
        let langs = self
            .plugins
            .iter()
            .filter(|p| p.is_enabled())
            .flat_map(|p| &p.manifest.languages);
        self.languages = Arc::new(Registry::new(langs));
        let snippets = self
            .plugins
            .iter()
            .filter(|p| p.is_enabled())
            .flat_map(|p| &p.manifest.snippets);
        crate::lsp::snippets::publish(
            &self.ctx,
            Arc::new(tiny_core::grammar::SnippetRegistry::new(snippets)),
        );
        self.recolor_tabs();

        let servers = self
            .plugins
            .iter()
            .filter(|p| p.is_enabled())
            .flat_map(|p| {
                p.manifest
                    .servers
                    .iter()
                    .map(|s| (p.name.clone(), s.table.clone()))
            })
            .collect();
        for problem in self.lsp_offers.set_plugin_servers(servers) {
            self.notify(
                format!("A plugin's language server was left out: {problem}"),
                true,
            );
        }
    }

    /// Called right after Frame 1 paints (and on `on_plugins` afterward) to start workers
    /// for enabled plugins that declare `startup` / status / visible panels.
    pub(crate) fn activate_startup_plugins(&mut self) {
        for index in 0..self.plugins.len() {
            let should_start = {
                let p = &self.plugins[index];
                p.is_enabled()
                    && p.has_wasm
                    && (wants_post_frame_activation(&p.manifest)
                        || p.has_views(Placement::Right)
                        || p.has_views(Placement::Bottom)
                        || p.has_views(Placement::Rail))
            };
            if should_start {
                self.ensure_plugin_active(index);
            }
        }
    }

    /// The one activation path: reads the manifest and prepares `plugins[index]` on a background
    /// thread unless it is running, activating, or retired for a reload. Commands, events, view
    /// refreshes and agent tool calls that arrive meanwhile wait in its [`super::PendingWork`].
    pub(crate) fn ensure_plugin_active(&mut self, index: usize) {
        let Some(entry) = self.plugins.get(index) else {
            return;
        };
        if !entry.is_enabled()
            || !entry.has_wasm
            || entry.worker.is_some()
            || entry.activating
            || entry.reload_requested
        {
            return;
        }
        let id = entry.id.clone();
        let generation = entry.generation;
        let dir = entry.dir.clone();
        let cancel = Arc::clone(&entry.cancel);
        let host = self.build_app_host(&id, generation, dir.clone(), &entry.manifest, cancel);
        self.plugins[index].activating = true;
        self.spawn(move || {
            let result = Box::new(Plugin::from_folder(&dir, Box::new(host)));
            Msg::PluginActivated {
                id,
                generation,
                result,
            }
        });
    }

    /// Starts the worker of a completed activation, unless the instance it was for has been
    /// retired since (disable, reload, uninstall, update): then the result is dropped.
    pub(crate) fn on_plugin_activated(
        &mut self,
        id: &str,
        generation: u64,
        result: Result<Plugin>,
    ) {
        let Some(index) = self
            .plugins
            .iter()
            .position(|p| p.id == id && p.generation == generation && p.activating)
        else {
            return;
        };
        self.plugins[index].activating = false;
        match result {
            Ok(plugin) => {
                let ui_tx = self.tx.clone();
                let ctx = self.ctx.clone();
                let worker = PluginWorker::spawn(
                    id.to_owned(),
                    generation,
                    plugin,
                    Arc::new(move |plugin, generation, reply| {
                        if ui_tx
                            .send(Msg::PluginWork {
                                plugin,
                                generation,
                                reply,
                            })
                            .is_ok()
                        {
                            ctx.request_repaint();
                        }
                    }),
                );
                let refused = self.plugins[index].pending.flush(&worker);
                self.plugins[index].worker = Some(worker);
                self.plugins[index].state = PluginRuntimeState::Active;
                for (label, rejection) in refused {
                    self.report_refused(index, &label, rejection);
                }
                let needs_initial_views = !self.plugins[index].status.is_empty()
                    || self.plugins[index].has_views(Placement::Right)
                    || self.plugins[index].has_views(Placement::Bottom)
                    || self.plugins[index].has_views(Placement::Rail)
                    || (self.show_sidebar
                        && self.side_view == super::super::tabs::SideView::Plugins);
                if needs_initial_views {
                    self.refresh_views(index, true);
                }
            }
            Err(err) => {
                let msg = format!("{err:#}");
                drop(self.plugins[index].retire());
                self.plugins[index].state = PluginRuntimeState::Faulted(msg.clone());
                self.notify(format!("Plugin `{id}` failed to activate: {msg}"), true);
            }
        }
    }

    /// Reconciles installed plugins and grants when `--plugin` CLI or another window modified
    /// `<plugins_dir>` or `PLUGIN_GRANTS`: discovery runs on a worker ([`Self::load_plugins`]).
    /// `true` when a discovery is in flight, started now or before.
    pub(crate) fn reconcile_plugins_if_changed(&mut self) -> bool {
        if !self.plugin_updates.after_rescan.is_empty() {
            return true;
        }
        let current = crate::host::tool_index::plugins_stamp(&self.home, &self.plugins_dir());
        if !self.plugins_loaded || current == self.plugin_updates.last_stamp {
            return false;
        }
        self.plugin_updates.last_stamp = current;
        self.load_plugins();
        true
    }

    /// Answers `call` once the plugins are as they are on disk: at once, or after the
    /// discovery it starts, so an agent sees a plugin the CLI just installed or removed.
    pub(crate) fn after_plugin_rescan(&mut self, call: crate::agent::Call) {
        if self.reconcile_plugins_if_changed() {
            self.plugin_updates.after_rescan.push(call);
        } else {
            crate::agent::handle_call(self, call);
        }
    }
}
