//! Extension Manager install, consent approval, enable/disable, reload, and uninstall operations.

use anyhow::Result;
use tiny_core::plugin::package::{PackageSource, StagedInstall, stage_install};

use super::super::App;
use super::super::actions::Action;
use super::super::msg::Msg;
use super::super::tabs::Tab;
use super::updates::UpdateJob;
use crate::host::triggers::{PluginRuntimeState, build_grant};

impl App {
    /// Records user consent for an installed `NeedsApproval` plugin and activates it.
    pub(crate) fn approve_plugin(&mut self, id: &str) {
        let Some(index) = self.plugins.iter().position(|p| p.id == id) else {
            return;
        };
        let grant = build_grant(
            &self.plugins[index].manifest,
            &self.plugins[index].trust,
            &self.plugins[index].manifest_sha256,
            true,
        );
        if let Some(store) = &self.store
            && let Err(err) = store.set_plugin_grant(id, &grant)
        {
            return self.fail(err);
        }
        self.plugins[index].state = if self.plugins[index].has_wasm {
            PluginRuntimeState::PendingTrigger
        } else {
            PluginRuntimeState::Active
        };
        self.rebuild_plugin_contributions();
        self.sync_agent_tools_index();
        self.ensure_plugin_active(index);
        self.notify(
            format!("Approved and enabled `{}`", self.plugins[index].name),
            false,
        );
    }

    /// Enables or disables an installed plugin in `PLUGIN_GRANTS`.
    pub(crate) fn set_plugin_enabled(&mut self, id: &str, enabled: bool) {
        let Some(index) = self.plugins.iter().position(|p| p.id == id) else {
            return;
        };
        if enabled
            && matches!(
                self.plugins[index].state,
                PluginRuntimeState::NeedsApproval { .. }
            )
        {
            return self.approve_plugin(id);
        }
        let grant = build_grant(
            &self.plugins[index].manifest,
            &self.plugins[index].trust,
            &self.plugins[index].manifest_sha256,
            enabled,
        );
        if let Some(store) = &self.store
            && let Err(err) = store.set_plugin_grant(id, &grant)
        {
            return self.fail(err);
        }
        if enabled {
            self.plugins[index].state = if self.plugins[index].has_wasm {
                PluginRuntimeState::PendingTrigger
            } else {
                PluginRuntimeState::Active
            };
            self.ensure_plugin_active(index);
        } else {
            // Queued work is dropped with the instance; queued tool calls answer "stopped".
            drop(self.plugins[index].retire());
            self.plugins[index].state = PluginRuntimeState::Disabled;
            if self
                .active_rail_plugin
                .as_ref()
                .is_some_and(|(pid, _)| pid == id)
            {
                self.active_rail_plugin = None;
            }
            self.clear_plugin_diagnostics(id);
        }
        self.rebuild_plugin_contributions();
        self.sync_agent_tools_index();
    }

    /// Reloads one plugin from disk (handy for `--dev` symlinked plugins). Its instance is
    /// retired now; rediscovery replaces only this plugin, and work queued for it moves to the
    /// new instance. Other plugins keep running.
    pub(crate) fn reload_plugin(&mut self, id: &str) {
        self.clear_plugin_diagnostics(id);
        if let Some(p) = self.plugins.iter_mut().find(|p| p.id == id) {
            let carried = p.retire();
            p.pending = carried;
            p.reload_requested = true;
            p.content.clear();
            p.view_nodes.clear();
        }
        self.load_plugins();
    }

    /// Stages a plugin install (`Registry`, `GitHub`, `Archive`, or `LocalDir`) off the UI thread.
    pub(crate) fn start_plugin_install(&mut self, raw_spec: &str, dev_link: bool) {
        let trimmed = raw_spec.trim();
        if trimmed.is_empty() {
            return;
        }
        let source = match PackageSource::parse(trimmed, dev_link) {
            Ok(s) => s,
            Err(err) => return self.fail(err),
        };
        let plugins_dir = self.plugins_dir();
        let reg_url = self.config.plugins.registry_url.clone();
        let trusted = self.config.plugins.trusted_keys.clone();
        self.plugin_installing = true;
        self.notify(
            format!("Staging plugin from {}…", source.display_label()),
            false,
        );
        self.spawn(move || {
            let res =
                stage_install(&plugins_dir, &source, reg_url.as_deref(), &trusted).map(Box::new);
            Msg::PluginStaged(res)
        });
    }

    pub(crate) fn on_plugin_staged(&mut self, result: Result<Box<StagedInstall>>) {
        self.plugin_installing = false;
        match result {
            Err(err) => self.fail(err),
            Ok(staged) => {
                let needs_modal = !staged.manifest.permissions.is_empty()
                    || !staged.manifest.host_permissions.is_empty();
                if needs_modal {
                    self.pending_plugin_install = Some(*staged);
                } else {
                    self.commit_staged_plugin(*staged, true);
                }
            }
        }
    }

    /// Commits (or discards) a staged install off the UI thread, after any change of the same
    /// plugin that is still running.
    pub(crate) fn commit_staged_plugin(&mut self, staged: StagedInstall, approve: bool) {
        if !approve {
            std::thread::spawn(move || staged.discard());
            return;
        }
        let id = staged.manifest.id.clone();
        self.notify(
            format!(
                "Installing `{}` v{}…",
                staged.manifest.name, staged.manifest.version
            ),
            false,
        );
        self.queue_plugin_update(id, UpdateJob::Commit(Box::new(staged)));
    }

    /// Removes `<plugins_dir>/<id>` (to the trash) off the UI thread, revokes its grant, and
    /// optionally purges all `PLUGIN_KV` keys (`purge_data`). Its tabs, panel and diagnostics
    /// close now.
    pub(crate) fn uninstall_plugin_by_id(&mut self, id: &str, purge_data: bool) {
        self.clear_plugin_diagnostics(id);
        if self
            .active_rail_plugin
            .as_ref()
            .is_some_and(|(pid, _)| pid == id)
        {
            self.active_rail_plugin = None;
        }
        for idx in (0..self.tabs.len()).rev() {
            if matches!(&self.tabs[idx], Tab::Web(w) if w.plugin_form.as_deref() == Some(id)) {
                self.close_tab(idx);
            }
        }
        self.queue_plugin_update(id.to_owned(), UpdateJob::Uninstall { purge_data });
    }

    pub(crate) fn run_plugin_ui_action(&mut self, action: Action) {
        match action {
            Action::PluginUiEvent {
                plugin_id,
                event,
                payload,
            } => {
                self.send_plugin_ui_event(&plugin_id, &event, &payload);
            }
            Action::PluginShowView { plugin_id, view_id } => {
                self.on_plugin_show_panel(&plugin_id, &view_id);
            }
            Action::PluginOpenForm { plugin_id, form } => {
                self.open_plugin_default_form(&plugin_id, form.as_deref());
            }
            Action::PluginSetEnabled { plugin_id, enabled } => {
                self.set_plugin_enabled(&plugin_id, enabled);
            }
            Action::PluginReload(plugin_id) => self.reload_plugin(&plugin_id),
            Action::PluginUninstall {
                plugin_id,
                purge_data,
            } => self.uninstall_plugin_by_id(&plugin_id, purge_data),
            Action::PluginInstall { source, dev_link } => {
                self.start_plugin_install(&source, dev_link);
            }
            _ => {}
        }
    }
}
